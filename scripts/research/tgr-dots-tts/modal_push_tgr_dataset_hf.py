"""Upload the curated Tim Gerard Reynolds (TGR) v2 48 kHz English audiobook TTS dataset
to Hugging Face as a private Audio Parquet dataset (`macklinrw/tgr-english-tts-v2`).

Includes:
  - Native HF Audio Parquet shards (`train`: 4,463 clips / 20.01h, `validation`: 44 clips / 0.22h, 48 kHz WAV)
  - Full metadata columns (book, chapter, Granite ASR hypothesis & WER, dialogue/quote flags,
    CAM++ similarity, F0 median/IQR, spectral centroid, loudness/edge stats)
  - Clean anchors (`anchors/`), character cluster metadata (`characters/`), and portable
    relative-path metadata JSONLs + curation reports (`metadata/`)
"""

from __future__ import annotations

import json
import os
import tempfile
import time
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("tgr-push-dataset-hf")
vol = modal.Volume.from_name("tts-tgr", create_if_missing=False)
VOL_ROOT = Path("/vol")

# Identical image spec to marine-dots-tts/modal_push_dataset_hf.py for instant layer cache hit
dataset_image = (
    modal.Image.debian_slim(python_version="3.12")
    .apt_install("libsndfile1")
    .run_commands(
        "pip install --upgrade pip",
        "pip install 'datasets>=3.0.0,<4.0.0' pyarrow soundfile numpy 'huggingface-hub>=0.34.0,<1.0' hf-transfer",
    )
    .env({"HF_HUB_ENABLE_HF_TRANSFER": "1"})
)


def _f32(val, default: float = 0.0) -> float:
    return default if val is None else float(val)


def _to_row(r: dict) -> dict:
    audio_path = str(r["audio"])
    return {
        "fid": str(r["fid"]),
        "audio": {"bytes": Path(audio_path).read_bytes(), "path": f"{r['fid']}.wav"},
        "text": str(r.get("text", "")).strip(),
        "book": str(r.get("book", "")),
        "chapter_idx": int(r.get("chapter_idx", 0)),
        "chapter_key": str(r.get("chapter_key", "")),
        "chapter_title": str(r.get("chapter_title", "")),
        "granite_hyp": str(r.get("granite_hyp", "")),
        "granite_wer": _f32(r.get("granite_wer")),
        "isolator_resid_db": _f32(r.get("isolator_resid_db"), float("nan")),
        "has_quote": bool(r.get("has_quote", False)),
        "quote_frac": _f32(r.get("quote_frac")),
        "start_s": _f32(r.get("start_s")),
        "end_s": _f32(r.get("end_s")),
        "duration_s": _f32(r.get("duration_s")),
        "cps": _f32(r.get("cps")),
        "rms_db": _f32(r.get("rms_db")),
        "peak": _f32(r.get("peak")),
        "lead_db": _f32(r.get("lead_db")),
        "trail_db": _f32(r.get("trail_db")),
        "campp_sim": _f32(r.get("campp_sim")),
        "f0_med_hz": _f32(r.get("f0_med_hz")),
        "f0_iqr_hz": _f32(r.get("f0_iqr_hz")),
        "spectral_cent_hz": _f32(r.get("spectral_cent_hz")),
    }


def _portable_meta(r: dict) -> dict:
    out = dict(r)
    out["audio"] = f"wavs/{r['fid']}.wav"
    return out


@app.function(
    image=dataset_image,
    cpu=8,
    memory=32768,
    timeout=3600,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def push_tgr_dataset_to_hf(
    repo_id: str = "macklinrw/tgr-english-tts-v2",
    private: bool = True,
) -> dict:
    from datasets import Audio, Dataset, DatasetDict, Features, Value
    from huggingface_hub import HfApi, hf_hub_download

    t0 = time.time()
    vol.reload()
    token = os.environ["HF_TOKEN"]
    api = HfApi(token=token)

    existing_ds = [d.id for d in api.list_datasets(author=repo_id.split("/")[0], token=token)]
    print(f"[TGR Dataset HF] Existing HF datasets under {repo_id.split('/')[0]}: {existing_ds}", flush=True)

    api.create_repo(repo_id=repo_id, repo_type="dataset", private=private, exist_ok=True)

    ds_v2 = VOL_ROOT / "dataset_v2"
    train_meta = [
        json.loads(l)
        for l in (ds_v2 / "train_meta.jsonl").read_text(encoding="utf-8").splitlines()
        if l.strip()
    ]
    val_meta = [
        json.loads(l)
        for l in (ds_v2 / "val_meta.jsonl").read_text(encoding="utf-8").splitlines()
        if l.strip()
    ]
    print(f"[TGR Dataset HF] Packing {len(train_meta):,} train + {len(val_meta):,} val 48 kHz clips ...", flush=True)

    features = Features(
        {
            "fid": Value("string"),
            "audio": Audio(sampling_rate=48000, decode=False),
            "text": Value("string"),
            "book": Value("string"),
            "chapter_idx": Value("int32"),
            "chapter_key": Value("string"),
            "chapter_title": Value("string"),
            "granite_hyp": Value("string"),
            "granite_wer": Value("float32"),
            "isolator_resid_db": Value("float32"),
            "has_quote": Value("bool"),
            "quote_frac": Value("float32"),
            "start_s": Value("float32"),
            "end_s": Value("float32"),
            "duration_s": Value("float32"),
            "cps": Value("float32"),
            "rms_db": Value("float32"),
            "peak": Value("float32"),
            "lead_db": Value("float32"),
            "trail_db": Value("float32"),
            "campp_sim": Value("float32"),
            "f0_med_hz": Value("float32"),
            "f0_iqr_hz": Value("float32"),
            "spectral_cent_hz": Value("float32"),
        }
    )

    def _gen(meta_list):
        for r in meta_list:
            yield _to_row(r)

    train_ds = Dataset.from_generator(_gen, gen_kwargs={"meta_list": train_meta}, features=features)
    val_ds = Dataset.from_generator(_gen, gen_kwargs={"meta_list": val_meta}, features=features)
    ds_dict = DatasetDict({"train": train_ds, "validation": val_ds})

    print(f"[TGR Dataset HF] Built DatasetDict in {time.time()-t0:.1f}s; pushing Audio Parquet shards to {repo_id} ...", flush=True)
    ds_dict.push_to_hub(
        repo_id,
        private=private,
        token=token,
        max_shard_size="500MB",
        embed_external_files=True,
    )
    print(f"[TGR Dataset HF] Parquet shards pushed ({time.time()-t0:.1f}s); uploading anchors & metadata ...", flush=True)

    extras = []
    anc_dir = VOL_ROOT / "dataset" / "anchors"
    if anc_dir.is_dir():
        api.upload_folder(
            folder_path=str(anc_dir),
            path_in_repo="anchors",
            repo_id=repo_id,
            repo_type="dataset",
        )
        extras.append("anchors/*")

    with tempfile.TemporaryDirectory(prefix="tgr_ds_meta_") as td:
        meta_dir = Path(td)
        with (meta_dir / "train_meta_v2.jsonl").open("w", encoding="utf-8") as f:
            for r in train_meta:
                f.write(json.dumps(_portable_meta(r), ensure_ascii=False) + "\n")
        with (meta_dir / "val_meta_v2.jsonl").open("w", encoding="utf-8") as f:
            for r in val_meta:
                f.write(json.dumps(_portable_meta(r), ensure_ascii=False) + "\n")
        for rp_src, rp_dst in (
            (ds_v2 / "filter_report.json", "filter_report_v2.json"),
            (VOL_ROOT / "dataset" / "filter_report.json", "filter_report_v1.json"),
            (VOL_ROOT / "dataset" / "eval_passages.json", "eval_passages.json"),
            (VOL_ROOT / "characters" / "clusters.json", "character_clusters.json"),
            (VOL_ROOT / "characters" / "clustered_quotes.jsonl", "character_clustered_quotes.jsonl"),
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
    n_narr = sum(1 for r in train_meta if not r.get("has_quote"))
    n_dial = sum(1 for r in train_meta if r.get("has_quote"))

    body_md = f"""# tgr-english-tts-v2

Curated **48 kHz** English audiobook narration & character-dialogue dataset of Tim Gerard Reynolds (`dataset_v2`, context-aware filter): **`{len(train_meta):,}` train clips ({train_hrs:.2f} hrs)** + **`{len(val_meta):,}` held-out chapter validation clips ({val_hrs:.2f} hrs)**.

## Curation Summary
- **Books:** `drumindor` (2,483 train clips / 10.96 hrs) + `tower_of_silence` (1,980 train clips / 9.05 hrs); held-out validation chapters `drumindor_ch21` and `tower_of_silence_ch24`.
- **ASR Verification:** IBM Granite ASR (`granite_wer <= 0.05`).
- **Context-Aware Speaker & F0 Filtering (`v2_context_aware`):**
  - Pure narration ({n_narr:,} train clips): CAM++ similarity `>= 0.80`, F0 `95–180 Hz`.
  - Character dialogue ({n_dial:,} train clips): CAM++ similarity `>= 0.60`, F0 `78–275 Hz` (preserving Tim's full male & female character voice range, including 214 high-pitch dialogue clips `>= 165 Hz`).
- **Loudness:** Normalized to `-20 LUFS` (peak limit `-1.5 dBFS`), 48 kHz 16-bit mono PCM WAV.

## Quick Usage

```python
from datasets import load_dataset

ds = load_dataset("macklinrw/tgr-english-tts-v2")
row = ds["train"][0]
print(row["fid"], row["book"], row["has_quote"], row["text"])
wav = row["audio"]["array"]        # 48 kHz float32
sr = row["audio"]["sampling_rate"] # 48000
```

### Export flat WAVs + `dots.tts` JSONL manifests
```python
from pathlib import Path
import json
from datasets import load_dataset

ds = load_dataset("macklinrw/tgr-english-tts-v2")
out = Path("tgr_dataset_v2")
(out / "wavs").mkdir(parents=True, exist_ok=True)

for split_name, jsonl_name in (("train", "train.jsonl"), ("validation", "val.jsonl")):
    with (out / jsonl_name).open("w", encoding="utf-8") as f:
        for row in ds[split_name].cast_column("audio", ds[split_name].features["audio"].__class__(decode=False)):
            wp = out / "wavs" / f"{{row['fid']}}.wav"
            wp.write_bytes(row["audio"]["bytes"])
            f.write(json.dumps({{"fid": row["fid"], "audio": str(wp.resolve()), "text": row["text"]}}, ensure_ascii=False) + "\\n")
```

## Included Extra Folders
- `anchors/` — `master_anchor.wav/.txt`, `anchor_01..04.wav`, `anchors.json`
- `metadata/` — portable JSONLs (`train_meta_v2.jsonl`, `val_meta_v2.jsonl`), `filter_report_v2.json`, `eval_passages.json`, and character-cluster metadata (`character_clusters.json`, `character_clustered_quotes.jsonl`)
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
        "existing_datasets_before": existing_ds,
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
def main(repo_id: str = "macklinrw/tgr-english-tts-v2", private: bool = True):
    res = push_tgr_dataset_to_hf.remote(repo_id=repo_id, private=private)
    out_p = SCRIPT_DIR / "out" / "hf_dataset_push_tgr_v2.json"
    out_p.parent.mkdir(parents=True, exist_ok=True)
    out_p.write_text(json.dumps(res, indent=2, ensure_ascii=False), encoding="utf-8")
    print(json.dumps(res, indent=2, ensure_ascii=False))
