#!/usr/bin/env python3
"""Makes `pub` the items a crate boundary or a moved check now reaches from
outside their module: reads `cargo check`'s privacy errors (E0603 private
item, E0624 private method, E0616/E0451 private field) and edits each
definition, repeating until none is left. Only definitions inside native/crates.

  widen.py -p <package> [-p …]     (CARGO_BUILD_JOBS is respected)
"""
import json, os, re, subprocess, sys
here = os.path.dirname(os.path.abspath(__file__))
native = os.path.abspath(os.path.join(here, "..", ".."))
args = ["cargo", "check", "--message-format=json", "--tests"] + sys.argv[1:]
ITEM = re.compile(r"^(?P<lead>\s*)(?P<vis>pub(?:\((?:crate|super|self|in [^)]*)\))?\s+)?(?P<rest>(?:(?:async|const|unsafe|extern(?:\s+\"[^\"]*\")?)\s+)*(?:fn|struct|enum|const|static|type|trait|mod|union|use|macro_rules!)\b.*)$")


def diagnostics():
    out = subprocess.run(args, cwd=native, capture_output=True, text=True)
    for line in out.stdout.splitlines():
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        if msg.get("reason") == "compiler-message":
            yield msg["message"]


def spans(m):
    for s in m.get("spans", []):
        yield s
    for c in m.get("children", []):
        yield from spans(c)


def make_pub(file, line_no):
    path = os.path.join(native, file) if not os.path.isabs(file) else file
    if "/crates/" not in path or "/vendor/" in path:
        return False
    lines = open(path).read().split("\n")
    i = line_no - 1
    # The span may point at the name; the item's keyword line is this one or just above (attributes, docs).
    for j in range(i, max(i - 3, -1), -1):
        m = ITEM.match(lines[j])
        if m:
            if m.group("vis") and m.group("vis").strip() == "pub":
                return False
            lines[j] = m.group("lead") + "pub " + m.group("rest")
            open(path, "w").write("\n".join(lines))
            return True
    return False


def field_pub(struct, field):
    """`pub` on `field` of every `struct <struct>` in native/crates."""
    done = False
    for root, dirs, files in os.walk(os.path.join(native, "crates")):
        dirs[:] = [d for d in dirs if d != "target"]
        for f in files:
            if not f.endswith(".rs"):
                continue
            p = os.path.join(root, f)
            t = open(p).read()
            m = re.search(rf"\bstruct\s+{re.escape(struct)}\b[^{{;(]*\{{", t)
            if not m:
                continue
            start = m.end()
            depth, k = 1, start
            while k < len(t) and depth:
                depth += {"{": 1, "}": -1}.get(t[k], 0)
                k += 1
            body = t[start:k]
            new = re.sub(rf"(?m)^(\s*)(?:pub(?:\([a-z]+\))?\s+)?({re.escape(field)}\s*:)", r"\1pub \2", body, count=1)
            if new != body:
                open(p, "w").write(t[:start] + new + t[k:])
                done = True
    return done


for round_ in range(30):
    changed = 0
    errors = 0
    seen = set()
    for m in diagnostics():
        if m.get("level") != "error":
            continue
        errors += 1
        code = (m.get("code") or {}).get("code")
        text = m.get("message", "")
        if code in ("E0603", "E0624", "E0364", "E0365"):
            own = [s for s in m.get("spans", []) if not s.get("is_primary")]
            notes = [s for c in m.get("children", []) for s in c.get("spans", [])]
            for s in own + notes:
                key = (s["file_name"], s["line_start"])
                if key in seen:
                    continue
                seen.add(key)
                if make_pub(s["file_name"], s["line_start"]):
                    changed += 1
        elif code in ("E0616", "E0451"):
            fm = re.search(r"field `([^`]+)` of (?:struct|union) `([^`<]+)", text)
            if fm and (fm.group(2), fm.group(1)) not in seen:
                seen.add((fm.group(2), fm.group(1)))
                if field_pub(fm.group(2).split("::")[-1], fm.group(1)):
                    changed += 1
    print(f"round {round_ + 1}: {errors} errors, {changed} definitions made pub")
    if not changed:
        break
