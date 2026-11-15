//! A library is an ordinary Markdown note, laid out like drawings and
//! artboards (`src/library/format.ts`):
//!
//! ````text
//! ---
//! library: v1          ← identifies the file; other properties are kept
//! ---
//! Notes written here are kept.
//! %%
//! ## Library text      ← generated, searchable: each item's name, tags and notes
//! …
//! ```library
//! {"version":1,"files":"Library/Learning Art",
//! "folders":[ …one per line… ],
//! "items":[
//! {…one item per line…}
//! ]}
//! ```
//! %%
//! ````
//!
//! `files` is the folder new files are copied into. Items keep their file as
//! `"src":"[[path]]"`. Writing what [`parse_library`] read gives back the
//! same bytes the Electron app wrote.

use crate::js;
use crate::model::{self, LibraryData, LibraryItem};
use canvas_core::json::{self, Value};
use regex::Regex;
use std::sync::LazyLock;

pub const LIBRARY_VERSION: f64 = 1.;

static MARKER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?mR)^library:[ \t]*v1[ \t]*$").unwrap());
static FRONTMATTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|\z)").unwrap());
static BLOCK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:\A|\n)%%[ \t]*\n(?:## Library text\n[\s\S]*?)?```library[ \t]*\n([\s\S]*?)\n```[ \t]*\n%%[ \t]*(?:\n|\z)").unwrap()
});
static FENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:\A|\n)```library[ \t]*\n([\s\S]*?)\n```[ \t]*(?:\n|\z)").unwrap());
static CLOSE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\r?\n---(\r?\n|\z)").unwrap());
static TEXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"## Library text\n([\s\S]*?)```library").unwrap());

/// The library note as read: what surrounds the data, the data, and item
/// records this version can't read (kept as they are).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParsedLibrary {
    pub frontmatter: String,
    pub notes: String,
    pub files: Option<String>,
    pub data: LibraryData,
    pub unknown: Vec<Value>,
}

/// Why a library can't be opened, with the Electron app's messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryFormatError(pub String);

impl std::fmt::Display for LibraryFormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for LibraryFormatError {}

/// `isLibrary(content)`: looks only at the frontmatter of the first 8,192
/// characters, so it is cheap for every note of a vault.
pub fn is_library(content: &str) -> bool {
    if !content.starts_with("---") {
        return false;
    }
    FRONTMATTER.captures(js::slice(content, 8192)).is_some_and(|captures| MARKER.is_match(&captures[1]))
}

struct Located<'a> {
    frontmatter: &'a str,
    body: &'a str,
    /// The block's match in `body` and its JSON.
    found: Option<(std::ops::Range<usize>, &'a str)>,
}

fn locate(content: &str) -> Located<'_> {
    let frontmatter = FRONTMATTER.find(content).map_or("", |m| m.as_str());
    let body = &content[frontmatter.len()..];
    let found = BLOCK.captures(body).or_else(|| FENCE.captures(body)).map(|c| (c.get(0).unwrap().range(), c.get(1).unwrap().as_str()));
    Located { frontmatter, body, found }
}

/// `parseLibrary(content)`.
pub fn parse_library(content: &str) -> Result<ParsedLibrary, LibraryFormatError> {
    let Located { frontmatter, body, found } = locate(content);
    let Some((range, data)) = found else {
        return Ok(ParsedLibrary { frontmatter: frontmatter.into(), notes: body.into(), ..Default::default() });
    };
    let record = json::parse(data)
        .map_err(|_| LibraryFormatError("The library data is not valid JSON. Open the source view to repair it.".into()))?;
    let Some(record) = record.as_object().filter(|r| r.get("items").and_then(Value::as_array).is_some()) else {
        return Err(LibraryFormatError("The library data has no item list.".into()));
    };
    if record.get("version").and_then(Value::as_f64).is_some_and(|v| v > LIBRARY_VERSION) {
        return Err(LibraryFormatError("This library was saved by a newer version of Notolibra.".into()));
    }
    let (data, unknown) = model::parse_data(record);
    let mut notes = format!("{}{}", &body[..range.start], &body[range.end..]);
    let kept = notes.trim_end_matches('\n').len();
    if kept < notes.len() {
        notes.truncate(kept);
        notes.push('\n');
    }
    let files = record.get("files").and_then(Value::as_str).map(js::trim).filter(|f| !f.is_empty()).map(str::to_owned);
    Ok(ParsedLibrary {
        frontmatter: frontmatter.into(),
        notes: if js::trim(&notes).is_empty() { String::new() } else { notes },
        files,
        data,
        unknown,
    })
}

/// Backticks and percent signs only occur inside JSON strings, where unicode
/// escapes are equivalent; escaping them keeps the fence and `%%` comment intact.
pub fn inert(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        match c {
            '`' => out.push_str("\\u0060"),
            '%' => out.push_str("\\u0025"),
            _ => out.push(c),
        }
    }
    out
}

/// Item text is searchable but must not become structure in the note:
/// Markdown is escaped (`escape` in format.ts).
pub fn escape(line: &str) -> String {
    let mut out = String::with_capacity(line.len() + 8);
    for c in line.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '#' | '<' | '>' | '|' | '~' | '$' | '%') {
            out.push('\\');
        }
        out.push(c);
    }
    if out.starts_with(['-', '+', '=']) {
        out.insert(0, '\\');
    }
    let digits = out.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && matches!(out.as_bytes().get(digits), Some(b'.' | b')')) {
        out.insert(digits, '\\');
    }
    js::trim(&out).to_owned()
}

/// `searchable(item)`: the item's name and tags, then its note's lines; none
/// for an item in the trash.
pub fn searchable(item: &LibraryItem) -> Vec<String> {
    if item.deleted.is_some_and(|d| d != 0.) {
        return Vec::new();
    }
    let mut head = vec![item.name.clone()];
    head.extend(item.tags.iter().map(|tag| format!("#{tag}")));
    let mut lines = vec![escape(&head.join(" · "))];
    for line in item.note.as_deref().unwrap_or("").split('\n') {
        let text = escape(line);
        if !text.is_empty() {
            lines.push(text);
        }
    }
    lines
}

fn list(values: impl ExactSizeIterator<Item = Value>) -> String {
    if values.len() == 0 {
        return "[]".into();
    }
    let lines: Vec<String> = values.map(|value| inert(&json::stringify(&value))).collect();
    format!("[\n{}\n]", lines.join(",\n"))
}

/// The written record of an item, made once per item.
fn record(item: &LibraryItem) -> &str {
    item.record.get_or_init(|| inert(&model::item_json(item)))
}

/// `serializeLibrary(previous, data)`.
pub fn serialize_library(previous: &ParsedLibrary, data: &LibraryData) -> String {
    let frontmatter = if previous.frontmatter.is_empty() {
        "---\nlibrary: v1\n---\n".to_owned()
    } else if !MARKER.is_match(&previous.frontmatter) {
        CLOSE.replacen(&previous.frontmatter, 1, "\nlibrary: v1\n---${1}").into_owned()
    } else {
        previous.frontmatter.clone()
    };
    let mut items: Vec<String> = data.items.iter().map(|item| record(item).to_owned()).collect();
    items.extend(previous.unknown.iter().map(|value| inert(&json::stringify(value))));
    let mut head = format!("{{\"version\":{}", json::number(LIBRARY_VERSION));
    if let Some(files) = previous.files.as_deref().filter(|f| !f.is_empty()) {
        head.push_str(&format!(",\"files\":{}", inert(&json::stringify(&Value::from(files)))));
    }
    let parts = [
        head,
        format!("\"folders\":{}", list(data.folders.iter().map(model::folder_value))),
        format!("\"smartFolders\":{}", list(data.smart_folders.iter().map(model::smart_folder_value))),
        format!("\"tagGroups\":{}", list(data.tag_groups.iter().map(model::tag_group_value))),
        format!(
            "\"quickAccess\":{}",
            inert(&json::stringify(&Value::Array(data.quick_access.iter().map(model::shortcut_value).collect())))
        ),
        format!("\"starredTags\":{}", inert(&json::stringify(&Value::from(data.starred_tags.to_vec())))),
        format!("\"items\":[{}]}}", if items.is_empty() { String::new() } else { format!("\n{}\n", items.join(",\n")) }),
    ];
    let text: Vec<String> = data.items.iter().flat_map(|item| searchable(item)).collect();
    let notes = if js::trim(&previous.notes).is_empty() { String::new() } else { format!("{}\n\n", previous.notes.trim_end_matches('\n')) };
    let generated = if text.is_empty() { String::new() } else { format!("## Library text\n{}\n\n", text.join("\n")) };
    format!("{frontmatter}{notes}%%\n{generated}```library\n{}\n```\n%%\n", parts.join(",\n"))
}

/// `emptyLibrary(files)`.
pub fn empty_library(files: Option<&str>) -> String {
    serialize_library(&ParsedLibrary { files: files.map(str::to_owned), ..Default::default() }, &LibraryData::default())
}

/// `libraryKnowledgeText(content)`: what search and mentions index, the
/// Markdown without item data.
pub fn library_knowledge_text(content: &str) -> String {
    let Located { frontmatter, body, found } = locate(content);
    let Some((range, _)) = found else { return content.into() };
    let text = TEXT.captures(&body[range.clone()]).map_or("", |c| c.get(1).unwrap().as_str());
    format!("{frontmatter}{}\n{text}{}", &body[..range.start], &body[range.end..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_markdown_in_generated_text() {
        assert_eq!(escape("1. a_b"), "1\\. a\\_b");
        assert_eq!(escape("- x %"), "\\- x \\%");
        assert_eq!(escape("  "), "");
        assert_eq!(inert("`%"), "\\u0060\\u0025");
    }

    #[test]
    fn empty_libraries_and_errors() {
        assert_eq!(parse_library(&empty_library(Some("X"))).unwrap().files.as_deref(), Some("X"));
        assert_eq!(
            empty_library(None),
            "---\nlibrary: v1\n---\n%%\n```library\n{\"version\":1,\n\"folders\":[],\n\"smartFolders\":[],\n\"tagGroups\":[],\n\"quickAccess\":[],\n\"starredTags\":[],\n\"items\":[]}\n```\n%%\n"
        );
        assert!(parse_library("---\nlibrary: v1\n---\n```library\n{bad\n```\n").is_err());
        let newer = parse_library("---\nlibrary: v1\n---\n```library\n{\"version\":5,\"items\":[]}\n```\n").unwrap_err();
        assert!(newer.0.contains("newer"));
        assert!(is_library("---\nlibrary: v1\r\n---\r\n"));
        assert!(!is_library("---\nartboard: v1\n---\n"));
    }
}
