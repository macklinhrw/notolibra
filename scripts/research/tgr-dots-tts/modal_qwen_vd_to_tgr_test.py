"""Ultra-cheap (<$0.15 on 1x L4) test of:
  Qwen3-TTS-12Hz-1.7B-VoiceDesign -> Pure-g_cond 48 kHz Re-Bake -> tgr_soar_v2

Tests 3 contrasting Beyond the Timescape characters (Xu Qing, Sergeant Thunder, Middle-Aged Woman):
  1. Generate 10-12s neutral prose reference WAVs from text descriptions via Qwen3-TTS-1.7B-VoiceDesign (1x L4).
  2. Re-bake each into a native 48 kHz anchor on tgr_soar_v2 using pure g_cond (prompt_text=None, zero 24 kHz AudioVAE prefill).
  3. Synthesize real BTT character lines with tgr_soar_v2 prompted by the re-baked 48 kHz anchor
     (+ 1 direct raw-Qwen-prompt control on Xu Qing for before/after comparison).
  4. Measure CAM++ similarity (to Qwen raw, to re-baked anchor, to TGR master_narrator) and median F0.
"""

from __future__ import annotations

import json
import math
import time
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("qwen-vd-to-tgr-test")
vol = modal.Volume.from_name("tts-tgr", create_if_missing=True)
VOL_ROOT = Path("/vol")

BAKE_TEXT = (
    "When the fog lifted over the harbor, only three trading ships remained tied along the stone pier. "
    "The dockmaster checked his ledger twice, nodded once to the watchman, and walked back inside."
)

CHARACTERS = [
    {
        "id": "xu_qing",
        "name": "Xu Qing (14yo guarded stoic boy)",
        "instruct": (
            "A quiet, guarded 14-year-old boy with a clear, calm, slightly low teenage male voice, "
            "flat unemotional delivery, neutral American accent, speaking softly and deliberately."
        ),
        "test_line": (
            '"Excuse me... what are living treasures?" '
            "Nonhumans do have a lot of life essence innate abilities... this villain's external shell is really tough."
        ),
    },
    {
        "id": "sergeant_thunder",
        "name": "Sergeant Thunder (50yo gruff veteran)",
        "instruct": (
            "A weathered, gruff 50-year-old veteran mercenary with a deep, rough gravelly baritone voice, "
            "steady matter-of-fact cadence, calm world-weary delivery, neutral accent."
        ),
        "test_line": (
            '"White boluses are one of the most common pills cultivators use to purge themselves of mutagen. '
            "However, being not fond of dying, they usually pay good spirit coin to hire scavengers to do it for them.\""
        ),
    },
    {
        "id": "middle_aged_woman",
        "name": "Middle-Aged Woman (40s sharp haughty cultivator)",
        "instruct": (
            "A sharp, haughty middle-aged woman in her forties with a clear, crisp, commanding female voice, "
            "confident and slightly mocking delivery, neutral accent."
        ),
        "test_line": (
            '"Who cares about some puny jailer? He might have some skill, but he can\'t stand up to all of us. '
            "Everyone join forces to kill this guy.\""
        ),
    },
]

# Step 1 image: lightweight qwen-tts with SDPA (no flash-attn compile!)
qwen_vd_image = (
    modal.Image.debian_slim(python_version="3.12")
    .apt_install("ffmpeg", "libsndfile1", "sox")
    .pip_install(
        "qwen-tts",
        "soundfile",
        "pyloudnorm",
        "scipy",
        "numpy",
    )
    .env({"HF_HOME": "/vol/hf_cache"})
)

# Step 2 image: IDENTICAL cached base layers to modal_dots.py / modal_voice_bank_demo.py (0s rebuild!)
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


def _normalize_lufs(wav, sr: int, target_lufs: float = -20.0, peak_limit_db: float = -1.5):
    import numpy as np
    import pyloudnorm as pyln

    wav = np.asarray(wav, dtype=np.float32).reshape(-1)
    if len(wav) > int(0.45 * sr):
        loudness = pyln.Meter(sr).integrated_loudness(wav.astype(np.float64))
        if math.isfinite(loudness) and loudness > -60.0:
            gain_db = max(-12.0, min(12.0, target_lufs - loudness))
            out = wav * (10.0 ** (gain_db / 20.0))
        else:
            out = wav.copy()
    else:
        out = wav.copy()
    peak_lin = 10.0 ** (peak_limit_db / 20.0)
    mx = float(np.max(np.abs(out)))
    if mx > peak_lin:
        out = out * (peak_lin / mx)
    return out.astype(np.float32)


@app.function(
    image=qwen_vd_image,
    gpu="L4",
    cpu=4,
    memory=16384,
    timeout=600,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def design_voices_qwen3(tag: str = "vd_tgr_test") -> list[dict]:
    import soundfile as sf
    import torch
    from qwen_tts import Qwen3TTSModel

    vol.reload()
    t0 = time.time()
    out_dir = VOL_ROOT / "qwen_vd_test" / tag
    out_dir.mkdir(parents=True, exist_ok=True)

    print("Loading Qwen/Qwen3-TTS-12Hz-1.7B-VoiceDesign on L4 (SDPA)...", flush=True)
    model = Qwen3TTSModel.from_pretrained(
        "Qwen/Qwen3-TTS-12Hz-1.7B-VoiceDesign",
        device_map="cuda:0",
        dtype=torch.bfloat16,
        attn_implementation="sdpa",
    )
    print(f"Loaded VoiceDesign in {time.time() - t0:.1f}s", flush=True)

    torch.manual_seed(42)
    texts = [BAKE_TEXT] * len(CHARACTERS)
    langs = ["English"] * len(CHARACTERS)
    instructs = [c["instruct"] for c in CHARACTERS]
    wavs, sr = model.generate_voice_design(text=texts, language=langs, instruct=instructs)

    results = []
    for c, w in zip(CHARACTERS, wavs):
        w_norm = _normalize_lufs(w, sr=int(sr), target_lufs=-20.0)
        p = out_dir / f"{c['id']}__01_qwen_vd_raw.wav"
        sf.write(str(p), w_norm, int(sr), subtype="PCM_16")
        dur = round(len(w_norm) / float(sr), 2)
        print(f"  Designed {c['id']}: {dur}s @ {sr} Hz -> {p}", flush=True)
        results.append({**c, "qwen_sr": int(sr), "qwen_dur_s": dur, "qwen_vol_wav": str(p)})

    vol.commit()
    print(f"Step 1 (Qwen3-VoiceDesign) complete in {time.time() - t0:.1f}s", flush=True)
    return results


@app.function(
    image=dots_image,
    gpu="L4",
    cpu=4,
    memory=24576,
    timeout=900,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def rebake_and_test_tgr_soar(
    designed: list[dict],
    model_path: str = "/vol/runs/tgr_soar_v2/checkpoint-00001800/model",
    tag: str = "vd_tgr_test",
) -> dict:
    import librosa
    import numpy as np
    import soundfile as sf
    import torch
    from scipy.signal import resample_poly

    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    vol.reload()
    t0 = time.time()
    out_dir = VOL_ROOT / "qwen_vd_test" / tag
    out_dir.mkdir(parents=True, exist_ok=True)

    print(f"Loading tgr_soar_v2 ({model_path}) on L4...", flush=True)
    runtime = DotsTtsRuntime.from_pretrained(
        model_path,
        precision="bfloat16",
        optimize=False,
        max_generate_length=480,
    )
    xvec = runtime.model.xvector_extractor

    def get_unit_emb(wav: np.ndarray, sr: int) -> np.ndarray:
        w = np.asarray(wav, dtype=np.float32).reshape(-1)
        if sr != 48000:
            w = resample_poly(w, 48000, sr).astype(np.float32)
        with torch.inference_mode():
            e = xvec(torch.from_numpy(w).unsqueeze(0).unsqueeze(0).to("cuda")).detach().cpu().float().numpy().reshape(-1)
        return e / (np.linalg.norm(e) + 1e-12)

    def meas_f0(wav: np.ndarray, sr: int) -> float:
        w = np.asarray(wav, dtype=np.float32).reshape(-1)
        w16 = resample_poly(w, 16000, sr).astype(np.float32) if sr != 16000 else w
        f0 = librosa.yin(w16, fmin=65, fmax=420, sr=16000)
        voiced = f0[(f0 > 70) & (f0 < 380)]
        return round(float(np.median(voiced)), 1) if len(voiced) > 5 else 0.0

    master_wav, master_sr = sf.read(str(VOL_ROOT / "dataset" / "anchors" / "master_anchor.wav"), dtype="float32")
    master_emb = get_unit_emb(master_wav, master_sr)

    def clear_caches():
        for attr in dir(runtime.model):
            if "cache" in attr.lower():
                obj = getattr(runtime.model, attr, None)
                if isinstance(obj, dict):
                    obj.clear()

    rows = []
    for item in designed:
        cid = item["id"]
        q_wav, q_sr = sf.read(item["qwen_vol_wav"], dtype="float32")
        q_emb = get_unit_emb(q_wav, q_sr)
        q_f0 = meas_f0(q_wav, q_sr)

        # A. Pure-g_cond 48 kHz Re-Bake on tgr_soar_v2 (prompt_text=None -> skips 24kHz AudioVAE prefill!)
        clear_caches()
        seed_everything(42)
        res_bake = runtime.generate(
            text=BAKE_TEXT,
            prompt_audio_path=item["qwen_vol_wav"],
            prompt_text=None,
            num_steps=10,
            guidance_scale=1.05,
            speaker_scale=1.5,
        )
        sr_out = int(res_bake["sample_rate"])
        rebaked = _normalize_lufs(res_bake["audio"].detach().float().cpu().squeeze().numpy(), sr=sr_out)
        rebaked_p = out_dir / f"{cid}__02_tgr_rebaked_48k.wav"
        sf.write(str(rebaked_p), rebaked, sr_out, subtype="PCM_16")
        rebaked_emb = get_unit_emb(rebaked, sr_out)
        rebaked_f0 = meas_f0(rebaked, sr_out)

        # B. Final tgr_soar_v2 synthesis prompted by the re-baked native 48 kHz anchor!
        clear_caches()
        seed_everything(100)
        res_final = runtime.generate(
            text=item["test_line"],
            prompt_audio_path=str(rebaked_p),
            prompt_text=BAKE_TEXT,
            num_steps=10,
            guidance_scale=1.05,
            speaker_scale=1.5,
        )
        final_wav = _normalize_lufs(res_final["audio"].detach().float().cpu().squeeze().numpy(), sr=sr_out)
        final_p = out_dir / f"{cid}__03_tgr_final_from_rebaked.wav"
        sf.write(str(final_p), final_wav, sr_out, subtype="PCM_16")
        final_emb = get_unit_emb(final_wav, sr_out)
        final_f0 = meas_f0(final_wav, sr_out)

        # C. Direct control on Xu Qing only: raw 24 kHz Qwen WAV + prompt_text straight into tgr_soar_v2
        raw_ctrl_p = None
        raw_ctrl_sim_qwen = None
        if cid == "xu_qing":
            clear_caches()
            seed_everything(100)
            res_ctrl = runtime.generate(
                text=item["test_line"],
                prompt_audio_path=item["qwen_vol_wav"],
                prompt_text=BAKE_TEXT,
                num_steps=10,
                guidance_scale=1.05,
                speaker_scale=1.5,
            )
            ctrl_wav = _normalize_lufs(res_ctrl["audio"].detach().float().cpu().squeeze().numpy(), sr=sr_out)
            raw_ctrl_p = out_dir / f"{cid}__04_tgr_raw_qwen_control.wav"
            sf.write(str(raw_ctrl_p), ctrl_wav, sr_out, subtype="PCM_16")
            raw_ctrl_sim_qwen = round(float(np.dot(get_unit_emb(ctrl_wav, sr_out), q_emb)), 4)

        row = {
            "id": cid,
            "name": item["name"],
            "qwen_f0_hz": q_f0,
            "rebaked_f0_hz": rebaked_f0,
            "final_f0_hz": final_f0,
            "sim_qwen_to_master": round(float(np.dot(q_emb, master_emb)), 4),
            "sim_rebaked_to_qwen": round(float(np.dot(rebaked_emb, q_emb)), 4),
            "sim_rebaked_to_master": round(float(np.dot(rebaked_emb, master_emb)), 4),
            "sim_final_to_qwen": round(float(np.dot(final_emb, q_emb)), 4),
            "sim_final_to_rebaked": round(float(np.dot(final_emb, rebaked_emb)), 4),
            "sim_final_to_master": round(float(np.dot(final_emb, master_emb)), 4),
            "raw_ctrl_sim_to_qwen": raw_ctrl_sim_qwen,
            "qwen_vol_wav": item["qwen_vol_wav"],
            "rebaked_vol_wav": str(rebaked_p),
            "final_vol_wav": str(final_p),
            "raw_ctrl_vol_wav": str(raw_ctrl_p) if raw_ctrl_p else None,
        }
        print(f"  DONE {cid}: {json.dumps(row)}", flush=True)
        rows.append(row)

    vol.commit()
    return {
        "tag": tag,
        "elapsed_s": round(time.time() - t0, 1),
        "results": rows,
    }


@app.local_entrypoint()
def main(tag: str = "vd_tgr_test"):
    out_dir = SCRIPT_DIR / "out"
    out_dir.mkdir(parents=True, exist_ok=True)
    designed = design_voices_qwen3.remote(tag=tag)
    summary = rebake_and_test_tgr_soar.remote(designed, tag=tag)
    (out_dir / f"qwen_vd_tgr_{tag}.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print(json.dumps(summary, indent=2))
