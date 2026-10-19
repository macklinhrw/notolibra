//! Port of `src/code/editor/indent.ts` (what Enter, Tab and Backspace do with
//! indentation) and of `detectIndent` from `electron/code/documents.ts`.
//!
//! Offsets and lengths are UTF-8 bytes. Indentation is spaces and tabs, so
//! those lengths equal the TypeScript's.

use fancy_regex::Regex;

use crate::brackets::{closer_of, lex_brackets};
use crate::js;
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
