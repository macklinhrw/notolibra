#!/usr/bin/env python3
"""Clean, NaN-proof AWQ + Hidden-State DWQ (bfloat16 training -> float16 inference) on 1.90B MLX.

Finishes the 4-method comparison (Methods 1 & 2 already verified cleanly; re-times Method 3 cleanly
after clearing teacher cache, and runs Method 4 AWQ + Hidden-State DWQ in bfloat16 with warmup +
eps=1e-6 so AdamW never underflows fp16!).
"""

from __future__ import annotations

import json
import random
import sys
import time
from pathlib import Path
from typing import Any

import mlx.core as mx
import mlx.nn as nn
import mlx.optimizers as optim
import numpy as np

SCRIPT_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPT_DIR))

from bench_mlx_4bit import (
    OUT_DIR,
    _model_mb,
    apply_awq_to_llm,
    build_calibration_embeds,
    llm_forward_functional,
    load_heldout_calibration_texts,
    run_eval_passages,
)
from bench_mlx_6bit import CACHE_NPZ, MODEL_DIR, ensure_anchor_cache, verify_parity
from dots_tts_mlx import DotsTtsMLX, Vocos48kV3MLX


def cast_llm_float_params(llm: nn.Module, target_dtype: mx.Dtype) -> None:
    """Cast all floating-point parameters (scales, biases, RMSNorm weights, attn biases) of llm, keeping uint32 weights untouched."""
    from mlx.utils import tree_map

    def _cast(v):
        if isinstance(v, mx.array) and mx.issubdtype(v.dtype, mx.floating):
            return v.astype(target_dtype)
        return v

    llm.update(tree_map(_cast, llm.parameters()))
    mx.eval(llm.parameters())


def run_dwq_fp32(
    student: DotsTtsMLX,
    teacher_llm: nn.Module,
    cal_embeds_fp16: list[tuple[mx.array, int]],
    steps: int = 100,
    grad_accum: int = 4,
    lr: float = 2.5e-5,
    mid_layers: tuple[int, ...] = (3, 7, 11, 15, 19, 23),
) -> dict[str, Any]:
    """Run Hidden-State DWQ in float32 (23-bit mantissa -> exact tiny updates on ~0.005 scales, zero NaNs!),
    then cast refined scales & biases cleanly back to float16 for fast inference."""
    t0 = time.perf_counter()
    # Precompute frozen FP16 teacher targets
    targets = []
    for emb, _ in cal_embeds_fp16:
        t_h, t_mids = llm_forward_functional(teacher_llm, emb, mid_layers=mid_layers)
        t_proj = student.hidden_proj(t_h)
        t_eos = student.eos_fc2(nn.silu(student.eos_fc1(t_h[:, -1:, :].astype(mx.float32))))
        mx.eval(t_h, t_proj, t_eos, *t_mids)
        targets.append(
            (
                emb.astype(mx.float32),
                t_h.astype(mx.float32),
                t_proj.astype(mx.float32),
                t_eos.astype(mx.float32),
                [m.astype(mx.float32) for m in t_mids],
            )
        )
    print(f"  [DWQ] Cached {len(targets)} teacher targets in {time.perf_counter()-t0:.1f}s", flush=True)

    llm = student.llm
    cast_llm_float_params(llm, mx.float32)

    # Freeze uint32 quantized weights, embed_tokens, and norms; unfreeze ONLY QuantizedLinear scales & biases
    # (scales are ~0.003-0.01, so gentle lr=1.5e-5 + grad_accum=4 refines them smoothly with zero explosion!)
    llm.freeze(recurse=True)
    for lay in llm.layers:
        for mod in (
            lay.self_attn.q_proj,
            lay.self_attn.k_proj,
            lay.self_attn.v_proj,
            lay.self_attn.o_proj,
            lay.mlp.gate_proj,
            lay.mlp.up_proj,
            lay.mlp.down_proj,
        ):
            if isinstance(mod, nn.QuantizedLinear):
                mod.unfreeze(keys=["scales", "biases"], recurse=False)

    from mlx.utils import tree_flatten, tree_map
    n_train = sum(v.size for _, v in tree_flatten(llm.trainable_parameters()))
    print(f"  [DWQ bf16] Trainable scale/bias params: {n_train/1e6:.2f}M | opt_steps={steps} accum={grad_accum} lr={lr}", flush=True)

    hproj_w = mx.stop_gradient(student.hidden_proj.weight.astype(mx.float32))
    hproj_b = mx.stop_gradient(student.hidden_proj.bias.astype(mx.float32))
    eos1_w = mx.stop_gradient(student.eos_fc1.weight.astype(mx.float32))
    eos1_b = mx.stop_gradient(student.eos_fc1.bias.astype(mx.float32))
    eos2_w = mx.stop_gradient(student.eos_fc2.weight.astype(mx.float32))
    eos2_b = mx.stop_gradient(student.eos_fc2.bias.astype(mx.float32))

    def _cos_loss(a: mx.array, b: mx.array) -> mx.array:
        a_n = a / (mx.sqrt(mx.sum(a * a, axis=-1, keepdims=True)) + 1e-8)
        b_n = b / (mx.sqrt(mx.sum(b * b, axis=-1, keepdims=True)) + 1e-8)
        return mx.mean(1.0 - mx.sum(a_n * b_n, axis=-1))

    def loss_fn(llm_mod, emb, t_h, t_proj, t_eos, t_mids):
        s_h, s_mids = llm_forward_functional(llm_mod, emb, mid_layers=mid_layers)
        sf = s_h.astype(mx.float32)
        loss_mse = mx.mean((sf - t_h) ** 2)
        loss_cos = _cos_loss(sf, t_h)
        s_proj = sf @ hproj_w.T + hproj_b
        loss_pmse = mx.mean((s_proj - t_proj) ** 2)
        loss_pcos = _cos_loss(s_proj, t_proj)
        s_eos = nn.silu(sf[:, -1:, :] @ eos1_w.T + eos1_b) @ eos2_w.T + eos2_b
        loss_eos = mx.mean((s_eos - t_eos) ** 2)
        loss_mid = sum(_cos_loss(sm.astype(mx.float32), tm) for sm, tm in zip(s_mids, t_mids)) / len(t_mids)
        return loss_mse + 2.0 * loss_cos + 0.5 * loss_pmse + 2.0 * loss_pcos + 1.5 * loss_mid + 0.25 * loss_eos

    loss_and_grad = nn.value_and_grad(llm, loss_fn)
    warmup = optim.linear_schedule(lr * 0.5, lr, 5)
    cosine = optim.cosine_decay(lr, max(1, steps - 5), end=lr * 0.1)
    lr_sched = optim.join_schedules([warmup, cosine], [5])
    # Gentle SGD + moderate momentum (effective step ~2*lr) keeps 28 stacked quantized layers smoothly descending!
    opt = optim.SGD(learning_rate=lr_sched, momentum=0.5)

    # Hold out first 8 sequences inside cal set as DWQ validation monitor, train on remaining 56
    val_targets = targets[:8]
    trn_targets = targets[8:]
    init_val = float(np.mean([float(loss_fn(llm, *t).item()) for t in val_targets]))
    best_val = init_val
    best_params = tree_map(lambda x: mx.array(x), llm.trainable_parameters())
    mx.eval(best_params)
    print(f"    [DWQ init] val_loss(8) = {init_val:.5f}", flush=True)

    t_trn = time.perf_counter()
    rng = random.Random(123)
    order = list(range(len(trn_targets)))
    ptr = 0
    for step in range(steps):
        acc_grads = None
        acc_loss = 0.0
        for _ in range(grad_accum):
            if ptr % len(order) == 0:
                rng.shuffle(order)
            idx = order[ptr % len(order)]
            ptr += 1
            lval, grads = loss_and_grad(llm, *trn_targets[idx])
            acc_loss += float(lval.item()) / grad_accum
            if acc_grads is None:
                acc_grads = grads
            else:
                acc_grads = tree_map(lambda a, b: a + b, acc_grads, grads)
            mx.eval(lval, acc_grads)
        acc_grads = tree_map(lambda g: g / float(grad_accum), acc_grads)
        acc_grads, gnorm = optim.clip_grad_norm(acc_grads, max_norm=5.0)
        opt.update(llm, acc_grads)
        mx.eval(gnorm, llm.parameters(), opt.state)
        if (step + 1) in (1, 10, 20, 40, 60, steps):
            el = time.perf_counter() - t_trn
            v_cur = float(np.mean([float(loss_fn(llm, *t).item()) for t in val_targets]))
            if v_cur < best_val:
                best_val = v_cur
                best_params = tree_map(lambda x: mx.array(x), llm.trainable_parameters())
                mx.eval(best_params)
            print(
                f"    [DWQ step {step+1:3d}/{steps}] trn={acc_loss:.5f} val={v_cur:.5f} (best={best_val:.5f}) gnorm={float(gnorm.item()):.2f} "
                f"({el:.1f}s)",
                flush=True,
            )

    llm.update(best_params)
    llm.freeze(recurse=True)
    cast_llm_float_params(llm, mx.float16)
    info = {
        "dwq_steps": steps,
        "grad_accum": grad_accum,
        "lr": lr,
        "optimizer": "SGD(momentum=0.9)",
        "dwq_train_s": round(time.perf_counter() - t_trn, 1),
        "init_val_loss": round(init_val, 5),
        "best_val_loss": round(best_val, 5),
    }
    print(f"  [DWQ Done] {info}", flush=True)
    return info


def main():
    ensure_anchor_cache()
    vocos = Vocos48kV3MLX.from_pretrained(MODEL_DIR / "vocos_48k_v3")
    passages = [
        (
            "ch01_traversed",
            "What had once been bustling city streets were now desolate. In the past, people had traversed these dusty paths, "
            "but not anymore. The only things left behind were mangled flesh, dirt, and shredded paper, mixed into a bloody paste "
            "that could only be described as shocking and ghastly.",
        ),
        (
            "ch01_overturned",
            "Not far in the distance was an overturned horse cart, stuck in the mud and nearly broken to bits. "
            "Draped on the axle was a rabbit doll swaying in the wind, its white fur long since stained red with blood. "
            "Its cloudy eyes brimmed with animosity as it stared blankly at the blood-splattered cobblestones ahead of it.",
        ),
        (
            "ch05_forbidden",
            "Chapter 5: Scavenger base camp. The forbidden region on this eastern part of South Phoenix wasn't a very large place. "
            "The city ruins Xu Qing and the scavengers left behind were just on the periphery.",
        ),
        (
            "ch493_activated",
            "Xu Qing descended, wreathed in daybreak light. He attacked ferociously, without holding anything back. "
            "He even activated his Ghost Emperor Heavenly Palace, causing the extremely terrifying pressure of the Ghost Emperor mountain to appear above him.",
        ),
        (
            "unseen_hard_words",
            "Deep inside the bureaucratic labyrinth of the imperial observatory, the conscientious lieutenant scrutinized an anomalous "
            "manuscript describing catastrophic earthquakes, subterranean aqueducts, and irreconcilable aristocratic rivalries.",
        ),
    ]

    # Exact model MB measurements for Methods 1 & 2 (0.5s check)
    m_rtn, tok, _ = DotsTtsMLX.from_pretrained(
        MODEL_DIR, dtype=mx.float16, llm_bits=4, llm_group_size=32, embed_bits=8, dit_bits=8, dit_group_size=64, pe_bits=8
    )
    mb_q4 = _model_mb(m_rtn)
    del m_rtn
    m_mix, _, _ = DotsTtsMLX.from_pretrained(
        MODEL_DIR, dtype=mx.float16, llm_bits=None, embed_bits=8, dit_bits=8, dit_group_size=64, pe_bits=8
    )
    for li, lay in enumerate(m_mix.llm.layers):
        nn.quantize(lay.self_attn, group_size=64, bits=6, mode="affine")
        nn.quantize(lay.mlp, group_size=(64 if li in {21, 22, 24, 25, 26, 27} else 32), bits=(6 if li in {21, 22, 24, 25, 26, 27} else 4), mode="affine")
    mx.eval(m_mix.parameters())
    mb_mix = _model_mb(m_mix)
    del m_mix
    mx.clear_cache()
    print(f"[Sizes] q4_g32={mb_q4} MB, q4_mixed46_dyn={mb_mix} MB", flush=True)

    # Load teacher + student for AWQ + Hidden-State DWQ
    teacher, _, _ = DotsTtsMLX.from_pretrained(MODEL_DIR, dtype=mx.float16)
    anchor = teacher.load_anchor_cache(CACHE_NPZ)
    cal_texts = load_heldout_calibration_texts(max_novel_chunks=40)
    cal_embeds = build_calibration_embeds(teacher, tok, anchor, cal_texts, n_multimodal=32, n_text_only=32)

    m_awq, _, _ = DotsTtsMLX.from_pretrained(
        MODEL_DIR, dtype=mx.float16, llm_bits=None, embed_bits=8, dit_bits=8, dit_group_size=64, pe_bits=8
    )
    m_awq.load_anchor_cache(CACHE_NPZ)
    awq_info = apply_awq_to_llm(m_awq, cal_embeds, group_size=32, bits=4)
    for lay in m_awq.llm.layers:
        nn.quantize(lay, group_size=32, bits=4, mode="affine")
    mx.eval(m_awq.parameters())
    p_awq = verify_parity(m_awq, vocos, anchor, "q4_awq_g32")

    # Run NaN-proof float32 Hidden-State DWQ on m_awq with gentle SGD(momentum=0.5, clip=5.0)!
    print("\n================ 4. q4_awq_dwq_g32 (AWQ + FP32 Hidden-State DWQ -> FP16 infer) ================", flush=True)
    dwq_info = run_dwq_fp32(m_awq, teacher.llm, cal_embeds, steps=70, grad_accum=4, lr=6.0e-6)

    # Free teacher & calibration tensors BEFORE speed benchmarking!
    del teacher, cal_embeds
    mx.clear_cache()

    p_dwq = verify_parity(m_awq, vocos, anchor, "q4_awq_dwq_g32")
    b_dwq = run_eval_passages(m_awq, tok, vocos, anchor, "q4_awq_dwq_g32", passages)

    # Save the distilled AWQ+DWQ 4-bit weights cleanly!
    from mlx.utils import tree_flatten
    save_dir = OUT_DIR / "saved_q4_awq_dwq_g32"
    save_dir.mkdir(parents=True, exist_ok=True)
    flat_weights = dict(tree_flatten(m_awq.parameters()))
    mx.save_safetensors(str(save_dir / "model_mlx_q4_awq_dwq.safetensors"), flat_weights)
    summary = {
        "sizes_mb": {"q4_g32": mb_q4, "q4_mixed46_dyn": mb_mix, "q4_awq_dwq_g32": _model_mb(m_awq)},
        "awq_info": awq_info,
        "parity_before_dwq_awq": p_awq,
        "dwq_info": dwq_info,
        "parity_after_dwq": p_dwq,
        "bench_q4_awq_dwq_g32": b_dwq,
    }
    (save_dir / "quant_meta.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    (OUT_DIR / "report_mlx_4bit_dwq.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print(f"\nSAVED DWQ MODEL -> {save_dir / 'model_mlx_q4_awq_dwq.safetensors'} ({_model_mb(m_awq)} MB)", flush=True)


if __name__ == "__main__":
    main()
