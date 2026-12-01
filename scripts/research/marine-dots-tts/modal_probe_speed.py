"""Fast ~90s speed-control probe on marine_soar_emo_v2_1200 (zero retraining).

Tests natural neural speaking-rate control in dots.tts via:
  1. Genuine slow / normal / fast Marine continuation anchors (ranked by articulated chars/sec
     across all 3,536 clean V2 clips, excluding silent pauses)
  2. CAM++ speaking-rate direction vector (slow_10% centroid - fast_10% centroid)
  3. Pitch-preserving stretched slow prompt (0.80x WSOLA prompt -> fresh artifact-free 48kHz neural output)
  4. Direct post-stretch baseline (atempo=0.80 on normal output) for honest A/B comparison.
"""

from __future__ import annotations

import io
import json
import math
import subprocess
import tempfile
import time
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("marine-speed-probe")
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

TEST_SENTENCES = {
    "narration": "夕暮れの港には、潮の香りとともに静かな波の音が響いていた。古い石畳の路地を抜けると、小さな灯台の明かりが遠くの水平線を照らしている。",
    "chat": "あほーい！みんな元気にしてた？今日はね、ちょっと涼しくなってきたから、あったかい紅茶でも飲みながら、最近の出来事をゆっくりおしゃべりしていこうと思うんだよ。",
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


def _speaking_seconds(wav, sr: int = 48000, thresh_db: float = -34.0) -> float:
    import numpy as np

    hop = int(sr * 0.02)
    if len(wav) < hop:
        return len(wav) / float(sr)
    n_fr = len(wav) // hop
    fr = wav[: n_fr * hop].reshape(n_fr, hop)
    db = 20.0 * np.log10(np.sqrt(np.mean(fr * fr, axis=1) + 1e-12))
    return float(np.sum(db > thresh_db) * 0.02)


def _char_count(text: str) -> int:
    import re

    t = text.strip()
    if t.startswith("[JA]"):
        t = t[4:]
    t = re.sub(r"[、。！？「」『』・\s\.,!?\-]", "", t)
    return len(t)


def _f0_median_gpu(wav_t, sr: int = 48000) -> float:
    import torch

    x = wav_t[::3] if sr == 48000 else wav_t
    if x.numel() < 1024:
        return 0.0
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
        return 0.0
    return float(torch.median(voiced).item())


def _atempo_wav(src_path: str, dst_path: str, tempo: float) -> None:
    subprocess.run(
        ["ffmpeg", "-y", "-loglevel", "error", "-i", src_path, "-filter:a", f"atempo={tempo:.4f}", "-ar", "48000", "-ac", "1", dst_path],
        check=True,
    )


@app.function(
    image=dots_image,
    gpu=["H100", "L40S", "A100-80GB"],
    cpu=8,
    memory=32768,
    timeout=1800,
    volumes={str(VOL_ROOT): vol},
)
def probe_speed_control(model_path: str = "/vol/runs/marine_soar_emo_v2/checkpoint-00001200/model") -> dict:
    from concurrent.futures import ThreadPoolExecutor

    import numpy as np
    import soundfile as sf
    import torch

    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    t0 = time.time()
    vol.reload()
    ds_v2 = VOL_ROOT / "dataset_emo_v2"
    sp_dir = ds_v2 / "speed_bank"
    sp_dir.mkdir(parents=True, exist_ok=True)
    probe_dir = VOL_ROOT / "evals_v2" / "speed_probe_1200"
    probe_dir.mkdir(parents=True, exist_ok=True)

    train_meta = [json.loads(l) for l in (ds_v2 / "train_meta_v2.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]

    # 1. Measure articulated speaking rate (chars / speaking_sec) across all 3,536 clean V2 clips
    def _measure_clip(rec):
        w, sr = sf.read(rec["audio"], dtype="float32")
        if w.ndim > 1:
            w = w.mean(axis=1)
        sp_s = max(0.5, _speaking_seconds(w, sr))
        txt = (rec.get("raw_text") or rec["text"]).strip()
        if txt.startswith("[JA]"):
            txt = txt[4:].strip()
        n_ch = _char_count(txt)
        return sp_s, n_ch / sp_s, n_ch / max(0.5, len(w) / float(sr)), txt

    with ThreadPoolExecutor(max_workers=12) as pool:
        measured = list(pool.map(_measure_clip, train_meta))

    rates = []
    for r, (sp_s, art_cps, tot_cps, txt) in zip(train_meta, measured):
        r["speaking_s"] = round(sp_s, 2)
        r["art_cps"] = round(art_cps, 2)
        r["tot_cps"] = round(tot_cps, 2)
        r["clean_txt"] = txt
        if 4.0 <= r["duration_s"] <= 13.0 and r.get("reading_cer", 1.0) <= 0.03:
            rates.append(art_cps)

    pcts = {f"p{p}": round(float(np.percentile(rates, p)), 2) for p in (5, 10, 25, 50, 75, 90, 95)}
    print(f"[Speed Probe] Marine articulated chars/sec percentiles: {pcts}", flush=True)

    # Pick genuinely slow (clean, high CAM++, 6-11.5s, calm/neutral/playful, lowest art_cps) and genuinely fast anchors
    clean_pool = [
        r
        for r in train_meta
        if 5.5 <= r["duration_s"] <= 11.5
        and r["speaking_s"] >= 3.5
        and r.get("reading_cer", 1.0) <= 0.025
        and r.get("campp_sim", 0.0) >= 0.84
        and r.get("hiss_after", {}).get("hissy_pct", 100.0) <= 18.0
    ]
    slow_cands = sorted(clean_pool, key=lambda r: (r["art_cps"] + 0.5 * r["tot_cps"]))[:25]
    slow_pick = max(slow_cands, key=lambda r: r["campp_sim"] - 0.15 * r["art_cps"] - 0.002 * r.get("hiss_after", {}).get("hissy_pct", 0))
    fast_cands = sorted(clean_pool, key=lambda r: (r["art_cps"] + 0.5 * r["tot_cps"]), reverse=True)[:25]
    fast_pick = max(fast_cands, key=lambda r: r["campp_sim"] + 0.08 * r["art_cps"] - 0.002 * r.get("hiss_after", {}).get("hissy_pct", 0))

    slow_wav_p = str(sp_dir / "speed_slow.wav")
    slow_txt = slow_pick["clean_txt"]
    Path(slow_wav_p).write_bytes(Path(slow_pick["audio"]).read_bytes())
    (sp_dir / "speed_slow.txt").write_text(slow_txt, encoding="utf-8")

    very_slow_wav_p = str(sp_dir / "speed_very_slow.wav")
    _atempo_wav(slow_wav_p, very_slow_wav_p, 0.80)
    (sp_dir / "speed_very_slow.txt").write_text(slow_txt, encoding="utf-8")

    fast_wav_p = str(sp_dir / "speed_fast.wav")
    fast_txt = fast_pick["clean_txt"]
    Path(fast_wav_p).write_bytes(Path(fast_pick["audio"]).read_bytes())
    (sp_dir / "speed_fast.txt").write_text(fast_txt, encoding="utf-8")

    master_wav_p = str(ds_v2 / "anchors" / "master_anchor.wav")
    master_txt = (ds_v2 / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()
    mw, _ = sf.read(master_wav_p, dtype="float32")
    master_cps = round(_char_count(master_txt) / max(0.5, _speaking_seconds(mw, 48000)), 2)

    print(f"  slow_pick:   {slow_pick['fid']} dur={slow_pick['duration_s']}s art_cps={slow_pick['art_cps']} tot_cps={slow_pick['tot_cps']} f0={slow_pick['f0_med_hz']}Hz sim={slow_pick['campp_sim']} '{slow_txt[:36]}'", flush=True)
    print(f"  master:      dur={len(mw)/48000:.2f}s art_cps={master_cps} '{master_txt[:36]}'", flush=True)
    print(f"  fast_pick:   {fast_pick['fid']} dur={fast_pick['duration_s']}s art_cps={fast_pick['art_cps']} tot_cps={fast_pick['tot_cps']} f0={fast_pick['f0_med_hz']}Hz sim={fast_pick['campp_sim']} '{fast_txt[:36]}'", flush=True)

    # 2. Load runtime & compute CAM++ slow vs fast centroids (bottom 150 vs top 150 clean clips)
    runtime = DotsTtsRuntime.from_pretrained(model_path, precision="bfloat16", optimize=False, max_generate_length=500)
    xvec_mod = runtime.model.xvector_extractor

    def _embed_path(p: str):
        w, _ = sf.read(p, dtype="float32")
        if w.ndim > 1:
            w = w.mean(axis=1)
        with torch.inference_mode():
            e = xvec_mod(torch.from_numpy(w).unsqueeze(0).unsqueeze(0).to("cuda")).detach().cpu().float().numpy().reshape(-1)
        n = float(np.linalg.norm(e) + 1e-12)
        return e / n, n

    m_unit, m_norm = _embed_path(master_wav_p)
    by_rate = sorted([r for r in train_meta if 4.0 <= r["duration_s"] <= 13.0 and r.get("campp_sim", 0) >= 0.80], key=lambda r: r["art_cps"])
    slow_embs = np.stack([_embed_path(r["audio"])[0] for r in by_rate[:120]], axis=0)
    fast_embs = np.stack([_embed_path(r["audio"])[0] for r in by_rate[-120:]], axis=0)
    c_slow = slow_embs.mean(axis=0); c_slow /= np.linalg.norm(c_slow) + 1e-12
    c_fast = fast_embs.mean(axis=0); c_fast /= np.linalg.norm(c_fast) + 1e-12
    slow_dir = c_slow - c_fast
    print(f"  cos(c_slow, c_fast) = {float(np.dot(c_slow, c_fast)):.4f}, ||slow_dir|| = {float(np.linalg.norm(slow_dir)):.4f}", flush=True)

    np.savez(
        str(sp_dir / "speed_vectors.npz"),
        mean_norm=np.array([m_norm], dtype=np.float32),
        c_slow=c_slow.astype(np.float32),
        c_fast=c_fast.astype(np.float32),
        slow_dir=slow_dir.astype(np.float32),
    )

    def _gen(text: str, p_wav: str, p_txt: str | None, custom_unit: np.ndarray | None = None, speaker_scale: float = 1.5):
        orig_fwd = xvec_mod.forward
        if custom_unit is not None:
            target = torch.from_numpy((custom_unit * m_norm).astype(np.float32)).unsqueeze(0).to("cuda")
            runtime.model._prompt_feature_cache.clear()
            xvec_mod.forward = lambda *a, **kw: target
        try:
            seed_everything(42)
            res = runtime.generate(
                text=text,
                prompt_audio_path=p_wav,
                prompt_text=p_txt,
                language="JA",
                normalize_text=False,
                num_steps=10,
                guidance_scale=1.20,
                speaker_scale=speaker_scale,
            )
        finally:
            xvec_mod.forward = orig_fwd
            if custom_unit is not None:
                runtime.model._prompt_feature_cache.clear()
        wav = res["audio"].detach().float().cpu().squeeze().numpy().astype(np.float32)
        sr = int(res["sample_rate"])
        wn = _normalize_lufs(wav, sr=sr)
        return wn, sr

    def _eval_wav(wn, sr, text):
        sp_s = _speaking_seconds(wn, sr)
        n_ch = _char_count(text)
        with torch.inference_mode():
            wt = torch.from_numpy(wn).to("cuda")
            f0 = _f0_median_gpu(wt, sr)
            e = xvec_mod(wt.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
            e /= np.linalg.norm(e) + 1e-12
        sim = float(np.dot(e, m_unit))
        return {
            "dur_s": round(len(wn) / float(sr), 2),
            "speaking_s": round(sp_s, 2),
            "art_cps": round(n_ch / max(0.3, sp_s), 2),
            "tot_cps": round(n_ch / max(0.3, len(wn) / float(sr)), 2),
            "f0_hz": round(f0, 1),
            "campp_sim_master": round(sim, 4),
        }

    # Build steered xvecs
    xv_vslow = m_unit + 2.0 * slow_dir; xv_vslow /= np.linalg.norm(xv_vslow) + 1e-12
    xv_slow = m_unit + 1.2 * slow_dir; xv_slow /= np.linalg.norm(xv_slow) + 1e-12
    xv_fast = m_unit - 1.5 * slow_dir; xv_fast /= np.linalg.norm(xv_fast) + 1e-12

    returned_wavs: dict[str, bytes] = {}
    rows = []

    for sname, stxt in TEST_SENTENCES.items():
        # Generate normal first so we can compare post-stretch atempo=0.80 too
        configs = [
            ("01_very_slow_neural", very_slow_wav_p, slow_txt, xv_vslow, 1.6),
            ("02_slow_natural", slow_wav_p, slow_txt, xv_slow, 1.5),
            ("03_normal_master", master_wav_p, master_txt, None, 1.5),
            ("04_fast_natural", fast_wav_p, fast_txt, xv_fast, 1.5),
        ]
        normal_wav_path = None
        normal_art_cps = None
        for cname, pw, pt, xv, sps in configs:
            wn, sr = _gen(stxt, pw, pt, xv, sps)
            fname = f"{sname}_{cname}.wav"
            out_p = str(probe_dir / fname)
            sf.write(out_p, wn, sr, subtype="PCM_16")
            buf = io.BytesIO()
            sf.write(buf, wn, sr, format="WAV", subtype="PCM_16")
            returned_wavs[fname] = buf.getvalue()
            m = _eval_wav(wn, sr, stxt)
            if cname == "03_normal_master":
                normal_wav_path = out_p
                normal_art_cps = m["art_cps"]
            rows.append({"sentence": sname, "mode": cname, "file": fname, **m})

        # Post-stretch DSP comparison on normal output (atempo=0.80)
        assert normal_wav_path is not None
        dsp_p = str(probe_dir / f"{sname}_05_dsp_atempo080.wav")
        _atempo_wav(normal_wav_path, dsp_p, 0.80)
        wd, sr = sf.read(dsp_p, dtype="float32")
        wd = _normalize_lufs(wd, sr=sr)
        sf.write(dsp_p, wd, sr, subtype="PCM_16")
        buf = io.BytesIO()
        sf.write(buf, wd, sr, format="WAV", subtype="PCM_16")
        returned_wavs[f"{sname}_05_dsp_atempo080.wav"] = buf.getvalue()
        m_dsp = _eval_wav(wd, sr, stxt)
        rows.append({"sentence": sname, "mode": "05_dsp_atempo080", "file": f"{sname}_05_dsp_atempo080.wav", **m_dsp})

        # Add relative speed ratio vs normal
        for r in rows:
            if r["sentence"] == sname and normal_art_cps:
                r["rel_speed"] = round(r["art_cps"] / normal_art_cps, 2)

    summary = {
        "marine_dataset_cps_pcts": pcts,
        "anchors": {
            "slow": {"fid": slow_pick["fid"], "dur_s": slow_pick["duration_s"], "art_cps": slow_pick["art_cps"], "f0_hz": slow_pick["f0_med_hz"], "sim": slow_pick["campp_sim"], "text": slow_txt},
            "master": {"dur_s": round(len(mw) / 48000.0, 2), "art_cps": master_cps, "text": master_txt},
            "fast": {"fid": fast_pick["fid"], "dur_s": fast_pick["duration_s"], "art_cps": fast_pick["art_cps"], "f0_hz": fast_pick["f0_med_hz"], "sim": fast_pick["campp_sim"], "text": fast_txt},
        },
        "rows": rows,
        "elapsed_s": round(time.time() - t0, 1),
    }
    (probe_dir / "speed_probe_summary.json").write_text(json.dumps(summary, indent=2, ensure_ascii=False), encoding="utf-8")
    vol.commit()
    return {"summary": summary, "wavs": returned_wavs}


@app.local_entrypoint()
def main():
    out_dir = SCRIPT_DIR / "out" / "v2" / "speed_probe_1200"
    out_dir.mkdir(parents=True, exist_ok=True)
    res = probe_speed_control.remote()
    (out_dir / "speed_probe_summary.json").write_text(json.dumps(res["summary"], indent=2, ensure_ascii=False), encoding="utf-8")
    for fn, data in res["wavs"].items():
        (out_dir / fn).write_bytes(data)
    print("\n================ MARINE SPEED CONTROL PROBE ================")
    print("Dataset articulated chars/sec percentiles:", res["summary"]["marine_dataset_cps_pcts"])
    for sname in ("narration", "chat"):
        print(f"\n--- {sname} ---")
        for r in res["summary"]["rows"]:
            if r["sentence"] == sname:
                print(
                    f"  {r['mode']:22s} | dur={r['dur_s']:5.2f}s  speech={r['speaking_s']:5.2f}s  "
                    f"art_cps={r['art_cps']:5.2f} ({r.get('rel_speed',1.0):.2f}x)  f0={r['f0_hz']:5.1f}Hz  sim={r['campp_sim_master']:.4f}"
                )
