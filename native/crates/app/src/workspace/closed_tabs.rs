//! Recently closed tabs (Macklin, October 25, 2026: "i want to be able to
//! see recently closed tabs somehow … when i accidentally close a tab"):
//! each closed tab's descriptor (its file or address and its saved state:
//! page, zoom, scroll), title, group and place, newest last, for this
//! session. ⇧⌘T reopens the last one, as browsers and Obsidian do (it was
//! ⌥⌘T until November 3, 2026, when Insert template moved to ⌥⇧⌘T; docs/keymaps.md);
//! the ⋯ menu's Recently closed and List tabs
//! show the rest. A tab reopens where it was, else in the active group, and
//! kept rather than as a preview.

use super::PaneWorkspace;
use gpui_kit::*;
use pane_layout::layout::PaneDescriptor;

/// How many closed tabs are kept.
const KEEP: usize = 20;

#[derive(Clone)]
pub struct ClosedTab {
    pub pane: PaneDescriptor,
    pub title: String,
    group: String,
    index: usize,
}

impl PaneWorkspace {
    /// Remembers a tab about to close. New-tab launchers aren't worth it.
    pub(super) fn remember_closed(&mut self, id: &str) {
        let Some(pane) = self.layout.panels.get(id).cloned() else { return };
        if pane.kind == "launcher" {
            return;
        }
        let Some(group) = self.layout.group_of(id) else { return };
        let index = group.views.iter().position(|v| v == id).unwrap_or(group.views.len());
        let mut pane = pane;
        // A one-shot navigation request isn't where the tab was.
        pane.state.remove("location");
        pane.state.remove("outlineLocation");
        let title = self.title(id).title.to_string();
        let closed = ClosedTab { pane, title, group: group.id.clone(), index };
        self.closed_tabs.push(closed);
        if self.closed_tabs.len() > KEEP {
            self.closed_tabs.remove(0);
        }
    }

    /// The closed tabs, newest first.
    pub fn recently_closed(&self) -> impl Iterator<Item = &ClosedTab> {
        self.closed_tabs.iter().rev()
    }

    /// Reopens the `nth` most recently closed tab (0: the last closed).
    pub fn reopen_closed(&mut self, nth: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.closed_tabs.len().checked_sub(nth + 1) else { return };
        let closed = self.closed_tabs.remove(at);
        let mut pane = closed.pane;
        pane.keep();
        let group = self.layout.group(&closed.group).map(|g| g.id.clone());
        self.maximized = None;
        let id = self.add(pane, group.as_deref(), None, false, window, cx);
        // Back in its place among the group's tabs.
        if let Some(group) = self.layout.group_of(&id).cloned()
            && group.id == closed.group
            && let Some(plan) = pane_layout::geometry::plan_reorder(&self.layout, &group.id, &id, closed.index.min(group.views.len() - 1))
        {
            self.apply_geometry(plan.layout, window, cx);
        }
        self.persist();
        self.focus_pane(&id, window, cx);
        cx.notify();
    }

    pub(super) fn on_reopen_closed(&mut self, _: &super::ReopenClosedTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed_tabs.is_empty() {
            self.show_status("No recently closed tabs.", cx);
            return;
        }
        self.reopen_closed(0, window, cx);
    }

    /// For the checks: forgets the closed tabs.
    pub fn clear_closed_for_test(&mut self) {
        self.closed_tabs.clear();
    }

    /// For the checks: the closed tabs' titles, newest first.
    pub fn closed_titles_for_test(&self) -> Vec<String> {
        self.recently_closed().map(|c| c.title.clone()).collect()
    }
}
