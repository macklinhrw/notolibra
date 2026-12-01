"""End-to-end Kyutai Pocket TTS fine-tuning + depth distillation + ReFL pipeline for Tim Gerard Reynolds:

  Stage 0 (prepare)          : Convert /vol/dataset_v2 (single + pair clips, ~23h) to
                               Pocket TTS manifests + Wav2Vec2 CTC word-level forced alignment.
  Stage 1 (finetune-teacher) : Fine-tune Kyutai's 24-layer English teacher (english_2026-09_24l)
                               on 4x H100 (effective batch 64, Muon + cosine LR, EMA).
                               V2 freezes the 1-step LSD head (freeze_head=True, matching Kyutai's
                               english_2026-09_24l recipe), widens max_voice_prompt_sec to 10.0s,
                               sharpens eos_loss_weight to 0.2, and trains 3,000 steps.
  Stage 1.5 (audit-teacher)  : GPU-audit V2 teacher checkpoints (1000..3000) across CFG {2.0, 2.5}
                               on unseen-book prompts using WavLM-SV speaker sim, UTMOS,
                               Whisper-large-v3-turbo WER, and tail-crackle spike counts.
  Stage 2 (distill-student)  : Depth-distill the winning 24L TGR teacher -> 6-layer 100M student
                               (english.yaml, CFG baked in, warm-started from Kyutai's 2,000h 6L
                               student via student_init_from, inheriting frozen flow_net & out_eos).
  Stage 2.5 (refl-polish)    : Differentiable UTMOS + Wav2Vec2 CTC reward fine-tuning (ReFL)
                               backpropagated through the 1-step sampler + frozen Mimi decoder,
                               anchored by teacher distillation MSE.
  Stage 3 (eval)             : CPU streaming eval (TTFA + RTF) with teacher_force_previous_chunk=True
                               and tuned EOS/tail settings, export 0ms .safetensors KV voice states,
                               and run apples-to-apples GPU scoring (WavLM-SV, UTMOS, WER, spikes)
                               against dots.tts SOAR V2, zero-shot 100M, and V1 100M.
  Stage 4 (push-hf)          : Push final distilled 100M model.safetensors + YAML + KV voice states to HF.
"""

from __future__ import annotations

import json
import math
import os
import subprocess
import time
from pathlib import Path

import modal
import yaml

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("tgr-pocket-tts")
vol = modal.Volume.from_name("tts-tgr", create_if_missing=True)
VOL_ROOT = Path("/vol")

pocket_train_image = (
    modal.Image.debian_slim(python_version="3.12")
    .apt_install("ffmpeg", "git", "libsndfile1", "build-essential")
    .run_commands(
        "git clone --depth 1 https://github.com/kyutai-labs/pocket-tts.git /opt/pocket-tts",
        "pip install --upgrade pip",
        (
            "pip install "
            "torch==2.8.0 torchaudio==2.8.0 "
            "'numpy>=2' 'pydantic>=2' 'sentencepiece>=0.2.1' 'tokenizers>=0.21' "
            "'safetensors>=0.4.0' 'typer>=0.10.0' 'typing_extensions>=4.10.0' "
            "'scipy>=1.5.0' 'einops>=0.4.0' 'huggingface_hub>=0.25.0' 'requests>=2.20.0' "
            "'pyyaml>=6.0' soundfile 'sphn>=0.1.4' 'transformers>=4.40,<5.0' "
            "'tqdm>=4.60' 'jiwer>=3.0' pyloudnorm 'whisper-normalizer>=0.0.10'"
        ),
        "pip install --no-deps -e /opt/pocket-tts",
    )
    .run_commands(
        "pip install --upgrade-strategy only-if-needed 'utmos-pytorch>=0.1.0'"
    )
)


def _normalize_lufs(wav, sr: int, target_lufs: float = -20.0, peak_limit_db: float = -1.5):
    import numpy as np
    import pyloudnorm as pyln

    wav = np.asarray(wav, dtype=np.float32).reshape(-1)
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


def _apply_tail_fade(wav, sr: int, fade_ms: float = 12.0):
    """Apply a smooth cosine fade-out to the end of a chunk so no DC step clicks at boundaries."""
    import numpy as np

    out = np.asarray(wav, dtype=np.float32).copy()
    n = min(len(out), max(1, int(sr * fade_ms / 1000.0)))
    if n > 1:
        ramp = 0.5 * (1.0 + np.cos(np.linspace(0.0, np.pi, n, dtype=np.float32)))
        out[-n:] *= ramp
    return out


def _quiet_spike_stats(wav, sr: int) -> dict:
    """Measure low-RMS high-derivative spikes (tail crackles/clicks) in 80ms Mimi frames."""
    import numpy as np

    x = np.asarray(wav, dtype=np.float32).reshape(-1)
    win = max(1, int(0.08 * sr))
    n_frames = len(x) // win
    if n_frames == 0:
        return {"quiet_spikes": 0, "quiet_spikes_per_min": 0.0, "tail_max_diff": 0.0}
    frames = x[: n_frames * win].reshape(n_frames, win)
    rms = np.sqrt(np.mean(frames * frames, axis=1) + 1e-12)
    mdiff = np.max(np.abs(np.diff(frames, axis=1)), axis=1)
    quiet_spikes = int(np.sum((rms < 0.04) & (mdiff > 0.06)))
    dur_min = max(1e-3, len(x) / float(sr) / 60.0)
    tail_n = min(len(x), int(0.4 * sr))
    tail_diff = float(np.max(np.abs(np.diff(x[-tail_n:])))) if tail_n > 2 else 0.0
    return {
        "quiet_spikes": quiet_spikes,
        "quiet_spikes_per_min": round(quiet_spikes / dur_min, 1),
        "tail_max_diff": round(tail_diff, 4),
    }


EVAL_PASSAGES = {
    "ri_opening": (
        "master_narrator",
        [
            "Chapter one: The heart of a demon never has regret even in death.",
            "\"Fang Yuan, quietly hand over the Spring Autumn Cicada and I'll give you a quick death.\" \"Old bastard Fang, stop attempting to resist anymore, today all of the major factions of justice have combined together just to destroy your devil lair. This place is already covered in inescapable nets, this time you will definitely be decapitated.\" \"Fang Yuan you damn demon, just because you wanted to cultivate the Spring Autumn Cicada, you've gone and killed thousands of people. You've committed too many unforgivable, heinous sins.\"",
            "\"Demon, three hundred years ago you insulted me, took away my body's purity, killed my entire family and executed my nine generations. From that moment onwards, I hated you with a burning passion. Today, I want you to die.\" Fang Yuan was in deep green robes that had been torn to shreds. His hair was disheveled and his entire body was covered in blood. He looked around. The bloody robes waved lightly in the mountain breeze like a war flag.",
            "Fresh blood flowed from the numerous wounds on the body. Just by standing there for a short while, Fang Yuan had already accumulated a large pool of blood beneath his feet. Enemies surrounded him all around; there was already no way out. It was a forgone conclusion that he would die here. Fang Yuan understood his situation clearly, but even in the face of death his expression did not change, it was calm. His gaze was quiet, his eyes like deep pools of water in a well, so deep that there seemed to be no end.",
        ],
    ),
    "ib_opening": (
        "master_narrator",
        [
            "Chapter one: When I Awoke.",
            "Book One: The Beast Knight. A lush rainforest. The scorching sunlight pierced through the small interstices in the leaf layers of the canopy, illuminating the ground below. The air was sultry, and because of abundant rainfall, the vegetation here was exceedingly verdant. Vines tangled and roots twisted, forming arduous hindrances. Zi Di was rushing through this rainforest with all of her might. She had curly black hair and wheat-colored skin.",
            "Her exquisite facial features delineated her extraordinarily beautiful visage, and her most attractive feature was her large purple eyes that were as translucent and resplendent as amethysts. But at this moment, those eyes were filled with fear and panic. \"Huff. Huff.\" Her mouth was wide open, gasping heavily for breath, and her chest already faintly aching. She was drenched in sweat and had many bandaged wounds over her body, because of her strenuous sprinting, scarlet blood stained the white bandages.",
            "Faster, run faster. I must get far away from this place with haste. Zi Di encouraged herself, however, she could not run any faster because there was a thick hemp rope around her shoulders that dragged something heavy. This greatly encumbered her speed. \"Aah.\" Suddenly, a loud, wretched scream resounded from afar. Soon after, the sound of a wolf howling followed. The girl's body trembled as if she was agonized by electrocution. Then, like a monster's claws, a feeling of crisis and urgency ferociously grasped her heart.",
        ],
    ),
    "female_voice05": (
        "voice_05",
        [
            "\"Hurry, please, I'm begging you to stay awake. We made it across the river, and I am not going to leave you behind in this jungle after everything we survived.\""
        ],
    ),
}

# Shorter single-sentence unseen probes for fast multi-checkpoint teacher audits
AUDIT_PROBES = [
    (
        "master_narrator",
        "Fang Yuan understood his situation clearly, but even in the face of death his expression did not change, it was calm.",
    ),
    (
        "master_narrator",
        "His gaze was quiet, his eyes like deep pools of water in a well, so deep that there seemed to be no end.",
    ),
    (
        "master_narrator",
        "The scorching sunlight pierced through the small interstices in the leaf layers of the canopy, illuminating the ground below.",
    ),
    (
        "master_narrator",
        "Vines tangled and roots twisted, forming arduous hindrances as she rushed through the rainforest with all of her might.",
    ),
    (
        "master_narrator",
        "Hadrian stood at the edge of the cobbled square, watching the torchlight flicker across the wet flagstones while the bells tolled midnight.",
    ),
    (
        "master_narrator",
        "He drew a slow breath, settled his hand on the pommel of his sword, and stepped out from the shadow of the archway.",
    ),
    (
        "voice_05",
        "\"Hurry, please, I'm begging you to stay awake. We made it across the river, and I am not going to leave you behind in this jungle.\"",
    ),
    (
        "voice_05",
        "\"If the watchmen spot our lantern on the ridge, we will never make it back to the harbor before dawn.\"",
    ),
]


@app.function(
    image=pocket_train_image,
    gpu=["H100", "L40S", "A100-80GB", "H200", "B200"],
    cpu=4,
    memory=24576,
    timeout=1800,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def prepare_aligned_data(include_pairs: bool = True) -> dict:
    """Convert /vol/dataset_v2 JSONLs into Pocket TTS word-aligned manifests."""
    import soundfile as sf

    t0 = time.time()
    ds_root = VOL_ROOT / "dataset_v2"
    out_dir = VOL_ROOT / "pocket_data"
    out_dir.mkdir(parents=True, exist_ok=True)

    def _extract_entries(jsonl_paths: list[Path]) -> list[dict]:
        rows = []
        seen = set()
        for jp in jsonl_paths:
            if not jp.is_file():
                continue
            for line in jp.read_text(encoding="utf-8").splitlines():
                if not line.strip():
                    continue
                rec = json.loads(line)
                apath = rec.get("audio") or rec.get("audio_path") or rec.get("path")
                txt = rec.get("text") or rec.get("transcript")
                if not apath or not txt:
                    continue
                p = Path(apath)
                if not p.is_file():
                    continue
                if str(p) in seen:
                    continue
                seen.add(str(p))
                dur = float(rec.get("duration") or rec.get("duration_s") or 0.0)
                if dur <= 0.0:
                    dur = float(sf.info(str(p)).duration)
                if dur < 1.5 or dur > 30.0:
                    continue
                txt_clean = (
                    txt.replace("\u2019", "'")
                    .replace("\u2018", "'")
                    .replace("\u201c", '"')
                    .replace("\u201d", '"')
                    .strip()
                )
                rows.append({"path": str(p), "duration": round(dur, 4), "transcript": txt_clean})
        return rows

    train_sources = [ds_root / "train_single.jsonl"]
    if include_pairs:
        train_sources.append(ds_root / "train_pairs.jsonl")
    train_rows = _extract_entries(train_sources)
    val_rows = _extract_entries([ds_root / "val.jsonl"])
    print(
        f"Prepared raw manifests: train={len(train_rows):,} clips ({sum(r['duration'] for r in train_rows)/3600:.2f}h), val={len(val_rows)} clips",
        flush=True,
    )

    train_raw = out_dir / "train_raw.jsonl"
    val_raw = out_dir / "valid_raw.jsonl"
    train_raw.write_text("\n".join(json.dumps(r, ensure_ascii=False) for r in train_rows) + "\n", encoding="utf-8")
    val_raw.write_text("\n".join(json.dumps(r, ensure_ascii=False) for r in val_rows) + "\n", encoding="utf-8")

    train_aligned = out_dir / "train_aligned.jsonl"
    val_aligned = out_dir / "valid_aligned.jsonl"

    env = dict(os.environ, PYTHONPATH="/opt/pocket-tts")
    for src, dst, tag in ((train_raw, train_aligned, "train"), (val_raw, val_aligned, "valid")):
        if dst.is_file():
            dst.unlink()
        print(f"Running Pocket TTS Wav2Vec2 CTC word alignment on {tag} ...", flush=True)
        cmd = [
            "python3",
            "-m",
            "training.scripts.align_data",
            str(src),
            str(dst),
            "--device",
            "cuda",
        ]
        subprocess.run(cmd, cwd="/opt/pocket-tts", env=env, check=True)

    tr_lines = [l for l in train_aligned.read_text(encoding="utf-8").splitlines() if l.strip()]
    va_lines = [l for l in val_aligned.read_text(encoding="utf-8").splitlines() if l.strip()]
    if len(va_lines) < 64:
        need = 64 - len(va_lines)
        va_lines.extend(tr_lines[-need:])
        tr_lines = tr_lines[:-need]
        train_aligned.write_text("\n".join(tr_lines) + "\n", encoding="utf-8")
        val_aligned.write_text("\n".join(va_lines) + "\n", encoding="utf-8")

    tr_hrs = sum(json.loads(l)["duration"] for l in tr_lines) / 3600.0
    va_hrs = sum(json.loads(l)["duration"] for l in va_lines) / 3600.0
    vol.commit()
    res = {
        "train_aligned_clips": len(tr_lines),
        "train_aligned_hrs": round(tr_hrs, 2),
        "valid_aligned_clips": len(va_lines),
        "valid_aligned_hrs": round(va_hrs, 2),
        "elapsed_s": round(time.time() - t0, 1),
    }
    print("Stage 0 alignment complete:", json.dumps(res), flush=True)
    return res


@app.function(
    image=pocket_train_image,
    gpu="H100:4",
    cpu=16,
    memory=65536,
    timeout=7200,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def finetune_teacher_24l(
    run_name: str = "tgr_teacher_24l_v2",
    max_steps: int = 3000,
    lr: float = 3e-5,
    muon_lr: float = 6e-4,
    freeze_head: bool = True,
    max_voice_prompt_sec: float = 10.0,
    eos_loss_weight: float = 0.2,
    warmup_steps: int = 150,
    lr_min_ratio: float = 0.1,
    ema_decay: float = 0.997,
    ckpt_freq: int = 500,
    valid_freq: int = 500,
    num_ckpt_keep: int = 6,
) -> dict:
    """Stage 1: Fine-tune Kyutai's 24-layer English teacher on aligned TGR data (4x H100)."""
    vol.reload()
    run_dir = VOL_ROOT / "pocket_runs" / run_name
    run_dir.mkdir(parents=True, exist_ok=True)

    cfg = {
        "model_config": "/opt/pocket-tts/pocket_tts/config/english_2026-09_24l.yaml",
        "start_from_pretrained": True,
        "freeze_head": bool(freeze_head),
        "data": {
            "train_jsonl": "/vol/pocket_data/train_aligned.jsonl",
            "valid_jsonl": "/vol/pocket_data/valid_aligned.jsonl",
            "max_duration_sec": 30.0,
            "max_voice_prompt_sec": float(max_voice_prompt_sec),
            "loader_procs": 2,
            "num_bucket_batches": 5,
            "precompute": True,
        },
        "flow": {"type": "lsd", "kwargs": {}},
        "flow_batch_multiplier": 4,
        "eos_loss_weight": float(eos_loss_weight),
        "text_dropout": 0.2,
        "voice_dropout": 0.2,
        "optim": {
            "type": "muon",
            "lr": float(lr),
            "muon_lr": float(muon_lr),
            "schedule": "cosine",
            "lr_min_ratio": float(lr_min_ratio),
            "warmup_steps": int(warmup_steps),
        },
        "run_dir": str(run_dir),
        "batch_size": 8,
        "grad_accum_steps": 2,  # 4 GPUs x 8 x 2 = 64 effective batch
        "max_steps": int(max_steps),
        "stats_ema_steps": 0,  # MUST stay 0 when freeze_head=True so latent normalization stays exact
        "ema_decay": float(ema_decay),
        "compile": False,
        "log_freq": 50,
        "valid_freq": int(valid_freq),
        "num_valid_batches": 2,
        "ckpt_freq": int(ckpt_freq),
        "num_ckpt_keep": int(num_ckpt_keep),
        "sample_freq": 1000,
        "sample_cfg_coef": 2.5,
    }
    cfg_path = run_dir / "train_config.yaml"
    cfg_path.write_text(yaml.safe_dump(cfg, sort_keys=False), encoding="utf-8")
    vol.commit()

    cmd = ["torchrun", "--nproc-per-node", "4", "-m", "training.train", str(cfg_path)]
    print("Launching Pocket TTS Stage 1 Teacher Fine-Tune:", " ".join(cmd), flush=True)
    t0 = time.time()
    env = dict(os.environ, PYTHONPATH="/opt/pocket-tts")
    proc = subprocess.Popen(
        cmd, cwd="/opt/pocket-tts", env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1
    )
    assert proc.stdout is not None
    for line in proc.stdout:
        print(line, end="", flush=True)
        if "checkpoint" in line.lower() or "valid" in line.lower():
            try:
                vol.commit()
            except Exception:
                pass
    rc = proc.wait()
    vol.commit()
    if rc != 0:
        raise RuntimeError(f"Pocket TTS teacher fine-tune exited with code {rc}")
    ckpts = sorted(str(p) for p in run_dir.glob("checkpoint_*.pt"))
    return {
        "run_name": run_name,
        "freeze_head": freeze_head,
        "max_steps": max_steps,
        "max_voice_prompt_sec": max_voice_prompt_sec,
        "elapsed_s": round(time.time() - t0, 1),
        "checkpoints": ckpts,
        "safetensors": str(run_dir / "model.safetensors"),
    }


def _load_scorers(device):
    """Load WavLM-SV speaker embedder, UTMOS acoustic scorer, and Whisper-large-v3-turbo ASR."""
    import torch
    import torchaudio
    from transformers import AutoFeatureExtractor, AutoModelForSpeechSeq2Seq, AutoProcessor, WavLMForXVector
    from utmos_pytorch import UTMOSScoreTorch
    from whisper_normalizer.english import EnglishTextNormalizer

    print("Loading WavLM-SV + UTMOS + Whisper-large-v3-turbo scorers ...", flush=True)
    spk_fe = AutoFeatureExtractor.from_pretrained("microsoft/wavlm-base-plus-sv")
    spk_model = WavLMForXVector.from_pretrained("microsoft/wavlm-base-plus-sv").to(device).eval()

    utmos = UTMOSScoreTorch(device=str(device)).model.eval()

    asr_id = "openai/whisper-large-v3-turbo"
    asr_proc = AutoProcessor.from_pretrained(asr_id)
    asr_model = AutoModelForSpeechSeq2Seq.from_pretrained(
        asr_id, torch_dtype=torch.bfloat16
    ).to(device).eval()
    norm = EnglishTextNormalizer()

    def resample_16k(wav_np, sr: int):
        t = torch.from_numpy(wav_np).float()
        if sr != 16000:
            t = torchaudio.functional.resample(t, orig_freq=sr, new_freq=16000)
        return t

    @torch.no_grad()
    def embed_wav(wav_16k) -> torch.Tensor:
        inp = spk_fe([wav_16k.cpu().numpy()], sampling_rate=16000, return_tensors="pt", padding=True).to(device)
        e = spk_model(**inp).embeddings[0]
        return e / (e.norm() + 1e-8)

    @torch.no_grad()
    def score_utmos(wav_16k) -> float:
        # Score in <= 15s chunks to keep UTMOS memory bounded on long audiobook passages
        chunk_len = 16000 * 15
        vals = []
        for s in range(0, len(wav_16k), chunk_len):
            seg = wav_16k[s : s + chunk_len]
            if len(seg) < 8000:
                continue
            x = seg[None, None].to(device)
            one = torch.ones(1, dtype=torch.int, device=device)
            v = float((utmos(x, domains=0 * one, judge_id=288 * one).mean() * 2 + 3).item())
            vals.append(v)
        return float(sum(vals) / max(1, len(vals)))

    @torch.no_grad()
    def transcribe_long(wav_16k) -> str:
        # Chunk on 25s windows with 1s overlap? Better: use Whisper chunking for >28s clips
        arr = wav_16k.cpu().numpy()
        sr = 16000
        if len(arr) <= 28 * sr:
            feats = asr_proc(arr, sampling_rate=sr, return_tensors="pt").input_features.to(
                device, dtype=torch.bfloat16
            )
            ids = asr_model.generate(feats, language="en", task="transcribe", max_new_tokens=440)
            return asr_proc.batch_decode(ids, skip_special_tokens=True)[0].strip()
        # Split on ~26s windows near lowest energy trough
        parts = []
        pos = 0
        while pos < len(arr):
            end = min(len(arr), pos + 26 * sr)
            if end < len(arr):
                # Find quietest 100ms trough in [end - 4s, end]
                search_start = max(pos + 10 * sr, end - 4 * sr)
                win = int(0.1 * sr)
                best_i = end
                best_e = float("inf")
                for i in range(search_start, end - win, win // 2):
                    e = float((arr[i : i + win] ** 2).mean())
                    if e < best_e:
                        best_e = e
                        best_i = i + win // 2
                end = best_i
            seg = arr[pos:end]
            feats = asr_proc(seg, sampling_rate=sr, return_tensors="pt").input_features.to(
                device, dtype=torch.bfloat16
            )
            ids = asr_model.generate(feats, language="en", task="transcribe", max_new_tokens=440)
            parts.append(asr_proc.batch_decode(ids, skip_special_tokens=True)[0].strip())
            pos = end
        return " ".join(p for p in parts if p)

    return resample_16k, embed_wav, score_utmos, transcribe_long, norm


@app.function(
    image=pocket_train_image,
    gpu=["H100", "L40S", "A100-80GB", "H200", "B200"],
    cpu=8,
    memory=32768,
    timeout=3600,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def audit_teacher_checkpoints(
    run_name: str = "tgr_teacher_24l_v2",
    steps_to_check: list[int] | None = None,
    cfg_values: list[float] | None = None,
) -> dict:
    """Stage 1.5: Audit base 24L teacher + V2 checkpoints across CFG values and pick winner."""
    import sys

    sys.path.insert(0, "/opt/pocket-tts")
    import jiwer
    import numpy as np
    import soundfile as sf
    import torch
    from pocket_tts.data.audio import audio_read
    from pocket_tts.data.audio_utils import convert_audio, end_on_pause
    from pocket_tts.modules.stateful_module import init_states
    from training.args import TrainArgs
    from training.modules.builders import _load_flow_lm_state, build_models

    vol.reload()
    t0 = time.time()
    device = torch.device("cuda")
    if steps_to_check is None:
        steps_to_check = [1000, 1500, 2000, 2500, 3000]
    if cfg_values is None:
        cfg_values = [2.0, 2.5]

    resample_16k, embed_wav, score_utmos, transcribe_long, norm = _load_scorers(device)

    # Load reference anchor waveforms & WavLM embeddings
    anchor_paths = {
        "master_narrator": VOL_ROOT / "dataset" / "anchors" / "master_anchor.wav",
        "voice_05": VOL_ROOT / "characters" / "samples" / "voice_05" / "voice_05_anchor.wav",
    }
    anchor_embs = {}
    anchor_wavs_24k = {}
    for k, p in anchor_paths.items():
        wav, sr = audio_read(p)
        wav_24k = convert_audio(wav, sr, 24000, 1)
        wav_24k = end_on_pause(wav_24k, 24000)
        anchor_wavs_24k[k] = wav_24k
        w_np, w_sr = sf.read(str(p), dtype="float32")
        if w_np.ndim > 1:
            w_np = w_np.mean(axis=1)
        anchor_embs[k] = embed_wav(resample_16k(w_np, w_sr))

    # Build 24L teacher model once, then swap FlowLM state_dicts per checkpoint
    t_args = TrainArgs(
        model_config="/opt/pocket-tts/pocket_tts/config/english_2026-09_24l.yaml",
        start_from_pretrained=True,
    )
    model, mimi, _ = build_models(t_args)
    model.to(device).eval()
    mimi.to(device).eval()
    tokenize = model.flow_lm.conditioner.tokenizer.encode

    # Encode anchor voice latents once with frozen Mimi
    anchor_latents = {}
    with torch.no_grad():
        for k, w24 in anchor_wavs_24k.items():
            anchor_latents[k] = mimi.encode_to_latent(w24.unsqueeze(0).to(device))[0]  # [Tv, 32]

    # Build list of (label, ckpt_path_or_none)
    run_dir = VOL_ROOT / "pocket_runs" / run_name
    candidates: list[tuple[str, str | None]] = [("base_24l_step0", None)]
    for st in steps_to_check:
        cp = run_dir / f"checkpoint_{st:08d}.pt"
        if cp.is_file():
            candidates.append((f"v2_step{st}", str(cp)))

    out_dir = VOL_ROOT / "pocket_evals" / f"audit_{run_name}"
    out_dir.mkdir(parents=True, exist_ok=True)

    probe_toks = [torch.tensor(tokenize(txt), dtype=torch.long) for _, txt in AUDIT_PROBES]
    probe_voices = [anchor_latents[vk] for vk, _ in AUDIT_PROBES]

    rows = []
    for label, ckpt_path in candidates:
        if ckpt_path is not None:
            st_dict = _load_flow_lm_state(ckpt_path, use_ema=True)
            model.flow_lm.load_state_dict(st_dict, strict=True)
        for cfg in cfg_values:
            torch.manual_seed(42)
            with torch.no_grad():
                lat_outs = model.generate(
                    probe_toks,
                    probe_voices,
                    max_frames=250,
                    temp=0.3,
                    n_steps=1,
                    cfg_coef=float(cfg),
                    eos_threshold=-1.0,
                    eos_countdown=1,
                )
            sims_narr, sims_v05, utmos_all, spikes_all = [], [], [], []
            refs, hyps = [], []
            no_eos_cnt = 0
            for idx, ((vk, ref_txt), lat) in enumerate(zip(AUDIT_PROBES, lat_outs)):
                if lat.shape[0] >= 249:
                    no_eos_cnt += 1
                if lat.shape[0] < 3:
                    hyps.append("")
                    refs.append(norm(ref_txt))
                    continue
                with torch.no_grad():
                    ratio = round(mimi.encoder_frame_rate / mimi.frame_rate)
                    mstate = init_states(mimi, 1, (lat.shape[0] + 6) * ratio)
                    wav = mimi.decode_from_latent(lat[None].to(device), mstate)[0, 0].cpu().numpy()
                wav = _apply_tail_fade(wav, 24000, fade_ms=12.0)
                w16 = resample_16k(wav, 24000)
                emb = embed_wav(w16)
                sim = float(torch.dot(emb, anchor_embs[vk]).item())
                if vk == "master_narrator":
                    sims_narr.append(sim)
                else:
                    sims_v05.append(sim)
                utmos_all.append(score_utmos(w16))
                spikes_all.append(_quiet_spike_stats(wav, 24000)["quiet_spikes"])
                hyp = transcribe_long(w16)
                refs.append(norm(ref_txt))
                hyps.append(norm(hyp))
                if idx == 0:
                    sf.write(str(out_dir / f"{label}_cfg{str(cfg).replace('.', '')}_p0.wav"), _normalize_lufs(wav, 24000), 24000, subtype="PCM_16")

            wer = float(jiwer.wer(refs, hyps))
            narr_sim = float(np.mean(sims_narr)) if sims_narr else 0.0
            v05_sim = float(np.mean(sims_v05)) if sims_v05 else 0.0
            mean_utmos = float(np.mean(utmos_all)) if utmos_all else 0.0
            total_spikes = int(sum(spikes_all))
            # Composite score: prioritize narrator TGR likeness + clean UTMOS + low WER
            composite = narr_sim + 0.15 * v05_sim + 0.04 * mean_utmos - 0.6 * wer - 0.02 * no_eos_cnt
            row = {
                "label": label,
                "ckpt": ckpt_path,
                "cfg": float(cfg),
                "narr_wavlm_sim": round(narr_sim, 4),
                "v05_wavlm_sim": round(v05_sim, 4),
                "utmos": round(mean_utmos, 3),
                "wer_pct": round(wer * 100.0, 2),
                "no_eos": no_eos_cnt,
                "quiet_spikes": total_spikes,
                "composite": round(composite, 4),
            }
            print("  AUDIT:", json.dumps(row), flush=True)
            rows.append(row)

    # Pick winning fine-tuned checkpoint (exclude base_24l_step0)
    ft_rows = [r for r in rows if r["ckpt"] is not None]
    clean_rows = [r for r in ft_rows if r["wer_pct"] <= 4.0 and r["no_eos"] == 0 and r["utmos"] >= 3.9]
    pool = clean_rows if clean_rows else ft_rows
    winner = max(pool, key=lambda r: r["composite"])
    print("WINNING TEACHER:", json.dumps(winner), flush=True)
    vol.commit()
    return {
        "run_name": run_name,
        "rows": rows,
        "winner": winner,
        "elapsed_s": round(time.time() - t0, 1),
    }


@app.function(
    image=pocket_train_image,
    gpu="H100:4",
    cpu=16,
    memory=65536,
    timeout=7200,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def distill_student_100m(
    teacher_ckpt: str,
    run_name: str = "tgr_student_100m_v2",
    max_steps: int = 3500,
    lr: float = 1e-4,
    muon_lr: float = 1.8e-3,
    distill_cfg_coef: float = 2.5,
    max_voice_prompt_sec: float = 10.0,
    student_init_from: str = "hf://kyutai/pocket-tts/languages/english/model.safetensors@db04f0e653473e5c7333c69686ac92b7460b0c1d",
    warmup_steps: int = 200,
    ema_decay: float = 0.998,
    ckpt_freq: int = 1000,
    valid_freq: int = 500,
) -> dict:
    """Stage 2: Depth-distill fine-tuned 24L TGR teacher -> 6-layer 100M student (CFG baked in!)."""
    vol.reload()
    run_dir = VOL_ROOT / "pocket_runs" / run_name
    run_dir.mkdir(parents=True, exist_ok=True)

    cfg = {
        "model_config": "/opt/pocket-tts/pocket_tts/config/english.yaml",
        "start_from_pretrained": False,
        "distill_cfg_coef": float(distill_cfg_coef),
        "distill_teacher_config": "/opt/pocket-tts/pocket_tts/config/english_2026-09_24l.yaml",
        "distill_teacher_weights": teacher_ckpt,
        "distill_teacher_use_ema": True,
        "student_init_from": student_init_from,
        "init_from_use_ema": True,
        "data": {
            "train_jsonl": "/vol/pocket_data/train_aligned.jsonl",
            "valid_jsonl": "/vol/pocket_data/valid_aligned.jsonl",
            "max_duration_sec": 30.0,
            "max_voice_prompt_sec": float(max_voice_prompt_sec),
            "loader_procs": 2,
            "num_bucket_batches": 5,
            "precompute": True,
        },
        "flow": {"type": "lsd", "kwargs": {}},
        "text_dropout": 0.0,
        "voice_dropout": 0.0,
        "optim": {
            "type": "muon",
            "lr": float(lr),
            "muon_lr": float(muon_lr),
            "schedule": "cosine",
            "lr_min_ratio": 0.05,
            "warmup_steps": int(warmup_steps),
        },
        "run_dir": str(run_dir),
        "batch_size": 8,
        "grad_accum_steps": 2,  # 4 GPUs x 8 x 2 = 64 effective batch
        "max_steps": int(max_steps),
        "stats_ema_steps": 0,
        "ema_decay": float(ema_decay),
        "compile": False,
        "log_freq": 50,
        "valid_freq": int(valid_freq),
        "num_valid_batches": 2,
        "ckpt_freq": int(ckpt_freq),
        "num_ckpt_keep": 4,
        "sample_freq": 1000,
        "sample_cfg_coef": 1.0,
    }
    cfg_path = run_dir / "distill_config.yaml"
    cfg_path.write_text(yaml.safe_dump(cfg, sort_keys=False), encoding="utf-8")
    vol.commit()

    cmd = ["torchrun", "--nproc-per-node", "4", "-m", "training.train", str(cfg_path)]
    print("Launching Pocket TTS Stage 2 Depth Distillation (24L -> 6L 100M):", " ".join(cmd), flush=True)
    t0 = time.time()
    env = dict(os.environ, PYTHONPATH="/opt/pocket-tts")
    proc = subprocess.Popen(
        cmd, cwd="/opt/pocket-tts", env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1
    )
    assert proc.stdout is not None
    for line in proc.stdout:
        print(line, end="", flush=True)
        if "checkpoint" in line.lower() or "valid" in line.lower():
            try:
                vol.commit()
            except Exception:
                pass
    rc = proc.wait()
    vol.commit()
    if rc != 0:
        raise RuntimeError(f"Pocket TTS student distillation exited with code {rc}")
    ckpts = sorted(str(p) for p in run_dir.glob("checkpoint_*.pt"))
    return {
        "run_name": run_name,
        "teacher_ckpt": teacher_ckpt,
        "distill_cfg_coef": distill_cfg_coef,
        "max_steps": max_steps,
        "elapsed_s": round(time.time() - t0, 1),
        "checkpoints": ckpts,
        "safetensors": str(run_dir / "model.safetensors"),
    }


BASE_24L_WEIGHTS = (
    "hf://kyutai/pocket-tts/languages/english_2026-09_24l/model.safetensors"
    "@983151f13aaeab1b13c1e5e3c2c383d49a9edf3f"
)


def _patch_refl_with_speaker_sim():
    """Patch /opt/pocket-tts/training/refl.py in-container to support differentiable WavLM-SV speaker reward."""
    refl_path = Path("/opt/pocket-tts/training/refl.py")
    code = refl_path.read_text(encoding="utf-8")
    if "REFL_SPK_WEIGHT" in code:
        return
    # Add os import and WavLM-SV differentiable speaker reward guarded by REFL_SPK_WEIGHT env var
    patched = '''"""Reward fine-tuning (ReFL / DRaFT style) with differentiable UTMOS + CTC + WavLM-SV speaker sim."""

import os
import random
import re
from collections.abc import Callable
from functools import partial
from pathlib import Path

import torch
import torch.nn.functional as F

from pocket_tts.models.mimi import MimiModel, build_mimi
from pocket_tts.modules.stateful_module import init_states
from pocket_tts.utils.config import load_config
from pocket_tts.utils.utils import download_if_necessary
from pocket_tts.utils.weights_loading import get_mimi_state_dict
from training.args import ReflArgs
from training.eval.librispeech import MIN_FRAMES
from training.modules.model import TrainableTTS
from training.modules.utils import disable_grad, stamp_state_names

UNSCORABLE = re.compile(r"[\\d@/_#%$&+=*<>\\\\|~^]")


class Rewards:
    """The frozen scorers (UTMOS, Wav2Vec2 CTC, optional WavLM-SV), and the Mimi decoder."""

    def __init__(self, ra: ReflArgs, device: torch.device, mimi: MimiModel):
        import torchaudio
        from transformers import Wav2Vec2CTCTokenizer, Wav2Vec2ForCTC, WavLMForXVector
        from utmos_pytorch import UTMOSScoreTorch

        self.mimi = mimi
        if ra.reward_decoder:
            config = load_config(Path(ra.reward_decoder))
            weights = config.mimi.weights_path or config.weights_path
            assert weights, f"{ra.reward_decoder} names no Mimi weights"
            self.mimi = build_mimi(config.mimi)
            self.mimi.load_state_dict(get_mimi_state_dict(download_if_necessary(weights)))
            self.mimi.to(device).eval()
            stamp_state_names(self.mimi)
            disable_grad(self.mimi)
        self.resample = partial(
            torchaudio.functional.resample, orig_freq=self.mimi.sample_rate, new_freq=16000
        )
        self.utmos = UTMOSScoreTorch(device=str(device)).model
        self.ctc = Wav2Vec2ForCTC.from_pretrained(ra.ctc_model).to(device).eval()
        disable_grad(self.utmos)
        disable_grad(self.ctc)
        for m in self.utmos.modules():
            if isinstance(m, torch.nn.LSTM):
                m.train()
        self.vocab = Wav2Vec2CTCTokenizer.from_pretrained(ra.ctc_model).get_vocab()
        self.blank = self.ctc.config.pad_token_id
        self.spk_weight = float(os.environ.get("REFL_SPK_WEIGHT", "0.0"))
        self.spk = None
        if self.spk_weight > 0.0:
            self.spk = WavLMForXVector.from_pretrained("microsoft/wavlm-base-plus-sv").to(device).eval()
            disable_grad(self.spk)

    def utmos_score(self, wav16: torch.Tensor) -> torch.Tensor:
        x = wav16[None, None]
        one = torch.ones(1, dtype=torch.int, device=x.device)
        return self.utmos(x, domains=0 * one, judge_id=288 * one).mean() * 2 + 3

    def spk_embed(self, wav16: torch.Tensor) -> torch.Tensor:
        assert self.spk is not None
        x = (wav16 - wav16.mean()) / torch.sqrt(wav16.var() + 1e-7)
        emb = self.spk(input_values=x[None]).embeddings[0]
        return F.normalize(emb, dim=-1)

    def ctc_targets(self, text: str) -> list[int] | None:
        if UNSCORABLE.search(text):
            return None
        t = re.sub(r"[^A-Z\x27]+", " ", text.upper().replace("\\u2019", "\x27")).strip()
        return [self.vocab["|" if c == " " else c] for c in t] or None

    def ctc_loss(self, wav16: torch.Tensor, tgt: list[int]) -> torch.Tensor:
        x = (wav16 - wav16.mean()) / torch.sqrt(wav16.var() + 1e-7)
        logp = self.ctc(x[None]).logits.float().log_softmax(-1)[0]
        return F.ctc_loss(
            logp[:, None],
            torch.tensor(tgt, device=logp.device)[None],
            torch.tensor([logp.shape[0]]),
            torch.tensor([len(tgt)]),
            blank=self.blank,
            reduction="sum",
            zero_infinity=True,
        ) / len(tgt)


def refl_loss(
    model: TrainableTTS,
    decode_text: Callable[[list[int]], str],
    text_tokens: list[torch.Tensor],
    voice: torch.Tensor,
    num_voice_prompt_frames: torch.Tensor,
    mask: torch.Tensor,
    rewards: Rewards,
    ra: ReflArgs,
) -> tuple[torch.Tensor | None, dict[str, torch.Tensor]]:
    fl, mimi = model.flow_lm, rewards.mimi
    device = voice.device
    targets = [rewards.ctc_targets(decode_text(t.tolist())) for t in text_tokens]
    scorable = [(b, t) for b, t in enumerate(targets) if t is not None][: ra.rows]
    rows = [b for b, _ in scorable]
    stats = {"refl_rows": torch.tensor(float(len(rows)))}
    if not rows:
        return None, stats
    R = len(rows)
    toks = [text_tokens[b] for b in rows]
    voice, nvf = voice[rows], num_voice_prompt_frames[rows]
    max_frames = int(ra.max_sec * mimi.frame_rate)
    noises: list[torch.Tensor] = []
    outs = model.generate(
        toks,
        [voice[b, : int(nvf[b])] for b in range(R)],
        max_frames=max_frames,
        temp=ra.temp,
        noises=noises,
    )
    lens = [o.shape[0] for o in outs]
    ok = [MIN_FRAMES <= n < max_frames for n in lens]
    gen = torch.tensor(lens, device=device, dtype=torch.float)
    stats["refl_ok"] = torch.tensor(sum(ok) / R)
    stats["refl_len_ratio"] = (gen / mask[rows].sum(1)).mean()
    if not any(ok):
        return None, stats

    T = max(lens)
    lat = torch.stack([F.pad(o, (0, 0, 0, T - o.shape[0])) for o in outs])
    norm = (lat - fl.emb_mean) / fl.emb_std
    noise = torch.stack(noises[:T], dim=1)
    lens_t = torch.tensor(lens, device=device)
    valid = torch.arange(T, device=device)[None, :] < lens_t[:, None]
    z = model.backbone_z(fl, norm, toks, voice, nvf, cfg_dropout=False)
    x = model.flow.decode(partial(fl.flow_net, z.float()), noise.float(), 1)
    stats["refl_parity"] = (x.detach() - norm)[valid].abs().max()
    last = norm[torch.arange(R, device=device), (lens_t - 1).clamp(min=0)]
    x = torch.where(valid[..., None], x, last[:, None])
    ratio = round(mimi.encoder_frame_rate / mimi.frame_rate)
    state = init_states(mimi, R, (T + MIN_FRAMES) * ratio)
    audio = mimi.decode_from_latent(x * fl.emb_std + fl.emb_mean, state)[:, 0]

    moses, ctcs, spks = [], [], []
    for b in range(R):
        if not ok[b]:
            continue
        w16 = rewards.resample(
            audio[b, random.randint(0, ra.max_shift) : lens[b] * mimi.frame_size]
        )
        with torch.set_grad_enabled(ra.utmos_weight > 0):
            moses.append(rewards.utmos_score(w16))
        with torch.set_grad_enabled(ra.ctc_weight > 0):
            ctcs.append(rewards.ctc_loss(w16, scorable[b][1]))
        if rewards.spk_weight > 0.0 and rewards.spk is not None:
            v_len = int(nvf[b])
            with torch.no_grad():
                v_state = init_states(mimi, 1, (v_len + MIN_FRAMES) * ratio)
                v_audio = mimi.decode_from_latent(voice[b : b + 1, :v_len].float(), v_state)[0, 0]
                v_w16 = rewards.resample(v_audio[: v_len * mimi.frame_size])
                ref_emb = rewards.spk_embed(v_w16).detach()
            gen_emb = rewards.spk_embed(w16)
            spks.append((gen_emb * ref_emb).sum())

    mos, ctc = torch.stack(moses).mean(), torch.stack(ctcs).mean()
    stats["refl_utmos"], stats["refl_ctc"] = mos.detach(), ctc.detach()
    total_reward_loss = ra.ctc_weight * ctc - ra.utmos_weight * mos
    if spks:
        spk = torch.stack(spks).mean()
        stats["refl_spk"] = spk.detach()
        total_reward_loss = total_reward_loss - rewards.spk_weight * spk
    return total_reward_loss, stats
'''
    refl_path.write_text(patched, encoding="utf-8")
    print("Patched /opt/pocket-tts/training/refl.py with differentiable WavLM-SV speaker reward.", flush=True)


@app.function(
    image=pocket_train_image,
    gpu="H100:4",
    cpu=16,
    memory=65536,
    timeout=7200,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def refl_polish_student(
    teacher_ckpt: str,
    student_ckpt: str,
    run_name: str = "tgr_student_100m_v2_refl",
    distill_cfg_coef: float = 2.5,
    max_steps: int = 350,
    lr: float = 1.5e-5,
    muon_lr: float = 2.5e-4,
    utmos_weight: float = 0.02,
    ctc_weight: float = 0.05,
    spk_weight: float = 0.0,
    rows_per_gpu: int = 2,
    max_voice_prompt_sec: float = 10.0,
) -> dict:
    """Stage 2.5: Differentiable UTMOS + Wav2Vec2 CTC (+ optional WavLM-SV speaker sim) ReFL polish."""
    vol.reload()
    run_dir = VOL_ROOT / "pocket_runs" / run_name
    run_dir.mkdir(parents=True, exist_ok=True)

    if spk_weight > 0.0:
        _patch_refl_with_speaker_sim()

    # Pre-warm UTMOS + Wav2Vec2 CTC (+ WavLM-SV) cache once in parent process so 4 torchrun ranks don't race downloads
    print(f"Pre-warming ReFL scorers (utmos={utmos_weight}, ctc={ctc_weight}, spk={spk_weight}) ...", flush=True)
    from transformers import Wav2Vec2CTCTokenizer, Wav2Vec2ForCTC, WavLMForXVector
    from utmos_pytorch import UTMOSScoreTorch

    ctc_id = "facebook/wav2vec2-large-960h-lv60-self"
    _ = UTMOSScoreTorch(device="cpu")
    _ = Wav2Vec2CTCTokenizer.from_pretrained(ctc_id)
    _ = Wav2Vec2ForCTC.from_pretrained(ctc_id)
    if spk_weight > 0.0:
        _ = WavLMForXVector.from_pretrained("microsoft/wavlm-base-plus-sv")

    cfg = {
        "model_config": "/opt/pocket-tts/pocket_tts/config/english.yaml",
        "start_from_pretrained": False,
        "distill_cfg_coef": float(distill_cfg_coef),
        "distill_teacher_config": "/opt/pocket-tts/pocket_tts/config/english_2026-09_24l.yaml",
        "distill_teacher_weights": teacher_ckpt,
        "distill_teacher_use_ema": True,
        "student_init_from": student_ckpt,
        "init_from_use_ema": True,
        "data": {
            "train_jsonl": "/vol/pocket_data/train_aligned.jsonl",
            "valid_jsonl": "/vol/pocket_data/valid_aligned.jsonl",
            "max_duration_sec": 25.0,
            "max_voice_prompt_sec": float(max_voice_prompt_sec),
            "loader_procs": 2,
            "num_bucket_batches": 5,
            "precompute": True,
        },
        "flow": {"type": "lsd", "kwargs": {}},
        "text_dropout": 0.0,
        "voice_dropout": 0.0,
        "refl": {
            "enabled": True,
            "rows": int(rows_per_gpu),
            "temp": 0.3,
            "max_sec": 15.0,
            "utmos_weight": float(utmos_weight),
            "ctc_weight": float(ctc_weight),
            "ctc_model": ctc_id,
            "max_shift": 480,
        },
        "optim": {
            "type": "muon",
            "lr": float(lr),
            "muon_lr": float(muon_lr),
            "schedule": "cosine",
            "lr_min_ratio": 0.1,
            "warmup_steps": 25,
        },
        "run_dir": str(run_dir),
        "batch_size": 8,
        "grad_accum_steps": 2,
        "max_steps": int(max_steps),
        "stats_ema_steps": 0,
        "ema_decay": 0.99,
        "compile": False,
        "log_freq": 10,
        "valid_freq": max(1, int(max_steps) // 2),
        "num_valid_batches": 2,
        "ckpt_freq": max(1, int(max_steps) // 2),
        "num_ckpt_keep": 3,
        "sample_freq": int(max_steps),
        "sample_cfg_coef": 1.0,
    }
    cfg_path = run_dir / "refl_config.yaml"
    cfg_path.write_text(yaml.safe_dump(cfg, sort_keys=False), encoding="utf-8")
    vol.commit()

    cmd = ["torchrun", "--nproc-per-node", "4", "-m", "training.train", str(cfg_path)]
    print("Launching Pocket TTS Stage 2.5 ReFL Polish (4x H100):", " ".join(cmd), flush=True)
    t0 = time.time()
    env = dict(os.environ, PYTHONPATH="/opt/pocket-tts", REFL_SPK_WEIGHT=str(spk_weight))
    proc = subprocess.Popen(
        cmd, cwd="/opt/pocket-tts", env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1
    )
    assert proc.stdout is not None
    for line in proc.stdout:
        print(line, end="", flush=True)
        if "checkpoint" in line.lower() or "valid" in line.lower():
            try:
                vol.commit()
            except Exception:
                pass
    rc = proc.wait()
    vol.commit()
    if rc != 0:
        raise RuntimeError(f"Pocket TTS ReFL polish exited with code {rc}")
    return {
        "run_name": run_name,
        "student_ckpt": student_ckpt,
        "spk_weight": spk_weight,
        "utmos_weight": utmos_weight,
        "ctc_weight": ctc_weight,
        "max_steps": max_steps,
        "elapsed_s": round(time.time() - t0, 1),
        "safetensors": str(run_dir / "model.safetensors"),
    }


@app.function(
    image=pocket_train_image,
    cpu=4,
    memory=16384,
    timeout=1800,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def eval_pocket_student(
    checkpoint_path: str = "/vol/pocket_runs/tgr_student_100m_v2/model.safetensors",
    tag: str = "tgr_student_100m_v2",
    eos_threshold: float = -2.0,
    frames_after_eos: int = 1,
    sampler_decode_steps: int = 1,
    teacher_force_previous_chunk: bool = True,
    temp: float = 0.3,
    export_states: bool = True,
) -> dict:
    """Stage 3: CPU audition + streaming TTFA/RTF + export 0ms .safetensors KV voice states."""
    import numpy as np
    import soundfile as sf
    from pocket_tts import TTSModel, export_model_state

    vol.reload()
    t0 = time.time()
    out_dir = VOL_ROOT / "pocket_evals" / tag
    states_dir = out_dir / "voice_states"
    states_dir.mkdir(parents=True, exist_ok=True)

    print(
        f"Loading {tag} from {checkpoint_path} on CPU "
        f"(eos={eos_threshold}, fae={frames_after_eos}, steps={sampler_decode_steps}, tf_prev={teacher_force_previous_chunk}) ...",
        flush=True,
    )
    base_cfg = yaml.safe_load(Path("/opt/pocket-tts/pocket_tts/config/english.yaml").read_text(encoding="utf-8"))
    base_cfg["default_temperature"] = float(temp)
    base_cfg["default_eos_threshold"] = float(eos_threshold)
    base_cfg["model_recommended_frames_after_eos"] = int(frames_after_eos)
    cfg_out = out_dir / f"{tag}.yaml"
    if str(checkpoint_path).endswith(".pt"):
        cfg_out.write_text(yaml.safe_dump(base_cfg, sort_keys=False), encoding="utf-8")
        tts = TTSModel.load_model(
            config=str(cfg_out),
            checkpoint=str(checkpoint_path),
            temp=float(temp),
            sampler_decode_steps=int(sampler_decode_steps),
            eos_threshold=float(eos_threshold),
        )
    else:
        base_cfg["weights_path"] = str(checkpoint_path)
        base_cfg["weights_path_without_voice_cloning"] = str(checkpoint_path)
        cfg_out.write_text(yaml.safe_dump(base_cfg, sort_keys=False), encoding="utf-8")
        tts = TTSModel.load_model(
            config=str(cfg_out),
            temp=float(temp),
            sampler_decode_steps=int(sampler_decode_steps),
            eos_threshold=float(eos_threshold),
        )
    sr = int(tts.sample_rate)

    anchors_to_export = [
        ("master_narrator", VOL_ROOT / "dataset" / "anchors" / "master_anchor.wav"),
        *[(f"voice_{i:02d}", VOL_ROOT / "characters" / "samples" / f"voice_{i:02d}" / f"voice_{i:02d}_anchor.wav") for i in range(1, 8)],
    ]
    exported_states = {}
    for vid, ap in anchors_to_export:
        if not ap.is_file():
            continue
        sp = states_dir / f"{vid}.safetensors"
        if export_states or not sp.is_file():
            st = tts.get_state_for_audio_prompt(str(ap))
            export_model_state(st, str(sp))
            print(f"  Exported KV voice state: {sp}", flush=True)
        exported_states[vid] = str(sp)

    results = []
    for name, (voice_key, chunks) in EVAL_PASSAGES.items():
        vstate = tts.get_state_for_audio_prompt(exported_states[voice_key])
        gt0 = time.time()
        first_chunk_ms = None
        wavs = []
        for ci, txt in enumerate(chunks):
            c_t0 = time.time()
            if ci == 0 and hasattr(tts, "generate_audio_stream"):
                stream_parts = []
                for part in tts.generate_audio_stream(
                    vstate,
                    txt,
                    frames_after_eos=int(frames_after_eos),
                    teacher_force_previous_chunk=bool(teacher_force_previous_chunk),
                ):
                    if first_chunk_ms is None:
                        first_chunk_ms = round((time.time() - c_t0) * 1000.0, 1)
                    stream_parts.append(part.detach().cpu().numpy())
                a_np = np.concatenate(stream_parts)
            else:
                a_np = (
                    tts.generate_audio(
                        vstate,
                        txt,
                        frames_after_eos=int(frames_after_eos),
                        teacher_force_previous_chunk=bool(teacher_force_previous_chunk),
                    )
                    .detach()
                    .cpu()
                    .numpy()
                )
            a_np = _apply_tail_fade(a_np, sr=sr, fade_ms=12.0)
            wavs.append(_normalize_lufs(a_np, sr=sr))
        pause = np.zeros(int(0.32 * sr), dtype=np.float32)
        stitched = np.concatenate([x for w in wavs for x in (w, pause)][:-1]) if len(wavs) > 1 else wavs[0]
        out_p = out_dir / f"{tag}__{name}.wav"
        sf.write(str(out_p), stitched, sr, subtype="PCM_16")
        gen_s = time.time() - gt0
        aud_s = len(stitched) / float(sr)
        spk = _quiet_spike_stats(stitched, sr)
        info = {
            "tag": tag,
            "passage": name,
            "sample_rate": sr,
            "audio_s": round(aud_s, 1),
            "gen_s": round(gen_s, 1),
            "rt_speed": round(aud_s / max(0.01, gen_s), 2),
            "ttfa_ms_cloud_cpu": first_chunk_ms,
            **spk,
            "vol_wav": str(out_p),
        }
        print(f"  DONE {info}", flush=True)
        results.append(info)

    vol.commit()
    return {
        "tag": tag,
        "checkpoint": checkpoint_path,
        "eos_threshold": eos_threshold,
        "frames_after_eos": frames_after_eos,
        "sampler_decode_steps": sampler_decode_steps,
        "teacher_force_previous_chunk": teacher_force_previous_chunk,
        "exported_states": exported_states,
        "results": results,
        "elapsed_s": round(time.time() - t0, 1),
    }


@app.function(
    image=pocket_train_image,
    gpu=["H100", "L40S", "A100-80GB", "H200", "B200"],
    cpu=8,
    memory=32768,
    timeout=1800,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def score_eval_comparison(entries: list[dict]) -> list[dict]:
    """Score arbitrary WAVs side-by-side on WavLM-SV speaker sim, UTMOS, Whisper WER, and tail spikes."""
    import jiwer
    import soundfile as sf
    import torch

    vol.reload()
    device = torch.device("cuda")
    resample_16k, embed_wav, score_utmos, transcribe_long, norm = _load_scorers(device)

    anchor_paths = {
        "master_narrator": VOL_ROOT / "dataset" / "anchors" / "master_anchor.wav",
        "voice_05": VOL_ROOT / "characters" / "samples" / "voice_05" / "voice_05_anchor.wav",
    }
    anchor_embs = {}
    for k, p in anchor_paths.items():
        w, sr = sf.read(str(p), dtype="float32")
        if w.ndim > 1:
            w = w.mean(axis=1)
        anchor_embs[k] = embed_wav(resample_16k(w, sr))

    ref_texts = {k: norm(" ".join(chunks)) for k, (_, chunks) in EVAL_PASSAGES.items()}
    voice_for_passage = {k: vk for k, (vk, _) in EVAL_PASSAGES.items()}

    scored = []
    for e in entries:
        p = Path(e["vol_wav"])
        if not p.is_file():
            continue
        w, sr = sf.read(str(p), dtype="float32")
        if w.ndim > 1:
            w = w.mean(axis=1)
        w16 = resample_16k(w, sr)
        vk = voice_for_passage[e["passage"]]
        sim = float(torch.dot(embed_wav(w16), anchor_embs[vk]).item())
        utmos = score_utmos(w16)
        hyp = norm(transcribe_long(w16))
        wer = float(jiwer.wer(ref_texts[e["passage"]], hyp))
        spk = _quiet_spike_stats(w, sr)
        row = {
            "model": e["model"],
            "passage": e["passage"],
            "wavlm_sim": round(sim, 4),
            "utmos": round(utmos, 3),
            "wer_pct": round(wer * 100.0, 2),
            "quiet_spikes": spk["quiet_spikes"],
            "spikes_per_min": spk["quiet_spikes_per_min"],
            "vol_wav": str(p),
        }
        print("  SCORED:", json.dumps(row), flush=True)
        scored.append(row)
    return scored


@app.function(
    image=pocket_train_image,
    gpu="H100:4",
    cpu=16,
    memory=65536,
    timeout=7200,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def finetune_direct_6l(
    run_name: str = "tgr_direct_6l_frozenhead",
    max_steps: int = 2500,
    lr: float = 4e-5,
    muon_lr: float = 8e-4,
    freeze_head: bool = True,
    distill_prob: float = 1.0,
    max_voice_prompt_sec: float = 10.0,
    eos_loss_weight: float = 0.2,
    warmup_steps: int = 150,
    ema_decay: float = 0.997,
) -> dict:
    """Direct supervised fine-tune of Kyutai's 6L 100M student on REAL TGR Mimi latents (cfg=1.0, NO z_null cancellation!)."""
    vol.reload()
    run_dir = VOL_ROOT / "pocket_runs" / run_name
    run_dir.mkdir(parents=True, exist_ok=True)

    cfg = {
        "model_config": "/opt/pocket-tts/pocket_tts/config/english.yaml",
        "start_from_pretrained": True,
        "freeze_head": bool(freeze_head),
        "data": {
            "train_jsonl": "/vol/pocket_data/train_aligned.jsonl",
            "valid_jsonl": "/vol/pocket_data/valid_aligned.jsonl",
            "max_duration_sec": 30.0,
            "max_voice_prompt_sec": float(max_voice_prompt_sec),
            "loader_procs": 2,
            "num_bucket_batches": 5,
            "precompute": True,
        },
        "flow": {"type": "lsd", "kwargs": {"distill_prob": float(distill_prob)}},
        "flow_batch_multiplier": 4,
        "eos_loss_weight": float(eos_loss_weight),
        # NO CFG dropout: train at the exact cfg=1.0 operating point used at inference!
        "text_dropout": 0.0,
        "voice_dropout": 0.0,
        "optim": {
            "type": "muon",
            "lr": float(lr),
            "muon_lr": float(muon_lr),
            "schedule": "cosine",
            "lr_min_ratio": 0.05,
            "warmup_steps": int(warmup_steps),
        },
        "run_dir": str(run_dir),
        "batch_size": 8,
        "grad_accum_steps": 2,  # 4 GPUs x 8 x 2 = 64 effective batch
        "max_steps": int(max_steps),
        "stats_ema_steps": 0,
        "ema_decay": float(ema_decay),
        "compile": False,
        "log_freq": 50,
        "valid_freq": 500,
        "num_valid_batches": 2,
        "ckpt_freq": 500,
        "num_ckpt_keep": 5,
        "sample_freq": 1000,
        "sample_cfg_coef": 1.0,
    }
    cfg_path = run_dir / "train_config.yaml"
    cfg_path.write_text(yaml.safe_dump(cfg, sort_keys=False), encoding="utf-8")
    vol.commit()

    cmd = ["torchrun", "--nproc-per-node", "4", "-m", "training.train", str(cfg_path)]
    print(f"Launching Direct 6L 100M TGR Fine-Tune ({run_name}, freeze_head={freeze_head}, dp={distill_prob}):", " ".join(cmd), flush=True)
    t0 = time.time()
    env = dict(os.environ, PYTHONPATH="/opt/pocket-tts")
    proc = subprocess.Popen(
        cmd, cwd="/opt/pocket-tts", env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1
    )
    assert proc.stdout is not None
    for line in proc.stdout:
        print(line, end="", flush=True)
        if "checkpoint" in line.lower() or "valid" in line.lower():
            try:
                vol.commit()
            except Exception:
                pass
    rc = proc.wait()
    vol.commit()
    if rc != 0:
        raise RuntimeError(f"Direct 6L fine-tune ({run_name}) exited with code {rc}")
    ckpts = sorted(str(p) for p in run_dir.glob("checkpoint_*.pt"))
    return {
        "run_name": run_name,
        "freeze_head": freeze_head,
        "distill_prob": distill_prob,
        "max_steps": max_steps,
        "elapsed_s": round(time.time() - t0, 1),
        "checkpoints": ckpts,
        "safetensors": str(run_dir / "model.safetensors"),
    }


@app.function(
    image=pocket_train_image,
    gpu=["H100", "L40S", "A100-80GB", "H200", "B200"],
    cpu=8,
    memory=32768,
    timeout=1800,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def diagnose_mimi_and_cfg1() -> dict:
    """Measure (1) frozen 24 kHz Mimi codec ceiling on real TGR audio, and (2) V2 24L teacher at cfg=1.0."""
    import sys

    sys.path.insert(0, "/opt/pocket-tts")
    import jiwer
    import numpy as np
    import soundfile as sf
    import torch
    from pocket_tts.data.audio import audio_read
    from pocket_tts.data.audio_utils import convert_audio, end_on_pause
    from pocket_tts.modules.stateful_module import init_states
    from training.args import TrainArgs
    from training.modules.builders import _load_flow_lm_state, build_models

    vol.reload()
    device = torch.device("cuda")
    out_dir = VOL_ROOT / "pocket_evals" / "mimi_and_cfg1_diag"
    out_dir.mkdir(parents=True, exist_ok=True)

    resample_16k, embed_wav, score_utmos, transcribe_long, norm = _load_scorers(device)

    t_args = TrainArgs(
        model_config="/opt/pocket-tts/pocket_tts/config/english_2026-09_24l.yaml",
        start_from_pretrained=True,
    )
    model, mimi, _ = build_models(t_args)
    model.to(device).eval()
    mimi.to(device).eval()

    # 1) Mimi codec round-trip on REAL TGR master_anchor.wav
    anchor_p = VOL_ROOT / "dataset" / "anchors" / "master_anchor.wav"
    wav_raw, sr_raw = audio_read(anchor_p)
    wav_24k = convert_audio(wav_raw, sr_raw, 24000, 1)
    with torch.no_grad():
        lat = mimi.encode_to_latent(wav_24k.unsqueeze(0).to(device))
        ratio = round(mimi.encoder_frame_rate / mimi.frame_rate)
        ms = init_states(mimi, 1, (lat.shape[1] + 6) * ratio)
        rt_wav = mimi.decode_from_latent(lat, ms)[0, 0].cpu().numpy()
    rt_path = out_dir / "mimi_roundtrip__master_anchor.wav"
    sf.write(str(rt_path), _normalize_lufs(rt_wav, 24000), 24000, subtype="PCM_16")

    orig_np, orig_sr = sf.read(str(anchor_p), dtype="float32")
    if orig_np.ndim > 1:
        orig_np = orig_np.mean(axis=1)
    orig_16 = resample_16k(orig_np, orig_sr)
    rt_16 = resample_16k(rt_wav, 24000)
    orig_emb = embed_wav(orig_16)
    rt_emb = embed_wav(rt_16)
    mimi_diag = {
        "mimi_roundtrip_wavlm_sim": round(float(torch.dot(orig_emb, rt_emb).item()), 4),
        "orig_utmos": round(score_utmos(orig_16), 3),
        "mimi_roundtrip_utmos": round(score_utmos(rt_16), 3),
        "vol_wav": str(rt_path),
    }
    print("MIMI ROUNDTRIP:", json.dumps(mimi_diag), flush=True)

    # 2) Test tgr_teacher_24l_v2 at cfg=1.0 (NO CFG cancellation!) on RI opening chunk 1
    anchor_lat = mimi.encode_to_latent(end_on_pause(wav_24k, 24000).unsqueeze(0).to(device))[0]
    tokenize = model.flow_lm.conditioner.tokenizer.encode
    probe_toks = [torch.tensor(tokenize(txt), dtype=torch.long) for vk, txt in AUDIT_PROBES if vk == "master_narrator"]
    probe_refs = [txt for vk, txt in AUDIT_PROBES if vk == "master_narrator"]

    cfg1_rows = []
    for label, ckpt in [
        ("base_24l_cfg1", None),
        ("v2_24l_step1000_cfg1", "/vol/pocket_runs/tgr_teacher_24l_v2/checkpoint_00001000.pt"),
        ("v2_24l_step2000_cfg1", "/vol/pocket_runs/tgr_teacher_24l_v2/checkpoint_00002000.pt"),
        ("v2_24l_step3000_cfg1", "/vol/pocket_runs/tgr_teacher_24l_v2/checkpoint_00003000.pt"),
    ]:
        if ckpt is not None and Path(ckpt).is_file():
            model.flow_lm.load_state_dict(_load_flow_lm_state(ckpt, use_ema=True), strict=True)
        elif ckpt is not None:
            continue
        torch.manual_seed(42)
        with torch.no_grad():
            outs = model.generate(
                probe_toks,
                [anchor_lat] * len(probe_toks),
                max_frames=250,
                temp=0.3,
                n_steps=2,
                cfg_coef=1.0,
                eos_threshold=-1.0,
                eos_countdown=1,
            )
        sims, utmos_l, refs, hyps = [], [], [], []
        stitched = []
        for ref_txt, lo in zip(probe_refs, outs):
            if lo.shape[0] < 3:
                continue
            with torch.no_grad():
                ms = init_states(mimi, 1, (lo.shape[0] + 6) * ratio)
                w = mimi.decode_from_latent(lo[None].to(device), ms)[0, 0].cpu().numpy()
            w = _apply_tail_fade(w, 24000, 12.0)
            stitched.append(_normalize_lufs(w, 24000))
            w16 = resample_16k(w, 24000)
            sims.append(float(torch.dot(embed_wav(w16), orig_emb).item()))
            utmos_l.append(score_utmos(w16))
            refs.append(norm(ref_txt))
            hyps.append(norm(transcribe_long(w16)))
        wp = out_dir / f"{label}__probes.wav"
        if stitched:
            pause = np.zeros(int(0.32 * 24000), dtype=np.float32)
            sf.write(str(wp), np.concatenate([x for s in stitched for x in (s, pause)][:-1]), 24000, subtype="PCM_16")
        row = {
            "label": label,
            "wavlm_sim": round(float(np.mean(sims)), 4),
            "utmos": round(float(np.mean(utmos_l)), 3),
            "wer_pct": round(float(jiwer.wer(refs, hyps)) * 100.0, 2),
            "vol_wav": str(wp),
        }
        print("CFG1 TEACHER:", json.dumps(row), flush=True)
        cfg1_rows.append(row)

    vol.commit()
    return {"mimi": mimi_diag, "cfg1_teachers": cfg1_rows}


@app.function(
    image=pocket_train_image,
    cpu=4,
    memory=8192,
    timeout=1200,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def push_pocket_to_hf(
    model_safetensors: str,
    states_dir: str,
    yaml_path: str = "",
    repo_id: str = "macklinrw/pocket-tts-tgr-100m",
    private: bool = True,
) -> dict:
    from huggingface_hub import HfApi

    vol.reload()
    api = HfApi(token=os.environ["HF_TOKEN"])
    api.create_repo(repo_id=repo_id, repo_type="model", private=private, exist_ok=True)
    api.upload_file(
        path_or_fileobj=model_safetensors,
        path_in_repo="model.safetensors",
        repo_id=repo_id,
        repo_type="model",
    )
    if yaml_path and Path(yaml_path).is_file():
        cfg = yaml.safe_load(Path(yaml_path).read_text(encoding="utf-8"))
        cfg["weights_path"] = f"hf://{repo_id}/model.safetensors"
        cfg["weights_path_without_voice_cloning"] = f"hf://{repo_id}/model.safetensors"
        tmp_yaml = Path("/tmp/pocket_config.yaml")
        tmp_yaml.write_text(yaml.safe_dump(cfg, sort_keys=False), encoding="utf-8")
        api.upload_file(
            path_or_fileobj=str(tmp_yaml),
            path_in_repo="config.yaml",
            repo_id=repo_id,
            repo_type="model",
        )
    if Path(states_dir).is_dir():
        api.upload_folder(
            folder_path=states_dir,
            path_in_repo="voice_states",
            repo_id=repo_id,
            repo_type="model",
        )
    return {"url": f"https://huggingface.co/{repo_id}"}


@app.local_entrypoint()
def main(
    stage: str = "v2",
    teacher_steps: int = 3000,
    student_steps: int = 3500,
    refl_steps: int = 350,
    teacher_run: str = "tgr_teacher_24l_v2",
    student_run: str = "tgr_student_100m_v2",
    repo_id: str = "macklinrw/pocket-tts-tgr-100m",
):
    out_dir = SCRIPT_DIR / "out"
    out_dir.mkdir(parents=True, exist_ok=True)

    if stage in ("prepare", "all"):
        r0 = prepare_aligned_data.remote(include_pairs=True)
        (out_dir / "pocket_stage0_prepare.json").write_text(json.dumps(r0, indent=2))
        print("Stage 0:", json.dumps(r0, indent=2), flush=True)

    teacher_ckpt = f"/vol/pocket_runs/{teacher_run}/checkpoint_{teacher_steps:08d}.pt"
    winning_cfg = 2.5

    if stage in ("finetune-teacher", "all", "v2"):
        r1 = finetune_teacher_24l.remote(
            run_name=teacher_run,
            max_steps=teacher_steps,
            freeze_head=True,
            max_voice_prompt_sec=10.0,
            eos_loss_weight=0.2,
            lr=3e-5,
            muon_lr=6e-4,
            ema_decay=0.997,
        )
        (out_dir / f"pocket_stage1_{teacher_run}.json").write_text(json.dumps(r1, indent=2))
        print("Stage 1:", json.dumps(r1, indent=2), flush=True)

    if stage in ("audit-teacher", "v2"):
        r15 = audit_teacher_checkpoints.remote(
            run_name=teacher_run,
            steps_to_check=[1000, 1500, 2000, 2500, 3000],
            cfg_values=[2.0, 2.5],
        )
        (out_dir / f"pocket_audit_{teacher_run}.json").write_text(json.dumps(r15, indent=2))
        print("Stage 1.5 Audit:", json.dumps(r15, indent=2), flush=True)
        teacher_ckpt = r15["winner"]["ckpt"]
        winning_cfg = float(r15["winner"]["cfg"])

    student_ckpt = f"/vol/pocket_runs/{student_run}/checkpoint_{student_steps:08d}.pt"
    if stage in ("distill-student", "all", "v2"):
        r2 = distill_student_100m.remote(
            teacher_ckpt=teacher_ckpt,
            run_name=student_run,
            max_steps=student_steps,
            distill_cfg_coef=winning_cfg,
            max_voice_prompt_sec=10.0,
        )
        (out_dir / f"pocket_stage2_{student_run}.json").write_text(json.dumps(r2, indent=2))
        print("Stage 2:", json.dumps(r2, indent=2), flush=True)
        if r2.get("checkpoints"):
            student_ckpt = r2["checkpoints"][-1]

    refl_run = f"{student_run}_refl"
    if stage in ("refl", "v2"):
        r25 = refl_polish_student.remote(
            teacher_ckpt=teacher_ckpt,
            student_ckpt=student_ckpt,
            run_name=refl_run,
            distill_cfg_coef=winning_cfg,
            max_steps=refl_steps,
            max_voice_prompt_sec=10.0,
        )
        (out_dir / f"pocket_stage25_{refl_run}.json").write_text(json.dumps(r25, indent=2))
        print("Stage 2.5 ReFL:", json.dumps(r25, indent=2), flush=True)

    if stage in ("eval", "all", "v2"):
        # Evaluate V2 distilled (1-step & 2-step) and V2+ReFL (1-step & 2-step) on CPU
        eval_jobs = [
            (f"/vol/pocket_runs/{student_run}/model.safetensors", f"{student_run}_s1", 1, True),
            (f"/vol/pocket_runs/{student_run}/model.safetensors", f"{student_run}_s2", 2, False),
        ]
        if stage == "v2":
            eval_jobs.extend([
                (f"/vol/pocket_runs/{refl_run}/model.safetensors", f"{refl_run}_s1", 1, True),
                (f"/vol/pocket_runs/{refl_run}/model.safetensors", f"{refl_run}_s2", 2, False),
            ])
        # Run all CPU eval jobs in parallel (0 GPUs) to save ~6 min wall time
        handles = []
        for ckpt_p, tag, s_steps, exp_st in eval_jobs:
            h = eval_pocket_student.spawn(
                checkpoint_path=ckpt_p,
                tag=tag,
                eos_threshold=-2.0,
                frames_after_eos=1,
                sampler_decode_steps=s_steps,
                teacher_force_previous_chunk=True,
                temp=0.3,
                export_states=exp_st,
            )
            handles.append((tag, h))
        eval_results = {}
        for tag, h in handles:
            r3 = h.get()
            eval_results[tag] = r3
            (out_dir / f"pocket_eval_{tag}.json").write_text(json.dumps(r3, indent=2))
            print(f"Stage 3 ({tag}):", json.dumps(r3, indent=2), flush=True)

        # Apples-to-apples GPU scoring across baselines + all V2 candidates
        to_score = [
            {"model": "dots_soar_v2_ref", "passage": "ri_opening", "vol_wav": "/vol/ab_prosody/ri_test__C_long_clean_cfg105.wav"},
            {"model": "dots_soar_v2_ref", "passage": "ib_opening", "vol_wav": "/vol/ab_prosody/ib_test__C_long_clean_cfg105.wav"},
            {"model": "dots_soar_v2_ref", "passage": "female_voice05", "vol_wav": "/vol/voice_bank_demo/role__voice_05.wav"},
            {"model": "pocket_100m_zeroshot", "passage": "ri_opening", "vol_wav": "/vol/small_models_eval/pocket/pocket_english__ri_opening.wav"},
            {"model": "pocket_100m_zeroshot", "passage": "ib_opening", "vol_wav": "/vol/small_models_eval/pocket/pocket_english__ib_opening.wav"},
            {"model": "pocket_100m_zeroshot", "passage": "female_voice05", "vol_wav": "/vol/small_models_eval/pocket/pocket_english__female_voice05.wav"},
            {"model": "pocket_100m_v1", "passage": "ri_opening", "vol_wav": "/vol/pocket_evals/tgr_student_100m/tgr_student_100m__ri_opening.wav"},
            {"model": "pocket_100m_v1", "passage": "ib_opening", "vol_wav": "/vol/pocket_evals/tgr_student_100m/tgr_student_100m__ib_opening.wav"},
            {"model": "pocket_100m_v1", "passage": "female_voice05", "vol_wav": "/vol/pocket_evals/tgr_student_100m/tgr_student_100m__female_voice05.wav"},
        ]
        for tag, r3 in eval_results.items():
            for item in r3["results"]:
                to_score.append({"model": tag, "passage": item["passage"], "vol_wav": item["vol_wav"]})
        scored = score_eval_comparison.remote(to_score)
        (out_dir / f"pocket_scores_{student_run}.json").write_text(json.dumps(scored, indent=2))
        print("Comparison Scores:", json.dumps(scored, indent=2), flush=True)

    if stage == "v3":
        # V3 Breakthrough:
        # 1) Distill unmodified base_24l_step0 @ cfg=2.0 (0.9716 WavLM sim, 4.309 UTMOS, 0.57% WER,
        #    ZERO single-speaker z_null collapse!) directly onto TGR's 23h dataset -> 6L 100M student.
        # 2) Polish with 3-reward differentiable ReFL: WavLM-SV speaker sim (0.25) + UTMOS (0.012) + CTC (0.05).
        v3_student_run = "tgr_student_100m_v3"
        v3_refl_run = "tgr_student_100m_v3_refl"
        r2 = distill_student_100m.remote(
            teacher_ckpt=BASE_24L_WEIGHTS,
            run_name=v3_student_run,
            max_steps=4000,
            distill_cfg_coef=2.0,
            max_voice_prompt_sec=10.0,
        )
        (out_dir / f"pocket_stage2_{v3_student_run}.json").write_text(json.dumps(r2, indent=2))
        print("Stage 2 V3:", json.dumps(r2, indent=2), flush=True)
        v3_student_ckpt = r2["checkpoints"][-1] if r2.get("checkpoints") else f"/vol/pocket_runs/{v3_student_run}/model.safetensors"

        r25 = refl_polish_student.remote(
            teacher_ckpt=BASE_24L_WEIGHTS,
            student_ckpt=v3_student_ckpt,
            run_name=v3_refl_run,
            distill_cfg_coef=2.0,
            max_steps=250,
            lr=1.5e-5,
            muon_lr=2.5e-4,
            utmos_weight=0.012,
            ctc_weight=0.05,
            spk_weight=0.25,
            max_voice_prompt_sec=10.0,
        )
        (out_dir / f"pocket_stage25_{v3_refl_run}.json").write_text(json.dumps(r25, indent=2))
        print("Stage 2.5 V3 3-Reward ReFL:", json.dumps(r25, indent=2), flush=True)

        eval_jobs = [
            (f"/vol/pocket_runs/{v3_student_run}/model.safetensors", f"{v3_student_run}_s2", 2, True, True),
            (f"/vol/pocket_runs/{v3_student_run}/model.safetensors", f"{v3_student_run}_s2_fast", 2, False, False),
            (f"/vol/pocket_runs/{v3_refl_run}/model.safetensors", f"{v3_refl_run}_s2", 2, True, True),
            (f"/vol/pocket_runs/{v3_refl_run}/model.safetensors", f"{v3_refl_run}_s2_fast", 2, False, False),
        ]
        handles = []
        for ckpt_p, tag, s_steps, exp_st, tf_prev in eval_jobs:
            h = eval_pocket_student.spawn(
                checkpoint_path=ckpt_p,
                tag=tag,
                eos_threshold=-2.0,
                frames_after_eos=1,
                sampler_decode_steps=s_steps,
                teacher_force_previous_chunk=tf_prev,
                temp=0.3,
                export_states=exp_st,
            )
            handles.append((tag, h))
        eval_results = {}
        for tag, h in handles:
            r3 = h.get()
            eval_results[tag] = r3
            (out_dir / f"pocket_eval_{tag}.json").write_text(json.dumps(r3, indent=2))
            print(f"Stage 3 V3 ({tag}):", json.dumps(r3, indent=2), flush=True)

        to_score = [
            {"model": "dots_soar_v2_ref", "passage": "ri_opening", "vol_wav": "/vol/ab_prosody/ri_test__C_long_clean_cfg105.wav"},
            {"model": "dots_soar_v2_ref", "passage": "ib_opening", "vol_wav": "/vol/ab_prosody/ib_test__C_long_clean_cfg105.wav"},
            {"model": "dots_soar_v2_ref", "passage": "female_voice05", "vol_wav": "/vol/voice_bank_demo/role__voice_05.wav"},
            {"model": "pocket_100m_zeroshot", "passage": "ri_opening", "vol_wav": "/vol/small_models_eval/pocket/pocket_english__ri_opening.wav"},
            {"model": "pocket_100m_zeroshot", "passage": "ib_opening", "vol_wav": "/vol/small_models_eval/pocket/pocket_english__ib_opening.wav"},
            {"model": "pocket_100m_zeroshot", "passage": "female_voice05", "vol_wav": "/vol/small_models_eval/pocket/pocket_english__female_voice05.wav"},
            {"model": "tgr_student_100m_v2_s2", "passage": "ri_opening", "vol_wav": "/vol/pocket_evals/tgr_student_100m_v2_s2/tgr_student_100m_v2_s2__ri_opening.wav"},
            {"model": "tgr_student_100m_v2_s2", "passage": "ib_opening", "vol_wav": "/vol/pocket_evals/tgr_student_100m_v2_s2/tgr_student_100m_v2_s2__ib_opening.wav"},
            {"model": "tgr_student_100m_v2_s2", "passage": "female_voice05", "vol_wav": "/vol/pocket_evals/tgr_student_100m_v2_s2/tgr_student_100m_v2_s2__female_voice05.wav"},
            {"model": "tgr_student_100m_v2_refl_s2", "passage": "ri_opening", "vol_wav": "/vol/pocket_evals/tgr_student_100m_v2_refl_s2/tgr_student_100m_v2_refl_s2__ri_opening.wav"},
            {"model": "tgr_student_100m_v2_refl_s2", "passage": "ib_opening", "vol_wav": "/vol/pocket_evals/tgr_student_100m_v2_refl_s2/tgr_student_100m_v2_refl_s2__ib_opening.wav"},
            {"model": "tgr_student_100m_v2_refl_s2", "passage": "female_voice05", "vol_wav": "/vol/pocket_evals/tgr_student_100m_v2_refl_s2/tgr_student_100m_v2_refl_s2__female_voice05.wav"},
        ]
        for tag, r3 in eval_results.items():
            for item in r3["results"]:
                to_score.append({"model": tag, "passage": item["passage"], "vol_wav": item["vol_wav"]})
        scored = score_eval_comparison.remote(to_score)
        (out_dir / f"pocket_scores_{v3_student_run}.json").write_text(json.dumps(scored, indent=2))
        print("V3 Comparison Scores:", json.dumps(scored, indent=2), flush=True)
        return

    if stage == "direct6l":
        # 1) Measure Mimi 24kHz codec ceiling + test existing V2 24L teacher at cfg=1.0 (zero z_null cancellation!)
        diag = diagnose_mimi_and_cfg1.remote()
        (out_dir / "pocket_mimi_and_cfg1_diag.json").write_text(json.dumps(diag, indent=2))
        print("Mimi & CFG=1 Diag:", json.dumps(diag, indent=2), flush=True)

        # 2) Direct supervised 6L 100M fine-tuning on REAL TGR Mimi latents (cfg=1.0, NO CFG dropout!)
        d1_run = "tgr_direct_6l_frozenhead"
        r_d1 = finetune_direct_6l.remote(
            run_name=d1_run,
            max_steps=2500,
            lr=4e-5,
            muon_lr=8e-4,
            freeze_head=True,
            distill_prob=1.0,
            max_voice_prompt_sec=10.0,
            eos_loss_weight=0.2,
        )
        (out_dir / f"pocket_stage_{d1_run}.json").write_text(json.dumps(r_d1, indent=2))
        print("Direct 6L D1 (frozen head):", json.dumps(r_d1, indent=2), flush=True)

        d2_run = "tgr_direct_6l_full_dp1"
        r_d2 = finetune_direct_6l.remote(
            run_name=d2_run,
            max_steps=2500,
            lr=3e-5,
            muon_lr=6e-4,
            freeze_head=False,
            distill_prob=1.0,
            max_voice_prompt_sec=10.0,
            eos_loss_weight=0.2,
        )
        (out_dir / f"pocket_stage_{d2_run}.json").write_text(json.dumps(r_d2, indent=2))
        print("Direct 6L D2 (full + dp=1.0):", json.dumps(r_d2, indent=2), flush=True)

        # 3) Parallel CPU evals of step 1500 and step 2500 for both D1 and D2 (2-step LSD, tf_prev=False)
        eval_jobs = [
            (f"/vol/pocket_runs/{d1_run}/checkpoint_00001500.pt", f"{d1_run}_1500", 2, False),
            (f"/vol/pocket_runs/{d1_run}/model.safetensors", f"{d1_run}_2500", 2, True),
            (f"/vol/pocket_runs/{d2_run}/checkpoint_00001500.pt", f"{d2_run}_1500", 2, False),
            (f"/vol/pocket_runs/{d2_run}/model.safetensors", f"{d2_run}_2500", 2, True),
        ]
        handles = []
        for ckpt_p, tag, s_steps, exp_st in eval_jobs:
            h = eval_pocket_student.spawn(
                checkpoint_path=ckpt_p,
                tag=tag,
                eos_threshold=-2.0,
                frames_after_eos=1,
                sampler_decode_steps=s_steps,
                teacher_force_previous_chunk=False,
                temp=0.3,
                export_states=exp_st,
            )
            handles.append((tag, h))
        eval_results = {}
        for tag, h in handles:
            r3 = h.get()
            eval_results[tag] = r3
            (out_dir / f"pocket_eval_{tag}.json").write_text(json.dumps(r3, indent=2))
            print(f"Direct 6L Eval ({tag}):", json.dumps(r3, indent=2), flush=True)

        to_score = [
            {"model": "dots_soar_v2_ref", "passage": "ri_opening", "vol_wav": "/vol/ab_prosody/ri_test__C_long_clean_cfg105.wav"},
            {"model": "dots_soar_v2_ref", "passage": "ib_opening", "vol_wav": "/vol/ab_prosody/ib_test__C_long_clean_cfg105.wav"},
            {"model": "dots_soar_v2_ref", "passage": "female_voice05", "vol_wav": "/vol/voice_bank_demo/role__voice_05.wav"},
            {"model": "tgr_student_100m_v3_s2_fast", "passage": "ri_opening", "vol_wav": "/vol/pocket_evals/tgr_student_100m_v3_s2_fast/tgr_student_100m_v3_s2_fast__ri_opening.wav"},
            {"model": "tgr_student_100m_v3_s2_fast", "passage": "ib_opening", "vol_wav": "/vol/pocket_evals/tgr_student_100m_v3_s2_fast/tgr_student_100m_v3_s2_fast__ib_opening.wav"},
            {"model": "tgr_student_100m_v3_s2_fast", "passage": "female_voice05", "vol_wav": "/vol/pocket_evals/tgr_student_100m_v3_s2_fast/tgr_student_100m_v3_s2_fast__female_voice05.wav"},
        ]
        for tag, r3 in eval_results.items():
            for item in r3["results"]:
                to_score.append({"model": tag, "passage": item["passage"], "vol_wav": item["vol_wav"]})
        scored = score_eval_comparison.remote(to_score)
        (out_dir / "pocket_scores_direct6l.json").write_text(json.dumps(scored, indent=2))
        print("Direct 6L Comparison Scores:", json.dumps(scored, indent=2), flush=True)
        return

    if stage == "push-hf":
        r4 = push_pocket_to_hf.remote(
            model_safetensors=f"/vol/pocket_runs/{student_run}/model.safetensors",
            states_dir=f"/vol/pocket_evals/{student_run}_s1/voice_states",
            yaml_path=f"/vol/pocket_evals/{student_run}_s1/{student_run}_s1.yaml",
            repo_id=repo_id,
            private=True,
        )
        print("Uploaded:", json.dumps(r4, indent=2), flush=True)
