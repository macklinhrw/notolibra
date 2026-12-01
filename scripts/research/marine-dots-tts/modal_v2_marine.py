"""V2 Marine Japanese emotion-controllable + hiss-free dots.tts-soar pipeline on Modal.

Fixes BOTH issues diagnosed in V1:
  1. Silence hiss: cleans all 3,601 training WAVs + anchors with a speech-safe two-band pause
     downward expander + clean edge trimming (removing Inworld isolator's -48..-55 dB 4-18 kHz
     pause/tail hiss while keeping spoken speech bit-exact at -135..-142 dB error).
  2. Weak emotion-tag separation:
     - Breaks the g_cond (CAM++) emotion shortcut during training by substituting a random
       neutral/calm Marine anchor x-vector on 85% of training samples (+ xvec_drop_rate=0.35),
       so the DiT cannot read emotion from g_cond and must obey <emotion> via the LLM.
     - Switches tags to non-colliding XML syntax (<calm>, <happy>, <excited>, <laughing>,
       <playful>, <angry>, <sad>, <surprised>) that never collides with [文本对应语音].
     - Balanced per-emotion multi-source manifests + 1,600 balanced cross-emotion continuation
       pairs ([JA]{neutral_A}\n<{emo}>{target_B}) with crisp 0.18s silence.
     - Stronger LLM updates (Acoustic/DiT 1.2e-5, LLM layers 9.0e-6 [0.75x], embed_tokens
       2.4e-6 [0.20x], eos_proj 3.0e-6 [0.25x]).

Usage:
  modal run modal_v2_marine.py --stage prep
  modal run modal_v2_marine.py --stage train --run-name marine_soar_emo_v2 --max-steps 1400
  modal run modal_v2_marine.py --stage eval-sweep --run-name marine_soar_emo_v2
  modal run modal_v2_marine.py --stage verify --eval-tag marine_soar_emo_v2_800
"""

from __future__ import annotations

import io
import json
import math
import os
import random
import subprocess
import time
from collections import Counter
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent

app = modal.App("marine-dots-v2")
vol = modal.Volume.from_name("tts-marine", create_if_missing=True)
vol_tgr = modal.Volume.from_name("tts-tgr", create_if_missing=False)

VOL_ROOT = Path("/vol")
VOL_TGR = Path("/vol_tgr")

# Reuse exact same image spec as modal_train_marine.py for instant Modal layer cache hit!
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

# Reuse exact same Qwen3-Omni image spec as modal_annotate_emotions.py for instant cache hit!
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

EMOTION_TAGS = ("calm", "happy", "excited", "laughing", "playful", "angry", "sad", "surprised")

# Balanced source weights for V2 single clips (sum = 0.80) + untagged (0.20) + cont pairs (0.15) + cross-emo pairs (0.35)
EMO_SOURCE_WEIGHTS: dict[str, float] = {
    "playful": 0.12,
    "happy": 0.11,
    "laughing": 0.12,
    "calm": 0.11,
    "sad": 0.09,
    "angry": 0.09,
    "excited": 0.09,
    "surprised": 0.07,
}

JAPANESE_NARRATION_CHUNKS: list[str] = [
    "夕暮れの港には、潮の香りとともに静かな波の音が響いていた。古い石畳の路地を抜けると、小さな灯台の明かりが遠くの水平線を照らしている。",
    "桟橋の先端に立つと、夜風が頬を撫でていくのが分かった。木造の船体が波に揺られるたび、きしむような低い音が暗闇に溶けていく。",
    "ポケットから取り出した古びた羅針盤の針は、かすかな光を反射しながらゆっくりと北を指していた。今夜こそ、あの霧の向こう側へ出航する時だ。",
    "「本当に大丈夫かな、ちょっと不安になってきたかも」と彼女は小さくつぶやいたが、その瞳にはもう迷いの色はなかった。",
    "翌朝、水平線から昇る朝日が海面を黄金色に染め上げた。カモメの鳴き声が空高く響き渡り、新しい旅の始まりを告げているようだった。",
    "甲板の上で熱い紅茶を一口飲むと、冷え切っていた指先までじんわりと温まってくる。これなら何時間でも舵を握っていられそうだ。",
    "地図に記された小さな島までは、順風であればあと二日ほどで着くはずだ。昨日は一日中、古い航海日誌を読み返して航路を確かめていた。",
    "遠くに白い雲の切れ間が見えた瞬間、彼女は大きく息を吸い込んで笑った。どんな嵐が待っていようと、この海だけは裏切らないと信じていたから。",
]

JAPANESE_STRESS_PROMPTS: list[dict[str, str]] = [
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
]

EMOTION_CONTROL_LINE = "ちょっと待って、本当にそんなこと言ったの？もう、信じられないんだけど。"


def _ensure_soar_pretrained() -> Path:
    tgr_cached = VOL_TGR / "pretrained" / "dots.tts-soar"
    if (tgr_cached / "model.safetensors").is_file() and (tgr_cached / "speaker_encoder.safetensors").is_file():
        return tgr_cached
    from huggingface_hub import snapshot_download

    dst = VOL_ROOT / "pretrained" / "dots.tts-soar"
    if (dst / "model.safetensors").is_file():
        return dst
    dst.mkdir(parents=True, exist_ok=True)
    snapshot_download(repo_id="dots-studio/dots.tts-soar", local_dir=str(dst), token=os.getenv("HF_TOKEN"))
    vol.commit()
    return dst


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
    """Speech-safe two-band pause & HF-hiss cleaner for 48 kHz Inworld-isolated Japanese audio.

    Preserves spoken vowels and crisp voiceless consonants (/s/, /sh/, /t/, /k/) bit-exact
    (~ -140 dB error on frames > -26 dB) while smoothly dropping internal pause/isolator hiss
    and trimming trailing exhale/hiss tails cleanly.
    """
    import numpy as np
    from scipy.ndimage import gaussian_filter1d, maximum_filter1d
    from scipy.signal import butter, sosfiltfilt

    x = wav.astype(np.float32, copy=False)
    if len(x) < int(sr * 0.15):
        return x.copy()

    sos_v = butter(4, [120.0, 4000.0], btype="bandpass", fs=sr, output="sos")
    sos_wb = butter(4, [120.0, 8500.0], btype="bandpass", fs=sr, output="sos")
    xv = sosfiltfilt(sos_v, x).astype(np.float32)
    xwb = sosfiltfilt(sos_wb, x).astype(np.float32)

    hop = int(sr * 0.005)  # 5 ms
    win = int(sr * 0.020)  # 20 ms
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

    # Zero-phase asymmetric hold: 40 ms lookahead, 65 ms hangover
    pre_fr, post_fr = 8, 13
    k_size = pre_fr + post_fr + 1
    origin = (pre_fr - post_fr) // 2
    act_held = maximum_filter1d(act_db, size=k_size, origin=origin, mode="nearest")

    # Smooth raised-cosine downward expander: >= +2 dB -> 0 dB; <= -10 dB -> -28 dB
    t = np.clip((2.0 - act_held) / 12.0, 0.0, 1.0)
    g_wb_db = -28.0 * 0.5 * (1.0 - np.cos(np.pi * t))
    g_wb_db = gaussian_filter1d(g_wb_db, sigma=2.5, mode="nearest")

    # Extra HF (>4 kHz) attenuation on non-speech frames (-16 dB) -> removes isolator treble hiss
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
    """Measure audible >4 kHz hiss in quiet frames (< -38 dB) + t=0..150ms opening burst."""
    import numpy as np

    w = wav.astype(np.float32, copy=False)
    hop = int(sr * 0.05)  # 50 ms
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

    first_speech_s = 0.0
    found_sp = False
    hi_quiet = []
    for k in range(0, max(0, len(w) - hop), hop):
        seg = w[k : k + hop]
        rms_db = float(20.0 * np.log10(np.sqrt(np.mean(seg ** 2) + 1e-16)))
        if not found_sp and rms_db > -30.0:
            first_speech_s = round(k / sr, 2)
            found_sp = True
        if rms_db < -38.0:
            hi_quiet.append(_band_hi(seg))

    t0_hi = round(_band_hi(w[: int(0.10 * sr)]), 1) if len(w) >= int(0.10 * sr) else -99.0
    if not hi_quiet:
        return {
            "quiet_frames": 0,
            "hissy_frames": 0,
            "hissy_pct": 0.0,
            "hi4_18k_med_db": -99.0,
            "hi4_18k_p90_db": -99.0,
            "t0_hi_db": t0_hi,
            "first_speech_s": first_speech_s,
        }
    hissy = sum(1 for v in hi_quiet if v > -75.0)
    return {
        "quiet_frames": len(hi_quiet),
        "hissy_frames": hissy,
        "hissy_pct": round(100.0 * hissy / len(hi_quiet), 1),
        "hi4_18k_med_db": round(float(np.median(hi_quiet)), 1),
        "hi4_18k_p90_db": round(float(np.percentile(hi_quiet, 90)), 1),
        "t0_hi_db": t0_hi,
        "first_speech_s": first_speech_s,
    }


def _estimate_f0_stats_gpu(wav_48k_t, sr: int = 48000) -> tuple[float, float]:
    import torch

    x = wav_48k_t[::3] if sr == 48000 else wav_48k_t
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


def _apply_rebalance(records: list[dict]) -> list[dict]:
    out = []
    for r in records:
        item = dict(r)
        emo = item.get("raw_emotion") or item.get("emotion", "neutral")
        item["raw_emotion"] = emo
        inten = item.get("emotion_intensity", "mid")
        para = item.get("paralinguistic", "none")
        f0 = float(item.get("f0_med_hz", 250.0))
        if para in ("laugh", "chuckle") and emo in ("playful", "happy", "neutral", "excited"):
            eff = "laughing"
        elif emo == "neutral" and (inten == "low" or f0 <= 232.0):
            eff = "calm"
        elif emo in ("playful", "happy") and inten == "high" and f0 >= 275.0:
            eff = "excited"
        else:
            eff = emo
        item["emotion"] = eff
        out.append(item)
    return out


@app.function(
    image=dots_image,
    cpu=16,
    memory=32768,
    timeout=1800,
    volumes={str(VOL_ROOT): vol},
)
def prep_dataset_v2(num_cross_emo_per_tag: int = 200) -> dict:
    """Stage 1E: Hiss-clean all 3,601 WAVs + build balanced <emotion>-tagged V2 manifests & anchors."""
    from concurrent.futures import ThreadPoolExecutor

    import numpy as np
    import soundfile as sf

    t0 = time.time()
    vol.reload()
    src_emo = VOL_ROOT / "dataset_emo"
    train_meta = _apply_rebalance(
        [json.loads(l) for l in (src_emo / "train_meta_emo.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
    )
    val_meta = _apply_rebalance(
        [json.loads(l) for l in (src_emo / "val_meta_emo.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
    )
    print(f"[Prep V2] Loaded {len(train_meta):,} train + {len(val_meta):,} val annotated clips", flush=True)

    ds_v2 = VOL_ROOT / "dataset_emo_v2"
    wav_dir = ds_v2 / "wavs"
    pair_dir = ds_v2 / "wavs_pairs"
    anc_dir = ds_v2 / "anchors"
    for d in (wav_dir, pair_dir, anc_dir):
        d.mkdir(parents=True, exist_ok=True)

    all_items = [(True, r) for r in train_meta] + [(False, r) for r in val_meta]

    def _clean_one(idx_and_item):
        idx, (is_tr, rec) = idx_and_item
        src_p = rec["audio"]
        dst_p = str(wav_dir / f"{rec['fid']}.wav")
        w, sr = sf.read(src_p, dtype="float32")
        if w.ndim > 1:
            w = w.mean(axis=1)
        m_before = _measure_hiss_metrics(w, sr) if idx < 250 else None
        wc = _clean_pause_hiss_v2(w, sr=sr, trim_edges=True)
        wc = _normalize_lufs(wc, sr=sr, target_lufs=-20.0, peak_limit_db=-1.5)
        sf.write(dst_p, wc, sr, subtype="PCM_16")
        m_after = _measure_hiss_metrics(wc, sr)
        item = dict(rec)
        item["v1_audio"] = src_p
        item["audio"] = dst_p
        item["duration_s"] = round(len(wc) / float(sr), 3)
        item["hiss_after"] = m_after
        return is_tr, item, m_before, m_after

    train_v2: list[dict] = []
    val_v2: list[dict] = []
    before_hissy_pct, after_hissy_pct = [], []
    before_med_db, after_med_db = [], []
    before_p90_db, after_p90_db = [], []

    with ThreadPoolExecutor(max_workers=16) as pool:
        for k, (is_tr, item, mb, ma) in enumerate(pool.map(_clean_one, enumerate(all_items)), 1):
            if is_tr:
                train_v2.append(item)
            else:
                val_v2.append(item)
            if mb is not None and mb["quiet_frames"] > 0 and ma["quiet_frames"] > 0:
                before_hissy_pct.append(mb["hissy_pct"])
                after_hissy_pct.append(ma["hissy_pct"])
                before_med_db.append(mb["hi4_18k_med_db"])
                after_med_db.append(ma["hi4_18k_med_db"])
                before_p90_db.append(mb["hi4_18k_p90_db"])
                after_p90_db.append(ma["hi4_18k_p90_db"])
            if k % 1000 == 0 or k == len(all_items):
                print(f"  [Prep V2] hiss-cleaned {k:,}/{len(all_items):,} WAVs ({time.time()-t0:.1f}s)", flush=True)

    hiss_audit = {
        "audited_clips": len(before_med_db),
        "hissy_pct_mean_before": round(float(np.mean(before_hissy_pct)), 1),
        "hissy_pct_mean_after": round(float(np.mean(after_hissy_pct)), 1),
        "hi4_18k_med_db_before": round(float(np.mean(before_med_db)), 1),
        "hi4_18k_med_db_after": round(float(np.mean(after_med_db)), 1),
        "hi4_18k_p90_db_before": round(float(np.mean(before_p90_db)), 1),
        "hi4_18k_p90_db_after": round(float(np.mean(after_p90_db)), 1),
    }
    print(f"[Prep V2] Hiss audit: {json.dumps(hiss_audit)}", flush=True)

    def _raw_text(r: dict) -> str:
        t = (r.get("raw_text") or r["text"]).strip()
        if t.startswith("[JA]"):
            t = t[4:].strip()
        return t

    def _write_jsonl(path: Path, rows: list[dict]):
        with path.open("w", encoding="utf-8") as f:
            for r in rows:
                f.write(json.dumps(r, ensure_ascii=False) + "\n")

    # 1. Per-emotion single manifests with XML <emo> tags (zero collision with [文本对应语音]!)
    emo_counts: dict[str, int] = {}
    for emo in EMOTION_TAGS:
        rows = [
            {"fid": r["fid"], "audio": r["audio"], "text": f"[JA]<{emo}>{_raw_text(r)}"}
            for r in train_v2
            if r["emotion"] == emo
        ]
        _write_jsonl(ds_v2 / f"train_emo_{emo}.jsonl", rows)
        emo_counts[emo] = len(rows)

    # 2. Untagged single manifest (all clips, for untagged natural Marine delivery)
    _write_jsonl(
        ds_v2 / "train_untagged.jsonl",
        [{"fid": r["fid"], "audio": r["audio"], "text": f"[JA]{_raw_text(r)}"} for r in train_v2],
    )
    _write_jsonl(
        ds_v2 / "val_tagged.jsonl",
        [
            {
                "fid": r["fid"],
                "audio": r["audio"],
                "text": (
                    f"[JA]<{r['emotion']}>{_raw_text(r)}"
                    if r["emotion"] in EMOTION_TAGS
                    else f"[JA]{_raw_text(r)}"
                ),
            }
            for r in val_v2
        ],
    )
    _write_jsonl(
        ds_v2 / "val_untagged.jsonl",
        [{"fid": r["fid"], "audio": r["audio"], "text": f"[JA]{_raw_text(r)}"} for r in val_v2],
    )
    _write_jsonl(ds_v2 / "train_meta_v2.jsonl", train_v2)
    _write_jsonl(ds_v2 / "val_meta_v2.jsonl", val_v2)

    # 3. Contiguous untagged pairs with \n separator (matches runtime continuation prompt format!) & crisp 0.18s pause
    by_st: dict[str, list[dict]] = {}
    for r in train_v2:
        by_st.setdefault(r["stream_id"], []).append(r)
    cont_jobs = []
    for _, st_recs in sorted(by_st.items()):
        st_recs.sort(key=lambda x: x["start_s"])
        k = 0
        while k + 1 < len(st_recs):
            a, b = st_recs[k], st_recs[k + 1]
            gap_s = b["start_s"] - a["end_s"]
            tot_s = a["duration_s"] + b["duration_s"] + 0.20
            if 0.0 <= gap_s <= 1.2 and tot_s <= 29.0:
                pfid = f"cont_{a['fid']}_{b['fid'].split('_')[-1]}"
                p_path = str(pair_dir / f"{pfid}.wav")
                pause_s = max(0.14, min(0.32, gap_s))
                txt = f"[JA]{_raw_text(a)}\n{_raw_text(b)}"
                cont_jobs.append((a["audio"], b["audio"], pause_s, pfid, p_path, txt))
                k += 2
            else:
                k += 1

    # 4. Balanced cross-emotion continuation pairs: [JA]{neutral/calm/playful_A}\n<{emo}>{target_B}
    # Always uses a clean calm/neutral/conversational prompt A -> target emotion B with 0.18s crisp silence!
    rng = random.Random(20261127)
    prompt_a_pool = [
        r
        for r in train_v2
        if r["emotion"] in ("calm", "neutral", "playful")
        and 5.0 <= r["duration_s"] <= 12.0
        and r.get("campp_sim", 0.0) >= 0.80
        and r["hiss_after"]["hissy_pct"] <= 20.0
    ]
    if len(prompt_a_pool) < 80:
        prompt_a_pool = [r for r in train_v2 if 5.0 <= r["duration_s"] <= 12.0 and r.get("campp_sim", 0.0) >= 0.78]

    by_emo: dict[str, list[dict]] = {e: [r for r in train_v2 if r["emotion"] == e] for e in EMOTION_TAGS}
    cross_jobs = []
    used_keys = set()
    idx_c = 0
    for emo in EMOTION_TAGS:
        targets = by_emo[emo]
        if not targets:
            continue
        made = 0
        attempts = 0
        while made < num_cross_emo_per_tag and attempts < num_cross_emo_per_tag * 20:
            attempts += 1
            a = rng.choice(prompt_a_pool)
            b = rng.choice(targets)
            if a["fid"] == b["fid"]:
                continue
            if a["duration_s"] + b["duration_s"] + 0.18 > 28.5:
                continue
            key = (a["fid"], b["fid"])
            if key in used_keys:
                continue
            used_keys.add(key)
            pfid = f"xemo2_{idx_c:04d}_{emo}"
            idx_c += 1
            p_path = str(pair_dir / f"{pfid}.wav")
            txt = f"[JA]{_raw_text(a)}\n<{emo}>{_raw_text(b)}"
            cross_jobs.append((a["audio"], b["audio"], 0.18, pfid, p_path, txt))
            made += 1

    def _concat_wav(job):
        pa, pb, pause_s, pfid, dst_p, txt = job
        wa, _ = sf.read(pa, dtype="float32")
        wb, _ = sf.read(pb, dtype="float32")
        sil = np.zeros(int(round(pause_s * 48000)), dtype=np.float32)
        comb = np.concatenate([wa, sil, wb])
        sf.write(dst_p, comb, 48000, subtype="PCM_16")
        return {"fid": pfid, "audio": dst_p, "text": txt, "duration_s": round(len(comb) / 48000.0, 3)}

    with ThreadPoolExecutor(max_workers=16) as pool:
        cont_recs = list(pool.map(_concat_wav, cont_jobs))
        cross_recs = list(pool.map(_concat_wav, cross_jobs))

    _write_jsonl(ds_v2 / "train_pairs_cont.jsonl", [{k: r[k] for k in ("fid", "audio", "text")} for r in cont_recs])
    _write_jsonl(ds_v2 / "train_pairs_cross_emo.jsonl", [{k: r[k] for k in ("fid", "audio", "text")} for r in cross_recs])
    print(f"[Prep V2] Built {len(cont_recs):,} cont pairs + {len(cross_recs):,} cross-emo pairs", flush=True)

    # 5. Select studio-quiet master_anchor + calm/energetic + 8 per-emotion anchors (penalizing pause hiss!)
    med_f0 = float(np.median([r["f0_med_hz"] for r in train_v2]))
    anchor_pool = [
        r
        for r in train_v2
        if 6.5 <= r["duration_s"] <= 11.5
        and r.get("reading_cer", 1.0) <= 0.025
        and r.get("campp_sim", 0.0) >= 0.84
        and r.get("win_bgm_resid_db", 0.0) <= -18.0
        and r["emotion"] in ("calm", "neutral", "playful")
    ]
    if len(anchor_pool) < 10:
        anchor_pool = [r for r in train_v2 if 6.0 <= r["duration_s"] <= 12.0 and r.get("campp_sim", 0.0) >= 0.82]

    def _clean_score(r):
        hm = r["hiss_after"]
        return (
            r["campp_sim"]
            - 0.0005 * abs(r["f0_med_hz"] - med_f0)
            - r.get("reading_cer", 0.0)
            - 0.003 * hm["hissy_pct"]
            - 0.002 * max(0.0, hm["hi4_18k_p90_db"] + 80.0)
        )

    master_pick = max(anchor_pool, key=_clean_score)
    anchors_meta: dict[str, dict] = {}
    qa_wavs: dict[str, bytes] = {}

    def _save_anchor(name: str, pick: dict):
        raw_t = _raw_text(pick)
        wav_bytes = Path(pick["audio"]).read_bytes()
        (anc_dir / f"{name}.wav").write_bytes(wav_bytes)
        (anc_dir / f"{name}.txt").write_text(raw_t, encoding="utf-8")
        anchors_meta[name] = {
            "fid": pick["fid"],
            "emotion": pick["emotion"],
            "duration_s": pick["duration_s"],
            "campp_sim": pick["campp_sim"],
            "f0_med_hz": pick["f0_med_hz"],
            "f0_iqr_hz": pick["f0_iqr_hz"],
            "hiss_after": pick["hiss_after"],
            "text": raw_t,
        }
        return wav_bytes

    qa_wavs["master_anchor_v2_clean.wav"] = _save_anchor("master_anchor", master_pick)
    qa_wavs["master_anchor_v1_before.wav"] = Path(master_pick["v1_audio"]).read_bytes()

    for emo in EMOTION_TAGS:
        cands = [r for r in train_v2 if r["emotion"] == emo and 5.0 <= r["duration_s"] <= 12.0]
        if not cands:
            cands = [r for r in train_v2 if r["emotion"] == emo]
        if not cands:
            continue

        def _emo_score(r):
            hm = r["hiss_after"]
            inten_bonus = 0.10 if (emo not in ("calm",) and r.get("emotion_intensity") == "high") else 0.0
            return (
                r.get("campp_sim", 0.0)
                - r.get("reading_cer", 0.0)
                + inten_bonus
                - 0.002 * hm["hissy_pct"]
            )

        pick = max(cands, key=_emo_score)
        wb = _save_anchor(f"emo_{emo}", pick)
        if emo in ("angry", "playful"):
            qa_wavs[f"sample_{emo}_v2_clean.wav"] = wb
            qa_wavs[f"sample_{emo}_v1_before.wav"] = Path(pick["v1_audio"]).read_bytes()

    # 6. Build neutral/calm Marine x-vector bank (40 cleanest calm/neutral clips + master_anchor)
    neutral_cands = sorted(
        [
            r
            for r in train_v2
            if r["emotion"] in ("calm", "neutral")
            and 4.5 <= r["duration_s"] <= 13.0
            and r.get("campp_sim", 0.0) >= 0.80
        ],
        key=lambda r: r["campp_sim"] - 0.002 * r["hiss_after"]["hissy_pct"],
        reverse=True,
    )[:40]
    neutral_pool_paths = [str(anc_dir / "master_anchor.wav")] + [r["audio"] for r in neutral_cands]
    (ds_v2 / "neutral_xvec_pool.json").write_text(
        json.dumps(neutral_pool_paths, indent=2, ensure_ascii=False), encoding="utf-8"
    )

    report = {
        "train_clips": len(train_v2),
        "val_clips": len(val_v2),
        "train_hrs": round(sum(r["duration_s"] for r in train_v2) / 3600.0, 2),
        "emo_single_counts": emo_counts,
        "cont_pairs": len(cont_recs),
        "cross_emo_pairs": len(cross_recs),
        "neutral_xvec_pool_size": len(neutral_pool_paths),
        "hiss_audit": hiss_audit,
        "anchors": anchors_meta,
        "elapsed_s": round(time.time() - t0, 1),
    }
    (ds_v2 / "prep_v2_report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
    vol.commit()
    print("\n================ MARINE V2 PREP REPORT ================", flush=True)
    print(json.dumps(report, indent=2, ensure_ascii=False), flush=True)
    return {"report": report, "qa_wavs": qa_wavs}


@app.function(
    image=dots_image,
    gpu="H100:4",
    cpu=16,
    memory=131072,
    timeout=14400,
    volumes={str(VOL_ROOT): vol, str(VOL_TGR): vol_tgr},
    secrets=[modal.Secret.from_name("huggingface")],
)
def train_soar_v2(
    run_name: str = "marine_soar_emo_v2",
    learning_rate: float = 1.2e-5,
    llm_lr_mult: float = 0.75,
    embed_lr_mult: float = 0.20,
    eos_lr_mult: float = 0.25,
    neutral_xvec_prob: float = 0.85,
    max_train_steps: int = 1400,
    save_interval: int = 200,
    eval_interval: int = 100,
    warmup_steps: int = 70,
    max_audio_seconds_in_batch: float = 55.0,
    grad_accum: int = 2,
    cfg_droprate: float = 0.15,
    xvec_drop_rate: float = 0.35,
    seed: int = 42,
) -> dict:
    """Stage 2 V2: Balanced <emotion> SFT with neutral-xvec shortcut breaking + stronger LLM LR."""
    import yaml

    vol.reload()
    soar_dir = _ensure_soar_pretrained()
    ds_v2 = VOL_ROOT / "dataset_emo_v2"
    run_dir = VOL_ROOT / "runs" / run_name
    run_dir.mkdir(parents=True, exist_ok=True)

    sources = []
    for emo, w in EMO_SOURCE_WEIGHTS.items():
        mp = ds_v2 / f"train_emo_{emo}.jsonl"
        if mp.is_file() and mp.stat().st_size > 0:
            sources.append(
                {
                    "name": f"marine_emo_{emo}",
                    "weight": float(w),
                    "pipeline": "basic",
                    "adapter": {
                        "class_name": "JsonlManifestSourceAdapter",
                        "params": {"manifest_path": str(mp), "shuffle": True},
                    },
                }
            )
    sources.append(
        {
            "name": "marine_single_untagged",
            "weight": 0.20,
            "pipeline": "basic",
            "adapter": {
                "class_name": "JsonlManifestSourceAdapter",
                "params": {"manifest_path": str(ds_v2 / "train_untagged.jsonl"), "shuffle": True},
            },
        }
    )
    cont_p = ds_v2 / "train_pairs_cont.jsonl"
    if cont_p.is_file() and cont_p.stat().st_size > 0:
        sources.append(
            {
                "name": "marine_pairs_cont",
                "weight": 0.15,
                "pipeline": "basic",
                "adapter": {
                    "class_name": "JsonlManifestSourceAdapter",
                    "params": {"manifest_path": str(cont_p), "shuffle": True},
                },
            }
        )
    xemo_p = ds_v2 / "train_pairs_cross_emo.jsonl"
    if xemo_p.is_file() and xemo_p.stat().st_size > 0:
        sources.append(
            {
                "name": "marine_pairs_cross_emo",
                "weight": 0.35,
                "pipeline": "basic",
                "adapter": {
                    "class_name": "JsonlManifestSourceAdapter",
                    "params": {"manifest_path": str(xemo_p), "shuffle": True},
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
                    "name": "marine_val_tagged",
                    "weight": 1.0,
                    "pipeline": "basic",
                    "adapter": {
                        "class_name": "JsonlManifestSourceAdapter",
                        "params": {"manifest_path": str(ds_v2 / "val_tagged.jsonl"), "shuffle": False},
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

    neutral_pool_json = str(ds_v2 / "neutral_xvec_pool.json")
    wrapper_path = run_dir / "run_train_v2.py"
    wrapper_code = f'''#!/usr/bin/env python3
"""V2 Marine SFT wrapper:
  1) Neutral-Marine xvector substitution (p={float(neutral_xvec_prob)!r}) during training
     to break the g_cond emotion shortcut so the LLM + <emotion> tags carry prosody.
  2) 4-group differential LR: Acoustic/DiT 1.0x, LLM layers {float(llm_lr_mult)!r}x,
     embed_tokens {float(embed_lr_mult)!r}x, eos_proj {float(eos_lr_mult)!r}x.
"""
import importlib.util
import json
import os
import sys
from pathlib import Path

import soundfile as sf
import torch

spec = importlib.util.spec_from_file_location("orig_train_dots_tts", "/opt/dots.tts/scripts/train_dots_tts.py")
mod = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = mod
spec.loader.exec_module(mod)

LLM_LR_MULT = {float(llm_lr_mult)!r}
EMBED_LR_MULT = {float(embed_lr_mult)!r}
EOS_LR_MULT = {float(eos_lr_mult)!r}
NEUTRAL_XVEC_PROB = {float(neutral_xvec_prob)!r}
NEUTRAL_POOL_JSON = {neutral_pool_json!r}

_loaded_model = None
_neutral_xvec_bank_cpu = None
_neutral_xvec_bank_cache = {{}}
_xvec_sub_calls = 0

_orig_from_pretrained = mod.dots_tts_model.DotsTtsModel.from_pretrained
_orig_prepare_inputs = mod.dots_tts_model.DotsTtsModel.prepare_training_inputs
_orig_adamw = mod.AdamW


def _precompute_neutral_bank(m):
    global _neutral_xvec_bank_cpu
    if not Path(NEUTRAL_POOL_JSON).is_file():
        return
    paths = json.loads(Path(NEUTRAL_POOL_JSON).read_text(encoding="utf-8"))
    local_rank = int(os.environ.get("LOCAL_RANK", "0"))
    dev = torch.device(f"cuda:{{local_rank}}" if torch.cuda.is_available() else "cpu")
    xvec_mod = m.xvector_extractor.to(dev).eval()
    embs = []
    with torch.no_grad():
        for p in paths:
            if not Path(p).is_file():
                continue
            w, _ = sf.read(p, dtype="float32")
            if w.ndim > 1:
                w = w.mean(axis=1)
            wt = torch.from_numpy(w).unsqueeze(0).unsqueeze(0).to(dev)
            e = xvec_mod(wt).detach().cpu().float().squeeze(0)
            embs.append(e)
    xvec_mod.to("cpu")
    if embs:
        _neutral_xvec_bank_cpu = torch.stack(embs, dim=0)
        if int(os.environ.get("RANK", "0")) == 0:
            print(
                f"[v2-xvec] Precomputed neutral Marine xvector bank: shape={{tuple(_neutral_xvec_bank_cpu.shape)}}, "
                f"sub_prob={{NEUTRAL_XVEC_PROB:.2f}}",
                flush=True,
            )


def _wrapped_prepare_inputs(self, data):
    global _xvec_sub_calls
    processed = _orig_prepare_inputs(self, data)
    if (
        self.training
        and NEUTRAL_XVEC_PROB > 0.0
        and _neutral_xvec_bank_cpu is not None
        and processed.get("xvector") is not None
    ):
        xvec = processed["xvector"]
        key = (xvec.device, xvec.dtype)
        bank = _neutral_xvec_bank_cache.get(key)
        if bank is None:
            bank = _neutral_xvec_bank_cpu.to(device=xvec.device, dtype=xvec.dtype)
            _neutral_xvec_bank_cache[key] = bank
        bsz = xvec.size(0)
        mask = torch.rand((bsz,), device=xvec.device) < NEUTRAL_XVEC_PROB
        if mask.any():
            idx = torch.randint(0, bank.size(0), (bsz,), device=xvec.device)
            repl = bank[idx]
            # Tiny 1.5% isotropic regularization noise inside Marine's timbre manifold
            noise_scale = 0.015 * repl.norm(dim=-1, keepdim=True) / (repl.size(-1) ** 0.5)
            repl = repl + torch.randn_like(repl) * noise_scale
            processed["xvector"] = torch.where(mask.unsqueeze(-1), repl, xvec)
        _xvec_sub_calls += 1
        if _xvec_sub_calls == 1 and int(os.environ.get("RANK", "0")) == 0:
            print(
                f"[v2-xvec] Hook ACTIVE on first training batch (bsz={{bsz}}, replaced={{int(mask.sum().item())}})",
                flush=True,
            )
    return processed


def _wrapped_from_pretrained(*args, **kwargs):
    global _loaded_model
    m = _orig_from_pretrained(*args, **kwargs)
    _precompute_neutral_bank(m)
    # Check if lm_head is untied (normally tied to embed_tokens); freeze only if untied so DDP has 0 unused params
    embed_p = m.core.llm.get_input_embeddings().weight
    out_emb = m.core.llm.get_output_embeddings()
    if out_emb is not None and out_emb.weight is not embed_p:
        out_emb.weight.requires_grad = False
        if int(os.environ.get("RANK", "0")) == 0:
            print("[v2-lr] Froze untied lm_head.weight", flush=True)
    _loaded_model = m
    return m


def _wrapped_adamw(params, lr=1e-5, weight_decay=0.01, **kwargs):
    m = _loaded_model
    acoustic_params, llm_params, embed_params, eos_params = [], [], [], []
    seen = set()
    for name, p in m.named_parameters():
        if not p.requires_grad or id(p) in seen:
            continue
        seen.add(id(p))
        if "embed_tokens" in name or "lm_head" in name:
            if EMBED_LR_MULT > 0.0:
                embed_params.append(p)
            else:
                p.requires_grad = False
        elif "eos_proj" in name:
            if EOS_LR_MULT > 0.0:
                eos_params.append(p)
            else:
                p.requires_grad = False
        elif name.startswith("core.llm."):
            if LLM_LR_MULT > 0.0:
                llm_params.append(p)
            else:
                p.requires_grad = False
        else:
            acoustic_params.append(p)

    groups = []
    if acoustic_params:
        groups.append({{"params": acoustic_params, "lr": lr, "weight_decay": weight_decay}})
    if llm_params:
        groups.append({{"params": llm_params, "lr": lr * LLM_LR_MULT, "weight_decay": weight_decay}})
    if embed_params:
        groups.append({{"params": embed_params, "lr": lr * EMBED_LR_MULT, "weight_decay": weight_decay}})
    if eos_params:
        groups.append({{"params": eos_params, "lr": lr * EOS_LR_MULT, "weight_decay": weight_decay}})

    if int(os.environ.get("RANK", "0")) == 0:
        print(
            f"[v2-lr] Acoustic/DiT={{sum(p.numel() for p in acoustic_params):,}} @ {{lr:.2e}} | "
            f"LLM={{sum(p.numel() for p in llm_params):,}} @ {{lr*LLM_LR_MULT:.2e}} | "
            f"Embed={{sum(p.numel() for p in embed_params):,}} @ {{lr*EMBED_LR_MULT:.2e}} | "
            f"EOS={{sum(p.numel() for p in eos_params):,}} @ {{lr*EOS_LR_MULT:.2e}}",
            flush=True,
        )
    return _orig_adamw(groups, lr=lr, weight_decay=weight_decay, **kwargs)


mod.dots_tts_model.DotsTtsModel.from_pretrained = _wrapped_from_pretrained
mod.dots_tts_model.DotsTtsModel.prepare_training_inputs = _wrapped_prepare_inputs
mod.AdamW = _wrapped_adamw

if __name__ == "__main__":
    mod.main()
'''
    wrapper_path.write_text(wrapper_code, encoding="utf-8")
    vol.commit()

    cmd = [
        "accelerate",
        "launch",
        "--num_processes",
        "4",
        "--mixed_precision",
        "bf16",
        str(wrapper_path),
        "--config",
        str(cfg_path),
    ]
    print("Launching Marine V2 SFT:", " ".join(cmd), flush=True)
    t0 = time.time()
    log_path = run_dir / "train_stdout.log"
    with log_path.open("a", encoding="utf-8") as logf:
        proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1)
        assert proc.stdout is not None
        for line in proc.stdout:
            print(line, end="", flush=True)
            logf.write(line)
            if any(tok in line for tok in ("Saved checkpoint", "checkpoint-", "Validation", "val_loss", "step=", "[v2-")):
                logf.flush()
            if "Saved checkpoint" in line or "checkpoint-" in line:
                try:
                    vol.commit()
                except Exception as exc:
                    print(f"[warn] vol.commit failed: {exc}", flush=True)
        rc = proc.wait()
    vol.commit()
    if rc != 0:
        raise RuntimeError(f"V2 train exited with code {rc}")
    ckpts = sorted(str(p) for p in run_dir.glob("checkpoint-*") if p.is_dir())
    return {"run_name": run_name, "run_dir": str(run_dir), "elapsed_s": round(time.time() - t0, 1), "checkpoints": ckpts}


@app.function(
    image=dots_image,
    gpu=["H100", "L40S", "A100-80GB"],
    cpu=4,
    memory=32768,
    timeout=3600,
    volumes={str(VOL_ROOT): vol, str(VOL_TGR): vol_tgr},
    secrets=[modal.Secret.from_name("huggingface")],
)
def eval_v2_checkpoint(
    model_path: str,
    tag: str,
    num_steps: int = 10,
    guidance_scale: float = 1.20,
    speaker_scale: float = 1.5,
) -> dict:
    """Comprehensive V2 eval: hiss floor + 8-chunk narration + 5 stress tests + 4-mode emotion matrix."""
    import numpy as np
    import soundfile as sf
    import torch

    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    vol.reload()
    t0 = time.time()
    anc_dir = VOL_ROOT / "dataset_emo_v2" / "anchors"
    master_wav_p = anc_dir / "master_anchor.wav"
    master_txt = (anc_dir / "master_anchor.txt").read_text(encoding="utf-8").strip()

    runtime = DotsTtsRuntime.from_pretrained(model_path, precision="bfloat16", optimize=False, max_generate_length=500)
    xvec_extractor = runtime.model.xvector_extractor

    anchor_wav, _ = sf.read(str(master_wav_p), dtype="float32")
    with torch.inference_mode():
        a_t = torch.from_numpy(anchor_wav).to("cuda")
        anchor_f0, _ = _estimate_f0_stats_gpu(a_t, 48000)
        anchor_emb = xvec_extractor(a_t.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
        anchor_emb /= np.linalg.norm(anchor_emb) + 1e-12

    out_dir = VOL_ROOT / "evals_v2" / tag
    out_dir.mkdir(parents=True, exist_ok=True)
    returned_wavs: dict[str, bytes] = {}

    def _run_gen(text: str, prompt_audio: str | None, prompt_text: str | None, cfg: float = guidance_scale):
        seed_everything(42)
        res = runtime.generate(
            text=text,
            prompt_audio_path=prompt_audio,
            prompt_text=prompt_text,
            language="JA",
            normalize_text=False,
            num_steps=num_steps,
            guidance_scale=cfg,
            speaker_scale=speaker_scale,
        )
        wav = res["audio"].detach().float().cpu().squeeze().numpy().astype(np.float32)
        sr = int(res["sample_rate"])
        raw_rms_db = round(float(20.0 * np.log10(np.sqrt(np.mean(wav ** 2) + 1e-12))), 1)
        wav_n = _normalize_lufs(wav, sr=sr, target_lufs=-20.0)
        with torch.inference_mode():
            wt = torch.from_numpy(wav_n).to("cuda")
            f0_m, f0_i = _estimate_f0_stats_gpu(wt, sr)
            emb = xvec_extractor(wt.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
            emb /= np.linalg.norm(emb) + 1e-12
        sim = float(np.dot(emb, anchor_emb))
        hiss = _measure_hiss_metrics(wav_n, sr)
        return wav_n, sr, emb, sim, f0_m, f0_i, raw_rms_db, hiss

    def _save_wav(fname: str, wav_n, sr: int = 48000):
        sf.write(str(out_dir / fname), wav_n, sr, subtype="PCM_16")
        buf = io.BytesIO()
        sf.write(buf, wav_n, sr, format="WAV", subtype="PCM_16")
        returned_wavs[fname] = buf.getvalue()

    # 1. 8-chunk Japanese narration stability + hiss audit
    chunk_wavs, chunk_embs, chunk_f0s, chunk_hiss = [], [], [], []
    for txt in JAPANESE_NARRATION_CHUNKS:
        wn, sr, emb, sim, f0_m, _, _, hm = _run_gen(txt, str(master_wav_p), master_txt)
        chunk_wavs.append(wn)
        chunk_embs.append(emb)
        chunk_f0s.append(f0_m)
        chunk_hiss.append(hm)
    pause = np.zeros(int(0.35 * 48000), dtype=np.float32)
    stitched = np.concatenate([x for w in chunk_wavs for x in (w, pause)][:-1])
    _save_wav(f"{tag}_narration_8chunks.wav", stitched, 48000)
    embs_arr = np.stack(chunk_embs, axis=0)
    adj_sims = [float(np.dot(embs_arr[i], embs_arr[i + 1])) for i in range(len(embs_arr) - 1)]
    anc_sims = [float(np.dot(embs_arr[i], anchor_emb)) for i in range(len(embs_arr))]
    f0_jumps = [abs(chunk_f0s[i + 1] - chunk_f0s[i]) for i in range(len(chunk_f0s) - 1) if chunk_f0s[i] > 0 and chunk_f0s[i + 1] > 0]

    # 2. 5 Japanese stress tests + hiss audit
    stress_results = []
    for item in JAPANESE_STRESS_PROMPTS:
        pid = item["id"]
        wn, sr, _, sim, f0_m, f0_i, raw_db, hm = _run_gen(item["text"], str(master_wav_p), master_txt)
        _save_wav(f"{tag}_{pid}.wav", wn, sr)
        stress_results.append(
            {
                "id": pid,
                "label": item["label"],
                "duration_s": round(len(wn) / sr, 2),
                "campp_sim": round(sim, 4),
                "f0_med_hz": round(f0_m, 1),
                "hiss": hm,
            }
        )

    # 3. Same-sentence 9-tag emotion controllability across 3 primary modes + zero-prompt sanity check
    emo_modes: dict[str, list[dict]] = {
        "mode1_master_cont": [],
        "mode2_master_xvec": [],
        "mode3_emo_anchor": [],
        "mode0_no_prompt": [],
    }
    all_tags = ("untagged",) + EMOTION_TAGS
    for emo in all_tags:
        txt_e = EMOTION_CONTROL_LINE if emo == "untagged" else f"<{emo}>{EMOTION_CONTROL_LINE}"
        # Mode 1: Single master_anchor + continuation prompt + <emo>
        wn, sr, _, sim, f0_m, f0_i, raw_db, hm = _run_gen(txt_e, str(master_wav_p), master_txt)
        _save_wav(f"{tag}_m1_cont_{emo}.wav", wn, sr)
        emo_modes["mode1_master_cont"].append(
            {
                "emotion": emo,
                "dur_s": round(len(wn) / sr, 2),
                "campp_sim": round(sim, 4),
                "f0_hz": round(f0_m, 1),
                "iqr_hz": round(f0_i, 1),
                "raw_rms_db": raw_db,
                "t0_hi_db": hm["t0_hi_db"],
                "hissy_pct": hm["hissy_pct"],
            }
        )

        # Mode 2: Single master_anchor xvec-only (prompt_text=None) + <emo>
        wn2, sr2, _, sim2, f0_m2, f0_i2, raw_db2, hm2 = _run_gen(txt_e, str(master_wav_p), None)
        _save_wav(f"{tag}_m2_xvec_{emo}.wav", wn2, sr2)
        emo_modes["mode2_master_xvec"].append(
            {
                "emotion": emo,
                "dur_s": round(len(wn2) / sr2, 2),
                "campp_sim": round(sim2, 4),
                "f0_hz": round(f0_m2, 1),
                "iqr_hz": round(f0_i2, 1),
                "raw_rms_db": raw_db2,
                "hissy_pct": hm2["hissy_pct"],
            }
        )

        # Mode 3: Matching per-emotion anchor + <emo>
        if emo != "untagged" and (anc_dir / f"emo_{emo}.wav").is_file():
            ea_wav = str(anc_dir / f"emo_{emo}.wav")
            ea_txt = (anc_dir / f"emo_{emo}.txt").read_text(encoding="utf-8").strip()
            wn3, sr3, _, sim3, f0_m3, f0_i3, raw_db3, hm3 = _run_gen(txt_e, ea_wav, ea_txt)
            _save_wav(f"{tag}_m3_emoanc_{emo}.wav", wn3, sr3)
            emo_modes["mode3_emo_anchor"].append(
                {
                    "emotion": emo,
                    "dur_s": round(len(wn3) / sr3, 2),
                    "campp_sim": round(sim3, 4),
                    "f0_hz": round(f0_m3, 1),
                    "iqr_hz": round(f0_i3, 1),
                    "raw_rms_db": raw_db3,
                }
            )

    # Mode 0: Zero-prompt single-speaker check on 5 contrasting emotions
    for emo in ("calm", "angry", "laughing", "sad", "excited"):
        wn0, sr0, _, sim0, f0_m0, f0_i0, raw_db0, hm0 = _run_gen(f"<{emo}>{EMOTION_CONTROL_LINE}", None, None)
        _save_wav(f"{tag}_m0_noprompt_{emo}.wav", wn0, sr0)
        emo_modes["mode0_no_prompt"].append(
            {
                "emotion": emo,
                "dur_s": round(len(wn0) / sr0, 2),
                "campp_sim": round(sim0, 4),
                "f0_hz": round(f0_m0, 1),
                "iqr_hz": round(f0_i0, 1),
                "raw_rms_db": raw_db0,
            }
        )

    # Compute spread metrics (higher F0/IQR/dur spread across tags = stronger emotional differentiation!)
    def _spread(rows):
        f0s = [r["f0_hz"] for r in rows if r["f0_hz"] > 0]
        durs = [r["dur_s"] for r in rows]
        iqrs = [r["iqr_hz"] for r in rows if r["iqr_hz"] > 0]
        return {
            "f0_std_hz": round(float(np.std(f0s)), 1) if f0s else 0.0,
            "f0_range_hz": round(float(max(f0s) - min(f0s)), 1) if f0s else 0.0,
            "dur_std_s": round(float(np.std(durs)), 2) if durs else 0.0,
            "dur_range_s": round(float(max(durs) - min(durs)), 2) if durs else 0.0,
            "iqr_range_hz": round(float(max(iqrs) - min(iqrs)), 1) if iqrs else 0.0,
            "campp_mean": round(float(np.mean([r["campp_sim"] for r in rows])), 4) if rows else 0.0,
            "early_eos_count": sum(1 for r in rows if r["dur_s"] < 2.0),
        }

    summary = {
        "tag": tag,
        "model_path": model_path,
        "anchor_f0_hz": round(anchor_f0, 1),
        "narration_8chunk": {
            "adj_campp_mean": round(float(np.mean(adj_sims)), 4),
            "adj_campp_min": round(float(np.min(adj_sims)), 4),
            "anchor_campp_mean": round(float(np.mean(anc_sims)), 4),
            "anchor_campp_min": round(float(np.min(anc_sims)), 4),
            "f0_mean_hz": round(float(np.mean([x for x in chunk_f0s if x > 0])), 1),
            "f0_jump_mean_hz": round(float(np.mean(f0_jumps)), 1) if f0_jumps else 0.0,
            "hissy_pct_mean": round(float(np.mean([h["hissy_pct"] for h in chunk_hiss])), 1),
            "hi4_18k_p90_mean_db": round(float(np.mean([h["hi4_18k_p90_db"] for h in chunk_hiss])), 1),
            "t0_hi_mean_db": round(float(np.mean([h["t0_hi_db"] for h in chunk_hiss])), 1),
            "first_speech_mean_s": round(float(np.mean([h["first_speech_s"] for h in chunk_hiss])), 2),
        },
        "stress_tests": stress_results,
        "stress_hiss_summary": {
            "hissy_pct_mean": round(float(np.mean([s["hiss"]["hissy_pct"] for s in stress_results])), 1),
            "hi4_18k_p90_mean_db": round(float(np.mean([s["hiss"]["hi4_18k_p90_db"] for s in stress_results])), 1),
            "t0_hi_mean_db": round(float(np.mean([s["hiss"]["t0_hi_db"] for s in stress_results])), 1),
            "first_speech_mean_s": round(float(np.mean([s["hiss"]["first_speech_s"] for s in stress_results])), 2),
        },
        "emotion_spread": {k: _spread(v) for k, v in emo_modes.items()},
        "emotion_modes": emo_modes,
        "elapsed_s": round(time.time() - t0, 1),
    }
    (out_dir / "eval_summary.json").write_text(json.dumps(summary, indent=2, ensure_ascii=False), encoding="utf-8")
    vol.commit()
    print(f"[{tag}] V2 EVAL DONE in {summary['elapsed_s']}s", flush=True)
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
def verify_v2_blind(eval_tag: str) -> dict:
    """Blind Qwen3-Omni-30B audit: classify emotion + transcribe Japanese + check for hiss/tag leakage."""
    import re

    import librosa
    import soundfile as sf
    import torch
    from transformers import Qwen3OmniMoeProcessor, Qwen3OmniMoeThinkerForConditionalGeneration

    vol.reload()
    t0 = time.time()
    ev_dir = VOL_ROOT / "evals_v2" / eval_tag
    if not ev_dir.is_dir():
        raise FileNotFoundError(f"Missing eval dir: {ev_dir}")

    model_id = "Qwen/Qwen3-Omni-30B-A3B-Instruct"
    processor = Qwen3OmniMoeProcessor.from_pretrained(model_id)
    model = Qwen3OmniMoeThinkerForConditionalGeneration.from_pretrained(
        model_id,
        dtype=torch.bfloat16,
        device_map="auto",
    ).eval()

    prompt_txt = (
        "Listen carefully to this Japanese speech clip. Output ONLY a JSON object with keys:\n"
        '- "transcript": exact verbatim Japanese transcription (include any stray English words or tags if spoken aloud!)\n'
        '- "emotion": one of [calm, neutral, happy, playful, excited, laughing, angry, sad, surprised]\n'
        '- "intensity": one of [low, mid, high]\n'
        '- "audio_artifacts": one of [clean, slight_hiss, loud_hiss, cut_off, glitch]\n'
        '- "delivery_notes": concise 6-12 word English description of pitch, speed, and vocal emotion'
    )

    wavs = sorted(ev_dir.glob("*.wav"))
    # Audit stress tests + all mode1/mode2/mode3/mode0 emotion clips (skip 80s stitched narration)
    wavs = [p for p in wavs if "narration_8chunks" not in p.name]
    results = []

    for idx in range(0, len(wavs), 8):
        batch_paths = wavs[idx : idx + 8]
        audios = []
        texts = []
        for p in batch_paths:
            w, sr = sf.read(str(p), dtype="float32")
            if w.ndim > 1:
                w = w.mean(axis=1)
            if sr != 16000:
                w = librosa.resample(w, orig_sr=sr, target_sr=16000)
            audios.append(w)
            conv = [
                {
                    "role": "user",
                    "content": [
                        {"type": "audio", "audio": str(p)},
                        {"type": "text", "text": prompt_txt},
                    ],
                }
            ]
            texts.append(processor.apply_chat_template(conv, add_generation_prompt=True, tokenize=False))

        inputs = processor(text=texts, audio=audios, return_tensors="pt", padding=True, sampling_rate=16000)
        inputs = {k: v.to(model.device) if hasattr(v, "to") else v for k, v in inputs.items()}
        with torch.inference_mode():
            out_ids = model.generate(**inputs, max_new_tokens=160, do_sample=False)
        gen_ids = out_ids[:, inputs["input_ids"].shape[1] :]
        decoded = processor.batch_decode(gen_ids, skip_special_tokens=True)

        for p, raw in zip(batch_paths, decoded):
            parsed = {}
            m = re.search(r"\{.*\}", raw, re.DOTALL)
            if m:
                try:
                    parsed = json.loads(m.group(0))
                except Exception:
                    parsed = {"raw": raw.strip()}
            else:
                parsed = {"raw": raw.strip()}
            results.append({"file": p.name, **parsed})

    # Score blind emotion accuracy per mode
    mode_scores = {}
    for mode_prefix in ("_m1_cont_", "_m2_xvec_", "_m3_emoanc_", "_m0_noprompt_"):
        sub = [r for r in results if mode_prefix in r["file"] and not r["file"].endswith("_untagged.wav")]
        exact = 0
        broad = 0
        broad_groups = {
            "calm": {"calm", "neutral", "sad"},
            "happy": {"happy", "playful", "excited", "laughing"},
            "excited": {"excited", "happy", "surprised", "playful"},
            "laughing": {"laughing", "happy", "playful"},
            "playful": {"playful", "happy", "laughing"},
            "angry": {"angry", "surprised"},
            "sad": {"sad", "calm"},
            "surprised": {"surprised", "excited", "angry"},
        }
        details = []
        for r in sub:
            target = r["file"].split(mode_prefix)[-1].removesuffix(".wav")
            pred = str(r.get("emotion", "")).lower().strip()
            if pred == target:
                exact += 1
            if pred in broad_groups.get(target, {target}):
                broad += 1
            details.append({"target": target, "pred": pred, "intensity": r.get("intensity"), "artifacts": r.get("audio_artifacts"), "notes": r.get("delivery_notes"), "transcript": r.get("transcript")})
        mode_scores[mode_prefix.strip("_")] = {
            "n": len(sub),
            "exact_match": exact,
            "broad_match": broad,
            "unique_preds": len({d["pred"] for d in details}),
            "details": details,
        }

    report = {
        "eval_tag": eval_tag,
        "mode_scores": mode_scores,
        "stress_audits": [r for r in results if any(s["id"] in r["file"] for s in JAPANESE_STRESS_PROMPTS)],
        "elapsed_s": round(time.time() - t0, 1),
    }
    (ev_dir / "blind_verify_report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
    vol.commit()
    print(json.dumps(report, indent=2, ensure_ascii=False), flush=True)
    return report


@app.function(
    image=dots_image,
    cpu=4,
    memory=8192,
    timeout=1800,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def push_v2_to_hf(
    model_path: str = "/vol/runs/marine_soar_emo_v2/checkpoint-00001200/model",
    repo_id: str = "macklinrw/dots-tts-marine-soar-v2",
    private: bool = True,
    wrapper_py: str = "",
    readme_md: str = "",
    assets_only: bool = False,
) -> dict:
    """Upload V2 checkpoint + clean anchors + emo_bank + speed_bank + marine_emotion_tts.py + README to HF."""
    from huggingface_hub import HfApi

    vol.reload()
    api = HfApi(token=os.environ["HF_TOKEN"])
    api.create_repo(repo_id=repo_id, repo_type="model", private=private, exist_ok=True)
    if not assets_only:
        api.upload_folder(folder_path=model_path, repo_id=repo_id, repo_type="model")

    extras = []
    ds_v2 = VOL_ROOT / "dataset_emo_v2"
    anc_dir = ds_v2 / "anchors"
    if not assets_only and anc_dir.is_dir():
        api.upload_folder(folder_path=str(anc_dir), path_in_repo="anchors", repo_id=repo_id, repo_type="model")
        extras.append("anchors/*")
    bank_dir = ds_v2 / "emo_bank"
    if not assets_only and bank_dir.is_dir():
        api.upload_folder(folder_path=str(bank_dir), path_in_repo="emo_bank", repo_id=repo_id, repo_type="model")
        extras.append("emo_bank/*")
    speed_dir = ds_v2 / "speed_bank"
    if speed_dir.is_dir():
        api.upload_folder(folder_path=str(speed_dir), path_in_repo="speed_bank", repo_id=repo_id, repo_type="model")
        extras.append("speed_bank/*")
    if wrapper_py.strip():
        api.upload_file(
            path_or_fileobj=wrapper_py.encode("utf-8"),
            path_in_repo="marine_emotion_tts.py",
            repo_id=repo_id,
            repo_type="model",
        )
        extras.append("marine_emotion_tts.py")
    if readme_md.strip():
        api.upload_file(
            path_or_fileobj=readme_md.encode("utf-8"),
            path_in_repo="README.md",
            repo_id=repo_id,
            repo_type="model",
        )
        extras.append("README.md")

    repo_files = sorted(api.list_repo_files(repo_id=repo_id, repo_type="model"))
    return {
        "url": f"https://huggingface.co/{repo_id}",
        "private": private,
        "model_path": model_path,
        "assets_only": assets_only,
        "extras": extras,
        "repo_files": repo_files,
    }


@app.function(
    image=dots_image,
    gpu=["H100", "L40S", "A100-80GB"],
    cpu=4,
    memory=32768,
    timeout=600,
    volumes={str(VOL_ROOT): vol},
)
def synth_custom_line(
    text: str,
    wrapper_py: str,
    model_path: str = "/vol/runs/marine_soar_emo_v2/checkpoint-00001200/model",
    variants: list[dict] | None = None,
) -> dict:
    """Synthesize a custom Japanese line through MarineEmotionController across speed/emotion variants."""
    import importlib.util
    import re
    import sys

    import numpy as np
    import soundfile as sf
    import torch

    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    vol.reload()
    tmp_mod = Path("/tmp/marine_emotion_tts_mod.py")
    tmp_mod.write_text(wrapper_py, encoding="utf-8")
    spec = importlib.util.spec_from_file_location("marine_emotion_tts_mod", str(tmp_mod))
    mod = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = mod
    spec.loader.exec_module(mod)

    runtime = DotsTtsRuntime.from_pretrained(model_path, precision="bfloat16", optimize=False, max_generate_length=500)
    ctrl = mod.MarineEmotionController(runtime, assets_dir=VOL_ROOT / "dataset_emo_v2")
    xvec_mod = runtime.model.xvector_extractor
    m_unit = ctrl.master_unit

    if not variants:
        variants = [
            {"name": "01_normal_ref", "tempo": 1.00, "split_sentences": False},
            {"name": "02_master_080", "tempo": 0.80, "split_sentences": False},
            {"name": "03_master_072", "tempo": 0.72, "split_sentences": False},
            {"name": "04_master_065", "tempo": 0.65, "split_sentences": False},
            {"name": "05_master_072_sents", "tempo": 0.72, "split_sentences": True},
        ]

    n_chars = len(re.sub(r"[、。！？「」『』・\s\.,!?\-]", "", text))
    wavs_out: dict[str, bytes] = {}
    rows = []
    normal_cps = None

    for v in variants:
        tempo = float(v.get("tempo", 1.0))
        p_wav = ctrl._get_stretched_prompt(ctrl.master_wav, tempo)
        p_txt = ctrl.master_txt
        # Keep EXACT unshifted master_anchor xvector so tone & timbre stay 100% identical to normal Marine!
        master_xvec = (m_unit * ctrl.mean_norm).astype(np.float32) if m_unit is not None else None

        if v.get("split_sentences"):
            sents = [s.strip() for s in re.split(r"(?<=[。！？])", text) if s.strip()]
            pieces = []
            pause = np.zeros(int(0.35 * 48000), dtype=np.float32)
            for idx_s, s_txt in enumerate(sents):
                seed_everything(42 + idx_s)
                with ctrl._override_xvec(master_xvec):
                    res = runtime.generate(
                        text=s_txt,
                        prompt_audio_path=p_wav,
                        prompt_text=p_txt,
                        language="JA",
                        normalize_text=False,
                        num_steps=10,
                        guidance_scale=1.25,
                        speaker_scale=1.5,
                    )
                w_s = res["audio"].detach().float().cpu().squeeze().numpy().astype(np.float32)
                if idx_s > 0:
                    pieces.append(pause)
                pieces.append(w_s)
            wav = np.concatenate(pieces)
            sr = 48000
        else:
            seed_everything(42)
            with ctrl._override_xvec(master_xvec):
                res = runtime.generate(
                    text=text,
                    prompt_audio_path=p_wav,
                    prompt_text=p_txt,
                    language="JA",
                    normalize_text=False,
                    num_steps=10,
                    guidance_scale=1.25,
                    speaker_scale=1.5,
                )
            wav = res["audio"].detach().float().cpu().squeeze().numpy().astype(np.float32)
            sr = int(res["sample_rate"])

        wn = _normalize_lufs(wav, sr=sr, target_lufs=-20.0)

        hop = int(sr * 0.02)
        n_fr = len(wn) // hop
        fr = wn[: n_fr * hop].reshape(n_fr, hop)
        db = 20.0 * np.log10(np.sqrt(np.mean(fr * fr, axis=1) + 1e-12))
        sp_s = float(np.sum(db > -34.0) * 0.02)
        art_cps = round(n_chars / max(0.3, sp_s), 2)
        if v["name"] == "01_normal_ref":
            normal_cps = art_cps

        with torch.inference_mode():
            wt = torch.from_numpy(wn).to("cuda")
            f0_m, _ = _estimate_f0_stats_gpu(wt, sr)
            e = xvec_mod(wt.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
            e /= np.linalg.norm(e) + 1e-12
        sim = float(np.dot(e, m_unit)) if m_unit is not None else 0.0

        fname = f"{v['name']}.wav"
        buf = io.BytesIO()
        sf.write(buf, wn, sr, format="WAV", subtype="PCM_16")
        wavs_out[fname] = buf.getvalue()
        rows.append(
            {
                "name": v["name"],
                "tempo": tempo,
                "split_sentences": bool(v.get("split_sentences")),
                "dur_s": round(len(wn) / float(sr), 2),
                "speaking_s": round(sp_s, 2),
                "art_cps": art_cps,
                "f0_hz": round(f0_m, 1),
                "campp_sim": round(sim, 4),
            }
        )

    if normal_cps:
        for r in rows:
            r["rel_speed"] = round(r["art_cps"] / normal_cps, 2)
    return {"text": text, "rows": rows, "wavs": wavs_out}


@app.local_entrypoint()
def main(
    stage: str = "prep",
    run_name: str = "marine_soar_emo_v2",
    model_path: str = "",
    tag: str = "marine_soar_emo_v2_800",
    eval_tag: str = "marine_soar_emo_v2_800",
    repo_id: str = "macklinrw/dots-tts-marine-soar-v2",
    assets_only: bool = False,
    text: str = "",
    max_steps: int = 1400,
    save_interval: int = 200,
    lr: float = 1.2e-5,
    llm_lr_mult: float = 0.75,
    embed_lr_mult: float = 0.20,
    eos_lr_mult: float = 0.25,
    neutral_xvec_prob: float = 0.85,
    guidance_scale: float = 1.20,
):
    out_root = SCRIPT_DIR / "out" / "v2"
    out_root.mkdir(parents=True, exist_ok=True)

    if stage == "prep":
        res = prep_dataset_v2.remote()
        (out_root / "prep_v2_report.json").write_text(json.dumps(res["report"], indent=2, ensure_ascii=False), encoding="utf-8")
        qa_dir = out_root / "qa_hiss_clean"
        qa_dir.mkdir(parents=True, exist_ok=True)
        for fname, data in res["qa_wavs"].items():
            (qa_dir / fname).write_bytes(data)
        print(json.dumps(res["report"], indent=2, ensure_ascii=False))
    elif stage == "train":
        res = train_soar_v2.remote(
            run_name=run_name,
            learning_rate=lr,
            llm_lr_mult=llm_lr_mult,
            embed_lr_mult=embed_lr_mult,
            eos_lr_mult=eos_lr_mult,
            neutral_xvec_prob=neutral_xvec_prob,
            max_train_steps=max_steps,
            save_interval=save_interval,
        )
        (out_root / f"{run_name}_train_result.json").write_text(json.dumps(res, indent=2, ensure_ascii=False), encoding="utf-8")
        print(json.dumps(res, indent=2, ensure_ascii=False))
    elif stage == "eval":
        res = eval_v2_checkpoint.remote(model_path=model_path, tag=tag, guidance_scale=guidance_scale)
        ev_dir = out_root / "evals" / tag
        ev_dir.mkdir(parents=True, exist_ok=True)
        (ev_dir / "eval_summary.json").write_text(json.dumps(res["summary"], indent=2, ensure_ascii=False), encoding="utf-8")
        for fname, data in res["wavs"].items():
            (ev_dir / fname).write_bytes(data)
        print(json.dumps(res["summary"], indent=2, ensure_ascii=False))
    elif stage == "eval-sweep":
        steps_list = [600, 800, 1000, 1200, 1400]
        args = [
            (f"/vol/runs/{run_name}/checkpoint-{st:08d}/model", f"{run_name}_{st}", 10, guidance_scale, 1.5)
            for st in steps_list
        ]
        results = list(eval_v2_checkpoint.starmap(args))
        summaries = []
        for r in results:
            t = r["summary"]["tag"]
            ev_dir = out_root / "evals" / t
            ev_dir.mkdir(parents=True, exist_ok=True)
            (ev_dir / "eval_summary.json").write_text(json.dumps(r["summary"], indent=2, ensure_ascii=False), encoding="utf-8")
            for fname, data in r["wavs"].items():
                (ev_dir / fname).write_bytes(data)
            summaries.append(r["summary"])
        (out_root / f"{run_name}_sweep_summary.json").write_text(json.dumps(summaries, indent=2, ensure_ascii=False), encoding="utf-8")
        for s in summaries:
            n8 = s["narration_8chunk"]
            sh = s["stress_hiss_summary"]
            m1 = s["emotion_spread"]["mode1_master_cont"]
            m2 = s["emotion_spread"]["mode2_master_xvec"]
            m3 = s["emotion_spread"]["mode3_emo_anchor"]
            print(
                f"{s['tag']} | narr adj={n8['adj_campp_mean']} anc={n8['anchor_campp_mean']} f0={n8['f0_mean_hz']} "
                f"hissy={sh['hissy_pct_mean']}% t0={sh['t0_hi_mean_db']}dB 1st_sp={sh['first_speech_mean_s']}s | "
                f"M1 f0_rng={m1['f0_range_hz']} dur_rng={m1['dur_range_s']} eos={m1['early_eos_count']} | "
                f"M2 f0_rng={m2['f0_range_hz']} dur_rng={m2['dur_range_s']} | M3 f0_rng={m3['f0_range_hz']}"
            )
    elif stage == "verify":
        rep = verify_v2_blind.remote(eval_tag=eval_tag)
        ev_dir = out_root / "evals" / eval_tag
        ev_dir.mkdir(parents=True, exist_ok=True)
        (ev_dir / "blind_verify_report.json").write_text(json.dumps(rep, indent=2, ensure_ascii=False), encoding="utf-8")
    elif stage == "push-hf":
        ckpt = model_path or f"/vol/runs/{run_name}/checkpoint-00001200/model"
        wrapper_src = (SCRIPT_DIR / "marine_emotion_tts.py").read_text(encoding="utf-8")
        readme_md = """---
license: apache-2.0
language:
  - ja
tags:
  - tts
  - dots-tts
  - japanese
  - emotion-control
---

# dots-tts-marine-soar-v2

48 kHz Japanese fine-tune of `dots-studio/dots.tts-soar` on Houshou Marine solo streams (`marine_soar_emo_v2`, step `1,200`) with studio-clean pause denoising and an emotion-steering bank (`anchors/` + `emo_bank/` + `marine_emotion_tts.py`).

## Training & Curation Summary
- **Source data:** 29 solo Japanese talking streams (54.5 hrs raw, 48 kHz Opus) -> `inworld/voice-isolator` 48 kHz vocal isolation -> dual-ASR verification (`Qwen/Qwen3-ASR-1.7B` + `nvidia/parakeet-tdt_ctc-0.6b-ja`, phonetic reading CER `<= 0.08`) -> CAM++ centroid filtering (`>= 0.72`) -> **`3,536` train clips (`9.93 hrs`) + `65` held-out stream val clips**.
- **Hiss removal:** Speech-safe two-band pause downward expander + clean edge trim across all `3,601` WAVs and anchors (opening `t=0` 4-18 kHz floor `-44.5 dB` -> **`-108.6 dB`**, hissy quiet frames `33-46%` -> **`6.0%`**, blind `Qwen3-Omni-30B` artifact audit **`100% clean`**).
- **Emotion annotations:** `Qwen/Qwen3-Omni-30B-A3B-Instruct` across all clips, rebalanced into 8 tags (`<calm>`, `<sad>`, `<angry>`, `<laughing>`, `<excited>`, `<happy>`, `<playful>`, `<surprised>`) with balanced multi-source weights, `1,600` cross-emotion continuation pairs, and `85%` neutral-Marine `xvector` substitution during SFT (`xvec_drop_rate=0.35`, 4-group differential LR: DiT `1.2e-5`, LLM `9.0e-6`, embed `2.4e-6`, EOS `3.0e-6`).
- **8-chunk Japanese narration lock:** adj CAM++ **`0.9059`** (min `0.8826`), anchor CAM++ **`0.8894`** (min `0.8713`), F0 `256.5 Hz`.

## Usage (`DotsTtsRuntime` & `FastDotsTtsEngine`)

Always pass `language="JA"` and `normalize_text=False` (built into `MarineEmotionController`).

```python
from dots_tts.runtime import DotsTtsRuntime
from marine_emotion_tts import MarineEmotionController
import soundfile as sf

runtime = DotsTtsRuntime.from_pretrained(
    "macklinrw/dots-tts-marine-soar-v2",
    precision="bfloat16",
    optimize=False,
)
marine = MarineEmotionController(runtime, steering_mode="anchor_steer")  # or "xvec_steer"

# Single utterance with leading emotion tag
res = marine.generate("<angry>ちょっと待って、本当にそんなこと言ったの？もう、信じられないんだけど。")
sf.write("angry.wav", res["audio"].float().cpu().squeeze().numpy(), res["sample_rate"])

# Multi-segment script with inline emotion & speed switches
wav, sr = marine.generate_script(
    "<slow>夕暮れの港には、静かな波の音が響いていた。<laughing speed=1.0>あはは、傘忘れちゃった！"
)
sf.write("script.wav", wav, sr)

# Tone-preserving speed control (preserve_tone=True default keeps normal Marine tone + unshifted master g_cond,
# with smooth tanh soft-knee pause compression knee_s=0.25 -> max_pause_s=0.60):
# Presets: "very_slow" (~0.74x), "slow" (~0.84x), "normal" (1.0x), "fast" (~1.25x), or float in [0.55, 1.50]
res_slow = marine.generate("夕暮れの港には、静かな波の音が響いていた。", speed="slow")
res_learner = marine.generate(
    "こんにちは！日本語の練習ですね、すごくいいですよ。学校で日本語のクラスを勉強しているんですね。",
    speed="very_slow",       # or speed=0.74
    max_pause_s=0.60,        # soft-knee cap (None to disable)
)
res_custom = marine.generate("<calm>小さな灯台の明かりが遠くの水平線を照らしている。", speed=0.80)
# Set preserve_tone=False (or --mellow-slow on CLI) to use the mellower late-night speed_slow anchor instead.
```

For `FastDotsTtsEngine` batched inference, call `marine.generate_batch_fast(texts, engine=engine, generate_batch_fast_fn=generate_batch_fast, speed="slow")` (grouping texts by `(emotion, speed)` per batch).
"""
        res = push_v2_to_hf.remote(
            model_path=ckpt,
            repo_id=repo_id,
            private=True,
            wrapper_py=wrapper_src,
            readme_md=readme_md,
            assets_only=assets_only,
        )
        (out_root / "hf_push_v2.json").write_text(json.dumps(res, indent=2, ensure_ascii=False), encoding="utf-8")
        print(json.dumps(res, indent=2, ensure_ascii=False))
    elif stage == "synth":
        ckpt = model_path or f"/vol/runs/{run_name}/checkpoint-00001200/model"
        wrapper_src = (SCRIPT_DIR / "marine_emotion_tts.py").read_text(encoding="utf-8")
        res = synth_custom_line.remote(text=text, wrapper_py=wrapper_src, model_path=ckpt)
        s_dir = out_root / "custom_synth"
        s_dir.mkdir(parents=True, exist_ok=True)
        (s_dir / "summary.json").write_text(json.dumps({"text": res["text"], "rows": res["rows"]}, indent=2, ensure_ascii=False), encoding="utf-8")
        for fn, data in res["wavs"].items():
            (s_dir / fn).write_bytes(data)
        for r in res["rows"]:
            print(
                f"  {r['name']:20s} | dur={r['dur_s']:5.2f}s  speech={r['speaking_s']:5.2f}s  "
                f"art_cps={r['art_cps']:5.2f} ({r.get('rel_speed',1.0):.2f}x)  f0={r['f0_hz']:5.1f}Hz  sim={r['campp_sim']:.4f}"
            )
    else:
        raise ValueError(f"Unknown stage: {stage}")
