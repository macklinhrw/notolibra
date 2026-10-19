//! Tab switching from the keyboard: ⌘1–⌘8 show a group's tab by position
//! and ⌘9 its last, as browsers and Obsidian do; ⌃Tab and ⌃⇧Tab show the
//! next and previous tab, wrapping. (The Electron app has no tab-switching
//! shortcuts; these follow the usual macOS ones.)

use super::{CONTEXT, PaneWorkspace};
use gpui_kit::*;

actions!(pane_workspace, [ShowTab1, ShowTab2, ShowTab3, ShowTab4, ShowTab5, ShowTab6, ShowTab7, ShowTab8, ShowLastTab, NextTab, PreviousTab]);

pub fn init(cx: &mut App) {
    let c = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("cmd-1", ShowTab1, c),
        KeyBinding::new("cmd-2", ShowTab2, c),
        KeyBinding::new("cmd-3", ShowTab3, c),
        KeyBinding::new("cmd-4", ShowTab4, c),
        KeyBinding::new("cmd-5", ShowTab5, c),
        KeyBinding::new("cmd-6", ShowTab6, c),
        KeyBinding::new("cmd-7", ShowTab7, c),
        KeyBinding::new("cmd-8", ShowTab8, c),
        KeyBinding::new("cmd-9", ShowLastTab, c),
        KeyBinding::new("ctrl-tab", NextTab, c),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, c),
    ]);
}

/// The workspace root's listeners for the actions above.
pub(super) fn listeners(root: Stateful<Div>, cx: &mut Context<PaneWorkspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &ShowTab1, window, cx| this.show_tab_at(Some(0), window, cx)))
        .on_action(cx.listener(|this, _: &ShowTab2, window, cx| this.show_tab_at(Some(1), window, cx)))
        .on_action(cx.listener(|this, _: &ShowTab3, window, cx| this.show_tab_at(Some(2), window, cx)))
        .on_action(cx.listener(|this, _: &ShowTab4, window, cx| this.show_tab_at(Some(3), window, cx)))
        .on_action(cx.listener(|this, _: &ShowTab5, window, cx| this.show_tab_at(Some(4), window, cx)))
        .on_action(cx.listener(|this, _: &ShowTab6, window, cx| this.show_tab_at(Some(5), window, cx)))
        .on_action(cx.listener(|this, _: &ShowTab7, window, cx| this.show_tab_at(Some(6), window, cx)))
        .on_action(cx.listener(|this, _: &ShowTab8, window, cx| this.show_tab_at(Some(7), window, cx)))
        .on_action(cx.listener(|this, _: &ShowLastTab, window, cx| this.show_tab_at(None, window, cx)))
        .on_action(cx.listener(|this, _: &NextTab, window, cx| this.cycle_tab(1, window, cx)))
        .on_action(cx.listener(|this, _: &PreviousTab, window, cx| this.cycle_tab(-1, window, cx)))
}

impl PaneWorkspace {
    /// Shows the active group's tab at `index` (the last for `None`, or
    /// when there are fewer tabs).
    fn show_tab_at(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.active_group().and_then(|g| self.layout.group(&g).cloned()) else { return };
        let Some(id) = index.and_then(|i| group.views.get(i)).or(group.views.last()).cloned() else { return };
        self.switch_to_tab(&id, true, window, cx);
    }

    /// Shows the tab `step` places along the active group's strip, wrapping.
    fn cycle_tab(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.active_group().and_then(|g| self.layout.group(&g).cloned()) else { return };
        if group.views.is_empty() {
            return;
        }
        let count = group.views.len() as isize;
        let at = group.active_view.as_ref().and_then(|a| group.views.iter().position(|v| v == a)).unwrap_or(0) as isize;
        let id = group.views[(at + step).rem_euclid(count) as usize].clone();
        self.switch_to_tab(&id, true, window, cx);
    }
}
