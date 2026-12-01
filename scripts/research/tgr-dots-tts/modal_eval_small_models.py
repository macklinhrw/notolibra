"""Zero-shot apples-to-apples audition of smaller continuous AR+FM TTS models on TGR anchors:

  - voxcpm15 : openbmb/VoxCPM1.5 (~0.8B, 44.1 kHz, continuous AR LLM + Flow-Matching DiT)
  - pocket   : kyutai/pocket-tts (100M `english`, 18.2M `english_18m_refl_2026-10`, 6.9M `english_7m_refl_2026-10`, 24 kHz)

Synthesizes the exact same zero-'!' IB Ch1 + RI Ch1 opening passages (master_anchor) and female voice_05
dialogue line so they can be compared directly against tgr_soar_v2_1800 (`F`).
"""

from __future__ import annotations

import json
import math
import os
import time
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("tgr-dots-small-eval")
vol = modal.Volume.from_name("tts-tgr", create_if_missing=True)
VOL_ROOT = Path("/vol")

voxcpm_image = (
    modal.Image.debian_slim(python_version="3.12")
    .apt_install("ffmpeg", "git", "libsndfile1")
    .pip_install(
        "torch==2.8.0",
        "torchaudio==2.8.0",
        "voxcpm",
        "soundfile",
        "numpy",
        "scipy",
        "pyloudnorm",
        "huggingface-hub",
    )
)

pocket_image = (
    modal.Image.debian_slim(python_version="3.12")
    .apt_install("ffmpeg", "git", "libsndfile1")
    .pip_install(
        "torch==2.8.0",
        "torchaudio==2.8.0",
        "pocket-tts",
        "soundfile",
        "numpy",
        "scipy",
        "pyloudnorm",
        "huggingface-hub",
    )
)


def _normalize_lufs(wav, sr: int, target_lufs: float = -20.0, peak_limit_db: float = -1.5):
    import numpy as np
    import pyloudnorm as pyln

    wav = np.asarray(wav, dtype=np.float32).reshape(-1)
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


def _test_specs() -> dict:
    return {
        "ri_opening": {
            "anchor_wav": "/vol/dataset/anchors/master_anchor.wav",
            "anchor_txt": (
                "But around the side, a short set of stairs led to a nondescript door. "
                "Unlike the casino, the stage was unguarded, and Hadrian ducked under the low lintel and walked through."
            ),
            "chunks": [
                "Chapter one: The heart of a demon never has regret even in death.",
                "\"Fang Yuan, quietly hand over the Spring Autumn Cicada and I'll give you a quick death.\" \"Old bastard Fang, stop attempting to resist anymore, today all of the major factions of justice have combined together just to destroy your devil lair. This place is already covered in inescapable nets, this time you will definitely be decapitated.\" \"Fang Yuan you damn demon, just because you wanted to cultivate the Spring Autumn Cicada, you've gone and killed thousands of people. You've committed too many unforgivable, heinous sins.\"",
                "\"Demon, three hundred years ago you insulted me, took away my body's purity, killed my entire family and executed my nine generations. From that moment onwards, I hated you with a burning passion. Today, I want you to die.\" Fang Yuan was in deep green robes that had been torn to shreds. His hair was disheveled and his entire body was covered in blood. He looked around. The bloody robes waved lightly in the mountain breeze like a war flag.",
                "Fresh blood flowed from the numerous wounds on the body. Just by standing there for a short while, Fang Yuan had already accumulated a large pool of blood beneath his feet. Enemies surrounded him all around; there was already no way out. It was a forgone conclusion that he would die here. Fang Yuan understood his situation clearly, but even in the face of death his expression did not change, it was calm. His gaze was quiet, his eyes like deep pools of water in a well, so deep that there seemed to be no end.",
            ],
        },
        "ib_opening": {
            "anchor_wav": "/vol/dataset/anchors/master_anchor.wav",
            "anchor_txt": (
                "But around the side, a short set of stairs led to a nondescript door. "
                "Unlike the casino, the stage was unguarded, and Hadrian ducked under the low lintel and walked through."
            ),
            "chunks": [
                "Chapter one: When I Awoke.",
                "Book One: The Beast Knight. A lush rainforest. The scorching sunlight pierced through the small interstices in the leaf layers of the canopy, illuminating the ground below. The air was sultry, and because of abundant rainfall, the vegetation here was exceedingly verdant. Vines tangled and roots twisted, forming arduous hindrances. Zi Di was rushing through this rainforest with all of her might. She had curly black hair and wheat-colored skin.",
                "Her exquisite facial features delineated her extraordinarily beautiful visage, and her most attractive feature was her large purple eyes that were as translucent and resplendent as amethysts. But at this moment, those eyes were filled with fear and panic. \"Huff. Huff.\" Her mouth was wide open, gasping heavily for breath, and her chest already faintly aching. She was drenched in sweat and had many bandaged wounds over her body, because of her strenuous sprinting, scarlet blood stained the white bandages.",
                "Faster, run faster. I must get far away from this place with haste. Zi Di encouraged herself, however, she could not run any faster because there was a thick hemp rope around her shoulders that dragged something heavy. This greatly encumbered her speed. \"Aah.\" Suddenly, a loud, wretched scream resounded from afar. Soon after, the sound of a wolf howling followed. The girl's body trembled as if she was agonized by electrocution. Then, like a monster's claws, a feeling of crisis and urgency ferociously grasped her heart.",
            ],
        },
        "female_voice05": {
            "anchor_wav": "/vol/characters/samples/voice_05/voice_05_anchor.wav",
            "anchor_txt": "So, what are you going to do? The Hansons won't be back in time, and there aren't any more horses for sale.",
            "chunks": [
                "\"Hurry, please, I'm begging you to stay awake. We made it across the river, and I am not going to leave you behind in this jungle after everything we survived.\""
            ],
        },
    }


@app.function(
    image=voxcpm_image,
    gpu=["H100", "L40S", "A100-80GB", "H200", "B200"],
    cpu=4,
    memory=24576,
    timeout=1200,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def run_voxcpm15() -> dict:
    import numpy as np
    import soundfile as sf
    import torch
    from voxcpm import VoxCPM

    t0 = time.time()
    gpu_name = torch.cuda.get_device_name(0)
    print(f"Loading openbmb/VoxCPM1.5 on {gpu_name} ...", flush=True)
    model = VoxCPM.from_pretrained("openbmb/VoxCPM1.5", load_denoiser=False)
    sr = int(model.tts_model.sample_rate)
    print(f"Loaded VoxCPM1.5 (sr={sr}) in {time.time() - t0:.1f}s", flush=True)

    out_dir = VOL_ROOT / "small_models_eval" / "voxcpm15"
    out_dir.mkdir(parents=True, exist_ok=True)
    specs = _test_specs()
    results = []

    for name, spec in specs.items():
        gt0 = time.time()
        wavs = []
        for ci, txt in enumerate(spec["chunks"]):
            w = model.generate(
                text=txt,
                prompt_wav_path=spec["anchor_wav"],
                prompt_text=spec["anchor_txt"],
                cfg_value=2.0,
                inference_timesteps=10,
                normalize=False,
                denoise=False,
            )
            wavs.append(_normalize_lufs(w, sr=sr))
        pause = np.zeros(int(0.32 * sr), dtype=np.float32)
        stitched = np.concatenate([x for w in wavs for x in (w, pause)][:-1]) if len(wavs) > 1 else wavs[0]
        out_p = out_dir / f"voxcpm15__{name}.wav"
        sf.write(str(out_p), stitched, sr, subtype="PCM_16")
        gen_s = time.time() - gt0
        aud_s = len(stitched) / float(sr)
        info = {
            "model": "voxcpm15",
            "gpu": gpu_name,
            "sample_rate": sr,
            "passage": name,
            "audio_s": round(aud_s, 1),
            "gen_s": round(gen_s, 1),
            "rt_speed": round(aud_s / max(0.01, gen_s), 2),
            "vol_wav": str(out_p),
        }
        print(f"  DONE {info}", flush=True)
        results.append(info)

    vol.commit()
    return {"model": "voxcpm15", "results": results, "elapsed_s": round(time.time() - t0, 1)}


@app.function(
    image=pocket_image,
    cpu=4,
    memory=16384,
    timeout=1200,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def run_pocket_tts(variants: list[str] | None = None) -> dict:
    import numpy as np
    import soundfile as sf
    from pocket_tts import TTSModel

    if variants is None:
        variants = ["english", "english_18m_refl_2026-10", "english_7m_refl_2026-10"]

    t0 = time.time()
    out_dir = VOL_ROOT / "small_models_eval" / "pocket"
    out_dir.mkdir(parents=True, exist_ok=True)
    specs = _test_specs()
    results = []

    for var in variants:
        vt0 = time.time()
        print(f"Loading Kyutai Pocket TTS variant={var} on CPU (4 vCPUs) ...", flush=True)
        tts = TTSModel.load_model(language=var)
        sr = int(tts.sample_rate)
        state_cache = {}
        print(f"Loaded {var} (sr={sr}) in {time.time() - vt0:.1f}s", flush=True)

        for name, spec in specs.items():
            aw = spec["anchor_wav"]
            if aw not in state_cache:
                state_cache[aw] = tts.get_state_for_audio_prompt(aw)
            vstate = state_cache[aw]

            gt0 = time.time()
            wavs = []
            for txt in spec["chunks"]:
                a = tts.generate_audio(vstate, txt)
                wavs.append(_normalize_lufs(a.detach().cpu().numpy(), sr=sr))
            pause = np.zeros(int(0.32 * sr), dtype=np.float32)
            stitched = np.concatenate([x for w in wavs for x in (w, pause)][:-1]) if len(wavs) > 1 else wavs[0]
            safe_var = var.replace("-", "_")
            out_p = out_dir / f"pocket_{safe_var}__{name}.wav"
            sf.write(str(out_p), stitched, sr, subtype="PCM_16")
            gen_s = time.time() - gt0
            aud_s = len(stitched) / float(sr)
            info = {
                "model": f"pocket_{var}",
                "device": "CPU (4 vCPUs)",
                "sample_rate": sr,
                "passage": name,
                "audio_s": round(aud_s, 1),
                "gen_s": round(gen_s, 1),
                "rt_speed": round(aud_s / max(0.01, gen_s), 2),
                "vol_wav": str(out_p),
            }
            print(f"  DONE {info}", flush=True)
            results.append(info)

    vol.commit()
    return {"model": "pocket_tts", "results": results, "elapsed_s": round(time.time() - t0, 1)}


@app.local_entrypoint()
def main(model: str = "voxcpm15"):
    out_dir = SCRIPT_DIR / "out"
    out_dir.mkdir(parents=True, exist_ok=True)
    if model == "voxcpm15":
        res = run_voxcpm15.remote()
        (out_dir / "small_eval_voxcpm15.json").write_text(json.dumps(res, indent=2), encoding="utf-8")
        print(json.dumps(res, indent=2))
    elif model == "pocket":
        res = run_pocket_tts.remote()
        (out_dir / "small_eval_pocket.json").write_text(json.dumps(res, indent=2), encoding="utf-8")
        print(json.dumps(res, indent=2))
    else:
        raise ValueError(f"Unknown model={model}")
