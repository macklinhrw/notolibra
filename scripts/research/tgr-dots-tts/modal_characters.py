"""Character Voice Bank Discovery & Deduplication on Modal (mreevewi).

Extracts pure single-speaker quoted dialogue spans ("...") from Stage 1B clips,
embeds them with dots.tts's frozen CAM++ xvector_extractor + GPU F0/spectral stats,
clusters & deduplicates Tim Gerard Reynolds's recurring character voice archetypes
across Drumindor and Tower of Silence, and exports representative sample WAVs +
Character Anchor WAVs for interactive listening and V2 multi-voice fine-tuning.

Usage:
  modal run modal_characters.py
"""

from __future__ import annotations

import difflib
import json
import math
import re
import shutil
import time
from collections import Counter, defaultdict
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent

app = modal.App("tgr-dots-characters")
vol = modal.Volume.from_name("tts-tgr", create_if_missing=True)
VOL_ROOT = Path("/vol")

# Reuse exact same image recipes as modal_curate.py & modal_dots.py so Modal hits layer cache!
align_image = (
    modal.Image.debian_slim(python_version="3.12")
    .apt_install("ffmpeg", "git", "libsndfile1")
    .pip_install(
        "torch>=2.8.0",
        "torchaudio>=2.8.0",
        "git+https://github.com/huggingface/transformers.git",
        "accelerate>=1.10.0",
        "huggingface-hub>=0.34.0",
        "safetensors",
        "soundfile",
        "numpy>=2.0",
        "scipy",
        "beautifulsoup4",
        "lxml",
        "inworld-voice-isolation",
        "pyloudnorm",
        "jiwer",
        "librosa",
        "soxr",
        "sentencepiece",
        "protobuf",
    )
    .add_local_file(
        str(SCRIPT_DIR / "epub_extract.py"),
        remote_path="/root/epub_extract.py",
    )
)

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

GPU_POOL = ["L40S", "H100", "A100-80GB", "H200", "B200"]

SPEECH_VERBS = (
    "said|asked|replied|muttered|whispered|shouted|yelled|growled|snapped|"
    "answered|added|continued|called|cried|sighed|laughed|grumbled|demanded|"
    "warned|observed|explained|agreed|retorted|snorted|hissed|murmured|told"
)
ATTR_AFTER_RE = re.compile(
    rf'^\s*(?:([A-Z][a-z]+(?:\s+[A-Z][a-z]+)?)\s+(?:{SPEECH_VERBS})\b|(?:{SPEECH_VERBS})\s+([A-Z][a-z]+(?:\s+[A-Z][a-z]+)?))'
)
ATTR_BEFORE_RE = re.compile(
    rf'(?:([A-Z][a-z]+(?:\s+[A-Z][a-z]+)?)\s+(?:{SPEECH_VERBS})[^.?!"]{{0,35}}[,:]\s*$)'
)
PRONOUN_STOP = {
    "He", "She", "They", "We", "You", "It", "His", "Her", "The", "This", "That",
    "Then", "When", "What", "Who", "Where", "Why", "How", "But", "And", "Not",
    "Now", "Still", "Even", "Just", "Only", "Here", "There", "One", "Someone",
}


def _extract_pure_quotes(text: str) -> list[dict]:
    """Extract clean standalone quoted spans ('\"...\"') + heuristic speaker hints from clip text."""
    spans = []
    # Normalize curly quotes if any remain
    t = text.replace("\u201c", '"').replace("\u201d", '"')
    for m in re.finditer(r'"([^"]{18,})"', t):
        q_text = m.group(1).strip()
        words = re.findall(r"[A-Za-z0-9']+", q_text)
        if len(words) < 7:
            continue
        # Heuristic speaker hint immediately after or before quote
        before = t[max(0, m.start() - 70) : m.start()]
        after = t[m.end() : min(len(t), m.end() + 70)]
        hint = None
        ma = ATTR_AFTER_RE.search(after)
        if ma:
            cand = (ma.group(1) or ma.group(2) or "").strip()
            if cand and cand.split()[0] not in PRONOUN_STOP:
                hint = cand
        if not hint:
            mb = ATTR_BEFORE_RE.search(before)
            if mb:
                cand = (mb.group(1) or "").strip()
                if cand and cand.split()[0] not in PRONOUN_STOP:
                    hint = cand
        spans.append(
            {
                "quote_text": q_text,
                "char_start": m.start(),
                "char_end": m.end(),
                "n_words": len(words),
                "speaker_hint": hint,
            }
        )
    return spans


def _find_quietest_cut(wav_48k, sr: int, t_lo: float, t_hi: float) -> int:
    import numpy as np

    n = len(wav_48k)
    s0 = max(0, int(round(t_lo * sr)))
    s1 = min(n, int(round(t_hi * sr)))
    win = int(sr * 0.02)
    if s1 - s0 <= win:
        return max(0, min(n - 1, (s0 + s1) // 2))
    step = int(sr * 0.005)
    best_pos = (s0 + s1) // 2
    best_rms = 1e9
    for pos in range(s0, s1 - win + 1, step):
        seg = wav_48k[pos : pos + win]
        r = float(np.mean(seg * seg))
        if r < best_rms:
            best_rms = r
            best_pos = pos + win // 2
    return best_pos


@app.function(
    image=align_image,
    gpu=GPU_POOL,
    cpu=4,
    memory=24576,
    timeout=3600,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def slice_pure_quote_spans(min_dur_s: float = 2.8, max_dur_s: float = 16.0) -> dict:
    """Step A: Use Qwen3-ForcedAligner-0.6B-hf to slice pure single-speaker quote spans from Stage 1B clips."""
    import sys

    import numpy as np
    import pyloudnorm as pyln
    import soundfile as sf
    import torch
    from scipy.signal import resample_poly
    from transformers import AutoModelForTokenClassification, AutoProcessor

    sys.path.insert(0, "/root")
    from epub_extract import word_norm

    t0 = time.time()
    fa_id = "Qwen/Qwen3-ForcedAligner-0.6B-hf"
    print(f"Loading {fa_id} for quote-level slicing ...", flush=True)
    fa_proc = AutoProcessor.from_pretrained(fa_id)
    fa_model = (
        AutoModelForTokenClassification.from_pretrained(fa_id, dtype=torch.bfloat16)
        .to("cuda")
        .eval()
    )

    ch_dir = VOL_ROOT / "curated" / "stage1b" / "chapters"
    quote_jobs = []
    for jp in sorted(ch_dir.glob("*.jsonl")):
        with jp.open("r", encoding="utf-8") as f:
            for line in f:
                if not line.strip():
                    continue
                rec = json.loads(line)
                if not rec.get("has_quote"):
                    continue
                if float(rec.get("granite_wer", 1.0)) > 0.06:
                    continue
                q_spans = _extract_pure_quotes(rec["text"])
                if q_spans:
                    quote_jobs.append((rec, q_spans))

    print(
        f"Found {len(quote_jobs):,} quote-bearing clips ({sum(len(qs) for _, qs in quote_jobs):,} candidate spans)",
        flush=True,
    )

    out_root = VOL_ROOT / "characters"
    wav_dir = out_root / "quote_wavs"
    wav_dir.mkdir(parents=True, exist_ok=True)
    meter = pyln.Meter(48000)

    sliced_records = []
    errors = 0

    for j_idx, (rec, q_spans) in enumerate(quote_jobs):
        try:
            wav_48k, sr = sf.read(rec["audio"], dtype="float32")
            if wav_48k.ndim > 1:
                wav_48k = wav_48k.mean(axis=1)
            dur_clip = len(wav_48k) / float(sr)
            wav_16k = resample_poly(wav_48k, 1, 3).astype(np.float32) if sr == 48000 else wav_48k

            fa_inputs, word_lists = fa_proc.prepare_forced_aligner_inputs(
                audio=wav_16k,
                transcript=rec["text"],
                language="English",
            )
            fa_inputs = fa_inputs.to("cuda", dtype=torch.bfloat16)
            with torch.inference_mode():
                fa_out = fa_model(**fa_inputs)
            ts = fa_proc.decode_forced_alignment(
                logits=fa_out.logits,
                input_ids=fa_inputs["input_ids"],
                word_lists=word_lists,
                timestamp_token_id=fa_model.config.timestamp_token_id,
            )[0]

            fa_words = []
            for item in ts:
                for w in word_norm(item["text"]):
                    fa_words.append((w, float(item["start_time"]), float(item["end_time"])))
            if not fa_words:
                continue

            fa_norm_seq = [w for w, _, _ in fa_words]
            search_cursor = 0

            for qi, sp in enumerate(q_spans):
                q_words = word_norm(sp["quote_text"])
                if len(q_words) < 7:
                    continue
                sub_seq = fa_norm_seq[search_cursor:]
                sm = difflib.SequenceMatcher(None, q_words, sub_seq, autojunk=False)
                matched_b = []
                matched_a = set()
                for a0, b0, sz in sm.get_matching_blocks():
                    for k in range(sz):
                        matched_a.add(a0 + k)
                        matched_b.append(search_cursor + b0 + k)
                if len(matched_a) / len(q_words) < 0.85:
                    continue
                if 0 not in matched_a or (len(q_words) - 1) not in matched_a:
                    continue
                b_lo = min(matched_b)
                b_hi = max(matched_b)
                search_cursor = max(search_cursor, b_hi + 1)

                t_s = fa_words[b_lo][1]
                t_e = fa_words[b_hi][2]
                raw_dur = t_e - t_s
                if raw_dur < min_dur_s or raw_dur > max_dur_s:
                    continue

                left_bound = fa_words[b_lo - 1][2] if b_lo > 0 else 0.0
                right_bound = fa_words[b_hi + 1][1] if b_hi + 1 < len(fa_words) else dur_clip
                c_s = _find_quietest_cut(wav_48k, 48000, max(left_bound, t_s - 0.14), t_s + 0.01)
                c_e = _find_quietest_cut(wav_48k, 48000, t_e - 0.01, min(right_bound, t_e + 0.14))
                seg = wav_48k[c_s:c_e].copy()
                seg_dur = len(seg) / 48000.0
                if seg_dur < min_dur_s or seg_dur > max_dur_s + 0.5:
                    continue

                # Gentle 8ms fade and -20 LUFS leveling
                fade = min(384, len(seg) // 10)
                if fade > 0:
                    seg[:fade] *= np.linspace(0.0, 1.0, fade, dtype=np.float32)
                    seg[-fade:] *= np.linspace(1.0, 0.0, fade, dtype=np.float32)
                loud = meter.integrated_loudness(seg.astype(np.float64))
                if math.isfinite(loud) and loud > -60.0:
                    gain = max(-12.0, min(12.0, -20.0 - loud))
                    seg = seg * (10.0 ** (gain / 20.0))
                pk = float(np.max(np.abs(seg)))
                pk_lim = 10.0 ** (-1.5 / 20.0)
                if pk > pk_lim:
                    seg = seg * (pk_lim / pk)

                qfid = f"{rec['fid']}_q{qi:02d}"
                q_path = wav_dir / f"{qfid}.wav"
                sf.write(str(q_path), seg.astype(np.float32), 48000, subtype="PCM_16")
                sliced_records.append(
                    {
                        "qfid": qfid,
                        "source_fid": rec["fid"],
                        "book": rec["book"],
                        "chapter_key": rec["chapter_key"],
                        "text": sp["quote_text"],
                        "speaker_hint": sp["speaker_hint"],
                        "duration_s": round(seg_dur, 2),
                        "cps": round(len(sp["quote_text"]) / seg_dur, 2),
                        "audio": str(q_path),
                    }
                )
        except Exception as exc:
            errors += 1
            if errors <= 5:
                print(f"Quote slice error on {rec['fid']}: {exc}", flush=True)

        if (j_idx + 1) % 300 == 0 or (j_idx + 1) == len(quote_jobs):
            print(
                f"  sliced {j_idx + 1}/{len(quote_jobs)} quote clips -> {len(sliced_records):,} pure utterances ({time.time() - t0:.1f}s)",
                flush=True,
            )

    manifest_path = out_root / "quotes_raw.jsonl"
    with manifest_path.open("w", encoding="utf-8") as f:
        for r in sliced_records:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    vol.commit()

    summary = {
        "quote_clips_scanned": len(quote_jobs),
        "pure_quotes_sliced": len(sliced_records),
        "total_hours": round(sum(r["duration_s"] for r in sliced_records) / 3600.0, 2),
        "errors": errors,
        "elapsed_s": round(time.time() - t0, 1),
    }
    print("Step A DONE:", summary, flush=True)
    return summary


def _estimate_f0_stats_gpu(wav_48k_t, sr: int = 48000) -> tuple[float, float]:
    import torch

    x = wav_48k_t[::3] if sr == 48000 else wav_48k_t
    if x.numel() < 1024:
        return 0.0, 0.0
    frames = x.unfold(0, 1024, 512)
    rms_t = torch.sqrt((frames * frames).mean(dim=1) + 1e-12)
    spec = torch.fft.rfft(frames, n=2048, dim=1)
    acf = torch.fft.irfft(spec.real * spec.real + spec.imag * spec.imag, n=2048, dim=1)
    lag_lo, lag_hi = int(16000 / 360), int(16000 / 60)
    ac_norm = acf[:, lag_lo:lag_hi] / (acf[:, :1] + 1e-12)
    peak_val, peak_idx = ac_norm.max(dim=1)
    f0 = 16000.0 / (peak_idx.float() + lag_lo)
    thresh = torch.quantile(rms_t, 0.35)
    voiced = f0[(rms_t > thresh) & (peak_val > 0.35) & (f0 > 65.0) & (f0 < 340.0)]
    if voiced.numel() < 8:
        return 0.0, 0.0
    q = torch.quantile(voiced, torch.tensor([0.25, 0.5, 0.75], device=voiced.device))
    return float(q[1].item()), float((q[2] - q[0]).item())


def _fast_spectral_centroid_gpu(wav_t, sr: int = 48000, n_fft: int = 4096) -> float:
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


def _describe_archetype(f0_med: float, f0_narr: float, cent_med: float, sim_to_narr: float) -> str:
    delta = f0_med - f0_narr
    if sim_to_narr >= 0.85 and abs(delta) < 12:
        pitch_label = "Close to narrator register"
    elif delta >= 42:
        pitch_label = "High / lighter character register"
    elif delta >= 18:
        pitch_label = "Elevated mid-high register"
    elif delta <= -20:
        pitch_label = "Deep / bass character register"
    elif delta <= -8:
        pitch_label = "Low gravelly baritone"
    else:
        pitch_label = "Mid-baritone character voice"
    tone = "bright" if cent_med >= 820 else ("warm/dark" if cent_med <= 580 else "balanced")
    return f"{pitch_label} ({tone}, {f0_med:.0f} Hz)"


@app.function(
    image=dots_image,
    gpu=GPU_POOL,
    cpu=8,
    memory=32768,
    timeout=3600,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def cluster_character_voices(distance_threshold: float = 0.24, min_cluster_size: int = 12) -> dict:
    """Step B: Embed pure quotes with frozen dots.tts CAM++ + cluster & dedupe recurring voices."""
    from concurrent.futures import ThreadPoolExecutor

    import numpy as np
    import soundfile as sf
    import torch
    from scipy.cluster.hierarchy import fcluster, linkage
    from scipy.spatial.distance import pdist

    from dots_tts.models.dots_tts.model import DotsTtsModel

    t0 = time.time()
    soar_dir = VOL_ROOT / "pretrained" / "dots.tts-soar"
    print(f"Loading frozen dots.tts CAM++ encoder from {soar_dir} ...", flush=True)
    model = DotsTtsModel.from_pretrained(soar_dir)
    xvec_extractor = model.xvector_extractor.to("cuda").eval()
    del model.core, model.vocoder
    torch.cuda.empty_cache()

    # Load Master Anchor as pure narrator reference vector
    anchor_wav, _ = sf.read(str(VOL_ROOT / "dataset" / "anchors" / "master_anchor.wav"), dtype="float32")
    with torch.inference_mode():
        anc_t = torch.from_numpy(anchor_wav).to("cuda")
        narr_emb = xvec_extractor(anc_t.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
        f0_narr, _ = _estimate_f0_stats_gpu(anc_t, 48000)
    narr_emb /= np.linalg.norm(narr_emb) + 1e-12

    out_root = VOL_ROOT / "characters"
    quotes = [
        json.loads(line)
        for line in (out_root / "quotes_raw.jsonl").read_text(encoding="utf-8").splitlines()
        if line.strip()
    ]
    print(f"Embedding {len(quotes):,} pure dialogue utterances on GPU ...", flush=True)

    def _read(p: str):
        w, sr = sf.read(p, dtype="float32")
        if w.ndim > 1:
            w = w.mean(axis=1)
        return w, sr

    embs = []
    f0s = []
    f0_iqrs = []
    cents = []

    with ThreadPoolExecutor(max_workers=8) as pool:
        for base in range(0, len(quotes), 128):
            batch = quotes[base : base + 128]
            loaded = list(pool.map(_read, [r["audio"] for r in batch]))
            for offset, (wav, sr) in enumerate(loaded):
                wt = torch.from_numpy(wav).to("cuda", non_blocking=True)
                with torch.inference_mode():
                    e = xvec_extractor(wt.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
                    f0_m, f0_i = _estimate_f0_stats_gpu(wt, sr)
                    c = _fast_spectral_centroid_gpu(wt, sr)
                e /= np.linalg.norm(e) + 1e-12
                embs.append(e)
                f0s.append(f0_m)
                f0_iqrs.append(f0_i)
                cents.append(c)
                done = base + offset + 1
                if done % 500 == 0 or done == len(quotes):
                    print(f"  embedded {done}/{len(quotes)} quotes ({time.time() - t0:.1f}s)", flush=True)

    embs_arr = np.stack(embs, axis=0)
    f0_arr = np.array(f0s)
    iqr_arr = np.array(f0_iqrs)
    cent_arr = np.array(cents)
    sim_to_narr = embs_arr @ narr_emb

    # Keep valid voiced utterances
    valid_idxs = [i for i in range(len(quotes)) if f0_arr[i] > 0]
    sub_embs = embs_arr[valid_idxs]
    sub_f0 = f0_arr[valid_idxs]

    # Combine CAM++ cosine embedding with scaled pitch feature for acoustic voice clustering
    f0_z = np.clip((sub_f0 - f0_narr) / 55.0, -2.5, 3.0)[:, None] * 0.28
    feat = np.concatenate([sub_embs, f0_z], axis=1)
    feat /= np.linalg.norm(feat, axis=1, keepdims=True) + 1e-12

    print(f"Clustering {len(valid_idxs):,} voiced quotes (average-linkage cosine, thr={distance_threshold}) ...", flush=True)
    dists = pdist(feat, metric="cosine")
    Z = linkage(dists, method="average")
    raw_labels = fcluster(Z, t=distance_threshold, criterion="distance")

    raw_groups: dict[int, list[int]] = defaultdict(list)
    for pos, lbl in enumerate(raw_labels):
        raw_groups[int(lbl)].append(valid_idxs[pos])

    # Filter to substantial clusters and deduplicate near-identical centroids across books
    cand_clusters = []
    for lbl, idxs in raw_groups.items():
        if len(idxs) < min_cluster_size:
            continue
        c_emb = embs_arr[idxs].mean(axis=0)
        c_emb /= np.linalg.norm(c_emb) + 1e-12
        c_f0 = float(np.median(f0_arr[idxs]))
        cand_clusters.append({"idxs": list(idxs), "emb": c_emb, "f0": c_f0})

    # Sort largest first, greedily merge duplicates (CAM++ cos > 0.88 and |dF0| < 12 Hz)
    cand_clusters.sort(key=lambda c: -len(c["idxs"]))
    merged = []
    for cl in cand_clusters:
        found = None
        for m in merged:
            if float(np.dot(cl["emb"], m["emb"])) > 0.88 and abs(cl["f0"] - m["f0"]) < 12.0:
                found = m
                break
        if found is not None:
            found["idxs"].extend(cl["idxs"])
            e = embs_arr[found["idxs"]].mean(axis=0)
            found["emb"] = e / (np.linalg.norm(e) + 1e-12)
            found["f0"] = float(np.median(f0_arr[found["idxs"]]))
        else:
            merged.append(cl)

    # Rank distinct character clusters (put narrator-like dialogue last or mark clearly)
    merged.sort(key=lambda c: (-len(c["idxs"])))
    merged = merged[:18]  # cap at top 18 cleanest archetypes

    samples_dir = out_root / "samples"
    if samples_dir.exists():
        shutil.rmtree(samples_dir)
    samples_dir.mkdir(parents=True, exist_ok=True)

    clusters_meta = []
    assigned_records = []

    for rank, cl in enumerate(merged):
        cid = f"voice_{rank + 1:02d}"
        idxs = cl["idxs"]
        c_emb = cl["emb"]
        c_f0 = float(np.median(f0_arr[idxs]))
        c_iqr = float(np.median(iqr_arr[idxs]))
        c_cent = float(np.median(cent_arr[idxs]))
        c_sim_narr = float(np.dot(c_emb, narr_emb))
        is_narrator_like = bool(c_sim_narr >= 0.86 and abs(c_f0 - f0_narr) <= 12.0)

        # Rank clips in cluster by centroid similarity & ideal anchor length (5-11s)
        scored = []
        for gi in idxs:
            rec = dict(quotes[gi])
            sim_c = float(np.dot(embs_arr[gi], c_emb))
            rec["cluster_id"] = cid
            rec["cluster_sim"] = round(sim_c, 4)
            rec["narrator_sim"] = round(float(sim_to_narr[gi]), 4)
            rec["f0_med_hz"] = round(float(f0_arr[gi]), 1)
            rec["spectral_cent_hz"] = round(float(cent_arr[gi]), 1)
            assigned_records.append(rec)
            # Prefer clips with clean length 4.5-11s and tight match to cluster center
            dur_bonus = 0.03 if 4.5 <= rec["duration_s"] <= 11.0 else 0.0
            scored.append((sim_c + dur_bonus, rec))

        scored.sort(key=lambda x: -x[0])
        c_sample_dir = samples_dir / cid
        c_sample_dir.mkdir(parents=True, exist_ok=True)
        rep_samples = []
        for s_rank, (_, srec) in enumerate(scored[:3]):
            fname = f"{cid}_anchor.wav" if s_rank == 0 else f"{cid}_sample_{s_rank:02d}.wav"
            dst = c_sample_dir / fname
            shutil.copy2(srec["audio"], dst)
            rep_samples.append(
                {
                    "rank": s_rank,
                    "qfid": srec["qfid"],
                    "book": srec["book"],
                    "speaker_hint": srec["speaker_hint"],
                    "duration_s": srec["duration_s"],
                    "f0_med_hz": srec["f0_med_hz"],
                    "cluster_sim": srec["cluster_sim"],
                    "text": srec["text"],
                    "rel_wav": f"{cid}/{fname}",
                }
            )

        hints = Counter(quotes[gi]["speaker_hint"] for gi in idxs if quotes[gi]["speaker_hint"])
        books = Counter(quotes[gi]["book"] for gi in idxs)
        tot_min = round(sum(quotes[gi]["duration_s"] for gi in idxs) / 60.0, 1)

        clusters_meta.append(
            {
                "cluster_id": cid,
                "label": "Narrator-tone dialogue" if is_narrator_like else _describe_archetype(c_f0, f0_narr, c_cent, c_sim_narr),
                "is_narrator_like": is_narrator_like,
                "clip_count": len(idxs),
                "total_minutes": tot_min,
                "f0_med_hz": round(c_f0, 1),
                "f0_delta_hz": round(c_f0 - f0_narr, 1),
                "f0_iqr_hz": round(c_iqr, 1),
                "spectral_cent_hz": round(c_cent, 0),
                "sim_to_narrator": round(c_sim_narr, 4),
                "books": dict(books),
                "top_speaker_hints": [name for name, _ in hints.most_common(5)],
                "samples": rep_samples,
            }
        )

    # Sort: distinct character voices first (by clip count), narrator-like dialogue at end
    clusters_meta.sort(key=lambda x: (x["is_narrator_like"], -x["clip_count"]))

    report = {
        "total_quotes_embedded": len(quotes),
        "voiced_quotes": len(valid_idxs),
        "narrator_anchor_f0_hz": round(f0_narr, 1),
        "clusters_found": len(clusters_meta),
        "clustered_clips": len(assigned_records),
        "clustered_minutes": round(sum(r["duration_s"] for r in assigned_records) / 60.0, 1),
        "clusters": clusters_meta,
        "elapsed_s": round(time.time() - t0, 1),
    }

    (out_root / "clusters.json").write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
    with (out_root / "clustered_quotes.jsonl").open("w", encoding="utf-8") as f:
        for r in assigned_records:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    vol.commit()

    print(f"Step B DONE: {len(clusters_meta)} deduplicated voice clusters ({report['clustered_minutes']} min)", flush=True)
    for c in clusters_meta:
        print(
            f"  {c['cluster_id']} | {c['clip_count']:3d} clips ({c['total_minutes']:4.1f}m) | "
            f"F0={c['f0_med_hz']:5.1f} Hz (d={c['f0_delta_hz']:+5.1f}) | sim_narr={c['sim_to_narrator']:.3f} | "
            f"hints={c['top_speaker_hints']} | {c['label']}",
            flush=True,
        )
    return report


@app.local_entrypoint()
def main():
    s_a = slice_pure_quote_spans.remote()
    s_b = cluster_character_voices.remote()
    out_dir = SCRIPT_DIR / "out" / "characters"
    out_dir.mkdir(parents=True, exist_ok=True)
    (out_dir / "slice_summary.json").write_text(json.dumps(s_a, indent=2))
    (out_dir / "clusters.json").write_text(json.dumps(s_b, indent=2, ensure_ascii=False))
    print(f"Saved character voice bank catalog to {out_dir / 'clusters.json'}")
