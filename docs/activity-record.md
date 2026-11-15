# The activity record: where time goes across the app

Status: **design draft, November 10, 2026. Its product questions are decided ([Decided](#decided)); nothing is built.** It is the app-wide half of [Learn: the learner model](learn-learner-model.md): that doc says what the model needs to know about time; this one proposes how the whole app records it. [Open questions](#open-questions) lists what Macklin has to decide.

## What Macklin asked for

November 10, 2026:

- **An app-wide system:** "I want to have a wider system across the app that ties into learn -> we can easily track things like: user clicks the watch button or read button (goes to pdf reader or youtube from learn page) and we should be able to think of a sophisticated system to measure user's time spent on different areas so we can better understand them and use these numbers in the learn model".
- **What it is for:** "how much time did they spend on content? then that informs our predictions into whether they get questions correct and we can tweak the model. The system should be comprehensive and complete".
- **Time on screen is not time working** (the same day, on question times): "sometimes they might shift to doing something else, or stop trying mid-attempt".

## Decided

November 10, 2026, by Macklin:

- **Everything is recorded at full detail,** in every pane: each note, file and web address, not only lesson content ("yes full detail sounds good").
- **Two storage layers:** raw spans in a local database, and a study log in the vault as the durable record ("sounds good").
- **Another app in front means away,** and nothing more: "everything should be done in-app (applets) so other apps in front just mean 'away'". The record never names the other app, and never infers work from outside the app.
- **Study outside the app is the learner's own report:** "it can be self-reported by the learner". It is entered by hand and kept apart from recorded time.
- **Coverage suggests Done; the learner marks it** ("coverage suggests it").
- **Explainers' time moves onto the shared record** ("shared record"); the page's own stopwatch goes.
- **A running Pomodoro labels the activity inside it,** and the Pomodoro shows what was actually done ("yes it should").
- **Recording is opt-in** ("opt-in sounds good"): off until the person turns it on, with this doc's limits stated where they do.
- **Raw spans are kept forever.** Macklin left the form to this design: "forever if possible, or organized properly; whatever you think makes the most sense and is future-proofed". [Kept forever](#kept-forever) is the answer.

## What exists today

Time is recorded in five places, each its own way, and none knows about the others.

| Where | What it records | How |
|---|---|---|
| Explainers (`learn/explainer/reading.rs`) | Seconds on the page, the place left, the furthest point | Time between scrolls, pointer moves and clicks; gaps over 3 minutes dropped. Kept in `learn-explainers.json` |
| Tests (`learn/test_run.rs`) | A question's `seconds` | Time the question was on screen, whether or not the app was in front |
| Lessons (`learn/course_store.rs`) | When each lesson was last opened | `learn-course.json` |
| Content items | Done | The learner's click. A PDF's page and a video's position aren't tracked (the course design's "not built yet") |
| The browser, the PDF and ebook readers | The current page, the section, whether media is playing | Held while the pane is open, for their own screens. The browser keeps its history |

What is missing:

- **Time on a PDF, a book, a video or a web page** opened from Learn. The source is opened (`LearnEvent::OpenLink`, with the skill it came from) and nothing more is known until Done.
- **One meaning of "time".** Explainers drop idle gaps; tests don't.
- **Whether the app was in front.** The workspace watches window activation only to unload tabs.

## The design in brief

1. **One recorder for the whole app** writes **spans**: from this moment to that one, this pane showed this thing, in this state.
2. **A span says what was shown, where in it, and how attended:** the subject (a PDF, a video, a note, a question), the place (page 12, 14:02 in the video), and flags (visible, focused, app in front, input recent, media playing).
3. **Applets report; they don't measure.** Each pane says what it is showing. The recorder alone watches the window, the panes and the clock, so every applet's time means the same thing.
4. **The record is facts; meaning is computed later.** "Active time", "a sitting", "time on this skill's content" and "how much of the reading was covered" are queries over spans, so their rules can change and all history is re-read.
5. **Learn asks by content item.** Time counts for a content item whether it was opened from Learn's Watch or Read button or any other way, by matching the subject and place to the item's source and range.
6. **Local, visible and correctable.** It stays on the machine; the learner can see it, pause it, and correct it.

## Principles

1. **Record facts, derive meaning.** No threshold is baked into the record. The idle cut-off, what counts as a sitting and what counts as "read" are all applied when asked.
2. **A recorded time is an upper bound on effort** (the learner model's principle 7). The record keeps the parts apart, so a reader can choose the cautious one.
3. **Applets stay passive.** A pane exposes what it shows; it never keeps its own clock. This also keeps pointer and hover paths free of new work.
4. **Nothing is recorded about what was typed or seen.** Timings and counts only: no key contents, no screen capture, no camera.
5. **What the app can't see is entered, not guessed.** Study on paper, a phone or another machine is the learner's own report, marked as such.

## 1. What a span holds

| Field | Meaning |
|---|---|
| Start and end | Wall-clock start, and a length from a clock that doesn't jump |
| Pane | Which pane, and its kind (note, browser, PDF, book, code, terminal, Learn, tutor, chat, and so on) |
| Subject | What was shown: a vault path, a web address, a chat, a test and its question |
| Place | Where in the subject: a PDF page, a book section, an explainer section, a video's time range and speed, a question's number |
| Flags | Visible; focused; app in front; screen awake; input recent; media playing |
| Purpose | What opened it, when known: a skill's content item, an assignment, a tutor link |

A span ends, and a new one starts, whenever any field changes: a tab switch, a page turn, the app leaving the front, the learner going idle.

**Idle.** When no key, pointer or scroll input has arrived for 30 seconds, the span is cut at the last input and an idle span begins. Any longer cut-off (the explainers' 3 minutes, say) is then a query: idle spans shorter than the cut-off count as active.

**Several panes at once.** Each visible pane has its own spans. A PDF beside a note beside the tutor all record, with one of them focused. Queries decide who gets the time ([section 3](#3-what-is-derived)).

**Events.** Some things are moments, not spans: a source opened from Learn (the Watch or Read click, with its skill and item), Done, a check run, a message sent to the tutor, a video seek. They are rows with a time, a subject and a kind.

## 2. What each area reports

| Area | Subject | Place | Extra |
|---|---|---|---|
| PDF reader | The file | The page most in view (the reader already computes it) | |
| Ebook reader | The book | The section and fraction through it (`epub::progress`) | Read aloud playing |
| Browser | The address | For a page with media: the video's current time, speed and length | Playing, paused. The browser's page script already reads each media element; it would add the time and speed |
| Explainers | The page | The outline section in view | Replaces the page's own stopwatch |
| Tests and practices | The test | The question shown | Typing in an answer; "I don't know" |
| Assignments | The workspace | The part and the file | Edits, check runs |
| Code and terminal | The file or folder | | Edits, commands run (counts only) |
| Notes | The note | | Edits (counts only) |
| Tutor and chat | The chat | | Composing; waiting on a reply; reading one |
| Review of memories | The lesson | The card | Answer shown; the rating |
| Everything else (Files, Feeds, Piano, Score, tools) | The pane's kind and what it has open | | |
| Outside the app | Nothing | | Away |

**Full detail everywhere.** Every pane records its subject in full, whether or not a lesson uses it, so time can be read by area of the app as well as by lesson.

**Away from the app.** When another app is in front, the record says only "away". Which app it was is never recorded, and files changing on disk meanwhile aren't read as work: study and assignments are done in the app's own applets (its code editor and terminal included).

**Paper, a phone, another machine** (decided). The learner reports it ("studied this elsewhere, 40 minutes") against a content item or a skill. It is marked self-reported and kept apart from recorded time: it has no parts, no coverage and no sittings, so the model can weigh it separately.

## 3. What is derived

All of these are queries, with their rules in one place.

- **Time in parts,** for any subject or content item:
  - **on screen:** some pane showed it;
  - **in front:** it was visible, the app was in front and the screen was awake;
  - **active:** in front, and either input was recent or its media was playing.
- **Who gets the time when several panes are visible.** A content item's time is the union of the moments any pane matching it was in front. A note or the tutor focused beside a visible reading doesn't take the reading's time away: taking notes on it is studying it. The stricter figure, the item's pane itself focused, is kept too.
- **Coverage:** how much of an item's range was actually in view or played.
  - A reading: the share of its pages or sections seen for at least a minimum time each (the explainers' rule today: the end reached with at least a third of the estimated time).
  - A video: the share of its time range played, counting each second once however often it was replayed, with the speed.
- **A sitting:** a run of activity with no break longer than a cut-off. Its length, its breaks and its time of day.
- **Matching a content item:** a span counts for an item when its subject is the item's source and its place falls in the item's range, however the pane was opened. The purpose stamp from a Watch or Read click settles cases a match can't (two items sharing one source).
- **Before an answer:** for each scored answer, the active time and coverage on the skill's content beforehand, when it was last studied, and what else happened in that sitting. These are the learner model's inputs.
- **Totals:** by day, lesson, skill, content item and area of the app.

## 4. How Learn uses it

- **Coverage suggests Done.** When an item's coverage passes the bar, its row offers Done ("Looks finished"); the learner marks it, and can mark it without the suggestion as now. This supplies the PDF and video tracking the course design left open.
- **Explainers read their time from the record.** "Read" and "Skimmed" keep their rule (the end reached with at least a third of the estimated time), now on active time. `learn-explainers.json` keeps the place left, the furthest point and the reading settings. Seconds recorded before the change stay as they are, for pages with no spans.
- **A question's time comes in parts,** replacing the single `seconds` for new answers (older answers keep theirs).
- **The model gets study time as an input** ([the learner model](learn-learner-model.md#2-the-model)): active minutes and coverage on a skill's content, and how long ago.
- **Planned against actual:** each item's `minutes` beside what it took, and the lesson's time a day beside the day's real total.
- **The tutor reads summaries,** through `lesson_status` and `read_results`: time and coverage per item, and time before each answer. It never reads raw spans. Like answers and thoughts today, these summaries go to the model provider as part of the tutor's prompt.
- **The screens:** a skill's page shows time studied per item; the dashboard shows the day's and week's time.

## 5. What the learner sees and controls

- **Opt-in.** Recording is off until turned on, in Settings or when Learn first offers it, on a screen that says what is recorded, where it is kept and what it can't know. While off, Learn falls back to Done and the question's own clock.
- **A Time view:** today and the week by area, by lesson and by item, with sittings drawn on a day's line.
- **Pause recording,** from the same place.
- **Pomodoros.** A running Pomodoro is itself a span with its task. Whatever was recorded while it ran belongs to it, by overlap in time, so its page can show where the session actually went, and the Time view can group by Pomodoro.
- **Corrections:** mark a stretch as not studying; add time studied elsewhere. A correction is a row laid over the facts, never an edit of them.
- **Delete:** a stretch of time, or everything about one subject, removed for good.
- **Nothing leaves the machine** except the summaries the tutor is given for its own lesson.

## 6. Where it lives

**Storage, in two layers** (decided).

- **Raw spans and events:** SQLite files, one per year for each vault ([below](#kept-forever)), in the app's support folder (the workspace already bundles SQLite for the browser's data and the vault index). Perhaps a few thousand rows a day, well under a megabyte.
- **A study log in the vault:** one line per sitting per content item in the lesson's folder, with its parts, coverage and breaks. This keeps Learn's rule that the notes are the record: the model reads the study log, so it survives a new machine and can sync with the vault. Raw spans stay local detail, for re-deriving with other rules.

### Kept forever

Raw spans and events are never folded into summaries or deleted by the app. They are organised so that stays cheap and old data stays readable:

- **One file per calendar year.** The current year's file takes the writes. A finished year's file is never written again, so it can't be damaged by today's bug and is simple to back up. A query across years opens the files it needs.
- **Facts only, added and never rewritten.** Corrections, labels and deletions' tombstones are their own rows. Totals, sittings and coverage are computed, and any cache of them is a separate file that can be thrown away.
- **Fixed core, open detail.** A row's core is fixed: start, length, pane kind, subject, flags. The place and anything particular to a pane kind go in a detail field, so a new applet or a new kind of place needs no change to old files.
- **Each file says what could be recorded.** It carries its format version and, by date, which pane kinds and places the app recorded then. A later query can tell "no video time" from "video time wasn't recorded yet", which matters once the model reads years of history.
- **Subjects survive renames.** A span keeps the path or address as it was. A rename or move made in the app adds an event linking old to new, so history follows the file. Whether notes have a stable id to use instead needs checking.
- **Times keep their place.** UTC, with the local offset at that moment, so time of day stays right after travel.
- **Each file names its machine,** so records from two machines can be merged later without clashing.
- **Size.** A rough guess is under a megabyte a day, so a few hundred megabytes a year at most; phase 2 measures it. If a year ever passes a gigabyte, compressing finished years is the first step, not dropping detail.
- **Moving machines.** The files live in the app's support folder, not the vault, since they hold every address visited. They move with the app's other data. The vault's study log already carries what Learn needs.

**Code.**

- **`native/crates/activity`** (no gpui): the span and event types, the store, and every query in section 3, tested against a clock the tests control.
- **The recorder** in the app's workspace: it already knows the panes, which is focused and when the window is active. It asks each visible pane what it shows, on a change and on a slow tick.
- **A small interface in `app_core`** that each pane kind implements: its subject, place and media state.
- **Input** is read as the system's time since the last input, polled every few seconds, instead of hooks on every pointer move. That needs no permission on macOS (to confirm), and each platform has its own call.
- **`open_link`** already carries the note a link came from; it also writes the opened event and stamps the pane's purpose.

**Robustness.**

- **A crash loses seconds, not sessions:** open spans are saved on a 30-second heartbeat, and closed at their last heartbeat on the next launch.
- **Sleep and clock changes:** a span never runs across sleep; lengths come from a steady clock, start times from the wall clock.
- **Checks:** the hidden check moves the recorder's clock, as it does for tab unloading, and runs with no visible window.

## 7. Limits

- **Thinking and being away look the same** when the content is in front and nothing is pressed.
- **A video playing is not a video watched.** Playing counts as active because a lecture gives no input for an hour; it remains an upper bound.
- **Other devices and paper are invisible** unless entered.
- **So every time is a range,** and the model treats time as a noisy input. More time on content can mean more care or more difficulty; its weight is fitted, not assumed.

## 8. Build phases

1. **The crate:** types, store, queries, tests.
2. **The recorder,** at the level of panes: subject, visible, focused, in front, idle, for every pane kind. Done when a day's use reads back as sensible totals by area.
3. **Places:** PDF pages, book sections, explainer sections, a video's played ranges, a test's questions.
4. **Learn:** opened events, matching to content items, coverage, the study log, Done filled in, the tutor's summaries, the numbers on the skill page and dashboard.
5. **The Time view,** pause and corrections.
6. **Model inputs:** time before each answer on replay ([the learner model's phases](learn-learner-model.md#7-build-phases)).

## Open questions

None of the product questions is open; [Decided](#decided) has them.

## Engineering defaults open for review

- **The idle cut:** a span is cut after 30 seconds without input; queries use 3 minutes for "active", the explainers' rule today.
- **A sitting** ends at a break of 15 minutes.
- **Coverage's bar** for suggesting Done: a reading's end reached with at least a third of its estimated time active; a video's range 90% played.
- **The heartbeat:** 30 seconds.
- **Files:** one per year, in the support folder, per vault.
- **The study log:** one line per sitting per content item, in the lesson's folder, one file a month as the review log is.
- **To check when built:** the system's idle time needs no permission on macOS; notes' stable ids; the real size of a day's record; whether the Pomodoro's breakdown is also written into its log note.
## Sources

In the repository: `native/crates/applets/chat/src/learn/explainer/reading.rs` (the 3-minute idle rule), `learn/test_run.rs` (a question's seconds), `learn/study_view.rs` (opening a source), `learn/course_store.rs`, `applets/browser/src/browser_engine.rs` (the page script that reads media elements), `applets/pdf/src/pdf/layout.rs` (`current_page`), `crates/epub/src/progress.rs`, `app/src/workspace/lifecycle.rs` (window activation) and `app/src/workspace/mod.rs` (`PaneContent`, the pane kinds). [Learn: lessons shaped like courses](learn-course-design.md#the-study-step) for Done and the study step.
