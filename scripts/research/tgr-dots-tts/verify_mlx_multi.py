#!/usr/bin/env python3
"""Real M3 Max 4-Bit MLX (`q4_mixed46_dyn`) verification for Multilingual V4.5 True-Voice NFE=3 (JA Marine & ZH Wu Wen)!"""

from __future__ import annotations

import argparse
import json
import sys
import time
from pathlib import Path
from typing import Any

import mlx.core as mx
import mlx.nn as nn
import numpy as np
import soundfile as sf
from huggingface_hub import snapshot_download

SCRIPT_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPT_DIR))

from bench_mlx_6bit import norm_lufs
from dots_tts_mlx import DotsTtsMLX, load_vocoder_mlx

MODELS_ROOT = Path.home() / "models"
ARTIFACT_BASE = Path(
    "/Users/macklinrw/.t3/userdata/providers/antigravity/"
    "ac0a3dfd6dddb20962cecff6ee5fe65e19d3923be20e52c5ab52ff877f7e4c32/"
    "antigravity-acp/brain/6dc944e8-20af-4496-b336-7a74db97be27/dit_steps_ab"
)

SPECS: dict[str, dict[str, Any]] = {
    "ja_marine": {
        "repo_id": "macklinrw/dots-tts-marine-mini-28l-nfe3-dmd2-v45",
        "local_dir": MODELS_ROOT / "dots-tts-marine-mini-28l-nfe3-v45",
        "artifact_dir": ARTIFACT_BASE / "mlx_ja_marine",
        "language": "JA",
        "passages": [
            (
                "unseen_narration",
                "<calm>夕暮れの港には、潮の香りとともに静かな波の音が響いていた。"
                "古い石畳の路地を抜けると、小さな灯台の明かりが遠くの水平線を照らしている。",
            ),
            (
                "unseen_dialogue",
                "<happy>あほーい！みんな今日もおつかれさまー！"
                "ねえねえ聞いて聞いて、さっきコンビニで新作のプリン見つけちゃったんだよ！",
            ),
            (
                "unseen_excited",
                "<excited>うわあああ！ちょっと待って、今の見た！？すごすぎるんだけど！"
                "これ絶対クリップ案件だって、みんな最高すぎるよー！",
            ),
            (
                "unseen_angry",
                "<angry>こら一味！また船長のことを昭和扱いしたでしょ！"
                "ちゃんと聞けー、船長はぴちぴちの永遠の十七歳なんだからね！",
            ),
            (
                "unseen_sad",
                "<sad>そっか……もう時間なんだね。みんなとバイバイするの、やっぱりちょっと寂しいな。",
            ),
        ],
    },
    "zh_wuwen": {
        "repo_id": "macklinrw/dots-tts-lotm-wuwen-mini-28l-nfe3-dmd2-v45",
        "local_dir": MODELS_ROOT / "dots-tts-lotm-wuwen-mini-28l-nfe3-v45",
        "artifact_dir": ARTIFACT_BASE / "mlx_zh_wuwen",
        "language": "ZH",
        "passages": [
            (
                "unseen_mystery",
                "深夜的贝克兰德弥漫着刺骨的寒雾，马车车轮碾过湿滑的石板路，发出沉闷而单调的声响。"
                "他轻轻推开那扇斑驳的木门，屋内唯有一盏摇曳的煤油灯静静燃烧。",
            ),
            (
                "unseen_dialogue",
                "“你确定这份情报没有问题？”低沉的声音在昏暗的房间里响起。"
                "对面的人沉默片刻，缓缓摇了摇头：“如果我说错了，今晚我们谁都走不出这条街。”",
            ),
            (
                "unseen_action",
                "话音未落，一道刺目的雷光撕裂夜空！他反手拔出腰间的短剑，借着微弱的电光侧身避开致命一击，"
                "脚下发力，瞬间欺近黑衣人的身前。",
            ),
            (
                "unseen_polyphones",
                "银行行长重新核对了长长的账簿，觉得这件事大有作为，"
                "便在朝阳初升时背起行囊，一边听着悠扬的音乐一边踏上了行程。",
            ),
        ],
    },
}


def quantize_q4_mixed46(model: DotsTtsMLX) -> float:
    prot_set = {0, 1, 2, 3, 26, 27}
    for li, lay in enumerate(model.llm.layers):
        nn.quantize(lay.self_attn, group_size=64, bits=6, mode="affine")
        if li in prot_set:
            nn.quantize(lay.mlp, group_size=64, bits=6, mode="affine")
        else:
            nn.quantize(lay.mlp, group_size=32, bits=4, mode="affine")
    mx.eval(model.parameters())
    from mlx.utils import tree_flatten
    return round(sum(v.nbytes for _, v in tree_flatten(model.parameters())) / (1024 * 1024), 1)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--target", choices=list(SPECS.keys()), required=True)
    args = ap.parse_args()
    spec = SPECS[args.target]
    local_dir: Path = spec["local_dir"]
    art_dir: Path = spec["artifact_dir"]
    art_dir.mkdir(parents=True, exist_ok=True)
    local_dir.mkdir(parents=True, exist_ok=True)

    have_local = (
        (local_dir / "model.safetensors").is_file()
        and (local_dir / "ode_schedule.json").is_file()
        and (local_dir / "anchors" / "master_anchor_mlx_cache.npz").is_file()
        and (local_dir / "vocos_48k_v3" / "vocos_48k_v2.safetensors").is_file()
    )
    if not have_local:
        print(f"[{args.target}] Downloading {spec['repo_id']} -> {local_dir} (skipping 723 MB vocoder.safetensors)...", flush=True)
        snapshot_download(
            repo_id=spec["repo_id"],
            local_dir=str(local_dir),
            ignore_patterns=["vocoder.safetensors"],
        )
    else:
        print(f"[{args.target}] Using complete local model directory: {local_dir}", flush=True)

    ode_cfg = json.loads((local_dir / "ode_schedule.json").read_text(encoding="utf-8"))
    print(f"  ode_schedule.json: {ode_cfg}", flush=True)

    vocoder = load_vocoder_mlx(local_dir / "vocos_48k_v3")
    model, tok, _ = DotsTtsMLX.from_pretrained(
        local_dir,
        dtype=mx.float16,
        llm_bits=None,
        embed_bits=8,
        dit_bits=8,
        dit_group_size=64,
        pe_bits=8,
    )
    total_mb = quantize_q4_mixed46(model)
    anchor = model.load_anchor_cache(local_dir / "anchors" / "master_anchor_mlx_cache.npz")
    print(f"  Loaded & quantized q4_mixed46_dyn: {total_mb:.1f} MB | lang={spec['language']}", flush=True)

    ode_solver = str(ode_cfg.get("ode_solver", "euler"))
    num_steps = int(ode_cfg.get("nfe", 3))
    shift = float(ode_cfg.get("shift", 0.4))
    noise_temp = float(ode_cfg.get("noise_temp", 0.95))
    t_mid = float(ode_cfg.get("t_mid", 0.50))
    eps1_temp = float(ode_cfg.get("eps1_temp", 0.0))

    def run_one(pk: str, text: str, seed: int, save: bool = True) -> dict[str, Any]:
        vst = vocoder.init_stream_state()
        pcm_chunks: list[np.ndarray] = []
        t_start = time.perf_counter()
        ttfa_lat_ms = None
        ttfa_pcm_ms = None
        step_times = []
        t_prev = t_start
        for patch in model.generate_latents_stream(
            tokenizer=tok,
            anchor=anchor,
            text=text,
            language=spec["language"],
            num_steps=num_steps,
            time_shift=shift,
            ode_solver=ode_solver,
            noise_temp=noise_temp,
            t_mid=t_mid,
            eps1_temp=eps1_temp,
            seed=seed,
        ):
            t_lat = time.perf_counter()
            if ttfa_lat_ms is None:
                ttfa_lat_ms = (t_lat - t_start) * 1000.0
            pcm = vocoder.stream_step(patch, vst)
            t_voc = time.perf_counter()
            step_times.append((t_voc - t_prev) * 1000.0)
            t_prev = t_voc
            if len(pcm) > 0:
                pcm_chunks.append(pcm)
                if ttfa_pcm_ms is None:
                    ttfa_pcm_ms = (t_voc - t_start) * 1000.0
        tail = vocoder.flush(vst)
        if len(tail) > 0:
            pcm_chunks.append(tail)
        wall_s = time.perf_counter() - t_start
        wav = np.concatenate(pcm_chunks, axis=0) if pcm_chunks else np.zeros((0,), dtype=np.float32)
        audio_s = len(wav) / 48000.0
        if save:
            out_p = art_dir / f"{args.target}_v45_nfe3_mlx_q4__{pk}.wav"
            sf.write(str(out_p), norm_lufs(wav), 48000, subtype="PCM_16")
        return {
            "pk": pk,
            "audio_s": round(audio_s, 2),
            "wall_s": round(wall_s, 3),
            "speed_x": round(audio_s / max(1e-6, wall_s), 2),
            "ttfa_lat_ms": round(ttfa_lat_ms or 0.0, 1),
            "ttfa_pcm_ms": round(ttfa_pcm_ms or 0.0, 1),
            "step_med_ms": round(float(np.median(step_times[1:])) if len(step_times) > 1 else 0.0, 2),
        }

    w0 = run_one("warmup", spec["passages"][0][1], seed=99, save=False)
    print(f"  [Cold warmup] {w0}", flush=True)

    rows = []
    for idx, (pk, txt) in enumerate(spec["passages"]):
        r = run_one(pk, txt, seed=42 + idx, save=True)
        rows.append(r)
        print(
            f"    {pk:18s} | {r['audio_s']:5.2f}s in {r['wall_s']:5.2f}s ({r['speed_x']:4.2f}x RT) "
            f"| TTFA_pcm={r['ttfa_pcm_ms']:5.1f} ms | step={r['step_med_ms']:5.2f} ms",
            flush=True,
        )

    tot_a = sum(r["audio_s"] for r in rows)
    tot_w = sum(r["wall_s"] for r in rows)
    summary = {
        "target": args.target,
        "repo_id": spec["repo_id"],
        "total_mb": total_mb,
        "ode_schedule": ode_cfg,
        "warm_audio_s": round(tot_a, 2),
        "warm_wall_s": round(tot_w, 2),
        "speed_x": round(tot_a / max(1e-6, tot_w), 2),
        "ttfa_pcm_med_ms": round(float(np.median([r["ttfa_pcm_ms"] for r in rows])), 1),
        "step_med_ms": round(float(np.median([r["step_med_ms"] for r in rows])), 2),
        "passages": rows,
    }
    print(
        f"  ==> [{args.target} M3 MAX MLX q4_mixed46_dyn] {summary['speed_x']:.2f}x RT | "
        f"warm TTFA={summary['ttfa_pcm_med_ms']:.1f} ms | step={summary['step_med_ms']:.2f} ms | {total_mb:.1f} MB",
        flush=True,
    )
    (art_dir / "mlx_bench.json").write_text(json.dumps(summary, indent=2, ensure_ascii=False), encoding="utf-8")


if __name__ == "__main__":
    main()
