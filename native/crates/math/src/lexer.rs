//! `Lexer.ts`, `Token.ts` and `SourceLocation.ts`.

use crate::error::{ParseError, Result};
use std::sync::atomic::{AtomicU32, Ordering};

/// `SourceLocation`: a byte range in one lexer's input. KaTeX compares lexers
/// by identity when merging ranges, so each lexer has an id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loc {
    pub lexer: u32,
    pub start: usize,
    pub end: usize,
}

impl Loc {
    /// `SourceLocation.range`.
    pub fn range(first: Option<Loc>, second: Option<Loc>) -> Option<Loc> {
        match (first, second) {
            (Some(a), Some(b)) if a.lexer == b.lexer => Some(Loc { lexer: a.lexer, start: a.start, end: b.end }),
            _ => None,
        }
    }
}

/// `Token`.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub text: String,
    pub loc: Option<Loc>,
    pub noexpand: bool,
    pub treat_as_relax: bool,
}

impl Token {
    pub fn new(text: impl Into<String>, loc: Option<Loc>) -> Self {
        Token { text: text.into(), loc, noexpand: false, treat_as_relax: false }
    }

    /// `range`: a token spanning `self` to `end`.
    pub fn range(&self, end: &Token, text: String) -> Token {
        Token::new(text, Loc::range(self.loc, end.loc))
    }
}

static NEXT_LEXER: AtomicU32 = AtomicU32::new(1);

/// `Lexer`: tokenizes from `pos`, following `tokenRegex`.
pub struct Lexer {
    pub input: std::rc::Rc<str>,
    pub id: u32,
    pos: usize,
    /// Category codes: only comment (14), active (13) and other (12) matter.
    catcodes: Vec<(char, u8)>,
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\r' | '\n' | '\t')
}

/// The single code points `tokenRegex` accepts: `[!-\[\]-\u2027\u202A-\uD7FF\uF900-\uFFFF]` or astral.
fn is_token_char(c: char) -> bool {
    let c = c as u32;
    (0x21..=0x5B).contains(&c)
        || (0x5D..=0x2027).contains(&c)
        || (0x202A..=0xD7FF).contains(&c)
        || (0xF900..=0xFFFF).contains(&c)
        || c >= 0x10000
}

/// JS `.`: anything but line terminators.
fn is_dot(c: char) -> bool {
    !matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

impl Lexer {
    pub fn new(input: &str) -> Self {
        Lexer { input: input.into(), id: NEXT_LEXER.fetch_add(1, Ordering::Relaxed), pos: 0, catcodes: vec![('%', 14), ('~', 13)] }
    }

    pub fn set_catcode(&mut self, c: char, code: u8) {
        if let Some(entry) = self.catcodes.iter_mut().find(|(k, _)| *k == c) {
            entry.1 = code;
        } else {
            self.catcodes.push((c, code));
        }
    }

    pub fn catcode(&self, text: &str) -> Option<u8> {
        let mut chars = text.chars();
        let c = chars.next()?;
        if chars.next().is_some() {
            return None;
        }
        self.catcodes.iter().find(|(k, _)| *k == c).map(|(_, v)| *v)
    }

    fn loc(&self, start: usize, end: usize) -> Option<Loc> {
        Some(Loc { lexer: self.id, start, end })
    }

    /// Matches `tokenRegex` at `pos`: the token text and the end offset.
    fn match_token(&self, pos: usize) -> Option<(String, usize)> {
        let s = &self.input[pos..];
        let mut chars = s.char_indices();
        let (_, first) = chars.next()?;
        // (whitespace)+
        if is_space(first) {
            let end = s.find(|c: char| !is_space(c)).unwrap_or(s.len());
            return Some((" ".into(), pos + end));
        }
        if first == '\\' {
            let rest = &s[1..];
            // \\(\n|[ \r\t]+\n?)[ \r\t]*
            let mut i = 0;
            let bytes = rest.as_bytes();
            if bytes.first() == Some(&b'\n') {
                i = 1;
            } else if matches!(bytes.first(), Some(b' ' | b'\r' | b'\t')) {
                while matches!(bytes.get(i), Some(b' ' | b'\r' | b'\t')) {
                    i += 1;
                }
                if bytes.get(i) == Some(&b'\n') {
                    i += 1;
                }
            }
            if i > 0 {
                while matches!(bytes.get(i), Some(b' ' | b'\r' | b'\t')) {
                    i += 1;
                }
                return Some(("\\ ".into(), pos + 1 + i));
            }
            // \verb*<d>…<d> and \verb<d>…<d>
            if let Some(after) = rest.strip_prefix("verb") {
                let (star, body) = match after.strip_prefix('*') {
                    Some(b) => (true, b),
                    None => (false, after),
                };
                if let Some(delim) = body.chars().next()
                    && (star || !(delim == '*' || delim.is_ascii_alphabetic()))
                {
                    let inner = &body[delim.len_utf8()..];
                    let mut end = None;
                    for (j, c) in inner.char_indices() {
                        if c == delim {
                            end = Some(j);
                            break;
                        }
                        if !is_dot(c) {
                            break;
                        }
                    }
                    if let Some(j) = end {
                        let total = 1 + 4 + star as usize + delim.len_utf8() + j + delim.len_utf8();
                        return Some((s[..total].to_owned(), pos + total));
                    }
                }
            }
            // (\\[a-zA-Z@]+)[ \r\n\t]*
            let word = rest.find(|c: char| !(c.is_ascii_alphabetic() || c == '@')).unwrap_or(rest.len());
            if word > 0 {
                let name = &s[..1 + word];
                let spaces = rest[word..].find(|c: char| !is_space(c)).unwrap_or(rest.len() - word);
                return Some((name.to_owned(), pos + 1 + word + spaces));
            }
            // \\[^\uD800-\uDFFF]: a backslash and any BMP character.
            let c = rest.chars().next()?;
            if (c as u32) < 0x10000 {
                return Some((s[..1 + c.len_utf8()].to_owned(), pos + 1 + c.len_utf8()));
            }
            return None;
        }
        if !is_token_char(first) {
            return None;
        }
        // The code point plus any combining diacritical marks.
        let mut end = first.len_utf8();
        for (j, c) in s[end..].char_indices() {
            if crate::unicode::is_combining(c) {
                end = first.len_utf8() + j + c.len_utf8();
            } else {
                break;
            }
        }
        Some((s[..end].to_owned(), pos + end))
    }

    /// `lex`.
    pub fn lex(&mut self) -> Result<Token> {
        loop {
            let pos = self.pos;
            if pos == self.input.len() {
                return Ok(Token::new("EOF", self.loc(pos, pos)));
            }
            let Some((text, end)) = self.match_token(pos) else {
                let c = self.input[pos..].chars().next().unwrap();
                return Err(ParseError::at(format!("Unexpected character: '{c}'"), self.loc(pos, pos + c.len_utf8())));
            };
            self.pos = end;
            if self.catcode(&text) == Some(14) {
                // A comment runs to the end of the line.
                match self.input[self.pos..].find('\n') {
                    Some(nl) => self.pos += nl + 1,
                    None => self.pos = self.input.len(),
                }
                continue;
            }
            return Ok(Token::new(text, self.loc(pos, end)));
        }
    }
}
