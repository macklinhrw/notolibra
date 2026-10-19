//! EPUB CFIs over Blitz's DOM: [`epub::cfi::Dom`] for a chapter document.
//!
//! Only the DOM tree counts (`Node::children`): anonymous blocks and
//! pseudo-elements live in Blitz's layout tree and never appear here, so a
//! CFI names the same node it names in the Electron reader's sanitized
//! document. Text offsets are UTF-16 code units, as in JavaScript.

use blitz_dom::node::NodeData;
use blitz_dom::{BaseDocument, NodeId};
use epub::cfi::{Dom, NodeType};

pub struct ChapterDom<'a>(pub &'a BaseDocument);

impl<'a> ChapterDom<'a> {
    pub fn text(&self, node: NodeId) -> Option<&'a str> {
        match &self.0.tree()[node].data {
            NodeData::Text(text) => Some(&text.content),
            _ => None,
        }
    }
}

impl Dom for ChapterDom<'_> {
    type Node = NodeId;

    fn document_element(&self) -> NodeId {
        self.0.root_element().id
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.0.tree()[node].parent
    }

    fn child_nodes(&self, node: NodeId) -> Vec<NodeId> {
        self.0.tree()[node].children.iter().copied().collect()
    }

    fn node_type(&self, node: NodeId) -> NodeType {
        match &self.0.tree()[node].data {
            NodeData::Element(_) => NodeType::Element,
            NodeData::Text(_) => NodeType::Text,
            _ => NodeType::Other,
        }
    }

    fn local_name(&self, node: NodeId) -> Option<String> {
        match &self.0.tree()[node].data {
            NodeData::Element(element) => Some(element.name.local.to_string()),
            _ => None,
        }
    }

    fn id(&self, node: NodeId) -> Option<String> {
        match &self.0.tree()[node].data {
            NodeData::Element(element) => element.attr(blitz_dom::local_name!("id")).map(str::to_owned),
            _ => None,
        }
    }

    fn text_len(&self, node: NodeId) -> usize {
        self.text(node).map_or(0, |text| text.encode_utf16().count())
    }

    fn element_by_id(&self, id: &str) -> Option<NodeId> {
        // `getElementById`: the first element in tree order.
        let mut stack = vec![self.0.root_node().id];
        while let Some(node) = stack.pop() {
            let data = &self.0.tree()[node];
            if let NodeData::Element(element) = &data.data
                && element.attr(blitz_dom::local_name!("id")) == Some(id)
            {
                return Some(node);
            }
            stack.extend(data.children.iter().rev().copied());
        }
        None
    }
}

/// The byte offset of UTF-16 offset `units` in `text` (clamped).
pub fn utf16_to_byte(text: &str, units: usize) -> usize {
    let mut count = 0;
    for (index, c) in text.char_indices() {
        if count >= units {
            return index;
        }
        count += c.len_utf16();
    }
    text.len()
}

/// The UTF-16 offset of byte offset `byte` in `text`.
pub fn byte_to_utf16(text: &str, byte: usize) -> usize {
    text[..byte.min(text.len())].encode_utf16().count()
}

/// Every node of `root`'s subtree in tree order (pre-order), with each
/// node's position, for comparing boundaries in document order.
pub fn document_order(doc: &BaseDocument) -> std::collections::HashMap<NodeId, usize> {
    let mut order = std::collections::HashMap::new();
    let mut stack = vec![doc.root_node().id];
    while let Some(node) = stack.pop() {
        order.insert(node, order.len());
        stack.extend(doc.tree()[node].children.iter().rev().copied());
    }
    order
}
