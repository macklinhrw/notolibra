//! The Chat applet in the workspace (`crate::chat`): the `chat` pane kind,
//! opened beside the documents as Electron docks it (`tools_host`), its
//! chosen chat saved with the layout (`threadId`), and conversation notes
//! opened beside it.

use super::{LinkOptions, PaneContent, PaneWorkspace};
use crate::chat::{ChatEvent, ChatPane};
use gpui_kit::*;

impl PaneWorkspace {
    /// A Chat pane's view, from its descriptor.
    pub(super) fn mount_chat(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> (PaneContent, Vec<Subscription>) {
        let state = self.layout.panels.get(id).map(|p| p.state.clone()).unwrap_or_default();
        let vault = self.vault.clone();
        let workspace = super::chat_workspace(cx.entity().downgrade());
        let view = cx.new(|cx| ChatPane::new(vault, Some(workspace), &state, window, cx).expect("the chat store opens"));
        crate::host::register(crate::host::Host::new(super::WorkspaceHandle(cx.entity().downgrade())), window.window_handle());
        let pane = id.to_owned();
        let subscription =
            cx.subscribe_in(&view, window, move |this, _, event: &ChatEvent, window, cx| this.chat_event(&pane, event, window, cx));
        (PaneContent::Chat(view), vec![subscription])
    }

    /// The Usage page from anywhere in the workspace (⌥⌘U, the palette): a
    /// chat opened from it comes up as [`Self::open_chat`] brings it.
    pub fn open_usage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hub = crate::chat::hub(&self.vault, cx);
        let workspace = cx.entity().downgrade();
        let opener: std::rc::Rc<dyn Fn(String, &mut Window, &mut App)> = std::rc::Rc::new(move |id, window, cx| {
            let _ = workspace.update(cx, |this, cx| this.open_chat(&id, window, cx));
        });
        crate::chat::usage_page::open(hub, opener, window, cx);
    }

    /// Closes a mounted pane's view and builds it again from its
    /// descriptor, as reopening the layout would (verification runs).
    pub fn reload_pane_for_test(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.contents.contains_key(id) {
            return false;
        }
        self.unload(id, cx);
        self.mount(id, window, cx);
        cx.notify();
        true
    }

    /// Whether a visible pane shows chat `thread` (notifications skip it).
    pub fn shows_chat(&self, thread: &str, cx: &App) -> bool {
        self.layout
            .visible_groups()
            .iter()
            .filter_map(|g| g.active_view.as_deref())
            .filter_map(|id| self.chat_view(id))
            .any(|view| view.read(cx).thread_id() == Some(thread))
    }

    /// Brings chat `thread` up: the pane showing it, else the chat pane
    /// used last, else a new one.
    pub fn open_chat(&mut self, thread: &str, window: &mut Window, cx: &mut Context<Self>) {
        let chats: Vec<String> = self.ordered_panes().into_iter().filter(|id| self.chat_view(id).is_some()).collect();
        let showing = chats.iter().find(|id| self.chat_view(id).is_some_and(|v| v.read(cx).thread_id() == Some(thread))).cloned();
        let pane = showing.or_else(|| chats.iter().max_by_key(|id| self.recency.rank(id)).cloned());
        match pane {
            Some(id) => {
                if let Some(view) = self.chat_view(&id) {
                    let thread = thread.to_owned();
                    view.update(cx, |view, cx| {
                        if view.thread_id() != Some(thread.as_str()) {
                            view.open_thread(Some(thread), cx);
                        }
                    });
                }
                self.activate(&id, false, window, cx);
                self.focus_pane(&id, window, cx);
            }
            None => {
                let mut state = serde_json::Map::new();
                state.insert("threadId".into(), serde_json::Value::String(thread.to_owned()));
                self.open_tool("chat", state, None, window, cx);
            }
        }
    }

    /// Follows a chat or message link (`brain-chat:`, `brain-chat-message:`,
    /// from a chat, a note or the palette): the chat comes up as
    /// [`Self::open_chat`] brings it, at the message, a cited passage marked.
    /// A link naming only the message (Electron's) finds its chat through
    /// the search index. `false`: not such a link.
    pub fn open_chat_link(&mut self, href: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(link) = chat_model::links::parse(href) else { return false };
        let (message, mark) = match &link {
            chat_model::links::ChatLink::Chat { .. } => (None, None),
            chat_model::links::ChatLink::Message { message, quote, .. } => (Some(message.clone()), quote.clone()),
        };
        match link.thread() {
            Some(thread) => self.reveal_chat(thread, message, mark, window, cx),
            None => {
                let Some(index) = crate::chat::search::index(&self.vault, cx) else { return true };
                let wanted = message.clone().unwrap_or_default();
                let task = cx.background_executor().spawn(async move { index.locate_blocking(&wanted, std::time::Duration::from_secs(5)) });
                cx.spawn_in(window, async move |this, cx| {
                    let found = task.await;
                    let _ = this.update_in(cx, |this, window, cx| match found {
                        Some(thread) => this.reveal_chat(&thread, message, mark, window, cx),
                        None => this.show_status("That message isn't in any chat here.".to_owned(), cx),
                    });
                })
                .detach();
            }
        }
        true
    }

    fn reveal_chat(&mut self, thread: &str, message: Option<String>, mark: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_chat(thread, window, cx);
        let showing =
            self.ordered_panes().into_iter().filter_map(|id| self.chat_view(&id)).find(|v| v.read(cx).thread_id() == Some(thread));
        match showing {
            Some(view) => view.update(cx, |view, cx| view.reveal(thread, message, mark, cx)),
            None => self.show_status("That chat isn't here any more.".to_owned(), cx),
        }
    }

    pub fn chat_view(&self, id: &str) -> Option<Entity<ChatPane>> {
        match self.contents.get(id) {
            Some(PaneContent::Chat(view)) => Some(view.clone()),
            _ => None,
        }
    }

    fn open_chat_web_link(&mut self, url: &str, background: bool, pane: &str, window: &mut Window, cx: &mut Context<Self>) {
        let browser_group = self
            .ordered_panes()
            .into_iter()
            .filter(|id| self.layout.panels[id].kind == "browser")
            .max_by_key(|id| self.recency.rank(id))
            .and_then(|id| self.layout.group_of(&id).map(|g| g.id.clone()));
        let Some(group) = browser_group else {
            crate::browsing::announce(url, browser_data::Transition::Link);
            self.open_url(url, Some(pane), window, cx);
            return;
        };
        crate::browsing::announce(url, browser_data::Transition::Link);
        if !background {
            self.show_group(&group, cx);
        }
        self.add(pane_layout::layout::PaneDescriptor::browser(url), Some(&group), None, background, window, cx);
        self.persist();
    }

    /// Follows a link in a chat: a chat or message link opens the chat; a web
    /// address a new tab of the app's browser; anything else, read as
    /// `chat::links::agent_target` (an agent's absolute path, `path:line`), as
    /// a vault link from the vault's root, as the conversation note's are.
    fn open_chat_reference(&mut self, target: &str, options: LinkOptions, pane: &str, window: &mut Window, cx: &mut Context<Self>) {
        let lower = target.to_ascii_lowercase();
        if self.open_chat_link(target, window, cx) {
            // A chat or message link (`crate::chat::links`).
        } else if lower.starts_with("http://") || lower.starts_with("https://") {
            self.open_chat_web_link(target, options.background, pane, window, cx);
        } else {
            let target = crate::chat::links::agent_target(target, &self.vault.clone());
            self.open_link("", &target, options, Some(pane), window, cx);
        }
    }

    pub(super) fn chat_event(&mut self, pane: &str, event: &ChatEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            ChatEvent::State(patch) => {
                if let Some(descriptor) = self.layout.panels.get_mut(pane) {
                    for (key, value) in patch {
                        if value.is_null() {
                            descriptor.state.remove(key);
                        } else {
                            descriptor.state.insert(key.clone(), value.clone());
                        }
                    }
                    self.persist();
                }
            }
            ChatEvent::OpenNote(path) => {
                let path = self.vault.join(path);
                if let Some(id) =
                    self.open_note(&path, Some(pane), LinkOptions { keep: true, ..Default::default() }, None, false, window, cx)
                {
                    self.focus_pane(&id, window, cx);
                }
            }
            // Web addresses in a new tab of the app's browser (Macklin,
            // October 20, 2026: "clicking should open in a new tab, not
            // override the existing web tab"), beside the page last viewed,
            // behind it with ⌘; with no page open, a page beside the chat.
            // Wiki links and vault paths resolve from the vault's root, as
            // the conversation note's do.
            ChatEvent::OpenLink { target, options } => self.open_chat_reference(target, *options, pane, window, cx),
            // A file's place in Files or Finder, as a note's link menu shows it.
            ChatEvent::Reveal { path, place } => {
                let path = self.vault.join(path);
                self.reveal_path(&path, *place, window, cx);
            }
            // A link's menu row; an agent's absolute path or `path:line` reads as a vault link.
            ChatEvent::LinkAction { target, action } => {
                use crate::file_actions::LinkAction;
                match action {
                    LinkAction::Open => self.open_chat_reference(target, LinkOptions::default(), pane, window, cx),
                    LinkAction::OpenBeside => {
                        self.open_chat_reference(target, LinkOptions { side: true, ..Default::default() }, pane, window, cx)
                    }
                    LinkAction::OpenInNewTab => {
                        self.open_chat_reference(target, LinkOptions { keep: true, ..Default::default() }, pane, window, cx)
                    }
                    LinkAction::CopyLink => crate::app_clipboard::write_text(target.clone(), cx),
                    _ => {
                        let target = crate::chat::links::agent_target(target, &self.vault.clone());
                        self.link_action("", &target, *action, Some(pane), window, cx);
                    }
                }
            }
            // Only embedded panes ask; the Chat applet's make their own.
            ChatEvent::NewChat => {}
        }
    }
}
