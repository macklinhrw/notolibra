#!/usr/bin/env python3
"""Download all 25 videos (EP 01-220, ~34.2h) from the Story Radio 《诡秘之主》 8082Audio playlist
in native 48 kHz Opus (format 251) to /Volumes/macklin-ssd/datasets/lotm-raw.
"""

from __future__ import annotations

import json
import subprocess
import time
from pathlib import Path

OUT_DIR = Path("/Volumes/macklin-ssd/datasets/lotm-raw")
MANIFEST_PATH = OUT_DIR / "manifest.json"

# Full playlist PLKc5YNxi9HeWY1I43F03z7LW9dsIGikGF (Story Radio / @有故事電台, EP 01-220, 34.23h)
PLAYLIST_VIDEOS: list[tuple[str, float, str]] = [
    ("0EAwrhQ9VlU", 53.2, "EP 01-05"),
    ("PIA4Qofy6C4", 56.8, "EP 06-10"),
    ("VWvDDnnWpk0", 51.8, "EP 11-15"),
    ("_RTdHVRp8ek", 61.3, "EP 16-20"),
    ("_mayjtFe6eI", 50.5, "EP 21-25"),
    ("veTGM9TyKH8", 52.0, "EP 26-30"),
    ("RKYZAWolx4A", 52.4, "EP 31-35"),
    ("WtUKzASDMy4", 51.7, "EP 36-40"),
    ("GWllJzB9-Yw", 51.8, "EP 41-45"),
    ("4OjOGdjMZZk", 52.0, "EP 46-50"),
    ("r5U9pJaQ7Iw", 93.0, "EP 51-60"),
    ("CcoIBYix74c", 95.5, "EP 61-70"),
    ("mLdPgpfZ9LI", 95.3, "EP 71-80"),
    ("gWvp3pTd9Lk", 97.2, "EP 81-90"),
    ("gGf29H_XHJ0", 92.6, "EP 91-100"),
    ("nTK3Pe0GLuU", 91.5, "EP 101-110"),
    ("AO1n6tX7cAE", 92.8, "EP 111-120"),
    ("70EpSSVTjsE", 96.1, "EP 121-130"),
    ("KM6GBNwQ7lw", 91.1, "EP 131-140"),
    ("W4nOXo9b0w0", 87.9, "EP 141-150"),
    ("6RQi15QsiTM", 82.8, "EP 151-160"),
    ("RsssbgHg6Pk", 84.2, "EP 161-170"),
    ("LeJvCXi5DNg", 82.5, "EP 171-180"),
    ("jECSh5u_54o", 172.9, "EP 181-200"),
    ("tJh2eEhBzU0", 165.1, "EP 201-220"),
]


def _find_existing(vid: str) -> Path | None:
    for ext in ("webm", "m4a", "opus", "ogg"):
        p = OUT_DIR / f"{vid}.{ext}"
        if p.is_file() and p.stat().st_size > 1_000_000:
            return p
    return None


def main() -> int:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    records = []
    failed = []
    t_all = time.time()

    for idx, (vid, est_min, ep_range) in enumerate(PLAYLIST_VIDEOS, 1):
        existing = _find_existing(vid)
        if existing is not None:
            mb = existing.stat().st_size / (1024 * 1024)
            print(f"[{idx:02d}/{len(PLAYLIST_VIDEOS)}] SKIP (exists, {mb:.1f} MB): {vid} | {ep_range}", flush=True)
            records.append(
                {
                    "id": vid,
                    "ep_range": ep_range,
                    "est_min": est_min,
                    "path": str(existing),
                    "size_bytes": existing.stat().st_size,
                    "status": "ok",
                }
            )
            continue

        url = f"https://www.youtube.com/watch?v={vid}"
        cmd = [
            "uvx",
            "yt-dlp",
            "--js-runtimes",
            "node",
            "-f",
            "251/bestaudio[acodec=opus]/bestaudio",
            "--no-playlist",
            "--retries",
            "5",
            "--fragment-retries",
            "5",
            "--no-progress",
            "-o",
            str(OUT_DIR / "%(id)s.%(ext)s"),
            url,
        ]
        t0 = time.time()
        print(f"[{idx:02d}/{len(PLAYLIST_VIDEOS)}] DOWNLOADING ({est_min:.1f}m): {vid} | {ep_range}", flush=True)
        proc = subprocess.run(cmd, capture_output=True, text=True)
        dt = time.time() - t0

        found = _find_existing(vid)
        if proc.returncode == 0 and found is not None:
            mb = found.stat().st_size / (1024 * 1024)
            print(f"    OK in {dt:.1f}s -> {found.name} ({mb:.1f} MB)", flush=True)
            records.append(
                {
                    "id": vid,
                    "ep_range": ep_range,
                    "est_min": est_min,
                    "path": str(found),
                    "size_bytes": found.stat().st_size,
                    "status": "ok",
                }
            )
        else:
            err = (proc.stderr or proc.stdout or "").strip().splitlines()[-3:]
            print(f"    FAIL ({proc.returncode}) in {dt:.1f}s: {' | '.join(err)}", flush=True)
            failed.append({"id": vid, "ep_range": ep_range, "error": err})
            records.append(
                {
                    "id": vid,
                    "ep_range": ep_range,
                    "est_min": est_min,
                    "path": None,
                    "size_bytes": 0,
                    "status": "failed",
                    "error": err,
                }
            )

        MANIFEST_PATH.write_text(
            json.dumps(
                {
                    "playlist_id": "PLKc5YNxi9HeWY1I43F03z7LW9dsIGikGF",
                    "updated_at": time.strftime("%Y-%m-%dT%H:%M:%S"),
                    "total_ok": sum(1 for r in records if r["status"] == "ok"),
                    "total_failed": len(failed),
                    "total_est_hours_ok": round(sum(r["est_min"] for r in records if r["status"] == "ok") / 60.0, 2),
                    "total_bytes_ok": sum(r["size_bytes"] for r in records if r["status"] == "ok"),
                    "episodes": records,
                },
                indent=2,
                ensure_ascii=False,
            ),
            encoding="utf-8",
        )
        time.sleep(1.5)

    ok_hrs = sum(r["est_min"] for r in records if r["status"] == "ok") / 60.0
    ok_gb = sum(r["size_bytes"] for r in records if r["status"] == "ok") / (1024**3)
    print(
        f"\nDONE in {(time.time() - t_all)/60:.1f} min: "
        f"{sum(1 for r in records if r['status'] == 'ok')}/{len(PLAYLIST_VIDEOS)} OK "
        f"({ok_hrs:.2f} hrs, {ok_gb:.2f} GiB), {len(failed)} failed.",
        flush=True,
    )
    return 0 if not failed else 1


if __name__ == "__main__":
    raise SystemExit(main())
