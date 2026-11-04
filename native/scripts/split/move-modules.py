#!/usr/bin/env python3
"""Move top-level modules of the app crate into another crate of the workspace.

Used for the app crate split (November 2026; native/README.md → Crates).

  move-modules.py --crate <package> --dir <crates/path> [--assets <dir> ...] [--check] module ...

What it does:
  - `git mv`s src/<module>.rs and/or src/<module>/ into <dir>/src/;
  - declares them in <dir>/src/lib.rs (`pub mod`), keeping any #[cfg] line,
    and replaces `mod <module>;` in the app's main.rs with `use <package>::<module>;`,
    so the app's `crate::<module>::…` paths keep resolving;
  - imports, at the new crate's root, every module the moved code reaches
    through `crate::` that lives in another crate (from owners.json), so the
    moved code's own `crate::…` paths keep resolving too; a module still in
    the app crate is a dependency pointing the wrong way, and stops the move;
  - makes `pub(crate)` items `pub`, and `pub(super)` items of the moved
    modules' root files `pub` (at a module root that meant the whole crate);
  - rewrites relative include_str!/include_bytes! paths for the new location
    (moving the --assets folders, relative to the app crate, along);
  - writes <dir>/Cargo.toml with the app's dependencies the moved code names,
    plus the crates it imports from, and adds the crate to the workspace and
    to the app's dependencies.

--check reports what would be imported and what blocks the move, and changes nothing.
"""

import argparse
import json
import os
import re
import subprocess
import sys
import tomllib

NATIVE = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
APP = os.path.join(NATIVE, "crates", "app")
APP_SRC = os.path.join(APP, "src")
OWNERS = os.path.join(os.path.dirname(__file__), "owners.json")
CRATE_REF = re.compile(r"\bcrate::([a-z_][a-z_0-9]*)")
INCLUDE = re.compile(r'(include_(?:str|bytes)!\(\s*")([^"]+)("\s*\))')


def owners():
    if os.path.exists(OWNERS):
        return json.load(open(OWNERS))
    return {}


def module_paths(src, module):
    paths = []
    for p in (os.path.join(src, module + ".rs"), os.path.join(src, module)):
        if os.path.isfile(p) or (os.path.isdir(p) and any(files for _, _, files in os.walk(p))):
            paths.append(p)
    return paths


def rust_files(paths):
    for p in paths:
        if os.path.isdir(p):
            for root, _, files in os.walk(p):
                for f in files:
                    if f.endswith(".rs"):
                        yield os.path.join(root, f)
        elif p.endswith(".rs"):
            yield p


def strip_comments(text):
    return "\n".join(l for l in text.splitlines() if not l.lstrip().startswith("//"))


def app_modules():
    text = open(os.path.join(APP_SRC, "main.rs")).read()
    return re.findall(r"^\s*(?:pub\s+)?mod\s+([a-z_0-9]+)\s*;", text, re.M)


def main_decl(module):
    """(cfg lines, decl line) of `mod module;` in main.rs."""
    lines = open(os.path.join(APP_SRC, "main.rs")).read().splitlines()
    for i, l in enumerate(lines):
        if re.match(rf"^\s*(pub\s+)?mod\s+{module}\s*;", l):
            j = i
            while j > 0 and lines[j - 1].strip().startswith("#["):
                j -= 1
            return lines[j:i], i
    return None, None


def toml_value(v):
    if isinstance(v, str):
        return json.dumps(v)
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, list):
        return "[" + ", ".join(toml_value(x) for x in v) + "]"
    if isinstance(v, dict):
        return "{ " + ", ".join(f"{k} = {toml_value(x)}" for k, x in v.items()) + " }"
    return str(v)


def dep_line(name, spec, base_from, base_to):
    if isinstance(spec, dict) and "path" in spec:
        spec = dict(spec)
        spec["path"] = os.path.relpath(os.path.normpath(os.path.join(base_from, spec["path"])), base_to)
    return f"{name} = {toml_value(spec)}"


def names_used(text, dep):
    ident = dep.replace("-", "_")
    return re.search(rf"(?:(?<![A-Za-z0-9_:])|(?<![A-Za-z0-9_])::){re.escape(ident)}::", text) or re.search(rf"\buse\s+{re.escape(ident)}\b", text) or re.search(rf"\bextern\s+crate\s+{re.escape(ident)}\b", text)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--crate", required=True)
    ap.add_argument("--dir", required=True, help="crate folder, relative to native/")
    ap.add_argument("--assets", action="append", default=[], help="asset folder relative to the app crate, moved along")
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--allow", action="append", default=[], help="app modules the moved code may still name (left for a later step)")
    ap.add_argument("modules", nargs="+")
    args = ap.parse_args()

    dest = os.path.join(NATIVE, args.dir)
    dest_src = os.path.join(dest, "src")
    ident = args.crate.replace("-", "_")
    own = owners()
    in_app = set(app_modules())
    moving = set(args.modules)
    missing = [m for m in moving if m not in in_app]
    if missing:
        sys.exit(f"not app modules: {missing}")

    files = list(rust_files(p for m in args.modules for p in module_paths(APP_SRC, m)))
    text = {f: open(f).read() for f in files}
    refs = {}
    for f, t in text.items():
        for m in CRATE_REF.findall(strip_comments(t)):
            if m not in moving:
                refs.setdefault(m, set()).add(os.path.relpath(f, APP_SRC))
    # Modules already in this crate (an earlier move) resolve as they are.
    existing = set()
    lib = os.path.join(dest_src, "lib.rs")
    if os.path.exists(lib):
        existing = set(re.findall(r"^\s*pub\s+mod\s+([a-z_0-9]+)\s*;", open(lib).read(), re.M))
    imports, blocked = {}, {}
    for m, where in sorted(refs.items()):
        if m in existing:
            continue
        if m in own and own[m] != args.crate:
            imports[m] = own[m]
        elif m in in_app and m not in args.allow:
            blocked[m] = sorted(where)
        elif m in in_app:
            pass
        else:
            # Not a module (a root item such as a function in main.rs), or unknown.
            blocked[m] = sorted(where)
    print(f"{len(files)} files, {sum(t.count(chr(10)) for t in text.values())} lines")
    print("imports from other crates:", ", ".join(f"{m} ({c})" for m, c in sorted(imports.items())) or "none")
    if blocked:
        print("blocked by references to the app crate:")
        for m, where in blocked.items():
            print(f"  crate::{m}: {', '.join(where[:6])}{' …' if len(where) > 6 else ''}")
    if args.check:
        return
    if blocked:
        sys.exit("not moved")

    # 1. Move the files.
    os.makedirs(dest_src, exist_ok=True)
    moves = []
    for m in args.modules:
        for p in module_paths(APP_SRC, m):
            target = os.path.join(dest_src, os.path.basename(p))
            subprocess.run(["git", "mv", p, target], check=True, cwd=NATIVE)
            moves.append((p, target))
    for a in args.assets:
        src_a, dst_a = os.path.join(APP, a), os.path.join(dest, a)
        os.makedirs(os.path.dirname(dst_a), exist_ok=True)
        subprocess.run(["git", "mv", src_a, dst_a], check=True, cwd=NATIVE)

    def new_path(old):
        for a, b in moves:
            if old == a or old.startswith(a + os.sep):
                return b + old[len(a):]
        return old

    def asset_new(abs_target):
        for a in args.assets:
            src_a = os.path.join(APP, a)
            if abs_target == src_a or abs_target.startswith(src_a + os.sep):
                return os.path.join(dest, a) + abs_target[len(src_a):]
        return abs_target

    # 2. Rewrite the moved files.
    roots = {os.path.join(dest_src, m + ".rs") for m in args.modules} | {os.path.join(dest_src, m, "mod.rs") for m in args.modules}
    for old, t in text.items():
        new = new_path(old)
        out = t.replace("pub(crate)", "pub")
        if new in roots:
            out = re.sub(r"\bpub\(super\)", "pub", out)

        def fix_include(match):
            rel = match.group(2)
            if rel.startswith("/") or "$" in rel:
                return match.group(0)
            target = os.path.normpath(os.path.join(os.path.dirname(old), rel))
            target = asset_new(target)
            return match.group(1) + os.path.relpath(target, os.path.dirname(new)) + match.group(3)

        out = INCLUDE.sub(fix_include, out)
        open(new, "w").write(out)

    # 3. lib.rs: modules and root imports.
    if not os.path.exists(lib):
        open(lib, "w").write(f"//! {args.crate}: modules split out of the app crate (native/README.md → Crates).\n\n")
    body = open(lib).read()
    for m in args.modules:
        cfg, _ = main_decl(m)
        body += "".join(c + "\n" for c in (cfg or [])) + f"pub mod {m};\n"
    if imports:
        body += "\n" + "".join(f"#[allow(unused_imports)]\nuse {c.replace('-', '_')}::{m};\n" for m, c in sorted(imports.items()))
    open(lib, "w").write(body)

    # 4. main.rs: `mod m;` → `use crate_name::m;`
    main_rs = os.path.join(APP_SRC, "main.rs")
    lines = open(main_rs).read().splitlines()
    for m in args.modules:
        _, i = main_decl(m)
        lines[i] = re.sub(rf"(pub\s+)?mod\s+{m}\s*;", f"use {ident}::{m};", lines[i])
        open(main_rs, "w").write("\n".join(lines) + "\n")

    # 5. Cargo.toml for the crate.
    manifest = tomllib.load(open(os.path.join(APP, "Cargo.toml"), "rb"))
    all_text = "\n".join(text.values())
    deps = {}
    for name, spec in manifest.get("dependencies", {}).items():
        if names_used(all_text, name) or name == "gpui-kit":
            deps[name] = spec
    target_deps = {}
    for tgt, tbl in manifest.get("target", {}).items():
        for name, spec in tbl.get("dependencies", {}).items():
            if names_used(all_text, name):
                target_deps.setdefault(tgt, {})[name] = spec
    cargo = os.path.join(dest, "Cargo.toml")
    existing_manifest = tomllib.load(open(cargo, "rb")) if os.path.exists(cargo) else None
    if existing_manifest:
        for name, spec in existing_manifest.get("dependencies", {}).items():
            deps.setdefault(name, spec)
            if isinstance(spec, dict) and "path" in spec:
                deps[name] = dict(spec, path=os.path.relpath(os.path.normpath(os.path.join(dest, spec["path"])), APP))
        for tgt, tbl in existing_manifest.get("target", {}).items():
            for name, spec in tbl.get("dependencies", {}).items():
                target_deps.setdefault(tgt, {}).setdefault(name, spec)
    for m, c in imports.items():
        crate_dir = own.get(f"@dir:{c}")
        deps[c] = {"path": os.path.relpath(os.path.join(NATIVE, crate_dir), APP)}
    lines = [
        "[package]",
        f'name = "{args.crate}"',
        'version = "0.1.0"',
        "edition.workspace = true",
        "publish.workspace = true",
        "",
        "[dependencies]",
    ]
    lines += [dep_line(n, s, APP, dest) for n, s in sorted(deps.items())]
    for tgt, tbl in sorted(target_deps.items()):
        lines += ["", f"[target.'{tgt}'.dependencies]"] + [dep_line(n, s, APP, dest) for n, s in sorted(tbl.items())]
    open(cargo, "w").write("\n".join(lines) + "\n")

    # 6. Workspace member and the app's dependency.
    ws = os.path.join(NATIVE, "Cargo.toml")
    wt = open(ws).read()
    member = os.path.relpath(dest, NATIVE)
    if f'"{member}"' not in wt:
        wt = re.sub(r"(members\s*=\s*\[)", rf'\1"{member}", ', wt, count=1)
        open(ws, "w").write(wt)
    app_manifest = os.path.join(APP, "Cargo.toml")
    at = open(app_manifest).read()
    if not re.search(rf"^{re.escape(args.crate)}\s*=", at, re.M):
        at = at.replace("[dependencies]\n", f"[dependencies]\n{args.crate} = {{ path = \"{os.path.relpath(dest, APP)}\" }}\n", 1)
        open(app_manifest, "w").write(at)

    # 7. Owners.
    for m in args.modules:
        own[m] = args.crate
    own[f"@dir:{args.crate}"] = os.path.relpath(dest, NATIVE)
    json.dump(own, open(OWNERS, "w"), indent=1, sort_keys=True)
    print(f"moved {', '.join(args.modules)} to {args.crate}")


if __name__ == "__main__":
    main()
