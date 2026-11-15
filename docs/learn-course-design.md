# Learn: lessons shaped like courses

Status: **designed and built November 2, 2026** (Macklin: "Okay now lets apply our design, do a comprehensive update/redesign to the learn applet. We will need to also consider the UI/assignment/etc interaction layer and make sure it is completely polished."). This is milestone 4 of the [Learn applet](learn.md). It changes how a lesson is planned ([the lesson pipeline](learn-pipeline.md)), what a learner is given to study, how a skill is measured, and when a lesson is finished. [What this replaces](#9-what-this-replaces) lists the earlier decisions it changes. [learn.md](learn.md) describes the app's screens; [Built](#built) below says where each part lives and what isn't built yet.

Revised the same day from the research in [Learn: the zone of proximal development, and finding a learner's edge by questions](research/learn-zpd-and-probing.md), at Macklin's request ("what's most important i think is primary sources and research", meaning research papers). The revision changed the measurement (slips, a larger full measure, the bar chosen from its error rates), placement (a probabilistic search instead of a binary one), the re-check loop, how help is set, the first contact with a skill, and mixing confusable skills. [Principles](#principles) lists what the design rests on.

## What Macklin asked for

November 2, 2026, after comparing the Learn applet's lessons with the courses the adaptive-teacher skill made:

- **The gap:** "I'm noticing maybe an important methodological gap in the way the learn applet plans and creates lessons … what is our relation with 'assignments' or this general concept of longer-form asynchronous work (as opposed to quizzes) that is more practical application by doing, and subsequently revealing gaps in your own understanding of the content." And: "Right now our primary modality is explainers, which are decent, but what about courses that operate through delegating content exposure to watching high quality lecture videos, reading content from a textbook directly, so on."
- **A grade made of parts, without the past held against you:** "think about how traditional university courses grade you -- it is not just one area or another, they weight many different areas, and the grade can be thought of as mastery. But I also think the traditional way of grades is inflexible in that just because you failed a quiz a week ago doesn't mean you haven't mastered its contents since."
- **Reassess until mastery:** "in traditional courses it is designed for everybody to keep pace, but ours we can simply re-assess with different questions (designed using our question pools methodology) till the learner reaches the mastery level required to advance to the next part of the course (or finish the course)."
- **Luck is a measurement problem:** "multiple choice questions are more likely to get lucky, and even my hypothesis is multiple choice Qs were originally made to make grading and management easy, but we don't have that issue in an LLM operated course where grading, retesting, personalized focus., etc are cheap … If we have an accurate measurement and discard the play of luck, then we can simply replace old scores without doubts."
- **Adapting to the learner:** "if the learner demonstrates the ability that they sufficiently advanced they don't need reassesment on other things. For example if I take a course on algebra, then go off and learn calculus on my own then come back, i don't want to be forced to go through all the algebra content in my mathematics course: it should be flexible and adapt, maybe a reassesment then course-adjustment: these should be standard operations available in the course and the key part of what it means to be 'adaptive' -- it adapts to the learner and tries to judge their level and re-adjust the course around them."
- **Why diagnostics were turned off:** "The main issue with diagnostics is they were only a couple questions per skill, and multiple choice, meaning if I got two lucky guesses the two proofs of my mastery were both 100% making my mastery of the skill 100%."
- He agreed to the rest of the proposal as discussed ("Your other ideas sound good as well"): evidence from more than tests, forgetting counting both ways, and the grade's breakdown shown. Then: "Go ahead, and be thorough in your work, no cutting corners."

His design note already named both halves of the gap. It says LLMs "are decent at explaining but not great. Top university courses like MIT and Stanford's seem much better: lecture and learning materials like lecture notes". It also sets aside *k*, "the skill of combining them", "for now" (`00-09 Meta/01 Inbox/202610280224 - building an adaptive teaching system.md`). Assignments are where *k* is practised and measured.

## What the comparison found

The lessons Learn made (`Learning/` in the vault: micrograd, Makemore Parts 1 and 2, Probability theory basics) were compared with the adaptive-teacher skill's courses (`~/.claude/skills/adaptive-teacher`; in the vault: `40-49 Art/41 Art Course`, `90-99 Health/95 Body Recomp`, `50-59 Coding/52 Learning/52.25 Interview Prep`, and `52.24 Reinforcement Learning`).

| | Learn's lessons | The adaptive-teacher skill's courses |
|---|---|---|
| Unit of work | An atom: one objective, about 17 minutes (a 10-minute explainer and a 7-minute quiz; Makemore's budget) | One sitting's assignment, 25 minutes to 4 hours, with a stopping point |
| Who teaches | An LLM explainer per skill. The source videos and textbook are only inputs for the agents ("content ranges") | The source itself: Drawabox Lesson 1, Hampton ch. 2–3, Sutton & Barto §§1.1–1.3 (23 minutes, with optional audio), Ctrl+Paint videos. Generated material fills gaps only (interview prep's refresher videos) |
| Evidence | Multiple choice, short free response, a small code function | The work: drawing pages, a NeetCode attempt and where it got stuck, a mock-interview transcript, a training log |
| How gaps show | Distractors built on misconceptions, and the thoughts box | Doing the work: "long lines curve" on Drawabox 1.02 |
| Spacing | New quizzes on FSRS dates | A cold redo of the whole problem 3–7 days later; a fresh problem from outside the list; a benchmark re-run every 12 weeks |
| Size | Makemore: 21 atoms for about 6 hours. Probability: 61 atoms (37 skills, 24 memories) | Art: about 23 rungs in six branches over months. Interview prep: 150 problems and about 33 mocks |

The skill states the rule Learn was missing (`references/source-research.md`, "Find the teacher before becoming one"): "When a strong authored treatment of the next topic exists, route the learner to it and spend the course's effort on sequencing, checking, and repairing around that artifact … Generated explanation is orientation and glue; it is not automatically the curriculum."

Where the gap shows in Learn's lessons:

- **Micrograd.** The researcher found Karpathy's own exercise notebook and rated it "the best human-written assessment". The pipeline cut it into pool questions. The skill *Rebuild micrograd's Value engine and MLP from a blank file and train it* is tested by five multiple-choice questions; the learner never opens a blank file.
- **Makemore.** The goal is to solve the exercises in the two videos' descriptions unaided. The curriculum maps its 14 skills onto those exercises (the table at the end of `Research/Curriculum.md`), but the exercises have no place in the lesson: every atom could reach 90% while the goal is never attempted. The videos, the learner's real first exposure, aren't in the queue either; "watch P2 01:48–32:17" is only in the plan's prose. `Decisions.md` shows two failed quizzes on tensor indexing (56%, 51%) and a third queued in a course meant to take 4–6 hours. The 3-D count table and paired indexing they missed are exactly what exercise E01 needs, with the real tensor and a print statement at hand.
- **Probability.** "Only the probability needed for `torch.multinomial`" became 61 atoms, and the real project (reimplement `torch.multinomial` and validate it) is the 61st. The learner's own course text (Blitzstein & Hwang) and Stat 110's lectures 12, 13 and 16 cover the core, but neither is ever assigned; they are content ranges for the agents.

One finding cuts the other way. The skill's courses barely ran: fewer than 10 of interview prep's 150 problem notes have a logged attempt, and the art course has one logged sitting since its October 13 rebuild. Learn's lessons were taken within days (a diagnostic and several quizzes). Learn's queue and its one next step get work done; Markdown files with `…` answer fields don't. So this design brings the course's shape into Learn rather than going back to the skill.

## How the courses we draw from work

- **CS231n (Stanford).** Lectures and course notes are the exposure. Three programming assignments build image classifiers, backpropagation, convolutional and recurrent networks, transformers and generative models from scratch; then a final project. The grade is assignments 45%, a midterm 20% and the final project 35% ([course page](https://cs231n.stanford.edu/), [notes and assignments](https://cs231n.github.io/)).
- **Neural Networks: Zero to Hero (Karpathy).** Code along with the video, then the exercises in its description; micrograd also has an exercise notebook (the Makemore and micrograd lessons' `Research/Sources.md`).
- **Stat 110 (Harvard).** Lecture videos and the book (Blitzstein & Hwang). Eleven Strategic Practice and Homework documents: strategic practice problems grouped by theme, with solutions, then homework that requires "figuring out the relevant strategies and tools" ([Strategic Practice and Homework](https://stat110.hsites.harvard.edu/strategic-practice-problems)).
- **Drawabox.** Read a lesson, do a set number of homework pages, get critique, redo what was flagged. Its 50% rule keeps free drawing beside study (the art course's `sources.md`).
- **Sutton & Barto.** Exercises sit inside the reading, and programming exercises reproduce the book's experiments (the RL course's `curriculum.md`).

The shared pattern: exposure goes to a strong source with an author; the course spends its own effort on assignments and feedback; quizzes and exams are occasional checkpoints, not the main loop.

Three bodies of research describe the same shape:

- **4C/ID** (van Merriënboer and Kirschner, *Ten Steps to Complex Learning*). A programme is built from learning tasks (whole tasks, the backbone), supportive information (the theory behind the tasks' non-routine parts), procedural information (how-to given when it's needed) and part-task practice (drill for what must become automatic) ([SWOV summary](https://swov.nl/en/publicatie/four-component-instructional-design-model), [overview](https://web.cortland.edu/frieda/ID/IDtheories/8.html)). The book names compartmentalization, fragmentation and the transfer paradox as the problems a whole-task design addresses (its chapter 2). Learn had supportive information (explainers) and part-task practice (memories), and checks, but no learning tasks.
- **Mastery learning.** Bloom's Learning for Mastery and Keller's Personalized System of Instruction (both 1968) split material into units with formative tests. In Keller's version the learner works at their own pace from written materials, must show mastery before going on, and a learner who hasn't yet takes "other versions of the assessment" ([a brief history](https://justinmath.com/a-brief-history-of-mastery-learning/), [a model of Keller's method](https://arxiv.org/pdf/1412.0043)). That is "reassess with different questions until mastery", and it never spread mostly because new versions of each test were expensive to write and grade by hand.
- **Knowledge space theory.** A skill's prerequisites form a surmise relation: mastering *q′* implies having mastered *q*. Its standard response model (BLIM) links answers to knowledge states with item-specific **guess** and **slip** rates and Bayes' rule, and adaptive assessment asks the questions at the edge of the learner's state, where they tell the most ([kstMatrix vignette](https://cran.r-project.org/web/packages/kstMatrix/vignettes/kstMatrix.html)). This is how ALEKS places a student without testing everything.

On grading by recent evidence, a comparison of standards-based grading methods notes that "a student's most recent scores are more likely to accurately indicate the level of proficiency attained", and also that relying on a single piece of evidence, even the most recent, has its own problems (Shume, [JSARD](https://www.ojed.org/JSARD/article/download/9287/4229/72349)). The measurement below takes both: newest evidence first, but enough of it.

## The design in brief

1. **Content is the best source first.** A skill is learned from readings, videos and code-alongs from the courses the researcher found; an explainer is written only where no source serves, to bridge two sources, or to repair a misconception a check found.
2. **Assignments are atoms.** Long-form work, written as a spec with parts, checks and a rubric, done over hours or days in a real workspace, graded per skill. They are the evidence that the learner can combine skills in real work; one attempt counts for a skill as about three answers, so mastery also rests on redos and re-checks.
3. **A skill's mastery is a measurement with a confidence.** Each answer counts by how much it proves (a guess rate for multiple choice, a slip rate for every answer, nothing for a lucky answer or one made after the solution was shown). Mastery passes on the cautious end of the estimate, so few answers can never clear the bar, and the bar is chosen from how often it judges a learner rightly. Newer evidence replaces older once there is enough of it.
4. **Reassessment until mastery.** A skill not yet mastered gets short, focused re-checks with new questions, mostly written answers and code, until it is; when re-checks stop making progress, the approach changes.
5. **Adapting is a standard operation.** Success on a harder skill counts for the skills it builds on. A placement asks, one question at a time, wherever an answer would settle the most, and never decides on one wrong answer; a course adjustment credits, drops, adds and reorders, logged and undoable.
6. **A lesson has a weighted grade.** Assignments, checks, memory and a capstone, each a share, each scored by current mastery. The lesson is finished when the grade reaches the bar and its required parts are done.

Nothing is locked (October 31, 2026, stands): the learner can start anywhere and skip anything. The design changes what the queue suggests and what counts as finished, not what can be opened.

## Principles

The design follows these, each argued from research papers in [the research note](research/learn-zpd-and-probing.md#4-notolibras-principles), which gives every source, its design and sample, and how strong its evidence is. The terms are plain on purpose: "the learner's edge", "unaided" and "assisted", "placement". "Zone of proximal development" isn't used, since Vygotsky meant a way of assessing development, not a rule for pitching tasks (Chaiklin 2003).

1. **Unaided and assisted work are different evidence.** Assisted success shows what is learnable next, not what is learned (Vygotsky; Chaiklin 2003). → Help is recorded and discounts evidence (section 3).
2. **Hold a probability, never a bracket.** No single answer decides anything; every answer updates a belief (knowledge space theory, Falmagne et al. 1990; probabilistic bisection, Waeber et al. 2013). → The measurement (section 3) and placement's search (section 5).
3. **Ask the question whose answer would change a decision, and stop when none would** (computerized adaptive testing, Weiss 1982). → Placement and re-checks.
4. **Measuring and practising want different difficulty.** A measuring question tells most when the learner is about as likely to miss as to succeed; practice should be answerable with effort, the almost-learned first (Weiss 1982; Kornell & Metcalfe 2006). There is no fixed success target: the "85% rule" (Wilson et al. 2019) is a theorem about machine-learning algorithms, never tested on people. → [How hard checks should be](#how-hard-checks-should-be).
5. **The learner produces, spaced over time, and confusable things are mixed.** Retrieval and spacing work in classrooms; interleaving helps where the learner must tell similar things apart, with contrasting items next to each other, and hurts for word lists (Brunmair & Richter 2019, g = 0.42 overall, −0.39 for words). → Written and code answers first; [mixing confusable skills](#mixing-confusable-skills).
6. **Feedback belongs at the step, so the learner finishes the work.** Step-level tutoring does about as well as human tutors, answer-only checking much less (VanLehn 2011, a narrative review); support during problem solving helps (Belland et al. 2017, g = 0.46). → Assignments with parts and checks, and the tutor's help during them (section 2).
7. **Help is a hypothesis, not a ladder.** "More help after a failure, less after a success" failed a preregistered replication with 285 children (Smit et al. 2025), and adapted or fading scaffolds did no better than fixed ones (Belland et al. 2017). → [Help](#help) records which help preceded each later unaided success.
8. **Set help by the skill's measured level, and when in doubt give it.** Help gains novices more than it costs experts, and the cost is small when knowledge is measured by a test (Tetzlaff et al. 2025). For a new procedure, a worked example first; for a concept, an attempt first, then an explanation built on it (Sinha & Kapur 2021: g = 0.36 for concepts and transfer, −0.03 for procedures). → [Help](#help) and [the first contact](#the-first-contact-with-a-skill).
9. **Mastered still makes mistakes.** Students got items inside their mastered set right about 80% of the time in ALEKS (Doble et al. 2019). → Slips in the model, and the bar chosen from its error rates (section 3).
10. **The learner's own judgement is evidence, discounted.** "I already know this", "I don't know" and "this blocks me" are cheap and informative (Kornell & Metcalfe 2006; Doble et al. 2019). → "I don't know" on questions, placement on a skip, Mark what blocks you.

## 1. Content: readings, videos and explainers

### A skill's content

A skill atom's `content:` lists what it is learned from, in order. `explainer:` keeps working, as a list of one explainer.

```yaml
type: skill-atom
lesson: "[[Makemore Parts 1 and 2]]"
bloom: apply
requires: ["[[Index tensors with integer tensors]]"]
content:
  - kind: video                  # video, reading, code-along, audio, explainer
    source: "https://www.youtube.com/watch?v=TCH_1BHY58I"
    range: "01:48–32:17"
    minutes: 31
    how: code along              # read, watch, code along, listen (how to engage)
    before: "Predict the shape of C[X] when X is (32, 3) and C is (27, 2)."
  - kind: reading
    source: "[[Research/Sources/Bengio 2003 - A Neural Probabilistic Language Model.pdf]]"
    range: "§2, pp. 5–7"
    minutes: 20
  - kind: explainer
    source: "[[Trace shapes through an MLP language model.html]]"
    purpose: bridge              # first pass, bridge, repair, reference
```

- **`source`:** a web address (a video's start time goes in the address or in `range`) or a vault link: a PDF, an EPUB, a transcript, an explainer, an audio file made by the `text-to-speech` skill.
- **`range`:** pages, sections or timestamps, as precise as the content map's. A learner is never sent to "chapter 5" when §5.5 is what's needed.
- **`before`:** an optional prediction to write before starting, as the RL course's lessons do ("Before reading — 3 minutes"). Predicting first is what turns reading into a check of one's own model.
- **`purpose`** of an explainer: `first pass` when no source can serve, `bridge` between two sources or from a source to the lesson's setting, `repair` for a misconception a check found (what `extend_explainer` writes), `reference` for lookup.

### The study step

A skill's content is studied on the skill's page, in its Study section (until November 4, 2026 a page of its own, the study step), the shape of the RL course's lessons:

1. a short framing (two or three sentences: why this matters now, what to look for), written by the curriculum agent;
2. the prediction (`before`), answered in a note editor, kept in the skill's note;
3. the source at its range, opened in the app: a video in the browser at its start time, a PDF at its page, a book at its section, an explainer in Learn;
4. **Mark what blocks you:** at most one passage or moment that didn't make sense, sent to the tutor with Add to Tutor (explainers and the browser have it; the PDF reader and a video's moment, through the browser's Mark area with its timestamp, are to be added);
5. **Done**, by the learner, or by the reader's progress where the app can tell (explainers' reading records today; PDF and book positions and a video's position are open, [Engineering defaults](#12-engineering-defaults-open-for-review)). Done and the prediction belong to the item, its source with its range, so a skill can list two passages of one book.

Content is exposure, not evidence. Reading a chapter never raises mastery; the check after it does (the RL course's rule: "Reading completion alone never advances an implementation capability").

### Practice inside study

November 2, 2026, after reviewing the courses made under this design. Macklin: "what do you think about having frequent small-tests/exercises, maybe take at most 10 minutes to complete -> fire a tutor event (for corrections), after each piece of content or reading; these don't replace the bigger assignments, but frequent application/production seems like a good idea"; then "right after the content, and min 20 minutes of study"; then that missed practices should "become visible again to the user on the FSRS schedule based on review; just not counting towards mastery, similar to memories", listed "in another tab" with "sorting/filtering by unit".

November 5, 2026: the study before a practice went from 20 minutes to 10, at Macklin's request: "I think we can change the rule to at least 10 minutes, 20 minutes is a bit arbitrary and 10 minutes of reading can still be practiced". In his Japanese course most grammar skills have a single 10-minute reading, so `write_test` refused practices on 48 of 61 skills.

**Why.** In the interview course, 112 of 120 content items said only "read" or "watch". The first unit had about four hours of study before its one check, so a slip like the placement's (`.items()` read as (count, char), `for row in len(matrix)`) could sit uncorrected most of a day. The few items that asked for something ("do one problem from each set") were free text that nothing recorded. Short tests between segments of a lecture reduced mind wandering and raised final scores against the same lecture untested (Szpunar, Khan & Schacter 2013); retrieval practice beats restudy across meta-analyses (Adesope et al. 2017). This is principle 5 (the learner produces) and principle 6 (feedback at the step) applied inside study.

**What a practice is** (`learn::practice`; a test atom with `kind: practice` and `after:`, the content item it follows):

- **Where:** right after the content item that completes at least **10 minutes** of study since the skill's previous practice (or its first item; 20 minutes until November 5, 2026). Items without `minutes` count 10. One practice per item. Not after context items, and memories have none.
- **How long:** at most **10 minutes**, from its questions' `time`s.
- **What:** producing what was just studied: a small function with a check, predict-then-run, a short derivation or written answer; multiple choice only to tell a misconception apart. The questions come from the pool, marked `for: practice`: the source's own exercises first (the problems after the section just read, a lecture's pause-and-try). Checks never take them, so measuring questions aren't spent on practice.
- **When:** the queue and the study page offer it as soon as its item is marked done, before the next item. Studying the next item passes it by; it stays on the study page.
- **Grading:** multiple choice by the app; code by its check (pass: right; fail: a miss), so the learner knows at once; written answers by the learner or the tutor.
- **The tutor:** told only when there is something to correct (a miss, "I don't know", an answer waiting for a grade), with the `practice_finished` event. It corrects each miss in one short message built on the learner's answer, and records a decision when a miss shows a gap the check should aim at; a practice alone never queues a re-check.

**Never mastery.** Doing well minutes after reading overstates what is learned (Soderstrom & Bjork 2015, learning versus performance), and a check exists to measure. So a practice adds no evidence to the measure (`history` skips it), gives the skill no FSRS review, and has no part in the lesson's grade.

**Its own review schedule**, like a memory's. A practice with a miss on its first attempt gets an FSRS memory of its own, in its note's properties as an atom's is, rated from its result with the same bands as a check. A clean practice isn't scheduled. **A review** is a new test atom (`review_of:` the practice) holding the questions the practice missed, unanswered. Its code questions start from their starters, with the earlier answer kept beside the file (`summarize.2026-11-03.py`). Its result is the practice's next review. Reviews are the learner's choice: never queued, never reported to the tutor.

**The Practice tab** (the course page): every practice of the lesson, scoped Due, Missed (the default) or All, filtered by unit, and ordered by when each review is due or by unit. Each row shows the skill and the item it follows, the unit, the last result, how many reviews, when the next is due, and Review (Continue for a review started).

### The first contact with a skill

What comes first depends on the kind of skill (Sinha & Kapur 2021: trying a problem before instruction helped conceptual understanding and transfer, g = 0.36, and did nothing for procedures, g = −0.03; it didn't help in grades 2–5). A skill atom says which it is:

```yaml
knowledge: concept               # concept or procedure
```

- **A concept** (why softmax's scale shapes the loss; why the minimum of exponentials is exponential): the study step opens with an attempt, a prediction or a short problem, before the source. The explanation that follows starts from what the learner tried: the explainer agent or the tutor reads the attempt and builds on it, the single strongest feature of the productive-failure studies (g = 0.56 against 0.20 without it).
- **A procedure the learner is new to** (indexing a tensor with a tensor; a binary search over cumulative sums): a worked example first, then practice. The worked example can lose its steps one at a time as the learner fills them in, the one kind of fading with evidence behind it (Kalyuga et al. 2003).
- **A procedure the learner already partly has** (its estimate is past the pass bar): problems first, with help on request (principle 8).

The curriculum agent sets `knowledge` per skill and orders its `content:` to match; `before:` holds the attempt for a concept.

### Explainers become the glue

The explainer agent writes an explainer only where the plan says one is needed:

- **no adequate source** exists for the objective (the probability lesson's PyTorch kernels, say);
- **a bridge** between two sources, or from a general source to the lesson's setting;
- **a repair** after a check: `extend_explainer`, aimed at the misconception the answers showed, adding new material rather than restating;
- **at the learner's request** ("explain this differently").

Explainers keep everything they have now (the format, visual grounding, two reviewers, the terminology bank).

## 2. Assignments

An assignment is long-form work that applies several skills together and leaves an artifact: code, a derivation, an essay, drawings. It is where gaps show by doing, and where the design note's *k*, combining skills, is practised and measured.

### The note

An assignment is a note with `type: assignment-atom` in the lesson's `Atoms/Assignments` folder. It reads as a course handout with a Gradescope-style rubric (points per criterion), and its checks are commands judged by their exit status, as code questions' are. The assignment-builder's instructions name both.

````markdown
---
type: assignment-atom
lesson: "[[Learning chain rule and other fundamentals for https]]"
tests: ["[[Write the _backward closure for each Value operation]]", "[[Implement backward() with a topological sort]]", "[[Build Neuron, Layer and MLP classes on Value]]", "[[Train an MLP with a sum-of-squares loss and gradient descent]]"]
source: "[[Research/Sources/S4 micrograd exercises notebook]]"
provenance: adapted              # course, textbook, adapted, original
adapted: "S4 §2's operations, extended to the whole engine and a training run"
workspace: "Assignments/Rebuild micrograd"
minutes: 150
help: hints                      # hints (the tutor's hint ladder) or hints-only (never a worked solution)
capstone: true
status: assigned                 # assigned, started, submitted, grading, graded, revising, done
---
# Rebuild micrograd from a blank file

## Goal

Write micrograd's `Value` and a small MLP from an empty file, without the lecture open, and train it until the loss falls.

## Spec

- `Value` supports `+`, `*`, `-`, `/`, `**` (number exponents), `tanh` and `exp`, with numbers on either side.
- `backward()` fills `grad` on every node of the graph that built the value.
- `MLP(3, [4, 4, 1])` returns a callable whose `parameters()` lists every weight and bias.
- Training: 20 steps of gradient descent on the four examples in `data.py` bring the summed squared loss below 0.05.
- Constraints: the standard library only (`torch` is used by the checks, not by you); no copying from the lecture notebook.

## Parts

### Part 1 · The engine (60 min)

- check: python3 check_engine.py
- stop when: the check's forward and backward tests pass.
- skills: [[Write the _backward closure for each Value operation]], [[Implement backward() with a topological sort]]

### Part 2 · The network (40 min)

- check: python3 check_nn.py
- stop when: the parameter count and a forward pass match.
- skills: [[Build Neuron, Layer and MLP classes on Value]]

### Part 3 · Training (50 min)

- check: python3 check_train.py
- stop when: the loss is under 0.05 after 20 steps.
- skills: [[Train an MLP with a sum-of-squares loss and gradient descent]]

## Hand in

`engine.py`, `nn.py` and `train.py` in the workspace; a few lines on what you'd test next.

## Rubric

- Each operation's local derivative is right, checked against torch (3) · skills: [[Write the _backward closure for each Value operation]]
- A reused node's gradient accumulates (`+=`) (1) · skills: [[Write the _backward closure for each Value operation]]
- `backward()` orders the nodes so each runs after everything that uses it, once (2) · skills: [[Implement backward() with a topological sort]]
- `MLP` composes `Layer` and `Neuron`; `parameters()` is complete (2) · skills: [[Build Neuron, Layer and MLP classes on Value]]
- The loop zeroes gradients before each backward pass, rebuilds the loss every step, and the loss falls (2) · skills: [[Train an MLP with a sum-of-squares loss and gradient descent]]

## Attempts

### Attempt 1

- started: 2026-11-03T18:02:00Z
- submitted: 2026-11-04T20:41:00Z
- minutes: 165
- assist: hinted                 # unaided, hinted, post-explanation
- check: part 1 pass · part 2 pass · part 3 fail · exit 1
- score: 0.8

#### Grades

- 1: 1 · tutor · sound
- 2: 0 · tutor · misconception · "a reused node's grad is overwritten"
- 3: 1 · tutor · sound
- 4: 1 · tutor · sound
- 5: 0.5 · tutor · slip

#### Feedback

…

#### Stuck points

Part 3: the loss stayed at 6.0 after the first step. (the learner's log, part by part, as the thoughts box is)

#### Help

- 2026-11-04 · part 3 · hint 2 (smaller subproblem): "print one weight's grad after two backward calls"

## Redo

- due: 2026-11-08
- parts: 1, 3
````

- **The workspace** (`workspace`, relative to the lesson's folder): the files the learner works in, made from the starter files the first time the assignment opens, never overwritten after. Code opens in the Code applet or as a notebook; drawings are images saved there; written work is a Markdown file there. Visible checks live in the workspace.
- **Hidden material** lives in `Research/Assignments/<title>/`: the reference solution, hidden checks, and an exemplar for subjective work that is shown only after the first attempt. Research is hidden from the learner's queue and from the explainer agent, as the question pool is. The learner can still open it in the vault; that's on trust, as solutions in a textbook's back are.
- **Parts** each have a check, a stopping point, minutes and the skills they exercise, so an assignment can be done across sittings, and a part left unfinished is still evidence.
- **Subjective work** (drawing, writing, design) has a rubric of observable criteria and an exemplar. Before the tutor's critique, the learner compares their work with the exemplar and names two specific gaps, the art course's critique protocol. The learner stays the judge of taste and intent.

### Doing one

The assignment opens as a full-pane page, as a test does:

- the spec as Markdown, the parts with their status, minutes and stopping points;
- **Open workspace** (the Code applet, a notebook or Files) and **Run check** per part, its output kept;
- a stuck-points box per part (the note editor, as the thoughts box is);
- **Ask the tutor:** help is set as [Help](#help) describes and recorded under `#### Help`. With `help: hints-only` the tutor never gives a worked solution, for goals like Makemore's ("solve the exercises myself"). Otherwise a worked solution comes only when the learner asks for one, and the attempt is then `post-explanation`;
- **Hand in:** snapshots the workspace's files into the attempt (`Assignments/<title>/.attempts/<n>/`), runs every check, and sets `submitted`. The tutor hears `assignment_submitted`.

### Help

Help is how the tutor answers a learner who is stuck, in an assignment, a study step or the chat. The research behind it is in principles 6–8.

- **Set by the skill's estimate, not the last answer.** For a skill with a low estimate (under the pass bar), the tutor offers a worked example or an explanation early. For one past it, the learner starts with the problem and gets help when they ask. When unsure, it gives the help: help gains novices more (d ≈ 0.5) than it costs experts, and the cost is small (about d = −0.2) when knowledge was measured by a test, as Learn's is (Tetzlaff et al. 2025). The tutor reads each skill's estimate in `lesson_status`.
- **Help while working, not a fading schedule.** Support during problem solving is what the evidence backs (Belland et al. 2017, g = 0.46); fading it on a schedule or by performance added nothing measurable there. Fading in Learn happens by itself: as a skill's estimate rises, the tutor offers less up front. `hints-only` stays for goals that require doing it alone.
- **Feedback at the step.** In an assignment, the tutor's help is about the step the learner is on (a failing check, a stuck point), so the learner finishes the work doing most of the reasoning (VanLehn 2011). It never hands over the part's solution unless asked.
- **The order of help is a hypothesis.** The default order is the adaptive-teacher skill's: an analogy, a smaller subproblem, a hint, a partial model. But "more help after each failure" failed replication (Smit et al. 2025), so the tutor may repeat a level, wait, or jump to a worked example, and says why in `#### Help`.
- **Learn keeps its own evidence on help.** Each help entry records its kind (analogy, subproblem, hint, partial model, worked example, explanation). When a skill later gets an unaided success, the help that preceded it on that skill is linked to it in the skill's history. Over time the tutor sees which kinds of help work for this learner, which the field can't yet say in general.

### Grading and redoing

- **The tutor grades** with `grade_assignment`: per rubric criterion a grade from 0 to 1, the answer's state (`sound`, `lucky`, `slip`, `misconception`, `gap`, `confused`, as quizzes use) and feedback, reading the code or work, the checks' output, the stuck points and the help given. The learner can grade themselves as with written answers, and can dispute a tutor's grade (below).
- **The assignment's score** is its rubric points earned out of the total, from its latest graded attempt. A redo's score replaces the earlier one.
- **Each criterion is evidence** for every skill it names (section 3), and one attempt's criteria on a skill count together for at most 3 answers' worth, since they were graded from one piece of work. Assistance is per part: help recorded on a part (or a worked solution seen for it) discounts the criteria for the skills that part lists, not the whole attempt. The attempt's `assist` line is the most help any part had.
- **A redo** is due 3–7 days later for any attempt that isn't unaided with every check passing (interview prep's rule): cold, the same timebox, only the parts that failed or had help, in a fresh copy of the starter files.
- **Revising after feedback** (Drawabox's revisions) is allowed while the attempt is `revising`. A revision completes the assignment but proves nothing about doing it alone, so it counts as `post-explanation` evidence; the redo does that.

### Where assignments come from

Human-written first, as pool questions are: the course's own homework (the Zero to Hero exercises, micrograd's exercise notebook, CS231n's assignments, Stat 110's homework, Sutton & Barto's exercises), then adaptations that record what changed, then original assignments only where none serves. The researcher already notes each source's assessment material; the assignment builder (below) keeps it whole instead of cutting it into pool questions.

## 3. Measuring a skill

### What is measured

A skill's **proficiency** is how fully the learner has the skill: the chance they answer a fresh question at the skill's Bloom level correctly, unaided, apart from slips. Every answer and every rubric criterion is evidence about it. The model is knowledge space theory's response model reduced to one skill: each answer has a guess rate and a slip rate, and the estimate is a probability distribution, not a single score.

### Each piece of evidence

| | Counts as |
|---|---|
| Grade | 0 to 1, as now (a half-right answer is 0.5) |
| Guess rate | multiple choice with *k* options: 1/*k*; every other type and every rubric criterion: 0; "I don't know" (below): 0 |
| Slip rate | written answers, code and rubric criteria: 0.1; multiple choice: 0.05. Even a learner who has the skill misses this share (principle 9) |
| Difficulty (1–5, relative to the objective) | a right answer weighs *d*/3, a wrong one (6 − *d*)/3: right on a hard question proves more, wrong on a hard one less. At difficulty 3 both weigh 1. A rough stand-in for item response theory's ability-minus-difficulty; once a pool has answer history, each question's difficulty can be estimated from it instead of set by its writer |
| Assistance | unaided 1; hinted 0.5; post-explanation (a worked solution seen, a revision after feedback) 0 |
| State | `lucky` (right, with thoughts showing a guess): 0. The tutor grades a `slip` as partly right. A multiple-choice answer the tutor hasn't classified yet counts with its guess rate alone |
| Direct or inferred | direct 1; inferred through a harder skill: half per level down the graph (section 5) |

An answer's weight is the product. A rubric criterion counts as one item for each skill it names, within a cap:

**One piece of work is one unit of evidence.** Criteria graded from the same attempt aren't independent: one misunderstanding fails several of them at once, and one insight passes several. Test measurement calls such a cluster a *testlet*. Treating its items as independent "substantially overestimates" a test's reliability (Sireci, Thissen & Wainer 1991), and the cluster is better scored as one unit (Wainer & Kiely 1987). So an assignment attempt's criteria on one skill count together for **at most 3 item-equivalents**, scaled evenly so the share met is kept: four criteria all met count as three right answers, six with two missed as two right and one wrong. Questions in a test that share one stimulus (one code listing with several questions on it) are a testlet too, with the same cap, and the quiz writer marks them `group: <name>`. Separate questions on separate stimuli aren't capped.

**"I don't know"** is offered on every question, multiple choice included. It counts as a wrong answer with no guess rate, so it costs nothing a guess wouldn't, saves the learner's time, and takes the dilution of guessing out of the measurement. ALEKS offers it for the same reasons (Doble et al. 2019).

### The estimate

- Start from no opinion (uniform). For each piece of evidence, the chance of a right answer is *q* = *c* + (1 − *c* − *s*)·*p* for proficiency *p*, guess rate *c* and slip rate *s*; the grade's right and wrong parts update the distribution by their weights. It is computed on a grid of 2,001 points, which is exact enough and fast.
- **The estimate** is the distribution's mean. **The low end** is its 20th percentile and **the high end** its 80th: the learner is 80% likely to be above the low end.
- **Passed** (the suggestions move on): the low end at 0.6 or more.
- **Mastered:** the low end at the lesson's threshold (default 0.8) or more, and held: FSRS stability of at least 7 days (`HELD_STABILITY`, as now). The 7 days supply the delayed check that durable learning needs; a re-check the same or next day only shows a repair landed.
- **Shown mastery** (the cards, the ring, the grade) is the estimate times how well it has held (stability against 7 days), as the last score times held is now.
- **Needs more evidence** shows while the low end is under the threshold and the high end over it: the answers so far can't tell. This replaces "N more questions needed".

Everything is computed from the notes when the library is scanned (test responses, assignment attempts, evidence entries), so the notes stay the only record and a change to the model's parameters re-scores every lesson's history the same way.

### Newer evidence replaces older

Evidence is taken newest first, by occasion (a test, an assignment attempt, a piece of evidence from conversation), until it adds up to **a full measure: 15 item-equivalents.** The occasion that crosses 15 counts at the fraction that fits. Anything older is history: kept in the notes and the log, shown in a skill's history, used by the tutor for diagnosis and by FSRS, but not in the estimate.

So a failed quiz stops counting once enough newer work shows the skill, and a mastered skill whose newest work fails stops being mastered. A single new answer can't erase a long record, which is the one-measurement problem the grading literature warns about (Shume).

### Choosing the bar from its error rates

No bar is free of mistakes: a learner who has the skill still slips, and one who doesn't still gets some right. So the bar and the full measure are chosen by how often they judge a learner correctly. This is how often a learner is judged mastered or passed on a full measure of 15 written answers, by the share of fresh questions they truly get right:

| True rate of right answers | Judged mastered | Judged passed |
|---|---|---|
| 0.6 | 0.03 | 0.40 |
| 0.7 | 0.13 | 0.72 |
| 0.8 | 0.40 | 0.94 |
| 0.85 | 0.60 | 0.98 |
| 0.9 | 0.82 | 1.00 |
| 0.95 | 0.96 | 1.00 |

A learner who gets 90% right (one slip in ten) is judged mastered 82% of the time; one at 70% only 13% of the time. Between them is a grey zone that more evidence narrows. The first version of this design (a full measure of 10, no slip rate) judged the 90% learner mastered only 35% of the time; the research note found that, which is why the full measure grew and slips entered the model. A 0.9 bar can't be reached on 15 answers at all, so the lesson's default threshold is **0.8** (it is 0.9 today).

The right answers that reach each bar, among *n* written answers:

| *n* | Mastered | Passed |
|---|---|---|
| 3 | not reachable | 3 |
| 5 | not reachable | 4 |
| 7 | 7 | 6 |
| 10 | 10 | 7 |
| 12 | 11 | 9 |
| 15 | 13 | 10 |

So mastery needs at least seven answers' worth of evidence, and then tolerates a slip in every seven or eight.

Cases, with a full measure of 15 and the bar at 0.8:

| Evidence | Estimate | Low end | Passed | Mastered |
|---|---|---|---|---|
| Two multiple-choice answers right (the old diagnostic's case) | 0.67 | 0.456 | no | no |
| Four multiple-choice right | 0.78 | 0.628 | yes | no |
| Two written answers right | 0.75 | 0.585 | no | no |
| An assignment: four criteria on the skill, all met (counts as 3) | 0.80 | 0.669 | yes | no |
| That assignment, then three written answers right | 0.88 | 0.795 | yes | no (just under) |
| That assignment, then its cold redo (four met) | 0.88 | 0.795 | yes | no (just under) |
| The assignment, its redo, then a clean re-check of 4 | 0.92 | 0.864 | yes | yes |
| Nine of ten written answers right | 0.88 | 0.798 | yes | no (just under) |
| A failed quiz (2 of 5), then a clean re-check of 4 | 0.70 | 0.572 | no | no |
| A failed quiz, then an assignment (6 criteria met, counts as 3) | 0.66 | 0.522 | no | no |
| A failed quiz, then that assignment and a clean re-check of 4 | 0.79 | 0.681 | yes | no |
| A failed quiz, then three clean re-checks of 4 | 0.89 | 0.826 | yes | yes |
| A long clean record, then one wrong answer | 0.92 | 0.867 | yes | yes |
| A long clean record, then two wrong of four | 0.88 | 0.815 | yes | yes |

The tables come from `scripts/learn/mastery_model.py` (`python3 scripts/learn/mastery_model.py`, with NumPy), which states the model in a few lines and prints them; `native/crates/learn` will carry the same cases as tests.

### Question types follow

Since evidence is weighed by how much it proves, the question mix changes with it:

- **Apply level and above:** written answers, derivations and code by default; at least two-thirds of a check's evidence weight from them.
- **Multiple choice** where it measures best: remember and understand, a diagnostic's quick spread across many skills, and telling misconceptions apart (each distractor names one). Its guess rate is counted, so it is never wrong to use, only slower to convince.
- **Every written and code question has a rubric**, which the verifier checks can be graded.

### How hard checks should be

Measuring and practising want different difficulty (principle 4):

- **Placement questions** are pitched where the learner is about as likely to miss as to succeed, since that is where an answer tells the most (Weiss 1982).
- **Re-checks and quizzes** are at the objective's Bloom level, at a difficulty the learner can answer with effort. Questions that are too easy prove little; questions far beyond the learner are mostly guessing or giving up.
- **No fixed success target.** The "85% rule" isn't adopted: it was derived for machine-learning classifiers and never tested on people (Wilson et al. 2019). The quiz writer uses the skill's estimate to pick difficulty, not a target rate.
- **When time is short, the almost-learned comes first** (the region of proximal learning: Metcalfe & Kornell 2005; Kornell & Metcalfe 2006, laboratory studies). The queue already favours skills nearest passing; re-checks on skills far from it wait for the repair.

### Mixing confusable skills

Interleaving, mixing kinds of problem in one session, helps where the learner must decide which rule, method or category applies, and the benefit comes from contrasting items placed next to each other (Brunmair & Richter 2019: g = 0.42 overall; 0.73 when contrasting items came one right after another, 0.22 and not significant when time separated them, 0.51 with other items between them, from only 17 effect sizes; −0.39 for words, where blocked study won).

- **Re-checks and FSRS-due quizzes mix confusable skills,** with questions on contrasting skills placed one after another, so the learner must first decide which applies: the chain rule against the product rule, two tensor operations with similar signatures, two distributions with similar shapes.
- **The quiz writer finds the pairs** from the graph (skills that share a prerequisite and are taught near each other) and from `misconception` answers that confused one skill with another. The curriculum agent can also name them: `confusable: ["[[Other skill]]"]` on a skill atom.
- **Not mixed:** a re-check aimed at a single gap stays on that gap; word-like memory atoms (names, vocabulary, definitions) aren't interleaved; and nothing is mixed for its own sake.

### When the grader is wrong

The tutor's grade is now the measurement, so a wrong grade is the new kind of luck.

- **Every grade carries feedback** tied to the rubric and the reference answer.
- **Dispute:** on a graded answer, the learner can disagree with a reason. The tutor re-grades with the reason in view, or the learner's own grade stands, marked `graded: self (disputed)`. Disputes are logged in `Decisions.md`; a run of them on one question sends it back to the verifier.
- **The verifier** grades each new written and code question's reference answer and two planted wrong answers against its rubric before the question is used, so a rubric that can't tell them apart is caught first.

### FSRS

Each occasion still gives each skill it covers one FSRS review, rated from its evidence-weighted grade with today's bands (under 50% Again, under 75% Hard, under 100% Good, all right Easy at an average difficulty of 3.5 or more, else Good). Lucky answers and post-explanation work are left out of the rating. A diagnostic and a placement give reviews too (section 5). FSRS keeps deciding when a skill is due a re-check, and stability keeps deciding how well it has held.

### Evidence from conversation

`record_evidence` (designed in the pipeline's phase 3) writes an entry in the lesson's `Evidence.md`, so conversation evidence is a note like everything else:

```markdown
- 2026-11-03 18:40 · [[Index tensors with integer tensors]] · grade 1 · written · unaided · difficulty 3 · "explained why C[X] is (32, 3, 2) unprompted" · [[chat link]]
```

It counts as a written answer with the given assistance. The tutor records only what the learner produced (an explanation, a prediction, a fix), never agreement with the tutor's own words.

## 4. Reassessment until mastery

Mastery learning is the best-founded part of this design. In Bloom's studies, as VanLehn (2011) re-reads them, classes paced by mastery gained about one standard deviation over ordinary ones, and tutored groups held to a 90% bar instead of 80% gained more again: the height of the bar mattered. Keller's version, self-paced, gave a learner who hadn't reached mastery another version of the test.

- **After any occasion** that leaves a skill not mastered, the tutor queues a **re-check:** a short test (about 5–10 minutes, set with `time`) of new pool questions aimed at the parts that failed, as the answers' states showed them, mostly written and code, mixed with confusable skills where [Mixing confusable skills](#mixing-confusable-skills) applies.
- **It is soon,** not on FSRS's date: the same day or the next, after the learner has had the repair (a section, a reading, a smaller exercise). A soon re-check shows the repair landed; the 7-day `HELD_STABILITY` requirement then supplies the delayed check that durable learning needs. Both are kept.
- **It repeats** with new questions until the skill is mastered. A taken test is still never retaken; each re-check is a new test atom.
- **No progress changes the approach.** When two re-checks in a row bring no progress (the estimate didn't rise, or its high end is still under the pass bar), the next move can't be another re-check alone: it must change what the learner studies (a repair explainer, a different source, a worked example, a smaller assignment, splitting the skill, or a missing prerequisite). The trigger is no progress, not "not yet mastered": with slips, a learner who answers 90% right can stay short of mastered for a while while doing fine. This is the PATS paper's warning about tutors collapsing onto one move, seen in the Makemore indexing quizzes.
- **A re-check counts in full** once taken; the full-measure rule decides how much of the past it replaces.
- **Clarified November 10, 2026** ([the review](research/learn-pipeline-review.md), finding 7). A re-check follows an occasion where something on the skill failed. When every answer was right and the skill is only short of evidence, it gets a short re-check if it isn't passed yet, and none if it is: its assignment, its scheduled checks and the week held bring it to mastery. Before this the tutor's menu said `continue` after a mostly sound result while the first rule above asked for a re-check, and a first quiz can never master a skill.

## 5. Adapting: credit, placement and course adjustment

### Success counts for what it builds on

A right answer on a skill shows the skills it was built on. Each piece of direct evidence on a skill is also evidence on:

- the skills its question or rubric criterion lists in `uses:`, at half weight (the question researcher and assignment builder tag what a question actually exercises); or, without `uses:`,
- the skills it `requires`, at half weight, and theirs at a quarter, and no further.

Only **successes** flow down, the right part of a grade. A failure doesn't say which part failed; the tutor attributes it by diagnosis instead: a `gap` state names the prerequisite (`gap: [[…]]`), and that answer counts as a failure for the named skill at full weight. This is the practical answer to the design note's *C = mA + nB + kD*: success propagates mechanically, failure by diagnosis, and no weights are estimated.

A skill whose estimate rests mostly on this credit is **placed** (below) until it has direct evidence of its own. Inferred evidence ages like any other (it is in the full measure), and a later failure in real work reopens only the gap it shows (the adaptive-teacher skill's rule: "a failure opens only the demonstrated gap"). A success also gives each prerequisite it credits an FSRS review at the occasion's rating, so its stability builds with use.

### Placement (reassessment)

A placement answers "where should this learner start?", not "is this mastered?". It is a test atom, `kind: placement` (a diagnostic becomes the lesson's first placement), written question by question by the quiz writer from the pool, each question chosen after the last answer. "Binary search" is the right idea for which question to ask next, but the wrong procedure: plain bisection trusts every answer, and answers here are noisy (guesses, slips). The methods that work with noisy answers, adaptive testing (Weiss 1982: the same reliability from about half the questions), knowledge space theory's assessment behind ALEKS (Falmagne et al. 1990; Doble et al. 2019) and probabilistic bisection (Waeber et al. 2013), all keep a probability over what the learner knows and ask where it is most uncertain. So does this one.

1. **Start where the learner probably is.** If the learner reports study beyond the lesson ("I took calculus since"), start at the most advanced skills they may have. Otherwise start in the middle of the lesson's graph, where an answer splits it most: a failure at the top tells little when most learners would fail it (Falmagne et al.'s worked example).
2. **Each skill keeps its estimate** (section 3), and every answer updates it.
3. **Ask next where an answer decides the most.** For each skill not yet decided, weigh how uncertain its pass decision is (the chance it is past the pass bar, nearest one half) by how many other undecided skills the answer would settle: the skills it requires, which a success credits (below), and the skills built on it, which a failure leaves not worth asking about. Ask a written or code question on the skill with the highest weight.
4. **One wrong answer never decides.** A skill is decided *not yet* when the high end of its estimate falls under the pass bar. That takes at least two wrong answers, or a `gap` the tutor diagnosed (one wrong answer leaves the high end at 0.605, just over the bar; the model allows for a slip). Skills built on a skill decided *not yet* aren't asked about in this placement (knowledge space theory's surmise relation: not knowing a prerequisite makes knowing what rests on it unlikely). They aren't marked failed either.
5. **Stop** when every skill near the learner's edge is decided, passed or not yet, or at the placement's time budget (default 20 minutes).
6. **"I don't know"** is on every placement question, and counts as a wrong answer without a guess rate.

A placement's results count as evidence like any test. This reverses November 1's rule that a diagnostic adds nothing, for the reason Macklin gave: the problem was two multiple-choice questions per skill read as 100%, and under this measurement two right multiple-choice answers read as 0.67 with a low end of 0.46.

**Placed.** Credit flowing down is weak evidence per prerequisite, by design:

| Right written answers on a skill | Its prerequisites (half weight): estimate, low end | One level further (quarter): estimate, low end |
|---|---|---|
| 2 | 0.67, 0.45 | 0.60, 0.34 |
| 4 | 0.75, 0.58 | 0.67, 0.45 |
| 6 | 0.80, 0.67 | 0.71, 0.53 |
| 8 | 0.83, 0.72 | 0.75, 0.58 |

So a placement that clears a top skill with two answers leaves the skills under it far from passed, and the queue would send the learner back through them, the opposite of what placement is for. A skill whose estimate rests mostly on inferred credit, with an estimate of 0.6 or more, is marked **placed**. A placed skill:

- isn't suggested as new or for a re-check, so the learner starts above it;
- counts in the grade at its shown mastery, like any skill;
- passes or is mastered by the usual bars once evidence reaches them, most often from later work on the skills above it (six right answers on a skill above pass its prerequisites);
- loses the mark when direct evidence on it fails, which opens only that gap.

The prerequisite of an algebra lesson that a learner shows in calculus work is never re-taught, but it is still measured as the learner keeps working.

**When a placement is offered** (as the tutor's suggestion, never forced):

- the learner says they have learned something since ("I took calculus since");
- they come back after a break (14 days without opening the lesson);
- an assignment or check shows ability well beyond where the course has them;
- several checks in a row pass fast and clean;
- **I already know this** on a skill: a short placement on it and what it builds on, offered with the skip. The skip still works without it. A skill set aside as known (this, or `retire_atom` as known) counts its content as done for the cards taught on its pages, so its vocabulary still joins the reviews (November 5, 2026; Macklin asked for it after the TOBIRA placement left Beginning Lessons 1–3's words untaught; [language courses](learn-language-courses.md#taught-when-set-aside)). Dropped from the plan, it teaches nothing.

### Course adjustment

After a placement, a check or an assignment, the tutor adjusts the course with `record_decision`, whose move menu grows. Each decision is logged in `Decisions.md` with its analysis and can be undone (the pipeline's design):

| Move | What changes |
|---|---|
| `credit` | records placement or inferred credit as passed or mastered (no change of its own beyond the evidence; named so the log reads clearly) |
| `retire_atom` | a skill, memory, reading or assignment dropped from the plan as no longer needed |
| `add_atom` | a missing prerequisite or a new assignment |
| `split_atom` | a skill too broad to diagnose |
| `reorder` | the sequence |
| `change_content` | a skill's readings, videos or explainers (swap a source, add a repair) |
| `assign` | an assignment brought forward, deferred, shortened to its failing parts, or replaced |
| `reweight` | the lesson's grading breakdown (section 6), for instance when assignments drop out |
| `reassess` | queues a placement |

Adjustments within the lesson's goal are automatic, logged and undoable, as Macklin decided for the plan's changes on October 29, 2026 ([learn-pipeline.md](learn-pipeline.md)). Changing the goal itself, or retiring a whole unit, is asked first, as the adaptive-teacher skill asks before mission changes.

### Across lessons

A calculus lesson's evidence should count for an algebra lesson's skills. That needs atoms matched across lessons, the open de-duplication question ([learn.md → Engineering defaults](learn.md#engineering-defaults-the-notes-open-questions)). Proposed: a skill may name `same_as: ["[[Other lesson's skill]]"]`, written by the curriculum agent after `find_atoms`, and evidence on either counts for both. Until that is built, a placement in the algebra lesson does the same job.

## 6. The lesson's grade and when it's finished

The lesson note gets a grading breakdown, written by the curriculum agent the way a syllabus is:

```yaml
grading:
  - part: assignments          # assignments, checks, memory, capstone
    weight: 0.5
    required: true             # every assignment in it must pass for the lesson to finish
  - part: checks
    weight: 0.2
  - part: memory
    weight: 0.1
  - part: capstone
    weight: 0.2
    required: true
mastery_threshold: 0.8
```

- **assignments:** the mean of the scores of the lesson's assignments not marked `capstone` (latest graded attempt; a redo replaces), each counted as 0 until handed in.
- **checks:** the mean shown mastery of the lesson's skills (estimate × held).
- **memory:** the mean recall of the lesson's memories that are ready (their skill begun), as today.
- **capstone:** the score of the assignments marked `capstone: true`.

A part with nothing in it drops out, and the rest are scaled to 1. **The grade** is the weighted sum. The grade is current: like each skill's measure, it moves with new evidence and with forgetting.

**A lesson is finished** when its grade reaches its threshold and every assignment in a `required` part has passed (its score at the threshold or more, from an unaided attempt or a passed redo). This replaces "every atom mastered". Finishing sets `status: done`; a finished lesson keeps its memories in the reviews and its skills in FSRS, so the grade can slip and a re-check is suggested when it does.

## 7. The queue and the dashboard

The day's queue, per lesson, in this order:

1. memories due, most overdue first (as now);
2. work in progress: a test left part-way, an assignment started, a redo due;
3. re-checks queued by the tutor, and skills due by FSRS with no test waiting;
4. the next unit: its study step (content), then its check, then its assignment, once each skill it tests is passed, placed or skipped (evidence alone, such as a placement's miss, isn't enough: November 2, 2026);
5. new atoms in the lesson's order.

Daily limits move from atom counts to time: each item has minutes (a study step's `minutes`, a test's question times, an assignment part's), and the queue fills the lesson's minutes a day. The atom counts stay as a cap. Assignments are sized to fit in parts no longer than the lesson's time a day.

**The dashboard's one next step** gains: Watch *Part 2 · 01:48–32:17*, Read *§5.5 · pp. 255–260*, Continue *Rebuild micrograd · part 2 of 3*, Hand in *…*, Redo *… · parts 1, 3*, Re-check *Index tensors · 5 min*, Waiting for the tutor's grades.

**The grade** shows under the lesson's title: the total against the threshold, and each part as a small bar with its weight, the part holding the total back named ("Assignments 40% of 50%: E02 not handed in").

A skill's **card** shows its estimate with its range as a thin bar (low end to high end), "needs more evidence" while undecided, "placed" when it rests on credit through a harder skill, and its evidence by occasion, newest first, with what the full measure includes and the help that came before each unaided success.

The **graph** gains assignment nodes (beside tests, in their own colour) with dashed edges to the skills they test, and readings as part of their skill's card, not as nodes.

## 8. Planning a lesson

### Stages

| Stage | Change |
|---|---|
| `research` | The researcher also records each candidate course's **structure**: per unit, what it assigns to read or watch (with ranges), its assignments and projects, its checks, and how it grades (weights). Each source is marked exposition or reference, with its medium and style (the adaptive-teacher skill's source rules). |
| `curriculum` | Plans **backwards from the deliverables** (below). Writes the units, the grading breakdown, the content per skill, and the atoms. |
| `questions` | Production questions first, with rubrics and `uses:` tags. The assignment builder turns each planned assignment into an assignment atom. |
| `diagnostic` | Becomes the first **placement**, asked question by question where an answer settles the most (section 5). It counts. |
| `rebuild` | A course adjustment from the placement. |
| `teaching` | The loop with assignments, re-checks and adjustments. Ends when the lesson is finished (section 6). |

### Planning backwards

The curriculum agent, in order:

1. **The deliverables.** What the goal asks the learner to be able to do, as assignments: the courses' own homework first. A capstone that shows the goal (Makemore: Part 2's last description exercise; the probability lesson: reimplementing `torch.multinomial`).
2. **The units.** Each assignment's unit: what to read or watch before it (source ranges first; an explainer only where the plan needs glue), the skills it exercises, and a short check between the reading and the assignment.
3. **The atoms.** Skills and memories as the vocabulary for diagnosis: an atom for each idea a learner can fail at separately and that an assignment exercises. Not one atom per sentence of the source: if a skill would never be checked apart from its neighbours, it is part of them.
4. **The grading breakdown** and the required parts.
5. **The sequence:** units in order, each study → check → assignment → re-check as needed.

`Research/Curriculum.md` gains a Units section with these, and the plan paragraph per skill names its content and its purpose.

For example, Makemore would become about four units: Part 1 revisited (already watched), then its exercises E01–E05 as assignments; Part 2's first half (01:48–32:17, coded along); its second half; then Part 2's exercises E01–E03, the last as the capstone. Every exercise has `help: hints-only`, as the goal asked, and perhaps ten skills serve as the vocabulary for diagnosis, rather than 21 atoms with the exercises outside.

### Roles

| Role | Change |
|---|---|
| `researcher` | Records course structure and grading; marks exposition and reference. |
| `curriculum` | Plans backwards; writes units, content lists, grading; sets each skill's `knowledge` (concept or procedure), orders its content to match, and names `confusable` skills. |
| `assignment-builder` (new) | Turns a source's assignment into an assignment atom: spec, parts, starter files, visible and hidden checks, rubric with each criterion's skills, reference solution and exemplar in `Research/Assignments/`. Keeps human-written assignments whole and records any adaptation. |
| `question-researcher` | Production questions first; rubrics; `uses:` tags; hands whole assignments to the assignment builder instead of cutting them up. |
| `question-verifier` | Also verifies assignments: runs the reference solution through every check, runs the starter files to see they fail as expected, grades the reference and two planted wrong answers against the rubric. |
| `quiz-writer` | Writes re-checks aimed at the failed parts, mixing confusable skills back to back where they apply; picks each placement question by where an answer settles the most (section 5); pitches difficulty by purpose ([How hard checks should be](#how-hard-checks-should-be)); production-first mix; "I don't know" on every question. |
| `explainer` | Writes only the explainers the plan or a repair calls for; told the purpose (`first pass`, `bridge`, `repair`); for a concept, starts from the learner's attempt. |
| `tutor` | Grades assignments; runs reassessment and course adjustment; sets help by the skill's estimate and records each help with its kind ([Help](#help)); changes the approach when re-checks stop making progress. |

### Tools

| Tool | Effect | What it does |
|---|---|---|
| `write_assignment` | Changes | Creates or updates an assignment atom and its workspace's starter files, and its hidden material in `Research/Assignments/`. Checks the format: parts with checks and stopping points, a rubric whose criteria name the lesson's skills. |
| `grade_assignment` | Changes | Tutor only. Per rubric criterion a grade, state and feedback; scores the attempt, records each skill's evidence and FSRS review once, schedules a redo when due. |
| `write_atoms` | Changes | Gains `content:`, `knowledge:`, `confusable:` and `same_as:`. |
| `write_test` | Changes | Gains `kind: placement` and re-checks (a quiz with `recheck: true` and the parts it targets). |
| `record_decision` | Changes | Gains the moves in section 5. |
| `record_evidence` | Changes | Writes `Evidence.md` entries (section 3). |
| `read_results` | Reads | Also an assignment's attempts: files handed in, checks' output, grades, stuck points, help. |
| `lesson_status` | Reads | Also each skill's estimate, range, placed mark and full-measure window, the help that preceded its unaided successes, assignments' status, the grade and its parts. |

### Events

- `assignment_submitted`: an attempt handed in, with its checks' results.
- `assignment_idle`: an assignment started with no change to its workspace for 3 days.
- `returned`: the lesson opened after 14 days or more without.
- `no_progress`: two re-checks in a row on a skill brought no progress (the approach must change).
- `grade_disputed`: the learner disagreed with a grade.

## 9. What this replaces

| Earlier decision | Now |
|---|---|
| A skill's mastery is its last test's score times its stability against a week (October 30, 2026) | The estimate from the newest full measure of evidence, times stability against a week. Stability stays. |
| Mastered needs six questions answered (`MIN_EVIDENCE`); passed needs 75% on the last test and four questions (`PASS_SCORE`, `PASS_EVIDENCE`) | Passed and mastered are the low end at 0.6 and at the threshold. The counts go. |
| A diagnostic adds nothing to mastery (November 1, 2026) | A diagnostic is a placement, and its evidence counts, weighed as all evidence is. |
| The lesson's mastery threshold defaults to 0.9 | 0.8 on the cautious end of the estimate, with a slip rate in the model: a learner who gets 90% of fresh questions right is judged mastered 82% of the time, one at 70% 13% (section 3). |
| An explainer per skill, made as the learner reaches it | Content per skill: sources first, explainers where the plan needs them. |
| A lesson is done when every atom is mastered | When its grade reaches the threshold and its required assignments pass. |
| "I already know this" records an Easy review | It still skips; it also offers a short placement, and the skip alone adds no evidence to the grade. |
| Daily limits count new atoms and reviews | Minutes a day fill the queue; the counts stay as a cap. |

What stays: nothing is locked; a test is taken once; questions come from the verified pool with their sources; memories wait for their skill; FSRS schedules memories and skills' re-checks; the tutor's decisions are automatic, logged and undoable.

## 10. Existing lessons

- **Their answers are re-scored, not rewritten.** Once the measurement is built, every lesson's history is read again under it. Skills measured mostly by multiple choice will show lower estimates and wider ranges, which is accurate; nothing in the notes changes.
- **Makemore Parts 1 and 2:** the tutor offers to add the description exercises as assignment atoms with `help: hints-only`, and the two videos as content.
- **Learning chain rule (micrograd):** the tutor offers *Rebuild micrograd from a blank file* as the capstone assignment, from S4 and the skill of that name.
- **Probability theory basics** is still at its diagnostic: it is the first lesson to re-plan with the new curriculum stage, with Blitzstein & Hwang and Stat 110 as content and the reimplementation as its capstone.

## 11. Build phases and checks

1. **Measurement.** The evidence model with guess and slip rates, "I don't know", the full measure, passed and mastered from the ends, diagnostics counting, the card's range and "needs more evidence", the 0.8 default. `cargo test -p learn` carries the tables above as tests (the error rates, the answers needed and the cases).
2. **Assignments.** The note format and its parsing, the workspace and its starter files, parts and checks, Hand in with snapshots, the assignment page, `write_assignment`, `grade_assignment`, redo scheduling, `read_results` for attempts.
3. **Content.** `content:` on skills, the study step, opening sources at their range, Done and reading progress, Mark what blocks you.
4. **Planning.** The researcher's course structure, the curriculum's backwards planning and units, the assignment builder, the verifier's assignment checks, the production-first quiz writer, re-checks.
5. **Adapting.** Credit down the graph and `uses:`, `gap:` attribution, placement's question-by-question search, the placed mark, the new moves, the events, help recorded by kind and linked to later unaided successes, `knowledge:` and the first contact, `confusable:` and mixed re-checks.
6. **The grade.** `grading:`, the parts, the finish rule, the dashboard's breakdown, time-based daily limits.
7. **Across lessons.** `same_as:` and shared evidence.

Each phase ends with the hidden check (`NOTOLIBRA_LEARN_TEST=1`) driving the fake Codex and fake Claude through it, so no real model runs in checks.

## Built

Built November 2, 2026, in three passes: the model, then the tutor's layer and the screens side by side.

- **The model** (`native/crates/learn`):
  - `measure` holds the posterior, the full measure, the guess and slip rates, the testlet cap, and passed, mastered, needs more evidence, not yet and placed.
  - `history` gathers evidence from tests, assignment attempts and `Evidence.md`, with credit down the graph, `gap` attribution, and the help before each unaided success.
  - `evidence` reads and writes `Evidence.md`. `assignment` holds the note, its operations, workspaces, snapshots, checks, grading and redos. `lesson_grade` computes the grade and the finish rule. `placement` runs the adaptive search. `decision` holds `Decisions.md` and Undo.
  - In `library`: the measures, the queue's assignments and study steps with their minutes, and `next_step`.
  - `cargo test -p learn` reproduces every table in section 3 from `scripts/learn/mastery_model.py`.
- **The tutor's layer** (`app/src/app_tools/learn.rs`, `app/src/learn/agents.rs`, `crates/learn/prompts`): the tools `write_assignment`, `grade_assignment`, `record_help`, `record_evidence` and `record_decision`, plus the changes to `lesson_status`, `write_atoms` (with `framing`), `write_test` (placement and `start`, re-checks, groups, uses), `grade_answers` and `read_results`. The events, the new `assignment-builder` role, and the rewritten prompts. Details: [the pipeline](learn-pipeline.md).
- **The screens** (`app/src/learn/`):
  - `assignment_view` is the assignment page; `skill_view` a skill's page (its measure, study items, check, assignments and evidence), with `study_view` drawing its Study section.
  - Tests gain "I don't know", grouped questions, adaptive placements, re-check labels and Disagree.
  - The dashboard gains the grade and Assignments and Content sections. Today and the map show assignments; the Progress panel has a Decisions tab with Undo.
  - Details: [learn.md](learn.md#lessons-shaped-like-courses-november-2-2026).
- **Checks:** the hidden check (`NOTOLIBRA_LEARN_TEST=1`) adds two sections. `check_course.rs` drives the tools through the fake models; `check_course_ui.rs` drives the screens by keys, and `NOTOLIBRA_LEARN_ONLY=course` runs it alone.

- **Practice inside study** (built the same day, [above](#practice-inside-study)): `learn::practice` (the rules, the review note, the schedule), the `practice` test kind with `after` and `review_of`, `for: practice` in pools, the queue's practice step, `write_test`'s practices and `lesson_status`'s practice points, the `practice_finished` event, the study page's practice card and the course page's Practice tab (`app/src/learn/practice_view.rs`).

Not built yet:
- tracking a video's or a PDF's reading position (Done is the learner's);
- practices for the lessons planned before them (the tutor adds them; nothing is added automatically);
- evidence shared across lessons through `same_as` (parsed only);
- moves that only record (`extend_explainer`, `requiz`, `reassess`, `recommend_review`, `credit`): logged, then carried out by the agents or tests they start;
- deferring an unstarted assignment, which has no field yet.

An assignment's disputes are kept in `learn-course.json` in the app's support folder, beside when each lesson was last opened, since the assignment note has no field for them; a test's go in its note (`#### Disputed`).

## 12. Engineering defaults open for review

- **The bar:** the lesson's threshold defaults to 0.8 on the low end, at 80% confidence; passed at 0.6. Chosen from the error-rate table in section 3; the script reprints it for any other choice.
- **The full measure:** 15 item-equivalents. Larger judges more accurately and keeps more history (slower to forgive a failure, slower to notice forgetting); smaller the reverse. 10 was too few to tell a learner at 70% from one at 90%.
- **Slip rates:** 0.1 for written answers, code and rubric criteria; 0.05 for multiple choice. Fixed for now; once lessons have history, they can be estimated per question type from answers on skills already mastered, as knowledge tracing estimates its slip parameters.
- **Weights:** difficulty *d*/3 for right and (6 − *d*)/3 for wrong; hinted 0.5; inferred half per level, two levels deep; a rubric criterion one item per skill it names, with one attempt's criteria on a skill (or one stimulus's questions) capped at 3 item-equivalents together. The cap is per attempt, not per part; a per-part cap would credit long assignments more.
- **Placement and gate:** progress is guidance, not a gate (nothing locked stays); placements are offered, never forced; a placement's budget is 20 minutes; it starts at the top only when the learner reports study beyond the lesson, else in the middle of the graph; a skill is placed when its estimate, resting mostly on inferred credit, is 0.6 or more.
- **Re-checks:** 5–10 minutes, the same or next day; two in a row without progress (the estimate didn't rise, or its high end is under the pass bar) force a change of approach.
- **Help:** a worked example or explanation offered early under the pass bar, problems first above it; no fading schedule.
- **First contact:** a concept starts with an attempt, a new procedure with a worked example; set per skill by the curriculum agent.
- **Redo:** 3–7 days later, only the failing or helped parts.
- **Assignments:** the workspace in `Assignments/<title>/`, hidden material in `Research/Assignments/<title>/`, attempt snapshots in `.attempts/<n>/`.
- **Idle and returning:** an assignment idle after 3 days; returning after 14.
- **Reading progress:** Done by the learner wherever the app can't tell; whether to track a video's position through the browser and a PDF's page is open.
- **Grading parts:** the four parts and their default weights are the curriculum agent's to set per lesson; the example's 50/20/10/20 is only an example.
- **Practices:** at least 10 minutes of study before each (20 until November 5, 2026, at Macklin's request), at most 10 minutes long; no evidence and no review of the skill; a schedule only after a miss; a review asks the practice's original misses, every time; its rating uses a check's bands; a practice's code graded by its check alone.
- **Disputes:** the learner's grade stands when they still disagree after the tutor's re-grade.

## Not covered

- **Practice and habit courses**, such as the body recomposition course, whose assignments are training sessions and meals and whose evidence is logs and a wearable's data, with the teacher reading them weekly. Learn has no shape for these yet; a practice log atom (sessions with planned and done work, and a weekly review) would be the start.
- **Spoken work** (interview answers, language speaking): recordings as hand-ins, and grading from transcripts.
- **Peer or human critique** (Drawabox's critique service): an outside grade could be recorded as evidence by hand.

## Sources

- The adaptive-teacher skill: `~/.claude/skills/adaptive-teacher/SKILL.md` and `references/` (teaching contract, modality, assessment, source research, learner model).
- The vault's courses and lessons named above, read November 2, 2026.
- CS231n: [course page](https://cs231n.stanford.edu/) (grading), [notes and assignments](https://cs231n.github.io/) (the 2026 assignments).
- Stat 110: [Strategic Practice and Homework](https://stat110.hsites.harvard.edu/strategic-practice-problems).
- 4C/ID: van Merriënboer and Kirschner, *Ten Steps to Complex Learning* (3rd ed., Routledge 2017; the [table of contents](https://routledge.com/9781138080805) lists the three problems in chapter 2); [SWOV summary](https://swov.nl/en/publicatie/four-component-instructional-design-model).
- Mastery learning: [A brief history of mastery learning](https://justinmath.com/a-brief-history-of-mastery-learning/); [a model of Keller's method](https://arxiv.org/pdf/1412.0043).
- Knowledge space theory: Doignon and Falmagne, *Knowledge Spaces* (1999); the [kstMatrix vignette](https://cran.r-project.org/web/packages/kstMatrix/vignettes/kstMatrix.html) (surmise relations, BLIM's guess and slip rates).
- Standards-based grading: Shume, [JSARD](https://www.ojed.org/JSARD/article/download/9287/4229/72349) (most recent evidence, and its limits).
- The papers the pipeline rests on (PathBuilder, TeachCraft, ScaffoldLM, PATS): [learn-pipeline.md → Research it rests on](learn-pipeline.md#research-it-rests-on).

Research papers behind the November 2 revision (each read in full, with its design, sample, effects and limits, in [the research note](research/learn-zpd-and-probing.md#sources)):

- Chaiklin, S. (2003). The zone of proximal development in Vygotsky's analysis of learning and instruction. In A. Kozulin et al. (Eds.), *Vygotsky's Educational Theory in Cultural Context*, pp. 39–64. Cambridge University Press. [doi:10.1017/CBO9780511840975.004](https://doi.org/10.1017/CBO9780511840975.004)
- Smit, N., de Kleijn, R. A. M., Wicherts, J. M., & van de Pol, J. (2025). What it takes to tutor: A preregistered direct replication of the scaffolding experimental study by D. Wood et al. (1978). *Journal of Educational Psychology*, 117, 1313–1329. [doi:10.1037/edu0000965](https://doi.org/10.1037/edu0000965); [Tilburg repository](https://research.tilburguniversity.edu/en/publications/7e25ec6d-a252-49b0-8059-7003e4f2ddcc)
- Belland, B. R., Walker, A. E., Kim, N. J., & Lefler, M. (2017). Synthesizing results from empirical research on computer-based scaffolding in STEM education: A meta-analysis. *Review of Educational Research*, 87(2), 309–344. [doi:10.3102/0034654316670999](https://doi.org/10.3102/0034654316670999)
- VanLehn, K. (2011). The relative effectiveness of human tutoring, intelligent tutoring systems, and other tutoring systems. *Educational Psychologist*, 46(4), 197–221. [doi:10.1080/00461520.2011.611369](https://doi.org/10.1080/00461520.2011.611369)
- Metcalfe, J., & Kornell, N. (2005). A region of proximal learning model of study time allocation. *Journal of Memory and Language*, 52, 463–477. [doi:10.1016/j.jml.2004.12.001](https://doi.org/10.1016/j.jml.2004.12.001)
- Kornell, N., & Metcalfe, J. (2006). Study efficacy and the region of proximal learning framework. *Journal of Experimental Psychology: Learning, Memory, and Cognition*, 32(3), 609–622. [doi:10.1037/0278-7393.32.3.609](https://doi.org/10.1037/0278-7393.32.3.609)
- Wilson, R. C., Shenhav, A., Straccia, M., & Cohen, J. D. (2019). The Eighty Five Percent Rule for optimal learning. *Nature Communications*, 10, 4646. [doi:10.1038/s41467-019-12552-4](https://doi.org/10.1038/s41467-019-12552-4)
- Brunmair, M., & Richter, T. (2019). Similarity matters: A meta-analysis of interleaved learning and its moderators. *Psychological Bulletin*, 145(11), 1029–1052. [doi:10.1037/bul0000209](https://doi.org/10.1037/bul0000209)
- Sinha, T., & Kapur, M. (2021). When problem solving followed by instruction works: Evidence for productive failure. *Review of Educational Research*, 91(5), 761–798. [doi:10.3102/00346543211019105](https://doi.org/10.3102/00346543211019105)
- Kalyuga, S., Ayres, P., Chandler, P., & Sweller, J. (2003). The expertise reversal effect. *Educational Psychologist*, 38(1), 23–31. [doi:10.1207/S15326985EP3801_4](https://doi.org/10.1207/S15326985EP3801_4)
- Tetzlaff, L., Simonsmeier, B. A., Peters, T., & Brod, G. (2025). A cornerstone of adaptivity – A meta-analysis of the expertise reversal effect. *Learning and Instruction*, 98, 102142. [doi:10.1016/j.learninstruc.2025.102142](https://doi.org/10.1016/j.learninstruc.2025.102142)
- Weiss, D. J. (1982). Improving measurement quality and efficiency with adaptive testing. *Applied Psychological Measurement*, 6(4), 473–492. [doi:10.1177/014662168200600408](https://doi.org/10.1177/014662168200600408)
- Falmagne, J.-C., Koppen, M., Villano, M., Doignon, J.-P., & Johannesen, L. (1990). Introduction to knowledge spaces: How to build, test, and search them. *Psychological Review*, 97(2), 201–224. [doi:10.1037/0033-295X.97.2.201](https://doi.org/10.1037/0033-295X.97.2.201)
- Doble, C., Matayoshi, J., Cosyn, E., Uzun, H., & Karami, A. (2019). A data-based simulation study of reliability for an adaptive assessment based on knowledge space theory. *International Journal of Artificial Intelligence in Education*, 29, 258–282. [doi:10.1007/s40593-019-00176-0](https://doi.org/10.1007/s40593-019-00176-0)
- Waeber, R., Frazier, P. I., & Henderson, S. G. (2013). Bisection search with noisy responses. *SIAM Journal on Control and Optimization*, 51(3), 2261–2279. [doi:10.1137/120861898](https://doi.org/10.1137/120861898)
- Wainer, H., & Kiely, G. L. (1987). Item clusters and computerized adaptive testing: A case for testlets. *Journal of Educational Measurement*, 24(3), 185–201. [doi:10.1111/j.1745-3984.1987.tb00274.x](https://doi.org/10.1111/j.1745-3984.1987.tb00274.x)
- Sireci, S. G., Thissen, D., & Wainer, H. (1991). On the reliability of testlet-based tests. *Journal of Educational Measurement*, 28(3), 237–247. [doi:10.1111/j.1745-3984.1991.tb00356.x](https://doi.org/10.1111/j.1745-3984.1991.tb00356.x) (abstract only; [ETS record](https://www.ets.org/research/policy_research_reports/publications/report/1991/ihme.html))
