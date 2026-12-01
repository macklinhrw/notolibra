"""Universal Multilingual Vocos48k-v2 (EN/ZH/JA) + Pure 100% dt=0 CFG-Distilled DiT (TGR).

Strictly respects <= 4 concurrent GPUs on Modal workspace `mreevewi`.
Stages:
  1. `cache-multilingual`: Precompute frozen AudioVAE latents for tts-lotm (ZH) & tts-marine (JA)
     onto tts-tgr:/mini_mf/latents_cache_{lotm,marine} (~2 min on 4x H100; TGR already cached!).
  2. `train-vocos-v2`:     Train universal ~11.6M Vocos48kV2 (200 Hz hop=240, n_fft=1920 8x COLA,
     SnakeBeta, quasi-causal 85 ms lookahead, unit-circle phase head, STFT consistency loss,
     DAC/BigVGAN-v2 Multi-Band Complex STFT Discriminator + 48 kHz MPD) on EN+ZH+JA (~40 min on 4x H100).
  3. `train-dit-cfg0`:     Train pure 100% dt=0 CFG-distilled 18L DiT (native flow_matching mode,
     guidance_scale=0.0 at inference!) + temporal & cross-patch boundary continuity loss (~8 min on 4x H100).
  4. `eval`:               A/B Vocos48k-v2 vs Vocos48k-v1 vs BigVGAN on EN (TGR), ZH (Wu Wen), JA (Marine)
     + TGR dit_18l_cfg0 (4-step & 6-step) quality + 4-thread CPU streaming benchmark!

Usage:
  modal run modal_vocos_v2_and_cfg0.py --stage all
"""

from __future__ import annotations

import json
import math
import os
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("tgr-vocos-v2-cfg0")

vol_tgr = modal.Volume.from_name("tts-tgr", create_if_missing=True)
vol_lotm = modal.Volume.from_name("tts-lotm", create_if_missing=False)
vol_marine = modal.Volume.from_name("tts-marine", create_if_missing=False)

VOL_TGR = Path("/vol")
VOL_LOTM = Path("/vol_lotm")
VOL_MARINE = Path("/vol_marine")

TEACHER_TGR = "/vol/runs/tgr_soar_v2/checkpoint-00001800/model"
PE_4L_DIR = "/vol/mini_mf/patch_encoder_4l"
MINI_ROOT = "/vol/mini_mf"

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
    .add_local_file(str(SCRIPT_DIR / "vocos_48k_v2.py"), "/opt/mini_mf/vocos_48k_v2.py")
)

eval_image = (
    _core_image.run_commands("pip install -q openai-whisper speechmos")
    .add_local_file(str(SCRIPT_DIR / "vocos_48k.py"), "/opt/mini_mf/vocos_48k.py")
    .add_local_file(str(SCRIPT_DIR / "vocos_48k_v2.py"), "/opt/mini_mf/vocos_48k_v2.py")
)

ALL_VOLS = {
    str(VOL_TGR): vol_tgr,
    str(VOL_LOTM): vol_lotm,
    str(VOL_MARINE): vol_marine,
}


# ---------------------------------------------------------------------------
# Stage 1: Cache frozen AudioVAE latents for tts-lotm (ZH) & tts-marine (JA)
# ---------------------------------------------------------------------------


@app.function(
    image=base_image,
    gpu="H100",
    cpu=8,
    memory=32768,
    timeout=1800,
    volumes=ALL_VOLS,
    secrets=[modal.Secret.from_name("huggingface")],
    max_containers=4,
)
def _cache_dataset_shard(
    ds_name: str,
    manifest_path: str,
    vol_prefix: str,
    split: str,
    shard_id: int,
    num_shards: int,
) -> dict:
    import soundfile as sf
    import torch
    from concurrent.futures import ThreadPoolExecutor

    from dots_tts.models.dots_tts.model import DotsTtsModel

    t0 = time.time()
    cache_dir = VOL_TGR / "mini_mf" / f"latents_cache_{ds_name}" / split
    cache_dir.mkdir(parents=True, exist_ok=True)
    shard_out = cache_dir / f"shard_{shard_id:02d}.pt"

    records = []
    with open(manifest_path, "r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line:
                records.append(json.loads(line))
    my_recs = [r for i, r in enumerate(records) if i % num_shards == shard_id]

    if shard_out.is_file():
        existing = torch.load(shard_out, map_location="cpu", weights_only=False)
        if len(existing) >= max(1, int(0.95 * len(my_recs))):
            print(f"[Cache {ds_name}/{split} s{shard_id}] already cached {len(existing)} items", flush=True)
            return {"ds": ds_name, "split": split, "shard": shard_id, "count": len(existing), "cached": True}

    print(f"[Cache {ds_name}/{split} s{shard_id}/{num_shards}] loading frozen AudioVAE ({len(my_recs)} clips)...", flush=True)
    model = DotsTtsModel.from_pretrained(TEACHER_TGR)
    vocoder = model.vocoder.to("cuda").eval()
    hop = int(model.hop_size)  # 1920
    samples_per_patch = hop * int(model.config.patch_size)  # 7680
    del model.core, model.xvector_extractor
    torch.cuda.empty_cache()

    def _resolve_path(r: dict) -> str:
        raw = str(r.get("audio_path") or r.get("audio") or r.get("wav_path") or r["path"])
        if vol_prefix and raw.startswith("/vol/"):
            return vol_prefix.rstrip("/") + "/" + raw[len("/vol/"):]
        return raw

    def _read_wav(p: str):
        w, sr = sf.read(p, dtype="float32")
        if w.ndim > 1:
            w = w.mean(axis=1)
        return p, w, sr

    items = []
    paths = [_resolve_path(r) for r in my_recs]
    with ThreadPoolExecutor(max_workers=8) as pool:
        for base in range(0, len(my_recs), 64):
            batch_recs = my_recs[base : base + 64]
            batch_paths = paths[base : base + 64]
            loaded = list(pool.map(_read_wav, batch_paths))
            for rec, (apath, wav, sr) in zip(batch_recs, loaded):
                if sr != 48000:
                    continue
                n_samples = (len(wav) // samples_per_patch) * samples_per_patch
                if n_samples < samples_per_patch * 2:
                    continue
                w_t = torch.from_numpy(wav[:n_samples]).to("cuda", non_blocking=True)
                with torch.inference_mode():
                    lat = vocoder.extract_latents(w_t.view(1, 1, -1))  # [1, 256, T]
                items.append(
                    {
                        "audio_path": apath,
                        "lang": ds_name,
                        "n_samples": int(n_samples),
                        "latents_fp16": lat.squeeze(0).to(torch.float16).cpu(),
                    }
                )
            done = min(base + 64, len(my_recs))
            if done % 512 == 0 or done == len(my_recs):
                print(f"  [Cache {ds_name}/{split} s{shard_id}] {done}/{len(my_recs)} ({time.time()-t0:.1f}s)", flush=True)

    torch.save(items, shard_out)
    vol_tgr.commit()
    hrs = sum(x["n_samples"] for x in items) / 48000.0 / 3600.0
    print(f"[Cache {ds_name}/{split} s{shard_id}] DONE {len(items)} items ({hrs:.2f}h) in {time.time()-t0:.1f}s", flush=True)
    return {"ds": ds_name, "split": split, "shard": shard_id, "count": len(items), "hours": round(hrs, 3)}


# ---------------------------------------------------------------------------
# Stage 2: Universal Multilingual Vocos48kV2 (EN + ZH + JA, 4x H100 DDP)
# ---------------------------------------------------------------------------

VOCOS_V2_TRAIN_SCRIPT = r'''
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

sys.path.insert(0, "/opt/mini_mf")
from vocos_48k_v2 import (
    MultiBandComplexSTFTDiscriminator,
    MultiPeriodDiscriminator48k,
    MultiResMelSTFTConsistencyLoss,
    Vocos48kV2,
    Vocos48kV2Config,
    discriminator_hinge_loss,
    feature_matching_loss,
    generator_hinge_loss,
    self_test_streaming_equivalence,
)


def load_cache(cache_dir: Path, lang_tag: str) -> list[dict]:
    items = []
    for p in sorted(cache_dir.glob("shard_*.pt")):
        shard = torch.load(p, map_location="cpu", weights_only=False)
        for rec in shard:
            rec["lang"] = lang_tag
            items.append(rec)
    return items


class MultilingualVocosDataset(Dataset):
    def __init__(
        self,
        pools: dict[str, list[dict]],
        weights: dict[str, float],
        crop_frames: int = 32,
        hop_size: int = 1920,
        noise_aug_prob: float = 0.25,
        noise_aug_scale: float = 0.02,
        is_val: bool = False,
        virtual_size: int = 256000,
    ):
        self.crop_frames = crop_frames
        self.hop_size = hop_size
        self.crop_samples = crop_frames * hop_size
        self.noise_aug_prob = noise_aug_prob
        self.noise_aug_scale = noise_aug_scale
        self.is_val = is_val
        self.pools = {k: [x for x in v if x["latents_fp16"].size(1) >= crop_frames] for k, v in pools.items()}
        self.langs = [k for k, v in self.pools.items() if len(v) > 0]
        if is_val:
            self.val_items = []
            for k in self.langs:
                self.val_items.extend(self.pools[k][:48])
        else:
            w = [weights[k] for k in self.langs]
            s = sum(w)
            self.probs = [x / s for x in w]
            self.virtual_size = virtual_size

    def __len__(self) -> int:
        return len(self.val_items) if self.is_val else self.virtual_size

    def __getitem__(self, idx: int):
        if self.is_val:
            rec = self.val_items[idx]
        else:
            lang = random.choices(self.langs, weights=self.probs, k=1)[0]
            pool = self.pools[lang]
            rec = pool[random.randint(0, len(pool) - 1)]

        lat = rec["latents_fp16"].float()
        T = lat.size(1)
        start_f = (T - self.crop_frames) // 2 if self.is_val else random.randint(0, T - self.crop_frames)
        lat_crop = lat[:, start_f : start_f + self.crop_frames]
        m_q, logs_q = lat_crop.chunk(2, dim=0)
        if self.is_val:
            gen = torch.Generator().manual_seed(1234 + idx)
            z = m_q + torch.randn(m_q.shape, generator=gen) * torch.exp(logs_q)
        else:
            z = m_q + torch.randn_like(m_q) * torch.exp(logs_q)
            if random.random() < self.noise_aug_prob:
                z = z + torch.randn_like(z) * (self.noise_aug_scale * z.std().clamp(min=0.1))

        start_s = start_f * self.hop_size
        wav, _sr = sf.read(rec["audio_path"], start=start_s, stop=start_s + self.crop_samples, dtype="float32")
        if wav.ndim > 1:
            wav = wav.mean(axis=1)
        if len(wav) < self.crop_samples:
            wav = np.pad(wav, (0, self.crop_samples - len(wav)))
        return z, torch.from_numpy(wav[: self.crop_samples]).unsqueeze(0)


class GenWithSpec(nn.Module):
    def __init__(self, gen: Vocos48kV2):
        super().__init__()
        self.gen = gen

    def forward(self, z: torch.Tensor):
        return self.gen.forward_with_spec(z)


def main():
    rank = int(os.environ["RANK"])
    local_rank = int(os.environ["LOCAL_RANK"])
    world_size = int(os.environ["WORLD_SIZE"])
    dist.init_process_group("nccl")
    torch.cuda.set_device(local_rank)
    device = torch.device("cuda", local_rank)

    max_steps = int(os.environ.get("VOCOS_STEPS", "24000"))
    gan_start = int(os.environ.get("VOCOS_GAN_START", "2000"))
    batch_per_gpu = int(os.environ.get("VOCOS_BS", "8"))
    lr_g = float(os.environ.get("VOCOS_LR_G", "3e-4"))
    lr_d = float(os.environ.get("VOCOS_LR_D", "2e-4"))
    out_dir = Path(os.environ["VOCOS_OUT_DIR"])
    out_dir.mkdir(parents=True, exist_ok=True)

    torch.manual_seed(42 + rank)
    random.seed(42 + rank)
    np.random.seed(42 + rank)
    torch.backends.cuda.matmul.allow_tf32 = True
    torch.backends.cudnn.benchmark = True

    if rank == 0:
        diff = self_test_streaming_equivalence()
        _y = torch.randn(1, 32 * 1920)
        _win = torch.hann_window(1920, periodic=True)
        _pad = (1920 - 240) // 2
        _S = torch.stft(F.pad(_y, (_pad, _pad)), n_fft=1920, hop_length=240, win_length=1920, window=_win, center=False, return_complex=True)
        _m = Vocos48kV2().eval()
        _frames = torch.fft.irfft(_S, n=1920, dim=1) * _win.view(1, 1920, 1)
        _y_rec = _m._ola_batch(_frames).squeeze(1)
        _S_rec = torch.stft(F.pad(_y_rec, (_pad, _pad)), n_fft=1920, hop_length=240, win_length=1920, window=_win, center=False, return_complex=True)
        cons_err = float((_S[:, :, 4:-4] - _S_rec[:, :, 4:-4]).abs().max().item())
        assert cons_err < 1e-4, f"STFT consistency scaling mismatch: {cons_err}"
        print(f"[VocosV2] self-test PASS: streaming_diff={diff:.2e}, stft_consistency_identity={cons_err:.2e}", flush=True)

    train_pools = {
        "en_tgr": load_cache(Path("/vol/mini_mf/latents_cache/train"), "en_tgr"),
        "zh_lotm": load_cache(Path("/vol/mini_mf/latents_cache_lotm/train"), "zh_lotm"),
        "ja_marine": load_cache(Path("/vol/mini_mf/latents_cache_marine/train"), "ja_marine"),
    }
    val_pools = {
        "en_tgr": load_cache(Path("/vol/mini_mf/latents_cache/val"), "en_tgr"),
        "zh_lotm": load_cache(Path("/vol/mini_mf/latents_cache_lotm/val"), "zh_lotm"),
        "ja_marine": load_cache(Path("/vol/mini_mf/latents_cache_marine/val"), "ja_marine"),
    }
    weights = {"en_tgr": 0.40, "zh_lotm": 0.25, "ja_marine": 0.35}

    if rank == 0:
        for k in train_pools:
            hrs = sum(x["n_samples"] for x in train_pools[k]) / 48000.0 / 3600.0
            print(f"[VocosV2] Pool {k:10s}: train={len(train_pools[k]):4d} ({hrs:.2f}h, w={weights[k]:.2f}) val={len(val_pools[k]):3d}", flush=True)

    train_ds = MultilingualVocosDataset(train_pools, weights=weights, crop_frames=32, is_val=False, virtual_size=256000)
    val_ds = MultilingualVocosDataset(val_pools, weights=weights, crop_frames=32, is_val=True)

    def _worker_init(wid):
        s = 10000 + rank * 100 + wid
        random.seed(s)
        np.random.seed(s)
        torch.manual_seed(s)

    train_loader = DataLoader(
        train_ds,
        batch_size=batch_per_gpu,
        shuffle=True,
        num_workers=4,
        pin_memory=True,
        drop_last=True,
        persistent_workers=True,
        worker_init_fn=_worker_init,
    )
    val_loader = DataLoader(val_ds, batch_size=8, shuffle=False, num_workers=2)

    cfg = Vocos48kV2Config()
    gen = Vocos48kV2(cfg).to(device)
    ema_gen = copy.deepcopy(gen).eval()
    for p in ema_gen.parameters():
        p.requires_grad_(False)

    mpd = MultiPeriodDiscriminator48k().to(device)
    mbstft = MultiBandComplexSTFTDiscriminator().to(device)
    spec_loss_fn = MultiResMelSTFTConsistencyLoss(sample_rate=48000, n_fft_head=cfg.n_fft, hop_head=cfg.hop_length).to(device)

    gen_ddp = DDP(GenWithSpec(gen), device_ids=[local_rank])
    mpd_ddp = DDP(mpd, device_ids=[local_rank])
    mbstft_ddp = DDP(mbstft, device_ids=[local_rank])

    opt_g = torch.optim.AdamW(gen_ddp.parameters(), lr=lr_g, betas=(0.8, 0.99), weight_decay=1e-4)
    opt_d = torch.optim.AdamW(
        list(mpd_ddp.parameters()) + list(mbstft_ddp.parameters()),
        lr=lr_d,
        betas=(0.8, 0.99),
        weight_decay=1e-4,
    )

    def lr_lambda(step: int) -> float:
        warmup = 500
        if step < warmup:
            return float(step + 1) / float(warmup)
        prog = (step - warmup) / max(1, max_steps - warmup)
        return 0.05 + 0.95 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

    sched_g = torch.optim.lr_scheduler.LambdaLR(opt_g, lr_lambda)
    sched_d = torch.optim.lr_scheduler.LambdaLR(opt_d, lr_lambda)

    if rank == 0:
        gp = sum(p.numel() for p in gen.parameters()) / 1e6
        dp = (sum(p.numel() for p in mpd.parameters()) + sum(p.numel() for p in mbstft.parameters())) / 1e6
        print(f"[VocosV2] Gen={gp:.2f}M params, Disc(MPD48k+MBComplexSTFT)={dp:.2f}M params | steps={max_steps} gan_start={gan_start}", flush=True)

    t0 = time.time()
    step = 0
    best_val_mel = 1e9
    ema_decay = 0.999

    def eval_val(model_eval: Vocos48kV2) -> tuple[float, float, float]:
        model_eval.eval()
        mels, stfts, conss = [], [], []
        with torch.no_grad():
            for z, y in val_loader:
                z = z.to(device)
                y = y.to(device)
                y_hat, pspec = model_eval.forward_with_spec(z)
                ml, sl, cl = spec_loss_fn(y_hat, y, pspec)
                mels.append(float(ml.item()))
                stfts.append(float(sl.item()))
                conss.append(float(cl.item()))
        return float(np.mean(mels)), float(np.mean(stfts)), float(np.mean(conss))

    while step < max_steps:
        for z, y in train_loader:
            if step >= max_steps:
                break
            z = z.to(device, non_blocking=True)
            y = y.to(device, non_blocking=True)
            use_gan = step >= gan_start

            with torch.autocast("cuda", dtype=torch.bfloat16):
                y_hat, pred_spec = gen_ddp(z)

            # 1. Discriminator update
            d_loss_val = 0.0
            if use_gan:
                opt_d.zero_grad(set_to_none=True)
                with torch.autocast("cuda", dtype=torch.bfloat16):
                    mpd_r, mpd_g, _, _ = mpd_ddp(y, y_hat.detach())
                    mb_r, mb_g, _, _ = mbstft_ddp(y, y_hat.detach())
                    loss_d = discriminator_hinge_loss(mpd_r, mpd_g) + discriminator_hinge_loss(mb_r, mb_g)
                loss_d.backward()
                torch.nn.utils.clip_grad_norm_(list(mpd_ddp.parameters()) + list(mbstft_ddp.parameters()), 5.0)
                opt_d.step()
                sched_d.step()
                d_loss_val = float(loss_d.item())

            # 2. Generator update
            opt_g.zero_grad(set_to_none=True)
            mel_l, stft_l, cons_l = spec_loss_fn(y_hat, y, pred_spec)
            loss_g = 45.0 * mel_l + 15.0 * stft_l + 10.0 * cons_l
            gan_l_val = 0.0
            fm_l_val = 0.0
            if use_gan:
                with torch.autocast("cuda", dtype=torch.bfloat16):
                    _, mpd_g, mpd_fr, mpd_fg = mpd_ddp(y, y_hat)
                    _, mb_g, mb_fr, mb_fg = mbstft_ddp(y, y_hat)
                    g_adv = generator_hinge_loss(mpd_g) + generator_hinge_loss(mb_g)
                    fm = feature_matching_loss(mpd_fr, mpd_fg) + feature_matching_loss(mb_fr, mb_fg)
                loss_g = loss_g + 1.0 * g_adv + 2.0 * fm
                gan_l_val = float(g_adv.item())
                fm_l_val = float(fm.item())

            loss_g.backward()
            torch.nn.utils.clip_grad_norm_(gen_ddp.parameters(), 5.0)
            opt_g.step()
            sched_g.step()

            with torch.no_grad():
                d_cur = min(ema_decay, (1.0 + step) / (10.0 + step))
                for p_ema, p in zip(ema_gen.parameters(), gen.parameters()):
                    p_ema.mul_(d_cur).add_(p.data, alpha=1.0 - d_cur)

            step += 1
            if rank == 0 and (step % 500 == 0 or step == 1 or step == max_steps):
                print(
                    f"[VocosV2 step {step:5d}/{max_steps}] mel={mel_l.item():.4f} stft={stft_l.item():.4f} "
                    f"cons={cons_l.item():.4f} adv={gan_l_val:.3f} fm={fm_l_val:.3f} d={d_loss_val:.3f} "
                    f"lr={sched_g.get_last_lr()[0]:.2e} ({time.time()-t0:.1f}s)",
                    flush=True,
                )

            if step % 4000 == 0 or step == max_steps:
                if rank == 0:
                    vmel, vstft, vcons = eval_val(ema_gen)
                    print(f"  [VocosV2 VAL step {step}] ema_val_mel={vmel:.4f} val_stft={vstft:.4f} val_cons={vcons:.4f}", flush=True)
                    ema_gen.save_pretrained(out_dir / f"step_{step:06d}")
                    if vmel < best_val_mel:
                        best_val_mel = vmel
                        ema_gen.save_pretrained(out_dir / "best")
                    if step == max_steps:
                        ema_gen.save_pretrained(out_dir / "final")
                        (out_dir / "train_summary.json").write_text(
                            json.dumps(
                                {
                                    "steps": step,
                                    "best_val_mel": round(best_val_mel, 5),
                                    "final_val_mel": round(vmel, 5),
                                    "final_val_stft": round(vstft, 5),
                                    "final_val_cons": round(vcons, 5),
                                    "elapsed_s": round(time.time() - t0, 1),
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
    timeout=10800,
    volumes=ALL_VOLS,
    secrets=[modal.Secret.from_name("huggingface")],
)
def train_vocos_v2(
    max_steps: int = 24000,
    gan_start: int = 2000,
    batch_per_gpu: int = 8,
    run_name: str = "vocos_48k_v2_multi",
) -> dict:
    vol_tgr.reload()
    vol_lotm.reload()
    vol_marine.reload()
    out_dir = VOL_TGR / "mini_mf" / run_name
    out_dir.mkdir(parents=True, exist_ok=True)
    script_path = Path("/tmp/train_vocos_v2.py")
    script_path.write_text(VOCOS_V2_TRAIN_SCRIPT, encoding="utf-8")

    env = os.environ.copy()
    env.update(
        {
            "VOCOS_STEPS": str(max_steps),
            "VOCOS_GAN_START": str(gan_start),
            "VOCOS_BS": str(batch_per_gpu),
            "VOCOS_OUT_DIR": str(out_dir),
            "PYTHONUNBUFFERED": "1",
        }
    )
    cmd = ["torchrun", "--standalone", "--nproc_per_node=4", str(script_path)]
    t0 = time.time()
    proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, env=env)
    assert proc.stdout is not None
    for line in proc.stdout:
        print(line, end="", flush=True)
        if "[VocosV2 VAL" in line:
            try:
                vol_tgr.commit()
            except Exception:
                pass
    rc = proc.wait()
    vol_tgr.commit()
    if rc != 0:
        raise RuntimeError(f"train_vocos_v2 failed with exit code {rc}")
    summary = json.loads((out_dir / "train_summary.json").read_text(encoding="utf-8"))
    summary["out_dir"] = str(out_dir)
    summary["wall_s"] = round(time.time() - t0, 1)
    return summary


# ---------------------------------------------------------------------------
# Stage 3: Pure 100% dt=0 CFG-Distilled 18L DiT + Patch-Boundary Continuity
# ---------------------------------------------------------------------------

DIT_CFG0_SCRIPT = r'''
import copy
import json
import math
import os
import random
import time
from pathlib import Path
from typing import Any

import numpy as np
import torch
import torch.distributed as dist
import torch.nn as nn
from einops import rearrange
from safetensors.torch import load_file
from torch.nn.parallel import DistributedDataParallel as DDP

from dots_tts.config import app as app_config
from dots_tts.data import builders as data_module
from dots_tts.models.dots_tts.config import MeanFlowConfig
from dots_tts.models.dots_tts.model import DotsTtsModel
from dots_tts.modules.backbone.dit import DiT
from dots_tts.modules.backbone.encoder import VAESemanticEncoder


def build_cfg0_student(teacher_path: str, pe_dir: str) -> DotsTtsModel:
    """Single-branch (branch_multiplier=1) CFG-baked instantaneous flow DotsTtsModel.

    Uses mode='meanflow' so DotsTtsRuntime/CachedDiTRunner run 1 branch (no CFG!) natively,
    while permanently zero-freezing duration_embedder so duration is identically ignored for
    any NFE (4-step, 6-step, etc.) -> exact dt=0 instantaneous CFG=1.05 flow!
    """
    student = DotsTtsModel.from_pretrained(teacher_path)
    student.set_cfg_droprate(cfg_droprate=0.0, xvec_drop_rate=0.0)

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

    old_dit = student.core.velocity_field_predictor
    mf_cfg = MeanFlowConfig(enabled=True, use_duration_embedding=True)
    student.config.meanflow = mf_cfg
    student.config.sampling = None
    student.core.meanflow_config = mf_cfg
    student.core.mode = "meanflow"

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
        for si in range(len(old_dit.blocks)):
            new_dit.blocks[si].load_state_dict(old_dit.blocks[si].state_dict())
        # Permanently zero out duration_embedder so duration has ZERO effect at any NFE!
        for p in new_dit.duration_embedder.parameters():
            p.zero_()
    student.core.velocity_field_predictor = new_dit

    for p in student.parameters():
        p.requires_grad_(False)
    for p in student.core.velocity_field_predictor.parameters():
        p.requires_grad_(True)
    for p in student.core.velocity_field_predictor.duration_embedder.parameters():
        p.requires_grad_(False)
    return student


def _run_llm_hiddens(core, input_ids, input_ids_lengths, input_span_mask, latents_raw, latent_lengths):
    patch_embeddings = core.patch_encoder(latents_raw.to(core.patch_encoder.input_dtype), x_lens=latent_lengths)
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
    out = core._llm_base_model()(
        inputs_embeds=inputs_embeds,
        attention_mask=llm_seq_mask.long(),
        use_cache=False,
        return_dict=True,
    )
    return out.last_hidden_state, inputs_embeds


def sample_flow_times(batch_size: int, device: torch.device) -> torch.Tensor:
    """Balanced time sampling covering t in [0, 1] plus exact 4-step & 6-step Euler grid points!"""
    grid_vals = [0.0, 1 / 6, 0.25, 2 / 6, 0.5, 4 / 6, 0.75, 5 / 6]
    t_out = torch.empty(batch_size, device=device, dtype=torch.float32)
    for b in range(batch_size):
        r = random.random()
        if r < 0.35:
            t_out[b] = random.choice(grid_vals)
        else:
            # Logit-normal(0.0, 1.0) gives strong coverage across [0.1, 0.95] (better near t=1 than -0.4!)
            t_out[b] = float(torch.sigmoid(torch.randn(())).item())
    return t_out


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
    max_steps = int(os.environ.get("DIT_STEPS", "2000"))
    grad_accum = int(os.environ.get("DIT_GRAD_ACCUM", "2"))
    lr = float(os.environ.get("DIT_LR", "3e-5"))
    cfg_scale = float(os.environ.get("DISTILL_CFG_SCALE", "1.05"))
    speaker_scale = float(os.environ.get("SPEAKER_SCALE", "1.5"))
    out_dir = Path(os.environ["DIT_OUT_DIR"])
    out_dir.mkdir(parents=True, exist_ok=True)

    torch.manual_seed(42 + rank)
    random.seed(42 + rank)
    np.random.seed(42 + rank)
    torch.backends.cuda.matmul.allow_tf32 = True

    student = build_cfg0_student(teacher_path, pe_dir).to(device)
    teacher = DotsTtsModel.from_pretrained(teacher_path).to(device).eval()
    for p in teacher.parameters():
        p.requires_grad_(False)
    student.vocoder = teacher.vocoder
    student.xvector_extractor = teacher.xvector_extractor

    teacher.core.llm.to(torch.bfloat16)
    teacher.core.patch_encoder.to(torch.bfloat16)
    teacher.core.velocity_field_predictor.to(torch.bfloat16)
    student.core.llm.to(torch.bfloat16)
    student.core.patch_encoder.to(torch.bfloat16)

    student_dit = student.core.velocity_field_predictor
    ema_dit = copy.deepcopy(student_dit).eval()
    for p in ema_dit.parameters():
        p.requires_grad_(False)
    dit_ddp = DDP(student_dit, device_ids=[local_rank])

    if rank == 0:
        dp = sum(p.numel() for p in student_dit.parameters()) / 1e6
        print(f"[CFG0] Pure 100% dt=0 CFG-distilled 18L DiT ({dp:.1f}M) | cfg={cfg_scale} spk={speaker_scale} steps={max_steps}", flush=True)

    class _RankAcc:
        def __init__(self, r, ws):
            self.process_index = r
            self.num_processes = ws
            self.is_main_process = r == 0

    acc = _RankAcc(rank, world_size)
    app_cfg = app_config.load_config(cfg_path)
    tokenizer = student.tokenizer
    train_ds = data_module.build_training_dataset(app_cfg.train_data, tokenizer=tokenizer, seed=42, accelerator=acc)
    train_loader = data_module.build_training_dataloader(train_ds, app_cfg.train_data, tokenizer=tokenizer)
    val_cfg = app_cfg.val_data.model_copy(deep=True)
    val_cfg.num_tokens_per_epoch = None
    val_ds = data_module.build_validation_dataset(val_cfg, tokenizer=tokenizer, seed=42, accelerator=acc)
    val_loader = data_module.build_validation_dataloader(val_ds, val_cfg, tokenizer=tokenizer)

    opt = torch.optim.AdamW([p for p in dit_ddp.parameters() if p.requires_grad], lr=lr, weight_decay=0.01)
    warmup = 100

    def lr_lambda(step: int) -> float:
        if step < warmup:
            return float(step + 1) / float(warmup)
        prog = (step - warmup) / max(1, max_steps - warmup)
        return 0.05 + 0.95 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

    sched = torch.optim.lr_scheduler.LambdaLR(opt, lr_lambda)

    def move_batch(b: dict[str, Any]) -> dict[str, Any]:
        return {k: (v.to(device, non_blocking=True) if torch.is_tensor(v) else v) for k, v in b.items()}

    # Frame weights within each 4-frame patch: emphasize patch-boundary frame 0 (1.35x) & frame 3 (1.15x)
    frame_w = torch.tensor([1.35, 1.0, 1.0, 1.15], device=device, dtype=torch.float32)
    frame_w = frame_w / frame_w.mean()

    def compute_step_loss(raw_batch: dict[str, Any], use_ema: bool = False) -> tuple[torch.Tensor, float, float]:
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

        latents_norm = student.core.io_helper.normalize(latents_raw).float()

        with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
            s_llm_hid, s_in_emb = _run_llm_hiddens(student.core, input_ids, input_ids_lengths, input_span_mask, latents_raw, latent_lengths)
            t_llm_hid, t_in_emb = _run_llm_hiddens(teacher.core, input_ids, input_ids_lengths, input_span_mask, latents_raw, latent_lengths)
            s_hid_fm = torch.where(output_span_mask.unsqueeze(-1), s_llm_hid, s_in_emb)
            t_hid_fm = torch.where(output_span_mask.unsqueeze(-1), t_llm_hid, t_in_emb)
            xvec_scaled = processed["xvector"].float() * speaker_scale
            t_xvec_cond = teacher.core.xvec_proj(xvec_scaled)
            s_xvec_cond = student.core.xvec_proj(xvec_scaled)

        t_vec = sample_flow_times(B, device)
        z0 = torch.randn_like(latents_norm)
        xt = student.core.fm_helper.sample_x_t(z0, latents_norm, t_vec.view(-1, 1, 1))
        zero_cfg = torch.zeros(B, device=device, dtype=torch.bool)
        ones_cfg = torch.ones(B, device=device, dtype=torch.bool)

        with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
            t_prefix = teacher.core.io_helper.prepare_meanflow_inputs_for_dit(
                hiddens=t_hid_fm.float(), latents=latents_norm, latent_lens=latent_lengths,
                hidden_proj=teacher.core.hidden_proj, latent_proj=teacher.core.latent_proj,
                noisy_proj=teacher.core.coordinate_proj, span_mask=output_span_mask,
                hidden_patch_size=teacher.core.hidden_patch_size, latent_patch_size=teacher.core.latent_patch_size,
                cfg_mask=zero_cfg, noise_latents=xt,
            )
            t_uncond = teacher.core.io_helper.prepare_meanflow_inputs_for_dit(
                hiddens=t_hid_fm.float(), latents=latents_norm, latent_lens=latent_lengths,
                hidden_proj=teacher.core.hidden_proj, latent_proj=teacher.core.latent_proj,
                noisy_proj=teacher.core.coordinate_proj, span_mask=output_span_mask,
                hidden_patch_size=teacher.core.hidden_patch_size, latent_patch_size=teacher.core.latent_patch_size,
                cfg_mask=ones_cfg, noise_latents=xt,
            )
            s_prefix = student.core.io_helper.prepare_meanflow_inputs_for_dit(
                hiddens=s_hid_fm.float(), latents=latents_norm, latent_lens=latent_lengths,
                hidden_proj=student.core.hidden_proj, latent_proj=student.core.latent_proj,
                noisy_proj=student.core.coordinate_proj, span_mask=output_span_mask,
                hidden_patch_size=student.core.hidden_patch_size, latent_patch_size=student.core.latent_patch_size,
                cfg_mask=zero_cfg, noise_latents=xt,
            )
            # Single fused teacher pass (cond + uncond) -> 8x faster than MeanFlow ODE rollout!
            fm_both = torch.cat([t_prefix["fm_seq"], t_uncond["fm_seq"]], dim=0).to(torch.bfloat16)
            t_both = torch.cat([t_vec, t_vec], dim=0).to(torch.bfloat16)
            pos_both = torch.cat([t_prefix["fm_pos_ids"], t_uncond["fm_pos_ids"]], dim=0)
            mask_both = torch.cat([t_prefix["fm_seq_mask"], t_uncond["fm_seq_mask"]], dim=0)
            amask_both = torch.cat([t_prefix["fm_attn_mask"], t_uncond["fm_attn_mask"]], dim=0)
            g_both = torch.cat([t_xvec_cond, torch.zeros_like(t_xvec_cond)], dim=0).to(torch.bfloat16)

            vt_both = teacher.core.velocity_field_predictor(
                x=fm_both, timesteps=t_both, pos_ids=pos_both, mask=mask_both, attn_mask=amask_both, g_cond=g_both
            )
            pred_c = teacher.core.io_helper.get_dit_outputs(
                pred_v=vt_both[:B],
                fm_prefix_lengths=t_prefix["fm_prefix_lengths"],
                fm_gen_lengths=t_prefix["fm_gen_lengths"],
                fm_gen_patch_size=t_prefix["fm_gen_patch_size"],
                latent_patch_size=t_prefix["latent_patch_size"],
            ).float()
            pred_u = teacher.core.io_helper.get_dit_outputs(
                pred_v=vt_both[B:],
                fm_prefix_lengths=t_uncond["fm_prefix_lengths"],
                fm_gen_lengths=t_uncond["fm_gen_lengths"],
                fm_gen_patch_size=t_uncond["fm_gen_patch_size"],
                latent_patch_size=t_uncond["latent_patch_size"],
            ).float()
            target = pred_c + cfg_scale * (pred_c - pred_u)  # [N_patches, 4, 128]

        dit_mod = ema_dit if use_ema else dit_ddp
        with torch.autocast("cuda", dtype=torch.bfloat16):
            student_vt = dit_mod(
                x=s_prefix["fm_seq"].to(torch.bfloat16),
                timesteps=t_vec.to(torch.bfloat16),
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
            ).float()

        # 1. Boundary-emphasized velocity MSE
        err_sq = (pred - target).pow(2).mean(dim=-1)  # [N_patches, 4]
        per_patch_mse = (err_sq * frame_w.view(1, 4)).mean(dim=-1)
        # 2. Intra-patch temporal derivative loss (smooth pitch/energy derivatives!)
        intra_diff = ((pred[:, 1:] - pred[:, :-1]) - (target[:, 1:] - target[:, :-1])).pow(2).mean(dim=(1, 2))

        mask_flat = []
        bnd_losses = []
        offset = 0
        for b in range(B):
            cnt = int(output_span_mask[b].sum().item())
            if cnt <= 0:
                continue
            wb = fm_patch_mask[b, :cnt].float()
            mask_flat.append(wb)
            # 3. Cross-patch boundary continuity loss on consecutive patches within the same clip!
            if cnt >= 2:
                # Implied clean latent x1_hat = xt + (1-t) * v: match cross-patch jump (x1[p,0] - x1[p-1,3])
                # Note: (x1_hat[p,0] - x1_hat[p-1,3]) - (x1_tgt[p,0] - x1_tgt[p-1,3])
                #     = (1 - t_b) * ((pred[p,0] - pred[p-1,3]) - (target[p,0] - target[p-1,3]))!
                p_b = pred[offset : offset + cnt]
                t_b = target[offset : offset + cnt]
                seam_diff = ((p_b[1:, 0] - p_b[:-1, 3]) - (t_b[1:, 0] - t_b[:-1, 3])).pow(2).mean(dim=-1)
                w_pair = wb[1:] * wb[:-1]
                if float(w_pair.sum().item()) > 0:
                    scale_1mt = (1.0 - t_vec[b]).clamp(min=0.1)
                    bnd_losses.append(((seam_diff * w_pair).sum() / w_pair.sum().clamp(min=1e-6)) * scale_1mt)
            offset += cnt

        weights = torch.cat(mask_flat, dim=0)
        w_sum = weights.sum().clamp(min=1e-6)
        loss_mse = (per_patch_mse * weights).sum() / w_sum
        loss_intra = (intra_diff * weights).sum() / w_sum
        loss_bnd = torch.stack(bnd_losses).mean() if bnd_losses else loss_mse.new_zeros(())
        total = loss_mse + 0.25 * loss_intra + 0.35 * loss_bnd
        return total, float(loss_mse.item()), float(loss_bnd.item())

    def save_exported(tag: str):
        save_dir = out_dir / tag / "model"
        orig = student.core.velocity_field_predictor
        student.core.velocity_field_predictor = ema_dit
        student.save_pretrained(save_dir)
        student.core.velocity_field_predictor = orig
        print(f"  [CFG0] Saved native flow_matching checkpoint -> {save_dir}", flush=True)

    t0 = time.time()
    opt_step = 0
    micro = 0
    epoch = 0
    ema_decay = 0.995
    run_mse, run_bnd, run_cnt = 0.0, 0.0, 0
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
                loss, lm, lb = compute_step_loss(raw_batch, use_ema=False)
                (loss / grad_accum).backward()
            run_mse += lm
            run_bnd += lb
            run_cnt += 1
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

                if rank == 0 and (opt_step % 50 == 0 or opt_step == 1 or opt_step == max_steps):
                    print(
                        f"[CFG0 step {opt_step:4d}/{max_steps}] mse={run_mse/max(1,run_cnt):.5f} "
                        f"bnd={run_bnd/max(1,run_cnt):.5f} lr={sched.get_last_lr()[0]:.2e} ({time.time()-t0:.1f}s)",
                        flush=True,
                    )
                    run_mse, run_bnd, run_cnt = 0.0, 0.0, 0

                if opt_step % 500 == 0 or opt_step == max_steps:
                    if rank == 0:
                        vm, vb = [], []
                        val_loader.set_epoch(0)
                        with torch.no_grad():
                            for vi, batch_v in enumerate(val_loader):
                                if vi >= 15:
                                    break
                                _, lm_v, lb_v = compute_step_loss(batch_v, use_ema=True)
                                vm.append(lm_v)
                                vb.append(lb_v)
                        print(f"  [CFG0 VAL step {opt_step}] ema_val_mse={np.mean(vm):.5f} val_bnd={np.mean(vb):.5f}", flush=True)
                        save_exported(f"checkpoint-{opt_step:06d}")
                        if opt_step == max_steps:
                            save_exported("final")
                            (out_dir / "train_summary.json").write_text(
                                json.dumps(
                                    {
                                        "steps": opt_step,
                                        "ema_val_mse": round(float(np.mean(vm)), 6),
                                        "ema_val_bnd": round(float(np.mean(vb)), 6),
                                        "elapsed_s": round(time.time() - t0, 1),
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
    memory=131072,
    timeout=7200,
    volumes={str(VOL_TGR): vol_tgr},
    secrets=[modal.Secret.from_name("huggingface")],
)
def train_dit_cfg0(
    max_steps: int = 2000,
    lr: float = 3e-5,
    distill_cfg_scale: float = 1.05,
    speaker_scale: float = 1.5,
    run_name: str = "dit_18l_cfg0",
) -> dict:
    import yaml

    vol_tgr.reload()
    out_dir = VOL_TGR / "mini_mf" / run_name
    out_dir.mkdir(parents=True, exist_ok=True)
    cfg_path = out_dir / "cfg0_data.yaml"
    ds_root = VOL_TGR / "dataset_v2"
    cfg_dict = {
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
            "pretrained_model_path": TEACHER_TGR,
            "output_dir": str(out_dir),
            "seed": 42,
            "learning_rate": lr,
            "cfg_droprate": 0.0,
            "xvec_drop_rate": 0.0,
            "weight_decay": 0.01,
            "warmup_steps": 100,
            "max_train_steps": max_steps,
            "gradient_accumulation_steps": 2,
            "grad_clip_norm": 1.0,
            "save_interval": 500,
            "max_checkpoints_to_keep": 6,
            "log_interval": 50,
            "eval_interval": 500,
            "max_eval_batches": 20,
            "run_eval_on_start": False,
        },
        "loss": {"ce_weight": 0.0, "fm_weight": 1.0, "eos_weight": 0.0},
    }
    cfg_path.write_text(yaml.safe_dump(cfg_dict, sort_keys=False), encoding="utf-8")

    script_path = Path("/tmp/train_dit_cfg0.py")
    script_path.write_text(DIT_CFG0_SCRIPT, encoding="utf-8")
    env = os.environ.copy()
    env.update(
        {
            "TEACHER_MODEL_PATH": TEACHER_TGR,
            "MF_CONFIG_PATH": str(cfg_path),
            "PE_DIR": PE_4L_DIR,
            "DIT_STEPS": str(max_steps),
            "DIT_GRAD_ACCUM": "2",
            "DIT_LR": str(lr),
            "DISTILL_CFG_SCALE": str(distill_cfg_scale),
            "SPEAKER_SCALE": str(speaker_scale),
            "DIT_OUT_DIR": str(out_dir),
            "PYTHONUNBUFFERED": "1",
        }
    )
    cmd = ["torchrun", "--standalone", "--nproc_per_node=4", str(script_path)]
    t0 = time.time()
    proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, env=env)
    assert proc.stdout is not None
    for line in proc.stdout:
        print(line, end="", flush=True)
        if "[CFG0 VAL" in line:
            try:
                vol_tgr.commit()
            except Exception:
                pass
    rc = proc.wait()
    vol_tgr.commit()
    if rc != 0:
        raise RuntimeError(f"train_dit_cfg0 failed with exit code {rc}")
    summary = json.loads((out_dir / "train_summary.json").read_text(encoding="utf-8"))
    summary["out_dir"] = str(out_dir)
    summary["wall_s"] = round(time.time() - t0, 1)
    return summary


# ---------------------------------------------------------------------------
# Stage 4: Multilingual VocosV2 A/B Eval + TGR CFG0 Eval + 4-core CPU Bench
# ---------------------------------------------------------------------------

IB_TEXT = (
    "Chapter 1. The rainforest was thick with wet green heat. "
    "Every breath carried the heavy scent of rotting leaves, damp bark, and dark mud. "
    "Zhen Jin pushed past a curtain of dripping vines, his hand resting on the hilt of his sword "
    "as his eyes scanned the shadows ahead. Something was moving between the massive trunks, "
    "too quiet for a wild boar and far too patient."
)

RI_TEXT = (
    "The door to the Rose and Thorn swung open, spilling warm amber light across the cobblestones. "
    "Royce paused in the threshold, his dark cloak still heavy with autumn rain, "
    "and studied the crowded tavern with eyes that missed nothing."
)


@app.function(
    image=eval_image,
    gpu="H100",
    cpu=8,
    memory=32768,
    timeout=1800,
    volumes=ALL_VOLS,
    secrets=[modal.Secret.from_name("huggingface")],
)
def eval_vocos_v2_and_cfg0(
    vocos_v2_dir: str = "/vol/mini_mf/vocos_48k_v2_multi/best",
    vocos_v1_dir: str = "/vol/mini_mf/vocos_48k_v1/final",
    cfg0_model_dir: str = "/vol/mini_mf/dit_18l_cfg0/final/model",
) -> dict:
    import numpy as np
    import pyloudnorm as pyln
    import soundfile as sf
    import torch
    from scipy.signal import resample_poly
    from transformers import AutoFeatureExtractor, WavLMForXVector

    sys.path.insert(0, "/opt/mini_mf")
    from vocos_48k import Vocos48kCausal
    from vocos_48k_v2 import Vocos48kV2
    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    vol_tgr.reload()
    vol_lotm.reload()
    vol_marine.reload()

    out_dir = VOL_TGR / "mini_mf" / "eval_vocos_v2_cfg0"
    out_dir.mkdir(parents=True, exist_ok=True)

    def norm_lufs(wav: np.ndarray) -> np.ndarray:
        meter = pyln.Meter(48000)
        l = meter.integrated_loudness(wav.astype(np.float64))
        if math.isfinite(l) and l > -60.0:
            wav = wav * (10.0 ** (max(-12.0, min(12.0, -20.0 - l)) / 20.0))
        mx = float(np.max(np.abs(wav)))
        if mx > 0.84:
            wav = wav * (0.84 / mx)
        return wav.astype(np.float32)

    vocos_v1 = Vocos48kCausal.from_pretrained(vocos_v1_dir, device="cuda").eval()
    vocos_v2 = Vocos48kV2.from_pretrained(vocos_v2_dir, device="cuda").eval()
    utmos = torch.hub.load("tarepan/SpeechMOS:v1.2.0", "utmos22_strong", trust_repo=True).to("cuda").eval()
    fe = AutoFeatureExtractor.from_pretrained("microsoft/wavlm-base-plus-sv")
    wavlm = WavLMForXVector.from_pretrained("microsoft/wavlm-base-plus-sv").to("cuda").eval()

    def score_wav(w48: np.ndarray, ref_emb: np.ndarray | None = None) -> dict:
        w16 = resample_poly(w48, 1, 3).astype(np.float32)
        with torch.no_grad():
            u = float(utmos(torch.from_numpy(w16).unsqueeze(0).to("cuda"), sr=16000).item())
            inp = fe(w16, sampling_rate=16000, return_tensors="pt").to("cuda")
            e = wavlm(**inp).embeddings[0].float().cpu().numpy()
            e = e / (np.linalg.norm(e) + 1e-12)
        res = {"utmos": round(u, 3)}
        if ref_emb is not None:
            res["wavlm_sim"] = round(float(np.dot(e, ref_emb)), 4)
        return res, e

    report: dict[str, Any] = {"vocoder_ab_roundtrip": {}, "tgr_generation": {}}

    # --- PART A: Ground-truth AudioVAE round-trip across EN (TGR), ZH (Wu Wen), JA (Marine)! ---
    rt_t = DotsTtsRuntime.from_pretrained(TEACHER_TGR, precision="bfloat16", optimize=False, max_generate_length=512)
    vae = rt_t.model.vocoder
    bv_inf = rt_t.model._get_vocoder_inference()

    val_clips = {}
    for lang, cache_path in [
        ("en_tgr", Path("/vol/mini_mf/latents_cache/val/shard_00.pt")),
        ("zh_lotm", Path("/vol/mini_mf/latents_cache_lotm/val/shard_00.pt")),
        ("ja_marine", Path("/vol/mini_mf/latents_cache_marine/val/shard_00.pt")),
    ]:
        items = torch.load(cache_path, map_location="cpu", weights_only=False)
        # Pick 8 clips >= 3s
        picks = [x for x in items if x["n_samples"] >= 48000 * 3][:8]
        metrics = {"gt": [], "bigvgan": [], "vocos_v1": [], "vocos_v2": []}
        for idx, rec in enumerate(picks):
            gt_w, _ = sf.read(rec["audio_path"], dtype="float32")
            if gt_w.ndim > 1:
                gt_w = gt_w.mean(axis=1)
            gt_w = norm_lufs(gt_w[: rec["n_samples"]])
            m_gt, emb_gt = score_wav(gt_w)
            metrics["gt"].append(m_gt["utmos"])

            m_q, logs_q = rec["latents_fp16"].float().chunk(2, dim=0)
            gen = torch.Generator().manual_seed(99 + idx)
            z = (m_q + torch.randn(m_q.shape, generator=gen) * torch.exp(logs_q)).transpose(0, 1).unsqueeze(0).to("cuda")
            with torch.no_grad():
                w_bv = norm_lufs(bv_inf.decode_latents(z).float().cpu().squeeze().numpy())
                w_v1 = norm_lufs(vocos_v1.decode_latents(z).float().cpu().squeeze().numpy())
                w_v2 = norm_lufs(vocos_v2.decode_latents(z).float().cpu().squeeze().numpy())
            for k, w in [("bigvgan", w_bv), ("vocos_v1", w_v1), ("vocos_v2", w_v2)]:
                sc, _ = score_wav(w, emb_gt)
                metrics[k].append(sc)
                if idx == 0:
                    sf.write(str(out_dir / f"rt_{lang}_{k}.wav"), w, 48000, subtype="PCM_16")
            if idx == 0:
                sf.write(str(out_dir / f"rt_{lang}_gt.wav"), gt_w, 48000, subtype="PCM_16")

        report["vocoder_ab_roundtrip"][lang] = {
            "gt_utmos": round(float(np.mean(metrics["gt"])), 3),
            "bigvgan": {
                "utmos": round(float(np.mean([x["utmos"] for x in metrics["bigvgan"]])), 3),
                "wavlm_sim": round(float(np.mean([x["wavlm_sim"] for x in metrics["bigvgan"]])), 4),
            },
            "vocos_v1": {
                "utmos": round(float(np.mean([x["utmos"] for x in metrics["vocos_v1"]])), 3),
                "wavlm_sim": round(float(np.mean([x["wavlm_sim"] for x in metrics["vocos_v1"]])), 4),
            },
            "vocos_v2": {
                "utmos": round(float(np.mean([x["utmos"] for x in metrics["vocos_v2"]])), 3),
                "wavlm_sim": round(float(np.mean([x["wavlm_sim"] for x in metrics["vocos_v2"]])), 4),
            },
        }
        print(f"[Roundtrip {lang:10s}] {report['vocoder_ab_roundtrip'][lang]}", flush=True)

    # --- PART B: End-to-end TGR generation: SOAR teacher vs dit_18l_cfg0 (4-step & 6-step, guidance=0.0!) ---
    anchor_wav = str(VOL_TGR / "dataset" / "anchors" / "master_anchor.wav")
    anchor_txt = (VOL_TGR / "dataset" / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()
    aw, _ = sf.read(anchor_wav, dtype="float32")
    _, anchor_emb = score_wav(norm_lufs(aw))

    # Teacher SOAR (10-step, CFG 1.05, seed 43 & 42)
    prep_t = rt_t._prepare_inputs(text=IB_TEXT, prompt_audio_path=anchor_wav, prompt_text=anchor_txt, template_name=None)
    for seed in (42, 43):
        seed_everything(seed)
        lat = torch.cat(
            [lp.float() for lp in rt_t.model._generate_latents_stream(prep_t, precision="bfloat16", ode_method="euler", num_steps=10, guidance_scale=1.05, speaker_scale=1.5)],
            dim=1,
        )
        with torch.no_grad():
            for vname, fn in [("bv", bv_inf.decode_latents), ("v1", vocos_v1.decode_latents), ("v2", vocos_v2.decode_latents)]:
                w = norm_lufs(fn(lat).float().cpu().squeeze().numpy())
                sf.write(str(out_dir / f"soar_nfe10_s{seed}__{vname}.wav"), w, 48000, subtype="PCM_16")
                sc, _ = score_wav(w, anchor_emb)
                report["tgr_generation"][f"soar_nfe10_s{seed}__{vname}"] = sc
                print(f"  soar_nfe10_s{seed}__{vname:2s} | {sc}", flush=True)
    del rt_t
    torch.cuda.empty_cache()

    # Pure 100% dt=0 CFG-distilled 18L DiT (native flow_matching, guidance_scale=0.0!)
    rt_s = DotsTtsRuntime.from_pretrained(cfg0_model_dir, precision="bfloat16", optimize=False, max_generate_length=512)
    bv_s = rt_s.model._get_vocoder_inference()
    for pkey, ptxt in [("ib", IB_TEXT), ("ri", RI_TEXT)]:
        prep_s = rt_s._prepare_inputs(text=ptxt, prompt_audio_path=anchor_wav, prompt_text=anchor_txt, template_name=None)
        for nfe in (4, 6):
            for seed in (42, 43):
                if pkey == "ri" and seed == 43:
                    continue
                seed_everything(seed)
                lat = torch.cat(
                    [lp.float() for lp in rt_s.model._generate_latents_stream(prep_s, precision="bfloat16", ode_method="euler", num_steps=nfe, guidance_scale=0.0, speaker_scale=1.5)],
                    dim=1,
                )
                with torch.no_grad():
                    for vname, fn in [("bv", bv_s.decode_latents), ("v2", vocos_v2.decode_latents)]:
                        tag = f"cfg0_{pkey}_nfe{nfe}_s{seed}__{vname}"
                        w = norm_lufs(fn(lat).float().cpu().squeeze().numpy())
                        sf.write(str(out_dir / f"{tag}.wav"), w, 48000, subtype="PCM_16")
                        sc, _ = score_wav(w, anchor_emb)
                        report["tgr_generation"][tag] = sc
                        print(f"  {tag:28s} | {sc}", flush=True)

    (out_dir / "eval_report.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    vol_tgr.commit()
    return report


@app.function(
    image=base_image,
    cpu=4,
    memory=8192,
    timeout=300,
    volumes={str(VOL_TGR): vol_tgr},
)
def bench_vocos_v2_cpu(vocos_v2_dir: str = "/vol/mini_mf/vocos_48k_v2_multi/best") -> dict:
    import numpy as np
    import torch

    sys.path.insert(0, "/opt/mini_mf")
    from vocos_48k_v2 import Vocos48kV2, self_test_streaming_equivalence

    vol_tgr.reload()
    torch.set_num_threads(4)
    torch.set_num_interop_threads(1)

    diff = self_test_streaming_equivalence()
    v2 = Vocos48kV2.from_pretrained(vocos_v2_dir, device="cpu").eval()
    params_m = round(sum(p.numel() for p in v2.parameters()) / 1e6, 2)

    st = v2.init_stream_state(batch_size=1, device=torch.device("cpu"))
    z_patch = torch.randn(1, 4, 128)
    for _ in range(5):
        _ = v2.stream_step(z_patch, st)
    times = []
    for _ in range(30):
        t0 = time.perf_counter()
        _ = v2.stream_step(z_patch, st)
        times.append((time.perf_counter() - t0) * 1000.0)
    med_ms = round(float(np.median(times)), 2)
    res = {
        "params_m": params_m,
        "streaming_max_diff": float(f"{diff:.2e}"),
        "cpu_4thread_ms_per_160ms_patch": med_ms,
        "vocos_v2_rtf_4thread_cpu": round(med_ms / 160.0, 4),
    }
    print("[VocosV2 CPU BENCH]", json.dumps(res, indent=2), flush=True)
    return res


@app.local_entrypoint()
def main(
    stage: str = "all",
    vocos_steps: int = 24000,
    dit_steps: int = 2000,
):
    out_local = SCRIPT_DIR / "out" / "mini_mf" / "vocos_v2_cfg0"
    out_local.mkdir(parents=True, exist_ok=True)

    if stage in ("cache-multilingual", "all"):
        print("=== Stage 1: Caching frozen AudioVAE latents for ZH (tts-lotm) & JA (tts-marine) ===", flush=True)
        lotm_train = list(_cache_dataset_shard.starmap([("lotm", "/vol_lotm/dataset/train_single.jsonl", "/vol_lotm", "train", i, 4) for i in range(4)]))
        lotm_val = _cache_dataset_shard.remote("lotm", "/vol_lotm/dataset/val.jsonl", "/vol_lotm", "val", 0, 1)
        marine_train = list(_cache_dataset_shard.starmap([("marine", "/vol_marine/dataset/train_single.jsonl", "/vol_marine", "train", i, 4) for i in range(4)]))
        marine_val = _cache_dataset_shard.remote("marine", "/vol_marine/dataset/val.jsonl", "/vol_marine", "val", 0, 1)
        c_sum = {"lotm_train": lotm_train, "lotm_val": lotm_val, "marine_train": marine_train, "marine_val": marine_val}
        (out_local / "cache_multilingual_summary.json").write_text(json.dumps(c_sum, indent=2))
        print("CACHE DONE:", json.dumps(c_sum, indent=2), flush=True)

    if stage in ("train-vocos-v2", "all"):
        print(f"=== Stage 2: Training Universal Multilingual Vocos48kV2 ({vocos_steps} steps, 4x H100) ===", flush=True)
        v_sum = train_vocos_v2.remote(max_steps=vocos_steps)
        (out_local / "vocos_v2_summary.json").write_text(json.dumps(v_sum, indent=2))
        print("VOCOS V2 DONE:", json.dumps(v_sum, indent=2), flush=True)

    if stage in ("train-dit-cfg0", "cfg0-and-eval", "all"):
        print(f"=== Stage 3: Training Pure 100% dt=0 CFG-Distilled 18L DiT ({dit_steps} steps, 4x H100) ===", flush=True)
        d_sum = train_dit_cfg0.remote(max_steps=dit_steps)
        (out_local / "dit_cfg0_summary.json").write_text(json.dumps(d_sum, indent=2))
        print("DIT CFG0 DONE:", json.dumps(d_sum, indent=2), flush=True)

    if stage in ("eval", "cfg0-and-eval", "all"):
        print("=== Stage 4: Evaluating Vocos48kV2 (EN/ZH/JA) + dit_18l_cfg0 + 4-thread CPU Bench ===", flush=True)
        q_call = eval_vocos_v2_and_cfg0.spawn()
        c_call = bench_vocos_v2_cpu.spawn()
        q_res = q_call.get()
        c_res = c_call.get()
        (out_local / "eval_report.json").write_text(json.dumps(q_res, indent=2))
        (out_local / "cpu_bench.json").write_text(json.dumps(c_res, indent=2))
        print("EVAL REPORT:", json.dumps(q_res, indent=2), flush=True)
        print("CPU BENCH:", json.dumps(c_res, indent=2), flush=True)
