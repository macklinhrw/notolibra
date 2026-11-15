//! Reversible visibility (docs/pane-system.md, "Reversible visibility and
//! shared resizing"; `PaneToggle.tsx`, `toggle-targets.ts`): the left and
//! right pane toggles show and hide a group or a column. A hidden group
//! keeps its slot and its durable size (`pane_layout::sizing`); its
//! neighbours lend it back when it shows again, so a round trip restores
//! every size. Right-clicking a toggle chooses its target.

use super::{PaneWorkspace, render};
use gpui_kit::*;
use pane_layout::geometry::{self, Bounds as LayoutBounds};
use pane_layout::sizing::{project, set_sizing_visibility};
use pane_layout::toggle::{ToggleTarget, retain_toggle_target};

/// What each toggle shows and hides. `configured` once a preference
/// exists; until then the toggles take Files (left) and Outline or
/// Calendar (right) when there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToggleTargets {
    pub left: Option<ToggleTarget>,
    pub right: Option<ToggleTarget>,
    pub configured: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Left,
    Right,
}

impl PaneWorkspace {
    /// The split tree's groups: floating panes can't be hidden.
    fn group_ids(&self) -> Vec<String> {
        self.layout.tiled_groups().iter().map(|g| g.id.clone()).collect()
    }

    /// The slot's target, among the groups that still exist.
    pub fn toggle_target(&self, slot: Slot) -> Option<ToggleTarget> {
        let target = match slot {
            Slot::Left => self.toggles.left.as_ref(),
            Slot::Right => self.toggles.right.as_ref(),
        };
        if !self.toggles.configured && target.is_none() {
            let kinds: &[&str] = if slot == Slot::Left { &["files"] } else { &["outline", "calendar"] };
            return self
                .layout
                .tiled_groups()
                .iter()
                .find(|g| g.views.iter().any(|v| self.pane(v).is_some_and(|p| kinds.contains(&p.kind.as_str()))))
                .map(|g| ToggleTarget::Group(g.id.clone()));
        }
        retain_toggle_target(target, &self.group_ids())
    }

    pub fn set_toggle_target(&mut self, slot: Slot, target: Option<ToggleTarget>, cx: &mut Context<Self>) {
        if target.as_ref().is_some_and(|t| t.groups().iter().any(|id| self.layout.group(id).is_none())) {
            return;
        }
        // Choosing one target fixes the other's default too.
        let (left, right) = (self.toggle_target(Slot::Left), self.toggle_target(Slot::Right));
        self.toggles = ToggleTargets { left, right, configured: true };
        match slot {
            Slot::Left => self.toggles.left = target,
            Slot::Right => self.toggles.right = target,
        }
        self.persist();
        cx.notify();
    }

    pub fn is_group_visible(&self, id: &str) -> bool {
        self.layout.visible_groups().iter().any(|g| g.id == id)
    }

    /// Whether any of a target's groups shows.
    pub fn target_visible(&self, target: &ToggleTarget) -> bool {
        target.groups().iter().any(|id| self.is_group_visible(id))
    }

    /// A toggle's click (`togglePane`).
    pub fn toggle_pane(&mut self, slot: Slot, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.toggle_target(slot) else { return };
        let show = !self.target_visible(&target);
        log::debug!("workspace: toggle {slot:?}: {}", if show { "show" } else { "hide" });
        self.set_panes_visible(&target.groups(), show, window, cx);
    }

    /// Shows a hidden group before something opens in it (`setPaneVisible`).
    pub fn show_group(&mut self, group: &str, cx: &mut Context<Self>) -> bool {
        if self.layout.group(group).is_none() || self.is_group_visible(group) {
            return true;
        }
        self.change_visibility(&[group.to_owned()], true, cx)
    }

    /// `setPanesVisible`: hides or shows groups through the durable sizes.
    /// Refuses to hide the last visible pane, or to show panes whose minima
    /// can't fit. A hidden active group hands activity to a visible one.
    pub fn set_panes_visible(&mut self, groups: &[String], show: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self.change_visibility(groups, show, cx);
        if changed {
            self.after_change(window, cx);
            if !show && let Some(active) = self.active_pane() {
                self.focus_pane(&active, window, cx);
            }
        }
        changed
    }

    fn change_visibility(&mut self, groups: &[String], show: bool, cx: &mut Context<Self>) -> bool {
        log::debug!("workspace: visibility {groups:?} → {show}");
        let groups: Vec<String> = groups.iter().filter(|id| self.layout.group(id).is_some()).cloned().collect();
        if groups.is_empty() {
            return false;
        }
        if groups.iter().all(|id| self.is_group_visible(id) == show) {
            return true;
        }
        self.maximized = None;
        let layout = self.layout.clone();
        let intent = self.sync_sizing(&layout);
        let ids: Vec<&str> = groups.iter().map(String::as_str).collect();
        let Some(mut next) = set_sizing_visibility(&intent, &ids, show) else {
            self.show_status(
                if show {
                    "There is not enough room to show these panes. Enlarge the window or hide another pane."
                } else {
                    "Keep at least one pane visible."
                },
                cx,
            );
            return false;
        };
        let active_hidden = !show && self.active_group().is_some_and(|a| groups.contains(&a));
        if active_hidden {
            next.active_group = self.layout.visible_groups().iter().find(|g| !groups.contains(&g.id)).map(|g| g.id.clone());
        }
        // A hiding group folds toward its nearest workspace edge, keeping its
        // view while it goes; a showing one unfolds from there.
        let area = self.area();
        if !show {
            for id in &groups {
                if let Some(rect) = geometry::group_bounds(&self.layout).get(id).copied() {
                    self.motion.leave_to(id, render::collapsed(rect, fold_edge(rect, area)));
                }
            }
        }
        next.panels = self.layout.panels.clone();
        self.intent = Some(next.clone());
        let projected = project(&next);
        if show {
            for id in &groups {
                if let Some(rect) = geometry::group_bounds(&projected).get(id).copied() {
                    self.motion.appear_from(id, render::collapsed(rect, fold_edge(rect, area)));
                }
            }
        }
        self.render_geometry(projected);
        self.layout.active_group = next.active_group.clone().or(self.layout.active_group.clone());
        cx.notify();
        true
    }
}

/// The workspace edge a group folds toward: the nearer side for a
/// full-height group, the nearer top or bottom for a full-width one.
fn fold_edge(rect: LayoutBounds, area: LayoutBounds) -> geometry::Edge {
    use geometry::Edge;
    let full_height = rect.height >= area.height - 1.;
    let full_width = rect.width >= area.width - 1.;
    if full_width && !full_height {
        if rect.y + rect.height / 2. < area.y + area.height / 2. { Edge::Top } else { Edge::Bottom }
    } else if rect.x + rect.width / 2. < area.x + area.width / 2. {
        Edge::Left
    } else {
        Edge::Right
    }
}
