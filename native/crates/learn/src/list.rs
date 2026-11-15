//! Lists: tables of items a course should make memorable, read, inspected
//! and imported as decks (docs/learn-language-courses.md, section 6, "How
//! the tutor makes a course from lists").
//!
//! A list is a CSV or TSV file, a Markdown table in a note, or an Anki text
//! export. Files are read as Anki's CSV import reads them, file headers
//! included:
//!
//! - `#separator:Tab` (`Comma`, `Semicolon`, `Space`, `Pipe`, `Colon`, or
//!   the character itself), else the file's extension (`.csv` commas,
//!   `.tsv` tabs) or, for `.txt`, whichever of tab, comma and semicolon the
//!   first lines have most of;
//! - `#columns:Term,Chapter,Page` (in the file's separator): the columns' names; without it a CSV's
//!   first row names them, and a file with Anki's headers but no
//!   `#columns` has its columns numbered 1, 2, …;
//! - `#deck column:3`, `#tags column:4` (1-based): the unit and tags
//!   columns, unless the import names others; `#deck:` and `#tags:` for the
//!   whole file;
//! - `#html:true`: cells are HTML, read as Markdown (`<br>` a new line,
//!   `<b>` bold, entities decoded, other tags dropped).
//!
//! Fields are quoted as RFC 4180 has it (`"a, b"`, `""` for a quote) with
//! any separator. A Markdown table's cells may hold `\|` and wiki links with
//! an alias (`[[Note|alias]]`); every table in the note with the first's
//! columns is read.
//!
//! [`inspect`] reports a table's columns, rows and anything odd before an
//! import; [`import`] makes decks from it; [`record`] keeps what an import
//! did, its links still to choose, and the gate (every list the curriculum
//! assigned imported and its report seen by the learner).

pub mod import;
pub mod record;

use std::collections::HashMap;

/// How a list is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Csv,
    Tsv,
    /// A `.txt` file, Anki's text export.
    Text,
    Markdown,
}

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Format::Csv => "CSV",
            Format::Tsv => "TSV",
            Format::Text => "text (Anki's export)",
            Format::Markdown => "Markdown table",
        }
    }
}

/// One row: its line in the file (1-based) and its cells.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub line: usize,
    pub cells: Vec<String>,
}

/// A list, read.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub format: Format,
    /// The separator, for files that have one.
    pub separator: Option<char>,
    /// The columns' names (numbered `1`, `2`, … when nothing names them).
    pub columns: Vec<String>,
    /// Whether the first row named the columns.
    pub header_row: bool,
    pub rows: Vec<Row>,
    /// `#html:true`.
    pub html: bool,
    /// `#deck column`, `#tags column` (0-based).
    pub deck_column: Option<usize>,
    pub tags_column: Option<usize>,
    /// `#deck:` and `#tags:`.
    pub deck: Option<String>,
    pub tags: Vec<String>,
    /// Anki headers read, and lines or tables not read, in words.
    pub headers: Vec<String>,
    pub ignored: Vec<String>,
}

impl Table {
    /// A column by its name (any case) or its number (1-based).
    pub fn column(&self, name: &str) -> Option<usize> {
        let name = name.trim();
        if let Some(i) = self.columns.iter().position(|c| c.trim().eq_ignore_ascii_case(name)) {
            return Some(i);
        }
        if let Some(i) = self.columns.iter().position(|c| c.trim().to_lowercase() == name.to_lowercase()) {
            return Some(i);
        }
        name.parse::<usize>().ok().filter(|n| (1..=self.columns.len()).contains(n)).map(|n| n - 1)
    }

    /// A row's cell, trimmed ("" when the row is short).
    pub fn cell<'a>(&self, row: &'a Row, column: usize) -> &'a str {
        row.cells.get(column).map(|c| c.trim()).unwrap_or("")
    }

    /// The columns' names, for an error.
    pub fn names(&self) -> String {
        self.columns
            .iter()
            .enumerate()
            .map(|(i, c)| if c == &(i + 1).to_string() { c.clone() } else { format!("{} ({})", c, i + 1) })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Reads the list at `path` (its extension says how) from its `text`.
pub fn read(path: &str, text: &str) -> Result<Table, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "md" | "markdown" => markdown(text),
        "csv" => delimited(text, Format::Csv),
        "tsv" | "tab" => delimited(text, Format::Tsv),
        "txt" => delimited(text, Format::Text),
        _ => Err(format!("{path}: a list is a .csv, .tsv, .txt (Anki's text export) or .md note with a Markdown table, not .{ext}.")),
    }
}

fn separator_named(value: &str) -> Option<char> {
    match value.trim().to_lowercase().as_str() {
        "tab" | "\\t" => Some('\t'),
        "comma" => Some(','),
        "semicolon" => Some(';'),
        "space" => Some(' '),
        "pipe" => Some('|'),
        "colon" => Some(':'),
        other => {
            let mut chars = value.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => Some(c),
                _ => other.chars().next().filter(|_| other.chars().count() == 1),
            }
        }
    }
}

/// Splits one record of `text` from `at`, quoted fields across lines kept
/// whole: its cells and the offset after it.
fn record(text: &str, at: usize, sep: char) -> (Vec<String>, usize) {
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut chars = text[at..].char_indices().peekable();
    let mut quoted = false;
    let mut start = true;
    while let Some((i, c)) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek().is_some_and(|(_, n)| *n == '"') {
                    cell.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                cell.push(c);
            }
            continue;
        }
        if start && c == '"' {
            quoted = true;
            start = false;
            continue;
        }
        start = false;
        if c == sep {
            cells.push(std::mem::take(&mut cell));
            start = true;
        } else if c == '\n' {
            cells.push(std::mem::take(&mut cell));
            return (cells, at + i + 1);
        } else if c == '\r' && chars.peek().is_some_and(|(_, n)| *n == '\n') {
            continue;
        } else {
            cell.push(c);
        }
    }
    cells.push(cell);
    (cells, text.len())
}

fn delimited(text: &str, format: Format) -> Result<Table, String> {
    let mut table = Table {
        format,
        separator: None,
        columns: Vec::new(),
        header_row: false,
        rows: Vec::new(),
        html: false,
        deck_column: None,
        tags_column: None,
        deck: None,
        tags: Vec::new(),
        headers: Vec::new(),
        ignored: Vec::new(),
    };
    // Anki's file headers: `#key:value` lines at the top.
    let mut at = 0;
    let mut line = 1;
    let mut named: Option<String> = None;
    let mut anki = false;
    let (mut deck_column, mut tags_column) = (None, None);
    while at < text.len() {
        let end = text[at..].find('\n').map_or(text.len(), |n| at + n);
        let raw = text[at..end].trim_end_matches('\r');
        let Some(header) = raw.strip_prefix('#') else { break };
        let Some((key, value)) = header.split_once(':') else { break };
        anki = true;
        let key = key.trim().to_lowercase();
        match key.as_str() {
            "separator" => {
                table.separator = Some(separator_named(value).ok_or_else(|| {
                    format!("#separator:{value} isn't one Anki reads: Comma, Semicolon, Tab, Space, Pipe, Colon, or the character itself.")
                })?)
            }
            "html" => table.html = value.trim().eq_ignore_ascii_case("true"),
            "columns" => named = Some(value.to_owned()),
            "deck column" => deck_column = value.trim().parse::<usize>().ok().filter(|n| *n > 0).map(|n| n - 1),
            "tags column" => tags_column = value.trim().parse::<usize>().ok().filter(|n| *n > 0).map(|n| n - 1),
            "deck" => table.deck = Some(value.trim().to_owned()).filter(|d| !d.is_empty()),
            "tags" => table.tags = value.split_whitespace().map(str::to_owned).collect(),
            _ => table.ignored.push(format!("#{key}:{} (not used by the import)", value.trim())),
        }
        table.headers.push(format!("#{key}:{}", value.trim()));
        at = (end + 1).min(text.len());
        line += 1;
    }
    let body = &text[at..];
    let sep = table.separator.unwrap_or_else(|| match format {
        Format::Csv => ',',
        Format::Tsv => '\t',
        _ => {
            let sample: Vec<&str> = body.lines().take(20).collect();
            let count = |c: char| sample.iter().map(|l| l.matches(c).count()).sum::<usize>();
            [('\t', count('\t')), (',', count(',')), (';', count(';'))]
                .into_iter()
                .max_by_key(|(_, n)| *n)
                .filter(|(_, n)| *n > 0)
                .map_or('\t', |(c, _)| c)
        }
    });
    table.separator = Some(sep);
    let mut records: Vec<(usize, Vec<String>)> = Vec::new();
    let mut offset = 0;
    while offset < body.len() {
        let (cells, next) = record(body, offset, sep);
        let start_line = line;
        line += body[offset..next].matches('\n').count();
        offset = next;
        if cells.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        records.push((start_line, cells));
    }
    if let Some(named) = named {
        table.columns = named.split(sep).map(|c| c.trim().to_owned()).collect();
    } else if anki {
        let width = records.iter().map(|(_, c)| c.len()).max().unwrap_or(0);
        table.columns = (1..=width).map(|n| n.to_string()).collect();
    } else if !records.is_empty() {
        let (_, header) = records.remove(0);
        table.columns = header.iter().map(|c| c.trim().to_owned()).collect();
        table.header_row = true;
    }
    if table.columns.is_empty() {
        return Err("The list has no rows.".into());
    }
    // Unnamed columns past `#columns` get numbers (cells past a header row are odd rows).
    let width = if table.header_row {
        table.columns.len()
    } else {
        records.iter().map(|(_, c)| c.len()).max().unwrap_or(0).max(table.columns.len())
    };
    for n in table.columns.len()..width {
        if records.iter().any(|(_, c)| c.get(n).is_some_and(|v| !v.trim().is_empty())) {
            table.columns.push((n + 1).to_string());
        }
    }
    for (i, c) in table.columns.iter_mut().enumerate() {
        if c.is_empty() {
            *c = (i + 1).to_string();
        }
    }
    table.deck_column = deck_column.filter(|c| *c < table.columns.len());
    table.tags_column = tags_column.filter(|c| *c < table.columns.len());
    let html = table.html;
    table.rows = records
        .into_iter()
        .map(|(line, cells)| Row { line, cells: if html { cells.iter().map(|c| html_text(c)).collect() } else { cells } })
        .collect();
    Ok(table)
}

/// A Markdown table row's cells: split at `|` outside `\|`, code spans
/// and wiki links.
fn table_cells(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = if line.ends_with('|') && !line.ends_with("\\|") { &line[..line.len() - 1] } else { line };
    let mut cells = Vec::new();
    let mut cell = String::new();
    let (mut code, mut link) = (false, 0usize);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                cell.push('|');
                chars.next();
            }
            '`' => {
                code = !code;
                cell.push(c);
            }
            '[' if chars.peek() == Some(&'[') && !code => {
                link += 1;
                cell.push_str("[[");
                chars.next();
            }
            ']' if chars.peek() == Some(&']') && link > 0 => {
                link -= 1;
                cell.push_str("]]");
                chars.next();
            }
            '|' if !code && link == 0 => cells.push(std::mem::take(&mut cell).trim().to_owned()),
            _ => cell.push(c),
        }
    }
    cells.push(cell.trim().to_owned());
    cells.into_iter().map(|c| c.replace("<br>", "\n").replace("<br/>", "\n").replace("<br />", "\n")).collect()
}

fn is_delimiter_row(line: &str) -> bool {
    let cells = table_cells(line);
    !cells.is_empty() && cells.iter().all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')) && c.contains('-'))
}

fn markdown(text: &str) -> Result<Table, String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut table = Table {
        format: Format::Markdown,
        separator: None,
        columns: Vec::new(),
        header_row: true,
        rows: Vec::new(),
        html: false,
        deck_column: None,
        tags_column: None,
        deck: None,
        tags: Vec::new(),
        headers: Vec::new(),
        ignored: Vec::new(),
    };
    let mut i = 0;
    let mut fence = false;
    let mut found = 0;
    while i < lines.len() {
        let line = lines[i].trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            fence = !fence;
        }
        if fence || !line.starts_with('|') || i + 1 >= lines.len() || !is_delimiter_row(lines[i + 1]) {
            i += 1;
            continue;
        }
        let columns = table_cells(line);
        found += 1;
        let same = table.columns.is_empty() || table.columns.iter().map(|c| c.to_lowercase()).eq(columns.iter().map(|c| c.to_lowercase()));
        if table.columns.is_empty() {
            table.columns = columns.clone();
        } else if !same {
            table.ignored.push(format!("the table at line {} has other columns ({}); not read", i + 1, columns.join(", ")));
        }
        i += 2;
        while i < lines.len() && lines[i].trim().starts_with('|') {
            if same {
                table.rows.push(Row { line: i + 1, cells: table_cells(lines[i]) });
            }
            i += 1;
        }
    }
    if found == 0 {
        return Err("The note has no Markdown table (a header row, then a `| --- |` row).".into());
    }
    for (i, c) in table.columns.iter_mut().enumerate() {
        if c.is_empty() {
            *c = (i + 1).to_string();
        }
    }
    Ok(table)
}

/// An HTML cell as Markdown: line breaks, bold and italics kept, entities
/// decoded, other tags dropped.
pub fn html_text(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('>') else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let tag = rest[start + 1..start + end].trim().to_lowercase();
        let name = tag.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
        match name {
            "br" => out.push('\n'),
            "b" | "strong" => out.push_str("**"),
            "i" | "em" => out.push('*'),
            "div" | "p" | "li" if tag.starts_with('/') => out.push('\n'),
            _ => {}
        }
        rest = &rest[start + end + 1..];
    }
    out.push_str(rest);
    let out = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    out.lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim().to_owned()
}

// ---- inspection ----

/// A column, summed up.
#[derive(Clone, Debug, PartialEq)]
pub struct ColumnInfo {
    pub name: String,
    pub filled: usize,
    pub empty: usize,
    pub distinct: usize,
    /// Cells that read as numbers.
    pub numeric: usize,
    /// A few of its values.
    pub samples: Vec<String>,
    /// Its values and their counts, when it has few (a unit's column).
    pub values: Vec<(String, usize)>,
    /// Markers that recur at a cell's start or end (`＊`, `*`, `†`): each
    /// with its count and the first rows' lines.
    pub markers: Vec<(String, usize, Vec<usize>)>,
}

/// What [`inspect`] finds.
#[derive(Clone, Debug, PartialEq)]
pub struct Inspection {
    pub columns: Vec<ColumnInfo>,
    pub rows: usize,
    /// The column duplicates are counted by.
    pub key: usize,
    /// Keys on more than one row: each with the rows' lines.
    pub duplicates: Vec<(String, Vec<usize>)>,
    /// Rows with an empty key.
    pub empty_keys: Vec<usize>,
    /// Rows that look like a different kind: each line and why.
    pub odd: Vec<(usize, String)>,
    /// Sample rows, by index.
    pub sample: Vec<usize>,
}

/// Punctuation that ends or starts ordinary text, never a marker.
const PUNCTUATION: &str = ".,;:!?'\"()[]{}-–—…、。，．！？：；’‘”“「」『』（）【】";

fn is_number(text: &str) -> bool {
    let t = text.trim();
    !t.is_empty() && t.replace([',', '_'], "").parse::<f64>().is_ok()
}

/// A cell's leading and trailing marker runs.
fn markers_of(cell: &str) -> Vec<String> {
    let cell = cell.trim();
    let is_marker = |c: char| !c.is_alphanumeric() && !c.is_whitespace() && !PUNCTUATION.contains(c);
    let mut out = Vec::new();
    let tail: String = cell.chars().rev().take_while(|c| is_marker(*c)).collect::<Vec<_>>().into_iter().rev().collect();
    if !tail.is_empty() && tail.chars().count() < cell.chars().count() {
        out.push(tail);
    }
    let head: String = cell.chars().take_while(|c| is_marker(*c)).collect();
    if !head.is_empty() && head.chars().count() < cell.chars().count() && !out.contains(&head) {
        out.push(head);
    }
    out
}

/// Normalised for counting duplicates: trimmed, lower case, single spaces.
pub fn key_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// A table's columns, rows and oddities; duplicates are counted by `key`
/// (default the first column).
pub fn inspect(table: &Table, key: Option<usize>) -> Inspection {
    let key = key.unwrap_or(0);
    let n = table.rows.len();
    let mut columns = Vec::new();
    for (c, name) in table.columns.iter().enumerate() {
        let cells: Vec<(usize, &str)> = table.rows.iter().map(|r| (r.line, table.cell(r, c))).collect();
        let filled: Vec<&(usize, &str)> = cells.iter().filter(|(_, v)| !v.is_empty()).collect();
        let mut counts: Vec<(String, usize)> = Vec::new();
        let mut index: HashMap<&str, usize> = HashMap::new();
        for (_, v) in &filled {
            match index.get(v) {
                Some(&i) => counts[i].1 += 1,
                None => {
                    index.insert(v, counts.len());
                    counts.push(((*v).to_owned(), 1));
                }
            }
        }
        let mut markers: Vec<(String, usize, Vec<usize>)> = Vec::new();
        for (line, v) in &filled {
            for m in markers_of(v) {
                match markers.iter_mut().find(|(k, _, _)| *k == m) {
                    Some(entry) => {
                        entry.1 += 1;
                        if entry.2.len() < 8 {
                            entry.2.push(*line);
                        }
                    }
                    None => markers.push((m, 1, vec![*line])),
                }
            }
        }
        markers.retain(|(_, count, _)| *count >= 2);
        markers.sort_by_key(|m| std::cmp::Reverse(m.1));
        let distinct = counts.len();
        let few = distinct <= 40 && distinct * 2 <= filled.len().max(1) && distinct > 1;
        let mut samples: Vec<String> = Vec::new();
        for (v, _) in &counts {
            if samples.len() >= 4 {
                break;
            }
            samples.push(v.chars().take(60).collect());
        }
        columns.push(ColumnInfo {
            name: name.clone(),
            filled: filled.len(),
            empty: n - filled.len(),
            distinct,
            numeric: filled.iter().filter(|(_, v)| is_number(v)).count(),
            samples,
            values: if few { counts.clone() } else { Vec::new() },
            markers,
        });
    }
    // Duplicate keys.
    let mut by_key: Vec<(String, Vec<usize>)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut empty_keys = Vec::new();
    for row in &table.rows {
        let k = key_text(table.cell(row, key));
        if k.is_empty() {
            empty_keys.push(row.line);
            continue;
        }
        match index.get(&k) {
            Some(&i) => by_key[i].1.push(row.line),
            None => {
                index.insert(k.clone(), by_key.len());
                by_key.push((table.cell(row, key).to_owned(), vec![row.line]));
            }
        }
    }
    let duplicates: Vec<(String, Vec<usize>)> = by_key.iter().filter(|(_, rows)| rows.len() > 1).cloned().collect();
    // Rows of a different kind.
    let mut odd = Vec::new();
    let width = table.columns.len();
    let mut lengths: Vec<usize> = table.rows.iter().map(|r| table.cell(r, key).chars().count()).filter(|l| *l > 0).collect();
    lengths.sort_unstable();
    let median = lengths.get(lengths.len() / 2).copied().unwrap_or(0);
    let spaced = table.rows.iter().filter(|r| table.cell(r, key).contains(' ')).count();
    let few_spaced = n >= 10 && spaced * 10 <= n;
    for row in &table.rows {
        let filled = (0..width).filter(|&c| !table.cell(row, c).is_empty()).count();
        if row.cells.len() > width && row.cells[width..].iter().any(|c| !c.trim().is_empty()) {
            odd.push((row.line, format!("{} cells where the list has {width} columns", row.cells.len())));
        } else if width >= 3 && filled == 1 {
            odd.push((row.line, "only one cell filled: a heading or a note, not an item".into()));
        }
        for (c, info) in columns.iter().enumerate() {
            let v = table.cell(row, c);
            if !v.is_empty() && info.numeric * 10 >= info.filled * 8 && info.numeric < info.filled && !is_number(v) {
                odd.push((row.line, format!("{}: \"{v}\" where the column holds numbers", info.name)));
            }
        }
        let k = table.cell(row, key);
        let len = k.chars().count();
        if median > 0 && len >= 12 && len > median * 3 {
            odd.push((
                row.line,
                format!(
                    "{}: much longer than the others ({len} characters, most are about {median}): a phrase or a sentence",
                    table.columns[key]
                ),
            ));
        } else if few_spaced && k.contains(' ') {
            odd.push((row.line, format!("{}: \"{k}\" has several words where most have one", table.columns[key])));
        }
    }
    let mut sample: Vec<usize> = [0, 1, 2, n / 2, n.saturating_sub(1)].into_iter().filter(|&i| i < n).collect();
    sample.dedup();
    sample.sort_unstable();
    sample.dedup();
    Inspection { columns, rows: n, key, duplicates, empty_keys, odd, sample }
}

fn lines_of(lines: &[usize], total: usize) -> String {
    let shown: Vec<String> = lines.iter().take(8).map(usize::to_string).collect();
    if total > shown.len() { format!("{} and {} more", shown.join(", "), total - shown.len()) } else { shown.join(", ") }
}

impl Inspection {
    /// The inspection as the tool answers it.
    pub fn report(&self, table: &Table, path: &str) -> String {
        let mut out = format!("{path}: {}, {} rows, {} columns", table.format.label(), self.rows, table.columns.len());
        if let Some(sep) = table.separator.filter(|_| table.format != Format::Markdown) {
            out.push_str(&format!(
                ", separated by {}",
                match sep {
                    '\t' => "tabs".to_owned(),
                    ',' => "commas".to_owned(),
                    ';' => "semicolons".to_owned(),
                    c => format!("`{c}`"),
                }
            ));
        }
        out.push_str(if table.header_row { "; the first row names the columns.\n" } else { ".\n" });
        if !table.headers.is_empty() {
            out.push_str(&format!("Anki headers: {}\n", table.headers.join(" ")));
        }
        for note in &table.ignored {
            out.push_str(&format!("Not read: {note}\n"));
        }
        out.push_str("\nColumns:\n");
        for (i, c) in self.columns.iter().enumerate() {
            let mut line = format!("- {} ({}): {} filled", c.name, i + 1, c.filled);
            if c.empty > 0 {
                line.push_str(&format!(", {} empty", c.empty));
            }
            line.push_str(&format!(", {} distinct", c.distinct));
            if c.numeric > 0 && c.numeric == c.filled {
                line.push_str(", all numbers");
            }
            if Some(i) == table.deck_column {
                line.push_str(" (Anki's deck column)");
            }
            if Some(i) == table.tags_column {
                line.push_str(" (Anki's tags column)");
            }
            if !c.values.is_empty() {
                let values: Vec<String> = c.values.iter().take(12).map(|(v, n)| format!("{v} ×{n}")).collect();
                line.push_str(&format!("; values: {}{}", values.join(", "), if c.values.len() > 12 { ", …" } else { "" }));
            } else if !c.samples.is_empty() {
                line.push_str(&format!(
                    "; e.g. {}",
                    c.samples.iter().map(|s| format!("\"{}\"", s.replace('\n', " / "))).collect::<Vec<_>>().join(", ")
                ));
            }
            out.push_str(&line);
            out.push('\n');
        }
        out.push_str("\nSample rows:\n");
        for &i in &self.sample {
            let row = &table.rows[i];
            let cells: Vec<String> =
                table.columns.iter().enumerate().map(|(c, name)| format!("{name}: {}", table.cell(row, c).replace('\n', " / "))).collect();
            out.push_str(&format!("- line {}: {}\n", row.line, cells.join(" · ")));
        }
        let key = &table.columns[self.key];
        let mut odd = Vec::new();
        if !self.duplicates.is_empty() {
            let shown: Vec<String> =
                self.duplicates.iter().take(10).map(|(k, rows)| format!("\"{k}\" (lines {})", lines_of(rows, rows.len()))).collect();
            odd.push(format!(
                "- {} {} on more than one row: {}{}",
                self.duplicates.len(),
                if self.duplicates.len() == 1 { format!("{key} is") } else { format!("{key} values are") },
                shown.join("; "),
                if self.duplicates.len() > 10 { "; …" } else { "" }
            ));
        }
        if !self.empty_keys.is_empty() {
            odd.push(format!(
                "- {} rows have no {key} (lines {})",
                self.empty_keys.len(),
                lines_of(&self.empty_keys, self.empty_keys.len())
            ));
        }
        for c in &self.columns {
            for (marker, count, lines) in &c.markers {
                odd.push(format!(
                    "- {}: \"{marker}\" recurs at the start or end of {count} cells (lines {}): a marker the list may explain",
                    c.name,
                    lines_of(lines, *count)
                ));
            }
        }
        for c in &self.columns {
            if c.empty > 0 && c.filled > 0 && c.empty * 5 < self.rows {
                odd.push(format!("- {}: {} empty cells", c.name, c.empty));
            }
        }
        if !self.odd.is_empty() {
            let shown: Vec<String> = self.odd.iter().take(12).map(|(line, why)| format!("  - line {line}: {why}")).collect();
            odd.push(format!(
                "- {} rows look like a different kind:\n{}{}",
                self.odd.len(),
                shown.join("\n"),
                if self.odd.len() > 12 { format!("\n  - … and {} more", self.odd.len() - 12) } else { String::new() }
            ));
        }
        out.push_str("\nOdd:\n");
        if odd.is_empty() {
            out.push_str("- nothing\n");
        } else {
            out.push_str(&odd.join("\n"));
            out.push('\n');
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_is_read_with_quotes_and_its_header_row() {
        let t = read(
            "Bones.csv",
            "\u{feff}Term,Chapter,Page,Note\nfemur,1,12,\"long, strong\"\n\"say \"\"hi\"\"\",2,30,\"two\nlines\"\r\nulna,2,31,\n",
        )
        .unwrap();
        assert_eq!(t.format, Format::Csv);
        assert_eq!(t.columns, ["Term", "Chapter", "Page", "Note"]);
        assert!(t.header_row);
        assert_eq!(t.rows.len(), 3);
        assert_eq!(t.rows[0].cells[3], "long, strong");
        assert_eq!(t.rows[1].cells[0], "say \"hi\"");
        assert_eq!(t.rows[1].cells[3], "two\nlines");
        assert_eq!(t.rows[2].line, 5, "a quoted field over two lines moves the line count");
        assert_eq!(t.column("page"), Some(2));
        assert_eq!(t.column("2"), Some(1));
        assert_eq!(t.column("9"), None);
    }

    #[test]
    fn tsv_and_txt_are_read_and_txt_guesses_its_separator() {
        let t = read("a.tsv", "a\tb\n1\t2\n").unwrap();
        assert_eq!((t.format, t.separator, t.rows[0].cells.clone()), (Format::Tsv, Some('\t'), vec!["1".to_owned(), "2".to_owned()]));
        let t = read("a.txt", "word;meaning\nx;y\nz;w\n").unwrap();
        assert_eq!((t.separator, t.columns.clone()), (Some(';'), vec!["word".to_owned(), "meaning".to_owned()]));
        assert!(read("a.xlsx", "").is_err_and(|e| e.contains(".csv, .tsv, .txt")));
    }

    #[test]
    fn ankis_file_headers_are_read() {
        let text = "#separator:Pipe\n#html:true\n#columns:Front|Back|Deck|Tags\n#deck column:3\n#tags column:4\n#notetype:Basic\nfemur|thigh<br>bone &amp; <b>longest</b>|Bones::Leg|leg long\nulna|forearm|Bones::Arm|arm\n";
        let t = read("export.txt", text).unwrap();
        assert_eq!(t.separator, Some('|'));
        assert!(t.html && !t.header_row);
        assert_eq!(t.columns, ["Front", "Back", "Deck", "Tags"]);
        assert_eq!((t.deck_column, t.tags_column), (Some(2), Some(3)));
        assert_eq!(t.rows.len(), 2);
        assert_eq!(t.rows[0].cells[1], "thigh\nbone & **longest**");
        assert_eq!(t.rows[0].line, 7);
        assert!(t.ignored.iter().any(|i| i.contains("#notetype:Basic")));
        // Headers without #columns: numbered columns, every row data.
        let t = read("export.txt", "#separator:tab\n#html:false\nfemur\tthigh bone\nulna\tforearm\n").unwrap();
        assert_eq!(t.columns, ["1", "2"]);
        assert_eq!(t.rows.len(), 2);
        assert_eq!(t.column("2"), Some(1));
        assert!(read("x.txt", "#separator:Nope\na\n").is_err_and(|e| e.contains("Comma, Semicolon, Tab")));
    }

    #[test]
    fn markdown_tables_are_read_with_escaped_pipes_and_aliased_links() {
        let note = "---\ntype: note\n---\n# Bones\n\n| Term | Chapter | See |\n| --- | :-: | --- |\n| femur | 1 | [[Femur note\\|the femur]] |\n| a \\| b | 1 | [[Leg|leg]] |\n\nText between.\n\n| term | chapter | see |\n|---|---|---|\n| tibia | 2 | |\n\n| Other |\n| --- |\n| x |\n";
        let t = read("Bones.md", note).unwrap();
        assert_eq!(t.format, Format::Markdown);
        assert_eq!(t.columns, ["Term", "Chapter", "See"]);
        assert_eq!(t.rows.len(), 3, "both tables with the same columns");
        assert_eq!(t.rows[0].cells[2], "[[Femur note|the femur]]");
        assert_eq!(t.rows[1].cells[0], "a | b");
        assert_eq!(t.rows[1].cells[2], "[[Leg|leg]]");
        assert_eq!(t.rows[2].cells[0], "tibia");
        assert_eq!(t.rows[0].line, 8);
        assert!(t.ignored.iter().any(|i| i.contains("other columns (Other)")));
        assert!(read("Empty.md", "# Nothing\n\n- a list\n").is_err());
    }

    #[test]
    fn inspection_finds_duplicates_empty_cells_markers_and_odd_rows() {
        let mut text = String::from("Term,Chapter,Page\n");
        for i in 0..20 {
            text.push_str(&format!("bone{i},{},{}\n", i / 10 + 1, 10 + i));
        }
        text.push_str("bone3,2,40\n");
        text.push_str("scapula＊,2,41\n");
        text.push_str("clavicle＊,2,42\n");
        text.push_str(",2,43\n");
        text.push_str("Chapter three,,\n");
        text.push_str("the bones of the inner ear together,3,see 12\n");
        text.push_str("hip,3,50,extra\n");
        let t = read("Bones.csv", &text).unwrap();
        let i = inspect(&t, None);
        assert_eq!(i.rows, 27);
        assert_eq!(i.duplicates, vec![("bone3".to_owned(), vec![5, 22])]);
        assert_eq!(i.empty_keys, vec![25]);
        assert_eq!(i.columns[0].markers, vec![("＊".to_owned(), 2, vec![23, 24])]);
        assert_eq!(i.columns[1].values.first(), Some(&("1".to_owned(), 10)));
        assert!(i.odd.iter().any(|(l, why)| *l == 26 && why.contains("only one cell")), "{:?}", i.odd);
        assert!(i.odd.iter().any(|(l, why)| *l == 27 && why.contains("where the column holds numbers")), "{:?}", i.odd);
        assert!(i.odd.iter().any(|(l, why)| *l == 27 && why.contains("a phrase or a sentence")), "{:?}", i.odd);
        assert!(i.odd.iter().any(|(l, why)| *l == 28 && why.contains("4 cells")), "{:?}", i.odd);
        let report = i.report(&t, "Bones.csv");
        assert!(report.contains("CSV, 27 rows, 3 columns, separated by commas; the first row names the columns."), "{report}");
        assert!(
            report.contains("\"bone3\" (lines 5, 22)")
                && report.contains("\"＊\" recurs")
                && report.contains("rows have no Term (lines 25)"),
            "{report}"
        );
        assert!(report.contains("- line 2: Term: bone0 · Chapter: 1 · Page: 10"), "{report}");
        // Ordinary punctuation isn't a marker.
        assert!(markers_of("to eat.").is_empty() && markers_of("(x)").is_empty());
        assert_eq!(markers_of("*star"), ["*"]);
    }
}
