//! Edit layout (docs/product-design.md: "Layout editing mode" 0.2.91,
//! "Layout undo history" 0.2.106 and the placement model 0.2.182;
//! `LayoutEditor.tsx`, `layout-editor.css`, `layout-history.ts`). The
//! ribbon's Edit layout button lays a dim glass layer over the panes, which
//! stay drawn beneath it (pages frozen at their last frame) but can't be
//! reached; each visible pane gets an outline and a card in its middle
//! with its title, tab count and first tabs (design A of the October 21,
//! 2026 mockups; Macklin: "instead of replacing with blue blocks, make it a
//! slightly transparent overlay and making behind panes non-interactive and
//! having visuals for moving these panes"). The tiles are a layer over the
//! one layout, never a second model. The top row becomes its title bar,
//! with Undo, Redo, the hidden panes' Show buttons and Done at the right
//! (as mockup C had them); the keys show along the bottom.
//! While a pane moves, its place turns dashed, a chip follows the pointer
//! and the planned rectangle fills in with a label.
//!
//! - **Pointer:** drag a tile to move its pane, or a tab chip to move that
//!   tab, through the placement model dragging in the workspace uses
//!   (`pane_layout::placement`), hit-tested on the tiles as drawn: a
//!   tile's sides place beside it, its middle swaps panes or adds a tab, a
//!   tab list adds tabs, the area's edges span the full height or width.
//!   The planned rectangle shows before the drop (for a swap, with a dashed
//!   outline where the other pane goes); a drop on nothing, or on itself,
//!   changes nothing. A tile's 12px edge bands resize the panes sharing
//!   that edge, live, as a divider does.
//! - **Keys:** every key goes to the editor while it is open, as
//!   `App.tsx`'s shortcuts stand down. Tab and ⇧Tab move between tiles and
//!   their tabs (a click focuses one too). ⇧ arrows swap the focused pane
//!   with its neighbour, ⌃ arrows move it, ⌥ arrows resize it by 32px.
//!   Space or Return picks it up; then on another tile an arrow places it
//!   beside, Return swaps (a picked tab: adds it there) and ⇧Return adds
//!   its tabs. ⌘Z undoes a change, ⇧⌘Z redoes it. Escape drops what is
//!   picked, then leaves.
//! - **History:** each finished change (a move, a swap, a resize, a pane
//!   shown) is one entry, up to 50 for the session; a cancelled gesture or
//!   a change to nothing records none, and a new change clears redo.
//!   Restoring puts back geometry, durable sizes, visibility and the pane
//!   toggles' targets around the live views, and refuses once tabs have
//!   opened or closed since. Leaving drops the history.
//! - **Leaving** (the button again, Done or Escape) keeps the arrangement,
//!   saved with each change; the mode itself is never saved. Entering
//!   restores a maximized pane first; hidden panes stay hidden, each with a
//!   Show button in the bar. Meanwhile the ribbon's other buttons and the
//!   floating Pomodoro timer stand down.

use super::PaneWorkspace;
use super::render::{CONTROLS_INSET, HEADER_HEIGHT, titlebar_press};
use super::toggles::ToggleTargets;
use gpui_kit::{prelude::FluentBuilder as _, *};
use pane_layout::DockPlan;
use pane_layout::geometry::{self, Bounds as LayoutBounds, Edge};
use pane_layout::layout::Layout;
use pane_layout::placement::{self, Drag, Placement};
use pane_layout::sizing::{project_sizing, reconcile_sizing};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use ui::StyledExt as _;

/// Changes kept for one editing session.
const HISTORY: usize = 50;
/// Moving this far (points) turns a press into a drag.
const THRESHOLD: f32 = 5.;
/// Tiles leave the window-control row clear, and sit 6px inside their pane.
const TOP: f64 = 40.;
const INSET: f64 = 6.;
/// `.layout-resize-*`: the edge bands.
const EDGE_BAND: f32 = 12.;
/// Keyboard resizing's step.
const STEP: f64 = 32.;
const GUIDE: &str = "Drag a pane or tab: sides place beside, the middle swaps panes or adds a tab, a tab list adds tabs, window edges span the full height or width. Shift+arrows swap; Ctrl+arrows move.";

/// A tile lists this many of its tabs until "+N" shows the rest.
const CHIPS: usize = 3;

/// The arrangement only (`LayoutSnapshot`): what the panes show stays live.
#[derive(Clone)]
struct Snapshot {
    layout: Layout,
    intent: Layout,
    toggles: ToggleTargets,
}

impl Snapshot {
    /// The active group aside, the same arrangement.
    fn same_arrangement(&self, other: &Snapshot) -> bool {
        self.layout.grid == other.layout.grid && self.intent.grid == other.intent.grid && self.toggles == other.toggles
    }
}

/// `LayoutHistory`.
#[derive(Default)]
struct History {
    past: Vec<Snapshot>,
    future: Vec<Snapshot>,
}

impl History {
    fn record(&mut self, before: Snapshot, after: &Snapshot) {
        if before.same_arrangement(after) {
            return;
        }
        self.past.push(before);
        if self.past.len() > HISTORY {
            self.past.remove(0);
        }
        self.future.clear();
    }
}

struct Target {
    placement: Placement,
    plan: DockPlan,
    label: SharedString,
}

struct Resize {
    edge: Edge,
    /// The layout at the press, which every move is planned from.
    layout: Layout,
    before: Snapshot,
}

struct Gesture {
    source: Drag,
    start: Point<Pixels>,
    /// The pointer now (window points), for the chip that follows it.
    at: Point<Pixels>,
    moved: bool,
    resize: Option<Resize>,
}

/// The editor's state, kept by the workspace while it is open.
pub struct LayoutEditor {
    picked: Option<Drag>,
    target: Option<Target>,
    message: SharedString,
    gesture: Option<Gesture>,
    history: History,
    /// The tile handle or tab chip with keyboard focus, and whether keys
    /// put it there (the focus ring shows only then).
    focused: Option<Drag>,
    keyboard: bool,
    /// Where each tile's tab list and each tab chip were painted (window
    /// points), for hit-testing and checks.
    lists: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    chips: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// Tiles listing all their tabs ("+N").
    expanded: HashSet<String>,
}

impl LayoutEditor {
    fn new() -> Self {
        LayoutEditor {
            picked: None,
            target: None,
            message: GUIDE.into(),
            gesture: None,
            history: History::default(),
            focused: None,
            keyboard: false,
            lists: Rc::default(),
            chips: Rc::default(),
            expanded: HashSet::new(),
        }
    }
}

/// Whether a window's workspace is editing its layout (for the floating
/// Pomodoro timer, which stands down meanwhile).
pub use crate::host::LayoutEditing;

pub fn editing(cx: &App) -> bool {
    cx.try_global::<LayoutEditing>().is_some_and(|g| g.0)
}

/// One tile: a visible pane, as drawn (in the panes' area).
struct Tile {
    id: String,
    title: String,
    /// The shown tab's kind, for its icon.
    kind: String,
    tabs: Vec<(String, SharedString)>,
    rect: LayoutBounds,
}

/// A pane's rectangle as its tile: clear of the window-control row, 6px in.
fn inset(rect: LayoutBounds) -> LayoutBounds {
    let top = rect.y.max(TOP);
    LayoutBounds::new(rect.x + INSET, top + INSET, (rect.width - 2. * INSET).max(0.), (rect.y + rect.height - top - 2. * INSET).max(0.))
}

fn px64(value: f64) -> Pixels {
    px(value as f32)
}

fn vim_arrow(key: &str) -> Option<Edge> {
    match key {
        "h" => Some(Edge::Left),
        "l" => Some(Edge::Right),
        "k" => Some(Edge::Top),
        "j" => Some(Edge::Bottom),
        _ => None,
    }
}

fn arrow(key: &str) -> Option<Edge> {
    match key {
        "left" => Some(Edge::Left),
        "right" => Some(Edge::Right),
        "up" => Some(Edge::Top),
        "down" => Some(Edge::Bottom),
        _ => None,
    }
}

impl PaneWorkspace {
    pub fn editing_layout(&self) -> bool {
        self.layout_editor.is_some()
    }

    /// The ribbon's Edit layout button.
    pub fn toggle_layout_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout_editor.is_some() {
            self.finish_layout_editor(window, cx);
        } else {
            self.start_layout_editor(window, cx);
        }
    }

    pub fn start_layout_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout_editor.is_some() || self.zen_mode() {
            return;
        }
        log::info!("workspace: edit layout");
        if self.drag.active() {
            self.cancel_drag(window, cx);
        }
        // Entering exposes the arrangement: no maximized pane.
        self.maximized = None;
        self.layout_editor = Some(LayoutEditor::new());
        // Pages hide while their panes are tiles (one placed while covered
        // isn't among those last drawn).
        for id in std::mem::take(&mut self.shown_browsers).into_iter().chain(self.contents.keys().cloned().collect::<Vec<_>>()) {
            if let Some(super::PaneContent::Browser(browser)) = self.contents.get(&id) {
                browser.update(cx, |browser, _| browser.hide_page());
            }
        }
        window.focus(&self.focus_handle, cx);
        self.layout_editing_changed(true, window, cx);
    }

    /// Done: the arrangement stays (it was saved with each change).
    pub fn finish_layout_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.layout_editor.take() else { return };
        log::info!("workspace: edit layout done");
        if let Some(Gesture { resize: Some(resize), moved: true, .. }) = editor.gesture {
            self.render_geometry(resize.layout);
        }
        self.persist();
        self.layout_editing_changed(false, window, cx);
        if let Some(active) = self.active_pane() {
            self.focus_pane(&active, window, cx);
        }
    }

    fn layout_editing_changed(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        cx.set_global(LayoutEditing(on));
        if let Some(widget) = crate::organize::widget::widget(window, cx) {
            widget.update(cx, |_, cx| cx.notify());
        }
        self.motion.snap_next();
        cx.notify();
    }

    // The arrangement and its history.

    /// `captureArrangement`.
    fn capture_arrangement(&mut self) -> Snapshot {
        let layout = self.layout.clone();
        let intent = self.sync_sizing(&layout);
        Snapshot { layout, intent, toggles: self.toggles.clone() }
    }

    /// `restoreArrangement`: refused once the set of tabs has changed.
    fn restore_arrangement(&mut self, snapshot: &Snapshot, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut views: Vec<String> = snapshot.layout.groups().iter().flat_map(|g| g.views.iter().cloned()).collect();
        views.sort();
        let current: Vec<String> = self.layout.panels.keys().cloned().collect();
        if views != current {
            return false;
        }
        let panels = self.layout.panels.clone();
        let mut intent = snapshot.intent.clone();
        intent.panels = panels.clone();
        intent.active_group = snapshot.layout.active_group.clone();
        self.intent = Some(intent.clone());
        self.toggles = snapshot.toggles.clone();
        let mut next = project_sizing(&intent, self.layout.grid.width, self.layout.grid.height);
        next.panels = panels;
        self.render_geometry(next);
        self.after_change(window, cx);
        true
    }

    /// Runs one change and records it (when it changed anything).
    fn editor_change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> bool,
    ) -> bool {
        let before = self.capture_arrangement();
        let done = action(self, window, cx);
        let after = self.capture_arrangement();
        if let Some(editor) = &mut self.layout_editor {
            editor.history.record(before, &after);
        }
        cx.notify();
        done
    }

    fn editor_restore(&mut self, undo: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.editor_cancel(cx);
        let Some(editor) = &self.layout_editor else { return };
        let snapshot = if undo { editor.history.past.last().cloned() } else { editor.history.future.last().cloned() };
        let current = self.capture_arrangement();
        let restored = snapshot.is_some_and(|snapshot| self.restore_arrangement(&snapshot, window, cx));
        let Some(editor) = &mut self.layout_editor else { return };
        if restored {
            let (from, to) = if undo {
                (&mut editor.history.past, &mut editor.history.future)
            } else {
                (&mut editor.history.future, &mut editor.history.past)
            };
            from.pop();
            to.push(current);
        }
        editor.message = match (restored, undo) {
            (true, true) => "Layout change undone.",
            (true, false) => "Layout change redone.",
            (false, _) => "No layout change to restore.",
        }
        .into();
        cx.notify();
    }

    fn editor_message(&mut self, message: impl Into<SharedString>) {
        if let Some(editor) = &mut self.layout_editor {
            editor.message = message.into();
        }
    }

    /// Drops what is picked up or under way; a resize goes back to its start.
    fn editor_cancel(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.layout_editor else { return };
        let restore = match editor.gesture.take() {
            Some(Gesture { resize: Some(resize), moved: true, .. }) => Some(resize.layout),
            _ => None,
        };
        editor.picked = None;
        editor.target = None;
        if let Some(layout) = restore {
            self.render_geometry(layout);
            self.motion.snap_next();
        }
        cx.notify();
    }

    // Changes.

    /// `move`: a placement, through the one entry point drags use.
    fn editor_place(&mut self, source: Drag, placement: Placement, window: &mut Window, cx: &mut Context<Self>) {
        let label = placement::placement_label(&placement, |group| self.group_title(group));
        let placed = self.maximized.is_none()
            && self.editor_change(window, cx, |ws, window, cx| {
                let Some(plan) = placement::plan_placement(&ws.layout, &source, &placement) else { return false };
                ws.commit_plan(plan, &source, &placement, None, window, cx);
                true
            });
        self.editor_message(if placed {
            format!("{label}. Layout updated.")
        } else {
            "That placement would leave a pane too small.".to_owned()
        });
        self.editor_cancel(cx);
    }

    /// ⇧ and ⌃ arrows: Hyprland's swap and move on the focused pane.
    fn editor_directional(&mut self, group: &str, side: Edge, swap: bool, window: &mut Window, cx: &mut Context<Self>) {
        let done = self.editor_change(window, cx, |ws, window, cx| {
            if swap {
                if !ws.can_swap_pane(group, side) {
                    return false;
                }
                ws.swap_pane(group, side, window, cx);
            } else {
                if !ws.can_move_pane(group, side) {
                    return false;
                }
                ws.move_pane(group, side, window, cx);
            }
            true
        });
        let (way, place) = match side {
            Edge::Top => ("up", "top"),
            Edge::Bottom => ("down", "bottom"),
            Edge::Left => ("left", "left"),
            Edge::Right => ("right", "right"),
        };
        let message = if done {
            format!("{} {} {way}.", if swap { "Swapped" } else { "Moved" }, self.group_title(group))
        } else {
            format!("Nothing to {} on the {place}.", if swap { "swap with" } else { "move past" })
        };
        self.editor_message(message);
        window.focus(&self.focus_handle, cx);
    }

    /// A tile's "+N": all its tabs, or the first few again.
    pub fn editor_toggle_tabs(&mut self, group: &str, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.layout_editor
            && !editor.expanded.remove(group)
        {
            editor.expanded.insert(group.to_owned());
        }
        cx.notify();
    }

    /// A hidden pane's Show button.
    pub fn editor_show(&mut self, group: &str, window: &mut Window, cx: &mut Context<Self>) {
        let group = group.to_owned();
        self.editor_change(window, cx, move |ws, window, cx| ws.set_panes_visible(&[group], true, window, cx));
        window.focus(&self.focus_handle, cx);
    }

    // The tiles.

    fn editor_tiles(&self) -> Vec<Tile> {
        let visible: HashSet<String> = self.layout.visible_groups().iter().map(|g| g.id.clone()).collect();
        geometry::group_rects(&self.layout)
            .into_iter()
            .filter(|(id, rect)| visible.contains(id) && rect.width > 0. && rect.height > 0.)
            .filter_map(|(id, rect)| {
                let group = self.layout.group(&id)?;
                let title = if group.active_view.is_some() { self.group_title(&id) } else { "Empty pane".to_owned() };
                let tabs = group.views.iter().map(|v| (v.clone(), self.title(v).title)).collect();
                let kind = group.active_view.as_ref().and_then(|v| self.layout.panels.get(v)).map(|p| p.kind.clone()).unwrap_or_default();
                Some(Tile { title, kind, tabs, rect: inset(rect), id })
            })
            .collect()
    }

    /// `destinationAt`: the placement under the pointer, planned.
    fn editor_destination(&self, position: Point<Pixels>, source: &Drag) -> Option<Target> {
        let editor = self.layout_editor.as_ref()?;
        let tiles = self.editor_tiles();
        if tiles.is_empty() {
            return None;
        }
        let listed = editor
            .lists
            .borrow()
            .iter()
            .find(|(id, bounds)| bounds.contains(&position) && tiles.iter().any(|t| &t.id == *id))
            .map(|(id, _)| id.clone());
        let placement = match listed {
            Some(listed) => (listed != source.group).then_some(Placement::Combine { group: listed, index: None })?,
            None => {
                let origin = self.drag.origin();
                let (x, y) = (f64::from(f32::from(position.x - origin.x)), f64::from(f32::from(position.y - origin.y)));
                let rects: Vec<(String, LayoutBounds)> = tiles.iter().map(|t| (t.id.clone(), t.rect)).collect();
                let (left, top, right, bottom) =
                    rects.iter().fold((f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY), |(l, t, r, b), (_, rect)| {
                        (l.min(rect.x), t.min(rect.y), r.max(rect.x + rect.width), b.max(rect.y + rect.height))
                    });
                let area = LayoutBounds::new(left, top, right - left, bottom - top);
                placement::placement_at(&rects, area, x, y, source)?
            }
        };
        let plan = placement::plan_placement(&self.layout, source, &placement)?;
        let label = placement::placement_label(&placement, |group| self.group_title(group)).into();
        Some(Target { placement, plan, label })
    }

    // The pointer.

    fn editor_press(&mut self, source: Drag, edge: Option<Edge>, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if self.layout.group(&source.group).is_none() {
            return;
        }
        let resize = edge.map(|edge| Resize { edge, layout: self.layout.clone(), before: self.capture_arrangement() });
        let Some(editor) = &mut self.layout_editor else { return };
        editor.gesture = Some(Gesture { source: source.clone(), start: event.position, at: event.position, moved: false, resize });
        editor.picked = Some(source.clone());
        editor.target = None;
        editor.focused = Some(source);
        editor.keyboard = false;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn editor_pointer_moved(&mut self, position: Point<Pixels>, pressed: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !pressed {
            // The release never arrived (another app took the pointer).
            self.editor_released(position, window, cx);
            return;
        }
        let Some(gesture) = self.layout_editor.as_mut().and_then(|e| e.gesture.as_mut()) else { return };
        gesture.at = position;
        if !gesture.moved && (position - gesture.start).magnitude() < f64::from(THRESHOLD) {
            return;
        }
        gesture.moved = true;
        let (source, start) = (gesture.source.clone(), gesture.start);
        if let Some(resize) = &gesture.resize {
            let (edge, layout) = (resize.edge, resize.layout.clone());
            let delta = if edge.horizontal() { position.x - start.x } else { position.y - start.y };
            if let Some(next) = self.plan_resize(&layout, &source.group, edge, f64::from(f32::from(delta))) {
                self.render_geometry(next);
                self.motion.snap_next();
            }
        } else {
            let target = self.editor_destination(position, &source);
            if let Some(editor) = &mut self.layout_editor {
                editor.target = target;
            }
        }
        cx.notify();
    }

    fn editor_released(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(gesture) = self.layout_editor.as_mut().and_then(|e| e.gesture.take()) else { return };
        match (gesture.moved, gesture.resize) {
            (true, None) => match self.editor_destination(position, &gesture.source) {
                Some(target) => self.editor_place(gesture.source, target.placement, window, cx),
                None => self.editor_cancel(cx),
            },
            (true, Some(resize)) => {
                // The finished drag becomes the durable sizes.
                self.intent = Some(reconcile_sizing(&self.aligned_intent(&resize.layout), &resize.layout, &self.layout));
                self.measured = Some(self.layout.clone());
                self.after_change(window, cx);
                let after = self.capture_arrangement();
                if let Some(editor) = &mut self.layout_editor {
                    editor.history.record(resize.before, &after);
                    editor.message = "Pane resized. Drag any shared edge to resize again.".into();
                }
                self.editor_cancel(cx);
            }
            (false, _) => self.editor_cancel(cx),
        }
        window.focus(&self.focus_handle, cx);
    }

    // Keys.

    /// Every key while the editor is open (the workspace's interceptor).
    pub(super) fn editor_key(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.layout_editor else { return };
        let m = keystroke.modifiers;
        let key = keystroke.key.as_str();
        if key == "escape" {
            if editor.gesture.is_some() || editor.picked.is_some() {
                self.editor_cancel(cx);
            } else {
                self.finish_layout_editor(window, cx);
            }
            return;
        }
        if key == "z" && (m.platform || m.control) && !m.alt {
            self.editor_restore(!m.shift, window, cx);
            return;
        }
        if editor.gesture.is_some() {
            return;
        }
        if key == "tab" && !m.platform && !m.control && !m.alt {
            self.editor_focus_step(if m.shift { -1 } else { 1 }, cx);
            return;
        }
        let Some(focused) = editor.focused.clone() else { return };
        let picked = editor.picked.clone();
        // In Vim mode h j k l are arrows here too (docs/research/keymaps.md §5.2).
        let side = arrow(key).or_else(|| if crate::vim_mode::enabled(cx) { vim_arrow(key) } else { None });
        if let Some(side) = side {
            if (m.shift || m.control) && !m.alt && !m.platform {
                self.editor_directional(&focused.group, side, m.shift, window, cx);
                return;
            }
            if m.alt && !m.platform && !m.control {
                let amount = if matches!(side, Edge::Right | Edge::Bottom) { STEP } else { -STEP };
                let group = focused.group.clone();
                self.editor_change(window, cx, |ws, window, cx| {
                    ws.resize_pane(&group, side.horizontal(), amount, window, cx);
                    true
                });
                window.focus(&self.focus_handle, cx);
                return;
            }
        }
        if m.platform || m.control || m.alt {
            return;
        }
        if let Some(picked) = picked
            && (side.is_some() || key == "enter")
        {
            if picked.group == focused.group && key == "enter" {
                return;
            }
            // Return swaps a picked pane (or adds a picked tab); ⇧Return adds a whole pane's tabs.
            let group = focused.group.clone();
            let placement = match side {
                Some(side) => Placement::Beside { group, side },
                None if picked.panel.is_some() || m.shift => Placement::Combine { group, index: None },
                None => Placement::Swap { group },
            };
            self.editor_place(picked, placement, window, cx);
            window.focus(&self.focus_handle, cx);
            return;
        }
        if key == "space" || key == "enter" {
            let what = if focused.panel.is_some() { "adds the tab to it" } else { "swaps the panes, Shift+Enter adds its tabs" };
            if let Some(editor) = &mut self.layout_editor {
                editor.picked = Some(focused);
                editor.message = format!("Tab to a destination. An arrow key places beside it; Enter {what}. Escape cancels.").into();
            }
            cx.notify();
        }
    }

    /// Tab order: each tile's handle, then its tabs.
    fn editor_focus_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let items: Vec<Drag> = self
            .editor_tiles()
            .into_iter()
            .flat_map(|tile| {
                let group = tile.id.clone();
                std::iter::once(Drag { group: group.clone(), panel: None })
                    .chain(tile.tabs.into_iter().map(move |(id, _)| Drag { group: group.clone(), panel: Some(id) }))
            })
            .collect();
        let Some(editor) = &mut self.layout_editor else { return };
        if items.is_empty() {
            return;
        }
        let len = items.len() as isize;
        let at = editor
            .focused
            .as_ref()
            .and_then(|f| items.iter().position(|i| i == f))
            .map_or(if delta > 0 { -1 } else { len }, |i| i as isize);
        editor.focused = Some(items[(at + delta).rem_euclid(len) as usize].clone());
        editor.keyboard = true;
        cx.notify();
    }

    /// Keeps the focused and picked items on their tabs' current groups.
    fn editor_follow(&mut self) {
        let follow = |item: &Option<Drag>, layout: &Layout| -> Option<Drag> {
            let item = item.as_ref()?;
            match &item.panel {
                Some(panel) => layout.group_of(panel).map(|g| Drag { group: g.id.clone(), panel: Some(panel.clone()) }),
                None => layout.group(&item.group).map(|_| item.clone()),
            }
        };
        let (focused, picked) = match &self.layout_editor {
            Some(editor) => (follow(&editor.focused, &self.layout), follow(&editor.picked, &self.layout)),
            None => return,
        };
        if let Some(editor) = &mut self.layout_editor {
            editor.focused = focused;
            editor.picked = picked;
        }
    }

    /// A window resize ends a gesture planned at the old size.
    pub(super) fn editor_resized(&mut self) {
        if let Some(editor) = &mut self.layout_editor {
            editor.gesture = None;
            editor.picked = None;
            editor.target = None;
        }
    }

    // Drawing.

    /// The editor's layer over the panes' area (the panes stay drawn under it).
    pub(super) fn render_layout_editor(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.editor_follow();
        let c = *ui::colors(cx);
        let (pane_bg, sidebar, border, text, muted, hover, accent) =
            (c.surface, c.surface_sunken, c.border, c.foreground, c.muted_foreground, c.hover, c.accent);
        let tiles = self.editor_tiles();
        let hidden: Vec<(String, String)> = self
            .layout
            .groups()
            .iter()
            .filter(|g| !self.is_group_visible(&g.id))
            .map(|g| (g.id.clone(), if g.active_view.is_some() { self.group_title(&g.id) } else { "Empty pane".to_owned() }))
            .collect();
        let origin = self.drag.origin();
        let Some(editor) = &self.layout_editor else { return div().into_any_element() };
        let picked = editor.picked.clone();
        let focused = editor.keyboard.then(|| editor.focused.clone()).flatten();
        let resizing =
            editor.gesture.as_ref().and_then(|g| g.resize.as_ref().filter(|_| g.moved).map(|r| (g.source.group.clone(), r.edge)));
        // What a moving drag carries, and where the pointer is.
        let carried = editor.gesture.as_ref().filter(|g| g.moved && g.resize.is_none()).map(|g| (g.source.clone(), g.at));
        let (lists, chips) = (editor.lists.clone(), editor.chips.clone());
        lists.borrow_mut().clear();
        chips.borrow_mut().clear();
        let faint = |color: Hsla, alpha: f32| Hsla { a: alpha, ..color };

        let mut layer = div()
            .id("layout-editor")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            // The panes beneath are seen, not reached.
            .occlude()
            .font_family(::ui::FONT)
            .text_color(text)
            .child(div().absolute().top_0().left_0().size_full().bg(hsla(0., 0., 0., 0.55)));

        for tile in &tiles {
            let rect = tile.rect;
            let moving = carried.as_ref().is_some_and(|(source, _)| source.group == tile.id && source.panel.is_none());
            let handle_pressed = picked.as_ref().is_some_and(|p| p.group == tile.id && p.panel.is_none());
            let handle_focused = focused.as_ref().is_some_and(|f| f.group == tile.id && f.panel.is_none());
            let count = if tile.tabs.len() == 1 { "1 tab".to_owned() } else { format!("{} tabs", tile.tabs.len()) };
            let group = tile.id.clone();
            let mut element = div()
                .id(SharedString::from(format!("layout-tile-{}", tile.id)))
                .absolute()
                .left(px64(rect.x))
                .top(px64(rect.y))
                .w(px64(rect.width))
                .h(px64(rect.height))
                .rounded(px(10.))
                .border_1()
                .cursor(CursorStyle::OpenHand)
                .when(moving, |t| t.border_dashed().border_color(faint(accent, 0.6)))
                .when(!moving, |t| {
                    t.border_color(faint(accent, if handle_pressed { 0.8 } else { 0.3 }))
                        .hover(move |s| s.border_color(faint(accent, 0.65)))
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        this.editor_press(Drag { group: group.clone(), panel: None }, None, event, window, cx)
                    }),
                );
            if moving {
                element = element.child(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_style(ui::Type::Small)
                        .text_color(muted)
                        .px(px(10.))
                        .child(
                            div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("Moving {}…", tile.title)),
                        ),
                );
            } else {
                // The card: the pane's handle, then its first tabs.
                let all = editor.expanded.contains(&tile.id)
                    || tile.tabs.iter().skip(CHIPS).any(|(pane, _)| {
                        [&focused, &picked].iter().any(|item| item.as_ref().is_some_and(|i| i.panel.as_deref() == Some(pane.as_str())))
                    });
                let shown = if all { tile.tabs.len() } else { tile.tabs.len().min(CHIPS) };
                let mut list = div()
                    .relative()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(5.))
                    .max_w_full()
                    .max_h(px64(rect.height * 0.45))
                    .overflow_hidden();
                {
                    let lists = lists.clone();
                    let id = tile.id.clone();
                    list = list.child(
                        canvas(
                            move |bounds, _, _| {
                                lists.borrow_mut().insert(id.clone(), bounds);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    );
                }
                for (pane, title) in tile.tabs.iter().take(shown) {
                    let pressed = picked.as_ref().is_some_and(|p| p.panel.as_deref() == Some(pane.as_str()));
                    let lifted = carried.as_ref().is_some_and(|(source, _)| source.panel.as_deref() == Some(pane.as_str()));
                    let chip_focused = focused.as_ref().is_some_and(|f| f.panel.as_deref() == Some(pane.as_str()));
                    let source = Drag { group: tile.id.clone(), panel: Some(pane.clone()) };
                    let chips = chips.clone();
                    let key = pane.clone();
                    list = list.child(
                        div()
                            .id(SharedString::from(format!("layout-tab-{pane}")))
                            .relative()
                            .max_w(px(150.))
                            .min_w_0()
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(ui::radius::MD)
                            .border_1()
                            .border_color(if chip_focused || pressed { accent } else { faint(text, 0.1) })
                            .bg(faint(text, 0.06))
                            .text_style(ui::Type::Caption)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .cursor(CursorStyle::OpenHand)
                            .when(lifted, |c| c.opacity(0.35))
                            .hover(move |s| s.bg(hover))
                            .child(title.clone())
                            .child(
                                canvas(
                                    move |bounds, _, _| {
                                        chips.borrow_mut().insert(key.clone(), bounds);
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full(),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                    this.editor_press(source.clone(), None, event, window, cx)
                                }),
                            ),
                    );
                }
                if tile.tabs.len() > CHIPS {
                    let id = tile.id.clone();
                    let label = if shown < tile.tabs.len() { format!("+{}", tile.tabs.len() - shown) } else { "Fewer".to_owned() };
                    list = list.child(
                        ui::Button::new(SharedString::from(format!("layout-more-{}", tile.id)))
                            .label(label)
                            .quiet()
                            .xsmall()
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.editor_toggle_tabs(&id, cx))),
                    );
                }
                let card = div()
                    .id(SharedString::from(format!("layout-handle-{}", tile.id)))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .max_w(px64((rect.width - 28.).clamp(0., 340.)))
                    .min_w_0()
                    .px(px(14.))
                    .py(px(12.))
                    .rounded(ui::radius::XL)
                    .bg(faint(pane_bg, 0.94))
                    .border_1()
                    .border_color(if handle_focused || handle_pressed { accent } else { border })
                    .shadow(ui::Elevation::Lg.shadows())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .max_w_full()
                            .min_w_0()
                            .child(ui::Icon::new("grip-vertical").size(ui::IconSize::Sm))
                            .child(ui::Icon::new(super::render::icon_name(&tile.kind)))
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_style(ui::Type::BodyStrong)
                                    .child(tile.title.clone()),
                            ),
                    )
                    .child(div().text_style(ui::Type::Caption).text_color(muted).child(format!("{count} · drag to move")))
                    .child(list);
                element = element.child(div().size_full().flex().items_center().justify_center().p(px(10.)).child(card));
            }
            // Full-length bands along the edges that can move.
            for edge in Edge::ALL {
                if geometry::resize_group_edge(&self.layout, &tile.id, edge, 0.).is_none() {
                    continue;
                }
                let active = resizing.as_ref().is_some_and(|(g, e)| g == &tile.id && *e == edge);
                let group = tile.id.clone();
                let band = div().id(SharedString::from(format!("layout-edge-{}-{edge:?}", tile.id))).absolute();
                let band = match edge {
                    Edge::Left => band.top(px(10.)).bottom(px(10.)).left_0().w(px(EDGE_BAND)).cursor(CursorStyle::ResizeLeftRight),
                    Edge::Right => band.top(px(10.)).bottom(px(10.)).right_0().w(px(EDGE_BAND)).cursor(CursorStyle::ResizeLeftRight),
                    Edge::Top => band.left(px(10.)).right(px(10.)).top_0().h(px(EDGE_BAND)).cursor(CursorStyle::ResizeUpDown),
                    Edge::Bottom => band.left(px(10.)).right(px(10.)).bottom_0().h(px(EDGE_BAND)).cursor(CursorStyle::ResizeUpDown),
                };
                let bar = |b: Div| match edge {
                    Edge::Left | Edge::Right => b.w(px(3.)).h_full(),
                    Edge::Top | Edge::Bottom => b.h(px(3.)).w_full(),
                };
                element = element.child(
                    band.flex()
                        .items_center()
                        .justify_center()
                        .group(SharedString::from(format!("layout-edge-{}-{edge:?}", tile.id)))
                        .child(
                            bar(div().rounded(px(2.)))
                                .when(active, |b| b.bg(accent))
                                .group_hover(SharedString::from(format!("layout-edge-{}-{edge:?}", tile.id)), move |s| s.bg(accent)),
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                this.editor_press(Drag { group: group.clone(), panel: None }, Some(edge), event, window, cx)
                            }),
                        ),
                );
            }
            layer = layer.child(element);
        }

        // The planned placement, drawn from the plan the drop commits.
        if let Some(target) = &editor.target {
            let rect = inset(target.plan.bounds);
            layer = layer.child(
                div()
                    .absolute()
                    .left(px64(rect.x))
                    .top(px64(rect.y))
                    .w(px64(rect.width))
                    .h(px64(rect.height))
                    .flex()
                    .justify_center()
                    .pt(px64((rect.height * 0.22).min(80.)))
                    .bg(faint(accent, 0.17))
                    .border_2()
                    .border_color(accent)
                    .rounded(px(10.))
                    .child(
                        ui::Badge::new(target.label.clone())
                            .tone(ui::Tone::Accent)
                            .solid()
                            .max_w(px64((rect.width - 24.).max(0.)))
                            .h(px(26.))
                            .px(px(12.))
                            .rounded_full()
                            .text_size(ui::Type::Small.size())
                            .font_weight(FontWeight::SEMIBOLD)
                            .overflow_hidden(),
                    ),
            );
            if let Some(displaced) = target.plan.displaced {
                let rect = inset(displaced);
                layer = layer.child(
                    div()
                        .absolute()
                        .left(px64(rect.x))
                        .top(px64(rect.y))
                        .w(px64(rect.width))
                        .h(px64(rect.height))
                        .border_2()
                        .border_dashed()
                        .border_color(accent)
                        .rounded(px(10.)),
                );
            }
        }

        // What is being moved follows the pointer.
        if let Some((source, at)) = &carried {
            let (title, kind) = match &source.panel {
                Some(pane) => {
                    (self.title(pane).title.to_string(), self.layout.panels.get(pane).map(|p| p.kind.clone()).unwrap_or_default())
                }
                None => tiles.iter().find(|t| t.id == source.group).map(|t| (t.title.clone(), t.kind.clone())).unwrap_or_default(),
            };
            let at = *at - origin;
            layer = layer.child(
                div()
                    .absolute()
                    .left(at.x + px(12.))
                    .top(at.y + px(10.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .max_w(px(260.))
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(10.))
                    .bg(pane_bg)
                    .border_1()
                    .border_color(accent)
                    .shadow(ui::Elevation::Lg.shadows())
                    .text_style(ui::Type::Small)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(ui::Icon::new("grip-vertical").size(ui::IconSize::Sm))
                    .child(ui::Icon::new(super::render::icon_name(&kind)))
                    .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(title)),
            );
        }

        // The top row becomes the editor's title bar (as mockup C has it;
        // Macklin, October 21, 2026: "I like the done button/etc being in the
        // top"): Edit layout at the left, then Undo, Redo, the hidden panes'
        // Show buttons and Done at the right. Its empty part moves the window.
        let (can_undo, can_redo) = (!editor.history.past.is_empty(), !editor.history.future.is_empty());
        let history_button = |id: &'static str, icon: &'static str, tip: ui::Tip, enabled: bool, undo: bool| {
            ui::Button::new(id)
                .icon(icon)
                .quiet()
                .small()
                .disabled(!enabled)
                .tooltip_with(tip)
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.editor_restore(undo, window, cx)))
        };
        let mut controls = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .child(history_button("layout-undo", "undo-2", ::ui::Tip::new("Undo layout change").shortcut("⌘Z"), can_undo, true))
            .child(history_button("layout-redo", "redo-2", ::ui::Tip::new("Redo layout change").shortcut("⇧⌘Z"), can_redo, false));
        for (group, title) in &hidden {
            let group = group.clone();
            controls = controls.child(
                ui::Button::new(SharedString::from(format!("layout-show-{group}")))
                    .tooltip(format!("Show {title}"))
                    .child(div().max_w(px(160.)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("Show {title}")))
                    .icon("eye")
                    .ghost()
                    .small()
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.editor_show(&group, window, cx))),
            );
        }
        controls = controls.child(ui::vertical_separator(cx).mx(px(4.))).child(
            ui::Button::new("layout-done")
                .label("Done")
                .icon("check")
                .primary()
                .small()
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.finish_layout_editor(window, cx))),
        );
        let bar = div()
            .id("layout-edit-bar")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(HEADER_HEIGHT))
            .flex()
            .items_center()
            .gap(px(10.))
            .pl(px(CONTROLS_INSET + 10.))
            .pr(px(8.))
            .bg(faint(sidebar, 0.97))
            .border_b_1()
            .border_color(faint(accent, 0.35))
            .text_style(ui::Type::Small)
            .cursor_default()
            .on_mouse_down(MouseButton::Left, titlebar_press)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(7.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_nowrap()
                    .child(div().size(px(7.)).rounded_full().bg(accent))
                    .child("Edit layout"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_color(muted)
                    .child("Drag a pane’s card to move it, a tab to move the tab"),
            )
            .child(controls);
        layer = layer.child(bar);

        // The keys, or what just happened.
        let key = |label: &'static str| ui::Kbd::new(label);
        let note = if editor.message.as_ref() == GUIDE {
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .whitespace_nowrap()
                .child("Drag a card or tab")
                .child("·")
                .child(key("⇧"))
                .child(key("←"))
                .child(key("→"))
                .child("swap")
                .child("·")
                .child(key("⌃"))
                .child(key("←"))
                .child(key("→"))
                .child("move")
                .child("·")
                .child(key("⌥"))
                .child(key("←"))
                .child(key("→"))
                .child("resize")
                .child("·")
                .child(key("Esc"))
                .child("done")
        } else {
            div().text_color(text).child(editor.message.clone())
        };
        let note = ui::Panel::popover()
            .flex_row()
            .px(px(12.))
            .py(px(5.))
            .rounded(ui::radius::FULL)
            .text_style(ui::Type::Caption)
            .text_color(muted)
            .child(note);
        layer = layer.child(
            div()
                .id("layout-editor-note")
                .absolute()
                .bottom(px(12.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .text_style(ui::Type::Caption)
                .text_color(muted)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(note),
        );

        // While a gesture is under way, the pointer is followed anywhere in the window.
        if editor.gesture.is_some() {
            let workspace = cx.entity();
            layer = layer.child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        let moved = workspace.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture {
                                moved.update(cx, |this, cx| {
                                    this.editor_pointer_moved(event.position, event.pressed_button == Some(MouseButton::Left), window, cx)
                                });
                            }
                        });
                        let released = workspace.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                                released.update(cx, |this, cx| this.editor_released(event.position, window, cx));
                            }
                        });
                    },
                )
                .absolute()
                .size_0(),
            );
        }
        layer.into_any_element()
    }

    // Verification runs.

    /// Each tile's rectangle in window points.
    pub fn layout_tiles_for_test(&self) -> Vec<(String, Bounds<Pixels>)> {
        let origin = self.drag.origin();
        self.editor_tiles()
            .into_iter()
            .map(|t| (t.id, Bounds::new(origin + point(px64(t.rect.x), px64(t.rect.y)), size(px64(t.rect.width), px64(t.rect.height)))))
            .collect()
    }

    /// A tab chip's painted rectangle in window points.
    pub fn layout_chip_for_test(&self, pane: &str) -> Option<Bounds<Pixels>> {
        self.layout_editor.as_ref()?.chips.borrow().get(pane).copied()
    }

    /// The bar's message, the drop preview's label, and whether undo and redo are possible.
    pub fn layout_editor_for_test(&self) -> Option<(String, Option<String>, bool, bool)> {
        let editor = self.layout_editor.as_ref()?;
        Some((
            editor.message.to_string(),
            editor.target.as_ref().map(|t| t.label.to_string()),
            !editor.history.past.is_empty(),
            !editor.history.future.is_empty(),
        ))
    }

    /// What is picked up and what has keyboard focus.
    pub fn layout_focus_for_test(&self) -> Option<(Option<Drag>, Option<Drag>)> {
        let editor = self.layout_editor.as_ref()?;
        Some((editor.picked.clone(), editor.focused.clone()))
    }
}
