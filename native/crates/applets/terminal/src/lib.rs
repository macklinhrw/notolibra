//! applet_terminal: modules split out of the app crate (native/README.md → Crates).

pub mod terminal;

#[allow(unused_imports)]
use app_core::app_clipboard;
#[allow(unused_imports)]
use app_core::app_theme;
#[allow(unused_imports)]
use app_core::appearance;
#[allow(unused_imports)]
use applet_code::code;
#[allow(unused_imports)]
use app_core::host;
#[allow(unused_imports)]
use app_core::vaults;
#[allow(unused_imports)]
use app_core::vim_layer;
#[allow(unused_imports)]
use app_core::vim_mode;
