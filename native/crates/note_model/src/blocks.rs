//! Block identity: `blocksIn`, `blockAt`, `identifyBlock`, `blockTarget`
//! and `blockMarkup` from `src/blocks/model.ts`, and the block choice of
//! `BlockRuntime.copy` (`src/blocks/runtime.ts`).
//!
//! Offsets are into the text given; the editor passes the note's body (the
//! text after its frontmatter), as `blocksIn` offsets the body by
//! `bodyStart`.

use crate::embeds::identified_blocks;
use markdown::{Node, NodeKind, Tree};

/// A block (`BlockRecord`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockRecord {
    pub from: usize,
    /// The end, past a standalone `^id` marker that names it.
    pub to: usize,
    /// A list item's end before its nested lists.
    pub own_to: usize,
    pub id: Option<String>,
    pub aliases: Vec<String>,
    /// The block's text without its marker, list bullet or heading hashes.
    pub text: String,
    /// Enclosing headings and parent list items.
    pub context: Vec<String>,
    pub kind: NodeKind,
    /// Items in the item's nested lists.
    pub children: usize,
}

/// `/^sb-[a-f0-9]{32}$/`.
pub fn generated_block_id(id: &str) -> bool {
    id.len() == 35 && id.starts_with("sb-") && id[3..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn heading_level(kind: NodeKind) -> Option<usize> {
    use NodeKind::*;
    Some(match kind {
        ATXHeading1 | SetextHeading1 => 1,
        ATXHeading2 | SetextHeading2 => 2,
        ATXHeading3 => 3,
        ATXHeading4 => 4,
        ATXHeading5 => 5,
        ATXHeading6 => 6,
        _ => return None,
    })
}

/// `.replace(/(?:\s*\^[A-Za-z0-9-]+)+\s*$/, '')`.
fn strip_trailing_ids(text: &str) -> &str {
    let mut rest = text.trim_end();
    loop {
        let Some(caret) = rest.rfind('^') else { return rest };
        let id = &rest[caret + 1..];
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return rest;
        }
        rest = rest[..caret].trim_end();
    }
}

/// `.replace(/^\s*(?:[-*+] |\d+[.)] |#{1,6} )/, '')`.
fn strip_lead(text: &str) -> &str {
    let rest = text.trim_start();
    if let Some(after) = rest.strip_prefix(['-', '*', '+']).and_then(|r| r.strip_prefix(' ')) {
        return after;
    }
    let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0
        && let Some(after) = rest[digits..].strip_prefix(['.', ')']).and_then(|r| r.strip_prefix(' '))
    {
        return after;
    }
    let hashes = rest.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes)
        && let Some(after) = rest[hashes..].strip_prefix(' ')
    {
        return after;
    }
    rest
}

/// `blocksIn(body)`: paragraphs (not inside items or quotes), headings,
/// list items, quotes, tables and code, in document order.
pub fn blocks_in(text: &str, tree: &Tree) -> Vec<BlockRecord> {
    use NodeKind::*;
    let ids = identified_blocks(text, tree);
    let mut result = Vec::new();
    let mut headings: Vec<(usize, String)> = Vec::new();
    fn visit(
        node: Node<'_>,
        text: &str,
        ids: &[crate::embeds::IdentifiedBlock],
        headings: &mut Vec<(usize, String)>,
        out: &mut Vec<BlockRecord>,
    ) {
        let kind = node.kind();
        let block = matches!(kind, ListItem | Paragraph | Blockquote | Table | FencedCode | CodeBlock) || heading_level(kind).is_some();
        let mut descend = true;
        if block {
            let (from, to) = (node.from() as usize, node.to() as usize);
            let skip_paragraph = kind == Paragraph && node.parent().is_some_and(|p| p.is(ListItem) || p.is(Blockquote));
            let marker_paragraph = kind == Paragraph && {
                let t = text[from..to].trim_end();
                t.starts_with('^') && t[1..].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && t.len() > 1
            };
            if marker_paragraph {
                return;
            }
            if !skip_paragraph {
                let level = heading_level(kind);
                if let Some(level) = level {
                    while headings.last().is_some_and(|(l, _)| *l >= level) {
                        headings.pop();
                    }
                }
                let nested: Vec<Node<'_>> =
                    if kind == ListItem { node.children().filter(|c| c.is(BulletList) || c.is(OrderedList)).collect() } else { Vec::new() };
                let own_to = nested.iter().map(|n| n.from() as usize).min().unwrap_or(to);
                let block_text = strip_lead(strip_trailing_ids(&text[from..own_to])).trim().to_owned();
                let mut parents = Vec::new();
                let mut parent = node.parent();
                while let Some(p) = parent {
                    if p.is(ListItem) {
                        // `.split('\n')[0].replace(/^\s*[-*+] /, '').slice(0, 120)`
                        let first = text[p.from() as usize..p.to() as usize].split('\n').next().unwrap_or("");
                        let trimmed = first.trim_start();
                        let item = trimmed.strip_prefix(['-', '*', '+']).and_then(|r| r.strip_prefix(' ')).unwrap_or(first);
                        parents.insert(0, item.chars().take(120).collect::<String>());
                    }
                    parent = p.parent();
                }
                let matches: Vec<&crate::embeds::IdentifiedBlock> = ids.iter().filter(|b| b.from == from).collect();
                let id = matches.first();
                let mut context: Vec<String> = headings.iter().map(|(_, t)| t.clone()).collect();
                context.extend(parents);
                out.push(BlockRecord {
                    from,
                    to: to.max(id.map_or(0, |b| b.marker_to)),
                    own_to,
                    id: id.map(|b| b.id.clone()),
                    aliases: matches.iter().skip(1).map(|b| b.id.clone()).collect(),
                    text: block_text.clone(),
                    context,
                    kind,
                    children: nested.iter().map(|n| n.children().filter(|c| c.is(ListItem)).count()).sum(),
                });
                if let Some(level) = level {
                    headings.push((level, block_text));
                }
            }
            if matches!(kind, Blockquote | Table | FencedCode | CodeBlock) {
                descend = false;
            }
        }
        if descend {
            for child in node.children() {
                visit(child, text, ids, headings, out);
            }
        }
    }
    visit(tree.root(), text, &ids, &mut headings, &mut result);
    result
}

/// `blockAt`: the smallest block containing `position` (inclusive ends).
pub fn block_at(blocks: &[BlockRecord], position: usize) -> Option<&BlockRecord> {
    blocks.iter().filter(|b| b.from <= position && position <= b.to).min_by_key(|b| b.to - b.from)
}

/// `identifyBlock`'s edit: where to insert the `^id` marker and its text
/// (inline after the text of a paragraph, item or ATX heading; otherwise on
/// its own line after the block). `None` when the block already has an id.
pub fn identify_edit(text: &str, block: &BlockRecord, id: &str) -> Option<(usize, String)> {
    if block.id.is_some() {
        return None;
    }
    let inline = matches!(block.kind, NodeKind::ListItem | NodeKind::Paragraph)
        || matches!(
            block.kind,
            NodeKind::ATXHeading1
                | NodeKind::ATXHeading2
                | NodeKind::ATXHeading3
                | NodeKind::ATXHeading4
                | NodeKind::ATXHeading5
                | NodeKind::ATXHeading6
        );
    if inline { Some((text[..block.own_to].trim_end().len(), format!(" ^{id}"))) } else { Some((block.to, format!("\n\n^{id}\n"))) }
}

/// `blockTarget(path, id)`: `/path#^id` without `.md`, `%#|[]?` escaped.
pub fn block_target(path: &str, id: &str) -> String {
    let stem = path.strip_suffix(".md").or_else(|| {
        path.len().checked_sub(3).filter(|&i| path.is_char_boundary(i) && path[i..].eq_ignore_ascii_case(".md")).map(|i| &path[..i])
    });
    let stem = stem.unwrap_or(path);
    let mut escaped = String::with_capacity(stem.len());
    for ch in stem.chars() {
        match ch {
            '%' => escaped.push_str("%25"),
            '#' => escaped.push_str("%23"),
            '|' => escaped.push_str("%7C"),
            '[' => escaped.push_str("%5B"),
            ']' => escaped.push_str("%5D"),
            '?' => escaped.push_str("%3F"),
            _ => escaped.push(ch),
        }
    }
    format!("/{escaped}#^{id}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferenceKind {
    Reference,
    Embed,
    Quote,
}

/// `blockMarkup`: a reference `[[target]]`, an embed `![[target]]`, or a
/// quote of the text with a source link.
pub fn block_markup(path: &str, id: &str, kind: ReferenceKind, text: &str) -> String {
    let target = block_target(path, id);
    match kind {
        ReferenceKind::Embed => format!("![[{target}]]"),
        ReferenceKind::Quote => {
            let quoted: Vec<String> = text.split('\n').map(|line| format!("> {line}")).collect();
            format!("{}\n> — [[{target}|Source]]", quoted.join("\n"))
        }
        ReferenceKind::Reference => format!("[[{target}]]"),
    }
}

/// `a.localeCompare(b)`, the order `BlockIndex.search` gives pages by title
/// and then path.
pub fn locale_compare(a: &str, b: &str) -> std::cmp::Ordering {
    crate::collate::LOCALE.compare(a, b)
}

/// The key [`locale_compare`] orders by, for sorting many strings.
pub fn locale_key(text: &str) -> crate::collate::CollationKey {
    crate::collate::LOCALE.key(text)
}

/// `BlockRuntime.copy`'s choice: with a selection, the outermost blocks it
/// overlaps; otherwise the block at the caret. Returned last first, the
/// order the runtime identifies them in.
pub fn blocks_to_copy(blocks: &[BlockRecord], position: usize, to: Option<usize>) -> Vec<BlockRecord> {
    let candidates: Vec<&BlockRecord> = match to {
        Some(to) if to > position => blocks.iter().filter(|b| b.from < to && b.to > position).collect(),
        _ => block_at(blocks, position).into_iter().collect(),
    };
    let mut selected: Vec<BlockRecord> = candidates
        .iter()
        .filter(|b| !candidates.iter().any(|p| !std::ptr::eq(*p, **b) && p.from <= b.from && p.to >= b.to))
        .map(|b| (*b).clone())
        .collect();
    selected.sort_by(|a, b| b.from.cmp(&a.from));
    selected
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocks(text: &str) -> Vec<BlockRecord> {
        blocks_in(text, &markdown::parse(text))
    }

    #[test]
    fn finds_blocks_and_ids() {
        let text = "# Title\n\nPara one ^abc\n\n- item\n    - child\n\n> quote\n\n^q1\n";
        let b = blocks(text);
        let kinds: Vec<NodeKind> = b.iter().map(|b| b.kind).collect();
        assert_eq!(kinds, vec![NodeKind::ATXHeading1, NodeKind::Paragraph, NodeKind::ListItem, NodeKind::ListItem, NodeKind::Blockquote]);
        assert_eq!(b[1].id.as_deref(), Some("abc"));
        assert_eq!(b[1].text, "Para one");
        assert_eq!(b[1].context, vec!["Title".to_string()]);
        assert_eq!(b[2].text, "item");
        assert_eq!(b[2].children, 1);
        assert_eq!(b[4].id.as_deref(), Some("q1"));
    }

    #[test]
    fn identifies_and_marks_up() {
        let text = "Para one\n\n```\ncode\n```\n";
        let b = blocks(text);
        let (at, marker) = identify_edit(text, &b[0], "sb-x").unwrap();
        assert_eq!((at, marker.as_str()), (8, " ^sb-x"));
        let (at, marker) = identify_edit(text, &b[1], "sb-y").unwrap();
        assert_eq!(&text[..at], "Para one\n\n```\ncode\n```");
        assert_eq!(marker, "\n\n^sb-y\n");
        assert_eq!(block_target("Folder/A note.md", "x"), "/Folder/A note#^x");
        assert_eq!(block_target("a#b.md", "x"), "/a%23b#^x");
        assert_eq!(block_markup("n.md", "x", ReferenceKind::Quote, "a\nb"), "> a\n> b\n> — [[/n#^x|Source]]");
        assert!(generated_block_id("sb-0123456789abcdef0123456789abcdef"));
    }
}
