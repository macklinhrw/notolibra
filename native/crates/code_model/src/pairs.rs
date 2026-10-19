//! Port of `src/code/editor/pairs.ts`: what typing a bracket or quote does
//! (close the pair, type over a closer, wrap the selection, or put a closer
//! at its opener's indentation), and Backspace inside an empty pair.
//!
//! Lengths are UTF-8 bytes. Where the TypeScript reads one UTF-16 unit
//! (`line.at(-1)`, `after[0]`), this reads the whole character there.

use crate::brackets::{closer_of, opener_of};
use crate::indent::closer_indent;
use crate::js;

/// Quote characters that pair up in a language. Plain text has none:
/// apostrophes are just apostrophes.
pub fn quotes_for(language: &str) -> &'static str {
    match language {
        "plaintext" => "",
        "rust" | "json" => "\"",
        "javascript" | "typescript" | "tsx" | "go" => "'\"`",
        _ => "'\"",
    }
}

/// The text around a typed character.
#[derive(Clone, Copy, Debug)]
pub struct TypingContext<'a> {
    pub language: &'a str,
    /// Text before the selection: the current line, and ideally a few lines
    /// more.
    pub before: &'a str,
    pub selected: &'a str,
    /// The rest of the selection's last line.
    pub after: &'a str,
}

/// What typing a character does: replace this range, put the cursor here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypedChange {
    /// Bytes before the selection that this replaces too.
    pub delete_before: usize,
    /// Bytes after it.
    pub delete_after: usize,
    pub text: String,
    /// From the start of the replaced range, in bytes.
    pub cursor: usize,
    /// When set, the selection runs from here to `cursor`.
    pub select: Option<usize>,
    /// Typing over a closer we already have: only the cursor moves.
    pub skip: bool,
}

impl TypedChange {
    fn insert(text: String, cursor: usize) -> TypedChange {
        TypedChange { text, cursor, ..TypedChange::default() }
    }

    fn skip() -> TypedChange {
        TypedChange { cursor: 1, skip: true, ..TypedChange::default() }
    }
}

/// The text after the last `"\n"`.
fn last_line(text: &str) -> &str {
    &text[text.rfind('\n').map_or(0, |at| at + 1)..]
}

/// A bracket or quote may be closed automatically before these
/// (`/^[\s)\]},;:.>]/`).
fn closable_before(c: char) -> bool {
    js::is_space(c) || matches!(c, ')' | ']' | '}' | ',' | ';' | ':' | '.' | '>')
}

/// Quotes of one kind in a line that aren't escaped.
pub fn quote_count(line: &str, quote: char) -> usize {
    let mut count = 0;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            chars.next();
        } else if c == quote {
            count += 1;
        }
    }
    count
}

/// Brackets of one kind opened and not yet closed in `text` (counting
/// everything, strings too).
fn open_count(text: &str, open: char) -> usize {
    let close = closer_of(open);
    let mut depth = 0usize;
    for c in text.chars() {
        if c == open {
            depth += 1;
        } else if Some(c) == close && depth > 0 {
            depth -= 1;
        }
    }
    depth
}

/// `/(^|[^\w])[rRbBuUfF]{1,2}$/`: the line ends in a Python string prefix.
fn ends_in_string_prefix(line: &str) -> bool {
    let run = line.bytes().rev().take_while(|b| b"rRbBuUfF".contains(b)).count();
    (1..=2).contains(&run) && !js::last_char(&line[..line.len() - run]).is_some_and(js::is_word)
}

/// Typing one character: close a pair, type over a closer, wrap the
/// selection, or put a closing bracket at its opener's indentation. `None`
/// means "just insert it".
pub fn typed_change(ctx: &TypingContext<'_>, c: char) -> Option<TypedChange> {
    let is_quote = quotes_for(ctx.language).contains(c);
    let close = closer_of(c);
    let opener = opener_of(c);
    if !is_quote && close.is_none() && opener.is_none() {
        return None;
    }

    if !ctx.selected.is_empty() {
        if !is_quote && close.is_none() {
            return None;
        }
        let text = format!("{c}{}{}", ctx.selected, close.unwrap_or(c));
        let width = c.len_utf8();
        return Some(TypedChange { select: Some(width), ..TypedChange::insert(text, width + ctx.selected.len()) });
    }

    let line = last_line(ctx.before);
    let prev = js::last_char(line);
    let next = js::first_char(ctx.after);

    if let Some(open) = opener {
        // The last 3000 bytes before the cursor (the TypeScript takes 3000 UTF-16 units).
        let recent = &ctx.before[js::ceil_boundary(ctx.before, ctx.before.len().saturating_sub(3000))..];
        if next == Some(c) && open_count(recent, open) > 0 {
            return Some(TypedChange::skip());
        }
        let indent = closer_indent(ctx.before, c, ctx.language)?;
        let cursor = indent.len() + c.len_utf8();
        return Some(TypedChange { delete_before: line.len(), ..TypedChange::insert(format!("{indent}{c}"), cursor) });
    }

    if let Some(close) = close {
        return (next.is_none() || next.is_some_and(closable_before))
            .then(|| TypedChange::insert(format!("{c}{close}"), c.len_utf8()));
    }

    // A quote.
    let inside = quote_count(line, c) % 2 == 1;
    if next == Some(c) && inside {
        return Some(TypedChange::skip());
    }
    if inside {
        return None;
    }
    // Python's triple quotes: the third quote opens a docstring.
    let doubled: String = [c, c].iter().collect();
    if ctx.language == "python" && line.ends_with(&doubled) && line.chars().rev().nth(2) != Some(c) && next != Some(c) {
        return Some(TypedChange::insert(doubled.repeat(2), 1));
    }
    if prev == Some(c) || next.is_some_and(|next| !closable_before(next)) {
        return None;
    }
    // After a letter it's an apostrophe (don't), except Python's string prefixes (f"...").
    if prev.is_some_and(js::is_word) && !(ctx.language == "python" && ends_in_string_prefix(line)) {
        return None;
    }
    Some(TypedChange::insert(doubled, 1))
}

/// Is the cursor inside an empty pair, so Backspace takes both?
pub fn inside_empty_pair(language: &str, before: &str, after: &str) -> bool {
    let (Some(open), Some(next)) = (js::last_char(before), js::first_char(after)) else {
        return false;
    };
    if closer_of(open) == Some(next) {
        return true;
    }
    open == next && quotes_for(language).contains(open)
}
