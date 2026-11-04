//! Port of `src/code/editor/brackets.ts`: pairing up brackets while skipping
//! strings and comments the way each language writes them.
//!
//! Offsets are UTF-8 bytes. Every token the scan looks for is ASCII, so it
//! runs over bytes; where the TypeScript reads one UTF-16 unit inside a Rust
//! character literal (`'é'`), this reads the whole character, which only
//! differs for characters outside the Basic Multilingual Plane.

use crate::js;

/// A bracket opened and not closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Unclosed {
    pub offset: usize,
    pub char: char,
}

/// What [`lex_brackets`] finds: matched `(open, close)` offsets, in the
/// order they close, and the openers still waiting, innermost last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Brackets {
    pub pairs: Vec<(usize, usize)>,
    pub unclosed: Vec<Unclosed>,
}

struct Syntax {
    line: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    quotes: &'static [u8],
    /// Strings that may span lines.
    multiline: &'static [u8],
    triple: bool,
    /// `'` is a character literal or a lifetime, not a string.
    rust: bool,
}

const fn c_like(quotes: &'static [u8], multiline: &'static [u8]) -> Syntax {
    Syntax { line: &["//"], block: Some(("/*", "*/")), quotes, multiline, triple: false, rust: false }
}

fn syntax(language: &str) -> Syntax {
    match language {
        "python" => Syntax { line: &["#"], block: None, quotes: b"'\"", multiline: b"", triple: true, rust: false },
        "bash" => Syntax { line: &["#"], block: None, quotes: b"'\"", multiline: b"", triple: false, rust: false },
        "javascript" | "typescript" | "tsx" | "go" => c_like(b"'\"`", b"`"),
        "java" | "c" | "cpp" => c_like(b"'\"", b""),
        "rust" => Syntax { rust: true, ..c_like(b"\"", b"\"") },
        "json" => Syntax { line: &[], block: None, quotes: b"\"", multiline: b"", triple: false, rust: false },
        "css" => Syntax { line: &[], block: Some(("/*", "*/")), quotes: b"'\"", multiline: b"", triple: false, rust: false },
        "html" => Syntax { line: &[], block: None, quotes: b"'\"", multiline: b"", triple: false, rust: false },
        _ => Syntax { line: &[], block: None, quotes: b"", multiline: b"", triple: false, rust: false },
    }
}

/// The closer of `(`, `[` or `{`.
pub fn closer_of(c: char) -> Option<char> {
    match c {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        _ => None,
    }
}

/// The opener of `)`, `]` or `}`.
pub fn opener_of(c: char) -> Option<char> {
    match c {
        ')' => Some('('),
        ']' => Some('['),
        '}' => Some('{'),
        _ => None,
    }
}

/// `text.indexOf(needle, from)` over bytes.
fn find(bytes: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from > bytes.len() {
        return None;
    }
    bytes[from..].windows(needle.len()).position(|window| window == needle).map(|at| from + at)
}

/// Pair up the brackets in `text`, skipping strings and comments the way the
/// language writes them. A text scan, not a parse: good enough to colour a
/// match and find an enclosing call, and it never fails on half-typed code.
pub fn lex_brackets(text: &str, language: &str) -> Brackets {
    let syntax = syntax(language);
    let b = text.as_bytes();
    let n = b.len();
    let mut pairs = Vec::new();
    let mut stack: Vec<Unclosed> = Vec::new();
    let mut i = 0;
    while i < n {
        let c = b[i];
        if syntax.line.iter().any(|token| b[i..].starts_with(token.as_bytes())) {
            i = find(b, b"\n", i).unwrap_or(n);
        } else if let Some((open, close)) = syntax.block.filter(|(open, _)| b[i..].starts_with(open.as_bytes())) {
            i = find(b, close.as_bytes(), i + open.len()).map_or(n, |end| end + close.len());
        } else if syntax.rust && c == b'\'' {
            // 'a' and '\n' are literals; 'a (a lifetime) is not.
            if b.get(i + 1) == Some(&b'\\') {
                i = match find(b, b"'", i + 3) {
                    Some(end) if end - i <= 10 => end + 1,
                    _ => i + 1,
                };
            } else {
                let width = text[i + 1..].chars().next().map_or(1, char::len_utf8);
                i = if b.get(i + 1 + width) == Some(&b'\'') { i + 2 + width } else { i + 1 };
            }
        } else if syntax.quotes.contains(&c) {
            if syntax.triple && b[i..].starts_with(&[c, c, c]) {
                i = find(b, &[c, c, c], i + 3).map_or(n, |end| end + 3);
                continue;
            }
            i += 1;
            let multi = syntax.multiline.contains(&c);
            while i < n && b[i] != c && (multi || b[i] != b'\n') {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            if b.get(i) == Some(&c) {
                i += 1;
            }
        } else if closer_of(c as char).is_some() {
            stack.push(Unclosed { offset: i, char: c as char });
            i += 1;
        } else if let Some(open) = opener_of(c as char) {
            if let Some(top) = stack.pop_if(|top| top.char == open) {
                pairs.push((top.offset, i));
            }
            i += 1;
        } else {
            i += 1;
        }
    }
    Brackets { pairs, unclosed: stack }
}

/// The bracket next to the cursor (before it, else after it) and its
/// partner, as `(open, close)` offsets.
pub fn match_bracket(text: &str, cursor: usize, language: &str) -> Option<(usize, usize)> {
    let Brackets { pairs, .. } = lex_brackets(text, language);
    for at in [cursor.checked_sub(1), Some(cursor)].into_iter().flatten() {
        if let Some(&(open, close)) = pairs.iter().find(|(open, close)| *open == at || *close == at) {
            return Some((open.min(close), open.max(close)));
        }
    }
    None
}

/// The innermost `(` still open at `cursor` that follows a name: the call
/// being typed. Looks back at most 40 bytes for the name, where the
/// TypeScript looks back 40 UTF-16 units.
pub fn open_call(text: &str, cursor: usize, language: &str) -> Option<usize> {
    let cursor = js::floor_boundary(text, cursor);
    let Brackets { unclosed, .. } = lex_brackets(&text[..cursor], language);
    unclosed.iter().rev().find_map(|&Unclosed { offset, char }| {
        if char != '(' {
            return None;
        }
        // /[\w$\])>]\s*$/ on the 40 characters before the bracket.
        let window = &text[js::ceil_boundary(text, offset.saturating_sub(40))..offset];
        let named = js::last_char(js::trim_end(window)).is_some_and(|c| js::is_word(c) || matches!(c, '$' | ']' | ')' | '>'));
        named.then_some(offset)
    })
}

/// The innermost of `pairs` opened before the cursor and closed at or after
/// it. Pairs nest, so the shortest such pair is the innermost.
fn innermost(pairs: &[(usize, usize)], cursor: usize) -> Option<(usize, usize)> {
    pairs
        .iter()
        .copied()
        .filter(|&(open, close)| open < cursor && cursor <= close)
        .min_by_key(|&(open, close)| close - open)
}

/// The innermost bracket pair the cursor is inside, as `(open, close)`
/// offsets: the cursor is after the opener and at or before the closer.
pub fn enclosing_pair(text: &str, cursor: usize, language: &str) -> Option<(usize, usize)> {
    innermost(&lex_brackets(text, language).pairs, cursor)
}

/// Where Go to Bracket (VS Code's ⇧⌘\) puts the cursor: next to a bracket
/// (before it, else after it, as [`match_bracket`] looks), just before its
/// partner; elsewhere, just before the closer of the pair it's in. Pressed
/// again, it goes back to the opener.
pub fn jump_to_bracket(text: &str, cursor: usize, language: &str) -> Option<usize> {
    let pairs = lex_brackets(text, language).pairs;
    for at in [cursor.checked_sub(1), Some(cursor)].into_iter().flatten() {
        for &(open, close) in &pairs {
            let target = if at == open {
                close
            } else if at == close {
                open
            } else {
                continue;
            };
            // `{|}`: the closer is already here, so go to the opener.
            if target != cursor {
                return Some(target);
            }
        }
    }
    innermost(&pairs, cursor).map(|(_, close)| close)
}
