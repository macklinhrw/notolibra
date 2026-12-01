#!/usr/bin/env python3
"""V2 Shifted 2x Progressive DiT Distillation for 1.90B `dots.tts` (`shift=0.4` grid).

Fixes all 3 root causes diagnosed from V1:
  1. Non-uniform low-t shifted grid `t(u) = s*u / (1 + (s-1)*u)` with `s = 0.4`, matching where
     DiT ODE curvature actually lives (`t in [0, 0.35]`):
       - Stage 1 (6 -> 3): Teacher = frozen `base` at `NFE=6 shift=0.4` (UTMOS 4.111!)
                           Student = `NFE=3 shift=0.4` `[0.0, 0.1667, 0.4444, 1.0]` (2 substeps/step!)
       - Stage 2 (8 -> 4): Teacher = frozen `base` at `NFE=8 shift=0.4` (UTMOS ~4.15!)
                           Student = `NFE=4 shift=0.4` `[0.0, 0.1176, 0.2857, 0.5455, 1.0]` (2 substeps/step!)
       - Stage 3 (4 -> 2): Teacher = distilled `NFE=4 shift=0.4` EMA
                           Student = `NFE=2 shift=0.4` `[0.0, 0.2857, 1.0]` (strict 2x halving!)
  2. Supervise directly in physical next-state latent space `x_next = x_in + dt_k * v_pred`
     (so small `dt_0` doesn't starve the final denoising step), with intra-patch delta + latent std
     preservation — and ZERO broken parallel-patch Vocos STFT or cross-patch seam loss!
  3. Proper LR (`1.2e-4`, 4x V1) + 1,000 steps per stage (~3x faster/step without parallel Vocos STFT).

Leaves unpruned 28L Qwen2.5 LLM and 4L PatchEncoder 100% frozen.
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
import types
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


def shifted_grid(nfe: int, shift: float = 0.4) -> list[float]:
    u = np.linspace(0.0, 1.0, int(nfe) + 1, dtype=np.float64)
    if abs(shift - 1.0) < 1e-6:
        return u.tolist()
    s = float(shift)
    g = np.clip((s * u) / (1.0 + (s - 1.0) * u), 0.0, 1.0)
    g[0] = 0.0
    g[-1] = 1.0
    return g.tolist()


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
        # Match core.py:145 directly: pass latent_lengths
        patch_embs = core.patch_encoder(pe_in, x_lens=latent_lengths)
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


def _pseudo_huber(diff: torch.Tensor, c: float = 0.04) -> torch.Tensor:
    return torch.sqrt(diff.pow(2) + c * c) - c


def run_progressive_halving_stage(
    *,
    base_model_path: str,
    teacher_model_path: str,
    init_student_path: str,
    out_dir: Path,
    teacher_nfe: int,
    student_nfe: int,
    time_shift: float = 0.4,
    steps: int = 1000,
    lr: float = 1.2e-4,
    grad_accum: int = 4,
    on_policy_prob: float = 0.5,
    max_audio_s: float = 36.0,
    max_samples: int = 2,
) -> dict[str, Any]:
    from dots_tts.config import app as app_config
    from dots_tts.data import builders as data_module
    from dots_tts.models.dots_tts.model import DotsTtsModel

    assert teacher_nfe % student_nfe == 0, f"teacher_nfe={teacher_nfe} must be divisible by student_nfe={student_nfe}"
    substeps = teacher_nfe // student_nfe
    grid_T = shifted_grid(teacher_nfe, time_shift)
    grid_S = [grid_T[k * substeps] for k in range(student_nfe + 1)]

    device = torch.device("cuda", 0)
    torch.manual_seed(100 + student_nfe)
    random.seed(100 + student_nfe)
    np.random.seed(100 + student_nfe)
    torch.backends.cuda.matmul.allow_tf32 = True
    out_dir.mkdir(parents=True, exist_ok=True)

    cfg_path = out_dir / f"data_nfe{student_nfe}.yaml"
    _prepare_tgr_yaml(
        cfg_path,
        pretrained_model_path=base_model_path,
        output_dir=str(out_dir),
        max_train_steps=steps,
        lr=lr,
        grad_accum=grad_accum,
        max_audio_s=max_audio_s,
        max_samples=max_samples,
    )

    print(
        f"\n================ V2 Shifted 2x Progressive Halving: "
        f"Teacher NFE={teacher_nfe} -> Student NFE={student_nfe} (shift={time_shift}, {substeps} substeps/step) ================",
        flush=True,
    )
    print(f"  grid_T={[round(x, 4) for x in grid_T]}", flush=True)
    print(f"  grid_S={[round(x, 4) for x in grid_S]}", flush=True)
    print(f"  teacher={teacher_model_path}\n  init_student={init_student_path}\n  out={out_dir}", flush=True)

    # Shared frozen base (LLM + 4L PE + AudioVAE + xvector)
    base = DotsTtsModel.from_pretrained(base_model_path).to(device).eval()
    for p in base.parameters():
        p.requires_grad_(False)
    base.core.llm.to(torch.bfloat16)
    base.core.patch_encoder.to(torch.bfloat16)

    # Frozen teacher DiT (bf16)
    if Path(teacher_model_path).resolve() == Path(base_model_path).resolve():
        teacher_dit = copy.deepcopy(base.core.velocity_field_predictor).to(device=device, dtype=torch.bfloat16).eval()
    else:
        t_tmp = DotsTtsModel.from_pretrained(teacher_model_path)
        teacher_dit = copy.deepcopy(t_tmp.core.velocity_field_predictor).to(device=device, dtype=torch.bfloat16).eval()
        del t_tmp
        torch.cuda.empty_cache()
    for p in teacher_dit.parameters():
        p.requires_grad_(False)

    # Trainable student DiT (FP32 master weights — copy from FP32 base when starting from base, not bf16 teacher!)
    if Path(init_student_path).resolve() == Path(base_model_path).resolve():
        student_dit = copy.deepcopy(base.core.velocity_field_predictor).to(device=device, dtype=torch.float32)
    elif Path(init_student_path).resolve() == Path(teacher_model_path).resolve():
        student_dit = copy.deepcopy(teacher_dit).to(device=device, dtype=torch.float32)
    else:
        s_tmp = DotsTtsModel.from_pretrained(init_student_path)
        student_dit = copy.deepcopy(s_tmp.core.velocity_field_predictor).to(device=device, dtype=torch.float32)
        del s_tmp
        torch.cuda.empty_cache()

    # Keep duration_embedder strictly zeroed & frozen
    with torch.no_grad():
        for mod in (student_dit, teacher_dit):
            if hasattr(mod, "duration_embedder") and mod.duration_embedder is not None:
                for p in mod.duration_embedder.parameters():
                    p.zero_()
                    p.requires_grad_(False)

    for name, p in student_dit.named_parameters():
        p.requires_grad_("duration_embedder" not in name)

    ema_dit = copy.deepcopy(student_dit).eval()
    for p in ema_dit.parameters():
        p.requires_grad_(False)

    acc = _SingleAcc()
    app_cfg = app_config.load_config(str(cfg_path))
    tokenizer = base.tokenizer
    train_ds = data_module.build_training_dataset(app_cfg.train_data, tokenizer=tokenizer, seed=100 + student_nfe, accelerator=acc)
    train_loader = data_module.build_training_dataloader(train_ds, app_cfg.train_data, tokenizer=tokenizer)
    val_cfg = app_cfg.val_data.model_copy(deep=True)
    val_cfg.num_tokens_per_epoch = None
    val_ds = data_module.build_validation_dataset(val_cfg, tokenizer=tokenizer, seed=42, accelerator=acc)
    val_loader = data_module.build_validation_dataloader(val_ds, val_cfg, tokenizer=tokenizer)

    train_params = [p for p in student_dit.parameters() if p.requires_grad]
    opt = torch.optim.AdamW(train_params, lr=lr, weight_decay=0.005, betas=(0.9, 0.99))

    def lr_lambda(step: int) -> float:
        warmup = min(40, max(15, steps // 20))
        if step < warmup:
            return float(step + 1) / float(warmup)
        prog = (step - warmup) / max(1, steps - warmup)
        return 0.05 + 0.95 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

    sched = torch.optim.lr_scheduler.LambdaLR(opt, lr_lambda)

    # Mild boundary emphasis within each 4-frame patch (no cross-patch seam against discontinuous parallel teacher!)
    frame_w = torch.tensor([1.2, 1.0, 1.0, 1.1], device=device, dtype=torch.float32)
    frame_w = frame_w / frame_w.mean()
    speaker_scale = 1.5
    ps = int(base.core.latent_patch_size)

    def move_batch(b: dict[str, Any]) -> dict[str, Any]:
        return {k: (v.to(device, non_blocking=True) if torch.is_tensor(v) else v) for k, v in b.items()}

    def run_dit_once(dit_mod: nn.Module, hid_fm, latents_norm, latent_lengths, output_span_mask, zero_cfg, xt, t_val: float, xvec_cond):
        B = hid_fm.size(0)
        t_vec = torch.full((B,), float(t_val), device=device, dtype=torch.bfloat16)
        prefix = base.core.io_helper.prepare_meanflow_inputs_for_dit(
            hiddens=hid_fm.float(),
            latents=latents_norm,
            latent_lens=latent_lengths,
            hidden_proj=base.core.hidden_proj,
            latent_proj=base.core.latent_proj,
            noisy_proj=base.core.coordinate_proj,
            span_mask=output_span_mask,
            hidden_patch_size=base.core.hidden_patch_size,
            latent_patch_size=ps,
            cfg_mask=zero_cfg,
            noise_latents=xt,
        )
        vt = dit_mod(
            x=prefix["fm_seq"].to(torch.bfloat16),
            timesteps=t_vec,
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
            latent_patch_size=ps,
        ).float()

    def scatter_patch_to_seq(p_vals: torch.Tensor, lat_shape: tuple[int, ...], output_span_mask: torch.Tensor, latent_lengths: torch.Tensor) -> torch.Tensor:
        B, T_lat, D = lat_shape
        out = p_vals.new_zeros((B, T_lat, D))
        offset = 0
        for b in range(B):
            cnt = int(output_span_mask[b].sum().item())
            if cnt <= 0:
                continue
            n_lat_patches = int(latent_lengths[b].item()) // ps
            start_p = n_lat_patches - cnt
            out[b, start_p * ps : n_lat_patches * ps] = p_vals[offset : offset + cnt].reshape(cnt * ps, D)
            offset += cnt
        return out

    def extract_out_patches(seq_lat: torch.Tensor, output_span_mask: torch.Tensor, latent_lengths: torch.Tensor) -> torch.Tensor:
        parts = []
        for b in range(seq_lat.size(0)):
            cnt = int(output_span_mask[b].sum().item())
            if cnt <= 0:
                continue
            n_lat_patches = int(latent_lengths[b].item()) // ps
            start_p = n_lat_patches - cnt
            parts.append(seq_lat[b, start_p * ps : n_lat_patches * ps].reshape(cnt, ps, -1))
        return torch.cat(parts, dim=0)

    def flat_mask(output_span_mask: torch.Tensor, fm_patch_mask: torch.Tensor) -> torch.Tensor:
        parts = []
        for b in range(output_span_mask.size(0)):
            cnt = int(output_span_mask[b].sum().item())
            if cnt > 0:
                parts.append(fm_patch_mask[b, :cnt].float())
        return torch.cat(parts, dim=0)

    def state_losses(pred_x: torch.Tensor, tgt_x: torch.Tensor, w: torch.Tensor, match_std: bool = False) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor]:
        ws = w.sum().clamp(min=1e-6)
        err = pred_x - tgt_x
        per_mse = (err.pow(2).mean(dim=-1) * frame_w.view(1, 4)).mean(dim=-1)
        per_hub = (_pseudo_huber(err, c=0.04).mean(dim=-1) * frame_w.view(1, 4)).mean(dim=-1)
        intra = ((pred_x[:, 1:] - pred_x[:, :-1]) - (tgt_x[:, 1:] - tgt_x[:, :-1])).pow(2).mean(dim=(1, 2))
        l_mse = (per_mse * w).sum() / ws
        l_hub = (per_hub * w).sum() / ws
        l_intra = (intra * w).sum() / ws
        l_std = l_mse.new_zeros(())
        if match_std:
            # Prevent latent variance/amplitude collapse on big steps!
            active = w > 0.5
            if active.any():
                p_act = pred_x[active]
                t_act = tgt_x[active]
                # Match per-channel std + per-patch RMS energy
                p_ch_std = p_act.reshape(-1, p_act.size(-1)).std(dim=0)
                t_ch_std = t_act.reshape(-1, t_act.size(-1)).std(dim=0)
                p_rms = p_act.pow(2).mean(dim=(1, 2)).sqrt()
                t_rms = t_act.pow(2).mean(dim=(1, 2)).sqrt()
                l_std = F.mse_loss(p_ch_std, t_ch_std) + F.mse_loss(p_rms, t_rms)
        return l_mse + 0.5 * l_hub + 0.35 * l_intra + 0.25 * l_std, l_mse, l_std

    def compute_batch_loss(raw_batch: dict[str, Any], is_val: bool = False, cur_on_policy_prob: float | None = None) -> tuple[torch.Tensor, dict[str, float]]:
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
        w_flat = flat_mask(output_span_mask, fm_patch_mask)

        # 1. Shared frozen LLM + 4L PE + speaker cond
        with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
            llm_hid, in_emb = _run_llm_hiddens(base.core, input_ids, input_ids_lengths, input_span_mask, latents_raw, latent_lengths)
            hid_fm = torch.where(output_span_mask.unsqueeze(-1), llm_hid, in_emb)
            xvec_cond = base.core.xvec_proj(processed["xvector"].float() * speaker_scale)

        # 2. Exact frozen teacher ODE trajectory on shifted grid_T!
        z0 = torch.randn_like(latents_norm)
        teacher_ckpts_seq = [z0]
        x_cur = z0
        with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
            for ti in range(teacher_nfe):
                t0, t1 = grid_T[ti], grid_T[ti + 1]
                dt_t = t1 - t0
                v_t_p = run_dit_once(teacher_dit, hid_fm, latents_norm, latent_lengths, output_span_mask, zero_cfg, x_cur, t0, xvec_cond)
                x_cur = x_cur + dt_t * scatter_patch_to_seq(v_t_p, latents_norm.shape, output_span_mask, latent_lengths)
                if (ti + 1) % substeps == 0:
                    teacher_ckpts_seq.append(x_cur)
        teacher_ckpts_p = [extract_out_patches(s, output_span_mask, latent_lengths) for s in teacher_ckpts_seq]

        # 3. Student rollout on exact subgrid grid_S (ramped on-policy during train; 100% on-policy during val)
        dit_fn = ema_dit if is_val else student_dit
        p_on = on_policy_prob if cur_on_policy_prob is None else cur_on_policy_prob
        batch_on_policy = is_val or (random.random() < p_on)
        x_s_seq = z0
        tot_loss = latents_norm.new_zeros(())
        step_mse_sum = 0.0
        per_step_mses: list[float] = []
        end_mse_val = 0.0
        std_loss_val = 0.0
        std_ratio = 1.0

        for k in range(student_nfe):
            t0, t1 = grid_S[k], grid_S[k + 1]
            dt_k = t1 - t0
            use_on_policy = batch_on_policy and (k > 0)
            x_in_seq = x_s_seq.detach() if use_on_policy else teacher_ckpts_seq[k]
            x_in_p = extract_out_patches(x_in_seq, output_span_mask, latent_lengths)

            with torch.autocast("cuda", dtype=torch.bfloat16):
                v_pred_p = run_dit_once(dit_fn, hid_fm, latents_norm, latent_lengths, output_span_mask, zero_cfg, x_in_seq, t0, xvec_cond)

            # Supervise next-state x_{k+1} = x_in + dt_k * v_pred, balanced by 1/dt_k so early
            # high-curvature steps (small dt_0) receive strong gradients alongside the final step!
            x_next_pred_p = x_in_p + dt_k * v_pred_p
            x_next_tgt_p = teacher_ckpts_p[k + 1]
            is_final = (k == student_nfe - 1)
            l_step, l_mse, l_std = state_losses(x_next_pred_p, x_next_tgt_p, w_flat, match_std=is_final)

            # Weight each step by 1 / max(dt_k, 0.12) (gives dt_k-linear velocity scaling instead of dt_k^2 starvation)
            inv_dt = 1.0 / max(dt_k, 0.12)
            step_w = 1.35 * inv_dt if is_final else inv_dt
            tot_loss = tot_loss + step_w * (l_step - 0.25 * l_std) + (0.35 * l_std if is_final else 0.0)
            step_mse_sum += float(l_mse.item())
            per_step_mses.append(float(l_mse.item()))

            x_s_seq = x_in_seq + dt_k * scatter_patch_to_seq(v_pred_p, latents_norm.shape, output_span_mask, latent_lengths)
            if is_final:
                end_mse_val = float(l_mse.item())
                std_loss_val = float(l_std.item())
                act = w_flat > 0.5
                if act.any():
                    std_ratio = float((x_next_pred_p[act].std() / (x_next_tgt_p[act].std() + 1e-6)).item())

        tot_loss = tot_loss / float(student_nfe)
        metrics = {
            "step_mse": step_mse_sum / float(student_nfe),
            "k0_mse": per_step_mses[0],
            "end_mse": end_mse_val,
            "std_loss": std_loss_val,
            "std_ratio": std_ratio,
        }
        return tot_loss, metrics

    def save_final() -> Path:
        save_dir = out_dir / "final" / "model"
        orig_dit = base.core.velocity_field_predictor
        base.core.velocity_field_predictor = ema_dit
        base.save_pretrained(save_dir)
        base.core.velocity_field_predictor = orig_dit
        # Symlink vocos_48k_v3 + anchors to save disk
        for sub in ("vocos_48k_v3", "anchors"):
            src = Path(base_model_path) / sub
            dst = save_dir / sub
            if src.is_dir() and not dst.exists():
                os.symlink(str(src), str(dst))
        # Save exact grid metadata
        (save_dir / "ode_schedule.json").write_text(
            json.dumps({"nfe": student_nfe, "time_shift": time_shift, "grid": grid_S}, indent=2)
        )
        print(f"  [V2 NFE={student_nfe}] Saved final EMA checkpoint -> {save_dir}", flush=True)
        return save_dir

    # Step-0 validation baseline
    val_loader.set_epoch(0)
    v0_m = []
    with torch.no_grad():
        for vi, vb in enumerate(val_loader):
            if vi >= 10:
                break
            if int(vb["input_ids"].size(0)) == 0:
                continue
            _, mm = compute_batch_loss(vb, is_val=True)
            v0_m.append(mm)
    init_val = {k: round(float(np.mean([x[k] for x in v0_m])), 5) for k in v0_m[0]}
    print(f"  [V2 NFE={student_nfe} STEP-0 VAL] {init_val}", flush=True)

    t0 = time.time()
    opt_step = micro = epoch = 0
    r_m = {"step_mse": 0.0, "k0_mse": 0.0, "end_mse": 0.0, "std_loss": 0.0, "std_ratio": 0.0}
    r_gnorm = 0.0
    r_cnt = 0
    r_gcnt = 0
    best_val_end = init_val["end_mse"]
    best_ema_state: dict[str, torch.Tensor] | None = None
    best_val_step = 0
    best_val_dict = dict(init_val)
    opt.zero_grad(set_to_none=True)

    while opt_step < steps:
        epoch += 1
        train_loader.set_epoch(epoch)
        for raw_batch in train_loader:
            if opt_step >= steps:
                break
            if int(raw_batch["input_ids"].size(0)) == 0:
                continue
            # Ramp on-policy probability from 0.5 -> 0.85 over first 30% of steps so student masters true rollout!
            p_on = min(0.85, on_policy_prob + (0.85 - on_policy_prob) * min(1.0, opt_step / max(1, int(steps * 0.30))))
            loss, mm = compute_batch_loss(raw_batch, is_val=False, cur_on_policy_prob=p_on)
            (loss / grad_accum).backward()
            for k in r_m:
                r_m[k] += mm[k]
            r_cnt += 1
            micro += 1
            if micro % grad_accum == 0:
                gn = float(torch.nn.utils.clip_grad_norm_(train_params, 1.0).item())
                r_gnorm += gn
                r_gcnt += 1
                opt.step()
                sched.step()
                opt.zero_grad(set_to_none=True)
                opt_step += 1
                cur_ema = min(0.992, (1.0 + opt_step) / (15.0 + opt_step))
                with torch.no_grad():
                    for pe, ps_p in zip(ema_dit.parameters(), student_dit.parameters()):
                        pe.mul_(cur_ema).add_(ps_p, alpha=1.0 - cur_ema)

                if opt_step in (1, 25, 50) or opt_step % 100 == 0 or opt_step == steps:
                    el = time.time() - t0
                    sps = el / opt_step
                    eta = sps * (steps - opt_step)
                    avg = {k: r_m[k] / max(1, r_cnt) for k in r_m}
                    avg_gn = r_gnorm / max(1, r_gcnt)
                    print(
                        f"  [V2 NFE={student_nfe} step {opt_step:4d}/{steps}] k0={avg['k0_mse']:.5f} step={avg['step_mse']:.5f} "
                        f"end={avg['end_mse']:.5f} std_r={avg['std_ratio']:.3f} gn={avg_gn:.2f} "
                        f"lr={sched.get_last_lr()[0]:.2e} ({el/60:.1f}m, {sps:.2f}s/st, ETA {eta/60:.1f}m)",
                        flush=True,
                    )
                    r_m = {k: 0.0 for k in r_m}
                    r_gnorm = 0.0
                    r_cnt = 0
                    r_gcnt = 0

                if opt_step % 200 == 0 or opt_step == steps:
                    val_loader.set_epoch(0)
                    vm = []
                    with torch.no_grad():
                        for vi, vb in enumerate(val_loader):
                            if vi >= 10:
                                break
                            if int(vb["input_ids"].size(0)) == 0:
                                continue
                            _, mmv = compute_batch_loss(vb, is_val=True)
                            vm.append(mmv)
                    v_avg = {k: round(float(np.mean([x[k] for x in vm])), 5) for k in vm[0]}
                    marker = ""
                    if v_avg["end_mse"] < best_val_end:
                        best_val_end = v_avg["end_mse"]
                        best_val_step = opt_step
                        best_val_dict = dict(v_avg)
                        best_ema_state = {k: v.detach().cpu().clone() for k, v in ema_dit.state_dict().items()}
                        marker = " *BEST*"
                    print(f"  ==> [V2 NFE={student_nfe} EMA VAL step {opt_step}] {v_avg}{marker}", flush=True)
                    if opt_step == steps:
                        if best_ema_state is not None and best_val_step != opt_step and best_val_end < v_avg["end_mse"] * 0.98:
                            print(f"  [V2 NFE={student_nfe}] Restoring best EMA from step {best_val_step} (end_mse={best_val_end:.5f} vs final {v_avg['end_mse']:.5f})", flush=True)
                            ema_dit.load_state_dict({k: v.to(device) for k, v in best_ema_state.items()})
                        final_dir = save_final()
                        summary = {
                            "teacher_nfe": teacher_nfe,
                            "student_nfe": student_nfe,
                            "time_shift": time_shift,
                            "grid_S": grid_S,
                            "steps": opt_step,
                            "best_val_step": best_val_step,
                            "lr": lr,
                            "init_val": init_val,
                            "best_val": best_val_dict,
                            "final_val": v_avg,
                            "elapsed_s": round(time.time() - t0, 1),
                            "model_dir": str(final_dir),
                        }
                        (out_dir / f"summary_nfe{student_nfe}.json").write_text(json.dumps(summary, indent=2))

    del base, teacher_dit, student_dit, ema_dit, opt
    torch.cuda.empty_cache()
    return json.loads((out_dir / f"summary_nfe{student_nfe}.json").read_text())


def run_ab_eval_v2(
    base_model_path: str,
    nfe3_path: str | None,
    nfe4_path: str | None,
    nfe2_path: str | None,
    eval_out: Path,
    time_shift: float = 0.4,
) -> dict[str, Any]:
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
    from dots_tts.modules.backbone import dit_inference as di
    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    eval_out.mkdir(parents=True, exist_ok=True)
    device = torch.device("cuda", 0)
    anchor_wav = str(Path(base_model_path) / "anchors" / "master_anchor.wav")
    anchor_txt = (Path(base_model_path) / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()
    vocos_v3 = Vocos48kV2.from_pretrained(str(Path(base_model_path) / "vocos_48k_v3"), device=str(device)).eval()

    # Patch EagerDiTRunner._decode_meanflow to use our exact shifted grid + Euler/DPM-2M!
    MODE: list[Any] = ["euler", None]

    def _custom_decode_meanflow(self, *, sequence, fm_seq_len, g_cond, nfe):
        input_sequence, _cfg, attn_mask, pos_ids = self._prepare_inputs(sequence=sequence, fm_seq_len=fm_seq_len)
        z = torch.randn((sequence.size(0), self.latent_patch_size, self.latent_dim), dtype=sequence.dtype, device=sequence.device)
        solver, grid = MODE
        bs = sequence.size(0)
        latent_start = input_sequence.size(1) - self.latent_patch_size

        def vel(z_in, t_val):
            x = self._splat_noise(self.coordinate_proj(z_in), input_sequence)
            t_t = torch.full((bs,), float(t_val), device=sequence.device, dtype=sequence.dtype)
            return self.dit(x=x, timesteps=t_t, attn_mask=attn_mask, pos_ids=pos_ids, g_cond=g_cond.to(device=x.device, dtype=x.dtype))[:, latent_start:]

        if solver == "dpm2m":
            prev_v = prev_dt = None
            for i in range(len(grid) - 1):
                t0, t1 = grid[i], grid[i + 1]
                dt = t1 - t0
                v = vel(z, t0)
                if prev_v is None:
                    z = z + dt * v
                else:
                    r = dt / prev_dt
                    z = z + dt * ((1.0 + 0.5 * r) * v - 0.5 * r * prev_v)
                prev_v, prev_dt = v, dt
        else:
            for i in range(len(grid) - 1):
                t0, t1 = grid[i], grid[i + 1]
                z = z + vel(z, t0) * (t1 - t0)
        return z

    di.EagerDiTRunner._decode_meanflow = _custom_decode_meanflow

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
        d = (lat_seq[0, 1:] - lat_seq[0, :-1]).norm(dim=-1)
        idx = torch.arange(d.size(0), device=d.device)
        return float((d[(idx + 1) % 4 == 0].mean() / (d[(idx + 1) % 4 != 0].mean() + 1e-8)).item())

    def hf_sharpness(wav: np.ndarray) -> float:
        rms = float(np.sqrt(np.mean(wav ** 2)) + 1e-8)
        d1 = float(np.sqrt(np.mean(np.diff(wav) ** 2)))
        return d1 / rms

    # Group by model path so each model only loads once!
    groups: list[tuple[str, list[tuple[str, int, str, float]]]] = [
        (base_model_path, [
            ("base_nfe6_s04", 6, "euler", time_shift),
            ("base_nfe4_euler_s04", 4, "euler", time_shift),
            ("base_nfe4_dpm2m_s04", 4, "dpm2m", time_shift),
        ])
    ]
    if nfe4_path and Path(nfe4_path).is_dir():
        groups.append((nfe4_path, [
            ("v2_nfe4_euler_s04", 4, "euler", time_shift),
        ]))
    if nfe3_path and Path(nfe3_path).is_dir():
        groups.append((nfe3_path, [
            ("v2_nfe3_euler_s04", 3, "euler", time_shift),
        ]))
    if nfe2_path and Path(nfe2_path).is_dir():
        groups.append((nfe2_path, [
            ("v2_nfe2_euler_s04", 2, "euler", time_shift),
        ]))

    raw_results: dict[str, dict[str, Any]] = {}
    for mpath, specs in groups:
        print(f"\n[Eval Load] {mpath}", flush=True)
        rt = DotsTtsRuntime.from_pretrained(mpath, precision="bfloat16", optimize=False, max_generate_length=512)
        preps = [(pk, rt._prepare_inputs(text=txt, prompt_audio_path=anchor_wav, prompt_text=anchor_txt, normalize_text=False, template_name=None)) for pk, txt in passages.items()]
        for tag, nfe, solver, ts in specs:
            MODE[0], MODE[1] = solver, shifted_grid(nfe, ts)
            print(f"  [Render] {tag} (NFE={nfe}, {solver}, shift={ts})", flush=True)
            raw_results[tag] = {}
            for idx, (pk, prep) in enumerate(preps):
                seed_everything(42 + idx)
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
                    "lat_std": round(float(lat_all.float().std().item()), 4),
                }
        del rt
        torch.cuda.empty_cache()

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
        utmos_l, wer_l, seam_l, d1_l, std_l = [], [], [], [], []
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
            utmos_l.append(u); wer_l.append(wer_v); seam_l.append(rec["seam"]); d1_l.append(rec["d1_rms"]); std_l.append(rec["lat_std"])
        summary[tag] = {
            "avg_utmos": round(float(np.mean(utmos_l)), 3),
            "avg_wer": round(float(np.mean(wer_l)), 4),
            "avg_seam": round(float(np.mean(seam_l)), 4),
            "avg_d1_rms": round(float(np.mean(d1_l)), 4),
            "avg_lat_std": round(float(np.mean(std_l)), 4),
            "passages": pmap,
        }
        print(
            f"  ==> [{tag:20s}] UTMOS={summary[tag]['avg_utmos']:.3f} WER={summary[tag]['avg_wer']:.4f} "
            f"seam={summary[tag]['avg_seam']:.4f} d1={summary[tag]['avg_d1_rms']:.4f} std={summary[tag]['avg_lat_std']:.3f}",
            flush=True,
        )

    (eval_out / "eval_summary_v2.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    return summary


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--base-model", default="/workspace/models/tgr_1_9b_cfg0")
    ap.add_argument("--out-root", default="/workspace/dit_v2_tgr")
    ap.add_argument("--time-shift", type=float, default=0.4)
    ap.add_argument("--steps-nfe3", type=int, default=800)
    ap.add_argument("--steps-nfe4", type=int, default=600)
    ap.add_argument("--steps-nfe2", type=int, default=800)
    ap.add_argument("--lr", type=float, default=4.0e-5)
    ap.add_argument("--grad-accum", type=int, default=4)
    ap.add_argument("--stage", choices=["all", "nfe3", "nfe4_2", "eval"], default="all")
    args = ap.parse_args()

    out_root = Path(args.out_root)
    d3 = out_root / "student_nfe3"
    d4 = out_root / "student_nfe4"
    d2 = out_root / "student_nfe2"

    if args.stage in ("all", "nfe3"):
        # Strict 2x halving: Teacher NFE=6 shift=0.4 (UTMOS 4.111) -> Student NFE=3 shift=0.4!
        run_progressive_halving_stage(
            base_model_path=args.base_model,
            teacher_model_path=args.base_model,
            init_student_path=args.base_model,
            out_dir=d3,
            teacher_nfe=6,
            student_nfe=3,
            time_shift=args.time_shift,
            steps=args.steps_nfe3,
            lr=args.lr,
            grad_accum=args.grad_accum,
        )

    if args.stage in ("all", "nfe4_2"):
        # Strict 2x halving chain: Teacher NFE=8 shift=0.4 -> Student NFE=4 -> Student NFE=2!
        run_progressive_halving_stage(
            base_model_path=args.base_model,
            teacher_model_path=args.base_model,
            init_student_path=args.base_model,
            out_dir=d4,
            teacher_nfe=8,
            student_nfe=4,
            time_shift=args.time_shift,
            steps=args.steps_nfe4,
            lr=args.lr,
            grad_accum=args.grad_accum,
        )
        m4 = str(d4 / "final" / "model")
        run_progressive_halving_stage(
            base_model_path=args.base_model,
            teacher_model_path=m4,
            init_student_path=m4,
            out_dir=d2,
            teacher_nfe=4,
            student_nfe=2,
            time_shift=args.time_shift,
            steps=args.steps_nfe2,
            lr=args.lr,
            grad_accum=args.grad_accum,
        )

    run_ab_eval_v2(
        base_model_path=args.base_model,
        nfe3_path=str(d3 / "final" / "model") if (d3 / "final" / "model").is_dir() else None,
        nfe4_path=str(d4 / "final" / "model") if (d4 / "final" / "model").is_dir() else None,
        nfe2_path=str(d2 / "final" / "model") if (d2 / "final" / "model").is_dir() else None,
        eval_out=out_root / "eval_ab_v2",
        time_shift=args.time_shift,
    )


if __name__ == "__main__":
    main()
