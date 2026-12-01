#!/usr/bin/env python3
"""Comprehensive 5-link quality bottleneck diagnostic for TGR dots.tts (NFE=2/3/5/20, Vocos vs BigVGAN, Prosody, WER)."""

import json
import os
import random
import sys
import time
from pathlib import Path

import librosa
import numpy as np
import soundfile as sf
import torch
from safetensors.torch import load_file

sys.path.insert(0, "/opt/dots.tts/src")
sys.path.insert(0, "/opt/mini_mf")
sys.path.insert(0, "/workspace")

import vast_distill_dit_dmd2_v3 as v3
v3._install_tn_noop()
from vocos_48k_v2 import Vocos48kV2
from dots_tts.models.dots_tts.model import DotsTtsModel
from dots_tts.modules.backbone import dit_inference as di
from dots_tts.modules.vocoder.vocoder_inference import VocoderInference
from dots_tts.runtime import DotsTtsRuntime
from dots_tts.utils.util import seed_everything
import whisper


def main():
    device = "cuda"
    base_dir = "/workspace/models/tgr_1_9b_cfg0"
    v3_dir = "/workspace/dit_dmd2_v3_tgr/nfe2/best_utmos/model"
    anchor_wav = "/workspace/models/tgr_1_9b_cfg0/anchors/master_anchor.wav"
    anchor_txt = Path("/workspace/models/tgr_1_9b_cfg0/anchors/master_anchor.txt").read_text(encoding="utf-8").strip()
    out_dir = Path("/workspace/diag_out")
    out_dir.mkdir(parents=True, exist_ok=True)

    print("=== Loading base model, Vocos48kV3, UTMOS, Whisper ===", flush=True)
    # Match exact FP32-projs + BF16-LLM/DiT setup from vast_distill_dit_dmd2_v3!
    base = DotsTtsModel.from_pretrained(base_dir).to(device).eval()
    base.core.llm.to(torch.bfloat16)
    base.core.patch_encoder.to(torch.bfloat16)
    base.core.velocity_field_predictor.to(torch.bfloat16)
    base.set_optimize(False, max_sequence_length=2048)

    vocos_v3 = Vocos48kV2.from_pretrained(str(Path(base_dir) / "vocos_48k_v3"), device=device).eval()
    utmos_model = torch.hub.load("tarepan/SpeechMOS:v1.2.0", "utmos22_strong", trust_repo=True).to(device).eval()
    whisper_model = whisper.load_model("base.en", device=device)

    def score_utmos(wav_48k: np.ndarray) -> float:
        w = v3.norm_lufs(wav_48k)
        w16 = librosa.resample(w, orig_sr=48000, target_sr=16000)
        with torch.no_grad():
            return float(utmos_model(torch.from_numpy(w16).unsqueeze(0).to(device), 16000).item())

    def score_wer_detail(wav_48k: np.ndarray, ref_text: str):
        w = v3.norm_lufs(wav_48k)
        tmp = out_dir / "_tmp_wer.wav"
        sf.write(str(tmp), w, 48000, subtype="PCM_16")
        hyp = whisper_model.transcribe(str(tmp), language="en", fp16=True)["text"].strip()
        wer = v3.compute_wer(ref_text, hyp)
        return wer, hyp

    def prosody_stats(wav_48k: np.ndarray) -> dict:
        w16 = librosa.resample(wav_48k.astype(np.float32), orig_sr=48000, target_sr=16000)
        f0, voiced_flag, _ = librosa.pyin(w16, fmin=65, fmax=320, sr=16000, frame_length=1024, hop_length=256)
        vf0 = f0[voiced_flag & ~np.isnan(f0)]
        rms = librosa.feature.rms(y=w16, frame_length=1024, hop_length=256)[0]
        silence_frac = float((rms < 0.015 * max(float(rms.max()), 1e-5)).mean())
        d1 = v3.hf_sharpness(v3.norm_lufs(wav_48k))
        return {
            "dur_s": round(len(wav_48k) / 48000.0, 2),
            "f0_mean": round(float(np.mean(vf0)), 1) if len(vf0) > 10 else 0.0,
            "f0_std": round(float(np.std(vf0)), 1) if len(vf0) > 10 else 0.0,
            "f0_p90_p10": round(float(np.percentile(vf0, 90) - np.percentile(vf0, 10)), 1) if len(vf0) > 10 else 0.0,
            "sil_frac": round(silence_frac, 3),
            "d1": round(d1, 4),
        }

    vae = base.vocoder.float()
    vae_inf = VocoderInference(vae)
    print(f"AudioVAE total: {sum(p.numel() for p in vae.parameters())/1e6:.2f}M", flush=True)
    for k, m in vae.named_children():
        print(f"  vocoder.{k}: {sum(p.numel() for p in m.parameters())/1e6:.2f}M", flush=True)
    print(f"Vocos48kV3 total: {sum(p.numel() for p in vocos_v3.parameters())/1e6:.2f}M", flush=True)

    # Already measured Link 0 & 1 (20 val clips): GT=3.474, BigVGAN=3.579 (+0.105), VocosV3=3.334 (-0.245 vs BigVGAN!)
    def mean_p(plist):
        return {k: round(float(np.mean([x[k] for x in plist])), 3) for k in plist[0]}

    # =========================================================================
    # Runtime setup
    # =========================================================================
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
    live_preps = [
        (pk, live_rt._prepare_inputs(text=txt, prompt_audio_path=anchor_wav, prompt_text=anchor_txt, normalize_text=False, template_name=None))
        for pk, txt in v3.FULL_PASSAGES.items()
    ]

    def decode_latents_both(lat_all: torch.Tensor):
        # lat_all: [1, T, 128]
        wav_vc = vocos_v3.decode_latents(lat_all.to(device).float()).squeeze().cpu().numpy()
        with torch.no_grad():
            wav_bv = vae_inf.decode_latents(lat_all.to(device).float()).squeeze().float().cpu().numpy()
        return wav_vc, wav_bv

    def set_proj_precision(fp32: bool):
        dt = torch.float32 if fp32 else torch.bfloat16
        for m in [base.core.hidden_proj, base.core.latent_proj, base.core.coordinate_proj, base.core.xvec_proj]:
            m.to(dt)

    # =========================================================================
    # LINK 2: Base 28L LLM + DiT Ceiling (Vocos48kV3 vs BigVGAN on IDENTICAL latents!)
    # =========================================================================
    print("\n=== LINK 2: Base 28L LLM + DiT Ceiling (Vocos48kV3 vs BigVGAN on IDENTICAL latents!) ===", flush=True)
    set_proj_precision(True)

    def eval_euler(label: str, n_steps: int, shift: float, noise_temp: float, seeds=(42, 100, 200), save_tag=None):
        def _custom_euler(self, *, sequence, fm_seq_len, g_cond, nfe):
            inp, _cfg, attn_mask, pos_ids = self._prepare_inputs(sequence=sequence, fm_seq_len=fm_seq_len)
            bs = sequence.size(0)
            ls = inp.size(1) - self.latent_patch_size
            shape = (bs, self.latent_patch_size, self.latent_dim)

            def vel(z_in, tv):
                x = self._splat_noise(self.coordinate_proj(z_in), inp)
                tt = torch.full((bs,), float(tv), device=sequence.device, dtype=sequence.dtype)
                return self.dit(x=x, timesteps=tt, attn_mask=attn_mask, pos_ids=pos_ids, g_cond=g_cond.to(device=x.device, dtype=x.dtype))[:, ls:]

            ts = torch.linspace(0.0, 1.0, int(n_steps) + 1)
            if abs(shift - 1.0) > 1e-6:
                ts = (shift * ts) / (1.0 + (shift - 1.0) * ts)
            x = torch.randn(shape, dtype=sequence.dtype, device=sequence.device) * float(noise_temp)
            for i in range(int(n_steps)):
                t0, t1 = float(ts[i]), float(ts[i + 1])
                x = x + (t1 - t0) * vel(x, t0)
            return x

        di.EagerDiTRunner._decode_meanflow = _custom_euler
        if hasattr(base, "_fm_dit_solvers"):
            base._fm_dit_solvers.clear()

        u_vc, u_bv, w_vc, stds, seams = [], [], [], [], []
        ps_list, wer_errs = [], []
        with torch.no_grad():
            for s in seeds:
                for idx, (pk, prep) in enumerate(live_preps):
                    seed_everything(s + idx)
                    patches = list(base._generate_latents_stream(prep, precision="bfloat16", ode_method="euler", num_steps=n_steps, guidance_scale=0.0, speaker_scale=1.5))
                    lat_all = torch.cat(patches, dim=1)
                    wav_vc, wav_bv = decode_latents_both(lat_all)
                    u_vc.append(score_utmos(wav_vc))
                    u_bv.append(score_utmos(wav_bv))
                    wv, hyp = score_wer_detail(wav_vc, v3.FULL_PASSAGES[pk])
                    w_vc.append(wv)
                    stds.append(float(lat_all.float().std().item()))
                    seams.append(v3.seam_ratio(lat_all.float()))
                    if s == 42:
                        ps_list.append(prosody_stats(wav_vc))
                        if save_tag:
                            sf.write(str(out_dir / f"{save_tag}_vc_{pk}.wav"), v3.norm_lufs(wav_vc), 48000, subtype="PCM_16")
                            sf.write(str(out_dir / f"{save_tag}_bv_{pk}.wav"), v3.norm_lufs(wav_bv), 48000, subtype="PCM_16")
                    if wv > 0.035:
                        wer_errs.append((f"s{s}/{pk}", round(100*wv, 1), hyp))
        print(f"  {label:30s} | VocosV3={np.mean(u_vc):.3f}+/-{np.std(u_vc):.3f} | BigVGAN={np.mean(u_bv):.3f}+/-{np.std(u_bv):.3f} ({np.mean(u_bv)-np.mean(u_vc):+.3f}) | WER={100*np.mean(w_vc):.2f}% | std={np.mean(stds):.3f} | seam={np.mean(seams):.4f}", flush=True)
        print(f"    prosody(s42): {mean_p(ps_list)}", flush=True)
        for tag, wp, hyp in wer_errs[:3]:
            print(f"    WER {wp}% [{tag}]: {hyp[:150]}", flush=True)

    eval_euler("Base NFE=20 uniform t=0.85", 20, 1.0, 0.85, seeds=(42, 100, 200), save_tag="base_nfe20")
    eval_euler("Base NFE=5 shift=0.4 t=0.85", 5, 0.4, 0.85, seeds=(42, 100, 200), save_tag="base_nfe5")

    # =========================================================================
    # LINK 3: V3 NFE=2 (step-150) — Vocos vs BigVGAN + Zero-Training Sweep!
    # =========================================================================
    print("\n=== LINK 3: V3 NFE=2 (step-150) Vocos vs BigVGAN + Zero-Training Sweep ===", flush=True)
    v3_sd = load_file(f"{v3_dir}/model.safetensors", device="cpu")
    v3_dit_sd = {k[len("core.velocity_field_predictor."):]: v for k, v in v3_sd.items() if k.startswith("core.velocity_field_predictor.")}
    base.core.velocity_field_predictor.load_state_dict(v3_dit_sd, strict=True)

    configs = [
        ("v3_orig_bf16 (0.50, 0.85, 0.85)", 0.50, 0.85, 0.85, False),
        ("v3_fp32p     (0.50, 0.85, 0.85)", 0.50, 0.85, 0.85, True),
        ("v3_fp32p     (0.50, 0.85, 0.70)", 0.50, 0.85, 0.70, True),
        ("v3_fp32p     (0.50, 0.80, 0.65)", 0.50, 0.80, 0.65, True),
        ("v3_fp32p     (0.50, 0.80, 0.50)", 0.50, 0.80, 0.50, True),
        ("v3_fp32p     (0.50, 0.75, 0.50)", 0.50, 0.75, 0.50, True),
        ("v3_fp32p     (0.50, 0.85, 0.00)", 0.50, 0.85, 0.00, True),
        ("v3_fp32p     (0.55, 0.80, 0.65)", 0.55, 0.80, 0.65, True),
        ("v3_fp32p     (0.45, 0.80, 0.65)", 0.45, 0.80, 0.65, True),
    ]

    best_cfg, best_score = None, -1.0
    for label, tm, nt, e1t, fp32p in configs:
        set_proj_precision(fp32p)

        def _make_bsim(tm_v, nt_v, e1t_v):
            def _fn(self, *, sequence, fm_seq_len, g_cond, nfe):
                inp, _cfg, attn_mask, pos_ids = self._prepare_inputs(sequence=sequence, fm_seq_len=fm_seq_len)
                bs = sequence.size(0)
                ls = inp.size(1) - self.latent_patch_size
                shape = (bs, self.latent_patch_size, self.latent_dim)

                def vel(z_in, tv):
                    x = self._splat_noise(self.coordinate_proj(z_in), inp)
                    tt = torch.full((bs,), float(tv), device=sequence.device, dtype=sequence.dtype)
                    return self.dit(x=x, timesteps=tt, attn_mask=attn_mask, pos_ids=pos_ids, g_cond=g_cond.to(device=x.device, dtype=x.dtype))[:, ls:]

                z0 = torch.randn(shape, dtype=sequence.dtype, device=sequence.device) * float(nt_v)
                x1_0 = z0 + vel(z0, 0.0)
                if e1t_v > 0.0:
                    eps1 = torch.randn(shape, dtype=sequence.dtype, device=sequence.device) * float(e1t_v)
                else:
                    eps1 = torch.zeros(shape, dtype=sequence.dtype, device=sequence.device)
                x_mid = (1.0 - float(tm_v)) * eps1 + float(tm_v) * x1_0
                x1 = x_mid + (1.0 - float(tm_v)) * vel(x_mid, float(tm_v))
                return x1

            return _fn

        di.EagerDiTRunner._decode_meanflow = _make_bsim(tm, nt, e1t)
        if hasattr(base, "_fm_dit_solvers"):
            base._fm_dit_solvers.clear()

        u_vc, u_bv, w_vc, stds, seams = [], [], [], [], []
        wer_errs = []
        with torch.no_grad():
            for s in (42, 100, 200):
                for idx, (pk, prep) in enumerate(live_preps):
                    seed_everything(s + idx)
                    patches = list(base._generate_latents_stream(prep, precision="bfloat16", ode_method="euler", num_steps=2, guidance_scale=0.0, speaker_scale=1.5))
                    lat_all = torch.cat(patches, dim=1)
                    wav_vc, wav_bv = decode_latents_both(lat_all)
                    u_vc.append(score_utmos(wav_vc))
                    u_bv.append(score_utmos(wav_bv))
                    wv, hyp = score_wer_detail(wav_vc, v3.FULL_PASSAGES[pk])
                    w_vc.append(wv)
                    stds.append(float(lat_all.float().std().item()))
                    seams.append(v3.seam_ratio(lat_all.float()))
                    if wv > 0.04:
                        wer_errs.append((f"s{s}/{pk}", round(100*wv, 1), hyp))
        m_vc, m_bv, m_w = float(np.mean(u_vc)), float(np.mean(u_bv)), float(np.mean(w_vc))
        print(f"  {label:32s} | VocosV3={m_vc:.3f}+/-{np.std(u_vc):.3f} | BigVGAN={m_bv:.3f}+/-{np.std(u_bv):.3f} ({m_bv-m_vc:+.3f}) | WER={100*m_w:.2f}% | std={np.mean(stds):.3f} | seam={np.mean(seams):.4f}", flush=True)
        if label.startswith("v3_orig") or (m_vc > best_score):
            if m_vc > best_score:
                best_score = m_vc; best_cfg = (label, tm, nt, e1t, fp32p)
            for tag, wp, hyp in wer_errs[:3]:
                print(f"    WER {wp}% [{tag}]: {hyp[:140]}", flush=True)

    print(f"\nBEST V3 INFERENCE CONFIG: {best_cfg} -> VocosV3={best_score:.3f}", flush=True)

    # BONUS: DMD2 V2 NFE=3 (step 240) VocosV3 vs BigVGAN!
    v2_nfe3_dir = "/workspace/dit_dmd2_tgr/nfe3_v2/best_utmos/model"
    if Path(f"{v2_nfe3_dir}/model.safetensors").exists():
        print("\n=== BONUS: DMD2 V2 NFE=3 (step 240) VocosV3 vs BigVGAN ===", flush=True)
        v2_sd = load_file(f"{v2_nfe3_dir}/model.safetensors", device="cpu")
        v2_dit_sd = {k[len("core.velocity_field_predictor."):]: v for k, v in v2_sd.items() if k.startswith("core.velocity_field_predictor.")}
        base.core.velocity_field_predictor.load_state_dict(v2_dit_sd, strict=True)
        set_proj_precision(True)
        eval_euler("DMD2-V2 NFE=3 shift=0.4 t=0.85", 3, 0.4, 0.85, seeds=(42, 100, 200), save_tag="dmd2_nfe3")

    print("\n=== DIAGNOSTIC COMPLETE ===", flush=True)


if __name__ == "__main__":
    main()
