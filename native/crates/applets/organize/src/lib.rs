//! applet_organize: modules split out of the app crate (native/README.md → Crates).

pub mod organize;
/// The applets' notes as `organize::actions::Notes` (moved from
/// `note_editor`, so the editor needn't depend on `organize`).
pub mod task_notes;

#[allow(unused_imports)]
use app_core::agent_tools;
#[allow(unused_imports)]
use app_core::appearance;
#[allow(unused_imports)]
use app_core::audio;
#[allow(unused_imports)]
use app_core::host;
#[allow(unused_imports)]
use note_editor::note_pane;
#[allow(unused_imports)]
use app_core::index;
#[allow(unused_imports)]
use app_core::month_page;
#[allow(unused_imports)]
use app_core::settings_rows;
#[allow(unused_imports)]
use app_core::vaults;
