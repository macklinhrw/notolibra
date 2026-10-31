#!/usr/bin/env python3
"""Build the explainer runtime that pages load.

`native/crates/learn/explainer/explainer.js` is `core.js` (the figure engine,
which the app also runs in QuickJS) followed by `browser.js` (the browser
host), in one classic script that works from file://. Edit those two and run
this; `--check` fails if explainer.js is out of date.
"""

import argparse
import pathlib
import sys

DIR = pathlib.Path(__file__).resolve().parents[2] / "native" / "crates" / "learn" / "explainer"
HEADER = """/* Notolibra explainer runtime, for browsers (format version 3).
 *
 * Built by scripts/learn/build_runtime.py from core.js (the figure engine)
 * and browser.js (the browser host), beside this file in
 * native/crates/learn/explainer: edit those, not this.
 *
 * An explainer is a strict subset of HTML plus figure programs
 * (docs/learn-explainer-format.md). The app draws the same file natively;
 * this script draws it in any browser, in the house style, and lists
 * anything the format doesn't have at the top of the page. It sits beside
 * the explainers, in the lesson's Content folder, and the app keeps it
 * current there.
 */
"""


def build() -> str:
    parts = [HEADER]
    for name in ("core.js", "browser.js"):
        source = (DIR / name).read_text(encoding="utf-8")
        parts.append(f"\n// ===== {name} =====\n{source.rstrip()}\n")
    return "".join(parts)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="fail if explainer.js differs from what would be built")
    args = parser.parse_args()
    out = DIR / "explainer.js"
    built = build()
    if args.check:
        if not out.exists() or out.read_text(encoding="utf-8") != built:
            print(f"{out} is out of date: run scripts/learn/build_runtime.py", file=sys.stderr)
            return 1
        return 0
    if not out.exists() or out.read_text(encoding="utf-8") != built:
        out.write_text(built, encoding="utf-8")
        print(f"wrote {out} ({len(built.encode('utf-8'))} bytes)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
