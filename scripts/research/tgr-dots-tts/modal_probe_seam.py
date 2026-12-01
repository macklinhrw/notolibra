"""60-second probe:
1. Fixes the cuda vs cuda:0 cache-key bug in EagerDiTRunner so custom schedules & dt=0 solvers ACTUALLY run (verified with call-count assert).
2. Tests non-uniform late-refined 4-step / 6-step schedules and 2nd-order Midpoint/Heun (dt=0) on dit_18l_mf.
3. Diagnoses the abrupt 'Zhen Jin' onset around 12s across seeds (42, 43, 44) comparing SOAR vs dit_18l_mf.
"""

from __future__ import annotations

import json
import math
import sys
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("tgr-probe-seam-v2")
vol = modal.Volume.from_name("tts-tgr", create_if_missing=True)
VOL_ROOT = Path("/vol")

TEACHER_PATH = "/vol/runs/tgr_soar_v2/checkpoint-00001800/model"
MF18_PATH = "/vol/mini_mf/dit_18l_mf/final/model"
VOCOS_DIR = "/vol/mini_mf/vocos_48k_v1/final"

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

probe_image = (
    _core_image.run_commands("pip install -q openai-whisper speechmos")
    .add_local_file(str(SCRIPT_DIR / "vocos_48k.py"), "/opt/mini_mf/vocos_48k.py")
)

IB_TEXT = (
    "Chapter 1. The rainforest was thick with wet green heat. "
    "Every breath carried the heavy scent of rotting leaves, damp bark, and dark mud. "
    "Zhen Jin pushed past a curtain of dripping vines, his hand resting on the hilt of his sword "
    "as his eyes scanned the shadows ahead. Something was moving between the massive trunks, "
    "too quiet for a wild boar and far too patient."
)


@app.function(
    image=probe_image,
    gpu="H100",
    cpu=8,
    memory=32768,
    timeout=900,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def run_probe() -> dict:
    import numpy as np
    import pyloudnorm as pyln
    import soundfile as sf
    import torch
    from scipy.signal import resample_poly

    sys.path.insert(0, "/opt/mini_mf")
    from vocos_48k import Vocos48kCausal

    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    out_dir = VOL_ROOT / "mini_mf" / "probe_seam_v2"
    out_dir.mkdir(parents=True, exist_ok=True)
    anchor_wav = str(VOL_ROOT / "dataset" / "anchors" / "master_anchor.wav")
    anchor_txt = (VOL_ROOT / "dataset" / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()

    def norm_lufs(wav: np.ndarray) -> np.ndarray:
        meter = pyln.Meter(48000)
        l = meter.integrated_loudness(wav.astype(np.float64))
        if math.isfinite(l) and l > -60.0:
            wav = wav * (10.0 ** (max(-12.0, min(12.0, -20.0 - l)) / 20.0))
        mx = float(np.max(np.abs(wav)))
        if mx > 0.84:
            wav = wav * (0.84 / mx)
        return wav.astype(np.float32)

    def latent_seam_ratio(lat: torch.Tensor) -> dict:
        x = lat[0].float().cpu().numpy()
        diffs = np.linalg.norm(x[1:] - x[:-1], axis=-1)
        bnd = diffs[3::4]
        mask = np.ones(len(diffs), dtype=bool)
        mask[3::4] = False
        intr = diffs[mask]
        return {
            "lat_bnd_jump": round(float(bnd.mean()), 4),
            "lat_int_jump": round(float(intr.mean()), 4),
            "lat_seam_ratio": round(float(bnd.mean() / (intr.mean() + 1e-8)), 4),
        }

    def zhen_jin_onset_metrics(wav: np.ndarray, sr: int = 48000) -> dict:
        """Find the sentence onset after the long (>500ms) pause around 10..14s ('...dark mud. [pause] Zhen Jin...')."""
        win = int(0.005 * sr)
        i0 = int(9.5 * sr)
        i1 = min(len(wav) - win, int(14.5 * sr))
        # Compute 5ms dB track
        dbs = []
        for p in range(i0, i1, win):
            seg = wav[p : p + win]
            r = float(np.sqrt(np.mean(seg * seg)))
            dbs.append((p / sr, 20.0 * math.log10(max(r, 1e-7))))
        # Find longest quiet run (< -48 dB) in [9.5, 14.0]
        best_len = 0
        best_end_idx = -1
        cur = 0
        for idx, (t, db) in enumerate(dbs):
            if db < -48.0:
                cur += 1
            else:
                if cur > best_len and t > 10.5:
                    best_len = cur
                    best_end_idx = idx
                cur = 0
        if best_end_idx < 0:
            return {"zj_t": None, "zj_pause_ms": 0, "zj_rise_ms": None, "zj_max_dx": None}
        t_on = dbs[best_end_idx][0]
        p_on = int(t_on * sr)
        # Measure exact -60dB -> -25dB rise time in 1ms steps
        t60 = t_on
        for q in range(p_on, max(0, p_on - int(0.08 * sr)), -48):
            r2 = float(np.sqrt(np.mean(wav[q : q + 96] ** 2)))
            if 20.0 * math.log10(max(r2, 1e-7)) < -60.0:
                t60 = q / sr
                break
        t25 = t_on
        for q in range(int(t60 * sr), min(len(wav) - 96, p_on + int(0.08 * sr)), 48):
            r2 = float(np.sqrt(np.mean(wav[q : q + 96] ** 2)))
            if 20.0 * math.log10(max(r2, 1e-7)) >= -25.0:
                t25 = q / sr
                break
        seg_on = wav[max(0, p_on - int(0.02 * sr)) : min(len(wav), p_on + int(0.04 * sr))]
        max_dx = float(np.max(np.abs(np.diff(seg_on)))) if len(seg_on) > 1 else 0.0
        return {
            "zj_t": round(t_on, 3),
            "zj_pause_ms": best_len * 5,
            "zj_rise_ms": round((t25 - t60) * 1000.0, 1),
            "zj_max_dx": round(max_dx, 4),
            "zj_mod160_ms": round((t60 % 0.160) * 1000.0, 1),
        }

    vocos = Vocos48kCausal.from_pretrained(VOCOS_DIR, device="cuda").eval()
    utmos = torch.hub.load("tarepan/SpeechMOS:v1.2.0", "utmos22_strong", trust_repo=True).to("cuda").eval()

    def score_lat(tag: str, lat: torch.Tensor, bv_inf) -> dict:
        seam = latent_seam_ratio(lat)
        with torch.no_grad():
            w_bv = norm_lufs(bv_inf.decode_latents(lat).float().cpu().squeeze().numpy())
            w_vo = norm_lufs(vocos.decode_latents(lat).float().cpu().squeeze().numpy())
            sf.write(str(out_dir / f"{tag}__bv.wav"), w_bv, 48000, subtype="PCM_16")
            sf.write(str(out_dir / f"{tag}__vo.wav"), w_vo, 48000, subtype="PCM_16")
            u_bv = float(utmos(torch.from_numpy(resample_poly(w_bv, 1, 3).astype(np.float32)).unsqueeze(0).to("cuda"), sr=16000).item())
            u_vo = float(utmos(torch.from_numpy(resample_poly(w_vo, 1, 3).astype(np.float32)).unsqueeze(0).to("cuda"), sr=16000).item())
        zj_vo = zhen_jin_onset_metrics(w_vo)
        zj_bv = zhen_jin_onset_metrics(w_bv)
        rec = {
            **seam,
            "utmos_bv": round(u_bv, 3),
            "utmos_vo": round(u_vo, 3),
            "dur_s": round(len(w_bv) / 48000.0, 2),
            "zj_vo": zj_vo,
            "zj_bv": zj_bv,
        }
        print(
            f"  {tag:34s} | seam={rec['lat_seam_ratio']:.4f} | UTMOS bv={u_bv:.3f} vo={u_vo:.3f} | "
            f"ZJ@{zj_vo['zj_t']}s pause={zj_vo['zj_pause_ms']}ms rise={zj_vo['zj_rise_ms']}ms dx={zj_vo['zj_max_dx']}",
            flush=True,
        )
        return rec

    results = {}

    # 1. Teacher SOAR across 3 seeds (42, 43, 44) at 10-step
    rt_t = DotsTtsRuntime.from_pretrained(TEACHER_PATH, precision="bfloat16", optimize=False, max_generate_length=512)
    bv_t = rt_t.model._get_vocoder_inference()
    prep_t = rt_t._prepare_inputs(text=IB_TEXT, prompt_audio_path=anchor_wav, prompt_text=anchor_txt, template_name=None)
    for seed in (42, 43, 44):
        seed_everything(seed)
        lat = torch.cat(
            [lp.float() for lp in rt_t.model._generate_latents_stream(prep_t, precision="bfloat16", ode_method="euler", num_steps=10, guidance_scale=1.05, speaker_scale=1.5)],
            dim=1,
        )
        results[f"soar_nfe10_s{seed}"] = score_lat(f"soar_nfe10_s{seed}", lat, bv_t)
    del rt_t
    torch.cuda.empty_cache()

    # 2. Our 18L MeanFlow with ACTUALLY-APPLIED custom schedules & solvers!
    rt_m = DotsTtsRuntime.from_pretrained(MF18_PATH, precision="bfloat16", optimize=False, max_generate_length=512)
    bv_m = rt_m.model._get_vocoder_inference()
    prep_m = rt_m._prepare_inputs(text=IB_TEXT, prompt_audio_path=anchor_wav, prompt_text=anchor_txt, template_name=None)

    solver = rt_m.model._get_dit_solver(solver_mode="meanflow")
    actual_dev = next(rt_m.model.core.parameters()).device  # cuda:0 (exact cache key!)
    eager = solver._get_eager_runner(device=actual_dev, dtype=torch.bfloat16)

    # Specs: (name, mode, grid, seed)
    # mode: "mf" (duration=dt), "dt0_euler" (duration=0 Euler), "dt0_midpoint" (duration=0 2nd-order Midpoint, 2 NFEs/step)
    runs = [
        ("mf18_4s_uniform_s42",     "mf",           [0.0, 0.25, 0.50, 0.75, 1.0], 42),
        ("mf18_4s_late90_s42",      "mf",           [0.0, 0.40, 0.72, 0.90, 1.0], 42),
        ("mf18_4s_late86_s42",      "mf",           [0.0, 0.35, 0.65, 0.86, 1.0], 42),
        ("mf18_4s_late86_s43",      "mf",           [0.0, 0.35, 0.65, 0.86, 1.0], 43),
        ("mf18_4s_late86_s44",      "mf",           [0.0, 0.35, 0.65, 0.86, 1.0], 44),
        ("mf18_4s_dt0_euler_s42",   "dt0_euler",    [0.0, 0.25, 0.50, 0.75, 1.0], 42),
        ("mf18_4s_dt0_midpt_s42",   "dt0_midpoint", [0.0, 0.50, 1.0],             42),  # 2x2 = 4 NFEs!
        ("mf18_6s_uniform_s42",     "mf",           [0.0, 1/6, 2/6, 3/6, 4/6, 5/6, 1.0], 42),
        ("mf18_6s_uniform_s43",     "mf",           [0.0, 1/6, 2/6, 3/6, 4/6, 5/6, 1.0], 43),
        ("mf18_6s_uniform_s44",     "mf",           [0.0, 1/6, 2/6, 3/6, 4/6, 5/6, 1.0], 44),
        ("mf18_6s_late_s42",        "mf",           [0.0, 0.25, 0.48, 0.68, 0.84, 0.94, 1.0], 42),
        ("mf18_6s_dt0_euler_s42",   "dt0_euler",    [0.0, 1/6, 2/6, 3/6, 4/6, 5/6, 1.0], 42),
        ("mf18_6s_dt0_midpt_s42",   "dt0_midpoint", [0.0, 1/3, 2/3, 1.0],         42),  # 3x2 = 6 NFEs!
        ("mf18_2s_late65_s42",      "mf",           [0.0, 0.65, 1.0],             42),
    ]

    orig_decode = eager._decode_meanflow
    for name, mode, grid, seed in runs:
        call_count = [0]

        def _custom_decode(*, sequence, fm_seq_len, g_cond, nfe, _mode=mode, _grid=grid, _cc=call_count):
            _cc[0] += 1
            input_sequence, _cfg, attn_mask, pos_ids = eager._prepare_inputs(sequence=sequence, fm_seq_len=fm_seq_len)
            z = torch.randn((sequence.size(0), eager.latent_patch_size, eager.latent_dim), dtype=sequence.dtype, device=sequence.device)
            times = torch.tensor(_grid, device=sequence.device, dtype=sequence.dtype)
            latent_start = input_sequence.size(1) - eager.latent_patch_size
            g_in = g_cond.to(device=sequence.device, dtype=sequence.dtype)

            def eval_v(z_cur, t_scalar, d_scalar):
                x = eager._splat_noise(eager.coordinate_proj(z_cur), input_sequence)
                return eager.dit(
                    x=x,
                    timesteps=t_scalar.expand(sequence.size(0)),
                    duration=d_scalar.expand(sequence.size(0)),
                    attn_mask=attn_mask,
                    pos_ids=pos_ids,
                    g_cond=g_in,
                )[:, latent_start:]

            zero_d = torch.zeros((), device=sequence.device, dtype=sequence.dtype)
            for s in range(len(_grid) - 1):
                t0 = times[s]
                dt = times[s + 1] - times[s]
                if _mode == "mf":
                    vel = eval_v(z, t0, dt)
                    z = (z + vel * dt).clone()
                elif _mode == "dt0_euler":
                    vel = eval_v(z, t0, zero_d)
                    z = (z + vel * dt).clone()
                elif _mode == "dt0_midpoint":
                    v1 = eval_v(z, t0, zero_d)
                    z_mid = z + v1 * (dt * 0.5)
                    v2 = eval_v(z_mid, t0 + dt * 0.5, zero_d)
                    z = (z + v2 * dt).clone()
            return z

        eager._decode_meanflow = _custom_decode
        seed_everything(seed)
        lat = torch.cat(
            [lp.float() for lp in rt_m.model._generate_latents_stream(prep_m, precision="bfloat16", ode_method="euler", num_steps=max(1, len(grid) - 1), guidance_scale=0.0, speaker_scale=1.5)],
            dim=1,
        )
        assert call_count[0] > 0, f"Custom decode was NOT invoked for {name}! Check runner cache key."
        rec = score_lat(name, lat, bv_m)
        rec["custom_calls"] = call_count[0]
        results[name] = rec
    eager._decode_meanflow = orig_decode

    (out_dir / "probe_seam_v2_results.json").write_text(json.dumps(results, indent=2), encoding="utf-8")
    vol.commit()
    return results


@app.local_entrypoint()
def main():
    res = run_probe.remote()
    out_p = SCRIPT_DIR / "out" / "mini_mf" / "probe_seam_v2_results.json"
    out_p.parent.mkdir(parents=True, exist_ok=True)
    out_p.write_text(json.dumps(res, indent=2), encoding="utf-8")
    print("\n=== PROBE V2 SUMMARY ===")
    for k, v in res.items():
        zj = v["zj_vo"]
        print(f"  {k:28s} | seam={v['lat_seam_ratio']:.4f} | UTMOS bv={v['utmos_bv']:.3f} vo={v['utmos_vo']:.3f} | ZJ@{zj['zj_t']}s rise={zj['zj_rise_ms']}ms dx={zj['zj_max_dx']}")
