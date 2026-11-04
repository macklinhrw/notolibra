//! note_editor: modules split out of the app crate (native/README.md → Crates).

pub mod editor;
pub mod block_picker;
pub mod mentions;
pub mod properties;
pub mod note_suggest;
pub mod message_markdown;
pub mod markdown_blocks;
pub mod task_notes;
pub mod chips;
pub mod message_perf;
pub mod note_pane;

#[allow(unused_imports)]
use app_core::app_clipboard;
#[allow(unused_imports)]
use app_core::app_theme;
#[allow(unused_imports)]
use app_core::appearance;
#[allow(unused_imports)]
use app_core::applet_notes;
#[allow(unused_imports)]
use app_core::attachments;
#[allow(unused_imports)]
use app_core::audio;
#[allow(unused_imports)]
use app_core::block_index;
#[allow(unused_imports)]
use app_core::clock;
#[allow(unused_imports)]
use app_core::drawing_previews;
#[allow(unused_imports)]
use app_core::file_actions;
#[allow(unused_imports)]
use app_core::host;
#[allow(unused_imports)]
use app_core::icons;
#[allow(unused_imports)]
use app_core::index;
#[allow(unused_imports)]
use app_core::keymap;
#[allow(unused_imports)]
use app_core::library_drag;
#[allow(unused_imports)]
use app_core::month_page;
#[allow(unused_imports)]
use app_core::note_applet;
#[allow(unused_imports)]
use app_core::pasted_marks;
#[allow(unused_imports)]
use app_core::popup_place;
#[allow(unused_imports)]
use app_core::reference_index;
#[allow(unused_imports)]
use app_core::text_files;
#[allow(unused_imports)]
use app_core::text_models;
#[allow(unused_imports)]
use app_core::vaults;
#[allow(unused_imports)]
use app_core::vim_app;
#[allow(unused_imports)]
use app_core::vim_layer;
#[allow(unused_imports)]
use app_core::vim_mode;
