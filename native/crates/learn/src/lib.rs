//! The Learn applet's model (docs/learn.md), without gpui.
//!
//! Everything is Markdown in the vault's `Learning` folder:
//!
//! - **Lessons** ([`lesson`]): `Learning/<Lesson>/<Lesson>.md`, a note with
//!   `type: lesson`, the goal, the daily limits and the planned sequence.
//! - **Atoms** ([`atom`]): the notes under the lesson's `Atoms` folder,
//!   one folder per type (`Atoms/Skills`, `Atoms/Memory`, `Atoms/Quizzes`),
//!   with
//!   `type: skill-atom` (a Bloom-style learning objective, learned from its
//!   explainer and mastered) or `type: memory-atom` (a question and answer,
//!   recalled as a flashcard). Each carries its FSRS memory state in its
//!   properties and links the atoms it requires.
//! - **Test atoms** ([`test_atom`], [`question`]): quizzes and diagnostics
//!   (both in `Atoms/Quizzes`),
//!   the only measure of a skill's mastery. Each is taken once; its
//!   questions target objectives at their Bloom level, with a difficulty,
//!   and keep the learner's answer and thoughts.
//! - **Content** ([`CONTENT`]): explainers and other material the atoms
//!   are learned from, in the lesson's `Content` folder.
//! - **The review log** ([`log`]): `Learning/<Lesson>/Review log.md`, one
//!   line per review, which also counts the day's reviews for the limits.
//! - **Scheduling** ([`schedule`]): FSRS-7 (fsrs-rs) at 90% retention. A
//!   memory atom is reviewed by recall; a skill atom by each test that
//!   covers it, and its mastery is its retrievability.
//! - **The day's queue** ([`library`]) and **the lesson graph** ([`graph`]).
//!
//! Defaults for the questions docs/learn.md leaves open (how a combined
//! skill's lapse flows to its parts, edge weights, de-duplication) are the
//! simplest: atoms are scheduled independently, prerequisites gate new
//! atoms, and edges are unweighted.

pub mod atom;
pub mod code;
pub mod explainer;
pub mod grading;
pub mod graph;
pub mod lesson;
pub mod library;
pub mod log;
pub mod pipeline;
pub mod pool;
pub mod props;
pub mod question;
pub mod schedule;
pub mod test_atom;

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
/// atom, a test), by its `type`: a link to it opens in Learn, not as Markdown.
pub fn is_learn_note(content: &str) -> bool {
    matches!(props::Props::read(content).text("type"), Some("lesson" | "skill-atom" | "memory-atom" | "test-atom"))
}

/// `<lesson folder>/Content`.
pub fn content_folder(lesson_folder: &str) -> String {
    format!("{}/{CONTENT}", lesson_folder.trim_end_matches('/'))
}

/// `<lesson folder>/Atoms/<kind folder>`: where new atoms of a type go.
pub fn atoms_folder(lesson_folder: &str, kind_folder: &str) -> String {
    format!("{}/{ATOMS}/{kind_folder}", lesson_folder.trim_end_matches('/'))
}
