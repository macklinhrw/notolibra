#!/usr/bin/env python3
"""Build the explainer runtime that pages load.

`native/crates/learn/explainer/explainer.js` is the figure engine (`core.js`
and its modules, which the app also runs in QuickJS: `learn::explainer::ENGINE`
lists the same files in the same order) followed by the browser host
(`browser.js`, after the browser's 3D rasterizer), in one classic script that
works from file://. Edit those files and run this; `--check` fails if
explainer.js is out of date, and `--engine` prints the engine alone (for
scripts/learn/explainer_engine.test.mjs).
"""

import argparse
import pathlib
import sys

DIR = pathlib.Path(__file__).resolve().parents[2] / "native" / "crates" / "learn" / "explainer"
# The figure engine, in the order it is evaluated: the core, then its modules.
ENGINE = ("core.js", "motion.js", "charts.js", "kits.js", "scene3d.js")
# The browser host, after what it draws with.
BROWSER = ("scene3d-raster.js", "browser.js")
# Parts of the 3D phase (docs/learn-visuals.md): left out until their files exist.
OPTIONAL = {"scene3d.js", "scene3d-raster.js"}
HEADER = """/* Notolibra explainer runtime, for browsers (format version 4).
 *
 * Built by scripts/learn/build_runtime.py from the figure engine (core.js and
 * its modules) and browser.js (the browser host), beside this file in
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


def parts(names) -> str:
    out = []
    for name in names:
        path = DIR / name
        if name in OPTIONAL and not path.exists():
            continue
        source = path.read_text(encoding="utf-8")
        out.append(f"\n// ===== {name} =====\n{source.rstrip()}\n")
    return "".join(out)


def build() -> str:
    return HEADER + parts(ENGINE) + parts(BROWSER)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="fail if explainer.js differs from what would be built")
    parser.add_argument("--engine", action="store_true", help="print the figure engine alone (no browser host)")
    args = parser.parse_args()
    if args.engine:
        sys.stdout.write(parts(ENGINE))
        return 0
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
