//! Requests wait while you type (T3 Code `99d2651dd`,
//! `composerTypingGuard.ts`): an approval or question that arrives while
//! the composer has focus and was typed into in the last 1.5 s is held,
//! its banner hidden and the composer left alone, until typing stops for
//! 1.5 s, the composer loses focus, or the message is sent. Without it a
//! question arriving mid-sentence emptied the composer into a stash, and
//! the next keys and Enter answered it.

use super::*;
use std::collections::HashSet;
use std::time::Instant;

/// T3's `COMPOSER_TYPING_IDLE_MS`.
pub const TYPING_IDLE: Duration = Duration::from_millis(1500);

/// The guard's state (T3's `createComposerTypingGuardState`).
#[derive(Debug, Default)]
pub struct TypingGuard {
    seen: HashSet<String>,
    held: HashSet<String>,
    focused: bool,
    typed_at: Option<Instant>,
}

impl TypingGuard {
    /// The chat's requests now: a new one is held if you are typing.
    pub fn requests<'a>(&mut self, ids: impl IntoIterator<Item = &'a str>, now: Instant) {
        let ids: Vec<&str> = ids.into_iter().collect();
        self.held.retain(|id| ids.contains(&id.as_str()));
        let typing = self.focused && self.typed_at.is_some_and(|at| now.duration_since(at) < TYPING_IDLE);
        for id in ids {
            if self.seen.insert(id.to_owned()) && typing {
                self.held.insert(id.to_owned());
            }
        }
    }

    /// A key typed into the composer, which therefore has focus (a hidden or
    /// inactive window gets no focus events).
    pub fn typed(&mut self, now: Instant) {
        self.typed_at = Some(now);
        self.focused = true;
    }

    pub fn focus(&mut self) {
        self.focused = true;
    }

    /// Blur, send, or 1.5 s without typing: what was held shows.
    pub fn release(&mut self, blur: bool) {
        self.held.clear();
        self.typed_at = None;
        if blur {
            self.focused = false;
        }
    }

    pub fn is_held(&self, id: &str) -> bool {
        self.held.contains(id)
    }

    pub fn holding(&self) -> bool {
        !self.held.is_empty()
    }

    /// When holding should end, if typing stops now.
    pub fn release_at(&self) -> Option<Instant> {
        self.holding().then(|| self.typed_at.map(|at| at + TYPING_IDLE)).flatten()
    }

    /// Another chat is shown: its requests are new to it (focus stays).
    pub fn rescope(&mut self) {
        *self = TypingGuard { focused: self.focused, ..Default::default() };
    }
}

impl ChatPane {
    /// The requests of the shown chat go through the guard.
    pub(super) fn guard_requests(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self
            .thread
            .as_ref()
            .and_then(|id| self.hub.read(cx).service.engine().thread(id))
            .map(|t| t.approvals.iter().map(|a| a.request_id.clone()).collect())
            .unwrap_or_default();
        self.typing_guard.requests(ids.iter().map(String::as_str), Instant::now());
        self.schedule_release(cx);
    }

    /// The composer's text changed by a key (not by the app).
    pub(super) fn guard_typed(&mut self, cx: &mut Context<Self>) {
        self.typing_guard.typed(Instant::now());
        self.schedule_release(cx);
    }

    /// Held requests show once typing has stopped long enough.
    fn schedule_release(&mut self, cx: &mut Context<Self>) {
        let Some(at) = self.typing_guard.release_at() else {
            self.guard_timer = None;
            return;
        };
        let wait = at.saturating_duration_since(Instant::now());
        self.guard_timer = Some(cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                if this.typing_guard.release_at().is_some_and(|at| at <= Instant::now()) {
                    this.release_requests(false, cx);
                } else {
                    this.schedule_release(cx);
                }
            });
        }));
    }

    /// What the guard held shows now (blur, send, or idle).
    pub(super) fn release_requests(&mut self, blur: bool, cx: &mut Context<Self>) {
        let held = self.typing_guard.holding();
        self.typing_guard.release(blur);
        self.guard_timer = None;
        if held {
            self.sync_question(cx);
            cx.notify();
        }
    }

    /// Request `id` is held back while you type.
    pub(super) fn request_held(&self, id: &str) -> bool {
        self.typing_guard.is_held(id)
    }

    /// Whether a request waits behind your typing (for the checks).
    pub fn requests_held_for_test(&self) -> bool {
        self.typing_guard.holding()
    }
}

#[cfg(test)]
mod tests {
    use super::{TYPING_IDLE, TypingGuard};
    use std::time::{Duration, Instant};

    #[test]
    fn holds_what_arrives_while_you_type() {
        let start = Instant::now();
        let mut guard = TypingGuard::default();
        guard.requests(["old"], start);
        guard.focus();
        guard.typed(start);
        guard.requests(["old", "new"], start + Duration::from_millis(500));
        assert!(guard.is_held("new") && !guard.is_held("old"), "only a new request is held");
        assert_eq!(guard.release_at(), Some(start + TYPING_IDLE));
        // A request seen once isn't held again after it shows.
        guard.release(false);
        guard.typed(start + Duration::from_millis(600));
        guard.requests(["old", "new"], start + Duration::from_millis(700));
        assert!(!guard.holding());
        // Typing stopped long ago, or no focus: shown at once.
        guard.requests(["later"], start + Duration::from_secs(5));
        assert!(!guard.is_held("later"));
        guard.release(true);
        guard.requests(["unfocused"], start + Duration::from_secs(6));
        assert!(!guard.is_held("unfocused"));
        // An answered request leaves the held set.
        guard.focus();
        guard.typed(start + Duration::from_secs(7));
        guard.requests(["gone"], start + Duration::from_secs(7));
        assert!(guard.is_held("gone"));
        guard.requests([], start + Duration::from_secs(7));
        assert!(!guard.holding());
    }
}
