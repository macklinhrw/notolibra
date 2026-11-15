//! Dragging tabs and dividers (`drop-preview.ts`, `resize.ts`).
//!
//! A press on a tab activates it; moving 4px starts a drag. In a maximized
//! group a tab only moves along its own strip: placing it beside or into
//! another pane waits for a restore (docs/pane-system.md). Until October 18,
//! 2026 no drag started there at all, so a maximized group's tabs seemed
//! stuck. The pointer is followed anywhere in the window, over pages too. Over a tab strip the tab goes at the
//! pointer's position: tabs slide apart to show the gap it would fill (an
//! unchanged position shows the gap but plans nothing). Elsewhere the shared
//! placement model applies (`pane_layout::placement`): a pane's triangles
//! place beside it, its centre takes the tab, workspace edges span the
//! whole height or width; ⌥ at the start drags the whole group, whose centre
//! swaps. The drop preview shows the planned rectangle, the source group's
//! disappearance included, and the drop commits that same plan. Escape
//! cancels.
//!
//! Floating panes (`floats`) lie above the rest: over one, a tab goes into
//! its strip at the pointer, or anywhere in its body at the end of its tabs;
//! floating panes take no splits. Its header's empty space moves it and its
//! edges resize it, following the pointer; Escape puts it back.
//!
//! A divider drag moves its boundary through `resize_group_edge` from the
//! layout at the press, so each move is planned from the same start and the
//! boundary stays under the pointer. Escape restores the start.

use super::PaneWorkspace;
use super::render::{HEADER_HEIGHT, to_pixels};
use gpui_kit::*;
use pane_layout::DockPlan;
use pane_layout::geometry::{self, Bounds as LayoutBounds, Edge};
use pane_layout::layout::Layout;
use pane_layout::placement::{self, Drag, Placement};

/// Moving this far (points) turns a press into a drag.
const THRESHOLD: f32 = 4.;

struct Pending {
    group: String,
    pane: String,
    start: Point<Pixels>,
    /// The pointer's offset in the tab, and the tab's width.
    grab: Point<Pixels>,
    width: f32,
    whole_group: bool,
}

struct TabDrag {
    item: Drag,
    pane: String,
    pointer: Point<Pixels>,
    grab: Point<Pixels>,
    width: f32,
    /// The dragged tab's index in its group when the drag began.
    from: usize,
    /// Where the tab was drawn before it lifted (left, right, in the
    /// workspace), and the pointer's x at the lift: until the pointer leaves
    /// that place or moves an icon's width, the gap stays at it.
    home: (f32, f32),
    lift_x: f32,
    left_home: bool,
    target: Option<Target>,
}

struct Target {
    placement: Placement,
    /// `None` for a tab over its own position: nothing changes.
    plan: Option<DockPlan>,
    slot: Option<(String, StripSlot)>,
}

/// A gap opened in a strip: before the `index`th remaining tab.
#[derive(Clone, Copy, Debug)]
pub struct StripSlot {
    pub index: usize,
    pub width: f32,
}

/// A floating pane moved by its header, or resized by an edge or corner
/// (`edges`: left, right, top, bottom).
struct FloatDrag {
    group: String,
    edges: Option<(bool, bool, bool, bool)>,
    start: Point<Pixels>,
    from: LayoutBounds,
}

struct DividerDrag {
    key: String,
    group: String,
    edge: Edge,
    start: Point<Pixels>,
    layout: Layout,
}

#[derive(Default)]
pub struct DragState {
    pending: Option<Pending>,
    tab: Option<TabDrag>,
    divider: Option<DividerDrag>,
    float: Option<FloatDrag>,
    /// The panes' area's origin in the window, from its last prepaint.
    origin: std::rc::Rc<std::cell::Cell<Point<Pixels>>>,
}

impl DragState {
    pub fn origin(&self) -> Point<Pixels> {
        self.origin.get()
    }

    pub fn origin_cell(&self) -> std::rc::Rc<std::cell::Cell<Point<Pixels>>> {
        self.origin.clone()
    }

    pub fn active(&self) -> bool {
        self.pending.is_some() || self.tab.is_some() || self.divider.is_some() || self.float.is_some()
    }

    /// The floating pane being moved or resized: drawn where the pointer
    /// puts it, without gliding.
    pub fn held_float(&self) -> Option<String> {
        self.float.as_ref().map(|f| f.group.clone())
    }

    /// The tab lifted out of its strip.
    pub fn dragged_pane(&self) -> Option<String> {
        self.tab.as_ref().filter(|drag| drag.item.panel.is_some()).map(|drag| drag.pane.clone())
    }

    /// The pane under the pointer's tab image: the dragged tab, or a whole
    /// group's active tab.
    pub fn lifted_pane(&self) -> Option<String> {
        self.tab.as_ref().map(|drag| drag.pane.clone())
    }

    /// The gap a hovered strip opens.
    pub fn slot_for(&self, group: &str) -> Option<StripSlot> {
        let target = self.tab.as_ref()?.target.as_ref()?;
        target.slot.as_ref().filter(|(g, _)| g == group).map(|(_, slot)| *slot)
    }

    /// The lifted tab's place stays open in its own strip until the pointer
    /// is over another strip.
    pub fn source_gap(&self, group: &str, _views: &[String]) -> Option<(usize, f32)> {
        let drag = self.tab.as_ref()?;
        drag.item.panel.as_ref()?;
        if drag.item.group != group {
            return None;
        }
        let elsewhere = drag.target.as_ref().is_some_and(|t| t.slot.as_ref().is_some_and(|(g, _)| g != group));
        (!elsewhere).then_some((drag.from, drag.width))
    }

    pub fn divider_key(&self) -> Option<String> {
        self.divider.as_ref().map(|d| d.key.clone())
    }

    /// The dragged tab's image: its pane, top-left in the workspace, width.
    pub fn ghost(&self) -> Option<(String, Point<Pixels>, f32)> {
        let drag = self.tab.as_ref()?;
        let (at, width) = ghost_rect(drag);
        Some((drag.pane.clone(), at, width))
    }
}

/// The side of the dragged tab's image: just its icon, in a square, so its
/// title doesn't cover the strips it passes over (Macklin, October 21, 2026:
/// "it should shrink to just the icon/a square so the tab text doesn't get
/// in the way of me seeing the tabs im dragging it into").
pub const GHOST: f32 = 32.;

/// The image's top-left and width: centred on the pointer.
fn ghost_rect(drag: &TabDrag) -> (Point<Pixels>, f32) {
    (drag.pointer - point(px(GHOST / 2.), px(GHOST / 2.)), GHOST)
}

/// Follows the pointer window-wide while a drag is pending or
/// under way (registered every frame, as listeners are).
pub fn listen(workspace: Entity<PaneWorkspace>, window: &mut Window) {
    let moved = workspace.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase == DispatchPhase::Capture {
            moved.update(cx, |this, cx| this.pointer_moved(event.position, event.pressed_button == Some(MouseButton::Left), window, cx));
        }
    });
    let released = workspace.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
            released.update(cx, |this, cx| this.pointer_released(event.position, window, cx));
        }
    });
    let _ = workspace;
}

impl PaneWorkspace {
    pub(super) fn tab_pressed(&mut self, group: &str, pane: &str, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if event.click_count >= 2 {
            self.keep(pane, cx);
        }
        let origin = self.tab_origin(pane, group);
        self.switch_to_tab(pane, true, window, cx);
        let local = event.position - self.drag.origin();
        self.drag.pending = Some(Pending {
            group: group.to_owned(),
            pane: pane.to_owned(),
            start: event.position,
            grab: origin.map_or(point(px(12.), px(12.)), |(at, _)| local - at),
            width: origin.map_or(120., |(_, width)| width),
            whole_group: event.modifiers.alt,
        });
        cx.notify();
    }

    /// A press on a floating pane's header space: it follows the pointer.
    pub(super) fn float_header_pressed(&mut self, group: &str, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.press_float(group, None, event, window, cx);
    }

    /// A press on a floating pane's edge or corner: it resizes.
    pub(super) fn float_edge_pressed(
        &mut self,
        group: &str,
        edges: (bool, bool, bool, bool),
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.press_float(group, Some(edges), event, window, cx);
    }

    fn press_float(
        &mut self,
        group: &str,
        edges: Option<(bool, bool, bool, bool)>,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(from) = self.layout.floating(group).map(|f| f.bounds) else { return };
        // Maximized, it stays put; the press still makes it active.
        if self.is_maximized(group) {
            if let Some(active) = self.layout.group(group).and_then(|g| g.active_view.clone()) {
                self.activate(&active, false, window, cx);
            }
            return;
        }
        if let Some(active) = self.layout.group(group).and_then(|g| g.active_view.clone()) {
            self.activate(&active, false, window, cx);
        }
        self.drag.float = Some(FloatDrag { group: group.to_owned(), edges, start: event.position, from });
        cx.notify();
    }

    /// A tab's drawn top-left in the workspace, and its width.
    fn tab_origin(&self, pane: &str, group: &str) -> Option<(Point<Pixels>, f32)> {
        let (x, width) = self.motion_tab(pane)?;
        let rect = match self.float_rect(group) {
            Some(rect) => rect,
            None => geometry::group_bounds(&self.layout).get(group).copied()?,
        };
        let y = if self.is_maximized(group) { 0. } else { rect.y as f32 };
        Some((point(px(x), px(y)), width))
    }

    pub(super) fn divider_pressed(
        &mut self,
        group: &str,
        edge: Edge,
        key: &str,
        event: &MouseDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.maximized.is_some() || geometry::resize_group_edge(&self.layout, group, edge, 0.).is_none() {
            return;
        }
        let layout = self.layout.clone();
        self.sync_sizing(&layout);
        self.drag.divider = Some(DividerDrag { key: key.to_owned(), group: group.to_owned(), edge, start: event.position, layout });
        cx.notify();
    }

    fn pointer_moved(&mut self, position: Point<Pixels>, pressed: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !pressed && (self.drag.pending.is_some() || self.drag.divider.is_some() || self.drag.tab.is_some() || self.drag.float.is_some())
        {
            // The release never arrived (another app took the pointer).
            self.pointer_released(position, window, cx);
            return;
        }
        if let Some(float) = &self.drag.float {
            let delta = position - float.start;
            let (dx, dy) = (f64::from(f32::from(delta.x)), f64::from(f32::from(delta.y)));
            let from = float.from;
            let next = match float.edges {
                None => LayoutBounds::new(from.x + dx, from.y + dy, from.width, from.height),
                Some((left, right, top, bottom)) => {
                    // The opposite edge stays put, down to the minimum size.
                    let (min_w, min_h) = (pane_layout::MIN_WIDTH, pane_layout::MIN_HEIGHT);
                    let mut next = from;
                    if left {
                        let dx = dx.min(from.width - min_w).max(-from.x);
                        next.x = from.x + dx;
                        next.width = from.width - dx;
                    }
                    if right {
                        next.width = (from.width + dx).max(min_w).min(self.layout.grid.width - from.x);
                    }
                    if top {
                        let dy = dy.min(from.height - min_h).max(-from.y);
                        next.y = from.y + dy;
                        next.height = from.height - dy;
                    }
                    if bottom {
                        next.height = (from.height + dy).max(min_h).min(self.layout.grid.height - from.y);
                    }
                    next
                }
            };
            let (width, height) = (self.layout.grid.width, self.layout.grid.height);
            let group = float.group.clone();
            if let Some(floating) = self.layout.floating_mut(&group) {
                floating.bounds = pane_layout::floating::clamp_bounds(next, width, height);
            }
            cx.notify();
            return;
        }
        if let Some(divider) = &self.drag.divider {
            let delta = if divider.edge.horizontal() { position.x - divider.start.x } else { position.y - divider.start.y };
            let (group, edge, layout) = (divider.group.clone(), divider.edge, divider.layout.clone());
            if let Some(next) = self.plan_resize(&layout, &group, edge, f64::from(f32::from(delta))) {
                self.render_geometry(next);
                self.motion.snap_next();
                cx.notify();
            }
            return;
        }
        if let Some(pending) = &self.drag.pending {
            let moved = (position - pending.start).magnitude();
            if moved < f64::from(THRESHOLD) {
                return;
            }
            let pending = self.drag.pending.take().unwrap();
            // A maximized group's tabs reorder; the group itself stays put.
            if self.maximized.is_some() && pending.whole_group {
                return;
            }
            let from = self.layout.group(&pending.group).and_then(|g| g.views.iter().position(|v| *v == pending.pane)).unwrap_or(0);
            let item = Drag { group: pending.group.clone(), panel: (!pending.whole_group).then(|| pending.pane.clone()) };
            self.drag.tab = Some(TabDrag {
                item,
                pane: pending.pane,
                pointer: position - self.drag.origin(),
                grab: pending.grab,
                width: pending.width,
                from,
                home: {
                    let left = f32::from((pending.start - self.drag.origin()).x - pending.grab.x);
                    (left, left + pending.width)
                },
                lift_x: f32::from((position - self.drag.origin()).x),
                left_home: false,
                target: None,
            });
        }
        if self.drag.tab.is_some() {
            self.update_target(position - self.drag.origin(), window, cx);
            cx.notify();
        }
    }

    /// Finds what the pointer is over and plans it (`dragOver`).
    fn update_target(&mut self, local: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = &self.drag.tab else { return };
        let item = drag.item.clone();
        let (pane, from, width) = (drag.pane.clone(), drag.from, drag.width);
        let held = {
            let (home, lift_x) = (drag.home, drag.lift_x);
            let x = f32::from(local.x);
            let left = drag.left_home || x < home.0 || x >= home.1 || (x - lift_x).abs() >= pane_layout::tab_strip::ICON as f32;
            if let Some(drag) = &mut self.drag.tab {
                drag.left_home = left;
            }
            !left
        };
        let (x, y) = (f64::from(f32::from(local.x)), f64::from(f32::from(local.y)));
        // A maximized group covers the area, alone.
        let maximized = self.maximized.clone();
        let rects: Vec<(String, LayoutBounds)> = match &maximized {
            Some(group) => vec![(group.clone(), self.area())],
            None => geometry::group_rects(&self.layout)
                .into_iter()
                .filter(|(id, rect)| rect.width > 0. && rect.height > 0. && self.layout.visible_groups().iter().any(|g| &g.id == id))
                .collect(),
        };
        // Floating panes are above the rest: the topmost under the pointer
        // takes the tab, in its strip or anywhere in its body.
        let float = self
            .layout
            .floating
            .iter()
            .rev()
            .filter_map(|f| Some((f.group.id.clone(), self.float_rect(&f.group.id)?)))
            .find(|(_, rect)| rect.contains(x, y));
        let float_body = float.clone().filter(|(_, r)| y > r.y + HEADER_HEIGHT as f64);
        let header = match &float {
            Some(_) => float.clone().filter(|(_, r)| y <= r.y + HEADER_HEIGHT as f64),
            None => rects.iter().find(|(_, r)| x >= r.x && x <= r.x + r.width && y >= r.y && y <= r.y + HEADER_HEIGHT as f64).cloned(),
        };
        let target = if let Some((group, _)) = float_body {
            // The body adds the tab at the end; its own pane, nothing.
            if group == item.group {
                None
            } else {
                let placement = Placement::Combine { group, index: None };
                placement::plan_placement(&self.layout, &item, &placement).map(|plan| Target { placement, plan: Some(plan), slot: None })
            }
        } else if let Some((group, rect)) = header {
            // Tab strips take tabs at the pointer's position.
            let same = group == item.group;
            if same && item.panel.is_none() {
                None
            } else {
                // The other tabs at the sizes the strip draws them while a
                // tab is lifted (`render_header`: planned with the lifted tab
                // in, which then shrinks to an icon-wide gap), laid end to end
                // without the gap. The tab goes after every other tab whose
                // middle the pointer passed. Measured with the lifted tab at
                // its old, often wide, place, the tabs after it sat further
                // right than drawn, so the end of a full strip couldn't be
                // reached (October 29, 2026). Just after the lift the gap stays
                // at the tab's place (`held`): a wide tab shrinks to the gap,
                // and the pointer is then over its neighbour.
                let views: Vec<String> = self.layout.group(&group).map(|g| g.views.clone()).unwrap_or_default();
                let active = self.layout.group(&group).and_then(|g| g.active_view.clone());
                let mut planned: Vec<String> = views.iter().filter(|v| !(item.panel.is_some() && **v == pane)).cloned().collect();
                planned.push(pane.clone());
                let (left, right) =
                    if self.layout.is_floating(&group) { (0., 0.) } else { self.header_insets(super::render::to_pixels(rect)) };
                let mut strip = self.strip(&group, &planned, active.as_deref(), rect.width as f32 - left - right, None, window);
                strip.tabs.pop();
                let pointer = (x - rect.x) as f32 - left + strip.scroll;
                let k = if same && item.panel.is_some() && held {
                    from
                } else {
                    strip.tabs.iter().filter(|t| t.x + t.width / 2. < pointer).count()
                };
                let index = if same && k >= from { k + 1 } else { k };
                let unchanged = same && (index == from || index == from + 1);
                let placement = Placement::Combine { group: group.clone(), index: Some(index) };
                let plan = if unchanged { None } else { placement::plan_placement(&self.layout, &item, &placement) };
                (unchanged || plan.is_some()).then(|| Target { placement, plan, slot: Some((group, StripSlot { index: k, width })) })
            }
        } else if maximized.is_some() {
            None
        } else {
            placement::placement_at(&rects, self.area(), x, y, &item).and_then(|placement| {
                let plan = placement::plan_placement(&self.layout, &item, &placement)?;
                Some(Target { placement, plan: Some(plan), slot: None })
            })
        };
        match &target {
            Some(Target { plan: Some(plan), slot: None, placement }) => {
                let label = placement::placement_label(placement, |group| self.group_title(group));
                self.motion.show_preview(to_pixels(plan.bounds), label.into());
            }
            _ => self.motion.hide_preview(),
        }
        if let Some(drag) = &mut self.drag.tab {
            drag.pointer = local;
            drag.target = target;
        }
        let _ = cx;
    }

    fn pointer_released(&mut self, _: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.drag.pending = None;
        if let Some(float) = self.drag.float.take() {
            if self.layout.floating(&float.group).is_some_and(|f| f.bounds != float.from) {
                self.persist();
            }
            cx.notify();
            return;
        }
        if let Some(divider) = self.drag.divider.take() {
            // The finished drag becomes the durable sizes.
            self.intent = Some(pane_layout::sizing::reconcile_sizing(&self.aligned_intent(&divider.layout), &divider.layout, &self.layout));
            self.measured = Some(self.layout.clone());
            self.after_change(window, cx);
            return;
        }
        let Some(drag) = self.drag.tab.take() else {
            cx.notify();
            return;
        };
        if drag.item.panel.is_some() {
            let (ghost, width) = ghost_rect(&drag);
            self.motion.land_tab(&drag.pane, f32::from(ghost.x), width);
        }
        match drag.target {
            Some(Target { plan: Some(plan), placement, slot }) => {
                let from = if slot.is_none() { self.motion.take_preview().map(|rect| from_pixels(rect)) } else { None };
                self.motion.hide_preview();
                self.commit_plan(plan, &drag.item, &placement, from, window, cx);
            }
            _ => {
                self.motion.hide_preview();
                cx.notify();
            }
        }
    }

    pub(super) fn cancel_drag(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.drag.pending = None;
        if let Some(float) = self.drag.float.take()
            && let Some(floating) = self.layout.floating_mut(&float.group)
        {
            floating.bounds = float.from;
        }
        if let Some(divider) = self.drag.divider.take() {
            self.render_geometry(divider.layout);
            self.motion.snap_next();
        }
        if let Some(drag) = self.drag.tab.take()
            && drag.item.panel.is_some()
        {
            let (ghost, width) = ghost_rect(&drag);
            self.motion.land_tab(&drag.pane, f32::from(ghost.x), width);
        }
        self.motion.hide_preview();
        cx.notify();
    }
}

fn from_pixels(rect: Bounds<Pixels>) -> LayoutBounds {
    LayoutBounds::new(
        f64::from(f32::from(rect.origin.x)),
        f64::from(f32::from(rect.origin.y)),
        f64::from(f32::from(rect.size.width)),
        f64::from(f32::from(rect.size.height)),
    )
}
