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

/// A web page open in a browser tab (`tab`, its pane id), as a chip; its
/// readable text is captured when it is attached (`capture_web_page`).
pub fn web_page_mention(url: &str, title: &str, tab: &str) -> ContextRecord {
    let title = if title.trim().is_empty() { url } else { title.trim() };
    record(json!({ "kind": "web-page", "id": new_id("web-page"), "url": url, "title": title, "tab": tab }))
}

/// `tasksMention`: the Tasks applet's days `from`–`to` (and a project, by
/// name), captured at send with the schedule and how to change it.
pub fn tasks_mention(title: &str, from: &str, to: &str, project: Option<&str>) -> ContextRecord {
    let mut value = json!({ "kind": "tasks", "id": new_id("tasks"), "title": title, "from": from, "to": to });
    if let Some(project) = project {
        value["project"] = json!(project);
    }
    record(value)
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
    let range =
        json!({ "from": from, "to": to, "lineStart": line_at(content, from), "lineEnd": line_at(content, from.max(to.saturating_sub(1))) });
    Some(record(
        json!({ "kind": "note-selection", "id": new_id("note-selection"), "path": path, "title": file_title(path), "text": text, "range": range }),
    ))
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

/// An area marked on a PDF page (`rect` in PDF points), with the text read
/// inside it, which may be empty (a figure): a `pdf-selection` that knows
/// its box. Its picture goes beside it as an image named `picture`.
pub fn pdf_area(path: &str, page: u32, label: Option<&str>, text: &str, rect: [f64; 4], link: String, picture: &str) -> ContextRecord {
    let mut value = json!({
        "kind": "pdf-selection", "id": new_id("pdf-selection"), "path": path, "title": file_title(path), "text": clean(text), "page": page, "link": link,
        "area": { "x0": rect[0], "y0": rect[1], "x1": rect[2], "y1": rect[3] }, "picture": picture,
    });
    if let Some(label) = label.filter(|l| !l.is_empty()) {
        value["pageLabel"] = json!(label);
    }
    record(value)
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
    let link =
        format!("[[{}#cfi={encoded}&color=yellow|{}]]", path.replace('|', "%7C"), label.split_whitespace().collect::<Vec<_>>().join(" "));
    Some(record(
        json!({ "kind": "epub-selection", "id": new_id("epub-selection"), "path": path, "title": title, "text": text, "chapter": chapter, "cfi": cfi, "link": link }),
    ))
}

/// `encodeCfi`: `encodeURIComponent` with `/`, `!`, `,` and `:` kept readable.
fn encode_cfi(cfi: &str) -> String {
    let mut out = String::new();
    for byte in cfi.bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')'
            | b'/'
            | b','
            | b':' => out.push(byte as char),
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
    Some(record(
        json!({ "kind": "code-selection", "id": new_id("code-selection"), "path": path, "title": title, "language": language(path), "text": text, "lineStart": line_start, "lineEnd": line_end }),
    ))
}

/// Lines selected in a notebook cell: a code selection that names its
/// cell (from 1), its lines counted within the cell.
pub fn notebook_selection(path: &str, cell: usize, language: &str, text: &str, line_start: usize, line_end: usize) -> Option<ContextRecord> {
    let mut record = code_selection(path, text, line_start, line_end)?;
    record.fields.insert("cell".into(), json!(cell));
    record.fields.insert("language".into(), json!(language));
    Some(record)
}

/// Lines selected in a terminal, counted from the top of its scrollback.
pub fn terminal_selection(terminal: &str, title: &str, text: &str, line_start: usize, line_end: usize) -> Option<ContextRecord> {
    let text = clean(text);
    if text.is_empty() {
        return None;
    }
    Some(record(
        json!({ "kind": "terminal-selection", "id": new_id("terminal-selection"), "terminal": terminal, "title": title, "text": text, "lineStart": line_start, "lineEnd": line_end }),
    ))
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
            record.fields.insert(
                "capture".into(),
                json!({ "revision": revision(&content), "content": shown, "truncated": truncated, "unsaved": unsaved }),
            );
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
            record.fields.insert(
                "capture".into(),
                json!({ "content": shown, "lines": content.split('\n').count(), "truncated": truncated, "unsaved": unsaved }),
            );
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

/// A Tasks chip's capture: its days described for the agent.
pub fn capture_tasks(record: &mut ContextRecord, text: String) {
    record.fields.insert("capture".into(), json!({ "text": text }));
}

/// A web page's capture: its readable Markdown (at most 40,000 bytes) and
/// what is selected on it, or why it couldn't be read.
pub fn capture_web_page(record: &mut ContextRecord, page: Result<crate::web_views::PageText, String>) {
    let capture = match page {
        Ok(page) => {
            let (shown, truncated) = cut(&page.markdown, MAX_CAPTURE);
            if !page.title.trim().is_empty() {
                record.fields.insert("title".into(), json!(page.title.trim()));
            }
            record.fields.insert("url".into(), json!(page.url));
            let mut capture = json!({ "content": shown, "truncated": truncated });
            if let Some(selection) = page.selection.filter(|s| !s.trim().is_empty()) {
                capture["selection"] = json!(cut(&selection, MAX_CAPTURE).0);
            }
            capture
        }
        Err(error) => json!({ "error": error }),
    };
    record.fields.insert("capture".into(), capture);
}

/// Where a book's reader is, for the `@` menu: "chapter · p. 6/7 · 42%".
pub fn book_place_label(info: &epub_engine::book::SpreadInfo) -> String {
    let mut parts = Vec::new();
    if !info.chapter.trim().is_empty() {
        parts.push(info.chapter.trim().to_owned());
    }
    if info.pages > 0 {
        parts.push(format!("p. {}/{}", info.page, info.pages));
    }
    parts.push(format!("{}%", (info.fraction * 100.).round() as i64));
    parts.join(" · ")
}

/// A book chip mentioned while the book is open: the reader's place then
/// (Macklin, October 22, 2026: "i should be able to mention the exact
/// location/chapter i am on and overall reading progress"), and the book's
/// own title. [`place_text`] adds the chapter's number and the page's text.
pub fn place_in_book(record: &mut ContextRecord, title: &str, info: &epub_engine::book::SpreadInfo) {
    if !title.trim().is_empty() {
        record.fields.insert("title".into(), json!(title.trim()));
    }
    record.fields.insert(
        "position".into(),
        json!({ "cfi": info.cfi, "start": info.start, "end": info.end, "chapter": info.chapter.trim(), "page": info.page, "pages": info.pages, "fraction": info.fraction }),
    );
}

/// The book chip's place, read from the book off the UI thread: the
/// chapter's number in document_outline (of `chapters`), the character
/// offset there (read_book's), and the text on screen.
pub fn place_text(record: &mut ContextRecord, number: usize, chapters: usize, offset: usize, text: &str) {
    let Some(Value::Object(position)) = record.fields.get_mut("position") else { return };
    position.insert("chapterNumber".into(), json!(number));
    position.insert("chapters".into(), json!(chapters));
    position.insert("offset".into(), json!(offset));
    let text = clean(text);
    if !text.is_empty() {
        position.insert("text".into(), json!(cut(&text, MAX_CAPTURE).0));
    }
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
