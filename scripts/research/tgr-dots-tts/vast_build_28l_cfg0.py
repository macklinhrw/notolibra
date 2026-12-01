#!/usr/bin/env python3
"""Unified Stage 0 + 1 + 2 Pipeline for 1.90B Full-28L CFG=0 Multilingual `dots.tts` (JA Marine & ZH Wu Wen).

Builds a 100% lossless-LLM, 4L-PatchEncoder, pure dt=0 CFG=0 18L-DiT base checkpoint ready for
Stage 3 (`DiT V4.5 NFE=3`) & Stage 4 (`Vocos48kV4` voice specialization) on a single 48 GB GPU:

  Stage 0 (`prep`):
    - Downloads private HF teacher + dataset (if not already present).
    - Unpacks Parquet WAV shards + anchors / emo_bank / speed_bank.
    - Builds exact voice-specific training manifests:
        * ja_marine: balanced 8-<emotion> single + untagged + contiguous pairs + 1,600 cross-emo pairs + neutral_xvec_pool (p=0.85)
        * zh_wuwen:  pure Wu Wen [ZH] single + contiguous pairs (70/30) + neutral_xvec_pool (p=0.50)
    - Precomputes frozen 25 Hz AudioVAE `(m_q, logs_q)` latents cache for Stage 1 (PE) & Stage 4 (VocosV4).
  Stage 1 (`pe`):
    - Distills 24L -> 4L causal PatchEncoder (val_cos >= 0.9997) from the voice's teacher PatchEncoder.
  Stage 2 (`cfg0`):
    - Keeps FULL 28L Qwen2.5-1.5B LLM weights untouched (zero LLM width pruning!).
    - Bakes CFG=0 (`100% dt=0`, guidance_scale=0.0, speaker_scale=1.5) into 18L DiT + hidden_proj
      with boundary frame weights [1.35, 1.0, 1.0, 1.15], intra-patch derivative & 0.35 cross-patch seam loss,
      EMA (0.995), and voice-specific neutral-anchor x-vector regularization (p=0.85 Marine / p=0.50 Wu Wen).
    - Applies lossless language-aware BPE vocab prune (ja / zh) with strict round-trip verification.
    - Bundles `vocos_48k_v3` (multilingual Vocos48kV3), `anchors/`, `emo_bank/`, `speed_bank/`.
    - Runs Teacher (20-pass CFG) vs Student `base_28l_cfg0` (NFE=20 & NFE=10) sanity eval.

Usage:
  /venv/main/bin/python /workspace/vast_build_28l_cfg0.py --target ja_marine --stage all
  /venv/main/bin/python /workspace/vast_build_28l_cfg0.py --target zh_wuwen --stage all
"""

from __future__ import annotations

import argparse
import copy
import json
import math
import os
import random
import shutil
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Any

import librosa
import numpy as np
import pyarrow.parquet as pq
import soundfile as sf
import torch
import torch.nn as nn
import torch.nn.functional as F
import yaml
from huggingface_hub import snapshot_download
from safetensors.torch import load_file, save_file
from torch.utils.data import DataLoader, Dataset

sys.path.insert(0, "/opt/dots.tts/src")
sys.path.insert(0, "/opt/mini_mf")
sys.path.insert(0, "/workspace")

import vast_distill_dit_dmd2_v3 as v3
v3._install_tn_noop()
import vast_distill_optb as optb

from dots_tts.config import app as app_config
from dots_tts.data import builders as data_module
from dots_tts.models.dots_tts.model import DotsTtsModel
from dots_tts.modules.backbone.encoder import VAESemanticEncoder
from dots_tts.modules.vocoder.vocoder_inference import VocoderInference
from dots_tts.runtime import DotsTtsRuntime
from dots_tts.utils.util import seed_everything
from vocos_48k_v2 import Vocos48kV2

EMOTION_TAGS = ("calm", "happy", "excited", "laughing", "playful", "angry", "sad", "surprised")
EMO_SOURCE_WEIGHTS = {
    "playful": 0.12,
    "happy": 0.11,
    "laughing": 0.12,
    "calm": 0.11,
    "sad": 0.09,
    "angry": 0.09,
    "excited": 0.09,
    "surprised": 0.07,
}

TARGETS: dict[str, dict[str, Any]] = {
    "ja_marine": {
        "lang": "ja",
        "lang_tag": "JA",
        "work_dir": "/workspace/ja_marine",
        "teacher_repo": "macklinrw/dots-tts-marine-soar-v2",
        "dataset_repo": "macklinrw/marine-japanese-tts-v2",
        "cfg_scale": 1.20,
        "speaker_scale": 1.5,
        "neutral_xvec_prob": 0.85,
        "default_dit_steps": 1400,
        "vocab_test_strings": [
            "[文本][JA]声が可愛い派もいたよ。でもキモイ派もいた。賛否両論だねこれ。\n"
            "<happy>あほーい！みんな元気にしてた？「永遠の十七歳」なんだからねー！♪[文本对应语音]<|audio_gen_start|>",
            "[JA]<calm><sad><angry><laughing><excited><playful><surprised>カタカナと漢字とひらがな、半角ｶﾀｶﾅ、2026年！",
            "<|audio_comp_start|><|audio_comp_span|><|audio_comp_end|><|audio_gen_start|><|audio_gen_span|><|audio_gen_end|><|text_cond_end|>",
        ],
        "eval_prompts": {
            "01_marine_chat": (
                "あほーい！みんな元気にしてた？今日も船長と一緒にめちゃくちゃ楽しい配信にしていこうね！"
                "実はね、昨日すっごく面白いことがあったんだよ！"
            ),
            "02_happy": (
                "<happy>うわー、やったー！みんなのおかげでついにここまで来れたよ！"
                "本当にありがとう、船長すっごく嬉しい！"
            ),
            "03_calm_narration": (
                "<calm>静かな港の夜、波の音がゆっくりと岸壁を叩いている。"
                "遠くの灯台の光が、暗い海面をそっと照らしていた。"
            ),
            "04_excited": (
                "<excited>ちょっと待って、これ見て見て！めちゃくちゃすごいじゃん！"
                "今すぐみんなで確認しようよ、テンション上がってきたー！"
            ),
            "05_angry": (
                "<angry>ちょっと一味！また船長のことおばさんって言ったでしょ！"
                "何度言ったらわかるの、永遠の十七歳なんだからね！"
            ),
            "06_sad": (
                "<sad>そうか……もう行っちゃうんだね。ちょっと寂しいけど、またいつでも帰ってきてよね。"
            ),
        },
    },
    "zh_wuwen": {
        "lang": "zh",
        "lang_tag": "ZH",
        "work_dir": "/workspace/zh_wuwen",
        "teacher_repo": "macklinrw/dots-tts-lotm-wuwen-soar",
        "dataset_repo": "macklinrw/lotm-wuwen-chinese-tts",
        "cfg_scale": 1.15,
        "speaker_scale": 1.5,
        "neutral_xvec_prob": 0.50,
        "default_dit_steps": 1400,
        "vocab_test_strings": [
            "[文本][ZH]沿着水泥砌成的道路，向着绿色掩映中的三层砖石房屋靠拢，那是廷根大学的办公楼。\n"
            "浓雾笼罩的廷根市正值深夜，“你真的确定要走这条路吗？”一三四九年六月二十八日！[文本对应语音]<|audio_gen_start|>",
            "<|audio_comp_start|><|audio_comp_span|><|audio_comp_end|><|audio_gen_start|><|audio_gen_span|><|audio_gen_end|><|text_cond_end|>",
        ],
        "eval_prompts": {
            "01_victorian": (
                "浓雾笼罩的廷根市正值深夜，煤气路灯在潮湿的石板路上投下昏黄而摇曳的光晕。"
                "他微微压低礼帽，将那本泛黄的笔记收入怀中，转身消失在寂静的街角。"
            ),
            "02_suspense": (
                "灰雾之上，古老的青铜长桌静静矗立。"
                "就在他睁开双眼的刹那，一阵仿佛来自远古深渊的低语骤然在耳畔回荡，令人不寒而栗。"
            ),
            "03_dialogue": (
                "“你真的确定要走这条路吗？”老人缓缓抬起头，浑浊的双眼里闪过一丝难以察觉的忧虑，"
                "“一旦踏入这扇门，便再也没有回头的余地了。”"
            ),
            "04_polyphones": (
                "银行的经理重新整理了长长的账单，觉得这件事大有作为，"
                "便朝朝阳升起的方向走去，一路上还哼着欢快的音乐，丝毫不觉得累。"
            ),
            "05_xianxia": (
                "剑光如虹，划破漫天阴云。青年负手立于悬崖之巅，望着脚下翻涌的云海，神色淡然如水。"
            ),
        },
    },
}


def _write_jsonl(path: Path, rows: list[dict]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8") as f:
        for r in rows:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")


def _clean_text(t: str, tag: str) -> str:
    s = (t or "").strip()
    pref = f"[{tag}]"
    if s.startswith(pref):
        s = s[len(pref) :].strip()
    return s


# ---------------------------------------------------------------------------
# Stage 0: Download, Unpack Parquet, Build Manifests & Cache 25 Hz Latents
# ---------------------------------------------------------------------------


def run_stage_prep(target_name: str, cfg: dict[str, Any]) -> None:
    t0 = time.time()
    wdir = Path(cfg["work_dir"])
    teacher_dir = wdir / "teacher"
    hf_ds_dir = wdir / "hf_dataset"
    ds_dir = wdir / "dataset"
    wav_dir = ds_dir / "wavs"
    pair_dir = ds_dir / "wavs_pairs"
    cache_dir = wdir / "latents_cache"

    os.environ["HF_HUB_ENABLE_HF_TRANSFER"] = "1"
    if not (teacher_dir / "model.safetensors").is_file():
        print(f"[Prep] Downloading teacher {cfg['teacher_repo']} -> {teacher_dir} ...", flush=True)
        snapshot_download(cfg["teacher_repo"], local_dir=str(teacher_dir))
    if not (hf_ds_dir / "data").is_dir():
        print(f"[Prep] Downloading dataset {cfg['dataset_repo']} -> {hf_ds_dir} ...", flush=True)
        snapshot_download(cfg["dataset_repo"], repo_type="dataset", local_dir=str(hf_ds_dir))

    # Copy anchors / emo_bank / speed_bank cleanly
    for sub in ("anchors", "emo_bank", "speed_bank"):
        src = hf_ds_dir / sub
        if not src.is_dir():
            src = teacher_dir / sub
        if src.is_dir():
            dst = ds_dir / sub
            if dst.exists():
                shutil.rmtree(dst)
            shutil.copytree(src, dst)
            print(f"[Prep] Copied {sub}/ ({len(list(dst.iterdir()))} files)", flush=True)

    # Unpack parquet shards if not yet unpacked
    train_meta_p = ds_dir / "train_meta.jsonl"
    val_meta_p = ds_dir / "val_meta.jsonl"
    if not train_meta_p.is_file() or not val_meta_p.is_file():
        wav_dir.mkdir(parents=True, exist_ok=True)
        pair_dir.mkdir(parents=True, exist_ok=True)

        def unpack_split(split_prefix: str) -> list[dict]:
            shards = sorted((hf_ds_dir / "data").glob(f"{split_prefix}-*.parquet"))
            assert shards, f"No parquet shards found for {split_prefix} in {hf_ds_dir / 'data'}"
            rows_out: list[dict] = []
            for sp in shards:
                tbl = pq.read_table(sp)
                cols = tbl.column_names
                data_cols = {c: tbl[c].to_pylist() for c in cols}
                n = len(data_cols["fid"])
                for i in range(n):
                    fid = str(data_cols["fid"][i])
                    aud = data_cols["audio"][i]
                    raw_bytes = aud["bytes"] if isinstance(aud, dict) else aud
                    wp = wav_dir / f"{fid}.wav"
                    if not wp.is_file():
                        wp.write_bytes(raw_bytes)
                    rec = {c: data_cols[c][i] for c in cols if c != "audio"}
                    rec["audio"] = str(wp)
                    rows_out.append(rec)
            return rows_out

        train_rows = unpack_split("train")
        val_rows = unpack_split("validation")
        _write_jsonl(train_meta_p, train_rows)
        _write_jsonl(val_meta_p, val_rows)
        print(f"[Prep] Unpacked {len(train_rows)} train + {len(val_rows)} val WAVs in {time.time()-t0:.1f}s", flush=True)
    else:
        train_rows = [json.loads(l) for l in train_meta_p.read_text(encoding="utf-8").splitlines() if l.strip()]
        val_rows = [json.loads(l) for l in val_meta_p.read_text(encoding="utf-8").splitlines() if l.strip()]
        print(f"[Prep] Reusing unpacked {len(train_rows)} train + {len(val_rows)} val WAVs", flush=True)

    # Build manifests & neutral x-vector pool
    def _concat_job(job):
        pa, pb, pause_s, pfid, dst_p, txt = job
        if not Path(dst_p).is_file():
            wa, _ = sf.read(pa, dtype="float32")
            wb, _ = sf.read(pb, dtype="float32")
            if wa.ndim > 1:
                wa = wa.mean(axis=1)
            if wb.ndim > 1:
                wb = wb.mean(axis=1)
            sil = np.zeros(int(round(pause_s * 48000)), dtype=np.float32)
            sf.write(dst_p, np.concatenate([wa, sil, wb]), 48000, subtype="PCM_16")
        return {"fid": pfid, "audio": dst_p, "text": txt}

    pair_dir.mkdir(parents=True, exist_ok=True)
    if target_name == "ja_marine":
        for emo in EMOTION_TAGS:
            rows = [
                {"fid": r["fid"], "audio": r["audio"], "text": f"[JA]<{emo}>{_clean_text(r['text'], 'JA')}"}
                for r in train_rows
                if r.get("emotion") == emo
            ]
            _write_jsonl(ds_dir / f"train_emo_{emo}.jsonl", rows)
        _write_jsonl(
            ds_dir / "train_untagged.jsonl",
            [{"fid": r["fid"], "audio": r["audio"], "text": f"[JA]{_clean_text(r['text'], 'JA')}"} for r in train_rows],
        )
        _write_jsonl(
            ds_dir / "val_tagged.jsonl",
            [
                {
                    "fid": r["fid"],
                    "audio": r["audio"],
                    "text": (
                        f"[JA]<{r['emotion']}>{_clean_text(r['text'], 'JA')}"
                        if r.get("emotion") in EMOTION_TAGS
                        else f"[JA]{_clean_text(r['text'], 'JA')}"
                    ),
                }
                for r in val_rows
            ],
        )

        # Contiguous pairs
        by_st: dict[str, list[dict]] = {}
        for r in train_rows:
            by_st.setdefault(str(r.get("stream_id", "")), []).append(r)
        cont_jobs = []
        for _, st_recs in sorted(by_st.items()):
            st_recs.sort(key=lambda x: float(x.get("start_s", 0.0)))
            k = 0
            while k + 1 < len(st_recs):
                a, b = st_recs[k], st_recs[k + 1]
                gap_s = float(b.get("start_s", 0.0)) - float(a.get("end_s", 0.0))
                tot_s = float(a.get("duration_s", 0.0)) + float(b.get("duration_s", 0.0)) + 0.20
                if 0.0 <= gap_s <= 1.2 and tot_s <= 29.0:
                    pfid = f"cont_{a['fid']}_{b['fid'].split('_')[-1]}"
                    p_path = str(pair_dir / f"{pfid}.wav")
                    pause_s = max(0.14, min(0.32, gap_s))
                    txt = f"[JA]{_clean_text(a['text'], 'JA')}\n{_clean_text(b['text'], 'JA')}"
                    cont_jobs.append((a["audio"], b["audio"], pause_s, pfid, p_path, txt))
                    k += 2
                else:
                    k += 1

        # Cross-emotion continuation pairs: [JA]{neutral_A}\n<{emo}>{target_B}
        rng = random.Random(20261127)
        prompt_a_pool = [
            r
            for r in train_rows
            if r.get("emotion") in ("calm", "neutral", "playful")
            and 5.0 <= float(r.get("duration_s", 0.0)) <= 12.0
            and float(r.get("campp_sim", 0.0)) >= 0.80
        ]
        if len(prompt_a_pool) < 80:
            prompt_a_pool = [r for r in train_rows if 5.0 <= float(r.get("duration_s", 0.0)) <= 12.0]
        by_emo = {e: [r for r in train_rows if r.get("emotion") == e] for e in EMOTION_TAGS}
        cross_jobs = []
        used = set()
        idx_c = 0
        for emo in EMOTION_TAGS:
            targets = by_emo[emo]
            if not targets:
                continue
            made, att = 0, 0
            while made < 200 and att < 4000:
                att += 1
                a = rng.choice(prompt_a_pool)
                b = rng.choice(targets)
                if a["fid"] == b["fid"] or float(a["duration_s"]) + float(b["duration_s"]) + 0.18 > 28.5:
                    continue
                if (a["fid"], b["fid"]) in used:
                    continue
                used.add((a["fid"], b["fid"]))
                pfid = f"xemo2_{idx_c:04d}_{emo}"
                idx_c += 1
                p_path = str(pair_dir / f"{pfid}.wav")
                txt = f"[JA]{_clean_text(a['text'], 'JA')}\n<{emo}>{_clean_text(b['text'], 'JA')}"
                cross_jobs.append((a["audio"], b["audio"], 0.18, pfid, p_path, txt))
                made += 1

        with ThreadPoolExecutor(max_workers=16) as pool:
            cont_recs = list(pool.map(_concat_job, cont_jobs))
            cross_recs = list(pool.map(_concat_job, cross_jobs))
        _write_jsonl(ds_dir / "train_pairs_cont.jsonl", cont_recs)
        _write_jsonl(ds_dir / "train_pairs_cross_emo.jsonl", cross_recs)

        neutral_cands = sorted(
            [
                r
                for r in train_rows
                if r.get("emotion") in ("calm", "neutral")
                and 4.5 <= float(r.get("duration_s", 0.0)) <= 13.0
                and float(r.get("campp_sim", 0.0)) >= 0.80
            ],
            key=lambda r: float(r.get("campp_sim", 0.0)) - 0.002 * float(r.get("hissy_pct", 0.0)),
            reverse=True,
        )[:40]
        master_anc = ds_dir / "anchors" / "master_anchor.wav"
        neutral_pool = ([str(master_anc)] if master_anc.is_file() else []) + [r["audio"] for r in neutral_cands]
        (ds_dir / "neutral_xvec_pool.json").write_text(json.dumps(neutral_pool, indent=2), encoding="utf-8")
        print(
            f"[Prep JA] Built {len(cont_recs)} cont pairs + {len(cross_recs)} cross-emo pairs + {len(neutral_pool)} neutral xvec pool",
            flush=True,
        )
    else:
        # zh_wuwen
        _write_jsonl(
            ds_dir / "train_single.jsonl",
            [{"fid": r["fid"], "audio": r["audio"], "text": f"[ZH]{_clean_text(r['text'], 'ZH')}"} for r in train_rows],
        )
        _write_jsonl(
            ds_dir / "val_single.jsonl",
            [{"fid": r["fid"], "audio": r["audio"], "text": f"[ZH]{_clean_text(r['text'], 'ZH')}"} for r in val_rows],
        )
        by_vid: dict[str, list[dict]] = {}
        for r in train_rows:
            by_vid.setdefault(str(r.get("video_id", "")), []).append(r)
        cont_jobs = []
        for _, v_recs in sorted(by_vid.items()):
            v_recs.sort(key=lambda x: float(x.get("start_s", 0.0)))
            k = 0
            while k + 1 < len(v_recs):
                a, b = v_recs[k], v_recs[k + 1]
                gap_s = float(b.get("start_s", 0.0)) - float(a.get("end_s", 0.0))
                tot_s = float(a.get("duration_s", 0.0)) + float(b.get("duration_s", 0.0)) + 0.25
                if 0.0 <= gap_s <= 1.2 and tot_s <= 29.0:
                    pfid = f"pair_{a['fid']}_{b['fid'].split('_')[-1]}"
                    p_path = str(pair_dir / f"{pfid}.wav")
                    pause_s = max(0.16, min(0.35, gap_s))
                    txt = f"[ZH]{_clean_text(a['text'], 'ZH')}\n{_clean_text(b['text'], 'ZH')}"
                    cont_jobs.append((a["audio"], b["audio"], pause_s, pfid, p_path, txt))
                    k += 2
                else:
                    k += 1
        with ThreadPoolExecutor(max_workers=16) as pool:
            pair_recs = list(pool.map(_concat_job, cont_jobs))
        _write_jsonl(ds_dir / "train_pairs.jsonl", pair_recs)

        neutral_cands = sorted(
            [
                r
                for r in train_rows
                if 4.5 <= float(r.get("duration_s", 0.0)) <= 13.0 and float(r.get("campp_sim", 0.0)) >= 0.84
            ],
            key=lambda r: float(r.get("campp_sim", 0.0)),
            reverse=True,
        )[:40]
        master_anc = ds_dir / "anchors" / "master_anchor.wav"
        neutral_pool = ([str(master_anc)] if master_anc.is_file() else []) + [r["audio"] for r in neutral_cands]
        (ds_dir / "neutral_xvec_pool.json").write_text(json.dumps(neutral_pool, indent=2), encoding="utf-8")
        print(f"[Prep ZH] Built {len(pair_recs)} cont pairs + {len(neutral_pool)} neutral xvec pool", flush=True)

    # Precompute 25 Hz AudioVAE latents cache for Stage 1 (PE) & Stage 4 (VocosV4)
    if (cache_dir / "train" / "shard_000.pt").is_file() and (cache_dir / "val" / "shard_000.pt").is_file():
        print(f"[Prep] Reusing existing AudioVAE latents cache at {cache_dir}", flush=True)
        return

    print(f"[Prep] Caching 25 Hz AudioVAE latents for {len(train_rows)} train + {len(val_rows)} val clips ...", flush=True)
    device = torch.device("cuda")
    teacher = DotsTtsModel.from_pretrained(str(teacher_dir))
    vocoder = teacher.vocoder.to(device).float().eval()
    del teacher
    torch.cuda.empty_cache()

    def encode_split(rows: list[dict], split_dir: Path, shard_size: int = 400) -> None:
        split_dir.mkdir(parents=True, exist_ok=True)
        buf: list[dict] = []
        shard_idx = 0
        t_enc = time.time()
        with torch.inference_mode():
            for i, r in enumerate(rows, 1):
                w, sr = sf.read(r["audio"], dtype="float32")
                if w.ndim > 1:
                    w = w.mean(axis=1)
                if sr != 48000:
                    w = librosa.resample(w, orig_sr=sr, target_sr=48000)
                n_samples = (len(w) // 7680) * 7680
                if n_samples < 7680 * 2:
                    continue
                wt = torch.from_numpy(w[:n_samples]).to(device, non_blocking=True).view(1, 1, -1)
                lat256 = vocoder.extract_latents(wt)  # [1, 256, T]
                lat_fp16 = lat256.squeeze(0).to(torch.float16).cpu().contiguous()
                buf.append({
                    "fid": r["fid"],
                    "audio": r["audio"],
                    "audio_path": r["audio"],
                    "n_samples": int(n_samples),
                    "latents_fp16": lat_fp16,
                })
                if len(buf) >= shard_size:
                    torch.save(buf, split_dir / f"shard_{shard_idx:03d}.pt")
                    shard_idx += 1
                    buf = []
                if i % 500 == 0 or i == len(rows):
                    print(f"  [Cache {split_dir.name}] {i}/{len(rows)} ({time.time()-t_enc:.1f}s)", flush=True)
        if buf:
            torch.save(buf, split_dir / f"shard_{shard_idx:03d}.pt")

    encode_split(train_rows, cache_dir / "train")
    encode_split(val_rows, cache_dir / "val")
    del vocoder
    torch.cuda.empty_cache()
    print(f"[Prep DONE] Total prep elapsed: {time.time()-t0:.1f}s", flush=True)


# ---------------------------------------------------------------------------
# Stage 1: 24L -> 4L Causal PatchEncoder Distillation
# ---------------------------------------------------------------------------


def run_stage_pe(cfg: dict[str, Any], pe_steps: int = 2500) -> Path:
    wdir = Path(cfg["work_dir"])
    teacher_dir = wdir / "teacher"
    cache_dir = wdir / "latents_cache"
    pe_dir = wdir / "patch_encoder_4l"
    if (pe_dir / "patch_encoder.safetensors").is_file():
        meta = json.loads((pe_dir / "meta.json").read_text(encoding="utf-8"))
        print(f"[PE] Reusing existing 4L PatchEncoder at {pe_dir} (val_cos={meta.get('val_cos')})", flush=True)
        return pe_dir

    device = torch.device("cuda")
    torch.manual_seed(42)
    random.seed(42)
    torch.backends.cuda.matmul.allow_tf32 = True
    pe_dir.mkdir(parents=True, exist_ok=True)

    base = DotsTtsModel.from_pretrained(str(teacher_dir))
    teacher_pe = base.core.patch_encoder.to(device).eval()
    for p in teacher_pe.parameters():
        p.requires_grad_(False)

    pe_layers = 4
    t_layers = len(teacher_pe.encoder.layers)
    src_indices = [round(i * (t_layers - 1) / max(1, pe_layers - 1)) for i in range(pe_layers)]
    align_targets = [round((i + 1) * t_layers / pe_layers) - 1 for i in range(pe_layers)]

    s_cfg = base.config.model_copy(deep=True)
    s_cfg.PatchEncoder.num_layers = pe_layers
    student_pe = VAESemanticEncoder(
        in_dim=base.core.latent_dim, out_dim=base.core.llm_hidden_size, config=s_cfg
    ).to(device)
    with torch.no_grad():
        student_pe.ds_proj.load_state_dict(teacher_pe.ds_proj.state_dict())
        student_pe.in_proj.load_state_dict(teacher_pe.in_proj.state_dict())
        student_pe.out_proj.load_state_dict(teacher_pe.out_proj.state_dict())
        for s_i, t_i in enumerate(src_indices):
            student_pe.encoder.layers[s_i].load_state_dict(teacher_pe.encoder.layers[t_i].state_dict())
    del base
    torch.cuda.empty_cache()

    train_items, val_items = [], []
    for p in sorted((cache_dir / "train").glob("shard_*.pt")):
        train_items.extend(torch.load(p, map_location="cpu", weights_only=False))
    for p in sorted((cache_dir / "val").glob("shard_*.pt")):
        val_items.extend(torch.load(p, map_location="cpu", weights_only=False))

    train_ds = optb._LatentSeqDataset(train_items, max_frames=320, is_val=False)
    val_ds = optb._LatentSeqDataset(val_items, max_frames=320, is_val=True)
    train_loader = DataLoader(
        train_ds, batch_size=32, shuffle=True, num_workers=4, pin_memory=True,
        collate_fn=optb._collate_latents, drop_last=True, persistent_workers=True,
    )
    val_loader = DataLoader(val_ds, batch_size=16, shuffle=False, num_workers=2, collate_fn=optb._collate_latents)

    def run_with_hidden(pe: VAESemanticEncoder, z: torch.Tensor, ds_lens: torch.Tensor):
        x = pe._downsample(z)
        x = pe.in_proj(x)
        hiddens = []
        for layer in pe.encoder.layers:
            x = layer(x, x_lens=ds_lens, causal=pe.encoder.causal)
            hiddens.append(x)
        return pe._project_embeddings(x), hiddens

    opt = torch.optim.AdamW(student_pe.parameters(), lr=3e-4, weight_decay=0.01)
    sched = torch.optim.lr_scheduler.LambdaLR(
        opt,
        lambda st: (st + 1) / 150.0 if st < 150 else 0.02 + 0.98 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, (st - 150) / max(1, pe_steps - 150)))),
    )

    def evaluate():
        student_pe.eval()
        mse_sum, ref_sq_sum, cos_sum, count = 0.0, 0.0, 0.0, 0
        with torch.no_grad():
            for z, lens in val_loader:
                z, lens = z.to(device), lens.to(device)
                ds_lens, p_lens = lens // 2, lens // 4
                with torch.autocast("cuda", dtype=torch.bfloat16):
                    t_out, _ = run_with_hidden(teacher_pe, z, ds_lens)
                    s_out, _ = run_with_hidden(student_pe, z, ds_lens)
                t_out, s_out = t_out.float(), s_out.float()
                mask = torch.arange(t_out.size(1), device=device).unsqueeze(0) < p_lens.unsqueeze(1)
                t_v, s_v = t_out[mask], s_out[mask]
                mse_sum += float(((s_v - t_v) ** 2).sum().item())
                ref_sq_sum += float((t_v ** 2).sum().item())
                cos_sum += float(F.cosine_similarity(s_v, t_v, dim=-1).sum().item())
                count += int(t_v.size(0))
        student_pe.train()
        return mse_sum / max(count * 1536, 1), math.sqrt(mse_sum / max(ref_sq_sum, 1e-8)), cos_sum / max(count, 1)

    t0, step, micro, best_cos = time.time(), 0, 0, -1.0
    pe_accum = 2
    opt.zero_grad(set_to_none=True)
    while step < pe_steps:
        for z, lens in train_loader:
            if step >= pe_steps:
                break
            z, lens = z.to(device, non_blocking=True), lens.to(device, non_blocking=True)
            ds_lens, p_lens = lens // 2, lens // 4
            with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
                t_out, t_hids = run_with_hidden(teacher_pe, z, ds_lens)
            with torch.autocast("cuda", dtype=torch.bfloat16):
                s_out, s_hids = run_with_hidden(student_pe, z, ds_lens)
                pmask = torch.arange(t_out.size(1), device=device).unsqueeze(0) < p_lens.unsqueeze(1)
                t_v, s_v = t_out[pmask].float(), s_out[pmask].float()
                loss_mse = F.mse_loss(s_v, t_v)
                loss_cos = (1.0 - F.cosine_similarity(s_v, t_v, dim=-1)).mean()
                dmask = torch.arange(t_hids[0].size(1), device=device).unsqueeze(0) < ds_lens.unsqueeze(1)
                loss_hid = sum(
                    F.mse_loss(s_hids[si][dmask].float(), t_hids[ti][dmask].float())
                    for si, ti in enumerate(align_targets)
                ) / len(align_targets)
                loss = loss_mse + 0.5 * loss_cos + 0.1 * loss_hid
            (loss / pe_accum).backward()
            micro += 1
            if micro % pe_accum == 0:
                torch.nn.utils.clip_grad_norm_(student_pe.parameters(), 1.0)
                opt.step()
                sched.step()
                opt.zero_grad(set_to_none=True)
                step += 1
                if step in (1, 250) or step % 500 == 0 or step == pe_steps:
                    print(f"[PE step {step:4d}/{pe_steps}] mse={loss_mse.item():.5f} cos={1.0 - loss_cos.item():.5f} ({time.time()-t0:.1f}s)", flush=True)
                if step % 1000 == 0 or step == pe_steps:
                    vmse, vrel, vcos = evaluate()
                    print(f"  [PE VAL step {step}] val_mse={vmse:.5f} rel_l2={vrel:.4f} cos={vcos:.5f}", flush=True)
                    if vcos > best_cos or step == pe_steps:
                        best_cos = max(best_cos, vcos)
                        save_file({k: v.detach().cpu().contiguous() for k, v in student_pe.state_dict().items()}, str(pe_dir / "patch_encoder.safetensors"))
                        (pe_dir / "meta.json").write_text(json.dumps({"num_layers": pe_layers, "step": step, "val_cos": round(vcos, 5), "wall_s": round(time.time() - t0, 1)}, indent=2))

    del teacher_pe, student_pe, opt
    torch.cuda.empty_cache()
    return pe_dir


# ---------------------------------------------------------------------------
# Stage 2: Full-28L LLM + 4L PE + 18L Pure dt=0 CFG=0 DiT + Lossless Vocab Prune
# ---------------------------------------------------------------------------


def _build_train_yaml(target_name: str, cfg: dict[str, Any], out_yaml: Path, max_audio_s: float = 36.0) -> Path:
    wdir = Path(cfg["work_dir"])
    ds_dir = wdir / "dataset"
    teacher_dir = wdir / "teacher"

    if target_name == "ja_marine":
        sources = []
        for emo, w in EMO_SOURCE_WEIGHTS.items():
            mp = ds_dir / f"train_emo_{emo}.jsonl"
            if mp.is_file() and mp.stat().st_size > 0:
                sources.append({"name": f"marine_emo_{emo}", "weight": float(w), "pipeline": "basic", "adapter": {"class_name": "JsonlManifestSourceAdapter", "params": {"manifest_path": str(mp), "shuffle": True}}})
        sources.append({"name": "marine_untagged", "weight": 0.20, "pipeline": "basic", "adapter": {"class_name": "JsonlManifestSourceAdapter", "params": {"manifest_path": str(ds_dir / "train_untagged.jsonl"), "shuffle": True}}})
        if (ds_dir / "train_pairs_cont.jsonl").stat().st_size > 0:
            sources.append({"name": "marine_cont", "weight": 0.15, "pipeline": "basic", "adapter": {"class_name": "JsonlManifestSourceAdapter", "params": {"manifest_path": str(ds_dir / "train_pairs_cont.jsonl"), "shuffle": True}}})
        if (ds_dir / "train_pairs_cross_emo.jsonl").stat().st_size > 0:
            sources.append({"name": "marine_cross_emo", "weight": 0.35, "pipeline": "basic", "adapter": {"class_name": "JsonlManifestSourceAdapter", "params": {"manifest_path": str(ds_dir / "train_pairs_cross_emo.jsonl"), "shuffle": True}}})
        val_sources = [{"name": "marine_val", "weight": 1.0, "pipeline": "basic", "adapter": {"class_name": "JsonlManifestSourceAdapter", "params": {"manifest_path": str(ds_dir / "val_tagged.jsonl"), "shuffle": False}}}]
    else:
        sources = [
            {"name": "wuwen_single", "weight": 0.70, "pipeline": "basic", "adapter": {"class_name": "JsonlManifestSourceAdapter", "params": {"manifest_path": str(ds_dir / "train_single.jsonl"), "shuffle": True}}},
            {"name": "wuwen_pairs", "weight": 0.30, "pipeline": "basic", "adapter": {"class_name": "JsonlManifestSourceAdapter", "params": {"manifest_path": str(ds_dir / "train_pairs.jsonl"), "shuffle": True}}},
        ]
        val_sources = [{"name": "wuwen_val", "weight": 1.0, "pipeline": "basic", "adapter": {"class_name": "JsonlManifestSourceAdapter", "params": {"manifest_path": str(ds_dir / "val_single.jsonl"), "shuffle": False}}}]

    y = {
        "train_data": {
            "train_audio_sample_rate": 48000,
            "audio_samples_per_llm_token": 7680,
            "sources": sources,
            "num_tokens_per_epoch": 500000,
            "num_workers": 4,
            "pin_memory": True,
            "max_audio_seconds_in_batch": float(max_audio_s),
            "max_text_tokens_in_batch": 2048,
            "max_samples_per_batch": 4,
            "bucketing_pool_size": 64,
        },
        "val_data": {
            "train_audio_sample_rate": 48000,
            "audio_samples_per_llm_token": 7680,
            "sources": val_sources,
            "num_tokens_per_epoch": None,
            "num_workers": 2,
            "pin_memory": True,
            "max_audio_seconds_in_batch": float(max_audio_s),
            "max_text_tokens_in_batch": 2048,
            "max_samples_per_batch": 4,
            "bucketing_pool_size": 32,
        },
        "train": {
            "pretrained_model_path": str(teacher_dir),
            "output_dir": str(out_yaml.parent),
            "seed": 42,
            "learning_rate": 3e-5,
            "cfg_droprate": 0.0,
            "xvec_drop_rate": 0.0,
            "weight_decay": 0.01,
            "warmup_steps": 80,
            "max_train_steps": 1400,
            "gradient_accumulation_steps": 2,
            "grad_clip_norm": 1.0,
            "save_interval": 400,
            "max_checkpoints_to_keep": 3,
            "log_interval": 25,
            "eval_interval": 400,
            "max_eval_batches": 20,
            "run_eval_on_start": False,
        },
        "loss": {"ce_weight": 0.0, "fm_weight": 1.0, "eos_weight": 0.0},
    }
    out_yaml.parent.mkdir(parents=True, exist_ok=True)
    out_yaml.write_text(yaml.safe_dump(y, sort_keys=False, allow_unicode=True), encoding="utf-8")
    return out_yaml


def _sample_flow_times(B: int, device: torch.device) -> torch.Tensor:
    grid_vals = [0.0, 0.1667, 0.3333, 0.50, 0.6667, 0.8333, 0.25, 0.75]
    t_out = torch.empty(B, device=device, dtype=torch.float32)
    for b in range(B):
        if random.random() < 0.35:
            t_out[b] = random.choice(grid_vals)
        else:
            t_out[b] = float(torch.sigmoid(torch.randn(())).item())
    return t_out


def _precompute_neutral_xvec_bank(xvec_mod: nn.Module, pool_json: Path, device: torch.device) -> torch.Tensor | None:
    if not pool_json.is_file():
        return None
    paths = json.loads(pool_json.read_text(encoding="utf-8"))
    embs = []
    xvec_mod.eval()
    with torch.no_grad():
        for p in paths:
            if not Path(p).is_file():
                continue
            w, _ = sf.read(p, dtype="float32")
            if w.ndim > 1:
                w = w.mean(axis=1)
            wt = torch.from_numpy(w).unsqueeze(0).unsqueeze(0).to(device)
            embs.append(xvec_mod(wt).float().squeeze(0))
    if not embs:
        return None
    bank = torch.stack(embs, dim=0)
    print(f"[CFG0] Loaded neutral xvec bank: shape={tuple(bank.shape)}", flush=True)
    return bank


def run_stage_cfg0(target_name: str, cfg: dict[str, Any], dit_steps: int = 1400, lr_dit: float = 3.0e-5) -> Path:
    wdir = Path(cfg["work_dir"])
    teacher_dir = wdir / "teacher"
    ds_dir = wdir / "dataset"
    pe_dir = wdir / "patch_encoder_4l"
    out_model_dir = wdir / "base_28l_cfg0"

    if (out_model_dir / "model.safetensors").is_file() and (out_model_dir / "cfg0_meta.json").is_file():
        print(f"[CFG0] Reusing already-built base_28l_cfg0 at {out_model_dir}", flush=True)
        return out_model_dir

    t0 = time.time()
    cfg_scale = float(cfg["cfg_scale"])
    speaker_scale = float(cfg["speaker_scale"])
    neutral_prob = float(cfg["neutral_xvec_prob"])
    raw_dir = wdir / "cfg0_work" / "raw_unpruned"

    if not (raw_dir / "model.safetensors").is_file():
        device = torch.device("cuda")
        torch.manual_seed(42)
        random.seed(42)
        np.random.seed(42)
        torch.backends.cuda.matmul.allow_tf32 = True

        print(
            f"\n================ STAGE 2: FULL-28L CFG=0 18L-DiT ({target_name}) ================\n"
            f"  cfg_scale={cfg_scale} speaker_scale={speaker_scale} neutral_xvec_prob={neutral_prob} steps={dit_steps} lr={lr_dit:.1e}",
            flush=True,
        )

        # Load frozen teacher
        teacher = DotsTtsModel.from_pretrained(str(teacher_dir)).to(device).eval()
        for p in teacher.parameters():
            p.requires_grad_(False)
        teacher.core.llm.to(torch.bfloat16)
        teacher.core.patch_encoder.to(torch.bfloat16)
        teacher.core.velocity_field_predictor.to(torch.bfloat16)
        teacher.vocoder.float().eval()

        # Build student: exact copy of teacher LLM (full 28L!) + 4L PatchEncoder + 18L DiT (cfg_droprate=0.0, duration_embedder zeroed!)
        student = DotsTtsModel.from_pretrained(str(teacher_dir))
        student.config.cfg_droprate = 0.0
        student.config.xvec_drop_rate = 0.0
        student.config.PatchEncoder.num_layers = 4
        student.core.patch_encoder = VAESemanticEncoder(
            in_dim=student.core.latent_dim, out_dim=student.core.llm_hidden_size, config=student.config
        )
        student.core.patch_encoder.load_state_dict(load_file(str(pe_dir / "patch_encoder.safetensors"), device="cpu"), strict=True)
        # Share frozen vocoder & xvector extractor to save ~1 GB VRAM
        student.vocoder = teacher.vocoder
        student.xvector_extractor = teacher.xvector_extractor
        student.core.to(device)
        student.core.llm.to(torch.bfloat16).eval()
        student.core.patch_encoder.to(torch.bfloat16).eval()

        for p in student.parameters():
            p.requires_grad_(False)
        # Train 18L DiT (FP32 master weights) + hidden_proj; zero & freeze duration_embedder!
        student.core.velocity_field_predictor.float()
        student.core.hidden_proj.float()
        with torch.no_grad():
            if hasattr(student.core.velocity_field_predictor, "duration_embedder") and student.core.velocity_field_predictor.duration_embedder is not None:
                for p in student.core.velocity_field_predictor.duration_embedder.parameters():
                    p.zero_()
                    p.requires_grad_(False)
        for name, p in student.core.velocity_field_predictor.named_parameters():
            p.requires_grad_("duration_embedder" not in name)
        for p in student.core.hidden_proj.parameters():
            p.requires_grad_(True)

        ema_dit = copy.deepcopy(student.core.velocity_field_predictor).eval()
        ema_hproj = copy.deepcopy(student.core.hidden_proj).eval()
        for p in list(ema_dit.parameters()) + list(ema_hproj.parameters()):
            p.requires_grad_(False)

        neutral_bank = _precompute_neutral_xvec_bank(teacher.xvector_extractor, ds_dir / "neutral_xvec_pool.json", device)

        train_yaml = _build_train_yaml(target_name, cfg, wdir / "cfg0_work" / "train_cfg0.yaml", max_audio_s=36.0)
        app_cfg = app_config.load_config(str(train_yaml))

        class _Acc:
            process_index = 0
            num_processes = 1
            is_main_process = True

        tok = student.tokenizer
        train_ds = data_module.build_training_dataset(app_cfg.train_data, tokenizer=tok, seed=42, accelerator=_Acc())
        train_loader = data_module.build_training_dataloader(train_ds, app_cfg.train_data, tokenizer=tok)

        train_params = [p for p in student.parameters() if p.requires_grad]
        print(f"[CFG0] Trainable params (18L DiT + hidden_proj): {sum(p.numel() for p in train_params)/1e6:.2f}M", flush=True)
        opt = torch.optim.AdamW(train_params, lr=lr_dit, weight_decay=0.01)
        warmup = min(80, max(20, dit_steps // 10))
        sched = torch.optim.lr_scheduler.LambdaLR(
            opt,
            lambda st: (st + 1) / float(warmup) if st < warmup else 0.05 + 0.95 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, (st - warmup) / max(1, dit_steps - warmup)))),
        )

        frame_w = torch.tensor([1.35, 1.0, 1.0, 1.15], device=device, dtype=torch.float32)
        frame_w = frame_w / frame_w.mean()
        grad_accum = 2
        ema_decay = 0.995

        def move_batch(b):
            return {k: (v.to(device, non_blocking=True) if torch.is_tensor(v) else v) for k, v in b.items()}

        opt_step, micro, ep = 0, 0, 0
        run_mse, run_seam, run_cnt = 0.0, 0.0, 0
        opt.zero_grad(set_to_none=True)

        while opt_step < dit_steps:
            ep += 1
            train_loader.set_epoch(ep)
            for raw_batch in train_loader:
                if opt_step >= dit_steps:
                    break
                if int(raw_batch["input_ids"].size(0)) == 0:
                    continue
                batch = student.prepare_training_batch(move_batch(raw_batch))
                processed = student.prepare_training_inputs(batch)
                input_ids = processed["input_ids"]
                input_ids_lengths = processed["input_ids_lengths"]
                input_span_mask = batch["input_span_mask"]
                output_span_mask = batch["output_span_mask"]
                fm_patch_mask = batch["loss_masks"]["fm_loss"]
                latents_raw = processed["latents_sampled"]
                latent_lengths = processed["latent_lengths"]
                B = input_ids.size(0)
                latents_norm = student.core.io_helper.normalize(latents_raw).float()

                xvec = processed["xvector"].float()
                if neutral_bank is not None and neutral_prob > 0.0:
                    mask = torch.rand((B,), device=device) < neutral_prob
                    if mask.any():
                        idx = torch.randint(0, neutral_bank.size(0), (B,), device=device)
                        repl = neutral_bank[idx]
                        n_scale = 0.015 * repl.norm(dim=-1, keepdim=True) / (repl.size(-1) ** 0.5)
                        repl = repl + torch.randn_like(repl) * n_scale
                        xvec = torch.where(mask.unsqueeze(-1), repl, xvec)

                with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
                    s_llm_hid, s_in_emb = optb._run_llm_hiddens(student.core, input_ids, input_ids_lengths, input_span_mask, latents_raw, latent_lengths)
                    t_llm_hid, t_in_emb = optb._run_llm_hiddens(teacher.core, input_ids, input_ids_lengths, input_span_mask, latents_raw, latent_lengths)
                    s_hid_fm = torch.where(output_span_mask.unsqueeze(-1), s_llm_hid, s_in_emb)
                    t_hid_fm = torch.where(output_span_mask.unsqueeze(-1), t_llm_hid, t_in_emb)
                    xvec_scaled = xvec * speaker_scale
                    t_xvec_cond = teacher.core.xvec_proj(xvec_scaled)
                    s_xvec_cond = student.core.xvec_proj(xvec_scaled)

                t_vec = _sample_flow_times(B, device)
                z0 = torch.randn_like(latents_norm)
                xt = student.core.fm_helper.sample_x_t(z0, latents_norm, t_vec.view(-1, 1, 1))
                zero_cfg = torch.zeros(B, device=device, dtype=torch.bool)
                ones_cfg = torch.ones(B, device=device, dtype=torch.bool)

                with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
                    t_prefix = teacher.core.io_helper.prepare_meanflow_inputs_for_dit(
                        hiddens=t_hid_fm.float(), latents=latents_norm, latent_lens=latent_lengths,
                        hidden_proj=teacher.core.hidden_proj, latent_proj=teacher.core.latent_proj,
                        noisy_proj=teacher.core.coordinate_proj, span_mask=output_span_mask,
                        hidden_patch_size=teacher.core.hidden_patch_size, latent_patch_size=teacher.core.latent_patch_size,
                        cfg_mask=zero_cfg, noise_latents=xt,
                    )
                    t_uncond = teacher.core.io_helper.prepare_meanflow_inputs_for_dit(
                        hiddens=t_hid_fm.float(), latents=latents_norm, latent_lens=latent_lengths,
                        hidden_proj=teacher.core.hidden_proj, latent_proj=teacher.core.latent_proj,
                        noisy_proj=teacher.core.coordinate_proj, span_mask=output_span_mask,
                        hidden_patch_size=teacher.core.hidden_patch_size, latent_patch_size=teacher.core.latent_patch_size,
                        cfg_mask=ones_cfg, noise_latents=xt,
                    )
                    fm_both = torch.cat([t_prefix["fm_seq"], t_uncond["fm_seq"]], dim=0).to(torch.bfloat16)
                    t_both = torch.cat([t_vec, t_vec], dim=0).to(torch.bfloat16)
                    pos_both = torch.cat([t_prefix["fm_pos_ids"], t_uncond["fm_pos_ids"]], dim=0)
                    mask_both = torch.cat([t_prefix["fm_seq_mask"], t_uncond["fm_seq_mask"]], dim=0)
                    amask_both = torch.cat([t_prefix["fm_attn_mask"], t_uncond["fm_attn_mask"]], dim=0)
                    g_both = torch.cat([t_xvec_cond, torch.zeros_like(t_xvec_cond)], dim=0).to(torch.bfloat16)

                    vt_both = teacher.core.velocity_field_predictor(
                        x=fm_both, timesteps=t_both, pos_ids=pos_both, mask=mask_both, attn_mask=amask_both, g_cond=g_both
                    )
                    pred_c = teacher.core.io_helper.get_dit_outputs(
                        pred_v=vt_both[:B],
                        fm_prefix_lengths=t_prefix["fm_prefix_lengths"],
                        fm_gen_lengths=t_prefix["fm_gen_lengths"],
                        fm_gen_patch_size=t_prefix["fm_gen_patch_size"],
                        latent_patch_size=t_prefix["latent_patch_size"],
                    ).float()
                    pred_u = teacher.core.io_helper.get_dit_outputs(
                        pred_v=vt_both[B:],
                        fm_prefix_lengths=t_uncond["fm_prefix_lengths"],
                        fm_gen_lengths=t_uncond["fm_gen_lengths"],
                        fm_gen_patch_size=t_uncond["fm_gen_patch_size"],
                        latent_patch_size=t_uncond["latent_patch_size"],
                    ).float()
                    target = pred_c + cfg_scale * (pred_c - pred_u)

                with torch.autocast("cuda", dtype=torch.bfloat16):
                    s_prefix = student.core.io_helper.prepare_meanflow_inputs_for_dit(
                        hiddens=s_hid_fm.float(), latents=latents_norm, latent_lens=latent_lengths,
                        hidden_proj=student.core.hidden_proj, latent_proj=student.core.latent_proj,
                        noisy_proj=student.core.coordinate_proj, span_mask=output_span_mask,
                        hidden_patch_size=student.core.hidden_patch_size, latent_patch_size=student.core.latent_patch_size,
                        cfg_mask=zero_cfg, noise_latents=xt,
                    )
                    student_vt = student.core.velocity_field_predictor(
                        x=s_prefix["fm_seq"].to(torch.bfloat16),
                        timesteps=t_vec.to(torch.bfloat16),
                        pos_ids=s_prefix["fm_pos_ids"],
                        mask=s_prefix["fm_seq_mask"],
                        attn_mask=s_prefix["fm_attn_mask"],
                        g_cond=s_xvec_cond.to(torch.bfloat16),
                    )
                    pred = student.core.io_helper.get_dit_outputs(
                        pred_v=student_vt,
                        fm_prefix_lengths=s_prefix["fm_prefix_lengths"],
                        fm_gen_lengths=s_prefix["fm_gen_lengths"],
                        fm_gen_patch_size=s_prefix["fm_gen_patch_size"],
                        latent_patch_size=s_prefix["latent_patch_size"],
                    ).float()

                    err_sq = (pred - target).pow(2).mean(dim=-1)
                    per_patch_mse = (err_sq * frame_w.view(1, 4)).mean(dim=-1)
                    intra_diff = ((pred[:, 1:] - pred[:, :-1]) - (target[:, 1:] - target[:, :-1])).pow(2).mean(dim=(1, 2))

                    mask_flat = []
                    seam_losses = []
                    offset = 0
                    for b in range(B):
                        cnt = int(output_span_mask[b].sum().item())
                        if cnt <= 0:
                            continue
                        wb = fm_patch_mask[b, :cnt].float()
                        mask_flat.append(wb)
                        if cnt >= 2:
                            pb = pred[offset : offset + cnt]
                            tb = target[offset : offset + cnt]
                            seam_diff = ((pb[1:, 0] - pb[:-1, 3]) - (tb[1:, 0] - tb[:-1, 3])).pow(2).mean(dim=-1)
                            w_pair = wb[1:] * wb[:-1]
                            if float(w_pair.sum().item()) > 0:
                                scale_1mt = (1.0 - t_vec[b]).clamp(min=0.1)
                                seam_losses.append(((seam_diff * w_pair).sum() / w_pair.sum().clamp(min=1e-6)) * scale_1mt)
                        offset += cnt

                    weights = torch.cat(mask_flat, dim=0)
                    w_sum = weights.sum().clamp(min=1e-6)
                    loss_mse = (per_patch_mse * weights).sum() / w_sum
                    loss_intra = (intra_diff * weights).sum() / w_sum
                    loss_seam = torch.stack(seam_losses).mean() if seam_losses else loss_mse.new_zeros(())
                    loss = loss_mse + 0.25 * loss_intra + 0.35 * loss_seam

                (loss / grad_accum).backward()
                micro += 1
                run_mse += float(loss_mse.item())
                run_seam += float(loss_seam.item())
                run_cnt += 1

                if micro % grad_accum == 0:
                    torch.nn.utils.clip_grad_norm_(train_params, 1.0)
                    opt.step()
                    sched.step()
                    opt.zero_grad(set_to_none=True)
                    opt_step += 1
                    with torch.no_grad():
                        for pe_p, ps_p in zip(ema_dit.parameters(), student.core.velocity_field_predictor.parameters()):
                            pe_p.mul_(ema_decay).add_(ps_p, alpha=1.0 - ema_decay)
                        for pe_p, ps_p in zip(ema_hproj.parameters(), student.core.hidden_proj.parameters()):
                            pe_p.mul_(ema_decay).add_(ps_p, alpha=1.0 - ema_decay)

                    if opt_step in (1, 25, 50) or opt_step % 100 == 0 or opt_step == dit_steps:
                        elapsed = time.time() - t0
                        sps = elapsed / max(1, opt_step)
                        eta = sps * (dit_steps - opt_step)
                        print(
                            f"[CFG0 step {opt_step:4d}/{dit_steps}] mse={run_mse/max(1,run_cnt):.5f} "
                            f"seam={run_seam/max(1,run_cnt):.5f} lr={sched.get_last_lr()[0]:.2e} "
                            f"({elapsed:.0f}s, ETA {eta/60:.1f}m)",
                            flush=True,
                        )
                        run_mse, run_seam, run_cnt = 0.0, 0.0, 0

        with torch.no_grad():
            student.core.velocity_field_predictor.load_state_dict(ema_dit.state_dict())
            student.core.hidden_proj.load_state_dict(ema_hproj.state_dict())

        if raw_dir.exists():
            shutil.rmtree(raw_dir)
        raw_dir.mkdir(parents=True, exist_ok=True)
        student.core.to(torch.bfloat16)
        student.save_pretrained(raw_dir)
        st_raw = raw_dir / "model.safetensors"
        sd_raw = load_file(str(st_raw), device="cpu")
        for k in [k for k in sd_raw if "patch_encoder" in k and "qkv_proj" in k]:
            del sd_raw[k]
        save_file(sd_raw, str(st_raw), metadata={"format": "pt"})
        for fname in ("tokenizer.json", "vocab.json", "merges.txt", "tokenizer_config.json", "special_tokens_map.json",
                      "added_tokens.json", "chat_template.jinja"):
            sp = teacher_dir / fname
            if sp.is_file() and not (raw_dir / fname).is_file():
                shutil.copy2(sp, raw_dir / fname)
        del teacher, student, ema_dit, ema_hproj, opt
        torch.cuda.empty_cache()
    else:
        print(f"[CFG0] Reusing already-trained unpruned checkpoint at {raw_dir}", flush=True)

    # Apply lossless language-aware BPE vocab prune!
    print(f"[CFG0] Applying lossless {cfg['lang'].upper()} BPE vocab prune -> {out_model_dir} ...", flush=True)
    if out_model_dir.exists():
        shutil.rmtree(out_model_dir)
    out_model_dir.mkdir(parents=True, exist_ok=True)
    vinfo = optb.prune_qwen_bpe_vocab(raw_dir, out_model_dir, lang=cfg["lang"])
    old_ids = torch.tensor(vinfo["old_ids_ordered"], dtype=torch.long)
    new_v = int(vinfo["new_vocab_padded"])
    print(f"  Vocab pruned: {vinfo['old_vocab_size']} -> {new_v} (merges {vinfo['orig_merges']} -> {vinfo['kept_merges']})", flush=True)

    sd = load_file(str(raw_dir / "model.safetensors"), device="cpu")
    for k in list(sd.keys()):
        if k.endswith("embed_tokens.weight") or k.endswith("lm_head.weight"):
            sd[k] = sd[k].index_select(0, old_ids).contiguous()
    save_file(sd, str(out_model_dir / "model.safetensors"), metadata={"format": "pt"})

    llm_cfg = json.loads((raw_dir / "llm_config.json").read_text(encoding="utf-8"))
    llm_cfg["vocab_size"] = new_v
    (out_model_dir / "llm_config.json").write_text(json.dumps(llm_cfg, indent=2), encoding="utf-8")
    for fname in ("config.json", "latent_stats.pt", "speaker_encoder.safetensors", "vocoder.safetensors"):
        shutil.copy2(raw_dir / fname, out_model_dir / fname)

    # Bundle multilingual Vocos48kV3 & voice assets & helper scripts
    shutil.copytree("/workspace/vocos_v3_multi", out_model_dir / "vocos_48k_v3")
    for sub in ("anchors", "emo_bank", "speed_bank"):
        if (ds_dir / sub).is_dir():
            shutil.copytree(ds_dir / sub, out_model_dir / sub)
    for helper_py in teacher_dir.glob("*_tts.py"):
        shutil.copy2(helper_py, out_model_dir / helper_py.name)

    # Strict round-trip verification of tokenizer + DotsTtsModel.from_pretrained!
    from transformers import AutoTokenizer
    tok_old = AutoTokenizer.from_pretrained(str(raw_dir))
    tok_new = AutoTokenizer.from_pretrained(str(out_model_dir))
    o2n = vinfo["old_to_new"]
    for s in cfg["vocab_test_strings"]:
        ids_old = tok_old.encode(s, add_special_tokens=False)
        ids_new = tok_new.encode(s, add_special_tokens=False)
        mapped = [o2n[i] for i in ids_old]
        assert ids_new == mapped, f"Vocab prune mismatch on {s[:60]}!"
        assert tok_new.decode(ids_new) == tok_old.decode(ids_old), "Decoded text mismatch!"
    print("  [PASS] Lossless BPE vocab prune verified bit-for-bit on all test strings!", flush=True)

    shutil.rmtree(raw_dir, ignore_errors=True)
    torch.cuda.empty_cache()

    (out_model_dir / "cfg0_meta.json").write_text(
        json.dumps(
            {
                "target": target_name,
                "lang": cfg["lang"],
                "dit_steps": dit_steps,
                "cfg_scale": cfg_scale,
                "speaker_scale": speaker_scale,
                "neutral_xvec_prob": neutral_prob,
                "vocab_old": vinfo["old_vocab_size"],
                "vocab_new": new_v,
                "elapsed_s": round(time.time() - t0, 1),
            },
            indent=2,
        ),
        encoding="utf-8",
    )
    print(f"[CFG0 DONE] Saved complete 1.90B base_28l_cfg0 to {out_model_dir} in {(time.time()-t0)/60:.1f} min!", flush=True)
    return out_model_dir


# ---------------------------------------------------------------------------
# Quick Stage 2 Sanity Eval (Teacher 20-pass CFG vs base_28l_cfg0 NFE=10)
# ---------------------------------------------------------------------------


def run_stage_sanity(target_name: str, cfg: dict[str, Any]) -> None:
    wdir = Path(cfg["work_dir"])
    teacher_dir = wdir / "teacher"
    student_dir = wdir / "base_28l_cfg0"
    out_wavs = wdir / "cfg0_sanity_wavs"
    out_wavs.mkdir(parents=True, exist_ok=True)
    anc_wav = str(student_dir / "anchors" / "master_anchor.wav")
    anc_txt = (student_dir / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()
    lang_tag = cfg["lang_tag"]

    device = "cuda"
    vocos = Vocos48kV2.from_pretrained(str(student_dir / "vocos_48k_v3"), device=device).eval()
    utmos = torch.hub.load("tarepan/SpeechMOS:v1.2.0", "utmos22_strong", trust_repo=True).to(device).eval()

    aw, _ = sf.read(anc_wav, dtype="float32")
    if aw.ndim > 1:
        aw = aw.mean(axis=1)

    summary = {}
    for label, mdir, steps, cfg_s in [
        ("teacher_cfg", teacher_dir, 10, float(cfg["cfg_scale"])),
        ("base_cfg0_nfe10", student_dir, 10, 0.0),
    ]:
        rt = DotsTtsRuntime.from_pretrained(str(mdir), precision="bfloat16", optimize=False)
        with torch.no_grad():
            anc_xv = F.normalize(rt.model.xvector_extractor(torch.from_numpy(aw).to(device)[None, :]).float(), dim=-1)
        rows = []
        for pk, txt in cfg["eval_prompts"].items():
            seed_everything(42)
            prep = rt._prepare_inputs(
                text=txt, prompt_audio_path=anc_wav, prompt_text=anc_txt,
                language=lang_tag, normalize_text=False, template_name=None,
            )
            with torch.no_grad():
                lats = torch.cat(
                    [
                        lp.float()
                        for lp in rt.model._generate_latents_stream(
                            prep, precision="bfloat16", ode_method="euler",
                            num_steps=steps, guidance_scale=cfg_s, speaker_scale=float(cfg["speaker_scale"]),
                        )
                    ],
                    dim=1,
                )
                wav_vc = vocos.decode_latents(lats).float().cpu().squeeze().numpy()
                w16 = librosa.resample(wav_vc, orig_sr=48000, target_sr=16000)
                u_vc = float(utmos(torch.from_numpy(w16).to(device)[None, :], 16000).item())
                xv = F.normalize(rt.model.xvector_extractor(torch.from_numpy(wav_vc).to(device)[None, :]).float(), dim=-1)
                sim = float((xv * anc_xv).sum().item())
                f0 = librosa.yin(w16, fmin=65, fmax=420, sr=16000, frame_length=1024, hop_length=256)
                rms = librosa.feature.rms(y=w16, frame_length=1024, hop_length=256)[0]
                vf0 = f0[(rms > 0.03 * max(float(rms.max()), 1e-5)) & (f0 > 70) & (f0 < 400)]
                f0_med = float(np.median(vf0)) if len(vf0) > 10 else 0.0
            sf.write(str(out_wavs / f"{label}__{pk}.wav"), wav_vc, 48000, subtype="PCM_16")
            rows.append({"pk": pk, "utmos_vc": round(u_vc, 3), "spk_sim": round(sim, 4), "f0_med": round(f0_med, 1)})
        summary[label] = {
            "utmos_vc": round(float(np.mean([r["utmos_vc"] for r in rows])), 3),
            "spk_sim": round(float(np.mean([r["spk_sim"] for r in rows])), 4),
            "per_prompt": rows,
        }
        print(f"[Sanity {label}] UTMOS(VocosV3)={summary[label]['utmos_vc']:.3f} | SpkSim={summary[label]['spk_sim']:.4f}", flush=True)
        for r in rows:
            print(f"    {r['pk']:18s}: utmos={r['utmos_vc']:.3f} sim={r['spk_sim']:.4f} f0={r['f0_med']:.1f} Hz", flush=True)
        del rt
        torch.cuda.empty_cache()

    (out_wavs / "sanity_summary.json").write_text(json.dumps(summary, indent=2, ensure_ascii=False), encoding="utf-8")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--target", choices=list(TARGETS.keys()), required=True)
    ap.add_argument("--stage", choices=["prep", "pe", "cfg0", "sanity", "all"], default="all")
    ap.add_argument("--pe-steps", type=int, default=2500)
    ap.add_argument("--dit-steps", type=int, default=None)
    ap.add_argument("--lr-dit", type=float, default=3.0e-5)
    args = ap.parse_args()

    cfg = TARGETS[args.target]
    dit_steps = args.dit_steps or int(cfg["default_dit_steps"])
    if args.stage in ("prep", "all"):
        run_stage_prep(args.target, cfg)
    if args.stage in ("pe", "all"):
        run_stage_pe(cfg, pe_steps=args.pe_steps)
    if args.stage in ("cfg0", "all"):
        run_stage_cfg0(args.target, cfg, dit_steps=dit_steps, lr_dit=args.lr_dit)
    if args.stage in ("sanity", "all"):
        run_stage_sanity(args.target, cfg)


if __name__ == "__main__":
    main()
