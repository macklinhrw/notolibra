## Questions: the format

A question is a `##` section of a pool note or a test atom, with the same fields whatever its type:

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

- **`type`:** `multiple-choice`, `free-response` or `code`.
- **`objective`, `bloom`, `difficulty`** (1 easy to 5 hard, relative to the objective) and **`source`**. A pool question also has `provenance`, `adapted` when it was changed, and the fields the pool keeps: `verified`, `repaired`, `rejected`, `used`, `for: practice`.
- **`time`:** optional (`90s`, `5m`, `1h 10m`). A guide the learner sees counting down, never a limit.
- **`### Answer`:** the reference answer (free response: prose; code: one fenced block). Hidden until the test is finished.
- **`### Rubric`:** what full credit needs, as a list with weights adding to 1. Required for free response, recommended for code.
- **`### Solution`:** the reference path, step by step. A pool's multiple-choice question needs one; the other types' `### Answer` serves as theirs.
- **`### Explanation`:** what the learner reads in review, for every type.

**Multiple choice:** `- [ ]` options (at least three) with one `- [x]`, and `← misconception: …` after each distractor, which the learner never sees. The app grades it: right is 1, wrong is 0.

**Free response:** the learner writes Markdown. It needs `### Answer` and `### Rubric`. The tutor grades it against them.

**Code:** it needs `language`, `file`, `### Starter` and `### Answer`, each code part one fenced block.

- **`file`:** relative to the lesson's folder and unique to the question. The app makes it from the starter the first time the question opens and never overwrites it.
- **`check`** (optional): a command run with `/bin/sh -c` from the file's folder when the learner submits. Exit status 0 passes. Its output (at most 8,000 characters) goes to the grader, and it is stopped after 30 seconds.
- **Graded** by the tutor from the code, the check's result and the rubric. In a practice the check grades it alone (pass is 1, fail is 0), so a practice's code question needs a check that tests what the prompt asks and nothing more.

**A response** is written by the app under `### Response`, and is never edited: `answered`, `seconds` and `over`; for multiple choice `chosen` and `correct`; for the other types `#### Answer`, and for code the `check` result with `#### Check output`. Then `grade` (0 to 1) and `graded` (`app`, `tutor` or `self`), `#### Feedback` and `#### Thoughts`.
