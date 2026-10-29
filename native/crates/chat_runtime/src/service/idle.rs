//! The service's part in idle compaction (`chat_model::engine::idle`;
//! docs/native-chat.md, October 28, 2026): the app's timer passes the
//! setting and the time; chats due to compact before their cache expires
//! get `AutoCompact`. Only chats in memory can be due: the engine keeps a
//! chat with a compaction coming from being unloaded, and knows a chat's
//! cache only from a reply it saw, so nothing compacts at launch.

use super::*;

impl ChatService {
    /// Sets when idle chats compact, and compacts those due as of `now`.
    /// Returns them and what changed.
    pub fn idle_sweep(&mut self, mode: IdleCompaction, now: Millis) -> (Vec<ThreadId>, Update) {
        self.engine.set_idle_compaction(mode);
        let (due, _) = self.engine.idle_compactions(now);
        let mut update = Update::default();
        for id in &due {
            let next = self.command(Command::AutoCompact { thread: id.clone(), kind: TurnKind::CacheCompaction, at: now });
            update.changes.extend(next.changes);
            update.errors.extend(next.errors);
        }
        (due, update)
    }

    /// When the next chat is due to compact by itself, if any.
    pub fn next_idle_compaction(&self, now: Millis) -> Option<Millis> {
        self.engine.idle_compactions(now).1
    }
}
