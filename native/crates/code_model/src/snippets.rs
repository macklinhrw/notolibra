//! Port of `src/code/editor/snippets.ts`: expanding LSP snippet syntax to
//! plain text and tabstops.
//!
//! Stop offsets are UTF-8 bytes into the expanded text.

use std::collections::{BTreeMap, HashMap};

/// A tabstop in expanded snippet text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SnippetStop {
    pub index: usize,
    pub start: usize,
    pub end: usize,
}

/// An expanded snippet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    /// The text to insert: defaults filled in.
    pub text: String,
    /// In visiting order; the last is where the cursor ends (`$0`, or the
    /// end of the text).
    pub stops: Vec<SnippetStop>,
}

/// How a snippet fits where it lands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnippetOptions {
    /// Added after every line break, so the snippet lines up with the line
    /// it lands on.
    pub indent: String,
    /// What a tab character in the snippet becomes.
    pub unit: String,
    pub variables: HashMap<String, String>,
}

impl Default for SnippetOptions {
    fn default() -> Self {
        SnippetOptions { indent: String::new(), unit: "\t".to_string(), variables: HashMap::new() }
    }
}

struct Expander<'a> {
    source: &'a str,
    options: &'a SnippetOptions,
    out: String,
    i: usize,
    ranges: BTreeMap<usize, (usize, usize)>,
}

impl Expander<'_> {
    fn byte(&self, at: usize) -> Option<u8> {
        self.source.as_bytes().get(at).copied()
    }

    fn char_at(&self, at: usize) -> Option<char> {
        self.source.get(at..).and_then(|rest| rest.chars().next())
    }

    fn emit(&mut self, c: char) {
        match c {
            '\n' => {
                self.out.push('\n');
                self.out.push_str(&self.options.indent);
            }
            '\t' => self.out.push_str(&self.options.unit),
            c => self.out.push(c),
        }
    }

    fn emit_str(&mut self, text: &str) {
        for c in text.chars() {
            self.emit(c);
        }
    }

    fn record(&mut self, index: usize, start: usize) {
        let end = self.out.len();
        match self.ranges.get(&index) {
            // The first occurrence with text is the one to visit.
            Some(&(known_start, known_end)) if !(known_start == known_end && end > start) => {}
            _ => {
                self.ranges.insert(index, (start, end));
            }
        }
    }

    /// `/^\d+/`.
    fn read_digits(&mut self) -> Option<usize> {
        let rest = &self.source[self.i..];
        let len = rest.bytes().take_while(u8::is_ascii_digit).count();
        if len == 0 {
            return None;
        }
        self.i += len;
        Some(rest[..len].parse().unwrap_or(usize::MAX))
    }

    /// `/^[A-Za-z_]\w*/`.
    fn read_name(&mut self) -> Option<&str> {
        let rest = &self.source[self.i..];
        let first = rest.bytes().next()?;
        if !(first.is_ascii_alphabetic() || first == b'_') {
            return None;
        }
        let len = 1 + rest[1..].bytes().take_while(|&b| b.is_ascii_alphanumeric() || b == b'_').count();
        self.i += len;
        Some(&self.source[self.i - len..self.i])
    }

    /// Plain text and nested snippets until one of `until` (not consumed) or
    /// the end.
    fn parse_text(&mut self, until: &[u8]) {
        while let Some(c) = self.char_at(self.i) {
            if c.is_ascii() && until.contains(&(c as u8)) {
                break;
            }
            if c == '\\' && self.byte(self.i + 1).is_some_and(|next| b"$}\\,|".contains(&next)) {
                let escaped = self.byte(self.i + 1).unwrap() as char;
                self.emit(escaped);
                self.i += 2;
            } else if c == '$' && self.parse_dollar() {
                continue;
            } else {
                self.emit(c);
                self.i += c.len_utf8();
            }
        }
    }

    /// At a `$`: returns false (consuming nothing) when it isn't snippet
    /// syntax.
    fn parse_dollar(&mut self) -> bool {
        let from = self.i;
        self.i += 1;
        if self.byte(self.i) == Some(b'{') {
            self.i += 1;
            let index = self.read_digits();
            let name = if index.is_none() { self.read_name().map(str::to_string) } else { None };
            if index.is_none() && name.is_none() {
                self.i = from;
                return false;
            }
            match self.byte(self.i) {
                Some(b'}') => {
                    self.i += 1;
                    if let Some(index) = index {
                        self.record(index, self.out.len());
                    } else if let Some(value) = name.and_then(|name| self.options.variables.get(&name)) {
                        self.emit_str(&value.clone());
                    }
                    true
                }
                Some(b':') => {
                    self.i += 1;
                    let start = self.out.len();
                    let value = name.as_ref().and_then(|name| self.options.variables.get(name)).cloned();
                    if let Some(value) = value {
                        // The variable has a value: read past the default without keeping it.
                        let kept = self.out.clone();
                        self.parse_text(b"}");
                        self.out = kept;
                        self.emit_str(&value);
                    } else {
                        self.parse_text(b"}");
                    }
                    if self.byte(self.i) == Some(b'}') {
                        self.i += 1;
                    }
                    if let Some(index) = index {
                        self.record(index, start);
                    }
                    true
                }
                Some(b'|') if index.is_some() => {
                    self.i += 1;
                    let mut choices = vec![String::new()];
                    while let Some(c) = self.char_at(self.i) {
                        if c == '|' && self.byte(self.i + 1) == Some(b'}') {
                            break;
                        }
                        if c == '\\' && self.i + 1 < self.source.len() {
                            self.i += 1;
                            let escaped = self.char_at(self.i).unwrap();
                            choices.last_mut().unwrap().push(escaped);
                            self.i += escaped.len_utf8();
                            continue;
                        }
                        if c == ',' {
                            choices.push(String::new());
                        } else {
                            choices.last_mut().unwrap().push(c);
                        }
                        self.i += c.len_utf8();
                    }
                    self.i = (self.i + 2).min(self.source.len());
                    let start = self.out.len();
                    let first = choices.swap_remove(0);
                    self.emit_str(&first);
                    self.record(index.unwrap(), start);
                    true
                }
                _ => {
                    // Transforms (`${1/re/fmt/}`) aren't supported: skip to the closing brace.
                    self.i = self.source[self.i..].find('}').map_or(self.source.len(), |at| self.i + at + 1);
                    true
                }
            }
        } else if let Some(index) = self.read_digits() {
            self.record(index, self.out.len());
            true
        } else if let Some(name) = self.read_name().map(str::to_string) {
            if let Some(value) = self.options.variables.get(&name) {
                self.emit_str(&value.clone());
            }
            true
        } else {
            self.i = from;
            false
        }
    }
}

/// Expand LSP snippet syntax to plain text and tabstops: `$1`,
/// `${1:default}` (nested too), `${1|a,b|}` (first choice), `$0`, `$NAME`
/// and `${NAME:default}` variables, and `\$` `\}` `\\` escapes. Mirrors of a
/// tabstop aren't linked.
pub fn expand_snippet(source: &str, options: &SnippetOptions) -> Snippet {
    let mut expander = Expander { source, options, out: String::new(), i: 0, ranges: BTreeMap::new() };
    expander.parse_text(b"");
    let Expander { out, ranges, .. } = expander;
    let (start, end) = ranges.get(&0).copied().unwrap_or((out.len(), out.len()));
    let mut stops: Vec<SnippetStop> = ranges
        .into_iter()
        .filter(|&(index, _)| index != 0)
        .map(|(index, (start, end))| SnippetStop { index, start, end })
        .collect();
    stops.push(SnippetStop { index: 0, start, end });
    Snippet { text: out, stops }
}
