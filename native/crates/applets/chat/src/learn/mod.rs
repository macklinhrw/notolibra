//! The Learn applet (docs/learn.md): lessons kept as Markdown in the
//! vault's `Learning` folder, each a graph of skill atoms (objectives to
//! master) and memory atoms (things to recall), scheduled with FSRS-7. The
//! model, without gpui, is the `learn` crate.
//!
//! - [`pane`]: the `learn` pane kind's state: the lessons read off the UI
//!   thread and read again whenever a note under `Learning/` changes (so
//!   editing an atom's note updates the graph), new lessons and atoms,
//!   and review sessions, whose ratings are written into the atoms'
//!   properties and the lesson's review log.
//! - `render`: the chat-like layout: the lesson list on the left (Today,
//!   then the lessons), the page on the right (Today's queue, a new
//!   lesson's goal, a review or a test).
//! - `test_run`, `test_view`: a test being taken, question by question
//!   (multiple choice, free response, code in the plain code editor), its
//!   soft clock and thoughts box, and its results and grading
//!   (docs/learn-questions.md).
//! - `lesson_view`: a lesson's page: its graph across the pane, the list
//!   put away, and a floating bar with a Progress panel and a card for the
//!   selected node.
//! - [`graph_view`]: a lesson's atoms in columns by what they require,
//!   filled by mastery.
//! - [`agents`]: a lesson's tutor and agents on the chat engine, in the
//!   Learn space's own store (docs/learn-pipeline.md); the tutor's chat shows
//!   in a popup above the bar.
//! - [`tutor_pane`]: the Tutor applet, a lesson's chats in their own pane
//!   with a lesson picker (Open as a pane, Add to Tutor).
//! - `assignment_view`, `study_view`, `skill_view`, `course`: lessons
//!   shaped like courses (docs/learn-course-design.md): an assignment's
//!   page, a skill's study step and its page (estimate, range, evidence),
//!   and the tutor's course events (an idle assignment, a return, a
//!   finished lesson).
//! - `review_view`: a deck card's first look, and a `type` review's
//!   answer box (docs/learn-language-courses.md).
//! - `card_audio`: a card's clips played on the review screen, its first
//!   look and the Cards tab: buttons, autoplay and R to replay
//!   (docs/learn-language-courses.md, "Card audio").
//! - `practice_view`: practices (`learn::practice`): the card after the
//!   content item a practice follows, a missed practice's review, and the
//!   course page's Practice tab.
//! - [`list_tools`]: the deck builder's list tools (`inspect_list`,
//!   `import_deck`, `resolve_links`) and `import_report`, the gate before
//!   a lesson leaves its curriculum stage (docs/learn-language-courses.md,
//!   section 6).
//! - [`cards_view`], [`settings_view`]: the course page's Cards tab (every
//!   card, virtualized, with filters and bulk actions) and Settings tab
//!   (limits and stages, who set each) (docs/learn-language-courses.md,
//!   sections 2 and 4).
//! - [`kinds`], [`packs`]: review kinds and field renderers a pack adds
//!   (the review screen, the first look and the Cards tab ask the
//!   registry), and the packs Learn ships with (`packs::japanese`:
//!   `reading`, `pitch`, `pitch-listen`, furigana, the pitch graph, stroke
//!   counts, `lookup_word`) (docs/learn-language-courses.md, section 3).
//! - [`check`]: the hidden end-to-end check (`NOTOLIBRA_LEARN_TEST=1`), with
//!   `check_course_ui` for the course pages.

pub mod agents;
mod assignment_view;
pub mod card_audio;
pub mod cards_view;
mod course;
pub mod course_page;
mod course_rows;
pub mod course_store;
mod derived;
pub mod explainer;
pub mod graph_view;
mod history;
pub mod kinds;
pub mod learn_tools;
mod lesson_view;
pub mod list_tools;
pub mod packs;
pub mod pane;
pub mod practice_view;
mod render;
mod review_view;
pub mod settings_view;
mod skill_view;
mod study_view;
mod test_run;
mod test_view;
mod text_select;
pub mod tutor_pane;
mod vim_keys;
pub mod visual_tools;

pub use pane::{LearnEvent, LearnPane};
pub use tutor_pane::{TutorEvent, TutorPane};
