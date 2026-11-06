//! applet_chat: modules split out of the app crate (native/README.md → Crates).

/// Search by meaning (moved from `app_core`, so it needn't depend on the
/// embedding crates; the app's search, lens and Settings use it too).
pub mod embeddings;
pub mod chat;
pub mod learn;

#[allow(unused_imports)]
use app_core::agent_tools;
#[allow(unused_imports)]
use app_core::app_clipboard;
#[allow(unused_imports)]
use app_core::appearance;
#[allow(unused_imports)]
use applet_code::code;
#[allow(unused_imports)]
use note_editor::editor;
#[allow(unused_imports)]
use app_core::file_actions;
#[allow(unused_imports)]
use app_core::host;
#[allow(unused_imports)]
use app_core::index;
#[allow(unused_imports)]
use app_core::keymap;
#[allow(unused_imports)]
use app_core::kind_notes;
#[allow(unused_imports)]
use note_editor::message_markdown;
#[allow(unused_imports)]
use applet_organize::organize;
#[allow(unused_imports)]
use applet_pdf::pdf;
#[allow(unused_imports)]
use app_core::reading;
#[allow(unused_imports)]
use app_core::text_files;
#[allow(unused_imports)]
use app_core::text_models;
#[allow(unused_imports)]
use app_core::vaults;
#[allow(unused_imports)]
use app_core::vim_layer;
use app_core::hints;
#[allow(unused_imports)]
use app_core::web_views;
