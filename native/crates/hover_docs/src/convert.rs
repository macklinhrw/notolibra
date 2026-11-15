//! Markdown to [`Block`]s and [`Inline`]s, through the workspace's parser
//! (`markdown::parse_micromark` with the editor's extensions but without `$`
//! math, so `$5 and $6` in a docstring stays text).
//!
//! Soft line breaks are kept for now as their own `Inline::Text("\n")`
//! ([`SOFT`]): the lifters read docstrings line by line (Google `Args:`
//! entries, Doxygen `@param` lines), and [`crate::tidy`] turns what's left
//! into spaces at the end.

use std::collections::HashMap;

use markdown::{Node, NodeKind as K};

use crate::text::{decode_entity, merge_push, plain};
use crate::{Block, CodeBlock, Inline, Link, LinkTarget, links};

/// A soft line break while lifting (see the module doc).
pub(crate) const SOFT: &str = "\n";

pub(crate) fn is_soft(inline: &Inline) -> bool {
    matches!(inline, Inline::Text(t) if t == SOFT)
}

/// Parses Markdown into blocks. `language` is the buffer's, for unlabelled code.
pub(crate) fn parse(text: &str, language: &str) -> Vec<Block> {
    // Reference links (`[text][label]`, `[label]`) are links only when the
    // label is defined, as in CommonMark; the definitions are found first.
    let first = markdown::parse_micromark(text, &|_| false, true);
    let mut refs = HashMap::new();
    for node in first.iter().filter(|n| n.is(K::LinkReference)) {
        let label =
            node.child(K::LinkLabel).map(|l| &text[l.from() as usize + 1..(l.to() as usize).saturating_sub(1).max(l.from() as usize + 1)]);
        let url = node.child(K::URL).map(|u| unescape_url(&text[u.from() as usize..u.to() as usize]));
        if let (Some(label), Some(url)) = (label, url) {
            refs.entry(normalize_label(label)).or_insert(url);
        }
    }
    let tree = markdown::parse_micromark(text, &|label| refs.contains_key(&normalize_label(label)), true);
    let cx = Cx { text, language, refs: &refs };
    cx.blocks_of(tree.root())
}

fn normalize_label(label: &str) -> String {
    label.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// A link destination's backslash escapes and `<…>` brackets removed.
fn unescape_url(url: &str) -> String {
    let url = url.strip_prefix('<').and_then(|u| u.strip_suffix('>')).unwrap_or(url);
    let mut out = String::with_capacity(url.len());
    let mut chars = url.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek().is_some_and(|n| n.is_ascii_punctuation()) {
            out.push(chars.next().unwrap());
        } else {
            out.push(c);
        }
    }
    out
}

/// A Code applet language id for a fence's info string (first word, `{.cpp}`
/// and `rust,no_run` forms), or for unlabelled code: `>>>` doctests are
/// Python, anything else is the buffer's language.
pub(crate) fn code_language(info: &str, text: &str, fallback: &str) -> String {
    let word = info
        .trim()
        .trim_start_matches('{')
        .trim_start_matches('.')
        .split(|c: char| c.is_whitespace() || c == ',' || c == '}' || c == '{')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let mapped = match word.as_str() {
        "py" | "python" | "python3" | "py3" | "pycon" | "pyi" => "python",
        "ts" | "typescript" | "tsx" | "mts" | "cts" => "typescript",
        "js" | "javascript" | "jsx" | "mjs" | "cjs" => "javascript",
        "go" | "golang" => "go",
        "rust" | "rs" => "rust",
        "c" => "c",
        "cpp" | "c++" | "cc" | "cxx" | "h" | "hpp" | "hh" | "objective-c" | "objective-cpp" | "objc" => "cpp",
        "java" => "java",
        "json" | "jsonc" => "json",
        "sh" | "bash" | "shell" | "console" | "zsh" | "shellsession" => "shell",
        "html" => "html",
        "css" => "css",
        "text" | "txt" | "plain" | "plaintext" | "output" => "",
        // rustdoc attributes on an unlabelled doctest: still the buffer's
        // language (rust-analyzer rewrites them to `rust`, but not always).
        "" | "ignore" | "no_run" | "should_panic" | "compile_fail" | "edition2015" | "edition2018" | "edition2021" | "edition2024"
        | "test_harness" => {
            return unlabelled_language(text, fallback);
        }
        other if other.len() == 5 && other.starts_with('e') && other[1..].bytes().all(|b| b.is_ascii_digit()) => {
            return unlabelled_language(text, fallback);
        }
        other => return other.to_string(),
    };
    mapped.to_string()
}

fn unlabelled_language(text: &str, fallback: &str) -> String {
    let first = text.lines().map(str::trim_start).find(|l| !l.is_empty()).unwrap_or("");
    if first.starts_with(">>>") { "python".to_string() } else { fallback.to_string() }
}

/// Removes the indentation every non-blank line shares (fence indentation,
/// ty's indented doctests) and blank lines at both ends.
pub(crate) fn dedent(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.iter().position(|l| !l.trim().is_empty()).unwrap_or(lines.len());
    let end = lines.iter().rposition(|l| !l.trim().is_empty()).map_or(start, |e| e + 1);
    let lines = &lines[start..end];
    let indent =
        lines.iter().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start_matches([' ', '\t']).len()).min().unwrap_or(0);
    lines
        .iter()
        .map(|l| if l.len() >= indent && l.is_char_boundary(indent) { l[indent..].trim_end() } else { l.trim() })
        .collect::<Vec<_>>()
        .join("\n")
}

struct Cx<'a> {
    text: &'a str,
    language: &'a str,
    refs: &'a HashMap<String, String>,
}

impl<'a> Cx<'a> {
    fn src(&self, from: u32, to: u32) -> &'a str {
        &self.text[from as usize..to as usize]
    }

    fn blocks_of(&self, parent: Node<'_>) -> Vec<Block> {
        let mut out = Vec::new();
        for child in parent.children() {
            self.block(child, &mut out);
        }
        out
    }

    fn block(&self, node: Node<'_>, out: &mut Vec<Block>) {
        match node.kind() {
            K::Paragraph => {
                let content = self.inlines(node, node.from(), node.to());
                if !content.is_empty() {
                    out.push(Block::Paragraph(content));
                }
            }
            K::ATXHeading1 | K::ATXHeading2 | K::ATXHeading3 | K::ATXHeading4 | K::ATXHeading5 | K::ATXHeading6 => {
                let level = match node.kind() {
                    K::ATXHeading1 => 1,
                    K::ATXHeading2 => 2,
                    K::ATXHeading3 => 3,
                    K::ATXHeading4 => 4,
                    K::ATXHeading5 => 5,
                    _ => 6,
                };
                let marks: Vec<_> = node.children_of(K::HeaderMark).collect();
                let from = marks.first().map_or(node.from(), |m| m.to());
                let to = match marks.get(1) {
                    Some(close) => close.from(),
                    None if marks.first().is_some_and(|m| m.from() > node.from()) => marks[0].from(),
                    None => node.to(),
                };
                out.push(Block::Heading { level, content: self.inlines(node, from, to.max(from)) });
            }
            K::SetextHeading1 | K::SetextHeading2 => {
                let level = if node.is(K::SetextHeading1) { 1 } else { 2 };
                let to = node.child(K::HeaderMark).map_or(node.to(), |m| m.from());
                out.push(Block::Heading { level, content: self.inlines(node, node.from(), to) });
            }
            K::FencedCode | K::CodeBlock => {
                let text: String = node.children_of(K::CodeText).map(|t| self.src(t.from(), t.to())).collect();
                let info = node.child(K::CodeInfo).map_or("", |i| self.src(i.from(), i.to()));
                let text = dedent(&text);
                out.push(Block::Code(CodeBlock { language: code_language(info, &text, self.language), text }));
            }
            K::MathBlock => out.push(Block::Code(CodeBlock { language: String::new(), text: dedent(self.src(node.from(), node.to())) })),
            K::Blockquote => out.push(Block::Quote(self.blocks_of(node))),
            K::BulletList | K::OrderedList => {
                let items = node.children_of(K::ListItem).map(|item| self.blocks_of(item)).collect();
                out.push(Block::List { ordered: node.is(K::OrderedList), items });
            }
            K::HorizontalRule => out.push(Block::Rule),
            K::Table => {
                let row = |r: Node<'_>| r.children_of(K::TableCell).map(|c| self.inlines(c, c.from(), c.to())).collect::<Vec<_>>();
                let header = node.child(K::TableHeader).map(row).unwrap_or_default();
                let rows = node.children_of(K::TableRow).map(row).collect();
                out.push(Block::Table { header, rows });
            }
            K::HTMLBlock => html_block(self.src(node.from(), node.to()), self.language, out),
            // Definitions (already read), comments, processing instructions,
            // and marks between blocks.
            _ => {}
        }
    }

    /// The inline content of `parent` between `from` and `to`.
    fn inlines(&self, parent: Node<'_>, from: u32, to: u32) -> Vec<Inline> {
        let mut b = Builder::default();
        let mut pos = from;
        for child in parent.children() {
            if child.to() <= from || child.from() >= to {
                continue;
            }
            if child.from() > pos {
                b.text(self.src(pos, child.from()));
            }
            self.inline(child, &mut b);
            pos = pos.max(child.to());
        }
        if pos < to {
            b.text(self.src(pos, to));
        }
        b.finish()
    }

    /// Content between a node's first and last mark of `mark`.
    fn between_marks(&self, node: Node<'_>, mark: K) -> Vec<Inline> {
        let marks: Vec<_> = node.children_of(mark).collect();
        match (marks.first(), marks.last()) {
            (Some(open), Some(close)) if marks.len() >= 2 => self.inlines(node, open.to(), close.from()),
            _ => self.inlines(node, node.from(), node.to()),
        }
    }

    fn inline(&self, node: Node<'_>, b: &mut Builder) {
        match node.kind() {
            K::Escape => b.raw(&self.src(node.from(), node.to())[1..]),
            K::Entity => {
                let raw = self.src(node.from(), node.to());
                b.raw(&decode_entity(raw).unwrap_or_else(|| raw.to_string()));
            }
            K::HardBreak => b.line_break(),
            K::Emphasis => b.push(Inline::Emphasis(self.between_marks(node, K::EmphasisMark))),
            K::StrongEmphasis => b.push(Inline::Strong(self.between_marks(node, K::EmphasisMark))),
            K::Strikethrough => b.push(Inline::Strike(self.between_marks(node, K::StrikethroughMark))),
            K::InlineCode => {
                let marks: Vec<_> = node.children_of(K::CodeMark).collect();
                let (from, to) = match (marks.first(), marks.last()) {
                    (Some(o), Some(c)) if marks.len() >= 2 => (o.to(), c.from()),
                    _ => (node.from(), node.to()),
                };
                // Skip quote marks of continuation lines inside the span.
                let mut code = String::new();
                let mut pos = from;
                for q in node.children_of(K::QuoteMark) {
                    if q.from() >= pos && q.to() <= to {
                        code.push_str(self.src(pos, q.from()));
                        pos = q.to();
                    }
                }
                code.push_str(self.src(pos, to));
                // A span wrapped across lines: the break (and ty's hard-break
                // spaces before it) is one space.
                let mut code = code.split('\n').map(|l| l.trim_end_matches(' ')).collect::<Vec<_>>().join(" ");
                if code.len() >= 2 && code.starts_with(' ') && code.ends_with(' ') && code.trim() != "" {
                    code = code[1..code.len() - 1].to_string();
                }
                b.push(Inline::Code(code));
            }
            K::Link | K::Image => {
                let marks: Vec<_> = node.children_of(K::LinkMark).collect();
                let text_from = marks.first().map_or(node.from(), |m| m.to());
                let text_to = marks.get(1).map_or(node.to(), |m| m.from()).max(text_from);
                let text = self.inlines(node, text_from, text_to);
                if node.is(K::Image) {
                    // Images can't be drawn in a popup: their alt text stays.
                    b.extend(text);
                    return;
                }
                let url = match node.child(K::URL) {
                    Some(u) => Some(unescape_url(self.src(u.from(), u.to()))),
                    None => {
                        let label = node.child(K::LinkLabel).map(|l| {
                            let s = self.src(l.from(), l.to());
                            s.get(1..s.len().saturating_sub(1)).unwrap_or("")
                        });
                        let label = match label {
                            Some(l) if !l.trim().is_empty() => l.to_string(),
                            _ => self.src(text_from, text_to).to_string(),
                        };
                        self.refs.get(&normalize_label(&label)).cloned()
                    }
                };
                match url.as_deref().and_then(links::target) {
                    Some(target) => b.push(Inline::Link(Link { text, target })),
                    None => b.extend(text),
                }
            }
            K::Autolink => {
                let url = node.child(K::URL).map_or("", |u| self.src(u.from(), u.to()));
                match links::target(url) {
                    Some(target) => b.push(Inline::Link(Link { text: vec![Inline::Text(url.to_string())], target })),
                    None => b.raw(url),
                }
            }
            K::HTMLTag => b.html(self.src(node.from(), node.to())),
            K::Comment | K::ProcessingInstruction => {}
            // Marks carry no text of their own.
            K::QuoteMark | K::ListMark | K::LinkMark | K::EmphasisMark | K::CodeMark | K::HeaderMark | K::StrikethroughMark => {}
            // Extensions a docstring never means (`:ref:` parses as an
            // emoji, `x^2^` as superscript): their source, as text.
            _ => b.raw(self.src(node.from(), node.to())),
        }
    }
}

/// A Markdown HTML block: `<pre>` as code, anything else as its text with
/// tags removed and line breaks kept.
fn html_block(raw: &str, language: &str, out: &mut Vec<Block>) {
    let lower = raw.trim_start().to_ascii_lowercase();
    if lower.starts_with("<!--") {
        return;
    }
    if lower.starts_with("<pre") {
        let text = strip_tags(raw, false);
        let text = dedent(&decode_all_entities(&text));
        out.push(Block::Code(CodeBlock { language: code_language("", &text, language), text }));
        return;
    }
    let text = decode_all_entities(&strip_tags(raw, true));
    let mut content = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if !content.is_empty() {
            content.push(Inline::LineBreak);
        }
        content.push(Inline::Text(line.to_string()));
    }
    if !content.is_empty() {
        out.push(Block::Paragraph(content));
    }
}

/// Text with HTML tags and comments removed; with `breaks`, `<br>`, `<p>`,
/// `<li>`, `<tr>` and block ends become line breaks.
fn strip_tags(raw: &str, breaks: bool) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let after = &rest[at..];
        if after.starts_with("<!--") {
            rest = after.find("-->").map_or("", |e| &after[e + 3..]);
            continue;
        }
        let Some(end) = after.find('>') else {
            out.push_str(after);
            rest = "";
            break;
        };
        let tag = after[1..end].trim_start_matches('/').to_ascii_lowercase();
        let name: String = tag.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        if name.is_empty() {
            out.push('<');
            rest = &after[1..];
            continue;
        }
        if breaks && matches!(name.as_str(), "br" | "p" | "li" | "tr" | "div" | "dt" | "dd" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
            out.push('\n');
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

fn decode_all_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at..];
        match after.find(';').filter(|&e| e <= 32).and_then(|e| decode_entity(&after[..=e]).map(|d| (d, e))) {
            Some((decoded, end)) => {
                out.push_str(&decoded);
                rest = &after[end + 1..];
            }
            None => {
                out.push('&');
                rest = &after[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// What an inline HTML tag wraps.
#[derive(Clone, Debug, PartialEq)]
enum Wrap {
    Code,
    Strong,
    Emphasis,
    Strike,
    Link(LinkTarget),
    /// A tag whose content is kept and the tag itself dropped (`<span>`).
    Drop(String),
}

/// Collects one run of inline content: merges text, applies CommonMark's
/// whitespace rules at line breaks, and pairs the HTML subset's tags.
#[derive(Default)]
struct Builder {
    out: Vec<Inline>,
    line_start: bool,
    /// Open tags: what they wrap, where their content starts, and the length
    /// of the text before them then (text after the tag merges into it).
    open: Vec<(Wrap, usize, usize)>,
}

impl Builder {
    /// Source text: newlines are soft breaks, with the spaces around them dropped.
    fn text(&mut self, text: &str) {
        for (i, piece) in text.split('\n').enumerate() {
            if i > 0 {
                trim_end_spaces(&mut self.out);
                self.out.push(Inline::Text(SOFT.to_string()));
                self.line_start = true;
            }
            let piece = piece.strip_suffix('\r').unwrap_or(piece);
            let piece = if self.line_start { piece.trim_start_matches([' ', '\t']) } else { piece };
            if !piece.is_empty() {
                merge_push(&mut self.out, Inline::Text(piece.to_string()));
                self.line_start = false;
            }
        }
    }

    /// Text as written (an escape's character, a decoded entity).
    fn raw(&mut self, text: &str) {
        if !text.is_empty() {
            merge_push(&mut self.out, Inline::Text(text.to_string()));
            self.line_start = false;
        }
    }

    fn line_break(&mut self) {
        trim_end_spaces(&mut self.out);
        self.out.push(Inline::LineBreak);
        self.line_start = true;
    }

    fn push(&mut self, inline: Inline) {
        merge_push(&mut self.out, inline);
        self.line_start = false;
    }

    fn extend(&mut self, inlines: Vec<Inline>) {
        for inline in inlines {
            if inline == Inline::LineBreak {
                self.line_break();
            } else {
                self.push(inline);
            }
        }
    }

    fn html(&mut self, tag: &str) {
        let inner = tag.trim_start_matches('<').trim_end_matches('>').trim_end_matches('/');
        let closing = inner.starts_with('/');
        let inner = inner.trim_start_matches('/');
        let name: String = inner.chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        let wrap = match name.as_str() {
            "br" => return self.line_break(),
            "p" => {
                if !closing && !self.out.is_empty() {
                    self.line_break();
                }
                return;
            }
            "code" | "tt" | "kbd" | "samp" | "pre" => Wrap::Code,
            "b" | "strong" => Wrap::Strong,
            "i" | "em" | "cite" | "dfn" | "var" => Wrap::Emphasis,
            "s" | "strike" | "del" => Wrap::Strike,
            "a" => match attribute(inner, "href").and_then(|h| links::target(&h)) {
                Some(target) if !closing => Wrap::Link(target),
                _ => Wrap::Drop("a".into()),
            },
            "span" | "font" | "u" | "small" | "big" | "sub" | "sup" | "ins" | "mark" | "abbr" | "nobr" | "wbr" | "div" | "section"
            | "summary" | "details" => Wrap::Drop(name.clone()),
            // Anything else (`<T>` in `List<T>` parses as a tag): text.
            _ => return self.raw(tag),
        };
        if closing {
            let found = self.open.iter().rposition(|(w, _, _)| match (w, &wrap) {
                (Wrap::Link(_), Wrap::Drop(n)) => n == "a",
                (Wrap::Drop(a), Wrap::Drop(b)) => a == b,
                (a, b) => a == b,
            });
            if let Some(at) = found {
                let (wrap, start, text_len) = self.open[at].clone();
                self.open.truncate(at);
                let start = start.min(self.out.len());
                let mut content: Vec<Inline> = self.out.drain(start..).collect();
                if let Some(Inline::Text(before)) = start.checked_sub(1).and_then(|i| self.out.get_mut(i))
                    && before != SOFT
                    && before.len() > text_len
                {
                    content.insert(0, Inline::Text(before.split_off(text_len)));
                    if before.is_empty() {
                        self.out.pop();
                    }
                }
                let wrapped = match wrap {
                    Wrap::Code => Some(Inline::Code(plain(&content).replace('\n', " "))),
                    Wrap::Strong => Some(Inline::Strong(content)),
                    Wrap::Emphasis => Some(Inline::Emphasis(content)),
                    Wrap::Strike => Some(Inline::Strike(content)),
                    Wrap::Link(target) => Some(Inline::Link(Link { text: content, target })),
                    Wrap::Drop(_) => {
                        self.out.extend(content);
                        None
                    }
                };
                if let Some(w) = wrapped {
                    self.out.push(w);
                }
                self.line_start = false;
            }
        } else {
            let text_len = match self.out.last() {
                Some(Inline::Text(t)) if t != SOFT => t.len(),
                _ => 0,
            };
            self.open.push((wrap, self.out.len(), text_len));
        }
    }

    fn finish(mut self) -> Vec<Inline> {
        trim_end_spaces(&mut self.out);
        while self.out.last().is_some_and(|i| *i == Inline::LineBreak || is_soft(i)) {
            self.out.pop();
        }
        self.out
    }
}

fn trim_end_spaces(out: &mut Vec<Inline>) {
    if let Some(Inline::Text(t)) = out.last_mut()
        && t != SOFT
    {
        let trimmed = t.trim_end_matches([' ', '\t']).len();
        t.truncate(trimmed);
        if t.is_empty() {
            out.pop();
        }
    }
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let at = lower.find(&format!("{name}="))? + name.len() + 1;
    let rest = &tag[at..];
    let value = match rest.chars().next()? {
        q @ ('"' | '\'') => rest[1..].split(q).next()?,
        _ => rest.split(|c: char| c.is_whitespace()).next()?,
    };
    Some(decode_all_entities(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Inline {
        Inline::Text(s.to_string())
    }

    #[test]
    fn inline_forms() {
        let blocks = parse("a *b* **c** `d` \\_e\\_ &lt;f&gt; ~~g~~ <b>h</b> <code>i</code> x<br/>y <T> &bogus;", "python");
        let Block::Paragraph(p) = &blocks[0] else { panic!("{blocks:?}") };
        assert_eq!(
            p,
            &vec![
                t("a "),
                Inline::Emphasis(vec![t("b")]),
                t(" "),
                Inline::Strong(vec![t("c")]),
                t(" "),
                Inline::Code("d".into()),
                t(" _e_ <f> "),
                Inline::Strike(vec![t("g")]),
                t(" "),
                Inline::Strong(vec![t("h")]),
                t(" "),
                Inline::Code("i".into()),
                t(" x"),
                Inline::LineBreak,
                t("y <T> &bogus;"),
            ]
        );
    }

    #[test]
    fn languages() {
        assert_eq!(code_language("{.cpp}", "", "c"), "cpp");
        assert_eq!(code_language("rust,no_run", "", "x"), "rust");
        assert_eq!(code_language("no_run", "", "rust"), "rust");
        assert_eq!(code_language("", ">>> 1", "go"), "python");
        assert_eq!(code_language("", "x", "go"), "go");
        assert_eq!(code_language("pycon", "", ""), "python");
        assert_eq!(code_language("c++", "", ""), "cpp");
        assert_eq!(code_language("console", "", ""), "shell");
    }

    #[test]
    fn reference_links() {
        let blocks =
            parse("See [Vec] and [docs][d].\n\n[Vec]: https://doc.rust-lang.org/std/vec/struct.Vec.html\n[d]: https://docs.rs", "rust");
        let Block::Paragraph(p) = &blocks[0] else { panic!() };
        let links: Vec<_> = p.iter().filter_map(|i| if let Inline::Link(l) = i { Some(l.target.clone()) } else { None }).collect();
        assert_eq!(
            links,
            vec![LinkTarget::Web("https://doc.rust-lang.org/std/vec/struct.Vec.html".into()), LinkTarget::Web("https://docs.rs".into())]
        );
        assert_eq!(blocks.len(), 1);
    }
}
