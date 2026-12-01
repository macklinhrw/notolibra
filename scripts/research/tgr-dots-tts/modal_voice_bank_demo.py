"""Audition tgr_soar_v2_1800 prompted with master_anchor + all 7 character anchors.

Generates (using winning settings: cfg=1.05, speaker_scale=1.5, num_steps=10, zero '!'):
  1. One shared test line per voice (master_anchor + voice_01..voice_07) for apples-to-apples comparison.
  2. One role-matched dialogue line per voice.
  3. One stitched multi-character mini-scene (narrator + female voice_05 + stoic voice_06 + rogue voice_04).
Also measures F0 median and CAM++ cosine similarity to each target anchor vs master_anchor.
"""

from __future__ import annotations

import json
import math
import time
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("tgr-dots-vbank")
vol = modal.Volume.from_name("tts-tgr", create_if_missing=True)
VOL_ROOT = Path("/vol")

# Identical cached base layers as modal_dots.py (0s image rebuild!)
vbank_image = (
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


@app.function(
    image=vbank_image,
    gpu=["H100", "H200", "B200", "A100-80GB", "L40S"],
    cpu=4,
    memory=32768,
    timeout=900,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
    max_containers=2,
)
def synth_voice_group(
    model_path: str,
    jobs: list[dict],
    guidance_scale: float = 1.05,
    speaker_scale: float = 1.5,
) -> list[dict]:
    import librosa
    import numpy as np
    import soundfile as sf
    import torch
    from scipy.signal import resample_poly

    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    runtime = DotsTtsRuntime.from_pretrained(
        model_path,
        precision="bfloat16",
        optimize=False,
        max_generate_length=420,
    )
    xvec = runtime.model.xvector_extractor

    def get_emb(wav_48k: np.ndarray) -> np.ndarray:
        with torch.inference_mode():
            e = (
                xvec(torch.from_numpy(wav_48k).unsqueeze(0).unsqueeze(0).to("cuda"))
                .detach()
                .cpu()
                .float()
                .numpy()
                .reshape(-1)
            )
        return e / (np.linalg.norm(e) + 1e-12)

    master_wav, _ = sf.read(str(VOL_ROOT / "dataset" / "anchors" / "master_anchor.wav"), dtype="float32")
    master_emb = get_emb(master_wav)

    out_dir = VOL_ROOT / "voice_bank_demo"
    out_dir.mkdir(parents=True, exist_ok=True)
    emb_cache: dict[str, np.ndarray] = {}
    results = []

    for job in jobs:
        t0 = time.time()
        anc_wav_path = job["anchor_wav"]
        if anc_wav_path not in emb_cache:
            aw, _ = sf.read(anc_wav_path, dtype="float32")
            emb_cache[anc_wav_path] = get_emb(aw)
        anc_emb = emb_cache[anc_wav_path]

        seed_everything(int(job.get("seed", 42)))
        res = runtime.generate(
            text=job["text"],
            prompt_audio_path=anc_wav_path,
            prompt_text=job["anchor_text"],
            num_steps=10,
            guidance_scale=guidance_scale,
            speaker_scale=speaker_scale,
        )
        wav = res["audio"].detach().float().cpu().squeeze().numpy().astype(np.float32)
        sr = int(res["sample_rate"])
        wav_norm = _normalize_lufs(wav, sr=sr, target_lufs=-20.0)
        out_path = out_dir / f"{job['id']}.wav"
        sf.write(str(out_path), wav_norm, sr, subtype="PCM_16")

        gen_emb = get_emb(wav_norm)
        w16 = resample_poly(wav_norm, 1, 3).astype(np.float32) if sr == 48000 else wav_norm
        f0 = librosa.yin(w16, fmin=65, fmax=400, sr=16000)
        voiced = f0[(f0 > 70) & (f0 < 380)]
        f0_med = float(np.median(voiced)) if len(voiced) >= 10 else 0.0

        item = {
            "id": job["id"],
            "voice_id": job["voice_id"],
            "role": job["role"],
            "kind": job["kind"],
            "duration_s": round(len(wav_norm) / float(sr), 2),
            "f0_med_hz": round(f0_med, 1),
            "sim_to_target_anchor": round(float(np.dot(gen_emb, anc_emb)), 4),
            "sim_to_master_narrator": round(float(np.dot(gen_emb, master_emb)), 4),
            "elapsed_s": round(time.time() - t0, 1),
            "vol_wav": str(out_path),
        }
        print(f"  DONE {item['id']:28s} | f0={item['f0_med_hz']:5.1f}Hz | target_sim={item['sim_to_target_anchor']:.4f} | narr_sim={item['sim_to_master_narrator']:.4f}", flush=True)
        results.append(item)

    vol.commit()
    return results


@app.local_entrypoint()
def main():
    clusters = json.loads((SCRIPT_DIR / "out" / "characters" / "clusters.json").read_text(encoding="utf-8"))
    by_id = {c["cluster_id"]: c for c in clusters["clusters"]}

    master_txt = (
        "But around the side, a short set of stairs led to a nondescript door. "
        "Unlike the casino, the stage was unguarded, and Hadrian ducked under the low lintel and walked through."
    )
    voices = [
        ("master_narrator", "Default narrator (133 Hz)", "/vol/dataset/anchors/master_anchor.wav", master_txt),
        ("voice_01", "Arcadius / narrator-tone dialogue (136 Hz)", "/vol/characters/samples/voice_01/voice_01_anchor.wav", by_id["voice_01"]["samples"][0]["text"]),
        ("voice_02", "Hadrian / lively elevated male (160 Hz)", "/vol/characters/samples/voice_02/voice_02_anchor.wav", by_id["voice_02"]["samples"][0]["text"]),
        ("voice_03", "Devedas / warm mid-baritone (143 Hz)", "/vol/characters/samples/voice_03/voice_03_anchor.wav", by_id["voice_03"]["samples"][0]["text"]),
        ("voice_04", "Royce / dry sharp baritone (148 Hz)", "/vol/characters/samples/voice_04/voice_04_anchor.wav", by_id["voice_04"]["samples"][0]["text"]),
        ("voice_05", "Gwen / female register (155 Hz)", "/vol/characters/samples/voice_05/voice_05_anchor.wav", by_id["voice_05"]["samples"][0]["text"]),
        ("voice_06", "Ashok / deep stoic baritone (129 Hz)", "/vol/characters/samples/voice_06/voice_06_anchor.wav", by_id["voice_06"]["samples"][0]["text"]),
        ("voice_07", "Guru Dondrub / older measured mentor (135 Hz)", "/vol/characters/samples/voice_07/voice_07_anchor.wav", by_id["voice_07"]["samples"][0]["text"]),
    ]

    # Same shared line across all 8 voices + role-matched line per voice (all zero '!')
    role_lines = {
        "master_narrator": (
            "The spring rain tapped lightly against the dark tiles of the courtyard. "
            "Nobody inside the pavilion spoke, though every hand rested close to a hilt."
        ),
        "voice_01": (
            "\"If the records are right, this seal hasn't been broken in three hundred years. "
            "We should study the inscriptions before anyone touches the latch.\""
        ),
        "voice_02": (
            "\"Come on, you're worrying too much. We've talked our way out of worse corners than this, "
            "and at least the guards here don't know our faces yet.\""
        ),
        "voice_03": (
            "\"I gave my word to bring these people across the pass safely. "
            "If the clan elders want to blame someone for the delay, let them come speak to me.\""
        ),
        "voice_04": (
            "\"Leave the lantern off. Three men are watching the alley from the roof across the street, "
            "and none of them are carrying city watch blades.\""
        ),
        "voice_05": (
            "\"Hurry, please, I'm begging you to stay awake. We made it across the river, "
            "and I am not going to leave you behind in this jungle after everything we survived.\""
        ),
        "voice_06": (
            "\"Step aside. I have no quarrel with the watchmen at this gate, "
            "but I will not lay down my sword for a council that sells its own people.\""
        ),
        "voice_07": (
            "\"Patience, young one. Strength borrowed in haste always demands its price later. "
            "Watch the water carefully, and you will see where the current turns.\""
        ),
    }

    shared_line = (
        "\"Do you truly believe the mountain will spare us when the rain stops? "
        "If we stay hidden in these ruins until dawn, we'll be no better than the ghosts outside the gate.\""
    )

    # Also a 5-turn stitched multi-voice mini-scene!
    scene_turns = [
        ("scene_00", "master_narrator", "The torchlight flickered across the wet stone as four figures paused before the sealed archway."),
        ("scene_01", "voice_05", "\"We don't have time to argue about the map. Whatever followed us through the valley is already on the ridge.\""),
        ("scene_02", "voice_04", "\"She's right. Two torches just crossed the bridge behind us, moving fast.\""),
        ("scene_03", "voice_06", "\"Then stand behind me. If they want the passage, they can try to take it by force.\""),
        ("scene_04", "voice_07", "\"Lower your blade, both of you. Look at the markings beside the door — this gate opens from our side.\""),
    ]

    vmap = {v[0]: v for v in voices}
    all_jobs = []
    # For each voice, generate ONE combined clip (role line + shared line) OR separate?
    # Separate role clip per voice (8 clips) + 5 scene turns = 13 short clips (~6-9s each) -> finishes in ~35s on 2 GPUs!
    for vid, role, awav, atxt in voices:
        all_jobs.append({
            "id": f"role__{vid}",
            "voice_id": vid,
            "role": role,
            "kind": "role_dialogue",
            "anchor_wav": awav,
            "anchor_text": atxt,
            "text": role_lines[vid],
            "seed": 42,
        })
    for vid, role, awav, atxt in voices:
        all_jobs.append({
            "id": f"shared__{vid}",
            "voice_id": vid,
            "role": role,
            "kind": "shared_line",
            "anchor_wav": awav,
            "anchor_text": atxt,
            "text": shared_line,
            "seed": 42,
        })
    for sid, vid, text in scene_turns:
        _, role, awav, atxt = vmap[vid]
        all_jobs.append({
            "id": sid,
            "voice_id": vid,
            "role": role,
            "kind": "scene",
            "anchor_wav": awav,
            "anchor_text": atxt,
            "text": text,
            "seed": 42,
        })

    mid = len(all_jobs) // 2
    model_path = "/vol/runs/tgr_soar_v2/checkpoint-00001800/model"
    shards = [
        (model_path, all_jobs[:mid], 1.05, 1.5),
        (model_path, all_jobs[mid:], 1.05, 1.5),
    ]
    print(f"Dispatching {len(all_jobs)} voice-bank audition clips across 2 GPUs ...", flush=True)
    res_all = []
    for grp in synth_voice_group.starmap(shards):
        res_all.extend(grp)

    out_json = SCRIPT_DIR / "out" / "voice_bank_demo_summary.json"
    out_json.write_text(json.dumps(res_all, indent=2), encoding="utf-8")
    print("\n=== VOICE BANK AUDITION SUMMARY ===")
    for r in res_all:
        print(
            f"  {r['id']:26s} | f0={r['f0_med_hz']:5.1f}Hz | target_sim={r['sim_to_target_anchor']:.4f} "
            f"| narr_sim={r['sim_to_master_narrator']:.4f} | {r['duration_s']:4.1f}s"
        )
