#!/usr/bin/env python3
"""Bake a new static character anchor WAV by blending/extrapolating CAM++ voices on dots.tts-soar.

Usage (on your Fedora rig with dots.tts installed):
  # Blend two anchors 60/40:
  python bake_voice.py \\
    --model ./dots-tts-tgr-soar-v2 \\
    --mix anchors/characters/voice_05/voice_05_anchor.wav:0.6,anchors/rare/rare_06_anchor.wav:0.4 \\
    --out anchors/custom/young_heroine.wav

  # Extrapolate further away from the default narrator:
  python bake_voice.py \\
    --model ./dots-tts-tgr-soar-v2 \\
    --mix anchors/characters/voice_06/voice_06_anchor.wav:1.45,anchors/master_anchor.wav:-0.45 \\
    --out anchors/custom/deep_villain.wav

  # Optional cross-conditioning (take cadence/accent from a base anchor + blended timbre):
  python bake_voice.py \\
    --model ./dots-tts-tgr-soar-v2 \\
    --mix anchors/characters/voice_05/voice_05_anchor.wav:0.75,anchors/characters/voice_07/voice_07_anchor.wav:0.25 \\
    --cadence-wav anchors/characters/voice_05/voice_05_anchor.wav \\
    --cadence-text "So, what are you going to do? The Hansons won't be back in time, and there aren't any more horses for sale." \\
    --out anchors/custom/regal_lady.wav

Outputs both `<out>.wav` (48 kHz, -20 LUFS) and `<out>.txt` so it drops directly into
FastDotsTtsEngine as a standard static (prompt_audio, prompt_text) anchor at full speed.
"""

from __future__ import annotations

import argparse
import math
from pathlib import Path

import numpy as np
import soundfile as sf
import torch

DEFAULT_BAKE_TEXT = (
    "When the fog lifted over the harbor, only three trading ships remained tied along the stone pier. "
    "The dockmaster checked his ledger twice, nodded once to the watchman, and walked back inside."
)


def _normalize_lufs(wav: np.ndarray, sr: int = 48000, target_lufs: float = -20.0, peak_limit_db: float = -1.5) -> np.ndarray:
    try:
        import pyloudnorm as pyln

        loudness = pyln.Meter(sr).integrated_loudness(wav.astype(np.float64))
        if math.isfinite(loudness) and loudness > -60.0:
            gain_db = max(-12.0, min(12.0, target_lufs - loudness))
            wav = wav * (10.0 ** (gain_db / 20.0))
    except ImportError:
        rms = float(np.sqrt(np.mean(wav**2) + 1e-12))
        wav = wav * (10.0 ** (-20.0 / 20.0) / rms)
    peak_lin = 10.0 ** (peak_limit_db / 20.0)
    mx = float(np.max(np.abs(wav)))
    if mx > peak_lin:
        wav = wav * (peak_lin / mx)
    return wav.astype(np.float32)


def _clear_model_caches(model) -> None:
    for attr in dir(model):
        if "cache" in attr.lower():
            obj = getattr(model, attr, None)
            if isinstance(obj, dict):
                obj.clear()


def main() -> None:
    parser = argparse.ArgumentParser(description="Bake a blended/extrapolated static voice anchor WAV.")
    parser.add_argument("--model", required=True, help="Path or HF repo id for dots-tts-tgr-soar-v2")
    parser.add_argument(
        "--mix",
        required=True,
        help="Comma-separated `path.wav:weight` entries (negative weights extrapolate away from that voice).",
    )
    parser.add_argument("--out", required=True, help="Output .wav path (also writes matching .txt)")
    parser.add_argument("--text", default=DEFAULT_BAKE_TEXT, help="Neutral 10-12s anchor text to synthesize")
    parser.add_argument("--cadence-wav", default=None, help="Optional base anchor WAV for cadence/accent cross-conditioning")
    parser.add_argument("--cadence-text", default=None, help="Transcript of --cadence-wav (required if --cadence-wav is set)")
    parser.add_argument("--cfg", type=float, default=1.05, help="CFG guidance_scale (default: 1.05)")
    parser.add_argument("--speaker-scale", type=float, default=1.5, help="CAM++ speaker_scale (default: 1.5)")
    parser.add_argument("--steps", type=int, default=10, help="ODE steps (default: 10)")
    parser.add_argument("--seed", type=int, default=42, help="Random seed")
    args = parser.parse_args()

    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    items = []
    for entry in args.mix.split(","):
        entry = entry.strip()
        if not entry:
            continue
        wav_s, w_s = entry.rsplit(":", 1)
        items.append((Path(wav_s), float(w_s)))
    if not items:
        raise SystemExit("No valid --mix entries provided.")

    runtime = DotsTtsRuntime.from_pretrained(args.model, precision="bfloat16", optimize=False, max_generate_length=420)
    model = runtime.model
    xvec = model.xvector_extractor

    unit_vecs = []
    norms = []
    for wp, _ in items:
        wav, _ = sf.read(str(wp), dtype="float32")
        if wav.ndim > 1:
            wav = wav.mean(axis=1)
        with torch.inference_mode():
            e = xvec(torch.from_numpy(wav).unsqueeze(0).unsqueeze(0).to(runtime.device)).detach().float()
        n = float(torch.linalg.norm(e).item())
        norms.append(n)
        unit_vecs.append(e.cpu().numpy().reshape(-1) / (n + 1e-12))

    blended = np.zeros_like(unit_vecs[0])
    for u, (_, w) in zip(unit_vecs, items):
        blended += w * u
    blended /= np.linalg.norm(blended) + 1e-12
    target_xvec = torch.from_numpy(blended * float(np.mean(norms))).unsqueeze(0).to(device=runtime.device, dtype=torch.float32)

    _clear_model_caches(model)
    orig_forward = xvec.forward
    called = [0]

    def _custom_forward(*f_args, **f_kwargs):
        called[0] += 1
        return target_xvec

    xvec.forward = _custom_forward
    try:
        seed_everything(args.seed)
        prompt_wav = args.cadence_wav or str(items[0][0])
        prompt_txt = args.cadence_text if args.cadence_wav else None
        res = runtime.generate(
            text=args.text,
            prompt_audio_path=prompt_wav,
            prompt_text=prompt_txt,
            num_steps=args.steps,
            guidance_scale=args.cfg,
            speaker_scale=args.speaker_scale,
        )
        assert called[0] >= 1, "Custom xvector hook did not fire (unexpected cache hit)."
    finally:
        xvec.forward = orig_forward
        _clear_model_caches(model)

    out_wav = Path(args.out)
    out_wav.parent.mkdir(parents=True, exist_ok=True)
    sr = int(res["sample_rate"])
    audio = _normalize_lufs(res["audio"].detach().float().cpu().squeeze().numpy(), sr=sr)
    sf.write(str(out_wav), audio, sr, subtype="PCM_16")
    out_wav.with_suffix(".txt").write_text(args.text.strip() + "\n", encoding="utf-8")
    print(f"Baked {out_wav} ({len(audio)/sr:.2f}s) + {out_wav.with_suffix('.txt')}")


if __name__ == "__main__":
    main()
