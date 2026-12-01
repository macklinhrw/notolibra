"""Stage A — dots.tts-mini-mf Acoustic Shrink on Modal (<= 4x H100).

Shrinks our fine-tuned tgr_soar_v2 (checkpoint-00001800) acoustic pipeline while keeping
its 28L Qwen2.5 LLM frozen first so we prove SOAR-level TGR voice quality + CPU-realtime speed:
  - A0 (`cache-latents`): Precompute frozen AudioVAE (m_q, logs_q) @ 25 Hz + CAM++ xvector
    for all 20.01 h of /vol/dataset_v2/ (~1.5 min on 4x H100).
  - A1 (`train-vocos`):   Train ~17M causal 48 kHz Vocos (ConvNeXt + iSTFT) vocoder replacing
    128M BigVGAN (657 ms -> ~7 ms per 160 ms patch on 4 CPU cores = ~90x CPU speedup!).
  - A2 (`train-pe`):      Depth-prune & distill PatchEncoder 24L -> 4L (305.5M -> 50.9M)
    against frozen 24L tgr_soar_v2 PatchEncoder (~8 min on 4x H100).
  - A3 (`train-dit`):     Depth-prune & CFG-baked MeanFlow distill DiT 18L -> 6L (or 4L)
    from frozen 18L tgr_soar_v2 teacher (guidance=1.05, speaker_scale=1.5, 2-4 step NFE,
    NO CFG at inference, trained with our distilled 4L PatchEncoder!).
  - `eval-stage-a`:       Full acoustic eval (WavLM-SV, UTMOS, Whisper WER, F0, HF balance)
    + real 4-thread CPU INT8 streaming benchmark (ms/patch, RTF, TTFA) vs full tgr_soar_v2!

Usage:
  modal run modal_dots_mini_mf.py --stage cache-latents
  modal run modal_dots_mini_mf.py --stage train-vocos --vocos-steps 18000
  modal run modal_dots_mini_mf.py --stage train-pe --pe-layers 4 --pe-steps 4000
  modal run modal_dots_mini_mf.py --stage train-dit --dit-layers 6 --dit-steps 2500
  modal run modal_dots_mini_mf.py --stage eval-stage-a --dit-layers 6
"""

from __future__ import annotations

import copy
import json
import math
import os
import random
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("tgr-dots-mini-mf")
vol = modal.Volume.from_name("tts-tgr", create_if_missing=True)
VOL_ROOT = Path("/vol")

TEACHER_MODEL_PATH = "/vol/runs/tgr_soar_v2/checkpoint-00001800/model"
DATASET_V2_ROOT = "/vol/dataset_v2"
MINI_ROOT = "/vol/mini_mf"

# Reuse identical cached base layers as modal_dots.py (0s pip rebuild!)
_core_image = (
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

base_image = (
    _core_image.add_local_file(str(SCRIPT_DIR / "vocos_48k.py"), "/opt/mini_mf/vocos_48k.py")
    .add_local_file(
        str(SCRIPT_DIR / "dots_tts_fast_compat.py"),
        "/opt/mini_mf/dots_tts_fast_compat.py",
    )
)

eval_image = (
    _core_image.run_commands("pip install -q openai-whisper speechmos")
    .add_local_file(str(SCRIPT_DIR / "vocos_48k.py"), "/opt/mini_mf/vocos_48k.py")
    .add_local_file(
        str(SCRIPT_DIR / "dots_tts_fast_compat.py"),
        "/opt/mini_mf/dots_tts_fast_compat.py",
    )
)


# ---------------------------------------------------------------------------
# Stage A0: Precompute frozen AudioVAE (m_q, logs_q) @ 25 Hz + CAM++ xvector
# ---------------------------------------------------------------------------

@app.function(
    image=base_image,
    gpu="H100",
    cpu=8,
    memory=32768,
    timeout=3600,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
    max_containers=4,
)
def _cache_latents_shard(
    shard_id: int, num_shards: int, split: str, manifest_path: str
) -> dict:
    import numpy as np
    import soundfile as sf
    import torch
    from concurrent.futures import ThreadPoolExecutor

    from dots_tts.models.dots_tts.model import DotsTtsModel

    t0 = time.time()
    records = []
    with open(manifest_path, "r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line:
                records.append(json.loads(line))

    my_recs = [r for i, r in enumerate(records) if i % num_shards == shard_id]
    cache_dir = VOL_ROOT / "mini_mf" / "latents_cache" / split
    cache_dir.mkdir(parents=True, exist_ok=True)
    shard_out = cache_dir / f"shard_{shard_id:02d}.pt"
    if shard_out.is_file():
        existing = torch.load(shard_out, map_location="cpu", weights_only=False)
        if len(existing) == len(my_recs):
            print(f"[A0 {split} shard {shard_id}] already cached {len(existing)} items", flush=True)
            return {"split": split, "shard_id": shard_id, "count": len(existing), "cached": True}

    print(
        f"[A0 {split} shard {shard_id}/{num_shards}] loading frozen AudioVAE + CAM++ ({len(my_recs)} clips)...",
        flush=True,
    )
    model = DotsTtsModel.from_pretrained(TEACHER_MODEL_PATH)
    vocoder = model.vocoder.to("cuda").eval()
    xvec = model.xvector_extractor.to("cuda").eval()
    hop = int(model.hop_size)  # 1920
    patch_size = int(model.config.patch_size)  # 4
    samples_per_patch = hop * patch_size  # 7680
    del model.core
    torch.cuda.empty_cache()

    def _get_audio_path(r: dict) -> str:
        for k in ("audio_path", "audio", "wav_path", "path"):
            if k in r and r[k]:
                return str(r[k])
        raise KeyError(f"No audio path key in record: {list(r.keys())}")

    def _read_wav(p: str):
        w, sr = sf.read(p, dtype="float32")
        if w.ndim > 1:
            w = w.mean(axis=1)
        return p, w, sr

    items = []
    paths = [_get_audio_path(r) for r in my_recs]
    with ThreadPoolExecutor(max_workers=8) as pool:
        for base in range(0, len(my_recs), 64):
            batch_recs = my_recs[base : base + 64]
            batch_paths = paths[base : base + 64]
            loaded = list(pool.map(_read_wav, batch_paths))
            for rec, (apath, wav, sr) in zip(batch_recs, loaded):
                if sr != 48000:
                    continue
                # Truncate to exact multiple of 7680 samples (4 latent frames = 1 patch)
                n_samples = (len(wav) // samples_per_patch) * samples_per_patch
                if n_samples < samples_per_patch * 2:
                    continue
                wav_trim = wav[:n_samples]
                w_t = torch.from_numpy(wav_trim).to("cuda", non_blocking=True)
                with torch.inference_mode():
                    lat = vocoder.extract_latents(w_t.view(1, 1, -1))  # [1, 256, T]
                    xv = xvec(w_t.view(1, 1, -1))  # [1, 192] or [1, 512]
                items.append(
                    {
                        "audio_path": apath,
                        "text": rec.get("text", ""),
                        "n_samples": int(n_samples),
                        "latents_fp16": lat.squeeze(0).to(torch.float16).cpu(),  # [256, T]
                        "xvector_fp16": xv.squeeze(0).to(torch.float16).cpu(),
                    }
                )
            done = min(base + 64, len(my_recs))
            if done % 512 == 0 or done == len(my_recs):
                print(
                    f"  [A0 {split} s{shard_id}] {done}/{len(my_recs)} ({time.time() - t0:.1f}s)",
                    flush=True,
                )

    torch.save(items, shard_out)
    vol.commit()
    total_sec = sum(x["n_samples"] for x in items) / 48000.0
    print(
        f"[A0 {split} s{shard_id}] DONE {len(items)} items ({total_sec/3600:.2f}h) in {time.time()-t0:.1f}s -> {shard_out}",
        flush=True,
    )
    return {
        "split": split,
        "shard_id": shard_id,
        "count": len(items),
        "hours": round(total_sec / 3600.0, 3),
        "elapsed_s": round(time.time() - t0, 1),
    }


# ---------------------------------------------------------------------------
# Stage A1: Train ~17M Causal 48 kHz Vocos Vocoder (4x H100 DDP)
# ---------------------------------------------------------------------------

VOCOS_TRAIN_SCRIPT = r'''
import copy
import json
import math
import os
import random
import sys
import time
from pathlib import Path

import numpy as np
import soundfile as sf
import torch
import torch.distributed as dist
import torch.nn as nn
import torch.nn.functional as F
from torch.nn.parallel import DistributedDataParallel as DDP
from torch.utils.data import DataLoader, Dataset
from torch.utils.data.distributed import DistributedSampler

sys.path.insert(0, "/opt/mini_mf")
from vocos_48k import (
    MultiPeriodDiscriminator,
    MultiResMelSTFTLoss,
    MultiResolutionDiscriminator,
    Vocos48kCausal,
    Vocos48kConfig,
    discriminator_hinge_loss,
    feature_matching_loss,
    generator_hinge_loss,
    self_test_streaming_equivalence,
)


def load_cache(cache_dir: Path) -> list[dict]:
    items = []
    for p in sorted(cache_dir.glob("shard_*.pt")):
        items.extend(torch.load(p, map_location="cpu", weights_only=False))
    return items


class VocosLatentAudioDataset(Dataset):
    def __init__(
        self,
        items: list[dict],
        crop_frames: int = 32,  # 32 frames @ 25 Hz = 1.28 s (61,440 samples @ 48 kHz)
        hop_size: int = 1920,
        noise_aug_prob: float = 0.25,
        noise_aug_scale: float = 0.02,
        is_val: bool = False,
    ):
        self.items = [x for x in items if x["latents_fp16"].size(1) >= crop_frames]
        self.crop_frames = crop_frames
        self.hop_size = hop_size
        self.crop_samples = crop_frames * hop_size
        self.noise_aug_prob = noise_aug_prob
        self.noise_aug_scale = noise_aug_scale
        self.is_val = is_val

    def __len__(self) -> int:
        return len(self.items)

    def __getitem__(self, idx: int):
        rec = self.items[idx]
        lat = rec["latents_fp16"].float()  # [256, T]
        T = lat.size(1)
        if self.is_val:
            start_f = (T - self.crop_frames) // 2
        else:
            start_f = random.randint(0, T - self.crop_frames)
        lat_crop = lat[:, start_f : start_f + self.crop_frames]
        m_q, logs_q = lat_crop.chunk(2, dim=0)  # [128, F]
        if self.is_val:
            # Fixed reproducible sample for val
            gen = torch.Generator().manual_seed(1234 + idx)
            z = m_q + torch.randn(m_q.shape, generator=gen) * torch.exp(logs_q)
        else:
            z = m_q + torch.randn_like(m_q) * torch.exp(logs_q)
            if random.random() < self.noise_aug_prob:
                z = z + torch.randn_like(z) * (self.noise_aug_scale * z.std().clamp(min=0.1))

        start_s = start_f * self.hop_size
        wav, sr = sf.read(
            rec["audio_path"],
            start=start_s,
            stop=start_s + self.crop_samples,
            dtype="float32",
        )
        if wav.ndim > 1:
            wav = wav.mean(axis=1)
        if len(wav) < self.crop_samples:
            wav = np.pad(wav, (0, self.crop_samples - len(wav)))
        return z, torch.from_numpy(wav[: self.crop_samples]).unsqueeze(0)


def main():
    rank = int(os.environ["RANK"])
    local_rank = int(os.environ["LOCAL_RANK"])
    world_size = int(os.environ["WORLD_SIZE"])
    dist.init_process_group("nccl")
    torch.cuda.set_device(local_rank)
    device = torch.device("cuda", local_rank)

    max_steps = int(os.environ.get("VOCOS_STEPS", "18000"))
    gan_start = int(os.environ.get("VOCOS_GAN_START", "2000"))
    batch_per_gpu = int(os.environ.get("VOCOS_BS", "16"))
    lr_g = float(os.environ.get("VOCOS_LR", "2e-4"))
    out_dir = Path(os.environ["VOCOS_OUT_DIR"])
    out_dir.mkdir(parents=True, exist_ok=True)

    torch.manual_seed(42 + rank)
    random.seed(42 + rank)
    np.random.seed(42 + rank)
    torch.backends.cuda.matmul.allow_tf32 = True
    torch.backends.cudnn.allow_tf32 = True

    if rank == 0:
        diff = self_test_streaming_equivalence()
        print(f"[A1] Streaming equivalence check PASSED (max_diff={diff:.2e})", flush=True)

    train_items = load_cache(Path("/vol/mini_mf/latents_cache/train"))
    val_items = load_cache(Path("/vol/mini_mf/latents_cache/val"))
    train_ds = VocosLatentAudioDataset(train_items, crop_frames=32, is_val=False)
    val_ds = VocosLatentAudioDataset(val_items, crop_frames=32, is_val=True)
    if rank == 0:
        print(f"[A1] Dataset: train={len(train_ds)} clips, val={len(val_ds)} clips", flush=True)

    sampler = DistributedSampler(train_ds, num_replicas=world_size, rank=rank, shuffle=True, drop_last=True)
    train_loader = DataLoader(
        train_ds,
        batch_size=batch_per_gpu,
        sampler=sampler,
        num_workers=4,
        pin_memory=True,
        drop_last=True,
        persistent_workers=True,
    )
    val_loader = DataLoader(val_ds, batch_size=16, shuffle=False, num_workers=2, pin_memory=True)

    cfg = Vocos48kConfig()
    gen = Vocos48kCausal(cfg).to(device)
    ema_gen = copy.deepcopy(gen).eval()
    for p in ema_gen.parameters():
        p.requires_grad_(False)

    mpd = MultiPeriodDiscriminator().to(device)
    mrd = MultiResolutionDiscriminator().to(device)
    mel_stft_loss = MultiResMelSTFTLoss(sample_rate=48000).to(device)

    if rank == 0:
        gp = sum(p.numel() for p in gen.parameters()) / 1e6
        dp = (sum(p.numel() for p in mpd.parameters()) + sum(p.numel() for p in mrd.parameters())) / 1e6
        print(f"[A1] Vocos48kCausal params={gp:.2f}M, Discriminators={dp:.2f}M", flush=True)

    gen_ddp = DDP(gen, device_ids=[local_rank], broadcast_buffers=False)
    mpd_ddp = DDP(mpd, device_ids=[local_rank], broadcast_buffers=False)
    mrd_ddp = DDP(mrd, device_ids=[local_rank], broadcast_buffers=False)

    opt_g = torch.optim.AdamW(gen_ddp.parameters(), lr=lr_g, betas=(0.8, 0.9), weight_decay=0.01)
    opt_d = torch.optim.AdamW(
        list(mpd_ddp.parameters()) + list(mrd_ddp.parameters()),
        lr=lr_g,
        betas=(0.8, 0.9),
        weight_decay=0.01,
    )

    def lr_lambda(step: int) -> float:
        warmup = 500
        if step < warmup:
            return float(step + 1) / float(warmup)
        prog = (step - warmup) / max(1, max_steps - warmup)
        return 0.05 + 0.95 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

    sched_g = torch.optim.lr_scheduler.LambdaLR(opt_g, lr_lambda)
    sched_d = torch.optim.lr_scheduler.LambdaLR(opt_d, lr_lambda)

    # Resume if checkpoint exists
    ckpt_path = out_dir / "train_state.pt"
    step = 0
    if ckpt_path.is_file():
        st = torch.load(ckpt_path, map_location="cpu", weights_only=False)
        gen.load_state_dict(st["gen"])
        ema_gen.load_state_dict(st["ema_gen"])
        mpd.load_state_dict(st["mpd"])
        mrd.load_state_dict(st["mrd"])
        opt_g.load_state_dict(st["opt_g"])
        opt_d.load_state_dict(st["opt_d"])
        sched_g.load_state_dict(st["sched_g"])
        sched_d.load_state_dict(st["sched_d"])
        step = int(st["step"])
        if rank == 0:
            print(f"[A1] Resumed from step {step}", flush=True)

    t0 = time.time()
    epoch = 0
    ema_decay = 0.999
    best_val_mel = 1e9

    while step < max_steps:
        epoch += 1
        sampler.set_epoch(epoch)
        for z, y in train_loader:
            if step >= max_steps:
                break
            z = z.to(device, non_blocking=True)
            y = y.to(device, non_blocking=True)
            use_gan = step >= gan_start

            # --- 1. Discriminator step ---
            d_loss_val = 0.0
            if use_gan:
                with torch.no_grad():
                    with torch.autocast("cuda", dtype=torch.bfloat16):
                        y_hat_det = gen_ddp(z)
                    y_hat_det = y_hat_det.float()
                opt_d.zero_grad(set_to_none=True)
                with torch.autocast("cuda", dtype=torch.bfloat16):
                    yr_p, yg_p, _, _ = mpd_ddp(y, y_hat_det)
                    yr_r, yg_r, _, _ = mrd_ddp(y, y_hat_det)
                    loss_d = discriminator_hinge_loss(yr_p, yg_p) + discriminator_hinge_loss(yr_r, yg_r)
                loss_d.backward()
                torch.nn.utils.clip_grad_norm_(
                    list(mpd_ddp.parameters()) + list(mrd_ddp.parameters()), 10.0
                )
                opt_d.step()
                d_loss_val = float(loss_d.item())

            # --- 2. Generator step ---
            opt_g.zero_grad(set_to_none=True)
            with torch.autocast("cuda", dtype=torch.bfloat16):
                y_hat = gen_ddp(z)
            y_hat_f = y_hat.float()
            mel_l, stft_l = mel_stft_loss(y_hat_f, y)
            loss_g = 45.0 * mel_l + 15.0 * stft_l

            adv_val = 0.0
            fm_val = 0.0
            if use_gan:
                with torch.autocast("cuda", dtype=torch.bfloat16):
                    _, yg_p, fr_p, fg_p = mpd_ddp(y, y_hat_f)
                    _, yg_r, fr_r, fg_r = mrd_ddp(y, y_hat_f)
                    loss_adv = generator_hinge_loss(yg_p) + generator_hinge_loss(yg_r)
                    loss_fm = feature_matching_loss(fr_p, fg_p) + feature_matching_loss(fr_r, fg_r)
                loss_g = loss_g + 1.0 * loss_adv + 2.0 * loss_fm
                adv_val = float(loss_adv.item())
                fm_val = float(loss_fm.item())

            loss_g.backward()
            torch.nn.utils.clip_grad_norm_(gen_ddp.parameters(), 10.0)
            opt_g.step()
            sched_g.step()
            if use_gan:
                sched_d.step()

            # EMA update
            with torch.no_grad():
                d_cur = min(ema_decay, (1.0 + step) / (10.0 + step))
                for p_ema, p in zip(ema_gen.parameters(), gen.parameters()):
                    p_ema.mul_(d_cur).add_(p.data, alpha=1.0 - d_cur)

            step += 1

            if rank == 0 and (step % 200 == 0 or step == 1 or step == max_steps):
                dt = time.time() - t0
                print(
                    f"[A1 step {step:5d}/{max_steps}] mel={mel_l.item():.4f} stft={stft_l.item():.4f} "
                    f"adv={adv_val:.3f} fm={fm_val:.3f} d={d_loss_val:.3f} lr={sched_g.get_last_lr()[0]:.2e} ({dt:.1f}s)",
                    flush=True,
                )

            if rank == 0 and (step % 2000 == 0 or step == max_steps):
                ema_gen.eval()
                val_mels, val_stfts = [], []
                with torch.no_grad():
                    for vz, vy in val_loader:
                        vz = vz.to(device)
                        vy = vy.to(device)
                        vy_hat = ema_gen(vz)
                        vm, vs = mel_stft_loss(vy_hat, vy)
                        val_mels.append(float(vm.item()))
                        val_stfts.append(float(vs.item()))
                vm_mean = float(np.mean(val_mels))
                vs_mean = float(np.mean(val_stfts))
                print(
                    f"  [A1 VAL step {step}] EMA val_mel={vm_mean:.4f} val_stft={vs_mean:.4f}",
                    flush=True,
                )
                ema_gen.save_pretrained(out_dir / f"step_{step:05d}")
                if (step > gan_start and vm_mean < best_val_mel) or step == max_steps:
                    if step > gan_start and vm_mean < best_val_mel:
                        best_val_mel = vm_mean
                    ema_gen.save_pretrained(out_dir / "best")
                torch.save(
                    {
                        "step": step,
                        "gen": gen.state_dict(),
                        "ema_gen": ema_gen.state_dict(),
                        "mpd": mpd.state_dict(),
                        "mrd": mrd.state_dict(),
                        "opt_g": opt_g.state_dict(),
                        "opt_d": opt_d.state_dict(),
                        "sched_g": sched_g.state_dict(),
                        "sched_d": sched_d.state_dict(),
                        "val_mel": vm_mean,
                        "val_stft": vs_mean,
                    },
                    ckpt_path,
                )
                if step == max_steps:
                    ema_gen.save_pretrained(out_dir / "final")

    dist.barrier()
    dist.destroy_process_group()


if __name__ == "__main__":
    main()
'''


@app.function(
    image=base_image,
    gpu="H100:4",
    cpu=16,
    memory=65536,
    timeout=10800,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def train_vocos(
    max_steps: int = 18000,
    gan_start: int = 2000,
    batch_per_gpu: int = 16,
    lr: float = 2e-4,
    run_name: str = "vocos_48k_v1",
) -> dict:
    out_dir = VOL_ROOT / "mini_mf" / run_name
    out_dir.mkdir(parents=True, exist_ok=True)
    script_path = out_dir / "_train_vocos.py"
    script_path.write_text(VOCOS_TRAIN_SCRIPT, encoding="utf-8")

    env = os.environ.copy()
    env.update(
        {
            "VOCOS_STEPS": str(max_steps),
            "VOCOS_GAN_START": str(gan_start),
            "VOCOS_BS": str(batch_per_gpu),
            "VOCOS_LR": str(lr),
            "VOCOS_OUT_DIR": str(out_dir),
        }
    )
    cmd = ["torchrun", "--standalone", "--nproc_per_node=4", str(script_path)]
    print("Launching A1 Vocos48kCausal DDP:", " ".join(cmd), flush=True)
    t0 = time.time()
    proc = subprocess.Popen(
        cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1, env=env
    )
    assert proc.stdout is not None
    for line in proc.stdout:
        print(line, end="", flush=True)
        if "VAL step" in line:
            try:
                vol.commit()
            except Exception:
                pass
    rc = proc.wait()
    vol.commit()
    if rc != 0:
        raise RuntimeError(f"train_vocos failed with exit code {rc}")
    return {
        "run_name": run_name,
        "out_dir": str(out_dir),
        "best_dir": str(out_dir / "best"),
        "final_dir": str(out_dir / "final"),
        "elapsed_s": round(time.time() - t0, 1),
    }


# ---------------------------------------------------------------------------
# Stage A2: Depth-prune & distill PatchEncoder (24L -> 4L, 305.5M -> 50.9M)
# ---------------------------------------------------------------------------

PE_DISTILL_SCRIPT = r'''
import copy
import json
import math
import os
import random
import sys
import time
from pathlib import Path

import numpy as np
import torch
import torch.distributed as dist
import torch.nn as nn
import torch.nn.functional as F
from safetensors.torch import save_file
from torch.nn.parallel import DistributedDataParallel as DDP
from torch.utils.data import DataLoader, Dataset
from torch.utils.data.distributed import DistributedSampler

from dots_tts.models.dots_tts.model import DotsTtsModel
from dots_tts.modules.backbone.encoder import VAESemanticEncoder


def load_cache(cache_dir: Path) -> list[dict]:
    items = []
    for p in sorted(cache_dir.glob("shard_*.pt")):
        items.extend(torch.load(p, map_location="cpu", weights_only=False))
    return items


class LatentSeqDataset(Dataset):
    def __init__(self, items: list[dict], max_frames: int = 300, is_val: bool = False):
        # Multiple of 4 frames (1 patch = 4 frames)
        self.items = items
        self.max_frames = (max_frames // 4) * 4
        self.is_val = is_val

    def __len__(self) -> int:
        return len(self.items)

    def __getitem__(self, idx: int):
        lat = self.items[idx]["latents_fp16"].float()  # [256, T]
        T = (lat.size(1) // 4) * 4
        if T > self.max_frames:
            if self.is_val:
                s = 0
            else:
                s = random.randint(0, (T - self.max_frames) // 4) * 4
            lat = lat[:, s : s + self.max_frames]
            T = self.max_frames
        else:
            lat = lat[:, :T]
        m_q, logs_q = lat.chunk(2, dim=0)  # [128, T]
        if self.is_val:
            gen = torch.Generator().manual_seed(777 + idx)
            z = m_q + torch.randn(m_q.shape, generator=gen) * torch.exp(logs_q)
        else:
            z = m_q + torch.randn_like(m_q) * torch.exp(logs_q)
        return z.transpose(0, 1)  # [T, 128]


def collate_latents(batch: list[torch.Tensor]):
    lens = torch.tensor([x.size(0) for x in batch], dtype=torch.long)
    max_t = int(lens.max().item())
    out = torch.zeros((len(batch), max_t, batch[0].size(-1)), dtype=torch.float32)
    for i, x in enumerate(batch):
        out[i, : x.size(0)] = x
    return out, lens


def run_with_hidden(pe: VAESemanticEncoder, z: torch.Tensor, ds_lens: torch.Tensor):
    x = pe._downsample(z)
    x = pe.in_proj(x)
    hiddens = []
    for layer in pe.encoder.layers:
        x = layer(x, x_lens=ds_lens, causal=pe.encoder.causal)
        hiddens.append(x)
    out = pe._project_embeddings(x)
    return out, hiddens


def main():
    rank = int(os.environ["RANK"])
    local_rank = int(os.environ["LOCAL_RANK"])
    world_size = int(os.environ["WORLD_SIZE"])
    dist.init_process_group("nccl")
    torch.cuda.set_device(local_rank)
    device = torch.device("cuda", local_rank)

    teacher_path = os.environ["TEACHER_MODEL_PATH"]
    num_layers = int(os.environ.get("PE_LAYERS", "4"))
    max_steps = int(os.environ.get("PE_STEPS", "4000"))
    batch_per_gpu = int(os.environ.get("PE_BS", "16"))
    lr = float(os.environ.get("PE_LR", "3e-4"))
    out_dir = Path(os.environ["PE_OUT_DIR"])
    out_dir.mkdir(parents=True, exist_ok=True)

    torch.manual_seed(42 + rank)
    random.seed(42 + rank)
    torch.backends.cuda.matmul.allow_tf32 = True

    base = DotsTtsModel.from_pretrained(teacher_path)
    teacher_pe = base.core.patch_encoder.to(device).eval()
    for p in teacher_pe.parameters():
        p.requires_grad_(False)

    t_layers = len(teacher_pe.encoder.layers)  # 24
    # Evenly spaced source layer indices (always including first & last)
    src_indices = [
        round(i * (t_layers - 1) / max(1, num_layers - 1)) for i in range(num_layers)
    ]
    align_targets = [
        round((i + 1) * t_layers / num_layers) - 1 for i in range(num_layers)
    ]

    s_cfg = base.config.model_copy(deep=True)
    s_cfg.PatchEncoder.num_layers = num_layers
    student_pe = VAESemanticEncoder(
        in_dim=base.core.latent_dim,
        out_dim=base.core.llm_hidden_size,
        config=s_cfg,
    ).to(device)

    # Warm-start from teacher projections + spaced layers
    with torch.no_grad():
        student_pe.ds_proj.load_state_dict(teacher_pe.ds_proj.state_dict())
        student_pe.in_proj.load_state_dict(teacher_pe.in_proj.state_dict())
        student_pe.out_proj.load_state_dict(teacher_pe.out_proj.state_dict())
        for s_i, t_i in enumerate(src_indices):
            student_pe.encoder.layers[s_i].load_state_dict(
                teacher_pe.encoder.layers[t_i].state_dict()
            )

    del base
    torch.cuda.empty_cache()

    if rank == 0:
        tp = sum(p.numel() for p in teacher_pe.parameters()) / 1e6
        sp = sum(p.numel() for p in student_pe.parameters()) / 1e6
        print(
            f"[A2] PatchEncoder {t_layers}L ({tp:.1f}M) -> {num_layers}L ({sp:.1f}M) | "
            f"init_layers={src_indices} align_targets={align_targets}",
            flush=True,
        )

    train_items = load_cache(Path("/vol/mini_mf/latents_cache/train"))
    val_items = load_cache(Path("/vol/mini_mf/latents_cache/val"))
    train_ds = LatentSeqDataset(train_items, max_frames=320, is_val=False)
    val_ds = LatentSeqDataset(val_items, max_frames=320, is_val=True)

    sampler = DistributedSampler(train_ds, num_replicas=world_size, rank=rank, shuffle=True, drop_last=True)
    train_loader = DataLoader(
        train_ds,
        batch_size=batch_per_gpu,
        sampler=sampler,
        num_workers=4,
        pin_memory=True,
        collate_fn=collate_latents,
        drop_last=True,
        persistent_workers=True,
    )
    val_loader = DataLoader(
        val_ds, batch_size=16, shuffle=False, num_workers=2, collate_fn=collate_latents
    )

    class PEWithHiddens(nn.Module):
        def __init__(self, pe: VAESemanticEncoder):
            super().__init__()
            self.pe = pe

        def forward(self, z: torch.Tensor, ds_lens: torch.Tensor):
            return run_with_hidden(self.pe, z, ds_lens)

    student_ddp = DDP(PEWithHiddens(student_pe), device_ids=[local_rank])
    opt = torch.optim.AdamW(student_ddp.parameters(), lr=lr, weight_decay=0.01)

    def lr_lambda(step: int) -> float:
        warmup = 200
        if step < warmup:
            return float(step + 1) / float(warmup)
        prog = (step - warmup) / max(1, max_steps - warmup)
        return 0.02 + 0.98 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

    sched = torch.optim.lr_scheduler.LambdaLR(opt, lr_lambda)

    t0 = time.time()
    step = 0
    epoch = 0
    best_val_cos = -1.0

    def evaluate():
        student_pe.eval()
        mse_sum, ref_sq_sum, cos_sum, count = 0.0, 0.0, 0.0, 0
        with torch.no_grad():
            for z, lens in val_loader:
                z = z.to(device)
                lens = lens.to(device)
                ds_lens = lens // 2
                p_lens = lens // 4
                with torch.autocast("cuda", dtype=torch.bfloat16):
                    t_out, _ = run_with_hidden(teacher_pe, z, ds_lens)
                    s_out, _ = run_with_hidden(student_pe, z, ds_lens)
                t_out = t_out.float()
                s_out = s_out.float()
                P = t_out.size(1)
                mask = torch.arange(P, device=device).unsqueeze(0) < p_lens.unsqueeze(1)
                t_v = t_out[mask]
                s_v = s_out[mask]
                mse_sum += float(((s_v - t_v) ** 2).sum().item())
                ref_sq_sum += float((t_v ** 2).sum().item())
                cos_sum += float(F.cosine_similarity(s_v, t_v, dim=-1).sum().item())
                count += int(t_v.size(0))
        student_pe.train()
        rel_l2 = math.sqrt(mse_sum / max(ref_sq_sum, 1e-8))
        cos_mean = cos_sum / max(count, 1)
        mse_mean = mse_sum / max(count * 1536, 1)
        return mse_mean, rel_l2, cos_mean

    if rank == 0:
        vmse, vrel, vcos = evaluate()
        print(f"[A2 step     0] init val_mse={vmse:.5f} rel_l2={vrel:.4f} cos={vcos:.5f}", flush=True)

    while step < max_steps:
        epoch += 1
        sampler.set_epoch(epoch)
        for z, lens in train_loader:
            if step >= max_steps:
                break
            z = z.to(device, non_blocking=True)
            lens = lens.to(device, non_blocking=True)
            ds_lens = lens // 2
            p_lens = lens // 4

            with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
                t_out, t_hids = run_with_hidden(teacher_pe, z, ds_lens)

            opt.zero_grad(set_to_none=True)
            with torch.autocast("cuda", dtype=torch.bfloat16):
                s_out, s_hids = student_ddp(z, ds_lens)
                P = t_out.size(1)
                pmask = torch.arange(P, device=device).unsqueeze(0) < p_lens.unsqueeze(1)
                t_v = t_out[pmask].float()
                s_v = s_out[pmask].float()

                loss_mse = F.mse_loss(s_v, t_v)
                loss_cos = (1.0 - F.cosine_similarity(s_v, t_v, dim=-1)).mean()

                # Intermediate layer hint alignment
                D = t_hids[0].size(1)
                dmask = torch.arange(D, device=device).unsqueeze(0) < ds_lens.unsqueeze(1)
                loss_hid = loss_mse.new_zeros(())
                for si, ti in enumerate(align_targets):
                    loss_hid = loss_hid + F.mse_loss(
                        s_hids[si][dmask].float(), t_hids[ti][dmask].float()
                    )
                loss_hid = loss_hid / len(align_targets)
                loss = loss_mse + 0.5 * loss_cos + 0.1 * loss_hid

            loss.backward()
            torch.nn.utils.clip_grad_norm_(student_ddp.parameters(), 1.0)
            opt.step()
            sched.step()
            step += 1

            if rank == 0 and (step % 200 == 0 or step == 1 or step == max_steps):
                print(
                    f"[A2 step {step:4d}/{max_steps}] mse={loss_mse.item():.5f} "
                    f"cos={1.0 - loss_cos.item():.5f} hid={loss_hid.item():.5f} "
                    f"lr={sched.get_last_lr()[0]:.2e} ({time.time()-t0:.1f}s)",
                    flush=True,
                )

            if rank == 0 and (step % 1000 == 0 or step == max_steps):
                vmse, vrel, vcos = evaluate()
                print(
                    f"  [A2 VAL step {step}] val_mse={vmse:.5f} rel_l2={vrel:.4f} cos={vcos:.5f}",
                    flush=True,
                )
                if vcos > best_val_cos or step == max_steps:
                    if vcos > best_val_cos:
                        best_val_cos = vcos
                    sd = {k: v.detach().cpu().contiguous() for k, v in student_pe.state_dict().items()}
                    save_file(sd, str(out_dir / "patch_encoder.safetensors"))
                    (out_dir / "meta.json").write_text(
                        json.dumps(
                            {
                                "num_layers": num_layers,
                                "src_indices": src_indices,
                                "step": step,
                                "val_mse": round(vmse, 6),
                                "val_rel_l2": round(vrel, 5),
                                "val_cos": round(vcos, 5),
                            },
                            indent=2,
                        ),
                        encoding="utf-8",
                    )

    dist.barrier()
    dist.destroy_process_group()


if __name__ == "__main__":
    main()
'''


@app.function(
    image=base_image,
    gpu="H100:4",
    cpu=16,
    memory=65536,
    timeout=3600,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def train_patch_encoder(
    pe_layers: int = 4,
    max_steps: int = 4000,
    batch_per_gpu: int = 16,
    lr: float = 3e-4,
    run_name: str = "patch_encoder_4l",
) -> dict:
    out_dir = VOL_ROOT / "mini_mf" / run_name
    out_dir.mkdir(parents=True, exist_ok=True)
    script_path = out_dir / "_train_pe.py"
    script_path.write_text(PE_DISTILL_SCRIPT, encoding="utf-8")

    env = os.environ.copy()
    env.update(
        {
            "TEACHER_MODEL_PATH": TEACHER_MODEL_PATH,
            "PE_LAYERS": str(pe_layers),
            "PE_STEPS": str(max_steps),
            "PE_BS": str(batch_per_gpu),
            "PE_LR": str(lr),
            "PE_OUT_DIR": str(out_dir),
        }
    )
    cmd = ["torchrun", "--standalone", "--nproc_per_node=4", str(script_path)]
    print("Launching A2 PatchEncoder Distillation:", " ".join(cmd), flush=True)
    t0 = time.time()
    proc = subprocess.Popen(
        cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1, env=env
    )
    assert proc.stdout is not None
    for line in proc.stdout:
        print(line, end="", flush=True)
        if "VAL step" in line:
            try:
                vol.commit()
            except Exception:
                pass
    rc = proc.wait()
    vol.commit()
    if rc != 0:
        raise RuntimeError(f"train_patch_encoder failed with exit code {rc}")
    meta = json.loads((out_dir / "meta.json").read_text(encoding="utf-8"))
    meta["elapsed_s"] = round(time.time() - t0, 1)
    meta["out_dir"] = str(out_dir)
    return meta


# ---------------------------------------------------------------------------
# Stage A3: Depth-prune & CFG-baked MeanFlow distill DiT (18L -> 6L / 4L)
# ---------------------------------------------------------------------------

DIT_MEANFLOW_SCRIPT = r'''
import copy
import json
import math
import os
import random
import sys
import time
from pathlib import Path
from typing import Any

import numpy as np
import torch
import torch.distributed as dist
import torch.nn as nn
import torch.nn.functional as F
from einops import rearrange
from safetensors.torch import load_file
from torch.nn.parallel import DistributedDataParallel as DDP

from dots_tts.config import app as app_config
from dots_tts.data import builders as data_module
from dots_tts.models.dots_tts.config import MeanFlowConfig
from dots_tts.models.dots_tts.model import DotsTtsModel
from dots_tts.modules.backbone.dit import DiT
from dots_tts.modules.backbone.encoder import VAESemanticEncoder
from dots_tts.utils import util as util_module


def build_pruned_meanflow_student(
    teacher_path: str,
    dit_layers: int,
    pe_dir: str | None,
) -> tuple[DotsTtsModel, list[int]]:
    student = DotsTtsModel.from_pretrained(teacher_path)
    student.set_cfg_droprate(cfg_droprate=0.0, xvec_drop_rate=0.0)

    # 1. Optionally swap in our distilled 4L PatchEncoder
    if pe_dir and (Path(pe_dir) / "patch_encoder.safetensors").is_file():
        meta = json.loads((Path(pe_dir) / "meta.json").read_text(encoding="utf-8"))
        pe_layers = int(meta["num_layers"])
        student.config.PatchEncoder.num_layers = pe_layers
        student.core.config.PatchEncoder.num_layers = pe_layers
        new_pe = VAESemanticEncoder(
            in_dim=student.core.latent_dim,
            out_dim=student.core.llm_hidden_size,
            config=student.config,
        )
        new_pe.load_state_dict(
            load_file(str(Path(pe_dir) / "patch_encoder.safetensors"), device="cpu"),
            strict=True,
        )
        student.core.patch_encoder = new_pe

    # 2. Prune DiT 18L -> dit_layers and enable MeanFlow duration embedding
    old_dit = student.core.velocity_field_predictor
    t_layers = len(old_dit.blocks)
    src_indices = [
        round(i * (t_layers - 1) / max(1, dit_layers - 1)) for i in range(dit_layers)
    ]

    mf_cfg = MeanFlowConfig(enabled=True, use_duration_embedding=True)
    student.config.meanflow = mf_cfg
    student.config.sampling = None
    student.core.meanflow_config = mf_cfg
    student.core.mode = "meanflow"
    student.config.DiT.num_layers = dit_layers
    student.core.config.DiT.num_layers = dit_layers

    new_dit = DiT(
        in_dim=student.core.fm_hidden_size,
        out_dim=student.core.latent_dim,
        transformer_config=student.config.DiT,
        mode="meanflow",
    )
    with torch.no_grad():
        new_dit.input_layer.load_state_dict(old_dit.input_layer.state_dict())
        new_dit.time_embedder.load_state_dict(old_dit.time_embedder.state_dict())
        new_dit.output_layer.load_state_dict(old_dit.output_layer.state_dict())
        for si, ti in enumerate(src_indices):
            new_dit.blocks[si].load_state_dict(old_dit.blocks[ti].state_dict())
        nn.init.zeros_(new_dit.duration_embedder.mlp[-1].weight)
        nn.init.zeros_(new_dit.duration_embedder.mlp[-1].bias)
    student.core.velocity_field_predictor = new_dit

    # Freeze everything except DiT (velocity_field_predictor)
    for p in student.parameters():
        p.requires_grad_(False)
    for p in student.core.velocity_field_predictor.parameters():
        p.requires_grad_(True)
    return student, src_indices


@torch.no_grad()
def compute_teacher_target_bf16(
    teacher: DotsTtsModel,
    *,
    xt: torch.Tensor,
    t: torch.Tensor,
    delta_t: torch.Tensor,
    prefix_data: dict[str, Any],
    g_cond: torch.Tensor,
    uncond_prefix_data: dict[str, Any],
    uncond_g_cond: torch.Tensor,
    n_steps: int,
    cfg_scale: float,
) -> torch.Tensor:
    """Fast BF16 teacher ODE rollout with FP32 state accumulator (3.5x faster than upstream FP32!)."""
    teacher_core = teacher.core
    teacher_dit = teacher_core.velocity_field_predictor
    io_helper = teacher_core.io_helper
    noisy_proj = teacher_core.coordinate_proj

    batch_size = xt.size(0)
    latent_lens = prefix_data["latent_lens"]
    latent_patch_size = int(prefix_data["latent_patch_size"])
    anchor_mask = delta_t.float() == 0

    z = xt.float()
    cur_t = t.float()
    safe_dt = delta_t.float().clamp(min=1e-6)
    step_dt = safe_dt / n_steps

    # Stack cond + uncond along batch dim so we do ONE fused DiT call per Euler step!
    pos_both = torch.cat([prefix_data["fm_pos_ids"], uncond_prefix_data["fm_pos_ids"]], dim=0)
    mask_both = torch.cat([prefix_data["fm_seq_mask"], uncond_prefix_data["fm_seq_mask"]], dim=0)
    amask_both = torch.cat([prefix_data["fm_attn_mask"], uncond_prefix_data["fm_attn_mask"]], dim=0)
    g_both = torch.cat([g_cond, uncond_g_cond], dim=0)

    def evaluate(z_in: torch.Tensor, t_val: torch.Tensor) -> torch.Tensor:
        with torch.autocast("cuda", dtype=torch.bfloat16):
            z_bf = z_in.to(torch.bfloat16)
            fm_c = io_helper.replace_noise_latents_in_fm_seq(prefix_data, z_bf, noisy_proj)
            fm_u = io_helper.replace_noise_latents_in_fm_seq(uncond_prefix_data, z_bf, noisy_proj)
            fm_both = torch.cat([fm_c, fm_u], dim=0).to(torch.bfloat16)
            t_both = torch.cat([t_val, t_val], dim=0).to(torch.bfloat16)
            vt_both = teacher_dit(
                x=fm_both,
                timesteps=t_both,
                pos_ids=pos_both,
                mask=mask_both,
                attn_mask=amask_both,
                g_cond=g_both.to(torch.bfloat16),
            )
            vt_c, vt_u = vt_both[:batch_size], vt_both[batch_size:]
            pred_c = io_helper.get_dit_outputs(
                pred_v=vt_c,
                fm_prefix_lengths=prefix_data["fm_prefix_lengths"],
                fm_gen_lengths=prefix_data["fm_gen_lengths"],
                fm_gen_patch_size=prefix_data["fm_gen_patch_size"],
                latent_patch_size=prefix_data["latent_patch_size"],
            ).float()
            pred_u = io_helper.get_dit_outputs(
                pred_v=vt_u,
                fm_prefix_lengths=uncond_prefix_data["fm_prefix_lengths"],
                fm_gen_lengths=uncond_prefix_data["fm_gen_lengths"],
                fm_gen_patch_size=uncond_prefix_data["fm_gen_patch_size"],
                latent_patch_size=uncond_prefix_data["latent_patch_size"],
            ).float()
        pred = pred_c + cfg_scale * (pred_c - pred_u)
        return rearrange(pred, "n p d -> (n p) d")

    v_init_flat = evaluate(z, cur_t)
    # If every sample in the batch is an anchor (dt == 0), skip ODE steps!
    if not bool(anchor_mask.all().item()):
        v_flat = v_init_flat
        for step in range(n_steps):
            if step > 0:
                v_flat = evaluate(z, cur_t)
            new_z = z.clone()
            offset = 0
            for b in range(batch_size):
                length = int(latent_lens[b].item())
                if length <= 0:
                    continue
                if not bool(anchor_mask[b].item()):
                    new_z[b, :length, :] = (
                        z[b, :length, :] + v_flat[offset : offset + length, :] * step_dt[b]
                    )
                offset += length
            z = new_z
            cur_t = cur_t + step_dt

    mean_velocity = (z - xt.float()) / safe_dt.view(-1, 1, 1)
    chunks = []
    offset = 0
    for b in range(batch_size):
        length = int(latent_lens[b].item())
        if length <= 0:
            continue
        if bool(anchor_mask[b].item()):
            tb = v_init_flat[offset : offset + length, :]
        else:
            tb = mean_velocity[b, :length, :]
        chunks.append(rearrange(tb, "(n p) d -> n p d", p=latent_patch_size))
        offset += length
    return torch.cat(chunks, dim=0)


def sample_hybrid_meanflow_times(
    batch_size: int, device: torch.device
) -> tuple[torch.Tensor, torch.Tensor]:
    """Hybrid time sampler:
      - 50% continuous MeanFlow logit-normal(-0.4, 1.0)
      - 30% exact inference-grid (2-step & 4-step) so 2/4-NFE inference is razor-sharp!
      - 20% anchor (dt=0, teacher CFG velocity)
    """
    t_out = torch.empty(batch_size, device=device, dtype=torch.float32)
    dt_out = torch.empty(batch_size, device=device, dtype=torch.float32)
    grid_pairs = [
        (0.0, 0.5),
        (0.5, 0.5),
        (0.0, 0.25),
        (0.25, 0.25),
        (0.5, 0.25),
        (0.75, 0.25),
    ]
    for b in range(batch_size):
        r = random.random()
        if r < 0.20:
            # Anchor dt = 0
            t_val = float(torch.sigmoid(torch.randn(()) * 1.0 - 0.4).item())
            t_out[b] = t_val
            dt_out[b] = 0.0
        elif r < 0.50:
            # Exact inference grid
            tv, dv = random.choice(grid_pairs)
            t_out[b] = tv
            dt_out[b] = dv
        else:
            # Continuous MeanFlow
            a = float(torch.sigmoid(torch.randn(()) * 1.0 - 0.4).item())
            c = float(torch.sigmoid(torch.randn(()) * 1.0 - 0.4).item())
            t_out[b] = min(a, c)
            dt_out[b] = abs(a - c)
    return t_out, dt_out


def _run_llm_hiddens(
    core,
    input_ids: torch.Tensor,
    input_ids_lengths: torch.Tensor,
    input_span_mask: torch.Tensor,
    latents_sampled_raw: torch.Tensor,
    latent_lengths: torch.Tensor,
) -> tuple[torch.Tensor, torch.Tensor]:
    patch_embeddings = core.patch_encoder(
        latents_sampled_raw.to(core.patch_encoder.input_dtype), x_lens=latent_lengths
    )
    valid_patch_counts = latent_lengths // core.latent_patch_size
    inputs_embeds = core.llm.get_input_embeddings()(input_ids).clone()
    patch_embeddings = patch_embeddings.to(inputs_embeds.dtype)
    for b in range(input_ids.size(0)):
        span_num = int(input_span_mask[b].sum().item())
        if span_num == 0:
            continue
        indices = input_span_mask[b].nonzero(as_tuple=False).squeeze(-1)
        inputs_embeds[b, indices, :] = patch_embeddings[b, :span_num, :]
    _, llm_seq_mask, _ = core.causal_helper.create_causal_mask_and_pos(
        seq_lens=input_ids_lengths, max_len=input_ids.size(1)
    )
    # Run base Qwen transformer directly (skipping unused 151k lm_head!)
    base_llm = core._llm_base_model()
    out = base_llm(
        inputs_embeds=inputs_embeds,
        attention_mask=llm_seq_mask.long(),
        use_cache=False,
        return_dict=True,
    )
    return out.last_hidden_state, inputs_embeds


def main():
    rank = int(os.environ["RANK"])
    local_rank = int(os.environ["LOCAL_RANK"])
    world_size = int(os.environ["WORLD_SIZE"])
    dist.init_process_group("nccl")
    torch.cuda.set_device(local_rank)
    device = torch.device("cuda", local_rank)

    teacher_path = os.environ["TEACHER_MODEL_PATH"]
    cfg_path = os.environ["MF_CONFIG_PATH"]
    pe_dir = os.environ.get("PE_DIR", "")
    dit_layers = int(os.environ.get("DIT_LAYERS", "6"))
    max_steps = int(os.environ.get("DIT_STEPS", "2500"))
    grad_accum = int(os.environ.get("DIT_GRAD_ACCUM", "2"))
    lr = float(os.environ.get("DIT_LR", "1.5e-4"))
    teacher_steps = int(os.environ.get("TEACHER_STEPS", "8"))
    cfg_scale = float(os.environ.get("DISTILL_CFG_SCALE", "1.05"))
    speaker_scale = float(os.environ.get("SPEAKER_SCALE", "1.5"))
    out_dir = Path(os.environ["DIT_OUT_DIR"])
    out_dir.mkdir(parents=True, exist_ok=True)

    torch.manual_seed(42 + rank)
    random.seed(42 + rank)
    np.random.seed(42 + rank)
    torch.backends.cuda.matmul.allow_tf32 = True

    student, src_indices = build_pruned_meanflow_student(teacher_path, dit_layers, pe_dir)
    student = student.to(device)
    teacher = DotsTtsModel.from_pretrained(teacher_path).to(device).eval()
    for p in teacher.parameters():
        p.requires_grad_(False)

    # Share frozen vocoder & xvector_extractor weights to save GPU VRAM!
    student.vocoder = teacher.vocoder
    student.xvector_extractor = teacher.xvector_extractor

    # Keep frozen LLM + PatchEncoder in BF16 on GPU for speed & memory!
    teacher.core.llm.to(torch.bfloat16)
    teacher.core.patch_encoder.to(torch.bfloat16)
    teacher.core.velocity_field_predictor.to(torch.bfloat16)
    student.core.llm.to(torch.bfloat16)
    student.core.patch_encoder.to(torch.bfloat16)

    # Wrap ONLY the trainable DiT in DDP (fast, zero unused-param overhead!)
    student_dit = student.core.velocity_field_predictor
    ema_dit = copy.deepcopy(student_dit).eval()
    for p in ema_dit.parameters():
        p.requires_grad_(False)
    dit_ddp = DDP(student_dit, device_ids=[local_rank])

    if rank == 0:
        dp = sum(p.numel() for p in student_dit.parameters()) / 1e6
        print(
            f"[A3] Pruned MeanFlow DiT {dit_layers}L ({dp:.1f}M params) | init={src_indices} | "
            f"teacher_steps={teacher_steps} cfg={cfg_scale} speaker_scale={speaker_scale} pe_dir={pe_dir}",
            flush=True,
        )

    # Build exact upstream dots.tts dataloader (with distributed rank sharding via dummy accelerator)
    class _RankAcc:
        def __init__(self, r, ws):
            self.process_index = r
            self.num_processes = ws
            self.is_main_process = r == 0

    acc = _RankAcc(rank, world_size)
    app_cfg = app_config.load_config(cfg_path)
    tokenizer = student.tokenizer
    train_ds = data_module.build_training_dataset(
        app_cfg.train_data, tokenizer=tokenizer, seed=42, accelerator=acc
    )
    train_loader = data_module.build_training_dataloader(
        train_ds, app_cfg.train_data, tokenizer=tokenizer
    )
    val_cfg = app_cfg.val_data.model_copy(deep=True)
    val_cfg.num_tokens_per_epoch = None
    val_ds = data_module.build_validation_dataset(
        val_cfg, tokenizer=tokenizer, seed=42, accelerator=acc
    )
    val_loader = data_module.build_validation_dataloader(
        val_ds, val_cfg, tokenizer=tokenizer
    )

    opt = torch.optim.AdamW(dit_ddp.parameters(), lr=lr, weight_decay=0.01)
    warmup = 100

    def lr_lambda(step: int) -> float:
        if step < warmup:
            return float(step + 1) / float(warmup)
        prog = (step - warmup) / max(1, max_steps - warmup)
        return 0.05 + 0.95 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

    sched = torch.optim.lr_scheduler.LambdaLR(opt, lr_lambda)

    def move_batch(b: dict[str, Any]) -> dict[str, Any]:
        return {k: (v.to(device, non_blocking=True) if torch.is_tensor(v) else v) for k, v in b.items()}

    def compute_step_loss(raw_batch: dict[str, Any], use_ema: bool = False) -> torch.Tensor:
        batch = student.prepare_training_batch(move_batch(raw_batch))
        processed = student.prepare_training_inputs(batch)
        input_ids = processed["input_ids"]
        input_ids_lengths = processed["input_ids_lengths"]
        input_span_mask = batch["input_span_mask"]
        output_span_mask = batch["output_span_mask"]
        fm_patch_mask = batch["loss_masks"]["fm_loss"]
        latents_raw = processed["latents_sampled"]  # [B, T, 128] unnormalized
        latent_lengths = processed["latent_lengths"]
        B = input_ids.size(0)

        latents_norm = student.core.io_helper.normalize(latents_raw).float()

        with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
            # Student hidden path uses our distilled 4L PatchEncoder + frozen 28L LLM
            s_llm_hid, s_in_emb = _run_llm_hiddens(
                student.core, input_ids, input_ids_lengths, input_span_mask, latents_raw, latent_lengths
            )
            # Teacher hidden path uses original 24L PatchEncoder + frozen 28L LLM (pure ground-truth!)
            t_llm_hid, t_in_emb = _run_llm_hiddens(
                teacher.core, input_ids, input_ids_lengths, input_span_mask, latents_raw, latent_lengths
            )

            s_hid_fm = torch.where(output_span_mask.unsqueeze(-1), s_llm_hid, s_in_emb)
            t_hid_fm = torch.where(output_span_mask.unsqueeze(-1), t_llm_hid, t_in_emb)

            xvec_scaled = processed["xvector"].float() * speaker_scale
            t_xvec_cond = teacher.core.xvec_proj(xvec_scaled)
            s_xvec_cond = student.core.xvec_proj(xvec_scaled)

        t_vec, dt_vec = sample_hybrid_meanflow_times(B, device)
        z0 = torch.randn_like(latents_norm)
        xt = student.core.fm_helper.sample_x_t(z0, latents_norm, t_vec.view(-1, 1, 1))

        zero_cfg = torch.zeros(B, device=device, dtype=torch.bool)
        ones_cfg = torch.ones(B, device=device, dtype=torch.bool)

        with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
            t_prefix = teacher.core.io_helper.prepare_meanflow_inputs_for_dit(
                hiddens=t_hid_fm.float(),
                latents=latents_norm,
                latent_lens=latent_lengths,
                hidden_proj=teacher.core.hidden_proj,
                latent_proj=teacher.core.latent_proj,
                noisy_proj=teacher.core.coordinate_proj,
                span_mask=output_span_mask,
                hidden_patch_size=teacher.core.hidden_patch_size,
                latent_patch_size=teacher.core.latent_patch_size,
                cfg_mask=zero_cfg,
                noise_latents=xt,
            )
            t_uncond_prefix = teacher.core.io_helper.prepare_meanflow_inputs_for_dit(
                hiddens=t_hid_fm.float(),
                latents=latents_norm,
                latent_lens=latent_lengths,
                hidden_proj=teacher.core.hidden_proj,
                latent_proj=teacher.core.latent_proj,
                noisy_proj=teacher.core.coordinate_proj,
                span_mask=output_span_mask,
                hidden_patch_size=teacher.core.hidden_patch_size,
                latent_patch_size=teacher.core.latent_patch_size,
                cfg_mask=ones_cfg,
                noise_latents=xt,
            )
            s_prefix = student.core.io_helper.prepare_meanflow_inputs_for_dit(
                hiddens=s_hid_fm.float(),
                latents=latents_norm,
                latent_lens=latent_lengths,
                hidden_proj=student.core.hidden_proj,
                latent_proj=student.core.latent_proj,
                noisy_proj=student.core.coordinate_proj,
                span_mask=output_span_mask,
                hidden_patch_size=student.core.hidden_patch_size,
                latent_patch_size=student.core.latent_patch_size,
                cfg_mask=zero_cfg,
                noise_latents=xt,
            )

        target = compute_teacher_target_bf16(
            teacher,
            xt=xt,
            t=t_vec,
            delta_t=dt_vec,
            prefix_data=t_prefix,
            g_cond=t_xvec_cond,
            uncond_prefix_data=t_uncond_prefix,
            uncond_g_cond=torch.zeros_like(t_xvec_cond),
            n_steps=teacher_steps,
            cfg_scale=cfg_scale,
        )

        dit_mod = ema_dit if use_ema else dit_ddp
        with torch.autocast("cuda", dtype=torch.bfloat16):
            student_vt = dit_mod(
                x=s_prefix["fm_seq"].to(torch.bfloat16),
                timesteps=t_vec.to(torch.bfloat16),
                duration=dt_vec.to(torch.bfloat16),
                pos_ids=s_prefix["fm_pos_ids"],
                mask=s_prefix["fm_seq_mask"],
                attn_mask=s_prefix["fm_attn_mask"],
                g_cond=s_xvec_cond.to(torch.bfloat16),
            )
            pred = student.core.io_helper.get_dit_outputs(
                pred_v=student_vt,
                fm_prefix_lengths=s_prefix["fm_prefix_lengths"],
                fm_gen_lengths=s_prefix["fm_gen_lengths"],
                fm_gen_patch_size=s_prefix["fm_gen_patch_size"],
                latent_patch_size=s_prefix["latent_patch_size"],
            )

        # Masked patch MSE loss
        per_patch = (pred.float() - target.float()).pow(2).mean(dim=(1, 2))
        mask_flat = []
        for b in range(B):
            cnt = int(output_span_mask[b].sum().item())
            if cnt > 0:
                mask_flat.append(fm_patch_mask[b, :cnt].float())
        weights = torch.cat(mask_flat, dim=0)
        return (per_patch * weights).sum() / weights.sum().clamp(min=1e-6)

    def save_exported_checkpoint(tag: str):
        # Save EMA DiT weights into a clean native DotsTtsModel pretrained dir!
        save_dir = out_dir / tag / "model"
        orig_dit = student.core.velocity_field_predictor
        # Temporarily convert frozen bf16 modules back to fp32? No, bf16 or fp32 both load cleanly;
        # keep exact weight dtype consistent (convert EMA DiT + frozen back to fp32 CPU when saving)
        student.core.velocity_field_predictor = ema_dit
        student.save_pretrained(save_dir)
        student.core.velocity_field_predictor = orig_dit
        print(f"  [A3] Saved native DotsTtsModel checkpoint -> {save_dir}", flush=True)

    t0 = time.time()
    opt_step = 0
    micro = 0
    epoch = 0
    ema_decay = 0.995
    running_loss = 0.0
    running_cnt = 0
    opt.zero_grad(set_to_none=True)

    while opt_step < max_steps:
        epoch += 1
        train_loader.set_epoch(epoch)
        for raw_batch in train_loader:
            if opt_step >= max_steps:
                break
            if int(raw_batch["input_ids"].size(0)) == 0:
                continue
            sync_now = (micro + 1) % grad_accum == 0
            ctx = dit_ddp.no_sync() if not sync_now else torch.enable_grad()
            with ctx:
                loss = compute_step_loss(raw_batch, use_ema=False)
                (loss / grad_accum).backward()
            running_loss += float(loss.item())
            running_cnt += 1
            micro += 1

            if sync_now:
                torch.nn.utils.clip_grad_norm_(dit_ddp.parameters(), 1.0)
                opt.step()
                sched.step()
                opt.zero_grad(set_to_none=True)
                with torch.no_grad():
                    d_cur = min(ema_decay, (1.0 + opt_step) / (10.0 + opt_step))
                    for p_ema, p in zip(ema_dit.parameters(), student_dit.parameters()):
                        p_ema.mul_(d_cur).add_(p.data, alpha=1.0 - d_cur)
                opt_step += 1

                if rank == 0 and (opt_step % 25 == 0 or opt_step == 1 or opt_step == max_steps):
                    avg_l = running_loss / max(1, running_cnt)
                    running_loss, running_cnt = 0.0, 0
                    print(
                        f"[A3 {dit_layers}L step {opt_step:4d}/{max_steps}] "
                        f"mf_mse={avg_l:.5f} lr={sched.get_last_lr()[0]:.2e} ({time.time()-t0:.1f}s)",
                        flush=True,
                    )

                if opt_step % 400 == 0 or opt_step == max_steps:
                    if rank == 0:
                        val_losses = []
                        val_loader.set_epoch(0)
                        with torch.no_grad():
                            for vi, vb in enumerate(val_loader):
                                if vi >= 15:
                                    break
                                val_losses.append(float(compute_step_loss(vb, use_ema=True).item()))
                        vmean = float(np.mean(val_losses)) if val_losses else 0.0
                        print(
                            f"  [A3 {dit_layers}L VAL step {opt_step}] ema_val_mse={vmean:.5f}",
                            flush=True,
                        )
                        save_exported_checkpoint(f"checkpoint-{opt_step:06d}")
                        if opt_step == max_steps:
                            save_exported_checkpoint("final")
                    dist.barrier()

    dist.destroy_process_group()


if __name__ == "__main__":
    main()
'''


@app.function(
    image=base_image,
    gpu="H100:4",
    cpu=16,
    memory=131072,
    timeout=14400,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def train_dit_meanflow(
    dit_layers: int = 6,
    max_steps: int = 2500,
    grad_accum: int = 2,
    lr: float = 1.5e-4,
    teacher_steps: int = 8,
    distill_cfg_scale: float = 1.05,
    speaker_scale: float = 1.5,
    pe_run_name: str = "patch_encoder_4l",
    run_name: str = "",
) -> dict:
    import yaml

    if not run_name:
        run_name = f"dit_{dit_layers}l_mf"
    out_dir = VOL_ROOT / "mini_mf" / run_name
    out_dir.mkdir(parents=True, exist_ok=True)
    pe_dir = VOL_ROOT / "mini_mf" / pe_run_name
    ds_root = VOL_ROOT / "dataset_v2"

    cfg = {
        "train_data": {
            "train_audio_sample_rate": 48000,
            "audio_samples_per_llm_token": 7680,
            "sources": [
                {
                    "name": "tgr_v2_single",
                    "weight": 0.7,
                    "pipeline": "basic",
                    "adapter": {
                        "class_name": "JsonlManifestSourceAdapter",
                        "params": {
                            "manifest_path": str(ds_root / "train_single.jsonl"),
                            "shuffle": True,
                        },
                    },
                },
                {
                    "name": "tgr_v2_pairs",
                    "weight": 0.3,
                    "pipeline": "basic",
                    "adapter": {
                        "class_name": "JsonlManifestSourceAdapter",
                        "params": {
                            "manifest_path": str(ds_root / "train_pairs.jsonl"),
                            "shuffle": True,
                        },
                    },
                },
            ],
            "num_tokens_per_epoch": 500000,
            "num_workers": 4,
            "pin_memory": True,
            "max_audio_seconds_in_batch": 36.0,
            "max_text_tokens_in_batch": 1536,
            "max_samples_per_batch": 3,
            "bucketing_pool_size": 64,
        },
        "val_data": {
            "train_audio_sample_rate": 48000,
            "audio_samples_per_llm_token": 7680,
            "sources": [
                {
                    "name": "tgr_v2_val",
                    "weight": 1.0,
                    "pipeline": "basic",
                    "adapter": {
                        "class_name": "JsonlManifestSourceAdapter",
                        "params": {
                            "manifest_path": str(ds_root / "val.jsonl"),
                            "shuffle": False,
                        },
                    },
                }
            ],
            "num_workers": 2,
            "pin_memory": True,
            "max_audio_seconds_in_batch": 28.0,
            "max_text_tokens_in_batch": 1536,
            "max_samples_per_batch": 2,
            "bucketing_pool_size": 32,
        },
        "train": {
            "pretrained_model_path": TEACHER_MODEL_PATH,
            "output_dir": str(out_dir),
            "seed": 42,
            "learning_rate": lr,
            "cfg_droprate": 0.0,
            "xvec_drop_rate": 0.0,
            "weight_decay": 0.01,
            "warmup_steps": 100,
            "max_train_steps": max_steps,
            "gradient_accumulation_steps": grad_accum,
            "grad_clip_norm": 1.0,
            "save_interval": 500,
            "max_checkpoints_to_keep": 6,
            "log_interval": 25,
            "eval_interval": 500,
            "max_eval_batches": 20,
            "run_eval_on_start": False,
        },
        "loss": {"ce_weight": 0.0, "fm_weight": 1.0, "eos_weight": 0.0},
    }
    cfg_path = out_dir / "mf_config.yaml"
    cfg_path.write_text(yaml.safe_dump(cfg, sort_keys=False), encoding="utf-8")
    script_path = out_dir / "_train_dit_mf.py"
    script_path.write_text(DIT_MEANFLOW_SCRIPT, encoding="utf-8")
    vol.commit()

    env = os.environ.copy()
    env.update(
        {
            "TEACHER_MODEL_PATH": TEACHER_MODEL_PATH,
            "MF_CONFIG_PATH": str(cfg_path),
            "PE_DIR": str(pe_dir) if pe_dir.is_dir() else "",
            "DIT_LAYERS": str(dit_layers),
            "DIT_STEPS": str(max_steps),
            "DIT_GRAD_ACCUM": str(grad_accum),
            "DIT_LR": str(lr),
            "TEACHER_STEPS": str(teacher_steps),
            "DISTILL_CFG_SCALE": str(distill_cfg_scale),
            "SPEAKER_SCALE": str(speaker_scale),
            "DIT_OUT_DIR": str(out_dir),
        }
    )
    cmd = ["torchrun", "--standalone", "--nproc_per_node=4", str(script_path)]
    print(f"Launching A3 {dit_layers}L MeanFlow DiT Distillation:", " ".join(cmd), flush=True)
    t0 = time.time()
    proc = subprocess.Popen(
        cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1, env=env
    )
    assert proc.stdout is not None
    for line in proc.stdout:
        print(line, end="", flush=True)
        if "Saved native DotsTtsModel" in line or "VAL step" in line:
            try:
                vol.commit()
            except Exception:
                pass
    rc = proc.wait()
    vol.commit()
    if rc != 0:
        raise RuntimeError(f"train_dit_meanflow failed with exit code {rc}")
    return {
        "run_name": run_name,
        "dit_layers": dit_layers,
        "final_model": str(out_dir / "final" / "model"),
        "elapsed_s": round(time.time() - t0, 1),
    }


# ---------------------------------------------------------------------------
# Stage A3-V2: On-Trajectory Rollout + Frozen-Vocos Perceptual Polish
# ---------------------------------------------------------------------------

DIT_V2_ROLLOUT_SCRIPT = r'''
import copy
import json
import math
import os
import random
import sys
import time
from pathlib import Path
from typing import Any

import numpy as np
import torch
import torch.distributed as dist
import torch.nn as nn
import torch.nn.functional as F
from einops import rearrange

sys.path.insert(0, "/opt/mini_mf")
from vocos_48k import MultiResMelSTFTLoss, Vocos48kCausal

from dots_tts.config import app as app_config
from dots_tts.data import builders as data_module
from dots_tts.models.dots_tts.model import DotsTtsModel


def _run_llm_hiddens(
    core,
    input_ids: torch.Tensor,
    input_ids_lengths: torch.Tensor,
    input_span_mask: torch.Tensor,
    latents_sampled_raw: torch.Tensor,
    latent_lengths: torch.Tensor,
) -> tuple[torch.Tensor, torch.Tensor]:
    patch_embeddings = core.patch_encoder(
        latents_sampled_raw.to(core.patch_encoder.input_dtype), x_lens=latent_lengths
    )
    inputs_embeds = core.llm.get_input_embeddings()(input_ids).clone()
    patch_embeddings = patch_embeddings.to(inputs_embeds.dtype)
    for b in range(input_ids.size(0)):
        span_num = int(input_span_mask[b].sum().item())
        if span_num == 0:
            continue
        indices = input_span_mask[b].nonzero(as_tuple=False).squeeze(-1)
        inputs_embeds[b, indices, :] = patch_embeddings[b, :span_num, :]
    _, llm_seq_mask, _ = core.causal_helper.create_causal_mask_and_pos(
        seq_lens=input_ids_lengths, max_len=input_ids.size(1)
    )
    base_llm = core._llm_base_model()
    out = base_llm(
        inputs_embeds=inputs_embeds,
        attention_mask=llm_seq_mask.long(),
        use_cache=False,
        return_dict=True,
    )
    return out.last_hidden_state, inputs_embeds


@torch.no_grad()
def teacher_full_trajectory_bf16(
    teacher: DotsTtsModel,
    *,
    z0: torch.Tensor,
    prefix_data: dict[str, Any],
    g_cond: torch.Tensor,
    uncond_prefix_data: dict[str, Any],
    uncond_g_cond: torch.Tensor,
    cfg_scale: float,
    n_steps: int = 8,
) -> list[torch.Tensor]:
    """Run frozen 18L teacher 8-step Euler CFG rollout from t=0 -> 1.
    Returns [z_T(0.0), z_T(0.25), z_T(0.50), z_T(0.75), z_T(1.00)] (each [B, T_lat, 128] FP32).
    """
    assert n_steps == 8
    teacher_core = teacher.core
    teacher_dit = teacher_core.velocity_field_predictor
    io_helper = teacher_core.io_helper
    noisy_proj = teacher_core.coordinate_proj

    B = z0.size(0)
    latent_lens = prefix_data["latent_lens"]
    pos_both = torch.cat([prefix_data["fm_pos_ids"], uncond_prefix_data["fm_pos_ids"]], dim=0)
    mask_both = torch.cat([prefix_data["fm_seq_mask"], uncond_prefix_data["fm_seq_mask"]], dim=0)
    amask_both = torch.cat([prefix_data["fm_attn_mask"], uncond_prefix_data["fm_attn_mask"]], dim=0)
    g_both = torch.cat([g_cond, uncond_g_cond], dim=0).to(torch.bfloat16)

    z = z0.float().clone()
    checkpoints = [z.clone()]
    step_dt = 1.0 / n_steps

    for step in range(n_steps):
        t_val = torch.full((B,), step * step_dt, device=z.device, dtype=torch.bfloat16)
        t_both = torch.cat([t_val, t_val], dim=0)
        with torch.autocast("cuda", dtype=torch.bfloat16):
            z_bf = z.to(torch.bfloat16)
            fm_c = io_helper.replace_noise_latents_in_fm_seq(prefix_data, z_bf, noisy_proj)
            fm_u = io_helper.replace_noise_latents_in_fm_seq(uncond_prefix_data, z_bf, noisy_proj)
            fm_both = torch.cat([fm_c, fm_u], dim=0).to(torch.bfloat16)
            vt_both = teacher_dit(
                x=fm_both,
                timesteps=t_both,
                pos_ids=pos_both,
                mask=mask_both,
                attn_mask=amask_both,
                g_cond=g_both,
            )
            vt_c, vt_u = vt_both[:B], vt_both[B:]
            pred_c = io_helper.get_dit_outputs(
                pred_v=vt_c,
                fm_prefix_lengths=prefix_data["fm_prefix_lengths"],
                fm_gen_lengths=prefix_data["fm_gen_lengths"],
                fm_gen_patch_size=prefix_data["fm_gen_patch_size"],
                latent_patch_size=prefix_data["latent_patch_size"],
            ).float()
            pred_u = io_helper.get_dit_outputs(
                pred_v=vt_u,
                fm_prefix_lengths=uncond_prefix_data["fm_prefix_lengths"],
                fm_gen_lengths=uncond_prefix_data["fm_gen_lengths"],
                fm_gen_patch_size=uncond_prefix_data["fm_gen_patch_size"],
                latent_patch_size=uncond_prefix_data["latent_patch_size"],
            ).float()
        pred = rearrange(pred_c + cfg_scale * (pred_c - pred_u), "n p d -> (n p) d")
        offset = 0
        for b in range(B):
            length = int(latent_lens[b].item())
            if length > 0:
                z[b, :length, :] = z[b, :length, :] + pred[offset : offset + length, :] * step_dt
                offset += length
        if (step + 1) % 2 == 0:
            checkpoints.append(z.clone())
    return checkpoints  # len 5: t = 0.0, 0.25, 0.50, 0.75, 1.00


def student_step_diff(
    student_dit: nn.Module,
    io_helper,
    noisy_proj: nn.Module,
    s_prefix: dict[str, Any],
    s_xvec_cond: torch.Tensor,
    z_in: torch.Tensor,
    t_scalar: float,
    dt_scalar: float,
) -> torch.Tensor:
    """One differentiable MeanFlow Euler step for student DiT: returns z_next [B, T_lat, 128] FP32."""
    B, max_t, D = z_in.shape
    device = z_in.device
    latent_lens = s_prefix["latent_lens"]
    t_vec = torch.full((B,), t_scalar, device=device, dtype=torch.bfloat16)
    dt_vec = torch.full((B,), dt_scalar, device=device, dtype=torch.bfloat16)

    with torch.autocast("cuda", dtype=torch.bfloat16):
        fm_seq = io_helper.replace_noise_latents_in_fm_seq(
            s_prefix, z_in.to(torch.bfloat16), noisy_proj
        ).to(torch.bfloat16)
        vt = student_dit(
            x=fm_seq,
            timesteps=t_vec,
            duration=dt_vec,
            pos_ids=s_prefix["fm_pos_ids"],
            mask=s_prefix["fm_seq_mask"],
            attn_mask=s_prefix["fm_attn_mask"],
            g_cond=s_xvec_cond.to(torch.bfloat16),
        )
        vel = io_helper.get_dit_outputs(
            pred_v=vt,
            fm_prefix_lengths=s_prefix["fm_prefix_lengths"],
            fm_gen_lengths=s_prefix["fm_gen_lengths"],
            fm_gen_patch_size=s_prefix["fm_gen_patch_size"],
            latent_patch_size=s_prefix["latent_patch_size"],
        ).float()

    vel_flat = rearrange(vel, "n p d -> (n p) d")
    out_rows = []
    offset = 0
    for b in range(B):
        length = int(latent_lens[b].item())
        if length > 0:
            v_b = vel_flat[offset : offset + length, :]
            z_b = z_in[b, :length, :] + dt_scalar * v_b
            if length < max_t:
                z_b = F.pad(z_b, (0, 0, 0, max_t - length))
            out_rows.append(z_b)
            offset += length
        else:
            out_rows.append(z_in[b])
    return torch.stack(out_rows, dim=0)


def masked_latent_loss(
    z_pred: torch.Tensor,
    z_tgt: torch.Tensor,
    latent_lens: torch.Tensor,
    fm_patch_mask: torch.Tensor,
    output_span_mask: torch.Tensor,
    patch_size: int = 4,
) -> tuple[torch.Tensor, torch.Tensor]:
    """Compute MSE and L1 strictly over valid loss-masked target latent frames."""
    B = z_pred.size(0)
    mse_num = z_pred.new_zeros(())
    l1_num = z_pred.new_zeros(())
    denom = z_pred.new_zeros(())
    for b in range(B):
        cnt = int(output_span_mask[b].sum().item())
        if cnt <= 0:
            continue
        p_w = fm_patch_mask[b, :cnt].float()  # [cnt]
        f_w = p_w.repeat_interleave(patch_size)  # [cnt * 4]
        L = min(int(latent_lens[b].item()), int(f_w.numel()))
        f_w = f_w[:L]
        diff = z_pred[b, :L, :] - z_tgt[b, :L, :]
        mse_num = mse_num + (diff.pow(2).mean(dim=-1) * f_w).sum()
        l1_num = l1_num + (diff.abs().mean(dim=-1) * f_w).sum()
        denom = denom + f_w.sum()
    denom = denom.clamp(min=1e-6)
    return mse_num / denom, l1_num / denom


def main():
    rank = int(os.environ["RANK"])
    local_rank = int(os.environ["LOCAL_RANK"])
    world_size = int(os.environ["WORLD_SIZE"])
    dist.init_process_group("nccl")
    torch.cuda.set_device(local_rank)
    device = torch.device("cuda", local_rank)

    teacher_path = os.environ["TEACHER_MODEL_PATH"]
    init_student_path = os.environ["INIT_STUDENT_PATH"]
    vocos_dir = os.environ["VOCOS_DIR"]
    cfg_path = os.environ["MF_CONFIG_PATH"]
    max_steps = int(os.environ.get("DIT_V2_STEPS", "1600"))
    grad_accum = int(os.environ.get("DIT_V2_GRAD_ACCUM", "3"))
    lr = float(os.environ.get("DIT_V2_LR", "8e-5"))
    cfg_scale = float(os.environ.get("DISTILL_CFG_SCALE", "1.05"))
    speaker_scale = float(os.environ.get("SPEAKER_SCALE", "1.5"))
    audio_weight = float(os.environ.get("AUDIO_LOSS_WEIGHT", "0.35"))
    out_dir = Path(os.environ["DIT_OUT_DIR"])
    out_dir.mkdir(parents=True, exist_ok=True)

    torch.manual_seed(1042 + rank)
    random.seed(1042 + rank)
    np.random.seed(1042 + rank)
    torch.backends.cuda.matmul.allow_tf32 = True

    student = DotsTtsModel.from_pretrained(init_student_path).to(device)
    teacher = DotsTtsModel.from_pretrained(teacher_path).to(device).eval()
    for p in teacher.parameters():
        p.requires_grad_(False)
    for p in student.parameters():
        p.requires_grad_(False)
    for p in student.core.velocity_field_predictor.parameters():
        p.requires_grad_(True)

    # Share frozen vocoder & CAM++ to save VRAM
    student.vocoder = teacher.vocoder
    student.xvector_extractor = teacher.xvector_extractor

    # Cast frozen backbones to BF16
    teacher.core.llm.to(torch.bfloat16)
    teacher.core.patch_encoder.to(torch.bfloat16)
    teacher.core.velocity_field_predictor.to(torch.bfloat16)
    student.core.llm.to(torch.bfloat16)
    student.core.patch_encoder.to(torch.bfloat16)

    # Frozen differentiable 48 kHz Vocos + MultiRes Mel/STFT perceptual loss
    vocos = Vocos48kCausal.from_pretrained(vocos_dir, device=str(device)).eval()
    for p in vocos.parameters():
        p.requires_grad_(False)
    mel_stft = MultiResMelSTFTLoss(sample_rate=48000).to(device).eval()

    student_dit = student.core.velocity_field_predictor
    # Sync initial weights from rank 0
    for p in student_dit.parameters():
        dist.broadcast(p.data, src=0)
    ema_dit = copy.deepcopy(student_dit).eval()
    for p in ema_dit.parameters():
        p.requires_grad_(False)

    if rank == 0:
        dp = sum(p.numel() for p in student_dit.parameters()) / 1e6
        print(
            f"[A3-V2] On-Trajectory Rollout + Frozen-Vocos Polish | DiT={len(student_dit.blocks)}L ({dp:.1f}M) | "
            f"init={init_student_path} cfg={cfg_scale} spk={speaker_scale} audio_w={audio_weight}",
            flush=True,
        )

    class _RankAcc:
        def __init__(self, r, ws):
            self.process_index = r
            self.num_processes = ws
            self.is_main_process = r == 0

    acc = _RankAcc(rank, world_size)
    app_cfg = app_config.load_config(cfg_path)
    tokenizer = student.tokenizer
    train_ds = data_module.build_training_dataset(
        app_cfg.train_data, tokenizer=tokenizer, seed=1042, accelerator=acc
    )
    train_loader = data_module.build_training_dataloader(
        train_ds, app_cfg.train_data, tokenizer=tokenizer
    )

    opt = torch.optim.AdamW(student_dit.parameters(), lr=lr, weight_decay=0.01)
    warmup = 50

    def lr_lambda(step: int) -> float:
        if step < warmup:
            return float(step + 1) / float(warmup)
        prog = (step - warmup) / max(1, max_steps - warmup)
        return 0.05 + 0.95 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

    sched = torch.optim.lr_scheduler.LambdaLR(opt, lr_lambda)

    def move_batch(b: dict[str, Any]) -> dict[str, Any]:
        return {k: (v.to(device, non_blocking=True) if torch.is_tensor(v) else v) for k, v in b.items()}

    def compute_audio_perceptual_loss(
        z_pred: torch.Tensor,
        z_tgt: torch.Tensor,
        latent_lens: torch.Tensor,
        fm_patch_mask: torch.Tensor,
        output_span_mask: torch.Tensor,
        crop_frames: int = 28,  # 1.12 s random crop per utterance
    ) -> tuple[torch.Tensor, torch.Tensor]:
        io_h = student.core.io_helper
        pred_crops, tgt_crops = [], []
        for b in range(z_pred.size(0)):
            cnt = int(output_span_mask[b].sum().item())
            if cnt <= 0:
                continue
            p_w = fm_patch_mask[b, :cnt].gt(0)
            valid_idx = p_w.nonzero(as_tuple=False).squeeze(-1)
            if valid_idx.numel() == 0:
                continue
            f_start = int(valid_idx[0].item()) * 4
            f_end = min(int(latent_lens[b].item()), (int(valid_idx[-1].item()) + 1) * 4)
            avail = f_end - f_start
            if avail < 12:
                continue
            win = min(crop_frames, avail)
            s0 = f_start + random.randint(0, avail - win)
            zp = io_h.denormalize(z_pred[b : b + 1, s0 : s0 + win, :]).transpose(1, 2)  # [1, 128, win]
            zt = io_h.denormalize(z_tgt[b : b + 1, s0 : s0 + win, :]).transpose(1, 2)
            # Pad to crop_frames if shorter
            if win < crop_frames:
                zp = F.pad(zp, (0, crop_frames - win))
                zt = F.pad(zt, (0, crop_frames - win))
            pred_crops.append(zp)
            tgt_crops.append(zt)
        if not pred_crops:
            z0_s = z_pred.new_zeros(())
            return z0_s, z0_s
        zp_cat = torch.cat(pred_crops, dim=0)
        zt_cat = torch.cat(tgt_crops, dim=0)
        with torch.no_grad():
            wav_t = vocos(zt_cat).float()
        with torch.autocast("cuda", dtype=torch.bfloat16):
            wav_p = vocos(zp_cat)
        return mel_stft(wav_p.float(), wav_t)

    def save_exported_checkpoint(tag: str):
        save_dir = out_dir / tag / "model"
        orig_dit = student.core.velocity_field_predictor
        student.core.velocity_field_predictor = ema_dit
        student.save_pretrained(save_dir)
        student.core.velocity_field_predictor = orig_dit
        print(f"  [A3-V2] Saved native DotsTtsModel checkpoint -> {save_dir}", flush=True)

    t0 = time.time()
    opt_step = 0
    micro = 0
    epoch = 0
    ema_decay = 0.995
    stats = {"e4": 0.0, "e2": 0.0, "m4": 0.0, "s4": 0.0, "m2": 0.0, "s2": 0.0, "n": 0}
    opt.zero_grad(set_to_none=True)

    while opt_step < max_steps:
        epoch += 1
        train_loader.set_epoch(epoch)
        for raw_batch in train_loader:
            if opt_step >= max_steps:
                break
            if int(raw_batch["input_ids"].size(0)) == 0:
                continue

            batch = student.prepare_training_batch(move_batch(raw_batch))
            processed = student.prepare_training_inputs(batch)
            input_ids = processed["input_ids"]
            input_ids_lengths = processed["input_ids_lengths"]
            input_span_mask = batch["input_span_mask"]
            output_span_mask = batch["output_span_mask"]
            fm_patch_mask = batch["loss_masks"]["fm_loss"]
            latents_raw = processed["latents_sampled"]
            latent_lengths = processed["latent_lengths"]
            B = input_ids.size(0)
            if int(output_span_mask.sum().item()) == 0:
                continue

            latents_norm = student.core.io_helper.normalize(latents_raw).float()
            z0 = torch.randn_like(latents_norm)

            with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
                s_llm_hid, s_in_emb = _run_llm_hiddens(
                    student.core, input_ids, input_ids_lengths, input_span_mask, latents_raw, latent_lengths
                )
                t_llm_hid, t_in_emb = _run_llm_hiddens(
                    teacher.core, input_ids, input_ids_lengths, input_span_mask, latents_raw, latent_lengths
                )
                s_hid_fm = torch.where(output_span_mask.unsqueeze(-1), s_llm_hid, s_in_emb)
                t_hid_fm = torch.where(output_span_mask.unsqueeze(-1), t_llm_hid, t_in_emb)
                xvec_scaled = processed["xvector"].float() * speaker_scale
                t_xvec_cond = teacher.core.xvec_proj(xvec_scaled)
                s_xvec_cond = student.core.xvec_proj(xvec_scaled)

                zero_cfg = torch.zeros(B, device=device, dtype=torch.bool)
                ones_cfg = torch.ones(B, device=device, dtype=torch.bool)
                t_prefix = teacher.core.io_helper.prepare_meanflow_inputs_for_dit(
                    hiddens=t_hid_fm.float(),
                    latents=latents_norm,
                    latent_lens=latent_lengths,
                    hidden_proj=teacher.core.hidden_proj,
                    latent_proj=teacher.core.latent_proj,
                    noisy_proj=teacher.core.coordinate_proj,
                    span_mask=output_span_mask,
                    hidden_patch_size=teacher.core.hidden_patch_size,
                    latent_patch_size=teacher.core.latent_patch_size,
                    cfg_mask=zero_cfg,
                    noise_latents=z0,
                )
                t_uncond_prefix = teacher.core.io_helper.prepare_meanflow_inputs_for_dit(
                    hiddens=t_hid_fm.float(),
                    latents=latents_norm,
                    latent_lens=latent_lengths,
                    hidden_proj=teacher.core.hidden_proj,
                    latent_proj=teacher.core.latent_proj,
                    noisy_proj=teacher.core.coordinate_proj,
                    span_mask=output_span_mask,
                    hidden_patch_size=teacher.core.hidden_patch_size,
                    latent_patch_size=teacher.core.latent_patch_size,
                    cfg_mask=ones_cfg,
                    noise_latents=z0,
                )
                s_prefix = student.core.io_helper.prepare_meanflow_inputs_for_dit(
                    hiddens=s_hid_fm.float(),
                    latents=latents_norm,
                    latent_lens=latent_lengths,
                    hidden_proj=student.core.hidden_proj,
                    latent_proj=student.core.latent_proj,
                    noisy_proj=student.core.coordinate_proj,
                    span_mask=output_span_mask,
                    hidden_patch_size=student.core.hidden_patch_size,
                    latent_patch_size=student.core.latent_patch_size,
                    cfg_mask=zero_cfg,
                    noise_latents=z0,
                )

            # 1. Exact 8-step teacher CFG=1.05 trajectory: [z_T(0), z_T(.25), z_T(.5), z_T(.75), z_T(1.0)]
            z_T = teacher_full_trajectory_bf16(
                teacher,
                z0=z0,
                prefix_data=t_prefix,
                g_cond=t_xvec_cond,
                uncond_prefix_data=t_uncond_prefix,
                uncond_g_cond=torch.zeros_like(t_xvec_cond),
                cfg_scale=cfg_scale,
                n_steps=8,
            )

            io_h = student.core.io_helper
            n_proj = student.core.coordinate_proj

            # 2. Differentiable 4-step on-policy student rollout (t = 0, .25, .50, .75; dt = 0.25)
            z_s4 = z0
            traj4_mse = z0.new_zeros(())
            for k in range(4):
                z_s4 = torch.utils.checkpoint.checkpoint(
                    student_step_diff,
                    student_dit,
                    io_h,
                    n_proj,
                    s_prefix,
                    s_xvec_cond,
                    z_s4,
                    k * 0.25,
                    0.25,
                    use_reentrant=False,
                )
                m_k, l1_k = masked_latent_loss(
                    z_s4, z_T[k + 1], latent_lengths, fm_patch_mask, output_span_mask
                )
                w_k = 3.0 if k == 3 else 1.0
                traj4_mse = traj4_mse + w_k * (m_k + (0.5 * l1_k if k == 3 else 0.0))
                if k == 3:
                    end4_mse = m_k

            # 3. Differentiable 2-step on-policy student rollout (t = 0, .50; dt = 0.50)
            z_s2 = z0
            traj2_mse = z0.new_zeros(())
            for k, t_idx in enumerate((2, 4)):
                z_s2 = torch.utils.checkpoint.checkpoint(
                    student_step_diff,
                    student_dit,
                    io_h,
                    n_proj,
                    s_prefix,
                    s_xvec_cond,
                    z_s2,
                    k * 0.50,
                    0.50,
                    use_reentrant=False,
                )
                m_k, l1_k = masked_latent_loss(
                    z_s2, z_T[t_idx], latent_lengths, fm_patch_mask, output_span_mask
                )
                w_k = 3.0 if k == 1 else 1.0
                traj2_mse = traj2_mse + w_k * (m_k + (0.5 * l1_k if k == 1 else 0.0))
                if k == 1:
                    end2_mse = m_k

            # 4. Frozen-Vocos 48 kHz Multi-Res Mel + STFT perceptual loss (crushes static hiss!)
            mel4, stft4 = compute_audio_perceptual_loss(
                z_s4, z_T[4], latent_lengths, fm_patch_mask, output_span_mask
            )
            mel2, stft2 = compute_audio_perceptual_loss(
                z_s2, z_T[4], latent_lengths, fm_patch_mask, output_span_mask
            )
            audio_loss = audio_weight * ((mel4 + 0.5 * stft4) + (mel2 + 0.5 * stft2))

            loss = (traj4_mse / 6.0) + (traj2_mse / 4.0) + audio_loss
            (loss / grad_accum).backward()

            stats["e4"] += float(end4_mse.item())
            stats["e2"] += float(end2_mse.item())
            stats["m4"] += float(mel4.item())
            stats["s4"] += float(stft4.item())
            stats["m2"] += float(mel2.item())
            stats["s2"] += float(stft2.item())
            stats["n"] += 1
            micro += 1

            if micro % grad_accum == 0:
                for p in student_dit.parameters():
                    if p.grad is not None:
                        dist.all_reduce(p.grad, op=dist.ReduceOp.AVG)
                torch.nn.utils.clip_grad_norm_(student_dit.parameters(), 1.0)
                opt.step()
                sched.step()
                opt.zero_grad(set_to_none=True)
                with torch.no_grad():
                    d_cur = min(ema_decay, (1.0 + opt_step) / (10.0 + opt_step))
                    for p_ema, p in zip(ema_dit.parameters(), student_dit.parameters()):
                        p_ema.mul_(d_cur).add_(p.data, alpha=1.0 - d_cur)
                opt_step += 1

                if rank == 0 and (opt_step % 25 == 0 or opt_step == 1 or opt_step == max_steps):
                    n = max(1, stats["n"])
                    print(
                        f"[A3-V2 step {opt_step:4d}/{max_steps}] "
                        f"end4_mse={stats['e4']/n:.4f} end2_mse={stats['e2']/n:.4f} | "
                        f"mel4={stats['m4']/n:.3f} stft4={stats['s4']/n:.3f} | "
                        f"mel2={stats['m2']/n:.3f} stft2={stats['s2']/n:.3f} | "
                        f"lr={sched.get_last_lr()[0]:.2e} ({time.time()-t0:.1f}s)",
                        flush=True,
                    )
                    stats = {"e4": 0.0, "e2": 0.0, "m4": 0.0, "s4": 0.0, "m2": 0.0, "s2": 0.0, "n": 0}

                if opt_step % 400 == 0 or opt_step == max_steps:
                    if rank == 0:
                        save_exported_checkpoint(f"checkpoint-{opt_step:06d}")
                        if opt_step == max_steps:
                            save_exported_checkpoint("final")
                    dist.barrier()

    dist.destroy_process_group()


if __name__ == "__main__":
    main()
'''


@app.function(
    image=base_image,
    gpu="H100:4",
    cpu=16,
    memory=131072,
    timeout=14400,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def train_dit_v2_rollout(
    init_student_path: str = "/vol/mini_mf/dit_6l_mf/final/model",
    vocos_dir: str = "/vol/mini_mf/vocos_48k_v1/final",
    max_steps: int = 1600,
    grad_accum: int = 3,
    lr: float = 8e-5,
    distill_cfg_scale: float = 1.05,
    speaker_scale: float = 1.5,
    audio_loss_weight: float = 0.35,
    run_name: str = "dit_6l_mf_v2",
) -> dict:
    import yaml

    out_dir = VOL_ROOT / "mini_mf" / run_name
    out_dir.mkdir(parents=True, exist_ok=True)
    ds_root = VOL_ROOT / "dataset_v2"

    cfg = {
        "train_data": {
            "train_audio_sample_rate": 48000,
            "audio_samples_per_llm_token": 7680,
            "sources": [
                {
                    "name": "tgr_v2_single",
                    "weight": 0.7,
                    "pipeline": "basic",
                    "adapter": {
                        "class_name": "JsonlManifestSourceAdapter",
                        "params": {
                            "manifest_path": str(ds_root / "train_single.jsonl"),
                            "shuffle": True,
                        },
                    },
                },
                {
                    "name": "tgr_v2_pairs",
                    "weight": 0.3,
                    "pipeline": "basic",
                    "adapter": {
                        "class_name": "JsonlManifestSourceAdapter",
                        "params": {
                            "manifest_path": str(ds_root / "train_pairs.jsonl"),
                            "shuffle": True,
                        },
                    },
                },
            ],
            "num_tokens_per_epoch": 500000,
            "num_workers": 4,
            "pin_memory": True,
            "max_audio_seconds_in_batch": 24.0,
            "max_text_tokens_in_batch": 1536,
            "max_samples_per_batch": 2,
            "bucketing_pool_size": 64,
        },
        "train": {
            "pretrained_model_path": TEACHER_MODEL_PATH,
            "output_dir": str(out_dir),
            "seed": 1042,
            "learning_rate": lr,
            "cfg_droprate": 0.0,
            "xvec_drop_rate": 0.0,
            "weight_decay": 0.01,
            "warmup_steps": 50,
            "max_train_steps": max_steps,
            "gradient_accumulation_steps": grad_accum,
            "grad_clip_norm": 1.0,
            "save_interval": 400,
            "max_checkpoints_to_keep": 6,
            "log_interval": 25,
            "eval_interval": None,
            "max_eval_batches": 10,
            "run_eval_on_start": False,
        },
        "loss": {"ce_weight": 0.0, "fm_weight": 1.0, "eos_weight": 0.0},
    }
    cfg_path = out_dir / "mf_v2_config.yaml"
    cfg_path.write_text(yaml.safe_dump(cfg, sort_keys=False), encoding="utf-8")
    script_path = out_dir / "_train_dit_v2.py"
    script_path.write_text(DIT_V2_ROLLOUT_SCRIPT, encoding="utf-8")
    vol.commit()

    env = os.environ.copy()
    env.update(
        {
            "TEACHER_MODEL_PATH": TEACHER_MODEL_PATH,
            "INIT_STUDENT_PATH": init_student_path,
            "VOCOS_DIR": vocos_dir,
            "MF_CONFIG_PATH": str(cfg_path),
            "DIT_V2_STEPS": str(max_steps),
            "DIT_V2_GRAD_ACCUM": str(grad_accum),
            "DIT_V2_LR": str(lr),
            "DISTILL_CFG_SCALE": str(distill_cfg_scale),
            "SPEAKER_SCALE": str(speaker_scale),
            "AUDIO_LOSS_WEIGHT": str(audio_loss_weight),
            "DIT_OUT_DIR": str(out_dir),
        }
    )
    cmd = ["torchrun", "--standalone", "--nproc_per_node=4", str(script_path)]
    print("Launching A3-V2 On-Trajectory Rollout + Vocos Perceptual Polish:", " ".join(cmd), flush=True)
    t0 = time.time()
    proc = subprocess.Popen(
        cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1, env=env
    )
    assert proc.stdout is not None
    for line in proc.stdout:
        print(line, end="", flush=True)
        if "Saved native DotsTtsModel" in line:
            try:
                vol.commit()
            except Exception:
                pass
    rc = proc.wait()
    vol.commit()
    if rc != 0:
        raise RuntimeError(f"train_dit_v2_rollout failed with exit code {rc}")
    return {
        "run_name": run_name,
        "final_model": str(out_dir / "final" / "model"),
        "elapsed_s": round(time.time() - t0, 1),
    }


# ---------------------------------------------------------------------------
# Eval Stage A: Quality (WavLM-SV, UTMOS, Whisper WER, F0) + 4-core CPU RTF
# ---------------------------------------------------------------------------

BENCH_PASSAGES = {
    "ri_opening": (
        "Chapter 1. The heart of a demon never has regret even in death. "
        "Fang Yuan, quietly hand over the Spring Autumn Cicada and I'll give you a quick death! "
        "Old bastard Fang, stop trying to resist anymore. Today, all of the major factions of justice "
        "have combined together just to destroy your devil lair. This place is already covered in "
        "inescapable nets; this time you will surely be decapitated! "
        "Fang Yuan, you damned demon, just because you wanted to cultivate the Spring Autumn Cicada, "
        "you've gone and killed thousands of people. You've committed too many unforgivable, heinous sins!"
    ),
    "ib_opening": (
        "Chapter 1. The rainforest was thick with wet green heat. "
        "Every breath carried the heavy scent of rotting leaves, damp bark, and dark mud. "
        "Zhen Jin pushed past a curtain of dripping vines, his hand resting on the hilt of his sword "
        "as his eyes scanned the shadows ahead. Something was moving between the massive trunks, "
        "too quiet for a wild boar and far too patient."
    ),
    "female_voice05": (
        "You have no idea what you're asking of me, she whispered, her eyes fixed on the frost "
        "creeping across the windowpane. If we ride north before dawn, half the garrison will be "
        "dead before we reach the pass. Stay here until the storm breaks, and I will give you my answer."
    ),
}


@app.function(
    image=eval_image,
    gpu="H100",
    cpu=8,
    memory=32768,
    timeout=3600,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def eval_stage_a_quality(
    vocos_dir: str = "/vol/mini_mf/vocos_48k_v1/best",
    pe_dir: str = "/vol/mini_mf/patch_encoder_4l",
    dit_model_dirs: dict[str, str] | None = None,
    out_subdir: str = "eval_stage_a",
) -> dict:
    """Side-by-side acoustic evaluation of Stage A components vs full tgr_soar_v2."""
    import librosa
    import numpy as np
    import pyloudnorm as pyln
    import soundfile as sf
    import torch
    import whisper
    from jiwer import wer as calc_wer
    from scipy.signal import resample_poly
    from transformers import AutoFeatureExtractor, WavLMForXVector

    sys.path.insert(0, "/opt/mini_mf")
    from vocos_48k import Vocos48kCausal

    from dots_tts.models.dots_tts.model import DotsTtsModel
    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    out_dir = VOL_ROOT / "mini_mf" / out_subdir
    out_dir.mkdir(parents=True, exist_ok=True)
    anchor_wav_path = VOL_ROOT / "dataset" / "anchors" / "master_anchor.wav"
    anchor_text = (VOL_ROOT / "dataset" / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()
    female_wav_path = VOL_ROOT / "characters" / "samples" / "voice_05" / "clip_01.wav"
    if not female_wav_path.is_file():
        cands = sorted((VOL_ROOT / "characters" / "samples" / "voice_05").glob("*.wav"))
        female_wav_path = cands[0] if cands else anchor_wav_path

    def norm_lufs(wav: np.ndarray, sr: int = 48000) -> np.ndarray:
        meter = pyln.Meter(sr)
        l = meter.integrated_loudness(wav.astype(np.float64))
        if math.isfinite(l) and l > -60.0:
            wav = wav * (10.0 ** (max(-12.0, min(12.0, -20.0 - l)) / 20.0))
        mx = float(np.max(np.abs(wav)))
        if mx > 0.84:
            wav = wav * (0.84 / mx)
        return wav.astype(np.float32)

    vocos = Vocos48kCausal.from_pretrained(vocos_dir, device="cuda") if Path(vocos_dir).is_dir() else None

    def run_variant_gen(runtime, passage_key: str, text: str, *, num_steps: int, guidance_scale: float, use_vocos: bool):
        seed_everything(42)
        if not use_vocos:
            res = runtime.generate(
                text=text,
                prompt_audio_path=str(anchor_wav_path),
                prompt_text=anchor_text,
                num_steps=num_steps,
                guidance_scale=guidance_scale,
                speaker_scale=1.5,
            )
            return res["audio"].detach().float().cpu().squeeze().numpy().astype(np.float32)

        # Generate denormalized 25 Hz latents via model._generate_latents_stream and decode with Vocos48kCausal!
        prompt_audio = runtime._load_prompt_audio(str(anchor_wav_path))
        prepared = runtime._prepare_inputs(
            text=text,
            prompt_audio=prompt_audio,
            prompt_text=anchor_text,
        )
        patches = []
        for lp in runtime.model._generate_latents_stream(
            prepared,
            precision="bfloat16",
            ode_method="euler",
            num_steps=num_steps,
            guidance_scale=guidance_scale,
            speaker_scale=1.5,
        ):
            patches.append(lp.float())
        lat_all = torch.cat(patches, dim=1)  # [1, T, 128]
        with torch.no_grad():
            wav_t = vocos.decode_latents(lat_all)
        return wav_t.detach().float().cpu().squeeze().numpy().astype(np.float32)

    # Variants to generate
    generated: dict[str, dict[str, Path]] = {}

    # 1. Full tgr_soar_v2 teacher (BigVGAN + Vocos A/B!)
    print("[Eval] Loading teacher tgr_soar_v2...", flush=True)
    rt_teacher = DotsTtsRuntime.from_pretrained(
        TEACHER_MODEL_PATH, precision="bfloat16", optimize=False, max_generate_length=512
    )
    for pk, txt in BENCH_PASSAGES.items():
        # Generate latents ONCE from teacher, decode with BOTH BigVGAN and Vocos48kCausal for exact A1 A/B!
        seed_everything(42)
        prepared = rt_teacher._prepare_inputs(
            text=txt,
            prompt_audio_path=str(anchor_wav_path),
            prompt_text=anchor_text,
            template_name=None,
        )
        patches = []
        for lp in rt_teacher.model._generate_latents_stream(
            prepared,
            precision="bfloat16",
            ode_method="euler",
            num_steps=10,
            guidance_scale=1.05,
            speaker_scale=1.5,
        ):
            patches.append(lp.float())
        lat_all = torch.cat(patches, dim=1)
        with torch.no_grad():
            w_bv = rt_teacher.model._get_vocoder_inference().decode_latents(lat_all)
            w_bv_np = norm_lufs(w_bv.float().cpu().squeeze().numpy())
            p_bv = out_dir / f"teacher_bigvgan__{pk}.wav"
            sf.write(str(p_bv), w_bv_np, 48000, subtype="PCM_16")
            generated.setdefault("teacher_bigvgan", {})[pk] = p_bv

            if vocos is not None:
                w_vo = vocos.decode_latents(lat_all)
                w_vo_np = norm_lufs(w_vo.float().cpu().squeeze().numpy())
                p_vo = out_dir / f"teacher_vocos48k__{pk}.wav"
                sf.write(str(p_vo), w_vo_np, 48000, subtype="PCM_16")
                generated.setdefault("teacher_vocos48k", {})[pk] = p_vo

    del rt_teacher
    torch.cuda.empty_cache()

    # 2. Pruned MeanFlow DiT models (each tested at 2-step & 4-step, with BOTH BigVGAN & Vocos48kCausal!)
    for tag, mdir in (dit_model_dirs or {}).items():
        if not Path(mdir).is_dir():
            continue
        print(f"[Eval] Loading student {tag} from {mdir}...", flush=True)
        rt_s = DotsTtsRuntime.from_pretrained(
            mdir, precision="bfloat16", optimize=False, max_generate_length=512
        )
        for nfe in (2, 4):
            for pk, txt in BENCH_PASSAGES.items():
                seed_everything(42)
                prepared = rt_s._prepare_inputs(
                    text=txt,
                    prompt_audio_path=str(anchor_wav_path),
                    prompt_text=anchor_text,
                    template_name=None,
                )
                patches = []
                for lp in rt_s.model._generate_latents_stream(
                    prepared,
                    precision="bfloat16",
                    ode_method="euler",
                    num_steps=nfe,
                    guidance_scale=0.0,
                    speaker_scale=1.5,
                ):
                    patches.append(lp.float())
                lat_all = torch.cat(patches, dim=1)
                with torch.no_grad():
                    w_bv = rt_s.model._get_vocoder_inference().decode_latents(lat_all)
                    p_bv = out_dir / f"{tag}_nfe{nfe}_bigvgan__{pk}.wav"
                    sf.write(str(p_bv), norm_lufs(w_bv.float().cpu().squeeze().numpy()), 48000, subtype="PCM_16")
                    generated.setdefault(f"{tag}_nfe{nfe}_bigvgan", {})[pk] = p_bv

                    if vocos is not None:
                        w_vo = vocos.decode_latents(lat_all)
                        p_vo = out_dir / f"{tag}_nfe{nfe}_vocos48k__{pk}.wav"
                        sf.write(str(p_vo), norm_lufs(w_vo.float().cpu().squeeze().numpy()), 48000, subtype="PCM_16")
                        generated.setdefault(f"{tag}_nfe{nfe}_vocos48k", {})[pk] = p_vo
        del rt_s
        torch.cuda.empty_cache()

    # 3. Objective scoring: WavLM-SV + UTMOS + Whisper WER + F0 median + HF energy
    print("[Eval] Scoring WavLM-SV + UTMOS + Whisper WER + F0...", flush=True)
    fe = AutoFeatureExtractor.from_pretrained("microsoft/wavlm-base-plus-sv")
    wavlm = WavLMForXVector.from_pretrained("microsoft/wavlm-base-plus-sv").to("cuda").eval()
    utmos = torch.hub.load("tarepan/SpeechMOS:v1.2.0", "utmos22_strong", trust_repo=True).to("cuda").eval()
    asr = whisper.load_model("base.en", device="cuda")

    def embed_wavlm(w48: np.ndarray) -> np.ndarray:
        w16 = resample_poly(w48, 1, 3).astype(np.float32)
        inp = fe(w16, sampling_rate=16000, return_tensors="pt").to("cuda")
        with torch.no_grad():
            e = wavlm(**inp).embeddings[0].float().cpu().numpy()
        return e / (np.linalg.norm(e) + 1e-12)

    anchor_w48, _ = sf.read(str(anchor_wav_path), dtype="float32")
    anchor_emb = embed_wavlm(anchor_w48)

    import re
    def norm_txt(s: str) -> str:
        return re.sub(r"[^a-z0-9 ]+", "", s.lower()).strip()

    report: dict[str, Any] = {}
    for variant, pk_map in generated.items():
        v_metrics = {}
        for pk, wpath in pk_map.items():
            w48, _ = sf.read(str(wpath), dtype="float32")
            w16 = resample_poly(w48, 1, 3).astype(np.float32)
            emb = embed_wavlm(w48)
            sim = float(np.dot(emb, anchor_emb))
            with torch.no_grad():
                u_score = float(utmos(torch.from_numpy(w16).unsqueeze(0).to("cuda"), sr=16000).item())
            hyp = asr.transcribe(w16, fp16=True)["text"]
            w_err = float(calc_wer(norm_txt(BENCH_PASSAGES[pk]), norm_txt(hyp)))
            f0 = librosa.yin(w16, fmin=65, fmax=360, sr=16000)
            voiced = f0[(f0 > 70) & (f0 < 340)]
            f0_med = float(np.median(voiced)) if len(voiced) > 10 else 0.0
            # High-frequency energy ratio (8-20 kHz vs total)
            spec = np.abs(np.fft.rfft(w48)) ** 2
            freqs = np.fft.rfftfreq(len(w48), d=1.0 / 48000.0)
            hf_ratio = float(spec[(freqs >= 8000) & (freqs <= 20000)].sum() / (spec.sum() + 1e-12))
            v_metrics[pk] = {
                "wavlm_sim": round(sim, 4),
                "utmos": round(u_score, 3),
                "wer": round(w_err, 4),
                "f0_med_hz": round(f0_med, 1),
                "hf_8_20k_pct": round(hf_ratio * 100.0, 3),
                "dur_s": round(len(w48) / 48000.0, 2),
                "wav": str(wpath),
            }
        # Aggregate averages
        v_metrics["_avg"] = {
            "wavlm_sim": round(float(np.mean([m["wavlm_sim"] for m in v_metrics.values()])), 4),
            "utmos": round(float(np.mean([m["utmos"] for m in v_metrics.values()])), 3),
            "wer": round(float(np.mean([m["wer"] for m in v_metrics.values()])), 4),
            "f0_med_hz": round(float(np.mean([m["f0_med_hz"] for m in v_metrics.values()])), 1),
        }
        report[variant] = v_metrics
        print(f"  [Eval {variant:28s}] avg={v_metrics['_avg']}", flush=True)

    (out_dir / "stage_a_eval.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    vol.commit()
    return report


@app.function(
    image=base_image,
    cpu=4,
    memory=16384,
    timeout=900,
    volumes={str(VOL_ROOT): vol},
)
def bench_stage_a_cpu(
    vocos_dir: str = "/vol/mini_mf/vocos_48k_v1/best",
    dit_model_dir: str = "/vol/mini_mf/dit_6l_mf/final/model",
) -> dict:
    """Measure real 4-thread CPU latency (ms per 160 ms patch) for Stage A modules + INT8."""
    import numpy as np
    import torch

    sys.path.insert(0, "/opt/mini_mf")
    from vocos_48k import Vocos48kCausal

    from dots_tts.models.dots_tts.model import DotsTtsModel

    torch.set_num_threads(4)
    torch.set_num_interop_threads(1)
    results: dict[str, Any] = {"threads": 4}

    # 1. Benchmark Vocos48kCausal streaming (4 latent frames = 160 ms audio)
    if Path(vocos_dir).is_dir():
        vocos = Vocos48kCausal.from_pretrained(vocos_dir, device="cpu").eval()
        results["vocos_params_m"] = round(sum(p.numel() for p in vocos.parameters()) / 1e6, 2)
        st = vocos.init_stream_state(batch_size=1, device=torch.device("cpu"))
        z_patch = torch.randn(1, 4, 128)
        # Warmup
        for _ in range(5):
            _ = vocos.stream_step(z_patch, st)
        times = []
        for _ in range(30):
            t0 = time.perf_counter()
            _ = vocos.stream_step(z_patch, st)
            times.append((time.perf_counter() - t0) * 1000.0)
        results["vocos_stream_ms_per_160ms_patch"] = round(float(np.median(times)), 2)
        results["vocos_rtf"] = round(float(np.median(times)) / 160.0, 4)

    # 2. Benchmark shrunk PatchEncoder + MeanFlow DiT + LLM (FP32 & INT8 dynamic)
    if Path(dit_model_dir).is_dir():
        model = DotsTtsModel.from_pretrained(dit_model_dir).eval()
        pe = model.core.patch_encoder
        dit = model.core.velocity_field_predictor
        llm_base = model.core._llm_base_model()

        results["pe_layers"] = len(pe.encoder.layers)
        results["pe_params_m"] = round(sum(p.numel() for p in pe.parameters()) / 1e6, 2)
        results["dit_layers"] = len(dit.blocks)
        results["dit_params_m"] = round(sum(p.numel() for p in dit.parameters()) / 1e6, 2)
        results["llm_layers"] = len(llm_base.layers)

        # Quantize DiT & LLM & PE to INT8 dynamic for real CPU inference speed
        # Pre-fuse PE QKV before quantizing? Benchmark directly via SemanticEncoderInference after quant?
        # Here we benchmark exact per-patch decode latency using dynamic INT8 Linear layers:
        pe_q = torch.ao.quantization.quantize_dynamic(copy.deepcopy(pe), {torch.nn.Linear}, dtype=torch.qint8)
        dit_q = torch.ao.quantization.quantize_dynamic(copy.deepcopy(dit), {torch.nn.Linear}, dtype=torch.qint8)
        llm_q = torch.ao.quantization.quantize_dynamic(copy.deepcopy(llm_base), {torch.nn.Linear}, dtype=torch.qint8)

        # Benchmark PE decode on 20-patch sequence (representing steady-state KV-cached 2-token step!)
        # Exact KV-cached PE step via SemanticEncoderInference (pre-fused before quantizing!)
        model_q_pe = DotsTtsModel.from_pretrained(dit_model_dir).eval()
        pe_inf = model_q_pe._get_patch_encoder_inference()
        # Quantize the fused layers inside pe_inf.encoder
        for layer in pe_inf.encoder.encoder.layers:
            layer.attn.qkv_proj = torch.ao.quantization.quantize_dynamic(layer.attn.qkv_proj, {torch.nn.Linear}, dtype=torch.qint8)
            layer.attn.o_proj = torch.ao.quantization.quantize_dynamic(layer.attn.o_proj, {torch.nn.Linear}, dtype=torch.qint8)
            layer.ffn = torch.ao.quantization.quantize_dynamic(layer.ffn, {torch.nn.Linear}, dtype=torch.qint8)
        pe_inf.encoder.in_proj = torch.ao.quantization.quantize_dynamic(pe_inf.encoder.in_proj, {torch.nn.Linear}, dtype=torch.qint8)
        pe_inf.encoder.out_proj = torch.ao.quantization.quantize_dynamic(pe_inf.encoder.out_proj, {torch.nn.Linear}, dtype=torch.qint8)
        pe_state = None
        prompt_lat = torch.randn(1, 40, 128)
        _, pe_state = pe_inf.prefill_with_state(prompt_lat, pe_state, optimize=False)
        patch_in = torch.randn(1, 4, 128)
        for _ in range(3):
            _, pe_state = pe_inf.decode_patch_with_state(patch_in, pe_state, optimize=False)
        pe_times = []
        for _ in range(20):
            t0 = time.perf_counter()
            _, pe_state = pe_inf.decode_patch_with_state(patch_in, pe_state, optimize=False)
            pe_times.append((time.perf_counter() - t0) * 1000.0)
        results["pe_int8_ms_per_160ms_patch"] = round(float(np.median(pe_times)), 2)

        # Benchmark MeanFlow DiT INT8 (KV-cached via DiTSolver on 2-step & 4-step, 1 branch NO CFG!)
        for nfe in (2, 4):
            model_d = DotsTtsModel.from_pretrained(dit_model_dir).eval()
            model_d.set_optimize(False)
            solver = model_d._get_dit_solver(solver_mode="meanflow")
            # Quantize fused DiT linears to INT8
            fdit = solver.context.dit
            fdit.input_layer = torch.ao.quantization.quantize_dynamic(fdit.input_layer, {torch.nn.Linear}, dtype=torch.qint8)
            fdit.fused_adaln = torch.ao.quantization.quantize_dynamic(fdit.fused_adaln, {torch.nn.Linear}, dtype=torch.qint8)
            fdit.output_layer = torch.ao.quantization.quantize_dynamic(fdit.output_layer, {torch.nn.Linear}, dtype=torch.qint8)
            for blk in fdit.blocks:
                blk.attn.qkv_proj = torch.ao.quantization.quantize_dynamic(blk.attn.qkv_proj, {torch.nn.Linear}, dtype=torch.qint8)
                blk.attn.o_proj = torch.ao.quantization.quantize_dynamic(blk.attn.o_proj, {torch.nn.Linear}, dtype=torch.qint8)
                blk.ffn = torch.ao.quantization.quantize_dynamic(blk.ffn, {torch.nn.Linear}, dtype=torch.qint8)

            # Use CachedDiTRunner on CPU (optimize=True without torch.compile -> eager KV cache!)
            from dots_tts.modules.backbone.dit_inference import CachedDiTRunner, DiTSolverState
            runner = CachedDiTRunner(
                context=solver.context,
                capacity_patches=64,
                capacity_tokens=64 * 5,
                dtype=torch.float32,
                device=torch.device("cpu"),
                attn_backend="sdpa",
                compile_step=False,
                branch_multiplier=1,
            )
            cache = runner.allocate_cache(batch_size=1, nfe=nfe)
            # Prefill 10 patches (50 tokens)
            g_cond = torch.randn(1, 1024)
            times_grid = torch.linspace(0.0, 1.0, nfe + 1)
            mods = []
            for oi in range(nfe):
                t_v = times_grid[oi : oi + 1]
                dt_v = (times_grid[oi + 1] - times_grid[oi]).view(1)
                mods.append(fdit.fused_adaln(fdit.build_condition(t_v, duration=dt_v, g_cond=g_cond)))
            all_mods = torch.stack(mods, dim=0)  # [nfe, 1, M]
            prefix = torch.randn(1, 50, 1024)
            runner.prefill(
                kv_cache=cache,
                prefix_sequence=prefix,
                all_mods_by_ode=all_mods,
                cfg_prefix_sequence=None,
            )

            prev_unit = torch.randn(1, 5, 1024)
            cur_hid = torch.randn(1, 1, 1024)
            z = torch.randn(1, 4, 128)
            dit_times = []
            for step_i in range(23):
                vt = 50 + step_i * 5
                _, sdpa_m = runner.masks_for(valid_persistent_tokens=vt)
                rc, rs = runner.rotary_for(start_pos=vt)
                t0 = time.perf_counter()
                with torch.no_grad():
                    z_cur = z
                    for oi in range(nfe):
                        vel, nk, nv = runner.step(
                            z_cur,
                            prev_unit=prev_unit,
                            current_hidden=cur_hid,
                            all_mods=all_mods[oi],
                            cache_k=cache.cache_k[oi],
                            cache_v=cache.cache_v[oi],
                            rotary_cos=rc,
                            rotary_sin=rs,
                            sdpa_mask=sdpa_m,
                        )
                        cache.cache_k[oi, :, :, :, vt : vt + 5, :].copy_(nk)
                        cache.cache_v[oi, :, :, :, vt : vt + 5, :].copy_(nv)
                        z_cur = z_cur + (1.0 / nfe) * vel
                elapsed = (time.perf_counter() - t0) * 1000.0
                if step_i >= 3:
                    dit_times.append(elapsed)
            results[f"dit_{results['dit_layers']}l_mf_nfe{nfe}_int8_ms"] = round(float(np.median(dit_times)), 2)

        # Benchmark 28L LLM INT8 1-token step (skipping unused 151k lm_head)
        from transformers.cache_utils import DynamicCache
        kv = DynamicCache()
        with torch.no_grad():
            _ = llm_q(inputs_embeds=torch.randn(1, 100, 1536), past_key_values=kv, use_cache=True)
            tok = torch.randn(1, 1, 1536)
            for _ in range(3):
                _ = llm_q(inputs_embeds=tok, past_key_values=kv, use_cache=True)
            llm_times = []
            for _ in range(20):
                t0 = time.perf_counter()
                _ = llm_q(inputs_embeds=tok, past_key_values=kv, use_cache=True)
                llm_times.append((time.perf_counter() - t0) * 1000.0)
        results["llm_28l_int8_ms_per_160ms_patch"] = round(float(np.median(llm_times)), 2)

        for nfe in (2, 4):
            tot = (
                results["llm_28l_int8_ms_per_160ms_patch"]
                + results["pe_int8_ms_per_160ms_patch"]
                + results[f"dit_{results['dit_layers']}l_mf_nfe{nfe}_int8_ms"]
                + results.get("vocos_stream_ms_per_160ms_patch", 0.0)
            )
            results[f"stage_a_total_nfe{nfe}_ms"] = round(tot, 2)
            results[f"stage_a_rtf_nfe{nfe}_4core_cpu"] = round(tot / 160.0, 3)

    print("CPU BENCHMARK:", json.dumps(results, indent=2), flush=True)
    return results


@app.local_entrypoint()
def main(
    stage: str = "cache-latents",
    vocos_steps: int = 18000,
    vocos_gan_start: int = 2000,
    pe_layers: int = 4,
    pe_steps: int = 4000,
    dit_layers: int = 6,
    dit_steps: int = 2500,
    dit_lr: float = 1.5e-4,
    teacher_steps: int = 8,
    distill_cfg_scale: float = 1.05,
    speaker_scale: float = 1.5,
    run_name: str = "",
):
    out_local = SCRIPT_DIR / "out" / "mini_mf"
    out_local.mkdir(parents=True, exist_ok=True)

    if stage in ("cache-latents", "all-a"):
        print("=== Stage A0: Precomputing AudioVAE latents + CAM++ xvectors (4x H100) ===", flush=True)
        train_args = [
            (i, 4, "train", f"{DATASET_V2_ROOT}/train_single.jsonl") for i in range(4)
        ]
        train_res = list(_cache_latents_shard.starmap(train_args))
        val_res = _cache_latents_shard.remote(0, 1, "val", f"{DATASET_V2_ROOT}/val.jsonl")
        a0 = {"train": train_res, "val": val_res}
        (out_local / "a0_cache_summary.json").write_text(json.dumps(a0, indent=2))
        print("A0 DONE:", json.dumps(a0, indent=2), flush=True)

    if stage in ("train-vocos", "all-a"):
        print("=== Stage A1: Training Causal 48 kHz Vocos Vocoder (4x H100) ===", flush=True)
        a1 = train_vocos.remote(
            max_steps=vocos_steps,
            gan_start=vocos_gan_start,
            run_name=run_name or "vocos_48k_v1",
        )
        (out_local / "a1_vocos_summary.json").write_text(json.dumps(a1, indent=2))
        print("A1 DONE:", json.dumps(a1, indent=2), flush=True)

    if stage in ("train-pe", "all-a"):
        print(f"=== Stage A2: Distilling PatchEncoder 24L -> {pe_layers}L (4x H100) ===", flush=True)
        a2 = train_patch_encoder.remote(
            pe_layers=pe_layers,
            max_steps=pe_steps,
            run_name=run_name or f"patch_encoder_{pe_layers}l",
        )
        (out_local / f"a2_pe_{pe_layers}l_summary.json").write_text(json.dumps(a2, indent=2))
        print("A2 DONE:", json.dumps(a2, indent=2), flush=True)

    if stage in ("train-dit", "all-a"):
        print(f"=== Stage A3: MeanFlow Distilling DiT 18L -> {dit_layers}L (4x H100) ===", flush=True)
        a3 = train_dit_meanflow.remote(
            dit_layers=dit_layers,
            max_steps=dit_steps,
            lr=dit_lr,
            teacher_steps=teacher_steps,
            distill_cfg_scale=distill_cfg_scale,
            speaker_scale=speaker_scale,
            pe_run_name=f"patch_encoder_{pe_layers}l",
            run_name=run_name or f"dit_{dit_layers}l_mf",
        )
        (out_local / f"a3_dit_{dit_layers}l_summary.json").write_text(json.dumps(a3, indent=2))
        print("A3 DONE:", json.dumps(a3, indent=2), flush=True)

    if stage in ("train-dit-v2",):
        print("=== Stage A3-V2: On-Trajectory Rollout + Frozen-Vocos Polish (4x H100) ===", flush=True)
        v2 = train_dit_v2_rollout.remote(
            init_student_path=f"/vol/mini_mf/dit_{dit_layers}l_mf/final/model",
            vocos_dir="/vol/mini_mf/vocos_48k_v1/final",
            max_steps=dit_steps,
            lr=dit_lr,
            distill_cfg_scale=distill_cfg_scale,
            speaker_scale=speaker_scale,
            run_name=run_name or f"dit_{dit_layers}l_mf_v2",
        )
        (out_local / f"a3v2_dit_{dit_layers}l_summary.json").write_text(json.dumps(v2, indent=2))
        print("A3-V2 DONE:", json.dumps(v2, indent=2), flush=True)

    if stage in ("eval-stage-a", "all-a", "eval-v2"):
        print("=== Stage A Verification: Acoustic Quality + 4-core CPU RTF ===", flush=True)
        if stage == "eval-v2":
            rname = run_name or f"dit_{dit_layers}l_mf_v2"
            dit_dirs = {f"mini_a_dit{dit_layers}l_v2": f"/vol/mini_mf/{rname}/final/model"}
            out_sub = "eval_stage_a_v2"
        else:
            rname = run_name or f"dit_{dit_layers}l_mf"
            dit_dirs = {f"mini_a_dit{dit_layers}l": f"/vol/mini_mf/{rname}/final/model"}
            out_sub = "eval_stage_a"
        # Launch GPU quality eval and 4-core CPU latency benchmark in parallel!
        q_call = eval_stage_a_quality.spawn(
            vocos_dir="/vol/mini_mf/vocos_48k_v1/final",
            pe_dir=f"/vol/mini_mf/patch_encoder_{pe_layers}l",
            dit_model_dirs=dit_dirs,
            out_subdir=out_sub,
        )
        c_call = bench_stage_a_cpu.spawn(
            vocos_dir="/vol/mini_mf/vocos_48k_v1/final",
            dit_model_dir=f"/vol/mini_mf/{rname}/final/model",
        )
        q_res = q_call.get()
        c_res = c_call.get()
        (out_local / f"{out_sub}_quality.json").write_text(json.dumps(q_res, indent=2))
        (out_local / f"{out_sub}_cpu_bench.json").write_text(json.dumps(c_res, indent=2))
        print("STAGE A QUALITY:", json.dumps({k: v["_avg"] for k, v in q_res.items()}, indent=2))
        print("STAGE A CPU BENCH:", json.dumps(c_res, indent=2))
