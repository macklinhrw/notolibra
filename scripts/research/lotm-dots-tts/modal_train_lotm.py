"""Stages 1C, 2, 2B, and 3 for 8082Audio 《诡秘之主》 Narrator (武文 / Wu Wen) on dots.tts-soar.

  - Stage 1C (--stage filter):
      Ultra-strict CAM++ narrator purity filter (whole-clip + 2.5s sliding-window check so ZERO
      Klein/Melissa/Dunn/Audrey dialogue bleeds in!), male baritone F0 bounds, hiss/noise floor filter,
      contiguous continuation pairs ([ZH]{A}\\n{B}), studio-clean master_anchor + speed_bank/,
      and held-out unseen validation episode (LeJvCXi5DNg, EP 171-180).
  - Stage 2 (--stage train):
      Full bf16 DDP fine-tuning of dots.tts-soar on 4x H100 with 4-group differential LR +
      neutral Wu Wen x-vector regularization (p=0.50) + continuation-pair consistency mix.
  - Stage 2B (--stage eval-sweep & --stage verify-asr):
      Evaluates baseline + checkpoints on a 10-chunk consecutive unseen LOTM audiobook passage
      (measuring chunk-to-chunk CAM++ consistency, F0 stability, hiss floor) + 7 Chinese stress prompts
      (polyphones, normalized numerals, literary prose, dialogue, nonfiction) + speed bank tests +
      Qwen3-ASR-1.7B Chinese back-transcription CER.
  - Stage 3 (--stage push-hf):
      Pushes winning checkpoint + anchors/ + speed_bank/ + lotm_audiobook_tts.py + README.md
      to private HF repo macklinrw/dots-tts-lotm-wuwen-soar.
"""

from __future__ import annotations

import io
import json
import math
import os
import random
import re
import shutil
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent

app = modal.App("lotm-dots-train")
vol = modal.Volume.from_name("tts-lotm", create_if_missing=True)
vol_tgr = modal.Volume.from_name("tts-tgr", create_if_missing=False)

VOL_ROOT = Path("/vol")
VOL_TGR = Path("/vol_tgr")

# Exact same image spec as marine-dots-tts/modal_v2_marine.py -> instant Modal cache hit!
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

# Exact same image spec as modal_curate_lotm.py -> instant cache hit for Qwen3-ASR back-transcription!
qwen_asr_image = (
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

# Unseen 10-chunk consecutive dark Victorian Chinese audiobook passage (not in EP 01-220!)
EVAL_NARRATION_CHUNKS: list[str] = [
    "秋末的贝克兰德总是被厚重的灰雾笼罩，清晨的阳光难以穿透煤烟与水汽交织的天幕，只能在潮湿的石板路上留下一片模糊而冰冷的微光。",
    "马车沿着皇后区宽阔的林荫大道缓缓驶过，铁包木车轮碾压在积水的石缝间，发出低沉而有节奏的隆隆声响，惊起了屋檐下栖息的几只灰鸽。",
    "车厢内，他静静靠在深褐色的天鹅绒靠背上，手指无意识地摩挲着那枚冰凉的古老铜币，思绪却早已飘向了昨晚在灰雾之上听到的那段隐秘祈祷。",
    "从那份残缺的羊皮纸记录来看，早在第四纪元末期，这个被称为极光会的隐秘组织便已开始在北大陆的阴影中活动，试图唤醒某种不可名状的古老存在。",
    "然而最令他在意的并非对方的疯狂与执着，而是信件末尾反复提及的那座无名港口，以及隐藏在风暴教会档案室最深处的一份失踪名单。",
    "街角的报童挥舞着刚印好的晨报，清脆的吆喝声隔着车窗隐约传来，内容无非是议会关于谷物法案的激烈辩论，以及东区码头昨夜发生的一起离奇失火案。",
    "他微微掀起厚重的暗绿色窗帘，目光扫过雾气弥漫的街道与匆忙行走的绅士淑女们，敏锐地察觉到街对面那根煤气路灯旁，似乎站着一道熟悉而沉默的身影。",
    "就在马车转过弯道的刹那，那道身穿黑色风衣的身影轻轻抬起头，帽檐下的双眸仿佛穿透了层层迷雾，平静而冷峻地与他对视了一瞬。",
    "心跳在那一秒骤然加快，但他表面上却没有流露出半分异样，只是从容地放下窗帘，将手伸进大衣内侧的口袋，握紧了那把早已装满猎魔子弹的左轮手枪。",
    "看来这座看似繁华宁静的巨型都市之下，潜藏的暗流远比他预想的更加汹涌，而属于愚者的真正考验，或许才刚刚拉开序幕。",
]

EVAL_STRESS_PROMPTS: list[dict[str, str]] = [
    {
        "id": "01_victorian_narration",
        "label": "LOTM dark Victorian narration",
        "text": "浓雾笼罩的廷根市正值深夜，煤气路灯在潮湿的石板路上投下昏黄而摇曳的光晕。他微微压低礼帽，将那本泛黄的笔记收入怀中，转身消失在寂静的街角。",
    },
    {
        "id": "02_suspense_climax",
        "label": "Suspense & dramatic tension",
        "text": "灰雾之上，古老的青铜长桌静静矗立。就在他睁开双眼的刹那，一阵仿佛来自远古深渊的低语骤然在耳畔回荡，令人不寒而栗。",
    },
    {
        "id": "03_dialogue_in_narration",
        "label": "Narration with quoted dialogue",
        "text": "“你真的确定要走这条路吗？”老人缓缓抬起头，浑浊的双眼里闪过一丝难以察觉的忧虑，“一旦踏入这扇门，便再也没有回头的余地了。”",
    },
    {
        "id": "04_numerals_dates",
        "label": "Numbers, years & currency (normalized)",
        "text": "一三四九年六月二十八日夜晚，他花了三镑十五苏勒买下一份旧报纸，上面记载着第七序列魔药的线索，还有两行意义不明的古赫密斯语。",
    },
    {
        "id": "05_polyphones_hard",
        "label": "Mandarin polyphone stress test",
        "text": "银行的经理重新整理了长长的账单，觉得这件事大有作为，便朝朝阳升起的方向走去，一路上还哼着欢快的音乐，丝毫不觉得累。",
    },
    {
        "id": "06_documentary_prose",
        "label": "Documentary / nonfiction prose",
        "text": "在深海两千米以下的漆黑水域中，阳光早已彻底消失。然而，就在这片看似死寂的冰冷荒原里，无数奇异的生命正依托着海底热泉悄然繁衍生息。",
    },
    {
        "id": "07_xianxia_unseen",
        "label": "Unseen Xianxia literary prose",
        "text": "剑光如霜，划破了漫天风雪。少年独立于孤峰之巅，望着远方翻涌的云海，心中那缕沉寂多年的执念，终于在这一刻彻底化作了斩断苍穹的锋芒。",
    },
]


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


def _estimate_f0_stats_gpu(wav_48k_t, sr: int = 48000) -> tuple[float, float]:
    """Fast GPU autocorrelation F0 median and IQR (Hz), tuned for male baritone (60-340 Hz)."""
    import torch

    x = wav_48k_t[::3] if sr == 48000 else wav_48k_t
    if x.numel() < 1024:
        return 0.0, 0.0
    frames = x.unfold(0, 1024, 512)
    rms_t = torch.sqrt((frames * frames).mean(dim=1) + 1e-12)
    spec = torch.fft.rfft(frames, n=2048, dim=1)
    acf = torch.fft.irfft(spec.real * spec.real + spec.imag * spec.imag, n=2048, dim=1)
    lag_lo, lag_hi = int(16000 / 340), int(16000 / 60)
    ac_norm = acf[:, lag_lo:lag_hi] / (acf[:, :1] + 1e-12)
    peak_val, peak_idx = ac_norm.max(dim=1)
    f0 = 16000.0 / (peak_idx.float() + lag_lo)
    thresh = torch.quantile(rms_t, 0.35)
    mask = (rms_t > thresh) & (peak_val > 0.35) & (f0 > 65.0) & (f0 < 320.0)
    voiced = f0[mask]
    if voiced.numel() < 8:
        return 0.0, 0.0
    q = torch.quantile(voiced, torch.tensor([0.25, 0.5, 0.75], device=voiced.device))
    return float(q[1].item()), float((q[2] - q[0]).item())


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
            "hissy_pct": 0.0,
            "hi4_18k_med_db": -99.0,
            "hi4_18k_p90_db": -99.0,
            "t0_hi_db": t0_hi,
            "first_speech_s": first_speech_s,
        }
    hissy = sum(1 for v in hi_quiet if v > -75.0)
    return {
        "quiet_frames": len(hi_quiet),
        "hissy_pct": round(100.0 * hissy / len(hi_quiet), 1),
        "hi4_18k_med_db": round(float(np.median(hi_quiet)), 1),
        "hi4_18k_p90_db": round(float(np.percentile(hi_quiet, 90)), 1),
        "t0_hi_db": t0_hi,
        "first_speech_s": first_speech_s,
    }


def _articulation_cps(wav, text: str, sr: int = 48000) -> float:
    import numpy as np

    n_zh = len(re.findall(r"[\u4e00-\u9fff]", text))
    hop = int(sr * 0.02)
    nf = len(wav) // hop
    if nf < 5 or n_zh == 0:
        return 0.0
    fr = wav[: nf * hop].reshape(nf, hop)
    db = 20.0 * np.log10(np.sqrt(np.mean(fr * fr, axis=1) + 1e-12))
    sp_s = float(np.sum(db > -34.0) * 0.02)
    return round(n_zh / max(0.3, sp_s), 2)


# ---------------------------------------------------------------------------
# Stage 1C: Strict CAM++ Narrator Purity Filter + Sliding-Window Cast Rejection
# ---------------------------------------------------------------------------

@app.function(
    image=dots_image,
    gpu=["H100", "L40S", "A100-80GB"],
    cpu=8,
    memory=65536,
    timeout=3600,
    volumes={str(VOL_ROOT): vol, str(VOL_TGR): vol_tgr},
    secrets=[modal.Secret.from_name("huggingface")],
)
def filter_and_build_dataset(
    min_whole_sim: float = 0.78,
    min_win_sim: float = 0.68,
    quote_min_whole_sim: float = 0.85,
    quote_min_win_sim: float = 0.76,
    max_hissy_pct: float = 42.0,
    val_video_id: str = "LeJvCXi5DNg",
) -> dict:
    """Stage 1C: Lock dataset strictly to 武文 (Wu Wen) using whole-clip + 2.5s sliding-window CAM++."""
    import numpy as np
    import soundfile as sf
    import torch

    from dots_tts.models.dots_tts.model import DotsTtsModel

    t0 = time.time()
    vol.reload()
    soar_dir = _ensure_soar_pretrained()

    print(f"[Stage 1C] Loading frozen CAM++ xvector_extractor from {soar_dir} ...", flush=True)
    model = DotsTtsModel.from_pretrained(soar_dir)
    xvec_extractor = model.xvector_extractor.to("cuda").eval()
    del model.core, model.vocoder
    torch.cuda.empty_cache()

    # Load verified pure 武文 seed anchor from Stage 0
    seed_wav, _ = sf.read(str(VOL_ROOT / "raw" / "seed_narrator_anchor.wav"), dtype="float32")
    if seed_wav.ndim > 1:
        seed_wav = seed_wav.mean(axis=1)
    with torch.inference_mode():
        seed_t = torch.from_numpy(seed_wav).to("cuda")
        seed_emb = xvec_extractor(seed_t.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
        seed_emb /= np.linalg.norm(seed_emb) + 1e-12

    # Load all Stage 1B episode JSONLs
    ep_dir = VOL_ROOT / "curated" / "stage1b" / "episodes"
    records = []
    ep_files = sorted(ep_dir.glob("*.jsonl"))
    for jp in ep_files:
        for line in jp.read_text(encoding="utf-8").splitlines():
            if line.strip():
                records.append(json.loads(line))
    print(f"[Stage 1C] Loaded {len(records):,} Stage 1B clips across {len(ep_files)} episodes", flush=True)

    def _read_wav(p: str):
        w, sr = sf.read(p, dtype="float32")
        if w.ndim > 1:
            w = w.mean(axis=1)
        return w, sr

    # Pass 1: Whole-clip CAM++ embeddings + raw norms + F0 + articulation speed
    raw_embs = []
    unit_embs = []
    f0_meds = []
    f0_iqrs = []
    art_cpss = []

    print(f"[Stage 1C] Pass 1: whole-clip CAM++ + F0 across {len(records):,} clips ...", flush=True)
    chunk_sz = 128
    with ThreadPoolExecutor(max_workers=8) as pool:
        for base in range(0, len(records), chunk_sz):
            batch = records[base : base + chunk_sz]
            loaded = list(pool.map(_read_wav, [r["audio"] for r in batch]))
            for off, (wav, sr) in enumerate(loaded):
                wt = torch.from_numpy(wav).to("cuda", non_blocking=True)
                with torch.inference_mode():
                    e_raw = xvec_extractor(wt.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
                    f0_m, f0_i = _estimate_f0_stats_gpu(wt, sr=sr)
                norm = float(np.linalg.norm(e_raw) + 1e-12)
                raw_embs.append(e_raw)
                unit_embs.append(e_raw / norm)
                f0_meds.append(f0_m)
                f0_iqrs.append(f0_i)
                art_cpss.append(_articulation_cps(wav, batch[off]["text"], sr=sr))
                done = base + off + 1
                if done % 1000 == 0 or done == len(records):
                    print(f"  embedded {done:,}/{len(records):,} ({time.time() - t0:.1f}s)", flush=True)

    unit_arr = np.stack(unit_embs, axis=0)
    raw_arr = np.stack(raw_embs, axis=0)
    f0_arr = np.array(f0_meds)
    iqr_arr = np.array(f0_iqrs)
    art_arr = np.array(art_cpss)

    # Anchor centroid strictly to 武文 using seed_emb -> top high-sim zero-quote clips!
    seed_sims = unit_arr @ seed_emb
    quote_ratios = np.array([float(r.get("in_quote_ratio", 0.0)) for r in records])
    core_mask = (seed_sims >= 0.78) & (quote_ratios == 0.0)
    if core_mask.sum() < 100:
        core_mask = seed_sims >= 0.72
    centroid = unit_arr[core_mask].mean(axis=0)
    centroid /= np.linalg.norm(centroid) + 1e-12
    print(
        f"[Stage 1C] Built Wu Wen centroid from {int(core_mask.sum()):,} pure zero-quote clips "
        f"(cos to Stage 0 seed={float(np.dot(centroid, seed_emb)):.4f})",
        flush=True,
    )

    whole_sims = unit_arr @ centroid
    valid_f0 = f0_arr[core_mask & (f0_arr > 0)]
    f0_med = float(np.median(valid_f0))
    f0_p10 = float(np.percentile(valid_f0, 10))
    f0_p90 = float(np.percentile(valid_f0, 90))
    f0_lo = max(72.0, f0_med - 35.0)
    f0_hi = min(210.0, f0_med + 45.0)
    print(
        f"[Stage 1C] Whole-clip sim quantiles (all): "
        f"p10={np.percentile(whole_sims,10):.3f} p25={np.percentile(whole_sims,25):.3f} "
        f"p50={np.median(whole_sims):.3f} p90={np.percentile(whole_sims,90):.3f}",
        flush=True,
    )
    print(f"[Stage 1C] Wu Wen F0 (Hz): p10={f0_p10:.1f} med={f0_med:.1f} p90={f0_p90:.1f} -> band [{f0_lo:.1f}, {f0_hi:.1f}]", flush=True)

    # Pass 2: Sliding-window 2.5s (1.25s hop) CAM++ purity check on all candidates passing Pass 1
    cand_indices = [
        i
        for i in range(len(records))
        if whole_sims[i] >= min_whole_sim
        and f0_lo <= f0_arr[i] <= f0_hi
        and float(records[i].get("hiss", {}).get("hissy_pct", 0.0)) <= max_hissy_pct
        and (quote_ratios[i] == 0.0 or whole_sims[i] >= quote_min_whole_sim)
    ]
    print(
        f"[Stage 1C] Pass 2: 2.5s sliding-window cast-bleed audit across {len(cand_indices):,} candidates ...",
        flush=True,
    )

    centroid_t = torch.from_numpy(centroid).to("cuda")
    win_samp = int(2.5 * 48000)
    hop_samp = int(1.25 * 48000)
    min_win_sims: dict[int, float] = {}

    with ThreadPoolExecutor(max_workers=8) as pool:
        for base in range(0, len(cand_indices), 128):
            idx_batch = cand_indices[base : base + 128]
            loaded = list(pool.map(_read_wav, [records[i]["audio"] for i in idx_batch]))
            for idx_rec, (wav, sr) in zip(idx_batch, loaded):
                n = len(wav)
                if n <= int(3.2 * sr):
                    min_win_sims[idx_rec] = float(whole_sims[idx_rec])
                    continue
                starts = list(range(0, max(1, n - win_samp + 1), hop_samp))
                if n - starts[-1] > int(1.8 * sr) and starts[-1] + win_samp < n:
                    starts.append(n - win_samp)
                sub_wins = []
                for s in starts:
                    seg = wav[s : s + win_samp]
                    if len(seg) < int(1.8 * sr):
                        continue
                    # Only check windows containing real speech (skip silent pause windows)
                    rms_db = float(20.0 * np.log10(np.sqrt(np.mean(seg * seg) + 1e-12)))
                    if rms_db < -34.0:
                        continue
                    sub_wins.append(seg)
                if not sub_wins:
                    min_win_sims[idx_rec] = float(whole_sims[idx_rec])
                    continue
                # Batch all 2.5s windows for this clip in ONE GPU call!
                w_batch = torch.from_numpy(np.stack(sub_wins, axis=0)).unsqueeze(1).to("cuda")
                with torch.inference_mode():
                    e_w = xvec_extractor(w_batch).float()
                    e_w = e_w / (e_w.norm(dim=-1, keepdim=True) + 1e-12)
                    w_sims = (e_w @ centroid_t).detach().cpu().numpy()
                min_win_sims[idx_rec] = float(np.min(w_sims))

    # Apply final strict accept/reject
    ds_root = VOL_ROOT / "dataset"
    pair_dir = ds_root / "wavs_pairs"
    anc_dir = ds_root / "anchors"
    sp_dir = ds_root / "speed_bank"
    for d in (ds_root, pair_dir, anc_dir, sp_dir):
        d.mkdir(parents=True, exist_ok=True)

    kept_train: list[dict] = []
    kept_val: list[dict] = []
    kept_train_indices: list[int] = []
    reject = {
        "whole_sim": 0,
        "f0": 0,
        "hiss": 0,
        "quote_whole_sim": 0,
        "win_cast_bleed": 0,
    }

    for i, rec in enumerate(records):
        ws = float(whole_sims[i])
        f0_m = float(f0_arr[i])
        hp = float(rec.get("hiss", {}).get("hissy_pct", 0.0))
        qr = float(quote_ratios[i])
        if ws < min_whole_sim:
            reject["whole_sim"] += 1
            continue
        if not (f0_lo <= f0_m <= f0_hi):
            reject["f0"] += 1
            continue
        if hp > max_hissy_pct:
            reject["hiss"] += 1
            continue
        if qr > 0.0 and ws < quote_min_whole_sim:
            reject["quote_whole_sim"] += 1
            continue
        mws = float(min_win_sims.get(i, 0.0))
        req_mws = quote_min_win_sim if qr > 0.0 else min_win_sim
        if mws < req_mws:
            reject["win_cast_bleed"] += 1
            continue

        item = dict(rec)
        item["campp_sim"] = round(ws, 4)
        item["min_win_campp_sim"] = round(mws, 4)
        item["f0_med_hz"] = round(f0_m, 1)
        item["f0_iqr_hz"] = round(float(iqr_arr[i]), 1)
        item["art_cps"] = round(float(art_arr[i]), 2)
        if item["video_id"] == val_video_id:
            kept_val.append(item)
        else:
            kept_train.append(item)
            kept_train_indices.append(i)

    # Build contiguous continuation pairs: [ZH]{A}\n{B} with crisp 0.24s digital silence!
    by_vid: dict[str, list[dict]] = {}
    for r in kept_train:
        by_vid.setdefault(r["video_id"], []).append(r)

    pair_jobs = []
    for _, v_recs in sorted(by_vid.items()):
        v_recs.sort(key=lambda x: x["start_s"])
        k = 0
        while k + 1 < len(v_recs):
            a, b = v_recs[k], v_recs[k + 1]
            gap_s = b["start_s"] - a["end_s"]
            tot_s = a["duration_s"] + b["duration_s"] + 0.26
            # True contiguous narrator continuation (same scene, next paragraph/sentence, total <= 28.5s)
            if 0.0 <= gap_s <= 2.0 and tot_s <= 28.5:
                pfid = f"pair_{a['fid']}_{b['fid'].split('_')[-1]}"
                p_path = str(pair_dir / f"{pfid}.wav")
                pause_s = max(0.18, min(0.36, gap_s if gap_s > 0.12 else 0.24))
                txt = f"[ZH]{a['text'].strip()}\n{b['text'].strip()}"
                pair_jobs.append((a["audio"], b["audio"], pause_s, pfid, p_path, txt))
                k += 2
            else:
                k += 1

    print(f"[Stage 1C] Writing {len(pair_jobs):,} contiguous continuation pairs ([ZH]A\\nB) ...", flush=True)

    def _make_pair(job):
        pa, pb, pause_s, pfid, dst_p, txt = job
        wa, _ = sf.read(pa, dtype="float32")
        wb, _ = sf.read(pb, dtype="float32")
        sil = np.zeros(int(round(pause_s * 48000)), dtype=np.float32)
        comb = np.concatenate([wa, sil, wb])
        sf.write(dst_p, comb, 48000, subtype="PCM_16")
        return {"fid": pfid, "audio": dst_p, "text": txt, "duration_s": round(len(comb) / 48000.0, 3)}

    with ThreadPoolExecutor(max_workers=16) as pool:
        pair_recs = list(pool.map(_make_pair, pair_jobs))

    # Write dots.tts training JSONL manifests with exact [ZH] prefix matching runtime!
    def _write_jsonl(path: Path, rows: list[dict]):
        with path.open("w", encoding="utf-8") as f:
            for row in rows:
                f.write(json.dumps(row, ensure_ascii=False) + "\n")

    _write_jsonl(
        ds_root / "train_single.jsonl",
        [{"fid": r["fid"], "audio": r["audio"], "text": f"[ZH]{r['text'].strip()}"} for r in kept_train],
    )
    _write_jsonl(
        ds_root / "train_pairs.jsonl",
        [{"fid": r["fid"], "audio": r["audio"], "text": r["text"]} for r in pair_recs],
    )
    _write_jsonl(
        ds_root / "val.jsonl",
        [{"fid": r["fid"], "audio": r["audio"], "text": f"[ZH]{r['text'].strip()}"} for r in kept_val],
    )
    _write_jsonl(ds_root / "train_meta.jsonl", kept_train)
    _write_jsonl(ds_root / "val_meta.jsonl", kept_val)

    # Select studio-cleanest complete-sentence Master Anchor (MUST end in 。！？ and have 0.0 quote ratio!)
    terminal_pool = [
        r
        for r in kept_train
        if r["in_quote_ratio"] == 0.0
        and 7.5 <= r["duration_s"] <= 11.5
        and r["text"].strip()[-1:] in ("。", "！", "？")
        and r["pinyin_cer"] == 0.0
        and r["char_cer"] == 0.0
        and r["campp_sim"] >= 0.86
        and r["min_win_campp_sim"] >= 0.80
        and 3.6 <= r["art_cps"] <= 4.8
    ]
    if len(terminal_pool) < 10:
        terminal_pool = [
            r
            for r in kept_train
            if r["in_quote_ratio"] == 0.0
            and 7.0 <= r["duration_s"] <= 12.0
            and r["text"].strip()[-1:] in ("。", "！", "？")
            and r["campp_sim"] >= 0.84
        ]

    def _anchor_score(r):
        hm = r.get("hiss", {})
        return (
            r["campp_sim"]
            + 0.5 * r["min_win_campp_sim"]
            - 0.001 * abs(r["f0_med_hz"] - f0_med)
            - 0.004 * float(hm.get("hissy_pct", 0.0))
            - 0.003 * max(0.0, float(hm.get("hi4_18k_p90_db", -70.0)) + 80.0)
        )

    terminal_pool.sort(key=_anchor_score, reverse=True)
    anchors_meta = []
    for rank, pick in enumerate(terminal_pool[:5]):
        name = "master_anchor" if rank == 0 else f"anchor_{rank:02d}"
        shutil.copy2(pick["audio"], anc_dir / f"{name}.wav")
        (anc_dir / f"{name}.txt").write_text(pick["text"].strip(), encoding="utf-8")
        anchors_meta.append(
            {
                "name": name,
                "fid": pick["fid"],
                "duration_s": pick["duration_s"],
                "campp_sim": pick["campp_sim"],
                "min_win_campp_sim": pick["min_win_campp_sim"],
                "f0_med_hz": pick["f0_med_hz"],
                "art_cps": pick["art_cps"],
                "hiss": pick.get("hiss", {}),
                "text": pick["text"].strip(),
            }
        )
    (anc_dir / "anchors.json").write_text(json.dumps(anchors_meta, indent=2, ensure_ascii=False), encoding="utf-8")

    # Neutral Wu Wen xvector pool (top 50 cleanest pure narrator clips + master_anchor) for SFT regularization
    neutral_pool = [str(anc_dir / "master_anchor.wav")] + [r["audio"] for r in terminal_pool[1:51]]
    (ds_root / "neutral_xvec_pool.json").write_text(json.dumps(neutral_pool, indent=2), encoding="utf-8")

    # Build Speed Bank (speed_very_slow, speed_slow, speed_fast + slow_dir vector in CAM++ space)
    train_raw_embs = raw_arr[kept_train_indices]
    train_unit_embs = unit_arr[kept_train_indices]
    mean_norm = float(np.mean(np.linalg.norm(train_raw_embs, axis=1)))
    train_cps = np.array([r["art_cps"] for r in kept_train])
    p15_cps = float(np.percentile(train_cps, 15))
    p85_cps = float(np.percentile(train_cps, 85))
    slow_centroid = train_unit_embs[train_cps <= p15_cps].mean(axis=0)
    fast_centroid = train_unit_embs[train_cps >= p85_cps].mean(axis=0)
    slow_dir = slow_centroid - fast_centroid
    slow_dir /= np.linalg.norm(slow_dir) + 1e-12
    np.savez(
        str(sp_dir / "speed_vectors.npz"),
        slow_dir=slow_dir.astype(np.float32),
        mean_norm=np.array([mean_norm], dtype=np.float32),
        global_centroid=centroid.astype(np.float32),
    )

    speed_bank_meta = {}
    clean_sp_cands = [
        r
        for r in kept_train
        if r["in_quote_ratio"] == 0.0
        and 6.5 <= r["duration_s"] <= 12.0
        and r["text"].strip()[-1:] in ("。", "！", "？")
        and r["campp_sim"] >= 0.84
        and r["min_win_campp_sim"] >= 0.78
    ]
    if clean_sp_cands:
        by_cps = sorted(clean_sp_cands, key=lambda r: r["art_cps"])
        picks_sp = {
            "very_slow": by_cps[max(0, int(0.03 * len(by_cps)))],
            "slow": by_cps[max(0, int(0.12 * len(by_cps)))],
            "fast": by_cps[min(len(by_cps) - 1, int(0.92 * len(by_cps)))],
        }
        for sp_name, r in picks_sp.items():
            shutil.copy2(r["audio"], sp_dir / f"speed_{sp_name}.wav")
            (sp_dir / f"speed_{sp_name}.txt").write_text(r["text"].strip(), encoding="utf-8")
            speed_bank_meta[sp_name] = {
                "fid": r["fid"],
                "art_cps": r["art_cps"],
                "duration_s": r["duration_s"],
                "campp_sim": r["campp_sim"],
                "f0_med_hz": r["f0_med_hz"],
                "text": r["text"].strip(),
            }

    # Export QA audio clips (master anchor + 2 random kept + 2 lowest-sim borderline accepted) for ear verification!
    qa_wavs: dict[str, bytes] = {}
    qa_meta: list[dict] = []
    if anchors_meta:
        qa_wavs["01_master_anchor.wav"] = (anc_dir / "master_anchor.wav").read_bytes()
        qa_meta.append({"label": "master_anchor", **anchors_meta[0]})
    rng = random.Random(42)
    if len(kept_train) >= 10:
        for idx_r, r in enumerate(rng.sample(kept_train, 2), 2):
            qa_wavs[f"0{idx_r}_random_kept_{r['fid']}.wav"] = Path(r["audio"]).read_bytes()
            qa_meta.append({"label": f"random_kept_{idx_r}", "fid": r["fid"], "campp_sim": r["campp_sim"], "min_win_sim": r["min_win_campp_sim"], "text": r["text"]})
        borderline = sorted(kept_train, key=lambda x: x["min_win_campp_sim"])[:2]
        for idx_b, r in enumerate(borderline, 4):
            qa_wavs[f"0{idx_b}_borderline_{r['fid']}.wav"] = Path(r["audio"]).read_bytes()
            qa_meta.append({"label": f"borderline_{idx_b}", "fid": r["fid"], "campp_sim": r["campp_sim"], "min_win_sim": r["min_win_campp_sim"], "text": r["text"]})

    report = {
        "total_stage1b_clips": len(records),
        "reject_counts": reject,
        "kept_train_clips": len(kept_train),
        "kept_train_hrs": round(sum(r["duration_s"] for r in kept_train) / 3600.0, 2),
        "kept_val_clips": len(kept_val),
        "kept_val_hrs": round(sum(r["duration_s"] for r in kept_val) / 3600.0, 2),
        "cont_pair_clips": len(pair_recs),
        "cont_pair_hrs": round(sum(r["duration_s"] for r in pair_recs) / 3600.0, 2),
        "f0_med_hz": round(f0_med, 1),
        "f0_keep_band_hz": [round(f0_lo, 1), round(f0_hi, 1)],
        "art_cps_p15_p50_p85": [round(p15_cps, 2), round(float(np.median(train_cps)), 2), round(p85_cps, 2)],
        "val_video_id": val_video_id,
        "master_anchor": anchors_meta[0] if anchors_meta else None,
        "speed_bank": speed_bank_meta,
        "qa_samples": qa_meta,
        "elapsed_s": round(time.time() - t0, 1),
    }
    (ds_root / "filter_report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
    vol.commit()
    print("\n================ STAGE 1C LOTM WU WEN FILTER REPORT ================", flush=True)
    print(json.dumps({k: v for k, v in report.items() if k != "qa_samples"}, indent=2, ensure_ascii=False), flush=True)
    return {"report": report, "qa_wavs": qa_wavs}


# ---------------------------------------------------------------------------
# Stage 2: Full bf16 DDP SFT of dots.tts-soar on 4x H100
# ---------------------------------------------------------------------------

@app.function(
    image=dots_image,
    gpu="H100:4",
    cpu=16,
    memory=131072,
    timeout=14400,
    volumes={str(VOL_ROOT): vol, str(VOL_TGR): vol_tgr},
    secrets=[modal.Secret.from_name("huggingface")],
)
def train_soar_wuwen(
    run_name: str = "wuwen_soar_v1",
    learning_rate: float = 8.0e-6,
    llm_lr_mult: float = 0.40,
    embed_lr_mult: float = 0.10,
    eos_lr_mult: float = 0.25,
    neutral_xvec_prob: float = 0.50,
    pair_weight: float = 0.30,
    max_train_steps: int = 900,
    save_interval: int = 150,
    eval_interval: int = 50,
    warmup_steps: int = 45,
    max_audio_seconds_in_batch: float = 55.0,
    grad_accum: int = 2,
    cfg_droprate: float = 0.15,
    xvec_drop_rate: float = 0.30,
    seed: int = 42,
) -> dict:
    """Stage 2: Pure audiobook narrator SFT of dots.tts-soar on 4x H100."""
    import yaml

    vol.reload()
    soar_dir = _ensure_soar_pretrained()
    ds_root = VOL_ROOT / "dataset"
    run_dir = VOL_ROOT / "runs" / run_name
    run_dir.mkdir(parents=True, exist_ok=True)

    sources = [
        {
            "name": "wuwen_single_zh",
            "weight": float(1.0 - pair_weight),
            "pipeline": "basic",
            "adapter": {
                "class_name": "JsonlManifestSourceAdapter",
                "params": {"manifest_path": str(ds_root / "train_single.jsonl"), "shuffle": True},
            },
        }
    ]
    pair_p = ds_root / "train_pairs.jsonl"
    if pair_weight > 0 and pair_p.is_file() and pair_p.stat().st_size > 0:
        sources.append(
            {
                "name": "wuwen_pairs_cont_zh",
                "weight": float(pair_weight),
                "pipeline": "basic",
                "adapter": {
                    "class_name": "JsonlManifestSourceAdapter",
                    "params": {"manifest_path": str(pair_p), "shuffle": True},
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
                    "name": "wuwen_val_zh",
                    "weight": 1.0,
                    "pipeline": "basic",
                    "adapter": {
                        "class_name": "JsonlManifestSourceAdapter",
                        "params": {"manifest_path": str(ds_root / "val.jsonl"), "shuffle": False},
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

    neutral_pool_json = str(ds_root / "neutral_xvec_pool.json")
    wrapper_path = run_dir / "run_train_wuwen.py"
    wrapper_code = f'''#!/usr/bin/env python3
"""Wu Wen pure Chinese audiobook SFT wrapper:
  1) Neutral-Wu-Wen xvector regularization (p={float(neutral_xvec_prob)!r}) during training
     so chunk-to-chunk timbre stays locked cleanly to Wu Wen's canonical baritone.
  2) 4-group differential LR: Acoustic/DiT 1.0x, LLM {float(llm_lr_mult)!r}x,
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
                f"[wuwen-xvec] Precomputed Wu Wen neutral xvector bank: shape={{tuple(_neutral_xvec_bank_cpu.shape)}}, "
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
            noise_scale = 0.012 * repl.norm(dim=-1, keepdim=True) / (repl.size(-1) ** 0.5)
            repl = repl + torch.randn_like(repl) * noise_scale
            processed["xvector"] = torch.where(mask.unsqueeze(-1), repl, xvec)
        _xvec_sub_calls += 1
        if _xvec_sub_calls == 1 and int(os.environ.get("RANK", "0")) == 0:
            print(
                f"[wuwen-xvec] Hook ACTIVE on batch 1 (bsz={{bsz}}, replaced={{int(mask.sum().item())}})",
                flush=True,
            )
    return processed


def _wrapped_from_pretrained(*args, **kwargs):
    global _loaded_model
    m = _orig_from_pretrained(*args, **kwargs)
    _precompute_neutral_bank(m)
    embed_p = m.core.llm.get_input_embeddings().weight
    out_emb = m.core.llm.get_output_embeddings()
    if out_emb is not None and out_emb.weight is not embed_p:
        out_emb.weight.requires_grad = False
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
            f"[wuwen-lr] Acoustic/DiT={{sum(p.numel() for p in acoustic_params):,}} @ {{lr:.2e}} | "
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
    print("Launching Wu Wen SOAR SFT:", " ".join(cmd), flush=True)
    t0 = time.time()
    log_path = run_dir / "train_stdout.log"
    with log_path.open("a", encoding="utf-8") as logf:
        proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1)
        assert proc.stdout is not None
        for line in proc.stdout:
            print(line, end="", flush=True)
            logf.write(line)
            if any(tok in line for tok in ("Saved checkpoint", "checkpoint-", "Validation", "val_loss", "step=", "[wuwen-")):
                logf.flush()
            if "Saved checkpoint" in line or "checkpoint-" in line:
                try:
                    vol.commit()
                except Exception as exc:
                    print(f"[warn] vol.commit failed: {exc}", flush=True)
        rc = proc.wait()
    vol.commit()
    if rc != 0:
        raise RuntimeError(f"Training exited with code {rc}")
    ckpts = sorted(str(p) for p in run_dir.glob("checkpoint-*") if p.is_dir())
    return {"run_name": run_name, "run_dir": str(run_dir), "elapsed_s": round(time.time() - t0, 1), "checkpoints": ckpts}


# ---------------------------------------------------------------------------
# Stage 2B: Multi-Chunk Audiobook Consistency + Stress + Speed Eval
# ---------------------------------------------------------------------------

@app.function(
    image=dots_image,
    gpu=["H100", "L40S", "A100-80GB"],
    cpu=4,
    memory=32768,
    timeout=3600,
    volumes={str(VOL_ROOT): vol, str(VOL_TGR): vol_tgr},
    secrets=[modal.Secret.from_name("huggingface")],
)
def eval_checkpoint(
    model_path: str,
    tag: str,
    num_steps: int = 10,
    guidance_scale: float = 1.15,
    speaker_scale: float = 1.5,
    wrapper_py: str = "",
) -> dict:
    """Evaluate checkpoint on 10-chunk unseen narration consistency + 7 Chinese stress tests + speed bank."""
    import importlib.util
    import sys

    import numpy as np
    import soundfile as sf
    import torch

    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    vol.reload()
    t0 = time.time()
    anc_dir = VOL_ROOT / "dataset" / "anchors"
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

    out_dir = VOL_ROOT / "evals" / tag
    out_dir.mkdir(parents=True, exist_ok=True)
    returned_wavs: dict[str, bytes] = {}

    def _run_gen(text: str, prompt_audio: str | None = str(master_wav_p), prompt_text: str | None = master_txt):
        seed_everything(42)
        res = runtime.generate(
            text=text,
            prompt_audio_path=prompt_audio,
            prompt_text=prompt_text,
            language="ZH",
            normalize_text=False,
            num_steps=num_steps,
            guidance_scale=guidance_scale,
            speaker_scale=speaker_scale,
        )
        wav = res["audio"].detach().float().cpu().squeeze().numpy().astype(np.float32)
        sr = int(res["sample_rate"])
        wav_n = _normalize_lufs(wav, sr=sr, target_lufs=-20.0)
        with torch.inference_mode():
            wt = torch.from_numpy(wav_n).to("cuda")
            f0_m, f0_i = _estimate_f0_stats_gpu(wt, sr)
            emb = xvec_extractor(wt.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
            emb /= np.linalg.norm(emb) + 1e-12
        sim = float(np.dot(emb, anchor_emb))
        hiss = _measure_hiss_metrics(wav_n, sr)
        cps = _articulation_cps(wav_n, text, sr)
        return wav_n, sr, emb, sim, f0_m, f0_i, hiss, cps

    def _save_wav(fname: str, wav_n, sr: int = 48000):
        sf.write(str(out_dir / fname), wav_n, sr, subtype="PCM_16")
        buf = io.BytesIO()
        sf.write(buf, wav_n, sr, format="WAV", subtype="PCM_16")
        returned_wavs[fname] = buf.getvalue()

    # 1. 10-chunk consecutive unseen audiobook narration stability test
    chunk_wavs, chunk_embs, chunk_f0s, chunk_hiss, chunk_cpss = [], [], [], [], []
    chunk_rows = []
    for idx_c, txt in enumerate(EVAL_NARRATION_CHUNKS, 1):
        wn, sr, emb, sim, f0_m, f0_i, hm, cps = _run_gen(txt)
        chunk_wavs.append(wn)
        chunk_embs.append(emb)
        chunk_f0s.append(f0_m)
        chunk_hiss.append(hm)
        chunk_cpss.append(cps)
        chunk_rows.append(
            {
                "chunk": idx_c,
                "dur_s": round(len(wn) / sr, 2),
                "campp_sim": round(sim, 4),
                "f0_hz": round(f0_m, 1),
                "art_cps": cps,
                "hissy_pct": hm["hissy_pct"],
                "t0_hi_db": hm["t0_hi_db"],
                "text": txt,
            }
        )
        _save_wav(f"{tag}_chunk_{idx_c:02d}.wav", wn, sr)

    pause = np.zeros(int(0.40 * 48000), dtype=np.float32)
    stitched = np.concatenate([x for w in chunk_wavs for x in (w, pause)][:-1])
    _save_wav(f"{tag}_narration_10chunks.wav", stitched, 48000)

    embs_arr = np.stack(chunk_embs, axis=0)
    adj_sims = [float(np.dot(embs_arr[i], embs_arr[i + 1])) for i in range(len(embs_arr) - 1)]
    anc_sims = [float(np.dot(embs_arr[i], anchor_emb)) for i in range(len(embs_arr))]
    f0_valid = [f for f in chunk_f0s if f > 0]
    f0_jumps = [abs(chunk_f0s[i + 1] - chunk_f0s[i]) for i in range(len(chunk_f0s) - 1) if chunk_f0s[i] > 0 and chunk_f0s[i + 1] > 0]

    # 2. 7 Chinese stress tests
    stress_results = []
    for item in EVAL_STRESS_PROMPTS:
        pid = item["id"]
        wn, sr, _, sim, f0_m, f0_i, hm, cps = _run_gen(item["text"])
        _save_wav(f"{tag}_{pid}.wav", wn, sr)
        stress_results.append(
            {
                "id": pid,
                "label": item["label"],
                "text": item["text"],
                "duration_s": round(len(wn) / sr, 2),
                "campp_sim": round(sim, 4),
                "f0_med_hz": round(f0_m, 1),
                "art_cps": cps,
                "hiss": hm,
            }
        )

    # 3. Optional speed-control check through LotmNarratorTTS
    speed_results = []
    if wrapper_py:
        tmp_mod = Path("/tmp/lotm_narrator_mod.py")
        tmp_mod.write_text(wrapper_py, encoding="utf-8")
        spec = importlib.util.spec_from_file_location("lotm_narrator_mod", str(tmp_mod))
        mod = importlib.util.module_from_spec(spec)
        sys.modules[spec.name] = mod
        spec.loader.exec_module(mod)
        ctrl = mod.LotmNarratorTTS(runtime, assets_dir=VOL_ROOT / "dataset", guidance_scale=guidance_scale)
        sp_line = EVAL_STRESS_PROMPTS[0]["text"]
        for sp_name in ("very_slow", "slow", "normal", "fast"):
            seed_everything(42)
            r_sp = ctrl.generate(sp_line, speed=sp_name)
            w_sp = _normalize_lufs(r_sp["audio"].detach().float().cpu().squeeze().numpy(), 48000)
            with torch.inference_mode():
                wt = torch.from_numpy(w_sp).to("cuda")
                f0_m, _ = _estimate_f0_stats_gpu(wt, 48000)
                e = xvec_extractor(wt.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
                e /= np.linalg.norm(e) + 1e-12
            _save_wav(f"{tag}_speed_{sp_name}.wav", w_sp, 48000)
            speed_results.append(
                {
                    "speed": sp_name,
                    "dur_s": round(len(w_sp) / 48000.0, 2),
                    "art_cps": _articulation_cps(w_sp, sp_line, 48000),
                    "f0_hz": round(f0_m, 1),
                    "campp_sim": round(float(np.dot(e, anchor_emb)), 4),
                }
            )

    summary = {
        "tag": tag,
        "model_path": model_path,
        "anchor_f0_hz": round(anchor_f0, 1),
        "narration_10chunk": {
            "adj_campp_mean": round(float(np.mean(adj_sims)), 4),
            "adj_campp_min": round(float(np.min(adj_sims)), 4),
            "adj_campp_std": round(float(np.std(adj_sims)), 4),
            "anchor_campp_mean": round(float(np.mean(anc_sims)), 4),
            "anchor_campp_min": round(float(np.min(anc_sims)), 4),
            "f0_mean_hz": round(float(np.mean(f0_valid)), 1) if f0_valid else 0.0,
            "f0_std_hz": round(float(np.std(f0_valid)), 1) if f0_valid else 0.0,
            "f0_jump_mean_hz": round(float(np.mean(f0_jumps)), 1) if f0_jumps else 0.0,
            "art_cps_mean": round(float(np.mean(chunk_cpss)), 2),
            "hissy_pct_mean": round(float(np.mean([h["hissy_pct"] for h in chunk_hiss])), 1),
            "t0_hi_mean_db": round(float(np.mean([h["t0_hi_db"] for h in chunk_hiss])), 1),
        },
        "chunks": chunk_rows,
        "stress": stress_results,
        "speed_check": speed_results,
        "elapsed_s": round(time.time() - t0, 1),
    }
    (out_dir / "eval_summary.json").write_text(json.dumps(summary, indent=2, ensure_ascii=False), encoding="utf-8")
    vol.commit()
    return {"summary": summary, "wavs": returned_wavs}


@app.function(
    image=qwen_asr_image,
    gpu=["L40S", "H100", "A100-80GB"],
    cpu=4,
    memory=32768,
    timeout=900,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def verify_eval_asr(eval_tag: str) -> dict:
    """Back-transcribe all 10 narration chunks + 7 stress tests with Qwen3-ASR-1.7B and compute CER + Pinyin CER."""
    import soundfile as sf
    import torch
    from pypinyin import Style, lazy_pinyin
    from qwen_asr import Qwen3ASRModel
    from scipy.signal import resample_poly

    vol.reload()
    ev_dir = VOL_ROOT / "evals" / eval_tag
    meta = json.loads((ev_dir / "eval_summary.json").read_text(encoding="utf-8"))

    asr = Qwen3ASRModel.from_pretrained(
        "Qwen/Qwen3-ASR-1.7B",
        dtype=torch.bfloat16,
        device_map="cuda:0",
        max_inference_batch_size=16,
        max_new_tokens=256,
    )

    items = []
    for c in meta["chunks"]:
        p = ev_dir / f"{eval_tag}_chunk_{c['chunk']:02d}.wav"
        items.append((f"chunk_{c['chunk']:02d}", p, c["text"]))
    for s in meta["stress"]:
        p = ev_dir / f"{eval_tag}_{s['id']}.wav"
        items.append((s["id"], p, s["text"]))

    audio_in = []
    for _, p, _ in items:
        w, sr = sf.read(str(p), dtype="float32")
        if w.ndim > 1:
            w = w.mean(axis=1)
        if sr == 48000:
            w = resample_poly(w, 1, 3).astype("float32")
            sr = 16000
        audio_in.append((w, sr))

    res = asr.transcribe(audio=audio_in, language=["Chinese"] * len(items), return_time_stamps=False)

    punct_re = re.compile(r"[\s\u3000、。，．！？!?「」『』“”‘’（）()《》…·\-―—\"'`.,:;]+")

    def _lev(a, b):
        if a == b:
            return 0
        prev = list(range(len(b) + 1))
        for ca in a:
            curr = [prev[0] + 1]
            for j, cb in enumerate(b, 1):
                curr.append(min(curr[-1] + 1, prev[j] + 1, prev[j - 1] + (0 if ca == cb else 1)))
            prev = curr
        return prev[-1]

    rows = []
    for (name, _, tgt), r in zip(items, res):
        hyp = (r.text or "").strip()
        t_c = punct_re.sub("", tgt)
        h_c = punct_re.sub("", hyp)
        c_cer = _lev(h_c, t_c) / max(1, len(t_c))
        t_py = lazy_pinyin(t_c, style=Style.NORMAL)
        h_py = lazy_pinyin(h_c, style=Style.NORMAL)
        p_cer = _lev(h_py, t_py) / max(1, len(t_py))
        rows.append(
            {
                "id": name,
                "char_cer": round(c_cer, 4),
                "pinyin_cer": round(p_cer, 4),
                "target": tgt,
                "asr_zh": hyp,
            }
        )

    report = {
        "eval_tag": eval_tag,
        "mean_char_cer": round(sum(r["char_cer"] for r in rows) / len(rows), 4),
        "mean_pinyin_cer": round(sum(r["pinyin_cer"] for r in rows) / len(rows), 4),
        "max_pinyin_cer": round(max(r["pinyin_cer"] for r in rows), 4),
        "rows": rows,
    }
    (ev_dir / "asr_verify.json").write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
    vol.commit()
    return report


# ---------------------------------------------------------------------------
# Stage 3: Push Winning Checkpoint + Assets to Private Hugging Face Repo
# ---------------------------------------------------------------------------

@app.function(
    image=dots_image,
    cpu=4,
    memory=16384,
    timeout=1800,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def push_to_hf(
    model_path: str,
    repo_id: str = "macklinrw/dots-tts-lotm-wuwen-soar",
    private: bool = True,
    wrapper_py: str = "",
    readme_md: str = "",
    assets_only: bool = False,
) -> dict:
    from huggingface_hub import HfApi

    vol.reload()
    token = os.environ["HF_TOKEN"]
    api = HfApi(token=token)
    api.create_repo(repo_id=repo_id, repo_type="model", private=private, exist_ok=True)

    ds_root = VOL_ROOT / "dataset"
    if not assets_only:
        api.upload_folder(
            folder_path=model_path,
            repo_id=repo_id,
            repo_type="model",
            commit_message=f"Upload Wu Wen (LOTM) dots.tts-soar checkpoint ({Path(model_path).parent.name})",
        )
    api.upload_folder(
        folder_path=str(ds_root / "anchors"),
        path_in_repo="anchors",
        repo_id=repo_id,
        repo_type="model",
        commit_message="Upload studio-clean Wu Wen master & backup anchors",
    )
    api.upload_folder(
        folder_path=str(ds_root / "speed_bank"),
        path_in_repo="speed_bank",
        repo_id=repo_id,
        repo_type="model",
        commit_message="Upload Wu Wen speed bank & CAM++ speed vectors",
    )
    if wrapper_py:
        api.upload_file(
            path_or_fileobj=wrapper_py.encode("utf-8"),
            path_in_repo="lotm_audiobook_tts.py",
            repo_id=repo_id,
            repo_type="model",
            commit_message="Upload LotmNarratorTTS controller",
        )
    if readme_md:
        api.upload_file(
            path_or_fileobj=readme_md.encode("utf-8"),
            path_in_repo="README.md",
            repo_id=repo_id,
            repo_type="model",
            commit_message="Update README.md",
        )
    files = sorted(api.list_repo_files(repo_id=repo_id, repo_type="model"))
    return {"url": f"https://huggingface.co/{repo_id}", "private": private, "model_path": model_path, "repo_files": files}


@app.function(
    image=dots_image,
    gpu=["H100", "L40S", "A100-80GB"],
    cpu=4,
    memory=32768,
    timeout=600,
    volumes={str(VOL_ROOT): vol},
)
def test_speed_only(model_path: str, wrapper_py: str) -> dict:
    import importlib.util
    import sys

    import numpy as np
    import soundfile as sf
    import torch

    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    vol.reload()
    tmp_mod = Path("/tmp/lotm_narrator_mod.py")
    tmp_mod.write_text(wrapper_py, encoding="utf-8")
    spec = importlib.util.spec_from_file_location("lotm_narrator_mod", str(tmp_mod))
    mod = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = mod
    spec.loader.exec_module(mod)

    runtime = DotsTtsRuntime.from_pretrained(model_path, precision="bfloat16", optimize=False, max_generate_length=500)
    ctrl = mod.LotmNarratorTTS(runtime, assets_dir=VOL_ROOT / "dataset", guidance_scale=1.15)
    xvec_mod = runtime.model.xvector_extractor
    m_unit = ctrl.master_unit

    line = EVAL_STRESS_PROMPTS[0]["text"]
    wavs = {}
    rows = []
    for sp_name in ("very_slow", "slow", "normal", "fast"):
        seed_everything(42)
        res = ctrl.generate(line, speed=sp_name)
        wn = _normalize_lufs(res["audio"].detach().float().cpu().squeeze().numpy(), 48000)
        with torch.inference_mode():
            wt = torch.from_numpy(wn).to("cuda")
            f0_m, _ = _estimate_f0_stats_gpu(wt, 48000)
            e = xvec_mod(wt.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
            e /= np.linalg.norm(e) + 1e-12
        buf = io.BytesIO()
        sf.write(buf, wn, 48000, format="WAV", subtype="PCM_16")
        wavs[f"speed_{sp_name}.wav"] = buf.getvalue()
        rows.append(
            {
                "speed": sp_name,
                "dur_s": round(len(wn) / 48000.0, 2),
                "art_cps": _articulation_cps(wn, line, 48000),
                "f0_hz": round(f0_m, 1),
                "campp_sim": round(float(np.dot(e, m_unit)), 4),
            }
        )
    return {"rows": rows, "wavs": wavs}


@app.local_entrypoint()
def main(
    stage: str = "filter",
    run_name: str = "wuwen_soar_v1",
    model_path: str = "",
    tag: str = "wuwen_soar_v1_800",
    repo_id: str = "macklinrw/dots-tts-lotm-wuwen-soar",
    max_steps: int = 900,
    save_interval: int = 150,
    lr: float = 8.0e-6,
    llm_lr_mult: float = 0.40,
    embed_lr_mult: float = 0.10,
    eos_lr_mult: float = 0.25,
    neutral_xvec_prob: float = 0.50,
    guidance_scale: float = 1.15,
    assets_only: bool = False,
):
    out_root = SCRIPT_DIR / "out"
    out_root.mkdir(parents=True, exist_ok=True)

    if stage == "filter":
        res = filter_and_build_dataset.remote()
        (out_root / "stage1c_filter_report.json").write_text(
            json.dumps(res["report"], indent=2, ensure_ascii=False), encoding="utf-8"
        )
        qa_dir = out_root / "stage1c_qa"
        qa_dir.mkdir(parents=True, exist_ok=True)
        for fn, b in res["qa_wavs"].items():
            (qa_dir / fn).write_bytes(b)
        print(json.dumps(res["report"], indent=2, ensure_ascii=False))
    elif stage == "train":
        res = train_soar_wuwen.remote(
            run_name=run_name,
            learning_rate=lr,
            llm_lr_mult=llm_lr_mult,
            embed_lr_mult=embed_lr_mult,
            eos_lr_mult=eos_lr_mult,
            neutral_xvec_prob=neutral_xvec_prob,
            max_train_steps=max_steps,
            save_interval=save_interval,
        )
        (out_root / f"{run_name}_train_result.json").write_text(
            json.dumps(res, indent=2, ensure_ascii=False), encoding="utf-8"
        )
        print(json.dumps(res, indent=2, ensure_ascii=False))
    elif stage == "eval":
        wrapper_src = (SCRIPT_DIR / "lotm_audiobook_tts.py").read_text(encoding="utf-8")
        res = eval_checkpoint.remote(
            model_path=model_path or "/vol_tgr/pretrained/dots.tts-soar",
            tag=tag,
            guidance_scale=guidance_scale,
            wrapper_py=wrapper_src,
        )
        ev_dir = out_root / "evals" / tag
        ev_dir.mkdir(parents=True, exist_ok=True)
        (ev_dir / "eval_summary.json").write_text(json.dumps(res["summary"], indent=2, ensure_ascii=False), encoding="utf-8")
        for fn, b in res["wavs"].items():
            (ev_dir / fn).write_bytes(b)
        print(json.dumps(res["summary"], indent=2, ensure_ascii=False))
    elif stage == "eval-sweep":
        wrapper_src = (SCRIPT_DIR / "lotm_audiobook_tts.py").read_text(encoding="utf-8")
        targets = [
            ("/vol_tgr/pretrained/dots.tts-soar", f"{run_name}_baseline", 10, guidance_scale, 1.5, ""),
            (f"/vol/runs/{run_name}/checkpoint-00000150/model", f"{run_name}_150", 10, guidance_scale, 1.5, ""),
            (f"/vol/runs/{run_name}/checkpoint-00000300/model", f"{run_name}_300", 10, guidance_scale, 1.5, ""),
            (f"/vol/runs/{run_name}/checkpoint-00000450/model", f"{run_name}_450", 10, guidance_scale, 1.5, wrapper_src),
            (f"/vol/runs/{run_name}/checkpoint-00000600/model", f"{run_name}_600", 10, guidance_scale, 1.5, wrapper_src),
            (f"/vol/runs/{run_name}/checkpoint-00000750/model", f"{run_name}_750", 10, guidance_scale, 1.5, wrapper_src),
            (f"/vol/runs/{run_name}/checkpoint-00000900/model", f"{run_name}_900", 10, guidance_scale, 1.5, wrapper_src),
        ]
        results = list(eval_checkpoint.starmap(targets))
        summaries = []
        for r in results:
            t = r["summary"]["tag"]
            ev_dir = out_root / "evals" / t
            ev_dir.mkdir(parents=True, exist_ok=True)
            (ev_dir / "eval_summary.json").write_text(json.dumps(r["summary"], indent=2, ensure_ascii=False), encoding="utf-8")
            for fn, b in r["wavs"].items():
                (ev_dir / fn).write_bytes(b)
            summaries.append(r["summary"])
        (out_root / f"{run_name}_sweep_summary.json").write_text(json.dumps(summaries, indent=2, ensure_ascii=False), encoding="utf-8")
        print("\n================ WU WEN CHECKPOINT SWEEP SUMMARY ================")
        for s in summaries:
            n10 = s["narration_10chunk"]
            print(
                f"{s['tag']:22s} | adj_sim={n10['adj_campp_mean']:.4f} (min={n10['adj_campp_min']:.4f}) "
                f"| anc_sim={n10['anchor_campp_mean']:.4f} (min={n10['anchor_campp_min']:.4f}) "
                f"| F0={n10['f0_mean_hz']:.1f}±{n10['f0_std_hz']:.1f}Hz (jump={n10['f0_jump_mean_hz']:.1f}Hz) "
                f"| cps={n10['art_cps_mean']:.2f} | hissy={n10['hissy_pct_mean']:.1f}% t0={n10['t0_hi_mean_db']:.1f}dB"
            )
    elif stage == "verify-asr":
        rep = verify_eval_asr.remote(eval_tag=tag)
        ev_dir = out_root / "evals" / tag
        ev_dir.mkdir(parents=True, exist_ok=True)
        (ev_dir / "asr_verify.json").write_text(json.dumps(rep, indent=2, ensure_ascii=False), encoding="utf-8")
        print(json.dumps(rep, indent=2, ensure_ascii=False))
    elif stage == "speed-test":
        ckpt = model_path or f"/vol/runs/{run_name}/checkpoint-00000900/model"
        wrapper_src = (SCRIPT_DIR / "lotm_audiobook_tts.py").read_text(encoding="utf-8")
        res = test_speed_only.remote(model_path=ckpt, wrapper_py=wrapper_src)
        s_dir = out_root / "speed_verify"
        s_dir.mkdir(parents=True, exist_ok=True)
        (s_dir / "summary.json").write_text(json.dumps(res["rows"], indent=2, ensure_ascii=False), encoding="utf-8")
        for fn, b in res["wavs"].items():
            (s_dir / fn).write_bytes(b)
        print(json.dumps(res["rows"], indent=2, ensure_ascii=False))
    elif stage == "push-hf":
        ckpt = model_path or f"/vol/runs/{run_name}/checkpoint-00001000/model"
        wrapper_src = (SCRIPT_DIR / "lotm_audiobook_tts.py").read_text(encoding="utf-8")
        readme_p = SCRIPT_DIR / "README_HF.md"
        readme_md = readme_p.read_text(encoding="utf-8") if readme_p.is_file() else ""
        res = push_to_hf.remote(
            model_path=ckpt,
            repo_id=repo_id,
            private=True,
            wrapper_py=wrapper_src,
            readme_md=readme_md,
            assets_only=assets_only,
        )
        (out_root / "hf_push.json").write_text(json.dumps(res, indent=2, ensure_ascii=False), encoding="utf-8")
        print(json.dumps(res, indent=2, ensure_ascii=False))
    else:
        raise ValueError(f"Unknown stage: {stage}")
