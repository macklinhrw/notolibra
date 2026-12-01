"""
Fast cached-DiT batched inference engine for dots.tts meanflow models.

Why this is fast
----------------
The stock dots.tts decode path re-runs the 18-layer flow-matching DiT over the
*entire* padded history sequence (up to ~2,560 tokens at the 512-patch bucket)
``num_steps`` times for every 80ms audio patch. The meanflow timestep grid is
fixed for the whole generation (t = s/nfe, dt = 1/nfe), and the DiT's AdaLN
conditioning ``c = time_emb(t) + dur_emb(dt) + g_cond`` is constant per
(step, prompt), so history-token K/V are deterministic per ODE step.

This engine therefore keeps one DiT KV cache per ODE step. Each solver step
only runs the DiT on the 5-token query block (1 LLM-hidden token + 4 latent
slots) attending to cached keys; each finished patch commits 5 tokens to all
per-step caches with a single step-stacked causal forward. This is numerically
equivalent to the legacy full-sequence forward (same weights, same math, bf16
tolerance) while doing ~500x less DiT compute per patch.

Only ``mode == "meanflow"`` models (e.g. rednote-hilab/dots.tts-mf) are
supported. CFG flow-matching models (dots.tts-soar) would need a second branch
of caches; the step-stacked cache layout extends naturally to that.
"""

from __future__ import annotations

import time
from types import SimpleNamespace

import torch
import torch.nn.functional as F

from dots_tts.modules.backbone.layers import apply_rotary_pos_emb
from dots_tts.utils.util import get_dtype

EOS_THRESHOLD = 0.8


# ============================================================================
# Cached DiT engine
# ============================================================================

class FastDotsTtsEngine:
    """Per-ODE-step KV-cached DiT decoder for dots.tts models.

    Cache layout: one (K, V) pair per DiT layer with a stacked batch dim of
    size ``num_steps * num_branches * batch_size`` (step-major, then branch).
    Appends write all steps/branches in one forward; decode steps use the
    per-step slice.

    - meanflow (dots.tts-mf): 1 branch, duration-conditioned solver.
    - flow_matching (dots.tts-soar): 2 CFG branches (cond + null-conditioned),
      euler grid only. The unconditional branch has its own caches because its
      history hidden tokens are null projections and its AdaLN conditioning
      omits g_cond.
    """

    def __init__(
        self,
        model,
        *,
        batch_size,
        max_audio_patch_count,
        num_steps,
        device,
        dtype,
        optimize=False,
    ):
        core = model.core
        if core.mode not in {"meanflow", "flow_matching"}:
            raise ValueError(f"Unsupported core.mode={core.mode!r}.")
        self.model = model
        self.core = core
        self.mode = core.mode
        self.num_branches = 1 if core.mode == "meanflow" else 2
        self.dit = core.velocity_field_predictor
        self.device = device
        self.dtype = dtype
        self.batch_size = int(batch_size)
        self.num_steps = int(num_steps)
        self.latent_patch_size = int(core.latent_patch_size)
        self.hidden_patch_size = int(core.hidden_patch_size)
        self.latent_dim = int(core.latent_dim)
        self.history_stride = self.hidden_patch_size + self.latent_patch_size
        # +stride margin: decode transiently writes the current query block into
        # the cache slots it would occupy as history.
        self.capacity = (
            int(max_audio_patch_count) * self.history_stride + self.history_stride
        )

        num_heads = self.dit.blocks[0].attn.num_heads
        head_dim = self.dit.blocks[0].attn.head_dim
        stacked_batch = self.num_steps * self.num_branches * self.batch_size
        self.k_caches = []
        self.v_caches = []
        for _ in self.dit.blocks:
            k_cache = torch.zeros(
                (stacked_batch, num_heads, self.capacity, head_dim),
                device=device,
                dtype=dtype,
            )
            v_cache = torch.zeros_like(k_cache)
            if optimize:
                torch._dynamo.mark_static_address(k_cache)
                torch._dynamo.mark_static_address(v_cache)
            self.k_caches.append(k_cache)
            self.v_caches.append(v_cache)
        self._key_positions = torch.arange(self.capacity, device=device)
        self.seq_len = 0
        self._stacked_block_mods = None
        self._step_block_mods = None
        self._final_mods = None
        self._dts = None
        self._guidance_scale = None
        self.optimize = bool(optimize)
        self._blocks_forward_fn = self._blocks_forward
        if optimize:
            self._blocks_forward_fn = torch.compile(
                self._blocks_forward,
                mode="default",
                fullgraph=True,
                dynamic=False,
            )

    def cache_memory_bytes(self):
        return sum(
            cache.numel() * cache.element_size()
            for cache in (*self.k_caches, *self.v_caches)
        )

    @torch.no_grad()
    def reset(self, *, g_cond, guidance_scale=None):
        """Start a new batch generation: clear history, precompute step mods.

        Each ODE step (and CFG branch, for flow-matching) has constant AdaLN
        conditioning for the whole generation, so the per-block modulation
        parameters are computed once here.
        """
        self.seq_len = 0
        dit = self.dit
        times = torch.linspace(
            0.0, 1.0, self.num_steps + 1, device=self.device, dtype=self.dtype
        )
        if g_cond is not None:
            g_cond = g_cond.to(device=self.device, dtype=self.dtype)
        conditions = []  # one entry per step, each [num_branches*B, D]
        dts = []
        for step in range(self.num_steps):
            t = times[step].expand(self.batch_size)
            dt = (times[step + 1] - times[step]).expand(self.batch_size)
            time_condition = dit.time_embedder(t)
            duration_embedder = getattr(dit, "duration_embedder", None)
            if duration_embedder is not None:
                time_condition = time_condition + duration_embedder(dt)
            branch_conditions = []
            cond = time_condition
            if g_cond is not None:
                cond = cond + g_cond
            branch_conditions.append(cond)
            if self.num_branches == 2:
                # Unconditional CFG branch: null (zero) g_cond.
                branch_conditions.append(time_condition)
            conditions.append(torch.cat(branch_conditions, dim=0))
            dts.append(dt)
        stacked_condition = torch.cat(conditions, dim=0)  # [S*R*B, D]

        step_rows = self.num_branches * self.batch_size
        stacked_block_mods = []
        step_block_mods = [[] for _ in range(self.num_steps)]
        for block in dit.blocks:
            mods = block.adaLN_modulation(stacked_condition).chunk(6, dim=1)
            stacked_block_mods.append(mods)
            for step in range(self.num_steps):
                step_block_mods[step].append(
                    tuple(
                        mod[step * step_rows : (step + 1) * step_rows]
                        for mod in mods
                    )
                )
        self._stacked_block_mods = stacked_block_mods
        self._step_block_mods = step_block_mods
        self._final_mods = [
            dit.output_layer.adaLN_modulation(condition).chunk(2, dim=1)
            for condition in conditions
        ]
        self._dts = dts
        if self.num_branches == 2:
            if guidance_scale is None:
                raise ValueError("guidance_scale is required for flow-matching models")
            self._guidance_scale = torch.tensor(
                float(guidance_scale), device=self.device, dtype=self.dtype
            )

    def _attn_mask(self, block_len, *, causal):
        """Bool mask [1, 1, block_len, capacity]; True = attend."""
        key_positions = self._key_positions
        if causal:
            query_positions = torch.arange(
                self.seq_len,
                self.seq_len + block_len,
                device=self.device,
            )
            mask = key_positions.unsqueeze(0) <= query_positions.unsqueeze(1)
        else:
            visible = key_positions < (self.seq_len + block_len)
            mask = visible.unsqueeze(0).expand(block_len, -1)
        return mask.view(1, 1, block_len, self.capacity)

    def _blocks_forward(
        self,
        x,
        block_mods,
        k_caches,
        v_caches,
        attn_mask,
        positions_long,
        positions_float,
    ):
        """Run a token block through all DiT blocks against the given caches.

        ``x`` is pre-``input_layer`` FM features [N, n, fm_hidden] where N is
        either batch_size (decode) or num_steps*batch_size (stacked append).
        Block K/V are written into the cache slots given by ``positions_long``.
        """
        dit = self.dit
        x = dit.input_layer(x)
        batch, block_len, _ = x.shape
        for block, mods, k_cache, v_cache in zip(
            dit.blocks, block_mods, k_caches, v_caches
        ):
            shift_attn, scale_attn, gate_attn, shift_ffn, scale_ffn, gate_ffn = mods
            attn = block.attn
            h = block.norm1(x) * (1 + scale_attn.unsqueeze(1)) + shift_attn.unsqueeze(1)

            q = attn.q_proj(h).view(batch, block_len, attn.num_heads, attn.head_dim)
            k = attn.k_proj(h).view(batch, block_len, attn.num_heads, attn.head_dim)
            v = attn.v_proj(h).view(batch, block_len, attn.num_heads, attn.head_dim)
            q = q.transpose(1, 2)
            k = k.transpose(1, 2)
            v = v.transpose(1, 2)
            q, k = attn.q_norm(q), attn.k_norm(k)
            if attn.rotary_bias:
                rotary_emb = attn.rotary(positions_float)
                q = apply_rotary_pos_emb(rotary_emb, q)
                k = apply_rotary_pos_emb(rotary_emb, k)
            q = q.to(v.dtype)
            k = k.to(v.dtype)
            k_cache.index_copy_(2, positions_long, k)
            v_cache.index_copy_(2, positions_long, v)

            out = F.scaled_dot_product_attention(
                q, k_cache, v_cache, attn_mask=attn_mask
            )
            out = out.transpose(1, 2).reshape(batch, block_len, -1)
            x = x + gate_attn.unsqueeze(1) * attn.o_proj(out)

            h = block.norm2(x) * (1 + scale_ffn.unsqueeze(1)) + shift_ffn.unsqueeze(1)
            x = x + gate_ffn.unsqueeze(1) * block.ffn(h)
        return x

    def _block_positions(self, block_len):
        positions_long = torch.arange(
            self.seq_len,
            self.seq_len + block_len,
            device=self.device,
            dtype=torch.long,
        )
        return positions_long, positions_long.to(torch.float32)

    @torch.no_grad()
    def append(self, fm_tokens):
        """Commit FM history tokens to every per-step cache.

        ``fm_tokens`` is [num_branches*B, n, fm_hidden] (cond rows first, then
        the null-conditioned rows for CFG models). All ODE steps are processed
        in one forward by stacking them along the batch dim (the per-step
        caches are slices of the stacked cache).
        """
        if fm_tokens.size(0) != self.num_branches * self.batch_size:
            raise ValueError(
                f"append expects {self.num_branches * self.batch_size} rows, "
                f"got {fm_tokens.size(0)}."
            )
        block_len = fm_tokens.size(1)
        if block_len == 0:
            return
        if self.seq_len + block_len > self.capacity:
            raise RuntimeError(
                "FastDotsTtsEngine cache capacity exceeded: "
                f"next_length={self.seq_len + block_len} capacity={self.capacity}."
            )
        positions_long, positions_float = self._block_positions(block_len)
        attn_mask = self._attn_mask(block_len, causal=True)
        stacked_tokens = fm_tokens.repeat(self.num_steps, 1, 1)
        self._blocks_forward_fn(
            stacked_tokens,
            self._stacked_block_mods,
            self.k_caches,
            self.v_caches,
            attn_mask,
            positions_long,
            positions_float,
        )
        self.seq_len += block_len

    def _step_cache_slices(self, step):
        step_rows = self.num_branches * self.batch_size
        start = step * step_rows
        keys = [cache.narrow(0, start, step_rows) for cache in self.k_caches]
        values = [cache.narrow(0, start, step_rows) for cache in self.v_caches]
        return keys, values

    @torch.no_grad()
    def decode_patch(self, pending_hidden, *, noise=None):
        """ODE-solve the next latent patch (meanflow, or CFG euler for soar).

        ``pending_hidden`` is the projected LLM hidden token(s)
        [num_branches*B, 1, fm_hidden] that condition this patch (not yet
        committed to the caches). Returns normalized latents
        [B, latent_patch_size, latent_dim].
        """
        dit = self.dit
        patch_size = self.latent_patch_size
        batch = self.batch_size
        z = noise
        if z is None:
            z = torch.randn(
                (batch, patch_size, self.latent_dim),
                device=self.device,
                dtype=self.dtype,
            )
        block_len = self.hidden_patch_size + patch_size
        positions_long, positions_float = self._block_positions(block_len)
        attn_mask = self._attn_mask(block_len, causal=False)
        for step in range(self.num_steps):
            z_proj = self.core.coordinate_proj(z)
            if self.num_branches > 1:
                z_proj = z_proj.repeat(self.num_branches, 1, 1)
            x = torch.cat((pending_hidden, z_proj), dim=1)
            step_keys, step_values = self._step_cache_slices(step)
            hidden = self._blocks_forward_fn(
                x,
                self._step_block_mods[step],
                step_keys,
                step_values,
                attn_mask,
                positions_long,
                positions_float,
            )
            shift, scale = self._final_mods[step]
            out = dit.output_layer.norm(hidden)
            out = out * (1 + scale.unsqueeze(1)) + shift.unsqueeze(1)
            velocity = dit.output_layer.linear(out)[:, -patch_size:]
            if self.num_branches == 2:
                velocity_cond = velocity[:batch]
                velocity_uncond = velocity[batch:]
                velocity = velocity_cond + self._guidance_scale * (
                    velocity_cond - velocity_uncond
                )
            z = z + velocity * self._dts[step].view(-1, 1, 1)
        return z


# ============================================================================
# LLM helpers (shared shapes with the legacy batch path)
# ============================================================================

def _select_rows(tensor, positions):
    """Gather one time position per batch row, preserving a length-1 time dim."""
    batch_indices = torch.arange(tensor.size(0), device=tensor.device)
    return tensor[batch_indices, positions].unsqueeze(1)


def _call_llm(
    core,
    *,
    inputs_embeds,
    past_key_values=None,
    attention_mask=None,
    position_ids=None,
):
    kwargs = dict(
        inputs_embeds=inputs_embeds,
        attention_mask=attention_mask,
        past_key_values=past_key_values,
        use_cache=True,
        output_hidden_states=True,
        return_dict=True,
    )
    if position_ids is not None:
        kwargs["position_ids"] = position_ids
    outputs = core.llm(**kwargs)
    return outputs.hidden_states[-1], outputs.past_key_values


def _pad_prefill_schedules(inputs_list, prefill_ends, pad_token_id):
    """Left-pad prefill schedules and build contiguous per-row RoPE position_ids.

    Left-padding ensures autoregressive decode tokens immediately follow each
    row's final real prefill token with no internal attention_mask zeros and
    no RoPE position jump on shorter rows in mixed-length batches.
    """
    device = inputs_list[0]["generation_schedule"].device
    max_prefill = max(prefill_ends)
    batch_size = len(inputs_list)
    schedules = torch.full(
        (batch_size, max_prefill),
        int(pad_token_id),
        dtype=torch.long,
        device=device,
    )
    attention_mask = torch.zeros(
        (batch_size, max_prefill),
        dtype=torch.long,
        device=device,
    )
    pad_lens = []
    for row, (inputs, prefill_end) in enumerate(zip(inputs_list, prefill_ends)):
        pad_len = max_prefill - prefill_end
        pad_lens.append(pad_len)
        schedule = inputs["generation_schedule"].squeeze(0)
        schedules[row, pad_len:] = schedule[:prefill_end]
        attention_mask[row, pad_len:] = 1
    position_ids = (attention_mask.cumsum(dim=-1) - 1).clamp_min(0)
    return schedules, attention_mask, position_ids, pad_lens


def _repeat_prompt_conditioning(prompt_conditioning, batch_size):
    if prompt_conditioning.prompt_patches is not None:
        return SimpleNamespace(
            prompt_patches=prompt_conditioning.prompt_patches.repeat(
                batch_size, 1, 1, 1
            ),
            prompt_latents=prompt_conditioning.prompt_latents.repeat(batch_size, 1, 1),
            g_cond=(
                None
                if prompt_conditioning.g_cond is None
                else prompt_conditioning.g_cond.repeat(batch_size, 1)
            ),
        )
    if prompt_conditioning.g_cond is not None:
        return SimpleNamespace(
            prompt_patches=None,
            prompt_latents=None,
            g_cond=prompt_conditioning.g_cond.repeat(batch_size, 1),
        )
    return prompt_conditioning


# ============================================================================
# Batched generation
# ============================================================================

def _init_patch_encoder_state(model, *, batch_size, max_audio_patch_count, device, dtype):
    if hasattr(model.core.patch_encoder, "init_decode_state"):
        return model.core.patch_encoder.init_decode_state(
            max_audio_patch_count=max_audio_patch_count,
            batch_size=batch_size,
            device=device,
            dtype=dtype,
        )
    # Upstream studio-dots-ai/dots.tts refactored patch_encoder state into SemanticEncoderInference.
    return {"adapter_state": None, "dtype": dtype}


def _prefill_llm_and_engine(
    model,
    engine,
    *,
    inputs_list,
    prompt_conditioning,
    patch_encoder_state,
):
    """LLM prefill over padded schedules; seed the engine with prompt history.

    Returns (state namespace, prefill info). The state mirrors the legacy batch
    state's LLM fields: llm_cache / llm_hiddens / llm_attention_mask, plus
    pending_hidden (FM features of the last hidden token awaiting decode).
    """
    core = model.core
    schedules_1d = [inputs["generation_schedule"].squeeze(0) for inputs in inputs_list]
    audio_placeholder_ids = set(core.audio_span_token_ids)
    placeholder_ids = torch.tensor(
        sorted(audio_placeholder_ids),
        device=schedules_1d[0].device,
        dtype=schedules_1d[0].dtype,
    )
    span_positions = [
        torch.nonzero(torch.isin(schedule, placeholder_ids), as_tuple=False).squeeze(-1)
        for schedule in schedules_1d
    ]
    span_counts = {int(positions.numel()) for positions in span_positions}
    if len(span_counts) != 1:
        raise ValueError(
            f"Batched dots.tts requires equal audio span counts, got {sorted(span_counts)}"
        )

    prompt_patches = prompt_conditioning.prompt_patches
    prompt_latents = prompt_conditioning.prompt_latents
    prompt_patch_count = 0 if prompt_patches is None else int(prompt_patches.size(1))
    if any(int(positions.numel()) <= prompt_patch_count for positions in span_positions):
        raise ValueError("Batched dots.tts schedules do not have room for generated audio.")

    prefill_ends = [int(positions[prompt_patch_count].item()) for positions in span_positions]
    if prompt_patch_count > 0:
        for row, positions in enumerate(span_positions):
            continuation_positions = positions[: prompt_patch_count + 1]
            expected_positions = torch.arange(
                int(continuation_positions[0].item()),
                int(continuation_positions[0].item()) + continuation_positions.numel(),
                device=continuation_positions.device,
                dtype=continuation_positions.dtype,
            )
            if not torch.equal(continuation_positions, expected_positions):
                raise ValueError(
                    "Batching requires contiguous prompt-audio spans "
                    f"for row {row}."
                )

    pad_token_id = core.pad_token_id
    if pad_token_id is None:
        pad_token_id = model.tokenizer.eos_token_id
    prefill_schedule, attention_mask, position_ids, pad_lens = _pad_prefill_schedules(
        inputs_list,
        prefill_ends,
        pad_token_id,
    )
    shifted_span_positions = [
        positions + pad_len for positions, pad_len in zip(span_positions, pad_lens)
    ]
    inputs_embeds = core.llm.get_input_embeddings()(prefill_schedule).clone()

    if prompt_patch_count > 0:
        if isinstance(patch_encoder_state, dict):
            patch_in = model._prepare_patch_encoder_input(prompt_latents)
            prompt_patch_embeddings, pe_state = (
                model._get_patch_encoder_inference().prefill_with_state(
                    patch_in,
                    patch_encoder_state["adapter_state"],
                    optimize=False,
                    bucket_resolver=model._resolve_generate_length_bucket,
                    dtype=patch_encoder_state["dtype"],
                )
            )
            patch_encoder_state["adapter_state"] = pe_state
        else:
            prompt_patch_embeddings, _ = core.patch_encoder.prefill(
                prompt_latents,
                patch_encoder_state,
            )
        for row, positions in enumerate(shifted_span_positions):
            prompt_positions = positions[:prompt_patch_count]
            inputs_embeds[row, prompt_positions, :] = prompt_patch_embeddings[
                row,
                :prompt_patch_count,
            ].to(inputs_embeds.dtype)

    hidden, llm_cache = _call_llm(
        core,
        inputs_embeds=inputs_embeds,
        attention_mask=attention_mask,
        position_ids=position_ids,
    )
    next_position_ids = torch.tensor(
        prefill_ends,
        dtype=torch.long,
        device=hidden.device,
    ).unsqueeze(1)

    # Assemble the FM token stream in legacy order:
    # h(first_span-1), [latent(prompt_i), h(span_i)] per prompt patch.
    # Everything except the final hidden token becomes committed history; the
    # final hidden token is the pending conditioning for the first decode.
    # CFG models additionally keep a null-conditioned stream where hidden
    # tokens are projections of zeros (latents are shared).
    first_audio_positions = torch.tensor(
        [int(positions[0].item()) for positions in shifted_span_positions],
        dtype=torch.long,
        device=hidden.device,
    )
    use_cfg = engine.num_branches == 2
    hidden_chunks = [_select_rows(hidden, first_audio_positions - 1)]
    fm_tokens = [core.hidden_proj(hidden_chunks[0])]
    cfg_tokens = [core.hidden_proj(torch.zeros_like(hidden_chunks[0]))] if use_cfg else None
    for prompt_index in range(prompt_patch_count):
        latent_tokens = core.latent_proj(prompt_patches[:, prompt_index])
        fm_tokens.append(latent_tokens)
        prompt_positions = torch.tensor(
            [int(positions[prompt_index].item()) for positions in shifted_span_positions],
            dtype=torch.long,
            device=hidden.device,
        )
        hidden_chunk = _select_rows(hidden, prompt_positions)
        fm_tokens.append(core.hidden_proj(hidden_chunk))
        if use_cfg:
            cfg_tokens.append(latent_tokens)
            cfg_tokens.append(core.hidden_proj(torch.zeros_like(hidden_chunk)))
    fm_tokens = torch.cat(fm_tokens, dim=1)
    if use_cfg:
        cfg_tokens = torch.cat(cfg_tokens, dim=1)
        engine.append(torch.cat((fm_tokens[:, :-1], cfg_tokens[:, :-1]), dim=0))
        pending_hidden = torch.cat((fm_tokens[:, -1:], cfg_tokens[:, -1:]), dim=0)
    else:
        engine.append(fm_tokens[:, :-1])
        pending_hidden = fm_tokens[:, -1:]

    state = SimpleNamespace(
        llm_cache=llm_cache,
        llm_hiddens=hidden[:, -1:],
        llm_attention_mask=attention_mask,
        next_position_ids=next_position_ids,
        pending_hidden=pending_hidden,
    )
    info = {
        "span_count": next(iter(span_counts)),
        "prompt_patch_count": prompt_patch_count,
    }
    return state, info


def _consume_audio_patch(
    model,
    state,
    patch_encoder_state,
    *,
    audio_patch,
):
    """Patch-encode the decoded latents and advance the LLM one audio step."""
    core = model.core
    if isinstance(patch_encoder_state, dict):
        audio_patch_for_llm = model._prepare_patch_encoder_input(
            audio_patch,
            already_normalized=True,
        )
        llm_embedding, pe_state = (
            model._get_patch_encoder_inference().decode_patch_with_state(
                audio_patch_for_llm,
                patch_encoder_state["adapter_state"],
                optimize=False,
                bucket_resolver=model._resolve_generate_length_bucket,
                dtype=patch_encoder_state["dtype"],
            )
        )
        patch_encoder_state["adapter_state"] = pe_state
    else:
        audio_patch_for_llm = core.io_helper.denormalize(audio_patch)
        patch_encoder_decode = model._get_compiled_model(
            "patch_encoder.decode_patch",
            core.patch_encoder.decode_patch,
            signature=(
                *model._patch_encoder_compile_signature(patch_encoder_state),
                audio_patch.size(0),
            ),
        )
        patch_positions = (
            torch.arange(
                core.patch_encoder.out_ds_rate,
                device=audio_patch_for_llm.device,
                dtype=torch.long,
            )
            + patch_encoder_state.seq_len
        )
        llm_embedding, conv_tail = patch_encoder_decode(
            audio_patch_for_llm,
            patch_encoder_state.conv_tail,
            patch_encoder_state.layer_caches,
            patch_positions,
        )
        patch_encoder_state.conv_tail.copy_(conv_tail)
        patch_encoder_state.seq_len += core.patch_encoder.out_ds_rate

    new_mask = torch.ones(
        (audio_patch.size(0), llm_embedding.size(1)),
        dtype=state.llm_attention_mask.dtype,
        device=state.llm_attention_mask.device,
    )
    step_len = llm_embedding.size(1)
    step_pos = state.next_position_ids + torch.arange(
        step_len,
        device=state.next_position_ids.device,
        dtype=torch.long,
    ).unsqueeze(0)
    state.next_position_ids = state.next_position_ids + step_len
    state.llm_attention_mask = torch.cat([state.llm_attention_mask, new_mask], dim=1)
    state.llm_hiddens, state.llm_cache = _call_llm(
        core,
        inputs_embeds=llm_embedding,
        past_key_values=state.llm_cache,
        attention_mask=state.llm_attention_mask,
        position_ids=step_pos,
    )


def _stop_after_current_audio(core, state, done, *, eos_threshold):
    if state.llm_hiddens is None:
        return done.clone()
    eos = (
        core.eos_proj(state.llm_hiddens).softmax(dim=-1)[:, -1, 1]
        > eos_threshold
    )
    return done | eos


# ============================================================================
# Public batched generation API
# ============================================================================

def generate_batch_fast(
    runtime,
    texts,
    *,
    engine,
    prompt_audio,
    prompt_text,
    language,
    template_name,
    num_steps,
    speaker_scale,
    normalize_text,
    ode_method="euler",
    guidance_scale=None,
):
    """Batched same-prompt TTS generation through the cached-DiT engine.

    Mirrors the legacy experimental batch path's semantics (prefill, EOS
    handling, prompt-tail patch drop) with the FM decode/append going through
    ``FastDotsTtsEngine``.
    """
    normalized_template_name = runtime._normalize_template_name(template_name)
    if normalized_template_name != "tts":
        raise ValueError("Fast batching currently supports only template_name='tts'")
    if len(texts) != engine.batch_size:
        raise ValueError(
            f"Engine batch size {engine.batch_size} does not match {len(texts)} texts."
        )
    if int(num_steps) != engine.num_steps:
        raise ValueError(
            f"Engine was built for num_steps={engine.num_steps}, got {num_steps}."
        )
    if engine.num_branches == 2 and ode_method != "euler":
        raise ValueError(
            "Fast flow-matching supports ode_method='euler' only (fixed timestep "
            f"grid is required for the per-step caches), got {ode_method!r}."
        )

    model = runtime.model
    core = model.core
    dtype = get_dtype(runtime.precision)
    device = runtime.device
    use_amp = device.type == "cuda" and dtype in {torch.float16, torch.bfloat16}
    inputs_list = [
        runtime._prepare_inputs(
            text=text,
            prompt_audio_path=prompt_audio,
            prompt_text=prompt_text,
            template_name=template_name,
            language=language,
            normalize_text=normalize_text,
        )
        for text in texts
    ]
    prompt_audio_tensor = inputs_list[0].get("prompt_audio")
    has_prompt_prefill = prompt_audio_tensor is not None and bool(
        inputs_list[0]["prompt_text"]
    )
    if any(
        bool(inputs.get("prompt_text")) != bool(inputs_list[0]["prompt_text"])
        for inputs in inputs_list
    ):
        raise ValueError("Fast batching requires matching prompt-text mode")

    start_time = time.time()
    batch_size = len(texts)
    with torch.no_grad():
        with torch.autocast(device_type=device.type, dtype=dtype, enabled=use_amp):
            prompt_conditioning = model._prepare_prompt_conditioning(
                prompt_audio_tensor,
                use_prompt_prefill=has_prompt_prefill,
                speaker_scale=speaker_scale,
            )
            prompt_conditioning = _repeat_prompt_conditioning(
                prompt_conditioning, batch_size
            )

            first_schedule = inputs_list[0]["generation_schedule"]
            placeholder_ids = torch.tensor(
                sorted(set(core.audio_span_token_ids)),
                device=first_schedule.device,
                dtype=first_schedule.dtype,
            )
            max_audio_patch_count = int(
                torch.isin(first_schedule.squeeze(0), placeholder_ids).sum().item()
            )
            required_capacity = max_audio_patch_count * engine.history_stride
            if required_capacity > engine.capacity:
                raise RuntimeError(
                    "Engine capacity too small for this schedule: "
                    f"required={required_capacity} capacity={engine.capacity}. "
                    "Increase max_audio_patch_count when building the engine."
                )

            engine.reset(
                g_cond=prompt_conditioning.g_cond,
                guidance_scale=guidance_scale,
            )
            patch_encoder_state = _init_patch_encoder_state(
                model,
                batch_size=batch_size,
                max_audio_patch_count=max_audio_patch_count,
                device=device,
                dtype=dtype if device.type == "cuda" else torch.float32,
            )
            state, prefill_info = _prefill_llm_and_engine(
                model,
                engine,
                inputs_list=inputs_list,
                prompt_conditioning=prompt_conditioning,
                patch_encoder_state=patch_encoder_state,
            )
            payload_slots = (
                prefill_info["span_count"] - prefill_info["prompt_patch_count"]
            )
            if payload_slots <= 0:
                raise RuntimeError("Fast batch has no payload audio slots")

            # Collect everything on-GPU; row filtering happens after the loop
            # to avoid per-row host syncs inside the decode loop.
            slot_patches = []
            slot_done_before = []
            done = torch.zeros(batch_size, dtype=torch.bool, device=device)
            drop_first_patch = has_prompt_prefill
            decode_iterations = 0
            for slot_index in range(payload_slots):
                decode_iterations = slot_index + 1
                slot_done_before.append(done)
                if drop_first_patch and slot_index == 0:
                    stop_after = done.clone()
                else:
                    stop_after = _stop_after_current_audio(
                        core,
                        state,
                        done,
                        eos_threshold=EOS_THRESHOLD,
                    )
                audio_patch = engine.decode_patch(state.pending_hidden)
                latent_tokens = core.latent_proj(audio_patch)
                if engine.num_branches > 1:
                    latent_tokens = latent_tokens.repeat(engine.num_branches, 1, 1)
                engine.append(
                    torch.cat((state.pending_hidden, latent_tokens), dim=1)
                )
                _consume_audio_patch(
                    model,
                    state,
                    patch_encoder_state,
                    audio_patch=audio_patch,
                )
                last_hidden = state.llm_hiddens[:, -1:]
                pending = core.hidden_proj(last_hidden)
                if engine.num_branches == 2:
                    pending = torch.cat(
                        (pending, core.hidden_proj(torch.zeros_like(last_hidden))),
                        dim=0,
                    )
                state.pending_hidden = pending
                slot_patches.append(core.io_helper.denormalize(audio_patch))
                done = stop_after
                if bool(done.all().item()):
                    break

            patches = torch.stack(slot_patches)  # [slots, B, patch, latent]
            keep = ~torch.stack(slot_done_before)  # [slots, B]
            if drop_first_patch:
                keep[0] = False

            audios = []
            row_patch_counts = []
            for row in range(batch_size):
                row_keep = keep[:, row]
                kept = patches[row_keep, row]  # [n, patch, latent]
                if kept.size(0) == 0:
                    raise RuntimeError(
                        f"Fast batched generation produced no latents for row {row}"
                    )
                row_patch_counts.append(int(kept.size(0)))
                latents = kept.reshape(1, -1, kept.size(-1))
                if hasattr(model, "_decode_latents"):
                    audios.append(model._decode_latents(latents))
                else:
                    audios.append(model._get_vocoder_inference().decode_latents(latents))

    time_used = time.time() - start_time
    return [
        {
            "fid": inputs["fid"],
            "audio": audio,
            "sample_rate": runtime.sample_rate,
            "time_used": time_used,
            "rtf": time_used / (audio.shape[-1] / runtime.sample_rate),
            "profiling": None,
            "latent_patch_count": row_patch_counts[index],
            "batch_decode_iterations": decode_iterations,
            "batch_size": len(texts),
        }
        for index, (inputs, audio) in enumerate(zip(inputs_list, audios))
    ]


def build_engine(
    runtime,
    *,
    batch_size,
    num_steps,
    max_audio_patch_count=None,
    optimize=False,
):
    """Construct a FastDotsTtsEngine sized for the runtime's generate length."""
    if max_audio_patch_count is None:
        max_audio_patch_count = runtime.max_generate_length
    dtype = get_dtype(runtime.precision)
    if runtime.device.type != "cuda":
        dtype = torch.float32
    return FastDotsTtsEngine(
        runtime.model,
        batch_size=batch_size,
        max_audio_patch_count=max_audio_patch_count,
        num_steps=num_steps,
        device=runtime.device,
        dtype=dtype,
        optimize=optimize,
    )
