# Learn's role prompts: provenance

Built by `scripts/learn/build_prompts.py` from `prompts/src/*.md` (each role's template, then `common.md`) and the learner's html-explainer skill, whose sections are quoted verbatim where a template marks them.

- Skill: `~/.claude/skills/html-explainer/SKILL.md`, 116 lines, SHA-256 `813851bf771fc8d9919071167736360feb779cb7b5631308c226636d84c1ea7a`.
- `prompts/template/skeleton.html`: an explainer in the explainer format (docs/learn-explainer-format.md), written for Learn; SHA-256 `e86be8d5927710bdd04836a8b66ed0107fe3a2cc429420adcde3577855c1f836`.
- `prompts/template/evidence-fields.md`: what the question format gains as evidence (`learn::question`, `learn::history`; docs/learn-course-design.md, section 3), written for Learn's roles that write, check or grade questions; SHA-256 `1e0e792aa7bfba39cd8c41b3f2e3d853d4be841e37785c4e712289efe098e404`.
- `prompts/template/question-format.md`: the question format as an agent needs it (`learn::question`; docs/learn-questions.md has the app's side), for the roles that check questions or assemble tests; SHA-256 `487900fb28c689f26ae5a1e68f3e87ed71d0b438f2ff17de5378ccb2d17b0e1d`.
- `docs/learn-course-design.md` (sections inlined): SHA-256 `e31964717eac509c60eb3a02effb21c01d52782f81f9471fdb32cd445b9f8fd0`.
- `docs/learn-explainer-format.md` (sections inlined): SHA-256 `1a59661c730bd506b01ad37b4231f58d47c864582f823f646ec2d641d46cd0d6`.
- `docs/learn-visual-reference.md` (sections inlined): SHA-256 `d701b8ff6232dcf3c329f5172cfb4f1b8b4b6f40d0b20c42fb518209a767e776`.
- Edit the templates, not the built files; rerun the script after the skill or a template changes.
