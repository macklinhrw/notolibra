"""Upload the clean hiss-free, Qwen3-Omni-30B emotion-annotated Houshou Marine Japanese TTS dataset
to Hugging Face as a private Audio Parquet dataset (`macklinrw/marine-japanese-tts-v2`).

Includes:
  - Native HF Audio Parquet shards (`train`: 3,536 clips / 9.93h, `validation`: 65 clips / 0.21h, 48 kHz WAV)
  - Full metadata columns (transcripts, dual-ASR reading CER, Qwen3-Omni-30B emotion/intensity/paralinguistic/style_caption,
    CAM++ sim, F0 median/IQR, hiss audit stats)
  - Portable relative-path metadata JSONLs + curation reports under `metadata/`
  - Clean anchors (`anchors/`), emotion steering bank (`emo_bank/`), and speed bank (`speed_bank/`)
"""

from __future__ import annotations

import json
import os
import tempfile
import time
from collections import Counter
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("marine-push-dataset-hf")
vol = modal.Volume.from_name("tts-marine", create_if_missing=False)
VOL_ROOT = Path("/vol")

dataset_image = (
    modal.Image.debian_slim(python_version="3.12")
    .apt_install("libsndfile1")
    .run_commands(
        "pip install --upgrade pip",
        "pip install 'datasets>=3.0.0,<4.0.0' pyarrow soundfile numpy 'huggingface-hub>=0.34.0,<1.0' hf-transfer",
    )
    .env({"HF_HUB_ENABLE_HF_TRANSFER": "1"})
)

EMOTION_TAGS = ("calm", "happy", "excited", "laughing", "playful", "angry", "sad", "surprised")


def _clean_raw_text(r: dict) -> str:
    t = (r.get("raw_text") or r.get("text") or "").strip()
    if t.startswith("[JA]"):
        t = t[4:].strip()
    return t


def _to_row(r: dict) -> dict:
    raw_t = _clean_raw_text(r)
    emo = str(r.get("emotion", "neutral"))
    tagged = f"[JA]<{emo}>{raw_t}" if emo in EMOTION_TAGS else f"[JA]{raw_t}"
    hm = r.get("hiss_after") or {}
    audio_path = str(r["audio"])
    return {
        "fid": str(r["fid"]),
        "audio": {"bytes": Path(audio_path).read_bytes(), "path": f"{r['fid']}.wav"},
        "text": raw_t,
        "text_ja": f"[JA]{raw_t}",
        "text_ja_emo": tagged,
        "stream_id": str(r.get("stream_id", "")),
        "start_s": float(r.get("start_s", 0.0)),
        "end_s": float(r.get("end_s", 0.0)),
        "duration_s": float(r.get("duration_s", 0.0)),
        "emotion": emo,
        "raw_emotion": str(r.get("raw_emotion", emo)),
        "emotion_intensity": str(r.get("emotion_intensity", "mid")),
        "paralinguistic": str(r.get("paralinguistic", "none")),
        "style_caption": str(r.get("style_caption", "")),
        "reading_cer": float(r.get("reading_cer", 0.0)),
        "parakeet_text": str(r.get("parakeet_text", "")),
        "campp_sim": float(r.get("campp_sim", 0.0)),
        "f0_med_hz": float(r.get("f0_med_hz", 0.0)),
        "f0_iqr_hz": float(r.get("f0_iqr_hz", 0.0)),
        "spectral_cent_hz": float(r.get("spectral_cent_hz", 0.0)),
        "win_bgm_resid_db": float(r.get("win_bgm_resid_db", 0.0)),
        "hissy_pct": float(hm.get("hissy_pct", 0.0)),
        "hi4_18k_med_db": float(hm.get("hi4_18k_med_db", -120.0)),
    }


def _portable_meta(r: dict) -> dict:
    out = dict(r)
    out["audio"] = f"wavs/{r['fid']}.wav"
    out.pop("v1_audio", None)
    out.pop("src_audio", None)
    return out


@app.function(
    image=dataset_image,
    cpu=8,
    memory=32768,
    timeout=3600,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def push_marine_dataset_to_hf(
    repo_id: str = "macklinrw/marine-japanese-tts-v2",
    private: bool = True,
) -> dict:
    from datasets import Audio, Dataset, DatasetDict, Features, Value
    from huggingface_hub import HfApi, hf_hub_download

    t0 = time.time()
    vol.reload()
    token = os.environ["HF_TOKEN"]
    api = HfApi(token=token)
    api.create_repo(repo_id=repo_id, repo_type="dataset", private=private, exist_ok=True)

    ds_v2 = VOL_ROOT / "dataset_emo_v2"
    train_meta = [
        json.loads(l)
        for l in (ds_v2 / "train_meta_v2.jsonl").read_text(encoding="utf-8").splitlines()
        if l.strip()
    ]
    val_meta = [
        json.loads(l)
        for l in (ds_v2 / "val_meta_v2.jsonl").read_text(encoding="utf-8").splitlines()
        if l.strip()
    ]
    print(f"[Dataset HF] Packing {len(train_meta):,} train + {len(val_meta):,} validation 48 kHz clips ...", flush=True)

    features = Features(
        {
            "fid": Value("string"),
            "audio": Audio(sampling_rate=48000, decode=False),
            "text": Value("string"),
            "text_ja": Value("string"),
            "text_ja_emo": Value("string"),
            "stream_id": Value("string"),
            "start_s": Value("float32"),
            "end_s": Value("float32"),
            "duration_s": Value("float32"),
            "emotion": Value("string"),
            "raw_emotion": Value("string"),
            "emotion_intensity": Value("string"),
            "paralinguistic": Value("string"),
            "style_caption": Value("string"),
            "reading_cer": Value("float32"),
            "parakeet_text": Value("string"),
            "campp_sim": Value("float32"),
            "f0_med_hz": Value("float32"),
            "f0_iqr_hz": Value("float32"),
            "spectral_cent_hz": Value("float32"),
            "win_bgm_resid_db": Value("float32"),
            "hissy_pct": Value("float32"),
            "hi4_18k_med_db": Value("float32"),
        }
    )

    def _gen(meta_list):
        for r in meta_list:
            yield _to_row(r)

    train_ds = Dataset.from_generator(_gen, gen_kwargs={"meta_list": train_meta}, features=features)
    val_ds = Dataset.from_generator(_gen, gen_kwargs={"meta_list": val_meta}, features=features)
    ds_dict = DatasetDict({"train": train_ds, "validation": val_ds})

    print(f"[Dataset HF] Built DatasetDict in {time.time()-t0:.1f}s; pushing Audio Parquet shards to {repo_id} ...", flush=True)
    ds_dict.push_to_hub(
        repo_id,
        private=private,
        token=token,
        max_shard_size="500MB",
        embed_external_files=True,
    )
    print(f"[Dataset HF] Parquet shards pushed ({time.time()-t0:.1f}s); uploading anchors, emo_bank, speed_bank & metadata ...", flush=True)

    # Upload clean anchors, emotion bank, speed bank, and portable metadata JSONLs/reports
    extras = []
    for folder_name in ("anchors", "emo_bank", "speed_bank"):
        src_d = ds_v2 / folder_name
        if src_d.is_dir():
            api.upload_folder(
                folder_path=str(src_d),
                path_in_repo=folder_name,
                repo_id=repo_id,
                repo_type="dataset",
            )
            extras.append(f"{folder_name}/*")

    with tempfile.TemporaryDirectory(prefix="marine_ds_meta_") as td:
        meta_dir = Path(td)
        with (meta_dir / "train_meta_v2.jsonl").open("w", encoding="utf-8") as f:
            for r in train_meta:
                f.write(json.dumps(_portable_meta(r), ensure_ascii=False) + "\n")
        with (meta_dir / "val_meta_v2.jsonl").open("w", encoding="utf-8") as f:
            for r in val_meta:
                f.write(json.dumps(_portable_meta(r), ensure_ascii=False) + "\n")
        for rp_src, rp_dst in (
            (ds_v2 / "prep_v2_report.json", "prep_v2_report.json"),
            (VOL_ROOT / "dataset_emo" / "emotion_report.json", "emotion_report.json"),
            (VOL_ROOT / "dataset" / "filter_report.json", "stage1c_filter_report.json"),
        ):
            if rp_src.is_file():
                (meta_dir / rp_dst).write_bytes(rp_src.read_bytes())
        api.upload_folder(
            folder_path=str(meta_dir),
            path_in_repo="metadata",
            repo_id=repo_id,
            repo_type="dataset",
        )
        extras.append("metadata/*")

    # Preserve HF auto-generated YAML dataset_info frontmatter in README.md and append rich docs
    existing_yaml = ""
    try:
        readme_p = hf_hub_download(repo_id=repo_id, filename="README.md", repo_type="dataset", token=token)
        raw_readme = Path(readme_p).read_text(encoding="utf-8")
        if raw_readme.startswith("---"):
            end_idx = raw_readme.find("\n---", 3)
            if end_idx != -1:
                existing_yaml = raw_readme[: end_idx + 4].strip()
    except Exception as exc:
        print(f"[warn] Could not read auto-generated README.md YAML: {exc}", flush=True)

    train_hrs = sum(float(r["duration_s"]) for r in train_meta) / 3600.0
    val_hrs = sum(float(r["duration_s"]) for r in val_meta) / 3600.0
    emo_counts = Counter(r["emotion"] for r in train_meta)
    emo_lines = "\n".join(
        f"| `{e}` | {emo_counts[e]:,} | {sum(float(r['duration_s']) for r in train_meta if r['emotion']==e)/3600.0:.2f} h |"
        for e in ("playful", "happy", "laughing", "calm", "sad", "angry", "excited", "surprised", "neutral")
    )

    body_md = f"""# marine-japanese-tts-v2

Curated **48 kHz** Japanese speech dataset of Houshou Marine solo streams (`{len(train_meta):,}` train clips / **{train_hrs:.2f} hrs** + `{len(val_meta):,}` held-out stream validation clips / **{val_hrs:.2f} hrs**), cleaned for studio-quiet silences and annotated with emotions, intensity, paralinguistics, and delivery captions.

Companion model: [`macklinrw/dots-tts-marine-soar-v2`](https://huggingface.co/macklinrw/dots-tts-marine-soar-v2)

## Curation Pipeline
1. **Source audio:** 29 hand-vetted solo Japanese talking streams (54.54 hrs raw, 48 kHz Opus).
2. **48 kHz Vocal Isolation:** `inworld/voice-isolator` (verified over raw and `htdemucs`).
3. **Dual-ASR Verification & Forced Alignment:** `Qwen/Qwen3-ASR-1.7B` + `Qwen/Qwen3-ForcedAligner-0.6B` (silence-trough segmentation), cross-verified with `nvidia/parakeet-tdt_ctc-0.6b-ja` via `fugashi`/`unidic-lite` phonetic hiragana reading CER (`<= 0.08`, mean `~3.4%`).
4. **Speaker & Acoustic Filtering:** CAM++ centroid similarity `>= 0.72`, female F0 band `140–360 Hz`, BGM residual `<= -10 dB`, `-20 LUFS` loudness normalization.
5. **Pause Hiss Removal (V2):** Speech-safe two-band pause downward expander + clean edge trimming (4–18 kHz pause floor `-89.1 dB` -> **`-120.3 dB`** median, `-65.2 dB` -> **`-75.0 dB`** p90; speech frames preserved at ~`-140 dB` error).
6. **Emotion & Paralinguistic Annotation:** `Qwen/Qwen3-Omni-30B-A3B-Instruct` (Thinker bf16) across all `{len(train_meta) + len(val_meta):,}` clips.

## Emotion Breakdown (`train`)
| Emotion | Clips | Duration |
|---|---:|---:|
{emo_lines}

## Quick Usage

```python
from datasets import load_dataset

ds = load_dataset("macklinrw/marine-japanese-tts-v2")
sample = ds["train"][0]
print(sample["fid"], sample["emotion"], sample["text"])
wav = sample["audio"]["array"]        # 48 kHz float32
sr = sample["audio"]["sampling_rate"] # 48000
```

### Export flat WAVs + `dots.tts` JSONL manifests
```python
from pathlib import Path
import json
from datasets import load_dataset

ds = load_dataset("macklinrw/marine-japanese-tts-v2")
out = Path("marine_dataset")
(out / "wavs").mkdir(parents=True, exist_ok=True)

for split_name, jsonl_name in (("train", "train.jsonl"), ("validation", "val.jsonl")):
    with (out / jsonl_name).open("w", encoding="utf-8") as f:
        for row in ds[split_name].cast_column("audio", ds[split_name].features["audio"].__class__(decode=False)):
            wp = out / "wavs" / f"{{row['fid']}}.wav"
            wp.write_bytes(row["audio"]["bytes"])
            f.write(json.dumps({{"fid": row["fid"], "audio": str(wp.resolve()), "text": row["text_ja_emo"]}}, ensure_ascii=False) + "\\n")
```

## Included Extra Folders
- `anchors/` — hiss-free `master_anchor.wav/.txt` and per-emotion anchors
- `emo_bank/` — CAM++ emotion centroids (`centroids.npz`) and pure emotion anchors (`pure_*.wav/.txt`)
- `speed_bank/` — slow/very-slow/fast anchors and CAM++ speed direction vector (`speed_vectors.npz`)
- `metadata/` — portable JSONLs (`train_meta_v2.jsonl`, `val_meta_v2.jsonl`) and curation/audit reports
"""

    final_readme = f"{existing_yaml}\n\n{body_md}" if existing_yaml else body_md
    api.upload_file(
        path_or_fileobj=final_readme.encode("utf-8"),
        path_in_repo="README.md",
        repo_id=repo_id,
        repo_type="dataset",
    )
    extras.append("README.md")

    repo_files = sorted(api.list_repo_files(repo_id=repo_id, repo_type="dataset"))
    return {
        "url": f"https://huggingface.co/datasets/{repo_id}",
        "private": private,
        "train_clips": len(train_meta),
        "train_hrs": round(train_hrs, 2),
        "val_clips": len(val_meta),
        "val_hrs": round(val_hrs, 2),
        "extras": extras,
        "num_repo_files": len(repo_files),
        "repo_files": repo_files,
        "elapsed_s": round(time.time() - t0, 1),
    }


@app.local_entrypoint()
def main(repo_id: str = "macklinrw/marine-japanese-tts-v2", private: bool = True):
    res = push_marine_dataset_to_hf.remote(repo_id=repo_id, private=private)
    out_p = SCRIPT_DIR / "out" / "v2" / "hf_dataset_push_v2.json"
    out_p.parent.mkdir(parents=True, exist_ok=True)
    out_p.write_text(json.dumps(res, indent=2, ensure_ascii=False), encoding="utf-8")
    print(json.dumps(res, indent=2, ensure_ascii=False))
