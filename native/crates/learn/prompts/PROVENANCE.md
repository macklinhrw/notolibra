# Learn's role prompts: provenance

Built by `scripts/learn/build_prompts.py` from `prompts/src/*.md` (each role's template, then `common.md`) and the learner's html-explainer skill, whose sections are quoted verbatim where a template marks them.

- Skill: `~/.claude/skills/html-explainer/SKILL.md`, 116 lines, SHA-256 `813851bf771fc8d9919071167736360feb779cb7b5631308c226636d84c1ea7a`.
- `prompts/template/skeleton.html`: an explainer in the explainer format (docs/learn-explainer-format.md), written for Learn; SHA-256 `e86be8d5927710bdd04836a8b66ed0107fe3a2cc429420adcde3577855c1f836`.
- `prompts/template/evidence-fields.md`: what the question format gains as evidence (`learn::question`, `learn::history`; docs/learn-course-design.md, section 3), written for Learn's roles that write, check or grade questions; SHA-256 `0dec1874ef9269462c19ffd2f4630f110fc5bc094a57c9caeb7fcf7190907ec0`.
- `docs/learn-course-design.md` (sections inlined): SHA-256 `cce4944ebeffaea32d2b9ed07c9f9aea7d50e9fc8223d90fbbe9e6d8cb75de48`.
- `docs/learn-explainer-format.md` (sections inlined): SHA-256 `2c0f31e5ae5223d6ac991381c8d9618c3073cf1bacda8e8773ec71d45b8f3329`.
- `docs/learn-questions.md` (sections inlined): SHA-256 `b925249e8f594deb58b99830866796f28f89f9dc89f2c816c8e9c38929fb1a36`.
- Edit the templates, not the built files; rerun the script after the skill or a template changes.
