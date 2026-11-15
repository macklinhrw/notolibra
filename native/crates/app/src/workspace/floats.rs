//! Floating panes, and the header's drawer (October 25, 2026; Macklin:
//! "a floating pane system, similar to how something like hyprland might do
//! it").
//!
//! - **The drawer.** A group header's control next to Pane actions is a
//!   dropdown (Macklin, October 27, 2026: "I want this to simply be a
//!   dropdown, no active button"): a click opens a short column of icon
//!   buttons, Maximize pane (Restore panes when maximized), Float tab, Float
//!   pane, Minimize pane, Show or hide pane (the right pane toggle, an eye;
//!   a right-click lists its targets in the drawer), and Dock first on a
//!   floating pane. Each runs its
//!   action; none is highlighted and the control itself runs nothing.
//!   Settings → Pane drawer chooses and orders the buttons (the ribbon's
//!   builder, [`CATALOG`]), app-wide in the profile; Dock, and Restore panes
//!   on a maximized pane, are always there.
//! - **Floating.** Float tab takes the shown tab out into a floating pane of
//!   its own; Float pane takes the whole group, its space going as closing
//!   it would. A floating pane is drawn above the tiled ones on a surface of
//!   its own (`pane_layers`), so tiled pages beneath it stay live. Its
//!   header moves it, its edges and corners resize it, a press raises it,
//!   and its tabs drag in and out as any group's do. It keeps its place
//!   across restarts.
//! - **Docking.** A floating pane's control is Dock (a pin): back where it
//!   was, remembered by its neighbours rather than its position, so it
//!   survives the layout changing (`pane_layout::floating`); else where a
//!   new tab would open, in the group last active. ⌃⌘V floats the active
//!   tab, or docks the active floating pane (Hyprland's `togglefloating` is
//!   Super+V).
//! - **Minimizing** (Macklin: "the ability to minimize tabs -- then add a
//!   ribbon button that lets use see a list of minimized tabs, and clicking
//!   will unminimize the pane/tab"). A minimized tab or pane leaves sight,
//!   remembered as a floating one is (`pane_layout::floating::minimize`);
//!   the ribbon's Minimized tabs lists them, and restoring one puts a tab
//!   back beside its neighbours, a pane back in its place, a floating pane
//!   floating where it was, else where a new tab opens.

use super::render::{self, HEADER_HEIGHT};
use super::ribbon::builder::{Catalog, CatalogItem, Text};
use super::{PaneContent, PaneWorkspace, ToggleFloat, pane_layers, uuid};
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::ribbon::RibbonEntry;
use pane_layout::floating;
use pane_layout::geometry::{self, Bounds as LayoutBounds};
use pane_layout::layout::Group;
use std::collections::HashSet;
use ui::StyledExt as _;
use ui::{Button, Tip};

/// A minimized group as the ribbon's Minimized tabs panel lists it.
#[derive(Clone, Debug)]
pub struct MinimizedEntry {
    pub id: String,
    /// Its shown tab's title, kind and favicon.
    pub title: String,
    pub kind: String,
    pub favicon: Option<std::sync::Arc<Image>>,
    /// A web tab's site, else the vault file it shows.
    pub site: Option<String>,
    /// The chat whose tab it is (an agent's page), by its title.
    pub agent: Option<String>,
    pub tabs: usize,
}

/// What the drawer offers a tiled group, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawerAction {
    Maximize,
    FloatTab,
    FloatPane,
    MinimizePane,
    /// The right pane toggle (it was the window's top-right button until
    /// October 27, 2026): shows or hides its pane or column.
    TogglePane,
    /// Search tabs: the palette in tabs mode (⇧⌘K), from the pane
    /// (Macklin, October 29, 2026).
    SearchTabs,
}

const SETTING: &str = "pane-drawer";

impl DrawerAction {
    pub const ALL: [DrawerAction; 6] = [
        DrawerAction::Maximize,
        DrawerAction::FloatTab,
        DrawerAction::FloatPane,
        DrawerAction::MinimizePane,
        DrawerAction::TogglePane,
        DrawerAction::SearchTabs,
    ];
    const IDS: [&'static str; 6] = ["maximize", "float-tab", "float-pane", "minimize-pane", "toggle-pane", "search-tabs"];

    fn from_key(key: &str) -> Option<DrawerAction> {
        DrawerAction::ALL.into_iter().find(|a| a.key() == key)
    }

    fn key(self) -> &'static str {
        match self {
            DrawerAction::Maximize => "maximize",
            DrawerAction::FloatTab => "float-tab",
            DrawerAction::FloatPane => "float-pane",
            DrawerAction::MinimizePane => "minimize-pane",
            DrawerAction::TogglePane => "toggle-pane",
            DrawerAction::SearchTabs => "search-tabs",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            DrawerAction::Maximize => "maximize-2",
            DrawerAction::FloatTab => "picture-in-picture-2",
            DrawerAction::FloatPane => "app-window",
            DrawerAction::MinimizePane => "panel-bottom-close",
            DrawerAction::TogglePane => "eye",
            DrawerAction::SearchTabs => "layers",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DrawerAction::Maximize => "Maximize pane",
            DrawerAction::FloatTab => "Float tab",
            DrawerAction::FloatPane => "Float pane",
            DrawerAction::MinimizePane => "Minimize pane",
            DrawerAction::TogglePane => "Show or hide pane",
            DrawerAction::SearchTabs => "Search tabs",
        }
    }

    /// The registry id whose key the tooltip shows (`crate::keymap`).
    fn shortcut(self) -> Option<&'static str> {
        match self {
            DrawerAction::Maximize => Some("pane::ToggleMaximize"),
            DrawerAction::FloatTab => Some("pane::ToggleFloat"),
            DrawerAction::FloatPane => Some("pane::FloatPane"),
            DrawerAction::SearchTabs => Some("palette::OpenTabs"),
            DrawerAction::MinimizePane | DrawerAction::TogglePane => None,
        }
    }
}

/// The drawer's saved buttons, in order (`pane-drawer`: `maximize:1,…`),
/// held once read.
struct DrawerSetting(Vec<RibbonEntry>);

impl Global for DrawerSetting {}

/// The default drawer: every button, in [`DrawerAction::ALL`]'s order.
fn default_drawer() -> Vec<RibbonEntry> {
    DrawerAction::IDS.iter().map(|id| RibbonEntry::new(id, true)).collect()
}

/// `text` read: known buttons in its order, then the missing ones, shown.
fn parse_drawer(text: &str) -> Vec<RibbonEntry> {
    let mut out: Vec<RibbonEntry> = Vec::new();
    for part in text.split(',') {
        let (id, visible) = part.split_once(':').unwrap_or((part, "1"));
        if DrawerAction::from_key(id.trim()).is_some() && !out.iter().any(|e| e.id == id.trim()) {
            out.push(RibbonEntry::new(id.trim(), visible.trim() != "0"));
        }
    }
    for id in DrawerAction::IDS {
        if !out.iter().any(|e| e.id == id) {
            out.push(RibbonEntry::new(id, true));
        }
    }
    out
}

fn format_drawer(layout: &[RibbonEntry]) -> String {
    layout.iter().map(|e| format!("{}:{}", e.id, if e.visible { 1 } else { 0 })).collect::<Vec<_>>().join(",")
}

/// The drawer's buttons, in order, with whether each is shown.
pub fn drawer_layout(cx: &App) -> Vec<RibbonEntry> {
    match cx.try_global::<DrawerSetting>() {
        Some(setting) => setting.0.clone(),
        None => crate::browsing::store().setting(SETTING).ok().flatten().map_or_else(default_drawer, |text| parse_drawer(&text)),
    }
}

/// Reads the saved drawer once, so headers don't read the store each frame.
pub(super) fn load_drawer(cx: &mut App) {
    if !cx.has_global::<DrawerSetting>() {
        let layout = drawer_layout(cx);
        cx.set_global(DrawerSetting(layout));
    }
}

fn save_drawer(next: &[RibbonEntry], cx: &mut App) -> Result<(), String> {
    crate::browsing::store().set_setting(SETTING, &format_drawer(next)).map_err(|e| e.to_string())?;
    cx.set_global(DrawerSetting(next.to_vec()));
    cx.refresh_windows();
    Ok(())
}

/// Settings → Pane drawer's search: the buttons' labels, with the page's words.
fn matching_drawer(layout: &[RibbonEntry], query: &str) -> Vec<RibbonEntry> {
    let query = query.trim().to_lowercase();
    layout
        .iter()
        .filter(|e| {
            let Some(action) = DrawerAction::from_key(&e.id) else { return false };
            let text = format!("{} pane drawer buttons header maximize float minimize", action.label()).to_lowercase();
            query.split_whitespace().all(|term| text.contains(term))
        })
        .cloned()
        .collect()
}

/// Settings → Pane drawer, in the ribbon's builder.
pub static CATALOG: Catalog = Catalog {
    key: "drawer",
    ids: &DrawerAction::IDS,
    item: |id| DrawerAction::from_key(id).map(|a| CatalogItem { icon: a.icon(), label: a.label(), native: true }),
    load: drawer_layout,
    save: save_drawer,
    default: default_drawer,
    matching: matching_drawer,
    bar_height: 160.,
    text: Text {
        bar: "Drawer",
        collection: "Available buttons",
        help: "Drag buttons into the drawer to add them. Rearrange them there, or drag them back to the collection to remove them. A floating pane's drawer starts with Dock, and a maximized pane's always has Restore panes.",
        drop_here: "Drop buttons here to add them",
        all_in_bar: "All buttons are in the drawer. Drag one here to remove it.",
        select: "Select a button to see its name and add or remove it.",
        add: "Add to drawer",
        remove: "Remove from drawer",
        keyboard: "Keyboard: click an icon, then the arrow keys or Tab move between icons, Alt + arrow keys reorder drawer buttons, Delete adds or removes.",
        reset: "Reset drawer",
        reset_help: "Restore the original order and buttons.",
    },
};

impl PaneWorkspace {
    /// A drawer button pressed: `None` is Dock.
    fn drawer_pressed(&mut self, group: &str, action: Option<DrawerAction>, window: &mut Window, cx: &mut Context<Self>) {
        self.drawer_open = None;
        cx.notify();
        match action {
            None => self.dock(group, window, cx),
            Some(action) => self.run_drawer_action(group, action, window, cx),
        }
    }

    pub(super) fn run_drawer_action(&mut self, group: &str, action: DrawerAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            DrawerAction::Maximize => self.toggle_maximize(group, window, cx),
            DrawerAction::FloatTab => {
                if let Some(pane) = self.layout.group(group).and_then(|g| g.active_view.clone()) {
                    self.float_tab(&pane, window, cx);
                }
            }
            DrawerAction::FloatPane => self.float_pane(group, window, cx),
            DrawerAction::TogglePane => self.toggle_pane(super::toggles::Slot::Right, window, cx),
            DrawerAction::SearchTabs => self.open_palette(crate::tools::palette::Mode::Tabs, window, cx),
            // With one tab, minimizing it takes the pane too.
            DrawerAction::MinimizePane => {
                if let Some(g) = self.layout.group(group)
                    && let Some(pane) = g.active_view.clone()
                {
                    let whole = g.views.len() > 1;
                    self.minimize(&pane, whole, window, cx);
                }
            }
        }
    }

    /// Where a group is drawn now, in the workspace's points.
    pub(super) fn drawn_rect(&self, group: &str) -> LayoutBounds {
        if self.is_maximized(group) {
            return self.area();
        }
        if let Some(floating) = self.layout.floating(group) {
            return floating.bounds;
        }
        geometry::group_bounds(&self.layout).get(group).copied().filter(|r| r.width > 0. && r.height > 0.).unwrap_or_else(|| self.area())
    }

    /// Takes one tab out into a floating pane of its own; a tab alone in its
    /// group floats the group.
    pub fn float_tab(&mut self, pane: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.layout.group_of(pane).cloned() else { return };
        if group.views.len() < 2 {
            if !self.layout.is_floating(&group.id) {
                self.float_pane(&group.id, window, cx);
            }
            return;
        }
        let from = self.drawn_rect(&group.id);
        let (width, height) = (self.layout.grid.width, self.layout.grid.height);
        let bounds = match self.float_memory.get(pane) {
            Some(bounds) => floating::clamp_bounds(*bounds, width, height),
            None => floating::initial_bounds(from, 0.65, width, height),
        };
        let id = uuid();
        let Some(next) = floating::float_tab(&self.layout, pane, &id, bounds) else {
            self.show_status("No more panes can float. Dock one first.", cx);
            return;
        };
        if self.is_maximized(&group.id) {
            self.maximized = None;
        }
        if let Some(pane) = self.layout.panels.get_mut(pane) {
            pane.keep();
        }
        // It lifts off its group.
        self.motion.appear_from(&id, render::to_pixels(from));
        self.apply_geometry(next, window, cx);
        self.activate(pane, true, window, cx);
    }

    /// Floats a whole tiled group.
    pub fn float_pane(&mut self, group: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout.is_floating(group) || self.layout.group(group).is_none() {
            return;
        }
        let from = self.drawn_rect(group);
        let (width, height) = (self.layout.grid.width, self.layout.grid.height);
        let bounds = match self.float_memory.get(group) {
            Some(bounds) => floating::clamp_bounds(*bounds, width, height),
            None => floating::initial_bounds(from, 0.8, width, height),
        };
        let origin = self.split_origins.get(group).cloned();
        let Some(next) = floating::float_group(&self.layout, group, bounds, origin.as_deref()) else {
            self.show_status("No more panes can float. Dock one first.", cx);
            return;
        };
        if self.is_maximized(group) {
            self.maximized = None;
        }
        self.apply_geometry(next, window, cx);
        if let Some(active) = self.layout.group(group).and_then(|g| g.active_view.clone()) {
            self.activate(&active, true, window, cx);
        }
    }

    /// Docks a floating pane: back where it was, else where a new tab
    /// opens (the group last active).
    pub fn dock(&mut self, group: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(float) = self.layout.floating(group).cloned() else { return };
        // Floating it again puts it back here.
        let key = match &float.anchor {
            Some(anchor) if anchor.tab && float.group.views.len() == 1 => float.group.views[0].clone(),
            _ => group.to_owned(),
        };
        self.float_memory.insert(key, float.bounds);
        if self.is_maximized(group) {
            self.maximized = None;
        }
        let Some(docked) = self.dock_plan(&self.layout, group) else {
            self.show_status("This pane can't dock: there is no room for it. Make room and try again.", cx);
            return;
        };
        // Its tabs join a hidden group: that group shows.
        if docked.group != group {
            self.show_group(&docked.group, cx);
        }
        let active = float.group.active_view.clone();
        self.apply_geometry(docked.layout, window, cx);
        if let Some(active) = active {
            self.activate(&active, true, window, cx);
        }
    }

    /// Where docking the floating group `group` of `layout` puts it: back
    /// where it was, else where a new tab opens (the tiled group last active).
    fn dock_plan(&self, layout: &pane_layout::Layout, group: &str) -> Option<floating::Docked> {
        floating::plan_dock_back(layout, group).or_else(|| {
            let tiled: Vec<String> = layout.tiled_groups().iter().map(|g| g.id.clone()).collect();
            let visible: HashSet<String> = layout.visible_groups().iter().map(|g| g.id.clone()).collect();
            let target = self
                .last_tiled_group
                .clone()
                .filter(|g| tiled.contains(g) && visible.contains(g))
                .or_else(|| tiled.iter().find(|g| visible.contains(*g)).cloned())
                .or_else(|| tiled.first().cloned());
            floating::dock_into(layout, group, target.as_deref())
        })
    }

    /// Minimizes a tab out of sight (`whole`: its whole pane). The ribbon's
    /// Minimized tabs lists it; restoring puts it back where it was.
    pub fn minimize(&mut self, pane: &str, whole: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.layout.group_of(pane).map(|g| g.id.clone()) else { return };
        let Some(next) = floating::minimize(&self.layout, pane, whole, &uuid()) else { return };
        if self.is_maximized(&group) {
            self.maximized = None;
        }
        if let Some(pane) = self.layout.panels.get_mut(pane) {
            pane.keep();
        }
        self.apply_geometry(next, window, cx);
        if !self.spaces.hidden
            && let Some(active) = self.active_pane()
        {
            self.focus_pane(&active, window, cx);
        }
    }

    /// The minimized groups, oldest first: id, the shown tab's title and
    /// kind, and how many tabs.
    pub fn minimized_list(&self) -> Vec<(String, String, String, usize)> {
        self.layout
            .minimized
            .iter()
            .filter_map(|m| {
                let shown = m.group.active_view.clone().or_else(|| m.group.views.first().cloned())?;
                let kind = self.pane(&shown).map(|p| p.kind.clone()).unwrap_or_default();
                Some((m.group.id.clone(), self.title(&shown).title.to_string(), kind, m.group.views.len()))
            })
            .collect()
    }

    /// The minimized groups for the ribbon's Minimized tabs panel, oldest
    /// first.
    pub fn minimized_entries(&self, cx: &App) -> Vec<MinimizedEntry> {
        let vault = crate::appearance::vault(cx).map(|v| v.to_owned());
        self.layout
            .minimized
            .iter()
            .filter_map(|m| {
                let shown = m.group.active_view.clone().or_else(|| m.group.views.first().cloned())?;
                let pane = self.pane(&shown)?;
                let title = self.title(&shown);
                let chat = pane.state.get(crate::app_tools::tab_control::OWNER_KEY).and_then(serde_json::Value::as_str);
                let address = match self.contents.get(&shown) {
                    Some(PaneContent::Browser(browser)) => {
                        Some(browser.read(cx).page.lock().unwrap().url.clone()).filter(|u| !u.is_empty())
                    }
                    _ => None,
                }
                .or_else(|| (pane.kind == "browser").then(|| pane.resource.clone()).flatten());
                Some(MinimizedEntry {
                    id: m.group.id.clone(),
                    title: title.title.to_string(),
                    kind: pane.kind.clone(),
                    favicon: title.favicon.clone(),
                    site: address
                        .map(|a| crate::app_tools::tab_control::site(&a))
                        .or_else(|| (pane.kind != "browser").then(|| pane.resource.clone()).flatten()),
                    agent: chat.map(|chat| crate::app_tools::tab_control::chat_title(vault.as_deref(), chat, cx)),
                    tabs: m.group.views.len(),
                })
            })
            .collect()
    }

    /// The minimized group tab `pane` is in, if it is minimized.
    pub fn minimized_group_of(&self, pane: &str) -> Option<String> {
        self.layout.minimized.iter().find(|m| m.group.views.iter().any(|v| v == pane)).map(|m| m.group.id.clone())
    }

    /// Closes every tab of the minimized group `id` (Minimized tabs' ×), as
    /// closing them in a pane would: unsaved edits still ask.
    pub fn close_minimized(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(views) = self.layout.minimized.iter().find(|m| m.group.id == id).map(|m| m.group.views.clone()) else { return };
        for view in views {
            self.close(&view, window, cx);
        }
    }

    /// Restores a minimized group: floating where it floated, else back
    /// where it was, else where a new tab opens.
    pub fn restore_minimized(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(active) = self.restore_minimized_quietly(id, window, cx) {
            self.activate(&active, true, window, cx);
        }
    }

    /// [`Self::restore_minimized`] leaving the active group and the keyboard
    /// where they are (`hand_over_tab` on an agent's minimized page); the
    /// restored group's shown tab.
    pub(super) fn restore_minimized_quietly(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let before = self.layout.active_group.clone();
        let (width, height) = (self.layout.grid.width, self.layout.grid.height);
        let fallback = floating::initial_bounds(self.area(), 0.6, width, height);
        let Some((mut next, floats)) = floating::unminimize(&self.layout, id, fallback) else { return None };
        // Brought back into sight, an agent's page is kept like any tab.
        if let Some(group) = self.layout.minimized.iter().find(|m| m.group.id == id) {
            for view in &group.group.views {
                if let Some(pane) = next.panels.get_mut(view) {
                    pane.state.remove(super::lifecycle::BEHIND_KEY);
                }
            }
        }
        let active = next.floating(id).and_then(|f| f.group.active_view.clone());
        if floats {
            self.apply_geometry(next, window, cx);
        } else {
            match self.dock_plan(&next, id) {
                Some(docked) => {
                    if docked.group != id {
                        self.show_group(&docked.group, cx);
                    }
                    self.apply_geometry(docked.layout, window, cx);
                }
                // No room anywhere: it floats.
                None => self.apply_geometry(next, window, cx),
            }
        }
        if self.layout.active_group != before {
            self.layout.active_group = before;
            cx.notify();
        }
        active
    }

    /// Restores every minimized group, oldest first.
    pub fn restore_all_minimized(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.layout.minimized.iter().map(|m| m.group.id.clone()).collect();
        for id in ids {
            self.restore_minimized(&id, window, cx);
        }
    }

    /// ⌃⌘V: floats the active tab, or docks the active floating pane.
    pub fn toggle_float(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.active_group() else { return };
        if self.layout.is_floating(&group) {
            self.dock(&group, window, cx);
        } else if let Some(pane) = self.active_pane() {
            self.float_tab(&pane, window, cx);
        }
    }

    pub(super) fn on_toggle_float(&mut self, _: &ToggleFloat, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_float(window, cx);
    }

    /// Whether `group` is out of sight behind a maximized pane, so showing
    /// it ends the maximize. A floating pane never is: it draws above the
    /// maximized one (Macklin, October 25, 2026: clicking a floated tab while
    /// another pane is maximized "should stay maximized").
    pub(super) fn hidden_by_maximize(&self, group: &str) -> bool {
        self.maximized.as_ref().is_some_and(|m| m != group) && !self.layout.is_floating(group)
    }

    /// Raises a floating pane above the others (a press in it, activating
    /// it). Whether it moved.
    pub(super) fn raise_float(&mut self, group: &str) -> bool {
        floating::raise(&mut self.layout, group)
    }

    /// Each floating pane's rectangle, bottom to top: the whole workspace
    /// for a maximized one.
    pub(super) fn float_targets(&self) -> Vec<(String, Bounds<Pixels>)> {
        self.layout
            .floating
            .iter()
            .map(|f| (f.group.id.clone(), render::snapped(render::to_pixels(self.float_rect(&f.group.id).unwrap_or(f.bounds)))))
            .collect()
    }

    /// Where a floating pane is: its rectangle, or the workspace while
    /// maximized.
    pub(super) fn float_rect(&self, group: &str) -> Option<LayoutBounds> {
        let floating = self.layout.floating(group)?;
        Some(if self.is_maximized(group) { self.area() } else { floating.bounds })
    }

    /// Keeps floating panes inside the workspace after it changes size.
    pub(super) fn clamp_floats(&mut self) {
        let (width, height) = (self.layout.grid.width, self.layout.grid.height);
        for float in &mut self.layout.floating {
            float.bounds = floating::clamp_bounds(float.bounds, width, height);
        }
    }

    /// The floating panes, each on its surface, and the stack ordered to
    /// match. Nothing floats while `hidden` (Zen mode, Edit layout).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_floats(
        &mut self,
        hidden: bool,
        look: &crate::look::Look,
        plan: &mut pane_layers::Plan,
        pal: ui::Colors,
        drawn_browsers: &mut HashSet<String>,
        live_tabs: &mut HashSet<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut elements = Vec::new();
        if hidden {
            return elements;
        }
        let origin = self.drag.origin();
        for (id, target) in self.float_targets() {
            let Some(group) = self.layout.group(&id).cloned() else { continue };
            let rect = render::snapped(self.motion.group(&id).unwrap_or(target));
            let opacity = self.opacity_of(&id, look);
            let in_window = Bounds::new(rect.origin + origin, rect.size);
            // A translucent floating pane blurs what is under it.
            if self.blur_of(&id, look) && opacity < 0.999 {
                let corner = if self.is_maximized(&id) { 0. } else { f32::from(ui::radius::LG) };
                plan.layers.push(pane_layers::Layer::Blur { key: format!("blur-{id}"), rect: Some(in_window), corner, holes: Vec::new() });
            }
            plan.layers.push(pane_layers::Layer::Surface { key: id.clone(), opacity });
            let surface = self.pane_layers.surface(&id, window);
            let element = self.render_floating(&group, rect, target, surface, pal, drawn_browsers, live_tabs, window, cx);
            elements.push(pane_layers::on_surface(surface, element).into_any_element());
            if let Some(page) = group.active_view.as_ref().and_then(|v| self.page_entity(v)) {
                plan.pages.push((page, id.clone(), true));
            }
            let reach = px(GRAB);
            let bands = Bounds::new(
                point(in_window.origin.x - reach, in_window.origin.y - reach),
                size(rect.size.width + reach * 2., rect.size.height + reach * 2.),
            );
            plan.floats.push((id, bands));
        }
        elements
    }

    /// The `BrowserPane` entity of a pane showing a page.
    pub(super) fn page_entity(&self, pane: &str) -> Option<EntityId> {
        match self.contents.get(pane) {
            Some(PaneContent::Browser(browser)) => Some(browser.entity_id()),
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_floating(
        &mut self,
        group: &Group,
        rect: Bounds<Pixels>,
        target: Bounds<Pixels>,
        surface: Option<CompositionSurfaceId>,
        pal: ui::Colors,
        drawn_browsers: &mut HashSet<String>,
        live_tabs: &mut HashSet<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Moving is drawn as it goes; a lift or a dock glides, its page
        // frozen meanwhile.
        let covered = rect != target;
        let inner = size(rect.size.width - px(2.), (rect.size.height - px(2.)).max(px(0.)));
        // The window's buttons share the top-left corner.
        let insets = (if f32::from(target.origin.y) < 0.5 && f32::from(target.origin.x) < 0.5 { render::CONTROLS_INSET } else { 0. }, 0.);
        let header = self.render_header(group, rect, f32::from(inner.width), insets, pal, live_tabs, window, cx);
        let content_size = size(inner.width, (inner.height - px(HEADER_HEIGHT)).max(px(0.)));
        let content = self.render_content(group, content_size, covered, pal, drawn_browsers, cx);
        let active = group.active_view.clone();
        let id = group.id.clone();
        // About as large as the workspace (maximized, growing to it, or
        // lifting off a maximized pane), its shadow would only darken its own
        // corners under the area's clip.
        let area = self.area();
        let fills_area = f32::from(rect.size.width) >= area.width as f32 - 24. && f32::from(rect.size.height) >= area.height as f32 - 24.;
        // Maximized, it is the workspace: square, and neither moves nor resizes.
        let maximized = self.is_maximized(&group.id);
        // One element owns the surface: fill, edge, corners and shadow
        // (docs/design-system.md, Corners and shadows); a dark shadow, no glow.
        let frame = div()
            .absolute()
            .left(px(GRAB))
            .top(px(GRAB))
            .w(rect.size.width)
            .h(rect.size.height)
            .bg(pal.document)
            .border_1()
            .border_color(pal.border)
            .when(!maximized, |this| this.rounded(ui::radius::LG))
            .overflow_hidden()
            .when(!fills_area, |this| this.shadow(ui::Elevation::Lg.shadows()))
            .child(div().size_full().flex().flex_col().child(header).child(content));
        // Edges and corners resize: bands straddling the frame's edge, so
        // the outer half stays clear of a page in the pane.
        let edge = |name: &str, left: bool, right: bool, top: bool, bottom: bool| {
            let mut band = div().id(SharedString::from(format!("float-{name}-{id}"))).absolute();
            let (w, h) = (f32::from(rect.size.width) + 2. * GRAB, f32::from(rect.size.height) + 2. * GRAB);
            let corner = 2. * GRAB + 6.;
            band = match (left, right, top, bottom) {
                (true, false, false, false) => {
                    band.left_0().top(px(corner)).w(px(2. * GRAB)).h(px((h - 2. * corner).max(0.))).cursor_ew_resize()
                }
                (false, true, false, false) => {
                    band.right_0().top(px(corner)).w(px(2. * GRAB)).h(px((h - 2. * corner).max(0.))).cursor_ew_resize()
                }
                (false, false, true, false) => {
                    band.top_0().left(px(corner)).h(px(2. * GRAB)).w(px((w - 2. * corner).max(0.))).cursor_ns_resize()
                }
                (false, false, false, true) => {
                    band.bottom_0().left(px(corner)).h(px(2. * GRAB)).w(px((w - 2. * corner).max(0.))).cursor_ns_resize()
                }
                _ => {
                    let band = band.w(px(corner)).h(px(corner));
                    let band = if left { band.left_0() } else { band.right_0() };
                    let band = if top { band.top_0() } else { band.bottom_0() };
                    if left == top { band.cursor_nwse_resize() } else { band.cursor_nesw_resize() }
                }
            };
            let group = id.clone();
            band.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.float_edge_pressed(&group, (left, right, top, bottom), event, window, cx);
                }),
            )
        };
        div()
            .id(SharedString::from(format!("float-{}", group.id)))
            .absolute()
            .left(rect.origin.x - px(GRAB))
            .top(rect.origin.y - px(GRAB))
            .w(rect.size.width + px(2. * GRAB))
            .h(rect.size.height + px(2. * GRAB))
            // Nothing beneath takes the pointer or the wheel.
            .occlude()
            // A press anywhere in it makes it active, and raises it. Heard
            // window-wide and checked against the floating stack: a hitbox
            // listener misses presses its content keeps from hovering it.
            .child({
                let workspace = cx.entity().downgrade();
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let (workspace, active) = (workspace.clone(), active.clone());
                        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                            if phase != DispatchPhase::Capture
                                || !bounds.contains(&event.position)
                                || !pane_layers::topmost_at(surface, event.position)
                            {
                                return;
                            }
                            if let Some(active) = &active {
                                let _ = workspace.update(cx, |this, cx| this.activate(active, false, window, cx));
                            }
                        });
                    },
                )
                .absolute()
                .size_full()
            })
            .child(frame)
            .when(!maximized, |this| {
                this.child(edge("left", true, false, false, false))
                    .child(edge("right", false, true, false, false))
                    .child(edge("top", false, false, true, false))
                    .child(edge("bottom", false, false, false, true))
                    .child(edge("top-left", true, false, true, false))
                    .child(edge("top-right", false, true, true, false))
                    .child(edge("bottom-left", true, false, false, true))
                    .child(edge("bottom-right", false, true, false, true))
            })
            .into_any_element()
    }

    /// The drawer's rows for `group`: Dock first on a floating one, then the
    /// buttons Settings → Pane drawer shows (Restore panes always, maximized).
    pub(super) fn drawer_choices(&self, group: &Group, cx: &App) -> Vec<(SharedString, &'static str, Tip, Option<DrawerAction>)> {
        let maximized = self.is_maximized(&group.id);
        let floating = self.layout.is_floating(&group.id);
        let mut choices: Vec<(SharedString, &'static str, Tip, Option<DrawerAction>)> = Vec::new();
        if floating {
            choices.push(("dock".into(), "pin", crate::keymap::tip(Tip::new("Dock"), "pane::ToggleFloat", cx), None));
        }
        let chosen: Vec<DrawerAction> =
            drawer_layout(cx).iter().filter(|e| e.visible).filter_map(|e| DrawerAction::from_key(&e.id)).collect();
        // A maximized pane always offers Restore panes, first when hidden.
        let restore_hidden = maximized && !chosen.contains(&DrawerAction::Maximize);
        for action in restore_hidden.then_some(DrawerAction::Maximize).into_iter().chain(chosen) {
            // A floating pane is already floating as a whole, and Float tab
            // needs another tab to leave behind.
            if floating && (action == DrawerAction::FloatPane || action == DrawerAction::FloatTab && group.views.len() < 2) {
                continue;
            }
            if action == DrawerAction::TogglePane {
                // Its target's name, as the toggle's tooltip had it.
                let (label, shown) = self.toggle_label(super::toggles::Slot::Right);
                let tip = Tip::new(label).detail("Right-click to choose the pane or column");
                choices.push((action.key().into(), if shown { "eye" } else { "eye-off" }, tip, Some(action)));
                continue;
            }
            let (icon, label) = if action == DrawerAction::Maximize && maximized {
                ("minimize-2", "Restore panes")
            } else {
                (action.icon(), action.label())
            };
            let tip = action.shortcut().map_or_else(|| Tip::new(label), |id| crate::keymap::tip(Tip::new(label), id, cx));
            choices.push((action.key().into(), icon, tip, Some(action)));
        }
        choices
    }

    /// The header's control beside Pane actions: a dropdown of the drawer's
    /// actions (Dock first on a floating group, Restore panes in place of
    /// Maximize pane on a maximized one).
    pub(super) fn render_drawer_button(&mut self, group: &Group, cx: &mut Context<Self>) -> AnyElement {
        let id = group.id.clone();
        let button = Button::new(SharedString::from(format!("maximize-{id}")))
            .icon("panels-top-left")
            .quiet()
            .tooltip("Maximize, float or minimize");
        let open = self.drawer_open.as_deref() == Some(id.as_str());
        let choices = self.drawer_choices(group, cx);
        let targets =
            if open && self.drawer_choosing { super::menus::toggle_choices(self, super::toggles::Slot::Right) } else { Vec::new() };
        let drawer_id = id.clone();
        let workspace = cx.entity().downgrade();
        let popover = ui::menu::Popover::new(SharedString::from(format!("drawer-{id}")))
            .anchor(Anchor::TopRight)
            .open(open)
            .on_open_change(move |open, _, cx| {
                let id = drawer_id.clone();
                let _ = workspace.update(cx, |this, cx| {
                    let now = open.then_some(id);
                    if this.drawer_open != now {
                        this.drawer_open = now;
                        this.drawer_choosing = false;
                        cx.notify();
                    }
                });
            })
            .p(px(4.))
            .trigger(button);
        let workspace = cx.entity().downgrade();
        popover
            .content(move |_, _, cx| {
                let mut column = div().flex().flex_col().gap(px(2.));
                // Choosing Show or hide pane's target, in place of the buttons.
                if !targets.is_empty() {
                    let c = *ui::colors(cx);
                    column = column.min_w(px(220.)).max_w(px(340.)).child(
                        div().px(px(8.)).py(px(4.)).text_style(ui::Type::Caption).text_color(c.muted_foreground).child("Show or hide pane"),
                    );
                    for (index, (target, label, checked)) in targets.iter().cloned().enumerate() {
                        let workspace = workspace.clone();
                        column = column.child(
                            div()
                                .on_mouse_down(MouseButton::Left, move |_: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    let _ = workspace.update(cx, |this, cx| {
                                        this.drawer_choosing = false;
                                        this.set_toggle_target(super::toggles::Slot::Right, target.clone(), cx);
                                    });
                                })
                                .child(
                                    ui::ListItem::new(SharedString::from(format!("drawer-target-{index}")), label)
                                        .when(checked, |item| item.trailing(ui::Icon::new("check"))),
                                ),
                        );
                    }
                    return column;
                }
                if choices.is_empty() {
                    let c = *ui::colors(cx);
                    column = column.child(
                        div()
                            .p(px(6.))
                            .w(px(160.))
                            .text_style(ui::Type::Small)
                            .text_color(c.muted_foreground)
                            .child("No buttons. Choose them in Settings → Pane drawer."),
                    );
                }
                for (key, icon, tip, action) in choices.iter().cloned() {
                    let (workspace, id) = (workspace.clone(), id.clone());
                    let targets = workspace.clone();
                    let button = Button::new(SharedString::from(format!("drawer-{key}-{id}")))
                        .icon(icon)
                        .quiet()
                        .tooltip_with(tip)
                        // On the press: a click could be lost to the
                        // drawer redrawing between press and release
                        // (Macklin, October 25, 2026).
                        .on_mouse_down(MouseButton::Left, move |_: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            let _ = workspace.update(cx, |this, cx| this.drawer_pressed(&id, action, window, cx));
                        });
                    // Show or hide pane: a right-click lists its targets here
                    // (a context menu closed with the drawer before its click).
                    let button = button.when(action == Some(DrawerAction::TogglePane), |b| {
                        b.on_mouse_down(MouseButton::Right, move |_: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let _ = targets.update(cx, |this, cx| {
                                this.drawer_choosing = true;
                                cx.notify();
                            });
                        })
                    });
                    column = column.child(button);
                }
                column
            })
            .into_any_element()
    }
}

/// How far a floating pane's resize bands reach either side of its edge.
pub(super) const GRAB: f32 = 4.;

#[cfg(test)]
mod tests {
    use super::{default_drawer, format_drawer, parse_drawer};

    #[test]
    fn the_drawer_setting_round_trips_and_completes() {
        let layout = parse_drawer("float-pane:1,maximize:0,minimize-tab:1,float-pane:0");
        let ids: Vec<(&str, bool)> = layout.iter().map(|e| (e.id.as_str(), e.visible)).collect();
        // Unknown and repeated ids go; missing ones are added, shown.
        assert_eq!(
            ids,
            [
                ("float-pane", true),
                ("maximize", false),
                ("float-tab", true),
                ("minimize-pane", true),
                ("toggle-pane", true),
                ("search-tabs", true)
            ]
        );
        assert_eq!(parse_drawer(&format_drawer(&layout)), layout);
        assert_eq!(parse_drawer(""), default_drawer());
    }
}
