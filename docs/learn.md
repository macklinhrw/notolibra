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
   - FSRS-7 scheduling, and prerequisites gating new atoms.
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

   **Explainers are written in the explainer format** (October 30, 2026): a strict subset of HTML plus figure programs and a library of components, which any browser draws through `explainer.js` and the app will draw itself in Learn, with app parts inside (wiki links and the quiz link open in the app). The micrograd lesson's eight explainers are written in it, and the explainer agent writes new ones in it, checked with `check_explainer`. See [Learn: the explainer format](learn-explainer-format.md).
3. **More question types and mastery between skills.**
   - **Question types** (built October 30, 2026; [Learn: question types](learn-questions.md)): free response (a Markdown answer box), code (the Code applet's editor, plain, embedded on a real file in the lesson's folder, with an optional check command run on submit), and a soft time limit on any question. The tutor grades what the app can't (`grade_answers`), with grading yourself as the fallback, and a test waits for those grades before it is scored.
   - **Then:** how a combined skill's result flows to its parts, edge weights learned from results, and FSRS parameters optimised from the logs.

## Storage

An example lesson, `Learning/Backpropagation in micrograd/`, was in Macklin's vault from October 29, 2026 (six skills, five memories, a diagnostic and two quizzes). It was deleted at his request on October 30, 2026 (moved to the macOS Trash). The hidden check's `NOTOLIBRA_LEARN_EXAMPLE` takes any lesson folder.

Everything is Markdown in the vault's `Learning` folder (`learn::FOLDER`), so lessons can be read, linked and edited as notes.

```
Learning/
  Calculus starting from limits/
    Calculus starting from limits.md   ← the lesson
    Review log.md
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
  new_per_day: 10
  reviews_per_day: 100
  mastery_threshold: 0.9
  sequence: ["[[New skill]]", "[[New memory]]"]
  ```

  It is made on disk only once its goal is given (no empty stubs). Its title is the goal's first words ("I want to learn" and the like dropped), numbered if taken.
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
- **The review log** (`Review log.md`) has one line per review, newest last, in local time:

  ```
  - 2026-10-29 14:03 · [[New skill]] · Good · first review · next in 5d
  ```

  A test adds one line per skill it covered: `- … · [[New skill]] · Good · first review · [[Quiz New skill]] 2/3 · next in 5d`. The log is the history a later FSRS optimisation trains on, and it counts the day's new atoms and reviews for the limits.

## Scheduling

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
  - **A diagnostic's misses:** a skill rated Again in a diagnostic before it was ever learned stays new, to be taught (explainer, then quiz) rather than reviewed a minute later; its score and evidence are kept, and the log says "not known yet" (not counted in the day's limits).
- **The day's queue**, per lesson, in this order:
  1. memories due, most overdue first;
  2. tests not yet taken whose skills are unlocked (diagnostics always);
  3. skills due with no test waiting, which need a new quiz;
  4. new atoms in the lesson's order (`sequence`, then the graph's order, prerequisites first). A new skill with a test waiting is queued as that test.
  - Each lesson keeps within its `new_per_day` and `reviews_per_day`; all lessons together keep within 30 new atoms and 300 reviews a day, as Anki's deck and global limits do.
  - A new lesson's limits come from its time a day: one new atom per three minutes, ten reviews per new atom. With no time given they are 10 and 100.
- **Prerequisites gate new atoms:** a new atom waits until every atom it requires in its lesson is *passed*, so a lesson moves on one objective at a time. Passed is a lower bar than mastered (October 30, 2026; Macklin agreed, so a chain of prerequisites doesn't wait days at each step): a skill at 75% or more on its last test (a Good grade) with at least four questions answered on it (`PASS_SCORE`, `PASS_EVIDENCE`), a memory whose last recall wasn't a miss; a mastered atom is passed too. A card's "after …" names the atoms not yet passed. "I already know this" records an Easy first review, so a learner can start further along.

## Engineering defaults (the note's open questions)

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
- **A lesson's dashboard** (October 30, 2026; [Learn: the lesson dashboard and reading explainers](learn-dashboard.md)). A lesson in the list opens its dashboard beside the list, and Learn opens on the lesson used last (`learn-reading.json` in the support folder), else Today. In one column it shows:
  - the title, the goal and a bar of the atoms (mastered, learning, ready, locked), with **Map** (the graph below), **Tutor** (a Tutor pane beside) and the note;
  - **one next step** for the skill being worked on: Continue reading or Read the explainer, Take quiz, Waiting for grades, or Ask the tutor for a new quiz; else Review N, or a lesson still being made;
  - **Skills:** working on (the first unlocked and not passed), last worked on (the latest test, review or reading of its explainer), and next;
  - **Explainers:** the skills' explainers in the lesson's order, then the Content folder's others, each with its status (not started with its minutes, Reading with percent and minutes left, Skimmed, Read). Five a page (`ui::Pager`); it opens on the page holding the one worked on;
  - **Memory:** Review N (the map's count), what's due today, how many come back this week, how many are mastered, and those missed last time (a chip recalls one).
- **Today** has three sections:
  - Tests to take;
  - Recall: memories, with Start review;
  - Skills: to learn (read the explainer, then a quiz), or needing a new quiz.
- **New lesson** asks for the goal and the time a day.
  - **Its title is generated** as a chat's is (October 30, 2026; Macklin: "lessons should get generated titles, like how the chat applet does").
    - **When:** Start lesson first asks Settings → Text generation's model (since October 30, 2026; before, the lesson's model) for a 2–6 word title naming the subject, through its local CLI login, with Settings → Chat's generated-titles switch and the title instructions. The button reads "Naming the lesson…" meanwhile.
    - **Then the lesson is made:** the title is also the lesson's folder, so the lesson is named before it is made, not renamed later the way a chat is.
    - **Fallback:** with titles off, or no usable title within 20 s, it is the goal's first words as before.
    - **Code:** `chat_model::instructions::lesson_title_prompt`, `chat_runtime::titles::generate_title`.
- **A lesson's map** (reached from its dashboard's Map; its back arrow returns to the dashboard) takes the whole pane: its graph, with the lesson list put away and no header or side panel (October 29, 2026; Macklin: "remove the right sidebar and top bar … the UI should be a floating bar at the bottom … don't cram too much information, make it visually appealing").
- **A review or a test** takes the whole pane too: no lesson list, and a back arrow at the left of its header in place of End review / Leave test (Esc still leaves; a test keeps its answers). Their Markdown is 15.5 px on 28 px lines, a little larger than the chat's, so inline fractions clear the lines around them (October 30, 2026; Macklin: "make it like the lesson view, we get a back arrow, but the sidebar goes away"; "larger line spacing … increase text size by a bit").
  - **The floating bar** (bottom centre) has:
    - Back, to the lessons;
    - the lesson's name with a ring of its progress and "4/11";
    - Review (the memories due);
    - the lesson's note and Fit;
    - Progress.
  - **Progress** opens a panel above the bar, with four tabs:
    - Progress: a ring, mastered, learning, ready, locked and tests taken, the goal, and the graph's key;
    - Next: today's next steps;
    - Upcoming: what comes back, soonest first;
    - Overdue: what is past due, and tests left part-way.

    A row selects its node, and Escape closes the panel.
    - **Size:** the panel is the same height on every tab, and a longer tab scrolls (Macklin: "the height of this floating ui should be the same no matter the tab (scroll for overflow y)").
    - **Tabs:** the tabs share the panel's full width equally (`ui::FilterTabs::fill`), with no blank stretch after the last one.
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
  - **The graph,** laid out by physics as the Vault graph is, but held in order (Macklin asked for "physics and circular nodes", like learnharness or the Vault graph, with memory nodes "grouped together and colored differently", then for it to stay as ordered as the column layout):
    - **nodes** are circles: skills in the accent colour, memories smaller and amber (the warning colour), tests smaller and neutral;
    - **rings:** a ring shows each node's mastery or score, green once mastered, and locked atoms are faint;
    - **order:** each node is pulled firmly toward its column (its depth, right of what it requires) and softly toward its row (its place in the sequence), with each column centred;
    - **memory clouds** (Macklin: memory atoms "should live in their own cloud region … colored, with the memory atoms being smaller", in "multiple memory cloud clusters … for their own level of learning objectives", shaped "more natural and organic", not square):
      - memories gather below the skills in one cloud per level; a memory's level is its column, the one after the skills it builds on;
      - a cloud's outline is a smooth curve through the hull of soft, gently wavy ellipses around each memory and its label;
      - it has a flat amber fill, a dashed edge, and a "Level N · k memories" caption above it;
      - memories hold their places in their clouds: their edges are drawn but don't pull them;
      - **zoom** (Macklin: a cloud shouldn't "grow/shrink with zoom … the shape should be the same", with "smoother lines/curves"): clouds, labels and captions are all sized in layout units and scale with the camera, so the whole graph zooms like a picture and a cloud keeps one shape. Text smaller than 7 pt is left out unless its node is hovered or selected. A label longer than 34 characters ends in an ellipsis; hovering its node shows the whole title, wrapped and centred under the circle (October 30, 2026; Macklin: "if I hover, the title, which is cut off by ellipses, can show multiple lines"). It takes its room first, so the labels it would cover give way, and it's drawn on top; when the pointer leaves, the cut label and the overlap rule come back. The hovered and selected nodes' circles are kept clear the same way: a label that would be drawn over them gives way (Macklin: "this node is blocked by a title even when hovered"). The outline is a smooth blob around the members (October 30, 2026; Macklin: "they should be smoothed, no 'edges'"): its distance from the cloud's middle all the way round, kept to its five slowest waves, then grown just enough to hold every member.
      - **a cluster, not a column** (October 30, 2026; Macklin: "the column of memories doesn't have to be a column, it can be a cluster"): a cloud's memories sit in staggered rows, about as tall as wide, and clouds sit side by side under the graph, each near its column. Atoms are smaller too (skill 11, test 7, memory 5 in layout units; Macklin: "the atoms can also be even smaller").
    - **edges** are left-to-right curves with arrowheads, dashed into tests;
    - **gestures:** drag a node, pan the background, zoom with the wheel or a pinch, and Fit; the camera follows the layout until moved by hand.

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
  - **once finished,** the results: each skill's result, rating and next quiz; or, while written and code answers wait for the tutor's grades, which ones wait, each with Grade it myself (the reference answer and rubric, then right, partly or wrong). Then Review answers: each question with the correct option or reference answer, the answer given, its grade and who gave it, the feedback, the check's output, the thoughts and the explanation, the strip marking right, partly right, wrong and waiting.

  Leaving (the back arrow or Esc) keeps the answers so far. A taken test's card offers Review answers.

## The tutor beside the lesson

Built October 30, 2026, from the design Macklin approved ("Go ahead and build all the features that we were talking about"). He had asked for the popup to grow, for Add to Tutor from explainers and memory atoms, for a Socratic tutor that can change them live, and for a tutor in its own pane "as well as not changing how the tutor in the Learn applet is able to open already".

- **The popup grows.** The bar's Tutor still opens the popup above the bar. Its header has two buttons beside the stage:
  - **Enlarge** fills the whole Learn pane with it (over the graph and the bar); the same button shrinks it back (`LearnPane::toggle_tutor_size`).
  - **Open as a pane** moves the conversation into a Tutor pane beside Learn, on the same chat, and closes the popup (`LearnEvent::OpenTutor`).
- **The stage goes once the lesson is made** (October 30, 2026; Macklin: "this top banner from setting up the lesson should stop showing some amount time after the lesson is already finished setting up: right now it never stops showing"). The popup's stage strip (the stage, "step k of 10", the tutor's summary, the stage card on hover) shows while the lesson is being made and for a day after it reaches Teaching; then only the popup's buttons remain (`Lesson::made_a_while_ago`, `MADE_SHOWN_FOR`). `set_stage` writes `stage_since` when the stage changes; a lesson that reached Teaching before that field existed counts as made long ago.
- **The Tutor applet** (launcher, Explore, beside Chat; the `tutor` pane kind, `learn/tutor_pane.rs`, `workspace/tutor_host.rs`):
  - **The same chat pane:** the Chat applet's own `ChatPane` on Learn's chat store, embedded, so rendering and the composer are the Chat applet's.
  - **The lesson is its project,** as in T3 Code: a lesson picker at the top (with the lesson's stage, and a button that opens the lesson in Learn). The chat list holds only that lesson's chats: its tutor, forks and side chats (`set_scope`). Switching lessons switches the list and shows that lesson's chat used last.
  - **New chat** starts another chat with the lesson's tutor (`agents::start_side_chat`) and records it in the lesson's `chats` (`agents::record_chat`); a fork made in the pane joins the lesson too.
  - **Saved state:** `lesson` and `threadId`, so it comes back after a restart or after its tab is unloaded.
  - **Placement:** it opens beside the pane it came from (Learn, or an explainer's browser tab), docked as a chat is; one already open is reused.
- **Add to Tutor.** Each puts a chip in a Tutor pane's composer (opened beside, or reused), focused so the learner can type their question. The chat is the lesson's chat used last (shown last in the popup or a Tutor pane, else the latest active, else the tutor); the learner can switch or start one from the pane.
  - **A passage of an explainer drawn in Learn:** selecting text shows a small "Add to Tutor" toolbar under the selection's end. Its chip is a quote naming the explainer and where the passage is: the numbered section and its title, the figure, the kind of block (`explainer-selection`, labelled "Check skill · §1 The rule"). Adding clears the selection.
  - **In the app's browser** (Open in browser): the page shows the same toolbar (`browser.js`) and sends the passage, its section, figure and block through the explainer bridge (`\u0001notolibra-explainer {"tutor": …}`); formulas go as their TeX, as the native view copies them.
  - **A memory atom:** "Ask the tutor" on its card in the graph and on its review screen attaches it (`learn-atom`): its question and answer, where it was attached from, and whether the answer has been seen (the tutor won't give away an answer not yet seen).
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
  - **Edits it makes itself:** small requested edits to memory atoms (wording, an example, a diagram in the note's Markdown) and skill descriptions, through `write_atoms`.
  - **Edits it hands off:** explainer rewrites, new sections and new explainers go to the explainer agent (`start_agent`), then both reviewers, so they keep their sources and reviews.
- **Live updates.** Learn reads changed notes again, and an atom's card and review draw from the library, so a tutor's `write_atoms` shows at once. An explainer open in Learn whose file (or its lesson's `components.js`) changes on disk is read and drawn again where it was, keeping its scroll, ticks and drawing until the new one is ready (`LearnPane::explainer_changed`).

Defaults chosen here, to confirm: the enlarged popup covers the bar too (shrink to get it back); "Ask the tutor" is on memory atoms only, as asked (skills could have it too); an Add to Tutor from a test page isn't offered (a test's questions aren't selectable text).
