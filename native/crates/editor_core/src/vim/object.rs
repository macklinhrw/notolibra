//! Text objects (`iw` `aw` `iW` `aW` `is` `as` `ip` `ap`, quotes, brackets
//! and tags), after Vim's `current_word`, `current_sent`, `current_par`,
//! `current_quote` and `current_block`; and the Markdown objects, from the
//! document's syntax tree: `il` `al` (links), `ih` `ah` (heading sections)
//! and `io` `ao` (blocks).

use markdown::{Node, NodeKind};

use super::buf::{Buf, Step};
use super::motion::{end_word, find_sentence, fwd_word};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Object {
    Word {
        big: bool,
    },
    Sentence,
    Paragraph,
    /// `"` `'` `` ` ``.
    Quote(char),
    /// `(`/`b`, `[`, `{`/`B`, `<`: the open and close characters.
    Block(char, char),
    Tag,
    /// `il` `al`: a Markdown link (`[text](url)`, `[text][ref]`, an image,
    /// `<url>`, a bare URL, or a `[[wiki link]]`).
    Link,
    /// `ih` `ah`: a heading's section, to the next heading of its level or
    /// higher.
    Heading,
    /// `io` `ao`: the Markdown block (paragraph, list item, quote, code
    /// block, table, heading). `o` after LazyVim's mini.ai, whose `o` is
    /// the block object; `b` is Vim's `(` block.
    MdBlock,
}

impl Object {
    /// The object a key after `i` or `a` names.
    pub fn from_key(c: char) -> Option<Object> {
        Some(match c {
            'w' => Object::Word { big: false },
            'W' => Object::Word { big: true },
            's' => Object::Sentence,
            'p' => Object::Paragraph,
            '"' | '\'' | '`' => Object::Quote(c),
            '(' | ')' | 'b' => Object::Block('(', ')'),
            '[' | ']' => Object::Block('[', ']'),
            '{' | '}' | 'B' => Object::Block('{', '}'),
            '<' | '>' => Object::Block('<', '>'),
            't' => Object::Tag,
            'l' => Object::Link,
            'h' => Object::Heading,
            'o' => Object::MdBlock,
            _ => return None,
        })
    }
}

/// The text an object covers: `from..to`, whole lines when `linewise`
/// (then `from` and `to` are the first and last lines' starts).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ObjRange {
    pub from: usize,
    pub to: usize,
    pub linewise: bool,
}

pub(crate) fn select(buf: &Buf, pos: usize, object: Object, inner: bool, count: usize) -> Option<ObjRange> {
    let include = !inner;
    match object {
        Object::Word { big } => current_word(buf, pos, count, include, big),
        Object::Sentence => current_sentence(buf, pos, count, include),
        Object::Paragraph => current_par(buf, pos, count, include),
        Object::Quote(q) => current_quote(buf, pos, include, q),
        Object::Block(open, close) => current_block(buf, pos, count, include, open, close),
        Object::Tag => current_tag(buf, pos, count, include),
        Object::Link => current_link(buf, pos, count, include),
        Object::Heading => current_heading(buf, pos, count, include),
        Object::MdBlock => current_md_block(buf, pos, count, include),
    }
}

/// `back_in_line`: back to the start of the run of one class.
fn back_in_line(buf: &Buf, mut pos: usize, big: bool) -> usize {
    let sclass = buf.cls(pos, big);
    let line = buf.line_at(pos);
    while pos > line.from {
        let prev = buf.prev(pos).max(line.from);
        if buf.cls(prev, big) != sclass {
            break;
        }
        pos = prev;
    }
    pos
}

fn oneleft(buf: &Buf, pos: usize) -> Option<usize> {
    let line = buf.line_at(pos);
    (pos > line.from).then(|| buf.prev(pos).max(line.from))
}

fn current_word(buf: &Buf, pos: usize, count: usize, include: bool, big: bool) -> Option<ObjRange> {
    let mut inclusive = true;
    let mut include_white = false;
    let mut cur = back_in_line(buf, pos, big);
    let start_pos = cur;
    let mut start = start_pos;
    if (buf.cls(cur, big) == 0) == include {
        cur = end_word(buf, cur, 1, big, true, true)?;
    } else {
        cur = fwd_word(buf, cur, 1, big, true);
        let line = buf.line_at(cur);
        if cur == line.from {
            let mut p = cur;
            decl(buf, &mut p);
            cur = p;
        } else {
            cur = oneleft(buf, cur).unwrap_or(cur);
        }
        if include {
            include_white = true;
        }
    }
    let mut count = count.saturating_sub(1);
    while count > 0 {
        inclusive = true;
        let mut p = cur;
        if incl(buf, &mut p) == Step::Edge {
            return None;
        }
        cur = p;
        if include != (buf.cls(cur, big) == 0) {
            cur = fwd_word(buf, cur, 1, big, true);
            match oneleft(buf, cur) {
                Some(p) => cur = p,
                None => inclusive = false,
            }
        } else {
            cur = end_word(buf, cur, 1, big, true, true)?;
        }
        count -= 1;
    }
    let line = buf.line_at(cur);
    if include_white
        && (buf.cls(cur, big) != 0 || cur == line.from && !inclusive)
        && let Some(p) = oneleft(buf, start_pos)
    {
        let p = back_in_line(buf, p, big);
        if buf.cls(p, big) == 0 && p > buf.line_at(p).from {
            start = p;
        }
    }
    let to = if inclusive { buf.next(cur).min(buf.len()) } else { cur };
    Some(ObjRange { from: start, to: to.max(start), linewise: false })
}

fn incl(buf: &Buf, pos: &mut usize) -> Step {
    let (next, step) = buf.inc(*pos);
    *pos = next;
    if matches!(step, Step::OntoEnd | Step::Line) && *pos != buf.line_at(*pos).from {
        let (next, step) = buf.inc(*pos);
        *pos = next;
        return step;
    }
    step
}

fn decl(buf: &Buf, pos: &mut usize) -> Step {
    let (prev, step) = buf.dec(*pos);
    *pos = prev;
    if step == Step::Line && *pos != buf.line_at(*pos).from {
        let (prev, step) = buf.dec(*pos);
        *pos = prev;
        return step;
    }
    step
}

/// Vim's `gchar_pos`: the character at `pos`, `None` on a line end.
fn gchar(buf: &Buf, pos: usize) -> Option<char> {
    let line = buf.line_at(pos);
    if pos >= line.to { None } else { buf.char_at(pos) }
}

fn is_white(c: Option<char>) -> bool {
    matches!(c, Some(' ' | '\t'))
}

/// `find_first_blank`: back over white space to its first character.
fn find_first_blank(buf: &Buf, pos: &mut usize) {
    loop {
        let mut p = *pos;
        if decl(buf, &mut p) == Step::Edge {
            return;
        }
        *pos = p;
        if !is_white(gchar(buf, p)) {
            incl(buf, pos);
            return;
        }
    }
}

/// `findsent_forward`: `count` sentence ends (or starts) forward.
fn findsent_forward(buf: &Buf, pos: &mut usize, count: usize, mut at_start_sent: bool) {
    for i in (0..count).rev() {
        *pos = find_sentence(buf, *pos, 1, true).unwrap_or(*pos);
        if at_start_sent {
            find_first_blank(buf, pos);
        }
        if i == 0 || at_start_sent {
            decl(buf, pos);
        }
        at_start_sent = !at_start_sent;
    }
}

/// `is` and `as`: Vim's `current_sent`, step for step (outside visual
/// mode): a sentence, or the white space before one, counted in both.
fn current_sentence(buf: &Buf, pos: usize, count: usize, include: bool) -> Option<ObjRange> {
    let mut start_pos = pos;
    let mut cursor = find_sentence(buf, pos, 1, true).unwrap_or(pos);
    // On white space just before the next sentence?
    let mut p = pos;
    while is_white(gchar(buf, p)) {
        if incl(buf, &mut p) == Step::Edge {
            break;
        }
    }
    let start_blank = p == cursor;
    if start_blank {
        find_first_blank(buf, &mut start_pos);
    } else {
        cursor = find_sentence(buf, cursor, 1, false).unwrap_or(cursor);
        start_pos = cursor;
    }
    let ncount = if include { count * 2 } else { count - usize::from(start_blank) };
    if ncount > 0 {
        findsent_forward(buf, &mut cursor, ncount, true);
    } else {
        decl(buf, &mut cursor);
    }
    if include {
        // With the white space before the sentence, leave out the white
        // space after it; with none after it, take the white space before.
        if start_blank {
            find_first_blank(buf, &mut cursor);
            if is_white(gchar(buf, cursor)) {
                decl(buf, &mut cursor);
            }
        } else if !is_white(gchar(buf, cursor)) {
            find_first_blank(buf, &mut start_pos);
        }
    }
    // Inclusive of the cursor, and of a line break after the sentence.
    let mut end = cursor;
    incl(buf, &mut end);
    let end = end.max(start_pos);
    if end <= start_pos && buf.line_at(pos).is_empty() {
        return None;
    }
    Some(ObjRange { from: start_pos, to: end, linewise: false })
}

fn current_par(buf: &Buf, pos: usize, count: usize, include: bool) -> Option<ObjRange> {
    let lines = buf.lines();
    let white = |n: usize| buf.is_blank_line(buf.line(n));
    let mut start = buf.line_at(pos).number;
    let white_in_front = white(start);
    while start > 1 {
        if white_in_front {
            if !white(start - 1) {
                break;
            }
        } else if white(start - 1) {
            break;
        }
        start -= 1;
    }
    let mut end = start;
    while end <= lines && white(end) {
        end += 1;
    }
    end -= 1;
    let mut i = count;
    if !include && white_in_front {
        i -= 1;
    }
    while i > 0 {
        i -= 1;
        if end == lines {
            return None;
        }
        let do_white = if include { false } else { white(end + 1) };
        if include || !do_white {
            end += 1;
            while end < lines && !white(end + 1) {
                end += 1;
            }
        }
        if i == 0 && white_in_front && include {
            break;
        }
        if include || do_white {
            while end < lines && white(end + 1) {
                end += 1;
            }
        }
    }
    if !white_in_front && !white(end) && include {
        while start > 1 && white(start - 1) {
            start -= 1;
        }
    }
    Some(ObjRange { from: buf.line(start).from, to: buf.line(end.max(start)).from, linewise: true })
}

fn find_next_quote(line: &str, mut col: usize, quote: char, escape: bool) -> Option<usize> {
    loop {
        let c = line[col..].chars().next()?;
        if escape && c == '\\' {
            col += 1;
            line[col..].chars().next()?;
            col += line[col..].chars().next().map_or(0, char::len_utf8);
            continue;
        }
        if c == quote {
            return Some(col);
        }
        col += c.len_utf8();
    }
}

fn find_prev_quote(line: &str, mut col: usize, quote: char) -> usize {
    let bytes = line.as_bytes();
    while col > 0 {
        col -= 1;
        while !line.is_char_boundary(col) {
            col -= 1;
        }
        let mut n = 0;
        while col > n && bytes[col - n - 1] == b'\\' {
            n += 1;
        }
        if n % 2 == 1 {
            col -= n;
        } else if line[col..].starts_with(quote) {
            break;
        }
    }
    col
}

fn current_quote(buf: &Buf, pos: usize, include: bool, quote: char) -> Option<ObjRange> {
    let line = buf.line_at(pos);
    let text = buf.line_text(line);
    let first_col = pos - line.from;
    let (mut col_start, mut col_end);
    if text[first_col..].starts_with(quote) {
        col_start = 0;
        loop {
            col_start = find_next_quote(text, col_start, quote, false)?;
            if col_start > first_col {
                return None;
            }
            col_end = find_next_quote(text, col_start + 1, quote, true)?;
            if col_start <= first_col && first_col <= col_end {
                break;
            }
            col_start = col_end + 1;
        }
    } else {
        col_start = find_prev_quote(text, first_col, quote);
        if !text[col_start..].starts_with(quote) {
            col_start = find_next_quote(text, col_start, quote, false)?;
        }
        col_end = find_next_quote(text, col_start + 1, quote, true)?;
    }
    let white = |c: Option<char>| matches!(c, Some(' ' | '\t'));
    if include {
        if white(text[col_end + 1..].chars().next()) {
            while white(text[col_end + 1..].chars().next()) {
                col_end += 1;
            }
        } else {
            while col_start > 0 && white(text[..col_start].chars().next_back()) {
                col_start -= 1;
            }
        }
    }
    let (from, to) = if include { (col_start, col_end + 1) } else { (col_start + 1, col_end) };
    Some(ObjRange { from: line.from + from, to: line.from + to.max(from), linewise: false })
}

/// `inindent(extra)`: the line's indent reaches `col + extra`.
pub(crate) fn in_indent(buf: &Buf, pos: usize, extra: usize) -> bool {
    let line = buf.line_at(pos);
    let indent = buf.first_non_blank(line) - line.from;
    indent >= pos - line.from + extra
}

fn unmatched_back(buf: &Buf, pos: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in buf.text[..pos].char_indices().rev() {
        if c == close {
            depth += 1;
        } else if c == open {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
        }
    }
    None
}

fn unmatched_forward(buf: &Buf, pos: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    let start = buf.next(pos);
    for (i, c) in buf.text[start..].char_indices() {
        if c == open {
            depth += 1;
        } else if c == close {
            if depth == 0 {
                return Some(start + i);
            }
            depth -= 1;
        }
    }
    None
}

fn current_block(buf: &Buf, pos: usize, count: usize, include: bool, open: char, close: char) -> Option<ObjRange> {
    let mut cur = pos;
    if open == '{' {
        while in_indent(buf, cur, 1) {
            let (next, step) = buf.inc(cur);
            cur = next;
            if step != Step::Same {
                break;
            }
        }
    }
    if buf.char_at(cur) == Some(open) {
        cur += open.len_utf8();
    }
    let mut start = None;
    for _ in 0..count {
        let found = unmatched_back(buf, cur, open, close)?;
        start = Some(found);
        cur = found;
    }
    let mut start_pos = start?;
    let mut end = unmatched_forward(buf, start_pos, open, close)?;
    if include {
        return Some(ObjRange { from: start_pos, to: end + close.len_utf8(), linewise: false });
    }
    incl(buf, &mut start_pos);
    let mut sol = end == buf.line_at(end).from;
    decl(buf, &mut end);
    while in_indent(buf, end, 1) {
        sol = true;
        if decl(buf, &mut end) != Step::Same {
            break;
        }
    }
    let to = if sol {
        let mut e = end;
        incl(buf, &mut e);
        e
    } else if start_pos <= end {
        buf.next(end)
    } else {
        start_pos
    };
    Some(ObjRange { from: start_pos, to: to.max(start_pos), linewise: false })
}

/// `it` and `at`: the innermost (or `count`-th) pair of HTML-style tags
/// around the cursor. Self-closing and unclosed tags are skipped.
fn current_tag(buf: &Buf, pos: usize, count: usize, include: bool) -> Option<ObjRange> {
    let text = buf.text;
    let bytes = text.as_bytes();
    // (open start, open end, close start, close end)
    let mut pairs: Vec<(usize, usize, usize, usize)> = Vec::new();
    let mut stack: Vec<(String, usize, usize)> = Vec::new();
    let mut i = 0;
    while let Some(off) = text[i..].find('<') {
        let at = i + off;
        let Some(len) = text[at..].find('>') else { break };
        let end = at + len + 1;
        let inner = &text[at + 1..end - 1];
        i = at + 1;
        let closing = inner.starts_with('/');
        let name: String =
            inner.trim_start_matches('/').chars().take_while(|c| c.is_alphanumeric() || matches!(c, '-' | ':' | '_')).collect();
        if name.is_empty() || !bytes[at + 1 + usize::from(closing)].is_ascii_alphabetic() {
            continue;
        }
        if inner.ends_with('/') {
            i = end;
            continue;
        }
        if closing {
            if let Some(index) = stack.iter().rposition(|(n, _, _)| *n == name) {
                let (_, open_start, open_end) = stack[index].clone();
                stack.truncate(index);
                pairs.push((open_start, open_end, at, end));
            }
        } else {
            stack.push((name, at, end));
        }
        i = end;
    }
    let mut around: Vec<_> = pairs.into_iter().filter(|&(os, _, _, ce)| os <= pos && pos < ce).collect();
    around.sort_by_key(|&(os, _, _, ce)| ce - os);
    let &(os, oe, cs, ce) = around.get(count.max(1) - 1)?;
    Some(if include { ObjRange { from: os, to: ce, linewise: false } } else { ObjRange { from: oe, to: cs, linewise: false } })
}

/// Lines `first..=last` as a linewise range.
fn lines_range(buf: &Buf, first: usize, last: usize) -> ObjRange {
    ObjRange { from: buf.line(first).from, to: buf.line(last.max(first)).from, linewise: true }
}

/// The last line a node covers (a node may end at the start of the line
/// after it).
fn last_line_of(buf: &Buf, from: usize, to: usize) -> usize {
    buf.line_at(if to > from { to - 1 } else { from }).number
}

/// One link candidate: the whole span and its text.
#[derive(Clone, Copy, Debug)]
struct LinkSpan {
    from: usize,
    to: usize,
    inner: (usize, usize),
    kind: LinkKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinkKind {
    /// From the syntax tree.
    Node,
    Wiki,
    Bare,
}

/// `[[target|alias]]` and `![[embed]]` on the line, and bare URLs.
fn line_links(buf: &Buf, line: crate::doc::Line) -> Vec<LinkSpan> {
    let text = buf.line_text(line);
    let mut out = vec![];
    let mut i = 0;
    while let Some(off) = text[i..].find("[[") {
        let open = i + off;
        let Some(close) = text[open + 2..].find("]]").map(|c| open + 2 + c) else { break };
        let from = if open > 0 && text.as_bytes()[open - 1] == b'!' { open - 1 } else { open };
        let body = &text[open + 2..close];
        let inner = match body.find('|') {
            Some(bar) => (open + 2 + bar + 1, close),
            None => (open + 2, close),
        };
        out.push(LinkSpan {
            from: line.from + from,
            to: line.from + close + 2,
            inner: (line.from + inner.0, line.from + inner.1),
            kind: LinkKind::Wiki,
        });
        i = close + 2;
    }
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let Some(off) = ["https://", "http://", "www."].iter().filter_map(|p| rest.find(p)).min() else { break };
        let start = i + off;
        if start > 0 && !text[..start].ends_with([' ', '\t', '(', '<', '[']) && !text[..start].ends_with(|c: char| !c.is_alphanumeric()) {
            i = start + 1;
            continue;
        }
        let mut end = start + text[start..].find([' ', '\t', '<', '>']).unwrap_or(text.len() - start);
        // Trailing punctuation and an unbalanced `)` aren't the URL's.
        while end > start {
            let c = text[..end].chars().next_back().expect("non-empty");
            let opens = text[start..end].matches('(').count();
            let closes = text[start..end].matches(')').count();
            if ".,;:!?'\"*_~".contains(c) || c == ')' && closes > opens {
                end -= c.len_utf8();
            } else {
                break;
            }
        }
        if end > start {
            out.push(LinkSpan {
                from: line.from + start,
                to: line.from + end,
                inner: (line.from + start, line.from + end),
                kind: LinkKind::Bare,
            });
        }
        i = end.max(start + 1);
    }
    out
}

/// A link node's span and text.
fn node_link(node: Node, text: &str) -> LinkSpan {
    let (from, to) = (node.from() as usize, node.to() as usize);
    let inner = match node.kind() {
        NodeKind::Autolink | NodeKind::URL => {
            let body = &text[from..to];
            if body.starts_with('<') && body.ends_with('>') && to - from >= 2 { (from + 1, to - 1) } else { (from, to) }
        }
        _ => {
            let marks: Vec<Node> = node.children_of(NodeKind::LinkMark).collect();
            match marks.as_slice() {
                [open, close, ..] => (open.to() as usize, close.from() as usize),
                _ => (from, to),
            }
        }
    };
    LinkSpan { from, to, inner, kind: LinkKind::Node }
}

/// `il` and `al`: the link around the cursor (the `count`-th innermost),
/// else the next one on the line.
fn current_link(buf: &Buf, pos: usize, count: usize, include: bool) -> Option<ObjRange> {
    let tree = buf.state.tree();
    let line = buf.line_at(pos);
    let mut links = line_links(buf, line);
    // Every link node on the line, from the top-level blocks it touches.
    let on_line = |n: &Node| (n.to() as usize) >= line.from && n.from() as usize <= line.to;
    let blocks = tree.top_level().iter().map(|&i| tree.node(i)).filter(on_line);
    let nodes: Vec<Node> = blocks.flat_map(|b| std::iter::once(b).chain(b.descendants()).collect::<Vec<_>>()).filter(on_line).collect();
    for n in nodes {
        if matches!(n.kind(), NodeKind::Link | NodeKind::Image | NodeKind::Autolink)
            || n.kind() == NodeKind::URL
                && n.parent()
                    .is_some_and(|p| !matches!(p.kind(), NodeKind::Link | NodeKind::Image | NodeKind::LinkReference | NodeKind::Autolink))
        {
            links.push(node_link(n, buf.text));
        }
    }
    // A wiki link's brackets may parse as links: the wiki span wins. A
    // URL the tree already has inside a link is that link's.
    let spans = |kind: LinkKind| -> Vec<(usize, usize)> { links.iter().filter(|l| l.kind == kind).map(|l| (l.from, l.to)).collect() };
    let (wiki, nodes) = (spans(LinkKind::Wiki), spans(LinkKind::Node));
    let inside = |l: &LinkSpan, spans: &[(usize, usize)]| spans.iter().any(|&(a, b)| a <= l.from && l.to <= b);
    links.retain(|l| match l.kind {
        LinkKind::Wiki => true,
        LinkKind::Node => !inside(l, &wiki),
        LinkKind::Bare => !inside(l, &wiki) && !inside(l, &nodes),
    });
    links.sort_by_key(|l| (l.from, std::cmp::Reverse(l.to)));
    links.dedup_by_key(|l| (l.from, l.to));
    let mut around: Vec<LinkSpan> = links.iter().copied().filter(|l| l.from <= pos && pos < l.to).collect();
    around.sort_by_key(|l| l.to - l.from);
    let link = match around.get(count.max(1) - 1) {
        Some(&l) => l,
        None if around.is_empty() => *links.iter().find(|l| l.from > pos)?,
        None => return None,
    };
    let (from, to) = if include { (link.from, link.to) } else { link.inner };
    Some(ObjRange { from, to: to.max(from), linewise: false })
}

fn heading_level(kind: NodeKind) -> Option<usize> {
    Some(match kind {
        NodeKind::ATXHeading1 | NodeKind::SetextHeading1 => 1,
        NodeKind::ATXHeading2 | NodeKind::SetextHeading2 => 2,
        NodeKind::ATXHeading3 => 3,
        NodeKind::ATXHeading4 => 4,
        NodeKind::ATXHeading5 => 5,
        NodeKind::ATXHeading6 => 6,
        _ => return None,
    })
}

/// `ih` and `ah`: the section of the heading at or above the cursor (with
/// a count, of its `count - 1`-th parent heading): `ah` the heading and its
/// section to the next heading of the same level or higher, `ih` the
/// section's lines without the heading and the blank lines around them.
fn current_heading(buf: &Buf, pos: usize, count: usize, include: bool) -> Option<ObjRange> {
    let tree = buf.state.tree();
    // (first line, last line, level) of every heading, in order.
    let headings: Vec<(usize, usize, usize)> = tree
        .iter()
        .filter_map(|n| {
            let level = heading_level(n.kind())?;
            let (from, to) = (n.from() as usize, n.to() as usize);
            Some((buf.line_at(from).number, last_line_of(buf, from, to), level))
        })
        .collect();
    let line = buf.line_at(pos).number;
    let mut index = headings.iter().rposition(|h| h.0 <= line)?;
    for _ in 1..count.max(1) {
        let level = headings[index].2;
        index = headings[..index].iter().rposition(|h| h.2 < level)?;
    }
    let (first, heading_last, level) = headings[index];
    let end = headings[index + 1..].iter().find(|h| h.2 <= level).map_or(buf.lines(), |h| h.0 - 1);
    if include {
        return Some(lines_range(buf, first, end.max(heading_last)));
    }
    let blank = |n: usize| buf.is_blank_line(buf.line(n));
    let mut a = heading_last + 1;
    let mut b = end;
    while a <= b && blank(a) {
        a += 1;
    }
    while b >= a && blank(b) {
        b -= 1;
    }
    (a <= b).then(|| lines_range(buf, a, b))
}

/// The Markdown blocks `io`/`ao` choose between, innermost first.
fn is_md_block(node: Node) -> bool {
    match node.kind() {
        NodeKind::Paragraph => !node.parent().is_some_and(|p| p.is(NodeKind::ListItem)),
        k => {
            heading_level(k).is_some()
                || matches!(
                    k,
                    NodeKind::FencedCode
                        | NodeKind::CodeBlock
                        | NodeKind::MathBlock
                        | NodeKind::HTMLBlock
                        | NodeKind::Table
                        | NodeKind::HorizontalRule
                        | NodeKind::LinkReference
                        | NodeKind::ListItem
                        | NodeKind::BulletList
                        | NodeKind::OrderedList
                        | NodeKind::Blockquote
                        | NodeKind::CommentBlock
                )
        }
    }
}

/// `io` and `ao`: the Markdown block at the cursor (with a count, the
/// block `count - 1` levels out: a list item's list, a quote). `ao` is its
/// lines and the blank lines after it (or before, at the end), as `ap`;
/// `io` is its content: a code block's lines between the fences, a list
/// item's text after the marker, a heading's text, else its lines.
fn current_md_block(buf: &Buf, pos: usize, count: usize, include: bool) -> Option<ObjRange> {
    let tree = buf.state.tree();
    let line = buf.line_at(pos);
    if buf.is_blank_line(line) {
        return None;
    }
    let at = buf.first_non_blank(line).max(pos.min(line.to));
    let inner = tree.resolve_inner(at as u32, 1);
    let mut blocks = std::iter::once(inner).chain(inner.ancestors()).filter(|n| is_md_block(*n) && (n.from() as usize) < n.to() as usize);
    let block = blocks.nth(count.max(1) - 1)?;
    let (from, to) = (block.from() as usize, block.to() as usize);
    let first = buf.line_at(from).number;
    let mut last = last_line_of(buf, from, to);
    let blank = |n: usize| buf.is_blank_line(buf.line(n));
    while last > first && blank(last) {
        last -= 1;
    }
    if include {
        let mut end = last;
        while end < buf.lines() && blank(end + 1) {
            end += 1;
        }
        let mut start = first;
        // With no blank line after, the blank lines before (as `ap`); not
        // for a list item, whose list goes on.
        if end == last && !block.is(NodeKind::ListItem) {
            while start > 1 && blank(start - 1) {
                start -= 1;
            }
        }
        return Some(lines_range(buf, start, end));
    }
    let text = buf.text;
    match block.kind() {
        NodeKind::FencedCode | NodeKind::MathBlock => {
            let closed = last > first && {
                let fence = buf.line_text(buf.line(first)).trim_start();
                let marker: String = fence.chars().take_while(|&c| c == fence.chars().next().unwrap_or('`')).collect();
                buf.line_text(buf.line(last)).trim().starts_with(&marker)
            };
            let b = if closed { last - 1 } else { last };
            (first < b).then(|| lines_range(buf, first + 1, b)).or_else(|| (first + 1 == b && b > first).then(|| lines_range(buf, b, b)))
        }
        NodeKind::ListItem => {
            let mut start = from;
            if let Some(mark) = block.child(NodeKind::ListMark) {
                start = mark.to() as usize;
            }
            if let Some(task) = block.descendants().find(|n| n.is(NodeKind::TaskMarker)) {
                start = start.max(task.to() as usize);
            }
            while text[start..].starts_with([' ', '\t']) {
                start += 1;
            }
            let end = from + text[from..to].trim_end().len();
            Some(ObjRange { from: start.min(end), to: end, linewise: false })
        }
        k if heading_level(k).is_some() => {
            let l = buf.line(first);
            let body = buf.line_text(l);
            let trimmed = body.trim_start_matches([' ', '#']);
            let start = l.from + (body.len() - trimmed.len());
            let content = trimmed.trim_end().trim_end_matches('#').trim_end();
            Some(ObjRange { from: start, to: start + content.len(), linewise: false })
        }
        _ => Some(lines_range(buf, first, last)),
    }
}
