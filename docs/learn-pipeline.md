# Learn: the lesson pipeline and its agents

Status: **phases 1 and 2 built, October 29–30, 2026; phase 3's events, decisions with Undo and evidence from conversation built November 2, 2026, with the course redesign** ([Learn: lessons shaped like courses](learn-course-design.md), which changes the roles, tools, stages and events below; marked "November 2" where it does). Review recommendations are recorded as decisions but not yet carried out by a tool (milestone 2 of [Learn applet](learn.md)). It covers making a lesson with agents, and the loop that keeps teaching once the lesson exists.

November 10, 2026: the prompts were cleaned up after [a review of the tutor, its agents and their prompts](research/learn-pipeline-review.md); the notes marked "November 10" below say what changed. The three events the app never sent are no longer in the tutor's prompt.

The next design (November 2, 2026; not built) changes how lessons are planned: the researcher records each course's structure and grading, the curriculum agent plans backwards from assignments, a new assignment builder writes assignment atoms, questions are written and coded answers first, the diagnostic becomes a placement that counts, and the tutor gains assignment grading, re-checks and course adjustment. See [Learn: lessons shaped like courses](learn-course-design.md#8-planning-a-lesson).

## What Macklin asked for

October 29, 2026:

- **Built on the chat applet:** "the chat applet backbone is what drives the LLM, and also gives us convenience of how to display things like subagents, we should re-use parts/the same interface."
- **Its own storage:** "idea is driven by same engine: don't share same storage (lesson chats/logs -> won't appear in chat applet)."
- **Content from the html-explainer skill:** "as closely, almost verbatim use my html explainer skill as the basis, but we want to expand it and split it up". The skill is `~/.claude/skills/html-explainer/SKILL.md`.
- **Agent roles:**
  - "we will be driven by subagents, the main agent is now just the orchestrator";
  - "The researcher becomes a subagent, and we have a separate prompt for it to look at, the content creation, etc.: each step from the flow described in the note."
- **Open questions he raised:**
  - "what is the timing after all the initial steps, to creating a new quiz";
  - "how feedback influences the model choosing whether to continue as planned or create new atoms";
  - "tools to recommend review of previous atoms, etc: all the details from the note".

Macklin's answers to the four design questions, the same day:

1. **Changes to the plan are automatic.** The tutor applies every change itself. Each change is logged with its reason and can be undone.
2. **The tutor chat is a popup above the bottom bar,** like the Progress panel, and closed by default.
3. **Quizzes are written ahead of time,** "based on a research pool of questions or we directly use human-created questions, kind of like the pathfinder paper, and we can expand that pool as needed (tiny link to source attribution/note for each question; not distracting)". The paper is PathBuilder (below).
4. **One model for tutors:** Settings → Chat → Tutor model, with its effort and other options (the same as new chats until set). A lesson's tutor chats start on it, and every subagent uses its tutor chat's settings. Lessons don't record a model (November 11, 2026; Macklin chose that lessons, old ones included, follow the setting; a `model` property written before is ignored).

The vault note (`00-09 Meta/01 Inbox/202610280224 - building an adaptive teaching system.md`) gives the flow:

1. disambiguate the goal;
2. research sources;
3. map content areas;
4. map them to Bloom levels;
5. write the learning objectives and their sequence graph;
6. create the atoms;
7. **HALT** for a diagnostic;
8. rebuild the graph from its results;
9. make explainers one at a time as the learner reaches each skill;
10. after each explainer, a quiz; then the loop until mastery.

## Research it rests on

The papers are in Macklin's vault, under `20-29 Projects/22 Research/22.01 Artificial Intelligence/sources/`. Page numbers are the transcripts' `# PDF page` markers.

- **PathBuilder** (Arana et al., ACL 2026 demo; "the Pathfinder paper" in the note). It builds diagnostic and post-tests from an expert-validated bank: 17,758 items drawn from "high-stakes examinations and institutional test banks" (p3, p5).
  - **Tags:** every item is tagged (microtopic, Bloom level, difficulty).
  - **Generated variants:** LLM variants of a seed question "must preserve: Topic t, Target Bloom's level b, and Difficulty level d". In the paper's words the LLM is "a structured transformer of expert knowledge, rather than as an unconstrained content creator" (p3).
  - **Judge loop:** generated lessons pass an LLM-as-a-Judge scoring correctness and grounding. Content that fails is repaired from the judge's feedback before any student sees it (p4).
  - **Progression:** a learner moves to the next Bloom level by passing the post-test (p3).
- **TeachCraft** ("From Knowing to Teaching", ACL 2026). It splits lesson making into Explorer (intent tagging), Planner (objectives ordered by Bloom level) and Generator. Removing the schema or the planning hurt most (losing 95% and 92% of comparisons), so "how content is organized and unified matters more than what content is selected" (p7).
  - **Six intents:** Content, Prerequisite, Supplementary, Application, Assessment and Style (Table 6, p16). The html-explainer skill uses the same six. **Assessment ranges ("exams, problem sets, quiz banks") are where the question pool comes from.** Prerequisite ranges are "referenced, not re-taught".
  - **Coherence rules:** every quiz question refers to the explainer section and objective it tests, and later quizzes "should not be easier than earlier ones targeting the same cognitive level" (p5, p16).
  - **Not adaptive:** it lists feedback-driven adaptation as future work (p8).
- **ScaffoldLM** (planning-guided tutoring with assessment-driven memory, ACL 2026).
  - **Turn loop:** each turn runs Assess, then Act, then Track, then Record. The learner's response is classified into a fixed set of states, and each state has a fixed move (Table 1, p5).
  - **Diagnosis:** it works because the tutor "explicitly compares the learner's response against the planned target" (p7). An unverified plan's answers dropped accuracy from 0.96 to 0.35 (p16).
  - **Verifier checklist:** final answer, step alignment, coverage and granularity, and no early giveaway (p20).
  - **Prompting alone isn't enough:** it "cannot constrain strong models" not to give answers away (p7).
- **PATS** (EACL 2026 Findings). It plans, then responds.
  - **Plan:** a strategy chosen from a described menu, with a plan of at most 50 words and an expected size (p5, p20–22).
  - **Collapse warning:** LLMs collapse onto one default move ("consistently chose only Scaffolding", p7), so the moves made are worth logging and watching.

## Architecture

### Same engine, separate store

Learn runs agents with the chat applet's engine: `ChatService`, `ChatEngine`, the Codex and Claude Code drivers, the session actors, approvals, questions, subagents and the work log. The differences:

- **A second hub, the Learn hub.** `crate::chat` keeps hubs per vault *and space*: Chat (as now) or Learn.
  - **Store:** the Learn hub opens its `ChatService` on `<support>/learn` instead of `<support>`, so its chats live in `<support>/learn/chats/<vault hash>/`.
  - **Not in the Chat applet:** its chats never appear in the Chat applet's list or search, and none of the Chat applet's chats appear in Learn.
  - **Not run there:** the Electron import and the chat search index don't run in it.
- **The vault keeps what lasts.** Chats are working logs. Everything a lesson keeps (sources, the content map, the curriculum, the question pool, atoms, explainers, tests and decisions) is Markdown in its folder, so the lesson survives without its chats.
- **One tutor chat per lesson.** The lesson note records it (`tutor: <chat id>`).
  - **Started:** with the lesson, at the lesson's model and permissions.
  - **Subagents:** every subagent is a chat the tutor started (`delegatedFrom`). The tutor's details card, its agent rows and the line of running work show them exactly as in Chat, and a click opens an agent's chat read-only.

- **Closing the app mid-work** (October 30, 2026; Macklin: "when the app is closed while a tutor thread is still doing active work, when the app is restarted it should 1) be resume-able from where it left off easily and 2) auto-resume by itself").
  - **On quit:** sessions end, but a chat's stored status still says it was working.
  - **On the next start:** a workspace opening reads the Learn store off the UI thread (`learn::agents::wake_closed`). If any chat was working, the Learn hub starts with no Learn pane open.
  - **The hub:** it sends each such chat, tutor or agent, a `resumed` app event once it loads (`resume_closed`), in the same provider session (`--resume`). The event says to check what was already done before redoing anything.
  - **Agents:** an agent's resume reaches the engine before its tutor hears it stopped, so the tutor isn't woken for it.
  - **By hand:** any chat cut off this way, in Learn or the Chat applet, shows a "Cut off when Notolibra closed" banner on its composer with **Continue** (`chat/pane/closed.rs`; `ThreadRecord::closed_mid_reply`).
  - **The Chat applet's chats:** they don't resume by themselves. Continue sends "Continue where you left off."

### No chat is the tutor (decided November 10, 2026)

Macklin, on the review's finding that side chats acted as second tutors: "i don't want a 'god thread' that the tutor operates in, we should have context that gets refreshed (new threads) and a persistent way to reference any important information that needs to survive thread restarts; any thread should be able to be a new tutor".

So the tutor is a role, not a chat. A chat is working memory, replaced when it grows long; what lasts is in the lesson's folder, and any chat that reads it can carry on. This replaces "one tutor chat per lesson" above as the design, though the app still works that way.

- **The lasting record** a new chat reads:
  - `lesson_status` (the computed state);
  - `Decisions.md` (changes to the plan, with reasons);
  - `Evidence.md` (evidence and help from conversation);
  - **`Tutor notes.md`** (new): what nothing else records. It is one short note with four sections: `## Learner` (background, wants, what they don't want), `## Agreements` (what was settled about how the course runs), `## In progress` (agents started, promises made, what waits on the learner) and `## Open` (proposals, questions, things to watch). Entries are dated lines, removed when done. It is `type: tutor-notes`, which the lesson scan ignores, and the learner can read and correct it.
- **Built, in the tutor's prompt** ("The lesson's memory"): every chat is the tutor and none is the lesson's own; a chat reads the record on its first turn; before ending a turn it puts into the notes whatever a new chat would be missing; before starting an agent or changing the plan it checks what is in progress. `common.md` lists the note.
- **Not built; needs the app:**
  - **Refreshing.** The app starts a new chat when the current one is idle and has grown past a size or an age, and `tutor:` in the lesson note becomes a pointer to the current chat, with the earlier ones kept in `chats`. A chat with agents still running isn't replaced until they report, since an agent's end wakes the chat that started it.
  - **Events** go to the current chat (`tell_tutor` sends to `lesson.tutor`, so the pointer is enough). A new chat is told it is new and to read the record.
  - **`lesson_status` shows the notes and every agent running for the lesson,** across all its chats, so two chats can't start the same work. Until then "In progress" in the notes is the only guard, and it can race.
- **Why it is also cheaper:** tutor chats reached 250,000 to 340,000 tokens within a day or two, and every turn re-reads that. A new chat starts from the prompt and the record.
- **Open:** when to refresh (a size, a day, each event), whether the learner sees one continuing conversation or separate chats, and whether what is known about the learner should also be kept across lessons ([the learner model](learn-learner-model.md)).

### Roles: per-chat instructions

- **A role per chat:** a chat can carry a role (`ThreadMeta::role`, serialised `role`).
- **Its instructions:** when a session starts, a chat with a role gets Learn's own standing instructions (`chat_model::instructions::learn_instructions`: it works in Learn for a learner, the context blocks, untrusted content, and how links open in Learn), then the role's (`EngineConfig::roles`, filled by the app from `learn::prompts`). Until October 30, 2026 they got the Chat applet's standing instructions (Macklin: the tutor "is using the sort of default prompting that the other regular chat agent is using"), which told them to link every vault file by path as a general assistant would.
- **Prompt updates reach old chats:** a role is named, not copied into the chat, so an improved prompt applies to an existing lesson's next session.
- **Prompt files:** the prompts are Markdown files in `native/crates/learn/prompts/`, compiled in.

| Role | Does | From the html-explainer skill (near verbatim) |
| --- | --- | --- |
| `tutor` | Orchestrates. Talks with the learner, keeps the lesson's stage, starts the agents below, reads their results, and makes every teaching decision with the Learn tools. Writes no content itself. November 2: teaches by the [course design's principles](learn-course-design.md#principles) with their citations; sets help by the skill's estimate and records it (`record_help`); grades tests and assignments with each answer's state; changes the approach after two re-checks without progress; offers placements; adjusts the course with `record_decision`. | "Identify the learner goal" and the overall flow. The Steps list becomes the tutor's checklist. |
| `researcher` | Builds the source pool, researches each source in depth, rates and filters, picks the top candidates per content area, and lists what the learner must download (paid books). Writes `Research/Sources.md`. | "Create a pool by searching the web for sources" and "Research in depth and filter sources", verbatim. |
| `librarian` | Downloads and converts the chosen sources (PDFs through the `transcribe` skill's PaddleOCR-VL, videos through Granite STT or published transcripts), refers to them by hash, and records where each lives. | The first half of "Organize content and build curriculum", verbatim. |
| `curriculum` | Reads the sources and writes content ranges with the six-intent taxonomy, then the learning objectives with their Bloom levels, the sequence and its plan paragraphs. Splits objectives into skill atoms and memory atoms. Writes `Research/Content map.md` and `Research/Curriculum.md`, then the atoms. November 2: plans backwards from the deliverables (assignments first, then units of study → check → assignment, then atoms as the vocabulary for diagnosis), sets each skill's `knowledge`, `content` (sources before explainers) and `confusable`, and the lesson's `grading`. | The second half of "Organize content and build curriculum", and the sequence plan from "Content Generation", verbatim. |
| `question-researcher` | Builds each objective's question pool from the Assessment ranges. It takes human-written questions first (textbook exercises, past exams, problem sets, course quizzes), then adaptations, then original questions. Each question gets its source, Bloom level, difficulty, answer key, reference solution and distractor misconceptions. | New, after PathBuilder §3.2 and the adaptive-teacher skill's "Textbook Questions". |
| `question-verifier` | Solves every pool question cold and checks the key, the steps, its Bloom level and difficulty, its clarity, and that nothing gives the answer away. Rejects or repairs, with reasons. | New, after ScaffoldLM's verifier (p20) and PathBuilder's judge (§3.4). |
| `quiz-writer` | Assembles a test atom (diagnostic or quiz) from pool questions the learner hasn't seen. It covers the objective's Bloom level, never makes a quiz easier than the last one at that level, and converts open questions to multiple choice when it must (saying so). | The skill's quiz rules (multiple choice, no tell-tale correct option, explanation with every answer), verbatim, plus the question format. |
| `explainer` | Writes one skill's HTML explainer, just in time. Ends by pointing to the quiz instead of quizzing inline. Never sees the question pool. Keeps the terminology bank. November 2: only where the plan or a repair calls for one, told its purpose (first pass, bridge, repair); for a concept, starts from the learner's attempt. | "Content Generation" verbatim, with the one change from the note: no inline quizzes. Written in the explainer format, with its components, and checked with `check_explainer` (see below). |
| `assignment-builder` | November 2. Turns a source's assignment into an assignment atom: the handout, parts with checks and stopping points, a rubric whose criteria name skills (and `uses`), starter files, visible and hidden checks, the reference and an exemplar in `Research/Assignments/<name>/`. Keeps human-written assignments whole and records adaptations; runs the checks before reporting. | New, after the adaptive-teacher skill's assignment specs and [the course design](learn-course-design.md#2-assignments). |
| `deck-builder` | November 5, 2026. Turns one list (CSV, TSV, a Markdown table, an Anki export) into decks: `inspect_list`, a cleaned copy under `Research/Lists/` when needed, `import_deck` (dry run first), and `resolve_links` for a pack's uncertain rows ([language courses](learn-language-courses.md#6-how-the-tutor-makes-a-course-from-lists)). | New. |
| `reviewer-correctness` | Subagent A: correctness, consistency and explanation gaps, plus TeachCraft's red flags. | "Subagent A", verbatim. |
| `reviewer-experience` | Subagent B: pacing, flow, visual grounding and friction. | "Subagent B", verbatim. |

- **Who starts what:** only the tutor starts agents (depth 1). Agents start none (`delegation::MAX_DEPTH` already allows only this).
- **How many at once:** at most `delegation::MAX_RUNNING` (6) run at once per tutor.

### The explainer format

Explainers are written in the explainer format ([Learn: the explainer format](learn-explainer-format.md)): a strict subset of HTML plus figure programs and a library of components, which a browser draws through `explainer.js` and Learn draws natively.
- **History:** the first Learn explainers each invented their own look. On October 30, 2026 they moved to the house template of Macklin's own explainers (a stylesheet and figure helpers copied into every page; Macklin: "Explainers look really different from the explainers I had generated using my HTML explainers skill"). The same day, the format replaced the template, so pages could be drawn natively with app parts inside them, and so components (graphs, code steppers, checklists) are built once instead of in every page.
- **Where it lives:** the spec is `docs/learn-explainer-format.md`; the browser runtime is `native/crates/learn/explainer/explainer.js`, built into the app (`learn::explainer::RUNTIME`) and written into each lesson's `Content` folder whenever it differs (on every scan of the lessons, and beside an explainer in the format when one opens). The explainer's instructions carry a page skeleton (`prompts/template/skeleton.html`) and the spec's sections from "The file" to "Checking", inlined by `scripts/learn/build_prompts.py` (`{{doc:…}}`), which records the spec's SHA-256 in `prompts/PROVENANCE.md`.
- **Checking:** the explainer runs `check_explainer` after every write and fixes what it lists (`learn::explainer::check`, the file checks of the runtime's own, in Rust); it also writes the runtime beside the file. The figures' own errors show when the page runs: it then looks at the page with `view_explainer` (Learn's own drawing, with every figure that stopped and anything outside the format) and tries each interactive figure with `explainer_figure`.
- **Components:** the explainer reuses the format's components, and the lesson's own in `Content/components.js`; when none fits, it draws what the figure needs from the format's shapes (any 2D figure can be drawn) and, if other explainers would use it, adds it to `components.js` and names it in its report. Its report also names anything the teaching needed that the format can't do at all (3D, sound, running code).
- **Wiki links:** explainers link the vault as notes do (`[[Note]]`); in the app's browser a click opens the note, and a quiz link opens Learn on the skill's quiz (`BrowserPaneEvent::Explainer`, from the runtime's console message).
- **Review:** reviewer B reports anything outside the format, failing figures, drawing machinery rebuilt where a component would do, and stretches of prose with no visual against the skill's one every 2–3 blocks.
- **Length:** an explainer is as long as its one objective needs.
- **The existing lesson:** its eight explainers were converted to the format on October 30, 2026, keeping their teaching. Their colours follow one mapping: blue for a local derivative, pink for an upstream gradient, green for a gradient being added to, violet for a reused node, red for a wrong result.

### Tools

Agents keep the app tools they have in Chat (notes, search, readers, web, download), plus a **Learn** category. Tools are offered per space:

- **Learn chats get:** the catalogue minus Chats, plus Learn.
- **Chat chats get:** the catalogue without Learn.

A tool call carries its space, so its permission check and its chat lookups use that space's hub.

| Tool | Effect | What it does |
| --- | --- | --- |
| `lesson_status` | Reads | The lesson's stage, graph, every atom's mastery, due date and state, its tests and scores, the queue, explainers, pool counts per objective, recent decisions and open events. November 2: each skill's measure (estimate, low and high ends, passed, mastered, needs more evidence, placed, held, the occasions it counts, the help before each unaided success, no progress), assignments, the lesson's grade and what holds it back, the next step. |
| `set_stage` | Changes | Moves the lesson to a stage, with a one-line summary. Drives the stage strip. |
| `start_agent` | Changes | Starts a role's agent as a chat of the tutor's, with a task. It runs in the background and its end wakes the tutor (`start_chat`'s rules). Tutor only. |
| `write_atoms` | Changes | Creates or updates skill and memory atoms in `Atoms/` (title, Bloom level, description or question and answer, explainer, `requires`, place in the sequence), checking first for duplicates (`find_atoms`). November 2: also `content` (kind, source, range, minutes, how, before, purpose), `knowledge`, `confusable`, `same_as`. |
| `find_atoms` | Reads | Fuzzy search over every lesson's atoms by title and description, for de-duplication and for linking related atoms (the note's remlang problem). |
| `add_pool_questions` | Changes | Adds questions to an objective's pool (`Research/Questions/<objective>.md`), validated against the format: each type's required parts ([Learn: question types](learn-questions.md)), and a source for each. |
| `write_test` | Changes | Writes a test atom from pool question ids. The ids are marked used, and each question keeps its source link. Checks each type's parts again and that no two code questions share a file; `times` sets soft time limits per question. November 2: `kind` (quiz, placement, diagnostic); a placement is a candidate set (at least two per skill, not marked used: the app asks them adaptively and marks the asked ones); `recheck` and `targets`; per-question `groups` and `uses`; a note when apply-level checks get under two-thirds of their weight from written and code answers. Later on November 2: `kind: practice` with `after` (the content item, by number or source): one skill, at least 20 minutes of study since the skill's previous practice (10 since November 5, 2026, at Macklin's request), at most 10 minutes, only `for: practice` questions, a check on every code question, one per item (`learn::practice::problems`). |
| `check_explainer` | Reads | Checks an explainer against the explainer format and lists every problem; writes the format's runtime beside it. Run after every write of an explainer. |
| `view_explainer` | Reads | A picture of an explainer as Learn draws it for the learner, drawn out of sight: the part in view (`at` scrolls to a section or figure), the outline, every figure program's controls or error, and what is outside the format. ([Agents' view](learn-explainer-native.md#agents-view)) |
| `explainer_figure` | Reads | Works one figure through Learn's engine (look, click, next, back, choose, set, drag, wait) and answers with its controls, handles, readout, error and a picture. |
| `read_results` | Reads | A test's answers (option, written answer or submitted code) with the learner's thoughts, time per question and time over, a code question's check result and output, each grade and who gave it, the feedback, the reference answer and rubric, each distractor's misconception, and which answers wait for grades; or a skill's history across its tests. November 2: also an assignment's attempts (files handed in, checks' output, grades with states, stuck points, help, self-critique, the redo), and a skill's measure and full history. |
| `grade_answers` | Changes | The tutor grades a finished test's free-response and code answers: per question a grade from 0 to 1 and feedback, replacing a grade the learner gave themselves. The last waiting grade scores the test and records each skill's review, once (`learn::grading`). Tutor only. November 2: each entry also takes the answer's `state` and `gap` (multiple choice and "I don't know" take a state only); the result reports each skill's measure and no progress, and marks the lesson done when its grade says finished. |
| `record_decision` | Changes | Logs the analysis, the state of each answer and the move, then applies the move's changes, keeping what they replaced so Undo can restore it. Built November 2 (below, "Decisions and Undo"), with the course design's moves (`credit`, `reorder`, `change_content`, `assign`, `reweight`, `reassess` added to the menu). Each change must be made by a matching move. |
| `recommend_review` | Changes | Recommends earlier atoms with a reason. A memory is put into today's review; a skill is flagged "read again" on its card with its explainer section, and a new quiz is queued for it. |
| `record_evidence` | Changes | Evidence from conversation (the note: "tools that are the ways to express a new failed/successful review (and the confidence level)"). Built November 2 as an entry in the lesson's `Evidence.md` (skill, grade, kind, assistance, difficulty, the note and the learner's words), counted by the measure like a written answer. Refused when empty, when it is only agreement, or when the quote is the tutor's rather than the learner's. |
| `write_assignment` | Changes | November 2. Creates or updates an assignment atom (a course handout with a Gradescope-style rubric) and its files under `Research/Assignments/<name>/` (`starter/`, `reference/`, `checks/`, `exemplar/`), checked by `learn::assignment::problems`: every part has a check, every skill named is the lesson's. Rewriting keeps the learner's attempts. |
| `grade_assignment` | Changes | November 2, tutor only. Per rubric criterion a grade, state (and `gap`) and feedback (required below full credit); scores the attempt once, schedules the redo, reports each skill's measure and no progress, marks the lesson done when finished. `regrade` for disputes. |
| `inspect_list` | Reads | November 5, 2026. A list's format, columns, sample rows and oddities (duplicate keys, empty cells, recurring markers, rows of a different kind). |
| `import_deck` | Changes | November 5, 2026. A list into decks, as Anki's CSV import maps columns (and reads its file headers): one deck per unit, `taught_in` from a page column's template, references for cards the vault already has; `dry_run` writes nothing. Writes only the lesson's decks and its record `Research/Lists/<list> import.md`, never the list. |
| `resolve_links` | Changes | November 5, 2026. A pack's uncertain rows: an entry and senses chosen with a reason, or *Needs a sense*. |
| `import_report` | Changes | November 5, 2026. The import's report for the learner (cards per unit, shared, *Needs a sense*, a sample); tutor only with `seen: true`. `set_stage` won't leave `curriculum` until every list `Research/Curriculum.md`'s `## Decks` assigns is imported, resolved and seen. |
| `record_help` | Changes | November 2, tutor only. Help given, with its kind (analogy, subproblem, hint, partial model, worked example, explanation) and why: on an assignment's part (refused as a worked solution on `hints-only`) or in `Evidence.md`. Help discounts the evidence it preceded and is linked to later unaided successes. |

### Lesson folder

The folders already agreed stay as they are (`Atoms/Skills`, `Atoms/Memory`, `Atoms/Quizzes`, `Content/`). Two are added:

```
Learning/<Lesson>/
  <Lesson>.md            ← goal, limits, model, tutor chat, stage
  Review log.md
  Decisions.md           ← every tutor decision: analysis → states → move → changes (undoable)
  Content/               ← learner-facing: explainers, Terminology.md
  Atoms/Skills, Atoms/Memory, Atoms/Quizzes
  Research/              ← agent-facing; hidden from the explainer writer
    Sources.md           ← the source pool, research, ratings, the short list
    Content map.md       ← content ranges with intents
    Curriculum.md        ← objectives, Bloom levels, sequence and plan
    Questions/<objective>.md  ← the question pool
    Sources/             ← downloaded or transcribed sources (or hash references to them)
```

- **Why `Research/` is separate from `Content/`:** the question pool must stay unseen by the learner until a question is asked, and unseen by the explainer writer, so explainers can't give its answers away (ScaffoldLM p7).

### The question pool

One note per objective. Each question is a `##` section in the test-atom question format (`learn::question`), plus pool fields:

```markdown
## Q3

- type: multiple-choice
- objective: [[Apply the chain rule along a path]]
- bloom: apply
- difficulty: 3
- source: "[[Research/Sources/Calculus (Stewart).md#Exercise 3.4.12]]"
- provenance: textbook          # textbook, exam, course, adapted, original
- adapted: "multiple choice from an open exercise; numbers changed"
- verified: 2026-10-30
- used: "[[Quiz Apply the chain rule along a path]]"

What is dy/dx for y = sin(3x²)?

- [ ] cos(3x²)                  ← misconception: forgot the inner derivative
- [x] 6x·cos(3x²)
- [ ] 6x·sin(3x²)               ← misconception: differentiated sin as sin

### Solution
1. Outer: d/du sin u = cos u. 2. Inner: d/dx 3x² = 6x. 3. Multiply.

### Explanation
…
```

- **Order of preference** (PathBuilder; the adaptive-teacher skill's "Textbook Questions"):
  1. human-written questions from the chosen sources (Assessment ranges);
  2. adaptations of them that keep the objective, Bloom level and difficulty, recording what changed;
  3. original questions, only where no source question serves.
- **Verification:** every question is verified before use. The verifier solves it cold, then checks the key, the steps, the Bloom level, the difficulty and clarity, and that nothing gives the answer away (ScaffoldLM p20).
- **Source link in the quiz:** a question in a quiz keeps `source:`, shown as a small source link in the question's corner. It is muted and Caption size, and opens the citation beside Learn.
- **Topping up:** a pool is topped up when an objective has fewer unused, verified questions than two quizzes need. The tutor starts the question researcher for that objective alone.

### Stages and gates

The lesson note's `stage` drives a strip in the tutor popup's header, the steps of making a lesson. Hovering the header shows a card with every stage, done, under way (with the tutor's one line on it) or to come, and what each is; it scrolls when it is taller than its room (Macklin: the steps "are kind of cut off… I want to be able to see all those steps, maybe scroll if it's needed").

| Stage | Who | Ends when |
| --- | --- | --- |
| `goal` | the learner | New lesson: goal, minutes a day. The lesson note and tutor chat are made, and the popup opens. |
| `clarify` | tutor ↔ learner | The tutor can state the goal unambiguously (the skill's first step). This is a conversation in the popup, so the gate is the learner. |
| `research` | researcher | `Research/Sources.md` has the short list. November 2: with each course's structure (what it assigns to read or watch, its assignments, checks and grading). |
| `sources` | the learner, if needed | Paid books the learner must supply are in the vault. The popup shows the list, and the stage is skipped when nothing is needed. |
| `ingest` | librarian | The short list is converted and recorded. |
| `curriculum` | curriculum | Content map, objectives with Bloom levels, the sequence and atoms are written. November 2: planned backwards from the assignments, with units, content and grading. November 10: the tutor shows the learner the plan (the capstone, the assignments, the units with their hours, what is left out) and waits for a yes before anything is built on it. |
| `questions` | question researcher, verifier | Every objective in the first stretch of the sequence has a verified pool. November 2: and the assignment builder has written the first unit's assignments, verified by running their checks. November 10: a thin pool (three questions a skill) for the skills the placement may probe; full pools (about ten) and assignments for the first two units only. The tutor's prompt had asked for every planned assignment, and whole courses were built before the learner began. |
| `diagnostic` | quiz writer, then **HALT** | The diagnostic test atom is written. The learner takes it (the note's user gate). November 2: it is the first placement, asked adaptively from a candidate set, and it counts as evidence. |
| `rebuild` | tutor (curriculum if large) | The graph is rebuilt from the diagnostic: known atoms get their reviews, Content and Prerequisite are re-tagged (TeachCraft p4), and atoms are added or dropped. November 2: a course adjustment (`record_decision`), undoable. |
| `teaching` | the loop below | The lesson is done when every atom is mastered. |

### The teaching loop

**App events.** The app tells the tutor what happened as app-supplied messages (`<learn_event>`), never by polling. One tutor turn runs at a time; events that arrive during a turn are batched into the next. The events:

- **Never sent** (found November 10, 2026): `skill_next`, `quiz_due` and `pool_low`, below, were designed and never built, and no tutor chat has received one. They are out of the tutor's prompt. Instead the tutor keeps one unit ahead by itself: whenever an event shows where the learner is, it makes sure their unit and the next are built (pools, practices, checks, assignments, explainers, and a quiz for any skill due with none waiting), and tops up a pool the quiz writer reports low. An event from the app for the next unit coming up is still wanted.
- `skill_next`: a skill became the next new atom, or will after the one being learned. Its explainer is made then, so the next one is ready as the learner finishes the current one.
- `quiz_due`: a skill falls due within 24 hours, or a new skill's explainer is done, and it has no open quiz.
- `practice_finished` (November 2, 2026; [Practice inside study](learn-course-design.md#practice-inside-study)): a practice was finished with something to correct (a miss, "I don't know", an answer waiting for a grade), with each such question and its check result; a clean practice, and a missed practice's review, aren't reported (`agents::practice_finished_message`). The tutor corrects each miss in one short message and records a decision when a miss shows a gap the check should aim at.
- `test_finished`: a test was finished. When every answer had a grade, its score and each skill's rating; otherwise which free-response and code answers wait for the tutor's grades (`grade_answers`). Sent by the app as the learner finishes (`app/src/learn/agents.rs`, `test_finished_message`); it replaces the `quiz_taken` this design first named.
- `pool_low`: an objective's verified, unused pool is below two quizzes.
- `doubt`: the learner wrote in the popup. This is an ordinary message.
- November 2 (`app/src/learn/agents.rs`):
  - `test_finished` also carries each skill's new measure, a re-check's targets, the count of "I don't know" answers, and a **no progress** line for a skill whose two newest direct occasions each failed to raise its estimate or left its high end under the pass bar (the approach must change).
  - `assignment_submitted`: an attempt handed in, with each part's check, the help per part, stuck points and self-critique; the tutor grades every criterion with `grade_assignment`.
  - `assignment_idle`: a started assignment's workspace unchanged for 3 days; one gentle check-in.
  - `returned`: the lesson opened after 14 days or more; the tutor offers a short placement, never required.
  - `grade_disputed`: the learner disagreed with a grade, with a reason; the tutor re-grades or explains once and lets theirs stand.

**Timing** (Macklin: "ahead of time"):

- **A skill's first quiz** is written alongside its explainer, from the pool.
- **A skill's next quiz** is written within the 24 hours before it falls due, while the app is open, and within the lesson's daily limits.
- **A taken test is never retaken.** The next quiz uses unused pool questions.

**Deciding after a quiz** (ScaffoldLM's Assess → Act, with PATS's menu). The tutor first classifies each answer from the option chosen, the thoughts, the question's reference solution and the distractor's misconception, into one of:

- `sound`: right, with reasoning that matches the solution;
- `lucky`: right, with thoughts showing a guess or wrong reasoning;
- `slip`: wrong, but the thoughts show the method;
- `misconception`: wrong, matching a distractor's misconception;
- `gap`: wrong, from a missing prerequisite;
- `confused`: wrong, with no method in the thoughts.

It then picks moves from a fixed menu, each with a ≤50-word plan:

| Move | When (typical) | What changes |
| --- | --- | --- |
| `continue` | mostly `sound` | nothing; FSRS already scheduled the skill |
| `extend_explainer` | `misconception`, `confused` | a new section in the skill's explainer aimed at the diagnosed gap. It must add new material, not restate (ScaffoldLM, Table 5). |
| `recommend_review` | `gap` in an existing atom | the earlier atom is recommended (above) |
| `add_atom` | `gap` with no atom for it | a new prerequisite skill or memory atom, inserted before the skill, with its pool, explainer and quiz to follow (the note's "branch out to another LO … then once that LO reaches mastery, we return") |
| `split_atom` | repeated `confused` on a broad skill | the skill is split into smaller skills |
| `retire_atom` | evidently known | the atom is marked known (an Easy review; a skill's content then teaches the cards on its pages, [November 5, 2026](learn-language-courses.md#taught-when-set-aside)), or removed from the plan |
| `requiz` | `lucky` answers | a new quiz sooner than FSRS would schedule one |

- **Logging:** each decision goes to `Decisions.md` (analysis, then states, then moves, then changes) with Undo.
- **Undo:** restores what the moves replaced. Its snapshots live in the Learn store, by hash.
- **Watching the moves:** the Progress panel shows which moves are made, so a tutor collapsing onto one (PATS p7) is visible.
- **November 10, 2026:**
  - **Review in proportion to the change:** a new explainer or a rewrite gets both reviewers, a new section reviewer A alone, a fix none. Reviewers are told the page's purpose (first pass, bridge, repair) and judge it for that.
  - **A re-check follows a failure.** When everything was right, a skill not yet passed gets a short re-check and a passed one gets `continue` ([the course design](learn-course-design.md#4-reassessment-until-mastery)).
  - **Quiet turns:** the tutor writes to the learner only when there is something for them, not for every agent that finishes.
  - **No chat is the tutor:** every chat reads the lesson's record first and keeps `Tutor notes.md` ([above](#no-chat-is-the-tutor-decided-november-10-2026)).

### The popup and the lesson page

- **Tutor popup:**
  - **What it is:** a Tutor button in the bottom bar opens it above the bar, the size of the Progress panel or larger. It holds the embedded chat pane, bound to the Learn hub and showing the lesson's tutor chat: its timeline, work log, agent rows, details card, approvals and questions, and composer.
  - **Header:** the stage strip.
  - **Opening:** it opens by itself on New lesson and when the tutor asks the learner something.
- **Progress panel:** gains a Decisions tab with Undo.
- **New lesson page:** gains the model (one per lesson) and the permissions, which default to Auto.
- **Quiz screen:** each question shows its small source link.

### Decisions and Undo (built November 2, 2026)

- **The log:** `Decisions.md` has one section per decision: `## <local time> · <title>`, then `- id: d-YYYYMMDD-HHMMSS-<hex>`, `- moves:`, and Analysis, States, Moves and Changes. Each change line names the file, what changed, and the SHA-256 of its text before and after.
- **Snapshots:** each changed file's text before and after is kept by hash in `<Learn store>/decision-snapshots/<sha256>`; only the hashes are in the vault.
- **Undo** (`learn::decision::undo`): a file still as the decision left it gets its old text back (created files are removed, deleted ones restored). A file changed since is merged property by property and section by section, and whatever changed since is kept and reported. The decision is then marked `- undone:`. Older hand-written decisions still read, as not undoable.
- **Moves that only record:** `extend_explainer`, `requiz`, `reassess`, `recommend_review` and `credit` are logged; the agents or tests they start carry them out.

## Phases

**Built (October 30, 2026).** The hidden check (`NOTOLIBRA_LEARN_TEST=1`) passes 73 checks, all on the fake Codex and fake Claude in a scratch chat store:
- **Learn hub:** a Learn hub per vault with its own store (`<support>/learn/chats/`). Its chats aren't in the Chat applet's store.
- **Roles:** chats have roles (`ThreadMeta::role`, `Command::SetRole`). The engine adds a role's instructions to the standing ones, and an engine test covers it.
- **Prompts:** the ten role prompts are built by `scripts/learn/build_prompts.py` from `crates/learn/prompts/src/` and the html-explainer skill, quoted verbatim where marked. The skill's hash is recorded in `prompts/PROVENANCE.md`.
- **Tools per space:** Learn's chats get the Learn tools and not the Chats tools; the Chat applet's get the reverse. A tool a space isn't offered is refused.
- **Learn tools:** `lesson_status`, `set_stage`, `start_agent` (tutor only), `write_atoms`, `find_atoms`, `add_pool_questions`, `write_test`, `read_results`, `grade_answers` (tutor only) and `check_explainer`. Each is driven through a real tutor chat in the check. `view_explainer` and `explainer_figure` are called directly, as a chat's call is run (`agent_view`).
- **Question pools:** `learn::pool`, with sources, solutions and misconceptions. A quiz shows a question's small source link, and the review after finishing shows its solution.
- **New lesson:** it starts its tutor on the lesson's model and records it. The tutor popup above the bar is the Chat applet's own pane, embedded ("Message your tutor"), with the stage strip above it. App events show as one-line notices.
- **The lesson's chats** (October 30, 2026; Macklin: "you can fork a chat, but there are no separate chats in the tutor… we might want to have separate chats that we can open in the tutor"): under the stage strip, a menu of the lesson's chats (the tutor, then the others by title) and New chat. A fork made in the popup and a New chat are recorded in the lesson note's `chats` beside `tutor`; each is a tutor of the same lesson, with the same tools and agents (`Lesson::owns_chat`), and one that starts without the lesson's history reads `lesson_status` and `Decisions.md` first. An agent's chat opened from one shows in the popup without joining the list.
- **Links open in Learn** (Macklin: "if there is an atom linked, it should open that atom in the Learn app, not anywhere else"): a link to a lesson, an atom or a test, from a chat, a note or an explainer, opens in Learn (`PaneWorkspace::follow_destination`, by the note's `type`): the lesson's page, the atom selected on it (the popups close so its card shows), or the test to take (its results once taken). The Learn pane it was clicked in is used, else the first. Learn's own Open note still opens the Markdown.
- **Older lessons:** a lesson without a tutor offers "Start the tutor".

**Not yet:**
- choosing a model for one lesson on the New lesson page (every lesson follows Settings → Chat → Tutor model);
- phase 3.

1. **The Learn space:**
   - the hub per space, with its own store;
   - roles and per-chat instructions;
   - tool calls carrying their space, and tools offered per space;
   - the embedded chat pane in the tutor popup;
   - New lesson starting the tutor with its role.
2. **Prompts and tools:**
   - the ten role prompts from the skill;
   - the Learn tools;
   - the stage strip;
   - the question pool and its format, with source links in quizzes.
3. **The loop:**
   - app events and batching;
   - prefetching explainers and quizzes;
   - topping up pools;
   - decisions with Undo;
   - review recommendations;
   - evidence from conversation.

Each phase ends with the hidden check (`NOTOLIBRA_LEARN_TEST`) driving the fake Codex and fake Claude, so no real model is called in checks.
