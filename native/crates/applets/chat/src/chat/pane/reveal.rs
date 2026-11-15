//! Opening a chat at a message (a search result, a chat or message link, a
//! citation's back-link): the chat loads if it isn't in memory, and once
//! its rows exist the timeline goes to the message. With text to mark (the
//! search's words, a cited passage) Find in chat opens on it, at its match
//! in that message; otherwise the message's top comes into view.

use super::*;
use std::time::Instant;

/// How long a reveal waits for its chat to load before it's dropped.
const PATIENCE: Duration = Duration::from_secs(20);

pub(super) struct Pending {
    thread: String,
    message: String,
    mark: Option<String>,
    since: Instant,
}

#[derive(Default)]
pub(super) struct Reveal {
    pending: Option<Pending>,
    /// The last one done: (message, marked), for the checks.
    pub done: Option<(String, Option<String>)>,
}

impl ChatPane {
    /// Shows chat `thread` (loading it if needed) and, with a `message`,
    /// goes to it, marking `mark` there when given.
    pub fn reveal(&mut self, thread: &str, message: Option<String>, mark: Option<String>, cx: &mut Context<Self>) {
        if self.thread.as_deref() != Some(thread) {
            self.open_thread(Some(thread.to_owned()), cx);
        }
        self.reveal.pending = message.map(|message| Pending {
            thread: thread.to_owned(),
            message,
            mark: mark.filter(|m| !m.trim().is_empty()),
            since: Instant::now(),
        });
        cx.notify();
    }

    /// Whether a reveal waits for rows that are now there (`render` runs it).
    pub(super) fn reveal_due(&self, cx: &App) -> bool {
        let Some(pending) = &self.reveal.pending else { return false };
        if pending.since.elapsed() > PATIENCE || self.thread.as_deref() != Some(pending.thread.as_str()) {
            return true;
        }
        !self.rows.is_empty() && self.record(cx).is_some()
    }

    pub(super) fn apply_reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.reveal.pending.take() else { return };
        if self.thread.as_deref() != Some(pending.thread.as_str()) || self.record(cx).is_none() {
            return;
        }
        let rows = self.message_rows(&pending.message);
        if rows.is_empty() {
            log::info!("chat: message {} isn't in this chat any more", pending.message);
            return;
        }
        match &pending.mark {
            Some(mark) => self.find_in_message(mark, &pending.message, window, cx),
            None => {
                self.list.set_follow_mode(FollowMode::Normal);
                self.list.scroll_to(ListOffset { item_ix: rows.start, offset_in_item: px(0.) });
                self.at_end = false;
            }
        }
        self.reveal.done = Some((pending.message, pending.mark));
        cx.notify();
    }

    /// The last reveal carried out: its message and marked text (for the checks).
    pub fn revealed_for_test(&self) -> Option<(String, Option<String>)> {
        self.reveal.done.clone()
    }
}
