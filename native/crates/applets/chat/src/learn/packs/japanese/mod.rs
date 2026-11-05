//! The Japanese pack's Learn side (docs/learn-language-courses.md, section
//! 3): its review kinds `reading`, `pitch`, `pitch-listen` and `stroke`
//! (`stroke.rs`, `stroke/`), its field renderers (furigana, the pitch graph,
//! stroke counts, stroke order), `lookup_word`, and its data registered with `learn::pack`
//! through `learn_japanese` when the pack file is installed.
//!
//! The reading, pitch and pitch-listen reviews need only the card's own
//! fields (`reading`, `pitch`) and the app's voice, so they work on a
//! computer without the pack's data; a card lacking the field shows as a
//! flip card saying so. What needs the data (lookup, the linker, stroke
//! counts, strokes) waits for it, with the hint to build it.

pub mod listen;
pub mod pitch;
pub mod reading;
pub mod render;
pub mod stroke;
pub mod tools;

use crate::learn::kinds;
use std::path::Path;
use std::sync::Arc;

/// Where the app keeps the pack's file: `<support>/packs/japanese/japanese.pack`.
pub fn data_path(support: Option<&Path>) -> std::path::PathBuf {
    support.map_or_else(pack_japanese::default_path, |s| s.join("packs/japanese/japanese.pack"))
}

/// Registers the pack's kinds and renderers, and its data when its file exists.
pub fn register(support: Option<&Path>) {
    kinds::register_kind(Arc::new(reading::Reading));
    kinds::register_kind(Arc::new(pitch::Pitch));
    kinds::register_kind(Arc::new(listen::Listen));
    kinds::register_kind(Arc::new(stroke::kind::Stroke));
    kinds::register_renderer(Arc::new(render::Furigana));
    kinds::register_renderer(Arc::new(render::PitchGraph));
    kinds::register_renderer(Arc::new(render::StrokeCount));
    kinds::register_renderer(Arc::new(stroke::kind::StrokeOrderField));
    let path = data_path(support);
    if path.exists()
        && let Err(error) = learn_japanese::install(&path)
    {
        log::warn!("learn: {error}");
    }
}

/// The card's readings (`reading`, several separated by `,` `、` `;` or `/`).
pub fn readings(field: Option<&str>) -> Vec<String> {
    field.unwrap_or("").split([',', '、', ';', '/']).map(|r| r.trim().to_owned()).filter(|r| !r.is_empty()).collect()
}
