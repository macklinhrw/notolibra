"""Pure Chinese audiobook controller for macklinrw/dots-tts-lotm-wuwen-soar (武文 / Wu Wen).

Supports both ``DotsTtsRuntime`` (``generate`` / ``generate_stream``) and ``FastDotsTtsEngine``
(``generate_batch_fast`` from ``dots_tts_fast_compat.py``).

Features:
  - Smart Chinese numeral, year, ordinal, percentage, decimal, and 二/两 classifier normalization
    (e.g., ``1349年6月28日`` -> ``一三四九年六月二十八日``, ``2镑`` -> ``两镑``, ``第7序列`` -> ``第七序列``).
  - Tone-preserving speed control: presets ``"very_slow"`` (~0.76x), ``"slow"`` (~0.86x),
    ``"normal"`` (1.0x), ``"fast"`` (~1.22x), or continuous float in ``[0.60, 1.45]``.
    Keeps ``master_anchor``'s exact unshifted CAM++ x-vector (``preserve_tone=True``) so Wu Wen's
    deep baritone warmth stays locked across every speed.
  - Smooth tanh soft-knee pause compression (``compress_pauses``) that keeps short comma pauses
    untouched while taming long dead-air gaps.
  - Clean long-chapter Chinese sentence/paragraph chunking for multi-minute audiobook narration.
"""

from __future__ import annotations

import argparse
import contextlib
import hashlib
import re
import subprocess
import tempfile
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Iterator

import numpy as np
import soundfile as sf
import torch

SPEED_PRESETS: tuple[str, ...] = ("very_slow", "slow", "normal", "fast")
PRESET_TO_FLOAT: dict[str, float] = {
    "very_slow": 0.76,
    "slow": 0.86,
    "normal": 1.00,
    "fast": 1.22,
}

_ZH_DIGITS = "零一二三四五六七八九"
# Common Chinese measure words / nouns where standalone "2" is pronounced 两 instead of 二
_LIANG_CLASSIFIERS = (
    "个|只|本|张|把|条|根|件|名|位|次|遍|回|天|年|月|周|小时|分钟|秒|镑|金镑|苏勒|便士|"
    "块|元|米|千米|公里|厘米|斤|公斤|克|升|杯|瓶|碗|盘|份|封|页|行|段|句|字|步|声|眼|"
    "下|口|手|脚|腿|臂|人|兄弟|姐妹|朋友|侧|边|旁|头|端|半|成|倍|百|千|万|亿"
)
_YEAR_RE = re.compile(r"(?<!\d)([12]\d{3})(年)")
_PERCENT_RE = re.compile(r"(?<!\d)(\d+(?:\.\d+)?)%")
_DECIMAL_RE = re.compile(r"(?<!\d)(\d+)\.(\d+)(?!\d)")
_ORDINAL_RE = re.compile(r"(第)(\d{1,8})")
_LIANG_RE = re.compile(rf"(?<!\d)(2)({_LIANG_CLASSIFIERS})")
_INT_RE = re.compile(r"(?<!\d)(\d{1,12})(?!\d)")
_ZH_SENT_SPLIT_RE = re.compile(r"(?<=[。！？!?…])(?=[”」』）)\]]*\s*[^”」』）)\]]|$)")


def _int_to_zh(n: int) -> str:
    if n == 0:
        return "零"
    if n >= 100_000_000:
        yi, rem = divmod(n, 100_000_000)
        if rem == 0:
            return _int_to_zh(yi) + "亿"
        prefix = "零" if rem < 10_000_000 else ""
        return _int_to_zh(yi) + "亿" + prefix + _int_to_zh(rem)
    if n >= 10_000:
        wan, rem = divmod(n, 10_000)
        if rem == 0:
            return _int_to_zh(wan) + "万"
        prefix = "零" if rem < 1000 else ""
        return _int_to_zh(wan) + "万" + prefix + _int_to_zh(rem)

    units = [(1000, "千"), (100, "百"), (10, "十")]
    out: list[str] = []
    zero_pending = False
    for val, u in units:
        q, n = divmod(n, val)
        if q > 0:
            if zero_pending and out:
                out.append("零")
            zero_pending = False
            if not (val == 10 and q == 1 and not out):
                out.append(_ZH_DIGITS[q])
            out.append(u)
        elif out:
            zero_pending = True
    if n > 0:
        if zero_pending:
            out.append("零")
        out.append(_ZH_DIGITS[n])
    return "".join(out)


def _digits_verbatim(s: str) -> str:
    return "".join(_ZH_DIGITS[int(ch)] for ch in s)


def normalize_chinese_numerals(text: str) -> str:
    """Convert Arabic numerals, years, percentages, decimals, and 2+classifier to natural Mandarin."""
    t = text.strip()
    # 1. Four-digit years (e.g., 1349年 -> 一三四九年)
    t = _YEAR_RE.sub(lambda m: _digits_verbatim(m.group(1)) + m.group(2), t)
    # 2. Percentages (e.g., 12.5% -> 百分之十二点五)
    def _pct(m: re.Match[str]) -> str:
        val = m.group(1)
        if "." in val:
            a, b = val.split(".", 1)
            return "百分之" + _int_to_zh(int(a)) + "点" + _digits_verbatim(b)
        return "百分之" + _int_to_zh(int(val))

    t = _PERCENT_RE.sub(_pct, t)
    # 3. Decimals (e.g., 3.14 -> 三点一四)
    t = _DECIMAL_RE.sub(lambda m: _int_to_zh(int(m.group(1))) + "点" + _digits_verbatim(m.group(2)), t)
    # 4. Ordinals keep 二 (第2章 -> 第二章)
    t = _ORDINAL_RE.sub(lambda m: m.group(1) + _int_to_zh(int(m.group(2))), t)
    # 5. Standalone 2 before Chinese classifiers -> 两 (2镑 -> 两镑, 200 -> 两百)
    t = _LIANG_RE.sub(lambda m: "两" + m.group(2), t)
    # 6. Remaining integers
    t = _INT_RE.sub(lambda m: _int_to_zh(int(m.group(1))), t)
    return t


def split_chinese_sentences(text: str) -> list[str]:
    """Split Chinese prose cleanly on sentence boundaries, keeping closing quotes attached."""
    raw = text.strip()
    if not raw:
        return []
    # Split on sentence-ending punctuation followed by optional closing quotes/brackets
    parts: list[str] = []
    buf: list[str] = []
    i = 0
    n = len(raw)
    while i < n:
        ch = raw[i]
        buf.append(ch)
        if ch in "。！？!?":
            while i + 1 < n and raw[i + 1] in "。！？!?…":
                i += 1
                buf.append(raw[i])
            while i + 1 < n and raw[i + 1] in "”」』）)]":
                i += 1
                buf.append(raw[i])
            sent = "".join(buf).strip()
            if sent:
                parts.append(sent)
            buf = []
        i += 1
    tail = "".join(buf).strip()
    if tail:
        parts.append(tail)
    return parts


def chunk_chinese_text(text: str, max_chars: int = 85, min_chars: int = 28) -> list[str]:
    """Pack paragraphs & sentences into optimal ~30-85 char audiobook narration chunks."""
    chunks: list[str] = []
    for para in [p.strip() for p in text.splitlines() if p.strip()]:
        sents = split_chinese_sentences(para)
        cur = ""
        for s in sents:
            if not cur:
                cur = s
            elif len(cur) + len(s) <= max_chars:
                cur += s
            else:
                chunks.append(cur)
                cur = s
        if cur:
            if chunks and len(cur) < min_chars and len(chunks[-1]) + len(cur) <= max_chars + 20:
                chunks[-1] += cur
            else:
                chunks.append(cur)
    return chunks


def _parse_speed_value(val: str | float | int | None) -> str | float:
    if val is None:
        return "normal"
    if isinstance(val, (int, float)):
        f = float(val)
        if not (0.60 <= f <= 1.45):
            raise ValueError(f"Continuous speed must be in [0.60, 1.45], got {f}")
        return f
    s = str(val).strip().lower()
    if s in SPEED_PRESETS:
        return s
    try:
        f = float(s.rstrip("x"))
    except ValueError as exc:
        raise ValueError(
            f"Unsupported speed={val!r}. Expected one of {SPEED_PRESETS} or float in [0.60, 1.45]."
        ) from exc
    if not (0.60 <= f <= 1.45):
        raise ValueError(f"Continuous speed must be in [0.60, 1.45], got {f}")
    return f


def _speed_as_float(speed: str | float) -> float:
    return PRESET_TO_FLOAT[speed] if isinstance(speed, str) else float(speed)


def _atempo_filter_chain(tempo: float) -> str:
    parts: list[str] = []
    t = float(tempo)
    while t < 0.5:
        parts.append("atempo=0.5")
        t /= 0.5
    while t > 2.0:
        parts.append("atempo=2.0")
        t /= 2.0
    parts.append(f"atempo={t:.4f}")
    return ",".join(parts)


def _atempo_array(wav: np.ndarray, sr: int, tempo: float) -> np.ndarray:
    if abs(tempo - 1.0) < 0.015 or len(wav) < int(0.1 * sr):
        return wav.astype(np.float32, copy=False)
    with tempfile.TemporaryDirectory(prefix="lotm_wsola_") as td:
        src = Path(td) / "in.wav"
        dst = Path(td) / "out.wav"
        sf.write(str(src), wav.astype(np.float32), sr, subtype="PCM_16")
        subprocess.run(
            [
                "ffmpeg",
                "-y",
                "-loglevel",
                "error",
                "-i",
                str(src),
                "-filter:a",
                _atempo_filter_chain(tempo),
                "-ar",
                str(sr),
                "-ac",
                "1",
                str(dst),
            ],
            check=True,
        )
        out, _ = sf.read(str(dst), dtype="float32")
        return out.astype(np.float32)


def compress_pauses(
    wav: np.ndarray,
    sr: int = 48000,
    *,
    silence_db: float = -40.0,
    knee_s: float = 0.25,
    max_pause_s: float = 0.65,
    scale_s: float = 0.90,
    edge_pad_s: float = 0.05,
    xfade_s: float = 0.020,
) -> np.ndarray:
    """Trim leading/trailing dead air and smoothly compress long internal pauses via tanh soft-knee."""
    x = wav.astype(np.float32, copy=False)
    hop = int(sr * 0.01)
    win = int(sr * 0.02)
    if len(x) <= win + hop:
        return x.copy()

    n_fr = (len(x) - win) // hop + 1
    rms_db = np.array(
        [20.0 * np.log10(np.sqrt(np.mean(x[i * hop : i * hop + win] ** 2) + 1e-12)) for i in range(n_fr)]
    )
    active = rms_db > silence_db
    if not np.any(active):
        return x.copy()

    first_a = int(np.argmax(active))
    last_a = int(len(active) - 1 - np.argmax(active[::-1]))
    s0 = max(0, first_a * hop - int(edge_pad_s * sr))
    s1 = min(len(x), last_a * hop + win + int(edge_pad_s * sr))
    x = x[s0:s1].copy()

    if len(x) <= win + hop or max_pause_s <= knee_s:
        return x

    n_fr = (len(x) - win) // hop + 1
    rms_db = np.array(
        [20.0 * np.log10(np.sqrt(np.mean(x[i * hop : i * hop + win] ** 2) + 1e-12)) for i in range(n_fr)]
    )
    quiet = rms_db <= silence_db
    xf = int(round(xfade_s * sr))

    keep_chunks: list[np.ndarray] = []
    cur_sample = 0
    i = 0
    while i < len(quiet):
        if quiet[i]:
            j = i
            while j < len(quiet) and quiet[j]:
                j += 1
            orig_s = (j - i) * 0.01
            if orig_s > knee_s + 0.04:
                target_s = knee_s + (max_pause_s - knee_s) * float(np.tanh((orig_s - knee_s) / max(0.1, scale_s)))
                if orig_s - target_s > 0.03:
                    target_fr = max(1, int(round(target_s / 0.01)))
                    left_fr = target_fr // 2
                    right_fr = target_fr - left_fr
                    cut_start = (i + left_fr) * hop
                    cut_end = (j - right_fr) * hop
                    if cut_end > cut_start + xf and cut_start > cur_sample:
                        keep_chunks.append(x[cur_sample : cut_start + xf])
                        cur_sample = cut_end
            i = j
        else:
            i += 1
    keep_chunks.append(x[cur_sample:])

    if len(keep_chunks) == 1:
        return keep_chunks[0]

    out = keep_chunks[0]
    ramp = 0.5 * (1.0 - np.cos(np.pi * np.linspace(0.0, 1.0, xf, dtype=np.float32)))
    for nxt in keep_chunks[1:]:
        if len(out) >= xf and len(nxt) >= xf:
            blended = out[-xf:] * ramp[::-1] + nxt[:xf] * ramp
            out = np.concatenate([out[:-xf], blended, nxt[xf:]])
        else:
            out = np.concatenate([out, nxt])
    return out.astype(np.float32)


@dataclass(frozen=True)
class NarrationPlan:
    speed: str | float
    model_text: str
    prompt_audio_path: str
    prompt_text: str
    custom_xvec: np.ndarray | None
    speaker_scale: float
    post_tempo: float = 1.0
    split_sentences: bool = False


class LotmNarratorTTS:
    """Audiobook controller for 武文 (Wu Wen) on macklinrw/dots-tts-lotm-wuwen-soar."""

    def __init__(
        self,
        runtime: Any,
        *,
        assets_dir: str | Path | None = None,
        speed: str | float = "normal",
        preserve_tone: bool = True,
        max_pause_s: float | None = 0.65,
        guidance_scale: float = 1.15,
        speaker_scale: float = 1.5,
        num_steps: int = 10,
        normalize_zh_numbers: bool = True,
        prompt_cache_dir: str | Path | None = None,
    ):
        self.runtime = runtime
        self.assets_dir = Path(assets_dir) if assets_dir is not None else Path(runtime.pretrained_path)
        self.default_speed = _parse_speed_value(speed)
        self.preserve_tone = bool(preserve_tone)
        self.max_pause_s = float(max_pause_s) if max_pause_s is not None else None
        self.guidance_scale = float(guidance_scale)
        self.speaker_scale = float(speaker_scale)
        self.num_steps = int(num_steps)
        self.normalize_zh_numbers = bool(normalize_zh_numbers)
        self.prompt_cache_dir = (
            Path(prompt_cache_dir)
            if prompt_cache_dir is not None
            else Path(tempfile.gettempdir()) / "lotm_wuwen_speed_cache"
        )

        anc_dir = self.assets_dir / "anchors"
        sp_dir = self.assets_dir / "speed_bank"
        self.master_wav = anc_dir / "master_anchor.wav"
        self.master_txt = (anc_dir / "master_anchor.txt").read_text(encoding="utf-8").strip()

        self.speed_anchors: dict[str, tuple[Path, str]] = {}
        for sp_name in ("very_slow", "slow", "fast"):
            wp = sp_dir / f"speed_{sp_name}.wav"
            tp = sp_dir / f"speed_{sp_name}.txt"
            if wp.is_file() and tp.is_file():
                self.speed_anchors[sp_name] = (wp, tp.read_text(encoding="utf-8").strip())

        self.slow_dir: np.ndarray | None = None
        self.mean_norm: float = 1.0
        self.master_unit: np.ndarray | None = None
        sp_vec_path = sp_dir / "speed_vectors.npz"
        if sp_vec_path.is_file():
            sz = np.load(str(sp_vec_path))
            if "slow_dir" in sz:
                self.slow_dir = sz["slow_dir"].astype(np.float32)
            if "mean_norm" in sz:
                self.mean_norm = float(sz["mean_norm"][0])

        self._compute_master_unit()

    def _compute_master_unit(self) -> None:
        w, _ = sf.read(str(self.master_wav), dtype="float32")
        if w.ndim > 1:
            w = w.mean(axis=1)
        xvec_mod = self.runtime.model.xvector_extractor
        with torch.inference_mode():
            wt = torch.from_numpy(w).unsqueeze(0).unsqueeze(0).to(self.runtime.device)
            e = xvec_mod(wt).detach().cpu().float().numpy().reshape(-1)
        norm = float(np.linalg.norm(e) + 1e-12)
        self.master_unit = (e / norm).astype(np.float32)
        if self.mean_norm == 1.0:
            self.mean_norm = norm

    def _get_stretched_prompt(self, src_wav: Path, tempo: float) -> str:
        if abs(tempo - 1.0) < 0.02:
            return str(src_wav)
        self.prompt_cache_dir.mkdir(parents=True, exist_ok=True)
        key = hashlib.sha1(f"{src_wav.resolve()}:{tempo:.3f}:pad024".encode("utf-8")).hexdigest()[:12]
        dst = self.prompt_cache_dir / f"{src_wav.stem}_t{tempo:.2f}_{key}.wav"
        if not dst.is_file():
            # Append 0.24s clean digital silence AFTER atempo so the final 160ms DiT prompt patch
            # terminates in pure silence (eliminates any stretched trailing-vowel bleed at t=0.0s).
            filt = f"{_atempo_filter_chain(tempo)},apad=pad_dur=0.24"
            subprocess.run(
                [
                    "ffmpeg",
                    "-y",
                    "-loglevel",
                    "error",
                    "-i",
                    str(src_wav),
                    "-filter:a",
                    filt,
                    "-ar",
                    "48000",
                    "-ac",
                    "1",
                    str(dst),
                ],
                check=True,
            )
        return str(dst)

    def _build_xvec(self, *, slow_beta: float = 0.0, force_master: bool = False) -> np.ndarray | None:
        if self.master_unit is None:
            return None
        vec = self.master_unit.copy()
        changed = force_master
        if self.slow_dir is not None and abs(slow_beta) > 1e-6:
            vec = vec + float(slow_beta) * self.slow_dir
            changed = True
        if not changed:
            return None
        vec = vec / (np.linalg.norm(vec) + 1e-12)
        return (vec * self.mean_norm).astype(np.float32)

    def resolve_plan(
        self,
        text: str,
        *,
        speed: str | float | None = None,
        preserve_tone: bool | None = None,
        speaker_scale: float | None = None,
    ) -> NarrationPlan:
        body = normalize_chinese_numerals(text) if self.normalize_zh_numbers else text.strip()
        eff_speed = _parse_speed_value(speed) if speed is not None else self.default_speed
        sp_float = _speed_as_float(eff_speed)
        keep_tone = self.preserve_tone if preserve_tone is None else bool(preserve_tone)
        spk_scale = self.speaker_scale if speaker_scale is None else float(speaker_scale)

        if abs(sp_float - 1.0) < 0.03:
            return NarrationPlan(
                speed=eff_speed,
                model_text=body,
                prompt_audio_path=str(self.master_wav),
                prompt_text=self.master_txt,
                custom_xvec=None,
                speaker_scale=spk_scale,
            )
        if keep_tone and sp_float < 0.97:
            # Use unstretched natural slow anchor (speed_slow, 103.2 Hz F0, 0.934 CAM++) with
            # unshifted master_anchor x-vector so there is ZERO prompt-stretch vowel bleed at t=0.0s,
            # plus transparent WSOLA polish to hit the exact target tempo cleanly.
            bw, bt = self.speed_anchors.get("slow", (self.master_wav, self.master_txt))
            base_rate = 0.95 if "slow" in self.speed_anchors else 1.00
            post_t = max(0.68, min(1.0, sp_float / base_rate))
            return NarrationPlan(
                speed=eff_speed,
                model_text=body,
                prompt_audio_path=str(bw),
                prompt_text=bt,
                custom_xvec=self._build_xvec(slow_beta=0.0, force_master=True),
                speaker_scale=spk_scale,
                post_tempo=post_t,
                split_sentences=False,
            )
        if sp_float > 1.03:
            if "fast" in self.speed_anchors and not keep_tone:
                bw, bt = self.speed_anchors["fast"]
                slow_b = -1.2
                p_tempo = max(0.88, min(1.20, sp_float / 1.18))
            else:
                bw, bt = self.master_wav, self.master_txt
                slow_b = 0.0 if keep_tone else -0.8
                p_tempo = min(1.25, sp_float)
            return NarrationPlan(
                speed=eff_speed,
                model_text=body,
                prompt_audio_path=self._get_stretched_prompt(bw, p_tempo),
                prompt_text=bt,
                custom_xvec=self._build_xvec(slow_beta=slow_b, force_master=keep_tone),
                speaker_scale=spk_scale,
            )
        sp_key = "very_slow" if eff_speed == "very_slow" else "slow"
        bw, bt = self.speed_anchors.get(sp_key, (self.master_wav, self.master_txt))
        rel_t = 1.0 if isinstance(eff_speed, str) else max(0.70, min(1.05, sp_float / 0.88))
        slow_b = 1.8 if sp_float <= 0.80 else 1.0
        return NarrationPlan(
            speed=eff_speed,
            model_text=body,
            prompt_audio_path=self._get_stretched_prompt(bw, rel_t),
            prompt_text=bt,
            custom_xvec=self._build_xvec(slow_beta=slow_b),
            speaker_scale=spk_scale,
        )

    @contextlib.contextmanager
    def _override_xvec(self, custom_xvec: np.ndarray | None):
        if custom_xvec is None:
            yield
            return
        model = self.runtime.model
        xvec_mod = model.xvector_extractor
        orig_forward = xvec_mod.forward
        target = torch.from_numpy(custom_xvec).unsqueeze(0).to(device=self.runtime.device, dtype=torch.float32)
        if hasattr(model, "_prompt_feature_cache"):
            model._prompt_feature_cache.clear()

        def _hook(*args, **kwargs):
            return target

        xvec_mod.forward = _hook
        try:
            yield
        finally:
            xvec_mod.forward = orig_forward
            if hasattr(model, "_prompt_feature_cache"):
                model._prompt_feature_cache.clear()

    def _postprocess(self, wav: np.ndarray, sr: int, *, post_tempo: float, max_pause_s: float | None) -> np.ndarray:
        out = wav.astype(np.float32, copy=False)
        if max_pause_s is not None:
            out = compress_pauses(out, sr=sr, max_pause_s=max_pause_s)
        if abs(post_tempo - 1.0) >= 0.015:
            out = _atempo_array(out, sr=sr, tempo=post_tempo)
            if max_pause_s is not None:
                out = compress_pauses(out, sr=sr, max_pause_s=max_pause_s)
        return out

    def generate(
        self,
        text: str,
        *,
        speed: str | float | None = None,
        preserve_tone: bool | None = None,
        max_pause_s: float | None = -1.0,
        speaker_scale: float | None = None,
        guidance_scale: float | None = None,
        num_steps: int | None = None,
        ode_method: str = "euler",
    ) -> dict[str, Any]:
        """Generate 48 kHz Wu Wen Chinese audiobook audio for a sentence or paragraph."""
        plan = self.resolve_plan(
            text, speed=speed, preserve_tone=preserve_tone, speaker_scale=speaker_scale
        )
        eff_max_pause = self.max_pause_s if max_pause_s == -1.0 else max_pause_s
        n_steps = self.num_steps if num_steps is None else int(num_steps)
        g_scale = self.guidance_scale if guidance_scale is None else float(guidance_scale)

        sents = split_chinese_sentences(plan.model_text) if plan.split_sentences else [plan.model_text]
        if len(sents) <= 1:
            with self._override_xvec(plan.custom_xvec):
                res = self.runtime.generate(
                    text=plan.model_text,
                    prompt_audio_path=plan.prompt_audio_path,
                    prompt_text=plan.prompt_text,
                    language="ZH",
                    normalize_text=False,
                    num_steps=n_steps,
                    guidance_scale=g_scale,
                    speaker_scale=plan.speaker_scale,
                    ode_method=ode_method,
                )
            sr = int(res["sample_rate"])
            wav = res["audio"].detach().float().cpu().squeeze().numpy().astype(np.float32)
            wav = self._postprocess(wav, sr, post_tempo=plan.post_tempo, max_pause_s=eff_max_pause)
            out_res = dict(res)
            out_res["audio"] = torch.from_numpy(wav).unsqueeze(0)
            return out_res

        sr = int(self.runtime.sample_rate)
        sent_gap = np.zeros(int(round(0.38 * sr)), dtype=np.float32)
        pieces: list[np.ndarray] = []
        last_res: dict[str, Any] = {}
        for idx, sent in enumerate(sents):
            with self._override_xvec(plan.custom_xvec):
                last_res = self.runtime.generate(
                    text=sent,
                    prompt_audio_path=plan.prompt_audio_path,
                    prompt_text=plan.prompt_text,
                    language="ZH",
                    normalize_text=False,
                    num_steps=n_steps,
                    guidance_scale=g_scale,
                    speaker_scale=plan.speaker_scale,
                    ode_method=ode_method,
                )
            sr = int(last_res["sample_rate"])
            w_s = last_res["audio"].detach().float().cpu().squeeze().numpy().astype(np.float32)
            if eff_max_pause is not None:
                w_s = compress_pauses(w_s, sr=sr, max_pause_s=eff_max_pause, edge_pad_s=0.04)
            if idx > 0:
                pieces.append(sent_gap)
            pieces.append(w_s)
        wav = np.concatenate(pieces)
        if abs(plan.post_tempo - 1.0) >= 0.015:
            wav = _atempo_array(wav, sr=sr, tempo=plan.post_tempo)
            if eff_max_pause is not None:
                wav = compress_pauses(wav, sr=sr, max_pause_s=eff_max_pause)
        out_res = dict(last_res)
        out_res["audio"] = torch.from_numpy(wav).unsqueeze(0)
        return out_res

    def generate_chapter(
        self,
        chapter_text: str,
        *,
        speed: str | float | None = None,
        preserve_tone: bool | None = None,
        max_pause_s: float | None = -1.0,
        chunk_pause_s: float = 0.42,
        max_chunk_chars: int = 85,
        guidance_scale: float | None = None,
        num_steps: int | None = None,
    ) -> tuple[np.ndarray, int]:
        """Narrate a full multi-paragraph Chinese chapter with rock-solid chunk-to-chunk lock."""
        chunks = chunk_chinese_text(chapter_text, max_chars=max_chunk_chars)
        sr = int(self.runtime.sample_rate)
        gap = np.zeros(int(round(chunk_pause_s * sr)), dtype=np.float32)
        pieces: list[np.ndarray] = []
        for idx, ch in enumerate(chunks):
            res = self.generate(
                ch,
                speed=speed,
                preserve_tone=preserve_tone,
                max_pause_s=max_pause_s,
                guidance_scale=guidance_scale,
                num_steps=num_steps,
            )
            sr = int(res["sample_rate"])
            w = res["audio"].detach().float().cpu().squeeze().numpy().astype(np.float32)
            if idx > 0:
                pieces.append(gap)
            pieces.append(w)
        return (np.concatenate(pieces) if pieces else np.zeros(0, dtype=np.float32)), sr

    def generate_stream(
        self,
        text: str,
        *,
        speed: str | float | None = None,
        preserve_tone: bool | None = None,
        speaker_scale: float | None = None,
        guidance_scale: float | None = None,
        num_steps: int | None = None,
        ode_method: str = "euler",
    ) -> Iterator[torch.Tensor]:
        plan = self.resolve_plan(
            text, speed=speed, preserve_tone=preserve_tone, speaker_scale=speaker_scale
        )
        n_steps = self.num_steps if num_steps is None else int(num_steps)
        g_scale = self.guidance_scale if guidance_scale is None else float(guidance_scale)
        with self._override_xvec(plan.custom_xvec):
            yield from self.runtime.generate_stream(
                text=plan.model_text,
                prompt_audio_path=plan.prompt_audio_path,
                prompt_text=plan.prompt_text,
                language="ZH",
                normalize_text=False,
                num_steps=n_steps,
                guidance_scale=g_scale,
                speaker_scale=plan.speaker_scale,
                ode_method=ode_method,
            )

    def generate_batch_fast(
        self,
        texts: list[str],
        *,
        engine: Any,
        generate_batch_fast_fn: Any,
        speed: str | float | None = None,
        preserve_tone: bool | None = None,
        max_pause_s: float | None = -1.0,
        speaker_scale: float | None = None,
        guidance_scale: float | None = None,
        num_steps: int | None = None,
        ode_method: str = "euler",
    ) -> list[np.ndarray]:
        """Batched synthesis via ``FastDotsTtsEngine``."""
        if not texts:
            return []
        eff_max_pause = self.max_pause_s if max_pause_s == -1.0 else max_pause_s
        n_steps = self.num_steps if num_steps is None else int(num_steps)
        g_scale = self.guidance_scale if guidance_scale is None else float(guidance_scale)
        plans = [
            self.resolve_plan(t, speed=speed, preserve_tone=preserve_tone, speaker_scale=speaker_scale)
            for t in texts
        ]
        p0 = plans[0]
        with self._override_xvec(p0.custom_xvec):
            raw_wavs = generate_batch_fast_fn(
                self.runtime,
                [p.model_text for p in plans],
                engine=engine,
                prompt_audio=p0.prompt_audio_path,
                prompt_text=p0.prompt_text,
                language="ZH",
                template_name="tts",
                num_steps=n_steps,
                speaker_scale=p0.speaker_scale,
                normalize_text=False,
                ode_method=ode_method,
                guidance_scale=g_scale,
            )
        sr = int(self.runtime.sample_rate)
        out: list[np.ndarray] = []
        for w, pl in zip(raw_wavs, plans):
            arr = w.detach().float().cpu().squeeze().numpy().astype(np.float32) if isinstance(w, torch.Tensor) else np.asarray(w, dtype=np.float32).reshape(-1)
            out.append(self._postprocess(arr, sr, post_tempo=pl.post_tempo, max_pause_s=eff_max_pause))
        return out


def main() -> int:
    ap = argparse.ArgumentParser(description="Synthesize Chinese audiobook narration with Wu Wen (LOTM) dots.tts-soar.")
    ap.add_argument("--model", required=True, help="Local path or HF repo id (e.g. macklinrw/dots-tts-lotm-wuwen-soar)")
    ap.add_argument("--text", required=True, help="Chinese text to synthesize")
    ap.add_argument("--out", required=True, help="Output WAV path")
    ap.add_argument("--speed", default="normal", help="very_slow | slow | normal | fast | float in [0.60, 1.45]")
    ap.add_argument("--mellow-slow", action="store_true", help="Use slower mellow anchor instead of preserving normal tone")
    ap.add_argument("--max-pause-s", type=float, default=0.65, help="Soft-knee max internal pause seconds (<=0 disables)")
    ap.add_argument("--chapter", action="store_true", help="Treat --text as multi-paragraph chapter and chunk automatically")
    args = ap.parse_args()

    from dots_tts.runtime import DotsTtsRuntime

    runtime = DotsTtsRuntime.from_pretrained(args.model, precision="bfloat16", optimize=False)
    tts = LotmNarratorTTS(
        runtime,
        speed=args.speed,
        preserve_tone=not args.mellow_slow,
        max_pause_s=(args.max_pause_s if args.max_pause_s > 0 else None),
    )
    if args.chapter:
        wav, sr = tts.generate_chapter(args.text)
    else:
        res = tts.generate(args.text)
        wav = res["audio"].detach().float().cpu().squeeze().numpy().astype(np.float32)
        sr = int(res["sample_rate"])
    sf.write(args.out, wav, sr, subtype="PCM_16")
    print(f"Wrote {args.out} ({len(wav)/sr:.2f}s @ {sr} Hz)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
