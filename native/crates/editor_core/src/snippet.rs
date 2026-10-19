//! Snippets with tab stops: `snippet`, `nextSnippetField`,
//! `prevSnippetField` and `clearSnippet` from `@codemirror/autocomplete`
//! (`snippet.ts`), which the Electron editor's math typing uses.
//!
//! A template's fields are written `#{1}` or `${1}` (optionally
//! `#{1:default}`, or named `#{name}`); `\{` and `\}` are literal braces.
//! Inserting one selects its first field; Tab and Shift-Tab move between
//! fields; the snippet ends when the selection leaves the active field, a
//! field's text is deleted around it, or the last field is reached.

use crate::change::{ChangeDesc, ChangeSpec, MapMode};
use crate::selection::EditorSelection;
use crate::state::{EditorState, Isolate, Transaction};

/// A field's place in a template line (`FieldPos`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FieldPos {
    field: usize,
    line: usize,
    from: usize,
    to: usize,
}

/// A parsed template (`Snippet`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    lines: Vec<String>,
    positions: Vec<FieldPos>,
}

/// One field's range in the document (`FieldRange`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldRange {
    pub field: usize,
    pub from: usize,
    pub to: usize,
}

impl FieldRange {
    /// `map`: `None` once the text around the field is deleted.
    fn map(&self, changes: &ChangeDesc) -> Option<FieldRange> {
        let from = changes.map_pos_mode(self.from, -1, MapMode::TrackDel)?;
        let to = changes.map_pos_mode(self.to, 1, MapMode::TrackDel)?;
        Some(FieldRange { field: self.field, from, to })
    }
}

/// The snippet being filled in (`ActiveSnippet`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveSnippet {
    pub ranges: Vec<FieldRange>,
    pub active: usize,
}

impl ActiveSnippet {
    /// Follows a later transaction (`snippetState.update`): fields map
    /// through edits, and a selection outside the active field ends the
    /// snippet. (The transaction that sets a snippet doesn't map it.)
    pub fn update(self, tr: &Transaction, selection: &EditorSelection) -> Option<ActiveSnippet> {
        let mut value = self;
        if tr.doc_changed() {
            let ranges: Option<Vec<FieldRange>> = value.ranges.iter().map(|r| r.map(tr.changes.desc())).collect();
            value = ActiveSnippet { ranges: ranges?, active: value.active };
        }
        if tr.selection.is_some() && !value.selection_inside_field(selection) {
            return None;
        }
        Some(value)
    }

    fn selection_inside_field(&self, selection: &EditorSelection) -> bool {
        selection.ranges().iter().all(|range| {
            self.ranges
                .iter()
                .any(|r| r.field == self.active && r.from <= range.from && r.to >= range.to)
        })
    }

    pub fn has_next(&self) -> bool {
        self.ranges.iter().any(|r| r.field == self.active + 1)
    }

    pub fn has_prev(&self) -> bool {
        self.active > 0
    }
}

/// `fieldSelection`: every range of field `field`, the first one main.
fn field_selection(ranges: &[FieldRange], field: usize) -> EditorSelection {
    let selected: Vec<_> = ranges
        .iter()
        .filter(|r| r.field == field)
        .map(|r| EditorSelection::range(r.from, r.to))
        .collect();
    EditorSelection::create(selected, 0)
}

impl Snippet {
    /// `Snippet.parse`.
    pub fn parse(template: &str) -> Snippet {
        let mut fields: Vec<(Option<usize>, String)> = Vec::new();
        let mut lines: Vec<String> = Vec::new();
        let mut positions: Vec<FieldPos> = Vec::new();
        for raw_line in template.split("\r\n").flat_map(|l| l.split(['\r', '\n'])) {
            let mut line = raw_line.to_owned();
            while let Some(m) = find_field(&line) {
                // `${0}` is the cursor's final position, after every other stop.
                let seq = if m.seq == Some(0) { Some(1_000_000_000) } else { m.seq };
                let raw_name = m.name.clone();
                let name = unescape_braces(&raw_name);
                let found = fields.iter().position(|(s, n)| match seq {
                    Some(seq) => *s == Some(seq),
                    None => !name.is_empty() && *n == name,
                });
                let found = match found {
                    Some(found) => found,
                    None => {
                        let mut i = 0;
                        while i < fields.len() && (seq.is_none() || fields[i].0.is_some_and(|s| Some(s) < seq)) {
                            i += 1;
                        }
                        fields.insert(i, (seq, name.clone()));
                        for pos in &mut positions {
                            if pos.field >= i {
                                pos.field += 1;
                            }
                        }
                        i
                    }
                };
                for pos in &mut positions {
                    if pos.line == lines.len() && pos.from > m.index {
                        let snip = if m.has_default { 3 + m.seq_text.len() } else { 2 };
                        pos.from -= snip;
                        pos.to -= snip;
                    }
                }
                positions.push(FieldPos { field: found, line: lines.len(), from: m.index, to: m.index + name.len() });
                line = format!("{}{}{}", &line[..m.index], raw_name, &line[m.index + m.len..]);
            }
            // `\{` and `\}` become braces, shifting fields after them (compared
            // with the match's offset in the unreplaced line, as `replace`'s
            // callback sees it).
            let mut out = String::with_capacity(line.len());
            let mut chars = line.char_indices().peekable();
            while let Some((index, ch)) = chars.next() {
                if ch == '\\' && matches!(chars.peek(), Some((_, '{' | '}'))) {
                    for pos in &mut positions {
                        if pos.line == lines.len() && pos.from > index {
                            pos.from -= 1;
                            pos.to -= 1;
                        }
                    }
                    continue;
                }
                out.push(ch);
            }
            lines.push(out);
        }
        Snippet { lines, positions }
    }

    /// `instantiate`: lines after the first take the insertion line's
    /// indentation, plus an indent unit (two spaces) per leading tab.
    pub fn instantiate(&self, state: &EditorState, pos: usize) -> (String, Vec<FieldRange>) {
        let line = state.line_at(pos);
        let line_text = state.line_text(line);
        let base_indent: String = line_text.chars().take_while(|c| c.is_whitespace()).collect();
        let mut text: Vec<String> = Vec::new();
        let mut line_start = vec![pos];
        let mut at = pos;
        for line in &self.lines {
            let mut line = line.clone();
            if !text.is_empty() {
                let tabs = line.chars().take_while(|c| *c == '\t').count();
                let indent = format!("{base_indent}{}", "  ".repeat(tabs));
                line_start.push(at + indent.len() - tabs);
                line = format!("{indent}{}", &line[tabs..]);
            }
            at += line.len() + 1;
            text.push(line);
        }
        let ranges = self
            .positions
            .iter()
            .map(|p| FieldRange { field: p.field, from: line_start[p.line] + p.from, to: line_start[p.line] + p.to })
            .collect();
        (text.join("\n"), ranges)
    }
}

struct FieldMatch {
    index: usize,
    len: usize,
    seq: Option<usize>,
    seq_text: String,
    has_default: bool,
    name: String,
}

/// `/[#$]\{(?:(\d+)(?::([^{}]*))?|((?:\\[{}]|[^{}])*))\}/`.
fn find_field(line: &str) -> Option<FieldMatch> {
    let bytes = line.as_bytes();
    let mut start = 0;
    while start + 1 < bytes.len() {
        if (bytes[start] == b'#' || bytes[start] == b'$') && bytes[start + 1] == b'{' {
            let body = start + 2;
            // Numbered: digits, optional `:default` without braces.
            let digits = bytes[body..].iter().take_while(|b| b.is_ascii_digit()).count();
            if digits > 0 {
                let after = body + digits;
                if bytes.get(after) == Some(&b'}') {
                    return Some(FieldMatch {
                        index: start,
                        len: after + 1 - start,
                        seq: line[body..after].parse().ok(),
                        seq_text: line[body..after].to_owned(),
                        has_default: false,
                        name: String::new(),
                    });
                }
                if bytes.get(after) == Some(&b':')
                    && let Some(end) = line[after + 1..].find(['{', '}']).map(|i| after + 1 + i)
                    && bytes[end] == b'}'
                {
                    return Some(FieldMatch {
                        index: start,
                        len: end + 1 - start,
                        seq: line[body..after].parse().ok(),
                        seq_text: line[body..after].to_owned(),
                        has_default: true,
                        name: line[after + 1..end].to_owned(),
                    });
                }
            }
            // Named: anything but unescaped braces.
            let mut i = body;
            let mut ok = false;
            while i < bytes.len() {
                match bytes[i] {
                    b'\\' if matches!(bytes.get(i + 1), Some(b'{' | b'}')) => i += 2,
                    b'{' => break,
                    b'}' => {
                        ok = true;
                        break;
                    }
                    _ => i += 1,
                }
            }
            if ok {
                return Some(FieldMatch {
                    index: start,
                    len: i + 1 - start,
                    seq: None,
                    seq_text: String::new(),
                    has_default: false,
                    name: line[body..i].to_owned(),
                });
            }
        }
        start += 1;
    }
    None
}

fn unescape_braces(text: &str) -> String {
    text.replace("\\{", "{").replace("\\}", "}")
}

/// `snippet(template)(view, null, from, to)`: the transaction inserting it
/// over `from..to` (extended over the selection when `to` is its start),
/// and the snippet to keep active (when it has fields after the first).
pub fn insert_snippet(
    state: &EditorState,
    snippet: &Snippet,
    from: usize,
    to: usize,
) -> (Transaction, Option<ActiveSnippet>) {
    let (text, ranges) = snippet.instantiate(state, from);
    let main = state.selection().main();
    let to = if to == main.from { main.to } else { to };
    let mut tr = state.update([ChangeSpec::replace(from, to, text)]).scroll();
    if !ranges.is_empty() {
        tr = tr.with_selection(field_selection(&ranges, 0));
    }
    let active = ranges.iter().any(|r| r.field > 0).then(|| ActiveSnippet { ranges, active: 0 });
    (tr.user_event("input.type").isolate(Isolate::Before), active)
}

/// `moveField(dir)`: the transaction selecting the next or previous field,
/// and what stays active (nothing after the last field).
pub fn move_field(state: &EditorState, active: &ActiveSnippet, forward: bool) -> Option<(Transaction, Option<ActiveSnippet>)> {
    if !forward && active.active == 0 {
        return None;
    }
    let next = if forward { active.active + 1 } else { active.active - 1 };
    let last = forward && !active.ranges.iter().any(|r| r.field == next + 1);
    let tr = state.select(field_selection(&active.ranges, next)).scroll();
    Some((tr, (!last).then(|| ActiveSnippet { ranges: active.ranges.clone(), active: next })))
}

/// The Electron math snippets' `$0`, `$1` stops as CodeMirror fields,
/// keeping TeX's escaped braces literal (`snippetTemplate`).
pub fn snippet_template(replacement: &str) -> String {
    let escaped = replacement.replace("\\{", "\\\\{").replace("\\}", "\\\\}");
    let mut out = String::with_capacity(escaped.len());
    let mut chars = escaped.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '$'
            && let Some(digit) = chars.peek().and_then(|c| c.to_digit(10))
        {
            chars.next();
            out.push_str(&format!("#{{{}}}", digit + 1));
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Config;

    #[test]
    fn parses_fields_in_order() {
        let snippet = Snippet::parse(&snippet_template("\\frac{$0}{$1}$2"));
        assert_eq!(snippet.lines, vec!["\\frac{}{}"]);
        let fields: Vec<(usize, usize)> = snippet.positions.iter().map(|p| (p.field, p.from)).collect();
        assert_eq!(fields, vec![(0, 6), (1, 8), (2, 9)]);
    }

    #[test]
    fn literal_tex_braces_survive() {
        // `\{` in a math snippet is TeX's brace, not a field delimiter.
        let snippet = Snippet::parse(&snippet_template("\\left\\{$0\\right\\}"));
        assert_eq!(snippet.lines, vec!["\\left\\{\\right\\}"]);
        assert_eq!(snippet.positions[0].from, 7);
    }

    #[test]
    fn inserts_and_moves_between_fields() {
        let state = EditorState::new("x ", Config::default()).with_selection(EditorSelection::single(2, 2));
        let snippet = Snippet::parse(&snippet_template("\\frac{$0}{$1}$2"));
        let (tr, active) = insert_snippet(&state, &snippet, 2, 2);
        let mut state = state;
        state.apply(tr);
        assert_eq!(state.text(), "x \\frac{}{}");
        assert_eq!(state.selection().main().head(), 8);
        // The inserting transaction's ranges are already in its new document
        // (`setActive` replaces the state without mapping).
        let active = active.unwrap();
        let (tr, active) = move_field(&state, &active, true).unwrap();
        state.apply(tr);
        assert_eq!(state.selection().main().head(), 10);
        let (tr, active) = move_field(&state, active.as_ref().unwrap(), true).unwrap();
        state.apply(tr);
        assert_eq!(state.selection().main().head(), 11);
        assert!(active.is_none());
    }

    #[test]
    fn multi_line_snippets_take_the_line_indent() {
        let state = EditorState::new("  - a", Config::default()).with_selection(EditorSelection::single(5, 5));
        let snippet = Snippet::parse(&snippet_template("\\begin{x}\n$0\n\\end{x}"));
        let (text, ranges) = snippet.instantiate(&state, 5);
        assert_eq!(text, "\\begin{x}\n  \n  \\end{x}");
        assert_eq!(ranges[0].from, 5 + 10 + 2);
    }
}
