//! The YAML reading `src/notes/frontmatter.ts` relies on:
//! `parseDocument(yaml, { uniqueKeys: true, strict: true })` from the
//! `yaml` package 2.9.1 (ISC, Eemeli Aro), ported function for function:
//! its lexer (`dist/parse/lexer.js`), CST parser (`dist/parse/parser.js`)
//! and composer (`dist/compose/*.js`) with the core schema
//! (`dist/schema/core`, plus the YAML 1.1 tags it knows).
//!
//! Only what the frontmatter needs is kept: the document's top node and,
//! below it, every node's kind, source range, anchor, tag, comments and
//! scalar values. Errors and warnings are counted, not described, since a
//! header with any becomes `invalid` with the TypeScript's own message.
//!
//! Differences, kept small on purpose:
//! - Positions are UTF-8 byte offsets (the library's are UTF-16), except
//!   for the 1024-character implicit-key limit, which is measured in UTF-16.
//! - `%` directives count as an error. A header can only hold them followed
//!   by a `--- ` line with content, which no note does.
//! - `!!binary` reads as Node's `Buffer` does (never an error).

// ---------------------------------------------------------------------------
// Lexer (`parse/lexer.js`).

const BOM: &str = "\u{FEFF}";
const DOCUMENT: &str = "\u{02}";
const FLOW_END: &str = "\u{18}";
const SCALAR: &str = "\u{1f}";

fn is_empty(ch: Option<u8>) -> bool {
    matches!(ch, None | Some(b' ' | b'\n' | b'\r' | b'\t'))
}

fn is_flow_indicator(ch: Option<u8>) -> bool {
    matches!(ch, Some(b',' | b'[' | b']' | b'{' | b'}'))
}

fn is_not_anchor_char(ch: Option<u8>) -> bool {
    matches!(ch, None | Some(b' ' | b',' | b'[' | b']' | b'{' | b'}' | b'\n' | b'\r' | b'\t'))
}

fn is_tag_char(ch: u8) -> bool {
    ch.is_ascii_alphanumeric() || b"-#;/?:@&=+$_.!~*'()".contains(&ch)
}

/// The states a parse step can end in (the others are entered directly,
/// as the library's tail calls do).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Stream,
    BlockStart,
    Doc,
    Flow,
}

struct Lexer<'a> {
    src: &'a str,
    b: &'a [u8],
    pos: usize,
    out: Vec<&'a str>,
    block_scalar_indent: isize,
    block_scalar_keep: bool,
    flow_key: bool,
    flow_level: usize,
    indent_next: usize,
    indent_value: usize,
}

/// `new Lexer().lex(source)`: the lexemes, as slices of `source` or the
/// control strings.
fn lex(src: &str) -> Vec<&str> {
    let mut lexer = Lexer {
        src,
        b: src.as_bytes(),
        pos: 0,
        out: Vec::new(),
        block_scalar_indent: -1,
        block_scalar_keep: false,
        flow_key: false,
        flow_level: 0,
        indent_next: 0,
        indent_value: 0,
    };
    let mut next = State::Stream;
    while lexer.pos < lexer.b.len() {
        next = lexer.parse_next(next);
    }
    lexer.out
}

impl<'a> Lexer<'a> {
    fn at(&self, i: isize) -> Option<u8> {
        if i < 0 { None } else { self.b.get(i as usize).copied() }
    }

    fn char_at(&self, n: usize) -> Option<u8> {
        self.b.get(self.pos + n).copied()
    }

    fn index_of(&self, ch: u8, from: usize) -> isize {
        if from >= self.b.len() {
            return -1;
        }
        self.b[from..].iter().position(|&c| c == ch).map_or(-1, |i| (from + i) as isize)
    }

    fn at_line_end(&self) -> bool {
        let mut i = self.pos;
        let mut ch = self.b.get(i).copied();
        while matches!(ch, Some(b' ' | b'\t')) {
            i += 1;
            ch = self.b.get(i).copied();
        }
        match ch {
            None | Some(b'#' | b'\n') => true,
            Some(b'\r') => self.b.get(i + 1) == Some(&b'\n'),
            _ => false,
        }
    }

    fn continue_scalar(&self, offset: isize) -> isize {
        let mut ch = self.at(offset);
        if self.indent_next > 0 {
            let mut indent: isize = 0;
            while ch == Some(b' ') {
                indent += 1;
                ch = self.at(indent + offset);
            }
            if ch == Some(b'\r') && self.at(indent + offset + 1) == Some(b'\n') {
                return offset + indent + 1;
            }
            return if ch == Some(b'\n') || indent as usize >= self.indent_next { offset + indent } else { -1 };
        }
        if matches!(ch, Some(b'-' | b'.')) {
            let o = offset as usize;
            let dt = &self.b[o.min(self.b.len())..(o + 3).min(self.b.len())];
            if (dt == b"---" || dt == b"...") && is_empty(self.at(offset + 3)) {
                return -1;
            }
        }
        offset
    }

    /// `getLine()`, as `substring` bounds (which swap when reversed).
    fn get_line(&self) -> (usize, usize) {
        let Some(i) = self.b[self.pos.min(self.b.len())..].iter().position(|&c| c == b'\n') else {
            return (self.pos, self.b.len());
        };
        let mut end = self.pos + i;
        if end > 0 && self.b[end - 1] == b'\r' {
            end -= 1;
        }
        (self.pos.min(end), self.pos.max(end))
    }

    fn parse_next(&mut self, next: State) -> State {
        match next {
            State::Stream => self.parse_stream(),
            State::BlockStart => self.parse_block_start(),
            State::Doc => self.parse_document(),
            State::Flow => self.parse_flow_collection(),
        }
    }

    fn parse_stream(&mut self) -> State {
        let (mut start, end) = self.get_line();
        if self.src[start..].starts_with(BOM) && start == self.pos {
            self.push_count(BOM.len());
            start += BOM.len();
        }
        let line = &self.b[start..end.max(start)];
        if line.first() == Some(&b'%') {
            let mut dir_end = line.len();
            let mut cs = line.iter().position(|&c| c == b'#');
            while let Some(i) = cs {
                if i > 0 && matches!(line[i - 1], b' ' | b'\t') {
                    dir_end = i - 1;
                    break;
                }
                cs = line[i + 1..].iter().position(|&c| c == b'#').map(|j| i + 1 + j);
            }
            while dir_end > 0 && matches!(line[dir_end - 1], b' ' | b'\t') {
                dir_end -= 1;
            }
            let n = self.push_count(dir_end) + self.push_spaces(true);
            self.push_count(line.len() - n);
            self.push_newline();
            return State::Stream;
        }
        if self.at_line_end() {
            let sp = self.push_spaces(true);
            self.push_count(line.len().saturating_sub(sp));
            self.push_newline();
            return State::Stream;
        }
        self.out.push(DOCUMENT);
        self.parse_line_start()
    }

    fn parse_line_start(&mut self) -> State {
        let ch = self.char_at(0);
        if matches!(ch, Some(b'-' | b'.')) {
            let s = &self.b[self.pos..(self.pos + 3).min(self.b.len())];
            if (s == b"---" || s == b"...") && is_empty(self.char_at(3)) {
                let doc_start = s == b"---";
                self.push_count(3);
                self.indent_value = 0;
                self.indent_next = 0;
                return if doc_start { State::Doc } else { State::Stream };
            }
        }
        self.indent_value = self.push_spaces(false);
        if self.indent_next > self.indent_value && !is_empty(self.char_at(1)) {
            self.indent_next = self.indent_value;
        }
        self.parse_block_start()
    }

    fn parse_block_start(&mut self) -> State {
        let (ch0, ch1) = (self.char_at(0), self.char_at(1));
        if matches!(ch0, Some(b'-' | b'?' | b':')) && is_empty(ch1) {
            let n = self.push_count(1) + self.push_spaces(true);
            self.indent_next = self.indent_value + 1;
            self.indent_value += n;
            return State::BlockStart;
        }
        State::Doc
    }

    fn parse_document(&mut self) -> State {
        self.push_spaces(true);
        let (start, end) = self.get_line();
        let line_len = end - start;
        let mut n = self.push_indicators();
        let ch = if n < line_len { Some(self.b[start + n]) } else { None };
        match ch {
            Some(b'#') | None => {
                if ch.is_some() {
                    self.push_count(line_len - n);
                }
                self.push_newline();
                self.parse_line_start()
            }
            Some(b'{' | b'[') => {
                self.push_count(1);
                self.flow_key = false;
                self.flow_level = 1;
                State::Flow
            }
            Some(b'}' | b']') => {
                self.push_count(1);
                State::Doc
            }
            Some(b'*') => {
                self.push_until(is_not_anchor_char);
                State::Doc
            }
            Some(b'"' | b'\'') => self.parse_quoted_scalar(),
            Some(b'|' | b'>') => {
                n += self.parse_block_scalar_header();
                n += self.push_spaces(true);
                self.push_count(line_len.saturating_sub(n));
                self.push_newline();
                self.parse_block_scalar()
            }
            _ => self.parse_plain_scalar(),
        }
    }

    fn parse_flow_collection(&mut self) -> State {
        let mut indent: isize = -1;
        loop {
            let nl = self.push_newline();
            let mut sp = 0;
            if nl > 0 {
                sp = self.push_spaces(false);
                self.indent_value = sp;
                indent = sp as isize;
            }
            sp += self.push_spaces(true);
            if nl + sp == 0 {
                break;
            }
        }
        let (start, end) = self.get_line();
        let line = &self.b[start..end];
        let first = line.first().copied();
        let indent_next = self.indent_next as isize;
        if (indent != -1 && indent < indent_next && first != Some(b'#'))
            || (indent == 0 && (line.starts_with(b"---") || line.starts_with(b"...")) && is_empty(line.get(3).copied()))
        {
            let at_flow_end_marker =
                indent == indent_next - 1 && self.flow_level == 1 && matches!(first, Some(b']' | b'}'));
            if !at_flow_end_marker {
                self.flow_level = 0;
                self.out.push(FLOW_END);
                return self.parse_line_start();
            }
        }
        let line_len = line.len();
        let mut n = 0;
        while n < line_len && self.b[start + n] == b',' {
            n += self.push_count(1);
            n += self.push_spaces(true);
            self.flow_key = false;
        }
        n += self.push_indicators();
        let ch = if n < line_len { Some(self.b[start + n]) } else { None };
        match ch {
            None => State::Flow,
            Some(b'#') => {
                self.push_count(line_len - n);
                State::Flow
            }
            Some(b'{' | b'[') => {
                self.push_count(1);
                self.flow_key = false;
                self.flow_level += 1;
                State::Flow
            }
            Some(b'}' | b']') => {
                self.push_count(1);
                self.flow_key = true;
                self.flow_level = self.flow_level.saturating_sub(1);
                if self.flow_level > 0 { State::Flow } else { State::Doc }
            }
            Some(b'*') => {
                self.push_until(is_not_anchor_char);
                State::Flow
            }
            Some(b'"' | b'\'') => {
                self.flow_key = true;
                self.parse_quoted_scalar()
            }
            Some(b':') => {
                let next = self.char_at(1);
                if self.flow_key || is_empty(next) || next == Some(b',') {
                    self.flow_key = false;
                    self.push_count(1);
                    self.push_spaces(true);
                    return State::Flow;
                }
                self.flow_key = false;
                self.parse_plain_scalar()
            }
            _ => {
                self.flow_key = false;
                self.parse_plain_scalar()
            }
        }
    }

    fn parse_quoted_scalar(&mut self) -> State {
        let quote = self.b[self.pos];
        let mut end = self.index_of(quote, self.pos + 1);
        if quote == b'\'' {
            while end != -1 && self.at(end + 1) == Some(b'\'') {
                end = self.index_of(b'\'', (end + 2) as usize);
            }
        } else {
            while end != -1 {
                let mut n = 0;
                while self.at(end - 1 - n) == Some(b'\\') {
                    n += 1;
                }
                if n % 2 == 0 {
                    break;
                }
                end = self.index_of(b'"', (end + 1) as usize);
            }
        }
        // Only newlines inside the quotes count.
        let qb = end.max(0) as usize;
        let find_nl = |from: isize| -> isize {
            if from < 0 || from as usize >= qb {
                return -1;
            }
            self.b[from as usize..qb].iter().position(|&c| c == b'\n').map_or(-1, |i| from + i as isize)
        };
        let mut nl = find_nl(self.pos as isize);
        if nl != -1 {
            while nl != -1 {
                let cs = self.continue_scalar(nl + 1);
                if cs == -1 {
                    break;
                }
                nl = find_nl(cs);
            }
            if nl != -1 {
                // An unexpected unindent: an error.
                end = nl - if self.at(nl - 1) == Some(b'\r') { 2 } else { 1 };
            }
        }
        if end == -1 {
            end = self.b.len() as isize;
        }
        self.push_to_index((end + 1) as usize, false);
        if self.flow_level > 0 { State::Flow } else { State::Doc }
    }

    fn parse_block_scalar_header(&mut self) -> usize {
        self.block_scalar_indent = -1;
        self.block_scalar_keep = false;
        let mut i = self.pos;
        loop {
            i += 1;
            match self.b.get(i).copied() {
                Some(b'+') => self.block_scalar_keep = true,
                Some(ch @ b'1'..=b'9') => self.block_scalar_indent = (ch - b'0') as isize - 1,
                Some(b'-') => {}
                _ => break,
            }
        }
        self.push_until(|ch| is_empty(ch) || ch == Some(b'#'))
    }

    fn parse_block_scalar(&mut self) -> State {
        let mut nl: isize = self.pos as isize - 1;
        let mut indent: isize = 0;
        let mut i = self.pos;
        while let Some(ch) = self.b.get(i).copied() {
            match ch {
                b' ' => indent += 1,
                b'\n' => {
                    nl = i as isize;
                    indent = 0;
                }
                b'\r' if self.b.get(i + 1) == Some(&b'\n') => {}
                _ => break,
            }
            i += 1;
        }
        if indent >= self.indent_next as isize {
            if self.block_scalar_indent == -1 {
                self.indent_next = indent as usize;
            } else {
                self.indent_next = (self.block_scalar_indent
                    + if self.indent_next == 0 { 1 } else { self.indent_next as isize })
                    as usize;
            }
            loop {
                let cs = self.continue_scalar(nl + 1);
                if cs == -1 {
                    break;
                }
                nl = self.index_of(b'\n', cs as usize);
                if nl == -1 {
                    break;
                }
            }
            if nl == -1 {
                nl = self.b.len() as isize;
            }
        }
        // Trailing insufficiently indented tabs are invalid; they are kept in
        // the scalar so that composing reports them.
        let mut i = nl + 1;
        let mut ch = self.at(i);
        while ch == Some(b' ') {
            i += 1;
            ch = self.at(i);
        }
        if ch == Some(b'\t') {
            while matches!(ch, Some(b'\t' | b' ' | b'\r' | b'\n')) {
                i += 1;
                ch = self.at(i);
            }
            nl = i - 1;
        } else if !self.block_scalar_keep {
            loop {
                let mut i = nl - 1;
                let mut ch = self.at(i);
                if ch == Some(b'\r') {
                    i -= 1;
                    ch = self.at(i);
                }
                let last_char = i;
                while ch == Some(b' ') {
                    i -= 1;
                    ch = self.at(i);
                }
                if ch == Some(b'\n') && i >= self.pos as isize && i + 1 + indent > last_char {
                    nl = i;
                } else {
                    break;
                }
            }
        }
        self.out.push(SCALAR);
        self.push_to_index((nl + 1) as usize, true);
        self.parse_line_start()
    }

    fn parse_plain_scalar(&mut self) -> State {
        let in_flow = self.flow_level > 0;
        let mut end: isize = self.pos as isize - 1;
        let mut i: isize = self.pos as isize - 1;
        loop {
            i += 1;
            let Some(mut ch) = self.at(i) else { break };
            if ch == b':' {
                let next = self.at(i + 1);
                if is_empty(next) || (in_flow && is_flow_indicator(next)) {
                    break;
                }
                end = i;
            } else if is_empty(Some(ch)) {
                let mut next = self.at(i + 1);
                if ch == b'\r' {
                    if next == Some(b'\n') {
                        i += 1;
                        ch = b'\n';
                        next = self.at(i + 1);
                    } else {
                        end = i;
                    }
                }
                if next == Some(b'#') || (in_flow && is_flow_indicator(next)) {
                    break;
                }
                if ch == b'\n' {
                    let cs = self.continue_scalar(i + 1);
                    if cs == -1 {
                        break;
                    }
                    i = i.max(cs - 2);
                }
            } else {
                if in_flow && is_flow_indicator(Some(ch)) {
                    break;
                }
                end = i;
            }
        }
        self.out.push(SCALAR);
        self.push_to_index((end + 1) as usize, true);
        if in_flow { State::Flow } else { State::Doc }
    }

    fn push_count(&mut self, n: usize) -> usize {
        if n > 0 {
            let from = self.pos.min(self.b.len());
            let to = (self.pos + n).min(self.b.len());
            self.out.push(&self.src[from..to]);
            self.pos += n;
            return n;
        }
        0
    }

    fn push_to_index(&mut self, i: usize, allow_empty: bool) -> usize {
        let to = i.min(self.b.len());
        if to > self.pos {
            self.out.push(&self.src[self.pos..to]);
            let n = to - self.pos;
            self.pos = to;
            n
        } else {
            if allow_empty {
                self.out.push("");
            }
            0
        }
    }

    fn push_indicators(&mut self) -> usize {
        let mut n = 0;
        loop {
            match self.char_at(0) {
                Some(b'!') => {
                    n += self.push_tag();
                    n += self.push_spaces(true);
                    continue;
                }
                Some(b'&') => {
                    n += self.push_until(is_not_anchor_char);
                    n += self.push_spaces(true);
                    continue;
                }
                Some(b'-' | b'?' | b':') => {
                    let in_flow = self.flow_level > 0;
                    let ch1 = self.char_at(1);
                    if is_empty(ch1) || (in_flow && is_flow_indicator(ch1)) {
                        if !in_flow {
                            self.indent_next = self.indent_value + 1;
                        } else if self.flow_key {
                            self.flow_key = false;
                        }
                        n += self.push_count(1);
                        n += self.push_spaces(true);
                        continue;
                    }
                }
                _ => {}
            }
            break;
        }
        n
    }

    fn push_tag(&mut self) -> usize {
        if self.char_at(1) == Some(b'<') {
            let mut i = self.pos + 2;
            let mut ch = self.b.get(i).copied();
            while !is_empty(ch) && ch != Some(b'>') {
                i += 1;
                ch = self.b.get(i).copied();
            }
            self.push_to_index(if ch == Some(b'>') { i + 1 } else { i }, false)
        } else {
            let mut i = self.pos + 1;
            while let Some(ch) = self.b.get(i).copied() {
                if is_tag_char(ch) {
                    i += 1;
                } else if ch == b'%'
                    && self.b.get(i + 1).is_some_and(u8::is_ascii_hexdigit)
                    && self.b.get(i + 2).is_some_and(u8::is_ascii_hexdigit)
                {
                    i += 3;
                } else {
                    break;
                }
            }
            self.push_to_index(i, false)
        }
    }

    fn push_newline(&mut self) -> usize {
        match self.char_at(0) {
            Some(b'\n') => self.push_count(1),
            Some(b'\r') if self.char_at(1) == Some(b'\n') => self.push_count(2),
            _ => 0,
        }
    }

    fn push_spaces(&mut self, allow_tabs: bool) -> usize {
        let mut i = self.pos;
        while let Some(&ch) = self.b.get(i) {
            if ch == b' ' || (allow_tabs && ch == b'\t') {
                i += 1;
            } else {
                break;
            }
        }
        let n = i - self.pos;
        if n > 0 {
            self.out.push(&self.src[self.pos..i]);
            self.pos = i;
        }
        n
    }

    fn push_until(&mut self, test: impl Fn(Option<u8>) -> bool) -> usize {
        let mut i = self.pos;
        while !test(self.b.get(i).copied()) {
            i += 1;
        }
        self.push_to_index(i, false)
    }
}

// ---------------------------------------------------------------------------
// CST parser (`parse/parser.js`, `parse/cst.js`).

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ty {
    ByteOrderMark,
    DocMode,
    FlowErrorEnd,
    Scalar,
    DocStart,
    DocEnd,
    Newline,
    SeqItemInd,
    ExplicitKeyInd,
    MapValueInd,
    FlowMapStart,
    FlowMapEnd,
    FlowSeqStart,
    FlowSeqEnd,
    Comma,
    Space,
    Comment,
    DirectiveLine,
    Alias,
    Anchor,
    Tag,
    SingleQuotedScalar,
    DoubleQuotedScalar,
    BlockScalarHeader,
}

/// `tokenType(source)`.
fn token_type(source: &str) -> Option<Ty> {
    Some(match source {
        BOM => Ty::ByteOrderMark,
        DOCUMENT => Ty::DocMode,
        FLOW_END => Ty::FlowErrorEnd,
        SCALAR => Ty::Scalar,
        "---" => Ty::DocStart,
        "..." => Ty::DocEnd,
        "" | "\n" | "\r\n" => Ty::Newline,
        "-" => Ty::SeqItemInd,
        "?" => Ty::ExplicitKeyInd,
        ":" => Ty::MapValueInd,
        "{" => Ty::FlowMapStart,
        "}" => Ty::FlowMapEnd,
        "[" => Ty::FlowSeqStart,
        "]" => Ty::FlowSeqEnd,
        "," => Ty::Comma,
        _ => match source.as_bytes()[0] {
            b' ' | b'\t' => Ty::Space,
            b'#' => Ty::Comment,
            b'%' => Ty::DirectiveLine,
            b'*' => Ty::Alias,
            b'&' => Ty::Anchor,
            b'!' => Ty::Tag,
            b'\'' => Ty::SingleQuotedScalar,
            b'"' => Ty::DoubleQuotedScalar,
            b'|' | b'>' => Ty::BlockScalarHeader,
            _ => return None,
        },
    })
}

/// A source token (`SourceToken`).
#[derive(Clone, Copy, Debug)]
struct St<'a> {
    ty: Ty,
    offset: usize,
    indent: usize,
    source: &'a str,
}

/// A collection item (`{ start, key?, sep?, value?, explicitKey? }`).
/// `key: null` and an absent key are the same to every reader.
#[derive(Debug, Default)]
struct Item<'a> {
    start: Vec<St<'a>>,
    key: Option<Box<Token<'a>>>,
    sep: Option<Vec<St<'a>>>,
    value: Option<Box<Token<'a>>>,
    explicit_key: bool,
}

impl<'a> Item<'a> {
    fn with_start(start: Vec<St<'a>>) -> Self {
        Item { start, ..Default::default() }
    }
}

#[derive(Debug)]
enum Token<'a> {
    Src(St<'a>),
    Directive,
    Document { offset: usize, start: Vec<St<'a>>, value: Option<Box<Token<'a>>>, end: Option<Vec<St<'a>>> },
    DocEnd { offset: usize, source: &'a str, end: Option<Vec<St<'a>>> },
    Error { offset: usize },
    /// `alias`, `scalar`, `single-quoted-scalar` or `double-quoted-scalar`.
    Flow { ty: Ty, offset: usize, indent: usize, source: &'a str, end: Option<Vec<St<'a>>> },
    BlockScalar { offset: usize, indent: usize, props: Vec<Token<'a>>, source: &'a str },
    BlockMap { offset: usize, indent: usize, items: Vec<Item<'a>> },
    BlockSeq { offset: usize, indent: usize, items: Vec<Item<'a>> },
    FlowColl { offset: usize, indent: usize, start: St<'a>, items: Vec<Item<'a>>, end: Vec<St<'a>> },
}

impl<'a> Token<'a> {
    fn offset(&self) -> usize {
        match self {
            Token::Src(st) => st.offset,
            Token::Directive => 0,
            Token::Document { offset, .. }
            | Token::DocEnd { offset, .. }
            | Token::Error { offset }
            | Token::Flow { offset, .. }
            | Token::BlockScalar { offset, .. }
            | Token::BlockMap { offset, .. }
            | Token::BlockSeq { offset, .. }
            | Token::FlowColl { offset, .. } => *offset,
        }
    }

    /// `'indent' in token ? token.indent : undefined`.
    fn indent(&self) -> Option<usize> {
        match self {
            Token::Src(st) => Some(st.indent),
            Token::Flow { indent, .. }
            | Token::BlockScalar { indent, .. }
            | Token::BlockMap { indent, .. }
            | Token::BlockSeq { indent, .. }
            | Token::FlowColl { indent, .. } => Some(*indent),
            _ => None,
        }
    }

    /// `token.end` where it exists as an array.
    fn end_mut(&mut self) -> Option<&mut Vec<St<'a>>> {
        match self {
            Token::Flow { end, .. } | Token::Document { end, .. } | Token::DocEnd { end, .. } => end.as_mut(),
            Token::FlowColl { end, .. } => Some(end),
            _ => None,
        }
    }

    fn end_last_is_comment(&mut self) -> bool {
        self.end_mut().and_then(|end| end.last()).is_some_and(|st| st.ty == Ty::Comment)
    }

    /// `token.end ? token.end.push(st) : (token.end = [st])`.
    fn push_end(&mut self, st: St<'a>) {
        match self {
            Token::Flow { end, .. } | Token::Document { end, .. } | Token::DocEnd { end, .. } => {
                end.get_or_insert_with(Vec::new).push(st)
            }
            Token::FlowColl { end, .. } => end.push(st),
            _ => {}
        }
    }

    fn is_flow_token(&self) -> bool {
        matches!(self, Token::Flow { .. } | Token::FlowColl { .. })
    }

    fn items_mut(&mut self) -> Option<&mut Vec<Item<'a>>> {
        match self {
            Token::BlockMap { items, .. } | Token::BlockSeq { items, .. } | Token::FlowColl { items, .. } => Some(items),
            _ => None,
        }
    }
}

fn includes_token(list: &[St], ty: Ty) -> bool {
    list.iter().any(|st| st.ty == ty)
}

fn find_non_empty_index(list: &[St]) -> Option<usize> {
    list.iter().position(|st| !matches!(st.ty, Ty::Space | Ty::Comment | Ty::Newline))
}

/// `getPrevProps(parent)`; `None` where the TypeScript returns a fresh `[]`.
fn get_prev_props<'t, 'a>(parent: &'t mut Token<'a>) -> Option<&'t mut Vec<St<'a>>> {
    match parent {
        Token::Document { start, .. } => Some(start),
        Token::BlockMap { items, .. } => {
            let it = items.last_mut()?;
            Some(match &mut it.sep {
                Some(sep) => sep,
                None => &mut it.start,
            })
        }
        Token::BlockSeq { items, .. } => Some(&mut items.last_mut()?.start),
        _ => None,
    }
}

/// `getFirstKeyStartProps(prev)`: splices out the props after the last
/// indicator or newline, skipping spaces.
fn get_first_key_start_props<'a>(prev: Option<&mut Vec<St<'a>>>) -> Vec<St<'a>> {
    let Some(prev) = prev else { return Vec::new() };
    if prev.is_empty() {
        return Vec::new();
    }
    let mut i = prev.len() as isize;
    loop {
        i -= 1;
        if i < 0 {
            break;
        }
        if matches!(
            prev[i as usize].ty,
            Ty::DocStart | Ty::ExplicitKeyInd | Ty::MapValueInd | Ty::SeqItemInd | Ty::Newline
        ) {
            break;
        }
    }
    loop {
        i += 1;
        if !prev.get(i as usize).is_some_and(|st| st.ty == Ty::Space) {
            break;
        }
    }
    prev.split_off((i as usize).min(prev.len()))
}

fn fix_flow_seq_items(fc: &mut Token) {
    let Token::FlowColl { start, items, .. } = fc else { return };
    if start.ty != Ty::FlowSeqStart {
        return;
    }
    for it in items.iter_mut() {
        if it.sep.is_some()
            && it.value.is_none()
            && !includes_token(&it.start, Ty::ExplicitKeyInd)
            && !includes_token(it.sep.as_ref().unwrap(), Ty::MapValueInd)
        {
            if it.key.is_some() {
                it.value = it.key.take();
            }
            let sep = it.sep.take().unwrap();
            match it.value.as_deref_mut() {
                Some(value) if value.is_flow_token() => match value {
                    Token::Flow { end, .. } => match end {
                        Some(end) => end.extend(sep),
                        None => *end = Some(sep),
                    },
                    Token::FlowColl { end, .. } => end.extend(sep),
                    _ => {}
                },
                _ => it.start.extend(sep),
            }
        }
    }
}

struct Parser<'a> {
    at_new_line: bool,
    at_scalar: bool,
    indent: usize,
    offset: usize,
    on_key_line: bool,
    stack: Vec<Token<'a>>,
    source: &'a str,
    ty: Ty,
    out: Vec<Token<'a>>,
}

/// `new Parser().parse(source)`: the top-level CST tokens.
fn parse(src: &str) -> Vec<Token<'_>> {
    let mut parser = Parser {
        at_new_line: true,
        at_scalar: false,
        indent: 0,
        offset: 0,
        on_key_line: false,
        stack: Vec::new(),
        source: "",
        ty: Ty::Newline,
        out: Vec::new(),
    };
    for lexeme in lex(src) {
        parser.next(lexeme);
    }
    while !parser.stack.is_empty() {
        parser.pop(None);
    }
    parser.out
}

impl<'a> Parser<'a> {
    fn next(&mut self, source: &'a str) {
        self.source = source;
        if self.at_scalar {
            self.at_scalar = false;
            self.step();
            self.offset += source.len();
            return;
        }
        let Some(ty) = token_type(source) else {
            self.pop(Some(Token::Error { offset: self.offset }));
            self.offset += source.len();
            return;
        };
        if ty == Ty::Scalar {
            self.at_new_line = false;
            self.at_scalar = true;
            self.ty = Ty::Scalar;
            return;
        }
        self.ty = ty;
        self.step();
        match ty {
            Ty::Newline => {
                self.at_new_line = true;
                self.indent = 0;
            }
            Ty::Space => {
                if self.at_new_line && source.starts_with(' ') {
                    self.indent += source.len();
                }
            }
            Ty::ExplicitKeyInd | Ty::MapValueInd | Ty::SeqItemInd => {
                if self.at_new_line {
                    self.indent += source.len();
                }
            }
            Ty::DocMode | Ty::FlowErrorEnd => return,
            _ => self.at_new_line = false,
        }
        self.offset += source.len();
    }

    fn source_token(&self) -> St<'a> {
        St { ty: self.ty, offset: self.offset, indent: self.indent, source: self.source }
    }

    fn step(&mut self) {
        let top_is_doc_end = matches!(self.stack.last(), Some(Token::DocEnd { .. }));
        if self.ty == Ty::DocEnd && !top_is_doc_end {
            while !self.stack.is_empty() {
                self.pop(None);
            }
            self.stack.push(Token::DocEnd { offset: self.offset, source: self.source, end: None });
            return;
        }
        match self.stack.last() {
            None => self.stream(),
            Some(Token::Document { .. }) => self.document(),
            Some(Token::Flow { .. }) => self.scalar(),
            Some(Token::BlockScalar { .. }) => self.block_scalar(),
            Some(Token::BlockMap { .. }) => self.block_map(),
            Some(Token::BlockSeq { .. }) => self.block_sequence(),
            Some(Token::FlowColl { .. }) => self.flow_collection(),
            Some(Token::DocEnd { .. }) => self.document_end(),
            Some(_) => self.pop(None),
        }
    }

    fn pop(&mut self, error: Option<Token<'a>>) {
        let mut token = match error {
            Some(error) => error,
            None => match self.stack.pop() {
                Some(token) => token,
                None => {
                    self.out.push(Token::Error { offset: self.offset });
                    return;
                }
            },
        };
        let Some(top) = self.stack.last() else {
            self.out.push(token);
            return;
        };
        let top_indent = top.indent().unwrap_or(0);
        let top_is_doc = matches!(top, Token::Document { .. });
        if let Token::BlockScalar { indent, .. } = &mut token {
            // Block scalars use their parent rather than header indent.
            *indent = top_indent;
        } else if let Token::FlowColl { indent, .. } = &mut token
            && top_is_doc
        {
            // Top-level flow collections ignore indent.
            *indent = 0;
        }
        if matches!(token, Token::FlowColl { .. }) {
            fix_flow_seq_items(&mut token);
        }
        // Whether the token's placement falls through to the trailing
        // comment check (the cases that don't `return`).
        let falls_through = match top {
            Token::Document { .. } | Token::BlockSeq { .. } => true,
            Token::BlockMap { items, .. } => {
                let it = items.last().unwrap();
                it.value.is_none() && it.sep.is_some()
            }
            _ => false,
        };
        let other_top = !matches!(
            top,
            Token::Document { .. } | Token::BlockScalar { .. } | Token::BlockMap { .. } | Token::BlockSeq { .. } | Token::FlowColl { .. }
        );
        if other_top {
            self.pop(None);
            self.pop(Some(token));
            return;
        }
        // Trailing comment-only items of a block collection move up a level.
        let mut moved: Option<Vec<St<'a>>> = None;
        if falls_through && matches!(token, Token::BlockMap { .. } | Token::BlockSeq { .. }) {
            let token_indent = token.indent().unwrap_or(0);
            let items = token.items_mut().unwrap();
            if let Some(last) = items.last()
                && last.sep.is_none()
                && last.value.is_none()
                && !last.start.is_empty()
                && find_non_empty_index(&last.start).is_none()
                && (token_indent == 0
                    || last.start.iter().all(|st| st.ty != Ty::Comment || st.indent < token_indent))
            {
                moved = items.pop().map(|item| item.start);
            }
        }
        let top = self.stack.last_mut().unwrap();
        match top {
            Token::Document { value, end, .. } => {
                *value = Some(Box::new(token));
                if let Some(moved) = moved {
                    *end = Some(moved);
                }
            }
            Token::BlockScalar { props, .. } => props.push(token),
            Token::BlockMap { items, .. } => {
                let it = items.last_mut().unwrap();
                if it.value.is_some() {
                    items.push(Item { key: Some(Box::new(token)), sep: Some(Vec::new()), ..Default::default() });
                    self.on_key_line = true;
                    return;
                } else if it.sep.is_some() {
                    it.value = Some(Box::new(token));
                } else {
                    it.key = Some(Box::new(token));
                    it.sep = Some(Vec::new());
                    self.on_key_line = !it.explicit_key;
                    return;
                }
                if let Some(moved) = moved {
                    items.push(Item::with_start(moved));
                }
            }
            Token::BlockSeq { items, .. } => {
                let it = items.last_mut().unwrap();
                if it.value.is_some() {
                    items.push(Item { value: Some(Box::new(token)), ..Default::default() });
                } else {
                    it.value = Some(Box::new(token));
                }
                if let Some(moved) = moved {
                    items.push(Item::with_start(moved));
                }
            }
            Token::FlowColl { items, .. } => match items.last_mut() {
                Some(it) if it.value.is_none() => {
                    if it.sep.is_some() {
                        it.value = Some(Box::new(token));
                    } else {
                        it.key = Some(Box::new(token));
                        it.sep = Some(Vec::new());
                    }
                }
                _ => items.push(Item { key: Some(Box::new(token)), sep: Some(Vec::new()), ..Default::default() }),
            },
            _ => {}
        }
    }

    fn stream(&mut self) {
        match self.ty {
            Ty::DirectiveLine => self.out.push(Token::Directive),
            Ty::ByteOrderMark | Ty::Space | Ty::Comment | Ty::Newline => {
                let st = self.source_token();
                self.out.push(Token::Src(st));
            }
            Ty::DocMode | Ty::DocStart => {
                let mut start = Vec::new();
                if self.ty == Ty::DocStart {
                    start.push(self.source_token());
                }
                self.stack.push(Token::Document { offset: self.offset, start, value: None, end: None });
            }
            _ => self.out.push(Token::Error { offset: self.offset }),
        }
    }

    fn document(&mut self) {
        let st = self.source_token();
        let (has_value, started) = match self.stack.last() {
            Some(Token::Document { start, value, .. }) => (value.is_some(), find_non_empty_index(start).is_some()),
            _ => return,
        };
        if has_value {
            return self.line_end();
        }
        let push_start = |this: &mut Self| {
            if let Some(Token::Document { start, .. }) = this.stack.last_mut() {
                start.push(st);
            }
        };
        match self.ty {
            Ty::DocStart => {
                if started {
                    self.pop(None);
                    self.step();
                } else {
                    push_start(self);
                }
                return;
            }
            Ty::Anchor | Ty::Tag | Ty::Space | Ty::Comment | Ty::Newline => {
                push_start(self);
                return;
            }
            _ => {}
        }
        match self.start_block_value() {
            Some(bv) => self.stack.push(bv),
            None => self.out.push(Token::Error { offset: self.offset }),
        }
    }

    fn scalar(&mut self) {
        if self.ty != Ty::MapValueInd {
            return self.line_end();
        }
        let st = self.source_token();
        let n = self.stack.len();
        let start = if n >= 2 { get_first_key_start_props(get_prev_props(&mut self.stack[n - 2])) } else { Vec::new() };
        let Some(mut scalar) = self.stack.pop() else { return };
        let sep = match scalar.end_mut().map(std::mem::take) {
            Some(mut end) => {
                if let Token::Flow { end, .. } = &mut scalar {
                    *end = None;
                }
                end.push(st);
                end
            }
            None => vec![st],
        };
        let (offset, indent) = (scalar.offset(), scalar.indent().unwrap_or(0));
        self.on_key_line = true;
        self.stack.push(Token::BlockMap {
            offset,
            indent,
            items: vec![Item { start, key: Some(Box::new(scalar)), sep: Some(sep), ..Default::default() }],
        });
    }

    fn block_scalar(&mut self) {
        let st = self.source_token();
        let source = self.source;
        let Some(Token::BlockScalar { props, source: scalar_source, .. }) = self.stack.last_mut() else { return };
        match self.ty {
            Ty::Space | Ty::Comment | Ty::Newline => props.push(Token::Src(st)),
            Ty::Scalar => {
                *scalar_source = source;
                // The block scalar's source includes its trailing newline.
                self.at_new_line = true;
                self.indent = 0;
                self.pop(None);
            }
            _ => {
                self.pop(None);
                self.step();
            }
        }
    }

    fn at_indented_comment(&self, start: &[St], indent: usize) -> bool {
        self.ty == Ty::Comment
            && self.indent > indent
            && start.iter().all(|st| matches!(st.ty, Ty::Newline | Ty::Space))
    }

    fn block_map(&mut self) {
        let st = self.source_token();
        let ty = self.ty;
        let parser_indent = self.indent;
        let n = self.stack.len();
        let Token::BlockMap { items, indent, .. } = &self.stack[n - 1] else { return };
        let map_indent = *indent;
        // A comment more indented than the map, after the previous value:
        // it belongs to that value's end.
        if ty == Ty::Comment || ty == Ty::Space {
            let it = items.last().unwrap();
            if it.value.is_none() && it.sep.is_none() {
                let indented = self.at_indented_comment(&it.start, map_indent);
                let prev_has_end = items.len() >= 2
                    && items[items.len() - 2]
                        .value
                        .as_deref()
                        .is_some_and(|v| matches!(v, Token::Flow { end: Some(_), .. } | Token::FlowColl { .. }));
                let Token::BlockMap { items, .. } = &mut self.stack[n - 1] else { return };
                if indented && prev_has_end {
                    let it = items.pop().unwrap();
                    let end = items.last_mut().unwrap().value.as_deref_mut().unwrap().end_mut().unwrap();
                    end.extend(it.start);
                    end.push(st);
                } else {
                    items.last_mut().unwrap().start.push(st);
                }
                return;
            }
        }
        let on_key_line = self.on_key_line;
        let offset = self.offset;
        let source = self.source;
        let Token::BlockMap { items, .. } = &mut self.stack[n - 1] else { return };
        match ty {
            Ty::Newline => {
                self.on_key_line = false;
                let it = items.last_mut().unwrap();
                if let Some(value) = it.value.as_deref_mut() {
                    if value.end_last_is_comment() {
                        value.end_mut().unwrap().push(st);
                    } else {
                        items.push(Item::with_start(vec![st]));
                    }
                } else if let Some(sep) = &mut it.sep {
                    sep.push(st);
                } else {
                    it.start.push(st);
                }
                return;
            }
            Ty::Space | Ty::Comment => {
                let it = items.last_mut().unwrap();
                if it.value.is_some() {
                    items.push(Item::with_start(vec![st]));
                } else if let Some(sep) = &mut it.sep {
                    sep.push(st);
                }
                return;
            }
            _ => {}
        }
        // What to do once the map is no longer borrowed.
        enum Then<'a> {
            Push(Token<'a>),
            BlockValue { same_line_seq: bool, at_map_indent: bool, start: Vec<St<'a>> },
            PopStep,
        }
        let then = 'decide: {
            if parser_indent < map_indent {
                break 'decide Then::PopStep;
            }
            let at_map_indent = !on_key_line && parser_indent == map_indent;
            let it = items.last_mut().unwrap();
            let at_next_item = at_map_indent && (it.sep.is_some() || it.explicit_key) && ty != Ty::SeqItemInd;
            // For empty nodes, newline-separated, not indented empty tokens
            // go to the following node.
            let mut start: Vec<St<'a>> = Vec::new();
            if at_next_item
                && it.value.is_none()
                && let Some(sep) = &mut it.sep
            {
                let mut nl: Vec<usize> = Vec::new();
                for (i, st) in sep.iter().enumerate() {
                    match st.ty {
                        Ty::Newline => nl.push(i),
                        Ty::Space => {}
                        Ty::Comment => {
                            if st.indent > map_indent {
                                nl.clear();
                            }
                        }
                        _ => nl.clear(),
                    }
                }
                if nl.len() >= 2 {
                    start = sep.split_off(nl[1]);
                }
            }
            match ty {
                Ty::Anchor | Ty::Tag => {
                    if at_next_item || it.value.is_some() {
                        start.push(st);
                        items.push(Item::with_start(start));
                        self.on_key_line = true;
                    } else if let Some(sep) = &mut it.sep {
                        sep.push(st);
                    } else {
                        it.start.push(st);
                    }
                    return;
                }
                Ty::ExplicitKeyInd => {
                    self.on_key_line = true;
                    if it.sep.is_none() && !it.explicit_key {
                        it.start.push(st);
                        it.explicit_key = true;
                    } else if at_next_item || it.value.is_some() {
                        start.push(st);
                        items.push(Item { start, explicit_key: true, ..Default::default() });
                    } else {
                        break 'decide Then::Push(Token::BlockMap {
                            offset,
                            indent: parser_indent,
                            items: vec![Item { start: vec![st], explicit_key: true, ..Default::default() }],
                        });
                    }
                    return;
                }
                Ty::MapValueInd => {
                    self.on_key_line = true;
                    let mut push: Option<Item<'a>> = None;
                    if it.explicit_key {
                        if it.sep.is_none() {
                            if includes_token(&it.start, Ty::Newline) {
                                it.key = None;
                                it.sep = Some(vec![st]);
                            } else {
                                let start = get_first_key_start_props(Some(&mut it.start));
                                push = Some(Item { start, sep: Some(vec![st]), ..Default::default() });
                            }
                        } else if it.value.is_some() {
                            items.push(Item { sep: Some(vec![st]), ..Default::default() });
                        } else if includes_token(it.sep.as_ref().unwrap(), Ty::MapValueInd) {
                            push = Some(Item { start, sep: Some(vec![st]), ..Default::default() });
                        } else if it.key.as_deref().is_some_and(Token::is_flow_token)
                            && !includes_token(it.sep.as_ref().unwrap(), Ty::Newline)
                        {
                            let start = get_first_key_start_props(Some(&mut it.start));
                            let key = it.key.take();
                            let mut sep = it.sep.take().unwrap();
                            sep.push(st);
                            push = Some(Item { start, key, sep: Some(sep), ..Default::default() });
                        } else if !start.is_empty() {
                            // Not actually at the next item.
                            let sep = it.sep.as_mut().unwrap();
                            sep.extend(start);
                            sep.push(st);
                        } else {
                            it.sep.as_mut().unwrap().push(st);
                        }
                    } else if it.sep.is_none() {
                        it.key = None;
                        it.sep = Some(vec![st]);
                    } else if it.value.is_some() || at_next_item {
                        items.push(Item { start, sep: Some(vec![st]), ..Default::default() });
                    } else if includes_token(it.sep.as_ref().unwrap(), Ty::MapValueInd) {
                        push = Some(Item { sep: Some(vec![st]), ..Default::default() });
                    } else {
                        it.sep.as_mut().unwrap().push(st);
                    }
                    match push {
                        Some(item) => break 'decide Then::Push(Token::BlockMap { offset, indent: parser_indent, items: vec![item] }),
                        None => return,
                    }
                }
                Ty::Alias | Ty::Scalar | Ty::SingleQuotedScalar | Ty::DoubleQuotedScalar => {
                    let fs = Token::Flow { ty, offset, indent: parser_indent, source, end: None };
                    if at_next_item || it.value.is_some() {
                        items.push(Item { start, key: Some(Box::new(fs)), sep: Some(Vec::new()), ..Default::default() });
                        self.on_key_line = true;
                    } else if it.sep.is_some() {
                        break 'decide Then::Push(fs);
                    } else {
                        it.key = Some(Box::new(fs));
                        it.sep = Some(Vec::new());
                        self.on_key_line = true;
                    }
                    return;
                }
                _ => {
                    let same_line_seq = !it.explicit_key && it.sep.as_ref().is_some_and(|sep| !includes_token(sep, Ty::Newline));
                    Then::BlockValue { same_line_seq, at_map_indent, start }
                }
            }
        };
        match then {
            Then::Push(token) => self.stack.push(token),
            Then::BlockValue { same_line_seq, at_map_indent, start } => {
                // `startBlockValue(map)`; `?` and `:` were handled above.
                match self.start_block_value() {
                    Some(bv) => {
                        if matches!(bv, Token::BlockSeq { .. }) {
                            if same_line_seq {
                                self.pop(Some(Token::Error { offset }));
                                return;
                            }
                        } else if at_map_indent
                            && let Token::BlockMap { items, .. } = &mut self.stack[n - 1]
                        {
                            items.push(Item::with_start(start));
                        }
                        self.stack.push(bv);
                    }
                    None => {
                        self.pop(None);
                        self.step();
                    }
                }
            }
            Then::PopStep => {
                self.pop(None);
                self.step();
            }
        }
    }

    fn block_sequence(&mut self) {
        let st = self.source_token();
        let ty = self.ty;
        let parser_indent = self.indent;
        let n = self.stack.len();
        let Token::BlockSeq { items, indent, .. } = &self.stack[n - 1] else { return };
        let seq_indent = *indent;
        if matches!(ty, Ty::Space | Ty::Comment) {
            let it = items.last().unwrap();
            if it.value.is_none() {
                let indented = self.at_indented_comment(&it.start, seq_indent);
                let prev_has_end = items.len() >= 2
                    && items[items.len() - 2]
                        .value
                        .as_deref()
                        .is_some_and(|v| matches!(v, Token::Flow { end: Some(_), .. } | Token::FlowColl { .. }));
                let Token::BlockSeq { items, .. } = &mut self.stack[n - 1] else { return };
                if indented && prev_has_end {
                    let it = items.pop().unwrap();
                    let end = items.last_mut().unwrap().value.as_deref_mut().unwrap().end_mut().unwrap();
                    end.extend(it.start);
                    end.push(st);
                    return;
                }
                items.last_mut().unwrap().start.push(st);
                return;
            }
        }
        let Token::BlockSeq { items, .. } = &mut self.stack[n - 1] else { return };
        match ty {
            Ty::Newline => {
                let it = items.last_mut().unwrap();
                if let Some(value) = it.value.as_deref_mut() {
                    if value.end_last_is_comment() {
                        value.end_mut().unwrap().push(st);
                    } else {
                        items.push(Item::with_start(vec![st]));
                    }
                } else {
                    it.start.push(st);
                }
                return;
            }
            Ty::Space | Ty::Comment => {
                items.push(Item::with_start(vec![st]));
                return;
            }
            Ty::Anchor | Ty::Tag => {
                let it = items.last_mut().unwrap();
                if !(it.value.is_some() || parser_indent <= seq_indent) {
                    it.start.push(st);
                    return;
                }
            }
            Ty::SeqItemInd => {
                if parser_indent == seq_indent {
                    let it = items.last_mut().unwrap();
                    if it.value.is_some() || includes_token(&it.start, Ty::SeqItemInd) {
                        items.push(Item::with_start(vec![st]));
                    } else {
                        it.start.push(st);
                    }
                    return;
                }
            }
            _ => {}
        }
        if parser_indent > seq_indent
            && let Some(bv) = self.start_block_value()
        {
            self.stack.push(bv);
            return;
        }
        self.pop(None);
        self.step();
    }

    fn flow_collection(&mut self) {
        let st = self.source_token();
        let ty = self.ty;
        let n = self.stack.len();
        if ty == Ty::FlowErrorEnd {
            loop {
                self.pop(None);
                if !matches!(self.stack.last(), Some(Token::FlowColl { .. })) {
                    break;
                }
            }
            return;
        }
        let (offset, indent, source) = (self.offset, self.indent, self.source);
        let Token::FlowColl { items, end, indent: fc_indent, .. } = &mut self.stack[n - 1] else { return };
        let fc_indent = *fc_indent;
        if end.is_empty() {
            match ty {
                Ty::Comma | Ty::ExplicitKeyInd => {
                    match items.last_mut() {
                        Some(it) if it.sep.is_none() => it.start.push(st),
                        _ => items.push(Item::with_start(vec![st])),
                    }
                    return;
                }
                Ty::MapValueInd => {
                    match items.last_mut() {
                        Some(it) if it.value.is_none() => match &mut it.sep {
                            Some(sep) => sep.push(st),
                            None => {
                                it.key = None;
                                it.sep = Some(vec![st]);
                            }
                        },
                        _ => items.push(Item { sep: Some(vec![st]), ..Default::default() }),
                    }
                    return;
                }
                Ty::Space | Ty::Comment | Ty::Newline | Ty::Anchor | Ty::Tag => {
                    match items.last_mut() {
                        Some(it) if it.value.is_none() => match &mut it.sep {
                            Some(sep) => sep.push(st),
                            None => it.start.push(st),
                        },
                        _ => items.push(Item::with_start(vec![st])),
                    }
                    return;
                }
                Ty::Alias | Ty::Scalar | Ty::SingleQuotedScalar | Ty::DoubleQuotedScalar => {
                    let fs = Token::Flow { ty, offset, indent, source, end: None };
                    match items.last_mut() {
                        Some(it) if it.value.is_none() => {
                            if it.sep.is_some() {
                                self.stack.push(fs);
                            } else {
                                it.key = Some(Box::new(fs));
                                it.sep = Some(Vec::new());
                            }
                        }
                        _ => items.push(Item { key: Some(Box::new(fs)), sep: Some(Vec::new()), ..Default::default() }),
                    }
                    return;
                }
                Ty::FlowMapEnd | Ty::FlowSeqEnd => {
                    end.push(st);
                    return;
                }
                _ => {}
            }
            match self.start_block_value() {
                Some(bv) => self.stack.push(bv),
                None => {
                    self.pop(None);
                    self.step();
                }
            }
            return;
        }
        let parent = if n >= 2 { self.stack.get(n - 2) } else { None };
        let parent_block_map = match parent {
            Some(Token::BlockMap { indent, items, .. }) => {
                Some((*indent, items.last().is_some_and(|it| it.sep.is_none())))
            }
            _ => None,
        };
        let parent_is_flow = matches!(parent, Some(Token::FlowColl { .. }));
        if let Some((parent_indent, no_sep)) = parent_block_map
            && ((ty == Ty::MapValueInd && parent_indent == fc_indent) || (ty == Ty::Newline && no_sep))
        {
            self.pop(None);
            self.step();
        } else if ty == Ty::MapValueInd && !parent_is_flow {
            let start = if n >= 2 { get_first_key_start_props(get_prev_props(&mut self.stack[n - 2])) } else { Vec::new() };
            let mut fc = self.stack.pop().unwrap();
            fix_flow_seq_items(&mut fc);
            let Token::FlowColl { end, offset, indent, .. } = &mut fc else { return };
            let mut sep = if end.len() > 1 { end.split_off(1) } else { Vec::new() };
            sep.push(st);
            let (offset, indent) = (*offset, *indent);
            self.on_key_line = true;
            self.stack.push(Token::BlockMap {
                offset,
                indent,
                items: vec![Item { start, key: Some(Box::new(fc)), sep: Some(sep), ..Default::default() }],
            });
        } else {
            self.line_end();
        }
    }

    /// `startBlockValue(parent)`, with the stack's top as the parent.
    fn start_block_value(&mut self) -> Option<Token<'a>> {
        let st = self.source_token();
        let (offset, indent) = (self.offset, self.indent);
        match self.ty {
            Ty::Alias | Ty::Scalar | Ty::SingleQuotedScalar | Ty::DoubleQuotedScalar => {
                Some(Token::Flow { ty: self.ty, offset, indent, source: self.source, end: None })
            }
            Ty::BlockScalarHeader => Some(Token::BlockScalar { offset, indent, props: vec![Token::Src(st)], source: "" }),
            Ty::FlowMapStart | Ty::FlowSeqStart => {
                Some(Token::FlowColl { offset, indent, start: st, items: Vec::new(), end: Vec::new() })
            }
            Ty::SeqItemInd => Some(Token::BlockSeq { offset, indent, items: vec![Item::with_start(vec![st])] }),
            Ty::ExplicitKeyInd => {
                self.on_key_line = true;
                let mut start = get_first_key_start_props(self.stack.last_mut().and_then(get_prev_props));
                start.push(st);
                Some(Token::BlockMap { offset, indent, items: vec![Item { start, explicit_key: true, ..Default::default() }] })
            }
            Ty::MapValueInd => {
                self.on_key_line = true;
                let start = get_first_key_start_props(self.stack.last_mut().and_then(get_prev_props));
                Some(Token::BlockMap { offset, indent, items: vec![Item { start, sep: Some(vec![st]), ..Default::default() }] })
            }
            _ => None,
        }
    }

    fn document_end(&mut self) {
        if self.ty == Ty::DocMode {
            return;
        }
        let st = self.source_token();
        if let Some(top) = self.stack.last_mut() {
            top.push_end(st);
        }
        if self.ty == Ty::Newline {
            self.pop(None);
        }
    }

    fn line_end(&mut self) {
        match self.ty {
            Ty::Comma | Ty::DocStart | Ty::DocEnd | Ty::FlowSeqEnd | Ty::FlowMapEnd | Ty::MapValueInd => {
                self.pop(None);
                self.step();
            }
            _ => {
                if self.ty == Ty::Newline {
                    self.on_key_line = false;
                }
                let st = self.source_token();
                if let Some(top) = self.stack.last_mut() {
                    top.push_end(st);
                }
                if self.ty == Ty::Newline {
                    self.pop(None);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Nodes and composing (`compose/*.js`, `nodes/*.js`).

/// A scalar's resolved value (`Scalar.value`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Str(String),
    Bool(bool),
    Num(f64),
    Null,
    /// A value the frontmatter never reads (`!!binary`, `!!merge`, dates).
    Other,
}

impl Value {
    /// `a.value === b.value`, for duplicate keys.
    fn strict_eq(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Num(a), Value::Num(b)) => a == b,
            (Value::Null, Value::Null) => true,
            _ => false,
        }
    }
}

/// `Scalar.type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Style {
    Plain,
    QuoteDouble,
    QuoteSingle,
    BlockLiteral,
    BlockFolded,
}

#[derive(Clone, Debug)]
pub(crate) enum Kind {
    Scalar { value: Value, style: Style },
    Map { flow: bool, items: Vec<Pair> },
    Seq { items: Vec<Node> },
    Alias,
}

#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub kind: Kind,
    /// `[start, valueEnd, nodeEnd]`.
    pub range: [usize; 3],
    pub anchor: Option<String>,
    pub tag: Option<String>,
    pub comment: String,
    pub comment_before: String,
}

impl Node {
    fn new(kind: Kind, range: [usize; 3]) -> Node {
        Node { kind, range, anchor: None, tag: None, comment: String::new(), comment_before: String::new() }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Pair {
    pub key: Node,
    pub value: Option<Node>,
}

/// What `parseDocument` gives the frontmatter: the first document's
/// contents, and whether any error or warning was reported.
#[derive(Debug)]
pub(crate) struct Document {
    pub contents: Option<Node>,
    pub problems: bool,
    /// The library would have thrown (`parseDocument` in a `try`).
    pub threw: bool,
}

/// `parseDocument(source, { uniqueKeys: true, strict: true })`.
pub(crate) fn parse_document(src: &str) -> Document {
    let tokens = parse(src);
    let mut composer = Composer { src, problems: 0, threw: false, at_key: false, at_root: true };
    let mut contents = None;
    let mut docs = 0;
    let mut at_directives = false;
    for token in &tokens {
        match token {
            Token::Directive => {
                // Not supported; see the module documentation.
                composer.problem();
                at_directives = true;
            }
            Token::Document { .. } => {
                docs += 1;
                composer.at_root = true;
                composer.at_key = false;
                let (node, doc_start) = composer.compose_doc(token);
                if at_directives && !doc_start {
                    composer.problem();
                }
                if docs == 1 {
                    contents = Some(node);
                } else {
                    // MULTIPLE_DOCS.
                    composer.problem();
                    break;
                }
                at_directives = false;
            }
            Token::Src(_) => {}
            Token::Error { .. } => composer.problem(),
            Token::DocEnd { offset, source, end } => {
                if docs == 0 {
                    composer.problem();
                    continue;
                }
                composer.resolve_end(end.as_deref(), offset + source.len(), true);
            }
            _ => composer.problem(),
        }
    }
    if docs == 0 && at_directives {
        composer.problem();
    }
    Document { contents, problems: composer.problems > 0, threw: composer.threw }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum NextTy {
    #[default]
    None,
    FlowCollection,
    BlockMap,
    BlockSeq,
    Space,
    Newline,
    Comma,
    Scalar,
    Other,
}

/// The `next` token `resolveProps` looks at.
#[derive(Clone, Copy, Debug, Default)]
struct Next {
    ty: NextTy,
    empty_scalar: bool,
}

impl Next {
    fn token(token: Option<&Token>) -> Next {
        let Some(token) = token else { return Next::default() };
        let ty = match token {
            Token::FlowColl { .. } => NextTy::FlowCollection,
            Token::BlockMap { .. } => NextTy::BlockMap,
            Token::BlockSeq { .. } => NextTy::BlockSeq,
            Token::Flow { ty: Ty::Scalar, .. } => NextTy::Scalar,
            Token::Src(st) => return Next::src(Some(st)),
            _ => NextTy::Other,
        };
        let empty_scalar = matches!(token, Token::Flow { ty: Ty::Scalar, source: "", .. });
        Next { ty, empty_scalar }
    }

    fn src(st: Option<&St>) -> Next {
        let Some(st) = st else { return Next::default() };
        let ty = match st.ty {
            Ty::Space => NextTy::Space,
            Ty::Newline => NextTy::Newline,
            Ty::Comma => NextTy::Comma,
            _ => NextTy::Other,
        };
        Next { ty, empty_scalar: false }
    }
}

#[derive(Clone, Debug, Default)]
struct Props<'a> {
    comma: Option<St<'a>>,
    found: Option<St<'a>>,
    comment: String,
    has_newline: bool,
    anchor: Option<St<'a>>,
    tag: Option<St<'a>>,
    newline_after_prop: Option<St<'a>>,
    end: usize,
    start: usize,
}

const TAG_STR: &str = "tag:yaml.org,2002:str";
const TAG_MAP: &str = "tag:yaml.org,2002:map";
const TAG_SEQ: &str = "tag:yaml.org,2002:seq";

/// The core schema's scalar tags, and the YAML 1.1 ones it knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScalarTag {
    Str,
    Null,
    Bool,
    IntOct,
    Int,
    IntHex,
    FloatNaN,
    FloatExp,
    Float,
    Binary,
    Merge,
    Timestamp,
}

fn all_digits(s: &[u8], radix: u32) -> bool {
    !s.is_empty() && s.iter().all(|&c| (c as char).is_digit(radix))
}

impl ScalarTag {
    fn tag(self) -> &'static str {
        match self {
            ScalarTag::Str => TAG_STR,
            ScalarTag::Null => "tag:yaml.org,2002:null",
            ScalarTag::Bool => "tag:yaml.org,2002:bool",
            ScalarTag::IntOct | ScalarTag::Int | ScalarTag::IntHex => "tag:yaml.org,2002:int",
            ScalarTag::FloatNaN | ScalarTag::FloatExp | ScalarTag::Float => "tag:yaml.org,2002:float",
            ScalarTag::Binary => "tag:yaml.org,2002:binary",
            ScalarTag::Merge => "tag:yaml.org,2002:merge",
            ScalarTag::Timestamp => "tag:yaml.org,2002:timestamp",
        }
    }

    /// The tag's `test` regex.
    fn test(self, value: &str) -> bool {
        let b = value.as_bytes();
        fn unsigned(b: &[u8]) -> &[u8] {
            b.strip_prefix(b"-").or_else(|| b.strip_prefix(b"+")).unwrap_or(b)
        }
        match self {
            ScalarTag::Null => matches!(value, "" | "~" | "null" | "Null" | "NULL"),
            ScalarTag::Bool => matches!(value, "true" | "True" | "TRUE" | "false" | "False" | "FALSE"),
            ScalarTag::IntOct => b.strip_prefix(b"0o").is_some_and(|d| all_digits(d, 8)),
            ScalarTag::Int => all_digits(unsigned(b), 10),
            ScalarTag::IntHex => b.strip_prefix(b"0x").is_some_and(|d| all_digits(d, 16)),
            ScalarTag::FloatNaN => {
                matches!(unsigned(b), b".inf" | b".Inf" | b".INF") || matches!(value, ".nan" | ".NaN" | ".NAN")
            }
            ScalarTag::FloatExp => {
                let Some(e) = b.iter().position(|&c| c == b'e' || c == b'E') else { return false };
                is_decimal(unsigned(&b[..e]), true) && all_digits(unsigned(&b[e + 1..]), 10)
            }
            ScalarTag::Float => is_decimal(unsigned(b), false),
            ScalarTag::Merge => value == "<<",
            ScalarTag::Str | ScalarTag::Binary | ScalarTag::Timestamp => false,
        }
    }

    fn resolve(self, value: &str) -> Result<Value, ()> {
        Ok(match self {
            ScalarTag::Str => Value::Str(value.to_owned()),
            ScalarTag::Null => Value::Null,
            ScalarTag::Bool => Value::Bool(value.starts_with(['t', 'T'])),
            ScalarTag::IntOct => Value::Num(parse_int(value.get(2..).unwrap_or(""), 8)),
            ScalarTag::Int => Value::Num(parse_int(value, 10)),
            ScalarTag::IntHex => Value::Num(parse_int(value.get(2..).unwrap_or(""), 16)),
            ScalarTag::FloatNaN => Value::Num(if value.ends_with("nan") || value.ends_with("NaN") || value.ends_with("NAN") {
                f64::NAN
            } else if value.starts_with('-') {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            }),
            ScalarTag::FloatExp | ScalarTag::Float => Value::Num(parse_float(value)),
            ScalarTag::Binary | ScalarTag::Merge => Value::Other,
            ScalarTag::Timestamp => {
                if !is_timestamp(value) {
                    return Err(());
                }
                Value::Other
            }
        })
    }
}

/// `\.[0-9]+|[0-9]+\.[0-9]*`, or with `exp` also `[0-9]+`.
fn is_decimal(b: &[u8], exp: bool) -> bool {
    match b.iter().position(|&c| c == b'.') {
        Some(0) => all_digits(&b[1..], 10),
        Some(dot) => all_digits(&b[..dot], 10) && b[dot + 1..].iter().all(u8::is_ascii_digit),
        None => exp && all_digits(b, 10),
    }
}

/// The `!!timestamp` pattern.
fn is_timestamp(value: &str) -> bool {
    static PATTERN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"^([0-9]{4})-([0-9]{1,2})-([0-9]{1,2})(?:(?:t|T|[ \t]+)([0-9]{1,2}):([0-9]{1,2}):([0-9]{1,2}(\.[0-9]+)?)(?:[ \t]*(Z|[-+][012]?[0-9](?::[0-9]{2})?))?)?$",
        )
        .expect("valid timestamp pattern")
    });
    PATTERN.is_match(value)
}

/// `parseInt(text, radix)` on text the tag's test accepted.
fn parse_int(text: &str, radix: u32) -> f64 {
    let (negative, digits) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let value = if radix == 10 {
        digits.parse::<f64>().unwrap_or(f64::NAN)
    } else {
        let mut value = 0f64;
        for c in digits.chars() {
            match c.to_digit(radix) {
                Some(d) => value = value * radix as f64 + d as f64,
                None => break,
            }
        }
        value
    };
    if negative { -value } else { value }
}

/// `parseFloat(text)` on text the float tests accepted.
fn parse_float(text: &str) -> f64 {
    let mut s = text.to_owned();
    if let Some(dot) = s.find('.') {
        if dot + 1 == s.len() || !s.as_bytes()[dot + 1].is_ascii_digit() {
            s.insert(dot + 1, '0');
        }
        if dot == 0 || !s.as_bytes()[dot - 1].is_ascii_digit() {
            s.insert(dot, '0');
        }
    }
    s.parse::<f64>().unwrap_or(f64::NAN)
}

/// `decodeURIComponent`, or `None` where it throws.
fn decode_uri_component(text: &str) -> Option<String> {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

struct Composer<'s> {
    src: &'s str,
    problems: usize,
    threw: bool,
    at_key: bool,
    at_root: bool,
}

/// `[start, end]` of a flow scalar's resolution.
struct Resolved {
    value: String,
    style: Style,
    comment: String,
    range: [usize; 3],
}

impl<'s> Composer<'s> {
    fn problem(&mut self) {
        self.problems += 1;
    }

    /// `composeDoc`: the contents, and whether a `---` started it.
    fn compose_doc(&mut self, token: &Token) -> (Node, bool) {
        let Token::Document { offset, start, value, end } = token else { unreachable!() };
        let next = match value {
            Some(value) => Next::token(Some(value)),
            None => Next::src(end.as_ref().and_then(|end| end.first())),
        };
        let props = self.resolve_props(start, None, Ty::DocStart, next, *offset, 0, true);
        let doc_start = props.found.is_some();
        if doc_start
            && matches!(value.as_deref(), Some(Token::BlockMap { .. } | Token::BlockSeq { .. }))
            && !props.has_newline
        {
            self.problem();
        }
        let contents = match value {
            Some(value) => self.compose_node(value, props),
            None => {
                let at = props.end;
                self.compose_empty_node(at, Some(start), None, props)
            }
        };
        let content_end = contents.range[2];
        self.resolve_end(end.as_deref(), content_end, false);
        (contents, doc_start)
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_props<'a>(
        &mut self,
        tokens: &[St<'a>],
        flow: Option<&str>,
        indicator: Ty,
        next: Next,
        offset: usize,
        parent_indent: usize,
        start_on_newline: bool,
    ) -> Props<'a> {
        let mut at_newline = start_on_newline;
        let mut has_space = start_on_newline;
        let mut comment = String::new();
        let mut comment_sep = String::new();
        let mut has_newline = false;
        let mut req_space = false;
        let mut tab: Option<St> = None;
        let mut anchor: Option<St> = None;
        let mut tag: Option<St> = None;
        let mut newline_after_prop: Option<St> = None;
        let mut comma: Option<St> = None;
        let mut found: Option<St> = None;
        let mut start: Option<usize> = None;
        for token in tokens {
            if req_space {
                if !matches!(token.ty, Ty::Space | Ty::Newline | Ty::Comma) {
                    self.problem();
                }
                req_space = false;
            }
            if tab.is_some() {
                if at_newline && token.ty != Ty::Comment && token.ty != Ty::Newline {
                    self.problem();
                }
                tab = None;
            }
            match token.ty {
                Ty::Space => {
                    // At the document level, tabs at line start may be read
                    // as leading white space rather than indentation.
                    if flow.is_none()
                        && (indicator != Ty::DocStart || next.ty != NextTy::FlowCollection)
                        && token.source.contains('\t')
                    {
                        tab = Some(*token);
                    }
                    has_space = true;
                }
                Ty::Comment => {
                    if !has_space {
                        self.problem();
                    }
                    let cb = if token.source.len() > 1 { &token.source[1..] } else { " " };
                    if comment.is_empty() {
                        comment = cb.to_owned();
                    } else {
                        comment.push_str(&comment_sep);
                        comment.push_str(cb);
                    }
                    comment_sep.clear();
                    at_newline = false;
                }
                Ty::Newline => {
                    if at_newline {
                        if !comment.is_empty() {
                            comment.push_str(token.source);
                        }
                    } else {
                        comment_sep.push_str(token.source);
                    }
                    at_newline = true;
                    has_newline = true;
                    if anchor.is_some() || tag.is_some() {
                        newline_after_prop = Some(*token);
                    }
                    has_space = true;
                }
                Ty::Anchor => {
                    if anchor.is_some() {
                        self.problem();
                    }
                    if token.source.ends_with(':') {
                        // A warning.
                        self.problem();
                    }
                    anchor = Some(*token);
                    start.get_or_insert(token.offset);
                    at_newline = false;
                    has_space = false;
                    req_space = true;
                }
                Ty::Tag => {
                    if tag.is_some() {
                        self.problem();
                    }
                    tag = Some(*token);
                    start.get_or_insert(token.offset);
                    at_newline = false;
                    has_space = false;
                    req_space = true;
                }
                ty if ty == indicator => {
                    if anchor.is_some() || tag.is_some() {
                        self.problem();
                    }
                    if found.is_some() {
                        self.problem();
                    }
                    found = Some(*token);
                    at_newline = matches!(indicator, Ty::SeqItemInd | Ty::ExplicitKeyInd);
                    has_space = false;
                }
                Ty::Comma if flow.is_some() => {
                    if comma.is_some() {
                        self.problem();
                    }
                    comma = Some(*token);
                    at_newline = false;
                    has_space = false;
                }
                _ => {
                    self.problem();
                    at_newline = false;
                    has_space = false;
                }
            }
        }
        let end = tokens.last().map_or(offset, |last| last.offset + last.source.len());
        if req_space
            && next.ty != NextTy::None
            && !matches!(next.ty, NextTy::Space | NextTy::Newline | NextTy::Comma)
            && (next.ty != NextTy::Scalar || !next.empty_scalar)
        {
            self.problem();
        }
        if let Some(tab) = tab
            && ((at_newline && tab.indent <= parent_indent) || matches!(next.ty, NextTy::BlockMap | NextTy::BlockSeq))
        {
            self.problem();
        }
        Props {
            comma,
            found,
            comment,
            has_newline,
            anchor,
            tag,
            newline_after_prop,
            end,
            start: start.unwrap_or(end),
        }
    }

    /// `resolveEnd`: the comment and the end offset.
    fn resolve_end(&mut self, end: Option<&[St]>, mut offset: usize, req_space: bool) -> (String, usize) {
        let mut comment = String::new();
        if let Some(end) = end {
            let mut has_space = false;
            let mut sep = String::new();
            for token in end {
                match token.ty {
                    Ty::Space => has_space = true,
                    Ty::Comment => {
                        if req_space && !has_space {
                            self.problem();
                        }
                        let cb = if token.source.len() > 1 { &token.source[1..] } else { " " };
                        if comment.is_empty() {
                            comment = cb.to_owned();
                        } else {
                            comment.push_str(&sep);
                            comment.push_str(cb);
                        }
                        sep.clear();
                    }
                    Ty::Newline => {
                        if !comment.is_empty() {
                            sep.push_str(token.source);
                        }
                        has_space = true;
                    }
                    _ => self.problem(),
                }
                offset += token.source.len();
            }
        }
        (comment, offset)
    }

    fn compose_node(&mut self, token: &Token, props: Props) -> Node {
        let at_key = self.at_key;
        let _ = at_key;
        let mut node = match token {
            Token::Flow { ty: Ty::Alias, .. } => {
                let node = self.compose_alias(token);
                if props.anchor.is_some() || props.tag.is_some() {
                    self.problem();
                }
                Some(node)
            }
            Token::Flow { .. } | Token::BlockScalar { .. } => {
                let mut node = self.compose_scalar(token, props.tag);
                if let Some(anchor) = props.anchor {
                    node.anchor = Some(anchor.source[1..].to_owned());
                }
                Some(node)
            }
            Token::BlockMap { .. } | Token::BlockSeq { .. } | Token::FlowColl { .. } => {
                let mut node = self.compose_collection(token, &props);
                if let Some(anchor) = props.anchor {
                    node.anchor = Some(anchor.source[1..].to_owned());
                }
                Some(node)
            }
            _ => {
                self.problem();
                None
            }
        };
        let mut node = match node.take() {
            Some(node) => node,
            None => self.compose_empty_node(token.offset(), None, None, props.clone()),
        };
        if props.anchor.is_some() && node.anchor.as_deref() == Some("") {
            self.problem();
        }
        if !props.comment.is_empty() {
            if matches!(token, Token::Flow { ty: Ty::Scalar, source: "", .. }) {
                node.comment = props.comment;
            } else {
                node.comment_before = props.comment;
            }
        }
        node
    }

    fn compose_empty_node(&mut self, offset: usize, before: Option<&[St]>, pos: Option<usize>, props: Props) -> Node {
        let token = Token::Flow {
            ty: Ty::Scalar,
            offset: empty_scalar_position(offset, before, pos),
            indent: 0,
            source: "",
            end: None,
        };
        let mut node = self.compose_scalar(&token, props.tag);
        if let Some(anchor) = props.anchor {
            node.anchor = Some(anchor.source[1..].to_owned());
            if anchor.source.len() == 1 {
                self.problem();
            }
        }
        if !props.comment.is_empty() {
            node.comment = props.comment;
            node.range[2] = props.end;
        }
        node
    }

    fn compose_alias(&mut self, token: &Token) -> Node {
        let Token::Flow { offset, source, end, .. } = token else { unreachable!() };
        let name = &source[1..];
        if name.is_empty() {
            self.problem();
        }
        if name.ends_with(':') {
            // A warning.
            self.problem();
        }
        let value_end = offset + source.len();
        let (comment, end_offset) = self.resolve_end(end.as_deref(), value_end, true);
        let mut node = Node::new(Kind::Alias, [*offset, value_end, end_offset]);
        node.comment = comment;
        node
    }

    /// `ctx.directives.tagName(source)`, reporting failures.
    fn tag_name(&mut self, source: &str) -> Option<String> {
        if source == "!" {
            return Some("!".to_owned());
        }
        if !source.starts_with('!') {
            self.problem();
            return None;
        }
        if let Some(rest) = source.strip_prefix("!<") {
            let verbatim = &rest[..rest.len().saturating_sub(1)];
            if verbatim == "!" || verbatim == "!!" {
                self.problem();
                return None;
            }
            if !source.ends_with('>') {
                self.problem();
            }
            return Some(verbatim.to_owned());
        }
        let split = source.rfind('!').unwrap() + 1;
        let (handle, suffix) = source.split_at(split);
        if suffix.is_empty() {
            self.problem();
        }
        if handle == "!!" {
            return match decode_uri_component(suffix) {
                Some(decoded) => Some(format!("tag:yaml.org,2002:{decoded}")),
                None => {
                    self.problem();
                    None
                }
            };
        }
        if handle == "!" {
            return Some(source.to_owned());
        }
        self.problem();
        None
    }

    fn compose_scalar(&mut self, token: &Token, tag_token: Option<St>) -> Node {
        let resolved = match token {
            Token::BlockScalar { .. } => self.resolve_block_scalar(token),
            _ => self.resolve_flow_scalar(token),
        };
        let tag_name = tag_token.and_then(|tag| self.tag_name(tag.source));
        let tag = if let Some(name) = &tag_name {
            self.find_scalar_tag_by_name(&resolved.value, name)
        } else if matches!(token, Token::Flow { ty: Ty::Scalar, .. }) {
            [
                ScalarTag::Null,
                ScalarTag::Bool,
                ScalarTag::IntOct,
                ScalarTag::Int,
                ScalarTag::IntHex,
                ScalarTag::FloatNaN,
                ScalarTag::FloatExp,
                ScalarTag::Float,
            ]
            .into_iter()
            .find(|tag| tag.test(&resolved.value))
            .unwrap_or(ScalarTag::Str)
        } else {
            ScalarTag::Str
        };
        let value = match tag.resolve(&resolved.value) {
            Ok(value) => value,
            Err(()) => {
                self.problem();
                Value::Str(resolved.value.clone())
            }
        };
        let mut node = Node::new(Kind::Scalar { value, style: resolved.style }, resolved.range);
        node.tag = tag_name;
        node.comment = resolved.comment;
        node
    }

    fn find_scalar_tag_by_name(&mut self, value: &str, name: &str) -> ScalarTag {
        if name == "!" {
            return ScalarTag::Str;
        }
        let core = [
            ScalarTag::Str,
            ScalarTag::Null,
            ScalarTag::Bool,
            ScalarTag::IntOct,
            ScalarTag::Int,
            ScalarTag::IntHex,
            ScalarTag::FloatNaN,
            ScalarTag::FloatExp,
            ScalarTag::Float,
        ];
        if name == TAG_STR {
            return ScalarTag::Str;
        }
        if let Some(tag) = core.into_iter().find(|tag| tag.tag() == name && tag.test(value)) {
            return tag;
        }
        if let Some(tag) =
            [ScalarTag::Binary, ScalarTag::Merge, ScalarTag::Timestamp].into_iter().find(|tag| tag.tag() == name)
        {
            return tag;
        }
        // Unresolved: a warning, or an error for `str`.
        self.problem();
        ScalarTag::Str
    }

    fn resolve_flow_scalar(&mut self, token: &Token) -> Resolved {
        let Token::Flow { ty, offset, source, end, .. } = token else { unreachable!() };
        let (style, value) = match ty {
            Ty::Scalar => (Style::Plain, self.plain_value(source)),
            Ty::SingleQuotedScalar => (Style::QuoteSingle, self.single_quoted_value(source)),
            _ => (Style::QuoteDouble, self.double_quoted_value(source)),
        };
        let value_end = offset + source.len();
        let (comment, end_offset) = self.resolve_end(end.as_deref(), value_end, true);
        Resolved { value, style, comment, range: [*offset, value_end, end_offset] }
    }

    fn plain_value(&mut self, source: &str) -> String {
        if matches!(source.as_bytes().first(), Some(b'\t' | b',' | b'%' | b'|' | b'>' | b'@' | b'`')) {
            self.problem();
        }
        unfold_lines(source)
    }

    fn single_quoted_value(&mut self, source: &str) -> String {
        if !source.ends_with('\'') || source.len() == 1 {
            self.problem();
        }
        // `source.slice(1, -1)`; without the closing quote (an error) the
        // last character goes.
        let last = source.chars().next_back().map_or(0, char::len_utf8);
        let inner = if source.len() >= 1 + last { &source[1..source.len() - last] } else { "" };
        unfold_lines(inner).replace("''", "'")
    }

    fn double_quoted_value(&mut self, source: &str) -> String {
        let b = source.as_bytes();
        let mut res: Vec<u16> = Vec::new();
        let push_str = |res: &mut Vec<u16>, s: &str| res.extend(s.encode_utf16());
        let mut i = 1;
        while i + 1 < b.len() {
            // After an invalid escape (already an error), resume at a
            // character boundary.
            if !source.is_char_boundary(i) {
                i += 1;
                continue;
            }
            let ch = b[i];
            if ch == b'\r' && b.get(i + 1) == Some(&b'\n') {
                i += 1;
                continue;
            }
            if ch == b'\n' {
                let (fold, offset) = fold_newline(b, i);
                push_str(&mut res, &fold);
                i = offset;
            } else if ch == b'\\' {
                i += 1;
                let next = b.get(i).copied();
                let code = match next {
                    Some(b'0') => Some("\0"),
                    Some(b'a') => Some("\x07"),
                    Some(b'b') => Some("\x08"),
                    Some(b'e') => Some("\x1b"),
                    Some(b'f') => Some("\x0c"),
                    Some(b'n') => Some("\n"),
                    Some(b'r') => Some("\r"),
                    Some(b't') => Some("\t"),
                    Some(b'v') => Some("\x0b"),
                    Some(b'N') => Some("\u{85}"),
                    Some(b'_') => Some("\u{a0}"),
                    Some(b'L') => Some("\u{2028}"),
                    Some(b'P') => Some("\u{2029}"),
                    Some(b' ') => Some(" "),
                    Some(b'"') => Some("\""),
                    Some(b'/') => Some("/"),
                    Some(b'\\') => Some("\\"),
                    Some(b'\t') => Some("\t"),
                    _ => None,
                };
                if let Some(code) = code {
                    push_str(&mut res, code);
                } else if next == Some(b'\n') {
                    // An escaped newline is skipped; the next line is still trimmed.
                    while matches!(b.get(i + 1), Some(b' ' | b'\t')) {
                        i += 1;
                    }
                } else if next == Some(b'\r') && b.get(i + 1) == Some(&b'\n') {
                    i += 1;
                    while matches!(b.get(i + 1), Some(b' ' | b'\t')) {
                        i += 1;
                    }
                } else if matches!(next, Some(b'x' | b'u' | b'U')) {
                    let length = match next {
                        Some(b'x') => 2,
                        Some(b'u') => 4,
                        _ => 8,
                    };
                    let digits = source.get(i + 1..(i + 1 + length).min(source.len())).unwrap_or("");
                    let code = (digits.len() == length && digits.bytes().all(|c| c.is_ascii_hexdigit()))
                        .then(|| u32::from_str_radix(digits, 16).ok())
                        .flatten();
                    match code {
                        Some(code) if code <= 0x10FFFF => match char::from_u32(code) {
                            Some(c) => push_str(&mut res, c.encode_utf8(&mut [0; 4])),
                            // A lone surrogate, kept for pairing.
                            None => res.push(code as u16),
                        },
                        _ => {
                            self.problem();
                            push_str(&mut res, source.get(i - 1..(i + 1 + length).min(source.len())).unwrap_or(""));
                        }
                    }
                    i += length;
                } else {
                    self.problem();
                    push_str(&mut res, source.get(i - 1..(i + 1).min(source.len())).unwrap_or("\\"));
                }
            } else if ch == b' ' || ch == b'\t' {
                // Trailing white space is trimmed.
                let ws_start = i;
                while matches!(b.get(i + 1), Some(b' ' | b'\t')) {
                    i += 1;
                }
                let next = b.get(i + 1).copied();
                if next != Some(b'\n') && !(next == Some(b'\r') && b.get(i + 2) == Some(&b'\n')) {
                    push_str(&mut res, &source[ws_start..i + 1]);
                }
            } else {
                // One whole character.
                let len = source[i..].chars().next().map_or(1, char::len_utf8);
                push_str(&mut res, &source[i..i + len]);
                i += len - 1;
            }
            i += 1;
        }
        if !source.ends_with('"') || source.len() == 1 {
            self.problem();
        }
        String::from_utf16_lossy(&res)
    }

    fn resolve_block_scalar(&mut self, token: &Token) -> Resolved {
        let Token::BlockScalar { offset, indent: scalar_indent, props, source } = token else { unreachable!() };
        let start = *offset;
        let Some(header) = self.block_scalar_header(*offset, props) else {
            return Resolved { value: String::new(), style: Style::Plain, comment: String::new(), range: [start; 3] };
        };
        let style = if header.mode == b'>' { Style::BlockFolded } else { Style::BlockLiteral };
        let lines = if source.is_empty() { Vec::new() } else { split_lines(source) };
        // The end of the content and the start of chomping.
        let mut chomp_start = lines.len();
        for i in (0..lines.len()).rev() {
            let content = lines[i].1;
            if content.is_empty() || content == "\r" {
                chomp_start = i;
            } else {
                break;
            }
        }
        if chomp_start == 0 {
            let value = if header.chomp == Some(b'+') && !lines.is_empty() {
                "\n".repeat(1.max(lines.len() - 1))
            } else {
                String::new()
            };
            let end = start + header.length + source.len();
            return Resolved { value, style, comment: header.comment, range: [start, end, end] };
        }
        // The indentation to trim.
        let mut trim_indent = scalar_indent + header.indent;
        let mut offset = offset + header.length;
        let mut content_start = 0;
        for (i, (indent, content)) in lines.iter().enumerate().take(chomp_start) {
            if content.is_empty() || *content == "\r" {
                if header.indent == 0 && indent.len() > trim_indent {
                    trim_indent = indent.len();
                }
            } else {
                if indent.len() < trim_indent {
                    self.problem();
                }
                if header.indent == 0 {
                    trim_indent = indent.len();
                }
                content_start = i;
                if trim_indent == 0 && !self.at_root {
                    self.problem();
                }
                break;
            }
            offset += indent.len() + content.len() + 1;
        }
        // Trailing more-indented empty lines are content.
        for i in (chomp_start..lines.len()).rev() {
            if lines[i].0.len() > trim_indent {
                chomp_start = i + 1;
            }
        }
        let slice = |s: &str, from: usize| s.get(from..).unwrap_or("").to_owned();
        let mut value = String::new();
        let mut sep = "";
        let mut prev_more_indented = false;
        // Leading white space is kept.
        for line in lines.iter().take(content_start) {
            value.push_str(&slice(line.0, trim_indent));
            value.push('\n');
        }
        for &(indent, content) in lines.iter().take(chomp_start).skip(content_start) {
            offset += indent.len() + content.len() + 1;
            let content = content.strip_suffix('\r').unwrap_or(content);
            let mut indent = indent;
            if !content.is_empty() && indent.len() < trim_indent {
                self.problem();
                indent = "";
            }
            if style == Style::BlockLiteral {
                value.push_str(sep);
                value.push_str(&slice(indent, trim_indent));
                value.push_str(content);
                sep = "\n";
            } else if indent.len() > trim_indent || content.starts_with('\t') {
                // More-indented content in a folded block.
                if sep == " " {
                    sep = "\n";
                } else if !prev_more_indented && sep == "\n" {
                    sep = "\n\n";
                }
                value.push_str(sep);
                value.push_str(&slice(indent, trim_indent));
                value.push_str(content);
                sep = "\n";
                prev_more_indented = true;
            } else if content.is_empty() {
                // An empty line.
                if sep == "\n" {
                    value.push('\n');
                } else {
                    sep = "\n";
                }
            } else {
                value.push_str(sep);
                value.push_str(content);
                sep = " ";
                prev_more_indented = false;
            }
        }
        let _ = offset;
        match header.chomp {
            Some(b'-') => {}
            Some(b'+') => {
                for line in lines.iter().skip(chomp_start) {
                    value.push('\n');
                    value.push_str(&slice(line.0, trim_indent));
                }
                if !value.ends_with('\n') {
                    value.push('\n');
                }
            }
            _ => value.push('\n'),
        }
        let end = start + header.length + source.len();
        Resolved { value, style, comment: header.comment, range: [start, end, end] }
    }

    fn block_scalar_header(&mut self, offset: usize, props: &[Token]) -> Option<BlockHeader> {
        let Some(Token::Src(St { ty: Ty::BlockScalarHeader, source, .. })) = props.first() else {
            self.problem();
            return None;
        };
        let mode = source.as_bytes()[0];
        let mut indent = 0;
        let mut chomp = None;
        let mut error = false;
        for ch in source.bytes().skip(1) {
            if chomp.is_none() && (ch == b'-' || ch == b'+') {
                chomp = Some(ch);
            } else {
                let n = if ch.is_ascii_digit() { (ch - b'0') as usize } else { 0 };
                if indent == 0 && n != 0 {
                    indent = n;
                } else {
                    error = true;
                }
            }
        }
        if error {
            self.problem();
        }
        let _ = offset;
        let mut has_space = false;
        let mut comment = String::new();
        let mut length = source.len();
        for token in &props[1..] {
            match token {
                Token::Src(St { ty: Ty::Space, source, .. }) => {
                    has_space = true;
                    length += source.len();
                }
                Token::Src(St { ty: Ty::Newline, source, .. }) => length += source.len(),
                Token::Src(St { ty: Ty::Comment, source, .. }) => {
                    if !has_space {
                        self.problem();
                    }
                    length += source.len();
                    comment = source[1..].to_owned();
                }
                Token::Src(St { source, .. }) => {
                    self.problem();
                    length += source.len();
                }
                Token::Flow { source, .. } | Token::DocEnd { source, .. } => {
                    self.problem();
                    length += source.len();
                }
                _ => self.problem(),
            }
        }
        Some(BlockHeader { mode, indent, chomp, comment, length })
    }

    fn compose_collection(&mut self, token: &Token, props: &Props) -> Node {
        let tag_token = props.tag;
        let tag_name = tag_token.and_then(|tag| self.tag_name(tag.source));
        if matches!(token, Token::BlockSeq { .. }) {
            let last_prop = match (props.anchor, tag_token) {
                (Some(anchor), Some(tag)) => Some(if anchor.offset > tag.offset { anchor } else { tag }),
                (anchor, tag) => anchor.or(tag),
            };
            if let Some(last) = last_prop
                && props.newline_after_prop.is_none_or(|nl| nl.offset < last.offset)
            {
                self.problem();
            }
        }
        let is_map = match token {
            Token::BlockMap { .. } => true,
            Token::FlowColl { start, .. } => start.source == "{",
            _ => false,
        };
        let generic = |name: &str| name == "!" || (name == TAG_MAP && is_map) || (name == TAG_SEQ && !is_map);
        let mut node = match token {
            Token::BlockMap { .. } => self.resolve_block_map(token),
            Token::BlockSeq { .. } => self.resolve_block_seq(token),
            _ => self.resolve_flow_collection(token),
        };
        let Some(name) = tag_name.filter(|_| tag_token.is_some()) else { return node };
        if generic(&name) {
            node.tag = Some(if name == "!" { if is_map { TAG_MAP } else { TAG_SEQ }.to_owned() } else { name });
            return node;
        }
        // The YAML 1.1 collection tags the core schema knows.
        match (name.as_str(), is_map) {
            ("tag:yaml.org,2002:set", true) => {
                if let Kind::Map { items, .. } = &node.kind {
                    let all_null = items.iter().all(|pair| match &pair.value {
                        None => true,
                        Some(value) => {
                            matches!(value.kind, Kind::Scalar { value: Value::Null, .. })
                                && value.comment_before.is_empty()
                                && value.comment.is_empty()
                                && value.tag.is_none()
                        }
                    });
                    if !all_null {
                        self.problem();
                    }
                }
            }
            ("tag:yaml.org,2002:omap" | "tag:yaml.org,2002:pairs", false) => {
                if let Kind::Seq { items } = &node.kind {
                    let mut seen: Vec<Value> = Vec::new();
                    for item in items {
                        let key = match &item.kind {
                            Kind::Map { items, .. } => {
                                if items.len() > 1 {
                                    self.problem();
                                }
                                items.first().map(|pair| &pair.key)
                            }
                            _ => Some(item),
                        };
                        if name.ends_with("omap")
                            && let Some(Node { kind: Kind::Scalar { value, .. }, .. }) = key
                        {
                            let same = |a: &Value, b: &Value| a.strict_eq(b) || matches!((a, b), (Value::Num(x), Value::Num(y)) if x.is_nan() && y.is_nan());
                            if seen.iter().any(|seen| same(seen, value)) {
                                self.problem();
                            } else {
                                seen.push(value.clone());
                            }
                        }
                    }
                }
            }
            _ => {
                // BAD_COLLECTION_TYPE or an unresolved tag: warnings.
                self.problem();
            }
        }
        node.tag = Some(name);
        node
    }

    fn resolve_block_map(&mut self, token: &Token) -> Node {
        let Token::BlockMap { offset: bm_offset, indent: bm_indent, items } = token else { unreachable!() };
        let (bm_offset, bm_indent) = (*bm_offset, *bm_indent);
        self.at_root = false;
        let mut pairs: Vec<Pair> = Vec::new();
        let mut map_comment = String::new();
        let mut offset = bm_offset;
        let mut comment_end: Option<usize> = None;
        for item in items {
            let Item { start, key, sep, value, .. } = item;
            let next = match key {
                Some(key) => Next::token(Some(key)),
                None => Next::src(sep.as_ref().and_then(|sep| sep.first())),
            };
            let key_props = self.resolve_props(start, None, Ty::ExplicitKeyInd, next, offset, bm_indent, true);
            let implicit_key = key_props.found.is_none();
            if implicit_key {
                if let Some(key) = key {
                    if matches!(**key, Token::BlockSeq { .. }) {
                        self.problem();
                    } else if key.indent().is_some_and(|indent| indent != bm_indent) {
                        self.problem();
                    }
                }
                if key_props.anchor.is_none() && key_props.tag.is_none() && sep.is_none() {
                    comment_end = Some(key_props.end);
                    if !key_props.comment.is_empty() {
                        if !map_comment.is_empty() {
                            map_comment.push('\n');
                        }
                        map_comment.push_str(&key_props.comment);
                    }
                    continue;
                }
                if key_props.newline_after_prop.is_some() || contains_newline(key.as_deref()) {
                    self.problem();
                }
            } else if key_props.found.is_some_and(|found| found.indent != bm_indent) {
                self.problem();
            }
            // The key.
            self.at_key = true;
            let key_start = key_props.end;
            let key_props_start = key_props.start;
            let key_node = match key {
                Some(key) => self.compose_node(key, key_props),
                None => self.compose_empty_node(key_start, Some(start), None, key_props),
            };
            self.at_key = false;
            if pairs.iter().any(|pair| map_key_eq(&pair.key, &key_node)) {
                self.problem();
            }
            // The value.
            let value_props = self.resolve_props(
                sep.as_deref().unwrap_or(&[]),
                None,
                Ty::MapValueInd,
                Next::token(value.as_deref()),
                key_node.range[2],
                bm_indent,
                key.as_deref().is_none_or(|key| matches!(key, Token::BlockScalar { .. })),
            );
            offset = value_props.end;
            if let Some(found) = value_props.found {
                if implicit_key {
                    if matches!(value.as_deref(), Some(Token::BlockMap { .. })) && !value_props.has_newline {
                        self.problem();
                    }
                    if key_props_start + 1024 < found.offset
                        && crate::text::utf16_len(&self.src[key_props_start..found.offset]) > 1024
                    {
                        self.problem();
                    }
                }
                let value_node = match value {
                    Some(value) => self.compose_node(value, value_props),
                    None => {
                        let at = offset;
                        self.compose_empty_node(at, sep.as_deref(), None, value_props)
                    }
                };
                offset = value_node.range[2];
                pairs.push(Pair { key: key_node, value: Some(value_node) });
            } else {
                // A key with no value.
                if implicit_key {
                    self.problem();
                }
                let mut key_node = key_node;
                if !value_props.comment.is_empty() {
                    if !key_node.comment.is_empty() {
                        key_node.comment.push('\n');
                    }
                    key_node.comment.push_str(&value_props.comment);
                }
                pairs.push(Pair { key: key_node, value: None });
            }
        }
        if let Some(end) = comment_end
            && end != 0
            && end < offset
        {
            self.problem();
        }
        let mut node = Node::new(Kind::Map { flow: false, items: pairs }, [bm_offset, offset, comment_end.unwrap_or(offset)]);
        node.comment = map_comment;
        node
    }

    fn resolve_block_seq(&mut self, token: &Token) -> Node {
        let Token::BlockSeq { offset: bs_offset, indent: bs_indent, items } = token else { unreachable!() };
        self.at_root = false;
        self.at_key = false;
        let mut nodes = Vec::new();
        let mut seq_comment = String::new();
        let mut offset = *bs_offset;
        let mut comment_end: Option<usize> = None;
        for item in items {
            let props = self.resolve_props(
                &item.start,
                None,
                Ty::SeqItemInd,
                Next::token(item.value.as_deref()),
                offset,
                *bs_indent,
                true,
            );
            if props.found.is_none() {
                if props.anchor.is_some() || props.tag.is_some() || item.value.is_some() {
                    self.problem();
                } else {
                    comment_end = Some(props.end);
                    if !props.comment.is_empty() {
                        seq_comment = props.comment.clone();
                    }
                    continue;
                }
            }
            let node = match &item.value {
                Some(value) => self.compose_node(value, props),
                None => {
                    let at = props.end;
                    self.compose_empty_node(at, Some(&item.start), None, props)
                }
            };
            offset = node.range[2];
            nodes.push(node);
        }
        let mut node = Node::new(Kind::Seq { items: nodes }, [*bs_offset, offset, comment_end.unwrap_or(offset)]);
        node.comment = seq_comment;
        node
    }

    fn resolve_flow_collection(&mut self, token: &Token) -> Node {
        let Token::FlowColl { offset: fc_offset, indent: fc_indent, start: fc_start, items, end: fc_end } = token else {
            unreachable!()
        };
        let is_map = fc_start.source == "{";
        let fc_name = if is_map { "flow map" } else { "flow sequence" };
        let at_root = self.at_root;
        self.at_root = false;
        self.at_key = false;
        let mut coll_comment = String::new();
        let mut map_items: Vec<Pair> = Vec::new();
        let mut seq_items: Vec<Node> = Vec::new();
        let mut offset = fc_offset + fc_start.source.len();
        for (i, item) in items.iter().enumerate() {
            let Item { start, key, sep, value, .. } = item;
            let next = match key {
                Some(key) => Next::token(Some(key)),
                None => Next::src(sep.as_ref().and_then(|sep| sep.first())),
            };
            let mut props = self.resolve_props(start, Some(fc_name), Ty::ExplicitKeyInd, next, offset, *fc_indent, false);
            if props.found.is_none() {
                if props.anchor.is_none() && props.tag.is_none() && sep.is_none() && value.is_none() {
                    if i == 0 && props.comma.is_some() {
                        self.problem();
                    } else if i + 1 < items.len() {
                        self.problem();
                    }
                    if !props.comment.is_empty() {
                        if !coll_comment.is_empty() {
                            coll_comment.push('\n');
                        }
                        coll_comment.push_str(&props.comment);
                    }
                    offset = props.end;
                    continue;
                }
                if !is_map && contains_newline(key.as_deref()) {
                    self.problem();
                }
            }
            if i == 0 {
                if props.comma.is_some() {
                    self.problem();
                }
            } else {
                if props.comma.is_none() {
                    self.problem();
                }
                if !props.comment.is_empty() {
                    let mut prev_item_comment = "";
                    for st in start {
                        match st.ty {
                            Ty::Comma | Ty::Space => {}
                            Ty::Comment => {
                                prev_item_comment = &st.source[1..];
                                break;
                            }
                            _ => break,
                        }
                    }
                    if !prev_item_comment.is_empty() {
                        // The previous item: a pair's value or key; in a
                        // sequence, the node (a pair there is a one-pair map).
                        let prev = if is_map {
                            map_items.last_mut().map(|pair| match &mut pair.value {
                                Some(value) => value,
                                None => &mut pair.key,
                            })
                        } else {
                            seq_items.last_mut()
                        };
                        match prev {
                            Some(prev) => {
                                if !prev.comment.is_empty() {
                                    prev.comment.push('\n');
                                }
                                prev.comment.push_str(prev_item_comment);
                            }
                            // `prev.comment` of undefined: the library throws.
                            None => self.threw = true,
                        }
                        let cut = (prev_item_comment.len() + 1).min(props.comment.len());
                        props.comment = props.comment[cut..].to_owned();
                    }
                }
            }
            if !is_map && sep.is_none() && props.found.is_none() {
                // A value in a sequence.
                let value_node = match value {
                    Some(value) => self.compose_node(value, props),
                    None => {
                        let at = props.end;
                        self.compose_empty_node(at, None, None, props)
                    }
                };
                offset = value_node.range[2];
                if matches!(value.as_deref(), Some(Token::BlockMap { .. } | Token::BlockSeq { .. })) {
                    self.problem();
                }
                seq_items.push(value_node);
            } else {
                // A key and value pair.
                self.at_key = true;
                let key_start = props.end;
                let props_start = props.start;
                let props_found = props.found.is_some();
                let key_node = match key {
                    Some(key) => self.compose_node(key, props),
                    None => self.compose_empty_node(key_start, Some(start), None, props),
                };
                if matches!(key.as_deref(), Some(Token::BlockMap { .. } | Token::BlockSeq { .. })) {
                    self.problem();
                }
                self.at_key = false;
                let value_props = self.resolve_props(
                    sep.as_deref().unwrap_or(&[]),
                    Some(fc_name),
                    Ty::MapValueInd,
                    Next::token(value.as_deref()),
                    key_node.range[2],
                    *fc_indent,
                    false,
                );
                if let Some(found) = value_props.found {
                    if !is_map && !props_found {
                        if let Some(sep) = sep {
                            for st in sep {
                                if st.offset == found.offset && st.ty == found.ty {
                                    break;
                                }
                                if st.ty == Ty::Newline {
                                    self.problem();
                                    break;
                                }
                            }
                        }
                        if props_start + 1024 < found.offset
                            && crate::text::utf16_len(&self.src[props_start..found.offset]) > 1024
                        {
                            self.problem();
                        }
                    }
                } else if value.is_some() {
                    // Missing , or : between items.
                    self.problem();
                }
                let value_end = value_props.end;
                let value_comment = value_props.comment.clone();
                let value_node = match value {
                    Some(value) => Some(self.compose_node(value, value_props)),
                    None if value_props.found.is_some() => Some(self.compose_empty_node(value_end, sep.as_deref(), None, value_props)),
                    None => None,
                };
                let mut key_node = key_node;
                if value_node.is_some() {
                    if matches!(value.as_deref(), Some(Token::BlockMap { .. } | Token::BlockSeq { .. })) {
                        self.problem();
                    }
                } else if !value_comment.is_empty() {
                    if !key_node.comment.is_empty() {
                        key_node.comment.push('\n');
                    }
                    key_node.comment.push_str(&value_comment);
                }
                offset = value_node.as_ref().map_or(value_end, |node| node.range[2]);
                if is_map {
                    if map_items.iter().any(|pair| map_key_eq(&pair.key, &key_node)) {
                        self.problem();
                    }
                    map_items.push(Pair { key: key_node, value: value_node });
                } else {
                    let end_range = value_node.as_ref().unwrap_or(&key_node).range;
                    let range = [key_node.range[0], end_range[1], end_range[2]];
                    seq_items.push(Node::new(
                        Kind::Map { flow: true, items: vec![Pair { key: key_node, value: value_node }] },
                        range,
                    ));
                }
            }
        }
        let expected_end = if is_map { "}" } else { "]" };
        let mut ce_pos = offset;
        let mut ee: Vec<St> = fc_end.get(1..).map(<[St]>::to_vec).unwrap_or_default();
        match fc_end.first() {
            Some(ce) if ce.source == expected_end => ce_pos = ce.offset + ce.source.len(),
            ce => {
                let _ = at_root;
                self.problem();
                if let Some(ce) = ce
                    && ce.source.len() != 1
                {
                    ee.insert(0, *ce);
                }
            }
        }
        let range = if ee.is_empty() {
            [*fc_offset, ce_pos, ce_pos]
        } else {
            let (comment, end) = self.resolve_end(Some(&ee), ce_pos, true);
            if !comment.is_empty() {
                if !coll_comment.is_empty() {
                    coll_comment.push('\n');
                }
                coll_comment.push_str(&comment);
            }
            [*fc_offset, ce_pos, end]
        };
        let kind = if is_map { Kind::Map { flow: true, items: map_items } } else { Kind::Seq { items: seq_items } };
        let mut node = Node::new(kind, range);
        node.comment = coll_comment;
        node
    }
}

struct BlockHeader {
    mode: u8,
    indent: usize,
    chomp: Option<u8>,
    comment: String,
    length: usize,
}

/// `mapIncludes`: `a === b || (isScalar(a) && isScalar(b) && a.value === b.value)`.
fn map_key_eq(a: &Node, b: &Node) -> bool {
    match (&a.kind, &b.kind) {
        (Kind::Scalar { value: a, .. }, Kind::Scalar { value: b, .. }) => a.strict_eq(b),
        _ => false,
    }
}

/// `containsNewline(key)`.
fn contains_newline(key: Option<&Token>) -> bool {
    let Some(key) = key else { return false };
    match key {
        Token::Flow { source, end, .. } => {
            source.contains('\n') || end.as_ref().is_some_and(|end| end.iter().any(|st| st.ty == Ty::Newline))
        }
        Token::FlowColl { items, .. } => items.iter().any(|it| {
            it.start.iter().any(|st| st.ty == Ty::Newline)
                || it.sep.as_ref().is_some_and(|sep| sep.iter().any(|st| st.ty == Ty::Newline))
                || contains_newline(it.key.as_deref())
                || contains_newline(it.value.as_deref())
        }),
        _ => true,
    }
}

/// `emptyScalarPosition(offset, before, pos)`.
fn empty_scalar_position(mut offset: usize, before: Option<&[St]>, pos: Option<usize>) -> usize {
    let Some(before) = before else { return offset };
    let pos = pos.unwrap_or(before.len());
    let mut i = pos as isize - 1;
    while i >= 0 {
        let st = &before[i as usize];
        if matches!(st.ty, Ty::Space | Ty::Comment | Ty::Newline) {
            offset = offset.saturating_sub(st.source.len());
            i -= 1;
            continue;
        }
        // Technically just after the last non-empty token; placed after any
        // white space.
        let mut j = (i + 1) as usize;
        while let Some(st) = before.get(j).filter(|st| st.ty == Ty::Space) {
            offset += st.source.len();
            j += 1;
        }
        break;
    }
    offset
}

/// `unfoldLines(source)`: plain and single-quoted line folding.
fn unfold_lines(source: &str) -> String {
    let trim_end = |s: &str| s.trim_end_matches([' ', '\t']).to_owned();
    let trim_both = |s: &str| s.trim_matches([' ', '\t']).to_owned();
    // `(.*?)\r?\n`, sticky: each line up to a newline, without one `\r`.
    let mut pos = 0;
    let next_line = |pos: &mut usize| -> Option<String> {
        let rest = &source[*pos..];
        let nl = rest.find('\n')?;
        let line = &rest[..nl];
        *pos += nl + 1;
        Some(line.strip_suffix('\r').unwrap_or(line).to_owned())
    };
    let Some(first) = next_line(&mut pos) else { return source.to_owned() };
    let mut res = trim_end(&first);
    let mut sep = " ";
    while let Some(line) = next_line(&mut pos) {
        let lm = trim_both(&line);
        if lm.is_empty() {
            if sep == "\n" {
                res.push_str(sep);
            } else {
                sep = "\n";
            }
        } else {
            res.push_str(sep);
            res.push_str(&lm);
            sep = " ";
        }
    }
    res.push_str(sep);
    res.push_str(source[pos..].trim_start_matches([' ', '\t']));
    res
}

/// `foldNewline(source, offset)`: a newline folds to a space, several to
/// one fewer newlines.
fn fold_newline(b: &[u8], mut offset: usize) -> (String, usize) {
    let mut fold = String::new();
    let mut ch = b.get(offset + 1).copied();
    while matches!(ch, Some(b' ' | b'\t' | b'\n' | b'\r')) {
        if ch == Some(b'\r') && b.get(offset + 2) != Some(&b'\n') {
            break;
        }
        if ch == Some(b'\n') {
            fold.push('\n');
        }
        offset += 1;
        ch = b.get(offset + 1).copied();
    }
    if fold.is_empty() {
        fold.push(' ');
    }
    (fold, offset)
}

/// `splitLines(source)`: `[indent, content]` per line.
fn split_lines(source: &str) -> Vec<(&str, &str)> {
    // `source.split(/\n( *)/)`.
    let mut parts: Vec<&str> = Vec::new();
    let b = source.as_bytes();
    let mut last = 0;
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\n' {
            parts.push(&source[last..i]);
            let mut j = i + 1;
            while j < b.len() && b[j] == b' ' {
                j += 1;
            }
            parts.push(&source[i + 1..j]);
            last = j;
            i = j;
        } else {
            i += 1;
        }
    }
    parts.push(&source[last..]);
    let first = parts[0];
    let spaces = first.len() - first.trim_start_matches(' ').len();
    let mut lines = vec![(&first[..spaces], &first[spaces..])];
    let mut k = 1;
    while k + 1 < parts.len() + 1 && k < parts.len() {
        lines.push((parts[k], parts.get(k + 1).copied().unwrap_or("")));
        k += 2;
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn top(src: &str) -> Document {
        parse_document(src)
    }

    #[test]
    fn lexes_like_the_library() {
        assert_eq!(
            lex("a: 1\nb: [x, 'y']\n"),
            [DOCUMENT, SCALAR, "a", ":", " ", SCALAR, "1", "\n", SCALAR, "b", ":", " ", "[", SCALAR, "x", ",", " ", "'y'", "]", "\n"]
        );
        assert_eq!(lex("t: |\n  x\n"), [DOCUMENT, SCALAR, "t", ":", " ", "|", "\n", SCALAR, "  x\n"]);
    }

    #[test]
    fn composes_a_map() {
        let doc = top("type: lesson\ntags: [a, b]\nn: 3\n");
        assert!(!doc.problems);
        let Some(Node { kind: Kind::Map { flow: false, items }, .. }) = doc.contents else { panic!() };
        assert_eq!(items.len(), 3);
        assert!(matches!(&items[0].value.as_ref().unwrap().kind, Kind::Scalar { value: Value::Str(s), .. } if s == "lesson"));
        assert_eq!(items[0].value.as_ref().unwrap().range, [6, 12, 13]);
        assert!(matches!(&items[2].value.as_ref().unwrap().kind, Kind::Scalar { value: Value::Num(n), .. } if *n == 3.));
    }

    #[test]
    fn reports_problems() {
        for src in ["a: [oops\n", "a: 1\na: 2\n", "a: b: c\n", "a: !foo x\n", "- a\n- b\n"] {
            let doc = top(src);
            let map = matches!(doc.contents, Some(Node { kind: Kind::Map { .. }, .. }));
            assert!(doc.problems || !map, "{src:?}");
        }
    }
}
