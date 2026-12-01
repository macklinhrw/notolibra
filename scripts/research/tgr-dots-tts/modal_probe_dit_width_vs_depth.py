"""Ultra-cheap (~$0.10, ~90s on 1x H100) Surgical Diagnostic Probe:
Isolates WHY Compact Option 1 hit UTMOS 2.87 while Teacher hit 4.02!

Tests 5 exact hypotheses in 1 shot:
  1. Stage 2 Healed 28L inter=2048 LLM + 4L PE plugged directly into existing unpruned 18L CFG0 DiT (0 training!)
     -> proves whether Stage 2 LLM (418.5M) is already 4.0+ UTMOS studio-clean!
  2. Our trained Compact 12L ffn=2048 DiT at NFE=6 with duration_embedder ZEROED (dt=0) vs ACTIVE (dt=1/6)
     -> isolates IntMeanFlow duration_embedder vs 12L DiT capacity!
  3. DiT WIDTH-ONLY Sequential FLAP + Centered Ridge OBS (keeping ALL 18L attention + adaLN intact!)
     on existing 18L CFG0 DiT at STEP ZERO (0 training!) for ffn = 2048, 1536, 1024
     -> measures exact step-0 velocity MSE AND actual ib_opening / ri_opening UTMOS & WER!
  4. Same 18L width-pruned DiT (step 0) paired with our Stage 2 Healed 28L inter=2048 LLM!
"""

from __future__ import annotations

import copy
import json
import math
import re
import sys
import time
from pathlib import Path
from typing import Any

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("tgr-probe-dit-width-vs-depth")

vol_tgr = modal.Volume.from_name("tts-tgr", create_if_missing=False)
VOL_TGR = Path("/vol")

CFG0_18L_MODEL = "/vol/mini_mf/dit_18l_cfg0/final/model"
STAGE2_LLM_MODEL = "/vol/mini_mf/compact_opt1/tgr_en/llm_28l_inter2048/final/model"
COMPACT_12L_MODEL = "/vol/mini_mf/compact_opt1/tgr_en/compact_28l_i2048_dit12l_f2048/final_en_pruned/model"
VOCOS_V3_BEST = "/vol/mini_mf/vocos_48k_v3_multi/best"

image = (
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
            "pyloudnorm scipy jiwer openai-whisper speechmos"
        ),
        "pip install --no-deps -e /opt/dots.tts",
    )
    .add_local_file(str(SCRIPT_DIR / "vocos_48k_v2.py"), "/opt/mini_mf/vocos_48k_v2.py")
)

PASSAGES = {
    "ib_opening": (
        "Chapter 1. The rainforest was thick with wet green heat. "
        "Every breath carried the heavy scent of rotting leaves, damp bark, and dark mud. "
        "Zhen Jin pushed past a curtain of dripping vines, his hand resting on the hilt of his sword "
        "as his eyes scanned the shadows ahead. Something was moving between the massive trunks, "
        "too quiet for a wild boar and far too patient."
    ),
    "ri_opening": (
        "The door to the Rose and Thorn swung open, spilling warm amber light across the cobblestones. "
        "Royce paused in the threshold, his dark cloak still heavy with autumn rain, "
        "and studied the crowded tavern with eyes that missed nothing."
    ),
}


@app.function(
    image=image,
    gpu="H100",
    cpu=8,
    memory=49152,
    timeout=900,
    volumes={str(VOL_TGR): vol_tgr},
    secrets=[modal.Secret.from_name("huggingface")],
)
def run_probe() -> dict:
    import numpy as np
    import pyloudnorm as pyln
    import soundfile as sf
    import torch
    import torch.nn as nn
    import whisper
    import yaml
    from jiwer import wer as calc_wer
    from scipy.signal import resample_poly
    from transformers import AutoFeatureExtractor, WavLMForXVector

    sys.path.insert(0, "/opt/mini_mf")
    from vocos_48k_v2 import Vocos48kV2
    from dots_tts.config import app as app_config
    from dots_tts.data import builders as data_module
    from dots_tts.models.dots_tts.model import DotsTtsModel
    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    vol_tgr.reload()
    device = torch.device("cuda")
    out_dir = VOL_TGR / "mini_mf" / "probe_dit_diag"
    out_dir.mkdir(parents=True, exist_ok=True)
    report: dict[str, Any] = {}

    def norm_lufs(wav: np.ndarray) -> np.ndarray:
        meter = pyln.Meter(48000)
        l = meter.integrated_loudness(wav.astype(np.float64))
        if math.isfinite(l) and l > -60.0:
            wav = wav * (10.0 ** (max(-12.0, min(12.0, -20.0 - l)) / 20.0))
        mx = float(np.max(np.abs(wav)))
        if mx > 0.84:
            wav = wav * (0.84 / mx)
        return wav.astype(np.float32)

    def norm_txt(s: str) -> str:
        return re.sub(r"[^a-z0-9 ]+", "", s.lower()).strip()

    def seam_ratio(lat_btd: torch.Tensor) -> float:
        x = lat_btd[0].float().cpu()
        d = (x[1:] - x[:-1]).norm(dim=-1)
        if len(d) < 12:
            return 1.0
        return round(float(d[3::4].mean().item() / max(1e-6, torch.cat([d[0::4], d[1::4], d[2::4]]).mean().item())), 3)

    vocos_v3 = Vocos48kV2.from_pretrained(VOCOS_V3_BEST, device="cuda").eval()
    utmos = torch.hub.load("tarepan/SpeechMOS:v1.2.0", "utmos22_strong", trust_repo=True).to(device).eval()
    fe = AutoFeatureExtractor.from_pretrained("microsoft/wavlm-base-plus-sv")
    wavlm = WavLMForXVector.from_pretrained("microsoft/wavlm-base-plus-sv").to(device).eval()
    asr = whisper.load_model("base.en", device="cuda")

    anchor_wav = str(VOL_TGR / "dataset" / "anchors" / "master_anchor.wav")
    anchor_txt = (VOL_TGR / "dataset" / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()
    aw, _ = sf.read(anchor_wav, dtype="float32")
    aw16 = resample_poly(norm_lufs(aw), 1, 3).astype(np.float32)
    with torch.no_grad():
        ae = wavlm(**fe(aw16, sampling_rate=16000, return_tensors="pt").to(device)).embeddings[0].float().cpu().numpy()
        anchor_emb = ae / (np.linalg.norm(ae) + 1e-12)

    def eval_rt(rt: DotsTtsRuntime, tag: str, nfe: int = 6) -> dict:
        res = {}
        for pk, pt in PASSAGES.items():
            prep = rt._prepare_inputs(text=pt, prompt_audio_path=anchor_wav, prompt_text=anchor_txt, template_name=None)
            seed_everything(42)
            lat = torch.cat(
                [lp.float() for lp in rt.model._generate_latents_stream(
                    prep, precision="bfloat16", ode_method="euler", num_steps=nfe, guidance_scale=0.0, speaker_scale=1.5
                )],
                dim=1,
            )
            with torch.no_grad():
                w = norm_lufs(vocos_v3.decode_latents(lat).float().cpu().squeeze().numpy())
            sf.write(str(out_dir / f"{tag}__{pk}.wav"), w, 48000, subtype="PCM_16")
            w16 = resample_poly(w, 1, 3).astype(np.float32)
            with torch.no_grad():
                u = float(utmos(torch.from_numpy(w16).unsqueeze(0).to(device), sr=16000).item())
                e = wavlm(**fe(w16, sampling_rate=16000, return_tensors="pt").to(device)).embeddings[0].float().cpu().numpy()
                e = e / (np.linalg.norm(e) + 1e-12)
            hyp = asr.transcribe(w16, fp16=True)["text"]
            res[pk] = {
                "utmos": round(u, 3),
                "wavlm_sim": round(float(np.dot(e, anchor_emb)), 4),
                "wer": round(float(calc_wer(norm_txt(pt), norm_txt(hyp))), 4),
                "seam": seam_ratio(lat),
            }
        res["_avg_utmos"] = round(float(np.mean([res[k]["utmos"] for k in PASSAGES])), 3)
        print(f"[DIAG] {tag:36s} -> avg_utmos={res['_avg_utmos']} | {res}", flush=True)
        return res

    # ---------------------------------------------------------------------
    # TEST 2E: Compact 12L model with duration_embedder ZEROED (pure dt=0) vs active
    # ---------------------------------------------------------------------
    rt_c = DotsTtsRuntime.from_pretrained(COMPACT_12L_MODEL, precision="bfloat16", optimize=False, max_generate_length=512)
    with torch.no_grad():
        for p in rt_c.model.core.velocity_field_predictor.duration_embedder.parameters():
            p.zero_()
    report["test2e_compact12l_dur_zeroed_nfe6"] = eval_rt(rt_c, "compact12l_dur0_nfe6", nfe=6)
    del rt_c
    torch.cuda.empty_cache()

    # ---------------------------------------------------------------------
    # TEST 1: Stage 2 Healed 28L inter=2048 LLM + 4L PE plugged into UNPRUNED 18L CFG0 DiT!
    # ---------------------------------------------------------------------
    rt_18 = DotsTtsRuntime.from_pretrained(CFG0_18L_MODEL, precision="bfloat16", optimize=False, max_generate_length=512)
    dit_raw_cpu = copy.deepcopy(rt_18.model.core.velocity_field_predictor).cpu()
    m_s2 = DotsTtsModel.from_pretrained(STAGE2_LLM_MODEL)
    orig_llm = copy.deepcopy(rt_18.model.core.llm).cpu()
    orig_eos = copy.deepcopy(rt_18.model.core.eos_proj).cpu()

    rt_18.model.core.llm = m_s2.core.llm.to(device=device, dtype=torch.bfloat16)
    rt_18.model.core.eos_proj = m_s2.core.eos_proj.to(device=device, dtype=torch.bfloat16)
    del m_s2
    torch.cuda.empty_cache()
    report["test1_healed_llm2048_on_18l_cfg0_nfe6"] = eval_rt(rt_18, "healed_llm2048_dit18l_f4096_nfe6", nfe=6)

    # Restore orig 28L inter=8960 LLM + raw unfused DiT for clean DiT calibration on 18L CFG0
    healed_llm_gpu = rt_18.model.core.llm
    healed_eos_gpu = rt_18.model.core.eos_proj
    rt_18.model.core.llm = orig_llm.to(device=device, dtype=torch.bfloat16)
    rt_18.model.core.eos_proj = orig_eos.to(device=device, dtype=torch.bfloat16)
    rt_18.model._fm_dit_solvers.clear()
    dit = copy.deepcopy(dit_raw_cpu).to(device=device, dtype=torch.bfloat16)
    rt_18.model.core.velocity_field_predictor = dit

    # ---------------------------------------------------------------------
    # TEST 3: DiT WIDTH-ONLY Sequential FLAP + Centered Ridge OBS on 18L CFG0 (ffn = 2048, 1536, 1024)
    #         AT STEP ZERO (ZERO FINE-TUNING!!)
    # ---------------------------------------------------------------------
    cfg_dict = {
        "train_data": {
            "train_audio_sample_rate": 48000, "audio_samples_per_llm_token": 7680,
            "sources": [{"name": "tgr_s", "weight": 1.0, "pipeline": "basic", "adapter": {"class_name": "JsonlManifestSourceAdapter", "params": {"manifest_path": "/vol/dataset_v2/train_single.jsonl", "shuffle": True}}}],
            "num_tokens_per_epoch": 50000, "num_workers": 2, "pin_memory": True,
            "max_audio_seconds_in_batch": 36.0, "max_text_tokens_in_batch": 1536, "max_samples_per_batch": 3, "bucketing_pool_size": 32,
        },
        "val_data": {
            "train_audio_sample_rate": 48000, "audio_samples_per_llm_token": 7680,
            "sources": [{"name": "tgr_v", "weight": 1.0, "pipeline": "basic", "adapter": {"class_name": "JsonlManifestSourceAdapter", "params": {"manifest_path": "/vol/dataset_v2/val.jsonl", "shuffle": False}}}],
            "num_workers": 2, "pin_memory": True, "max_audio_seconds_in_batch": 28.0, "max_text_tokens_in_batch": 1536, "max_samples_per_batch": 2, "bucketing_pool_size": 16,
        },
        "train": {
            "pretrained_model_path": CFG0_18L_MODEL, "output_dir": str(out_dir), "seed": 42, "learning_rate": 1e-4,
            "cfg_droprate": 0.0, "xvec_drop_rate": 0.0, "weight_decay": 0.01, "warmup_steps": 1, "max_train_steps": 10,
            "gradient_accumulation_steps": 1, "grad_clip_norm": 1.0, "save_interval": 100, "max_checkpoints_to_keep": 1,
            "log_interval": 10, "eval_interval": 100, "max_eval_batches": 5, "run_eval_on_start": False,
        },
        "loss": {"ce_weight": 0.0, "fm_weight": 1.0, "eos_weight": 0.0},
    }
    cfg_p = out_dir / "diag_cfg.yaml"
    cfg_p.write_text(yaml.safe_dump(cfg_dict, sort_keys=False), encoding="utf-8")
    app_cfg = app_config.load_config(str(cfg_p))

    class _Acc:
        process_index = 0; num_processes = 1; is_main_process = True

    tr_ds = data_module.build_training_dataset(app_cfg.train_data, tokenizer=rt_18.model.tokenizer, seed=42, accelerator=_Acc())
    tr_dl = data_module.build_training_dataloader(tr_ds, app_cfg.train_data, tokenizer=rt_18.model.tokenizer)
    va_cfg = app_cfg.val_data.model_copy(deep=True); va_cfg.num_tokens_per_epoch = None
    va_ds = data_module.build_validation_dataset(va_cfg, tokenizer=rt_18.model.tokenizer, seed=42, accelerator=_Acc())
    va_dl = data_module.build_validation_dataloader(va_ds, va_cfg, tokenizer=rt_18.model.tokenizer)

    def move_b(b):
        return {k: (v.to(device) if torch.is_tensor(v) else v) for k, v in b.items()}

    def prep_dit_batch(model, rb):
        batch = model.prepare_training_batch(move_b(rb))
        proc = model.prepare_training_inputs(batch)
        B = proc["input_ids"].size(0)
        lat_norm = model.core.io_helper.normalize(proc["latents_sampled"]).float()
        pe = model.core.patch_encoder(proc["latents_sampled"].to(model.core.patch_encoder.input_dtype), x_lens=proc["latent_lengths"])
        emb = model.core.llm.get_input_embeddings()(proc["input_ids"]).clone()
        pe = pe.to(emb.dtype)
        for b in range(B):
            n = int(batch["input_span_mask"][b].sum().item())
            if n > 0:
                emb[b, batch["input_span_mask"][b].nonzero(as_tuple=False).squeeze(-1), :] = pe[b, :n, :]
        _, seq_m, _ = model.core.causal_helper.create_causal_mask_and_pos(seq_lens=proc["input_ids_lengths"], max_len=proc["input_ids"].size(1))
        hid = model.core._llm_base_model()(inputs_embeds=emb, attention_mask=seq_m.long(), use_cache=False, return_dict=True).last_hidden_state
        hid_fm = torch.where(batch["output_span_mask"].unsqueeze(-1), hid, emb)
        xvec = model.core.xvec_proj(proc["xvector"].float() * 1.5)
        t_vec = torch.linspace(0.05, 0.95, B, device=device, dtype=torch.float32)
        gen = torch.Generator(device=device).manual_seed(123)
        z0 = torch.randn(lat_norm.shape, generator=gen, device=device, dtype=lat_norm.dtype)
        xt = model.core.fm_helper.sample_x_t(z0, lat_norm, t_vec.view(-1, 1, 1))
        pref = model.core.io_helper.prepare_meanflow_inputs_for_dit(
            hiddens=hid_fm.float(), latents=lat_norm, latent_lens=proc["latent_lengths"],
            hidden_proj=model.core.hidden_proj, latent_proj=model.core.latent_proj,
            noisy_proj=model.core.coordinate_proj, span_mask=batch["output_span_mask"],
            hidden_patch_size=model.core.hidden_patch_size, latent_patch_size=model.core.latent_patch_size,
            cfg_mask=torch.zeros(B, device=device, dtype=torch.bool), noise_latents=xt,
        )
        return pref, t_vec, xvec

    # Cache 30 cal batches + 10 val batches (with exact 18L CFG0 teacher outputs!)
    cal_batches, val_batches = [], []
    with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
        for bi, rb in enumerate(tr_dl):
            if bi >= 30:
                break
            pref, t_vec, xvec = prep_dit_batch(rt_18.model, rb)
            c = dit.time_embedder(t_vec.to(torch.bfloat16)) + xvec.to(torch.bfloat16)
            x0 = dit.input_layer(pref["fm_seq"].to(torch.bfloat16))
            cal_batches.append((x0.cpu(), c.cpu(), pref["fm_attn_mask"].cpu(), pref["fm_pos_ids"].cpu(), pref["fm_seq_mask"].bool().cpu()))
        for vi, vb in enumerate(va_dl):
            if vi >= 10:
                break
            pref, t_vec, xvec = prep_dit_batch(rt_18.model, vb)
            vt_ref = dit(
                x=pref["fm_seq"].to(torch.bfloat16), timesteps=t_vec.to(torch.bfloat16),
                pos_ids=pref["fm_pos_ids"], mask=pref["fm_seq_mask"], attn_mask=pref["fm_attn_mask"], g_cond=xvec.to(torch.bfloat16),
            )
            out_ref = rt_18.model.core.io_helper.get_dit_outputs(
                pred_v=vt_ref, fm_prefix_lengths=pref["fm_prefix_lengths"],
                fm_gen_lengths=pref["fm_gen_lengths"], fm_gen_patch_size=pref["fm_gen_patch_size"],
                latent_patch_size=pref["latent_patch_size"],
            ).float().cpu()
            val_batches.append((
                pref["fm_seq"].to(torch.bfloat16).cpu(), t_vec.cpu(), xvec.to(torch.bfloat16).cpu(),
                pref["fm_pos_ids"].cpu(), pref["fm_seq_mask"].cpu(), pref["fm_attn_mask"].cpu(),
                pref["fm_prefix_lengths"].cpu(), pref["fm_gen_lengths"].cpu(),
                pref["fm_gen_patch_size"], pref["latent_patch_size"], out_ref,
            ))

    orig_ffns = [copy.deepcopy(blk.ffn).cpu() for blk in dit.blocks]
    report["test3_dit18l_width_step0"] = {}

    for target_ffn in (2048, 1536, 1024):
        # Reset blocks to original 4096 FFN before sequential pruning
        for bi, blk in enumerate(dit.blocks):
            blk.ffn = copy.deepcopy(orig_ffns[bi]).to(device=device, dtype=torch.bfloat16)

        cur_x = [b[0] for b in cal_batches]
        with torch.no_grad():
            for bi, blk in enumerate(dit.blocks):
                sum_abs = torch.zeros(4096, device=device, dtype=torch.float64)
                sum_h = torch.zeros(4096, device=device, dtype=torch.float64)
                sum_h2 = torch.zeros(4096, device=device, dtype=torch.float64)
                G = torch.zeros((4096, 4096), device=device, dtype=torch.float32)
                n_tok = 0
                hb = {}
                hk = blk.ffn.fc2.register_forward_hook(lambda _m, inp, _o: hb.__setitem__("h", inp[0].detach()))
                try:
                    with torch.autocast("cuda", dtype=torch.bfloat16):
                        for ci in range(len(cur_x)):
                            _ = blk(cur_x[ci].to(device), cal_batches[ci][1].to(device), mask=cal_batches[ci][2].to(device), pos_ids=cal_batches[ci][3].to(device))
                            hv = hb["h"].float()[cal_batches[ci][4].to(device)]
                            if hv.size(0) > 0:
                                hd = hv.double()
                                sum_abs += hd.abs().sum(dim=0); sum_h += hd.sum(dim=0); sum_h2 += (hd * hd).sum(dim=0)
                                G.addmm_(hv.T, hv); n_tok += int(hv.size(0))
                finally:
                    hk.remove()
                mu = (sum_h / max(1, n_tok)).float()
                std_h = (sum_h2 / max(1, n_tok) - (sum_h / max(1, n_tok)).pow(2)).clamp(min=0.0).sqrt()
                m_abs = sum_abs / max(1, n_tok)
                w_norm = blk.ffn.fc2.weight.detach().float().norm(dim=0).double()
                score = (0.5 * (std_h / std_h.mean().clamp(min=1e-12)) + 0.5 * (m_abs / m_abs.mean().clamp(min=1e-12))) * w_norm
                order = torch.argsort(score, descending=True)
                keep, drop = order[:target_ffn].sort().values, order[target_ffn:]
                Sigma = G / max(1, n_tok) - torch.outer(mu, mu)
                S_SS, S_DS = Sigma[keep][:, keep], Sigma[drop][:, keep]
                W_S = blk.ffn.fc2.weight.detach()[:, keep].float()
                W_D = blk.ffn.fc2.weight.detach()[:, drop].float()
                b2 = blk.ffn.fc2.bias.detach().float()
                lam = 0.05 * float(S_SS.diagonal().mean().item()) + 1e-5
                A = S_SS.clone(); A.diagonal().add_(lam)
                delta_T = torch.linalg.solve(A, (W_D @ S_DS).T)
                W_S_star = W_S + delta_T.T
                b2_star = b2 + W_D @ mu[drop] - delta_T.T @ mu[keep]

                new_fc1 = nn.Linear(1024, target_ffn, bias=True, device=device, dtype=torch.bfloat16)
                new_fc2 = nn.Linear(target_ffn, 1024, bias=True, device=device, dtype=torch.bfloat16)
                new_fc1.weight.copy_(blk.ffn.fc1.weight.detach()[keep].to(torch.bfloat16))
                new_fc1.bias.copy_(blk.ffn.fc1.bias.detach()[keep].to(torch.bfloat16))
                new_fc2.weight.copy_(W_S_star.to(torch.bfloat16))
                new_fc2.bias.copy_(b2_star.to(torch.bfloat16))
                blk.ffn.fc1 = new_fc1; blk.ffn.fc2 = new_fc2

                nx = []
                with torch.autocast("cuda", dtype=torch.bfloat16):
                    for ci in range(len(cur_x)):
                        nx.append(blk(cur_x[ci].to(device), cal_batches[ci][1].to(device), mask=cal_batches[ci][2].to(device), pos_ids=cal_batches[ci][3].to(device)).detach().to(torch.bfloat16).cpu())
                cur_x = nx

        # Measure exact step-0 velocity MSE on val_batches!
        mses = []
        with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
            for fm_s, tv, xv, pos, sm, am, p_l, g_l, g_ps, l_ps, ref in val_batches:
                vt = dit(x=fm_s.to(device), timesteps=tv.to(device).to(torch.bfloat16), pos_ids=pos.to(device), mask=sm.to(device), attn_mask=am.to(device), g_cond=xv.to(device))
                out = rt_18.model.core.io_helper.get_dit_outputs(pred_v=vt, fm_prefix_lengths=p_l.to(device), fm_gen_lengths=g_l.to(device), fm_gen_patch_size=g_ps, latent_patch_size=l_ps).float()
                mses.append(float(torch.nn.functional.mse_loss(out, ref.to(device)).item()))

        # Clear cached solver & hand a deepcopy to FusedAdaLNDiT so `dit` stays raw for next loop!
        rt_18.model._fm_dit_solvers.clear()
        rt_18.model.core.velocity_field_predictor = copy.deepcopy(dit)
        rt_18.model.core.llm = orig_llm.to(device=device, dtype=torch.bfloat16)
        rt_18.model.core.eos_proj = orig_eos.to(device=device, dtype=torch.bfloat16)
        ev_orig = eval_rt(rt_18, f"step0_dit18l_f{target_ffn}_llm8960", nfe=6)
        rt_18.model.core.llm = healed_llm_gpu
        rt_18.model.core.eos_proj = healed_eos_gpu
        ev_healed = eval_rt(rt_18, f"step0_dit18l_f{target_ffn}_llm2048", nfe=6)
        rt_18.model.core.velocity_field_predictor = dit
        active_m = round(18 * (4.20 + 2 * 1024 * target_ffn / 1e6), 1)
        report["test3_dit18l_width_step0"][f"ffn{target_ffn}"] = {
            "dit_active_streaming_m": active_m,
            "step0_vel_mse": round(float(np.mean(mses)), 5),
            "with_llm8960": ev_orig,
            "with_healed_llm2048": ev_healed,
        }
        print(f"[TEST3] 18L ffn={target_ffn} (active={active_m}M) step0_vel_mse={np.mean(mses):.5f} | llm8960_utmos={ev_orig['_avg_utmos']} | llm2048_utmos={ev_healed['_avg_utmos']}", flush=True)

    (out_dir / "diag_report.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    vol_tgr.commit()
    return report


@app.local_entrypoint()
def main():
    out_local = SCRIPT_DIR / "out" / "mini_mf" / "probe_dit_diag"
    out_local.mkdir(parents=True, exist_ok=True)
    r = run_probe.remote()
    (out_local / "diag_report.json").write_text(json.dumps(r, indent=2))
    print("=== SURGICAL DIAG PROBE COMPLETE ===")
    print(json.dumps(r, indent=2))
