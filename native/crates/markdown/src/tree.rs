//! The syntax tree: a flat, pre-order node array, as compact as Lezer's
//! buffers, with a cursor-like `Node` handle for navigation.

macro_rules! node_kinds {
    ($($name:ident),* $(,)?) => {
        /// A node type, named exactly as in `@lezer/markdown` and the
        /// extensions the editor enables.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[repr(u16)]
        pub enum NodeKind {
            $($name),*
        }

        impl NodeKind {
            /// Every kind, in declaration order.
            pub const ALL: &'static [NodeKind] = &[$(NodeKind::$name),*];

            /// Lezer's name for this node type.
            pub fn name(self) -> &'static str {
                match self {
                    $(NodeKind::$name => stringify!($name)),*
                }
            }

            /// The kind with Lezer's name `name`.
            pub fn from_name(name: &str) -> Option<NodeKind> {
                match name {
                    $(stringify!($name) => Some(NodeKind::$name),)*
                    _ => None,
                }
            }
        }
    };
}

node_kinds! {
    // CommonMark blocks (`Type` in markdown.ts).
    Document,
    CodeBlock,
    FencedCode,
    Blockquote,
    HorizontalRule,
    BulletList,
    OrderedList,
    ListItem,
    ATXHeading1,
    ATXHeading2,
    ATXHeading3,
    ATXHeading4,
    ATXHeading5,
    ATXHeading6,
    SetextHeading1,
    SetextHeading2,
    HTMLBlock,
    LinkReference,
    Paragraph,
    CommentBlock,
    ProcessingInstructionBlock,
    // CommonMark inline.
    Escape,
    Entity,
    HardBreak,
    Emphasis,
    StrongEmphasis,
    Link,
    Image,
    InlineCode,
    HTMLTag,
    Comment,
    ProcessingInstruction,
    Autolink,
    // Marks and leaves.
    HeaderMark,
    QuoteMark,
    ListMark,
    LinkMark,
    EmphasisMark,
    CodeMark,
    CodeText,
    CodeInfo,
    LinkTitle,
    LinkLabel,
    URL,
    // GFM.
    Strikethrough,
    StrikethroughMark,
    Table,
    TableHeader,
    TableRow,
    TableCell,
    TableDelimiter,
    Task,
    TaskMarker,
    // Subscript, Superscript, Emoji.
    Superscript,
    SuperscriptMark,
    Subscript,
    SubscriptMark,
    Emoji,
    // The editor's own extensions (src/notes/highlight-syntax.ts, src/math/syntax.ts).
    Highlight,
    HighlightMark,
    InlineMath,
    MathBlock,
}

/// One node in pre-order. `end` is the index just past this node's subtree,
/// so a node's children are `index + 1 .. end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawNode {
    pub kind: NodeKind,
    pub from: u32,
    pub to: u32,
    pub end: u32,
    /// Index of the parent; the root's parent is itself (0).
    pub parent: u32,
}

/// A parsed document. Index 0 is the `Document` node spanning the text.
/// Trees are equal when their nodes are (`sync` is bookkeeping).
#[derive(Clone, Debug, Default)]
pub struct Tree {
    nodes: Vec<RawNode>,
    /// The `Document` node's children, in order, so `resolve_inner` can
    /// find the top-level block holding a position by binary search: a
    /// long note has thousands, and scanning them for each `#tag` cost
    /// several milliseconds a keystroke (October 20, 2026).
    top: Vec<u32>,
    /// Where an incremental parse of a changed text may start and stop
    /// (`crate::parse_incremental`); empty for trees built from nodes.
    sync: Vec<crate::block::SyncPoint>,
}

impl PartialEq for Tree {
    fn eq(&self, other: &Tree) -> bool {
        self.nodes == other.nodes
    }
}

impl Eq for Tree {}

impl Tree {
    /// Builds a tree from pre-order nodes. The parser and tests use this;
    /// `end` and `parent` must be consistent (see `RawNode`).
    pub fn from_raw(nodes: Vec<RawNode>) -> Tree {
        Tree::with_sync(nodes, Vec::new())
    }

    pub(crate) fn with_sync(nodes: Vec<RawNode>, sync: Vec<crate::block::SyncPoint>) -> Tree {
        debug_assert!(nodes.first().is_some_and(|n| n.kind == NodeKind::Document));
        let mut top = Vec::new();
        if let Some(root) = nodes.first() {
            let mut child = 1;
            while child < root.end.min(nodes.len() as u32) {
                top.push(child);
                child = nodes[child as usize].end;
            }
        }
        Tree { nodes, top, sync }
    }

    pub(crate) fn sync(&self) -> &[crate::block::SyncPoint] {
        &self.sync
    }

    /// The sync points as `(pos, horizon, child)`, for tests.
    #[doc(hidden)]
    pub fn sync_points_for_test(&self) -> Vec<(u32, u32, u32)> {
        self.sync.iter().map(|s| (s.pos, s.horizon, s.child)).collect()
    }

    pub fn raw(&self) -> &[RawNode] {
        &self.nodes
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn root(&self) -> Node<'_> {
        Node { tree: self, index: 0 }
    }

    /// The indices of the `Document` node's children, in order.
    pub fn top_level(&self) -> &[u32] {
        &self.top
    }

    pub fn node(&self, index: u32) -> Node<'_> {
        Node { tree: self, index }
    }

    /// Every node in pre-order (document order, parents before children).
    pub fn iter(&self) -> impl Iterator<Item = Node<'_>> {
        (0..self.nodes.len() as u32).map(move |index| Node { tree: self, index })
    }

    /// The innermost node at `pos`, like Lezer's `resolveInner(pos, side)`:
    /// with `side < 0` it enters nodes that end at `pos`, with `side > 0`
    /// nodes that start at `pos`, and with `side == 0` neither (the node must
    /// strictly contain `pos`).
    pub fn resolve_inner(&self, pos: u32, side: i8) -> Node<'_> {
        let enters = |n: &RawNode| match side {
            s if s < 0 => n.from < pos && n.to >= pos,
            s if s > 0 => n.from <= pos && n.to > pos,
            _ => n.from < pos && n.to > pos,
        };
        // The top-level block holding `pos`: siblings don't overlap, so only
        // those ending at or after `pos` and starting at or before it can be
        // entered, and they are contiguous in `top`.
        let past = self.top.partition_point(|&i| self.nodes[i as usize].from <= pos);
        let first = self.top[..past].partition_point(|&i| self.nodes[i as usize].to < pos);
        let Some(&(mut current)) = self.top[first..past].iter().find(|&&i| enters(&self.nodes[i as usize])) else {
            return Node { tree: self, index: 0 };
        };
        'descend: loop {
            let parent = self.nodes[current as usize];
            let mut child = current + 1;
            while child < parent.end {
                let node = self.nodes[child as usize];
                if node.from > pos {
                    break;
                }
                if enters(&node) {
                    current = child;
                    continue 'descend;
                }
                child = node.end;
            }
            return Node { tree: self, index: current };
        }
    }
}

/// A node in a `Tree`, with navigation like Lezer's `SyntaxNode`.
#[derive(Clone, Copy)]
pub struct Node<'t> {
    tree: &'t Tree,
    index: u32,
}

impl PartialEq for Node<'_> {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.tree, other.tree) && self.index == other.index
    }
}

impl Eq for Node<'_> {}

impl std::fmt::Debug for Node<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}({}..{})", self.name(), self.from(), self.to())
    }
}

impl<'t> Node<'t> {
    fn raw(&self) -> &'t RawNode {
        &self.tree.nodes[self.index as usize]
    }

    pub fn index(&self) -> u32 {
        self.index
    }

    pub fn tree(&self) -> &'t Tree {
        self.tree
    }

    pub fn kind(&self) -> NodeKind {
        self.raw().kind
    }

    pub fn name(&self) -> &'static str {
        self.kind().name()
    }

    pub fn is(&self, kind: NodeKind) -> bool {
        self.kind() == kind
    }

    pub fn from(&self) -> u32 {
        self.raw().from
    }

    pub fn to(&self) -> u32 {
        self.raw().to
    }

    pub fn parent(&self) -> Option<Node<'t>> {
        (self.index != 0).then(|| Node { tree: self.tree, index: self.raw().parent })
    }

    /// Ancestors from the parent up to the document.
    pub fn ancestors(&self) -> impl Iterator<Item = Node<'t>> {
        std::iter::successors(self.parent(), |node| node.parent())
    }

    pub fn first_child(&self) -> Option<Node<'t>> {
        (self.index + 1 < self.raw().end).then(|| Node { tree: self.tree, index: self.index + 1 })
    }

    pub fn last_child(&self) -> Option<Node<'t>> {
        self.children().last()
    }

    pub fn next_sibling(&self) -> Option<Node<'t>> {
        let parent = self.parent()?;
        let next = self.raw().end;
        (next < parent.raw().end).then(|| Node { tree: self.tree, index: next })
    }

    pub fn prev_sibling(&self) -> Option<Node<'t>> {
        let parent = self.parent()?;
        parent.children().take_while(|child| child.index < self.index).last()
    }

    pub fn children(&self) -> Children<'t> {
        Children { tree: self.tree, next: self.index + 1, end: self.raw().end }
    }

    /// The first direct child of `kind`, like Lezer's `getChild`.
    pub fn child(&self, kind: NodeKind) -> Option<Node<'t>> {
        self.children().find(|child| child.is(kind))
    }

    /// Direct children of `kind`, like Lezer's `getChildren`.
    pub fn children_of(&self, kind: NodeKind) -> impl Iterator<Item = Node<'t>> {
        self.children().filter(move |child| child.is(kind))
    }

    /// This node and its descendants in pre-order.
    pub fn descendants(&self) -> impl Iterator<Item = Node<'t>> {
        let tree = self.tree;
        (self.index..self.raw().end).map(move |index| Node { tree, index })
    }
}

/// Direct children of a node, in order.
#[derive(Clone)]
pub struct Children<'t> {
    tree: &'t Tree,
    next: u32,
    end: u32,
}

impl<'t> Iterator for Children<'t> {
    type Item = Node<'t>;

    fn next(&mut self) -> Option<Node<'t>> {
        if self.next >= self.end {
            return None;
        }
        let node = Node { tree: self.tree, index: self.next };
        self.next = self.tree.nodes[self.next as usize].end;
        Some(node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "- a\n" as Document > BulletList > ListItem > (ListMark, Paragraph).
    fn sample() -> Tree {
        let n = |kind, from, to, end, parent| RawNode { kind, from, to, end, parent };
        Tree::from_raw(vec![
            n(NodeKind::Document, 0, 4, 5, 0),
            n(NodeKind::BulletList, 0, 3, 5, 0),
            n(NodeKind::ListItem, 0, 3, 5, 1),
            n(NodeKind::ListMark, 0, 1, 4, 2),
            n(NodeKind::Paragraph, 2, 3, 5, 2),
        ])
    }

    #[test]
    fn navigation() {
        let tree = sample();
        let item = tree.node(2);
        assert_eq!(item.child(NodeKind::ListMark).map(|n| n.from()), Some(0));
        assert_eq!(item.children().count(), 2);
        assert_eq!(tree.node(3).next_sibling().map(|n| n.kind()), Some(NodeKind::Paragraph));
        assert_eq!(tree.node(4).prev_sibling().map(|n| n.kind()), Some(NodeKind::ListMark));
        assert_eq!(tree.node(4).ancestors().map(|n| n.kind()).collect::<Vec<_>>(), [
            NodeKind::ListItem,
            NodeKind::BulletList,
            NodeKind::Document
        ]);
    }

    #[test]
    fn resolve_inner_sides() {
        let tree = sample();
        assert_eq!(tree.resolve_inner(3, -1).kind(), NodeKind::Paragraph);
        assert_eq!(tree.resolve_inner(2, 1).kind(), NodeKind::Paragraph);
        assert_eq!(tree.resolve_inner(2, -1).kind(), NodeKind::ListItem);
        assert_eq!(tree.resolve_inner(4, -1).kind(), NodeKind::Document);
    }

    #[test]
    fn names_round_trip() {
        for kind in NodeKind::ALL {
            assert_eq!(NodeKind::from_name(kind.name()), Some(*kind));
        }
    }

    /// `resolve_inner` with the top level searched by bisection finds what
    /// the plain descent from the root finds, at every position and side.
    #[test]
    fn resolve_inner_matches_a_linear_descent() {
        let text = "# Title\n\nSome *text* with #tag and `code`.\n\n- a\n  - b #x\n- c\n\n> [!info] T\n> body\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\n```rust\nfn x() {}\n```\n\n$$\nx^2\n$$\n\nend";
        let tree = crate::parse(text);
        let linear = |pos: u32, side: i8| {
            let enters = |n: &RawNode| match side {
                s if s < 0 => n.from < pos && n.to >= pos,
                s if s > 0 => n.from <= pos && n.to > pos,
                _ => n.from < pos && n.to > pos,
            };
            let nodes = tree.raw();
            let mut current = 0u32;
            'descend: loop {
                let parent = nodes[current as usize];
                let mut child = current + 1;
                while child < parent.end {
                    let node = nodes[child as usize];
                    if node.from > pos {
                        break;
                    }
                    if enters(&node) {
                        current = child;
                        continue 'descend;
                    }
                    child = node.end;
                }
                return current;
            }
        };
        for pos in 0..=text.len() as u32 {
            for side in [-1, 0, 1] {
                assert_eq!(tree.resolve_inner(pos, side).index, linear(pos, side), "pos {pos} side {side}");
            }
        }
    }
}
