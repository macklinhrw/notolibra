"""Tag-routing emotion & tone-preserving speed controller for macklinrw/dots-tts-marine-soar-v2.

Supports both ``DotsTtsRuntime`` (generate / generate_stream) and ``FastDotsTtsEngine``
(``generate_batch_fast`` from ``dots_tts_fast_compat.py``).

Supported emotion tags (leading or multi-segment inline):
  <calm>, <sad>, <angry>, <laughing>, <excited>, <happy>, <playful>, <surprised>

Supported speed controls:
  - Presets: "very_slow" (~0.74x), "slow" (~0.84x), "normal" (1.0x), "fast" (~1.30x)
  - Continuous float: 0.55 .. 1.50 (e.g. speed=0.80)
  - Tone-preserving by default (``preserve_tone=True``): keeps ``master_anchor``'s exact
    normal tone and unshifted CAM++ x-vector, re-anchoring cadence per sentence with a
    0.72x prompt (~0.84x purely neural) plus gentle transparent WSOLA only below 0.84x,
    and compresses excessive silent gaps with a smooth tanh soft-knee (0.25s -> 0.60s)
    so short commas stay shorter than full sentence breaks.
  - Set ``preserve_tone=False`` to opt into the mellower late-night ``speed_slow`` anchor.
  - Inline tag syntax also supported: <slow>, <very_slow>, <fast>, <speed=0.8>,
    or combined <calm speed=0.8> / <angry speed="0.85">.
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

SUPPORTED_EMOTIONS: tuple[str, ...] = (
    "calm",
    "sad",
    "angry",
    "laughing",
    "excited",
    "happy",
    "playful",
    "surprised",
)
SPEED_PRESETS: tuple[str, ...] = ("very_slow", "slow", "normal", "fast")
PRESET_TO_FLOAT: dict[str, float] = {
    "very_slow": 0.74,
    "slow": 0.84,
    "normal": 1.00,
    "fast": 1.25,
}

# Matches <angry>, <slow>, <very_slow>, <fast>, <speed=0.8>, <calm speed=0.8>, <angry speed="0.85">
_TAG_PATTERN_STR = (
    r"<\s*(?:"
    r"(?P<emo>" + "|".join(SUPPORTED_EMOTIONS) + r")(?:\s+speed\s*=\s*[\"']?(?P<emo_speed>[0-9.]+|very_slow|slow|normal|fast)[\"']?)?"
    r"|(?P<sp_preset>very_slow|slow|normal|fast)"
    r"|speed\s*=\s*[\"']?(?P<sp_val>[0-9.]+|very_slow|slow|normal|fast)[\"']?"
    r")\s*>"
)
_LEADING_TAG_RE = re.compile(r"^\s*" + _TAG_PATTERN_STR + r"\s*", re.IGNORECASE)
_INLINE_TAG_RE = re.compile(_TAG_PATTERN_STR, re.IGNORECASE)
_JA_SENT_SPLIT_RE = re.compile(r"(?<=[。！？!?])")

# Optional light Arabic numeral -> Japanese kanji helper (dots.tts JA runs with normalize_text=False)
_JP_DIGITS = "〇一二三四五六七八九"
_ARABIC_YEAR_RE = re.compile(r"(?<!\d)(\d{4})(年)")
_ARABIC_NUM_RE = re.compile(r"(?<!\d)(\d{1,8})(?!\d)")


def _int_to_jp_kanji(n: int) -> str:
    if n == 0:
        return "ゼロ"
    if n >= 100_000_000:
        return str(n)
    parts: list[str] = []
    if n >= 10_000:
        man, n = divmod(n, 10_000)
        parts.append((_int_to_jp_kanji(man) if man > 1 else "") + "万")
    for unit, sym in ((1000, "千"), (100, "百"), (10, "十")):
        q, n = divmod(n, unit)
        if q:
            parts.append(("" if q == 1 else _JP_DIGITS[q]) + sym)
    if n:
        parts.append(_JP_DIGITS[n])
    return "".join(parts)


def normalize_japanese_numerals(text: str) -> str:
    """Convert raw Arabic integers (e.g., 2026年, 12本, 50時間) to natural Japanese kanji."""
    text = _ARABIC_YEAR_RE.sub(lambda m: _int_to_jp_kanji(int(m.group(1))) + m.group(2), text)
    text = _ARABIC_NUM_RE.sub(lambda m: _int_to_jp_kanji(int(m.group(1))), text)
    return text


def _parse_speed_value(val: str | float | int | None) -> str | float | None:
    if val is None:
        return None
    if isinstance(val, (int, float)):
        f = float(val)
        if not (0.55 <= f <= 1.50):
            raise ValueError(f"Continuous speed must be in [0.55, 1.50], got {f}")
        return f
    s = str(val).strip().lower()
    if s in SPEED_PRESETS:
        return s
    try:
        f = float(s.rstrip("x"))
    except ValueError as exc:
        raise ValueError(
            f"Unsupported speed={val!r}. Expected one of {SPEED_PRESETS} or a float in [0.55, 1.50]."
        ) from exc
    if not (0.55 <= f <= 1.50):
        raise ValueError(f"Continuous speed must be in [0.55, 1.50], got {f}")
    return f


def _speed_as_float(speed: str | float) -> float:
    return PRESET_TO_FLOAT[speed] if isinstance(speed, str) else float(speed)


def _extract_tag_match(m: re.Match[str]) -> tuple[str | None, str | float | None]:
    emo = m.group("emo")
    if emo:
        sp = _parse_speed_value(m.group("emo_speed")) if m.group("emo_speed") else None
        return emo.lower(), sp
    if m.group("sp_preset"):
        return None, m.group("sp_preset").lower()
    if m.group("sp_val"):
        return None, _parse_speed_value(m.group("sp_val"))
    return None, None


def parse_emotion_tag(text: str) -> tuple[str | None, str]:
    """Backwards-compatible helper returning ``(emotion, body_text)`` (strips any speed tag too)."""
    emo, _, body = parse_control_tags(text)
    return emo, body


def parse_control_tags(text: str) -> tuple[str | None, str | float | None, str]:
    """Extract optional leading ``<emotion>`` and/or ``<speed>`` tag(s)."""
    emo: str | None = None
    speed: str | float | None = None
    rem = text
    while True:
        m = _LEADING_TAG_RE.match(rem)
        if not m:
            break
        e, s = _extract_tag_match(m)
        if e is not None:
            emo = e
        if s is not None:
            speed = s
        rem = rem[m.end() :]
    return emo, speed, rem.strip()


def split_tagged_segments(script: str) -> list[tuple[str | None, str | float | None, str]]:
    """Split a multi-tag Japanese script into ``[(emotion, speed, text), ...]`` segments."""
    segments: list[tuple[str | None, str | float | None, str]] = []
    cur_emo: str | None = None
    cur_speed: str | float | None = None
    pos = 0
    for m in _INLINE_TAG_RE.finditer(script):
        chunk = script[pos : m.start()].strip()
        if chunk:
            segments.append((cur_emo, cur_speed, chunk))
        e, s = _extract_tag_match(m)
        if e is not None:
            cur_emo = e
            if s is not None:
                cur_speed = s
        elif s is not None:
            cur_speed = s
        pos = m.end()
    tail = script[pos:].strip()
    if tail:
        segments.append((cur_emo, cur_speed, tail))
    return segments


def split_japanese_sentences(text: str) -> list[str]:
    """Split multi-sentence Japanese text cleanly on ``。！？`` boundaries."""
    parts = [s.strip() for s in _JA_SENT_SPLIT_RE.split(text.strip()) if s.strip()]
    return parts or ([text.strip()] if text.strip() else [])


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
    """Apply gentle WSOLA tempo polish to a float32 waveform array via ffmpeg."""
    if abs(tempo - 1.0) < 0.015 or len(wav) < int(0.1 * sr):
        return wav.astype(np.float32, copy=False)
    with tempfile.TemporaryDirectory(prefix="marine_wsola_") as td:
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
    max_pause_s: float = 0.60,
    scale_s: float = 0.90,
    edge_pad_s: float = 0.05,
    xfade_s: float = 0.020,
) -> np.ndarray:
    """Trim leading/trailing dead air and smoothly compress long internal pauses.

    Uses a smooth tanh soft-knee above ``knee_s`` so relative phrasing is preserved:
      - <= 0.25s comma pauses stay untouched
      - 0.45s clause pauses -> ~0.33s
      - 0.80s sentence pauses -> ~0.44s
      - 1.50s+ long gaps -> ~0.55-0.60s (asymptotically capped at ``max_pause_s``)
    """
    x = wav.astype(np.float32, copy=False)
    hop = int(sr * 0.01)  # 10 ms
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
class EmotionRoutingPlan:
    emotion: str | None
    speed: str | float
    model_text: str
    prompt_audio_path: str
    prompt_text: str | None
    custom_xvec: np.ndarray | None
    speaker_scale: float
    post_tempo: float = 1.0
    split_sentences: bool = False


class MarineEmotionController:
    """Routes ``<emotion>`` and tone-preserving ``speed`` controls for Marine V2."""

    def __init__(
        self,
        runtime: Any,
        *,
        assets_dir: str | Path | None = None,
        steering_mode: str = "anchor_steer",
        speed: str | float = "normal",
        preserve_tone: bool = True,
        max_pause_s: float | None = 0.60,
        alpha: float | None = None,
        guidance_scale: float = 1.25,
        num_steps: int = 10,
        normalize_ja_numbers: bool = True,
        prompt_cache_dir: str | Path | None = None,
    ):
        if steering_mode not in ("anchor_steer", "xvec_steer", "tag_only"):
            raise ValueError(f"Unsupported steering_mode={steering_mode!r}")

        self.runtime = runtime
        self.assets_dir = Path(assets_dir) if assets_dir is not None else Path(runtime.pretrained_path)
        self.steering_mode = steering_mode
        self.default_speed = _parse_speed_value(speed) or "normal"
        self.preserve_tone = bool(preserve_tone)
        self.max_pause_s = float(max_pause_s) if max_pause_s is not None else None
        self.alpha = (
            float(alpha)
            if alpha is not None
            else (2.0 if steering_mode == "anchor_steer" else 3.0)
        )
        self.guidance_scale = float(guidance_scale)
        self.num_steps = int(num_steps)
        self.normalize_ja_numbers = bool(normalize_ja_numbers)
        self.prompt_cache_dir = (
            Path(prompt_cache_dir)
            if prompt_cache_dir is not None
            else Path(tempfile.gettempdir()) / "marine_dots_speed_cache"
        )

        anc_dir = self.assets_dir / "anchors"
        bank_dir = self.assets_dir / "emo_bank"
        sp_dir = self.assets_dir / "speed_bank"

        self.master_wav = anc_dir / "master_anchor.wav"
        self.master_txt = (anc_dir / "master_anchor.txt").read_text(encoding="utf-8").strip()

        self.pure_anchors: dict[str, tuple[Path, str]] = {}
        for emo in SUPPORTED_EMOTIONS:
            wp = bank_dir / f"pure_{emo}.wav"
            tp = bank_dir / f"pure_{emo}.txt"
            if wp.is_file() and tp.is_file():
                self.pure_anchors[emo] = (wp, tp.read_text(encoding="utf-8").strip())

        self.speed_anchors: dict[str, tuple[Path, str]] = {}
        for sp_name in ("very_slow", "slow", "fast"):
            wp = sp_dir / f"speed_{sp_name}.wav"
            tp = sp_dir / f"speed_{sp_name}.txt"
            if wp.is_file() and tp.is_file():
                self.speed_anchors[sp_name] = (wp, tp.read_text(encoding="utf-8").strip())

        centroids_path = bank_dir / "centroids.npz"
        self.emo_centroids: dict[str, np.ndarray] = {}
        self.global_centroid: np.ndarray | None = None
        self.mean_norm: float = 1.0
        self.master_unit: np.ndarray | None = None

        if centroids_path.is_file():
            z = np.load(str(centroids_path))
            self.mean_norm = float(z["mean_norm"][0])
            self.global_centroid = z["global_centroid"].astype(np.float32)
            for emo in SUPPORTED_EMOTIONS:
                key = f"emo_{emo}"
                if key in z:
                    self.emo_centroids[emo] = z[key].astype(np.float32)

        self.slow_dir: np.ndarray | None = None
        sp_vec_path = sp_dir / "speed_vectors.npz"
        if sp_vec_path.is_file():
            sz = np.load(str(sp_vec_path))
            if "slow_dir" in sz:
                self.slow_dir = sz["slow_dir"].astype(np.float32)
            if "mean_norm" in sz and self.mean_norm == 1.0:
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
        """Time-stretch ONLY the reference prompt audio via WSOLA (cached on disk)."""
        if abs(tempo - 1.0) < 0.02:
            return str(src_wav)
        self.prompt_cache_dir.mkdir(parents=True, exist_ok=True)
        key = hashlib.sha1(f"{src_wav.resolve()}:{tempo:.3f}".encode("utf-8")).hexdigest()[:12]
        dst = self.prompt_cache_dir / f"{src_wav.stem}_t{tempo:.2f}_{key}.wav"
        if not dst.is_file():
            subprocess.run(
                [
                    "ffmpeg",
                    "-y",
                    "-loglevel",
                    "error",
                    "-i",
                    str(src_wav),
                    "-filter:a",
                    _atempo_filter_chain(tempo),
                    "-ar",
                    "48000",
                    "-ac",
                    "1",
                    str(dst),
                ],
                check=True,
            )
        return str(dst)

    def _build_steered_xvec(
        self,
        *,
        emotion: str | None,
        alpha: float,
        slow_beta: float,
        force_master: bool = False,
    ) -> np.ndarray | None:
        if self.master_unit is None:
            return None
        vec = self.master_unit.copy()
        changed = force_master
        if emotion is not None and self.global_centroid is not None and emotion in self.emo_centroids and alpha != 0.0:
            vec = vec + float(alpha) * (self.emo_centroids[emotion] - self.global_centroid)
            changed = True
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
        emotion: str | None = None,
        speed: str | float | None = None,
        preserve_tone: bool | None = None,
        steering_mode: str | None = None,
        alpha: float | None = None,
        speaker_scale: float | None = None,
    ) -> EmotionRoutingPlan:
        parsed_emo, parsed_speed, body = parse_control_tags(text)
        emo = emotion.lower() if emotion else parsed_emo
        if emo is not None and emo not in SUPPORTED_EMOTIONS:
            raise ValueError(f"Unsupported emotion={emo!r}. Supported: {SUPPORTED_EMOTIONS}")

        eff_speed = (
            _parse_speed_value(speed)
            if speed is not None
            else (parsed_speed if parsed_speed is not None else self.default_speed)
        )
        if eff_speed is None:
            eff_speed = "normal"
        sp_float = _speed_as_float(eff_speed)
        keep_tone = self.preserve_tone if preserve_tone is None else bool(preserve_tone)

        if self.normalize_ja_numbers:
            body = normalize_japanese_numerals(body)

        mode = steering_mode or self.steering_mode
        eff_alpha = self.alpha if alpha is None else float(alpha)

        # Case 1: Untagged speech with speed control
        if emo is None:
            if abs(sp_float - 1.0) < 0.03:
                return EmotionRoutingPlan(
                    emotion=None,
                    speed=eff_speed,
                    model_text=body,
                    prompt_audio_path=str(self.master_wav),
                    prompt_text=self.master_txt,
                    custom_xvec=None,
                    speaker_scale=1.5 if speaker_scale is None else float(speaker_scale),
                )
            if keep_tone and sp_float < 0.97:
                # Tone-preserving slow mode: keep master_anchor + unshifted master g_cond,
                # stretch prompt to 0.72x and split sentences (~0.84x purely neural!), plus
                # gentle transparent WSOLA polish ONLY when slower than 0.84x.
                post_t = max(0.70, min(1.0, sp_float / 0.84)) if sp_float < 0.84 else 1.0
                return EmotionRoutingPlan(
                    emotion=None,
                    speed=eff_speed,
                    model_text=body,
                    prompt_audio_path=self._get_stretched_prompt(self.master_wav, 0.72),
                    prompt_text=self.master_txt,
                    custom_xvec=self._build_steered_xvec(emotion=None, alpha=0.0, slow_beta=0.0, force_master=True),
                    speaker_scale=1.5 if speaker_scale is None else float(speaker_scale),
                    post_tempo=post_t,
                    split_sentences=True,
                )
            if sp_float > 1.03:
                if "fast" in self.speed_anchors and not keep_tone:
                    bw, bt = self.speed_anchors["fast"]
                    slow_b = -1.5
                    p_tempo = max(0.85, min(1.20, sp_float / 1.25))
                else:
                    bw, bt = self.master_wav, self.master_txt
                    slow_b = 0.0 if keep_tone else -1.0
                    p_tempo = min(1.30, sp_float)
                return EmotionRoutingPlan(
                    emotion=None,
                    speed=eff_speed,
                    model_text=body,
                    prompt_audio_path=self._get_stretched_prompt(bw, p_tempo),
                    prompt_text=bt,
                    custom_xvec=self._build_steered_xvec(emotion=None, alpha=0.0, slow_beta=slow_b, force_master=keep_tone),
                    speaker_scale=1.5 if speaker_scale is None else float(speaker_scale),
                )
            # Mellower slow-anchor mode (preserve_tone=False)
            sp_key = "very_slow" if eff_speed == "very_slow" else "slow"
            bw, bt = self.speed_anchors.get(sp_key, (self.master_wav, self.master_txt))
            rel_t = 1.0 if isinstance(eff_speed, str) else max(0.65, min(1.05, sp_float / 0.87))
            slow_b = 2.0 if sp_float <= 0.78 else 1.2
            return EmotionRoutingPlan(
                emotion=None,
                speed=eff_speed,
                model_text=body,
                prompt_audio_path=self._get_stretched_prompt(bw, rel_t),
                prompt_text=bt,
                custom_xvec=self._build_steered_xvec(emotion=None, alpha=0.0, slow_beta=slow_b),
                speaker_scale=1.6 if sp_float <= 0.78 else 1.5,
            )

        # Case 2: Emotion tag (+ optional speed control)
        tagged = f"<{emo}>{body}"
        post_t = max(0.75, min(1.0, sp_float / 0.86)) if sp_float < 0.86 else 1.0
        prompt_t = 0.72 if sp_float < 0.95 else (min(1.25, sp_float) if sp_float > 1.05 else 1.0)
        slow_b = 0.0 if keep_tone else ((1.0 - sp_float) * 6.0)

        if mode == "tag_only":
            return EmotionRoutingPlan(
                emotion=emo,
                speed=eff_speed,
                model_text=tagged,
                prompt_audio_path=self._get_stretched_prompt(self.master_wav, prompt_t),
                prompt_text=self.master_txt,
                custom_xvec=self._build_steered_xvec(emotion=None, alpha=0.0, slow_beta=slow_b, force_master=keep_tone),
                speaker_scale=1.5 if speaker_scale is None else float(speaker_scale),
                post_tempo=post_t,
                split_sentences=(sp_float < 0.95),
            )
        if mode == "xvec_steer":
            return EmotionRoutingPlan(
                emotion=emo,
                speed=eff_speed,
                model_text=tagged,
                prompt_audio_path=str(self.master_wav),
                prompt_text=None,
                custom_xvec=self._build_steered_xvec(emotion=emo, alpha=eff_alpha, slow_beta=slow_b),
                speaker_scale=2.0 if speaker_scale is None else float(speaker_scale),
                post_tempo=post_t,
                split_sentences=(sp_float < 0.95),
            )
        p_wav, p_txt = self.pure_anchors.get(emo, (self.master_wav, self.master_txt))
        return EmotionRoutingPlan(
            emotion=emo,
            speed=eff_speed,
            model_text=tagged,
            prompt_audio_path=self._get_stretched_prompt(p_wav, prompt_t),
            prompt_text=p_txt,
            custom_xvec=self._build_steered_xvec(emotion=emo, alpha=eff_alpha, slow_beta=slow_b),
            speaker_scale=1.8 if speaker_scale is None else float(speaker_scale),
            post_tempo=post_t,
            split_sentences=(sp_float < 0.95),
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
        emotion: str | None = None,
        speed: str | float | None = None,
        preserve_tone: bool | None = None,
        max_pause_s: float | None = -1.0,
        steering_mode: str | None = None,
        alpha: float | None = None,
        speaker_scale: float | None = None,
        guidance_scale: float | None = None,
        num_steps: int | None = None,
        ode_method: str = "euler",
    ) -> dict[str, Any]:
        """Generate 48 kHz Marine Japanese audio with automatic emotion, speed & pause control."""
        plan = self.resolve_plan(
            text,
            emotion=emotion,
            speed=speed,
            preserve_tone=preserve_tone,
            steering_mode=steering_mode,
            alpha=alpha,
            speaker_scale=speaker_scale,
        )
        eff_max_pause = self.max_pause_s if max_pause_s == -1.0 else max_pause_s
        n_steps = self.num_steps if num_steps is None else int(num_steps)
        g_scale = self.guidance_scale if guidance_scale is None else float(guidance_scale)

        body_for_split = plan.model_text
        emo_prefix = ""
        if plan.emotion is not None and body_for_split.startswith(f"<{plan.emotion}>"):
            emo_prefix = f"<{plan.emotion}>"
            body_for_split = body_for_split[len(emo_prefix) :]

        sents = split_japanese_sentences(body_for_split) if plan.split_sentences else [body_for_split]
        if len(sents) <= 1:
            with self._override_xvec(plan.custom_xvec):
                res = self.runtime.generate(
                    text=plan.model_text,
                    prompt_audio_path=plan.prompt_audio_path,
                    prompt_text=plan.prompt_text,
                    language="JA",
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

        # Sentence-by-sentence tone-preserving synthesis with clean natural pauses
        sr = int(self.runtime.sample_rate)
        sent_gap = np.zeros(int(round(0.42 * sr)), dtype=np.float32)
        pieces: list[np.ndarray] = []
        last_res: dict[str, Any] = {}
        for idx, sent in enumerate(sents):
            with self._override_xvec(plan.custom_xvec):
                last_res = self.runtime.generate(
                    text=f"{emo_prefix}{sent}",
                    prompt_audio_path=plan.prompt_audio_path,
                    prompt_text=plan.prompt_text,
                    language="JA",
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

    def generate_stream(
        self,
        text: str,
        *,
        emotion: str | None = None,
        speed: str | float | None = None,
        preserve_tone: bool | None = None,
        steering_mode: str | None = None,
        alpha: float | None = None,
        speaker_scale: float | None = None,
        guidance_scale: float | None = None,
        num_steps: int | None = None,
        ode_method: str = "euler",
    ) -> Iterator[torch.Tensor]:
        """Stream 48 kHz audio chunks with automatic ``<emotion>`` and ``speed`` routing."""
        plan = self.resolve_plan(
            text,
            emotion=emotion,
            speed=speed,
            preserve_tone=preserve_tone,
            steering_mode=steering_mode,
            alpha=alpha,
            speaker_scale=speaker_scale,
        )
        with self._override_xvec(plan.custom_xvec):
            yield from self.runtime.generate_stream(
                text=plan.model_text,
                prompt_audio_path=plan.prompt_audio_path,
                prompt_text=plan.prompt_text,
                language="JA",
                normalize_text=False,
                num_steps=self.num_steps if num_steps is None else int(num_steps),
                guidance_scale=self.guidance_scale if guidance_scale is None else float(guidance_scale),
                speaker_scale=plan.speaker_scale,
                ode_method=ode_method,
            )

    def generate_script(
        self,
        script: str,
        *,
        speed: str | float | None = None,
        preserve_tone: bool | None = None,
        pause_s: float = 0.40,
        max_pause_s: float | None = -1.0,
        steering_mode: str | None = None,
        alpha: float | None = None,
        guidance_scale: float | None = None,
        num_steps: int | None = None,
    ) -> tuple[np.ndarray, int]:
        """Synthesize a multi-segment script with inline ``<emotion>`` and ``<speed>`` switches."""
        segs = split_tagged_segments(script)
        if not segs:
            return np.zeros(0, dtype=np.float32), int(self.runtime.sample_rate)
        sr = int(self.runtime.sample_rate)
        pause = np.zeros(int(round(pause_s * sr)), dtype=np.float32)
        pieces: list[np.ndarray] = []
        for idx, (emo, seg_sp, body) in enumerate(segs):
            res = self.generate(
                body,
                emotion=emo,
                speed=seg_sp if seg_sp is not None else speed,
                preserve_tone=preserve_tone,
                max_pause_s=max_pause_s,
                steering_mode=steering_mode,
                alpha=alpha,
                guidance_scale=guidance_scale,
                num_steps=num_steps,
            )
            wav = res["audio"].detach().float().cpu().squeeze().numpy().astype(np.float32)
            if idx > 0 and len(pause) > 0:
                pieces.append(pause)
            pieces.append(wav)
        return np.concatenate(pieces), sr

    def generate_batch_fast(
        self,
        texts: list[str],
        *,
        engine: Any,
        generate_batch_fast_fn: Any,
        emotion: str | None = None,
        speed: str | float | None = None,
        preserve_tone: bool | None = None,
        max_pause_s: float | None = -1.0,
        steering_mode: str | None = None,
        alpha: float | None = None,
        speaker_scale: float | None = None,
        guidance_scale: float | None = None,
        num_steps: int | None = None,
        ode_method: str = "euler",
    ) -> list[dict[str, Any]]:
        """Batched FastDotsTtsEngine synthesis sharing one emotion + speed routing plan per batch."""
        plans = [
            self.resolve_plan(
                t,
                emotion=emotion,
                speed=speed,
                preserve_tone=preserve_tone,
                steering_mode=steering_mode,
                alpha=alpha,
                speaker_scale=speaker_scale,
            )
            for t in texts
        ]
        keys = {(p.emotion, p.speed) for p in plans}
        if len(keys) > 1:
            raise ValueError(
                f"FastDotsTtsEngine batch requires one (emotion, speed) per batch, got {sorted(map(str, keys))}. "
                "Group texts by (emotion, speed) before calling generate_batch_fast."
            )
        p0 = plans[0]
        eff_max_pause = self.max_pause_s if max_pause_s == -1.0 else max_pause_s
        with self._override_xvec(p0.custom_xvec):
            results = generate_batch_fast_fn(
                self.runtime,
                [p.model_text for p in plans],
                engine=engine,
                prompt_audio=p0.prompt_audio_path,
                prompt_text=p0.prompt_text,
                language="JA",
                template_name="tts",
                num_steps=self.num_steps if num_steps is None else int(num_steps),
                speaker_scale=p0.speaker_scale,
                normalize_text=False,
                ode_method=ode_method,
                guidance_scale=self.guidance_scale if guidance_scale is None else float(guidance_scale),
            )
        if eff_max_pause is not None or abs(p0.post_tempo - 1.0) >= 0.015:
            out_results = []
            for r in results:
                sr = int(r["sample_rate"])
                w = r["audio"].detach().float().cpu().squeeze().numpy().astype(np.float32)
                w = self._postprocess(w, sr, post_tempo=p0.post_tempo, max_pause_s=eff_max_pause)
                nr = dict(r)
                nr["audio"] = torch.from_numpy(w).unsqueeze(0)
                out_results.append(nr)
            return out_results
        return results


def _cli() -> None:
    parser = argparse.ArgumentParser(description="Generate Marine Japanese TTS with <emotion> & speed controls.")
    parser.add_argument("--model", default="macklinrw/dots-tts-marine-soar-v2")
    parser.add_argument("--text", required=True, help="Japanese text with optional <emotion> / <slow> / <speed=0.8> tags.")
    parser.add_argument("--output", default="marine_out.wav")
    parser.add_argument("--mode", choices=("anchor_steer", "xvec_steer", "tag_only"), default="anchor_steer")
    parser.add_argument("--speed", default="normal", help="very_slow | slow | normal | fast | float in [0.55, 1.50]")
    parser.add_argument("--mellow-slow", action="store_true", help="Use mellower late-night slow anchor instead of tone-preserving master tone")
    parser.add_argument("--max-pause", type=float, default=0.60, help="Soft-knee max pause duration in seconds (0 to disable)")
    parser.add_argument("--alpha", type=float, default=None)
    parser.add_argument("--cfg", type=float, default=1.25)
    parser.add_argument("--steps", type=int, default=10)
    parser.add_argument("--seed", type=int, default=42)
    parser.add_argument("--precision", default="bfloat16")
    args = parser.parse_args()

    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    seed_everything(args.seed)
    runtime = DotsTtsRuntime.from_pretrained(args.model, precision=args.precision, optimize=False)
    ctrl = MarineEmotionController(
        runtime,
        steering_mode=args.mode,
        speed=args.speed,
        preserve_tone=not args.mellow_slow,
        max_pause_s=args.max_pause if args.max_pause > 0 else None,
        alpha=args.alpha,
        guidance_scale=args.cfg,
        num_steps=args.steps,
    )
    wav, sr = ctrl.generate_script(args.text)
    sf.write(args.output, wav, sr, subtype="PCM_16")
    print(f"Wrote {args.output} ({len(wav)/sr:.2f}s @ {sr} Hz)")


if __name__ == "__main__":
    _cli()
