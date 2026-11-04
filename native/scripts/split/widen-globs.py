#!/usr/bin/env python3
"""After move-checks.py: a moved check's `use super::*` became
`use crate::<module>::*`, which imports only public items. For each name the
compiler can't find in a moved check, makes the definition (or private
import) of that name in the glob-imported module `pub`, so the glob sees it.

  widen-globs.py -p notolibra-native
"""
import json, os, re, subprocess, sys
here = os.path.dirname(os.path.abspath(__file__))
native = os.path.abspath(os.path.join(here, "..", ".."))
src = os.path.join(native, "crates/app/src")
args = ["cargo", "check", "--message-format=json", "--tests"] + sys.argv[1:]
CODES = {"E0425", "E0433", "E0412", "E0422", "E0423", "E0531", "E0532"}


def module_file(path_parts):
    """The source file of crate::a::b (in the app crate or a crate it imports)."""
    base = os.path.join(src, *path_parts)
    for cand in (base + ".rs", os.path.join(base, "mod.rs")):
        if os.path.exists(cand):
            return cand
    # A module moved to another crate: crates/<dir>/src/a/b.
    owners = json.load(open(os.path.join(here, "owners.json")))
    crate = owners.get(path_parts[0])
    if crate:
        d = os.path.join(native, owners[f"@dir:{crate}"], "src", *path_parts)
        for cand in (d + ".rs", os.path.join(d, "mod.rs")):
            if os.path.exists(cand):
                return cand
    return None


def publish(file, name):
    t = open(file).read()
    lines = t.split("\n")
    pat_item = re.compile(rf"^(?P<lead>)(?P<vis>pub\([a-z]+\)\s+)?(?P<rest>(?:(?:async|const|unsafe)\s+)*(?:fn|struct|enum|const|static|type|trait|mod)\s+{re.escape(name)}\b.*)$")
    for i, l in enumerate(lines):
        m = pat_item.match(l)
        if m:
            lines[i] = "pub " + m.group("rest")
            open(file, "w").write("\n".join(lines))
            return True
    # A private import at the module's top level.
    for i, l in enumerate(lines):
        if re.match(r"^use\s", l) and re.search(rf"\b{re.escape(name)}\b", l):
            lines[i] = "pub " + l
            open(file, "w").write("\n".join(lines))
            return True
    return False


for round_ in range(10):
    out = subprocess.run(args, cwd=native, capture_output=True, text=True).stdout
    changed = 0
    errors = 0
    for line in out.splitlines():
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        if msg.get("reason") != "compiler-message":
            continue
        m = msg["message"]
        if m.get("level") != "error":
            continue
        errors += 1
        if (m.get("code") or {}).get("code") not in CODES:
            continue
        name = re.search(r"`([A-Za-z_][A-Za-z_0-9]*)`", m["message"])
        prim = [s for s in m["spans"] if s["is_primary"]]
        if not name or not prim:
            continue
        f = os.path.join(native, prim[0]["file_name"])
        if "/checks/" not in f:
            continue
        globs = re.findall(r"^\s*use crate::([a-z_0-9:]+)::\*;", open(f).read(), re.M)
        for g in globs:
            mf = module_file(g.split("::"))
            if mf and publish(mf, name.group(1)):
                changed += 1
                break
    print(f"round {round_ + 1}: {errors} errors, {changed} names made pub")
    if not changed:
        break
