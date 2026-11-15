//! The chat's schedule changes as a proposal (`organize::proposal`,
//! docs/tasks.md → Redesign, November 5, 2026). The vault's [`Organize`]
//! holds the one pending proposal, so Today, the calendar and the chat's
//! card all show the same rows and stay in step: a row left out in the card
//! is left out in Today's banner count, and Apply in either applies it.

use super::service::Organize;
use gpui_kit::*;
use organize::proposal::{New, Outcome, Proposal, apply};
use std::collections::HashMap;

/// How many settled proposals keep their card's state.
const SETTLED: usize = 20;

#[derive(Default)]
pub struct Proposals {
    pub pending: Option<Proposal>,
    /// Settled proposals, newest last, with what became of them.
    pub settled: Vec<(Proposal, Outcome)>,
    /// Outcomes their chat hasn't read yet, by chat id.
    unread: HashMap<String, String>,
    next: u64,
}

impl Proposals {
    /// The saved state (`organize/<vault hash>.json` → `proposals`), so a
    /// pending proposal and the cards of settled ones outlast a quit.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "pending": self.pending,
            "settled": self.settled,
            "unread": self.unread,
            "next": self.next,
        })
    }

    /// Reads what [`Proposals::to_json`] wrote; anything unreadable is left out.
    pub fn restore(value: &serde_json::Value) -> Proposals {
        let read = |key: &str| value.get(key).cloned().unwrap_or(serde_json::Value::Null);
        Proposals {
            pending: serde_json::from_value(read("pending")).unwrap_or(None),
            settled: serde_json::from_value(read("settled")).unwrap_or_default(),
            unread: serde_json::from_value(read("unread")).unwrap_or_default(),
            next: value.get("next").and_then(serde_json::Value::as_u64).unwrap_or(0),
        }
    }
}

/// What a proposing tool reports back.
pub struct Proposed {
    pub id: String,
    pub number: usize,
    pub total: usize,
}

impl Organize {
    /// Adds a row to the pending proposal, starting one when there is none.
    /// A proposal from another chat waits for the user first.
    pub fn propose(&mut self, chat: Option<&str>, rule: Option<String>, row: New, cx: &mut Context<Self>) -> Result<Proposed, String> {
        if let Some(pending) = &self.proposals.pending
            && pending.chat.as_deref() != chat
        {
            return Err("Another chat's proposed task changes are waiting for the user to apply or discard them. Tell the user, and propose again once they have.".into());
        }
        let proposals = &mut self.proposals;
        let proposal = proposals.pending.get_or_insert_with(|| {
            proposals.next += 1;
            Proposal::new(&format!("proposal-{}-{}", clock_id(), proposals.next), chat)
        });
        if rule.is_some() {
            proposal.rule = rule;
        }
        let number = proposal.add(row);
        let result = Proposed { id: proposal.id.clone(), number, total: proposal.changes.len() };
        self.revisions.proposal += 1;
        self.save_local();
        cx.notify();
        Ok(result)
    }

    pub fn pending_proposal(&self) -> Option<&Proposal> {
        self.proposals.pending.as_ref()
    }

    /// A proposal by id, pending or settled, with its outcome once settled.
    pub fn proposal(&self, id: &str) -> Option<(&Proposal, Option<&Outcome>)> {
        if let Some(pending) = self.proposals.pending.as_ref().filter(|p| p.id == id) {
            return Some((pending, None));
        }
        self.proposals.settled.iter().rev().find(|(p, _)| p.id == id).map(|(p, o)| (p, Some(o)))
    }

    /// Leaves a row out (or takes it back in).
    pub fn set_proposal_row(&mut self, number: usize, included: bool, cx: &mut Context<Self>) {
        if self.proposals.pending.as_mut().is_some_and(|p| p.set_included(number, included)) {
            self.revisions.proposal += 1;
            self.save_local();
            cx.notify();
        }
    }

    /// Applies the checked rows as one undo step; the outcome.
    pub fn apply_proposal(&mut self, cx: &mut Context<Self>) -> Option<Outcome> {
        let proposal = self.proposals.pending.take()?;
        let outcome = self.act(true, cx, |actions| Ok(apply(actions, &proposal))).unwrap_or_else(Outcome::Failed);
        // A failed apply keeps the proposal, to try again or discard.
        if matches!(outcome, Outcome::Failed(_)) {
            self.proposals.pending = Some(proposal.clone());
            self.message = Some(outcome.label());
        }
        self.settle(proposal, outcome.clone(), cx);
        Some(outcome)
    }

    pub fn discard_proposal(&mut self, cx: &mut Context<Self>) {
        if let Some(proposal) = self.proposals.pending.take() {
            self.settle(proposal, Outcome::Discarded, cx);
        }
    }

    fn settle(&mut self, proposal: Proposal, outcome: Outcome, cx: &mut Context<Self>) {
        if let Some(chat) = &proposal.chat {
            self.proposals.unread.insert(chat.clone(), outcome.describe(&proposal.id));
        }
        if !matches!(outcome, Outcome::Failed(_)) {
            self.proposals.settled.push((proposal, outcome));
            if self.proposals.settled.len() > SETTLED {
                self.proposals.settled.remove(0);
            }
        }
        self.revisions.proposal += 1;
        self.save_local();
        cx.notify();
    }

    /// What became of `chat`'s last proposal, once, for its next message.
    pub fn take_outcome(&mut self, chat: &str) -> Option<String> {
        let outcome = self.proposals.unread.remove(chat);
        if outcome.is_some() {
            self.save_local();
        }
        outcome
    }
}

fn clock_id() -> String {
    format!("{:x}", super::clock::now_ms() / 1000)
}
