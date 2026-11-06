//! The Learn applet's model (docs/learn.md, and docs/learn-course-design.md
//! for lessons shaped like courses, November 2, 2026), without gpui.
//!
//! Everything is Markdown in the vault's `Learning` folder:
//!
//! - **Lessons** ([`lesson`]): `Learning/<Lesson>/<Lesson>.md`, a note with
//!   `type: lesson`, the goal, the daily limits, the mastery threshold
//!   (0.8 on a skill's low end), the grading breakdown and the planned
//!   sequence.
//! - **Atoms** ([`atom`]): the notes under the lesson's `Atoms` folder,
//!   one folder per type (`Atoms/Skills`, `Atoms/Memory`, `Atoms/Quizzes`,
//!   `Atoms/Assignments`), with `type: skill-atom` (a Bloom-style learning
//!   objective, learned from its content: readings, videos, code-alongs,
//!   audio and explainers, sources first) or `type: memory-atom` (a
//!   question and answer, recalled as a flashcard). Each carries its FSRS
//!   memory state in its properties and links the atoms it requires.
//! - **Test atoms** ([`test_atom`], [`question`]): quizzes, re-checks,
//!   diagnostics and placements (all in `Atoms/Quizzes`). Each is taken
//!   once; its questions target objectives at their Bloom level, with a
//!   difficulty, and keep the learner's answer (or "I don't know"),
//!   thoughts and the tutor's diagnosis.
//! - **Assignment atoms** ([`assignment`]): long-form work in a real
//!   workspace, with parts, checks and a rubric, attempted, handed in,
//!   graded per criterion, revised and redone.
//! - **Evidence from conversation and help** ([`evidence`]):
//!   `Learning/<Lesson>/Evidence.md`.
//! - **Measuring a skill** ([`measure`], [`history`]): every answer,
//!   criterion and evidence entry is evidence with a guess rate, a slip
//!   rate and weights; a skill's estimate, low end and high end come from
//!   the newest full measure of it, computed from the notes at scan time.
//!   Successes credit what a skill builds on; diagnosed gaps name failures.
//! - **Content** ([`CONTENT`]): explainers and other material the atoms
//!   are learned from, in the lesson's `Content` folder.
//! - **The review log** ([`log`]): `Learning/<Lesson>/Review log <month>.md`,
//!   one line per review, which also counts the day's reviews for the
//!   limits (the older `Review log.md` is still read).
//! - **Decks of cards** ([`deck`], [`cards`], [`taught`]): many flashcards
//!   to a note, taught where `taught_in` says, in stages; their states and
//!   listing; their clips ([`audio`]). **Settings** ([`settings`]): the
//!   limits, stages and audio's autoplay, with who set each.
//! - **Lists** ([`list`]): tables of items (CSV, TSV, Markdown tables,
//!   Anki's text exports) inspected and imported as decks, linked through
//!   a subject's **pack** ([`pack`]) when a deck names one.
//! - **Scheduling** ([`schedule`]): FSRS-7 (fsrs-rs) at 90% retention. A
//!   memory atom is reviewed by recall; a skill atom by each occasion that
//!   covers it (a test, an assignment attempt), and by credit from harder
//!   skills' successes; its stability says how well it has held.
//! - **The day's queue, the next step** ([`library`]), **the lesson's
//!   grade** ([`lesson_grade`]) and **the lesson graph** ([`graph`]).
//! - **Placement** ([`placement`]): a placement test asked adaptively, the
//!   next question where an answer settles the most.
//! - **Practices** ([`practice`]): short exercises inside a skill's study,
//!   after a content item; never mastery, and a missed one is reviewed on
//!   its own FSRS schedule when the learner chooses.
//!
//! Nothing is locked: prerequisites order the suggestions, never gate
//! what can be opened.

pub mod assignment;
pub mod atom;
pub mod audio;
pub mod cards;
pub mod code;
pub mod decision;
pub mod deck;
pub mod evidence;
pub mod explainer;
pub mod grading;
pub mod graph;
pub mod history;
pub mod lesson;
pub mod lesson_grade;
pub mod library;
pub mod list;
pub mod log;
pub mod map;
pub mod measure;
pub mod pack;
pub mod pipeline;
pub mod placement;
pub mod pool;
pub mod practice;
pub mod props;
pub mod question;
pub mod schedule;
pub mod settings;
pub mod taught;
pub mod test_atom;
pub mod typed;

/// The vault folder the applet keeps everything in.
pub const FOLDER: &str = "Learning";

/// The folder inside a lesson's that holds its atoms, one folder per type
/// (`atom::Kind::folder`, `test_atom::FOLDER`). Atoms are found by their
/// `type` wherever they are in the lesson's folder, so notes moved by hand
/// still count; this is where new ones are written.
pub const ATOMS: &str = "Atoms";

/// The folder inside a lesson's that holds its content: explainers and
/// anything else the atoms are learned from. Explainers are found by name
/// anywhere in the lesson's folder; this is where they belong.
pub const CONTENT: &str = "Content";

/// Whether a note is one Learn shows itself (a lesson, a skill or memory
/// atom, a test, an assignment), by its `type`: a link to it opens in Learn, not as Markdown.
pub fn is_learn_note(content: &str) -> bool {
    matches!(props::Props::read(content).text("type"), Some("lesson" | "skill-atom" | "memory-atom" | "test-atom" | "assignment-atom"))
}

/// `<lesson folder>/Content`.
pub fn content_folder(lesson_folder: &str) -> String {
    format!("{}/{CONTENT}", lesson_folder.trim_end_matches('/'))
}

/// `<lesson folder>/Atoms/<kind folder>`: where new atoms of a type go.
pub fn atoms_folder(lesson_folder: &str, kind_folder: &str) -> String {
    format!("{}/{ATOMS}/{kind_folder}", lesson_folder.trim_end_matches('/'))
}
