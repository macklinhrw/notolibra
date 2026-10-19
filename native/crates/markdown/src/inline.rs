//! Inline parsing. Ports `InlineContext`, `DefaultInline`, `finishLink`,
//! `parseURL`, `parseLinkTitle`, `parseLinkLabel` and
//! `MarkdownParser.parseInline` from `@lezer/markdown/src/markdown.ts`, the
//! inline parsers of `src/extension.ts` (Strikethrough, Autolink,
//! Subscript, Superscript, Emoji), and the editor's own inline extensions:
//! `src/notes/highlight-syntax.ts` (Highlight) and `src/math/syntax.ts`
//! (InlineMath).
//!
//! The configuration is fixed. The resulting parser order, from
//! `configure()`'s `before`/`after` placement, is:
//! Math, Escape, Entity, InlineCode, HTMLTag, Emphasis, Strikethrough,
//! HardBreak, Link, Image, Autolink, Subscript, Superscript, Emoji,
//! Highlight, LinkEnd. (Extensions without a position go before the last
//! parser, LinkEnd.) Since every parser but Autolink first tests the
//! current character, `parse_inline` dispatches on it and runs only the
//! parsers that can match, in that order.
//!
//! Positions are document byte offsets. The JS compares UTF-16 code units
//! with ASCII values, which UTF-8 bytes reproduce; the places where it looks
//! at a non-ASCII character (`slice(pos, pos + 1)` tested by a regex) use
//! `chars::unit_at`/`unit_before`.

use crate::chars::{is_js_whitespace, is_punctuation, is_word, space, unit_at, unit_before};
use crate::element::{Element, elt, elt_with};
use crate::html::{InlineHtml, inline_html};
use crate::tree::NodeKind;

/// `DelimiterType` objects: `EmphasisUnderscore`, `EmphasisAsterisk`,
/// `LinkStart`, `ImageStart`, `StrikethroughDelim` and highlight-syntax.ts's
/// `delimiter`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DelimType {
    EmphasisUnderscore,
    EmphasisAsterisk,
    LinkStart,
    ImageStart,
    Strikethrough,
    Highlight,
}

impl DelimType {
    /// `type.resolve` and `type.mark`.
    fn resolve(self) -> Option<(NodeKind, NodeKind)> {
        match self {
            DelimType::EmphasisUnderscore | DelimType::EmphasisAsterisk => {
                Some((NodeKind::Emphasis, NodeKind::EmphasisMark))
            }
            DelimType::Strikethrough => {
                Some((NodeKind::Strikethrough, NodeKind::StrikethroughMark))
            }
            DelimType::Highlight => Some((NodeKind::Highlight, NodeKind::HighlightMark)),
            DelimType::LinkStart | DelimType::ImageStart => None,
        }
    }

    fn is_emphasis(self) -> bool {
        matches!(
            self,
            DelimType::EmphasisUnderscore | DelimType::EmphasisAsterisk
        )
    }

    fn is_link_start(self) -> bool {
        matches!(self, DelimType::LinkStart | DelimType::ImageStart)
    }
}

// `Mark` in markdown.ts.
const OPEN: u8 = 1;
const CLOSE: u8 = 2;

/// `InlineDelimiter`.
#[derive(Clone, Copy, Debug)]
struct Delim {
    ty: DelimType,
    from: usize,
    to: usize,
    side: u8,
}

/// An entry in `InlineContext.parts`.
#[derive(Debug)]
enum Part {
    Elt(Element),
    Delim(Delim),
    Empty,
}

/// `Escapable` in markdown.ts.
const ESCAPABLE: &[u8] = b"!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";

/// `InlineContext`: one inline section's text and its pending parts.
pub(crate) struct InlineContext<'t> {
    text: &'t [u8],
    offset: usize,
    end: usize,
    parts: Vec<Part>,
    /// `crate::parse_micromark`'s departures.
    mode: crate::Mode<'t>,
}

/// `MarkdownParser.parseInline`, in a `mode`: with `plain`, CommonMark's inline parsers
/// alone (`@lezer/markdown`'s base `parser`); with `defined`, a reference
/// link or image exists only if its label is defined, as in micromark.
pub(crate) fn parse_inline_with<'t>(text: &'t [u8], offset: usize, mode: crate::Mode<'t>) -> Vec<Element> {
    let mut cx = InlineContext {
        text,
        offset,
        end: offset + text.len(),
        parts: Vec::new(),
        mode,
    };
    let mut pos = offset;
    while pos < cx.end {
        let next = text[pos - offset];
        if cx.mode.plain && !matches!(next, b'\\' | b'&' | b'`' | b'<' | b'_' | b'*' | b' ' | b'[' | b'!' | b']') {
            pos += 1;
            continue;
        }
        let result = match next {
            b'$' if !cx.mode.remark => cx.math(pos),
            b'\\' => cx.escape(pos).or_else(|| cx.hard_break(next, pos)),
            b'&' => cx.entity(pos),
            b'`' => cx.inline_code(pos),
            b'<' => cx.html_tag(pos),
            b'_' | b'*' => Some(cx.emphasis(next, pos)),
            b'~' => cx.strikethrough(pos).or_else(|| cx.sub_super(b'~', pos)),
            b' ' => cx.hard_break(next, pos),
            b'[' => Some(cx.append_delim(DelimType::LinkStart, pos, pos + 1, OPEN)),
            b'!' => cx.image(pos),
            b'^' => cx.sub_super(b'^', pos),
            b':' => cx.emoji(pos),
            b'=' => cx.highlight(pos),
            b']' => cx.link_end(pos),
            b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' | b'.' | b'+' | b'-' if !cx.mode.remark => cx.autolink(pos),
            _ => None,
        };
        match result {
            Some(to) => pos = to,
            None => pos += 1,
        }
    }
    cx.resolve_markers(0)
}

impl<'t> InlineContext<'t> {
    /// `char(pos)`: the byte at a document position, -1 outside the section
    /// (the JS returns NaN before it; both compare unequal to everything).
    #[inline]
    fn char(&self, pos: usize) -> i32 {
        if pos >= self.end || pos < self.offset {
            -1
        } else {
            self.text[pos - self.offset] as i32
        }
    }

    /// `slice(pos, pos + 1)` as a code unit, `None` when empty.
    #[inline]
    fn unit_at(&self, pos: usize) -> Option<u32> {
        if pos < self.offset {
            None
        } else {
            unit_at(self.text, pos - self.offset)
        }
    }

    /// `slice(pos - 1, pos)` as a code unit, `None` when empty.
    #[inline]
    fn unit_before(&self, pos: usize) -> Option<u32> {
        if pos <= self.offset {
            None
        } else {
            unit_before(self.text, pos - self.offset)
        }
    }

    #[inline]
    fn append(&mut self, e: Element) -> usize {
        let to = e.to;
        self.parts.push(Part::Elt(e));
        to
    }

    #[inline]
    fn append_delim(&mut self, ty: DelimType, from: usize, to: usize, side: u8) -> usize {
        self.parts.push(Part::Delim(Delim { ty, from, to, side }));
        to
    }

    /// `skipSpace(from)`.
    fn skip_space(&self, from: usize) -> usize {
        let mut i = from - self.offset;
        while i < self.text.len() && space(self.text[i] as i32) {
            i += 1;
        }
        i + self.offset
    }

    /// `hasOpenLink`.
    fn has_open_link(&self) -> bool {
        self.parts
            .iter()
            .rev()
            .any(|p| matches!(p, Part::Delim(d) if d.ty.is_link_start()))
    }

    // --- DefaultInline -------------------------------------------------

    /// `Escape`.
    fn escape(&mut self, start: usize) -> Option<usize> {
        if start == self.end - 1 {
            return None;
        }
        let escaped = self.char(start + 1);
        if escaped >= 0 && ESCAPABLE.contains(&(escaped as u8)) {
            return Some(self.append(elt(NodeKind::Escape, start, start + 2)));
        }
        None
    }

    /// `Entity`: `/^(?:#\d+|#x[a-f\d]+|\w+);/i` on the next 30 code units.
    fn entity(&mut self, start: usize) -> Option<usize> {
        let from = start + 1 - self.offset;
        let limit = (from + 30).min(self.text.len());
        let s = &self.text[from..limit];
        let len = entity_body(s, true)?;
        Some(self.append(elt(NodeKind::Entity, start, start + 1 + len)))
    }

    /// `InlineCode`.
    fn inline_code(&mut self, start: usize) -> Option<usize> {
        if start != 0 && self.char(start - 1) == b'`' as i32 {
            return None;
        }
        let mut pos = start + 1;
        while pos < self.end && self.char(pos) == b'`' as i32 {
            pos += 1;
        }
        let size = pos - start;
        let mut cur_size = 0;
        while pos < self.end {
            if self.char(pos) == b'`' as i32 {
                cur_size += 1;
                if cur_size == size && self.char(pos + 1) != b'`' as i32 {
                    return Some(self.append(elt_with(
                        NodeKind::InlineCode,
                        start,
                        pos + 1,
                        vec![
                            elt(NodeKind::CodeMark, start, start + size),
                            elt(NodeKind::CodeMark, pos + 1 - size, pos + 1),
                        ],
                    )));
                }
            } else {
                cur_size = 0;
            }
            pos += 1;
        }
        None
    }

    /// `HTMLTag` (or URL autolink in angle brackets).
    fn html_tag(&mut self, start: usize) -> Option<usize> {
        if start == self.end - 1 {
            return None;
        }
        let after = &self.text[start + 1 - self.offset..];
        let e = match inline_html(after)? {
            InlineHtml::Autolink(len) => elt_with(
                NodeKind::Autolink,
                start,
                start + 1 + len,
                vec![
                    elt(NodeKind::LinkMark, start, start + 1),
                    elt(NodeKind::URL, start + 1, start + len),
                    elt(NodeKind::LinkMark, start + len, start + 1 + len),
                ],
            ),
            InlineHtml::Comment(len) => elt(NodeKind::Comment, start, start + 1 + len),
            InlineHtml::ProcessingInstruction(len) => {
                elt(NodeKind::ProcessingInstruction, start, start + 1 + len)
            }
            InlineHtml::Tag(len) => elt(NodeKind::HTMLTag, start, start + 1 + len),
        };
        Some(self.append(e))
    }

    /// `Emphasis`: flanking rules use `Punctuation` and `/\s|^$/` on the
    /// code units around the delimiter run.
    fn emphasis(&mut self, next: u8, start: usize) -> usize {
        let mut pos = start + 1;
        while self.char(pos) == next as i32 {
            pos += 1;
        }
        let before = self.unit_before(start);
        let after = self.unit_at(pos);
        let p_before = before.is_some_and(is_punctuation);
        let p_after = after.is_some_and(is_punctuation);
        let s_before = before.is_none_or(is_js_whitespace);
        let s_after = after.is_none_or(is_js_whitespace);
        let left_flanking = !s_after && (!p_after || s_before || p_before);
        let right_flanking = !s_before && (!p_before || s_after || p_after);
        let can_open = left_flanking && (next == b'*' || !right_flanking || p_before);
        let can_close = right_flanking && (next == b'*' || !left_flanking || p_after);
        let ty = if next == b'_' {
            DelimType::EmphasisUnderscore
        } else {
            DelimType::EmphasisAsterisk
        };
        self.append_delim(
            ty,
            start,
            pos,
            (if can_open { OPEN } else { 0 }) | (if can_close { CLOSE } else { 0 }),
        )
    }

    /// `HardBreak`.
    fn hard_break(&mut self, next: u8, start: usize) -> Option<usize> {
        if next == b'\\' && self.char(start + 1) == b'\n' as i32 {
            return Some(self.append(elt(NodeKind::HardBreak, start, start + 2)));
        }
        if next == b' ' {
            let mut pos = start + 1;
            while self.char(pos) == b' ' as i32 {
                pos += 1;
            }
            if self.char(pos) == b'\n' as i32 && pos >= start + 2 {
                return Some(self.append(elt(NodeKind::HardBreak, start, pos + 1)));
            }
        }
        None
    }

    /// `Image`.
    fn image(&mut self, start: usize) -> Option<usize> {
        (self.char(start + 1) == b'[' as i32)
            .then(|| self.append_delim(DelimType::ImageStart, start, start + 2, OPEN))
    }

    /// `LinkEnd`.
    fn link_end(&mut self, start: usize) -> Option<usize> {
        for i in (0..self.parts.len()).rev() {
            let Part::Delim(part) = self.parts[i] else {
                continue;
            };
            if !part.ty.is_link_start() {
                continue;
            }
            // An invalidated opener (it would nest links), or empty link text
            // not followed by `(` or `[`: drop the opener.
            let next = self.char(start + 1);
            if part.side == 0
                || (self.skip_space(part.to) == start && next != b'(' as i32 && next != b'[' as i32)
                || self.mode.defined.is_some_and(|defined| {
                    !self.has_destination(start + 1) && !self.reference_label(part.to, start + 1).is_some_and(defined)
                })
            {
                self.parts[i] = Part::Empty;
                return None;
            }
            let content = self.take_content(i);
            let kind = if part.ty == DelimType::LinkStart {
                NodeKind::Link
            } else {
                NodeKind::Image
            };
            let link = self.finish_link(content, kind, part.from, start + 1);
            let to = link.to;
            self.parts.push(Part::Elt(link));
            if part.ty == DelimType::LinkStart {
                for p in &mut self.parts[..i] {
                    if let Part::Delim(d) = p
                        && d.ty == DelimType::LinkStart
                    {
                        d.side = 0;
                    }
                }
            }
            return Some(to);
        }
        None
    }

    /// Whether `finish_link` would find an inline destination (`(…)`)
    /// after the `]` ending at `start_pos`.
    fn has_destination(&self, start_pos: usize) -> bool {
        if self.char(start_pos) != b'(' as i32 {
            return false;
        }
        let mut pos = self.skip_space(start_pos + 1);
        if let Parsed::Elt(d) = parse_url(self.text, pos - self.offset, self.offset) {
            pos = self.skip_space(d.to);
            if pos != d.to
                && let Parsed::Elt(t) = parse_link_title(self.text, pos - self.offset, self.offset)
            {
                pos = self.skip_space(t.to);
            }
        }
        self.char(pos) == b')' as i32
    }

    /// A reference's label, as micromark reads one: a following `[label]`
    /// (the link text for `[]`), else the link text. A following `[` that
    /// doesn't open a label means no reference at all (micromark's
    /// `labelEndNok`, where cmark would take the shortcut).
    fn reference_label(&self, text_from: usize, start_pos: usize) -> Option<&str> {
        let slice = |from: usize, to: usize| std::str::from_utf8(&self.text[from - self.offset..to - self.offset]).unwrap_or("");
        if self.char(start_pos) == b'[' as i32 {
            let Parsed::Elt(label) = parse_link_label(self.text, start_pos - self.offset, self.offset, false) else { return None };
            if label.to - label.from > 2 {
                return Some(slice(label.from + 1, label.to - 1));
            }
        }
        Some(slice(text_from, start_pos - 1))
    }

    /// `finishLink`.
    fn finish_link(
        &self,
        mut content: Vec<Element>,
        kind: NodeKind,
        start: usize,
        start_pos: usize,
    ) -> Element {
        let text = self.text;
        let next = self.char(start_pos);
        let mut end_pos = start_pos;
        content.insert(
            0,
            elt(
                NodeKind::LinkMark,
                start,
                start + if kind == NodeKind::Image { 2 } else { 1 },
            ),
        );
        content.push(elt(NodeKind::LinkMark, start_pos - 1, start_pos));
        if next == b'(' as i32 {
            let mut pos = self.skip_space(start_pos + 1);
            let dest = parse_url(text, pos - self.offset, self.offset);
            let mut title = Parsed::Null;
            if let Parsed::Elt(d) = &dest {
                pos = self.skip_space(d.to);
                // The destination and title must be separated by whitespace.
                if pos != d.to {
                    title = parse_link_title(text, pos - self.offset, self.offset);
                    if let Parsed::Elt(t) = &title {
                        pos = self.skip_space(t.to);
                    }
                }
            }
            if self.char(pos) == b')' as i32 {
                content.push(elt(NodeKind::LinkMark, start_pos, start_pos + 1));
                end_pos = pos + 1;
                if let Parsed::Elt(d) = dest {
                    content.push(d);
                }
                if let Parsed::Elt(t) = title {
                    content.push(t);
                }
                content.push(elt(NodeKind::LinkMark, pos, end_pos));
            }
        } else if next == b'[' as i32
            && let Parsed::Elt(label) =
                parse_link_label(text, start_pos - self.offset, self.offset, false)
        {
            end_pos = label.to;
            content.push(label);
        }
        elt_with(kind, start, end_pos, content)
    }

    // --- Extensions ------------------------------------------------------

    /// GFM `Strikethrough` (extension.ts).
    fn strikethrough(&mut self, pos: usize) -> Option<usize> {
        if self.char(pos + 1) != b'~' as i32 || self.char(pos + 2) == b'~' as i32 {
            return None;
        }
        let before = self.unit_before(pos);
        let after = self.unit_at(pos + 2);
        let s_before = before.is_none_or(is_js_whitespace);
        let s_after = after.is_none_or(is_js_whitespace);
        let p_before = before.is_some_and(is_punctuation);
        let p_after = after.is_some_and(is_punctuation);
        let open = !s_after && (!p_after || s_before || p_before);
        let close = !s_before && (!p_before || s_after || p_after);
        Some(self.append_delim(
            DelimType::Strikethrough,
            pos,
            pos + 2,
            (if open { OPEN } else { 0 }) | (if close { CLOSE } else { 0 }),
        ))
    }

    /// `parseSubSuper` (extension.ts) for `~` (Subscript) and `^` (Superscript).
    fn sub_super(&mut self, ch: u8, pos: usize) -> Option<usize> {
        if self.char(pos + 1) == ch as i32 {
            return None;
        }
        let (node, mark) = if ch == b'~' {
            (NodeKind::Subscript, NodeKind::SubscriptMark)
        } else {
            (NodeKind::Superscript, NodeKind::SuperscriptMark)
        };
        let mut elts = vec![elt(mark, pos, pos + 1)];
        let mut i = pos + 1;
        while i < self.end {
            let next = self.char(i);
            if next == ch as i32 {
                elts.push(elt(mark, i, i + 1));
                return Some(self.append(elt_with(node, pos, i + 1, elts)));
            }
            if next == b'\\' as i32 {
                // `Escape(i, i + 2)` covers one UTF-16 unit after the
                // backslash: a whole BMP character, or half of an astral one
                // (which ends the node at the character's start, the golden
                // convention for offsets inside a surrogate pair).
                let escaped = match self.text.get(i + 1 - self.offset) {
                    Some(&b) if b >= 0xf0 => 0,
                    Some(_) => crate::chars::decode_at(self.text, i + 1 - self.offset).1,
                    None => 1,
                };
                elts.push(elt(NodeKind::Escape, i, i + 1 + escaped));
                i += 1;
            }
            if space(next) {
                break;
            }
            i += 1;
        }
        None
    }

    /// `Emoji` (extension.ts): `/^[a-zA-Z_0-9]+:/`.
    fn emoji(&mut self, pos: usize) -> Option<usize> {
        let s = &self.text[pos + 1 - self.offset..];
        let n = s.iter().take_while(|&&b| is_word(b)).count();
        if n == 0 || s.get(n) != Some(&b':') {
            return None;
        }
        Some(self.append(elt(NodeKind::Emoji, pos, pos + 1 + n + 1)))
    }

    /// `Highlight` (src/notes/highlight-syntax.ts).
    fn highlight(&mut self, pos: usize) -> Option<usize> {
        if self.char(pos + 1) != b'=' as i32
            || self.char(pos.wrapping_sub(1)) == b'=' as i32
            || self.char(pos + 2) == b'=' as i32
        {
            return None;
        }
        let open = !self.unit_at(pos + 2).is_some_and(is_js_whitespace);
        let close = !self.unit_before(pos).is_some_and(is_js_whitespace);
        Some(self.append_delim(
            DelimType::Highlight,
            pos,
            pos + 2,
            (if open { OPEN } else { 0 }) | (if close { CLOSE } else { 0 }),
        ))
    }

    /// `Math` (src/math/syntax.ts): `$...$` and `$$...$$` as InlineMath.
    fn math(&mut self, pos: usize) -> Option<usize> {
        if self.char(pos.wrapping_sub(1)) == b'$' as i32 {
            return None;
        }
        let mut size = 1;
        while self.char(pos + size) == b'$' as i32 {
            size += 1;
        }
        if size > 2 || (size == 1 && self.unit_at(pos + 1).is_some_and(is_js_whitespace)) {
            return None;
        }
        let mut end = pos + size;
        while end < self.end {
            let c = self.char(end);
            if c == b'\\' as i32 {
                end += 2;
                continue;
            }
            if c != b'$' as i32 {
                end += 1;
                continue;
            }
            let mut count = 1;
            while self.char(end + count) == b'$' as i32 {
                count += 1;
            }
            if count == size
                && end > pos + size
                && !(size == 1
                    && (self
                        .unit_at(end + 1)
                        .is_some_and(|c| (b'0' as u32..=b'9' as u32).contains(&c))
                        || self.unit_before(end).is_some_and(is_js_whitespace)))
            {
                return Some(self.append(elt(NodeKind::InlineMath, pos, end + size)));
            }
            end += count;
        }
        None
    }

    /// GFM `Autolink` (extension.ts).
    fn autolink(&mut self, abs_pos: usize) -> Option<usize> {
        let text = self.text;
        let pos = abs_pos - self.offset;
        if pos > 0 && is_word(text[pos - 1]) {
            return None;
        }
        let end = match autolink_start(text, pos)? {
            start @ (AutolinkStart::Www | AutolinkStart::Http(_)) => {
                let len = if let AutolinkStart::Http(n) = start {
                    n
                } else {
                    4
                };
                let mut end = autolink_url_end(text, pos + len)?;
                if self.has_open_link() {
                    end = pos + no_bracket_len(&text[pos..end]);
                }
                end
            }
            AutolinkStart::Email => autolink_email_end(text, pos)?,
            AutolinkStart::Scheme { xmpp } => {
                let len = if xmpp { 5 } else { 7 };
                let mut end = autolink_email_end(text, pos + len)?;
                if xmpp {
                    // /\/[a-zA-Z\d@.]+/y
                    if text.get(end) == Some(&b'/') {
                        let n = text[end + 1..]
                            .iter()
                            .take_while(|&&b| b.is_ascii_alphanumeric() || b == b'@' || b == b'.')
                            .count();
                        if n > 0 {
                            end += 1 + n;
                        }
                    }
                }
                end
            }
        };
        self.append(elt(NodeKind::URL, abs_pos, end + self.offset));
        Some(end + self.offset)
    }

    // --- Delimiter resolution ----------------------------------------------

    /// `resolveMarkers`: matches closing delimiters with openers, wraps the
    /// content between them, and returns the elements from `from` on.
    fn resolve_markers(&mut self, from: usize) -> Vec<Element> {
        let mut i = from;
        while i < self.parts.len() {
            let close = match &self.parts[i] {
                Part::Delim(d) if d.ty.resolve().is_some() && d.side & CLOSE != 0 => *d,
                _ => {
                    i += 1;
                    continue;
                }
            };
            let emp = close.ty.is_emphasis();
            let close_size = close.to - close.from;
            let mut open = None;
            let mut j = i as isize - 1;
            while j >= from as isize {
                if let Part::Delim(part) = &self.parts[j as usize] {
                    let part_size = part.to - part.from;
                    if part.side & OPEN != 0
                        && part.ty == close.ty
                        // Ignore emphasis delimiters where the character count doesn't match.
                        && !(emp
                            && (close.side & OPEN != 0 || part.side & CLOSE != 0)
                            && (part_size + close_size) % 3 == 0
                            && (part_size % 3 != 0 || close_size % 3 != 0))
                    {
                        open = Some(*part);
                        break;
                    }
                }
                j -= 1;
            }
            let Some(open) = open else {
                i += 1;
                continue;
            };
            let j = j as usize;
            let (mut kind, mark) = close.ty.resolve().unwrap();
            let mut start = open.from;
            let mut end = close.to;
            // Emphasis marker effect depends on the character count. Size
            // consumed is minimum of the two markers.
            if emp {
                let size = 2.min(open.to - open.from).min(close_size);
                start = open.to - size;
                end = close.from + size;
                kind = if size == 1 {
                    NodeKind::Emphasis
                } else {
                    NodeKind::StrongEmphasis
                };
            }
            let mut content = Vec::with_capacity(i - j + 1);
            content.push(elt(mark, start, open.to));
            for k in j + 1..i {
                if let Part::Elt(e) = std::mem::replace(&mut self.parts[k], Part::Empty) {
                    content.push(e);
                }
            }
            content.push(elt(mark, close.from, end));
            let element = elt_with(kind, start, end, content);
            // If there are leftover emphasis marker characters, shrink the
            // close/open markers. Otherwise, clear them.
            self.parts[j] = if emp && open.from != start {
                Part::Delim(Delim {
                    ty: open.ty,
                    from: open.from,
                    to: start,
                    side: open.side,
                })
            } else {
                Part::Empty
            };
            if emp && close.to != end {
                self.parts[i] = Part::Delim(Delim {
                    ty: close.ty,
                    from: end,
                    to: close.to,
                    side: close.side,
                });
                self.parts.insert(i, Part::Elt(element));
            } else {
                self.parts[i] = Part::Elt(element);
            }
            i += 1;
        }
        let mut result = Vec::new();
        for part in self.parts.drain(from..) {
            if let Part::Elt(e) = part {
                result.push(e);
            }
        }
        result
    }

    /// `takeContent`.
    fn take_content(&mut self, start: usize) -> Vec<Element> {
        // `resolve_markers` drains `parts[start..]`, which is the truncation.
        self.resolve_markers(start)
    }
}

/// `/^(?:#\d+|#x[a-f\d]+|\w+);/` (case-insensitive when `ci`), returning
/// the match length.
fn entity_body(s: &[u8], ci: bool) -> Option<usize> {
    let n = if s.first() == Some(&b'#') {
        let digits = s[1..].iter().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0 && s.get(1 + digits) == Some(&b';') {
            1 + digits
        } else if s.get(1) == Some(&b'x') || (ci && s.get(1) == Some(&b'X')) {
            let hex = s[2..]
                .iter()
                .take_while(|&&b| {
                    b.is_ascii_digit()
                        || (b'a'..=b'f').contains(&b)
                        || (ci && (b'A'..=b'F').contains(&b))
                })
                .count();
            if hex == 0 {
                return None;
            }
            2 + hex
        } else {
            return None;
        }
    } else {
        let n = s.iter().take_while(|&&b| is_word(b)).count();
        if n == 0 {
            return None;
        }
        n
    };
    (s.get(n) == Some(&b';')).then_some(n + 1)
}

/// Result of the link helpers: `null` when falling off the end of the
/// input, `false` when parsing fails otherwise.
#[derive(Debug)]
pub(crate) enum Parsed {
    Elt(Element),
    Null,
    Fail,
}

/// `parseURL`.
pub(crate) fn parse_url(text: &[u8], start: usize, offset: usize) -> Parsed {
    let next = text.get(start).copied();
    if next == Some(b'<') {
        for pos in start + 1..text.len() {
            let ch = text[pos];
            if ch == b'>' {
                return Parsed::Elt(elt(NodeKind::URL, start + offset, pos + 1 + offset));
            }
            if ch == b'<' || ch == b'\n' {
                return Parsed::Fail;
            }
        }
        Parsed::Null
    } else {
        let mut depth = 0;
        let mut pos = start;
        let mut escaped = false;
        while pos < text.len() {
            let ch = text[pos];
            if space(ch as i32) {
                break;
            } else if escaped {
                escaped = false;
            } else if ch == b'(' {
                depth += 1;
            } else if ch == b')' {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            } else if ch == b'\\' {
                escaped = true;
            }
            pos += 1;
        }
        if pos > start {
            Parsed::Elt(elt(NodeKind::URL, start + offset, pos + offset))
        } else if pos == text.len() {
            Parsed::Null
        } else {
            Parsed::Fail
        }
    }
}

/// `parseLinkTitle`.
pub(crate) fn parse_link_title(text: &[u8], start: usize, offset: usize) -> Parsed {
    let next = match text.get(start) {
        Some(&c @ (b'\'' | b'"' | b'(')) => c,
        _ => return Parsed::Fail,
    };
    let end = if next == b'(' { b')' } else { next };
    let mut escaped = false;
    for pos in start + 1..text.len() {
        let ch = text[pos];
        if escaped {
            escaped = false;
        } else if ch == end {
            return Parsed::Elt(elt(NodeKind::LinkTitle, start + offset, pos + 1 + offset));
        } else if ch == b'\\' {
            escaped = true;
        }
    }
    Parsed::Null
}

/// `parseLinkLabel`. The JS caps the scan at 999 UTF-16 code units.
pub(crate) fn parse_link_label(
    text: &[u8],
    start: usize,
    offset: usize,
    mut require_non_ws: bool,
) -> Parsed {
    let mut escaped = false;
    let mut units = 0;
    let mut pos = start + 1;
    while pos < text.len() {
        let ch = text[pos];
        if !crate::chars::is_continuation(ch) {
            if units >= 999 {
                break;
            }
            units += if ch >= 0xf0 { 2 } else { 1 };
        }
        if escaped {
            escaped = false;
        } else if ch == b']' {
            return if require_non_ws {
                Parsed::Fail
            } else {
                Parsed::Elt(elt(NodeKind::LinkLabel, start + offset, pos + 1 + offset))
            };
        } else {
            if require_non_ws && !space(ch as i32) {
                require_non_ws = false;
            }
            if ch == b'[' {
                return Parsed::Fail;
            } else if ch == b'\\' {
                escaped = true;
            }
        }
        pos += 1;
    }
    Parsed::Null
}

// --- Autolink helpers (extension.ts) -------------------------------------

enum AutolinkStart {
    Www,
    /// `https?://`, with its length.
    Http(usize),
    Email,
    Scheme {
        xmpp: bool,
    },
}

#[inline]
fn is_email_local(b: u8) -> bool {
    is_word(b) || b == b'.' || b == b'+' || b == b'-'
}

#[inline]
fn is_word_dash(b: u8) -> bool {
    is_word(b) || b == b'-'
}

/// `autolinkRE`, `/(www\.)|(https?:\/\/)|([\w.+-]{1,100}@)|(mailto:|xmpp:)/y`.
fn autolink_start(text: &[u8], pos: usize) -> Option<AutolinkStart> {
    let s = &text[pos..];
    if s.starts_with(b"www.") {
        return Some(AutolinkStart::Www);
    }
    if s.starts_with(b"http://") {
        return Some(AutolinkStart::Http(7));
    }
    if s.starts_with(b"https://") {
        return Some(AutolinkStart::Http(8));
    }
    let run = s.iter().take_while(|&&b| is_email_local(b)).count();
    if (1..=100).contains(&run) && s.get(run) == Some(&b'@') {
        return Some(AutolinkStart::Email);
    }
    if s.starts_with(b"mailto:") {
        return Some(AutolinkStart::Scheme { xmpp: false });
    }
    if s.starts_with(b"xmpp:") {
        return Some(AutolinkStart::Scheme { xmpp: true });
    }
    None
}

/// `autolinkURLEnd`.
fn autolink_url_end(text: &[u8], from: usize) -> Option<usize> {
    // urlRE: /[\w-]+(\.[\w-]+)+(:\d+)?(\/[^\s<]*)?/y
    let mut i = from;
    while i < text.len() && is_word_dash(text[i]) {
        i += 1;
    }
    if i == from {
        return None;
    }
    // Track the start of the last two labels for `lastTwoDomainWords`.
    let mut prev_label = from;
    let mut last_label = from;
    let mut labels = 0;
    while i + 1 < text.len() && text[i] == b'.' && is_word_dash(text[i + 1]) {
        prev_label = last_label;
        last_label = i + 1;
        i += 1;
        while i < text.len() && is_word_dash(text[i]) {
            i += 1;
        }
        labels += 1;
    }
    if labels == 0 {
        return None;
    }
    // lastTwoDomainWords: /[\w-]+\.[\w-]+($|[/:])/ finds the domain's last two labels.
    if text[prev_label..i].contains(&b'_') {
        return None;
    }
    if text.get(i) == Some(&b':') && text.get(i + 1).is_some_and(|b| b.is_ascii_digit()) {
        i += 1;
        while i < text.len() && text[i].is_ascii_digit() {
            i += 1;
        }
    }
    if text.get(i) == Some(&b'/') {
        i += 1;
        while i < text.len() {
            let b = text[i];
            if b == b'<' {
                break;
            }
            if b < 0x80 {
                if b == b' ' || (9..=13).contains(&b) {
                    break;
                }
                i += 1;
            } else {
                let (c, len) = crate::chars::decode_at(text, i);
                if is_js_whitespace(c) {
                    break;
                }
                i += len;
            }
        }
    }
    let mut end = i;
    loop {
        if end <= from {
            break;
        }
        let last = text[end - 1];
        if b"?!.,:*_~".contains(&last)
            || (last == b')' && count(text, from, end, b')') > count(text, from, end, b'('))
        {
            end -= 1;
        } else if last == b';' {
            // /&(?:#\d+|#x[a-f\d]+|\w+);$/ on text.slice(from, end)
            match trailing_entity_start(&text[from..end]) {
                Some(index) => end = from + index,
                None => break,
            }
        } else {
            break;
        }
    }
    Some(end)
}

fn count(text: &[u8], from: usize, to: usize, ch: u8) -> usize {
    text[from..to].iter().filter(|&&b| b == ch).count()
}

/// The index of an entity ending the string (which ends in `;`), if any.
fn trailing_entity_start(s: &[u8]) -> Option<usize> {
    let amp = s[..s.len() - 1].iter().rposition(|&b| b == b'&')?;
    let body = &s[amp + 1..];
    (entity_body(body, false) == Some(body.len())).then_some(amp)
}

/// `autolinkEmailEnd`: emailRE, `/[\w.+-]+@[\w-]+(\.[\w.-]+)+/y`.
fn autolink_email_end(text: &[u8], from: usize) -> Option<usize> {
    let mut i = from;
    while i < text.len() && is_email_local(text[i]) {
        i += 1;
    }
    if i == from || text.get(i) != Some(&b'@') {
        return None;
    }
    i += 1;
    let label = i;
    while i < text.len() && is_word_dash(text[i]) {
        i += 1;
    }
    if i == label || text.get(i) != Some(&b'.') {
        return None;
    }
    i += 1;
    let rest = i;
    while i < text.len() && (is_word_dash(text[i]) || text[i] == b'.') {
        i += 1;
    }
    if i == rest {
        return None;
    }
    let last = text[i - 1];
    if last == b'_' || last == b'-' {
        return None;
    }
    Some(if last == b'.' { i - 1 } else { i })
}

/// `/([^\[\]]|\[[^\]]*\])*/` match length.
fn no_bracket_len(s: &[u8]) -> usize {
    let mut i = 0;
    while i < s.len() {
        match s[i] {
            b']' => break,
            b'[' => match s[i + 1..].iter().position(|&b| b == b']') {
                Some(p) => i += p + 2,
                None => break,
            },
            _ => i += 1,
        }
    }
    i
}
