//! Port of `src/code/editor/indent.ts` (what Enter, Tab and Backspace do with
//! indentation) and of `detectIndent` from `electron/code/documents.ts`.
//!
//! Offsets and lengths are UTF-8 bytes. Indentation is spaces and tabs, so
//! those lengths equal the TypeScript's.

use fancy_regex::Regex;

use crate::brackets::{closer_of, lex_brackets};
use crate::js;
use crate::movement::display_column;
use crate::plans::{
    Bias, Edit, IndentConfig, Plan, Selection, indent_unit, leading_whitespace, map_offset, selected_rows, tidy_edits,
};
use crate::text::Text;

/// What Enter needs to know about the line it splits.
#[derive(Clone, Copy, Debug)]
pub struct EnterContext<'a> {
    pub language: &'a str,
    /// The line's text before the cursor.
    pub before: &'a str,
    /// The line's text after the cursor.
    pub after: &'a str,
    pub indent: IndentConfig,
    /// A line ending like this opens a block (Python's `:`); see
    /// [`crate::CodeLanguage::indent_after_regex`].
    pub indent_after: Option<&'a Regex>,
}

/// What Enter inserts, and where the cursor goes in it (a byte offset into
/// `text`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnterText {
    pub text: String,
    pub cursor: usize,
}

/// Python statements after which the next line starts one level out.
const BLOCK_ENDERS: [&str; 5] = ["return", "pass", "break", "continue", "raise"];

/// `/^\s*(return|pass|break|continue|raise)\b/`.
fn ends_python_block(before: &str) -> bool {
    let rest = js::trim_start(before);
    BLOCK_ENDERS.iter().any(|word| {
        rest.strip_prefix(word).is_some_and(|tail| !js::first_char(tail).is_some_and(js::is_word))
    })
}

/// What Enter inserts.
pub fn enter_text(ctx: &EnterContext<'_>) -> EnterText {
    let unit = indent_unit(ctx.indent);
    let mut indent = leading_whitespace(ctx.before).to_string();
    let closer = js::last_char(js::trim_end(ctx.before)).and_then(closer_of);
    let mut deeper = closer.is_some();
    if !deeper && ctx.indent_after.is_some_and(|regex| regex.is_match(ctx.before).unwrap_or(false)) {
        deeper = lex_brackets(ctx.before, ctx.language).unclosed.is_empty();
    }
    // After a statement that ends a Python block, the next line starts one level out.
    if !deeper
        && ctx.language == "python"
        && js::trim(ctx.after).is_empty()
        && ends_python_block(ctx.before)
        && lex_brackets(ctx.before, ctx.language).unclosed.is_empty()
        && indent.ends_with(&unit)
    {
        indent.truncate(indent.len() - unit.len());
    }
    // Between a bracket pair, the closer drops to its own line.
    if closer.is_some_and(|closer| ctx.after.starts_with(closer)) {
        let text = format!("\n{indent}{unit}\n{indent}");
        return EnterText { cursor: 1 + indent.len() + unit.len(), text };
    }
    let text = format!("\n{indent}{}", if deeper { unit.as_str() } else { "" });
    EnterText { cursor: text.len(), text }
}

/// The indentation a closing bracket typed on a blank line should take: its
/// opener's line's. `None` when it's already there or the closer doesn't
/// close the innermost bracket.
pub fn closer_indent(before: &str, closer: char, language: &str) -> Option<String> {
    let line_start = before.rfind('\n').map_or(0, |at| at + 1);
    let line_before = &before[line_start..];
    if line_before.is_empty() || js::has_non_space(line_before) {
        return None;
    }
    let brackets = lex_brackets(&before[..line_start], language);
    let open = brackets.unclosed.last()?;
    if closer_of(open.char) != Some(closer) {
        return None;
    }
    let opener_line = &before[before[..open.offset].rfind('\n').map_or(0, |at| at + 1)..open.offset];
    let indent = leading_whitespace(opener_line);
    (indent != line_before).then(|| indent.to_string())
}

/// How many bytes Backspace removes in leading spaces: back to the previous
/// indent stop.
pub fn backspace_indent(before: &str, indent: IndentConfig) -> usize {
    if indent.tabs || before.is_empty() || before.bytes().any(|b| b != b' ') {
        return 0;
    }
    (before.len() - 1) % indent.size.max(1) + 1
}

/// Tab with a cursor or a one-line selection: up to the next tab stop, or a
/// tab character.
pub fn tab_text(indent: IndentConfig, display_column: usize) -> String {
    if indent.tabs {
        return "\t".to_string();
    }
    let size = indent.size.max(1);
    " ".repeat(size - display_column % size)
}

/// Indent every selected line one level (blank lines stay blank).
pub fn indent_lines<T: Text + ?Sized>(text: &T, selections: &[Selection], indent: IndentConfig) -> Plan {
    let unit = indent_unit(indent);
    let edits: Vec<Edit> = selected_rows(text, selections)
        .into_iter()
        .filter(|&row| text.line_end(row) > text.line_start(row))
        .map(|row| Edit::insert(text.line_start(row), unit.clone()))
        .collect();
    let selections = selections.iter().map(|s| map_selection(&edits, s)).collect();
    Plan { edits, selections }
}

/// Take one level off every selected line: a tab, or up to `size` spaces.
pub fn outdent_lines<T: Text + ?Sized>(text: &T, selections: &[Selection], indent: IndentConfig) -> Plan {
    let edits: Vec<Edit> = selected_rows(text, selections)
        .into_iter()
        .filter_map(|row| {
            let line = text.line(row);
            let width = if line.starts_with('\t') {
                1
            } else {
                indent.size.min(line.bytes().take_while(|&b| b == b' ').count())
            };
            let start = text.line_start(row);
            (width > 0).then(|| Edit::new(start, start + width, ""))
        })
        .collect();
    let selections = selections.iter().map(|s| map_selection(&edits, s)).collect();
    Plan { edits, selections }
}

/// Rewrites every line's indentation from `from` to `to`: each whole level
/// (a tab, or `from.size` columns of spaces and tabs) becomes one `to`
/// level, and spaces left over stay. Lines already right are untouched.
pub fn convert_indentation<T: Text + ?Sized>(text: &T, selections: &[Selection], from: IndentConfig, to: IndentConfig) -> Plan {
    let step = from.size.max(1);
    let unit = indent_unit(to);
    let edits: Vec<Edit> = (0..text.line_count())
        .filter_map(|row| {
            let line = text.line(row);
            let leading = leading_whitespace(&line);
            if leading.is_empty() || leading.len() == line.len() {
                return None;
            }
            let columns = leading.chars().fold(0, |column, ch| if ch == '\t' { column + step - column % step } else { column + 1 });
            let wanted = unit.repeat(columns / step) + &" ".repeat(columns % step);
            let start = text.line_start(row);
            (wanted != leading).then(|| Edit::new(start, start + leading.len(), wanted))
        })
        .collect();
    let selections = selections.iter().map(|s| map_selection(&edits, s)).collect();
    Plan { edits, selections }
}

/// A selection after edits: its start stays before inserted text, its end
/// goes after. The goal column is dropped.
pub fn map_selection(edits: &[Edit], s: &Selection) -> Selection {
    let sorted = tidy_edits(edits);
    let forward = s.tail <= s.head;
    let a = map_offset(&sorted, s.tail, if forward { Bias::Before } else { Bias::After });
    let b = map_offset(&sorted, s.head, if forward { Bias::After } else { Bias::Before });
    if s.tail == s.head { Selection::cursor(a) } else { Selection::new(a, b) }
}

/// The indentation a file uses, judged from its first 5000 lines: tabs when
/// more lines start with a tab than with spaces, else the most common step
/// between space-indented lines (2 to 8). `fallback` when nothing is
/// indented (`detectIndent`).
pub fn detect_indent<T: Text + ?Sized>(text: &T, fallback: IndentConfig) -> IndentConfig {
    let mut tabs = 0;
    let mut spaces = 0;
    // Steps and their counts, in first-seen order (a JavaScript Map).
    let mut steps: Vec<(usize, usize)> = Vec::new();
    let mut previous = 0usize;
    for row in 0..text.line_count().min(5000) {
        let line = text.line(row);
        if js::trim(&line).is_empty() {
            continue;
        }
        let indent = leading_whitespace(&line);
        let tabbed = indent.starts_with('\t');
        if tabbed {
            tabs += 1;
        } else if !indent.is_empty() {
            spaces += 1;
        }
        let width = if tabbed { previous } else { indent.len() };
        let step = width.abs_diff(previous);
        if !tabbed && step > 1 && step <= 8 {
            match steps.iter_mut().find(|(known, _)| *known == step) {
                Some((_, count)) => *count += 1,
                None => steps.push((step, 1)),
            }
        }
        if !tabbed {
            previous = width;
        }
    }
    if tabs == 0 && spaces == 0 {
        return fallback;
    }
    if tabs > spaces {
        return IndentConfig { tabs: true, size: fallback.size };
    }
    // The most common step; the first seen wins a tie (a stable sort).
    let mut best: Option<(usize, usize)> = None;
    for &(step, count) in &steps {
        if best.is_none_or(|(_, top)| count > top) {
            best = Some((step, count));
        }
    }
    IndentConfig { tabs: false, size: best.map_or(fallback.size, |(step, _)| step) }
}

/// The display width of indentation.
fn indent_width(whitespace: &str, tab_size: usize) -> usize {
    display_column(whitespace, whitespace.len(), tab_size)
}

/// `width` columns of indentation in the file's style: tabs then spaces, or
/// spaces.
fn indentation(width: usize, indent: IndentConfig, tab_size: usize) -> String {
    if indent.tabs {
        let tab_size = tab_size.max(1);
        format!("{}{}", "\t".repeat(width / tab_size), " ".repeat(width % tab_size))
    } else {
        " ".repeat(width)
    }
}

/// Pasted lines re-indented to sit at the cursor (as Zed pastes), when the
/// paste has several lines and `before` (the line's text before the cursor)
/// is only indentation. Otherwise the text is unchanged.
///
/// The first line goes at the cursor, its own indentation dropped. The rest
/// keep their indentation relative to the first line's: when the first line
/// was copied with its indentation, that width; otherwise the shallowest
/// following line's, or one level less than the next line's when the first
/// line ends with `{`, `[`, `(` or `:` and that is shallower. Blank lines
/// become empty. Widths are display columns with `tab_size`; indentation is
/// written in the file's style.
pub fn reindent_paste(pasted: &str, before: &str, indent: IndentConfig, tab_size: usize) -> String {
    if !pasted.contains('\n') || leading_whitespace(before).len() != before.len() {
        return pasted.to_string();
    }
    let width = |line: &str| indent_width(leading_whitespace(line), tab_size);
    let blank = |line: &str| !js::has_non_space(line);
    let mut lines = pasted.split('\n');
    let first = lines.next().unwrap_or_default();
    let rest: Vec<&str> = lines.collect();
    let (head, baseline) = if blank(first) {
        ("", rest.iter().filter(|l| !blank(l)).map(|l| width(l)).min().unwrap_or(0))
    } else if first.starts_with([' ', '\t']) {
        (&first[leading_whitespace(first).len()..], width(first))
    } else {
        let shallowest = rest.iter().filter(|l| !blank(l)).map(|l| width(l)).min().unwrap_or(0);
        let next = rest.iter().find(|l| !blank(l)).map(|l| width(l));
        let level = if indent.tabs { tab_size.max(1) } else { indent.size };
        let opens = js::last_char(js::trim_end(first)).is_some_and(|c| matches!(c, '{' | '[' | '(' | ':'));
        let baseline = match next {
            Some(next) if opens && next >= level => shallowest.min(next - level),
            _ => shallowest,
        };
        (first, baseline)
    };
    let target = indent_width(before, tab_size);
    let mut out = String::with_capacity(pasted.len());
    out.push_str(head);
    for line in rest {
        out.push('\n');
        if blank(line) {
            continue;
        }
        let new_width = (target + width(line)).saturating_sub(baseline);
        out.push_str(&indentation(new_width, indent, tab_size));
        out.push_str(&line[leading_whitespace(line).len()..]);
    }
    out
}

/// The Python clause a line holds, if it's one that lines up with an
/// earlier block's opener: `else:`, `elif …:`, `except…:` or `finally:`.
fn python_clause(line: &str) -> Option<&'static str> {
    let trimmed = js::trim(line);
    if !trimmed.ends_with(':') {
        return None;
    }
    let word = trimmed.split(|c: char| !js::is_word(c)).next().unwrap_or_default();
    let tail = js::trim(&trimmed[word.len()..]);
    match word {
        "else" if tail == ":" => Some("else"),
        "finally" if tail == ":" => Some("finally"),
        "elif" if !tail.is_empty() => Some("elif"),
        "except" => Some("except"),
        _ => None,
    }
}

/// Whether a statement opens a block a clause can follow.
fn python_opens(statement: &str, clause: &str) -> bool {
    let statement = statement.strip_prefix("async ").map_or(statement, js::trim_start);
    let word = statement.split(|c: char| !js::is_word(c)).next().unwrap_or_default();
    match clause {
        "else" => matches!(word, "if" | "elif" | "for" | "while" | "try" | "except"),
        "elif" => matches!(word, "if" | "elif"),
        "except" => matches!(word, "try" | "except"),
        "finally" => matches!(word, "try" | "except" | "else"),
        _ => false,
    }
}

/// After `:` is typed on a Python `else:`, `elif …:`, `except…:` or
/// `finally:` line, the edit that lines it up with the block it continues:
/// the nearest earlier opener it can follow (`if`, `for`, `try` and so on)
/// that isn't deeper than the line and isn't closed off by a shallower
/// line in between. `None` when the line is already there, or no opener
/// fits.
pub fn python_dedent<T: Text + ?Sized>(text: &T, row: usize, indent: IndentConfig) -> Option<Edit> {
    let line = text.line(row);
    let clause = python_clause(&line)?;
    let tab_size = indent.size.max(1);
    let current = leading_whitespace(&line);
    // Openers deeper than this belong to blocks already closed.
    let mut limit = indent_width(current, tab_size);
    for r in (0..row).rev() {
        let other = text.line(r);
        if !js::has_non_space(&other) {
            continue;
        }
        let whitespace = leading_whitespace(&other);
        let width = indent_width(whitespace, tab_size);
        if width > limit {
            continue;
        }
        if python_opens(&other[whitespace.len()..], clause) {
            if whitespace == current {
                return None;
            }
            let start = text.line_start(row);
            return Some(Edit::new(start, start + current.len(), whitespace));
        }
        limit = width.checked_sub(1)?;
    }
    None
}

/// Vim's `=` (docs/native-editor.md → Vim engine): rows `first..=last`
/// (0-based) indented by the brackets around them, as Vim's `cindent` does
/// for brace languages. A line inside an open `(` `[` `{` takes its opener
/// line's indentation and one unit more, a line starting with the closer
/// its opener line's; a line outside every bracket starts at the margin.
/// In Python (no braces for blocks) a line outside brackets goes one unit
/// in after a line ending in `:`, else keeps its indentation up to the
/// line above's (a dedent stays). Blank lines lose their spaces. Other
/// languages (Markdown, HTML, shell, plain text) are left as they are,
/// apart from blank lines: their structure isn't in brackets.
pub fn reindent_rows(text: &str, first: usize, last: usize, language: &str, indent_after: Option<&Regex>, indent: IndentConfig) -> Vec<Edit> {
    let braces = matches!(language, "javascript" | "typescript" | "tsx" | "go" | "java" | "c" | "cpp" | "rust" | "json" | "css");
    let python = language == "python";
    let unit = indent_unit(indent);
    let tab = indent.size.max(1);
    let mut starts = vec![0];
    starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
    let last = last.min(starts.len() - 1);
    if first > last {
        return Vec::new();
    }
    let line = |row: usize| {
        let start = starts[row];
        let end = starts.get(row + 1).map_or(text.len(), |next| next - 1);
        &text[start..end]
    };
    // Every bracket as it opens and closes, in order.
    let brackets = lex_brackets(text, language);
    let mut events: Vec<(usize, Option<usize>)> = Vec::new();
    for &(open, close) in &brackets.pairs {
        events.push((open, Some(open)));
        events.push((close, None));
    }
    events.extend(brackets.unclosed.iter().map(|u| (u.offset, Some(u.offset))));
    events.sort_by_key(|(at, open)| (*at, open.is_none()));
    let row_of = |offset: usize| starts.partition_point(|s| *s <= offset) - 1;
    let mut open: Vec<usize> = Vec::new();
    let mut next = 0;
    let mut new_indent: std::collections::HashMap<usize, String> = std::collections::HashMap::new();
    let indent_of = |row: usize, new_indent: &std::collections::HashMap<usize, String>| new_indent.get(&row).cloned().unwrap_or_else(|| leading_whitespace(line(row)).to_owned());
    let mut edits = Vec::new();
    for row in 0..=last {
        let start = starts[row];
        while next < events.len() && events[next].0 < start {
            match events[next].1 {
                Some(offset) => open.push(offset),
                None => {
                    open.pop();
                }
            }
            next += 1;
        }
        if row < first {
            continue;
        }
        let current = line(row);
        let ws = leading_whitespace(current);
        let rest = &current[ws.len()..];
        let wanted = if rest.trim().is_empty() {
            String::new()
        } else if let Some(&opener) = open.last().filter(|_| braces || python) {
            let base = indent_of(row_of(opener), &new_indent);
            let opener_char = text[opener..].chars().next().unwrap_or('(');
            if rest.starts_with(closer_of(opener_char).unwrap_or(')')) { base } else { base + &unit }
        } else if braces {
            String::new()
        } else if python {
            match (0..row).rev().find(|r| !line(*r).trim().is_empty()) {
                None => String::new(),
                Some(prev) => {
                    let above = indent_of(prev, &new_indent);
                    let prev_text = line(prev);
                    if indent_after.is_some_and(|regex| regex.is_match(prev_text).unwrap_or(false)) {
                        above + &unit
                    } else if indent_width(ws, tab) <= indent_width(&above, tab) {
                        ws.to_owned()
                    } else {
                        above
                    }
                }
            }
        } else {
            ws.to_owned()
        };
        if wanted != ws {
            edits.push(Edit { start, end: start + ws.len(), text: wanted.clone() });
        }
        new_indent.insert(row, wanted);
    }
    edits
}
