//! Note creation's pure parts, ported from `src/creation/` (docs/note-creation.md):
//!
//! | Module | Source |
//! | --- | --- |
//! | [`moment`] | Moment 2.30.1's `format` and strict parsing, `en` locale |
//! | [`model`] | `model.ts`: periodic rules, `periodDate`, `datedPath`, `dateFromNote` |
//! | [`properties`] | `note-properties.ts`: the new-note properties (0.2.205) |
//! | [`templater`] | `templater-compatibility.ts`: the bounded Templater adapter |
//! | [`insertion`] | `template-insertion.ts`: Insert template's property merge |
//!
//! Writing notes (`electron/note-creation.ts`) is `vault_ops::creation`.

pub mod insertion;
pub mod model;
pub mod moment;
pub mod properties;
pub mod templater;

pub use model::{PeriodKind, PeriodSettings, Periods};

/// `newNoteMode`: what ⌘N and the launcher's New note make.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NewNoteMode {
    /// A timestamped Zettel, at once.
    #[default]
    Unique,
    /// Ask for a title (the creation dialog).
    Named,
}

impl NewNoteMode {
    pub fn id(self) -> &'static str {
        match self {
            NewNoteMode::Unique => "unique",
            NewNoteMode::Named => "named",
        }
    }
}
