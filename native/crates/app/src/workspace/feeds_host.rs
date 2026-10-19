//! The Feeds and Piano applets in the workspace (`crate::feeds`,
//! `crate::piano`): the `feeds` and `piano` pane kinds, opened among the
//! documents as `openTool` places full-size applets, and what they ask of
//! the workspace: their state saved with the layout, web links in the
//! app's browser (mail links in the mail app), notes opened kept.

use super::{LinkOptions, PaneContent, PaneWorkspace};
use crate::feeds::{FeedsEvent, FeedsPane};
use crate::piano::PianoPane;
use crate::piano::pane::PianoEvent;
use gpui_kit::*;
use serde_json::{Map, Value};

impl PaneWorkspace {
    /// A Feeds pane's view, from its descriptor.
    pub(super) fn mount_feeds(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> (PaneContent, Vec<Subscription>) {
        let state = self.layout.panels.get(id).map(|p| p.state.clone()).unwrap_or_default();
        let view = cx.new(|cx| FeedsPane::new(&state, window, cx));
        let pane = id.to_owned();
        let subscription = cx.subscribe_in(&view, window, move |this, _, event: &FeedsEvent, window, cx| this.feeds_event(&pane, event, window, cx));
        (PaneContent::Feeds(view), vec![subscription])
    }

    /// A Piano pane's view.
    pub(super) fn mount_piano(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> (PaneContent, Vec<Subscription>) {
        let view = cx.new(PianoPane::new);
        let pane = id.to_owned();
        let subscription = cx.subscribe_in(&view, window, move |this, _, event: &PianoEvent, window, cx| match event {
            PianoEvent::OpenNote(path) => this.open_applet_note(&pane, path, window, cx),
        });
        (PaneContent::Piano(view), vec![subscription])
    }

    pub fn feeds_view(&self, id: &str) -> Option<Entity<FeedsPane>> {
        match self.contents.get(id) {
            Some(PaneContent::Feeds(view)) => Some(view.clone()),
            _ => None,
        }
    }

    pub fn piano_view(&self, id: &str) -> Option<Entity<PianoPane>> {
        match self.contents.get(id) {
            Some(PaneContent::Piano(view)) => Some(view.clone()),
            _ => None,
        }
    }

    /// Unloads a hidden Feeds or Piano tab now, as the minute check would
    /// after its time; whether it could (verification runs).
    pub fn unload_for_test(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        if !self.can_unload(id, cx) {
            return false;
        }
        self.unload(id, cx);
        true
    }

    /// Whether a pane's view is built (verification runs).
    pub fn mounted_for_test(&self, id: &str) -> bool {
        self.contents.contains_key(id)
    }

    /// `openTool`'s state for a Feeds pane already open.
    pub(super) fn patch_feeds(&mut self, id: &str, state: &Map<String, Value>, cx: &mut Context<Self>) {
        if let Some(view) = self.feeds_view(id) {
            let state = state.clone();
            view.update(cx, |view, cx| view.set_state(&state, cx));
        }
    }

    fn feeds_event(&mut self, pane: &str, event: &FeedsEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            FeedsEvent::State(patch) => {
                if let Some(descriptor) = self.layout.panels.get_mut(pane) {
                    for (key, value) in patch {
                        descriptor.state.insert(key.clone(), value.clone());
                    }
                    self.persist();
                }
            }
            FeedsEvent::OpenUrl(url) => self.open_external_link(url, pane, window, cx),
            FeedsEvent::OpenNote(path) => self.open_applet_note(pane, path, window, cx),
        }
    }

    /// `link:external`: http and https in the app's browser, mail links in
    /// the mail app, nothing else. Checks record them instead.
    fn open_external_link(&mut self, url: &str, from: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !crate::feeds::is_external(url) {
            return;
        }
        if let Some(log) = crate::feeds::LINK_LOG.lock().unwrap().as_mut() {
            log.push(url.to_owned());
            log::info!("feeds: link {url}");
            return;
        }
        if url.to_ascii_lowercase().starts_with("mailto:") {
            if let Err(error) = std::process::Command::new("open").arg(url).spawn() {
                self.show_status(format!("Could not open {url}: {error}"), cx);
            }
            return;
        }
        self.open_url(url, Some(from), window, cx);
    }

    /// `openNote(path, { keep: true })` from the applet's pane.
    fn open_applet_note(&mut self, from: &str, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.vault.join(path);
        if let Some(id) = self.open_note(&path, Some(from), LinkOptions { keep: true, ..Default::default() }, None, false, window, cx) {
            self.focus_pane(&id, window, cx);
        }
    }
}
