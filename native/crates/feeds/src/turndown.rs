//! HTML to Markdown as Turndown 7.2.4 converts it with the options
//! `src/feeds/article.ts` gives it (`headingStyle: 'atx'`, fenced code,
//! `-` bullets, `*` emphasis, `**` strong, `---` rules, a `figure` rule
//! that writes the caption in italics, captions removed elsewhere): its
//! whitespace collapsing, blank and flanking-whitespace rules, escapes,
//! rules and joins, ported line for line, so a saved article is the same
//! Markdown in both apps.

use crate::dom::{Data, Dom, Id};
use crate::js;

const BLOCK: &[&str] = &[
    "address",
    "article",
    "aside",
    "audio",
    "blockquote",
    "body",
    "canvas",
    "center",
    "dd",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "hr",
    "html",
    "isindex",
    "li",
    "main",
    "menu",
    "nav",
    "noframes",
    "noscript",
    "ol",
    "output",
    "p",
    "pre",
    "section",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "ul",
];
const VOID: &[&str] =
    &["area", "base", "br", "col", "command", "embed", "hr", "img", "input", "keygen", "link", "meta", "param", "source", "track", "wbr"];
const MEANINGFUL_WHEN_BLANK: &[&str] = &["a", "table", "thead", "tbody", "tfoot", "th", "td", "iframe", "script", "audio", "video"];

fn is_block(dom: &Dom, id: Id) -> bool {
    dom.name(id).is_some_and(|n| BLOCK.contains(&n))
}

fn is_void(dom: &Dom, id: Id) -> bool {
    dom.name(id).is_some_and(|n| VOID.contains(&n))
}

/// `collapseWhitespace`: removes extraneous whitespace below `root`.
fn collapse_whitespace(dom: &mut Dom, root: Id) {
    let is_pre = |dom: &Dom, id: Id| dom.is(id, "pre");
    if dom.nodes[root].first.is_none() || is_pre(dom, root) {
        return;
    }
    let next = |dom: &Dom, prev: Option<Id>, current: Id| -> Option<Id> {
        if prev.is_some_and(|p| dom.nodes[p].parent == Some(current)) || is_pre(dom, current) {
            return dom.nodes[current].next.or(dom.nodes[current].parent);
        }
        dom.nodes[current].first.or(dom.nodes[current].next).or(dom.nodes[current].parent)
    };
    // `remove(node)`: the next node in the sequence.
    let remove = |dom: &mut Dom, id: Id| -> Option<Id> {
        let following = dom.nodes[id].next.or(dom.nodes[id].parent);
        dom.detach(id);
        following
    };
    let mut prev_text: Option<Id> = None;
    let mut keep_leading = false;
    let mut prev: Option<Id> = None;
    let mut node = next(dom, prev, root);
    while let Some(id) = node {
        if id == root {
            break;
        }
        match &dom.nodes[id].data {
            Data::Text(data) => {
                let mut text = collapse_ascii(data);
                let after_space = prev_text.is_none_or(|p| matches!(&dom.nodes[p].data, Data::Text(t) if t.ends_with(' ')));
                if after_space && !keep_leading && text.starts_with(' ') {
                    text.remove(0);
                }
                if text.is_empty() {
                    node = remove(dom, id);
                    continue;
                }
                dom.nodes[id].data = Data::Text(text);
                prev_text = Some(id);
            }
            Data::Element { .. } => {
                if is_block(dom, id) || dom.is(id, "br") {
                    if let Some(p) = prev_text
                        && let Data::Text(t) = &mut dom.nodes[p].data
                        && t.ends_with(' ')
                    {
                        t.pop();
                    }
                    prev_text = None;
                    keep_leading = false;
                } else if is_void(dom, id) || is_pre(dom, id) {
                    prev_text = None;
                    keep_leading = true;
                } else if prev_text.is_some() {
                    keep_leading = false;
                }
            }
            Data::Root => {
                node = remove(dom, id);
                continue;
            }
        }
        let following = next(dom, prev, id);
        prev = Some(id);
        node = following;
    }
    if let Some(p) = prev_text {
        if let Data::Text(t) = &mut dom.nodes[p].data
            && t.ends_with(' ')
        {
            t.pop();
        }
        if matches!(&dom.nodes[p].data, Data::Text(t) if t.is_empty()) {
            dom.detach(p);
        }
    }
}

/// `text.replace(/[ \r\n\t]+/g, ' ')`.
fn collapse_ascii(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if matches!(c, ' ' | '\r' | '\n' | '\t') {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}

/// `escapeMarkdown`: Turndown's escapes, applied in order.
pub fn escape_markdown(text: &str) -> String {
    let mut s = text.replace('\\', "\\\\").replace('*', "\\*");
    if s.starts_with('-') {
        s.insert(0, '\\');
    }
    if s.starts_with("+ ") {
        s.insert(0, '\\');
    }
    if s.starts_with('=') {
        s.insert(0, '\\');
    }
    let hashes = s.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) && s[hashes..].starts_with(' ') {
        s.insert(0, '\\');
    }
    s = s.replace('`', "\\`");
    if s.starts_with("~~~") {
        s.insert(0, '\\');
    }
    s = s.replace('[', "\\[").replace(']', "\\]");
    if s.starts_with('>') {
        s.insert(0, '\\');
    }
    s = s.replace('_', "\\_");
    let digits = s.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && s[digits..].starts_with(". ") {
        s.insert(digits, '\\');
    }
    s
}

fn trim_leading_newlines(s: &str) -> &str {
    s.trim_start_matches('\n')
}

fn trim_trailing_newlines(s: &str) -> &str {
    s.trim_end_matches('\n')
}

fn trim_newlines(s: &str) -> &str {
    trim_trailing_newlines(trim_leading_newlines(s))
}

/// `join(output, replacement)`.
fn join(output: &str, replacement: &str) -> String {
    let s1 = trim_trailing_newlines(output);
    let s2 = trim_leading_newlines(replacement);
    let newlines = (output.len() - s1.len()).max(replacement.len() - s2.len()).min(2);
    format!("{s1}{}{s2}", &"\n\n"[..newlines])
}

/// `cleanAttribute`: `/(\n+\s*)+/g` → `\n`.
fn clean_attribute(value: Option<&str>) -> String {
    let Some(value) = value else { return String::new() };
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\n' {
            while chars.peek().is_some_and(|c| js::is_space(*c)) {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    out
}

fn escape_link_destination(destination: &str) -> String {
    let mut escaped = String::with_capacity(destination.len());
    for c in destination.chars() {
        if matches!(c, '<' | '>' | '(' | ')') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    if escaped.contains(' ') { format!("<{escaped}>") } else { escaped }
}

fn escape_link_title(title: &str) -> String {
    title.replace('"', "\\\"")
}

/// `edgeWhitespace`: a string's leading and trailing whitespace, split
/// into its ASCII and other parts.
struct Edges {
    leading: String,
    leading_ascii: String,
    leading_non_ascii: String,
    trailing: String,
    trailing_ascii: String,
    trailing_non_ascii: String,
}

fn edge_whitespace(s: &str) -> Edges {
    let ascii = |c: char| matches!(c, ' ' | '\t' | '\r' | '\n');
    let leading_ascii_len = s.len() - s.trim_start_matches(ascii).len();
    let leading_len = s.len() - s.trim_start_matches(js::is_space).len();
    let leading_ascii = s[..leading_ascii_len].to_owned();
    let leading_non_ascii = s[leading_ascii_len..leading_len].to_owned();
    if leading_len == s.len() {
        // Whitespace only: the leading groups take it all.
        return Edges {
            leading: s.to_owned(),
            leading_ascii,
            leading_non_ascii,
            trailing: String::new(),
            trailing_ascii: String::new(),
            trailing_non_ascii: String::new(),
        };
    }
    let trailing_len = s.len() - s.trim_end_matches(js::is_space).len();
    let trailing = &s[s.len() - trailing_len..];
    let trailing_ascii_len = trailing.len() - trailing.trim_end_matches(ascii).len();
    Edges {
        leading: s[..leading_len].to_owned(),
        leading_ascii,
        leading_non_ascii,
        trailing: trailing.to_owned(),
        trailing_non_ascii: trailing[..trailing.len() - trailing_ascii_len].to_owned(),
        trailing_ascii: trailing[trailing.len() - trailing_ascii_len..].to_owned(),
    }
}

struct Converter<'a> {
    dom: &'a Dom,
    /// `isCode`, as `Node()` sets it while converting.
    code: Vec<bool>,
}

impl Converter<'_> {
    fn is_flanked(&self, id: Id, left: bool) -> bool {
        let sibling = if left { self.dom.nodes[id].prev } else { self.dom.nodes[id].next };
        let Some(sibling) = sibling else { return false };
        let text = match &self.dom.nodes[sibling].data {
            Data::Text(text) => text.clone(),
            Data::Element { .. } if !is_block(self.dom, sibling) => self.dom.text_content(sibling),
            _ => return false,
        };
        if left { text.ends_with(' ') } else { text.starts_with(' ') }
    }

    /// `flankingWhitespace`.
    fn flanking(&self, id: Id) -> (String, String) {
        if is_block(self.dom, id) {
            return (String::new(), String::new());
        }
        let edges = edge_whitespace(&self.dom.text_content(id));
        let mut leading = edges.leading;
        let mut trailing = edges.trailing;
        if !edges.leading_ascii.is_empty() && self.is_flanked(id, true) {
            leading = edges.leading_non_ascii;
        }
        if !edges.trailing_ascii.is_empty() && self.is_flanked(id, false) {
            trailing = edges.trailing_non_ascii;
        }
        (leading, trailing)
    }

    /// `isBlank`.
    fn is_blank(&self, id: Id) -> bool {
        let dom = self.dom;
        let name = dom.name(id).unwrap_or("");
        !VOID.contains(&name)
            && !MEANINGFUL_WHEN_BLANK.contains(&name)
            && dom.text_content(id).chars().all(js::is_space)
            && !dom.has_descendant(id, VOID)
            && !dom.has_descendant(id, MEANINGFUL_WHEN_BLANK)
    }

    /// `process(parentNode)`.
    fn process(&mut self, parent: Id) -> String {
        let mut output = String::new();
        for id in self.dom.children(parent) {
            let parent_code = self.code[parent];
            let replacement = match &self.dom.nodes[id].data {
                Data::Text(text) => {
                    self.code[id] = parent_code;
                    if parent_code { text.clone() } else { escape_markdown(text) }
                }
                Data::Element { name, .. } => {
                    self.code[id] = name == "code" || parent_code;
                    self.replacement_for_node(id)
                }
                Data::Root => String::new(),
            };
            output = join(&output, &replacement);
        }
        output
    }

    fn replacement_for_node(&mut self, id: Id) -> String {
        let block = is_block(self.dom, id);
        if self.is_blank(id) {
            // `blankReplacement`.
            let (leading, trailing) = self.flanking(id);
            return format!("{leading}{}{trailing}", if block { "\n\n" } else { "" });
        }
        let mut content = self.process(id);
        let (leading, trailing) = self.flanking(id);
        if !leading.is_empty() || !trailing.is_empty() {
            content = js::trim(&content).to_owned();
        }
        format!("{leading}{}{trailing}", self.rule(id, content, block))
    }

    /// The first matching rule's replacement (`figure` first, then
    /// Turndown's rules in order, `figcaption` removed, else the default).
    fn rule(&mut self, id: Id, content: String, block: bool) -> String {
        let dom = self.dom;
        let name = dom.name(id).unwrap_or("").to_owned();
        match name.as_str() {
            "figure" => {
                let caption =
                    dom.find(id, "figcaption").map(|c| js::trim(&js::collapse_spaces(&dom.text_content(c))).to_owned()).unwrap_or_default();
                let caption = if caption.is_empty() { String::new() } else { format!("\n*{caption}*") };
                format!("\n\n{}{caption}\n\n", js::trim(&content))
            }
            "p" => format!("\n\n{content}\n\n"),
            "br" => "  \n".into(),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level: usize = name[1..].parse().unwrap_or(1);
                format!("\n\n{} {content}\n\n", "#".repeat(level))
            }
            "blockquote" => {
                let quoted: Vec<String> = trim_newlines(&content).split('\n').map(|line| format!("> {line}")).collect();
                format!("\n\n{}\n\n", quoted.join("\n"))
            }
            "ul" | "ol" => {
                let parent = dom.nodes[id].parent;
                let last_element = parent.and_then(|p| dom.element_children(p).last().copied());
                if parent.is_some_and(|p| dom.is(p, "li")) && last_element == Some(id) {
                    format!("\n{content}")
                } else {
                    format!("\n\n{content}\n\n")
                }
            }
            "li" => {
                let parent = dom.nodes[id].parent;
                let mut prefix = "-   ".to_owned();
                if let Some(parent) = parent.filter(|p| dom.is(*p, "ol")) {
                    let index = dom.element_children(parent).iter().position(|c| *c == id).unwrap_or(0) as f64;
                    prefix = match dom.attr(parent, "start").filter(|s| !s.is_empty()) {
                        Some(start) => format!("{}.  ", js::number(js::to_number(start) + index)),
                        None => format!("{}.  ", js::number(index + 1.)),
                    };
                }
                let paragraph = content.ends_with('\n');
                let content = format!("{}{}", trim_newlines(&content), if paragraph { "\n" } else { "" });
                let content = content.replace('\n', &format!("\n{}", " ".repeat(js::len(&prefix))));
                format!("{prefix}{content}{}", if dom.nodes[id].next.is_some() { "\n" } else { "" })
            }
            "pre" if dom.nodes[id].first.is_some_and(|f| dom.is(f, "code")) => {
                let code_node = dom.nodes[id].first.unwrap();
                let code = dom.text_content(code_node);
                // The class is gone (`FORBID_ATTR`), so no language.
                let language =
                    dom.attr(code_node, "class").and_then(|c| c.split_whitespace().find_map(|w| w.strip_prefix("language-"))).unwrap_or("");
                let mut fence_size = 3;
                for line in code.split('\n') {
                    let run = line.chars().take_while(|c| *c == '`').count();
                    if run >= 3 && run >= fence_size {
                        fence_size = run + 1;
                    }
                }
                let fence = "`".repeat(fence_size);
                let code = code.strip_suffix('\n').unwrap_or(&code);
                format!("\n\n{fence}{language}\n{code}\n{fence}\n\n")
            }
            "hr" => "\n\n---\n\n".into(),
            "a" if dom.attr(id, "href").is_some_and(|h| !h.is_empty()) => {
                let href = escape_link_destination(dom.attr(id, "href").unwrap_or(""));
                let title = escape_link_title(&clean_attribute(dom.attr(id, "title")));
                let title = if title.is_empty() { String::new() } else { format!(" \"{title}\"") };
                format!("[{content}]({href}{title})")
            }
            "em" | "i" => {
                if js::trim(&content).is_empty() {
                    String::new()
                } else {
                    format!("*{content}*")
                }
            }
            "strong" | "b" => {
                if js::trim(&content).is_empty() {
                    String::new()
                } else {
                    format!("**{content}**")
                }
            }
            "code" if self.code_rule(id) => {
                if content.is_empty() {
                    return String::new();
                }
                let content = content.replace("\r\n", " ").replace(['\r', '\n'], " ");
                let extra = if content.starts_with('`')
                    || content.ends_with('`')
                    || (content.starts_with(' ') && content.ends_with(' ') && content.len() >= 2 && content.chars().any(|c| c != ' '))
                {
                    " "
                } else {
                    ""
                };
                let mut delimiter = "`".to_owned();
                let runs: Vec<usize> = content.split(|c| c != '`').filter(|r| !r.is_empty()).map(str::len).collect();
                while runs.contains(&delimiter.len()) {
                    delimiter.push('`');
                }
                format!("{delimiter}{extra}{content}{extra}{delimiter}")
            }
            "img" => {
                let alt = escape_markdown(&clean_attribute(dom.attr(id, "alt")));
                let src = escape_link_destination(dom.attr(id, "src").unwrap_or(""));
                let title = clean_attribute(dom.attr(id, "title"));
                let title = if title.is_empty() { String::new() } else { format!(" \"{}\"", escape_link_title(&title)) };
                if src.is_empty() { String::new() } else { format!("![{alt}]({src}{title})") }
            }
            "figcaption" => String::new(),
            _ => {
                if block {
                    format!("\n\n{content}\n\n")
                } else {
                    content
                }
            }
        }
    }

    /// The `code` rule's filter: a `<code>` that isn't a code block's.
    fn code_rule(&self, id: Id) -> bool {
        let dom = self.dom;
        if !dom.is(id, "code") {
            return false;
        }
        let siblings = dom.nodes[id].prev.is_some() || dom.nodes[id].next.is_some();
        let block = dom.nodes[id].parent.is_some_and(|p| dom.is(p, "pre")) && !siblings;
        !block
    }
}

/// `turndown(html)` for an already sanitized body: Markdown, trimmed as
/// `postProcess` trims it.
pub fn turndown(mut dom: Dom) -> String {
    collapse_whitespace(&mut dom, Dom::ROOT);
    let mut converter = Converter { code: vec![false; dom.nodes.len()], dom: &dom };
    let output = converter.process(Dom::ROOT);
    let output = output.trim_start_matches(['\t', '\r', '\n']);
    output.trim_end_matches(|c: char| matches!(c, '\t' | '\r' | '\n') || js::is_space(c)).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn md(html: &str) -> String {
        turndown(crate::sanitize::sanitize(html, Some("https://example.com/post")))
    }

    #[test]
    fn converts_as_turndown_does() {
        assert_eq!(
            md("<p>First <strong>bold</strong> with <a href=\"/about\">a link</a>.</p>"),
            "First **bold** with [a link](https://example.com/about)."
        );
        assert_eq!(
            md("<h2>Title</h2><ul><li>one</li><li>two<ul><li>deep</li></ul></li></ul><ol start=\"3\"><li>three</li></ol>"),
            "## Title\n\n-   one\n-   two\n    -   deep\n\n3.  three"
        );
        assert_eq!(
            md("<pre><code>let a = 1;\n```\n</code></pre><p>Use <code>x`y</code> <em> </em>now</p>"),
            "````\nlet a = 1;\n```\n````\n\nUse ``x`y`` now"
        );
        assert_eq!(
            md("<blockquote><p>Quoted</p><p>Twice</p></blockquote><hr><p>1. Not a list * _x_ [y]</p>"),
            "> Quoted\n> \n> Twice\n\n---\n\n1\\. Not a list \\* \\_x\\_ \\[y\\]"
        );
        assert_eq!(
            md("<figure><img src=\"/a.png\" alt=\"A [b]\" title='T \"q\"'><figcaption> The   caption </figcaption></figure>"),
            "![A \\[b\\]](https://example.com/a.png \"T \\\"q\\\"\")\n*The caption*"
        );
        assert_eq!(md("<p>Line one<br>Line two</p><p>  spaced   <em> out </em>  words </p>"), "Line one  \nLine two\n\nspaced *out* words");
        assert_eq!(md("<div><span></span></div><p><a href=\"/x y\">space</a> <b></b></p>"), "[space](https://example.com/x%20y)");
    }
}
