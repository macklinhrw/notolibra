#!/usr/bin/env python3
"""Download curated solo Houshou Marine talking streams (48 kHz Opus) to SSD."""

from __future__ import annotations

import json
import subprocess
import sys
import time
from pathlib import Path

OUT_DIR = Path("/Volumes/macklin-ssd/datasets/marine-raw")
MANIFEST_PATH = OUT_DIR / "manifest.json"

# 29 hand-vetted solo talking / chatting / reflection / drawing streams (~53.6h raw, ~3 GB Opus)
CURATED_STREAMS: list[tuple[str, float, str]] = [
    ("eDW-lFiu3PY", 1.32, "宝鐘家の話や、体調のこととかNIKKEのこととか…船長のいろいろ近況トーク！"),
    ("kezHd5aVgdk", 1.74, "【水着おうち3Dお披露目】7周年ライブ＆LuckyFes'26振り返り！"),
    ("AZX3tWkfk3M", 1.04, "お酒のんじゃお♪♪♪"),
    ("QixQ-byabOc", 1.03, "【#宝鐘マリン生誕祭2026】重大告知が7個あります!!!!!!!7周年だけに!!!!!!!"),
    ("iBwdA4RWQUM", 2.92, "【誕生日カウントダウン！】三十路の向こう側"),
    ("pHkEPvUnSlE", 2.19, "【400万人記念】企画告知します！！！！！！！"),
    ("cCHVKWvBpv0", 1.90, "【告知あり】マリン船長、大型アプデで美少女に磨きがかかってしまう──"),
    ("-e9hlCsGylU", 1.12, "【マリン生誕ライブ裏話】新衣装おうち3Dお披露目もあるよ！"),
    ("lkVjxDyh5nw", 1.82, "【誕生日カウントダウン！】マリン船長何歳になったの！？"),
    ("XBVzVXBR4k4", 1.06, "【重大告知！！！複数！！】マリン船長おめでとう！！！！"),
    ("fDa75f6NsOI", 1.02, "【企画＆グッズ告知あり！】EXPO着ぐるみクマリン密着レポート！"),
    ("BPVPYRyRBC0", 1.22, "【hololive 6th fes. ＆ EXPO】ホロエキスポとフェス振り返り！"),
    ("DP2UsGdsANU", 4.00, "【ソロライブ新衣装お披露目！】ソロライブ振り返り！！"),
    ("GN0r5_ynJ9A", 2.39, "新おうち3Dお披露目！！さらに綺麗になった船長とおしゃべり♡"),
    ("H21332G97cw", 1.03, "【重大発表 / 3D配信】新3Dモデルお披露目！？"),
    ("_HXBqtkD-oM", 0.49, "【ゲリラ】ミニ雑談"),
    ("MHkyicN40Rw", 1.32, "【誕生日カウントダウン！】新髪型お披露目＆新MVチラ見せあり！"),
    ("AT-QY02pGq4", 1.04, "【重大告知あり!!!】新衣装お披露目✨"),
    ("RknlvfMDlAU", 1.49, "【重大告知！！！！？】告知させていただきます！！！！！"),
    ("GrIH9Wgr1UU", 2.99, "【酔っぱらい】ラム酒飲みつつ近況を語る会！！！！！！！！"),
    ("5dMuhiy6i1I", 1.98, "クラスメイトの宝鐘さんとおしゃべりするぞ！"),
    ("b5wS4BumCZY", 2.47, "【リスナー実態調査】4周年カウントダウン"),
    ("xHKW3MXWfOg", 2.76, "キミたち…ありがとう！！！！！！！！！！！"),
    ("B7Anvm9Tvqc", 2.31, "【お絵かき心理テスト】ムワムワした脳内が丸裸に…"),
    ("gOJ5izxcWNg", 1.99, "【お絵かき心理テスト】ｴｯ！？船長の本性が明らかに…"),
    ("C-4o7LuwGeI", 3.51, "【お絵かき心理テスト】マリンのヤバイ心の中が丸裸に…！？"),
    ("i7lxHXfvSgE", 2.08, "【新衣装お披露目】マリン、海賊やめるってよ───"),
    ("9aaU8ZqNNY0", 2.67, "【今日はめずらしくほろ酔いです。】hololive 4th fes.＆EXPO 振り返り感想！！"),
    ("NJ1XwyMcxrg", 1.67, "ドキドキ1日目終了！LIVE前日！キミたぴと語り合う"),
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

    for idx, (vid, est_hrs, title) in enumerate(CURATED_STREAMS, 1):
        existing = _find_existing(vid)
        if existing is not None:
            mb = existing.stat().st_size / (1024 * 1024)
            print(f"[{idx:02d}/{len(CURATED_STREAMS)}] SKIP (exists, {mb:.1f} MB): {vid} | {title}", flush=True)
            records.append(
                {
                    "id": vid,
                    "est_hours": est_hrs,
                    "title": title,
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
        print(f"[{idx:02d}/{len(CURATED_STREAMS)}] DOWNLOADING ({est_hrs:.2f}h): {vid} | {title}", flush=True)
        proc = subprocess.run(cmd, capture_output=True, text=True)
        dt = time.time() - t0

        found = _find_existing(vid)
        if proc.returncode == 0 and found is not None:
            mb = found.stat().st_size / (1024 * 1024)
            print(f"    OK in {dt:.1f}s -> {found.name} ({mb:.1f} MB)", flush=True)
            records.append(
                {
                    "id": vid,
                    "est_hours": est_hrs,
                    "title": title,
                    "path": str(found),
                    "size_bytes": found.stat().st_size,
                    "status": "ok",
                }
            )
        else:
            err = (proc.stderr or proc.stdout or "").strip().splitlines()[-3:]
            print(f"    FAIL ({proc.returncode}) in {dt:.1f}s: {' | '.join(err)}", flush=True)
            failed.append({"id": vid, "title": title, "error": err})
            records.append(
                {
                    "id": vid,
                    "est_hours": est_hrs,
                    "title": title,
                    "path": None,
                    "size_bytes": 0,
                    "status": "failed",
                    "error": err,
                }
            )

        # Save incremental manifest so progress is always durable
        MANIFEST_PATH.write_text(
            json.dumps(
                {
                    "updated_at": time.strftime("%Y-%m-%dT%H:%M:%S"),
                    "total_ok": sum(1 for r in records if r["status"] == "ok"),
                    "total_failed": len(failed),
                    "total_est_hours_ok": round(sum(r["est_hours"] for r in records if r["status"] == "ok"), 2),
                    "total_bytes_ok": sum(r["size_bytes"] for r in records if r["status"] == "ok"),
                    "streams": records,
                },
                indent=2,
                ensure_ascii=False,
            ),
            encoding="utf-8",
        )
        time.sleep(2.0)

    ok_hrs = sum(r["est_hours"] for r in records if r["status"] == "ok")
    ok_gb = sum(r["size_bytes"] for r in records if r["status"] == "ok") / (1024**3)
    print(
        f"\nDONE in {(time.time() - t_all)/60:.1f} min: "
        f"{sum(1 for r in records if r['status'] == 'ok')}/{len(CURATED_STREAMS)} OK "
        f"({ok_hrs:.1f} hrs, {ok_gb:.2f} GiB), {len(failed)} failed.",
        flush=True,
    )
    return 0 if not failed else 1


if __name__ == "__main__":
    raise SystemExit(main())
