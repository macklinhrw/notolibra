"""Fast 4-GPU A/B prosody & continuity sweep on tgr_soar_v2.

Tests inference levers for:
  1) Random shouting on '!' (base SOAR prior + webnovel '!' inflation + CFG=1.2)
  2) Subtle over-expressiveness on mundane back-to-back sentences (short static chunks vs longer chunks vs hybrid rolling)

Variants compared on the exact same IB Ch1 + RI Ch1 passages (~80s each):
  A_current_cfg12        : v2_1800, static_anchor, ~250-char chunks, raw '!', cfg=1.2 (control)
  B_long_clean_cfg10     : v2_1800, static_anchor, ~500-char chunks, calm '!' cleanup, cfg=1.0
  C_long_clean_cfg105    : v2_1800, static_anchor, ~500-char chunks, calm '!' cleanup, cfg=1.05
  D_rolling_clean_cfg105 : v2_1800, hybrid_rolling (master g_cond + prev tail), calm '!' cleanup, cfg=1.05
  E_v2_1350_long_cfg105  : v2_1350 (earlier ckpt), static_anchor, ~500-char chunks, calm '!' cleanup, cfg=1.05
"""

from __future__ import annotations

import json
import math
import re
import time
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("tgr-dots-ab")
vol = modal.Volume.from_name("tts-tgr", create_if_missing=True)
VOL_ROOT = Path("/vol")

# Identical cached base layers as modal_dots.py (0s image rebuild!)
ab_image = (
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


def calm_webnovel_punctuation(text: str) -> str:
    """Tame webnovel exclamation inflation without flattening genuine short outbursts.

    Rules:
      - Outside quotes: '!' -> '.' and '?!' -> '?' (webnovel narration '!' is emphasis, not shouting).
      - Inside quotes: keep '!' only on short punchy outbursts (<= 6 words); soften longer
        multi-clause quoted sentences from '!' -> '.' so the model stays intense without yelling.
      - Collapse repeated '!!+' -> '!' first, and soften shouted ALL-CAPS words (len >= 3) like RUN -> run.
    """
    t = re.sub(r"!{2,}", "!", text)
    t = re.sub(r"\?!|!\?", "?", t)

    # Soften ALL-CAPS shouted words (3+ uppercase letters) to normal case
    def _uncaps(m: re.Match) -> str:
        w = m.group(0)
        if w in {"I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X"}:
            return w
        return w.lower()

    t = re.sub(r"\b[A-Z]{3,}\b", _uncaps, t)

    # Split into alternating [outside_quote, "inside_quote", outside_quote, ...]
    parts = re.split(r'("[^"]*")', t)
    out_parts = []
    for part in parts:
        if not part:
            continue
        if part.startswith('"') and part.endswith('"'):
            inner = part[1:-1]
            # Split inner sentences while keeping delimiters
            segs = re.split(r"([.!?]+)", inner)
            rebuilt = []
            for i in range(0, len(segs), 2):
                clause = segs[i]
                punct = segs[i + 1] if i + 1 < len(segs) else ""
                if "!" in punct:
                    n_words = len(re.findall(r"[A-Za-z0-9']+", clause))
                    if n_words > 6:
                        punct = "."
                rebuilt.append(clause + punct)
            out_parts.append('"' + "".join(rebuilt) + '"')
        else:
            out_parts.append(part.replace("!", "."))
    return "".join(out_parts)


def pack_chunks(chunks: list[str], target_chars: int = 500, keep_first_separate: bool = True) -> list[str]:
    """Merge consecutive small chunks into ~target_chars (~25-30s) chunks for natural paragraph flow."""
    if not chunks:
        return []
    out: list[str] = []
    start = 0
    if keep_first_separate and chunks[0].lower().startswith("chapter "):
        out.append(chunks[0])
        start = 1
    buf = ""
    for c in chunks[start:]:
        c = c.strip()
        if not c:
            continue
        if not buf:
            buf = c
        elif len(buf) + 1 + len(c) <= target_chars:
            buf = buf + " " + c
        else:
            out.append(buf)
            buf = c
    if buf:
        out.append(buf)
    return out


def _normalize_lufs(wav, sr: int = 48000, target_lufs: float = -20.0, peak_limit_db: float = -1.5):
    import numpy as np
    import pyloudnorm as pyln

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


def _generate_hybrid_chunk(
    runtime,
    *,
    text: str,
    master_cond,
    tail_audio_path: Path,
    tail_text: str,
    num_steps: int,
    guidance_scale: float,
    speaker_scale: float,
    seed: int,
):
    from dots_tts.models.dots_tts.model import _PromptConditioning
    from dots_tts.utils.util import seed_everything

    model = runtime.model
    orig_prepare = model._prepare_prompt_conditioning

    def hybrid_prepare(prompt_audio, *, use_prompt_prefill: bool, speaker_scale: float = 1.5):
        tail_cond = orig_prepare(
            prompt_audio, use_prompt_prefill=use_prompt_prefill, speaker_scale=speaker_scale
        )
        return _PromptConditioning(
            prompt_patches=tail_cond.prompt_patches,
            prompt_latents=tail_cond.prompt_latents,
            g_cond=master_cond.g_cond.to(dtype=tail_cond.g_cond.dtype, device=tail_cond.g_cond.device),
        )

    model._prepare_prompt_conditioning = hybrid_prepare
    try:
        seed_everything(seed)
        return runtime.generate(
            text=text,
            prompt_audio_path=str(tail_audio_path),
            prompt_text=tail_text,
            num_steps=num_steps,
            guidance_scale=guidance_scale,
            speaker_scale=speaker_scale,
        )
    finally:
        model._prepare_prompt_conditioning = orig_prepare


@app.function(
    image=ab_image,
    gpu=["H100", "H200", "B200", "A100-80GB", "L40S"],
    cpu=4,
    memory=32768,
    timeout=1800,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
    max_containers=4,
)
def run_ab_group(jobs: list[dict]) -> list[dict]:
    """Run one or more A/B variants sharing a loaded model on one GPU."""
    import librosa
    import numpy as np
    import soundfile as sf
    import torch
    from scipy.signal import resample_poly

    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    out_root = VOL_ROOT / "ab_prosody"
    out_root.mkdir(parents=True, exist_ok=True)
    anchor_wav_path = VOL_ROOT / "dataset" / "anchors" / "master_anchor.wav"
    anchor_text = (VOL_ROOT / "dataset" / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()

    loaded_path = None
    runtime = None
    master_cond_cache = {}
    results = []

    for job in jobs:
        t0 = time.time()
        mpath = job["model_path"]
        if mpath != loaded_path:
            runtime = DotsTtsRuntime.from_pretrained(
                mpath,
                precision="bfloat16",
                optimize=False,
                max_generate_length=720,
            )
            loaded_path = mpath
            master_cond_cache.clear()

        sp_scale = float(job.get("speaker_scale", 1.5))
        if sp_scale not in master_cond_cache:
            master_wav = runtime._load_prompt_audio(str(anchor_wav_path))
            with torch.inference_mode(), torch.autocast("cuda", dtype=torch.bfloat16):
                master_cond_cache[sp_scale] = runtime.model._prepare_prompt_conditioning(
                    master_wav, use_prompt_prefill=False, speaker_scale=sp_scale
                )
        master_cond = master_cond_cache[sp_scale]

        variant = job["variant"]
        passage_key = job["passage_key"]
        mode = job["mode"]
        cfg = float(job["guidance_scale"])
        chunks = job["chunks"]

        chunk_wavs = []
        raw_rms_list = []
        peak_db_list = []
        f0_p95_list = []
        prev_wav_path = out_root / f"_tmp_{variant}_{passage_key}.wav"
        prev_text = None

        for ci, txt in enumerate(chunks):
            if mode == "static" or ci == 0:
                seed_everything(42 + ci)
                res = runtime.generate(
                    text=txt,
                    prompt_audio_path=str(anchor_wav_path),
                    prompt_text=anchor_text,
                    num_steps=10,
                    guidance_scale=cfg,
                    speaker_scale=sp_scale,
                )
            elif mode == "hybrid_rolling":
                res = _generate_hybrid_chunk(
                    runtime,
                    text=txt,
                    master_cond=master_cond,
                    tail_audio_path=prev_wav_path,
                    tail_text=prev_text,
                    num_steps=10,
                    guidance_scale=cfg,
                    speaker_scale=sp_scale,
                    seed=42 + ci,
                )
            else:
                raise ValueError(f"Unknown mode: {mode}")

            wav_raw = res["audio"].detach().float().cpu().squeeze().numpy().astype(np.float32)
            sr = int(res["sample_rate"])
            rms_db = float(20.0 * np.log10(np.sqrt(np.mean(wav_raw**2) + 1e-12)))
            peak_db = float(20.0 * np.log10(np.max(np.abs(wav_raw)) + 1e-12))
            raw_rms_list.append(rms_db)
            peak_db_list.append(peak_db)

            # Frame-level F0 95th percentile (tracks shouting/pitch spikes!)
            w16 = resample_poly(wav_raw, 1, 3).astype(np.float32) if sr == 48000 else wav_raw
            f0 = librosa.yin(w16, fmin=65, fmax=420, sr=16000)
            voiced = f0[(f0 > 70) & (f0 < 400)]
            if len(voiced) >= 10:
                f0_p95_list.append(float(np.percentile(voiced, 95)))

            wav_norm = _normalize_lufs(wav_raw, sr=sr, target_lufs=-20.0)
            chunk_wavs.append(wav_norm)
            sf.write(str(prev_wav_path), wav_norm, sr, subtype="PCM_16")
            prev_text = txt

        try:
            prev_wav_path.unlink(missing_ok=True)
        except Exception:
            pass

        pause = np.zeros(int(0.32 * 48000), dtype=np.float32)
        stitched = np.concatenate([x for w in chunk_wavs for x in (w, pause)][:-1])
        out_wav = out_root / f"{passage_key}__{variant}.wav"
        sf.write(str(out_wav), stitched, 48000, subtype="PCM_16")

        # Frame-level RMS dynamics across the stitched clip (200ms windows on voiced audio)
        win = int(0.20 * 48000)
        n_w = len(stitched) // win
        wrms = np.sqrt(np.mean(stitched[: n_w * win].reshape(n_w, win) ** 2, axis=1) + 1e-12)
        wdb = 20.0 * np.log10(wrms)
        active = wdb[wdb > -45.0]
        dyn_p95_p50 = float(np.percentile(active, 95) - np.percentile(active, 50)) if len(active) > 5 else 0.0

        summary = {
            "passage_key": passage_key,
            "variant": variant,
            "mode": mode,
            "guidance_scale": cfg,
            "n_chunks": len(chunks),
            "audio_s": round(len(stitched) / 48000.0, 1),
            "elapsed_s": round(time.time() - t0, 1),
            "rms_jump_mean_db": round(
                float(np.mean([abs(raw_rms_list[i + 1] - raw_rms_list[i]) for i in range(len(raw_rms_list) - 1)]))
                if len(raw_rms_list) > 1
                else 0.0,
                2,
            ),
            "loudness_spike_p95_minus_p50_db": round(dyn_p95_p50, 2),
            "f0_p95_max_hz": round(max(f0_p95_list), 1) if f0_p95_list else 0.0,
            "f0_p95_mean_hz": round(float(np.mean(f0_p95_list)), 1) if f0_p95_list else 0.0,
            "vol_wav": str(out_wav),
        }
        print(f"  DONE {passage_key} | {variant} -> {summary}", flush=True)
        results.append(summary)

    vol.commit()
    return results


@app.local_entrypoint()
def main():
    chapters = json.loads((SCRIPT_DIR / "out" / "chapters_to_render_clean.json").read_text(encoding="utf-8"))
    by_key = {c["book_key"]: c["chunks"] for c in chapters}

    # Two rich passages (~80-95s each):
    # 1. IB Ch1 chunks 0..7: title + mundane rainforest description + Zi Di dialogue + webnovel narration '!' ("Faster, run faster! ... Run! Run! RUN!")
    # 2. RI Ch1 chunks 0..6: title + 4 dramatic '!' faction quotes (incl female vengeance line) + calm Fang Yuan narration ("forgone conclusion")
    passages_raw = {
        "ib_test": by_key["infinite_bloodcore_ch01"][:8],
        "ri_test": by_key["reverend_insanity_ch01"][:7],
    }
    passages_clean_short = {
        k: [calm_webnovel_punctuation(c) for c in v] for k, v in passages_raw.items()
    }
    passages_clean_long = {
        k: pack_chunks([calm_webnovel_punctuation(c) for c in v], target_chars=460, keep_first_separate=True)
        for k, v in passages_raw.items()
    }

    print("=== CLEANED LONG CHUNKS PREVIEW ===")
    for k, chs in passages_clean_long.items():
        print(f"  [{k}] {len(passages_raw[k])} raw -> {len(chs)} long chunks ({[len(x) for x in chs]} chars)")
        for idx, c in enumerate(chs):
            print(f"    #{idx}: {c[:140]}{'...' if len(c) > 140 else ''}")

    v2_1800 = "/vol/runs/tgr_soar_v2/checkpoint-00001800/model"
    v2_1350 = "/vol/runs/tgr_soar_v2/checkpoint-00001350/model"

    # 4 GPU groups (strictly <= 4 GPUs!), 5 variants x 2 passages = 10 clips total (~2 min wall-clock)
    gpu_groups = [
        # GPU 0: Control (current static cfg=1.2)
        [
            {"passage_key": pk, "variant": "A_current_cfg12", "model_path": v2_1800, "mode": "static", "guidance_scale": 1.2, "chunks": passages_raw[pk]}
            for pk in ("ib_test", "ri_test")
        ],
        # GPU 1: Faster & calmer (long ~520-char chunks + calm '!' + cfg=1.0)
        [
            {"passage_key": pk, "variant": "B_long_clean_cfg10", "model_path": v2_1800, "mode": "static", "guidance_scale": 1.0, "chunks": passages_clean_long[pk]}
            for pk in ("ib_test", "ri_test")
        ],
        # GPU 2: Balanced static (long ~520-char chunks + calm '!' + cfg=1.05) + earlier ckpt v2_1350 on ib_test & ri_test
        [
            {"passage_key": pk, "variant": "C_long_clean_cfg105", "model_path": v2_1800, "mode": "static", "guidance_scale": 1.05, "chunks": passages_clean_long[pk]}
            for pk in ("ib_test", "ri_test")
        ]
        + [
            {"passage_key": pk, "variant": "E_v2_1350_long_cfg105", "model_path": v2_1350, "mode": "static", "guidance_scale": 1.05, "chunks": passages_clean_long[pk]}
            for pk in ("ib_test", "ri_test")
        ],
        # GPU 3: Hybrid rolling (locked master g_cond + prev-chunk tail + calm '!' + cfg=1.05)
        [
            {"passage_key": pk, "variant": "D_rolling_clean_cfg105", "model_path": v2_1800, "mode": "hybrid_rolling", "guidance_scale": 1.05, "chunks": passages_clean_short[pk]}
            for pk in ("ib_test", "ri_test")
        ],
    ]

    all_res = []
    for grp_res in run_ab_group.map(gpu_groups):
        all_res.extend(grp_res)

    out_json = SCRIPT_DIR / "out" / "ab_prosody_summary.json"
    out_json.write_text(json.dumps(all_res, indent=2), encoding="utf-8")
    print("\n=== PROSODY A/B SUMMARY ===")
    for r in sorted(all_res, key=lambda x: (x["passage_key"], x["variant"])):
        print(
            f"  {r['passage_key']:8s} | {r['variant']:24s} | chunks={r['n_chunks']} | {r['audio_s']:5.1f}s "
            f"| rms_jump={r['rms_jump_mean_db']:.2f}dB | spike_p95-50={r['loudness_spike_p95_minus_p50_db']:.2f}dB "
            f"| f0_p95={r['f0_p95_mean_hz']:.1f}Hz (max {r['f0_p95_max_hz']:.1f}Hz)"
        )
