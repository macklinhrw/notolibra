//! Pane and tab commands from the keyboard (docs/keymaps.md; the keys are
//! in `crate::keymap::defaults`): focus, swap and move a pane by direction
//! and resize it (Ghostty's ⌥⌘, ⌥⇧⌘ and ⌃⌘ arrows), close a whole pane,
//! float it, edit the layout, move a tab within its strip, into a new split
//! or to workspace N (⌃⇧1–9), and go back and forward. Each runs what the
//! Pane ▸ and Tab ▸ menus run, on the active pane.

use super::PaneWorkspace;
use gpui_kit::*;
use pane_layout::geometry::{self, Edge};

actions!(
    pane_workspace,
    [
        FocusLeft,
        FocusRight,
        FocusUp,
        FocusDown,
        SwapLeft,
        SwapRight,
        SwapUp,
        SwapDown,
        MovePaneLeft,
        MovePaneRight,
        MovePaneUp,
        MovePaneDown,
        Wider,
        Narrower,
        Taller,
        Shorter,
        Equalize,
        ClosePane,
        FloatPane,
        EditLayout,
        ResetLayout,
        MoveTabToSplitRight,
        MoveTabToSplitDown,
        MoveTabLeft,
        MoveTabRight,
        CloseOtherTabs,
        CloseTabsToRight,
        MinimizeTab,
        GoBack,
        GoForward,
        MoveTabToWorkspace1,
        MoveTabToWorkspace2,
        MoveTabToWorkspace3,
        MoveTabToWorkspace4,
        MoveTabToWorkspace5,
        MoveTabToWorkspace6,
        MoveTabToWorkspace7,
        MoveTabToWorkspace8,
        MoveTabToLastWorkspace,
        // The ribbon's control centre (`ribbon::control`).
        ToggleControlCentre,
    ]
);

/// The amount Wider and the rest move an edge (the Resize ▸ menu's).
const STEP: f64 = 64.;

/// The workspace root's listeners for the actions above.
pub(super) fn listeners(root: Stateful<Div>, cx: &mut Context<PaneWorkspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &FocusLeft, window, cx| this.focus_toward(Edge::Left, window, cx)))
        .on_action(cx.listener(|this, _: &FocusRight, window, cx| this.focus_toward(Edge::Right, window, cx)))
        .on_action(cx.listener(|this, _: &FocusUp, window, cx| this.focus_toward(Edge::Top, window, cx)))
        .on_action(cx.listener(|this, _: &FocusDown, window, cx| this.focus_toward(Edge::Bottom, window, cx)))
        .on_action(cx.listener(|this, _: &SwapLeft, window, cx| {
            this.with_group(|this, g, window, cx| this.swap_pane(&g, Edge::Left, window, cx), window, cx)
        }))
        .on_action(cx.listener(|this, _: &SwapRight, window, cx| {
            this.with_group(|this, g, window, cx| this.swap_pane(&g, Edge::Right, window, cx), window, cx)
        }))
        .on_action(cx.listener(|this, _: &SwapUp, window, cx| {
            this.with_group(|this, g, window, cx| this.swap_pane(&g, Edge::Top, window, cx), window, cx)
        }))
        .on_action(cx.listener(|this, _: &SwapDown, window, cx| {
            this.with_group(|this, g, window, cx| this.swap_pane(&g, Edge::Bottom, window, cx), window, cx)
        }))
        .on_action(cx.listener(|this, _: &MovePaneLeft, window, cx| {
            this.with_group(|this, g, window, cx| this.move_pane(&g, Edge::Left, window, cx), window, cx)
        }))
        .on_action(cx.listener(|this, _: &MovePaneRight, window, cx| {
            this.with_group(|this, g, window, cx| this.move_pane(&g, Edge::Right, window, cx), window, cx)
        }))
        .on_action(cx.listener(|this, _: &MovePaneUp, window, cx| {
            this.with_group(|this, g, window, cx| this.move_pane(&g, Edge::Top, window, cx), window, cx)
        }))
        .on_action(cx.listener(|this, _: &MovePaneDown, window, cx| {
            this.with_group(|this, g, window, cx| this.move_pane(&g, Edge::Bottom, window, cx), window, cx)
        }))
        .on_action(cx.listener(|this, _: &Wider, window, cx| {
            this.with_group(|this, g, window, cx| this.resize_pane(&g, true, STEP, window, cx), window, cx)
        }))
        .on_action(cx.listener(|this, _: &Narrower, window, cx| {
            this.with_group(|this, g, window, cx| this.resize_pane(&g, true, -STEP, window, cx), window, cx)
        }))
        .on_action(cx.listener(|this, _: &Taller, window, cx| {
            this.with_group(|this, g, window, cx| this.resize_pane(&g, false, STEP, window, cx), window, cx)
        }))
        .on_action(cx.listener(|this, _: &Shorter, window, cx| {
            this.with_group(|this, g, window, cx| this.resize_pane(&g, false, -STEP, window, cx), window, cx)
        }))
        .on_action(cx.listener(|this, _: &Equalize, window, cx| this.equalize(window, cx)))
        .on_action(cx.listener(|this, _: &ClosePane, window, cx| this.close_active_pane(window, cx)))
        .on_action(
            cx.listener(|this, _: &FloatPane, window, cx| {
                this.with_group(|this, g, window, cx| this.float_pane(&g, window, cx), window, cx)
            }),
        )
        .on_action(cx.listener(|this, _: &EditLayout, window, cx| this.start_layout_editor(window, cx)))
        .on_action(cx.listener(|this, _: &ResetLayout, window, cx| this.reset_layout(window, cx)))
        .on_action(cx.listener(|this, _: &MoveTabToSplitRight, window, cx| {
            this.with_tab(|this, id, window, cx| this.split(&id, Edge::Right, false, window, cx), window, cx)
        }))
        .on_action(cx.listener(|this, _: &MoveTabToSplitDown, window, cx| {
            this.with_tab(|this, id, window, cx| this.split(&id, Edge::Bottom, false, window, cx), window, cx)
        }))
        .on_action(cx.listener(|this, _: &MoveTabLeft, window, cx| {
            this.with_tab(|this, id, window, cx| this.reorder(&id, -1, window, cx), window, cx)
        }))
        .on_action(cx.listener(|this, _: &MoveTabRight, window, cx| {
            this.with_tab(|this, id, window, cx| this.reorder(&id, 1, window, cx), window, cx)
        }))
        .on_action(cx.listener(|this, _: &CloseOtherTabs, window, cx| {
            this.with_tab(|this, id, window, cx| this.close_tabs(&id, false, window, cx), window, cx)
        }))
        .on_action(cx.listener(|this, _: &CloseTabsToRight, window, cx| {
            this.with_tab(|this, id, window, cx| this.close_tabs(&id, true, window, cx), window, cx)
        }))
        .on_action(cx.listener(|this, _: &MinimizeTab, window, cx| {
            this.with_tab(|this, id, window, cx| this.minimize(&id, false, window, cx), window, cx)
        }))
        .on_action(cx.listener(|this, _: &GoBack, window, cx| this.go_in_history(-1, window, cx)))
        .on_action(cx.listener(|this, _: &GoForward, window, cx| this.go_in_history(1, window, cx)))
        .on_action(cx.listener(|this, _: &MoveTabToWorkspace1, window, cx| this.move_tab_to_workspace_at(Some(0), window, cx)))
        .on_action(cx.listener(|this, _: &MoveTabToWorkspace2, window, cx| this.move_tab_to_workspace_at(Some(1), window, cx)))
        .on_action(cx.listener(|this, _: &MoveTabToWorkspace3, window, cx| this.move_tab_to_workspace_at(Some(2), window, cx)))
        .on_action(cx.listener(|this, _: &MoveTabToWorkspace4, window, cx| this.move_tab_to_workspace_at(Some(3), window, cx)))
        .on_action(cx.listener(|this, _: &MoveTabToWorkspace5, window, cx| this.move_tab_to_workspace_at(Some(4), window, cx)))
        .on_action(cx.listener(|this, _: &MoveTabToWorkspace6, window, cx| this.move_tab_to_workspace_at(Some(5), window, cx)))
        .on_action(cx.listener(|this, _: &MoveTabToWorkspace7, window, cx| this.move_tab_to_workspace_at(Some(6), window, cx)))
        .on_action(cx.listener(|this, _: &MoveTabToWorkspace8, window, cx| this.move_tab_to_workspace_at(Some(7), window, cx)))
        .on_action(cx.listener(|this, _: &MoveTabToLastWorkspace, window, cx| this.move_tab_to_workspace_at(None, window, cx)))
        .on_action(cx.listener(|this, _: &ToggleControlCentre, window, cx| this.toggle_control_centre(window, cx)))
}

/// A pane group's key context, with its id as `group` (`render_group`).
pub(super) const GROUP_CONTEXT: &str = "PaneGroup";

impl PaneWorkspace {
    /// The group keyboard focus is in, else the active one: pane keys move
    /// from where the keys are typed. The two can differ (a dialog giving
    /// focus back, a view focusing itself), and ⌃H/J/K/L from the chat's
    /// composer then moved from the other group, back into the chat
    /// (Macklin, November 3, 2026).
    pub(super) fn keyboard_group(&self, window: &Window) -> Option<String> {
        window
            .context_stack()
            .iter()
            .rev()
            .find(|c| c.contains(GROUP_CONTEXT))
            .and_then(|c| c.get("group").map(|g| g.to_string()))
            .filter(|g| self.layout.group(g).is_some())
            .or_else(|| self.active_group())
    }

    fn with_group(
        &mut self,
        run: impl FnOnce(&mut Self, String, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(group) = self.keyboard_group(window) {
            run(self, group, window, cx);
        }
    }

    fn with_tab(
        &mut self,
        run: impl FnOnce(&mut Self, String, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.active_pane() {
            run(self, id, window, cx);
        }
    }

    /// Focuses the pane beside the active one on `side` (none there: stays).
    fn focus_toward(&mut self, side: Edge, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.keyboard_group(window) else { return };
        let Some(neighbor) = geometry::neighbor_group(&self.layout, &group, side) else { return };
        if let Some(id) = self.layout.group(&neighbor).and_then(|g| g.active_view.clone()) {
            self.activate(&id, true, window, cx);
        }
    }

    /// ⇧⌘W: closes every tab of the active pane, one at a time so unsaved
    /// notes can ask.
    fn close_active_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.active_group().and_then(|g| self.layout.group(&g).cloned()) else { return };
        for tab in group.views.iter().rev() {
            self.close(tab, window, cx);
        }
    }

    /// Back and forward in a note's or PDF's group. ⌘[ ⌘] reach these from
    /// the palette and from panes the keystroke interceptor (`mod.rs`)
    /// leaves; pages have their own (`browser_pane::Back`).
    fn go_in_history(&mut self, direction: i32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.active_pane() else { return };
        match self.contents.get(&id) {
            Some(super::PaneContent::Browser(browser)) => {
                let browser = browser.clone();
                browser.update(cx, |browser, _| browser.history(direction));
            }
            // Code: where the cursor jumped from (`code::history`).
            Some(super::PaneContent::Code(code)) => {
                let code = code.clone();
                code.update(cx, |code, cx| code.history(direction, cx));
            }
            // A book keeps its own history of jumps (`epub::vim`).
            Some(super::PaneContent::Epub(epub)) => {
                let epub = epub.clone();
                epub.update(cx, |epub, cx| epub.history(direction, cx));
            }
            _ => {
                if self.pane(&id).is_some_and(|p| p.kind == "note" || p.kind == "pdf") {
                    self.navigate(&id, direction, window, cx);
                }
            }
        }
    }

    /// ⌃⇧1–⌃⇧8 and ⌃⇧9: the active tab to a workspace by its place, or the last.
    fn move_tab_to_workspace_at(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let list = &self.workspaces().list;
        let Some(target) = (match index {
            Some(i) => list.get(i),
            None => list.last(),
        })
        .map(|e| e.id.clone()) else {
            return;
        };
        if let Some(id) = self.active_pane() {
            self.move_to_workspace(&id, &target, window, cx);
        }
    }
}
