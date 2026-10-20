//! Rust port of `@lezer/markdown` (MIT, Copyright (C) 2020 Marijn Haverbeke
//! and others; see `LICENSE-LEZER`) with the Notolibra editor's
//! configuration: CommonMark, GFM (tables, task lists, strikethrough,
//! autolinks), Subscript, Superscript, Emoji, `==highlight==` and `$`/`$$`
//! math, matching `markdown({ base: markdownLanguage, extensions: [mathSyntax,
//! highlightSyntax] })` in `src/components/MarkdownEditor.tsx`.
//!
//! The tree has the same node names and boundaries as Lezer's, so rules
//! written against the Electron editor's tree port directly. Positions are
//! UTF-8 byte offsets into the parsed text (Lezer's are UTF-16 indices; the
//! golden tests convert). See `docs/native-editor.md`.
//!
//! This file is the public API contract other crates code against.

mod block;
mod chars;
mod element;
mod html;
mod inline;
mod tree;
mod unicode;

pub use tree::{Children, Node, NodeKind, RawNode, Tree};

/// Parses a whole document.
pub fn parse(text: &str) -> Tree {
    assert!(
        text.len() < u32::MAX as usize,
        "documents are limited to 4 GiB"
    );
    let blocks = block::parse_blocks(text, 0, 0, 0, &|_| None);
    let to = blocks.children.last().map_or(blocks.end, |c| blocks.end.max(c.to));
    let mut nodes = Vec::with_capacity(256);
    nodes.push(RawNode { kind: NodeKind::Document, from: 0, to: to as u32, end: 0, parent: 0 });
    element::flatten_children(blocks.children, &mut nodes);
    nodes[0].end = nodes.len() as u32;
    Tree::with_sync(nodes, blocks.sync)
}

thread_local! {
    static LAST_REPARSE: std::cell::Cell<Option<(usize, usize)>> = const { std::cell::Cell::new(None) };
}

/// The span of the new text the last [`parse_incremental`] on this thread
/// parsed again (`None` after a full parse), for tests.
#[doc(hidden)]
pub fn last_reparse_for_test() -> Option<(usize, usize)> {
    LAST_REPARSE.with(|last| last.get())
}

/// How a text changed: the old and new texts agree before `from`, and from
/// `old_to` in the old text on with `new_to` in the new one on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edit {
    pub from: usize,
    pub old_to: usize,
    pub new_to: usize,
}

impl Edit {
    /// This change followed by `next` (positioned in the text this one made).
    pub fn then(self, next: Edit) -> Edit {
        let end = self.new_to.max(next.old_to);
        Edit {
            from: self.from.min(next.from),
            old_to: end - self.new_to + self.old_to,
            new_to: end - next.old_to + next.new_to,
        }
    }
}

/// Parses `text`, a changed version of the text `old` was parsed from,
/// reusing what the change can't affect: the same tree as [`parse`].
///
/// The block parser's state at a [`block::SyncPoint`] is just its position,
/// so parsing resumes at the last such point the old parse reached before
/// reading anything at or after `edit.from`, and stops at the first one
/// after the change that the old parse also had at the same place in the
/// unchanged text: from there both parses are the same, shifted. Unlike
/// Lezer's fragment reuse this needs no judgement of which blocks a change
/// can reach (`docs/native-editor.md`).
pub fn parse_incremental(text: &str, old: &Tree, edit: Edit) -> Tree {
    assert!(
        text.len() < u32::MAX as usize,
        "documents are limited to 4 GiB"
    );
    let sync = old.sync();
    let resume = sync.partition_point(|s| s.horizon as usize <= edit.from);
    if resume == 0 {
        LAST_REPARSE.with(|last| last.set(None));
        return parse(text);
    }
    let start = sync[resume - 1];
    let delta = edit.new_to as i64 - edit.old_to as i64;
    let stop = |pos: usize| -> Option<usize> {
        if pos < edit.new_to {
            return None;
        }
        let old_pos = pos as i64 - delta;
        let at = sync.partition_point(|s| (s.pos as i64) < old_pos);
        sync.get(at).filter(|s| s.pos as i64 == old_pos).map(|_| at)
    };
    let blocks = block::parse_blocks(text, start.pos as usize, start.horizon as usize, start.child, &stop);
    LAST_REPARSE.with(|last| last.set(Some((start.pos as usize, if blocks.stopped.is_some() { blocks.end } else { text.len() }))));

    let old_nodes = old.raw();
    let top = old.top_level();
    let node_of = |child: u32| top.get(child as usize).map_or(old_nodes.len(), |&index| index as usize);
    let prefix_end = node_of(start.child);
    let mut nodes = Vec::with_capacity(old_nodes.len() + 64);
    nodes.push(old_nodes[0]);
    nodes.extend_from_slice(&old_nodes[1..prefix_end]);
    let parsed = blocks.children.len() as u32;
    // `finish`'s end without a stop: the last line's start, or the last
    // block's end if later.
    let last_to = match blocks.children.last() {
        Some(last) => Some(last.to as u32),
        None => start.child.checked_sub(1).map(|last| old_nodes[node_of(last)].to),
    };
    element::flatten_children(blocks.children, &mut nodes);
    let mut new_sync = Vec::with_capacity(sync.len() + blocks.sync.len());
    new_sync.extend_from_slice(&sync[..resume - 1]);
    new_sync.extend_from_slice(&blocks.sync);
    let doc_to = match blocks.stopped {
        Some(at) => {
            let reused = sync[at].child;
            let suffix = node_of(reused);
            let shift = nodes.len() as i64 - suffix as i64;
            let moved = |pos: u32| (pos as i64 + delta) as u32;
            nodes.extend(old_nodes[suffix..].iter().map(|node| RawNode {
                kind: node.kind,
                from: moved(node.from),
                to: moved(node.to),
                end: (node.end as i64 + shift) as u32,
                parent: if node.parent == 0 { 0 } else { (node.parent as i64 + shift) as u32 },
            }));
            let children = (start.child + parsed) as i64 - reused as i64;
            new_sync.extend(sync[at..].iter().map(|s| block::SyncPoint {
                pos: moved(s.pos),
                horizon: moved(s.horizon).max(blocks.horizon as u32),
                child: (s.child as i64 + children) as u32,
            }));
            moved(old_nodes[0].to)
        }
        None => last_to.map_or(blocks.end as u32, |to| to.max(blocks.end as u32)),
    };
    nodes[0] = RawNode { kind: NodeKind::Document, from: 0, to: doc_to, end: nodes.len() as u32, parent: 0 };
    Tree::with_sync(nodes, new_sync)
}

/// Whether a link reference label (its raw source) is defined.
pub type Defined<'a> = &'a dyn Fn(&str) -> bool;

/// How a parse departs from the editor's: micromark's reference links and
/// list interruption (`defined`), CommonMark alone (`plain`), and neither
/// `$` math nor GFM URL literals (`remark`: remark-gfm finds those after
/// parsing, by its own rules).
#[derive(Clone, Copy, Default)]
pub(crate) struct Mode<'a> {
    pub defined: Option<Defined<'a>>,
    pub plain: bool,
    pub remark: bool,
}

/// Parses with CommonMark alone, `@lezer/markdown`'s base `parser`: no GFM
/// or editor extensions. Unlike Lezer, which can't know a document's
/// definitions, a reference link or image (`[text]`, `[text][]`,
/// `[text][label]`) is a `Link`/`Image` only when `defined(label)`;
/// otherwise its brackets are text and earlier openers stay usable, as in
/// CommonMark's algorithm and micromark (the Electron app's
/// `mdast-util-from-markdown`). Callers find the labels with a first parse
/// (`LinkReference` blocks don't depend on inline content).
pub fn parse_commonmark(text: &str, defined: Defined<'_>) -> Tree {
    parse_micromark(text, defined, false)
}

/// [`parse_commonmark`]'s reference links and list interruption, with the
/// editor's extensions when `extensions` is set, except math and GFM's URL
/// literals: close to how remark-gfm reads (it has no math, and links URL
/// literals after parsing by its own rules, which callers apply).
pub fn parse_micromark(text: &str, defined: Defined<'_>, extensions: bool) -> Tree {
    assert!(
        text.len() < u32::MAX as usize,
        "documents are limited to 4 GiB"
    );
    let doc = block::parse_document(text, Mode { defined: Some(defined), plain: !extensions, remark: true });
    Tree::from_raw(element::flatten(doc))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deep nesting must not overflow the (2 MiB) test-thread stack:
    /// flattening, mark injection and dropping are all iterative.
    #[test]
    fn deep_nesting() {
        let n = 20_000;
        let text = format!("> {}b\n> {}\n", "*a ".repeat(n), " c*".repeat(n));
        let tree = parse(&text);
        assert_eq!(
            tree.raw()
                .iter()
                .filter(|node| node.kind == NodeKind::Emphasis)
                .count(),
            n
        );
        assert!(
            tree.raw()
                .iter()
                .any(|node| node.kind == NodeKind::QuoteMark && node.from > 2)
        );
        let quotes = format!("{} a\n", ">".repeat(n));
        assert_eq!(
            parse(&quotes)
                .raw()
                .iter()
                .filter(|node| node.kind == NodeKind::Blockquote)
                .count(),
            n
        );
    }

    #[test]
    fn root_spans_text() {
        for text in ["", "\n", "a", "# h\n\n- x\n", "> q\n>"] {
            let tree = parse(text);
            assert_eq!(
                (tree.root().from(), tree.root().to()),
                (0, text.len() as u32)
            );
        }
    }
}
