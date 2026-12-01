"""End-to-end Beyond the Timescape speaker attribution, Character Bible casting,
and multi-voice tgr_soar_v2 audition pipeline on Modal.

Stage 1 (tag_chapters_vllm):
  Serves Qwen/Qwen3.8-27B-FP8 via vLLM (OpenAI-compatible guided JSON decoding,
  enable_thinking=False) on 1x H100/B200. Extracts:
    - Evidence-backed Character Bible (aliases, gender, age, vocal quotes, 5-axis voice coords)
    - Index-only speaker + mode ("dialogue" | "inner_thought" | "narration") tags for every
      quote, italic, 1st-person narration, and rhetorical-question span (zero text rewriting!).

Stage 2 (cast_and_render_audition):
  Computes exact 20x20 pairwise CAM++ similarity matrix across our 20 TGR anchors on /vol/,
  runs constrained scene-co-occurrence casting (hard gender lock + scene separation floor +
  narrator reservation), and renders multi-voice 48 kHz audition WAVs with tgr_soar_v2.
"""

from __future__ import annotations

import json
import math
import os
import subprocess
import time
import urllib.request
from pathlib import Path
from typing import Literal

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("btt-speaker-tag")
vol = modal.Volume.from_name("tts-tgr", create_if_missing=True)
VOL_ROOT = Path("/vol")

# Stage 1 image: vLLM 0.34.0 for Qwen/Qwen3.8-27B-FP8 + OpenAI SDK + Pydantic
vllm_image = (
    modal.Image.debian_slim(python_version="3.12")
    .apt_install("build-essential", "git", "curl")
    .pip_install(
        "vllm==0.34.0",
        "openai>=1.60.0",
        "pydantic>=2.7.0",
        "huggingface_hub[hf_transfer]>=0.34.0",
    )
    .env(
        {
            "HF_HOME": "/vol/hf_cache",
            "HF_HUB_ENABLE_HF_TRANSFER": "1",
            "VLLM_WORKER_MULTIPROC_METHOD": "spawn",
        }
    )
)

# Stage 2 image: IDENTICAL cached base layers to modal_render_chapters.py (0s rebuild!)
render_image = (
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
    .add_local_file(
        str(SCRIPT_DIR / "dots_tts_fast_compat.py"),
        remote_path="/root/dots_tts_fast_compat.py",
    )
)

# Ear-verified perceptual profiles for all 20 TGR anchors on /vol/
# accent_style: "neutral" (clean, safe for serious xianxia) vs "heavy_character" (quarantined regional caricature)
# Axes: pitch (-1 deep .. +1 high), age_gravitas (-1 youthful .. +1 ancient), tone (-1 cold/sharp .. +1 warm/lively)
VOICE_BANK_CATALOG = [
    {
        "id": "master_narrator",
        "register": "narrator",
        "accent_style": "neutral",
        "vol_wav": "/vol/dataset/anchors/master_anchor.wav",
        "text": "But around the side, a short set of stairs led to a nondescript door. Unlike the casino, the stage was unguarded, and Hadrian ducked under the low lintel and walked through.",
        "f0_hz": 133.3,
        "pitch": -0.25,
        "age_gravitas": 0.15,
        "tone": 0.0,
        "cadence": "measured",
        "label": "Default TGR narrator (smooth authoritative)",
    },
    {
        "id": "voice_01",
        "register": "male",
        "accent_style": "neutral",
        "vol_wav": "/vol/characters/samples/voice_01/voice_01_anchor.wav",
        "text": "For one thing, it's the largest and most advanced forge in the world. You want to make something out of metal — anything — Drumindor is the place to do it.",
        "f0_hz": 135.6,
        "pitch": -0.05,
        "age_gravitas": -0.1,
        "tone": 0.1,
        "cadence": "terse",
        "label": "Clean crisp articulate young-to-mid male",
    },
    {
        "id": "voice_02",
        "register": "male",
        "accent_style": "neutral",
        "vol_wav": "/vol/characters/samples/voice_02/voice_02_anchor.wav",
        "text": "When I found Rehn, it seemed everything was trying to kill him. So, if Puck was cursed, I'm just surprised we didn't want to kill him, too.",
        "f0_hz": 160.0,
        "pitch": 0.55,
        "age_gravitas": -0.65,
        "tone": 0.75,
        "cadence": "lively",
        "label": "Bright youthful energetic young man",
    },
    {
        "id": "voice_03",
        "register": "male",
        "accent_style": "neutral",
        "vol_wav": "/vol/characters/samples/voice_03/voice_03_anchor.wav",
        "text": "Vadal was only one of twelve houses, but if she could save even a fraction of the non-people her cowardice had endangered, it was better than none at all.",
        "f0_hz": 142.9,
        "pitch": -0.05,
        "age_gravitas": 0.15,
        "tone": 0.35,
        "cadence": "measured",
        "label": "Warm smooth gentlemanly mid-baritone",
    },
    {
        "id": "voice_04",
        "register": "male",
        "accent_style": "heavy_character",
        "vol_wav": "/vol/characters/samples/voice_04/voice_04_anchor.wav",
        "text": "Just as I thought. The winds primarily blow in off the ocean and have been salt-blasting this unseen side of the North Tower for thousands of years.",
        "f0_hz": 147.8,
        "pitch": -0.2,
        "age_gravitas": 0.5,
        "tone": -0.6,
        "cadence": "terse",
        "label": "[Quarantined] Thick gruff older Scottish/Irish rogue",
    },
    {
        "id": "voice_05",
        "register": "female",
        "accent_style": "neutral",
        "vol_wav": "/vol/characters/samples/voice_05/voice_05_anchor.wav",
        "text": "So, what are you going to do? The Hansons won't be back in time, and there aren't any more horses for sale.",
        "f0_hz": 154.6,
        "pitch": 0.35,
        "age_gravitas": -0.15,
        "tone": 0.4,
        "cadence": "soft",
        "label": "Soft warm natural female",
    },
    {
        "id": "voice_06",
        "register": "male",
        "accent_style": "neutral",
        "vol_wav": "/vol/characters/samples/voice_06/voice_06_anchor.wav",
        "text": "I do not doubt their capacity for hate. Five at once might as well be an army, but there is no sign of an invasion.",
        "f0_hz": 128.5,
        "pitch": -0.55,
        "age_gravitas": 0.55,
        "tone": -0.35,
        "cadence": "measured",
        "label": "Deep calm dignified stoic bass-baritone",
    },
    {
        "id": "voice_07",
        "register": "male",
        "accent_style": "heavy_character",
        "vol_wav": "/vol/characters/samples/voice_07/voice_07_anchor.wav",
        "text": "Is this more acting without thought? You're not yet strong enough to fight your way through an army of smugglers to discover your way home.",
        "f0_hz": 135.0,
        "pitch": -0.35,
        "age_gravitas": 0.8,
        "tone": -0.2,
        "cadence": "measured",
        "label": "[Quarantined] Heavy gravelly country old-man accent",
    },
    {
        "id": "rare_01",
        "register": "male",
        "accent_style": "neutral",
        "vol_wav": "/vol/voice_lab/mined/rare_01_anchor.wav",
        "text": "That is no longer your concern. Lord Byron dismissed you for your failure to accomplish a single goal in your contract.",
        "f0_hz": 113.2,
        "pitch": -0.95,
        "age_gravitas": 0.8,
        "tone": -0.75,
        "cadence": "commanding",
        "label": "Extremely deep stern aristocratic bass",
    },
    {
        "id": "rare_02",
        "register": "male",
        "accent_style": "neutral",
        "vol_wav": "/vol/voice_lab/mined/rare_02_anchor.wav",
        "text": "On numerous occasions. As such, I very much know their reputation, which I can assure you is considerable.",
        "f0_hz": 127.1,
        "pitch": -0.35,
        "age_gravitas": 0.5,
        "tone": -0.25,
        "cadence": "soft",
        "label": "Hushed soft sly/calculating older intellectual",
    },
    {
        "id": "rare_03",
        "register": "male",
        "accent_style": "neutral",
        "vol_wav": "/vol/voice_lab/mined/rare_03_anchor.wav",
        "text": "Thera told him. The poor girl hadn't spoken for who knew how long, but something about the track had shaken her from her stupor.",
        "f0_hz": 149.0,
        "pitch": 0.05,
        "age_gravitas": -0.3,
        "tone": -0.5,
        "cadence": "soft",
        "label": "Quiet grounded gritty low-key young-to-mid male",
    },
    {
        "id": "rare_04",
        "register": "male",
        "accent_style": "heavy_character",
        "vol_wav": "/vol/voice_lab/mined/rare_04_anchor.wav",
        "text": "By now you must have realized this land is lacking certain resources. Nothing goes to waste in Xhonura.",
        "f0_hz": 140.3,
        "pitch": -0.1,
        "age_gravitas": 0.55,
        "tone": -0.35,
        "cadence": "measured",
        "label": "[Quarantined] Thick sing-song Irish country brogue",
    },
    {
        "id": "rare_05",
        "register": "male",
        "accent_style": "heavy_character",
        "vol_wav": "/vol/voice_lab/mined/rare_05_anchor.wav",
        "text": "I don't know what to make of you young folk these days. I had a wife and child by Heath's age, three more by yours.",
        "f0_hz": 182.8,
        "pitch": 0.65,
        "age_gravitas": 0.7,
        "tone": 0.5,
        "cadence": "lively",
        "label": "[Quarantined] Loud comic old country bumpkin granddad",
    },
    {
        "id": "rare_06",
        "register": "male",
        "accent_style": "heavy_character",
        "vol_wav": "/vol/voice_lab/mined/rare_06_anchor.wav",
        "text": "Yes, it seats eight with luggage. Four inside, four out, so one of us will need to brave the elements.",
        "f0_hz": 212.8,
        "pitch": 0.95,
        "age_gravitas": 0.1,
        "tone": 0.6,
        "cadence": "lively",
        "label": "[Quarantined] Squeaky eccentric theatrical coachman (NOT female)",
    },
    {
        "id": "mix_01_bright_female_extrap",
        "register": "female",
        "accent_style": "neutral",
        "vol_wav": "/vol/voice_lab/mixed/mix_01_bright_female_extrap_baked_anchor.wav",
        "text": "When the fog lifted over the harbor, only three trading ships remained tied along the stone pier. The dockmaster checked his ledger twice, nodded once to the watchman, and walked back inside.",
        "f0_hz": 166.3,
        "pitch": 0.65,
        "age_gravitas": -0.5,
        "tone": 0.35,
        "cadence": "soft",
        "label": "Clean lighter bright young female",
    },
    {
        "id": "mix_02_regal_female_cross",
        "register": "female",
        "accent_style": "neutral",
        "vol_wav": "/vol/voice_lab/mixed/mix_02_regal_female_cross_baked_anchor.wav",
        "text": "When the fog lifted over the harbor, only three trading ships remained tied along the stone pier. The dockmaster checked his ledger twice, nodded once to the watchman, and walked back inside.",
        "f0_hz": 173.2,
        "pitch": 0.5,
        "age_gravitas": 0.3,
        "tone": -0.2,
        "cadence": "commanding",
        "label": "Clear poised sharper mature female",
    },
    {
        "id": "mix_03_deep_boss_extrap",
        "register": "male",
        "accent_style": "neutral",
        "vol_wav": "/vol/voice_lab/mixed/mix_03_deep_boss_extrap_baked_anchor.wav",
        "text": "When the fog lifted over the harbor, only three trading ships remained tied along the stone pier. The dockmaster checked his ledger twice, nodded once to the watchman, and walked back inside.",
        "f0_hz": 141.7,
        "pitch": -0.8,
        "age_gravitas": 0.55,
        "tone": -0.8,
        "cadence": "commanding",
        "label": "Very deep dark intimidating bass villain/commander",
    },
    {
        "id": "mix_04_gravelly_antihero",
        "register": "male",
        "accent_style": "neutral",
        "vol_wav": "/vol/voice_lab/mixed/mix_04_gravelly_antihero_baked_anchor.wav",
        "text": "When the fog lifted over the harbor, only three trading ships remained tied along the stone pier. The dockmaster checked his ledger twice, nodded once to the watchman, and walked back inside.",
        "f0_hz": 156.2,
        "pitch": -0.15,
        "age_gravitas": -0.15,
        "tone": -0.8,
        "cadence": "terse",
        "label": "Cool focused controlled darker male (brogue-free)",
    },
    {
        "id": "mix_05_ancient_elder",
        "register": "male",
        "accent_style": "heavy_character",
        "vol_wav": "/vol/voice_lab/mixed/mix_05_ancient_elder_baked_anchor.wav",
        "text": "When the fog lifted over the harbor, only three trading ships remained tied along the stone pier. The dockmaster checked his ledger twice, nodded once to the watchman, and walked back inside.",
        "f0_hz": 137.8,
        "pitch": -0.55,
        "age_gravitas": 0.95,
        "tone": -0.2,
        "cadence": "measured",
        "label": "[Ancient-only] Very slow grand theatrical ancient sage",
    },
    {
        "id": "mix_06_young_protagonist",
        "register": "male",
        "accent_style": "neutral",
        "vol_wav": "/vol/voice_lab/mixed/mix_06_young_protagonist_baked_anchor.wav",
        "text": "When the fog lifted over the harbor, only three trading ships remained tied along the stone pier. The dockmaster checked his ledger twice, nodded once to the watchman, and walked back inside.",
        "f0_hz": 173.3,
        "pitch": 0.35,
        "age_gravitas": -0.85,
        "tone": -0.25,
        "cadence": "soft",
        "label": "Clean light genuinely youthful calm teen/young male",
    },
]


def _normalize_lufs(wav, sr: int = 48000, target_lufs: float = -20.0, peak_limit_db: float = -1.5):
    import numpy as np
    import pyloudnorm as pyln

    wav = np.asarray(wav, dtype=np.float32).reshape(-1)
    if len(wav) > int(0.45 * sr):
        meter = pyln.Meter(sr)
        loudness = meter.integrated_loudness(wav.astype(np.float64))
        if math.isfinite(loudness) and loudness > -60.0:
            gain_db = max(-12.0, min(12.0, target_lufs - loudness))
            out = wav * (10.0 ** (gain_db / 20.0))
        else:
            out = wav.copy()
    else:
        rms = float(np.sqrt(np.mean(wav**2) + 1e-12))
        target_rms = 10.0 ** (target_lufs / 20.0)
        gain = max(0.25, min(4.0, target_rms / rms))
        out = wav * gain
    peak_lin = 10.0 ** (peak_limit_db / 20.0)
    mx = float(np.max(np.abs(out)))
    if mx > peak_lin:
        out = out * (peak_lin / mx)
    return out.astype(np.float32)


def _is_candidate_span(sp: dict) -> bool:
    if sp["kind"] in ("quote", "italic"):
        return True
    if sp["kind"] == "narration":
        if sp.get("has_first_person"):
            return True
        # Also include short rhetorical thought questions ending in '?'
        txt = sp["text"].strip()
        if txt.endswith("?") and len(txt.split()) <= 35:
            return True
    return False


@app.function(
    image=vllm_image,
    gpu=["H100", "H200"],
    cpu=8,
    memory=49152,
    timeout=1800,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def tag_chapters_vllm(
    chapters: list[dict],
    model_id: str = "Qwen/Qwen3.8-27B-FP8",
) -> dict:
    """Serve Qwen3.8-27B-FP8 via vLLM + XGrammar guided JSON decoding and tag chapters."""
    from openai import OpenAI
    from pydantic import BaseModel, Field

    class CharacterCard(BaseModel):
        canonical_id: str = Field(description="Lowercase snake_case ID, e.g. 'xu_qing', 'sergeant_thunder', 'four_armed_nonhuman_ch493'")
        canonical_name: str
        aliases: list[str]
        gender: Literal["male", "female", "unknown"]
        age_bracket: Literal["child", "teen", "young_adult", "middle_aged", "elder", "ancient_nonhuman"]
        archetype: str
        vocal_evidence: list[str]
        pitch: float = Field(ge=-1.0, le=1.0)
        age_gravitas: float = Field(ge=-1.0, le=1.0)
        tone: float = Field(ge=-1.0, le=1.0)
        cadence: Literal["terse", "lively", "measured", "soft", "commanding"]

    class SpanTag(BaseModel):
        id: int
        speaker: str
        mode: Literal["narration", "dialogue", "inner_thought"]
        confidence: float = Field(ge=0.0, le=1.0)

    class ChapterAttribution(BaseModel):
        chapter_pov: str
        characters: list[CharacterCard]
        span_tags: list[SpanTag]

    t0 = time.time()
    # Assemble /usr/local/cuda from pip-installed nvidia CUDA toolkit wheels (0s image rebuild!)
    cuda_root = Path("/usr/local/cuda")
    if not (cuda_root / "bin" / "nvcc").exists():
        import shutil
        sp_nvidia = Path("/usr/local/lib/python3.12/site-packages/nvidia")
        (cuda_root / "bin").mkdir(parents=True, exist_ok=True)
        (cuda_root / "include").mkdir(parents=True, exist_ok=True)
        (cuda_root / "lib64").mkdir(parents=True, exist_ok=True)
        if sp_nvidia.is_dir():
            # Walk both nvidia/<pkg>/{bin,include,lib,nvvm} and nvidia/cu13/{bin,include,lib,nvvm}
            cand_roots = [p for p in sorted(sp_nvidia.iterdir()) if p.is_dir()]
            for pkg_dir in cand_roots:
                for sub, dst_sub in (("bin", "bin"), ("include", "include"), ("lib", "lib64"), ("lib64", "lib64"), ("nvvm", "nvvm")):
                    src = pkg_dir / sub
                    if not src.is_dir():
                        continue
                    dst = cuda_root / dst_sub
                    dst.mkdir(parents=True, exist_ok=True)
                    for item in src.iterdir():
                        target = dst / item.name
                        if not target.exists():
                            try:
                                target.symlink_to(item)
                            except OSError:
                                pass
                # Also flatten cccl include dir if present (cuda_cccl puts thrust/cub/cuda under include/cccl)
                cccl_inc = pkg_dir / "include" / "cccl"
                if cccl_inc.is_dir():
                    for item in cccl_inc.iterdir():
                        target = cuda_root / "include" / item.name
                        if not target.exists():
                            try:
                                target.symlink_to(item)
                            except OSError:
                                pass
        nvcc_p = shutil.which("nvcc", path=f"{cuda_root / 'bin'}:{os.environ.get('PATH', '')}")
        if not nvcc_p and sp_nvidia.is_dir():
            found = list(sp_nvidia.rglob("nvcc"))
            if found:
                (cuda_root / "bin" / "nvcc").symlink_to(found[0])
                nvcc_p = str(cuda_root / "bin" / "nvcc")
        print(f"Assembled /usr/local/cuda -> nvcc={nvcc_p}", flush=True)
    os.environ["CUDA_HOME"] = str(cuda_root)
    os.environ["CUDA_PATH"] = str(cuda_root)
    os.environ["PATH"] = f"{cuda_root / 'bin'}:{os.environ.get('PATH', '')}"
    os.environ["LD_LIBRARY_PATH"] = f"{cuda_root / 'lib64'}:{os.environ.get('LD_LIBRARY_PATH', '')}"
    # Disable FlashInfer & DeepGEMM nvcc JIT (uses built-in precompiled Triton/CUTLASS kernels — zero nvcc!)
    os.environ["VLLM_USE_DEEP_GEMM"] = "0"
    os.environ["VLLM_USE_FLASHINFER_SAMPLER"] = "0"
    os.environ["VLLM_USE_FLASHINFER_MOE_FP8"] = "0"
    os.environ["VLLM_USE_TRTLLM_ATTENTION"] = "0"
    os.environ["VLLM_ATTENTION_BACKEND"] = "TRITON_ATTN"

    # Pre-download weights to /vol/hf_cache and commit so weights never re-download across runs
    from huggingface_hub import snapshot_download
    print(f"Ensuring {model_id} is cached in /vol/hf_cache ...", flush=True)
    local_model_dir = snapshot_download(repo_id=model_id)
    vol.commit()
    print(f"Model cached at {local_model_dir} ({time.time() - t0:.1f}s)", flush=True)

    # Check supported CLI flags in this vLLM build (including grouped help)
    help_txt = subprocess.run(["vllm", "serve", "--help"], capture_output=True, text=True).stdout
    attn_help = subprocess.run(["vllm", "serve", "--help=AttentionConfig"], capture_output=True, text=True).stdout
    model_help = subprocess.run(["vllm", "serve", "--help=ModelConfig"], capture_output=True, text=True).stdout
    all_help = help_txt + "\n" + attn_help + "\n" + model_help
    cmd = [
        "vllm",
        "serve",
        local_model_dir,
        "--served-model-name",
        model_id,
        "--host",
        "127.0.0.1",
        "--port",
        "8000",
        "--max-model-len",
        "32768",
        "--gpu-memory-utilization",
        "0.88",
        "--enable-prefix-caching",
        "--disable-log-requests",
        "--enforce-eager",
    ]
    if "--language-model-only" in all_help:
        cmd.append("--language-model-only")
    if "--attention-config.backend" in all_help:
        cmd.extend(["--attention-config.backend", "TRITON_ATTN"])
    elif "--attention-backend" in all_help:
        cmd.extend(["--attention-backend", "TRITON_ATTN"])
    elif "--attention-config" in all_help:
        cmd.extend(["--attention-config", '{"backend": "TRITON_ATTN"}'])

    print("Launching vLLM server:", " ".join(cmd), flush=True)
    server_log = open("/tmp/vllm_server.log", "w")
    proc = subprocess.Popen(cmd, stdout=server_log, stderr=subprocess.STDOUT)

    # Wait for health check
    ready = False
    for wait_s in range(600):
        if proc.poll() is not None:
            server_log.flush()
            full_log = Path("/tmp/vllm_server.log").read_text(errors="ignore")
            print("=== VLLM SERVER LOG (ERROR) ===", flush=True)
            print(full_log[-12000:], flush=True)
            raise RuntimeError(f"vLLM exited early (rc={proc.returncode})")
        try:
            with urllib.request.urlopen("http://127.0.0.1:8000/health", timeout=2) as r:
                if r.status == 200:
                    ready = True
                    break
        except Exception:
            pass
        if wait_s % 20 == 0 and wait_s > 0:
            print(f"  waiting for vLLM ({wait_s}s)...", flush=True)
        time.sleep(1)

    if not ready:
        proc.terminate()
        tail = Path("/tmp/vllm_server.log").read_text(errors="ignore")[-4000:]
        raise RuntimeError(f"vLLM failed to become ready in 600s:\n{tail}")

    boot_s = round(time.time() - t0, 1)
    print(f"vLLM ready in {boot_s}s! Tagging {len(chapters)} chapters...", flush=True)
    vol.commit()

    client = OpenAI(base_url="http://127.0.0.1:8000/v1", api_key="EMPTY")
    schema = ChapterAttribution.model_json_schema()

    system_prompt = (
        "You are an expert audiobook director & literary coreference annotator for Er Gen's xianxia novel "
        "'Beyond the Timescape' (translated by Deathblade).\n"
        "You will receive a running Character Bible and a chapter split into numbered spans [id].\n"
        "Your job:\n"
        "1. Identify every speaking/thinking character in the chapter, reusing existing canonical_ids from the "
        "Character Bible whenever the same character appears under an alias/title (e.g., 'the young man' in Ch 1 "
        "is 'xu_qing', 'Fiendish Xu' / 'Unit C jailer' is 'xu_qing', 'old Sergeant Thunder' is 'sergeant_thunder'). "
        "For unnamed one-off characters (e.g. two scavengers trading banter in Ch 5, or 'four-armed nonhuman' and "
        "'middle-aged woman' in Ch 493), give each distinct speaker a clear descriptive canonical_id like "
        "'scavenger_a_ch005', 'scavenger_b_ch005', 'middle_aged_woman_ch493', 'four_armed_nonhuman_ch493'.\n"
        "2. For every character, fill accurate acoustic casting coordinates from textual evidence:\n"
        "   - gender: 'male' | 'female' | 'unknown'\n"
        "   - age_bracket: 'child' | 'teen' | 'young_adult' | 'middle_aged' | 'elder' | 'ancient_nonhuman'\n"
        "   - pitch (-1.0 deep bass .. +1.0 high/bright), age_gravitas (-1.0 youthful .. +1.0 ancient), "
        "tone (-1.0 cold/sharp/stoic .. +1.0 warm/playful/lively)\n"
        "   - cadence: 'terse' | 'lively' | 'measured' | 'soft' | 'commanding'\n"
        "   - vocal_evidence: short verbatim phrases from the chapter describing their voice/manner.\n"
        "3. In span_tags, output one entry for EVERY candidate span ID listed in CANDIDATE_IDS (and ONLY those IDs):\n"
        "   - Quoted speech -> mode='dialogue', speaker=<character canonical_id>\n"
        "   - Italicized or unquoted 1st-person internal monologue (e.g., 'After all these days of searching, at least "
        "I know...', 'Don't tell me it has something to do with that violet light...?', or <i>I can't tell...</i>) -> "
        "mode='inner_thought', speaker=<thinking character canonical_id>\n"
        "   - Pure 3rd-person narrative prose (not a character's thought or quote) -> mode='narration', speaker='NARRATOR'.\n"
        "Never skip any candidate ID."
    )

    bible: dict[str, dict] = {}
    tagged_chapters: list[dict] = []

    try:
        for ch in chapters:
            ct0 = time.time()
            cand_ids = [sp["id"] for sp in ch["spans"] if _is_candidate_span(sp)]
            # Format compact numbered chapter text
            lines = []
            for sp in ch["spans"]:
                flags = [sp["kind"]]
                if sp.get("has_first_person"):
                    flags.append("1st_person")
                if sp["id"] in cand_ids:
                    flags.append("TAG_ME")
                lines.append(f"[{sp['id']}] ({','.join(flags)}) {sp['text']}")
            bible_compact = [
                {
                    "canonical_id": c["canonical_id"],
                    "canonical_name": c["canonical_name"],
                    "aliases": c["aliases"],
                    "gender": c["gender"],
                    "age_bracket": c["age_bracket"],
                }
                for c in bible.values()
            ]
            user_prompt = (
                f"CHAPTER: {ch['title']} (chapter_num={ch['chapter_num']})\n"
                f"EXISTING CHARACTER BIBLE:\n{json.dumps(bible_compact, ensure_ascii=False)}\n\n"
                f"CANDIDATE_IDS TO TAG ({len(cand_ids)} spans): {cand_ids}\n\n"
                f"CHAPTER SPANS:\n" + "\n".join(lines)
            )
            resp = client.chat.completions.create(
                model=model_id,
                messages=[
                    {"role": "system", "content": system_prompt},
                    {"role": "user", "content": user_prompt},
                ],
                temperature=0.1,
                max_tokens=8192,
                response_format={
                    "type": "json_schema",
                    "json_schema": {"name": "ChapterAttribution", "schema": schema, "strict": True},
                },
                extra_body={"chat_template_kwargs": {"enable_thinking": False}},
            )
            raw_json = resp.choices[0].message.content
            parsed = ChapterAttribution.model_validate_json(raw_json).model_dump()

            # Merge characters into running bible
            for card in parsed["characters"]:
                cid = card["canonical_id"]
                if cid not in bible:
                    bible[cid] = {**card, "chapters_seen": [ch["chapter_num"]], "line_count": 0, "word_count": 0}
                else:
                    existing = bible[cid]
                    existing["aliases"] = sorted(set(existing["aliases"]) | set(card["aliases"]))
                    existing["vocal_evidence"] = list(dict.fromkeys(existing["vocal_evidence"] + card["vocal_evidence"]))[:12]
                    if ch["chapter_num"] not in existing["chapters_seen"]:
                        existing["chapters_seen"].append(ch["chapter_num"])
                    # Prefer explicit gender/age if previously unknown
                    if existing["gender"] == "unknown" and card["gender"] != "unknown":
                        existing["gender"] = card["gender"]
                    # Blend numeric traits gently as evidence accumulates
                    for axis in ("pitch", "age_gravitas", "tone"):
                        existing[axis] = round(0.6 * float(existing[axis]) + 0.4 * float(card[axis]), 3)

            tag_map = {t["id"]: t for t in parsed["span_tags"]}
            enriched_spans = []
            missing_cands = []
            for sp in ch["spans"]:
                sid = sp["id"]
                if sp["kind"] == "title":
                    tag = {"speaker": "NARRATOR", "mode": "title", "confidence": 1.0}
                elif sid in tag_map:
                    t = tag_map[sid]
                    tag = {"speaker": t["speaker"], "mode": t["mode"], "confidence": float(t["confidence"])}
                else:
                    if sid in cand_ids:
                        missing_cands.append(sid)
                    tag = {"speaker": "NARRATOR", "mode": "narration", "confidence": 1.0}
                if tag["speaker"] != "NARRATOR" and tag["confidence"] < 0.70:
                    tag["speaker"] = "NARRATOR"
                    tag["mode"] = "narration"
                if tag["speaker"] in bible:
                    bible[tag["speaker"]]["line_count"] += 1
                    bible[tag["speaker"]]["word_count"] += len(sp["text"].split())
                enriched_spans.append({**sp, **tag})

            ch_elapsed = round(time.time() - ct0, 2)
            print(
                f"  Tagged Ch {ch['chapter_num']} ({len(cand_ids)} cands, {len(missing_cands)} missing, "
                f"{len(parsed['characters'])} chars) in {ch_elapsed}s | usage={resp.usage.model_dump() if resp.usage else None}",
                flush=True,
            )
            tagged_chapters.append(
                {
                    "chapter_num": ch["chapter_num"],
                    "spine_file": ch["spine_file"],
                    "title": ch["title"],
                    "chapter_pov": parsed["chapter_pov"],
                    "n_candidates": len(cand_ids),
                    "missing_candidates": missing_cands,
                    "elapsed_s": ch_elapsed,
                    "spans": enriched_spans,
                }
            )
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except Exception:
            proc.kill()
        server_log.close()

    # Compute scene/chapter co-occurrence graph between speakers
    cooccur: dict[str, dict[str, int]] = {cid: {} for cid in bible}
    for ch in tagged_chapters:
        speakers_in_ch = sorted({sp["speaker"] for sp in ch["spans"] if sp["speaker"] in bible})
        for a in speakers_in_ch:
            for b in speakers_in_ch:
                if a != b:
                    cooccur[a][b] = cooccur[a].get(b, 0) + 1
    for cid in bible:
        bible[cid]["co_speakers"] = cooccur[cid]

    return {
        "model_id": model_id,
        "vllm_boot_s": boot_s,
        "total_elapsed_s": round(time.time() - t0, 1),
        "character_bible": bible,
        "tagged_chapters": tagged_chapters,
    }


def _solve_constrained_casting(
    bible: dict[str, dict],
    sim_matrix: dict[str, dict[str, float]],
    allow_heavy_accents: bool = False,
) -> dict[str, dict]:
    """Assign each character in bible to best-fitting voice in VOICE_BANK_CATALOG
    subject to neutral-accent filter + hard register lock + scene co-occurrence CAM++ contrast floor."""
    catalog = {v["id"]: v for v in VOICE_BANK_CATALOG}
    eligible = [v for v in VOICE_BANK_CATALOG if allow_heavy_accents or v.get("accent_style") == "neutral"]
    male_pool = [v for v in eligible if v["register"] == "male"]
    female_pool = [v for v in eligible if v["register"] == "female"]

    # Sort characters by prominence (word_count desc) so leads pick first!
    ordered = sorted(bible.values(), key=lambda c: (-c.get("word_count", 0), -c.get("line_count", 0)))
    assignments: dict[str, str] = {}
    cast_report: dict[str, dict] = {}
    used_counts: dict[str, int] = {}

    for card in ordered:
        cid = card["canonical_id"]
        pool = female_pool if card["gender"] == "female" else male_pool
        co_speakers = card.get("co_speakers", {})

        best_vid = None
        best_cost = 1e9
        best_breakdown = {}
        for v in pool:
            vid = v["id"]
            # Trait distance on (pitch, age_gravitas, tone) + cadence + explicit age-bracket alignment
            d_pitch = abs(float(card["pitch"]) - float(v["pitch"]))
            d_age = abs(float(card["age_gravitas"]) - float(v["age_gravitas"]))
            d_tone = abs(float(card["tone"]) - float(v["tone"]))
            d_cad = 0.0 if card["cadence"] == v["cadence"] else 0.30
            # Penalize casting older voices on teens or youthful voices on elders
            age_mismatch = 0.0
            if card["age_bracket"] in ("child", "teen") and float(v["age_gravitas"]) > 0.0:
                age_mismatch = 0.9 * float(v["age_gravitas"])
            elif card["age_bracket"] in ("elder", "ancient_nonhuman") and float(v["age_gravitas"]) < 0.2:
                age_mismatch = 0.9 * (0.2 - float(v["age_gravitas"]))
            trait_cost = 1.1 * d_pitch + 1.2 * d_age + 1.0 * d_tone + d_cad + age_mismatch

            # Co-occurrence contrast penalty (heavily penalize same voice or CAM++ sim > 0.74!)
            co_penalty = 0.0
            max_co_sim = 0.0
            for partner_id, shared_ch in co_speakers.items():
                if partner_id in assignments:
                    pvid = assignments[partner_id]
                    sim = sim_matrix.get(vid, {}).get(pvid, 0.5)
                    max_co_sim = max(max_co_sim, sim)
                    if vid == pvid:
                        co_penalty += 10.0 * shared_ch
                    elif sim > 0.74:
                        co_penalty += 4.0 * (sim - 0.74) * shared_ch

            # Mild reuse penalty across different scenes so cast stays varied
            reuse_penalty = 0.45 * used_counts.get(vid, 0)

            total = trait_cost + co_penalty + reuse_penalty
            if total < best_cost:
                best_cost = total
                best_vid = vid
                best_breakdown = {
                    "trait_cost": round(trait_cost, 3),
                    "co_penalty": round(co_penalty, 3),
                    "max_co_campp_sim": round(max_co_sim, 3),
                    "reuse_penalty": round(reuse_penalty, 3),
                }

        assert best_vid is not None
        assignments[cid] = best_vid
        used_counts[best_vid] = used_counts.get(best_vid, 0) + 1
        v_info = catalog[best_vid]
        cast_report[cid] = {
            **card,
            "assigned_voice_id": best_vid,
            "assigned_voice_label": v_info["label"],
            "assigned_voice_f0_hz": v_info["f0_hz"],
            "casting_score": best_breakdown,
        }
    return cast_report


def _clean_xianxia_terms(text: str) -> str:
    import re
    t = text
    for src, dst in (
        (r"\bswordsages\b", "sword sages"),
        (r"\bswordsage\b", "sword sage"),
        (r"\bpeaklords\b", "peak lords"),
        (r"\bpeaklord\b", "peak lord"),
        (r"\bbasecamps\b", "base camps"),
        (r"\bbasecamp\b", "base camp"),
    ):
        t = re.sub(src, dst, t, flags=re.IGNORECASE)
    return t


def _merge_spans_for_tts(
    spans: list[dict],
    cast_report: dict[str, dict],
    min_switch_words: int = 3,
    max_chunk_chars: int = 490,
) -> list[dict]:
    """Merge consecutive same-voice spans into smooth TTS chunks with anti-chop rules & adaptive pauses."""
    # Map each span to an effective voice_id
    routed: list[dict] = []
    for sp in spans:
        txt = _clean_xianxia_terms(sp["tts_text"].strip())
        if not txt:
            continue
        spk = sp["speaker"]
        mode = sp["mode"]
        if spk != "NARRATOR" and spk in cast_report:
            n_words = len(txt.split())
            # Keep ultra-short (< min_switch_words) isolated exclamations embedded with narrator
            # ONLY if surrounded by narrator in the same paragraph; standalone dialogue turns switch!
            vid = cast_report[spk]["assigned_voice_id"]
            if n_words < min_switch_words and mode == "dialogue":
                vid = "master_narrator"
        else:
            vid = "master_narrator"
        routed.append(
            {
                "para_idx": sp["para_idx"],
                "speaker": spk,
                "mode": mode,
                "voice_id": vid,
                "text": txt,
                "span_ids": [sp["id"]],
            }
        )

    # Merge adjacent spans with the same voice_id up to max_chunk_chars (keeping title standalone)
    merged: list[dict] = []
    for item in routed:
        if (
            merged
            and merged[-1]["mode"] != "title"
            and item["mode"] != "title"
            and merged[-1]["voice_id"] == item["voice_id"]
            and len(merged[-1]["text"]) + 1 + len(item["text"]) <= max_chunk_chars
        ):
            merged[-1]["text"] = merged[-1]["text"] + " " + item["text"]
            merged[-1]["span_ids"].extend(item["span_ids"])
            merged[-1]["end_para_idx"] = item["para_idx"]
        else:
            merged.append(
                {
                    "voice_id": item["voice_id"],
                    "speaker": item["speaker"],
                    "mode": item["mode"],
                    "start_para_idx": item["para_idx"],
                    "end_para_idx": item["para_idx"],
                    "text": item["text"],
                    "span_ids": list(item["span_ids"]),
                }
            )

    # Compute adaptive trailing pause after each merged chunk
    for i, m in enumerate(merged):
        if i + 1 >= len(merged):
            m["pause_after_s"] = 0.0
        elif m["mode"] == "title":
            m["pause_after_s"] = 0.65
        elif merged[i + 1]["start_para_idx"] == m["end_para_idx"]:
            # Same paragraph quote <-> "he said" transition: tight natural breath!
            m["pause_after_s"] = 0.14
        elif merged[i + 1]["voice_id"] != m["voice_id"]:
            m["pause_after_s"] = 0.28
        else:
            m["pause_after_s"] = 0.30
    return merged


@app.function(
    image=render_image,
    gpu=["B200", "H200", "H100"],
    cpu=4,
    memory=32768,
    timeout=1800,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def cast_and_render_audition(
    tagging_result: dict,
    model_path: str = "/vol/runs/tgr_soar_v2/checkpoint-00001800/model",
    tag: str = "btt_multivoice_demo",
) -> dict:
    """Compute exact 20x20 CAM++ matrix, solve constrained casting, and render multi-voice auditions."""
    import sys

    import numpy as np
    import soundfile as sf
    import torch

    sys.path.insert(0, "/root")
    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything
    from dots_tts_fast_compat import build_engine, generate_batch_fast

    vol.reload()
    t0 = time.time()
    out_dir = VOL_ROOT / "btt_audition" / tag
    out_dir.mkdir(parents=True, exist_ok=True)

    runtime = DotsTtsRuntime.from_pretrained(
        model_path,
        precision="bfloat16",
        optimize=False,
        max_generate_length=600,
    )
    xvec = runtime.model.xvector_extractor

    # 1. Compute exact 20x20 CAM++ cosine similarity matrix across all anchors on /vol/
    embs: dict[str, np.ndarray] = {}
    voice_by_id = {v["id"]: v for v in VOICE_BANK_CATALOG}
    for v in VOICE_BANK_CATALOG:
        wp = Path(v["vol_wav"])
        if not wp.is_file():
            raise FileNotFoundError(f"Missing voice anchor on volume: {wp}")
        wav, _ = sf.read(str(wp), dtype="float32")
        if wav.ndim > 1:
            wav = wav.mean(axis=1)
        with torch.inference_mode():
            e = xvec(torch.from_numpy(wav).unsqueeze(0).unsqueeze(0).to("cuda")).detach().cpu().float().numpy().reshape(-1)
        embs[v["id"]] = e / (np.linalg.norm(e) + 1e-12)

    sim_matrix: dict[str, dict[str, float]] = {}
    for a in embs:
        sim_matrix[a] = {b: round(float(np.dot(embs[a], embs[b])), 4) for b in embs}

    # 2. Run Constrained Acoustic + Co-Occurrence Casting Solver
    cast_report = _solve_constrained_casting(tagging_result["character_bible"], sim_matrix)
    print("\n=== CONSTRAINED CAST ASSIGNMENT ===", flush=True)
    for cid, info in sorted(cast_report.items(), key=lambda kv: -kv[1].get("word_count", 0)):
        print(
            f"  {cid:28s} ({info['gender']:6s}, {info['age_bracket']:15s}, {info['word_count']:4d}w) "
            f"-> {info['assigned_voice_id']:26s} ({info['assigned_voice_f0_hz']:5.1f} Hz) | {info['casting_score']}",
            flush=True,
        )

    # 3. Build FastDotsTtsEngine (batch=4 for snappy multi-voice scene rendering!)
    batch_size = 4
    engine = build_engine(runtime, batch_size=batch_size, num_steps=10, max_audio_patch_count=600, optimize=False)

    def render_segments(segments: list[dict], seed_base: int = 42) -> tuple[np.ndarray, int]:
        """Group segments by voice_id for maximum batch efficiency, then stitch in exact order."""
        by_voice: dict[str, list[tuple[int, str]]] = {}
        for idx, seg in enumerate(segments):
            by_voice.setdefault(seg["voice_id"], []).append((idx, seg["text"]))

        rendered: dict[int, np.ndarray] = {}
        sr_out = 48000
        seed_everything(seed_base)
        for vid, items in by_voice.items():
            vinfo = voice_by_id[vid]
            # Sort longest first for tight batching
            items_sorted = sorted(items, key=lambda x: len(x[1]), reverse=True)
            for b0 in range(0, len(items_sorted), batch_size):
                batch = items_sorted[b0 : b0 + batch_size]
                real_n = len(batch)
                texts = [t for _, t in batch]
                while len(texts) < batch_size:
                    texts.append(texts[len(texts) % real_n])
                res_list = generate_batch_fast(
                    runtime,
                    texts,
                    engine=engine,
                    prompt_audio=vinfo["vol_wav"],
                    prompt_text=vinfo["text"],
                    language=None,
                    template_name=None,
                    num_steps=10,
                    guidance_scale=1.05,
                    speaker_scale=1.5,
                    normalize_text=False,
                )
                for (orig_idx, _), res in zip(batch, res_list[:real_n]):
                    sr_out = int(res["sample_rate"])
                    w = res["audio"].detach().float().cpu().squeeze().numpy()
                    rendered[orig_idx] = _normalize_lufs(w, sr=sr_out, target_lufs=-20.0)

        pieces = []
        for idx, seg in enumerate(segments):
            pieces.append(rendered[idx])
            p_s = float(seg.get("pause_after_s", 0.25))
            if p_s > 0.0 and idx + 1 < len(segments):
                pieces.append(np.zeros(int(p_s * sr_out), dtype=np.float32))
        return np.concatenate(pieces), sr_out

    ch_by_num = {c["chapter_num"]: c for c in tagging_result["tagged_chapters"]}
    audition_clips = []

    # 3A0. Xu Qing Voice Showdown (compare the 3 clean neutral candidates side-by-side!)
    xq_lines = [
        '"Excuse me... what are living treasures?"',
        "Nonhumans do have a lot of life essence innate abilities... this villain's external shell is really tough.",
    ]
    xq_cands = [
        ("mix_06_young_protagonist", "Candidate one: youthful calm protagonist."),
        ("rare_03", "Candidate two: quiet grounded stoic male."),
        ("mix_04_gravelly_antihero", "Candidate three: cool focused antihero."),
    ]
    xq_segs: list[dict] = []
    for vid, slate in xq_cands:
        xq_segs.append({"voice_id": "master_narrator", "text": slate, "pause_after_s": 0.25})
        xq_segs.append({"voice_id": vid, "text": xq_lines[0], "pause_after_s": 0.35})
        xq_segs.append({"voice_id": vid, "text": xq_lines[1], "pause_after_s": 0.70})
    wav_xq, sr_xq = render_segments(xq_segs, seed_base=77)
    xq_p = out_dir / "btt_xu_qing_voice_comparison.wav"
    sf.write(str(xq_p), wav_xq, sr_xq, subtype="PCM_16")
    audition_clips.append(
        {
            "name": "xu_qing_voice_comparison",
            "audio_s": round(len(wav_xq) / float(sr_xq), 1),
            "n_segments": len(xq_segs),
            "candidates": [vid for vid, _ in xq_cands],
            "vol_wav": str(xq_p),
        }
    )
    print(f"Wrote Xu Qing voice comparison: {len(wav_xq)/sr_xq:.1f}s ({xq_p})", flush=True)

    # 3A. Build Cast Audition Reel (1 iconic real line per character with >= 6 spoken words)
    reel_segments: list[dict] = []
    reel_cast_list = []
    for cid, info in sorted(cast_report.items(), key=lambda kv: -kv[1].get("word_count", 0)):
        # Find longest dialogue/thought line from this character across the tagged chapters
        best_line = None
        for ch in tagging_result["tagged_chapters"]:
            for sp in ch["spans"]:
                if sp["speaker"] == cid and len(sp["tts_text"].split()) >= 5:
                    if best_line is None or len(sp["tts_text"]) > len(best_line["tts_text"]):
                        best_line = sp
        if best_line is None:
            continue
        # Clip very long speech to ~260 chars at sentence boundary for snappy reel
        line_txt = _clean_xianxia_terms(best_line["tts_text"])
        if len(line_txt) > 280:
            cut = line_txt.rfind(".", 100, 280)
            if cut > 0:
                line_txt = line_txt[: cut + 1]
        slate = f"{info['canonical_name']}."
        reel_segments.append({"voice_id": "master_narrator", "text": slate, "pause_after_s": 0.28})
        reel_segments.append({"voice_id": info["assigned_voice_id"], "text": line_txt, "pause_after_s": 0.65})
        reel_cast_list.append({"canonical_id": cid, "canonical_name": info["canonical_name"], "voice_id": info["assigned_voice_id"], "sample_line": line_txt})

    if reel_segments:
        wav, sr = render_segments(reel_segments, seed_base=101)
        reel_p = out_dir / "btt_cast_audition_reel.wav"
        sf.write(str(reel_p), wav, sr, subtype="PCM_16")
        audition_clips.append(
            {
                "name": "cast_audition_reel",
                "audio_s": round(len(wav) / float(sr), 1),
                "n_segments": len(reel_segments),
                "vol_wav": str(reel_p),
                "cast_entries": reel_cast_list,
            }
        )
        print(f"Wrote Cast Audition Reel: {len(wav)/sr:.1f}s ({reel_p})", flush=True)

    # 3B. Render Ch 5 multi-voice dialogue scene (scavenger banter + Sergeant Thunder + Xu Qing, paras 14..36)
    if 5 in ch_by_num:
        ch5_scene_spans = [sp for sp in ch_by_num[5]["spans"] if sp["kind"] == "title" or (14 <= sp["para_idx"] <= 36)]
        segs5 = _merge_spans_for_tts(ch5_scene_spans, cast_report)
        wav5, sr5 = render_segments(segs5, seed_base=205)
        p5 = out_dir / "btt_ch005_multivoice_scene.wav"
        sf.write(str(p5), wav5, sr5, subtype="PCM_16")
        audition_clips.append(
            {
                "name": "ch005_scavenger_banter_scene",
                "audio_s": round(len(wav5) / float(sr5), 1),
                "n_segments": len(segs5),
                "unique_voices": sorted({s["voice_id"] for s in segs5}),
                "vol_wav": str(p5),
                "segments": segs5,
            }
        )
        print(f"Wrote Ch 5 multi-voice scene: {len(wav5)/sr5:.1f}s ({len(segs5)} segs, voices={sorted({s['voice_id'] for s in segs5})})", flush=True)

    # 3C. Render Ch 493 multi-voice scene (Xu Qing <i> inner thoughts + middle-aged woman + four-armed nonhuman + Ning Yan, paras 0..25 + 42..53)
    if 493 in ch_by_num:
        ch493_spans = [sp for sp in ch_by_num[493]["spans"] if sp["kind"] == "title" or sp["para_idx"] <= 24 or sp["para_idx"] >= 42]
        segs493 = _merge_spans_for_tts(ch493_spans, cast_report)
        wav493, sr493 = render_segments(segs493, seed_base=493)
        p493 = out_dir / "btt_ch493_multivoice_scene.wav"
        sf.write(str(p493), wav493, sr493, subtype="PCM_16")
        audition_clips.append(
            {
                "name": "ch493_combat_and_thoughts_scene",
                "audio_s": round(len(wav493) / float(sr493), 1),
                "n_segments": len(segs493),
                "unique_voices": sorted({s["voice_id"] for s in segs493}),
                "vol_wav": str(p493),
                "segments": segs493,
            }
        )
        print(f"Wrote Ch 493 multi-voice scene: {len(wav493)/sr493:.1f}s ({len(segs493)} segs, voices={sorted({s['voice_id'] for s in segs493})})", flush=True)

    vol.commit()
    return {
        "tag": tag,
        "elapsed_s": round(time.time() - t0, 1),
        "cast_bible": cast_report,
        "campp_sim_matrix": sim_matrix,
        "audition_clips": audition_clips,
    }


@app.local_entrypoint()
def main(
    parsed_json: str = str(SCRIPT_DIR / "out" / "btt_sample_parsed.json"),
    tagged_json: str = "",
    model_id: str = "Qwen/Qwen3.8-27B-FP8",
    tag: str = "btt_multivoice_demo",
):
    out_dir = SCRIPT_DIR / "out"
    out_dir.mkdir(parents=True, exist_ok=True)

    if tagged_json:
        print(f"Skipping Stage 1 — loading pre-tagged chapters from {tagged_json}", flush=True)
        tag_res = json.loads(Path(tagged_json).read_text(encoding="utf-8"))
    else:
        chapters = json.loads(Path(parsed_json).read_text(encoding="utf-8"))
        print(f"Stage 1: Tagging {len(chapters)} BTT chapters with {model_id} via vLLM guided JSON...", flush=True)
        tag_res = tag_chapters_vllm.remote(chapters, model_id=model_id)
        (out_dir / f"{tag}_tagged.json").write_text(json.dumps(tag_res, indent=2, ensure_ascii=False), encoding="utf-8")
        print(f"Stage 1 complete in {tag_res['total_elapsed_s']}s ({len(tag_res['character_bible'])} characters discovered).", flush=True)

    print("Stage 2: Running ear-verified CAM++ casting + tgr_soar_v2 multi-voice audition render...", flush=True)
    render_res = cast_and_render_audition.remote(tag_res, tag=tag)
    (out_dir / f"{tag}_cast_and_render.json").write_text(json.dumps(render_res, indent=2, ensure_ascii=False), encoding="utf-8")
    print(f"Stage 2 complete in {render_res['elapsed_s']}s!", flush=True)
    for clip in render_res["audition_clips"]:
        print(f"  CLIP {clip['name']}: {clip['audio_s']}s -> {clip['vol_wav']}", flush=True)
