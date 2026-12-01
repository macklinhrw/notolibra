#!/usr/bin/env python3
"""Unseen 3-Passage Stress Test (Dialogue / Suspense / Action) + Private HuggingFace Uploads for V4.5 True-TGR."""

from __future__ import annotations

import copy
import json
import shutil
import sys
import time
from pathlib import Path

import librosa
import numpy as np
import soundfile as sf
import torch
import torch.nn.functional as F
import whisper
from huggingface_hub import HfApi

sys.path.insert(0, "/opt/dots.tts/src")
sys.path.insert(0, "/opt/mini_mf")
sys.path.insert(0, "/workspace")

import vast_distill_dit_dmd2_v3 as v3
v3._install_tn_noop()
from dots_tts.models.dots_tts.model import DotsTtsModel
from dots_tts.modules.backbone import dit_inference as di
from dots_tts.modules.vocoder.vocoder_inference import VocoderInference
from dots_tts.runtime import DotsTtsRuntime
from dots_tts.utils.util import seed_everything
from vocos_48k_v2 import Vocos48kV2

UNSEEN_PASSAGES = {
    "unseen_dialogue": (
        '"You brought me all the way up here just to look at a broken compass?" she asked, '
        'pulling her coat tighter against the wind. He did not turn around. '
        '"Look at the needle, Elena. It is not broken. It is pointing straight down."'
    ),
    "unseen_suspense": (
        "The corridor stretched into total darkness, save for the faint amber glow pulsing behind the iron grate. "
        "Every slow footstep echoed twice against the damp stone, as though something far below were matching his stride."
    ),
    "unseen_action": (
        "Steel rang against steel as the captain vaulted over the shattered barricade, parrying a downward slash "
        "before driving his boot into the raider's chest. Behind him, the timber bridge groaned and snapped in two, "
        "sending a shower of burning splinters into the gorge."
    ),
}


def main():
    device = "cuda"
    base_dir = "/workspace/models/tgr_1_9b_cfg0"
    vocos_dir = "/workspace/vocos_v4_tgr_nfft960/best"
    anc_wav = "/vol/dataset/anchors/master_anchor.wav"
    anc_txt = Path("/vol/dataset/anchors/master_anchor.txt").read_text(encoding="utf-8").strip()

    print("=== UNSEEN 3-PASSAGE STRESS TEST (Dialogue / Suspense / Action) ===", flush=True)
    base = DotsTtsModel.from_pretrained(base_dir).to(device).eval()
    base.core.llm.to(torch.bfloat16)
    base.core.patch_encoder.to(torch.bfloat16)
    base.core.velocity_field_predictor.to(torch.bfloat16)
    base.vocoder.float().eval()
    base.set_optimize(False, max_sequence_length=2048)
    vae_inf = VocoderInference(base.vocoder)
    vocos = Vocos48kV2.from_pretrained(vocos_dir, device=device).eval()
    utmos = torch.hub.load("tarepan/SpeechMOS:v1.2.0", "utmos22_strong", trust_repo=True).to(device).eval()
    w_mod = whisper.load_model("base.en", device="cuda")

    aw, _ = sf.read(anc_wav, dtype="float32")
    if aw.ndim > 1:
        aw = aw.mean(axis=1)
    with torch.no_grad():
        anc_xv = F.normalize(base.xvector_extractor(torch.from_numpy(aw).to(device)[None, :]).float(), dim=-1)

    rt = object.__new__(DotsTtsRuntime)
    rt.model = base
    rt.pretrained_path = base_dir
    rt.device = device
    rt.sample_rate = 48000
    rt.precision = "bfloat16"
    rt.optimize = False
    rt.max_generate_length = 512
    rt.max_sequence_length = 2048
    rt.vocoder_merge_steps = 4
    preps = [
        (pk, rt._prepare_inputs(text=txt, prompt_audio_path=anc_wav, prompt_text=anc_txt, normalize_text=False, template_name=None))
        for pk, txt in UNSEEN_PASSAGES.items()
    ]

    def set_runner(mode, steps, shift, nt, e1t=0.0):
        def _fn(self, *, sequence, fm_seq_len, g_cond, nfe):
            inp, _cfg, attn_mask, pos_ids = self._prepare_inputs(sequence=sequence, fm_seq_len=fm_seq_len)
            bs = sequence.size(0)
            ls = inp.size(1) - self.latent_patch_size
            shape = (bs, self.latent_patch_size, self.latent_dim)

            def vel(z_in, tv):
                x = self._splat_noise(self.coordinate_proj(z_in), inp)
                tt = torch.full((bs,), float(tv), device=sequence.device, dtype=sequence.dtype)
                return self.dit(x=x, timesteps=tt, attn_mask=attn_mask, pos_ids=pos_ids, g_cond=g_cond.to(device=x.device, dtype=x.dtype))[:, ls:]

            if mode == "bsim":
                z0 = torch.randn(shape, dtype=sequence.dtype, device=sequence.device) * float(nt)
                x1_0 = z0 + vel(z0, 0.0)
                eps1 = torch.randn(shape, dtype=sequence.dtype, device=sequence.device) * float(e1t) if e1t > 0 else torch.zeros_like(z0)
                xm = 0.5 * eps1 + 0.5 * x1_0
                return xm + 0.5 * vel(xm, 0.5)
            ts = torch.linspace(0.0, 1.0, int(steps) + 1)
            if abs(shift - 1.0) > 1e-6:
                ts = (shift * ts) / (1.0 + (shift - 1.0) * ts)
            x = torch.randn(shape, dtype=sequence.dtype, device=sequence.device) * float(nt)
            for i in range(int(steps)):
                t0, t1 = float(ts[i]), float(ts[i + 1])
                x = x + (t1 - t0) * vel(x, t0)
            return x

        di.EagerDiTRunner._decode_meanflow = _fn
        if hasattr(base, "_fm_dit_solvers"):
            base._fm_dit_solvers.clear()

    stress_dir = Path("/workspace/v45_unseen_wavs")
    stress_dir.mkdir(exist_ok=True)
    models_to_test = [
        ("base_nfe20", base_dir, "euler", 20, 1.00, 1.00, 0.00),
        ("v45_nfe3", "/workspace/dit_v45_truetgr/nfe3/best_utmos/model", "euler", 3, 0.40, 0.95, 0.00),
        ("v45_nfe2", "/workspace/dit_v45_truetgr/nfe2/best_utmos/model", "bsim", 2, 0.40, 0.95, 0.45),
    ]
    results = {}
    for tag, mdir, mode, steps, sh, nt, e1t in models_to_test:
        m_tmp = DotsTtsModel.from_pretrained(mdir)
        base.core.velocity_field_predictor = copy.deepcopy(m_tmp.core.velocity_field_predictor).to(device=device, dtype=torch.bfloat16).eval()
        del m_tmp
        torch.cuda.empty_cache()
        set_runner(mode, steps, sh, nt, e1t)
        uvs, ubs, spks, wers = [], [], [], []
        with torch.no_grad():
            for idx, (pk, prep) in enumerate(preps):
                seed_everything(42 + idx)
                patches = list(base._generate_latents_stream(prep, precision="bfloat16", ode_method="euler", num_steps=steps, guidance_scale=0.0, speaker_scale=1.5))
                lat = torch.cat(patches, dim=1).to(device).float()
                wvc = vocos.decode_latents(lat).squeeze().cpu().numpy()
                wbv = vae_inf.decode_latents(lat).squeeze().float().cpu().numpy()
                for arr, lst in ((wvc, uvs), (wbv, ubs)):
                    w16 = librosa.resample(v3.norm_lufs(arr), orig_sr=48000, target_sr=16000)
                    lst.append(float(utmos(torch.from_numpy(w16).unsqueeze(0).to(device), 16000).item()))
                xv = F.normalize(base.xvector_extractor(torch.from_numpy(wbv.astype(np.float32)).to(device)[None, :]).float(), dim=-1)
                spks.append(float((xv * anc_xv).sum().item()))
                wp = stress_dir / f"{tag}__{pk}.wav"
                sf.write(str(wp), v3.norm_lufs(wvc), 48000, subtype="PCM_16")
                hyp = w_mod.transcribe(str(wp), language="en", fp16=True)["text"]
                wers.append(v3.compute_wer(UNSEEN_PASSAGES[pk], hyp))
        row = {
            "vocos_v4": round(float(np.mean(uvs)), 3),
            "bigvgan": round(float(np.mean(ubs)), 3),
            "spk_sim": round(float(np.mean(spks)), 4),
            "wer_pct": round(float(np.mean(wers)) * 100.0, 2),
        }
        results[tag] = row
        print(f"  [{tag:10s}] Unseen 3-passage: VocosV4={row['vocos_v4']:.3f} | BigVGAN={row['bigvgan']:.3f} | SpkSim={row['spk_sim']:.4f} | WER={row['wer_pct']:.2f}%", flush=True)

    (stress_dir / "unseen_results.json").write_text(json.dumps(results, indent=2), encoding="utf-8")
    del base, vocos, utmos, w_mod
    torch.cuda.empty_cache()

    # 2. Materialize symlinks & Upload to PRIVATE HuggingFace Repos!
    api = HfApi()

    def materialize_dir(model_dir: Path):
        for name in ("vocos_48k_v3", "anchors"):
            p = model_dir / name
            if p.is_symlink():
                target = p.resolve()
                p.unlink()
                shutil.copytree(str(target), str(p))
                print(f"  Materialized symlink {p} <- {target}", flush=True)

    uploads = [
        ("macklinrw/vocos-48k-v4-tgr", Path("/workspace/vocos_v4_tgr_nfft960/best")),
        ("macklinrw/dots-tts-tgr-mini-28l-nfe3-dmd2-v45", Path("/workspace/dit_v45_truetgr/nfe3/best_utmos/model")),
        ("macklinrw/dots-tts-tgr-mini-28l-nfe2-dmd2-v45", Path("/workspace/dit_v45_truetgr/nfe2/best_utmos/model")),
    ]
    for repo_id, local_dir in uploads:
        print(f"\n[HF Upload] Preparing PRIVATE repo {repo_id} from {local_dir}...", flush=True)
        materialize_dir(local_dir)
        api.create_repo(repo_id=repo_id, repo_type="model", private=True, exist_ok=True)
        info = api.repo_info(repo_id=repo_id, repo_type="model")
        assert info.private is True, f"SAFETY ABORT: {repo_id} is NOT private!"
        t0 = time.time()
        api.upload_folder(folder_path=str(local_dir), repo_id=repo_id, repo_type="model")
        info2 = api.repo_info(repo_id=repo_id, repo_type="model")
        assert info2.private is True, f"SAFETY ABORT: {repo_id} privacy lost!"
        print(f"  [HF Upload] VERIFIED PRIVATE ({info2.private}) {repo_id} uploaded in {time.time()-t0:.1f}s!", flush=True)

    print("\n=== ALL STRESS TESTS & PRIVATE HF UPLOADS COMPLETE! ===", flush=True)


if __name__ == "__main__":
    main()
