//! Between Blitz's laid-out text and the DOM.
//!
//! Blitz lays out each inline formatting context (an *inline root*) as one
//! Parley layout of text concatenated from the DOM text nodes beneath it,
//! after CSS white-space collapsing and `text-transform`, with generated
//! text (list markers, `::before`/`::after`) mixed in. Positions in the
//! book are DOM positions (a text node and a UTF-16 offset), as in a CFI, so
//! each inline root gets a map between the two, built when first needed.
//!
//! The map replays the walk Blitz's `build_inline_layout_into` makes and
//! aligns each text node's characters with the laid-out text: whitespace
//! consumes laid-out whitespace when there is some (a collapsed run keeps
//! one space; preserved whitespace keeps all), other characters match
//! exactly or case-insensitively (`text-transform`), and anything the walk
//! doesn't know about (markers, generated content) is skipped by searching
//! ahead.

use blitz_dom::node::NodeData;
use blitz_dom::{BaseDocument, NodeId};
use style::values::computed::Display;
use style::values::specified::box_::{DisplayInside, DisplayOutside};

/// One DOM text node's place in the laid-out text.
#[derive(Clone, Debug)]
pub struct NodeText {
    pub node: NodeId,
    /// The laid-out byte offset of each UTF-16 unit, and one past the end.
    pub units: Vec<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct TextMap {
    pub nodes: Vec<NodeText>,
    pub text_len: usize,
}

enum Item {
    /// Text from a DOM text node (`Some`), or generated (`None`).
    Text(Option<NodeId>, String),
    /// `<br>`: a preserved line feed.
    Break,
}

/// Elements Blitz lays out as atomic inline boxes (`is_inline_box_element`).
fn is_inline_box_element(name: &str) -> bool {
    matches!(name, "img" | "svg" | "canvas" | "video" | "embed" | "iframe" | "input" | "textarea" | "button")
}

fn display(doc: &BaseDocument, node: NodeId) -> Display {
    doc.tree()[node].primary_styles().map(|style| style.clone_display()).unwrap_or(Display::inline())
}

fn collect(doc: &BaseDocument, node: NodeId, generated: bool, items: &mut Vec<Item>) {
    let data = &doc.tree()[node];
    match &data.data {
        NodeData::Element(element) | NodeData::AnonymousBlock(element) => {
            let display = display(doc, node);
            match (display.outside(), display.inside()) {
                (DisplayOutside::None, DisplayInside::None) => {}
                (DisplayOutside::None, DisplayInside::Contents) => {
                    for &child in data.children.iter() {
                        collect(doc, child, generated, items);
                    }
                }
                (DisplayOutside::Inline, DisplayInside::Flow) => {
                    let name = &*element.name.local;
                    if is_inline_box_element(name) {
                    } else if name == "br" {
                        items.push(Item::Break);
                    } else {
                        if let Some(before) = data.before() {
                            collect(doc, before, true, items);
                        }
                        for &child in data.children.iter() {
                            collect(doc, child, generated, items);
                        }
                        if let Some(after) = data.after() {
                            collect(doc, after, true, items);
                        }
                    }
                }
                // Atomic inlines (inline-block, …) have their own layout.
                _ => {}
            }
        }
        NodeData::Text(text) => items.push(Item::Text((!generated).then_some(node), text.content.clone())),
        _ => {}
    }
}

/// The laid-out text of inline root `root`, if it has one.
pub fn layout_text(doc: &BaseDocument, root: NodeId) -> Option<&str> {
    doc.tree()[root].element_data()?.inline_layout_data.as_ref().map(|layout| layout.text.as_str())
}

impl TextMap {
    pub fn build(doc: &BaseDocument, root: NodeId) -> TextMap {
        let Some(out) = layout_text(doc, root) else { return TextMap::default() };
        let mut items = Vec::new();
        let data = &doc.tree()[root];
        if let Some(before) = data.before() {
            collect(doc, before, true, &mut items);
        }
        for &child in data.children.iter() {
            collect(doc, child, false, &mut items);
        }
        if let Some(after) = data.after() {
            collect(doc, after, true, &mut items);
        }
        align(out, &items)
    }

    /// The laid-out byte offset of a DOM position in this inline root.
    pub fn to_layout(&self, node: NodeId, unit: usize) -> Option<usize> {
        let text = self.nodes.iter().find(|text| text.node == node)?;
        Some(*text.units.get(unit).or(text.units.last())? as usize)
    }

    /// The DOM position at a laid-out byte offset: the last text node whose
    /// text starts at or before it, and the first unit at or after it there.
    pub fn to_dom(&self, byte: usize) -> Option<(NodeId, usize)> {
        let byte = byte as u32;
        let text = self.nodes.iter().rev().find(|text| text.units.first().is_some_and(|&start| start <= byte)).or(self.nodes.first())?;
        let unit = text.units.iter().position(|&offset| offset >= byte).unwrap_or(text.units.len() - 1);
        Some((text.node, unit))
    }

    pub fn contains(&self, node: NodeId) -> bool {
        self.nodes.iter().any(|text| text.node == node)
    }
}

fn align(out: &str, items: &[Item]) -> TextMap {
    let bytes = out.as_bytes();
    let mut at = 0usize;
    let char_at = |at: usize| out.get(at..).and_then(|rest| rest.chars().next());
    let mut nodes = Vec::new();
    for item in items {
        match item {
            Item::Break => {
                if char_at(at) == Some('\n') {
                    at += 1;
                }
            }
            Item::Text(node, text) => {
                let mut units = Vec::with_capacity(text.len() + 1);
                for c in text.chars() {
                    let here = at.min(bytes.len()) as u32;
                    if c.is_whitespace() {
                        if char_at(at).is_some_and(char::is_whitespace) {
                            at += char_at(at).map_or(1, char::len_utf8);
                        }
                    } else if let Some(found) = find_char(out, at, c) {
                        let start = found as u32;
                        for _ in 0..c.len_utf16() {
                            units.push(start);
                        }
                        at = found + out[found..].chars().next().map_or(1, char::len_utf8);
                        continue;
                    }
                    for _ in 0..c.len_utf16() {
                        units.push(here);
                    }
                }
                units.push(at.min(bytes.len()) as u32);
                if let Some(node) = node {
                    nodes.push(NodeText { node: *node, units });
                }
            }
        }
    }
    TextMap { nodes, text_len: out.len() }
}

/// Where `c` is in `out` from `at`: right there (exactly or ignoring case),
/// or a little further on, past generated text; `None` when it's not near.
fn find_char(out: &str, at: usize, c: char) -> Option<usize> {
    let same = |d: char| d == c || d.to_lowercase().eq(c.to_lowercase());
    let rest = out.get(at..)?;
    let mut chars = rest.char_indices();
    let (_, first) = chars.next()?;
    if same(first) {
        return Some(at);
    }
    // Generated text is short: a marker, a counter, a quote mark.
    for (offset, d) in rest.char_indices().take(64) {
        if same(d) {
            return Some(at + offset);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(out: &str, texts: &[&str]) -> Vec<Vec<u32>> {
        let items: Vec<Item> =
            texts.iter().enumerate().map(|(i, t)| Item::Text(Some(NodeId::from_u64(i as u64 + 1)), t.to_string())).collect();
        align(out, &items).nodes.into_iter().map(|n| n.units).collect()
    }

    #[test]
    fn collapsed_whitespace_maps_to_the_kept_space() {
        assert_eq!(map("a b", &["a  b"]), vec![vec![0, 1, 2, 2, 3]]);
        assert_eq!(map("a b", &["a ", " b"]), vec![vec![0, 1, 2], vec![2, 2, 3]]);
        assert_eq!(map("ab", &["\n  a", "b\n"]), vec![vec![0, 0, 0, 0, 1], vec![1, 2, 2]]);
    }

    #[test]
    fn preserved_whitespace_keeps_every_unit() {
        assert_eq!(map("a  b", &["a  b"]), vec![vec![0, 1, 2, 3, 4]]);
    }

    #[test]
    fn transforms_and_generated_text() {
        assert_eq!(map("HELLO", &["hello"]), vec![vec![0, 1, 2, 3, 4, 5]]);
        assert_eq!(map("• item", &["item"]), vec![vec![4, 5, 6, 7, 8]]);
    }

    #[test]
    fn utf16_units_and_wide_characters() {
        // "é" is 2 bytes, 1 unit; "𝄞" is 4 bytes, 2 units.
        assert_eq!(map("é𝄞x", &["é𝄞x"]), vec![vec![0, 2, 2, 6, 7]]);
    }
}
