"""Stage 1D: Audio+Text emotion & paralinguistic annotation of all 3,601 Marine clips
using Qwen/Qwen3-Omni-30B-A3B-Instruct (30B-A3B MoE, Thinker-only on H200/B200).

Classifies every clean clip by listening directly to the 48k->16k voice-isolated audio + Japanese
transcript + F0/speed cues into:
  - emotion: neutral | happy | excited | laughing | playful | calm | angry | sad | surprised
  - intensity: low | mid | high
  - paralinguistic: none | laugh | chuckle | sigh | gasp | whisper
  - style_caption: concise natural-language vocal delivery summary (saved in metadata)

Then builds /vol/dataset_emo/ ready for controllable emotion-tagged dots.tts-soar SFT:
  - train_single_tagged.jsonl    ([JA][emotion]text)
  - train_single_untagged.jsonl  ([JA]text — for exact 70/30 tag-dropout multi-source mixing)
  - train_pairs_cont.jsonl       ([JA]text_A\n[emotion_B]text_B — contiguous natural stream pairs)
  - train_pairs_cross_emo.jsonl  ([JA]neutral_text_A\n[emotion_B]text_B — teaches prompt-locked
                                  emotion switching matching DotsTtsRuntime's exact prompt format!)
  - val_tagged.jsonl / val_untagged.jsonl
  - Per-emotion anchors + local QA samples

Usage:
  modal run modal_annotate_emotions.py
"""

from __future__ import annotations

import json
import math
import os
import random
import re
import time
from collections import Counter
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
LOCAL_OUT_DIR = SCRIPT_DIR / "out" / "emotions"

app = modal.App("marine-dots-emotions-qwen3omni")
vol = modal.Volume.from_name("tts-marine", create_if_missing=False)
VOL_ROOT = Path("/vol")

# Fresh clean image with latest transformers (5.24+) for native Qwen3OmniMoeForConditionalGeneration
qwen3_omni_image = (
    modal.Image.debian_slim(python_version="3.12")
    .apt_install("ffmpeg", "git", "libsndfile1", "sox")
    .run_commands(
        "pip install --upgrade pip",
        "pip install torch==2.8.0 torchaudio==2.8.0",
        "pip install 'transformers>=5.0.0' accelerate qwen-omni-utils soundfile scipy numpy librosa",
    )
    .run_commands("pip install torchvision==0.23.0 pillow")
)

VALID_EMOTIONS = (
    "neutral",
    "happy",
    "excited",
    "laughing",
    "playful",
    "calm",
    "angry",
    "sad",
    "surprised",
)
VALID_PARALING = ("none", "laugh", "chuckle", "sigh", "gasp", "whisper")

SYSTEM_PROMPT = (
    "You are an expert Japanese speech prosody and emotion annotator building a controllable expressive TTS dataset "
    "for a Japanese VTuber. Judge primarily from the ACTUAL AUDIO (vocal timbre, pitch contour, energy, laughter, "
    "sighs, teasing cadence, tenderness, or frustration), using the transcript only as supporting context."
)

USER_PROMPT_TEMPLATE = """Listen carefully to this Japanese speech clip and classify the speaker's dominant vocal emotion/delivery into EXACTLY ONE of these 9 labels:
- neutral: ordinary relaxed chatting, matter-of-fact explanation or storytelling
- happy: warm, cheerful, upbeat, smiling voice
- excited: high-energy, hyped, enthusiastic, loud/fast exclamatory tone
- laughing: audibly giggling, chuckling, or laughing while speaking
- playful: teasing, smug, mischievous, cheeky, or dramatic comedic banter
- calm: noticeably soft, gentle, quiet, reflective, soothing audiobook-like tone
- angry: annoyed, frustrated, indignant, tsukkomi scolding, or playful yelling
- sad: wistful, tired, disappointed, sympathetic, gloomy, or vulnerable
- surprised: shocked, startled, incredulous, sudden disbelief

Also tag any audible paralinguistic cue (none|laugh|chuckle|sigh|gasp|whisper) and write a brief 5-12 word English style description of her delivery.

Transcript: {text}
Acoustic cues: median pitch {f0:.0f} Hz (speaker median 250 Hz), pitch spread {iqr:.0f} Hz, speed {cps:.1f} jp-chars/s.

Reply with ONLY valid single-line JSON, no markdown or extra text:
{{"emotion": "<label>", "intensity": "low|mid|high", "paralinguistic": "none|laugh|chuckle|sigh|gasp|whisper", "style_caption": "<short description>"}}"""


def _parse_annotation_json(raw: str) -> dict[str, str]:
    txt = raw.strip()
    m = re.search(r"\{[^{}]*\}", txt, re.S)
    if m:
        try:
            obj = json.loads(m.group(0))
            emo = str(obj.get("emotion", "")).strip().lower()
            inten = str(obj.get("intensity", "mid")).strip().lower()
            para = str(obj.get("paralinguistic", "none")).strip().lower()
            cap = str(obj.get("style_caption", "")).strip()[:120]
            if emo in VALID_EMOTIONS:
                if inten not in ("low", "mid", "high"):
                    inten = "mid"
                if para not in VALID_PARALING:
                    para = "none"
                return {
                    "emotion": emo,
                    "intensity": inten,
                    "paralinguistic": para,
                    "style_caption": cap,
                }
        except Exception:
            pass
    low = txt.lower()
    emo_fb = "neutral"
    for emo in VALID_EMOTIONS:
        if re.search(rf"\b{emo}\b", low):
            emo_fb = emo
            break
    return {"emotion": emo_fb, "intensity": "mid", "paralinguistic": "none", "style_caption": ""}


@app.cls(
    image=qwen3_omni_image,
    gpu=["H200", "B200"],
    cpu=4,
    memory=65536,
    timeout=3600,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
    max_containers=4,
)
class Qwen3OmniEmotionAnnotator:
    @modal.enter()
    def load_model(self):
        import torch
        from transformers import Qwen3OmniMoeForConditionalGeneration, Qwen3OmniMoeProcessor

        t0 = time.time()
        model_id = "Qwen/Qwen3-Omni-30B-A3B-Instruct"
        print(f"Loading {model_id} (Thinker-only, bf16) ...", flush=True)
        self.processor = Qwen3OmniMoeProcessor.from_pretrained(model_id)
        self.processor.tokenizer.padding_side = "left"
        self.model = Qwen3OmniMoeForConditionalGeneration.from_pretrained(
            model_id,
            dtype=torch.bfloat16,
            device_map="cuda:0",
        )
        self.model.disable_talker()
        self.model.eval()
        torch.cuda.empty_cache()
        print(f"Qwen3-Omni-30B-A3B-Instruct Thinker ready in {time.time() - t0:.1f}s", flush=True)

    @modal.method()
    def annotate_shard(self, shard_idx: int, records: list[dict], batch_size: int = 8) -> list[dict]:
        from concurrent.futures import ThreadPoolExecutor

        import numpy as np
        import soundfile as sf
        import torch
        from scipy.signal import resample_poly

        vol.reload()
        t0 = time.time()
        out_records: list[dict] = []

        def _load_16k(path: str):
            w, sr = sf.read(path, dtype="float32")
            if w.ndim > 1:
                w = w.mean(axis=1)
            if sr == 48000:
                w = resample_poly(w, 1, 3).astype(np.float32)
            elif sr != 16000:
                g = math.gcd(16000, sr)
                w = resample_poly(w, 16000 // g, sr // g).astype(np.float32)
            if len(w) > 16000 * 25:
                w = w[: 16000 * 25]
            return w

        for b0 in range(0, len(records), batch_size):
            batch = records[b0 : b0 + batch_size]
            with ThreadPoolExecutor(max_workers=4) as pool:
                audios_16k = list(pool.map(_load_16k, [r["audio"] for r in batch]))

            convs = []
            for r in batch:
                raw_text = r.get("raw_text") or r["text"].removeprefix("[JA]")
                prompt = USER_PROMPT_TEMPLATE.format(
                    text=raw_text,
                    f0=float(r.get("f0_med_hz", 250.0)),
                    iqr=float(r.get("f0_iqr_hz", 50.0)),
                    cps=float(r.get("cps", 6.0)),
                )
                convs.append(
                    [
                        {"role": "system", "content": [{"type": "text", "text": SYSTEM_PROMPT}]},
                        {
                            "role": "user",
                            "content": [
                                {"type": "audio", "audio": r["audio"]},
                                {"type": "text", "text": prompt},
                            ],
                        },
                    ]
                )

            texts = self.processor.apply_chat_template(convs, add_generation_prompt=True, tokenize=False)
            try:
                inputs = self.processor(
                    text=texts,
                    audio=audios_16k,
                    sampling_rate=16000,
                    return_tensors="pt",
                    padding=True,
                )
                inputs = {
                    k: (
                        v.to(self.model.device, dtype=torch.bfloat16)
                        if torch.is_floating_point(v)
                        else v.to(self.model.device)
                    )
                    for k, v in inputs.items()
                }
                prompt_len = inputs["input_ids"].shape[1]
                with torch.inference_mode():
                    gen_out = self.model.generate(
                        **inputs,
                        return_audio=False,
                        thinker_return_dict_in_generate=True,
                        thinker_max_new_tokens=96,
                        thinker_do_sample=False,
                    )
                text_ids = gen_out[0] if isinstance(gen_out, tuple) else gen_out
                seqs = text_ids.sequences if hasattr(text_ids, "sequences") else text_ids
                decoded = self.processor.batch_decode(
                    seqs[:, prompt_len:],
                    skip_special_tokens=True,
                    clean_up_tokenization_spaces=False,
                )
            except Exception as exc:
                print(f"[shard {shard_idx:02d}] batch {b0} fallback ({exc})", flush=True)
                decoded = []
                for conv_1, aud_1 in zip(convs, audios_16k):
                    try:
                        t1 = self.processor.apply_chat_template([conv_1], add_generation_prompt=True, tokenize=False)
                        inp1 = self.processor(
                            text=t1, audio=[aud_1], sampling_rate=16000, return_tensors="pt", padding=True
                        )
                        inp1 = {
                            k: (
                                v.to(self.model.device, dtype=torch.bfloat16)
                                if torch.is_floating_point(v)
                                else v.to(self.model.device)
                            )
                            for k, v in inp1.items()
                        }
                        pl = inp1["input_ids"].shape[1]
                        with torch.inference_mode():
                            g1 = self.model.generate(
                                **inp1,
                                return_audio=False,
                                thinker_return_dict_in_generate=True,
                                thinker_max_new_tokens=96,
                                thinker_do_sample=False,
                            )
                        t_ids = g1[0] if isinstance(g1, tuple) else g1
                        s1 = t_ids.sequences if hasattr(t_ids, "sequences") else t_ids
                        decoded.append(
                            self.processor.batch_decode(s1[:, pl:], skip_special_tokens=True)[0]
                        )
                    except Exception as exc2:
                        print(f"[shard {shard_idx:02d}] item fallback err: {exc2}", flush=True)
                        decoded.append('{"emotion": "neutral", "intensity": "mid", "paralinguistic": "none", "style_caption": ""}')

            for r, dec in zip(batch, decoded):
                parsed = _parse_annotation_json(dec)
                item = dict(r)
                item["emotion"] = parsed["emotion"]
                item["emotion_intensity"] = parsed["intensity"]
                item["paralinguistic"] = parsed["paralinguistic"]
                item["style_caption"] = parsed["style_caption"]
                item["emotion_raw"] = dec.strip()[:220]
                out_records.append(item)

            done = min(b0 + batch_size, len(records))
            if done % 64 == 0 or done == len(records):
                print(
                    f"[shard {shard_idx:02d}] annotated {done}/{len(records)} clips ({time.time()-t0:.1f}s) "
                    f"| last={out_records[-1]['emotion']}/{out_records[-1]['paralinguistic']}",
                    flush=True,
                )

        return out_records


@app.function(
    image=qwen3_omni_image,
    cpu=8,
    memory=16384,
    timeout=1800,
    volumes={str(VOL_ROOT): vol},
)
def assemble_emotion_dataset(
    train_annotated: list[dict],
    val_annotated: list[dict],
    num_cross_emo_pairs: int = 1200,
    seed: int = 42,
) -> dict:
    """Write /vol/dataset_emo/ manifests, cross-emotion prompt->target pairs, and per-emotion anchors."""
    from concurrent.futures import ThreadPoolExecutor

    import numpy as np
    import soundfile as sf

    vol.reload()
    t0 = time.time()
    rng = random.Random(seed)

    ds_emo = VOL_ROOT / "dataset_emo"
    ds_emo.mkdir(parents=True, exist_ok=True)
    pair_dir = ds_emo / "wavs_cross_emo"
    pair_dir.mkdir(parents=True, exist_ok=True)
    cont_dir = ds_emo / "wavs_pairs"
    cont_dir.mkdir(parents=True, exist_ok=True)
    anchor_dir = ds_emo / "anchors"
    anchor_dir.mkdir(parents=True, exist_ok=True)

    def _write_jsonl(path: Path, rows: list[dict]):
        with path.open("w", encoding="utf-8") as f:
            for r in rows:
                f.write(json.dumps(r, ensure_ascii=False) + "\n")

    _write_jsonl(ds_emo / "train_meta_emo.jsonl", train_annotated)
    _write_jsonl(ds_emo / "val_meta_emo.jsonl", val_annotated)

    train_tagged = []
    train_untagged = []
    for r in train_annotated:
        raw_t = (r.get("raw_text") or r["text"].removeprefix("[JA]")).strip()
        emo = r["emotion"]
        train_tagged.append({"fid": r["fid"], "audio": r["audio"], "text": f"[JA][{emo}]{raw_t}"})
        train_untagged.append({"fid": f"{r['fid']}_u", "audio": r["audio"], "text": f"[JA]{raw_t}"})

    val_tagged = []
    val_untagged = []
    for r in val_annotated:
        raw_t = (r.get("raw_text") or r["text"].removeprefix("[JA]")).strip()
        emo = r["emotion"]
        val_tagged.append({"fid": r["fid"], "audio": r["audio"], "text": f"[JA][{emo}]{raw_t}"})
        val_untagged.append({"fid": f"{r['fid']}_u", "audio": r["audio"], "text": f"[JA]{raw_t}"})

    _write_jsonl(ds_emo / "train_single_tagged.jsonl", train_tagged)
    _write_jsonl(ds_emo / "train_single_untagged.jsonl", train_untagged)
    _write_jsonl(ds_emo / "val_tagged.jsonl", val_tagged)
    _write_jsonl(ds_emo / "val_untagged.jsonl", val_untagged)

    # 1. Contiguous natural stream pairs formatted with runtime's exact \n separator
    by_st: dict[str, list[dict]] = {}
    for r in train_annotated:
        by_st.setdefault(r["stream_id"], []).append(r)

    cont_jobs = []
    for _, st_recs in sorted(by_st.items()):
        st_recs.sort(key=lambda x: x["start_s"])
        k = 0
        while k + 1 < len(st_recs):
            a, b = st_recs[k], st_recs[k + 1]
            gap_s = b["start_s"] - a["end_s"]
            tot_s = a["duration_s"] + b["duration_s"] + max(0.0, gap_s)
            if 0.0 <= gap_s <= 1.2 and tot_s <= 30.0:
                pfid = f"cont_{a['fid']}_{b['fid'].split('_')[-1]}"
                p_path = cont_dir / f"{pfid}.wav"
                ta = (a.get("raw_text") or a["text"].removeprefix("[JA]")).strip()
                tb = (b.get("raw_text") or b["text"].removeprefix("[JA]")).strip()
                txt = f"[JA]{ta}\n[{b['emotion']}]{tb}"
                cont_jobs.append((a["audio"], b["audio"], max(0.18, min(0.65, gap_s)), pfid, str(p_path), txt))
                k += 2
            else:
                k += 1

    # 2. Balanced cross-emotion prompt->target pairs: [JA]{neutral/calm A}\n[{emo_B}]{target B}
    neutral_prompts = [
        r
        for r in train_annotated
        if r["emotion"] in ("neutral", "calm")
        and 5.0 <= r["duration_s"] <= 11.5
        and r.get("campp_sim", 0.0) >= 0.80
    ]
    if len(neutral_prompts) < 30:
        neutral_prompts = [r for r in train_annotated if 5.0 <= r["duration_s"] <= 12.0]

    by_emo: dict[str, list[dict]] = {}
    for r in train_annotated:
        if r["duration_s"] <= 16.5:
            by_emo.setdefault(r["emotion"], []).append(r)

    non_empty_emos = [e for e in VALID_EMOTIONS if len(by_emo.get(e, [])) >= 5]
    cross_jobs = []
    used_pairs: set[tuple[str, str]] = set()
    per_emo_quota = max(40, num_cross_emo_pairs // max(1, len(non_empty_emos)))
    idx_c = 0
    for emo in non_empty_emos:
        pool_b = list(by_emo[emo])
        rng.shuffle(pool_b)
        made = 0
        tries = 0
        while made < per_emo_quota and tries < per_emo_quota * 6:
            tries += 1
            b = pool_b[tries % len(pool_b)]
            a = rng.choice(neutral_prompts)
            if a["fid"] == b["fid"]:
                continue
            if a["duration_s"] + b["duration_s"] + 0.30 > 28.0:
                continue
            key = (a["fid"], b["fid"])
            if key in used_pairs:
                continue
            used_pairs.add(key)
            pfid = f"xemo_{idx_c:04d}_{emo}"
            idx_c += 1
            p_path = pair_dir / f"{pfid}.wav"
            ta = (a.get("raw_text") or a["text"].removeprefix("[JA]")).strip()
            tb = (b.get("raw_text") or b["text"].removeprefix("[JA]")).strip()
            txt = f"[JA]{ta}\n[{emo}]{tb}"
            cross_jobs.append((a["audio"], b["audio"], 0.25, pfid, str(p_path), txt))
            made += 1

    def _concat_wav(job):
        pa, pb, pause_s, pfid, dst_p, txt = job
        wa, _ = sf.read(pa, dtype="float32")
        wb, _ = sf.read(pb, dtype="float32")
        sil = np.zeros(int(round(pause_s * 48000)), dtype="float32")
        comb = np.concatenate([wa, sil, wb])
        sf.write(dst_p, comb, 48000, subtype="PCM_16")
        return {"fid": pfid, "audio": dst_p, "text": txt, "duration_s": round(len(comb) / 48000.0, 3)}

    with ThreadPoolExecutor(max_workers=8) as pool:
        cont_recs = list(pool.map(_concat_wav, cont_jobs))
        cross_recs = list(pool.map(_concat_wav, cross_jobs))

    _write_jsonl(ds_emo / "train_pairs_cont.jsonl", [{k: r[k] for k in ("fid", "audio", "text")} for r in cont_recs])
    _write_jsonl(ds_emo / "train_pairs_cross_emo.jsonl", [{k: r[k] for k in ("fid", "audio", "text")} for r in cross_recs])

    orig_anc = VOL_ROOT / "dataset" / "anchors"
    if orig_anc.is_dir():
        for p in orig_anc.iterdir():
            if p.is_file():
                (anchor_dir / p.name).write_bytes(p.read_bytes())

    sample_wavs: dict[str, bytes] = {}
    sample_meta: dict[str, dict] = {}
    for emo in VALID_EMOTIONS:
        cands = [r for r in train_annotated if r["emotion"] == emo and 5.5 <= r["duration_s"] <= 13.0]
        if not cands:
            cands = [r for r in train_annotated if r["emotion"] == emo]
        if not cands:
            continue

        def _score(r):
            inten_bonus = 0.08 if (emo not in ("neutral", "calm") and r.get("emotion_intensity") == "high") else 0.0
            return r.get("campp_sim", 0.0) - r.get("reading_cer", 0.0) + inten_bonus

        best = max(cands, key=_score)
        raw_t = (best.get("raw_text") or best["text"].removeprefix("[JA]")).strip()
        wav_bytes = Path(best["audio"]).read_bytes()
        (anchor_dir / f"emo_{emo}.wav").write_bytes(wav_bytes)
        (anchor_dir / f"emo_{emo}.txt").write_text(raw_t, encoding="utf-8")
        sample_wavs[f"sample_{emo}.wav"] = wav_bytes
        sample_meta[emo] = {
            "fid": best["fid"],
            "duration_s": best["duration_s"],
            "campp_sim": best["campp_sim"],
            "f0_med_hz": best["f0_med_hz"],
            "f0_iqr_hz": best["f0_iqr_hz"],
            "intensity": best["emotion_intensity"],
            "paralinguistic": best.get("paralinguistic", "none"),
            "style_caption": best.get("style_caption", ""),
            "reading_cer": best["reading_cer"],
            "text": raw_t,
        }

    train_counts = Counter(r["emotion"] for r in train_annotated)
    val_counts = Counter(r["emotion"] for r in val_annotated)
    paraling_counts = Counter(r.get("paralinguistic", "none") for r in train_annotated)
    emo_hrs = {
        e: round(sum(r["duration_s"] for r in train_annotated if r["emotion"] == e) / 3600.0, 2)
        for e in VALID_EMOTIONS
    }
    emo_f0 = {
        e: round(float(np.median([r["f0_med_hz"] for r in train_annotated if r["emotion"] == e])), 1)
        if train_counts[e] > 0
        else 0.0
        for e in VALID_EMOTIONS
    }

    report = {
        "annotator": "Qwen/Qwen3-Omni-30B-A3B-Instruct",
        "train_total_clips": len(train_annotated),
        "val_total_clips": len(val_annotated),
        "train_emotion_counts": {e: train_counts[e] for e in VALID_EMOTIONS},
        "train_emotion_hrs": emo_hrs,
        "train_emotion_median_f0_hz": emo_f0,
        "train_paralinguistic_counts": dict(paraling_counts),
        "val_emotion_counts": {e: val_counts[e] for e in VALID_EMOTIONS},
        "contiguous_pairs": len(cont_recs),
        "contiguous_pairs_hrs": round(sum(r["duration_s"] for r in cont_recs) / 3600.0, 2),
        "cross_emotion_pairs": len(cross_recs),
        "cross_emotion_pairs_hrs": round(sum(r["duration_s"] for r in cross_recs) / 3600.0, 2),
        "samples_per_emotion": sample_meta,
        "elapsed_s": round(time.time() - t0, 1),
    }
    (ds_emo / "emotion_report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
    vol.commit()
    print("\n================ MARINE EMOTION DATASET REPORT (Qwen3-Omni-30B) ================", flush=True)
    print(json.dumps(report, indent=2, ensure_ascii=False), flush=True)
    return {"report": report, "sample_wavs": sample_wavs}


@app.function(image=qwen3_omni_image, volumes={str(VOL_ROOT): vol}, timeout=300)
def load_stage1c_meta() -> tuple[list[dict], list[dict]]:
    vol.reload()
    ds = VOL_ROOT / "dataset"
    train = [json.loads(l) for l in (ds / "train_meta.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
    val = [json.loads(l) for l in (ds / "val_meta.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
    return train, val


def _apply_rebalance(records: list[dict]) -> list[dict]:
    """Option A clean 9-tag rebalance using Qwen3-Omni's saved paralinguistic, intensity, and F0."""
    out = []
    for r in records:
        item = dict(r)
        emo = item.get("raw_emotion") or item.get("emotion", "neutral")
        item["raw_emotion"] = emo
        inten = item.get("emotion_intensity", "mid")
        para = item.get("paralinguistic", "none")
        f0 = float(item.get("f0_med_hz", 250.0))

        # 1. Promote audible laughing/chuckling (in cheerful/playful/neutral) -> [laughing]
        if para in ("laugh", "chuckle") and emo in ("playful", "happy", "neutral", "excited"):
            eff = "laughing"
        # 2. Promote soft low-intensity / low-F0 neutral clips -> [calm]
        elif emo == "neutral" and (inten == "low" or f0 <= 232.0):
            eff = "calm"
        # 3. Promote high-intensity high-pitch cheerful/playful bursts -> [excited]
        elif emo in ("playful", "happy") and inten == "high" and f0 >= 275.0:
            eff = "excited"
        else:
            eff = emo
        item["emotion"] = eff
        out.append(item)
    return out


@app.function(image=qwen3_omni_image, volumes={str(VOL_ROOT): vol}, timeout=300)
def load_saved_emo_meta() -> tuple[list[dict], list[dict]]:
    vol.reload()
    ds = VOL_ROOT / "dataset_emo"
    train = [json.loads(l) for l in (ds / "train_meta_emo.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
    val = [json.loads(l) for l in (ds / "val_meta_emo.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
    return train, val


@app.local_entrypoint()
def main(num_shards: int = 12, batch_size: int = 8, rebalance_only: bool = False):
    t0 = time.time()
    if rebalance_only:
        train_ann, val_ann = load_saved_emo_meta.remote()
        train_ann = _apply_rebalance(train_ann)
        val_ann = _apply_rebalance(val_ann)
        print(f"Rebalancing {len(train_ann):,} train + {len(val_ann):,} val clips (Option A 9-tag) ...", flush=True)
        res = assemble_emotion_dataset.remote(train_ann, val_ann, num_cross_emo_pairs=1350)
    else:
        train_meta, val_meta = load_stage1c_meta.remote()
        all_recs = [(True, r) for r in train_meta] + [(False, r) for r in val_meta]
        print(f"Loaded {len(train_meta):,} train + {len(val_meta):,} val = {len(all_recs):,} clips for Qwen3-Omni-30B annotation", flush=True)

        shard_size = max(1, (len(all_recs) + num_shards - 1) // num_shards)
        shards = []
        for s_idx in range(0, len(all_recs), shard_size):
            chunk = all_recs[s_idx : s_idx + shard_size]
            shards.append((len(shards), [r for _, r in chunk], batch_size))

        annotator = Qwen3OmniEmotionAnnotator()
        print(f"Dispatching {len(shards)} shards to Qwen3-Omni-30B-A3B-Instruct (up to 4x H200/B200) ...", flush=True)
        annotated_shards = list(annotator.annotate_shard.starmap(shards))
        flat_annotated = [r for sh in annotated_shards for r in sh]
        assert len(flat_annotated) == len(all_recs)

        train_ann = _apply_rebalance([r for (is_tr, _), r in zip(all_recs, flat_annotated) if is_tr])
        val_ann = _apply_rebalance([r for (is_tr, _), r in zip(all_recs, flat_annotated) if not is_tr])

        print(f"Qwen3-Omni-30B annotation complete in {time.time()-t0:.1f}s; assembling /vol/dataset_emo/ ...", flush=True)
        res = assemble_emotion_dataset.remote(train_ann, val_ann, num_cross_emo_pairs=1350)

    LOCAL_OUT_DIR.mkdir(parents=True, exist_ok=True)
    (LOCAL_OUT_DIR / "emotion_report.json").write_text(
        json.dumps(res["report"], indent=2, ensure_ascii=False), encoding="utf-8"
    )
    for fname, data in res["sample_wavs"].items():
        (LOCAL_OUT_DIR / fname).write_bytes(data)
    print(f"Saved report + {len(res['sample_wavs'])} per-emotion QA clips to {LOCAL_OUT_DIR}", flush=True)
