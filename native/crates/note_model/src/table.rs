//! GFM tables as editable cells.
//!
//! - Parsing and edits: `src/editor/table-model.ts`.
//! - Which tables get the widget: `tableModels` in `src/editor/table-preview.tsx`.
//! - Cell navigation and live cell edits: `src/components/TableEditor.tsx`.
//! - Rendered-text to source mapping: `tableCellPosition` in
//!   `src/editor/table-cell-position.ts` (the DOM hit test stays in the UI).

use markdown::{NodeKind, Tree};

use crate::text::{js_trim, js_trim_end, js_trim_start};

/// One cell: its trimmed text and that text's source range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableCell {
    pub from: usize,
    pub to: usize,
    pub text: String,
}

/// One source line of a table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableRow {
    pub from: usize,
    pub to: usize,
    pub cells: Vec<TableCell>,
    /// The trailing `|`, if the row has one.
    pub closing_pipe: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TableAlignment {
    Left,
    Center,
    Right,
}

/// A parsed table. `rows[0]` is the header; the delimiter row is separate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableModel {
    pub from: usize,
    pub to: usize,
    pub source: String,
    pub rows: Vec<TableRow>,
    pub delimiter: TableRow,
    /// One entry per column; its length is the column count.
    pub align: Vec<TableAlignment>,
}

impl TableModel {
    pub fn columns(&self) -> usize {
        self.align.len()
    }

    /// A cell's text, or "" for a cell the row doesn't have.
    pub fn cell_text(&self, row: usize, column: usize) -> &str {
        self.rows
            .get(row)
            .and_then(|r| r.cells.get(column))
            .map_or("", |cell| cell.text.as_str())
    }
}

/// A replacement in document coordinates (`TableChange`; a missing `to`
/// is `to == from`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableChange {
    pub from: usize,
    pub to: usize,
    pub insert: String,
}

impl TableChange {
    fn insert(at: usize, insert: String) -> TableChange {
        TableChange {
            from: at,
            to: at,
            insert,
        }
    }
}

/// Applies changes to `doc` (all in `doc`'s coordinates), back to front.
pub fn apply_changes(doc: &str, changes: &[TableChange]) -> String {
    let mut sorted: Vec<&TableChange> = changes.iter().collect();
    sorted.sort_by_key(|change| std::cmp::Reverse(change.from));
    let mut doc = doc.to_string();
    for change in sorted {
        doc.replace_range(change.from..change.to, &change.insert);
    }
    doc
}

/// `tableRow(text, offset)`: splits a line at unescaped pipes, keeping exact
/// source positions, including empty cells. Optional outer pipes are not
/// cells.
pub fn table_row(text: &str, offset: usize) -> TableRow {
    let bytes = text.as_bytes();
    let mut pipes = Vec::new();
    for (i, &byte) in bytes.iter().enumerate() {
        if byte == b'|' {
            let escapes = bytes[..i].iter().rev().take_while(|&&b| b == b'\\').count();
            if escapes.is_multiple_of(2) {
                pipes.push(i);
            }
        }
    }
    let leading = pipes
        .first()
        .is_some_and(|&first| js_trim(&text[..first]).is_empty());
    let last = pipes.last().copied();
    let trailing = last.is_some_and(|last| js_trim(&text[last + 1..]).is_empty());
    let mut bounds: Vec<isize> = vec![-1];
    bounds.extend(pipes.iter().map(|&p| p as isize));
    bounds.push(text.len() as isize);
    let mut cells = Vec::new();
    let start_index = usize::from(leading);
    let end_index = bounds.len().saturating_sub(if trailing { 2 } else { 1 });
    for i in start_index..end_index {
        let start = (bounds[i] + 1) as usize;
        let end = bounds[i + 1] as usize;
        let value = &text[start..end];
        let left = value.len() - js_trim_start(value).len();
        let right = js_trim_end(value).len();
        cells.push(TableCell {
            from: offset + start + left,
            to: offset + start + left.max(right),
            text: js_trim(value).to_string(),
        });
    }
    TableRow {
        from: offset,
        to: offset + text.len(),
        cells,
        closing_pipe: if trailing {
            last.map(|last| offset + last)
        } else {
            None
        },
    }
}

/// `/^:?-+:?$/`.
fn is_delimiter_cell(text: &str) -> bool {
    let inner = text.strip_prefix(':').unwrap_or(text);
    let inner = inner.strip_suffix(':').unwrap_or(inner);
    !inner.is_empty() && inner.bytes().all(|b| b == b'-')
}

/// `parseTable(source, from)`: the table at document offset `from`, or
/// `None` unless the second line is a delimiter row with as many cells as
/// the (non-empty) header.
pub fn parse_table(source: &str, from: usize) -> Option<TableModel> {
    let mut rows = Vec::new();
    let mut position = from;
    for line in source.split('\n') {
        rows.push(table_row(line.strip_suffix('\r').unwrap_or(line), position));
        position += line.len() + 1;
    }
    let delimiter = rows.get(1)?;
    if rows[0].cells.is_empty()
        || delimiter.cells.len() != rows[0].cells.len()
        || !delimiter
            .cells
            .iter()
            .all(|cell| is_delimiter_cell(&cell.text))
    {
        return None;
    }
    let align = delimiter
        .cells
        .iter()
        .map(
            |cell| match (cell.text.starts_with(':'), cell.text.ends_with(':')) {
                (true, true) => TableAlignment::Center,
                (false, true) => TableAlignment::Right,
                _ => TableAlignment::Left,
            },
        )
        .collect();
    let delimiter = rows.remove(1);
    Some(TableModel {
        from,
        to: from + source.len(),
        source: source.to_string(),
        rows,
        delimiter,
        align,
    })
}

/// `tableModels(state)`: the tables that get the table widget: `Table`
/// nodes directly under the document and not inside leading frontmatter.
/// Tables in lists and quotes keep source editing.
///
/// The frontmatter test is the TypeScript's own regex,
/// `/^---\r?\n[\s\S]*?\r?\n---(?:\r?\n|$)/` over the first 100,000 bytes
/// (UTF-16 units there). Quirk: an empty block (`---\n---\n`) doesn't match.
pub fn table_models(text: &str, tree: &Tree) -> Vec<TableModel> {
    table_models_in(text, tree, 0..tree.top_level().len())
}

/// [`table_models`] among the top-level blocks `children` (indices into
/// `Tree::top_level`).
pub fn table_models_in(text: &str, tree: &Tree, children: std::ops::Range<usize>) -> Vec<TableModel> {
    let metadata = metadata_len(text);
    // Top-level tables only, so only the root's children are looked at.
    tree.top_level()[children]
        .iter()
        .map(|&index| tree.node(index))
        .filter(|node| node.is(NodeKind::Table) && node.from() as usize >= metadata)
        .filter_map(|node| {
            parse_table(
                &text[node.from() as usize..node.to() as usize],
                node.from() as usize,
            )
        })
        .collect()
}

fn metadata_len(text: &str) -> usize {
    let mut limit = text.len().min(100_000);
    while !text.is_char_boundary(limit) {
        limit -= 1;
    }
    let slice = &text[..limit];
    let open = if slice.starts_with("---\r\n") {
        5
    } else if slice.starts_with("---\n") {
        4
    } else {
        return 0;
    };
    // The lazy body may include the `\r` of `\r?\n`, so any `\n---` at or
    // after the opening line's end closes.
    for (i, _) in slice[open..].match_indices("\n---") {
        let after = open + i + 4;
        let tail = &slice[after..];
        if tail.is_empty() {
            return after;
        }
        if tail.starts_with('\n') {
            return after + 1;
        }
        if tail.starts_with("\r\n") {
            return after + 2;
        }
    }
    0
}

/// `encodeTableCell`: newlines become spaces and structural pipes are
/// escaped, without double-escaping pipes that already are.
pub fn encode_table_cell(value: &str) -> String {
    let value = value.replace("\r\n", " ").replace('\n', " ");
    let mut out = String::with_capacity(value.len());
    let mut slashes = 0usize;
    for c in value.chars() {
        if c == '|' && slashes.is_multiple_of(2) {
            out.push('\\');
        }
        slashes = if c == '\\' { slashes + 1 } else { 0 };
        out.push(c);
    }
    out
}

fn append_cells(row: &TableRow, values: &[String]) -> TableChange {
    let insert = match row.closing_pipe {
        None => values.iter().map(|value| format!(" | {value}")).collect(),
        Some(_) => values.iter().map(|value| format!("| {value} ")).collect(),
    };
    TableChange::insert(row.closing_pipe.unwrap_or(row.to), insert)
}

/// `changeTableCell`: replaces one cell's text (encoded), or appends the
/// missing cells up to `column` when the row is short. `row` 0 is the header.
pub fn change_table_cell(
    model: &TableModel,
    row: usize,
    column: usize,
    value: &str,
) -> TableChange {
    let target = &model.rows[row];
    let insert = encode_table_cell(value);
    if let Some(cell) = target.cells.get(column) {
        return TableChange {
            from: cell.from,
            to: cell.to,
            insert,
        };
    }
    let mut values = vec![String::new(); column.saturating_sub(target.cells.len())];
    values.push(insert);
    append_cells(target, &values)
}

/// `addTableRow`: an empty row after the table, with the table's line ending.
pub fn add_table_row(model: &TableModel) -> TableChange {
    let newline = if model.source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let cells = vec![" "; model.align.len()].join(" | ");
    TableChange::insert(model.to, format!("{newline}| {cells} |"))
}

/// `addTableColumn`: an empty cell on every row (after filling short rows)
/// and a `---` delimiter cell.
pub fn add_table_column(model: &TableModel) -> Vec<TableChange> {
    let mut changes: Vec<TableChange> = model
        .rows
        .iter()
        .map(|row| {
            let mut values = vec![String::new(); model.align.len().saturating_sub(row.cells.len())];
            values.push(String::new());
            append_cells(row, &values)
        })
        .collect();
    changes.push(append_cells(&model.delimiter, &["---".to_string()]));
    changes
}

/// A key the cell editor handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellKey {
    Tab,
    ShiftTab,
    Enter,
}

/// Where the cell editor goes next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CellMove {
    /// Leave the table (before the first cell): focus the table tools.
    Leave,
    /// Edit this cell. `add_row` is set when the move passes the last row:
    /// dispatch it before activating the cell.
    Cell {
        row: usize,
        column: usize,
        add_row: Option<TableChange>,
    },
}

/// `TableEditor`'s Tab, Shift-Tab and Enter: Tab moves along the row and
/// wraps to the next, Shift-Tab back, Enter down the column. Moving past the
/// last row adds one.
pub fn navigate(model: &TableModel, row: usize, column: usize, key: CellKey) -> CellMove {
    let rows = model.rows.len() as isize;
    let columns = model.columns().max(1) as isize;
    let (next_row, next_column) = match key {
        CellKey::Tab | CellKey::ShiftTab => {
            let next =
                row as isize * columns + column as isize + if key == CellKey::Tab { 1 } else { -1 };
            (next.div_euclid(columns), (next + columns) % columns)
        }
        CellKey::Enter => (row as isize + 1, column as isize),
    };
    if next_row < 0 {
        return CellMove::Leave;
    }
    let add_row = (next_row >= rows).then(|| add_table_row(model));
    CellMove::Cell {
        row: next_row as usize,
        column: next_column as usize,
        add_row,
    }
}

/// The cell editor's source range for the active cell (`editing` in
/// TableEditor): set from the cell when it is activated and advanced by
/// each keystroke, so typing never reparses the table to find the cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellRange {
    pub from: usize,
    pub to: usize,
}

/// One keystroke in the cell editor (`onChange`): the change to dispatch and
/// the active cell's range afterwards. With a known range the value replaces
/// it; otherwise (the row was short) `change_table_cell` appends the cell,
/// and the range comes from reparsing the patched table.
pub fn cell_input(
    model: &TableModel,
    row: usize,
    column: usize,
    editing: Option<CellRange>,
    value: &str,
) -> (TableChange, Option<CellRange>) {
    let patch = match editing {
        Some(range) => TableChange {
            from: range.from,
            to: range.to,
            insert: encode_table_cell(value),
        },
        None => change_table_cell(model, row, column, value),
    };
    let next_range = match editing {
        Some(range) => Some(CellRange {
            from: range.from,
            to: range.from + patch.insert.len(),
        }),
        None => {
            let mut next = model.source.clone();
            next.replace_range(
                patch.from - model.from..patch.to - model.from,
                &patch.insert,
            );
            parse_table(&next, model.from)
                .and_then(|table| {
                    table
                        .rows
                        .get(row)
                        .and_then(|r| r.cells.get(column))
                        .cloned()
                })
                .map(|cell| CellRange {
                    from: cell.from,
                    to: cell.to,
                })
        }
    };
    (patch, next_range)
}

/// The range to start editing a cell with, when it is activated: the cell's
/// own range, or `None` for a cell the row lacks.
pub fn cell_range(model: &TableModel, row: usize, column: usize) -> Option<CellRange> {
    model
        .rows
        .get(row)?
        .cells
        .get(column)
        .map(|cell| CellRange {
            from: cell.from,
            to: cell.to,
        })
}

/// The cell preview's Markdown prefix: a cell renders inside a synthetic
/// one-cell table, so rendered text offsets subtract this length.
pub const CELL_MARKDOWN_PREFIX: &str = "| Cell |\n| --- |\n| ";

/// The source offset in a cell's text for a click resolved to a rendered
/// text run (`tableCellPosition` after its hit test).
///
/// - `source`: the cell's Markdown text.
/// - `run_start`: the run's source offset (`data-cell-source`, already
///   minus [`CELL_MARKDOWN_PREFIX`]); `None` or out of range gives the end.
/// - `run_text`: the run's rendered text; `offset`: the clicked byte offset
///   in it (rounded to the nearer side of the character).
/// - `in_code`: the run is inside inline code, so leading backticks skip.
///
/// Walks the rendered characters, finding each in the source in order,
/// which steps over escapes and Markdown syntax; HTML entities consume
/// their whole source when they decode to the rendered text.
/// Simplification: only numeric entities and a small set of named ones
/// decode (`ENTITIES`); others fall back to the character walk.
pub fn cell_source_position(
    source: &str,
    run_start: Option<usize>,
    run_text: &str,
    offset: usize,
    in_code: bool,
) -> usize {
    let Some(start) = run_start.filter(|&start| start <= source.len()) else {
        return source.len();
    };
    let mut position = start;
    if in_code {
        position += source[position..].len() - source[position..].trim_start_matches('`').len();
    }
    let mut index = 0;
    while index < offset.min(run_text.len()) {
        if source[position..].starts_with('&')
            && let Some((length, decoded)) = entity(&source[position..])
            && run_text[index..].starts_with(&decoded)
        {
            position += length;
            index += decoded.len();
            continue;
        }
        let Some(c) = run_text[index..].chars().next() else {
            break;
        };
        if let Some(found) = source[position..].find(c) {
            position += found + c.len_utf8();
        }
        index += c.len_utf8();
    }
    position.min(source.len())
}

const ENTITIES: &[(&str, &str)] = &[
    ("amp", "&"),
    ("lt", "<"),
    ("gt", ">"),
    ("quot", "\""),
    ("apos", "'"),
    ("nbsp", "\u{A0}"),
    ("copy", "©"),
    ("reg", "®"),
    ("trade", "™"),
    ("hellip", "…"),
    ("mdash", "—"),
    ("ndash", "–"),
    ("lsquo", "‘"),
    ("rsquo", "’"),
    ("ldquo", "“"),
    ("rdquo", "”"),
    ("times", "×"),
    ("divide", "÷"),
    ("deg", "°"),
    ("middot", "·"),
    ("bull", "•"),
    ("larr", "←"),
    ("rarr", "→"),
    ("uarr", "↑"),
    ("darr", "↓"),
];

/// `/^&(?:#\d+|#x[\da-f]+|[a-z]+);/i` and its decoding.
fn entity(source: &str) -> Option<(usize, String)> {
    let body = source.strip_prefix('&')?;
    let end = body.find(';')?;
    let name = &body[..end];
    let decoded = if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
        if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        char::from_u32(u32::from_str_radix(hex, 16).ok()?)
            .unwrap_or('\u{FFFD}')
            .to_string()
    } else if let Some(digits) = name.strip_prefix('#') {
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        char::from_u32(digits.parse().ok()?)
            .unwrap_or('\u{FFFD}')
            .to_string()
    } else {
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphabetic()) {
            return None;
        }
        ENTITIES
            .iter()
            .find(|(entity, _)| *entity == name)?
            .1
            .to_string()
    };
    Some((end + 2, decoded))
}
