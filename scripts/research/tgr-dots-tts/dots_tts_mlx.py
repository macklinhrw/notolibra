#!/usr/bin/env python3
"""Pure-MLX Inference + Selective Quantization Runtime for distilled 48 kHz `dots.tts` (1.90B CFG0 + 4L PE + Vocos48kV3).

Features:
  - Native Apple Silicon MLX Metal execution (`mx.fast.rms_norm`, `mx.fast.rope`, `mx.fast.scaled_dot_product_attention`)
  - Exact 4L PatchEncoder streaming KV cache, 28L Qwen2.5 GQA KV cache, 18L CFG0 MeanFlow DiT KV cache
  - LRU Anchor DiT KV Pre-Caching across chunks (skips 380-token x 6-NFE DiT prefill on every chunk!)
  - Selective per-component MLX quantization (`nn.quantize` with `affine` 6-bit / 8-bit / 4-bit, `group_size=64/32`)
    keeping sensitive projections, norms, eos_proj, and Vocos48kV3 in full precision.
  - Pure-MLX streaming `Vocos48kV3` (no PyTorch/MPS contention at runtime!).
"""

from __future__ import annotations

import json
import math
import time
from collections import OrderedDict
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Iterator

import mlx.core as mx
import mlx.nn as nn
import numpy as np
from transformers import AutoTokenizer


# ---------------------------------------------------------------------------
# 1. Pure-MLX 4L Causal PatchEncoder (`VAESemanticEncoder`)
# ---------------------------------------------------------------------------


class PatchEncoderAttention(nn.Module):
    def __init__(self, hidden_size: int = 1024, num_heads: int = 16):
        super().__init__()
        self.num_heads = num_heads
        self.head_dim = hidden_size // num_heads
        self.scale = self.head_dim ** -0.5
        self.q_proj = nn.Linear(hidden_size, hidden_size, bias=False)
        self.k_proj = nn.Linear(hidden_size, hidden_size, bias=False)
        self.v_proj = nn.Linear(hidden_size, hidden_size, bias=False)
        self.o_proj = nn.Linear(hidden_size, hidden_size, bias=True)

    def __call__(
        self,
        x: mx.array,
        cache_k: mx.array | None = None,
        cache_v: mx.array | None = None,
    ) -> tuple[mx.array, mx.array, mx.array]:
        B, L, _ = x.shape
        q = self.q_proj(x).reshape(B, L, self.num_heads, self.head_dim).transpose(0, 2, 1, 3)
        k = self.k_proj(x).reshape(B, L, self.num_heads, self.head_dim).transpose(0, 2, 1, 3)
        v = self.v_proj(x).reshape(B, L, self.num_heads, self.head_dim).transpose(0, 2, 1, 3)
        if cache_k is not None and cache_v is not None:
            k = mx.concatenate([cache_k, k], axis=2)
            v = mx.concatenate([cache_v, v], axis=2)
        mask = "causal" if L > 1 else None
        out = mx.fast.scaled_dot_product_attention(q, k, v, scale=self.scale, mask=mask)
        out = out.transpose(0, 2, 1, 3).reshape(B, L, -1)
        return self.o_proj(out), k, v


class PatchEncoderMlp(nn.Module):
    def __init__(self, hidden_size: int = 1024, ffn_hidden_size: int = 4096):
        super().__init__()
        self.fc1 = nn.Linear(hidden_size, ffn_hidden_size, bias=True)
        self.fc2 = nn.Linear(ffn_hidden_size, hidden_size, bias=True)

    def __call__(self, x: mx.array) -> mx.array:
        return self.fc2(nn.silu(self.fc1(x)))


class PatchEncoderLayer(nn.Module):
    def __init__(self, hidden_size: int = 1024, num_heads: int = 16, ffn_hidden_size: int = 4096):
        super().__init__()
        self.attn_norm = nn.RMSNorm(hidden_size, eps=1e-6)
        self.attn = PatchEncoderAttention(hidden_size, num_heads)
        self.ffn_norm = nn.RMSNorm(hidden_size, eps=1e-6)
        self.ffn = PatchEncoderMlp(hidden_size, ffn_hidden_size)

    def __call__(
        self,
        x: mx.array,
        cache_k: mx.array | None = None,
        cache_v: mx.array | None = None,
    ) -> tuple[mx.array, mx.array, mx.array]:
        h, new_k, new_v = self.attn(self.attn_norm(x), cache_k, cache_v)
        x = x + h
        x = x + self.ffn(self.ffn_norm(x))
        return x, new_k, new_v


class PatchEncoderMLX(nn.Module):
    def __init__(self, cfg: dict[str, Any], in_dim: int = 128, out_dim: int = 1536, patch_size: int = 4):
        super().__init__()
        h = int(cfg["hidden_size"])
        ffn = int(cfg["ffn_hidden_size"])
        heads = int(cfg["num_heads"])
        n_layers = int(cfg["num_layers"])
        self.in_ds_rate = 2
        self.out_ds_rate = patch_size // self.in_ds_rate
        self.ds_proj = nn.Conv1d(in_dim, in_dim, kernel_size=2, stride=2, padding=0, bias=True)
        self.in_proj = nn.Linear(in_dim, h, bias=True)
        self.layers = [PatchEncoderLayer(h, heads, ffn) for _ in range(n_layers)]
        self.out_proj = nn.Linear(h * self.out_ds_rate, out_dim, bias=True)

    def prefill(self, x: mx.array) -> tuple[mx.array, dict[str, Any]]:
        """x: [B, T, 128] (denormalized prompt latents, T divisible by 4)."""
        B = x.shape[0]
        pad = mx.zeros((B, 1, x.shape[-1]), dtype=x.dtype)
        conv_in = mx.concatenate([pad, x], axis=1)
        conv_tail = x[:, -1:, :]
        h = self.in_proj(self.ds_proj(conv_in))
        ks, vs = [], []
        for layer in self.layers:
            h, k, v = layer(h, None, None)
            ks.append(k)
            vs.append(v)
        S = h.shape[1] // self.out_ds_rate
        out = self.out_proj(h.reshape(B, S, -1))
        return out, {"conv_tail": conv_tail, "ks": ks, "vs": vs}

    def decode_patch(self, patch: mx.array, state: dict[str, Any]) -> tuple[mx.array, dict[str, Any]]:
        """patch: [B, 4, 128] (denormalized)."""
        B = patch.shape[0]
        conv_in = mx.concatenate([state["conv_tail"], patch], axis=1)
        new_tail = patch[:, -1:, :]
        h = self.in_proj(self.ds_proj(conv_in))
        new_ks, new_vs = [], []
        for i, layer in enumerate(self.layers):
            h, k, v = layer(h, state["ks"][i], state["vs"][i])
            new_ks.append(k)
            new_vs.append(v)
        out = self.out_proj(h.reshape(B, 1, -1))
        return out, {"conv_tail": new_tail, "ks": new_ks, "vs": new_vs}


# ---------------------------------------------------------------------------
# 2. Pure-MLX 28L Qwen2.5 Backbone
# ---------------------------------------------------------------------------


class Qwen2AttentionMLX(nn.Module):
    def __init__(self, cfg: dict[str, Any]):
        super().__init__()
        h = int(cfg["hidden_size"])
        self.num_heads = int(cfg["num_attention_heads"])
        self.num_kv_heads = int(cfg["num_key_value_heads"])
        self.head_dim = h // self.num_heads
        self.scale = self.head_dim ** -0.5
        self.rope_theta = float(cfg.get("rope_theta", 1_000_000.0))

        self.q_proj = nn.Linear(h, self.num_heads * self.head_dim, bias=True)
        self.k_proj = nn.Linear(h, self.num_kv_heads * self.head_dim, bias=True)
        self.v_proj = nn.Linear(h, self.num_kv_heads * self.head_dim, bias=True)
        self.o_proj = nn.Linear(self.num_heads * self.head_dim, h, bias=False)

    def __call__(
        self,
        x: mx.array,
        cache_k: mx.array,
        cache_v: mx.array,
        offset: int,
    ) -> tuple[mx.array, mx.array, mx.array]:
        B, L, _ = x.shape
        q = self.q_proj(x).reshape(B, L, self.num_heads, self.head_dim).transpose(0, 2, 1, 3)
        k = self.k_proj(x).reshape(B, L, self.num_kv_heads, self.head_dim).transpose(0, 2, 1, 3)
        v = self.v_proj(x).reshape(B, L, self.num_kv_heads, self.head_dim).transpose(0, 2, 1, 3)

        q = mx.fast.rope(q, self.head_dim, traditional=False, base=self.rope_theta, scale=1.0, offset=offset)
        k = mx.fast.rope(k, self.head_dim, traditional=False, base=self.rope_theta, scale=1.0, offset=offset)

        end = offset + L
        cache_k[:, :, offset:end, :] = k
        cache_v[:, :, offset:end, :] = v

        k_valid = cache_k[:, :, :end, :]
        v_valid = cache_v[:, :, :end, :]
        mask = "causal" if L > 1 else None
        out = mx.fast.scaled_dot_product_attention(q, k_valid, v_valid, scale=self.scale, mask=mask)
        out = out.transpose(0, 2, 1, 3).reshape(B, L, -1)
        return self.o_proj(out), cache_k, cache_v


class Qwen2MlpMLX(nn.Module):
    def __init__(self, cfg: dict[str, Any]):
        super().__init__()
        h = int(cfg["hidden_size"])
        inter = int(cfg["intermediate_size"])
        self.gate_proj = nn.Linear(h, inter, bias=False)
        self.up_proj = nn.Linear(h, inter, bias=False)
        self.down_proj = nn.Linear(inter, h, bias=False)

    def __call__(self, x: mx.array) -> mx.array:
        return self.down_proj(nn.silu(self.gate_proj(x)) * self.up_proj(x))


class Qwen2LayerMLX(nn.Module):
    def __init__(self, cfg: dict[str, Any]):
        super().__init__()
        h = int(cfg["hidden_size"])
        eps = float(cfg.get("rms_norm_eps", 1e-6))
        self.input_layernorm = nn.RMSNorm(h, eps=eps)
        self.self_attn = Qwen2AttentionMLX(cfg)
        self.post_attention_layernorm = nn.RMSNorm(h, eps=eps)
        self.mlp = Qwen2MlpMLX(cfg)

    def __call__(
        self,
        x: mx.array,
        cache_k: mx.array,
        cache_v: mx.array,
        offset: int,
    ) -> tuple[mx.array, mx.array, mx.array]:
        h, cache_k, cache_v = self.self_attn(self.input_layernorm(x), cache_k, cache_v, offset)
        x = x + h
        x = x + self.mlp(self.post_attention_layernorm(x))
        return x, cache_k, cache_v


class Qwen2BackboneMLX(nn.Module):
    def __init__(self, cfg: dict[str, Any]):
        super().__init__()
        self.cfg = cfg
        h = int(cfg["hidden_size"])
        eps = float(cfg.get("rms_norm_eps", 1e-6))
        self.num_layers = int(cfg["num_hidden_layers"])
        self.num_kv_heads = int(cfg["num_key_value_heads"])
        self.head_dim = h // int(cfg["num_attention_heads"])
        self.embed_tokens = nn.Embedding(int(cfg["vocab_size"]), h)
        self.layers = [Qwen2LayerMLX(cfg) for _ in range(self.num_layers)]
        self.norm = nn.RMSNorm(h, eps=eps)

    def allocate_kv_cache(self, max_len: int = 1024, dtype: mx.Dtype = mx.float16) -> dict[str, Any]:
        ks = [mx.zeros((1, self.num_kv_heads, max_len, self.head_dim), dtype=dtype) for _ in range(self.num_layers)]
        vs = [mx.zeros((1, self.num_kv_heads, max_len, self.head_dim), dtype=dtype) for _ in range(self.num_layers)]
        return {"ks": ks, "vs": vs, "offset": 0}

    def __call__(self, inputs_embeds: mx.array, cache: dict[str, Any]) -> mx.array:
        x = inputs_embeds
        offset = cache["offset"]
        ks, vs = cache["ks"], cache["vs"]
        for i, layer in enumerate(self.layers):
            x, ks[i], vs[i] = layer(x, ks[i], vs[i], offset)
        cache["offset"] = offset + x.shape[1]
        return self.norm(x)


# ---------------------------------------------------------------------------
# 3. Pure-MLX 18L CFG0 MeanFlow DiT with Anchor DiT KV Pre-Caching
# ---------------------------------------------------------------------------


def _timestep_embedding(t: mx.array, dim: int = 256, max_period: float = 10000.0) -> mx.array:
    half = dim // 2
    freqs = mx.exp(-math.log(max_period) * mx.arange(half, dtype=mx.float32) / half)
    args = t[:, None].astype(mx.float32) * freqs[None, :]
    return mx.concatenate([mx.cos(args), mx.sin(args)], axis=-1)


class TimestepEmbedderMLX(nn.Module):
    def __init__(self, hidden_size: int = 1024, freq_dim: int = 256):
        super().__init__()
        self.freq_dim = freq_dim
        self.fc1 = nn.Linear(freq_dim, hidden_size, bias=True)
        self.fc2 = nn.Linear(hidden_size, hidden_size, bias=True)

    def __call__(self, t: mx.array, dtype: mx.Dtype) -> mx.array:
        emb = _timestep_embedding(t, self.freq_dim).astype(dtype)
        return self.fc2(nn.silu(self.fc1(emb)))


class DiTAttentionMLX(nn.Module):
    def __init__(self, hidden_size: int = 1024, num_heads: int = 16, rotary_theta: float = 10000.0):
        super().__init__()
        self.num_heads = num_heads
        self.head_dim = hidden_size // num_heads
        self.scale = self.head_dim ** -0.5
        self.rotary_theta = rotary_theta
        self.qkv_proj = nn.Linear(hidden_size, 3 * hidden_size, bias=False)
        self.q_norm = nn.RMSNorm(self.head_dim, eps=1e-6)
        self.k_norm = nn.RMSNorm(self.head_dim, eps=1e-6)
        self.o_proj = nn.Linear(hidden_size, hidden_size, bias=True)

    def __call__(
        self,
        x: mx.array,
        pos_offset: int,
        cache_k: mx.array | None = None,
        cache_v: mx.array | None = None,
        attn_mask: Any = "causal",
    ) -> tuple[mx.array, mx.array, mx.array]:
        B, L, _ = x.shape
        qkv = self.qkv_proj(x)
        q, k, v = mx.split(qkv, 3, axis=-1)
        q = q.reshape(B, L, self.num_heads, self.head_dim).transpose(0, 2, 1, 3)
        k = k.reshape(B, L, self.num_heads, self.head_dim).transpose(0, 2, 1, 3)
        v = v.reshape(B, L, self.num_heads, self.head_dim).transpose(0, 2, 1, 3)

        q = self.q_norm(q)
        k = self.k_norm(k)
        q = mx.fast.rope(q, self.head_dim, traditional=False, base=self.rotary_theta, scale=1.0, offset=pos_offset)
        k = mx.fast.rope(k, self.head_dim, traditional=False, base=self.rotary_theta, scale=1.0, offset=pos_offset)

        if cache_k is not None and cache_v is not None:
            # In-place write into pre-allocated KV buffer avoids 18xNFE full-prefix concatenations!
            cache_k[:, :, pos_offset : pos_offset + L, :] = k
            cache_v[:, :, pos_offset : pos_offset + L, :] = v
            k_all = cache_k[:, :, : pos_offset + L, :]
            v_all = cache_v[:, :, : pos_offset + L, :]
        else:
            k_all, v_all = k, v

        out = mx.fast.scaled_dot_product_attention(q, k_all, v_all, scale=self.scale, mask=attn_mask)
        out = out.transpose(0, 2, 1, 3).reshape(B, L, -1)
        return self.o_proj(out), k, v


class DiTMlpMLX(nn.Module):
    def __init__(self, hidden_size: int = 1024, ffn_hidden_size: int = 4096):
        super().__init__()
        self.fc1 = nn.Linear(hidden_size, ffn_hidden_size, bias=True)
        self.fc2 = nn.Linear(ffn_hidden_size, hidden_size, bias=True)

    def __call__(self, x: mx.array) -> mx.array:
        return self.fc2(nn.gelu_approx(self.fc1(x)))


class DiTBlockMLX(nn.Module):
    def __init__(self, hidden_size: int = 1024, num_heads: int = 16, ffn_hidden_size: int = 4096, rotary_theta: float = 10000.0):
        super().__init__()
        self.attn = DiTAttentionMLX(hidden_size, num_heads, rotary_theta)
        self.ffn = DiTMlpMLX(hidden_size, ffn_hidden_size)
        self.adaln = nn.Linear(hidden_size, 6 * hidden_size, bias=True)

    def __call__(
        self,
        x: mx.array,
        mod: tuple[mx.array, mx.array, mx.array, mx.array, mx.array, mx.array],
        pos_offset: int,
        cache_k: mx.array | None = None,
        cache_v: mx.array | None = None,
        attn_mask: Any = "causal",
    ) -> tuple[mx.array, mx.array, mx.array]:
        shift_a, scale_a1, gate_a, shift_f, scale_f1, gate_f = mod
        attn_in = mx.fast.layer_norm(x, None, None, 1e-5) * scale_a1 + shift_a
        h, k, v = self.attn(attn_in, pos_offset, cache_k, cache_v, attn_mask)
        x = x + gate_a * h

        ffn_in = mx.fast.layer_norm(x, None, None, 1e-5) * scale_f1 + shift_f
        x = x + gate_f * self.ffn(ffn_in)
        return x, k, v


class MeanFlowDiTMLX(nn.Module):
    def __init__(self, cfg: dict[str, Any], out_dim: int = 128, has_duration_embedder: bool = True):
        super().__init__()
        h = int(cfg["hidden_size"])
        ffn = int(cfg["ffn_hidden_size"])
        heads = int(cfg["num_heads"])
        n_layers = int(cfg["num_layers"])
        theta = float(cfg.get("rotary_theta", 10000.0))
        self.hidden_size = h
        self.num_layers = n_layers
        self.num_heads = heads
        self.head_dim = h // heads

        self.input_layer = nn.Linear(h, h, bias=True)
        self.time_embedder = TimestepEmbedderMLX(h)
        self.duration_embedder = TimestepEmbedderMLX(h) if has_duration_embedder else None
        self.blocks = [DiTBlockMLX(h, heads, ffn, theta) for _ in range(n_layers)]
        self.final_adaln = nn.Linear(h, 2 * h, bias=True)
        self.final_linear = nn.Linear(h, out_dim, bias=True)

    def precompute_mods(
        self,
        g_cond: mx.array,
        nfe: int,
        dtype: mx.Dtype,
        time_shift: float = 1.0,
        custom_times: list[float] | None = None,
    ) -> tuple[list[list[tuple[mx.array, ...]]], list[tuple[mx.array, mx.array]], mx.array]:
        """Precompute & pre-split per-ODE-step block mods & final mods once per chunk."""
        if custom_times is not None:
            times = mx.array(custom_times, dtype=mx.float32)
            dts = mx.array([1.0 - float(t) for t in custom_times], dtype=mx.float32)
            nfe = len(custom_times)
        else:
            u = mx.linspace(0.0, 1.0, nfe + 1, dtype=mx.float32)
            if abs(time_shift - 1.0) > 1e-6:
                s = float(time_shift)
                grid = mx.clip((s * u) / (1.0 + (s - 1.0) * u), 0.0, 1.0)
            else:
                grid = u
            times = grid[:-1]
            dts = grid[1:] - times
        g = g_cond.astype(dtype)
        c = self.time_embedder(times, dtype)
        if self.duration_embedder is not None:
            c = c + self.duration_embedder(dts, dtype)
        c = c + g
        c_act = nn.silu(c)
        all_block_mods: list[list[tuple[mx.array, ...]]] = [[] for _ in range(nfe)]
        one = mx.array(1.0, dtype=dtype)
        for blk in self.blocks:
            bm = blk.adaln(c_act)  # [nfe, 6*h]
            for oi in range(nfe):
                s_a, sc_a, g_a, s_f, sc_f, g_f = mx.split(bm[oi : oi + 1], 6, axis=-1)
                all_block_mods[oi].append(
                    (s_a[:, None, :], one + sc_a[:, None, :], g_a[:, None, :], s_f[:, None, :], one + sc_f[:, None, :], g_f[:, None, :])
                )
        fm = self.final_adaln(c_act)  # [nfe, 2*h]
        final_mods: list[tuple[mx.array, mx.array]] = []
        for oi in range(nfe):
            sf_f, scf_f = mx.split(fm[oi : oi + 1], 2, axis=-1)
            final_mods.append((sf_f[:, None, :], one + scf_f[:, None, :]))
        return all_block_mods, final_mods, dts.astype(dtype)

    def prefill_kv(
        self,
        prefix_seq: mx.array,
        block_mods: list[list[tuple[mx.array, ...]]],
        nfe: int,
    ) -> tuple[list[list[mx.array]], list[list[mx.array]]]:
        """Prefill KV cache for prefix_seq [1, P, 1024] across all nfe ODE steps."""
        x0 = self.input_layer(prefix_seq)
        all_k: list[list[mx.array]] = []
        all_v: list[list[mx.array]] = []
        for oi in range(nfe):
            x = x0
            ks, vs = [], []
            for li, blk in enumerate(self.blocks):
                x, k, v = blk(x, block_mods[oi][li], pos_offset=0, cache_k=None, cache_v=None, attn_mask="causal")
                ks.append(k)
                vs.append(v)
            all_k.append(ks)
            all_v.append(vs)
        return all_k, all_v

    def step_cached(
        self,
        x_in: mx.array,
        ode_block_mods: list[tuple[mx.array, ...]],
        ode_final_mod: tuple[mx.array, mx.array],
        pos_offset: int,
        cache_ks: list[mx.array],
        cache_vs: list[mx.array],
        valid_len: int,
        attn_mask: mx.array,
    ) -> mx.array:
        """x_in: [1, 10, 1024] = [prev_unit(5), current_hidden(1), z_proj(4)]. Updates cache_ks/vs in-place."""
        x = self.input_layer(x_in)
        for li, blk in enumerate(self.blocks):
            x, _, _ = blk(x, ode_block_mods[li], pos_offset=pos_offset, cache_k=cache_ks[li], cache_v=cache_vs[li], attn_mask=attn_mask)
        shift_f, scale_f1 = ode_final_mod
        x_lat = mx.fast.layer_norm(x[:, -4:, :], None, None, 1e-5) * scale_f1 + shift_f
        return self.final_linear(x_lat)


# ---------------------------------------------------------------------------
# 4. Pure-MLX Streaming Vocos48kV3 (Zero PyTorch at Runtime!)
# ---------------------------------------------------------------------------


class SnakeBetaMLX(nn.Module):
    def __init__(self, channels: int):
        super().__init__()
        self.log_alpha = mx.zeros((channels,))
        self.log_beta = mx.zeros((channels,))
        self._alpha: mx.array | None = None
        self._inv_beta: mx.array | None = None

    def precompute(self) -> None:
        self._alpha = mx.exp(mx.clip(self.log_alpha, -4.0, 4.0))
        self._inv_beta = mx.exp(-mx.clip(self.log_beta, -4.0, 4.0))

    def __call__(self, x: mx.array) -> mx.array:
        a = self._alpha if self._alpha is not None else mx.exp(mx.clip(self.log_alpha, -4.0, 4.0))
        inv_b = self._inv_beta if self._inv_beta is not None else mx.exp(-mx.clip(self.log_beta, -4.0, 4.0))
        s = mx.sin(a * x)
        return x + inv_b * (s * s)


class QuasiCausalConv1dMLX(nn.Module):
    def __init__(self, in_ch: int, out_ch: int, k: int, right_pad: int = 0, dilation: int = 1, groups: int = 1, bias: bool = True):
        super().__init__()
        self.out_ch = out_ch
        self.k = k
        self.dilation = int(dilation)
        self.total_pad = (k - 1) * self.dilation
        self.right_pad = right_pad
        self.left_pad = self.total_pad - right_pad
        self.conv = nn.Conv1d(in_ch, out_ch, kernel_size=k, stride=1, padding=0, dilation=self.dilation, groups=groups, bias=bias)

    def stream_step(self, x: mx.array, state: dict[str, Any]) -> mx.array:
        """x: [B, T, C] (channels-last MLX convention)."""
        B, T, C = x.shape
        if self.total_pad == 0:
            return self.conv(x)
        if T == 0:
            return mx.zeros((B, 0, self.out_ch), dtype=x.dtype)
        if not state["started"]:
            cat = mx.concatenate([mx.zeros((B, self.left_pad, C), dtype=x.dtype), x], axis=1) if self.left_pad > 0 else x
            state["started"] = True
        else:
            cat = mx.concatenate([state["buf"], x], axis=1)
        if cat.shape[1] < self.total_pad + 1:
            state["buf"] = cat
            return mx.zeros((B, 0, self.out_ch), dtype=x.dtype)
        out = self.conv(cat)
        state["buf"] = cat[:, -self.total_pad :, :]
        return out

    def flush_step(self, x_tail: mx.array, state: dict[str, Any]) -> mx.array:
        B, T, C = x_tail.shape
        if self.total_pad == 0:
            return self.conv(x_tail) if T > 0 else mx.zeros((B, 0, self.out_ch), dtype=x_tail.dtype)
        if not state["started"]:
            if T == 0:
                return mx.zeros((B, 0, self.out_ch), dtype=x_tail.dtype)
            cat = mx.concatenate([mx.zeros((B, self.left_pad, C), dtype=x_tail.dtype), x_tail], axis=1) if self.left_pad > 0 else x_tail
            state["started"] = True
        else:
            cat = mx.concatenate([state["buf"], x_tail], axis=1) if T > 0 else state["buf"]
        if self.right_pad > 0:
            cat = mx.concatenate([cat, mx.zeros((B, self.right_pad, C), dtype=cat.dtype)], axis=1)
        if cat.shape[1] < self.total_pad + 1:
            return mx.zeros((B, 0, self.out_ch), dtype=cat.dtype)
        out = self.conv(cat)
        state["buf"] = None
        return out


class SnakeConvNeXtMLX(nn.Module):
    def __init__(self, dim: int, inter_dim: int, k: int, right_pad: int):
        super().__init__()
        self.right_pad = right_pad
        self.dwconv = QuasiCausalConv1dMLX(dim, dim, k=k, right_pad=right_pad, groups=dim)
        self.norm = nn.LayerNorm(dim, eps=1e-6)
        self.pwconv1 = nn.Linear(dim, inter_dim, bias=True)
        self.act = SnakeBetaMLX(inter_dim)
        self.pwconv2 = nn.Linear(inter_dim, dim, bias=True)
        self.gamma = mx.ones((dim,))

    def _mlp(self, y: mx.array) -> mx.array:
        return self.gamma * self.pwconv2(self.act(self.pwconv1(self.norm(y))))

    def stream_step(self, x: mx.array, c_st: dict[str, Any], res_buf: mx.array | None) -> tuple[mx.array, mx.array | None]:
        y = self.dwconv.stream_step(x, c_st)
        if self.right_pad == 0:
            return (x + self._mlp(y)) if y.shape[1] > 0 else y, None
        cat_r = x if res_buf is None else mx.concatenate([res_buf, x], axis=1)
        n_out = y.shape[1]
        if n_out == 0:
            return y, cat_r
        return cat_r[:, :n_out, :] + self._mlp(y), cat_r[:, n_out:, :]

    def flush_step(self, x_tail: mx.array, c_st: dict[str, Any], res_buf: mx.array | None) -> mx.array:
        y = self.dwconv.flush_step(x_tail, c_st)
        if y.shape[1] == 0:
            return y
        if self.right_pad == 0:
            return x_tail + self._mlp(y)
        cat_r = x_tail if res_buf is None else (mx.concatenate([res_buf, x_tail], axis=1) if x_tail.shape[1] > 0 else res_buf)
        return cat_r[:, : y.shape[1], :] + self._mlp(y)


class Vocos48kV3MLX(nn.Module):
    def __init__(self, cfg: dict[str, Any]):
        super().__init__()
        self.cfg = cfg
        dim = int(cfg["dim"])
        inter = int(cfg["intermediate_dim"])
        self.n_fft = int(cfg["n_fft"])
        self.hop = int(cfg["hop_length"])
        self.n_bins = self.n_fft // 2 + 1
        self.up_factor = int(cfg["upsample_factor"])
        self.center_pad = (self.n_fft - self.hop) // 2
        self.log_mag_min = float(cfg["log_mag_min"])
        self.log_mag_max = float(cfg["log_mag_max"])

        la = int(cfg["lookahead_25hz"])
        brp = int(cfg["block_right_pad"])
        self.conv_pre = QuasiCausalConv1dMLX(int(cfg["latent_dim"]), dim, k=2 * la + 1, right_pad=la)
        self.norm_pre = nn.LayerNorm(dim, eps=1e-6)
        self.pre_blocks = [SnakeConvNeXtMLX(dim, inter, k=int(cfg["pre_kernel_size"]), right_pad=0) for _ in range(int(cfg["num_pre_layers"]))]
        self.up_proj = nn.Linear(dim, dim * self.up_factor, bias=True)
        self.up_smooth = QuasiCausalConv1dMLX(dim, dim, k=5, right_pad=brp)
        self.norm_up = nn.LayerNorm(dim, eps=1e-6)
        self.blocks = [SnakeConvNeXtMLX(dim, inter, k=int(cfg["kernel_size"]), right_pad=brp) for _ in range(int(cfg["num_layers"]))]
        self.norm_post = nn.LayerNorm(dim, eps=1e-6)
        self.head = nn.Linear(dim, self.n_bins * 3, bias=True)

        # Periodic Hann window matching torch.hann_window(n_fft, periodic=True)
        n = np.arange(self.n_fft, dtype=np.float32)
        win = 0.5 - 0.5 * np.cos(2.0 * np.pi * n / self.n_fft)
        self._win_np = win
        self._win_sq_np = win * win
        self._win_mx = mx.array(win)

    @classmethod
    def from_pretrained(cls, vocos_dir: str | Path) -> "Vocos48kV3MLX":
        vdir = Path(vocos_dir)
        cfg_p = vdir / "vocos_48k_v2_config.json"
        if not cfg_p.is_file():
            cfg_p = vdir / "config.json"
        cfg = json.loads(cfg_p.read_text(encoding="utf-8"))
        m = cls(cfg)
        raw = mx.load(str(vdir / "vocos_48k_v2.safetensors"))

        def _conv(mod: QuasiCausalConv1dMLX, pfx: str):
            mod.conv.weight = raw[f"{pfx}.conv.weight"].astype(mx.float32).transpose(0, 2, 1)
            mod.conv.bias = raw[f"{pfx}.conv.bias"].astype(mx.float32)

        def _lin(mod: nn.Linear, pfx: str):
            mod.weight = raw[f"{pfx}.weight"].astype(mx.float32)
            mod.bias = raw[f"{pfx}.bias"].astype(mx.float32)

        def _ln(mod: nn.LayerNorm, pfx: str):
            mod.weight = raw[f"{pfx}.weight"].astype(mx.float32)
            mod.bias = raw[f"{pfx}.bias"].astype(mx.float32)

        def _blk(mod: SnakeConvNeXtMLX, pfx: str):
            _conv(mod.dwconv, f"{pfx}.dwconv")
            _ln(mod.norm, f"{pfx}.norm")
            _lin(mod.pwconv1, f"{pfx}.pwconv1")
            mod.act.log_alpha = raw[f"{pfx}.act.log_alpha"].astype(mx.float32)
            mod.act.log_beta = raw[f"{pfx}.act.log_beta"].astype(mx.float32)
            mod.act.precompute()
            _lin(mod.pwconv2, f"{pfx}.pwconv2")
            mod.gamma = raw[f"{pfx}.gamma"].astype(mx.float32)

        _conv(m.conv_pre, "conv_pre")
        _ln(m.norm_pre, "norm_pre")
        for i, blk in enumerate(m.pre_blocks):
            _blk(blk, f"pre_blocks.{i}")
        _lin(m.up_proj, "up_proj")
        _conv(m.up_smooth, "up_smooth")
        _ln(m.norm_up, "norm_up")
        for i, blk in enumerate(m.blocks):
            _blk(blk, f"blocks.{i}")
        _ln(m.norm_post, "norm_post")
        _lin(m.head, "head")
        mx.eval(m.parameters())
        return m

    def init_stream_state(self) -> dict[str, Any]:
        return {
            "conv_pre": {"buf": None, "started": False},
            "pre_c": [{"buf": None, "started": False} for _ in self.pre_blocks],
            "pre_r": [None for _ in self.pre_blocks],
            "up_smooth": {"buf": None, "started": False},
            "main_c": [{"buf": None, "started": False} for _ in self.blocks],
            "main_r": [None for _ in self.blocks],
            "ola_tail": np.zeros(self.n_fft - self.hop, dtype=np.float32),
            "w2_tail": np.zeros(self.n_fft - self.hop, dtype=np.float32),
            "started_ola": False,
        }

    def _frames_from_h(self, h: mx.array) -> np.ndarray:
        """h: [1, N, dim] -> numpy windowed frames [N, n_fft]."""
        spec_out = self.head(self.norm_post(h))
        log_mag, u_raw, v_raw = mx.split(spec_out, 3, axis=-1)
        mag = mx.exp(mx.clip(log_mag, self.log_mag_min, self.log_mag_max))
        inv_n = mx.rsqrt(u_raw * u_raw + v_raw * v_raw + 1e-8)
        real = mag * (u_raw * inv_n)
        imag = mag * (v_raw * inv_n)
        cspec = real + 1j * imag  # [1, N, n_bins]
        frames = mx.fft.irfft(cspec, n=self.n_fft, axis=-1) * self._win_mx[None, None, :]
        mx.eval(frames)
        return np.array(frames[0], dtype=np.float32)

    def _ola_push(self, frames_np: np.ndarray, st: dict[str, Any], flush: bool = False) -> np.ndarray:
        N = frames_np.shape[0]
        tail_len = self.n_fft - self.hop
        if N == 0 and not flush:
            return np.zeros((0,), dtype=np.float32)
        if N > 0:
            buf_len = tail_len + N * self.hop
            ola = np.zeros(buf_len, dtype=np.float32)
            env = np.zeros(buf_len, dtype=np.float32)
            ola[:tail_len] = st["ola_tail"]
            env[:tail_len] = st["w2_tail"]
            for i in range(N):
                s = i * self.hop
                ola[s : s + self.n_fft] += frames_np[i]
                env[s : s + self.n_fft] += self._win_sq_np
            emit_end = N * self.hop
            st["ola_tail"] = ola[emit_end:].copy()
            st["w2_tail"] = env[emit_end:].copy()
            start = 0 if st["started_ola"] else self.center_pad
            st["started_ola"] = True
            pcm = ola[start:emit_end] / np.maximum(env[start:emit_end], 1e-8)
        else:
            pcm = np.zeros((0,), dtype=np.float32)

        if flush and st["started_ola"]:
            # Final center_pad samples of tail complete the last N*hop alignment
            end_tail = tail_len - self.center_pad
            if end_tail > 0:
                rem = st["ola_tail"][:end_tail] / np.maximum(st["w2_tail"][:end_tail], 1e-8)
                pcm = np.concatenate([pcm, rem], axis=0) if len(pcm) > 0 else rem
        return pcm.astype(np.float32)

    def stream_step(self, lat_patch: mx.array, st: dict[str, Any]) -> np.ndarray:
        """lat_patch: [1, T, 128] (denormalized FP32)."""
        x = self.conv_pre.stream_step(lat_patch.astype(mx.float32), st["conv_pre"])
        if x.shape[1] == 0:
            return np.zeros((0,), dtype=np.float32)
        x = self.norm_pre(x)
        for i, blk in enumerate(self.pre_blocks):
            x, st["pre_r"][i] = blk.stream_step(x, st["pre_c"][i], st["pre_r"][i])
            if x.shape[1] == 0:
                return np.zeros((0,), dtype=np.float32)
        B, T, _ = x.shape
        up = self.up_proj(x).reshape(B, T * self.up_factor, -1)
        up = self.up_smooth.stream_step(up, st["up_smooth"])
        if up.shape[1] == 0:
            return np.zeros((0,), dtype=np.float32)
        up = self.norm_up(up)
        for i, blk in enumerate(self.blocks):
            up, st["main_r"][i] = blk.stream_step(up, st["main_c"][i], st["main_r"][i])
            if up.shape[1] == 0:
                return np.zeros((0,), dtype=np.float32)
        return self._ola_push(self._frames_from_h(up), st, flush=False)

    def flush(self, st: dict[str, Any]) -> np.ndarray:
        empty = mx.zeros((1, 0, int(self.cfg["latent_dim"])), dtype=mx.float32)
        x = self.conv_pre.flush_step(empty, st["conv_pre"])
        if x.shape[1] > 0:
            x = self.norm_pre(x)
        for i, blk in enumerate(self.pre_blocks):
            x = blk.flush_step(x, st["pre_c"][i], st["pre_r"][i])
        if x.shape[1] > 0:
            up = self.up_proj(x).reshape(1, x.shape[1] * self.up_factor, -1)
        else:
            up = mx.zeros((1, 0, int(self.cfg["dim"])), dtype=mx.float32)
        up = self.up_smooth.flush_step(up, st["up_smooth"])
        if up.shape[1] > 0:
            up = self.norm_up(up)
        for i, blk in enumerate(self.blocks):
            up = blk.flush_step(up, st["main_c"][i], st["main_r"][i])
        frames_np = self._frames_from_h(up) if up.shape[1] > 0 else np.zeros((0, self.n_fft), dtype=np.float32)
        return self._ola_push(frames_np, st, flush=True)


class CausalSnakeResBlockMLX(nn.Module):
    """Streaming MLX mirror of ISTFTNet48k CausalSnakeResBlock."""

    def __init__(self, ch: int, k: int, dilations: tuple[int, ...], depthwise_sep: bool = False):
        super().__init__()
        self.dilations = tuple(int(d) for d in dilations)
        self.depthwise_sep = bool(depthwise_sep)
        groups = ch if self.depthwise_sep else 1
        self.acts1 = [SnakeBetaMLX(ch) for _ in self.dilations]
        self.convs1 = [QuasiCausalConv1dMLX(ch, ch, k=k, right_pad=0, dilation=d, groups=groups) for d in self.dilations]
        self.acts2 = [SnakeBetaMLX(ch) for _ in self.dilations]
        self.convs2 = [QuasiCausalConv1dMLX(ch, ch, k=k, right_pad=0, dilation=1, groups=groups) for _ in self.dilations]
        if self.depthwise_sep:
            self.pw1 = [nn.Linear(ch, ch, bias=True) for _ in self.dilations]
            self.pw2 = [nn.Linear(ch, ch, bias=True) for _ in self.dilations]
        else:
            self.pw1 = None
            self.pw2 = None

    def init_state(self) -> list[tuple[dict[str, Any], dict[str, Any]]]:
        return [({"buf": None, "started": False}, {"buf": None, "started": False}) for _ in self.dilations]

    def stream_step(self, x: mx.array, states: list[tuple[dict[str, Any], dict[str, Any]]]) -> mx.array:
        if x.shape[1] == 0:
            return x
        for i in range(len(self.dilations)):
            s1, s2 = states[i]
            xt = self.convs1[i].stream_step(self.acts1[i](x), s1)
            if self.pw1 is not None:
                xt = self.pw1[i](xt)
            xt = self.convs2[i].stream_step(self.acts2[i](xt), s2)
            if self.pw2 is not None:
                xt = self.pw2[i](xt)
            x = x + xt
        return x


class CausalMRFStageMLX(nn.Module):
    """Streaming MLX mirror of ISTFTNet48k CausalMRFStage."""

    def __init__(
        self,
        in_ch: int,
        out_ch: int,
        upsample_factor: int,
        res_kernels: tuple[int, ...],
        res_dilations: tuple[int, ...],
        depthwise_sep: bool = False,
        smooth_right_pad: int = 1,
    ):
        super().__init__()
        self.out_ch = int(out_ch)
        self.upsample_factor = int(upsample_factor)
        self.act_in = SnakeBetaMLX(in_ch)
        self.up_proj = nn.Linear(in_ch, out_ch * upsample_factor, bias=True)
        self.up_smooth = QuasiCausalConv1dMLX(out_ch, out_ch, k=5, right_pad=smooth_right_pad)
        self.resblocks = [
            CausalSnakeResBlockMLX(out_ch, k=int(k), dilations=res_dilations, depthwise_sep=depthwise_sep)
            for k in res_kernels
        ]

    def _upsample(self, x: mx.array) -> mx.array:
        B, T, _ = x.shape
        h = self.up_proj(self.act_in(x))  # [B, T, out_ch * U]
        # PyTorch up_proj output layout: [B, out_ch, U, T] -> permute(0, 1, 3, 2) -> [B, out_ch, T*U]
        # Channels-last equivalent: reshape(B, T, out_ch, U) -> transpose(0, 1, 3, 2) -> reshape(B, T*U, out_ch)
        return h.reshape(B, T, self.out_ch, self.upsample_factor).transpose(0, 1, 3, 2).reshape(B, T * self.upsample_factor, self.out_ch)

    def init_state(self) -> dict[str, Any]:
        return {"up_smooth": {"buf": None, "started": False}, "resblocks": [rb.init_state() for rb in self.resblocks]}

    def stream_step(self, x: mx.array, st: dict[str, Any]) -> mx.array:
        B = x.shape[0]
        if x.shape[1] == 0:
            return mx.zeros((B, 0, self.out_ch), dtype=x.dtype)
        h = self.up_smooth.stream_step(self._upsample(x), st["up_smooth"])
        if h.shape[1] == 0:
            return h
        acc = None
        for rb, rbs in zip(self.resblocks, st["resblocks"]):
            r = rb.stream_step(h, rbs)
            acc = r if acc is None else (acc + r)
        return acc * mx.array(1.0 / len(self.resblocks), dtype=h.dtype)

    def flush_step(self, x_tail: mx.array, st: dict[str, Any]) -> mx.array:
        B = x_tail.shape[0]
        up_t = self._upsample(x_tail) if x_tail.shape[1] > 0 else mx.zeros((B, 0, self.out_ch), dtype=x_tail.dtype)
        h = self.up_smooth.flush_step(up_t, st["up_smooth"])
        if h.shape[1] == 0:
            return h
        acc = None
        for rb, rbs in zip(self.resblocks, st["resblocks"]):
            r = rb.stream_step(h, rbs)
            acc = r if acc is None else (acc + r)
        return acc * mx.array(1.0 / len(self.resblocks), dtype=h.dtype)


class ISTFTNet48kMLX(nn.Module):
    """Pure-MLX Streaming ISTFTNet48k (BigVGAN-class 1000 Hz SnakeBeta MRF + 4 ms iSTFT, ~2.65 ms/patch FP16)."""

    def __init__(self, cfg: dict[str, Any], dtype: mx.Dtype = mx.float16):
        super().__init__()
        self.cfg = cfg
        self.dtype = dtype
        chs = [int(c) for c in cfg["channels"]]
        ups = [int(u) for u in cfg["upsample_rates"]]
        rks = tuple(int(k) for k in cfg["res_kernels"])
        rds = tuple(int(d) for d in cfg["res_dilations"])
        dw = bool(cfg.get("depthwise_sep", False))
        la = int(cfg.get("lookahead_25hz", 1))
        srp = int(cfg.get("smooth_right_pad", 1))

        self.n_fft = int(cfg["n_fft"])
        self.hop = int(cfg["hop_length"])
        self.n_bins = self.n_fft // 2 + 1
        self.center_pad = (self.n_fft - self.hop) // 2
        self.log_mag_min = float(cfg.get("log_mag_min", -12.0))
        self.log_mag_max = float(cfg.get("log_mag_max", 6.0))

        self.conv_pre = QuasiCausalConv1dMLX(int(cfg["latent_dim"]), chs[0], k=2 * la + 1, right_pad=la)
        self.pre_res = CausalSnakeResBlockMLX(chs[0], k=5, dilations=(1, 2), depthwise_sep=False)
        self.stages = [
            CausalMRFStageMLX(chs[i], chs[i + 1], ups[i], rks, rds, depthwise_sep=dw, smooth_right_pad=srp)
            for i in range(len(ups))
        ]
        self.act_post = SnakeBetaMLX(chs[-1])
        self.head = nn.Linear(chs[-1], self.n_bins * 3, bias=True)

        n = np.arange(self.n_fft, dtype=np.float32)
        win = 0.5 - 0.5 * np.cos(2.0 * np.pi * n / self.n_fft)
        self._win_np = win
        self._win_sq_np = win * win
        self._win_mx = mx.array(win)

    @classmethod
    def from_pretrained(cls, vocoder_dir: str | Path, dtype: mx.Dtype = mx.float16) -> "ISTFTNet48kMLX":
        vdir = Path(vocoder_dir)
        cfg = json.loads((vdir / "istftnet_48k_config.json").read_text(encoding="utf-8"))
        m = cls(cfg, dtype=dtype)
        raw = mx.load(str(vdir / "istftnet_48k.safetensors"))

        def _conv(mod: QuasiCausalConv1dMLX, pfx: str, dt=dtype):
            mod.conv.weight = raw[f"{pfx}.conv.weight"].astype(dt).transpose(0, 2, 1)
            mod.conv.bias = raw[f"{pfx}.conv.bias"].astype(dt)

        def _snake(mod: SnakeBetaMLX, pfx: str, dt=dtype):
            mod.log_alpha = raw[f"{pfx}.log_alpha"].astype(dt)
            mod.log_beta = raw[f"{pfx}.log_beta"].astype(dt)
            mod.precompute()

        def _c1x1_as_lin(mod: nn.Linear, pfx: str, dt=dtype):
            w = raw[f"{pfx}.weight"].astype(dt)
            mod.weight = w.squeeze(-1) if w.ndim == 3 else w
            mod.bias = raw[f"{pfx}.bias"].astype(dt)

        def _rb(mod: CausalSnakeResBlockMLX, pfx: str):
            for i in range(len(mod.dilations)):
                _snake(mod.acts1[i], f"{pfx}.acts1.{i}")
                _conv(mod.convs1[i], f"{pfx}.convs1.{i}")
                _snake(mod.acts2[i], f"{pfx}.acts2.{i}")
                _conv(mod.convs2[i], f"{pfx}.convs2.{i}")
                if mod.pw1 is not None:
                    _c1x1_as_lin(mod.pw1[i], f"{pfx}.pw1.{i}")
                    _c1x1_as_lin(mod.pw2[i], f"{pfx}.pw2.{i}")

        _conv(m.conv_pre, "conv_pre")
        _rb(m.pre_res, "pre_res")
        for si, st in enumerate(m.stages):
            _snake(st.act_in, f"stages.{si}.act_in")
            _c1x1_as_lin(st.up_proj, f"stages.{si}.up_proj")
            _conv(st.up_smooth, f"stages.{si}.up_smooth")
            for ri, rb in enumerate(st.resblocks):
                _rb(rb, f"stages.{si}.resblocks.{ri}")
        # Keep post activation & iSTFT head in FP32 for zero harmonic rounding error!
        _snake(m.act_post, "act_post", dt=mx.float32)
        _c1x1_as_lin(m.head, "head", dt=mx.float32)
        mx.eval(m.parameters())
        return m

    def init_stream_state(self) -> dict[str, Any]:
        return {
            "conv_pre": {"buf": None, "started": False},
            "pre_res": self.pre_res.init_state(),
            "stages": [st.init_state() for st in self.stages],
            "ola_tail": np.zeros(self.n_fft - self.hop, dtype=np.float32),
            "w2_tail": np.zeros(self.n_fft - self.hop, dtype=np.float32),
            "started_ola": False,
        }

    def _frames_from_h(self, h: mx.array) -> np.ndarray:
        spec_out = self.head(self.act_post(h.astype(mx.float32)))
        log_mag, u_raw, v_raw = mx.split(spec_out, 3, axis=-1)
        mag = mx.exp(mx.clip(log_mag, self.log_mag_min, self.log_mag_max))
        inv_n = mx.rsqrt(u_raw * u_raw + v_raw * v_raw + 1e-8)
        cspec = mag * (u_raw * inv_n) + 1j * (mag * (v_raw * inv_n))
        frames = mx.fft.irfft(cspec, n=self.n_fft, axis=-1) * self._win_mx[None, None, :]
        mx.eval(frames)
        return np.array(frames[0], dtype=np.float32)

    def _ola_push(self, frames_np: np.ndarray, st: dict[str, Any], flush: bool = False) -> np.ndarray:
        N = frames_np.shape[0]
        tail_len = self.n_fft - self.hop
        if N == 0 and not flush:
            return np.zeros((0,), dtype=np.float32)
        if N > 0:
            buf_len = tail_len + N * self.hop
            ola = np.zeros(buf_len, dtype=np.float32)
            env = np.zeros(buf_len, dtype=np.float32)
            ola[:tail_len] = st["ola_tail"]
            env[:tail_len] = st["w2_tail"]
            for i in range(N):
                s = i * self.hop
                ola[s : s + self.n_fft] += frames_np[i]
                env[s : s + self.n_fft] += self._win_sq_np
            emit_end = N * self.hop
            st["ola_tail"] = ola[emit_end:].copy()
            st["w2_tail"] = env[emit_end:].copy()
            start = 0 if st["started_ola"] else self.center_pad
            st["started_ola"] = True
            pcm = ola[start:emit_end] / np.maximum(env[start:emit_end], 1e-8)
        else:
            pcm = np.zeros((0,), dtype=np.float32)
        if flush and st["started_ola"]:
            end_tail = tail_len - self.center_pad
            if end_tail > 0:
                rem = st["ola_tail"][:end_tail] / np.maximum(st["w2_tail"][:end_tail], 1e-8)
                pcm = np.concatenate([pcm, rem], axis=0) if len(pcm) > 0 else rem
        return pcm.astype(np.float32)

    def stream_step(self, lat_patch: mx.array, st: dict[str, Any]) -> np.ndarray:
        x = self.conv_pre.stream_step(lat_patch.astype(self.dtype), st["conv_pre"])
        if x.shape[1] == 0:
            return np.zeros((0,), dtype=np.float32)
        x = self.pre_res.stream_step(x, st["pre_res"])
        for stage, sst in zip(self.stages, st["stages"]):
            x = stage.stream_step(x, sst)
            if x.shape[1] == 0:
                return np.zeros((0,), dtype=np.float32)
        return self._ola_push(self._frames_from_h(x), st, flush=False)

    def flush(self, st: dict[str, Any]) -> np.ndarray:
        empty = mx.zeros((1, 0, int(self.cfg["latent_dim"])), dtype=self.dtype)
        x = self.conv_pre.flush_step(empty, st["conv_pre"])
        if x.shape[1] > 0:
            x = self.pre_res.stream_step(x, st["pre_res"])
        for stage, sst in zip(self.stages, st["stages"]):
            x = stage.flush_step(x, sst)
        frames_np = self._frames_from_h(x) if x.shape[1] > 0 else np.zeros((0, self.n_fft), dtype=np.float32)
        return self._ola_push(frames_np, st, flush=True)


class CausalConvTranspose1dMLX(nn.Module):
    """Exact streaming causal ConvTranspose1d (kernel=2*stride, external bias -> < 1e-6 parity!)."""

    def __init__(self, in_ch: int, out_ch: int, stride: int):
        super().__init__()
        self.out_ch = int(out_ch)
        self.stride = int(stride)
        self.kernel_size = 2 * self.stride
        self.overhang = self.stride
        self.conv_t = nn.ConvTranspose1d(in_ch, out_ch, kernel_size=self.kernel_size, stride=self.stride, padding=0, bias=False)
        self.bias = mx.zeros((out_ch,))

    def stream_step(self, x: mx.array, tail: mx.array | None) -> tuple[mx.array, mx.array | None]:
        B, T, _ = x.shape
        if T == 0:
            return mx.zeros((B, 0, self.out_ch), dtype=x.dtype), tail
        T_out = T * self.stride
        raw = self.conv_t(x)  # [B, T_out + overhang, out_ch]
        if tail is not None:
            head = raw[:, : self.overhang, :] + tail
            mid = raw[:, self.overhang : T_out, :]
            out = (mx.concatenate([head, mid], axis=1) if T_out > self.overhang else head) + self.bias
        else:
            out = raw[:, :T_out, :] + self.bias
        new_tail = raw[:, T_out:, :]
        return out, new_tail


class BigVGANMini48kMLX(nn.Module):
    """Pure-MLX Streaming BigVGANMini48k (pure time-domain causal BigVGAN, ~3.2 ms/patch FP16, ZERO iSTFT!)."""

    def __init__(self, cfg: dict[str, Any], dtype: mx.Dtype = mx.float16):
        super().__init__()
        self.cfg = cfg
        self.dtype = dtype
        c0 = int(cfg["initial_channel"])
        ups = [int(r) for r in cfg["upsample_rates"]]
        rks = tuple(int(k) for k in cfg["resblock_kernels"])
        rds = tuple(int(d) for d in cfg["resblock_dilations"])
        la = int(cfg.get("lookahead_25hz", 1))
        n_pre = int(cfg.get("pre_resblocks", 2))

        self.conv_pre = QuasiCausalConv1dMLX(int(cfg["latent_dim"]), c0, k=2 * la + 1, right_pad=la)
        self.pre_blocks = [CausalSnakeResBlockMLX(c0, k=5, dilations=(1, 2), depthwise_sep=False) for _ in range(n_pre)]

        self.ups = []
        self.mrf_blocks = []
        cin = c0
        for r in ups:
            cout = max(16, cin // 2)
            self.ups.append(CausalConvTranspose1dMLX(cin, cout, stride=r))
            self.mrf_blocks.append([CausalSnakeResBlockMLX(cout, k=k, dilations=rds, depthwise_sep=False) for k in rks])
            cin = cout

        self.act_post = SnakeBetaMLX(cin)
        self.conv_post = QuasiCausalConv1dMLX(cin, 1, k=7, right_pad=0, bias=False)

    @classmethod
    def from_pretrained(cls, vocoder_dir: str | Path, dtype: mx.Dtype = mx.float16) -> "BigVGANMini48kMLX":
        vdir = Path(vocoder_dir)
        cfg = json.loads((vdir / "bigvgan_mini_config.json").read_text(encoding="utf-8"))
        m = cls(cfg, dtype=dtype)
        raw = mx.load(str(vdir / "bigvgan_mini.safetensors"))

        def _conv(mod: QuasiCausalConv1dMLX, pfx: str, has_bias: bool = True, dt=dtype):
            mod.conv.weight = raw[f"{pfx}.conv.weight"].astype(dt).transpose(0, 2, 1)
            if has_bias:
                mod.conv.bias = raw[f"{pfx}.conv.bias"].astype(dt)

        def _snake(mod: SnakeBetaMLX, pfx: str, dt=dtype):
            mod.log_alpha = raw[f"{pfx}.log_alpha"].astype(dt)
            mod.log_beta = raw[f"{pfx}.log_beta"].astype(dt)
            mod.precompute()

        def _rb(mod: CausalSnakeResBlockMLX, pfx: str):
            for i in range(len(mod.dilations)):
                _snake(mod.acts1[i], f"{pfx}.acts1.{i}")
                _conv(mod.convs1[i], f"{pfx}.convs1.{i}")
                _snake(mod.acts2[i], f"{pfx}.acts2.{i}")
                _conv(mod.convs2[i], f"{pfx}.convs2.{i}")

        _conv(m.conv_pre, "conv_pre")
        for bi, pb in enumerate(m.pre_blocks):
            _rb(pb, f"pre_blocks.{bi}")
        for ui, (up, mrf) in enumerate(zip(m.ups, m.mrf_blocks)):
            # PyTorch ConvTranspose1d [in_ch, out_ch, k] -> MLX [out_ch, k, in_ch]
            up.conv_t.weight = raw[f"ups.{ui}.conv_t.weight"].astype(dtype).transpose(1, 2, 0)
            up.bias = raw[f"ups.{ui}.bias"].astype(dtype)
            for ri, rb in enumerate(mrf):
                _rb(rb, f"mrf_blocks.{ui}.{ri}")
        _snake(m.act_post, "act_post", dt=mx.float32)
        _conv(m.conv_post, "conv_post", has_bias=False, dt=mx.float32)
        mx.eval(m.parameters())
        return m

    def init_stream_state(self) -> dict[str, Any]:
        return {
            "conv_pre": {"buf": None, "started": False},
            "pre_blocks": [b.init_state() for b in self.pre_blocks],
            "up_tails": [None for _ in self.ups],
            "mrf_states": [[b.init_state() for b in mrf] for mrf in self.mrf_blocks],
            "conv_post": {"buf": None, "started": False},
        }

    def _run_stages(self, x: mx.array, st: dict[str, Any]) -> np.ndarray:
        if x.shape[1] == 0:
            return np.zeros((0,), dtype=np.float32)
        for pb, pbs in zip(self.pre_blocks, st["pre_blocks"]):
            x = pb.stream_step(x, pbs)
        for i, (up, mrf) in enumerate(zip(self.ups, self.mrf_blocks)):
            x, st["up_tails"][i] = up.stream_step(x, st["up_tails"][i])
            acc = None
            for rb, rbs in zip(mrf, st["mrf_states"][i]):
                r = rb.stream_step(x, rbs)
                acc = r if acc is None else (acc + r)
            x = acc * mx.array(1.0 / len(mrf), dtype=x.dtype)
        y = mx.tanh(self.conv_post.stream_step(self.act_post(x.astype(mx.float32)), st["conv_post"]))
        mx.eval(y)
        return np.array(y[0, :, 0], dtype=np.float32)

    def stream_step(self, lat_patch: mx.array, st: dict[str, Any]) -> np.ndarray:
        x = self.conv_pre.stream_step(lat_patch.astype(self.dtype), st["conv_pre"])
        return self._run_stages(x, st)

    def flush(self, st: dict[str, Any]) -> np.ndarray:
        empty = mx.zeros((1, 0, int(self.cfg["latent_dim"])), dtype=self.dtype)
        x = self.conv_pre.flush_step(empty, st["conv_pre"])
        return self._run_stages(x, st)


class SafeSnakeBetaMLX(nn.Module):
    def __init__(self, channels: int):
        super().__init__()
        self.log_alpha = mx.zeros((channels,))
        self.log_beta = mx.zeros((channels,))
        self._alpha: mx.array | None = None
        self._inv_beta: mx.array | None = None

    def precompute(self) -> None:
        self._alpha = mx.exp(mx.clip(self.log_alpha, -3.0, 2.5))
        self._inv_beta = mx.exp(-mx.clip(self.log_beta, -2.0, 3.0))

    def __call__(self, x: mx.array) -> mx.array:
        a = self._alpha if self._alpha is not None else mx.exp(mx.clip(self.log_alpha, -3.0, 2.5))
        inv_b = self._inv_beta if self._inv_beta is not None else mx.exp(-mx.clip(self.log_beta, -2.0, 3.0))
        a = a.astype(x.dtype)
        inv_b = inv_b.astype(x.dtype)
        s = mx.sin(a * x)
        return x + inv_b * (s * s)


class CausalConv1dPostMLX(nn.Module):
    """Strictly causal stride-1 or strided Conv1d matching `vocos_postnet_48k.CausalConv1d`."""

    def __init__(self, in_ch: int, out_ch: int, kernel_size: int, stride: int = 1, dilation: int = 1):
        super().__init__()
        self.in_ch = int(in_ch)
        self.out_ch = int(out_ch)
        self.kernel_size = int(kernel_size)
        self.stride = int(stride)
        self.dilation = int(dilation)
        self.left_pad = (self.kernel_size - 1) * self.dilation if self.stride == 1 else (self.kernel_size - self.stride)
        self.conv = nn.Conv1d(in_ch, out_ch, kernel_size=kernel_size, stride=stride, padding=0, dilation=dilation, bias=True)

    def stream_step(self, x: mx.array, buf: mx.array | None) -> tuple[mx.array, mx.array | None]:
        if self.left_pad == 0:
            return self.conv(x), None
        if buf is None:
            buf = mx.zeros((x.shape[0], self.left_pad, self.in_ch), dtype=x.dtype)
        cat = mx.concatenate([buf, x], axis=1)
        out = self.conv(cat)
        return out, cat[:, -self.left_pad :, :]


class CausalWaveResBlockMLX(nn.Module):
    def __init__(self, channels: int, kernel_size: int = 7, dilation: int = 1):
        super().__init__()
        self.act1 = SafeSnakeBetaMLX(channels)
        self.conv1 = CausalConv1dPostMLX(channels, channels, kernel_size=kernel_size, stride=1, dilation=dilation)
        self.act2 = SafeSnakeBetaMLX(channels)
        self.conv2 = nn.Conv1d(channels, channels, kernel_size=1, stride=1, padding=0, bias=True)
        self.gamma = mx.full((1, 1, channels), 0.1)

    def stream_step(self, x: mx.array, buf: mx.array | None) -> tuple[mx.array, mx.array | None]:
        h, new_buf = self.conv1.stream_step(self.act1(x), buf)
        h = self.conv2(self.act2(h))
        return x + self.gamma.astype(x.dtype) * h, new_buf


class SubpixelCausalUp1dMLX(nn.Module):
    def __init__(self, in_ch: int, out_ch: int, factor: int = 4, kernel_size: int = 3):
        super().__init__()
        self.out_ch = int(out_ch)
        self.factor = int(factor)
        self.conv = CausalConv1dPostMLX(in_ch, out_ch * factor, kernel_size=kernel_size, stride=1, dilation=1)

    def stream_step(self, x: mx.array, buf: mx.array | None) -> tuple[mx.array, mx.array | None]:
        y, new_buf = self.conv.stream_step(x, buf)
        B, T, _ = y.shape
        return y.reshape(B, T * self.factor, self.out_ch), new_buf


class CausalWaveUNetPostNetMLX(nn.Module):
    """Streaming MLX mirror of `vocos_postnet_48k.CausalWaveUNetPostNet` (~1.9 ms/patch FP16)."""

    def __init__(self, cfg: dict[str, Any], dtype: mx.Dtype = mx.float16):
        super().__init__()
        self.cfg = cfg
        self.dtype = dtype
        c0, c1, c2, c3 = [int(x) for x in cfg["channels"]]
        s1, s2, s3 = [int(x) for x in cfg["strides"]]
        k = int(cfg["kernel_size"])
        self.total_stride = s1 * s2 * s3
        self.lookahead = int(cfg.get("lookahead_samples", 0))
        self.input_gain = float(cfg.get("input_gain", 1.0))
        self.residual_scale = float(cfg["residual_scale"])

        self.in_conv = CausalConv1dPostMLX(1, c0, kernel_size=k)
        self.enc0 = CausalWaveResBlockMLX(c0, kernel_size=k, dilation=1)
        self.down1 = CausalConv1dPostMLX(c0, c1, kernel_size=2 * s1, stride=s1)
        self.enc1 = CausalWaveResBlockMLX(c1, kernel_size=k, dilation=1)
        self.down2 = CausalConv1dPostMLX(c1, c2, kernel_size=2 * s2, stride=s2)
        self.enc2 = [CausalWaveResBlockMLX(c2, kernel_size=k, dilation=1), CausalWaveResBlockMLX(c2, kernel_size=k, dilation=3)]
        self.down3 = CausalConv1dPostMLX(c2, c3, kernel_size=2 * s3, stride=s3)
        self.bottleneck = [CausalWaveResBlockMLX(c3, kernel_size=k, dilation=int(d)) for d in cfg["bottleneck_dilations"]]

        self.up3 = SubpixelCausalUp1dMLX(c3, c2, factor=s3, kernel_size=3)
        self.dec2 = [CausalWaveResBlockMLX(c2, kernel_size=k, dilation=1), CausalWaveResBlockMLX(c2, kernel_size=k, dilation=2)]
        self.up2 = SubpixelCausalUp1dMLX(c2, c1, factor=s2, kernel_size=3)
        self.dec1 = CausalWaveResBlockMLX(c1, kernel_size=k, dilation=1)
        self.up1 = SubpixelCausalUp1dMLX(c1, c0, factor=s1, kernel_size=3)
        self.dec0 = CausalWaveResBlockMLX(c0, kernel_size=k, dilation=1)
        self.out_act = SafeSnakeBetaMLX(c0)
        self.out_conv = CausalConv1dPostMLX(c0, 1, kernel_size=k)

    @classmethod
    def from_pretrained(cls, model_dir: str | Path, dtype: mx.Dtype = mx.float16) -> "CausalWaveUNetPostNetMLX":
        d = Path(model_dir)
        cfg = json.loads((d / "postnet_48k_config.json").read_text(encoding="utf-8"))
        m = cls(cfg, dtype=dtype)
        raw = mx.load(str(d / "postnet_48k.safetensors"))

        def _c(mod: CausalConv1dPostMLX, pfx: str):
            mod.conv.weight = raw[f"{pfx}.conv.weight"].astype(dtype).transpose(0, 2, 1)
            mod.conv.bias = raw[f"{pfx}.conv.bias"].astype(dtype)

        def _sb(mod: SafeSnakeBetaMLX, pfx: str):
            mod.log_alpha = raw[f"{pfx}.log_alpha"].astype(mx.float32)
            mod.log_beta = raw[f"{pfx}.log_beta"].astype(mx.float32)
            mod.precompute()

        def _rb(mod: CausalWaveResBlockMLX, pfx: str):
            _sb(mod.act1, f"{pfx}.act1")
            _c(mod.conv1, f"{pfx}.conv1")
            _sb(mod.act2, f"{pfx}.act2")
            mod.conv2.weight = raw[f"{pfx}.conv2.weight"].astype(dtype).transpose(0, 2, 1)
            mod.conv2.bias = raw[f"{pfx}.conv2.bias"].astype(dtype)
            mod.gamma = raw[f"{pfx}.gamma"].astype(dtype).transpose(0, 2, 1)  # [1, C, 1] -> [1, 1, C]

        _c(m.in_conv, "in_conv")
        _rb(m.enc0, "enc0")
        _c(m.down1, "down1")
        _rb(m.enc1, "enc1")
        _c(m.down2, "down2")
        for i, blk in enumerate(m.enc2):
            _rb(blk, f"enc2.{i}")
        _c(m.down3, "down3")
        for i, blk in enumerate(m.bottleneck):
            _rb(blk, f"bottleneck.{i}")
        _c(m.up3.conv, "up3.conv")
        for i, blk in enumerate(m.dec2):
            _rb(blk, f"dec2.{i}")
        _c(m.up2.conv, "up2.conv")
        _rb(m.dec1, "dec1")
        _c(m.up1.conv, "up1.conv")
        _rb(m.dec0, "dec0")
        _sb(m.out_act, "out_act")
        _c(m.out_conv, "out_conv")
        mx.eval(m.parameters())
        return m

    def _stream_core(self, x: mx.array, bufs: dict[str, mx.array | None]) -> mx.array:
        x_in = x * mx.array(self.input_gain, dtype=x.dtype) if self.input_gain != 1.0 else x
        h0, bufs["in_conv"] = self.in_conv.stream_step(x_in, bufs.get("in_conv"))
        h0, bufs["enc0"] = self.enc0.stream_step(h0, bufs.get("enc0"))
        h1, bufs["down1"] = self.down1.stream_step(h0, bufs.get("down1"))
        h1, bufs["enc1"] = self.enc1.stream_step(h1, bufs.get("enc1"))
        h2, bufs["down2"] = self.down2.stream_step(h1, bufs.get("down2"))
        for i, blk in enumerate(self.enc2):
            h2, bufs[f"enc2_{i}"] = blk.stream_step(h2, bufs.get(f"enc2_{i}"))
        h3, bufs["down3"] = self.down3.stream_step(h2, bufs.get("down3"))
        for i, blk in enumerate(self.bottleneck):
            h3, bufs[f"bot_{i}"] = blk.stream_step(h3, bufs.get(f"bot_{i}"))

        u3, bufs["up3"] = self.up3.stream_step(h3, bufs.get("up3"))
        d2 = u3 + h2
        for i, blk in enumerate(self.dec2):
            d2, bufs[f"dec2_{i}"] = blk.stream_step(d2, bufs.get(f"dec2_{i}"))
        u2, bufs["up2"] = self.up2.stream_step(d2, bufs.get("up2"))
        d1, bufs["dec1"] = self.dec1.stream_step(u2 + h1, bufs.get("dec1"))
        u1, bufs["up1"] = self.up1.stream_step(d1, bufs.get("up1"))
        d0, bufs["dec0"] = self.dec0.stream_step(u1 + h0, bufs.get("dec0"))
        raw, bufs["out_conv"] = self.out_conv.stream_step(self.out_act(d0), bufs.get("out_conv"))
        return mx.array(self.residual_scale, dtype=raw.dtype) * mx.tanh(raw)

    def init_stream_state(self) -> dict[str, Any]:
        return {"bufs": {}, "pending_in": np.zeros((0,), dtype=np.float32), "skip_buf": np.zeros((0,), dtype=np.float32), "dropped": 0}

    def stream_step_np(self, chunk: np.ndarray, st: dict[str, Any]) -> np.ndarray:
        if len(chunk) == 0:
            return chunk
        st["pending_in"] = np.concatenate([st["pending_in"], chunk]) if len(st["pending_in"]) > 0 else chunk.copy()
        st["skip_buf"] = np.concatenate([st["skip_buf"], chunk]) if len(st["skip_buf"]) > 0 else chunk.copy()
        n_avail = len(st["pending_in"])
        n_run = (n_avail // self.total_stride) * self.total_stride
        if n_run == 0:
            return np.zeros((0,), dtype=np.float32)

        x_run_np = st["pending_in"][:n_run]
        st["pending_in"] = st["pending_in"][n_run:].copy()
        x_mx = mx.array(x_run_np.reshape(1, n_run, 1), dtype=self.dtype)
        d_mx = self._stream_core(x_mx, st["bufs"])
        mx.eval(d_mx)
        d_run = np.array(d_mx[0, :, 0], dtype=np.float32)

        need_drop = self.lookahead - st["dropped"]
        if need_drop > 0:
            if need_drop >= len(d_run):
                st["dropped"] += len(d_run)
                return np.zeros((0,), dtype=np.float32)
            d_valid = d_run[need_drop:]
            st["dropped"] = self.lookahead
        else:
            d_valid = d_run

        m = len(d_valid)
        y_skip = st["skip_buf"][:m]
        st["skip_buf"] = st["skip_buf"][m:].copy()
        return (y_skip + d_valid).astype(np.float32)

    def flush_np(self, tail_chunk: np.ndarray, st: dict[str, Any]) -> np.ndarray:
        if len(tail_chunk) > 0:
            st["pending_in"] = np.concatenate([st["pending_in"], tail_chunk]) if len(st["pending_in"]) > 0 else tail_chunk.copy()
            st["skip_buf"] = np.concatenate([st["skip_buf"], tail_chunk]) if len(st["skip_buf"]) > 0 else tail_chunk.copy()
        rem_out = len(st["skip_buf"])
        if rem_out == 0:
            return np.zeros((0,), dtype=np.float32)
        parts = [st["pending_in"]] if len(st["pending_in"]) > 0 else []
        if self.lookahead > 0:
            parts.append(np.zeros((self.lookahead,), dtype=np.float32))
        x_final = np.concatenate(parts) if len(parts) > 1 else parts[0]
        rem_pad = (-len(x_final)) % self.total_stride
        if rem_pad > 0:
            x_final = np.concatenate([x_final, np.zeros((rem_pad,), dtype=np.float32)])
        x_mx = mx.array(x_final.reshape(1, len(x_final), 1), dtype=self.dtype)
        d_mx = self._stream_core(x_mx, st["bufs"])
        mx.eval(d_mx)
        d_run = np.array(d_mx[0, :, 0], dtype=np.float32)
        need_drop = self.lookahead - st["dropped"]
        d_valid = d_run[need_drop : need_drop + rem_out] if need_drop > 0 else d_run[:rem_out]
        out = (st["skip_buf"] + d_valid).astype(np.float32)
        st["pending_in"] = np.zeros((0,), dtype=np.float32)
        st["skip_buf"] = np.zeros((0,), dtype=np.float32)
        st["dropped"] = self.lookahead
        return out


class Vocos48kV5PostNetMLX(nn.Module):
    """Drop-in MLX streaming Vocos48kV4-TGR + CausalWaveUNetPostNet bundle."""

    def __init__(self, vocos: Vocos48kV3MLX, postnet: CausalWaveUNetPostNetMLX):
        super().__init__()
        self.vocos = vocos
        self.postnet = postnet

    @classmethod
    def from_pretrained(cls, vocoder_dir: str | Path, dtype: mx.Dtype = mx.float16) -> "Vocos48kV5PostNetMLX":
        vdir = Path(vocoder_dir)
        vocos = Vocos48kV3MLX.from_pretrained(vdir)
        postnet = CausalWaveUNetPostNetMLX.from_pretrained(vdir, dtype=dtype)
        return cls(vocos=vocos, postnet=postnet)

    def init_stream_state(self) -> dict[str, Any]:
        return {"vocos": self.vocos.init_stream_state(), "postnet": self.postnet.init_stream_state()}

    def stream_step(self, lat_patch: mx.array, st: dict[str, Any]) -> np.ndarray:
        w = self.vocos.stream_step(lat_patch, st["vocos"])
        return self.postnet.stream_step_np(w, st["postnet"])

    def flush(self, st: dict[str, Any]) -> np.ndarray:
        w = self.vocos.flush(st["vocos"])
        return self.postnet.flush_np(w, st["postnet"])


class LogSnakeBetaMLX(nn.Module):
    """Exact MLX mirror of `split_bigvgan_48k.SafeLogSnakeBeta`."""

    def __init__(self, channels: int):
        super().__init__()
        self.alpha = mx.zeros((channels,))
        self.beta = mx.zeros((channels,))
        self._a: mx.array | None = None
        self._inv_b: mx.array | None = None

    def precompute(self) -> None:
        self._a = mx.exp(mx.clip(self.alpha, -4.0, 4.0))
        self._inv_b = mx.exp(-mx.clip(self.beta, -4.0, 4.0))

    def __call__(self, x: mx.array) -> mx.array:
        a = (self._a if self._a is not None else mx.exp(mx.clip(self.alpha, -4.0, 4.0))).astype(x.dtype)
        inv_b = (self._inv_b if self._inv_b is not None else mx.exp(-mx.clip(self.beta, -4.0, 4.0))).astype(x.dtype)
        s = mx.sin(a * x)
        return x + inv_b * (s * s)


class CausalConvTranspose1dExactMLX(nn.Module):
    """Bit-exact streaming mirror of `split_bigvgan_48k.CausalConvTranspose1d` (no bias double-counting)."""

    def __init__(self, in_ch: int, out_ch: int, kernel_size: int, stride: int, bias: bool = True):
        super().__init__()
        self.stride = int(stride)
        self.weight = mx.zeros((out_ch, kernel_size, in_ch))
        self.bias = mx.zeros((out_ch,)) if bias else None

    def stream_step(self, x: mx.array, tail: mx.array | None) -> tuple[mx.array, mx.array]:
        y = mx.conv_transpose1d(x, self.weight, stride=self.stride, padding=0)
        if tail is not None:
            head = y[:, : self.stride, :] + tail
            y = mx.concatenate([head, y[:, self.stride :, :]], axis=1)
        new_tail = y[:, -self.stride :, :]
        out = y[:, : -self.stride, :]
        if self.bias is not None:
            out = out + self.bias
        return out, new_tail


class AMPBlock1FastMLX(nn.Module):
    def __init__(self, channels: int, kernel_size: int = 3, dilations: tuple[int, ...] = (1, 3, 5)):
        super().__init__()
        self.dilations = tuple(int(d) for d in dilations)
        self.acts1 = [LogSnakeBetaMLX(channels) for _ in self.dilations]
        self.convs1 = [CausalConv1dPostMLX(channels, channels, kernel_size=kernel_size, stride=1, dilation=d) for d in self.dilations]
        self.acts2 = [LogSnakeBetaMLX(channels) for _ in self.dilations]
        self.convs2 = [CausalConv1dPostMLX(channels, channels, kernel_size=kernel_size, stride=1, dilation=1) for _ in self.dilations]

    def stream_step(self, x: mx.array, bufs: list[tuple[mx.array | None, mx.array | None]]) -> tuple[mx.array, list[tuple[mx.array | None, mx.array | None]]]:
        new_bufs = []
        for (a1, c1, a2, c2), (b1, b2) in zip(zip(self.acts1, self.convs1, self.acts2, self.convs2), bufs):
            xt, nb1 = c1.stream_step(a1(x), b1)
            xt, nb2 = c2.stream_step(a2(xt), b2)
            x = x + xt
            new_bufs.append((nb1, nb2))
        return x, new_bufs


class SplitBigVGAN48kMLX(nn.Module):
    """Streaming Pure-MLX mirror of `split_bigvgan_48k.SplitBigVGAN48k` (21.7M params, ~6.3 ms/patch FP16)."""

    def __init__(self, cfg: dict[str, Any], dtype: mx.Dtype = mx.float16):
        super().__init__()
        self.cfg = cfg
        self.dtype = dtype
        ld = int(cfg["latent_dim"])
        mh = int(cfg["mi_hidden"])
        ml = int(cfg["mi_layers"])
        d0, d1, d2 = [int(x) for x in cfg["stem_dims"]]
        rks = tuple(int(k) for k in cfg["res_kernels"])
        self.rks = rks

        # 1. PreNet25Hz (exact pretrained AudioVAE post_proj + 4-layer SLSTM)
        self.post_proj = nn.Linear(ld, ld, bias=True)
        self.fc_in = nn.Linear(ld, mh, bias=True)
        self.lstms = [nn.LSTM(mh, mh) for _ in range(ml)]
        self.fc_out = nn.Linear(mh, ld, bias=True)

        # 2. FastStem6k (25 Hz -> 250 Hz -> 1500 Hz -> 6000 Hz)
        self.conv_pre = CausalConv1dPostMLX(ld, d0, kernel_size=5)
        self.pre_blocks = [AMPBlock1FastMLX(d0, kernel_size=5, dilations=(1, 2)) for _ in range(2)]
        self.up0 = SubpixelCausalUp1dMLX(d0, d1, factor=10, kernel_size=3)
        self.blk0 = AMPBlock1FastMLX(d1, kernel_size=5, dilations=(1, 3))
        self.up1 = SubpixelCausalUp1dMLX(d1, d2, factor=6, kernel_size=3)
        self.blk1 = AMPBlock1FastMLX(d2, kernel_size=7, dilations=(1, 3))
        self.up2 = SubpixelCausalUp1dMLX(d2, 192, factor=4, kernel_size=3)
        self.blk2 = AMPBlock1FastMLX(192, kernel_size=7, dilations=(1, 3))
        self.proj_6k = nn.Linear(192, 192, bias=True)

        # 3. TailStage345 (exact pretrained BigVGAN Stage 3..5 + conv_post)
        specs = [(192, 96, 4, 2), (96, 48, 4, 2), (48, 24, 4, 2)]
        self.ups = [CausalConvTranspose1dExactMLX(ci, co, kernel_size=k, stride=s, bias=True) for ci, co, k, s in specs]
        self.mrfs = [[AMPBlock1FastMLX(co, kernel_size=rk, dilations=(1, 3, 5)) for rk in rks] for _, co, _, _ in specs]
        self.act_post = LogSnakeBetaMLX(24)
        self.conv_post_w = mx.zeros((1, 7, 24))

    @classmethod
    def from_pretrained(cls, vocoder_dir: str | Path, dtype: mx.Dtype = mx.float16) -> "SplitBigVGAN48kMLX":
        vdir = Path(vocoder_dir)
        cfg = json.loads((vdir / "split_bigvgan_48k_config.json").read_text(encoding="utf-8"))
        m = cls(cfg, dtype=dtype)
        raw = mx.load(str(vdir / "split_bigvgan_48k.safetensors"))

        def _c(mod: CausalConv1dPostMLX, pfx: str):
            mod.conv.weight = raw[f"{pfx}.conv.weight"].astype(dtype).transpose(0, 2, 1)
            mod.conv.bias = raw[f"{pfx}.conv.bias"].astype(dtype)

        def _sb(mod: LogSnakeBetaMLX, pfx: str):
            mod.alpha = raw[f"{pfx}.alpha"].astype(mx.float32)
            mod.beta = raw[f"{pfx}.beta"].astype(mx.float32)
            mod.precompute()

        def _amp(mod: AMPBlock1FastMLX, pfx: str):
            for i in range(len(mod.dilations)):
                _sb(mod.acts1[i], f"{pfx}.acts1.{i}")
                _c(mod.convs1[i], f"{pfx}.convs1.{i}")
                _sb(mod.acts2[i], f"{pfx}.acts2.{i}")
                _c(mod.convs2[i], f"{pfx}.convs2.{i}")

        # PreNet25Hz (kept in FP32 for LSTM numeric stability; < 0.3 ms/patch at T=4!)
        m.post_proj.weight = raw["prenet.post_proj.weight"].squeeze(-1).astype(mx.float32)
        m.post_proj.bias = raw["prenet.post_proj.bias"].astype(mx.float32)
        m.fc_in.weight = raw["prenet.fc_in.weight"].astype(mx.float32)
        m.fc_in.bias = raw["prenet.fc_in.bias"].astype(mx.float32)
        for li, lstm in enumerate(m.lstms):
            lstm.Wx = raw[f"prenet.lstm.weight_ih_l{li}"].astype(mx.float32)
            lstm.Wh = raw[f"prenet.lstm.weight_hh_l{li}"].astype(mx.float32)
            lstm.bias = (raw[f"prenet.lstm.bias_ih_l{li}"] + raw[f"prenet.lstm.bias_hh_l{li}"]).astype(mx.float32)
        m.fc_out.weight = raw["prenet.fc_out.weight"].astype(mx.float32)
        m.fc_out.bias = raw["prenet.fc_out.bias"].astype(mx.float32)

        # FastStem6k
        _c(m.conv_pre, "stem.conv_pre")
        for i, blk in enumerate(m.pre_blocks):
            _amp(blk, f"stem.pre_blocks.{i}")
        _c(m.up0.conv, "stem.up0.conv")
        _amp(m.blk0, "stem.blk0")
        _c(m.up1.conv, "stem.up1.conv")
        _amp(m.blk1, "stem.blk1")
        _c(m.up2.conv, "stem.up2.conv")
        _amp(m.blk2, "stem.blk2")
        m.proj_6k.weight = raw["stem.proj_6k.weight"].squeeze(-1).astype(dtype)
        m.proj_6k.bias = raw["stem.proj_6k.bias"].astype(dtype)

        # TailStage345
        for si, up in enumerate(m.ups):
            up.weight = raw[f"tail.ups.{si}.deconv.weight"].astype(dtype).transpose(1, 2, 0)
            up.bias = raw[f"tail.ups.{si}.deconv.bias"].astype(dtype)
            for ri, rb in enumerate(m.mrfs[si]):
                _amp(rb, f"tail.mrfs.{si}.{ri}")
        _sb(m.act_post, "tail.act_post")
        m.conv_post_w = raw["tail.conv_post.conv.weight"].astype(dtype).transpose(0, 2, 1)
        mx.eval(m.parameters())
        m._compiled_step = mx.compile(m._step_compiled_impl)
        return m

    def _step_compiled_impl(self, x: mx.array, bufs: list[mx.array]) -> tuple[mx.array, list[mx.array]]:
        """Pure-functional compiled stem+tail streaming step (zero Python None branches!)."""
        idx = 0
        out_bufs: list[mx.array] = []

        def _conv(mod: CausalConv1dPostMLX, h: mx.array) -> mx.array:
            nonlocal idx
            b = bufs[idx]; idx += 1
            cat = mx.concatenate([b, h], axis=1)
            out_bufs.append(cat[:, -mod.left_pad :, :])
            return mod.conv(cat)

        def _amp(mod: AMPBlock1FastMLX, h: mx.array) -> mx.array:
            for a1, c1, a2, c2 in zip(mod.acts1, mod.convs1, mod.acts2, mod.convs2):
                xt = _conv(c1, a1(h))
                xt = _conv(c2, a2(xt))
                h = h + xt
            return h

        def _up_sp(mod: SubpixelCausalUp1dMLX, h: mx.array) -> mx.array:
            y = _conv(mod.conv, h)
            return y.reshape(y.shape[0], y.shape[1] * mod.factor, mod.out_ch)

        x = _conv(self.conv_pre, x)
        for blk in self.pre_blocks:
            x = _amp(blk, x)
        x = _amp(self.blk0, _up_sp(self.up0, x))
        x = _amp(self.blk1, _up_sp(self.up1, x))
        x = _amp(self.blk2, _up_sp(self.up2, x))
        x = self.proj_6k(x)

        inv_k = mx.array(1.0 / float(len(self.rks)), dtype=x.dtype)
        for up, mrf in zip(self.ups, self.mrfs):
            tail = bufs[idx]; idx += 1
            y = mx.conv_transpose1d(x, up.weight, stride=up.stride, padding=0)
            y = mx.concatenate([y[:, : up.stride, :] + tail, y[:, up.stride :, :]], axis=1)
            out_bufs.append(y[:, -up.stride :, :])
            x = y[:, : -up.stride, :] + up.bias
            acc = _amp(mrf[0], x)
            for rb in mrf[1:]:
                acc = acc + _amp(rb, x)
            x = acc * inv_k

        h_post = self.act_post(x)
        b_post = bufs[idx]; idx += 1
        cat_p = mx.concatenate([b_post, h_post], axis=1)
        out_bufs.append(cat_p[:, -6:, :])
        y_out = mx.clip(mx.conv1d(cat_p, self.conv_post_w, stride=1, padding=0), -1.0, 1.0)
        return y_out, out_bufs

    def init_stream_state(self) -> dict[str, Any]:
        dt = self.dtype
        bufs: list[mx.array] = []

        def _add_conv(mod: CausalConv1dPostMLX):
            bufs.append(mx.zeros((1, mod.left_pad, mod.in_ch), dtype=dt))

        def _add_amp(mod: AMPBlock1FastMLX):
            for c1, c2 in zip(mod.convs1, mod.convs2):
                _add_conv(c1); _add_conv(c2)

        _add_conv(self.conv_pre)
        for blk in self.pre_blocks:
            _add_amp(blk)
        _add_conv(self.up0.conv); _add_amp(self.blk0)
        _add_conv(self.up1.conv); _add_amp(self.blk1)
        _add_conv(self.up2.conv); _add_amp(self.blk2)
        for up, mrf in zip(self.ups, self.mrfs):
            bufs.append(mx.zeros((1, up.stride, up.weight.shape[0]), dtype=dt))
            for rb in mrf:
                _add_amp(rb)
        bufs.append(mx.zeros((1, 6, 24), dtype=dt))
        mx.eval(bufs)
        return {
            "lstms": [(None, None) for _ in self.lstms],
            "bufs": bufs,
        }

    def stream_step(self, lat_patch: mx.array, st: dict[str, Any]) -> np.ndarray:
        # 1. PreNet25Hz (FP32, T=4 -> <0.3 ms)
        h0 = self.fc_in(self.post_proj(lat_patch.astype(mx.float32)))
        h = h0
        for li, lstm in enumerate(self.lstms):
            hs, cs = st["lstms"][li]
            h_out, c_all = lstm(h, hidden=hs, cell=cs)
            st["lstms"][li] = (h_out[:, -1, :], c_all[:, -1, :])
            h = h_out
        x = self.fc_out(h + h0).astype(self.dtype)

        # 2. Compiled Stem + Tail (1 fused Metal graph!)
        y, new_bufs = self._compiled_step(x, st["bufs"])
        st["bufs"] = new_bufs
        mx.eval(y, *new_bufs)
        return np.array(y[0, :, 0], dtype=np.float32)

    def flush(self, st: dict[str, Any]) -> np.ndarray:
        return np.zeros((0,), dtype=np.float32)


def load_vocoder_mlx(vocoder_dir: str | Path, dtype: mx.Dtype = mx.float16) -> Vocos48kV3MLX | Vocos48kV5PostNetMLX | SplitBigVGAN48kMLX | ISTFTNet48kMLX | BigVGANMini48kMLX:
    vdir = Path(vocoder_dir)
    if (vdir / "split_bigvgan_48k.safetensors").is_file():
        return SplitBigVGAN48kMLX.from_pretrained(vdir, dtype=dtype)
    if (vdir / "bigvgan_mini.safetensors").is_file():
        return BigVGANMini48kMLX.from_pretrained(vdir, dtype=dtype)
    if (vdir / "istftnet_48k.safetensors").is_file():
        return ISTFTNet48kMLX.from_pretrained(vdir, dtype=dtype)
    if (vdir / "postnet_48k.safetensors").is_file():
        return Vocos48kV5PostNetMLX.from_pretrained(vdir, dtype=dtype)
    return Vocos48kV3MLX.from_pretrained(vdir)


# ---------------------------------------------------------------------------
# 5. Full Pure-MLX DotsTTS Model + Quantizer + Streaming Generator
# ---------------------------------------------------------------------------


class DotsTtsMLX(nn.Module):
    def __init__(
        self,
        config: dict[str, Any],
        llm_config: dict[str, Any],
        dtype: mx.Dtype = mx.float16,
        has_duration_embedder: bool | None = None,
    ):
        super().__init__()
        self.config = config
        self.llm_config = llm_config
        self.dtype = dtype
        self.latent_dim = int(config["latent_dim"])
        self.patch_size = int(config["patch_size"])
        self.llm_dim = int(llm_config["hidden_size"])
        self.fm_dim = int(config["DiT"]["hidden_size"])
        if has_duration_embedder is None:
            has_duration_embedder = bool((config.get("meanflow") or {}).get("enabled", False))

        self.patch_encoder = PatchEncoderMLX(config["PatchEncoder"], self.latent_dim, self.llm_dim, self.patch_size)
        self.llm = Qwen2BackboneMLX(llm_config)
        self.dit = MeanFlowDiTMLX(config["DiT"], out_dim=self.latent_dim, has_duration_embedder=has_duration_embedder)

        # Small sensitive projections (kept unquantized!)
        self.hidden_proj = nn.Linear(self.llm_dim, self.fm_dim, bias=True)
        self.latent_proj = nn.Linear(self.latent_dim, self.fm_dim, bias=True)
        self.coordinate_proj = nn.Linear(self.latent_dim, self.fm_dim, bias=True)
        self.xvec_fc = nn.Linear(int(config["campplus_embedding_size"]), self.fm_dim, bias=True)
        self.xvec_ln = nn.LayerNorm(self.fm_dim, eps=1e-5)
        self.eos_fc1 = nn.Linear(self.llm_dim, self.llm_dim, bias=True)
        self.eos_fc2 = nn.Linear(self.llm_dim, 2, bias=True)

        self._anchor_dit_kv: OrderedDict[tuple[Any, ...], tuple[list[list[mx.array]], list[list[mx.array]]]] = OrderedDict()
        self._mask_cache: dict[int, mx.array] = {}
        self.latent_mean: mx.array | None = None
        self.latent_std: mx.array | None = None

    @classmethod
    def from_pretrained(
        cls,
        model_dir: str | Path,
        *,
        dtype: mx.Dtype = mx.float16,
        llm_bits: int | None = None,
        llm_group_size: int = 64,
        embed_bits: int | None = None,
        dit_bits: int | None = None,
        dit_group_size: int = 64,
        pe_bits: int | None = None,
        pe_group_size: int = 64,
        quant_mode: str = "affine",
    ) -> tuple["DotsTtsMLX", Any, dict[str, Any]]:
        mdir = Path(model_dir)
        cfg = json.loads((mdir / "config.json").read_text(encoding="utf-8"))
        llm_cfg = json.loads((mdir / "llm_config.json").read_text(encoding="utf-8"))
        tokenizer = AutoTokenizer.from_pretrained(str(mdir))

        t0 = time.perf_counter()
        raw = mx.load(str(mdir / "model.safetensors"))
        has_dur = "velocity_field_predictor.duration_embedder.mlp.0.weight" in raw
        m = cls(cfg, llm_cfg, dtype=dtype, has_duration_embedder=has_dur)

        def _lin(mod: nn.Linear, pfx: str, dt: mx.Dtype):
            mod.weight = raw[f"{pfx}.weight"].astype(dt)
            if f"{pfx}.bias" in raw:
                mod.bias = raw[f"{pfx}.bias"].astype(dt)

        def _rms(mod: nn.RMSNorm, pfx: str, dt: mx.Dtype):
            mod.weight = raw[f"{pfx}.weight"].astype(dt)

        # Load PatchEncoder
        m.patch_encoder.ds_proj.weight = raw["patch_encoder.ds_proj.weight"].astype(dtype).transpose(0, 2, 1)
        m.patch_encoder.ds_proj.bias = raw["patch_encoder.ds_proj.bias"].astype(dtype)
        _lin(m.patch_encoder.in_proj, "patch_encoder.in_proj", dtype)
        _lin(m.patch_encoder.out_proj, "patch_encoder.out_proj", dtype)
        for i, lay in enumerate(m.patch_encoder.layers):
            p = f"patch_encoder.encoder.layers.{i}"
            _rms(lay.attn_norm, f"{p}.attn_norm", dtype)
            _lin(lay.attn.q_proj, f"{p}.attn.q_proj", dtype)
            _lin(lay.attn.k_proj, f"{p}.attn.k_proj", dtype)
            _lin(lay.attn.v_proj, f"{p}.attn.v_proj", dtype)
            _lin(lay.attn.o_proj, f"{p}.attn.o_proj", dtype)
            _rms(lay.ffn_norm, f"{p}.ffn_norm", dtype)
            _lin(lay.ffn.fc1, f"{p}.ffn.fc1", dtype)
            _lin(lay.ffn.fc2, f"{p}.ffn.fc2", dtype)

        # Load 28L Qwen2.5 LLM
        m.llm.embed_tokens.weight = raw["llm.model.embed_tokens.weight"].astype(dtype)
        _rms(m.llm.norm, "llm.model.norm", dtype)
        for i, lay in enumerate(m.llm.layers):
            p = f"llm.model.layers.{i}"
            _rms(lay.input_layernorm, f"{p}.input_layernorm", dtype)
            _lin(lay.self_attn.q_proj, f"{p}.self_attn.q_proj", dtype)
            _lin(lay.self_attn.k_proj, f"{p}.self_attn.k_proj", dtype)
            _lin(lay.self_attn.v_proj, f"{p}.self_attn.v_proj", dtype)
            _lin(lay.self_attn.o_proj, f"{p}.self_attn.o_proj", dtype)
            _rms(lay.post_attention_layernorm, f"{p}.post_attention_layernorm", dtype)
            _lin(lay.mlp.gate_proj, f"{p}.mlp.gate_proj", dtype)
            _lin(lay.mlp.up_proj, f"{p}.mlp.up_proj", dtype)
            _lin(lay.mlp.down_proj, f"{p}.mlp.down_proj", dtype)

        # Load 18L CFG0 DiT (supports both MeanFlow and Flow-Matching checkpoints)
        _lin(m.dit.input_layer, "velocity_field_predictor.input_layer", dtype)
        _lin(m.dit.time_embedder.fc1, "velocity_field_predictor.time_embedder.mlp.0", dtype)
        _lin(m.dit.time_embedder.fc2, "velocity_field_predictor.time_embedder.mlp.2", dtype)
        if m.dit.duration_embedder is not None:
            _lin(m.dit.duration_embedder.fc1, "velocity_field_predictor.duration_embedder.mlp.0", dtype)
            _lin(m.dit.duration_embedder.fc2, "velocity_field_predictor.duration_embedder.mlp.2", dtype)
        for i, blk in enumerate(m.dit.blocks):
            p = f"velocity_field_predictor.blocks.{i}"
            _lin(blk.adaln, f"{p}.adaLN_modulation.1", dtype)
            blk.attn.qkv_proj.weight = mx.concatenate(
                [
                    raw[f"{p}.attn.q_proj.weight"].astype(dtype),
                    raw[f"{p}.attn.k_proj.weight"].astype(dtype),
                    raw[f"{p}.attn.v_proj.weight"].astype(dtype),
                ],
                axis=0,
            )
            _rms(blk.attn.q_norm, f"{p}.attn.q_norm", dtype)
            _rms(blk.attn.k_norm, f"{p}.attn.k_norm", dtype)
            _lin(blk.attn.o_proj, f"{p}.attn.o_proj", dtype)
            _lin(blk.ffn.fc1, f"{p}.ffn.fc1", dtype)
            _lin(blk.ffn.fc2, f"{p}.ffn.fc2", dtype)
        _lin(m.dit.final_adaln, "velocity_field_predictor.output_layer.adaLN_modulation.1", dtype)
        _lin(m.dit.final_linear, "velocity_field_predictor.output_layer.linear", dtype)

        # Small projections (keep in FP32 for exactness on EOS & latent mapping, cast inputs as needed)
        _lin(m.hidden_proj, "hidden_proj", dtype)
        _lin(m.latent_proj, "latent_proj", dtype)
        _lin(m.coordinate_proj, "coordinate_proj", dtype)
        _lin(m.xvec_fc, "xvec_proj.0", mx.float32)
        m.xvec_ln.weight = raw["xvec_proj.1.weight"].astype(mx.float32)
        m.xvec_ln.bias = raw["xvec_proj.1.bias"].astype(mx.float32)
        _lin(m.eos_fc1, "eos_proj.0", mx.float32)
        _lin(m.eos_fc2, "eos_proj.2", mx.float32)
        del raw

        # Apply selective MLX quantization cleanly per component!
        t_q0 = time.perf_counter()
        if llm_bits is not None:
            for lay in m.llm.layers:
                nn.quantize(lay, group_size=llm_group_size, bits=llm_bits, mode=quant_mode)
        if embed_bits is not None:
            nn.quantize(
                m.llm,
                group_size=llm_group_size,
                bits=embed_bits,
                mode=quant_mode,
                class_predicate=lambda p, mod: isinstance(mod, nn.Embedding),
            )
        if dit_bits is not None:
            for blk in m.dit.blocks:
                nn.quantize(
                    blk,
                    group_size=dit_group_size,
                    bits=dit_bits,
                    mode=quant_mode,
                    class_predicate=lambda p, mod: isinstance(mod, nn.Linear) and "adaln" not in p,
                )
        if pe_bits is not None:
            for lay in m.patch_encoder.layers:
                nn.quantize(lay, group_size=pe_group_size, bits=pe_bits, mode=quant_mode)

        mx.eval(m.parameters())
        t_done = time.perf_counter()

        # Measure exact in-memory model bytes
        from mlx.utils import tree_flatten
        nbytes = sum(v.nbytes for _, v in tree_flatten(m.parameters()))
        info = {
            "load_and_quant_s": round(t_done - t0, 2),
            "quant_only_s": round(t_done - t_q0, 2),
            "total_mb": round(nbytes / (1024 * 1024), 1),
            "llm_bits": llm_bits,
            "embed_bits": embed_bits,
            "dit_bits": dit_bits,
            "pe_bits": pe_bits,
            "quant_mode": quant_mode,
        }
        return m, tokenizer, info

    def load_anchor_cache(self, npz_path: str | Path) -> dict[str, Any]:
        d = np.load(str(npz_path), allow_pickle=False)
        self.latent_mean = mx.array(d["latent_mean"], dtype=mx.float32)
        self.latent_std = mx.array(d["latent_std"], dtype=mx.float32)
        return {
            "prompt_latents_sampled": mx.array(d["prompt_latents_sampled"], dtype=self.dtype),
            "prompt_patches_norm": mx.array(d["prompt_patches_norm"], dtype=self.dtype),
            "g_cond": mx.array(d["g_cond_1p5"], dtype=self.dtype),
            "prompt_text": str(d["prompt_text"].item()),
            "audio_span_token_ids": [int(x) for x in d["audio_span_token_ids"]],
            "cache_key": str(Path(npz_path).resolve()),
            "npz": d,
        }

    def denormalize(self, x: mx.array) -> mx.array:
        return x.astype(mx.float32) * self.latent_std + self.latent_mean

    def _decode_mask_for(self, valid_len: int) -> mx.array:
        m = self._mask_cache.get(valid_len)
        if m is not None:
            return m
        # 10 queries: [0..4] = prev_unit (causal within itself, sees all valid_len); [5..9] = current_unit (sees everything)
        total_k = valid_len + 10
        mask = np.ones((1, 1, 10, total_k), dtype=bool)
        for r in range(5):
            mask[0, 0, r, valid_len + r + 1 :] = False
        m = mx.array(mask)
        self._mask_cache[valid_len] = m
        return m

    def build_schedule(
        self,
        tokenizer,
        prompt_text: str,
        text: str,
        prompt_patches: int,
        max_gen_patches: int = 512,
        language: str | None = None,
    ) -> tuple[list[int], list[int]]:
        """Matches dots_tts build_generation_schedule(interleave=False, template=tts, language=language)."""
        pt = prompt_text.strip()
        if language:
            lang_tag = f"[{language.strip().upper()}]"
            if pt and not pt.startswith(lang_tag):
                pt = f"{lang_tag}{pt}"
        prefix_str = f"[文本]{pt}\n{text.strip()}[文本对应语音]<|audio_gen_start|>"
        prefix_ids = tokenizer.encode(prefix_str, add_special_tokens=False)
        span_id = tokenizer.convert_tokens_to_ids("<|audio_gen_span|>")
        end_id = tokenizer.convert_tokens_to_ids("<|audio_gen_end|>")
        # prompt_patches + 1 (regenerated tail) + max_gen_patches audio spans
        n_spans = max_gen_patches
        sched = prefix_ids + [span_id] * n_spans + [end_id]
        prompt_span_positions = list(range(len(prefix_ids), len(prefix_ids) + prompt_patches))
        return sched, prompt_span_positions

    def generate_latents_stream(
        self,
        *,
        tokenizer,
        anchor: dict[str, Any],
        text: str,
        language: str | None = None,
        num_steps: int = 5,
        time_shift: float = 0.4,
        ode_solver: str = "euler",
        noise_temp: float = 1.0,
        t_mid: float = 0.50,
        eps1_temp: float = 0.85,
        eos_threshold: float = 0.8,
        max_audio_patches: int = 512,
        use_anchor_dit_kv_cache: bool = True,
        seed: int = 42,
    ) -> Iterator[mx.array]:
        mx.random.seed(seed)
        prompt_latents = anchor["prompt_latents_sampled"]  # [1, 308, 128]
        prompt_patches = anchor["prompt_patches_norm"]  # [1, 77, 4, 128]
        g_cond = anchor["g_cond"]  # [1, 1024]
        P = int(prompt_patches.shape[1])

        sched_ids, prompt_span_pos = self.build_schedule(
            tokenizer, anchor["prompt_text"], text, prompt_patches=P, max_gen_patches=max_audio_patches, language=language
        )
        prefill_end = prompt_span_pos[-1] + 1  # right after last prompt audio span

        # 1. PatchEncoder prefill on anchor latents
        pe_emb, pe_state = self.patch_encoder.prefill(prompt_latents)  # [1, P, 1536]

        # 2. LLM prefill on [text tokens + prompt audio spans]
        prefill_ids = mx.array([sched_ids[:prefill_end]], dtype=mx.int32)
        inp_emb = self.llm.embed_tokens(prefill_ids)  # [1, prefill_end, 1536]
        # Replace prompt audio span slots with PatchEncoder embeddings
        first_span = prompt_span_pos[0]
        inp_emb = mx.concatenate([inp_emb[:, :first_span, :], pe_emb.astype(inp_emb.dtype)], axis=1)

        llm_cache = self.llm.allocate_kv_cache(max_len=len(sched_ids) + 16, dtype=self.dtype)
        llm_hids = self.llm(inp_emb, llm_cache)  # [1, prefill_end, 1536]
        last_hid = llm_hids[:, -1:, :]

        # 3. Assemble DiT prompt prefix [P units of (hidden(1) + latent(4)) + current_hidden(1)]
        # Unit i uses llm_hids[:, first_span + i - 1] and prompt_patches[:, i]
        h_for_units = self.hidden_proj(llm_hids[:, first_span - 1 : first_span - 1 + P, :])  # [1, P, 1024]
        l_for_units = self.latent_proj(prompt_patches)  # [1, P, 4, 1024]
        units = mx.concatenate([h_for_units[:, :, None, :], l_for_units], axis=2).reshape(1, P * 5, self.fm_dim)
        cur_hidden = self.hidden_proj(last_hid)  # [1, 1, 1024]

        # 4. Precompute DiT ODE mods & populate / reuse Anchor DiT KV cache!
        is_bsim = (ode_solver == "backward_sim")
        custom_times = [0.0, float(t_mid)] if is_bsim else None
        if is_bsim:
            num_steps = 2
        block_mods, final_mods, dts = self.dit.precompute_mods(
            g_cond, num_steps, self.dtype, time_shift=time_shift, custom_times=custom_times
        )
        dts_f = [float(dts[i].item()) for i in range(num_steps)]
        persistent_len = (P - 1) * 5  # 380 tokens
        prev_unit = units[:, persistent_len : P * 5, :]  # [1, 5, 1024]

        max_dit_tokens = (max_audio_patches + 8) * 5
        cache_ks = [
            [mx.zeros((1, self.dit.num_heads, max_dit_tokens, self.dit.head_dim), dtype=self.dtype) for _ in range(self.dit.num_layers)]
            for _ in range(num_steps)
        ]
        cache_vs = [
            [mx.zeros((1, self.dit.num_heads, max_dit_tokens, self.dit.head_dim), dtype=self.dtype) for _ in range(self.dit.num_layers)]
            for _ in range(num_steps)
        ]

        ak_key = (
            anchor["cache_key"],
            num_steps,
            round(float(t_mid if is_bsim else time_shift), 4),
            ode_solver if is_bsim else "ode",
            persistent_len,
            str(self.dtype),
        )
        if use_anchor_dit_kv_cache and ak_key in self._anchor_dit_kv:
            ak, av = self._anchor_dit_kv[ak_key]
            for oi in range(num_steps):
                for li in range(self.dit.num_layers):
                    cache_ks[oi][li][:, :, :persistent_len, :] = ak[oi][li]
                    cache_vs[oi][li][:, :, :persistent_len, :] = av[oi][li]
        else:
            ak, av = self.dit.prefill_kv(units[:, :persistent_len, :], block_mods, num_steps)
            for oi in range(num_steps):
                for li in range(self.dit.num_layers):
                    cache_ks[oi][li][:, :, :persistent_len, :] = ak[oi][li]
                    cache_vs[oi][li][:, :, :persistent_len, :] = av[oi][li]
            if use_anchor_dit_kv_cache:
                mx.eval(ak, av)
                self._anchor_dit_kv[ak_key] = (ak, av)

        valid_len = persistent_len
        n_gen_spans = max_audio_patches - P

        # 5. Autoregressive streaming decode loop!
        for step_idx in range(n_gen_spans):
            # Check EOS (suppressed on regenerated prompt-tail patch step_idx == 0)
            stop_after = False
            if step_idx > 0:
                eos_logits = self.eos_fc2(nn.silu(self.eos_fc1(last_hid.astype(mx.float32))))
                eos_prob = mx.softmax(eos_logits, axis=-1)[0, -1, 1]
                stop_after = bool(eos_prob.item() > eos_threshold)

            # Solve CFG0 ODE for next 4-frame latent patch (Euler or damped 2nd-order Adams-Bashforth DPM-2M)
            z = mx.random.normal((1, self.patch_size, self.latent_dim), dtype=self.dtype)
            if abs(noise_temp - 1.0) > 1e-6:
                z = z * mx.array(float(noise_temp), dtype=self.dtype)
            attn_mask = self._decode_mask_for(valid_len)
            prev_vt: mx.array | None = None
            prev_dt = 0.0
            for oi in range(num_steps):
                z_proj = self.coordinate_proj(z)
                x_in = mx.concatenate([prev_unit, cur_hidden, z_proj], axis=1)
                vt = self.dit.step_cached(
                    x_in,
                    block_mods[oi],
                    final_mods[oi],
                    pos_offset=valid_len,
                    cache_ks=cache_ks[oi],
                    cache_vs=cache_vs[oi],
                    valid_len=valid_len,
                    attn_mask=attn_mask,
                )
                dt_cur = dts_f[oi]
                if is_bsim:
                    if oi == 0:
                        x1_0 = z + vt
                        tm_a = mx.array(float(t_mid), dtype=self.dtype)
                        if eps1_temp > 0.0:
                            eps1 = mx.random.normal((1, self.patch_size, self.latent_dim), dtype=self.dtype)
                            if abs(eps1_temp - 1.0) > 1e-6:
                                eps1 = eps1 * mx.array(float(eps1_temp), dtype=self.dtype)
                            z = (mx.array(1.0, dtype=self.dtype) - tm_a) * eps1 + tm_a * x1_0
                        else:
                            z = tm_a * x1_0
                    else:
                        z = z + dts[oi] * vt
                elif ode_solver == "dpm2m" and prev_vt is not None:
                    # Damped, ratio-clamped 2nd-order Adams-Bashforth (beta=0.15, r_cap=1.0):
                    # avoids latent std overshoot on shifted grids while keeping 1 NFE/step!
                    beta = 0.15 * min(1.0, dt_cur / prev_dt)
                    z = z + dts[oi] * ((1.0 + beta) * vt - beta * prev_vt)
                else:
                    z = z + dts[oi] * vt
                prev_vt = vt
                prev_dt = dt_cur

            valid_len += 5
            audio_patch = z  # [1, 4, 128] normalized
            audio_denorm = self.denormalize(audio_patch)  # [1, 4, 128] FP32

            # Feed patch back into PatchEncoder -> LLM -> next hidden
            pe_next, pe_state = self.patch_encoder.decode_patch(audio_denorm.astype(self.dtype), pe_state)
            last_hid = self.llm(pe_next, llm_cache)
            next_hidden = self.hidden_proj(last_hid)

            prev_unit = mx.concatenate([cur_hidden, self.latent_proj(audio_patch)], axis=1)
            cur_hidden = next_hidden

            # Drop regenerated prompt-tail patch (step_idx == 0)
            if step_idx > 0:
                mx.eval(audio_denorm)
                yield audio_denorm
                if stop_after:
                    return
