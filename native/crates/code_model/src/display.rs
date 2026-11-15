//! Display rows: the buffer's lines as the editor draws them, with folded
//! regions hidden and, when word wrap is on, long lines split into several
//! rows. With neither, a row is a line and nothing is stored.
//!
//! A row is a byte range of one line plus the indentation its wrapped
//! continuation is drawn at. Columns on screen are display columns (tabs
//! expanded from the start of the line), so a wrapped row's x is its indent
//! plus the distance from its first character.
//!
//! Folds are kept as byte offsets (the end of the header line, the end of
//! the last hidden line) and carried through edits by the editor; the map is
//! rebuilt when the text's version, the folds, the wrap width or the tab
//! size change.

use crate::Text as _;
use crate::movement::display_column;
use ropey::Rope;

/// One drawn row: a line's bytes `start..end`, drawn from display column
/// `indent` (non-zero only on wrapped continuations).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub line: usize,
    pub start: usize,
    pub end: usize,
    pub indent: usize,
}

impl Row {
    /// Whether this row starts its line (it gets the line number).
    pub fn first(&self) -> bool {
        self.start == 0
    }
}

/// A folded region: `start` is the end of the header line (still shown),
/// `end` the end of the last hidden line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fold {
    pub start: usize,
    pub end: usize,
}

#[derive(Default)]
pub struct DisplayMap {
    key: Option<(u64, Option<usize>, usize, u64)>,
    /// Every row, when anything is folded or wrapped.
    rows: Option<Vec<Row>>,
    /// The first row of each line (a hidden line: its fold header's last row).
    line_rows: Vec<usize>,
}

impl DisplayMap {
    /// Brings the map up to date. `folds` are sorted by start and do not
    /// overlap; `epoch` changes whenever they do.
    pub fn sync(&mut self, rope: &Rope, version: u64, wrap: Option<usize>, tab: usize, folds: &[Fold], epoch: u64) {
        let key = (version, wrap, tab, epoch);
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        if wrap.is_none() && folds.is_empty() {
            self.rows = None;
            self.line_rows = Vec::new();
            return;
        }
        let lines = rope.len_lines();
        let mut rows = Vec::with_capacity(lines);
        let mut line_rows = Vec::with_capacity(lines);
        let mut folds = folds
            .iter()
            .map(|f| (rope.byte_to_line(f.start.min(rope.len_bytes())), rope.byte_to_line(f.end.min(rope.len_bytes()))))
            .peekable();
        let mut line = 0;
        while line < lines {
            line_rows.push(rows.len());
            push_line(rope, line, wrap, tab, &mut rows);
            // Lines hidden by folds that start on this line.
            let mut hidden_to = line;
            while let Some(&(header, last)) = folds.peek() {
                if header > line {
                    break;
                }
                folds.next();
                if header == line {
                    hidden_to = hidden_to.max(last);
                }
            }
            let header_row = rows.len() - 1;
            for _ in line + 1..=hidden_to.min(lines - 1) {
                line_rows.push(header_row);
            }
            line = hidden_to + 1;
        }
        self.rows = Some(rows);
        self.line_rows = line_rows;
    }

    pub fn row_count(&self, rope: &Rope) -> usize {
        self.rows.as_ref().map_or(rope.len_lines(), Vec::len)
    }

    pub fn row(&self, rope: &Rope, index: usize) -> Row {
        match &self.rows {
            Some(rows) => rows[index.min(rows.len() - 1)],
            None => {
                let line = index.min(rope.len_lines() - 1);
                Row { line, start: 0, end: rope.line_end(line) - rope.line_start(line), indent: 0 }
            }
        }
    }

    /// The row an offset is drawn on. An offset at a wrap point belongs to
    /// the row it starts; one in a folded line, to its fold's header.
    pub fn row_of(&self, rope: &Rope, offset: usize) -> usize {
        let offset = offset.min(rope.len_bytes());
        let line = rope.byte_to_line(offset);
        let Some(rows) = &self.rows else { return line };
        let mut index = self.line_rows[line];
        if rows[index].line != line {
            return index;
        }
        let column = offset - rope.line_to_byte(line);
        while index + 1 < rows.len() && rows[index + 1].line == line && rows[index + 1].start <= column {
            index += 1;
        }
        index
    }

    /// The display column an offset is drawn at, in its row.
    pub fn x_of(&self, rope: &Rope, offset: usize, tab: usize) -> usize {
        let offset = offset.min(rope.len_bytes());
        let row = self.row(rope, self.row_of(rope, offset));
        let line_start = rope.line_to_byte(row.line);
        let line = rope.line_text(row.line);
        let column = (offset.saturating_sub(line_start)).clamp(row.start, row.end.max(row.start));
        let column = if rope.byte_to_line(offset) == row.line { column } else { row.end };
        row.indent + display_column(&line, column, tab) - display_column(&line, row.start, tab)
    }

    /// The offset nearest a display column in a row. On a wrapped row that
    /// continues, the last position is before its final character, so the
    /// caret stays on this row.
    pub fn offset_in_row(&self, rope: &Rope, index: usize, x: f32, tab: usize) -> usize {
        let row = self.row(rope, index);
        let line = rope.line_text(row.line);
        let base = display_column(&line, row.start, tab) as f32 - row.indent as f32;
        let target = x + base;
        let mut current = display_column(&line, row.start, tab);
        let mut at = row.end;
        for (i, ch) in line[row.start..row.end].char_indices() {
            let width = if ch == '\t' { tab - current % tab } else { 1 };
            if target < current as f32 + width as f32 / 2. {
                at = row.start + i;
                break;
            }
            current += width;
        }
        let continues = row.end < line.len() && index + 1 < self.row_count(rope) && self.row(rope, index + 1).line == row.line;
        if continues && at >= row.end {
            at = line[..row.end].char_indices().next_back().map_or(row.start, |(i, _)| i).max(row.start);
        }
        rope.line_to_byte(row.line) + at
    }
}

/// A line's text without its newline.
trait LineText {
    fn line_text(&self, line: usize) -> String;
}

impl LineText for Rope {
    fn line_text(&self, line: usize) -> String {
        crate::Text::line(self, line).into_owned()
    }
}

/// Splits one line into rows of at most `wrap` display columns, breaking
/// after spaces and punctuation where it can; continuations are drawn at
/// the line's own indentation (unless that leaves too little room).
fn push_line(rope: &Rope, line: usize, wrap: Option<usize>, tab: usize, rows: &mut Vec<Row>) {
    let start = rope.line_to_byte(line);
    let end = rope.line_end(line);
    let len = end - start;
    let Some(width) = wrap.filter(|&w| len > w || rope.byte_slice(start..end).chars().any(|c| c == '\t')) else {
        rows.push(Row { line, start: 0, end: len, indent: 0 });
        return;
    };
    let text = rope.line_text(line);
    let width = width.max(8);
    let lead = display_column(&text, text.len() - text.trim_start().len(), tab);
    let indent = if lead <= width / 2 { lead } else { 0 };
    let mut row_start = 0;
    let mut row_indent = 0;
    let mut column = 0; // display column from the line's start
    let mut row_column = 0; // display column where the row's text starts
    let mut last_break: Option<(usize, usize)> = None; // (byte, column) after a break opportunity
    let mut chars = text.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        let w = if ch == '\t' { tab - column % tab } else { 1 };
        if column + w - row_column + row_indent > width && at > row_start {
            let (cut, cut_column) = match last_break {
                Some((b, c)) if b > row_start => (b, c),
                _ => (at, column),
            };
            rows.push(Row { line, start: row_start, end: cut, indent: row_indent });
            row_start = cut;
            row_column = cut_column;
            row_indent = indent;
            last_break = None;
        }
        column += w;
        let next = chars.peek().map(|&(_, c)| c);
        let breaks = ch == ' '
            || ch == '\t'
            || (matches!(ch, ',' | ';' | '(' | '[' | '{' | '.' | '-' | '/' | '|' | '&' | '+' | '=') && next.is_some_and(|n| n != ' '));
        if breaks {
            last_break = Some((at + ch.len_utf8(), column));
        }
    }
    rows.push(Row { line, start: row_start, end: len, indent: row_indent });
}

/// The rows a line's foldable region covers: the next non-blank line is
/// indented deeper than `row`, and the region runs to the last non-blank
/// line before the indentation comes back (a closing bracket's line stays
/// shown). Scans at most `limit` lines.
pub fn fold_region(rope: &Rope, row: usize, tab: usize, limit: usize) -> Option<(usize, usize)> {
    let lines = rope.len_lines();
    let indent_of = |r: usize| -> Option<usize> {
        let line = crate::Text::line(rope, r);
        let trimmed = line.trim_start();
        (!trimmed.is_empty()).then(|| display_column(&line, line.len() - trimmed.len(), tab))
    };
    let base = indent_of(row)?;
    let mut r = row + 1;
    let mut last = None;
    while r < lines && r <= row + limit {
        match indent_of(r) {
            None => {}
            Some(indent) if indent > base => last = Some(r),
            Some(_) => break,
        }
        r += 1;
    }
    last.map(|last| (row, last))
}

/// Every foldable region, in one pass: (header row, last row).
pub fn all_fold_regions(rope: &Rope, tab: usize) -> Vec<(usize, usize)> {
    let lines = rope.len_lines();
    let mut regions = Vec::new();
    // Open headers: (indent, row), with the last non-blank row seen inside.
    let mut stack: Vec<(usize, usize, usize)> = Vec::new();
    let mut previous: Option<(usize, usize)> = None; // (row, indent) of the last non-blank line
    for r in 0..lines {
        let line = crate::Text::line(rope, r);
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            continue;
        }
        let indent = display_column(&line, line.len() - trimmed.len(), tab);
        while let Some(&(open, header, last)) = stack.last() {
            if indent > open {
                break;
            }
            stack.pop();
            if last > header {
                regions.push((header, last));
            }
        }
        if let Some((prev_row, prev_indent)) = previous
            && indent > prev_indent
        {
            stack.push((prev_indent, prev_row, r));
        }
        for entry in stack.iter_mut() {
            entry.2 = r;
        }
        previous = Some((r, indent));
    }
    for (_, header, last) in stack {
        if last > header {
            regions.push((header, last));
        }
    }
    regions.sort();
    regions
}

/// The fold for rows `header..=last`.
pub fn fold_for(rope: &Rope, header: usize, last: usize) -> Fold {
    Fold { start: rope.line_end(header), end: rope.line_end(last) }
}

/// Folds sorted, with any inside another dropped (the outer one hides them).
pub fn normalize(folds: &mut Vec<Fold>) {
    folds.sort_by_key(|f| (f.start, std::cmp::Reverse(f.end)));
    let mut out: Vec<Fold> = Vec::with_capacity(folds.len());
    for fold in folds.drain(..) {
        if fold.end <= fold.start {
            continue;
        }
        if out.last().is_some_and(|last| fold.start < last.end) {
            continue;
        }
        out.push(fold);
    }
    *folds = out;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str, wrap: Option<usize>, folds: &[Fold]) -> (DisplayMap, Rope) {
        let rope = Rope::from_str(text);
        let mut map = DisplayMap::default();
        map.sync(&rope, 1, wrap, 4, folds, 1);
        (map, rope)
    }

    #[test]
    fn identity_without_folds_or_wrap() {
        let (map, rope) = rows("a\nbb\n", None, &[]);
        assert_eq!(map.row_count(&rope), 3);
        assert_eq!(map.row_of(&rope, 3), 1);
        assert_eq!(map.x_of(&rope, 4, 4), 2);
    }

    #[test]
    fn wraps_at_spaces_with_the_line_indent() {
        let text = "    alpha beta gamma delta";
        let (map, rope) = rows(text, Some(14), &[]);
        let all: Vec<Row> = (0..map.row_count(&rope)).map(|r| map.row(&rope, r)).collect();
        // Continuations start 4 columns in, leaving 10 for text.
        assert_eq!(all.len(), 4, "{all:?}");
        assert_eq!(&text[all[0].start..all[0].end], "    alpha ");
        assert_eq!(&text[all[1].start..all[1].end], "beta ");
        assert_eq!(&text[all[2].start..all[2].end], "gamma ");
        assert_eq!(all[1].indent, 4);
        // The offset at a wrap point starts the next row.
        assert_eq!(map.row_of(&rope, all[1].start), 1);
        assert_eq!(map.x_of(&rope, all[1].start, 4), 4);
        // Clicking past a continuing row's end stays on it.
        let at = map.offset_in_row(&rope, 0, 40., 4);
        assert_eq!(map.row_of(&rope, at), 0);
    }

    #[test]
    fn long_words_break_hard() {
        let (map, rope) = rows("abcdefghijklmnop", Some(8), &[]);
        assert_eq!(map.row_count(&rope), 2);
        assert_eq!(map.row(&rope, 1).start, 8);
    }

    #[test]
    fn folds_hide_lines() {
        let text = "def f():\n    a\n    b\nc\n";
        let rope = Rope::from_str(text);
        let (header, last) = fold_region(&rope, 0, 4, 1000).unwrap();
        assert_eq!((header, last), (0, 2));
        let fold = fold_for(&rope, header, last);
        let (map, rope) = rows(text, None, &[fold]);
        assert_eq!(map.row_count(&rope), 3);
        assert_eq!(map.row(&rope, 1).line, 3);
        assert_eq!(map.row_of(&rope, text.find('b').unwrap()), 0);
    }

    #[test]
    fn all_regions_nest() {
        let text = "class A:\n    def f(self):\n        pass\n\n    def g(self):\n        pass\nx = 1\n";
        let rope = Rope::from_str(text);
        assert_eq!(all_fold_regions(&rope, 4), vec![(0, 5), (1, 2), (4, 5)]);
        assert_eq!(fold_region(&rope, 1, 4, 1000), Some((1, 2)));
        let braces = Rope::from_str("fn f() {\n    1\n}\n");
        assert_eq!(fold_region(&braces, 0, 4, 1000), Some((0, 1)));
    }
}
