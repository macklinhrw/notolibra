#!/usr/bin/env python3
"""Builds Learn's role prompts (native/crates/learn/prompts/*.md) from their
templates (prompts/src/*.md) and the learner's html-explainer skill.

Template markers, each alone on its line (its indentation is kept):
  {{skill:A-B}}  the skill's lines A to B, verbatim
  {{quote:A-B}}  the same lines as a block quote
  {{file:PATH}}  a file under prompts/ (prompts/template/: the explainer
                 skeleton, the questions' evidence fields), verbatim
  {{doc:PATH|FROM|TO}}  the repository document PATH from its heading
                 FROM up to (not including) its heading TO, headings one
                 level deeper, outside code blocks (the explainer format's
                 spec; the question format; the assignment atom's format
                 from docs/learn-course-design.md; the visual reference's
                 core, whose code blocks lose their `example` and `fragment`
                 tags)

The skill's path and SHA-256 are recorded in prompts/PROVENANCE.md, so a
change to the skill is visible; rerun this script to take it in.
Usage: scripts/learn/build_prompts.py [path to SKILL.md]
"""
import hashlib, pathlib, re, sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
PROMPTS = ROOT / "native/crates/learn/prompts"
SKILL = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else pathlib.Path.home() / ".claude/skills/html-explainer/SKILL.md")

skill_text = SKILL.read_text()
lines = skill_text.split("\n")
marker = re.compile(r"^(\s*)\{\{(skill|quote):(\d+)-(\d+)\}\}\s*$")
file_marker = re.compile(r"^(\s*)\{\{file:([^}]+)\}\}\s*$")
doc_marker = re.compile(r"^\{\{doc:([^|]+)\|([^|]+)\|([^}]+)\}\}\s*$")
TEMPLATE_SOURCES = {
    "template/skeleton.html": "an explainer in the explainer format (docs/learn-explainer-format.md), written for Learn",
    "template/evidence-fields.md": "what the question format gains as evidence (`learn::question`, `learn::history`; docs/learn-course-design.md, section 3), written for Learn's roles that write, check or grade questions",
    "template/question-format.md": "the question format as an agent needs it (`learn::question`; docs/learn-questions.md has the app's side), for the roles that check questions or assemble tests",
}
DOCS = set()

def expand(template: str) -> str:
    out = []
    for line in template.split("\n"):
        d = doc_marker.match(line)
        if d:
            path, start, end = d.group(1).strip(), d.group(2).strip(), d.group(3).strip()
            DOCS.add(path)
            doc = (ROOT / path).read_text().split("\n")
            a = doc.index(start)
            b = doc.index(end, a + 1)
            fence = None  # the open code fence: headings inside code blocks stay as written
            for text in doc[a:b]:
                bare = text.lstrip()
                run = len(bare) - len(bare.lstrip(bare[:1])) if bare[:1] in ("`", "~") else 0
                if run >= 3:
                    if fence is None:
                        fence = bare[:run]
                        # The visual reference tags its code blocks for the checks that draw them
                        # (```js example, ```js fragment); a reader gets the language alone.
                        for tag in (" example", " fragment"):
                            if text.rstrip().endswith(tag):
                                text = text.rstrip()[: -len(tag)]
                    elif bare.startswith(fence) and not bare[run:].strip():
                        fence = None
                    out.append(text)
                    continue
                out.append("#" + text if text.startswith("#") and fence is None else text)
            continue
        f = file_marker.match(line)
        if f:
            indent, path = f.group(1), f.group(2).strip()
            text = (PROMPTS / path).read_text().rstrip("\n")
            out.extend(indent + t if t else "" for t in text.split("\n"))
            continue
        m = marker.match(line)
        if not m:
            out.append(line)
            continue
        indent, kind, a, b = m.group(1), m.group(2), int(m.group(3)), int(m.group(4))
        assert 1 <= a <= b <= len(lines), f"lines {a}-{b} outside the skill ({len(lines)} lines)"
        for text in lines[a - 1:b]:
            if kind == "quote":
                text = "> " + text if text else ">"
            out.append(indent + text if text else indent.rstrip() + ("" if kind == "skill" else ""))
    return "\n".join(out)

common = expand((PROMPTS / "src/common.md").read_text()).rstrip() + "\n"
for template in sorted((PROMPTS / "src").glob("*.md")):
    if template.name == "common.md":
        continue
    body = expand(template.read_text()).rstrip() + "\n"
    (PROMPTS / template.name).write_text(body + "\n" + common)
    print("wrote", template.name)

digest = hashlib.sha256(skill_text.encode()).hexdigest()
(PROMPTS / "PROVENANCE.md").write_text(
    "# Learn's role prompts: provenance\n\n"
    "Built by `scripts/learn/build_prompts.py` from `prompts/src/*.md` (each role's template, then `common.md`) and the learner's html-explainer skill, whose sections are quoted verbatim where a template marks them.\n\n"
    f"- Skill: `~/.claude/skills/html-explainer/SKILL.md`, {len(lines)} lines, SHA-256 `{digest}`.\n"
    + "".join(f"- `prompts/{path}`: {source}; SHA-256 `{hashlib.sha256((PROMPTS / path).read_bytes()).hexdigest()}`.\n" for path, source in TEMPLATE_SOURCES.items())
    + "".join(f"- `{path}` (sections inlined): SHA-256 `{hashlib.sha256((ROOT / path).read_bytes()).hexdigest()}`.\n" for path in sorted(DOCS))
    + "- Edit the templates, not the built files; rerun the script after the skill or a template changes.\n"
)
print("skill sha256", digest)
