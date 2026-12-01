"""Fast 90s probe of emotion-control mechanisms on clean hiss-free marine_soar_emo_v2_1200.

Tests 4 single-pass mechanisms on BOTH a lexically neutral sentence and the incredulous test sentence:
  - Cond A: master_anchor continuation + <emo> tag (V2 baseline)
  - Cond B: master_anchor xvec-only + extrapolated emotion-centroid g_cond (alpha=3.0) + <emo> tag
  - Cond C: pure extreme-emotion anchor (selected by emotion centroid + extreme acoustics, 4-8s) + <emo> tag
  - Cond D: pure extreme-emotion anchor + extrapolated emotion-centroid g_cond (alpha=2.0) + <emo> tag

Also saves per-emotion CAM++ centroids & pure emotion anchors to /vol/dataset_emo_v2/emo_bank/
so inference can route `<angry>` / `<sad>` / `<calm>` / `<laughing>` / `<excited>` cleanly!
"""

from __future__ import annotations

import io
import json
import math
import time
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("marine-emo-probe")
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

qwen3_omni_image = (
    modal.Image.debian_slim(python_version="3.12")
    .apt_install("ffmpeg", "git", "libsndfile1")
    .run_commands(
        "pip install --upgrade pip",
        "pip install torch==2.8.0 torchaudio==2.8.0 soundfile numpy 'huggingface-hub>=0.34.0'",
        "pip install 'transformers>=5.0.0' accelerate qwen-omni-utils librosa tqdm",
        "pip install torchvision==0.23.0 pillow",
    )
)

ALL_EMOS = ("calm", "happy", "excited", "laughing", "playful", "angry", "sad", "surprised")
PROBE_EMOS = ("calm", "sad", "angry", "laughing", "excited")

SENTENCES = {
    "neutral": "今日は夕方から雨が降りそうだから、早めに帰ることにしたよ。",
    "incredulous": "ちょっと待って、本当にそんなこと言ったの？もう、信じられないんだけど。",
}


def _normalize_lufs(wav, sr: int = 48000, target_lufs: float = -20.0):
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
    peak = 10.0 ** (-1.5 / 20.0)
    mx = float(np.max(np.abs(out)))
    if mx > peak:
        out = out * (peak / mx)
    return out.astype(np.float32)


def _f0_stats_gpu(wav_t, sr: int = 48000) -> tuple[float, float]:
    import torch

    x = wav_t[::3] if sr == 48000 else wav_t
    if x.numel() < 1024:
        return 0.0, 0.0
    frames = x.unfold(0, 1024, 512)
    rms_t = torch.sqrt((frames * frames).mean(dim=1) + 1e-12)
    spec = torch.fft.rfft(frames, n=2048, dim=1)
    acf = torch.fft.irfft(spec.real * spec.real + spec.imag * spec.imag, n=2048, dim=1)
    lag_lo, lag_hi = int(16000 / 450), int(16000 / 80)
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


@app.function(
    image=dots_image,
    gpu=["H100", "L40S", "A100-80GB"],
    cpu=8,
    memory=32768,
    timeout=1800,
    volumes={str(VOL_ROOT): vol},
)
def build_emo_bank_and_probe(model_path: str = "/vol/runs/marine_soar_emo_v2/checkpoint-00001200/model") -> dict:
    from concurrent.futures import ThreadPoolExecutor

    import numpy as np
    import soundfile as sf
    import torch

    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    t0 = time.time()
    vol.reload()
    ds_v2 = VOL_ROOT / "dataset_emo_v2"
    bank_dir = ds_v2 / "emo_bank"
    bank_dir.mkdir(parents=True, exist_ok=True)
    probe_dir = VOL_ROOT / "evals_v2" / "emo_probe_1200"
    probe_dir.mkdir(parents=True, exist_ok=True)

    train_meta = [json.loads(l) for l in (ds_v2 / "train_meta_v2.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
    runtime = DotsTtsRuntime.from_pretrained(model_path, precision="bfloat16", optimize=False, max_generate_length=500)
    xvec_mod = runtime.model.xvector_extractor

    # 1. Embed all 3,536 clean V2 clips with CAM++ (~15s)
    def _rd(p: str):
        w, _ = sf.read(p, dtype="float32")
        return w.mean(axis=1) if w.ndim > 1 else w

    embs = []
    norms = []
    with ThreadPoolExecutor(max_workers=8) as pool:
        for base in range(0, len(train_meta), 128):
            batch = train_meta[base : base + 128]
            wavs = list(pool.map(_rd, [r["audio"] for r in batch]))
            for w in wavs:
                wt = torch.from_numpy(w).unsqueeze(0).unsqueeze(0).to("cuda")
                with torch.inference_mode():
                    e = xvec_mod(wt).detach().cpu().float().numpy().reshape(-1)
                n = float(np.linalg.norm(e) + 1e-12)
                norms.append(n)
                embs.append(e / n)
    embs_arr = np.stack(embs, axis=0)
    mean_norm = float(np.mean(norms))
    global_centroid = embs_arr.mean(axis=0)
    global_centroid /= np.linalg.norm(global_centroid) + 1e-12

    # Compute per-emotion centroids + pure emotion direction vectors
    emo_centroids: dict[str, np.ndarray] = {}
    pure_anchors: dict[str, dict] = {}
    for emo in ALL_EMOS:
        idxs = [i for i, r in enumerate(train_meta) if r["emotion"] == emo]
        c = embs_arr[idxs].mean(axis=0)
        c /= np.linalg.norm(c) + 1e-12
        emo_centroids[emo] = c

        # Contrastive score: close to THIS emotion centroid, far from OPPOSITE emotion centroid, + acoustic extremes!
        opp_map = {
            "calm": ("excited", "angry"),
            "sad": ("excited", "laughing"),
            "angry": ("calm", "sad"),
            "laughing": ("sad", "calm"),
            "excited": ("calm", "sad"),
            "happy": ("sad", "angry"),
            "playful": ("sad", "calm"),
            "surprised": ("calm", "sad"),
        }
        # Pick pure 3.5-8.5s clip (shorter clips don't drift mood mid-clip!)
        cands = [
            i
            for i in idxs
            if 3.2 <= train_meta[i]["duration_s"] <= 8.5
            and train_meta[i].get("reading_cer", 1.0) <= 0.04
            and train_meta[i].get("campp_sim", 0.0) >= 0.78
        ]
        if not cands:
            cands = idxs

        def _pure_score(i: int) -> float:
            r = train_meta[i]
            sim_self = float(np.dot(embs_arr[i], c))
            sim_glob = float(np.dot(embs_arr[i], global_centroid))
            # Prefer clips aligned with this emotion's direction relative to global mean
            dir_vec = c - global_centroid
            dir_vec /= np.linalg.norm(dir_vec) + 1e-12
            proj = float(np.dot(embs_arr[i] - global_centroid, dir_vec))
            inten = 0.15 if r.get("emotion_intensity") == "high" else (0.05 if r.get("emotion_intensity") == "mid" else 0.0)
            f0 = float(r.get("f0_med_hz", 250.0))
            iqr = float(r.get("f0_iqr_hz", 80.0))
            if emo == "calm":
                ac = -0.004 * f0 - 0.002 * iqr + (0.12 if r.get("emotion_intensity") == "low" else 0.0)
            elif emo == "sad":
                ac = -0.004 * f0 - 0.001 * iqr + inten
            elif emo == "angry":
                ac = 0.002 * iqr + inten + (0.15 if "！" in (r.get("raw_text") or r["text"]) else 0.0)
            elif emo == "laughing":
                ac = 0.003 * f0 + 0.002 * iqr + inten + (0.20 if r.get("paralinguistic") == "laugh" else 0.0)
            elif emo == "excited":
                ac = 0.005 * f0 + 0.003 * iqr + inten
            else:
                ac = 0.002 * f0 + inten
            return 2.0 * proj + 0.5 * sim_self + ac - 0.002 * r.get("hiss_after", {}).get("hissy_pct", 0.0)

        best_i = max(cands, key=_pure_score)
        best = train_meta[best_i]
        raw_t = (best.get("raw_text") or best["text"]).strip()
        if raw_t.startswith("[JA]"):
            raw_t = raw_t[4:].strip()
        (bank_dir / f"pure_{emo}.wav").write_bytes(Path(best["audio"]).read_bytes())
        (bank_dir / f"pure_{emo}.txt").write_text(raw_t, encoding="utf-8")
        pure_anchors[emo] = {
            "fid": best["fid"],
            "dur_s": best["duration_s"],
            "f0_hz": best["f0_med_hz"],
            "iqr_hz": best["f0_iqr_hz"],
            "intensity": best.get("emotion_intensity"),
            "paraling": best.get("paralinguistic"),
            "style_caption": best.get("style_caption", ""),
            "text": raw_t,
            "wav": str(bank_dir / f"pure_{emo}.wav"),
        }

    # Save centroids & norm to /vol/dataset_emo_v2/emo_bank/centroids.npz
    np.savez(
        str(bank_dir / "centroids.npz"),
        mean_norm=np.array([mean_norm], dtype=np.float32),
        global_centroid=global_centroid.astype(np.float32),
        **{f"emo_{e}": emo_centroids[e].astype(np.float32) for e in ALL_EMOS},
    )

    # Print pairwise cosine similarity between emotion centroids to see how separable CAM++ emotion directions are!
    print("[Probe] Emotion centroid separation from global Marine centroid (1 - cos_sim):", flush=True)
    for e in ALL_EMOS:
        d_glob = float(np.dot(emo_centroids[e], global_centroid))
        print(f"  {e:10s}: cos(emo, global)={d_glob:.4f}  pure_anchor={pure_anchors[e]['fid']} ({pure_anchors[e]['dur_s']}s, f0={pure_anchors[e]['f0_hz']}Hz, '{pure_anchors[e]['text'][:32]}')", flush=True)

    master_wav_p = str(ds_v2 / "anchors" / "master_anchor.wav")
    master_txt = (ds_v2 / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()
    mw, _ = sf.read(master_wav_p, dtype="float32")
    with torch.inference_mode():
        m_emb = xvec_mod(torch.from_numpy(mw).unsqueeze(0).unsqueeze(0).to("cuda")).detach().cpu().float().numpy().reshape(-1)
    m_norm = float(np.linalg.norm(m_emb) + 1e-12)
    m_unit = m_emb / m_norm

    def _gen_with_optional_xvec(text: str, prompt_audio: str | None, prompt_text: str | None, custom_xvec_unit: np.ndarray | None = None, speaker_scale: float = 1.5, guidance_scale: float = 1.25):
        orig_fwd = xvec_mod.forward
        if custom_xvec_unit is not None:
            target = torch.from_numpy((custom_xvec_unit * mean_norm).astype(np.float32)).unsqueeze(0).to("cuda")
            runtime.model._prompt_feature_cache.clear()
            def _hook(*args, **kwargs):
                return target
            xvec_mod.forward = _hook
        try:
            seed_everything(42)
            res = runtime.generate(
                text=text,
                prompt_audio_path=prompt_audio,
                prompt_text=prompt_text,
                language="JA",
                normalize_text=False,
                num_steps=10,
                guidance_scale=guidance_scale,
                speaker_scale=speaker_scale,
            )
        finally:
            xvec_mod.forward = orig_fwd
            if custom_xvec_unit is not None:
                runtime.model._prompt_feature_cache.clear()
        wav = res["audio"].detach().float().cpu().squeeze().numpy().astype(np.float32)
        sr = int(res["sample_rate"])
        raw_rms = round(float(20.0 * np.log10(np.sqrt(np.mean(wav ** 2) + 1e-12))), 1)
        wn = _normalize_lufs(wav, sr=sr)
        with torch.inference_mode():
            wt = torch.from_numpy(wn).to("cuda")
            f0_m, f0_i = _f0_stats_gpu(wt, sr)
            e = xvec_mod(wt.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
            e /= np.linalg.norm(e) + 1e-12
        sim = float(np.dot(e, m_unit))
        return wn, sr, sim, round(f0_m, 1), round(f0_i, 1), raw_rms

    returned_wavs: dict[str, bytes] = {}
    rows = []

    for sent_name, sent_txt in SENTENCES.items():
        for emo in PROBE_EMOS:
            txt_tag = f"<{emo}>{sent_txt}"
            # Extrapolated emotion direction vector in CAM++ space
            delta = emo_centroids[emo] - global_centroid
            steered_3 = m_unit + 3.0 * delta
            steered_3 /= np.linalg.norm(steered_3) + 1e-12
            steered_2 = m_unit + 2.0 * delta
            steered_2 /= np.linalg.norm(steered_2) + 1e-12

            pa = pure_anchors[emo]

            conds = [
                ("A_master_tag", txt_tag, master_wav_p, master_txt, None, 1.5, 1.25),
                ("B_xvec_steer3", txt_tag, master_wav_p, None, steered_3, 2.0, 1.25),
                ("C_pure_anc", txt_tag, pa["wav"], pa["text"], None, 1.5, 1.25),
                ("D_pure_anc_steer2", txt_tag, pa["wav"], pa["text"], steered_2, 1.8, 1.25),
            ]
            for cname, txt, p_aud, p_txt, cxv, sps, cfg in conds:
                wn, sr, sim, f0_m, f0_i, raw_rms = _gen_with_optional_xvec(txt, p_aud, p_txt, cxv, sps, cfg)
                fname = f"{sent_name}_{cname}_{emo}.wav"
                sf.write(str(probe_dir / fname), wn, sr, subtype="PCM_16")
                buf = io.BytesIO()
                sf.write(buf, wn, sr, format="WAV", subtype="PCM_16")
                returned_wavs[fname] = buf.getvalue()
                rows.append(
                    {
                        "sentence": sent_name,
                        "cond": cname,
                        "emotion": emo,
                        "file": fname,
                        "dur_s": round(len(wn) / sr, 2),
                        "f0_hz": f0_m,
                        "iqr_hz": f0_i,
                        "raw_rms_db": raw_rms,
                        "campp_sim_master": round(sim, 4),
                    }
                )

    summary = {"pure_anchors": pure_anchors, "rows": rows, "elapsed_s": round(time.time() - t0, 1)}
    (probe_dir / "probe_summary.json").write_text(json.dumps(summary, indent=2, ensure_ascii=False), encoding="utf-8")
    vol.commit()
    print(f"[Probe] Generated {len(rows)} probe clips in {summary['elapsed_s']}s", flush=True)
    return {"summary": summary, "wavs": returned_wavs}


@app.function(
    image=qwen3_omni_image,
    gpu=["H200", "B200"],
    cpu=8,
    memory=65536,
    timeout=1800,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def judge_probe_prosody() -> dict:
    """Blind Qwen3-Omni-30B prosody-focused audit (judging VOCAL DELIVERY, not text semantics!)."""
    import re

    import librosa
    import soundfile as sf
    import torch
    from transformers import Qwen3OmniMoeProcessor, Qwen3OmniMoeThinkerForConditionalGeneration

    vol.reload()
    probe_dir = VOL_ROOT / "evals_v2" / "emo_probe_1200"
    model_id = "Qwen/Qwen3-Omni-30B-A3B-Instruct"
    processor = Qwen3OmniMoeProcessor.from_pretrained(model_id)
    model = Qwen3OmniMoeThinkerForConditionalGeneration.from_pretrained(
        model_id, dtype=torch.bfloat16, device_map="auto"
    ).eval()

    prompt_txt = (
        "Focus ONLY on the speaker's VOCAL DELIVERY (pitch, loudness, speed, vocal tension, laughter, sighing, tone) — "
        "IGNORE the literal meaning of the words! Output ONLY JSON:\n"
        '- "vocal_emotion": one of [calm, sad, angry, laughing, excited, neutral, happy, playful, surprised]\n'
        '- "arousal": one of [very_low, low, medium, high, very_high]\n'
        '- "valence": one of [negative, neutral, positive]\n'
        '- "prosody_notes": 6-12 English words describing actual vocal tone/pitch/pace/laughter/tension'
    )

    wavs = sorted(probe_dir.glob("*.wav"))
    out = []
    for i in range(0, len(wavs), 8):
        bp = wavs[i : i + 8]
        audios, texts = [], []
        for p in bp:
            w, sr = sf.read(str(p), dtype="float32")
            if w.ndim > 1:
                w = w.mean(axis=1)
            if sr != 16000:
                w = librosa.resample(w, orig_sr=sr, target_sr=16000)
            audios.append(w)
            conv = [{"role": "user", "content": [{"type": "audio", "audio": str(p)}, {"type": "text", "text": prompt_txt}]}]
            texts.append(processor.apply_chat_template(conv, add_generation_prompt=True, tokenize=False))
        inputs = processor(text=texts, audio=audios, return_tensors="pt", padding=True, sampling_rate=16000)
        inputs = {k: v.to(model.device) if hasattr(v, "to") else v for k, v in inputs.items()}
        with torch.inference_mode():
            out_ids = model.generate(**inputs, max_new_tokens=120, do_sample=False)
        gen = processor.batch_decode(out_ids[:, inputs["input_ids"].shape[1] :], skip_special_tokens=True)
        for p, raw in zip(bp, gen):
            m = re.search(r"\{.*\}", raw, re.DOTALL)
            parsed = {}
            if m:
                try:
                    parsed = json.loads(m.group(0))
                except Exception:
                    parsed = {"raw": raw.strip()}
            else:
                parsed = {"raw": raw.strip()}
            out.append({"file": p.name, **parsed})

    (probe_dir / "prosody_judge.json").write_text(json.dumps(out, indent=2, ensure_ascii=False), encoding="utf-8")
    vol.commit()
    return {"results": out}


@app.local_entrypoint()
def main():
    out_dir = SCRIPT_DIR / "out" / "v2" / "emo_probe_1200"
    out_dir.mkdir(parents=True, exist_ok=True)
    res = build_emo_bank_and_probe.remote()
    (out_dir / "probe_summary.json").write_text(json.dumps(res["summary"], indent=2, ensure_ascii=False), encoding="utf-8")
    for fn, data in res["wavs"].items():
        (out_dir / fn).write_bytes(data)
    print("Probe WAVs saved; running blind prosody judge ...", flush=True)
    judged = judge_probe_prosody.remote()
    (out_dir / "prosody_judge.json").write_text(json.dumps(judged, indent=2, ensure_ascii=False), encoding="utf-8")

    by_file = {r["file"]: r for r in judged["results"]}
    for sent in ("neutral", "incredulous"):
        print(f"\n==================== SENTENCE: {sent} ====================")
        for cname in ("A_master_tag", "B_xvec_steer3", "C_pure_anc", "D_pure_anc_steer2"):
            print(f"  -- {cname} --")
            for r in res["summary"]["rows"]:
                if r["sentence"] == sent and r["cond"] == cname:
                    j = by_file.get(r["file"], {})
                    print(
                        f"    {r['emotion']:9s} -> pred={str(j.get('vocal_emotion','ERR')):10s} "
                        f"arousal={str(j.get('arousal','?')):9s} f0={r['f0_hz']:5.1f} iqr={r['iqr_hz']:5.1f} "
                        f"dur={r['dur_s']:4.2f}s sim={r['campp_sim_master']:.3f} | {j.get('prosody_notes','')}"
                    )
