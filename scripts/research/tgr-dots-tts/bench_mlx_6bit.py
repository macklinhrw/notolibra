#!/usr/bin/env python3
"""Short MLX 6-bit Quantization Test & PyTorch Parity Verification on 1.90B `dots-tts-tgr-mini-28l-cfg0`.

1. Ensures `master_anchor_mlx_cache.npz` + PyTorch FP32 parity refs exist.
2. Verifies pure-MLX FP16 parity vs PyTorch on 4L PE, 28L LLM, EOS, 18L DiT, and Vocos48kV3.
3. Benchmarks & renders the 4 exact Beyond the Timescape hard-word test chunks across:
   - `mlx_fp16`           (FP16 baseline)
   - `mlx_q6_dit_fp16`    (LLM 6-bit g=64 + Embed 8-bit + PE 8-bit + DiT FP16)
   - `mlx_q6_dit_q8`      (LLM 6-bit g=64 + Embed 8-bit + PE 8-bit + DiT 8-bit g=64 w/ adaLN FP16)
"""

from __future__ import annotations

import json
import math
import sys
import time
import types
from pathlib import Path
from typing import Any

import mlx.core as mx
import numpy as np
import pyloudnorm as pyln
import soundfile as sf

SCRIPT_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPT_DIR))

from dots_tts_mlx import DotsTtsMLX, Vocos48kV3MLX

MODEL_DIR = Path.home() / "models" / "dots-tts-tgr-mini-28l-cfg0"
CACHE_NPZ = MODEL_DIR / "anchors" / "master_anchor_mlx_cache.npz"
OUT_DIR = SCRIPT_DIR / "out" / "mac_mlx_6bit_test"


def norm_lufs(wav: np.ndarray) -> np.ndarray:
    if len(wav) < 24000:
        mx_v = float(np.max(np.abs(wav))) if len(wav) else 0.0
        return (wav * (0.84 / mx_v)).astype(np.float32) if mx_v > 0.84 else wav.astype(np.float32)
    meter = pyln.Meter(48000)
    l = meter.integrated_loudness(wav.astype(np.float64))
    if math.isfinite(l) and l > -60.0:
        wav = wav * (10.0 ** (max(-12.0, min(12.0, -20.0 - l)) / 20.0))
    mx_v = float(np.max(np.abs(wav)))
    if mx_v > 0.84:
        wav = wav * (0.84 / mx_v)
    return wav.astype(np.float32)


def ensure_anchor_cache() -> None:
    if CACHE_NPZ.is_file():
        return
    import torch

    for _mod_name in ("tn", "tn.chinese", "tn.chinese.normalizer", "tn.english", "tn.english.normalizer"):
        _m = types.ModuleType(_mod_name)
        if _mod_name.endswith(".normalizer"):
            class _P:
                def normalize(self, text: str) -> str:
                    return text
            _m.Normalizer = _P  # type: ignore[attr-defined]
        sys.modules[_mod_name] = _m

    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    print("[Cache] Extracting anchor latents, x-vector & PyTorch FP32 parity refs once...", flush=True)
    anchor_wav = str(MODEL_DIR / "anchors" / "master_anchor.wav")
    anchor_txt = (MODEL_DIR / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()
    rt = DotsTtsRuntime.from_pretrained(str(MODEL_DIR), precision="float32", optimize=True, max_generate_length=512)
    model = rt.model
    model.eval()
    seed_everything(42)

    sample_text = "What had once been bustling city streets were now desolate."
    prep = rt._prepare_inputs(
        text=sample_text, prompt_audio_path=anchor_wav, prompt_text=anchor_txt, normalize_text=False, template_name=None
    )
    with torch.no_grad():
        pc = model._prepare_prompt_conditioning(prep["prompt_audio"], use_prompt_prefill=True, speaker_scale=1.5)
        pa, _ = model._prepare_prompt_audio_for_conditioning(prep["prompt_audio"])
        spk = model.xvector_extractor(pa[None, :].float())
        ref_pe = model.core.patch_encoder(pc.prompt_latents.float())

        sched = prep["generation_schedule"]
        audio_ids = set(model.core.audio_span_token_ids)
        spans = model._find_audio_span_positions(sched, audio_placeholder_ids=audio_ids)
        prefill_end, prompt_spans = model._locate_prefill_boundary(
            span_positions=spans, prompt_patch_count=pc.prompt_patches.size(1)
        )
        inp_emb = model._build_prefill_inputs_embeds(
            sched[:, :prefill_end], prompt_patch_embeddings=ref_pe, prompt_span_positions=prompt_spans
        )
        ref_llm_out = model.core._llm_base_model()(inputs_embeds=inp_emb, use_cache=False, return_dict=True).last_hidden_state
        ref_eos = model.core.eos_proj(ref_llm_out[:, -1:, :])

        hid_chunks = []
        cur = 0
        for pi, sp in enumerate(prompt_spans.tolist()):
            if sp > cur:
                hid_chunks.append(model.core.hidden_proj(ref_llm_out[:, sp - 1 : sp, :]))
            hid_chunks.append(model.core.latent_proj(pc.prompt_patches[:, pi]))
            if model._next_token_is_audio_span(sched, position=sp, audio_placeholder_ids=audio_ids):
                hid_chunks.append(model.core.hidden_proj(ref_llm_out[:, sp : sp + 1, :]))
            cur = sp + 1
        if prefill_end > cur:
            hid_chunks.append(model.core.hidden_proj(ref_llm_out[:, prefill_end - 1 : prefill_end, :]))
        fm_seq = torch.cat(hid_chunks, dim=1)
        z0 = torch.randn(1, 4, 128)
        dit_in = torch.cat([fm_seq, model.core.coordinate_proj(z0)], dim=1)
        L, fm_len = dit_in.size(1), fm_seq.size(1)
        mask = torch.zeros((1, L, L), dtype=torch.bool)
        bstart = fm_len - 1
        mask[:, :bstart, :bstart] = torch.tril(torch.ones((bstart, bstart), dtype=torch.bool))
        mask[:, bstart:fm_len, :fm_len] = True
        mask[:, bstart:fm_len, fm_len:] = True
        mask[:, fm_len:, :fm_len] = True
        mask[:, fm_len:, fm_len:] = True
        pos_ids = torch.arange(L, dtype=torch.float32).unsqueeze(0)
        ref_dit_v = model.core.velocity_field_predictor(
            x=dit_in, timesteps=torch.tensor([0.0]), duration=torch.tensor([1.0 / 6.0]),
            attn_mask=mask, pos_ids=pos_ids, g_cond=pc.g_cond,
        )[:, fm_len:]

        # Reference Vocos48kV3 decode on 12 latent frames
        sys.path.insert(0, str(MODEL_DIR / "vocos_48k_v3"))
        from vocos_48k_v2 import Vocos48kV2
        v_pt = Vocos48kV2.from_pretrained(str(MODEL_DIR / "vocos_48k_v3"), device="cpu").eval()
        ref_voc_lat = pc.prompt_latents[:, :12, :].float()
        ref_voc_wav = v_pt.decode_latents(ref_voc_lat).squeeze().cpu().numpy()

    ls = torch.load(str(MODEL_DIR / "latent_stats.pt"), map_location="cpu", weights_only=False)
    l_mean = np.asarray(ls["mean"], dtype=np.float32)
    l_std = np.sqrt(np.asarray(ls["var"], dtype=np.float32))
    np.savez(
        str(CACHE_NPZ),
        prompt_latents_sampled=pc.prompt_latents.cpu().numpy().astype(np.float32),
        prompt_patches_norm=pc.prompt_patches.cpu().numpy().astype(np.float32),
        speaker_embedding=spk.cpu().numpy().astype(np.float32),
        g_cond_1p5=pc.g_cond.cpu().numpy().astype(np.float32),
        latent_mean=l_mean,
        latent_std=l_std,
        prompt_text=np.array(anchor_txt),
        audio_span_token_ids=np.array(sorted(audio_ids), dtype=np.int32),
        ref_schedule=sched[:, :prefill_end].cpu().numpy().astype(np.int32),
        ref_prompt_spans=prompt_spans.cpu().numpy().astype(np.int32),
        ref_pe=ref_pe.cpu().numpy().astype(np.float32),
        ref_llm_out=ref_llm_out.cpu().numpy().astype(np.float32),
        ref_eos=ref_eos.cpu().numpy().astype(np.float32),
        ref_fm_seq=fm_seq.cpu().numpy().astype(np.float32),
        ref_z0=z0.cpu().numpy().astype(np.float32),
        ref_dit_v=ref_dit_v.cpu().numpy().astype(np.float32),
        ref_voc_lat=ref_voc_lat.cpu().numpy().astype(np.float32),
        ref_voc_wav=ref_voc_wav.astype(np.float32),
    )
    print(f"[Cache] Saved {CACHE_NPZ} cleanly.", flush=True)


def _cos(a: np.ndarray, b: np.ndarray) -> float:
    af, bf = a.reshape(-1).astype(np.float64), b.reshape(-1).astype(np.float64)
    return float(np.dot(af, bf) / (np.linalg.norm(af) * np.linalg.norm(bf) + 1e-12))


def verify_parity(model: DotsTtsMLX, vocos: Vocos48kV3MLX, anchor: dict[str, Any], label: str) -> dict[str, float]:
    d = anchor["npz"]
    # 1. PatchEncoder
    pe_out, _ = model.patch_encoder.prefill(anchor["prompt_latents_sampled"])
    mx.eval(pe_out)
    pe_cos = _cos(np.array(pe_out, dtype=np.float32), d["ref_pe"])

    # 2. LLM prefill
    ref_sched = mx.array(d["ref_schedule"], dtype=mx.int32)
    first_span = int(d["ref_prompt_spans"][0])
    inp_emb = model.llm.embed_tokens(ref_sched)
    inp_emb = mx.concatenate([inp_emb[:, :first_span, :], pe_out.astype(inp_emb.dtype)], axis=1)
    llm_cache = model.llm.allocate_kv_cache(max_len=ref_sched.shape[1] + 16, dtype=model.dtype)
    llm_out = model.llm(inp_emb, llm_cache)
    import mlx.nn as nn
    eos_out = model.eos_fc2(nn.silu(model.eos_fc1(llm_out[:, -1:, :].astype(mx.float32))))
    mx.eval(llm_out, eos_out)
    llm_cos = _cos(np.array(llm_out, dtype=np.float32), d["ref_llm_out"])
    eos_mae = float(np.abs(np.array(eos_out, dtype=np.float32) - d["ref_eos"]).mean())

    # 3. DiT cached prefill + 1st ODE step at t=0
    fm_seq = mx.array(d["ref_fm_seq"], dtype=model.dtype)  # [1, 386, 1024]
    z0 = mx.array(d["ref_z0"], dtype=model.dtype)
    block_mods, final_mods, _ = model.dit.precompute_mods(anchor["g_cond"], 6, model.dtype)
    plen = 380
    ak, av = model.dit.prefill_kv(fm_seq[:, :plen, :], block_mods, 1)
    x_in = mx.concatenate([fm_seq[:, plen:385, :], fm_seq[:, 385:386, :], model.coordinate_proj(z0)], axis=1)
    vt, _, _ = model.dit.step_cached(
        x_in, block_mods[0], final_mods[0], pos_offset=plen,
        cache_ks=ak[0], cache_vs=av[0], valid_len=plen, attn_mask=model._decode_mask_for(plen),
    )
    mx.eval(vt)
    dit_cos = _cos(np.array(vt, dtype=np.float32), d["ref_dit_v"])
    dit_mae = float(np.abs(np.array(vt, dtype=np.float32) - d["ref_dit_v"]).mean())

    # 4. Vocos48kV3 streaming vs PyTorch batch
    st = vocos.init_stream_state()
    ref_vlat = d["ref_voc_lat"]  # [1, 12, 128]
    chunks = [vocos.stream_step(mx.array(ref_vlat[:, i : i + 4, :]), st) for i in range(0, 12, 4)]
    chunks.append(vocos.flush(st))
    v_mlx = np.concatenate(chunks, axis=0)
    v_pt = d["ref_voc_wav"]
    m_len = min(len(v_mlx), len(v_pt))
    voc_cos = _cos(v_mlx[:m_len], v_pt[:m_len])
    voc_mae = float(np.abs(v_mlx[:m_len] - v_pt[:m_len]).mean())

    res = {
        "pe_cos": round(pe_cos, 6),
        "llm_cos": round(llm_cos, 6),
        "eos_mae": round(eos_mae, 5),
        "dit_cos": round(dit_cos, 6),
        "dit_mae": round(dit_mae, 5),
        "voc_cos": round(voc_cos, 6),
        "voc_mae": round(voc_mae, 6),
    }
    print(f"  [Parity {label}] {res}", flush=True)
    return res


def run_test_passages(
    model: DotsTtsMLX,
    tokenizer: Any,
    vocos: Vocos48kV3MLX,
    anchor: dict[str, Any],
    tag: str,
    passages: list[tuple[str, str]],
) -> dict[str, Any]:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    rows = []
    # Warmup (populates anchor DiT KV cache + Metal shader compilation)
    warm_txt = "Chapter one: Living."
    t_w0 = time.perf_counter()
    st_w = vocos.init_stream_state()
    for lat in model.generate_latents_stream(tokenizer=tokenizer, anchor=anchor, text=warm_txt, num_steps=6, seed=40):
        _ = vocos.stream_step(lat, st_w)
    _ = vocos.flush(st_w)
    warm_s = time.perf_counter() - t_w0
    print(f"  [{tag}] Cold warmup + anchor DiT KV cache fill: {warm_s:.2f}s", flush=True)

    for idx, (pkey, text) in enumerate(passages):
        t_req = time.perf_counter()
        st = vocos.init_stream_state()
        pcms = []
        patch_ms = []
        voc_ms = []
        ttfa_lat = None
        ttfa_pcm = None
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
            f"RTF={row['rtf']:.3f} ({row['speed_x']:.2f}x) | TTFA_lat={row['ttfa_lat_ms']:5.0f}ms "
            f"TTFA_pcm={row['ttfa_pcm_ms']:5.0f}ms | step={row['step_med_ms']:5.1f}ms voc={row['voc_med_ms']:4.1f}ms nan={row['has_nan']}",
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
        "voc_med_ms": round(float(np.median([r["voc_med_ms"] for r in rows])), 2),
        "passages": rows,
    }


def main():
    ensure_anchor_cache()
    vocos = Vocos48kV3MLX.from_pretrained(MODEL_DIR / "vocos_48k_v3")

    # The 4 exact Beyond the Timescape hard-word test chunks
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
    ]

    configs = [
        ("mlx_fp16", dict(llm_bits=None, embed_bits=None, dit_bits=None, pe_bits=None)),
        ("mlx_q6_dit_fp16", dict(llm_bits=6, llm_group_size=64, embed_bits=8, dit_bits=None, pe_bits=8)),
        ("mlx_q6_dit_q8", dict(llm_bits=6, llm_group_size=64, embed_bits=8, dit_bits=8, dit_group_size=64, pe_bits=8)),
    ]

    full_report: dict[str, Any] = {}
    for tag, qkw in configs:
        print(f"\n================ {tag} ({qkw}) ================", flush=True)
        model, tok, info = DotsTtsMLX.from_pretrained(MODEL_DIR, dtype=mx.float16, **qkw)
        anchor = model.load_anchor_cache(CACHE_NPZ)
        print(f"  [Loaded] {info}", flush=True)
        parity = verify_parity(model, vocos, anchor, tag)
        if tag == "mlx_fp16":
            assert parity["pe_cos"] > 0.999 and parity["llm_cos"] > 0.999 and parity["dit_cos"] > 0.999 and parity["voc_cos"] > 0.999, (
                f"MLX FP16 parity check FAILED: {parity}"
            )
        bench = run_test_passages(model, tok, vocos, anchor, tag, passages)
        full_report[tag] = {"info": info, "parity": parity, "bench": bench}
        del model
        mx.clear_cache()

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    rep_path = OUT_DIR / "report_mlx_6bit_short.json"
    rep_path.write_text(json.dumps(full_report, indent=2), encoding="utf-8")
    print(f"\nSAVED REPORT -> {rep_path}", flush=True)


if __name__ == "__main__":
    main()
