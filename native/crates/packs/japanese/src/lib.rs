//! Learn's Japanese pack, its data layer (docs/learn-language-courses.md →
//! Review kinds and packs). No gpui and nothing from the app.
//!
//! - `builder`: makes the one pack file from pinned upstream sources (a port
//!   of remlang's Japanese seed); `examples/build_pack.rs` runs it.
//! - `Pack`: the file, opened by mapping it: `lookup` (entries shaped as
//!   jmdict-simplified's, with pitch and frequency), `entry`, `kanji`
//!   (KANJIDIC2, KRADFILE, animCJK strokes), `examples`, `link` (the list
//!   linker).
//! - `kana`, `pitch`: mora splitting, romaji to kana as typed, pitch patterns.
//! - `stroke`: the `stroke` review's matching and grading, outlines, and the
//!   stroke-order animation's timing.
//! - `fixture`: a tiny pack from hand-made snippets, for tests and the app's check.
//!
//! The data stays a separate file in the app's support folder
//! (`default_path`), never compiled in; CREDITS.md has each source's terms.

pub mod builder;
pub mod fixture;
pub mod format;
pub mod kana;
pub mod link;
pub mod meta;
pub mod model;
pub mod ojad;
pub mod pack;
pub mod pitch;
pub mod stroke;

pub use kana::{
    fold, hiragana_to_katakana, katakana_to_hiragana, mora_count, romaji_to_kana,
    romaji_to_kana_typing, split_mora,
};
pub use link::{Candidate, Decision, ListRow, Reason, SenseScore};
pub use meta::Meta;
pub use model::{
    Character, Entry, Example, Gloss, KanaForm, KanjiForm, PitchAccent, PitchSource, STROKE_BOX,
    Sense, Stroke,
};
pub use pack::{Pack, default_path, support_dir};
pub use pitch::{PitchPattern, pitch_levels, pitch_pattern};
