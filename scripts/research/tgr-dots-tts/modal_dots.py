"""Stages 1C, 2, 2B, and 3 on Modal (mreevewi):
  - Stage 1C: CAM++ narrator-centroid filtering + F0/EQ audit + -20 LUFS normalization + train/val split
  - Stage 2:  dots.tts-soar full bf16 SFT on 4x H100 (Accelerate DDP)
  - Stage 2B: Multi-chunk audiobook consistency eval (static anchor vs hybrid rolling-tail vs no-prompt)
  - Stage 3:  MeanFlow distillation (train_dots_tts_meanflow.py) -> 4-step dots.tts-mf TGR + HF upload

Usage:
  modal run modal_dots.py --stage filter
  modal run modal_dots.py --stage eval --model-path /vol/pretrained/dots.tts-soar --tag baseline_soar
  modal run modal_dots.py --stage train --run-name tgr_soar_v1 --max-steps 1250
  modal run modal_dots.py --stage eval --model-path /vol/runs/tgr_soar_v1/checkpoint_000750/model --tag soar_v1_750
  modal run modal_dots.py --stage distill --teacher-path /vol/runs/tgr_soar_v1/checkpoint_000750/model --run-name tgr_mf_v1
  modal run modal_dots.py --stage push-hf --model-path /vol/runs/tgr_mf_v1/final/model --repo-id macklinrw/dots-tts-tgr-mf-v1
"""

from __future__ import annotations

import json
import math
import os
import re
import shutil
import subprocess
import time
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent

app = modal.App("tgr-dots-train")
vol = modal.Volume.from_name("tts-tgr", create_if_missing=True)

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
        # Enable set_cfg_droprate in upstream scripts/train_dots_tts.py so YAML cfg_droprate/xvec_drop_rate apply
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


def _ensure_soar_pretrained() -> Path:
    from huggingface_hub import snapshot_download

    dst = VOL_ROOT / "pretrained" / "dots.tts-soar"
    if (dst / "model.safetensors").is_file() and (dst / "speaker_encoder.safetensors").is_file():
        return dst
    dst.mkdir(parents=True, exist_ok=True)
    print("Downloading dots-studio/dots.tts-soar to Modal Volume ...")
    snapshot_download(
        repo_id="dots-studio/dots.tts-soar",
        local_dir=str(dst),
        token=os.getenv("HF_TOKEN"),
    )
    vol.commit()
    return dst


def _estimate_f0_stats_gpu(wav_48k_t, sr: int = 48000) -> tuple[float, float]:
    """Sub-millisecond vectorized CUDA FFT-autocorrelation F0 median and IQR (Hz)."""
    import torch

    # Stride-3 decimation to 16 kHz (or direct if already 16 kHz)
    x = wav_48k_t[::3] if sr == 48000 else wav_48k_t
    if x.numel() < 1024:
        return 0.0, 0.0
    frames = x.unfold(0, 1024, 512)  # (F, 1024)
    rms_t = torch.sqrt((frames * frames).mean(dim=1) + 1e-12)
    spec = torch.fft.rfft(frames, n=2048, dim=1)
    acf = torch.fft.irfft(spec.real * spec.real + spec.imag * spec.imag, n=2048, dim=1)
    lag_lo, lag_hi = int(16000 / 360), int(16000 / 60)  # 44..266
    ac_norm = acf[:, lag_lo:lag_hi] / (acf[:, :1] + 1e-12)
    peak_val, peak_idx = ac_norm.max(dim=1)
    f0 = 16000.0 / (peak_idx.float() + lag_lo)
    thresh = torch.quantile(rms_t, 0.35)
    mask = (rms_t > thresh) & (peak_val > 0.35) & (f0 > 65.0) & (f0 < 340.0)
    voiced = f0[mask]
    if voiced.numel() < 10:
        return 0.0, 0.0
    q = torch.quantile(voiced, torch.tensor([0.25, 0.5, 0.75], device=voiced.device))
    return float(q[1].item()), float((q[2] - q[0]).item())


def _fast_spectral_centroid_gpu(wav_t, sr: int = 48000, n_fft: int = 4096) -> float:
    """Sub-millisecond CUDA framed spectral centroid."""
    import torch

    n_frames = wav_t.numel() // n_fft
    if n_frames <= 0:
        padded = torch.zeros(n_fft, device=wav_t.device, dtype=torch.float32)
        padded[: wav_t.numel()] = wav_t
        frames = padded.unsqueeze(0)
    else:
        frames = wav_t[: n_frames * n_fft].view(n_frames, n_fft)
    win = torch.hann_window(n_fft, device=wav_t.device, dtype=torch.float32)
    spec = torch.fft.rfft(frames * win, dim=1)
    power = (spec.real * spec.real + spec.imag * spec.imag).mean(dim=0)
    freqs = torch.fft.rfftfreq(n_fft, d=1.0 / sr, device=wav_t.device)
    return float((torch.sum(freqs * power) / (torch.sum(power) + 1e-12)).item())


def _estimate_f0_stats(wav_16k, sr: int = 16000) -> tuple[float, float]:
    """GPU-accelerated F0 median and IQR wrapper (compatible with numpy 16 kHz input)."""
    import torch

    dev = "cuda" if torch.cuda.is_available() else "cpu"
    x = torch.from_numpy(wav_16k).float().to(dev)
    return _estimate_f0_stats_gpu(x, sr=sr)


def _normalize_lufs(wav, sr: int = 48000, target_lufs: float = -20.0, peak_limit_db: float = -1.5):
    import numpy as np
    import pyloudnorm as pyln

    meter = pyln.Meter(sr)
    loudness = meter.integrated_loudness(wav.astype(np.float64))
    if math.isfinite(loudness) and loudness > -60.0:
        gain_db = target_lufs - loudness
        gain_db = max(-12.0, min(12.0, gain_db))
        out = wav * (10.0 ** (gain_db / 20.0))
    else:
        out = wav.copy()
    peak_lin = 10.0 ** (peak_limit_db / 20.0)
    mx = float(np.max(np.abs(out)))
    if mx > peak_lin:
        out = out * (peak_lin / mx)
    return out.astype(np.float32)


@app.function(
    image=dots_image,
    gpu=["L40S", "A100-80GB", "H100", "A10G"],
    cpu=8,
    memory=32768,
    timeout=3600,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def filter_and_build_dataset(
    min_sim_floor: float = 0.72,
    narr_percentile_cut: float = 15.0,
    f0_lo_offset: float = 35.0,
    f0_hi_offset: float = 45.0,
    max_wer: float = 0.06,
    add_concat_pairs: bool = True,
) -> dict:
    """Stage 1C: CAM++ narrator-centroid + F0 filtering, -20 LUFS normalization, train/val split."""
    import numpy as np
    import soundfile as sf
    import torch
    from scipy.signal import resample_poly

    from dots_tts.models.dots_tts.model import DotsTtsModel

    t0 = time.time()
    soar_dir = _ensure_soar_pretrained()
    print(f"Loading DotsTtsModel (for frozen CAM++ xvector_extractor) from {soar_dir} ...")
    model = DotsTtsModel.from_pretrained(soar_dir)
    xvec_extractor = model.xvector_extractor.to("cuda").eval()
    del model.core, model.vocoder
    torch.cuda.empty_cache()

    # Load all Stage 1B records
    ch_dir = VOL_ROOT / "curated" / "stage1b" / "chapters"
    records = []
    for jp in sorted(ch_dir.glob("*.jsonl")):
        with jp.open("r", encoding="utf-8") as f:
            for line in f:
                if line.strip():
                    records.append(json.loads(line))
    print(f"Loaded {len(records):,} Stage 1B clips across {len(list(ch_dir.glob('*.jsonl')))} chapters")

    # Extract CAM++ x-vectors + GPU F0 + GPU spectral centroid with 8-thread I/O prefetch
    from concurrent.futures import ThreadPoolExecutor

    def _read_wav(audio_path: str):
        wav, sr = sf.read(audio_path, dtype="float32")
        if wav.ndim > 1:
            wav = wav.mean(axis=1)
        return wav, sr

    embs = []
    f0_meds = []
    f0_iqrs = []
    centroids = []

    print(f"Starting GPU-accelerated CAM++ + F0 + spectral centroid across {len(records):,} clips ...", flush=True)
    chunk_size = 128
    with ThreadPoolExecutor(max_workers=8) as pool:
        for base in range(0, len(records), chunk_size):
            batch_recs = records[base : base + chunk_size]
            loaded = list(pool.map(_read_wav, [r["audio"] for r in batch_recs]))
            for offset, (wav, sr) in enumerate(loaded):
                wav_1d = torch.from_numpy(wav).to("cuda", non_blocking=True)
                with torch.inference_mode():
                    emb = xvec_extractor(wav_1d.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
                    f0_m, f0_i = _estimate_f0_stats_gpu(wav_1d, sr=sr)
                    cent = _fast_spectral_centroid_gpu(wav_1d, sr=sr)
                emb = emb / (np.linalg.norm(emb) + 1e-12)
                embs.append(emb)
                f0_meds.append(f0_m)
                f0_iqrs.append(f0_i)
                centroids.append(cent)
                done_n = base + offset + 1
                if done_n % 500 == 0 or done_n == len(records):
                    print(f"  embedded {done_n}/{len(records)} clips ({time.time() - t0:.1f}s)", flush=True)

    embs_arr = np.stack(embs, axis=0)
    f0_arr = np.array(f0_meds)
    f0_iqr_arr = np.array(f0_iqrs)
    cent_arr = np.array(centroids)
    has_quote = np.array([bool(r["has_quote"]) for r in records])
    books = np.array([r["book"] for r in records])

    # Compute Pure Narration Centroids (zero-quote clips only!)
    narr_mask = ~has_quote
    c_all = embs_arr[narr_mask].mean(axis=0)
    c_all /= np.linalg.norm(c_all) + 1e-12

    book_centroids = {}
    for b in ("drumindor", "tower_of_silence"):
        bm = narr_mask & (books == b)
        if bm.any():
            cb = embs_arr[bm].mean(axis=0)
            cb /= np.linalg.norm(cb) + 1e-12
            book_centroids[b] = cb

    cross_book_cos = (
        float(np.dot(book_centroids["drumindor"], book_centroids["tower_of_silence"]))
        if len(book_centroids) == 2
        else 1.0
    )
    print(f"\n=== CROSS-BOOK CAM++ NARRATOR CENTROID SIMILARITY (Drumindor vs Tower of Silence): {cross_book_cos:.4f} ===")

    sims = embs_arr @ c_all
    valid_narr_f0 = f0_arr[narr_mask & (f0_arr > 0)]
    f0_narr_med = float(np.median(valid_narr_f0))
    f0_narr_p10 = float(np.percentile(valid_narr_f0, 10))
    f0_narr_p90 = float(np.percentile(valid_narr_f0, 90))

    sim_narr = sims[narr_mask]
    sim_dial = sims[~narr_mask]
    sim_thresh = max(min_sim_floor, float(np.percentile(sim_narr, narr_percentile_cut)))
    f0_lo = f0_narr_med - f0_lo_offset
    f0_hi = f0_narr_med + f0_hi_offset

    print(f"Pure narration CAM++ sim quantiles: p5={np.percentile(sim_narr,5):.3f} p10={np.percentile(sim_narr,10):.3f} p15={np.percentile(sim_narr,15):.3f} p50={np.median(sim_narr):.3f} p90={np.percentile(sim_narr,90):.3f}")
    if len(sim_dial):
        print(f"Dialogue clips CAM++ sim quantiles: p5={np.percentile(sim_dial,5):.3f} p10={np.percentile(sim_dial,10):.3f} p25={np.percentile(sim_dial,25):.3f} p50={np.median(sim_dial):.3f} p90={np.percentile(sim_dial,90):.3f}")
    print(f"Pure narration F0 (Hz): p10={f0_narr_p10:.1f} med={f0_narr_med:.1f} p90={f0_narr_p90:.1f} -> keep band [{f0_lo:.1f}, {f0_hi:.1f}]")
    print(f"Selected CAM++ similarity threshold: {sim_thresh:.3f}")
    for b in ("drumindor", "tower_of_silence"):
        bm = books == b
        if bm.any():
            print(f"  {b:18s}: n={bm.sum():4d} | sim med={np.median(sims[bm]):.3f} | F0 med={np.median(f0_arr[bm & (f0_arr>0)]):.1f} Hz | cent med={np.median(cent_arr[bm]):.0f} Hz")

    # Select held-out validation chapters (1 mid chapter per book, strictly unseen during training)
    val_chapters = set()
    for b in ("drumindor", "tower_of_silence"):
        b_chs = sorted(set(r["chapter_key"] for r in records if r["book"] == b))
        if len(b_chs) >= 5:
            val_chapters.add(b_chs[len(b_chs) // 2])
    print(f"Held-out validation chapters: {sorted(val_chapters)}")

    # Build final -20 LUFS normalized 48 kHz dataset
    ds_root = VOL_ROOT / "dataset"
    wav_out_dir = ds_root / "wavs"
    wav_out_dir.mkdir(parents=True, exist_ok=True)
    anchor_dir = ds_root / "anchors"
    anchor_dir.mkdir(parents=True, exist_ok=True)

    kept_train = []
    kept_val = []
    reject_counts = {"sim": 0, "f0": 0, "wer": 0}
    anchor_candidates = []
    to_normalize = []

    for idx, rec in enumerate(records):
        sim = float(sims[idx])
        f0_m = float(f0_arr[idx])
        f0_i = float(f0_iqr_arr[idx])
        cent = float(cent_arr[idx])
        wer = float(rec["granite_wer"])

        rec["campp_sim"] = round(sim, 4)
        rec["f0_med_hz"] = round(f0_m, 1)
        rec["f0_iqr_hz"] = round(f0_i, 1)
        rec["spectral_cent_hz"] = round(cent, 1)

        if wer > max_wer:
            reject_counts["wer"] += 1
            continue
        if sim < sim_thresh:
            reject_counts["sim"] += 1
            continue
        if f0_m <= 0 or f0_m < f0_lo or f0_m > f0_hi:
            reject_counts["f0"] += 1
            continue

        out_wav = wav_out_dir / f"{rec['fid']}.wav"
        to_normalize.append((rec["audio"], str(out_wav)))
        rec["audio"] = str(out_wav)

        if rec["chapter_key"] in val_chapters:
            kept_val.append(rec)
        else:
            kept_train.append(rec)
            # Master narrator anchor candidate: pure narration, 9-13s, zero WER, highest CAM++ sim
            if (not rec["has_quote"]) and 9.0 <= rec["duration_s"] <= 13.0 and wer <= 0.01:
                anchor_candidates.append((sim, rec))

    print(f"Normalizing {len(to_normalize):,} kept clips to -20 LUFS across 8 workers ...", flush=True)

    def _norm_one(pair: tuple[str, str]):
        src_p, dst_p = pair
        wav, sr = sf.read(src_p, dtype="float32")
        if wav.ndim > 1:
            wav = wav.mean(axis=1)
        wav_norm = _normalize_lufs(wav, sr=48000, target_lufs=-20.0, peak_limit_db=-1.5)
        sf.write(dst_p, wav_norm, 48000, subtype="PCM_16")

    with ThreadPoolExecutor(max_workers=8) as pool:
        for i_done, _ in enumerate(pool.map(_norm_one, to_normalize), 1):
            if i_done % 500 == 0 or i_done == len(to_normalize):
                print(f"  normalized {i_done}/{len(to_normalize)} clips ({time.time() - t0:.1f}s)", flush=True)

    # Save top-5 Master Narrator Anchors (pick #1 as default master_anchor)
    anchor_candidates.sort(key=lambda x: -x[0])
    anchors_meta = []
    for rank, (sim, rec) in enumerate(anchor_candidates[:5]):
        dst_wav = anchor_dir / (f"master_anchor.wav" if rank == 0 else f"anchor_{rank:02d}.wav")
        shutil.copy2(rec["audio"], dst_wav)
        if rank == 0:
            (anchor_dir / "master_anchor.txt").write_text(rec["text"], encoding="utf-8")
        anchors_meta.append(
            {
                "rank": rank,
                "fid": rec["fid"],
                "book": rec["book"],
                "campp_sim": rec["campp_sim"],
                "duration_s": rec["duration_s"],
                "f0_med_hz": rec["f0_med_hz"],
                "text": rec["text"],
                "audio": str(dst_wav),
            }
        )
    (anchor_dir / "anchors.json").write_text(json.dumps(anchors_meta, indent=2))

    # Optional: build contiguous multi-paragraph pairs (up to 34s) from adjacent kept train clips
    # This teaches dots.tts long continuous audiobook flow & transitions without prosody resets!
    concat_records = []
    if add_concat_pairs:
        pair_dir = ds_root / "wavs_pairs"
        pair_dir.mkdir(parents=True, exist_ok=True)
        by_ch: dict[str, list[dict]] = {}
        for r in kept_train:
            by_ch.setdefault(r["chapter_key"], []).append(r)
        pair_jobs = []
        for ch_key, ch_recs in sorted(by_ch.items()):
            ch_recs.sort(key=lambda x: x["start_s"])
            k = 0
            while k + 1 < len(ch_recs):
                a, b = ch_recs[k], ch_recs[k + 1]
                gap_s = b["start_s"] - a["end_s"]
                tot_s = a["duration_s"] + b["duration_s"] + max(0.0, gap_s)
                # Only concatenate genuinely contiguous clips (next sentence immediately follows, total <= 34s)
                if 0.0 <= gap_s <= 1.2 and b["sent_ids"][0] == a["sent_ids"][-1] + 1 and tot_s <= 34.0:
                    pfid = f"pair_{a['fid']}_{b['fid'].split('_')[-1]}"
                    p_path = pair_dir / f"{pfid}.wav"
                    pair_jobs.append((a, b, gap_s, pfid, p_path))
                    k += 2
                else:
                    k += 1

        print(f"Writing {len(pair_jobs):,} contiguous long-flow pairs across 8 workers ...", flush=True)

        def _make_pair(job):
            a, b, gap_s, pfid, p_path = job
            wa, _ = sf.read(a["audio"], dtype="float32")
            wb, _ = sf.read(b["audio"], dtype="float32")
            pause = np.zeros(int(round(max(0.25, min(0.65, gap_s)) * 48000)), dtype=np.float32)
            w_pair = np.concatenate([wa, pause, wb])
            sf.write(str(p_path), w_pair, 48000, subtype="PCM_16")
            return {
                "fid": pfid,
                "audio": str(p_path),
                "text": a["text"] + " " + b["text"],
                "duration_s": round(len(w_pair) / 48000.0, 3),
                "book": a["book"],
            }

        with ThreadPoolExecutor(max_workers=8) as pool:
            concat_records = list(pool.map(_make_pair, pair_jobs))

    # Write dots.tts JSONL manifests (fid, audio, text)
    def write_manifest(path: Path, recs: list[dict]):
        with path.open("w", encoding="utf-8") as f:
            for r in recs:
                f.write(
                    json.dumps(
                        {"fid": r["fid"], "audio": r["audio"], "text": r["text"]},
                        ensure_ascii=False,
                    )
                    + "\n"
                )

    write_manifest(ds_root / "train_single.jsonl", kept_train)
    write_manifest(ds_root / "train_pairs.jsonl", concat_records)
    write_manifest(ds_root / "val.jsonl", kept_val)
    (ds_root / "train_meta.jsonl").write_text(
        "\n".join(json.dumps(r, ensure_ascii=False) for r in kept_train) + "\n",
        encoding="utf-8",
    )
    (ds_root / "val_meta.jsonl").write_text(
        "\n".join(json.dumps(r, ensure_ascii=False) for r in kept_val) + "\n",
        encoding="utf-8",
    )

    # Save contiguous multi-chunk eval passages from held-out chapters (12 consecutive chunks per book)
    eval_passages = {}
    for ch_key in sorted(val_chapters):
        ch_recs = sorted([r for r in kept_val if r["chapter_key"] == ch_key], key=lambda x: x["start_s"])
        eval_passages[ch_key] = [
            {"fid": r["fid"], "text": r["text"], "duration_s": r["duration_s"], "gt_audio": r["audio"]}
            for r in ch_recs[:12]
        ]
    (ds_root / "eval_passages.json").write_text(json.dumps(eval_passages, indent=2, ensure_ascii=False))

    train_hrs = sum(r["duration_s"] for r in kept_train) / 3600.0
    val_hrs = sum(r["duration_s"] for r in kept_val) / 3600.0
    pair_hrs = sum(r["duration_s"] for r in concat_records) / 3600.0

    report = {
        "total_stage1b_clips": len(records),
        "cross_book_campp_cos": round(cross_book_cos, 4),
        "f0_narr_med_hz": round(f0_narr_med, 1),
        "f0_keep_band_hz": [round(f0_lo, 1), round(f0_hi, 1)],
        "sim_thresh": round(sim_thresh, 4),
        "reject_counts": reject_counts,
        "kept_train_clips": len(kept_train),
        "kept_train_hrs": round(train_hrs, 2),
        "kept_val_clips": len(kept_val),
        "kept_val_hrs": round(val_hrs, 2),
        "concat_pair_clips": len(concat_records),
        "concat_pair_hrs": round(pair_hrs, 2),
        "by_book_train": {
            b: {
                "clips": sum(1 for r in kept_train if r["book"] == b),
                "hrs": round(sum(r["duration_s"] for r in kept_train if r["book"] == b) / 3600.0, 2),
            }
            for b in ("drumindor", "tower_of_silence")
        },
        "val_chapters": sorted(val_chapters),
        "master_anchor": anchors_meta[0] if anchors_meta else None,
        "elapsed_s": round(time.time() - t0, 1),
    }
    (ds_root / "filter_report.json").write_text(json.dumps(report, indent=2))
    vol.commit()
    print("\n================ STAGE 1C FILTER REPORT ================")
    print(json.dumps(report, indent=2))
    return report


@app.function(
    image=dots_image,
    gpu=["L40S", "A100-80GB", "H100", "H200", "B200"],
    cpu=8,
    memory=32768,
    timeout=3600,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def filter_and_build_dataset_v2(
    narr_min_sim: float = 0.80,
    narr_f0_lo: float = 95.0,
    narr_f0_hi: float = 180.0,
    dial_min_sim: float = 0.60,
    dial_f0_lo: float = 78.0,
    dial_f0_hi: float = 275.0,
    max_wer: float = 0.05,
    add_concat_pairs: bool = True,
) -> dict:
    """Stage 1C V2: Context-aware filter preserving strict narrator lock + Tim's female/character dialogue range."""
    from concurrent.futures import ThreadPoolExecutor

    import numpy as np
    import soundfile as sf
    import torch

    from dots_tts.models.dots_tts.model import DotsTtsModel

    t0 = time.time()
    soar_dir = _ensure_soar_pretrained()

    # Load all Stage 1B records
    ch_dir = VOL_ROOT / "curated" / "stage1b" / "chapters"
    records = []
    for jp in sorted(ch_dir.glob("*.jsonl")):
        with jp.open("r", encoding="utf-8") as f:
            for line in f:
                if line.strip():
                    records.append(json.loads(line))
    print(f"[V2] Loaded {len(records):,} Stage 1B clips across {len(list(ch_dir.glob('*.jsonl')))} chapters", flush=True)

    # Reuse already-computed CAM++/F0 features from V1 train_meta + val_meta so we only embed the missing clips!
    v1_root = VOL_ROOT / "dataset"
    cached_meta: dict[str, dict] = {}
    for mf in (v1_root / "train_meta.jsonl", v1_root / "val_meta.jsonl"):
        if mf.is_file():
            for line in mf.read_text(encoding="utf-8").splitlines():
                if line.strip():
                    r = json.loads(line)
                    cached_meta[r["fid"]] = r
    print(f"[V2] Reusing cached CAM++/F0 features for {len(cached_meta):,} clips from V1", flush=True)

    # Embed missing clips (only ~2,263 clips!) using Master Anchor / pure-narration centroid
    need_embed = [r for r in records if r["fid"] not in cached_meta]
    print(f"[V2] Embedding {len(need_embed):,} previously-filtered clips on GPU ...", flush=True)

    model = DotsTtsModel.from_pretrained(soar_dir)
    xvec_extractor = model.xvector_extractor.to("cuda").eval()
    del model.core, model.vocoder
    torch.cuda.empty_cache()

    # Reconstruct pure-narration centroid cleanly from a 300-clip zero-quote sample of V1 kept narration
    narr_sample_paths = [
        r["audio"] for r in cached_meta.values() if not r.get("has_quote")
    ][:300]

    def _read_wav(p: str):
        w, sr = sf.read(p, dtype="float32")
        if w.ndim > 1:
            w = w.mean(axis=1)
        return w, sr

    narr_embs = []
    with ThreadPoolExecutor(max_workers=8) as pool:
        for wav, _ in pool.map(_read_wav, narr_sample_paths):
            wt = torch.from_numpy(wav).to("cuda", non_blocking=True)
            with torch.inference_mode():
                e = xvec_extractor(wt.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
            narr_embs.append(e / (np.linalg.norm(e) + 1e-12))
    c_narr = np.stack(narr_embs, axis=0).mean(axis=0)
    c_narr /= np.linalg.norm(c_narr) + 1e-12
    print(f"[V2] Rebuilt pure-narration centroid from {len(narr_embs)} zero-quote clips ({time.time() - t0:.1f}s)", flush=True)

    computed_meta: dict[str, dict] = {}
    with ThreadPoolExecutor(max_workers=8) as pool:
        for base in range(0, len(need_embed), 128):
            batch = need_embed[base : base + 128]
            loaded = list(pool.map(_read_wav, [r["audio"] for r in batch]))
            for offset, (wav, sr) in enumerate(loaded):
                rec = batch[offset]
                wt = torch.from_numpy(wav).to("cuda", non_blocking=True)
                with torch.inference_mode():
                    e = xvec_extractor(wt.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
                    f0_m, f0_i = _estimate_f0_stats_gpu(wt, sr=sr)
                    cent = _fast_spectral_centroid_gpu(wt, sr=sr)
                e /= np.linalg.norm(e) + 1e-12
                sim = float(np.dot(e, c_narr))
                computed_meta[rec["fid"]] = {
                    "campp_sim": round(sim, 4),
                    "f0_med_hz": round(f0_m, 1),
                    "f0_iqr_hz": round(f0_i, 1),
                    "spectral_cent_hz": round(cent, 1),
                }
                done = base + offset + 1
                if done % 500 == 0 or done == len(need_embed):
                    print(f"  [V2] embedded {done}/{len(need_embed)} clips ({time.time() - t0:.1f}s)", flush=True)

    # Same held-out validation chapters as V1 for apples-to-apples comparison
    val_chapters = {"drumindor_ch21", "tower_of_silence_ch24"}
    ds_root = VOL_ROOT / "dataset_v2"
    wav_out_dir = ds_root / "wavs"
    wav_out_dir.mkdir(parents=True, exist_ok=True)
    v1_wav_dir = v1_root / "wavs"

    kept_train = []
    kept_val = []
    to_normalize = []
    stats = {
        "kept_narr": 0,
        "kept_dial": 0,
        "kept_high_pitch_dial_ge165hz": 0,
        "rej_wer": 0,
        "rej_narr_sim": 0,
        "rej_narr_f0": 0,
        "rej_dial_sim": 0,
        "rej_dial_f0": 0,
    }

    for rec in records:
        fid = rec["fid"]
        feat = cached_meta.get(fid) or computed_meta[fid]
        sim = float(feat["campp_sim"])
        f0_m = float(feat["f0_med_hz"])
        wer = float(rec["granite_wer"])
        is_dial = bool(rec.get("has_quote"))

        rec_out = dict(rec)
        rec_out["campp_sim"] = round(sim, 4)
        rec_out["f0_med_hz"] = round(f0_m, 1)
        rec_out["f0_iqr_hz"] = round(float(feat.get("f0_iqr_hz", 0.0)), 1)
        rec_out["spectral_cent_hz"] = round(float(feat.get("spectral_cent_hz", 0.0)), 1)

        if wer > max_wer:
            stats["rej_wer"] += 1
            continue
        if is_dial:
            if sim < dial_min_sim:
                stats["rej_dial_sim"] += 1
                continue
            if f0_m <= 0 or f0_m < dial_f0_lo or f0_m > dial_f0_hi:
                stats["rej_dial_f0"] += 1
                continue
            stats["kept_dial"] += 1
            if f0_m >= 165.0:
                stats["kept_high_pitch_dial_ge165hz"] += 1
        else:
            if sim < narr_min_sim:
                stats["rej_narr_sim"] += 1
                continue
            if f0_m <= 0 or f0_m < narr_f0_lo or f0_m > narr_f0_hi:
                stats["rej_narr_f0"] += 1
                continue
            stats["kept_narr"] += 1

        # Reuse V1 -20 LUFS WAV directly if it already exists, otherwise normalize to ds_root/wavs
        v1_wav = v1_wav_dir / f"{fid}.wav"
        if v1_wav.is_file():
            rec_out["audio"] = str(v1_wav)
        else:
            out_wav = wav_out_dir / f"{fid}.wav"
            to_normalize.append((rec["audio"], str(out_wav)))
            rec_out["audio"] = str(out_wav)

        if rec_out["chapter_key"] in val_chapters:
            kept_val.append(rec_out)
        else:
            kept_train.append(rec_out)

    print(f"[V2] Normalizing {len(to_normalize):,} newly-restored dialogue/narration clips to -20 LUFS ...", flush=True)

    def _norm_one(pair: tuple[str, str]):
        src_p, dst_p = pair
        wav, _ = sf.read(src_p, dtype="float32")
        if wav.ndim > 1:
            wav = wav.mean(axis=1)
        wav_norm = _normalize_lufs(wav, sr=48000, target_lufs=-20.0, peak_limit_db=-1.5)
        sf.write(dst_p, wav_norm, 48000, subtype="PCM_16")

    if to_normalize:
        with ThreadPoolExecutor(max_workers=8) as pool:
            for i_done, _ in enumerate(pool.map(_norm_one, to_normalize), 1):
                if i_done % 500 == 0 or i_done == len(to_normalize):
                    print(f"  [V2] normalized {i_done}/{len(to_normalize)} clips ({time.time() - t0:.1f}s)", flush=True)

    # Build contiguous multi-paragraph pairs (up to 34s) across the expanded V2 train set
    concat_records = []
    if add_concat_pairs:
        pair_dir = ds_root / "wavs_pairs"
        pair_dir.mkdir(parents=True, exist_ok=True)
        by_ch: dict[str, list[dict]] = {}
        for r in kept_train:
            by_ch.setdefault(r["chapter_key"], []).append(r)
        pair_jobs = []
        for _, ch_recs in sorted(by_ch.items()):
            ch_recs.sort(key=lambda x: x["start_s"])
            k = 0
            while k + 1 < len(ch_recs):
                a, b = ch_recs[k], ch_recs[k + 1]
                gap_s = b["start_s"] - a["end_s"]
                tot_s = a["duration_s"] + b["duration_s"] + max(0.0, gap_s)
                if 0.0 <= gap_s <= 1.2 and b["sent_ids"][0] == a["sent_ids"][-1] + 1 and tot_s <= 34.0:
                    pfid = f"pair_{a['fid']}_{b['fid'].split('_')[-1]}"
                    p_path = pair_dir / f"{pfid}.wav"
                    pair_jobs.append((a, b, gap_s, pfid, p_path))
                    k += 2
                else:
                    k += 1

        print(f"[V2] Writing {len(pair_jobs):,} contiguous long-flow pairs across 8 workers ...", flush=True)

        def _make_pair(job):
            a, b, gap_s, pfid, p_path = job
            wa, _ = sf.read(a["audio"], dtype="float32")
            wb, _ = sf.read(b["audio"], dtype="float32")
            pause = np.zeros(int(round(max(0.25, min(0.65, gap_s)) * 48000)), dtype=np.float32)
            w_pair = np.concatenate([wa, pause, wb])
            sf.write(str(p_path), w_pair, 48000, subtype="PCM_16")
            return {
                "fid": pfid,
                "audio": str(p_path),
                "text": a["text"] + " " + b["text"],
                "duration_s": round(len(w_pair) / 48000.0, 3),
                "book": a["book"],
            }

        with ThreadPoolExecutor(max_workers=8) as pool:
            concat_records = list(pool.map(_make_pair, pair_jobs))

    def write_manifest(path: Path, recs: list[dict]):
        with path.open("w", encoding="utf-8") as f:
            for r in recs:
                f.write(
                    json.dumps({"fid": r["fid"], "audio": r["audio"], "text": r["text"]}, ensure_ascii=False)
                    + "\n"
                )

    write_manifest(ds_root / "train_single.jsonl", kept_train)
    write_manifest(ds_root / "train_pairs.jsonl", concat_records)
    write_manifest(ds_root / "val.jsonl", kept_val)
    (ds_root / "train_meta.jsonl").write_text(
        "\n".join(json.dumps(r, ensure_ascii=False) for r in kept_train) + "\n",
        encoding="utf-8",
    )
    (ds_root / "val_meta.jsonl").write_text(
        "\n".join(json.dumps(r, ensure_ascii=False) for r in kept_val) + "\n",
        encoding="utf-8",
    )

    train_hrs = sum(r["duration_s"] for r in kept_train) / 3600.0
    val_hrs = sum(r["duration_s"] for r in kept_val) / 3600.0
    pair_hrs = sum(r["duration_s"] for r in concat_records) / 3600.0

    report = {
        "version": "v2_context_aware",
        "total_stage1b_clips": len(records),
        "kept_train_clips": len(kept_train),
        "kept_train_hrs": round(train_hrs, 2),
        "kept_val_clips": len(kept_val),
        "kept_val_hrs": round(val_hrs, 2),
        "concat_pair_clips": len(concat_records),
        "concat_pair_hrs": round(pair_hrs, 2),
        "stats": stats,
        "by_book_train": {
            b: {
                "clips": sum(1 for r in kept_train if r["book"] == b),
                "hrs": round(sum(r["duration_s"] for r in kept_train if r["book"] == b) / 3600.0, 2),
            }
            for b in ("drumindor", "tower_of_silence")
        },
        "elapsed_s": round(time.time() - t0, 1),
    }
    (ds_root / "filter_report.json").write_text(json.dumps(report, indent=2))
    vol.commit()
    print("\n================ STAGE 1C V2 FILTER REPORT ================", flush=True)
    print(json.dumps(report, indent=2), flush=True)
    return report


@app.function(
    image=dots_image,
    gpu="H100:4",
    cpu=16,
    memory=131072,
    timeout=14400,  # 4 hours max
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def train_soar_sft(
    run_name: str = "tgr_soar_v1",
    learning_rate: float = 1.0e-5,
    max_train_steps: int = 1250,
    save_interval: int = 250,
    eval_interval: int = 100,
    warmup_steps: int = 50,
    max_audio_seconds_in_batch: float = 55.0,
    grad_accum: int = 2,
    cfg_droprate: float = 0.15,
    xvec_drop_rate: float = 0.25,
    pair_weight: float = 0.35,
    init_from: str = "",
    seed: int = 42,
    dataset_dir: str = "/vol/dataset",
    llm_lr_mult: float = 1.0,
    freeze_embed_and_eos: bool = False,
) -> dict:
    """Stage 2: Full bf16 DDP fine-tuning of dots.tts-soar on 4x H100 (optional differential LLM LR)."""
    import yaml

    soar_dir = Path(init_from) if init_from else _ensure_soar_pretrained()
    ds_root = Path(dataset_dir)
    run_dir = VOL_ROOT / "runs" / run_name
    run_dir.mkdir(parents=True, exist_ok=True)

    sources = [
        {
            "name": "tgr_single_basic",
            "weight": 1.0,
            "pipeline": "basic",
            "adapter": {
                "class_name": "JsonlManifestSourceAdapter",
                "params": {
                    "manifest_path": str(ds_root / "train_single.jsonl"),
                    "shuffle": True,
                },
            },
        }
    ]
    pairs_manifest = ds_root / "train_pairs.jsonl"
    if pair_weight > 0 and pairs_manifest.is_file() and pairs_manifest.stat().st_size > 0:
        sources.append(
            {
                "name": "tgr_pairs_basic",
                "weight": float(pair_weight),
                "pipeline": "basic",
                "adapter": {
                    "class_name": "JsonlManifestSourceAdapter",
                    "params": {
                        "manifest_path": str(pairs_manifest),
                        "shuffle": True,
                    },
                },
            }
        )

    cfg = {
        "train_data": {
            "train_audio_sample_rate": 48000,
            "audio_samples_per_llm_token": 7680,
            "sources": sources,
            "num_tokens_per_epoch": 500000,
            "num_workers": 8,
            "pin_memory": True,
            "max_audio_seconds_in_batch": float(max_audio_seconds_in_batch),
            "max_text_tokens_in_batch": 2048,
            "max_samples_per_batch": None,
            "bucketing_pool_size": 128,
        },
        "val_data": {
            "train_audio_sample_rate": 48000,
            "audio_samples_per_llm_token": 7680,
            "sources": [
                {
                    "name": "tgr_val_basic",
                    "weight": 1.0,
                    "pipeline": "basic",
                    "adapter": {
                        "class_name": "JsonlManifestSourceAdapter",
                        "params": {
                            "manifest_path": str(ds_root / "val.jsonl"),
                            "shuffle": False,
                        },
                    },
                }
            ],
            "num_workers": 4,
            "pin_memory": True,
            "max_audio_seconds_in_batch": 45.0,
            "max_text_tokens_in_batch": 2048,
            "max_samples_per_batch": None,
            "bucketing_pool_size": 64,
        },
        "train": {
            "pretrained_model_path": str(soar_dir),
            "output_dir": str(run_dir),
            "seed": int(seed),
            "learning_rate": float(learning_rate),
            "cfg_droprate": float(cfg_droprate),
            "xvec_drop_rate": float(xvec_drop_rate),
            "weight_decay": 0.01,
            "warmup_steps": int(warmup_steps),
            "max_train_steps": int(max_train_steps),
            "gradient_accumulation_steps": int(grad_accum),
            "grad_clip_norm": 1.0,
            "save_interval": int(save_interval),
            "max_checkpoints_to_keep": 10,
            "log_interval": 10,
            "eval_interval": int(eval_interval),
            "max_eval_batches": None,
            "run_eval_on_start": True,
        },
        "loss": {
            "ce_weight": 1.0,
            "fm_weight": 1.0,
            "eos_weight": 1.0,
        },
    }

    cfg_path = run_dir / "train_config.yaml"
    cfg_path.write_text(yaml.safe_dump(cfg, sort_keys=False), encoding="utf-8")

    train_script = "/opt/dots.tts/scripts/train_dots_tts.py"
    if llm_lr_mult < 0.999 or freeze_embed_and_eos:
        wrapper_path = run_dir / "run_train_diff_lr.py"
        wrapper_code = f'''#!/usr/bin/env python3
"""Differential-LR wrapper for dots.tts SFT: protects LLM pronunciation & EOS stopping."""
import importlib.util
import os
import sys

spec = importlib.util.spec_from_file_location("orig_train_dots_tts", "/opt/dots.tts/scripts/train_dots_tts.py")
mod = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = mod
spec.loader.exec_module(mod)

LLM_LR_MULT = {float(llm_lr_mult)!r}
FREEZE_EMBED_AND_EOS = {bool(freeze_embed_and_eos)!r}
_loaded_model = None
_orig_from_pretrained = mod.dots_tts_model.DotsTtsModel.from_pretrained
_orig_adamw = mod.AdamW

def _wrapped_from_pretrained(*args, **kwargs):
    global _loaded_model
    m = _orig_from_pretrained(*args, **kwargs)
    frozen_n = 0
    frozen_names = []
    if FREEZE_EMBED_AND_EOS:
        for name, p in m.named_parameters():
            if any(
                tok in name
                for tok in (
                    "core.llm.embed_tokens",
                    "core.llm.model.embed_tokens",
                    "core.llm.lm_head",
                    "core.eos_proj",
                )
            ):
                p.requires_grad = False
                frozen_n += p.numel()
                frozen_names.append(name)
    if int(os.environ.get("RANK", "0")) == 0:
        print(
            f"[diff-lr] Froze embed_tokens/lm_head/eos_proj: {{frozen_n:,}} params ({{frozen_names}})",
            flush=True,
        )
    _loaded_model = m
    return m

def _wrapped_adamw(params, lr=1e-5, weight_decay=0.01, **kwargs):
    m = _loaded_model
    llm_params = []
    acoustic_params = []
    for name, p in m.named_parameters():
        if not p.requires_grad:
            continue
        if name.startswith("core.llm."):
            llm_params.append(p)
        else:
            acoustic_params.append(p)
    groups = []
    if acoustic_params:
        groups.append({{"params": acoustic_params, "lr": lr, "weight_decay": weight_decay}})
    if llm_params and LLM_LR_MULT > 0.0:
        groups.append({{"params": llm_params, "lr": lr * LLM_LR_MULT, "weight_decay": weight_decay}})
    elif llm_params:
        for p in llm_params:
            p.requires_grad = False
    if int(os.environ.get("RANK", "0")) == 0:
        ac_n = sum(p.numel() for p in acoustic_params)
        ll_n = sum(p.numel() for p in llm_params) if LLM_LR_MULT > 0.0 else 0
        print(
            f"[diff-lr] Acoustic/DiT group: {{ac_n:,}} params @ lr={{lr:.2e}} | "
            f"LLM group: {{ll_n:,}} params @ lr={{lr * LLM_LR_MULT:.2e}}",
            flush=True,
        )
    return _orig_adamw(groups, lr=lr, weight_decay=weight_decay, **kwargs)

mod.dots_tts_model.DotsTtsModel.from_pretrained = _wrapped_from_pretrained
mod.AdamW = _wrapped_adamw

if __name__ == "__main__":
    mod.main()
'''
        wrapper_path.write_text(wrapper_code, encoding="utf-8")
        train_script = str(wrapper_path)

    vol.commit()

    cmd = [
        "accelerate",
        "launch",
        "--num_processes",
        "4",
        "--mixed_precision",
        "bf16",
        train_script,
        "--config",
        str(cfg_path),
    ]
    print("Launching Stage 2 SFT:", " ".join(cmd))
    t0 = time.time()
    log_path = run_dir / "train_stdout.log"
    with log_path.open("a", encoding="utf-8") as logf:
        proc = subprocess.Popen(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            bufsize=1,
        )
        assert proc.stdout is not None
        for line in proc.stdout:
            print(line, end="", flush=True)
            logf.write(line)
            if any(tok in line for tok in ("Saved checkpoint", "checkpoint-", "Validation", "val_loss", "step=")):
                logf.flush()
            if "Saved checkpoint" in line or "checkpoint-" in line:
                try:
                    vol.commit()
                except Exception as exc:
                    print(f"[warn] intermediate vol.commit failed: {exc}", flush=True)
        rc = proc.wait()
    vol.commit()
    if rc != 0:
        raise RuntimeError(f"train_dots_tts.py exited with code {rc}")

    ckpts = sorted(str(p) for p in run_dir.glob("checkpoint-*") if p.is_dir())
    return {
        "run_name": run_name,
        "run_dir": str(run_dir),
        "elapsed_s": round(time.time() - t0, 1),
        "checkpoints": ckpts,
    }


def _generate_hybrid_chunk(
    runtime,
    *,
    text: str,
    master_audio_path: Path,
    tail_audio_path: Path,
    tail_text: str,
    num_steps: int | None,
    guidance_scale: float | None,
    speaker_scale: float,
    seed: int,
):
    """Hybrid anti-drift inference: lock CAM++ g_cond to master_anchor, prefill prompt_patches from tail."""
    import torch
    from dots_tts.models.dots_tts.model import _PromptConditioning
    from dots_tts.utils.util import seed_everything

    model = runtime.model
    master_wav = runtime._load_prompt_audio(str(master_audio_path))
    with torch.inference_mode(), torch.autocast("cuda", dtype=torch.bfloat16):
        master_cond = model._prepare_prompt_conditioning(
            master_wav, use_prompt_prefill=False, speaker_scale=speaker_scale
        )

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
        gen_kwargs = dict(
            text=text,
            prompt_audio_path=str(tail_audio_path),
            prompt_text=tail_text,
            speaker_scale=speaker_scale,
        )
        if num_steps is not None:
            gen_kwargs["num_steps"] = num_steps
        if guidance_scale is not None:
            gen_kwargs["guidance_scale"] = guidance_scale
        res = runtime.generate(**gen_kwargs)
    finally:
        model._prepare_prompt_conditioning = orig_prepare
    return res


def _extract_last_sentence_text(text: str) -> str:
    marked = re.sub(r'([.!?]["\'\)\]]?)\s+(?=["\'\(\[]?[A-Z0-9])', r"\1\n", text.strip())
    sents = [s.strip() for s in marked.split("\n") if s.strip()]
    return sents[-1] if sents else text.strip()


@app.function(
    image=dots_image,
    gpu=["H100", "L40S", "A100-80GB"],
    cpu=4,
    memory=32768,
    timeout=3600,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def eval_multichunk_consistency(
    model_path: str,
    tag: str,
    num_chunks: int = 8,
    num_steps: int = 10,
    guidance_scale: float = 1.2,
    speaker_scale: float = 1.5,
    modes: list[str] | None = None,
    is_meanflow: bool = False,
) -> dict:
    """Evaluate multi-chunk narration stability (adjacent CAM++ sim, anchor drift, F0/RMS jumps)."""
    import numpy as np
    import soundfile as sf
    import torch
    from scipy.signal import resample_poly

    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    if modes is None:
        modes = ["static_anchor", "hybrid_rolling"]

    ds_root = VOL_ROOT / "dataset"
    anchor_wav_path = ds_root / "anchors" / "master_anchor.wav"
    anchor_text = (ds_root / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()
    passages = json.loads((ds_root / "eval_passages.json").read_text(encoding="utf-8"))

    # Pick first held-out Drumindor passage (continuous unseen audiobook chapter!)
    passage_key = sorted(passages.keys())[0]
    chunks = passages[passage_key][:num_chunks]

    print(f"Evaluating {model_path} ({tag}) on {len(chunks)} sequential chunks from {passage_key} ...")
    runtime = DotsTtsRuntime.from_pretrained(
        model_path,
        precision="bfloat16",
        optimize=False,
        max_generate_length=500,
    )
    xvec_extractor = runtime.model.xvector_extractor

    # Compute master anchor CAM++ embedding
    anchor_wav, _ = sf.read(str(anchor_wav_path), dtype="float32")
    with torch.inference_mode():
        anchor_emb = (
            xvec_extractor(torch.from_numpy(anchor_wav).unsqueeze(0).unsqueeze(0).to("cuda"))
            .detach()
            .cpu()
            .float()
            .numpy()
            .reshape(-1)
        )
    anchor_emb /= np.linalg.norm(anchor_emb) + 1e-12

    out_dir = VOL_ROOT / "evals" / tag
    out_dir.mkdir(parents=True, exist_ok=True)
    summary = {"tag": tag, "model_path": model_path, "passage_key": passage_key, "modes": {}}

    for mode in modes:
        t0 = time.time()
        chunk_wavs = []
        chunk_embs = []
        chunk_f0s = []
        chunk_rms = []

        prev_audio_path = None
        prev_text = None
        tmp_tail_path = out_dir / f"_tmp_tail_{mode}.wav"

        try:
            for ci, ch in enumerate(chunks):
                txt = ch["text"]
                gen_kwargs = dict(speaker_scale=speaker_scale)
                if not is_meanflow:
                    gen_kwargs["num_steps"] = num_steps
                    gen_kwargs["guidance_scale"] = guidance_scale

                if mode == "static_anchor" or (mode == "hybrid_rolling" and ci == 0):
                    seed_everything(42)
                    res = runtime.generate(
                        text=txt,
                        prompt_audio_path=str(anchor_wav_path),
                        prompt_text=anchor_text,
                        **gen_kwargs,
                    )
                elif mode == "hybrid_rolling":
                    res = _generate_hybrid_chunk(
                        runtime,
                        text=txt,
                        master_audio_path=anchor_wav_path,
                        tail_audio_path=prev_audio_path,
                        tail_text=prev_text,
                        num_steps=None if is_meanflow else num_steps,
                        guidance_scale=None if is_meanflow else guidance_scale,
                        speaker_scale=speaker_scale,
                        seed=42,
                    )
                elif mode == "no_prompt":
                    seed_everything(42)
                    res = runtime.generate(text=txt, **gen_kwargs)
                else:
                    raise ValueError(f"Unknown eval mode: {mode}")

                audio_t = res["audio"].detach().float().cpu()
                wav_np = audio_t.squeeze().numpy().astype(np.float32)
                sr = int(res["sample_rate"])
                wav_norm = _normalize_lufs(wav_np, sr=sr, target_lufs=-20.0)
                chunk_wavs.append(wav_norm)

                # Save previous chunk wav for rolling-tail continuation prompt
                sf.write(str(tmp_tail_path), wav_norm, sr, subtype="PCM_16")
                prev_audio_path = tmp_tail_path
                prev_text = txt

                with torch.inference_mode():
                    emb = (
                        xvec_extractor(torch.from_numpy(wav_norm).unsqueeze(0).unsqueeze(0).to("cuda"))
                        .detach()
                        .cpu()
                        .float()
                        .numpy()
                        .reshape(-1)
                    )
                emb /= np.linalg.norm(emb) + 1e-12
                chunk_embs.append(emb)

                wav_16k = resample_poly(wav_norm, 1, 3).astype(np.float32) if sr == 48000 else wav_norm
                f0_m, _ = _estimate_f0_stats(wav_16k, 16000)
                chunk_f0s.append(f0_m)
                chunk_rms.append(float(20.0 * np.log10(np.sqrt(np.mean(wav_np**2) + 1e-12))))
        except Exception as exc:
            print(f"  [{tag} | {mode}] FAILED: {exc}", flush=True)
            summary["modes"][mode] = {"error": str(exc)}
            continue

        # Stitch with 350ms natural narrative pause between chunks
        pause = np.zeros(int(0.35 * 48000), dtype=np.float32)
        stitched = np.concatenate([x for w in chunk_wavs for x in (w, pause)][:-1])
        stitched_path = out_dir / f"{tag}_{mode}.wav"
        sf.write(str(stitched_path), stitched, 48000, subtype="PCM_16")
        vol.commit()

        embs_arr = np.stack(chunk_embs, axis=0)
        adj_sims = [float(np.dot(embs_arr[i], embs_arr[i + 1])) for i in range(len(embs_arr) - 1)]
        anc_sims = [float(np.dot(embs_arr[i], anchor_emb)) for i in range(len(embs_arr))]
        f0_jumps = [abs(chunk_f0s[i + 1] - chunk_f0s[i]) for i in range(len(chunk_f0s) - 1) if chunk_f0s[i] > 0 and chunk_f0s[i + 1] > 0]
        rms_jumps = [abs(chunk_rms[i + 1] - chunk_rms[i]) for i in range(len(chunk_rms) - 1)]

        mode_stats = {
            "adj_campp_mean": round(float(np.mean(adj_sims)), 4),
            "adj_campp_min": round(float(np.min(adj_sims)), 4),
            "anchor_campp_mean": round(float(np.mean(anc_sims)), 4),
            "anchor_campp_min": round(float(np.min(anc_sims)), 4),
            "f0_jump_mean_hz": round(float(np.mean(f0_jumps)), 2) if f0_jumps else 0.0,
            "f0_jump_max_hz": round(float(np.max(f0_jumps)), 2) if f0_jumps else 0.0,
            "raw_rms_jump_mean_db": round(float(np.mean(rms_jumps)), 2),
            "total_audio_s": round(len(stitched) / 48000.0, 1),
            "elapsed_s": round(time.time() - t0, 1),
            "stitched_wav": str(stitched_path),
        }
        summary["modes"][mode] = mode_stats
        print(f"  [{tag} | {mode}] {mode_stats}")

    (out_dir / "eval_summary.json").write_text(json.dumps(summary, indent=2))
    vol.commit()
    return summary


@app.function(
    image=dots_image,
    gpu="H100:4",
    cpu=16,
    memory=131072,
    timeout=14400,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def distill_meanflow(
    teacher_path: str,
    run_name: str = "tgr_mf_v1",
    max_train_steps: int = 1000,
    learning_rate: float = 1.0e-5,
    teacher_steps: int = 10,
    distill_cfg_scale: float = 1.2,
) -> dict:
    """Stage 3: CFG-aware MeanFlow distillation of fine-tuned TGR SOAR teacher -> 4-step dots.tts-mf."""
    import yaml

    ds_root = VOL_ROOT / "dataset"
    run_dir = VOL_ROOT / "runs" / run_name
    run_dir.mkdir(parents=True, exist_ok=True)

    cfg = {
        "train_data": {
            "train_audio_sample_rate": 48000,
            "audio_samples_per_llm_token": 7680,
            "sources": [
                {
                    "name": "tgr_mf_basic",
                    "weight": 1.0,
                    "pipeline": "basic",
                    "adapter": {
                        "class_name": "JsonlManifestSourceAdapter",
                        "params": {
                            "manifest_path": str(ds_root / "train_single.jsonl"),
                            "shuffle": True,
                        },
                    },
                }
            ],
            "num_tokens_per_epoch": 500000,
            "num_workers": 8,
            "pin_memory": True,
            "max_audio_seconds_in_batch": 30.0,
            "max_text_tokens_in_batch": 1536,
            "max_samples_per_batch": 2,
            "bucketing_pool_size": 64,
        },
        "val_data": {
            "train_audio_sample_rate": 48000,
            "audio_samples_per_llm_token": 7680,
            "sources": [
                {
                    "name": "tgr_mf_val",
                    "weight": 1.0,
                    "pipeline": "basic",
                    "adapter": {
                        "class_name": "JsonlManifestSourceAdapter",
                        "params": {
                            "manifest_path": str(ds_root / "val.jsonl"),
                            "shuffle": False,
                        },
                    },
                }
            ],
            "num_workers": 4,
            "pin_memory": True,
            "max_audio_seconds_in_batch": 25.0,
            "max_text_tokens_in_batch": 1536,
            "max_samples_per_batch": 2,
            "bucketing_pool_size": 32,
        },
        "train": {
            "pretrained_model_path": str(teacher_path),
            "output_dir": str(run_dir),
            "seed": 42,
            "learning_rate": float(learning_rate),
            "cfg_droprate": 0.0,
            "xvec_drop_rate": 0.25,
            "weight_decay": 0.01,
            "warmup_steps": 50,
            "max_train_steps": int(max_train_steps),
            "gradient_accumulation_steps": 2,
            "grad_clip_norm": 1.0,
            "save_interval": 250,
            "max_checkpoints_to_keep": 6,
            "log_interval": 10,
            "eval_interval": 100,
            "max_eval_batches": 20,
            "run_eval_on_start": False,
        },
        "loss": {
            "ce_weight": 1.0,
            "fm_weight": 1.0,
            "eos_weight": 1.0,
        },
    }

    cfg_path = run_dir / "mf_config.yaml"
    cfg_path.write_text(yaml.safe_dump(cfg, sort_keys=False), encoding="utf-8")
    vol.commit()

    cmd = [
        "accelerate",
        "launch",
        "--num_processes",
        "4",
        "--mixed_precision",
        "bf16",
        "/opt/dots.tts/scripts/train_dots_tts_meanflow.py",
        "--config",
        str(cfg_path),
        "--teacher-model-path",
        str(teacher_path),
        "--teacher-steps",
        str(teacher_steps),
        "--cfg-distill-mode",
        "fused",
        "--distill-cfg-scale",
        str(distill_cfg_scale),
    ]
    print("Launching Stage 3 MeanFlow distillation:", " ".join(cmd), flush=True)
    t0 = time.time()
    log_path = run_dir / "distill_stdout.log"
    with log_path.open("a", encoding="utf-8") as logf:
        proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1)
        assert proc.stdout is not None
        for line in proc.stdout:
            print(line, end="", flush=True)
            logf.write(line)
            if any(tok in line for tok in ("Checkpoint saved", "checkpoint-", "validation at iteration", "iteration ")):
                logf.flush()
            if "Checkpoint saved" in line or "checkpoint-" in line:
                try:
                    vol.commit()
                except Exception as exc:
                    print(f"[warn] intermediate vol.commit failed: {exc}", flush=True)
        rc = proc.wait()
    vol.commit()
    if rc != 0:
        raise RuntimeError(f"train_dots_tts_meanflow.py exited with code {rc}")
    ckpts = sorted(str(p) for p in run_dir.glob("checkpoint-*") if p.is_dir())
    return {"run_name": run_name, "elapsed_s": round(time.time() - t0, 1), "checkpoints": ckpts}


@app.function(
    image=dots_image,
    cpu=4,
    memory=8192,
    timeout=1800,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def predownload_soar() -> str:
    p = _ensure_soar_pretrained()
    return str(p)


@app.function(
    image=dots_image,
    cpu=4,
    memory=8192,
    timeout=1800,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def push_checkpoint_to_hf(
    model_path: str,
    repo_id: str,
    private: bool = True,
    bundle_anchors: bool = True,
    readme_md: str = "",
) -> dict:
    from huggingface_hub import HfApi

    api = HfApi(token=os.environ["HF_TOKEN"])
    api.create_repo(repo_id=repo_id, repo_type="model", private=private, exist_ok=True)
    print(f"Uploading model folder {model_path} -> {repo_id} (private={private}) ...", flush=True)
    api.upload_folder(
        folder_path=model_path,
        repo_id=repo_id,
        repo_type="model",
    )
    uploaded_extras = []
    if bundle_anchors:
        anchor_dir = VOL_ROOT / "dataset" / "anchors"
        for fname in ("master_anchor.wav", "master_anchor.txt"):
            fpath = anchor_dir / fname
            if fpath.is_file():
                api.upload_file(
                    path_or_fileobj=str(fpath),
                    path_in_repo=f"anchors/{fname}",
                    repo_id=repo_id,
                    repo_type="model",
                )
                uploaded_extras.append(f"anchors/{fname}")
        char_samples = VOL_ROOT / "characters" / "samples"
        if char_samples.is_dir():
            api.upload_folder(
                folder_path=str(char_samples),
                path_in_repo="anchors/characters",
                repo_id=repo_id,
                repo_type="model",
            )
            uploaded_extras.append("anchors/characters/*")
        clusters_json = VOL_ROOT / "characters" / "clusters.json"
        if clusters_json.is_file():
            api.upload_file(
                path_or_fileobj=str(clusters_json),
                path_in_repo="anchors/characters/clusters.json",
                repo_id=repo_id,
                repo_type="model",
            )
            uploaded_extras.append("anchors/characters/clusters.json")
    if readme_md.strip():
        api.upload_file(
            path_or_fileobj=readme_md.encode("utf-8"),
            path_in_repo="README.md",
            repo_id=repo_id,
            repo_type="model",
        )
        uploaded_extras.append("README.md")
    return {
        "url": f"https://huggingface.co/{repo_id}",
        "model_path": model_path,
        "extras": uploaded_extras,
    }


@app.local_entrypoint()
def main(
    stage: str = "filter",
    run_name: str = "tgr_soar_v1",
    model_path: str = "",
    teacher_path: str = "",
    init_from: str = "",
    tag: str = "eval",
    max_steps: int = 1250,
    save_interval: int = 250,
    lr: float = 1.0e-5,
    seed: int = 42,
    dataset_dir: str = "/vol/dataset",
    llm_lr_mult: float = 1.0,
    freeze_embed_and_eos: bool = False,
    repo_id: str = "",
    is_meanflow: bool = False,
    include_no_prompt: bool = False,
):
    if stage == "predownload":
        print("Ready:", predownload_soar.remote())
    elif stage == "filter":
        res = filter_and_build_dataset.remote()
        out = SCRIPT_DIR / "out"
        out.mkdir(parents=True, exist_ok=True)
        (out / "stage1c_filter_report.json").write_text(json.dumps(res, indent=2))
    elif stage == "filter-v2":
        res = filter_and_build_dataset_v2.remote()
        out = SCRIPT_DIR / "out"
        out.mkdir(parents=True, exist_ok=True)
        (out / "stage1c_v2_filter_report.json").write_text(json.dumps(res, indent=2))
    elif stage == "train":
        res = train_soar_sft.remote(
            run_name=run_name,
            learning_rate=lr,
            max_train_steps=max_steps,
            save_interval=save_interval,
            init_from=init_from,
            seed=seed,
            dataset_dir=dataset_dir,
            llm_lr_mult=llm_lr_mult,
            freeze_embed_and_eos=freeze_embed_and_eos,
        )
        print(json.dumps(res, indent=2))
    elif stage == "eval":
        eval_modes = ["static_anchor", "hybrid_rolling", "no_prompt"] if include_no_prompt else ["static_anchor", "hybrid_rolling"]
        res = eval_multichunk_consistency.remote(
            model_path=model_path,
            tag=tag,
            modes=eval_modes,
            is_meanflow=is_meanflow,
        )
        out = SCRIPT_DIR / "out"
        out.mkdir(parents=True, exist_ok=True)
        (out / f"eval_{tag}.json").write_text(json.dumps(res, indent=2))
        print(json.dumps(res, indent=2))
    elif stage == "eval-sweep":
        steps_list = [500, 750, 1000, 1250]
        modes = ["static_anchor", "hybrid_rolling", "no_prompt"]
        args = [
            (
                f"/vol/runs/{run_name}/checkpoint-{st:08d}/model",
                f"{run_name}_{st}",
                8,
                10,
                1.2,
                1.5,
                modes,
                is_meanflow,
            )
            for st in steps_list
        ]
        print(f"Launching 4-way parallel checkpoint eval sweep for {run_name}: steps={steps_list}", flush=True)
        results = list(eval_multichunk_consistency.starmap(args))
        out = SCRIPT_DIR / "out"
        out.mkdir(parents=True, exist_ok=True)
        for res in results:
            t = res["tag"]
            (out / f"eval_{t}.json").write_text(json.dumps(res, indent=2))
        print(json.dumps(results, indent=2))
    elif stage == "distill":
        res = distill_meanflow.remote(teacher_path=teacher_path, run_name=run_name, max_train_steps=max_steps)
        print(json.dumps(res, indent=2))
    elif stage == "push-hf":
        readme_path = SCRIPT_DIR / "out" / "HF_MODEL_CARD.md"
        readme_text = readme_path.read_text(encoding="utf-8") if readme_path.is_file() else ""
        res = push_checkpoint_to_hf.remote(
            model_path=model_path,
            repo_id=repo_id,
            private=True,
            bundle_anchors=True,
            readme_md=readme_text,
        )
        print(json.dumps(res, indent=2))
    else:
        raise ValueError(f"Unknown stage: {stage}")
