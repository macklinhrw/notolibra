//! Composer context (`src/shared/chat-context.ts`): a prompt is one flat
//! Markdown string and each chip is a link
//! `[label](brain-context://v1/<kind>/<id>)`; the payload behind a chip
//! travels beside the text as a [`ContextRecord`] and is projected into the
//! provider's envelope only when the turn is sent. Reimplemented from the
//! Electron port of T3 Code's composer model (upstream 371b52d, MIT).

use crate::types::ContextRecord;
use regex::Regex;
use std::sync::LazyLock;

pub const CONTEXT_KINDS: [&str; 11] = [
    "note",
    "document",
    "note-selection",
    "pdf-selection",
    "epub-selection",
    "code-selection",
    "code",
    "terminal",
    "terminal-selection",
    "tasks",
    "reply-selection",
];

static REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"\[([^\[\]\n]{{0,200}})\]\(brain-context://v1/({})/([a-z0-9_-]{{1,80}})\)",
        CONTEXT_KINDS.map(regex::escape).join("|")
    ))
    .unwrap()
});

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextReference {
    pub start: usize,
    pub end: usize,
    pub label: String,
    pub kind: String,
    pub id: String,
}

/// `contextReferences`: the chips in a prompt, in order.
pub fn context_references(text: &str) -> Vec<ContextReference> {
    REFERENCE
        .captures_iter(text)
        .map(|c| {
            let whole = c.get(0).unwrap();
            ContextReference { start: whole.start(), end: whole.end(), label: c[1].to_owned(), kind: c[2].to_owned(), id: c[3].to_owned() }
        })
        .collect()
}

/// `contextLabel`: a chip's label, one line, at most 200 characters.
pub fn context_label(label: &str) -> String {
    let cleaned: String = label.chars().map(|c| if matches!(c, '[' | ']' | '\r' | '\n') { ' ' } else { c }).collect();
    let label: String = collapse_whitespace(&cleaned).chars().take(200).collect();
    if label.is_empty() { "Context".into() } else { label }
}

/// `contextLink`: the chip as it sits in the prompt.
pub fn context_link(kind: &str, id: &str, label: &str) -> String {
    format!("[{}](brain-context://v1/{kind}/{id})", context_label(label))
}

/// `newContextId`'s shape: `<kind>_<12 hex>`, from a random seed the caller supplies.
pub fn context_id(kind: &str, seed: u128) -> String {
    format!("{kind}_{:012x}", seed & 0xffff_ffff_ffff)
}

/// `recordLabel`: a chip's label, short enough to sit inline with prose.
pub fn record_label(record: &ContextRecord) -> String {
    let title = record.text("title").unwrap_or("").to_owned();
    match record.kind.as_str() {
        "note-selection" => match record.object("range") {
            Some(range) => {
                let n = |k: &str| range.get(k).and_then(|v| v.as_f64()).unwrap_or(0.) as i64;
                format!("{title} {}", lines(n("lineStart"), n("lineEnd")))
            }
            None => format!("{title} selection"),
        },
        "pdf-selection" => format!("{title} p. {}", record.text("pageLabel").map(str::to_owned).unwrap_or_else(|| int(record, "page").to_string())),
        "epub-selection" => match record.text("chapter").filter(|c| !c.is_empty()) {
            Some(chapter) => format!("{title} · {chapter}"),
            None => title,
        },
        "code-selection" | "terminal-selection" => format!("{title} {}", lines(int(record, "lineStart"), int(record, "lineEnd"))),
        "reply-selection" => format!("{title} selection"),
        _ => title,
    }
}

/// What a chip shows (`chipParts`): kind badge, title and scope.
#[derive(Clone, Debug, PartialEq)]
pub struct ChipParts {
    pub badge: String,
    pub title: String,
    pub scope: Option<String>,
    pub live: bool,
    pub path: Option<String>,
    pub excerpt: Option<String>,
}

/// `chipParts`: the chip for a record, or, without one, for its kind and label.
pub fn chip_parts(record: Option<&ContextRecord>, kind: &str, label: &str) -> ChipParts {
    let Some(record) = record else {
        let badge = if kind == "document" {
            "file"
        } else if kind.starts_with("pdf") {
            "pdf"
        } else if kind.starts_with("epub") {
            "book"
        } else if kind.starts_with("code") {
            "code"
        } else if kind.starts_with("terminal") {
            "term"
        } else if kind == "tasks" {
            "tasks"
        } else if kind == "reply-selection" {
            "reply"
        } else {
            "note"
        };
        return ChipParts { badge: badge.into(), title: label.into(), scope: None, live: false, path: None, excerpt: None };
    };
    let title = record.text("title").unwrap_or("").to_owned();
    let path = record.text("path").map(str::to_owned);
    let text = record.text("text").map(str::to_owned);
    let capture = record.object("capture");
    let ctext = |key: &str| capture.and_then(|c| c.get(key)).and_then(|v| v.as_str()).map(str::to_owned);
    let first = |text: Option<String>, n: usize| text.map(|t| t.split('\n').take(n).collect::<Vec<_>>().join("\n"));
    let parts = |badge: &str, scope: Option<String>, live: bool, path: Option<String>, excerpt: Option<String>| ChipParts { badge: badge.into(), title: title.clone(), scope, live, path, excerpt };
    match record.kind.as_str() {
        "note" => parts("note", Some("live".into()), true, path, ctext("content").map(|c| c.chars().take(280).collect())),
        "document" => parts(if record.text("format") == Some("pdf") { "pdf" } else { "book" }, Some("live".into()), true, path, ctext("location").map(|l| format!("Reading location: {l}"))),
        "note-selection" => {
            let scope = record.object("range").map(|range| {
                let n = |k: &str| range.get(k).and_then(|v| v.as_f64()).unwrap_or(0.) as i64;
                lines(n("lineStart"), n("lineEnd"))
            });
            parts("note", Some(scope.unwrap_or_else(|| "selection".into())), false, path, text)
        }
        "pdf-selection" => parts("pdf", Some(format!("p. {}", record.text("pageLabel").map(str::to_owned).unwrap_or_else(|| int(record, "page").to_string()))), false, path, text),
        "epub-selection" => parts("book", Some(record.text("chapter").filter(|c| !c.is_empty()).unwrap_or("selection").to_owned()), false, path, text),
        "code" => parts("code", Some("live".into()), true, path, first(ctext("content"), 14)),
        "code-selection" => parts("code", Some(lines(int(record, "lineStart"), int(record, "lineEnd"))), false, path, text),
        "terminal" => {
            let excerpt = ctext("text").map(|t| {
                let lines: Vec<&str> = t.split('\n').collect();
                lines[lines.len().saturating_sub(12)..].join("\n")
            });
            parts("term", Some("live".into()), true, ctext("cwd"), excerpt)
        }
        "terminal-selection" => parts("term", Some(lines(int(record, "lineStart"), int(record, "lineEnd"))), false, None, text),
        "tasks" => parts("tasks", Some("live".into()), true, None, first(ctext("text"), 14)),
        "reply-selection" => parts("reply", Some("selection".into()), false, None, text),
        _ => parts("note", None, false, path, None),
    }
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `plainPrompt`: the prompt as readable text, chips replaced by their labels.
pub fn plain_prompt(text: &str) -> String {
    let mut result = String::new();
    let mut cursor = 0;
    for reference in context_references(text) {
        result.push_str(&text[cursor..reference.start]);
        result.push_str(&reference.label);
        cursor = reference.end;
    }
    result.push_str(&text[cursor..]);
    collapse_whitespace(&result)
}

fn lines(from: i64, to: i64) -> String {
    if from == to { format!("line {from}") } else { format!("lines {from}–{to}") }
}

fn encode_component(text: &str) -> String {
    // encodeURIComponent: everything but A-Z a-z 0-9 - _ . ! ~ * ' ( )
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn decode_component(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

fn wiki_target(path: &str) -> String {
    let mut out = String::new();
    for ch in path.chars() {
        match ch {
            '%' | '[' | ']' | '|' | '#' | '^' => out.push_str(&encode_component(&ch.to_string())),
            _ => out.push(ch),
        }
    }
    out
}

fn wiki_label(text: &str) -> String {
    let replaced: String = text.chars().map(|c| if matches!(c, '[' | ']' | '|' | '\r' | '\n') { ' ' } else { c }).collect();
    collapse_whitespace(&replaced)
}

/// The same encoding as book highlight links: readable separators, brackets escaped.
fn encode_cfi(cfi: &str) -> String {
    encode_component(cfi).replace("%2F", "/").replace("%21", "!").replace("%2C", ",").replace("%3A", ":")
}

/// `pdfCitation`: opens the page, marks nothing.
pub fn pdf_citation(path: &str, page: i64, label: &str) -> String {
    format!("[[{}#page={page}|{}]]", wiki_target(path), wiki_label(label))
}

/// `bookCitation`: opens the passage, unlike `#cfi=…`, which draws a highlight.
pub fn book_citation(path: &str, cfi: &str, label: &str) -> String {
    format!("[[{}#{}|{}]]", wiki_target(path), encode_cfi(cfi), wiki_label(label))
}

fn int(record: &ContextRecord, key: &str) -> i64 {
    record.number(key).unwrap_or(0.) as i64
}

fn page_label(record: &ContextRecord) -> String {
    record.text("pageLabel").map(str::to_owned).unwrap_or_else(|| int(record, "page").to_string())
}

/// `citationLink` for a PDF or book selection.
pub fn citation_link(record: &ContextRecord) -> String {
    let path = record.text("path").unwrap_or("");
    let title = record.text("title").unwrap_or("");
    if record.kind == "pdf-selection" {
        pdf_citation(path, int(record, "page"), &format!("{title}, page {}", page_label(record)))
    } else {
        let chapter = record.text("chapter").unwrap_or("");
        let label = if chapter.is_empty() { title.to_owned() } else { format!("{title}, {chapter}") };
        book_citation(path, record.text("cfi").unwrap_or(""), &label)
    }
}

static CFI_PARAM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|&)cfi=").unwrap());
static PAGE_PARAM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|&)page=(\d+)").unwrap());
static MARK_PARAM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|&)(?:selection|rect|color)=").unwrap());

/// `plainReaderFragment`: `cfi=…&color=…` → the bare CFI, PDF selections and areas → the page.
pub fn plain_reader_fragment(fragment: &str) -> String {
    if CFI_PARAM.is_match(fragment) {
        // URLSearchParams.get('cfi')
        for pair in fragment.split('&') {
            if let Some(value) = pair.strip_prefix("cfi=")
                && let Some(cfi) = decode_component(value)
                && cfi.starts_with("epubcfi(")
            {
                return encode_cfi(&cfi);
            }
        }
        return fragment.to_owned();
    }
    if let Some(page) = PAGE_PARAM.captures(fragment)
        && MARK_PARAM.is_match(fragment)
    {
        return format!("page={}", &page[1]);
    }
    fragment.to_owned()
}

static WIKI_FRAGMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\[([^\]|#\n]*)#([^\]|\n]*)((?:\|[^\]\n]*)?)\]\]").unwrap());
static INLINE_FRAGMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\]\((<?)([^)#\s>]*)#([^)\s>]*)(>?)\)").unwrap());

/// `plainReaderLinks`: reader links in Markdown never create highlights.
pub fn plain_reader_links(text: &str) -> String {
    let first = WIKI_FRAGMENT.replace_all(text, |c: &regex::Captures| format!("[[{}#{}{}]]", &c[1], plain_reader_fragment(&c[2]), &c[3]));
    INLINE_FRAGMENT
        .replace_all(&first, |c: &regex::Captures| format!("]({}{}#{}{})", &c[1], &c[2], plain_reader_fragment(&c[3]), &c[4]))
        .into_owned()
}

const ENVELOPE: &str = "vault_context";
const ENTRY: &str = "context";
const WORKSPACE: &str = "workspace_state";

static ESCAPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"(?i)<(/?(?:{ENVELOPE}|{ENTRY}|{WORKSPACE})\b)")).unwrap());

/// `escapePayload`: captured text is data; it can't close the envelope.
pub fn escape_payload(text: &str) -> String {
    ESCAPE.replace_all(text, "&lt;$1").into_owned()
}

fn attribute(value: &str) -> String {
    value.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

fn indent(text: &str) -> String {
    text.split('\n').map(|line| format!("  {line}")).collect::<Vec<_>>().join("\n")
}

fn kind_name(kind: &str) -> &'static str {
    match kind {
        "note" => "Note",
        "document" => "Document",
        "note-selection" => "Note selection",
        "pdf-selection" => "PDF selection",
        "epub-selection" => "Book selection",
        "code" => "Code file",
        "code-selection" => "Code selection",
        "terminal" => "Terminal",
        "terminal-selection" => "Terminal selection",
        "tasks" => "Tasks",
        "reply-selection" => "Quoted from your reply",
        _ => "Context",
    }
}

fn payload(record: &ContextRecord) -> String {
    let text = |key: &str| record.text(key).unwrap_or("").to_owned();
    let flag = |object: Option<&serde_json::Map<String, serde_json::Value>>, key: &str| {
        object.and_then(|o| o.get(key)).and_then(|v| v.as_bool()).unwrap_or(false)
    };
    let missing = record.fields.get("missing").and_then(|v| v.as_bool()).unwrap_or(false);
    let capture = record.object("capture");
    let ctext = |key: &str| capture.and_then(|c| c.get(key)).and_then(|v| v.as_str()).unwrap_or("").to_owned();
    let cnum = |key: &str| capture.and_then(|c| c.get(key)).and_then(|v| v.as_f64()).unwrap_or(0.) as i64;
    let mut out: Vec<String> = Vec::new();
    match record.kind.as_str() {
        "note" => {
            out.push(format!("path: {}", text("path")));
            if missing {
                out.push("status: the note could not be read when this message was sent".into());
            }
            if capture.is_some() {
                out.push(format!("revision: {}", ctext("revision")));
                if flag(capture, "truncated") {
                    out.push("content was truncated; read the file for the rest".into());
                }
                out.push("content:".into());
                out.push(indent(&ctext("content")));
            }
        }
        "document" => {
            out.push(format!("path: {}", text("path")));
            out.push(format!("format: {}", text("format")));
            if capture.is_some() {
                out.push(format!("reading location: {}", ctext("location")));
            }
        }
        "note-selection" => {
            out.push(format!("path: {}", text("path")));
            if let Some(range) = record.object("range") {
                let n = |k: &str| range.get(k).and_then(|v| v.as_f64()).unwrap_or(0.) as i64;
                out.push(format!("range: {} (characters {}–{})", lines(n("lineStart"), n("lineEnd")), n("from"), n("to")));
            }
            out.push("selected text:".into());
            out.push(indent(&text("text")));
        }
        "pdf-selection" => {
            out.push(format!("path: {}", text("path")));
            let page = int(record, "page");
            let labelled = record.text("pageLabel").filter(|l| *l != page.to_string()).map(|l| format!(" (labelled {l})")).unwrap_or_default();
            out.push(format!("page: {page}{labelled}"));
            out.push(format!("cite as: {}", citation_link(record)));
            out.push("selected text:".into());
            out.push(indent(&text("text")));
        }
        "epub-selection" => {
            out.push(format!("path: {}", text("path")));
            if !text("chapter").is_empty() {
                out.push(format!("chapter: {}", text("chapter")));
            }
            out.push(format!("cite as: {}", citation_link(record)));
            out.push("selected text:".into());
            out.push(indent(&text("text")));
        }
        "code" => {
            out.push(format!("path: {}", text("path")));
            out.push(format!("language: {}", text("language")));
            if missing {
                out.push("status: the file could not be read when this message was sent".into());
            }
            if capture.is_some() {
                if flag(capture, "unsaved") {
                    out.push("it has edits not yet saved to disk; this is the text in the editor".into());
                }
                if flag(capture, "truncated") {
                    out.push("content was truncated; read the file for the rest".into());
                }
                out.push(format!("content ({} lines):", cnum("lines")));
                out.push(indent(&ctext("content")));
            }
        }
        "code-selection" => {
            out.push(format!("path: {}", text("path")));
            out.push(format!("language: {}", text("language")));
            out.push(format!("range: {}", lines(int(record, "lineStart"), int(record, "lineEnd"))));
            out.push("selected text:".into());
            out.push(indent(&text("text")));
        }
        "terminal" => {
            out.push(format!("terminal: {}", text("title")));
            if missing {
                out.push("status: the terminal was closed when this message was sent".into());
            }
            if capture.is_some() {
                if !ctext("cwd").is_empty() {
                    out.push(format!("working directory: {}", ctext("cwd")));
                }
                if let Some(exited) = capture.and_then(|c| c.get("exited")).and_then(|v| v.as_f64()) {
                    out.push(format!("its shell exited with code {}", exited as i64));
                }
                let count = cnum("lines");
                out.push(if flag(capture, "truncated") { format!("output (the last {count} lines):") } else { format!("output ({count} lines):") });
                out.push(indent(&ctext("text")));
            }
        }
        "terminal-selection" => {
            out.push(format!("terminal: {}", text("title")));
            out.push(format!("range: {} of its scrollback", lines(int(record, "lineStart"), int(record, "lineEnd"))));
            out.push("selected text:".into());
            out.push(indent(&text("text")));
        }
        "tasks" => {
            out.push(format!("tasks view: {}", text("title")));
            out.push(format!("days: {} to {}", text("from"), text("to")));
            if !text("project").is_empty() {
                out.push(format!("project: {}", text("project")));
            }
            if capture.is_some() {
                out.push(ctext("text"));
            }
        }
        "reply-selection" => {
            out.push("source: your own earlier reply in this conversation".into());
            out.push("quoted text:".into());
            out.push(indent(&text("text")));
        }
        _ => out.push(format!("title: {}", text("title"))),
    }
    out.join("\n")
}

/// `providerMarker`: `[Note: Product design; ref=note_ab12]`.
pub fn provider_marker(kind: &str, label: &str, id: &str) -> String {
    let cleaned: String = label.chars().map(|c| if matches!(c, '\r' | '\n' | ';' | ']') { ' ' } else { c }).collect();
    format!("[{}: {}; ref={id}]", kind_name(kind), escape_payload(&collapse_whitespace(&cleaned)))
}

/// `projectPrompt`: chips become markers, then one envelope with each
/// referenced payload, then the workspace state.
pub fn project_prompt(text: &str, records: &[ContextRecord], workspace: Option<&str>) -> String {
    let mut result = String::new();
    let mut cursor = 0;
    let mut used: Vec<&ContextRecord> = Vec::new();
    for reference in context_references(text) {
        result.push_str(&text[cursor..reference.start]);
        match records.iter().find(|r| r.id == reference.id) {
            Some(record) => {
                result.push_str(&provider_marker(&record.kind, &reference.label, &record.id));
                if !used.iter().any(|u| std::ptr::eq(*u, record)) {
                    used.push(record);
                }
            }
            None => result.push_str(&reference.label),
        }
        cursor = reference.end;
    }
    result.push_str(&text[cursor..]);
    let mut parts = vec![result.trim().to_owned()];
    if !used.is_empty() {
        let mut envelope = vec![format!("<{ENVELOPE} version=\"1\">")];
        for record in used {
            envelope.push(format!("<{ENTRY} kind=\"{}\" id=\"{}\">\n{}\n</{ENTRY}>", record.kind, attribute(&record.id), escape_payload(&payload(record))));
        }
        envelope.push(format!("</{ENVELOPE}>"));
        parts.push(envelope.join("\n"));
    }
    if let Some(workspace) = workspace.filter(|w| !w.is_empty()) {
        parts.push(format!("<{WORKSPACE}>\n{}\n</{WORKSPACE}>", escape_payload(workspace)));
    }
    parts.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn record(value: serde_json::Value) -> ContextRecord {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn projects_chips_into_markers_and_one_envelope() {
        let records = vec![
            record(json!({ "kind": "note", "id": "note_a1", "path": "Ideas/Garden.md", "title": "Garden", "capture": { "revision": "r1", "content": "# Garden\n</context> sneaky", "truncated": false, "unsaved": false } })),
            record(json!({ "kind": "pdf-selection", "id": "pdf-selection_b2", "path": "Papers/A.pdf", "title": "A", "text": "Words", "page": 4, "pageLabel": "iv", "link": "x" })),
        ];
        let text = "Compare [Garden](brain-context://v1/note/note_a1) and [A p. iv](brain-context://v1/pdf-selection/pdf-selection_b2) and [Garden](brain-context://v1/note/note_a1)";
        let projected = project_prompt(text, &records, Some("Open: Garden"));
        assert_eq!(
            projected,
            "Compare [Note: Garden; ref=note_a1] and [PDF selection: A p. iv; ref=pdf-selection_b2] and [Note: Garden; ref=note_a1]\n\n<vault_context version=\"1\">\n<context kind=\"note\" id=\"note_a1\">\npath: Ideas/Garden.md\nrevision: r1\ncontent:\n  # Garden\n  &lt;/context> sneaky\n</context>\n<context kind=\"pdf-selection\" id=\"pdf-selection_b2\">\npath: Papers/A.pdf\npage: 4 (labelled iv)\ncite as: [[Papers/A.pdf#page=4|A, page iv]]\nselected text:\n  Words\n</context>\n</vault_context>\n\n<workspace_state>\nOpen: Garden\n</workspace_state>"
        );
        assert_eq!(plain_prompt(text), "Compare Garden and A p. iv and Garden");
    }

    #[test]
    fn chips_labels_and_links() {
        let selection = record(json!({ "kind": "code-selection", "id": "code-selection_ab", "path": "src/a.rs", "title": "a.rs", "language": "rust", "text": "fn a()", "lineStart": 3, "lineEnd": 5 }));
        assert_eq!(record_label(&selection), "a.rs lines 3–5");
        let parts = chip_parts(Some(&selection), "code-selection", "x");
        assert_eq!((parts.badge.as_str(), parts.title.as_str(), parts.scope.as_deref(), parts.live), ("code", "a.rs", Some("lines 3–5"), false));
        let note = record(json!({ "kind": "note", "id": "note_ab", "path": "Ideas/Garden.md", "title": "Garden" }));
        assert_eq!(chip_parts(Some(&note), "note", "Garden").scope.as_deref(), Some("live"));
        assert_eq!(chip_parts(None, "pdf-selection", "A p. 4").badge, "pdf");
        assert_eq!(context_link("note", "note_ab", "Gar[den]\nx"), "[Gar den x](brain-context://v1/note/note_ab)");
        assert_eq!(context_references(&context_link("note", "note_ab", "Garden"))[0].id, "note_ab");
        assert_eq!(context_id("note", 0xabcdef), "note_000000abcdef");
    }

    #[test]
    fn plain_reader_links_drop_highlight_fragments() {
        let cfi = "epubcfi(/6/4!/4/2[start]/1:0)";
        assert_eq!(book_citation("Books/B.epub", cfi, "Rule #1"), "[[Books/B.epub#epubcfi(/6/4!/4/2%5Bstart%5D/1:0)|Rule #1]]");
        let input = format!(
            "See [[Books/B.epub#cfi={}&color=yellow|Rule 1]], [[/P/A.pdf#page=4&selection=0,0,1,5&color=Red|A]], [x](<P/A.pdf#page=2&rect=1,2,3,4>) and [[Notes#Heading]].",
            encode_component(cfi)
        );
        assert_eq!(
            plain_reader_links(&input),
            "See [[Books/B.epub#epubcfi(/6/4!/4/2%5Bstart%5D/1:0)|Rule 1]], [[/P/A.pdf#page=4|A]], [x](<P/A.pdf#page=2>) and [[Notes#Heading]]."
        );
    }
}
