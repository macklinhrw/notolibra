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

/// A reference as agents write it, read the way the vault's links are
/// (`vault_index::links::resolve_link`), so a click and the right-click
/// menu work on it: `<…>` unwrapped; a file's line suffix dropped (`:42`,
/// `:42:7`, `#L42`, `#L42-L50`, as Codex and Claude cite code); an absolute
/// path inside the vault made vault-relative, and one outside it a
/// `file://` address (it opens and reveals as any file outside the vault).
/// Anything else, as written.
pub fn agent_target(raw: &str, vault: &std::path::Path) -> String {
    use std::sync::LazyLock;
    static LINE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?::\d+(?::\d+)?|#L\d+(?:C\d+)?(?:-L?\d+(?:C\d+)?)?)$").unwrap());
    let target = raw.trim().trim_start_matches('<').trim_end_matches('>');
    let lower = target.to_ascii_lowercase();
    let scheme =
        lower.find(':').is_some_and(|at| at > 1 && lower[..at].chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')));
    if scheme && !lower.starts_with("file:") {
        return target.to_owned();
    }
    let mut path = target.strip_prefix("file://").unwrap_or(target).to_owned();
    // A line suffix, on a file with an extension (or any absolute path).
    if let Some(found) = LINE.find(&path) {
        let rest = &path[..found.start()];
        let named = rest.rsplit('/').next().is_some_and(|name| name.contains('.'));
        if named || rest.starts_with('/') {
            path.truncate(found.start());
        }
    }
    if !path.starts_with('/') {
        return path;
    }
    let decoded = percent_decode(&path);
    let file = std::path::PathBuf::from(&decoded);
    let roots = [vault.to_path_buf(), std::fs::canonicalize(vault).unwrap_or_else(|_| vault.to_path_buf())];
    let canonical = std::fs::canonicalize(&file).unwrap_or_else(|_| file.clone());
    for root in &roots {
        for candidate in [&file, &canonical] {
            if let Ok(relative) = candidate.strip_prefix(root) {
                return relative.to_string_lossy().replace('\\', "/").replace('%', "%25").replace('#', "%23");
            }
        }
    }
    let encoded: String = decoded
        .chars()
        .map(|c| match c {
            ' ' => "%20".to_owned(),
            '%' => "%25".to_owned(),
            '#' => "%23".to_owned(),
            '?' => "%3F".to_owned(),
            c => c.to_string(),
        })
        .collect();
    format!("file://{encoded}")
}

/// `%XX` escapes decoded (an agent may write a path either way).
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() && bytes[i + 1].is_ascii_hexdigit() && bytes[i + 2].is_ascii_hexdigit() {
            let hex = |b: u8| (b as char).to_digit(16).unwrap_or(0) as u8;
            out.push(hex(bytes[i + 1]) * 16 + hex(bytes[i + 2]));
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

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

#[cfg(test)]
mod agent_target_tests {
    use super::agent_target;
    use core::prelude::v1::test;

    #[test]
    fn agent_references_read_as_vault_links() {
        let vault = std::env::temp_dir().join(format!("agent-target-{}", std::process::id()));
        std::fs::create_dir_all(vault.join("src")).unwrap();
        let root = vault.to_string_lossy().into_owned();
        assert_eq!(agent_target(&format!("{root}/src/main.rs:42"), &vault), "src/main.rs");
        assert_eq!(agent_target(&format!("<{root}/src/main.rs#L10-L20>"), &vault), "src/main.rs");
        assert_eq!(agent_target(&format!("{root}/Ideas/Garden.md"), &vault), "Ideas/Garden.md");
        assert_eq!(agent_target("src/lib.rs:7:3", &vault), "src/lib.rs");
        assert_eq!(agent_target("/opt/other/My file.py:3", &vault), "file:///opt/other/My%20file.py");
        assert_eq!(agent_target("https://example.com/a#L3", &vault), "https://example.com/a#L3");
        assert_eq!(agent_target("brain-note:Garden", &vault), "brain-note:Garden");
        assert_eq!(agent_target("Ideas/Garden#Roots", &vault), "Ideas/Garden#Roots");
        let _ = std::fs::remove_dir_all(&vault);
    }
}
