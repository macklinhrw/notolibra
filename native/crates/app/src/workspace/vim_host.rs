//! What Vim mode's leader and `:` run on the workspace (docs/keymaps.md →
//! The app's Vim layer): the `:` prompt and resize mode (`crate::vim_layer`),
//! ⌃W x (swap with the next pane), and opening applets from `Space e`,
//! `Space o …`, `Space s …` and `Space f …` (§5.12). Each is a registry
//! action, so the Commands palette lists them too.

use super::PaneWorkspace;
use crate::launcher::applets::Action as Launch;
use gpui_kit::*;
use pane_layout::geometry;
use pane_layout::layout::Group;

actions!(
    pane_workspace,
    [
        SwapNext,
        OpenFiles,
        OpenWebPage,
        OpenCalendar,
        OpenTerminal,
        OpenCode,
        OpenGraph,
        OpenTasks,
        OpenFeeds,
        OpenLearn,
        OpenChat,
        OpenSearch,
        OpenOutline,
        OpenRecent,
        OpenBookmarks
    ]
);

/// The workspace root's listeners for the actions above and the Vim
/// layer's own.
pub(super) fn listeners(root: Stateful<Div>, cx: &mut Context<PaneWorkspace>) -> Stateful<Div> {
    let tool = |kind: &'static str| {
        move |this: &mut PaneWorkspace, window: &mut Window, cx: &mut Context<PaneWorkspace>| {
            this.launch_into(None, Launch::Tool { kind, mode: None }, window, cx)
        }
    };
    root.on_action(cx.listener(|_, _: &crate::vim_layer::CommandLine, window, cx| crate::vim_layer::open_command_line(window, cx)))
        .on_action(cx.listener(|_, _: &crate::vim_layer::ResizeMode, window, cx| crate::vim_layer::start_resize(window, cx)))
        .on_action(cx.listener(|_, _: &crate::vim_layer::MediaMode, window, cx| crate::vim_layer::start_media(window, cx)))
        .on_action(cx.listener(|this, _: &SwapNext, window, cx| this.swap_next(window, cx)))
        .on_action(cx.listener(|this, _: &crate::chat::pane::session::ShowUsage, window, cx| this.open_usage(window, cx)))
        .on_action(cx.listener(|this, _: &OpenFiles, window, cx| this.open_files(window, cx)))
        .on_action(cx.listener(|this, _: &OpenWebPage, window, cx| this.launch_into(None, Launch::WebPage, window, cx)))
        .on_action(cx.listener(|this, _: &OpenTerminal, window, cx| this.launch_into(None, Launch::Terminal, window, cx)))
        .on_action(cx.listener(|this, _: &OpenCode, window, cx| this.launch_into(None, Launch::Code, window, cx)))
        .on_action(cx.listener({
            let open = tool("calendar");
            move |this, _: &OpenCalendar, window, cx| open(this, window, cx)
        }))
        .on_action(cx.listener({
            let open = tool("graph");
            move |this, _: &OpenGraph, window, cx| open(this, window, cx)
        }))
        .on_action(cx.listener({
            let open = tool("tasks");
            move |this, _: &OpenTasks, window, cx| open(this, window, cx)
        }))
        .on_action(cx.listener({
            let open = tool("feeds");
            move |this, _: &OpenFeeds, window, cx| open(this, window, cx)
        }))
        .on_action(cx.listener({
            let open = tool("learn");
            move |this, _: &OpenLearn, window, cx| open(this, window, cx)
        }))
        .on_action(cx.listener({
            let open = tool("chat");
            move |this, _: &OpenChat, window, cx| open(this, window, cx)
        }))
        .on_action(cx.listener({
            let open = tool("search");
            move |this, _: &OpenSearch, window, cx| open(this, window, cx)
        }))
        .on_action(cx.listener({
            let open = tool("outline");
            move |this, _: &OpenOutline, window, cx| open(this, window, cx)
        }))
        .on_action(cx.listener({
            let open = tool("recent");
            move |this, _: &OpenRecent, window, cx| open(this, window, cx)
        }))
        .on_action(cx.listener({
            let open = tool("bookmarks");
            move |this, _: &OpenBookmarks, window, cx| open(this, window, cx)
        }))
}

impl PaneWorkspace {
    /// ⌃W x: swaps the active pane with the next one (F6's order).
    pub fn swap_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let groups: Vec<Group> = self.layout.visible_groups().into_iter().cloned().collect();
        let Some(active) = self.active_group() else { return };
        let Some(index) = groups.iter().position(|g| g.id == active) else { return };
        if groups.len() < 2 || self.maximized.is_some() {
            return;
        }
        let next = groups[(index + 1) % groups.len()].id.clone();
        if let Some(plan) = geometry::plan_swap(&self.layout, &active, &next) {
            self.commit_plan(
                plan,
                &pane_layout::Drag { group: active.clone(), panel: None },
                &pane_layout::Placement::Swap { group: active.clone() },
                None,
                window,
                cx,
            );
        }
    }
}

/// The mode badge a pane of `kind` shows in its header in Vim mode: none
/// where the editor draws its own (notes, code, chats), `NORMAL` elsewhere.
/// Pages and terminals say their own ([`PaneWorkspace::vim_badge`]).
pub(super) fn pane_badge(kind: &str) -> Option<(&'static str, ::ui::Tone)> {
    match kind {
        "note" | "code" | "chat" | "tutor" | "score" => None,
        "terminal" | "browser" | "web" => Some(("INSERT", ::ui::Tone::Accent)),
        _ => Some(("NORMAL", ::ui::Tone::Neutral)),
    }
}

impl PaneWorkspace {
    /// The header's Vim badge for the tab `view`: a page's mode (normal,
    /// insert, passthrough, hints) and a terminal's (insert, normal,
    /// visual) as they are now; the kind's otherwise. Read as the header
    /// draws, which their `VimMode` events ask for, never on hover.
    pub(super) fn vim_badge(&self, view: &str, kind: &str, cx: &App) -> Option<(&'static str, ::ui::Tone)> {
        match self.contents.get(view) {
            Some(super::PaneContent::Browser(browser)) => Some(browser.read(cx).page_mode().badge()),
            Some(super::PaneContent::Terminal(terminal)) => Some(terminal.read(cx).vim_badge()),
            Some(super::PaneContent::Pdf(pdf)) if pdf.read(cx).in_visual() => Some(("VISUAL", ::ui::Tone::Warning)),
            _ => pane_badge(kind),
        }
    }
}
