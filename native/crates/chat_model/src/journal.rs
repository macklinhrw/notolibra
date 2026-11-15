//! The store's change records (docs/native-chat.md, D5): one JSON line per
//! change since the last snapshot. The engine emits them; the store appends
//! and replays them with [`apply`], so both agree on what a line means.

use crate::types::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum JournalEntry {
    /// The thread's meta, replaced whole.
    Meta {
        meta: ThreadMeta,
    },
    /// A message, inserted or replaced.
    Message {
        message: ChatMessage,
    },
    /// Text appended to a message (a streamed reply).
    Append {
        id: String,
        text: String,
    },
    Activity {
        activity: ChatActivity,
    },
    Turn {
        turn: ChatTurn,
    },
    /// The history cut back (a rewind): these lists replace the thread's.
    History {
        messages: Vec<ChatMessage>,
        activities: Vec<ChatActivity>,
        turns: Vec<ChatTurn>,
    },
}

/// Applies one change.
pub fn apply(record: &mut ThreadRecord, entry: &JournalEntry) {
    match entry {
        JournalEntry::Meta { meta } => record.meta = meta.clone(),
        JournalEntry::Message { message } => match record.messages.iter_mut().find(|m| m.id == message.id) {
            Some(existing) => *existing = Arc::new(message.clone()),
            None => record.messages.push(Arc::new(message.clone())),
        },
        JournalEntry::Append { id, text } => {
            if let Some(existing) = record.messages.iter_mut().rev().find(|m| &m.id == id) {
                Arc::make_mut(existing).text.push_str(text);
            }
        }
        JournalEntry::Activity { activity } => match record.activities.iter_mut().find(|a| a.id == activity.id) {
            Some(existing) => *existing = Arc::new(activity.clone()),
            None => record.activities.push(Arc::new(activity.clone())),
        },
        JournalEntry::Turn { turn } => match record.turns.iter_mut().find(|t| t.id == turn.id) {
            Some(existing) => *existing = turn.clone(),
            None => record.turns.push(turn.clone()),
        },
        JournalEntry::History { messages, activities, turns } => {
            record.messages = messages.iter().cloned().map(Arc::new).collect();
            record.activities = activities.iter().cloned().map(Arc::new).collect();
            record.turns = turns.clone();
        }
    }
}

/// Merges a batch before it is written: adjacent appends to one message
/// join, and a later whole record (meta, message, activity or turn)
/// supersedes earlier ones for the same id. Applying the result gives the
/// same thread as applying the batch.
pub fn coalesce(entries: Vec<JournalEntry>) -> Vec<JournalEntry> {
    use std::collections::HashMap;
    // The last index of each whole record, by (kind, id).
    let mut last: HashMap<(u8, String), usize> = HashMap::new();
    for (index, entry) in entries.iter().enumerate() {
        let key = match entry {
            JournalEntry::Meta { .. } => (0, String::new()),
            JournalEntry::Message { message } => (1, message.id.clone()),
            JournalEntry::Activity { activity } => (2, activity.id.clone()),
            JournalEntry::Turn { turn } => (3, turn.id.clone()),
            JournalEntry::Append { .. } | JournalEntry::History { .. } => continue,
        };
        last.insert(key, index);
    }
    // A history replacement orders everything around it; keep batches with one as they are.
    if entries.iter().any(|e| matches!(e, JournalEntry::History { .. })) {
        return entries;
    }
    let mut out: Vec<JournalEntry> = Vec::with_capacity(entries.len());
    for (index, entry) in entries.into_iter().enumerate() {
        let superseded = match &entry {
            JournalEntry::Meta { .. } => last.get(&(0, String::new())) != Some(&index),
            JournalEntry::Message { message } => last.get(&(1, message.id.clone())) != Some(&index),
            JournalEntry::Activity { activity } => last.get(&(2, activity.id.clone())) != Some(&index),
            JournalEntry::Turn { turn } => last.get(&(3, turn.id.clone())) != Some(&index),
            // Text before a later whole message is in that message.
            JournalEntry::Append { id, .. } => last.get(&(1, id.clone())).is_some_and(|&at| at > index),
            JournalEntry::History { .. } => false,
        };
        if superseded {
            continue;
        }
        if let JournalEntry::Append { id, text } = &entry
            && let Some(JournalEntry::Append { id: previous, text: joined }) = out.last_mut()
            && previous == id
        {
            joined.push_str(text);
            continue;
        }
        out.push(entry);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn thread() -> ThreadRecord {
        serde_json::from_value(json!({ "id": "t", "vault": "/v", "title": "T", "createdAt": 1, "updatedAt": 1, "settings": { "mode": "approval-required" }, "status": "idle",
            "messages": [], "activities": [], "turns": [] }))
        .unwrap()
    }

    fn message(id: &str, text: &str) -> ChatMessage {
        ChatMessage {
            id: id.into(),
            role: Role::Assistant,
            text: text.into(),
            created_at: 2,
            turn_id: Some("turn".into()),
            streaming: Some(true),
            steer: None,
            context: None,
            workspace: None,
            images: None,
            files: None,
        }
    }

    #[test]
    fn coalescing_keeps_the_result() {
        let mut meta = thread().meta;
        meta.title = "Renamed".into();
        let batch = vec![
            JournalEntry::Message { message: message("a", "He") },
            JournalEntry::Append { id: "a".into(), text: "l".into() },
            JournalEntry::Append { id: "a".into(), text: "lo".into() },
            JournalEntry::Meta { meta: thread().meta },
            JournalEntry::Append { id: "a".into(), text: "!".into() },
            JournalEntry::Meta { meta: meta.clone() },
        ];
        let (mut one, mut two) = (thread(), thread());
        for entry in &batch {
            apply(&mut one, entry);
        }
        let merged = coalesce(batch);
        assert_eq!(merged.len(), 3, "{merged:?}");
        for entry in &merged {
            apply(&mut two, entry);
        }
        assert_eq!(one, two);
        assert_eq!(two.messages[0].text, "Hello!");
        assert_eq!(two.meta.title, "Renamed");
    }
}
