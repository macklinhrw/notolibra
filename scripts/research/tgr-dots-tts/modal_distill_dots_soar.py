"""Universal Reusable Distillation Pipeline for any 48 kHz `dots.tts-soar` Model -> `dots.tts-mini`.

Fused 3-training-stage (~$7.50 / model on 4x H100!) zero-artifact recipe:
  1. Stage 1 (`pe`):   24L -> 4L causal PatchEncoder distillation (305.5M -> 53.7M, val_cos >= 0.9997, ~3 min)
  2. Stage 2 (`llm`):  28L -> 8L Qwen2.5 LLM distillation directly on top of 4L PE (~8 min, no DiT calls!)
                       matching teacher hidden states (2.5x audio-span weight), hidden_proj(h), eos_proj(h), & hints
  3. Stage 3 (`dit`):  Pure 100% dt=0 CFG-distilled 18L DiT + hidden_proj (~17 min) trained DIRECTLY on the
                       exact 4L PE + 8L LLM conditioning (duration_embedder zero-frozen -> native single-branch
                       NO-CFG 6-step Euler + cross-patch 160 ms seam continuity loss!)
                       + lossless language-aware BPE vocab pruning (en/zh/ja) + reload self-test + asset bundle
  4. Stage 4 (`eval`): Side-by-side Teacher (20-pass BigVGAN & Vocos48kV3) vs Mini-8L (4/6-step BigVGAN & Vocos48kV3)
                       measuring UTMOS, WavLM-SV, 160 ms seam ratio, HF sharpness (d1/rms), and Whisper medium CER.

Strictly respects <= 4 concurrent GPUs on Modal workspace `mreevewi`.

Examples:
  modal run modal_distill_dots_soar.py --target zh_wuwen --stage all
  modal run modal_distill_dots_soar.py --target ja_marine --stage all
"""

from __future__ import annotations

import copy
import json
import math
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("dots-soar-universal-distill")

vol_tgr = modal.Volume.from_name("tts-tgr", create_if_missing=True)
vol_lotm = modal.Volume.from_name("tts-lotm", create_if_missing=False)
vol_marine = modal.Volume.from_name("tts-marine", create_if_missing=False)

VOL_TGR = Path("/vol_tgr")
VOL_LOTM = Path("/vol_lotm")
VOL_MARINE = Path("/vol_marine")

ALL_VOLS = {
    str(VOL_TGR): vol_tgr,
    str(VOL_LOTM): vol_lotm,
    str(VOL_MARINE): vol_marine,
}

DEFAULT_VOCOS_V3 = "/vol_tgr/mini_mf/vocos_48k_v3_multi/best"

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
    )
)

base_image = _core_image.add_local_file(
    str(SCRIPT_DIR / "vocos_48k_v2.py"), "/opt/mini_mf/vocos_48k_v2.py"
)

eval_image = _core_image.run_commands("pip install -q openai-whisper speechmos").add_local_file(
    str(SCRIPT_DIR / "vocos_48k_v2.py"), "/opt/mini_mf/vocos_48k_v2.py"
)

# ---------------------------------------------------------------------------
# Target Presets (ZH Wu Wen, JA Marine)
# ---------------------------------------------------------------------------

TARGET_PRESETS: dict[str, dict[str, Any]] = {
    "zh_wuwen": {
        "name": "zh_wuwen",
        "lang": "zh",
        "target_vol_root": "/vol_lotm",
        "teacher_model_path": "/vol/runs/wuwen_soar_v1/checkpoint-00000900/model",
        "train_config_path": "/vol/runs/wuwen_soar_v1/train_config.yaml",
        "latents_cache_dir": "/vol_tgr/mini_mf/latents_cache_lotm",
        "anchor_wav": "/vol/dataset/anchors/master_anchor.wav",
        "anchor_txt": "/vol/dataset/anchors/master_anchor.txt",
        "assets_dirs": ["/vol/dataset/anchors", "/vol/dataset/speed_bank"],
        "distill_cfg_scale": 1.15,
        "speaker_scale": 1.5,
        "out_root": "/vol_tgr/mini_mf/distilled/zh_wuwen",
        "eval_passages": {
            "01_victorian_narration": (
                "浓雾笼罩的廷根市正值深夜，煤气路灯在潮湿的石板路上投下昏黄而摇曳的光晕。"
                "他微微压低礼帽，将那本泛黄的笔记收入怀中，转身消失在寂静的街角。"
            ),
            "02_suspense_climax": (
                "灰雾之上，古老的青铜长桌静静矗立。"
                "就在他睁开双眼的刹那，一阵仿佛来自远古深渊的低语骤然在耳畔回荡，令人不寒而栗。"
            ),
            "03_dialogue_in_narration": (
                "“你真的确定要走这条路吗？”老人缓缓抬起头，浑浊的双眼里闪过一丝难以察觉的忧虑，"
                "“一旦踏入这扇门，便再也没有回头的余地了。”"
            ),
            "05_polyphones_hard": (
                "银行的经理重新整理了长长的账单，觉得这件事大有作为，"
                "便朝朝阳升起的方向走去，一路上还哼着欢快的音乐，丝毫不觉得累。"
            ),
        },
        "vocab_test_strings": [
            "[文本]沿着水泥砌成的道路，向着绿色掩映中的三层砖石房屋靠拢，那是廷根大学的办公楼。\n"
            "[ZH]浓雾笼罩的廷根市正值深夜，“你真的确定要走这条路吗？”一三四九年六月二十八日！[文本对应语音]<|audio_gen_start|>",
            "<|audio_comp_start|><|audio_comp_span|><|audio_comp_end|><|audio_gen_start|><|audio_gen_span|><|audio_gen_end|><|text_cond_end|>",
        ],
    },
    "ja_marine": {
        "name": "ja_marine",
        "lang": "ja",
        "target_vol_root": "/vol_marine",
        "teacher_model_path": "/vol/runs/marine_soar_emo_v2/checkpoint-00001200/model",
        "train_config_path": "/vol/runs/marine_soar_emo_v2/train_config.yaml",
        "latents_cache_dir": "/vol_tgr/mini_mf/latents_cache_marine",
        "anchor_wav": "/vol/dataset_emo_v2/anchors/master_anchor.wav",
        "anchor_txt": "/vol/dataset_emo_v2/anchors/master_anchor.txt",
        "assets_dirs": [
            "/vol/dataset_emo_v2/anchors",
            "/vol/dataset_emo_v2/emo_bank",
            "/vol/dataset_emo_v2/speed_bank",
        ],
        "distill_cfg_scale": 1.20,
        "speaker_scale": 1.5,
        "out_root": "/vol_tgr/mini_mf/distilled/ja_marine",
        "eval_passages": {
            "01_marine_chat": (
                "あほーい！みんな元気にしてた？今日も船長と一緒にめちゃくちゃ楽しい配信にしていこうね！"
                "実はね、昨日すっごく面白いことがあったんだよ！"
            ),
            "02_happy": (
                "<happy>うわー、やったー！みんなのおかげでついにここまで来れたよ！"
                "本当にありがとう、船長すっごく嬉しい！"
            ),
            "03_calm_narration": (
                "<calm>静かな港の夜、波の音がゆっくりと岸壁を叩いている。"
                "遠くの灯台の光が、暗い海面をそっと照らしていた。"
            ),
            "04_excited": (
                "<excited>ちょっと待って、これ見て見て！めちゃくちゃすごいじゃん！"
                "今すぐみんなで確認しようよ、テンション上がってきたー！"
            ),
            "05_angry_tsundere": (
                "<angry>ちょっと一味！また船長のことおばさんって言ったでしょ！"
                "何度言ったらわかるの、永遠の十七歳なんだからね！"
            ),
        },
        "vocab_test_strings": [
            "[文本]声が可愛い派もいたよ。でもキモイ派もいた。賛否両論だねこれ。\n"
            "[JA]<happy>あほーい！みんな元気にしてた？「永遠の十七歳」なんだからねー！♪[文本对应语音]<|audio_gen_start|>",
            "[JA]<calm><sad><angry><laughing><excited><playful><surprised>カタカナと漢字とひらがな、半角ｶﾀｶﾅ、2026年！",
            "<|audio_comp_start|><|audio_comp_span|><|audio_comp_end|><|audio_gen_start|><|audio_gen_span|><|audio_gen_end|><|text_cond_end|>",
        ],
    },
}


def _mount_target_symlink(target_vol_root: str) -> None:
    link = Path("/vol")
    if link.is_symlink():
        link.unlink()
    elif link.exists():
        return
    os.symlink(target_vol_root, str(link))


# ---------------------------------------------------------------------------
# Lossless Language-Aware Qwen2.5 BPE Vocab Pruner (EN / ZH / JA)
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
    """Prune Qwen2.5 BPE vocab & merges 100% losslessly for target language (en / zh / ja)."""
    from transformers import AutoTokenizer

    src_tok_json_p = src_model_dir / "tokenizer.json"
    if not src_tok_json_p.is_file():
        tok_tmp = AutoTokenizer.from_pretrained(str(src_model_dir), trust_remote_code=True)
        tmp_dir = Path("/tmp/_tok_export_distill")
        if tmp_dir.exists():
            shutil.rmtree(tmp_dir)
        tok_tmp.save_pretrained(str(tmp_dir))
        src_tok_json_p = tmp_dir / "tokenizer.json"

    tj = json.loads(src_tok_json_p.read_text(encoding="utf-8"))
    vocab: dict[str, int] = tj["model"]["vocab"]
    merges: list = tj["model"]["merges"]
    added_tokens: list[dict] = tj.get("added_tokens", [])
    byte_dec = _build_gpt2_byte_decoder()

    merge_pairs: list[tuple[str, str]] = []
    merges_are_lists = bool(merges and isinstance(merges[0], list))
    for m in merges:
        if isinstance(m, list):
            merge_pairs.append((m[0], m[1]))
        else:
            a, b = m.split(" ", 1)
            merge_pairs.append((a, b))

    parents_of: dict[str, tuple[str, str]] = {}
    for a, b in merge_pairs:
        ab = a + b
        if ab not in parents_of:
            parents_of[ab] = (a, b)

    def _keep_text(s: str) -> bool:
        if not s:
            return True
        if lang == "en":
            for ch in s:
                cp = ord(ch)
                if cp <= 0x00FF or (0x2000 <= cp <= 0x206F):
                    continue
                return False
            return True
        elif lang == "zh":
            for ch in s:
                cp = ord(ch)
                if (
                    cp <= 0x00FF
                    or (0x2000 <= cp <= 0x206F)
                    or (0x3000 <= cp <= 0x303F)
                    or (0x3400 <= cp <= 0x4DBF)
                    or (0x4E00 <= cp <= 0x9FFF)
                    or (0xFF00 <= cp <= 0xFFEF)
                ):
                    continue
                return False
            return True
        elif lang == "ja":
            for ch in s:
                cp = ord(ch)
                if (
                    cp <= 0x00FF
                    or (0x2000 <= cp <= 0x206F)
                    or (0x2500 <= cp <= 0x26FF)
                    or (0x3000 <= cp <= 0x30FF)
                    or (0x31F0 <= cp <= 0x31FF)
                    or (0x3400 <= cp <= 0x4DBF)
                    or (0x4E00 <= cp <= 0x9FFF)
                    or (0xFF00 <= cp <= 0xFFEF)
                ):
                    continue
                return False
            return True
        return True

    required_prompt_substrings = ["文本", "对应", "语音", "[文本]", "[文本对应语音]"]

    kept_tokens: set[str] = set()
    for tok_str in vocab:
        if len(tok_str) == 1 and tok_str in byte_dec:
            kept_tokens.add(tok_str)

    added_ids: set[int] = set()
    for at in added_tokens:
        added_ids.add(int(at["id"]))
        if at["content"] in vocab:
            kept_tokens.add(at["content"])

    for tok_str in vocab:
        tb = _token_bytes(tok_str, byte_dec)
        try:
            decoded = tb.decode("utf-8")
        except UnicodeDecodeError:
            continue
        if (
            _keep_text(decoded)
            or any(sub in decoded for sub in required_prompt_substrings)
            or any(ch in "文本对应语音" for ch in decoded)
        ):
            kept_tokens.add(tok_str)

    stack = list(kept_tokens)
    while stack:
        t = stack.pop()
        if t in parents_of:
            a, b = parents_of[t]
            for p in (a, b):
                if p not in kept_tokens and p in vocab:
                    kept_tokens.add(p)
                    stack.append(p)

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

    # Match exact v_used (DotsTtsModel resizes embed_tokens to len(tokenizer) on reload!)
    v_used = len(old_ids_ordered)
    v_padded = v_used

    tj_new = copy.deepcopy(tj)
    tj_new["model"]["vocab"] = new_vocab
    tj_new["model"]["merges"] = new_merges
    tj_new["added_tokens"] = new_added_tokens

    dst_model_dir.mkdir(parents=True, exist_ok=True)
    for fname in ("tokenizer_config.json", "special_tokens_map.json", "chat_template.jinja"):
        sp = src_model_dir / fname
        if sp.is_file():
            shutil.copy2(sp, dst_model_dir / fname)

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

    at_json_p = src_model_dir / "added_tokens.json"
    if at_json_p.is_file():
        at_map = json.loads(at_json_p.read_text(encoding="utf-8"))
        new_at_map = {k: old_to_new[int(v)] for k, v in at_map.items() if int(v) in old_to_new}
        (dst_model_dir / "added_tokens.json").write_text(
            json.dumps(new_at_map, indent=2, ensure_ascii=False), encoding="utf-8"
        )
    else:
        new_at_map = {at["content"]: int(at["id"]) for at in new_added_tokens}
        (dst_model_dir / "added_tokens.json").write_text(
            json.dumps(new_at_map, indent=2, ensure_ascii=False), encoding="utf-8"
        )

    (dst_model_dir / "tokenizer.json").write_text(json.dumps(tj_new, ensure_ascii=False), encoding="utf-8")
    (dst_model_dir / "vocab.json").write_text(json.dumps(new_vocab, ensure_ascii=False), encoding="utf-8")
    merges_lines = ["#version: 0.2"] + [
        f"{a} {b}" if isinstance(m, list) else m
        for m, (a, b) in zip(
            new_merges,
            [(x[0], x[1]) if isinstance(x, list) else tuple(x.split(" ", 1)) for x in new_merges],
        )
    ]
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
# Stage 1: 4L PatchEncoder Distillation (24L -> 4L, ~3 min on 4x H100)
# ---------------------------------------------------------------------------

PE_DISTILL_SCRIPT = r'''
import json
import math
import os
import random
import time
from pathlib import Path

import torch
import torch.distributed as dist
import torch.nn as nn
import torch.nn.functional as F
from safetensors.torch import save_file
from torch.nn.parallel import DistributedDataParallel as DDP
from torch.utils.data import DataLoader, Dataset
from torch.utils.data.distributed import DistributedSampler

from dots_tts.models.dots_tts.model import DotsTtsModel
from dots_tts.modules.backbone.encoder import VAESemanticEncoder


def load_cache(cache_dir: Path) -> list[dict]:
    items = []
    for p in sorted(cache_dir.glob("shard_*.pt")):
        items.extend(torch.load(p, map_location="cpu", weights_only=False))
    return items


class LatentSeqDataset(Dataset):
    def __init__(self, items: list[dict], max_frames: int = 320, is_val: bool = False):
        self.items = [x for x in items if x["latents_fp16"].size(1) >= 8]
        self.max_frames = (max_frames // 4) * 4
        self.is_val = is_val

    def __len__(self) -> int:
        return len(self.items)

    def __getitem__(self, idx: int):
        lat = self.items[idx]["latents_fp16"].float()
        T = (lat.size(1) // 4) * 4
        if T > self.max_frames:
            s = 0 if self.is_val else random.randint(0, (T - self.max_frames) // 4) * 4
            lat = lat[:, s : s + self.max_frames]
            T = self.max_frames
        else:
            lat = lat[:, :T]
        m_q, logs_q = lat.chunk(2, dim=0)
        if self.is_val:
            gen = torch.Generator().manual_seed(777 + idx)
            z = m_q + torch.randn(m_q.shape, generator=gen) * torch.exp(logs_q)
        else:
            z = m_q + torch.randn_like(m_q) * torch.exp(logs_q)
        return z.transpose(0, 1)


def collate_latents(batch: list[torch.Tensor]):
    lens = torch.tensor([x.size(0) for x in batch], dtype=torch.long)
    max_t = int(lens.max().item())
    out = torch.zeros((len(batch), max_t, batch[0].size(-1)), dtype=torch.float32)
    for i, x in enumerate(batch):
        out[i, : x.size(0)] = x
    return out, lens


def run_with_hidden(pe: VAESemanticEncoder, z: torch.Tensor, ds_lens: torch.Tensor):
    x = pe._downsample(z)
    x = pe.in_proj(x)
    hiddens = []
    for layer in pe.encoder.layers:
        x = layer(x, x_lens=ds_lens, causal=pe.encoder.causal)
        hiddens.append(x)
    out = pe._project_embeddings(x)
    return out, hiddens


def main():
    rank = int(os.environ["RANK"])
    local_rank = int(os.environ["LOCAL_RANK"])
    world_size = int(os.environ["WORLD_SIZE"])
    dist.init_process_group("nccl")
    torch.cuda.set_device(local_rank)
    device = torch.device("cuda", local_rank)

    teacher_path = os.environ["TEACHER_MODEL_PATH"]
    cache_root = Path(os.environ["LATENTS_CACHE_DIR"])
    num_layers = int(os.environ.get("PE_LAYERS", "4"))
    max_steps = int(os.environ.get("PE_STEPS", "2500"))
    batch_per_gpu = int(os.environ.get("PE_BS", "16"))
    lr = float(os.environ.get("PE_LR", "3e-4"))
    out_dir = Path(os.environ["PE_OUT_DIR"])
    out_dir.mkdir(parents=True, exist_ok=True)

    torch.manual_seed(42 + rank)
    random.seed(42 + rank)
    torch.backends.cuda.matmul.allow_tf32 = True

    base = DotsTtsModel.from_pretrained(teacher_path)
    teacher_pe = base.core.patch_encoder.to(device).eval()
    for p in teacher_pe.parameters():
        p.requires_grad_(False)

    t_layers = len(teacher_pe.encoder.layers)
    src_indices = [round(i * (t_layers - 1) / max(1, num_layers - 1)) for i in range(num_layers)]
    align_targets = [round((i + 1) * t_layers / num_layers) - 1 for i in range(num_layers)]

    s_cfg = base.config.model_copy(deep=True)
    s_cfg.PatchEncoder.num_layers = num_layers
    student_pe = VAESemanticEncoder(
        in_dim=base.core.latent_dim, out_dim=base.core.llm_hidden_size, config=s_cfg
    ).to(device)

    with torch.no_grad():
        student_pe.ds_proj.load_state_dict(teacher_pe.ds_proj.state_dict())
        student_pe.in_proj.load_state_dict(teacher_pe.in_proj.state_dict())
        student_pe.out_proj.load_state_dict(teacher_pe.out_proj.state_dict())
        for s_i, t_i in enumerate(src_indices):
            student_pe.encoder.layers[s_i].load_state_dict(teacher_pe.encoder.layers[t_i].state_dict())

    del base
    torch.cuda.empty_cache()

    train_items = load_cache(cache_root / "train")
    val_items = load_cache(cache_root / "val")
    if rank == 0:
        tp = sum(p.numel() for p in teacher_pe.parameters()) / 1e6
        sp = sum(p.numel() for p in student_pe.parameters()) / 1e6
        print(
            f"[PE] {t_layers}L ({tp:.1f}M) -> {num_layers}L ({sp:.1f}M) | "
            f"train={len(train_items)} val={len(val_items)} | init={src_indices} align={align_targets}",
            flush=True,
        )

    train_ds = LatentSeqDataset(train_items, max_frames=320, is_val=False)
    val_ds = LatentSeqDataset(val_items, max_frames=320, is_val=True)
    sampler = DistributedSampler(train_ds, num_replicas=world_size, rank=rank, shuffle=True, drop_last=True)
    train_loader = DataLoader(
        train_ds, batch_size=batch_per_gpu, sampler=sampler, num_workers=4, pin_memory=True,
        collate_fn=collate_latents, drop_last=True, persistent_workers=True,
    )
    val_loader = DataLoader(val_ds, batch_size=16, shuffle=False, num_workers=2, collate_fn=collate_latents)

    class PEWithHiddens(nn.Module):
        def __init__(self, pe: VAESemanticEncoder):
            super().__init__()
            self.pe = pe

        def forward(self, z: torch.Tensor, ds_lens: torch.Tensor):
            return run_with_hidden(self.pe, z, ds_lens)

    student_ddp = DDP(PEWithHiddens(student_pe), device_ids=[local_rank])
    opt = torch.optim.AdamW(student_ddp.parameters(), lr=lr, weight_decay=0.01)

    def lr_lambda(step: int) -> float:
        warmup = 150
        if step < warmup:
            return float(step + 1) / float(warmup)
        prog = (step - warmup) / max(1, max_steps - warmup)
        return 0.02 + 0.98 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

    sched = torch.optim.lr_scheduler.LambdaLR(opt, lr_lambda)

    t0 = time.time()
    step = 0
    epoch = 0
    best_val_cos = -1.0

    def evaluate():
        student_pe.eval()
        mse_sum, ref_sq_sum, cos_sum, count = 0.0, 0.0, 0.0, 0
        with torch.no_grad():
            for z, lens in val_loader:
                z, lens = z.to(device), lens.to(device)
                ds_lens, p_lens = lens // 2, lens // 4
                with torch.autocast("cuda", dtype=torch.bfloat16):
                    t_out, _ = run_with_hidden(teacher_pe, z, ds_lens)
                    s_out, _ = run_with_hidden(student_pe, z, ds_lens)
                t_out, s_out = t_out.float(), s_out.float()
                P = t_out.size(1)
                mask = torch.arange(P, device=device).unsqueeze(0) < p_lens.unsqueeze(1)
                t_v, s_v = t_out[mask], s_out[mask]
                mse_sum += float(((s_v - t_v) ** 2).sum().item())
                ref_sq_sum += float((t_v ** 2).sum().item())
                cos_sum += float(F.cosine_similarity(s_v, t_v, dim=-1).sum().item())
                count += int(t_v.size(0))
        student_pe.train()
        return (
            mse_sum / max(count * 1536, 1),
            math.sqrt(mse_sum / max(ref_sq_sum, 1e-8)),
            cos_sum / max(count, 1),
        )

    while step < max_steps:
        epoch += 1
        sampler.set_epoch(epoch)
        for z, lens in train_loader:
            if step >= max_steps:
                break
            z, lens = z.to(device, non_blocking=True), lens.to(device, non_blocking=True)
            ds_lens, p_lens = lens // 2, lens // 4
            with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
                t_out, t_hids = run_with_hidden(teacher_pe, z, ds_lens)
            opt.zero_grad(set_to_none=True)
            with torch.autocast("cuda", dtype=torch.bfloat16):
                s_out, s_hids = student_ddp(z, ds_lens)
                P = t_out.size(1)
                pmask = torch.arange(P, device=device).unsqueeze(0) < p_lens.unsqueeze(1)
                t_v, s_v = t_out[pmask].float(), s_out[pmask].float()
                loss_mse = F.mse_loss(s_v, t_v)
                loss_cos = (1.0 - F.cosine_similarity(s_v, t_v, dim=-1)).mean()
                D = t_hids[0].size(1)
                dmask = torch.arange(D, device=device).unsqueeze(0) < ds_lens.unsqueeze(1)
                loss_hid = loss_mse.new_zeros(())
                for si, ti in enumerate(align_targets):
                    loss_hid = loss_hid + F.mse_loss(s_hids[si][dmask].float(), t_hids[ti][dmask].float())
                loss_hid = loss_hid / len(align_targets)
                loss = loss_mse + 0.5 * loss_cos + 0.1 * loss_hid
            loss.backward()
            torch.nn.utils.clip_grad_norm_(student_ddp.parameters(), 1.0)
            opt.step()
            sched.step()
            step += 1

            if rank == 0 and (step % 250 == 0 or step == 1 or step == max_steps):
                print(
                    f"[PE step {step:4d}/{max_steps}] mse={loss_mse.item():.5f} cos={1.0 - loss_cos.item():.5f} "
                    f"lr={sched.get_last_lr()[0]:.2e} ({time.time()-t0:.1f}s)",
                    flush=True,
                )
            if rank == 0 and (step % 1000 == 0 or step == max_steps):
                vmse, vrel, vcos = evaluate()
                print(f"  [PE VAL step {step}] val_mse={vmse:.5f} rel_l2={vrel:.4f} cos={vcos:.5f}", flush=True)
                if vcos > best_val_cos or step == max_steps:
                    best_val_cos = max(best_val_cos, vcos)
                    sd = {k: v.detach().cpu().contiguous() for k, v in student_pe.state_dict().items()}
                    save_file(sd, str(out_dir / "patch_encoder.safetensors"))
                    (out_dir / "meta.json").write_text(
                        json.dumps(
                            {
                                "num_layers": num_layers,
                                "src_indices": src_indices,
                                "step": step,
                                "val_mse": round(vmse, 6),
                                "val_rel_l2": round(vrel, 5),
                                "val_cos": round(vcos, 5),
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


# ---------------------------------------------------------------------------
# Stage 2: 8L LLM Distillation Directly on Top of 4L PE (~8 min on 4x H100!)
# ---------------------------------------------------------------------------

LLM_DISTILL_SCRIPT = r'''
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
from safetensors.torch import load_file
from torch.nn.parallel import DistributedDataParallel as DDP

from dots_tts.config import app as app_config
from dots_tts.data import builders as data_module
from dots_tts.models.dots_tts.model import DotsTtsModel
from dots_tts.modules.backbone.encoder import VAESemanticEncoder


def build_4lpe_8llm_student(teacher_path: str, pe_dir: str, llm_layers: int) -> tuple[DotsTtsModel, list[int], list[int]]:
    student = DotsTtsModel.from_pretrained(teacher_path)
    student.set_cfg_droprate(cfg_droprate=0.0, xvec_drop_rate=0.0)

    # 1. Swap in distilled 4L PatchEncoder
    if pe_dir and (Path(pe_dir) / "patch_encoder.safetensors").is_file():
        meta = json.loads((Path(pe_dir) / "meta.json").read_text(encoding="utf-8"))
        pe_layers = int(meta["num_layers"])
        student.config.PatchEncoder.num_layers = pe_layers
        student.core.config.PatchEncoder.num_layers = pe_layers
        new_pe = VAESemanticEncoder(
            in_dim=student.core.latent_dim, out_dim=student.core.llm_hidden_size, config=student.config
        )
        new_pe.load_state_dict(
            load_file(str(Path(pe_dir) / "patch_encoder.safetensors"), device="cpu"), strict=True
        )
        student.core.patch_encoder = new_pe

    # 2. Prune Qwen2.5 LLM 28L -> llm_layers preserving critical edge layers [0, 1, ..., 26, 27]
    llm_base = student.core._llm_base_model()
    t_layers = len(llm_base.layers)
    if llm_layers >= 6 and t_layers >= 12:
        mid_n = llm_layers - 4
        mid = [round(2 + i * (t_layers - 5) / max(1, mid_n - 1)) for i in range(mid_n)] if mid_n > 1 else [t_layers // 2]
        src_indices = [0, 1] + mid + [t_layers - 2, t_layers - 1]
    else:
        src_indices = [round(i * (t_layers - 1) / max(1, llm_layers - 1)) for i in range(llm_layers)]
    align_targets = src_indices[:]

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
            inputs_embeds=inputs_embeds, attention_mask=attention_mask,
            use_cache=False, output_hidden_states=True, return_dict=True,
        )
        hid = out.last_hidden_state
        return hid, self.eos_proj(hid), out.hidden_states[1:]


def main():
    rank = int(os.environ["RANK"])
    local_rank = int(os.environ["LOCAL_RANK"])
    world_size = int(os.environ["WORLD_SIZE"])
    dist.init_process_group("nccl")
    torch.cuda.set_device(local_rank)
    device = torch.device("cuda", local_rank)

    teacher_path = os.environ["TEACHER_MODEL_PATH"]
    pe_dir = os.environ["PE_DIR"]
    cfg_path = os.environ["LLM_CONFIG_PATH"]
    llm_layers = int(os.environ.get("LLM_LAYERS", "8"))
    llm_steps = int(os.environ.get("LLM_STEPS", "2500"))
    grad_accum = int(os.environ.get("GRAD_ACCUM", "2"))
    lr_llm = float(os.environ.get("LR_LLM", "1.5e-4"))
    out_dir = Path(os.environ["LLM_OUT_DIR"])
    out_dir.mkdir(parents=True, exist_ok=True)

    torch.manual_seed(42 + rank)
    random.seed(42 + rank)
    np.random.seed(42 + rank)
    torch.backends.cuda.matmul.allow_tf32 = True

    student, src_indices, align_targets = build_4lpe_8llm_student(teacher_path, pe_dir, llm_layers)
    student = student.to(device)
    teacher = DotsTtsModel.from_pretrained(teacher_path).to(device).eval()
    for p in teacher.parameters():
        p.requires_grad_(False)
    student.vocoder = teacher.vocoder
    student.xvector_extractor = teacher.xvector_extractor

    teacher.core.llm.to(torch.bfloat16)
    teacher.core.patch_encoder.to(torch.bfloat16)
    student.core.patch_encoder.to(torch.bfloat16)

    if rank == 0:
        tp = sum(p.numel() for p in teacher.core._llm_base_model().layers.parameters()) / 1e6
        sp = sum(p.numel() for p in student.core._llm_base_model().layers.parameters()) / 1e6
        print(
            f"[LLM] 28L ({tp:.1f}M) -> {llm_layers}L ({sp:.1f}M) directly on 4L PE | "
            f"init={src_indices} align={align_targets} | steps={llm_steps}",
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

    llm_mod = StudentLLMWithHeads(student.core._llm_base_model(), student.core.eos_proj)
    llm_ddp = DDP(llm_mod, device_ids=[local_rank])
    opt = torch.optim.AdamW([p for p in llm_ddp.parameters() if p.requires_grad], lr=lr_llm, weight_decay=0.01)

    def lr_lambda(step: int) -> float:
        warmup = 150
        if step < warmup:
            return float(step + 1) / float(warmup)
        prog = (step - warmup) / max(1, llm_steps - warmup)
        return 0.03 + 0.97 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

    sched = torch.optim.lr_scheduler.LambdaLR(opt, lr_lambda)
    t_hidden_proj = teacher.core.hidden_proj.to(device).eval()

    def compute_loss(raw_batch: dict[str, Any], eval_only: bool = False) -> tuple[torch.Tensor, float, float, float]:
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

        # NEVER call llm_ddp during rank-0-only validation!
        fn_llm = llm_mod if eval_only else llm_ddp
        with torch.autocast("cuda", dtype=torch.bfloat16):
            s_hid, s_eos, s_hids = fn_llm(s_in, attn_m)
            s_proj = t_hidden_proj(s_hid)

        valid = llm_seq_mask.bool()
        out_m = output_span_mask.bool() & valid
        pos_w = torch.where(out_m, 2.5, 1.0) * valid.float()
        pos_w_sum = pos_w.sum().clamp(min=1e-6)

        t_hf, s_hf = t_hid.float(), s_hid.float()
        loss_mse = ((s_hf - t_hf).pow(2).mean(dim=-1) * pos_w).sum() / pos_w_sum
        loss_cos = ((1.0 - F.cosine_similarity(s_hf, t_hf, dim=-1)) * pos_w).sum() / pos_w_sum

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
                loss, lm, lc, lpc = compute_loss(raw_batch, eval_only=False)
                (loss / grad_accum).backward()
            r_mse += lm; r_cos += lc; r_pcos += lpc; r_cnt += 1; micro += 1
            if sync_now:
                torch.nn.utils.clip_grad_norm_(llm_ddp.parameters(), 1.0)
                opt.step()
                sched.step()
                opt.zero_grad(set_to_none=True)
                opt_step += 1
                if rank == 0 and (opt_step % 200 == 0 or opt_step == 1 or opt_step == llm_steps):
                    print(
                        f"[LLM {llm_layers}L step {opt_step:4d}/{llm_steps}] mse={r_mse/r_cnt:.5f} "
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
                                _, lm_v, lc_v, lpc_v = compute_loss(vb, eval_only=True)
                                vm.append(lm_v); vc.append(lc_v); vpc.append(lpc_v)
                        llm_mod.train()
                        print(f"  [LLM VAL step {opt_step}] val_mse={np.mean(vm):.5f} val_audio_cos={np.mean(vc):.5f} val_proj_cos={np.mean(vpc):.5f}", flush=True)
                        if opt_step == llm_steps:
                            save_dir = out_dir / "final" / "model"
                            student.save_pretrained(save_dir)
                            (out_dir / "llm_summary.json").write_text(
                                json.dumps(
                                    {
                                        "llm_layers": llm_layers,
                                        "src_indices": src_indices,
                                        "steps": opt_step,
                                        "val_mse": round(float(np.mean(vm)), 5),
                                        "val_audio_cos": round(float(np.mean(vc)), 5),
                                        "val_proj_cos": round(float(np.mean(vpc)), 5),
                                        "elapsed_s": round(time.time() - t0, 1),
                                        "model_dir": str(save_dir),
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


# ---------------------------------------------------------------------------
# Stage 3: Pure 100% dt=0 CFG0 18L DiT + hidden_proj Directly on 4L PE + 8L LLM (~16 min!)
# ---------------------------------------------------------------------------

DIT_CFG0_ON_MINI_SCRIPT = r'''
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
from torch.nn.parallel import DistributedDataParallel as DDP

from dots_tts.config import app as app_config
from dots_tts.data import builders as data_module
from dots_tts.models.dots_tts.config import MeanFlowConfig
from dots_tts.models.dots_tts.model import DotsTtsModel
from dots_tts.modules.backbone.dit import DiT


def build_cfg0_on_8llm(llm8_model_path: str, pe_dir: str = "") -> DotsTtsModel:
    from safetensors.torch import load_file
    from dots_tts.modules.backbone.encoder import VAESemanticEncoder

    student = DotsTtsModel.from_pretrained(llm8_model_path)
    student.set_cfg_droprate(cfg_droprate=0.0, xvec_drop_rate=0.0)

    # If starting directly from teacher (28L lossless LLM mode), swap in distilled 4L PatchEncoder!
    if pe_dir and (Path(pe_dir) / "patch_encoder.safetensors").is_file():
        meta = json.loads((Path(pe_dir) / "meta.json").read_text(encoding="utf-8"))
        pe_layers = int(meta["num_layers"])
        if len(student.core.patch_encoder.encoder.layers) != pe_layers:
            student.config.PatchEncoder.num_layers = pe_layers
            student.core.config.PatchEncoder.num_layers = pe_layers
            new_pe = VAESemanticEncoder(
                in_dim=student.core.latent_dim, out_dim=student.core.llm_hidden_size, config=student.config
            )
            new_pe.load_state_dict(
                load_file(str(Path(pe_dir) / "patch_encoder.safetensors"), device="cpu"), strict=True
            )
            student.core.patch_encoder = new_pe

    old_dit = student.core.velocity_field_predictor
    mf_cfg = MeanFlowConfig(enabled=True, use_duration_embedding=True)
    student.config.meanflow = mf_cfg
    student.config.sampling = None
    student.core.meanflow_config = mf_cfg
    student.core.mode = "meanflow"

    new_dit = DiT(
        in_dim=student.core.fm_hidden_size,
        out_dim=student.core.latent_dim,
        transformer_config=student.config.DiT,
        mode="meanflow",
    )
    with torch.no_grad():
        new_dit.input_layer.load_state_dict(old_dit.input_layer.state_dict())
        new_dit.time_embedder.load_state_dict(old_dit.time_embedder.state_dict())
        new_dit.output_layer.load_state_dict(old_dit.output_layer.state_dict())
        for si in range(len(old_dit.blocks)):
            new_dit.blocks[si].load_state_dict(old_dit.blocks[si].state_dict())
        # Permanently zero out duration_embedder -> native branch_multiplier=1 (NO CFG!) at any NFE
        for p in new_dit.duration_embedder.parameters():
            p.zero_()
    student.core.velocity_field_predictor = new_dit

    for p in student.parameters():
        p.requires_grad_(False)
    for p in student.core.velocity_field_predictor.parameters():
        p.requires_grad_(True)
    for p in student.core.velocity_field_predictor.duration_embedder.parameters():
        p.requires_grad_(False)
    for p in student.core.hidden_proj.parameters():
        p.requires_grad_(True)
    return student


def _run_llm_hiddens(core, input_ids, input_ids_lengths, input_span_mask, latents_raw, latent_lengths):
    patch_embeddings = core.patch_encoder(latents_raw.to(core.patch_encoder.input_dtype), x_lens=latent_lengths)
    inputs_embeds = core.llm.get_input_embeddings()(input_ids).clone()
    patch_embeddings = patch_embeddings.to(inputs_embeds.dtype)
    for b in range(input_ids.size(0)):
        span_num = int(input_span_mask[b].sum().item())
        if span_num == 0:
            continue
        indices = input_span_mask[b].nonzero(as_tuple=False).squeeze(-1)
        inputs_embeds[b, indices, :] = patch_embeddings[b, :span_num, :]
    _, llm_seq_mask, _ = core.causal_helper.create_causal_mask_and_pos(
        seq_lens=input_ids_lengths, max_len=input_ids.size(1)
    )
    out = core._llm_base_model()(
        inputs_embeds=inputs_embeds, attention_mask=llm_seq_mask.long(), use_cache=False, return_dict=True
    )
    return out.last_hidden_state, inputs_embeds


def sample_flow_times(batch_size: int, device: torch.device) -> torch.Tensor:
    grid_vals = [0.0, 1 / 6, 0.25, 2 / 6, 0.5, 4 / 6, 0.75, 5 / 6]
    t_out = torch.empty(batch_size, device=device, dtype=torch.float32)
    for b in range(batch_size):
        if random.random() < 0.35:
            t_out[b] = random.choice(grid_vals)
        else:
            t_out[b] = float(torch.sigmoid(torch.randn(())).item())
    return t_out


def main():
    rank = int(os.environ["RANK"])
    local_rank = int(os.environ["LOCAL_RANK"])
    world_size = int(os.environ["WORLD_SIZE"])
    dist.init_process_group("nccl")
    torch.cuda.set_device(local_rank)
    device = torch.device("cuda", local_rank)

    teacher_path = os.environ["TEACHER_MODEL_PATH"]
    llm8_model_path = os.environ["LLM8_MODEL_PATH"]
    pe_dir = os.environ.get("PE_DIR", "")
    cfg_path = os.environ["DIT_CONFIG_PATH"]
    max_steps = int(os.environ.get("DIT_STEPS", "1800"))
    grad_accum = int(os.environ.get("DIT_GRAD_ACCUM", "2"))
    lr = float(os.environ.get("DIT_LR", "3e-5"))
    cfg_scale = float(os.environ.get("DISTILL_CFG_SCALE", "1.15"))
    speaker_scale = float(os.environ.get("SPEAKER_SCALE", "1.5"))
    out_dir = Path(os.environ["DIT_OUT_DIR"])
    out_dir.mkdir(parents=True, exist_ok=True)

    torch.manual_seed(42 + rank)
    random.seed(42 + rank)
    np.random.seed(42 + rank)
    torch.backends.cuda.matmul.allow_tf32 = True

    student = build_cfg0_on_8llm(llm8_model_path, pe_dir=pe_dir).to(device)
    teacher = DotsTtsModel.from_pretrained(teacher_path).to(device).eval()
    for p in teacher.parameters():
        p.requires_grad_(False)
    student.vocoder = teacher.vocoder
    student.xvector_extractor = teacher.xvector_extractor

    teacher.core.llm.to(torch.bfloat16)
    teacher.core.patch_encoder.to(torch.bfloat16)
    teacher.core.velocity_field_predictor.to(torch.bfloat16)
    student.core.llm.to(torch.bfloat16).eval()
    student.core.patch_encoder.to(torch.bfloat16).eval()
    student.core.velocity_field_predictor.float()
    student.core.hidden_proj.float()

    class DiTWithHProj(nn.Module):
        def __init__(self, dit: nn.Module, hproj: nn.Module):
            super().__init__()
            self.dit = dit
            self.hproj = hproj

        def forward(self, s_hid_fm, latents_norm, latent_lengths, output_span_mask, zero_cfg, xt, t_vec, s_xvec_cond):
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

    dit_mod = DiTWithHProj(student.core.velocity_field_predictor, student.core.hidden_proj)
    ema_mod = copy.deepcopy(dit_mod).eval()
    for p in ema_mod.parameters():
        p.requires_grad_(False)
    dit_ddp = DDP(dit_mod, device_ids=[local_rank])

    if rank == 0:
        dp = sum(p.numel() for p in student.core.velocity_field_predictor.parameters()) / 1e6
        print(
            f"[FusedCFG0] 18L CFG0 DiT ({dp:.1f}M) + hidden_proj directly on 4L PE + {len(student.core._llm_base_model().layers)}L LLM "
            f"| cfg={cfg_scale} spk={speaker_scale} steps={max_steps}",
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

    opt = torch.optim.AdamW([p for p in dit_ddp.parameters() if p.requires_grad], lr=lr, weight_decay=0.01)

    def lr_lambda(step: int) -> float:
        warmup = 100
        if step < warmup:
            return float(step + 1) / float(warmup)
        prog = (step - warmup) / max(1, max_steps - warmup)
        return 0.05 + 0.95 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

    sched = torch.optim.lr_scheduler.LambdaLR(opt, lr_lambda)

    def move_batch(b: dict[str, Any]) -> dict[str, Any]:
        return {k: (v.to(device, non_blocking=True) if torch.is_tensor(v) else v) for k, v in b.items()}

    frame_w = torch.tensor([1.35, 1.0, 1.0, 1.15], device=device, dtype=torch.float32)
    frame_w = frame_w / frame_w.mean()

    def compute_step_loss(raw_batch: dict[str, Any], use_ema: bool = False) -> tuple[torch.Tensor, float, float]:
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

        with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
            s_llm_hid, s_in_emb = _run_llm_hiddens(student.core, input_ids, input_ids_lengths, input_span_mask, latents_raw, latent_lengths)
            t_llm_hid, t_in_emb = _run_llm_hiddens(teacher.core, input_ids, input_ids_lengths, input_span_mask, latents_raw, latent_lengths)
            s_hid_fm = torch.where(output_span_mask.unsqueeze(-1), s_llm_hid, s_in_emb)
            t_hid_fm = torch.where(output_span_mask.unsqueeze(-1), t_llm_hid, t_in_emb)
            xvec_scaled = processed["xvector"].float() * speaker_scale
            t_xvec_cond = teacher.core.xvec_proj(xvec_scaled)
            s_xvec_cond = student.core.xvec_proj(xvec_scaled)

        t_vec = sample_flow_times(B, device)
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

        fn = ema_mod if use_ema else dit_ddp
        with torch.autocast("cuda", dtype=torch.bfloat16):
            pred = fn(s_hid_fm, latents_norm, latent_lengths, output_span_mask, zero_cfg, xt, t_vec, s_xvec_cond)

        err_sq = (pred - target).pow(2).mean(dim=-1)
        per_patch_mse = (err_sq * frame_w.view(1, 4)).mean(dim=-1)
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
                    scale_1mt = (1.0 - t_vec[b]).clamp(min=0.1)
                    bnd_losses.append(((seam_diff * w_pair).sum() / w_pair.sum().clamp(min=1e-6)) * scale_1mt)
            offset += cnt

        w = torch.cat(mask_flat, dim=0)
        ws = w.sum().clamp(min=1e-6)
        loss_mse = (per_patch_mse * w).sum() / ws
        loss_intra = (intra_diff * w).sum() / ws
        loss_bnd = torch.stack(bnd_losses).mean() if bnd_losses else loss_mse.new_zeros(())
        return loss_mse + 0.25 * loss_intra + 0.35 * loss_bnd, float(loss_mse.item()), float(loss_bnd.item())

    def save_exported(tag: str):
        save_dir = out_dir / tag / "model"
        orig_d, orig_h = student.core.velocity_field_predictor, student.core.hidden_proj
        student.core.velocity_field_predictor = ema_mod.dit
        student.core.hidden_proj = ema_mod.hproj
        student.save_pretrained(save_dir)
        student.core.velocity_field_predictor, student.core.hidden_proj = orig_d, orig_h
        print(f"  [FusedCFG0] Saved checkpoint -> {save_dir}", flush=True)

    t0 = time.time()
    opt_step, micro, epoch = 0, 0, 0
    ema_decay = 0.995
    run_mse, run_bnd, run_cnt = 0.0, 0.0, 0
    opt.zero_grad(set_to_none=True)

    while opt_step < max_steps:
        epoch += 1
        train_loader.set_epoch(epoch)
        for raw_batch in train_loader:
            if opt_step >= max_steps:
                break
            if int(raw_batch["input_ids"].size(0)) == 0:
                continue
            sync_now = (micro + 1) % grad_accum == 0
            ctx = dit_ddp.no_sync() if not sync_now else torch.enable_grad()
            with ctx:
                loss, lm, lb = compute_step_loss(raw_batch, use_ema=False)
                (loss / grad_accum).backward()
            run_mse += lm; run_bnd += lb; run_cnt += 1; micro += 1
            if sync_now:
                torch.nn.utils.clip_grad_norm_(dit_ddp.parameters(), 1.0)
                opt.step()
                sched.step()
                opt.zero_grad(set_to_none=True)
                with torch.no_grad():
                    d_cur = min(ema_decay, (1.0 + opt_step) / (10.0 + opt_step))
                    for p_ema, p in zip(ema_mod.parameters(), dit_mod.parameters()):
                        p_ema.mul_(d_cur).add_(p.data, alpha=1.0 - d_cur)
                opt_step += 1
                if rank == 0 and (opt_step % 150 == 0 or opt_step == 1 or opt_step == max_steps):
                    print(
                        f"[FusedCFG0 step {opt_step:4d}/{max_steps}] mse={run_mse/max(1,run_cnt):.5f} "
                        f"bnd={run_bnd/max(1,run_cnt):.5f} lr={sched.get_last_lr()[0]:.2e} ({time.time()-t0:.1f}s)",
                        flush=True,
                    )
                    run_mse = run_bnd = 0.0; run_cnt = 0
                if opt_step % 600 == 0 or opt_step == max_steps:
                    if rank == 0:
                        vm, vb = [], []
                        val_loader.set_epoch(0)
                        with torch.no_grad():
                            for vi, bv in enumerate(val_loader):
                                if vi >= 15:
                                    break
                                _, lm_v, lb_v = compute_step_loss(bv, use_ema=True)
                                vm.append(lm_v); vb.append(lb_v)
                        print(f"  [FusedCFG0 VAL step {opt_step}] ema_val_mse={np.mean(vm):.5f} val_bnd={np.mean(vb):.5f}", flush=True)
                        if opt_step == max_steps:
                            save_exported("final_fullvocab")
                            (out_dir / "dit_summary.json").write_text(
                                json.dumps(
                                    {
                                        "steps": opt_step,
                                        "ema_val_mse": round(float(np.mean(vm)), 6),
                                        "ema_val_bnd": round(float(np.mean(vb)), 6),
                                        "elapsed_s": round(time.time() - t0, 1),
                                        "fullvocab_model": str(out_dir / "final_fullvocab" / "model"),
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


def _prepare_distill_yaml(
    src_yaml_path: str,
    dst_yaml_path: Path,
    pretrained_model_path: str,
    output_dir: str,
    max_train_steps: int,
    lr: float,
    max_audio_s: float = 36.0,
    max_samples: int = 3,
) -> None:
    import yaml

    cfg = yaml.safe_load(Path(src_yaml_path).read_text(encoding="utf-8"))
    cfg["train_data"]["num_workers"] = 4
    cfg["train_data"]["max_audio_seconds_in_batch"] = float(max_audio_s)
    cfg["train_data"]["max_text_tokens_in_batch"] = 1536
    cfg["train_data"]["max_samples_per_batch"] = int(max_samples)
    cfg["train_data"]["bucketing_pool_size"] = 64
    cfg["val_data"]["num_workers"] = 2
    cfg["val_data"]["max_audio_seconds_in_batch"] = 28.0
    cfg["val_data"]["max_text_tokens_in_batch"] = 1536
    cfg["val_data"]["max_samples_per_batch"] = 2
    cfg["val_data"]["bucketing_pool_size"] = 32
    cfg["train"]["pretrained_model_path"] = pretrained_model_path
    cfg["train"]["output_dir"] = output_dir
    cfg["train"]["learning_rate"] = float(lr)
    cfg["train"]["cfg_droprate"] = 0.0
    cfg["train"]["xvec_drop_rate"] = 0.0
    cfg["train"]["max_train_steps"] = int(max_train_steps)
    cfg["train"]["run_eval_on_start"] = False
    cfg["loss"] = {"ce_weight": 0.0, "fm_weight": 1.0, "eos_weight": 0.0}
    dst_yaml_path.parent.mkdir(parents=True, exist_ok=True)
    dst_yaml_path.write_text(yaml.safe_dump(cfg, sort_keys=False), encoding="utf-8")


# ---------------------------------------------------------------------------
# Modal Remote Stage Runners (<= 4 H100s at all times!)
# ---------------------------------------------------------------------------


@app.function(
    image=base_image,
    gpu="H100:4",
    cpu=16,
    memory=65536,
    timeout=3600,
    volumes=ALL_VOLS,
    secrets=[modal.Secret.from_name("huggingface")],
)
def run_stage_pe(preset: dict[str, Any], pe_layers: int = 4, pe_steps: int = 2500) -> dict:
    vol_tgr.reload(); vol_lotm.reload(); vol_marine.reload()
    _mount_target_symlink(preset["target_vol_root"])

    out_dir = Path(preset["out_root"]) / "patch_encoder_4l"
    out_dir.mkdir(parents=True, exist_ok=True)
    script_path = Path("/tmp/run_pe_distill.py")
    script_path.write_text(PE_DISTILL_SCRIPT, encoding="utf-8")

    env = os.environ.copy()
    env.update(
        {
            "TEACHER_MODEL_PATH": preset["teacher_model_path"],
            "LATENTS_CACHE_DIR": preset["latents_cache_dir"],
            "PE_LAYERS": str(pe_layers),
            "PE_STEPS": str(pe_steps),
            "PE_BS": "16",
            "PE_LR": "3e-4",
            "PE_OUT_DIR": str(out_dir),
            "PYTHONUNBUFFERED": "1",
        }
    )
    t0 = time.time()
    proc = subprocess.Popen(
        ["torchrun", "--standalone", "--nproc_per_node=4", str(script_path)],
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, env=env,
    )
    assert proc.stdout is not None
    for line in proc.stdout:
        print(line, end="", flush=True)
        if "[PE VAL" in line:
            try:
                vol_tgr.commit()
            except Exception:
                pass
    rc = proc.wait()
    vol_tgr.commit()
    if rc != 0:
        raise RuntimeError(f"run_stage_pe failed with exit code {rc}")
    meta = json.loads((out_dir / "meta.json").read_text(encoding="utf-8"))
    meta["out_dir"] = str(out_dir)
    meta["wall_s"] = round(time.time() - t0, 1)
    return meta


@app.function(
    image=base_image,
    gpu="H100:4",
    cpu=16,
    memory=131072,
    timeout=7200,
    volumes=ALL_VOLS,
    secrets=[modal.Secret.from_name("huggingface")],
)
def run_stage_llm(preset: dict[str, Any], llm_layers: int = 12, llm_steps: int = 2500) -> dict:
    vol_tgr.reload(); vol_lotm.reload(); vol_marine.reload()
    _mount_target_symlink(preset["target_vol_root"])

    out_root = Path(preset["out_root"])
    pe_dir = out_root / "patch_encoder_4l"
    out_dir = out_root / f"llm_{llm_layers}l"
    out_dir.mkdir(parents=True, exist_ok=True)
    cfg_path = out_dir / "llm_data.yaml"
    _prepare_distill_yaml(
        preset["train_config_path"],
        cfg_path,
        pretrained_model_path=preset["teacher_model_path"],
        output_dir=str(out_dir),
        max_train_steps=llm_steps,
        lr=2.0e-4,
    )
    script_path = Path("/tmp/run_llm_distill.py")
    script_path.write_text(LLM_DISTILL_SCRIPT, encoding="utf-8")

    env = os.environ.copy()
    env.update(
        {
            "TEACHER_MODEL_PATH": preset["teacher_model_path"],
            "PE_DIR": str(pe_dir),
            "LLM_CONFIG_PATH": str(cfg_path),
            "LLM_LAYERS": str(llm_layers),
            "LLM_STEPS": str(llm_steps),
            "LR_LLM": "2.0e-4",
            "LLM_OUT_DIR": str(out_dir),
            "PYTHONUNBUFFERED": "1",
        }
    )
    t0 = time.time()
    proc = subprocess.Popen(
        ["torchrun", "--standalone", "--nproc_per_node=4", str(script_path)],
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, env=env,
    )
    assert proc.stdout is not None
    for line in proc.stdout:
        print(line, end="", flush=True)
        if "[LLM VAL" in line:
            try:
                vol_tgr.commit()
            except Exception:
                pass
    rc = proc.wait()
    vol_tgr.commit()
    if rc != 0:
        raise RuntimeError(f"run_stage_llm failed with exit code {rc}")
    summary = json.loads((out_dir / "llm_summary.json").read_text(encoding="utf-8"))
    summary["wall_s"] = round(time.time() - t0, 1)
    return summary


@app.function(
    image=base_image,
    gpu="H100:4",
    cpu=16,
    memory=131072,
    timeout=7200,
    volumes=ALL_VOLS,
    secrets=[modal.Secret.from_name("huggingface")],
)
def run_stage_dit_and_prune(
    preset: dict[str, Any],
    llm_layers: int = 28,
    dit_steps: int = 2000,
    lr: float = 3e-5,
    vocos_v3_dir: str = DEFAULT_VOCOS_V3,
) -> dict:
    import torch
    from transformers import AutoTokenizer
    from dots_tts.models.dots_tts.model import DotsTtsModel

    vol_tgr.reload(); vol_lotm.reload(); vol_marine.reload()
    _mount_target_symlink(preset["target_vol_root"])

    out_root = Path(preset["out_root"])
    pe_dir = out_root / "patch_encoder_4l"
    # If llm_layers == 28 (lossless full LLM for zero skipping / Kanji / polyphone preservation), start from teacher + 4L PE!
    llm8_model = Path(preset["teacher_model_path"]) if llm_layers >= 28 else (out_root / f"llm_{llm_layers}l" / "final" / "model")
    out_dir = out_root / f"mini_{llm_layers}l_cfg0"
    out_dir.mkdir(parents=True, exist_ok=True)
    cfg_path = out_dir / "dit_cfg0_data.yaml"
    _prepare_distill_yaml(
        preset["train_config_path"],
        cfg_path,
        pretrained_model_path=str(llm8_model),
        output_dir=str(out_dir),
        max_train_steps=dit_steps,
        lr=lr,
    )
    script_path = Path("/tmp/run_dit_cfg0_mini.py")
    script_path.write_text(DIT_CFG0_ON_MINI_SCRIPT, encoding="utf-8")

    env = os.environ.copy()
    env.update(
        {
            "TEACHER_MODEL_PATH": preset["teacher_model_path"],
            "LLM8_MODEL_PATH": str(llm8_model),
            "PE_DIR": str(pe_dir),
            "DIT_CONFIG_PATH": str(cfg_path),
            "DIT_STEPS": str(dit_steps),
            "DIT_GRAD_ACCUM": "2",
            "DIT_LR": str(lr),
            "DISTILL_CFG_SCALE": str(preset["distill_cfg_scale"]),
            "SPEAKER_SCALE": str(preset["speaker_scale"]),
            "DIT_OUT_DIR": str(out_dir),
            "PYTHONUNBUFFERED": "1",
        }
    )
    t0 = time.time()
    proc = subprocess.Popen(
        ["torchrun", "--standalone", "--nproc_per_node=4", str(script_path)],
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, env=env,
    )
    assert proc.stdout is not None
    for line in proc.stdout:
        print(line, end="", flush=True)
        if "[FusedCFG0 VAL" in line:
            try:
                vol_tgr.commit()
            except Exception:
                pass
    rc = proc.wait()
    vol_tgr.commit()
    if rc != 0:
        raise RuntimeError(f"run_stage_dit_and_prune failed with exit code {rc}")

    # Lossless language-aware BPE vocab pruning + reload & bit-for-bit verification!
    lang = preset["lang"]
    full_dir = out_dir / "final_fullvocab" / "model"
    pruned_dir = out_dir / f"final_{lang}_pruned" / "model"
    print(f"[VocabPrune] Pruning Qwen2.5 vocab (lang={lang} lossless) {full_dir} -> {pruned_dir}...", flush=True)

    m = DotsTtsModel.from_pretrained(str(full_dir))
    vinfo = prune_qwen_bpe_vocab(full_dir, pruned_dir, lang=lang)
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
        if hasattr(m.core.llm, "lm_head") and m.core.llm.lm_head is not None:
            new_lm = torch.nn.Linear(old_emb.size(1), v_pad, bias=False)
            new_lm.weight = new_emb.weight
            m.core.llm.lm_head = new_lm
        for cfg_obj in (m.core.llm.config, m.core._llm_base_model().config):
            cfg_obj.vocab_size = v_pad
            for tok_attr in ("bos_token_id", "eos_token_id", "pad_token_id"):
                val = getattr(cfg_obj, tok_attr, None)
                if isinstance(val, int) and val in old_to_new:
                    setattr(cfg_obj, tok_attr, int(old_to_new[val]))

    m.save_pretrained(pruned_dir)
    _ = prune_qwen_bpe_vocab(full_dir, pruned_dir, lang=lang)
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

    # Bit-for-bit token equivalence + reload self-test!
    old_tok = AutoTokenizer.from_pretrained(str(full_dir), trust_remote_code=True)
    m_check = DotsTtsModel.from_pretrained(str(pruned_dir))
    assert len(m_check.core._llm_base_model().layers) == llm_layers
    assert int(m_check.core.llm.get_input_embeddings().weight.shape[0]) == v_pad
    for ts in preset.get("vocab_test_strings", []):
        oids = old_tok.encode(ts, add_special_tokens=False)
        nids = m_check.tokenizer.encode(ts, add_special_tokens=False)
        assert nids == [old_to_new[i] for i in oids], f"Lossless vocab mismatch on {ts[:40]}!"
        assert m_check.tokenizer.decode(nids) == old_tok.decode(oids), "Decoded text mismatch!"
    del m, m_check

    # Bundle voice assets (anchors / emo_bank / speed_bank) and shared Vocos48kV3!
    for adir in preset.get("assets_dirs", []):
        src_a = Path(adir)
        if src_a.is_dir():
            dst_a = pruned_dir / src_a.name
            if dst_a.exists():
                shutil.rmtree(dst_a)
            shutil.copytree(src_a, dst_a)
    if Path(vocos_v3_dir).is_dir():
        dst_v = pruned_dir / "vocos_48k_v3"
        if dst_v.exists():
            shutil.rmtree(dst_v)
        shutil.copytree(vocos_v3_dir, dst_v)

    summary = json.loads((out_dir / "dit_summary.json").read_text(encoding="utf-8"))
    summary["pruned_model"] = str(pruned_dir)
    summary["vocab_prune"] = {k: v for k, v in vinfo.items() if k not in ("old_ids_ordered", "old_to_new")}
    summary["embed_params_saved_m"] = round((vinfo["old_vocab_size"] - v_pad) * 1536 / 1e6, 2)
    summary["wall_s"] = round(time.time() - t0, 1)
    (out_dir / "dit_summary.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    vol_tgr.commit()
    print(f"[VocabPrune] PASS -> {pruned_dir} (saved {summary['embed_params_saved_m']}M embed params)", flush=True)
    return summary


@app.function(
    image=eval_image,
    gpu="H100",
    cpu=8,
    memory=32768,
    timeout=1800,
    volumes=ALL_VOLS,
    secrets=[modal.Secret.from_name("huggingface")],
)
def run_stage_eval(
    preset: dict[str, Any],
    llm_layers: int = 8,
    vocos_v3_dir: str = DEFAULT_VOCOS_V3,
) -> dict:
    """Comprehensive Teacher vs Distilled Mini-8L eval (UTMOS, WavLM-SV, Seam Ratio, HF Sharpness, Whisper CER)."""
    import librosa
    import numpy as np
    import pyloudnorm as pyln
    import soundfile as sf
    import torch
    import whisper
    from jiwer import cer as calc_cer
    from scipy.signal import resample_poly
    from transformers import AutoFeatureExtractor, WavLMForXVector

    sys.path.insert(0, "/opt/mini_mf")
    from vocos_48k_v2 import Vocos48kV2
    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    vol_tgr.reload(); vol_lotm.reload(); vol_marine.reload()
    _mount_target_symlink(preset["target_vol_root"])

    lang = preset["lang"]
    out_root = Path(preset["out_root"])
    mini_dir = out_root / f"mini_{llm_layers}l_cfg0" / f"final_{lang}_pruned" / "model"
    eval_dir = out_root / "eval_clips"
    eval_dir.mkdir(parents=True, exist_ok=True)

    def norm_lufs(wav: np.ndarray) -> np.ndarray:
        meter = pyln.Meter(48000)
        l = meter.integrated_loudness(wav.astype(np.float64))
        if math.isfinite(l) and l > -60.0:
            wav = wav * (10.0 ** (max(-12.0, min(12.0, -20.0 - l)) / 20.0))
        mx = float(np.max(np.abs(wav)))
        if mx > 0.84:
            wav = wav * (0.84 / mx)
        return wav.astype(np.float32)

    def seam_ratio(lat_btd: torch.Tensor) -> float:
        x = lat_btd[0].float().cpu()
        d = (x[1:] - x[:-1]).norm(dim=-1)
        if len(d) < 12:
            return 1.0
        bnd = d[3::4]
        intr = torch.cat([d[0::4], d[1::4], d[2::4]])
        return round(float(bnd.mean().item() / max(1e-6, intr.mean().item())), 3)

    def strip_tags(s: str) -> str:
        s = re.sub(r"\[[A-Z]{2}\]", "", s)
        s = re.sub(r"<[^>]+>", "", s)
        s = re.sub(r"[\s，。！？、“”「」『』,.!?:;—…\-]+", "", s)
        return s.lower()

    vocos_v3 = Vocos48kV2.from_pretrained(vocos_v3_dir, device="cuda").eval()
    utmos = torch.hub.load("tarepan/SpeechMOS:v1.2.0", "utmos22_strong", trust_repo=True).to("cuda").eval()
    fe = AutoFeatureExtractor.from_pretrained("microsoft/wavlm-base-plus-sv")
    wavlm = WavLMForXVector.from_pretrained("microsoft/wavlm-base-plus-sv").to("cuda").eval()
    asr = whisper.load_model("medium", device="cuda")

    anchor_wav = preset["anchor_wav"]
    anchor_txt = Path(preset["anchor_txt"]).read_text(encoding="utf-8").strip()
    aw, _ = sf.read(anchor_wav, dtype="float32")
    if aw.ndim > 1:
        aw = aw.mean(axis=1)
    aw16 = resample_poly(norm_lufs(aw), 1, 3).astype(np.float32)
    with torch.no_grad():
        ae = wavlm(**fe(aw16, sampling_rate=16000, return_tensors="pt").to("cuda")).embeddings[0].float().cpu().numpy()
        anchor_emb = ae / (np.linalg.norm(ae) + 1e-12)

    def score_wav(w48: np.ndarray, ref_text: str) -> dict[str, Any]:
        w16 = resample_poly(w48, 1, 3).astype(np.float32)
        with torch.no_grad():
            u = float(utmos(torch.from_numpy(w16).unsqueeze(0).to("cuda"), sr=16000).item())
            e = wavlm(**fe(w16, sampling_rate=16000, return_tensors="pt").to("cuda")).embeddings[0].float().cpu().numpy()
            e = e / (np.linalg.norm(e) + 1e-12)
        hyp = asr.transcribe(w16, language=lang, fp16=True)["text"]
        ref_clean, hyp_clean = strip_tags(ref_text), strip_tags(hyp)
        cer_v = float(calc_cer(ref_clean, hyp_clean)) if ref_clean else 0.0
        f0 = librosa.yin(w16, fmin=65, fmax=520, sr=16000)
        voiced = f0[(f0 > 70) & (f0 < 500)]
        d1_rms = float(np.sqrt(np.mean(np.diff(w48) ** 2)) / max(1e-6, np.sqrt(np.mean(w48 ** 2))))
        return {
            "utmos": round(u, 3),
            "wavlm_sim": round(float(np.dot(e, anchor_emb)), 4),
            "cer": round(cer_v, 4),
            "f0_hz": round(float(np.median(voiced)) if len(voiced) > 10 else 0.0, 1),
            "d1_rms": round(d1_rms, 4),
            "dur_s": round(len(w48) / 48000.0, 2),
            "asr_hyp": hyp.strip(),
        }

    report: dict[str, Any] = {"target": preset["name"], "lang": lang, "systems": {}}
    passages = preset["eval_passages"]

    # 1. Teacher reference (10-step CFG = 20 DiT passes + BigVGAN & Vocos48kV3)
    rt_t = DotsTtsRuntime.from_pretrained(preset["teacher_model_path"], precision="bfloat16", optimize=False, max_generate_length=512)
    bv_t = rt_t.model._get_vocoder_inference()
    report["systems"]["teacher_20pass_bv"] = {}
    report["systems"]["teacher_20pass_v3"] = {}
    for pkey, ptxt in passages.items():
        prep = rt_t._prepare_inputs(
            text=ptxt, prompt_audio_path=anchor_wav, prompt_text=anchor_txt,
            language=lang.upper(), normalize_text=False, template_name=None,
        )
        seed_everything(42)
        lat = torch.cat(
            [
                lp.float()
                for lp in rt_t.model._generate_latents_stream(
                    prep, precision="bfloat16", ode_method="euler", num_steps=10,
                    guidance_scale=preset["distill_cfg_scale"], speaker_scale=preset["speaker_scale"],
                )
            ],
            dim=1,
        )
        sr_v = seam_ratio(lat)
        with torch.no_grad():
            for sys_k, fn in [("teacher_20pass_bv", bv_t.decode_latents), ("teacher_20pass_v3", vocos_v3.decode_latents)]:
                w = norm_lufs(fn(lat).float().cpu().squeeze().numpy())
                sf.write(str(eval_dir / f"{sys_k}__{pkey}.wav"), w, 48000, subtype="PCM_16")
                sc = score_wav(w, ptxt)
                sc["seam_ratio"] = sr_v
                report["systems"][sys_k][pkey] = sc
    del rt_t
    torch.cuda.empty_cache()

    # 2. Distilled Mini CFG0 (4-step & 6-step single-branch + BigVGAN & Vocos48kV3)
    rt_m = DotsTtsRuntime.from_pretrained(str(mini_dir), precision="bfloat16", optimize=False, max_generate_length=512)
    bv_m = rt_m.model._get_vocoder_inference()
    for nfe in (4, 6):
        report["systems"][f"mini_{llm_layers}l_nfe{nfe}_bv"] = {}
        report["systems"][f"mini_{llm_layers}l_nfe{nfe}_v3"] = {}
        for pkey, ptxt in passages.items():
            prep = rt_m._prepare_inputs(
                text=ptxt, prompt_audio_path=anchor_wav, prompt_text=anchor_txt,
                language=lang.upper(), normalize_text=False, template_name=None,
            )
            seed_everything(42)
            lat = torch.cat(
                [
                    lp.float()
                    for lp in rt_m.model._generate_latents_stream(
                        prep, precision="bfloat16", ode_method="euler", num_steps=nfe,
                        guidance_scale=0.0, speaker_scale=preset["speaker_scale"],
                    )
                ],
                dim=1,
            )
            sr_v = seam_ratio(lat)
            with torch.no_grad():
                for vtag, fn in [("bv", bv_m.decode_latents), ("v3", vocos_v3.decode_latents)]:
                    sys_k = f"mini_{llm_layers}l_nfe{nfe}_{vtag}"
                    w = norm_lufs(fn(lat).float().cpu().squeeze().numpy())
                    sf.write(str(eval_dir / f"{sys_k}__{pkey}.wav"), w, 48000, subtype="PCM_16")
                    sc = score_wav(w, ptxt)
                    sc["seam_ratio"] = sr_v
                    report["systems"][sys_k][pkey] = sc

    for sys_k, pmap in report["systems"].items():
        vals = [v for k, v in pmap.items() if not k.startswith("_")]
        pmap["_avg"] = {
            "utmos": round(float(np.mean([v["utmos"] for v in vals])), 3),
            "wavlm_sim": round(float(np.mean([v["wavlm_sim"] for v in vals])), 4),
            "cer": round(float(np.mean([v["cer"] for v in vals])), 4),
            "f0_hz": round(float(np.mean([v["f0_hz"] for v in vals])), 1),
            "d1_rms": round(float(np.mean([v["d1_rms"] for v in vals])), 4),
            "seam_ratio": round(float(np.mean([v["seam_ratio"] for v in vals])), 3),
        }
        print(f"  [{preset['name']} | {sys_k:20s}] avg={pmap['_avg']}", flush=True)

    (eval_dir / "eval_report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
    vol_tgr.commit()
    return report


@app.local_entrypoint()
def main(
    target: str = "zh_wuwen",
    stage: str = "all",
    pe_steps: int = 2500,
    llm_layers: int = 28,
    llm_steps: int = 2500,
    dit_steps: int = 2000,
    vocos_v3_dir: str = DEFAULT_VOCOS_V3,
):
    if target not in TARGET_PRESETS:
        raise ValueError(f"Unknown target={target!r}. Available: {list(TARGET_PRESETS)}")
    preset = TARGET_PRESETS[target]
    out_local = SCRIPT_DIR / "out" / "mini_mf" / f"distilled_{target}"
    out_local.mkdir(parents=True, exist_ok=True)

    if stage in ("pe", "all"):
        print(f"=== [{target}] Stage 1: 4L PatchEncoder Distillation ({pe_steps} steps) ===", flush=True)
        r_pe = run_stage_pe.remote(preset=preset, pe_layers=4, pe_steps=pe_steps)
        (out_local / "pe_summary.json").write_text(json.dumps(r_pe, indent=2))
        print(f"[{target}] PE DONE:", json.dumps(r_pe, indent=2), flush=True)

    if stage in ("llm", "all") and llm_layers < 28:
        print(f"=== [{target}] Stage 2: {llm_layers}L LLM Distillation on 4L PE ({llm_steps} steps) ===", flush=True)
        r_llm = run_stage_llm.remote(preset=preset, llm_layers=llm_layers, llm_steps=llm_steps)
        (out_local / "llm_summary.json").write_text(json.dumps(r_llm, indent=2))
        print(f"[{target}] LLM DONE:", json.dumps(r_llm, indent=2), flush=True)

    if stage in ("dit", "all"):
        print(f"=== [{target}] Stage 3: 18L CFG0 DiT + hidden_proj ({dit_steps} steps, LLM={llm_layers}L) + Lossless {preset['lang'].upper()} Prune ===", flush=True)
        r_dit = run_stage_dit_and_prune.remote(
            preset=preset, llm_layers=llm_layers, dit_steps=dit_steps, vocos_v3_dir=vocos_v3_dir
        )
        (out_local / "dit_summary.json").write_text(json.dumps(r_dit, indent=2))
        print(f"[{target}] DIT + PRUNE DONE:", json.dumps(r_dit, indent=2), flush=True)

    if stage in ("eval", "all"):
        print(f"=== [{target}] Stage 4: Full Verification Eval (Teacher vs Mini-{llm_layers}L + Vocos48kV3) ===", flush=True)
        r_ev = run_stage_eval.remote(preset=preset, llm_layers=llm_layers, vocos_v3_dir=vocos_v3_dir)
        (out_local / "eval_report.json").write_text(json.dumps(r_ev, indent=2, ensure_ascii=False))
        print(f"[{target}] EVAL DONE:", json.dumps({k: v["_avg"] for k, v in r_ev["systems"].items()}, indent=2), flush=True)
