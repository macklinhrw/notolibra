# Learn: a review of the tutor, its agents and their prompts

Status: **review, November 10, 2026; its prompt findings were applied the same day ([Changed](#changed-november-10-2026)); the ones that need code are open.** It covers the lesson-building workflow, the teaching loop and its events, and every role prompt, against what the lessons in the vault actually did. The design it reviews is [Learn: the lesson pipeline and its agents](../learn-pipeline.md) and [Learn: lessons shaped like courses](../learn-course-design.md).

## What Macklin asked for

November 10, 2026:

- "I want to also review the overall prompts+implementation of the tutor, lesson building workflow, tutoring events+workflow, etc. I want to assess if any significant improvements or costless simplifications could be made to our system".
- Then: "I want you to review *all* the prompts by hand as well".

## How it was done

- **The prompts, read by hand, all of them:**
  - the twelve role templates in `native/crates/learn/prompts/src/` and `common.md`, which is appended to each;
  - `template/evidence-fields.md` and the page skeleton;
  - the html-explainer skill they quote (`~/.claude/skills/html-explainer/SKILL.md`);
  - the document sections `scripts/learn/build_prompts.py` inlines: the question format, the assignment note, and the explainer format's core and `page` topic;
  - Learn's standing instructions (`chat_model/src/instructions.rs`, `learn_instructions`).
- **The code, read in part:** the events (`applets/chat/src/learn/agents.rs`), `start_agent` and the tool list (`learn_tools.rs`), and how an agent's end wakes its tutor (`chat_model/src/engine/delegation.rs`). Every tool a prompt names was checked to exist.
- **The evidence:** an agent read the Learn chat store and the provider's session logs for every lesson. Its totals by role were recomputed from its extracted data and agree. The quotations it reports were not checked one by one.
- **Not read:** the tools' implementations beyond the above, the visual reference's topics other than those inlined, and the pack guides.

## What the lessons show

350 chats in the Learn store: tutors, their side chats and the agents they started.

| Role | Chats | Output tokens (M) | Cache-read tokens (M) | Minutes |
|---|---|---|---|---|
| question-verifier | 76 | 2.53 | 313 | 557 |
| assignment-builder | 33 | 2.23 | 213 | 504 |
| question-researcher | 47 | 3.21 | 199 | 496 |
| tutor (with side chats) | 35 | 0.78 | 187 | 157 |
| librarian | 11 | 0.65 | 152 | 215 |
| deck-builder | 14 | 0.79 | 121 | 186 |
| explainer | 34 | 1.14 | 95 | 181 |
| curriculum | 11 | 0.91 | 81 | 97 |
| researcher | 10 | 0.42 | 57 | 93 |
| the two reviewers | 34 | 0.37 | 39 | 74 |
| quiz-writer | 32 | 0.18 | 17 | 35 |
| **All** | **350** | **13.2** | **1,476** | **2,711** |

What was built against what was used:

| Built | Used |
|---|---|
| About 2,180 pool questions | 10 of 221 tests taken |
| 50 assignments | 1 started, none handed in |

## Findings, most valuable first

### 1. Courses are built far ahead of the learner

Question researchers, verifiers and assignment builders are 156 of the 350 chats and about 60% of output tokens. The Rust course built pools for all 16 units, 9 labs and a 22-hour capstone in about four hours, after the learner said he couldn't read Rust yet. Makemore built 18 assignments, and pools through "Let's build GPT", while he was on video 4.

Two causes:

- **The tutor's prompt sets a floor and no ceiling.** Its questions stage says to start "an `assignment-builder` per planned assignment" and a question researcher "per group of objectives" (`src/tutor.md`, stage 6). Only the floor is stated: "Every objective in the first unit needs a verified pool before the placement." The pipeline doc's gate is the first unit only.
- **The later triggers don't exist.** The prompt describes `skill_next`, `quiz_due` and `pool_low`; nothing in the app sends them, and none appears in any tutor chat. With no later trigger, building everything at the start is the only way content will exist.

Proposed: thin pools across the course for the placement (two or three questions for each skill it may probe), and full pools, practices, assignments and explainers for the current unit and the next only. One event, the next unit coming up, replaces the three. Units the placement skips are never built.

### 2. The learner never sees the plan before it is built

After the curriculum stage only deck imports are shown to the learner (`import_report`, with its gate). The deliverables, the capstone and the units are not. The Japanese course built three capstones including "a manga to draw", dropped minutes later ("I'm not interested in making/drawing manga"); the learner also asked "no assignments or practice, is that intentional".

Proposed: at the end of the curriculum stage the tutor shows the plan in a few lines (the capstone, the assignments, the units, hours) and waits for a yes, the way it waits on the deck report. One message saves the build that follows a wrong plan.

### 3. A revised explainer is written by a new agent that has never seen the page

The explainer's prompt says the tutor "sends you their findings" (`src/explainer.md`, Review). The tutor's says "start the `explainer` again with their findings" (`src/tutor.md`, Agents), and `start_agent` can only start a new chat. So every revision reloads the role, the sources and the page from nothing: 34 explainer chats with a median context of 136,000 tokens; going by the 17 pairs of reviews, about half of them are revisions. The same holds when a verifier's rejection goes back to a question researcher.

Proposed: let `start_agent` continue one of the tutor's agents with a follow-up message, so the reviser is the writer, with its context already loaded.

### 4. Every agent's end wakes the tutor, and each wake is a message to the learner

315 agent endings each produced a tutor turn; 63 of those turns made at most one tool call. The learner's chat fills with "Nothing for you here yet". Tutor chats reach 250,000 to 340,000 tokens in a day or two, mostly agents' reports.

Proposed: hold agents' reports until the tutor is idle and deliver them together; let a turn that only starts the next agent end without a message; and cap a report's length in `common.md` (the files hold the detail).

### 5. Side chats are full tutors

Every chat of a lesson has the tutor's role, tools and agents (`src/tutor.md`, "More than one chat"). One doubt chat on pitch accent ran 13 agents for 153 minutes and extended the course to the next book; the lesson's main tutor chat never mentions it. Five doubt chats were opened on one keepdim question (four with the same text, which may have been a test of the visuals), and none left evidence the main tutor saw.

Proposed: a side chat teaches, records help and evidence, and may ask for a repair; changes to the plan and build agents belong to the main tutor, which is told of what side chats recorded.

Macklin rejected that the same day: no chat should be the tutor's own. "I don't want a 'god thread' … any thread should be able to be a new tutor." The answer is a lasting record every chat reads and keeps, described in [the pipeline doc](../learn-pipeline.md#no-chat-is-the-tutor-decided-november-10-2026).

### 6. A stage's end is checked for decks only

The pipeline doc's "Ends when" column is prose; `set_stage` enforces only the deck import. The Japanese course reached teaching with its research skipped ("the research was mostly skipped", the tutor's own audit) and practices missing: the tutor answered "They're not missing: 87 practices already exist", then had to build 26.

Proposed: a readiness report the app computes for each unit (content links resolve, planned practices exist, a verified check exists, the assignment's checks ran), shown in `lesson_status` and required by `set_stage`. It is also what "the next unit is ready" means in finding 1.

### 7. The re-check rule contradicts the decision menu

- The menu: "`continue`: mostly `sound`: nothing; FSRS has already scheduled the skill."
- The rule below it: "After any occasion that leaves a skill not mastered, queue a re-check."

A first quiz with every answer right cannot master a skill: mastery needs about seven answers and a week held. So by the rule every clean quiz is followed by a re-check, and by the menu it isn't. In the logs every `practice_finished` decision was `continue`, including "0 of 2".

Proposed: say which. The course design's wording is that a re-check is "aimed at the parts that failed", so: a re-check when something failed; when everything was right and evidence is merely short, the next scheduled check supplies it.

### 8. Verification is the largest single cost

For each question the verifier solves it cold, opens its source to confirm it is there, plants two wrong answers and grades them against the rubric, and runs code checks against the reference and the starter (`src/question-verifier.md`). That is right for a question about to be asked, and wasted on the ones that never are: 76 chats, 313M cache-read tokens.

Proposed, after finding 1 has shrunk the pools: verify the questions a test selects, when it is written, instead of every question added to a pool. Practice questions with a check get the check run and nothing more.

## Prompt by prompt

### The tutor (`src/tutor.md`, 41 KB; 64 KB built)

- **Scope of the build:** finding 1.
- **Three events that never arrive:** `skill_next`, `quiz_due`, `pool_low`. Also "Quizzes and re-checks are written ahead of time", which rests on them.
- **No plan shown to the learner:** finding 2. The clarify stage also doesn't ask what the learner does *not* want, or by when.
- **Re-checks against `continue`:** finding 7.
- **Every explainer change takes four agent runs.** "A rewrite, a new or extended section, a fix" all go to the explainer, then both reviewers, then the explainer again. A wrong number in a figure costs the same as a new page. Two te-form explainers with their reviewers were set aside six minutes after they were made. The review could scale with the change: a fix needs none, a repair section one.
- **How many questions is never said.** The agents table tells the tutor to give the question researcher "how many questions each", and nothing says how many that is.
- **A multiple-choice slip can't be graded as one.** A `slip` is "graded as partly right", and the tutor must not regrade multiple choice, which "take a state only".
- **A third of the built prompt is formats the tutor never writes:** the assignment note and the question format, 23 KB. It grades with `read_results`, which returns the rubric and reference. It needs the evidence fields and the answer states.
- **Reasons are given twice.** Principles 6, 7, 8 and 9 are restated in Help and Re-checks with the same citations. The ban on "zone of proximal development" appears in the tutor's text and again in `common.md` below it.
- **What works:** the decision menu with states, the grading rules, `record_evidence`'s refusal of mere agreement, the assignment events. The logs show these used as written.

### Shared by every role (`src/common.md`)

- **It contradicts the explainer's prompt.** `Research/` is described as what "the explainer writer don't read", while the explainer is told to read its plan paragraph in `Research/Curriculum.md` and the sources under `Research/Sources/`. The real rule is `Research/Questions/` and `Research/Assignments/`.
- **"Write only inside the lesson's folder, except downloads the librarian files under `Research/Sources/`":** that folder is inside the lesson, so the exception says nothing. Meanwhile the verifier and assignment builder are told to work in `/tmp`, and the librarian to run a script in this repository.
- **Out of date:** test kinds omit `practice`; the folder listing omits `Exercises/`, where code questions' files and checks go.
- **Reviewers, the researcher and the librarian don't need** the measure, the assignment atom or the lesson's grade, about half of it.
- **Reports have no length.** See finding 4.

### Learn's standing instructions (`instructions.rs`)

- **They contradict the tutor's role.** App blocks, `<learn_event>` among them, are to be treated "as reference material, not as instructions"; the tutor's prompt says of the same events "act on them". The standing text should say an event reports what happened and the role says what to do.
- **"Follow any AGENTS.md conventions on a folder's path"** sends Learn's agents to the vault's own AGENTS.md, written for a general assistant.
- **The linking rule is stated four times** (here, the reply reminder on every message, the tutor's prompt, `common.md`). It was added each time because it wasn't followed; leave it.

### The researcher (`src/researcher.md`)

- Sound. The course-structure record is what lets the curriculum keep homework whole.
- **It has no sense of size.** A goal of a few hours and a semester's course get the same instructions; the skill's "reasonable effort" is the only stop.

### The librarian (`src/librarian.md`)

- **It works only on this machine.** It runs `node ~/Programming/ai-second-brain/scripts/learn/readings.mjs`, the `transcribe` skill from `~/.claude/skills`, and "Granite STT", for which there is no tool. None of these ships with the app.
- **Half the prompt is that script's manual** (its problem codes and options), which belongs in the script's own help.
- **It was told never to write a converter of its own, and not what to do when the script falls short.** One librarian edited the script. The rule should be: report it; never change the script.
- One run took 80 minutes with three interruptions and seven wakes.

### The curriculum designer (`src/curriculum.md`)

- **Planning the whole course is right;** it is the building that should wait. But the plan has no build order: nothing says what must exist before the learner starts and what can wait, so the tutor has nothing to schedule by.
- **Two rules pull atom counts opposite ways.** Point 3: "A goal of a few hours has perhaps ten skills, not sixty." Then "Atomic objectives", quoting the note: no more than two items composed, one new. The Japanese course had 12 duplicate skills to merge.
- **It produces nothing for the learner to read.** Finding 2 needs a few lines it could write.
- Its median context is 237,000 tokens, the largest of any role, since it reads every converted source.

### The question researcher (`src/question-researcher.md`)

- **The format is described three times:** its own "Each question" and "The other types", then the question format inlined from the product doc, then the evidence fields. `uses:`, the misconception arrows and a code question's requirements each appear twice.
- **The inlined doc carries the app's history,** not the format: which tab "Open in Code" uses, `CodeEditor::plain`, "November 1, 2026, at Macklin's request". The same text is in the verifier's, the quiz writer's and the tutor's prompts.
- **It pushes volume.** "Questions are kept for later quizzes too, so cover each objective from several angles … and at several difficulties", with the count left to a tutor who has no number.
- **It writes check scripts into the lesson** for every code question at pool time, used or not.

### The question verifier (`src/question-verifier.md`)

- Thorough and well aimed; the rubric test with planted answers is the best idea in the set. Its cost is finding 8.
- **It records its verdicts with `edit_note`,** by hand, where every other change to a pool goes through a tool that checks it.
- **It reruns what the assignment builder just ran** (starter fails, reference passes). Its own contribution is the rubric test and the cold read.

### The quiz writer (`src/quiz-writer.md`)

- **It quotes a rule and then cancels it:** "A Quiz must be multiple choice…", verbatim from the skill, followed by "its tests are production first". The quotation can go; the second sentence of the quote (no tell-tale correct option) is the part still in force.
- **"A practice" comes after "Your report to the tutor",** which reads as the end. It was added later and should move above it.
- **It names an event as if it could send one:** "tell the tutor which objectives need more (`pool_low`)".
- The lightest role (median 6 tool calls), and it does what it says.

### The assignment builder (`src/assignment-builder.md`)

- Clear, and the handout format is good.
- **Nothing limits what it runs.** Checks must finish "in well under 30 seconds", but validating a reference solution has no limit, and one builder trained a GPT for it.
- **The format is inlined once and described once;** the example with its attempts is useful here and not in the tutor's copy.

### The deck builder (`src/deck-builder.md`)

- The cleanest of the twelve: the app does the rows, with a dry run, and the prompt is a short procedure round it. It is the pattern for the others: a tool that checks, and a thin prompt.
- "Don't start other agents" is already impossible.
- Two card-audio agents stopped without a report; the cause isn't in the prompt.

### The explainer writer (`src/explainer.md`, 10 KB; 56 KB built)

- **Its revisions come from a stranger:** finding 3.
- **It doesn't own what it changes.** It adds itself to the skill's `content:` with `write_atoms`, while the tutor is told plan changes go through `record_decision` (`change_content`), "each change … made by a matching move". One of the two should do it.
- **Two ways to repair, and no rule between them:** a new section in the page ("Extending"), or a page of its own (`<Skill> - <what it repairs>.html`).
- **The built prompt repeats itself.** The page skeleton appears twice; a figure program is explained twice with two examples (the reference's core, then the `page` topic's Figures); controls are listed twice; "which picture for which idea" is a paragraph in the template and a table below it.
- **It carries the chat's instructions too:** "In a chat reply", inline SVG for chat visuals, what `html_render` refuses. An explainer file uses none of them.
- **The quoted skill still describes quiz blocks,** cancelled two paragraphs later. Macklin asked for the skill near verbatim, so this is his call.
- **What works:** purposes (first pass, bridge, repair), starting from the learner's attempt, and "the picture is the test".

### The two reviewers (`src/reviewer-correctness.md`, `src/reviewer-experience.md`)

- **Neither is told the explainer's purpose.** A bridge is told to assume the sources were studied and not re-teach them; reviewer A is told to find "gaps in explanations". A repair section is reviewed as a whole lesson. The tutor's table gives reviewers "the explainer's file" and nothing else. This is the cheapest real improvement in the set: pass the purpose, and for a repair the misconception.
- **Reviewer A is to check "against this skill",** defined as "the explainer writer's instructions", which it doesn't have. It has the one quoted section.
- **Reviewer B's main instruction is one sentence of about 190 words** listing a dozen things to report. As a list it would be followed more completely.
- They cost about 3% of output tokens and catch real errors (the add-k direction, the te-form rule, a bias shape). Keep both.

## Costless cleanups, in one list

1. Scope the tutor's questions stage to the first unit, and give the question count a number.
2. Remove the three unsent events from the tutor's and quiz writer's prompts until one exists.
3. Show the plan to the learner at the end of the curriculum stage.
4. Give reviewers the explainer's purpose.
5. Settle the re-check rule against `continue`.
6. Fix the three contradictions: `<learn_event>` in the standing instructions; `Research/` in `common.md`; the quiz writer's cancelled quotation.
7. Replace the inlined question format with one written for agents, as `evidence-fields.md` is, and drop both formats from the tutor.
8. Tell the librarian what to do when its script falls short, and the assignment builder how to prove a reference within its checks' budget.
9. Cap reports' length.
10. Move "A practice" above the quiz writer's report; add `practice` and `Exercises/` to `common.md`.
11. Stop the idle nudge for an assignment a decision deferred; give events an id so a repeat is ignored; tell a resumed tutor which agents are still running.

Items 1 to 10 are prompt text only. Each needs `scripts/learn/build_prompts.py` rerun.

## Changed November 10, 2026

Macklin, after reading the findings: "drop this point. clean up the rest of the points in the prompts". The point dropped was that role limits are only prose while the engine enforces none; it is removed from this review and nothing was done about it.

Changed in `native/crates/learn/prompts/src/` (and rebuilt), with `chat_model/src/instructions.rs`:

| Finding | What changed |
|---|---|
| 1. Built far ahead | The tutor's questions stage builds a thin pool (three questions a skill) for the placement and full pools (about ten) and assignments for the first two units only. A new section, "Keeping one unit ahead", has the tutor build the next unit whenever an event shows where the learner is. The three events the app never sends are gone from the prompt. The numbers three and ten are this review's choice |
| 2. The plan unseen | The tutor shows the plan at the end of the curriculum stage and waits for a yes; the curriculum's report carries it in at most eight lines. The clarify stage also asks what the learner doesn't want and by when |
| 3. Revisions by a new agent | Not fixable in a prompt. The explainer's prompt now says a revision may come to an agent that hasn't seen the page, and to read it first and change only what the findings call for; the tutor passes the findings in full |
| 4. A message for every agent | The tutor ends a turn without a message when a report needs nothing from the learner. Reports are kept to about 200 words beyond what a role must list |
| 5. Side chats | First a rule that a chat opened for a question leaves wider changes to the lesson's own chat; replaced at Macklin's direction by "The lesson's memory": every chat is the tutor, reads the lesson's record on its first turn, and keeps `Tutor notes.md` (the learner, agreements, work in progress, open questions) so a new chat can carry on |
| 7. Re-checks against `continue` | A re-check follows a failure. All right but not yet passed: a short re-check. All right and passed: `continue`. Recorded in the course design, section 4 |
| Reviewers | Both are told to judge a page for its purpose, which the tutor now gives them, with a repair's misconception. Reviewer B's long sentence is a list |
| Review in proportion | A new page or a rewrite gets both reviewers; a section gets reviewer A; a fix gets none |
| Contradictions | `<learn_event>` in the standing instructions; `Research/` in `common.md`; the quiz writer's cancelled quotation |
| Formats | A question format written for agents (`template/question-format.md`) replaces the inlined product doc in the verifier's and quiz writer's prompts; the question researcher keeps its own description; the tutor has neither format, only the evidence fields |
| Smaller | A question count in the tutor's table; a multiple-choice slip keeps the app's grade; the researcher matches its search to the goal; the librarian reports what the script can't do and doesn't change it; the assignment builder keeps a reference's proof within the checks' budget; the curriculum's two rules on atoms are reconciled; `practice` and `Exercises/` in `common.md`; "A practice" before the quiz writer's report |

Built prompt sizes, before and after: the tutor 64 KB to 57 KB, the question researcher 29 to 23, the verifier 23 to 20, the quiz writer 26 to 22. The others grew by under 1 KB each.

Checked: the prompts rebuild; `cargo test -p learn` and `-p chat_model` pass. Not tried on a real lesson.

Left as it was, with the reason:

- **The explainer's built prompt repeating itself,** and carrying the chat's instructions. Those sections are inlined from the explainer format and the visual reference, which the `visual_format` tool also serves; they were rebuilt on November 9 and are uncommitted.
- **Who adds an explainer to a skill's `content:`** (the explainer or the tutor's decision). It works today; changing the owner risks pages no skill lists.
- **Splitting `common.md` by role.** It needs the build script to choose parts per role, for about a thousand tokens an agent.
- **The librarian's reliance on this machine** (the readings script, the transcribe skill, Granite STT). That is a product question, not wording.
- **The quoted skill's quiz blocks** in the explainer's and reviewer A's prompts. Macklin asked for the skill near verbatim.
- **The verifier writing its verdicts with `edit_note`,** and verifying at pool time (finding 8).

Still open, needing code: continuing an agent (finding 3); holding agents' reports until the tutor is idle (finding 4); a unit's readiness computed by the app, and the learner's unit in `lesson_status`, which the tutor now has to work out from `Research/Curriculum.md` (findings 1 and 6); the idle nudge for a deferred assignment, an id on events, and the running agents listed on resume.

## Leave alone

- **The two reviewers,** beyond giving them the purpose.
- **The decision menu, the states and Undo.** No misuse found.
- **The verbatim skill** in the researcher's, librarian's and curriculum's prompts. It is short and it is what was asked for.
- **The citations.** They are the reasons, and they cost little.
- **The tutor's handling of its own context.** Two summaries happened, at about 340,000 tokens, with no visible trouble after.

## Not checked

- Whether each proposed change would behave as intended: none was tried.
- The prompts' effect on a model other than the one these lessons ran on.
- The cost of the eight subagents one tutor ran outside the lesson's roles, which are in a separate session log.
- Why three lessons were archived on November 2; it lines up with that day's redesign.
