//! The Artboard applet without gpui (docs/artboard.md): a PureRef-inspired
//! reference board stored as a Markdown note, ported from the Electron app's
//! `src/artboard/`.
//!
//! - [`format`]: the note (`artboard: v1`), byte for byte as Electron writes it.
//! - [`model`]: items (images, notes, ink, groups) and their JSON records.
//! - [`geometry`]: item matrices, world boxes, hit tests, transforms.
//! - [`layout`]: packing, rows, push-to-wall, row/column, stack, normalize.
//! - [`snapping`]: neighbours, the grid, the axis lock.
//! - [`store`]: items with grouped undo.
//! - [`crop`]: crops that keep pixels in place.
//! - [`actions`]: the one action registry (keys, menus, palette, shortcuts).
//! - [`editor`]: gestures, commands, the camera and the slideshow.
//! - [`fractional`]: z-order keys as the `fractional-indexing` package makes them.
//!
//! Nothing here draws or decodes images; the app's view renders
//! [`editor::ArtboardEditor::scene`] and does the file work.

pub mod actions;
pub mod crop;
pub mod editor;
pub mod format;
pub mod fractional;
pub mod geometry;
mod js;
pub mod layout;
pub mod merge;
pub mod model;
pub mod snapping;
pub mod store;

pub use editor::ArtboardEditor;
pub use format::{
    FormatError, ParsedArtboard, RecordCache, artboard_knowledge_text, artboard_summary, board_bounds, empty_artboard, is_artboard,
    parse_artboard, serialize_artboard,
};
pub use js::{round as js_round, slice_units, trim as js_trim};

#[cfg(test)]
pub(crate) mod test_support {
    use crate::model::{Group, Image, Item, Kind, Note};

    /// `image(id, z, x, y, w, h)` of the TS tests: `[[Refs/<id>.png]]`, added 1.
    pub fn image(id: &str, z: &str, x: f64, y: f64, w: f64, h: f64) -> Item {
        let mut item =
            Item::new(id, z, Kind::Image(Image { src: format!("[[Refs/{id}.png]]"), w, h, crop: None, gray: false, pixel: false }));
        item.x = x;
        item.y = y;
        item.added = 1.;
        item
    }
    pub fn note(id: &str, z: &str, text: &str) -> Item {
        let mut item = Item::new(id, z, Kind::Note(Note { text: text.into(), w: 120., h: 50., fixed: false, compact: false, color: None }));
        item.added = 1.;
        item
    }
    pub fn group(id: &str, z: &str) -> Item {
        let mut item = Item::new(id, z, Kind::Group(Group::default()));
        item.added = 1.;
        item
    }
}
