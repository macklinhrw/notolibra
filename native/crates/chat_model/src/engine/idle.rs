//! Idle compaction (T3 Code's `IdleCompaction.ts` and
//! `IdleCompactionService.ts` at 125b619; behaviour only): a long chat left
//! idle is compacted while its provider's prompt cache is still warm, or
//! before your next message once it has gone cold, so that message doesn't
//! pay to read the whole history again uncached.
//!
//! - **Before the cache expires** (`IdleCompaction::BeforeCacheExpires`):
//!   [`IDLE_LEAD_MS`] before the cache of the chat's last reply expires, the
//!   app compacts it by itself, quietly (no Working, no notification). The
//!   window is known only for a reply this run of the app saw: Claude reports
//!   its cache's lifetime per request (1 h on subscriptions, 5 min on API
//!   keys; `RuntimeEvent::PromptCache`); Codex's lives about
//!   [`CODEX_CACHE_MS`] (OpenAI's minimum for GPT-5.6 and later, typical for
//!   GPT-5.5). After a restart no chat compacts by itself (T3's timers live
//!   in memory too).
//! - **When you return** (`OnReturn`, the default, and with
//!   `BeforeCacheExpires`): a chat idle past its cache's lifetime (or
//!   [`CLAUDE_FALLBACK_CACHE_MS`] for Claude when unknown, T3's fallback)
//!   offers to compact before the next message (`return_compaction`); the
//!   pane sends `AutoCompact { kind: ReturnCompaction }` and queues the
//!   message behind it.
//!
//! Both only over [`IDLE_COMPACTION_MIN_TOKENS`], never for an agent's chat,
//! a settled chat, one waiting on you (approvals, questions), with queued
//! messages, background work or agents running, a usage-limit stop, or right
//! after a compaction. A message sent or steered during a compaction stops it
//! and goes next (`skip_compaction`, T3 ad068d7c9).

use super::*;

/// Start this long before the cache expires: time for the session to resume
/// and send the compaction while the cache is warm (T3's `LEAD_MS`).
pub const IDLE_LEAD_MS: Millis = 2 * 60_000;
/// Codex reports no cache lifetime; OpenAI keeps a prompt's cache at least
/// 30 minutes for GPT-5.6 and later ("typically around 30 minutes" for 5.5).
pub const CODEX_CACHE_MS: Millis = 30 * 60_000;
/// Claude's 1 h cache and some slack, when its lifetime is unknown (T3's
/// `CLAUDE_RESUME_COMPACTION_FALLBACK_MS`).
pub const CLAUDE_FALLBACK_CACHE_MS: Millis = 70 * 60_000;

impl ChatEngine {
    pub fn set_idle_compaction(&mut self, mode: IdleCompaction) {
        self.config.idle_compaction = mode;
    }

    /// Whether a chat could be compacted now without disturbing anything:
    /// idle, nothing waiting on you or running beside it, its last reply
    /// finished, not just compacted, over the threshold. Returns its context.
    fn idle_compactable(&self, thread: &str, now: Millis) -> Option<i64> {
        let state = self.threads.get(thread)?;
        let record = &state.record;
        let meta = &record.meta;
        if meta.subagent_of.is_some()
            || meta.status.busy()
            || lifecycle::is_settled(&meta.lifecycle, state.activity(), now)
            || !state.approvals.is_empty()
            || !meta.queued.is_empty()
            || state.held
            || !state.background.is_empty()
            || state.compacting
            || meta.subagents.iter().any(|a| a.status.active())
            || meta.usage_limit().is_some()
            || meta.provider_thread_id.is_none()
        {
            return None;
        }
        // Never compact a compaction: one idle spell compacts at most once.
        let last = record.turns.last()?;
        if last.state != TurnState::Completed || last.is_compaction() {
            return None;
        }
        let usage = meta.usage.as_ref()?;
        if usage.used < IDLE_COMPACTION_MIN_TOKENS {
            return None;
        }
        let busy = self.pending.values().any(|p| match p {
            Pending::Start { thread: t, .. }
            | Pending::Send { thread: t, .. }
            | Pending::Respond { thread: t }
            | Pending::Compact { thread: t }
            | Pending::Steer { thread: t, .. }
            | Pending::Rewind { thread: t, .. } => t == thread,
            _ => false,
        });
        (!busy).then_some(usage.used)
    }

    /// When the app compacts this chat by itself (`BeforeCacheExpires`):
    /// from `IDLE_LEAD_MS` before its cache expires until it does; `None`
    /// when it won't (another setting, nothing known of its cache, or it
    /// isn't compactable now).
    pub fn idle_window(&self, thread: &str, now: Millis) -> Option<(Millis, Millis)> {
        if self.config.idle_compaction != IdleCompaction::BeforeCacheExpires {
            return None;
        }
        let (end, _) = self.threads.get(thread)?.prompt_cache?;
        if now >= end {
            return None;
        }
        self.idle_compactable(thread, now)?;
        Some((end - IDLE_LEAD_MS, end))
    }

    /// The chats due to compact as of `now`, and the next time one will be.
    pub fn idle_compactions(&self, now: Millis) -> (Vec<ThreadId>, Option<Millis>) {
        let mut due = Vec::new();
        let mut next: Option<Millis> = None;
        for id in self.threads.keys() {
            if let Some((start, _)) = self.idle_window(id, now) {
                if now >= start {
                    due.push(id.clone());
                } else {
                    next = Some(next.map_or(start, |n| n.min(start)));
                }
            }
        }
        due.sort();
        (due, next)
    }

    /// The context the next message would compact first (`OnReturn`), when
    /// the chat has been idle past its cache's lifetime (T3's
    /// `shouldOfferResumeCompaction`, for both providers).
    pub fn return_compaction(&self, thread: &str, now: Millis) -> Option<i64> {
        if self.config.idle_compaction == IdleCompaction::Off {
            return None;
        }
        let state = self.threads.get(thread)?;
        // OpenCode's models sit behind many APIs whose caches differ (and a
        // compaction is paid for): it compacts only when asked.
        // Antigravity's models are as many (Gemini's caching is implicit and unreported).
        if matches!(state.record.provider(), ProviderId::OpenCode | ProviderId::Antigravity) {
            return None;
        }
        let used = self.idle_compactable(thread, now)?;
        let at = state.record.meta.usage.as_ref()?.at;
        let ttl = state.prompt_cache.map(|(_, ttl)| ttl).unwrap_or(match state.record.provider() {
            ProviderId::Claude => CLAUDE_FALLBACK_CACHE_MS,
            ProviderId::Codex => CODEX_CACHE_MS,
            ProviderId::OpenCode | ProviderId::Antigravity => return None,
        });
        (now - at >= ttl).then_some(used)
    }

    /// `Command::AutoCompact`.
    pub(super) fn auto_compact(&mut self, thread: &str, kind: TurnKind, at: Millis) -> Outcome {
        let allowed = match kind {
            TurnKind::CacheCompaction => self.idle_window(thread, at).is_some_and(|(start, _)| at >= start),
            TurnKind::ReturnCompaction => self.idle_compactable(thread, at).is_some(),
            TurnKind::Compaction => false,
        };
        if !allowed {
            return self.take();
        }
        if let Some(state) = self.threads.get_mut(thread) {
            // One compaction per spell, even if this one fails to start.
            state.prompt_cache = None;
        }
        self.compact_as(thread, Some(kind))
    }

    /// A message sent or steered during a compaction: it goes first in the
    /// queue and the compaction stops; when it has, the queue goes on
    /// (T3's "Skipped compaction to send a queued message").
    pub(super) fn skip_compaction(&mut self, thread: &str, item: QueuedMessage) -> Outcome {
        let Some(state) = self.threads.get_mut(thread) else { return Outcome::fail("This chat no longer exists.") };
        if !state.record.meta.queued.iter().any(|q| q.id == item.id) {
            state.record.meta.queued.insert(0, item);
        }
        state.held = false;
        state.skipping = true;
        let started = state.record.running_turn().is_some_and(ChatTurn::is_compaction);
        self.meta_changed(thread, true);
        self.changed(ThreadChange::Queue(thread.to_owned()));
        // Asked for but not started yet: it stops as it starts.
        if started {
            self.interrupt_compaction(thread);
        }
        self.take()
    }

    pub(super) fn interrupt_compaction(&mut self, thread: &str) {
        if let Some(generation) = self.sessions.get(thread).map(|b| b.generation) {
            self.send_interrupt(thread, generation);
        }
    }
}
