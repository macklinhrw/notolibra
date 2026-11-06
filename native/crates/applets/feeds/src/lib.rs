//! applet_feeds: modules split out of the app crate (native/README.md → Crates).

pub mod feeds;

#[allow(unused_imports)]
use app_core::appearance;
#[allow(unused_imports)]
use app_core::audio;
#[allow(unused_imports)]
use app_core::clock;
#[allow(unused_imports)]
use note_editor::editor;
#[allow(unused_imports)]
use app_core::icons;
#[allow(unused_imports)]
use app_core::index;
#[allow(unused_imports)]
use app_core::kind_notes;
#[allow(unused_imports)]
use applet_organize::task_notes;
#[allow(unused_imports)]
use app_core::vaults;
