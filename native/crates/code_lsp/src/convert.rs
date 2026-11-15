//! What servers say, in the editor's terms (`electron/code/language-servers.ts`):
//! positions (zero-based lines and UTF-16 characters) to UTF-8 byte offsets
//! in a version of the text, carried through the edits made since; hover
//! contents to Markdown text; completion items, signatures, diagnostics,
//! definitions and formatting edits to plain structs. Pure functions, so the
//! message handling is tested without a server.

use ropey::Rope;
use serde_json::Value;
use std::path::PathBuf;

/// A replacement in one version of the text: bytes `start..end` become
/// `text`. A change is a list of these, each in the coordinates the ones
/// before it left (`Patch` in `src/text/buffer.ts`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bias {
    Left,
    Right,
}

/// `mapOffset`: where an offset from before some patches is after them.
pub fn map_offset(mut offset: usize, patches: &[Patch], bias: Bias) -> usize {
    for patch in patches {
        if offset < patch.start || (offset == patch.start && bias == Bias::Left) {
            continue;
        }
        if offset >= patch.end && offset > patch.start {
            offset = offset + patch.text.len() - (patch.end - patch.start);
        } else {
            offset = patch.start + if bias == Bias::Left { 0 } else { patch.text.len() };
        }
    }
    offset
}

/// An LSP position: zero-based line and UTF-16 units into it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub character: usize,
}

impl Position {
    pub fn to_json(self) -> Value {
        serde_json::json!({ "line": self.line, "character": self.character })
    }

    pub fn from_json(value: &Value) -> Option<Position> {
        Some(Position { line: value.get("line")?.as_u64()? as usize, character: value.get("character")?.as_u64()? as usize })
    }
}

/// The position of a byte offset.
pub fn position_at(text: &Rope, offset: usize) -> Position {
    let offset = offset.min(text.len_bytes());
    let line = text.byte_to_line(offset);
    let start = text.line_to_byte(line);
    let character = text.byte_slice(start..offset).chars().map(char::len_utf16).sum();
    Position { line, character }
}

/// The byte offset of a position (`offsetAt`): lines past the end clamp to
/// the last, characters past the line's end to its end.
pub fn offset_at(text: &Rope, position: Position) -> usize {
    let lines = text.len_lines();
    let line = position.line.min(lines.saturating_sub(1));
    let start = text.line_to_byte(line);
    let end = if line + 1 < lines { text.line_to_byte(line + 1) - 1 } else { text.len_bytes() };
    let mut units = 0;
    let mut at = start;
    for ch in text.byte_slice(start..end).chars() {
        if units >= position.character {
            break;
        }
        units += ch.len_utf16();
        at += ch.len_utf8();
    }
    at
}

/// A version of the document as the server saw it, and the patches since:
/// positions in it, carried to the text as it is now.
pub struct View {
    pub text: Rope,
    pub patches: Vec<Patch>,
}

impl View {
    /// The current text, with nothing since.
    pub fn current(text: Rope) -> View {
        View { text, patches: Vec::new() }
    }

    pub fn offset_at(&self, position: Position) -> usize {
        offset_at(&self.text, position)
    }

    /// An offset in this version, in the current text.
    pub fn map(&self, offset: usize, bias: Bias) -> usize {
        map_offset(offset, &self.patches, bias)
    }

    /// An LSP range in the current text. An insertion point stays a point
    /// with `collapse`, so text typed beside it isn't swallowed by the edit.
    pub fn range(&self, range: &Value, start: Bias, end: Bias, collapse: bool) -> Option<(usize, usize)> {
        let a = self.offset_at(Position::from_json(range.get("start")?)?);
        let b = self.offset_at(Position::from_json(range.get("end")?)?);
        let from = self.map(a, start);
        Some((from, if collapse && a == b { from } else { from.max(self.map(b, end)) }))
    }
}

/// A replacement in offsets valid now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Info,
    Hint,
}

impl Severity {
    pub fn name(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
            Severity::Hint => "hint",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub start: usize,
    pub end: usize,
    pub severity: Severity,
    pub message: String,
    pub source: Option<String>,
    /// `DiagnosticTag.Unnecessary`: unused code, drawn faded.
    pub unnecessary: bool,
    /// `DiagnosticTag.Deprecated`: drawn struck through.
    pub deprecated: bool,
}

/// `report`: diagnostics as offsets, with the rule's code after the source
/// (the server's name when the source is `ts` or missing).
pub fn diagnostics(view: &View, server: &str, items: &[Value]) -> Vec<Diagnostic> {
    items
        .iter()
        .filter_map(|item| {
            let (start, end) = view.range(item.get("range")?, Bias::Right, Bias::Left, false)?;
            let severity = match item.get("severity").and_then(Value::as_u64).unwrap_or(1) {
                2 => Severity::Warning,
                3 => Severity::Info,
                4 => Severity::Hint,
                _ => Severity::Error,
            };
            let code = match item.get("code") {
                Some(Value::Object(object)) => object.get("value").map(scalar),
                Some(Value::Null) | None => None,
                Some(other) => Some(scalar(other)),
            }
            .filter(|code| !code.is_empty());
            let source = item.get("source").and_then(Value::as_str).filter(|s| !s.eq_ignore_ascii_case("ts"));
            let who = source.unwrap_or(server).to_owned();
            let message = item.get("message").map(scalar).unwrap_or_default();
            let tags: Vec<u64> =
                item.get("tags").and_then(Value::as_array).map(|t| t.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
            Some(Diagnostic {
                start,
                end,
                severity,
                message,
                source: Some(match code {
                    Some(code) => format!("{who} ({code})"),
                    None => who,
                }),
                unnecessary: tags.contains(&1),
                deprecated: tags.contains(&2),
            })
        })
        .collect()
}

fn scalar(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// `textOf`: hover contents come in three shapes; flattened to Markdown.
pub fn text_of(contents: &Value) -> String {
    match contents {
        Value::Null => String::new(),
        Value::Array(items) => items.iter().map(text_of).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n"),
        Value::String(text) => text.clone(),
        Value::Object(object) => {
            let Some(value) = object.get("value").and_then(Value::as_str) else { return String::new() };
            match object.get("language").and_then(Value::as_str) {
                Some(language) => format!("```{language}\n{value}\n```"),
                None => value.to_owned(),
            }
        }
        _ => String::new(),
    }
}

/// `documentationOf`.
pub fn documentation_of(value: Option<&Value>) -> Option<String> {
    let text = match value? {
        Value::String(text) => text.clone(),
        other => other.get("value")?.as_str()?.to_owned(),
    };
    (!text.is_empty()).then_some(text)
}

/// Docs with their kind: `(text, markdown)`. A bare string is plain text;
/// a MarkupContent says.
pub fn documentation_markup(value: Option<&Value>) -> Option<(String, bool)> {
    let (text, markdown) = match value? {
        Value::String(text) => (text.clone(), false),
        other => (other.get("value")?.as_str()?.to_owned(), other.get("kind").and_then(Value::as_str) == Some("markdown")),
    };
    (!text.trim().is_empty()).then_some((text, markdown))
}

/// The kinds a completion item's icon shows, by `CompletionItemKind`.
pub const COMPLETION_KINDS: [Option<&str>; 26] = [
    None,
    Some("text"),
    Some("method"),
    Some("function"),
    Some("constructor"),
    Some("field"),
    Some("variable"),
    Some("class"),
    Some("interface"),
    Some("module"),
    Some("property"),
    Some("unit"),
    Some("value"),
    Some("enum"),
    Some("keyword"),
    Some("snippet"),
    Some("color"),
    Some("file"),
    Some("reference"),
    Some("folder"),
    Some("enum-member"),
    Some("constant"),
    Some("struct"),
    Some("event"),
    Some("operator"),
    Some("type-parameter"),
];

/// Lists longer than this are cut (and marked incomplete).
pub const MAX_COMPLETIONS: usize = 2000;

#[derive(Clone, Debug, PartialEq)]
pub struct CompletionItem {
    pub label: String,
    pub kind: Option<&'static str>,
    pub detail: Option<String>,
    pub documentation: Option<String>,
    /// `documentation` is Markdown (else plain text).
    pub docs_markdown: bool,
    /// Marked deprecated (`tags: [1]` or `deprecated`): drawn struck through.
    pub deprecated: bool,
    /// The item as sent, for `completionItem/resolve` when its docs are
    /// missing (servers fill them in on request).
    pub unresolved: Option<Value>,
    pub filter_text: String,
    pub sort_text: String,
    pub preselect: bool,
    /// What accepting it replaces, in offsets valid now.
    pub edit: Edit,
    /// The text is LSP snippet syntax (`$1`, `${2:x}`).
    pub snippet: bool,
    pub additional_edits: Vec<Edit>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompletionList {
    pub items: Vec<CompletionItem>,
    pub incomplete: bool,
}

/// `isWord`: `/[\p{L}\p{N}_$]/u`.
fn is_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ch == '$'
}

/// A completion answer as items with edits in offsets valid now. `cursor`
/// is where the request was made, in `view`'s version.
pub fn completion(view: &View, cursor: usize, result: &Value) -> Option<CompletionList> {
    let (items, list) = match result {
        Value::Array(items) => (items.as_slice(), None),
        Value::Object(object) => (object.get("items")?.as_array()?.as_slice(), Some(object)),
        _ => return None,
    };
    let defaults = list.and_then(|l| l.get("itemDefaults"));
    // The word before the cursor, which an item without an edit replaces.
    let cursor = cursor.min(view.text.len_bytes());
    let mut start = cursor;
    let before = view.text.byte_slice(..cursor);
    for ch in before.chars_at(before.len_chars()).reversed() {
        if !is_word(ch) {
            break;
        }
        start -= ch.len_utf8();
    }
    let word = (view.map(start, Bias::Left), view.map(cursor, Bias::Right));
    let edit = |range: &Value| view.range(range, Bias::Left, Bias::Right, false);
    // `{ insert, replace }` ranges replace.
    let replace = |range: &Value| if range.get("replace").is_some() { edit(&range["replace"]) } else { edit(range) };
    let mut converted: Vec<CompletionItem> = items
        .iter()
        .filter_map(|item| {
            let label = item.get("label")?.as_str()?;
            let text_edit = item.get("textEdit").filter(|e| e.is_object());
            let text = text_edit
                .and_then(|e| e.get("newText"))
                .or_else(|| item.get("textEditText"))
                .or_else(|| item.get("insertText"))
                .and_then(Value::as_str)
                .unwrap_or(label)
                .to_owned();
            let range = match (text_edit, defaults.and_then(|d| d.get("editRange"))) {
                (Some(e), _) => replace(e.get("range").unwrap_or(e)).or_else(|| replace(e))?,
                (None, Some(range)) => replace(range)?,
                (None, None) => word,
            };
            let label = label.trim().to_owned();
            let label_details = item.get("labelDetails").map(|d| {
                [d.get("detail"), d.get("description")]
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ")
            });
            let format = item.get("insertTextFormat").or_else(|| defaults.and_then(|d| d.get("insertTextFormat"))).and_then(Value::as_u64);
            let additional_edits = item
                .get("additionalTextEdits")
                .and_then(Value::as_array)
                .map(|edits| {
                    edits
                        .iter()
                        .filter_map(|e| {
                            let (start, end) = view.range(e.get("range")?, Bias::Left, Bias::Right, true)?;
                            Some(Edit { start, end, text: e.get("newText")?.as_str()?.to_owned() })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(CompletionItem {
                kind: item.get("kind").and_then(Value::as_u64).and_then(|k| COMPLETION_KINDS.get(k as usize).copied().flatten()),
                detail: item.get("detail").and_then(Value::as_str).map(str::to_owned).or_else(|| label_details.filter(|d| !d.is_empty())),
                documentation: documentation_of(item.get("documentation")),
                docs_markdown: documentation_markup(item.get("documentation")).is_some_and(|(_, markdown)| markdown),
                deprecated: item.get("deprecated").and_then(Value::as_bool).unwrap_or(false)
                    || item.get("tags").and_then(Value::as_array).is_some_and(|tags| tags.iter().any(|t| t.as_u64() == Some(1))),
                unresolved: (item.get("documentation").is_none() || item.get("detail").is_none()).then(|| item.clone()),
                filter_text: item.get("filterText").and_then(Value::as_str).map(str::to_owned).unwrap_or_else(|| label.clone()),
                sort_text: item.get("sortText").and_then(Value::as_str).map(str::to_owned).unwrap_or_else(|| label.clone()),
                preselect: item.get("preselect").and_then(Value::as_bool).unwrap_or(false),
                edit: Edit { start: range.0, end: range.1, text },
                snippet: format == Some(2),
                additional_edits,
                label,
            })
        })
        .collect();
    let truncated = converted.len() > MAX_COMPLETIONS;
    if truncated {
        // Keep what matches the word being typed first, then the server's order.
        let typed = view.text.byte_slice(start..cursor).to_string().to_lowercase();
        let (matching, rest): (Vec<_>, Vec<_>) =
            converted.into_iter().partition(|item| item.filter_text.to_lowercase().starts_with(&typed));
        converted = matching.into_iter().chain(rest).take(MAX_COMPLETIONS).collect();
    }
    let incomplete = truncated || list.and_then(|l| l.get("isIncomplete")).and_then(Value::as_bool).unwrap_or(false);
    Some(CompletionList { items: converted, incomplete })
}

#[derive(Clone, Debug, PartialEq)]
pub struct SignatureHelp {
    pub label: String,
    pub documentation: Option<String>,
    pub docs_markdown: bool,
    /// The active parameter's own docs, and whether they're Markdown.
    pub parameter_docs: Option<(String, bool)>,
    /// Each parameter's byte range in `label`.
    pub parameters: Vec<(usize, usize)>,
    pub active_parameter: usize,
    /// `2/3` when there are several signatures.
    pub overloads: Option<String>,
}

/// A UTF-16 offset in `text` as a byte offset.
fn utf16_to_byte(text: &str, units: usize) -> usize {
    let mut count = 0;
    for (at, ch) in text.char_indices() {
        if count >= units {
            return at;
        }
        count += ch.len_utf16();
    }
    text.len()
}

/// `signatureHelp`'s answer. Parameter labels are UTF-16 offsets, or text
/// found in order after the `(`, so repeated names don't match the
/// function's own name.
pub fn signature_help(result: &Value) -> Option<SignatureHelp> {
    let signatures = result.get("signatures")?.as_array()?;
    if signatures.is_empty() {
        return None;
    }
    let active = result.get("activeSignature").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let index = active.min(signatures.len() - 1);
    let signature = &signatures[index];
    let label = signature.get("label").map(scalar).unwrap_or_default();
    let mut from = label.find('(').map_or(0, |at| at + 1);
    let parameters = signature
        .get("parameters")
        .and_then(Value::as_array)
        .map(|parameters| {
            parameters
                .iter()
                .map(|parameter| match parameter.get("label") {
                    Some(Value::Array(pair)) if pair.len() == 2 => {
                        let a = pair[0].as_u64().unwrap_or(0) as usize;
                        let b = pair[1].as_u64().unwrap_or(0) as usize;
                        (utf16_to_byte(&label, a), utf16_to_byte(&label, b))
                    }
                    Some(Value::String(name)) => match label.get(from..).and_then(|rest| rest.find(name.as_str())) {
                        Some(found) => {
                            let start = from + found;
                            from = start + name.len();
                            (start, from)
                        }
                        None => (0, 0),
                    },
                    _ => (0, 0),
                })
                .collect()
        })
        .unwrap_or_default();
    let active_parameter =
        signature.get("activeParameter").or_else(|| result.get("activeParameter")).and_then(Value::as_u64).unwrap_or(0) as usize;
    let parameter_docs = signature
        .get("parameters")
        .and_then(Value::as_array)
        .and_then(|p| p.get(active_parameter))
        .and_then(|p| documentation_markup(p.get("documentation")));
    Some(SignatureHelp {
        documentation: documentation_of(signature.get("documentation")),
        docs_markdown: documentation_markup(signature.get("documentation")).is_some_and(|(_, markdown)| markdown),
        parameter_docs,
        parameters,
        active_parameter,
        overloads: (signatures.len() > 1).then(|| format!("{}/{}", index + 1, signatures.len())),
        label,
    })
}

/// A resolved completion item's docs and detail (`completionItem/resolve`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resolved {
    pub detail: Option<String>,
    pub documentation: Option<(String, bool)>,
}

pub fn resolved(result: &Value) -> Resolved {
    Resolved {
        detail: result.get("detail").and_then(Value::as_str).filter(|d| !d.is_empty()).map(str::to_owned),
        documentation: documentation_markup(result.get("documentation")),
    }
}

/// A definition target: an absolute path, a zero-based line and a UTF-16
/// character there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub absolute: PathBuf,
    pub line: usize,
    pub character: usize,
}

/// `definition`'s answer: the first `Location` or `LocationLink` naming a file.
pub fn definition(result: &Value) -> Option<Location> {
    let list: Vec<&Value> = match result {
        Value::Array(items) => items.iter().collect(),
        Value::Null => Vec::new(),
        other => vec![other],
    };
    list.into_iter().find_map(|target| {
        let uri = target.get("targetUri").or_else(|| target.get("uri"))?.as_str()?;
        let range = target.get("targetSelectionRange").or_else(|| target.get("targetRange")).or_else(|| target.get("range"))?;
        let start = Position::from_json(range.get("start")?)?;
        Some(Location { absolute: path_of_uri(uri)?, line: start.line, character: start.character })
    })
}

/// Formatting edits in offsets valid now.
pub fn formatting(view: &View, result: &Value) -> Vec<Edit> {
    let Some(edits) = result.as_array() else { return Vec::new() };
    edits
        .iter()
        .filter_map(|edit| {
            let (start, end) = view.range(edit.get("range")?, Bias::Left, Bias::Right, true)?;
            Some(Edit { start, end, text: edit.get("newText")?.as_str()?.to_owned() })
        })
        .collect()
}

/// `pathToFileURL(path).href`: a `file://` URI with the path's bytes
/// percent-encoded outside the characters a path keeps.
pub fn file_uri(path: &std::path::Path) -> String {
    let mut out = String::from("file://");
    for byte in path.to_string_lossy().bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'/'
            | b'-'
            | b'.'
            | b'_'
            | b'~'
            | b'!'
            | b'$'
            | b'&'
            | b'\''
            | b'('
            | b')'
            | b'*'
            | b'+'
            | b','
            | b';'
            | b'='
            | b':'
            | b'@' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// `fileURLToPath`: a `file://` URI's path, percent-decoded.
pub fn path_of_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    // `file://host/path`: only the local host.
    let rest = if rest.starts_with('/') { rest } else { rest.strip_prefix("localhost")? };
    let bytes = rest.as_bytes();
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
    Some(PathBuf::from(String::from_utf8(out).ok()?))
}

#[cfg(test)]
mod tests;
