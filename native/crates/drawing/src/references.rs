//! The live references in drawing text (`referenceRanges` and `escaped` in
//! `src/drawings/markdown.ts`): what stays Markdown in the drawing's searchable
//! `## Drawing text` copy so linked mentions, tags and renames see it.
//!
//! The Electron app parses with `@lezer/markdown` (GFM, Subscript, Superscript,
//! Emoji, highlights and math), which the `markdown` crate ports with the same
//! node names and boundaries. Offsets here are UTF-8 byte offsets into the
//! text, where TypeScript's are UTF-16 indices; the algorithm only compares and
//! slices positions within the one string, so it carries over unchanged.

use markdown::NodeKind;
use regex::Regex;
use std::ops::Range;
use std::sync::LazyLock;

/// `escaped(text, from)`: whether an odd run of backslashes precedes `from`.
pub fn escaped(text: &str, from: usize) -> bool {
    let before = &text.as_bytes()[..from];
    before.iter().rev().take_while(|b| **b == b'\\').count() % 2 == 1
}

fn overlaps(list: &[Range<usize>], from: usize, to: usize) -> bool {
    list.iter().any(|range| from < range.end && to > range.start)
}

/// `referenceRanges(text)`: wiki links, tags and standard links (Markdown links, autolinks and
/// bare URLs) outside code, HTML, images, math and tables, sorted by start. Ranges spanning a
/// line break, a backtick or `%%` are dropped, which keeps the generated section intact.
pub fn reference_ranges(text: &str) -> Vec<Range<usize>> {
    // `(?<!#)\[\[([^\]\n]+)\]\]`: the lookbehind is checked by hand below.
    static WIKI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\[[^\]\n]+\]\]").expect("wiki pattern"));
    if !text.contains(['[', '#', '<', ':']) {
        return Vec::new();
    }
    let tree = markdown::parse(text);
    let (mut ranges, mut blocked) = (Vec::new(), Vec::new());
    let raw = tree.raw();
    let mut i = 0;
    while i < raw.len() {
        let node = raw[i];
        let span = node.from as usize..node.to as usize;
        use NodeKind::*;
        match node.kind {
            InlineCode | FencedCode | CodeBlock | HTMLBlock | HTMLTag | Image | InlineMath | MathBlock | Table => {
                blocked.push(span);
                i = node.end as usize;
                continue;
            }
            // A bracketed text without a destination (`[[wiki]]` among them) isn't a link; its
            // children still are visited.
            Link if !tree.node(i as u32).children().any(|child| child.is(URL)) => {}
            Link | Autolink | URL => {
                ranges.push(span);
                i = node.end as usize;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    // A failed lookbehind retries one character later, as JavaScript's global matching does.
    let mut at = 0;
    while let Some(found) = WIKI.find_at(text, at) {
        let (from, to) = (found.start(), found.end());
        if from > 0 && text.as_bytes()[from - 1] == b'#' {
            at = from + 1;
            continue;
        }
        if !overlaps(&blocked, from, to) && !overlaps(&ranges, from, to) && !escaped(text, from) {
            ranges.push(if from > 0 && text.as_bytes()[from - 1] == b'!' { from - 1 } else { from }..to);
        }
        at = to;
    }
    for tag in note_model::tags::inline_tags(text, &tree) {
        if !overlaps(&ranges, tag.from, tag.to) {
            ranges.push(tag.from..tag.to);
        }
    }
    ranges.retain(|range| {
        let slice = &text[range.clone()];
        !slice.contains(['\n', '`']) && !slice.contains("%%")
    });
    ranges.sort_by_key(|range| range.start);
    ranges
}
