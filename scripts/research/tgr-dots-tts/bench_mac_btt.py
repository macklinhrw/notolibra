#!/usr/bin/env python3
"""Apple Silicon (M3 Max MPS) TTFA & RTF Streaming Benchmark for `dots-tts-tgr-mini-1b-cfg0` on Beyond the Timescape.

Uses native KV-cached streaming (`optimize=True`: CachedDiTRunner + StaticCache LLM + 4L PE streaming)
on Apple Silicon MPS (`bfloat16` or `float16`) with streaming `Vocos48kV3` (48 kHz) and BigVGAN comparison.

Every timing point calls `torch.mps.synchronize()` so TTFA and RTF reflect 100% honest wall-clock latency.
"""

from __future__ import annotations

import argparse
import json
import math
import sys
import time
from pathlib import Path
from typing import Any

import numpy as np
import pyloudnorm as pyln
import soundfile as sf
import torch

# WeTextProcessing (`tn` / `pynini`) has no macOS arm64 PyPI wheel; provide a clean passthrough shim
# when absent (our BTT prose is already cleaned by `clean_for_soar_tts` and runs with `normalize_text=False`).
try:
    import tn.chinese.normalizer  # type: ignore[import-not-found]
    import tn.english.normalizer  # type: ignore[import-not-found]
except ImportError:
    import types

    class _PassthroughNormalizer:
        def normalize(self, text: str) -> str:
            return text

    for _mod_name in ("tn", "tn.chinese", "tn.chinese.normalizer", "tn.english", "tn.english.normalizer"):
        _m = types.ModuleType(_mod_name)
        if _mod_name.endswith(".normalizer"):
            _m.Normalizer = _PassthroughNormalizer  # type: ignore[attr-defined]
        sys.modules[_mod_name] = _m

SCRIPT_DIR = Path(__file__).resolve().parent
DEFAULT_MODEL_DIR = Path.home() / "models" / "dots-tts-tgr-mini-28l-cfg0"
DEFAULT_CHAPTERS_JSON = SCRIPT_DIR / "out" / "chapters_to_render_noexcl.json"
DEFAULT_BTT_PARSED_JSON = SCRIPT_DIR / "out" / "btt_sample_parsed.json"
DEFAULT_OUT_DIR = SCRIPT_DIR / "out" / "mac_btt_bench_1_9b"


def _sync(device: torch.device) -> None:
    if device.type == "mps":
        torch.mps.synchronize()
    elif device.type == "cuda":
        torch.cuda.synchronize()


def _enable_mps_runtime(runtime, device: torch.device, dtype: torch.dtype) -> None:
    """Adapt DotsTtsRuntime + DotsTtsModel cleanly for Apple Silicon MPS bf16/fp16 KV-cached streaming."""
    from dots_tts.models.dots_tts.model import DotsTtsModel

    runtime.device = device
    model: DotsTtsModel = runtime.model
    model.to(device)
    # Keep prompt audio encoder (vocoder), speaker encoder, eos_proj, and projections in float32 (exact CUDA AMP match);
    # cast the 3 heavy transformer backbones (LLM, 4L PE, 18L DiT) to float16/bfloat16 on MPS.
    if device.type == "mps" and dtype in (torch.bfloat16, torch.float16):
        model.core.llm.to(dtype=dtype)
        model.core.patch_encoder.to(dtype=dtype)
        model.core.velocity_field_predictor.to(dtype=dtype)
        if hasattr(model, "vocoder") and model.vocoder is not None:
            model.vocoder.to(device=device, dtype=torch.float32)
        if hasattr(model, "xvector_extractor") and model.xvector_extractor is not None:
            model.xvector_extractor.to(device=device, dtype=torch.float32)


def _load_btt_chapters(max_chunks_per_ch: int) -> list[dict[str, Any]]:
    sys.path.insert(0, str(SCRIPT_DIR))
    from btt_parse import clean_for_soar_tts

    chapters: list[dict[str, Any]] = []

    # 1. Beyond the Timescape Ch 1 (exact cleaned chunks from chapters_to_render_noexcl.json)
    if DEFAULT_CHAPTERS_JSON.is_file():
        data = json.loads(DEFAULT_CHAPTERS_JSON.read_text(encoding="utf-8"))
        for item in data:
            if item.get("book_key") == "beyond_the_timescape_ch01":
                chunks = item["chunks"][:max_chunks_per_ch] if max_chunks_per_ch > 0 else item["chunks"]
                chapters.append(
                    {
                        "key": "btt_ch01_living",
                        "title": item["title"],
                        "total_chapter_chunks": len(item["chunks"]),
                        "chunks": chunks,
                    }
                )

    # 2. Beyond the Timescape Ch 5 & Ch 493 (dialogue-heavy & dramatic late chapters from btt_sample_parsed.json)
    if DEFAULT_BTT_PARSED_JSON.is_file():
        parsed = json.loads(DEFAULT_BTT_PARSED_JSON.read_text(encoding="utf-8"))
        for ch in parsed:
            cnum = int(ch["chapter_num"])
            if cnum not in (5, 493):
                continue
            # Group atomic spans into natural ~320-450 char narration chunks matching production chunking
            grouped: list[str] = [clean_for_soar_tts(ch["title"])]
            buf = ""
            for sp in ch.get("spans", []):
                txt = clean_for_soar_tts(sp.get("text", ""))
                if not txt:
                    continue
                if buf and len(buf) + 1 + len(txt) > 420:
                    grouped.append(buf)
                    buf = txt
                else:
                    buf = f"{buf} {txt}".strip() if buf else txt
            if buf:
                grouped.append(buf)
            chunks = grouped[:max_chunks_per_ch] if max_chunks_per_ch > 0 else grouped
            chapters.append(
                {
                    "key": f"btt_ch{cnum:03d}",
                    "title": ch["title"],
                    "total_chapter_chunks": len(grouped),
                    "chunks": chunks,
                }
            )
    return chapters


def norm_lufs(wav: np.ndarray) -> np.ndarray:
    if len(wav) < 48000 // 2:
        mx = float(np.max(np.abs(wav))) if len(wav) else 0.0
        return (wav * (0.84 / mx)).astype(np.float32) if mx > 0.84 else wav.astype(np.float32)
    meter = pyln.Meter(48000)
    l = meter.integrated_loudness(wav.astype(np.float64))
    if math.isfinite(l) and l > -60.0:
        wav = wav * (10.0 ** (max(-12.0, min(12.0, -20.0 - l)) / 20.0))
    mx = float(np.max(np.abs(wav)))
    if mx > 0.84:
        wav = wav * (0.84 / mx)
    return wav.astype(np.float32)


def run_streaming_chunk(
    *,
    runtime,
    vocos_v3,
    vocos_device: torch.device,
    device: torch.device,
    dtype: torch.dtype,
    precision_str: str,
    text: str,
    anchor_wav: str,
    anchor_txt: str,
    num_steps: int = 6,
    ode_method: str = "euler",
    time_shift: float = 0.4,
    speaker_scale: float = 1.5,
    use_bigvgan: bool = False,
    seed: int = 42,
) -> tuple[np.ndarray, dict[str, Any]]:
    from dots_tts.utils.util import seed_everything

    seed_everything(seed)
    _sync(device)
    t_req = time.perf_counter()

    prep = runtime._prepare_inputs(
        text=text,
        prompt_audio_path=anchor_wav,
        prompt_text=anchor_txt,
        normalize_text=False,
        template_name=None,
    )
    t_prep_done = time.perf_counter()

    stream_state = None
    bv_inf = None
    if not use_bigvgan:
        stream_state = vocos_v3.init_stream_state(batch_size=1, device=vocos_device)
    else:
        bv_inf = runtime.model._get_vocoder_inference()

    pcm_chunks: list[np.ndarray] = []
    latents_for_bv: list[torch.Tensor] = []
    patch_times_ms: list[float] = []
    voc_times_ms: list[float] = []

    ttfa_first_latent_ms: float | None = None
    ttfa_first_pcm_ms: float | None = None
    first_pcm_patch_idx: int | None = None
    first_pcm_samples: int = 0
    n_patches = 0

    t_prev = time.perf_counter()
    use_amp = device.type in ("cuda", "mps") and dtype in (torch.bfloat16, torch.float16)
    with torch.no_grad(), torch.autocast(device_type=device.type, dtype=dtype, enabled=use_amp):
        for lat_patch in runtime.model._generate_latents_stream(
            prep,
            precision=precision_str,
            ode_method=ode_method,
            num_steps=num_steps,
            guidance_scale=0.0,
            speaker_scale=speaker_scale,
            time_shift=time_shift,
        ):
            _sync(device)
            t_lat = time.perf_counter()
            n_patches += 1
            if n_patches == 1:
                ttfa_first_latent_ms = (t_lat - t_req) * 1000.0
            else:
                patch_times_ms.append((t_lat - t_prev) * 1000.0)

            if not use_bigvgan:
                t_v0 = time.perf_counter()
                pcm = vocos_v3.stream_step(lat_patch.to(device=vocos_device, dtype=torch.float32), stream_state)
                if vocos_device.type == "mps":
                    torch.mps.synchronize()
                t_v1 = time.perf_counter()
                voc_times_ms.append((t_v1 - t_v0) * 1000.0)
                if pcm.size(-1) > 0:
                    if ttfa_first_pcm_ms is None:
                        ttfa_first_pcm_ms = (t_v1 - t_req) * 1000.0
                        first_pcm_patch_idx = n_patches
                        first_pcm_samples = int(pcm.size(-1))
                    pcm_chunks.append(pcm.detach().cpu().squeeze().numpy())
            else:
                latents_for_bv.append(lat_patch.float())

            t_prev = time.perf_counter()

    if not use_bigvgan:
        t_v0 = time.perf_counter()
        tail = vocos_v3.flush(stream_state)
        if vocos_device.type == "mps":
            torch.mps.synchronize()
        voc_times_ms.append((time.perf_counter() - t_v0) * 1000.0)
        if tail.size(-1) > 0:
            if ttfa_first_pcm_ms is None:
                ttfa_first_pcm_ms = (time.perf_counter() - t_req) * 1000.0
                first_pcm_patch_idx = n_patches
                first_pcm_samples = int(tail.size(-1))
            pcm_chunks.append(tail.detach().cpu().squeeze().numpy())
        wav = np.concatenate(pcm_chunks, axis=0) if pcm_chunks else np.zeros((0,), dtype=np.float32)
    else:
        lat_all = torch.cat(latents_for_bv, dim=1)
        t_v0 = time.perf_counter()
        with torch.no_grad():
            wav_t = bv_inf.decode_latents(lat_all)
        _sync(device)
        voc_total_ms = (time.perf_counter() - t_v0) * 1000.0
        voc_times_ms.append(voc_total_ms)
        wav = wav_t.float().cpu().squeeze().numpy()
        ttfa_first_pcm_ms = (time.perf_counter() - t_req) * 1000.0
        first_pcm_patch_idx = n_patches
        first_pcm_samples = len(wav)

    total_s = time.perf_counter() - t_req
    audio_s = len(wav) / 48000.0
    rtf = total_s / max(1e-6, audio_s)
    has_nan = bool(not np.all(np.isfinite(wav)))
    if device.type == "mps":
        torch.mps.empty_cache()

    stats = {
        "chars": len(text),
        "patches": n_patches,
        "audio_s": round(audio_s, 3),
        "wall_s": round(total_s, 3),
        "rtf": round(rtf, 4),
        "prep_ms": round((t_prep_done - t_req) * 1000.0, 2),
        "ttfa_first_latent_ms": round(ttfa_first_latent_ms or 0.0, 1),
        "ttfa_first_pcm_ms": round(ttfa_first_pcm_ms or 0.0, 1),
        "first_pcm_patch_idx": first_pcm_patch_idx,
        "first_pcm_ms_of_audio": round(first_pcm_samples / 48.0, 1),
        "steady_patch_median_ms": round(float(np.median(patch_times_ms)) if patch_times_ms else 0.0, 2),
        "steady_patch_p90_ms": round(float(np.percentile(patch_times_ms, 90)) if patch_times_ms else 0.0, 2),
        "voc_step_median_ms": round(float(np.median(voc_times_ms)) if voc_times_ms else 0.0, 2),
        "has_nan": has_nan,
    }
    return wav.astype(np.float32), stats


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--model-dir", type=Path, default=DEFAULT_MODEL_DIR)
    ap.add_argument("--out-dir", type=Path, default=DEFAULT_OUT_DIR)
    ap.add_argument("--device", choices=["mps", "cpu"], default="mps")
    ap.add_argument("--precision", choices=["bfloat16", "float16", "float32"], default="float16")
    ap.add_argument("--vocos-device", choices=["cpu", "mps"], default="mps")
    ap.add_argument("--num-steps", type=int, default=6)
    ap.add_argument("--ode-method", choices=["euler", "dpm2m"], default="euler")
    ap.add_argument("--time-shift", type=float, default=0.4)
    ap.add_argument("--max-chunks-per-chapter", type=int, default=8)
    ap.add_argument("--also-bigvgan", action="store_true")
    ap.add_argument("--no-anchor-kv-cache", action="store_true")
    ap.add_argument("--out-tag", type=str, default="")
    args = ap.parse_args()

    args.out_dir.mkdir(parents=True, exist_ok=True)
    model_dir = args.model_dir
    anchor_wav = str(model_dir / "anchors" / "master_anchor.wav")
    anchor_txt = (model_dir / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()

    sys.path.insert(0, str(model_dir / "vocos_48k_v3"))
    from vocos_48k_v2 import Vocos48kV2
    from dots_tts.runtime import DotsTtsRuntime

    device = torch.device(args.device)
    dtype = {"bfloat16": torch.bfloat16, "float16": torch.float16, "float32": torch.float32}[args.precision]
    vocos_device = torch.device(args.vocos_device)
    anchor_kv_enabled = not args.no_anchor_kv_cache

    print(
        f"=== Mac M3 Max Benchmark ({model_dir.name}): device={device} precision={args.precision} "
        f"vocos_device={vocos_device} NFE={args.num_steps} anchor_kv_cache={anchor_kv_enabled} ===",
        flush=True,
    )
    t_load0 = time.perf_counter()
    rt = DotsTtsRuntime.from_pretrained(
        str(model_dir),
        precision="float32",
        optimize=True,
        max_generate_length=512,
    )
    rt.precision = args.precision
    _enable_mps_runtime(rt, device=device, dtype=dtype)
    if hasattr(rt.model, "set_anchor_dit_kv_cache"):
        rt.model.set_anchor_dit_kv_cache(anchor_kv_enabled)
    vocos_v3 = Vocos48kV2.from_pretrained(str(model_dir / "vocos_48k_v3"), device=str(vocos_device)).eval()
    _sync(device)
    load_s = time.perf_counter() - t_load0
    print(f"[Load] Model + Vocos48kV3 ready on {device}/{vocos_device} in {load_s:.2f}s", flush=True)

    # Test if MPS supports Vocos48kV3 natively if requested, else fallback to CPU cleanly
    if vocos_device.type == "mps":
        try:
            st_t = vocos_v3.init_stream_state(batch_size=1, device=vocos_device)
            _ = vocos_v3.stream_step(torch.randn(1, 4, 128, device=vocos_device), st_t)
            torch.mps.synchronize()
            print("[Vocos48kV3] MPS native irfft/stream_step verified OK!", flush=True)
        except Exception as e:
            print(f"[Vocos48kV3] MPS unsupported ({e}); falling back to CPU!", flush=True)
            vocos_device = torch.device("cpu")
            vocos_v3 = vocos_v3.to(vocos_device).eval()

    chapters = _load_btt_chapters(max_chunks_per_ch=args.max_chunks_per_chapter)
    assert chapters, "No Beyond the Timescape chapters found!"

    # Cold warmup / first-chunk measurement on Chapter 1 Chunk 0 ("Chapter one: Living.")
    # Note: we measure BOTH the cold first chunk (includes prompt conditioning + Metal shader compilation)
    # AND steady-state chunks across Chapter 1, Chapter 5, and Chapter 493!
    report: dict[str, Any] = {
        "model_dir": str(model_dir),
        "device": str(device),
        "precision": args.precision,
        "vocos_device": str(vocos_device),
        "num_steps": args.num_steps,
        "anchor_kv_cache": anchor_kv_enabled,
        "torch_version": torch.__version__,
        "load_s": round(load_s, 2),
        "chapters": {},
    }

    silence_gap = np.zeros(int(48000 * 0.35), dtype=np.float32)

    for ci, ch in enumerate(chapters):
        ckey = ch["key"]
        print(f"\n--- {ckey}: {ch['title']} ({len(ch['chunks'])}/{ch['total_chapter_chunks']} chunks) ---", flush=True)
        ch_stats: list[dict[str, Any]] = []
        ch_wavs: list[np.ndarray] = []

        for idx, chunk_text in enumerate(ch["chunks"]):
            wav, st = run_streaming_chunk(
                runtime=rt,
                vocos_v3=vocos_v3,
                vocos_device=vocos_device,
                device=device,
                dtype=dtype,
                precision_str=args.precision,
                text=chunk_text,
                anchor_wav=anchor_wav,
                anchor_txt=anchor_txt,
                num_steps=args.num_steps,
                ode_method=args.ode_method,
                time_shift=args.time_shift,
                seed=42 + idx,
            )
            st["chunk_idx"] = idx
            st["is_cold_first"] = (ci == 0 and idx == 0)
            st["text_preview"] = chunk_text[:72]
            ch_stats.append(st)
            ch_wavs.append(norm_lufs(wav))
            ch_wavs.append(silence_gap)
            print(
                f"  [{ckey} #{idx:02d}] chars={st['chars']:3d} audio={st['audio_s']:5.2f}s wall={st['wall_s']:5.2f}s "
                f"RTF={st['rtf']:.3f} | TTFA_lat={st['ttfa_first_latent_ms']:5.0f}ms TTFA_pcm={st['ttfa_first_pcm_ms']:5.0f}ms "
                f"(patch {st['first_pcm_patch_idx']}, {st['first_pcm_ms_of_audio']:.0f}ms) | "
                f"step={st['steady_patch_median_ms']:5.1f}ms voc={st['voc_step_median_ms']:4.1f}ms nan={st['has_nan']}",
                flush=True,
            )

        full_wav = np.concatenate(ch_wavs[:-1], axis=0) if ch_wavs else np.zeros((0,), dtype=np.float32)
        wav_path = args.out_dir / f"{ckey}_{args.device}_{args.precision}_v3.wav"
        sf.write(str(wav_path), full_wav, 48000, subtype="PCM_16")

        warm = [s for s in ch_stats if not s["is_cold_first"]]
        tot_audio = sum(s["audio_s"] for s in warm)
        tot_wall = sum(s["wall_s"] for s in warm)
        summary = {
            "title": ch["title"],
            "n_chunks_tested": len(ch_stats),
            "total_chapter_chunks": ch["total_chapter_chunks"],
            "wav_path": str(wav_path),
            "warm_total_audio_s": round(tot_audio, 2),
            "warm_total_wall_s": round(tot_wall, 2),
            "warm_aggregate_rtf": round(tot_wall / max(1e-6, tot_audio), 4),
            "warm_speedup_x": round(tot_audio / max(1e-6, tot_wall), 2),
            "warm_ttfa_latent_median_ms": round(float(np.median([s["ttfa_first_latent_ms"] for s in warm])), 1),
            "warm_ttfa_pcm_median_ms": round(float(np.median([s["ttfa_first_pcm_ms"] for s in warm])), 1),
            "warm_ttfa_pcm_min_ms": round(float(min(s["ttfa_first_pcm_ms"] for s in warm)), 1),
            "warm_ttfa_pcm_p90_ms": round(float(np.percentile([s["ttfa_first_pcm_ms"] for s in warm], 90)), 1),
            "warm_patch_median_ms": round(float(np.median([s["steady_patch_median_ms"] for s in warm])), 2),
            "warm_voc_median_ms": round(float(np.median([s["voc_step_median_ms"] for s in warm])), 2),
            "any_nan": any(s["has_nan"] for s in ch_stats),
            "chunks": ch_stats,
        }
        report["chapters"][ckey] = summary
        print(
            f"  ==> [{ckey} SUMMARY] warm_RTF={summary['warm_aggregate_rtf']:.3f} ({summary['warm_speedup_x']:.2f}x realtime) "
            f"| TTFA_pcm median={summary['warm_ttfa_pcm_median_ms']:.0f}ms (min {summary['warm_ttfa_pcm_min_ms']:.0f}ms, p90 {summary['warm_ttfa_pcm_p90_ms']:.0f}ms) "
            f"| {summary['warm_patch_median_ms']:.1f}ms / 160ms patch | saved {wav_path.name}",
            flush=True,
        )

    # Also test a short opening sentence (typical real-time reader first-sentence split!)
    short_sent = "It was the third lunar month, the beginning of spring, in a far corner of the eastern part of the continent of South Phoenix."
    _, st_short = run_streaming_chunk(
        runtime=rt, vocos_v3=vocos_v3, vocos_device=vocos_device, device=device,
        dtype=dtype, precision_str=args.precision, text=short_sent,
        anchor_wav=anchor_wav, anchor_txt=anchor_txt, num_steps=args.num_steps, seed=99,
    )
    report["short_first_sentence_test"] = st_short
    print(
        f"\n[Short 1st-Sentence Test] chars={st_short['chars']} audio={st_short['audio_s']:.2f}s "
        f"TTFA_lat={st_short['ttfa_first_latent_ms']:.0f}ms TTFA_pcm={st_short['ttfa_first_pcm_ms']:.0f}ms "
        f"RTF={st_short['rtf']:.3f}",
        flush=True,
    )

    if args.also_bigvgan and chapters:
        print("\n--- BigVGAN Comparison on BTT Ch1 Chunk 1 ---", flush=True)
        wav_bv, st_bv = run_streaming_chunk(
            runtime=rt, vocos_v3=vocos_v3, vocos_device=vocos_device, device=device,
            dtype=dtype, precision_str=args.precision, text=chapters[0]["chunks"][1],
            anchor_wav=anchor_wav, anchor_txt=anchor_txt, num_steps=args.num_steps,
            use_bigvgan=True, seed=43,
        )
        sf.write(str(args.out_dir / f"btt_ch01_chunk01_{args.device}_{args.precision}_bigvgan.wav"), norm_lufs(wav_bv), 48000, subtype="PCM_16")
        report["bigvgan_comparison_ch01_chunk01"] = st_bv
        print(f"  [BigVGAN Ch1 #01] audio={st_bv['audio_s']:.2f}s wall={st_bv['wall_s']:.2f}s RTF={st_bv['rtf']:.3f} voc_ms={st_bv['voc_step_median_ms']:.0f}ms", flush=True)

    tag = f"_{args.out_tag}" if args.out_tag else ("_anchorkv" if anchor_kv_enabled else "_noanchorkv")
    rep_path = args.out_dir / f"report_{args.device}_{args.precision}_vocos{args.vocos_device}{tag}.json"
    rep_path.write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
    print(f"\nSAVED REPORT -> {rep_path}", flush=True)


if __name__ == "__main__":
    main()
