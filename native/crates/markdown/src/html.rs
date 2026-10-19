//! Hand-written equivalents of the HTML regexes in
//! `@lezer/markdown/src/markdown.ts`: `HTMLBlockStyle` (block starts and
//! ends, used by `isHTMLBlock` and the `HTMLBlock` parser) and the inline
//! `HTMLTag` parser's autolink, comment, processing-instruction and tag
//! patterns. Each matcher notes the regex it mirrors; the regexes have no
//! ambiguous backtracking, so a single forward scan gives the same result.
//! `\s` is JavaScript's whitespace (see `chars.rs`), `\w` is ASCII.

use crate::chars::{is_js_whitespace, is_word, js_ws_len_at, skip_js_ws};

const BLOCK_TAGS: &[&[u8]] = &[
    b"address",
    b"article",
    b"aside",
    b"base",
    b"basefont",
    b"blockquote",
    b"body",
    b"caption",
    b"center",
    b"col",
    b"colgroup",
    b"dd",
    b"details",
    b"dialog",
    b"dir",
    b"div",
    b"dl",
    b"dt",
    b"fieldset",
    b"figcaption",
    b"figure",
    b"footer",
    b"form",
    b"frame",
    b"frameset",
    b"h1",
    b"h2",
    b"h3",
    b"h4",
    b"h5",
    b"h6",
    b"head",
    b"header",
    b"hr",
    b"html",
    b"iframe",
    b"legend",
    b"li",
    b"link",
    b"main",
    b"menu",
    b"menuitem",
    b"nav",
    b"noframes",
    b"ol",
    b"optgroup",
    b"option",
    b"p",
    b"param",
    b"section",
    b"source",
    b"summary",
    b"table",
    b"tbody",
    b"td",
    b"tfoot",
    b"th",
    b"thead",
    b"title",
    b"tr",
    b"track",
    b"ul",
];

const RAW_TAGS: &[&[u8]] = &[b"script", b"pre", b"style"];

#[inline]
fn at(s: &[u8], i: usize) -> i32 {
    s.get(i).map_or(-1, |&b| b as i32)
}

fn alnum_run(s: &[u8], i: usize) -> usize {
    let mut j = i;
    while j < s.len() && s[j].is_ascii_alphanumeric() {
        j += 1;
    }
    j
}

fn in_list_ci(word: &[u8], list: &[&[u8]]) -> bool {
    list.iter().any(|w| w.eq_ignore_ascii_case(word))
}

/// The end condition of an HTML block (`HTMLBlockStyle[type][1]`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HtmlEnd {
    /// `/<\/(?:script|pre|style)>/i`
    RawClose,
    /// `CommentEnd`, `/-->/`
    Comment,
    /// `ProcessingEnd`, `/\?>/`
    Processing,
    /// `/>/`
    Gt,
    /// `/\]\]>/`
    Cdata,
    /// `EmptyLine`, `/^[ \t]*$/`
    EmptyLine,
}

pub(crate) const HTML_BLOCK_ENDS: [HtmlEnd; 7] = [
    HtmlEnd::RawClose,
    HtmlEnd::Comment,
    HtmlEnd::Processing,
    HtmlEnd::Gt,
    HtmlEnd::Cdata,
    HtmlEnd::EmptyLine,
    HtmlEnd::EmptyLine,
];

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

impl HtmlEnd {
    /// `end.test(line.text)`.
    pub(crate) fn test(self, line: &[u8]) -> bool {
        match self {
            HtmlEnd::RawClose => {
                let mut i = 0;
                while i + 1 < line.len() {
                    if line[i] == b'<' && line[i + 1] == b'/' {
                        let j = alnum_run(line, i + 2);
                        if in_list_ci(&line[i + 2..j], RAW_TAGS) && at(line, j) == b'>' as i32 {
                            return true;
                        }
                    }
                    i += 1;
                }
                false
            }
            HtmlEnd::Comment => contains(line, b"-->"),
            HtmlEnd::Processing => contains(line, b"?>"),
            HtmlEnd::Gt => line.contains(&b'>'),
            HtmlEnd::Cdata => contains(line, b"]]>"),
            HtmlEnd::EmptyLine => line.iter().all(|&b| b == b' ' || b == b'\t'),
        }
    }
}

/// `isHTMLBlock`'s scan of `HTMLBlockStyle`: the index of the first block
/// style whose start regex matches `rest` (which begins with `<`), checking
/// only the first `count` styles.
pub(crate) fn html_block_start(rest: &[u8], count: usize) -> Option<usize> {
    // The start regexes begin with `^\s*<`; `rest` already starts at `<`.
    (0..count).find(|&style| match style {
        // /^<(?:script|pre|style)(?:\s|>|$)/i
        0 => {
            let j = alnum_run(rest, 1);
            in_list_ci(&rest[1..j], RAW_TAGS)
                && (j == rest.len() || rest[j] == b'>' || js_ws_len_at(rest, j) > 0)
        }
        1 => rest.starts_with(b"<!--"),
        2 => rest.starts_with(b"<?"),
        // /^\s*<![A-Z]/ (case-sensitive)
        3 => rest.len() > 2 && rest[1] == b'!' && rest[2].is_ascii_uppercase(),
        4 => rest.starts_with(b"<![CDATA["),
        // /^\s*<\/?(?:address|...)(?:\s|\/?>|$)/i
        5 => {
            let start = if at(rest, 1) == b'/' as i32 { 2 } else { 1 };
            let j = alnum_run(rest, start);
            in_list_ci(&rest[start..j], BLOCK_TAGS)
                && (j == rest.len()
                    || rest[j] == b'>'
                    || (rest[j] == b'/' && at(rest, j + 1) == b'>' as i32)
                    || js_ws_len_at(rest, j) > 0)
        }
        // /^\s*(?:<\/[a-z][\w-]*\s*>|<[a-z][\w-]*(\s+[a-z:_][\w-.]*(?:\s*=\s*(?:[^\s"'=<>`]+|'[^']*'|"[^"]*"))?)*\s*>)\s*$/i
        6 => {
            let end = if at(rest, 1) == b'/' as i32 {
                close_tag_body(rest, 2, false)
            } else {
                open_tag_body(rest, 1, false, false)
            };
            match end {
                Some(e) => skip_js_ws(rest, e) == rest.len(),
                None => false,
            }
        }
        _ => false,
    })
}

#[inline]
fn tag_name_end(s: &[u8], i: usize) -> Option<usize> {
    // [a-zA-Z][\w-]*
    if i < s.len() && s[i].is_ascii_alphabetic() {
        let mut j = i + 1;
        while j < s.len() && (is_word(s[j]) || s[j] == b'-') {
            j += 1;
        }
        Some(j)
    } else {
        None
    }
}

/// `[a-zA-Z][\w-]*\s*>` after `</` (with `\s*` before the name when `lead_ws`).
fn close_tag_body(s: &[u8], i: usize, lead_ws: bool) -> Option<usize> {
    let i = if lead_ws { skip_js_ws(s, i) } else { i };
    let j = skip_js_ws(s, tag_name_end(s, i)?);
    (at(s, j) == b'>' as i32).then_some(j + 1)
}

/// An open tag after `<`: `[a-zA-Z][\w-]*(\s+ATTR(?:\s*=\s*VALUE)?)*\s*(\/\s*)?>`.
/// `inline` selects the inline variant: a `:` may follow an attribute name's
/// first character and `/` may precede `>`.
fn open_tag_body(s: &[u8], i: usize, inline: bool, lead_ws: bool) -> Option<usize> {
    let i = if lead_ws { skip_js_ws(s, i) } else { i };
    let mut i = tag_name_end(s, i)?;
    loop {
        let j = skip_js_ws(s, i);
        if j == i || j >= s.len() {
            break;
        }
        let first = s[j];
        if !(first.is_ascii_alphabetic() || first == b':' || first == b'_') {
            break;
        }
        let mut k = j + 1;
        while k < s.len()
            && (is_word(s[k]) || s[k] == b'-' || s[k] == b'.' || (inline && s[k] == b':'))
        {
            k += 1;
        }
        i = k;
        // (?:\s*=\s*(?:[^\s"'=<>`]+|'[^']*'|"[^"]*"))?
        let eq = skip_js_ws(s, k);
        if at(s, eq) == b'=' as i32 {
            let v = skip_js_ws(s, eq + 1);
            if let Some(end) = attr_value_end(s, v) {
                i = end;
            }
        }
    }
    let mut j = skip_js_ws(s, i);
    if inline && at(s, j) == b'/' as i32 {
        j = skip_js_ws(s, j + 1);
    }
    (at(s, j) == b'>' as i32).then_some(j + 1)
}

fn attr_value_end(s: &[u8], v: usize) -> Option<usize> {
    let q = at(s, v);
    if q == b'\'' as i32 || q == b'"' as i32 {
        let close = s[v + 1..].iter().position(|&b| b as i32 == q)?;
        return Some(v + 1 + close + 1);
    }
    let mut k = v;
    while k < s.len() {
        let b = s[k];
        if matches!(b, b'"' | b'\'' | b'=' | b'<' | b'>' | b'`') {
            break;
        }
        if b < 0x80 {
            if b == b' ' || (9..=13).contains(&b) {
                break;
            }
            k += 1;
        } else {
            let (c, len) = crate::chars::decode_at(s, k);
            if is_js_whitespace(c) {
                break;
            }
            k += len;
        }
    }
    (k > v).then_some(k)
}

/// The inline `HTMLTag` parser's patterns, applied to `after`, the text
/// following `<`. Returns the node kind and the match length in `after`.
pub(crate) enum InlineHtml {
    Autolink(usize),
    Comment(usize),
    ProcessingInstruction(usize),
    Tag(usize),
}

pub(crate) fn inline_html(after: &[u8]) -> Option<InlineHtml> {
    if let Some(len) = autolink_url(after) {
        return Some(InlineHtml::Autolink(len));
    }
    // /^!--[^>](?:-[^-]|[^-])*?-->/i
    if after.starts_with(b"!--") && after.len() > 3 && after[3] != b'>' {
        let mut i = 4;
        loop {
            if after[i..].starts_with(b"-->") {
                return Some(InlineHtml::Comment(i + 3));
            }
            if i >= after.len() {
                break;
            }
            if after[i] == b'-' {
                if i + 1 < after.len() && after[i + 1] != b'-' {
                    i += 2;
                } else {
                    break;
                }
            } else {
                i += 1;
            }
        }
    }
    // /^\?[^]*?\?>/
    if after.first() == Some(&b'?')
        && let Some(p) = after[1..].windows(2).position(|w| w == b"?>")
    {
        return Some(InlineHtml::ProcessingInstruction(1 + p + 2));
    }
    // /^(?:![A-Z][^]*?>|!\[CDATA\[[^]*?\]\]>|\/\s*[a-zA-Z][\w-]*\s*>|\s*[a-zA-Z][\w-]*(ATTR)*\s*(\/\s*)?>)/
    let first = *after.first()?;
    let end = if first == b'!' {
        if after.len() > 1 && after[1].is_ascii_uppercase() {
            after[2..]
                .iter()
                .position(|&b| b == b'>')
                .map(|p| 2 + p + 1)
        } else if after.starts_with(b"![CDATA[") {
            after[8..]
                .windows(3)
                .position(|w| w == b"]]>")
                .map(|p| 8 + p + 3)
        } else {
            None
        }
    } else if first == b'/' {
        close_tag_body(after, 1, true)
    } else {
        open_tag_body(after, 0, true, true)
    };
    end.map(InlineHtml::Tag)
}

/// `/^(?:[a-z][-\w+.]+:[^\s>]+|[a-z\d.!#$%&'*+/=?^_`{|}~-]+@[a-z\d](?:[a-z\d-]{0,61}[a-z\d])?(?:\.[a-z\d](?:[a-z\d-]{0,61}[a-z\d])?)*)>/i`,
/// returning the match length (including the closing `>`).
fn autolink_url(s: &[u8]) -> Option<usize> {
    // Scheme form.
    if !s.is_empty() && s[0].is_ascii_alphabetic() {
        let mut i = 1;
        while i < s.len() && (is_word(s[i]) || matches!(s[i], b'-' | b'+' | b'.')) {
            i += 1;
        }
        if i >= 2 && at(s, i) == b':' as i32 {
            let start = i + 1;
            let mut j = start;
            while j < s.len() && s[j] != b'>' {
                let b = s[j];
                if b < 0x80 {
                    if b == b' ' || (9..=13).contains(&b) {
                        break;
                    }
                    j += 1;
                } else {
                    let (c, len) = crate::chars::decode_at(s, j);
                    if is_js_whitespace(c) {
                        break;
                    }
                    j += len;
                }
            }
            if j > start && at(s, j) == b'>' as i32 {
                return Some(j + 1);
            }
        }
    }
    // Email form.
    let local = |b: u8| b.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&b);
    let mut i = 0;
    while i < s.len() && local(s[i]) {
        i += 1;
    }
    if i == 0 || at(s, i) != b'@' as i32 {
        return None;
    }
    i += 1;
    loop {
        // A label: the whole [a-z\d-] run, 1..=63 long, alphanumeric at both ends.
        let start = i;
        while i < s.len() && (s[i].is_ascii_alphanumeric() || s[i] == b'-') {
            i += 1;
        }
        let label = &s[start..i];
        if label.is_empty()
            || label.len() > 63
            || label[0] == b'-'
            || label[label.len() - 1] == b'-'
        {
            return None;
        }
        match at(s, i) {
            c if c == b'>' as i32 => return Some(i + 1),
            c if c == b'.' as i32 => i += 1,
            _ => return None,
        }
    }
}
