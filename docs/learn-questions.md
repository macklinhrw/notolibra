# Learn: question types

Status: built (October 30, 2026). Macklin asked for "a good, extensible system of question types that is properly integrated into the actual prompts and maintainable": free response, code questions on a real file in an embedded code editor, and timed questions that are never strict. Grading: the lesson's tutor grades what the app can't, with grading yourself as the fallback; a code question may name a check command, run on submit.

Multiple choice stays as it is. A `type` the app doesn't know is still kept and shown as unsupported, so a test written for a later version opens in an earlier one.

**Built November 2, 2026** ([Learn: lessons shaped like courses](learn-course-design.md#question-types-follow)):
- **Evidence:** answers count by how much they prove: multiple choice through its guess rate, every answer through a slip rate, lucky answers not at all.
- **The question mix:** questions from apply level up are written and code answers first, each with a rubric, and the verifier grades the reference and two planted wrong answers against it.
- **New fields, read and written both ways (older notes still read):**
  - On a question:
    - `- group: <name>`: questions sharing one stimulus. They count together for at most three answers per skill, and the test page shows their shared opening once.
    - `- uses: [[Skill]], …`: the other skills it exercises; a right answer credits them at half weight.
  - In a response:
    - `- dont_know: yes`: **I don't know**. It counts as answered, graded 0, with no guess rate.
    - `- state:`, written by the tutor: sound, lucky, slip, misconception, gap or confused.
    - `- gap: [[Skill]]`: the prerequisite a gap is attributed to.
    - `#### Disputed`: the learner's reason for disagreeing with the tutor's grade. The tutor re-grades or leaves it.
- **Tests:** `kind: placement` (asked adaptively; `start: top` or middle), and re-checks (`recheck: true`, `targets`).
- **Practices** (November 2, 2026; [Practice inside study](learn-course-design.md#practice-inside-study)): `kind: practice` with `after: "<content item's key>"`, the item of the skill's study it follows; a review of a missed practice has `review_of: "[[Practice …]]"`; a missed practice keeps its review schedule in its properties (`stability`, `difficulty`, `due`, … as an atom's). In a pool, `- for: practice` sets a question aside for practices: checks never take it, practices take only those.

The code: the model is `learn::question` (types, parsing, responses, grades), `learn::test_atom` (statuses, scoring), `learn::grading` (finishing and scoring a test, shared by the app and the tutor's tool) and `learn::code` (a code question's file and check). The test screen is `app/src/learn/test_run.rs` and `test_view.rs`; the tools are in `app/src/app_tools/learn.rs`. The prompts of the roles that write, check or grade questions (quiz writer, question researcher, question verifier, tutor) include the three sections below (One question, every type; The types; Responses) verbatim, so they and the app read the same format.

## One question, every type

A question is a `##` section of a test atom (`learn::question`), with the same fields whatever its type:

```markdown
## Question 3

- type: free-response
- objective: [[Apply the chain rule]]
- bloom: understand
- difficulty: 3
- time: 5m

Why does `o.grad` multiply the tanh's local derivative, rather than add to it?

### Answer

The model answer the grader compares with, shown to the learner once the test is finished.

### Rubric

- Names the chain rule: the upstream gradient times the local derivative (0.5).
- Says why: a nudge to n is scaled by do/dn before it reaches L (0.5).

### Explanation

What the learner reads in review.
```

- **`type`:** `multiple-choice`, `free-response` or `code` (`learn::question::Kind`; each type has its parse, its required parts, its response fields, how it is graded and how it is shown).
- **`time`:** an optional time to spend (`90s`, `5m`, `1h 10m`), for any type. It is a guide, never a limit: the clock counts down, and past zero it counts the time over in the warning colour. Nothing moves on by itself, and the answer is kept whenever it's given. The response records `over: <seconds>` when it went over.
- **`### Answer`:** the reference answer (free response: prose; code: the reference code as a fenced block). Hidden until the test is finished.
- **`### Rubric`:** what full credit needs, as a list with weights. The grader scores against it. Required for free response, recommended for code.
- **`### Explanation`, `### Solution`**, `source`, the pool's fields: as before. A pool's multiple-choice question needs a `### Solution`; the other types' `### Answer` serves as theirs.

## The types

### Multiple choice (`multiple-choice`)

`- [ ]` options (at least three) with one `- [x]`, and `← misconception: …` after each distractor. Graded by the app as it is answered: right is 1, wrong is 0.

### Free response (`free-response`)

The learner writes an answer in a Markdown editor (the note editor, embedded: math, code, lists, links). It needs `### Answer` and `### Rubric`. Graded by the tutor against them, or by the learner.

### Code (`code`)

````markdown
- type: code
- language: python
- file: Exercises/Quiz Rebuild micrograd/neuron.py
- check: python3 check_neuron.py

Write `Neuron.__call__` so that …

### Starter

```python
class Neuron:
    def __call__(self, x):
        ...
```

### Answer

```python
…the reference solution…
```
````

- **Required:** `language`, `file`, `### Starter` and `### Answer`, each code part one fenced block.
- **The file** (`file`, relative to the lesson's folder, inside it): the code lives in a real file. It is made from `### Starter` the first time the question opens (never overwritten after), and the embedded editor edits it directly, saving as the Code applet does. Open in Code opens the same file in the Code applet as the tab right after the Learn tab, in the same group (no split; November 1, 2026, at Macklin's request: it opened in a split beside the test before), so the learner can also work on it there and run it. That tab has language features off (no completion, problem marks or hover, and it starts no language server; November 1, 2026: Macklin asked that "open in code should open without language server/suggestions on (but not make this default in other code windows/tabs/new ones)"). It is kept so in the tab's state (`language: false`); every other Code tab, and any new one, has them as usual. The test's editor and a Code pane edit one shared document (October 30, 2026: Macklin asked for the two to stay synchronized), as every editor on a file does: an edit in either is in the other at once, with no conflict. The document runs its language server once a Code pane with language features has it open; the test's editor still shows no language features (`CodeEditor::plain`, a per-view setting).
- **The editor:** the Code applet's editor, embedded in the question, as a plain editor (`CodeEditor::plain`): monospace, line numbers, syntax colours (since November 1, 2026, at Macklin's request), indentation, undo and its keys, but no error marks, no completion, no hover. While only plain editors (or Open in Code's tab) have the file open, its document runs no language server (`code::document::Mode::Plain`).
- **Submit** saves the file and snapshots its code into the response (the file may change later). A code question counts as answered once submitted; edited after, it says so and can be submitted again until the test is finished.
- **`check`** (optional): a command run with `/bin/sh -c` from the file's folder when the answer is submitted. Its exit status (0 passes) and output (stdout, then stderr, at most 8,000 characters) are recorded in the response and given to the grader. It is stopped after 30 seconds, and never runs on its own or while the learner types.
- **Graded** by the tutor (reading the code, the check's result and the rubric), or by the learner. **In a practice** (`kind: practice`), the check grades it alone, as it is submitted: it passes, right (1); it fails, a miss (0), `graded: app`. So a practice's code question needs a `check` that tests what the prompt asks and nothing more.

## Responses

````markdown
### Response

- answered: 2026-10-30T20:10:00Z
- seconds: 372
- over: 72
- check: fail · exit 1
- grade: 0.5
- graded: tutor

#### Answer

```python
class Neuron:
    def __call__(self, x):
        …the code as submitted…
```

#### Check output

```
ok   Neuron(3) returns a Value
FAIL grads: expected -1.5, got -3.0
```

#### Feedback

The grader's feedback: what was right, what was missing, which misconception it shows.

#### Thoughts

What the learner thought while solving it (every type).
````

- **Multiple choice** keeps `chosen` and `correct` (its grade is `correct`: 1 or 0, by the app; no `grade` line is written). Its thoughts go under `#### Thoughts`; older responses with the thoughts as plain text after the fields are still read.
- **Free response:** `#### Answer` is what the learner wrote, in Markdown. Headings in it (and in the thoughts and feedback) are written one level below `####`, so they can't end the question's section.
- **Code:** `#### Answer` is the code as submitted, in a fenced block; `check` is `pass`, `fail · exit 1`, `fail · timed out after 30 s` or `fail · couldn't start: …`, with `#### Check output`.
- `grade` is from 0 to 1; `graded` says by whom (`app`, `tutor` or `self`). A free-response or code answer has no `grade` until it is graded.

## Grading and results

- **Finishing a test** (every question answered: an option chosen, a written answer, the code submitted) grades multiple choice. If every question is graded, the test is scored and recorded as before (each skill's score, FSRS, the review log). Otherwise the test waits as **finished, waiting for grades** (`status: grading`, `taken` set, `score: null`), and the results show which questions wait. A skill whose test waits isn't queued again until it is scored.
- **The tutor is told** with a `test_finished` event: which answers wait for its grades (by number and type), or, when every answer was graded, the score and each skill's rating. (It replaces the `quiz_taken` event the teaching loop's design named, which was never sent.)
- **The tutor grades** them with `grade_answers` (test, then per question a grade from 0 to 1 and its feedback), scoring against the rubric and the reference answer, using the learner's thoughts and the check's output to find the misconception, never the score alone.
- **Grading yourself:** on the results, and on a waiting question in review, Grade it myself shows the reference answer and the rubric, and the learner picks right (1), partly (0.5) or wrong (0). A grade by the learner can still be replaced by the tutor's.
- **Once every question has a grade**, the test is scored (each question's grade weighted by its difficulty) and recorded once (`learn::grading::score` refuses a test already taken), whoever gives the last grade. A tutor's grade arriving after the learner's own grades scored the test replaces the grade and adds its feedback on the question, but the recorded score stands.
- **Review** shows each answer, the check's output, the grade and who gave it and the time over; then, in this order, the reference answer and solution, the tutor's review (the feedback and the explanation), and last, under a divider, the learner's thoughts (Macklin, November 1, 2026: "solution, tutor review, my thinking. in that order").
- **Selecting and copying.** A question's text and everything in its review (answers, reference, solution, feedback, explanation, thoughts), and a review card's question and answer, select as the chat's replies do: drag, double click (a word), triple click (a line), shift-click; ⌘C or the right-click menu's Copy copies the Markdown. A hovered code block shows Wrap and Copy; a table shows Copy. A multiple-choice option stays a button (`learn/text_select.rs`; Macklin, November 1, 2026). A finished selection shows **Add to Tutor** under its end (and in the right-click menu): the passage goes to the lesson's Tutor as a quote chip (the chat a Tutor pane on screen shows, else a new chat) (`learn-selection`) naming the test and where in it, such as "question 5 · solution"; the selection then clears. The strip of question numbers marks right (green), partly right (amber), wrong (red) and waiting (outlined).

## The thoughts box and the answer box

Both are the note editor, embedded (as the chat's composer is): Markdown with its live preview, a visible caret and selection, math, code and links. The old text area (no visible caret or selection) is gone from tests. A free response is written into the test's note when the learner leaves the question (as the thoughts are).

The thoughts and time are written on leaving a question even before it is answered (a response with no `answered`, `chosen` or `#### Answer`), and a written answer cleared is written as no answer. A question counts as answered only with an option chosen, a written answer, or its code submitted (`Question::is_answered`), wherever answers are counted (October 30, 2026: before, a code question's thoughts waited for Submit, and clearing a written answer left the old one saved).

## The agents

- **The question researcher and verifier** write and check every type: a free-response question needs `### Answer` and a rubric; a code question needs `file`, `language`, `### Starter`, `### Answer`, and a `check` script written beside the file when the skill is about working code. The verifier runs the check against the reference answer (and the starter) in a scratch copy, never at the question's file path.
- **The quiz writer** mixes types to fit the Bloom level: multiple choice for remember and understand, free response for explain and analyse, code for apply and create in a coding lesson; and sets `time` where pacing matters (a capstone, a timed drill), never as a penalty, with `write_test`'s `times`.
- **The tutor** grades with `grade_answers` as above, with Socratic feedback, and its teaching loop reads the grades and feedback with the thoughts.
- **Tools:** `add_pool_questions` and `write_test` check each type's required parts (and `write_test` that no two code questions share a file); `read_results` shows answers, check output, grades, feedback, thoughts and which answers wait; `grade_answers` is new (the tutor's).
