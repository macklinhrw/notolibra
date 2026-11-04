#!/usr/bin/env python3
"""Move an applet module's verification runs (check*.rs, test.rs, check/)
out of it into the app crate's `checks` module, before the applet moves to
a crate of its own: they drive the whole workspace, which only the app knows.

  move-checks.py <module>   (a top-level module of crates/app/src)

<module>/a/check.rs goes to checks/<module>/a/check.rs, its declaration with
it (checks/<module>/a/mod.rs). In the moved files `super::` paths become the
absolute paths they named (`crate::<module>::a::…`), unless they name another
moved file or stay inside the file's own inline modules. Paths to the moved
modules anywhere in the app crate are rewritten. Private items the checks
reach then need `pub`: run widen.py.
"""
import os, re, subprocess, sys

here = os.path.dirname(os.path.abspath(__file__))
native = os.path.abspath(os.path.join(here, "..", ".."))
src = os.path.join(native, "crates/app/src")
module = sys.argv[1]
root = os.path.join(src, module)

DECL = re.compile(r"^(?P<indent>\s*)(?P<vis>pub(?:\([a-z]+\))?\s+)?mod\s+(?P<name>[a-z_0-9]+)\s*;\s*$")


def is_check(name):
    stem = name[:-3] if name.endswith(".rs") else name
    return "check" in stem or stem == "test"


def module_path_of(path):
    """crate::… module path of a source file under src."""
    rel = os.path.relpath(path, src)[:-3].split(os.sep)
    if rel[-1] == "mod":
        rel = rel[:-1]
    return rel


def decl_file_and_name(path, path_attr_children):
    """The file declaring `path`'s module, and the name it's declared as."""
    if path in path_attr_children:
        return path_attr_children[path]
    rel = module_path_of(path)
    parent_dir = os.path.join(src, *rel[:-1])
    for cand in (os.path.join(parent_dir, "mod.rs"), parent_dir + ".rs"):
        if os.path.exists(cand):
            return cand, rel[-1]
    raise SystemExit(f"no parent for {path}")


# Files of the module, and files #[path]-declared from others.
all_files = []
for r, _, fs in os.walk(root):
    for f in fs:
        if f.endswith(".rs"):
            all_files.append(os.path.join(r, f))
if os.path.exists(root + ".rs"):
    all_files.append(root + ".rs")
path_attr_children = {}  # file -> (declaring file, module name)
logical = {}  # file -> its module path (list), following #[path]
for f in all_files:
    lines = open(f).read().splitlines()
    for i, l in enumerate(lines):
        m = re.match(r'\s*#\[path\s*=\s*"([^"]+)"\]', l)
        if m and i + 1 < len(lines):
            d = re.match(r"\s*(?:pub(?:\([a-z]+\))?\s+)?mod\s+([a-z_0-9]+)\s*;", lines[i + 1])
            if d:
                target = os.path.normpath(os.path.join(os.path.dirname(f), m.group(1)))
                path_attr_children[target] = (f, d.group(1))


def logical_path(f):
    if f in logical:
        return logical[f]
    if f in path_attr_children:
        parent, name = path_attr_children[f]
        p = logical_path(parent) + [name]
    else:
        p = module_path_of(f)
    logical[f] = p
    return p


# What moves: check files whose module (or an ancestor module within the
# applet) is a check, plus their folders.
moving = []
for f in all_files:
    lp = logical_path(f)
    if any(is_check(part) for part in lp[1:]):
        moving.append(f)
if not moving:
    sys.exit(f"{module}: no checks")
moved_paths = {tuple(logical_path(f)) for f in moving}
# Roots: moved modules whose parent module isn't moved.
roots = [f for f in moving if tuple(logical_path(f)[:-1]) not in moved_paths]


def new_logical(lp):
    return ["checks"] + lp


def map_path(lp):
    """A module path's new place: moved ones go under checks."""
    for k in range(len(lp), 0, -1):
        if tuple(lp[:k]) in moved_paths:
            return new_logical(lp)
    return lp


def new_file(f):
    return os.path.join(src, "checks", os.path.relpath(f, src))


# 1. Rewrite the moved files' super:: paths.
def rewrite(text, lp):
    out, inline = [], []  # inline: indents of open inline `mod x {` blocks
    for line in text.splitlines(keepends=True):
        stripped = line.rstrip("\n")
        while inline and re.match(rf"^{re.escape(inline[-1])}\}}\s*$", stripped):
            inline.pop()
            break
        depth = len(inline)

        def sup(m):
            k = m.group(0).count("super::")
            k_eff = k - depth
            if k_eff <= 0:
                return m.group(0)
            target = lp[: len(lp) - k_eff]
            target = map_path(target)
            return "crate::" + "".join(p + "::" for p in target) + ("" if True else "")

        line = re.sub(r"(?<![A-Za-z0-9_:])(?:super::)+", sup, line)
        m = re.match(r"^(\s*)(?:pub(?:\([a-z]+\))?\s+)?mod\s+[a-z_0-9]+\s*\{\s*$", stripped)
        if m:
            inline.append(m.group(1))
        out.append(line)
    return "".join(out)


texts = {f: open(f).read() for f in moving}
for f in moving:
    texts[f] = rewrite(texts[f], logical_path(f))

# 2. Remove the roots' declarations from their parents; collect them.
decls = {}  # root file -> (cfg lines, vis, name)
for f in roots:
    parent, name = decl_file_and_name(f, path_attr_children)
    lines = open(parent).read().splitlines(keepends=True)
    for i, l in enumerate(lines):
        m = DECL.match(l.rstrip("\n"))
        if m and m.group("name") == name:
            j = i
            while j > 0 and lines[j - 1].strip().startswith("#["):
                j -= 1
            cfg = [x.strip() for x in lines[j:i]]
            decls[f] = (cfg, name)
            del lines[j : i + 1]
            break
    else:
        raise SystemExit(f"no `mod {name};` in {parent}")
    open(parent, "w").write("".join(lines))

# 3. Move the files and write the checks tree's mod.rs files.
for f in moving:
    nf = new_file(f)
    os.makedirs(os.path.dirname(nf), exist_ok=True)
    subprocess.run(["git", "mv", f, nf], check=True, cwd=native)
    open(nf, "w").write(texts[f])


def ensure_decl(dir_path, name, cfg):
    """`pub mod name;` in dir_path/mod.rs (creating it, and its parents)."""
    mod_rs = os.path.join(dir_path, "mod.rs")
    if not os.path.exists(mod_rs):
        rel = os.path.relpath(dir_path, os.path.join(src, "checks"))
        open(mod_rs, "w").write(f"//! Checks of `crate::{rel.replace(os.sep, '::')}`, moved out of it (scripts/split/move-checks.py).\n\n")
        parent_dir = os.path.dirname(dir_path)
        ensure_decl(parent_dir, os.path.basename(dir_path), [])
    body = open(mod_rs).read()
    if not re.search(rf"^\s*pub mod {name};", body, re.M):
        body += "".join(c + "\n" for c in cfg) + f"pub mod {name};\n"
        open(mod_rs, "w").write(body)


for f in roots:
    cfg, name = decls[f]
    nf = new_file(f)
    ensure_decl(os.path.dirname(nf) if not nf.endswith("mod.rs") else os.path.dirname(os.path.dirname(nf)), name, cfg)

# 4. Rewrite paths to the moved modules across the app crate.
roots_lp = [logical_path(f) for f in roots]
for r_, _, fs in os.walk(src):
    for fn in fs:
        if not fn.endswith(".rs"):
            continue
        p = os.path.join(r_, fn)
        t = open(p).read()
        o = t
        for lp in roots_lp:
            old = "::".join(lp)
            new = "::".join(new_logical(lp))
            t = re.sub(rf"(?<![A-Za-z0-9_:])crate::{re.escape(old)}\b", f"crate::{new}", t)
            if p == os.path.join(src, "main.rs"):
                t = re.sub(rf"(?<![A-Za-z0-9_:]){re.escape(old)}::", f"{new}::", t)
        if t != o:
            open(p, "w").write(t)
print(f"moved {len(moving)} files: " + ", ".join(os.path.relpath(f, src) for f in moving))
