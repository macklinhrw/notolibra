//! A section as plain text, for the chat's reader tools (`sectionText` in
//! the Electron app's `src/chat/tools/text.ts`): block elements on their
//! own lines (a blank line between paragraphs), list items as `- `,
//! whitespace collapsed outside `<pre>`, scripts, styles and images left
//! out. Every node's offset in the text is kept, so a reading position (a
//! CFI) or a contents anchor (an element id) maps onto it.
//!
//! The section is parsed and sanitized as the reader loads it
//! (`crate::chapter`), so CFIs name the same nodes, but it is neither
//! styled nor laid out. Offsets count characters.

use crate::dom::{ChapterDom, utf16_to_byte};
use blitz_dom::node::NodeData;
use blitz_dom::{BaseDocument, DocumentConfig, NodeId};
use blitz_html::DocumentHtmlParser;
use epub::cfi::{self, Cfi, Dom as _};
use html5ever::tendril::TendrilSink as _;
use std::collections::HashMap;

/// The fonts a section is parsed with (`crate::book::system_fonts`).
pub use blitz_dom::FontContext as Fonts;

const BLOCKS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "dd",
    "div",
    "dl",
    "dt",
    "figcaption",
    "figure",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "li",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "tr",
    "ul",
];
const SKIPPED: &[&str] = &["script", "style", "head", "title", "svg", "img", "noscript"];

pub struct SectionText {
    doc: BaseDocument,
    pub text: String,
    /// Each node's offset in `text`, in characters.
    offsets: HashMap<NodeId, usize>,
}

/// Runs of whitespace as one space (`/\s+/g`).
fn collapse(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut space = false;
    for c in value.chars() {
        if c.is_whitespace() {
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

/// The text as it is built, with its length in characters.
#[derive(Default)]
struct Builder {
    text: String,
    len: usize,
}

impl Builder {
    fn push(&mut self, value: &str) {
        self.text.push_str(value);
        self.len += value.chars().count();
    }

    /// Ends the line (a blank line for `blank`), unless the text is empty.
    fn break_line(&mut self, blank: bool) {
        if self.text.is_empty() {
            return;
        }
        let kept = self.text.trim_end_matches([' ', '\t']).len();
        self.len -= self.text[kept..].chars().count();
        self.text.truncate(kept);
        let want = if blank { "\n\n" } else { "\n" };
        if !self.text.ends_with(want) {
            self.push(if self.text.ends_with('\n') { &want[1..] } else { want });
        }
    }
}

enum Step {
    Enter(NodeId, bool),
    /// A block's end: a line break (a blank line for `true`).
    Leave(bool),
}

impl SectionText {
    /// Parses and sanitizes section `href`'s source, as the reader does,
    /// and reads its text. Nothing it links to is loaded.
    pub fn parse(href: &str, source: &[u8], fonts: &Fonts) -> SectionText {
        let mut doc = BaseDocument::new(DocumentConfig {
            base_url: Some(crate::net::book_url(href)),
            font_ctx: Some(fonts.clone()),
            ..Default::default()
        });
        {
            let mut mutator = doc.mutate();
            let sink = DocumentHtmlParser::new(&mut mutator);
            let opts = html5ever::ParseOpts {
                tree_builder: html5ever::tree_builder::TreeBuilderOpts {
                    scripting_enabled: false,
                    drop_doctype: true,
                    ..Default::default()
                },
                ..Default::default()
            };
            html5ever::parse_document(sink, opts).from_utf8().read_from(&mut crate::chapter::decode(source).as_bytes()).ok();
        }
        crate::sanitize::sanitize(&mut doc);
        let root = doc.root_element().id;
        let body = doc.tree()[root]
            .children
            .iter()
            .copied()
            .find(|&id| matches!(&doc.tree()[id].data, NodeData::Element(e) if &*e.name.local == "body"))
            .unwrap_or(root);
        let mut out = Builder::default();
        let mut offsets = HashMap::new();
        let mut stack = vec![Step::Enter(body, false)];
        while let Some(step) = stack.pop() {
            let (id, pre) = match step {
                Step::Leave(blank) => {
                    out.break_line(blank);
                    continue;
                }
                Step::Enter(id, pre) => (id, pre),
            };
            offsets.insert(id, out.len);
            let node = &doc.tree()[id];
            let name = match &node.data {
                NodeData::Text(text) => {
                    let value = if pre { text.content.clone() } else { collapse(&text.content) };
                    let value =
                        if out.text.is_empty() || out.text.ends_with('\n') { value.strip_prefix(' ').unwrap_or(&value) } else { &value };
                    out.push(value);
                    continue;
                }
                NodeData::Element(element) => element.name.local.to_string().to_ascii_lowercase(),
                NodeData::Document(_) => String::new(),
                _ => continue,
            };
            if SKIPPED.contains(&name.as_str()) {
                continue;
            }
            if name == "br" {
                out.push("\n");
                continue;
            }
            let block = BLOCKS.contains(&name.as_str());
            let blank = !matches!(name.as_str(), "li" | "tr" | "dt" | "dd");
            if block {
                out.break_line(blank);
                stack.push(Step::Leave(blank));
            }
            if name == "li" {
                out.push("- ");
            }
            for &child in node.children.iter().rev() {
                stack.push(Step::Enter(child, pre || name == "pre"));
            }
        }
        SectionText { doc, text: out.text, offsets }
    }

    /// `offsetOf(node, offsetInNode)`: where a DOM position falls in the
    /// text (`offset` counts UTF-16 units in a text node, children in an
    /// element).
    fn offset_of(&self, node: NodeId, offset: Option<usize>) -> Option<usize> {
        let dom = ChapterDom(&self.doc);
        let mut target = node;
        if let Some(offset) = offset
            && dom.text(node).is_none()
            && let Some(&child) = self.doc.tree()[node].children.get(offset)
        {
            target = child;
        }
        let start = *self.offsets.get(&target)?;
        Some(match (dom.text(target), offset) {
            (Some(text), Some(offset)) => start + collapse(&text[..utf16_to_byte(text, offset)]).chars().count(),
            _ => start,
        })
    }

    /// Where the element with `id` begins (a contents entry's anchor).
    pub fn id_offset(&self, id: &str) -> Option<usize> {
        self.offset_of(ChapterDom(&self.doc).element_by_id(id)?, None)
    }

    /// Where a CFI local to this section (the spine step removed) begins.
    pub fn cfi_offset(&self, local: &Cfi) -> Option<usize> {
        let (start, _) = cfi::to_range(&ChapterDom(&self.doc), local)?;
        self.offset_of(start.node, Some(start.offset))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(html: &str) -> SectionText {
        SectionText::parse("OEBPS/one.xhtml", html.as_bytes(), &crate::book::system_fonts())
    }

    #[test]
    fn blocks_lists_and_whitespace_read_as_electron_reads_them() {
        // As in Electron, a line's first space goes, even in <pre>.
        let section = text(
            "<html><head><title>T</title><link rel='stylesheet' href='style.css'/><style>p{}</style></head><body><h1>Title</h1><p>One\n   two <em>three</em></p><ul><li>First</li><li>Second</li></ul><script>x()</script><p>a<br/>b</p><pre>  kept\n  as is</pre></body></html>",
        );
        assert_eq!(section.text, "Title\n\nOne two three\n\n- First\n- Second\n\na\nb\n\n kept\n  as is\n\n");
    }

    #[test]
    fn ids_and_cfis_map_onto_the_text() {
        let section = text(r#"<html><body><h1 id="top">Title</h1><p id="second">Some words here.</p></body></html>"#);
        assert_eq!(section.id_offset("top"), Some(0));
        assert_eq!(section.id_offset("second"), Some("Title\n\n".len()));
        // /4 is <body>, /2 its first element (<h1>), /4 the <p>; :5 is in its text.
        let local = cfi::parse("epubcfi(/4/4/1:5)");
        assert_eq!(section.cfi_offset(&local), Some("Title\n\nSome ".len()));
    }
}
