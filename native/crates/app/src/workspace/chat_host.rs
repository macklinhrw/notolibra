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
        let workspace = cx.entity().downgrade();
        let view = cx.new(|cx| {
            let mut pane = ChatPane::new(vault, &state, window, cx).expect("the chat store opens");
            pane.set_workspace(workspace);
            pane
        });
        let pane = id.to_owned();
        let subscription = cx.subscribe_in(&view, window, move |this, _, event: &ChatEvent, window, cx| this.chat_event(&pane, event, window, cx));
        (PaneContent::Chat(view), vec![subscription])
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

    fn chat_event(&mut self, pane: &str, event: &ChatEvent, window: &mut Window, cx: &mut Context<Self>) {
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
                if let Some(id) = self.open_note(&path, Some(pane), LinkOptions { keep: true, ..Default::default() }, None, false, window, cx) {
                    self.focus_pane(&id, window, cx);
                }
            }
            // Web addresses in a new tab of the app's browser (Macklin,
            // October 20, 2026: "clicking should open in a new tab, not
            // override the existing web tab"), beside the page last viewed,
            // behind it with ⌘; with no page open, a page beside the chat.
            // Wiki links and vault paths resolve from the vault's root, as
            // the conversation note's do.
            ChatEvent::OpenLink { target, options } => {
                let lower = target.to_ascii_lowercase();
                if lower.starts_with("http://") || lower.starts_with("https://") {
                    self.open_chat_web_link(target, options.background, pane, window, cx);
                } else {
                    self.open_link("", target, *options, Some(pane), window, cx);
                }
            }
        }
    }
}
