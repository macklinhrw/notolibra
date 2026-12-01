"""60-second 5-way surgical diagnostic isolating the EXACT cause of vocal raspiness in Stage A.

Tests on `ib_opening`:
  1. Teacher 18L DiT + 4L PatchEncoder (isolates A2 4L PE)
  2. Exact training `teacher_full_trajectory_bf16` output `z_T[4]` decoded to audio (isolates teacher target!)
  3. Teacher-forced `dit_6l_mf_v2` (4-step & 2-step on clean history) vs Autoregressive (isolates exposure bias vs 6L capacity!)
  4. `dit_6l_mf_v2` NFE sweep (1, 2, 4, 8) + `dit_6l_mf_v1` NFE=8
  5. `dit_6l_mf_v2` with `optimize=True` (CachedDiTRunner) vs `optimize=False` (EagerDiTRunner)
"""

from __future__ import annotations

import json
import math
import sys
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("tgr-diag-rasp")
vol = modal.Volume.from_name("tts-tgr", create_if_missing=True)
VOL_ROOT = Path("/vol")

TEACHER_PATH = "/vol/runs/tgr_soar_v2/checkpoint-00001800/model"
STUDENT_V2_PATH = "/vol/mini_mf/dit_6l_mf_v2/final/model"
STUDENT_V1_PATH = "/vol/mini_mf/dit_6l_mf/final/model"
PE_4L_DIR = "/vol/mini_mf/patch_encoder_4l"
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

diag_image = (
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
    image=diag_image,
    gpu="H100",
    cpu=8,
    memory=32768,
    timeout=1200,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def run_diag() -> dict:
    import numpy as np
    import pyloudnorm as pyln
    import soundfile as sf
    import torch
    from einops import rearrange
    from safetensors.torch import load_file
    from scipy.signal import resample_poly
    from transformers import AutoFeatureExtractor, WavLMForXVector

    sys.path.insert(0, "/opt/mini_mf")
    from vocos_48k import Vocos48kCausal

    from dots_tts.models.dots_tts.model import DotsTtsModel
    from dots_tts.modules.backbone.encoder import VAESemanticEncoder
    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    out_dir = VOL_ROOT / "mini_mf" / "diag_rasp"
    out_dir.mkdir(parents=True, exist_ok=True)
    anchor_wav_path = VOL_ROOT / "dataset" / "anchors" / "master_anchor.wav"
    anchor_text = (VOL_ROOT / "dataset" / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()

    def norm_lufs(wav: np.ndarray) -> np.ndarray:
        meter = pyln.Meter(48000)
        l = meter.integrated_loudness(wav.astype(np.float64))
        if math.isfinite(l) and l > -60.0:
            wav = wav * (10.0 ** (max(-12.0, min(12.0, -20.0 - l)) / 20.0))
        mx = float(np.max(np.abs(wav)))
        if mx > 0.84:
            wav = wav * (0.84 / mx)
        return wav.astype(np.float32)

    vocos = Vocos48kCausal.from_pretrained(VOCOS_DIR, device="cuda").eval()
    wavs: dict[str, Path] = {}

    def save_lat(tag: str, lat: torch.Tensor, bv_inf):
        with torch.no_grad():
            w_bv = bv_inf.decode_latents(lat).float().cpu().squeeze().numpy()
            p_bv = out_dir / f"{tag}__bv.wav"
            sf.write(str(p_bv), norm_lufs(w_bv), 48000, subtype="PCM_16")
            wavs[f"{tag}__bv"] = p_bv

            w_vo = vocos.decode_latents(lat).float().cpu().squeeze().numpy()
            p_vo = out_dir / f"{tag}__vo.wav"
            sf.write(str(p_vo), norm_lufs(w_vo), 48000, subtype="PCM_16")
            wavs[f"{tag}__vo"] = p_vo

    # ------------------------------------------------------------------
    # TEST 1: Full Teacher 18L DiT (10-step CFG=1.05) + 24L PE vs 4L PE
    # ------------------------------------------------------------------
    print("[Diag 1] Teacher 18L DiT with 24L PE vs 4L PE...", flush=True)
    rt_t = DotsTtsRuntime.from_pretrained(TEACHER_PATH, precision="bfloat16", optimize=False, max_generate_length=512)
    bv_inf = rt_t.model._get_vocoder_inference()
    prepared = rt_t._prepare_inputs(text=IB_TEXT, prompt_audio_path=str(anchor_wav_path), prompt_text=anchor_text, template_name=None)

    seed_everything(42)
    t_lat_24 = torch.cat(
        [lp.float() for lp in rt_t.model._generate_latents_stream(prepared, precision="bfloat16", ode_method="euler", num_steps=10, guidance_scale=1.05, speaker_scale=1.5)],
        dim=1,
    )
    save_lat("1a_teacher_24l_pe", t_lat_24, bv_inf)

    # Swap in 4L PE into teacher!
    rt_t.model.config.PatchEncoder.num_layers = 4
    rt_t.model.core.config.PatchEncoder.num_layers = 4
    pe4 = VAESemanticEncoder(in_dim=rt_t.model.core.latent_dim, out_dim=rt_t.model.core.llm_hidden_size, config=rt_t.model.config)
    pe4.load_state_dict(load_file(str(Path(PE_4L_DIR) / "patch_encoder.safetensors"), device="cpu"), strict=True)
    rt_t.model.core.patch_encoder = pe4.to(device="cuda", dtype=torch.bfloat16).eval()
    rt_t.model._patch_encoder_inference = None

    seed_everything(42)
    t_lat_4 = torch.cat(
        [lp.float() for lp in rt_t.model._generate_latents_stream(prepared, precision="bfloat16", ode_method="euler", num_steps=10, guidance_scale=1.05, speaker_scale=1.5)],
        dim=1,
    )
    save_lat("1b_teacher_4l_pe", t_lat_4, bv_inf)

    # Also test Teacher 18L DiT with guidance_scale=0.0 (un-guided!)
    seed_everything(42)
    t_lat_cfg0 = torch.cat(
        [lp.float() for lp in rt_t.model._generate_latents_stream(prepared, precision="bfloat16", ode_method="euler", num_steps=10, guidance_scale=0.0, speaker_scale=1.5)],
        dim=1,
    )
    save_lat("1c_teacher_4l_pe_cfg0", t_lat_cfg0, bv_inf)

    del rt_t
    torch.cuda.empty_cache()

    # ------------------------------------------------------------------
    # TEST 2 & 3: Teacher-Forced Training Rollout (z_T[4] vs z_s4 vs z_s2)
    # Using a real val clip from /vol/dataset_v2/val.jsonl!
    # ------------------------------------------------------------------
    print("[Diag 2&3] Teacher-forced training rollout z_T[4] vs 6L student z_s4/z_s2 on real val clip...", flush=True)

    # Build a single training batch via upstream pipeline
    import yaml
    from dots_tts.config import app as app_config
    from dots_tts.data import builders as data_module

    teacher = DotsTtsModel.from_pretrained(TEACHER_PATH).to("cuda").eval()
    student = DotsTtsModel.from_pretrained(STUDENT_V2_PATH).to("cuda").eval()
    student.vocoder = teacher.vocoder
    student.xvector_extractor = teacher.xvector_extractor
    bv_inf2 = teacher._get_vocoder_inference()

    tmp_cfg = {
        "train_data": {
            "train_audio_sample_rate": 48000,
            "audio_samples_per_llm_token": 7680,
            "sources": [{"name": "v", "weight": 1.0, "pipeline": "basic", "adapter": {"class_name": "JsonlManifestSourceAdapter", "params": {"manifest_path": "/vol/dataset_v2/val.jsonl", "shuffle": False}}}],
            "num_tokens_per_epoch": 50000, "num_workers": 0, "pin_memory": False,
            "max_audio_seconds_in_batch": 30.0, "max_text_tokens_in_batch": 1536, "max_samples_per_batch": 1, "bucketing_pool_size": 8,
        },
        "train": {"pretrained_model_path": TEACHER_PATH, "output_dir": str(out_dir), "seed": 42, "learning_rate": 1e-5, "max_train_steps": 10},
        "loss": {"ce_weight": 0.0, "fm_weight": 1.0, "eos_weight": 0.0},
    }
    cp = out_dir / "diag_cfg.yaml"
    cp.write_text(yaml.safe_dump(tmp_cfg))
    acfg = app_config.load_config(str(cp))
    vds = data_module.build_validation_dataset(acfg.train_data, tokenizer=teacher.tokenizer, seed=42)
    vdl = data_module.build_validation_dataloader(vds, acfg.train_data, tokenizer=teacher.tokenizer)
    raw_b = None
    for b in vdl:
        if int(b["sample"].size(-1)) >= 48000 * 10:
            raw_b = {k: (v.to("cuda") if torch.is_tensor(v) else v) for k, v in b.items()}
            break
    assert raw_b is not None
    gt_wav = raw_b["sample"].detach().float().cpu().squeeze().numpy()
    sf.write(str(out_dir / "2a_val_gt_wav.wav"), norm_lufs(gt_wav), 48000, subtype="PCM_16")
    wavs["2a_val_gt_wav"] = out_dir / "2a_val_gt_wav.wav"

    with torch.no_grad():
        batch = student.prepare_training_batch(raw_b)
        proc = student.prepare_training_inputs(batch)
        lat_raw = proc["latents_sampled"]  # [1, T, 128]
        lat_lens = proc["latent_lengths"]
        lat_norm = teacher.core.io_helper.normalize(lat_raw).float()
        save_lat("2b_val_vae_roundtrip", lat_raw.float(), bv_inf2)

        def run_llm(core):
            pe_o = core.patch_encoder(lat_raw.to(core.patch_encoder.input_dtype), x_lens=lat_lens)
            emb = core.llm.get_input_embeddings()(proc["input_ids"]).clone()
            idx = batch["input_span_mask"][0].nonzero(as_tuple=False).squeeze(-1)
            emb[0, idx, :] = pe_o[0, : len(idx), :].to(emb.dtype)
            _, sm, _ = core.causal_helper.create_causal_mask_and_pos(seq_lens=proc["input_ids_lengths"], max_len=proc["input_ids"].size(1))
            h = core._llm_base_model()(inputs_embeds=emb, attention_mask=sm.long(), use_cache=False, return_dict=True).last_hidden_state
            return torch.where(batch["output_span_mask"].unsqueeze(-1), h, emb)

        with torch.autocast("cuda", dtype=torch.bfloat16):
            t_hid = run_llm(teacher.core).float()
            s_hid = run_llm(student.core).float()
            xv = proc["xvector"].float() * 1.5
            t_g = teacher.core.xvec_proj(xv)
            s_g = student.core.xvec_proj(xv)

        seed_everything(42)
        z0 = torch.randn_like(lat_norm)
        B = 1
        zero_m = torch.zeros(B, device="cuda", dtype=torch.bool)
        one_m = torch.ones(B, device="cuda", dtype=torch.bool)
        t_pre = teacher.core.io_helper.prepare_meanflow_inputs_for_dit(
            hiddens=t_hid, latents=lat_norm, latent_lens=lat_lens,
            hidden_proj=teacher.core.hidden_proj, latent_proj=teacher.core.latent_proj, noisy_proj=teacher.core.coordinate_proj,
            span_mask=batch["output_span_mask"], hidden_patch_size=1, latent_patch_size=4, cfg_mask=zero_m, noise_latents=z0,
        )
        t_upre = teacher.core.io_helper.prepare_meanflow_inputs_for_dit(
            hiddens=t_hid, latents=lat_norm, latent_lens=lat_lens,
            hidden_proj=teacher.core.hidden_proj, latent_proj=teacher.core.latent_proj, noisy_proj=teacher.core.coordinate_proj,
            span_mask=batch["output_span_mask"], hidden_patch_size=1, latent_patch_size=4, cfg_mask=one_m, noise_latents=z0,
        )
        s_pre = student.core.io_helper.prepare_meanflow_inputs_for_dit(
            hiddens=s_hid, latents=lat_norm, latent_lens=lat_lens,
            hidden_proj=student.core.hidden_proj, latent_proj=student.core.latent_proj, noisy_proj=student.core.coordinate_proj,
            span_mask=batch["output_span_mask"], hidden_patch_size=1, latent_patch_size=4, cfg_mask=zero_m, noise_latents=z0,
        )

        # Teacher 8-step CFG=1.05 rollout (exact training target z_T[4]!)
        z_t = z0.clone()
        for step in range(8):
            tv = torch.full((1,), step / 8.0, device="cuda")
            with torch.autocast("cuda", dtype=torch.bfloat16):
                fmc = teacher.core.io_helper.replace_noise_latents_in_fm_seq(t_pre, z_t, teacher.core.coordinate_proj)
                fmu = teacher.core.io_helper.replace_noise_latents_in_fm_seq(t_upre, z_t, teacher.core.coordinate_proj)
                vc = teacher.core.io_helper.get_dit_outputs(
                    teacher.core.velocity_field_predictor(x=fmc, timesteps=tv, pos_ids=t_pre["fm_pos_ids"], mask=t_pre["fm_seq_mask"], attn_mask=t_pre["fm_attn_mask"], g_cond=t_g),
                    t_pre["fm_prefix_lengths"], t_pre["fm_gen_lengths"], t_pre["fm_gen_patch_size"], 4,
                ).float()
                vu = teacher.core.io_helper.get_dit_outputs(
                    teacher.core.velocity_field_predictor(x=fmu, timesteps=tv, pos_ids=t_upre["fm_pos_ids"], mask=t_upre["fm_seq_mask"], attn_mask=t_upre["fm_attn_mask"], g_cond=torch.zeros_like(t_g)),
                    t_upre["fm_prefix_lengths"], t_upre["fm_gen_lengths"], t_upre["fm_gen_patch_size"], 4,
                ).float()
            v = rearrange(vc + 1.05 * (vc - vu), "n p d -> (n p) d").unsqueeze(0)
            z_t = z_t + v * (1.0 / 8.0)
        save_lat("2c_teacher_forced_zT_8step", teacher.core.io_helper.denormalize(z_t), bv_inf2)

        # Student 6L v2 teacher-forced 4-step & 2-step!
        for nfe in (4, 2):
            zs = z0.clone()
            for step in range(nfe):
                tv = torch.full((1,), step / float(nfe), device="cuda")
                dtv = torch.full((1,), 1.0 / float(nfe), device="cuda")
                with torch.autocast("cuda", dtype=torch.bfloat16):
                    fms = student.core.io_helper.replace_noise_latents_in_fm_seq(s_pre, zs, student.core.coordinate_proj)
                    vs = student.core.io_helper.get_dit_outputs(
                        student.core.velocity_field_predictor(x=fms, timesteps=tv, duration=dtv, pos_ids=s_pre["fm_pos_ids"], mask=s_pre["fm_seq_mask"], attn_mask=s_pre["fm_attn_mask"], g_cond=s_g),
                        s_pre["fm_prefix_lengths"], s_pre["fm_gen_lengths"], s_pre["fm_gen_patch_size"], 4,
                    ).float()
                v = rearrange(vs, "n p d -> (n p) d").unsqueeze(0)
                zs = zs + v * (1.0 / float(nfe))
            mse_vs_t = float(((zs - z_t) ** 2).mean().item())
            print(f"  [Diag 3] Teacher-forced student nfe={nfe} MSE vs z_T = {mse_vs_t:.4f}", flush=True)
            save_lat(f"3_student_v2_teacher_forced_nfe{nfe}", student.core.io_helper.denormalize(zs), bv_inf2)

    del teacher, student
    torch.cuda.empty_cache()

    # ------------------------------------------------------------------
    # TEST 4 & 5: Autoregressive student v2 NFE=1,2,4,8 AND optimize=True vs False
    # ------------------------------------------------------------------
    print("[Diag 4&5] Student v2 autoregressive NFE sweep + optimize=True...", flush=True)
    rt_s = DotsTtsRuntime.from_pretrained(STUDENT_V2_PATH, precision="bfloat16", optimize=False, max_generate_length=512)
    bv_inf3 = rt_s.model._get_vocoder_inference()
    prep_s = rt_s._prepare_inputs(text=IB_TEXT, prompt_audio_path=str(anchor_wav_path), prompt_text=anchor_text, template_name=None)
    for nfe in (1, 2, 4, 8):
        seed_everything(42)
        lat_s = torch.cat(
            [lp.float() for lp in rt_s.model._generate_latents_stream(prep_s, precision="bfloat16", ode_method="euler", num_steps=nfe, guidance_scale=0.0, speaker_scale=1.5)],
            dim=1,
        )
        save_lat(f"4_student_v2_ar_nfe{nfe}", lat_s, bv_inf3)
    del rt_s
    torch.cuda.empty_cache()

    # Test optimize=True (CachedDiTRunner) at NFE=4!
    rt_opt = DotsTtsRuntime.from_pretrained(STUDENT_V2_PATH, precision="bfloat16", optimize=True, max_generate_length=512, warmup_on_optimize=False)
    bv_inf4 = rt_opt.model._get_vocoder_inference()
    prep_o = rt_opt._prepare_inputs(text=IB_TEXT, prompt_audio_path=str(anchor_wav_path), prompt_text=anchor_text, template_name=None)
    seed_everything(42)
    lat_o = torch.cat(
        [lp.float() for lp in rt_opt.model._generate_latents_stream(prep_o, precision="bfloat16", ode_method="euler", num_steps=4, guidance_scale=0.0, speaker_scale=1.5)],
        dim=1,
    )
    save_lat("5_student_v2_ar_optTrue_nfe4", lat_o, bv_inf4)
    del rt_opt
    torch.cuda.empty_cache()

    # Score ALL clips with UTMOS + WavLM-SV!
    print("[Diag] Scoring UTMOS + WavLM-SV...", flush=True)
    fe = AutoFeatureExtractor.from_pretrained("microsoft/wavlm-base-plus-sv")
    wavlm = WavLMForXVector.from_pretrained("microsoft/wavlm-base-plus-sv").to("cuda").eval()
    utmos = torch.hub.load("tarepan/SpeechMOS:v1.2.0", "utmos22_strong", trust_repo=True).to("cuda").eval()

    def embed(w48: np.ndarray) -> np.ndarray:
        w16 = resample_poly(w48, 1, 3).astype(np.float32)
        inp = fe(w16, sampling_rate=16000, return_tensors="pt").to("cuda")
        with torch.no_grad():
            e = wavlm(**inp).embeddings[0].float().cpu().numpy()
        return e / (np.linalg.norm(e) + 1e-12)

    anc_w, _ = sf.read(str(anchor_wav_path), dtype="float32")
    anc_e = embed(anc_w)

    scores = {}
    for tag, p in sorted(wavs.items()):
        w48, _ = sf.read(str(p), dtype="float32")
        w16 = resample_poly(w48, 1, 3).astype(np.float32)
        with torch.no_grad():
            u = float(utmos(torch.from_numpy(w16).unsqueeze(0).to("cuda"), sr=16000).item())
        sim = float(np.dot(embed(w48), anc_e))
        scores[tag] = {"utmos": round(u, 3), "wavlm_sim": round(sim, 4), "dur_s": round(len(w48) / 48000.0, 2)}
        print(f"  {tag:38s} | UTMOS={u:.3f} | WavLM={sim:.4f} | {len(w48)/48000:.1f}s", flush=True)

    (out_dir / "diag_scores.json").write_text(json.dumps(scores, indent=2), encoding="utf-8")
    vol.commit()
    return scores


@app.local_entrypoint()
def main():
    res = run_diag.remote()
    out_p = SCRIPT_DIR / "out" / "mini_mf" / "diag_rasp_scores.json"
    out_p.parent.mkdir(parents=True, exist_ok=True)
    out_p.write_text(json.dumps(res, indent=2), encoding="utf-8")
    print("\n=== DIAGNOSTIC SCORECARD ===")
    for k, v in sorted(res.items()):
        print(f"  {k:38s} | UTMOS={v['utmos']:.3f} | WavLM={v['wavlm_sim']:.4f}")
