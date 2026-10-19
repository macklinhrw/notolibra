//! The interface palette: the current theme's roles (`crate::appearance`,
//! from `src/styles.css` and `src/settings/themes.css`) applied to the
//! gpui-component roles the shell, menus, dialogs and inputs use.

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Hsla};
use note_model::palette::Var;

/// Selects gpui-component's dark mode (every theme is dark, `color-scheme:
/// dark`) and applies the current colours; once, at startup. (Changing the
/// mode also probes the installed fonts, which takes a while.)
pub fn init(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    apply(cx);
}

/// Sets gpui-component's colours from the current appearance; called by
/// [`init`] and on every theme change.
pub fn apply(cx: &mut App) {
    // A copy, since gpui-component's theme is borrowed mutably below.
    let k = crate::appearance::colors(cx).clone();
    let theme = Theme::global_mut(cx);
    let c = &mut theme.colors;
    c.background = k[Var::Window];
    c.foreground = k[Var::Text];
    c.border = k[Var::Border];
    // `input { border: 1px solid var(--border) }`.
    c.input = k[Var::Border];
    c.muted = k[Var::Hover];
    c.muted_foreground = k[Var::Muted];
    c.popover = k[Var::Pane];
    c.popover_foreground = k[Var::Text];
    // Hovered menu rows (`button:hover`).
    c.accent = k[Var::Hover];
    c.accent_foreground = k[Var::HoverText];
    // `button.primary`.
    c.primary = k.button_background();
    c.primary_hover = k.button_hover();
    c.primary_active = k.button_hover();
    c.primary_foreground = k[Var::AccentInk];
    c.secondary = k[Var::Pane];
    c.secondary_hover = k[Var::Hover];
    c.secondary_active = k[Var::Hover];
    c.secondary_foreground = k[Var::Text];
    // `:focus-visible { outline: 2px solid var(--accent) }`, `input { caret-color: var(--accent) }`.
    c.ring = k[Var::Accent];
    c.caret = k[Var::Accent];
    c.selection = k[Var::Selection];
    c.link = k[Var::InterfaceLink];
    c.link_hover = k[Var::LinkHover];
    c.link_active = k[Var::LinkHover];
    c.list = k[Var::Pane];
    c.list_hover = k[Var::ListHover];
    c.list_active = k[Var::AccentSoft];
    c.list_active_border = k[Var::Accent];
    c.sidebar = k[Var::Sidebar];
    c.sidebar_foreground = k[Var::Text];
    c.sidebar_border = k[Var::Border];
    c.sidebar_accent = k[Var::ListHover];
    c.sidebar_accent_foreground = k[Var::ListHoverText];
    c.tab_bar = k[Var::Sidebar];
    c.tab = k[Var::Sidebar];
    c.tab_active = k[Var::TabActiveSurface];
    c.tab_foreground = k[Var::Muted];
    c.tab_active_foreground = k[Var::TabActiveText];
    c.title_bar = k[Var::Window];
    c.title_bar_border = k[Var::Border];
    c.scrollbar = Hsla::transparent_black();
    // `* { scrollbar-color: var(--scrollbar) transparent }`.
    c.scrollbar_thumb = k[Var::Scrollbar];
    c.danger = k[Var::Danger];
    c.warning = k[Var::Warning];
    c.success = k[Var::Green];
    c.info = k[Var::Accent];
}
