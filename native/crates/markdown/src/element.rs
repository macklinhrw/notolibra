//! Port of `Element` and `injectMarks` from `@lezer/markdown/src/markdown.ts`.
//!
//! Lezer composes nodes as `Element`s (and `Buffer`s/`Tree`s built from
//! them). The port keeps one owned `Element` tree with absolute positions
//! and flattens it into the pre-order `RawNode` array at the end.

use crate::tree::{NodeKind, RawNode};

#[derive(Clone, Debug)]
pub(crate) struct Element {
    pub kind: NodeKind,
    pub from: usize,
    pub to: usize,
    pub children: Vec<Element>,
}

#[inline]
pub(crate) fn elt(kind: NodeKind, from: usize, to: usize) -> Element {
    Element {
        kind,
        from,
        to,
        children: Vec::new(),
    }
}

#[inline]
pub(crate) fn elt_with(kind: NodeKind, from: usize, to: usize, children: Vec<Element>) -> Element {
    Element {
        kind,
        from,
        to,
        children,
    }
}

/// `injectMarks`: inserts composite-block markers (such as blockquote `>`
/// marks inside a paragraph) into an element list, descending into the
/// element that covers a mark.
pub(crate) fn inject_marks(elements: Vec<Element>, marks: &[Element]) -> Vec<Element> {
    if marks.is_empty() {
        return elements;
    }
    if elements.is_empty() {
        return marks.to_vec();
    }
    let mut elts = elements;
    let mut ei = 0;
    for mark in marks {
        while ei < elts.len() && elts[ei].to < mark.to {
            ei += 1;
        }
        if ei < elts.len() && elts[ei].from < mark.from {
            // The JS recurses with `injectMarks(e.children, [mark])`; descend
            // iteratively instead so deep inline nesting can't overflow.
            let mut level = &mut elts[ei].children;
            loop {
                let mut k = 0;
                while k < level.len() && level[k].to < mark.to {
                    k += 1;
                }
                if k < level.len() && level[k].from < mark.from {
                    level = &mut level[k].children;
                } else {
                    level.insert(k, mark.clone());
                    break;
                }
            }
        } else {
            elts.insert(ei, mark.clone());
            ei += 1;
        }
    }
    elts
}

/// Flattens the document element into pre-order nodes. Iterative, and it
/// moves children out as it goes, so deep nesting neither recurses here nor
/// when the elements drop.
pub(crate) fn flatten(root: Element) -> Vec<RawNode> {
    let mut nodes = Vec::with_capacity(256);
    nodes.push(RawNode {
        kind: root.kind,
        from: root.from as u32,
        to: root.to as u32,
        end: 0,
        parent: 0,
    });
    flatten_children(root.children, &mut nodes);
    nodes[0].end = nodes.len() as u32;
    nodes
}

/// Appends `children` of the root (node 0) and their descendants to
/// `nodes` in pre-order, as [`flatten`] does; the root's `end` is left to
/// the caller.
pub(crate) fn flatten_children(children: Vec<Element>, nodes: &mut Vec<RawNode>) {
    let mut stack: Vec<(std::vec::IntoIter<Element>, u32)> = vec![(children.into_iter(), 0)];
    while let Some((iter, parent)) = stack.last_mut() {
        let parent = *parent;
        match iter.next() {
            Some(child) => {
                let index = nodes.len() as u32;
                nodes.push(RawNode {
                    kind: child.kind,
                    from: child.from as u32,
                    to: child.to as u32,
                    end: 0,
                    parent,
                });
                stack.push((child.children.into_iter(), index));
            }
            None => {
                stack.pop();
                if parent != 0 {
                    nodes[parent as usize].end = nodes.len() as u32;
                }
            }
        }
    }
}
