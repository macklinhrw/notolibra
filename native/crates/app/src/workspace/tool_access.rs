//! What the app tools (`crate::app_tools`, D14) read of the workspace and
//! do in it: every tab with what it shows and has selected, one tab's
//! contents, the web tab the browser tools act on, and showing a note or
//! page to the user beside the chat.

use super::{LinkOptions, PaneContent, PaneWorkspace};
use crate::app_tools::tab_control::{Control, ControlEvent, OWNER_KEY, TabControl};
use gpui_kit::*;
use serde_json::Value;

/// One open tab, as `list_tabs` describes it.
#[derive(Clone, Debug, Default)]
pub struct TabInfo {
    pub id: String,
    pub kind: String,
    pub title: String,
    /// The vault file or web address it shows.
    pub shows: Option<String>,
    /// Its group's position in the layout (1-based), and whether it is the
    /// group's active tab and its group is on screen.
    pub group: usize,
    pub visible: bool,
    pub focused: bool,
    pub unsaved: bool,
    /// Where the reader is, a terminal's folder, and so on.
    pub details: Vec<String>,
    /// What is selected in it, cut short.
    pub selection: Option<String>,
    /// A web tab's or terminal's controller (`app_tools::tab_control`).
    pub control: Option<crate::app_tools::tab_control::Control>,
}

/// A terminal the terminal tools work in (`terminal_tab`).
#[derive(Clone)]
pub struct TerminalTab {
    pub id: String,
    pub pane: Entity<crate::terminal::TerminalPane>,
    pub title: String,
}

/// A web tab the browser tools act on (`web_tab`).
#[derive(Clone)]
pub struct WebTab {
    pub id: String,
    pub pane: Entity<crate::browser_pane::BrowserPane>,
    /// Whether it is its group's active tab, in a group on screen.
    pub visible: bool,
}

/// How `read_tab` reads a tab.
pub enum TabContents {
    /// Text at hand: (heading, text).
    Text(String, String),
    /// A reader tool reads it: (tool, arguments).
    Tool(&'static str, Value),
    /// A web page, read in the page.
    Web(Task<Result<crate::save_page::PageText, String>>),
    /// Nothing readable; why.
    None(String),
}

fn short(text: &str, limit: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    format!("{}…", text.chars().take(limit).collect::<String>())
}

impl PaneWorkspace {
    /// Every tab of the shown workspace, group by group.
    pub fn tab_infos(&self, cx: &App) -> Vec<TabInfo> {
        let visible: Vec<String> = self.layout.visible_groups().iter().map(|g| g.id.clone()).collect();
        let focused = self.active_pane();
        let mut out = Vec::new();
        for (index, group) in self.layout.groups().iter().enumerate() {
            for id in &group.views {
                let Some(pane) = self.pane(id) else { continue };
                let mut info = TabInfo {
                    id: id.clone(),
                    kind: pane.kind.clone(),
                    title: self.title(id).title.to_string(),
                    shows: pane.resource.clone(),
                    group: index + 1,
                    visible: visible.contains(&group.id) && group.active_view.as_deref() == Some(id.as_str()),
                    focused: focused.as_deref() == Some(id.as_str()),
                    ..TabInfo::default()
                };
                self.describe_tab(id, &mut info, cx);
                out.push(info);
            }
        }
        // Minimized tabs (an agent's pages open there): each its own group.
        let shown = self.layout.groups().len();
        for (index, minimized) in self.layout.minimized.iter().enumerate() {
            for id in &minimized.group.views {
                let Some(pane) = self.pane(id) else { continue };
                let mut info = TabInfo {
                    id: id.clone(),
                    kind: pane.kind.clone(),
                    title: self.title(id).title.to_string(),
                    shows: pane.resource.clone(),
                    group: shown + index + 1,
                    ..TabInfo::default()
                };
                info.details.push("minimized (out of sight; the tools work in it as in a shown tab)".into());
                self.describe_tab(id, &mut info, cx);
                out.push(info);
            }
        }
        out
    }

    /// Readies web tab `tab` (as [`Self::web_tab`] names it; without it, the
    /// browser tab `chat` owns that was viewed last) for the browser tools
    /// while it is out of sight (minimized, or behind another tab): a view
    /// never built or unloaded is built and its page started off screen,
    /// and it counts as seen, so it isn't unloaded while an agent works.
    pub fn wake_web_tab(&mut self, tab: Option<&str>, chat: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let id = match tab {
            Some(tab) => self.find_tab(tab.trim()),
            None => chat.and_then(|chat| {
                self.all_panes()
                    .into_iter()
                    .filter(|id| {
                        self.pane(id).is_some_and(|p| p.kind == "browser" && p.state.get(OWNER_KEY).and_then(Value::as_str) == Some(chat))
                    })
                    .max_by_key(|id| self.recency.rank(id))
            }),
        };
        let Some(id) = id.filter(|id| self.pane(id).is_some_and(|p| p.kind == "browser")) else { return };
        if !self.contents.contains_key(&id) {
            self.start_page_off_screen(&id, window, cx);
        }
        self.touch(&id);
    }

    fn describe_tab(&self, id: &str, info: &mut TabInfo, cx: &App) {
        match self.contents.get(id) {
            Some(PaneContent::Note(note)) => {
                let note = note.read(cx);
                info.unsaved = note.chat_text(cx).is_some_and(|(_, dirty)| dirty);
                info.selection = note.chat_selection(cx).and_then(|(text, from, to)| text.get(from..to).map(|s| short(s, 300)));
            }
            Some(PaneContent::Pdf(pdf)) => {
                let pdf = pdf.read(cx);
                let label = pdf.label(pdf.page() as u32).map(|l| format!(" (labelled {l})")).unwrap_or_default();
                info.details.push(format!("page {}{label} of {}", pdf.page(), pdf.page_count()));
                let selected: Vec<String> = pdf.passages().iter().map(|p| p.text.clone()).collect();
                if !selected.is_empty() {
                    info.selection = Some(short(&selected.join(" … "), 300));
                }
            }
            Some(PaneContent::Epub(epub)) => {
                let epub = epub.read(cx);
                if let Some(spread) = epub.current() {
                    let chapter =
                        if spread.info.chapter.is_empty() { String::new() } else { format!("chapter “{}”, ", spread.info.chapter) };
                    info.details.push(format!("{chapter}{}% through", (spread.info.fraction * 100.).round() as i64));
                }
                info.selection = epub.selection().filter(|s| !s.dragging).map(|s| short(&s.text, 300));
            }
            Some(PaneContent::Code(code)) => {
                let code = code.read(cx);
                info.unsaved = code.dirty(cx);
            }
            Some(PaneContent::Browser(browser)) => {
                info.shows = Some(browser.read(cx).page.lock().unwrap().url.clone()).filter(|u| !u.is_empty()).or(info.shows.take());
                info.control = Some(TabControl::of(browser.entity_id(), cx));
            }
            Some(PaneContent::Terminal(view)) => {
                if let Some(terminal) = view.read(cx).terminal() {
                    if let Some(cwd) = terminal.cwd() {
                        info.details.push(format!("in {}", cwd.display()));
                    }
                    match (terminal.exited(), terminal.foreground()) {
                        (Some(code), _) => {
                            info.details.push(format!("its shell exited{}", code.map(|c| format!(" with code {c}")).unwrap_or_default()))
                        }
                        (None, Some((_, program))) => info
                            .details
                            .push(format!("running {}", if program.is_empty() { "a command".to_owned() } else { format!("`{program}`") })),
                        (None, None) => info.details.push("at its prompt".into()),
                    }
                    info.selection = terminal.selection_text().map(|s| short(&s, 300));
                }
                info.control = Some(TabControl::of(view.entity_id(), cx));
            }
            Some(PaneContent::Chat(chat)) => {
                if let Some(thread) = chat.read(cx).thread_id() {
                    info.details.push(format!("chat {thread}"));
                }
            }
            // A web tab or terminal not made yet: its owner, from its state.
            None if info.kind == "browser" || info.kind == "terminal" => {
                let owner = self.pane(id).and_then(|p| p.state.get(OWNER_KEY)).and_then(Value::as_str).map(str::to_owned);
                info.control = Some(Control { owner, granted: None });
            }
            _ => {}
        }
    }

    /// The pane `id` names: a tab id, else a tab showing that path or address.
    pub fn find_tab(&self, id: &str) -> Option<String> {
        let ids = self.all_panes();
        if ids.iter().any(|t| t == id) {
            return Some(id.to_owned());
        }
        ids.into_iter().find(|t| self.pane(t).is_some_and(|p| p.resource.as_deref() == Some(id)))
    }

    /// What `read_tab` reads in tab `id`.
    pub fn tab_contents(&self, id: &str, cx: &App) -> TabContents {
        let Some(pane) = self.pane(id) else { return TabContents::None(format!("There is no tab {id}; list_tabs lists them.")) };
        let path = pane.resource.clone().unwrap_or_default();
        match self.contents.get(id) {
            Some(PaneContent::Note(note)) => match note.read(cx).chat_text(cx) {
                Some((text, dirty)) => TabContents::Text(format!("{path}{}", if dirty { " (with unsaved edits)" } else { "" }), text),
                None => TabContents::None("This note tab shows no note.".into()),
            },
            Some(PaneContent::Code(code)) => {
                let code = code.read(cx);
                match code.document() {
                    Some(document) => TabContents::Text(
                        format!("{path}{}", if code.dirty(cx) { " (with unsaved edits)" } else { "" }),
                        document.read(cx).text().to_string(),
                    ),
                    None => TabContents::None("This Code tab shows no file.".into()),
                }
            }
            Some(PaneContent::Pdf(_)) => TabContents::Tool("read_pdf", serde_json::json!({ "path": path })),
            Some(PaneContent::Epub(_)) => TabContents::Tool("read_book", serde_json::json!({ "path": path })),
            Some(PaneContent::Browser(browser)) => TabContents::Web(crate::save_page::read_page(browser.read(cx), cx)),
            Some(PaneContent::Terminal(terminal)) => match terminal.read(cx).terminal() {
                Some(terminal) => {
                    let lines = terminal.text();
                    let kept = &lines[lines.len().saturating_sub(crate::chat::records::TERMINAL_LINES)..];
                    TabContents::Text(format!("terminal “{}”, its last {} lines", self.title(id).title, kept.len()), kept.join("\n"))
                }
                None => TabContents::None("This terminal has no shell.".into()),
            },
            Some(PaneContent::Organize(_)) if pane.kind == "tasks" || pane.kind == "schedule" => {
                TabContents::Tool("tasks_schedule", serde_json::json!({}))
            }
            _ => TabContents::None(format!("A {} tab has no contents to read; list_tabs describes it.", pane.kind)),
        }
    }

    /// The web tab `tab` names (its id, or the address it was opened at or
    /// shows now), else the focused tab when it is a web page, else the
    /// most recently viewed web tab. Why there is none, for the agent.
    pub fn web_tab(&self, tab: Option<&str>, cx: &App) -> Result<WebTab, String> {
        let browser = |id: &str| match self.contents.get(id) {
            Some(PaneContent::Browser(browser)) => Some(browser.clone()),
            _ => None,
        };
        let id = match tab {
            Some(tab) => {
                let tab = tab.trim();
                let id = self.find_tab(tab).or_else(|| {
                    let bare = tab.trim_end_matches('/');
                    self.all_panes()
                        .into_iter()
                        .find(|id| browser(id).is_some_and(|b| b.read(cx).page.lock().unwrap().url.trim_end_matches('/') == bare))
                });
                let Some(id) = id else {
                    return Err(format!("There is no tab {tab}; list_tabs lists them (web pages are “browser” tabs)."));
                };
                if self.pane(&id).is_some_and(|p| p.kind != "browser") {
                    return Err(format!("Tab {tab} isn't a web page; list_tabs lists the “browser” tabs."));
                }
                id
            }
            None => match self
                .active_pane()
                .filter(|id| self.pane(id).is_some_and(|p| p.kind == "browser"))
                .or_else(|| self.recent_browser_pane())
            {
                Some(id) => id,
                None => return Err("No web page is open. browse opens one.".into()),
            },
        };
        let Some(pane) = browser(&id) else {
            return Err(format!("Web tab {id} hasn't loaded yet; browse with `tab` set to it, or show it first."));
        };
        let visible = self.layout.group_of(&id).is_some_and(|group| {
            group.active_view.as_deref() == Some(id.as_str()) && self.layout.visible_groups().iter().any(|g| g.id == group.id)
        });
        Ok(WebTab { id, pane, visible })
    }

    /// The web tab an acting tool (a click, typing, scrolling, a
    /// navigation) works in for `chat`, and the one check of whether it may
    /// (`tab_control::refusal`). `tab` as for [`Self::web_tab`]; without it,
    /// the tab the chat controls that is focused or was viewed last, else
    /// `web_tab`'s default (refused unless granted). The developer screen
    /// (`chat` is `None`) may act in any tab.
    pub fn acting_web_tab(&self, tab: Option<&str>, chat: Option<&str>, cx: &App) -> Result<WebTab, String> {
        let Some(chat) = chat else { return self.web_tab(tab, cx) };
        let tab = match tab {
            Some(tab) => self.web_tab(Some(tab), cx)?,
            None => match self.chat_web_tab(chat, cx) {
                Some(id) => self.web_tab(Some(&id), cx)?,
                None => self.web_tab(None, cx)?,
            },
        };
        let control = TabControl::of(tab.pane.entity_id(), cx);
        let title = tab.pane.read(cx).title.to_string();
        let vault = crate::appearance::vault(cx).map(|v| v.to_owned());
        match crate::app_tools::tab_control::refusal(&control, chat, &tab.id, &title, |other| {
            crate::app_tools::tab_control::chat_title(vault.as_deref(), other, cx)
        }) {
            Some(why) => Err(why),
            None => {
                crate::app_tools::tab_control::note_acting(tab.pane.entity_id(), chat);
                Ok(tab)
            }
        }
    }

    /// The tab a browser tool called without `tab` works in, when not
    /// [`Self::web_tab`]'s default: unless the user is on a web tab, the
    /// calling chat's own tab (its pages open minimized, never viewed, so
    /// "viewed last" would pass them by), or for the developer screen the
    /// tab its tools opened last.
    pub fn default_tool_tab(&self, chat: Option<&str>, cx: &App) -> Option<String> {
        if self.active_pane().is_some_and(|id| self.pane(&id).is_some_and(|p| p.kind == "browser")) {
            return None;
        }
        match chat {
            Some(chat) => self.chat_web_tab(chat, cx),
            None => self.tools_tab.clone().filter(|id| self.pane(id).is_some()),
        }
    }

    /// The web tab `chat` controls that is focused, else the one of them
    /// viewed last.
    fn chat_web_tab(&self, chat: &str, cx: &App) -> Option<String> {
        let controls =
            |id: &String| matches!(self.contents.get(id), Some(PaneContent::Browser(b)) if TabControl::of(b.entity_id(), cx).lets(chat));
        if let Some(focused) = self.active_pane().filter(|id| controls(id)) {
            return Some(focused);
        }
        self.all_panes().into_iter().filter(|id| controls(id)).max_by_key(|id| self.recency.rank(id))
    }

    /// Whether `tab` names a terminal: its id, or its title.
    pub fn is_terminal_tab(&self, tab: &str) -> bool {
        self.find_terminal(tab).is_some()
    }

    /// The terminal tab `tab` names: its id, else a terminal titled so (ignoring case).
    fn find_terminal(&self, tab: &str) -> Option<String> {
        let tab = tab.trim();
        let terminals: Vec<String> =
            self.ordered_panes().into_iter().filter(|id| self.pane(id).is_some_and(|p| p.kind == "terminal")).collect();
        terminals
            .iter()
            .find(|id| id.as_str() == tab)
            .or_else(|| terminals.iter().find(|id| self.title(id).title.to_lowercase() == tab.to_lowercase()))
            .cloned()
    }

    /// The terminal `tab` names (its id or title), else the focused tab when
    /// it is a terminal, else the terminal viewed last. Why there is none,
    /// for the agent.
    pub fn terminal_tab(&self, tab: Option<&str>, _cx: &App) -> Result<TerminalTab, String> {
        let id = match tab {
            Some(tab) => match self.find_terminal(tab) {
                Some(id) => id,
                None if self.find_tab(tab).is_some() => {
                    return Err(format!("Tab {tab} isn't a terminal; list_tabs lists the “terminal” tabs."));
                }
                None => return Err(format!("There is no terminal {tab}; list_tabs lists the “terminal” tabs.")),
            },
            None => {
                let terminal = |id: &String| self.pane(id).is_some_and(|p| p.kind == "terminal");
                match self
                    .active_pane()
                    .filter(terminal)
                    .or_else(|| self.ordered_panes().into_iter().filter(terminal).max_by_key(|id| self.recency.rank(id)))
                {
                    Some(id) => id,
                    None => return Err("No terminal is open.".into()),
                }
            }
        };
        let Some(pane) = self.terminal(&id) else {
            return Err(format!(
                "Terminal {id} hasn't started yet (its tab hasn't been shown since the app started); ask the user to show it, or open your own with open_terminal."
            ));
        };
        let title = self.title(&id).title.to_string();
        Ok(TerminalTab { id, pane, title })
    }

    /// The terminal the terminal tools that act (running a command, keys,
    /// closing) work in for `chat`, and the one check of whether it may
    /// (`tab_control::terminal_refusal`). Without `tab`, the terminal the
    /// chat controls that is focused or was viewed last, else
    /// `terminal_tab`'s default (refused unless granted). The developer
    /// screen (`chat` is `None`) may act in any terminal.
    pub fn acting_terminal(&self, tab: Option<&str>, chat: Option<&str>, cx: &App) -> Result<TerminalTab, String> {
        let Some(chat) = chat else { return self.terminal_tab(tab, cx) };
        let tab = match tab {
            Some(tab) => self.terminal_tab(Some(tab), cx)?,
            None => {
                let controls = |id: &String| matches!(self.contents.get(id), Some(PaneContent::Terminal(t)) if TabControl::of(t.entity_id(), cx).lets(chat));
                let own = self
                    .active_pane()
                    .filter(|id| controls(id))
                    .or_else(|| self.ordered_panes().into_iter().filter(|id| controls(id)).max_by_key(|id| self.recency.rank(id)));
                self.terminal_tab(own.as_deref(), cx)?
            }
        };
        let control = TabControl::of(tab.pane.entity_id(), cx);
        let vault = crate::appearance::vault(cx).map(|v| v.to_owned());
        match crate::app_tools::tab_control::terminal_refusal(&control, chat, &tab.id, &tab.title, |other| {
            crate::app_tools::tab_control::chat_title(vault.as_deref(), other, cx)
        }) {
            Some(why) => Err(why),
            None => {
                crate::app_tools::tab_control::note_acting(tab.pane.entity_id(), chat);
                Ok(tab)
            }
        }
    }

    /// A new terminal for `chat` (`open_terminal`): a tab in the group of
    /// the terminal viewed last, else below the documents, as the Terminal
    /// applet opens one, starting in `cwd`, titled `title`, the chat's
    /// (`tab_control`, kept in its state with `because`, which its strip
    /// shows). It comes on screen without taking the keyboard from where
    /// the user is; its view, and its shell, start with the next frame.
    pub fn open_terminal_for_chat(
        &mut self,
        cwd: &std::path::Path,
        title: Option<&str>,
        because: Option<&str>,
        chat: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> String {
        let mut state = self.terminal_state();
        state.insert(crate::app_tools::terminal::CWD_KEY.into(), Value::String(cwd.to_string_lossy().into_owned()));
        if let Some(title) = title {
            state.insert("label".into(), Value::String(title.to_owned()));
        }
        if let Some(chat) = chat {
            state.insert(OWNER_KEY.into(), Value::String(chat.to_owned()));
        }
        if let Some(because) = because {
            state.insert(crate::app_tools::terminal::BECAUSE_KEY.into(), Value::String(because.to_owned()));
        }
        let mut pane = pane_layout::layout::PaneDescriptor::new("terminal");
        pane.state = state;
        let recent = self
            .ordered_panes()
            .into_iter()
            .filter(|id| self.pane(id).is_some_and(|p| p.kind == "terminal"))
            .max_by_key(|id| self.recency.rank(id));
        let id = match recent.and_then(|id| self.layout.group_of(&id).map(|g| g.id.clone())) {
            Some(group) => {
                if self.hidden_by_maximize(&group) {
                    self.maximized = None;
                }
                self.show_group(&group, cx);
                self.add(pane, Some(&group), None, true, window, cx)
            }
            None => {
                let origin = chat.and_then(|chat| {
                    self.ordered_panes().into_iter().find(|id| self.chat_view(id).is_some_and(|v| v.read(cx).thread_id() == Some(chat)))
                });
                self.maximized = None;
                let group = self.document_group(origin.as_deref()).or_else(|| self.active_group());
                let id = self.add(pane, group.as_deref(), group.as_ref().map(|_| pane_layout::geometry::Edge::Bottom), true, window, cx);
                let added = self.layout.group_of(&id).map(|g| g.id.clone());
                self.record_split(added, group.as_deref());
                id
            }
        };
        // On screen in its group, the active group and the keyboard unchanged.
        self.show_tab_quietly(&id, window, cx);
        self.persist();
        id
    }

    /// Opens `url` in a new web tab for `chat` without taking the user from
    /// what they see (`open_page_behind`: a minimized tab, listed in the
    /// ribbon's Minimized tabs); the new tab's id. Macklin, November 1,
    /// 2026: an agent's new page shouldn't pull them away from their tab.
    /// The tab is `chat`'s (`tab_control`), kept in its state.
    pub fn open_web_for_chat(&mut self, url: &str, chat: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let id = self.open_page_behind(url, window, cx);
        match chat {
            Some(chat) => self.give_web_tab(&id, chat, cx),
            None => self.tools_tab = Some(id.clone()),
        }
        Some(id)
    }

    /// Brings tab `id` on screen in its group (`hand_over_tab`), leaving the
    /// active group and the keyboard focus where the user has them.
    pub fn show_tab_quietly(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // A minimized tab (an agent's page) comes back first, as Minimized
        // tabs would bring it, without the keyboard.
        if let Some(minimized) = self.minimized_group_of(id) {
            self.restore_minimized_quietly(&minimized, window, cx);
        }
        let Some(group) = self.layout.group_of(id).map(|g| g.id.clone()) else { return };
        if self.hidden_by_maximize(&group) {
            self.maximized = None;
        }
        self.show_group(&group, cx);
        if let Some(g) = self.layout.group_mut(&group)
            && g.active_view.as_deref() != Some(id)
        {
            g.active_view = Some(id.to_owned());
            self.recency.viewed(id);
        }
        self.prepare_contents(window, cx);
        self.persist();
        cx.notify();
    }

    /// Makes web tab `id` `chat`'s: in its state, and its controller once
    /// its view is made.
    pub(super) fn give_web_tab(&mut self, id: &str, chat: &str, cx: &mut Context<Self>) {
        if let Some(pane) = self.layout.panels.get_mut(id) {
            pane.state.insert(OWNER_KEY.into(), Value::String(chat.to_owned()));
            self.persist();
        }
        if let Some(PaneContent::Browser(browser)) = self.contents.get(id) {
            let pane = browser.entity_id();
            TabControl::entity(cx).update(cx, |control, cx| control.set_owner(pane, Some(chat.to_owned()), cx));
        }
    }

    /// The chat a tab the page in tab `opener` opened belongs to (`tab_control::opened_from`).
    pub(super) fn opened_tab_chat(&self, opener: &str, cx: &App) -> Option<String> {
        let Some(PaneContent::Browser(browser)) = self.contents.get(opener) else { return None };
        let pane = browser.entity_id();
        crate::app_tools::tab_control::opened_from(pane, &TabControl::of(pane, cx))
    }

    /// A web tab's or terminal's view was made: its owner comes from the pane's state, the
    /// view redraws when controllers change (its strip), and owner changes
    /// made on the tab (Take over) are kept in the state.
    pub(super) fn watch_tab_control<T: 'static>(
        &mut self,
        view: &Entity<T>,
        state: &serde_json::Map<String, Value>,
        cx: &mut Context<Self>,
    ) -> Subscription {
        let control = TabControl::entity(cx);
        let entity = view.entity_id();
        let owner = state.get(OWNER_KEY).and_then(Value::as_str).map(str::to_owned);
        control.update(cx, |control, _| control.restore(entity, owner));
        view.update(cx, |_, cx| cx.observe(&control, |_, _, cx| cx.notify()).detach());
        cx.subscribe(&control, move |this, _, event: &ControlEvent, _| {
            let ControlEvent::Owner { pane, owner } = event;
            if *pane != entity {
                return;
            }
            let id = this
                .contents
                .iter()
                .find(|(_, c)| {
                    matches!(c, PaneContent::Browser(b) if b.entity_id() == entity)
                        || matches!(c, PaneContent::Terminal(t) if t.entity_id() == entity)
                })
                .map(|(id, _)| id.clone());
            if let Some(descriptor) = id.and_then(|id| this.layout.panels.get_mut(&id)) {
                match owner {
                    Some(owner) => descriptor.state.insert(OWNER_KEY.into(), Value::String(owner.clone())),
                    None => {
                        // Taken over: the chat's reason for a terminal goes too.
                        descriptor.state.remove(crate::app_tools::terminal::BECAUSE_KEY);
                        descriptor.state.remove(OWNER_KEY)
                    }
                };
                this.persist();
            }
        })
    }

    /// Shows a vault file (with a heading, block or `#page=` fragment) or a
    /// web address beside the chat's pane (`open_in_app`).
    pub fn show_for_chat(&mut self, target: &str, chat: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let origin = chat.and_then(|chat| {
            self.ordered_panes().into_iter().find(|id| self.chat_view(id).is_some_and(|v| v.read(cx).thread_id() == Some(chat)))
        });
        if target.starts_with("http://") || target.starts_with("https://") {
            self.open_url(target, origin.as_deref(), window, cx);
            return;
        }
        self.open_link("", target, LinkOptions { side: origin.is_some(), keep: true, ..Default::default() }, origin.as_deref(), window, cx);
    }

    /// Opens a vault file beside `chat`'s tab as Files would (a PDF in the
    /// PDF reader, a book in the book reader, a note or code file in its
    /// editor), straight from its path, so a file just written opens before
    /// the index has it (`download_file`'s `open`). Whether it opened.
    pub fn open_file_for_chat(&mut self, relative: &str, chat: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let origin = chat.and_then(|chat| {
            self.ordered_panes().into_iter().find(|id| self.chat_view(id).is_some_and(|v| v.read(cx).thread_id() == Some(chat)))
        });
        let path = self.vault.join(relative);
        self.open_note_at(
            &path,
            origin.as_deref(),
            LinkOptions { side: origin.is_some(), keep: true, ..Default::default() },
            None,
            false,
            window,
            cx,
        )
        .is_some()
    }
}
