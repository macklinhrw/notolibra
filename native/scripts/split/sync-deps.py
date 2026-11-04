#!/usr/bin/env python3
"""Adds to a split-out crate's Cargo.toml the dependencies (from the app
crate's manifest) its source names but its manifest lacks.

  sync-deps.py <crate folder relative to native/>
"""
import os, re, sys, tomllib, json
here = os.path.dirname(os.path.abspath(__file__))
native = os.path.abspath(os.path.join(here, "..", ".."))
app = os.path.join(native, "crates", "app")
dest = os.path.join(native, sys.argv[1])
text = ""
for root, _, files in os.walk(os.path.join(dest, "src")):
    for f in files:
        if f.endswith(".rs"):
            text += open(os.path.join(root, f)).read()
app_m = tomllib.load(open(os.path.join(app, "Cargo.toml"), "rb"))
cargo = os.path.join(dest, "Cargo.toml")
mine = tomllib.load(open(cargo, "rb"))
have = set(mine.get("dependencies", {})) | {n for t in mine.get("target", {}).values() for n in t.get("dependencies", {})}
def used(name):
    ident = name.replace("-", "_")
    return re.search(rf"(?:(?<![A-Za-z0-9_:])|(?<![A-Za-z0-9_])::){re.escape(ident)}::", text) or re.search(rf"\buse\s+{re.escape(ident)}\b", text)
def toml_value(v):
    if isinstance(v, str): return json.dumps(v)
    if isinstance(v, bool): return "true" if v else "false"
    if isinstance(v, list): return "[" + ", ".join(toml_value(x) for x in v) + "]"
    if isinstance(v, dict): return "{ " + ", ".join(f"{k} = {toml_value(x)}" for k, x in v.items()) + " }"
    return str(v)
def line(name, spec):
    if isinstance(spec, dict) and "path" in spec:
        spec = dict(spec, path=os.path.relpath(os.path.normpath(os.path.join(app, spec["path"])), dest))
    return f"{name} = {toml_value(spec)}"
s = open(cargo).read()
added = []
owners = json.load(open(os.path.join(here, "owners.json")))
split = {k[len("@dir:"):] for k in owners if k.startswith("@dir:")}
for name, spec in app_m.get("dependencies", {}).items():
    if name in split:
        continue
    if name not in have and used(name) and name.replace("-", "_") != os.path.basename(dest):
        s = s.replace("[dependencies]\n", f"[dependencies]\n{line(name, spec)}\n", 1); added.append(name)
for tgt, tbl in app_m.get("target", {}).items():
    for name, spec in tbl.get("dependencies", {}).items():
        if name not in have and used(name):
            header = f"[target.'{tgt}'.dependencies]\n"
            if header not in s:
                s += "\n" + header
            s = s.replace(header, header + line(name, spec) + "\n", 1); added.append(name)
open(cargo, "w").write(s)
print("added:", ", ".join(added) or "nothing")
