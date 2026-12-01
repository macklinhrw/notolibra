#!/usr/bin/env python3
"""Head-to-Head 4-Bit MLX Quantization Benchmark on 1.90B `dots-tts-tgr-mini-28l-cfg0`:
  1. `q4_rtn_g32`      — Standard 4-bit affine (g=32) RTN on LLM + Q8 DiT (adaLN FP16) + Q8 PE/Emb
  2. `q4_mixed46_g32`  — Sensitivity/lexical-protected Mixed 4/6-bit (6-bit on layers 0..3, 26..27, all attn, embed; 4-bit g=32 on middle MLPs 4..25) + Q8 DiT
  3. `q4_awq_g32`      — Activation-Aware Weight Quantization (AWQ per-channel scaling absorbed into RMSNorm & up_proj, zero runtime overhead) + 4-bit affine g=32 + Q8 DiT
  4. `q4_awq_dwq_g32`  — SOTA 2026 MLX: AWQ + Hidden-State DWQ (Distilled Weight Quantization tuning QuantizedLinear scales, biases, and norms against FP16 teacher continuous hidden states + mid-layer representations + hidden_proj + EOS!) + Q8 DiT

Also profiles layer-by-layer 4-bit sensitivity AND checks Q6 vs Q8 DiT fidelity.
All calibration data is 100% disjoint from the 5 held-out evaluation passages.
"""

from __future__ import annotations

import copy
import json
import math
import random
import sys
import time
from pathlib import Path
from typing import Any

import mlx.core as mx
import mlx.nn as nn
import mlx.optimizers as optim
import numpy as np
import soundfile as sf

SCRIPT_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPT_DIR))

from bench_mlx_6bit import CACHE_NPZ, MODEL_DIR, _cos, ensure_anchor_cache, norm_lufs, verify_parity
from dots_tts_mlx import DotsTtsMLX, Qwen2BackboneMLX, Vocos48kV3MLX

OUT_DIR = SCRIPT_DIR / "out" / "mac_mlx_4bit_test"


# ---------------------------------------------------------------------------
# Held-out Calibration Corpus (strictly disjoint from the 5 eval passages!)
# ---------------------------------------------------------------------------

DIVERSE_LEXICAL_SENTENCES = [
    "The archaeologist meticulously catalogued the subterranean labyrinth, deciphering hieroglyphic inscriptions etched into obsidian monoliths.",
    "Although the apothecary's elixir alleviated his excruciating melancholy, its hallucinogenic residue lingered throughout the archipelago.",
    "Simultaneously, the sovereign's emissaries negotiated an unprecedented armistice across the mountainous peninsula.",
    "Unbeknownst to the garrison commander, saboteurs had systematically dismantled the hydraulic sluices beneath the citadel.",
    "Her magnanimous gesture disarmed even the most recalcitrant magistrates seated along the mahogany balustrade.",
    "Phosphorescent jellyfish drifted lazily beneath the translucent glacier while barometric pressure plummeted.",
    "The cartographer's parchment depicted treacherous whirlpools, uninhabited atolls, and tempestuous equatorial currents.",
    "Extraordinary resilience characterized the convalescent blacksmith as he hammered incandescent iron upon the anvil.",
    "Throughout the symposium, philosophers debated determinism, epistemology, and the paradoxical nature of consciousness.",
    "A cacophony of tambourines, harpsichords, and resonant cellos reverberated through the vaulted amphitheater.",
    "Despite catastrophic droughts and bureaucratic incompetence, the provincial granaries miraculously sustained the populace.",
    "The alchemist synthesized volatile tinctures using pulverized cinnabar, distilled quicksilver, and crystalline sulfur.",
    "Without hesitation, the veteran lieutenant maneuvered his cavalry flanking detachment through the fog-shrouded ravine.",
    "Intricate filigree adorned the gilded chandelier, casting kaleidoscopic silhouettes across the tapestry-draped corridor.",
    "Skeptical astronomers scrutinized the celestial ephemeris, calculating the elliptical trajectory of an approaching comet.",
    "An eerie luminescence emanated from the petrified forest, unsettling the superstitious mercenaries encamped nearby.",
    "Consequently, the parliament ratified sweeping constitutional amendments regulating maritime tariffs and guild monopolies.",
    "The linguist transcribed archaic colloquialisms spoken exclusively by nomadic shepherds inhabiting the northern steppes.",
    "With surgical precision, the clockmaker calibrated minuscule escapement gears inside the antique astronomical chronometer.",
    "Thunderous avalanches cascaded down precipitous cliffs, obliterating the dilapidated suspension bridge below.",
    "Unpredictable gusts of autumnal wind scattered desiccated chrysanthemum petals across the cobblestone courtyard.",
    "The playwright's satirical soliloquy lampooned aristocratic hypocrisy with razor-sharp wit and theatrical bravado.",
    "Bioluminescent fungi illuminated the cavernous grotto, revealing stalactites sculpted over countless millennia.",
    "Inexplicably, the compass needle oscillated erratically whenever the brigantine approached the magnetic reef.",
    "The magistrate's unequivocal verdict exonerated the falsely accused apprentice and condemned the conspirators.",
    "Elaborate ceremonial vestments embroidered with silver thread rustled softly as the procession ascended the marble dais.",
    "Persistent reconnaissance uncovered camouflaged supply depots concealed within the impenetrable mangrove swamp.",
    "The violinist executed a breathtaking arpeggio, transitioning seamlessly from pianissimo whispers to triumphant crescendos.",
    "Historical chronicles recounted how a solitary fortress withstood seventeen consecutive months of relentless bombardment.",
    "Exhausted but undeterred, the mountaineers bivouacked beside a wind-carved ridge overlooking the emerald valley.",
]


def load_heldout_calibration_texts(max_novel_chunks: int = 40) -> list[str]:
    """Load strictly held-out prose from Infinite Bloodcore, Reverend Insanity, and non-eval BTT chunks."""
    texts = list(DIVERSE_LEXICAL_SENTENCES)
    out = SCRIPT_DIR / "out"
    forbidden_substrings = (
        "bustling city streets were now desolate",
        "overturned horse cart",
        "forbidden region on this eastern part",
        "wreathed in daybreak light",
        "bureaucratic labyrinth of the imperial observatory",
    )

    def _safe(t: str) -> bool:
        tl = t.lower()
        return len(t) >= 60 and not any(s in tl for s in forbidden_substrings)

    novel_chunks: list[str] = []
    ch_json = out / "chapters_to_render_noexcl.json"
    if ch_json.is_file():
        for item in json.loads(ch_json.read_text(encoding="utf-8")):
            bk = item.get("book_key", "")
            chunks = item.get("chunks", [])
            # Skip first 6 chunks of BTT ch01 (our eval area)
            start = 6 if "beyond_the_timescape" in bk else 1
            for c in chunks[start:]:
                if _safe(c):
                    novel_chunks.append(c)

    btt_json = out / "btt_sample_parsed.json"
    if btt_json.is_file():
        from btt_parse import clean_for_soar_tts
        for ch in json.loads(btt_json.read_text(encoding="utf-8")):
            buf = ""
            spans = ch.get("spans", [])
            # Skip first 20 spans of each chapter so zero overlap with eval!
            for sp in spans[20:]:
                t = clean_for_soar_tts(sp.get("text", ""))
                if not t:
                    continue
                if buf and len(buf) + 1 + len(t) > 360:
                    if _safe(buf):
                        novel_chunks.append(buf)
                    buf = t
                else:
                    buf = f"{buf} {t}".strip() if buf else t
            if buf and _safe(buf):
                novel_chunks.append(buf)

    rng = random.Random(42)
    rng.shuffle(novel_chunks)
    texts.extend(novel_chunks[:max_novel_chunks])
    return texts


# ---------------------------------------------------------------------------
# Functional (Autograd-Safe) Forward for Qwen2BackboneMLX
# ---------------------------------------------------------------------------


def llm_forward_functional(
    llm: Qwen2BackboneMLX,
    inputs_embeds: mx.array,
    mid_layers: tuple[int, ...] = (3, 7, 11, 15, 19, 23),
) -> tuple[mx.array, list[mx.array]]:
    """Pure functional causal forward pass (no KV cache mutation -> 100% nn.value_and_grad safe!)."""
    x = inputs_embeds
    B, L, _ = x.shape
    mids: list[mx.array] = []
    mid_set = set(mid_layers)
    for li, lay in enumerate(llm.layers):
        h = lay.input_layernorm(x)
        attn = lay.self_attn
        q = attn.q_proj(h).reshape(B, L, attn.num_heads, attn.head_dim).transpose(0, 2, 1, 3)
        k = attn.k_proj(h).reshape(B, L, attn.num_kv_heads, attn.head_dim).transpose(0, 2, 1, 3)
        v = attn.v_proj(h).reshape(B, L, attn.num_kv_heads, attn.head_dim).transpose(0, 2, 1, 3)
        q = mx.fast.rope(q, attn.head_dim, traditional=False, base=attn.rope_theta, scale=1.0, offset=0)
        k = mx.fast.rope(k, attn.head_dim, traditional=False, base=attn.rope_theta, scale=1.0, offset=0)
        o = mx.fast.scaled_dot_product_attention(q, k, v, scale=attn.scale, mask="causal" if L > 1 else None)
        o = o.transpose(0, 2, 1, 3).reshape(B, L, -1)
        x = x + attn.o_proj(o)
        x = x + lay.mlp(lay.post_attention_layernorm(x))
        if li in mid_set:
            mids.append(x)
    return llm.norm(x), mids


def build_calibration_embeds(
    model: DotsTtsMLX,
    tokenizer: Any,
    anchor: dict[str, Any],
    texts: list[str],
    n_multimodal: int = 32,
    n_text_only: int = 32,
) -> list[tuple[mx.array, int]]:
    """Build (inputs_embeds, audio_start_idx) calibration sequences:
      - First `n_multimodal`: full [文本] prompt + prose [文本对应语音]<|audio_gen_start|> + 77 anchor PE embeddings
      - Next `n_text_only`: pure text-only lexical sequences (audio_start_idx = seq_len)
    """
    pe_emb, _ = model.patch_encoder.prefill(anchor["prompt_latents_sampled"])
    mx.eval(pe_emb)
    prompt_text = anchor["prompt_text"]

    seqs: list[tuple[mx.array, int]] = []
    # Mix diverse lexical sentences into both multimodal and text-only sets
    for i in range(min(n_multimodal, len(texts))):
        txt = texts[i]
        prefix_str = f"[文本]{prompt_text}\n{txt}[文本对应语音]<|audio_gen_start|>"
        ids = tokenizer.encode(prefix_str, add_special_tokens=False)
        emb_t = model.llm.embed_tokens(mx.array([ids], dtype=mx.int32))
        emb = mx.concatenate([emb_t, pe_emb.astype(emb_t.dtype)], axis=1)
        mx.eval(emb)
        seqs.append((emb, len(ids)))

    for i in range(n_text_only):
        txt = texts[(i + n_multimodal) % len(texts)]
        # Format like dots.tts text prompt so positional & delimiter distribution matches exactly
        s = f"[文本]{txt}[文本对应语音]"
        ids = tokenizer.encode(s, add_special_tokens=False)
        emb = model.llm.embed_tokens(mx.array([ids], dtype=mx.int32))
        mx.eval(emb)
        seqs.append((emb, len(ids)))

    return seqs


# ---------------------------------------------------------------------------
# Layer-by-Layer 4-Bit Sensitivity Profile (dynamic_quant style)
# ---------------------------------------------------------------------------


def profile_layer_sensitivity(
    fp16_model: DotsTtsMLX,
    cal_embeds: list[tuple[mx.array, int]],
    group_size: int = 32,
) -> list[dict[str, Any]]:
    """Measure output hidden MSE when quantizing ONLY layer `li` to 4-bit g=32 (10s diagnostic)."""
    t0 = time.perf_counter()
    probe_seqs = cal_embeds[:6]
    refs = []
    for emb, _ in probe_seqs:
        h, _ = llm_forward_functional(fp16_model.llm, emb, mid_layers=())
        mx.eval(h)
        refs.append(h.astype(mx.float32))

    sens = []
    for li, lay in enumerate(fp16_model.llm.layers):
        orig_mlp = lay.mlp
        q_mlp = copy.deepcopy(orig_mlp)
        nn.quantize(q_mlp, group_size=group_size, bits=4, mode="affine")
        mx.eval(q_mlp.parameters())
        lay.mlp = q_mlp
        mses = []
        for (emb, _), ref in zip(probe_seqs, refs):
            h, _ = llm_forward_functional(fp16_model.llm, emb, mid_layers=())
            mses.append(float(mx.mean((h.astype(mx.float32) - ref) ** 2).item()))
        lay.mlp = orig_mlp
        sens.append({"layer": li, "mlp_q4_mse": round(float(np.mean(mses)), 6)})

    ranked = sorted(sens, key=lambda r: -r["mlp_q4_mse"])
    print(f"  [Sensitivity Profile ({time.perf_counter()-t0:.1f}s)] Top-8 most sensitive MLP layers to 4-bit:", ranked[:8], flush=True)
    return sens


# ---------------------------------------------------------------------------
# Method 3: Exact Activation-Aware Weight Quantization (AWQ) on Qwen2.5 LLM
# ---------------------------------------------------------------------------


def _awq_best_scale(
    weights: list[mx.array],
    x_samples: mx.array,
    group_size: int = 32,
    bits: int = 4,
    alphas: tuple[float, ...] = (0.0, 0.2, 0.35, 0.5, 0.65, 0.8),
) -> tuple[mx.array, float, float, float]:
    """Search optimal per-channel AWQ scale s = s_x^alpha / mean(s_x^alpha) minimizing output MSE.
    weights: list of [out_dim, in_dim] FP32/FP16 arrays sharing input x_samples [N, in_dim].
    """
    x_f = x_samples.astype(mx.float32)  # [N, C]
    s_x = mx.mean(mx.abs(x_f), axis=0) + 1e-5  # [C]
    ref_outs = [x_f @ w.astype(mx.float32).T for w in weights]
    mx.eval(s_x, *ref_outs)

    best_err = float("inf")
    base_err = float("inf")
    best_s = mx.ones_like(s_x)
    best_a = 0.0

    for a in alphas:
        if a == 0.0:
            s = mx.ones_like(s_x)
        else:
            s = mx.power(s_x, a)
            s = s / mx.sqrt(mx.max(s) * mx.min(s) + 1e-8)
            s = mx.clip(s, 0.1, 10.0)
        x_scaled = x_f / s[None, :]
        tot_err = 0.0
        for w, ref in zip(weights, ref_outs):
            w_s = (w.astype(mx.float32) * s[None, :]).astype(mx.float16)
            wq, sc, bi = mx.quantize(w_s, group_size=group_size, bits=bits, mode="affine")
            w_deq = mx.dequantize(wq, sc, bi, group_size=group_size, bits=bits, mode="affine", dtype=mx.float32)
            out = x_scaled @ w_deq.T
            tot_err += float(mx.mean((out - ref) ** 2).item())
        if a == 0.0:
            base_err = tot_err
        if tot_err < best_err:
            best_err = tot_err
            best_s = s
            best_a = a
    return best_s, best_a, base_err, best_err


def apply_awq_to_llm(
    model: DotsTtsMLX,
    cal_embeds: list[tuple[mx.array, int]],
    group_size: int = 32,
    bits: int = 4,
) -> dict[str, Any]:
    """Run layer-by-layer exact AWQ channel scaling on all 28 Qwen2 layers (zero runtime overhead!).
    Absorbs 1/s into:
      - input_layernorm.weight -> (q_proj, k_proj, v_proj)
      - post_attention_layernorm.weight -> (gate_proj, up_proj)
      - up_proj.weight rows -> down_proj.weight cols
    """
    t0 = time.perf_counter()
    # Use 24 diverse sequences (12 multimodal + 12 text-only) for fast, balanced activation capture
    use_seqs = cal_embeds[:12] + cal_embeds[32:44]
    xs = [emb for emb, _ in use_seqs]
    aud_starts = [a_s for _, a_s in use_seqs]

    def _sample_balanced_tokens(acts_list: list[mx.array], max_per_seq: int = 24) -> mx.array:
        chunks = []
        for act, a_s in zip(acts_list, aud_starts):
            L = act.shape[1]
            # Equal sample of text tokens and audio tokens!
            t_len = min(a_s, L)
            if t_len > 0:
                idx_t = np.linspace(0, t_len - 1, min(max_per_seq // 2, t_len), dtype=np.int32)
                chunks.append(act[0, mx.array(idx_t), :])
            if a_s < L:
                a_len = L - a_s
                idx_a = a_s + np.linspace(0, a_len - 1, min(max_per_seq // 2, a_len), dtype=np.int32)
                chunks.append(act[0, mx.array(idx_a), :])
        out = mx.concatenate(chunks, axis=0)
        mx.eval(out)
        return out

    err_ratios = []
    for li, lay in enumerate(model.llm.layers):
        # 1. Capture input_layernorm outputs
        ln1_acts = [lay.input_layernorm(x) for x in xs]
        x_ln1 = _sample_balanced_tokens(ln1_acts, max_per_seq=24)
        s_qkv, a_qkv, e0_qkv, e1_qkv = _awq_best_scale(
            [lay.self_attn.q_proj.weight, lay.self_attn.k_proj.weight, lay.self_attn.v_proj.weight],
            x_ln1,
            group_size=group_size,
            bits=bits,
        )
        # Absorb 1/s into input_layernorm, s into q/k/v_proj
        lay.input_layernorm.weight = (lay.input_layernorm.weight.astype(mx.float32) / s_qkv).astype(model.dtype)
        for proj in (lay.self_attn.q_proj, lay.self_attn.k_proj, lay.self_attn.v_proj):
            proj.weight = (proj.weight.astype(mx.float32) * s_qkv[None, :]).astype(model.dtype)
        mx.eval(lay.input_layernorm.weight, lay.self_attn.q_proj.weight, lay.self_attn.k_proj.weight, lay.self_attn.v_proj.weight)

        # Advance through attention to get post-attention residual states
        attn = lay.self_attn
        post_attn_xs = []
        for x in xs:
            B, L, _ = x.shape
            h = lay.input_layernorm(x)
            q = attn.q_proj(h).reshape(B, L, attn.num_heads, attn.head_dim).transpose(0, 2, 1, 3)
            k = attn.k_proj(h).reshape(B, L, attn.num_kv_heads, attn.head_dim).transpose(0, 2, 1, 3)
            v = attn.v_proj(h).reshape(B, L, attn.num_kv_heads, attn.head_dim).transpose(0, 2, 1, 3)
            q = mx.fast.rope(q, attn.head_dim, traditional=False, base=attn.rope_theta, scale=1.0, offset=0)
            k = mx.fast.rope(k, attn.head_dim, traditional=False, base=attn.rope_theta, scale=1.0, offset=0)
            o = mx.fast.scaled_dot_product_attention(q, k, v, scale=attn.scale, mask="causal" if L > 1 else None)
            o = o.transpose(0, 2, 1, 3).reshape(B, L, -1)
            post_attn_xs.append(x + attn.o_proj(o))
        mx.eval(*post_attn_xs)

        # 2. Capture post_attention_layernorm outputs -> (gate_proj, up_proj)
        ln2_acts = [lay.post_attention_layernorm(px) for px in post_attn_xs]
        x_ln2 = _sample_balanced_tokens(ln2_acts, max_per_seq=24)
        s_gu, a_gu, e0_gu, e1_gu = _awq_best_scale(
            [lay.mlp.gate_proj.weight, lay.mlp.up_proj.weight],
            x_ln2,
            group_size=group_size,
            bits=bits,
        )
        lay.post_attention_layernorm.weight = (lay.post_attention_layernorm.weight.astype(mx.float32) / s_gu).astype(model.dtype)
        lay.mlp.gate_proj.weight = (lay.mlp.gate_proj.weight.astype(mx.float32) * s_gu[None, :]).astype(model.dtype)
        lay.mlp.up_proj.weight = (lay.mlp.up_proj.weight.astype(mx.float32) * s_gu[None, :]).astype(model.dtype)
        mx.eval(lay.post_attention_layernorm.weight, lay.mlp.gate_proj.weight, lay.mlp.up_proj.weight)

        # 3. Capture down_proj inputs = silu(gate) * up -> absorb 1/s into up_proj rows, s into down_proj cols
        mid_acts = []
        for px in post_attn_xs:
            h2 = lay.post_attention_layernorm(px)
            mid_acts.append(nn.silu(lay.mlp.gate_proj(h2)) * lay.mlp.up_proj(h2))
        x_down = _sample_balanced_tokens(mid_acts, max_per_seq=24)
        s_dn, a_dn, e0_dn, e1_dn = _awq_best_scale(
            [lay.mlp.down_proj.weight],
            x_down,
            group_size=group_size,
            bits=bits,
        )
        lay.mlp.up_proj.weight = (lay.mlp.up_proj.weight.astype(mx.float32) / s_dn[:, None]).astype(model.dtype)
        lay.mlp.down_proj.weight = (lay.mlp.down_proj.weight.astype(mx.float32) * s_dn[None, :]).astype(model.dtype)
        mx.eval(lay.mlp.up_proj.weight, lay.mlp.down_proj.weight)

        err_ratios.append((e1_qkv / max(e0_qkv, 1e-12), e1_gu / max(e0_gu, 1e-12), e1_dn / max(e0_dn, 1e-12)))

        # Propagate next-layer inputs using the unquantized-equivalent scaled layer (exact!)
        next_xs = [px + lay.mlp(lay.post_attention_layernorm(px)) for px in post_attn_xs]
        mx.eval(*next_xs)
        xs = next_xs

    avg_r = np.mean(err_ratios, axis=0)
    info = {
        "awq_elapsed_s": round(time.perf_counter() - t0, 2),
        "mean_mse_ratio_qkv": round(float(avg_r[0]), 4),
        "mean_mse_ratio_gate_up": round(float(avg_r[1]), 4),
        "mean_mse_ratio_down": round(float(avg_r[2]), 4),
    }
    print(f"  [AWQ Done] {info}", flush=True)
    return info


# ---------------------------------------------------------------------------
# Method 4: Hidden-State DWQ (Distilled Weight Quantization) in Pure MLX!
# ---------------------------------------------------------------------------


def run_hidden_state_dwq(
    student: DotsTtsMLX,
    teacher_llm: Qwen2BackboneMLX,
    cal_embeds: list[tuple[mx.array, int]],
    steps: int = 192,
    lr: float = 4e-4,
    mid_layers: tuple[int, ...] = (3, 7, 11, 15, 19, 23),
) -> dict[str, Any]:
    """Fine-tune ONLY the QuantizedLinear scales & biases + RMSNorms + attn biases of the 4-bit LLM
    to match the frozen FP16 teacher's final hidden states, hidden_proj space, mid-layer states (text K/V!),
    and EOS logits across diverse English prose + multimodal audio sequences.
    """
    t0 = time.perf_counter()
    # Precompute frozen FP16 teacher targets
    targets = []
    for emb, _ in cal_embeds:
        t_h, t_mids = llm_forward_functional(teacher_llm, emb, mid_layers=mid_layers)
        t_proj = student.hidden_proj(t_h)
        t_eos = student.eos_fc2(nn.silu(student.eos_fc1(t_h[:, -1:, :].astype(mx.float32))))
        mx.eval(t_h, t_proj, t_eos, *t_mids)
        targets.append((emb, t_h.astype(mx.float32), t_proj.astype(mx.float32), t_eos.astype(mx.float32), [m.astype(mx.float32) for m in t_mids]))
    t_cache = time.perf_counter() - t0
    print(f"  [DWQ] Cached {len(targets)} FP16 teacher targets in {t_cache:.1f}s", flush=True)

    # Freeze everything on llm, then unfreeze ONLY QuantizedLinear (scales, biases) + norms + q/k/v biases
    llm = student.llm
    llm.freeze(recurse=True)
    for lay in llm.layers:
        lay.input_layernorm.unfreeze(recurse=False)
        lay.post_attention_layernorm.unfreeze(recurse=False)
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
                if "bias" in mod:
                    mod.unfreeze(keys=["bias"], recurse=False)
            elif isinstance(mod, nn.Linear):
                mod.unfreeze(recurse=False)
    llm.norm.unfreeze(recurse=False)

    from mlx.utils import tree_flatten
    n_train = sum(v.size for _, v in tree_flatten(llm.trainable_parameters()))
    print(f"  [DWQ] Trainable scale/bias/norm params: {n_train/1e6:.2f}M | steps={steps} lr={lr}", flush=True)

    # Frozen projection wrappers for loss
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

    def loss_fn(llm_mod: Qwen2BackboneMLX, emb: mx.array, t_h: mx.array, t_proj: mx.array, t_eos: mx.array, t_mids: list[mx.array]) -> mx.array:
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
    lr_sched = optim.cosine_decay(lr, steps, end=lr * 0.05)
    opt = optim.AdamW(learning_rate=lr_sched, weight_decay=0.0)

    # Evaluate initial loss over first 8 samples
    init_losses = [float(loss_fn(llm, *targets[i]).item()) for i in range(8)]
    t_trn = time.perf_counter()
    rng = random.Random(123)
    order = list(range(len(targets)))

    for step in range(steps):
        if step % len(order) == 0:
            rng.shuffle(order)
        idx = order[step % len(order)]
        emb, t_h, t_proj, t_eos, t_mids = targets[idx]
        lval, grads = loss_and_grad(llm, emb, t_h, t_proj, t_eos, t_mids)
        grads, _ = optim.clip_grad_norm(grads, max_norm=1.0)
        opt.update(llm, grads)
        mx.eval(lval, llm.parameters(), opt.state)
        if (step + 1) in (1, 48, 96, 144, steps):
            el = time.perf_counter() - t_trn
            print(f"    [DWQ step {step+1:3d}/{steps}] loss={float(lval.item()):.5f} ({el:.1f}s, {el/(step+1)*1000:.0f}ms/st)", flush=True)

    final_losses = [float(loss_fn(llm, *targets[i]).item()) for i in range(8)]
    # Refreeze cleanly for inference
    llm.freeze(recurse=True)
    mx.eval(llm.parameters())
    info = {
        "dwq_steps": steps,
        "dwq_train_s": round(time.perf_counter() - t_trn, 1),
        "init_loss8": round(float(np.mean(init_losses)), 5),
        "final_loss8": round(float(np.mean(final_losses)), 5),
    }
    print(f"  [DWQ Done] {info}", flush=True)
    return info


# ---------------------------------------------------------------------------
# Benchmark & Render Runner
# ---------------------------------------------------------------------------


def run_eval_passages(
    model: DotsTtsMLX,
    tokenizer: Any,
    vocos: Vocos48kV3MLX,
    anchor: dict[str, Any],
    tag: str,
    passages: list[tuple[str, str]],
) -> dict[str, Any]:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    # Warmup + fill anchor DiT KV cache
    st_w = vocos.init_stream_state()
    for lat in model.generate_latents_stream(tokenizer=tokenizer, anchor=anchor, text="Chapter one: Living.", num_steps=6, seed=40):
        _ = vocos.stream_step(lat, st_w)
    _ = vocos.flush(st_w)

    rows = []
    for idx, (pkey, text) in enumerate(passages):
        t_req = time.perf_counter()
        st = vocos.init_stream_state()
        pcms, patch_ms, voc_ms = [], [], []
        ttfa_lat = ttfa_pcm = None
        n_patches = 0
        t_prev = t_req

        for lat in model.generate_latents_stream(tokenizer=tokenizer, anchor=anchor, text=text, num_steps=6, seed=42 + idx):
            t_lat = time.perf_counter()
            n_patches += 1
            if n_patches == 1:
                ttfa_lat = (t_lat - t_req) * 1000.0
            else:
                patch_ms.append((t_lat - t_prev) * 1000.0)
            t_v0 = time.perf_counter()
            pcm = vocos.stream_step(lat, st)
            t_v1 = time.perf_counter()
            voc_ms.append((t_v1 - t_v0) * 1000.0)
            if len(pcm) > 0:
                if ttfa_pcm is None:
                    ttfa_pcm = (t_v1 - t_req) * 1000.0
                pcms.append(pcm)
            t_prev = time.perf_counter()

        tail = vocos.flush(st)
        if len(tail) > 0:
            pcms.append(tail)
        total_s = time.perf_counter() - t_req
        wav = np.concatenate(pcms, axis=0) if pcms else np.zeros((0,), dtype=np.float32)
        audio_s = len(wav) / 48000.0
        rtf = total_s / max(1e-6, audio_s)
        wav_path = OUT_DIR / f"{tag}__{pkey}.wav"
        sf.write(str(wav_path), norm_lufs(wav), 48000, subtype="PCM_16")
        row = {
            "key": pkey,
            "patches": n_patches,
            "audio_s": round(audio_s, 2),
            "wall_s": round(total_s, 2),
            "rtf": round(rtf, 4),
            "speed_x": round(audio_s / max(1e-6, total_s), 2),
            "ttfa_lat_ms": round(ttfa_lat or 0.0, 1),
            "ttfa_pcm_ms": round(ttfa_pcm or 0.0, 1),
            "step_med_ms": round(float(np.median(patch_ms)) if patch_ms else 0.0, 2),
            "voc_med_ms": round(float(np.median(voc_ms)) if voc_ms else 0.0, 2),
            "has_nan": bool(not np.all(np.isfinite(wav))),
            "wav_path": str(wav_path),
        }
        rows.append(row)
        print(
            f"  [{tag} | {pkey:18s}] audio={row['audio_s']:5.2f}s wall={row['wall_s']:5.2f}s "
            f"RTF={row['rtf']:.3f} ({row['speed_x']:.2f}x) | TTFA_pcm={row['ttfa_pcm_ms']:5.0f}ms "
            f"| step={row['step_med_ms']:5.1f}ms nan={row['has_nan']}",
            flush=True,
        )

    tot_a = sum(r["audio_s"] for r in rows)
    tot_w = sum(r["wall_s"] for r in rows)
    return {
        "warm_total_audio_s": round(tot_a, 2),
        "warm_total_wall_s": round(tot_w, 2),
        "aggregate_rtf": round(tot_w / max(1e-6, tot_a), 4),
        "speed_x": round(tot_a / max(1e-6, tot_w), 2),
        "ttfa_lat_med_ms": round(float(np.median([r["ttfa_lat_ms"] for r in rows])), 1),
        "ttfa_pcm_med_ms": round(float(np.median([r["ttfa_pcm_ms"] for r in rows])), 1),
        "step_med_ms": round(float(np.median([r["step_med_ms"] for r in rows])), 2),
        "passages": rows,
    }


def _model_mb(m: DotsTtsMLX) -> float:
    from mlx.utils import tree_flatten
    return round(sum(v.nbytes for _, v in tree_flatten(m.parameters())) / (1024 * 1024), 1)


def main():
    ensure_anchor_cache()
    vocos = Vocos48kV3MLX.from_pretrained(MODEL_DIR / "vocos_48k_v3")

    # 5 held-out hard passages (our 4 BTT classics + 1 brand-new unseen rare-word torture test!)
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

    # Load FP16 teacher once for calibration, sensitivity profiling, & DWQ
    print("\n=== Loading FP16 Teacher & Building Held-Out Calibration Set ===", flush=True)
    teacher, tok, _ = DotsTtsMLX.from_pretrained(MODEL_DIR, dtype=mx.float16)
    anchor = teacher.load_anchor_cache(CACHE_NPZ)
    cal_texts = load_heldout_calibration_texts(max_novel_chunks=40)
    cal_embeds = build_calibration_embeds(teacher, tok, anchor, cal_texts, n_multimodal=32, n_text_only=32)
    print(f"  Built {len(cal_embeds)} held-out calibration sequences (32 multimodal + 32 lexical prose).", flush=True)

    # Layer-by-layer 4-bit sensitivity profile
    sens = profile_layer_sensitivity(teacher, cal_embeds, group_size=32)
    # Pick top-6 most sensitive layers automatically for dynamic mixed 4/6-bit!
    top_sens_layers = sorted([r["layer"] for r in sorted(sens, key=lambda r: -r["mlp_q4_mse"])[:6]])
    print(f"  [Dynamic Mixed 4/6] Auto-protected top-6 sensitive layers at 6-bit: {top_sens_layers}", flush=True)

    # Also quick 1-second check of DiT Q6 vs Q8 parity
    dit_q6_test, _, _ = DotsTtsMLX.from_pretrained(
        MODEL_DIR, dtype=mx.float16, llm_bits=6, llm_group_size=64, embed_bits=8, dit_bits=6, dit_group_size=64, pe_bits=8
    )
    dit_q6_parity = verify_parity(dit_q6_test, vocos, anchor, "probe_dit_q6")
    del dit_q6_test
    mx.clear_cache()

    report: dict[str, Any] = {
        "layer_sensitivity_q4_g32": sens,
        "auto_protected_6bit_layers": top_sens_layers,
        "probe_dit_q6_parity": dit_q6_parity,
        "methods": {},
    }

    # --- Method 1: Baseline 4-bit affine g=32 RTN + Q8 DiT ---
    print("\n================ 1. q4_rtn_g32 (Baseline 4-bit g=32 RTN + Q8 DiT) ================", flush=True)
    m1, _, info1 = DotsTtsMLX.from_pretrained(
        MODEL_DIR, dtype=mx.float16, llm_bits=4, llm_group_size=32, embed_bits=8, dit_bits=8, dit_group_size=64, pe_bits=8
    )
    m1.load_anchor_cache(CACHE_NPZ)
    p1 = verify_parity(m1, vocos, anchor, "q4_rtn_g32")
    b1 = run_eval_passages(m1, tok, vocos, anchor, "q4_rtn_g32", passages)
    report["methods"]["q4_rtn_g32"] = {"total_mb": _model_mb(m1), "parity": p1, "bench": b1}
    del m1
    mx.clear_cache()

    # --- Method 2: Dynamic Sensitivity Mixed 4/6-bit (top-6 sensitive layers + all attn + embed at 6-bit/8-bit, rest 4-bit g=32) + Q8 DiT ---
    print("\n================ 2. q4_mixed46_dyn (Dynamic Mixed 4/6-bit + Q8 DiT) ================", flush=True)
    m2, _, _ = DotsTtsMLX.from_pretrained(
        MODEL_DIR, dtype=mx.float16, llm_bits=None, embed_bits=8, dit_bits=8, dit_group_size=64, pe_bits=8
    )
    m2.load_anchor_cache(CACHE_NPZ)
    prot_set = set(top_sens_layers)
    for li, lay in enumerate(m2.llm.layers):
        # Protect all attention (small: 154M total!) and the top-6 sensitive MLP layers at 6-bit g=64; rest MLPs 4-bit g=32!
        nn.quantize(lay.self_attn, group_size=64, bits=6, mode="affine")
        if li in prot_set:
            nn.quantize(lay.mlp, group_size=64, bits=6, mode="affine")
        else:
            nn.quantize(lay.mlp, group_size=32, bits=4, mode="affine")
    mx.eval(m2.parameters())
    p2 = verify_parity(m2, vocos, anchor, "q4_mixed46_dyn")
    b2 = run_eval_passages(m2, tok, vocos, anchor, "q4_mixed46_dyn", passages)
    report["methods"]["q4_mixed46_dyn"] = {"total_mb": _model_mb(m2), "protected_layers": top_sens_layers, "parity": p2, "bench": b2}
    del m2
    mx.clear_cache()

    # --- Method 3: Calibrated AWQ (4-bit g=32) + Q8 DiT ---
    print("\n================ 3. q4_awq_g32 (Calibrated AWQ 4-bit g=32 + Q8 DiT) ================", flush=True)
    m3, _, _ = DotsTtsMLX.from_pretrained(
        MODEL_DIR, dtype=mx.float16, llm_bits=None, embed_bits=8, dit_bits=8, dit_group_size=64, pe_bits=8
    )
    m3.load_anchor_cache(CACHE_NPZ)
    awq_info = apply_awq_to_llm(m3, cal_embeds, group_size=32, bits=4)
    for lay in m3.llm.layers:
        nn.quantize(lay, group_size=32, bits=4, mode="affine")
    mx.eval(m3.parameters())
    p3 = verify_parity(m3, vocos, anchor, "q4_awq_g32")
    b3 = run_eval_passages(m3, tok, vocos, anchor, "q4_awq_g32", passages)
    report["methods"]["q4_awq_g32"] = {"total_mb": _model_mb(m3), "awq": awq_info, "parity": p3, "bench": b3}

    # --- Method 4: SOTA 2026 MLX — AWQ + Hidden-State DWQ (4-bit g=32) + Q8 DiT ---
    print("\n================ 4. q4_awq_dwq_g32 (AWQ + Hidden-State DWQ 4-bit g=32 + Q8 DiT) ================", flush=True)
    dwq_info = run_hidden_state_dwq(m3, teacher.llm, cal_embeds, steps=192, lr=4e-4)
    p4 = verify_parity(m3, vocos, anchor, "q4_awq_dwq_g32")
    b4 = run_eval_passages(m3, tok, vocos, anchor, "q4_awq_dwq_g32", passages)
    report["methods"]["q4_awq_dwq_g32"] = {"total_mb": _model_mb(m3), "awq": awq_info, "dwq": dwq_info, "parity": p4, "bench": b4}

    # Save the distilled AWQ+DWQ 4-bit weights to disk right away so we don't lose them if user loves them!
    from mlx.utils import tree_flatten
    save_dir = OUT_DIR / "saved_q4_awq_dwq_g32"
    save_dir.mkdir(parents=True, exist_ok=True)
    flat_weights = dict(tree_flatten(m3.parameters()))
    mx.save_safetensors(str(save_dir / "model_mlx_q4_awq_dwq.safetensors"), flat_weights)
    (save_dir / "quant_meta.json").write_text(
        json.dumps({"method": "q4_awq_dwq_g32", "total_mb": _model_mb(m3), "awq": awq_info, "dwq": dwq_info, "parity": p4}, indent=2)
    )
    print(f"  [Saved] {save_dir / 'model_mlx_q4_awq_dwq.safetensors'} ({_model_mb(m3)} MB)", flush=True)

    del m3, teacher
    mx.clear_cache()

    rep_path = OUT_DIR / "report_mlx_4bit_methods.json"
    rep_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"\nSAVED REPORT -> {rep_path}", flush=True)


if __name__ == "__main__":
    main()
