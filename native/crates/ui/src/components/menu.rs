//! Menus: dropdown menus on a trigger and context menus on right-click.
//!
//! These are gpui-component's `PopupMenu` (keyboard navigation, submenus,
//! check marks, shortcuts), coloured by the theme through `app_theme` and
//! patched to the app's metrics (native/vendor/README.md). App code reaches
//! them only through this module, so they can be replaced in one place.
//!
//! ```ignore
//! Button::new("more").icon("ellipsis").quiet().dropdown_menu(|menu, _, _| {
//!     menu.item(MenuItem::new("Rename").icon(ui::menu::icon("pencil")).on_click(..)).separator()
//! })
//! div().id("row").context_menu(|menu, _, _| menu.item(MenuItem::new("Delete")))
//! ```

pub use gpui_kit::component::menu::{ContextMenuExt as ContextMenu, DropdownMenu, PopupMenu as Menu, PopupMenuItem as MenuItem};
// The names gpui-component gives them, for code written against them.
pub use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
/// A popover opened from a trigger (a `ui::Button`), drawn on the window's
/// popover layer; the caller owns `open` and the content view.
pub use gpui_kit::component::popover::Popover;

/// The Lucide icon `name` for a menu row.
pub fn icon(name: &str) -> gpui_kit::component::Icon {
    gpui_kit::component::Icon::empty().path(format!("icons/{name}.svg"))
}
