//! Reading view's vertical rhythm. The Electron app renders Reading view as
//! HTML (`FoldableMarkdown`), so blank source lines take no space and blocks
//! are separated by their CSS margins (`.markdown` in src/styles.css),
//! collapsing as CSS margins do. This computes, per source line, the space
//! above it and whether it shows at all, so the line layout can match.

use markdown::{Node, NodeKind, Tree};
use std::ops::Range;

/// A block's margins and paddings, top and bottom, in pixels.
#[derive(Clone, Copy, Default)]
struct BoxEdges {
    margin_top: f32,
    margin_bottom: f32,
    padding_top: f32,
    padding_bottom: f32,
}

fn heading(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::ATXHeading1
            | NodeKind::ATXHeading2
            | NodeKind::ATXHeading3
            | NodeKind::ATXHeading4
            | NodeKind::ATXHeading5
            | NodeKind::ATXHeading6
            | NodeKind::SetextHeading1
            | NodeKind::SetextHeading2
    )
}

/// Blocks that hold other blocks; every other block kind covers its lines.
fn container(kind: NodeKind) -> bool {
    matches!(kind, NodeKind::Document | NodeKind::BulletList | NodeKind::OrderedList | NodeKind::ListItem | NodeKind::Blockquote)
}

fn block(kind: NodeKind) -> bool {
    container(kind)
        || heading(kind)
        || matches!(
            kind,
            NodeKind::Paragraph
                | NodeKind::Task
                | NodeKind::FencedCode
                | NodeKind::CodeBlock
                | NodeKind::HorizontalRule
                | NodeKind::HTMLBlock
                | NodeKind::Table
                | NodeKind::MathBlock
                | NodeKind::LinkReference
                | NodeKind::CommentBlock
                | NodeKind::ProcessingInstructionBlock
        )
}

/// CommonMark's loose list: items separated by a blank line, or an item
/// whose direct children have a blank line between them. Loose items wrap
/// their text in `<p>`, which brings its 1em bottom margin.
fn loose(text: &str, list: Node<'_>) -> bool {
    let blank_between = |a: u32, b: u32| {
        let gap = &text[a as usize..b.max(a) as usize];
        gap.split('\n').skip(1).any(|line| line.trim().is_empty()) && gap.matches('\n').count() >= 2
    };
    let items: Vec<Node<'_>> = list.children().filter(|n| n.is(NodeKind::ListItem)).collect();
    items.windows(2).any(|pair| blank_between(pair[0].to(), pair[1].from()))
        || items.iter().any(|item| {
            let blocks: Vec<Node<'_>> = item.children().filter(|n| block(n.kind())).collect();
            blocks.windows(2).any(|pair| blank_between(pair[0].to(), pair[1].from()))
        })
}

/// T3 Code's `.chat-markdown` block margin (`0.65rem`, upstream 67eebaca2),
/// on the pixel grid.
const CHAT_BLOCK: f32 = 10.;

/// Chat's rules for one block (T3 Code's `.chat-markdown`, `index.css`
/// at 67eebaca2): paragraphs, lists, quotes, code, tables and display math
/// 10 px above and below, headings 20 above and 8 below, rules 16; a
/// tight list item's text and a nested list none.
fn chat_edges(text: &str, node: Node<'_>) -> BoxEdges {
    let kind = node.kind();
    let parent = node.parent().map(|p| p.kind());
    let margins = |top: f32, bottom: f32| BoxEdges { margin_top: top, margin_bottom: bottom, ..Default::default() };
    if heading(kind) {
        return margins(20., 8.);
    }
    match kind {
        NodeKind::Paragraph | NodeKind::Task => {
            let tight =
                node.parent().filter(|p| p.is(NodeKind::ListItem)).and_then(|item| item.parent()).is_some_and(|list| !loose(text, list));
            if tight { margins(0., 0.) } else { margins(CHAT_BLOCK, CHAT_BLOCK) }
        }
        NodeKind::BulletList | NodeKind::OrderedList => {
            if parent == Some(NodeKind::ListItem) {
                margins(0., 0.)
            } else {
                margins(CHAT_BLOCK, CHAT_BLOCK)
            }
        }
        // `li + li { margin-top: 0.25rem }`, as 2 + 2.
        NodeKind::ListItem => BoxEdges { padding_top: 2., padding_bottom: 2., ..Default::default() },
        NodeKind::Blockquote | NodeKind::FencedCode | NodeKind::CodeBlock | NodeKind::MathBlock | NodeKind::Table => {
            margins(CHAT_BLOCK, CHAT_BLOCK)
        }
        NodeKind::HorizontalRule => margins(16., 16.),
        _ => BoxEdges::default(),
    }
}

/// The `.markdown` rules for one block.
fn edges(text: &str, node: Node<'_>) -> BoxEdges {
    let kind = node.kind();
    let parent = node.parent().map(|p| p.kind());
    let margins = |top: f32, bottom: f32| BoxEdges { margin_top: top, margin_bottom: bottom, ..Default::default() };
    if heading(kind) {
        // `.markdown h1…h6 { margin: 4px 0 8px }`
        return margins(4., 8.);
    }
    match kind {
        // `.markdown p { margin: 0 0 1em }`; a tight list item's text has no `<p>`.
        NodeKind::Paragraph | NodeKind::Task => {
            let tight =
                node.parent().filter(|p| p.is(NodeKind::ListItem)).and_then(|item| item.parent()).is_some_and(|list| !loose(text, list));
            margins(0., if tight { 0. } else { 16. })
        }
        // `.markdown ul, .markdown ol { margin: 4px 0 }`; `li > ul { margin: 0 }`.
        NodeKind::BulletList | NodeKind::OrderedList => {
            if parent == Some(NodeKind::ListItem) {
                margins(0., 0.)
            } else {
                margins(4., 4.)
            }
        }
        // `.markdown li { padding: 2px 0; margin: 0 }`
        NodeKind::ListItem => BoxEdges { padding_top: 2., padding_bottom: 2., ..Default::default() },
        // `.markdown blockquote { margin: 1em 0 }`
        NodeKind::Blockquote => margins(16., 16.),
        // The user agent's `pre { margin: 1em 0 }`; KaTeX display math likewise.
        NodeKind::FencedCode | NodeKind::CodeBlock | NodeKind::MathBlock => margins(16., 16.),
        // `.markdown hr { margin: 1.5em 0 }`
        NodeKind::HorizontalRule => margins(24., 24.),
        _ => BoxEdges::default(),
    }
}

/// One line's place in Reading view's rhythm.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rhythm {
    /// Space above the line: the collapsed margins and paddings.
    pub gap: f32,
    /// How much of `gap` lies outside the line's box, so backgrounds and the
    /// quote bar start below it. Inside a continuing quote the bar runs
    /// through the gap.
    pub outside: f32,
    /// Blank lines and quote markers between blocks render nothing.
    pub shown: bool,
}

/// Per line: its [`Rhythm`], by Reading view's rules or (`chat`) a chat
/// reply's denser ones.
pub fn rhythm(text: &str, tree: &Tree, lines: &[Range<u32>], chat: bool) -> Vec<Rhythm> {
    let line_of = |pos: u32| lines.partition_point(|line| line.start <= pos).saturating_sub(1);
    let mut covered = vec![false; lines.len()];
    // Per line: blocks opening there (outer first) and closing there (inner first).
    let mut opening: Vec<Vec<BoxEdges>> = vec![Vec::new(); lines.len()];
    let mut closing: Vec<Vec<BoxEdges>> = vec![Vec::new(); lines.len()];
    let root = tree.root();
    let mut stack: Vec<Node<'_>> = root.children().collect();
    stack.reverse();
    let first_block = root.children().find(|n| block(n.kind())).map(|n| n.from());
    let mut quotes: Vec<(usize, usize)> = Vec::new();
    // Pre-order, so a line's openings come outer to inner.
    while let Some(node) = stack.pop() {
        let kind = node.kind();
        if !block(kind) {
            continue;
        }
        let first = line_of(node.from());
        let last = line_of(node.to().saturating_sub(1).max(node.from()));
        let mut box_edges = if chat { chat_edges(text, node) } else { edges(text, node) };
        // `.markdown > :first-child { margin-top: 0 }`
        if node.parent().is_some_and(|p| p.is(NodeKind::Document)) && Some(node.from()) == first_block {
            box_edges.margin_top = 0.;
        }
        if kind == NodeKind::Blockquote {
            quotes.push((first, last));
        }
        opening[first].push(box_edges);
        closing[last].insert(0, box_edges);
        if container(kind) {
            let mut children: Vec<Node<'_>> = node.children().collect();
            children.reverse();
            stack.extend(children);
        } else if !matches!(kind, NodeKind::LinkReference | NodeKind::CommentBlock) {
            for covered in &mut covered[first..=last] {
                *covered = true;
            }
        }
    }
    // Closings of nested blocks were inserted before their parents' (pre-order
    // visits parents first), so each line's list runs inner to outer.
    let mut result = vec![Rhythm::default(); lines.len()];
    let mut previous: Option<usize> = None;
    for index in 0..lines.len() {
        if !covered[index] {
            continue;
        }
        let max = |set: &[f32]| set.iter().copied().fold(0f32, f32::max);
        let mut collapsing: Vec<f32> = Vec::new();
        let mut extra = 0.;
        if let Some(previous) = previous {
            for edges in &closing[previous] {
                collapsing.push(edges.margin_bottom);
                if edges.padding_bottom > 0. {
                    extra += max(&collapsing) + edges.padding_bottom;
                    collapsing.clear();
                }
            }
        }
        for edges in &opening[index] {
            collapsing.push(edges.margin_top);
            if edges.padding_top > 0. {
                extra += max(&collapsing) + edges.padding_top;
                collapsing.clear();
            }
        }
        let gap = extra + max(&collapsing);
        let continues_quote = quotes.iter().any(|&(first, last)| first < index && index <= last);
        result[index] = Rhythm { gap, outside: if continues_quote { 0. } else { gap }, shown: true };
        previous = Some(index);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gaps(text: &str) -> Vec<(f32, bool)> {
        gaps_in(text, false)
    }

    fn gaps_in(text: &str, chat: bool) -> Vec<(f32, bool)> {
        let mut lines = Vec::new();
        let mut start = 0u32;
        for line in text.split('\n') {
            lines.push(start..start + line.len() as u32);
            start += line.len() as u32 + 1;
        }
        rhythm(text, &markdown::parse(text), &lines, chat).iter().map(|r| (r.gap, r.shown)).collect()
    }

    #[test]
    fn margins_collapse() {
        let g = gaps("# Title\n\nPara one\nstill one\n\nPara two\n\n- a\n- b\n    - c\n- d\n\n---\n\n> quote");
        assert_eq!(g[0], (0., true)); // first child: no top margin
        assert!(!g[1].1); // blank
        assert_eq!(g[2], (8., true)); // h1 bottom 8 vs p top 0
        assert_eq!(g[3], (0., true)); // same paragraph
        assert_eq!(g[5], (16., true)); // p bottom 1em
        assert_eq!(g[7], (16. + 2., true)); // p 16 vs ul 4, then li padding
        assert_eq!(g[8], (2. + 2., true)); // li bottom + li top
        assert_eq!(g[9], (2., true)); // nested list opens inside the li
        assert_eq!(g[10], (2. + 2. + 2., true)); // c and b close, d opens
        assert_eq!(g[12], (2. + 24., true)); // d closes, then ul 4 vs hr 24
        assert_eq!(g[14], (24., true)); // hr 24 vs blockquote 16
    }

    #[test]
    fn code_keeps_blank_lines() {
        let g = gaps("Text\n\n```\na\n\nb\n```");
        assert_eq!(g[2], (16., true));
        assert!(g[4].1); // the blank line inside the fence shows
    }

    #[test]
    fn chat_rhythm_is_denser() {
        let g = gaps_in("# Title\n\nPara one\n\nPara two\n\n- a\n- b\n\n```\ncode\n```\n\n## Next\n\nText", true);
        assert_eq!(g[0], (0., true)); // first child
        assert_eq!(g[2], (10., true)); // h1 bottom 8 vs p top 10
        assert_eq!(g[4], (10., true)); // p to p
        assert_eq!(g[6], (10. + 2., true)); // p 10 vs ul 10, then li padding
        assert_eq!(g[9], (2. + 10., true)); // li closes, ul 10 vs pre 10
        assert_eq!(g[13], (20., true)); // pre 10 vs h2 20
        assert_eq!(g[15], (10., true)); // h2 8 vs p 10
    }
}
