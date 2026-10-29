//! Idle chats leave memory (docs/native-chat.md, D7 "Several chats at
//! once"; T3 Code): a loaded chat that no chat pane shows, and that has
//! nothing under way, is unloaded 5 minutes after its last view closed.
//! The list keeps its summary and opening it loads it back from the store;
//! drafts and scroll positions live in the panes, not in the engine.
//!
//! Panes register with their hub as they're made. A minute timer looks at
//! which chats the live panes show (an agent's chat also keeps its parent)
//! and asks the engine to `Unload` the rest once they've gone unseen long
//! enough. The engine refuses a chat that is running, waiting on the user,
//! has queued messages, background work or agents running, effects in
//! flight (a note, a title, a session start) or isn't stored yet
//! (`ChatEngine::unloadable`); such a chat's 5 minutes start again once it
//! settles.

use super::ChatHub;
use super::pane::ChatPane;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// How long a chat with no view stays in memory.
pub const UNLOAD_AFTER: Duration = Duration::from_secs(5 * 60);
/// How often the hub looks.
pub const TICK: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Views {
    panes: Vec<WeakEntity<ChatPane>>,
    /// Loaded chats with no view, and since when (their last view closed,
    /// they loaded unseen, or they last had something under way).
    unseen_since: HashMap<String, Instant>,
}

impl ChatHub {
    /// A chat pane, whose chat stays in memory while it shows it.
    pub fn add_view(&mut self, pane: WeakEntity<ChatPane>) {
        self.views.panes.push(pane);
    }

    /// Unloads the chats nobody has seen for [`UNLOAD_AFTER`] as of `now`
    /// (the timer passes the time; checks pass a later one). Returns them.
    pub fn sweep_unviewed(&mut self, now: Instant, cx: &mut Context<Self>) -> Vec<String> {
        self.views.panes.retain(|pane| pane.upgrade().is_some());
        let engine = self.service.engine();
        let mut viewed = HashSet::new();
        for pane in &self.views.panes {
            let Some(pane) = pane.upgrade() else { continue };
            let Some(id) = pane.read(cx).thread_id() else { continue };
            // An agent's chat shows its parent's agent row and status.
            if let Some(of) = engine.thread(id).and_then(|t| t.record.meta.subagent_of.as_ref()) {
                viewed.insert(of.thread.clone());
            }
            viewed.insert(id.to_owned());
        }
        let loaded: Vec<String> = engine.threads().map(|t| t.record.meta.id.clone()).filter(|id| !viewed.contains(id)).collect();
        let unseen = &mut self.views.unseen_since;
        unseen.retain(|id, _| loaded.contains(id));
        let mut due = Vec::new();
        for id in loaded {
            let since = unseen.entry(id.clone()).or_insert(now);
            if !engine.unloadable(&id) {
                *since = now;
            } else if now.saturating_duration_since(*since) >= UNLOAD_AFTER {
                due.push(id);
            }
        }
        let mut unloaded = Vec::new();
        for id in due {
            self.command(chat_model::Command::Unload { thread: id.clone() }, cx);
            if self.service.engine().thread(&id).is_none() {
                self.views.unseen_since.remove(&id);
                log::info!("chat {id}: unloaded after {} minutes unseen", UNLOAD_AFTER.as_secs() / 60);
                unloaded.push(id);
            }
        }
        unloaded
    }
}

/// The hub's minute timer.
pub fn start(cx: &mut Context<ChatHub>) -> Task<()> {
    cx.spawn(async move |this: WeakEntity<ChatHub>, cx: &mut AsyncApp| {
        loop {
            cx.background_executor().timer(TICK).await;
            if this.update(cx, |hub, cx| hub.sweep_unviewed(Instant::now(), cx)).is_err() {
                break;
            }
        }
    })
}
