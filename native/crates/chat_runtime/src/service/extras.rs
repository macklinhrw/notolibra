//! The service's part in searching chats and in usage-limit recovery
//! (docs/native-chat.md, October 28, 2026 entries).
//!
//! - **Search.** The app gives the service the vault's [`SearchIndex`]; the
//!   chats that changed are handed to it, at once after a command and at
//!   most every [`SEARCH_EVERY`] while replies stream (their messages are
//!   shared with the engine, not copied).
//! - **Limits.** [`ChatService::limit_sweep`] runs at the app's timer and at
//!   launch: every chat whose usage-limit reset has passed and that is set to
//!   resume or snoozed gets `LimitReset`, loading it from the store first if
//!   it isn't in memory.

use super::*;
use chat_store::search::{ChatSource, SearchIndex};
use std::collections::HashSet;

/// How often streaming changes reach the search index.
pub const SEARCH_EVERY: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(super) struct Extras {
    search: Option<SearchIndex>,
    dirty: HashSet<ThreadId>,
    removed: HashSet<ThreadId>,
    flushed: Option<Instant>,
    /// Commands for chats being loaded, run once they're in memory.
    pub(super) after_load: HashMap<ThreadId, Vec<Command>>,
    /// Chats agents started that changed, to settle (`delegation`).
    pub(super) delegations: HashSet<ThreadId>,
    /// The vault's schedules, read on first use (`schedules`).
    pub(super) schedules: Option<Vec<chat_model::schedules::Schedule>>,
}

impl ChatService {
    /// The vault's search index, kept up to date with the chats from now on.
    pub fn set_search(&mut self, index: SearchIndex) {
        // Chats already in memory may be newer than the store.
        let ids: Vec<ThreadId> = self.engine.threads().map(|t| t.record.meta.id.clone()).collect();
        self.extras.dirty.extend(ids);
        self.extras.search = Some(index);
        self.flush_search(true);
    }

    pub fn search(&self) -> Option<&SearchIndex> {
        self.extras.search.as_ref()
    }

    pub(super) fn note_search_changes(&mut self, changes: &[ThreadChange]) {
        if self.extras.search.is_none() {
            return;
        }
        for change in changes {
            match change {
                ThreadChange::Meta(id) | ThreadChange::Timeline(id) | ThreadChange::Delta { thread: id, .. } => {
                    self.extras.dirty.insert(id.clone());
                }
                ThreadChange::Removed(id) => {
                    self.extras.dirty.remove(id);
                    self.extras.removed.insert(id.clone());
                }
                _ => {}
            }
        }
    }

    /// Hands changed chats to the index: now (`force`), or at most every
    /// [`SEARCH_EVERY`].
    pub(super) fn flush_search(&mut self, force: bool) {
        let Some(index) = self.extras.search.clone() else { return };
        if self.extras.dirty.is_empty() && self.extras.removed.is_empty() {
            return;
        }
        if !force && self.extras.flushed.is_some_and(|at| at.elapsed() < SEARCH_EVERY) {
            return;
        }
        self.extras.flushed = Some(Instant::now());
        for id in std::mem::take(&mut self.extras.removed) {
            index.remove(&id);
        }
        for id in std::mem::take(&mut self.extras.dirty) {
            // A chat with no message yet isn't stored, nor searchable.
            if let Some(state) = self.engine.thread(&id).filter(|t| !t.record.messages.is_empty()) {
                index.update(ChatSource::of(&state.record));
            }
        }
    }

    /// Changes still waiting for the index (the app's timer flushes them
    /// once streaming goes quiet).
    pub fn search_pending(&self) -> bool {
        !self.extras.dirty.is_empty() || !self.extras.removed.is_empty()
    }

    pub fn flush_search_now(&mut self) {
        self.flush_search(true);
    }

    /// Runs `command` once chat `id` is in memory, loading it if needed.
    pub fn command_loaded(&mut self, id: &str, command: Command) -> Update {
        if self.engine.thread(id).is_some() {
            return self.command(command);
        }
        self.extras.after_load.entry(id.to_owned()).or_default().push(command);
        self.load(id);
        Update::default()
    }

    pub(super) fn run_after_load(&mut self, update: &mut Update) {
        let ready: Vec<ThreadId> = self.extras.after_load.keys().filter(|id| self.engine.thread(id).is_some()).cloned().collect();
        for id in ready {
            for command in self.extras.after_load.remove(&id).unwrap_or_default() {
                let next = self.command(command);
                update.changes.extend(next.changes);
                update.errors.extend(next.errors);
            }
        }
        // A chat that failed to load drops its commands.
        let loading = &self.loading;
        let engine = &self.engine;
        self.extras.after_load.retain(|id, _| loading.contains(id) || engine.thread(id).is_some());
    }

    /// Every chat whose limit reset has passed and that waits for it
    /// (Resume at reset, or snoozed) gets `LimitReset`; chats not in memory
    /// load first. Returns them.
    pub fn limit_sweep(&mut self, now: Millis) -> (Vec<ThreadId>, Update) {
        let due: Vec<ThreadId> =
            self.summaries().into_iter().filter(|s| s.usage_limit.as_ref().is_some_and(|stop| stop.due(now))).map(|s| s.id).collect();
        let mut update = Update::default();
        for id in &due {
            if self.extras.after_load.get(id).is_some_and(|c| c.iter().any(|c| matches!(c, Command::LimitReset { .. }))) {
                continue;
            }
            let next = self.command_loaded(id, Command::LimitReset { thread: id.clone() });
            update.changes.extend(next.changes);
            update.errors.extend(next.errors);
        }
        (due, update)
    }

    /// The next reset a chat waits for (the app's timer sleeps until then).
    pub fn next_limit_reset(&self) -> Option<Millis> {
        self.summaries()
            .iter()
            .filter_map(|s| s.usage_limit.as_ref())
            .filter(|stop| stop.resume || stop.snooze)
            .filter_map(|stop| stop.resets_at)
            .min()
    }
}
