//! Edit layout (docs/product-design.md: "Layout editing mode" 0.2.91,
//! "Layout undo history" 0.2.106 and the placement model 0.2.182;
//! `LayoutEditor.tsx`, `layout-editor.css`, `layout-history.ts`). The
//! ribbon's Edit layout button turns the panes' area into blue tiles, one
//! per visible pane at its place. The live panes stay mounted (views,
//! drafts and scroll kept) but are neither drawn nor reachable meanwhile:
//! the tiles are a layer over the one layout, never a second model.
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
//!   Show button in the bar. Meanwhile the ribbon's other buttons, the
//!   right pane toggle and the floating Pomodoro timer stand down.

use super::render::{HEADER_HEIGHT, titlebar_press};
use super::toggles::ToggleTargets;
use super::PaneWorkspace;
use crate::icons;
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::palette::Var;
use pane_layout::geometry::{self, Bounds as LayoutBounds, Edge};
use pane_layout::layout::Layout;
use pane_layout::placement::{self, Drag, Placement};
use pane_layout::sizing::{project_sizing, reconcile_sizing};
use pane_layout::DockPlan;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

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
const UI_FONT: &str = ".SystemUIFont";

/// `layout-editor.css`'s colours, the same in every theme.
struct Blue {
    tile: Hsla,
    hover: Hsla,
    line: Hsla,
    ink: Hsla,
    muted: Hsla,
    drop: Hsla,
}

fn blue() -> Blue {
    Blue {
        tile: rgb(0x18345a).into(),
        hover: rgb(0x214574).into(),
        line: rgb(0x4c80b8).into(),
        ink: rgb(0xedf5ff).into(),
        muted: rgb(0xb9d3f1).into(),
        drop: rgb(0x285d98).into(),
    }
}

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
        }
    }
}

/// Whether a window's workspace is editing its layout (for the floating
/// Pomodoro timer, which stands down meanwhile).
#[derive(Default)]
pub struct LayoutEditing(pub bool);

impl Global for LayoutEditing {}

pub fn editing(cx: &App) -> bool {
    cx.try_global::<LayoutEditing>().is_some_and(|g| g.0)
}

/// One tile: a visible pane, as drawn (in the panes' area).
struct Tile {
    id: String,
    title: String,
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
    fn editor_change(&mut self, window: &mut Window, cx: &mut Context<Self>, action: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> bool) -> bool {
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
            let (from, to) = if undo { (&mut editor.history.past, &mut editor.history.future) } else { (&mut editor.history.future, &mut editor.history.past) };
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
        self.editor_message(if placed { format!("{label}. Layout updated.") } else { "That placement would leave a pane too small.".to_owned() });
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
                Some(Tile { title, tabs, rect: inset(rect), id })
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
        let listed = editor.lists.borrow().iter().find(|(id, bounds)| bounds.contains(&position) && tiles.iter().any(|t| &t.id == *id)).map(|(id, _)| id.clone());
        let placement = match listed {
            Some(listed) => (listed != source.group).then_some(Placement::Combine { group: listed, index: None })?,
            None => {
                let origin = self.drag.origin();
                let (x, y) = (f64::from(f32::from(position.x - origin.x)), f64::from(f32::from(position.y - origin.y)));
                let rects: Vec<(String, LayoutBounds)> = tiles.iter().map(|t| (t.id.clone(), t.rect)).collect();
                let (left, top, right, bottom) = rects.iter().fold((f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY), |(l, t, r, b), (_, rect)| {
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
        editor.gesture = Some(Gesture { source: source.clone(), start: event.position, moved: false, resize });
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
        let side = arrow(key);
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
                std::iter::once(Drag { group: group.clone(), panel: None }).chain(tile.tabs.into_iter().map(move |(id, _)| Drag { group: group.clone(), panel: Some(id) }))
            })
            .collect();
        let Some(editor) = &mut self.layout_editor else { return };
        if items.is_empty() {
            return;
        }
        let len = items.len() as isize;
        let at = editor.focused.as_ref().and_then(|f| items.iter().position(|i| i == f)).map_or(if delta > 0 { -1 } else { len }, |i| i as isize);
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

    /// The editor's layer over the panes' area.
    pub(super) fn render_layout_editor(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.editor_follow();
        let colors = crate::appearance::colors(cx);
        let blue = blue();
        let (hover_blue, line_blue) = (blue.hover, blue.line);
        let tiles = self.editor_tiles();
        let hidden: Vec<(String, String)> = self
            .layout
            .groups()
            .iter()
            .filter(|g| !self.is_group_visible(&g.id))
            .map(|g| (g.id.clone(), if g.active_view.is_some() { self.group_title(&g.id) } else { "Empty pane".to_owned() }))
            .collect();
        let Some(editor) = &self.layout_editor else { return div().into_any_element() };
        let picked = editor.picked.clone();
        let focused = editor.keyboard.then(|| editor.focused.clone()).flatten();
        let resizing = editor.gesture.as_ref().and_then(|g| g.resize.as_ref().filter(|_| g.moved).map(|r| (g.source.group.clone(), r.edge)));
        let (lists, chips) = (editor.lists.clone(), editor.chips.clone());
        lists.borrow_mut().clear();
        chips.borrow_mut().clear();

        let mut layer = div()
            .id("layout-editor")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .font_family(UI_FONT)
            .text_color(blue.ink)
            // The window-control row above the tiles still moves the window.
            .child(div().absolute().top_0().left_0().right_0().h(px(HEADER_HEIGHT)).on_mouse_down(MouseButton::Left, titlebar_press));

        for tile in &tiles {
            let rect = tile.rect;
            let tile_picked = picked.as_ref().is_some_and(|p| p.group == tile.id);
            let handle_pressed = picked.as_ref().is_some_and(|p| p.group == tile.id && p.panel.is_none());
            let handle_focused = focused.as_ref().is_some_and(|f| f.group == tile.id && f.panel.is_none());
            let count = if tile.tabs.len() == 1 { "1 tab".to_owned() } else { format!("{} tabs", tile.tabs.len()) };
            let group = tile.id.clone();
            let handle = div()
                .id(SharedString::from(format!("layout-handle-{}", tile.id)))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .w_full()
                .min_w_0()
                .p(px(12.))
                .rounded(px(6.))
                .border_2()
                .border_color(if handle_focused { blue.ink } else { transparent_black() })
                .when(handle_pressed, |h| h.bg(blue.hover))
                .hover(move |s| s.bg(hover_blue))
                .child(icons::icon("grip", 24., blue.muted))
                .child(div().max_w_full().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child(tile.title.clone()))
                .child(div().text_size(px(12.)).text_color(blue.muted).child(format!("{count} · Drag to move pane")));
            let mut list = div()
                .relative()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap(px(6.))
                .w_full()
                .max_h(px64(rect.height * 0.4))
                .overflow_hidden();
            {
                let lists = lists.clone();
                let id = tile.id.clone();
                list = list.child(canvas(move |bounds, _, _| { lists.borrow_mut().insert(id.clone(), bounds); }, |_, _, _, _| {}).absolute().top_0().left_0().size_full());
            }
            for (pane, title) in &tile.tabs {
                let pressed = picked.as_ref().is_some_and(|p| p.panel.as_deref() == Some(pane.as_str()));
                let chip_focused = focused.as_ref().is_some_and(|f| f.panel.as_deref() == Some(pane.as_str()));
                let source = Drag { group: tile.id.clone(), panel: Some(pane.clone()) };
                let chips = chips.clone();
                let key = pane.clone();
                list = list.child(
                    div()
                        .id(SharedString::from(format!("layout-tab-{pane}")))
                        .relative()
                        .max_w_full()
                        .min_w_0()
                        .px(px(9.))
                        .py(px(5.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(if chip_focused { blue.ink } else { blue.line })
                        .text_size(px(12.))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .cursor(CursorStyle::OpenHand)
                        .when(pressed, |c| c.bg(blue.drop))
                        .when(!pressed, |c| c.hover(move |s| s.bg(hover_blue)))
                        .child(title.clone())
                        .child(canvas(move |bounds, _, _| { chips.borrow_mut().insert(key.clone(), bounds); }, |_, _, _, _| {}).absolute().top_0().left_0().size_full())
                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, window, cx| this.editor_press(source.clone(), None, event, window, cx))),
                );
            }
            let mut element = div()
                .id(SharedString::from(format!("layout-tile-{}", tile.id)))
                .absolute()
                .left(px64(rect.x))
                .top(px64(rect.y))
                .w(px64(rect.width))
                .h(px64(rect.height))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .p(px(20.))
                .gap(px(16.))
                .border_1()
                .border_color(if tile_picked { blue.ink } else { blue.line })
                .rounded(px(8.))
                .bg(if tile_picked { blue.hover } else { blue.tile })
                .overflow_hidden()
                .cursor(CursorStyle::OpenHand)
                .child(handle)
                .child(list)
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, window, cx| this.editor_press(Drag { group: group.clone(), panel: None }, None, event, window, cx)));
            // Full-length bands along the edges that can move.
            for edge in Edge::ALL {
                if geometry::resize_group_edge(&self.layout, &tile.id, edge, 0.).is_none() {
                    continue;
                }
                let active = resizing.as_ref().is_some_and(|(g, e)| g == &tile.id && *e == edge);
                let group = tile.id.clone();
                let band = div().id(SharedString::from(format!("layout-edge-{}-{edge:?}", tile.id))).absolute();
                let band = match edge {
                    Edge::Left => band.top_0().bottom_0().left_0().w(px(EDGE_BAND)).cursor(CursorStyle::ResizeLeftRight),
                    Edge::Right => band.top_0().bottom_0().right_0().w(px(EDGE_BAND)).cursor(CursorStyle::ResizeLeftRight),
                    Edge::Top => band.left_0().right_0().top_0().h(px(EDGE_BAND)).cursor(CursorStyle::ResizeUpDown),
                    Edge::Bottom => band.left_0().right_0().bottom_0().h(px(EDGE_BAND)).cursor(CursorStyle::ResizeUpDown),
                };
                element = element.child(
                    band.when(active, |b| b.bg(blue.line))
                        .hover(move |s| s.bg(line_blue))
                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, window, cx| this.editor_press(Drag { group: group.clone(), panel: None }, Some(edge), event, window, cx))),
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
                    .items_center()
                    .justify_center()
                    .bg(blue.drop)
                    .border_2()
                    .border_color(blue.ink)
                    .rounded(px(8.))
                    .opacity(0.94)
                    .child(div().p(px(8.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_center().child(target.label.clone())),
            );
            if let Some(displaced) = target.plan.displaced {
                let rect = inset(displaced);
                layer = layer.child(div().absolute().left(px64(rect.x)).top(px64(rect.y)).w(px64(rect.width)).h(px64(rect.height)).border_2().border_dashed().border_color(blue.ink).rounded(px(8.)));
            }
        }

        // `.layout-edit-bar`.
        let (can_undo, can_redo) = (!editor.history.past.is_empty(), !editor.history.future.is_empty());
        let (pane, border, text, muted, hover, accent, accent_hover, accent_ink) =
            (colors[Var::Pane], colors[Var::Border], colors[Var::Text], colors[Var::Muted], colors[Var::Hover], colors[Var::Accent], colors[Var::AccentHover], colors[Var::AccentInk]);
        let mut shows = div().flex().flex_wrap().gap(px(8.)).mt(px(6.));
        for (group, title) in &hidden {
            let group = group.clone();
            shows = shows.child(
                div()
                    .id(SharedString::from(format!("layout-show-{group}")))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(border)
                    .text_size(px(12.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .child(format!("Show {title}"))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.editor_show(&group, window, cx))),
            );
        }
        let history_button = |id: &'static str, icon: &'static str, tip: &'static str, enabled: bool, undo: bool| {
            div()
                .id(id)
                .flex_none()
                .size(px(30.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .when(!enabled, |b| b.opacity(0.5))
                .when(enabled, |b| b.cursor_pointer().hover(move |s| s.bg(hover)))
                .child(icons::icon(icon, icons::DEFAULT, muted))
                .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    if enabled {
                        this.editor_restore(undo, window, cx);
                    }
                }))
        };
        let bar = div()
            .id("layout-edit-bar")
            .flex()
            .items_center()
            .gap(px(24.))
            .px(px(16.))
            .py(px(12.))
            .max_w(px64(self.layout.grid.width - 32.))
            .bg(pane)
            .border_1()
            .border_color(border)
            .rounded(px(8.))
            .text_color(text)
            .text_size(px(14.))
            .cursor_default()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .min_w_0()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Edit layout"))
                    .child(div().text_size(px(12.)).text_color(muted).child(editor.message.clone()))
                    .when(!hidden.is_empty(), |c| c.child(shows)),
            )
            .child(history_button("layout-undo", "undo-2", "Undo layout change (Ctrl/⌘ Z)", can_undo, true))
            .child(history_button("layout-redo", "redo-2", "Redo layout change (Ctrl/⌘ Shift Z)", can_redo, false))
            .child(
                div()
                    .id("layout-done")
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(6.))
                    .bg(accent)
                    .hover(move |s| s.bg(accent_hover))
                    .text_color(accent_ink)
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .child(icons::icon("check", icons::DEFAULT, accent_ink))
                    .child("Done")
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.finish_layout_editor(window, cx))),
            );
        layer = layer.child(div().absolute().bottom(px(20.)).left_0().right_0().flex().justify_center().child(bar));

        // While a gesture is under way, the pointer is followed anywhere in the window.
        if editor.gesture.is_some() {
            let workspace = cx.entity();
            layer = layer.child(
                canvas(|_, _, _| (), move |_, _, window, _| {
                    let moved = workspace.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture {
                            moved.update(cx, |this, cx| this.editor_pointer_moved(event.position, event.pressed_button == Some(MouseButton::Left), window, cx));
                        }
                    });
                    let released = workspace.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                            released.update(cx, |this, cx| this.editor_released(event.position, window, cx));
                        }
                    });
                })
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
        self.editor_tiles().into_iter().map(|t| (t.id, Bounds::new(origin + point(px64(t.rect.x), px64(t.rect.y)), size(px64(t.rect.width), px64(t.rect.height))))).collect()
    }

    /// A tab chip's painted rectangle in window points.
    pub fn layout_chip_for_test(&self, pane: &str) -> Option<Bounds<Pixels>> {
        self.layout_editor.as_ref()?.chips.borrow().get(pane).copied()
    }

    /// The bar's message, the drop preview's label, and whether undo and redo are possible.
    pub fn layout_editor_for_test(&self) -> Option<(String, Option<String>, bool, bool)> {
        let editor = self.layout_editor.as_ref()?;
        Some((editor.message.to_string(), editor.target.as_ref().map(|t| t.label.to_string()), !editor.history.past.is_empty(), !editor.history.future.is_empty()))
    }

    /// What is picked up and what has keyboard focus.
    pub fn layout_focus_for_test(&self) -> Option<(Option<Drag>, Option<Drag>)> {
        let editor = self.layout_editor.as_ref()?;
        Some((editor.picked.clone(), editor.focused.clone()))
    }
}
