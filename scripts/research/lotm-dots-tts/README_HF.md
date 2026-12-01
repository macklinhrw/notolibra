---
license: apache-2.0
language:
  - zh
tags:
  - tts
  - dots-tts
  - chinese
  - mandarin
  - audiobook
---

# dots-tts-lotm-wuwen-soar

48 kHz Mandarin Chinese audiobook narrator fine-tune of `dots-studio/dots.tts-soar` trained on **武文 (Wu Wen)**'s narration from the 8082Audio 《诡秘之主》 (*Lord of the Mysteries*) audiobook (`wuwen_soar_v1`, step `900`), packaged with studio-clean `anchors/`, `speed_bank/`, and `lotm_audiobook_tts.py`.

## Curation & Training Summary
- **Source audio:** 25 videos from the 8082Audio 《诡秘之主》 playlist (`EP 01–220`, `34.23 hrs` raw, native 48 kHz Opus) -> `inworld/voice-isolator` 48 kHz orchestral BGM & 3D SFX removal -> speech-safe two-band pause hiss cleaner (`_clean_pause_hiss_v2`, `-98.6 dB` pause floor) -> `Qwen/Qwen3-ASR-1.7B` + `Qwen/Qwen3-ForcedAligner-0.6B` aligned & pinyin-verified against the author's canonical Chinese novel text (`318` chapters, `1.03M` chars).
- **Zero cast bleed (multi-cast separation):** Frozen CAM++ speaker verification anchored strictly to 武文 (`whole_clip_sim >= 0.78`, plus **2.5s sliding-window purity `min_win_sim >= 0.68`** rejecting `2,368` mixed-cast segments so Klein/Melissa/Dunn/Audrey dialogue never bleeds in; male baritone F0 band `[73.5, 153.5] Hz`, median `108.5 Hz`).
- **Final training set:** **`2,028` pure 武文 single clips (`4.85 hrs`)** + **`417` contiguous `[ZH]A\nB` continuation pairs (`2.10 hrs`)** + **`110` held-out unseen validation clips (`EP 171–180`)**.
- **Fine-tuning (`wuwen_soar_v1`, step `900`):** 4× H100 bf16 DDP, 4-group differential LR (Acoustic/DiT `8.0e-6`, LLM `3.2e-6`, embed `8.0e-7`, EOS `2.0e-6`), `70/30` single/continuation mix, `p=0.50` neutral-Wu-Wen x-vector regularization (`cfg_droprate=0.15`, `xvec_drop_rate=0.30`). Val EOS loss dropped `>2×` (`0.0212 → 0.0095`), total val loss `0.6953 → 0.6642`.

## Verified Evaluation Metrics (Step `900` vs Stock `dots.tts-soar`)
- **10-chunk unseen Chinese audiobook passage:**
  - Adjacent CAM++ speaker lock: **`0.9088`** (min `0.8880`)
  - Anchor CAM++ similarity: **`0.9138`** (min `0.8865`)
  - Chunk-to-chunk F0 jump: **`5.2 Hz`** (down **61%** from stock SOAR's `13.2 Hz`)
  - Mean F0: **`116.6 ± 6.1 Hz`** (deep velvety baritone vs stock `122.5 ± 8.4 Hz`)
  - Articulation rate: **`6.21 chars/s`** (exact match to real 武文's `6.20 chars/s`)
  - Opening `t=0` noise floor: **`-111.1 dB`**
- **Pronunciation accuracy (`Qwen3-ASR-1.7B` back-transcription across all 10 unseen chunks + 7 stress tests including 10 hard Mandarin polyphones, numerals/dates, dialogue, documentary & unseen Xianxia):**
  - **Pinyin CER: `0.0000`** (`max = 0.0000` across all 17 clips!)
  - Char CER: **`0.0020`** (only ASR homophone spelling `庭根`/`三磅`)

## Usage (`DotsTtsRuntime` & `FastDotsTtsEngine`)

Always pass `language="ZH"` (handled automatically by `LotmNarratorTTS`).

```python
from dots_tts.runtime import DotsTtsRuntime
from lotm_audiobook_tts import LotmNarratorTTS
import soundfile as sf

runtime = DotsTtsRuntime.from_pretrained(
    "macklinrw/dots-tts-lotm-wuwen-soar",
    precision="bfloat16",
    optimize=False,
)
tts = LotmNarratorTTS(runtime)

# Single paragraph (automatically normalizes Chinese numerals, years, currency & 二/两)
res = tts.generate(
    "1349年6月28日夜晚，他花了2镑15苏勒买下一份旧报纸，上面记载着第7序列魔药的线索。"
)
sf.write("out.wav", res["audio"].float().cpu().squeeze().numpy(), res["sample_rate"])

# Full multi-paragraph chapter with rock-solid chunk-to-chunk voice lock
wav, sr = tts.generate_chapter(chapter_text, speed="normal", max_pause_s=0.65)
sf.write("chapter.wav", wav, sr)

# Tone-preserving speed control: "very_slow" (~0.76x), "slow" (~0.86x), "normal" (1.0x), "fast" (~1.22x), or float [0.60, 1.45]
res_slow = tts.generate("浓雾笼罩的廷根市正值深夜，煤气路灯在潮湿的石板路上投下昏黄而摇曳的光晕。", speed="slow")
```

For batched chapter synthesis via `FastDotsTtsEngine`, use `tts.generate_batch_fast(chunks, engine=engine, generate_batch_fast_fn=generate_batch_fast)`.
