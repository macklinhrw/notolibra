"""Profile stock dots.tts (tgr_soar_v2) per-module parameter counts & CPU latency (FP32 + INT8)
on Modal CPU (0 GPUs) to compute an exact shrink budget for dots.tts-mini-mf.
"""

from __future__ import annotations

import json
import os
import time
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("tgr-dots-cpu-profile")
vol = modal.Volume.from_name("tts-tgr", create_if_missing=True)
VOL_ROOT = Path("/vol")

# Reuse exact same cached image as modal_dots.py (zero rebuild!)
dots_image = (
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
    .add_local_file(
        str(SCRIPT_DIR / "dots_tts_fast_compat.py"),
        remote_path="/root/dots_tts_fast_compat.py",
    )
)


@app.function(
    image=dots_image,
    cpu=8,
    memory=24576,
    timeout=900,
    volumes={str(VOL_ROOT): vol},
)
def profile_dots_cpu(
    model_path: str = "/vol/pretrained/dots.tts-soar",
    num_threads: int = 4,
) -> dict:
    import sys

    sys.path.insert(0, "/root")
    import numpy as np
    import torch
    import torch.nn as nn
    from dots_tts.models.dots_tts.model import DotsTtsModel
    from dots_tts_fast_compat import FastDotsTtsEngine, _call_llm, _init_patch_encoder_state

    torch.set_num_threads(num_threads)
    print(f"CPU info: threads={torch.get_num_threads()}, cpus={os.cpu_count()}", flush=True)

    repo_files = sorted(
        str(p.relative_to("/opt/dots.tts"))
        for p in Path("/opt/dots.tts").rglob("*.py")
    )

    cfg_path = Path(model_path) / "config.json"
    llm_cfg_path = Path(model_path) / "llm_config.json"
    model_cfg = json.loads(cfg_path.read_text(encoding="utf-8")) if cfg_path.is_file() else {}
    llm_cfg = json.loads(llm_cfg_path.read_text(encoding="utf-8")) if llm_cfg_path.is_file() else {}

    t0 = time.time()
    model = DotsTtsModel.from_pretrained(model_path).to("cpu").float()
    load_s = round(time.time() - t0, 1)
    model.eval()
    core = model.core
    print(f"Loaded {model_path} on CPU in {load_s}s", flush=True)

    # 1) Exact parameter breakdown per top-level & core submodule
    def count_params(mod):
        return sum(p.numel() for p in mod.parameters()) if mod is not None else 0

    submodules = {}
    for name, child in model.named_children():
        submodules[name] = count_params(child)
    core_subs = {}
    for name, child in core.named_children():
        core_subs[f"core.{name}"] = count_params(child)

    llm = core.llm
    llm_embed = count_params(llm.get_input_embeddings())
    llm_lm_head = count_params(getattr(llm, "lm_head", None))
    llm_layers_obj = getattr(getattr(llm, "model", llm), "layers", None)
    n_llm_layers = len(llm_layers_obj) if llm_layers_obj is not None else 0
    llm_transformer_only = count_params(llm) - llm_embed - llm_lm_head

    dit = core.velocity_field_predictor
    n_dit_layers = len(getattr(dit, "blocks", []))
    pe = core.patch_encoder
    # Inspect patch_encoder layer count
    n_pe_layers = 0
    for attr in ("blocks", "layers", "transformer_layers", "encoder"):
        obj = getattr(pe, attr, None)
        if obj is not None:
            if hasattr(obj, "__len__"):
                n_pe_layers = len(obj)
                break
            elif hasattr(obj, "layers"):
                n_pe_layers = len(obj.layers)
                break
            elif hasattr(obj, "blocks"):
                n_pe_layers = len(obj.blocks)
                break

    # Inspect AudioVAE / vocoder object on model
    vae = getattr(model, "vae", None) or getattr(model, "audio_vae", None) or getattr(model, "vocoder", None)
    vae_name = type(vae).__name__ if vae is not None else "NOT_FOUND"
    vae_decoder = getattr(vae, "decoder", None) if vae is not None else None
    vae_encoder = getattr(vae, "encoder", None) if vae is not None else None
    if vae is None:
        print("model children:", list(dict(model.named_children()).keys()), flush=True)

    param_summary = {
        "total_params_M": round(count_params(model) / 1e6, 2),
        "top_level_M": {k: round(v / 1e6, 2) for k, v in submodules.items()},
        "core_submodules_M": {k: round(v / 1e6, 2) for k, v in core_subs.items()},
        "llm_embed_M": round(llm_embed / 1e6, 2),
        "llm_lm_head_M": round(llm_lm_head / 1e6, 2),
        "llm_transformer_only_M": round(llm_transformer_only / 1e6, 2),
        "n_llm_layers": n_llm_layers,
        "n_pe_layers": n_pe_layers,
        "n_dit_layers": n_dit_layers,
        "latent_dim": int(core.latent_dim),
        "latent_patch_size": int(core.latent_patch_size),
        "hidden_patch_size": int(core.hidden_patch_size),
        "vae_type": vae_name,
        "vae_total_M": round(count_params(vae) / 1e6, 2),
        "vae_decoder_M": round(count_params(vae_decoder) / 1e6, 2),
        "vae_encoder_M": round(count_params(vae_encoder) / 1e6, 2),
    }
    print("PARAM SUMMARY:", json.dumps(param_summary, indent=2), flush=True)

    # Helper to benchmark FP32 and Dynamic INT8 for each component
    def bench_components(tag: str, quantize_int8: bool = False) -> dict:
        if quantize_int8:
            print(f"\nApplying dynamic INT8 quantization to Linear layers ({tag}) ...", flush=True)
            # Pre-fuse PatchEncoder QKV projections BEFORE quantizing so SemanticEncoderInference doesn't hit .weight on quantized linear
            try:
                _ = model._get_patch_encoder_inference()
            except Exception:
                pass
            core.llm = torch.ao.quantization.quantize_dynamic(core.llm, {nn.Linear}, dtype=torch.qint8)
            core.patch_encoder = torch.ao.quantization.quantize_dynamic(core.patch_encoder, {nn.Linear}, dtype=torch.qint8)
            core.velocity_field_predictor = torch.ao.quantization.quantize_dynamic(core.velocity_field_predictor, {nn.Linear}, dtype=torch.qint8)

        res = {"tag": tag, "threads": torch.get_num_threads()}
        device = torch.device("cpu")
        dtype = torch.float32
        hidden_dim = core.llm.get_input_embeddings().embedding_dim

        # A) LLM Prefill (120 tokens: ~80 prompt + ~40 text) + 1-step KV-cached decode (15 patches)
        # Benchmark core.llm.model directly (skipping unused 151k-vocab lm_head!) AND full _call_llm!
        with torch.no_grad():
            llm_body = getattr(core.llm, "model", core.llm)
            prefill_emb = torch.randn(1, 120, hidden_dim, dtype=dtype, device=device)
            prefill_mask = torch.ones(1, 120, dtype=torch.long, device=device)
            # Warmup
            out0 = llm_body(inputs_embeds=prefill_emb, attention_mask=prefill_mask, past_key_values=None, use_cache=True, return_dict=True)
            t_s = time.perf_counter()
            out0 = llm_body(inputs_embeds=prefill_emb, attention_mask=prefill_mask, past_key_values=None, use_cache=True, return_dict=True)
            res["llm_prefill_120tok_ms"] = round((time.perf_counter() - t_s) * 1000.0, 2)

            # Text-only prefill (30 new text tokens on top of cached 80-token voice prompt!)
            voice_emb = torch.randn(1, 80, hidden_dim, dtype=dtype, device=device)
            out_v = llm_body(inputs_embeds=voice_emb, attention_mask=torch.ones(1, 80, dtype=torch.long), past_key_values=None, use_cache=True, return_dict=True)
            txt_emb = torch.randn(1, 30, hidden_dim, dtype=dtype, device=device)
            t_s = time.perf_counter()
            out_t = llm_body(inputs_embeds=txt_emb, attention_mask=torch.ones(1, 110, dtype=torch.long), past_key_values=out_v.past_key_values, use_cache=True, return_dict=True)
            res["llm_prefill_30txt_on_cached_voice_ms"] = round((time.perf_counter() - t_s) * 1000.0, 2)

            # Decode 12 steps WITHOUT unused lm_head (each step = 1 patch = 160ms audio!)
            step_times = []
            cur_len = 110
            cur_kv = out_t.past_key_values
            step_emb = torch.randn(1, 1, hidden_dim, dtype=dtype, device=device)
            for _ in range(12):
                cur_len += 1
                mask = torch.ones(1, cur_len, dtype=torch.long, device=device)
                t_s = time.perf_counter()
                o_s = llm_body(inputs_embeds=step_emb, attention_mask=mask, past_key_values=cur_kv, use_cache=True, return_dict=True)
                cur_kv = o_s.past_key_values
                step_times.append((time.perf_counter() - t_s) * 1000.0)
            res["llm_step_no_lmhead_ms"] = round(float(np.median(step_times[2:])), 2)
            res["llm_ms_per_layer_per_patch"] = round(res["llm_step_no_lmhead_ms"] / max(1, n_llm_layers), 3)

            # Also check 1 step WITH unused lm_head (stock _call_llm) to show wasted compute
            _, kv_h = _call_llm(core, inputs_embeds=voice_emb, attention_mask=torch.ones(1, 80, dtype=torch.long))
            t_s = time.perf_counter()
            _call_llm(core, inputs_embeds=step_emb, attention_mask=torch.ones(1, 81, dtype=torch.long), past_key_values=kv_h)
            res["llm_step_with_unused_lmhead_ms"] = round((time.perf_counter() - t_s) * 1000.0, 2)

        # B) PatchEncoder 1-patch decode (with state cache)
        try:
            with torch.no_grad():
                pe_state = _init_patch_encoder_state(model, batch_size=1, max_audio_patch_count=128, device=device, dtype=dtype)
                prompt_lat = torch.randn(1, 20 * int(core.latent_patch_size), int(core.latent_dim), dtype=dtype, device=device)
                if isinstance(pe_state, dict):
                    patch_in = model._prepare_patch_encoder_input(prompt_lat)
                    _, pe_adapter_state = model._get_patch_encoder_inference().prefill_with_state(
                        patch_in,
                        pe_state["adapter_state"],
                        optimize=False,
                        dtype=dtype,
                    )
                    pe_state["adapter_state"] = pe_adapter_state
                else:
                    core.patch_encoder.prefill(prompt_lat, pe_state)
                pe_times = []
                fake_patch = torch.randn(1, int(core.latent_patch_size), int(core.latent_dim), dtype=dtype, device=device)
                for _ in range(12):
                    t_s = time.perf_counter()
                    if isinstance(pe_state, dict):
                        pin = model._prepare_patch_encoder_input(fake_patch, already_normalized=True)
                        _, pe_adapter_state = model._get_patch_encoder_inference().decode_patch_with_state(
                            pin,
                            pe_state["adapter_state"],
                            optimize=False,
                            bucket_resolver=model._resolve_generate_length_bucket,
                            dtype=dtype,
                        )
                        pe_state["adapter_state"] = pe_adapter_state
                    else:
                        pin = core.io_helper.denormalize(fake_patch)
                        patch_positions = (
                            torch.arange(int(core.latent_patch_size), device=device, dtype=torch.long)
                            * core.patch_encoder.out_ds_rate
                            + pe_state.seq_len
                        )
                        _, conv_tail = core.patch_encoder.decode_patch(
                            pin, pe_state.conv_tail, pe_state.layer_caches, patch_positions
                        )
                        pe_state.conv_tail.copy_(conv_tail)
                        pe_state.seq_len += int(core.latent_patch_size) * core.patch_encoder.out_ds_rate
                    pe_times.append((time.perf_counter() - t_s) * 1000.0)
                res["patch_encoder_step_ms"] = round(float(np.median(pe_times[2:])), 2)
                res["patch_encoder_ms_per_layer_per_patch"] = round(res["patch_encoder_step_ms"] / max(1, n_pe_layers), 3)
        except Exception as e:
            import traceback
            res["pe_err"] = traceback.format_exc()[-500:]
            print("PE bench error:", res["pe_err"], flush=True)

        # C) DiT KV-cached decode via real FastDotsTtsEngine!
        # Measure both stock SOAR (2 CFG branches x 10 steps) AND MeanFlow-equivalent (1 branch x 4 steps & 2 steps)!
        with torch.no_grad():
            dit_hdim = core.hidden_proj.out_features if hasattr(core.hidden_proj, "out_features") else core.velocity_field_predictor.blocks[0].attn.qkv.in_features
            g_cond = torch.randn(1, dit_hdim, dtype=dtype, device=device)

            def _time_dit(num_steps: int, branches: int):
                eng = FastDotsTtsEngine(model, batch_size=1, max_audio_patch_count=128, num_steps=num_steps, device=device, dtype=dtype, optimize=False)
                # Override num_branches=1 cleanly for MeanFlow-equivalent timing on SOAR weights (skipping dt_embedder check)
                eng.num_branches = branches
                if branches == 1:
                    # Re-allocate caches for 1 branch
                    nh = eng.dit.blocks[0].attn.num_heads
                    hd = eng.dit.blocks[0].attn.head_dim
                    eng.k_caches = [torch.zeros((num_steps, nh, eng.capacity, hd), device=device, dtype=dtype) for _ in eng.dit.blocks]
                    eng.v_caches = [torch.zeros_like(c) for c in eng.k_caches]
                # Precompute step mods directly (works for both 1-branch and 2-branch)
                times = torch.linspace(0.0, 1.0, num_steps + 1, device=device, dtype=dtype)
                eng._dts = times[1:] - times[:-1]
                eng._guidance_scale = 1.05
                eng.seq_len = 0
                eng._step_block_mods = []
                eng._final_mods = []
                for step in range(num_steps):
                    t_step = times[step : step + 1]
                    t_emb = eng.dit.time_embedder(t_step).to(dtype)
                    c = t_emb + g_cond
                    if branches == 2:
                        c = torch.cat([c, t_emb], dim=0)
                    eng._step_block_mods.append([blk.adaLN_modulation(c).chunk(6, dim=-1) for blk in eng.dit.blocks])
                    eng._final_mods.append(eng.dit.output_layer.adaLN_modulation(c).chunk(2, dim=-1))
                # Stack mods across steps for eng.append()
                eng._stacked_block_mods = [
                    tuple(torch.cat([eng._step_block_mods[s][bi][k] for s in range(num_steps)], dim=0) for k in range(6))
                    for bi in range(len(eng.dit.blocks))
                ]
                # Seed 20 prompt patches (100 history tokens)
                hist_tokens = torch.randn(branches, 20 * eng.history_stride, dit_hdim, dtype=dtype, device=device)
                eng.append(hist_tokens)

                pend_h = torch.randn(branches, eng.hidden_patch_size, dit_hdim, dtype=dtype, device=device)
                decode_ms, commit_ms = [], []
                for _ in range(7):
                    t_s = time.perf_counter()
                    z = eng.decode_patch(pend_h)
                    t_m = time.perf_counter()
                    z_proj = core.latent_proj(z)
                    if branches == 2:
                        z_proj = z_proj.repeat(2, 1, 1)
                    eng.append(torch.cat([pend_h, z_proj], dim=1))
                    t_e = time.perf_counter()
                    decode_ms.append((t_m - t_s) * 1000.0)
                    commit_ms.append((t_e - t_m) * 1000.0)
                return round(float(np.median(decode_ms[2:])), 2), round(float(np.median(commit_ms[2:])), 2)

            try:
                d_mf2, c_mf2 = _time_dit(num_steps=2, branches=1)
                d_mf4, c_mf4 = _time_dit(num_steps=4, branches=1)
                d_s10, c_s10 = _time_dit(num_steps=10, branches=2)
                res["dit_mf2_decode_ms"] = d_mf2
                res["dit_mf2_commit_ms"] = c_mf2
                res["dit_mf2_total_patch_ms"] = round(d_mf2 + c_mf2, 2)
                res["dit_mf4_decode_ms"] = d_mf4
                res["dit_mf4_commit_ms"] = c_mf4
                res["dit_mf4_total_patch_ms"] = round(d_mf4 + c_mf4, 2)
                res["dit_soar10_cfg2_decode_ms"] = d_s10
                res["dit_soar10_cfg2_commit_ms"] = c_s10
                res["dit_soar10_cfg2_total_patch_ms"] = round(d_s10 + c_s10, 2)
                res["dit_ms_per_layer_per_mf4_patch"] = round((d_mf4 + c_mf4) / max(1, n_dit_layers), 3)
                res["dit_ms_per_layer_per_mf2_patch"] = round((d_mf2 + c_mf2) / max(1, n_dit_layers), 3)
            except Exception as e:
                import traceback
                res["dit_err"] = traceback.format_exc()[-600:]
                print("DiT bench error:", res["dit_err"], flush=True)

        # D) AudioVAE 48 kHz causal decoder (1 patch = 4 latents = 160ms audio; AND 25 latents = 1.0s audio!)
        if vae is not None and not quantize_int8:
            with torch.no_grad():
                # Check decode method signature on vae
                decode_fn = getattr(vae, "decode", None) or (getattr(vae.decoder, "forward", None) if hasattr(vae, "decoder") else None)
                if decode_fn is not None:
                    # Try [1, 128, T] vs [1, T, 128]
                    for shape_try in ((1, int(core.latent_dim), 4), (1, 4, int(core.latent_dim))):
                        try:
                            z_patch = torch.randn(*shape_try, dtype=dtype, device=device)
                            y = decode_fn(z_patch)
                            t_list = []
                            for _ in range(8):
                                t_s = time.perf_counter()
                                _ = decode_fn(z_patch)
                                t_list.append((time.perf_counter() - t_s) * 1000.0)
                            res["vae_decode_4lat_160ms_patch_ms"] = round(float(np.median(t_list[2:])), 2)
                            res["vae_out_shape_4lat"] = list(y.shape) if torch.is_tensor(y) else str(type(y))
                            # Also 1.0s (25 latents)
                            shape_1s = (1, int(core.latent_dim), 25) if shape_try[1] == int(core.latent_dim) else (1, 25, int(core.latent_dim))
                            z_1s = torch.randn(*shape_1s, dtype=dtype, device=device)
                            t_1s = []
                            for _ in range(5):
                                t_s = time.perf_counter()
                                _ = decode_fn(z_1s)
                                t_1s.append((time.perf_counter() - t_s) * 1000.0)
                            res["vae_decode_25lat_1s_ms"] = round(float(np.median(t_1s[1:])), 2)
                            break
                        except Exception as ve:
                            res[f"vae_try_{shape_try}_err"] = str(ve)[:140]

        print(f"BENCH ({tag}):", json.dumps(res, indent=2), flush=True)
        return res

    fp32_res = bench_components("fp32", quantize_int8=False)
    int8_res = bench_components("dynamic_int8", quantize_int8=True)

    return {
        "model_path": model_path,
        "load_s": load_s,
        "param_summary": param_summary,
        "fp32": fp32_res,
        "int8": int8_res,
        "model_config": model_cfg,
        "llm_config": llm_cfg,
        "repo_files": repo_files,
    }


@app.local_entrypoint()
def main(threads: int = 4):
    res = profile_dots_cpu.remote(num_threads=threads)
    out_p = SCRIPT_DIR / "out" / "dots_cpu_profile.json"
    out_p.parent.mkdir(parents=True, exist_ok=True)
    out_p.write_text(json.dumps(res, indent=2), encoding="utf-8")
    print(f"Saved CPU profile -> {out_p}", flush=True)
