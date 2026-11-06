//! applet_artboard: modules split out of the app crate (native/README.md → Crates).

pub mod artboard;
pub mod library;

use gpui_kit::App;

/// The applets showing notes in place of the editor (`crate::note_applet`):
/// their views, record formats and new artboards; the Artboard's keys in
/// the keymap ([`register_keys`]); and board embeds in notes, on the
/// drawing previews' threads.
pub fn init(cx: &mut App) {
    note_applet::register("artboard", artboard::ArtboardView::new, cx);
    note_applet::register("library", library::LibraryView::new, cx);
    note_applet::register_record_format("artboard", &::artboard::merge::ArtboardFormat);
    note_applet::register_record_format("library", &::library::merge::LibraryFormat);
    note_applet::register_template("artboard", ::artboard::empty_artboard);
    register_keys();
    drawing::previews::set_other(artboard::preview::render);
}

/// The Artboard's PureRef actions with a key, listed in the keymap
/// (`app_core::keymap::display`).
pub fn register_keys() {
    use app_core::keymap::display;
    display::add("artboard", display::board(::artboard::actions::ACTIONS.iter().map(|a| (a.id, a.label, a.keys))));
}

#[allow(unused_imports)]
use app_core::app_clipboard;
#[allow(unused_imports)]
use app_core::appearance;
#[allow(unused_imports)]
use app_core::attachments;
#[allow(unused_imports)]
use app_core::audio;
#[allow(unused_imports)]
use app_core::board_commands;
#[allow(unused_imports)]
use applet_drawing::drawing;
#[allow(unused_imports)]
use app_core::host;
#[allow(unused_imports)]
use app_core::icons;
#[allow(unused_imports)]
use app_core::images;
#[allow(unused_imports)]
use app_core::index;
#[allow(unused_imports)]
use app_core::library_drag;
#[allow(unused_imports)]
use app_core::motion;
#[allow(unused_imports)]
use app_core::note_applet;
#[allow(unused_imports)]
use note_editor::note_pane;
#[allow(unused_imports)]
use app_core::vaults;
#[allow(unused_imports)]
use app_core::vim_layer;
#[allow(unused_imports)]
use app_core::vim_mode;
