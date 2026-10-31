# Learn's role prompts: provenance

Built by `scripts/learn/build_prompts.py` from `prompts/src/*.md` (each role's template, then `common.md`) and the learner's html-explainer skill, whose sections are quoted verbatim where a template marks them.

- Skill: `~/.claude/skills/html-explainer/SKILL.md`, 116 lines, SHA-256 `813851bf771fc8d9919071167736360feb779cb7b5631308c226636d84c1ea7a`.
- `prompts/template/skeleton.html`: an explainer in the explainer format (docs/learn-explainer-format.md), written for Learn; SHA-256 `e86be8d5927710bdd04836a8b66ed0107fe3a2cc429420adcde3577855c1f836`.
- `docs/learn-explainer-format.md` (sections inlined): SHA-256 `60497fab243bb087e88803c9c70e9cc3e5dba54f1b115bb2e29cf3db3dbd9c34`.
- `docs/learn-questions.md` (sections inlined): SHA-256 `caac524dce3db35aaa7bbfcec8b02695041cb119d730634158e406237c359b12`.
- Edit the templates, not the built files; rerun the script after the skill or a template changes.
