//! The service's part in chats an agent starts (`chat_model::delegation`,
//! `engine::delegation`): every change to such a chat (its turns, its
//! requests) is handed to the engine as `Settle` once the command or pump
//! that made it is done, loading the parent first if it isn't in memory, so
//! the parent's record follows the chat and its end wakes the parent.

use super::*;

impl ChatService {
    pub(super) fn note_delegations(&mut self, changes: &[ThreadChange]) {
        for change in changes {
            if let ThreadChange::Meta(id) | ThreadChange::Timeline(id) | ThreadChange::Requests(id) = change
                && self.engine.thread(id).is_some_and(|t| t.record.meta.delegated_from().is_some())
            {
                self.extras.delegations.insert(id.clone());
            }
        }
    }

    /// Settles the started chats that changed; their own changes wait for
    /// the next call (settling twice changes nothing).
    pub(super) fn settle_delegations(&mut self, update: &mut Update) {
        for child in std::mem::take(&mut self.extras.delegations) {
            let Some(origin) = self.engine.thread(&child).and_then(|t| t.record.meta.delegated_from()) else { continue };
            let command = Command::Settle { thread: child.clone() };
            if self.engine.thread(&origin.thread).is_some() {
                let outcome = self.engine.command(command);
                self.apply(outcome, update);
            } else if self.store.exists(&origin.thread) {
                let waiting = self.extras.after_load.entry(origin.thread.clone()).or_default();
                if !waiting.iter().any(|c| matches!(c, Command::Settle { thread } if *thread == child)) {
                    waiting.push(command);
                }
                self.load(&origin.thread);
            }
        }
    }
}
