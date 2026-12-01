"""Fast cached-DiT full-chapter synthesis on Modal using FastDotsTtsEngine.

Uses dots_tts_fast_compat.py (Macklin's FastDotsTtsEngine with a non-invasive
compatibility shim for upstream studio-dots-ai/dots.tts SemanticEncoderInference)
mounted onto the exact cached dots_image layers so modal_dots.py is untouched.

Shards all chunks across up to 4 GPUs (strictly <= 4 GPU cap), sorts each shard by
length descending for minimal batch padding, normalizes to -20 LUFS, and stitches
full 48 kHz chapters cleanly.

Usage:
  modal run modal_render_chapters.py --model-path /vol/runs/tgr_soar_v1_ext/checkpoint-00000750/model --tag ckpt2000 --num-shards 4
"""

from __future__ import annotations

import json
import math
import time
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent

app = modal.App("tgr-dots-render")
vol = modal.Volume.from_name("tts-tgr", create_if_missing=True)
VOL_ROOT = Path("/vol")

# Identical base layers to modal_dots.py (100% cached!) + local compat mount only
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


def _normalize_lufs(wav, sr: int = 48000, target_lufs: float = -20.0, peak_limit_db: float = -1.5):
    import numpy as np
    import pyloudnorm as pyln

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


@app.function(
    image=render_image,
    gpu=["H100", "H200", "B200", "A100-80GB", "L40S"],
    cpu=4,
    memory=32768,
    timeout=3600,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
    max_containers=4,
)
def render_shard_fast(
    shard_id: int,
    jobs: list[dict],
    model_path: str,
    tag: str,
    is_meanflow: bool = False,
    num_steps: int = 10,
    guidance_scale: float = 1.2,
    speaker_scale: float = 1.5,
) -> dict:
    import sys

    import soundfile as sf
    import torch

    sys.path.insert(0, "/root")
    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything
    from dots_tts_fast_compat import build_engine, generate_batch_fast

    t0 = time.time()
    vram_gb = torch.cuda.get_device_properties(0).total_memory / 1e9
    gpu_name = torch.cuda.get_device_name(0)
    eff_steps = 4 if is_meanflow else num_steps
    eff_cfg = None if is_meanflow else guidance_scale
    # Pick optimal safe batch size for GPU VRAM (80GB H100/A100 handles batch=8 SOAR or batch=16 MF easily!)
    if is_meanflow:
        batch_size = 12 if vram_gb >= 65 else 8
    else:
        batch_size = 8 if vram_gb >= 65 else 4
    max_len = 600

    print(
        f"[shard {shard_id}] {gpu_name} ({vram_gb:.0f} GB) | {len(jobs)} chunks | "
        f"FastDotsTtsEngine batch={batch_size} steps={eff_steps} max_len={max_len}",
        flush=True,
    )

    anchor_wav = VOL_ROOT / "dataset" / "anchors" / "master_anchor.wav"
    anchor_txt = (VOL_ROOT / "dataset" / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()

    runtime = DotsTtsRuntime.from_pretrained(
        model_path,
        precision="bfloat16",
        optimize=False,
        max_generate_length=max_len,
    )
    engine = build_engine(
        runtime,
        batch_size=batch_size,
        num_steps=eff_steps,
        max_audio_patch_count=max_len,
        optimize=False,
    )
    print(
        f"[shard {shard_id}] Engine ready (DiT cache {engine.cache_memory_bytes() / 1e9:.2f} GB) in {time.time() - t0:.1f}s",
        flush=True,
    )

    # Sort shard by text length descending so batches finish tightly together
    sorted_jobs = sorted(jobs, key=lambda j: len(j["text"]), reverse=True)
    chunk_root = VOL_ROOT / "renders" / tag / "chunks"
    chunk_root.mkdir(parents=True, exist_ok=True)

    total_aud_s = 0.0
    t_gen0 = time.time()
    seed_everything(42 + shard_id)

    for b_start in range(0, len(sorted_jobs), batch_size):
        batch = sorted_jobs[b_start : b_start + batch_size]
        real_n = len(batch)
        texts = [j["text"] for j in batch]
        while len(texts) < batch_size:
            texts.append(texts[len(texts) % real_n])

        bt0 = time.time()
        results = generate_batch_fast(
            runtime,
            texts,
            engine=engine,
            prompt_audio=str(anchor_wav),
            prompt_text=anchor_txt,
            language=None,
            template_name=None,
            num_steps=eff_steps,
            guidance_scale=eff_cfg,
            speaker_scale=speaker_scale,
            normalize_text=False,
        )
        b_aud_s = 0.0
        for job, res in zip(batch, results[:real_n]):
            bk = job["book_key"]
            ci = int(job["chunk_idx"])
            out_dir = chunk_root / bk
            out_dir.mkdir(parents=True, exist_ok=True)
            wav_np = res["audio"].detach().float().cpu().squeeze().numpy()
            sr = int(res["sample_rate"])
            wav_norm = _normalize_lufs(wav_np, sr=sr, target_lufs=-20.0)
            sf.write(str(out_dir / f"{ci:04d}.wav"), wav_norm, sr, subtype="PCM_16")
            b_aud_s += len(wav_norm) / float(sr)

        total_aud_s += b_aud_s
        bt = time.time() - bt0
        done_n = min(b_start + batch_size, len(sorted_jobs))
        print(
            f"[shard {shard_id}] {done_n}/{len(sorted_jobs)} chunks | "
            f"batch {b_aud_s:.1f}s in {bt:.1f}s ({b_aud_s / max(0.1, bt):.2f}x RT)",
            flush=True,
        )

    vol.commit()
    gen_elapsed = time.time() - t_gen0
    return {
        "shard_id": shard_id,
        "gpu": gpu_name,
        "batch_size": batch_size,
        "chunks": len(jobs),
        "audio_seconds": round(total_aud_s, 1),
        "gen_seconds": round(gen_elapsed, 1),
        "realtime_speed": round(total_aud_s / max(0.1, gen_elapsed), 2),
        "total_elapsed_seconds": round(time.time() - t0, 1),
    }


@app.function(
    image=render_image,
    cpu=4,
    memory=8192,
    timeout=600,
    volumes={str(VOL_ROOT): vol},
)
def stitch_chapters(chapters: list[dict], tag: str) -> list[dict]:
    import numpy as np
    import soundfile as sf

    vol.reload()
    chunk_root = VOL_ROOT / "renders" / tag / "chunks"
    out_root = VOL_ROOT / "renders" / tag
    out_root.mkdir(parents=True, exist_ok=True)
    pause = np.zeros(int(0.32 * 48000), dtype=np.float32)

    summaries = []
    for ch in chapters:
        bk = ch["book_key"]
        n_chunks = len(ch["chunks"])
        wavs = []
        for ci in range(n_chunks):
            p = chunk_root / bk / f"{ci:04d}.wav"
            w, _ = sf.read(str(p), dtype="float32")
            wavs.append(w)
        stitched = np.concatenate([x for w in wavs for x in (w, pause)][:-1])
        out_wav = out_root / f"{bk}_{tag}.wav"
        sf.write(str(out_wav), stitched, 48000, subtype="PCM_16")
        summaries.append(
            {
                "book_key": bk,
                "title": ch["title"],
                "tag": tag,
                "chunks": n_chunks,
                "audio_seconds": round(len(stitched) / 48000.0, 1),
                "vol_wav": str(out_wav),
            }
        )
        print(f"Stitched {bk}: {n_chunks} chunks -> {len(stitched) / 48000.0 / 60.0:.1f} min ({out_wav})", flush=True)
    vol.commit()
    return summaries


@app.local_entrypoint()
def main(
    model_path: str = "/vol/runs/tgr_soar_v1_ext/checkpoint-00000750/model",
    tag: str = "ckpt2000",
    chapters_json: str = str(SCRIPT_DIR / "out" / "chapters_to_render.json"),
    is_meanflow: bool = False,
    num_shards: int = 4,
    guidance_scale: float = 1.2,
    speaker_scale: float = 1.5,
):
    chapters = json.loads(Path(chapters_json).read_text(encoding="utf-8"))
    all_jobs = []
    for ch in chapters:
        for ci, txt in enumerate(ch["chunks"]):
            all_jobs.append({"book_key": ch["book_key"], "chunk_idx": ci, "text": txt})

    shards: list[list[dict]] = [[] for _ in range(num_shards)]
    for i, job in enumerate(all_jobs):
        shards[i % num_shards].append(job)

    print(
        f"Dispatching {len(all_jobs)} chunks across {num_shards} GPUs with FastDotsTtsEngine "
        f"(cfg={guidance_scale}, spk={speaker_scale}): {[len(s) for s in shards]}",
        flush=True,
    )
    shard_args = [
        (sid, s_jobs, model_path, tag, is_meanflow, 10, guidance_scale, speaker_scale)
        for sid, s_jobs in enumerate(shards)
        if s_jobs
    ]
    shard_res = list(render_shard_fast.starmap(shard_args))
    print("Shard summaries:", json.dumps(shard_res, indent=2), flush=True)

    stitched = stitch_chapters.remote(chapters, tag)
    out = SCRIPT_DIR / "out" / f"renders_{tag}.json"
    out.write_text(json.dumps({"shards": shard_res, "chapters": stitched}, indent=2), encoding="utf-8")
    print(json.dumps(stitched, indent=2))
