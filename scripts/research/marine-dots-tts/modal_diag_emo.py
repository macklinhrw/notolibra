"""Fast 45-second diagnostic on marine_soar_emo_v1_600: test 3 ways to pass [emotion] tags."""

from __future__ import annotations

import io
import json
import time
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
OUT_DIR = SCRIPT_DIR / "out" / "diag_emo"

app = modal.App("marine-dots-diag-emo")
vol = modal.Volume.from_name("tts-marine", create_if_missing=False)
VOL_ROOT = Path("/vol")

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

LINE = "ちょっと待って、本当にそんなこと言ったの？もう、信じられないんだけど。"
EMOS = ("calm", "happy", "excited", "laughing", "playful", "angry", "sad", "surprised")


def _f0_stats(wav_48k_t):
    import torch

    x = wav_48k_t[::3]
    if x.numel() < 1024:
        return 0.0, 0.0
    frames = x.unfold(0, 1024, 512)
    rms = torch.sqrt((frames * frames).mean(dim=1) + 1e-12)
    spec = torch.fft.rfft(frames, n=2048, dim=1)
    acf = torch.fft.irfft(spec.real * spec.real + spec.imag * spec.imag, n=2048, dim=1)
    lo, hi = int(16000 / 450), int(16000 / 80)
    ac = acf[:, lo:hi] / (acf[:, :1] + 1e-12)
    pv, pi = ac.max(dim=1)
    f0 = 16000.0 / (pi.float() + lo)
    m = (rms > torch.quantile(rms, 0.35)) & (pv > 0.35) & (f0 > 90.0) & (f0 < 430.0)
    v = f0[m]
    if v.numel() < 8:
        return 0.0, 0.0
    q = torch.quantile(v, torch.tensor([0.25, 0.5, 0.75], device=v.device))
    return float(q[1].item()), float((q[2] - q[0]).item())


@app.function(
    image=dots_image,
    gpu=["H100", "L40S", "A100-80GB"],
    cpu=4,
    memory=32768,
    timeout=900,
    volumes={str(VOL_ROOT): vol},
)
def run_diag(ckpt_path: str = "/vol/runs/marine_soar_emo_v1/checkpoint-00000600/model") -> dict:
    import numpy as np
    import soundfile as sf
    import torch

    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    vol.reload()
    t0 = time.time()
    anc_wav = VOL_ROOT / "dataset" / "anchors" / "master_anchor.wav"
    anc_txt = (VOL_ROOT / "dataset" / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()

    rt = DotsTtsRuntime.from_pretrained(ckpt_path, precision="bfloat16", optimize=False, max_generate_length=500)
    xvec = rt.model.xvector_extractor
    a_np, _ = sf.read(str(anc_wav), dtype="float32")
    with torch.inference_mode():
        a_emb = xvec(torch.from_numpy(a_np).unsqueeze(0).unsqueeze(0).to("cuda")).detach().cpu().float().numpy().reshape(-1)
        a_emb /= np.linalg.norm(a_emb) + 1e-12

    results = {"modeA_no_prompt": [], "modeB_tag_before_prompt": [], "modeC_xvec_only_prompt_tag": []}
    wavs_out: dict[str, bytes] = {}

    def _run_one(mode_key: str, emo: str, **gen_kwargs):
        seed_everything(42)
        res = rt.generate(language="JA", normalize_text=False, num_steps=10, guidance_scale=1.10, speaker_scale=1.5, **gen_kwargs)
        wav = res["audio"].detach().float().cpu().squeeze().numpy().astype(np.float32)
        sr = int(res["sample_rate"])
        dur = len(wav) / sr
        with torch.inference_mode():
            wt = torch.from_numpy(wav).to("cuda")
            f0, iqr = _f0_stats(wt)
            e = xvec(wt.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
            e /= np.linalg.norm(e) + 1e-12
        sim = float(np.dot(e, a_emb))
        rec = {"emotion": emo, "dur_s": round(dur, 2), "campp_sim": round(sim, 4), "f0_hz": round(f0, 1), "iqr_hz": round(iqr, 1)}
        results[mode_key].append(rec)
        print(f"  [{mode_key} | {emo:9s}] dur={dur:5.2f}s | sim={sim:.3f} | F0={f0:5.1f} Hz (IQR {iqr:5.1f})", flush=True)
        buf = io.BytesIO()
        sf.write(buf, wav, sr, format="WAV", subtype="PCM_16")
        wavs_out[f"{mode_key}_{emo}.wav"] = buf.getvalue()

    # Mode A: no_prompt (exact match to 70% single-clip training: [文本][JA][emo]{LINE})
    for emo in ("untagged",) + EMOS:
        txt = LINE if emo == "untagged" else f"[{emo}]{LINE}"
        _run_one("modeA_no_prompt", emo, text=txt)

    # Mode B: tag before prompt_text (no '[' after '\n': [文本][JA][emo]{anc_txt}\n{LINE})
    for emo in ("untagged",) + EMOS:
        pt = anc_txt if emo == "untagged" else f"[{emo}]{anc_txt}"
        _run_one("modeB_tag_before_prompt", emo, text=LINE, prompt_audio_path=str(anc_wav), prompt_text=pt)

    # Mode C: prompt_audio ONLY (CAM++ speaker vector only, NO prompt_text / NO '\n'!)
    # Sequence is [文本][JA][emo]{LINE}[文本对应语音], conditioned on master_anchor CAM++ xvector!
    for emo in ("untagged",) + EMOS:
        txt = LINE if emo == "untagged" else f"[{emo}]{LINE}"
        _run_one("modeC_xvec_only_prompt_tag", emo, text=txt, prompt_audio_path=str(anc_wav), prompt_text=None)

    results["elapsed_s"] = round(time.time() - t0, 1)
    return {"results": results, "wavs": wavs_out}


@app.local_entrypoint()
def main():
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    out = run_diag.remote()
    (OUT_DIR / "diag_results.json").write_text(json.dumps(out["results"], indent=2, ensure_ascii=False), encoding="utf-8")
    for k, b in out["wavs"].items():
        (OUT_DIR / k).write_bytes(b)
    print(json.dumps(out["results"], indent=2, ensure_ascii=False))
