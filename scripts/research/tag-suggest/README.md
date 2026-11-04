# Note suggestions: offline tuning

Measures the note suggestions (`native/crates/note_model/src/suggest.rs`, `native/crates/app/src/note_suggest/`) against Macklin's own vault before anything changes in the app. Both scripts only read the vault. `out/` is gitignored because it quotes notes.

- `eval.py VAULT`: leave-one-out tag ranking. Hides each note's tags, ranks every vault tag for it, and reports where the hidden ones land: today's `rank_tags` (ported), word associations, tag profiles (tf-idf cosine to the summed notes carrying each tag) and nearest notes. Takes about 2.5 minutes.
- `lab.py VAULT prepare|ask|sheet|score`: the whole suggestion, old against new, on 20 Inbox notes. `prepare` builds today's prompt and the revised one in two conditions (tags hidden; tags on), `ask` sends them through `claude -p --model haiku` as the app does (cached in `out/answers/`), `sheet` writes `out/grading.md`, and `score` reports tag picks and, once the sheet is ticked, related-note precision.

## Findings, November 3, 2026

Vault: 6,576 notes, 1,882 tags, 390 of them on 3 notes or more.

**Tags: tag profiles fix the missing habit tags.** Leave-one-out, ranks of hidden tags:

| | `#second-brain` in top 5 | Inbox notes' tags in top 5 | median rank |
|---|---|---|---|
| today's `rank_tags` | 1 of 14 | 12% | 48 |
| word associations | 1 of 14 | 6% | 71 |
| tag profiles | 9 of 14 | 45% | 7 |
| today's + profiles ×20 | 8 of 14 | 44% | 8 |

Word associations ("notolibra" means `second-brain`) failed because most `second-brain` notes never name the app: they discuss applets, panes and tabs. Comparing the whole note to each tag's notes works. Adding today's signals at equal weight hurts, because popularity and "on related notes" outweigh the profile. The journal template's weekday and month words had to be ignored.

**Through the model** (`lab.py`, 20 Inbox notes, tags hidden, `haiku`):

| | picks right | of the note's tags found | `second-brain` found |
|---|---|---|---|
| today | 14 of 89 (16%) | 31% | 0 of 8 |
| revised | 20 of 98 (20%) | 44% | 5 of 8 |

The model nearly always returns 5 tags, while Macklin's Inbox notes carry 1 to 3. Both prompts pad with broad tags (`projects`, `ideas`). Next: say how many tags this user usually gives a note.

**Related notes: three bugs in today's candidates.**

1. Tags count as links, so a page for one of the note's own tags gets "this note links to it" (3, the largest single score) and tops the list. Of the 164 pages used as tags, 137 have under 20 words.
2. One-word everyday titles count as "this note names it" (`answers`, `idea`, `this`, `class`), filling the list with unrelated pages.
3. Excerpts are often a `related:: [[date]]` property line, so the model sees nothing of the page.

The revised candidates leave out pages the note already tags and drop empty pages. They score other tag pages lower the less is written on them (×0.15 under 50 words), match only distinctive titles, and find notes by whole-note similarity. Each candidate is labelled with its kind and length ("written note, 640 words", "tag page (tagged on 14 notes), 3 words").

**Related notes, graded by Macklin** (November 3, 2026; 19 of the 20 notes graded, 83 of 84 ticks read; the editor collapsed the sheet's double spaces and escaped `_`, which `score` now allows for):

| | picks good | tag pages picked |
|---|---|---|
| today, tags on | 20 of 68 (29%) | 28 |
| revised, tags on | 50 of 79 (63%) | 0 |
| today, tags hidden | 6 of 49 (12%) | 20 |
| revised, tags hidden | 48 of 76 (63%) | 0 |

Good pages among the first 5 candidates the model sees: 6 today, 45 revised (top 10: 12 against 58).

What he ticked: written notes 69 of 190 shown; dated-title notes (`2026-10-29 Explainer …`) 8 of 16; daily notes 5 of 15; tag pages 0 of 66, including the long ones (`FSRS` at 933 words, `Ideas` at 2,407). His distinction is absolute in practice: a page other notes use as a tag is never a related note, however much is written on it. The revised ranking only lowered them.

Where the revised picks still miss: the model sometimes picks nothing ("best in the world": 0 picked, 6 good on the list), and near-duplicates from the same day were not wanted for each other (`202610301022` and `Reader Header and Progress Bar`).

**A third prompt** (`lab.py prepare3`, tags hidden, tag pages left out): telling the model the user gives unique notes 1 to 3 tags made its tag picks more precise (17 right of 60, 28%, against 20 of 98) for slightly fewer found (38% against 44%; `second-brain` 4 of 8). Related picks stayed level (50 good of 85, 5 of them not on the sheet). The app took the tag-count line and kept the graded related wording.

**In the app since November 3, 2026** (`note_model::suggest`, `vault_index` record words, `app/src/note_suggest/mod.rs`): tag profiles, the new candidates without tag pages, excerpts, labels and the prompt with the tag habit. On the real vault the word index and candidates take about 90 ms a request, and "Reader Header and Progress Bar" gets `second-brain` first with its tags hidden.

## Speed, November 3, 2026

A suggestion took 6–9 s. Gathering it in the app (word index, candidates, tags, prompt) takes about 130 ms on the vault, the word index 100 ms of that; starting `claude -p` about 1 s. The rest was Haiku 5.5 thinking: about 1,000–1,500 thinking tokens for a 100-token answer, even with thinking turned off (`alwaysThinkingEnabled`, `MAX_THINKING_TOKENS=0`). `--effort low` alone saved little; Haiku 4.5 was far slower (Claude Code turns thinking on for it: 29–75 s).

What works is `--effort low` plus a line added to the system prompt (`chat_runtime::titles::ONE_SHOT`): "Answer at once: this is a quick, low-stakes request. Do not deliberate; pick from the lists given, if any, and call StructuredOutput immediately." Thinking drops to none or a few hundred tokens and a suggestion takes 1.5–5 s. `lab.py ask` asks the v3 prompts this way too (`ver` new3fast, answers `<id>-fast.json`):

| | tag picks right | tags found | related picks good |
|---|---|---|---|
| new3 | 17 of 60 (28%) | 38% | 50 of 86 (58%) |
| new3, quick | 15 of 62 (24%) | 33% | 50 of 80 (62%) |

Within the run-to-run spread of 20 notes (a wording without "pick from the lists given" scored 25% and 54%). The app's Claude default is now `haiku` at low effort, with the line, for chat titles too.

## Still to do

- Cold start: a tag on fewer than 3 notes borrows its tag page's text, name and aliases for its profile.
- Dismissals: once `.second-brain/suggestion-feedback.jsonl` has enough lines, lower a tag or note dismissed on similar notes (a negative profile), and measure it here.
