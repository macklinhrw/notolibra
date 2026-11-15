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
    pub(super) fn mount_browsing(
        &mut self,
        id: &str,
        kind: &str,
        state: &Map<String, Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(ToolView, Vec<Subscription>)> {
        let pane_id = id.to_owned();
        let tool_pane = id.to_owned();
        let mut subscriptions = Vec::new();
        let on_browsing = move |this: &mut PaneWorkspace, event: &BrowsingEvent, window: &mut Window, cx: &mut Context<PaneWorkspace>| {
            this.browsing_event(&pane_id, event, window, cx)
        };
        let on_tool = move |this: &mut PaneWorkspace, event: &ToolEvent, window: &mut Window, cx: &mut Context<PaneWorkspace>| {
            this.tool_event(&tool_pane, event, window, cx)
        };
        let view = match kind {
            "history" => {
                let view = cx.new(|cx| browsing::history_view::HistoryView::new(state, window, cx));
                subscriptions.push(
                    cx.subscribe_in(&view, window, move |this, _, event: &BrowsingEvent, window, cx| on_browsing(this, event, window, cx)),
                );
                subscriptions
                    .push(cx.subscribe_in(&view, window, move |this, _, event: &ToolEvent, window, cx| on_tool(this, event, window, cx)));
                ToolView::History(view)
            }
            "web-bookmarks" => {
                let view = cx.new(|cx| browsing::bookmarks_view::BookmarksView::new(state, window, cx));
                subscriptions.push(
                    cx.subscribe_in(&view, window, move |this, _, event: &BrowsingEvent, window, cx| on_browsing(this, event, window, cx)),
                );
                subscriptions
                    .push(cx.subscribe_in(&view, window, move |this, _, event: &ToolEvent, window, cx| on_tool(this, event, window, cx)));
                ToolView::WebBookmarks(view)
            }
            "bookmarks-browser" => {
                let view = cx.new(|cx| browsing::bookmarks_browser::BookmarksBrowser::new(state, window, cx));
                subscriptions.push(
                    cx.subscribe_in(&view, window, move |this, _, event: &BrowsingEvent, window, cx| on_browsing(this, event, window, cx)),
                );
                subscriptions
                    .push(cx.subscribe_in(&view, window, move |this, _, event: &ToolEvent, window, cx| on_tool(this, event, window, cx)));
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
                while after < views.len()
                    && self.recency.rank(&views[after]) == 0
                    && self.layout.panels.get(&views[after]).is_some_and(|p| p.kind == "browser")
                {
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
        self.all_panes()
            .into_iter()
            .find(|id| self.layout.panels[id].kind == "browser" && self.layout.panels[id].resource.as_deref() == Some(url))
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
        crate::browser_import::open(cx.entity().downgrade(), window, cx);
    }

    fn on_clear_history(&mut self, _: &browsing::ClearHistory, window: &mut Window, cx: &mut Context<Self>) {
        browsing::history_view::open_clear_dialog(window, cx);
    }

    /// The browsing actions on the workspace's root element.
    pub(super) fn browsing_actions(root: Stateful<Div>, vault: &std::path::Path, cx: &mut Context<Self>) -> Stateful<Div> {
        let entity = cx.entity().downgrade();
        crate::host::set_current(|| crate::host::Host::new(super::WorkspaceHandle(entity.clone())), entity.entity_id());
        // The vault's bookmark notes (a no-op unless the vault changed).
        browsing::notes::open_vault(vault, cx);
        root.on_action(cx.listener(Self::on_show_history))
            .on_action(cx.listener(Self::on_show_bookmarks))
            .on_action(cx.listener(Self::on_bookmark_page))
            .on_action(cx.listener(Self::on_import))
            .on_action(cx.listener(Self::on_clear_history))
    }
}

impl PaneWorkspace {
    /// An explainer's link clicked in browser tab `pane` (`BrowserPaneEvent::Explainer`):
    /// a wiki link opens as a note's link does, from the explainer's place in
    /// the vault; a quiz link opens Learn on the skill's quiz.
    pub(super) fn explainer_request(&mut self, pane: &str, request: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(request) = serde_json::from_str::<Value>(request) else { return };
        let page = request["page"].as_str().unwrap_or_default();
        let Some(from) = std::path::Path::new(page).strip_prefix(&self.vault).ok().map(|p| p.to_string_lossy().into_owned()) else {
            self.show_status("This page isn't in the vault, so its links can't open notes.", cx);
            return;
        };
        if let Some(target) = request["link"].as_str() {
            self.open_link(&from, target, super::LinkOptions { keep: true, ..super::LinkOptions::default() }, Some(pane), window, cx);
        } else if let Some(tutor) = request.get("tutor").filter(|t| t.is_object()) {
            self.explainer_to_tutor(pane, &from, tutor, window, cx);
        } else if let Some(skill) = request["quiz"].as_str()
            && let Some(id) = self.open_tool("learn", Map::new(), Some(pane), window, cx)
            && let Some(view) = self.learn_view(&id)
        {
            view.update(cx, |learn, cx| learn.open_skill_quiz(skill, &from, window, cx));
        }
    }
}

impl PaneWorkspace {
    /// Add to Tutor from an explainer in the app's browser (`browser.js`'s
    /// toolbar): the selection as a quote chip naming the explainer and its
    /// place, in a Tutor pane on the explainer's lesson beside the tab.
    fn explainer_to_tutor(&mut self, pane: &str, from: &str, tutor: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let text = tutor["text"].as_str().unwrap_or("").trim().to_owned();
        if text.is_empty() {
            return;
        }
        // The deepest lesson folder holding the page.
        let library = learn::library::Library::scan(&self.vault, chrono::Local::now().date_naive());
        let lesson = library
            .lessons
            .iter()
            .filter(|l| l.lesson.path.rsplit_once('/').is_some_and(|(folder, _)| from.starts_with(&format!("{folder}/"))))
            .max_by_key(|l| l.lesson.path.len())
            .map(|l| l.lesson.clone());
        let Some(lesson) = lesson else {
            self.show_status("This explainer isn't in a lesson, so it has no tutor.", cx);
            return;
        };
        let section = tutor["section"]
            .as_object()
            .and_then(|s| Some((s.get("number")?.as_u64()? as usize, s.get("title").and_then(Value::as_str).unwrap_or("").to_owned())));
        let location = crate::learn::explainer::select::Location {
            section,
            figure: tutor["figure"].as_str().map(str::to_owned).filter(|f| !f.is_empty()),
            kind: block_kind(tutor["kind"].as_str().unwrap_or("")),
        };
        let selected = crate::learn::explainer::select::Selected { text, start: location.clone(), end: location };
        let fallback = from.rsplit('/').next().unwrap_or(from).trim_end_matches(".html").to_owned();
        let title = tutor["title"].as_str().filter(|t| !t.trim().is_empty()).map(str::to_owned).unwrap_or(fallback);
        let Some(record) = crate::learn::agents::explainer_record(from, &title, Some((&lesson.path, &lesson.title)), &selected) else {
            return;
        };
        self.open_tutor(&lesson.path, None, vec![record], Some(pane), window, cx);
    }
}

/// The kinds of block the page's toolbar names, as the native view names them.
fn block_kind(kind: &str) -> &'static str {
    match kind {
        "heading" => "heading",
        "item" => "item",
        "caption" => "caption",
        "cell" => "cell",
        "code" => "code",
        _ => "paragraph",
    }
}
