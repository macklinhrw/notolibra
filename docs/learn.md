# Learn applet

An adaptive teaching system in the native app (requested October 28–29, 2026; design notes in Macklin's vault, `00-09 Meta/01 Inbox/202610280224 - building an adaptive teaching system.md`). A **lesson** is planned around one goal and broken into small atoms of three kinds:

- **Skill atoms:** Bloom-style learning objectives. A skill is learned from its content, an HTML explainer. It is measured only by tests, never reviewed as a flashcard.
- **Memory atoms:** facts, rules and formulas, reviewed as flashcards.
- **Test atoms:** quizzes and diagnostics. Each holds questions that target skills (learning objectives) at their Bloom level, with a difficulty. A test is taken once; the next quiz on a skill has new questions, so the learner is measured on the skill and not on remembered answers.

Atoms link the atoms they build on, and skills and memories have their mastery or recall modelled with FSRS: a memory from each recall, a skill from each test that covers it. The applet draws each lesson as a graph, with tests beside the skills they test, and queues what to do each day.

The split was corrected on October 29, 2026. In Macklin's words, skill atoms "are not reviews, though we model 'mastery' and retention, they are different from regular memory atoms which can be treated like flashcards. Skill atoms are learned with content objects -> HTML explainer, and tested through tests". Tests "are their own separate objects and may be part of the graph". A quiz "should not be repeated, new questions should be generated for any future quizzes". Questions "target a specific learning objective, have a difficulty property, and apply to that learning objective's bloom level". The first question type is multiple choice, with "an input to describe the user's thoughts as they solve the problem", and room for more types.

The aim, in the note's words: enable the LLM in teaching "through deterministic systems and accurate modeling that goes beyond just the LLM's internal knowledge and judgement".

## Milestones

1. **The applet and its model** (done October 29, 2026; below).
   - The lesson list, laid out like the chat's.
   - Lessons, the three kinds of atom, and the review log as Markdown in the vault's `Learning` folder.
   - The lesson graph, read again whenever its notes change.
   - FSRS-7 scheduling, with prerequisites ordering new atoms (nothing is locked).
   - Daily limits, and memory reviews.
   - Explainers opened in the app's browser.
   - Tests taken one multiple-choice question at a time, each with the learner's thoughts, then graded into the skills' FSRS reviews.
   - The applet doesn't make atoms or tests: there are no New skill, New memory or New quiz buttons (Macklin, October 29, 2026: "those will all be handled by the agent"). Until milestone 2's agent writes them, they are notes written to disk, and the applet reads them like any other change.
2. **Making a lesson** (being built; the design is [Learn: the lesson pipeline and its agents](learn-pipeline.md), with the tutor, its agents, their prompts and tools, the question pool and the teaching loop). After the goal, the agents work through these steps, each step's progress shown live:
   - disambiguate the goal;
   - research sources;
   - list content areas;
   - map them to Bloom levels;
   - write learning objectives and plan their sequence;
   - make the atoms and their graph;
   - give a diagnostic test atom that finds the edges of what the learner knows;
   - rebuild or extend the graph from it.

   Built on the chat runtime, with tools the agents call to create atoms, tests and questions, read responses (thoughts included) and find duplicate or related atoms.

   **Explainers** are made one skill at a time, as the learner reaches it, the way the `html-explainer` skill makes them (`~/.claude/skills/html-explainer`): sources, content ranges, constant visual grounding, a terminology bank, and two reviewers before it is shown. One difference: no quiz is inline in the HTML. The explainer ends by pointing to its quiz, a test atom the applet gives. Each later quiz is a new test atom with new questions, informed by the learner's answers and thoughts so far.

   **Explainers are written in the explainer format** (October 30, 2026): a strict subset of HTML plus figure programs and a library of components, which any browser draws through `explainer.js` and Learn draws itself, with app parts inside (wiki links and the quiz link open in the app). The micrograd lesson's eight explainers are written in it, and the explainer agent writes new ones in it, checked with `check_explainer`. See [Learn: the explainer format](learn-explainer-format.md).
3. **More question types and mastery between skills.**
   - **Question types** (built October 30, 2026; [Learn: question types](learn-questions.md)): free response (a Markdown answer box), code (the Code applet's editor, plain, embedded on a real file in the lesson's folder, with an optional check command run on submit), and a soft time limit on any question. The tutor grades what the app can't (`grade_answers`), with grading yourself as the fallback, and a test waits for those grades before it is scored.
   - **Then:** how a combined skill's result flows to its parts, edge weights learned from results, and FSRS parameters optimised from the logs.
4. **Lessons shaped like courses** (designed and built November 2, 2026; [Learn: lessons shaped like courses](learn-course-design.md)). After comparing Learn's lessons with the adaptive-teacher skill's courses, Macklin asked for assignments ("longer-form asynchronous work … that is more practical application by doing") and for content from lectures and textbooks, not only explainers. The design:
   - a skill's content is readings, videos and code-alongs from the best sources first, with explainers as glue;
   - **assignment atoms:** long-form work with parts, checks and a rubric, in a real workspace, graded per skill, with redos;
   - a skill's mastery is an estimate with a confidence (guess and slip rates counted, lucky and helped answers discounted), passed and mastered on its cautious end, with newer evidence replacing older and the bar chosen from its error rates;
   - reassessment with new questions until mastery;
   - credit flowing down to prerequisites, placements that ask where an answer settles the most and never decide on one wrong answer, and course adjustment as standard operations;
   - help set by the skill's measured level, a first contact that depends on whether the skill is a concept or a procedure, and re-checks that mix confusable skills;
   - a weighted lesson grade, and a lesson finished when it reaches the bar with its required assignments passed.

   It changed several rules below (mastery, `MIN_EVIDENCE`, diagnostics adding nothing, the 0.9 default threshold, when a lesson is done), each marked where it stands; its [What this replaces](learn-course-design.md#9-what-this-replaces) lists them. The screens are under [Lessons shaped like courses](#lessons-shaped-like-courses-november-2-2026).

5. **Language courses and memory at scale** (designed November 4, 2026; not built; [Learn: language courses and memory at scale](learn-language-courses.md)). For a Japanese course from remlang: deck notes of many cards with per-review schedules beside them, cards that appear as they are taught, review kinds that packs extend (a Japanese pack with stroke order and pitch accent), a Cards tab and an aggregated map for thousands of cards, and cards shared across lessons.
6. **The learner model** (brainstorm draft, November 10, 2026; nothing decided or built; [Learn: the learner model](learn-learner-model.md)). One model that predicts each answer and is scored on it, more state about the learner, content and help measured by randomised choices, and the next step chosen by expected gain per minute.

## Storage

An example lesson, `Learning/Backpropagation in micrograd/`, was in Macklin's vault from October 29, 2026 (six skills, five memories, a diagnostic and two quizzes). It was deleted at his request on October 30, 2026 (moved to the macOS Trash). The hidden check's `NOTOLIBRA_LEARN_EXAMPLE` takes any lesson folder.

Everything is Markdown in the vault's `Learning` folder (`learn::FOLDER`), so lessons can be read, linked and edited as notes.

```
Learning/
  Calculus starting from limits/
    Calculus starting from limits.md   ← the lesson
    Review log 2026-11.md   (one a month; an older Review log.md is still read)
    Content/                           ← explainers and other content
      New skill.html
    Atoms/                             ← the atoms, one folder per type
      Skills/
        New skill.md
      Memory/
        New memory.md
      Quizzes/
        Quiz New skill.md              ← a test atom (quizzes and diagnostics)
```

- **Atoms have their own folder** (Macklin, October 29, 2026: "atoms should get its own folder, and in that folder the different types -> Skills, Memory, Quizzes (and any other future types)"). `Atoms/` in the lesson's folder (`learn::ATOMS`) holds one folder per type: `Skills`, `Memory` and `Quizzes` (`atom::Kind::folder`, `test_atom::FOLDER`). Diagnostics are test atoms, so they go in `Quizzes` too. A future atom type gets its own folder beside these.
  - New atoms and quizzes are written there.
  - Atoms are still found by their `type` anywhere in the lesson's folder, so a note moved by hand keeps counting.
  - The lesson note and its review log stay at the top of the lesson's folder.
- **Content has its own folder** (Macklin, October 29, 2026: "the explainers (and other content) should go in a Content folder"). `Content/` in the lesson's folder (`learn::CONTENT`) holds explainers and anything else the atoms are learned from. An explainer named without a path is found anywhere in the lesson's folder, so one left elsewhere still opens.
- **A lesson** is a note with `type: lesson`. Its folder holds its atoms and its log; lessons can nest in subject folders, and an atom belongs to the deepest lesson folder holding it.

  ```yaml
  type: lesson
  goal: "I want to learn calculus starting from limits"
  status: planning            # planning, active or done
  created: 2026-10-29
  minutes_per_day: 30
  finish_by: 2026-12-10        # when the learner wants it done; absent: no end
  new_per_day: 10
  reviews_per_day: 100
  mastery_threshold: 0.9
  sequence: ["[[New skill]]", "[[New memory]]"]
  ```

  It is made on disk only once its goal is given (no empty stubs). Its title is the goal's first words ("I want to learn" and the like dropped), numbered if taken.
- **Memories are deck cards** (November 4, 2026; [Learn: language courses and memory at scale](learn-language-courses.md#1-decks-many-cards-in-one-note)): `Atoms/Decks/<deck>.md` holds many cards, each a `##` section, and `<deck>.schedule.md` beside it their schedules, written by the app. Each review of a card is read as a memory atom. A memory in its own note (`type: memory-atom`, below) still reads; `lesson_tool migrate-memories` moves them into decks.
- **An atom** is a note with `type: skill-atom` or `type: memory-atom`; its title is its file name.

  ```yaml
  type: skill-atom
  lesson: "[[Calculus starting from limits]]"
  bloom: apply                # skill atoms: remember, understand, apply, analyze, evaluate, create
  requires: ["[[Limits]]"]
  stability: 3.9221           # FSRS-7's memory: empty until the first review
  difficulty: 3.5307
  stability_fast: 3.1377
  last_review: "2026-10-29T19:53:01Z"
  due: "2026-11-03T14:32:56Z"
  reps: 1
  lapses: 0
  ```

  A skill atom's body is its description (before any `##` heading). Its explainer is `explainer: "[[Name.html]]"` (a file in the lesson's `Content` folder) or a vault path to an HTML file anywhere in the vault (`"[[Teaching/…/Explainer.html]]"`, so an existing explainer can serve), else `<title>.html` anywhere in the lesson's folder. A memory atom's body has `## Question` and `## Answer`. New atoms are written with every memory field present, so a review updates them in place.
- **A test atom** is a note with `type: test-atom`, in the lesson's `Atoms/Quizzes` folder:

  ```yaml
  type: test-atom
  lesson: "[[Calculus starting from limits]]"
  kind: quiz                  # quiz or diagnostic
  tests: ["[[New skill]]"]
  status: pending             # pending, started, grading (finished, answers waiting for grades) or taken
  started: null
  taken: null
  score: null                 # 0 to 1, weighted by difficulty, once every answer is graded
  ```

  Its questions are `##` sections, of three types: multiple choice, free response and code ([Learn: question types](learn-questions.md) has the format of each, their responses and grading). A multiple-choice question has fields, its prompt (Markdown, math included), its options, an explanation, and, once answered, the response with the learner's thoughts:

  ```markdown
  ## Question 1

  - type: multiple-choice
  - objective: [[New skill]]
  - bloom: apply
  - difficulty: 2               # 1 (easy) to 5 (hard), relative to the objective

  What is $2 + 2$?

  - [ ] 3
  - [x] 4                       ← the correct option
  - [ ] 5

  ### Explanation

  Two and two make four.

  ### Response

  - answered: 2026-10-29T20:23:55Z
  - chosen: 2
  - correct: yes
  - seconds: 12

  #### Thoughts

  two plus two is four          ← the learner's thoughts (older responses have them as plain text here)
  ```

  A question with no `objective` tests the test's only skill. A `type` the app doesn't know yet is kept, shown as unsupported and left out of grading, so new types can be added without breaking older tests.
- **The review log** (`Review log 2026-11.md`, one file a month since November 5, 2026; the single `Review log.md` from before is still read, never written) has one line per review, newest last, in local time:

  ```
  - 2026-10-29 14:03 · [[New skill]] · Good · first review · next in 5d
  ```

  A test adds one line per skill it covered: `- … · [[New skill]] · Good · first review · [[Quiz New skill]] 2/3 · next in 5d`. The log is the history a later FSRS optimisation trains on, and it counts the day's new atoms and reviews for the limits.

## Scheduling

**Changed November 2, 2026:** a skill's mastery is now an estimate with a confidence from all its evidence (tests, assignments, conversation), with guess and slip rates, passed at a low end of 0.6 and mastered at the lesson's threshold (default 0.8) once held; newer evidence replaces older after a full measure of 15; diagnostics and placements count; a skill credited through harder work is *placed*. This replaces the score, `MIN_EVIDENCE`, `PASS_SCORE` and `PASS_EVIDENCE` rules and the November 1 diagnostic rule below, which are kept as history. See [Learn: lessons shaped like courses](learn-course-design.md#3-measuring-a-skill) (`learn::measure`, `learn::history`). FSRS, memories, the review session and nothing locked are unchanged. The queue gains assignments and study steps, with minutes ([the queue](learn-course-design.md#7-the-queue-and-the-dashboard)).

- **FSRS-7**, from Open Spaced Repetition's [fsrs-rs](https://github.com/open-spaced-repetition/fsrs-rs) (BSD-3-Clause). FSRS-7 is only on its main branch: the crate on crates.io, 6.6.2, is FSRS-6, and main still says 6.6.2. It is pinned to commit `3be7d2af54fd186fc6a5cbb4e8c393bc9c19ca4e` (October 28, 2026). Macklin asked for fsrs-rs at "the latest version 7".
  - `FSRS::default()` uses FSRS-7's 34 default parameters.
  - The desired retention is 90%.
  - Elapsed time is fractional days, so same-day reviews are modelled with no learning steps.
  - Intervals are kept between one minute and 100 years, without fuzz.
- **Memory atoms** are reviewed as flashcards: Show answer, then Again, Hard, Good or Easy.
- **Skill atoms are reviewed only by tests.** When a test is scored (as it is finished, or once its free-response and code answers have their grades), each skill its questions cover gets one FSRS review, rated from those questions' grades (0 to 1; a half-right answer counts half) weighted by difficulty:
  - under 50% is Again;
  - under 75% is Hard;
  - under 100% is Good;
  - all correct is Easy if the questions averaged difficulty 3.5 or more, else Good.

  A due skill needs a new quiz.
- **Mastery** of a skill atom is its last test's score (its questions on the skill, weighted by difficulty) times how well it has held: its FSRS stability against a week (`learn::library::HELD_STABILITY`), full at seven days. It is not FSRS's retrievability, which is near 100% just after any review, a failed one too (FSRS assumes the answer was just seen). A memory atom's **recall** is its retrievability, but none after a miss until it is next recalled. Both atoms keep the last result in `last_score`; a skill keeps `evidence`, every test question answered on it (October 30, 2026; Macklin, after a 50% diagnostic left most skills near 100%: "mastery shouldn't be tied to the FSRS retrievability, that is a memory item, it should at most be tied to a combination of stability as well as last quiz score").
  - A skill is **mastered** at or above its lesson's threshold (90%) once at least six questions on it have been answered across its tests (`MIN_EVIDENCE`; Macklin: "we need more than just 2 questions to get an accurate mastery number"). Its card says how many more it needs. "I already know this" counts as enough.
  - A memory is **mastered** at or above the threshold with a current interval of at least a day (the note's "minimum requirement … for stability"): one failed and relearned the same day isn't.
  - **A diagnostic adds nothing to mastery** (November 1, 2026; Macklin: "for the diagnostic lets just make it so that their questions do not contribute to skill mastery at all"). Scoring one reviews no skill and leaves every atom as it was (no FSRS review, `evidence` or `last_score`); the log gets a line per skill, "not known yet" or "known in the diagnostic", with its tally (not counted in the day's limits). The results and the tutor's `lesson_status` still show what it found, and a skill's quizzes measure it. Before this, a skill the diagnostic found known got a review, and a miss stayed new but kept its score and evidence (October 30, 2026).
- **The day's queue**, per lesson, in this order:
  1. memories due, most overdue first;
  2. tests not yet taken, except a new skill's first quiz: started ones, diagnostics, and re-checks of skills already reviewed;
  3. skills due with no test waiting, which need a new quiz;
  4. new atoms in the lesson's order (`sequence`, then the graph's order, prerequisites first). A new skill with a quiz written is queued as that quiz.
     A new memory waits for its skill (November 1, 2026; Macklin: memories "should not appear in my reviews until i've started reading their associated skills- or mastered them, or skipped that skill. Mastery rating from doing the diagnostic questions does not count"). Its skills are the skill atoms it `requires` in the lesson; it is queued once one of them is begun: its explainer opened (reading progress past *not started*), or the skill passed by a quiz or "I already know this" (`LessonData::memory_ready`). Every memory has a skill, with no fallback (November 1, 2026; Macklin: "memories should *always* have an associated skill, so there is never a fallback case"): `write_atoms` refuses a memory, new or with its `requires` replaced, that names no skill atom of the lesson; one written some other way with none is never queued, and `lesson_status` tells the tutor to give it one. The memories of the micrograd and Makemore lessons, written before this with no `requires`, were each linked to their skill that day. The learner can still recall one from its card at any time. Learn knows which explainers are started from its reading records (`explainer::reading::scan_library`, and at once as a page is read); the learn crate's scan alone treats none as started.
  - Each lesson keeps within its `new_per_day` and `reviews_per_day`; all lessons together keep within 30 new atoms and 300 reviews a day, as Anki's deck and global limits do.
  - A new lesson's limits come from its time a day: one new atom per three minutes, ten reviews per new atom. With no time given they are 10 and 100.
- **A review picks each memory when it's reached** (November 1, 2026; Macklin: "cards can become due generally while you are reviewing"). Due times are to the second, so a memory can come due at any moment: one missed a minute ago, or one simply due at 10:04. After each rating the next memory comes from the queue at that moment (`Library::next_memory`), not from a list made when the review started. Nothing is shown before it's due (November 1, 2026; Macklin: "Let's not do learn ahead", after Anki's 20-minute learn-ahead was tried the same day: a miss with nothing else left came straight back, a review FSRS counts for almost nothing). With none due, the review waits for the next (`Library::next_due_memory`): within the hour it counts down ("Next card in 0:48") and shows the memory when it's due; later, it says Review done and when the next is due. The bar counts the memories left. Before this, a review kept the list it started with, and a memory that came due during it waited for the next review.
- **Nothing is locked** (October 31, 2026; Macklin: "lets change it so nothing is locked anymore, the learner can start from wherever they like or skip"). Every explainer and quiz can be opened at any time, and the graph draws every node at full strength. `requires` only orders the graph, the queue and the suggestions. Before this, a new atom waited until every atom it required was passed, which hid a re-check quiz the tutor had pointed to. *Passed* still moves the suggestions on (*working on*, *next*), and is a lower bar than mastered (October 30, 2026; Macklin agreed, so a chain of prerequisites doesn't wait days at each step): a skill at 75% or more on its last test (a Good grade) with at least four questions answered on it (`PASS_SCORE`, `PASS_EVIDENCE`), a memory whose last recall wasn't a miss; a mastered atom is passed too. A new atom's card says "builds on …" for the atoms it requires that aren't passed yet. "I already know this" (the card's **I know this**) records an Easy review, so a learner can start further along. It is on any atom not yet mastered, new or started (October 31, 2026; Macklin: "even if a skill isn't new, i should be able to mark it as skipped/finished"). A quiz not yet started whose skills are all passed and not due stays on the map but isn't pushed in the queue.

## Engineering defaults (the note's open questions)

Built November 2, 2026: a combined skill's success credits its parts (through a question's `uses:`, else `requires`, half per level, two levels) and a failure is attributed by the tutor's diagnosis (`gap:`), so the note's *C = mA + nB + kD* needs no weights ([Learn: lessons shaped like courses](learn-course-design.md#5-adapting-credit-placement-and-course-adjustment)). Atoms across lessons can name `same_as:`, parsed but not yet shared.

These questions are still unresolved. Until they are decided, the applet uses the simplest default:

- **How a combined skill's lapse flows to its parts** (the note's $C = mA + nB + kD$): it doesn't. Every atom is scheduled from its own reviews only (the note's "let them self-compensate").
- **Edge weights:** none. `requires` is an unweighted list.
- **De-duplication** (the remlang problem: the same word or rule learned at different depths): none yet. Atoms are per lesson and named by file. Milestone 2's creation tools are to search for duplicates and related atoms first.
- **Memory atoms with relations:** memory atoms take `requires` as skills do, and are scheduled independently.
- **Hierarchy:** one folder per lesson under `Learning`, optionally inside subject folders. Atoms aren't shared between lessons yet.
- **Grading a test:** one FSRS review per skill per test, from its questions' grades weighted by difficulty (1–5), with the bands above. Each question isn't a review of its own, since several reviews at one moment would read as same-day relearning. A test whose written or code answers wait for grades is scored when the last one lands, whoever gives it (`learn::grading`), and only once.
- **A test is taken once.** Answers are written into its note as they are given or changed, so leaving a test keeps them, and it goes on from the first unanswered question. Once finished, it can't be taken again; it opens on its results for review.
- **Answers can change until the test is finished** (Macklin: "quizzes should have forward/backward navigation and ability to change answers"). So the correct options and explanations show only once it is finished, in a review of each question, not after each answer as the `html-explainer` skill's quizzes do. Finishing needs every question answered.

## The applet

`crates/learn` is the model, without gpui; `crates/app/src/learn` is the pane (native/README.md → Learn applet).

- **The lesson list** (as the chat's: docked in panes 760 pt wide or wider, else a drawer behind a button) shows Today with its count, then each lesson with how many atoms it has mastered and what is due.
- **A lesson's course page** (November 2, 2026; Macklin: "maybe we should have a course page that is less like we have it on that list, but more something you would see for example in the Canvas interface … the little popup needs a redesign, and also a full screen page for the course with a polished UI"). It replaces the lesson dashboard of October 30 ([learn-dashboard.md](learn-dashboard.md), kept as history). A lesson in the list opens it beside the list, and Learn opens on the lesson used last (`learn-reading.json`), else Today. The mockup Macklin approved is [mockups/learn-course-page.html](../mockups/learn-course-page.html); the code is `course_page.rs`.
  - **The header:** the title, the goal's first line, **Map** (the graph), **Tutor** (a Tutor pane beside) and the note; then the course's numbers: the grade against its bar, the unit it's on ("Unit 1 of 9" and its name), skills passed or placed, assignments passed, and the study left with the time a day.
  - **Tabs** (`ui::Tabs`, with counts):
    - **Home:** the one next step (`LessonData::next_step`, "Up next in Unit N", the step's own unit); **This unit**, the unit being worked on as a module (its header with how far and the time left; each skill with its mark, a line on what studying it means now and its standing; its memories under it, indented, and a deck's cards as one row a skill, "N cards" with how they stand, opening the Cards tab filtered to them (November 5, 2026: a language course's unit listed its 10,961 reviews one by one); its assignment last, with the skills it still waits for as chips); **Coming up**, the next three units' headers. Beside them (below, when the page is under 860 pt) a rail: **Today**, the lesson's queue in its order (the memories as one Review row, overdue in the warning colour, the planned time against the time a day, six rows then "and N more"), **Memory** (counts only: due today, taught not started, this week, missed, leeches up to 5+; November 5, 2026), and the tutor's **latest change** with Undo.
    - **Units:** every unit (`LessonData::units`), the current one open; a header opens or closes one.
    - **Assignments:** grouped as in progress, ready to start, waiting on skills and done, with their unit, skills passed, time, standing and score; under 760 pt the unit, skills and time join the line under the title.
    - **Practice** (November 2, 2026; [Practice inside study](learn-course-design.md#practice-inside-study); `practice_view.rs`): the lesson's practices, scoped **Due**, **Missed** (the default) or **All** (`ui::FilterTabs`, with counts), filtered by unit (`ui::Select`), ordered by when each review is due or by unit with unit headings (`ui::Segmented`). Each row: the skill and the item it follows, its unit, the last result, its reviews, when the next review is due (Due in the warning colour), and **Review** (primary when due; Continue for a review started) or Practice for one not taken; a click opens its results. The tab's count is the reviews due.
    - **Cards** (November 5, 2026; [language courses](learn-language-courses.md#phase-2s-screens); `cards_view.rs`): every card of the lesson's decks in a virtualized list, searched, filtered by unit, deck, review and state (with counts) and sorted; a card selected shows as its first look with each review's schedule; ticked cards are suspended, reset or moved.
    - **Grades:** the grade's parts, weights and what holds it back, beside every item that counts: assignments, then each measured skill with its likely range and mastery.
    - **Skills:** each unit's skills against the pass and mastery bars (`ui::RangeMeter`), with their standing.
    - **Changes:** the tutor's decisions, each with Undo (the popup's Decisions tab before).
    - **Settings** (November 5, 2026; `settings_view.rs`): the lesson's limits, each review's caps and stages, then Learn's limits across lessons (`Learning/Settings.md`), each with who set it and Reset to default.
  - **One step vocabulary** everywhere, `ui::StepMark`: done (passed or mastered), credited (placed or skipped), now, partly (begun, due, or in a check), and to do. A ready assignment is to do, with an accent Ready badge, so only the skill being worked on reads Now.
  - **Units are named after their assignments** ("Build a trigram language model"); a unit with none is "Unit N". **Memories sit under their skill** (Macklin approved both with the mockup).
  - **A row opens what it names:** a skill its page, a memory a recall, an assignment its page, a row of Today its step.
  - **Videos are named by their source note** (`LessonData::content_name`): a source note under the lesson (`type: source`) that links a YouTube video names it, so a step reads "Watch Makemore Part 1 video · 12:45–18:19", not the address. The skill page's study items and the next step use it too.
- **Today** has three sections:
  - Tests to take;
  - Recall: memories, with Start review;
  - Skills: to learn (read the explainer, then a quiz), or needing a new quiz.
- **New lesson** asks for the goal, the time a day and how long it lasts (October 31, 2026; Macklin: "the time commitment should be able to fill in any number i want instead of fixed options, i should also say how long i want the course to last"). Time a day is any number in minutes or hours (up to 12 hours); How long is any number of days, weeks or months (up to ten years), saved as the date it ends (`finish_by`). Either can be left empty. A line under them says what they add up to: the total time, the end date and the new atoms a day. The tutor's first message carries both, and the total, so it sizes the lesson to fit. Before this the time a day was one of 10, 20 or 30 minutes, an hour or Unsure, and there was no length.
  - **Its title is generated** as a chat's is (October 30, 2026; Macklin: "lessons should get generated titles, like how the chat applet does").
    - **When:** Start lesson first asks Settings → Text generation's model (since October 30, 2026; before, the lesson's model) for a 2–6 word title naming the subject, through its local CLI login, with Settings → Chat's generated-titles switch and the title instructions. The button reads "Naming the lesson…" meanwhile.
    - **Then the lesson is made:** the title is also the lesson's folder, so the lesson is named before it is made, not renamed later the way a chat is.
    - **Fallback:** with titles off, or no usable title within 20 s, it is the goal's first words as before.
    - **Code:** `chat_model::instructions::lesson_title_prompt`, `chat_runtime::titles::generate_title`.
- **A lesson's map** (reached from its course page's Map; its back arrow returns to the course page) takes the whole pane: its graph, with the lesson list put away and no header or side panel (October 29, 2026; Macklin: "remove the right sidebar and top bar … the UI should be a floating bar at the bottom … don't cram too much information, make it visually appealing").
- **A review or a test** takes the whole pane too: no lesson list, and a back arrow at the left of its header in place of End review / Leave test (Esc still leaves; a test keeps its answers). Their Markdown is 15.5 px on 28 px lines, a little larger than the chat's, so inline fractions clear the lines around them (October 30, 2026; Macklin: "make it like the lesson view, we get a back arrow, but the sidebar goes away"; "larger line spacing … increase text size by a bit").
  - **The floating bar** (bottom centre) has:
    - Back, to the lessons;
    - the lesson's name with a ring of its progress and "4/11";
    - Review (the memories due);
    - the lesson's note and Fit;
    - **Unit N** (Progress for a lesson with no units yet).
  - **Unit N** opens the unit popup above the bar (November 2, 2026; it had six tabs: Progress, Course, Next, Upcoming, Overdue and Decisions, which became the course page's Home, Units, Today rail and Changes). It shows the unit being worked on: its name, "Unit 1 of 9 · 3 of 7 skills · ≈ 1 h 50 min left", a segment a skill in the step colours, each skill and the assignment with its mark and standing (a row opens it), the next step as its one button, and **Course page**. Its rows scroll past 320 pt.
    - **It was slow** (Macklin: "the progress popup currently feels laggy"). The lesson's order (`LessonData::order`: its sequence, then a graph layout for the rest) was worked out afresh each time it was asked for, about a millisecond on Makemore, and the queue asks for it once per assignment and skill: 21.5 ms a queue in a release build, built three or four times a draw. The order is now kept until the sequence or an atom's title or `requires` changes (`OrderCache`), and a queue takes 0.6 ms (`cargo run --release -p learn --example lesson_tool time <vault> <lesson>` prints the timings).

    **The queue keeps the course's order after a placement** (November 2, 2026). A placement gives every skill it asks about evidence, misses too. Before, evidence alone made an assignment ready and dropped a skill from the new atoms, so Makemore's Next list offered its first two assignments with indexing at 0.47 and add-k smoothing at 0.25, and skipped the skills missed in the placement while offering later ones. Now an assignment is suggested once each skill it tests is passed, placed or skipped (`LessonData::assignment_ready`, `assignment_waits_on`), and a skill with evidence short of passing is still learned in its turn. Nothing is locked: the assignment still opens.

    Escape closes the popup.
  - **A selected node** shows a card beside it, where it was clicked (Macklin: "clicking atoms should show the dialog around where you clicked").
    - **Where:** just beside the node's circle (12 px off it), to its right, or to its left near the right edge; when the page is too narrow for either side, above the node, else below. It covers the node's own label, which isn't drawn while the card shows the title (October 30, 2026; Macklin: "the dialog window appears too far away from where i clicked": it used to clear the whole label, as far as half a long title).
    - **Pinned edge:** the card is placed by the edge nearest the node, so it never covers it. Low on the page, it rests just above the bar.
    - **Following:** it follows the node as the graph settles, pans and zooms.
  - **The card holds** (380 px wide; redesigned October 30, 2026, after Macklin: its title "has ellipses… I wanted to show the full title", and its description showed a scroll bar but "I can't scroll"):
    - what it is (skill, memory, quiz or diagnostic, with its Bloom level) in small capitals beside its colour;
    - its whole title, wrapped, at most three lines (an unreasonably long one ends in an ellipsis there);
    - its state (mastery, the questions still needed, when it's due, what it waits for);
    - its description or question under a small heading ("What mastering it looks like", "Question", "What it tests"), in a card's smaller text, up to 220 px tall. Longer, it scrolls, with the thin scrollbar while scrolling and a fade at its foot while there's more below. (It didn't scroll before: the scroll wrapper put the height limit on an outer element, so the scrolling area grew to its text.) The scrollbar sits on a frame around the scrolling text, not inside it: inside, it moved with the text and its thumb seemed stuck (Macklin: "this scroll bar doesn't move when i scroll"). A test's card lists the skills it tests, one per line.
    - its actions: Read explainer and Take quiz (when one is waiting) for a skill, Recall now for a memory, Take test for a test, and I know this when it's new, plus its note.
  - **The map** (November 4, 2026; it replaced the graph with memory clouds): one graph of every lesson's atoms (`learn::map`), seen through the open lesson, or with every lesson in it from the bar's map button. Circles laid out by physics as the Vault graph is, in the **Flow** layout Macklin chose from three prototypes (Flow, Rings, a topic map):
    - **nodes** are circles: skills in the accent colour, memories amber (the warning colour), tests neutral, assignments in the info colour; a ring shows each node's mastery or score, green once mastered, and the current skill has a dashed ring;
    - **flow:** each skill is pulled firmly toward its column (its depth in its lesson, right of what it requires there) and softly toward its row (its place in the sequence); in the whole map each lesson is a band, one under another;
    - **moons:** a memory, and a quiz of one skill, orbit their skill: held by a tether at its own place in an arc above it, moving with it, with no line drawn and no push of their own;
    - **moons of cards** (November 5, 2026; [language courses](learn-language-courses.md#phase-2s-screens)): a skill's deck cards are one moon with their count and a recall ring, a deck's cards that wait for no skill a moon of the skill whose content teaches them (`taught_in`); a group of at most 40 opens into its cards while focused past zoom 1.2, a bigger one links to the Cards tab;
    - **hubs:** an assignment, and a test of several skills (a placement, a re-check), sit right of the skills they test; their lines show only when the hub or one of its skills is in focus;
    - **lines** are prerequisites, left-to-right curves with arrowheads, kept only where no longer chain implies the same; a line between lessons is dashed;
    - **focus:** hovering or selecting a node lights what it builds on and what builds on it, with their hubs and its moons, and dims the rest;
    - **detail with zoom:** far out (below 0.38) skills alone, unlabelled, and in the whole map the lessons captioned large; then skills' and hubs' labels; from 1.2, moons' labels. Labels keep their size on screen (10.5 to 13 pt) and give way where they would cover one already drawn, focused and lit ones and the current skill first. A label longer than 34 characters is cut in the middle at word breaks; hovering its node shows the whole title, wrapped, on top, and the hovered and selected circles are kept clear;
    - **lesson regions** (the whole map): each lesson's nodes inside one outline, the hull of its nodes grown by a margin, with straight runs joined by arcs that meet them tangentially, so it never has a corner (`note_model::region`; Macklin, of the prototype's regions: jagged corners "should never happen"); a flat fill, a dashed edge, and the lesson's name with its skills mastered;
    - **camera:** it opens near the current skill (Macklin's choice), following the layout as it settles; Fit shows everything, the target button goes back to the current skill, and a pan or zoom by hand stops following;
    - **another lesson's node** selected in the whole map opens that lesson, still selected;
    - **gestures:** drag a node (its moons follow), pan the background, zoom with the wheel or a pinch.

  The graph is read again whenever a note in `Learning` changes.
- **Markdown:** every text that comes from a note is drawn as the chat draws Markdown (`chat::markdown`), math included: the lesson's goal, a skill's description, a memory's question and answer, and a test's prompts, options and explanations. Options go through `ui::ChoiceRow::content`, a slot for rich text in a choice row.
- **A review** (memories) shows the question, then Show answer (Space) and the ratings with their next intervals (1–4). Esc ends it.
- **A test** shows one question at a time:
  - **a strip of question numbers** above it, marking the one shown and those answered; any number opens its question;
  - its objective, Bloom level and difficulty, and the prompt as Markdown with math;
  - by its type ([Learn: question types](learn-questions.md)): the options (1–9, or a click); a free response's answer box (the note editor, embedded, Markdown with its live preview); or a code question's file in the Code applet's editor in its plain mode (no colours, error marks, completion or language server), with Open in Code and Submit (which saves it, snapshots the code and runs the question's check). Answers can change until the test is finished;
  - **a soft clock** when the question has a `time`: it counts down, then counts the time over in the warning colour, and never moves on or locks the answer;
  - Your thinking, the note editor embedded for the learner's steps, guesses and doubts (each question keeps its own), with a visible caret and selection (Macklin, October 30, 2026, of the old text area: "the caret are not visible even right now, and the highlighting of text isn't visible in it");
  - **Previous and Next** (← and →, Return for Next); on the last question, Finish test (Return), disabled with a count while any question is unanswered;
  - **once finished,** the results: each skill's result, rating and next quiz; or, while written and code answers wait for the tutor's grades, which ones wait, each with Grade it myself (the reference answer and rubric, then right, partly or wrong). Then Review answers: each question with the answer given, the check's output, its grade and who gave it, then the reference answer and solution, the tutor's feedback and explanation, and the thoughts last under a divider, the strip marking right, partly right, wrong and waiting.

  Leaving (the back arrow or Esc) keeps the answers so far. A taken test's card offers Review answers.

## Lessons shaped like courses (November 2, 2026)

Built from [Learn: lessons shaped like courses](learn-course-design.md). What the learner sees:

- **New notes in a lesson's folder:**
  - `Atoms/Assignments/` holds assignment atoms (`type: assignment-atom`).
  - `Assignments/<name>/` is an assignment's workspace, with handed-in attempts snapshotted in `.attempts/<n>/`.
  - `Research/Assignments/<name>/` holds its starter files, reference, hidden checks and exemplar.
  - `Research/Sources/<Source>.md` for a web reading is built from its pages' snapshots (`.web/`, pictures in `attachments/`) by `scripts/learn/readings.mjs`, and checked for what the app would draw badly or what was lost (November 3, 2026): [Learn: readings from web pages](learn-readings.md).
  - `Evidence.md` holds evidence from conversation and help given outside assignments. `Decisions.md` now holds undoable decisions.
- **The assignment page** (`assignment_view.rs`): a full-pane page with a back arrow; Esc keeps everything.
  - **The state card at the top changes with the assignment's status:**
    - not started: Start makes the workspace from the starter files;
    - in progress: a bar per part, Open workspace, and Hand in, with a short confirmation inside the page that warns about failing parts, then a spinner while it snapshots and runs every check;
    - waiting for grades: Grade it myself per criterion (right, partly, wrong);
    - graded: the score, Revise, and Start redo (or Start redo early);
    - done.
  - **Each part** shows its status (not started, in progress, check passing, check failing, done, not in this redo), minutes, stopping point, skills, Run check (off the UI thread, output folded), Ask the tutor, and a stuck-points box.
  - **Results** show each criterion with who graded it, its state and feedback, and Disagree on the tutor's grades. Then the self-critique against the exemplar, the reference (held back while a redo is due), stuck points, help, and the attempts.
  - **Keys:** ←/→ parts, R run check, O open workspace, T ask the tutor, H hand in, Return confirm, Esc.
  - **Its text and links** (November 2, 2026; Macklin: "on these links i want to be able to right click and open in new tab", "these should also be clickable, and able to open in new tab", and "i should be able to select text normally on this page"):
    - **Selectable:** the parts' text, stopping points, stuck points, criteria, feedback and the assignment's sections are Learn's selectable text (`text_select`), as a quiz's are: drag, double and triple click, ⌘C, Add to Tutor.
    - **Links:** a click follows a link, resolved from the assignment's note (⌥-click selects in it). The right-click menu leads with the link's rows (`file_actions::link_rows`: Open, Open beside, Open in new tab, Reveal, Copy link), then Copy and Add to Tutor.
    - **Skills:** the skill chips under the title and the skill tags under each part open the skill's page. Right-click offers Open, Open in new tab, Open beside and Open its note.
    - **Another Learn pane:** Learn is one pane, reused by every link to a lesson's note. A link menu's Open in new tab or Open beside on a lesson's note (from any note, a chat or Learn) opens another Learn pane on that note's page instead, and a skill's page for a skill (`PaneWorkspace::open_link_separately`, `open_learn_pane`, `LearnPane::open_learn_page`). A plain click or ⌘-click still stays in the one Learn pane.
- **A skill's page** (`skill_view.rs`, its Study section `study_view.rs`; November 4, 2026: one page, where the study step and the skill page were two). Top to bottom:
  - **The header:** the skill's kind (SKILL · APPLY · PROCEDURE), its title and its framing (why it matters now, what to look for).
  - **The summary card:** the estimate with its range drawn against the pass and mastery marks (`ui::RangeMeter`), its standing as a badge, and a sentence on what it means (mastered, passed, placed, skipped, needs more evidence, not yet, or not measured yet), with how well it has held once it has. Its one primary button is the next thing to do: **Write your prediction** (it focuses the box before the next item, for a concept), **Start:** or **Continue:** and the next item (it opens it), **Practice what you studied** (the practice due), or **Take the check** once everything is studied. Then Take the check (to test out early), I know this (then Ask for a short placement) and Ask the tutor.
  - **What mastering it looks like:** the skill's description.
  - **Study:** its content in order, with how many items are done and the time left.
    - The prediction box comes before its item for a concept and after it for a procedure, saved under `## Before` in the skill note.
    - Each item shows its kind, title, range, minutes and how to engage, with Open (a video at its start time, a PDF at its page, an explainer in Learn; its source in the tooltip), Mark done and Mark what blocks you.
    - Mark done and the predictions name an item by its source and range (`Content::key`, "[[B&H.pdf]] · §5.5, pp. 218–222"), so two passages of one book are done separately (November 2, 2026: the rebuilt probability lesson had merged a skill's readings from one PDF because marking one ticked them all). A mark of the source alone, written before, still counts for the skill's only item from that source.
    - **A practice** under the item it follows (November 2, 2026; [Practice inside study](learn-course-design.md#practice-inside-study)): a sunken card with its questions and minutes, then how it went ("2 of 3 right") and when its misses come back for review. Mark done on an item with a practice keeps the focus there, so **Practice** is the primary button; the next step and the queue offer it before the next item. After it: Results, and Review when it was missed.
  - **Check:** the skill's check (or re-check, or placement) with its questions and minutes, primary once studying is done; one waiting for grades; or Ask for a check.
  - **Assignments, by unit** (November 2, 2026; Macklin: "it would be useful if i knew directly which assessment is actually in the current unit, separated from which ones aren't (in sections)"): the assignments that test the skill, under **In this unit · Unit n of m** (with "current" when it's the unit being worked on), then **In later units**, each the course page's row (unit, parts, time, the skills it waits on, its standing) (`LearnPane::skill_assignments`, `skill_assignment_groups`; picture `course-skill-assignments`).
  - **Evidence**, once there is some: newest first, each occasion with its grade, its answers' worth, how much of it the measure counts, any credit and help, and the help before each unaided success.
  - **Keys:** ↑/↓ the study items, Return opens one, D marks it done, B marks what blocks you, P its practice, Q the check, T the tutor, Esc back (predictions typed are kept).
  - Today's study rows, the course page's next step and the map card's Study open this page on their item. The map's card has the same range; its Skill page button shows only for a skill with no content, since Study opens the same page.
- **Tests:**
  - **I don't know** on every question (D): it counts as answered.
  - **Grouped questions** share one frame in the number strip, with their shared opening shown once.
  - **Re-checks** are labelled with what they aim at.
  - **Disagree** on graded written and code answers, kept under `#### Disputed`.
  - **Placements** are asked one question at a time (`learn::placement`), each where an answer settles the most, with Finish now. Results say where the learner starts; unasked questions leave the note and stay unused in their pools. The next step offers one as "Take Placement … · 20 min": its minutes stop at the placement's budget, however many candidates it holds.
  - **Finishing a placement writes its note once** (November 2, 2026). It used to save the trimmed note (the questions asked, in order) and then read the note back from disk to finish it. The first save hadn't landed, so the finish stamped the answers onto the old note's first questions, and the two writes merged into one spliced note: Macklin's first placement in the rebuilt probability lesson showed answers under the wrong questions and some twice, and its tutor counted 9 questions where he had answered 5. Now the finish works from the trimmed text, and the Learn pane's background saves land one after another in the order made (`LearnPane::save`). The hidden check now also asserts that the finished note holds the asked questions, in order, each once with its answer. His note was repaired from the correct half (the review log and the pools had recorded the right five questions).
- **The dashboard** (the course page since November 2, 2026, above):
  - The grade under the title: the total against the bar, each part's bar with its weight, and the part holding it back named.
  - The next step from `LessonData::next_step`.
  - Assignments and Content sections (Content replaces Explainers), and a Finished badge once the lesson's grade is finished; `status: done` is then written.
- **Today, the map and the Progress panel:**
  - Today lists assignments and study items with their minutes.
  - The map draws assignments in the `info` colour with dashed edges to their skills, each with its own card.
  - The Progress panel gains a **Decisions** tab with Undo, behind an inline confirmation.
- **Events to the tutor:**
  - a started assignment untouched for 3 days (once, `idle_told`);
  - a lesson opened after 14 days or more (once);
  - each hand-in and each dispute.

### Lessons rebuilt by hand (November 2, 2026)

Macklin asked to "completely revise the makemore and probability courses … based on the new methodology; don't be afraid of discarding anything", and to delete the micrograd course ("i've moved on from micrograd"). All three old lessons were moved out of the vault to `~/Documents/learn-archive/2026-11-02/`. Makemore and Probability were rebuilt from scratch, keeping only their `Research/Sources`, planned backwards from their exercises: Makemore has 13 skills, 6 memories, 91 pool questions and 6 assignments (the description exercises, `hints-only`, Part 2 E01 the capstone); Probability has 12 skills, 9 memories, 80 pool questions and 4 assignments (the capstone reimplements `torch.multinomial`). Each waits at the `diagnostic` stage with a placement, and has no tutor yet: **Start the tutor** in the Tutor popup (the bar's Tutor) starts one, whose first message says the lesson was planned before it had a tutor and to continue from its stage instead of clarifying the goal again (`agents::first_message`).

The Learn tools run on the app's UI thread, so the rebuild wrote the notes directly and checked them with `cargo run -p learn --example lesson_tool`:
- `check <vault> "<Lesson>" [--run-checks]` reads a lesson as the app's scan does and lists what the tools would refuse; with `--run-checks`, each assignment part's check must fail on its starter and pass on the starter with the reference laid over it;
- `placement <vault> "<Lesson>" [--start top|middle] "Objective#Q3" …` writes a placement with `write_test`'s functions;
- `explainer <file.html>` runs `check_explainer`'s format check;
- `queue <vault> "<Lesson>"` prints the lesson's Next list as the app builds it, each skill's standing, each assignment's readiness, its grade and its outline unit by unit;
- `time <vault> "<Lesson>"` times what a draw of the course page and the popup computes (build it with `--release`).

**Practices added by hand** (November 3, 2026; Macklin: "re-do all my lessons adding practice appropriately; give each their proper attention individually and dont cut corners"). Each course's skills were taken a unit at a time: the content items read, the practices placed and their questions written from the sources' own exercises first (`for: practice` in the pools), each verified (every code check fails on its starter, passes on its answer and catches a planted wrong answer), then written. Every skill with 20 minutes of content or more has at least one practice: the interview course 40 (31 skills), Makemore 32 (29 skills), Probability 16 (14 skills); 88 of their questions are code with a check. Each course's `Research/Curriculum.md` lists them under its units. `lesson_tool` gained the commands for it:
- `points <vault> "<Lesson>" ["<Skill>"]` lists each skill by unit with its items' minutes, its practices, where a practice may follow, and its pool's practice questions;
- `add-questions <vault> "<Lesson>" "<Skill>" <file.md>` adds questions to a pool as `add_pool_questions` does;
- `practice <vault> "<Lesson>" --after <n> "Skill#Q7" …` writes a practice, refused as `write_test` refuses one;
- `run-check <vault> "<Lesson>" "Skill#Q7"` runs a code question's check on its starter (it must fail) and its answer (it must pass);
- `check` now also checks each practice by `write_test`'s rules and each pool's `for:`.

## The tutor beside the lesson

Built October 30, 2026, from the design Macklin approved ("Go ahead and build all the features that we were talking about"). He had asked for the popup to grow, for Add to Tutor from explainers and memory atoms, for a Socratic tutor that can change them live, and for a tutor in its own pane "as well as not changing how the tutor in the Learn applet is able to open already".

- **The popup grows.** The bar's Tutor still opens the popup above the bar. Its header has two buttons beside the stage:
  - **Enlarge** fills the whole Learn pane with it (over the graph and the bar); the same button shrinks it back (`LearnPane::toggle_tutor_size`).
  - **Open as a pane** moves the conversation into a Tutor pane beside Learn, on the same chat, and closes the popup (`LearnEvent::OpenTutor`).
  - **Agents' reports are hidden** (November 1, 2026; Macklin: the reports "often contain spoilers or answers"). When a chat the tutor started (a quiz writer, an explainer agent) ends, its report wakes the tutor as usual, but Learn's chats show it as a one-line notice ("Agent completed · <title>") with no text or tooltip; queued reports read the same, Find in chat skips them, and the agents list shows no results. Other spaces' chats show reports in full (`ChatPane::hide_reports`, `chat::pane::agent_report`).
- **The stage goes once the lesson is made** (October 30, 2026; Macklin: "this top banner from setting up the lesson should stop showing some amount time after the lesson is already finished setting up: right now it never stops showing"). The popup's stage strip (the stage, "step k of 10", the tutor's summary, the stage card on hover) shows while the lesson is being made and for a day after it reaches Teaching; then only the popup's buttons remain (`Lesson::made_a_while_ago`, `MADE_SHOWN_FOR`). `set_stage` writes `stage_since` when the stage changes; a lesson that reached Teaching before that field existed counts as made long ago.
- **The Tutor applet** (launcher, Explore, beside Chat; the `tutor` pane kind, `learn/tutor_pane.rs`, `workspace/tutor_host.rs`):
  - **The same chat pane:** the Chat applet's own `ChatPane` on Learn's chat store, embedded, so rendering and the composer are the Chat applet's.
  - **Nothing of the chat's own behaviour diverges** (November 2, 2026; Macklin, finding the tutor's `@` menu unsorted: "this kind of misalignment is very bad because it means our base behavior diverged from the underlying chat applet; we can have extensions and tweak some things, but fundamental things like this should never diverge"). Learn had made its chat panes (the popup's and the Tutor applet's) without the workspace, so their composer saw no open tabs: `@` listed only the vault's files, never the tab the learner was on first, and Share what's open and live captures were off. `ChatPane::new` and `new_in` now take the workspace, so every embedding passes it or says why not (None only in an agent's own window). Learn's additions stay on top (`set_scope`, `set_app_context`, `hide_reports`, the placeholder). The Learn check types `@` in the tutor with a note open and expects that note first (`tutor_mentions`, picture `tutor-mention-menu`).
  - **The lesson is its project,** as in T3 Code: a lesson picker at the top (with the lesson's stage, and a button that opens the lesson in Learn). The chat list holds only that lesson's chats: its tutor, forks and side chats (`set_scope`). Switching lessons switches the list and shows that lesson's chat used last.
  - **New chat** starts another chat with the lesson's tutor (`agents::start_side_chat`) and records it in the lesson's `chats` (`agents::record_chat`); a fork made in the pane joins the lesson too.
  - **Saved state:** `lesson` and `threadId`, so it comes back after a restart or after its tab is unloaded.
  - **Placement:** it opens beside the pane it came from (Learn, or an explainer's browser tab), docked as a chat is; one already open is reused.
- **Add to Tutor.** Each puts a chip in a Tutor pane's composer (opened beside, or reused), focused so the learner can type their question. The chat: if a Tutor pane on the lesson is on screen, the one it shows; otherwise a new chat with the lesson's tutor, recorded in the lesson (Macklin, November 1, 2026: "when i click add to tutor it should show in a new chat not the last used one", then "only make the new chat when the tutor window is not visible already, if it is then add to current chat"; until then it was the lesson's chat used last). The learner can switch chats from the pane. `PaneWorkspace::open_tutor`, `TutorPane::add_in_new_chat`; a pane still reading the lessons starts the chat once they're read.
  - **A passage of an explainer drawn in Learn:** selecting text shows a small "Add to Tutor" toolbar under the selection's end. Its chip is a quote naming the explainer and where the passage is: the numbered section and its title, the figure, the kind of block (`explainer-selection`, labelled "Check skill · §1 The rule"). Adding clears the selection.
  - **In the app's browser** (Open in browser): the page shows the same toolbar (`browser.js`) and sends the passage, its section, figure and block through the explainer bridge (`\u0001notolibra-explainer {"tutor": …}`); formulas go as their TeX, as the native view copies them.
  - **A memory atom:** "Ask the tutor" on its card in the graph and on its review screen attaches it (`learn-atom`): its question and answer, where it was attached from, and whether the answer has been seen (the tutor won't give away an answer not yet seen).
- **Tutor mode** (November 8, 2026; Macklin: "there should be a feature \"tutor mode\" where all add to chat buttons instead add to the tutor"). Toggle tutor mode (⌥⌘L, `Space a t`, the palette, the control centre's Tutor mode pill under the ribbon's bell, the ribbon's Tutor mode button when it's shown (hidden by default since November 10, 2026), or Settings → Chat → Tutor mode) sends every Add to chat in the app to a lesson's tutor instead of the Chat applet: ⌘L and the right-click rows from notes, code, terminals, PDFs (a marked area's picture too), books and web pages, a web page's marked area, and Tasks' and Calendar's Ask chat. The chips land as Add to Tutor's do (`open_tutor`: the chat a Tutor pane on the lesson shows if one is on screen, else a new chat with its tutor). The lesson: the one a Tutor pane on screen shows, else the one a Tutor pane showed last, else the one Learn used last; with none, the status bar says to open one in Learn and nothing is added. The buttons and menu rows read "Add to tutor", "Add selection to tutor", "Ask tutor" while it's on. It is saved with the vault's Learn state (`tutorMode`, beside `lastLesson`) and comes back on launch. `PaneWorkspace::add_to_chat_view` → `add_to_tutor`, `host::TutorMode`. The ribbon's button (graduation cap, below Chat by default; layouts saved before it get it at their end, shown) is drawn pressed while the mode is on (Macklin, November 10, 2026: "make a ribbon toggle and also in app settings somewhere"). Engineering defaults open for review: the lesson rule above; the Chat applet's own composer is unaffected (only the add-to routes move).
- **Context with every message** from the popup or a Tutor pane (`ChatPane::set_app_context`, added to `<workspace_state>`, `agents::lesson_context`):

  ```
  learn lesson: [[Learning/Calculus/Calculus|Calculus]]
  lesson stage: Research (Finding sources.)
  lesson progress: 0 of 2 atoms mastered, 1 being learned
  the learner is looking at: the explainer [[Learning/Calculus/Content/Limits.html|Limits]]
  next for the learner: take [[Learning/Calculus/Atoms/Quizzes/Quiz Limits|Quiz Limits]]
  ```

  What the learner is looking at comes from an open Learn pane on the lesson: an explainer, the graph and its selected node, a memory being recalled (with or without its answer showing), or a test being taken (with "never give away its answers"). The tutor's tools give the rest (`lesson_status`, `read_results`, the curriculum and sources).
- **The tutor's method** (`prompts/src/tutor.md`): a passage-discussion method that is Socratic: read the passage in place and its sources first, ask before telling, find the exact edge of the confusion one question at a time, give the smallest hint, never give away quiz answers (a parallel example instead), and close the loop with evidence or a fix.
- **Visual grounding in the chat** (November 1, 2026; Macklin: the tutor should "use the constant visual grounding approach, and visuals/animations in the same way it is prompted for the learn/html explainer skill"): the skill's constant visual grounding, quoted, applied to the tutor's replies. It shows visuals inside its replies with `html_render` (checked with `html_preview` first): small pages in the explainer format, drawn by Learn as explainers are, animated where something unfolds, movable where a relation is the point, charted where there is data, about one every two or three messages of explanation, and never holding a quiz answer. How visuals work: [native-chat.md](native-chat.md) → Visuals in replies. Since November 9, 2026 ([the visual library](learn-visuals.md), version 4 of the format) the prompt names which kind of picture suits which idea (something to move for a relation, a stepper or a timeline for a process, a heat map or surface for a quantity over a plane, a laid-out graph for structure, a chart for data, 3D only for space), asks for the kinds to vary across a conversation, and has the tutor read the reference by topic (`visual_format`) and preview every visual, with a film strip when it moves.
  - **Edits it makes itself:** small requested edits to memory atoms (wording, an example, a diagram in the note's Markdown) and skill descriptions, through `write_atoms`.
  - **Edits it hands off:** explainer rewrites, new sections and new explainers go to the explainer agent (`start_agent`), then both reviewers, so they keep their sources and reviews.
- **Live updates.** Learn reads changed notes again, and an atom's card and review draw from the library, so a tutor's `write_atoms` shows at once. An explainer open in Learn whose file (or its lesson's `components.js`) changes on disk is read and drawn again where it was, keeping its scroll, ticks and drawing until the new one is ready (`LearnPane::explainer_changed`).

Defaults chosen here, to confirm: the enlarged popup covers the bar too (shrink to get it back); "Ask the tutor" is on memory atoms only, as asked (skills could have it too); an Add to Tutor from a test page isn't offered (a test's questions aren't selectable text).

## Keys (November 3, 2026)

**In Vim mode all of Learn works from the keyboard** (November 4, 2026; [keymaps.md → Learn](keymaps.md#learn)). `f` puts hints on every control, link, node and text box in view, and typing a hint clicks it. `j` `k`, ⌃D ⌃U, `gg` `G` scroll. `]]` `[[` step through a test's questions, a skill page's study items or an assignment's parts. `gi` focuses the first text box. On the map, `h` `l` pan, `+` `zi` and `-` `zo` zoom, and `0` `z0` fit it. Learn's own letters are unchanged.

Back and forward go through the pages Learn showed (⌘[ ⌘]; `H` `L` and ⌃O ⌃I in Vim mode; `learn/history.rs`); a review or test isn't recorded, since each starts over. In Vim mode Space is the leader, so Enter reveals a card's answer (Space still does in regular mode). See [keymaps.md → One leader everywhere](keymaps.md#one-leader-everywhere).
