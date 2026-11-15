//! Links to chats and to their messages (docs/native-chat.md, "Links";
//! T3 Code's `t3-thread://` links, "Copy thread chip" and "Copy prompt
//! link", and its `t3-citation://` back-links at `125b619`; behaviour only,
//! nothing copied). The app opens them wherever a link can be clicked: in a
//! chat's messages, in notes (the conversation notes too), and from the
//! palette.
//!
//! - `brain-chat:<chat>`: a chat.
//! - `brain-chat-message:<chat>/<message>`: a message in it, scrolled to.
//!   With `?quote=<text>` (a citation's back-link) the passage is found in
//!   the message and marked. Electron wrote `brain-chat-message:<message>`
//!   for a reply in the same chat; a link without a chat is found by its
//!   message.
//!
//! Ids and the quote are percent-encoded (everything but letters, digits
//! and `-_.~`), so a link is one Markdown link destination.

/// The scheme of a link to a chat.
pub const CHAT: &str = "brain-chat:";
/// The scheme of a link to a message (the one Electron's chips used).
pub const MESSAGE: &str = "brain-chat-message:";

/// The longest quote a back-link carries; a longer passage keeps its start.
pub const QUOTE_LIMIT: usize = 400;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatLink {
    Chat {
        thread: String,
    },
    /// `thread`: `None` for Electron's links, which name only the message.
    Message {
        thread: Option<String>,
        message: String,
        quote: Option<String>,
    },
}

impl ChatLink {
    pub fn thread(&self) -> Option<&str> {
        match self {
            ChatLink::Chat { thread } => Some(thread),
            ChatLink::Message { thread, .. } => thread.as_deref(),
        }
    }

    pub fn href(&self) -> String {
        match self {
            ChatLink::Chat { thread } => chat_href(thread),
            ChatLink::Message { thread: Some(thread), message, quote } => message_href(thread, message, quote.as_deref()),
            ChatLink::Message { thread: None, message, .. } => format!("{MESSAGE}{}", encode(message)),
        }
    }
}

/// Percent-encodes everything but `A–Z a–z 0–9 - _ . ~`.
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

pub fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub fn chat_href(thread: &str) -> String {
    format!("{CHAT}{}", encode(thread))
}

/// A message's link; `quote` (cut at [`QUOTE_LIMIT`]) marks a passage in it.
pub fn message_href(thread: &str, message: &str, quote: Option<&str>) -> String {
    let mut href = format!("{MESSAGE}{}/{}", encode(thread), encode(message));
    if let Some(quote) = quote.map(str::trim).filter(|q| !q.is_empty()) {
        let cut: String = quote.chars().take(QUOTE_LIMIT).collect();
        href.push_str("?quote=");
        href.push_str(&encode(&cut));
    }
    href
}

/// Whether `href` is a chat or message link (before parsing it).
pub fn is_chat_link(href: &str) -> bool {
    let lower = href.get(..MESSAGE.len().min(href.len())).map(str::to_ascii_lowercase).unwrap_or_default();
    lower.starts_with(CHAT) || lower.starts_with(MESSAGE)
}

fn strip_scheme<'a>(href: &'a str, scheme: &str) -> Option<&'a str> {
    let head = href.get(..scheme.len())?;
    head.eq_ignore_ascii_case(scheme).then(|| &href[scheme.len()..])
}

pub fn parse(href: &str) -> Option<ChatLink> {
    let href = href.trim();
    if let Some(rest) = strip_scheme(href, MESSAGE) {
        let rest = rest.trim_start_matches('/');
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let quote = query.split('&').find_map(|pair| pair.strip_prefix("quote=")).and_then(decode).filter(|q| !q.is_empty());
        let (thread, message) = match path.split_once('/') {
            Some((thread, message)) => (Some(decode(thread)?).filter(|t| !t.is_empty()), decode(message)?),
            None => (None, decode(path)?),
        };
        if message.is_empty() {
            return thread.map(|thread| ChatLink::Chat { thread });
        }
        return Some(ChatLink::Message { thread, message, quote });
    }
    let rest = strip_scheme(href, CHAT)?.trim_start_matches('/');
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let thread = decode(rest)?;
    (!thread.is_empty()).then_some(ChatLink::Chat { thread })
}

/// The part of a quote a back-link finds and marks: its first line with
/// text, as the chat draws it (Markdown marks out), at most 200 characters.
/// (Find in chat matches within a line.)
pub fn passage(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !crate::lifecycle::preview_text(l).is_empty()).unwrap_or("");
    crate::lifecycle::preview_text(line).chars().take(200).collect()
}

/// A Markdown link: `[label](href)`, the label's brackets and line breaks out.
pub fn markdown_link(label: &str, href: &str) -> String {
    let clean: String = label.chars().map(|c| if matches!(c, '[' | ']' | '\r' | '\n') { ' ' } else { c }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = if clean.is_empty() { "Chat".to_owned() } else { clean };
    format!("[{clean}]({href})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_round_trip_with_odd_ids_and_quotes() {
        let chat = ChatLink::Chat { thread: "0b7e-4c".into() };
        assert_eq!(chat.href(), "brain-chat:0b7e-4c");
        assert_eq!(parse(&chat.href()), Some(chat));
        let message = ChatLink::Message {
            thread: Some("t 1".into()),
            message: "assistant:msg_01/x".into(),
            quote: Some("A (quoted) line & more\nsecond".into()),
        };
        let href = message.href();
        assert_eq!(href, "brain-chat-message:t%201/assistant%3Amsg_01%2Fx?quote=A%20%28quoted%29%20line%20%26%20more%0Asecond");
        assert!(!href.contains([' ', '(', ')', '[', ']']));
        assert_eq!(parse(&href), Some(message));
    }

    #[test]
    fn electrons_message_links_name_only_the_message() {
        assert_eq!(parse("brain-chat-message:reply-42"), Some(ChatLink::Message { thread: None, message: "reply-42".into(), quote: None }));
        assert_eq!(parse("BRAIN-CHAT:abc"), Some(ChatLink::Chat { thread: "abc".into() }));
        assert_eq!(parse("brain-chat:"), None);
        assert_eq!(parse("https://example.invalid"), None);
        assert!(is_chat_link("brain-chat-message:x") && is_chat_link("brain-chat:x") && !is_chat_link("brain-context://v1/note/x"));
    }

    #[test]
    fn long_quotes_keep_their_start_and_labels_stay_one_line() {
        let quote = "word ".repeat(200);
        let href = message_href("t", "m", Some(&quote));
        let Some(ChatLink::Message { quote: Some(kept), .. }) = parse(&href) else { panic!() };
        assert_eq!(kept.chars().count(), QUOTE_LIMIT);
        assert_eq!(markdown_link("A [title]\nhere", "brain-chat:t"), "[A title here](brain-chat:t)");
    }

    fn record(value: serde_json::Value) -> crate::ContextRecord {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn chat_chips_and_citations_reach_the_agent_and_the_note() {
        let chat = record(
            serde_json::json!({ "kind": "chat", "id": "chat_0a1b2c3d4e5f", "thread": "t-9", "title": "Garden plans", "note": "Conversations/2026-10-28 Garden plans.md" }),
        );
        let quote = record(
            serde_json::json!({ "kind": "chat-quote", "id": "chat-quote_0a1b2c3d4e5f", "thread": "t-9", "message": "assistant:m2", "title": "Garden plans", "role": "assistant",
            "text": "**Ferns** like shade.\nWater weekly.", "comment": "Is this right for my balcony?", "note": "Conversations/2026-10-28 Garden plans.md" }),
        );
        let text = format!(
            "Compare {} with {}",
            crate::context::context_link("chat", &chat.id, &crate::context::record_label(&chat)),
            crate::context::context_link("chat-quote", &quote.id, &crate::context::record_label(&quote))
        );
        assert_eq!(crate::context::context_references(&text).len(), 2);
        assert_eq!(crate::context::record_label(&quote), "Is this right for my balcony?");
        let sent = crate::context::project_prompt(&text, &[chat.clone(), quote.clone()], None);
        assert!(sent.contains("[Chat: Garden plans; ref=chat_0a1b2c3d4e5f]"), "{sent}");
        assert!(sent.contains("conversation note: Conversations/2026-10-28 Garden plans.md (the whole chat as Markdown"), "{sent}");
        assert!(sent.contains("link: brain-chat:t-9"), "{sent}");
        assert!(sent.contains("source: a reply in the chat “Garden plans”"), "{sent}");
        assert!(sent.contains("\n  **Ferns** like shade.\n  Water weekly.\n"), "{sent}");
        assert!(sent.contains("the user's comment on the quote") && sent.contains("\n  Is this right for my balcony?\n"), "{sent}");
        let message: crate::ChatMessage = serde_json::from_value(
            serde_json::json!({ "id": "u1", "role": "user", "text": text, "createdAt": 1_800_000_000_000i64, "context": [chat, quote] }),
        )
        .unwrap();
        let note = crate::note::conversation_turns(&[&message], &[], "/v", 1_800_000_000_000, "Codex");
        assert!(note.contains("Compare [[Conversations/2026-10-28 Garden plans|Garden plans]] with [Garden plans](brain-chat-message:t-9/assistant%3Am2?quote=Ferns%20like%20shade.)"), "{note}");
        assert!(note.contains("> [!quote] [Garden plans](brain-chat-message:t-9/assistant%3Am2?quote=Ferns%20like%20shade.)\n> **Ferns** like shade.\n> Water weekly.\n>\n> *Comment:* Is this right for my balcony?"), "{note}");
    }
}
