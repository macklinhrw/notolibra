"""Stage 0 Feasibility & Zero-Shot Audition for 8082Audio 《诡秘之主》 Narrator (武文 / Wu Wen).

Tests two critical feasibility questions on a 90s pure-narrator slice + 60s mixed-cast slice:
  1. Can we strip 8082Audio's heavy orchestral/piano BGM + 3D SFX to studio-clean 48 kHz vocals?
     Compares: raw vs inworld vs inworld+hiss_clean vs stereo-demucs vs stereo-demucs->inworld+hiss_clean.
  2. How well does CAM++ separate Narrator (武文) from Klein (唐子晰), and how good is zero-shot
     Mandarin dots.tts-soar on the cleaned Narrator anchor?

Reuses exact Modal image specs from marine-dots-tts so images hit warm cache immediately,
and reuses /vol_tgr/pretrained/dots.tts-soar with zero re-download.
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
OUT_DIR = SCRIPT_DIR / "out" / "audition"

app = modal.App("lotm-dots-audition")
vol_tgr = modal.Volume.from_name("tts-tgr", create_if_missing=False)
vol_lotm = modal.Volume.from_name("tts-lotm", create_if_missing=True)

GPU_POOL = ["L40S", "H100", "A100-80GB"]

# Exact same spec as modal_curate_marine.py -> instant Modal cache hit!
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

# Exact same spec as modal_v2_marine.py -> instant Modal cache hit!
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

TEST_PROMPTS: list[dict[str, str]] = [
    {
        "id": "01_lotm_narration",
        "label": "LOTM dark Victorian narration",
        "text": "浓雾笼罩的廷根市正值深夜，煤气路灯在潮湿的石板路上投下昏黄而摇曳的光晕。他微微压低礼帽，将那本泛黄的笔记收入怀中，转身消失在寂静的街角。",
    },
    {
        "id": "02_suspense_tension",
        "label": "Suspense & dramatic tension",
        "text": "灰雾之上，古老的青铜长桌静静矗立。就在他睁开双眼的刹那，一阵仿佛来自远古深渊的低语骤然在耳畔回荡，令人不寒而栗。",
    },
    {
        "id": "03_modern_literary",
        "label": "Modern calm literary prose",
        "text": "秋日的傍晚，微风拂过老城区的梧桐树梢，落叶沿着青石巷缓缓飘落。茶馆的木门轻轻推开，屋里飘出一缕温热而熟悉的龙井清香。",
    },
    {
        "id": "04_dialogue_quote",
        "label": "Narration with dialogue",
        "text": "“你真的确定要走这条路吗？”老人缓缓抬起头，浑浊的双眼里闪过一丝难以察觉的忧虑，“一旦踏入这扇门，便再也没有回头的余地了。”",
    },
    {
        "id": "05_numbers_dates",
        "label": "Numbers, dates & polyphones",
        "text": "1349年6月28日夜晚，他花了3镑15苏勒买下一份旧报纸，上面记载着第7序列魔药的线索，还有两行意义不明的古赫密斯语。",
    },
    {
        "id": "06_nonfiction_tech",
        "label": "General nonfiction / documentary style",
        "text": "在深海两千米以下的漆黑水域中，阳光早已彻底消失。然而，就在这片看似死寂的冰冷荒原里，无数奇异的生命正依托着海底热泉悄然繁衍生息。",
    },
]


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
    n_frames = max(1, (len(x) - win) // hop + 1)
    v_rms = np.empty(n_frames, dtype=np.float32)
    wb_rms = np.empty(n_frames, dtype=np.float32)
    for i in range(n_frames):
        s = i * hop
        e = s + win
        v_rms[i] = math.sqrt(float(np.mean(xv[s:e] * xv[s:e])) + 1e-12)
        wb_rms[i] = math.sqrt(float(np.mean(xwb[s:e] * xwb[s:e])) + 1e-12)

    v_db = 20.0 * np.log10(v_rms + 1e-12)
    wb_db = 20.0 * np.log10(wb_rms + 1e-12)
    speech_db = np.maximum(v_db, wb_db - 4.0)

    p90 = float(np.percentile(speech_db, 90))
    thresh_high = max(-36.0, min(-24.0, p90 - 15.0))
    thresh_low = thresh_high - 14.0

    # Hold speech envelope slightly so consonants & breath tails aren't clipped
    held = maximum_filter1d(speech_db, size=15)  # 75ms hold
    norm = np.clip((held - thresh_low) / max(1e-3, thresh_high - thresh_low), 0.0, 1.0)
    gain_f = (0.02 + 0.98 * (norm ** 1.5)).astype(np.float32)
    gain_f = gaussian_filter1d(gain_f, sigma=2.5).astype(np.float32)

    t_f = np.arange(n_frames, dtype=np.float32) * hop + win * 0.5
    t_s = np.arange(len(x), dtype=np.float32)
    gain_s = np.interp(t_s, t_f, gain_f).astype(np.float32)
    out = x * gain_s

    if trim_edges:
        active = np.where(speech_db > thresh_low + 3.0)[0]
        if len(active) > 0:
            pad_l = int(0.06 * sr)
            pad_r = int(0.08 * sr)
            s0 = max(0, int(active[0] * hop) - pad_l)
            s1 = min(len(out), int(active[-1] * hop + win) + pad_r)
            out = out[s0:s1]
    return out.astype(np.float32)


def _pause_floor_db(wav, sr: int = 48000) -> float:
    import numpy as np

    fl = int(sr * 0.04)
    nf = len(wav) // fl
    if nf < 10:
        return -100.0
    frames = wav[: nf * fl].reshape(nf, fl)
    rms = np.sqrt(np.mean(frames * frames, axis=1) + 1e-12)
    db = 20.0 * np.log10(rms)
    return float(np.percentile(db, 10))


def _wav_bytes(wav, sr: int = 48000) -> bytes:
    import soundfile as sf

    buf = io.BytesIO()
    sf.write(buf, wav, sr, format="WAV", subtype="PCM_16")
    return buf.getvalue()


@app.function(
    image=qwen_curate_image,
    gpu=GPU_POOL,
    cpu=4,
    memory=32768,
    timeout=1200,
    secrets=[modal.Secret.from_name("huggingface")],
)
def isolate_and_align(narrator_90s_bytes: bytes, mixed_60s_bytes: bytes) -> dict:
    import numpy as np
    import soundfile as sf
    import torch
    from inworld import voice_isolation
    from qwen_asr import Qwen3ASRModel
    from scipy.signal import resample_poly

    t0 = time.time()
    work = Path(tempfile.mkdtemp(prefix="lotm_iso_"))
    p_narr = work / "narrator_90s.wav"
    p_mix = work / "mixed_60s.wav"
    p_narr.write_bytes(narrator_90s_bytes)
    p_mix.write_bytes(mixed_60s_bytes)

    narr_st, sr_n = sf.read(str(p_narr), dtype="float32")
    mix_st, sr_m = sf.read(str(p_mix), dtype="float32")
    assert sr_n == 48000 and sr_m == 48000
    narr_mono = narr_st.mean(axis=1) if narr_st.ndim > 1 else narr_st
    mix_mono = mix_st.mean(axis=1) if mix_st.ndim > 1 else mix_st

    # 1. Run stereo Demucs htdemucs on BOTH slices (exploits 3D stereo panning!)
    print("[1/3] Running Demucs htdemucs (stereo) on both slices ...", flush=True)
    dem_out = work / "demucs"
    subprocess.run(
        [
            "python3", "-m", "demucs.separate",
            "-n", "htdemucs", "--two-stems", "vocals",
            "-d", "cuda", "-o", str(dem_out),
            str(p_narr), str(p_mix),
        ],
        check=True,
    )

    def _load_demucs_48k(stem_name: str, target_len: int):
        w, s = sf.read(str(dem_out / "htdemucs" / stem_name / "vocals.wav"), dtype="float32")
        if w.ndim > 1:
            w = w.mean(axis=1)
        if s != 48000:
            g = math.gcd(48000, s)
            w = resample_poly(w, 48000 // g, s // g).astype(np.float32)
        return w[:target_len]

    narr_demucs = _load_demucs_48k("narrator_90s", len(narr_mono))
    mix_demucs = _load_demucs_48k("mixed_60s", len(mix_mono))

    # 2. Run Inworld Voice Isolator (48 kHz) in 30s chunks (as used in Marine curation)
    print("[2/3] Loading inworld/voice-isolator (48 kHz) ...", flush=True)
    isolator = voice_isolation.VoiceIsolator("inworld/voice-isolator", device="cuda")

    def _run_inworld_chunked(wav_48k: np.ndarray, chunk_s: float = 25.0) -> np.ndarray:
        cs = int(chunk_s * 48000)
        parts = []
        for s in range(0, len(wav_48k), cs):
            seg = wav_48k[s : s + cs]
            with torch.inference_mode():
                iso = isolator.isolate(torch.from_numpy(seg).float(), 48000)
            iso_np = iso.detach().cpu().float().numpy().reshape(-1)
            parts.append(iso_np[: len(seg)])
        return np.concatenate(parts, axis=0).astype(np.float32)

    narr_inworld = _run_inworld_chunked(narr_mono)
    narr_demucs_inworld = _run_inworld_chunked(narr_demucs)
    mix_demucs_inworld = _run_inworld_chunked(mix_demucs)
    mix_inworld = _run_inworld_chunked(mix_mono)

    # Free isolator before loading Qwen3-ASR
    del isolator
    torch.cuda.empty_cache()

    # 3. Transcribe + force-align with Qwen3-ASR-1.7B + ForcedAligner-0.6B (Chinese)
    print("[3/3] Running Qwen3-ASR-1.7B + ForcedAligner-0.6B (Chinese) ...", flush=True)
    asr = Qwen3ASRModel.from_pretrained(
        "Qwen/Qwen3-ASR-1.7B",
        dtype=torch.bfloat16,
        device_map="cuda:0",
        max_inference_batch_size=8,
        max_new_tokens=512,
        forced_aligner="Qwen/Qwen3-ForcedAligner-0.6B",
        forced_aligner_kwargs=dict(dtype=torch.bfloat16, device_map="cuda:0"),
    )

    # Transcribe in 30s windows so ForcedAligner stays razor-sharp
    def _asr_windows(wav_48k: np.ndarray, win_s: float = 30.0):
        out = []
        ws = int(win_s * 48000)
        for idx, s in enumerate(range(0, len(wav_48k), ws)):
            seg = wav_48k[s : s + ws]
            if len(seg) < 48000:
                continue
            seg16 = resample_poly(seg, 1, 3).astype(np.float32)
            r = asr.transcribe(
                audio=[(seg16, 16000)],
                language=["Chinese"],
                context="诡秘之主、周明瑞、克莱恩、莫雷蒂、绯红、太阳穴、壁灯、墨水瓶、钢笔、书册、笔记本",
                return_time_stamps=True,
            )[0]
            ts_list = [
                {"text": t.text, "t0": round(float(t.start_time) + s / 48000.0, 3), "t1": round(float(t.end_time) + s / 48000.0, 3)}
                for t in (r.time_stamps or [])
            ]
            out.append({"win_idx": idx, "offset_s": s / 48000.0, "text": r.text.strip(), "ts": ts_list})
        return out

    narr_asr = _asr_windows(narr_demucs_inworld)
    mix_asr = _asr_windows(mix_demucs_inworld)

    # Save 20s A/B/C/D/E listening comparison from narr [15s..35s] (pure narrator over strong BGM)
    s0, s1 = int(15.0 * 48000), int(35.0 * 48000)
    variants = {
        "01_raw_mono": _normalize_lufs(narr_mono[s0:s1]),
        "02_inworld": _normalize_lufs(narr_inworld[s0:s1]),
        "03_inworld_clean": _normalize_lufs(_clean_pause_hiss_v2(narr_inworld[s0:s1], trim_edges=False)),
        "04_demucs_stereo": _normalize_lufs(narr_demucs[s0:s1]),
        "05_demucs_inworld_clean": _normalize_lufs(_clean_pause_hiss_v2(narr_demucs_inworld[s0:s1], trim_edges=False)),
    }
    variant_stats = {}
    variant_wavs = {}
    for k, w in variants.items():
        variant_stats[k] = {
            "pause_p10_db": round(_pause_floor_db(w), 1),
            "dur_s": round(len(w) / 48000.0, 2),
        }
        variant_wavs[k] = _wav_bytes(w)

    # Extract 3 clean narrator segments (~10-12s each) from narrator_90s for anchor + self-sim check,
    # and extract Klein's line (~0:08..0:15) + Narrator's opening (~0:16..0:34) from mixed_60s.
    # Let's pick exact 12s anchors aligned to sentence boundaries from narr_asr[0]
    def _pick_sentence_clip(asr_wins, wav_48k, target_start_s: float, min_d: float = 8.0, max_d: float = 13.5):
        # Gather all timestamps
        all_ts = [t for w in asr_wins for t in w["ts"]]
        full_txt = "".join(w["text"] for w in asr_wins)
        cand = [t for t in all_ts if t["t0"] >= target_start_s]
        if not cand:
            a = int(target_start_s * 48000)
            b = min(len(wav_48k), a + int(10.0 * 48000))
            return wav_48k[a:b], full_txt[:40], target_start_s, b / 48000.0
        t_start = cand[0]["t0"]
        t_end = t_start
        chars = []
        for t in cand:
            if t["t1"] - t_start > max_d and (t_end - t_start) >= min_d:
                break
            chars.append(t["text"])
            t_end = t["t1"]
            if (t_end - t_start) >= min_d and t["text"] in ("。", "！", "？"):
                break
        a = max(0, int((t_start - 0.08) * 48000))
        b = min(len(wav_48k), int((t_end + 0.10) * 48000))
        seg = _normalize_lufs(_clean_pause_hiss_v2(wav_48k[a:b], trim_edges=True))
        # Re-transcribe exact cropped segment so punctuation & exact text match 100%
        seg16 = resample_poly(seg, 1, 3).astype(np.float32)
        txt = asr.transcribe(audio=[(seg16, 16000)], language=["Chinese"], return_time_stamps=False)[0].text.strip()
        return seg, txt, round(a / 48000.0, 2), round(b / 48000.0, 2)

    # Narrator anchor A (from inworld_clean) and Narrator anchor B (from demucs_inworld_clean)
    # Plus Narrator sample 2 (at 45s) for same-speaker CAM++ check
    anc_dem_inw, anc_txt, a0, a1 = _pick_sentence_clip(narr_asr, narr_demucs_inworld, 15.0)
    anc_inw_only = _normalize_lufs(_clean_pause_hiss_v2(narr_inworld[int(a0 * 48000) : int(a1 * 48000)], trim_edges=True))
    narr_clip2, narr_clip2_txt, _, _ = _pick_sentence_clip(narr_asr, narr_demucs_inworld, 48.0)

    # From mixed_60s: Klein's pain dialogue is ~0:08..0:15, Narrator is ~0:16..0:34
    klein_seg = _normalize_lufs(_clean_pause_hiss_v2(mix_demucs_inworld[int(8.0 * 48000) : int(15.5 * 48000)], trim_edges=True))
    mix_narr_seg = _normalize_lufs(_clean_pause_hiss_v2(mix_demucs_inworld[int(17.0 * 48000) : int(34.0 * 48000)], trim_edges=True))

    print(f"Done isolation & ASR in {time.time() - t0:.1f}s. Anchor: {anc_txt}", flush=True)
    return {
        "elapsed_s": round(time.time() - t0, 1),
        "variant_stats": variant_stats,
        "variant_wavs": variant_wavs,
        "anchor_text": anc_txt,
        "anchor_span_s": [a0, a1],
        "anchor_demucs_inworld_wav": _wav_bytes(anc_dem_inw),
        "anchor_inworld_wav": _wav_bytes(anc_inw_only),
        "narr_clip2_wav": _wav_bytes(narr_clip2),
        "narr_clip2_text": narr_clip2_txt,
        "klein_seg_wav": _wav_bytes(klein_seg),
        "mix_narr_seg_wav": _wav_bytes(mix_narr_seg),
        "narr_asr_preview": [w["text"] for w in narr_asr],
        "mix_asr_preview": [w["text"] for w in mix_asr],
    }


@app.function(
    image=dots_image,
    gpu=GPU_POOL,
    cpu=4,
    memory=32768,
    timeout=1200,
    volumes={"/vol_tgr": vol_tgr, "/vol_lotm": vol_lotm},
    secrets=[modal.Secret.from_name("huggingface")],
)
def run_dots_audition(
    anchor_demucs_inworld_wav: bytes,
    anchor_inworld_wav: bytes,
    anchor_text: str,
    narr_clip2_wav: bytes,
    klein_seg_wav: bytes,
    mix_narr_seg_wav: bytes,
) -> dict:
    import numpy as np
    import soundfile as sf
    import torch

    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    t0 = time.time()
    work = Path(tempfile.mkdtemp(prefix="lotm_dots_"))
    p_anc_di = work / "anchor_demucs_inworld.wav"
    p_anc_inw = work / "anchor_inworld.wav"
    p_anc_di.write_bytes(anchor_demucs_inworld_wav)
    p_anc_inw.write_bytes(anchor_inworld_wav)

    soar_dir = Path("/vol_tgr/pretrained/dots.tts-soar")
    print(f"Loading stock dots.tts-soar from {soar_dir} ...", flush=True)
    runtime = DotsTtsRuntime.from_pretrained(
        str(soar_dir),
        precision="bfloat16",
        optimize=False,
        max_generate_length=500,
    )
    xvec = runtime.model.xvector_extractor

    def _emb(wav_bytes: bytes):
        w, sr = sf.read(io.BytesIO(wav_bytes), dtype="float32")
        if w.ndim > 1:
            w = w.mean(axis=1)
        with torch.inference_mode():
            t = torch.from_numpy(w).to("cuda")
            e = xvec(t.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
            e /= np.linalg.norm(e) + 1e-12
        return e, w

    e_anc_di, _ = _emb(anchor_demucs_inworld_wav)
    e_anc_inw, _ = _emb(anchor_inworld_wav)
    e_narr2, _ = _emb(narr_clip2_wav)
    e_mix_narr, _ = _emb(mix_narr_seg_wav)
    e_klein, _ = _emb(klein_seg_wav)

    speaker_sep = {
        "narr_anchor_vs_narr_clip2": round(float(np.dot(e_anc_di, e_narr2)), 4),
        "narr_anchor_vs_mix_narr": round(float(np.dot(e_anc_di, e_mix_narr)), 4),
        "narr_anchor_vs_inworld_same": round(float(np.dot(e_anc_di, e_anc_inw)), 4),
        "narr_anchor_vs_klein": round(float(np.dot(e_anc_di, e_klein)), 4),
        "mix_narr_vs_klein": round(float(np.dot(e_mix_narr, e_klein)), 4),
    }
    print("Speaker CAM++ separation:", json.dumps(speaker_sep, indent=2), flush=True)

    # Zero-shot synthesize all 6 Mandarin prompts using Demucs+Inworld anchor
    # (and also prompt 01 with Inworld-only anchor for A/B)
    gen_wavs = {}
    results = []
    for item in TEST_PROMPTS:
        pid = item["id"]
        txt = item["text"]
        seed_everything(42)
        out = runtime.generate(
            text=txt,
            prompt_audio_path=str(p_anc_di),
            prompt_text=anchor_text,
            language="ZH",
            normalize_text=True,
            num_steps=10,
            guidance_scale=1.15,
            speaker_scale=1.5,
        )
        wav = out["audio"].detach().cpu().float().numpy().reshape(-1)
        sr = int(out.get("sample_rate", 48000))
        with torch.inference_mode():
            wt = torch.from_numpy(wav).to("cuda")
            e = xvec(wt.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
            e /= np.linalg.norm(e) + 1e-12
        sim = float(np.dot(e, e_anc_di))
        sim_narr2 = float(np.dot(e, e_narr2))
        gen_wavs[pid] = _wav_bytes(wav, sr)
        dur_s = len(wav) / sr
        print(f"  [{pid}] {dur_s:.2f}s | CAM++ sim(anc)={sim:.4f} sim(narr2)={sim_narr2:.4f}", flush=True)
        results.append(
            {
                "id": pid,
                "label": item["label"],
                "target_text": txt,
                "duration_s": round(dur_s, 2),
                "campp_sim_anchor": round(sim, 4),
                "campp_sim_narr2": round(sim_narr2, 4),
            }
        )

    # Also test prompt 01 using the Inworld-only anchor
    seed_everything(42)
    out_inw = runtime.generate(
        text=TEST_PROMPTS[0]["text"],
        prompt_audio_path=str(p_anc_inw),
        prompt_text=anchor_text,
        language="ZH",
        normalize_text=True,
        num_steps=10,
        guidance_scale=1.15,
        speaker_scale=1.5,
    )
    wav_inw = out_inw["audio"].detach().cpu().float().numpy().reshape(-1)
    sr_inw = int(out_inw.get("sample_rate", 48000))
    gen_wavs["01_lotm_narration_inworld_anchor"] = _wav_bytes(wav_inw, sr_inw)

    return {
        "elapsed_s": round(time.time() - t0, 1),
        "speaker_separation": speaker_sep,
        "results": results,
        "clips": gen_wavs,
    }


@app.function(
    image=qwen_curate_image,
    gpu=GPU_POOL,
    cpu=4,
    memory=32768,
    timeout=600,
    secrets=[modal.Secret.from_name("huggingface")],
)
def back_transcribe_zh(wav_map: dict[str, bytes]) -> dict[str, str]:
    import soundfile as sf
    import torch
    from qwen_asr import Qwen3ASRModel
    from scipy.signal import resample_poly

    asr = Qwen3ASRModel.from_pretrained(
        "Qwen/Qwen3-ASR-1.7B",
        dtype=torch.bfloat16,
        device_map="cuda:0",
        max_inference_batch_size=8,
        max_new_tokens=256,
    )
    ids = sorted(wav_map.keys())
    inputs = []
    for k in ids:
        w, sr = sf.read(io.BytesIO(wav_map[k]), dtype="float32")
        if w.ndim > 1:
            w = w.mean(axis=1)
        if sr == 48000:
            w = resample_poly(w, 1, 3).astype("float32")
            sr = 16000
        inputs.append((w, sr))
    res = asr.transcribe(audio=inputs, language=["Chinese"] * len(ids), return_time_stamps=False)
    return {k: r.text.strip() for k, r in zip(ids, res)}


@app.local_entrypoint()
def main():
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    p_narr = OUT_DIR / "slice_narrator_90s.wav"
    p_mix = OUT_DIR / "slice_mixed_60s.wav"
    assert p_narr.is_file() and p_mix.is_file(), "Missing input slices"

    print("=== Step 1/3: Vocal isolation A/B/C/D/E + Chinese Qwen3-ASR alignment ===", flush=True)
    iso = isolate_and_align.remote(p_narr.read_bytes(), p_mix.read_bytes())

    iso_dir = OUT_DIR / "isolation_ab"
    iso_dir.mkdir(exist_ok=True)
    for k, b in iso["variant_wavs"].items():
        (iso_dir / f"{k}.wav").write_bytes(b)
    (OUT_DIR / "anchor_demucs_inworld.wav").write_bytes(iso["anchor_demucs_inworld_wav"])
    (OUT_DIR / "anchor_inworld.wav").write_bytes(iso["anchor_inworld_wav"])
    (OUT_DIR / "klein_sample.wav").write_bytes(iso["klein_seg_wav"])

    print("\n=== Step 2/3: Zero-shot dots.tts-soar (ZH) + CAM++ speaker separation ===", flush=True)
    aud = run_dots_audition.remote(
        iso["anchor_demucs_inworld_wav"],
        iso["anchor_inworld_wav"],
        iso["anchor_text"],
        iso["narr_clip2_wav"],
        iso["klein_seg_wav"],
        iso["mix_narr_seg_wav"],
    )

    zs_dir = OUT_DIR / "zeroshot"
    zs_dir.mkdir(exist_ok=True)
    for pid, b in aud["clips"].items():
        (zs_dir / f"{pid}.wav").write_bytes(b)

    print("\n=== Step 3/3: Qwen3-ASR Chinese back-transcription check ===", flush=True)
    bt = back_transcribe_zh.remote(aud["clips"])
    for r in aud["results"]:
        r["asr_zh"] = bt.get(r["id"], "")

    summary = {
        "isolation_elapsed_s": iso["elapsed_s"],
        "dots_elapsed_s": aud["elapsed_s"],
        "variant_stats": iso["variant_stats"],
        "anchor_span_s": iso["anchor_span_s"],
        "anchor_text": iso["anchor_text"],
        "speaker_separation": aud["speaker_separation"],
        "narr_asr_preview": iso["narr_asr_preview"],
        "mix_asr_preview": iso["mix_asr_preview"],
        "zeroshot_results": aud["results"],
    }
    (OUT_DIR / "audition_summary.json").write_text(json.dumps(summary, indent=2, ensure_ascii=False), encoding="utf-8")
    print("\n================ LOTM NARRATOR (武文) STAGE 0 AUDITION SUMMARY ================")
    print(json.dumps(summary, indent=2, ensure_ascii=False))
