//! The native live-preview Markdown editor. See `docs/native-editor.md`.

pub mod block_chooser;
pub mod blocks;
pub mod cell_editor;
pub mod embed_ui;
pub mod collapse_till;
pub mod completion;
pub mod diagram;
pub mod layout;
pub mod math_completion;
pub mod math_preview;
pub mod math;
pub mod media;
pub mod model;
mod paste_image;
pub mod platform;
pub mod reading;
pub mod popup_place;
pub mod reminder_menu;
pub mod search_panel;
pub mod slash_menu;
pub mod source_highlight;
pub mod theme;
pub mod view;

pub use view::{EditorEvent, NoteEditor, ViewMode, refresh_counts};

pub fn init(cx: &mut gpui_kit::App) {
    theme::load_fonts(cx);
    view::init(cx);
}
