"""Universal ISTFTNet48k (fixing high-pitched Japanese clarity/artifacts) + TGR Stage B (LLM 28L->8L + English Vocab Pruning).

Strictly respects <= 4 concurrent GPUs on Modal workspace `mreevewi`.
Stages:
  1. `bench-arch`:      20s 4-core CPU benchmark of ISTFTNet48k (dense vs depthwise) + streaming self-test
                        + lossless English BPE vocab-pruning dry-run verification on real dots.tts tokenizer.
  2. `train-istftnet`:  Train Universal Multilingual ISTFTNet48k (~35 min on 4x H100, EN 34% / ZH 26% / JA 40%).
  3. `eval-vocoder`:    A/B BigVGAN vs Vocos48kV2 vs ISTFTNet48k on EN (TGR), ZH (Wu Wen), JA (Marine).
  4. `stage-b-llm`:     Distill TGR core.llm 28L -> 8L (3000 steps) + 600-step DiT adaptation + lossless
                        English BPE vocab pruning (151.7k -> ~32k) + full end-to-end eval & 4-core CPU INT8 bench!
  5. `all`:             Runs train-istftnet -> eval-vocoder -> stage-b-llm sequentially (<= 4 H100s at all times!).
"""

from __future__ import annotations

import copy
import json
import math
import os
import re
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("tgr-istftnet-stage-b")

vol_tgr = modal.Volume.from_name("tts-tgr", create_if_missing=True)
vol_lotm = modal.Volume.from_name("tts-lotm", create_if_missing=False)
vol_marine = modal.Volume.from_name("tts-marine", create_if_missing=False)

VOL_TGR = Path("/vol")
VOL_LOTM = Path("/vol_lotm")
VOL_MARINE = Path("/vol_marine")

TEACHER_TGR = "/vol/runs/tgr_soar_v2/checkpoint-00001800/model"
CFG0_18L_MODEL = "/vol/mini_mf/dit_18l_cfg0/final/model"
VOCOS_V2_BEST = "/vol/mini_mf/vocos_48k_v2_multi/best"

_core_image = (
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
)

base_image = (
    _core_image.add_local_file(str(SCRIPT_DIR / "vocos_48k_v2.py"), "/opt/mini_mf/vocos_48k_v2.py")
    .add_local_file(str(SCRIPT_DIR / "istftnet_48k.py"), "/opt/mini_mf/istftnet_48k.py")
)

eval_image = (
    _core_image.run_commands("pip install -q openai-whisper speechmos")
    .add_local_file(str(SCRIPT_DIR / "vocos_48k_v2.py"), "/opt/mini_mf/vocos_48k_v2.py")
    .add_local_file(str(SCRIPT_DIR / "istftnet_48k.py"), "/opt/mini_mf/istftnet_48k.py")
)

ALL_VOLS = {
    str(VOL_TGR): vol_tgr,
    str(VOL_LOTM): vol_lotm,
    str(VOL_MARINE): vol_marine,
}

# ---------------------------------------------------------------------------
# Lossless BPE Vocab Pruner (keeps target lang + BPE ancestors + 256 bytes + special tokens)
# ---------------------------------------------------------------------------


def _build_gpt2_byte_decoder() -> dict[str, int]:
    bs = (
        list(range(ord("!"), ord("~") + 1))
        + list(range(ord("¡"), ord("¬") + 1))
        + list(range(ord("®"), ord("ÿ") + 1))
    )
    cs = bs[:]
    n = 0
    for b in range(256):
        if b not in bs:
            bs.append(b)
            cs.append(256 + n)
            n += 1
    return {chr(c): b for b, c in zip(bs, cs)}


def _token_bytes(tok_str: str, byte_dec: dict[str, int]) -> bytes:
    return bytes([byte_dec[ch] for ch in tok_str if ch in byte_dec])


def prune_qwen_bpe_vocab(
    src_model_dir: Path,
    dst_model_dir: Path,
    lang: str = "en",
) -> dict[str, Any]:
    """Prune Qwen2.5 BPE vocab & embedding table losslessly for target language (en / zh / ja)."""
    import shutil
    import torch
    from transformers import AutoTokenizer

    src_tok_json_p = src_model_dir / "tokenizer.json"
    if not src_tok_json_p.is_file():
        # Fallback: locate tokenizer.json inside subdir or save from AutoTokenizer
        tok_tmp = AutoTokenizer.from_pretrained(str(src_model_dir), trust_remote_code=True)
        tmp_dir = Path("/tmp/_tok_export")
        if tmp_dir.exists():
            shutil.rmtree(tmp_dir)
        tok_tmp.save_pretrained(str(tmp_dir))
        src_tok_json_p = tmp_dir / "tokenizer.json"

    tj = json.loads(src_tok_json_p.read_text(encoding="utf-8"))
    vocab: dict[str, int] = tj["model"]["vocab"]
    merges: list = tj["model"]["merges"]
    added_tokens: list[dict] = tj.get("added_tokens", [])
    byte_dec = _build_gpt2_byte_decoder()

    # Normalize merge representation (str "a b" or list ["a", "b"])
    merge_pairs: list[tuple[str, str]] = []
    merges_are_lists = bool(merges and isinstance(merges[0], list))
    for m in merges:
        if isinstance(m, list):
            merge_pairs.append((m[0], m[1]))
        else:
            a, b = m.split(" ", 1)
            merge_pairs.append((a, b))

    # Build child -> parent merge lookup so every kept token keeps its full BPE merge tree!
    parents_of: dict[str, tuple[str, str]] = {}
    for a, b in merge_pairs:
        ab = a + b
        if ab not in parents_of:
            parents_of[ab] = (a, b)

    # Decide which base tokens to keep for target language
    def _keep_text(s: str) -> bool:
        if not s:
            return True
        if lang == "en":
            # Keep pure ASCII + common typographic punctuation (curly quotes, em-dash, ellipsis, accented Latin)
            for ch in s:
                cp = ord(ch)
                if cp <= 0x00FF or (0x2000 <= cp <= 0x206F):
                    continue
                return False
            return True
        elif lang == "zh":
            for ch in s:
                cp = ord(ch)
                if cp <= 0x00FF or (0x2000 <= cp <= 0x206F) or (0x3000 <= cp <= 0x303F) or (0x4E00 <= cp <= 0x9FFF) or (0xFF00 <= cp <= 0xFFEF):
                    continue
                return False
            return True
        elif lang == "ja":
            for ch in s:
                cp = ord(ch)
                if cp <= 0x00FF or (0x2000 <= cp <= 0x206F) or (0x3000 <= cp <= 0x30FF) or (0x4E00 <= cp <= 0x9FFF) or (0xFF00 <= cp <= 0xFFEF):
                    continue
                return False
            return True
        return True

    # Also always keep the dots.tts Chinese prompt markers ("[文本]", "[文本对应语音]")!
    required_prompt_substrings = ["文本", "对应", "语音", "[文本]", "[文本对应语音]"]

    kept_tokens: set[str] = set()
    # 1. Always keep all single-byte tokens (256 bytes -> zero <unk> possible!)
    for tok_str in vocab:
        if len(tok_str) == 1 and tok_str in byte_dec:
            kept_tokens.add(tok_str)

    # 2. Always keep all added / special tokens
    added_ids: set[int] = set()
    for at in added_tokens:
        added_ids.add(int(at["id"]))
        if at["content"] in vocab:
            kept_tokens.add(at["content"])

    # 3. Keep tokens matching target language + dots.tts prompt markers
    for tok_str in vocab:
        tb = _token_bytes(tok_str, byte_dec)
        try:
            decoded = tb.decode("utf-8")
        except UnicodeDecodeError:
            continue
        if _keep_text(decoded) or any(sub in decoded for sub in required_prompt_substrings) or any(ch in "文本对应语音" for ch in decoded):
            kept_tokens.add(tok_str)

    # 4. Transitively keep all BPE merge ancestors so BPE tokenization is 100% lossless!
    stack = list(kept_tokens)
    while stack:
        t = stack.pop()
        if t in parents_of:
            a, b = parents_of[t]
            for p in (a, b):
                if p not in kept_tokens and p in vocab:
                    kept_tokens.add(p)
                    stack.append(p)

    # 5. Build new contiguous ID mapping preserving relative order (base vocab first, then added tokens)
    kept_base_sorted = sorted(kept_tokens, key=lambda t: vocab[t])
    old_to_new: dict[int, int] = {}
    new_vocab: dict[str, int] = {}
    old_ids_ordered: list[int] = []

    for tok_str in kept_base_sorted:
        old_id = int(vocab[tok_str])
        new_id = len(old_ids_ordered)
        new_vocab[tok_str] = new_id
        old_to_new[old_id] = new_id
        old_ids_ordered.append(old_id)

    new_added_tokens = []
    for at in sorted(added_tokens, key=lambda x: int(x["id"])):
        old_id = int(at["id"])
        if old_id in old_to_new:
            new_id = old_to_new[old_id]
        else:
            new_id = len(old_ids_ordered)
            old_to_new[old_id] = new_id
            old_ids_ordered.append(old_id)
        at_new = dict(at)
        at_new["id"] = new_id
        new_added_tokens.append(at_new)

    new_merges = []
    for a, b in merge_pairs:
        if a in new_vocab and b in new_vocab and (a + b) in new_vocab:
            new_merges.append([a, b] if merges_are_lists else f"{a} {b}")

    # Pad new vocab size = exact v_used (DotsTtsModel resizes embed_tokens to len(tokenizer) on reload!)
    v_used = len(old_ids_ordered)
    v_padded = v_used

    tj_new = copy.deepcopy(tj)
    tj_new["model"]["vocab"] = new_vocab
    tj_new["model"]["merges"] = new_merges
    tj_new["added_tokens"] = new_added_tokens

    dst_model_dir.mkdir(parents=True, exist_ok=True)
    # Copy tokenizer_config.json / special_tokens_map.json / chat_template.jinja and write pruned tokenizer files
    for fname in ("tokenizer_config.json", "special_tokens_map.json", "chat_template.jinja"):
        sp = src_model_dir / fname
        if sp.is_file():
            shutil.copy2(sp, dst_model_dir / fname)
    # Update added_tokens_decoder IDs in tokenizer_config.json if present!
    tc_p = dst_model_dir / "tokenizer_config.json"
    if tc_p.is_file():
        tc = json.loads(tc_p.read_text(encoding="utf-8"))
        if "added_tokens_decoder" in tc and isinstance(tc["added_tokens_decoder"], dict):
            new_dec = {}
            for k_str, v_obj in tc["added_tokens_decoder"].items():
                oid = int(k_str)
                if oid in old_to_new:
                    new_dec[str(old_to_new[oid])] = v_obj
            tc["added_tokens_decoder"] = new_dec
        tc_p.write_text(json.dumps(tc, indent=2, ensure_ascii=False), encoding="utf-8")

    # Update added_tokens.json with remapped IDs!
    at_json_p = src_model_dir / "added_tokens.json"
    if at_json_p.is_file():
        at_map = json.loads(at_json_p.read_text(encoding="utf-8"))
        new_at_map = {k: old_to_new[int(v)] for k, v in at_map.items() if int(v) in old_to_new}
        (dst_model_dir / "added_tokens.json").write_text(json.dumps(new_at_map, indent=2, ensure_ascii=False), encoding="utf-8")
    else:
        new_at_map = {at["content"]: int(at["id"]) for at in new_added_tokens}
        (dst_model_dir / "added_tokens.json").write_text(json.dumps(new_at_map, indent=2, ensure_ascii=False), encoding="utf-8")

    (dst_model_dir / "tokenizer.json").write_text(json.dumps(tj_new, ensure_ascii=False), encoding="utf-8")
    (dst_model_dir / "vocab.json").write_text(json.dumps(new_vocab, ensure_ascii=False), encoding="utf-8")
    merges_lines = ["#version: 0.2"] + [f"{a} {b}" if isinstance(m, list) else m for m, (a, b) in zip(new_merges, [(x[0], x[1]) if isinstance(x, list) else tuple(x.split(" ", 1)) for x in new_merges])]
    (dst_model_dir / "merges.txt").write_text("\n".join(merges_lines) + "\n", encoding="utf-8")

    return {
        "old_vocab_size": max(max(vocab.values()), max(added_ids) if added_ids else 0) + 1,
        "new_vocab_used": v_used,
        "new_vocab_padded": v_padded,
        "old_ids_ordered": old_ids_ordered,
        "old_to_new": old_to_new,
        "kept_merges": len(new_merges),
        "orig_merges": len(merge_pairs),
    }


# ---------------------------------------------------------------------------
# Stage 1: Fast 20s CPU Architecture Benchmark + Vocab Pruner Dry-Run
# ---------------------------------------------------------------------------


@app.function(
    image=base_image,
    cpu=4,
    memory=16384,
    timeout=600,
    volumes={str(VOL_TGR): vol_tgr},
)
def bench_arch_and_vocab() -> dict:
    import numpy as np
    import torch
    from transformers import AutoTokenizer

    sys.path.insert(0, "/opt/mini_mf")
    from istftnet_48k import ISTFTNet48k, ISTFTNet48kConfig, self_test_istftnet_streaming

    vol_tgr.reload()
    torch.set_num_threads(4)
    torch.set_num_interop_threads(1)

    res: dict[str, Any] = {"istftnet_cpu": {}}
    for dws in (True, False):
        tag = "depthwise_sep" if dws else "dense_mrf"
        pm, sdiff, cerr = self_test_istftnet_streaming(depthwise_sep=dws)
        m = ISTFTNet48k(ISTFTNet48kConfig(depthwise_sep=dws)).eval()
        st = m.init_stream_state(batch_size=1, device=torch.device("cpu"))
        z_patch = torch.randn(1, 4, 128)
        for _ in range(5):
            _ = m.stream_step(z_patch, st)
        times = []
        for _ in range(25):
            t0 = time.perf_counter()
            _ = m.stream_step(z_patch, st)
            times.append((time.perf_counter() - t0) * 1000.0)
        med = round(float(np.median(times)), 2)
        res["istftnet_cpu"][tag] = {
            "params_m": round(pm, 2),
            "streaming_max_diff": float(f"{sdiff:.2e}"),
            "stft_consistency_err": float(f"{cerr:.2e}"),
            "cpu_4thread_ms_per_160ms_patch": med,
            "rtf_4thread_cpu": round(med / 160.0, 4),
        }
        print(f"[Bench {tag:14s}] {res['istftnet_cpu'][tag]}", flush=True)

    # Dry-run lossless English BPE vocab pruning on real dots.tts tokenizer!
    src_dir = Path(CFG0_18L_MODEL)
    tmp_tok = Path("/tmp/test_pruned_en_tok")
    info = prune_qwen_bpe_vocab(src_dir, tmp_tok, lang="en")
    old_tok = AutoTokenizer.from_pretrained(str(src_dir), trust_remote_code=True)
    new_tok = AutoTokenizer.from_pretrained(str(tmp_tok), trust_remote_code=True)
    old_to_new = info["old_to_new"]

    test_strs = [
        "[文本]But around the side, a short set of stairs led to a nondescript door. Unlike the casino, the stage was unguarded, and Hadrian ducked under the low lintel and walked through.\nChapter 1. The rainforest was thick with wet green heat. Every breath carried the heavy scent of rotting leaves, damp bark, and dark mud. Zhen Jin pushed past a curtain of dripping vines.[文本对应语音]<|audio_gen_start|>",
        "The door to the Rose and Thorn swung open—spilling “warm amber light” across the cobblestones… $12.50, 3rd chapter!",
        "<|audio_comp_start|><|audio_comp_span|><|audio_comp_end|><|audio_gen_start|><|audio_gen_span|><|audio_gen_end|><|text_cond_end|>",
    ]
    exact_matches = 0
    for s in test_strs:
        old_ids = old_tok.encode(s, add_special_tokens=False)
        new_ids = new_tok.encode(s, add_special_tokens=False)
        mapped_old = [old_to_new[i] for i in old_ids]
        assert new_ids == mapped_old, f"Token mismatch!\n  old->mapped={mapped_old[:20]}\n  new={new_ids[:20]}"
        assert new_tok.decode(new_ids) == old_tok.decode(old_ids), "Decoded text mismatch!"
        exact_matches += 1
    res["vocab_prune_en"] = {
        "old_vocab_size": info["old_vocab_size"],
        "new_vocab_used": info["new_vocab_used"],
        "new_vocab_padded": info["new_vocab_padded"],
        "kept_merges": info["kept_merges"],
        "orig_merges": info["orig_merges"],
        "exact_bit_for_bit_tests_passed": exact_matches,
        "embed_params_saved_m": round((info["old_vocab_size"] - info["new_vocab_padded"]) * 1536 / 1e6, 2),
    }
    print("[VocabPrune EN PASS]", json.dumps(res["vocab_prune_en"], indent=2), flush=True)
    return res


# ---------------------------------------------------------------------------
# Stage 2: Universal Multilingual ISTFTNet48k (EN 34% / ZH 26% / JA 40%)
# ---------------------------------------------------------------------------

ISTFTNET_TRAIN_SCRIPT = r'''
import copy
import json
import math
import os
import random
import sys
import time
from pathlib import Path

import numpy as np
import soundfile as sf
import torch
import torch.distributed as dist
import torch.nn as nn
from torch.nn.parallel import DistributedDataParallel as DDP
from torch.utils.data import DataLoader, Dataset

sys.path.insert(0, "/opt/mini_mf")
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


def load_cache(cache_dir: Path, lang_tag: str) -> list[dict]:
    items = []
    for p in sorted(cache_dir.glob("shard_*.pt")):
        shard = torch.load(p, map_location="cpu", weights_only=False)
        for rec in shard:
            rec["lang"] = lang_tag
            items.append(rec)
    return items


class MultilingualDataset(Dataset):
    def __init__(
        self,
        pools: dict[str, list[dict]],
        weights: dict[str, float],
        crop_frames: int = 32,
        hop_size: int = 1920,
        noise_aug_prob: float = 0.25,
        noise_aug_scale: float = 0.02,
        is_val: bool = False,
        virtual_size: int = 256000,
    ):
        self.crop_frames = crop_frames
        self.hop_size = hop_size
        self.crop_samples = crop_frames * hop_size
        self.noise_aug_prob = noise_aug_prob
        self.noise_aug_scale = noise_aug_scale
        self.is_val = is_val
        self.pools = {k: [x for x in v if x["latents_fp16"].size(1) >= crop_frames] for k, v in pools.items()}
        self.langs = [k for k, v in self.pools.items() if len(v) > 0]
        if is_val:
            self.val_items = []
            for k in self.langs:
                self.val_items.extend(self.pools[k][:48])
        else:
            w = [weights[k] for k in self.langs]
            s = sum(w)
            self.probs = [x / s for x in w]
            self.virtual_size = virtual_size

    def __len__(self) -> int:
        return len(self.val_items) if self.is_val else self.virtual_size

    def __getitem__(self, idx: int):
        if self.is_val:
            rec = self.val_items[idx]
        else:
            lang = random.choices(self.langs, weights=self.probs, k=1)[0]
            pool = self.pools[lang]
            rec = pool[random.randint(0, len(pool) - 1)]

        lat = rec["latents_fp16"].float()
        T = lat.size(1)
        start_f = (T - self.crop_frames) // 2 if self.is_val else random.randint(0, T - self.crop_frames)
        lat_crop = lat[:, start_f : start_f + self.crop_frames]
        m_q, logs_q = lat_crop.chunk(2, dim=0)
        if self.is_val:
            gen = torch.Generator().manual_seed(1234 + idx)
            z = m_q + torch.randn(m_q.shape, generator=gen) * torch.exp(logs_q)
        else:
            z = m_q + torch.randn_like(m_q) * torch.exp(logs_q)
            if random.random() < self.noise_aug_prob:
                z = z + torch.randn_like(z) * (self.noise_aug_scale * z.std().clamp(min=0.1))

        start_s = start_f * self.hop_size
        wav, _ = sf.read(rec["audio_path"], start=start_s, stop=start_s + self.crop_samples, dtype="float32")
        if wav.ndim > 1:
            wav = wav.mean(axis=1)
        if len(wav) < self.crop_samples:
            wav = np.pad(wav, (0, self.crop_samples - len(wav)))
        return z, torch.from_numpy(wav[: self.crop_samples]).unsqueeze(0)


class GenWithSpec(nn.Module):
    def __init__(self, gen: Vocos48kV2):
        super().__init__()
        self.gen = gen

    def forward(self, z: torch.Tensor):
        return self.gen.forward_with_spec(z)


def main():
    rank = int(os.environ["RANK"])
    local_rank = int(os.environ["LOCAL_RANK"])
    dist.init_process_group("nccl")
    torch.cuda.set_device(local_rank)
    device = torch.device("cuda", local_rank)

    max_steps = int(os.environ.get("VOCOS_STEPS", "22000"))
    gan_start = int(os.environ.get("VOCOS_GAN_START", "2000"))
    batch_per_gpu = int(os.environ.get("VOCOS_BS", "8"))
    lr_g = float(os.environ.get("VOCOS_LR_G", "3e-4"))
    lr_d = float(os.environ.get("VOCOS_LR_D", "2e-4"))
    out_dir = Path(os.environ["VOCOS_OUT_DIR"])
    out_dir.mkdir(parents=True, exist_ok=True)

    torch.manual_seed(42 + rank)
    random.seed(42 + rank)
    np.random.seed(42 + rank)
    torch.backends.cuda.matmul.allow_tf32 = True
    torch.backends.cudnn.benchmark = True

    # Vocos48kV3: 20 ms window (n_fft=960, 4x less glide chirp distortion vs 40 ms!), hop=240 (5 ms, 4x COLA),
    # higher multilingual capacity (dim=512, inter=1536, 10L = ~22M params) + SnakeBeta + 45% JA weight!
    cfg = Vocos48kV2Config(
        n_fft=960,
        hop_length=240,
        dim=512,
        intermediate_dim=1536,
        num_layers=10,
        block_right_pad=1,
    )

    if rank == 0:
        import torch.nn.functional as F
        _m = Vocos48kV2(cfg).eval()
        _z = torch.randn(1, 128, 20)
        with torch.no_grad():
            _full = _m(_z)
            _st = _m.init_stream_state(batch_size=1, device=_z.device)
            _ch = [_m.stream_step(_z[:, :, i : i + 4].transpose(1, 2), _st) for i in range(0, 20, 4)]
            _ch.append(_m.flush(_st))
            _str = torch.cat(_ch, dim=-1)
        diff = float((_full - _str).abs().max().item())
        assert diff < 1e-4, f"Vocos48kV3 streaming diff too large: {diff}"
        _y = torch.randn(1, 32 * 1920)
        _win = torch.hann_window(cfg.n_fft, periodic=True)
        _pad = (cfg.n_fft - cfg.hop_length) // 2
        _S = torch.stft(F.pad(_y, (_pad, _pad)), n_fft=cfg.n_fft, hop_length=cfg.hop_length, win_length=cfg.n_fft, window=_win, center=False, return_complex=True)
        _frames = torch.fft.irfft(_S, n=cfg.n_fft, dim=1) * _win.view(1, cfg.n_fft, 1)
        _y_rec = _m._ola_batch(_frames).squeeze(1)
        _S_rec = torch.stft(F.pad(_y_rec, (_pad, _pad)), n_fft=cfg.n_fft, hop_length=cfg.hop_length, win_length=cfg.n_fft, window=_win, center=False, return_complex=True)
        cerr = float((_S[:, :, 4:-4] - _S_rec[:, :, 4:-4]).abs().max().item())
        assert cerr < 1e-4, f"Vocos48kV3 consistency error: {cerr}"
        pm = sum(p.numel() for p in _m.parameters()) / 1e6
        print(f"[Vocos48kV3] self-test PASS: params={pm:.2f}M n_fft={cfg.n_fft} hop={cfg.hop_length} stream_diff={diff:.2e} cons_id={cerr:.2e}", flush=True)

    train_pools = {
        "en_tgr": load_cache(Path("/vol/mini_mf/latents_cache/train"), "en_tgr"),
        "zh_lotm": load_cache(Path("/vol/mini_mf/latents_cache_lotm/train"), "zh_lotm"),
        "ja_marine": load_cache(Path("/vol/mini_mf/latents_cache_marine/train"), "ja_marine"),
    }
    val_pools = {
        "en_tgr": load_cache(Path("/vol/mini_mf/latents_cache/val"), "en_tgr"),
        "zh_lotm": load_cache(Path("/vol/mini_mf/latents_cache_lotm/val"), "zh_lotm"),
        "ja_marine": load_cache(Path("/vol/mini_mf/latents_cache_marine/val"), "ja_marine"),
    }
    # Give Japanese expressive female highest weight (45%) so high-pitched glides & sibilants match BigVGAN!
    weights = {"en_tgr": 0.30, "zh_lotm": 0.25, "ja_marine": 0.45}

    train_ds = MultilingualDataset(train_pools, weights=weights, crop_frames=32, is_val=False, virtual_size=256000)
    val_loaders = {
        lang: DataLoader(
            MultilingualDataset({lang: val_pools[lang]}, weights={lang: 1.0}, crop_frames=32, is_val=True),
            batch_size=8, shuffle=False, num_workers=2,
        )
        for lang in ("en_tgr", "zh_lotm", "ja_marine")
    }

    def _worker_init(wid):
        s = 20000 + rank * 100 + wid
        random.seed(s)
        np.random.seed(s)
        torch.manual_seed(s)

    train_loader = DataLoader(
        train_ds, batch_size=batch_per_gpu, shuffle=True, num_workers=4, pin_memory=True,
        drop_last=True, persistent_workers=True, worker_init_fn=_worker_init,
    )

    gen = Vocos48kV2(cfg).to(device)
    ema_gen = copy.deepcopy(gen).eval()
    for p in ema_gen.parameters():
        p.requires_grad_(False)

    mpd = MultiPeriodDiscriminator48k().to(device)
    mbstft = MultiBandComplexSTFTDiscriminator().to(device)
    spec_loss_fn = MultiResMelSTFTConsistencyLoss(sample_rate=48000, n_fft_head=cfg.n_fft, hop_head=cfg.hop_length).to(device)

    gen_ddp = DDP(GenWithSpec(gen), device_ids=[local_rank])
    mpd_ddp = DDP(mpd, device_ids=[local_rank])
    mbstft_ddp = DDP(mbstft, device_ids=[local_rank])

    opt_g = torch.optim.AdamW(gen_ddp.parameters(), lr=lr_g, betas=(0.8, 0.99), weight_decay=1e-4)
    opt_d = torch.optim.AdamW(
        list(mpd_ddp.parameters()) + list(mbstft_ddp.parameters()),
        lr=lr_d, betas=(0.8, 0.99), weight_decay=1e-4,
    )

    def lr_lambda(step: int) -> float:
        warmup = 500
        if step < warmup:
            return float(step + 1) / float(warmup)
        prog = (step - warmup) / max(1, max_steps - warmup)
        return 0.05 + 0.95 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

    sched_g = torch.optim.lr_scheduler.LambdaLR(opt_g, lr_lambda)
    sched_d = torch.optim.lr_scheduler.LambdaLR(opt_d, lr_lambda)

    if rank == 0:
        gp = sum(p.numel() for p in gen.parameters()) / 1e6
        dp = (sum(p.numel() for p in mpd.parameters()) + sum(p.numel() for p in mbstft.parameters())) / 1e6
        print(
            f"[VocosV3] Gen={gp:.2f}M (n_fft={cfg.n_fft}, hop={cfg.hop_length}, dim={cfg.dim}, L={cfg.num_layers}) "
            f"Disc={dp:.2f}M | steps={max_steps} gan_start={gan_start} weights={weights}",
            flush=True,
        )

    t0 = time.time()
    step = 0
    best_val_mel = 1e9
    ema_decay = 0.999
    last_per_lang: dict[str, float] = {}

    def eval_val(model_eval: Vocos48kV2) -> tuple[float, float, float, dict[str, float]]:
        model_eval.eval()
        mels, stfts, conss = [], [], []
        per_lang: dict[str, float] = {}
        with torch.no_grad():
            for lang, loader in val_loaders.items():
                lm = []
                for z, y in loader:
                    z, y = z.to(device), y.to(device)
                    y_hat, pspec = model_eval.forward_with_spec(z)
                    ml, sl, cl = spec_loss_fn(y_hat, y, pspec)
                    lm.append(float(ml.item()))
                    mels.append(float(ml.item()))
                    stfts.append(float(sl.item()))
                    conss.append(float(cl.item()))
                per_lang[lang] = round(float(np.mean(lm)), 4)
        return float(np.mean(mels)), float(np.mean(stfts)), float(np.mean(conss)), per_lang

    while step < max_steps:
        for z, y in train_loader:
            if step >= max_steps:
                break
            z = z.to(device, non_blocking=True)
            y = y.to(device, non_blocking=True)
            use_gan = step >= gan_start

            with torch.autocast("cuda", dtype=torch.bfloat16):
                y_hat, pred_spec = gen_ddp(z)

            d_loss_val = 0.0
            if use_gan:
                opt_d.zero_grad(set_to_none=True)
                with torch.autocast("cuda", dtype=torch.bfloat16):
                    mpd_r, mpd_g, _, _ = mpd_ddp(y, y_hat.detach())
                    mb_r, mb_g, _, _ = mbstft_ddp(y, y_hat.detach())
                    loss_d = discriminator_hinge_loss(mpd_r, mpd_g) + discriminator_hinge_loss(mb_r, mb_g)
                loss_d.backward()
                torch.nn.utils.clip_grad_norm_(list(mpd_ddp.parameters()) + list(mbstft_ddp.parameters()), 5.0)
                opt_d.step()
                sched_d.step()
                d_loss_val = float(loss_d.item())

            opt_g.zero_grad(set_to_none=True)
            mel_l, stft_l, cons_l = spec_loss_fn(y_hat, y, pred_spec)
            # Gentler consistency weight (2.0 vs 10.0 in V2) so fast Japanese pitch glides & consonants stay razor-sharp!
            loss_g = 45.0 * mel_l + 15.0 * stft_l + 2.0 * cons_l
            gan_l_val, fm_l_val = 0.0, 0.0
            if use_gan:
                with torch.autocast("cuda", dtype=torch.bfloat16):
                    _, mpd_g, mpd_fr, mpd_fg = mpd_ddp(y, y_hat)
                    _, mb_g, mb_fr, mb_fg = mbstft_ddp(y, y_hat)
                    g_adv = generator_hinge_loss(mpd_g) + generator_hinge_loss(mb_g)
                    fm = feature_matching_loss(mpd_fr, mpd_fg) + feature_matching_loss(mb_fr, mb_fg)
                loss_g = loss_g + 1.0 * g_adv + 2.0 * fm
                gan_l_val = float(g_adv.item())
                fm_l_val = float(fm.item())

            loss_g.backward()
            torch.nn.utils.clip_grad_norm_(gen_ddp.parameters(), 5.0)
            opt_g.step()
            sched_g.step()

            with torch.no_grad():
                d_cur = min(ema_decay, (1.0 + step) / (10.0 + step))
                for p_ema, p in zip(ema_gen.parameters(), gen.parameters()):
                    p_ema.mul_(d_cur).add_(p.data, alpha=1.0 - d_cur)

            step += 1
            if rank == 0 and (step % 500 == 0 or step == 1 or step == max_steps):
                print(
                    f"[VocosV3 step {step:5d}/{max_steps}] mel={mel_l.item():.4f} stft={stft_l.item():.4f} "
                    f"cons={cons_l.item():.4f} adv={gan_l_val:.3f} fm={fm_l_val:.3f} d={d_loss_val:.3f} "
                    f"lr={sched_g.get_last_lr()[0]:.2e} ({time.time()-t0:.1f}s)",
                    flush=True,
                )

            if step % 4000 == 0 or step == max_steps:
                if rank == 0:
                    vmel, vstft, vcons, last_per_lang = eval_val(ema_gen)
                    print(
                        f"  [VocosV3 VAL step {step}] ema_val_mel={vmel:.4f} (en={last_per_lang['en_tgr']:.4f}, "
                        f"zh={last_per_lang['zh_lotm']:.4f}, ja={last_per_lang['ja_marine']:.4f}) "
                        f"val_stft={vstft:.4f} val_cons={vcons:.4f}",
                        flush=True,
                    )
                    ema_gen.save_pretrained(out_dir / f"step_{step:06d}")
                    if vmel < best_val_mel:
                        best_val_mel = vmel
                        ema_gen.save_pretrained(out_dir / "best")
                    if step == max_steps:
                        ema_gen.save_pretrained(out_dir / "final")
                        (out_dir / "train_summary.json").write_text(
                            json.dumps(
                                {
                                    "steps": step,
                                    "config": cfg.to_dict(),
                                    "best_val_mel": round(best_val_mel, 5),
                                    "final_val_mel": round(vmel, 5),
                                    "final_per_lang_val_mel": last_per_lang,
                                    "final_val_stft": round(vstft, 5),
                                    "final_val_cons": round(vcons, 5),
                                    "elapsed_s": round(time.time() - t0, 1),
                                },
                                indent=2,
                            ),
                            encoding="utf-8",
                        )
                dist.barrier()

    dist.destroy_process_group()


if __name__ == "__main__":
    main()
'''


@app.function(
    image=base_image,
    gpu="H100:4",
    cpu=16,
    memory=65536,
    timeout=10800,
    volumes=ALL_VOLS,
    secrets=[modal.Secret.from_name("huggingface")],
)
def train_istftnet(
    max_steps: int = 22000,
    gan_start: int = 2000,
    batch_per_gpu: int = 8,
    depthwise_sep: bool = False,
    run_name: str = "vocos_48k_v3_multi",
) -> dict:
    vol_tgr.reload()
    vol_lotm.reload()
    vol_marine.reload()
    out_dir = VOL_TGR / "mini_mf" / run_name
    out_dir.mkdir(parents=True, exist_ok=True)
    script_path = Path("/tmp/train_vocos_v3.py")
    script_path.write_text(ISTFTNET_TRAIN_SCRIPT, encoding="utf-8")

    env = os.environ.copy()
    env.update(
        {
            "VOCOS_STEPS": str(max_steps),
            "VOCOS_GAN_START": str(gan_start),
            "VOCOS_BS": str(batch_per_gpu),
            "VOCOS_OUT_DIR": str(out_dir),
            "PYTHONUNBUFFERED": "1",
        }
    )
    cmd = ["torchrun", "--standalone", "--nproc_per_node=4", str(script_path)]
    t0 = time.time()
    proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, env=env)
    assert proc.stdout is not None
    for line in proc.stdout:
        print(line, end="", flush=True)
        if "[VocosV3 VAL" in line:
            try:
                vol_tgr.commit()
            except Exception:
                pass
    rc = proc.wait()
    vol_tgr.commit()
    if rc != 0:
        raise RuntimeError(f"train_vocos_v3 failed with exit code {rc}")
    summary = json.loads((out_dir / "train_summary.json").read_text(encoding="utf-8"))
    summary["out_dir"] = str(out_dir)
    summary["wall_s"] = round(time.time() - t0, 1)
    return summary


# ---------------------------------------------------------------------------
# Stage 3: Stage B — LLM Shrink (28L -> 8L) + 600-step DiT Adapt + English Vocab Prune
# ---------------------------------------------------------------------------

STAGE_B_LLM_SCRIPT = r'''
import copy
import json
import math
import os
import random
import time
from pathlib import Path
from typing import Any

import numpy as np
import torch
import torch.distributed as dist
import torch.nn as nn
import torch.nn.functional as F
from torch.nn.parallel import DistributedDataParallel as DDP

from dots_tts.config import app as app_config
from dots_tts.data import builders as data_module
from dots_tts.models.dots_tts.model import DotsTtsModel


def build_pruned_llm_student(stage_a_model_path: str, llm_layers: int) -> tuple[DotsTtsModel, list[int], list[int]]:
    """Depth-prune Qwen2.5 LLM (28L -> llm_layers) preserving critical edge layers [0, 1, ..., 26, 27]."""
    student = DotsTtsModel.from_pretrained(stage_a_model_path)
    student.set_cfg_droprate(cfg_droprate=0.0, xvec_drop_rate=0.0)

    llm_base = student.core._llm_base_model()
    t_layers = len(llm_base.layers)  # 28
    # Keep critical edge layers (0, 1 and t_layers-2, t_layers-1) when llm_layers >= 6, spaced middle!
    if llm_layers >= 6 and t_layers >= 12:
        mid_n = llm_layers - 4
        mid = [round(2 + i * (t_layers - 5) / max(1, mid_n - 1)) for i in range(mid_n)] if mid_n > 1 else [t_layers // 2]
        src_indices = [0, 1] + mid + [t_layers - 2, t_layers - 1]
    else:
        src_indices = [round(i * (t_layers - 1) / max(1, llm_layers - 1)) for i in range(llm_layers)]
    align_targets = src_indices[:]

    # Slice layers in-place and fix layer_idx attributes for KV cache!
    new_layers = nn.ModuleList([llm_base.layers[ti] for ti in src_indices])
    for new_i, layer in enumerate(new_layers):
        if hasattr(layer, "self_attn") and hasattr(layer.self_attn, "layer_idx"):
            layer.self_attn.layer_idx = new_i
    llm_base.layers = new_layers
    for cfg_obj in (student.core.llm.config, llm_base.config):
        cfg_obj.num_hidden_layers = llm_layers
        if hasattr(cfg_obj, "max_window_layers"):
            cfg_obj.max_window_layers = llm_layers
        if hasattr(cfg_obj, "layer_types") and cfg_obj.layer_types is not None:
            cfg_obj.layer_types = list(cfg_obj.layer_types)[:llm_layers]
    if hasattr(student.config, "llm_config") and isinstance(student.config.llm_config, dict):
        student.config.llm_config["num_hidden_layers"] = llm_layers
        student.config.llm_config["max_window_layers"] = llm_layers
        if "layer_types" in student.config.llm_config and student.config.llm_config["layer_types"] is not None:
            student.config.llm_config["layer_types"] = list(student.config.llm_config["layer_types"])[:llm_layers]
    if hasattr(student.core.config, "llm_config") and isinstance(student.core.config.llm_config, dict):
        student.core.config.llm_config["num_hidden_layers"] = llm_layers
        student.core.config.llm_config["max_window_layers"] = llm_layers
        if "layer_types" in student.core.config.llm_config and student.core.config.llm_config["layer_types"] is not None:
            student.core.config.llm_config["layer_types"] = list(student.core.config.llm_config["layer_types"])[:llm_layers]

    # Phase B1: train ONLY pruned LLM transformer layers + final norm + eos_proj (keep embed_tokens, PE, DiT frozen!)
    for p in student.parameters():
        p.requires_grad_(False)
    for p in llm_base.layers.parameters():
        p.requires_grad_(True)
    for p in llm_base.norm.parameters():
        p.requires_grad_(True)
    for p in student.core.eos_proj.parameters():
        p.requires_grad_(True)

    return student, src_indices, align_targets


def _build_inputs_embeds(core, input_ids, input_span_mask, latents_raw, latent_lengths):
    patch_embeddings = core.patch_encoder(latents_raw.to(core.patch_encoder.input_dtype), x_lens=latent_lengths)
    inputs_embeds = core.llm.get_input_embeddings()(input_ids).clone()
    patch_embeddings = patch_embeddings.to(inputs_embeds.dtype)
    for b in range(input_ids.size(0)):
        span_num = int(input_span_mask[b].sum().item())
        if span_num == 0:
            continue
        indices = input_span_mask[b].nonzero(as_tuple=False).squeeze(-1)
        inputs_embeds[b, indices, :] = patch_embeddings[b, :span_num, :]
    return inputs_embeds


class StudentLLMWithHeads(nn.Module):
    def __init__(self, llm_base: nn.Module, eos_proj: nn.Module):
        super().__init__()
        self.llm_base = llm_base
        self.eos_proj = eos_proj

    def forward(self, inputs_embeds: torch.Tensor, attention_mask: torch.Tensor):
        out = self.llm_base(
            inputs_embeds=inputs_embeds,
            attention_mask=attention_mask,
            use_cache=False,
            output_hidden_states=True,
            return_dict=True,
        )
        hid = out.last_hidden_state
        eos = self.eos_proj(hid)
        return hid, eos, out.hidden_states[1:]  # per-layer outputs (len = llm_layers)


def main():
    rank = int(os.environ["RANK"])
    local_rank = int(os.environ["LOCAL_RANK"])
    world_size = int(os.environ["WORLD_SIZE"])
    dist.init_process_group("nccl")
    torch.cuda.set_device(local_rank)
    device = torch.device("cuda", local_rank)

    teacher_path = os.environ["TEACHER_MODEL_PATH"]
    stage_a_path = os.environ["STAGE_A_MODEL_PATH"]
    cfg_path = os.environ["STAGE_B_CONFIG_PATH"]
    llm_layers = int(os.environ.get("LLM_LAYERS", "8"))
    llm_steps = int(os.environ.get("LLM_STEPS", "3000"))
    adapt_steps = int(os.environ.get("ADAPT_STEPS", "600"))
    grad_accum = int(os.environ.get("GRAD_ACCUM", "2"))
    lr_llm = float(os.environ.get("LR_LLM", "1.5e-4"))
    lr_adapt = float(os.environ.get("LR_ADAPT", "2e-5"))
    cfg_scale = float(os.environ.get("DISTILL_CFG_SCALE", "1.05"))
    speaker_scale = float(os.environ.get("SPEAKER_SCALE", "1.5"))
    out_dir = Path(os.environ["STAGE_B_OUT_DIR"])
    out_dir.mkdir(parents=True, exist_ok=True)

    torch.manual_seed(42 + rank)
    random.seed(42 + rank)
    np.random.seed(42 + rank)
    torch.backends.cuda.matmul.allow_tf32 = True

    student, src_indices, align_targets = build_pruned_llm_student(stage_a_path, llm_layers)
    student = student.to(device)
    teacher = DotsTtsModel.from_pretrained(teacher_path).to(device).eval()
    for p in teacher.parameters():
        p.requires_grad_(False)
    student.vocoder = teacher.vocoder
    student.xvector_extractor = teacher.xvector_extractor

    # Keep frozen teacher + student frozen submodules in bf16 to save VRAM
    teacher.core.llm.to(torch.bfloat16)
    teacher.core.patch_encoder.to(torch.bfloat16)
    teacher.core.velocity_field_predictor.to(torch.bfloat16)
    student.core.patch_encoder.to(torch.bfloat16)
    student.core.velocity_field_predictor.to(torch.bfloat16)

    if rank == 0:
        tp = sum(p.numel() for p in teacher.core._llm_base_model().layers.parameters()) / 1e6
        sp = sum(p.numel() for p in student.core._llm_base_model().layers.parameters()) / 1e6
        print(
            f"[StageB] LLM {len(teacher.core._llm_base_model().layers)}L ({tp:.1f}M) -> {llm_layers}L ({sp:.1f}M) "
            f"| init={src_indices} align={align_targets} | B1={llm_steps} steps, B2_adapt={adapt_steps} steps",
            flush=True,
        )

    class _RankAcc:
        def __init__(self, r, ws):
            self.process_index = r
            self.num_processes = ws
            self.is_main_process = r == 0

    acc = _RankAcc(rank, world_size)
    app_cfg = app_config.load_config(cfg_path)
    tokenizer = student.tokenizer
    train_ds = data_module.build_training_dataset(app_cfg.train_data, tokenizer=tokenizer, seed=42, accelerator=acc)
    train_loader = data_module.build_training_dataloader(train_ds, app_cfg.train_data, tokenizer=tokenizer)
    val_cfg = app_cfg.val_data.model_copy(deep=True)
    val_cfg.num_tokens_per_epoch = None
    val_ds = data_module.build_validation_dataset(val_cfg, tokenizer=tokenizer, seed=42, accelerator=acc)
    val_loader = data_module.build_validation_dataloader(val_ds, val_cfg, tokenizer=tokenizer)

    def move_batch(b: dict[str, Any]) -> dict[str, Any]:
        return {k: (v.to(device, non_blocking=True) if torch.is_tensor(v) else v) for k, v in b.items()}

    # ---------------- PHASE B1: LLM Hidden-State + hidden_proj + EOS Distillation ----------------
    llm_mod = StudentLLMWithHeads(student.core._llm_base_model(), student.core.eos_proj)
    llm_ddp = DDP(llm_mod, device_ids=[local_rank])
    opt = torch.optim.AdamW([p for p in llm_ddp.parameters() if p.requires_grad], lr=lr_llm, weight_decay=0.01)

    def lr_lambda_b1(step: int) -> float:
        warmup = 150
        if step < warmup:
            return float(step + 1) / float(warmup)
        prog = (step - warmup) / max(1, llm_steps - warmup)
        return 0.03 + 0.97 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

    sched = torch.optim.lr_scheduler.LambdaLR(opt, lr_lambda_b1)
    t_hidden_proj = teacher.core.hidden_proj.to(device).eval()

    def compute_b1_loss(raw_batch: dict[str, Any], eval_only: bool = False) -> tuple[torch.Tensor, float, float, float]:
        batch = student.prepare_training_batch(move_batch(raw_batch))
        processed = student.prepare_training_inputs(batch)
        input_ids = processed["input_ids"]
        input_ids_lengths = processed["input_ids_lengths"]
        input_span_mask = batch["input_span_mask"]
        output_span_mask = batch["output_span_mask"]
        latents_raw = processed["latents_sampled"]
        latent_lengths = processed["latent_lengths"]

        _, llm_seq_mask, _ = student.core.causal_helper.create_causal_mask_and_pos(
            seq_lens=input_ids_lengths, max_len=input_ids.size(1)
        )
        attn_m = llm_seq_mask.long()

        with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
            t_in = _build_inputs_embeds(teacher.core, input_ids, input_span_mask, latents_raw, latent_lengths)
            t_out = teacher.core._llm_base_model()(
                inputs_embeds=t_in, attention_mask=attn_m, use_cache=False, output_hidden_states=True, return_dict=True
            )
            t_hid = t_out.last_hidden_state
            t_eos = teacher.core.eos_proj(t_hid)
            t_hids = t_out.hidden_states[1:]
            t_proj = t_hidden_proj(t_hid)
            s_in = _build_inputs_embeds(student.core, input_ids, input_span_mask, latents_raw, latent_lengths)

        # NEVER call llm_ddp during rank-0-only validation (would trigger DDP collectives & NCCL deadlock!)
        fn_llm = llm_mod if eval_only else llm_ddp
        with torch.autocast("cuda", dtype=torch.bfloat16):
            s_hid, s_eos, s_hids = fn_llm(s_in, attn_m)
            s_proj = t_hidden_proj(s_hid)

        valid = llm_seq_mask.bool()
        out_m = output_span_mask.bool() & valid
        # Weight audio-generation span positions 2.5x vs text prompt positions!
        pos_w = torch.where(out_m, 2.5, 1.0) * valid.float()
        pos_w_sum = pos_w.sum().clamp(min=1e-6)

        t_hf, s_hf = t_hid.float(), s_hid.float()
        mse_per_tok = (s_hf - t_hf).pow(2).mean(dim=-1)
        cos_per_tok = 1.0 - F.cosine_similarity(s_hf, t_hf, dim=-1)
        loss_mse = (mse_per_tok * pos_w).sum() / pos_w_sum
        loss_cos = (cos_per_tok * pos_w).sum() / pos_w_sum

        # Exact DiT conditioning subspace alignment (hidden_proj(h)) on output_span_mask!
        if out_m.any():
            sp_o, tp_o = s_proj[out_m].float(), t_proj[out_m].float()
            loss_proj_mse = F.mse_loss(sp_o, tp_o)
            loss_proj_cos = (1.0 - F.cosine_similarity(sp_o, tp_o, dim=-1)).mean()
            loss_eos = F.mse_loss(s_eos[out_m].float(), t_eos[out_m].float())
            cos_audio = float(F.cosine_similarity(s_hf[out_m], t_hf[out_m], dim=-1).mean().item())
            cos_proj = float(1.0 - loss_proj_cos.item())
        else:
            loss_proj_mse = loss_mse.new_zeros(())
            loss_proj_cos = loss_mse.new_zeros(())
            loss_eos = loss_mse.new_zeros(())
            cos_audio = float(1.0 - loss_cos.item())
            cos_proj = cos_audio

        # Scale-invariant cosine hint alignment (immune to Qwen2.5 pre-norm outlier norms!)
        loss_hint = loss_mse.new_zeros(())
        for si, ti in enumerate(align_targets):
            cos_h = 1.0 - F.cosine_similarity(s_hids[si].float(), t_hids[ti].float(), dim=-1)
            loss_hint = loss_hint + (cos_h * valid.float()).sum() / valid.float().sum().clamp(min=1e-6)
        loss_hint = loss_hint / len(align_targets)

        total = loss_mse + 2.0 * loss_cos + 0.25 * loss_proj_mse + 2.0 * loss_proj_cos + 0.5 * loss_eos + 0.20 * loss_hint
        return total, float(loss_mse.item()), cos_audio, cos_proj

    t0 = time.time()
    opt_step, micro, epoch = 0, 0, 0
    r_mse, r_cos, r_pcos, r_cnt = 0.0, 0.0, 0.0, 0
    opt.zero_grad(set_to_none=True)

    while opt_step < llm_steps:
        epoch += 1
        train_loader.set_epoch(epoch)
        for raw_batch in train_loader:
            if opt_step >= llm_steps:
                break
            if int(raw_batch["input_ids"].size(0)) == 0:
                continue
            sync_now = (micro + 1) % grad_accum == 0
            ctx = llm_ddp.no_sync() if not sync_now else torch.enable_grad()
            with ctx:
                loss, lm, lc, lpc = compute_b1_loss(raw_batch, eval_only=False)
                (loss / grad_accum).backward()
            r_mse += lm; r_cos += lc; r_pcos += lpc; r_cnt += 1
            micro += 1
            if sync_now:
                torch.nn.utils.clip_grad_norm_(llm_ddp.parameters(), 1.0)
                opt.step()
                sched.step()
                opt.zero_grad(set_to_none=True)
                opt_step += 1
                if rank == 0 and (opt_step % 100 == 0 or opt_step == 1 or opt_step == llm_steps):
                    print(
                        f"[StageB1 {llm_layers}L step {opt_step:4d}/{llm_steps}] mse={r_mse/r_cnt:.5f} "
                        f"audio_cos={r_cos/r_cnt:.5f} proj_cos={r_pcos/r_cnt:.5f} lr={sched.get_last_lr()[0]:.2e} ({time.time()-t0:.1f}s)",
                        flush=True,
                    )
                    r_mse = r_cos = r_pcos = 0.0; r_cnt = 0
                if opt_step % 1000 == 0 or opt_step == llm_steps:
                    if rank == 0:
                        llm_mod.eval()
                        vm, vc, vpc = [], [], []
                        val_loader.set_epoch(0)
                        with torch.no_grad():
                            for vi, vb in enumerate(val_loader):
                                if vi >= 15:
                                    break
                                _, lm_v, lc_v, lpc_v = compute_b1_loss(vb, eval_only=True)
                                vm.append(lm_v); vc.append(lc_v); vpc.append(lpc_v)
                        llm_mod.train()
                        print(f"  [StageB1 VAL step {opt_step}] val_mse={np.mean(vm):.5f} val_audio_cos={np.mean(vc):.5f} val_proj_cos={np.mean(vpc):.5f}", flush=True)
                        student.save_pretrained(out_dir / f"b1_step_{opt_step:06d}" / "model")
                    dist.barrier()

    del llm_ddp, opt, sched
    torch.cuda.empty_cache()

    # ---------------- PHASE B2: Short DiT Adaptation to Exact 8L LLM Conditioning ----------------
    if adapt_steps > 0:
        if rank == 0:
            print(f"[StageB2] Adapting 18L CFG0 DiT + hidden_proj to exact {llm_layers}L LLM ({adapt_steps} steps)...", flush=True)
        for p in student.parameters():
            p.requires_grad_(False)
        for p in student.core.velocity_field_predictor.parameters():
            p.requires_grad_(True)
        for p in student.core.velocity_field_predictor.duration_embedder.parameters():
            p.requires_grad_(False)
        for p in student.core.hidden_proj.parameters():
            p.requires_grad_(True)

        student.core.llm.to(torch.bfloat16).eval()
        student.core.velocity_field_predictor.float()
        student.core.hidden_proj.float()

        class StageB2Module(nn.Module):
            def __init__(self, dit: nn.Module, hproj: nn.Module):
                super().__init__()
                self.dit = dit
                self.hproj = hproj

            def forward(
                self,
                s_hid_fm: torch.Tensor,
                latents_norm: torch.Tensor,
                latent_lengths: torch.Tensor,
                output_span_mask: torch.Tensor,
                zero_cfg: torch.Tensor,
                xt: torch.Tensor,
                t_vec: torch.Tensor,
                s_xvec_cond: torch.Tensor,
            ) -> torch.Tensor:
                s_prefix = student.core.io_helper.prepare_meanflow_inputs_for_dit(
                    hiddens=s_hid_fm.float(), latents=latents_norm, latent_lens=latent_lengths,
                    hidden_proj=self.hproj, latent_proj=student.core.latent_proj,
                    noisy_proj=student.core.coordinate_proj, span_mask=output_span_mask,
                    hidden_patch_size=student.core.hidden_patch_size, latent_patch_size=student.core.latent_patch_size,
                    cfg_mask=zero_cfg, noise_latents=xt,
                )
                svt = self.dit(
                    x=s_prefix["fm_seq"].to(torch.bfloat16), timesteps=t_vec.to(torch.bfloat16),
                    pos_ids=s_prefix["fm_pos_ids"], mask=s_prefix["fm_seq_mask"],
                    attn_mask=s_prefix["fm_attn_mask"], g_cond=s_xvec_cond.to(torch.bfloat16),
                )
                return student.core.io_helper.get_dit_outputs(
                    pred_v=svt, fm_prefix_lengths=s_prefix["fm_prefix_lengths"],
                    fm_gen_lengths=s_prefix["fm_gen_lengths"], fm_gen_patch_size=s_prefix["fm_gen_patch_size"],
                    latent_patch_size=s_prefix["latent_patch_size"],
                ).float()

        b2_mod = StageB2Module(student.core.velocity_field_predictor, student.core.hidden_proj)
        ema_b2 = copy.deepcopy(b2_mod).eval()
        for p in ema_b2.parameters():
            p.requires_grad_(False)

        b2_ddp = DDP(b2_mod, device_ids=[local_rank])
        opt2 = torch.optim.AdamW([p for p in b2_ddp.parameters() if p.requires_grad], lr=lr_adapt, weight_decay=0.01)
        grid_vals = [0.0, 1 / 6, 0.25, 2 / 6, 0.5, 4 / 6, 0.75, 5 / 6]
        frame_w = torch.tensor([1.35, 1.0, 1.0, 1.15], device=device, dtype=torch.float32)
        frame_w = frame_w / frame_w.mean()

        def compute_b2_loss(raw_batch: dict[str, Any], use_ema: bool = False) -> torch.Tensor:
            batch = student.prepare_training_batch(move_batch(raw_batch))
            processed = student.prepare_training_inputs(batch)
            input_ids = processed["input_ids"]
            input_ids_lengths = processed["input_ids_lengths"]
            input_span_mask = batch["input_span_mask"]
            output_span_mask = batch["output_span_mask"]
            fm_patch_mask = batch["loss_masks"]["fm_loss"]
            latents_raw = processed["latents_sampled"]
            latent_lengths = processed["latent_lengths"]
            B = input_ids.size(0)
            latents_norm = student.core.io_helper.normalize(latents_raw).float()
            _, llm_seq_mask, _ = student.core.causal_helper.create_causal_mask_and_pos(
                seq_lens=input_ids_lengths, max_len=input_ids.size(1)
            )
            attn_m = llm_seq_mask.long()

            with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
                t_in = _build_inputs_embeds(teacher.core, input_ids, input_span_mask, latents_raw, latent_lengths)
                t_hid = teacher.core._llm_base_model()(inputs_embeds=t_in, attention_mask=attn_m, use_cache=False, return_dict=True).last_hidden_state
                t_hid_fm = torch.where(output_span_mask.unsqueeze(-1), t_hid, t_in)

                s_in = _build_inputs_embeds(student.core, input_ids, input_span_mask, latents_raw, latent_lengths)
                s_hid = student.core._llm_base_model()(inputs_embeds=s_in, attention_mask=attn_m, use_cache=False, return_dict=True).last_hidden_state
                s_hid_fm = torch.where(output_span_mask.unsqueeze(-1), s_hid, s_in)

                xvec_scaled = processed["xvector"].float() * speaker_scale
                t_xvec_cond = teacher.core.xvec_proj(xvec_scaled)
                s_xvec_cond = student.core.xvec_proj(xvec_scaled)

            t_vec = torch.tensor(
                [random.choice(grid_vals) if random.random() < 0.35 else float(torch.sigmoid(torch.randn(())).item()) for _ in range(B)],
                device=device, dtype=torch.float32,
            )
            z0 = torch.randn_like(latents_norm)
            xt = student.core.fm_helper.sample_x_t(z0, latents_norm, t_vec.view(-1, 1, 1))
            zero_cfg = torch.zeros(B, device=device, dtype=torch.bool)
            ones_cfg = torch.ones(B, device=device, dtype=torch.bool)

            with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
                t_prefix = teacher.core.io_helper.prepare_meanflow_inputs_for_dit(
                    hiddens=t_hid_fm.float(), latents=latents_norm, latent_lens=latent_lengths,
                    hidden_proj=teacher.core.hidden_proj, latent_proj=teacher.core.latent_proj,
                    noisy_proj=teacher.core.coordinate_proj, span_mask=output_span_mask,
                    hidden_patch_size=teacher.core.hidden_patch_size, latent_patch_size=teacher.core.latent_patch_size,
                    cfg_mask=zero_cfg, noise_latents=xt,
                )
                t_uncond = teacher.core.io_helper.prepare_meanflow_inputs_for_dit(
                    hiddens=t_hid_fm.float(), latents=latents_norm, latent_lens=latent_lengths,
                    hidden_proj=teacher.core.hidden_proj, latent_proj=teacher.core.latent_proj,
                    noisy_proj=teacher.core.coordinate_proj, span_mask=output_span_mask,
                    hidden_patch_size=teacher.core.hidden_patch_size, latent_patch_size=teacher.core.latent_patch_size,
                    cfg_mask=ones_cfg, noise_latents=xt,
                )
                fm_both = torch.cat([t_prefix["fm_seq"], t_uncond["fm_seq"]], dim=0).to(torch.bfloat16)
                t_both = torch.cat([t_vec, t_vec], dim=0).to(torch.bfloat16)
                vt_both = teacher.core.velocity_field_predictor(
                    x=fm_both, timesteps=t_both,
                    pos_ids=torch.cat([t_prefix["fm_pos_ids"], t_uncond["fm_pos_ids"]], dim=0),
                    mask=torch.cat([t_prefix["fm_seq_mask"], t_uncond["fm_seq_mask"]], dim=0),
                    attn_mask=torch.cat([t_prefix["fm_attn_mask"], t_uncond["fm_attn_mask"]], dim=0),
                    g_cond=torch.cat([t_xvec_cond, torch.zeros_like(t_xvec_cond)], dim=0).to(torch.bfloat16),
                )
                pred_c = teacher.core.io_helper.get_dit_outputs(
                    pred_v=vt_both[:B], fm_prefix_lengths=t_prefix["fm_prefix_lengths"],
                    fm_gen_lengths=t_prefix["fm_gen_lengths"], fm_gen_patch_size=t_prefix["fm_gen_patch_size"],
                    latent_patch_size=t_prefix["latent_patch_size"],
                ).float()
                pred_u = teacher.core.io_helper.get_dit_outputs(
                    pred_v=vt_both[B:], fm_prefix_lengths=t_uncond["fm_prefix_lengths"],
                    fm_gen_lengths=t_uncond["fm_gen_lengths"], fm_gen_patch_size=t_uncond["fm_gen_patch_size"],
                    latent_patch_size=t_uncond["latent_patch_size"],
                ).float()
                target = pred_c + cfg_scale * (pred_c - pred_u)

            fn = ema_b2 if use_ema else b2_ddp
            with torch.autocast("cuda", dtype=torch.bfloat16):
                pred = fn(s_hid_fm, latents_norm, latent_lengths, output_span_mask, zero_cfg, xt, t_vec, s_xvec_cond)

            err_sq = (pred - target).pow(2).mean(dim=-1)
            per_patch_mse = (err_sq * frame_w.view(1, 4)).mean(dim=-1)
            intra_diff = ((pred[:, 1:] - pred[:, :-1]) - (target[:, 1:] - target[:, :-1])).pow(2).mean(dim=(1, 2))
            mask_flat = [fm_patch_mask[b, : int(output_span_mask[b].sum().item())].float() for b in range(B) if int(output_span_mask[b].sum().item()) > 0]
            w = torch.cat(mask_flat, dim=0)
            ws = w.sum().clamp(min=1e-6)
            return ((per_patch_mse * w).sum() + 0.25 * (intra_diff * w).sum()) / ws

        s2, m2, e2 = 0, 0, 0
        run_l, run_c = 0.0, 0
        opt2.zero_grad(set_to_none=True)
        while s2 < adapt_steps:
            e2 += 1
            train_loader.set_epoch(100 + e2)
            for raw_batch in train_loader:
                if s2 >= adapt_steps:
                    break
                if int(raw_batch["input_ids"].size(0)) == 0:
                    continue
                sync_now = (m2 + 1) % grad_accum == 0
                ctx2 = b2_ddp.no_sync() if not sync_now else torch.enable_grad()
                with ctx2:
                    l2 = compute_b2_loss(raw_batch, use_ema=False)
                    (l2 / grad_accum).backward()
                run_l += float(l2.item()); run_c += 1; m2 += 1
                if sync_now:
                    torch.nn.utils.clip_grad_norm_([p for p in b2_ddp.parameters() if p.requires_grad], 1.0)
                    opt2.step()
                    opt2.zero_grad(set_to_none=True)
                    with torch.no_grad():
                        d_cur = min(0.99, (1.0 + s2) / (10.0 + s2))
                        for pe, p in zip(ema_b2.parameters(), b2_mod.parameters()):
                            pe.mul_(d_cur).add_(p.data, alpha=1.0 - d_cur)
                    s2 += 1
                    if rank == 0 and (s2 % 100 == 0 or s2 == adapt_steps):
                        print(f"[StageB2 adapt step {s2:4d}/{adapt_steps}] loss={run_l/run_c:.5f} ({time.time()-t0:.1f}s)", flush=True)
                        run_l, run_c = 0.0, 0

        if rank == 0:
            student.core.velocity_field_predictor = ema_b2.dit
            student.core.hidden_proj = ema_b2.hproj
            val_l = []
            val_loader.set_epoch(0)
            with torch.no_grad():
                for vi, vb in enumerate(val_loader):
                    if vi >= 15:
                        break
                    val_l.append(float(compute_b2_loss(vb, use_ema=True).item()))
            print(f"  [StageB2 VAL final] ema_val_dit_loss={np.mean(val_l):.5f}", flush=True)

    if rank == 0:
        save_dir = out_dir / "final_fullvocab" / "model"
        student.save_pretrained(save_dir)
        (out_dir / "stage_b_summary.json").write_text(
            json.dumps(
                {
                    "llm_layers": llm_layers,
                    "src_indices": src_indices,
                    "llm_steps": llm_steps,
                    "adapt_steps": adapt_steps,
                    "elapsed_s": round(time.time() - t0, 1),
                    "fullvocab_model": str(save_dir),
                },
                indent=2,
            ),
            encoding="utf-8",
        )
        print(f"[StageB] Saved 8L full-vocab model -> {save_dir}", flush=True)

    dist.barrier()
    dist.destroy_process_group()


if __name__ == "__main__":
    main()
'''


@app.function(
    image=base_image,
    gpu="H100:4",
    cpu=16,
    memory=131072,
    timeout=7200,
    volumes={str(VOL_TGR): vol_tgr},
    secrets=[modal.Secret.from_name("huggingface")],
)
def train_stage_b_llm(
    llm_layers: int = 12,
    llm_steps: int = 2500,
    adapt_steps: int = 600,
    run_name: str = "tgr_mini_12l_cfg0",
) -> dict:
    import yaml

    vol_tgr.reload()
    out_dir = VOL_TGR / "mini_mf" / run_name
    out_dir.mkdir(parents=True, exist_ok=True)
    ds_root = VOL_TGR / "dataset_v2"
    cfg_dict = {
        "train_data": {
            "train_audio_sample_rate": 48000,
            "audio_samples_per_llm_token": 7680,
            "sources": [
                {
                    "name": "tgr_v2_single",
                    "weight": 0.7,
                    "pipeline": "basic",
                    "adapter": {"class_name": "JsonlManifestSourceAdapter", "params": {"manifest_path": str(ds_root / "train_single.jsonl"), "shuffle": True}},
                },
                {
                    "name": "tgr_v2_pairs",
                    "weight": 0.3,
                    "pipeline": "basic",
                    "adapter": {"class_name": "JsonlManifestSourceAdapter", "params": {"manifest_path": str(ds_root / "train_pairs.jsonl"), "shuffle": True}},
                },
            ],
            "num_tokens_per_epoch": 500000,
            "num_workers": 4,
            "pin_memory": True,
            "max_audio_seconds_in_batch": 36.0,
            "max_text_tokens_in_batch": 1536,
            "max_samples_per_batch": 3,
            "bucketing_pool_size": 64,
        },
        "val_data": {
            "train_audio_sample_rate": 48000,
            "audio_samples_per_llm_token": 7680,
            "sources": [
                {
                    "name": "tgr_v2_val",
                    "weight": 1.0,
                    "pipeline": "basic",
                    "adapter": {"class_name": "JsonlManifestSourceAdapter", "params": {"manifest_path": str(ds_root / "val.jsonl"), "shuffle": False}},
                }
            ],
            "num_workers": 2,
            "pin_memory": True,
            "max_audio_seconds_in_batch": 28.0,
            "max_text_tokens_in_batch": 1536,
            "max_samples_per_batch": 2,
            "bucketing_pool_size": 32,
        },
        "train": {
            "pretrained_model_path": CFG0_18L_MODEL,
            "output_dir": str(out_dir),
            "seed": 42,
            "learning_rate": 1.5e-4,
            "cfg_droprate": 0.0,
            "xvec_drop_rate": 0.0,
            "weight_decay": 0.01,
            "warmup_steps": 150,
            "max_train_steps": llm_steps,
            "gradient_accumulation_steps": 2,
            "grad_clip_norm": 1.0,
            "save_interval": 1000,
            "max_checkpoints_to_keep": 4,
            "log_interval": 100,
            "eval_interval": 1000,
            "max_eval_batches": 15,
            "run_eval_on_start": False,
        },
        "loss": {"ce_weight": 0.0, "fm_weight": 1.0, "eos_weight": 0.0},
    }
    cfg_path = out_dir / "stage_b_cfg.yaml"
    cfg_path.write_text(yaml.safe_dump(cfg_dict, sort_keys=False), encoding="utf-8")
    script_path = Path("/tmp/train_stage_b_llm.py")
    script_path.write_text(STAGE_B_LLM_SCRIPT, encoding="utf-8")

    env = os.environ.copy()
    env.update(
        {
            "TEACHER_MODEL_PATH": TEACHER_TGR,
            "STAGE_A_MODEL_PATH": CFG0_18L_MODEL,
            "STAGE_B_CONFIG_PATH": str(cfg_path),
            "LLM_LAYERS": str(llm_layers),
            "LLM_STEPS": str(llm_steps),
            "ADAPT_STEPS": str(adapt_steps),
            "LR_LLM": "2.0e-4",
            "STAGE_B_OUT_DIR": str(out_dir),
            "PYTHONUNBUFFERED": "1",
        }
    )
    cmd = ["torchrun", "--standalone", "--nproc_per_node=4", str(script_path)]
    t0 = time.time()
    proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, env=env)
    assert proc.stdout is not None
    for line in proc.stdout:
        print(line, end="", flush=True)
        if "[StageB1 VAL" in line or "[StageB2 VAL" in line:
            try:
                vol_tgr.commit()
            except Exception:
                pass
    rc = proc.wait()
    vol_tgr.commit()
    if rc != 0:
        raise RuntimeError(f"train_stage_b_llm failed with exit code {rc}")

    # Phase B3: Export lossless English-pruned vocab checkpoint!
    import torch
    from dots_tts.models.dots_tts.model import DotsTtsModel

    full_dir = out_dir / "final_fullvocab" / "model"
    pruned_dir = out_dir / "final_en_pruned" / "model"
    print(f"[StageB3] Pruning Qwen2.5 vocab (EN lossless) {full_dir} -> {pruned_dir}...", flush=True)
    m = DotsTtsModel.from_pretrained(str(full_dir))
    vinfo = prune_qwen_bpe_vocab(full_dir, pruned_dir, lang="en")
    old_ids = torch.tensor(vinfo["old_ids_ordered"], dtype=torch.long)
    old_to_new = vinfo["old_to_new"]
    v_pad = int(vinfo["new_vocab_padded"])
    with torch.no_grad():
        old_emb = m.core.llm.get_input_embeddings().weight.data
        new_emb_w = torch.zeros((v_pad, old_emb.size(1)), dtype=old_emb.dtype)
        new_emb_w[: len(old_ids)] = old_emb[old_ids]
        new_emb = torch.nn.Embedding(v_pad, old_emb.size(1))
        new_emb.weight.data.copy_(new_emb_w)
        m.core.llm.set_input_embeddings(new_emb)
        # Keep tied lm_head matching new vocab size cleanly
        if hasattr(m.core.llm, "lm_head") and m.core.llm.lm_head is not None:
            new_lm = torch.nn.Linear(old_emb.size(1), v_pad, bias=False)
            new_lm.weight = new_emb.weight  # tied!
            m.core.llm.lm_head = new_lm
        for cfg_obj in (m.core.llm.config, m.core._llm_base_model().config):
            cfg_obj.vocab_size = v_pad
            for tok_attr in ("bos_token_id", "eos_token_id", "pad_token_id"):
                val = getattr(cfg_obj, tok_attr, None)
                if isinstance(val, int) and val in old_to_new:
                    setattr(cfg_obj, tok_attr, int(old_to_new[val]))
        if hasattr(m.config, "llm_config") and isinstance(m.config.llm_config, dict):
            m.config.llm_config["vocab_size"] = v_pad
        if hasattr(m.core.config, "llm_config") and isinstance(m.core.config.llm_config, dict):
            m.core.config.llm_config["vocab_size"] = v_pad
    # Save weights & config, then re-write pruned tokenizer files + verify llm_config.json!
    m.save_pretrained(pruned_dir)
    _ = prune_qwen_bpe_vocab(full_dir, pruned_dir, lang="en")
    lc_p = pruned_dir / "llm_config.json"
    if lc_p.is_file():
        lc = json.loads(lc_p.read_text(encoding="utf-8"))
        lc["vocab_size"] = v_pad
        lc["num_hidden_layers"] = llm_layers
        lc["max_window_layers"] = llm_layers
        if isinstance(lc.get("layer_types"), list):
            lc["layer_types"] = lc["layer_types"][:llm_layers]
        for tok_attr in ("bos_token_id", "eos_token_id", "pad_token_id"):
            val = lc.get(tok_attr)
            if isinstance(val, int) and val in old_to_new:
                lc[tok_attr] = int(old_to_new[val])
        lc_p.write_text(json.dumps(lc, indent=2), encoding="utf-8")

    # Round-trip reload verification of pruned checkpoint!
    m_check = DotsTtsModel.from_pretrained(str(pruned_dir))
    assert len(m_check.core._llm_base_model().layers) == llm_layers
    assert int(m_check.core.llm.get_input_embeddings().weight.shape[0]) == v_pad
    test_ids = m_check.tokenizer.encode("[文本]Chapter 1. Every breath.[文本对应语音]<|audio_gen_start|>", add_special_tokens=False)
    assert max(test_ids) < v_pad, f"Out-of-range token id {max(test_ids)} >= {v_pad}"
    print(f"[StageB3] Pruned checkpoint reload PASS: layers={llm_layers}, vocab={v_pad}, test_tokens={len(test_ids)}", flush=True)
    del m, m_check
    vol_tgr.commit()

    summary = json.loads((out_dir / "stage_b_summary.json").read_text(encoding="utf-8"))
    summary["pruned_model"] = str(pruned_dir)
    summary["vocab_prune"] = {k: v for k, v in vinfo.items() if k not in ("old_ids_ordered", "old_to_new")}
    summary["wall_s"] = round(time.time() - t0, 1)
    (out_dir / "stage_b_summary.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    vol_tgr.commit()
    return summary


# ---------------------------------------------------------------------------
# Stage 4: Full Verification (ISTFTNet48k EN/ZH/JA + Final TGR Mini + 4-Core CPU INT8 Bench)
# ---------------------------------------------------------------------------

BENCH_PASSAGES = {
    "ib_opening": (
        "Chapter 1. The rainforest was thick with wet green heat. "
        "Every breath carried the heavy scent of rotting leaves, damp bark, and dark mud. "
        "Zhen Jin pushed past a curtain of dripping vines, his hand resting on the hilt of his sword "
        "as his eyes scanned the shadows ahead. Something was moving between the massive trunks, "
        "too quiet for a wild boar and far too patient."
    ),
    "ri_opening": (
        "The door to the Rose and Thorn swung open, spilling warm amber light across the cobblestones. "
        "Royce paused in the threshold, his dark cloak still heavy with autumn rain, "
        "and studied the crowded tavern with eyes that missed nothing."
    ),
    "female_voice05": (
        "Wait here by the lantern, she whispered, pulling her hood tighter against the wind. "
        "If the patrol passes the bridge before midnight, we take the lower trail through the orchard."
    ),
}


@app.function(
    image=eval_image,
    gpu="H100",
    cpu=8,
    memory=32768,
    timeout=1800,
    volumes=ALL_VOLS,
    secrets=[modal.Secret.from_name("huggingface")],
)
def eval_istftnet_and_stage_b(
    vocos_v3_dir: str = "/vol/mini_mf/vocos_48k_v3_multi/best",
    stage_b_model_dir: str = "/vol/mini_mf/tgr_mini_8l_cfg0/final_en_pruned/model",
    run_stage_b_eval: bool = True,
) -> dict:
    import librosa
    import numpy as np
    import pyloudnorm as pyln
    import soundfile as sf
    import torch
    import whisper
    from jiwer import wer as calc_wer
    from scipy.signal import resample_poly
    from transformers import AutoFeatureExtractor, WavLMForXVector

    sys.path.insert(0, "/opt/mini_mf")
    from vocos_48k_v2 import Vocos48kV2
    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    vol_tgr.reload()
    vol_lotm.reload()
    vol_marine.reload()

    out_dir = VOL_TGR / "mini_mf" / "eval_istftnet_stage_b"
    out_dir.mkdir(parents=True, exist_ok=True)

    def norm_lufs(wav: np.ndarray) -> np.ndarray:
        meter = pyln.Meter(48000)
        l = meter.integrated_loudness(wav.astype(np.float64))
        if math.isfinite(l) and l > -60.0:
            wav = wav * (10.0 ** (max(-12.0, min(12.0, -20.0 - l)) / 20.0))
        mx = float(np.max(np.abs(wav)))
        if mx > 0.84:
            wav = wav * (0.84 / mx)
        return wav.astype(np.float32)

    vocos_v3 = Vocos48kV2.from_pretrained(vocos_v3_dir, device="cuda").eval()
    vocos_v2 = Vocos48kV2.from_pretrained(VOCOS_V2_BEST, device="cuda").eval()
    utmos = torch.hub.load("tarepan/SpeechMOS:v1.2.0", "utmos22_strong", trust_repo=True).to("cuda").eval()
    fe = AutoFeatureExtractor.from_pretrained("microsoft/wavlm-base-plus-sv")
    wavlm = WavLMForXVector.from_pretrained("microsoft/wavlm-base-plus-sv").to("cuda").eval()
    asr = whisper.load_model("base.en", device="cuda")

    def norm_txt(s: str) -> str:
        return re.sub(r"[^a-z0-9 ]+", "", s.lower()).strip()

    def seam_ratio(lat_btd: torch.Tensor) -> float:
        """Compute 160 ms patch-boundary velocity discontinuity ratio (1.00 = zero seam!)."""
        x = lat_btd[0].float().cpu()  # [T, 128]
        d = (x[1:] - x[:-1]).norm(dim=-1)
        if len(d) < 12:
            return 1.0
        bnd = d[3::4]
        intr = torch.cat([d[0::4], d[1::4], d[2::4]])
        return round(float(bnd.mean().item() / max(1e-6, intr.mean().item())), 3)

    def score_wav(w48: np.ndarray, ref_emb: np.ndarray | None = None, ref_text: str | None = None):
        w16 = resample_poly(w48, 1, 3).astype(np.float32)
        with torch.no_grad():
            u = float(utmos(torch.from_numpy(w16).unsqueeze(0).to("cuda"), sr=16000).item())
            inp = fe(w16, sampling_rate=16000, return_tensors="pt").to("cuda")
            e = wavlm(**inp).embeddings[0].float().cpu().numpy()
            e = e / (np.linalg.norm(e) + 1e-12)
        res: dict[str, Any] = {"utmos": round(u, 3)}
        if ref_emb is not None:
            res["wavlm_sim"] = round(float(np.dot(e, ref_emb)), 4)
        if ref_text is not None:
            hyp = asr.transcribe(w16, fp16=True)["text"]
            res["wer"] = round(float(calc_wer(norm_txt(ref_text), norm_txt(hyp))), 4)
            f0 = librosa.yin(w16, fmin=65, fmax=360, sr=16000)
            voiced = f0[(f0 > 70) & (f0 < 340)]
            res["f0_hz"] = round(float(np.median(voiced)) if len(voiced) > 10 else 0.0, 1)
        return res, e

    report: dict[str, Any] = {"vocoder_ab_roundtrip": {}, "tgr_stage_b": {}}

    # --- PART A: EN / ZH / JA round-trip A/B: BigVGAN vs Vocos48kV2 vs Vocos48kV3 ---
    rt_t = DotsTtsRuntime.from_pretrained(TEACHER_TGR, precision="bfloat16", optimize=False, max_generate_length=512)
    bv_inf = rt_t.model._get_vocoder_inference()

    for lang, cache_path in [
        ("en_tgr", Path("/vol/mini_mf/latents_cache/val/shard_00.pt")),
        ("zh_lotm", Path("/vol/mini_mf/latents_cache_lotm/val/shard_00.pt")),
        ("ja_marine", Path("/vol/mini_mf/latents_cache_marine/val/shard_00.pt")),
    ]:
        items = torch.load(cache_path, map_location="cpu", weights_only=False)
        picks = [x for x in items if x["n_samples"] >= 48000 * 3][:8]
        metrics: dict[str, list] = {"gt": [], "bigvgan": [], "vocos_v2": [], "vocos_v3": []}
        for idx, rec in enumerate(picks):
            gt_w, _ = sf.read(rec["audio_path"], dtype="float32")
            if gt_w.ndim > 1:
                gt_w = gt_w.mean(axis=1)
            gt_w = norm_lufs(gt_w[: rec["n_samples"]])
            m_gt, emb_gt = score_wav(gt_w)
            metrics["gt"].append(m_gt["utmos"])

            m_q, logs_q = rec["latents_fp16"].float().chunk(2, dim=0)
            gen = torch.Generator().manual_seed(99 + idx)
            z = (m_q + torch.randn(m_q.shape, generator=gen) * torch.exp(logs_q)).transpose(0, 1).unsqueeze(0).to("cuda")
            with torch.no_grad():
                w_bv = norm_lufs(bv_inf.decode_latents(z).float().cpu().squeeze().numpy())
                w_v2 = norm_lufs(vocos_v2.decode_latents(z).float().cpu().squeeze().numpy())
                w_v3 = norm_lufs(vocos_v3.decode_latents(z).float().cpu().squeeze().numpy())
            for k, w in [("bigvgan", w_bv), ("vocos_v2", w_v2), ("vocos_v3", w_v3)]:
                sc, _ = score_wav(w, emb_gt)
                metrics[k].append(sc)
                if idx < 2:
                    sf.write(str(out_dir / f"rt_{lang}_{idx}_{k}.wav"), w, 48000, subtype="PCM_16")
            if idx < 2:
                sf.write(str(out_dir / f"rt_{lang}_{idx}_gt.wav"), gt_w, 48000, subtype="PCM_16")

        report["vocoder_ab_roundtrip"][lang] = {
            "gt_utmos": round(float(np.mean(metrics["gt"])), 3),
            **{
                k: {
                    "utmos": round(float(np.mean([x["utmos"] for x in metrics[k]])), 3),
                    "wavlm_sim": round(float(np.mean([x["wavlm_sim"] for x in metrics[k]])), 4),
                }
                for k in ("bigvgan", "vocos_v2", "vocos_v3")
            },
        }
        print(f"[Roundtrip {lang:10s}] {report['vocoder_ab_roundtrip'][lang]}", flush=True)

    del rt_t
    torch.cuda.empty_cache()

    # --- PART B: End-to-End Stage B TGR Mini (8L pruned LLM + 4L PE + 18L CFG0 DiT + Vocos48kV3 / BigVGAN) ---
    if run_stage_b_eval and Path(stage_b_model_dir).is_dir():
        anchor_wav = str(VOL_TGR / "dataset" / "anchors" / "master_anchor.wav")
        anchor_txt = (VOL_TGR / "dataset" / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip()
        aw, _ = sf.read(anchor_wav, dtype="float32")
        _, anchor_emb = score_wav(norm_lufs(aw))

        rt_b = DotsTtsRuntime.from_pretrained(stage_b_model_dir, precision="bfloat16", optimize=False, max_generate_length=512)
        bv_b = rt_b.model._get_vocoder_inference()

        for nfe in (4, 6):
            for vname in ("bv", "v2", "v3"):
                report["tgr_stage_b"][f"mini_8l_nfe{nfe}__{vname}"] = {}
            for pkey, ptxt in BENCH_PASSAGES.items():
                prep = rt_b._prepare_inputs(text=ptxt, prompt_audio_path=anchor_wav, prompt_text=anchor_txt, template_name=None)
                seed_everything(42)
                lat = torch.cat(
                    [lp.float() for lp in rt_b.model._generate_latents_stream(prep, precision="bfloat16", ode_method="euler", num_steps=nfe, guidance_scale=0.0, speaker_scale=1.5)],
                    dim=1,
                )
                sr_val = seam_ratio(lat)
                with torch.no_grad():
                    for vname, fn in [("bv", bv_b.decode_latents), ("v2", vocos_v2.decode_latents), ("v3", vocos_v3.decode_latents)]:
                        w = norm_lufs(fn(lat).float().cpu().squeeze().numpy())
                        sf.write(str(out_dir / f"mini8l_nfe{nfe}_{vname}__{pkey}.wav"), w, 48000, subtype="PCM_16")
                        sc, _ = score_wav(w, anchor_emb, ref_text=ptxt)
                        sc["dur_s"] = round(len(w) / 48000.0, 2)
                        sc["seam_ratio"] = sr_val
                        report["tgr_stage_b"][f"mini_8l_nfe{nfe}__{vname}"][pkey] = sc
            for vname in ("bv", "v2", "v3"):
                d = report["tgr_stage_b"][f"mini_8l_nfe{nfe}__{vname}"]
                d["_avg"] = {
                    "utmos": round(float(np.mean([v["utmos"] for v in d.values()])), 3),
                    "wavlm_sim": round(float(np.mean([v["wavlm_sim"] for v in d.values()])), 4),
                    "wer": round(float(np.mean([v["wer"] for v in d.values()])), 4),
                    "f0_hz": round(float(np.mean([v["f0_hz"] for v in d.values()])), 1),
                    "seam_ratio": round(float(np.mean([v["seam_ratio"] for v in d.values()])), 3),
                }
                print(f"  [StageB mini_8l_nfe{nfe}__{vname:8s}] avg={d['_avg']}", flush=True)

    (out_dir / "eval_report.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    vol_tgr.commit()
    return report


@app.function(
    image=base_image,
    cpu=4,
    memory=16384,
    timeout=900,
    volumes={str(VOL_TGR): vol_tgr},
)
def bench_stage_b_cpu(
    vocos_v3_dir: str = "/vol/mini_mf/vocos_48k_v3_multi/best",
    stage_b_model_dir: str = "/vol/mini_mf/tgr_mini_8l_cfg0/final_en_pruned/model",
) -> dict:
    """Real 4-thread CPU INT8 streaming benchmark for full Stage B dots.tts-mini-tgr!"""
    import numpy as np
    import torch
    from transformers.cache_utils import DynamicCache

    sys.path.insert(0, "/opt/mini_mf")
    from vocos_48k_v2 import Vocos48kV2
    from dots_tts.models.dots_tts.model import DotsTtsModel
    from dots_tts.modules.backbone.dit_inference import CachedDiTRunner

    vol_tgr.reload()
    torch.set_num_threads(4)
    torch.set_num_interop_threads(1)

    res: dict[str, Any] = {"threads": 4}

    # 1. Vocos48kV3 streaming CPU
    voc = Vocos48kV2.from_pretrained(vocos_v3_dir, device="cpu").eval()
    voc_m = sum(p.numel() for p in voc.parameters()) / 1e6
    st = voc.init_stream_state(batch_size=1, device=torch.device("cpu"))
    zp = torch.randn(1, 4, 128)
    for _ in range(5):
        _ = voc.stream_step(zp, st)
    vt = []
    for _ in range(30):
        t0 = time.perf_counter()
        _ = voc.stream_step(zp, st)
        vt.append((time.perf_counter() - t0) * 1000.0)
    res["vocoder_params_m"] = round(voc_m, 2)
    res["vocoder_cpu_ms"] = round(float(np.median(vt)), 2)

    # 2. Full Stage B model accounting + INT8 latency
    model = DotsTtsModel.from_pretrained(stage_b_model_dir).eval()
    llm_base = model.core._llm_base_model()
    pe = model.core.patch_encoder
    dit = model.core.velocity_field_predictor

    llm_m = sum(p.numel() for p in llm_base.parameters()) / 1e6
    pe_m = sum(p.numel() for p in pe.parameters()) / 1e6
    dit_m = sum(p.numel() for p in dit.parameters()) / 1e6
    proj_m = (
        sum(p.numel() for p in model.core.hidden_proj.parameters())
        + sum(p.numel() for p in model.core.latent_proj.parameters())
        + sum(p.numel() for p in model.core.coordinate_proj.parameters())
        + sum(p.numel() for p in model.core.xvec_proj.parameters())
        + sum(p.numel() for p in model.core.eos_proj.parameters())
        + sum(p.numel() for p in model.xvector_extractor.parameters())
    ) / 1e6
    # Note: AudioVAE encoder (~53M) only runs ONCE on reference prompt (or cached!); inference total excludes 128M BigVGAN!
    res["params_m"] = {
        "llm_8l_en_pruned": round(llm_m, 2),
        "pe_4l": round(pe_m, 2),
        "dit_18l_cfg0": round(dit_m, 2),
        "vocoder_vocos48k_v3": round(voc_m, 2),
        "projs_and_campplus": round(proj_m, 2),
        "total_inference_m": round(llm_m + pe_m + dit_m + voc_m + proj_m, 2),
        "orig_soar_v2_m": 2153.2,
    }
    res["llm_layers"] = len(llm_base.layers)
    res["vocab_size"] = int(llm_base.config.vocab_size)

    # LLM 8L INT8 1-token step
    llm_q = torch.ao.quantization.quantize_dynamic(copy.deepcopy(llm_base), {torch.nn.Linear}, dtype=torch.qint8)
    kv = DynamicCache()
    with torch.no_grad():
        _ = llm_q(inputs_embeds=torch.randn(1, 100, 1536), past_key_values=kv, use_cache=True)
        tok = torch.randn(1, 1, 1536)
        for _ in range(3):
            _ = llm_q(inputs_embeds=tok, past_key_values=kv, use_cache=True)
        lt = []
        for _ in range(25):
            t0 = time.perf_counter()
            _ = llm_q(inputs_embeds=tok, past_key_values=kv, use_cache=True)
            lt.append((time.perf_counter() - t0) * 1000.0)
    res["llm_8l_int8_ms"] = round(float(np.median(lt)), 2)

    # PE 4L INT8
    pe_inf = model._get_patch_encoder_inference()
    for layer in pe_inf.encoder.encoder.layers:
        layer.attn.qkv_proj = torch.ao.quantization.quantize_dynamic(layer.attn.qkv_proj, {torch.nn.Linear}, dtype=torch.qint8)
        layer.attn.o_proj = torch.ao.quantization.quantize_dynamic(layer.attn.o_proj, {torch.nn.Linear}, dtype=torch.qint8)
        layer.ffn = torch.ao.quantization.quantize_dynamic(layer.ffn, {torch.nn.Linear}, dtype=torch.qint8)
    pe_inf.encoder.in_proj = torch.ao.quantization.quantize_dynamic(pe_inf.encoder.in_proj, {torch.nn.Linear}, dtype=torch.qint8)
    pe_inf.encoder.out_proj = torch.ao.quantization.quantize_dynamic(pe_inf.encoder.out_proj, {torch.nn.Linear}, dtype=torch.qint8)
    pe_st = None
    _, pe_st = pe_inf.prefill_with_state(torch.randn(1, 40, 128), pe_st, optimize=False)
    pin = torch.randn(1, 4, 128)
    for _ in range(3):
        _, pe_st = pe_inf.decode_patch_with_state(pin, pe_st, optimize=False)
    pt = []
    for _ in range(20):
        t0 = time.perf_counter()
        _, pe_st = pe_inf.decode_patch_with_state(pin, pe_st, optimize=False)
        pt.append((time.perf_counter() - t0) * 1000.0)
    res["pe_4l_int8_ms"] = round(float(np.median(pt)), 2)

    # DiT 18L INT8 (4-step & 6-step, 1 branch!)
    for nfe in (4, 6):
        md = DotsTtsModel.from_pretrained(stage_b_model_dir).eval()
        md.set_optimize(False)
        solver = md._get_dit_solver(solver_mode="meanflow")
        fdit = solver.context.dit
        fdit.input_layer = torch.ao.quantization.quantize_dynamic(fdit.input_layer, {torch.nn.Linear}, dtype=torch.qint8)
        fdit.fused_adaln = torch.ao.quantization.quantize_dynamic(fdit.fused_adaln, {torch.nn.Linear}, dtype=torch.qint8)
        fdit.output_layer = torch.ao.quantization.quantize_dynamic(fdit.output_layer, {torch.nn.Linear}, dtype=torch.qint8)
        for blk in fdit.blocks:
            blk.attn.qkv_proj = torch.ao.quantization.quantize_dynamic(blk.attn.qkv_proj, {torch.nn.Linear}, dtype=torch.qint8)
            blk.attn.o_proj = torch.ao.quantization.quantize_dynamic(blk.attn.o_proj, {torch.nn.Linear}, dtype=torch.qint8)
            blk.ffn = torch.ao.quantization.quantize_dynamic(blk.ffn, {torch.nn.Linear}, dtype=torch.qint8)
        runner = CachedDiTRunner(
            context=solver.context, capacity_patches=64, capacity_tokens=320,
            dtype=torch.float32, device=torch.device("cpu"), attn_backend="sdpa",
            compile_step=False, branch_multiplier=1,
        )
        cache = runner.allocate_cache(batch_size=1, nfe=nfe)
        g_cond = torch.randn(1, 1024)
        tg = torch.linspace(0.0, 1.0, nfe + 1)
        all_mods = torch.stack([fdit.fused_adaln(fdit.build_condition(tg[oi:oi+1], duration=(tg[oi+1]-tg[oi]).view(1), g_cond=g_cond)) for oi in range(nfe)], dim=0)
        runner.prefill(kv_cache=cache, prefix_sequence=torch.randn(1, 50, 1024), all_mods_by_ode=all_mods, cfg_prefix_sequence=None)
        prev_u, cur_h, z = torch.randn(1, 5, 1024), torch.randn(1, 1, 1024), torch.randn(1, 4, 128)
        dt_l = []
        for si in range(18):
            vt_idx = 50 + si * 5
            _, sm = runner.masks_for(valid_persistent_tokens=vt_idx)
            rc, rs = runner.rotary_for(start_pos=vt_idx)
            t0 = time.perf_counter()
            with torch.no_grad():
                zc = z
                for oi in range(nfe):
                    vel, nk, nv = runner.step(zc, prev_unit=prev_u, current_hidden=cur_h, all_mods=all_mods[oi], cache_k=cache.cache_k[oi], cache_v=cache.cache_v[oi], rotary_cos=rc, rotary_sin=rs, sdpa_mask=sm)
                    cache.cache_k[oi, :, :, :, vt_idx:vt_idx+5, :].copy_(nk)
                    cache.cache_v[oi, :, :, :, vt_idx:vt_idx+5, :].copy_(nv)
                    zc = zc + (1.0 / nfe) * vel
            el = (time.perf_counter() - t0) * 1000.0
            if si >= 3:
                dt_l.append(el)
        res[f"dit_18l_nfe{nfe}_int8_ms"] = round(float(np.median(dt_l)), 2)
        tot = res["llm_8l_int8_ms"] + res["pe_4l_int8_ms"] + res[f"dit_18l_nfe{nfe}_int8_ms"] + res["vocoder_cpu_ms"]
        res[f"total_nfe{nfe}_ms"] = round(tot, 2)
        res[f"rtf_4core_cpu_nfe{nfe}"] = round(tot / 160.0, 3)

    print("[STAGE B CPU BENCH]", json.dumps(res, indent=2), flush=True)
    return res


@app.function(
    image=base_image,
    cpu=4,
    memory=32768,
    timeout=900,
    volumes={str(VOL_TGR): vol_tgr},
)
def prune_existing_stage_b(
    run_name: str = "tgr_mini_12l_cfg0",
    llm_layers: int = 12,
    lang: str = "en",
    src_model_dir: str = "",
) -> dict:
    """CPU-only lossless BPE vocab pruning + reload verification on any trained checkpoint!"""
    import shutil
    import torch
    from dots_tts.models.dots_tts.model import DotsTtsModel

    vol_tgr.reload()
    out_dir = VOL_TGR / "mini_mf" / run_name
    full_dir = Path(src_model_dir) if src_model_dir else (out_dir / "final_fullvocab" / "model")
    pruned_dir = out_dir / f"final_{lang}_pruned" / "model"
    print(f"[VocabPrune CPU] Pruning Qwen2.5 vocab ({lang} lossless) {full_dir} -> {pruned_dir}...", flush=True)
    m = DotsTtsModel.from_pretrained(str(full_dir))
    vinfo = prune_qwen_bpe_vocab(full_dir, pruned_dir, lang=lang)
    old_ids = torch.tensor(vinfo["old_ids_ordered"], dtype=torch.long)
    old_to_new = vinfo["old_to_new"]
    v_exact = len(old_ids)
    with torch.no_grad():
        old_emb = m.core.llm.get_input_embeddings().weight.data
        new_emb = torch.nn.Embedding(v_exact, old_emb.size(1))
        new_emb.weight.data.copy_(old_emb[old_ids])
        m.core.llm.set_input_embeddings(new_emb)
        if hasattr(m.core.llm, "lm_head") and m.core.llm.lm_head is not None:
            new_lm = torch.nn.Linear(old_emb.size(1), v_exact, bias=False)
            new_lm.weight = new_emb.weight
            m.core.llm.lm_head = new_lm
        for cfg_obj in (m.core.llm.config, m.core._llm_base_model().config):
            cfg_obj.vocab_size = v_exact
            for tok_attr in ("bos_token_id", "eos_token_id", "pad_token_id"):
                val = getattr(cfg_obj, tok_attr, None)
                if isinstance(val, int) and val in old_to_new:
                    setattr(cfg_obj, tok_attr, int(old_to_new[val]))
    m.save_pretrained(pruned_dir)
    _ = prune_qwen_bpe_vocab(full_dir, pruned_dir, lang=lang)
    lc_p = pruned_dir / "llm_config.json"
    if lc_p.is_file():
        lc = json.loads(lc_p.read_text(encoding="utf-8"))
        lc["vocab_size"] = v_exact
        lc["num_hidden_layers"] = llm_layers
        lc["max_window_layers"] = llm_layers
        if isinstance(lc.get("layer_types"), list):
            lc["layer_types"] = lc["layer_types"][:llm_layers]
        for tok_attr in ("bos_token_id", "eos_token_id", "pad_token_id"):
            val = lc.get(tok_attr)
            if isinstance(val, int) and val in old_to_new:
                lc[tok_attr] = int(old_to_new[val])
        lc_p.write_text(json.dumps(lc, indent=2), encoding="utf-8")

    # Also bundle universal Vocos48kV3 + master anchor into the pruned model directory!
    v3_src = VOL_TGR / "mini_mf" / "vocos_48k_v3_multi" / "best"
    if v3_src.is_dir():
        v3_dst = pruned_dir / "vocos_48k_v3"
        if v3_dst.exists():
            shutil.rmtree(v3_dst)
        shutil.copytree(v3_src, v3_dst)

    m_check = DotsTtsModel.from_pretrained(str(pruned_dir))
    assert len(m_check.core._llm_base_model().layers) == llm_layers
    assert int(m_check.core.llm.get_input_embeddings().weight.shape[0]) == v_exact
    assert len(m_check.tokenizer) == v_exact, f"tokenizer len {len(m_check.tokenizer)} != {v_exact}"
    test_ids = m_check.tokenizer.encode("[文本]Chapter 1. Every breath.[文本对应语音]<|audio_gen_start|>", add_special_tokens=False)
    assert max(test_ids) < v_exact
    print(f"[VocabPrune CPU] Pruned reload PASS: layers={llm_layers}, vocab={v_exact}, test_tokens={len(test_ids)}", flush=True)
    del m, m_check
    vol_tgr.commit()
    return {
        "pruned_model": str(pruned_dir),
        "old_vocab_size": vinfo["old_vocab_size"],
        "new_vocab_size": v_exact,
        "embed_params_saved_m": round((vinfo["old_vocab_size"] - v_exact) * 1536 / 1e6, 2),
    }


@app.local_entrypoint()
def main(
    stage: str = "bench-arch",
    vocoder_steps: int = 22000,
    depthwise_sep: bool = False,
    llm_layers: int = 12,
    llm_steps: int = 2500,
    adapt_steps: int = 600,
):
    out_local = SCRIPT_DIR / "out" / "mini_mf" / "istftnet_stage_b"
    out_local.mkdir(parents=True, exist_ok=True)
    run_name = f"tgr_mini_{llm_layers}l_cfg0"
    stage_b_model_dir = f"/vol/mini_mf/{run_name}/final_en_pruned/model"

    if stage == "bench-arch":
        r = bench_arch_and_vocab.remote()
        (out_local / "bench_arch.json").write_text(json.dumps(r, indent=2))
        print("BENCH ARCH DONE:", json.dumps(r, indent=2), flush=True)
        return

    if stage in ("train-istftnet", "train-vocos-v3", "all"):
        print(f"=== Stage 2: Training Universal Multilingual Vocos48kV3 (n_fft=960, dim=512, 10L, {vocoder_steps} steps) ===", flush=True)
        s = train_istftnet.remote(max_steps=vocoder_steps)
        (out_local / "vocos_v3_summary.json").write_text(json.dumps(s, indent=2))
        print("VOCOS V3 DONE:", json.dumps(s, indent=2), flush=True)

    if stage in ("eval-vocoder",):
        r = eval_istftnet_and_stage_b.remote(run_stage_b_eval=False)
        (out_local / "eval_vocoder_only.json").write_text(json.dumps(r, indent=2))
        print("EVAL VOCODER:", json.dumps(r, indent=2), flush=True)

    if stage in ("stage-b-llm", "stage-b-and-eval", "all"):
        print(f"=== Stage 3: TGR Stage B (LLM 28L->{llm_layers}L, {llm_steps} steps + {adapt_steps} DiT adapt + EN Vocab Prune) ===", flush=True)
        sb = train_stage_b_llm.remote(llm_layers=llm_layers, llm_steps=llm_steps, adapt_steps=adapt_steps, run_name=run_name)
        (out_local / "stage_b_summary.json").write_text(json.dumps(sb, indent=2))
        print("STAGE B DONE:", json.dumps(sb, indent=2), flush=True)

    if stage == "prune-stage-a-and-eval":
        run_a = "tgr_mini_28l_cfg0"
        model_a = f"/vol/mini_mf/{run_a}/final_en_pruned/model"
        print("=== Lossless EN Vocab Prune on Stage A (28L LLM + 4L PE + 18L CFG0 DiT) + Vocos48kV3 Eval ===", flush=True)
        pr = prune_existing_stage_b.remote(run_name=run_a, llm_layers=28, lang="en", src_model_dir=CFG0_18L_MODEL)
        (out_local / "prune_28l_summary.json").write_text(json.dumps(pr, indent=2))
        print("PRUNE 28L DONE:", json.dumps(pr, indent=2), flush=True)
        q_call = eval_istftnet_and_stage_b.spawn(stage_b_model_dir=model_a, run_stage_b_eval=True)
        c_call = bench_stage_b_cpu.spawn(stage_b_model_dir=model_a)
        q_res = q_call.get()
        c_res = c_call.get()
        (out_local / "eval_28l_report.json").write_text(json.dumps(q_res, indent=2))
        (out_local / "cpu_28l_bench.json").write_text(json.dumps(c_res, indent=2))
        print("FINAL 28L EVAL:", json.dumps(q_res, indent=2), flush=True)
        print("FINAL 28L CPU BENCH:", json.dumps(c_res, indent=2), flush=True)
        return

    if stage == "prune-and-eval":
        print(f"=== Stage 3b (CPU): Lossless EN Vocab Prune on {run_name} ===", flush=True)
        pr = prune_existing_stage_b.remote(run_name=run_name, llm_layers=llm_layers, lang="en")
        (out_local / "prune_summary.json").write_text(json.dumps(pr, indent=2))
        print("PRUNE DONE:", json.dumps(pr, indent=2), flush=True)

    if stage in ("eval-all", "stage-b-and-eval", "prune-and-eval", "all"):
        print("=== Stage 4: Full Verification (Vocos48kV3 EN/ZH/JA + Final TGR Stage B + 4-Core CPU INT8 Bench) ===", flush=True)
        q_call = eval_istftnet_and_stage_b.spawn(stage_b_model_dir=stage_b_model_dir, run_stage_b_eval=True)
        c_call = bench_stage_b_cpu.spawn(stage_b_model_dir=stage_b_model_dir)
        q_res = q_call.get()
        c_res = c_call.get()
        (out_local / "eval_report.json").write_text(json.dumps(q_res, indent=2))
        (out_local / "stage_b_cpu_bench.json").write_text(json.dumps(c_res, indent=2))
        print("FINAL EVAL:", json.dumps(q_res, indent=2), flush=True)
        print("FINAL CPU BENCH:", json.dumps(c_res, indent=2), flush=True)
