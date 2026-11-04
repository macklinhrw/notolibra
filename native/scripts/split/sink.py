#!/usr/bin/env python3
"""Move one file of the app crate down into another crate (app_core by default)
as a top-level module, leaving a re-export where it was.

  sink.py <path under crates/app/src> <new module name> [--crate app_core] [--alias <name in its parent>]

The file moves with `git mv`; the crate's lib.rs declares it (`pub mod`); its
`pub(crate)` items become `pub`; owners.json records it. With --alias, the
old parent module's `pub mod <alias>;` (or `mod`) becomes
`pub use <crate>::<name> as <alias>;`, so old paths keep working.
"""
import argparse, json, os, re, subprocess
here = os.path.dirname(os.path.abspath(__file__))
native = os.path.abspath(os.path.join(here, "..", ".."))
ap = argparse.ArgumentParser()
ap.add_argument("path"); ap.add_argument("name")
ap.add_argument("--crate", default="app_core"); ap.add_argument("--alias")
a = ap.parse_args()
owners_path = os.path.join(here, "owners.json")
owners = json.load(open(owners_path))
crate_dir = os.path.join(native, owners[f"@dir:{a.crate}"])
src = os.path.join(native, "crates/app/src", a.path)
dst = os.path.join(crate_dir, "src", a.name + ".rs")
subprocess.run(["git", "mv", src, dst], check=True)
text = open(dst).read().replace("pub(crate)", "pub")
text = re.sub(r"\bpub\(super\)", "pub", text)
open(dst, "w").write(text)
lib = os.path.join(crate_dir, "src", "lib.rs")
body = open(lib).read()
body = re.sub(r"(\npub mod [a-z_0-9]+;\n)(?!.*\npub mod )", lambda m: m.group(1) + f"pub mod {a.name};\n", body, count=1, flags=re.S)
open(lib, "w").write(body)
if a.alias:
    parent = os.path.dirname(src)
    parent_file = os.path.join(parent, "mod.rs") if os.path.exists(os.path.join(parent, "mod.rs")) else parent + ".rs"
    p = open(parent_file).read()
    p2, n = re.subn(rf"^(\s*)(pub(?:\([a-z]+\))?\s+)?mod\s+{a.alias}\s*;", rf"\1pub use {a.crate}::{a.name} as {a.alias};", p, count=1, flags=re.M)
    if n != 1:
        raise SystemExit(f"no `mod {a.alias};` in {parent_file}")
    open(parent_file, "w").write(p2)
# The app's own `crate::<name>` paths: a root import in main.rs.
main_rs = os.path.join(native, "crates/app/src/main.rs")
m = open(main_rs).read()
if f"use {a.crate}::{a.name};" not in m:
    m = re.sub(r"(\nuse [a-z_]+::[a-z_0-9]+;\n)", lambda x: x.group(1) + f"use {a.crate}::{a.name};\n", m, count=1)
    open(main_rs, "w").write(m)
owners[a.name] = a.crate
json.dump(owners, open(owners_path, "w"), indent=1, sort_keys=True)
print(f"{a.path} -> {os.path.relpath(dst, native)}")
