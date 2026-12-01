"""Stage 1B: Japanese VTuber stream curation on Modal (Qwen3-ASR-1.7B + ForcedAligner + Parakeet-JA).

Two-image architecture (zero dependency conflicts between qwen-asr and NeMo):
  1. MarineStreamCurator (qwen_curate_image):
     - Decode 48 kHz mono + 16 kHz mono; split into ~16-28s silence-anchored windows.
     - Strip stream BGM / clicks / mic noise at native 48 kHz with inworld/voice-isolator.
       (In --smoke mode, also runs htdemucs on 3 sample clips to export Raw vs Inworld vs Demucs A/B/C.)
     - Transcribe & force-align in one pass with Qwen/Qwen3-ASR-1.7B + Qwen/Qwen3-ForcedAligner-0.6B
       (language="Japanese", return_time_stamps=True) for native Japanese punctuation + ms timestamps.
     - Slice 4.5-22s complete sentence/clause utterances strictly at quietest 20ms 48 kHz silence troughs.
  2. ParakeetJapaneseVerifier (parakeet_verify_image):
     - Cross-check every candidate clip independently with nvidia/parakeet-tdt_ctc-0.6b-ja
       (FastConformer TDT+CTC trained on 35k hrs ReazonSpeech, zero LLM hallucination).
     - Convert both Qwen3-ASR and Parakeet-JA transcripts to normalized hiragana readings via
       fugashi + unidic-lite + jaconv, and filter strictly on phonetic reading CER + edge-mora lock.

Usage:
  modal run modal_curate_marine.py --smoke              # 1 stream (eDW-lFiu3PY) + A/B isolator + audition re-score
  modal run modal_curate_marine.py                      # All 29 streams in parallel
"""

from __future__ import annotations

import json
import math
import os
import re
import subprocess
import tempfile
import time
from collections import Counter
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
LOCAL_OUT_DIR = SCRIPT_DIR / "out" / "curate_smoke"
LOCAL_AUDITION_DIR = SCRIPT_DIR / "out" / "audition"
LOCAL_MANIFEST_PATH = Path("/Volumes/macklin-ssd/datasets/marine-raw/manifest.json")

app = modal.App("marine-dots-curate")
vol = modal.Volume.from_name("tts-marine", create_if_missing=True)

VOL_ROOT = Path("/vol")
GPU_POOL = ["L40S", "H100", "A100-80GB", "H200"]

qwen_curate_image = (
    modal.Image.debian_slim(python_version="3.12")
    .apt_install("ffmpeg", "git", "libsndfile1", "sox", "libsox-dev", "build-essential")
    .run_commands(
        "pip install --upgrade pip",
        "pip install torch==2.8.0 torchaudio==2.8.0",
        "pip install qwen-asr inworld-voice-isolation pyloudnorm scipy soundfile numpy fugashi unidic-lite jaconv",
        "pip install --no-deps demucs && pip install dora-search julius openunmix submitit treetable sphn lameenc",
    )
    .run_commands("pip install einops")
)

parakeet_verify_image = (
    modal.Image.debian_slim(python_version="3.12")
    .apt_install("ffmpeg", "git", "libsndfile1", "sox", "build-essential")
    .run_commands(
        "pip install --upgrade pip",
        "pip install torch==2.8.0 torchaudio==2.8.0",
        "pip install 'nemo_toolkit[asr]' fugashi unidic-lite jaconv soundfile scipy",
    )
)


# ---------------------------------------------------------------------------
# Pure Python / NumPy helpers (shared across images)
# ---------------------------------------------------------------------------

_JP_CHAR_RE = re.compile(r"[\u3040-\u309F\u30A0-\u30FF\u4E00-\u9FFF]")
_PUNCT_STRIP_RE = re.compile(
    r"[\s\u3000、。，．！？!?「」『』（）()［］\[\]【】…・〜～ー\-―—\"'`.,:;／/♪♡♥★☆]+"
)
_SENT_END_CHARS = set("。！？!?")
_CLAUSE_BREAK_CHARS = set("、,…")

MARINE_ASR_CONTEXT = (
    "宝鐘マリン、マリン、船長、ホロライブ、一味、あほーい、パワプロ、"
    "兎田ぺこら、ぺこら、白銀ノエル、ノエル、不知火フレア、フレア、"
    "白上フブキ、大空スバル、博衣こより、ホロライブ3期生"
)


def _arabic_int_to_jp(n: int) -> str:
    """Convert non-negative integer to standard Japanese kanji/kana reading form for fugashi."""
    if n == 0:
        return "ゼロ"
    if n >= 100_000_000:
        return "".join("〇一二三四五六七八九"[int(d)] for d in str(n))
    digits = "〇一二三四五六七八九"

    def _under_10000(x: int) -> str:
        out = []
        for unit_val, unit_ch in ((1000, "千"), (100, "百"), (10, "十")):
            q, x = divmod(x, unit_val)
            if q > 0:
                if q > 1:
                    out.append(digits[q])
                out.append(unit_ch)
        if x > 0:
            out.append(digits[x])
        return "".join(out)

    man, rem = divmod(n, 10000)
    parts = []
    if man > 0:
        parts.append(_under_10000(man) + "万")
    if rem > 0:
        parts.append(_under_10000(rem))
    return "".join(parts)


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


def _silence_split_windows(
    wav_48k,
    sr: int = 48000,
    min_s: float = 16.0,
    target_s: float = 24.0,
    max_s: float = 29.0,
) -> list[tuple[int, int]]:
    """Split a long mono audio array into ~16-29s windows cutting at quietest 40ms frames."""
    import numpy as np

    n = len(wav_48k)
    fl = int(sr * 0.04)  # 40ms frames
    nf = n // fl
    if nf == 0:
        return []
    frames = wav_48k[: nf * fl].reshape(nf, fl)
    frms = np.sqrt(np.mean(frames * frames, axis=1) + 1e-12)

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
        seg_rms = frms[lo:hi]
        seg_db = 20.0 * np.log10(seg_rms + 1e-12)
        rel = np.arange(lo, hi) - (cur + tgt_f)
        score = seg_db + 0.015 * np.abs(rel)
        best = lo + int(np.argmin(score))
        windows.append((cur * fl, best * fl))
        cur = best
    return windows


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
        rms_db = float(20.0 * np.log10(np.sqrt(np.mean(seg * seg) + 1e-12))) if len(seg) else -100.0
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


def _levenshtein(a: str, b: str) -> int:
    if a == b:
        return 0
    if not a:
        return len(b)
    if not b:
        return len(a)
    if len(a) < len(b):
        a, b = b, a
    prev = list(range(len(b) + 1))
    for ca in a:
        curr = [prev[0] + 1]
        for j, cb in enumerate(b, 1):
            cost = 0 if ca == cb else 1
            curr.append(min(curr[-1] + 1, prev[j] + 1, prev[j - 1] + cost))
        prev = curr
    return prev[-1]


def _text_to_reading_hira(text: str, tagger) -> str:
    """Convert Japanese text into normalized phonetic hiragana for fair cross-ASR comparison."""
    import jaconv

    text_norm = jaconv.z2h(text, kana=False, digit=True, ascii=True)
    # Normalize Arabic integers (e.g. 4周年 -> 四周年, 0位 -> ゼロ位) so Qwen kanji vs Parakeet digits match
    text_norm = re.sub(r"\d+", lambda m: _arabic_int_to_jp(int(m.group(0))), text_norm)
    parts: list[str] = []
    for tok in tagger(text_norm):
        surf = tok.surface
        if not surf or _PUNCT_STRIP_RE.fullmatch(surf):
            continue
        pron = getattr(tok.feature, "pron", None)
        kana = getattr(tok.feature, "kana", None)
        val = None
        for cand in (pron, kana):
            if cand and cand != "*":
                val = cand
                break
        if val is None:
            val = surf
        parts.append(val)
    joined = "".join(parts)
    hira = jaconv.kata2hira(joined).lower()
    # Normalize minor orthographic / long-vowel variations for phonetic reading comparison
    hira = _PUNCT_STRIP_RE.sub("", hira)
    hira = hira.replace("づ", "ず").replace("ぢ", "じ").replace("を", "お")
    return hira


def _is_clean_jp_text(text: str) -> bool:
    t = text.strip()
    if len(t) < 14:
        return False
    jp_chars = _JP_CHAR_RE.findall(t)
    if len(jp_chars) < 12:
        return False
    # Reject gibberish / repeated laughter / filler loops (e.g. ああああああ or ハハハハハ)
    if re.search(r"(.)\1{5,}", t):
        return False
    if re.search(r"(.{2,4})\1{3,}", t):
        return False
    if "♪" in t or "♫" in t:
        return False
    return True


def _segment_window_from_timestamps(
    text: str,
    time_stamps: list,
    win_dur_s: float,
) -> list[dict]:
    """Map Qwen3-ForcedAligner word/token timestamps onto punctuated Japanese text
    and return atomic sentence/clause spans with exact start/end times."""
    if not text.strip() or not time_stamps:
        return []

    # Build character-to-timestamp mapping by linearly matching each aligner item's
    # non-whitespace/non-punct text against the punctuated transcript.
    clean_text = text.strip()
    n_txt = len(clean_text)

    # Align each timestamp unit to a character span [c_start, c_end) in clean_text
    unit_spans: list[dict] = []
    cursor = 0
    for ts in time_stamps:
        u_txt = str(getattr(ts, "text", "") or "").strip()
        t0 = float(getattr(ts, "start_time", 0.0))
        t1 = float(getattr(ts, "end_time", t0))
        if not u_txt:
            continue
        # Strip punctuation from unit when searching in clean_text
        u_core = _PUNCT_STRIP_RE.sub("", u_txt)
        if not u_core:
            continue
        pos = clean_text.find(u_core, cursor)
        if pos == -1:
            # Fuzzy fallback: advance over punct and match first char within next 8 chars
            search_end = min(n_txt, cursor + 12)
            pos = clean_text.find(u_core[0], cursor, search_end)
            if pos == -1:
                continue
            end_pos = min(n_txt, pos + len(u_core))
        else:
            end_pos = pos + len(u_core)
        unit_spans.append(
            {
                "c_start": pos,
                "c_end": end_pos,
                "t_start": max(0.0, t0),
                "t_end": min(win_dur_s, max(t0, t1)),
                "text": u_core,
            }
        )
        cursor = end_pos

    if not unit_spans:
        return []

    # Group units into atomic sentence/clause spans.
    # A boundary happens after unit k if:
    #   - clean_text between unit[k].c_end and unit[k+1].c_start contains a sentence ender (。！？), OR
    #   - there is a clear acoustic pause >= 0.40s after a clause mark (、,…) or >= 0.65s anywhere.
    atoms: list[dict] = []
    grp_start_idx = 0
    for k in range(len(unit_spans)):
        is_last = k == len(unit_spans) - 1
        c_end = unit_spans[k]["c_end"]
        nxt_c_start = unit_spans[k + 1]["c_start"] if not is_last else n_txt
        between = clean_text[c_end:nxt_c_start]
        gap = (unit_spans[k + 1]["t_start"] - unit_spans[k]["t_end"]) if not is_last else 9.9

        has_sent_end = any(ch in _SENT_END_CHARS for ch in between)
        has_clause = any(ch in _CLAUSE_BREAK_CHARS for ch in between)
        # Require a real acoustic pause >= 0.08s on sentence ends so we never slice mid-word (e.g. は|い)
        split_here = is_last or (has_sent_end and gap >= 0.08) or (has_clause and gap >= 0.35) or (gap >= 0.65)

        if split_here:
            first_u = unit_spans[grp_start_idx]
            last_u = unit_spans[k]
            # Include trailing punctuation belonging to this sentence/clause
            seg_c0 = first_u["c_start"]
            # Pull in opening quote/bracket immediately preceding seg_c0 if present
            if seg_c0 > 0 and clean_text[seg_c0 - 1] in "「『（([":
                seg_c0 -= 1
            seg_c1 = last_u["c_end"]
            while seg_c1 < nxt_c_start and clean_text[seg_c1] in "。！？!?、,…」』）)]":
                seg_c1 += 1
            seg_txt = clean_text[seg_c0:seg_c1].strip()
            if seg_txt:
                atoms.append(
                    {
                        "text": seg_txt,
                        "t_start": first_u["t_start"],
                        "t_end": last_u["t_end"],
                        "ends_sentence": has_sent_end or is_last,
                        "gap_after": 0.0 if is_last else max(0.0, gap),
                    }
                )
            grp_start_idx = k + 1

    return atoms


# ---------------------------------------------------------------------------
# Stage 1B-1: Voice isolation + Qwen3-ASR-1.7B + Qwen3-ForcedAligner-0.6B
# ---------------------------------------------------------------------------

@app.cls(
    image=qwen_curate_image,
    gpu=GPU_POOL,
    cpu=4,
    memory=32768,
    timeout=5400,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
    max_containers=5,
)
class MarineStreamCurator:
    @modal.enter()
    def load_models(self):
        import torch
        from inworld import voice_isolation
        from qwen_asr import Qwen3ASRModel

        self.device = "cuda"
        t0 = time.time()
        print("Loading Qwen/Qwen3-ASR-1.7B + Qwen/Qwen3-ForcedAligner-0.6B ...", flush=True)
        self.asr = Qwen3ASRModel.from_pretrained(
            "Qwen/Qwen3-ASR-1.7B",
            dtype=torch.bfloat16,
            device_map="cuda:0",
            max_inference_batch_size=16,
            max_new_tokens=512,
            forced_aligner="Qwen/Qwen3-ForcedAligner-0.6B",
            forced_aligner_kwargs=dict(
                dtype=torch.bfloat16,
                device_map="cuda:0",
            ),
        )
        print("Loading inworld/voice-isolator (48 kHz) ...", flush=True)
        self.isolator = voice_isolation.VoiceIsolator("inworld/voice-isolator", device=self.device)
        print(f"MarineStreamCurator models ready in {time.time() - t0:.1f}s", flush=True)

    @modal.method()
    def transcribe_audition_clips(self, wav_map: dict[str, bytes]) -> dict[str, str]:
        import io
        import soundfile as sf
        from scipy.signal import resample_poly

        ids = sorted(wav_map.keys())
        audio_inputs = []
        for k in ids:
            wav, sr = sf.read(io.BytesIO(wav_map[k]), dtype="float32")
            if wav.ndim > 1:
                wav = wav.mean(axis=1)
            if sr == 48000:
                wav = resample_poly(wav, 1, 3).astype("float32")
                sr = 16000
            audio_inputs.append((wav, sr))
        res = self.asr.transcribe(
            audio=audio_inputs,
            language=["Japanese"] * len(ids),
            return_time_stamps=False,
        )
        return {k: r.text.strip() for k, r in zip(ids, res)}

    @modal.method()
    def process_stream(self, stream_info: dict, save_ab_samples: bool = False) -> dict:
        import numpy as np
        import soundfile as sf
        import torch
        from scipy.signal import resample_poly

        t_start = time.time()
        vol.reload()

        vid = stream_info["id"]
        title = stream_info.get("title", vid)
        raw_path = VOL_ROOT / "raw" / f"{vid}.webm"
        if not raw_path.is_file():
            cands = list((VOL_ROOT / "raw").rglob(f"{vid}.*"))
            if not cands:
                raise FileNotFoundError(f"Missing raw stream on volume under /vol/raw: {vid}")
            raw_path = cands[0]

        print(f"[{vid}] Decoding 48 kHz mono from {raw_path.name} ...", flush=True)
        wav_48k = _decode_mono_f32(raw_path, 48000)
        total_dur_s = len(wav_48k) / 48000.0
        windows = _silence_split_windows(wav_48k, 48000, min_s=16.0, target_s=24.0, max_s=28.0)
        print(f"[{vid}] Duration={total_dur_s/3600:.2f}h, {len(windows)} coarse windows", flush=True)

        # Step 1: Isolate speech at native 48 kHz with inworld/voice-isolator on non-silent windows
        active_windows = []
        skipped_silent = 0
        t_iso = time.time()
        for wi, (s48, e48) in enumerate(windows):
            raw_seg = wav_48k[s48:e48]
            raw_rms = float(np.sqrt(np.mean(raw_seg * raw_seg) + 1e-12))
            raw_db = float(20.0 * np.log10(raw_rms))
            if raw_db < -42.0 or len(raw_seg) < 48000 * 3:
                skipped_silent += 1
                continue
            with torch.inference_mode():
                iso_t = self.isolator.isolate(torch.from_numpy(raw_seg).float(), 48000)
            iso_np = iso_t.detach().cpu().float().numpy().reshape(-1)
            n_min = min(len(iso_np), len(raw_seg))
            raw_seg = raw_seg[:n_min]
            iso_np = iso_np[:n_min]
            iso_rms = float(np.sqrt(np.mean(iso_np * iso_np) + 1e-12))
            iso_db = float(20.0 * np.log10(iso_rms))
            if iso_db < -38.0:
                skipped_silent += 1
                continue
            resid = raw_seg - iso_np
            resid_rms = float(np.sqrt(np.mean(resid * resid) + 1e-12))
            bgm_resid_db = float(20.0 * np.log10(resid_rms / (raw_rms + 1e-12) + 1e-12))
            iso_16k = resample_poly(iso_np, 1, 3).astype(np.float32)
            active_windows.append(
                {
                    "wi": wi,
                    "s48": s48,
                    "e48": s48 + n_min,
                    "win_dur_s": n_min / 48000.0,
                    "raw_48k": raw_seg,
                    "iso_48k": iso_np,
                    "iso_16k": iso_16k,
                    "raw_db": raw_db,
                    "iso_db": iso_db,
                    "bgm_resid_db": bgm_resid_db,
                }
            )
            if (wi + 1) % 40 == 0 or wi + 1 == len(windows):
                print(
                    f"[{vid}] Voice isolation {wi+1}/{len(windows)} windows "
                    f"({len(active_windows)} active, {time.time()-t_iso:.1f}s)",
                    flush=True,
                )

        # Optional A/B/C comparison (Raw vs Inworld vs Demucs) on 3 speech-rich mid-stream windows
        ab_triplets: list[dict] = []
        if save_ab_samples and len(active_windows) >= 10:
            ab_dir = VOL_ROOT / "curated" / "stage1b" / "ab_isolator" / vid
            ab_dir.mkdir(parents=True, exist_ok=True)
            pick_idxs = [
                len(active_windows) // 4,
                len(active_windows) // 2,
                (3 * len(active_windows)) // 4,
            ]
            tmp_d = Path(tempfile.mkdtemp(prefix="demucs_ab_"))
            for pi, idx in enumerate(pick_idxs, 1):
                w = active_windows[idx]
                # Take first 12s of the window for crisp listening comparison
                n12 = min(len(w["raw_48k"]), 48000 * 12)
                raw12 = w["raw_48k"][:n12]
                inw12 = w["iso_48k"][:n12]
                in_p = tmp_d / f"ab_{pi}.wav"
                sf.write(str(in_p), raw12, 48000, subtype="PCM_16")
                p_raw = ab_dir / f"ab_{pi}_raw.wav"
                p_inw = ab_dir / f"ab_{pi}_inworld.wav"
                p_dem = ab_dir / f"ab_{pi}_demucs.wav"
                sf.write(str(p_raw), raw12, 48000, subtype="PCM_16")
                sf.write(str(p_inw), inw12, 48000, subtype="PCM_16")
                dem_ok = False
                proc_dem = subprocess.run(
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
                        str(tmp_d / "out"),
                        str(in_p),
                    ],
                    capture_output=True,
                    text=True,
                )
                if proc_dem.returncode == 0:
                    dem_wav, dem_sr = sf.read(str(tmp_d / "out" / "htdemucs" / f"ab_{pi}" / "vocals.wav"), dtype="float32")
                    if dem_wav.ndim > 1:
                        dem_wav = dem_wav.mean(axis=1)
                    if dem_sr != 48000:
                        g = math.gcd(48000, dem_sr)
                        dem_wav = resample_poly(dem_wav, 48000 // g, dem_sr // g).astype(np.float32)
                    sf.write(str(p_dem), dem_wav[:n12], 48000, subtype="PCM_16")
                    dem_ok = True
                else:
                    print(f"[{vid}] Optional Demucs A/B failed: {proc_dem.stderr[-400:]}", flush=True)
                ab_triplets.append(
                    {
                        "name": f"ab_{pi}",
                        "start_s": round(w["s48"] / 48000.0, 1),
                        "bgm_resid_db": round(w["bgm_resid_db"], 2),
                        "raw": str(p_raw),
                        "inworld": str(p_inw),
                        "demucs": str(p_dem) if dem_ok else "",
                    }
                )
            print(f"[{vid}] Saved {len(ab_triplets)} Raw/Inworld/Demucs A/B/C samples", flush=True)

        # Step 2: Batched Qwen3-ASR-1.7B + Qwen3-ForcedAligner-0.6B on all active windows
        print(f"[{vid}] Running Qwen3-ASR-1.7B + ForcedAligner on {len(active_windows)} windows ...", flush=True)
        t_asr = time.time()
        asr_results = []
        batch_sz = 12
        for b0 in range(0, len(active_windows), batch_sz):
            batch = active_windows[b0 : b0 + batch_sz]
            audio_inputs = [(w["iso_16k"], 16000) for w in batch]
            try:
                res = self.asr.transcribe(
                    audio=audio_inputs,
                    context=[MARINE_ASR_CONTEXT] * len(batch),
                    language=["Japanese"] * len(batch),
                    return_time_stamps=True,
                )
                asr_results.extend(res)
            except Exception as exc:
                print(f"[{vid}] Batch ASR fallback ({b0}..{b0+len(batch)}): {exc}", flush=True)
                for w in batch:
                    try:
                        r1 = self.asr.transcribe(
                            audio=[(w["iso_16k"], 16000)],
                            context=[MARINE_ASR_CONTEXT],
                            language=["Japanese"],
                            return_time_stamps=True,
                        )[0]
                        asr_results.append(r1)
                    except Exception:
                        asr_results.append(None)
            if (b0 + len(batch)) % 48 == 0 or b0 + len(batch) == len(active_windows):
                print(
                    f"[{vid}] Qwen3-ASR {b0+len(batch)}/{len(active_windows)} windows ({time.time()-t_asr:.1f}s)",
                    flush=True,
                )

        # Step 3: Slice clean 4.5-22s utterances strictly at 48 kHz silence troughs
        out_wav_dir = VOL_ROOT / "curated" / "stage1b" / "wavs" / vid
        out_wav_dir.mkdir(parents=True, exist_ok=True)
        cand_dir = VOL_ROOT / "curated" / "stage1b" / "candidates"
        cand_dir.mkdir(parents=True, exist_ok=True)

        candidates = []
        rejected = Counter()
        clip_idx = 0

        for w, r in zip(active_windows, asr_results):
            if r is None or not getattr(r, "text", "").strip():
                rejected["empty_asr"] += 1
                continue
            if getattr(r, "language", "Japanese") not in ("Japanese", "ja", None, ""):
                rejected["non_japanese"] += 1
                continue

            atoms = _segment_window_from_timestamps(r.text, r.time_stamps or [], w["win_dur_s"])
            if not atoms:
                rejected["no_alignment"] += 1
                continue

            # Greedily merge consecutive atoms into 4.5-20s complete multi-sentence utterances
            iso_48k = w["iso_48k"]
            win_dur_s = w["win_dur_s"]
            n_a = len(atoms)
            i = 0
            while i < n_a:
                grp = [atoms[i]]
                j = i + 1
                while j < n_a:
                    prev_a = grp[-1]
                    nxt_a = atoms[j]
                    gap = nxt_a["t_start"] - prev_a["t_end"]
                    if gap < -0.05 or gap > 2.2:
                        break
                    cur_dur = prev_a["t_end"] - grp[0]["t_start"]
                    cand_dur = nxt_a["t_end"] - grp[0]["t_start"]
                    if cand_dur > 21.0:
                        break
                    # Stop cleanly at sentence end once >= 8.5s (or >= 12.5s at clause pause)
                    if cur_dur >= 8.5 and prev_a["ends_sentence"] and gap >= 0.18:
                        break
                    if cur_dur >= 12.5 and gap >= 0.35:
                        break
                    grp.append(nxt_a)
                    j += 1

                grp_first_idx = i
                grp_last_idx = j - 1
                i = j

                t0 = grp[0]["t_start"]
                t1 = grp[-1]["t_end"]
                # Safe search bounds around first/last atom without invading neighbor speech
                left_lim = max(0.0, t0 - 0.30)
                if grp_first_idx > 0:
                    left_lim = max(left_lim, atoms[grp_first_idx - 1]["t_end"] + 0.02)
                right_lim = min(win_dur_s, t1 + 0.30)
                if grp_last_idx + 1 < n_a:
                    right_lim = min(right_lim, atoms[grp_last_idx + 1]["t_start"] - 0.02)

                if left_lim >= t0 - 0.01:
                    left_lim = max(0.0, t0 - 0.06)
                if right_lim <= t1 + 0.01:
                    right_lim = min(win_dur_s, t1 + 0.06)

                cut_s, lead_db = _find_quietest_cut(iso_48k, 48000, left_lim, min(win_dur_s, t0 + 0.02))
                cut_e, trail_db = _find_quietest_cut(iso_48k, 48000, max(0.0, t1 - 0.02), right_lim)
                if cut_e <= cut_s:
                    rejected["bad_bounds"] += 1
                    continue

                seg = iso_48k[cut_s:cut_e].copy()
                dur_s = len(seg) / 48000.0
                clip_text = "".join(a["text"] for a in grp).strip()

                if dur_s < 4.0 or dur_s > 24.0:
                    rejected["duration"] += 1
                    continue
                if not _is_clean_jp_text(clip_text):
                    rejected["text_filter"] += 1
                    continue
                n_jp = len(_JP_CHAR_RE.findall(clip_text))
                cps = n_jp / dur_s
                if cps < 2.5 or cps > 13.5:
                    rejected["cps"] += 1
                    continue

                rms = float(np.sqrt(np.mean(seg * seg) + 1e-12))
                rms_db = float(20.0 * np.log10(rms))
                peak = float(np.max(np.abs(seg)))
                if rms_db < -36.0:
                    rejected["too_quiet"] += 1
                    continue
                if lead_db > rms_db - 14.0 or trail_db > rms_db - 14.0:
                    rejected["non_quiet_edge"] += 1
                    continue
                if float(np.mean(np.abs(seg) > 1.35)) > 0.002:
                    rejected["clipped"] += 1
                    continue
                if peak > 0.95:
                    seg = seg * (0.95 / peak)
                    peak = 0.95

                # Gentle 10ms fade-in/out on quiet silence edges
                fade = min(480, len(seg) // 10)
                if fade > 0:
                    seg[:fade] *= np.linspace(0.0, 1.0, fade, dtype=np.float32)
                    seg[-fade:] *= np.linspace(1.0, 0.0, fade, dtype=np.float32)

                fid = f"{vid}_{clip_idx:04d}"
                clip_idx += 1
                wav_path = out_wav_dir / f"{fid}.wav"
                sf.write(str(wav_path), seg, 48000, subtype="PCM_16")

                abs_start = (w["s48"] + cut_s) / 48000.0
                abs_end = (w["s48"] + cut_e) / 48000.0
                candidates.append(
                    {
                        "fid": fid,
                        "stream_id": vid,
                        "stream_title": title,
                        "audio": str(wav_path),
                        "text": clip_text,
                        "start_s": round(abs_start, 3),
                        "end_s": round(abs_end, 3),
                        "duration_s": round(dur_s, 3),
                        "n_jp_chars": n_jp,
                        "cps": round(cps, 2),
                        "rms_db": round(rms_db, 2),
                        "peak": round(peak, 4),
                        "lead_db": round(lead_db, 1),
                        "trail_db": round(trail_db, 1),
                        "win_bgm_resid_db": round(w["bgm_resid_db"], 2),
                    }
                )

        cand_jsonl = cand_dir / f"{vid}.jsonl"
        with cand_jsonl.open("w", encoding="utf-8") as f:
            for c in candidates:
                f.write(json.dumps(c, ensure_ascii=False) + "\n")
        vol.commit()

        cand_hrs = sum(c["duration_s"] for c in candidates) / 3600.0
        summary = {
            "stream_id": vid,
            "stream_title": title,
            "raw_dur_hrs": round(total_dur_s / 3600.0, 3),
            "coarse_windows": len(windows),
            "active_windows": len(active_windows),
            "skipped_silent_windows": skipped_silent,
            "candidate_clips": len(candidates),
            "candidate_hrs": round(cand_hrs, 3),
            "candidate_yield_pct": round(100.0 * cand_hrs / max(total_dur_s / 3600.0, 1e-6), 1),
            "rejected_stage1": dict(rejected),
            "ab_triplets": ab_triplets,
            "elapsed_s": round(time.time() - t_start, 1),
        }
        print(f"[{vid}] Stage 1B-1 DONE: {json.dumps(summary, ensure_ascii=False)}", flush=True)
        return summary


# ---------------------------------------------------------------------------
# Stage 1B-2: Independent cross-ASR verification with nvidia/parakeet-tdt_ctc-0.6b-ja
# ---------------------------------------------------------------------------

@app.cls(
    image=parakeet_verify_image,
    gpu=["L40S", "H100", "A100-80GB", "A10G"],
    cpu=4,
    memory=24576,
    timeout=3600,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
    max_containers=4,
)
class ParakeetJapaneseVerifier:
    @modal.enter()
    def load_models(self):
        import fugashi
        import nemo.collections.asr as nemo_asr

        t0 = time.time()
        print("Loading nvidia/parakeet-tdt_ctc-0.6b-ja ...", flush=True)
        self.model = nemo_asr.models.ASRModel.from_pretrained("nvidia/parakeet-tdt_ctc-0.6b-ja")
        self.model.eval()
        self.tagger = fugashi.Tagger()
        print(f"Parakeet-JA ready in {time.time() - t0:.1f}s", flush=True)

    def _transcribe_16k_wavs(self, wav_paths: list[str], batch_size: int = 32) -> list[str]:
        hyps = self.model.transcribe(wav_paths, batch_size=batch_size, verbose=False)
        if isinstance(hyps, tuple):
            hyps = hyps[0]
        return [str(getattr(h, "text", h)).strip() for h in hyps]

    @modal.method()
    def transcribe_audition_clips(self, wav_map: dict[str, bytes]) -> dict[str, str]:
        import io
        import soundfile as sf
        from scipy.signal import resample_poly

        ids = sorted(wav_map.keys())
        tmp_d = Path(tempfile.mkdtemp(prefix="parakeet_aud_"))
        paths = []
        for k in ids:
            wav, sr = sf.read(io.BytesIO(wav_map[k]), dtype="float32")
            if wav.ndim > 1:
                wav = wav.mean(axis=1)
            if sr != 16000:
                g = math.gcd(16000, sr)
                wav = resample_poly(wav, 16000 // g, sr // g).astype("float32")
            p = tmp_d / f"{k}.wav"
            sf.write(str(p), wav, 16000, subtype="PCM_16")
            paths.append(str(p))
        texts = self._transcribe_16k_wavs(paths, batch_size=16)
        return dict(zip(ids, texts))

    @modal.method()
    def verify_stream(
        self,
        vid: str,
        max_reading_cer: float = 0.08,
        return_samples: int = 0,
    ) -> dict:
        import soundfile as sf
        from scipy.signal import resample_poly

        t0 = time.time()
        vol.reload()

        cand_path = VOL_ROOT / "curated" / "stage1b" / "candidates" / f"{vid}.jsonl"
        if not cand_path.is_file():
            raise FileNotFoundError(f"Missing candidate manifest: {cand_path}")

        records = [json.loads(line) for line in cand_path.read_text(encoding="utf-8").splitlines() if line.strip()]
        if not records:
            return {"stream_id": vid, "total_candidates": 0, "verified_clips": 0, "verified_hrs": 0.0}

        # Write 16 kHz temp WAVs for Parakeet-JA
        tmp_d = Path(tempfile.mkdtemp(prefix=f"pk_{vid}_"))
        wav16_paths = []
        for r in records:
            w, sr = sf.read(r["audio"], dtype="float32")
            if w.ndim > 1:
                w = w.mean(axis=1)
            w16 = resample_poly(w, 1, 3).astype("float32") if sr == 48000 else w
            p16 = tmp_d / f"{r['fid']}.wav"
            sf.write(str(p16), w16, 16000, subtype="PCM_16")
            wav16_paths.append(str(p16))

        print(f"[{vid}] Running Parakeet-JA on {len(records)} candidate clips ...", flush=True)
        pk_hyps = self._transcribe_16k_wavs(wav16_paths, batch_size=32)

        verified = []
        rejected_examples = []
        rej_counts = Counter()

        for rec, pk_text in zip(records, pk_hyps):
            q_hira = _text_to_reading_hira(rec["text"], self.tagger)
            p_hira = _text_to_reading_hira(pk_text, self.tagger)
            if len(q_hira) < 12 or len(p_hira) < 10:
                rej_counts["too_short_hira"] += 1
                continue
            rcer = _levenshtein(q_hira, p_hira) / max(1, len(q_hira))
            # Edge-mora agreement: tolerate at most 1 casual mora difference at edge while blocking clipped words
            edge_start_ok = (q_hira[:2] in p_hira[:5]) or (_levenshtein(q_hira[:3], p_hira[:3]) <= 1)
            edge_end_ok = (q_hira[-2:] in p_hira[-5:]) or (_levenshtein(q_hira[-3:], p_hira[-3:]) <= 1)
            edge_ok = edge_start_ok and edge_end_ok

            out_rec = dict(rec)
            out_rec["parakeet_hyp"] = pk_text
            out_rec["qwen_hira"] = q_hira
            out_rec["parakeet_hira"] = p_hira
            out_rec["reading_cer"] = round(rcer, 4)
            out_rec["edge_ok"] = edge_ok

            if rcer > max_reading_cer:
                rej_counts["high_reading_cer"] += 1
                if len(rejected_examples) < 12:
                    rejected_examples.append(out_rec)
                continue
            if not edge_ok:
                rej_counts["edge_mismatch"] += 1
                if len(rejected_examples) < 12:
                    rejected_examples.append(out_rec)
                continue

            verified.append(out_rec)

        ver_dir = VOL_ROOT / "curated" / "stage1b" / "verified"
        ver_dir.mkdir(parents=True, exist_ok=True)
        ver_path = ver_dir / f"{vid}.jsonl"
        with ver_path.open("w", encoding="utf-8") as f:
            for r in verified:
                f.write(json.dumps(r, ensure_ascii=False) + "\n")
        vol.commit()

        ver_hrs = sum(r["duration_s"] for r in verified) / 3600.0
        cand_hrs = sum(r["duration_s"] for r in records) / 3600.0
        rcers = [r["reading_cer"] for r in verified]
        mean_rcer = round(sum(rcers) / max(1, len(rcers)), 4) if rcers else 1.0
        cer_le_05 = sum(1 for x in rcers if x <= 0.05)

        sample_wavs = {}
        sample_meta = []
        if return_samples > 0 and verified:
            step = max(1, len(verified) // return_samples)
            picked = verified[::step][:return_samples]
            for r in picked:
                sample_meta.append(r)
                sample_wavs[r["fid"]] = Path(r["audio"]).read_bytes()

        summary = {
            "stream_id": vid,
            "total_candidates": len(records),
            "candidate_hrs": round(cand_hrs, 3),
            "verified_clips": len(verified),
            "verified_hrs": round(ver_hrs, 3),
            "verified_pct_of_candidates": round(100.0 * len(verified) / max(1, len(records)), 1),
            "mean_reading_cer": mean_rcer,
            "clips_reading_cer_le_005": cer_le_05,
            "rejected_parakeet": dict(rej_counts),
            "sample_verified": sample_meta,
            "sample_rejected": rejected_examples[:6],
            "elapsed_s": round(time.time() - t0, 1),
        }
        print(
            f"[{vid}] Parakeet-JA DONE: {len(verified)}/{len(records)} clips verified "
            f"({ver_hrs:.2f}h, mean reading CER={mean_rcer:.4f}, {time.time()-t0:.1f}s)",
            flush=True,
        )
        return {"summary": summary, "sample_wavs": sample_wavs}


@app.function(
    image=qwen_curate_image,
    volumes={str(VOL_ROOT): vol},
    timeout=300,
)
def fetch_volume_files(paths: list[str]) -> dict[str, bytes]:
    vol.reload()
    out = {}
    for p in paths:
        fp = Path(p)
        if fp.is_file():
            out[fp.name] = fp.read_bytes()
    return out


@app.local_entrypoint()
def main(smoke: bool = False, stream_id: str = "eDW-lFiu3PY", max_reading_cer: float = 0.08):
    manifest = json.loads(LOCAL_MANIFEST_PATH.read_text(encoding="utf-8"))
    streams = [s for s in manifest["streams"] if s["status"] == "ok"]

    curator = MarineStreamCurator()
    verifier = ParakeetJapaneseVerifier()

    if smoke:
        LOCAL_OUT_DIR.mkdir(parents=True, exist_ok=True)
        target = next((s for s in streams if s["id"] == stream_id), streams[0])
        print(f"=== SMOKE CURATION: {target['id']} ({target['est_hours']}h) ===", flush=True)

        # 1. Also re-transcribe the 6 zero-shot audition WAVs with BOTH Qwen3-ASR-1.7B & Parakeet-JA
        aud_wavs = {}
        if LOCAL_AUDITION_DIR.is_dir():
            for p in sorted(LOCAL_AUDITION_DIR.glob("0*.wav")):
                aud_wavs[p.stem] = p.read_bytes()

        # Kick off stream curation + audition Qwen3-ASR + audition Parakeet-JA in parallel!
        c_call = curator.process_stream.spawn(target, save_ab_samples=True)
        qa_call = curator.transcribe_audition_clips.spawn(aud_wavs) if aud_wavs else None
        pa_call = verifier.transcribe_audition_clips.spawn(aud_wavs) if aud_wavs else None

        s1_summary = c_call.get()
        v_res = verifier.verify_stream.remote(target["id"], max_reading_cer=max_reading_cer, return_samples=6)

        aud_compare = {}
        if qa_call and pa_call:
            q_aud = qa_call.get()
            p_aud = pa_call.get()
            old_summary = json.loads((LOCAL_AUDITION_DIR / "audition_summary.json").read_text(encoding="utf-8"))
            old_by_id = {r["id"]: r for r in old_summary["results"]}
            for k in sorted(aud_wavs.keys()):
                aud_compare[k] = {
                    "target": old_by_id.get(k, {}).get("target_text", ""),
                    "whisper_v3": old_by_id.get(k, {}).get("whisper_ja", ""),
                    "qwen3_asr_1_7b": q_aud.get(k, ""),
                    "parakeet_ja": p_aud.get(k, ""),
                }

        # Download sample curated clips & Raw/Inworld/Demucs A/B/C triplets to local disk
        for fid, data in v_res["sample_wavs"].items():
            (LOCAL_OUT_DIR / f"sample_{fid}.wav").write_bytes(data)

        ab_paths = []
        for trip in s1_summary.get("ab_triplets", []):
            ab_paths.extend([p for p in (trip["raw"], trip["inworld"], trip.get("demucs")) if p])
        if ab_paths:
            ab_bytes = fetch_volume_files.remote(ab_paths)
            ab_local = LOCAL_OUT_DIR / "ab_isolator"
            ab_local.mkdir(parents=True, exist_ok=True)
            for fname, data in ab_bytes.items():
                (ab_local / fname).write_bytes(data)

        report = {
            "stage1_qwen": s1_summary,
            "stage2_parakeet": v_res["summary"],
            "audition_stt_comparison": aud_compare,
        }
        (LOCAL_OUT_DIR / "smoke_report.json").write_text(
            json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8"
        )
        print("\n================ SMOKE CURATION REPORT ================")
        print(json.dumps(report, indent=2, ensure_ascii=False))
        return

    # Full 29-stream parallel fan-out! Sort longest-first for tight load balancing across containers.
    streams_sorted = sorted(streams, key=lambda s: float(s.get("est_hours", 0.0)), reverse=True)
    print(
        f"=== FULL CURATION: {len(streams_sorted)} streams "
        f"({sum(s['est_hours'] for s in streams_sorted):.1f}h raw, longest-first) ===",
        flush=True,
    )
    raw_s1 = list(
        curator.process_stream.map(
            streams_sorted,
            kwargs={"save_ab_samples": False},
            return_exceptions=True,
        )
    )
    s1_summaries = []
    s1_failed = []
    for s_info, res in zip(streams_sorted, raw_s1):
        if isinstance(res, Exception):
            print(f"[{s_info['id']}] Stage 1B-1 FAILED: {res}", flush=True)
            s1_failed.append({"stream_id": s_info["id"], "error": str(res)})
        else:
            s1_summaries.append(res)

    ok_vids = [x["stream_id"] for x in s1_summaries]
    raw_v = list(
        verifier.verify_stream.map(
            ok_vids,
            kwargs={"max_reading_cer": max_reading_cer, "return_samples": 0},
            return_exceptions=True,
        )
    )
    v_by_id = {}
    v_failed = []
    for vid, res in zip(ok_vids, raw_v):
        if isinstance(res, Exception):
            print(f"[{vid}] Stage 1B-2 FAILED: {res}", flush=True)
            v_failed.append({"stream_id": vid, "error": str(res)})
        else:
            v_by_id[vid] = res["summary"]

    full_report = {
        "streams_processed": len(s1_summaries),
        "streams_failed_stage1": s1_failed,
        "streams_failed_stage2": v_failed,
        "total_raw_hrs": round(sum(x["raw_dur_hrs"] for x in s1_summaries), 2),
        "total_candidate_clips": sum(x["candidate_clips"] for x in s1_summaries),
        "total_candidate_hrs": round(sum(x["candidate_hrs"] for x in s1_summaries), 2),
        "total_verified_clips": sum(v["verified_clips"] for v in v_by_id.values()),
        "total_verified_hrs": round(sum(v["verified_hrs"] for v in v_by_id.values()), 2),
        "per_stream": [
            {"stage1": s1, "stage2": v_by_id.get(s1["stream_id"])} for s1 in s1_summaries
        ],
    }
    full_out = SCRIPT_DIR / "out" / "curate_full_summary.json"
    full_out.parent.mkdir(parents=True, exist_ok=True)
    full_out.write_text(json.dumps(full_report, indent=2, ensure_ascii=False), encoding="utf-8")
    print("\n================ FULL CURATION SUMMARY ================")
    print(
        json.dumps(
            {k: v for k, v in full_report.items() if k != "per_stream"},
            indent=2,
            ensure_ascii=False,
        )
    )
