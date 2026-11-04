//! applet_artboard: modules split out of the app crate (native/README.md → Crates).

pub mod artboard;
pub mod library;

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
