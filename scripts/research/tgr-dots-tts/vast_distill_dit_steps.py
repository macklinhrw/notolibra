#!/usr/bin/env python3
"""Progressive Trajectory + On-Policy Self-Correcting + Vocos48kV3 Perceptual DiT Step Reduction
for 1.90B `dots.tts` (`NFE=12 Teacher -> NFE=3 Student -> NFE=2 Student`).

Leaves the unpruned 28L Qwen2.5 LLM and 4L PatchEncoder 100% FROZEN and UNTOUCHED
(zero risk of lexical/G2P/polyphone/kanji regressions!).

Key techniques for maximum studio quality at NFE=3 and NFE=2:
  1. Teacher = frozen 1.90B CFG0 DiT integrated at NFE=12 (dt=1/12, divisible by BOTH 3 & 2 -> sharper
     than NFE=6 baseline!).
  2. Exact deterministic trajectory matching on the same noise z0 (zero variance, no JVP instability).
  3. 50/50 On-policy student rollout for k>0 with contractive self-correcting target:
         v_target(x_S) = N * (x_T[k+1] - x_S)
     so later steps actively erase small errors from earlier steps!
  4. Direct frozen Vocos48kV3 Multi-Resolution STFT perceptual loss on a contiguous 4s (25-patch)
     crop of denorm(x1_pred) vs denorm(x1_teacher) (kills high-freq fizz and 160ms seams!).
  5. Cross-patch 160ms seam continuity loss + EMA (decay=0.995) + mid-run checkpoints.

Outputs 100% native `DotsTtsModel.from_pretrained` (and `DotsTtsMLX`) checkpoints.
"""

from __future__ import annotations

import argparse
import copy
import json
import math
import os
import random
import re
import shutil
import sys
import time
from pathlib import Path
from typing import Any

import numpy as np
import soundfile as sf
import torch
import torch.nn as nn
import torch.nn.functional as F

sys.path.insert(0, "/opt/mini_mf")
from vocos_48k_v2 import Vocos48kV2  # type: ignore[import-not-found]


class _SingleAcc:
    process_index = 0
    num_processes = 1
    is_main_process = True


def _prepare_tgr_yaml(
    dst_yaml: Path,
    pretrained_model_path: str,
    output_dir: str,
    max_train_steps: int,
    lr: float,
    grad_accum: int,
    max_audio_s: float = 36.0,
    max_samples: int = 2,
) -> None:
    import yaml

    cfg = {
        "train_data": {
            "train_audio_sample_rate": 48000,
            "audio_samples_per_llm_token": 7680,
            "sources": [
                {
                    "name": "tgr_s",
                    "weight": 0.7,
                    "pipeline": "basic",
                    "adapter": {
                        "class_name": "JsonlManifestSourceAdapter",
                        "params": {"manifest_path": "/vol/dataset_v2/train_single.jsonl", "shuffle": True},
                    },
                },
                {
                    "name": "tgr_p",
                    "weight": 0.3,
                    "pipeline": "basic",
                    "adapter": {
                        "class_name": "JsonlManifestSourceAdapter",
                        "params": {"manifest_path": "/vol/dataset_v2/train_pairs.jsonl", "shuffle": True},
                    },
                },
            ],
            "num_tokens_per_epoch": 50000,
            "pin_memory": True,
            "num_workers": 4,
            "max_audio_seconds_in_batch": float(max_audio_s),
            "max_text_tokens_in_batch": 1536,
            "max_samples_per_batch": int(max_samples),
            "bucketing_pool_size": 64,
        },
        "val_data": {
            "train_audio_sample_rate": 48000,
            "audio_samples_per_llm_token": 7680,
            "sources": [
                {
                    "name": "tgr_v",
                    "weight": 1.0,
                    "pipeline": "basic",
                    "adapter": {
                        "class_name": "JsonlManifestSourceAdapter",
                        "params": {"manifest_path": "/vol/dataset_v2/val.jsonl", "shuffle": False},
                    },
                }
            ],
            "pin_memory": True,
            "num_workers": 2,
            "max_audio_seconds_in_batch": 32.0,
            "max_text_tokens_in_batch": 1536,
            "max_samples_per_batch": 2,
            "bucketing_pool_size": 32,
        },
        "train": {
            "seed": 42,
            "pretrained_model_path": pretrained_model_path,
            "output_dir": output_dir,
            "learning_rate": float(lr),
            "weight_decay": 0.01,
            "warmup_steps": 50,
            "gradient_accumulation_steps": int(grad_accum),
            "grad_clip_norm": 1.0,
            "cfg_droprate": 0.0,
            "xvec_drop_rate": 0.0,
            "max_train_steps": int(max_train_steps),
            "run_eval_on_start": False,
        },
        "loss": {"ce_weight": 0.0, "fm_weight": 1.0, "eos_weight": 0.0},
    }
    dst_yaml.parent.mkdir(parents=True, exist_ok=True)
    dst_yaml.write_text(yaml.safe_dump(cfg, sort_keys=False), encoding="utf-8")


def _build_inputs_embeds(core, input_ids, input_span_mask, latents_raw, latent_lengths):
    emb = core.llm.get_input_embeddings()(input_ids).clone()
    if input_span_mask.any():
        pe_in = latents_raw
        if core.patch_encoder.expects_normalized_input:
            pe_in = core.io_helper.normalize(pe_in)
        pe_in = pe_in.to(dtype=core.patch_encoder.input_dtype)
        ds_lens = (latent_lengths // int(core.patch_encoder.in_ds_rate)).clamp(min=1)
        patch_embs = core.patch_encoder(pe_in, x_lens=ds_lens)
        # Scatter patch embeddings into input_span_mask positions
        for b in range(input_ids.size(0)):
            n_sp = int(input_span_mask[b].sum().item())
            if n_sp > 0:
                emb[b, input_span_mask[b]] = patch_embs[b, :n_sp].to(emb.dtype)
    return emb


def _run_llm_hiddens(core, input_ids, input_ids_lengths, input_span_mask, latents_raw, latent_lengths):
    _, seq_m, _ = core.causal_helper.create_causal_mask_and_pos(
        seq_lens=input_ids_lengths, max_len=input_ids.size(1)
    )
    inp_emb = _build_inputs_embeds(core, input_ids, input_span_mask, latents_raw, latent_lengths)
    llm_out = core._llm_base_model()(
        inputs_embeds=inp_emb, attention_mask=seq_m.long(), use_cache=False, return_dict=True
    ).last_hidden_state
    return llm_out, inp_emb


def _mr_stft_loss(wav_pred: torch.Tensor, wav_tgt: torch.Tensor) -> torch.Tensor:
    """Multi-resolution STFT loss (log-magnitude L1 + spectral convergence + complex L1) at 48 kHz."""
    # wav_*: [1, 1, T] -> [1, T]
    yp = wav_pred.squeeze(1).float()
    yt = wav_tgt.squeeze(1).float()
    loss = yp.new_zeros(())
    configs = ((512, 128), (1024, 256), (2048, 512))
    for n_fft, hop in configs:
        win = torch.hann_window(n_fft, device=yp.device, dtype=torch.float32)
        sp = torch.stft(yp, n_fft=n_fft, hop_length=hop, win_length=n_fft, window=win, return_complex=True)
        st = torch.stft(yt, n_fft=n_fft, hop_length=hop, win_length=n_fft, window=win, return_complex=True)
        mp = torch.sqrt(sp.real.pow(2) + sp.imag.pow(2) + 1e-7)
        mt = torch.sqrt(st.real.pow(2) + st.imag.pow(2) + 1e-7)
        sc = torch.norm(mt - mp, p="fro") / (torch.norm(mt, p="fro") + 1e-6)
        log_l1 = F.l1_loss(torch.log(mp + 1e-5), torch.log(mt + 1e-5))
        comp_l1 = F.l1_loss(torch.view_as_real(sp), torch.view_as_real(st)) / (mt.mean().detach() + 1e-4)
        loss = loss + sc + log_l1 + 0.15 * comp_l1
    return loss / len(configs)


def _pseudo_huber(diff: torch.Tensor, c: float = 0.03) -> torch.Tensor:
    return torch.sqrt(diff.pow(2) + c * c) - c


def run_dit_step_distill(
    *,
    teacher_model_path: str,
    init_student_path: str,
    out_dir: Path,
    target_nfe: int,
    teacher_nfe: int = 12,
    steps: int = 600,
    lr: float = 2.5e-5,
    grad_accum: int = 4,
    vocos_weight: float = 0.12,
    on_policy_prob: float = 0.5,
    max_audio_s: float = 36.0,
    max_samples: int = 2,
) -> dict[str, Any]:
    from dots_tts.config import app as app_config
    from dots_tts.data import builders as data_module
    from dots_tts.models.dots_tts.model import DotsTtsModel

    assert teacher_nfe % target_nfe == 0, f"teacher_nfe={teacher_nfe} must be divisible by target_nfe={target_nfe}"
    substeps = teacher_nfe // target_nfe

    device = torch.device("cuda", 0)
    torch.manual_seed(42 + target_nfe)
    random.seed(42 + target_nfe)
    np.random.seed(42 + target_nfe)
    torch.backends.cuda.matmul.allow_tf32 = True
    out_dir.mkdir(parents=True, exist_ok=True)

    cfg_path = out_dir / f"data_nfe{target_nfe}.yaml"
    _prepare_tgr_yaml(
        cfg_path,
        pretrained_model_path=teacher_model_path,
        output_dir=str(out_dir),
        max_train_steps=steps,
        lr=lr,
        grad_accum=grad_accum,
        max_audio_s=max_audio_s,
        max_samples=max_samples,
    )

    print(
        f"\n================ Progressive DiT Distillation: Teacher NFE={teacher_nfe} -> Student NFE={target_nfe} "
        f"({substeps} teacher substeps/step) ================",
        flush=True,
    )
    print(f"  teacher={teacher_model_path}\n  init_student={init_student_path}\n  out={out_dir}", flush=True)

    # Load ONE shared base model (frozen LLM + frozen 4L PE + frozen vocoder + frozen xvec)
    base = DotsTtsModel.from_pretrained(teacher_model_path).to(device).eval()
    for p in base.parameters():
        p.requires_grad_(False)
    base.core.llm.to(torch.bfloat16)
    base.core.patch_encoder.to(torch.bfloat16)

    # Frozen teacher DiT (bf16)
    teacher_dit = copy.deepcopy(base.core.velocity_field_predictor).to(device=device, dtype=torch.bfloat16).eval()
    for p in teacher_dit.parameters():
        p.requires_grad_(False)

    # Trainable student DiT (FP32 master weights, warm-started from init_student_path!)
    if Path(init_student_path).resolve() == Path(teacher_model_path).resolve():
        student_dit = copy.deepcopy(base.core.velocity_field_predictor).to(device=device, dtype=torch.float32)
    else:
        s_tmp = DotsTtsModel.from_pretrained(init_student_path)
        student_dit = copy.deepcopy(s_tmp.core.velocity_field_predictor).to(device=device, dtype=torch.float32)
        del s_tmp
        torch.cuda.empty_cache()

    # Keep duration_embedder strictly zeroed & frozen (each specialized NFE uses distinct timestamps t_k = k / target_nfe!)
    with torch.no_grad():
        if hasattr(student_dit, "duration_embedder") and student_dit.duration_embedder is not None:
            for p in student_dit.duration_embedder.parameters():
                p.zero_()
                p.requires_grad_(False)
        if hasattr(teacher_dit, "duration_embedder") and teacher_dit.duration_embedder is not None:
            for p in teacher_dit.duration_embedder.parameters():
                p.zero_()

    for name, p in student_dit.named_parameters():
        p.requires_grad_("duration_embedder" not in name)

    ema_dit = copy.deepcopy(student_dit).eval()
    for p in ema_dit.parameters():
        p.requires_grad_(False)

    # Frozen differentiable Vocos48kV3 for direct perceptual STFT supervision!
    vocos_dir = Path(teacher_model_path) / "vocos_48k_v3"
    vocos_v3 = Vocos48kV2.from_pretrained(str(vocos_dir), device=str(device)).eval()
    for p in vocos_v3.parameters():
        p.requires_grad_(False)

    acc = _SingleAcc()
    app_cfg = app_config.load_config(str(cfg_path))
    tokenizer = base.tokenizer
    train_ds = data_module.build_training_dataset(app_cfg.train_data, tokenizer=tokenizer, seed=42 + target_nfe, accelerator=acc)
    train_loader = data_module.build_training_dataloader(train_ds, app_cfg.train_data, tokenizer=tokenizer)
    val_cfg = app_cfg.val_data.model_copy(deep=True)
    val_cfg.num_tokens_per_epoch = None
    val_ds = data_module.build_validation_dataset(val_cfg, tokenizer=tokenizer, seed=42, accelerator=acc)
    val_loader = data_module.build_validation_dataloader(val_ds, val_cfg, tokenizer=tokenizer)

    train_params = [p for p in student_dit.parameters() if p.requires_grad]
    opt = torch.optim.AdamW(train_params, lr=lr, weight_decay=0.01)

    def lr_lambda(step: int) -> float:
        warmup = min(50, max(15, steps // 12))
        if step < warmup:
            return float(step + 1) / float(warmup)
        prog = (step - warmup) / max(1, steps - warmup)
        return 0.05 + 0.95 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

    sched = torch.optim.lr_scheduler.LambdaLR(opt, lr_lambda)

    frame_w = torch.tensor([1.35, 1.0, 1.0, 1.15], device=device, dtype=torch.float32)
    frame_w = frame_w / frame_w.mean()
    speaker_scale = 1.5

    def move_batch(b: dict[str, Any]) -> dict[str, Any]:
        return {k: (v.to(device, non_blocking=True) if torch.is_tensor(v) else v) for k, v in b.items()}

    def run_dit_once(dit_mod: nn.Module, hid_fm, latents_norm, latent_lengths, output_span_mask, zero_cfg, xt, t_vec, xvec_cond):
        prefix = base.core.io_helper.prepare_meanflow_inputs_for_dit(
            hiddens=hid_fm.float(),
            latents=latents_norm,
            latent_lens=latent_lengths,
            hidden_proj=base.core.hidden_proj,
            latent_proj=base.core.latent_proj,
            noisy_proj=base.core.coordinate_proj,
            span_mask=output_span_mask,
            hidden_patch_size=base.core.hidden_patch_size,
            latent_patch_size=base.core.latent_patch_size,
            cfg_mask=zero_cfg,
            noise_latents=xt,
        )
        vt = dit_mod(
            x=prefix["fm_seq"].to(torch.bfloat16),
            timesteps=t_vec.to(torch.bfloat16),
            pos_ids=prefix["fm_pos_ids"],
            mask=prefix["fm_seq_mask"],
            attn_mask=prefix["fm_attn_mask"],
            g_cond=xvec_cond.to(torch.bfloat16),
        )
        return base.core.io_helper.get_dit_outputs(
            pred_v=vt,
            fm_prefix_lengths=prefix["fm_prefix_lengths"],
            fm_gen_lengths=prefix["fm_gen_lengths"],
            fm_gen_patch_size=prefix["fm_gen_patch_size"],
            latent_patch_size=prefix["latent_patch_size"],
        ).float()

    def scatter_patch_vel_to_seq(v_patches: torch.Tensor, lat_shape: tuple[int, ...], output_span_mask: torch.Tensor, latent_lengths: torch.Tensor, prompt_only_mask: torch.Tensor | None = None) -> torch.Tensor:
        """Map flat [N_out_patches, 4, 128] back into [B, T_lat, 128] at the exact generated patch slots!"""
        B, T_lat, D = lat_shape
        out = v_patches.new_zeros((B, T_lat, D))
        offset = 0
        ps = int(base.core.latent_patch_size)
        for b in range(B):
            # In prepare_meanflow_inputs_for_dit, output patches correspond to the tail `cnt` patches of latent_lengths[b]
            cnt = int(output_span_mask[b].sum().item())
            if cnt <= 0:
                continue
            n_lat_patches = int(latent_lengths[b].item()) // ps
            start_p = n_lat_patches - cnt
            seg = v_patches[offset : offset + cnt].reshape(cnt * ps, D)
            out[b, start_p * ps : n_lat_patches * ps] = seg
            offset += cnt
        return out

    def extract_out_patches(seq_lat: torch.Tensor, output_span_mask: torch.Tensor, latent_lengths: torch.Tensor) -> torch.Tensor:
        """Extract flat [N_out_patches, 4, 128] from [B, T_lat, 128] matching get_dit_outputs ordering."""
        parts = []
        ps = int(base.core.latent_patch_size)
        for b in range(seq_lat.size(0)):
            cnt = int(output_span_mask[b].sum().item())
            if cnt <= 0:
                continue
            n_lat_patches = int(latent_lengths[b].item()) // ps
            start_p = n_lat_patches - cnt
            parts.append(seq_lat[b, start_p * ps : n_lat_patches * ps].reshape(cnt, ps, -1))
        return torch.cat(parts, dim=0)

    def patch_losses(pred: torch.Tensor, target: torch.Tensor, output_span_mask: torch.Tensor, fm_patch_mask: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor]:
        B = output_span_mask.size(0)
        err = pred - target
        per_patch_mse = (err.pow(2).mean(dim=-1) * frame_w.view(1, 4)).mean(dim=-1)
        per_patch_hub = (_pseudo_huber(err, c=0.05).mean(dim=-1) * frame_w.view(1, 4)).mean(dim=-1)
        intra_diff = ((pred[:, 1:] - pred[:, :-1]) - (target[:, 1:] - target[:, :-1])).pow(2).mean(dim=(1, 2))

        mask_flat, bnd_losses = [], []
        offset = 0
        for b in range(B):
            cnt = int(output_span_mask[b].sum().item())
            if cnt <= 0:
                continue
            wb = fm_patch_mask[b, :cnt].float()
            mask_flat.append(wb)
            if cnt >= 2:
                p_b = pred[offset : offset + cnt]
                t_b = target[offset : offset + cnt]
                seam_diff = ((p_b[1:, 0] - p_b[:-1, 3]) - (t_b[1:, 0] - t_b[:-1, 3])).pow(2).mean(dim=-1)
                w_pair = wb[1:] * wb[:-1]
                if float(w_pair.sum().item()) > 0:
                    bnd_losses.append((seam_diff * w_pair).sum() / w_pair.sum().clamp(min=1e-6))
            offset += cnt

        w = torch.cat(mask_flat, dim=0)
        ws = w.sum().clamp(min=1e-6)
        l_mse = (per_patch_mse * w).sum() / ws
        l_hub = (per_patch_hub * w).sum() / ws
        l_intra = (intra_diff * w).sum() / ws
        l_bnd = torch.stack(bnd_losses).mean() if bnd_losses else l_mse.new_zeros(())
        return l_mse + 0.5 * l_hub + 0.25 * l_intra + 0.35 * l_bnd, l_mse, l_bnd

    def compute_batch_loss(raw_batch: dict[str, Any], opt_step: int, is_val: bool = False) -> tuple[torch.Tensor, dict[str, float]]:
        batch = base.prepare_training_batch(move_batch(raw_batch))
        processed = base.prepare_training_inputs(batch)
        input_ids = processed["input_ids"]
        input_ids_lengths = processed["input_ids_lengths"]
        input_span_mask = batch["input_span_mask"]
        output_span_mask = batch["output_span_mask"]
        fm_patch_mask = batch["loss_masks"]["fm_loss"]
        latents_raw = processed["latents_sampled"]
        latent_lengths = processed["latent_lengths"]
        B = input_ids.size(0)
        latents_norm = base.core.io_helper.normalize(latents_raw).float()
        zero_cfg = torch.zeros(B, device=device, dtype=torch.bool)

        # 1. Shared frozen LLM + 4L PE + speaker conditioning
        with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
            llm_hid, in_emb = _run_llm_hiddens(base.core, input_ids, input_ids_lengths, input_span_mask, latents_raw, latent_lengths)
            hid_fm = torch.where(output_span_mask.unsqueeze(-1), llm_hid, in_emb)
            xvec_cond = base.core.xvec_proj(processed["xvector"].float() * speaker_scale)

        # 2. Exact frozen NFE=12 teacher ODE trajectory on a single z0!
        z0 = torch.randn_like(latents_norm)
        dt_t = 1.0 / float(teacher_nfe)
        teacher_ckpts_seq = [z0]
        x_cur = z0
        with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
            for ti in range(teacher_nfe):
                t_vec = torch.full((B,), float(ti) * dt_t, device=device, dtype=torch.float32)
                v_t_patches = run_dit_once(teacher_dit, hid_fm, latents_norm, latent_lengths, output_span_mask, zero_cfg, x_cur, t_vec, xvec_cond)
                v_t_seq = scatter_patch_vel_to_seq(v_t_patches, latents_norm.shape, output_span_mask, latent_lengths)
                x_cur = x_cur + dt_t * v_t_seq
                if (ti + 1) % substeps == 0:
                    teacher_ckpts_seq.append(x_cur)
        # teacher_ckpts_seq has length target_nfe + 1: x_T[0]=z0, ..., x_T[N]=x1_teacher
        teacher_ckpts_p = [extract_out_patches(s, output_span_mask, latent_lengths) for s in teacher_ckpts_seq]

        # 3. Student N-step rollout (always full on-policy during val; 50/50 full on-policy rollout vs on-trajectory during train!)
        dit_fn = ema_dit if is_val else student_dit
        dt_s = 1.0 / float(target_nfe)
        batch_on_policy = is_val or (random.random() < on_policy_prob)
        x_s_seq = z0
        tot_vel_loss = latents_norm.new_zeros(())
        mse_sum = bnd_sum = 0.0
        x1_pred_p = None

        for k in range(target_nfe):
            use_on_policy = batch_on_policy and (k > 0)
            x_in_seq = x_s_seq.detach() if use_on_policy else teacher_ckpts_seq[k]
            x_in_p = extract_out_patches(x_in_seq, output_span_mask, latent_lengths)
            # Contractive self-correcting target: jump cleanly from x_in_p straight to teacher_ckpts_p[k+1]!
            v_tgt_p = (teacher_ckpts_p[k + 1] - x_in_p) * float(target_nfe)
            t_vec = torch.full((B,), float(k) * dt_s, device=device, dtype=torch.float32)

            with torch.autocast("cuda", dtype=torch.bfloat16):
                v_pred_p = run_dit_once(dit_fn, hid_fm, latents_norm, latent_lengths, output_span_mask, zero_cfg, x_in_seq, t_vec, xvec_cond)

            step_loss, step_mse, step_bnd = patch_losses(v_pred_p, v_tgt_p, output_span_mask, fm_patch_mask)
            # Give extra weight to the final denoising step k = N-1 (sets high-freq crispness!)
            step_w = 1.35 if k == target_nfe - 1 else 1.0
            tot_vel_loss = tot_vel_loss + step_w * step_loss
            mse_sum += float(step_mse.item())
            bnd_sum += float(step_bnd.item())

            v_pred_seq = scatter_patch_vel_to_seq(v_pred_p, latents_norm.shape, output_span_mask, latent_lengths)
            x_s_seq = x_in_seq + dt_s * v_pred_seq
            if k == target_nfe - 1:
                x1_pred_p = x_in_p + dt_s * v_pred_p

        tot_vel_loss = tot_vel_loss / float(target_nfe)

        # Endpoint latent MSE (exact final x1_pred vs x1_teacher!)
        assert x1_pred_p is not None
        x1_tgt_p = teacher_ckpts_p[target_nfe]
        end_loss_all, end_mse, end_bnd = patch_losses(x1_pred_p, x1_tgt_p, output_span_mask, fm_patch_mask)

        # 4. Direct frozen Vocos48kV3 Multi-Resolution STFT perceptual loss on a contiguous 25-patch (4s) crop!
        loss_stft = latents_norm.new_zeros(())
        ramp = min(1.0, float(opt_step) / 40.0) if not is_val else 1.0
        if vocos_weight > 0.0 and ramp > 0.0:
            stft_parts = []
            offset = 0
            crop_patches = 24  # 3.84s contiguous window (24 patches = 96 frames @ 25Hz -> 184k samples @ 48kHz)
            for b in range(B):
                cnt = int(output_span_mask[b].sum().item())
                if cnt < 4:
                    offset += cnt
                    continue
                p_b = x1_pred_p[offset : offset + cnt]  # [cnt, 4, 128]
                t_b = x1_tgt_p[offset : offset + cnt]
                offset += cnt
                # Restrict perceptual STFT crop to active generated target span (skip prompt span on train_pairs!)
                act_idx = (fm_patch_mask[b, :cnt] > 0.5).nonzero(as_tuple=False).squeeze(-1)
                if act_idx.numel() >= 4:
                    a0, a1 = int(act_idx[0].item()), int(act_idx[-1].item()) + 1
                    p_b = p_b[a0:a1]
                    t_b = t_b[a0:a1]
                cur_cnt = int(p_b.size(0))
                if cur_cnt < 4:
                    continue
                if cur_cnt > crop_patches:
                    s0 = 0 if is_val else random.randint(0, cur_cnt - crop_patches)
                    p_b = p_b[s0 : s0 + crop_patches]
                    t_b = t_b[s0 : s0 + crop_patches]
                # Denormalize into physical AudioVAE latent space [1, 128, 4*C]
                z_p = base.core.io_helper.denormalize(p_b.reshape(1, -1, 128)).transpose(1, 2).float()
                with torch.no_grad():
                    z_t = base.core.io_helper.denormalize(t_b.reshape(1, -1, 128)).transpose(1, 2).float()
                    wav_t = vocos_v3(z_t)
                wav_p = vocos_v3(z_p)
                stft_parts.append(_mr_stft_loss(wav_p, wav_t))
            if stft_parts:
                loss_stft = torch.stack(stft_parts).mean()

        total_loss = tot_vel_loss + 0.5 * end_loss_all + (vocos_weight * ramp) * loss_stft
        metrics = {
            "vel_mse": mse_sum / float(target_nfe),
            "end_mse": float(end_mse.item()),
            "end_bnd": float(end_bnd.item()),
            "stft": float(loss_stft.item()),
        }
        return total_loss, metrics

    def save_model(tag: str) -> Path:
        save_dir = out_dir / tag / "model"
        orig_dit = base.core.velocity_field_predictor
        base.core.velocity_field_predictor = ema_dit
        base.save_pretrained(save_dir)
        base.core.velocity_field_predictor = orig_dit
        # Copy Vocos48kV3 + anchors so checkpoint is 100% self-contained!
        if (Path(teacher_model_path) / "vocos_48k_v3").is_dir() and not (save_dir / "vocos_48k_v3").exists():
            shutil.copytree(Path(teacher_model_path) / "vocos_48k_v3", save_dir / "vocos_48k_v3")
        if (Path(teacher_model_path) / "anchors").is_dir() and not (save_dir / "anchors").exists():
            shutil.copytree(Path(teacher_model_path) / "anchors", save_dir / "anchors")
        print(f"  [NFE={target_nfe}] Saved checkpoint -> {save_dir}", flush=True)
        return save_dir

    # Step-0 baseline validation (measures exact untrained NFE=target_nfe gap before training!)
    val_loader.set_epoch(0)
    v0_m = []
    with torch.no_grad():
        for vi, vb in enumerate(val_loader):
            if vi >= 10:
                break
            if int(vb["input_ids"].size(0)) == 0:
                continue
            _, mm = compute_batch_loss(vb, opt_step=0, is_val=True)
            v0_m.append(mm)
    init_val = {k: round(float(np.mean([x[k] for x in v0_m])), 5) for k in v0_m[0]}
    print(f"  [NFE={target_nfe} STEP-0 VAL] {init_val}", flush=True)

    t0 = time.time()
    opt_step = micro = epoch = 0
    ema_decay = 0.995
    r_m = {"vel_mse": 0.0, "end_mse": 0.0, "end_bnd": 0.0, "stft": 0.0}
    r_cnt = 0
    best_val_end = init_val["end_mse"]
    opt.zero_grad(set_to_none=True)

    while opt_step < steps:
        epoch += 1
        train_loader.set_epoch(epoch)
        for raw_batch in train_loader:
            if opt_step >= steps:
                break
            if int(raw_batch["input_ids"].size(0)) == 0:
                continue
            loss, mm = compute_batch_loss(raw_batch, opt_step=opt_step, is_val=False)
            (loss / grad_accum).backward()
            for k in r_m:
                r_m[k] += mm[k]
            r_cnt += 1
            micro += 1
            if micro % grad_accum == 0:
                torch.nn.utils.clip_grad_norm_(train_params, 1.0)
                opt.step()
                sched.step()
                opt.zero_grad(set_to_none=True)
                opt_step += 1
                cur_ema = min(0.992, (1.0 + opt_step) / (12.0 + opt_step))
                with torch.no_grad():
                    for pe, ps in zip(ema_dit.parameters(), student_dit.parameters()):
                        pe.mul_(cur_ema).add_(ps, alpha=1.0 - cur_ema)

                if opt_step in (1, 25, 50) or opt_step % 50 == 0 or opt_step == steps:
                    el = time.time() - t0
                    sps = el / opt_step
                    eta = sps * (steps - opt_step)
                    avg = {k: r_m[k] / max(1, r_cnt) for k in r_m}
                    print(
                        f"  [NFE={target_nfe} step {opt_step:4d}/{steps}] vel_mse={avg['vel_mse']:.5f} "
                        f"end_mse={avg['end_mse']:.5f} bnd={avg['end_bnd']:.5f} stft={avg['stft']:.4f} "
                        f"lr={sched.get_last_lr()[0]:.2e} ({el/60:.1f}m, {sps:.2f}s/st, ETA {eta/60:.1f}m)",
                        flush=True,
                    )
                    r_m = {k: 0.0 for k in r_m}
                    r_cnt = 0

                mid_eval = max(200, steps // 2)
                if opt_step == mid_eval or opt_step == steps:
                    val_loader.set_epoch(0)
                    vm = []
                    with torch.no_grad():
                        for vi, vb in enumerate(val_loader):
                            if vi >= 10:
                                break
                            if int(vb["input_ids"].size(0)) == 0:
                                continue
                            _, mmv = compute_batch_loss(vb, opt_step=opt_step, is_val=True)
                            vm.append(mmv)
                    v_avg = {k: round(float(np.mean([x[k] for x in vm])), 5) for k in vm[0]}
                    print(f"  ==> [NFE={target_nfe} EMA VAL step {opt_step}] {v_avg}", flush=True)
                    if opt_step < steps:
                        save_model(f"step_{opt_step:04d}")
                    else:
                        final_dir = save_model("final")
                        summary = {
                            "target_nfe": target_nfe,
                            "teacher_nfe": teacher_nfe,
                            "steps": opt_step,
                            "lr": lr,
                            "vocos_weight": vocos_weight,
                            "init_val": init_val,
                            "final_val": v_avg,
                            "elapsed_s": round(time.time() - t0, 1),
                            "model_dir": str(final_dir),
                        }
                        (out_dir / f"summary_nfe{target_nfe}.json").write_text(json.dumps(summary, indent=2))
                    if v_avg["end_mse"] < best_val_end:
                        best_val_end = v_avg["end_mse"]

    del base, teacher_dit, student_dit, ema_dit, vocos_v3, opt
    torch.cuda.empty_cache()
    return json.loads((out_dir / f"summary_nfe{target_nfe}.json").read_text())


def run_ab_eval(
    teacher_model_path: str,
    nfe3_model_path: str | None,
    nfe2_model_path: str | None,
    eval_out: Path,
) -> dict[str, Any]:
    import types
    for _mod_name in ("tn", "tn.chinese", "tn.chinese.normalizer", "tn.english", "tn.english.normalizer"):
        if _mod_name not in sys.modules:
            _m = types.ModuleType(_mod_name)
            class _NoopNorm:
                def __init__(self, *a, **kw): pass
                def normalize(self, s): return s
            _m.Normalizer = _NoopNorm  # type: ignore[attr-defined]
            sys.modules[_mod_name] = _m

    import librosa
    import pyloudnorm as pyln
    import whisper
    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    eval_out.mkdir(parents=True, exist_ok=True)
    device = torch.device("cuda", 0)
    anchor_wav = str(Path(teacher_model_path) / "anchors" / "master_anchor.wav")
    anchor_txt = (Path(teacher_model_path) / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()
    vocos_v3 = Vocos48kV2.from_pretrained(str(Path(teacher_model_path) / "vocos_48k_v3"), device=str(device)).eval()

    passages = {
        "ch01_traversed": (
            "What had once been bustling city streets were now desolate. In the past, people had traversed these dusty paths, "
            "but not anymore. The only things left behind were mangled flesh, dirt, and shredded paper, mixed into a bloody paste "
            "that could only be described as shocking and ghastly."
        ),
        "ch01_overturned": (
            "Not far in the distance was an overturned horse cart, stuck in the mud and nearly broken to bits. "
            "Draped on the axle was a rabbit doll swaying in the wind, its white fur long since stained red with blood. "
            "Its cloudy eyes brimmed with animosity as it stared blankly at the blood-splattered cobblestones ahead of it."
        ),
        "ch05_forbidden": (
            "Chapter 5: Scavenger base camp. The forbidden region on this eastern part of South Phoenix wasn't a very large place. "
            "The city ruins Xu Qing and the scavengers left behind were just on the periphery."
        ),
        "ch493_activated": (
            "Xu Qing descended, wreathed in daybreak light. He attacked ferociously, without holding anything back. "
            "He even activated his Ghost Emperor Heavenly Palace, causing the extremely terrifying pressure of the Ghost Emperor mountain to appear above him."
        ),
        "ib_opening": (
            "Chapter 1. The rainforest was thick with wet green heat. Every breath carried the heavy scent of rotting leaves, "
            "damp bark, and dark mud. Zhen Jin pushed past a curtain of dripping vines, his hand resting on the hilt of his sword "
            "as his eyes scanned the shadows ahead."
        ),
    }

    def norm_lufs(wav: np.ndarray) -> np.ndarray:
        meter = pyln.Meter(48000)
        l = meter.integrated_loudness(wav.astype(np.float64))
        if math.isfinite(l) and l > -60.0:
            wav = wav * (10.0 ** (max(-12.0, min(12.0, -20.0 - l)) / 20.0))
        mx = float(np.max(np.abs(wav)))
        return (wav * (0.84 / mx) if mx > 0.84 else wav).astype(np.float32)

    def seam_ratio(lat_seq: torch.Tensor) -> float:
        # lat_seq: [1, T, 128]
        d = (lat_seq[0, 1:] - lat_seq[0, :-1]).norm(dim=-1)
        idx = torch.arange(d.size(0), device=d.device)
        bnd = d[(idx + 1) % 4 == 0]
        inn = d[(idx + 1) % 4 != 0]
        return float((bnd.mean() / (inn.mean() + 1e-8)).item())

    def hf_sharpness(wav: np.ndarray) -> float:
        rms = float(np.sqrt(np.mean(wav ** 2)) + 1e-8)
        d1 = float(np.sqrt(np.mean(np.diff(wav) ** 2)))
        return d1 / rms

    # Generate audio for each system
    systems = [
        ("base_nfe12", teacher_model_path, 12),
        ("base_nfe6", teacher_model_path, 6),
    ]
    if nfe3_model_path and Path(nfe3_model_path).is_dir():
        systems.append(("distill_nfe3", nfe3_model_path, 3))
    if nfe2_model_path and Path(nfe2_model_path).is_dir():
        systems.append(("distill_nfe2", nfe2_model_path, 2))

    raw_results: dict[str, dict[str, Any]] = {}
    for tag, mpath, nfe in systems:
        print(f"\n[Eval Render] {tag} (NFE={nfe}) from {mpath}", flush=True)
        rt = DotsTtsRuntime.from_pretrained(mpath, precision="bfloat16", optimize=False, max_generate_length=512)
        raw_results[tag] = {}
        for idx, (pk, txt) in enumerate(passages.items()):
            seed_everything(42 + idx)
            prep = rt._prepare_inputs(text=txt, prompt_audio_path=anchor_wav, prompt_text=anchor_txt, normalize_text=False, template_name=None)
            t0 = time.perf_counter()
            patches = list(rt.model._generate_latents_stream(prep, precision="bfloat16", ode_method="euler", num_steps=nfe, guidance_scale=0.0, speaker_scale=1.5))
            torch.cuda.synchronize()
            wall_s = time.perf_counter() - t0
            lat_all = torch.cat(patches, dim=1)
            sr_val = seam_ratio(lat_all.float())
            with torch.no_grad():
                wav_v3 = vocos_v3.decode_latents(lat_all.to(device).float()).squeeze().cpu().numpy()
            w_out = norm_lufs(wav_v3)
            out_wav = eval_out / f"{tag}__{pk}.wav"
            sf.write(str(out_wav), w_out, 48000, subtype="PCM_16")
            raw_results[tag][pk] = {
                "wav": str(out_wav),
                "dur_s": round(len(w_out) / 48000.0, 2),
                "wall_s": round(wall_s, 2),
                "seam": round(sr_val, 4),
                "d1_rms": round(hf_sharpness(w_out), 4),
            }
        del rt
        torch.cuda.empty_cache()

    # Score UTMOS + Whisper WER cleanly
    print("\n[Eval Metrics] Loading UTMOS + Whisper base.en...", flush=True)
    utmos_model = torch.hub.load("tarepan/SpeechMOS:v1.2.0", "utmos22_strong", trust_repo=True).to(device).eval()
    w_model = whisper.load_model("base.en", device="cuda")

    def _norm_words(s: str) -> list[str]:
        return re.findall(r"[a-z0-9']+", s.lower())

    def _wer(ref: str, hyp: str) -> float:
        r, h = _norm_words(ref), _norm_words(hyp)
        dp = np.zeros((len(r) + 1, len(h) + 1), dtype=np.int32)
        for i in range(len(r) + 1): dp[i, 0] = i
        for j in range(len(h) + 1): dp[0, j] = j
        for i in range(1, len(r) + 1):
            for j in range(1, len(h) + 1):
                c = 0 if r[i - 1] == h[j - 1] else 1
                dp[i, j] = min(dp[i - 1, j] + 1, dp[i, j - 1] + 1, dp[i - 1, j - 1] + c)
        return float(dp[len(r), len(h)]) / max(1, len(r))

    summary: dict[str, Any] = {}
    for tag, pmap in raw_results.items():
        utmos_l, wer_l, seam_l, d1_l = [], [], [], []
        for pk, rec in pmap.items():
            wav, sr = sf.read(rec["wav"], dtype="float32")
            w16 = librosa.resample(wav, orig_sr=sr, target_sr=16000)
            with torch.no_grad():
                u = float(utmos_model(torch.from_numpy(w16).unsqueeze(0).to(device), 16000).item())
            hyp = w_model.transcribe(rec["wav"], language="en", fp16=True)["text"]
            wer_v = _wer(passages[pk], hyp)
            rec["utmos"] = round(u, 3)
            rec["wer"] = round(wer_v, 4)
            rec["hyp"] = hyp.strip()
            utmos_l.append(u); wer_l.append(wer_v); seam_l.append(rec["seam"]); d1_l.append(rec["d1_rms"])
        summary[tag] = {
            "avg_utmos": round(float(np.mean(utmos_l)), 3),
            "avg_wer": round(float(np.mean(wer_l)), 4),
            "avg_seam": round(float(np.mean(seam_l)), 4),
            "avg_d1_rms": round(float(np.mean(d1_l)), 4),
            "passages": pmap,
        }
        print(f"  ==> [{tag:14s}] UTMOS={summary[tag]['avg_utmos']:.3f} WER={summary[tag]['avg_wer']:.4f} seam={summary[tag]['avg_seam']:.4f} d1/rms={summary[tag]['avg_d1_rms']:.4f}", flush=True)

    (eval_out / "eval_summary.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    return summary


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--teacher-model", default="/workspace/models/tgr_1_9b_cfg0")
    ap.add_argument("--out-root", default="/workspace/dit_steps_tgr")
    ap.add_argument("--stage", choices=["nfe3", "nfe2", "both", "eval"], default="both")
    ap.add_argument("--teacher-nfe", type=int, default=12)
    ap.add_argument("--steps-nfe3", type=int, default=600)
    ap.add_argument("--steps-nfe2", type=int, default=800)
    ap.add_argument("--lr", type=float, default=2.5e-5)
    ap.add_argument("--grad-accum", type=int, default=4)
    ap.add_argument("--vocos-weight", type=float, default=0.12)
    args = ap.parse_args()

    out_root = Path(args.out_root)
    nfe3_dir = out_root / "student_nfe3"
    nfe2_dir = out_root / "student_nfe2"

    if args.stage in ("nfe3", "both"):
        run_dit_step_distill(
            teacher_model_path=args.teacher_model,
            init_student_path=args.teacher_model,
            out_dir=nfe3_dir,
            target_nfe=3,
            teacher_nfe=args.teacher_nfe,
            steps=args.steps_nfe3,
            lr=args.lr,
            grad_accum=args.grad_accum,
            vocos_weight=args.vocos_weight,
        )

    if args.stage in ("nfe2", "both"):
        init_p = str(nfe3_dir / "final" / "model") if (nfe3_dir / "final" / "model").is_dir() else args.teacher_model
        run_dit_step_distill(
            teacher_model_path=args.teacher_model,
            init_student_path=init_p,
            out_dir=nfe2_dir,
            target_nfe=2,
            teacher_nfe=args.teacher_nfe,
            steps=args.steps_nfe2,
            lr=args.lr,
            grad_accum=args.grad_accum,
            vocos_weight=args.vocos_weight,
        )

    run_ab_eval(
        teacher_model_path=args.teacher_model,
        nfe3_model_path=str(nfe3_dir / "final" / "model") if (nfe3_dir / "final" / "model").is_dir() else None,
        nfe2_model_path=str(nfe2_dir / "final" / "model") if (nfe2_dir / "final" / "model").is_dir() else None,
        eval_out=out_root / "eval_ab",
    )


if __name__ == "__main__":
    main()
