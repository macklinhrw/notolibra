//! The browser's history and bookmarks in the workspace (`crate::browsing`):
//! the History and Web bookmarks panes (`history`, `web-bookmarks`, opened
//! among the documents like Recent notes), opening addresses from them,
//! and the browsing actions (⇧⌘H, ⇧⌘O, ⌘D, Import from another browser,
//! Clear recent history).
//!
//! **Imported tabs** become workspaces, one per chosen Zen space
//! (`spaces::import_zen_spaces`; docs/browser-data.md). Until October 18,
//! 2026, before the native app had workspaces, each space opened here as a
//! tab group.

use super::{PaneContent, PaneWorkspace};
use crate::browser_engine::OpenedTab;
use crate::browsing::{self, BrowsingEvent};
use crate::tools::{ToolEvent, ToolView};
use browser_data::Transition;
use gpui_kit::*;
use pane_layout::layout::PaneDescriptor;
use serde_json::{Map, Value};

impl PaneWorkspace {
    /// The History or Web bookmarks pane's view.
    pub(super) fn mount_browsing(&mut self, id: &str, kind: &str, state: &Map<String, Value>, window: &mut Window, cx: &mut Context<Self>) -> Option<(ToolView, Vec<Subscription>)> {
        let pane_id = id.to_owned();
        let tool_pane = id.to_owned();
        let mut subscriptions = Vec::new();
        let on_browsing = move |this: &mut PaneWorkspace, event: &BrowsingEvent, window: &mut Window, cx: &mut Context<PaneWorkspace>| this.browsing_event(&pane_id, event, window, cx);
        let on_tool = move |this: &mut PaneWorkspace, event: &ToolEvent, window: &mut Window, cx: &mut Context<PaneWorkspace>| this.tool_event(&tool_pane, event, window, cx);
        let view = match kind {
            "history" => {
                let view = cx.new(|cx| browsing::history_view::HistoryView::new(state, window, cx));
                subscriptions.push(cx.subscribe_in(&view, window, move |this, _, event: &BrowsingEvent, window, cx| on_browsing(this, event, window, cx)));
                subscriptions.push(cx.subscribe_in(&view, window, move |this, _, event: &ToolEvent, window, cx| on_tool(this, event, window, cx)));
                ToolView::History(view)
            }
            "web-bookmarks" => {
                let view = cx.new(|cx| browsing::bookmarks_view::BookmarksView::new(state, window, cx));
                subscriptions.push(cx.subscribe_in(&view, window, move |this, _, event: &BrowsingEvent, window, cx| on_browsing(this, event, window, cx)));
                subscriptions.push(cx.subscribe_in(&view, window, move |this, _, event: &ToolEvent, window, cx| on_tool(this, event, window, cx)));
                ToolView::WebBookmarks(view)
            }
            "bookmarks-browser" => {
                let view = cx.new(|cx| browsing::bookmarks_browser::BookmarksBrowser::new(state, window, cx));
                subscriptions.push(cx.subscribe_in(&view, window, move |this, _, event: &BrowsingEvent, window, cx| on_browsing(this, event, window, cx)));
                subscriptions.push(cx.subscribe_in(&view, window, move |this, _, event: &ToolEvent, window, cx| on_tool(this, event, window, cx)));
                ToolView::BookmarksBrowser(view)
            }
            _ => return None,
        };
        Some((view, subscriptions))
    }

    fn browsing_event(&mut self, pane: &str, event: &BrowsingEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            BrowsingEvent::Open { url, transition } => self.open_web(url, *transition, Some(pane), window, cx),
            BrowsingEvent::OpenNote(path) => {
                let path = self.vault.join(path);
                self.open_file(&path, true, window, cx);
            }
        }
    }

    /// Opens an address from History or the bookmark applets in a new tab,
    /// as `open_url` does (they replaced the recent page until October 20,
    /// 2026). The visit is recorded as `transition`.
    pub fn open_web(&mut self, url: &str, transition: Transition, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        browsing::announce(url, transition);
        self.open_url(url, from, window, cx);
    }

    /// A page from the new-tab address bar (`address_bar`): a new tab in
    /// `group` (or the active group), recorded as a typed visit.
    pub fn open_typed_tab(&mut self, url: &str, group: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        browsing::announce(url, Transition::Typed);
        let group = group.filter(|g| self.layout.group(g).is_some()).map(str::to_owned).or_else(|| self.active_group());
        if let Some(group) = &group {
            self.show_group(group, cx);
        }
        self.add(PaneDescriptor::browser(url), group.as_deref(), None, false, window, cx);
        self.persist();
    }

    /// A page from the address bar Applets → Web page opened: in place of
    /// that launcher (a new tab if it has closed), as a typed visit.
    pub fn open_typed_in_place(&mut self, url: &str, pane: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.layout.panels.contains_key(pane) {
            self.open_typed_tab(url, None, window, cx);
            return;
        }
        browsing::announce(url, Transition::Typed);
        self.replace_pane(pane, PaneDescriptor::browser(url), window, cx);
    }

    /// A page `opener` opened in a new tab (`BrowserPaneEvent::OpenTab`):
    /// a tab right after it, as in Chrome, shown unless it opens behind
    /// (⌘-click, Open Link in New Tab). Tabs opened behind one after another
    /// keep their order: each goes after the unviewed pages already there.
    pub(super) fn open_opened_tab(&mut self, opener: &str, opened: &OpenedTab, window: &mut Window, cx: &mut Context<Self>) {
        let url = if opened.url.is_empty() { "about:blank" } else { opened.url.as_str() };
        let group = self.layout.group_of(opener).map(|g| g.id.clone());
        // Opened from a chat's tab, or by its action in a tab it was granted: the chat's (`tab_control`).
        let chat = self.opened_tab_chat(opener, cx);
        let id = self.add(PaneDescriptor::browser(url), group.as_deref(), None, opened.background, window, cx);
        if let Some(chat) = chat.as_deref() {
            self.give_web_tab(&id, chat, cx);
        }
        if let Some(group) = group.as_deref()
            && let Some(mut views) = self.layout.group(group).map(|g| g.views.clone())
            && let Some(from) = views.iter().position(|view| view == opener)
            && let Some(at) = views.iter().position(|view| *view == id)
        {
            let tab = views.remove(at);
            let mut after = from + 1;
            if opened.background {
                while after < views.len() && self.recency.rank(&views[after]) == 0 && self.layout.panels.get(&views[after]).is_some_and(|p| p.kind == "browser") {
                    after += 1;
                }
            }
            views.insert(after.min(views.len()), tab);
            if let Some(group) = self.layout.group_mut(group) {
                group.views = views;
            }
        }
        if let Some(tab) = opened.tab {
            if !self.contents.contains_key(&id) {
                self.mount(&id, window, cx);
            }
            if let Some(PaneContent::Browser(browser)) = self.contents.get(&id) {
                browser.update(cx, |browser, _| browser.adopt(tab));
            }
        }
        self.persist();
        cx.notify();
    }

    /// The browser tab opened at `url` (for checks).
    pub fn pane_showing_for_test(&self, url: &str) -> Option<String> {
        self.ordered_panes().into_iter().find(|id| self.layout.panels[id].kind == "browser" && self.layout.panels[id].resource.as_deref() == Some(url))
    }

    /// The number of browser tabs (for checks).
    pub fn browser_tabs_for_test(&self) -> usize {
        self.ordered_panes().into_iter().filter(|id| self.layout.panels[id].kind == "browser").count()
    }

    /// The most recently viewed browser pane's view.
    pub fn recent_browser(&self) -> Option<Entity<crate::browser_pane::BrowserPane>> {
        self.ordered_panes()
            .into_iter()
            .filter(|id| self.layout.panels[id].kind == "browser")
            .max_by_key(|id| self.recency.rank(id))
            .and_then(|id| match self.contents.get(&id) {
                Some(PaneContent::Browser(browser)) => Some(browser.clone()),
                _ => None,
            })
    }

    /// ⇧⌘H.
    fn on_show_history(&mut self, _: &browsing::ShowHistory, window: &mut Window, cx: &mut Context<Self>) {
        self.open_tool("history", Map::new(), None, window, cx);
    }

    /// ⇧⌘O.
    fn on_show_bookmarks(&mut self, _: &browsing::ShowBookmarks, window: &mut Window, cx: &mut Context<Self>) {
        self.open_tool("web-bookmarks", Map::new(), None, window, cx);
    }

    /// ⌘D outside a browser pane (the Bookmarks menu): the most recent page.
    fn on_bookmark_page(&mut self, _: &browsing::BookmarkPage, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(browser) = self.recent_browser() {
            browser.update(cx, |browser, cx| browser.star(window, cx));
        }
    }

    fn on_import(&mut self, _: &browsing::ImportBrowserData, window: &mut Window, cx: &mut Context<Self>) {
        browsing::import_dialog::open(cx.entity().downgrade(), window, cx);
    }

    fn on_clear_history(&mut self, _: &browsing::ClearHistory, window: &mut Window, cx: &mut Context<Self>) {
        browsing::history_view::open_clear_dialog(window, cx);
    }

    /// The browsing actions on the workspace's root element.
    pub(super) fn browsing_actions(root: Stateful<Div>, vault: &std::path::Path, cx: &mut Context<Self>) -> Stateful<Div> {
        browsing::set_workspace(cx.entity().downgrade());
        // The vault's bookmark notes (a no-op unless the vault changed).
        browsing::notes::open_vault(vault, cx);
        root.on_action(cx.listener(Self::on_show_history))
            .on_action(cx.listener(Self::on_show_bookmarks))
            .on_action(cx.listener(Self::on_bookmark_page))
            .on_action(cx.listener(Self::on_import))
            .on_action(cx.listener(Self::on_clear_history))
    }
}
