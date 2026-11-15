//! The engine's part in chats an agent starts (`crate::delegation`; T3
//! Code's delegated tasks and completion wake at 125b619, behaviour only).
//!
//! - [`Command::SetOrigin`] marks a chat as started by another chat's agent
//!   or run by a schedule; [`Command::Delegated`] keeps the parent's record
//!   of a chat it started (among its agents, D13).
//! - [`Command::Settle`] brings the parent's record up to date with the
//!   chat: working, needing the user (an approval or a question), or ended
//!   with its final reply. When a turn of it ends, the parent is woken (T3's
//!   rules): if its end wakes the parent (started in the background, or a
//!   wait that timed out), or nobody waits for it any more (the parent isn't
//!   busy), and the parent's agent hasn't had that reply yet. The notice
//!   starts a turn in an idle parent; into a running one it is steered on
//!   Codex (T3: Codex steers without interrupting tools) and queued on
//!   Claude (whose steering interrupts tools); behind a compaction it
//!   queues. It is never a reason to stop a turn.
//! - Stop on the parent stops the chats it waits on in its tool calls, not
//!   the ones it left to run in the background (D13: Stop spares background
//!   agents). Stopping one from the details card or `stop_chat` stops it
//!   and tells nobody.

use super::*;
use crate::delegation::{self, DelegatedFrom, ScheduledBy};

impl ChatEngine {
    pub(super) fn set_origin(&mut self, thread: &str, delegated: Option<Option<DelegatedFrom>>, scheduled: Option<Option<ScheduledBy>>) {
        let Some(state) = self.threads.get_mut(thread) else { return };
        let before = (state.record.meta.delegated_from(), state.record.meta.scheduled_by());
        if let Some(value) = delegated {
            state.record.meta.set_delegated_from(value);
        }
        if let Some(value) = scheduled {
            state.record.meta.set_scheduled_by(value);
        }
        if (state.record.meta.delegated_from(), state.record.meta.scheduled_by()) != before {
            self.meta_changed(thread, true);
        }
    }

    /// A chat's role (`Command::SetRole`).
    pub(super) fn set_role(&mut self, thread: &str, role: Option<String>) {
        let Some(state) = self.threads.get_mut(thread) else { return };
        if state.record.meta.role() != role {
            state.record.meta.set_role(role);
            self.meta_changed(thread, true);
        }
    }

    /// The parent's record of a chat it started, added or replaced.
    pub(super) fn delegated(&mut self, thread: &str, agent: Subagent) {
        let Some(state) = self.threads.get_mut(thread) else { return };
        let agents = &mut state.record.meta.subagents;
        match agents.iter_mut().find(|a| a.id == agent.id) {
            Some(existing) if *existing == agent => return,
            Some(existing) => *existing = agent,
            None => agents.push(agent),
        }
        self.meta_changed(thread, true);
    }

    /// The parent's record follows the chat; its end may wake the parent.
    pub(super) fn settle(&mut self, child: &str) {
        let Some(state) = self.threads.get(child) else { return };
        let Some(mut origin) = state.record.meta.delegated_from() else { return };
        let parent = origin.thread.clone();
        let Some(agent) = self.threads.get(&parent).and_then(|p| p.record.meta.subagents.iter().find(|a| a.id == origin.task).cloned())
        else {
            return;
        };
        let record = &state.record;
        let title = record.meta.title.clone();
        let busy = record.meta.status.busy() || record.running_turn().is_some() || state.compacting;
        let needs_you = !state.approvals.is_empty();
        let last = record.turns.iter().rev().find(|t| !t.kind.is_some_and(TurnKind::is_automatic)).cloned();
        let mut next = agent.clone();
        let mut ended = None;
        if busy || needs_you {
            next.status = if needs_you { SubagentStatus::Waiting } else { SubagentStatus::Running };
            next.progress = needs_you.then(|| {
                if state.approvals.iter().any(|a| a.kind == ApprovalKind::Question) {
                    "Needs your answer".to_owned()
                } else {
                    "Needs your approval".to_owned()
                }
            });
            next.completed_at = None;
            if agent.status != SubagentStatus::Waiting && !agent.status.active() {
                // A follow-up started it again.
                next.started_at = self.clock.now();
                next.result = None;
            }
        } else if let Some(turn) = last.filter(|t| t.state != TurnState::Running) {
            next.status = delegation::status_of(&turn);
            next.progress = None;
            next.result = delegation::final_reply(record, Some(&turn.id)).or(turn.error.clone()).map(|t| t.chars().take(4_000).collect());
            next.completed_at = turn.completed_at.or(Some(self.clock.now()));
            ended = Some(turn);
        } else {
            return;
        }
        next.title = title.clone();
        next.model = record.meta.settings.model.clone().or(next.model);
        if next != agent {
            self.delegated(&parent, next.clone());
        }
        let Some(turn) = ended else { return };
        if origin.reported.as_deref() == Some(turn.id.as_str()) {
            return;
        }
        origin.reported = Some(turn.id.clone());
        let parent_busy = self.threads.get(&parent).is_some_and(|p| p.record.meta.status.busy());
        let wake = origin.delivered.as_deref() != Some(turn.id.as_str()) && (origin.wake || !parent_busy);
        if wake {
            origin.delivered = Some(turn.id.clone());
        }
        self.set_origin(child, Some(Some(origin)), None);
        if wake {
            let text = delegation::wake_text(child, &title, next.status, next.result.as_deref());
            self.wake_parent(&parent, format!("wake:{child}:{}", turn.id), text);
        }
    }

    /// Tells the parent, by T3's rules: a new turn when idle, a steer into a
    /// running Codex reply, else a queued message.
    pub(super) fn wake_parent(&mut self, parent: &str, id: String, text: String) {
        let Some(state) = self.threads.get(parent) else { return };
        if state.record.messages.iter().any(|m| m.id == id) || state.record.meta.queued.iter().any(|q| q.id == id) {
            return;
        }
        let busy = state.record.meta.status.busy();
        let compacting = state.compacting || state.record.running_turn().is_some_and(|t| t.is_compaction());
        let item = QueuedMessage {
            id: id.clone(),
            text: text.clone(),
            context: Vec::new(),
            workspace: None,
            images: Vec::new(),
            files: Vec::new(),
            compact: false,
        };
        let outcome = if !busy {
            self.command(Command::Send { thread: parent.to_owned(), client_id: id, text, context: Vec::new(), workspace: None })
        } else if state.record.provider() == ProviderId::Codex && !compacting {
            self.command(Command::Steer { thread: parent.to_owned(), item })
        } else {
            self.command(Command::Queue { thread: parent.to_owned(), item })
        };
        self.absorb(outcome);
    }

    /// Stop on a chat it started (the card, `stop_chat`): the chat stops,
    /// its record says so, and its end wakes nobody. `false`: `task` isn't
    /// a started chat.
    pub(super) fn stop_delegated(&mut self, parent: &str, task: &str) -> bool {
        let Some(agent) =
            self.threads.get(parent).and_then(|p| p.record.meta.subagents.iter().find(|a| a.id == task && a.is_chat()).cloned())
        else {
            return false;
        };
        if let Some(child) = agent.child.as_deref().filter(|c| self.threads.contains_key(*c)) {
            if let Some(mut origin) = self.threads[child].record.meta.delegated_from() {
                // The turn it stops is delivered: the parent asked for this.
                if let Some(turn) = self.threads[child].record.running_turn() {
                    origin.delivered = Some(turn.id.clone());
                    self.set_origin(child, Some(Some(origin)), None);
                }
            }
            let outcome = self.interrupt(child);
            self.absorb(outcome);
        }
        if agent.status.active() {
            let now = self.clock.now();
            self.delegated(parent, Subagent { status: SubagentStatus::Stopped, completed_at: Some(now), progress: None, ..agent });
        }
        true
    }

    /// The parent stops: the chats it waits on in its tool calls stop too.
    pub(super) fn stop_waited(&mut self, parent: &str) {
        let waited: Vec<String> = self
            .threads
            .get(parent)
            .map(|p| {
                p.record.meta.subagents.iter().filter(|a| a.is_chat() && a.status.active() && !a.background).map(|a| a.id.clone()).collect()
            })
            .unwrap_or_default();
        for task in waited {
            self.stop_delegated(parent, &task);
        }
    }

    /// The chats `thread` started that are still working.
    pub fn running_chats(&self, thread: &str) -> usize {
        self.threads.get(thread).map_or(0, |t| t.record.meta.subagents.iter().filter(|a| a.is_chat() && a.status.active()).count())
    }
}
