"""Stage 1B: Parallel curation of 8082Audio 《诡秘之主》 Narrator (武文 / Wu Wen) on Modal.

Pipeline per episode video (25 videos, 34.23h total, fanned out in parallel):
  1. Decode 48 kHz mono from native 48 kHz Opus (.webm).
  2. Split into 16-28s silence-anchored windows and strip orchestral BGM + 3D SFX at native 48 kHz
     with inworld/voice-isolator (proven in Stage 0: -38.3 dB -> -97.8 dB pauses, full baritone body).
  3. Transcribe + force-align in one pass with Qwen/Qwen3-ASR-1.7B + Qwen/Qwen3-ForcedAligner-0.6B
     (language="Chinese", return_time_stamps=True) with LOTM proper-noun context.
  4. Slice complete 4.0-18.0s utterances strictly at quietest 20ms 48 kHz silence troughs.
  5. Align every episode against the author's canonical Chinese novel chapters (/vol/raw/lotm_zh_chapters.json):
     - Locate the episode's exact chapter span via 5-char Chinese n-gram inverted index.
     - Match each utterance against the novel text via sliding SequenceMatcher + pypinyin verification.
     - Reject any clip with pinyin_cer > 0.04 or char_cer > 0.14 or mismatched start/end boundary.
     - Snap exact homophones (e.g., 庭根->廷根, 他们->它们) to the author's canonical Chinese characters
       when pinyin matches <= 0.025 CER and boundary chars lock cleanly.
     - Tag whether the matched author span falls inside dialogue quotes (“...”) as in_quote_ratio.
  6. Clean residual pause hiss with speech-safe two-band downward expander (_clean_pause_hiss_v2),
     normalize to -20 LUFS (-1.5 dBFS peak), measure hiss metrics, and save 48 kHz PCM_16 WAVs.

Usage:
  modal run modal_curate_lotm.py --smoke    # Test on 1 full 53m episode (0EAwrhQ9VlU) + export sample WAVs
  modal run modal_curate_lotm.py            # Curate all 25 episodes (34.23h) in parallel
"""

from __future__ import annotations

import difflib
import json
import math
import re
import subprocess
import time
from collections import Counter, defaultdict
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
LOCAL_SMOKE_DIR = SCRIPT_DIR / "out" / "curate_smoke"

app = modal.App("lotm-dots-curate")
vol = modal.Volume.from_name("tts-lotm", create_if_missing=True)

VOL_ROOT = Path("/vol")
GPU_POOL = ["L40S", "H100", "A100-80GB", "H200"]

# Exact cached layers from marine-dots-tts + lightweight pypinyin layer on top!
lotm_curate_image = (
    modal.Image.debian_slim(python_version="3.12")
    .apt_install("ffmpeg", "git", "libsndfile1", "sox", "libsox-dev", "build-essential")
    .run_commands(
        "pip install --upgrade pip",
        "pip install torch==2.8.0 torchaudio==2.8.0",
        "pip install qwen-asr inworld-voice-isolation pyloudnorm scipy soundfile numpy fugashi unidic-lite jaconv",
        "pip install --no-deps demucs && pip install dora-search julius openunmix submitit treetable sphn lameenc",
    )
    .run_commands("pip install einops")
    .run_commands("pip install pypinyin")
)

LOTM_ASR_CONTEXT = (
    "诡秘之主、周明瑞、克莱恩、莫雷蒂、梅丽莎、班森、廷根市、贝克兰德、霍伊大学、值夜者、"
    "邓恩、史密斯、伦纳德、米切尔、老尼尔、奥黛丽、霍尔、阿尔杰、威尔逊、阿兹克、罗塞尔、"
    "戴莉、西蒙娜、罗珊、弗莱、科恩黎、黑夜女神、风暴之主、永恒烈阳、愚者、正义、倒吊人、"
    "塔罗会、灰雾、占卜家、学徒、偷盗者、观众、水手、不眠者、收尸人、通识者、魔药、序列、"
    "非凡者、封印物、灵视、占卜、仪式魔法、古赫密斯语、鲁恩、因蒂斯、金镑、苏勒、便士、左轮手枪"
)

_ZH_CHAR_RE = re.compile(r"[\u4e00-\u9fff]")
_CORE_ZH_RE = re.compile(r"[\u4e00-\u9fff0-9A-Za-z]")
_PUNCT_STRIP_RE = re.compile(
    r"[\s\u3000、。，．！？!?「」『』“”‘’（）()［］\[\]【】《》…・·〜～ー\-―—\"'`.,:;／/♪♡♥★☆]+"
)
_SENT_END_CHARS = set("。！？!?")
_CLAUSE_BREAK_CHARS = set("，、；…")

_DIGIT_ZH = "零一二三四五六七八九"


def _int_to_zh(n: int) -> str:
    if n == 0:
        return "零"
    if n >= 100000:
        return "".join(_DIGIT_ZH[int(d)] for d in str(n))
    units = [(10000, "万"), (1000, "千"), (100, "百"), (10, "十")]
    out = []
    zero_pending = False
    for val, u in units:
        q, n = divmod(n, val)
        if q > 0:
            if zero_pending and out:
                out.append("零")
            zero_pending = False
            if not (val == 10 and q == 1 and not out):
                out.append(_DIGIT_ZH[q])
            out.append(u)
        elif out:
            zero_pending = True
    if n > 0:
        if zero_pending:
            out.append("零")
        out.append(_DIGIT_ZH[n])
    return "".join(out)


def _norm_zh_for_match(text: str) -> str:
    """Normalize Chinese text to core characters for book-alignment & CER."""
    t = text.strip()
    # Convert years like 1349年 -> 一三四九年; other numbers -> Chinese reading
    t = re.sub(r"\b([12]\d{3})(?=年)", lambda m: "".join(_DIGIT_ZH[int(d)] for d in m.group(1)), t)
    t = re.sub(r"\d+", lambda m: _int_to_zh(int(m.group(0))), t)
    t = _PUNCT_STRIP_RE.sub("", t)
    return t


def _to_pinyin_seq(text: str) -> list[str]:
    from pypinyin import Style, lazy_pinyin

    core = _norm_zh_for_match(text)
    if not core:
        return []
    # Tone-insensitive pinyin catches exact homophones (廷根/庭根, 它们/他们) while
    # still catching genuinely different spoken words/syllables.
    raw = lazy_pinyin(core, style=Style.NORMAL, errors=lambda x: list(x.lower()))
    out = []
    for p in raw:
        p = p.strip().lower()
        if not p:
            continue
        # Normalize common zh/z, ch/c, sh/s? NO — Wu Wen has standard broadcast Mandarin!
        # Only normalize u:/v spelling if any.
        p = p.replace("ü", "v")
        out.append(p)
    return out


def _levenshtein_seq(a, b) -> int:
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
    max_s: float = 28.0,
) -> list[tuple[int, int]]:
    import numpy as np

    n = len(wav_48k)
    fl = int(sr * 0.04)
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
    import numpy as np

    n = len(wav_48k)
    s0 = max(0, int(round(t_lo * sr)))
    s1 = min(n, int(round(t_hi * sr)))
    win = int(sr * 0.02)
    if s1 - s0 <= win:
        mid = max(0, min(n - 1, (s0 + s1) // 2))
        seg = wav_48k[max(0, mid - win // 2) : min(n, mid + win // 2)]
        rms_db = float(20.0 * np.log10(np.sqrt(np.mean(seg * seg) + 1e-12))) if len(seg) else -100.0
        return mid, rms_db

    step = int(sr * 0.005)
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


def _normalize_lufs(wav, sr: int = 48000, target_lufs: float = -20.0, peak_limit_db: float = -1.5):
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
    peak_lin = 10.0 ** (peak_limit_db / 20.0)
    mx = float(np.max(np.abs(out)))
    if mx > peak_lin:
        out = out * (peak_lin / mx)
    return out.astype(np.float32)


def _clean_pause_hiss_v2(wav, sr: int = 48000, trim_edges: bool = True):
    """Speech-safe two-band pause & HF-hiss cleaner tuned for deep male baritone (80 Hz low end)."""
    import numpy as np
    from scipy.ndimage import gaussian_filter1d, maximum_filter1d
    from scipy.signal import butter, sosfiltfilt

    x = wav.astype(np.float32, copy=False)
    if len(x) < int(sr * 0.15):
        return x.copy()

    sos_v = butter(4, [80.0, 4000.0], btype="bandpass", fs=sr, output="sos")
    sos_wb = butter(4, [80.0, 8500.0], btype="bandpass", fs=sr, output="sos")
    xv = sosfiltfilt(sos_v, x).astype(np.float32)
    xwb = sosfiltfilt(sos_wb, x).astype(np.float32)

    hop = int(sr * 0.005)
    win = int(sr * 0.020)
    pad = win // 2
    starts = np.arange(0, len(x), hop)
    ends = np.minimum(starts + win, len(x) + 2 * pad)

    def _rms_db(sig):
        sp = np.pad(sig, (pad, pad), mode="reflect")
        cs = np.concatenate(([0.0], np.cumsum(sp.astype(np.float64) ** 2)))
        rms = np.sqrt(np.maximum((cs[ends] - cs[starts]) / np.maximum(ends - starts, 1), 1e-16))
        return 20.0 * np.log10(rms + 1e-12)

    v_db = _rms_db(xv)
    wb_db = _rms_db(xwb)
    act_db = np.maximum(v_db + 38.0, wb_db + 30.0)

    # Zero-phase asymmetric hold: 40ms lookahead, 65ms hangover
    pre_fr, post_fr = 8, 13
    k_size = pre_fr + post_fr + 1
    origin = (pre_fr - post_fr) // 2
    act_held = maximum_filter1d(act_db, size=k_size, origin=origin, mode="nearest")

    t = np.clip((2.0 - act_held) / 12.0, 0.0, 1.0)
    g_wb_db = -28.0 * 0.5 * (1.0 - np.cos(np.pi * t))
    g_wb_db = gaussian_filter1d(g_wb_db, sigma=2.5, mode="nearest")

    t_hf = np.clip((4.0 - act_held) / 10.0, 0.0, 1.0)
    g_hf_db = -16.0 * 0.5 * (1.0 - np.cos(np.pi * t_hf))
    g_hf_db = gaussian_filter1d(g_hf_db, sigma=2.5, mode="nearest")

    sample_idx = np.arange(len(x), dtype=np.float64)
    g_wb = np.interp(sample_idx, starts.astype(np.float64), (10.0 ** (g_wb_db / 20.0)).astype(np.float32)).astype(np.float32)
    g_hf = np.interp(sample_idx, starts.astype(np.float64), (10.0 ** (g_hf_db / 20.0)).astype(np.float32)).astype(np.float32)

    out = x * g_wb
    sos_hp = butter(4, 4000.0, btype="highpass", fs=sr, output="sos")
    out_hi = sosfiltfilt(sos_hp, out).astype(np.float32)
    out = (out - out_hi) + out_hi * g_hf

    if trim_edges:
        speech_fr = np.where(act_db >= 0.0)[0]
        if len(speech_fr) >= 4:
            s0 = max(0, int(starts[speech_fr[0]]) - int(0.055 * sr))
            s1 = min(len(out), int(starts[speech_fr[-1]]) + int(0.070 * sr))
            if s1 - s0 >= int(0.6 * sr):
                out = out[s0:s1].copy()
            fade = min(int(0.015 * sr), len(out) // 4)
            if fade > 0:
                ramp = 0.5 * (1.0 - np.cos(np.pi * np.linspace(0.0, 1.0, fade, dtype=np.float32)))
                out[:fade] *= ramp
                out[-fade:] *= ramp[::-1]
    return out.astype(np.float32)


def _measure_hiss_metrics(wav, sr: int = 48000) -> dict:
    import numpy as np

    w = wav.astype(np.float32, copy=False)
    hop = int(sr * 0.05)
    freqs = np.fft.rfftfreq(2048, 1.0 / sr)
    win_h = np.hanning(2048)
    wpow = float(np.sum(win_h ** 2))
    hi_mask = (freqs >= 4000.0) & (freqs < 18000.0)

    def _band_hi(seg):
        s = seg[:2048] if len(seg) >= 2048 else np.pad(seg, (0, 2048 - len(seg)))
        X = np.fft.rfft(s * win_h)
        P = (np.abs(X) ** 2) / (2048.0 * wpow)
        P[1:-1] *= 2.0
        return float(10.0 * np.log10(np.sum(P[hi_mask]) + 1e-16))

    hi_quiet = []
    quiet_rms = []
    for k in range(0, max(0, len(w) - hop), hop):
        seg = w[k : k + hop]
        rms_db = float(20.0 * np.log10(np.sqrt(np.mean(seg ** 2) + 1e-16)))
        if rms_db < -38.0:
            hi_quiet.append(_band_hi(seg))
            quiet_rms.append(rms_db)

    if not hi_quiet:
        return {"quiet_frames": 0, "hissy_pct": 0.0, "hi4_18k_p90_db": -99.0, "pause_med_db": -99.0}
    hissy = sum(1 for v in hi_quiet if v > -75.0)
    return {
        "quiet_frames": len(hi_quiet),
        "hissy_pct": round(100.0 * hissy / len(hi_quiet), 1),
        "hi4_18k_p90_db": round(float(np.percentile(hi_quiet, 90)), 1),
        "pause_med_db": round(float(np.median(quiet_rms)), 1),
    }


def _segment_window_from_timestamps(
    text: str,
    time_stamps: list,
    win_dur_s: float,
) -> list[dict]:
    """Map Qwen3-ForcedAligner Chinese character/token timestamps onto punctuated text
    and return atomic sentence/clause spans with exact start/end times."""
    if not text.strip() or not time_stamps:
        return []

    clean_text = text.strip()
    n_txt = len(clean_text)

    unit_spans: list[dict] = []
    cursor = 0
    for ts in time_stamps:
        u_txt = str(getattr(ts, "text", "") or "").strip()
        t0 = float(getattr(ts, "start_time", 0.0))
        t1 = float(getattr(ts, "end_time", t0))
        if not u_txt:
            continue
        u_core = _PUNCT_STRIP_RE.sub("", u_txt)
        if not u_core:
            continue
        pos = clean_text.find(u_core, cursor)
        if pos == -1:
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
        split_here = is_last or (has_sent_end and gap >= 0.08) or (has_clause and gap >= 0.55) or (gap >= 0.80)

        if split_here:
            first_u = unit_spans[grp_start_idx]
            last_u = unit_spans[k]
            seg_c0 = first_u["c_start"]
            if seg_c0 > 0 and clean_text[seg_c0 - 1] in "“「『（([":
                seg_c0 -= 1
            seg_c1 = last_u["c_end"]
            while seg_c1 < nxt_c_start and clean_text[seg_c1] in "。！？!?，、；…”」』）)]":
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


class ChineseBookAligner:
    """Fast 5-gram Chinese novel aligner with exact quote tracking and pinyin-locked verification."""

    def __init__(self, chapters_json_path: Path):
        data = json.loads(chapters_json_path.read_text(encoding="utf-8"))
        # Build flat character string of canonical book text, plus mapping to:
        #   - norm_chars (non-punct normalized chars)
        #   - norm_to_raw_idx (index in raw book text for each normalized char)
        #   - raw_in_quote (bool for each char in raw book text)
        raw_parts = []
        self.chap_bounds: list[tuple[int, int, str]] = []
        raw_pos = 0
        for ch in data["chapters"]:
            ch_txt = "\n".join(ch["paragraphs"]) + "\n"
            self.chap_bounds.append((raw_pos, raw_pos + len(ch_txt), ch["title"]))
            raw_parts.append(ch_txt)
            raw_pos += len(ch_txt)

        self.raw_text = "".join(raw_parts)
        n_raw = len(self.raw_text)

        # Track whether each character in raw_text is inside Chinese quotation marks “...”
        in_q = False
        self.raw_in_quote = bytearray(n_raw)
        for i, ch in enumerate(self.raw_text):
            if ch in ("“", "「", "『"):
                in_q = True
                self.raw_in_quote[i] = 1
            elif ch in ("”", "」", "』"):
                self.raw_in_quote[i] = 1
                in_q = False
            elif ch == "\n":
                in_q = False
            else:
                self.raw_in_quote[i] = 1 if in_q else 0

        # Build normalized character stream + back-pointer into raw_text
        norm_chars = []
        norm_to_raw = []
        i = 0
        while i < n_raw:
            ch = self.raw_text[i]
            if ch.isdigit():
                j = i
                while j < n_raw and self.raw_text[j].isdigit():
                    j += 1
                num_str = self.raw_text[i:j]
                if j < n_raw and self.raw_text[j] == "年" and len(num_str) == 4 and num_str[0] in ("1", "2"):
                    spoken = "".join(_DIGIT_ZH[int(d)] for d in num_str)
                else:
                    spoken = _int_to_zh(int(num_str))
                for sc in spoken:
                    norm_chars.append(sc)
                    norm_to_raw.append(i)
                i = j
                continue
            if _CORE_ZH_RE.match(ch):
                norm_chars.append(ch)
                norm_to_raw.append(i)
            i += 1

        self.norm_text = "".join(norm_chars)
        self.norm_to_raw = norm_to_raw
        self.n_norm = len(self.norm_text)

        # Build 5-gram inverted index (step 1) for instant O(1) span lookup
        self.k = 5
        idx: dict[str, list[int]] = defaultdict(list)
        nt = self.norm_text
        for p in range(0, self.n_norm - self.k + 1):
            g = nt[p : p + self.k]
            lst = idx[g]
            if len(lst) < 40:  # ignore ultra-common boilerplate 5-grams
                lst.append(p)
        self.ngram_idx = idx

    def locate_episode_window(self, sample_asr_texts: list[str]) -> tuple[int, int]:
        """Locate the [norm_lo, norm_hi] range of the novel covered by this episode video."""
        hits: list[int] = []
        for txt in sample_asr_texts:
            nt = _norm_zh_for_match(txt)
            for p in range(0, len(nt) - self.k + 1, 3):
                locs = self.ngram_idx.get(nt[p : p + self.k])
                if locs and len(locs) <= 6:
                    hits.extend(locs)
        if len(hits) < 30:
            return 0, self.n_norm
        hits.sort()
        lo = hits[int(0.08 * len(hits))]
        hi = hits[int(0.92 * len(hits))]
        return max(0, lo - 25000), min(self.n_norm, hi + 25000)

    def match_utterance(self, asr_text: str, ep_lo: int, ep_hi: int) -> dict | None:
        """Align a single ASR utterance against novel[ep_lo:ep_hi] and verify via pinyin + char CER."""
        q_norm = _norm_zh_for_match(asr_text)
        qn = len(q_norm)
        if qn < 10:
            return None

        # Vote for candidate start offset (book_pos - query_pos) inside [ep_lo, ep_hi]
        votes: Counter[int] = Counter()
        for i in range(0, qn - self.k + 1, 2):
            locs = self.ngram_idx.get(q_norm[i : i + self.k])
            if not locs:
                continue
            for loc in locs:
                if ep_lo <= loc <= ep_hi:
                    bucket = (loc - i) // 8
                    votes[bucket] += 1

        if not votes:
            return None

        best_bucket, best_cnt = votes.most_common(1)[0]
        if best_cnt < 2:
            return None

        est_start = best_bucket * 8
        win_lo = max(ep_lo, est_start - max(25, qn // 2))
        win_hi = min(ep_hi, est_start + qn + max(35, qn // 2))
        ref_slice = self.norm_text[win_lo:win_hi]

        sm = difflib.SequenceMatcher(None, q_norm, ref_slice, autojunk=False)
        blocks = [b for b in sm.get_matching_blocks() if b.size >= 2]
        if not blocks:
            return None

        first_b = blocks[0]
        last_b = blocks[-1]
        # Infer exact book start/end aligned to query edges
        b_start = max(0, first_b.b - first_b.a)
        b_end = min(len(ref_slice), last_b.b + last_b.size + (qn - (last_b.a + last_b.size)))
        if b_end <= b_start:
            return None

        book_norm = ref_slice[b_start:b_end]
        abs_b0 = win_lo + b_start
        abs_b1 = win_lo + b_end

        # Char CER & Pinyin CER
        c_dist = _levenshtein_seq(q_norm, book_norm)
        char_cer = c_dist / max(len(book_norm), 1)

        py_q = _to_pinyin_seq(q_norm)
        py_b = _to_pinyin_seq(book_norm)
        p_dist = _levenshtein_seq(py_q, py_b)
        pinyin_cer = p_dist / max(len(py_b), 1)

        # Check start/end edge lock (first 2 & last 2 pinyin syllables must match!)
        edge_ok = (
            len(py_q) >= 4
            and len(py_b) >= 4
            and py_q[:2] == py_b[:2]
            and py_q[-2:] == py_b[-2:]
        )

        # Extract exact raw book slice with clean surrounding punctuation
        raw_s0 = self.norm_to_raw[abs_b0]
        raw_s1 = self.norm_to_raw[min(self.n_norm - 1, abs_b1 - 1)] + 1
        # Include trailing digit characters if raw_s1 landed inside a multi-digit number
        while raw_s1 < len(self.raw_text) and self.raw_text[raw_s1].isdigit():
            raw_s1 += 1
        # Pull in trailing sentence/clause punctuation from author's text
        while raw_s1 < len(self.raw_text) and self.raw_text[raw_s1] in "。！？!?，、；…—":
            raw_s1 += 1
        # Avoid pulling dangling half-quotes; normalize internal line breaks to nothing
        book_raw = self.raw_text[raw_s0:raw_s1].replace("\n", "").strip()
        # Strip stray unmatched leading/trailing quote marks from narration slices
        if book_raw.startswith("”"):
            book_raw = book_raw[1:].lstrip()
        if book_raw.endswith("“"):
            book_raw = book_raw[:-1].rstrip()

        # Compute quote ratio across the raw span
        span_len = max(1, raw_s1 - raw_s0)
        q_cnt = sum(self.raw_in_quote[raw_s0:raw_s1])
        in_quote_ratio = round(q_cnt / span_len, 3)

        # Ensure balanced quotes if using canonical book text
        book_raw_clean = book_raw
        if book_raw_clean.count("“") != book_raw_clean.count("”"):
            book_raw_clean = book_raw_clean.replace("“", "").replace("”", "")

        # Decide whether to snap to canonical author text (homophone fix + author punctuation).
        # If the author wrote Arabic digits (e.g. "2镑"), keep ASR's spoken Chinese ("两镑") so
        # 二 vs 两 pronunciation always matches what Wu Wen actually spoke!
        has_digits = bool(re.search(r"\d", book_raw_clean))
        use_book_text = (not has_digits) and (pinyin_cer <= 0.025 and char_cer <= 0.12 and edge_ok and len(book_raw_clean) >= 8)

        return {
            "matched": True,
            "book_text": book_raw_clean,
            "canonical_text": book_raw_clean if use_book_text else asr_text.strip(),
            "used_book_text": use_book_text,
            "char_cer": round(char_cer, 4),
            "pinyin_cer": round(pinyin_cer, 4),
            "edge_ok": edge_ok,
            "in_quote_ratio": in_quote_ratio,
            "book_norm_pos": abs_b0,
        }


@app.cls(
    image=lotm_curate_image,
    gpu=GPU_POOL,
    cpu=4,
    memory=32768,
    timeout=5400,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
    max_containers=16,
)
class LotmEpisodeCurator:
    @modal.enter()
    def load_models(self):
        import torch
        from inworld import voice_isolation
        from qwen_asr import Qwen3ASRModel

        self.device = "cuda"
        t0 = time.time()
        vol.reload()
        print("Loading Chinese novel index (/vol/raw/lotm_zh_chapters.json) ...", flush=True)
        self.aligner = ChineseBookAligner(VOL_ROOT / "raw" / "lotm_zh_chapters.json")
        print(f"  Indexed {self.aligner.n_norm:,} normalized Chinese chars across {len(self.aligner.chap_bounds)} chapters", flush=True)

        print("Loading Qwen/Qwen3-ASR-1.7B + Qwen/Qwen3-ForcedAligner-0.6B ...", flush=True)
        self.asr = Qwen3ASRModel.from_pretrained(
            "Qwen/Qwen3-ASR-1.7B",
            dtype=torch.bfloat16,
            device_map="cuda:0",
            max_inference_batch_size=16,
            max_new_tokens=512,
            forced_aligner="Qwen/Qwen3-ForcedAligner-0.6B",
            forced_aligner_kwargs=dict(dtype=torch.bfloat16, device_map="cuda:0"),
        )
        print("Loading inworld/voice-isolator (48 kHz) ...", flush=True)
        self.isolator = voice_isolation.VoiceIsolator("inworld/voice-isolator", device=self.device)
        print(f"LotmEpisodeCurator ready in {time.time() - t0:.1f}s", flush=True)

    @modal.method()
    def process_episode(self, ep_info: dict, export_samples: bool = False) -> dict:
        import numpy as np
        import soundfile as sf
        import torch
        from scipy.signal import resample_poly

        t_start = time.time()
        vol.reload()

        vid = ep_info["id"]
        ep_range = ep_info.get("ep_range", vid)
        meta_dir = VOL_ROOT / "curated" / "stage1b" / "episodes"
        ep_jsonl = meta_dir / f"{vid}.jsonl"
        if (not export_samples) and ep_jsonl.is_file() and ep_jsonl.stat().st_size > 1000:
            existing = [json.loads(l) for l in ep_jsonl.read_text(encoding="utf-8").splitlines() if l.strip()]
            if existing:
                summary = {
                    "video_id": vid,
                    "ep_range": ep_range,
                    "raw_min": round(float(ep_info.get("est_min", 0.0)), 1),
                    "kept_clips": len(existing),
                    "kept_hrs": round(sum(r["duration_s"] for r in existing) / 3600.0, 3),
                    "pure_non_quote_clips": sum(1 for r in existing if r.get("in_quote_ratio", 0.0) == 0.0),
                    "book_snapped_clips": sum(1 for r in existing if r.get("used_book_text")),
                    "stats": {"resumed_existing": len(existing)},
                    "elapsed_s": 0.0,
                }
                print(f"[{vid}] SKIP existing ({len(existing)} clips, {summary['kept_hrs']}h)", flush=True)
                return {"summary": summary, "sample_wavs": {}, "sample_meta": []}

        raw_path = VOL_ROOT / "raw" / f"{vid}.webm"
        if not raw_path.is_file():
            cands = list((VOL_ROOT / "raw").glob(f"{vid}.*"))
            if not cands:
                raise FileNotFoundError(f"Missing raw episode audio on volume: {vid}")
            raw_path = cands[0]

        print(f"[{vid} | {ep_range}] Decoding 48 kHz mono ...", flush=True)
        wav_48k = _decode_mono_f32(raw_path, 48000)
        total_dur_s = len(wav_48k) / 48000.0
        windows = _silence_split_windows(wav_48k, 48000, min_s=16.0, target_s=24.0, max_s=28.0)
        print(f"[{vid}] Duration={total_dur_s/60:.1f}m, {len(windows)} coarse windows", flush=True)

        # Step 1: 48 kHz voice isolation with inworld/voice-isolator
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
                    "iso_48k": iso_np,
                    "iso_16k": iso_16k,
                    "raw_db": raw_db,
                    "iso_db": iso_db,
                    "bgm_resid_db": bgm_resid_db,
                }
            )
            if (wi + 1) % 60 == 0 or wi + 1 == len(windows):
                print(
                    f"[{vid}] Voice isolation {wi+1}/{len(windows)} ({len(active_windows)} active, {time.time()-t_iso:.1f}s)",
                    flush=True,
                )

        # Step 2: Batched Qwen3-ASR-1.7B + ForcedAligner-0.6B (Chinese)
        print(f"[{vid}] Running Qwen3-ASR + ForcedAligner across {len(active_windows)} windows ...", flush=True)
        t_asr = time.time()
        batch_size = 16
        asr_results = []
        for b0 in range(0, len(active_windows), batch_size):
            batch = active_windows[b0 : b0 + batch_size]
            res = self.asr.transcribe(
                audio=[(w["iso_16k"], 16000) for w in batch],
                language=["Chinese"] * len(batch),
                context=[LOTM_ASR_CONTEXT] * len(batch),
                return_time_stamps=True,
            )
            asr_results.extend(res)
        print(f"[{vid}] ASR + ForcedAligner done in {time.time() - t_asr:.1f}s", flush=True)

        # Step 3: Locate episode's exact chapter window in the author's Chinese novel
        ep_lo, ep_hi = self.aligner.locate_episode_window([r.text for r in asr_results if r.text])
        print(f"[{vid}] Matched novel norm char span [{ep_lo:,}..{ep_hi:,}] (len={ep_hi - ep_lo:,})", flush=True)

        # Step 4: Pack complete sentence/clause atoms into 4.2-17.5s clips, cut at quietest 20ms troughs,
        # align against author novel text, clean pause hiss, and write 48 kHz WAVs
        wav_dir = VOL_ROOT / "curated" / "stage1b" / "wavs" / vid
        meta_dir = VOL_ROOT / "curated" / "stage1b" / "episodes"
        wav_dir.mkdir(parents=True, exist_ok=True)
        meta_dir.mkdir(parents=True, exist_ok=True)

        records = []
        stats = Counter()
        clip_idx = 0

        for w, r in zip(active_windows, asr_results):
            txt = (r.text or "").strip()
            ts = r.time_stamps or []
            if not txt or not ts:
                stats["empty_asr"] += 1
                continue
            atoms = _segment_window_from_timestamps(txt, ts, w["win_dur_s"])
            if not atoms:
                stats["no_atoms"] += 1
                continue

            # Greedily pack adjacent complete atoms into 4.2..17.5s utterances
            packed = []
            cur_grp = []
            for a in atoms:
                if not cur_grp:
                    cur_grp = [a]
                    continue
                cand_dur = a["t_end"] - cur_grp[0]["t_start"]
                gap_prev = a["t_start"] - cur_grp[-1]["t_end"]
                # Break if huge pause (> 1.4s — likely scene transition / SFX / speaker switch) or too long
                if cand_dur > 17.0 or gap_prev > 1.4:
                    packed.append(cur_grp)
                    cur_grp = [a]
                else:
                    cur_grp.append(a)
                    # Prefer finishing on a sentence end once >= 8.5s
                    if cand_dur >= 8.5 and a["ends_sentence"] and a["gap_after"] >= 0.22:
                        packed.append(cur_grp)
                        cur_grp = []
            if cur_grp:
                packed.append(cur_grp)

            iso_48k = w["iso_48k"]
            win_dur = w["win_dur_s"]

            for gi, grp in enumerate(packed):
                t0_a = grp[0]["t_start"]
                t1_a = grp[-1]["t_end"]
                dur_raw = t1_a - t0_a
                if dur_raw < 3.6 or dur_raw > 19.0:
                    stats["dur_out_of_range"] += 1
                    continue

                # Determine safe search windows before start / after end without encroaching on neighbor speech
                prev_end = packed[gi - 1][-1]["t_end"] if gi > 0 else 0.0
                next_start = packed[gi + 1][0]["t_start"] if gi + 1 < len(packed) else win_dur
                s_lo = max(prev_end + 0.02, t0_a - 0.30)
                s_hi = max(s_lo + 0.02, t0_a - 0.01)
                e_lo = min(win_dur - 0.02, t1_a + 0.02)
                e_hi = min(next_start - 0.02, t1_a + 0.35)
                if e_hi < e_lo:
                    e_hi = e_lo

                c0, cut0_db = _find_quietest_cut(iso_48k, 48000, s_lo, s_hi)
                c1, cut1_db = _find_quietest_cut(iso_48k, 48000, e_lo, e_hi)
                if c1 - c0 < int(3.5 * 48000):
                    stats["too_short_after_cut"] += 1
                    continue

                asr_seg_txt = "".join(x["text"] for x in grp).strip()
                zh_cnt = len(_ZH_CHAR_RE.findall(asr_seg_txt))
                if zh_cnt < 12:
                    stats["too_few_zh_chars"] += 1
                    continue

                # Reject obvious SFX/title/promo lines
                if re.search(r"(第[一二三四五六七八九十百千0-9]+[集章]|订阅|点赞|关注|有声书|8082)", asr_seg_txt):
                    stats["title_or_promo"] += 1
                    continue

                # Align against author's canonical Chinese novel!
                m = self.aligner.match_utterance(asr_seg_txt, ep_lo, ep_hi)
                if m is None:
                    stats["book_unmatched"] += 1
                    continue
                if m["pinyin_cer"] > 0.04 or m["char_cer"] > 0.14 or not m["edge_ok"]:
                    stats["book_mismatch"] += 1
                    continue

                # Clean pause hiss & normalize LUFS
                raw_clip = iso_48k[c0:c1].copy()
                clean_clip = _clean_pause_hiss_v2(raw_clip, sr=48000, trim_edges=True)
                clean_clip = _normalize_lufs(clean_clip, sr=48000, target_lufs=-20.0, peak_limit_db=-1.5)
                dur_s = len(clean_clip) / 48000.0
                if dur_s < 3.6 or dur_s > 19.5:
                    stats["dur_post_trim"] += 1
                    continue

                cps = len(_ZH_CHAR_RE.findall(m["canonical_text"])) / max(dur_s, 1e-3)
                if cps < 2.2 or cps > 7.5:
                    stats["cps_out_of_range"] += 1
                    continue

                hm = _measure_hiss_metrics(clean_clip, 48000)

                clip_idx += 1
                fid = f"{vid}_{clip_idx:05d}"
                out_wav = wav_dir / f"{fid}.wav"
                sf.write(str(out_wav), clean_clip, 48000, subtype="PCM_16")

                abs_start_s = (w["s48"] + c0) / 48000.0
                abs_end_s = (w["s48"] + c1) / 48000.0

                records.append(
                    {
                        "fid": fid,
                        "video_id": vid,
                        "ep_range": ep_range,
                        "audio": str(out_wav),
                        "text": m["canonical_text"],
                        "asr_text": asr_seg_txt,
                        "book_text": m["book_text"],
                        "used_book_text": m["used_book_text"],
                        "char_cer": m["char_cer"],
                        "pinyin_cer": m["pinyin_cer"],
                        "in_quote_ratio": m["in_quote_ratio"],
                        "book_norm_pos": m["book_norm_pos"],
                        "start_s": round(abs_start_s, 2),
                        "end_s": round(abs_end_s, 2),
                        "duration_s": round(dur_s, 3),
                        "cps": round(cps, 2),
                        "cut0_db": round(cut0_db, 1),
                        "cut1_db": round(cut1_db, 1),
                        "bgm_resid_db": round(w["bgm_resid_db"], 1),
                        "hiss": hm,
                    }
                )
                stats["kept"] += 1

        # Save per-episode JSONL
        ep_jsonl = meta_dir / f"{vid}.jsonl"
        ep_jsonl.write_text(
            "\n".join(json.dumps(rec, ensure_ascii=False) for rec in records) + ("\n" if records else ""),
            encoding="utf-8",
        )
        vol.commit()

        kept_hrs = sum(r["duration_s"] for r in records) / 3600.0
        pure_narr = sum(1 for r in records if r["in_quote_ratio"] == 0.0)
        snapped = sum(1 for r in records if r["used_book_text"])
        summary = {
            "video_id": vid,
            "ep_range": ep_range,
            "raw_min": round(total_dur_s / 60.0, 1),
            "kept_clips": len(records),
            "kept_hrs": round(kept_hrs, 3),
            "pure_non_quote_clips": pure_narr,
            "book_snapped_clips": snapped,
            "stats": dict(stats),
            "elapsed_s": round(time.time() - t_start, 1),
        }
        print(f"[{vid}] DONE: {json.dumps(summary, ensure_ascii=False)}", flush=True)

        sample_wavs = {}
        sample_meta = []
        if export_samples and records:
            # Export 6 evenly spaced pure-narration samples for listening QA
            narr_only = [r for r in records if r["in_quote_ratio"] == 0.0]
            pool = narr_only if len(narr_only) >= 6 else records
            step = max(1, len(pool) // 6)
            picks = [pool[min(len(pool) - 1, i * step)] for i in range(min(6, len(pool)))]
            for rec in picks:
                sample_wavs[f"{rec['fid']}.wav"] = Path(rec["audio"]).read_bytes()
                sample_meta.append(rec)

        return {"summary": summary, "sample_wavs": sample_wavs, "sample_meta": sample_meta}


@app.local_entrypoint()
def main(smoke: bool = False):
    manifest_p = Path("/Volumes/macklin-ssd/datasets/lotm-raw/manifest.json")
    manifest = json.loads(manifest_p.read_text(encoding="utf-8"))
    episodes = [e for e in manifest["episodes"] if e.get("status") == "ok"]

    curator = LotmEpisodeCurator()
    if smoke:
        ep = episodes[0]
        print(f"=== SMOKE MODE: curating {ep['id']} ({ep['ep_range']}, {ep['est_min']}m) ===", flush=True)
        res = curator.process_episode.remote(ep, export_samples=True)
        LOCAL_SMOKE_DIR.mkdir(parents=True, exist_ok=True)
        for fn, b in res["sample_wavs"].items():
            (LOCAL_SMOKE_DIR / fn).write_bytes(b)
        (LOCAL_SMOKE_DIR / "smoke_summary.json").write_text(
            json.dumps({"summary": res["summary"], "samples": res["sample_meta"]}, indent=2, ensure_ascii=False),
            encoding="utf-8",
        )
        print("\n=== SMOKE SUMMARY ===")
        print(json.dumps(res["summary"], indent=2, ensure_ascii=False))
        return

    print(f"=== FULL CURATION: {len(episodes)} episodes ({manifest['total_est_hours_ok']:.2f}h) in parallel ===", flush=True)
    t0 = time.time()
    summaries = []
    for res in curator.process_episode.map(episodes):
        summaries.append(res["summary"])

    tot_clips = sum(s["kept_clips"] for s in summaries)
    tot_hrs = sum(s["kept_hrs"] for s in summaries)
    tot_narr = sum(s["pure_non_quote_clips"] for s in summaries)
    tot_snapped = sum(s["book_snapped_clips"] for s in summaries)
    report = {
        "episodes_done": len(summaries),
        "total_clips": tot_clips,
        "total_hrs": round(tot_hrs, 2),
        "pure_non_quote_clips": tot_narr,
        "book_snapped_clips": tot_snapped,
        "elapsed_min": round((time.time() - t0) / 60.0, 2),
        "episodes": summaries,
    }
    out_p = SCRIPT_DIR / "out" / "curate_stage1b_report.json"
    out_p.parent.mkdir(parents=True, exist_ok=True)
    out_p.write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
    print("\n================ STAGE 1B FULL CURATION SUMMARY ================")
    print(json.dumps({k: v for k, v in report.items() if k != "episodes"}, indent=2, ensure_ascii=False))
