//! applet_browser: modules split out of the app crate (native/README.md → Crates).

pub mod ad_block;
pub mod browser_engine;
pub mod browser_pane;
pub mod browsing;
pub mod dark_mode;
pub mod dark_mode_popover;
pub mod dark_reader;
pub mod engine_notolibra;
pub mod osr;
pub mod save_page;
pub mod site_styles;
pub mod ubo_resources;
pub mod web_view;

#[allow(unused_imports)]
use app_core::app_clipboard;
#[allow(unused_imports)]
use app_core::app_store;
#[allow(unused_imports)]
use app_core::appearance;
#[allow(unused_imports)]
use app_core::attachments;
#[allow(unused_imports)]
use app_core::audio;
#[allow(unused_imports)]
use app_core::crash_log;
#[allow(unused_imports)]
use app_core::file_actions;
#[allow(unused_imports)]
use app_core::hints;
#[allow(unused_imports)]
use app_core::host;
#[allow(unused_imports)]
use app_core::icons;
#[allow(unused_imports)]
use app_core::index;
#[allow(unused_imports)]
use app_core::keymap;
#[allow(unused_imports)]
use app_core::kind_notes;
#[allow(unused_imports)]
use app_core::page_layers;
#[allow(unused_imports)]
use app_core::settings_rows;
#[allow(unused_imports)]
use app_core::tool_panes;
#[allow(unused_imports)]
use app_core::vim_layer;
#[allow(unused_imports)]
use app_core::vim_mode;
#[allow(unused_imports)]
use app_core::web_views;
#[allow(unused_imports)]
use applet_files::explorer;
#[allow(unused_imports)]
use applet_pdf::pdf;
