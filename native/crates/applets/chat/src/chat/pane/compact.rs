//! Compacting a chat that has sat idle (docs/native-chat.md, October 28,
//! 2026; T3 Code's `ComposerPrimaryActions`' compact-before-send choice and
//! `planComposerTurn` at 125b619, behaviour only). The rules are the
//! engine's (`chat_model::engine::idle`).
//!
//! - **When you return:** a chat over 200k tokens idle past its prompt
//!   cache shows "Compact 240k" beside Send: your next message compacts
//!   first ("Compacting for 12s"), then goes. A click makes it "Keep 240k",
//!   for this idle spell. It replaces the "Resume with less context" banner;
//!   that banner's "Don't ask again" is Settings → Chat → Never now.
//! - **Before the cache expires:** the app compacts on its own
//!   (`chat::idle_compact`). The composer stays as it is meanwhile: Send
//!   stops that compaction and sends.

use super::*;
use std::collections::HashMap;

thread_local! {
    /// Chats whose next message keeps the full history: the reading (`usage.at`) it was chosen at.
    static KEPT: RefCell<HashMap<String, Millis>> = RefCell::new(HashMap::new());
}

impl ChatPane {
    /// The app's own compaction is asked for or running in the shown chat.
    pub fn quiet_compaction(&self, cx: &App) -> bool {
        self.thread.as_ref().and_then(|id| self.hub.read(cx).service.engine().thread(id)).is_some_and(|t| t.quiet_compaction())
    }

    /// The tokens the next message would compact first, whether or not kept.
    fn return_tokens(&self, cx: &App) -> Option<(i64, bool)> {
        let id = self.thread.as_ref()?;
        let hub = self.hub.read(cx);
        let state = hub.service.engine().thread(id)?;
        let used = hub.service.engine().return_compaction(id, now_ms())?;
        // A message that is itself /compact needs no compaction first.
        if self.composer.read(cx).text().trim().eq_ignore_ascii_case("/compact") {
            return None;
        }
        let at = state.record.meta.usage.as_ref()?.at;
        let kept = KEPT.with(|k| k.borrow().get(id) == Some(&at));
        Some((used, kept))
    }

    /// The next message compacts the chat first (for the checks too).
    pub fn compacts_first(&self, cx: &App) -> bool {
        self.return_tokens(cx).is_some_and(|(_, kept)| !kept)
    }

    /// The compaction offered before the next message, and whether it's kept (for the checks).
    pub fn return_compaction(&self, cx: &App) -> Option<(i64, bool)> {
        self.return_tokens(cx)
    }

    /// Compact and send: the compaction starts, the message queues behind it.
    pub(super) fn compact_then_send(&mut self, cx: &mut Context<Self>) {
        let Some(thread) = self.thread.clone() else { return };
        let update =
            self.hub.update(cx, |hub, cx| hub.command(Command::AutoCompact { thread, kind: TurnKind::ReturnCompaction, at: now_ms() }, cx));
        self.error = update.errors.last().cloned();
        self.queue_composer(cx);
        self.list.set_follow_mode(FollowMode::Tail);
        self.at_end = true;
    }

    /// Keep full history, or compact first after all (for this idle spell).
    pub fn toggle_keep_history(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.thread.clone() else { return };
        let Some(at) = self.record(cx).and_then(|r| r.meta.usage.as_ref()).map(|u| u.at) else { return };
        KEPT.with(|k| {
            let mut kept = k.borrow_mut();
            if kept.get(&id) == Some(&at) {
                kept.remove(&id);
            } else {
                kept.insert(id, at);
            }
        });
        cx.notify();
    }

    /// "Compact 240k" / "Keep 240k" beside Send (T3's compact-before-send toggle).
    pub(super) fn render_compact_choice(&self, _pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (used, kept) = self.return_tokens(cx)?;
        let count = super::meter::tokens(used);
        let agent = self.record(cx).map(|r| r.provider().name()).unwrap_or("The agent");
        let tip = if kept {
            format!("Your next message keeps all {count} tokens of history. Click to compact first.")
        } else {
            format!(
                "This chat has been idle long enough for {agent}’s prompt cache to expire. Your next message first summarizes its {count} tokens of history, so it starts faster and uses less of your limits. Click to keep the full history."
            )
        };
        Some(
            ::ui::Button::new("chat-compact-first")
                .icon(if kept { "history" } else { "minimize-2" })
                .label(format!("{} {count}", if kept { "Keep" } else { "Compact" }))
                .ghost()
                .xsmall()
                .selected(!kept)
                .tab_stop(false)
                .tooltip(tip)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_keep_history(cx)))
                .into_any_element(),
        )
    }
}
