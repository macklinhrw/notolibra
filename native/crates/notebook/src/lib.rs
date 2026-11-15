//! Jupyter notebooks for the Code applet (October 31, 2026): `.ipynb`
//! files (nbformat 4) read into cells, written back as Jupyter writes them,
//! merged by cell when the file changes on disk, and the outputs a kernel
//! sends added to cells as JupyterLab adds them.
//!
//! - **Reading** ([`Notebook::parse`]) accepts sources and multiline output
//!   texts as strings or lists of lines, and keeps every field it doesn't
//!   use (`extra`), so nothing is lost.
//! - **Writing** ([`Notebook::to_json`]) is nbformat's `writes`: keys
//!   sorted, one-space indent, non-ASCII kept, a final newline, sources and
//!   text outputs split into lines (`split_lines`). A file Jupyter wrote and
//!   nobody changed reads and writes back byte for byte.
//! - **Merging** ([`NotebookFormat`], a [`text_crdt::RecordFormat`]): the
//!   cells are records by id, each field (source, outputs, metadata…) merged
//!   separately; the notebook's metadata is a free text.
//! - **Outputs** ([`append_output`]): consecutive stream outputs of one name
//!   join, and carriage returns and backspaces overwrite what they go back
//!   over (progress bars), as JupyterLab shows and saves them.

mod ansi;
mod json;

pub use ansi::{AnsiColor, AnsiRun, AnsiStyle, ansi_runs, indexed_rgb, strip_ansi};
pub use json::to_jupyter_json;
use serde_json::{Map, Value};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CellKind {
    Code,
    Markdown,
    Raw,
}

impl CellKind {
    pub fn name(&self) -> &'static str {
        match self {
            CellKind::Code => "code",
            CellKind::Markdown => "markdown",
            CellKind::Raw => "raw",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    /// The cell's id (nbformat 4.5); made up for older notebooks, and then
    /// not written unless the notebook is upgraded ([`Notebook::ensure_ids`]).
    pub id: String,
    pub kind: CellKind,
    pub source: String,
    pub metadata: Map<String, Value>,
    /// Code cells' outputs, as stored.
    pub outputs: Vec<Value>,
    pub execution_count: Option<i64>,
    /// Fields this model doesn't use (`attachments`…), kept as they were.
    pub extra: Map<String, Value>,
    /// Whether the file gave the id (else it's made up and not written).
    pub stored_id: bool,
}

impl Cell {
    pub fn new(kind: CellKind, source: &str) -> Cell {
        Cell {
            id: new_id(),
            kind,
            source: source.to_owned(),
            metadata: Map::new(),
            outputs: Vec::new(),
            execution_count: None,
            extra: Map::new(),
            stored_id: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Notebook {
    pub cells: Vec<Cell>,
    pub metadata: Map<String, Value>,
    pub nbformat: i64,
    pub nbformat_minor: i64,
    /// Other top-level fields, kept as they were.
    pub extra: Map<String, Value>,
}

impl Default for Notebook {
    /// A new notebook, as JupyterLab makes one (one empty code cell).
    fn default() -> Self {
        Notebook { cells: vec![Cell::new(CellKind::Code, "")], metadata: Map::new(), nbformat: 4, nbformat_minor: 5, extra: Map::new() }
    }
}

/// A new cell id: eight hex digits, as nbformat's `random_cell_id`.
pub fn new_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    hasher.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
    format!("{:08x}", hasher.finish() as u32)
}

/// A string or a list of strings, joined (`multiline_string`).
fn joined(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(lines)) => lines.iter().filter_map(Value::as_str).collect(),
        _ => String::new(),
    }
}

fn is_json_mime(mime: &str) -> bool {
    mime == "application/json" || (mime.starts_with("application/") && mime.ends_with("+json"))
}

/// `_rejoin_mimebundle`: text values stored as lists of lines, joined.
fn rejoin_bundle(data: &mut Map<String, Value>) {
    for (key, value) in data.iter_mut() {
        if !is_json_mime(key)
            && let Value::Array(lines) = value
            && lines.iter().all(Value::is_string)
        {
            *value = Value::String(lines.iter().filter_map(Value::as_str).collect());
        }
    }
}

/// `_split_mimebundle` (nbformat 5): text values, JavaScript and SVG as
/// lists of lines; base64 images stay one string.
fn split_bundle(data: &mut Map<String, Value>) {
    for (key, value) in data.iter_mut() {
        if let Value::String(text) = value
            && (key.starts_with("text/") || matches!(key.as_str(), "application/javascript" | "image/svg+xml"))
        {
            *value = lines_value(text);
        }
    }
}

/// Python's `str.splitlines(True)`: every line keeps its ending.
pub fn split_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let end = match c {
            '\r' => match chars.peek() {
                Some((_, '\n')) => {
                    chars.next();
                    i + 2
                }
                _ => i + 1,
            },
            '\n' | '\u{b}' | '\u{c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}' => i + c.len_utf8(),
            _ => continue,
        };
        lines.push(&text[start..end]);
        start = end;
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

fn lines_value(text: &str) -> Value {
    Value::Array(split_lines(text).into_iter().map(|l| Value::String(l.to_owned())).collect())
}

/// An output as the model holds it: multiline texts joined.
fn read_output(mut output: Value) -> Value {
    if let Some(object) = output.as_object_mut() {
        if object.get("output_type").and_then(Value::as_str) == Some("stream")
            && let Some(text) = object.get("text")
            && (text.is_array() || text.is_string())
        {
            // A notebook saved with a flood of output opens trimmed too.
            let text = trim_stream(joined(Some(text)));
            object.insert("text".into(), Value::String(text));
        }
        if let Some(Value::Object(data)) = object.get_mut("data") {
            rejoin_bundle(data);
        }
    }
    output
}

/// An output as stored: texts split into lines, nothing transient.
fn write_output(output: &Value) -> Value {
    let mut output = output.clone();
    if let Some(object) = output.as_object_mut() {
        object.remove("transient");
        if object.get("output_type").and_then(Value::as_str) == Some("stream")
            && let Some(Value::String(text)) = object.get("text")
        {
            let lines = lines_value(text);
            object.insert("text".into(), lines);
        }
        if let Some(Value::Object(data)) = object.get_mut("data") {
            split_bundle(data);
        }
    }
    output
}

impl Notebook {
    /// Reads an `.ipynb`. Errors say what's wrong in plain words.
    pub fn parse(text: &str) -> Result<Notebook, String> {
        let value: Value = serde_json::from_str(text).map_err(|e| format!("This notebook isn’t valid JSON ({e})."))?;
        let Value::Object(mut top) = value else { return Err("This notebook isn’t a JSON object.".into()) };
        let nbformat = top.remove("nbformat").and_then(|v| v.as_i64()).unwrap_or(4);
        if nbformat != 4 {
            return Err(format!("This notebook is in format {nbformat}; only format 4 (Jupyter 4 and later) opens here."));
        }
        let nbformat_minor = top.remove("nbformat_minor").and_then(|v| v.as_i64()).unwrap_or(0);
        let metadata = match top.remove("metadata") {
            Some(Value::Object(m)) => m,
            _ => Map::new(),
        };
        let cells = match top.remove("cells") {
            Some(Value::Array(cells)) => cells,
            None => Vec::new(),
            _ => return Err("This notebook’s cells aren’t a list.".into()),
        };
        let mut seen = std::collections::HashSet::new();
        let cells = cells
            .into_iter()
            .enumerate()
            .map(|(index, cell)| {
                let Value::Object(mut cell) = cell else { return Err(format!("Cell {} isn’t a JSON object.", index + 1)) };
                let kind = match cell.remove("cell_type").as_ref().and_then(Value::as_str) {
                    Some("code") => CellKind::Code,
                    Some("markdown") => CellKind::Markdown,
                    _ => CellKind::Raw,
                };
                let source = joined(cell.get("source"));
                cell.remove("source");
                let stored = cell.remove("id").and_then(|v| v.as_str().map(str::to_owned));
                // Ids are unique; a repeated one (copied cells) gets a new one.
                let (id, stored_id) = match stored {
                    Some(id) if seen.insert(id.clone()) => (id, true),
                    Some(_) => (new_id(), true),
                    None => (format!("cell-{index}"), false),
                };
                seen.insert(id.clone());
                let metadata = match cell.remove("metadata") {
                    Some(Value::Object(m)) => m,
                    _ => Map::new(),
                };
                let outputs = match cell.remove("outputs") {
                    Some(Value::Array(outputs)) => outputs.into_iter().map(read_output).collect(),
                    _ => Vec::new(),
                };
                let execution_count = cell.remove("execution_count").and_then(|v| v.as_i64());
                if kind != CellKind::Code {
                    // Markdown and raw cells have no outputs or count.
                } else {
                    cell.remove("outputs");
                }
                if let Some(Value::Object(attachments)) = cell.get_mut("attachments") {
                    for bundle in attachments.values_mut() {
                        if let Value::Object(data) = bundle {
                            rejoin_bundle(data);
                        }
                    }
                }
                Ok(Cell { id, kind, source, metadata, outputs, execution_count, extra: cell, stored_id })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Notebook { cells, metadata, nbformat, nbformat_minor, extra: top })
    }

    /// The notebook as a JSON value, as stored.
    pub fn to_value(&self) -> Value {
        let mut top = self.extra.clone();
        top.insert("cells".into(), Value::Array(self.cells.iter().map(|c| self.cell_value(c)).collect()));
        top.insert("metadata".into(), Value::Object(self.metadata.clone()));
        top.insert("nbformat".into(), Value::from(self.nbformat));
        top.insert("nbformat_minor".into(), Value::from(self.nbformat_minor));
        Value::Object(top)
    }

    fn cell_value(&self, cell: &Cell) -> Value {
        let mut object = cell.extra.clone();
        object.insert("cell_type".into(), Value::String(cell.kind.name().into()));
        if cell.stored_id || self.nbformat_minor >= 5 {
            object.insert("id".into(), Value::String(cell.id.clone()));
        }
        object.insert("metadata".into(), Value::Object(cell.metadata.clone()));
        object.insert("source".into(), lines_value(&cell.source));
        if cell.kind == CellKind::Code {
            object.insert("execution_count".into(), cell.execution_count.map_or(Value::Null, Value::from));
            object.insert("outputs".into(), Value::Array(cell.outputs.iter().map(write_output).collect()));
        }
        if let Some(Value::Object(attachments)) = object.get_mut("attachments") {
            for bundle in attachments.values_mut() {
                if let Value::Object(data) = bundle {
                    split_bundle(data);
                }
            }
        }
        Value::Object(object)
    }

    /// The file's text, as Jupyter writes it.
    pub fn to_json(&self) -> String {
        to_jupyter_json(&self.to_value())
    }

    /// Gives every cell a stored id, upgrading the notebook to 4.5 (as
    /// Jupyter does when it saves an older notebook with new cells).
    pub fn ensure_ids(&mut self) {
        if self.nbformat_minor < 5 {
            self.nbformat_minor = 5;
        }
        for cell in &mut self.cells {
            if !cell.stored_id {
                cell.id = new_id();
                cell.stored_id = true;
            }
        }
    }

    pub fn cell(&self, id: &str) -> Option<&Cell> {
        self.cells.iter().find(|c| c.id == id)
    }

    pub fn cell_mut(&mut self, id: &str) -> Option<&mut Cell> {
        self.cells.iter_mut().find(|c| c.id == id)
    }

    /// The kernel the notebook names (`metadata.kernelspec.name`).
    pub fn kernel_name(&self) -> Option<&str> {
        self.metadata.get("kernelspec")?.get("name")?.as_str()
    }

    /// Records the kernel used (`metadata.kernelspec`), as Jupyter does.
    pub fn set_kernel(&mut self, name: &str, display_name: &str, language: &str) {
        let mut spec = Map::new();
        spec.insert("display_name".into(), Value::String(display_name.into()));
        spec.insert("language".into(), Value::String(language.into()));
        spec.insert("name".into(), Value::String(name.into()));
        self.metadata.insert("kernelspec".into(), Value::Object(spec));
    }

    /// The notebook's language (`metadata.language_info.name`, else the
    /// kernelspec's), `python` when it says nothing.
    pub fn language(&self) -> String {
        let info = self.metadata.get("language_info").and_then(|i| i.get("name")).and_then(Value::as_str);
        let spec = self.metadata.get("kernelspec").and_then(|k| k.get("language")).and_then(Value::as_str);
        info.or(spec).unwrap_or("python").to_lowercase()
    }
}

/// Adds a kernel's output to `outputs` as JupyterLab does: a stream output
/// after one of the same name joins it, and `\r` and backspaces overwrite.
///
/// A stream keeps at most its last [`STREAM_KEEP_LINES`] lines and
/// [`STREAM_KEEP_BYTES`] bytes, the rest replaced by one line saying how
/// many went (a marker line, so the `.ipynb` stays valid nbformat). New
/// text is appended in place, and only the stream's last line is read again
/// for `\r` and backspaces: joining and rescanning the whole text on every
/// message made a loop printing ten million lines lag the app and hang it
/// (Macklin, November 3, 2026).
pub fn append_output(outputs: &mut Vec<Value>, output: Value) {
    let stream_name = |o: &Value| -> Option<String> {
        (o.get("output_type")?.as_str()? == "stream").then(|| o.get("name").and_then(Value::as_str).unwrap_or("stdout").to_owned())
    };
    if let Some(name) = stream_name(&output) {
        let text = output.get("text").map(|t| joined(Some(t))).unwrap_or_default();
        if let Some(last) = outputs.last_mut()
            && stream_name(last).as_deref() == Some(name.as_str())
        {
            let mut before = match last.get_mut("text").map(Value::take) {
                Some(Value::String(text)) => text,
                other => joined(other.as_ref()),
            };
            append_stream_text(&mut before, &text);
            last["text"] = Value::String(trim_stream(before));
            return;
        }
        let mut output = output;
        output["text"] = Value::String(trim_stream(overwrite(&text)));
        outputs.push(output);
        return;
    }
    outputs.push(output);
}

/// How many lines a stream output keeps from its start, and from its end
/// (Macklin, November 3, 2026: "keep the first so many lines as well").
pub const STREAM_HEAD_LINES: usize = 1_000;
pub const STREAM_TAIL_LINES: usize = 4_000;
/// How many bytes the start and the end may hold.
pub const STREAM_HEAD_BYTES: usize = 256 << 10;
pub const STREAM_TAIL_BYTES: usize = 768 << 10;
const TRIMMED_PREFIX: &str = "[… ";
const TRIMMED_SUFFIX: &str = " lines not kept …]\n";

/// `more` after `text`: `\r` and backspaces in it can reach back only into
/// `text`'s last line, so only that line is joined and overwritten again.
fn append_stream_text(text: &mut String, more: &str) {
    if !more.contains('\r') && !more.contains('\u{8}') {
        text.push_str(more);
        return;
    }
    let line_start = text.rfind('\n').map_or(0, |i| i + 1);
    let tail = overwrite(&format!("{}{more}", &text[line_start..]));
    text.truncate(line_start);
    text.push_str(&tail);
}

/// The marker line between a trimmed stream's start and end: where it is
/// (its byte range) and how many lines it stands for.
fn find_marker(text: &str) -> Option<(usize, usize, u64)> {
    let mut from = 0;
    while let Some(at) = text[from..].find(TRIMMED_PREFIX).map(|i| i + from) {
        let line_start = at == 0 || text.as_bytes()[at - 1] == b'\n';
        if line_start
            && let Some(end) = text[at + TRIMMED_PREFIX.len()..].find(TRIMMED_SUFFIX)
            && let Ok(n) = text[at + TRIMMED_PREFIX.len()..at + TRIMMED_PREFIX.len() + end].replace(',', "").parse::<u64>()
        {
            return Some((at, at + TRIMMED_PREFIX.len() + end + TRIMMED_SUFFIX.len(), n));
        }
        from = at + TRIMMED_PREFIX.len();
    }
    None
}

fn with_commas(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Where the first `lines` lines (within `bytes`) of `text` end, on a line
/// boundary (or a character boundary inside one enormous line).
fn head_end(text: &str, lines: usize, bytes: usize) -> usize {
    let mut end = 0;
    let mut count = 0;
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            if i + 1 > bytes {
                break;
            }
            end = i + 1;
            count += 1;
            if count == lines {
                break;
            }
        }
    }
    if end == 0 && text.len() > bytes {
        end = bytes;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
    }
    end
}

/// Where the last `lines` lines (within `bytes`) of `text` start.
fn tail_start(text: &str, lines: usize, bytes: usize) -> usize {
    let mut start = text.len();
    let mut count = 0;
    for (i, b) in text.bytes().enumerate().rev() {
        if b == b'\n' && i + 1 < text.len() {
            if count == lines || text.len() - (i + 1) > bytes {
                break;
            }
            count += 1;
            start = i + 1;
        }
    }
    if text.len() - start > bytes {
        start = text.len() - bytes;
        while !text.is_char_boundary(start) {
            start += 1;
        }
    }
    // Fewer lines than allowed and within the bytes: the whole text.
    if count < lines && text.len() <= bytes {
        start = 0;
    }
    start
}

/// Keeps a stream's start and end within the limits, one line between them
/// counting what went.
fn trim_stream(text: String) -> String {
    let fits = |t: &str| t.len() <= STREAM_HEAD_BYTES + STREAM_TAIL_BYTES && memchr_count(t) <= STREAM_HEAD_LINES + STREAM_TAIL_LINES;
    let (head, dropped, rest) = match find_marker(&text) {
        Some((at, after, n)) => (&text[..at], n, &text[after..]),
        None => {
            if fits(&text) {
                return text;
            }
            let end = head_end(&text, STREAM_HEAD_LINES, STREAM_HEAD_BYTES);
            (&text[..end], 0, &text[end..])
        }
    };
    if rest.len() <= STREAM_TAIL_BYTES && memchr_count(rest) <= STREAM_TAIL_LINES && dropped > 0 {
        return text;
    }
    let start = tail_start(rest, STREAM_TAIL_LINES, STREAM_TAIL_BYTES);
    let gone = memchr_count(&rest[..start]) as u64;
    if gone == 0 && dropped == 0 {
        return text;
    }
    format!("{head}{TRIMMED_PREFIX}{}{TRIMMED_SUFFIX}{}", with_commas(dropped + gone), &rest[start..])
}

fn memchr_count(text: &str) -> usize {
    text.bytes().filter(|b| *b == b'\n').count()
}

/// Carriage returns go back to the line's start (what follows overwrites
/// it) and backspaces remove the character before (`fixConsole`'s
/// `removeOverwrittenChars`).
pub fn overwrite(text: &str) -> String {
    if !text.contains('\r') && !text.contains('\u{8}') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    // Where the current line starts in `out`.
    let mut line_start = 0;
    // A `\r` not followed by `\n`: the next text replaces the line.
    let mut pending_return = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' if chars.peek() == Some(&'\n') => {}
            '\r' => pending_return = true,
            '\n' => {
                pending_return = false;
                out.push('\n');
                line_start = out.len();
            }
            '\u{8}' => {
                if out.len() > line_start {
                    out.pop();
                }
            }
            c => {
                if pending_return {
                    out.truncate(line_start);
                    pending_return = false;
                }
                out.push(c);
            }
        }
    }
    out
}

/// The merge format for `.ipynb` files: the metadata as a free text, the
/// cells as records by id, each top-level field of a cell (source, outputs,
/// metadata, execution count…) merged on its own.
pub struct NotebookFormat;

impl text_crdt::RecordFormat for NotebookFormat {
    fn read(&self, text: &str) -> Option<text_crdt::Parts> {
        let notebook = Notebook::parse(text).ok()?;
        let mut header = notebook.extra.clone();
        header.insert("metadata".into(), Value::Object(notebook.metadata.clone()));
        header.insert("nbformat".into(), Value::from(notebook.nbformat));
        header.insert("nbformat_minor".into(), Value::from(notebook.nbformat_minor));
        let records = notebook
            .cells
            .iter()
            .map(|cell| {
                let Value::Object(object) = notebook.cell_value(cell) else { unreachable!() };
                let mut fields: Vec<(String, String)> =
                    object.into_iter().filter(|(k, _)| k != "id").map(|(k, v)| (k, to_jupyter_json(&v))).collect();
                fields.sort();
                text_crdt::Record { id: cell.id.clone(), fields }
            })
            .collect();
        Some(text_crdt::Parts {
            texts: vec![("header".into(), to_jupyter_json(&Value::Object(header)))],
            lists: vec![("cells".into(), records)],
        })
    }

    fn write(&self, parts: &text_crdt::Parts) -> String {
        let mut top = match parts.text("header").and_then(|h| serde_json::from_str::<Value>(h).ok()) {
            Some(Value::Object(top)) => top,
            _ => Map::new(),
        };
        let stored_ids = top.get("nbformat_minor").and_then(Value::as_i64).unwrap_or(0) >= 5;
        let cells = parts
            .list("cells")
            .iter()
            .map(|record| {
                let mut object = Map::new();
                for (name, value) in &record.fields {
                    if let Ok(value) = serde_json::from_str(value) {
                        object.insert(name.clone(), value);
                    }
                }
                if stored_ids || !record.id.starts_with("cell-") {
                    object.insert("id".into(), Value::String(record.id.clone()));
                }
                Value::Object(object)
            })
            .collect();
        top.insert("cells".into(), Value::Array(cells));
        to_jupyter_json(&Value::Object(top))
    }
}

#[cfg(test)]
mod tests;
