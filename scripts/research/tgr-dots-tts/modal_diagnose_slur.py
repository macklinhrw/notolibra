"""Forensic ASR diagnostic for word slurring/mispronunciation across checkpoints & engines.

Checks:
  1. Training dataset (/vol/dataset/train_meta.jsonl) WER distribution & worst mismatches.
  2. Granite-5.0-TurboCTC word-level audit on:
     - evals: baseline_soar, tgr_soar_v1_500, 750, 1000, 1250, 2000 (all static_anchor, stock runtime)
     - rendered chapters: infinite_bloodcore_ch01 & reverend_insanity_ch01
       comparing ckpt1250 (stock DotsTtsRuntime) vs ckpt2000 (FastDotsTtsEngine compat).
"""

from __future__ import annotations

import difflib
import json
import re
import time
from collections import Counter
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("tgr-dots-diag")
vol = modal.Volume.from_name("tts-tgr", create_if_missing=True)
VOL_ROOT = Path("/vol")

# Reuse exact cached curate_image layers (Granite 5.0 TurboCTC!)
diag_image = (
    modal.Image.debian_slim(python_version="3.12")
    .apt_install("ffmpeg", "git", "libsndfile1")
    .pip_install(
        "torch>=2.8.0",
        "torchaudio>=2.8.0",
        "git+https://github.com/huggingface/transformers.git",
        "accelerate>=1.10.0",
        "huggingface-hub>=0.34.0",
        "safetensors",
        "soundfile",
        "numpy>=2.0",
        "scipy",
        "beautifulsoup4",
        "lxml",
        "inworld-voice-isolation",
        "pyloudnorm",
        "jiwer",
        "librosa",
        "soxr",
        "sentencepiece",
        "protobuf",
    )
    .add_local_file(
        str(SCRIPT_DIR / "epub_extract.py"),
        remote_path="/root/epub_extract.py",
    )
)


@app.function(
    image=diag_image,
    gpu=["L40S", "H100", "A100-80GB", "H200", "B200"],
    cpu=4,
    memory=24576,
    timeout=1200,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def run_diagnostics(
    chapters_spec: list[dict],
    extra_eval_tags: list[list[str]] | None = None,
    render_tags: list[str] | None = None,
) -> dict:
    import sys

    import jiwer
    import numpy as np
    import soundfile as sf
    import torch
    from scipy.signal import resample_poly
    from transformers import AutoModelForCTC, AutoProcessor

    sys.path.insert(0, "/root")
    from epub_extract import word_norm

    t0 = time.time()

    # 1. Audit training dataset WER distribution
    meta_path = VOL_ROOT / "dataset" / "train_meta.jsonl"
    train_recs = [json.loads(l) for l in meta_path.read_text(encoding="utf-8").splitlines() if l.strip()]
    wers = [float(r["granite_wer"]) for r in train_recs]
    n_tot = len(wers)
    wer_buckets = {
        "exact_0": sum(1 for w in wers if w == 0.0),
        "gt0_le2pct": sum(1 for w in wers if 0.0 < w <= 0.02),
        "gt2_le4pct": sum(1 for w in wers if 0.02 < w <= 0.04),
        "gt4_le6pct": sum(1 for w in wers if 0.04 < w <= 0.06),
        "gt6pct": sum(1 for w in wers if w > 0.06),
    }
    worst_train = sorted(train_recs, key=lambda r: -float(r["granite_wer"]))[:8]
    worst_examples = [
        {
            "fid": r["fid"],
            "wer": r["granite_wer"],
            "text": r["text"][:180],
            "granite_hyp": r["granite_hyp"][:180],
        }
        for r in worst_train
    ]

    # 2. Load Granite TurboCTC
    granite_id = "ibm-granite/granite-speech-5.0-470m-turboctc"
    proc = AutoProcessor.from_pretrained(granite_id)
    model = AutoModelForCTC.from_pretrained(granite_id, dtype=torch.bfloat16).to("cuda").eval()

    def transcribe_arrays(arrays_16k: list[np.ndarray], batch_size: int = 16) -> list[str]:
        out = []
        for i in range(0, len(arrays_16k), batch_size):
            batch = arrays_16k[i : i + batch_size]
            inputs = proc(batch, sampling_rate=16000, return_tensors="pt", padding=True, device="cuda")
            inputs = inputs.to("cuda", dtype=torch.bfloat16)
            with torch.inference_mode():
                gen_ids = model.generate(**inputs)
            out.extend(proc.batch_decode(gen_ids, skip_special_tokens=True))
        return out

    def transcribe_long_wav(wav_path: Path) -> str:
        wav, sr = sf.read(str(wav_path), dtype="float32")
        if wav.ndim > 1:
            wav = wav.mean(axis=1)
        w16 = resample_poly(wav, 1, 3).astype(np.float32) if sr == 48000 else wav
        # Split on quietest 40ms frames into ~20s windows
        fl = 640
        nf = len(w16) // fl
        frames = w16[: nf * fl].reshape(nf, fl)
        frms = np.sqrt(np.mean(frames**2, axis=1) + 1e-12)
        wins = []
        cur = 0
        while cur < nf:
            if nf - cur <= 650:
                wins.append(w16[cur * fl :])
                break
            lo, hi = cur + 400, min(cur + 650, nf)
            best = lo + int(np.argmin(frms[lo:hi]))
            wins.append(w16[cur * fl : best * fl])
            cur = best
        return " ".join(transcribe_arrays(wins, batch_size=16))

    def word_diffs(ref_text: str, hyp_text: str):
        rw = word_norm(ref_text)
        hw = word_norm(hyp_text)
        wer = float(jiwer.wer(" ".join(rw), " ".join(hw))) if rw else 0.0
        sm = difflib.SequenceMatcher(None, rw, hw, autojunk=False)
        mismatches = []
        for tag, i1, i2, j1, j2 in sm.get_opcodes():
            if tag != "equal":
                mismatches.append((tag, " ".join(rw[i1:i2]), " ".join(hw[j1:j2])))
        return round(wer, 4), len(mismatches), mismatches

    # 3. Audit all held-out 8-chunk eval WAVs against exact ground-truth passage text
    passages = json.loads((VOL_ROOT / "dataset" / "eval_passages.json").read_text(encoding="utf-8"))
    pkey = sorted(passages.keys())[0]
    ref_eval_text = " ".join(c["text"] for c in passages[pkey][:8])

    eval_tags = [
        ("baseline_soar", "static_anchor"),
        ("tgr_soar_v1_500", "static_anchor"),
        ("tgr_soar_v1_750", "static_anchor"),
        ("tgr_soar_v1_1000", "static_anchor"),
        ("tgr_soar_v1_1250", "static_anchor"),
        ("tgr_soar_v1_2000", "static_anchor"),
        ("tgr_soar_v1_2000", "hybrid_rolling"),
        ("tgr_soar_v1_2000", "no_prompt"),
    ]
    if extra_eval_tags:
        for pair in extra_eval_tags:
            t_pair = (pair[0], pair[1])
            if t_pair not in eval_tags:
                eval_tags.append(t_pair)
    eval_audit = []
    for tag, mode in eval_tags:
        wp = VOL_ROOT / "evals" / tag / f"{tag}_{mode}.wav"
        if not wp.is_file():
            continue
        hyp = transcribe_long_wav(wp)
        wer, n_err, diffs = word_diffs(ref_eval_text, hyp)
        eval_audit.append({"tag": tag, "mode": mode, "wer": wer, "n_edits": n_err, "sample_diffs": diffs[:12]})

    # 4. Audit per-chunk WER on rendered book chapters
    tags_to_audit = render_tags if render_tags else ["ckpt1250", "ckpt2000"]
    chapter_audit = []
    for ch in chapters_spec:
        bk = ch["book_key"]
        chunks = ch["chunks"]
        for tag in tags_to_audit:
            cdir = VOL_ROOT / "renders" / tag / "chunks" / bk
            if not cdir.is_dir():
                continue
            arrays = []
            valid_cis = []
            for ci in range(len(chunks)):
                p = cdir / f"{ci:04d}.wav"
                if not p.is_file():
                    continue
                w, sr = sf.read(str(p), dtype="float32")
                arrays.append(resample_poly(w, 1, 3).astype(np.float32) if sr == 48000 else w)
                valid_cis.append(ci)
            hyps = transcribe_arrays(arrays, batch_size=16)
            chunk_wers = []
            bad_chunks = []
            for ci, hyp in zip(valid_cis, hyps):
                w_val, n_ed, diffs = word_diffs(chunks[ci], hyp)
                chunk_wers.append(w_val)
                if w_val >= 0.08:
                    bad_chunks.append({"ci": ci, "wer": w_val, "diffs": diffs[:6], "ref": chunks[ci][:140]})
            bad_chunks.sort(key=lambda x: -x["wer"])
            chapter_audit.append(
                {
                    "book_key": bk,
                    "tag": tag,
                    "n_chunks": len(valid_cis),
                    "mean_wer": round(float(np.mean(chunk_wers)), 4),
                    "median_wer": round(float(np.median(chunk_wers)), 4),
                    "chunks_ge_8pct_wer": len(bad_chunks),
                    "worst_chunks": bad_chunks[:6],
                }
            )

    return {
        "train_n": n_tot,
        "train_wer_buckets": wer_buckets,
        "train_worst_examples": worst_examples,
        "eval_audit": eval_audit,
        "chapter_audit": chapter_audit,
        "elapsed_s": round(time.time() - t0, 1),
    }


@app.local_entrypoint()
def main(
    chapters_json: str = str(SCRIPT_DIR / "out" / "chapters_to_render.json"),
    render_tags: str = "ckpt1250,ckpt2000",
    extra_eval_tag: str = "",
    out_name: str = "slur_diagnostics.json",
):
    chapters = json.loads(Path(chapters_json).read_text(encoding="utf-8"))
    r_tags = [t.strip() for t in render_tags.split(",") if t.strip()]
    e_tags = []
    if extra_eval_tag.strip():
        for mode in ("static_anchor", "hybrid_rolling", "no_prompt"):
            e_tags.append([extra_eval_tag.strip(), mode])
    res = run_diagnostics.remote(chapters, extra_eval_tags=e_tags or None, render_tags=r_tags)
    out = SCRIPT_DIR / "out" / out_name
    out.write_text(json.dumps(res, indent=2, ensure_ascii=False), encoding="utf-8")
    print("\n=== TRAIN DATA WER BUCKETS ===", res["train_wer_buckets"])
    print("\n=== HELD-OUT 8-CHUNK EVAL WER ===")
    for e in res["eval_audit"]:
        print(f"  {e['tag']:20s} | {e['mode']:14s} | WER={e['wer']*100:5.2f}% | edits={e['n_edits']:2d} | {e['sample_diffs'][:4]}")
    print(f"\n=== RENDERED CHAPTERS ({', '.join(r_tags)}) ===")
    for c in res["chapter_audit"]:
        print(f"  {c['book_key']:26s} | {c['tag']:10s} | mean_WER={c['mean_wer']*100:5.2f}% | med={c['median_wer']*100:4.2f}% | bad(>=8%)={c['chunks_ge_8pct_wer']}/{c['n_chunks']}")
        for bc in c["worst_chunks"][:3]:
            print(f"      ch#{bc['ci']:03d} WER={bc['wer']*100:4.1f}% diffs={bc['diffs'][:3]}")
