"""Compact Option 1 (~839M total / 595M active, ~345 MB Q4) Universal Distillation Pipeline for 48 kHz `dots.tts-soar`.

SOTA 2025-2026 First-Try Recipe:
  1. Stage 1 (`pe`):   24L -> 4L causal PatchEncoder (305.5M -> 53.7M, val_cos >= 0.9997; auto-reuses existing!)
  2. Stage 2 (`llm`):  28L ALL-ATTENTION Qwen2.5-1.5B SwiGLU FFN Width Pruning (8960 -> 2048, -892M params!):
                       - Sequential layer-by-layer (l = 0..27) FLAP fluctuation + magnitude balanced (0.5 text + 0.5 audio)
                         neuron selection + exact closed-form Sequential Ridge OBS down_proj residual compensation
                       - Frozen-attention, frozen-embedding, MLP-only healing (1,200 steps on 4x H100, ~6 min, ~$1.60)
                         with 28-layer-aligned residual cosine loss + hidden_proj + eos_proj (zero skipping/forgetting!)
  3. Stage 3 (`dit`):  18L -> 12L ([0,1,2,4,6,8,9,11,13,15,16,17]), ffn=4096 -> 2048 DiT (adaLN untouched!):
                       - Sequential FLAP + Centered Ridge OBS (with exact bias shift) on DiT fc2 (4096 -> 2048)
                       - Hybrid dt=0 + IntMeanFlow (Integral Velocity Distillation, 0 JVPs, exact CFG-baked teacher
                         midpoint rollouts over NFE=6/4/3/2 grids) + 12-layer DiT cosine hints (on dt=0)
                         + 0.35 cross-patch 160 ms seam continuity (2,500 steps on 4x H100, ~14 min, ~$3.70)
                       - Lossless language-aware BPE vocab prune (en/zh/ja) + strict from_pretrained reload verification
  4. Stage 4 (`eval`): Side-by-side Teacher (20-pass) vs Compact Option 1 at NFE = 2, 3, 4, 6 (BigVGAN & Vocos48kV3)
                       measuring UTMOS, WavLM-SV, Whisper WER/CER, 160 ms seam ratio, F0, HF sharpness (d1/rms)
                       + real 4-thread CPU INT8 streaming benchmark across NFE = 2, 3, 4, 6.

Strictly respects <= 4 concurrent GPUs on Modal workspace `mreevewi`.

Examples:
  modal run modal_distill_compact_opt1.py --target tgr_en --stage all
  modal run modal_distill_compact_opt1.py --target zh_wuwen --stage all
  modal run modal_distill_compact_opt1.py --target ja_marine --stage all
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
app = modal.App("dots-soar-compact-opt1")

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
DIT_KEEP_INDICES = [0, 1, 2, 4, 6, 8, 9, 11, 13, 15, 16, 17]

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
# Target Presets (TGR EN, ZH Wu Wen, JA Marine)
# ---------------------------------------------------------------------------

TARGET_PRESETS: dict[str, dict[str, Any]] = {
    "tgr_en": {
        "name": "tgr_en",
        "lang": "en",
        "target_vol_root": "/vol_tgr",
        "teacher_model_path": "/vol/runs/tgr_soar_v2/checkpoint-00001800/model",
        "existing_pe_dir": "/vol_tgr/mini_mf/patch_encoder_4l",
        "warmstart_cfg0_dit": "/vol/mini_mf/dit_18l_cfg0/final/model",
        "train_config_path": "",  # built directly from train_sources / val_sources
        "train_sources": [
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
        "val_sources": [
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
        "latents_cache_dir": "/vol_tgr/mini_mf/latents_cache",
        "anchor_wav": "/vol/dataset/anchors/master_anchor.wav",
        "anchor_txt": "/vol/dataset/anchors/master_anchor.txt",
        "assets_dirs": ["/vol/dataset/anchors"],
        "distill_cfg_scale": 1.05,
        "speaker_scale": 1.5,
        "use_explicit_lang_arg": False,
        "out_root": "/vol_tgr/mini_mf/compact_opt1/tgr_en",
        "eval_passages": {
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
            "dialogue_pacing": (
                "\"You brought twenty-four soldiers to a tea shop?\" Hadrian asked, raising one eyebrow. "
                "\"No,\" Royce replied calmly, checking the latch on the window. \"I brought one—and a backup plan.\""
            ),
        },
        "vocab_test_strings": [
            "[文本]The rainforest was thick with wet green heat. Every breath carried the heavy scent of rotting leaves.\n"
            "\"You brought twenty-four soldiers?\" he asked—checking 1984's lock! [文本对应语音]<|audio_gen_start|>",
            "<|audio_comp_start|><|audio_comp_span|><|audio_comp_end|><|audio_gen_start|><|audio_gen_span|><|audio_gen_end|><|text_cond_end|>",
        ],
    },
    "zh_wuwen": {
        "name": "zh_wuwen",
        "lang": "zh",
        "target_vol_root": "/vol_lotm",
        "teacher_model_path": "/vol/runs/wuwen_soar_v1/checkpoint-00000900/model",
        "existing_pe_dir": "/vol_tgr/mini_mf/distilled/zh_wuwen/patch_encoder_4l",
        "train_config_path": "/vol/runs/wuwen_soar_v1/train_config.yaml",
        "latents_cache_dir": "/vol_tgr/mini_mf/latents_cache_lotm",
        "anchor_wav": "/vol/dataset/anchors/master_anchor.wav",
        "anchor_txt": "/vol/dataset/anchors/master_anchor.txt",
        "assets_dirs": ["/vol/dataset/anchors", "/vol/dataset/speed_bank"],
        "distill_cfg_scale": 1.15,
        "speaker_scale": 1.5,
        "use_explicit_lang_arg": True,
        "out_root": "/vol_tgr/mini_mf/compact_opt1/zh_wuwen",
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
        "existing_pe_dir": "",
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
        "use_explicit_lang_arg": True,
        "out_root": "/vol_tgr/mini_mf/compact_opt1/ja_marine",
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


def _resolve_pe_dir(preset: dict[str, Any]) -> Path:
    ex = preset.get("existing_pe_dir", "")
    if ex and (Path(ex) / "patch_encoder.safetensors").is_file():
        return Path(ex)
    return Path(preset["out_root"]) / "patch_encoder_4l"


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
        tmp_dir = Path("/tmp/_tok_export_opt1")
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


def _prepare_data_yaml(
    preset: dict[str, Any],
    dst_yaml_path: Path,
    pretrained_model_path: str,
    output_dir: str,
    max_train_steps: int,
    lr: float,
    max_audio_s: float = 36.0,
    max_samples: int = 3,
) -> None:
    import yaml

    src_yaml = preset.get("train_config_path", "")
    if src_yaml and Path(src_yaml).is_file():
        cfg = yaml.safe_load(Path(src_yaml).read_text(encoding="utf-8"))
    else:
        cfg = {
            "train_data": {
                "train_audio_sample_rate": 48000,
                "audio_samples_per_llm_token": 7680,
                "sources": copy.deepcopy(preset["train_sources"]),
                "num_tokens_per_epoch": 50000,
                "pin_memory": True,
            },
            "val_data": {
                "train_audio_sample_rate": 48000,
                "audio_samples_per_llm_token": 7680,
                "sources": copy.deepcopy(preset["val_sources"]),
                "pin_memory": True,
            },
            "train": {
                "seed": 42,
                "weight_decay": 0.01,
                "warmup_steps": 100,
                "gradient_accumulation_steps": 2,
                "grad_clip_norm": 1.0,
                "save_interval": 1000,
                "max_checkpoints_to_keep": 1,
                "log_interval": 50,
                "eval_interval": 500,
                "max_eval_batches": 15,
            },
        }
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
# Stage 1: 4L PatchEncoder Distillation (24L -> 4L, auto-skipped if exists!)
# ---------------------------------------------------------------------------

PE_DISTILL_SCRIPT = r'''
import json
import math
import os
import random
import time
from datetime import timedelta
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
    dist.init_process_group("nccl", timeout=timedelta(minutes=30))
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
        def forward(self, z, ds_lens):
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
    t0, step, epoch, best_val_cos = time.time(), 0, 0, -1.0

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
                mask = torch.arange(t_out.size(1), device=device).unsqueeze(0) < p_lens.unsqueeze(1)
                t_v, s_v = t_out[mask], s_out[mask]
                mse_sum += float(((s_v - t_v) ** 2).sum().item())
                ref_sq_sum += float((t_v ** 2).sum().item())
                cos_sum += float(F.cosine_similarity(s_v, t_v, dim=-1).sum().item())
                count += int(t_v.size(0))
        student_pe.train()
        return mse_sum / max(count * 1536, 1), math.sqrt(mse_sum / max(ref_sq_sum, 1e-8)), cos_sum / max(count, 1)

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
                pmask = torch.arange(t_out.size(1), device=device).unsqueeze(0) < p_lens.unsqueeze(1)
                t_v, s_v = t_out[pmask].float(), s_out[pmask].float()
                loss_mse = F.mse_loss(s_v, t_v)
                loss_cos = (1.0 - F.cosine_similarity(s_v, t_v, dim=-1)).mean()
                dmask = torch.arange(t_hids[0].size(1), device=device).unsqueeze(0) < ds_lens.unsqueeze(1)
                loss_hid = sum(F.mse_loss(s_hids[si][dmask].float(), t_hids[ti][dmask].float()) for si, ti in enumerate(align_targets)) / len(align_targets)
                loss = loss_mse + 0.5 * loss_cos + 0.1 * loss_hid
            loss.backward()
            torch.nn.utils.clip_grad_norm_(student_ddp.parameters(), 1.0)
            opt.step()
            sched.step()
            step += 1
            if rank == 0 and (step % 500 == 0 or step == 1 or step == max_steps):
                print(f"[PE step {step:4d}/{max_steps}] mse={loss_mse.item():.5f} cos={1.0 - loss_cos.item():.5f} ({time.time()-t0:.1f}s)", flush=True)
            if rank == 0 and (step % 1000 == 0 or step == max_steps):
                vmse, vrel, vcos = evaluate()
                print(f"  [PE VAL step {step}] val_mse={vmse:.5f} rel_l2={vrel:.4f} cos={vcos:.5f}", flush=True)
                if vcos > best_val_cos or step == max_steps:
                    best_val_cos = max(best_val_cos, vcos)
                    save_file({k: v.detach().cpu().contiguous() for k, v in student_pe.state_dict().items()}, str(out_dir / "patch_encoder.safetensors"))
                    (out_dir / "meta.json").write_text(json.dumps({"num_layers": num_layers, "step": step, "val_cos": round(vcos, 5)}, indent=2))

    dist.barrier()
    dist.destroy_process_group()


if __name__ == "__main__":
    main()
'''


# ---------------------------------------------------------------------------
# Stage 2: 28L All-Attn LLM Sequential FLAP + Ridge OBS (8960 -> 2048)
#          + Frozen-Attention MLP-Only 28L-Aligned Healing (~6 min, ~$1.60!)
# ---------------------------------------------------------------------------

LLM_COMPACT_SCRIPT = r'''
import json
import math
import os
import random
import time
from datetime import timedelta
from pathlib import Path
from typing import Any

import numpy as np
import torch
import torch.distributed as dist
import torch.nn as nn
import torch.nn.functional as F
from safetensors.torch import load_file, save_file
from torch.nn.parallel import DistributedDataParallel as DDP

from dots_tts.config import app as app_config
from dots_tts.data import builders as data_module
from dots_tts.models.dots_tts.model import DotsTtsModel
from dots_tts.modules.backbone.encoder import VAESemanticEncoder


class _StopAtLayer0(Exception):
    pass


def _tree_to_cpu(obj: Any) -> Any:
    if torch.is_tensor(obj):
        return obj.detach().cpu()
    if isinstance(obj, tuple):
        return tuple(_tree_to_cpu(x) for x in obj)
    if isinstance(obj, list):
        return [_tree_to_cpu(x) for x in obj]
    if isinstance(obj, dict):
        return {k: _tree_to_cpu(v) for k, v in obj.items()}
    return obj


def _tree_to_dev(obj: Any, device: torch.device) -> Any:
    if torch.is_tensor(obj):
        return obj.to(device, non_blocking=True)
    if isinstance(obj, tuple):
        return tuple(_tree_to_dev(x, device) for x in obj)
    if isinstance(obj, list):
        return [_tree_to_dev(x, device) for x in obj]
    if isinstance(obj, dict):
        return {k: _tree_to_dev(v, device) for k, v in obj.items()}
    return obj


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


def _swap_4l_pe(model: DotsTtsModel, pe_dir: str) -> None:
    if pe_dir and (Path(pe_dir) / "patch_encoder.safetensors").is_file():
        meta = json.loads((Path(pe_dir) / "meta.json").read_text(encoding="utf-8"))
        pe_layers = int(meta["num_layers"])
        model.config.PatchEncoder.num_layers = pe_layers
        model.core.config.PatchEncoder.num_layers = pe_layers
        new_pe = VAESemanticEncoder(
            in_dim=model.core.latent_dim, out_dim=model.core.llm_hidden_size, config=model.config
        )
        new_pe.load_state_dict(
            load_file(str(Path(pe_dir) / "patch_encoder.safetensors"), device="cpu"), strict=True
        )
        model.core.patch_encoder = new_pe


def _reshape_llm_mlps_empty(llm_base: nn.Module, target_inter: int, device: torch.device, dtype: torch.dtype) -> None:
    for layer in llm_base.layers:
        h_dim = int(layer.mlp.gate_proj.in_features)
        layer.mlp.gate_proj = nn.Linear(h_dim, target_inter, bias=False, device=device, dtype=dtype)
        layer.mlp.up_proj = nn.Linear(h_dim, target_inter, bias=False, device=device, dtype=dtype)
        layer.mlp.down_proj = nn.Linear(target_inter, h_dim, bias=False, device=device, dtype=dtype)


def run_sequential_flap_ridge_obs_rank0(
    *,
    teacher: DotsTtsModel,
    student: DotsTtsModel,
    train_loader,
    val_loader,
    target_inter: int,
    n_cal_batches: int,
    device: torch.device,
    out_weights_path: Path,
) -> dict[str, Any]:
    """Sequential layer-by-layer (l=0..27) FLAP fluctuation + balanced Ridge OBS on 28L Qwen2.5 FFN."""
    t_start = time.time()
    t_llm = teacher.core._llm_base_model()
    s_llm = student.core._llm_base_model()
    t_hproj = teacher.core.hidden_proj.eval()
    n_layers = len(t_llm.layers)
    inter_orig = int(t_llm.config.intermediate_size)
    h_dim = int(t_llm.config.hidden_size)

    def move_b(b):
        return {k: (v.to(device, non_blocking=True) if torch.is_tensor(v) else v) for k, v in b.items()}

    # 1. Cache initial embeddings & exact Qwen2DecoderLayer kwargs from layer 0 on N_cal batches
    cal_x_t: list[torch.Tensor] = []
    cal_x_s: list[torch.Tensor] = []
    cal_args: list[Any] = []
    cal_kwargs: list[Any] = []
    cal_valid: list[torch.Tensor] = []
    cal_out: list[torch.Tensor] = []

    print(f"[SeqOBS] Caching {n_cal_batches} calibration batches (24L PE teacher + 4L PE student)...", flush=True)
    with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
        for bi, rb in enumerate(train_loader):
            if len(cal_x_t) >= n_cal_batches:
                break
            if int(rb["input_ids"].size(0)) == 0:
                continue
            batch = student.prepare_training_batch(move_b(rb))
            proc = student.prepare_training_inputs(batch)
            _, seq_m, _ = student.core.causal_helper.create_causal_mask_and_pos(
                seq_lens=proc["input_ids_lengths"], max_len=proc["input_ids"].size(1)
            )
            t_in = _build_inputs_embeds(teacher.core, proc["input_ids"], batch["input_span_mask"], proc["latents_sampled"], proc["latent_lengths"])
            s_in = _build_inputs_embeds(student.core, proc["input_ids"], batch["input_span_mask"], proc["latents_sampled"], proc["latent_lengths"])

            cap: dict[str, Any] = {}
            def _cap_pre(_mod, args, kwargs):
                cap["extra_args"] = _tree_to_cpu(args[1:])
                cap["kwargs"] = _tree_to_cpu(kwargs)
                raise _StopAtLayer0()

            hk = t_llm.layers[0].register_forward_pre_hook(_cap_pre, with_kwargs=True)
            try:
                _ = t_llm(inputs_embeds=t_in, attention_mask=seq_m.long(), use_cache=False, return_dict=True)
            except _StopAtLayer0:
                pass
            finally:
                hk.remove()

            cal_x_t.append(t_in.detach().to(torch.bfloat16).cpu())
            cal_x_s.append(s_in.detach().to(torch.bfloat16).cpu())
            cal_args.append(cap["extra_args"])
            cal_kwargs.append(cap["kwargs"])
            cal_valid.append(seq_m.bool().cpu())
            cal_out.append((batch["output_span_mask"].bool() & seq_m.bool()).cpu())

    # Cache 12 val batches for exact step-0 measurement
    val_cache = []
    val_loader.set_epoch(0)
    with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
        for vi, vb in enumerate(val_loader):
            if vi >= 12:
                break
            if int(vb["input_ids"].size(0)) == 0:
                continue
            batch = student.prepare_training_batch(move_b(vb))
            proc = student.prepare_training_inputs(batch)
            _, seq_m, _ = student.core.causal_helper.create_causal_mask_and_pos(
                seq_lens=proc["input_ids_lengths"], max_len=proc["input_ids"].size(1)
            )
            t_in = _build_inputs_embeds(teacher.core, proc["input_ids"], batch["input_span_mask"], proc["latents_sampled"], proc["latent_lengths"])
            s_in = _build_inputs_embeds(student.core, proc["input_ids"], batch["input_span_mask"], proc["latents_sampled"], proc["latent_lengths"])
            th = t_llm(inputs_embeds=t_in, attention_mask=seq_m.long(), use_cache=False, return_dict=True).last_hidden_state
            tp = t_hproj(th)
            om = batch["output_span_mask"].bool() & seq_m.bool()
            val_cache.append((s_in.to(torch.bfloat16).cpu(), seq_m.long().cpu(), om.cpu(), th.float().cpu(), tp.float().cpu()))

    print(f"[SeqOBS] Running sequential layer-by-layer FLAP + Ridge OBS (0..{n_layers-1}, {inter_orig} -> {target_inter})...", flush=True)
    layer_cos_trace = []
    with torch.no_grad():
        for li in range(n_layers):
            t_lay = t_llm.layers[li]
            s_lay = s_llm.layers[li]

            sum_abs_t = torch.zeros(inter_orig, device=device, dtype=torch.float64)
            sum_h_t = torch.zeros(inter_orig, device=device, dtype=torch.float64)
            sum_h2_t = torch.zeros(inter_orig, device=device, dtype=torch.float64)
            sum_abs_a = torch.zeros(inter_orig, device=device, dtype=torch.float64)
            sum_h_a = torch.zeros(inter_orig, device=device, dtype=torch.float64)
            sum_h2_a = torch.zeros(inter_orig, device=device, dtype=torch.float64)
            n_txt, n_aud, n_tot = 0, 0, 0

            G = torch.zeros((inter_orig, inter_orig), device=device, dtype=torch.float32)
            B_cross = torch.zeros((inter_orig, h_dim), device=device, dtype=torch.float32)

            hook_buf: dict[str, torch.Tensor] = {}
            def _hk_down(_m, inp, _out):
                hook_buf["h_s"] = inp[0].detach()
            def _hk_mlp(_m, _inp, out):
                hook_buf["y_s"] = out.detach()

            h1 = s_lay.mlp.down_proj.register_forward_hook(_hk_down)
            h2 = s_lay.mlp.register_forward_hook(_hk_mlp)

            next_x_t: list[torch.Tensor] = []
            try:
                with torch.autocast("cuda", dtype=torch.bfloat16):
                    for bi in range(len(cal_x_t)):
                        xt_b = cal_x_t[bi].to(device, non_blocking=True)
                        xs_b = cal_x_s[bi].to(device, non_blocking=True)
                        ea = _tree_to_dev(cal_args[bi], device)
                        kw = _tree_to_dev(cal_kwargs[bi], device)

                        to = t_lay(xt_b, *ea, **kw)
                        xt_n = to[0] if isinstance(to, tuple) else to
                        next_x_t.append(xt_n.detach().to(torch.bfloat16).cpu())

                        so = s_lay(xs_b, *ea, **kw)
                        xs_orig_n = so[0] if isinstance(so, tuple) else so

                        h_s = hook_buf["h_s"].float()        # [B, T, 8960]
                        y_s = hook_buf["y_s"].float()        # [B, T, 1536]
                        xs_mid = xs_orig_n.float() - y_s     # exact x_s + attn(norm1(x_s))!
                        y_target = xt_n.float() - xs_mid     # exact sequential residual target!

                        vm = cal_valid[bi].to(device)
                        om = cal_out[bi].to(device)
                        tm = vm & (~om)
                        if tm.any():
                            ht = h_s[tm].double()
                            sum_abs_t += ht.abs().sum(dim=0)
                            sum_h_t += ht.sum(dim=0)
                            sum_h2_t += (ht * ht).sum(dim=0)
                            n_txt += int(ht.size(0))
                        if om.any():
                            ha = h_s[om].double()
                            sum_abs_a += ha.abs().sum(dim=0)
                            sum_h_a += ha.sum(dim=0)
                            sum_h2_a += (ha * ha).sum(dim=0)
                            n_aud += int(ha.size(0))
                        hv = h_s[vm]
                        ytv = y_target[vm]
                        if hv.size(0) > 0:
                            G.addmm_(hv.T, hv)
                            B_cross.addmm_(hv.T, ytv)
                            n_tot += int(hv.size(0))
            finally:
                h1.remove()
                h2.remove()

            # FLAP fluctuation (std) + Minitron mean-abs balanced 0.5 text + 0.5 audio
            w_norm = s_lay.mlp.down_proj.weight.detach().float().norm(dim=0).double()
            def _group_score(s_abs, s_h, s_h2, cnt):
                cnt = max(1, cnt)
                m_abs = s_abs / cnt
                m_h = s_h / cnt
                std_h = (s_h2 / cnt - m_h * m_h).clamp(min=0.0).sqrt()
                sc = (0.5 * (std_h / std_h.mean().clamp(min=1e-12)) + 0.5 * (m_abs / m_abs.mean().clamp(min=1e-12))) * w_norm
                return sc / sc.mean().clamp(min=1e-12)

            score = 0.5 * _group_score(sum_abs_t, sum_h_t, sum_h2_t, n_txt) + 0.5 * _group_score(sum_abs_a, sum_h_a, sum_h2_a, n_aud)
            keep = torch.argsort(score, descending=True)[:target_inter].sort().values

            # Exact Sequential Ridge OBS: min_W ||H_S W^T - Y_target||^2 + lam ||W - W_S0||^2
            G_SS = G[keep][:, keep] / max(1, n_tot)
            B_S = B_cross[keep] / max(1, n_tot)
            wg_orig = s_lay.mlp.gate_proj.weight.detach()
            wu_orig = s_lay.mlp.up_proj.weight.detach()
            wd_S0 = s_lay.mlp.down_proj.weight.detach()[:, keep].float()

            lam = 0.05 * float(G_SS.diagonal().mean().item()) + 1e-5
            A = G_SS.clone()
            A.diagonal().add_(lam)
            rhs = B_S - G_SS @ wd_S0.T
            delta_T = torch.linalg.solve(A, rhs)
            wd_star = wd_S0 + delta_T.T

            new_g = nn.Linear(h_dim, target_inter, bias=False, device=device, dtype=torch.bfloat16)
            new_u = nn.Linear(h_dim, target_inter, bias=False, device=device, dtype=torch.bfloat16)
            new_d = nn.Linear(target_inter, h_dim, bias=False, device=device, dtype=torch.bfloat16)
            new_g.weight.copy_(wg_orig[keep].to(torch.bfloat16))
            new_u.weight.copy_(wu_orig[keep].to(torch.bfloat16))
            new_d.weight.copy_(wd_star.to(torch.bfloat16))
            s_lay.mlp.gate_proj = new_g
            s_lay.mlp.up_proj = new_u
            s_lay.mlp.down_proj = new_d

            # Pass 2: Advance student X_s through the newly pruned layer!
            next_x_s: list[torch.Tensor] = []
            c_list = []
            with torch.autocast("cuda", dtype=torch.bfloat16):
                for bi in range(len(cal_x_s)):
                    xs_b = cal_x_s[bi].to(device, non_blocking=True)
                    ea = _tree_to_dev(cal_args[bi], device)
                    kw = _tree_to_dev(cal_kwargs[bi], device)
                    so = s_lay(xs_b, *ea, **kw)
                    xs_n = so[0] if isinstance(so, tuple) else so
                    next_x_s.append(xs_n.detach().to(torch.bfloat16).cpu())
                    if bi < 4:
                        vm = cal_valid[bi].to(device)
                        c_list.append(float(F.cosine_similarity(xs_n.float()[vm], next_x_t[bi].to(device).float()[vm], dim=-1).mean().item()))

            cal_x_t = next_x_t
            cal_x_s = next_x_s
            lc = float(np.mean(c_list))
            layer_cos_trace.append(round(lc, 5))
            if li % 4 == 0 or li == n_layers - 1:
                print(f"  [SeqOBS layer {li:2d}/{n_layers-1}] residual_cos={lc:.5f} ({time.time()-t_start:.1f}s)", flush=True)

    # Immediate step-0 validation!
    acos_l, pcos_l, mse_l = [], [], []
    with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
        for s_in_c, sm_c, om_c, th_c, tp_c in val_cache:
            sh = s_llm(inputs_embeds=s_in_c.to(device), attention_mask=sm_c.to(device), use_cache=False, return_dict=True).last_hidden_state.float()
            sp = t_hproj(sh.to(torch.bfloat16)).float()
            om_g = om_c.to(device)
            if om_g.any():
                acos_l.append(float(F.cosine_similarity(sh[om_g], th_c.to(device)[om_g], dim=-1).mean().item()))
                pcos_l.append(float(F.cosine_similarity(sp[om_g], tp_c.to(device)[om_g], dim=-1).mean().item()))
                mse_l.append(float(F.mse_loss(sh[om_g], th_c.to(device)[om_g]).item()))

    step0_info = {
        "target_inter": target_inter,
        "step0_val_mse": round(float(np.mean(mse_l)), 5),
        "step0_val_audio_cos": round(float(np.mean(acos_l)), 5),
        "step0_val_proj_cos": round(float(np.mean(pcos_l)), 5),
        "layer_cos_trace": layer_cos_trace,
        "elapsed_s": round(time.time() - t_start, 1),
    }
    print(f"[SeqOBS DONE] step0 val_mse={step0_info['step0_val_mse']:.5f} val_audio_cos={step0_info['step0_val_audio_cos']:.5f} val_proj_cos={step0_info['step0_val_proj_cos']:.5f} ({step0_info['elapsed_s']}s)", flush=True)

    # Save pruned LLM base weights for all ranks to load identically
    save_file({k: v.detach().cpu().contiguous() for k, v in s_llm.state_dict().items()}, str(out_weights_path))
    return step0_info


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
    dist.init_process_group("nccl", timeout=timedelta(minutes=30))
    torch.cuda.set_device(local_rank)
    device = torch.device("cuda", local_rank)

    teacher_path = os.environ["TEACHER_MODEL_PATH"]
    pe_dir = os.environ["PE_DIR"]
    cfg_path = os.environ["LLM_CONFIG_PATH"]
    target_inter = int(os.environ.get("LLM_INTER", "2048"))
    llm_steps = int(os.environ.get("LLM_STEPS", "1200"))
    grad_accum = int(os.environ.get("GRAD_ACCUM", "2"))
    lr_llm = float(os.environ.get("LR_LLM", "1.5e-4"))
    out_dir = Path(os.environ["LLM_OUT_DIR"])
    out_dir.mkdir(parents=True, exist_ok=True)
    init_weights_path = out_dir / "llm_init_seq_ridge.safetensors"

    torch.manual_seed(42 + rank)
    random.seed(42 + rank)
    np.random.seed(42 + rank)
    torch.backends.cuda.matmul.allow_tf32 = True

    teacher = DotsTtsModel.from_pretrained(teacher_path).to(device).eval()
    for p in teacher.parameters():
        p.requires_grad_(False)
    teacher.core.llm.to(torch.bfloat16)
    teacher.core.patch_encoder.to(torch.bfloat16)

    student = DotsTtsModel.from_pretrained(teacher_path)
    student.set_cfg_droprate(cfg_droprate=0.0, xvec_drop_rate=0.0)
    _swap_4l_pe(student, pe_dir)
    student = student.to(device)
    student.vocoder = teacher.vocoder
    student.xvector_extractor = teacher.xvector_extractor
    student.core.patch_encoder.to(torch.bfloat16).eval()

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

    # Step 2A: Rank 0 runs Sequential Layer-by-Layer FLAP + Ridge OBS and saves init weights
    student.core.llm.to(torch.bfloat16)
    step0_info: dict[str, Any] = {}
    if rank == 0:
        step0_info = run_sequential_flap_ridge_obs_rank0(
            teacher=teacher,
            student=student,
            train_loader=train_loader,
            val_loader=val_loader,
            target_inter=target_inter,
            n_cal_batches=48,
            device=device,
            out_weights_path=init_weights_path,
        )
    dist.barrier()

    # All ranks reshape student MLPs to target_inter & load exact Sequential Ridge OBS init!
    llm_base = student.core._llm_base_model()
    _reshape_llm_mlps_empty(llm_base, target_inter=target_inter, device=device, dtype=torch.bfloat16)
    llm_base.load_state_dict(load_file(str(init_weights_path), device=str(device)), strict=True)
    for cfg_obj in (student.core.llm.config, llm_base.config):
        cfg_obj.intermediate_size = target_inter

    # Step 2B: FREEZE ALL 28 ATTENTION LAYERS + EMBEDDINGS + LAYERNORMS; TRAIN ONLY PRUNED MLPs + FINAL NORM + EOS!
    for p in student.parameters():
        p.requires_grad_(False)
    for layer in llm_base.layers:
        layer.mlp.float()
        for p in layer.mlp.parameters():
            p.requires_grad_(True)
    llm_base.norm.float()
    for p in llm_base.norm.parameters():
        p.requires_grad_(True)
    student.core.eos_proj.float()
    for p in student.core.eos_proj.parameters():
        p.requires_grad_(True)

    if rank == 0:
        tot_layers_m = sum(p.numel() for p in llm_base.layers.parameters()) / 1e6
        trn_m = sum(p.numel() for p in student.parameters() if p.requires_grad) / 1e6
        print(
            f"[LLM-Compact] 28L All-Attn inter={target_inter} ({tot_layers_m:.1f}M layers, {trn_m:.1f}M trainable MLPs only!) | steps={llm_steps}",
            flush=True,
        )

    def move_batch(b: dict[str, Any]) -> dict[str, Any]:
        return {k: (v.to(device, non_blocking=True) if torch.is_tensor(v) else v) for k, v in b.items()}

    llm_mod = StudentLLMWithHeads(llm_base, student.core.eos_proj)
    llm_ddp = DDP(llm_mod, device_ids=[local_rank])
    opt = torch.optim.AdamW([p for p in llm_ddp.parameters() if p.requires_grad], lr=lr_llm, weight_decay=0.001)

    def lr_lambda(step: int) -> float:
        warmup = 60
        if step < warmup:
            return float(step + 1) / float(warmup)
        prog = (step - warmup) / max(1, llm_steps - warmup)
        return 0.05 + 0.95 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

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

        # 28-layer-aligned 1-to-1 scale-invariant residual cosine hints!
        loss_hint = loss_mse.new_zeros(())
        v_f = valid.float()
        v_sum = v_f.sum().clamp(min=1e-6)
        for li in range(len(s_hids)):
            cos_h = 1.0 - F.cosine_similarity(s_hids[li].float(), t_hids[li].float(), dim=-1)
            loss_hint = loss_hint + (cos_h * v_f).sum() / v_sum
        loss_hint = loss_hint / len(s_hids)

        total = loss_mse + 2.0 * loss_cos + 0.25 * loss_proj_mse + 2.0 * loss_proj_cos + 0.5 * loss_eos + 0.25 * loss_hint
        return total, float(loss_mse.item()), cos_audio, cos_proj

    t0 = time.time()
    opt_step, micro, epoch = 0, 0, 0
    r_mse = r_cos = r_pcos = 0.0
    r_cnt = 0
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
                if rank == 0 and (opt_step in (1, 25, 50, 100) or opt_step % 150 == 0 or opt_step == llm_steps):
                    print(
                        f"[LLM-Compact step {opt_step:4d}/{llm_steps}] mse={r_mse/r_cnt:.5f} "
                        f"audio_cos={r_cos/r_cnt:.5f} proj_cos={r_pcos/r_cnt:.5f} lr={sched.get_last_lr()[0]:.2e} ({time.time()-t0:.1f}s)",
                        flush=True,
                    )
                    r_mse = r_cos = r_pcos = 0.0; r_cnt = 0
                if opt_step in (250, 500, 750) or opt_step == llm_steps:
                    if rank == 0:
                        llm_mod.eval()
                        vm, vc, vpc = [], [], []
                        val_loader.set_epoch(0)
                        with torch.no_grad():
                            for vi, vb in enumerate(val_loader):
                                if vi >= 15:
                                    break
                                if int(vb["input_ids"].size(0)) == 0:
                                    continue
                                _, lm_v, lc_v, lpc_v = compute_loss(vb, eval_only=True)
                                vm.append(lm_v); vc.append(lc_v); vpc.append(lpc_v)
                        llm_mod.train()
                        print(f"  [LLM-Compact VAL step {opt_step}] val_mse={np.mean(vm):.5f} val_audio_cos={np.mean(vc):.5f} val_proj_cos={np.mean(vpc):.5f}", flush=True)
                        if opt_step == llm_steps:
                            save_dir = out_dir / "final" / "model"
                            student.save_pretrained(save_dir)
                            lc_p = save_dir / "llm_config.json"
                            if lc_p.is_file():
                                lc_j = json.loads(lc_p.read_text(encoding="utf-8"))
                                lc_j["intermediate_size"] = target_inter
                                lc_p.write_text(json.dumps(lc_j, indent=2), encoding="utf-8")
                            (out_dir / "llm_summary.json").write_text(
                                json.dumps(
                                    {
                                        "llm_layers": len(llm_base.layers),
                                        "intermediate_size": target_inter,
                                        "step0_seq_obs": step0_info,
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
# Stage 3: 12L, ffn=2048 DiT + Sequential FLAP-Ridge OBS fc2 Init
#          + Hybrid dt=0 & IntMeanFlow (NFE=6/4/3/2) + 12L Hints + 0.35 Seam!
# ---------------------------------------------------------------------------

DIT_COMPACT_INTMEANFLOW_SCRIPT = r'''
import copy
import json
import math
import os
import random
import time
from datetime import timedelta
from pathlib import Path
from typing import Any

import numpy as np
import torch
import torch.distributed as dist
import torch.nn as nn
import torch.nn.functional as F
from einops import rearrange
from safetensors.torch import load_file, save_file
from torch.nn.parallel import DistributedDataParallel as DDP

from dots_tts.config import app as app_config
from dots_tts.data import builders as data_module
from dots_tts.models.dots_tts.config import MeanFlowConfig
from dots_tts.models.dots_tts.model import DotsTtsModel
from dots_tts.modules.backbone.dit import DiT

DIT_KEEP_INDICES = [0, 1, 2, 4, 6, 8, 9, 11, 13, 15, 16, 17]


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


def build_compact_dit_shell(llm_compact_path: str, dit_layers: int, dit_ffn: int) -> DotsTtsModel:
    student = DotsTtsModel.from_pretrained(llm_compact_path)
    student.set_cfg_droprate(cfg_droprate=0.0, xvec_drop_rate=0.0)

    old_dit = student.core.velocity_field_predictor
    mf_cfg = MeanFlowConfig(enabled=True, use_duration_embedding=True)
    student.config.meanflow = mf_cfg
    student.config.sampling = None
    student.config.DiT.num_layers = dit_layers
    student.config.DiT.ffn_hidden_size = dit_ffn
    student.core.config.meanflow = mf_cfg
    student.core.config.DiT.num_layers = dit_layers
    student.core.config.DiT.ffn_hidden_size = dit_ffn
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
        # Initialize duration_embedder output layer to 0 (matches upstream enable_meanflow_student!)
        nn.init.normal_(new_dit.duration_embedder.mlp[0].weight, std=0.02)
        nn.init.zeros_(new_dit.duration_embedder.mlp[0].bias)
        nn.init.zeros_(new_dit.duration_embedder.mlp[-1].weight)
        nn.init.zeros_(new_dit.duration_embedder.mlp[-1].bias)
        # Copy untouched attn + norm1 + norm2 + adaLN_modulation from selected teacher blocks!
        for si, ti in enumerate(DIT_KEEP_INDICES):
            ob = old_dit.blocks[ti]
            nb = new_dit.blocks[si]
            nb.norm1.load_state_dict(ob.norm1.state_dict())
            nb.norm2.load_state_dict(ob.norm2.state_dict())
            nb.attn.load_state_dict(ob.attn.state_dict())
            nb.adaLN_modulation.load_state_dict(ob.adaLN_modulation.state_dict())
    student.core.velocity_field_predictor = new_dit
    return student


def run_dit_seq_flap_ridge_obs_rank0(
    *,
    teacher: DotsTtsModel,
    student: DotsTtsModel,
    train_loader,
    speaker_scale: float,
    dit_ffn: int,
    n_cal_batches: int,
    device: torch.device,
    out_weights_path: Path,
) -> dict[str, Any]:
    """Sequential FLAP + Centered Ridge OBS (with exact bias shift!) on DiT 12L fc1/fc2 (4096 -> 2048)."""
    t0 = time.time()
    t_dit = teacher.core.velocity_field_predictor
    s_dit = student.core.velocity_field_predictor
    ffn_orig = int(t_dit.blocks[0].ffn.fc1.out_features)
    h_dim = int(t_dit.blocks[0].ffn.fc1.in_features)

    def move_b(b):
        return {k: (v.to(device, non_blocking=True) if torch.is_tensor(v) else v) for k, v in b.items()}

    cal_x: list[torch.Tensor] = []
    cal_c: list[torch.Tensor] = []
    cal_am: list[torch.Tensor] = []
    cal_pos: list[torch.Tensor] = []
    cal_sm: list[torch.Tensor] = []

    print(f"[DiT-SeqOBS] Caching {n_cal_batches} calibration batches...", flush=True)
    with torch.no_grad(), torch.autocast("cuda", dtype=torch.bfloat16):
        for bi, rb in enumerate(train_loader):
            if len(cal_x) >= n_cal_batches:
                break
            if int(rb["input_ids"].size(0)) == 0:
                continue
            batch = student.prepare_training_batch(move_b(rb))
            proc = student.prepare_training_inputs(batch)
            B = proc["input_ids"].size(0)
            lat_norm = student.core.io_helper.normalize(proc["latents_sampled"]).float()
            t_hid, t_emb = _run_llm_hiddens(
                teacher.core, proc["input_ids"], proc["input_ids_lengths"],
                batch["input_span_mask"], proc["latents_sampled"], proc["latent_lengths"],
            )
            t_hid_fm = torch.where(batch["output_span_mask"].unsqueeze(-1), t_hid, t_emb)
            t_xvec = teacher.core.xvec_proj(proc["xvector"].float() * speaker_scale)
            t_vec = torch.linspace(0.05, 0.95, B, device=device, dtype=torch.float32)
            z0 = torch.randn_like(lat_norm)
            xt = teacher.core.fm_helper.sample_x_t(z0, lat_norm, t_vec.view(-1, 1, 1))
            pref = teacher.core.io_helper.prepare_meanflow_inputs_for_dit(
                hiddens=t_hid_fm.float(), latents=lat_norm, latent_lens=proc["latent_lengths"],
                hidden_proj=teacher.core.hidden_proj, latent_proj=teacher.core.latent_proj,
                noisy_proj=teacher.core.coordinate_proj, span_mask=batch["output_span_mask"],
                hidden_patch_size=teacher.core.hidden_patch_size, latent_patch_size=teacher.core.latent_patch_size,
                cfg_mask=torch.zeros(B, device=device, dtype=torch.bool), noise_latents=xt,
            )
            c = t_dit.time_embedder(t_vec.to(torch.bfloat16)) + t_xvec.to(torch.bfloat16)
            x0 = t_dit.input_layer(pref["fm_seq"].to(torch.bfloat16))
            cal_x.append(x0.detach().cpu())
            cal_c.append(c.detach().cpu())
            cal_am.append(pref["fm_attn_mask"].detach().cpu())
            cal_pos.append(pref["fm_pos_ids"].detach().cpu())
            cal_sm.append(pref["fm_seq_mask"].detach().bool().cpu())

    print(f"[DiT-SeqOBS] Pruning {len(DIT_KEEP_INDICES)} DiT blocks ({ffn_orig} -> {dit_ffn}) with FLAP + Centered Ridge OBS...", flush=True)
    with torch.no_grad():
        for si, ti in enumerate(DIT_KEEP_INDICES):
            t_blk = t_dit.blocks[ti]
            s_blk = s_dit.blocks[si]

            sum_abs = torch.zeros(ffn_orig, device=device, dtype=torch.float64)
            sum_h = torch.zeros(ffn_orig, device=device, dtype=torch.float64)
            sum_h2 = torch.zeros(ffn_orig, device=device, dtype=torch.float64)
            G = torch.zeros((ffn_orig, ffn_orig), device=device, dtype=torch.float32)
            n_tok = 0

            h_buf: dict[str, torch.Tensor] = {}
            def _hk(_m, inp, _out):
                h_buf["h"] = inp[0].detach()
            hk = t_blk.ffn.fc2.register_forward_hook(_hk)
            try:
                with torch.autocast("cuda", dtype=torch.bfloat16):
                    for bi in range(len(cal_x)):
                        _ = t_blk(
                            cal_x[bi].to(device), cal_c[bi].to(device),
                            mask=cal_am[bi].to(device), pos_ids=cal_pos[bi].to(device),
                        )
                        hv = h_buf["h"].float()[cal_sm[bi].to(device)]
                        if hv.size(0) > 0:
                            hd = hv.double()
                            sum_abs += hd.abs().sum(dim=0)
                            sum_h += hd.sum(dim=0)
                            sum_h2 += (hd * hd).sum(dim=0)
                            G.addmm_(hv.T, hv)
                            n_tok += int(hv.size(0))
            finally:
                hk.remove()

            mu = (sum_h / max(1, n_tok)).float()
            std_h = (sum_h2 / max(1, n_tok) - (sum_h / max(1, n_tok)).pow(2)).clamp(min=0.0).sqrt()
            m_abs = sum_abs / max(1, n_tok)
            w_norm = t_blk.ffn.fc2.weight.detach().float().norm(dim=0).double()
            score = (0.5 * (std_h / std_h.mean().clamp(min=1e-12)) + 0.5 * (m_abs / m_abs.mean().clamp(min=1e-12))) * w_norm
            order = torch.argsort(score, descending=True)
            keep = order[:dit_ffn].sort().values
            drop = order[dit_ffn:]

            # Centered covariance + exact Ridge OBS + bias shift!
            Sigma = G / max(1, n_tok) - torch.outer(mu, mu)
            S_SS = Sigma[keep][:, keep]
            S_DS = Sigma[drop][:, keep]
            W_S = t_blk.ffn.fc2.weight.detach()[:, keep].float()
            W_D = t_blk.ffn.fc2.weight.detach()[:, drop].float()
            b2 = t_blk.ffn.fc2.bias.detach().float()

            lam = 0.05 * float(S_SS.diagonal().mean().item()) + 1e-5
            A = S_SS.clone()
            A.diagonal().add_(lam)
            delta_T = torch.linalg.solve(A, (W_D @ S_DS).T)
            W_S_star = W_S + delta_T.T
            b2_star = b2 + W_D @ mu[drop] - delta_T.T @ mu[keep]

            s_blk.ffn.fc1.weight.copy_(t_blk.ffn.fc1.weight.detach()[keep].to(s_blk.ffn.fc1.weight.dtype))
            s_blk.ffn.fc1.bias.copy_(t_blk.ffn.fc1.bias.detach()[keep].to(s_blk.ffn.fc1.bias.dtype))
            s_blk.ffn.fc2.weight.copy_(W_S_star.to(s_blk.ffn.fc2.weight.dtype))
            s_blk.ffn.fc2.bias.copy_(b2_star.to(s_blk.ffn.fc2.bias.dtype))

            # Advance cal_x sequentially through newly pruned student block si!
            next_x = []
            with torch.autocast("cuda", dtype=torch.bfloat16):
                for bi in range(len(cal_x)):
                    out_b = s_blk(
                        cal_x[bi].to(device), cal_c[bi].to(device),
                        mask=cal_am[bi].to(device), pos_ids=cal_pos[bi].to(device),
                    )
                    next_x.append(out_b.detach().to(torch.bfloat16).cpu())
            cal_x = next_x
            if si % 3 == 0 or si == len(DIT_KEEP_INDICES) - 1:
                print(f"  [DiT-SeqOBS block {si:2d}/{len(DIT_KEEP_INDICES)-1} <- teacher {ti:2d}] done ({time.time()-t0:.1f}s)", flush=True)

    save_file({k: v.detach().cpu().contiguous() for k, v in s_dit.state_dict().items()}, str(out_weights_path))
    return {"dit_layers": len(DIT_KEEP_INDICES), "dit_ffn": dit_ffn, "keep_indices": DIT_KEEP_INDICES, "elapsed_s": round(time.time() - t0, 1)}


def main():
    rank = int(os.environ["RANK"])
    local_rank = int(os.environ["LOCAL_RANK"])
    world_size = int(os.environ["WORLD_SIZE"])
    dist.init_process_group("nccl", timeout=timedelta(minutes=30))
    torch.cuda.set_device(local_rank)
    device = torch.device("cuda", local_rank)

    teacher_path = os.environ["TEACHER_MODEL_PATH"]
    llm_compact_path = os.environ["LLM_COMPACT_PATH"]
    cfg_path = os.environ["DIT_CONFIG_PATH"]
    dit_layers = int(os.environ.get("DIT_LAYERS", "12"))
    dit_ffn = int(os.environ.get("DIT_FFN", "2048"))
    max_steps = int(os.environ.get("DIT_STEPS", "2500"))
    grad_accum = int(os.environ.get("DIT_GRAD_ACCUM", "2"))
    lr = float(os.environ.get("DIT_LR", "5e-5"))
    cfg_scale = float(os.environ.get("DISTILL_CFG_SCALE", "1.05"))
    speaker_scale = float(os.environ.get("SPEAKER_SCALE", "1.5"))
    out_dir = Path(os.environ["DIT_OUT_DIR"])
    out_dir.mkdir(parents=True, exist_ok=True)
    init_dit_path = out_dir / "dit_init_seq_ridge.safetensors"

    torch.manual_seed(42 + rank)
    random.seed(42 + rank)
    np.random.seed(42 + rank)
    torch.backends.cuda.matmul.allow_tf32 = True

    student = build_compact_dit_shell(llm_compact_path, dit_layers=dit_layers, dit_ffn=dit_ffn).to(device)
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

    # Step 3A: Rank 0 runs Sequential FLAP + Centered Ridge OBS on DiT fc1/fc2 (4096 -> 2048)
    dit_init_info: dict[str, Any] = {}
    if rank == 0:
        student.core.velocity_field_predictor.to(torch.bfloat16)
        dit_init_info = run_dit_seq_flap_ridge_obs_rank0(
            teacher=teacher,
            student=student,
            train_loader=train_loader,
            speaker_scale=speaker_scale,
            dit_ffn=dit_ffn,
            n_cal_batches=36,
            device=device,
            out_weights_path=init_dit_path,
        )
    dist.barrier()

    student.core.velocity_field_predictor.load_state_dict(
        load_file(str(init_dit_path), device=str(device)), strict=True
    )
    student.core.velocity_field_predictor.float()
    student.core.hidden_proj.float()

    for p in student.parameters():
        p.requires_grad_(False)
    for p in student.core.velocity_field_predictor.parameters():
        p.requires_grad_(True)
    for p in student.core.hidden_proj.parameters():
        p.requires_grad_(True)

    class DiTWithHProj(nn.Module):
        def __init__(self, dit: nn.Module, hproj: nn.Module):
            super().__init__()
            self.dit = dit
            self.hproj = hproj

        def forward(self, s_hid_fm, latents_norm, latent_lengths, output_span_mask, zero_cfg, xt, t_vec, dt_vec, s_xvec_cond, collect_hints: bool = False):
            s_prefix = student.core.io_helper.prepare_meanflow_inputs_for_dit(
                hiddens=s_hid_fm.float(), latents=latents_norm, latent_lens=latent_lengths,
                hidden_proj=self.hproj, latent_proj=student.core.latent_proj,
                noisy_proj=student.core.coordinate_proj, span_mask=output_span_mask,
                hidden_patch_size=student.core.hidden_patch_size, latent_patch_size=student.core.latent_patch_size,
                cfg_mask=zero_cfg, noise_latents=xt,
            )
            s_hids: list[torch.Tensor] = []
            hooks = []
            if collect_hints:
                for blk in self.dit.blocks:
                    hooks.append(blk.register_forward_hook(lambda _m, _i, out: s_hids.append(out)))
            try:
                svt = self.dit(
                    x=s_prefix["fm_seq"].to(torch.bfloat16),
                    timesteps=t_vec.to(torch.bfloat16),
                    duration=dt_vec.to(torch.bfloat16),
                    pos_ids=s_prefix["fm_pos_ids"],
                    mask=s_prefix["fm_seq_mask"],
                    attn_mask=s_prefix["fm_attn_mask"],
                    g_cond=s_xvec_cond.to(torch.bfloat16),
                )
            finally:
                for hk in hooks:
                    hk.remove()

            pred = student.core.io_helper.get_dit_outputs(
                pred_v=svt, fm_prefix_lengths=s_prefix["fm_prefix_lengths"],
                fm_gen_lengths=s_prefix["fm_gen_lengths"], fm_gen_patch_size=s_prefix["fm_gen_patch_size"],
                latent_patch_size=s_prefix["latent_patch_size"],
            ).float()
            return pred, s_hids, s_prefix["fm_seq_mask"].bool()

    dit_mod = DiTWithHProj(student.core.velocity_field_predictor, student.core.hidden_proj)
    ema_mod = copy.deepcopy(dit_mod).eval()
    for p in ema_mod.parameters():
        p.requires_grad_(False)
    dit_ddp = DDP(dit_mod, device_ids=[local_rank])

    if rank == 0:
        dp = sum(p.numel() for p in student.core.velocity_field_predictor.parameters()) / 1e6
        active_dp = sum(
            sum(p.numel() for p in blk.attn.parameters()) + sum(p.numel() for p in blk.ffn.parameters())
            for blk in student.core.velocity_field_predictor.blocks
        ) / 1e6
        print(
            f"[CompactIntMF] {dit_layers}L ffn={dit_ffn} DiT ({dp:.1f}M total / {active_dp:.1f}M active streaming) "
            f"| Hybrid dt=0 + IntMeanFlow (NFE=6/4/3/2) | cfg={cfg_scale} spk={speaker_scale} steps={max_steps}",
            flush=True,
        )

    dur_params = list(dit_mod.dit.duration_embedder.parameters())
    dur_ids = {id(p) for p in dur_params}
    base_params = [p for p in dit_ddp.parameters() if p.requires_grad and id(p) not in dur_ids]
    opt = torch.optim.AdamW(
        [
            {"params": base_params, "lr": lr},
            {"params": [p for p in dit_ddp.parameters() if p.requires_grad and id(p) in dur_ids], "lr": lr * 3.0},
        ],
        weight_decay=0.01,
    )

    def lr_lambda(step: int) -> float:
        warmup = 120
        if step < warmup:
            return float(step + 1) / float(warmup)
        prog = (step - warmup) / max(1, max_steps - warmup)
        return 0.04 + 0.96 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

    sched = torch.optim.lr_scheduler.LambdaLR(opt, lr_lambda)

    def move_batch(b: dict[str, Any]) -> dict[str, Any]:
        return {k: (v.to(device, non_blocking=True) if torch.is_tensor(v) else v) for k, v in b.items()}

    frame_w = torch.tensor([1.35, 1.0, 1.0, 1.15], device=device, dtype=torch.float32)
    frame_w = frame_w / frame_w.mean()

    # Synchronized mode schedule across all 4 ranks so DDP load-balancing is 100%!
    # (name, dt_val, n_midpoint_substeps, exact_grid_times)
    MODES = [
        ("dt0", 0.0, 0, [0.0, 1.0 / 6, 0.25, 1.0 / 3, 0.5, 2.0 / 3, 0.75, 5.0 / 6]),
        ("nfe6", 1.0 / 6.0, 1, [0.0, 1.0 / 6, 2.0 / 6, 3.0 / 6, 4.0 / 6, 5.0 / 6]),
        ("nfe4", 0.25, 2, [0.0, 0.25, 0.50, 0.75]),
        ("nfe3", 1.0 / 3.0, 2, [0.0, 1.0 / 3, 2.0 / 3]),
        ("nfe2", 0.50, 3, [0.0, 0.50]),
    ]
    MODE_WEIGHTS = [0.25, 0.20, 0.25, 0.20, 0.10]
    mode_rng = random.Random(20261128)  # IDENTICAL on all ranks!

    def sample_times_for_mode(mode_tuple, B: int) -> tuple[torch.Tensor, torch.Tensor]:
        mname, dt_val, _nsub, grid = mode_tuple
        t_out = torch.empty(B, device=device, dtype=torch.float32)
        for b in range(B):
            if mname == "dt0":
                if random.random() < 0.50:
                    t_out[b] = random.choice(grid)
                else:
                    t_out[b] = float(torch.sigmoid(torch.randn(())).clamp(0.0, 0.99).item())
            else:
                if random.random() < 0.85:
                    t_out[b] = random.choice(grid)
                else:
                    t_out[b] = random.uniform(0.0, max(1e-4, 1.0 - dt_val))
        dt_out = torch.full((B,), float(dt_val), device=device, dtype=torch.float32)
        return t_out, dt_out

    def eval_teacher_cfg_v(
        z_cur: torch.Tensor,
        t_cur: torch.Tensor,
        t_prefix: dict[str, Any],
        t_uncond: dict[str, Any],
        t_xvec_cond: torch.Tensor,
        capture_hints: bool = False,
    ) -> tuple[torch.Tensor, list[torch.Tensor]]:
        """Run one batched [cond; uncond] frozen teacher 18L DiT pass returning CFG velocity [N_p, 4, 128]."""
        B = z_cur.size(0)
        z_in = z_cur.to(teacher.core.coordinate_proj.weight.dtype)
        fm_c = teacher.core.io_helper.replace_noise_latents_in_fm_seq(t_prefix, z_in, teacher.core.coordinate_proj)
        fm_u = teacher.core.io_helper.replace_noise_latents_in_fm_seq(t_uncond, z_in, teacher.core.coordinate_proj)
        fm_both = torch.cat([fm_c, fm_u], dim=0).to(torch.bfloat16)
        t_both = torch.cat([t_cur, t_cur], dim=0).to(torch.bfloat16)

        t_hids: list[torch.Tensor] = []
        hooks = []
        if capture_hints:
            for ti in DIT_KEEP_INDICES:
                hooks.append(
                    teacher.core.velocity_field_predictor.blocks[ti].register_forward_hook(
                        lambda _m, _i, out, _B=B: t_hids.append(out[:_B].detach())
                    )
                )
        try:
            vt_both = teacher.core.velocity_field_predictor(
                x=fm_both,
                timesteps=t_both,
                pos_ids=torch.cat([t_prefix["fm_pos_ids"], t_uncond["fm_pos_ids"]], dim=0),
                mask=torch.cat([t_prefix["fm_seq_mask"], t_uncond["fm_seq_mask"]], dim=0),
                attn_mask=torch.cat([t_prefix["fm_attn_mask"], t_uncond["fm_attn_mask"]], dim=0),
                g_cond=torch.cat([t_xvec_cond, torch.zeros_like(t_xvec_cond)], dim=0).to(torch.bfloat16),
            )
        finally:
            for hk in hooks:
                hk.remove()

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
        return pred_c + cfg_scale * (pred_c - pred_u), t_hids

    def apply_vel_to_z(z_cur: torch.Tensor, v_patches: torch.Tensor, valid_patch_counts: torch.Tensor, step_h: float) -> torch.Tensor:
        v_flat = rearrange(v_patches, "n p d -> (n p) d")
        z_new = z_cur.clone()
        offset = 0
        for b in range(z_cur.size(0)):
            n_frames = int(valid_patch_counts[b].item()) * 4
            if n_frames <= 0:
                continue
            z_new[b, :n_frames, :] = z_cur[b, :n_frames, :] + v_flat[offset : offset + n_frames, :] * step_h
            offset += n_frames
        return z_new

    def compute_step_loss(raw_batch: dict[str, Any], mode_tuple, use_ema: bool = False) -> tuple[torch.Tensor, float, float, float]:
        mname, dt_val, n_sub, _grid = mode_tuple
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

        t_vec, dt_vec = sample_times_for_mode(mode_tuple, B)
        z0 = torch.randn_like(latents_norm)
        xt = student.core.fm_helper.sample_x_t(z0, latents_norm, t_vec.view(-1, 1, 1))
        zero_cfg = torch.zeros(B, device=device, dtype=torch.bool)
        ones_cfg = torch.ones(B, device=device, dtype=torch.bool)
        want_hints = (mname == "dt0") and (not use_ema)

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
            if n_sub == 0:
                target, t_hids = eval_teacher_cfg_v(xt, t_vec, t_prefix, t_uncond, t_xvec_cond, capture_hints=want_hints)
            else:
                # IntMeanFlow: Exact JVP-free Midpoint (RK2) Integral Velocity Distillation!
                z_cur = xt.float()
                cur_t = t_vec.float()
                h = float(dt_val) / float(n_sub)
                vpc = t_prefix["valid_patch_counts"]
                for _ in range(n_sub):
                    k1, _ = eval_teacher_cfg_v(z_cur, cur_t, t_prefix, t_uncond, t_xvec_cond, capture_hints=False)
                    z_mid = apply_vel_to_z(z_cur, k1, vpc, 0.5 * h)
                    k2, _ = eval_teacher_cfg_v(z_mid, cur_t + 0.5 * h, t_prefix, t_uncond, t_xvec_cond, capture_hints=False)
                    z_cur = apply_vel_to_z(z_cur, k2, vpc, h)
                    cur_t = cur_t + h
                mean_v = (z_cur - xt.float()) / float(dt_val)
                chunks = []
                for b in range(B):
                    n_frames = int(vpc[b].item()) * 4
                    if n_frames > 0:
                        chunks.append(rearrange(mean_v[b, :n_frames, :], "(n p) d -> n p d", p=4))
                target = torch.cat(chunks, dim=0)
                t_hids = []

        fn = ema_mod if use_ema else dit_ddp
        with torch.autocast("cuda", dtype=torch.bfloat16):
            pred, s_hids, s_seq_mask = fn(
                s_hid_fm, latents_norm, latent_lengths, output_span_mask,
                zero_cfg, xt, t_vec, dt_vec, s_xvec_cond, collect_hints=want_hints,
            )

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
                    scale_1mt = (1.0 - t_vec[b]).clamp(min=0.15)
                    bnd_losses.append(((seam_diff * w_pair).sum() / w_pair.sum().clamp(min=1e-6)) * scale_1mt)
            offset += cnt

        w = torch.cat(mask_flat, dim=0)
        ws = w.sum().clamp(min=1e-6)
        loss_mse = (per_patch_mse * w).sum() / ws
        loss_intra = (intra_diff * w).sum() / ws
        loss_bnd = torch.stack(bnd_losses).mean() if bnd_losses else loss_mse.new_zeros(())

        loss_hint = loss_mse.new_zeros(())
        if want_hints and len(s_hids) == len(t_hids) and len(s_hids) > 0:
            vf = s_seq_mask.float()
            vsum = vf.sum().clamp(min=1e-6)
            for sh_i, th_i in zip(s_hids, t_hids):
                ch = 1.0 - F.cosine_similarity(sh_i.float(), th_i.float(), dim=-1)
                loss_hint = loss_hint + (ch * vf).sum() / vsum
            loss_hint = loss_hint / len(s_hids)

        total = loss_mse + 0.25 * loss_intra + 0.35 * loss_bnd + 0.15 * loss_hint
        return total, float(loss_mse.item()), float(loss_bnd.item()), float(loss_hint.item())

    def save_exported(tag: str):
        save_dir = out_dir / tag / "model"
        orig_d, orig_h = student.core.velocity_field_predictor, student.core.hidden_proj
        student.core.velocity_field_predictor = ema_mod.dit
        student.core.hidden_proj = ema_mod.hproj
        student.save_pretrained(save_dir)
        student.core.velocity_field_predictor, student.core.hidden_proj = orig_d, orig_h
        print(f"  [CompactIntMF] Saved checkpoint -> {save_dir}", flush=True)

    t0 = time.time()
    opt_step, micro, epoch = 0, 0, 0
    ema_decay = 0.995
    run_mse = run_bnd = run_hint = 0.0
    run_cnt = run_hcnt = 0
    opt.zero_grad(set_to_none=True)

    while opt_step < max_steps:
        epoch += 1
        train_loader.set_epoch(epoch)
        for raw_batch in train_loader:
            if opt_step >= max_steps:
                break
            if int(raw_batch["input_ids"].size(0)) == 0:
                continue
            cur_mode = mode_rng.choices(MODES, weights=MODE_WEIGHTS, k=1)[0]
            sync_now = (micro + 1) % grad_accum == 0
            ctx = dit_ddp.no_sync() if not sync_now else torch.enable_grad()
            with ctx:
                loss, lm, lb, lh = compute_step_loss(raw_batch, cur_mode, use_ema=False)
                (loss / grad_accum).backward()
            run_mse += lm; run_bnd += lb; run_cnt += 1
            if cur_mode[0] == "dt0":
                run_hint += lh; run_hcnt += 1
            micro += 1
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
                if rank == 0 and (opt_step % 200 == 0 or opt_step == 1 or opt_step == max_steps):
                    print(
                        f"[CompactIntMF step {opt_step:4d}/{max_steps}] mse={run_mse/max(1,run_cnt):.5f} "
                        f"bnd={run_bnd/max(1,run_cnt):.5f} hint={run_hint/max(1,run_hcnt):.5f} "
                        f"lr={sched.get_last_lr()[0]:.2e} ({time.time()-t0:.1f}s)",
                        flush=True,
                    )
                    run_mse = run_bnd = run_hint = 0.0; run_cnt = run_hcnt = 0
                if opt_step in (800, 1600) or opt_step == max_steps:
                    if rank == 0:
                        val_scores: dict[str, dict[str, float]] = {}
                        for vmode in (MODES[0], MODES[1], MODES[2], MODES[3]):
                            vm, vb = [], []
                            val_loader.set_epoch(0)
                            with torch.no_grad():
                                for vi, bv in enumerate(val_loader):
                                    if vi >= 8:
                                        break
                                    if int(bv["input_ids"].size(0)) == 0:
                                        continue
                                    _, lm_v, lb_v, _ = compute_step_loss(bv, vmode, use_ema=True)
                                    vm.append(lm_v); vb.append(lb_v)
                            val_scores[vmode[0]] = {"mse": round(float(np.mean(vm)), 5), "bnd": round(float(np.mean(vb)), 5)}
                        print(f"  [CompactIntMF VAL step {opt_step}] {val_scores}", flush=True)
                        if opt_step == max_steps:
                            save_exported("final_fullvocab")
                            (out_dir / "dit_summary.json").write_text(
                                json.dumps(
                                    {
                                        "dit_init": dit_init_info,
                                        "steps": opt_step,
                                        "ema_val_by_mode": val_scores,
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


# ---------------------------------------------------------------------------
# Stage 3 Option B: Pure 100% dt=0 CFG0 18L ffn=4096 DiT + hidden_proj (~1.00B!)
# ---------------------------------------------------------------------------

DIT_OPTB_18L_CFG0_SCRIPT = r'''
import copy
import json
import math
import os
import random
import time
from datetime import timedelta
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


def build_optb_student(llm_compact_path: str, warmstart_cfg0_path: str = "") -> DotsTtsModel:
    student = DotsTtsModel.from_pretrained(llm_compact_path)
    student.set_cfg_droprate(cfg_droprate=0.0, xvec_drop_rate=0.0)

    old_dit = student.core.velocity_field_predictor
    mf_cfg = MeanFlowConfig(enabled=True, use_duration_embedding=True)
    student.config.meanflow = mf_cfg
    student.config.sampling = None
    student.core.config.meanflow = mf_cfg
    student.core.meanflow_config = mf_cfg
    student.core.mode = "meanflow"

    new_dit = DiT(
        in_dim=student.core.fm_hidden_size,
        out_dim=student.core.latent_dim,
        transformer_config=student.config.DiT,
        mode="meanflow",
    )
    with torch.no_grad():
        if warmstart_cfg0_path and Path(warmstart_cfg0_path).is_dir():
            ws = DotsTtsModel.from_pretrained(warmstart_cfg0_path)
            new_dit.load_state_dict(ws.core.velocity_field_predictor.state_dict(), strict=True)
            student.core.hidden_proj.load_state_dict(ws.core.hidden_proj.state_dict(), strict=True)
            del ws
        else:
            new_dit.input_layer.load_state_dict(old_dit.input_layer.state_dict())
            new_dit.time_embedder.load_state_dict(old_dit.time_embedder.state_dict())
            new_dit.output_layer.load_state_dict(old_dit.output_layer.state_dict())
            for si in range(len(old_dit.blocks)):
                new_dit.blocks[si].load_state_dict(old_dit.blocks[si].state_dict())
        # Permanently zero & freeze duration_embedder -> native single-branch NO-CFG 6-step Euler!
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


def sample_flow_times(batch_size: int, device: torch.device) -> torch.Tensor:
    grid_vals = [0.0, 1.0 / 6.0, 0.25, 2.0 / 6.0, 0.5, 4.0 / 6.0, 0.75, 5.0 / 6.0]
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
    dist.init_process_group("nccl", timeout=timedelta(minutes=30))
    torch.cuda.set_device(local_rank)
    device = torch.device("cuda", local_rank)

    teacher_path = os.environ["TEACHER_MODEL_PATH"]
    llm_compact_path = os.environ["LLM_COMPACT_PATH"]
    warmstart_cfg0_path = os.environ.get("WARMSTART_CFG0_DIT", "")
    cfg_path = os.environ["DIT_CONFIG_PATH"]
    max_steps = int(os.environ.get("DIT_STEPS", "800"))
    grad_accum = int(os.environ.get("DIT_GRAD_ACCUM", "2"))
    lr = float(os.environ.get("DIT_LR", "2e-5"))
    cfg_scale = float(os.environ.get("DISTILL_CFG_SCALE", "1.05"))
    speaker_scale = float(os.environ.get("SPEAKER_SCALE", "1.5"))
    out_dir = Path(os.environ["DIT_OUT_DIR"])
    out_dir.mkdir(parents=True, exist_ok=True)

    torch.manual_seed(42 + rank)
    random.seed(42 + rank)
    np.random.seed(42 + rank)
    torch.backends.cuda.matmul.allow_tf32 = True

    student = build_optb_student(llm_compact_path, warmstart_cfg0_path).to(device)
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
            f"[OptB-18L-CFG0] 18L ffn=4096 pure dt=0 DiT ({dp:.1f}M) + hidden_proj on 4L PE + 28L inter={student.core._llm_base_model().config.intermediate_size} "
            f"| warmstart={bool(warmstart_cfg0_path)} | cfg={cfg_scale} spk={speaker_scale} steps={max_steps} lr={lr}",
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
        warmup = min(80, max(20, max_steps // 10))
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
        print(f"  [OptB-18L-CFG0] Saved checkpoint -> {save_dir}", flush=True)

    t0 = time.time()
    opt_step, micro, epoch = 0, 0, 0
    ema_decay = 0.995
    run_mse = run_bnd = 0.0
    run_cnt = 0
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
                if rank == 0 and (opt_step in (1, 100) or opt_step % 200 == 0 or opt_step == max_steps):
                    print(
                        f"[OptB-18L-CFG0 step {opt_step:4d}/{max_steps}] mse={run_mse/max(1,run_cnt):.5f} "
                        f"bnd={run_bnd/max(1,run_cnt):.5f} lr={sched.get_last_lr()[0]:.2e} ({time.time()-t0:.1f}s)",
                        flush=True,
                    )
                    run_mse = run_bnd = 0.0; run_cnt = 0
                if opt_step % 400 == 0 or opt_step == max_steps:
                    if rank == 0:
                        vm, vb = [], []
                        val_loader.set_epoch(0)
                        with torch.no_grad():
                            for vi, bv in enumerate(val_loader):
                                if vi >= 15:
                                    break
                                if int(bv["input_ids"].size(0)) == 0:
                                    continue
                                _, lm_v, lb_v = compute_step_loss(bv, use_ema=True)
                                vm.append(lm_v); vb.append(lb_v)
                        print(f"  [OptB-18L-CFG0 VAL step {opt_step}] ema_val_mse={np.mean(vm):.5f} val_bnd={np.mean(vb):.5f}", flush=True)
                        if opt_step == max_steps:
                            save_exported("final_fullvocab")
                            (out_dir / "dit_summary.json").write_text(
                                json.dumps(
                                    {
                                        "mode": "optb_18l_pure_dt0_cfg0",
                                        "warmstarted": bool(warmstart_cfg0_path),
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


# ---------------------------------------------------------------------------
# Modal Stage Functions (strictly <= 4 concurrent GPUs!)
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

    pe_dir = _resolve_pe_dir(preset)
    if (pe_dir / "patch_encoder.safetensors").is_file():
        meta = json.loads((pe_dir / "meta.json").read_text(encoding="utf-8"))
        meta["out_dir"] = str(pe_dir)
        meta["reused"] = True
        print(f"[PE] Reusing already-verified 4L PatchEncoder at {pe_dir} (val_cos={meta.get('val_cos')})!", flush=True)
        return meta

    pe_dir.mkdir(parents=True, exist_ok=True)
    script_path = Path("/tmp/run_pe_opt1.py")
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
            "PE_OUT_DIR": str(pe_dir),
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
    meta = json.loads((pe_dir / "meta.json").read_text(encoding="utf-8"))
    meta["out_dir"] = str(pe_dir)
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
def run_stage_llm(
    preset: dict[str, Any],
    llm_inter: int = 2048,
    llm_steps: int = 800,
    lr_llm: float = 1.8e-5,
) -> dict:
    vol_tgr.reload(); vol_lotm.reload(); vol_marine.reload()
    _mount_target_symlink(preset["target_vol_root"])

    out_root = Path(preset["out_root"])
    pe_dir = _resolve_pe_dir(preset)
    out_dir = out_root / f"llm_28l_inter{llm_inter}"
    out_dir.mkdir(parents=True, exist_ok=True)
    cfg_path = out_dir / "llm_data.yaml"
    _prepare_data_yaml(
        preset,
        cfg_path,
        pretrained_model_path=preset["teacher_model_path"],
        output_dir=str(out_dir),
        max_train_steps=llm_steps,
        lr=lr_llm,
    )
    script_path = Path("/tmp/run_llm_compact_opt1.py")
    script_path.write_text(LLM_COMPACT_SCRIPT, encoding="utf-8")

    env = os.environ.copy()
    env.update(
        {
            "TEACHER_MODEL_PATH": preset["teacher_model_path"],
            "PE_DIR": str(pe_dir),
            "LLM_CONFIG_PATH": str(cfg_path),
            "LLM_INTER": str(llm_inter),
            "LLM_STEPS": str(llm_steps),
            "GRAD_ACCUM": "2",
            "LR_LLM": str(lr_llm),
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
        if "[LLM-Compact VAL" in line or "[SeqOBS DONE]" in line:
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
    llm_inter: int = 2048,
    dit_layers: int = 18,
    dit_ffn: int = 4096,
    dit_steps: int = 1500,
    lr_dit: float = 3.0e-5,
    vocos_v3_dir: str = DEFAULT_VOCOS_V3,
) -> dict:
    import torch
    from transformers import AutoTokenizer
    from dots_tts.models.dots_tts.model import DotsTtsModel

    vol_tgr.reload(); vol_lotm.reload(); vol_marine.reload()
    _mount_target_symlink(preset["target_vol_root"])

    out_root = Path(preset["out_root"])
    llm_compact_dir = out_root / f"llm_28l_inter{llm_inter}" / "final" / "model"
    out_dir = out_root / f"compact_28l_i{llm_inter}_dit{dit_layers}l_f{dit_ffn}"
    out_dir.mkdir(parents=True, exist_ok=True)
    cfg_path = out_dir / "dit_data.yaml"
    _prepare_data_yaml(
        preset,
        cfg_path,
        pretrained_model_path=str(llm_compact_dir),
        output_dir=str(out_dir),
        max_train_steps=dit_steps,
        lr=lr_dit,
    )
    use_optb = (dit_layers == 18 and dit_ffn == 4096)
    script_path = Path("/tmp/run_dit_compact_opt1.py")
    script_path.write_text(DIT_OPTB_18L_CFG0_SCRIPT if use_optb else DIT_COMPACT_INTMEANFLOW_SCRIPT, encoding="utf-8")

    env = os.environ.copy()
    env.update(
        {
            "TEACHER_MODEL_PATH": preset["teacher_model_path"],
            "LLM_COMPACT_PATH": str(llm_compact_dir),
            "WARMSTART_CFG0_DIT": preset.get("warmstart_cfg0_dit", ""),
            "DIT_CONFIG_PATH": str(cfg_path),
            "DIT_LAYERS": str(dit_layers),
            "DIT_FFN": str(dit_ffn),
            "DIT_STEPS": str(dit_steps),
            "DIT_GRAD_ACCUM": "2",
            "DIT_LR": str(lr_dit),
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
        if "VAL step" in line or "[DiT-SeqOBS" in line:
            try:
                vol_tgr.commit()
            except Exception:
                pass
    rc = proc.wait()
    vol_tgr.commit()
    if rc != 0:
        raise RuntimeError(f"run_stage_dit_and_prune failed with exit code {rc}")

    # Lossless language-aware BPE vocab pruning + strict reload & bit-for-bit verification!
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
            cfg_obj.intermediate_size = llm_inter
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
        lc["intermediate_size"] = llm_inter
        lc["num_hidden_layers"] = 28
        for tok_attr in ("bos_token_id", "eos_token_id", "pad_token_id"):
            val = lc.get(tok_attr)
            if isinstance(val, int) and val in old_to_new:
                lc[tok_attr] = int(old_to_new[val])
        lc_p.write_text(json.dumps(lc, indent=2), encoding="utf-8")

    # Strict native reload + architecture & bit-for-bit tokenizer self-test!
    old_tok = AutoTokenizer.from_pretrained(str(full_dir), trust_remote_code=True)
    m_check = DotsTtsModel.from_pretrained(str(pruned_dir))
    assert len(m_check.core._llm_base_model().layers) == 28
    assert int(m_check.core._llm_base_model().layers[0].mlp.gate_proj.out_features) == llm_inter
    assert len(m_check.core.velocity_field_predictor.blocks) == dit_layers
    assert int(m_check.core.velocity_field_predictor.blocks[0].ffn.fc1.out_features) == dit_ffn
    assert len(m_check.core.patch_encoder.encoder.layers) == 4
    assert int(m_check.core.llm.get_input_embeddings().weight.shape[0]) == v_pad
    for ts in preset.get("vocab_test_strings", []):
        oids = old_tok.encode(ts, add_special_tokens=False)
        nids = m_check.tokenizer.encode(ts, add_special_tokens=False)
        assert nids == [old_to_new[i] for i in oids], f"Lossless vocab mismatch on {ts[:40]}!"
        assert m_check.tokenizer.decode(nids) == old_tok.decode(oids), "Decoded text mismatch!"
    del m, m_check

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
    print(f"[VocabPrune] STRICT RELOAD PASS -> {pruned_dir} (saved {summary['embed_params_saved_m']}M embed params)", flush=True)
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
    llm_inter: int = 2048,
    dit_layers: int = 12,
    dit_ffn: int = 2048,
    vocos_v3_dir: str = DEFAULT_VOCOS_V3,
) -> dict:
    """Comprehensive Teacher vs Compact Option 1 eval across NFE = 2, 3, 4, 6 (Vocos48kV3 & BigVGAN)."""
    import librosa
    import numpy as np
    import pyloudnorm as pyln
    import soundfile as sf
    import torch
    import whisper
    from jiwer import cer as calc_cer, wer as calc_wer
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
    compact_dir = out_root / f"compact_28l_i{llm_inter}_dit{dit_layers}l_f{dit_ffn}" / f"final_{lang}_pruned" / "model"
    eval_dir = out_root / f"eval_clips_dit{dit_layers}l_f{dit_ffn}"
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
        return round(float(d[3::4].mean().item() / max(1e-6, torch.cat([d[0::4], d[1::4], d[2::4]]).mean().item())), 3)

    def clean_text_en(s: str) -> str:
        return re.sub(r"[^a-z0-9 ]+", "", s.lower()).strip()

    def clean_text_cjk(s: str) -> str:
        s = re.sub(r"\[[A-Z]{2}\]", "", s)
        s = re.sub(r"<[^>]+>", "", s)
        s = re.sub(r"[\s，。！？、“”「」『』,.!?:;—…\-]+", "", s)
        return s.lower()

    vocos_v3 = Vocos48kV2.from_pretrained(vocos_v3_dir, device="cuda").eval()
    utmos = torch.hub.load("tarepan/SpeechMOS:v1.2.0", "utmos22_strong", trust_repo=True).to("cuda").eval()
    fe = AutoFeatureExtractor.from_pretrained("microsoft/wavlm-base-plus-sv")
    wavlm = WavLMForXVector.from_pretrained("microsoft/wavlm-base-plus-sv").to("cuda").eval()
    asr = whisper.load_model("base.en" if lang == "en" else "medium", device="cuda")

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
        hyp = asr.transcribe(w16, language=None if lang == "en" else lang, fp16=True)["text"]
        if lang == "en":
            err_k, err_v = "wer", float(calc_wer(clean_text_en(ref_text), clean_text_en(hyp)))
        else:
            err_k, err_v = "cer", float(calc_cer(clean_text_cjk(ref_text), clean_text_cjk(hyp)))
        f0 = librosa.yin(w16, fmin=65, fmax=520, sr=16000)
        voiced = f0[(f0 > 70) & (f0 < 500)]
        d1_rms = float(np.sqrt(np.mean(np.diff(w48) ** 2)) / max(1e-6, np.sqrt(np.mean(w48 ** 2))))
        return {
            "utmos": round(u, 3),
            "wavlm_sim": round(float(np.dot(e, anchor_emb)), 4),
            err_k: round(err_v, 4),
            "f0_hz": round(float(np.median(voiced)) if len(voiced) > 10 else 0.0, 1),
            "d1_rms": round(d1_rms, 4),
            "dur_s": round(len(w48) / 48000.0, 2),
            "asr_hyp": hyp.strip(),
        }

    def prep_inputs(rt: DotsTtsRuntime, ptxt: str):
        if preset.get("use_explicit_lang_arg", False):
            return rt._prepare_inputs(
                text=ptxt, prompt_audio_path=anchor_wav, prompt_text=anchor_txt,
                language=lang.upper(), normalize_text=False, template_name=None,
            )
        return rt._prepare_inputs(text=ptxt, prompt_audio_path=anchor_wav, prompt_text=anchor_txt, template_name=None)

    report: dict[str, Any] = {"target": preset["name"], "lang": lang, "compact_model": str(compact_dir), "systems": {}}
    passages = preset["eval_passages"]

    # 1. Teacher reference (10-step CFG = 20 DiT passes)
    rt_t = DotsTtsRuntime.from_pretrained(preset["teacher_model_path"], precision="bfloat16", optimize=False, max_generate_length=512)
    bv_t = rt_t.model._get_vocoder_inference()
    report["systems"]["teacher_20pass_bv"] = {}
    report["systems"]["teacher_20pass_v3"] = {}
    for pkey, ptxt in passages.items():
        prep = prep_inputs(rt_t, ptxt)
        seed_everything(42)
        lat = torch.cat(
            [lp.float() for lp in rt_t.model._generate_latents_stream(
                prep, precision="bfloat16", ode_method="euler", num_steps=10,
                guidance_scale=preset["distill_cfg_scale"], speaker_scale=preset["speaker_scale"],
            )],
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

    # 2. Compact Option B (NFE=4, 6) or IntMeanFlow (NFE=2, 3, 4, 6)
    rt_m = DotsTtsRuntime.from_pretrained(str(compact_dir), precision="bfloat16", optimize=False, max_generate_length=512)
    bv_m = rt_m.model._get_vocoder_inference()
    nfe_sweep = (4, 6) if (dit_layers == 18 and dit_ffn == 4096) else (2, 3, 4, 6)
    for nfe in nfe_sweep:
        voc_list = [("v3", vocos_v3.decode_latents)] if nfe == 2 else [("bv", bv_m.decode_latents), ("v3", vocos_v3.decode_latents)]
        for vtag, _ in voc_list:
            report["systems"][f"compact_nfe{nfe}_{vtag}"] = {}
        for pkey, ptxt in passages.items():
            prep = prep_inputs(rt_m, ptxt)
            seed_everything(42)
            lat = torch.cat(
                [lp.float() for lp in rt_m.model._generate_latents_stream(
                    prep, precision="bfloat16", ode_method="euler", num_steps=nfe,
                    guidance_scale=0.0, speaker_scale=preset["speaker_scale"],
                )],
                dim=1,
            )
            sr_v = seam_ratio(lat)
            with torch.no_grad():
                for vtag, fn in voc_list:
                    sys_k = f"compact_nfe{nfe}_{vtag}"
                    w = norm_lufs(fn(lat).float().cpu().squeeze().numpy())
                    sf.write(str(eval_dir / f"{sys_k}__{pkey}.wav"), w, 48000, subtype="PCM_16")
                    sc = score_wav(w, ptxt)
                    sc["seam_ratio"] = sr_v
                    report["systems"][sys_k][pkey] = sc

    err_k = "wer" if lang == "en" else "cer"
    for sys_k, pmap in report["systems"].items():
        vals = [v for k, v in pmap.items() if not k.startswith("_")]
        pmap["_avg"] = {
            "utmos": round(float(np.mean([v["utmos"] for v in vals])), 3),
            "wavlm_sim": round(float(np.mean([v["wavlm_sim"] for v in vals])), 4),
            err_k: round(float(np.mean([v[err_k] for v in vals])), 4),
            "f0_hz": round(float(np.mean([v["f0_hz"] for v in vals])), 1),
            "d1_rms": round(float(np.mean([v["d1_rms"] for v in vals])), 4),
            "seam_ratio": round(float(np.mean([v["seam_ratio"] for v in vals])), 3),
        }
        print(f"  [{preset['name']} | {sys_k:20s}] avg={pmap['_avg']}", flush=True)

    (eval_dir / "eval_report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
    vol_tgr.commit()
    return report


@app.function(
    image=base_image,
    cpu=4,
    memory=16384,
    timeout=900,
    volumes=ALL_VOLS,
)
def run_stage_cpu_bench(
    preset: dict[str, Any],
    llm_inter: int = 2048,
    dit_layers: int = 12,
    dit_ffn: int = 2048,
    vocos_v3_dir: str = DEFAULT_VOCOS_V3,
) -> dict:
    """Real 4-thread x86 CPU INT8 streaming latency & param breakdown across NFE = 2, 3, 4, 6."""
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

    lang = preset["lang"]
    out_root = Path(preset["out_root"])
    compact_dir = out_root / f"compact_28l_i{llm_inter}_dit{dit_layers}l_f{dit_ffn}" / f"final_{lang}_pruned" / "model"

    res: dict[str, Any] = {"threads": 4, "model_dir": str(compact_dir)}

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
    res["vocoder_cpu_ms"] = round(float(np.median(vt)), 2)

    # 2. Exact param accounting
    model = DotsTtsModel.from_pretrained(str(compact_dir)).eval()
    llm_base = model.core._llm_base_model()
    pe = model.core.patch_encoder
    dit = model.core.velocity_field_predictor

    llm_layers_m = sum(p.numel() for p in llm_base.layers.parameters()) / 1e6
    llm_embed_m = sum(p.numel() for p in llm_base.embed_tokens.parameters()) / 1e6
    pe_m = sum(p.numel() for p in pe.parameters()) / 1e6
    dit_total_m = sum(p.numel() for p in dit.parameters()) / 1e6
    dit_active_m = sum(
        sum(p.numel() for p in blk.attn.parameters()) + sum(p.numel() for p in blk.ffn.parameters())
        for blk in dit.blocks
    ) / 1e6
    proj_m = (
        sum(p.numel() for p in model.core.hidden_proj.parameters())
        + sum(p.numel() for p in model.core.latent_proj.parameters())
        + sum(p.numel() for p in model.core.coordinate_proj.parameters())
        + sum(p.numel() for p in model.core.xvec_proj.parameters())
        + sum(p.numel() for p in model.core.eos_proj.parameters())
        + sum(p.numel() for p in model.xvector_extractor.parameters())
    ) / 1e6

    res["params_m"] = {
        "llm_28l_layers": round(llm_layers_m, 2),
        "llm_embed_table": round(llm_embed_m, 2),
        "pe_4l": round(pe_m, 2),
        "dit_total": round(dit_total_m, 2),
        "dit_active_streaming": round(dit_active_m, 2),
        "vocoder_vocos48k_v3": round(voc_m, 2),
        "projs_and_campplus": round(proj_m, 2),
        "total_unique_inference_m": round(llm_layers_m + llm_embed_m + pe_m + dit_total_m + voc_m + proj_m, 2),
        "active_streaming_m": round(llm_layers_m + pe_m + dit_active_m + voc_m + 3.0, 2),
        "orig_soar_v2_m": 2153.2,
    }

    # 3. LLM 28L inter=2048 INT8 1-token step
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
    res["llm_int8_ms"] = round(float(np.median(lt)), 2)

    # 4. PE 4L INT8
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

    # 5. DiT 12L ffn=2048 INT8 across NFE = 2, 3, 4, 6
    res["by_nfe"] = {}
    md = DotsTtsModel.from_pretrained(str(compact_dir)).eval()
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
    for nfe in (2, 3, 4, 6):
        cache = runner.allocate_cache(batch_size=1, nfe=nfe)
        g_cond = torch.randn(1, 1024)
        tg = torch.linspace(0.0, 1.0, nfe + 1)
        all_mods = torch.stack(
            [fdit.fused_adaln(fdit.build_condition(tg[oi:oi+1], duration=(tg[oi+1]-tg[oi]).view(1), g_cond=g_cond)) for oi in range(nfe)],
            dim=0,
        )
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
                    vel, nk, nv = runner.step(
                        zc, prev_unit=prev_u, current_hidden=cur_h, all_mods=all_mods[oi],
                        cache_k=cache.cache_k[oi], cache_v=cache.cache_v[oi],
                        rotary_cos=rc, rotary_sin=rs, sdpa_mask=sm,
                    )
                    cache.cache_k[oi, :, :, :, vt_idx:vt_idx+5, :].copy_(nk)
                    cache.cache_v[oi, :, :, :, vt_idx:vt_idx+5, :].copy_(nv)
                    zc = zc + (1.0 / nfe) * vel
            el = (time.perf_counter() - t0) * 1000.0
            if si >= 3:
                dt_l.append(el)
        dit_ms = round(float(np.median(dt_l)), 2)
        tot = round(res["llm_int8_ms"] + res["pe_4l_int8_ms"] + dit_ms + res["vocoder_cpu_ms"], 2)
        res["by_nfe"][f"nfe{nfe}"] = {
            "dit_int8_ms": dit_ms,
            "total_per_160ms_patch_ms": tot,
            "rtf_4core_x86_pytorch_int8": round(tot / 160.0, 3),
        }

    (out_root / "cpu_bench.json").write_text(json.dumps(res, indent=2), encoding="utf-8")
    vol_tgr.commit()
    print("[COMPACT OPT1 CPU BENCH]", json.dumps(res, indent=2), flush=True)
    return res


@app.local_entrypoint()
def main(
    target: str = "tgr_en",
    stage: str = "all",
    llm_inter: int = 2048,
    llm_steps: int = 800,
    dit_layers: int = 18,
    dit_ffn: int = 4096,
    dit_steps: int = 1500,
    lr_dit: float = 3.0e-5,
    pe_steps: int = 2500,
    vocos_v3_dir: str = DEFAULT_VOCOS_V3,
):
    if target not in TARGET_PRESETS:
        raise ValueError(f"Unknown target={target!r}. Available: {list(TARGET_PRESETS)}")
    preset = TARGET_PRESETS[target]
    out_local = SCRIPT_DIR / "out" / "mini_mf" / f"compact_optb_{target}"
    out_local.mkdir(parents=True, exist_ok=True)

    if stage in ("pe", "all"):
        if preset.get("existing_pe_dir") and stage == "all":
            print(f"=== [{target}] Stage 1: Skipping 4L PE GPU job (reusing verified {preset['existing_pe_dir']}) ===", flush=True)
        else:
            print(f"=== [{target}] Stage 1: 4L PatchEncoder (reuse if exists) ===", flush=True)
            r_pe = run_stage_pe.remote(preset=preset, pe_layers=4, pe_steps=pe_steps)
            (out_local / "pe_summary.json").write_text(json.dumps(r_pe, indent=2))
            print(f"[{target}] PE DONE:", json.dumps(r_pe, indent=2), flush=True)

    if stage in ("llm", "all"):
        print(f"=== [{target}] Stage 2: 28L All-Attn LLM Sequential FLAP-Ridge OBS (8960 -> {llm_inter}) + {llm_steps}-step Frozen-Attn MLP Healing ===", flush=True)
        r_llm = run_stage_llm.remote(preset=preset, llm_inter=llm_inter, llm_steps=llm_steps)
        (out_local / "llm_summary.json").write_text(json.dumps(r_llm, indent=2))
        print(f"[{target}] LLM DONE:", json.dumps(r_llm, indent=2), flush=True)

    if stage in ("dit", "dit_eval", "all"):
        print(f"=== [{target}] Stage 3: {dit_layers}L ffn={dit_ffn} Pure dt=0 CFG0 DiT ({dit_steps} steps, lr={lr_dit}) + Lossless {preset['lang'].upper()} Prune ===", flush=True)
        r_dit = run_stage_dit_and_prune.remote(
            preset=preset, llm_inter=llm_inter, dit_layers=dit_layers, dit_ffn=dit_ffn,
            dit_steps=dit_steps, lr_dit=lr_dit, vocos_v3_dir=vocos_v3_dir,
        )
        (out_local / "dit_summary.json").write_text(json.dumps(r_dit, indent=2))
        print(f"[{target}] DIT + PRUNE DONE:", json.dumps(r_dit, indent=2), flush=True)

    if stage in ("eval", "dit_eval", "all"):
        print(f"=== [{target}] Stage 4: Full Listening Eval + 4-Core CPU INT8 Bench ===", flush=True)
        r_ev = run_stage_eval.remote(
            preset=preset, llm_inter=llm_inter, dit_layers=dit_layers, dit_ffn=dit_ffn, vocos_v3_dir=vocos_v3_dir,
        )
        (out_local / "eval_report.json").write_text(json.dumps(r_ev, indent=2, ensure_ascii=False))
        print(f"[{target}] EVAL DONE:", json.dumps({k: v["_avg"] for k, v in r_ev["systems"].items()}, indent=2), flush=True)

        r_cpu = run_stage_cpu_bench.remote(
            preset=preset, llm_inter=llm_inter, dit_layers=dit_layers, dit_ffn=dit_ffn, vocos_v3_dir=vocos_v3_dir,
        )
        (out_local / "cpu_bench.json").write_text(json.dumps(r_cpu, indent=2))
        print(f"[{target}] CPU BENCH DONE:", json.dumps(r_cpu, indent=2), flush=True)
