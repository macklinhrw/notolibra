#!/usr/bin/env python3
"""Fast 2-minute Link 3 (V3 NFE=2 sweep + BigVGAN vs VocosV3), DMD2 NFE=3, and Anchor/Prosody sweep."""

import copy
import json
import sys
import time
from pathlib import Path

import librosa
import numpy as np
import soundfile as sf
import torch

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
    v2_nfe3_dir = "/workspace/dit_dmd2_tgr/nfe3_v2/best_utmos/model"
    out_dir = Path("/workspace/diag_out")
    out_dir.mkdir(parents=True, exist_ok=True)

    print("=== Loading models (base, Vocos48kV3, BigVGAN, UTMOS, Whisper) ===", flush=True)
    base = DotsTtsModel.from_pretrained(base_dir).to(device).eval()
    base.core.llm.to(torch.bfloat16)
    base.core.patch_encoder.to(torch.bfloat16)
    base.core.velocity_field_predictor.to(torch.bfloat16)
    base.set_optimize(False, max_sequence_length=2048)

    vae = base.vocoder.float().eval()
    vae_inf = VocoderInference(vae)
    vocos_v3 = Vocos48kV2.from_pretrained(str(Path(base_dir) / "vocos_48k_v3"), device=device).eval()
    utmos_model = torch.hub.load("tarepan/SpeechMOS:v1.2.0", "utmos22_strong", trust_repo=True).to(device).eval()
    whisper_model = whisper.load_model("base.en", device=device)

    def score_utmos(wav_48k: np.ndarray) -> float:
        w = v3.norm_lufs(wav_48k)
        w16 = librosa.resample(w, orig_sr=48000, target_sr=16000)
        with torch.no_grad():
            return float(utmos_model(torch.from_numpy(w16).unsqueeze(0).to(device), 16000).item())

    def score_wer(wav_48k: np.ndarray, ref_text: str):
        w = v3.norm_lufs(wav_48k)
        tmp = out_dir / "_tmp_wer2.wav"
        sf.write(str(tmp), w, 48000, subtype="PCM_16")
        hyp = whisper_model.transcribe(str(tmp), language="en", fp16=True)["text"].strip()
        return v3.compute_wer(ref_text, hyp), hyp

    def prosody_stats(wav_48k: np.ndarray) -> dict:
        w16 = librosa.resample(wav_48k.astype(np.float32), orig_sr=48000, target_sr=16000)
        f0, vf, _ = librosa.pyin(w16, fmin=65, fmax=320, sr=16000, frame_length=1024, hop_length=256)
        vf0 = f0[vf & ~np.isnan(f0)]
        rms = librosa.feature.rms(y=w16, frame_length=1024, hop_length=256)[0]
        sil = float((rms < 0.015 * max(float(rms.max()), 1e-5)).mean())
        return {
            "dur_s": round(len(wav_48k) / 48000.0, 2),
            "f0_std": round(float(np.std(vf0)), 1) if len(vf0) > 10 else 0.0,
            "f0_p90_p10": round(float(np.percentile(vf0, 90) - np.percentile(vf0, 10)), 1) if len(vf0) > 10 else 0.0,
            "sil": round(sil, 3),
            "d1": round(v3.hf_sharpness(v3.norm_lufs(wav_48k)), 4),
        }

    def mean_p(plist):
        return {k: round(float(np.mean([x[k] for x in plist])), 3) for k in plist[0]}

    def decode_both(lat_all: torch.Tensor):
        z = lat_all.to(device).float()
        w_vc = vocos_v3.decode_latents(z).squeeze().cpu().numpy()
        with torch.no_grad():
            w_bv = vae_inf.decode_latents(z).squeeze().float().cpu().numpy()
        return w_vc, w_bv

    def set_proj_fp32(fp32: bool):
        dt = torch.float32 if fp32 else torch.bfloat16
        for m in [base.core.hidden_proj, base.core.latent_proj, base.core.coordinate_proj, base.core.xvec_proj]:
            m.to(dt)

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

    def make_preps(a_wav: str, a_txt: str):
        return [
            (pk, live_rt._prepare_inputs(text=txt, prompt_audio_path=a_wav, prompt_text=a_txt, normalize_text=False, template_name=None))
            for pk, txt in v3.FULL_PASSAGES.items()
        ]

    master_wav = "/vol/dataset/anchors/master_anchor.wav"
    master_txt = Path("/vol/dataset/anchors/master_anchor.txt").read_text(encoding="utf-8").strip()
    master_preps = make_preps(master_wav, master_txt)

    def swap_dit_from(model_dir: str):
        tmp = DotsTtsModel.from_pretrained(model_dir)
        dit = copy.deepcopy(tmp.core.velocity_field_predictor).to(device=device, dtype=torch.bfloat16).eval()
        del tmp
        torch.cuda.empty_cache()
        base.core.velocity_field_predictor = dit
        if hasattr(base, "_fm_dit_solvers"):
            base._fm_dit_solvers.clear()

    # =========================================================================
    # 1. DMD2-V2 NFE=3 (step 240) VocosV3 vs BigVGAN + Prosody!
    # =========================================================================
    print("\n=== 1. DMD2-V2 NFE=3 (step 240) VocosV3 vs BigVGAN ===", flush=True)
    swap_dit_from(v2_nfe3_dir)
    set_proj_fp32(True)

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

    set_euler(3, 0.4, 0.85)
    u_vc, u_bv, ws, sds, sms, ps_l = [], [], [], [], [], []
    with torch.no_grad():
        for s in (42, 100, 200):
            for idx, (pk, prep) in enumerate(master_preps):
                seed_everything(s + idx)
                patches = list(base._generate_latents_stream(prep, precision="bfloat16", ode_method="euler", num_steps=3, guidance_scale=0.0, speaker_scale=1.5))
                lat_all = torch.cat(patches, dim=1)
                wvc, wbv = decode_both(lat_all)
                u_vc.append(score_utmos(wvc)); u_bv.append(score_utmos(wbv))
                w, _ = score_wer(wvc, v3.FULL_PASSAGES[pk])
                ws.append(w); sds.append(float(lat_all.float().std())); sms.append(v3.seam_ratio(lat_all.float()))
                if s == 42:
                    ps_l.append(prosody_stats(wvc))
                    sf.write(str(out_dir / f"nfe3_bv_{pk}.wav"), v3.norm_lufs(wbv), 48000, subtype="PCM_16")
                    sf.write(str(out_dir / f"nfe3_vc_{pk}.wav"), v3.norm_lufs(wvc), 48000, subtype="PCM_16")
    print(f"  DMD2-V2 NFE=3 (15-clip) | VocosV3={np.mean(u_vc):.3f}+/-{np.std(u_vc):.3f} | BigVGAN={np.mean(u_bv):.3f}+/-{np.std(u_bv):.3f} ({np.mean(u_bv)-np.mean(u_vc):+.3f}) | WER={100*np.mean(ws):.2f}% | std={np.mean(sds):.3f} | seam={np.mean(sms):.4f}", flush=True)
    print(f"    prosody(s42): {mean_p(ps_l)}", flush=True)

    # =========================================================================
    # 2. V3 NFE=2 (step 150) — VocosV3 vs BigVGAN + Zero-Training Sweep!
    # =========================================================================
    print("\n=== 2. V3 NFE=2 (step 150) VocosV3 vs BigVGAN + Zero-Training Sweep ===", flush=True)
    swap_dit_from(v3_dir)

    configs = [
        ("v3_bf16  (0.50, 0.85, 0.85)", 0.50, 0.85, 0.85, False),
        ("v3_fp32p (0.50, 0.85, 0.85)", 0.50, 0.85, 0.85, True),
        ("v3_fp32p (0.50, 0.85, 0.70)", 0.50, 0.85, 0.70, True),
        ("v3_fp32p (0.50, 0.80, 0.65)", 0.50, 0.80, 0.65, True),
        ("v3_fp32p (0.50, 0.80, 0.50)", 0.50, 0.80, 0.50, True),
        ("v3_fp32p (0.50, 0.85, 0.00)", 0.50, 0.85, 0.00, True),
        ("v3_fp32p (0.55, 0.80, 0.65)", 0.55, 0.80, 0.65, True),
        ("v3_fp32p (0.45, 0.80, 0.65)", 0.45, 0.80, 0.65, True),
    ]

    def set_bsim(tm_v: float, nt_v: float, e1t_v: float):
        def _fn(self, *, sequence, fm_seq_len, g_cond, nfe):
            inp, _cfg, attn_mask, pos_ids = self._prepare_inputs(sequence=sequence, fm_seq_len=fm_seq_len)
            bs = sequence.size(0); ls = inp.size(1) - self.latent_patch_size
            shape = (bs, self.latent_patch_size, self.latent_dim)
            def vel(z_in, tv):
                x = self._splat_noise(self.coordinate_proj(z_in), inp)
                tt = torch.full((bs,), float(tv), device=sequence.device, dtype=sequence.dtype)
                return self.dit(x=x, timesteps=tt, attn_mask=attn_mask, pos_ids=pos_ids, g_cond=g_cond.to(device=x.device, dtype=x.dtype))[:, ls:]
            z0 = torch.randn(shape, dtype=sequence.dtype, device=sequence.device) * float(nt_v)
            x1_0 = z0 + vel(z0, 0.0)
            eps1 = torch.randn(shape, dtype=sequence.dtype, device=sequence.device) * float(e1t_v) if e1t_v > 0.0 else torch.zeros_like(z0)
            x_mid = (1.0 - float(tm_v)) * eps1 + float(tm_v) * x1_0
            return x_mid + (1.0 - float(tm_v)) * vel(x_mid, float(tm_v))
        di.EagerDiTRunner._decode_meanflow = _fn
        if hasattr(base, "_fm_dit_solvers"):
            base._fm_dit_solvers.clear()

    best_cfg = (0.50, 0.85, 0.85)
    best_bv = -1.0
    for label, tm, nt, e1t, fp32p in configs:
        set_proj_fp32(fp32p)
        set_bsim(tm, nt, e1t)
        u_vc, u_bv, ws, sds, sms, ps_l, errs = [], [], [], [], [], [], []
        with torch.no_grad():
            for s in (42, 100, 200):
                for idx, (pk, prep) in enumerate(master_preps):
                    seed_everything(s + idx)
                    patches = list(base._generate_latents_stream(prep, precision="bfloat16", ode_method="euler", num_steps=2, guidance_scale=0.0, speaker_scale=1.5))
                    lat_all = torch.cat(patches, dim=1)
                    wvc, wbv = decode_both(lat_all)
                    u_vc.append(score_utmos(wvc)); u_bv.append(score_utmos(wbv))
                    w, hyp = score_wer(wvc, v3.FULL_PASSAGES[pk])
                    ws.append(w); sds.append(float(lat_all.float().std())); sms.append(v3.seam_ratio(lat_all.float()))
                    if s == 42 and label == configs[1][0]:
                        ps_l.append(prosody_stats(wvc))
                        sf.write(str(out_dir / f"v3nfe2_bv_{pk}.wav"), v3.norm_lufs(wbv), 48000, subtype="PCM_16")
                        sf.write(str(out_dir / f"v3nfe2_vc_{pk}.wav"), v3.norm_lufs(wvc), 48000, subtype="PCM_16")
                    if w > 0.045:
                        errs.append((f"s{s}/{pk}", round(100*w, 1), hyp[:120]))
        m_vc, m_bv, m_w = float(np.mean(u_vc)), float(np.mean(u_bv)), float(np.mean(ws))
        print(f"  {label:28s} | VocosV3={m_vc:.3f}+/-{np.std(u_vc):.3f} | BigVGAN={m_bv:.3f}+/-{np.std(u_bv):.3f} ({m_bv-m_vc:+.3f}) | WER={100*m_w:.2f}% | std={np.mean(sds):.3f} | seam={np.mean(sms):.4f}", flush=True)
        if ps_l:
            print(f"    prosody(s42): {mean_p(ps_l)}", flush=True)
        if m_bv > best_bv:
            best_bv = m_bv; best_cfg = (tm, nt, e1t)
        if label.startswith("v3_bf16") or m_w < 0.036:
            for tag, wp, hyp in errs[:2]:
                print(f"    WER {wp}% [{tag}]: {hyp}", flush=True)

    # =========================================================================
    # 3. Anchor & speaker_scale Prosody Sweep on best V3 NFE=2! (5-clip s42 fast probe)
    # =========================================================================
    print(f"\n=== 3. Anchor x speaker_scale Prosody Sweep on V3 NFE=2 {best_cfg} ===", flush=True)
    set_proj_fp32(True)
    set_bsim(*best_cfg)
    anchors = json.loads(Path("/vol/dataset/anchors/anchors.json").read_text(encoding="utf-8"))
    for spk_s in (1.0, 1.25, 1.5, 1.75):
        u_vc, u_bv, ws, ps_l = [], [], [], []
        with torch.no_grad():
            for idx, (pk, prep) in enumerate(master_preps):
                seed_everything(42 + idx)
                patches = list(base._generate_latents_stream(prep, precision="bfloat16", ode_method="euler", num_steps=2, guidance_scale=0.0, speaker_scale=spk_s))
                lat_all = torch.cat(patches, dim=1)
                wvc, wbv = decode_both(lat_all)
                u_vc.append(score_utmos(wvc)); u_bv.append(score_utmos(wbv))
                w, _ = score_wer(wvc, v3.FULL_PASSAGES[pk])
                ws.append(w); ps_l.append(prosody_stats(wvc))
        print(f"  master_anchor spk={spk_s:<4.2f} | VocosV3={np.mean(u_vc):.3f} | BigVGAN={np.mean(u_bv):.3f} | WER={100*np.mean(ws):.2f}% | prosody={mean_p(ps_l)}", flush=True)

    for anc in anchors[1:]:
        preps_a = make_preps(anc["audio"], anc["text"])
        u_vc, u_bv, ws, ps_l = [], [], [], []
        with torch.no_grad():
            for idx, (pk, prep) in enumerate(preps_a):
                seed_everything(42 + idx)
                patches = list(base._generate_latents_stream(prep, precision="bfloat16", ode_method="euler", num_steps=2, guidance_scale=0.0, speaker_scale=1.5))
                lat_all = torch.cat(patches, dim=1)
                wvc, wbv = decode_both(lat_all)
                u_vc.append(score_utmos(wvc)); u_bv.append(score_utmos(wbv))
                w, _ = score_wer(wvc, v3.FULL_PASSAGES[pk])
                ws.append(w); ps_l.append(prosody_stats(wvc))
        name = Path(anc["audio"]).stem
        print(f"  {name:14s} (dur={anc['duration_s']:4.1f}s) | VocosV3={np.mean(u_vc):.3f} | BigVGAN={np.mean(u_bv):.3f} | WER={100*np.mean(ws):.2f}% | prosody={mean_p(ps_l)}", flush=True)

    print("\n=== LINK 3 & PROSODY SWEEP COMPLETE ===", flush=True)


if __name__ == "__main__":
    main()
