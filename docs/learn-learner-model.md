# Learn: the learner model

Status: **brainstorm draft, November 10, 2026. Nothing here is decided or built.** It collects the ideas from one conversation so they can be refined; every section is a proposal, and [Open questions](#open-questions) lists what Macklin has to decide before any of it is planned. Its app-wide half, how time is recorded across every pane, is [The activity record](activity-record.md). It picks up what milestone 3 of the [Learn applet](learn.md) left for later ("edge weights learned from results, and FSRS parameters optimised from the logs") and builds on the measurement in [Learn: lessons shaped like courses](learn-course-design.md#3-measuring-a-skill).

## What Macklin asked for

November 10, 2026:

- **The starting question:** "what makes a good explanation?" and how to "assess this in a scientific way". A scorer trained on good course material was discussed and set aside ("lets forget the scorer model for now"); [Not covered](#not-covered) says where it stands.
- **The request:** "I'm interested in how we can model a user and effectively tune the course to fit them properly. This means modeling their memory, retention, mastery, and the effectiveness of explanations; maybe this involves a small model, or a system similar to what FSRS trains, but the scope is different. I want to brainstorm how we could make the most effective possible adaptive learning system".
- **The standing aim** (his design note, quoted in [learn.md](learn.md)): teaching "through deterministic systems and accurate modeling that goes beyond just the LLM's internal knowledge and judgement".

## Where Learn stands today

| What is modelled | How | Its limit |
|---|---|---|
| A skill's proficiency | `learn::measure`: a distribution from the newest 15 item-equivalents of evidence, with guess and slip rates, weights for difficulty, help and inferred credit | Evidence counts the same whether it is a day or a month old. Every constant is set by hand |
| How well a skill has held | FSRS-7 with its 34 default parameters at 90% desired retention; each occasion gives the skill one review | A model of fact recall applied to skills. Kept apart from the proficiency estimate, then multiplied with it for the shown mastery |
| A memory atom's recall | FSRS-7 retrievability | Default parameters; not fitted to the learner |
| Credit between skills | Successes flow down `uses:` and `requires` at half weight per level; failures are attributed by the tutor's `gap:` | The half is a guess |
| Help | Each help entry records its kind and is linked to the next unaided success on the skill | Recorded, never counted |
| Content | Exposure, not evidence. Done is the learner's; explainers keep reading records | No measure of what a piece of content did |
| What comes next | A fixed queue order: memories due, tests waiting, skills due, new atoms | No estimate of what each step is worth |

Each scored answer already records the question's type, objective, Bloom level, difficulty and `uses:`, plus when it was answered, the grade, the seconds taken, the learner's thoughts, the help given and the tutor's state (`lucky`, `slip`, `gap`, `misconception`). That is the data any model here starts from.

## The design in brief

1. **One model predicts every answer before it is given,** and is scored on those predictions. That score judges every later change.
2. **Few parameters, with defaults.** There is one learner, so the model starts from hand-set and published values and moves only as far as his own answers support.
3. **The learner's state grows:** his own slip, learning and forgetting rates, a starting belief for new skills, tracked misconceptions, fluency and confidence.
4. **What content and help do is measured by experiment:** where two options look equal, the course picks one at random, and the delayed check is the outcome.
5. **The next step is chosen by what it is expected to gain per minute,** and policies are compared in simulation before the learner meets them.
6. **Recording comes first.** Data is the constraint, so anything a later model needs starts being recorded before the model exists.

## Principles

Proposed, in the manner of the course design's principles.

1. **Every part of the model makes a prediction the next answer can score.** A constant nobody can test stays a guess. FSRS is judged this way (log loss and calibration on the next review), which is why its parameters can be fitted.
2. **One learner means few parameters.** A model with thousands of weights needs thousands of learners. A few dozen shared parameters with sensible defaults can be fitted from hundreds of answers.
3. **Performance now is not learning** (Soderstrom & Bjork 2015, already the reason a practice adds no evidence). Content is judged by unaided answers to new questions after a delay, never by the quiz minutes later.
4. **A choice made for a reason can't be judged by what follows it.** A repair explainer always follows a failure, so scores rise after it whatever it contained. Only a choice made at random gives a clean comparison.
5. **The LLM reads, the model counts.** The tutor turns thoughts and work into structured observations (a grade, a state, a named gap or misconception). A small statistical model combines them over time. Neither does the other's job.
6. **The notes stay the only record.** The model's state is recomputed from them, as `measure` is now, so a change to the model re-scores all history.
7. **A recorded time is an upper bound on effort.** The learner may be elsewhere, or have stopped trying. A short time is evidence; a long one mostly isn't.
8. **A model earns a decision by beating the current rule on replay.** Until then it runs beside the rule and changes nothing the learner sees.

## 1. The prediction and its score

- **The prediction:** for each scored answer, the chance it is right, from everything recorded before it: the history on the skills the question uses, the time since each was practised, the question's type and difficulty, and the help given.
- **No new storage:** since state is recomputed from the notes, a replay walks the history in time order and predicts each answer from what came before it. Existing lessons are usable from the first day.
- **The score:** log loss, and calibration by bins (of the answers predicted at 70%, about 70% should be right), overall and per question type. These are FSRS's measures.
- **The baselines a new model must beat:**
  - the learner's overall rate of right answers;
  - today's estimate, read as *q* = *c* + (1 − *c* − *s*)·*p*;
  - today's estimate times FSRS retrievability.
- **Where it lives:** a script beside `scripts/learn/mastery_model.py` for exploring models; the chosen one ported to `native/crates/learn` with the script's cases as tests, as the measurement was.
- **First job:** count the scored answers in the vault's lessons. If there are too few to tell models apart, phases 2 onwards wait while recording continues.

## 2. The model

Candidates, to be compared on replay:

| Model | What it is | For Learn |
|---|---|---|
| Today's estimate | A windowed distribution per skill | The baseline |
| Bayesian knowledge tracing (Corbett & Anderson 1995) | Per skill, a hidden known or not-known state with learn, guess and slip rates | Four parameters per skill is too many for one learner unless shared; no forgetting in the standard form |
| DAS3H (Choffin et al. 2019) | A logistic model: item difficulty, skill difficulty, and counts of past attempts and successes on each skill the item uses, within several time windows | The closest fit: it handles forgetting and items that use several skills, with parameters shared across skills |
| FSRS's state applied to skills | Stability and difficulty per skill, updated per occasion | Already in use; worth scoring on replay as it stands |
| Deep knowledge tracing (Piech et al. 2015) and its successors | A neural network over the answer sequence | Rejected: needs thousands of learners |

**Proposed first candidate:** a DAS3H-style logistic model adapted to Learn's evidence.

- **Inputs kept from today:** the guess rate (1/*k* for multiple choice), partial grades, the testlet cap, `uses:` and `requires`.
- **Hand constants become parameters:** the slip rate per question type, the weight of a hinted answer, the weight of inferred credit per level, and how much a question's written difficulty (1–5) shifts the chance of a right answer. Today's values are their starting points.
- **Time enters:** practice a day ago and a month ago count differently, so "estimate times held" becomes one number: the chance of a right answer on a new question today.
- **Study enters** (Macklin, November 10, 2026: "how much time did they spend on content? then that informs our predictions into whether they get questions correct"). From the [activity record](activity-record.md#3-what-is-derived), for each answer: the active minutes on the skill's content beforehand, set against the content's planned minutes; how much of it was covered; and how long ago. Content stays exposure, not evidence: these inputs shift the prediction, and never count as answers. Their weights are fitted, since more time can mean more care or more difficulty.
- **Fitting:** parameters are fitted with a pull towards their defaults that weakens as answers accumulate. With tens of parameters and hundreds of rows a refit takes well under a second, so it can run on a scan.
- **Memory atoms stay on FSRS.** Its parameters can be fitted to the learner once there are enough reviews; the Japanese course's thousands of cards will supply them. Whether fsrs-rs at the pinned commit carries its optimiser needs checking.

**What stays:** the bars (passed at 0.6, mastered at 0.8 on the low end), the range on a skill's card and "needs more evidence". The model changes what is behind the estimate, not the screens. Whether it replaces `measure` or only runs beside it is [open](#open-questions).

## 3. More learner state

| State | Evidence it comes from | What it changes | New recording |
|---|---|---|---|
| **Personal rates:** slip, learning speed, forgetting | The learner's own answer history | Every estimate; how many answers mastery takes | None |
| **A starting belief for a new skill** | His record in related lessons, the skill's depth in the graph, the writer's difficulty | Shorter placements; less re-teaching. Today every skill starts from no opinion | `same_as` across lessons (parsed, not shared yet) |
| **Misconceptions, tracked by name** | Distractors that name one; the tutor's `misconception` state | A misconception stays live until a question that separates it from the right idea is answered correctly; re-checks aim at live ones | A stable name per misconception |
| **Fluency** | Time spent working on a question, which the recorded seconds only bound from above ([below](#a-recorded-time-is-an-upper-bound-on-effort)) | Right and quick on a prerequisite is strong evidence it is fluent; right but slow, with the work shown to be continuous, predicts trouble on what builds on it | Time in parts (section 6) |
| **Confidence** | A rating with each answer | Confident and wrong marks a misconception, and such errors are corrected best when caught (Butterfield & Metcalfe 2001). Unsure and right is fragile. Also says how far to trust "I already know this" | A confidence input |
| **Credit weights** | Whether success on a skill predicts success on what it requires | Replaces the fixed half per level | None |
| **Session context** | Time of day, minutes into the session, days since the last one | Possibly scheduling; record first, decide later | Session start and end |

**Review compression.** Math Academy's scheduler picks the review whose implicit practice of other skills clears the most due reviews, and discounts such implicit practice against a direct review (Skycak, *The Math Academy Way*). Learn already gives a prerequisite an FSRS review when harder work succeeds; choosing the due task by how many due skills it covers is the missing half. Math Academy also passes a failure up to the skills built on the failed one; Learn attributes failure by diagnosis instead, and that stays unless replay shows otherwise.

### A recorded time is an upper bound on effort

Macklin, November 10, 2026: "the amount of time of actual 'engagement' on the page needs to be taken into account, because the ideal of 'the user was actually spending *all* the time spent on this question actually trying to answer it' is not an accurate model of reality although the learner may be trying their best, sometimes they might shift to doing something else, or stop trying mid-attempt".

**What is recorded today.**

- **A question's `seconds`** is the time it was on screen (`test_run`). It keeps counting when another app is in front or the learner has walked away; it stops only when the learner moves to another question or closes the test.
- **An explainer's time** drops any gap longer than three minutes between scrolls, pointer moves and clicks (`reading::IDLE`).

**What the app can and can't know.**

- **It can know when the learner was not on the question:** another pane or app in front, the screen locked or asleep, the test closed.
- **It can't tell thinking from being away** while the question is in front and nothing is pressed. Thinking produces no input, and so does working on paper.
- **So the time working is never observed.** Each recorded time is the work plus an unknown amount of something else.

**Record time in parts,** instead of one number. The parts come from the app-wide [activity record](activity-record.md), which times every pane the same way:

| Part | What it counts |
|---|---|
| On screen | Today's `seconds` |
| In front | The question's pane visible and the app frontmost, the screen awake |
| Active | In front, less any gap with no keys, pointer or scroll longer than a threshold |
| Breaks | How many times the question left the front, and the longest gap |

**How the model reads it.** Evidence from time is one-sided:

- **Quick and right is strong evidence of fluency.** The work can't have taken longer than the clock shows.
- **Slow is weak evidence of anything.** It counts against fluency only when the record shows continuous work: typing in a written answer, edits and check runs in code.
- **Very quick is a possible guess.** Testing research treats answers faster than a threshold as given without trying (Wise & Kong 2005). Such an answer should count the way `lucky` and "I don't know" do.
- **"Slow" is set by the learner's own times** on that question type, not by the question's `time` alone. His times are modelled as a mix of working and interrupted, fitted from the log.

**Stopping mid-attempt.**

- **The problem:** an answer given after the learner stopped trying is recorded as a full failure on the skill, though it says more about the session than the skill.
- **The signals:** a long break followed by a quick submission, or thoughts that say so.
- **Proposed:** such an answer weighs less as evidence, whether right or wrong, so that it can't excuse failures alone. The tutor already reads the thoughts when it sets an answer's state; a state for it would sit beside `lucky` and `slip`.
- **No new button.** "I don't know" and closing the test already let the learner stop honestly.

**The same holds for study time.** The effect of content per minute (section 4) and the time model (section 5) use active minutes for what a step costs in effort, and on-screen minutes for planning a day. The ratio between them is itself a fact about the learner, and may vary with the time of day and the length of the session.

## 4. Content and help effects

**What can't be known.** Each explainer is read once by one learner, so no single explainer can be scored. Only features shared by many pieces of content can be compared.

**Features worth comparing:**

- the kind of content: reading, video, explainer, worked example, code-along;
- the first contact: an attempt first or instruction first (the course design sets this per skill from Sinha & Kapur 2021; this would test it for this learner);
- the kind of help, which is already recorded;
- length, and how much of the content is visual;
- whether the skill is a concept or a procedure.

**Randomised choices.**

- **When:** only where the model's predicted gains for two options are close and neither has strong published evidence against it. A choice with a clear winner is never randomised.
- **How:** the tutor's tool picks one at random and logs it in `Decisions.md` with both options and the odds, so the learner can see it and Undo still works.
- **The outcome:** the first unaided, direct evidence on the skill after at least a week, together with the minutes spent.

**How much it can show.** Telling a 60% delayed success rate from an 80% one takes about 80 skills per option at the usual thresholds. A learner covers perhaps a few hundred skills a year. So:

- one or two questions are tested at a time, pooled across all lessons;
- published effects set the starting belief, and the learner's own results shift it slowly;
- a result is weak evidence for a default, not a verdict.

**Early signals.** These arrive in minutes instead of a week, and are recorded as hints about a piece of content, not as outcomes:

- Mark what blocks you, and questions put to the tutor, by section;
- misses in the practice that follows a content item;
- active time on a section and re-reading (explainers keep reading records; what they hold per section needs checking);
- a missed question traced to the section it depends on, through the question's source link.

## 5. Choosing the next step

- **The objective:** skills mastered and held towards the lesson's goal, per minute of study.
- **The time model:** content items, practices and assignments already carry `minutes`, and answers record seconds. The learner's own ratio of actual to planned time can be fitted, from active time and not time on screen.
- **The rule:** each candidate step (a new skill's study, a re-check, a due review, an assignment part) gets its expected gain from the model divided by its expected minutes. The gain is weighted by how much depends on the skill and by the lesson's grading breakdown.
- **Deadlines:** an interview date and long-term retention want different schedules. A lesson could carry a date, and the objective becomes performance on that date.
- **Simulation:** the fitted model stands in for the learner, and policies are compared on time to mastery and on retention a month later. This is how FSRS's desired retention is chosen, and how SSP-MMC finds a schedule that minimises review cost (Ye et al. 2022). A simulation is only as good as the model, so it ranks policies; it doesn't prove one.
- **What stays:** nothing is locked. The policy changes what the queue suggests first, as the queue does now.

## 6. What to record now

Time is recorded by the app-wide [activity record](activity-record.md), which covers the first three items below for every pane, not only Learn's. Each item is needed by a later phase:

- **Confidence** with each answer, if Macklin wants the input ([open](#open-questions)).
- **Time in parts** for every question and content item: on screen, in front, active, and breaks ([above](#a-recorded-time-is-an-upper-bound-on-effort)). `seconds` stays as it is, so older answers still read.
- **Study sessions:** when each content item was opened and closed, and time per explainer section.
- **What was studied before each answer:** derivable from those timestamps.
- **Randomised choices:** both options and the odds, in `Decisions.md`.
- **Session start and end.**

## 7. Build phases

1. **Count and replay.** Count the scored answers; write the replay script; score the three baselines. Done when the baselines' log loss and calibration print for the vault's lessons.
2. **Record.** The fields in section 6 that are agreed.
3. **The model beside the rule.** Fit the first candidate; report it against the baselines on each scan. Done when it beats them on replay, or the doc records that it didn't and why.
4. **Experiments.** Randomised choices for one question, picked with Macklin.
5. **The policy.** Gain per minute in simulation first, then as the queue's order.

## Open questions

1. **Replace or run beside?** Should the new model replace `measure`'s estimate once it wins on replay, or stay a second opinion the tutor reads?
2. **Confidence:** is an extra input on every question acceptable? Options: every question; written and code questions only; a three-way sure, unsure or guessing.
3. **Random choices:** is it acceptable for the course to pick at random between two close options, shown in the decision log?
4. **Deadlines:** should a lesson be able to carry a date?
5. **One learner or many?** If Notolibra's other users could opt in to sharing anonymous answer histories, defaults could be fitted the way FSRS's are, and most of the "one learner" limits would ease. That is a product and privacy decision, not an engineering one.
6. **Where does the course feel wrong today?** The model should be aimed at the decisions that actually go badly: too many re-checks, reviews that feel wasted, content that doesn't land, a wrong starting point.
7. **The first experiment:** which one question about content or help is most worth a year of random choices?
8. **The question's clock:** should the soft clock pause while the question isn't in front? Pausing matches the record, but time spent working on paper or looking something up elsewhere would stop counting.
9. **An answer given after stopping:** should it weigh less as evidence, as proposed, or count in full?

## Not covered

- **A scorer for explanation quality.** Discussed first and set aside. Similarity to a corpus of good course material measures topic and style, not quality. The parts worth keeping are a check that every term is introduced before it is used (from the atom graph and the terminology bank) and labels for what each sentence does, compared with good material. Both would become content features in section 4.
- **Public data.** No public dataset links long, university-level explanations to test results. The nearest are ASSISTments' teacher-written hints with randomised delivery and its 50 experiments on OSF, which could test a metric but not train one.
- **Memory at scale.** Cards, decks and their schedules are in [Learn: language courses and memory at scale](learn-language-courses.md).
- **Practice and habit courses,** as in the course design's own list.

## Sources

Found by search on November 10, 2026, and not yet read in full:

- Choffin, B., Popineau, F., Bourda, Y., & Vie, J.-J. (2019). DAS3H: Modeling student learning and forgetting for optimally scheduling distributed practice of skills. *EDM 2019*. [arXiv:1905.06873](https://arxiv.org/abs/1905.06873)
- Ye, J., Su, J., & Cao, Y. (2022). A stochastic shortest path algorithm for optimizing spaced repetition scheduling. *KDD 2022*, 4381–4390. [doi:10.1145/3534678.3539081](https://doi.org/10.1145/3534678.3539081); [code](https://github.com/maimemo/SSP-MMC)
- Lindsey, R. V., Shroyer, J. D., Pashler, H., & Mozer, M. C. (2014). Improving students' long-term knowledge retention through personalized review. *Psychological Science*, 25, 639–647. [doi:10.1177/0956797613504302](https://doi.org/10.1177/0956797613504302). A fitted model of each student's memory chose the review items in a semester-long course; the precedent for section 5.
- Skycak, J. *The Math Academy Way*, and [Math Academy: how it works](https://mathacademy.com/how-our-ai-works) (implicit repetition down the graph, review compression). The company's results are its own reports.
- Prihar, E., et al. (2022). Exploring common trends in online educational experiments. *EDM 2022*. [Paper](https://educationaldatamining.org/EDM2022/proceedings/2022.EDM-long-papers.3/index.html); [data](https://osf.io/59shv/)
- Patikorn, T., & Heffernan, N. T. (2020). Effectiveness of crowd-sourcing on-demand assistance from teachers in online learning platforms (TeacherASSIST). [NSF copy](https://par.nsf.gov/servlets/purl/10191145)

Cited from memory, to be verified before anything rests on them:

- Corbett, A. T., & Anderson, J. R. (1995). Knowledge tracing: Modeling the acquisition of procedural knowledge. *User Modeling and User-Adapted Interaction*, 4, 253–278.
- Piech, C., et al. (2015). Deep knowledge tracing. *NeurIPS 2015*.
- Butterfield, B., & Metcalfe, J. (2001). Errors committed with high confidence are hypercorrected. *Journal of Experimental Psychology: Learning, Memory, and Cognition*, 27(6), 1491–1494.
- Wise, S. L., & Kong, X. (2005). Response time effort: A new measure of examinee motivation in computer-based tests. *Applied Measurement in Education*, 18(2), 163–183.
- Soderstrom, N. C., & Bjork, R. A. (2015). Learning versus performance: An integrative review. *Perspectives on Psychological Science*, 10(2), 176–199. Already cited in the course design.

In the repository: [Learn: lessons shaped like courses](learn-course-design.md) (the measurement, credit, placement and help this builds on), [the research note](research/learn-zpd-and-probing.md), `scripts/learn/mastery_model.py`, `native/crates/learn/src/measure.rs` and `schedule.rs`.
