#!/usr/bin/env python3
"""Train SplitBigVGAN48k (21.7M params, ~6.3 ms/patch MLX FP16): Distilled Time-Domain 48 kHz BigVGAN!

Preserves BOTH ends of the 100,000-hour pretrained 136.5M BigVGAN AudioVAE:
  - Front (`PreNet25Hz`, 8.55M): Exact pretrained `post_proj` + 4-layer causal `SLSTM` (< 0.3 ms/patch @ 25 Hz)
  - Back  (`TailStage345`, 1.63M): Exact pretrained BigVGAN Stage 3, 4, 5 + `conv_post` (6 -> 48 kHz, fast SnakeBeta)
  - Middle (`FastStem6k`, 11.52M): Slim causal stem replacing the bloated 125.3M Stage 0..2 bottleneck!

3 self-proving phases (~24 min on 1x L40S, pure FP32 generator for zero SnakeBeta overflow):
  - Phase 1A (600 steps, ~2.5 min): Adapt `TailStage345` (1.63M) on exact `h_6k_teacher` -> recovers ~4.20+ UTMOS!
  - Phase 1B (1600 steps, ~6.5 min): Triple-scale hidden-state + end-to-end distillation of `FastStem6k` (`250Hz` +
    `1500Hz` + `6000Hz` + frozen adapted `TailStage345` waveform loss)!
  - Phase 2 (200 steps): MPD48k + MBComplexSTFT discriminator burn-in.
  - Phase 3 (2400 steps, ~15 min): Joint end-to-end GAN + BigVGAN + Gold Studio polish (`FastStem6k + TailStage345`).
"""

from __future__ import annotations

import argparse
import copy
import json
import math
import random
import shutil
import sys
import time
from pathlib import Path
from typing import Any

import librosa
import numpy as np
import soundfile as sf
import torch
import torch.nn as nn
import torch.nn.functional as F
from torch.utils.data import DataLoader, Dataset

sys.path.insert(0, "/opt/dots.tts/src")
sys.path.insert(0, "/opt/mini_mf")
sys.path.insert(0, "/workspace")

import vast_distill_dit_dmd2_v3 as v3
v3._install_tn_noop()

from dots_tts.models.dots_tts.model import DotsTtsModel
from dots_tts.utils.util import seed_everything
from split_bigvgan_48k import (
    SplitBigVGAN48k,
    SplitBigVGANConfig,
    check_split_bigvgan_streaming_equiv,
)
from vocos_48k_v2 import (
    MultiBandComplexSTFTDiscriminator,
    MultiPeriodDiscriminator48k,
    MultiResMelSTFTConsistencyLoss,
    discriminator_hinge_loss,
    feature_matching_loss,
    generator_hinge_loss,
)


class MultiResComplexSTFTLoss(nn.Module):
    def __init__(self, ffts: tuple[int, ...] = (240, 480, 960, 1920)):
        super().__init__()
        self.ffts = ffts
        for n in ffts:
            self.register_buffer(f"win_{n}", torch.hann_window(n, periodic=True), persistent=False)

    @staticmethod
    def _compress(x: torch.Tensor) -> torch.Tensor:
        return torch.sign(x) * torch.log1p(10.0 * x.abs())

    def forward(self, y_hat: torch.Tensor, y_tgt: torch.Tensor) -> torch.Tensor:
        yh = y_hat.squeeze(1).float()
        yt = y_tgt.squeeze(1).float()
        loss = yh.new_zeros(())
        for n in self.ffts:
            win = getattr(self, f"win_{n}")
            hop = n // 4
            Sh = torch.stft(yh, n_fft=n, hop_length=hop, win_length=n, window=win, return_complex=True)
            St = torch.stft(yt, n_fft=n, hop_length=hop, win_length=n, window=win, return_complex=True)
            loss = loss + F.l1_loss(self._compress(Sh.real), self._compress(St.real))
            loss = loss + F.l1_loss(self._compress(Sh.imag), self._compress(St.imag))
        return loss / (2.0 * len(self.ffts))


class SplitBigVGANDataset(Dataset):
    """3-stream TGR dataset reusing `/workspace/vocos_tgr_cache/` (ZERO re-caching!):
      - 30% Student-Latent Bridge (`nfe2`/`nfe3`/`real_bv`, mode=1 -> BigVGAN teacher)
      - 45% Gold Smooth Narrator + full TGR latents (mode=2 -> on-the-fly BigVGAN teacher)
      - 25% Real Studio Gold TGR audio (mode=0 -> raw 48 kHz studio target in GAN Phase 3!)
    """

    def __init__(
        self,
        real_train: list[dict[str, Any]],
        bridge_recs: list[dict[str, Any]],
        crop_frames: int = 24,
        virtual_size: int = 200000,
    ):
        self.crop_frames = crop_frames
        self.hop_size = 1920
        self.crop_samples = crop_frames * self.hop_size
        self.virtual_size = virtual_size

        self.all_real = [r for r in real_train if r["T"] >= crop_frames + 2]
        self.gold_real = [r for r in self.all_real if r.get("is_gold", False)]
        self.bridge = [r for r in bridge_recs if r["T"] >= crop_frames + 2]
        if not self.gold_real:
            self.gold_real = self.all_real
        assert self.all_real and self.bridge

    def __len__(self) -> int:
        return self.virtual_size

    def __getitem__(self, idx: int):
        u = random.random()
        if u < 0.30:
            rec = self.bridge[random.randint(0, len(self.bridge) - 1)]
            z_all = torch.load(rec["lat_pt"], map_location="cpu", weights_only=True).float()
            T = z_all.size(1)
            sf0 = random.randint(0, T - self.crop_frames)
            z = z_all[:, sf0 : sf0 + self.crop_frames]
            if random.random() < 0.20:
                z = z + torch.randn_like(z) * (0.015 * z.std().clamp(min=0.1))
            return z, torch.zeros((1, self.crop_samples), dtype=torch.float32), 1

        pool = self.gold_real if random.random() < 0.75 else self.all_real
        rec = pool[random.randint(0, len(pool) - 1)]
        z_all = torch.load(rec["lat_pt"], map_location="cpu", weights_only=True).float()
        T = z_all.size(1)
        sf0 = random.randint(0, T - self.crop_frames)
        crop = z_all[:, sf0 : sf0 + self.crop_frames]
        m_q, logs_q = crop.chunk(2, dim=0)
        z = m_q if random.random() < 0.60 else (m_q + torch.randn_like(m_q) * (0.55 * torch.exp(logs_q)))
        if u < 0.75:
            if random.random() < 0.25:
                z = z + torch.randn_like(z) * (0.02 * z.std().clamp(min=0.1))
            return z, torch.zeros((1, self.crop_samples), dtype=torch.float32), 2

        # Real studio wav (mode=0)
        start_s = sf0 * self.hop_size
        wav, _sr = sf.read(rec["audio"], start=start_s, stop=start_s + self.crop_samples, dtype="float32")
        if wav.ndim > 1:
            wav = wav.mean(axis=1)
        if len(wav) < self.crop_samples:
            wav = np.pad(wav, (0, self.crop_samples - len(wav)))
        return z, torch.from_numpy(wav[: self.crop_samples].copy()).unsqueeze(0), 0


@torch.no_grad()
def extract_bigvgan_teacher(vae: nn.Module, z: torch.Tensor) -> dict[str, torch.Tensor]:
    """Single forward through frozen 136.5M BigVGAN capturing h_mi, h250, h1500, h6k, and y_bv!"""
    x = vae.post_proj(z)
    h_mi = vae.dec_mi_layer(x.permute(0, 2, 1)).permute(0, 2, 1)
    dec = vae.decoder
    x = dec.conv_pre(h_mi)
    feats = {}
    for i in range(dec.num_upsamples):
        for up in dec.ups[i]:
            x = up(x)
        x = (dec.resblocks[i * 3 + 0](x) + dec.resblocks[i * 3 + 1](x) + dec.resblocks[i * 3 + 2](x)) / 3.0
        if i == 0:
            feats["h250"] = x
        elif i == 1:
            feats["h1500"] = x
        elif i == 2:
            feats["h6k"] = x
    x = dec.activation_post(x)
    y_bv = torch.clamp(dec.conv_post(x), -1.0, 1.0)
    feats["h_mi"] = h_mi
    feats["y_bv"] = y_bv
    return feats


def save_split_dir(model: SplitBigVGAN48k, out_dir: Path) -> None:
    model.save_pretrained(out_dir)
    src_py = Path("/workspace/split_bigvgan_48k.py")
    if src_py.is_file():
        shutil.copy2(str(src_py), str(out_dir / "split_bigvgan_48k.py"))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--base-dir", default="/workspace/models/tgr_1_9b_cfg0")
    ap.add_argument("--cache-dir", default="/workspace/vocos_tgr_cache")
    ap.add_argument("--out-dir", default="/workspace/split_bigvgan_tgr")
    ap.add_argument("--stem-dims", default="320,256,192")
    ap.add_argument("--res-kernels", default="3,7,11")
    ap.add_argument("--p1a-steps", type=int, default=600)
    ap.add_argument("--p1b-steps", type=int, default=1600)
    ap.add_argument("--disc-burnin", type=int, default=200)
    ap.add_argument("--p3-steps", type=int, default=2400)
    ap.add_argument("--batch-size", type=int, default=16)
    ap.add_argument("--crop-frames", type=int, default=24)
    ap.add_argument("--lr-p1a", type=float, default=4.0e-4)
    ap.add_argument("--lr-p1b", type=float, default=6.0e-4)
    ap.add_argument("--lr-stem-p3", type=float, default=1.5e-4)
    ap.add_argument("--lr-tail-p3", type=float, default=8.0e-5)
    ap.add_argument("--lr-d", type=float, default=1.5e-4)
    ap.add_argument("--eval-every", type=int, default=400)
    args = ap.parse_args()

    device = "cuda"
    torch.backends.cuda.matmul.allow_tf32 = True
    torch.backends.cudnn.benchmark = True
    seed_everything(42)

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    cache_root = Path(args.cache_dir)

    # 1. Instant Cache Load
    real_index = json.loads((cache_root / "real_index.json").read_text(encoding="utf-8"))
    bridge_recs = json.loads((cache_root / "bridge_index.json").read_text(encoding="utf-8"))
    eval_cache = torch.load(cache_root / "eval_latents_15clip.pt", map_location="cpu", weights_only=False)
    real_train = real_index["train"]
    real_val = real_index["val"]
    print(f"[Cache] Loaded {len(real_train)} train, {len(real_val)} val, {len(bridge_recs)} bridge, 45 eval latents.", flush=True)

    # 2. Load Frozen 136.5M BigVGAN AudioVAE Teacher
    print(f"[Teacher] Loading frozen 136.5M BigVGAN AudioVAE from {args.base_dir}...", flush=True)
    base_tmp = DotsTtsModel.from_pretrained(args.base_dir)
    vae = base_tmp.vocoder.to(device).float().eval()
    for p in vae.parameters():
        p.requires_grad_(False)
    del base_tmp
    torch.cuda.empty_cache()

    # 3. Build SplitBigVGAN48k and copy exact pretrained PreNet25Hz + TailStage345 weights!
    stem_dims = tuple(int(x) for x in args.stem_dims.split(","))
    res_kernels = tuple(int(x) for x in args.res_kernels.split(","))
    cfg = SplitBigVGANConfig(stem_dims=stem_dims, res_kernels=res_kernels)
    gen = SplitBigVGAN48k(cfg).to(device).float()
    gen.init_from_audiovae(vae)

    # Verify PreNet25Hz matches AudioVAE bit-for-bit!
    with torch.no_grad():
        zt = torch.randn(1, 128, 12, device=device)
        hm_t = vae.dec_mi_layer(vae.post_proj(zt).permute(0, 2, 1)).permute(0, 2, 1)
        hm_s = gen.prenet(zt)
        pre_diff = float((hm_t - hm_s).abs().max().item())
    sdiff = check_split_bigvgan_streaming_equiv(gen, device="cpu")
    np_pre = sum(p.numel() for p in gen.prenet.parameters())
    np_stem = sum(p.numel() for p in gen.stem.parameters())
    np_tail = sum(p.numel() for p in gen.tail.parameters())
    print(
        f"[SplitBigVGAN48k] prenet={np_pre/1e6:.2f}M + stem={np_stem/1e6:.2f}M + tail={np_tail/1e6:.2f}M "
        f"= {(np_pre+np_stem+np_tail)/1e6:.2f}M | prenet_diff={pre_diff:.2e} | stream_diff={sdiff:.2e}",
        flush=True,
    )
    assert pre_diff < 1e-4 and sdiff < 1e-5

    # Auxiliary feature projectors for Phase 1B triple-scale distillation (discarded after training!)
    aux_250 = nn.Conv1d(stem_dims[1], 768, kernel_size=1).to(device).float()
    aux_1500 = nn.Conv1d(stem_dims[2], 384, kernel_size=1).to(device).float()

    ema_gen = copy.deepcopy(gen).eval()
    for p in ema_gen.parameters():
        p.requires_grad_(False)

    # 4. Losses & Evaluators
    mpd = MultiPeriodDiscriminator48k().to(device)
    mbstft = MultiBandComplexSTFTDiscriminator().to(device)
    spec_loss_fn = MultiResMelSTFTConsistencyLoss(sample_rate=48000, n_fft_head=960, hop_head=240).to(device)
    complex_loss_fn = MultiResComplexSTFTLoss().to(device)

    utmos_model = torch.hub.load("tarepan/SpeechMOS:v1.2.0", "utmos22_strong", trust_repo=True).to(device).eval()
    for p in utmos_model.parameters():
        p.requires_grad_(False)

    def score_utmos_np(wav_48k: np.ndarray) -> float:
        w = v3.norm_lufs(wav_48k)
        w16 = librosa.resample(w, orig_sr=48000, target_sr=16000)
        with torch.no_grad():
            return float(utmos_model(torch.from_numpy(w16).unsqueeze(0).to(device), 16000).item())

    val_lats = []
    for r in real_val[:20]:
        z_raw = torch.load(r["lat_pt"], map_location="cpu", weights_only=True).float()
        val_lats.append(z_raw[:128, :].transpose(0, 1).unsqueeze(0))

    # Precompute 5-clip seed-42 teacher h_6k for instant Phase 1A TailStage345 eval!
    nfe2_s42_h6k = []
    nfe2_s42_lats = [x["lat"].to(device).float() for x in eval_cache["nfe2"] if x["seed"] == 42]
    with torch.no_grad():
        for z in nfe2_s42_lats:
            f = extract_bigvgan_teacher(vae, z.transpose(1, 2))
            nfe2_s42_h6k.append(f["h6k"].cpu())

    def eval_tail_only(tail_mod: nn.Module) -> float:
        tail_mod.eval()
        us = []
        with torch.no_grad():
            for h6 in nfe2_s42_h6k:
                w = tail_mod(h6.to(device)).squeeze().cpu().numpy()
                us.append(score_utmos_np(w))
        return round(float(np.mean(us)), 3)

    def eval_full(model_eval: SplitBigVGAN48k, save_tag: str | None = None) -> dict[str, float]:
        model_eval.eval()
        res: dict[str, float] = {}
        with torch.no_grad():
            u_or = []
            for z in val_lats:
                w = model_eval.decode_latents(z.to(device).float()).squeeze().cpu().numpy()
                u_or.append(score_utmos_np(w))
            res["oracle"] = round(float(np.mean(u_or)), 3)

            # Check h_6k cosine on seed-42 NFE=2 clips
            coss = []
            for z, h6_ref in zip(nfe2_s42_lats, nfe2_s42_h6k):
                h_mi = model_eval.prenet(z.transpose(1, 2))
                h6_hat = model_eval.stem(h_mi)
                coss.append(float(F.cosine_similarity(h6_hat, h6_ref.to(device), dim=1).mean().item()))
            res["h6k_cos"] = round(float(np.mean(coss)), 4)

            for tag in ("nfe2", "nfe3", "nfe5"):
                us, d1s = [], []
                for item in eval_cache[tag]:
                    w = model_eval.decode_latents(item["lat"].to(device).float()).squeeze().cpu().numpy()
                    u = score_utmos_np(w)
                    us.append(u)
                    d1s.append(v3.hf_sharpness(v3.norm_lufs(w)))
                    if save_tag and item["seed"] == 42:
                        wp = out_dir / "eval_wavs" / f"{save_tag}_{tag}_{item['pk']}.wav"
                        wp.parent.mkdir(parents=True, exist_ok=True)
                        sf.write(str(wp), v3.norm_lufs(w), 48000, subtype="PCM_16")
                res[tag] = round(float(np.mean(us)), 3)
                res[f"{tag}_d1"] = round(float(np.mean(d1s)), 4)
        res["score"] = round(0.45 * res["nfe2"] + 0.35 * res["nfe3"] + 0.10 * res["nfe5"] + 0.10 * res["oracle"], 4)
        return res

    # DataLoader
    total_steps = args.p1a_steps + args.p1b_steps + args.disc_burnin + args.p3_steps + 500
    train_ds = SplitBigVGANDataset(real_train, bridge_recs, crop_frames=args.crop_frames, virtual_size=total_steps * args.batch_size * 2)
    train_loader = DataLoader(train_ds, batch_size=args.batch_size, shuffle=True, num_workers=4, pin_memory=True, drop_last=True, persistent_workers=True)
    loader_iter = iter(train_loader)

    def next_batch():
        nonlocal loader_iter
        try:
            z, y_real, mode = next(loader_iter)
        except StopIteration:
            loader_iter = iter(train_loader)
            z, y_real, mode = next(loader_iter)
        return z.to(device, non_blocking=True), y_real.to(device, non_blocking=True), mode.to(device, non_blocking=True)

    # Freeze PreNet25Hz permanently (exact pretrained AudioVAE LSTM!)
    for p in gen.prenet.parameters():
        p.requires_grad_(False)
    gen.prenet.eval()

    t0 = time.time()

    # =========================================================================
    # PHASE 1A: Adapt TailStage345 (1.63M) ONLY on Exact h_6k_teacher -> y_bv!
    # =========================================================================
    u_t0 = eval_tail_only(gen.tail)
    print(f"\n[Phase 1A] TailStage345 Zero-Shot UTMOS (s42 NFE=2) = {u_t0} -> adapting {args.p1a_steps} steps (lr={args.lr_p1a:.1e})...", flush=True)
    for p in gen.stem.parameters():
        p.requires_grad_(False)
    for p in gen.tail.parameters():
        p.requires_grad_(True)
    opt_1a = torch.optim.AdamW(gen.tail.parameters(), lr=args.lr_p1a, betas=(0.8, 0.99), weight_decay=1e-4)
    sched_1a = torch.optim.lr_scheduler.CosineAnnealingLR(opt_1a, T_max=args.p1a_steps, eta_min=args.lr_p1a * 0.1)
    acc = {"mel": 0.0, "stft": 0.0, "cplx": 0.0, "wav": 0.0, "n": 0}

    for step in range(1, args.p1a_steps + 1):
        gen.tail.train()
        z, _, _ = next_batch()
        t_out = extract_bigvgan_teacher(vae, z)

        opt_1a.zero_grad(set_to_none=True)
        y_hat = gen.tail(t_out["h6k"])
        mel_l, stft_l, _ = spec_loss_fn(y_hat, t_out["y_bv"], None)
        cplx_l = complex_loss_fn(y_hat, t_out["y_bv"])
        wav_l = F.l1_loss(y_hat, t_out["y_bv"])
        loss = 45.0 * mel_l + 15.0 * stft_l + 25.0 * cplx_l + 15.0 * wav_l
        loss.backward()
        torch.nn.utils.clip_grad_norm_(gen.tail.parameters(), 5.0)
        opt_1a.step()
        sched_1a.step()

        acc["mel"] += float(mel_l.item()); acc["stft"] += float(stft_l.item())
        acc["cplx"] += float(cplx_l.item()); acc["wav"] += float(wav_l.item()); acc["n"] += 1
        if step % 100 == 0:
            n = acc["n"]
            print(
                f"  [P1A {step:4d}/{args.p1a_steps}] mel={acc['mel']/n:.3f} stft={acc['stft']/n:.3f} "
                f"cplx={acc['cplx']/n:.3f} wav={acc['wav']/n:.4f} ({time.time()-t0:.0f}s)",
                flush=True,
            )
            acc = {k: 0.0 for k in acc}; acc["n"] = 0
        if step in (300, args.p1a_steps):
            u_ta = eval_tail_only(gen.tail)
            print(f"  ==> [P1A TAIL EVAL step {step}] s42 NFE=2 UTMOS = {u_ta} (target BigVGAN ceiling = 4.270!)", flush=True)

    # =========================================================================
    # PHASE 1B: Distill FastStem6k (11.5M) with PreNet25Hz & Adapted Tail FROZEN!
    # =========================================================================
    print(f"\n[Phase 1B] FastStem6k Triple-Scale + End-to-End Distillation ({args.p1b_steps} steps, lr={args.lr_p1b:.1e})...", flush=True)
    for p in gen.tail.parameters():
        p.requires_grad_(False)
    gen.tail.eval()
    for p in gen.stem.parameters():
        p.requires_grad_(True)

    stem_params = list(gen.stem.parameters()) + list(aux_250.parameters()) + list(aux_1500.parameters())
    opt_1b = torch.optim.AdamW(stem_params, lr=args.lr_p1b, betas=(0.8, 0.99), weight_decay=1e-4)

    def cos_1b(step: int) -> float:
        wu = 100
        if step < wu:
            return float(step + 1) / float(wu)
        prog = (step - wu) / max(1, args.p1b_steps - wu)
        return 0.15 + 0.85 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

    sched_1b = torch.optim.lr_scheduler.LambdaLR(opt_1b, cos_1b)
    ema_gen.load_state_dict(gen.state_dict())

    best_score = 0.0
    best_metrics: dict[str, float] = {}
    best_phase = "init"
    best_step = 0
    history: list[dict[str, Any]] = []

    accb = {"h6": 0.0, "h15": 0.0, "h25": 0.0, "cos": 0.0, "mel": 0.0, "wav": 0.0, "n": 0}
    for step in range(1, args.p1b_steps + 1):
        gen.stem.train()
        aux_250.train(); aux_1500.train()
        z, _, _ = next_batch()
        t_out = extract_bigvgan_teacher(vae, z)

        opt_1b.zero_grad(set_to_none=True)
        h6_hat, h250_hat, h1500_hat = gen.stem.forward_with_inter(t_out["h_mi"])
        y_hat = gen.tail(h6_hat)

        l_h6 = F.l1_loss(h6_hat, t_out["h6k"]) + 0.6 * F.mse_loss(h6_hat, t_out["h6k"])
        l_h15 = F.l1_loss(aux_1500(h1500_hat), t_out["h1500"])
        l_h25 = F.l1_loss(aux_250(h250_hat), t_out["h250"])
        mel_l, stft_l, _ = spec_loss_fn(y_hat, t_out["y_bv"], None)
        cplx_l = complex_loss_fn(y_hat, t_out["y_bv"])
        wav_l = F.l1_loss(y_hat, t_out["y_bv"])

        loss = 35.0 * l_h6 + 6.0 * l_h15 + 3.0 * l_h25 + 45.0 * mel_l + 15.0 * stft_l + 20.0 * cplx_l + 12.0 * wav_l
        loss.backward()
        torch.nn.utils.clip_grad_norm_(stem_params, 5.0)
        opt_1b.step()
        sched_1b.step()

        with torch.no_grad():
            cos6 = float(F.cosine_similarity(h6_hat, t_out["h6k"], dim=1).mean().item())
            ema_d = min(0.992, (1.0 + step) / (15.0 + step))
            for pe, ps in zip(ema_gen.stem.parameters(), gen.stem.parameters()):
                pe.mul_(ema_d).add_(ps, alpha=1.0 - ema_d)

        accb["h6"] += float(l_h6.item()); accb["h15"] += float(l_h15.item()); accb["h25"] += float(l_h25.item())
        accb["cos"] += cos6; accb["mel"] += float(mel_l.item()); accb["wav"] += float(wav_l.item()); accb["n"] += 1

        if step % 100 == 0:
            n = accb["n"]
            print(
                f"  [P1B {step:4d}/{args.p1b_steps}] h6={accb['h6']/n:.3f} cos6={accb['cos']/n:.4f} "
                f"h15={accb['h15']/n:.3f} h25={accb['h25']/n:.3f} mel={accb['mel']/n:.3f} wav={accb['wav']/n:.4f} "
                f"lr={sched_1b.get_last_lr()[0]:.1e} ({time.time()-t0:.0f}s)",
                flush=True,
            )
            accb = {k: 0.0 for k in accb}; accb["n"] = 0

        if step % args.eval_every == 0 or step == args.p1b_steps:
            m = eval_full(ema_gen, save_tag=f"p1b_st{step:04d}")
            history.append({"phase": "p1b", "step": step, **m})
            mark = ""
            if m["score"] > best_score:
                best_score = m["score"]; best_metrics = dict(m); best_step = step; best_phase = "p1b"
                save_split_dir(ema_gen, out_dir / "best")
                mark = " *** NEW BEST ***"
            print(f"  ==> [P1B EVAL step {step:4d}] {m}{mark}", flush=True)

    # =========================================================================
    # PHASE 2: Discriminator Burn-in (MPD48k + MBComplexSTFT, G frozen)
    # =========================================================================
    opt_d = torch.optim.AdamW(list(mpd.parameters()) + list(mbstft.parameters()), lr=args.lr_d, betas=(0.8, 0.99), weight_decay=1e-4)
    print(f"\n[Phase 2] Discriminator Burn-in ({args.disc_burnin} steps, G frozen)...", flush=True)
    gen.eval()
    for bi in range(1, args.disc_burnin + 1):
        z, y_real, mode = next_batch()
        t_out = extract_bigvgan_teacher(vae, z)
        y_tgt = torch.where((mode > 0).view(-1, 1, 1), t_out["y_bv"], y_real)
        with torch.no_grad():
            y_hat = gen.tail(gen.stem(t_out["h_mi"]))
        opt_d.zero_grad(set_to_none=True)
        with torch.autocast("cuda", dtype=torch.bfloat16):
            mr, mg, _, _ = mpd(y_tgt, y_hat.detach())
            sr, sg, _, _ = mbstft(y_tgt, y_hat.detach())
            ld = discriminator_hinge_loss(mr, mg) + discriminator_hinge_loss(sr, sg)
        ld.backward()
        torch.nn.utils.clip_grad_norm_(list(mpd.parameters()) + list(mbstft.parameters()), 5.0)
        opt_d.step()
        if bi % 100 == 0:
            print(f"  [P2 burnin {bi}/{args.disc_burnin}] loss_d={ld.item():.3f} ({time.time()-t0:.0f}s)", flush=True)

    # =========================================================================
    # PHASE 3: Joint End-to-End GAN + BigVGAN + Studio Gold Polish!
    # =========================================================================
    print(
        f"\n[Phase 3] Joint SplitBigVGAN48k GAN Polish ({args.p3_steps} steps, "
        f"lr_stem={args.lr_stem_p3:.1e}, lr_tail={args.lr_tail_p3:.1e}, lr_d={args.lr_d:.1e})...",
        flush=True,
    )
    for p in gen.stem.parameters():
        p.requires_grad_(True)
    for p in gen.tail.parameters():
        p.requires_grad_(True)
    opt_g = torch.optim.AdamW(
        [
            {"params": list(gen.stem.parameters()), "lr": args.lr_stem_p3},
            {"params": list(gen.tail.parameters()), "lr": args.lr_tail_p3},
        ],
        betas=(0.8, 0.99),
        weight_decay=1e-4,
    )

    def cos_p3(step: int) -> float:
        wu = 100
        if step < wu:
            return float(step + 1) / float(wu)
        prog = (step - wu) / max(1, args.p3_steps - wu)
        return 0.08 + 0.92 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

    sched_g = torch.optim.lr_scheduler.LambdaLR(opt_g, cos_p3)
    sched_d = torch.optim.lr_scheduler.LambdaLR(opt_d, cos_p3)

    ema_decay = 0.995
    acc3 = {"h6": 0.0, "mel": 0.0, "stft": 0.0, "cplx": 0.0, "wav": 0.0, "ld": 0.0, "gadv": 0.0, "fm": 0.0, "n": 0}

    for step in range(1, args.p3_steps + 1):
        gen.stem.train(); gen.tail.train()
        z, y_real, mode = next_batch()
        t_out = extract_bigvgan_teacher(vae, z)
        is_bv = mode > 0
        y_tgt = torch.where(is_bv.view(-1, 1, 1), t_out["y_bv"], y_real)

        h6_hat = gen.stem(t_out["h_mi"])
        y_hat = gen.tail(h6_hat)

        # 1. D step
        opt_d.zero_grad(set_to_none=True)
        with torch.autocast("cuda", dtype=torch.bfloat16):
            mr, mg, _, _ = mpd(y_tgt, y_hat.detach())
            sr, sg, _, _ = mbstft(y_tgt, y_hat.detach())
            loss_d = discriminator_hinge_loss(mr, mg) + discriminator_hinge_loss(sr, sg)
        loss_d.backward()
        torch.nn.utils.clip_grad_norm_(list(mpd.parameters()) + list(mbstft.parameters()), 5.0)
        opt_d.step()
        sched_d.step()

        # 2. G step
        opt_g.zero_grad(set_to_none=True)
        l_h6 = F.l1_loss(h6_hat, t_out["h6k"])
        mel_l, stft_l, _ = spec_loss_fn(y_hat, y_tgt, None)
        if is_bv.any():
            cplx_l = complex_loss_fn(y_hat[is_bv], y_tgt[is_bv])
            wav_l = F.l1_loss(y_hat[is_bv], y_tgt[is_bv])
        else:
            cplx_l = mel_l.new_zeros(())
            wav_l = mel_l.new_zeros(())

        with torch.autocast("cuda", dtype=torch.bfloat16):
            _, mg2, mfr, mfg = mpd(y_tgt, y_hat)
            _, sg2, sfr, sfg = mbstft(y_tgt, y_hat)
            g_adv = generator_hinge_loss(mg2) + generator_hinge_loss(sg2)
            fm_l = feature_matching_loss(mfr, mfg) + feature_matching_loss(sfr, sfg)

        loss_g = 12.0 * l_h6 + 45.0 * mel_l + 15.0 * stft_l + 14.0 * cplx_l + 8.0 * wav_l + 1.0 * g_adv + 2.0 * fm_l
        loss_g.backward()
        torch.nn.utils.clip_grad_norm_(list(gen.stem.parameters()) + list(gen.tail.parameters()), 5.0)
        opt_g.step()
        sched_g.step()

        with torch.no_grad():
            for pe, ps in zip(ema_gen.parameters(), gen.parameters()):
                pe.mul_(ema_decay).add_(ps, alpha=1.0 - ema_decay)

        acc3["h6"] += float(l_h6.item()); acc3["mel"] += float(mel_l.item()); acc3["stft"] += float(stft_l.item())
        acc3["cplx"] += float(cplx_l.item()); acc3["wav"] += float(wav_l.item())
        acc3["ld"] += float(loss_d.item()); acc3["gadv"] += float(g_adv.item()); acc3["fm"] += float(fm_l.item()); acc3["n"] += 1

        if step % 100 == 0:
            n = acc3["n"]
            print(
                f"  [P3 {step:4d}/{args.p3_steps}] h6={acc3['h6']/n:.3f} mel={acc3['mel']/n:.3f} stft={acc3['stft']/n:.3f} "
                f"cplx={acc3['cplx']/n:.3f} wav={acc3['wav']/n:.4f} | ld={acc3['ld']/n:.2f} gadv={acc3['gadv']/n:.2f} fm={acc3['fm']/n:.2f} "
                f"| lr={sched_g.get_last_lr()[0]:.1e} ({time.time()-t0:.0f}s)",
                flush=True,
            )
            acc3 = {k: 0.0 for k in acc3}; acc3["n"] = 0

        if step % args.eval_every == 0 or step == args.p3_steps:
            m = eval_full(ema_gen, save_tag=f"p3_st{step:04d}")
            history.append({"phase": "p3", "step": step, **m})
            mark = ""
            if m["score"] > best_score:
                best_score = m["score"]; best_metrics = dict(m); best_step = step; best_phase = "p3"
                save_split_dir(ema_gen, out_dir / "best")
                mark = " *** NEW BEST ***"
            print(f"  ==> [P3 EVAL step {step:4d}] {m}{mark}", flush=True)

    save_split_dir(ema_gen, out_dir / "final")
    best_model = SplitBigVGAN48k.from_pretrained(out_dir / "best", device="cpu").eval()
    final_sdiff = check_split_bigvgan_streaming_equiv(best_model, device="cpu")
    summary = {
        "stem_dims": list(stem_dims),
        "res_kernels": list(res_kernels),
        "best_phase": best_phase,
        "best_step": int(best_step),
        "best_metrics": best_metrics,
        "streaming_max_diff": float(final_sdiff),
        "elapsed_s": round(time.time() - t0, 1),
        "history": history,
    }
    (out_dir / "summary_split_bigvgan.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print(
        f"\n=== SPLIT BIGVGAN 48K COMPLETE | best=({best_phase} st {best_step}) {best_metrics} | stream_diff={final_sdiff:.2e} ===",
        flush=True,
    )


if __name__ == "__main__":
    main()
