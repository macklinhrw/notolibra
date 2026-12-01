#!/usr/bin/env python3
"""Unified Stage 3 + 4 + 5 Pipeline: DiT V4.5 True-Voice (NFE=3) + Vocos48kV4 Specialization + Unseen Stress Test & Private HF Ship.

Supports both:
  - `ja_marine` (Houshou Marine Japanese, preserving all 8 <emotion> tags + reading CER)
  - `zh_wuwen`  (Wu Wen LOTM Chinese, preserving 0.0000 Pinyin CER + narrator lock)

Usage:
  /venv/main/bin/python /workspace/vast_distill_v45_nfe3_multi.py --target ja_marine --stage all
  /venv/main/bin/python /workspace/vast_distill_v45_nfe3_multi.py --target zh_wuwen --stage all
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

import jiwer
import librosa
import numpy as np
import soundfile as sf
import torch
import torch.nn as nn
import torch.nn.functional as F
import whisper
from huggingface_hub import HfApi
from safetensors.torch import load_file, save_file
from torch.utils.checkpoint import checkpoint
from torch.utils.data import DataLoader, Dataset

sys.path.insert(0, "/opt/dots.tts/src")
sys.path.insert(0, "/opt/mini_mf")
sys.path.insert(0, "/workspace")

import vast_build_28l_cfg0 as b28
import vast_distill_dit_dmd2_v3 as v3
v3._install_tn_noop()

from dots_tts.config import app as app_config
from dots_tts.data import builders as data_module
from dots_tts.models.dots_tts.model import DotsTtsModel
from dots_tts.modules.backbone import dit_inference as di
from dots_tts.modules.vocoder.vocoder_inference import VocoderInference
from dots_tts.runtime import DotsTtsRuntime
from dots_tts.utils.util import seed_everything
from vocos_48k_v2 import (
    MultiBandComplexSTFTDiscriminator,
    MultiPeriodDiscriminator48k,
    MultiResMelSTFTConsistencyLoss,
    Vocos48kV2,
    Vocos48kV2Config,
    discriminator_hinge_loss,
    feature_matching_loss,
    generator_hinge_loss,
)

SHIP_META: dict[str, dict[str, Any]] = {
    "ja_marine": {
        "model_repo": "macklinrw/dots-tts-marine-mini-28l-nfe3-dmd2-v45",
        "vocos_repo": "macklinrw/vocos-48k-v4-marine",
        "title": "Houshou Marine Japanese (V4.5 True-Voice NFE=3, 48 kHz)",
        "unseen_prompts": {
            "unseen_narration": (
                "<calm>夕暮れの港には、潮の香りとともに静かな波の音が響いていた。"
                "古い石畳の路地を抜けると、小さな灯台の明かりが遠くの水平線を照らしている。"
            ),
            "unseen_dialogue": (
                "<happy>あほーい！みんな今日もおつかれさまー！"
                "ねえねえ聞いて聞いて、さっきコンビニで新作のプリン見つけちゃったんだよ！"
            ),
            "unseen_excited": (
                "<excited>うわあああ！ちょっと待って、今の見た！？すごすぎるんだけど！"
                "これ絶対クリップ案件だって、みんな最高すぎるよー！"
            ),
            "unseen_angry": (
                "<angry>こら一味！また船長のことを昭和扱いしたでしょ！"
                "ちゃんと聞けー、船長はぴちぴちの永遠の十七歳なんだからね！"
            ),
            "unseen_sad": (
                "<sad>そっか……もう時間なんだね。みんなとバイバイするの、やっぱりちょっと寂しいな。"
            ),
        },
    },
    "zh_wuwen": {
        "model_repo": "macklinrw/dots-tts-lotm-wuwen-mini-28l-nfe3-dmd2-v45",
        "vocos_repo": "macklinrw/vocos-48k-v4-wuwen",
        "title": "Wu Wen LOTM Mandarin Chinese (V4.5 True-Voice NFE=3, 48 kHz)",
        "unseen_prompts": {
            "unseen_mystery": (
                "深夜的贝克兰德弥漫着刺骨的寒雾，马车车轮碾过湿滑的石板路，发出沉闷而单调的声响。"
                "他轻轻推开那扇斑驳的木门，屋内唯有一盏摇曳的煤油灯静静燃烧。"
            ),
            "unseen_dialogue": (
                "“你确定这份情报没有问题？”低沉的声音在昏暗的房间里响起。"
                "对面的人沉默片刻，缓缓摇了摇头：“如果我说错了，今晚我们谁都走不出这条街。”"
            ),
            "unseen_action": (
                "话音未落，一道刺目的雷光撕裂夜空！他反手拔出腰间的短剑，借着微弱的电光侧身避开致命一击，"
                "脚下发力，瞬间欺近黑衣人的身前。"
            ),
            "unseen_polyphones": (
                "银行行长重新核对了长长的账簿，觉得这件事大有作为，"
                "便在朝阳初升时背起行囊，一边听着悠扬的音乐一边踏上了行程。"
            ),
        },
    },
}

_TAG_STRIP_RE = re.compile(r"<[^>]+>")
_PUNCT_STRIP_RE = re.compile(r"[\s。、，．,.！？!?「」『』“”\"'（）()【】\[\]…・ー\-—~〜♪\n\r]+")


def make_cer_scorer(lang: str):
    if lang == "ja":
        import pykakasi
        kks = pykakasi.kakasi()

        def norm_ja(s: str) -> str:
            s = _TAG_STRIP_RE.sub("", s)
            hira = "".join(item["hira"] for item in kks.convert(s))
            return _PUNCT_STRIP_RE.sub("", hira)

        def score(ref: str, hyp: str) -> float:
            r, h = norm_ja(ref), norm_ja(hyp)
            if not r:
                return 0.0
            return float(jiwer.cer(" ".join(list(r)), " ".join(list(h))))

        return score
    else:
        from pypinyin import Style, lazy_pinyin

        def norm_zh(s: str) -> str:
            s = _TAG_STRIP_RE.sub("", s)
            s = _PUNCT_STRIP_RE.sub("", s)
            pys = lazy_pinyin(s, style=Style.TONE3, neutral_tone_with_five=True)
            return " ".join(p.lower() for p in pys if p.strip())

        def score(ref: str, hyp: str) -> float:
            r, h = norm_zh(ref), norm_zh(hyp)
            if not r:
                return 0.0
            return float(jiwer.wer(r, h))

        return score


def check_streaming_equiv(model: Vocos48kV2, device: str) -> float:
    m = copy.deepcopy(model).to(device).float().eval()
    torch.manual_seed(0)
    z = torch.randn(1, 128, 20, device=device)
    with torch.no_grad():
        full = m(z)
        st = m.init_stream_state(batch_size=1, device=device)
        chunks = []
        for i in range(0, 20, 4):
            chunks.append(m.stream_step(z[:, :, i : i + 4].transpose(1, 2), st))
        chunks.append(m.flush(st))
        streamed = torch.cat(chunks, dim=-1)
    diff = float((full - streamed).abs().max().item())
    del m
    return diff


def prosody_f0_med(wav_48k: np.ndarray, lang: str) -> tuple[float, float]:
    w16 = librosa.resample(wav_48k.astype(np.float32), orig_sr=48000, target_sr=16000)
    fmin, fmax = (95, 440) if lang == "ja" else (55, 300)
    f0 = librosa.yin(w16, fmin=fmin, fmax=fmax, sr=16000, frame_length=1024, hop_length=256)
    rms = librosa.feature.rms(y=w16, frame_length=1024, hop_length=256)[0]
    thr = 0.03 * max(float(rms.max()), 1e-5)
    vf0 = f0[(rms > thr) & (f0 > fmin + 5) & (f0 < fmax - 15)]
    if len(vf0) < 10:
        return 0.0, 0.0
    return float(np.median(vf0)), float(np.percentile(vf0, 90) - np.percentile(vf0, 10))


def _install_shifted_euler_runner(steps: int, shift_val: float, nt_val: float) -> None:
    """Patch BOTH EagerDiTRunner._decode_meanflow AND _decode_flow_matching so shifted NFE=3/NFE=20 works regardless of config.meanflow.enabled!"""
    ts = v3.shifted_grid(int(steps), float(shift_val))

    def _run(self, *, sequence, fm_seq_len, g_cond, nfe, **_ignored):
        inp, _cfg, attn_mask, pos_ids = self._prepare_inputs(sequence=sequence, fm_seq_len=fm_seq_len)
        bs = sequence.size(0)
        ls = inp.size(1) - self.latent_patch_size
        shape = (bs, self.latent_patch_size, self.latent_dim)

        def vel(z_in, tv):
            x = self._splat_noise(self.coordinate_proj(z_in), inp)
            tt = torch.full((bs,), float(tv), device=sequence.device, dtype=sequence.dtype)
            return self.dit(
                x=x, timesteps=tt, attn_mask=attn_mask, pos_ids=pos_ids, g_cond=g_cond.to(device=x.device, dtype=x.dtype)
            )[:, ls:]

        x = torch.randn(shape, dtype=sequence.dtype, device=sequence.device) * float(nt_val)
        for i in range(len(ts) - 1):
            x = x + (ts[i + 1] - ts[i]) * vel(x, ts[i])
        return x

    di.EagerDiTRunner._decode_meanflow = _run
    di.EagerDiTRunner._decode_flow_matching = _run


# ---------------------------------------------------------------------------
# Stage 3: DiT V4.5 True-Voice (NFE=3 Euler, Teacher-LADD + PE FM + SpkSim)
# ---------------------------------------------------------------------------


def run_stage_dit_v45(
    target_name: str,
    cfg: dict[str, Any],
    warmstart_steps: int = 450,
    warmup_critic: int = 60,
    gen_steps: int = 200,
    eval_every: int = 40,
    init_dit_model: str = "",
) -> Path:
    wdir = Path(cfg["work_dir"])
    base_model_dir = wdir / "base_28l_cfg0"
    ds_dir = wdir / "dataset"
    out_dir = wdir / "dit_v45_nfe3"
    best_model_dir = out_dir / "best_utmos" / "model"

    if (out_dir / "summary_v45_nfe3.json").is_file() and (best_model_dir / "model.safetensors").is_file():
        print(f"[Stage 3] Reusing completed DiT V4.5 NFE=3 at {best_model_dir}", flush=True)
        return best_model_dir

    device = torch.device("cuda")
    torch.backends.cuda.matmul.allow_tf32 = True
    seed_everything(42)
    out_dir.mkdir(parents=True, exist_ok=True)

    lang = cfg["lang"]
    lang_tag = cfg["lang_tag"]
    speaker_scale = float(cfg["speaker_scale"])
    neutral_prob = float(cfg["neutral_xvec_prob"])
    shift = 0.40
    noise_temp = 0.95
    grid_3 = v3.shifted_grid(3, shift)
    grid_T = v3.shifted_grid(10, 0.60)
    tap_layers = (5, 10, 14, 17)

    pe_weight = 0.65
    mean_anchor_weight = 0.20
    std_weight = 0.85
    gan_weight = 0.14
    critic_per_gen = 4
    grad_accum = 2

    print(
        f"\n================ STAGE 3: DiT V4.5 TRUE-VOICE NFE=3 ({target_name}) ================\n"
        f"  base={base_model_dir}\n"
        f"  shift={shift} nt={noise_temp} spk={speaker_scale} neutral_prob={neutral_prob}\n"
        f"  warmstart={warmstart_steps} critic_wu={warmup_critic} gen_steps={gen_steps} (4:1 TTUR)",
        flush=True,
    )

    base = DotsTtsModel.from_pretrained(str(base_model_dir)).to(device).eval()
    for p in base.parameters():
        p.requires_grad_(False)
    base.core.llm.to(torch.bfloat16)
    base.core.patch_encoder.to(torch.bfloat16).eval()
    base.vocoder.float().eval()
    vae_inf = VocoderInference(base.vocoder)

    real_dit = copy.deepcopy(base.core.velocity_field_predictor).to(device=device, dtype=torch.bfloat16).eval()
    for p in real_dit.parameters():
        p.requires_grad_(False)
    fake_dit = copy.deepcopy(base.core.velocity_field_predictor).to(device=device, dtype=torch.float32)
    if init_dit_model and Path(init_dit_model).is_dir():
        print(f"  [Init Student] Loading pre-distilled DiT weights from {init_dit_model}", flush=True)
        s_tmp = DotsTtsModel.from_pretrained(str(init_dit_model))
        student_dit = copy.deepcopy(s_tmp.core.velocity_field_predictor).to(device=device, dtype=torch.float32)
        del s_tmp
        torch.cuda.empty_cache()
    else:
        student_dit = copy.deepcopy(base.core.velocity_field_predictor).to(device=device, dtype=torch.float32)

    with torch.no_grad():
        for mod in (real_dit, fake_dit, student_dit):
            if hasattr(mod, "duration_embedder") and mod.duration_embedder is not None:
                for p in mod.duration_embedder.parameters():
                    p.zero_()
                    p.requires_grad_(False)
    for mod in (fake_dit, student_dit):
        for name, p in mod.named_parameters():
            p.requires_grad_("duration_embedder" not in name)

    ema_dit = copy.deepcopy(student_dit).eval()
    for p in ema_dit.parameters():
        p.requires_grad_(False)

    ladd_disc = v3.TrueLADDDiscriminator(tap_layers=tap_layers, in_dim=1024, hid=256).to(device)
    neutral_bank = b28._precompute_neutral_xvec_bank(base.xvector_extractor, ds_dir / "neutral_xvec_pool.json", device)

    # Live Evaluators
    vocos_dir = base_model_dir / "vocos_48k_v3"
    vocos_eval = Vocos48kV2.from_pretrained(str(vocos_dir), device=str(device)).eval()
    for p in vocos_eval.parameters():
        p.requires_grad_(False)
    utmos_model = torch.hub.load("tarepan/SpeechMOS:v1.2.0", "utmos22_strong", trust_repo=True).to(device).eval()
    for p in utmos_model.parameters():
        p.requires_grad_(False)
    whisper_model = whisper.load_model("small", device="cuda")
    cer_fn = make_cer_scorer(lang)

    anc_wav = str(base_model_dir / "anchors" / "master_anchor.wav")
    anc_txt = (base_model_dir / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()

    _install_shifted_euler_runner(3, shift, noise_temp)
    base.set_optimize(False, max_sequence_length=2048)

    live_rt = object.__new__(DotsTtsRuntime)
    live_rt.model = base
    live_rt.pretrained_path = str(base_model_dir)
    live_rt.device = str(device)
    live_rt.sample_rate = 48000
    live_rt.precision = "bfloat16"
    live_rt.optimize = False
    live_rt.max_generate_length = 512
    live_rt.max_sequence_length = 2048
    live_rt.vocoder_merge_steps = 4
    live_preps = [
        (pk, live_rt._prepare_inputs(text=txt, prompt_audio_path=anc_wav, prompt_text=anc_txt, language=lang_tag, normalize_text=False, template_name=None))
        for pk, txt in cfg["eval_prompts"].items()
    ]

    aw_np, aw_sr = sf.read(anc_wav, dtype="float32")
    if aw_np.ndim > 1:
        aw_np = aw_np.mean(axis=1)
    if aw_sr != 48000:
        aw_np = librosa.resample(aw_np, orig_sr=aw_sr, target_sr=48000)
    with torch.no_grad():
        anchor_xvec = F.normalize(base.xvector_extractor(torch.from_numpy(aw_np).to(device)[None, :]).float(), dim=-1)

    def score_spk_sim(wav_48k: np.ndarray) -> float:
        with torch.no_grad():
            xv = F.normalize(base.xvector_extractor(torch.from_numpy(wav_48k.astype(np.float32)).to(device)[None, :]).float(), dim=-1)
            return float((xv * anchor_xvec).sum().item())

    def score_u(wav_48k: np.ndarray) -> float:
        w = v3.norm_lufs(wav_48k)
        w16 = librosa.resample(w, orig_sr=48000, target_sr=16000)
        with torch.no_grad():
            return float(utmos_model(torch.from_numpy(w16).unsqueeze(0).to(device), 16000).item())

    def eval_live(dit_to_eval: nn.Module, save_prefix: str | None = None, seeds: tuple[int, ...] = (42, 100)) -> dict[str, Any]:
        orig_dit = base.core.velocity_field_predictor
        dit_bf16 = copy.deepcopy(dit_to_eval).to(device=device, dtype=torch.bfloat16).eval()
        base.core.velocity_field_predictor = dit_bf16
        if hasattr(base, "_fm_dit_solvers"):
            base._fm_dit_solvers.clear()

        u_vc, u_bv, cers, seams, stds, spks = [], [], [], [], [], []
        per_p, per_f0 = {}, {}
        try:
            with torch.no_grad():
                for sb in seeds:
                    for idx, (pk, prep) in enumerate(live_preps):
                        seed_everything(sb + idx)
                        patches = list(
                            base._generate_latents_stream(
                                prep, precision="bfloat16", ode_method="euler", num_steps=3, guidance_scale=0.0, speaker_scale=speaker_scale
                            )
                        )
                        lat_all = torch.cat(patches, dim=1)
                        z_f = lat_all.to(device).float()
                        wvc = vocos_eval.decode_latents(z_f).squeeze().cpu().numpy()
                        wbv = vae_inf.decode_latents(z_f).squeeze().float().cpu().numpy()
                        uv = score_u(wvc)
                        ub = score_u(wbv)
                        u_vc.append(uv); u_bv.append(ub)
                        seams.append(v3.seam_ratio(lat_all.float()))
                        stds.append(float(lat_all.float().std().item()))
                        w_out = v3.norm_lufs(wvc)
                        spks.append(score_spk_sim(wbv))
                        wav_p = out_dir / "live_wavs" / f"{save_prefix or 'tmp'}_s{sb}__{pk}.wav"
                        wav_p.parent.mkdir(parents=True, exist_ok=True)
                        sf.write(str(wav_p), w_out, 48000, subtype="PCM_16")
                        if sb == 42 and save_prefix:
                            sf.write(str(out_dir / "live_wavs" / f"{save_prefix}_bv_s{sb}__{pk}.wav"), v3.norm_lufs(wbv), 48000, subtype="PCM_16")
                        hyp = whisper_model.transcribe(str(wav_p), language=lang, fp16=True)["text"]
                        cers.append(cer_fn(cfg["eval_prompts"][pk], hyp))
                        if sb == 42:
                            per_p[pk] = round(uv, 3)
                            f0m, _ = prosody_f0_med(wbv, lang)
                            per_f0[pk] = round(f0m, 1)
        finally:
            base.core.velocity_field_predictor = orig_dit
            if hasattr(base, "_fm_dit_solvers"):
                base._fm_dit_solvers.clear()
            del dit_bf16
            torch.cuda.empty_cache()

        res = {
            "utmos": round(float(np.mean(u_vc)), 3),
            "bigvgan": round(float(np.mean(u_bv)), 3),
            "cer": round(float(np.mean(cers)), 4),
            "spk_sim": round(float(np.mean(spks)), 4),
            "seam": round(float(np.mean(seams)), 4),
            "std": round(float(np.mean(stds)), 3),
            "per_p": per_p,
            "per_f0": per_f0,
        }
        if lang == "ja":
            hi = [per_f0[k] for k in ("02_happy", "04_excited", "05_angry") if k in per_f0 and per_f0[k] > 0]
            lo = [per_f0[k] for k in ("03_calm_narration", "06_sad") if k in per_f0 and per_f0[k] > 0]
            res["emo_f0_gap"] = round((float(np.mean(hi)) - float(np.mean(lo))) if (hi and lo) else 0.0, 1)
        return res

    # Training DataLoader
    train_yaml = b28._build_train_yaml(target_name, cfg, out_dir / "train_v45.yaml", max_audio_s=30.0)
    # Limit max_samples_per_batch=2 for low VRAM during 4-tap checkpointed DMD2+LADD!
    ytxt = train_yaml.read_text(encoding="utf-8").replace("max_samples_per_batch: 4", "max_samples_per_batch: 2")
    ytxt = ytxt.replace(str(wdir / "teacher"), str(base_model_dir))
    train_yaml.write_text(ytxt, encoding="utf-8")

    acc = v3._SingleAcc()
    app_cfg = app_config.load_config(str(train_yaml))
    tok = base.tokenizer
    train_ds = data_module.build_training_dataset(app_cfg.train_data, tokenizer=tok, seed=2026, accelerator=acc)
    train_loader = data_module.build_training_dataloader(train_ds, app_cfg.train_data, tokenizer=tok)

    gen_params = [p for p in student_dit.parameters() if p.requires_grad]
    fake_params = [p for p in fake_dit.parameters() if p.requires_grad]
    opt_gen = torch.optim.AdamW(gen_params, lr=8.0e-6, betas=(0.9, 0.99), weight_decay=0.005)
    opt_fake = torch.optim.AdamW(fake_params, lr=3.5e-5, betas=(0.9, 0.99), weight_decay=0.002)
    opt_disc = torch.optim.AdamW(ladd_disc.parameters(), lr=1.5e-4, betas=(0.5, 0.99), weight_decay=0.0)

    def make_cos(total: int, wu: int, min_mult: float):
        def _fn(step: int) -> float:
            if step < wu:
                return float(step + 1) / float(max(1, wu))
            prog = (step - wu) / float(max(1, total - wu))
            return min_mult + (1.0 - min_mult) * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))
        return _fn

    sched_gen = torch.optim.lr_scheduler.LambdaLR(opt_gen, make_cos(gen_steps, 20, 0.12))
    sched_fake = torch.optim.lr_scheduler.LambdaLR(opt_fake, make_cos(gen_steps * critic_per_gen, 20, 0.15))
    sched_disc = torch.optim.lr_scheduler.LambdaLR(opt_disc, make_cos(gen_steps * critic_per_gen, 20, 0.20))

    ps = int(base.core.latent_patch_size)

    def move_batch(b):
        return {k: (v.to(device, non_blocking=True) if torch.is_tensor(v) else v) for k, v in b.items()}

    def run_dit_once(dit_mod, hid_fm, latents_prefix, latent_lengths, output_span_mask, zero_cfg, xt, t_vec, xvec_cond):
        prefix = base.core.io_helper.prepare_meanflow_inputs_for_dit(
            hiddens=hid_fm.float(), latents=latents_prefix, latent_lens=latent_lengths,
            hidden_proj=base.core.hidden_proj, latent_proj=base.core.latent_proj,
            noisy_proj=base.core.coordinate_proj, span_mask=output_span_mask,
            hidden_patch_size=base.core.hidden_patch_size, latent_patch_size=ps,
            cfg_mask=zero_cfg, noise_latents=xt,
        )
        vt = dit_mod(
            x=prefix["fm_seq"].to(torch.bfloat16), timesteps=t_vec.to(torch.bfloat16),
            pos_ids=prefix["fm_pos_ids"], mask=prefix["fm_seq_mask"],
            attn_mask=prefix["fm_attn_mask"], g_cond=xvec_cond.to(torch.bfloat16),
        )
        return base.core.io_helper.get_dit_outputs(
            pred_v=vt, fm_prefix_lengths=prefix["fm_prefix_lengths"],
            fm_gen_lengths=prefix["fm_gen_lengths"], fm_gen_patch_size=prefix["fm_gen_patch_size"],
            latent_patch_size=ps,
        ).float()

    def run_real_dit_with_ladd_feats(hid_fm, latents_prefix, latent_lengths, output_span_mask, zero_cfg, xt, t_vec, xvec_cond, use_ckpt: bool):
        prefix = base.core.io_helper.prepare_meanflow_inputs_for_dit(
            hiddens=hid_fm.float(), latents=latents_prefix, latent_lens=latent_lengths,
            hidden_proj=base.core.hidden_proj, latent_proj=base.core.latent_proj,
            noisy_proj=base.core.coordinate_proj, span_mask=output_span_mask,
            hidden_patch_size=base.core.hidden_patch_size, latent_patch_size=ps,
            cfg_mask=zero_cfg, noise_latents=xt,
        )
        fm_seq = prefix["fm_seq"].to(torch.bfloat16)
        t_bf = t_vec.to(torch.bfloat16)
        g_bf = xvec_cond.to(torch.bfloat16)
        attn_mask, pos_ids = prefix["fm_attn_mask"], prefix["fm_pos_ids"]
        c = real_dit.time_embedder(t_bf) + g_bf
        x = real_dit.input_layer(fm_seq)
        tapped, tap_set = [], set(tap_layers)
        for bi, blk in enumerate(real_dit.blocks):
            if use_ckpt:
                def _rb(x_in, c_in, _blk=blk):
                    return _blk(x_in, c_in, mask=attn_mask, pos_ids=pos_ids)
                x = checkpoint(_rb, x, c, use_reentrant=False)
            else:
                x = blk(x, c, mask=attn_mask, pos_ids=pos_ids)
            if bi in tap_set:
                tapped.append(
                    base.core.io_helper.get_dit_outputs(
                        pred_v=x, fm_prefix_lengths=prefix["fm_prefix_lengths"],
                        fm_gen_lengths=prefix["fm_gen_lengths"], fm_gen_patch_size=prefix["fm_gen_patch_size"],
                        latent_patch_size=ps,
                    )
                )
        vt = real_dit.output_layer(x, c)
        v_p = base.core.io_helper.get_dit_outputs(
            pred_v=vt, fm_prefix_lengths=prefix["fm_prefix_lengths"],
            fm_gen_lengths=prefix["fm_gen_lengths"], fm_gen_patch_size=prefix["fm_gen_patch_size"],
            latent_patch_size=ps,
        ).float()
        return v_p, tapped

    def scatter_patch_to_seq(p_vals, lat_shape, output_span_mask, latent_lengths):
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

    def extract_out_patches(seq_lat, output_span_mask, latent_lengths):
        parts = []
        for b in range(seq_lat.size(0)):
            cnt = int(output_span_mask[b].sum().item())
            if cnt <= 0:
                continue
            n_lat_patches = int(latent_lengths[b].item()) // ps
            start_p = n_lat_patches - cnt
            parts.append(seq_lat[b, start_p * ps : n_lat_patches * ps].reshape(cnt, ps, -1))
        return torch.cat(parts, dim=0)

    def extract_out_pe(pe_seq, output_span_mask, latent_lengths):
        parts = []
        for b in range(pe_seq.size(0)):
            cnt = int(output_span_mask[b].sum().item())
            if cnt <= 0:
                continue
            n_lat_patches = int(latent_lengths[b].item()) // ps
            start_p = n_lat_patches - cnt
            parts.append(pe_seq[b, start_p:n_lat_patches])
        return torch.cat(parts, dim=0)

    def expand_batch_t_to_patches(t_vec, output_span_mask):
        parts = [t_vec[b].expand(int(output_span_mask[b].sum().item())) for b in range(output_span_mask.size(0)) if int(output_span_mask[b].sum().item()) > 0]
        return torch.cat(parts, dim=0).view(-1, 1, 1)

    def flat_mask(output_span_mask, fm_patch_mask):
        parts = [fm_patch_mask[b, : int(output_span_mask[b].sum().item())].float() for b in range(output_span_mask.size(0)) if int(output_span_mask[b].sum().item()) > 0]
        return torch.cat(parts, dim=0)

    def merge_student_into_full_seq(x1_out_seq, cond):
        return torch.where(cond["out_frame_mask"], x1_out_seq, cond["latents_norm"])

    def prep_cond(raw_batch):
        batch = base.prepare_training_batch(move_batch(raw_batch))
        processed = base.prepare_training_inputs(batch)
        input_ids = processed["input_ids"]
        input_ids_lengths = processed["input_ids_lengths"]
        input_span_mask = batch["input_span_mask"]
        output_span_mask = batch["output_span_mask"]
        fm_patch_mask = batch["loss_masks"]["fm_loss"]
        latents_raw = processed["latents_sampled"]
        latent_lengths = processed["latent_lengths"]
        B, T_lat, _ = latents_raw.shape
        latents_norm = base.core.io_helper.normalize(latents_raw).float()
        zero_cfg = torch.zeros(B, device=device, dtype=torch.bool)
        w_flat = flat_mask(output_span_mask, fm_patch_mask)

        out_frame_mask = torch.zeros((B, T_lat, 1), device=device, dtype=torch.bool)
        for b in range(B):
            cnt = int(output_span_mask[b].sum().item())
            if cnt > 0:
                n_lat_patches = int(latent_lengths[b].item()) // ps
                start_p = n_lat_patches - cnt
                out_frame_mask[b, start_p * ps : n_lat_patches * ps, :] = True

        xvec = processed["xvector"].float()
        if neutral_bank is not None and neutral_prob > 0.0:
            mask = torch.rand((B,), device=device) < neutral_prob
            if mask.any():
                idx = torch.randint(0, neutral_bank.size(0), (B,), device=device)
                repl = neutral_bank[idx]
                n_scale = 0.015 * repl.norm(dim=-1, keepdim=True) / (repl.size(-1) ** 0.5)
                repl = repl + torch.randn_like(repl) * n_scale
                xvec = torch.where(mask.unsqueeze(-1), repl, xvec)

        with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
            llm_hid, in_emb = v3._run_llm_hiddens(base.core, input_ids, input_ids_lengths, input_span_mask, latents_raw, latent_lengths)
            hid_fm = torch.where(output_span_mask.unsqueeze(-1), llm_hid, in_emb)
            xvec_cond = base.core.xvec_proj(xvec * speaker_scale)

        return {
            "B": B, "latents_norm": latents_norm, "latent_lengths": latent_lengths,
            "output_span_mask": output_span_mask, "out_frame_mask": out_frame_mask,
            "zero_cfg": zero_cfg, "w_flat": w_flat, "hid_fm": hid_fm, "xvec_cond": xvec_cond,
        }

    def rollout_student(cond, lat_pfx, require_grad: bool = True, z0_in=None):
        B = cond["B"]
        z0 = z0_in if z0_in is not None else (torch.randn_like(cond["latents_norm"]) * float(noise_temp))

        def _call_s(x_in, tv):
            with torch.autocast("cuda", dtype=torch.bfloat16):
                return run_dit_once(student_dit, cond["hid_fm"], lat_pfx, cond["latent_lengths"], cond["output_span_mask"], cond["zero_cfg"], x_in, tv, cond["xvec_cond"])

        x_cur = z0
        x_first_p = None
        for i in range(len(grid_3) - 1):
            t0_s, t1_s = grid_3[i], grid_3[i + 1]
            tv = torch.full((B,), float(t0_s), device=device, dtype=torch.float32)
            vp = checkpoint(_call_s, x_cur, tv, use_reentrant=False) if require_grad else _call_s(x_cur, tv)
            x_cur = x_cur + (t1_s - t0_s) * scatter_patch_to_seq(vp, cond["latents_norm"].shape, cond["output_span_mask"], cond["latent_lengths"])
            if i == 0:
                x_first_p = extract_out_patches(x_cur, cond["output_span_mask"], cond["latent_lengths"])
        x1_p = extract_out_patches(x_cur, cond["output_span_mask"], cond["latent_lengths"])
        return x_cur, x1_p, (x_first_p if x_first_p is not None else x1_p), z0

    def rollout_teacher_same_z0(cond, lat_pfx, z0):
        B = cond["B"]
        x_cur = z0
        with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
            for ti in range(len(grid_T) - 1):
                t0_s, t1_s = grid_T[ti], grid_T[ti + 1]
                tv = torch.full((B,), float(t0_s), device=device, dtype=torch.float32)
                vp = run_dit_once(real_dit, cond["hid_fm"], lat_pfx, cond["latent_lengths"], cond["output_span_mask"], cond["zero_cfg"], x_cur, tv, cond["xvec_cond"])
                x_cur = x_cur + (t1_s - t0_s) * scatter_patch_to_seq(vp, cond["latents_norm"].shape, cond["output_span_mask"], cond["latent_lengths"])
        return x_cur, extract_out_patches(x_cur, cond["output_span_mask"], cond["latent_lengths"])

    def critic_update_step(cond, step_sched: bool = True):
        B = cond["B"]
        lat_pfx = cond["latents_norm"]
        with torch.no_grad():
            x1_fake_seq, x1_fake_p, _, _ = rollout_student(cond, lat_pfx, require_grad=False)
        w = cond["w_flat"]
        ws = w.sum().clamp(min=1e-6)
        act = w > 0.5

        opt_fake.zero_grad(set_to_none=True)
        t_fm = torch.empty((B,), device=device, dtype=torch.float32).uniform_(0.02, 0.95)
        eps_f = torch.randn_like(cond["latents_norm"])
        x_t_fake_seq = (1.0 - t_fm.view(B, 1, 1)) * eps_f + t_fm.view(B, 1, 1) * x1_fake_seq
        eps_fp = extract_out_patches(eps_f, cond["output_span_mask"], cond["latent_lengths"])
        v_tgt_p = x1_fake_p - eps_fp
        with torch.autocast("cuda", dtype=torch.bfloat16):
            v_fake_p = run_dit_once(fake_dit, cond["hid_fm"], lat_pfx, cond["latent_lengths"], cond["output_span_mask"], cond["zero_cfg"], x_t_fake_seq, t_fm, cond["xvec_cond"])
        loss_fake = ((v_fake_p - v_tgt_p).pow(2).mean(dim=(1, 2)) * w).sum() / ws
        loss_fake.backward()
        torch.nn.utils.clip_grad_norm_(fake_params, 1.0)
        opt_fake.step()
        if step_sched:
            sched_fake.step()

        d_loss_val = d_r_val = d_f_val = 0.0
        if gan_weight > 0.0 and act.any():
            opt_disc.zero_grad(set_to_none=True)
            t_ladd = torch.empty((B,), device=device, dtype=torch.float32).uniform_(0.12, 0.92)
            tl_seq = t_ladd.view(B, 1, 1)
            z0_t = torch.randn_like(cond["latents_norm"]) * 1.00
            x1_real_ref, _ = rollout_teacher_same_z0(cond, cond["latents_norm"], z0_t)
            x_tr = (1.0 - tl_seq) * torch.randn_like(cond["latents_norm"]) + tl_seq * x1_real_ref
            x_tf = (1.0 - tl_seq) * torch.randn_like(cond["latents_norm"]) + tl_seq * x1_fake_seq
            with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
                _, r_feats = run_real_dit_with_ladd_feats(cond["hid_fm"], cond["latents_norm"], cond["latent_lengths"], cond["output_span_mask"], cond["zero_cfg"], x_tr, t_ladd, cond["xvec_cond"], use_ckpt=False)
                _, f_feats = run_real_dit_with_ladd_feats(cond["hid_fm"], lat_pfx, cond["latent_lengths"], cond["output_span_mask"], cond["zero_cfg"], x_tf, t_ladd, cond["xvec_cond"], use_ckpt=False)
            r_act = [f[act].detach().float().requires_grad_(True) for f in r_feats]
            f_act = [f[act].detach().float() for f in f_feats]
            logits_r = ladd_disc(r_act)
            logits_f = ladd_disc(f_act)
            loss_d = sum(F.relu(1.0 - lr).mean() + F.relu(1.0 + lf).mean() for lr, lf in zip(logits_r, logits_f)) / float(len(logits_r))
            r1_grads = torch.autograd.grad(outputs=sum(lr.sum() for lr in logits_r), inputs=r_act, create_graph=True)
            r1 = sum(g.pow(2).sum(dim=(1, 2)).mean() for g in r1_grads) / float(len(r1_grads))
            (loss_d + 0.15 * r1).backward()
            torch.nn.utils.clip_grad_norm_(ladd_disc.parameters(), 2.0)
            opt_disc.step()
            if step_sched:
                sched_disc.step()
            d_loss_val = float(loss_d.item())
            d_r_val = float(np.mean([lr.mean().item() for lr in logits_r]))
            d_f_val = float(np.mean([lf.mean().item() for lf in logits_f]))

        return {"fake_fm": float(loss_fake.item()), "d_loss": d_loss_val, "d_r": d_r_val, "d_f": d_f_val}

    def save_checkpoint(dit_mod: nn.Module, subdir: str, extra_meta: dict[str, Any] | None = None) -> Path:
        save_dir = out_dir / subdir / "model"
        orig_dit = base.core.velocity_field_predictor
        base.core.velocity_field_predictor = dit_mod
        base.save_pretrained(save_dir)
        base.core.velocity_field_predictor = orig_dit
        st_path = save_dir / "model.safetensors"
        if st_path.is_file():
            sd = load_file(str(st_path))
            drop = [k for k in sd if "patch_encoder" in k and "qkv_proj" in k]
            if drop:
                for k in drop:
                    del sd[k]
                save_file(sd, str(st_path))
        for sub in ("vocos_48k_v3", "anchors", "emo_bank", "speed_bank"):
            src = base_model_dir / sub
            dst = save_dir / sub
            if src.is_dir() and not dst.exists():
                os.symlink(str(src.resolve()), str(dst))
        for hpy in base_model_dir.glob("*_tts.py"):
            if not (save_dir / hpy.name).exists():
                shutil.copy2(hpy, save_dir / hpy.name)
        meta = {
            "mode": "nfe3_euler",
            "nfe": 3,
            "ode_solver": "euler",
            "t_mid": 0.5,
            "shift": float(shift),
            "noise_temp": float(noise_temp),
            "eps1_temp": 0.0,
            "speaker_scale": float(speaker_scale),
            "language": lang_tag,
            **(extra_meta or {}),
        }
        (save_dir / "ode_schedule.json").write_text(json.dumps(meta, indent=2, ensure_ascii=False), encoding="utf-8")
        return save_dir

    def batch_iter():
        ep = 0
        while True:
            ep += 1
            train_loader.set_epoch(ep)
            for rb in train_loader:
                if int(rb["input_ids"].size(0)) > 0:
                    yield rb

    biter = batch_iter()

    def sel_score(m: dict[str, Any]) -> float:
        if lang == "ja":
            # utmos22_strong is English-trained (penalizes expressive high-F0 anime/VTuber speech!);
            # weight SpkSim, reading CER, and emotion F0 spread strongly so Marine stays 100% expressive!
            return (
                0.30 * float(m["utmos"])
                + 0.30 * float(m["bigvgan"])
                + 4.0 * float(m["spk_sim"])
                - 4.0 * max(0.0, float(m["cer"]) - 0.030)
                + 0.005 * min(60.0, float(m.get("emo_f0_gap", 0.0)))
            )
        return (
            0.45 * float(m["utmos"])
            + 0.45 * float(m["bigvgan"])
            + 3.5 * float(m["spk_sim"])
            - 4.0 * max(0.0, float(m["cer"]) - 0.025)
        )

    init_live = eval_live(ema_dit, save_prefix="step000", seeds=(42, 100))
    print(f"  ==> [V4.5 NFE3 STEP-0 LIVE] {init_live}", flush=True)
    best_sel = sel_score(init_live)
    best_step = 0
    best_metrics = dict(init_live)
    save_checkpoint(ema_dit, "best_utmos", {"best_step": 0, "live_metrics": init_live})

    # Phase 0: 12->3 Shifted Multi-Step ODE Chord Trajectory Distillation + PE Alignment!
    # Supervises ALL 3 student steps (t0->t4, t4->t8, t8->t12) directly against the exact 12-step
    # shifted Base teacher trajectory (same recipe that gave TGR 3.80 / 0.87 BEFORE DMD2 even starts!).
    if warmstart_steps > 0:
        grid_12 = v3.shifted_grid(12, shift)  # 4 substeps per student step -> exact match to grid_3!
        substeps = 4
        frame_w_ws = torch.tensor([1.2, 1.0, 1.0, 1.1], device=device, dtype=torch.float32)
        frame_w_ws = frame_w_ws / frame_w_ws.mean()

        def _pseudo_huber(err: torch.Tensor, c: float = 0.04) -> torch.Tensor:
            return torch.sqrt(err * err + c * c) - c

        print(f"\n  [Phase 0] 12->3 Shifted Chord Trajectory Pre-Distillation ({warmstart_steps} steps, grad_accum=2, lr=8e-5->4e-6)...", flush=True)
        opt_ws = torch.optim.AdamW(gen_params, lr=8.0e-5, betas=(0.9, 0.99), weight_decay=0.005)
        sched_ws = torch.optim.lr_scheduler.LambdaLR(opt_ws, make_cos(warmstart_steps, 30, 0.05))
        t_ws = time.time()
        ws_acc = {"k0": 0.0, "k1": 0.0, "k2": 0.0, "std": 0.0, "pe_cos": 0.0, "n": 0}
        for wi in range(1, warmstart_steps + 1):
            opt_ws.zero_grad(set_to_none=True)
            # Smoothly ramp on-policy student rollout 0.0 -> 0.50 over steps 100..260 (never starve k=0!)
            on_pol_p = 0.0 if wi < 100 else min(0.50, 0.50 * (wi - 100) / 160.0)
            for _ in range(2):
                cond = prep_cond(next(biter))
                B = cond["B"]
                w = cond["w_flat"]; ws = w.sum().clamp(min=1e-6); act = w > 0.5
                lat_pfx = cond["latents_norm"]
                z0 = torch.randn_like(lat_pfx) * float(noise_temp)

                # Exact 12-step teacher trajectory saving checkpoints at indices 0, 4, 8, 12!
                t_ckpts_seq = [z0]
                x_t = z0
                with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
                    for ti in range(12):
                        tv = torch.full((B,), float(grid_12[ti]), device=device, dtype=torch.float32)
                        vp = run_dit_once(real_dit, cond["hid_fm"], lat_pfx, cond["latent_lengths"], cond["output_span_mask"], cond["zero_cfg"], x_t, tv, cond["xvec_cond"])
                        x_t = x_t + (grid_12[ti + 1] - grid_12[ti]) * scatter_patch_to_seq(vp, lat_pfx.shape, cond["output_span_mask"], cond["latent_lengths"])
                        if (ti + 1) % substeps == 0:
                            t_ckpts_seq.append(x_t)

                # 3-step student chord matching (EXACT vast_distill_dit_v2 recipe: detached on-policy + 1/dt_k velocity scaling!)
                use_on_pol = (random.random() < on_pol_p)
                x_s = z0
                loss_steps = []
                step_mses = [0.0, 0.0, 0.0]
                std_last = 0.0
                for k in range(3):
                    t0_s, t1_s = grid_3[k], grid_3[k + 1]
                    dt_k = t1_s - t0_s
                    x_in = x_s.detach() if (use_on_pol and k > 0) else t_ckpts_seq[k]
                    tv = torch.full((B,), float(t0_s), device=device, dtype=torch.float32)
                    def _cs(xin, tvv):
                        with torch.autocast("cuda", dtype=torch.bfloat16):
                            return run_dit_once(student_dit, cond["hid_fm"], lat_pfx, cond["latent_lengths"], cond["output_span_mask"], cond["zero_cfg"], xin, tvv, cond["xvec_cond"])
                    vp = checkpoint(_cs, x_in, tv, use_reentrant=False)
                    x_next_seq = x_in + dt_k * scatter_patch_to_seq(vp, lat_pfx.shape, cond["output_span_mask"], cond["latent_lengths"])
                    x_s = x_next_seq
                    p_x = extract_out_patches(x_next_seq, cond["output_span_mask"], cond["latent_lengths"])
                    t_x = extract_out_patches(t_ckpts_seq[k + 1], cond["output_span_mask"], cond["latent_lengths"]).detach()

                    err = p_x - t_x
                    per_mse = (err.pow(2).mean(dim=-1) * frame_w_ws.view(1, 4)).mean(dim=-1)
                    per_hub = (_pseudo_huber(err, 0.04).mean(dim=-1) * frame_w_ws.view(1, 4)).mean(dim=-1)
                    intra = ((p_x[:, 1:] - p_x[:, :-1]) - (t_x[:, 1:] - t_x[:, :-1])).pow(2).mean(dim=(1, 2))
                    l_mse = (per_mse * w).sum() / ws
                    l_hub = (per_hub * w).sum() / ws
                    l_intra = (intra * w).sum() / ws
                    l_std = l_mse.new_zeros(())
                    if k == 2 and act.any():
                        pa, ta = p_x[act], t_x[act]
                        l_std = F.mse_loss(pa.reshape(-1, 128).std(dim=0), ta.reshape(-1, 128).std(dim=0)) + F.mse_loss(pa.pow(2).mean(dim=(1, 2)).sqrt(), ta.pow(2).mean(dim=(1, 2)).sqrt())
                        std_last = float(l_std.item())
                    step_mses[k] = float(l_mse.item())
                    # Critical: weight each step by 1 / max(dt_k, 0.12) so early small-dt steps (k=0, dt=0.167) aren't 11x starved!
                    inv_dt = 1.0 / max(dt_k, 0.12)
                    sw = (1.35 * inv_dt) if k == 2 else inv_dt
                    loss_steps.append(sw * (l_mse + 0.5 * l_hub + 0.35 * l_intra) + (0.35 * l_std if k == 2 else 0.0))

                loss_pe_ws = loss_steps[0].new_zeros(())
                cos_pe_val = 0.0
                if act.any():
                    full_stud_raw = base.core.io_helper.denormalize(merge_student_into_full_seq(x_s, cond))
                    full_teach_raw = base.core.io_helper.denormalize(merge_student_into_full_seq(t_ckpts_seq[-1], cond)).detach()
                    with torch.autocast("cuda", dtype=torch.bfloat16):
                        pe_s = base.core.patch_encoder(full_stud_raw.to(torch.bfloat16), x_lens=cond["latent_lengths"])
                        with torch.no_grad():
                            pe_t = base.core.patch_encoder(full_teach_raw.to(torch.bfloat16), x_lens=cond["latent_lengths"])
                    ps_a = extract_out_pe(pe_s.float(), cond["output_span_mask"], cond["latent_lengths"])[act]
                    pt_a = extract_out_pe(pe_t.float(), cond["output_span_mask"], cond["latent_lengths"])[act].detach()
                    cos_pe = F.cosine_similarity(ps_a, pt_a, dim=-1).mean()
                    cos_pe_val = float(cos_pe.item())
                    loss_pe_ws = 0.25 * F.mse_loss(ps_a, pt_a) + 1.0 * (1.0 - cos_pe)

                tot_ws = (sum(loss_steps) / 3.0) + 0.40 * loss_pe_ws
                (tot_ws / 2.0).backward()
                ws_acc["k0"] += step_mses[0]; ws_acc["k1"] += step_mses[1]; ws_acc["k2"] += step_mses[2]
                ws_acc["std"] += std_last; ws_acc["pe_cos"] += cos_pe_val; ws_acc["n"] += 1

            torch.nn.utils.clip_grad_norm_(gen_params, 1.0)
            opt_ws.step()
            sched_ws.step()
            cur_ema_ws = min(0.99, (1.0 + wi) / (10.0 + wi))
            with torch.no_grad():
                for pe_p, ps_p in zip(ema_dit.parameters(), student_dit.parameters()):
                    pe_p.mul_(cur_ema_ws).add_(ps_p, alpha=1.0 - cur_ema_ws)

            if wi in (1, 50) or wi % 100 == 0 or wi == warmstart_steps:
                n = max(1, ws_acc["n"])
                print(
                    f"    [PreDistill 12->3 {wi:3d}/{warmstart_steps}] k0={ws_acc['k0']/n:.4f} k1={ws_acc['k1']/n:.4f} k2={ws_acc['k2']/n:.4f} "
                    f"std_l={ws_acc['std']/n:.4f} pe_cos={ws_acc['pe_cos']/n:.4f} lr={sched_ws.get_last_lr()[0]:.1e} ({(time.time()-t_ws)/60:.1f}m)",
                    flush=True,
                )
                ws_acc = {"k0": 0.0, "k1": 0.0, "k2": 0.0, "std": 0.0, "pe_cos": 0.0, "n": 0}
            if wi in (225, warmstart_steps):
                ws_live = eval_live(ema_dit, save_prefix=f"ws{wi:03d}", seeds=(42, 100))
                print(f"  ==> [V4.5 NFE3 PRE-DISTILL LIVE st {wi}] {ws_live}", flush=True)
                if sel_score(ws_live) > best_sel:
                    best_sel = sel_score(ws_live); best_metrics = dict(ws_live); best_step = 0
                    save_checkpoint(ema_dit, "best_utmos", {"best_step": 0, "post_ws_step": wi, "live_metrics": ws_live})
        # Start DMD2 student from the clean EMA pre-distilled checkpoint!
        student_dit.load_state_dict(ema_dit.state_dict())

    # Phase A: Critic Warmup
    print(f"\n  [Phase A] Warming up fake_dit + Teacher-LADD ({warmup_critic} steps)...", flush=True)
    t_w = time.time()
    wm = {"fake_fm": 0.0, "d_loss": 0.0, "d_r": 0.0, "d_f": 0.0}
    for ci in range(1, warmup_critic + 1):
        cm = critic_update_step(prep_cond(next(biter)), step_sched=False)
        for k in wm:
            wm[k] += cm[k]
        if ci in (1, 30, warmup_critic):
            div = 1 if ci == 1 else (29 if ci == 30 else max(1, warmup_critic - 30))
            print(f"    [Critic Warmup {ci:2d}/{warmup_critic}] fake_fm={wm['fake_fm']/div:.4f} ladd={wm['d_loss']/div:.3f} ({wm['d_r']/div:+.2f}/{wm['d_f']/div:+.2f}) ({time.time()-t_w:.0f}s)", flush=True)
            wm = {k: 0.0 for k in wm}

    # Phase B: Main V4.5 True-Voice Training
    print(f"\n  [Phase B] Main V4.5 True-Voice DMD2 + Teacher-LADD + PE-FM ({gen_steps} steps)...", flush=True)
    t0 = time.time()
    history = [{"step": 0, **init_live}]
    log_acc = {"dmd_m": 0.0, "pe_cos": 0.0, "std_r": 0.0, "fake_fm": 0.0, "d_loss": 0.0, "d_r": 0.0, "d_f": 0.0}
    log_cnt = 0

    for g_step in range(1, gen_steps + 1):
        c_sum = {"fake_fm": 0.0, "d_loss": 0.0, "d_r": 0.0, "d_f": 0.0}
        for _ in range(critic_per_gen):
            cm = critic_update_step(prep_cond(next(biter)), step_sched=True)
            for k in c_sum:
                c_sum[k] += cm[k] / float(critic_per_gen)

        opt_gen.zero_grad(set_to_none=True)
        for p in list(ladd_disc.parameters()) + fake_params:
            p.requires_grad_(False)

        g_dmd_m = g_pecos = g_stdr = 0.0
        for _ in range(grad_accum):
            cond = prep_cond(next(biter))
            B = cond["B"]
            w = cond["w_flat"]; ws = w.sum().clamp(min=1e-6); act = w > 0.5
            lat_pfx = cond["latents_norm"]
            x1_fake_seq, x1_fake_p, x1_0_p, z0_used = rollout_student(cond, lat_pfx, require_grad=True)

            t_dmd = torch.empty((B,), device=device, dtype=torch.float32).uniform_(0.12, 0.92)
            eps_d = torch.randn_like(cond["latents_norm"])
            x_t_grad = (1.0 - t_dmd.view(B, 1, 1)) * eps_d + t_dmd.view(B, 1, 1) * x1_fake_seq
            x_t_det = x_t_grad.detach()
            x_t_p = extract_out_patches(x_t_det, cond["output_span_mask"], cond["latent_lengths"])
            t_p = expand_batch_t_to_patches(t_dmd, cond["output_span_mask"])

            with torch.autocast("cuda", dtype=torch.bfloat16):
                v_real_p, fake_feats = run_real_dit_with_ladd_feats(
                    cond["hid_fm"], lat_pfx, cond["latent_lengths"], cond["output_span_mask"], cond["zero_cfg"],
                    x_t_grad, t_dmd, cond["xvec_cond"], use_ckpt=True,
                )
            v_real_p = v_real_p.detach()
            with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
                v_fake_p = run_dit_once(fake_dit, cond["hid_fm"], lat_pfx, cond["latent_lengths"], cond["output_span_mask"], cond["zero_cfg"], x_t_det, t_dmd, cond["xvec_cond"])

            # A. DMD2 Score Matching
            x1_real_est = x_t_p + (1.0 - t_p) * v_real_p
            x1_fake_est = x_t_p + (1.0 - t_p) * v_fake_p
            diff = x1_fake_est - x1_real_est
            denom = (x1_fake_p.detach() - x1_real_est).abs().mean(dim=(1, 2), keepdim=True).clamp(min=0.08)
            grad_dmd = (diff / denom).clamp(-3.0, 3.0)
            target_dmd = (x1_fake_p - grad_dmd).detach()
            loss_dmd = 0.5 * ((x1_fake_p - target_dmd).pow(2).mean(dim=(1, 2)) * w).sum() / ws

            # B. Teacher-LADD Generator Loss
            loss_gan = -sum(lg.mean() for lg in ladd_disc([f[act] for f in fake_feats])) / float(len(tap_layers)) if act.any() else loss_dmd.new_zeros(())

            # C. Same-z0 10-step Teacher Rollout for PE FM + Low-Freq Anchor + Per-Channel Mean/Std Pinning
            x1_t_seq, x1_t_p = rollout_teacher_same_z0(cond, lat_pfx, z0_used)

            loss_pe = loss_dmd.new_zeros(())
            if act.any():
                full_stud_raw = base.core.io_helper.denormalize(merge_student_into_full_seq(x1_fake_seq, cond))
                full_teach_raw = base.core.io_helper.denormalize(merge_student_into_full_seq(x1_t_seq, cond)).detach()
                with torch.autocast("cuda", dtype=torch.bfloat16):
                    pe_stud_full = base.core.patch_encoder(full_stud_raw.to(torch.bfloat16), x_lens=cond["latent_lengths"])
                    with torch.no_grad():
                        pe_teach_full = base.core.patch_encoder(full_teach_raw.to(torch.bfloat16), x_lens=cond["latent_lengths"])
                ps_a = extract_out_pe(pe_stud_full.float(), cond["output_span_mask"], cond["latent_lengths"])[act]
                pt_a = extract_out_pe(pe_teach_full.float(), cond["output_span_mask"], cond["latent_lengths"])[act].detach()
                cos_pe = F.cosine_similarity(ps_a, pt_a, dim=-1).mean()
                loss_pe = 0.25 * F.mse_loss(ps_a, pt_a) + 1.0 * (1.0 - cos_pe)
                g_pecos += float(cos_pe.item()) / float(grad_accum)

            l_mf = ((x1_fake_p.mean(dim=1) - x1_t_p.mean(dim=1)).pow(2).mean(dim=-1) * w).sum() / ws
            l_m0 = ((x1_0_p.mean(dim=1) - x1_t_p.mean(dim=1)).pow(2).mean(dim=-1) * w).sum() / ws
            loss_manc = l_mf + 0.35 * l_m0

            loss_std = loss_dmd.new_zeros(())
            if act.any():
                p_act = x1_fake_p[act]; r_act = x1_t_p[act].detach()
                g_stdr += float((p_act.std() / (r_act.std() + 1e-6)).item()) / float(grad_accum)
                p_flat, r_flat = p_act.reshape(-1, 128), r_act.reshape(-1, 128)
                loss_std = (
                    F.mse_loss(p_flat.std(dim=0), r_flat.std(dim=0))
                    + 1.0 * F.mse_loss(p_flat.mean(dim=0), r_flat.mean(dim=0))
                    + 0.5 * F.mse_loss(p_act.pow(2).mean(dim=(1, 2)).sqrt(), r_act.pow(2).mean(dim=(1, 2)).sqrt())
                )

            tot_g = loss_dmd + gan_weight * loss_gan + pe_weight * loss_pe + mean_anchor_weight * loss_manc + std_weight * loss_std
            (tot_g / float(grad_accum)).backward()
            g_dmd_m += float(diff.abs().mean().item()) / float(grad_accum)

        torch.nn.utils.clip_grad_norm_(gen_params, 1.0)
        opt_gen.step()
        sched_gen.step()
        for p in list(ladd_disc.parameters()) + fake_params:
            p.requires_grad_(True)

        cur_ema = min(0.985, (1.0 + g_step) / (10.0 + g_step))
        with torch.no_grad():
            for pe_p, ps_p in zip(ema_dit.parameters(), student_dit.parameters()):
                pe_p.mul_(cur_ema).add_(ps_p, alpha=1.0 - cur_ema)

        log_acc["dmd_m"] += g_dmd_m; log_acc["pe_cos"] += g_pecos; log_acc["std_r"] += g_stdr
        log_acc["fake_fm"] += c_sum["fake_fm"]; log_acc["d_loss"] += c_sum["d_loss"]
        log_acc["d_r"] += c_sum["d_r"]; log_acc["d_f"] += c_sum["d_f"]; log_cnt += 1

        if g_step in (1, 10, 20) or g_step % 40 == 0 or g_step == gen_steps:
            el = time.time() - t0
            eta = (el / g_step) * (gen_steps - g_step)
            a = {k: v / max(1, log_cnt) for k, v in log_acc.items()}
            print(
                f"  [V4.5 {target_name} st {g_step:3d}/{gen_steps}] dmd={a['dmd_m']:.3f} pe_cos={a['pe_cos']:.4f} "
                f"std_r={a['std_r']:.3f} f_fm={a['fake_fm']:.3f} ladd={a['d_loss']:.2f}({a['d_r']:+.2f}/{a['d_f']:+.2f}) "
                f"({el/60:.1f}m, ETA {eta/60:.1f}m)",
                flush=True,
            )
            log_acc = {k: 0.0 for k in log_acc}; log_cnt = 0

        if g_step % eval_every == 0 or g_step == gen_steps:
            live_m = eval_live(ema_dit, save_prefix=f"step{g_step:03d}", seeds=(42, 100))
            history.append({"step": g_step, **live_m})
            sc = sel_score(live_m)
            mark = ""
            if sc > best_sel:
                best_sel = sc; best_step = g_step; best_metrics = dict(live_m)
                save_checkpoint(ema_dit, "best_utmos", {"best_step": g_step, "live_metrics": live_m})
                mark = " *** NEW BEST ***"
            print(f"  ==> [V4.5 {target_name} LIVE st {g_step}] {live_m}{mark}", flush=True)

    # Final 3-seed benchmark on best_utmos
    best_tmp = DotsTtsModel.from_pretrained(str(best_model_dir))
    best_dit = copy.deepcopy(best_tmp.core.velocity_field_predictor)
    del best_tmp
    torch.cuda.empty_cache()

    bench_final = eval_live(best_dit, save_prefix="final3seed", seeds=(42, 100, 200))
    print(f"==> [V4.5 {target_name} 3-SEED FINAL (step {best_step})]: {bench_final}", flush=True)
    (out_dir / "summary_v45_nfe3.json").write_text(
        json.dumps({"target": target_name, "best_step": best_step, "best_metrics": best_metrics, "bench_3seed": bench_final, "history": history, "elapsed_s": round(time.time() - t0, 1)}, indent=2, ensure_ascii=False),
        encoding="utf-8",
    )

    del base, real_dit, fake_dit, student_dit, ema_dit, ladd_disc, vocos_eval, utmos_model, whisper_model
    torch.cuda.empty_cache()
    return best_model_dir


# ---------------------------------------------------------------------------
# Stage 4: Voice-Specialized Vocos48kV4 (warm-start from Vocos48kV3 + Student-Latent BigVGAN Bridge)
# ---------------------------------------------------------------------------


class _VoiceVocosDataset(Dataset):
    def __init__(self, real_items: list[dict], bridge_items: list[dict], crop_frames: int = 32, virtual_size: int = 40000):
        self.real_items = [r for r in real_items if r["latents_fp16"].size(1) >= crop_frames + 2]
        self.bridge_items = [r for r in bridge_items if r["T"] >= crop_frames + 2]
        self.crop_frames = crop_frames
        self.hop_size = 1920
        self.crop_samples = crop_frames * self.hop_size
        self.virtual_size = virtual_size

    def __len__(self) -> int:
        return self.virtual_size

    def __getitem__(self, idx: int):
        use_bridge = bool(self.bridge_items) and (random.random() < 0.45)
        if use_bridge:
            rec = self.bridge_items[random.randint(0, len(self.bridge_items) - 1)]
            z_all = torch.load(rec["lat_pt"], map_location="cpu", weights_only=True).float()  # [128, T]
            sf0 = random.randint(0, z_all.size(1) - self.crop_frames)
            z = z_all[:, sf0 : sf0 + self.crop_frames]
            audio_p = rec["audio"]
        else:
            rec = self.real_items[random.randint(0, len(self.real_items) - 1)]
            z_all = rec["latents_fp16"].float()  # [256, T]
            sf0 = random.randint(0, z_all.size(1) - self.crop_frames)
            m_q, logs_q = z_all[:, sf0 : sf0 + self.crop_frames].chunk(2, dim=0)
            z = m_q if random.random() < 0.55 else (m_q + torch.randn_like(m_q) * (0.6 * torch.exp(logs_q)))
            if random.random() < 0.20:
                z = z + torch.randn_like(z) * (0.02 * z.std().clamp(min=0.1))
            audio_p = rec["audio_path"]

        start_s = sf0 * self.hop_size
        wav, _ = sf.read(audio_p, start=start_s, stop=start_s + self.crop_samples, dtype="float32")
        if wav.ndim > 1:
            wav = wav.mean(axis=1)
        if len(wav) < self.crop_samples:
            wav = np.pad(wav, (0, self.crop_samples - len(wav)))
        return z, torch.from_numpy(wav[: self.crop_samples].copy()).unsqueeze(0)


def run_stage_vocos_v4(
    target_name: str,
    cfg: dict[str, Any],
    steps: int = 2400,
    disc_burnin: int = 200,
    n_bridge: int = 100,
    eval_every: int = 400,
) -> Path:
    wdir = Path(cfg["work_dir"])
    v45_dir = wdir / "dit_v45_nfe3" / "best_utmos" / "model"
    out_dir = wdir / "vocos_v4"
    best_vocos_dir = out_dir / "best"
    if (out_dir / "summary_vocos_v4.json").is_file() and (best_vocos_dir / "vocos_48k_v2.safetensors").is_file():
        print(f"[Stage 4] Reusing completed Vocos48kV4 at {best_vocos_dir}", flush=True)
        return best_vocos_dir

    device = "cuda"
    torch.backends.cuda.matmul.allow_tf32 = True
    torch.backends.cudnn.benchmark = True
    seed_everything(42)
    out_dir.mkdir(parents=True, exist_ok=True)
    bridge_dir = out_dir / "bridge_cache"
    bridge_dir.mkdir(parents=True, exist_ok=True)
    bridge_idx_p = bridge_dir / "bridge_index.json"
    eval_cache_p = bridge_dir / "eval_nfe3_latents.pt"

    lang_tag = cfg["lang_tag"]
    speaker_scale = float(cfg["speaker_scale"])
    grid_3 = v3.shifted_grid(3, 0.40)

    # 1. Load Stage 0 cached real AudioVAE latents (0s re-encoding!)
    real_train, real_val = [], []
    for p in sorted((wdir / "latents_cache" / "train").glob("shard_*.pt")):
        real_train.extend(torch.load(p, map_location="cpu", weights_only=False))
    for p in sorted((wdir / "latents_cache" / "val").glob("shard_*.pt")):
        real_val.extend(torch.load(p, map_location="cpu", weights_only=False))
    print(f"[Stage 4 VocosV4 {target_name}] Loaded {len(real_train)} train + {len(real_val)} val real latents", flush=True)

    # 2. Generate 100 V4.5 NFE=3 student-latent + BigVGAN Oracle bridge pairs + 2-seed eval cache!
    if not bridge_idx_p.is_file() or not eval_cache_p.is_file():
        print(f"[Stage 4] Generating {n_bridge} V4.5 NFE=3 student-latent BigVGAN bridge pairs + eval latents ...", flush=True)
        t_b = time.time()
        mod = DotsTtsModel.from_pretrained(str(v45_dir)).to(device).eval()
        mod.core.llm.to(torch.bfloat16)
        mod.core.patch_encoder.to(torch.bfloat16)
        mod.core.velocity_field_predictor.to(torch.bfloat16)
        vae_inf = VocoderInference(mod.vocoder.float().eval())

        _install_shifted_euler_runner(3, 0.40, 0.95)
        mod.set_optimize(False, max_sequence_length=2048)

        rt = object.__new__(DotsTtsRuntime)
        rt.model = mod; rt.pretrained_path = str(v45_dir); rt.device = device
        rt.sample_rate = 48000; rt.precision = "bfloat16"; rt.optimize = False
        rt.max_generate_length = 512; rt.max_sequence_length = 2048; rt.vocoder_merge_steps = 4
        anc_wav = str(v45_dir / "anchors" / "master_anchor.wav")
        anc_txt = (v45_dir / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()

        # Eval latents (2 seeds x all eval_prompts)
        eval_items = []
        with torch.no_grad():
            for sb in (42, 100):
                for idx, (pk, txt) in enumerate(cfg["eval_prompts"].items()):
                    seed_everything(sb + idx)
                    prep = rt._prepare_inputs(text=txt, prompt_audio_path=anc_wav, prompt_text=anc_txt, language=lang_tag, normalize_text=False, template_name=None)
                    lat = torch.cat(list(mod._generate_latents_stream(prep, precision="bfloat16", ode_method="euler", num_steps=3, guidance_scale=0.0, speaker_scale=speaker_scale)), dim=1)
                    eval_items.append({"pk": pk, "seed": sb, "lat": lat.half().cpu()})
        torch.save(eval_items, eval_cache_p)

        # Student-latent BigVGAN bridge pairs from training texts!
        tr_meta = [json.loads(l) for l in (wdir / "dataset" / "train_meta.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
        rng = random.Random(2026)
        cands = [r for r in tr_meta if 4.5 <= float(r.get("duration_s", 0.0)) <= 14.0]
        rng.shuffle(cands)
        bridge_recs = []
        with torch.no_grad():
            for bi, r in enumerate(cands[:n_bridge]):
                seed_everything(1000 + bi)
                raw_t = b28._clean_text(r["text"], lang_tag)
                if target_name == "ja_marine" and r.get("emotion") in b28.EMOTION_TAGS and (bi % 2 == 0):
                    raw_t = f"<{r['emotion']}>{raw_t}"
                prep = rt._prepare_inputs(text=raw_t, prompt_audio_path=anc_wav, prompt_text=anc_txt, language=lang_tag, normalize_text=False, template_name=None)
                lat = torch.cat(list(mod._generate_latents_stream(prep, precision="bfloat16", ode_method="euler", num_steps=3, guidance_scale=0.0, speaker_scale=speaker_scale)), dim=1)
                if lat.size(1) < 36:
                    continue
                wbv = vae_inf.decode_latents(lat.to(device).float()).squeeze().float().cpu().numpy()
                lp = bridge_dir / f"br_{bi:03d}.pt"
                wp = bridge_dir / f"br_{bi:03d}.wav"
                torch.save(lat.squeeze(0).transpose(0, 1).half().cpu().contiguous(), lp)  # [128, T]
                sf.write(str(wp), wbv, 48000, subtype="PCM_16")
                bridge_recs.append({"lat_pt": str(lp), "audio": str(wp), "T": int(lat.size(1))})
                if (bi + 1) % 25 == 0:
                    print(f"  [Bridge] {bi+1}/{n_bridge} ({time.time()-t_b:.1f}s)", flush=True)
        bridge_idx_p.write_text(json.dumps(bridge_recs), encoding="utf-8")
        del mod, vae_inf
        torch.cuda.empty_cache()
    else:
        bridge_recs = json.loads(bridge_idx_p.read_text(encoding="utf-8"))
        eval_items = torch.load(eval_cache_p, map_location="cpu", weights_only=False)

    # 3. Warm-start from universal multilingual Vocos48kV3 (n_fft=960)
    src_vocos_dir = Path("/workspace/vocos_v3_multi")
    vcfg = Vocos48kV2Config.from_dict(json.loads((src_vocos_dir / "vocos_48k_v2_config.json").read_text(encoding="utf-8")))
    gen = Vocos48kV2(vcfg).to(device)
    gen.load_state_dict(load_file(str(src_vocos_dir / "vocos_48k_v2.safetensors"), device="cpu"), strict=True)
    sdiff = check_streaming_equiv(gen, device)
    assert sdiff < 1e-4, f"Streaming parity broken: {sdiff}"
    print(f"[VocosV4] Warm-started from multilingual Vocos48kV3 (streaming max_diff={sdiff:.2e})", flush=True)

    ema_gen = copy.deepcopy(gen).eval()
    for p in ema_gen.parameters():
        p.requires_grad_(False)

    mpd = MultiPeriodDiscriminator48k().to(device)
    mbstft = MultiBandComplexSTFTDiscriminator().to(device)
    spec_loss_fn = MultiResMelSTFTConsistencyLoss(sample_rate=48000, n_fft_head=vcfg.n_fft, hop_head=vcfg.hop_length).to(device)
    utmos_model = torch.hub.load("tarepan/SpeechMOS:v1.2.0", "utmos22_strong", trust_repo=True).to(device).eval()
    for p in utmos_model.parameters():
        p.requires_grad_(False)

    val_lats = [r["latents_fp16"].float()[:128, :].transpose(0, 1).unsqueeze(0) for r in real_val[:20]]

    def score_u_np(wav_48k: np.ndarray) -> float:
        w = v3.norm_lufs(wav_48k)
        w16 = librosa.resample(w, orig_sr=48000, target_sr=16000)
        with torch.no_grad():
            return float(utmos_model(torch.from_numpy(w16).unsqueeze(0).to(device), 16000).item())

    def eval_vocos(m_eval: Vocos48kV2) -> dict[str, float]:
        m_eval.eval()
        with torch.no_grad():
            u_or = [score_u_np(m_eval.decode_latents(z.to(device).float()).squeeze().cpu().numpy()) for z in val_lats]
            u_st = [score_u_np(m_eval.decode_latents(it["lat"].to(device).float()).squeeze().cpu().numpy()) for it in eval_items]
        m_or = round(float(np.mean(u_or)), 3)
        m_st = round(float(np.mean(u_st)), 3)
        return {"nfe3": m_st, "oracle": m_or, "score": round(0.75 * m_st + 0.25 * m_or, 4)}

    def save_vdir(m_save: Vocos48kV2, dst: Path) -> None:
        dst.mkdir(parents=True, exist_ok=True)
        save_file({k: v.detach().float().cpu().contiguous() for k, v in m_save.state_dict().items()}, str(dst / "vocos_48k_v2.safetensors"))
        (dst / "vocos_48k_v2_config.json").write_text(json.dumps(m_save.config.to_dict(), indent=2), encoding="utf-8")
        shutil.copy2("/opt/mini_mf/vocos_48k_v2.py", str(dst / "vocos_48k_v2.py"))

    m0 = eval_vocos(ema_gen)
    print(f"==> [VocosV4 {target_name} STEP 0 BASELINE (VocosV3)] {m0}", flush=True)
    best_score, best_m, best_step = m0["score"], dict(m0), 0
    save_vdir(ema_gen, best_vocos_dir)

    train_ds = _VoiceVocosDataset(real_train, bridge_recs, crop_frames=32, virtual_size=steps * 16 * 2)
    train_loader = DataLoader(train_ds, batch_size=16, shuffle=True, num_workers=4, pin_memory=True, drop_last=True, persistent_workers=True)
    lit = iter(train_loader)

    def next_b():
        nonlocal lit
        try:
            return next(lit)
        except StopIteration:
            lit = iter(train_loader)
            return next(lit)

    opt_d = torch.optim.AdamW(list(mpd.parameters()) + list(mbstft.parameters()), lr=1.5e-4, betas=(0.8, 0.99), weight_decay=1e-4)
    gen.eval()
    for bi in range(1, disc_burnin + 1):
        z, y = next_b()
        z, y = z.to(device, non_blocking=True), y.to(device, non_blocking=True)
        with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
            y_hat, _ = gen.forward_with_spec(z)
        opt_d.zero_grad(set_to_none=True)
        with torch.autocast("cuda", dtype=torch.bfloat16):
            mr, mg, _, _ = mpd(y, y_hat.detach())
            sr, sg, _, _ = mbstft(y, y_hat.detach())
            ld = discriminator_hinge_loss(mr, mg) + discriminator_hinge_loss(sr, sg)
        ld.backward()
        torch.nn.utils.clip_grad_norm_(list(mpd.parameters()) + list(mbstft.parameters()), 5.0)
        opt_d.step()
        if bi in (100, disc_burnin):
            print(f"  [VocosV4 D-burnin {bi}/{disc_burnin}] loss_d={ld.item():.3f}", flush=True)

    opt_g = torch.optim.AdamW(gen.parameters(), lr=1.2e-4, betas=(0.8, 0.99), weight_decay=1e-4)
    cos_fn = lambda st: (st + 1) / 150.0 if st < 150 else 0.08 + 0.92 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, (st - 150) / max(1, steps - 150))))
    sched_g = torch.optim.lr_scheduler.LambdaLR(opt_g, cos_fn)
    sched_d = torch.optim.lr_scheduler.LambdaLR(opt_d, cos_fn)

    t0 = time.time()
    history = [{"step": 0, **m0}]
    for st in range(1, steps + 1):
        gen.train()
        z, y = next_b()
        z, y = z.to(device, non_blocking=True), y.to(device, non_blocking=True)
        with torch.autocast("cuda", dtype=torch.bfloat16):
            y_hat, pspec = gen.forward_with_spec(z)

        opt_d.zero_grad(set_to_none=True)
        with torch.autocast("cuda", dtype=torch.bfloat16):
            mr, mg, _, _ = mpd(y, y_hat.detach())
            sr, sg, _, _ = mbstft(y, y_hat.detach())
            ld = discriminator_hinge_loss(mr, mg) + discriminator_hinge_loss(sr, sg)
        ld.backward()
        torch.nn.utils.clip_grad_norm_(list(mpd.parameters()) + list(mbstft.parameters()), 5.0)
        opt_d.step()
        sched_d.step()

        opt_g.zero_grad(set_to_none=True)
        ml, sl, cl = spec_loss_fn(y_hat, y, pspec)
        with torch.autocast("cuda", dtype=torch.bfloat16):
            _, mg, mfr, mfg = mpd(y, y_hat)
            _, sg, sfr, sfg = mbstft(y, y_hat)
            l_adv = generator_hinge_loss(mg) + generator_hinge_loss(sg)
            l_fm = 2.0 * (feature_matching_loss(mfr, mfg) + feature_matching_loss(sfr, sfg))
        lg = 45.0 * ml + 15.0 * sl + 10.0 * cl + l_adv + l_fm
        lg.backward()
        torch.nn.utils.clip_grad_norm_(gen.parameters(), 5.0)
        opt_g.step()
        sched_g.step()

        with torch.no_grad():
            for pe_p, ps_p in zip(ema_gen.parameters(), gen.parameters()):
                pe_p.mul_(0.996).add_(ps_p, alpha=0.004)

        if st % 400 == 0 or st == steps:
            m = eval_vocos(ema_gen)
            history.append({"step": st, **m})
            mark = ""
            if m["score"] > best_score:
                best_score, best_m, best_step = m["score"], dict(m), st
                save_vdir(ema_gen, best_vocos_dir)
                mark = " *** NEW BEST ***"
            print(f"  [VocosV4 {target_name} st {st:4d}/{steps}] {m} ({(time.time()-t0)/60:.1f}m){mark}", flush=True)

    # Verify streaming equivalence of final best Vocos48kV4
    best_v = Vocos48kV2.from_pretrained(str(best_vocos_dir), device=device).eval()
    sdiff_f = check_streaming_equiv(best_v, device)
    assert sdiff_f < 1e-4, f"Final VocosV4 streaming parity broken: {sdiff_f}"
    print(f"[VocosV4 DONE] best_step={best_step} best={best_m} streaming_diff={sdiff_f:.2e}", flush=True)
    (out_dir / "summary_vocos_v4.json").write_text(
        json.dumps({"target": target_name, "best_step": best_step, "best": best_m, "baseline": m0, "streaming_diff": sdiff_f, "history": history, "elapsed_s": round(time.time() - t0, 1)}, indent=2),
        encoding="utf-8",
    )
    del gen, ema_gen, mpd, mbstft, utmos_model, best_v
    torch.cuda.empty_cache()
    return best_vocos_dir


# ---------------------------------------------------------------------------
# Stage 5: Unseen Stress Test + Materialize Release + Private HF Upload
# ---------------------------------------------------------------------------


def run_stage_ship(target_name: str, cfg: dict[str, Any]) -> None:
    wdir = Path(cfg["work_dir"])
    ship = SHIP_META[target_name]
    teacher_dir = wdir / "teacher"
    base_dir = wdir / "base_28l_cfg0"
    v45_dir = wdir / "dit_v45_nfe3" / "best_utmos" / "model"
    vocos_v4_dir = wdir / "vocos_v4" / "best"
    unseen_dir = wdir / "unseen_stress"
    release_dir = wdir / "release_v45_nfe3"
    unseen_dir.mkdir(parents=True, exist_ok=True)

    lang = cfg["lang"]
    lang_tag = cfg["lang_tag"]
    speaker_scale = float(cfg["speaker_scale"])
    device = "cuda"

    # 1. Materialize release directory cleanly (ZERO broken symlinks!)
    if release_dir.exists():
        shutil.rmtree(release_dir)
    release_dir.mkdir(parents=True, exist_ok=True)
    for item in v45_dir.iterdir():
        if item.name == "vocos_48k_v3":
            continue
        dst = release_dir / item.name
        if item.is_dir():
            shutil.copytree(item.resolve(), dst)
        else:
            shutil.copy2(item.resolve(), dst)
    shutil.copytree(vocos_v4_dir.resolve(), release_dir / "vocos_48k_v3")
    # Also ensure README & helper script present
    for hpy in teacher_dir.glob("*_tts.py"):
        shutil.copy2(hpy, release_dir / hpy.name)

    # 2. Unseen Stress Test: Teacher (20-pass CFG) vs Base CFG0 (NFE=20) vs V4.5 NFE=3 + Vocos48kV4!
    print(f"\n================ STAGE 5: UNSEEN STRESS TEST ({target_name}) ================", flush=True)
    vocos = Vocos48kV2.from_pretrained(str(release_dir / "vocos_48k_v3"), device=device).eval()
    utmos = torch.hub.load("tarepan/SpeechMOS:v1.2.0", "utmos22_strong", trust_repo=True).to(device).eval()
    w_mod = whisper.load_model("small", device="cuda")
    cer_fn = make_cer_scorer(lang)

    anc_wav = str(release_dir / "anchors" / "master_anchor.wav")
    anc_txt = (release_dir / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()
    aw, _ = sf.read(anc_wav, dtype="float32")
    if aw.ndim > 1:
        aw = aw.mean(axis=1)

    grid_3 = v3.shifted_grid(3, 0.40)

    def set_euler(mod_ref, steps, shift_val, nt_val):
        _install_shifted_euler_runner(steps, shift_val, nt_val)
        if hasattr(mod_ref, "_fm_dit_solvers"):
            mod_ref._fm_dit_solvers.clear()

    unseen_res = {}
    for label, mdir, steps, shift_val, nt_val, cfg_s in [
        ("base_cfg0_nfe20", base_dir, 20, 1.0, 1.00, 0.0),
        ("v45_nfe3", release_dir, 3, 0.40, 0.95, 0.0),
    ]:
        rt = DotsTtsRuntime.from_pretrained(str(mdir), precision="bfloat16", optimize=False)
        vae_inf = VocoderInference(rt.model.vocoder.float().eval())
        set_euler(rt.model, steps, shift_val, nt_val)
        with torch.no_grad():
            anc_xv = F.normalize(rt.model.xvector_extractor(torch.from_numpy(aw).to(device)[None, :]).float(), dim=-1)
        u_vc, u_bv, spks, cers = [], [], [], []
        per_p = {}
        for idx, (pk, txt) in enumerate(ship["unseen_prompts"].items()):
            seed_everything(42 + idx)
            prep = rt._prepare_inputs(text=txt, prompt_audio_path=anc_wav, prompt_text=anc_txt, language=lang_tag, normalize_text=False, template_name=None)
            with torch.no_grad():
                lats = torch.cat(list(rt.model._generate_latents_stream(prep, precision="bfloat16", ode_method="euler", num_steps=steps, guidance_scale=cfg_s, speaker_scale=speaker_scale)), dim=1).to(device).float()
                wvc = v3.norm_lufs(vocos.decode_latents(lats).squeeze().cpu().numpy())
                wbv = v3.norm_lufs(vae_inf.decode_latents(lats).squeeze().float().cpu().numpy())
                w16_v = librosa.resample(wvc, orig_sr=48000, target_sr=16000)
                w16_b = librosa.resample(wbv, orig_sr=48000, target_sr=16000)
                uv = float(utmos(torch.from_numpy(w16_v).to(device)[None, :], 16000).item())
                ub = float(utmos(torch.from_numpy(w16_b).to(device)[None, :], 16000).item())
                xv = F.normalize(rt.model.xvector_extractor(torch.from_numpy(wbv).to(device)[None, :]).float(), dim=-1)
                sim = float((xv * anc_xv).sum().item())
            wp = unseen_dir / f"{label}__{pk}.wav"
            sf.write(str(wp), wvc, 48000, subtype="PCM_16")
            hyp = w_mod.transcribe(str(wp), language=lang, fp16=True)["text"]
            cer = cer_fn(txt, hyp)
            f0m, _ = prosody_f0_med(wbv, lang)
            u_vc.append(uv); u_bv.append(ub); spks.append(sim); cers.append(cer)
            per_p[pk] = {"vocos_v4": round(uv, 3), "bigvgan": round(ub, 3), "spk_sim": round(sim, 4), "cer": round(cer, 4), "f0_med": round(f0m, 1)}
            print(f"  [{label}] {pk:18s}: vc={uv:.3f} bv={ub:.3f} sim={sim:.4f} cer={cer*100:.2f}% f0={f0m:.1f}Hz", flush=True)
        unseen_res[label] = {
            "vocos_v4": round(float(np.mean(u_vc)), 3),
            "bigvgan": round(float(np.mean(u_bv)), 3),
            "spk_sim": round(float(np.mean(spks)), 4),
            "cer_pct": round(float(np.mean(cers)) * 100.0, 2),
            "per_prompt": per_p,
        }
        print(f"==> UNSEEN MEAN [{label}]: {unseen_res[label]['vocos_v4']} vc / {unseen_res[label]['bigvgan']} bv | SpkSim={unseen_res[label]['spk_sim']} | CER={unseen_res[label]['cer_pct']}%", flush=True)

        # Save zero-PyTorch-dependency MLX anchor cache inside release_dir/anchors/master_anchor_mlx_cache.npz!
        if label == "v45_nfe3":
            seed_everything(42)
            sample_prep = rt._prepare_inputs(
                text=next(iter(ship["unseen_prompts"].values())),
                prompt_audio_path=anc_wav,
                prompt_text=anc_txt,
                language=lang_tag,
                normalize_text=False,
                template_name=None,
            )
            with torch.no_grad():
                with torch.autocast("cuda", dtype=torch.bfloat16):
                    pc = rt.model._prepare_prompt_conditioning(sample_prep["prompt_audio"], use_prompt_prefill=True, speaker_scale=speaker_scale)
                pa, _ = rt.model._prepare_prompt_audio_for_conditioning(sample_prep["prompt_audio"])
                spk = rt.model.xvector_extractor(pa[None, :].to(device).float())
            ls = torch.load(str(release_dir / "latent_stats.pt"), map_location="cpu", weights_only=False)
            l_mean = np.asarray(ls["mean"], dtype=np.float32)
            l_std = np.sqrt(np.asarray(ls["var"], dtype=np.float32))
            mlx_npz = release_dir / "anchors" / "master_anchor_mlx_cache.npz"
            np.savez(
                str(mlx_npz),
                prompt_latents_sampled=pc.prompt_latents.float().cpu().numpy().astype(np.float32),
                prompt_patches_norm=pc.prompt_patches.float().cpu().numpy().astype(np.float32),
                speaker_embedding=spk.float().cpu().numpy().astype(np.float32),
                g_cond_1p5=pc.g_cond.float().cpu().numpy().astype(np.float32),
                latent_mean=l_mean,
                latent_std=l_std,
                prompt_text=np.array(anc_txt),
                audio_span_token_ids=np.array(sorted(rt.model.core.audio_span_token_ids), dtype=np.int32),
            )
            print(f"  [MLX Cache] Saved zero-PyTorch anchor cache: {mlx_npz} ({mlx_npz.stat().st_size / 1024:.1f} KB)", flush=True)

        del rt, vae_inf
        torch.cuda.empty_cache()

    (unseen_dir / "unseen_results.json").write_text(json.dumps(unseen_res, indent=2, ensure_ascii=False), encoding="utf-8")

    # 3. Write README.md and Upload PRIVATE HF Repos (strictly asserting private=True!)
    v45_sum = json.loads((wdir / "dit_v45_nfe3" / "summary_v45_nfe3.json").read_text(encoding="utf-8"))
    voc_sum = json.loads((wdir / "vocos_v4" / "summary_vocos_v4.json").read_text(encoding="utf-8"))
    readme_md = f"""---
license: other
language:
- {lang}
tags:
- tts
- dots-tts
- 48khz
- flow-matching
- dmd2
- ladd
- nfe3
---

# {ship['title']}

Distilled `1.90B` full-28L LLM + 4L PatchEncoder + 18L `V4.5 True-Voice NFE=3` DiT + voice-specialized `Vocos48kV4` streaming vocoder, distilled from `{cfg['teacher_repo']}`.

## Verified Metrics
- **3-Seed Eval (`Vocos48kV3` during DiT training):** UTMOS `{v45_sum['bench_3seed']['utmos']}` / BigVGAN `{v45_sum['bench_3seed']['bigvgan']}` | SpkSim `{v45_sum['bench_3seed']['spk_sim']}` | CER `{v45_sum['bench_3seed']['cer']*100:.2f}%`
- **Vocos48kV4 Specialization:** `{voc_sum['baseline']['nfe3']}` -> **`{voc_sum['best']['nfe3']}`** (step `{voc_sum['best_step']}`, streaming parity `{voc_sum['streaming_diff']:.2e}`)
- **Unseen Stress Test (`V4.5 NFE=3 + Vocos48kV4` vs `Base CFG0 NFE=20`):**
  - `V4.5 NFE=3`: VocosV4 `{unseen_res['v45_nfe3']['vocos_v4']}` / BigVGAN `{unseen_res['v45_nfe3']['bigvgan']}` | SpkSim `{unseen_res['v45_nfe3']['spk_sim']}` | CER `{unseen_res['v45_nfe3']['cer_pct']}%`
  - `Base NFE=20`: VocosV4 `{unseen_res['base_cfg0_nfe20']['vocos_v4']}` / BigVGAN `{unseen_res['base_cfg0_nfe20']['bigvgan']}` | SpkSim `{unseen_res['base_cfg0_nfe20']['spk_sim']}` | CER `{unseen_res['base_cfg0_nfe20']['cer_pct']}%`
"""
    (release_dir / "README.md").write_text(readme_md, encoding="utf-8")

    os.environ["HF_HUB_ENABLE_HF_TRANSFER"] = "1"
    api = HfApi()

    for repo_id, folder_p, desc in [
        (ship["vocos_repo"], vocos_v4_dir, f"Vocos48kV4 ({target_name})"),
        (ship["model_repo"], release_dir, f"DiT V4.5 NFE=3 ({target_name})"),
    ]:
        print(f"[HF Upload] Uploading {desc} -> {repo_id} (private=True) ...", flush=True)
        api.create_repo(repo_id=repo_id, repo_type="model", private=True, exist_ok=True)
        info0 = api.model_info(repo_id)
        assert info0.private is True, f"ABORT: repo {repo_id} is NOT private!"
        api.upload_folder(
            folder_path=str(folder_p),
            repo_id=repo_id,
            repo_type="model",
            commit_message=f"Upload {desc}",
        )
        info1 = api.model_info(repo_id)
        assert info1.private is True, f"POST-CHECK FAILED: repo {repo_id} is NOT private!"
        print(f"  [VERIFIED PRIVATE] {repo_id} (sha={info1.sha[:8]}, files={len(info1.siblings)})", flush=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--target", choices=list(b28.TARGETS.keys()), required=True)
    ap.add_argument("--stage", choices=["dit_v45", "vocos_v4", "ship", "all"], default="all")
    ap.add_argument("--warmstart-steps", type=int, default=450)
    ap.add_argument("--init-dit-model", type=str, default="")
    ap.add_argument("--gen-steps", type=int, default=200)
    ap.add_argument("--vocos-steps", type=int, default=2400)
    args = ap.parse_args()

    cfg = b28.TARGETS[args.target]
    if args.stage in ("dit_v45", "all"):
        run_stage_dit_v45(
            args.target, cfg,
            warmstart_steps=args.warmstart_steps,
            gen_steps=args.gen_steps,
            init_dit_model=args.init_dit_model,
        )
    if args.stage in ("vocos_v4", "all"):
        run_stage_vocos_v4(args.target, cfg, steps=args.vocos_steps)
    if args.stage in ("ship", "all"):
        run_stage_ship(args.target, cfg)


if __name__ == "__main__":
    main()
