"""Zero-shot Japanese audition of stock dots.tts-soar on a vocal-separated Houshou Marine clip.

Reuses /vol_tgr/pretrained/dots.tts-soar (no re-download!) and returns clean vocal-separated
reference WAV + 6 Japanese test WAVs + CAM++ similarity & Whisper-large-v3 back-transcriptions.
"""

from __future__ import annotations

import json
import os
import subprocess
import time
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
OUT_DIR = SCRIPT_DIR / "out" / "audition"

app = modal.App("marine-dots-audition")
vol_tgr = modal.Volume.from_name("tts-tgr", create_if_missing=False)
vol_marine = modal.Volume.from_name("tts-marine", create_if_missing=True)

audition_image = (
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
        # Vocal separation (demucs without touching torch==2.8.0)
        "pip install --no-deps demucs && pip install dora-search julius openunmix submitit treetable",
    )
    .run_commands("pip install sphn lameenc")
)

TEST_PROMPTS: list[dict[str, str]] = [
    {
        "id": "01_marine_chat",
        "label": "Casual Marine chat",
        "text": "あほーい！みんな元気にしてた？今日はね、ちょっと涼しくなってきたから、あったかい紅茶でも飲みながら、最近の出来事をゆっくりおしゃべりしていこうと思うんだよ。",
    },
    {
        "id": "02_audiobook_narration",
        "label": "Calm audiobook narration",
        "text": "夕暮れの港には、潮の香りとともに静かな波の音が響いていた。古い石畳の路地を抜けると、小さな灯台の明かりが遠くの水平線を照らしている。",
    },
    {
        "id": "03_kanji_homographs",
        "label": "Kanji homograph stress test",
        "text": "昨日は一日中、日本の古い歴史について調べていました。橋の上から川を眺めながら、大人になるというのは不思議なことだと思ったんです。",
    },
    {
        "id": "04_katakana_tech",
        "label": "Katakana loanwords & tech",
        "text": "新しいグラフィックボードをサーバーに組み込んで、モデルのファインチューニングとベンチマークを回してみたら、レイテンシが半分以下になったよ。",
    },
    {
        "id": "05_numbers_raw",
        "label": "Raw Arabic numerals & counters",
        "text": "2026年11月27日の午後3時30分から、合計12本の配信アーカイブを整理して、約50時間分のデータを集めました。",
    },
    {
        "id": "06_numbers_normalized",
        "label": "Normalized Japanese numerals",
        "text": "二千二十六年十一月二十七日の午後三時三十分から、合計十二本の配信アーカイブを整理して、約五十時間分のデータを集めました。",
    },
]


def _estimate_f0_hz(wav_48k_t) -> float:
    import torch

    x = wav_48k_t[::3]  # 16 kHz
    if x.numel() < 1024:
        return 0.0
    frames = x.unfold(0, 1024, 512)
    rms = torch.sqrt((frames * frames).mean(dim=1) + 1e-12)
    spec = torch.fft.rfft(frames, n=2048, dim=1)
    acf = torch.fft.irfft(spec.real * spec.real + spec.imag * spec.imag, n=2048, dim=1)
    lag_lo, lag_hi = int(16000 / 450), int(16000 / 80)
    ac_norm = acf[:, lag_lo:lag_hi] / (acf[:, :1] + 1e-12)
    peak_val, peak_idx = ac_norm.max(dim=1)
    f0 = 16000.0 / (peak_idx.float() + lag_lo)
    mask = (rms > torch.quantile(rms, 0.35)) & (peak_val > 0.35) & (f0 > 90.0) & (f0 < 430.0)
    voiced = f0[mask]
    return float(torch.median(voiced).item()) if voiced.numel() >= 8 else 0.0


@app.function(
    image=audition_image,
    gpu=["L40S", "H100", "A100-80GB"],
    cpu=8,
    memory=32768,
    timeout=1800,
    volumes={"/vol_tgr": vol_tgr, "/vol_marine": vol_marine},
    secrets=[modal.Secret.from_name("huggingface")],
)
def run_zero_shot_audition(raw_slice_wav: bytes) -> dict:
    import io
    import tempfile

    import numpy as np
    import pyloudnorm as pyln
    import soundfile as sf
    import torch
    from scipy.signal import resample_poly
    from transformers import AutoModelForSpeechSeq2Seq, AutoProcessor, pipeline

    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    t0 = time.time()
    work = Path(tempfile.mkdtemp(prefix="marine_audition_"))
    in_wav = work / "slice_90s.wav"
    in_wav.write_bytes(raw_slice_wav)

    # 1. Strip stream BGM with Demucs (htdemucs, two-stems=vocals)
    print("[1/4] Running Demucs htdemucs vocal separation on 90s Marine slice ...", flush=True)
    demucs_out = work / "demucs"
    subprocess.run(
        [
            "python3",
            "-m",
            "demucs.separate",
            "-n",
            "htdemucs",
            "--two-stems",
            "vocals",
            "-d",
            "cuda",
            "-o",
            str(demucs_out),
            str(in_wav),
        ],
        check=True,
    )
    vocals_path = demucs_out / "htdemucs" / "slice_90s" / "vocals.wav"
    voc_wav, voc_sr = sf.read(str(vocals_path), dtype="float32")
    if voc_wav.ndim > 1:
        voc_wav = voc_wav.mean(axis=1)
    # Resample to 48 kHz for dots.tts + 16 kHz for Whisper
    if voc_sr != 48000:
        from math import gcd

        g = gcd(48000, voc_sr)
        voc_48k = resample_poly(voc_wav, 48000 // g, voc_sr // g).astype(np.float32)
    else:
        voc_48k = voc_wav.astype(np.float32)
    voc_16k = resample_poly(voc_48k, 1, 3).astype(np.float32)
    print(f"    Demucs done in {time.time() - t0:.1f}s (len={len(voc_48k)/48000:.1f}s)", flush=True)

    # 2. Transcribe with Whisper-large-v3 and pick a clean 8-12s continuous anchor segment
    print("[2/4] Loading Whisper-large-v3 for Japanese segmentation & anchor selection ...", flush=True)
    w_model_id = "openai/whisper-large-v3"
    w_model = AutoModelForSpeechSeq2Seq.from_pretrained(
        w_model_id,
        torch_dtype=torch.bfloat16,
        low_cpu_mem_usage=True,
    ).to("cuda")
    w_proc = AutoProcessor.from_pretrained(w_model_id)
    asr = pipeline(
        "automatic-speech-recognition",
        model=w_model,
        tokenizer=w_proc.tokenizer,
        feature_extractor=w_proc.feature_extractor,
        torch_dtype=torch.bfloat16,
        device="cuda",
    )

    res_asr = asr(
        {"raw": voc_16k, "sampling_rate": 16000},
        return_timestamps=True,
        chunk_length_s=30,
        generate_kwargs={"language": "japanese", "task": "transcribe"},
    )
    chunks = res_asr.get("chunks", [])
    print(f"    Got {len(chunks)} Whisper chunks", flush=True)

    # Build candidate windows of 1..3 consecutive chunks totaling 7.5..12.5 seconds with small gaps
    best_cand = None
    for i in range(len(chunks)):
        ts_i = chunks[i].get("timestamp") or (None, None)
        if ts_i[0] is None or ts_i[1] is None:
            continue
        for j in range(i, min(len(chunks), i + 4)):
            ts_j = chunks[j].get("timestamp") or (None, None)
            if ts_j[0] is None or ts_j[1] is None:
                continue
            start_s, end_s = float(ts_i[0]), float(ts_j[1])
            dur = end_s - start_s
            if dur < 7.0 or dur > 12.5:
                continue
            # Check gap continuity
            max_gap = 0.0
            ok = True
            for k in range(i, j):
                t1 = chunks[k]["timestamp"][1]
                t2 = chunks[k + 1]["timestamp"][0]
                if t1 is None or t2 is None or t2 < t1:
                    ok = False
                    break
                max_gap = max(max_gap, float(t2 - t1))
            if not ok or max_gap > 0.7:
                continue
            seg = voc_48k[int(start_s * 48000) : int(end_s * 48000)]
            if seg.size < 48000 * 6:
                continue
            text = "".join(c["text"].strip() for c in chunks[i : j + 1]).strip()
            # Prefer dense natural Japanese speech (chars/sec around 5..9), low silence, good RMS
            cps = len(text) / max(dur, 1e-3)
            rms = float(np.sqrt(np.mean(seg * seg) + 1e-12))
            peak = float(np.max(np.abs(seg)) + 1e-12)
            # Score: close to 9.5s, reasonable speaking rate, non-clipping, clean speech density
            score = -abs(dur - 9.5) * 0.4 - abs(cps - 6.5) * 0.5 + min(rms, 0.15) * 15.0 - (2.0 if peak > 0.95 else 0.0)
            if best_cand is None or score > best_cand["score"]:
                best_cand = {
                    "score": score,
                    "start_s": start_s,
                    "end_s": end_s,
                    "dur_s": dur,
                    "text": text,
                }

    if best_cand is None:
        # Fallback: first 10s
        best_cand = {"start_s": 5.0, "end_s": 15.0, "dur_s": 10.0, "text": res_asr.get("text", "").strip()[:80]}

    # Carve anchor, normalize to -20 LUFS, and re-transcribe exact cropped anchor for tight alignment
    s0 = max(0, int((best_cand["start_s"] - 0.05) * 48000))
    s1 = min(len(voc_48k), int((best_cand["end_s"] + 0.05) * 48000))
    anchor_raw = voc_48k[s0:s1]
    meter = pyln.Meter(48000)
    loud = meter.integrated_loudness(anchor_raw.astype(np.float64))
    if np.isfinite(loud) and loud > -60.0:
        anchor_norm = anchor_raw * (10.0 ** (max(-12.0, min(12.0, -20.0 - loud)) / 20.0))
    else:
        anchor_norm = anchor_raw.copy()
    mx = float(np.max(np.abs(anchor_norm)))
    if mx > 0.85:
        anchor_norm = anchor_norm * (0.85 / mx)
    anchor_norm = anchor_norm.astype(np.float32)

    anchor_16k = resample_poly(anchor_norm, 1, 3).astype(np.float32)
    anchor_text = asr(
        {"raw": anchor_16k, "sampling_rate": 16000},
        generate_kwargs={"language": "japanese", "task": "transcribe"},
    )["text"].strip()

    anchor_path = work / "marine_anchor_clean.wav"
    sf.write(str(anchor_path), anchor_norm, 48000, subtype="PCM_16")
    print(f"    Selected anchor [{best_cand['start_s']:.2f}s..{best_cand['end_s']:.2f}s, {len(anchor_norm)/48000:.2f}s]: {anchor_text}", flush=True)

    # Free Whisper GPU memory while running dots.tts (move to CPU, bring back for back-transcription)
    w_model.to("cpu")
    torch.cuda.empty_cache()

    # 3. Run zero-shot dots.tts-soar on all 6 Japanese prompts
    soar_dir = Path("/vol_tgr/pretrained/dots.tts-soar")
    print(f"[3/4] Loading stock dots.tts-soar from {soar_dir} ...", flush=True)
    runtime = DotsTtsRuntime.from_pretrained(
        str(soar_dir),
        precision="bfloat16",
        optimize=False,
        max_generate_length=500,
    )
    xvec_extractor = runtime.model.xvector_extractor

    with torch.inference_mode():
        a_t = torch.from_numpy(anchor_norm).to("cuda")
        anchor_f0 = _estimate_f0_hz(a_t)
        anchor_emb = xvec_extractor(a_t.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
        anchor_emb /= np.linalg.norm(anchor_emb) + 1e-12

    gen_wavs: dict[str, bytes] = {}
    results = []
    for item in TEST_PROMPTS:
        pid = item["id"]
        txt = item["text"]
        t_gen = time.time()
        seed_everything(42)
        out = runtime.generate(
            text=txt,
            prompt_audio_path=str(anchor_path),
            prompt_text=anchor_text,
            language="JA",
            normalize_text=False,
            num_steps=10,
            guidance_scale=1.15,
            speaker_scale=1.5,
        )
        wav = out["audio"].detach().cpu().float().numpy().reshape(-1)
        sr = int(out.get("sample_rate", 48000))
        with torch.inference_mode():
            wt = torch.from_numpy(wav).to("cuda")
            f0 = _estimate_f0_hz(wt)
            emb = xvec_extractor(wt.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
            emb /= np.linalg.norm(emb) + 1e-12
        sim = float(np.dot(emb, anchor_emb))
        buf = io.BytesIO()
        sf.write(buf, wav, sr, format="WAV", subtype="PCM_16")
        gen_wavs[pid] = buf.getvalue()
        dur_s = len(wav) / sr
        print(f"    [{pid}] {dur_s:.2f}s | CAM++ sim={sim:.3f} | F0={f0:.1f} Hz ({time.time()-t_gen:.1f}s)", flush=True)
        results.append(
            {
                "id": pid,
                "label": item["label"],
                "target_text": txt,
                "duration_s": round(dur_s, 2),
                "campp_sim": round(sim, 4),
                "f0_med_hz": round(f0, 1),
            }
        )

    # 4. Back-transcribe generated clips with Whisper-large-v3 to check kanji/reading accuracy
    print("[4/4] Back-transcribing generated clips with Whisper-large-v3 ...", flush=True)
    del runtime
    torch.cuda.empty_cache()
    w_model.to("cuda")
    for r in results:
        wav, sr = sf.read(io.BytesIO(gen_wavs[r["id"]]), dtype="float32")
        wav_16k = resample_poly(wav, 1, 3).astype(np.float32) if sr == 48000 else wav
        hyp = asr(
            {"raw": wav_16k, "sampling_rate": 16000},
            generate_kwargs={"language": "japanese", "task": "transcribe"},
        )["text"].strip()
        r["whisper_ja"] = hyp
        print(f"    [{r['id']}] TGT: {r['target_text']}", flush=True)
        print(f"    [{r['id']}] ASR: {hyp}", flush=True)

    # Also save anchor & raw slice comparison
    raw_anchor_wav = sf.read(str(in_wav), dtype="float32")[0][s0:s1]
    raw_buf = io.BytesIO()
    sf.write(raw_buf, raw_anchor_wav, 48000, format="WAV", subtype="PCM_16")

    return {
        "anchor_start_s": round(best_cand["start_s"], 2),
        "anchor_end_s": round(best_cand["end_s"], 2),
        "anchor_dur_s": round(len(anchor_norm) / 48000, 2),
        "anchor_f0_hz": round(anchor_f0, 1),
        "anchor_text": anchor_text,
        "anchor_clean_wav": anchor_path.read_bytes(),
        "anchor_raw_wav": raw_buf.getvalue(),
        "clips": gen_wavs,
        "results": results,
        "elapsed_s": round(time.time() - t0, 1),
    }


@app.local_entrypoint()
def main():
    slice_path = SCRIPT_DIR / "audition_slice_90s.wav"
    assert slice_path.is_file(), f"Missing {slice_path}"
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    print(f"Uploading {slice_path.name} ({slice_path.stat().st_size / 1e6:.1f} MB) to Modal ...", flush=True)
    res = run_zero_shot_audition.remote(slice_path.read_bytes())

    (OUT_DIR / "marine_anchor_clean.wav").write_bytes(res["anchor_clean_wav"])
    (OUT_DIR / "marine_anchor_raw.wav").write_bytes(res["anchor_raw_wav"])
    for pid, wav_bytes in res["clips"].items():
        (OUT_DIR / f"{pid}.wav").write_bytes(wav_bytes)

    summary = {k: v for k, v in res.items() if k not in ("anchor_clean_wav", "anchor_raw_wav", "clips")}
    (OUT_DIR / "audition_summary.json").write_text(json.dumps(summary, indent=2, ensure_ascii=False), encoding="utf-8")
    print("\n================ ZERO-SHOT MARINE AUDITION SUMMARY ================")
    print(json.dumps(summary, indent=2, ensure_ascii=False))
