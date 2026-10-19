//! Context records (`src/chat/capture.ts`): what an `@` choice or ⌘L puts
//! behind a chip, and what a live reference captures when the message is
//! sent. Each record is Electron's JSON shape (`src/shared/chat-context.ts`),
//! so stored messages stay interchangeable.

use chat_model::ContextRecord;
use serde_json::{Value, json};

/// Notes and code files are captured up to this many characters.
pub const MAX_CAPTURE: usize = 40_000;
/// A terminal's capture: its last lines, and at most so many characters.
pub const TERMINAL_LINES: usize = 400;

fn record(value: Value) -> ContextRecord {
    serde_json::from_value(value).expect("a context record")
}

/// `newContextId`: `<kind>_<12 hex>`.
pub fn new_id(kind: &str) -> String {
    chat_model::context::context_id(kind, uuid::Uuid::new_v4().as_u128())
}

/// A file's title: its name without `.md`, `.pdf` or `.epub`.
pub fn file_title(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    let lower = name.to_ascii_lowercase();
    for extension in [".md", ".pdf", ".epub"] {
        if lower.ends_with(extension) {
            return name[..name.len() - extension.len()].to_owned();
        }
    }
    name.to_owned()
}

/// What `@` can attach: notes, PDFs, books and code files.
pub fn mentionable(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".pdf") || lower.ends_with(".epub") || code_model::is_code_path(path)
}

fn language(path: &str) -> &'static str {
    code_model::language_of(path).map(|l| l.id).unwrap_or("plaintext")
}

/// `noteMention`: a file as a live reference (a note, a PDF or book, or a code file).
pub fn file_mention(path: &str) -> ContextRecord {
    let lower = path.to_ascii_lowercase();
    if code_model::is_code_path(path) {
        let title = path.rsplit('/').next().unwrap_or(path);
        return record(json!({ "kind": "code", "id": new_id("code"), "path": path, "title": title, "language": language(path) }));
    }
    if lower.ends_with(".pdf") || lower.ends_with(".epub") {
        let format = if lower.ends_with(".pdf") { "pdf" } else { "epub" };
        return record(json!({ "kind": "document", "id": new_id("document"), "path": path, "title": file_title(path), "format": format }));
    }
    record(json!({ "kind": "note", "id": new_id("note"), "path": path, "title": file_title(path) }))
}

/// `terminalMention`: a terminal's shell as a live reference.
pub fn terminal_mention(terminal: &str, title: &str) -> ContextRecord {
    record(json!({ "kind": "terminal", "id": new_id("terminal"), "terminal": terminal, "title": title }))
}

/// Chips name what was selected; whitespace-only selections are not context.
fn clean(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n").trim_start_matches('\n').trim_end().to_owned()
}

fn line_at(content: &str, offset: usize) -> usize {
    content[..offset.min(content.len())].matches('\n').count() + 1
}

/// `noteSelection`: offsets in the note's whole Markdown, frontmatter included.
pub fn note_selection(path: &str, content: &str, from: usize, to: usize) -> Option<ContextRecord> {
    let text = clean(content.get(from..to)?);
    if text.is_empty() {
        return None;
    }
    let range = json!({ "from": from, "to": to, "lineStart": line_at(content, from), "lineEnd": line_at(content, from.max(to.saturating_sub(1))) });
    Some(record(json!({ "kind": "note-selection", "id": new_id("note-selection"), "path": path, "title": file_title(path), "text": text, "range": range })))
}

/// `pdfSelections`: one record per page of the selection.
pub fn pdf_selection(path: &str, page: u32, label: Option<&str>, text: &str, link: String) -> Option<ContextRecord> {
    let text = clean(text);
    if text.is_empty() {
        return None;
    }
    let mut value = json!({ "kind": "pdf-selection", "id": new_id("pdf-selection"), "path": path, "title": file_title(path), "text": text, "page": page, "link": link });
    if let Some(label) = label.filter(|l| !l.is_empty()) {
        value["pageLabel"] = json!(label);
    }
    Some(record(value))
}

/// `epubSelection`, its link the reader's highlight link for the passage.
pub fn epub_selection(path: &str, book: &str, cfi: &str, chapter: &str, text: &str) -> Option<ContextRecord> {
    let text = clean(text);
    if text.is_empty() {
        return None;
    }
    let title = if book.is_empty() { file_title(path) } else { book.to_owned() };
    let label = if !chapter.is_empty() { chapter.to_owned() } else { title.clone() };
    let encoded = encode_cfi(cfi);
    let label = label.replace(['[', ']', '|', '\n', '\r'], " ");
    let link = format!("[[{}#cfi={encoded}&color=yellow|{}]]", path.replace('|', "%7C"), label.split_whitespace().collect::<Vec<_>>().join(" "));
    Some(record(json!({ "kind": "epub-selection", "id": new_id("epub-selection"), "path": path, "title": title, "text": text, "chapter": chapter, "cfi": cfi, "link": link })))
}

/// `encodeCfi`: `encodeURIComponent` with `/`, `!`, `,` and `:` kept readable.
fn encode_cfi(cfi: &str) -> String {
    let mut out = String::new();
    for byte in cfi.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' | b'/' | b',' | b':' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Lines selected in a code file, numbered from 1.
pub fn code_selection(path: &str, text: &str, line_start: usize, line_end: usize) -> Option<ContextRecord> {
    let text = clean(text);
    if text.is_empty() {
        return None;
    }
    let title = path.rsplit('/').next().unwrap_or(path);
    Some(record(json!({ "kind": "code-selection", "id": new_id("code-selection"), "path": path, "title": title, "language": language(path), "text": text, "lineStart": line_start, "lineEnd": line_end })))
}

/// Lines selected in a terminal, counted from the top of its scrollback.
pub fn terminal_selection(terminal: &str, title: &str, text: &str, line_start: usize, line_end: usize) -> Option<ContextRecord> {
    let text = clean(text);
    if text.is_empty() {
        return None;
    }
    Some(record(json!({ "kind": "terminal-selection", "id": new_id("terminal-selection"), "terminal": terminal, "title": title, "text": text, "lineStart": line_start, "lineEnd": line_end })))
}

/// A sha256 of the note's bytes, as its revision.
pub fn revision(content: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(content.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn cut(text: &str, limit: usize) -> (&str, bool) {
    if text.len() <= limit {
        return (text, false);
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (&text[..end], true)
}

/// A note's capture at send: its text (the open editor's draft, or the file).
pub fn capture_note(record: &mut ContextRecord, content: Option<(String, bool)>) {
    match content {
        Some((content, unsaved)) => {
            let (shown, truncated) = cut(&content, MAX_CAPTURE);
            record.fields.insert("capture".into(), json!({ "revision": revision(&content), "content": shown, "truncated": truncated, "unsaved": unsaved }));
        }
        None => {
            record.fields.insert("missing".into(), json!(true));
        }
    }
}

/// A code file's capture at send: the editor's text, unsaved edits included, or the file.
pub fn capture_code(record: &mut ContextRecord, content: Option<(String, bool)>) {
    match content {
        Some((content, unsaved)) => {
            let (shown, truncated) = cut(&content, MAX_CAPTURE);
            record.fields.insert("capture".into(), json!({ "content": shown, "lines": content.split('\n').count(), "truncated": truncated, "unsaved": unsaved }));
        }
        None => {
            record.fields.insert("missing".into(), json!(true));
        }
    }
}

/// A terminal's capture: its last 400 lines (at most 40,000 characters).
pub fn capture_terminal(record: &mut ContextRecord, lines: Option<(Vec<String>, Option<i32>)>) {
    let Some((all, exited)) = lines else {
        record.fields.insert("missing".into(), json!(true));
        return;
    };
    let mut kept: Vec<&str> = all[all.len().saturating_sub(TERMINAL_LINES)..].iter().map(String::as_str).collect();
    let mut text = kept.join("\n");
    if text.len() > MAX_CAPTURE {
        let mut start = text.len() - MAX_CAPTURE;
        while !text.is_char_boundary(start) {
            start += 1;
        }
        let tail = &text[start..];
        let tail = tail.find('\n').map(|i| &tail[i + 1..]).unwrap_or(tail).to_owned();
        text = tail;
        kept = text.split('\n').collect();
    }
    let count = kept.len();
    let mut capture = json!({ "text": text, "lines": count, "truncated": count < all.len() });
    if let Some(code) = exited {
        capture["exited"] = json!(code);
    }
    record.fields.insert("capture".into(), capture);
}

/// A document's capture: where the reader is.
pub fn capture_document(record: &mut ContextRecord, location: String) {
    record.fields.insert("capture".into(), json!({ "location": location }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mentions_and_selections() {
        let note = file_mention("Ideas/Garden.md");
        assert_eq!((note.kind.as_str(), note.text("title")), ("note", Some("Garden")));
        assert!(note.id.starts_with("note_") && note.id.len() == "note_".len() + 12);
        assert_eq!(file_mention("Papers/A.pdf").text("format"), Some("pdf"));
        let code = file_mention("src/main.rs");
        assert_eq!((code.kind.as_str(), code.text("language")), ("code", Some("rust")));
        let selection = note_selection("Ideas/Garden.md", "# Garden\n\nEvergreen notes.\n", 10, 26).unwrap();
        assert_eq!(chat_model::context::record_label(&selection), "Garden line 3");
        assert!(note_selection("a.md", "a   \n", 1, 4).is_none());
        let mut terminal = terminal_mention("t1", "Terminal");
        capture_terminal(&mut terminal, Some(((0..500).map(|i| format!("line {i}")).collect(), None)));
        let capture = terminal.object("capture").unwrap();
        assert_eq!((capture["lines"].as_u64(), capture["truncated"].as_bool()), (Some(400), Some(true)));
    }
}
