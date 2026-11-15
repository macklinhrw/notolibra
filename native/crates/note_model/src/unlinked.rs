//! Unlinked mentions: plain-text occurrences of a note's name or aliases in
//! other notes' prose.
//!
//! - `mentionText`, `mentionSourceRange` and `mentionExcerpt`
//!   (`src/notes/unlinked-mentions.ts`);
//! - the blocks `SearchIndex.update` indexes and `SearchIndex.unlinked`
//!   (`src/search/index.ts`), with `highlightPattern`'s whole-word,
//!   case-insensitive literal (`src/search/matching.ts`).
//!
//! The TypeScript filters candidate blocks by trigram postings before
//! matching; matching every block's prose gives the same result, so this
//! keeps only the prose. Queries read no files and parse nothing.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use markdown::{NodeKind, Tree};
use regex::{Regex, RegexBuilder};

use crate::collate::LOCALE;
use crate::frontmatter::{Frontmatter, inspect_frontmatter};
use crate::mentions::MentionGroup;
use crate::references::{
    MentionExcerpt, MentionRange, Piece, block_range, commonmark_tree, decode_string, heading_text, inline_pieces, is_heading,
    is_paragraph, knowledge_text, mention_preview, utf16_back, utf16_forward,
};
use crate::tags::{InlineTag, inline_tags};

/// `TextSpan`: `text[at..at + length]` decodes `from..to` (note offsets).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextSpan {
    pub at: usize,
    pub length: usize,
    pub from: usize,
    pub to: usize,
}

/// `MentionText`: a run of visible prose and where each piece came from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MentionText {
    pub text: String,
    pub spans: Vec<TextSpan>,
}

/// `mentionSourceRange(run, at, length)`: the Markdown behind visible
/// prose, including emphasis delimiters and escaped entities.
pub fn mention_source_range(run: &MentionText, at: usize, length: usize) -> MentionRange {
    let find = |pos: usize| run.spans.iter().find(|s| pos >= s.at && pos < s.at + s.length).copied();
    let last_at = at + length - 1;
    let (Some(first), Some(last)) = (find(at), find(last_at)) else { return MentionRange { from: 0, to: 0 } };
    MentionRange {
        from: if first.to - first.from == first.length { first.from + at - first.at } else { first.from },
        to: if last.to - last.from == last.length { last.from + last_at - last.at + 1 } else { last.to },
    }
}

/// `mentionText(node, body, offset, tags)`: the block's eligible prose.
/// Link labels and destinations, embeds, tags and code are not name
/// mentions. `pieces` are the block's inline pieces (body offsets).
pub(crate) fn mention_text(pieces: &[Piece], block: (usize, usize), body: &str, offset: usize, tags: &[InlineTag]) -> Vec<MentionText> {
    static WIKI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!?\[\[[^\]\n]+\]\]").expect("wiki"));
    static ENCODED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\\[!-/:-@\[-`{-~]|&(?:#(?:[xX][\da-fA-F]+|\d+)|[a-zA-Z][a-zA-Z\d]+);").expect("encoded"));
    let (start, end) = block;
    let mut excluded: Vec<(usize, usize)> = tags
        .iter()
        .filter(|tag| tag.to > start + offset && tag.from < end + offset)
        .map(|tag| (tag.from - offset, tag.to - offset))
        .collect();
    for found in WIKI.find_iter(&body[start..end]) {
        excluded.push((start + found.start(), start + found.end()));
    }
    excluded.sort_by_key(|range| range.0);
    let mut runs: Vec<MentionText> = Vec::new();
    let mut current = false;
    let append = |runs: &mut Vec<MentionText>, current: &mut bool, from: usize, to: usize| {
        if !*current {
            runs.push(MentionText::default());
            *current = true;
        }
        let run = runs.last_mut().unwrap();
        let text = decode_string(&body[from..to]);
        run.spans.push(TextSpan { at: run.text.len(), length: text.len(), from: from + offset, to: to + offset });
        run.text.push_str(&text);
    };
    let prose = |runs: &mut Vec<MentionText>, current: &mut bool, from: usize, to: usize| {
        // Split only encoded pieces; ordinary text keeps a single compact offset span.
        let mut cursor = from;
        for found in ENCODED.find_iter(&body[from..to]) {
            let at = from + found.start();
            if at > cursor {
                append(runs, current, cursor, at);
            }
            append(runs, current, at, from + found.end());
            cursor = from + found.end();
        }
        if cursor < to {
            append(runs, current, cursor, to);
        }
    };
    for (from, to) in crate::references::text_nodes(pieces) {
        let mut from = from;
        for &(a, b) in &excluded {
            if b <= from || a >= to {
                continue;
            }
            if a > from {
                prose(&mut runs, &mut current, from, a);
            }
            current = false;
            from = to.min(b);
        }
        if from < to {
            prose(&mut runs, &mut current, from, to);
        }
        // Emphasis and heading markers continue the run; other nodes end it.
        current = current && !breaks_after(pieces, to);
    }
    runs
}

/// Whether the inline node after the text ending at `to` ends a prose run
/// (code, HTML, a break, a link or an image do; emphasis doesn't).
fn breaks_after(pieces: &[Piece], to: usize) -> bool {
    let mut seen = false;
    for piece in pieces {
        match *piece {
            Piece::Text(_, end) if end == to => seen = true,
            Piece::Text(..) if seen => return false,
            Piece::Node(..) if seen => return true,
            _ => {}
        }
    }
    false
}

/// `mentionExcerpt(text, blockFrom, from, to, context, ranges)`.
pub fn mention_excerpt(
    text: &str,
    block_from: usize,
    from: usize,
    to: usize,
    context: &[String],
    ranges: &[MentionRange],
) -> MentionExcerpt {
    let start = utf16_back(text, from - block_from, 180);
    let end = text.len().min((to - block_from).max(utf16_forward(text, from - block_from, 320)));
    let relative: Vec<MentionRange> = ranges.iter().map(|r| MentionRange { from: r.from - block_from, to: r.to - block_from }).collect();
    let (preview, preview_start, lead, highlights) = mention_preview(text, start, end, &relative);
    MentionExcerpt {
        from,
        to,
        snippet: preview.clone(),
        preview,
        block_from,
        context: context.to_vec(),
        highlights,
        preview_start: preview_start + block_from,
        preview_lead: lead,
        preview_tail: if end < text.len() { "…".len() } else { 0 },
        preview_scope: None,
    }
}

/// One indexed block with prose: its source, note offset, context and runs.
#[derive(Clone, Debug)]
pub struct ProseBlock {
    pub text: String,
    pub position: usize,
    pub context: Vec<String>,
    pub prose: Vec<MentionText>,
}

/// What `SearchIndex.update` keeps of a note for unlinked mentions: its
/// blocks with prose (paragraphs and headings).
pub fn prose_blocks(content: &str) -> Vec<ProseBlock> {
    let content = knowledge_text(content);
    let header = inspect_frontmatter(&content);
    let offset = header.body_start().unwrap_or(0);
    let body = &content[offset..];
    let invalid = matches!(header, Frontmatter::Invalid { .. });
    let tags = if content.contains('#') { inline_tags(&content, &markdown::parse(&content)) } else { Vec::new() };
    let (tree, definitions) = commonmark_tree(body);
    let raw = tree.raw();
    let mut blocks = Vec::new();
    let mut headings: Vec<(u8, String)> = Vec::new();
    // Nested-list parents: (scope start, scope end, title).
    let mut parents: Vec<(usize, usize, String)> = Vec::new();
    let mut index = 0usize;
    while index < raw.len() {
        let node = raw[index];
        parents.retain(|(_, end, _)| index < *end);
        if node.kind == NodeKind::ListItem {
            push_list_parent(&tree, index, body, &mut parents);
        }
        let level = crate::text::heading_level(node.kind);
        if level > 0 {
            while headings.last().is_some_and(|(depth, _)| *depth >= level) {
                headings.pop();
            }
        }
        if is_paragraph(node.kind) || is_heading(node.kind) {
            let (from, to) = block_range(&tree, index as u32, body);
            let text = &body[from..to];
            let context = headings
                .iter()
                .map(|(_, title)| title.clone())
                .chain(parents.iter().filter(|(start, _, _)| *start <= index).map(|(_, _, title)| title.clone()))
                .collect();
            let prose = if invalid {
                Vec::new()
            } else {
                let pieces = inline_pieces(&tree, index as u32, body, &definitions);
                mention_text(&pieces, (node.from as usize, node.to as usize), body, offset, &tags)
            };
            blocks.push(ProseBlock { text: text.to_owned(), position: offset + from, context, prose });
            if level > 0 {
                headings.push((level, strip_closing(&heading_text(strip_marker(text)))));
            }
            index = node.end as usize;
            continue;
        }
        if matches!(
            node.kind,
            NodeKind::FencedCode
                | NodeKind::CodeBlock
                | NodeKind::HTMLBlock
                | NodeKind::CommentBlock
                | NodeKind::ProcessingInstructionBlock
        ) {
            index = node.end as usize;
            continue;
        }
        index += 1;
    }
    blocks
}

/// A list item's parent, for its nested lists only (not its own
/// paragraph): `headingText(paragraph).slice(0, 180)`, scoped to each
/// nested list's node range.
fn push_list_parent(tree: &Tree, index: usize, body: &str, parents: &mut Vec<(usize, usize, String)>) {
    let raw = tree.raw();
    let item = raw[index];
    let mut children = Vec::new();
    let mut child = index + 1;
    while child < item.end as usize {
        children.push(child);
        child = raw[child].end as usize;
    }
    let Some(&paragraph) = children.iter().find(|&&c| is_paragraph(raw[c].kind)) else { return };
    let (from, to) = block_range(tree, paragraph as u32, body);
    let title = heading_text(&body[from..to]);
    let title = title[..utf16_forward(&title, 0, 180)].to_owned();
    for &c in &children {
        if matches!(raw[c].kind, NodeKind::BulletList | NodeKind::OrderedList) {
            parents.push((c, raw[c].end as usize, title.clone()));
        }
    }
}

/// `.replace(/^#{1,6}\s+/, '')`.
fn strip_marker(text: &str) -> &str {
    let hashes = text.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &text[hashes..];
        let trimmed = crate::text::js_trim_start(rest);
        if trimmed.len() < rest.len() {
            return trimmed;
        }
    }
    text
}

/// `.replace(/\s+#+$/, '')`.
fn strip_closing(title: &str) -> String {
    let without = title.trim_end_matches('#');
    if without.len() < title.len() {
        let trimmed = without.trim_end_matches(crate::text::is_js_space);
        if trimmed.len() < without.len() {
            return trimmed.to_owned();
        }
    }
    title.to_owned()
}

/// `[\p{L}\p{M}\p{N}_]`.
fn is_word_char(c: char) -> bool {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\p{L}\p{M}\p{N}_]$").expect("word"));
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || c == '_';
    }
    let mut buf = [0u8; 4];
    WORD.is_match(c.encode_utf8(&mut buf))
}

/// `highlightPattern(name, { wholeWord, exactPhrase })` matched over
/// `text` (`matchAll`): each match's byte range.
pub fn whole_name_matches(pattern: &Regex, text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos <= text.len() {
        let Some(found) = pattern.find_at(text, pos) else { break };
        let before = text[..found.start()].chars().next_back().is_some_and(is_word_char);
        let after = text[found.end()..].chars().next().is_some_and(is_word_char);
        if before || after || found.is_empty() {
            // The lookarounds fail here; the search resumes one character on.
            pos = found.start() + text[found.start()..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        out.push((found.start(), found.end()));
        pos = found.end();
    }
    out
}

/// The case-insensitive literal for a name.
pub fn name_pattern(name: &str) -> Regex {
    RegexBuilder::new(&regex::escape(name)).case_insensitive(true).build().expect("literal pattern")
}

/// A note in the unlinked-mention index.
pub struct ProseNote<'a> {
    pub path: &'a str,
    pub title: &'a str,
    pub blocks: &'a [ProseBlock],
}

/// `SearchIndex.unlinked(target, names, exclude)`: blocks of other notes
/// whose prose contains one of `names` as a whole word, grouped by source
/// (by path), each with every match highlighted.
pub fn unlinked_mentions<'a>(
    notes: impl IntoIterator<Item = ProseNote<'a>>,
    target: &str,
    names: &[String],
    exclude: &[String],
) -> Vec<MentionGroup> {
    let mut seen = HashSet::new();
    let patterns: Vec<Regex> = names
        .iter()
        .map(|name| crate::text::js_trim(name))
        .filter(|name| !name.is_empty() && seen.insert(name.to_string()))
        .map(name_pattern)
        .collect();
    let omitted: HashSet<&str> = std::iter::once(target).chain(exclude.iter().map(String::as_str)).collect();
    let mut groups: HashMap<String, MentionGroup> = HashMap::new();
    if patterns.is_empty() {
        return Vec::new();
    }
    for note in notes {
        if omitted.contains(note.path) {
            continue;
        }
        for block in note.blocks {
            let mut ranges: Vec<MentionRange> = Vec::new();
            for pattern in &patterns {
                for run in &block.prose {
                    for (from, to) in whole_name_matches(pattern, &run.text) {
                        ranges.push(mention_source_range(run, from, to - from));
                    }
                }
            }
            if ranges.is_empty() {
                continue;
            }
            ranges.sort_by_key(|r| r.from);
            let range = ranges[0];
            let excerpt = mention_excerpt(&block.text, block.position, range.from, range.to, &block.context, &ranges);
            groups
                .entry(note.path.to_owned())
                .or_insert_with(|| MentionGroup { path: note.path.to_owned(), title: note.title.to_owned(), mentions: Vec::new() })
                .mentions
                .push(excerpt);
        }
    }
    let mut groups: Vec<MentionGroup> = groups.into_values().collect();
    for group in &mut groups {
        group.mentions.sort_by_key(|m| m.from);
    }
    groups.sort_by(|a, b| LOCALE.compare(&a.path, &b.path));
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Index(Vec<(String, String, Vec<ProseBlock>)>);

    impl Index {
        fn new() -> Index {
            Index(Vec::new())
        }
        fn update(&mut self, path: &str, content: &str) {
            self.0.retain(|(p, _, _)| p != path);
            self.0.push((path.to_owned(), path.trim_end_matches(".md").to_owned(), prose_blocks(content)));
        }
        fn remove(&mut self, path: &str) {
            self.0.retain(|(p, _, _)| p != path);
        }
        fn unlinked(&self, target: &str, names: &[&str], exclude: &[&str]) -> Vec<MentionGroup> {
            let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
            let exclude: Vec<String> = exclude.iter().map(|n| n.to_string()).collect();
            unlinked_mentions(self.0.iter().map(|(path, title, blocks)| ProseNote { path, title, blocks }), target, &names, &exclude)
        }
    }

    /// `tests/unlinked-mentions.test.ts`: 'separates prose from explicit references, tags, code, comments and properties'.
    #[test]
    fn separates_prose_from_references() {
        let mut index = Index::new();
        let content = "---\ntags: [Alpha]\naliases: [Alpha]\n---\n# Session\n\n- Parent\n  - Plain Alpha here and ALPHA again.\n\n[[Alpha]] ![[Alpha]] [[Else|Alpha]] #Alpha #[[Alpha]]\n\n[Alpha](Alpha.md) ![Alpha](image.png) [Alpha][ref]\n\n[ref]: Alpha.md\n\n`Alpha`\n\n```\nAlpha\n```\n\n<!-- Alpha -->\n\nAlphabet is not a match.\n\n**Alpha** is prose.\n";
        index.update("Source.md", content);
        index.update("Alpha.md", "Alpha self-reference.");
        let groups = index.unlinked("Alpha.md", &["Alpha"], &[]);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].mentions.len(), 2);
        assert_eq!(groups[0].mentions[0].from, content.find("Alpha here").unwrap());
        assert_eq!(groups[0].mentions[0].context, ["Session", "Parent"]);
        assert_eq!(groups[0].mentions[1].from, content.find("**Alpha**").unwrap() + 2);
    }

    /// 'matches aliases, phrases and Unicode names literally, deduplicates blocks and tracks edits/deletions'.
    #[test]
    fn aliases_phrases_unicode() {
        let mut index = Index::new();
        index.update("Source.md", "A Project plan and PP here.\n\n日本語。\n\nC++ is useful.\n\nProject planner is different.");
        assert_eq!(index.unlinked("Target.md", &["Project plan", "PP"], &[])[0].mentions.len(), 1);
        assert_eq!(index.unlinked("Target.md", &["日本語"], &[])[0].mentions.len(), 1);
        assert_eq!(index.unlinked("Target.md", &["C++"], &[])[0].mentions.len(), 1);
        assert!(index.unlinked("Target.md", &["PP"], &["Source.md"]).is_empty());
        index.update("Source.md", "Only [[PP]] now.");
        assert!(index.unlinked("Target.md", &["PP"], &[]).is_empty());
        index.update("Source.md", "PP again");
        index.remove("Source.md");
        assert!(index.unlinked("Target.md", &["PP"], &[]).is_empty());
    }

    /// 'can show a genuinely plain occurrence in a block that also contains a link'.
    #[test]
    fn plain_beside_link() {
        let mut index = Index::new();
        let content = "[[Alpha]] followed by Alpha.";
        index.update("Source.md", content);
        assert_eq!(index.unlinked("Alpha.md", &["Alpha"], &[])[0].mentions[0].from, content.rfind("Alpha").unwrap());
    }

    /// 'matches visible prose across formatting and entities without partial-word false positives'.
    #[test]
    fn across_formatting_and_entities() {
        let mut index = Index::new();
        let content = "Project **plan** here.\n\n**Alpha**bet is not Alpha.\n\nAT&amp;T here.\n\nProject `code` plan is not contiguous.";
        index.update("Source.md", content);
        assert_eq!(index.unlinked("Target.md", &["Project plan"], &[])[0].mentions.len(), 1);
        assert_eq!(index.unlinked("Target.md", &["Alpha"], &[])[0].mentions[0].from, content.find("not Alpha").unwrap() + 4);
        let entity = &index.unlinked("Target.md", &["AT&T"], &[])[0].mentions[0];
        assert_eq!(&content[entity.from..entity.to], "AT&amp;T");
    }
}
