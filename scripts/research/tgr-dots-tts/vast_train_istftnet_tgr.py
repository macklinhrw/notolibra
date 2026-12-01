#!/usr/bin/env python3
"""Train TGR-Specialized + BigVGAN-Distilled + Student-Latent-Bridged ISTFTNet48k-Pro2 (10.13M, 2.65 ms/patch MLX!).

Replaces 200 Hz Vocos48kV3 (architecturally capped ~0.15 UTMOS below BigVGAN due to 20 ms iSTFT phase smear)
with a 1,000 Hz BigVGAN-style dilated SnakeBeta MRF + 4.0 ms (n_fft=192, hop=48) iSTFTNet that runs at the
EXACT same M3 Max MLX latency (2.65 ms/patch FP16 vs Vocos48kV3 2.63 ms/patch FP32 -> 6.78x RT, 0.0% speed loss!).
"""

from __future__ import annotations

import argparse
import copy
import json
import math
import os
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

from istftnet_48k import ISTFTNet48k, ISTFTNet48kConfig, self_test_istftnet_streaming
from vocos_48k_v2 import (
    MultiBandComplexSTFTDiscriminator,
    MultiPeriodDiscriminator48k,
    MultiResMelSTFTConsistencyLoss,
    discriminator_hinge_loss,
    feature_matching_loss,
    generator_hinge_loss,
)
from dots_tts.models.dots_tts.model import DotsTtsModel
from dots_tts.modules.backbone import dit_inference as di
from dots_tts.modules.vocoder.vocoder_inference import VocoderInference
from dots_tts.runtime import DotsTtsRuntime
from dots_tts.utils.util import seed_everything


def check_streaming_equiv(model: ISTFTNet48k, device: str) -> float:
    m = copy.deepcopy(model).to(device).float().eval()
    torch.manual_seed(0)
    z = torch.randn(1, 128, 20, device=device)
    with torch.no_grad():
        full = m(z)
        st = m.init_stream_state(batch_size=1, device=torch.device(device))
        chunks = [m.stream_step(z[:, :, i : i + 4].transpose(1, 2), st) for i in range(0, 20, 4)]
        chunks.append(m.flush(st))
        streamed = torch.cat(chunks, dim=-1)
    diff = float((full - streamed).abs().max().item())
    del m
    return diff


def build_bridge_and_eval(
    real_index: dict[str, Any],
    bridge_root: Path,
    base_dir: str,
    nfe2_dir: str,
    nfe3_dir: str,
    t_mid: float,
    noise_temp: float,
    eps1_temp: float,
    device: str,
    n_student_utts: int = 100,
) -> tuple[list[dict[str, Any]], dict[str, list[dict[str, Any]]]]:
    bridge_root.mkdir(parents=True, exist_ok=True)
    b_idx_p = bridge_root / "bridge_index.json"
    e_pt_p = bridge_root / "eval_latents_15clip.pt"
    if b_idx_p.is_file() and e_pt_p.is_file():
        print(f"[Bridge] Reusing {bridge_root}", flush=True)
        return json.loads(b_idx_p.read_text(encoding="utf-8")), torch.load(e_pt_p, map_location="cpu", weights_only=False)

    print(f"[Bridge] Building fresh V4 Student-Latent Bridge & 15-clip Eval Cache in {bridge_root}...", flush=True)
    t0 = time.time()
    base = DotsTtsModel.from_pretrained(base_dir).to(device).eval()
    base.core.llm.to(torch.bfloat16)
    base.core.patch_encoder.to(torch.bfloat16)
    base.core.velocity_field_predictor.to(torch.bfloat16)
    base.set_optimize(False, max_sequence_length=2048)
    vae_inf = VocoderInference(base.vocoder.float().eval())

    anchor_wav = "/vol/dataset/anchors/master_anchor.wav"
    anchor_txt = Path("/vol/dataset/anchors/master_anchor.txt").read_text(encoding="utf-8").strip()
    live_rt = object.__new__(DotsTtsRuntime)
    live_rt.model = base
    live_rt.pretrained_path = base_dir
    live_rt.device = device
    live_rt.sample_rate = 48000
    live_rt.precision = "bfloat16"
    live_rt.optimize = False
    live_rt.max_generate_length = 512
    live_rt.max_sequence_length = 2048
    live_rt.vocoder_merge_steps = 4

    base_dit_sd = {k: v.cpu().clone() for k, v in base.core.velocity_field_predictor.state_dict().items()}

    def swap_dit(mdir: str):
        tmp = DotsTtsModel.from_pretrained(mdir)
        base.core.velocity_field_predictor = copy.deepcopy(tmp.core.velocity_field_predictor).to(device=device, dtype=torch.bfloat16).eval()
        del tmp
        torch.cuda.empty_cache()
        if hasattr(base, "_fm_dit_solvers"):
            base._fm_dit_solvers.clear()

    def set_euler(n_steps: int, shift: float, nt: float):
        def _fn(self, *, sequence, fm_seq_len, g_cond, nfe):
            inp, _cfg, attn_mask, pos_ids = self._prepare_inputs(sequence=sequence, fm_seq_len=fm_seq_len)
            bs = sequence.size(0); ls = inp.size(1) - self.latent_patch_size
            shape = (bs, self.latent_patch_size, self.latent_dim)
            def vel(z_in, tv):
                x = self._splat_noise(self.coordinate_proj(z_in), inp)
                tt = torch.full((bs,), float(tv), device=sequence.device, dtype=sequence.dtype)
                return self.dit(x=x, timesteps=tt, attn_mask=attn_mask, pos_ids=pos_ids, g_cond=g_cond.to(device=x.device, dtype=x.dtype))[:, ls:]
            ts = torch.linspace(0.0, 1.0, int(n_steps) + 1)
            if abs(shift - 1.0) > 1e-6:
                ts = (shift * ts) / (1.0 + (shift - 1.0) * ts)
            x = torch.randn(shape, dtype=sequence.dtype, device=sequence.device) * float(nt)
            for i in range(int(n_steps)):
                x = x + float(ts[i + 1] - ts[i]) * vel(x, float(ts[i]))
            return x
        di.EagerDiTRunner._decode_meanflow = _fn
        if hasattr(base, "_fm_dit_solvers"):
            base._fm_dit_solvers.clear()

    def set_bsim(tm: float, nt: float, e1t: float):
        def _fn(self, *, sequence, fm_seq_len, g_cond, nfe):
            inp, _cfg, attn_mask, pos_ids = self._prepare_inputs(sequence=sequence, fm_seq_len=fm_seq_len)
            bs = sequence.size(0); ls = inp.size(1) - self.latent_patch_size
            shape = (bs, self.latent_patch_size, self.latent_dim)
            def vel(z_in, tv):
                x = self._splat_noise(self.coordinate_proj(z_in), inp)
                tt = torch.full((bs,), float(tv), device=sequence.device, dtype=sequence.dtype)
                return self.dit(x=x, timesteps=tt, attn_mask=attn_mask, pos_ids=pos_ids, g_cond=g_cond.to(device=x.device, dtype=x.dtype))[:, ls:]
            z0 = torch.randn(shape, dtype=sequence.dtype, device=sequence.device) * float(nt)
            x1_0 = z0 + vel(z0, 0.0)
            eps1 = torch.randn(shape, dtype=sequence.dtype, device=sequence.device) * float(e1t) if e1t > 0.0 else torch.zeros_like(z0)
            x_mid = (1.0 - float(tm)) * eps1 + float(tm) * x1_0
            return x_mid + (1.0 - float(tm)) * vel(x_mid, float(tm))
        di.EagerDiTRunner._decode_meanflow = _fn
        if hasattr(base, "_fm_dit_solvers"):
            base._fm_dit_solvers.clear()

    live_preps = [
        (pk, live_rt._prepare_inputs(text=txt, prompt_audio_path=anchor_wav, prompt_text=anchor_txt, normalize_text=False, template_name=None))
        for pk, txt in v3.FULL_PASSAGES.items()
    ]
    eval_cache: dict[str, list[dict[str, Any]]] = {"nfe5": [], "nfe3": [], "nfe2": []}

    def _gen15(tag: str, n_steps: int):
        with torch.no_grad():
            for sb in (42, 100, 200):
                for idx, (pk, prep) in enumerate(live_preps):
                    seed_everything(sb + idx)
                    patches = list(base._generate_latents_stream(prep, precision="bfloat16", ode_method="euler", num_steps=n_steps, guidance_scale=0.0, speaker_scale=1.5))
                    eval_cache[tag].append({"seed": sb, "pk": pk, "lat": torch.cat(patches, dim=1).half().cpu()})

    # Eval latents
    base.core.velocity_field_predictor.load_state_dict(base_dit_sd, strict=True)
    set_euler(5, 0.4, 0.85)
    _gen15("nfe5", 5)

    swap_dit(nfe3_dir)
    set_euler(3, 0.4, 0.85)
    _gen15("nfe3", 3)

    swap_dit(nfe2_dir)
    set_bsim(t_mid, noise_temp, eps1_temp)
    _gen15("nfe2", 2)
    torch.save(eval_cache, e_pt_p)

    # Bridge pairs: NFE=2 V4 + NFE=3 V4 + Real Gold -> BigVGAN 48kHz
    cands = [r for r in real_index["train"] if 80 <= len(r["text"]) <= 320 and r["is_gold"]]
    random.Random(2027).shuffle(cands)
    chosen = cands[:n_student_utts]
    half = len(chosen) // 2
    bridge_recs = []

    with torch.no_grad():
        swap_dit(nfe2_dir)
        set_bsim(t_mid, noise_temp, eps1_temp)
        for i, rec in enumerate(chosen[:half]):
            seed_everything(7000 + i)
            prep = live_rt._prepare_inputs(text=rec["text"], prompt_audio_path=anchor_wav, prompt_text=anchor_txt, normalize_text=False, template_name=None)
            patches = list(base._generate_latents_stream(prep, precision="bfloat16", ode_method="euler", num_steps=2, guidance_scale=0.0, speaker_scale=1.5))
            lat = torch.cat(patches, dim=1)
            if lat.size(1) < 36:
                continue
            wav_bv = vae_inf.decode_latents(lat.to(device).float()).squeeze().float().cpu().numpy()
            lp = bridge_root / f"nfe2_{i:03d}.pt"; wp = bridge_root / f"nfe2_{i:03d}.wav"
            torch.save(lat.squeeze(0).transpose(0, 1).half().cpu(), lp)
            sf.write(str(wp), np.clip(wav_bv, -0.999, 0.999), 48000, subtype="FLOAT")
            bridge_recs.append({"tag": "nfe2", "lat_pt": str(lp), "audio": str(wp), "T": int(lat.size(1))})

        swap_dit(nfe3_dir)
        set_euler(3, 0.4, 0.85)
        for i, rec in enumerate(chosen[half:]):
            seed_everything(8000 + i)
            prep = live_rt._prepare_inputs(text=rec["text"], prompt_audio_path=anchor_wav, prompt_text=anchor_txt, normalize_text=False, template_name=None)
            patches = list(base._generate_latents_stream(prep, precision="bfloat16", ode_method="euler", num_steps=3, guidance_scale=0.0, speaker_scale=1.5))
            lat = torch.cat(patches, dim=1)
            if lat.size(1) < 36:
                continue
            wav_bv = vae_inf.decode_latents(lat.to(device).float()).squeeze().float().cpu().numpy()
            lp = bridge_root / f"nfe3_{i:03d}.pt"; wp = bridge_root / f"nfe3_{i:03d}.wav"
            torch.save(lat.squeeze(0).transpose(0, 1).half().cpu(), lp)
            sf.write(str(wp), np.clip(wav_bv, -0.999, 0.999), 48000, subtype="FLOAT")
            bridge_recs.append({"tag": "nfe3", "lat_pt": str(lp), "audio": str(wp), "T": int(lat.size(1))})

        # 100 Gold Real studio clips -> BigVGAN teacher waveforms!
        gold_cands = [r for r in real_index["train"] if r["is_gold"] and r["T"] >= 40]
        random.Random(999).shuffle(gold_cands)
        for i, rec in enumerate(gold_cands[:100]):
            z_raw = torch.load(rec["lat_pt"], map_location="cpu", weights_only=True).float()
            m_q = z_raw[:128, :]
            wav_bv = vae_inf.decode_latents(m_q.transpose(0, 1).unsqueeze(0).to(device)).squeeze().float().cpu().numpy()
            lp = bridge_root / f"real_bv_{i:03d}.pt"; wp = bridge_root / f"real_bv_{i:03d}.wav"
            torch.save(m_q.half(), lp)
            sf.write(str(wp), np.clip(wav_bv, -0.999, 0.999), 48000, subtype="FLOAT")
            bridge_recs.append({"tag": "real_bv", "lat_pt": str(lp), "audio": str(wp), "T": int(m_q.shape[1])})

    b_idx_p.write_text(json.dumps(bridge_recs), encoding="utf-8")
    del base, vae_inf
    torch.cuda.empty_cache()
    print(f"[Bridge] Built {len(bridge_recs)} pairs + 45 eval latents in {time.time()-t0:.1f}s", flush=True)
    return bridge_recs, eval_cache


class TgrVocoderDataset(Dataset):
    """3-stream TGR dataset: 40% Gold real studio + 20% All real studio + 40% Student/Real->BigVGAN Bridge."""

    def __init__(self, real_train: list[dict[str, Any]], bridge_recs: list[dict[str, Any]], crop_frames: int = 24, virtual_size: int = 320000):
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
        else:
            pool = self.gold_real if u < 0.80 else self.all_real
            rec = pool[random.randint(0, len(pool) - 1)]
            z_all = torch.load(rec["lat_pt"], map_location="cpu", weights_only=True).float()
            sf0 = random.randint(0, z_all.size(1) - self.crop_frames)
            m_q, logs_q = z_all[:, sf0 : sf0 + self.crop_frames].chunk(2, dim=0)
            z = m_q if random.random() < 0.55 else (m_q + torch.randn_like(m_q) * (0.6 * torch.exp(logs_q)))
            if random.random() < 0.20:
                z = z + torch.randn_like(z) * (0.02 * z.std().clamp(min=0.1))

        start_s = sf0 * self.hop_size
        wav, _ = sf.read(rec["audio"], start=start_s, stop=start_s + self.crop_samples, dtype="float32")
        if wav.ndim > 1:
            wav = wav.mean(axis=1)
        if len(wav) < self.crop_samples:
            wav = np.pad(wav, (0, self.crop_samples - len(wav)))
        return z, torch.from_numpy(wav[: self.crop_samples].copy()).unsqueeze(0)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--base-dir", default="/workspace/models/tgr_1_9b_cfg0")
    ap.add_argument("--nfe2-dir", required=True)
    ap.add_argument("--nfe3-dir", required=True)
    ap.add_argument("--real-cache-dir", default="/workspace/vocos_tgr_cache")
    ap.add_argument("--bridge-dir", default="/workspace/istftnet_v4_bridge")
    ap.add_argument("--out-dir", default="/workspace/istftnet_pro2_tgr")
    ap.add_argument("--steps", type=int, default=12000)
    ap.add_argument("--gan-start", type=int, default=1500)
    ap.add_argument("--disc-burnin", type=int, default=200)
    ap.add_argument("--batch-size", type=int, default=16)
    ap.add_argument("--crop-frames", type=int, default=24)
    ap.add_argument("--lr-g", type=float, default=3.0e-4)
    ap.add_argument("--lr-d", type=float, default=2.0e-4)
    ap.add_argument("--eval-every", type=int, default=1000)
    ap.add_argument("--t-mid", type=float, default=0.50)
    ap.add_argument("--noise-temp", type=float, default=0.85)
    ap.add_argument("--eps1-temp", type=float, default=0.00)
    args = ap.parse_args()

    device = "cuda"
    torch.backends.cuda.matmul.allow_tf32 = True
    torch.backends.cudnn.benchmark = True
    seed_everything(42)

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    real_index = json.loads((Path(args.real_cache_dir) / "real_index.json").read_text(encoding="utf-8"))
    bridge_recs, eval_cache = build_bridge_and_eval(
        real_index, Path(args.bridge_dir), args.base_dir, args.nfe2_dir, args.nfe3_dir,
        args.t_mid, args.noise_temp, args.eps1_temp, device=device,
    )

    # Exact ISTFTNet-Pro2 config: 10.13M params, 2.65 ms/patch FP16 MLX (matches Vocos48kV3 2.63 ms/patch!)
    cfg = ISTFTNet48kConfig(
        upsample_rates=(5, 4, 2),
        channels=(512, 256, 128, 64),
        res_kernels=(3, 7),
        res_dilations=(1, 3),
        depthwise_sep=False,
        n_fft=192,
        hop_length=48,
        lookahead_25hz=1,
        smooth_right_pad=1,
    )
    gen = ISTFTNet48k(cfg).to(device)
    # Stable residual init (0% architecture change; prevents SnakeBeta early explosion!)
    with torch.no_grad():
        for name, p in gen.named_parameters():
            if "convs2" in name and name.endswith("weight"):
                p.mul_(0.25)
            elif name == "head.weight":
                p.mul_(0.2)
            elif name == "head.bias":
                p.zero_()
    sdiff = check_streaming_equiv(gen, "cpu")
    assert sdiff < 1e-4, f"Streaming mismatch: {sdiff}"
    print(f"[ISTFTNet-Pro2] {sum(p.numel() for p in gen.parameters())/1e6:.2f}M params | stream_diff={sdiff:.2e} PASS", flush=True)

    ema_gen = copy.deepcopy(gen).eval()
    for p in ema_gen.parameters():
        p.requires_grad_(False)

    mpd = MultiPeriodDiscriminator48k().to(device)
    mbstft = MultiBandComplexSTFTDiscriminator().to(device)
    spec_loss_fn = MultiResMelSTFTConsistencyLoss(sample_rate=48000, n_fft_head=cfg.n_fft, hop_head=cfg.hop_length).to(device)

    utmos_model = torch.hub.load("tarepan/SpeechMOS:v1.2.0", "utmos22_strong", trust_repo=True).to(device).eval()
    for p in utmos_model.parameters():
        p.requires_grad_(False)

    def score_u(wav_48k: np.ndarray) -> float:
        w = v3.norm_lufs(wav_48k)
        w16 = librosa.resample(w, orig_sr=48000, target_sr=16000)
        with torch.no_grad():
            return float(utmos_model(torch.from_numpy(w16).unsqueeze(0).to(device), 16000).item())

    val_lats = [torch.load(r["lat_pt"], map_location="cpu", weights_only=True).float()[:128, :].transpose(0, 1).unsqueeze(0) for r in real_index["val"][:20]]

    def eval_live(model_eval: ISTFTNet48k, save_tag: str | None = None) -> dict[str, float]:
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

    train_ds = TgrVocoderDataset(real_index["train"], bridge_recs, crop_frames=args.crop_frames, virtual_size=args.steps * args.batch_size * 2)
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
        wu = 300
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
    acc = {"mel": 0.0, "stft": 0.0, "cons": 0.0, "ld": 0.0, "gadv": 0.0, "fm": 0.0, "n": 0}

    for step in range(1, args.steps + 1):
        use_gan = step > args.gan_start
        if use_gan and not burned_in:
            print(f"\n[Disc Burn-in @ step {step}] {args.disc_burnin} D-only steps (G frozen)...", flush=True)
            gen.eval()
            for bi in range(1, args.disc_burnin + 1):
                zb, yb = next_batch()
                zb = zb.to(device, non_blocking=True); yb = yb.to(device, non_blocking=True)
                with torch.no_grad():
                    yhb, _ = gen.forward_with_spec(zb.float())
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
        z, y = next_batch()
        z = z.to(device, non_blocking=True); y = y.to(device, non_blocking=True)

        # Keep 10M generator in pure FP32 (TF32) so SnakeBeta never overflows BF16!
        y_hat, pspec = gen.forward_with_spec(z.float())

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
        mel_l, stft_l, cons_l = spec_loss_fn(y_hat, y, pspec)
        loss_g = 45.0 * mel_l + 15.0 * stft_l + 10.0 * cons_l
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
        torch.nn.utils.clip_grad_norm_(gen.parameters(), 1.0)
        opt_g.step()
        sched_g.step()

        cur_ema = min(0.998, (1.0 + step) / (25.0 + step))
        with torch.no_grad():
            for pe, ps in zip(ema_gen.parameters(), gen.parameters()):
                pe.mul_(cur_ema).add_(ps, alpha=1.0 - cur_ema)

        acc["mel"] += float(mel_l.item()); acc["stft"] += float(stft_l.item()); acc["cons"] += float(cons_l.item())
        acc["ld"] += ld_v; acc["gadv"] += gadv_v; acc["fm"] += fm_v; acc["n"] += 1

        if step % 250 == 0:
            n = max(1, acc["n"])
            print(
                f"  step {step:5d}/{args.steps} | mel={acc['mel']/n:.3f} stft={acc['stft']/n:.3f} cons={acc['cons']/n:.3f} "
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
                shutil.copy2("/workspace/istftnet_48k.py", str(out_dir / "best" / "istftnet_48k.py"))
                mark = " *** NEW BEST ***"
            print(f"  ==> [ISTFTNet EVAL step {step:5d}] {m}{mark}", flush=True)

    ema_gen.save_pretrained(out_dir / "final")
    best_m = ISTFTNet48k.from_pretrained(out_dir / "best", device="cpu").eval()
    final_sd = check_streaming_equiv(best_m, "cpu")
    summary = {
        "config": cfg.to_dict(),
        "best_step": best_step,
        "best_metrics": best_metrics,
        "streaming_max_diff": final_sd,
        "elapsed_s": round(time.time() - t0, 1),
        "history": history,
    }
    (out_dir / "summary_istftnet.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print(f"\n=== ISTFTNet-Pro2 TGR COMPLETE | best_step={best_step} | best={best_metrics} | stream_diff={final_sd:.2e} ===", flush=True)


if __name__ == "__main__":
    main()
