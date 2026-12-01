"""Upload the clean, book-aligned, cast-bleed-filtered 武文 (Wu Wen) Lord of the Mysteries
Chinese audiobook TTS dataset to Hugging Face as a private Audio Parquet dataset
(`macklinrw/lotm-wuwen-chinese-tts`).

Includes:
  - Native HF Audio Parquet shards (`train`: 2,028 clips / 4.85h, `validation`: 110 clips / 0.27h, 48 kHz WAV)
  - Full metadata columns (author-snapped & ASR transcripts, char/pinyin CER, in_quote_ratio,
    whole-clip & 2.5s sliding-window CAM++ sim, F0 median/IQR, articulation rate, BGM & hiss audit stats)
  - Portable relative-path metadata JSONLs + curation reports under `metadata/`
  - Studio-clean anchors (`anchors/`) and speed bank (`speed_bank/`)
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
app = modal.App("lotm-push-dataset-hf")
vol = modal.Volume.from_name("tts-lotm", create_if_missing=False)
VOL_ROOT = Path("/vol")

# Exact same image spec as marine-dots-tts/modal_push_dataset_hf.py -> instant Modal cache hit!
dataset_image = (
    modal.Image.debian_slim(python_version="3.12")
    .apt_install("libsndfile1")
    .run_commands(
        "pip install --upgrade pip",
        "pip install 'datasets>=3.0.0,<4.0.0' pyarrow soundfile numpy 'huggingface-hub>=0.34.0,<1.0' hf-transfer",
    )
    .env({"HF_HUB_ENABLE_HF_TRANSFER": "1"})
)


def _clean_raw_text(r: dict) -> str:
    t = (r.get("text") or "").strip()
    if t.startswith("[ZH]"):
        t = t[4:].strip()
    return t


def _to_row(r: dict) -> dict:
    raw_t = _clean_raw_text(r)
    hm = r.get("hiss") or {}
    audio_path = str(r["audio"])
    return {
        "fid": str(r["fid"]),
        "audio": {"bytes": Path(audio_path).read_bytes(), "path": f"{r['fid']}.wav"},
        "text": raw_t,
        "text_zh": f"[ZH]{raw_t}",
        "asr_text": str(r.get("asr_text", "")),
        "book_text": str(r.get("book_text", "")),
        "used_book_text": bool(r.get("used_book_text", False)),
        "video_id": str(r.get("video_id", "")),
        "ep_range": str(r.get("ep_range", "")),
        "start_s": float(r.get("start_s", 0.0)),
        "end_s": float(r.get("end_s", 0.0)),
        "duration_s": float(r.get("duration_s", 0.0)),
        "cps": float(r.get("cps", 0.0)),
        "art_cps": float(r.get("art_cps", 0.0)),
        "char_cer": float(r.get("char_cer", 0.0)),
        "pinyin_cer": float(r.get("pinyin_cer", 0.0)),
        "in_quote_ratio": float(r.get("in_quote_ratio", 0.0)),
        "book_norm_pos": int(r.get("book_norm_pos", 0)),
        "campp_sim": float(r.get("campp_sim", 0.0)),
        "min_win_campp_sim": float(r.get("min_win_campp_sim", 0.0)),
        "f0_med_hz": float(r.get("f0_med_hz", 0.0)),
        "f0_iqr_hz": float(r.get("f0_iqr_hz", 0.0)),
        "cut0_db": float(r.get("cut0_db", -100.0)),
        "cut1_db": float(r.get("cut1_db", -100.0)),
        "bgm_resid_db": float(r.get("bgm_resid_db", 0.0)),
        "hissy_pct": float(hm.get("hissy_pct", 0.0)),
        "hi4_18k_p90_db": float(hm.get("hi4_18k_p90_db", -120.0)),
        "pause_med_db": float(hm.get("pause_med_db", -120.0)),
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
def push_lotm_dataset_to_hf(
    repo_id: str = "macklinrw/lotm-wuwen-chinese-tts",
    private: bool = True,
    stage1b_report_json: str = "",
    readme_only: bool = False,
) -> dict:
    from datasets import Audio, Dataset, DatasetDict, Features, Value
    from huggingface_hub import HfApi, hf_hub_download

    t0 = time.time()
    vol.reload()
    token = os.environ["HF_TOKEN"]
    api = HfApi(token=token)
    api.create_repo(repo_id=repo_id, repo_type="dataset", private=private, exist_ok=True)

    ds_root = VOL_ROOT / "dataset"
    train_meta = [
        json.loads(l)
        for l in (ds_root / "train_meta.jsonl").read_text(encoding="utf-8").splitlines()
        if l.strip()
    ]
    val_meta = [
        json.loads(l)
        for l in (ds_root / "val_meta.jsonl").read_text(encoding="utf-8").splitlines()
        if l.strip()
    ]
    print(f"[Dataset HF] Packing {len(train_meta):,} train + {len(val_meta):,} validation 48 kHz clips ...", flush=True)

    extras = []
    if not readme_only:
        features = Features(
            {
                "fid": Value("string"),
                "audio": Audio(sampling_rate=48000, decode=False),
                "text": Value("string"),
                "text_zh": Value("string"),
                "asr_text": Value("string"),
                "book_text": Value("string"),
                "used_book_text": Value("bool"),
                "video_id": Value("string"),
                "ep_range": Value("string"),
                "start_s": Value("float32"),
                "end_s": Value("float32"),
                "duration_s": Value("float32"),
                "cps": Value("float32"),
                "art_cps": Value("float32"),
                "char_cer": Value("float32"),
                "pinyin_cer": Value("float32"),
                "in_quote_ratio": Value("float32"),
                "book_norm_pos": Value("int32"),
                "campp_sim": Value("float32"),
                "min_win_campp_sim": Value("float32"),
                "f0_med_hz": Value("float32"),
                "f0_iqr_hz": Value("float32"),
                "cut0_db": Value("float32"),
                "cut1_db": Value("float32"),
                "bgm_resid_db": Value("float32"),
                "hissy_pct": Value("float32"),
                "hi4_18k_p90_db": Value("float32"),
                "pause_med_db": Value("float32"),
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
        print(f"[Dataset HF] Parquet shards pushed ({time.time()-t0:.1f}s); uploading anchors, speed_bank & metadata ...", flush=True)

        for folder_name in ("anchors", "speed_bank"):
            src_d = ds_root / folder_name
            if src_d.is_dir():
                api.upload_folder(
                    folder_path=str(src_d),
                    path_in_repo=folder_name,
                    repo_id=repo_id,
                    repo_type="dataset",
                )
                extras.append(f"{folder_name}/*")

        with tempfile.TemporaryDirectory(prefix="lotm_ds_meta_") as td:
            meta_dir = Path(td)
            with (meta_dir / "train_meta.jsonl").open("w", encoding="utf-8") as f:
                for r in train_meta:
                    f.write(json.dumps(_portable_meta(r), ensure_ascii=False) + "\n")
            with (meta_dir / "val_meta.jsonl").open("w", encoding="utf-8") as f:
                for r in val_meta:
                    f.write(json.dumps(_portable_meta(r), ensure_ascii=False) + "\n")
            filter_rp = ds_root / "filter_report.json"
            if filter_rp.is_file():
                (meta_dir / "stage1c_filter_report.json").write_bytes(filter_rp.read_bytes())
            if stage1b_report_json:
                (meta_dir / "stage1b_curate_report.json").write_text(stage1b_report_json, encoding="utf-8")
            api.upload_folder(
                folder_path=str(meta_dir),
                path_in_repo="metadata",
                repo_id=repo_id,
                repo_type="dataset",
            )
            extras.append("metadata/*")

    # Preserve HF auto-generated YAML dataset_info frontmatter in README.md and append docs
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
    snapped_cnt = sum(1 for r in train_meta if r.get("used_book_text"))
    pure_nq_cnt = sum(1 for r in train_meta if float(r.get("in_quote_ratio", 0.0)) == 0.0)
    ep_counts = Counter(r.get("ep_range", r.get("video_id", "")) for r in train_meta)
    ep_order = sorted(
        ep_counts.keys(),
        key=lambda s: int(s.split()[1].split("-")[0]) if s.startswith("EP ") else 9999,
    )
    ep_lines = "\n".join(
        f"| `{ep}` | {ep_counts[ep]:,} | {sum(float(r['duration_s']) for r in train_meta if r.get('ep_range') == ep)/60.0:.1f} min |"
        for ep in ep_order
    )

    body_md = f"""# lotm-wuwen-chinese-tts

Curated **48 kHz** Mandarin Chinese audiobook narration dataset of **武文 (Wu Wen)** from the 8082Audio 《诡秘之主》 (*Lord of the Mysteries*) production (`{len(train_meta):,}` train clips / **{train_hrs:.2f} hrs** + `{len(val_meta):,}` held-out unseen episode validation clips from `EP 171–180` / **{val_hrs:.2f} hrs**).

Companion model: [`macklinrw/dots-tts-lotm-wuwen-soar`](https://huggingface.co/macklinrw/dots-tts-lotm-wuwen-soar)

## Curation Pipeline
1. **Source audio:** 25 videos (`EP 01–220`, 34.23 hrs raw, native 48 kHz Opus) from the 8082Audio 《诡秘之主》 multi-cast audio drama.
2. **48 kHz BGM & 3D SFX Removal:** `inworld/voice-isolator` at native 48 kHz + speech-safe two-band pause downward expander (`_clean_pause_hiss_v2`, master anchor pause floor `-98.6 dB`) + `-20 LUFS` loudness normalization (`-1.5 dBFS` peak cap).
3. **Book-Aligned Forced Alignment & Homophone Correction:** `Qwen/Qwen3-ASR-1.7B` + `Qwen/Qwen3-ForcedAligner-0.6B` sliced at quietest 20 ms silence troughs and verified via `pypinyin` (`pinyin_cer <= 0.04`, `char_cer <= 0.14`, edge-syllable lock) against the author's 318 raw Chinese chapters (`1.03M` chars). `{snapped_cnt:,}/{len(train_meta):,}` train clips (`{100.0*snapped_cnt/max(1,len(train_meta)):.1f}%`) snapped cleanly to the author's canonical characters & punctuation (eliminating proper-noun homophones while preserving ASR spoken Chinese on digits for exact `二/两` fidelity).
4. **Zero Cast-Bleed Speaker Purity:** Frozen CAM++ verification anchored strictly to 武文 (`whole_clip_sim >= 0.78`) **plus 2.5 s sliding-window purity (`min_win_campp_sim >= 0.68`)** rejecting `2,368` mixed-cast segments so zero Klein/Melissa/Dunn/Audrey dialogue bleeds into the narrator clips. Male baritone F0 band `[73.5, 153.5] Hz` (median `108.5 Hz`); `{pure_nq_cnt:,}/{len(train_meta):,}` clips (`{100.0*pure_nq_cnt/max(1,len(train_meta)):.1f}%`) are pure zero-quote narration.

## Episode Breakdown (`train`)
| Episodes | Clips | Duration |
|---|---:|---:|
{ep_lines}

*(Held-out `validation` split: `EP 171-180` / `LeJvCXi5DNg`, `{len(val_meta):,}` clips, `{val_hrs*60:.1f}` min.)*

## Quick Usage

```python
from datasets import load_dataset

ds = load_dataset("macklinrw/lotm-wuwen-chinese-tts")
sample = ds["train"][0]
print(sample["fid"], sample["ep_range"], sample["text"])
wav = sample["audio"]["array"]        # 48 kHz float32
sr = sample["audio"]["sampling_rate"] # 48000
```

### Export flat WAVs + `dots.tts` JSONL manifests
```python
from pathlib import Path
import json
from datasets import load_dataset

ds = load_dataset("macklinrw/lotm-wuwen-chinese-tts")
out = Path("lotm_wuwen_dataset")
(out / "wavs").mkdir(parents=True, exist_ok=True)

for split_name, jsonl_name in (("train", "train.jsonl"), ("validation", "val.jsonl")):
    with (out / jsonl_name).open("w", encoding="utf-8") as f:
        for row in ds[split_name].cast_column("audio", ds[split_name].features["audio"].__class__(decode=False)):
            wp = out / "wavs" / f"{{row['fid']}}.wav"
            wp.write_bytes(row["audio"]["bytes"])
            f.write(json.dumps({{"fid": row["fid"], "audio": str(wp.resolve()), "text": row["text_zh"]}}, ensure_ascii=False) + "\\n")
```

## Included Extra Folders
- `anchors/` — studio-clean `master_anchor.wav/.txt` + `anchor_01..04.wav/.txt` + `anchors.json`
- `speed_bank/` — `speed_{{very_slow,slow,fast}}.wav/.txt` + `speed_vectors.npz`
- `metadata/` — portable `train_meta.jsonl`, `val_meta.jsonl`, and Stage 1B / 1C curation reports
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
def main(repo_id: str = "macklinrw/lotm-wuwen-chinese-tts", private: bool = True, readme_only: bool = False):
    s1b_p = SCRIPT_DIR / "out" / "curate_stage1b_report.json"
    s1b_str = s1b_p.read_text(encoding="utf-8") if s1b_p.is_file() else ""
    res = push_lotm_dataset_to_hf.remote(
        repo_id=repo_id, private=private, stage1b_report_json=s1b_str, readme_only=readme_only
    )
    out_p = SCRIPT_DIR / "out" / "hf_dataset_push.json"
    out_p.parent.mkdir(parents=True, exist_ok=True)
    out_p.write_text(json.dumps(res, indent=2, ensure_ascii=False), encoding="utf-8")
    print(json.dumps(res, indent=2, ensure_ascii=False))
