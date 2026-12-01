#!/usr/bin/env python3
"""Download our private HF V4.5 True-TGR checkpoints & run REAL M3 Max 4-Bit MLX (`q4_mixed46_dyn`) verification!"""

from __future__ import annotations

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

from bench_mlx_6bit import CACHE_NPZ, ensure_anchor_cache, norm_lufs
from dots_tts_mlx import DotsTtsMLX, load_vocoder_mlx

MODELS_ROOT = Path.home() / "models"
ARTIFACT_OUT = Path(
    "/Users/macklinrw/.t3/userdata/providers/antigravity/"
    "ac0a3dfd6dddb20962cecff6ee5fe65e19d3923be20e52c5ab52ff877f7e4c32/"
    "antigravity-acp/brain/6dc944e8-20af-4496-b336-7a74db97be27/dit_steps_ab/mlx_v45_verified"
)

PASSAGES = [
    (
        "ch01_traversed",
        "What had once been bustling city streets were now desolate. In the past, people had traversed these dusty paths, "
        "but not anymore. The only things left behind were mangled flesh, dirt, and shredded paper, mixed into a bloody paste "
        "that could only be described as shocking and ghastly.",
    ),
    (
        "ch01_overturned",
        "Not far in the distance was an overturned horse cart, stuck in the mud and nearly broken to bits. "
        "Draped on the axle was a rabbit doll swaying in the wind, its white fur long since stained red with blood. "
        "Its cloudy eyes brimmed with animosity as it stared blankly at the blood-splattered cobblestones ahead of it.",
    ),
    (
        "ib_opening",
        "Chapter 1. The rainforest was thick with wet green heat. Zhen Jin lay motionless beside a gnarled root, "
        "listening to the distant call of strange birds while the smell of damp earth and bruised leaves filled his lungs.",
    ),
    (
        "ch05_forbidden",
        "Chapter 5: Scavenger base camp. The forbidden region on this eastern part of South Phoenix wasn't a very large place. "
        "The city ruins Xu Qing and the scavengers left behind were just on the periphery.",
    ),
    (
        "ch493_activated",
        "Xu Qing descended, wreathed in daybreak light. He attacked ferociously, without holding anything back. "
        "He even activated his Ghost Emperor Heavenly Palace, causing the extremely terrifying pressure of the Ghost Emperor mountain to appear above him.",
    ),
    (
        "unseen_dialogue",
        '"You brought me all the way up here just to look at a broken compass?" she asked, '
        'pulling her coat tighter against the wind. He did not turn around. '
        '"Look at the needle, Elena. It is not broken. It is pointing straight down."',
    ),
]


def quantize_q4_mixed46(model: DotsTtsMLX) -> float:
    """Exact winning production M3 Max quantization (`q4_mixed46_dyn`: top-6 sensitive MLPs + all attn at 6-bit, rest 4-bit g=32, Q8 DiT)."""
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


def bench_model(tag: str, repo_id: str, local_dir: Path) -> dict[str, Any]:
    print(f"\n================ [{tag}] Benchmarking {repo_id} on M3 Max MLX ================", flush=True)
    local_dir.mkdir(parents=True, exist_ok=True)
    have_local = (
        (local_dir / "model.safetensors").is_file()
        and (local_dir / "ode_schedule.json").is_file()
        and (local_dir / "vocos_48k_v3" / "vocos_48k_v2.safetensors").is_file()
    )
    if not have_local:
        snapshot_download(
            repo_id=repo_id,
            local_dir=str(local_dir),
            ignore_patterns=["vocoder.safetensors"],
        )
    else:
        print(f"  Using complete local model directory: {local_dir}", flush=True)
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
    anchor = model.load_anchor_cache(CACHE_NPZ)
    print(f"  Loaded & quantized q4_mixed46_dyn: {total_mb:.1f} MB | vocoder={type(vocoder).__name__}", flush=True)

    ode_solver = str(ode_cfg.get("ode_solver", "euler"))
    num_steps = int(ode_cfg.get("nfe", 3))
    shift = float(ode_cfg.get("shift", 0.4))
    noise_temp = float(ode_cfg.get("noise_temp", 0.95))
    t_mid = float(ode_cfg.get("t_mid", 0.50))
    eps1_temp = float(ode_cfg.get("eps1_temp", 0.45))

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
            out_p = ARTIFACT_OUT / f"{tag}_mlx_q4__{pk}.wav"
            out_p.parent.mkdir(parents=True, exist_ok=True)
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

    # Cold warmup pass (populates Metal shader cache + anchor DiT KV cache!)
    w0 = run_one("warmup", PASSAGES[3][1], seed=99, save=False)
    print(f"  [Cold warmup] {w0}", flush=True)

    rows = []
    for idx, (pk, txt) in enumerate(PASSAGES):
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
        "tag": tag,
        "repo_id": repo_id,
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
        f"  ==> [{tag} M3 MAX MLX q4_mixed46_dyn] {summary['speed_x']:.2f}x RT | "
        f"warm TTFA={summary['ttfa_pcm_med_ms']:.1f} ms | step={summary['step_med_ms']:.2f} ms | {total_mb:.1f} MB",
        flush=True,
    )
    del model, vocoder
    mx.clear_cache()
    return summary


def main():
    import argparse
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", type=str, default=None, choices=["v45_nfe3", "v45_nfe2"])
    args = ap.parse_args()

    ensure_anchor_cache()
    ARTIFACT_OUT.mkdir(parents=True, exist_ok=True)
    out_json = ARTIFACT_OUT / "mlx_v45_bench.json"
    res = json.loads(out_json.read_text(encoding="utf-8")) if out_json.is_file() else {}
    targets = [
        ("v45_nfe3", "macklinrw/dots-tts-tgr-mini-28l-nfe3-dmd2-v45", MODELS_ROOT / "dots-tts-tgr-mini-28l-nfe3-v45"),
        ("v45_nfe2", "macklinrw/dots-tts-tgr-mini-28l-nfe2-dmd2-v45", MODELS_ROOT / "dots-tts-tgr-mini-28l-nfe2-v45"),
    ]
    for tag, repo, ldir in targets:
        if args.only and tag != args.only:
            continue
        res[tag] = bench_model(tag, repo, ldir)
        out_json.write_text(json.dumps(res, indent=2), encoding="utf-8")
    print("\n=== M3 MAX MLX V4.5 VERIFICATION COMPLETE! ===", flush=True)


if __name__ == "__main__":
    main()
