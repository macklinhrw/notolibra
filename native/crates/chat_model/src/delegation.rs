//! Chats an agent starts, and chats a schedule runs (docs/native-chat.md,
//! October 28, 2026; T3 Code's `delegate_task`, `t3_thread_*` and
//! completion wake at 125b619, behaviour only).
//!
//! - **A started chat** is an ordinary chat in the list. It keeps
//!   [`DelegatedFrom`] in its meta (`delegatedFrom`): the chat that started
//!   it, the parent's record of it, how deep it is, and whether its end
//!   wakes the parent.
//! - **The parent** keeps it among its agents (`ThreadMeta::subagents`, D13)
//!   as a [`Subagent`] whose `agent_type` is [`CHAT_AGENT`] and whose
//!   `child` is the chat, so the details card, the timeline's agent rows and
//!   the background line show it as they show subagents. Unlike a provider's
//!   subagent it runs in a session of its own: the parent's session ending
//!   or Stop leaves it alone (unless it was waited on), and deleting the
//!   parent keeps it.
//! - **A scheduled run's chat** keeps [`ScheduledBy`] (`scheduled`): the
//!   schedule and its title, so the list marks it.

use crate::types::*;
use serde::{Deserialize, Serialize};

/// `Subagent::agent_type` of a chat an agent started.
pub const CHAT_AGENT: &str = "chat";
const DELEGATED_KEY: &str = "delegatedFrom";
const SCHEDULED_KEY: &str = "scheduled";
/// A chat's role (`ThreadMeta::role`): its standing instructions beyond
/// everyone's, named so improved instructions reach chats made earlier.
const ROLE_KEY: &str = "role";

/// How deep chats may start chats: a chat the user started is depth 0, the
/// chat it starts 1, … T3 has no hard limit (its instructions say a child
/// starts none unless its task says so); this one stops a runaway chain.
pub const MAX_DEPTH: u32 = 2;
/// Chats one chat may have running at once (T3 caps `create_threads` at 20
/// a call; ours bounds what a loop can start).
pub const MAX_RUNNING: usize = 6;
/// T3's inline budget for a finished child's reply in the wake notice.
pub const WAKE_INLINE_BYTES: usize = 16_000;

/// A chat an agent started: who started it, and what its end does.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegatedFrom {
    /// The chat that started it.
    pub thread: String,
    /// The parent's record of it (`Subagent::id`).
    pub task: String,
    /// 1 for a chat the user's chat started, 2 for one that chat started.
    pub depth: u32,
    /// Its end wakes the parent (T3's `completionWake: "always"`). Off
    /// while the parent's agent waits for it in a tool call; a wait that
    /// times out turns it back on (T3's wake-policy upgrade).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wake: bool,
    /// Its last turn whose end the parent's record shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported: Option<String>,
    /// Its last turn whose reply reached the parent's agent (a wake, a wait
    /// or a read; T3: "reading it marks it delivered").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered: Option<String>,
}

/// A chat a schedule runs in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledBy {
    pub id: String,
    pub title: String,
}

/// Where a listed chat came from, for its row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatOrigin {
    /// The chat that started it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The schedule that runs in it (its title).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<String>,
}

impl ChatOrigin {
    pub fn of(meta: &ThreadMeta) -> Option<ChatOrigin> {
        let origin = ChatOrigin { parent: meta.delegated_from().map(|d| d.thread), schedule: meta.scheduled_by().map(|s| s.title) };
        (origin.parent.is_some() || origin.schedule.is_some()).then_some(origin)
    }
}

fn get<T: for<'de> Deserialize<'de>>(meta: &ThreadMeta, key: &str) -> Option<T> {
    meta.extra.get(key).and_then(|v| serde_json::from_value(v.clone()).ok())
}

fn set<T: Serialize>(meta: &mut ThreadMeta, key: &str, value: Option<T>) {
    match value.and_then(|v| serde_json::to_value(v).ok()) {
        Some(value) => {
            meta.extra.insert(key.into(), value);
        }
        None => {
            meta.extra.remove(key);
        }
    }
}

impl ThreadMeta {
    pub fn delegated_from(&self) -> Option<DelegatedFrom> {
        get(self, DELEGATED_KEY)
    }

    pub fn set_delegated_from(&mut self, value: Option<DelegatedFrom>) {
        set(self, DELEGATED_KEY, value)
    }

    pub fn scheduled_by(&self) -> Option<ScheduledBy> {
        get(self, SCHEDULED_KEY)
    }

    pub fn set_scheduled_by(&mut self, value: Option<ScheduledBy>) {
        set(self, SCHEDULED_KEY, value)
    }

    /// The chat's role (Learn's agents: `tutor`, `researcher`, …), whose
    /// instructions `EngineConfig::roles` adds to the standing ones.
    pub fn role(&self) -> Option<String> {
        get(self, ROLE_KEY)
    }

    pub fn set_role(&mut self, value: Option<String>) {
        set(self, ROLE_KEY, value)
    }

    /// How deep this chat is among chats agents started (0: the user's).
    pub fn depth(&self) -> u32 {
        self.delegated_from().map_or(0, |d| d.depth)
    }
}

impl Subagent {
    /// A chat an agent started (not a provider's subagent).
    pub fn is_chat(&self) -> bool {
        self.agent_type.as_deref() == Some(CHAT_AGENT)
    }
}

/// The parent's record id for the chat `child`.
pub fn task_id(child: &str) -> String {
    format!("chat:{child}")
}

/// The reply that ended `turn` (else the last reply after the last message
/// you sent): what the parent is told.
pub fn final_reply(record: &ThreadRecord, turn: Option<&str>) -> Option<String> {
    let in_turn = turn.and_then(|t| record.messages.iter().rev().find(|m| m.role == Role::Assistant && m.turn_id.as_deref() == Some(t)));
    let last = in_turn.or_else(|| {
        let after = record.messages.iter().rposition(|m| m.role == Role::User).map_or(0, |i| i + 1);
        record.messages[after.min(record.messages.len())..].iter().rev().find(|m| m.role == Role::Assistant)
    });
    last.map(|m| m.text.trim().to_owned()).filter(|t| !t.is_empty())
}

/// What a finished turn means for the parent's record.
pub fn status_of(turn: &ChatTurn) -> SubagentStatus {
    match turn.state {
        TurnState::Running => SubagentStatus::Running,
        TurnState::Completed => SubagentStatus::Completed,
        TurnState::Failed => SubagentStatus::Failed,
        TurnState::Interrupted => SubagentStatus::Stopped,
    }
}

/// The word for a status in notices and tool answers.
pub fn status_word(status: SubagentStatus) -> &'static str {
    match status {
        SubagentStatus::Pending => "starting",
        SubagentStatus::Running => "working",
        SubagentStatus::Waiting => "needs the user",
        SubagentStatus::Completed => "completed",
        SubagentStatus::Failed => "failed",
        SubagentStatus::Stopped => "stopped",
    }
}

/// The notice that wakes the parent when a chat it started ends (T3's
/// `delegatedCompletionWakeDetail`): the chat, its status and its final
/// reply when that fits [`WAKE_INLINE_BYTES`], else where to read it.
pub fn wake_text(child: &str, title: &str, status: SubagentStatus, reply: Option<&str>) -> String {
    let label = format!("The chat you started, “{title}” (chat {child}, brain-chat:{child}), ended [{}]", status_word(status));
    match reply {
        Some(reply) if label.len() + reply.len() + 2 <= WAKE_INLINE_BYTES => format!("{label}:\n{reply}"),
        Some(_) => format!("{label}. Its reply is long: read it with read_chat (chat {child})."),
        None => format!("{label}, with no reply."),
    }
}

/// The line a started chat's first message begins with, so its agent
/// knows it works for another chat (T3's rule: a child does the work
/// itself and starts no chats unless its task says to).
pub fn child_preface(parent_title: &str, parent: &str) -> String {
    format!(
        "(Started by the chat “{parent_title}” (brain-chat:{parent}); its agent reads your final reply. Do the work yourself: start no other chats unless this task asks you to.)"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn meta() -> ThreadMeta {
        serde_json::from_value(serde_json::json!({ "id": "c", "vault": "/v", "title": "Child", "createdAt": 1, "updatedAt": 1, "settings": { "mode": "auto-accept-edits" }, "status": "idle" })).unwrap()
    }

    fn message(role: Role, text: &str, turn: Option<&str>) -> Arc<ChatMessage> {
        Arc::new(ChatMessage {
            id: text.into(),
            role,
            text: text.into(),
            created_at: 1,
            turn_id: turn.map(str::to_owned),
            streaming: None,
            steer: None,
            context: None,
            workspace: None,
            images: None,
            files: None,
        })
    }

    #[test]
    fn origins_are_kept_in_the_meta_and_name_the_row() {
        let mut meta = meta();
        assert_eq!(ChatOrigin::of(&meta), None);
        let from =
            DelegatedFrom { thread: "p".into(), task: task_id("c"), depth: 1, wake: true, reported: None, delivered: Some("t1".into()) };
        meta.set_delegated_from(Some(from.clone()));
        meta.set_scheduled_by(Some(ScheduledBy { id: "s1".into(), title: "Morning".into() }));
        let stored: ThreadMeta = serde_json::from_value(serde_json::to_value(&meta).unwrap()).unwrap();
        assert_eq!(stored.delegated_from(), Some(from));
        assert_eq!(stored.depth(), 1);
        assert_eq!(ChatOrigin::of(&stored), Some(ChatOrigin { parent: Some("p".into()), schedule: Some("Morning".into()) }));
        meta.set_delegated_from(None);
        assert_eq!(meta.depth(), 0);
    }

    #[test]
    fn the_wake_names_the_chat_and_carries_its_reply_within_t3s_budget() {
        let short = wake_text("c1", "Research", SubagentStatus::Completed, Some("Done: three sources."));
        assert!(short.contains("“Research”") && short.contains("[completed]:\nDone: three sources."), "{short}");
        let long = "x".repeat(WAKE_INLINE_BYTES);
        let cut = wake_text("c1", "Research", SubagentStatus::Completed, Some(&long));
        assert!(cut.contains("read_chat") && cut.len() < 300, "{cut}");
        assert!(wake_text("c1", "R", SubagentStatus::Failed, None).contains("[failed], with no reply"));
    }

    #[test]
    fn the_final_reply_is_the_turns_last() {
        let meta = meta();
        let record = ThreadRecord {
            meta,
            messages: vec![
                message(Role::User, "go", None),
                message(Role::Assistant, "first", Some("t1")),
                message(Role::Assistant, "second", Some("t1")),
                message(Role::User, "again", None),
            ],
            activities: Vec::new(),
            turns: Vec::new(),
        };
        assert_eq!(final_reply(&record, Some("t1")).as_deref(), Some("second"));
        assert_eq!(final_reply(&record, Some("t2")), None);
    }
}
