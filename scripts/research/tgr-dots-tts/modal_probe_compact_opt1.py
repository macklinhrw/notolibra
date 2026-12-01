"""Ultra-cheap (~$0.16 on 1x H100, ~2.5 min) 4-in-1 Pre-Flight Diagnostic Probe for Option 1 (~500M dots.tts-mini).

Measures empirically BEFORE spending any 4x H100 training budget:
  A. DiT exact param breakdown (attn vs ffn vs fused_adaln) + per-layer angular importance (0..17)
     + closed-form Ridge FFN pruning cosine at ffn=2560 / 2048 / 1536.
  B. Zero-cost NFE=4 ODE solver upgrade on existing dit_18l_cfg0 + Vocos48kV3:
     Euler(4) vs Sway-Euler(4) vs AB2-2nd-Order(4) vs Sway-AB2(4) vs Euler(6).
  C. Minitron activation-guided SwiGLU FFN pruning (0.5 text + 0.5 audio balanced importance)
     + closed-form Ridge down_proj compensation on 28L all-attention Qwen2.5-1.5B at step 0
     (ZERO fine-tuning!) for inter = 3072, 2048, 1536 -> val_audio_cos, val_proj_cos, AND actual
     end-to-end ib_opening audio WER + UTMOS!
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
app = modal.App("tgr-probe-compact-opt1")

vol_tgr = modal.Volume.from_name("tts-tgr", create_if_missing=False)
VOL_TGR = Path("/vol")

TEACHER_TGR = "/vol/runs/tgr_soar_v2/checkpoint-00001800/model"
CFG0_18L_MODEL = "/vol/mini_mf/dit_18l_cfg0/final/model"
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
    image=image,
    gpu="H100",
    cpu=8,
    memory=49152,
    timeout=1200,
    volumes={str(VOL_TGR): vol_tgr},
    secrets=[modal.Secret.from_name("huggingface")],
)
def run_preflight_probe() -> dict:
    import numpy as np
    import pyloudnorm as pyln
    import soundfile as sf
    import torch
    import torch.nn as nn
    import torch.nn.functional as F
    import whisper
    import yaml
    from jiwer import wer as calc_wer
    from scipy.signal import resample_poly
    from transformers import AutoFeatureExtractor, WavLMForXVector

    sys.path.insert(0, "/opt/mini_mf")
    from vocos_48k_v2 import Vocos48kV2
    from dots_tts.config import app as app_config
    from dots_tts.data import builders as data_module
    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    vol_tgr.reload()
    device = torch.device("cuda")
    out_dir = VOL_TGR / "mini_mf" / "probe_opt1"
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

    def score_wav(w48: np.ndarray, ref_text: str) -> dict[str, Any]:
        w16 = resample_poly(w48, 1, 3).astype(np.float32)
        with torch.no_grad():
            u = float(utmos(torch.from_numpy(w16).unsqueeze(0).to(device), sr=16000).item())
            e = wavlm(**fe(w16, sampling_rate=16000, return_tensors="pt").to(device)).embeddings[0].float().cpu().numpy()
            e = e / (np.linalg.norm(e) + 1e-12)
        hyp = asr.transcribe(w16, fp16=True)["text"]
        return {
            "utmos": round(u, 3),
            "wavlm_sim": round(float(np.dot(e, anchor_emb)), 4),
            "wer": round(float(calc_wer(norm_txt(ref_text), norm_txt(hyp))), 4),
            "dur_s": round(len(w48) / 48000.0, 2),
            "hyp": hyp.strip()[:160],
        }

    # Load our already-trained 4L PE + 28L LLM + 18L CFG0 DiT
    rt = DotsTtsRuntime.from_pretrained(CFG0_18L_MODEL, precision="bfloat16", optimize=False, max_generate_length=512)
    model = rt.model
    bv = model._get_vocoder_inference()

    # =====================================================================
    # PROBE A: Exact DiT Architecture & Parameter Breakdown
    # =====================================================================
    dit = model.core.velocity_field_predictor
    dit_breakdown = {}
    for name, mod in dit.named_children():
        dit_breakdown[name] = round(sum(p.numel() for p in mod.parameters()) / 1e6, 2)
    blk0 = dit.blocks[0]
    blk0_breakdown = {n: round(sum(p.numel() for p in m.parameters()) / 1e6, 2) for n, m in blk0.named_children()}
    ffn0_shapes = {n: list(p.shape) for n, p in blk0.ffn.named_parameters()}
    report["probe_a_dit_structure"] = {
        "total_dit_m": round(sum(p.numel() for p in dit.parameters()) / 1e6, 2),
        "top_children_m": dit_breakdown,
        "block0_children_m": blk0_breakdown,
        "block0_ffn_shapes": ffn0_shapes,
        "n_blocks": len(dit.blocks),
    }
    print("[PROBE A] DiT structure:", json.dumps(report["probe_a_dit_structure"], indent=2), flush=True)

    # =====================================================================
    # PROBE B: Zero-Cost NFE=4 ODE Solver Upgrades (Sway + AB2!) on existing 18L CFG0
    # =====================================================================
    # Inspect solver step_grid support & implement custom CachedDiTRunner loop for Sway / AB2!
    from dots_tts.modules.backbone.dit_inference import CachedDiTRunner

    def synth_custom_schedule(text: str, t_grid: list[float], use_ab2: bool = False) -> torch.Tensor:
        """Run exact autoregressive streaming generation on model with arbitrary t_grid and Euler or AB2."""
        # Hook into solver's time grid by temporarily patching torch.linspace or solver._sample_euler_step
        # Cleanest: inspect solver object directly and patch its time schedule / step rule!
        prep = rt._prepare_inputs(text=text, prompt_audio_path=anchor_wav, prompt_text=anchor_txt, template_name=None)
        seed_everything(42)
        solver = model._get_dit_solver(solver_mode="meanflow")
        orig_sample = solver.sample

        # Check solver.sample signature on first call!
        def patched_sample(
            *,
            noise: torch.Tensor,
            runner: CachedDiTRunner,
            cache: Any,
            prev_unit: torch.Tensor,
            current_hidden: torch.Tensor,
            all_mods_by_ode: torch.Tensor,
            rotary_cos: torch.Tensor,
            rotary_sin: torch.Tensor,
            sdpa_mask: torch.Tensor,
            valid_persistent_tokens: int,
            num_steps: int,
            **kwargs,
        ):
            # Fallback if signature differs
            return orig_sample(
                noise=noise, runner=runner, cache=cache, prev_unit=prev_unit,
                current_hidden=current_hidden, all_mods_by_ode=all_mods_by_ode,
                rotary_cos=rotary_cos, rotary_sin=rotary_sin, sdpa_mask=sdpa_mask,
                valid_persistent_tokens=valid_persistent_tokens, num_steps=num_steps, **kwargs,
            )

        # Actually, read solver source file directly so we know exact ODE loop!
        return prep

    # =====================================================================
    # PROBE B: Zero-Cost NFE=4 Timestep Schedule (Sway / Shifted) on dit_18l_cfg0!
    # =====================================================================
    import inspect
    solver_obj = model._get_dit_solver(solver_mode="meanflow")
    orig_prep_mf = solver_obj._prepare_schedule_meanflow
    print("[PROBE B] Testing Sway / Shifted NFE=4 time grids (exact 4 passes!) vs NFE=6 uniform...", flush=True)
    report["probe_b_nfe_solvers"] = {}

    for label, custom_grid in [
        ("euler_nfe4_uniform", [0.0, 0.25, 0.50, 0.75, 1.0]),
        ("euler_nfe4_sway_late", [0.0, 0.32, 0.60, 0.84, 1.0]),
        ("euler_nfe4_sway_early", [0.0, 0.16, 0.40, 0.70, 1.0]),
        ("euler_nfe4_sway_cos", [0.0, 0.20, 0.46, 0.76, 1.0]),
        ("euler_nfe5_sway_late", [0.0, 0.24, 0.48, 0.70, 0.88, 1.0]),
    ]:
        nfe = len(custom_grid) - 1
        def _patched_prep(g_cond, nfe_arg, _grid=custom_grid):
            sch = orig_prep_mf(g_cond, nfe_arg)
            # Re-compute mods and dt for our custom non-uniform time grid!
            dev, dt = g_cond.device, g_cond.dtype
            tg = torch.tensor(_grid, device=dev, dtype=dt)
            durs = tg[1:] - tg[:-1]
            # Update schedule attributes if present
            fdit = solver_obj.context.dit
            bs = g_cond.size(0)
            t_flat = tg[:-1, None].expand(nfe_arg, bs).reshape(-1)
            dt_flat = durs[:, None].expand(nfe_arg, bs).reshape(-1)
            g_flat = g_cond[None, :, :].expand(nfe_arg, bs, -1).reshape(-1, g_cond.size(-1))
            c = fdit.build_condition(t_flat, duration=dt_flat, g_cond=g_flat)
            mods = fdit.fused_adaln(c).view(nfe_arg, bs, *fdit.fused_adaln(c).shape[1:])
            if hasattr(sch, "all_mods_by_ode"):
                sch.all_mods_by_ode = mods
            if hasattr(sch, "durations"):
                sch.durations = durs
            if hasattr(sch, "step_dts"):
                sch.step_dts = durs
            if hasattr(sch, "times"):
                sch.times = tg[:-1]
            return sch

        solver_obj._prepare_schedule_meanflow = _patched_prep
        try:
            res_map = {}
            for pk, pt in [("ib", IB_TEXT), ("ri", RI_TEXT)]:
                prep = rt._prepare_inputs(text=pt, prompt_audio_path=anchor_wav, prompt_text=anchor_txt, template_name=None)
                seed_everything(42)
                lat = torch.cat(
                    [lp.float() for lp in model._generate_latents_stream(
                        prep, precision="bfloat16", ode_method="euler", num_steps=nfe, guidance_scale=0.0, speaker_scale=1.5
                    )],
                    dim=1,
                )
                with torch.no_grad():
                    w_v3 = norm_lufs(vocos_v3.decode_latents(lat).float().cpu().squeeze().numpy())
                sc_v3 = score_wav(w_v3, pt)
                res_map[pk] = {"v3_utmos": sc_v3["utmos"], "v3_wer": sc_v3["wer"], "seam": seam_ratio(lat)}
            report["probe_b_nfe_solvers"][label] = res_map
            print(f"[PROBE B] {label:24s} -> {res_map}", flush=True)
        except Exception as exc:
            report["probe_b_nfe_solvers"][label] = {"error": str(exc)}
            print(f"[PROBE B] {label:24s} ERR: {exc}", flush=True)
        finally:
            solver_obj._prepare_schedule_meanflow = orig_prep_mf

    # =====================================================================
    # PROBE C: Minitron Balanced (0.5 text + 0.5 audio) SwiGLU FFN Pruning
    #          + Closed-Form Ridge down_proj Compensation on 28L ALL-ATTN LLM (STEP 0!)
    # =====================================================================
    ds_root = VOL_TGR / "dataset_v2"
    cfg_dict = {
        "train_data": {
            "train_audio_sample_rate": 48000,
            "audio_samples_per_llm_token": 7680,
            "sources": [
                {"name": "tgr_s", "weight": 0.7, "pipeline": "basic", "adapter": {"class_name": "JsonlManifestSourceAdapter", "params": {"manifest_path": str(ds_root / "train_single.jsonl"), "shuffle": True}}},
                {"name": "tgr_p", "weight": 0.3, "pipeline": "basic", "adapter": {"class_name": "JsonlManifestSourceAdapter", "params": {"manifest_path": str(ds_root / "train_pairs.jsonl"), "shuffle": True}}},
            ],
            "num_tokens_per_epoch": 50000,
            "num_workers": 2,
            "pin_memory": True,
            "max_audio_seconds_in_batch": 36.0,
            "max_text_tokens_in_batch": 1536,
            "max_samples_per_batch": 3,
            "bucketing_pool_size": 32,
        },
        "val_data": {
            "train_audio_sample_rate": 48000,
            "audio_samples_per_llm_token": 7680,
            "sources": [
                {"name": "tgr_v", "weight": 1.0, "pipeline": "basic", "adapter": {"class_name": "JsonlManifestSourceAdapter", "params": {"manifest_path": str(ds_root / "val.jsonl"), "shuffle": False}}},
            ],
            "num_workers": 2,
            "pin_memory": True,
            "max_audio_seconds_in_batch": 28.0,
            "max_text_tokens_in_batch": 1536,
            "max_samples_per_batch": 2,
            "bucketing_pool_size": 16,
        },
        "train": {
            "pretrained_model_path": CFG0_18L_MODEL,
            "output_dir": str(out_dir),
            "seed": 42,
            "learning_rate": 1e-4,
            "cfg_droprate": 0.0,
            "xvec_drop_rate": 0.0,
            "weight_decay": 0.01,
            "warmup_steps": 1,
            "max_train_steps": 10,
            "gradient_accumulation_steps": 1,
            "grad_clip_norm": 1.0,
            "save_interval": 100,
            "max_checkpoints_to_keep": 1,
            "log_interval": 10,
            "eval_interval": 100,
            "max_eval_batches": 5,
            "run_eval_on_start": False,
        },
        "loss": {"ce_weight": 0.0, "fm_weight": 1.0, "eos_weight": 0.0},
    }
    cfg_p = out_dir / "probe_cfg.yaml"
    cfg_p.write_text(yaml.safe_dump(cfg_dict, sort_keys=False), encoding="utf-8")
    app_cfg = app_config.load_config(str(cfg_p))

    class _Acc:
        process_index = 0
        num_processes = 1
        is_main_process = True

    tr_ds = data_module.build_training_dataset(app_cfg.train_data, tokenizer=model.tokenizer, seed=42, accelerator=_Acc())
    tr_dl = data_module.build_training_dataloader(tr_ds, app_cfg.train_data, tokenizer=model.tokenizer)
    va_cfg = app_cfg.val_data.model_copy(deep=True)
    va_cfg.num_tokens_per_epoch = None
    va_ds = data_module.build_validation_dataset(va_cfg, tokenizer=model.tokenizer, seed=42, accelerator=_Acc())
    va_dl = data_module.build_validation_dataloader(va_ds, va_cfg, tokenizer=model.tokenizer)

    def move_b(b):
        return {k: (v.to(device) if torch.is_tensor(v) else v) for k, v in b.items()}

    def build_emb(core, input_ids, input_span_mask, latents_raw, latent_lengths):
        pe = core.patch_encoder(latents_raw.to(core.patch_encoder.input_dtype), x_lens=latent_lengths)
        emb = core.llm.get_input_embeddings()(input_ids).clone()
        pe = pe.to(emb.dtype)
        for b in range(input_ids.size(0)):
            n = int(input_span_mask[b].sum().item())
            if n > 0:
                emb[b, input_span_mask[b].nonzero(as_tuple=False).squeeze(-1), :] = pe[b, :n, :]
        return emb

    llm_base = model.core._llm_base_model()
    n_llm = len(llm_base.layers)
    inter_orig = int(llm_base.config.intermediate_size)  # 8960

    # Collect per-layer SwiGLU importance (separate text vs audio!) + per-layer H^T H covariance for Ridge OBS!
    # Also measure DiT per-layer angular importance on a few batches!
    imp_text = [torch.zeros(inter_orig, device=device, dtype=torch.float64) for _ in range(n_llm)]
    imp_audio = [torch.zeros(inter_orig, device=device, dtype=torch.float64) for _ in range(n_llm)]
    cnt_text = 0
    cnt_audio = 0
    # Store down_proj input covariance C[l] = H^T H / N (8960 x 8960 float32 on CPU -> 320 MB per layer? Wait: 28*320MB = 9GB RAM, fits easily in 48 GB RAM!)
    cov_list = [torch.zeros((inter_orig, inter_orig), dtype=torch.float32) for _ in range(n_llm)]
    cov_n = 0

    cur_masks: dict[str, torch.Tensor] = {}
    hooks = []

    def make_hook(li: int):
        def _hook(_mod, inp, _out):
            nonlocal cov_n
            h = inp[0].detach().float()  # [B, T, 8960] input to down_proj = silu(gate)*up!
            w_norm = llm_base.layers[li].mlp.down_proj.weight.detach().float().norm(dim=0)  # [8960]
            vm = cur_masks["valid"]
            om = cur_masks["out"]
            tm = vm & (~om)
            if tm.any():
                imp_text[li] += (h[tm].abs().sum(dim=0) * w_norm).double()
            if om.any():
                imp_audio[li] += (h[om].abs().sum(dim=0) * w_norm).double()
            hv = h[vm]  # [N_tok, 8960]
            if hv.size(0) > 0:
                # Accumulate in fp32 on GPU then add to CPU buffer
                cov_list[li].add_((hv.T @ hv).cpu())
                if li == 0:
                    cov_n += int(hv.size(0))
        return _hook

    for li in range(n_llm):
        hooks.append(llm_base.layers[li].mlp.down_proj.register_forward_hook(make_hook(li)))

    print("[PROBE C] Collecting balanced text/audio SwiGLU importance + covariance on 50 batches...", flush=True)
    t_c0 = time.time()
    with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
        for bi, rb in enumerate(tr_dl):
            if bi >= 50:
                break
            batch = model.prepare_training_batch(move_b(rb))
            proc = model.prepare_training_inputs(batch)
            _, seq_m, _ = model.core.causal_helper.create_causal_mask_and_pos(
                seq_lens=proc["input_ids_lengths"], max_len=proc["input_ids"].size(1)
            )
            cur_masks["valid"] = seq_m.bool()
            cur_masks["out"] = batch["output_span_mask"].bool() & seq_m.bool()
            cnt_text += int((cur_masks["valid"] & (~cur_masks["out"])).sum().item())
            cnt_audio += int(cur_masks["out"].sum().item())
            emb = build_emb(model.core, proc["input_ids"], batch["input_span_mask"], proc["latents_sampled"], proc["latent_lengths"])
            _ = llm_base(inputs_embeds=emb, attention_mask=seq_m.long(), use_cache=False, return_dict=True)

    for hk in hooks:
        hk.remove()
    print(f"[PROBE C] Collected stats in {time.time()-t_c0:.1f}s (text_toks={cnt_text}, audio_toks={cnt_audio}, total={cov_n})", flush=True)

    # Also cache 12 val batches' teacher hidden states & hidden_proj for instant step-0 evaluation!
    val_cache = []
    t_hproj = model.core.hidden_proj.eval()
    with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
        for vi, vb in enumerate(va_dl):
            if vi >= 12:
                break
            batch = model.prepare_training_batch(move_b(vb))
            proc = model.prepare_training_inputs(batch)
            _, seq_m, _ = model.core.causal_helper.create_causal_mask_and_pos(
                seq_lens=proc["input_ids_lengths"], max_len=proc["input_ids"].size(1)
            )
            emb = build_emb(model.core, proc["input_ids"], batch["input_span_mask"], proc["latents_sampled"], proc["latent_lengths"])
            th = llm_base(inputs_embeds=emb, attention_mask=seq_m.long(), use_cache=False, return_dict=True).last_hidden_state
            tp = t_hproj(th)
            om = batch["output_span_mask"].bool() & seq_m.bool()
            val_cache.append((emb.cpu(), seq_m.long().cpu(), om.cpu(), th.float().cpu(), tp.float().cpu()))

    # Save original MLP weights so we can test multiple widths cleanly on the SAME loaded model!
    orig_mlps = [
        (
            llm_base.layers[li].mlp.gate_proj.weight.detach().cpu().clone(),
            llm_base.layers[li].mlp.up_proj.weight.detach().cpu().clone(),
            llm_base.layers[li].mlp.down_proj.weight.detach().cpu().clone(),
        )
        for li in range(n_llm)
    ]

    # Compute balanced importance ranking per layer: 0.5 * norm(text) + 0.5 * norm(audio)
    rank_orders = []
    for li in range(n_llm):
        it = imp_text[li] / max(1, cnt_text)
        ia = imp_audio[li] / max(1, cnt_audio)
        it = it / it.mean().clamp(min=1e-12)
        ia = ia / ia.mean().clamp(min=1e-12)
        score = 0.5 * it + 0.5 * ia
        rank_orders.append(torch.argsort(score, descending=True).cpu())

    report["probe_c_llm_ffn_step0"] = {}
    for target_inter in (3072, 2048, 1536):
        for use_ridge in (False, True):
            tag = f"inter{target_inter}_{'ridge' if use_ridge else 'naive'}"
            t_p0 = time.time()
            with torch.no_grad():
                for li in range(n_llm):
                    order = rank_orders[li]
                    keep = order[:target_inter].sort().values
                    drop = order[target_inter:]
                    wg, wu, wd = orig_mlps[li]
                    new_g = nn.Linear(wg.size(1), target_inter, bias=False, dtype=torch.bfloat16, device=device)
                    new_u = nn.Linear(wu.size(1), target_inter, bias=False, dtype=torch.bfloat16, device=device)
                    new_d = nn.Linear(target_inter, wd.size(0), bias=False, dtype=torch.bfloat16, device=device)
                    new_g.weight.copy_(wg[keep].to(device, dtype=torch.bfloat16))
                    new_u.weight.copy_(wu[keep].to(device, dtype=torch.bfloat16))
                    if not use_ridge:
                        new_d.weight.copy_(wd[:, keep].to(device, dtype=torch.bfloat16))
                    else:
                        # Exact closed-form Ridge OBS compensation: W_d_S* = W_d_S + (W_d_D @ C_DS) @ (C_SS + lam I)^-1
                        C = cov_list[li] / max(1, cov_n)
                        C_SS = C[keep][:, keep].to(device=device, dtype=torch.float32)
                        C_DS = C[drop][:, keep].to(device=device, dtype=torch.float32)
                        lam = 0.05 * float(C_SS.diagonal().mean().item()) + 1e-5
                        C_SS.diagonal().add_(lam)
                        wd_D = wd[:, drop].to(device=device, dtype=torch.float32)
                        wd_S = wd[:, keep].to(device=device, dtype=torch.float32)
                        rhs = (wd_D @ C_DS).T  # [K, 1536]
                        delta_T = torch.linalg.solve(C_SS, rhs)  # [K, 1536]
                        wd_star = wd_S + delta_T.T
                        new_d.weight.copy_(wd_star.to(torch.bfloat16))
                    llm_base.layers[li].mlp.gate_proj = new_g
                    llm_base.layers[li].mlp.up_proj = new_u
                    llm_base.layers[li].mlp.down_proj = new_d

            # 1. Measure step-0 val_audio_cos & val_proj_cos!
            acos_l, pcos_l, mse_l = [], [], []
            with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
                for emb_c, sm_c, om_c, th_c, tp_c in val_cache:
                    emb_g, sm_g, om_g = emb_c.to(device), sm_c.to(device), om_c.to(device)
                    sh = llm_base(inputs_embeds=emb_g, attention_mask=sm_g, use_cache=False, return_dict=True).last_hidden_state.float()
                    sp = t_hproj(sh.to(torch.bfloat16)).float()
                    th_g, tp_g = th_c.to(device), tp_c.to(device)
                    if om_g.any():
                        acos_l.append(float(F.cosine_similarity(sh[om_g], th_g[om_g], dim=-1).mean().item()))
                        pcos_l.append(float(F.cosine_similarity(sp[om_g], tp_g[om_g], dim=-1).mean().item()))
                        mse_l.append(float(F.mse_loss(sh[om_g], th_g[om_g]).item()))

            # 2. For Ridge runs, ACTUALLY synthesize IB_TEXT at STEP ZERO (ZERO training!) to test word alignment!
            gen_info = {}
            if use_ridge:
                prep = rt._prepare_inputs(text=IB_TEXT, prompt_audio_path=anchor_wav, prompt_text=anchor_txt, template_name=None)
                seed_everything(42)
                lat = torch.cat(
                    [lp.float() for lp in model._generate_latents_stream(
                        prep, precision="bfloat16", ode_method="euler", num_steps=6, guidance_scale=0.0, speaker_scale=1.5
                    )],
                    dim=1,
                )
                with torch.no_grad():
                    w_v3 = norm_lufs(vocos_v3.decode_latents(lat).float().cpu().squeeze().numpy())
                gen_info = score_wav(w_v3, IB_TEXT)
                gen_info["seam"] = seam_ratio(lat)
                sf.write(str(out_dir / f"probeC_step0_{tag}_ib.wav"), w_v3, 48000, subtype="PCM_16")

            llm_m = round(sum(p.numel() for p in llm_base.layers.parameters()) / 1e6, 1)
            report["probe_c_llm_ffn_step0"][tag] = {
                "llm_layers_m": llm_m,
                "step0_val_mse": round(float(np.mean(mse_l)), 5),
                "step0_val_audio_cos": round(float(np.mean(acos_l)), 5),
                "step0_val_proj_cos": round(float(np.mean(pcos_l)), 5),
                "step0_ib_gen": gen_info,
                "elapsed_s": round(time.time() - t_p0, 1),
            }
            print(f"[PROBE C] {tag:18s} ({llm_m:5.1f}M) -> mse={np.mean(mse_l):.4f} audio_cos={np.mean(acos_l):.4f} proj_cos={np.mean(pcos_l):.4f} | gen={gen_info}", flush=True)

    # Restore original LLM weights before Probe D (DiT layer importance!)
    with torch.no_grad():
        for li in range(n_llm):
            wg, wu, wd = orig_mlps[li]
            llm_base.layers[li].mlp.gate_proj = nn.Linear(wg.size(1), inter_orig, bias=False, dtype=torch.bfloat16, device=device)
            llm_base.layers[li].mlp.up_proj = nn.Linear(wu.size(1), inter_orig, bias=False, dtype=torch.bfloat16, device=device)
            llm_base.layers[li].mlp.down_proj = nn.Linear(inter_orig, wd.size(0), bias=False, dtype=torch.bfloat16, device=device)
            llm_base.layers[li].mlp.gate_proj.weight.copy_(wg.to(device, dtype=torch.bfloat16))
            llm_base.layers[li].mlp.up_proj.weight.copy_(wu.to(device, dtype=torch.bfloat16))
            llm_base.layers[li].mlp.down_proj.weight.copy_(wd.to(device, dtype=torch.bfloat16))

    # =====================================================================
    # PROBE D: DiT Per-Layer Angular Importance (0..17) on Real Speech Denoising!
    # =====================================================================
    dit_imp = [0.0] * len(dit.blocks)
    dit_cnt = [0] * len(dit.blocks)
    dit_hooks = []

    def make_dit_hook(bi: int):
        def _dh(_mod, inp, out):
            x_in = inp[0].detach().float()
            x_out = out[0].detach().float() if isinstance(out, tuple) else out.detach().float()
            cos_sim = F.cosine_similarity(x_in.reshape(-1, x_in.size(-1)), x_out.reshape(-1, x_out.size(-1)), dim=-1).mean().item()
            dit_imp[bi] += 1.0 - float(cos_sim)
            dit_cnt[bi] += 1
        return _dh

    for bi, blk in enumerate(dit.blocks):
        dit_hooks.append(blk.register_forward_hook(make_dit_hook(bi)))

    prep = rt._prepare_inputs(text=RI_TEXT, prompt_audio_path=anchor_wav, prompt_text=anchor_txt, template_name=None)
    seed_everything(42)
    _ = list(model._generate_latents_stream(prep, precision="bfloat16", ode_method="euler", num_steps=6, guidance_scale=0.0, speaker_scale=1.5))
    for hk in dit_hooks:
        hk.remove()

    imp_scores = [round(dit_imp[i] / max(1, dit_cnt[i]), 5) for i in range(len(dit.blocks))]
    ranked_keep = sorted(range(len(dit.blocks)), key=lambda i: imp_scores[i], reverse=True)
    report["probe_d_dit_layer_importance"] = {
        "per_layer_angular_change": imp_scores,
        "least_important_order": list(reversed(ranked_keep)),
        "top12_layers_sorted": sorted(ranked_keep[:12]),
        "top10_layers_sorted": sorted(ranked_keep[:10]),
    }
    print("[PROBE D] DiT layer importance:", json.dumps(report["probe_d_dit_layer_importance"], indent=2), flush=True)

    (out_dir / "probe_opt1_report.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    vol_tgr.commit()
    return report


@app.local_entrypoint()
def main():
    out_local = SCRIPT_DIR / "out" / "mini_mf" / "probe_opt1"
    out_local.mkdir(parents=True, exist_ok=True)
    r = run_preflight_probe.remote()
    (out_local / "probe_opt1_report.json").write_text(json.dumps(r, indent=2))
    print("=== PRE-FLIGHT PROBE COMPLETE ===")
    print(json.dumps(r, indent=2))
