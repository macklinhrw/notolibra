//! `mathRegions` from src/math/preview.ts: the formulas live preview
//! renders, in source order.

use markdown::{NodeKind, Tree};

/// One formula (`MathRegion`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MathRegion {
    pub from: u32,
    pub to: u32,
    /// The TeX between the delimiters (a block's inner lines with quote
    /// markers removed, trimmed; inline math with newlines as spaces).
    pub source: String,
    /// Rendered as display math: a `MathBlock`, or `$$…$$` that is a whole
    /// paragraph.
    pub display: bool,
    /// A `MathBlock` (a block widget replacing its lines).
    pub block: bool,
    /// The delimiter's length: 2 for `$$`, else 1.
    pub delimiter: u32,
}

/// Every complete formula outside frontmatter, code, HTML and links.
pub fn math_regions(text: &str, tree: &Tree) -> Vec<MathRegion> {
    math_regions_in(text, tree, 0..tree.raw().len())
}

/// [`math_regions`] among the nodes `nodes`: whole top-level blocks (a
/// region never spans two), the same regions those blocks hold.
pub fn math_regions_in(text: &str, tree: &Tree, nodes: std::ops::Range<usize>) -> Vec<MathRegion> {
    // `^---\r?\n[\s\S]*?\r?\n---(?:\r?\n|$)` in the first 100,000 characters.
    let head = &text[..floor(text, 100_000)];
    let metadata = frontmatter_end(head).unwrap_or(0);
    let mut result = Vec::new();
    let mut skip_until = 0u32;
    for node in nodes.map(|index| tree.node(index as u32)) {
        if node.from() < skip_until || node.is(NodeKind::Document) {
            continue;
        }
        if (node.to() as usize) <= metadata
            || matches!(
                node.kind(),
                NodeKind::FencedCode
                    | NodeKind::CodeBlock
                    | NodeKind::InlineCode
                    | NodeKind::HTMLBlock
                    | NodeKind::Link
                    | NodeKind::Image
                    | NodeKind::Autolink
            )
        {
            skip_until = node.to().max(node.from() + 1);
            continue;
        }
        if !matches!(node.kind(), NodeKind::InlineMath | NodeKind::MathBlock) {
            continue;
        }
        skip_until = node.to().max(node.from() + 1);
        let raw = &text[node.from() as usize..node.to() as usize];
        let delimiter = if raw.starts_with("$$") { 2 } else { 1 };
        let marker = &"$$"[..delimiter];
        if !raw.ends_with(marker) || raw.len() <= delimiter * 2 {
            continue;
        }
        let block = node.is(NodeKind::MathBlock);
        let source = if block {
            let lines: Vec<&str> = raw.split('\n').collect();
            let inner = if lines.len() >= 2 { &lines[1..lines.len() - 1] } else { &[][..] };
            inner.iter().map(|line| strip_quotes(line)).collect::<Vec<_>>().join("\n").trim().to_owned()
        } else {
            raw[delimiter..raw.len() - delimiter].replace('\n', " ").trim().to_owned()
        };
        let display = block
            || delimiter == 2 && node.parent().is_some_and(|p| p.is(NodeKind::Paragraph) && p.from() == node.from() && p.to() == node.to());
        result.push(MathRegion { from: node.from(), to: node.to(), source, display, block, delimiter: delimiter as u32 });
    }
    result
}

/// `line.replace(/^\s*(?:>\s*)+/, '')`.
fn strip_quotes(line: &str) -> &str {
    let mut rest = line.trim_start();
    if !rest.starts_with('>') {
        return line;
    }
    while let Some(after) = rest.strip_prefix('>') {
        rest = after.trim_start();
    }
    rest
}

fn floor(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn frontmatter_end(text: &str) -> Option<usize> {
    let first = if text.starts_with("---\n") {
        4
    } else if text.starts_with("---\r\n") {
        5
    } else {
        return None;
    };
    let mut pos = first;
    loop {
        let end = text[pos..].find('\n').map(|i| pos + i)?;
        let next = end + 1;
        let line = text[next..].split('\n').next().unwrap_or("");
        if line.trim_end_matches('\r') == "---" {
            let close_end = next + line.len();
            return Some(if close_end < text.len() { close_end + 1 } else { close_end });
        }
        pos = next;
        if pos >= text.len() {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn regions(text: &str) -> Vec<(String, bool, bool)> {
        math_regions(text, &markdown::parse(text)).into_iter().map(|r| (r.source, r.display, r.block)).collect()
    }

    #[test]
    fn finds_formulas() {
        assert_eq!(regions("a $x^2$ b"), vec![("x^2".into(), false, false)]);
        assert_eq!(regions("$$e=mc^2$$"), vec![("e=mc^2".into(), true, false)]);
        assert_eq!(regions("a $$x$$ b"), vec![("x".into(), false, false)]);
        assert_eq!(regions("$$\n\\frac12\n$$"), vec![("\\frac12".into(), true, true)]);
        assert_eq!(regions("`$x$`"), vec![]);
        assert_eq!(regions("---\nt: $x$\n---\n$y$"), vec![("y".into(), false, false)]);
    }
}
