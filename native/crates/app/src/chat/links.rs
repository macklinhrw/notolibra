//! Links to chats and messages, chat chips and citations, on the app's side
//! (docs/native-chat.md, October 28, 2026, "Chat links, @-mentioning chats
//! and Cite"; the scheme is `chat_model::links`). T3 Code's "Copy thread
//! chip", "Copy prompt link", thread mentions and assistant citations at
//! `125b619`, behaviour only.
//!
//! - **Copy link** (the chat list's row menu, a message's meta row) copies
//!   a Markdown link, `[Title](brain-chat:<chat>)` or
//!   `[Title · reply 14:02](brain-chat-message:<chat>/<message>)`, which
//!   opens from a note, a chat or the palette.
//! - **`@` a chat**: a `chat` chip; the agent gets its title, its link and
//!   its conversation note's path, to read it (T3 sends a thread's id and
//!   `t3_thread_read`; our chats are notes in the vault).
//! - **Cite** a passage: a `chat-quote` chip holding the text, the chat, the
//!   message and an optional comment; its back-link
//!   (`brain-chat-message:…?quote=…`) opens the chat at the message with the
//!   passage marked by Find in chat, loading the chat if it isn't in memory.

use chat_model::ContextRecord;
use chat_model::links;
use gpui_kit::*;
use serde_json::{Map, Value};

/// A record from its kind, id and fields.
fn record(kind: &str, fields: Map<String, Value>) -> ContextRecord {
    ContextRecord { kind: kind.into(), id: super::records::new_id(kind), fields }
}

/// The chip for another chat (`@`): its title, link and conversation note.
pub fn chat_mention(thread: &str, title: &str, note: Option<&str>) -> ContextRecord {
    let mut fields = Map::new();
    fields.insert("thread".into(), thread.into());
    fields.insert("title".into(), title.into());
    if let Some(note) = note.filter(|n| !n.is_empty()) {
        fields.insert("note".into(), note.into());
    }
    record("chat", fields)
}

/// What a citation quotes.
pub struct Quote<'a> {
    pub thread: &'a str,
    pub message: &'a str,
    pub title: &'a str,
    pub assistant: bool,
    pub text: &'a str,
    pub note: Option<&'a str>,
}

/// The chip for a passage cited from a chat (Cite).
pub fn citation(quote: Quote) -> ContextRecord {
    let mut fields = Map::new();
    fields.insert("thread".into(), quote.thread.into());
    fields.insert("message".into(), quote.message.into());
    fields.insert("title".into(), quote.title.into());
    fields.insert("role".into(), if quote.assistant { "assistant" } else { "user" }.into());
    fields.insert("text".into(), quote.text.into());
    if let Some(note) = quote.note.filter(|n| !n.is_empty()) {
        fields.insert("note".into(), note.into());
    }
    record("chat-quote", fields)
}

/// A chip's back-link: a chat chip's chat, a citation's passage.
pub fn chip_target(record: &ContextRecord) -> Option<String> {
    match record.kind.as_str() {
        "chat" => Some(links::chat_href(record.text("thread")?)),
        "chat-quote" => Some(chat_model::note::quote_href(record)),
        _ => None,
    }
}

/// Copy link: a chat as a Markdown link.
pub fn copy_chat_link(thread: &str, title: &str, cx: &mut App) -> String {
    let text = links::markdown_link(title, &links::chat_href(thread));
    crate::app_clipboard::write_text(text.clone(), cx);
    text
}

/// Copy link: a message as a Markdown link, labelled with its chat and time.
pub fn copy_message_link(thread: &str, title: &str, message: &chat_model::ChatMessage, cx: &mut App) -> String {
    let who = if message.role == chat_model::Role::User { "message" } else { "reply" };
    let time = chat_model::note::local_time(message.created_at);
    let text = links::markdown_link(&format!("{title} · {who} {time}"), &links::message_href(thread, &message.id, None));
    crate::app_clipboard::write_text(text.clone(), cx);
    text
}
