#!/usr/bin/env python3
"""Real-time local telemetry server for the Tim Gerard Reynolds dots.tts pipeline.

Serves:
  GET /             -> dashboard.html
  GET /api/status   -> live JSON telemetry snapshot (Stage 1B, 1C, 2, 2B, 3, Modal GPUs, audio)
  GET /api/events   -> Server-Sent Events stream pushing snapshots every ~1.5s
  GET /audio/<id>   -> WAV audio streaming with HTTP Range support for smooth scrubbing

Zero third-party dependencies (Python 3.12 stdlib only).
"""

from __future__ import annotations

import argparse
import ast
import json
import os
import re
import subprocess
import threading
import time
import urllib.parse
from datetime import datetime, timezone
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

SCRIPT_DIR = Path(__file__).resolve().parent
OUT_DIR = SCRIPT_DIR / "out"
HTML_PATH = SCRIPT_DIR / "dashboard.html"

BRAIN_DIR = Path(
    "/Users/macklinrw/.t3/userdata/providers/antigravity/"
    "ac0a3dfd6dddb20962cecff6ee5fe65e19d3923be20e52c5ab52ff877f7e4c32/"
    "antigravity-acp/brain/6dc944e8-20af-4496-b336-7a74db97be27"
)
TASKS_LOG_DIR = BRAIN_DIR / ".system_generated" / "tasks"
SAMPLES_V2_DIR = BRAIN_DIR / "scratch" / "tgr-samples-v2"
SCRATCH_MANIFEST = BRAIN_DIR / "scratch" / "tgr-upload-stage" / "chapters_manifest.json"
LOCAL_MANIFEST = OUT_DIR / "chapters_manifest.json"

MODAL_BIN = "/Library/Frameworks/Python.framework/Versions/3.12/bin/modal"
if not Path(MODAL_BIN).is_file():
    MODAL_BIN = "modal"

GRANT_DEADLINE_ISO = "2026-11-30T23:59:59-08:00"
WORKSPACE_GPU_CAP = 10
TTS_GPU_BUDGET = 4

ANSI_RE = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]")
CHAPTER_DONE_RE = re.compile(r"\[([a-z0-9_]+)\]\s+DONE:\s+(\{.*\})")
MODAL_URL_RE = re.compile(r"https://modal\.com/apps/[A-Za-z0-9_-]+/[A-Za-z0-9_-]+/(ap-[A-Za-z0-9]+)")
EMBED_PROG_RE = re.compile(r"embedded\s+(\d+)/(\d+)\s+clips\s+\(([\d.]+)s\)")
LOADED_CLIPS_RE = re.compile(r"Loaded\s+([\d,]+)\s+Stage 1B clips\s+across\s+(\d+)\s+chapters")
CROSS_BOOK_RE = re.compile(r"CROSS-BOOK CAM\+\+ NARRATOR CENTROID SIMILARITY[^:]*:\s*([\d.]+)")
EVAL_LINE_RE = re.compile(r"\[([^|\]]+)\s*\|\s*([^\]]+)\]\s+(\{.*\})")
STEP_RE = re.compile(
    r"(?:(?:global_)?step\s*[=:/]\s*(\d+)(?:\s*/\s*(\d+))?|iteration\s+(\d+)(?:\s*/\s*(\d+))?)",
    re.IGNORECASE,
)
VAL_ITER_RE = re.compile(r"validation\s+at\s+iteration\s+(\d+)", re.IGNORECASE)
KV_FLOAT_RE = re.compile(
    r"(?:^|[\s|,])(total_loss|val_loss|eval_loss|ce_loss|fm_loss|eos_loss|loss|learning_rate|lr|grad_norm|steps_per_second)\s*[=:]\s*([-+]?\d+(?:\.\d+)?(?:[eE][-+]?\d+)?)",
    re.IGNORECASE,
)


def _clean_title(book: str, title: str, chapter_idx: int) -> str:
    if book == "tower_of_silence":
        m = re.search(r"-\s*\d+\s*-\s*(.+)$", title)
        if m:
            return m.group(1).strip()
    return title.strip() or f"Chapter {chapter_idx}"


def _load_manifest() -> list[dict[str, Any]]:
    for p in (LOCAL_MANIFEST, SCRATCH_MANIFEST):
        if p.is_file():
            raw = json.loads(p.read_text(encoding="utf-8"))
            out = []
            for item in raw:
                book = item["book"]
                idx = int(item["chapter_idx"])
                out.append(
                    {
                        "chapter_key": f"{book}_ch{idx:02d}",
                        "book": book,
                        "chapter_idx": idx,
                        "title": _clean_title(book, item.get("title", ""), idx),
                        "raw_dur_s": round(float(item.get("duration_s", 0.0)), 1),
                    }
                )
            return out
    return []


def _strip_ansi_and_cr(text: str) -> list[str]:
    text = ANSI_RE.sub("", text)
    lines = []
    for raw_line in text.splitlines():
        if "\r" in raw_line:
            parts = [p for p in raw_line.split("\r") if p.strip()]
            raw_line = parts[-1] if parts else ""
        cleaned = raw_line.rstrip()
        if cleaned:
            lines.append(cleaned)
    return lines


def _safe_eval_dict(s: str) -> dict[str, Any] | None:
    try:
        val = ast.literal_eval(s)
        if isinstance(val, dict):
            return val
    except Exception:
        pass
    try:
        val = json.loads(s)
        if isinstance(val, dict):
            return val
    except Exception:
        pass
    return None


class ModalClusterPoller:
    """Background thread polling Modal apps & containers every 12s without blocking HTTP."""

    def __init__(self, interval_s: float = 12.0) -> None:
        self.interval_s = interval_s
        self._lock = threading.Lock()
        self._state: dict[str, Any] = {
            "ok": False,
            "updated_at": None,
            "workspace": "mreevewi",
            "gpu_cap": WORKSPACE_GPU_CAP,
            "tts_budget": TTS_GPU_BUDGET,
            "tts_active": 0,
            "mtga_active": 0,
            "other_active": 0,
            "total_active": 0,
            "containers": [],
            "apps": [],
            "error": "Initializing Modal query...",
        }
        self._thread = threading.Thread(target=self._loop, daemon=True)
        self._thread.start()

    def _run_modal_json(self, args: list[str]) -> list[dict[str, Any]]:
        out = subprocess.check_output(
            [MODAL_BIN, *args, "--json"],
            stderr=subprocess.STDOUT,
            timeout=10,
            text=True,
        )
        # Modal CLI occasionally prints notices before JSON array
        idx = out.find("[")
        if idx >= 0:
            out = out[idx:]
        data = json.loads(out)
        return data if isinstance(data, list) else []

    def _poll_once(self) -> None:
        try:
            containers = self._run_modal_json(["container", "list"])
            apps = self._run_modal_json(["app", "list"])

            tts_active = 0
            mtga_active = 0
            other_active = 0
            clean_containers = []
            for c in containers:
                name = str(c.get("App Name") or "")
                app_id = str(c.get("App ID") or "")
                cid = str(c.get("Container ID") or "")
                started = str(c.get("Start Time") or "")
                if name.startswith("tgr-dots"):
                    group = "tts"
                    tts_active += 1
                elif "mtga" in name:
                    group = "mtga"
                    mtga_active += 1
                else:
                    group = "other"
                    other_active += 1
                clean_containers.append(
                    {
                        "id": cid,
                        "app_id": app_id,
                        "app_name": name,
                        "group": group,
                        "start_time": started,
                        "url": f"https://modal.com/apps/mreevewi/main/{app_id}" if app_id else None,
                    }
                )

            clean_apps = []
            for a in apps[:16]:
                desc = str(a.get("Description") or "")
                app_id = str(a.get("App ID") or "")
                state = str(a.get("State") or "")
                tasks = int(a.get("Tasks") or 0) if str(a.get("Tasks") or "0").isdigit() else 0
                if not (desc.startswith("tgr-dots") or state.startswith("ephemeral") or tasks > 0):
                    continue
                clean_apps.append(
                    {
                        "app_id": app_id,
                        "name": desc,
                        "state": state,
                        "tasks": tasks,
                        "created_at": a.get("Created at"),
                        "stopped_at": a.get("Stopped at"),
                        "url": f"https://modal.com/apps/mreevewi/main/{app_id}" if app_id else None,
                    }
                )

            snapshot = {
                "ok": True,
                "updated_at": datetime.now(timezone.utc).isoformat(),
                "workspace": "mreevewi",
                "gpu_cap": WORKSPACE_GPU_CAP,
                "tts_budget": TTS_GPU_BUDGET,
                "tts_active": tts_active,
                "mtga_active": mtga_active,
                "other_active": other_active,
                "total_active": tts_active + mtga_active + other_active,
                "containers": clean_containers,
                "apps": clean_apps[:10],
                "error": None,
            }
        except Exception as exc:
            with self._lock:
                prev = dict(self._state)
            prev["ok"] = False
            prev["error"] = str(exc)[:220]
            snapshot = prev

        with self._lock:
            self._state = snapshot

    def _loop(self) -> None:
        while True:
            self._poll_once()
            time.sleep(self.interval_s)

    def get(self) -> dict[str, Any]:
        with self._lock:
            return dict(self._state)


class AudioCatalog:
    """Maps safe opaque IDs to local WAV files for in-browser playback."""

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._paths: dict[str, Path] = {}

    def scan(self) -> list[dict[str, Any]]:
        entries: list[dict[str, Any]] = []
        new_map: dict[str, Path] = {}

        def add_wav(key: str, path: Path, label: str, group: str, note: str) -> None:
            if not path.is_file():
                return
            size_kb = round(path.stat().st_size / 1024.0, 1)
            new_map[key] = path
            entries.append(
                {
                    "id": key,
                    "label": label,
                    "group": group,
                    "note": note,
                    "size_kb": size_kb,
                    "url": f"/audio/{urllib.parse.quote(key)}",
                    "mtime": path.stat().st_mtime,
                }
            )

        # 1. Generated anchors & eval stitched audio under out/audio/
        audio_dir = OUT_DIR / "audio"
        if audio_dir.is_dir():
            for wav in sorted(audio_dir.rglob("*.wav"), key=lambda p: p.stat().st_mtime, reverse=True):
                rel = wav.relative_to(audio_dir).as_posix()
                stem = wav.stem
                if rel.startswith("chapters/"):
                    group = "Book chapter"
                    label = stem.replace("_", " ")
                    note = "Full rendered chapter (48 kHz, -20 LUFS)"
                elif rel.startswith("characters/"):
                    group = "Character bank"
                    label = stem.replace("_", " ")
                    note = "Deduplicated character archetype sample"
                elif "anchor" in stem.lower():
                    group = "Anchor"
                    label = "Master narrator anchor" if stem == "master_anchor" else stem.replace("_", " ").title()
                    note = "48 kHz pure-narration reference selected by CAM++ centroid"
                else:
                    group = "Eval synthesis"
                    label = stem.replace("_", " ")
                    note = "Stitched 8-chunk held-out audiobook consistency test"
                add_wav(f"out/{rel}", wav, label, group, note)

        # 2. Approved 2024 source benchmarks from user listening test
        curated_sources = [
            ("drumindor_01_early.wav", "Drumindor (2024), early chapter", "Selected training source, AAC 125 kbps"),
            ("drumindor_02_mid.wav", "Drumindor (2024), mid chapter", "Selected training source, AAC 125 kbps"),
            ("drumindor_03_late.wav", "Drumindor (2024), late chapter", "Selected training source, AAC 125 kbps"),
            ("saga_b4_tower_2024.wav", "Tower of Silence (2024)", "Selected training source, MP3 109 kbps"),
        ]
        if SAMPLES_V2_DIR.is_dir():
            for fname, label, note in curated_sources:
                p = SAMPLES_V2_DIR / fname
                add_wav(f"src/{fname}", p, label, "2024 source audio", note)

        with self._lock:
            self._paths = new_map
        return entries

    def resolve(self, key: str) -> Path | None:
        with self._lock:
            return self._paths.get(key)


MANIFEST_CHAPTERS = _load_manifest()
MODAL_POLLER = ModalClusterPoller(interval_s=12.0)
AUDIO_CATALOG = AudioCatalog()


def _discover_relevant_logs() -> list[Path]:
    logs: list[Path] = []
    if TASKS_LOG_DIR.is_dir():
        for p in sorted(TASKS_LOG_DIR.glob("task-*.log"), key=lambda x: x.stat().st_mtime):
            try:
                head = p.read_text(encoding="utf-8", errors="ignore")[:4000]
            except Exception:
                continue
            if any(
                tok in head
                for tok in (
                    "modal_curate.py",
                    "modal_dots.py",
                    "tgr-dots",
                    "ChapterCurator",
                    "train_dots_tts",
                    "FULL MODE: fanning out",
                )
            ):
                # Skip smoke-only logs when full run logs exist
                if "SMOKE MODE:" in head and "FULL MODE:" not in head:
                    continue
                logs.append(p)
    if OUT_DIR.is_dir():
        for p in sorted(OUT_DIR.glob("*.log"), key=lambda x: x.stat().st_mtime):
            logs.append(p)
    return logs


def _parse_training_points(lines: list[str], stage_tag: str) -> list[dict[str, Any]]:
    points: dict[int, dict[str, Any]] = {}
    for line in lines:
        vm = VAL_ITER_RE.search(line)
        if vm:
            step = int(vm.group(1))
            kvs = {k.lower(): float(v) for k, v in KV_FLOAT_RE.findall(line)}
            if "loss" in kvs or "fm_loss" in kvs:
                entry = points.setdefault(step, {"step": step, "stage": stage_tag})
                entry["val_loss"] = kvs.get("loss", kvs.get("fm_loss"))
                if "fm_loss" in kvs:
                    entry["val_fm_loss"] = kvs["fm_loss"]
            continue

        sm = STEP_RE.search(line)
        if not sm:
            continue
        step = int(sm.group(1) or sm.group(3))
        max_st = sm.group(2) or sm.group(4)
        kvs = {k.lower(): float(v) for k, v in KV_FLOAT_RE.findall(line)}
        if not kvs:
            continue
        entry = points.setdefault(step, {"step": step, "stage": stage_tag})
        if max_st:
            entry["max_steps"] = int(max_st)
        if "total_loss" in kvs:
            entry["loss"] = kvs["total_loss"]
        elif "loss" in kvs:
            entry["loss"] = kvs["loss"]
        for src_k, dst_k in (
            ("ce_loss", "ce_loss"),
            ("fm_loss", "fm_loss"),
            ("eos_loss", "eos_loss"),
            ("val_loss", "val_loss"),
            ("eval_loss", "val_loss"),
            ("lr", "lr"),
            ("learning_rate", "lr"),
            ("grad_norm", "grad_norm"),
            ("steps_per_second", "steps_per_second"),
        ):
            if src_k in kvs:
                entry[dst_k] = kvs[src_k]
    return [points[k] for k in sorted(points.keys())]


def build_status_snapshot() -> dict[str, Any]:
    now = datetime.now(timezone.utc)
    logs = _discover_relevant_logs()

    # Stage 1B state (87 chapters)
    chapter_done: dict[str, dict[str, Any]] = {}
    modal_urls: list[str] = []
    stage1c_live: dict[str, Any] = {
        "started": False,
        "loaded_clips": None,
        "loaded_chapters": None,
        "embedded_clips": 0,
        "embedded_elapsed_s": 0.0,
        "cross_book_cos_live": None,
    }
    eval_live: dict[str, dict[str, Any]] = {}
    soar_points: list[dict[str, Any]] = []
    mf_points: list[dict[str, Any]] = []
    log_tail: list[dict[str, str]] = []
    latest_log_mtime: float | None = None
    latest_log_name: str | None = None
    curation_started_at: float | None = None
    models_loaded_containers = 0

    for lp in logs:
        try:
            st = lp.stat()
            raw_text = lp.read_text(encoding="utf-8", errors="ignore")
        except Exception:
            continue

        lines = _strip_ansi_and_cr(raw_text)
        is_latest = latest_log_mtime is None or st.st_mtime >= latest_log_mtime
        if is_latest:
            latest_log_mtime = st.st_mtime
            latest_log_name = lp.name

        for m in MODAL_URL_RE.finditer(raw_text):
            u = m.group(0)
            if u not in modal_urls:
                modal_urls.append(u)

        is_mf_log = "meanflow" in lp.name.lower() or "train_dots_tts_meanflow.py" in raw_text
        is_soar_log = "soar" in lp.name.lower() or "train_dots_tts.py" in raw_text

        for line in lines:
            if "All 3 curation models loaded" in line:
                models_loaded_containers += 1
                if curation_started_at is None:
                    curation_started_at = st.st_ctime

            cm = CHAPTER_DONE_RE.search(line)
            if cm:
                d = _safe_eval_dict(cm.group(2))
                if d and "chapter_key" in d:
                    chapter_done[d["chapter_key"]] = d
                continue

            if (
                "Loading DotsTtsModel (for frozen CAM++" in line
                or "Created function filter_and_build_dataset" in line
            ):
                if "Created function filter_and_build_dataset" in line:
                    stage1c_live["embedded_clips"] = 0
                    stage1c_live["loaded_clips"] = None
                    stage1c_live["cross_book_cos_live"] = None
                stage1c_live["started"] = True
            if "Evaluating " in line and "sequential chunks" in line:
                eval_live.setdefault("_running", {"running_line": line})
            lm = LOADED_CLIPS_RE.search(line)
            if lm:
                stage1c_live["started"] = True
                stage1c_live["loaded_clips"] = int(lm.group(1).replace(",", ""))
                stage1c_live["loaded_chapters"] = int(lm.group(2))
            em = EMBED_PROG_RE.search(line)
            if em:
                stage1c_live["started"] = True
                stage1c_live["embedded_clips"] = int(em.group(1))
                stage1c_live["loaded_clips"] = int(em.group(2))
                stage1c_live["embedded_elapsed_s"] = float(em.group(3))
            cbm = CROSS_BOOK_RE.search(line)
            if cbm:
                stage1c_live["cross_book_cos_live"] = float(cbm.group(1))

            evm = EVAL_LINE_RE.search(line)
            if evm:
                tag = evm.group(1).strip()
                mode = evm.group(2).strip()
                d = _safe_eval_dict(evm.group(3))
                if d:
                    eval_live.setdefault(tag, {"tag": tag, "modes": {}})["modes"][mode] = d

        if is_mf_log:
            pts = _parse_training_points(lines, "meanflow")
            if pts:
                mf_points = pts
        elif is_soar_log:
            pts = _parse_training_points(lines, "soar")
            if pts:
                soar_points = pts

        if is_latest:
            # Keep last 90 informative lines (skip repetitive tqdm 0% loading bars)
            filtered = [
                ln
                for ln in lines
                if not ("Loading weights:" in ln and "0%|" in ln)
            ][-90:]
            log_tail = [{"source": lp.name, "text": ln} for ln in filtered]

    # Merge saved Stage 1B summary if present
    s1b_summary_path = OUT_DIR / "stage1b_full_summary.json"
    if s1b_summary_path.is_file():
        try:
            for item in json.loads(s1b_summary_path.read_text(encoding="utf-8")):
                if isinstance(item, dict) and "chapter_key" in item:
                    chapter_done[item["chapter_key"]] = item
        except Exception:
            pass

    # Merge saved Stage 1C report if present
    s1c_report_path = OUT_DIR / "stage1c_filter_report.json"
    stage1c_report: dict[str, Any] | None = None
    if s1c_report_path.is_file():
        try:
            stage1c_report = json.loads(s1c_report_path.read_text(encoding="utf-8"))
        except Exception:
            stage1c_report = None

    # Merge Character Voice Bank catalog if present
    char_report_path = OUT_DIR / "characters" / "clusters.json"
    characters_data: dict[str, Any] | None = None
    if char_report_path.is_file():
        try:
            characters_data = json.loads(char_report_path.read_text(encoding="utf-8"))
        except Exception:
            characters_data = None

    # Merge saved Stage 2B eval JSONs
    eval_running_msg = None
    if "_running" in eval_live:
        eval_running_msg = eval_live.pop("_running").get("running_line")
    evals: dict[str, dict[str, Any]] = dict(eval_live)
    if OUT_DIR.is_dir():
        for ep in sorted(OUT_DIR.glob("eval_*.json")):
            try:
                data = json.loads(ep.read_text(encoding="utf-8"))
                tag = data.get("tag") or ep.stem.replace("eval_", "", 1)
                evals[tag] = data
            except Exception:
                pass

    # Assemble complete 87-chapter list combining manifest + live progress
    chapters_out: list[dict[str, Any]] = []
    done_list: list[dict[str, Any]] = []
    for ch in MANIFEST_CHAPTERS:
        key = ch["chapter_key"]
        done = chapter_done.get(key)
        if done:
            rec = {
                **ch,
                "status": "done",
                "kept": int(done.get("kept", 0)),
                "candidates": int(done.get("candidates", 0)),
                "kept_dur_s": float(done.get("kept_dur_s", 0.0)),
                "retention_pct": float(done.get("retention_pct", 0.0)),
                "wer_median": float(done.get("wer_median", 0.0)),
                "resid_db_median": float(done.get("resid_db_median", 0.0)),
                "fa_errors": int(done.get("fa_errors", 0)),
                "rejected": done.get("rejected") or {},
                "elapsed_s": float(done.get("elapsed_s", 0.0)),
            }
            done_list.append(rec)
        else:
            rec = {
                **ch,
                "status": "queued",
                "kept": 0,
                "candidates": 0,
                "kept_dur_s": 0.0,
                "retention_pct": 0.0,
                "wer_median": None,
                "resid_db_median": None,
                "fa_errors": 0,
                "rejected": {},
                "elapsed_s": None,
            }
        chapters_out.append(rec)

    # Mark next up-to-N queued chapters as "active" when tgr-dots-curate is running
    modal_state = MODAL_POLLER.get()
    curate_active_slots = sum(
        1 for c in modal_state.get("containers", []) if c.get("app_name") == "tgr-dots-curate"
    )
    if curate_active_slots > 0 and len(done_list) < len(chapters_out):
        marked = 0
        for ch in chapters_out:
            if ch["status"] == "queued" and marked < curate_active_slots:
                ch["status"] = "running"
                marked += 1

    total_chapters = len(chapters_out) or 87
    done_chapters = len(done_list)
    total_raw_s = sum(c["raw_dur_s"] for c in chapters_out)
    done_raw_s = sum(c["raw_dur_s"] for c in done_list)
    kept_dur_s = sum(c["kept_dur_s"] for c in done_list)
    kept_clips = sum(c["kept"] for c in done_list)
    total_fa_errors = sum(c["fa_errors"] for c in done_list)
    wers = sorted(c["wer_median"] for c in done_list if c["wer_median"] is not None)
    resids = sorted(c["resid_db_median"] for c in done_list if c["resid_db_median"] is not None and c["resid_db_median"] < 0)
    elapsed_vals = [c["elapsed_s"] for c in done_list if c["elapsed_s"]]
    avg_ch_s = (sum(elapsed_vals) / len(elapsed_vals)) if elapsed_vals else 20.0
    parallelism = max(1, curate_active_slots or 4)
    remaining_chapters = max(0, total_chapters - done_chapters)
    eta_curate_s = round((remaining_chapters * avg_ch_s) / parallelism) if remaining_chapters > 0 else 0

    by_book: dict[str, dict[str, Any]] = {}
    for book_key, label in (("drumindor", "Drumindor"), ("tower_of_silence", "Tower of Silence")):
        b_all = [c for c in chapters_out if c["book"] == book_key]
        b_done = [c for c in b_all if c["status"] == "done"]
        b_raw_total_s = sum(c["raw_dur_s"] for c in b_all)
        b_raw_done_s = sum(c["raw_dur_s"] for c in b_done)
        b_kept_s = sum(c["kept_dur_s"] for c in b_done)
        b_resids = sorted(c["resid_db_median"] for c in b_done if c["resid_db_median"] is not None and c["resid_db_median"] < 0)
        b_wers = sorted(c["wer_median"] for c in b_done if c["wer_median"] is not None)
        by_book[book_key] = {
            "label": label,
            "done": len(b_done),
            "total": len(b_all),
            "raw_total_hrs": round(b_raw_total_s / 3600.0, 2),
            "raw_done_hrs": round(b_raw_done_s / 3600.0, 2),
            "kept_hrs": round(b_kept_s / 3600.0, 2),
            "clips": sum(c["kept"] for c in b_done),
            "retention_pct": round(100.0 * b_kept_s / b_raw_done_s, 1) if b_raw_done_s > 0 else None,
            "wer_median": b_wers[len(b_wers) // 2] if b_wers else None,
            "resid_db_median": b_resids[len(b_resids) // 2] if b_resids else None,
        }

    # Determine pipeline stage statuses
    train_active = any(c.get("app_name") == "tgr-dots-train" for c in modal_state.get("containers", []))
    if done_chapters >= total_chapters or s1b_summary_path.is_file():
        s1b_state = "done"
    elif curate_active_slots > 0 or done_chapters > 0:
        s1b_state = "running"
    else:
        s1b_state = "queued"

    if stage1c_report is not None:
        s1c_state = "done"
    elif stage1c_live["started"] or (s1b_state == "done" and train_active and not soar_points):
        s1c_state = "running"
    else:
        s1c_state = "queued"

    soar_max_step = soar_points[-1]["step"] if soar_points else 0
    soar_target = soar_points[-1].get("max_steps", 1250) if soar_points else 1250
    if soar_max_step >= soar_target and soar_max_step > 0:
        s2_state = "done"
    elif soar_points and train_active:
        s2_state = "running"
    elif soar_points:
        s2_state = "paused"
    else:
        s2_state = "queued"

    mf_max_step = mf_points[-1]["step"] if mf_points else 0
    mf_target = mf_points[-1].get("max_steps", 1000) if mf_points else 1000
    if mf_max_step >= mf_target and mf_max_step > 0:
        s3_state = "done"
    elif mf_points and train_active:
        s3_state = "running"
    elif mf_points:
        s3_state = "paused"
    else:
        s3_state = "queued"

    # Grant deadline countdown
    deadline = datetime.fromisoformat(GRANT_DEADLINE_ISO)
    rem_s = max(0, int((deadline - now).total_seconds()))
    rem_days = rem_s // 86400
    rem_hrs = (rem_s % 86400) // 3600

    audio_items = AUDIO_CATALOG.scan()

    return {
        "server_time": now.isoformat(),
        "log_age_s": round(time.time() - latest_log_mtime, 1) if latest_log_mtime else None,
        "latest_log_name": latest_log_name,
        "modal_urls": modal_urls[-4:],
        "grant": {
            "account": "mreevewi",
            "expires": "2026-11-30",
            "remaining_days": rem_days,
            "remaining_hours": rem_hrs,
            "budget_note": "CSE 132 grant (~$450 remaining, $480 hard cap)",
        },
        "stages": [
            {
                "num": 1,
                "id": "curate",
                "label": "Curate 87 chapters",
                "detail": f"{done_chapters} of {total_chapters} done"
                if s1b_state != "done"
                else f"{done_chapters} chapters, {kept_dur_s / 3600.0:.2f} h kept",
                "state": s1b_state,
            },
            {
                "num": 2,
                "id": "filter",
                "label": "Lock narrator voice",
                "detail": (
                    f"{stage1c_report['kept_train_hrs']} h train, cos {stage1c_report['cross_book_campp_cos']}"
                    if stage1c_report
                    else (
                        f"Embedding {stage1c_live['embedded_clips']}/{stage1c_live['loaded_clips']}"
                        if stage1c_live["loaded_clips"]
                        else "CAM++ centroid & F0 band"
                    )
                ),
                "state": s1c_state,
            },
            {
                "num": 3,
                "id": "train",
                "label": "Fine-tune dots.tts-soar",
                "detail": (
                    f"Step {soar_max_step} / {soar_target}"
                    if soar_points
                    else "4x H100 bf16, 1,250 steps"
                ),
                "state": s2_state,
            },
            {
                "num": 4,
                "id": "distill",
                "label": "Distill 4-step MeanFlow",
                "detail": (
                    f"Step {mf_max_step} / {mf_target}"
                    if mf_points
                    else "4x H100, fast RTX 3090 weights"
                ),
                "state": s3_state,
            },
        ],
        "stage1b": {
            "done_chapters": done_chapters,
            "total_chapters": total_chapters,
            "raw_total_hrs": round(total_raw_s / 3600.0, 2),
            "raw_done_hrs": round(done_raw_s / 3600.0, 2),
            "kept_hrs": round(kept_dur_s / 3600.0, 2),
            "kept_clips": kept_clips,
            "retention_pct": round(100.0 * kept_dur_s / done_raw_s, 1) if done_raw_s > 0 else None,
            "wer_median": wers[len(wers) // 2] if wers else None,
            "resid_db_median": resids[len(resids) // 2] if resids else None,
            "fa_errors": total_fa_errors,
            "avg_chapter_s": round(avg_ch_s, 1),
            "eta_s": eta_curate_s,
            "models_loaded_containers": models_loaded_containers,
            "by_book": by_book,
            "chapters": chapters_out,
        },
        "stage1c": {
            "state": s1c_state,
            "live": stage1c_live,
            "report": stage1c_report,
        },
        "training": {
            "soar": {
                "state": s2_state,
                "target_steps": soar_target,
                "points": soar_points,
                "config_preview": {
                    "hardware": "4x H100 80GB (bf16 DDP)",
                    "learning_rate": "1e-5 cosine, 50 warmup",
                    "batch": "55s audio/GPU x 4 GPUs x 2 accum",
                    "anti_drift": "cfg_droprate 0.15, xvec_drop_rate 0.25, 35% contiguous pairs",
                    "checkpoints": "Every 250 steps (250, 500, 750, 1000, 1250)",
                },
            },
            "meanflow": {
                "state": s3_state,
                "target_steps": mf_target,
                "points": mf_points,
                "config_preview": {
                    "hardware": "4x H100 80GB (bf16 DDP)",
                    "mode": "Fused CFG MeanFlow distillation (10-step teacher -> 4-step student)",
                    "target_runtime": "Local RTX 3090 FastDotsTtsEngine (48 kHz)",
                },
            },
        },
        "evals": list(evals.values()),
        "eval_running_msg": eval_running_msg,
        "characters": characters_data,
        "modal": modal_state,
        "audio": audio_items,
        "log_tail": log_tail,
    }


class DashboardHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, format: str, *args: Any) -> None:
        # Keep daemon stdout clean unless errors happen
        pass

    def _send_bytes(self, status: int, content_type: str, body: bytes, extra_headers: dict[str, str] | None = None) -> None:
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        if extra_headers:
            for k, v in extra_headers.items():
                self.send_header(k, v)
        self.end_headers()
        self.wfile.write(body)

    def _serve_audio(self, encoded_key: str) -> None:
        key = urllib.parse.unquote(encoded_key)
        path = AUDIO_CATALOG.resolve(key)
        if not path:
            AUDIO_CATALOG.scan()
            path = AUDIO_CATALOG.resolve(key)
        if not path or not path.is_file():
            self._send_bytes(HTTPStatus.NOT_FOUND, "text/plain; charset=utf-8", b"Audio file not found")
            return

        file_size = path.stat().st_size
        range_hdr = self.headers.get("Range")
        start = 0
        end = file_size - 1
        status = HTTPStatus.OK

        if range_hdr and range_hdr.startswith("bytes="):
            spec = range_hdr.split("=", 1)[1].split(",")[0].strip()
            s_str, _, e_str = spec.partition("-")
            if s_str:
                start = int(s_str)
            if e_str:
                end = int(e_str)
            if start >= file_size or start > end:
                self.send_response(HTTPStatus.REQUESTED_RANGE_NOT_SATISFIABLE)
                self.send_header("Content-Range", f"bytes */{file_size}")
                self.end_headers()
                return
            end = min(end, file_size - 1)
            status = HTTPStatus.PARTIAL_CONTENT

        length = end - start + 1
        self.send_response(status)
        self.send_header("Content-Type", "audio/wav")
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Content-Length", str(length))
        if status == HTTPStatus.PARTIAL_CONTENT:
            self.send_header("Content-Range", f"bytes {start}-{end}/{file_size}")
        self.end_headers()
        with path.open("rb") as f:
            f.seek(start)
            remaining = length
            while remaining > 0:
                chunk = f.read(min(65536, remaining))
                if not chunk:
                    break
                self.wfile.write(chunk)
                remaining -= len(chunk)

    def _serve_sse(self) -> None:
        self.send_response(HTTPStatus.OK)
        self.send_header("Content-Type", "text/event-stream; charset=utf-8")
        self.send_header("Cache-Control", "no-cache")
        self.send_header("Connection", "keep-alive")
        self.end_headers()
        try:
            while True:
                payload = json.dumps(build_status_snapshot(), separators=(",", ":"))
                msg = f"data: {payload}\n\n".encode("utf-8")
                self.wfile.write(msg)
                self.wfile.flush()
                time.sleep(1.5)
        except (BrokenPipeError, ConnectionResetError, OSError):
            return

    def do_GET(self) -> None:
        parsed = urllib.parse.urlparse(self.path)
        path = parsed.path

        if path in ("/", "/index.html"):
            if not HTML_PATH.is_file():
                self._send_bytes(HTTPStatus.NOT_FOUND, "text/plain; charset=utf-8", b"dashboard.html missing")
                return
            self._send_bytes(HTTPStatus.OK, "text/html; charset=utf-8", HTML_PATH.read_bytes())
            return

        if path == "/api/status":
            data = json.dumps(build_status_snapshot(), separators=(",", ":")).encode("utf-8")
            self._send_bytes(HTTPStatus.OK, "application/json; charset=utf-8", data)
            return

        if path == "/api/events":
            self._serve_sse()
            return

        if path.startswith("/audio/"):
            self._serve_audio(path[len("/audio/") :])
            return

        self._send_bytes(HTTPStatus.NOT_FOUND, "text/plain; charset=utf-8", b"Not found")


def main() -> None:
    parser = argparse.ArgumentParser(description="Real-time TGR dots.tts dashboard server")
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=8787)
    args = parser.parse_args()

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    server = ThreadingHTTPServer((args.host, args.port), DashboardHandler)
    print(f"TGR Voice Bench dashboard live at http://{args.host}:{args.port}", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()


if __name__ == "__main__":
    main()
