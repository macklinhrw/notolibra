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
//! A divider drag moves its boundary through `resize_group_edge` from the
//! layout at the press, so each move is planned from the same start and the
//! boundary stays under the pointer. Escape restores the start.

use super::render::{HEADER_HEIGHT, to_pixels};
use super::PaneWorkspace;
use gpui_kit::*;
use pane_layout::geometry::{self, Bounds as LayoutBounds, Edge};
use pane_layout::layout::Layout;
use pane_layout::placement::{self, Drag, Placement};
use pane_layout::DockPlan;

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
        self.pending.is_some() || self.tab.is_some() || self.divider.is_some()
    }

    /// The tab lifted out of its strip.
    pub fn dragged_pane(&self) -> Option<String> {
        self.tab.as_ref().filter(|drag| drag.item.panel.is_some()).map(|drag| drag.pane.clone())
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
        Some((drag.pane.clone(), drag.pointer - drag.grab, drag.width))
    }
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

    /// A tab's drawn top-left in the workspace, and its width.
    fn tab_origin(&self, pane: &str, group: &str) -> Option<(Point<Pixels>, f32)> {
        let (x, width) = self.motion_tab(pane)?;
        let rect = geometry::group_bounds(&self.layout).get(group).copied()?;
        let y = if self.is_maximized(group) { 0. } else { rect.y as f32 };
        Some((point(px(x), px(y)), width))
    }

    pub(super) fn divider_pressed(&mut self, group: &str, edge: Edge, key: &str, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.maximized.is_some() || geometry::resize_group_edge(&self.layout, group, edge, 0.).is_none() {
            return;
        }
        let layout = self.layout.clone();
        self.sync_sizing(&layout);
        self.drag.divider = Some(DividerDrag { key: key.to_owned(), group: group.to_owned(), edge, start: event.position, layout });
        cx.notify();
    }

    fn pointer_moved(&mut self, position: Point<Pixels>, pressed: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !pressed && (self.drag.pending.is_some() || self.drag.divider.is_some() || self.drag.tab.is_some()) {
            // The release never arrived (another app took the pointer).
            self.pointer_released(position, window, cx);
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
        let header = rects.iter().find(|(_, r)| x >= r.x && x <= r.x + r.width && y >= r.y && y <= r.y + HEADER_HEIGHT as f64).cloned();
        let target = if let Some((group, rect)) = header {
            // Tab strips take tabs at the pointer's position.
            let same = group == item.group;
            if same && item.panel.is_none() {
                None
            } else {
                // Positions as the strip shows them before the drag (its own
                // tab still in place, as Dockview's strip keeps it): the tab
                // goes after every other tab whose middle the pointer passed.
                let views: Vec<String> = self.layout.group(&group).map(|g| g.views.clone()).unwrap_or_default();
                let active = self.layout.group(&group).and_then(|g| g.active_view.clone());
                let (left, right) = self.header_insets(super::render::to_pixels(rect));
                let strip = self.strip(&group, &views, active.as_deref(), rect.width as f32 - left - right, None, window);
                let pointer = (x - rect.x) as f32 - left + strip.scroll;
                let k = strip.tabs.iter().filter(|t| !(same && t.pane == pane) && t.x + t.width / 2. < pointer).count();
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
        let ghost = drag.pointer - drag.grab;
        if drag.item.panel.is_some() {
            self.motion.land_tab(&drag.pane, f32::from(ghost.x), drag.width);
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
        if let Some(divider) = self.drag.divider.take() {
            self.render_geometry(divider.layout);
            self.motion.snap_next();
        }
        if let Some(drag) = self.drag.tab.take()
            && drag.item.panel.is_some()
        {
            let ghost = drag.pointer - drag.grab;
            self.motion.land_tab(&drag.pane, f32::from(ghost.x), drag.width);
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
