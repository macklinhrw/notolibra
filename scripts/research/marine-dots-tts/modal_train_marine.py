"""Stages 1C, 2, 2B, 3, and HF upload for Houshou Marine Japanese dots.tts-soar on Modal.

Key Japanese adaptations vs English TGR pipeline:
  - Reuses stock dots-studio/dots.tts-soar directly from /vol_tgr/pretrained/dots.tts-soar
  - Female F0 estimation band (90-430 Hz) + Marine CAM++ centroid filtering + 3-style anchors
    (master conversational, calm narration, energetic cheerful)
  - Prefixes all training/val transcripts with [JA] to match dots.tts pretrained language tags
    and prevent Chinese/Japanese kanji pronunciation leakage
  - Differential-LR SFT (DiT @ 1.0x LR, LLM @ 0.25x LR, frozen embed_tokens/lm_head/eos_proj)
    so Qwen2.5-1.5B retains full pretrained Japanese kanji knowledge while locking Marine's voice

Usage:
  modal run modal_train_marine.py --stage filter
  modal run modal_train_marine.py --stage train --run-name marine_soar_v1 --max-steps 1500
  modal run modal_train_marine.py --stage eval --model-path /vol/runs/marine_soar_v1/checkpoint-00001200/model --tag marine_v1_1200
  modal run modal_train_marine.py --stage eval-sweep --run-name marine_soar_v1
  modal run modal_train_marine.py --stage push-hf --model-path /vol/runs/marine_soar_v1/checkpoint-00001200/model --repo-id macklinrw/dots-tts-marine-soar-v1
"""

from __future__ import annotations

import json
import math
import os
import re
import subprocess
import time
from collections import Counter
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent

app = modal.App("marine-dots-train")
vol = modal.Volume.from_name("tts-marine", create_if_missing=True)
vol_tgr = modal.Volume.from_name("tts-tgr", create_if_missing=False)

VOL_ROOT = Path("/vol")
VOL_TGR = Path("/vol_tgr")

dots_image = (
    modal.Image.debian_slim(python_version="3.12")
    .apt_install("ffmpeg", "git", "libsndfile1", "build-essential")
    .run_commands(
        "git clone --depth 1 https://github.com/studio-dots-ai/dots.tts.git /opt/dots.tts",
        "pip install --upgrade pip",
        (
            "pip install "
            "torch==2.8.0 torchaudio==2.8.0 transformers==4.57.0 accelerate==1.12.0 "
            "'huggingface-hub>=0.34.0,<1.0' safetensors tensorboard loguru 'langcodes[data]' "
            "einops librosa==0.11.0 soundfile==0.13.1 numpy==2.2.6 pydantic==2.12.5 "
            "PyYAML==6.0.3 torchdiffeq tqdm lingua-language-detector WeTextProcessing "
            "pyloudnorm scipy jiwer"
        ),
        "pip install --no-deps -e /opt/dots.tts",
        (
            "python3 -c \""
            "p='/opt/dots.tts/scripts/train_dots_tts.py'; "
            "s=open(p).read(); "
            "old='# model.set_cfg_droprate(\\n        #     cfg_droprate=self.cfg.train.cfg_droprate,\\n        #     xvec_drop_rate=self.cfg.train.xvec_drop_rate,\\n        # )'; "
            "new='model.set_cfg_droprate(\\n            cfg_droprate=self.cfg.train.cfg_droprate,\\n            xvec_drop_rate=self.cfg.train.xvec_drop_rate,\\n        )'; "
            "assert old in s, 'expected commented set_cfg_droprate block'; "
            "open(p,'w').write(s.replace(old,new,1))"
            "\""
        ),
    )
)

JAPANESE_NARRATION_CHUNKS: list[str] = [
    "夕暮れの港には、潮の香りとともに静かな波の音が響いていた。古い石畳の路地を抜けると、小さな灯台の明かりが遠くの水平線を照らしている。",
    "桟橋の先端に立つと、夜風が頬を撫でていくのが分かった。木造の船体が波に揺られるたび、きしむような低い音が暗闇に溶けていく。",
    "ポケットから取り出した古びた羅針盤の針は、かすかな光を反射しながらゆっくりと北を指していた。今夜こそ、あの霧の向こう側へ出航する時だ。",
    "「本当に大丈夫かな、ちょっと不安になってきたかも」と彼女は小さくつぶやいたが、その瞳にはもう迷いの色はなかった。",
    "翌朝、水平線から昇る朝日が海面を黄金色に染め上げた。カモメの鳴き声が空高く響き渡り、新しい旅の始まりを告げているようだった。",
    "甲板の上で熱い紅茶を一口飲むと、冷え切っていた指先までじんわりと温まってくる。これなら何時間でも舵を握っていられそうだ。",
    "地図に記された小さな島までは、順風であればあと二日ほどで着くはずだ。昨日は一日中、古い航海日誌を読み返して航路を確かめていた。",
    "遠くに白い雲の切れ間が見えた瞬間、彼女は大きく息を吸い込んで笑った。どんな嵐が待っていようと、この海だけは裏切らないと信じていたから。",
]

JAPANESE_STRESS_PROMPTS: list[dict[str, str]] = [
    {
        "id": "01_marine_chat",
        "label": "Casual Marine chat",
        "text": "あほーい！みんな元気にしてた？今日はね、ちょっと涼しくなってきたから、あったかい紅茶でも飲みながら、最近の出来事をゆっくりおしゃべりしていこうと思うんだよ。",
    },
    {
        "id": "02_audiobook_narration",
        "label": "Calm audiobook narration",
        "text": "夕暮れの港には、潮の香りとともに静かな波の音が響いていた。古い石畳の路地を抜けると、小さな灯台の明かりが遠くの水平線を照らしている。",
    },
    {
        "id": "03_kanji_homographs",
        "label": "Kanji homograph stress test",
        "text": "昨日は一日中、日本の古い歴史について調べていました。橋の上から川を眺めながら、大人になるというのは不思議なことだと思ったんです。",
    },
    {
        "id": "04_katakana_tech",
        "label": "Katakana loanwords & tech",
        "text": "新しいグラフィックボードをサーバーに組み込んで、モデルのファインチューニングとベンチマークを回してみたら、レイテンシが半分以下になったよ。",
    },
    {
        "id": "05_numbers_raw",
        "label": "Raw Arabic numerals & counters",
        "text": "2026年11月27日の午後3時30分から、合計12本の配信アーカイブを整理して、約50時間分のデータを集めました。",
    },
]

EMOTION_CONTROL_LINE = "ちょっと待って、本当にそんなこと言ったの？もう、信じられないんだけど。"
EMOTION_EVAL_TAGS = ("calm", "happy", "excited", "laughing", "playful", "angry", "sad", "surprised")


def _ensure_soar_pretrained() -> Path:
    tgr_cached = VOL_TGR / "pretrained" / "dots.tts-soar"
    if (tgr_cached / "model.safetensors").is_file() and (tgr_cached / "speaker_encoder.safetensors").is_file():
        return tgr_cached
    from huggingface_hub import snapshot_download

    dst = VOL_ROOT / "pretrained" / "dots.tts-soar"
    if (dst / "model.safetensors").is_file():
        return dst
    dst.mkdir(parents=True, exist_ok=True)
    snapshot_download(repo_id="dots-studio/dots.tts-soar", local_dir=str(dst), token=os.getenv("HF_TOKEN"))
    vol.commit()
    return dst


def _estimate_f0_stats_gpu(wav_48k_t, sr: int = 48000) -> tuple[float, float]:
    """Vectorized CUDA FFT-autocorrelation F0 median and IQR (Hz) for female voice range (90-430 Hz)."""
    import torch

    x = wav_48k_t[::3] if sr == 48000 else wav_48k_t
    if x.numel() < 1024:
        return 0.0, 0.0
    frames = x.unfold(0, 1024, 512)
    rms_t = torch.sqrt((frames * frames).mean(dim=1) + 1e-12)
    spec = torch.fft.rfft(frames, n=2048, dim=1)
    acf = torch.fft.irfft(spec.real * spec.real + spec.imag * spec.imag, n=2048, dim=1)
    lag_lo, lag_hi = int(16000 / 450), int(16000 / 80)  # 35..200
    ac_norm = acf[:, lag_lo:lag_hi] / (acf[:, :1] + 1e-12)
    peak_val, peak_idx = ac_norm.max(dim=1)
    f0 = 16000.0 / (peak_idx.float() + lag_lo)
    thresh = torch.quantile(rms_t, 0.35)
    mask = (rms_t > thresh) & (peak_val > 0.35) & (f0 > 90.0) & (f0 < 430.0)
    voiced = f0[mask]
    if voiced.numel() < 8:
        return 0.0, 0.0
    q = torch.quantile(voiced, torch.tensor([0.25, 0.5, 0.75], device=voiced.device))
    return float(q[1].item()), float((q[2] - q[0]).item())


def _fast_spectral_centroid_gpu(wav_t, sr: int = 48000, n_fft: int = 4096) -> float:
    import torch

    n_frames = wav_t.numel() // n_fft
    if n_frames <= 0:
        padded = torch.zeros(n_fft, device=wav_t.device, dtype=torch.float32)
        padded[: wav_t.numel()] = wav_t
        frames = padded.unsqueeze(0)
    else:
        frames = wav_t[: n_frames * n_fft].view(n_frames, n_fft)
    win = torch.hann_window(n_fft, device=wav_t.device, dtype=torch.float32)
    spec = torch.fft.rfft(frames * win, dim=1)
    power = (spec.real * spec.real + spec.imag * spec.imag).mean(dim=0)
    freqs = torch.fft.rfftfreq(n_fft, d=1.0 / sr, device=wav_t.device)
    return float((torch.sum(freqs * power) / (torch.sum(power) + 1e-12)).item())


def _normalize_lufs(wav, sr: int = 48000, target_lufs: float = -20.0, peak_limit_db: float = -1.5):
    import numpy as np
    import pyloudnorm as pyln

    if len(wav) <= int(sr * 0.45):
        return wav.astype(np.float32)
    meter = pyln.Meter(sr)
    loudness = meter.integrated_loudness(wav.astype(np.float64))
    if math.isfinite(loudness) and loudness > -60.0:
        gain_db = max(-12.0, min(12.0, target_lufs - loudness))
        out = wav * (10.0 ** (gain_db / 20.0))
    else:
        out = wav.copy()
    peak_lin = 10.0 ** (peak_limit_db / 20.0)
    mx = float(np.max(np.abs(out)))
    if mx > peak_lin:
        out = out * (peak_lin / mx)
    return out.astype(np.float32)


def _prefix_ja(text: str) -> str:
    t = text.strip()
    return t if t.startswith("[JA]") else f"[JA]{t}"


@app.function(
    image=dots_image,
    gpu=["L40S", "H100", "A100-80GB", "H200"],
    cpu=8,
    memory=32768,
    timeout=3600,
    volumes={str(VOL_ROOT): vol, str(VOL_TGR): vol_tgr},
    secrets=[modal.Secret.from_name("huggingface")],
)
def filter_and_build_dataset(
    max_reading_cer: float = 0.08,
    min_campp_sim: float = 0.72,
    f0_lo: float = 140.0,
    f0_hi: float = 360.0,
    max_bgm_resid_db: float = -10.0,
    add_concat_pairs: bool = True,
) -> dict:
    """Stage 1C: CAM++ Marine-centroid filter, F0/BGM audit, -20 LUFS norm, [JA] prefix, 3-style anchors."""
    from concurrent.futures import ThreadPoolExecutor

    import numpy as np
    import soundfile as sf
    import torch

    from dots_tts.models.dots_tts.model import DotsTtsModel

    t0 = time.time()
    vol.reload()
    soar_dir = _ensure_soar_pretrained()

    ver_dir = VOL_ROOT / "curated" / "stage1b" / "verified"
    records = []
    for jp in sorted(ver_dir.glob("*.jsonl")):
        for line in jp.read_text(encoding="utf-8").splitlines():
            if line.strip():
                records.append(json.loads(line))
    print(f"[Stage 1C] Loaded {len(records):,} verified clips across {len(list(ver_dir.glob('*.jsonl')))} streams", flush=True)
    if not records:
        raise RuntimeError(f"No verified records found in {ver_dir}")

    model = DotsTtsModel.from_pretrained(soar_dir)
    xvec_extractor = model.xvector_extractor.to("cuda").eval()
    del model.core, model.vocoder
    torch.cuda.empty_cache()

    def _read_wav(p: str):
        w, sr = sf.read(p, dtype="float32")
        if w.ndim > 1:
            w = w.mean(axis=1)
        return w, sr

    embs = []
    f0_meds = []
    f0_iqrs = []
    cents = []

    with ThreadPoolExecutor(max_workers=8) as pool:
        for base in range(0, len(records), 128):
            batch = records[base : base + 128]
            loaded = list(pool.map(_read_wav, [r["audio"] for r in batch]))
            for offset, (wav, sr) in enumerate(loaded):
                wt = torch.from_numpy(wav).to("cuda", non_blocking=True)
                with torch.inference_mode():
                    e = xvec_extractor(wt.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
                    f0_m, f0_i = _estimate_f0_stats_gpu(wt, sr=sr)
                    cent = _fast_spectral_centroid_gpu(wt, sr=sr)
                e /= np.linalg.norm(e) + 1e-12
                embs.append(e)
                f0_meds.append(f0_m)
                f0_iqrs.append(f0_i)
                cents.append(cent)
            done = min(base + 128, len(records))
            if done % 1024 == 0 or done == len(records):
                print(f"  [Stage 1C] embedded {done:,}/{len(records):,} clips ({time.time()-t0:.1f}s)", flush=True)

    embs_arr = np.stack(embs, axis=0)
    f0_arr = np.array(f0_meds, dtype=np.float32)

    # Build pure-Marine centroid from ultra-clean core clips (CER <= 0.03, 6-18s, low BGM bleed)
    core_idxs = [
        i
        for i, r in enumerate(records)
        if r.get("reading_cer", 1.0) <= 0.03
        and 6.0 <= r.get("duration_s", 0.0) <= 18.0
        and r.get("win_bgm_resid_db", 0.0) <= -14.0
        and 160.0 <= f0_arr[i] <= 320.0
    ]
    if len(core_idxs) < 50:
        core_idxs = [i for i in range(len(records)) if 150.0 <= f0_arr[i] <= 340.0]
    centroid = embs_arr[core_idxs].mean(axis=0)
    centroid /= np.linalg.norm(centroid) + 1e-12
    sims = embs_arr @ centroid

    sim_pcts = {f"p{p}": round(float(np.percentile(sims, p)), 4) for p in (5, 10, 25, 50, 75, 90)}
    f0_valid = f0_arr[f0_arr > 0]
    f0_pcts = {f"p{p}": round(float(np.percentile(f0_valid, p)), 1) for p in (5, 10, 25, 50, 75, 90)}
    print(f"[Stage 1C] Marine centroid built from {len(core_idxs):,} core clips", flush=True)
    print(f"  CAM++ sim percentiles: {sim_pcts}", flush=True)
    print(f"  F0 (Hz) percentiles:   {f0_pcts}", flush=True)

    # Hold out 2 clean mid-sized unseen streams for validation (never seen during training)
    by_stream_hrs: Counter[str] = Counter()
    for r in records:
        by_stream_hrs[r["stream_id"]] += r["duration_s"] / 3600.0
    sorted_streams = [sid for sid, _ in by_stream_hrs.most_common()]
    val_streams = set(sorted_streams[-2:]) if len(sorted_streams) >= 6 else {sorted_streams[-1]}

    ds_root = VOL_ROOT / "dataset"
    wav_out_dir = ds_root / "wavs"
    wav_out_dir.mkdir(parents=True, exist_ok=True)
    anchor_dir = ds_root / "anchors"
    anchor_dir.mkdir(parents=True, exist_ok=True)

    kept_train = []
    kept_val = []
    to_norm = []
    rej = Counter()

    for i, rec in enumerate(records):
        sim = float(sims[i])
        f0_m = float(f0_meds[i])
        f0_i = float(f0_iqrs[i])
        cent = float(cents[i])
        rcer = float(rec.get("reading_cer", 0.0))
        bgm_db = float(rec.get("win_bgm_resid_db", -20.0))

        if rcer > max_reading_cer:
            rej["reading_cer"] += 1
            continue
        if bgm_db > max_bgm_resid_db:
            rej["bgm_bleed"] += 1
            continue
        if sim < min_campp_sim:
            rej["campp_sim"] += 1
            continue
        if f0_m <= 0 or f0_m < f0_lo or f0_m > f0_hi:
            rej["f0_band"] += 1
            continue

        out_wav = wav_out_dir / f"{rec['fid']}.wav"
        to_norm.append((rec["audio"], str(out_wav)))
        item = dict(rec)
        item["src_audio"] = rec["audio"]
        item["audio"] = str(out_wav)
        item["raw_text"] = rec["text"]
        item["text"] = _prefix_ja(rec["text"])
        item["campp_sim"] = round(sim, 4)
        item["f0_med_hz"] = round(f0_m, 1)
        item["f0_iqr_hz"] = round(f0_i, 1)
        item["spectral_cent_hz"] = round(cent, 1)

        if rec["stream_id"] in val_streams:
            kept_val.append(item)
        else:
            kept_train.append(item)

    print(f"[Stage 1C] Normalizing {len(to_norm):,} kept clips to -20 LUFS ...", flush=True)

    def _norm_one(pair: tuple[str, str]):
        src_p, dst_p = pair
        w, _ = sf.read(src_p, dtype="float32")
        if w.ndim > 1:
            w = w.mean(axis=1)
        wn = _normalize_lufs(w, sr=48000, target_lufs=-20.0, peak_limit_db=-1.5)
        sf.write(dst_p, wn, 48000, subtype="PCM_16")

    with ThreadPoolExecutor(max_workers=8) as pool:
        for k, _ in enumerate(pool.map(_norm_one, to_norm), 1):
            if k % 1000 == 0 or k == len(to_norm):
                print(f"  normalized {k:,}/{len(to_norm):,} ({time.time()-t0:.1f}s)", flush=True)

    # Build contiguous multi-utterance pairs (up to 30s) inside each train stream for smooth Japanese flow
    concat_records = []
    if add_concat_pairs and kept_train:
        pair_dir = ds_root / "wavs_pairs"
        pair_dir.mkdir(parents=True, exist_ok=True)
        by_st: dict[str, list[dict]] = {}
        for r in kept_train:
            by_st.setdefault(r["stream_id"], []).append(r)
        pair_jobs = []
        for _, st_recs in sorted(by_st.items()):
            st_recs.sort(key=lambda x: x["start_s"])
            k = 0
            while k + 1 < len(st_recs):
                a, b = st_recs[k], st_recs[k + 1]
                gap_s = b["start_s"] - a["end_s"]
                tot_s = a["duration_s"] + b["duration_s"] + max(0.0, gap_s)
                if 0.0 <= gap_s <= 1.2 and tot_s <= 30.0:
                    pfid = f"pair_{a['fid']}_{b['fid'].split('_')[-1]}"
                    p_path = pair_dir / f"{pfid}.wav"
                    pair_jobs.append((a, b, max(0.18, min(0.65, gap_s)), pfid, str(p_path)))
                    k += 2
                else:
                    k += 1

        def _make_pair(job):
            a, b, pause_s, pfid, p_path = job
            wa, _ = sf.read(a["audio"], dtype="float32")
            wb, _ = sf.read(b["audio"], dtype="float32")
            sil = np.zeros(int(round(pause_s * 48000)), dtype=np.float32)
            comb = np.concatenate([wa, sil, wb])
            sf.write(p_path, comb, 48000, subtype="PCM_16")
            return {
                "fid": pfid,
                "audio": p_path,
                "text": _prefix_ja(a["raw_text"] + b["raw_text"]),
                "duration_s": round(len(comb) / 48000.0, 3),
                "stream_id": a["stream_id"],
            }

        with ThreadPoolExecutor(max_workers=8) as pool:
            concat_records = list(pool.map(_make_pair, pair_jobs))
        print(f"[Stage 1C] Built {len(concat_records):,} contiguous Japanese pairs", flush=True)

    # Select 3 clean anchors from kept_train (8-12.5s, reading_cer <= 0.02, low BGM bleed, high CAM++ sim)
    anchor_pool = [
        r
        for r in kept_train
        if 7.5 <= r["duration_s"] <= 12.5
        and r["reading_cer"] <= 0.025
        and r["campp_sim"] >= 0.84
        and r.get("win_bgm_resid_db", 0.0) <= -18.0
    ]
    if len(anchor_pool) < 10:
        anchor_pool = sorted(
            [r for r in kept_train if 7.0 <= r["duration_s"] <= 13.0],
            key=lambda x: x["campp_sim"],
            reverse=True,
        )[:30]

    med_f0 = float(np.median([r["f0_med_hz"] for r in kept_train]))
    master_pick = max(
        anchor_pool,
        key=lambda r: r["campp_sim"] - 0.0005 * abs(r["f0_med_hz"] - med_f0) - r["reading_cer"],
    )
    calm_pool = [r for r in anchor_pool if r["f0_med_hz"] <= med_f0 and r["fid"] != master_pick["fid"]] or anchor_pool
    calm_pick = min(calm_pool, key=lambda r: r["f0_iqr_hz"] + 0.5 * abs(r["f0_med_hz"] - (med_f0 - 20.0)))
    energetic_pool = [r for r in anchor_pool if r["f0_med_hz"] >= med_f0 + 15.0 and r["fid"] != master_pick["fid"]] or anchor_pool
    energetic_pick = max(energetic_pool, key=lambda r: r["campp_sim"] + 0.002 * r["f0_med_hz"] + 0.002 * r["f0_iqr_hz"])

    anchors_meta = {}
    anchor_wav_bytes = {}
    for name, pick in (
        ("master_anchor", master_pick),
        ("calm_anchor", calm_pick),
        ("energetic_anchor", energetic_pick),
    ):
        dst_wav = anchor_dir / f"{name}.wav"
        dst_txt = anchor_dir / f"{name}.txt"
        raw_bytes = Path(pick["audio"]).read_bytes()
        dst_wav.write_bytes(raw_bytes)
        dst_txt.write_text(pick["raw_text"], encoding="utf-8")
        anchor_wav_bytes[f"{name}.wav"] = raw_bytes
        anchors_meta[name] = {
            "fid": pick["fid"],
            "stream_id": pick["stream_id"],
            "duration_s": pick["duration_s"],
            "campp_sim": pick["campp_sim"],
            "f0_med_hz": pick["f0_med_hz"],
            "f0_iqr_hz": pick["f0_iqr_hz"],
            "reading_cer": pick["reading_cer"],
            "text": pick["raw_text"],
        }

    # Write dots.tts training JSONLs (fid, audio, text with [JA] prefix)
    def _write_jsonl(path: Path, rows: list[dict], minimal: bool = True):
        with path.open("w", encoding="utf-8") as f:
            for r in rows:
                obj = {"fid": r["fid"], "audio": r["audio"], "text": r["text"]} if minimal else r
                f.write(json.dumps(obj, ensure_ascii=False) + "\n")

    _write_jsonl(ds_root / "train_single.jsonl", kept_train, minimal=True)
    _write_jsonl(ds_root / "train_pairs.jsonl", concat_records, minimal=True)
    _write_jsonl(ds_root / "val.jsonl", kept_val, minimal=True)
    _write_jsonl(ds_root / "train_meta.jsonl", kept_train, minimal=False)
    _write_jsonl(ds_root / "val_meta.jsonl", kept_val, minimal=False)

    train_hrs = sum(r["duration_s"] for r in kept_train) / 3600.0
    val_hrs = sum(r["duration_s"] for r in kept_val) / 3600.0
    pair_hrs = sum(r["duration_s"] for r in concat_records) / 3600.0

    report = {
        "total_stage1b_verified_clips": len(records),
        "core_centroid_clips": len(core_idxs),
        "campp_sim_percentiles": sim_pcts,
        "f0_hz_percentiles": f0_pcts,
        "filters": {
            "max_reading_cer": max_reading_cer,
            "min_campp_sim": min_campp_sim,
            "f0_band_hz": [f0_lo, f0_hi],
            "max_bgm_resid_db": max_bgm_resid_db,
        },
        "reject_counts": dict(rej),
        "kept_train_clips": len(kept_train),
        "kept_train_hrs": round(train_hrs, 2),
        "kept_val_clips": len(kept_val),
        "kept_val_hrs": round(val_hrs, 2),
        "concat_pair_clips": len(concat_records),
        "concat_pair_hrs": round(pair_hrs, 2),
        "val_streams": sorted(val_streams),
        "anchors": anchors_meta,
        "elapsed_s": round(time.time() - t0, 1),
    }
    (ds_root / "filter_report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
    vol.commit()
    print("\n================ MARINE STAGE 1C FILTER REPORT ================", flush=True)
    print(json.dumps(report, indent=2, ensure_ascii=False), flush=True)
    return {"report": report, "anchor_wavs": anchor_wav_bytes}


@app.function(
    image=dots_image,
    gpu="H100:4",
    cpu=16,
    memory=131072,
    timeout=14400,
    volumes={str(VOL_ROOT): vol, str(VOL_TGR): vol_tgr},
    secrets=[modal.Secret.from_name("huggingface")],
)
def train_soar_sft(
    run_name: str = "marine_soar_emo_v1",
    learning_rate: float = 1.0e-5,
    max_train_steps: int = 1200,
    save_interval: int = 200,
    eval_interval: int = 100,
    warmup_steps: int = 60,
    max_audio_seconds_in_batch: float = 55.0,
    grad_accum: int = 2,
    cfg_droprate: float = 0.15,
    xvec_drop_rate: float = 0.25,
    pair_weight: float = 0.35,
    init_from: str = "",
    seed: int = 42,
    dataset_dir: str = "/vol/dataset_emo",
    llm_lr_mult: float = 0.30,
    freeze_embed_and_eos: bool = True,
) -> dict:
    """Stage 2: Differential-LR bf16 DDP SFT of stock dots.tts-soar on 4x H100 (supports emotion-tagged dataset_emo)."""
    import yaml

    vol.reload()
    soar_dir = Path(init_from) if init_from else _ensure_soar_pretrained()
    ds_root = Path(dataset_dir)
    run_dir = VOL_ROOT / "runs" / run_name
    run_dir.mkdir(parents=True, exist_ok=True)

    tagged_single = ds_root / "train_single_tagged.jsonl"
    untagged_single = ds_root / "train_single_untagged.jsonl"
    if tagged_single.is_file() and untagged_single.is_file():
        # Emotion-controllable mix: 70% tagged, 30% untagged dropout, + contiguous & cross-emotion prompt pairs
        sources = [
            {
                "name": "marine_single_tagged",
                "weight": 0.70,
                "pipeline": "basic",
                "adapter": {
                    "class_name": "JsonlManifestSourceAdapter",
                    "params": {"manifest_path": str(tagged_single), "shuffle": True},
                },
            },
            {
                "name": "marine_single_untagged",
                "weight": 0.30,
                "pipeline": "basic",
                "adapter": {
                    "class_name": "JsonlManifestSourceAdapter",
                    "params": {"manifest_path": str(untagged_single), "shuffle": True},
                },
            },
        ]
        cont_p = ds_root / "train_pairs_cont.jsonl"
        if cont_p.is_file() and cont_p.stat().st_size > 0:
            sources.append(
                {
                    "name": "marine_pairs_cont",
                    "weight": 0.20,
                    "pipeline": "basic",
                    "adapter": {
                        "class_name": "JsonlManifestSourceAdapter",
                        "params": {"manifest_path": str(cont_p), "shuffle": True},
                    },
                }
            )
        xemo_p = ds_root / "train_pairs_cross_emo.jsonl"
        if xemo_p.is_file() and xemo_p.stat().st_size > 0:
            sources.append(
                {
                    "name": "marine_pairs_cross_emo",
                    "weight": 0.35,
                    "pipeline": "basic",
                    "adapter": {
                        "class_name": "JsonlManifestSourceAdapter",
                        "params": {"manifest_path": str(xemo_p), "shuffle": True},
                    },
                }
            )
        val_manifest = ds_root / "val_tagged.jsonl"
    else:
        sources = [
            {
                "name": "marine_single_basic",
                "weight": 1.0,
                "pipeline": "basic",
                "adapter": {
                    "class_name": "JsonlManifestSourceAdapter",
                    "params": {"manifest_path": str(ds_root / "train_single.jsonl"), "shuffle": True},
                },
            }
        ]
        pairs_manifest = ds_root / "train_pairs.jsonl"
        if pair_weight > 0 and pairs_manifest.is_file() and pairs_manifest.stat().st_size > 0:
            sources.append(
                {
                    "name": "marine_pairs_basic",
                    "weight": float(pair_weight),
                    "pipeline": "basic",
                    "adapter": {
                        "class_name": "JsonlManifestSourceAdapter",
                        "params": {"manifest_path": str(pairs_manifest), "shuffle": True},
                    },
                }
            )
        val_manifest = ds_root / "val.jsonl"

    cfg = {
        "train_data": {
            "train_audio_sample_rate": 48000,
            "audio_samples_per_llm_token": 7680,
            "sources": sources,
            "num_tokens_per_epoch": 500000,
            "num_workers": 8,
            "pin_memory": True,
            "max_audio_seconds_in_batch": float(max_audio_seconds_in_batch),
            "max_text_tokens_in_batch": 2048,
            "max_samples_per_batch": None,
            "bucketing_pool_size": 128,
        },
        "val_data": {
            "train_audio_sample_rate": 48000,
            "audio_samples_per_llm_token": 7680,
            "sources": [
                {
                    "name": "marine_val_basic",
                    "weight": 1.0,
                    "pipeline": "basic",
                    "adapter": {
                        "class_name": "JsonlManifestSourceAdapter",
                        "params": {
                            "manifest_path": str(val_manifest),
                            "shuffle": False,
                        },
                    },
                }
            ],
            "num_workers": 4,
            "pin_memory": True,
            "max_audio_seconds_in_batch": 45.0,
            "max_text_tokens_in_batch": 2048,
            "max_samples_per_batch": None,
            "bucketing_pool_size": 64,
        },
        "train": {
            "pretrained_model_path": str(soar_dir),
            "output_dir": str(run_dir),
            "seed": int(seed),
            "learning_rate": float(learning_rate),
            "cfg_droprate": float(cfg_droprate),
            "xvec_drop_rate": float(xvec_drop_rate),
            "weight_decay": 0.01,
            "warmup_steps": int(warmup_steps),
            "max_train_steps": int(max_train_steps),
            "gradient_accumulation_steps": int(grad_accum),
            "grad_clip_norm": 1.0,
            "save_interval": int(save_interval),
            "max_checkpoints_to_keep": 10,
            "log_interval": 10,
            "eval_interval": int(eval_interval),
            "max_eval_batches": None,
            "run_eval_on_start": True,
        },
        "loss": {
            "ce_weight": 1.0,
            "fm_weight": 1.0,
            "eos_weight": 1.0,
        },
    }

    cfg_path = run_dir / "train_config.yaml"
    cfg_path.write_text(yaml.safe_dump(cfg, sort_keys=False), encoding="utf-8")

    train_script = "/opt/dots.tts/scripts/train_dots_tts.py"
    if llm_lr_mult < 0.999 or freeze_embed_and_eos:
        wrapper_path = run_dir / "run_train_diff_lr.py"
        wrapper_code = f'''#!/usr/bin/env python3
"""Differential-LR wrapper for Japanese dots.tts SFT: protects kanji embeddings & EOS stopping."""
import importlib.util
import os
import sys

spec = importlib.util.spec_from_file_location("orig_train_dots_tts", "/opt/dots.tts/scripts/train_dots_tts.py")
mod = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = mod
spec.loader.exec_module(mod)

LLM_LR_MULT = {float(llm_lr_mult)!r}
FREEZE_EMBED_AND_EOS = {bool(freeze_embed_and_eos)!r}
_loaded_model = None
_orig_from_pretrained = mod.dots_tts_model.DotsTtsModel.from_pretrained
_orig_adamw = mod.AdamW

def _wrapped_from_pretrained(*args, **kwargs):
    global _loaded_model
    m = _orig_from_pretrained(*args, **kwargs)
    frozen_n = 0
    frozen_names = []
    if FREEZE_EMBED_AND_EOS:
        for name, p in m.named_parameters():
            if any(
                tok in name
                for tok in (
                    "core.llm.embed_tokens",
                    "core.llm.model.embed_tokens",
                    "core.llm.lm_head",
                    "core.eos_proj",
                )
            ):
                p.requires_grad = False
                frozen_n += p.numel()
                frozen_names.append(name)
    if int(os.environ.get("RANK", "0")) == 0:
        print(f"[diff-lr] Froze embed/lm_head/eos: {{frozen_n:,}} params ({{frozen_names}})", flush=True)
    _loaded_model = m
    return m

def _wrapped_adamw(params, lr=1e-5, weight_decay=0.01, **kwargs):
    m = _loaded_model
    llm_params = []
    acoustic_params = []
    for name, p in m.named_parameters():
        if not p.requires_grad:
            continue
        if name.startswith("core.llm."):
            llm_params.append(p)
        else:
            acoustic_params.append(p)
    groups = []
    if acoustic_params:
        groups.append({{"params": acoustic_params, "lr": lr, "weight_decay": weight_decay}})
    if llm_params and LLM_LR_MULT > 0.0:
        groups.append({{"params": llm_params, "lr": lr * LLM_LR_MULT, "weight_decay": weight_decay}})
    elif llm_params:
        for p in llm_params:
            p.requires_grad = False
    if int(os.environ.get("RANK", "0")) == 0:
        ac_n = sum(p.numel() for p in acoustic_params)
        ll_n = sum(p.numel() for p in llm_params) if LLM_LR_MULT > 0.0 else 0
        print(
            f"[diff-lr] Acoustic/DiT: {{ac_n:,}} params @ lr={{lr:.2e}} | "
            f"LLM: {{ll_n:,}} params @ lr={{lr * LLM_LR_MULT:.2e}}",
            flush=True,
        )
    return _orig_adamw(groups, lr=lr, weight_decay=weight_decay, **kwargs)

mod.dots_tts_model.DotsTtsModel.from_pretrained = _wrapped_from_pretrained
mod.AdamW = _wrapped_adamw

if __name__ == "__main__":
    mod.main()
'''
        wrapper_path.write_text(wrapper_code, encoding="utf-8")
        train_script = str(wrapper_path)

    vol.commit()

    cmd = [
        "accelerate",
        "launch",
        "--num_processes",
        "4",
        "--mixed_precision",
        "bf16",
        train_script,
        "--config",
        str(cfg_path),
    ]
    print("Launching Marine Stage 2 SFT:", " ".join(cmd), flush=True)
    t0 = time.time()
    log_path = run_dir / "train_stdout.log"
    with log_path.open("a", encoding="utf-8") as logf:
        proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1)
        assert proc.stdout is not None
        for line in proc.stdout:
            print(line, end="", flush=True)
            logf.write(line)
            if any(tok in line for tok in ("Saved checkpoint", "checkpoint-", "Validation", "val_loss", "step=")):
                logf.flush()
            if "Saved checkpoint" in line or "checkpoint-" in line:
                try:
                    vol.commit()
                except Exception as exc:
                    print(f"[warn] vol.commit failed: {exc}", flush=True)
        rc = proc.wait()
    vol.commit()
    if rc != 0:
        raise RuntimeError(f"train_dots_tts.py exited with code {rc}")
    ckpts = sorted(str(p) for p in run_dir.glob("checkpoint-*") if p.is_dir())
    return {"run_name": run_name, "run_dir": str(run_dir), "elapsed_s": round(time.time() - t0, 1), "checkpoints": ckpts}


@app.function(
    image=dots_image,
    gpu=["H100", "L40S", "A100-80GB"],
    cpu=4,
    memory=32768,
    timeout=3600,
    volumes={str(VOL_ROOT): vol, str(VOL_TGR): vol_tgr},
    secrets=[modal.Secret.from_name("huggingface")],
)
def eval_japanese_checkpoint(
    model_path: str,
    tag: str,
    anchor_name: str = "master_anchor",
    num_steps: int = 10,
    guidance_scale: float = 1.10,
    speaker_scale: float = 1.5,
) -> dict:
    """Evaluate checkpoint on 8-chunk Japanese narration consistency + 5 stress-test prompts."""
    import io

    import numpy as np
    import soundfile as sf
    import torch

    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    vol.reload()
    t0 = time.time()
    ds_root = VOL_ROOT / "dataset"
    anchor_wav_path = ds_root / "anchors" / f"{anchor_name}.wav"
    anchor_text = (ds_root / "anchors" / f"{anchor_name}.txt").read_text(encoding="utf-8").strip()

    runtime = DotsTtsRuntime.from_pretrained(model_path, precision="bfloat16", optimize=False, max_generate_length=500)
    xvec_extractor = runtime.model.xvector_extractor

    anchor_wav, _ = sf.read(str(anchor_wav_path), dtype="float32")
    with torch.inference_mode():
        a_t = torch.from_numpy(anchor_wav).to("cuda")
        anchor_f0, _ = _estimate_f0_stats_gpu(a_t, 48000)
        anchor_emb = xvec_extractor(a_t.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
        anchor_emb /= np.linalg.norm(anchor_emb) + 1e-12

    out_dir = VOL_ROOT / "evals" / tag
    out_dir.mkdir(parents=True, exist_ok=True)

    # 1. 8-chunk sequential Japanese audiobook narration stability test
    chunk_wavs = []
    chunk_embs = []
    chunk_f0s = []
    chunk_rms = []
    for txt in JAPANESE_NARRATION_CHUNKS:
        seed_everything(42)
        res = runtime.generate(
            text=txt,
            prompt_audio_path=str(anchor_wav_path),
            prompt_text=anchor_text,
            language="JA",
            normalize_text=False,
            num_steps=num_steps,
            guidance_scale=guidance_scale,
            speaker_scale=speaker_scale,
        )
        wav = res["audio"].detach().float().cpu().squeeze().numpy().astype(np.float32)
        sr = int(res["sample_rate"])
        wav_norm = _normalize_lufs(wav, sr=sr, target_lufs=-20.0)
        chunk_wavs.append(wav_norm)
        with torch.inference_mode():
            wt = torch.from_numpy(wav_norm).to("cuda")
            f0_m, _ = _estimate_f0_stats_gpu(wt, sr)
            emb = xvec_extractor(wt.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
            emb /= np.linalg.norm(emb) + 1e-12
        chunk_embs.append(emb)
        chunk_f0s.append(f0_m)
        chunk_rms.append(float(20.0 * np.log10(np.sqrt(np.mean(wav * wav) + 1e-12))))

    pause = np.zeros(int(0.35 * 48000), dtype=np.float32)
    stitched = np.concatenate([x for w in chunk_wavs for x in (w, pause)][:-1])
    stitched_path = out_dir / f"{tag}_narration_8chunks.wav"
    sf.write(str(stitched_path), stitched, 48000, subtype="PCM_16")

    embs_arr = np.stack(chunk_embs, axis=0)
    adj_sims = [float(np.dot(embs_arr[i], embs_arr[i + 1])) for i in range(len(embs_arr) - 1)]
    anc_sims = [float(np.dot(embs_arr[i], anchor_emb)) for i in range(len(embs_arr))]
    f0_jumps = [abs(chunk_f0s[i + 1] - chunk_f0s[i]) for i in range(len(chunk_f0s) - 1) if chunk_f0s[i] > 0 and chunk_f0s[i + 1] > 0]

    # 2. 5 Japanese stress-test clips
    stress_results = []
    returned_wavs: dict[str, bytes] = {}
    s_buf = io.BytesIO()
    sf.write(s_buf, stitched, 48000, format="WAV", subtype="PCM_16")
    returned_wavs[f"{tag}_narration_8chunks.wav"] = s_buf.getvalue()

    for item in JAPANESE_STRESS_PROMPTS:
        pid = item["id"]
        seed_everything(42)
        res = runtime.generate(
            text=item["text"],
            prompt_audio_path=str(anchor_wav_path),
            prompt_text=anchor_text,
            language="JA",
            normalize_text=False,
            num_steps=num_steps,
            guidance_scale=guidance_scale,
            speaker_scale=speaker_scale,
        )
        wav = res["audio"].detach().float().cpu().squeeze().numpy().astype(np.float32)
        sr = int(res["sample_rate"])
        wav_norm = _normalize_lufs(wav, sr=sr, target_lufs=-20.0)
        with torch.inference_mode():
            wt = torch.from_numpy(wav_norm).to("cuda")
            f0_m, _ = _estimate_f0_stats_gpu(wt, sr)
            emb = xvec_extractor(wt.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
            emb /= np.linalg.norm(emb) + 1e-12
        sim = float(np.dot(emb, anchor_emb))
        out_p = out_dir / f"{tag}_{pid}.wav"
        sf.write(str(out_p), wav_norm, sr, subtype="PCM_16")
        buf = io.BytesIO()
        sf.write(buf, wav_norm, sr, format="WAV", subtype="PCM_16")
        returned_wavs[f"{tag}_{pid}.wav"] = buf.getvalue()
        stress_results.append(
            {
                "id": pid,
                "label": item["label"],
                "duration_s": round(len(wav_norm) / sr, 2),
                "campp_sim": round(sim, 4),
                "f0_med_hz": round(f0_m, 1),
            }
        )

    # 3. Same-sentence emotion controllability test (all locked to the exact same master_anchor!)
    emo_results = []
    for emo in ("untagged",) + EMOTION_EVAL_TAGS:
        txt_e = EMOTION_CONTROL_LINE if emo == "untagged" else f"[{emo}]{EMOTION_CONTROL_LINE}"
        seed_everything(42)
        res = runtime.generate(
            text=txt_e,
            prompt_audio_path=str(anchor_wav_path),
            prompt_text=anchor_text,
            language="JA",
            normalize_text=False,
            num_steps=num_steps,
            guidance_scale=guidance_scale,
            speaker_scale=speaker_scale,
        )
        wav = res["audio"].detach().float().cpu().squeeze().numpy().astype(np.float32)
        sr = int(res["sample_rate"])
        wav_norm = _normalize_lufs(wav, sr=sr, target_lufs=-20.0)
        with torch.inference_mode():
            wt = torch.from_numpy(wav_norm).to("cuda")
            f0_m, f0_i = _estimate_f0_stats_gpu(wt, sr)
            emb = xvec_extractor(wt.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
            emb /= np.linalg.norm(emb) + 1e-12
        sim = float(np.dot(emb, anchor_emb))
        out_p = out_dir / f"{tag}_emo_{emo}.wav"
        sf.write(str(out_p), wav_norm, sr, subtype="PCM_16")
        buf = io.BytesIO()
        sf.write(buf, wav_norm, sr, format="WAV", subtype="PCM_16")
        returned_wavs[f"{tag}_emo_{emo}.wav"] = buf.getvalue()
        emo_results.append(
            {
                "emotion": emo,
                "duration_s": round(len(wav_norm) / sr, 2),
                "campp_sim": round(sim, 4),
                "f0_med_hz": round(f0_m, 1),
                "f0_iqr_hz": round(f0_i, 1),
            }
        )

    summary = {
        "tag": tag,
        "model_path": model_path,
        "anchor_name": anchor_name,
        "anchor_f0_hz": round(anchor_f0, 1),
        "narration_8chunk": {
            "adj_campp_mean": round(float(np.mean(adj_sims)), 4),
            "adj_campp_min": round(float(np.min(adj_sims)), 4),
            "anchor_campp_mean": round(float(np.mean(anc_sims)), 4),
            "anchor_campp_min": round(float(np.min(anc_sims)), 4),
            "f0_mean_hz": round(float(np.mean([x for x in chunk_f0s if x > 0])), 1),
            "f0_jump_mean_hz": round(float(np.mean(f0_jumps)), 1) if f0_jumps else 0.0,
            "total_audio_s": round(len(stitched) / 48000.0, 1),
        },
        "stress_tests": stress_results,
        "emotion_control_tests": emo_results,
        "elapsed_s": round(time.time() - t0, 1),
    }
    (out_dir / "eval_summary.json").write_text(json.dumps(summary, indent=2, ensure_ascii=False), encoding="utf-8")
    vol.commit()
    print(f"[{tag}] EVAL DONE: {json.dumps(summary, ensure_ascii=False)}", flush=True)
    return {"summary": summary, "wavs": returned_wavs}


@app.function(
    image=dots_image,
    cpu=4,
    memory=8192,
    timeout=1800,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def push_checkpoint_to_hf(model_path: str, repo_id: str, private: bool = True, readme_md: str = "") -> dict:
    from huggingface_hub import HfApi

    vol.reload()
    api = HfApi(token=os.environ["HF_TOKEN"])
    api.create_repo(repo_id=repo_id, repo_type="model", private=private, exist_ok=True)
    api.upload_folder(folder_path=model_path, repo_id=repo_id, repo_type="model")
    extras = []
    anchor_dir = VOL_ROOT / "dataset" / "anchors"
    if anchor_dir.is_dir():
        api.upload_folder(folder_path=str(anchor_dir), path_in_repo="anchors", repo_id=repo_id, repo_type="model")
        extras.append("anchors/*")
    if readme_md.strip():
        api.upload_file(path_or_fileobj=readme_md.encode("utf-8"), path_in_repo="README.md", repo_id=repo_id, repo_type="model")
        extras.append("README.md")
    return {"url": f"https://huggingface.co/{repo_id}", "model_path": model_path, "extras": extras}


@app.local_entrypoint()
def main(
    stage: str = "filter",
    run_name: str = "marine_soar_emo_v1",
    model_path: str = "",
    tag: str = "eval",
    anchor_name: str = "master_anchor",
    max_steps: int = 1200,
    save_interval: int = 200,
    lr: float = 1.0e-5,
    llm_lr_mult: float = 0.30,
    freeze_embed_and_eos: bool = True,
    dataset_dir: str = "/vol/dataset_emo",
    guidance_scale: float = 1.10,
    repo_id: str = "",
):
    out_dir = SCRIPT_DIR / "out"
    out_dir.mkdir(parents=True, exist_ok=True)

    if stage == "filter":
        res = filter_and_build_dataset.remote()
        (out_dir / "stage1c_filter_report.json").write_text(
            json.dumps(res["report"], indent=2, ensure_ascii=False), encoding="utf-8"
        )
        anc_dir = out_dir / "anchors"
        anc_dir.mkdir(parents=True, exist_ok=True)
        for fname, data in res["anchor_wavs"].items():
            (anc_dir / fname).write_bytes(data)
        print(json.dumps(res["report"], indent=2, ensure_ascii=False))
    elif stage == "train":
        res = train_soar_sft.remote(
            run_name=run_name,
            learning_rate=lr,
            max_train_steps=max_steps,
            save_interval=save_interval,
            dataset_dir=dataset_dir,
            llm_lr_mult=llm_lr_mult,
            freeze_embed_and_eos=freeze_embed_and_eos,
        )
        print(json.dumps(res, indent=2, ensure_ascii=False))
    elif stage == "eval":
        res = eval_japanese_checkpoint.remote(
            model_path=model_path,
            tag=tag,
            anchor_name=anchor_name,
            guidance_scale=guidance_scale,
        )
        ev_dir = out_dir / "evals" / tag
        ev_dir.mkdir(parents=True, exist_ok=True)
        (ev_dir / "eval_summary.json").write_text(
            json.dumps(res["summary"], indent=2, ensure_ascii=False), encoding="utf-8"
        )
        for fname, data in res["wavs"].items():
            (ev_dir / fname).write_bytes(data)
        print(json.dumps(res["summary"], indent=2, ensure_ascii=False))
    elif stage == "eval-sweep":
        steps_list = [600, 800, 1000, 1200]
        args = [
            (f"/vol/runs/{run_name}/checkpoint-{st:08d}/model", f"{run_name}_{st}", anchor_name, 10, guidance_scale, 1.5)
            for st in steps_list
        ]
        results = list(eval_japanese_checkpoint.starmap(args))
        for r in results:
            t = r["summary"]["tag"]
            ev_dir = out_dir / "evals" / t
            ev_dir.mkdir(parents=True, exist_ok=True)
            (ev_dir / "eval_summary.json").write_text(
                json.dumps(r["summary"], indent=2, ensure_ascii=False), encoding="utf-8"
            )
            for fname, data in r["wavs"].items():
                (ev_dir / fname).write_bytes(data)
        print(json.dumps([r["summary"] for r in results], indent=2, ensure_ascii=False))
    elif stage == "push-hf":
        res = push_checkpoint_to_hf.remote(model_path=model_path, repo_id=repo_id, private=True)
        print(json.dumps(res, indent=2, ensure_ascii=False))
    else:
        raise ValueError(f"Unknown stage: {stage}")
