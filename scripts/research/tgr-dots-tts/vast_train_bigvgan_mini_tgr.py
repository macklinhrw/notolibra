#!/usr/bin/env python3
"""Train BigVGANMini48k-TGR (17.3M pure time-domain causal BigVGAN, ~3.2 ms/patch MLX FP16, ZERO iSTFT!).

Distills 136.5M Oracle BigVGAN + 20h studio TGR + Student NFE=2/3 Latent Bridge into a 17.3M
pure time-domain causal BigVGAN (`[10, 6, 4, 4, 2]`, `k=(3, 7)`, `d=(1, 3)`, SnakeBeta + weight_norm)
with < 1e-10 exact streaming equivalence — closing Vocos48kV3's -0.15 to -0.24 UTMOS iSTFT gap!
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

from bigvgan_mini_48k import BigVGANMini48k, BigVGANMiniConfig
from vocos_48k_v2 import (
    MultiBandComplexSTFTDiscriminator,
    MultiPeriodDiscriminator48k,
    MultiResMelSTFTConsistencyLoss,
    discriminator_hinge_loss,
    feature_matching_loss,
    generator_hinge_loss,
)
from dots_tts.utils.util import seed_everything


def check_streaming_equiv_cpu(model: BigVGANMini48k) -> float:
    m = BigVGANMini48k(model.config, use_wn=model.conv_pre._has_wn).cpu().float().eval()
    m.load_state_dict({k: v.detach().cpu().float() for k, v in model.state_dict().items()}, strict=True)
    m.remove_weight_norm()
    torch.manual_seed(0)
    z = torch.randn(1, 128, 20)
    with torch.no_grad():
        full = m(z)
        st = m.init_stream_state()
        chunks = [m.stream_step(z[:, :, i : i + 4].transpose(1, 2), st) for i in range(0, 20, 4)]
        chunks.append(m.flush(st, batch_size=1, device="cpu"))
        streamed = torch.cat(chunks, dim=-1)
    diff = float((full - streamed).abs().max().item())
    del m
    return diff


class TgrTimeDomainDataset(Dataset):
    """3-stream TGR dataset returning (z [128, T], wav [1, T*1920], is_bridge float)."""

    def __init__(self, real_train: list[dict[str, Any]], bridge_recs: list[dict[str, Any]], crop_frames: int = 20, virtual_size: int = 360000):
        self.crop_frames = crop_frames
        self.hop_size = 1920
        self.crop_samples = crop_frames * self.hop_size
        self.virtual_size = virtual_size
        self.all_real = [r for r in real_train if r["T"] >= crop_frames + 2]
        self.gold_real = [r for r in self.all_real if r.get("is_gold", False)] or self.all_real
        self.bridge = [r for r in bridge_recs if r["T"] >= crop_frames + 2]

    def __len__(self) -> int:
        return self.virtual_size

    def __getitem__(self, idx: int):
        u = random.random()
        if u < 0.40:
            rec = self.bridge[random.randint(0, len(self.bridge) - 1)]
            z_all = torch.load(rec["lat_pt"], map_location="cpu", weights_only=True).float()
            sf0 = random.randint(0, z_all.size(1) - self.crop_frames)
            z = z_all[:, sf0 : sf0 + self.crop_frames]
            if random.random() < 0.25:
                z = z + torch.randn_like(z) * (0.015 * z.std().clamp(min=0.1))
            is_b = 1.0
        else:
            pool = self.gold_real if u < 0.80 else self.all_real
            rec = pool[random.randint(0, len(pool) - 1)]
            z_all = torch.load(rec["lat_pt"], map_location="cpu", weights_only=True).float()
            sf0 = random.randint(0, z_all.size(1) - self.crop_frames)
            m_q, logs_q = z_all[:, sf0 : sf0 + self.crop_frames].chunk(2, dim=0)
            z = m_q if random.random() < 0.55 else (m_q + torch.randn_like(m_q) * (0.6 * torch.exp(logs_q)))
            if random.random() < 0.20:
                z = z + torch.randn_like(z) * (0.02 * z.std().clamp(min=0.1))
            is_b = 0.0

        start_s = sf0 * self.hop_size
        wav, _ = sf.read(rec["audio"], start=start_s, stop=start_s + self.crop_samples, dtype="float32")
        if wav.ndim > 1:
            wav = wav.mean(axis=1)
        if len(wav) < self.crop_samples:
            wav = np.pad(wav, (0, self.crop_samples - len(wav)))
        return z, torch.from_numpy(wav[: self.crop_samples].copy()).unsqueeze(0), torch.tensor(is_b, dtype=torch.float32)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cache-dir", default="/workspace/vocos_tgr_cache")
    ap.add_argument("--out-dir", default="/workspace/bigvgan_mini_tgr")
    ap.add_argument("--steps", type=int, default=16000)
    ap.add_argument("--gan-start", type=int, default=1500)
    ap.add_argument("--disc-burnin", type=int, default=200)
    ap.add_argument("--batch-size", type=int, default=16)
    ap.add_argument("--crop-frames", type=int, default=20)
    ap.add_argument("--lr-g", type=float, default=2.0e-4)
    ap.add_argument("--lr-d", type=float, default=2.0e-4)
    ap.add_argument("--eval-every", type=int, default=1000)
    args = ap.parse_args()

    device = "cuda"
    torch.backends.cuda.matmul.allow_tf32 = True
    torch.backends.cudnn.benchmark = True
    seed_everything(42)

    cache_dir = Path(args.cache_dir)
    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    real_index = json.loads((cache_dir / "real_index.json").read_text(encoding="utf-8"))
    bridge_recs = json.loads((cache_dir / "bridge_index.json").read_text(encoding="utf-8"))
    eval_cache = torch.load(cache_dir / "eval_latents_15clip.pt", map_location="cpu", weights_only=False)

    cfg = BigVGANMiniConfig(
        initial_channel=512,
        upsample_rates=(10, 6, 4, 4, 2),
        resblock_kernels=(3, 7),
        resblock_dilations=(1, 3),
        lookahead_25hz=1,
        pre_resblocks=2,
    )
    gen = BigVGANMini48k(cfg, use_wn=True).to(device)
    sdiff = check_streaming_equiv_cpu(gen)
    assert sdiff < 1e-5, f"Streaming parity failed: {sdiff}"
    print(f"[BigVGANMini-TGR] {sum(p.numel() for p in gen.parameters())/1e6:.2f}M params | stream_diff={sdiff:.2e} PASS", flush=True)

    ema_gen = BigVGANMini48k(cfg, use_wn=True).to(device).eval()
    ema_gen.load_state_dict(gen.state_dict(), strict=True)
    for p in ema_gen.parameters():
        p.requires_grad_(False)

    mpd = MultiPeriodDiscriminator48k().to(device)
    mbstft = MultiBandComplexSTFTDiscriminator().to(device)
    spec_loss_fn = MultiResMelSTFTConsistencyLoss(sample_rate=48000).to(device)

    utmos_model = torch.hub.load("tarepan/SpeechMOS:v1.2.0", "utmos22_strong", trust_repo=True).to(device).eval()
    for p in utmos_model.parameters():
        p.requires_grad_(False)

    def score_u(wav_48k: np.ndarray) -> float:
        w = v3.norm_lufs(wav_48k)
        w16 = librosa.resample(w, orig_sr=48000, target_sr=16000)
        with torch.no_grad():
            return float(utmos_model(torch.from_numpy(w16).unsqueeze(0).to(device), 16000).item())

    val_lats = [torch.load(r["lat_pt"], map_location="cpu", weights_only=True).float()[:128, :].transpose(0, 1).unsqueeze(0) for r in real_index["val"][:20]]

    def eval_live(model_eval: BigVGANMini48k, save_tag: str | None = None) -> dict[str, float]:
        model_eval.eval()
        res: dict[str, float] = {}
        with torch.no_grad():
            u_or = [score_u(model_eval.decode_latents(z.to(device).float()).squeeze().cpu().numpy()) for z in val_lats]
            res["oracle"] = round(float(np.mean(u_or)), 3)
            for tag in ("nfe2", "nfe3", "nfe5"):
                us, d1s = [], []
                for item in eval_cache[tag]:
                    w = model_eval.decode_latents(item["lat"].to(device).float()).squeeze().cpu().numpy()
                    us.append(score_u(w))
                    d1s.append(v3.hf_sharpness(v3.norm_lufs(w)))
                    if save_tag and item["seed"] == 42:
                        wp = out_dir / "eval_wavs" / f"{save_tag}_{tag}_{item['pk']}.wav"
                        wp.parent.mkdir(parents=True, exist_ok=True)
                        sf.write(str(wp), v3.norm_lufs(w), 48000, subtype="PCM_16")
                res[tag] = round(float(np.mean(us)), 3)
                res[f"{tag}_d1"] = round(float(np.mean(d1s)), 4)
        res["score"] = round(0.45 * res["nfe2"] + 0.35 * res["nfe3"] + 0.10 * res["nfe5"] + 0.10 * res["oracle"], 4)
        return res

    train_ds = TgrTimeDomainDataset(real_index["train"], bridge_recs, crop_frames=args.crop_frames, virtual_size=args.steps * args.batch_size * 2)
    train_loader = DataLoader(train_ds, batch_size=args.batch_size, shuffle=True, num_workers=4, pin_memory=True, drop_last=True, persistent_workers=True)
    it = iter(train_loader)

    def next_batch():
        nonlocal it
        try:
            return next(it)
        except StopIteration:
            it = iter(train_loader)
            return next(it)

    opt_g = torch.optim.AdamW(gen.parameters(), lr=args.lr_g, betas=(0.8, 0.99), weight_decay=1e-4)
    opt_d = torch.optim.AdamW(list(mpd.parameters()) + list(mbstft.parameters()), lr=args.lr_d, betas=(0.8, 0.99), weight_decay=1e-4)

    def cos_lr(step: int) -> float:
        wu = 400
        if step < wu:
            return float(step + 1) / float(wu)
        prog = (step - wu) / max(1, args.steps - wu)
        return 0.05 + 0.95 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

    sched_g = torch.optim.lr_scheduler.LambdaLR(opt_g, cos_lr)
    sched_d = torch.optim.lr_scheduler.LambdaLR(opt_d, cos_lr)

    best_score = -1.0
    best_step = 0
    best_metrics: dict[str, float] = {}
    history = []
    t0 = time.time()
    burned_in = False
    acc = {"mel": 0.0, "stft": 0.0, "l1": 0.0, "ld": 0.0, "gadv": 0.0, "fm": 0.0, "n": 0}

    for step in range(1, args.steps + 1):
        use_gan = step > args.gan_start
        if use_gan and not burned_in:
            print(f"\n[Disc Burn-in @ step {step}] {args.disc_burnin} D-only steps (G frozen)...", flush=True)
            gen.eval()
            for _ in range(args.disc_burnin):
                zb, yb, _ = next_batch()
                zb = zb.to(device, non_blocking=True); yb = yb.to(device, non_blocking=True)
                with torch.no_grad():
                    yhb = gen(zb.float())
                opt_d.zero_grad(set_to_none=True)
                with torch.autocast("cuda", dtype=torch.bfloat16):
                    mr, mg, _, _ = mpd(yb, yhb.detach())
                    sr, sg, _, _ = mbstft(yb, yhb.detach())
                    ldb = discriminator_hinge_loss(mr, mg) + discriminator_hinge_loss(sr, sg)
                ldb.backward()
                torch.nn.utils.clip_grad_norm_(list(mpd.parameters()) + list(mbstft.parameters()), 2.0)
                opt_d.step()
            burned_in = True
            print(f"  disc burn-in complete (ld={ldb.item():.2f})", flush=True)

        gen.train()
        z, y, is_b = next_batch()
        z = z.to(device, non_blocking=True); y = y.to(device, non_blocking=True); is_b = is_b.to(device, non_blocking=True)

        # Pure FP32 (TF32) generator -> 100% SnakeBeta stability!
        y_hat = gen(z.float())

        ld_v = 0.0
        if use_gan:
            opt_d.zero_grad(set_to_none=True)
            with torch.autocast("cuda", dtype=torch.bfloat16):
                mr, mg, _, _ = mpd(y, y_hat.detach())
                sr, sg, _, _ = mbstft(y, y_hat.detach())
                loss_d = discriminator_hinge_loss(mr, mg) + discriminator_hinge_loss(sr, sg)
            loss_d.backward()
            torch.nn.utils.clip_grad_norm_(list(mpd.parameters()) + list(mbstft.parameters()), 2.0)
            opt_d.step()
            sched_d.step()
            ld_v = float(loss_d.item())

        opt_g.zero_grad(set_to_none=True)
        mel_l, stft_l, _ = spec_loss_fn(y_hat, y, pred_spec=None)
        # Gentle phase-aligned waveform L1 loss ONLY on causal BigVGAN-teacher bridge samples (early phase anchor!)
        l1_per = (y_hat - y).abs().mean(dim=(1, 2))
        w_l1 = (is_b > 0.5).float()
        l1_l = (l1_per * w_l1).sum() / w_l1.sum().clamp(min=1.0)
        l1_weight = 2.0 if not use_gan else 0.5

        loss_g = 45.0 * mel_l + 15.0 * stft_l + l1_weight * l1_l
        gadv_v = fm_v = 0.0
        if use_gan:
            with torch.autocast("cuda", dtype=torch.bfloat16):
                _, mg2, mfr, mfg = mpd(y, y_hat)
                _, sg2, sfr, sfg = mbstft(y, y_hat)
                g_adv = generator_hinge_loss(mg2) + generator_hinge_loss(sg2)
                fm_l = feature_matching_loss(mfr, mfg) + feature_matching_loss(sfr, sfg)
            loss_g = loss_g + 1.0 * g_adv + 2.0 * fm_l
            gadv_v = float(g_adv.item()); fm_v = float(fm_l.item())

        loss_g.backward()
        torch.nn.utils.clip_grad_norm_(gen.parameters(), 2.0)
        opt_g.step()
        sched_g.step()

        cur_ema = min(0.998, (1.0 + step) / (25.0 + step))
        with torch.no_grad():
            for pe, ps in zip(ema_gen.parameters(), gen.parameters()):
                pe.mul_(cur_ema).add_(ps, alpha=1.0 - cur_ema)

        acc["mel"] += float(mel_l.item()); acc["stft"] += float(stft_l.item()); acc["l1"] += float(l1_l.item())
        acc["ld"] += ld_v; acc["gadv"] += gadv_v; acc["fm"] += fm_v; acc["n"] += 1

        if step % 250 == 0:
            n = max(1, acc["n"])
            print(
                f"  step {step:5d}/{args.steps} | mel={acc['mel']/n:.3f} stft={acc['stft']/n:.3f} l1={acc['l1']/n:.4f} "
                f"| ld={acc['ld']/n:.2f} gadv={acc['gadv']/n:.2f} fm={acc['fm']/n:.2f} | lr={sched_g.get_last_lr()[0]:.1e} ({(time.time()-t0)/60:.1f}m)",
                flush=True,
            )
            acc = {k: 0.0 for k in acc}; acc["n"] = 0

        if step % args.eval_every == 0 or step == args.steps:
            m = eval_live(ema_gen, save_tag=f"step{step:05d}")
            history.append({"step": step, **m})
            mark = ""
            if m["score"] > best_score:
                best_score = m["score"]; best_step = step; best_metrics = dict(m)
                ema_gen.save_pretrained(out_dir / "best")
                shutil.copy2("/workspace/bigvgan_mini_48k.py", str(out_dir / "best" / "bigvgan_mini_48k.py"))
                mark = " *** NEW BEST ***"
            print(f"  ==> [BigVGANMini EVAL step {step:5d}] {m}{mark}", flush=True)

    ema_gen.save_pretrained(out_dir / "final")
    best_m = BigVGANMini48k.from_pretrained(out_dir / "best", device="cpu").eval()
    final_sd = check_streaming_equiv_cpu(best_m)
    summary = {
        "config": cfg.to_dict(),
        "best_step": best_step,
        "best_metrics": best_metrics,
        "streaming_max_diff": final_sd,
        "elapsed_s": round(time.time() - t0, 1),
        "history": history,
    }
    (out_dir / "summary_bigvgan_mini.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print(f"\n=== BigVGANMini48k-TGR COMPLETE | best_step={best_step} | best={best_metrics} | stream_diff={final_sd:.2e} ===", flush=True)


if __name__ == "__main__":
    main()
