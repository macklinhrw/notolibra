//! Word-beginning emphasis in a section's DOM (`applyBionic`, bionic.ts):
//! each emphasised prefix is wrapped in an `sb-bionic` element, which CFIs
//! treat as transparent (`epub::cfi::INJECTED_TAG`), so positions,
//! highlights and bookmarks are the same with emphasis on or off. Turning it
//! off reloads the section from the book rather than unwrapping in place
//! (bionic.ts unwraps to keep the browser's live ranges; nothing here holds
//! ranges across a reload).

use blitz_dom::node::NodeData;
use blitz_dom::{BaseDocument, NodeId, QualName, local_name, ns};
use epub::bionic::{SKIPPED_TAGS, Strength, fixations, is_unspaced_language};

/// Wraps the fixations of every prose text node; true when anything changed.
/// Styles must be resolved (it reads computed font weights).
pub fn apply(doc: &mut BaseDocument, strength: Strength) -> bool {
    let Some(body) = doc.find_body_node().map(|node| node.id) else { return false };
    let mut texts: Vec<(NodeId, String)> = Vec::new();
    let mut stack = vec![body];
    while let Some(id) = stack.pop() {
        let node = &doc.tree()[id];
        match &node.data {
            NodeData::Element(element) => {
                if SKIPPED_TAGS.contains(&&*element.name.local) {
                    continue;
                }
                stack.extend(node.children.iter().rev().copied());
            }
            NodeData::Text(text) if !text.content.trim().is_empty() => {
                if node.parent.is_some_and(|parent| is_prose(doc, parent)) {
                    texts.push((id, text.content.clone()));
                }
            }
            _ => {}
        }
    }
    let mut changed = false;
    let mut mutator = doc.mutate();
    for (node, text) in texts {
        let spans = fixations(&text, strength);
        if spans.is_empty() {
            continue;
        }
        let mut parts = Vec::new();
        let mut at = 0;
        for (start, end) in spans {
            if start > at {
                parts.push(mutator.create_text_node(&text[at..start]));
            }
            let mark =
                mutator.create_element(QualName::new(None, ns!(html), blitz_dom::LocalName::from(epub::cfi::INJECTED_TAG)), Vec::new());
            let inner = mutator.create_text_node(&text[start..end]);
            mutator.append_children(mark, &[inner]);
            parts.push(mark);
            at = end;
        }
        if at < text.len() {
            parts.push(mutator.create_text_node(&text[at..]));
        }
        mutator.replace_node_with(node, &parts);
        changed = true;
    }
    drop(mutator);
    changed
}

/// Already-bold text gains nothing from more weight; scripts without spaced
/// word beginnings are left alone (`isProse`).
fn is_prose(doc: &BaseDocument, element: NodeId) -> bool {
    let node = &doc.tree()[element];
    let weight = node.primary_styles().map_or(400., |style| style.get_font().font_weight.value());
    if weight >= 600. {
        return false;
    }
    let mut lang = None;
    let mut at = Some(element);
    while let Some(id) = at {
        let data = &doc.tree()[id];
        if let Some(value) = data.attr(local_name!("lang")) {
            lang = Some(value.to_owned());
            break;
        }
        at = data.parent;
    }
    !lang.is_some_and(|lang| is_unspaced_language(&lang))
}
