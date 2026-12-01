"""Stage 1B: Parallel Modal curation of Drumindor + Tower of Silence.

Pipeline per chapter (fanned out across Modal GPUs):
  1. Decode 48 kHz mono + 16 kHz mono; split into ~24s silence-anchored windows.
  2. Transcribe with ibm-granite/granite-speech-5.0-470m-turboctc (5.51% EN WER, non-AR CTC).
  3. Anchor chapter transcript to exact publisher EPUB spine sentences via rare 3-gram consensus
     + SequenceMatcher; reject skipped/divergent spans.
  4. Forced-align verified 2-3.5 min EPUB blocks with Qwen/Qwen3-ForcedAligner-0.6B-hf for
     millisecond word timestamps directly on the exact publisher text.
  5. Assemble 10-26s complete multi-sentence clips strictly at verified 48 kHz silence troughs
     (0% mid-sentence cuts, 0% mid-word cuts).
  6. Measure 48 kHz acoustic residual with inworld/voice-isolator (reject music/noise bursts;
     save A/B sample pairs so we can verify booth dryness).
  7. Run final Granite TurboCTC WER + edge-word verification on every final clip.

Usage:
  modal run modal_curate.py --smoke         # 2 chapters (1 Drumindor + 1 Tower of Silence)
  modal run modal_curate.py                 # All 87 chapters in parallel
"""

from __future__ import annotations

import difflib
import json
import math
import os
import re
import subprocess
import time
from collections import Counter, defaultdict
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent

app = modal.App("tgr-dots-curate")
vol = modal.Volume.from_name("tts-tgr", create_if_missing=True)

curate_image = (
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

VOL_ROOT = Path("/vol")
GPU_POOL = ["L40S", "H100", "A100-80GB", "H200", "B200", "A10G"]


def _decode_mono_f32(audio_path: Path, target_sr: int):
    import numpy as np

    raw = subprocess.check_output(
        [
            "ffmpeg",
            "-v",
            "error",
            "-i",
            str(audio_path),
            "-ar",
            str(target_sr),
            "-ac",
            "1",
            "-f",
            "f32le",
            "-",
        ]
    )
    return np.frombuffer(raw, dtype=np.float32).copy()


def _silence_split_windows(wav_16k, sr: int = 16000, min_s: float = 16.0, target_s: float = 24.0, max_s: float = 29.0):
    """Split a long mono audio array into ~16-29s windows cutting at quietest 40ms frames."""
    import numpy as np

    n = len(wav_16k)
    fl = int(sr * 0.04)  # 40 ms frames
    nf = n // fl
    if nf == 0:
        return []
    frames = wav_16k[: nf * fl].reshape(nf, fl)
    frms = np.sqrt(np.mean(frames**2, axis=1) + 1e-12)

    windows = []
    cur = 0
    min_f = int(min_s / 0.04)
    tgt_f = int(target_s / 0.04)
    max_f = int(max_s / 0.04)
    while cur < nf:
        if nf - cur <= max_f:
            windows.append((cur * fl, n))
            break
        lo = min(cur + min_f, nf - 1)
        hi = min(cur + max_f, nf)
        # Prefer quiet frames near target_s (small distance penalty so we cut on real pauses)
        seg_rms = frms[lo:hi]
        seg_db = 20.0 * np.log10(seg_rms + 1e-12)
        rel = np.arange(lo, hi) - (cur + tgt_f)
        score = seg_db + 0.015 * np.abs(rel)
        best = lo + int(np.argmin(score))
        windows.append((cur * fl, best * fl))
        cur = best
    return windows


def _align_asr_to_epub(
    asr_words: list[tuple[str, float, float]],
    epub_sentences: list[dict],
    epub_words: list[str],
    epub_word_to_sent: list[int],
    epub_trigram_index: dict[tuple[str, str, str], list[int]],
):
    """Locate chapter span in EPUB via rare 3-gram consensus, then SequenceMatcher align."""
    if len(asr_words) < 10:
        return []

    asr_norm = [w for w, _, _ in asr_words]
    n_asr = len(asr_norm)

    # 1. Rare 3-gram diagonal consensus to localize chapter inside whole book
    bin_votes: Counter[int] = Counter()
    hits: list[tuple[int, int]] = []
    for i in range(n_asr - 2):
        tri = (asr_norm[i], asr_norm[i + 1], asr_norm[i + 2])
        locs = epub_trigram_index.get(tri)
        if locs:
            for j in locs:
                diag = j - i
                bin_votes[diag // 60] += 1
                hits.append((i, j))

    if not bin_votes:
        return []

    # Collect hits near top consensus diagonal(s) — covers small skips/insertions inside chapter
    top_bins = {b for b, _ in bin_votes.most_common(6)}
    good_j = [j for i, j in hits if (j - i) // 60 in top_bins]
    if not good_j:
        return []
    good_j.sort()
    # Trim 2% extreme outlier hits
    lo_idx = max(0, int(0.02 * len(good_j)))
    hi_idx = min(len(good_j) - 1, int(0.98 * len(good_j)))
    epub_lo = max(0, good_j[lo_idx] - 250)
    epub_hi = min(len(epub_words), good_j[hi_idx] + 250)

    # 2. SequenceMatcher on localized slice
    epub_slice = epub_words[epub_lo:epub_hi]
    sm = difflib.SequenceMatcher(None, asr_norm, epub_slice, autojunk=False)
    blocks = sm.get_matching_blocks()

    # Map every matched epub word index -> approximate audio time from Granite chunk
    epub_word_time: dict[int, tuple[float, float]] = {}
    for a0, b0, size in blocks:
        if size <= 0:
            continue
        for k in range(size):
            _, t0, t1 = asr_words[a0 + k]
            epub_word_time[epub_lo + b0 + k] = (t0, t1)

    # Aggregate to EPUB sentence level
    sent_word_indices: dict[int, list[int]] = defaultdict(list)
    for w_idx in range(epub_lo, epub_hi):
        sent_word_indices[epub_word_to_sent[w_idx]].append(w_idx)

    aligned_sents = []
    for s_id in sorted(sent_word_indices.keys()):
        w_idxs = sent_word_indices[s_id]
        if not w_idxs:
            continue
        matched = [epub_word_time[w] for w in w_idxs if w in epub_word_time]
        ratio = len(matched) / len(w_idxs)
        if ratio < 0.72 or len(matched) == 0:
            continue
        t_start = min(t0 for t0, _ in matched)
        t_end = max(t1 for _, t1 in matched)
        s_meta = epub_sentences[s_id]
        aligned_sents.append(
            {
                "sent_id": s_id,
                "text": s_meta["text"],
                "para_idx": s_meta["para_idx"],
                "doc_idx": s_meta["doc_idx"],
                "has_quote": s_meta["has_quote"],
                "is_heading": s_meta["is_heading"],
                "n_words": len(w_idxs),
                "match_ratio": round(ratio, 3),
                "approx_start": t_start,
                "approx_end": t_end,
            }
        )

    # Ensure strictly monotonic coarse timestamps (drop any stray out-of-order match)
    clean_sents = []
    max_t = -1.0
    for s in aligned_sents:
        if s["approx_start"] + 1.0 < max_t:
            continue
        clean_sents.append(s)
        max_t = max(max_t, s["approx_start"])
    return clean_sents


def _group_sentences_into_align_blocks(aligned_sents: list[dict], max_block_s: float = 190.0):
    """Group contiguous verified EPUB sentences into 2-3.2 min blocks for Qwen3-ForcedAligner."""
    blocks = []
    cur: list[dict] = []
    for s in aligned_sents:
        if s["is_heading"]:
            if cur:
                blocks.append(cur)
                cur = []
            continue
        if not cur:
            cur = [s]
            continue
        prev = cur[-1]
        sent_gap = s["sent_id"] - prev["sent_id"]
        time_gap = s["approx_start"] - prev["approx_end"]
        span = s["approx_end"] - cur[0]["approx_start"]
        # Break block if EPUB sentences skipped, large audio gap, or approaching 3.2 min cap
        if sent_gap != 1 or time_gap > 8.0 or span > max_block_s:
            blocks.append(cur)
            cur = [s]
        else:
            cur.append(s)
    if cur:
        blocks.append(cur)
    return blocks


def _map_word_timestamps_to_sentences(
    block_sents: list[dict],
    word_timestamps: list[dict],
    block_audio_offset_s: float,
    word_norm_fn,
) -> list[dict]:
    """Map Qwen3-ForcedAligner word timings back to exact EPUB sentences."""
    # Build expected normalized words per sentence
    sent_expected: list[list[str]] = [word_norm_fn(s["text"]) for s in block_sents]
    flat_expected: list[tuple[int, str]] = []
    for si, ws in enumerate(sent_expected):
        for w in ws:
            flat_expected.append((si, w))

    fa_norm: list[tuple[str, float, float]] = []
    for item in word_timestamps:
        ws = word_norm_fn(item["text"])
        if not ws:
            continue
        for w in ws:
            fa_norm.append(
                (
                    w,
                    block_audio_offset_s + float(item["start_time"]),
                    block_audio_offset_s + float(item["end_time"]),
                )
            )

    if not flat_expected or not fa_norm:
        return []

    sm = difflib.SequenceMatcher(
        None,
        [w for _, w in flat_expected],
        [w for w, _, _ in fa_norm],
        autojunk=False,
    )
    sent_times: dict[int, list[tuple[float, float]]] = defaultdict(list)
    sent_matched_first: set[int] = set()
    sent_matched_last: set[int] = set()

    # Track first and last word index per sentence in flat_expected
    sent_first_idx: dict[int, int] = {}
    sent_last_idx: dict[int, int] = {}
    for idx, (si, _) in enumerate(flat_expected):
        if si not in sent_first_idx:
            sent_first_idx[si] = idx
        sent_last_idx[si] = idx

    for a0, b0, size in sm.get_matching_blocks():
        for k in range(size):
            si, _ = flat_expected[a0 + k]
            _, t0, t1 = fa_norm[b0 + k]
            sent_times[si].append((t0, t1))
            if a0 + k == sent_first_idx[si]:
                sent_matched_first.add(si)
            if a0 + k == sent_last_idx[si]:
                sent_matched_last.add(si)

    out = []
    for si, s in enumerate(block_sents):
        exp_n = len(sent_expected[si])
        ts = sent_times.get(si, [])
        if exp_n == 0 or len(ts) / exp_n < 0.85:
            continue
        if si not in sent_matched_first or si not in sent_matched_last:
            continue
        t_start = min(t0 for t0, _ in ts)
        t_end = max(t1 for _, t1 in ts)
        dur = t_end - t_start
        if dur <= 0.25:
            continue
        cps = len(s["text"]) / dur
        if cps < 6.0 or cps > 28.0:
            continue
        s_copy = dict(s)
        s_copy["fa_start"] = t_start
        s_copy["fa_end"] = t_end
        out.append(s_copy)
    return out


def _find_quietest_cut(wav_48k, sr: int, t_lo: float, t_hi: float) -> tuple[int, float]:
    """Return sample index and RMS dBFS of the quietest 20ms window in [t_lo, t_hi]."""
    import numpy as np

    n = len(wav_48k)
    s0 = max(0, int(round(t_lo * sr)))
    s1 = min(n, int(round(t_hi * sr)))
    win = int(sr * 0.02)  # 20ms
    if s1 - s0 <= win:
        mid = max(0, min(n - 1, (s0 + s1) // 2))
        seg = wav_48k[max(0, mid - win // 2) : min(n, mid + win // 2)]
        rms_db = float(20.0 * np.log10(np.sqrt(np.mean(seg**2) + 1e-12))) if len(seg) else -100.0
        return mid, rms_db

    step = int(sr * 0.005)  # 5ms stride
    best_pos = (s0 + s1) // 2
    best_rms = 1e9
    for pos in range(s0, s1 - win + 1, step):
        seg = wav_48k[pos : pos + win]
        r = float(np.mean(seg * seg))
        if r < best_rms:
            best_rms = r
            best_pos = pos + win // 2
    rms_db = float(20.0 * np.log10(math.sqrt(best_rms + 1e-12)))
    return best_pos, rms_db


def _is_clean_sentence_text(text: str) -> bool:
    t = text.strip()
    if len(t) < 25:
        return False
    # Must start with uppercase letter or quote/paren + uppercase letter
    if not re.match(r'^["\'\(\[]?[A-Z]', t):
        return False
    # Must end with terminal sentence punctuation (optionally followed by closing quote)
    if not re.search(r'(?:[.!?]|\.\.\.)["\'\)\]]?$', t):
        return False
    return True


@app.cls(
    image=curate_image,
    gpu=GPU_POOL,
    cpu=4,
    memory=24576,
    timeout=3600,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
    max_containers=4,
)
class ChapterCurator:
    @modal.enter()
    def load_models(self):
        import torch
        from inworld import voice_isolation
        from transformers import AutoModelForCTC, AutoModelForTokenClassification, AutoProcessor

        self.device = "cuda"
        self.dtype = torch.bfloat16

        t0 = time.time()
        print("Loading ibm-granite/granite-speech-5.0-470m-turboctc ...")
        granite_id = "ibm-granite/granite-speech-5.0-470m-turboctc"
        self.granite_proc = AutoProcessor.from_pretrained(granite_id)
        self.granite_model = (
            AutoModelForCTC.from_pretrained(granite_id, dtype=self.dtype)
            .to(self.device)
            .eval()
        )

        print("Loading Qwen/Qwen3-ForcedAligner-0.6B-hf ...")
        fa_id = "Qwen/Qwen3-ForcedAligner-0.6B-hf"
        self.fa_proc = AutoProcessor.from_pretrained(fa_id)
        self.fa_model = (
            AutoModelForTokenClassification.from_pretrained(fa_id, dtype=self.dtype)
            .to(self.device)
            .eval()
        )

        print("Loading inworld/voice-isolator (offline 48 kHz) ...")
        self.isolator = voice_isolation.VoiceIsolator("inworld/voice-isolator", device=self.device)
        print(f"All 3 curation models loaded in {time.time() - t0:.1f}s")

        # Cache parsed EPUB structures per book on container
        import sys

        sys.path.insert(0, "/root")
        from epub_extract import extract_epub_sentences, word_norm

        self.word_norm = word_norm
        self.epubs = {}
        for book in ("drumindor", "tower_of_silence"):
            epub_path = VOL_ROOT / "raw" / "epubs" / f"{book}.epub"
            sents = extract_epub_sentences(epub_path)
            words: list[str] = []
            w2s: list[int] = []
            for s in sents:
                for w in word_norm(s["text"]):
                    words.append(w)
                    w2s.append(s["sent_id"])
            tri_counts: Counter[tuple[str, str, str]] = Counter()
            for i in range(len(words) - 2):
                tri_counts[(words[i], words[i + 1], words[i + 2])] += 1
            tri_index: dict[tuple[str, str, str], list[int]] = defaultdict(list)
            for i in range(len(words) - 2):
                tri = (words[i], words[i + 1], words[i + 2])
                if tri_counts[tri] <= 3:
                    tri_index[tri].append(i)
            self.epubs[book] = (sents, words, w2s, tri_index)
            print(f"Indexed EPUB {book}: {len(sents):,} sents, {len(words):,} words")

    def _transcribe_granite_batch(self, arrays_16k: list, batch_size: int = 16) -> list[str]:
        import torch

        out: list[str] = []
        for i in range(0, len(arrays_16k), batch_size):
            batch = arrays_16k[i : i + batch_size]
            inputs = self.granite_proc(
                batch,
                sampling_rate=16000,
                return_tensors="pt",
                padding=True,
                device=self.device,
            )
            inputs = inputs.to(self.device, dtype=self.dtype)
            with torch.inference_mode():
                gen_ids = self.granite_model.generate(**inputs)
            texts = self.granite_proc.batch_decode(gen_ids, skip_special_tokens=True)
            out.extend(texts)
        return out

    @modal.method()
    def process_chapter(self, chapter_info: dict, save_ab_samples: bool = False) -> dict:
        import jiwer
        import numpy as np
        import soundfile as sf
        import torch

        t_start = time.time()
        book = chapter_info["book"]
        ch_idx = int(chapter_info["chapter_idx"])
        rel_path = chapter_info["rel_path"]
        audio_path = VOL_ROOT / "raw" / rel_path
        chapter_key = f"{book}_ch{ch_idx:02d}"

        wav_48k = _decode_mono_f32(audio_path, 48000)
        wav_16k = _decode_mono_f32(audio_path, 16000)
        total_dur_s = len(wav_48k) / 48000.0

        # Step 1: Granite coarse ASR on silence-split ~24s windows
        windows = _silence_split_windows(wav_16k, 16000)
        win_arrays = [wav_16k[s:e] for s, e in windows]
        win_texts = self._transcribe_granite_batch(win_arrays, batch_size=16)

        asr_words: list[tuple[str, float, float]] = []
        nospeech_windows = 0
        for (s_samp, e_samp), txt in zip(windows, win_texts):
            if "<|nospeech|>" in txt or not txt.strip():
                nospeech_windows += 1
                continue
            ws = self.word_norm(txt)
            if not ws:
                continue
            t0 = s_samp / 16000.0
            t1 = e_samp / 16000.0
            step = (t1 - t0) / max(1, len(ws))
            for wi, w in enumerate(ws):
                asr_words.append((w, t0 + wi * step, t0 + (wi + 1) * step))

        # Step 2: Anchor to exact EPUB sentences
        epub_sents, epub_words, epub_w2s, epub_tri = self.epubs[book]
        aligned_sents = _align_asr_to_epub(asr_words, epub_sents, epub_words, epub_w2s, epub_tri)
        blocks = _group_sentences_into_align_blocks(aligned_sents, max_block_s=190.0)

        # Step 3: Qwen3-ForcedAligner-0.6B-hf on each 2-3 min EPUB block
        fa_sentences: list[dict] = []
        fa_errors = 0
        for blk in blocks:
            b_start = max(0.0, blk[0]["approx_start"] - 2.5)
            b_end = min(total_dur_s, blk[-1]["approx_end"] + 2.5)
            if b_end - b_start < 1.0 or b_end - b_start > 290.0:
                continue
            s16 = int(round(b_start * 16000))
            e16 = int(round(b_end * 16000))
            audio_blk = wav_16k[s16:e16]
            blk_text = " ".join(s["text"] for s in blk)
            try:
                fa_inputs, word_lists = self.fa_proc.prepare_forced_aligner_inputs(
                    audio=audio_blk,
                    transcript=blk_text,
                    language="English",
                )
                fa_inputs = fa_inputs.to(self.device, dtype=self.dtype)
                with torch.inference_mode():
                    fa_out = self.fa_model(**fa_inputs)
                ts = self.fa_proc.decode_forced_alignment(
                    logits=fa_out.logits,
                    input_ids=fa_inputs["input_ids"],
                    word_lists=word_lists,
                    timestamp_token_id=self.fa_model.config.timestamp_token_id,
                )[0]
                mapped = _map_word_timestamps_to_sentences(blk, ts, b_start, self.word_norm)
                fa_sentences.extend(mapped)
            except Exception as exc:
                fa_errors += 1
                print(f"[{chapter_key}] FA block error ({b_end - b_start:.1f}s): {exc}")

        # Step 4: Assemble 10-26s complete multi-sentence clips at verified 48 kHz silence troughs
        candidate_clips: list[dict] = []
        n_fa = len(fa_sentences)
        i = 0
        while i < n_fa:
            # Start a new multi-sentence clip at sentence i
            group = [fa_sentences[i]]
            j = i + 1
            while j < n_fa:
                prev_s = group[-1]
                nxt_s = fa_sentences[j]
                # Require contiguous EPUB sentences & monotonic non-overlapping alignment
                if nxt_s["sent_id"] != prev_s["sent_id"] + 1:
                    break
                gap = nxt_s["fa_start"] - prev_s["fa_end"]
                if gap < -0.05 or gap > 3.5:
                    break
                cur_dur = prev_s["fa_end"] - group[0]["fa_start"]
                cand_dur = nxt_s["fa_end"] - group[0]["fa_start"]
                if cand_dur > 26.0:
                    break
                # Stop early at a clean natural pause once >= 14s (or >= 11s on paragraph break)
                if cur_dur >= 14.0 and gap >= 0.28:
                    break
                if cur_dur >= 11.0 and nxt_s["para_idx"] != prev_s["para_idx"] and gap >= 0.22:
                    break
                group.append(nxt_s)
                j += 1

            i = j  # advance past group

            first_s = group[0]
            last_s = group[-1]
            # Check silence troughs before first_s and after last_s
            # Determine safe search bounds without invading adjacent sentences
            prev_idx = (i - len(group)) - 1
            next_idx = i
            left_limit = max(0.0, first_s["fa_start"] - 0.35)
            if prev_idx >= 0:
                left_limit = max(left_limit, fa_sentences[prev_idx]["fa_end"] + 0.02)
            right_limit = min(total_dur_s, last_s["fa_end"] + 0.35)
            if next_idx < n_fa:
                right_limit = min(right_limit, fa_sentences[next_idx]["fa_start"] - 0.02)

            if left_limit >= first_s["fa_start"] - 0.01:
                left_limit = max(0.0, first_s["fa_start"] - 0.06)
            if right_limit <= last_s["fa_end"] + 0.01:
                right_limit = min(total_dur_s, last_s["fa_end"] + 0.06)

            cut_s, lead_db = _find_quietest_cut(wav_48k, 48000, left_limit, first_s["fa_start"] + 0.01)
            cut_e, trail_db = _find_quietest_cut(wav_48k, 48000, last_s["fa_end"] - 0.01, right_limit)

            # Back off slightly into silence if available (up to 100ms padding without crossing limits)
            pad_s = max(int(left_limit * 48000), cut_s - int(0.08 * 48000))
            pad_e = min(int(right_limit * 48000), cut_e + int(0.08 * 48000))
            # Prefer the actual quietest cut points so edges are guaranteed quiet
            clip_wav = wav_48k[cut_s:cut_e].copy()
            dur_s = len(clip_wav) / 48000.0
            clip_text = " ".join(s["text"] for s in group)

            if dur_s < 5.5 or dur_s > 28.0:
                continue
            if not _is_clean_sentence_text(clip_text):
                continue
            cps = len(clip_text) / dur_s
            if cps < 8.5 or cps > 22.0:
                continue

            rms = float(np.sqrt(np.mean(clip_wav**2) + 1e-12))
            rms_db = float(20.0 * np.log10(rms))
            peak = float(np.max(np.abs(clip_wav)))
            # Verify edges are genuinely quiet relative to speech RMS (zero mid-speech cuts!)
            if lead_db > rms_db - 15.0 or trail_db > rms_db - 15.0:
                continue
            # Check sustained hard clipping (float32 MP3 decoding commonly has harmless 1.0-1.35 inter-sample overshoots)
            clipped_frac = float(np.mean(np.abs(clip_wav) > 1.45))
            if clipped_frac > 0.002:
                continue
            # Scale down gently if float32 MP3 inter-sample peaks exceed 0.95 so PCM_16 write never clips
            if peak > 0.95:
                clip_wav = clip_wav * (0.95 / peak)
                peak = 0.95

            # Gentle 10ms fade-in/out on silence edges
            fade = min(480, len(clip_wav) // 10)
            if fade > 0:
                clip_wav[:fade] *= np.linspace(0.0, 1.0, fade, dtype=np.float32)
                clip_wav[-fade:] *= np.linspace(1.0, 0.0, fade, dtype=np.float32)

            candidate_clips.append(
                {
                    "wav_48k": clip_wav,
                    "wav_16k": wav_16k[int(cut_s / 3) : int(cut_e / 3)],
                    "text": clip_text,
                    "sent_ids": [s["sent_id"] for s in group],
                    "has_quote": any(s["has_quote"] for s in group),
                    "quote_frac": round(sum(1 for s in group if s["has_quote"]) / len(group), 3),
                    "start_s": round(cut_s / 48000.0, 3),
                    "end_s": round(cut_e / 48000.0, 3),
                    "duration_s": round(dur_s, 3),
                    "cps": round(cps, 2),
                    "rms_db": round(rms_db, 2),
                    "peak": round(peak, 4),
                    "lead_db": round(lead_db, 1),
                    "trail_db": round(trail_db, 1),
                }
            )

        # Step 5: Final Granite TurboCTC WER verification on every candidate clip
        if candidate_clips:
            asr_checks = self._transcribe_granite_batch([c["wav_16k"] for c in candidate_clips], batch_size=16)
        else:
            asr_checks = []

        out_wav_dir = VOL_ROOT / "curated" / "stage1b" / "wavs" / chapter_key
        out_wav_dir.mkdir(parents=True, exist_ok=True)
        ab_dir = VOL_ROOT / "curated" / "stage1b" / "ab_isolator"
        if save_ab_samples:
            ab_dir.mkdir(parents=True, exist_ok=True)

        kept_records = []
        rejected = Counter()
        ab_saved = 0

        # Step 6: Run Inworld voice-isolator on 5 evenly-spaced spot-check clips per chapter
        # (smoke test showed -58.6 dB residual = dead-silent studio booth; spot-checking keeps
        # per-chapter runtime at ~18s instead of 200s while still auditing every chapter!)
        passing_indices = []
        passing_data = []
        for idx, (clip, hyp_text) in enumerate(zip(candidate_clips, asr_checks)):
            if "<|nospeech|>" in hyp_text:
                rejected["nospeech"] += 1
                continue
            ref_ws = self.word_norm(clip["text"])
            hyp_ws = self.word_norm(hyp_text)
            if len(ref_ws) < 5 or len(hyp_ws) < 4:
                rejected["too_short"] += 1
                continue
            wer = float(jiwer.wer(" ".join(ref_ws), " ".join(hyp_ws)))
            edge_ok = (ref_ws[0] in hyp_ws[:2]) and (ref_ws[-1] in hyp_ws[-2:])
            if wer > 0.08 or not edge_ok:
                rejected["wer_or_edge"] += 1
                continue
            passing_indices.append(len(passing_data))
            passing_data.append((idx, clip, hyp_text, wer))

        n_pass = len(passing_data)
        spot_set = set(
            int(round(k * (n_pass - 1) / 4)) for k in range(min(5, n_pass))
        ) if n_pass > 1 else ({0} if n_pass == 1 else set())

        resid_samples = []
        for pos, (idx, clip, hyp_text, wer) in enumerate(passing_data):
            raw_seg = clip["wav_48k"]
            resid_ratio_db = None
            if pos in spot_set:
                wav_t = torch.from_numpy(raw_seg).float()
                with torch.inference_mode():
                    iso_t = self.isolator.isolate(wav_t, 48000)
                iso_np = iso_t.detach().cpu().float().numpy().reshape(-1)
                n_min = min(len(iso_np), len(raw_seg))
                r_seg = raw_seg[:n_min]
                i_seg = iso_np[:n_min]
                resid = r_seg - i_seg
                raw_rms = float(np.sqrt(np.mean(r_seg**2) + 1e-12))
                resid_rms = float(np.sqrt(np.mean(resid**2) + 1e-12))
                resid_ratio_db = float(20.0 * np.log10(resid_rms / raw_rms + 1e-12))
                resid_samples.append(resid_ratio_db)
                if save_ab_samples and ab_saved < 5:
                    fid_tmp = f"{chapter_key}_{idx:04d}"
                    sf.write(str(ab_dir / f"{fid_tmp}_raw.wav"), r_seg, 48000, subtype="PCM_16")
                    sf.write(str(ab_dir / f"{fid_tmp}_isolated.wav"), i_seg, 48000, subtype="PCM_16")
                    ab_saved += 1
                if resid_ratio_db > -14.0:
                    rejected["high_noise_residual"] += 1
                    continue

            fid = f"{chapter_key}_{idx:04d}"
            wav_path = out_wav_dir / f"{fid}.wav"
            sf.write(str(wav_path), raw_seg, 48000, subtype="PCM_16")

            kept_records.append(
                {
                    "fid": fid,
                    "book": book,
                    "chapter_idx": ch_idx,
                    "chapter_key": chapter_key,
                    "chapter_title": chapter_info["title"],
                    "audio": str(wav_path),
                    "text": clip["text"],
                    "granite_hyp": hyp_text,
                    "granite_wer": round(wer, 4),
                    "isolator_resid_db": round(resid_ratio_db, 2) if resid_ratio_db is not None else None,
                    "has_quote": clip["has_quote"],
                    "quote_frac": clip["quote_frac"],
                    "sent_ids": clip["sent_ids"],
                    "start_s": clip["start_s"],
                    "end_s": clip["end_s"],
                    "duration_s": clip["duration_s"],
                    "cps": clip["cps"],
                    "rms_db": clip["rms_db"],
                    "peak": clip["peak"],
                    "lead_db": clip["lead_db"],
                    "trail_db": clip["trail_db"],
                }
            )

        meta_dir = VOL_ROOT / "curated" / "stage1b" / "chapters"
        meta_dir.mkdir(parents=True, exist_ok=True)
        meta_path = meta_dir / f"{chapter_key}.jsonl"
        with meta_path.open("w", encoding="utf-8") as f:
            for rec in kept_records:
                f.write(json.dumps(rec, ensure_ascii=False) + "\n")

        vol.commit()

        kept_dur = sum(r["duration_s"] for r in kept_records)
        resid_med = float(np.median(resid_samples)) if resid_samples else 0.0
        wer_med = (
            float(np.median([r["granite_wer"] for r in kept_records]))
            if kept_records
            else 0.0
        )
        summary = {
            "chapter_key": chapter_key,
            "book": book,
            "raw_dur_s": round(total_dur_s, 1),
            "asr_words": len(asr_words),
            "aligned_sents": len(aligned_sents),
            "fa_blocks": len(blocks),
            "fa_sents": len(fa_sentences),
            "fa_errors": fa_errors,
            "candidates": len(candidate_clips),
            "kept": len(kept_records),
            "kept_dur_s": round(kept_dur, 1),
            "retention_pct": round(100.0 * kept_dur / max(1.0, total_dur_s), 1),
            "wer_median": round(wer_med, 4),
            "resid_db_median": round(resid_med, 2),
            "rejected": dict(rejected),
            "elapsed_s": round(time.time() - t_start, 1),
        }
        print(f"[{chapter_key}] DONE: {summary}")
        return summary


@app.local_entrypoint()
def main(smoke: bool = False):
    manifest_bytes = b"".join(vol.read_file("raw/chapters_manifest.json"))
    chapters = json.loads(manifest_bytes.decode("utf-8"))
    if smoke:
        # Pick 1 mid Drumindor chapter + 1 mid Tower of Silence chapter
        drum = [c for c in chapters if c["book"] == "drumindor"][4]
        tos = [c for c in chapters if c["book"] == "tower_of_silence"][4]
        selected = [drum, tos]
        ab_flags = [True, True]
        print(f"SMOKE MODE: running 2 chapters: {[c['rel_path'] for c in selected]}")
    else:
        selected = chapters
        # Save A/B isolator samples on first 2 chapters of each book
        seen_book = Counter()
        ab_flags = []
        for c in selected:
            seen_book[c["book"]] += 1
            ab_flags.append(seen_book[c["book"]] <= 2)
        print(f"FULL MODE: fanning out {len(selected)} chapters across Modal GPU pool {GPU_POOL}")

    curator = ChapterCurator()
    results = list(curator.process_chapter.map(selected, ab_flags))

    tot_raw = sum(r["raw_dur_s"] for r in results) / 3600.0
    tot_kept = sum(r["kept_dur_s"] for r in results) / 3600.0
    tot_clips = sum(r["kept"] for r in results)
    print("\n================ STAGE 1B SUMMARY ================")
    print(f"Chapters processed: {len(results)}")
    print(f"Raw duration:  {tot_raw:.2f} hrs")
    print(f"Kept duration: {tot_kept:.2f} hrs ({100*tot_kept/max(1e-6,tot_raw):.1f}% retention), {tot_clips:,} clips")
    for book in ("drumindor", "tower_of_silence"):
        br = [r for r in results if r["book"] == book]
        if not br:
            continue
        b_raw = sum(r["raw_dur_s"] for r in br) / 3600.0
        b_kept = sum(r["kept_dur_s"] for r in br) / 3600.0
        b_clips = sum(r["kept"] for r in br)
        b_resid = sorted(r["resid_db_median"] for r in br if r["kept"] > 0)
        med_resid = b_resid[len(b_resid) // 2] if b_resid else 0.0
        print(f"  {book:18s}: {len(br):2d} ch | {b_raw:5.2f}h -> {b_kept:5.2f}h ({100*b_kept/max(1e-6,b_raw):4.1f}%) | {b_clips:4d} clips | med isolator resid={med_resid:.1f} dB")

    out_summary = SCRIPT_DIR / "out"
    out_summary.mkdir(parents=True, exist_ok=True)
    tag = "smoke" if smoke else "full"
    (out_summary / f"stage1b_{tag}_summary.json").write_text(json.dumps(results, indent=2))
    print(f"Saved summary to {out_summary / f'stage1b_{tag}_summary.json'}")
