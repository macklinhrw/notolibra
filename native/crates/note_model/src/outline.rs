//! A note's outline: `noteOutline`, `flattenOutline` and `searchOutline`
//! (`src/notes/outline.ts`), and the current section and visible rows the
//! Outline pane derives (`OutlinePane.tsx`).
//!
//! Headings come from the editor's syntax tree (ATX and setext headings
//! outside fenced and indented code and HTML blocks). An id is the parent's
//! id, the level and the title, with a count for duplicates under one
//! parent, so folding survives prose edits and duplicate titles stay
//! distinct. The TypeScript parses with the editor's parser without `$`
//! math; the native editor's tree has math, so a `#` line inside a `$$`
//! block isn't a heading here.

use std::collections::{HashMap, HashSet};

use markdown::{NodeKind, Tree};

use crate::frontmatter::{Frontmatter, inspect_frontmatter};
use crate::references::heading_text;

/// `OutlineHeading`, with its children as indices into the flat list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    pub id: String,
    /// The heading's source without its markers, first line, trimmed.
    pub title: String,
    pub level: u8,
    /// The heading's start: a byte offset into the note.
    pub from: usize,
    /// The parent's index in [`Outline::headings`].
    pub parent: Option<usize>,
    pub children: Vec<usize>,
}

/// A note's headings in document order (`flattenOutline(noteOutline(…))`),
/// with the tree as indices.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outline {
    pub headings: Vec<Heading>,
}

/// `.replace(/^#{1,6}[ \t]+/, '').replace(/\s+#+\s*$/, '').split('\n')[0].trim()`.
fn title_of(raw: &str) -> String {
    let mut text = raw;
    let hashes = text.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &text[hashes..];
        let spaces = rest.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
        if spaces > 0 {
            text = &rest[spaces..];
        }
    }
    // `\s+#+\s*$`: trailing whitespace, then hashes, then whitespace.
    let mut stripped = text.to_owned();
    let trimmed_end = stripped.trim_end_matches(char::is_whitespace);
    let without_hashes = trimmed_end.trim_end_matches('#');
    if without_hashes.len() < trimmed_end.len() {
        let before = without_hashes.trim_end_matches(char::is_whitespace);
        if before.len() < without_hashes.len() {
            stripped = before.to_owned();
        }
    }
    let first = stripped.split('\n').next().unwrap_or("");
    let title = first.trim();
    if title.is_empty() { "Untitled heading".to_owned() } else { title.to_owned() }
}

/// `noteOutline(content)`: the note's headings, parsed from its body.
pub fn note_outline(content: &str) -> Outline {
    let header = inspect_frontmatter(content);
    if matches!(header, Frontmatter::Invalid { .. }) {
        return Outline::default();
    }
    let offset = header.body_start().unwrap_or(0);
    let body = &content[offset..];
    outline_of(body, &markdown::parse(body), offset)
}

/// The outline of `body` from its syntax tree (the editor's), with
/// positions shifted by `offset`.
pub fn outline_of(body: &str, tree: &Tree, offset: usize) -> Outline {
    let raw = tree.raw();
    let mut headings: Vec<Heading> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut index = 0usize;
    while index < raw.len() {
        let node = raw[index];
        if matches!(node.kind, NodeKind::FencedCode | NodeKind::CodeBlock | NodeKind::HTMLBlock) {
            index = node.end as usize;
            continue;
        }
        let level = crate::text::heading_level(node.kind);
        if level > 0 {
            let title = title_of(&body[node.from as usize..node.to as usize]);
            while stack.last().is_some_and(|&top| headings[top].level >= level) {
                stack.pop();
            }
            let parent = stack.last().copied();
            let key = format!("{}/{level}:{title}", parent.map_or("", |p| headings[p].id.as_str()));
            let count = counts.entry(key.clone()).or_insert(0);
            let id = format!("{key}:{count}");
            *count += 1;
            let at = headings.len();
            headings.push(Heading { id, title, level, from: offset + node.from as usize, parent, children: Vec::new() });
            if let Some(parent) = parent {
                headings[parent].children.push(at);
            }
            stack.push(at);
        }
        index += 1;
    }
    Outline { headings }
}

impl Outline {
    pub fn is_empty(&self) -> bool {
        self.headings.is_empty()
    }

    /// The top-level headings.
    pub fn roots(&self) -> impl Iterator<Item = usize> + '_ {
        self.headings.iter().enumerate().filter(|(_, h)| h.parent.is_none()).map(|(i, _)| i)
    }

    /// The section holding `position`: the last heading starting at or
    /// before it, else the first heading.
    pub fn section(&self, position: usize) -> Option<usize> {
        let count = self.headings.partition_point(|h| h.from <= position);
        if count > 0 {
            Some(count - 1)
        } else if self.headings.is_empty() {
            None
        } else {
            Some(0)
        }
    }

    /// How many headings have each level, 1–6 (the depth bar's tooltips).
    pub fn level_counts(&self) -> [usize; 7] {
        let mut counts = [0; 7];
        for heading in &self.headings {
            counts[heading.level as usize] += 1;
        }
        counts
    }

    /// `searchOutline(headings, query)`: the headings whose text holds every
    /// word, with their ancestors and their whole subtrees (a match keeps
    /// its children); `None` keeps everything (no query).
    pub fn matching(&self, query: &str) -> Option<HashSet<usize>> {
        let lowered = query.to_lowercase();
        let terms: Vec<&str> = lowered.trim().split(char::is_whitespace).collect();
        if query.trim().is_empty() {
            return None;
        }
        let mut kept = HashSet::new();
        for (index, heading) in self.headings.iter().enumerate() {
            let text = heading_text(&heading.title).to_lowercase();
            if terms.iter().all(|term| text.contains(term)) {
                kept.insert(index);
                let mut below = heading.children.clone();
                while let Some(child) = below.pop() {
                    if kept.insert(child) {
                        below.extend(self.headings[child].children.iter().copied());
                    }
                }
                let mut parent = heading.parent;
                while let Some(p) = parent {
                    if !kept.insert(p) {
                        break;
                    }
                    parent = self.headings[p].parent;
                }
            }
        }
        Some(kept)
    }

    /// The rows the pane shows, in order, with their depth: a heading's
    /// children show while it is expanded. `expanded` decides per heading;
    /// `filter` (a search) keeps only matching headings and ancestors.
    pub fn visible(&self, filter: Option<&HashSet<usize>>, expanded: impl Fn(usize) -> bool) -> Vec<(usize, usize)> {
        let mut rows = Vec::new();
        let mut stack: Vec<(usize, usize)> = self.roots().collect::<Vec<_>>().into_iter().rev().map(|i| (i, 0)).collect();
        while let Some((index, depth)) = stack.pop() {
            if filter.is_some_and(|f| !f.contains(&index)) {
                continue;
            }
            rows.push((index, depth));
            if expanded(index) {
                for &child in self.headings[index].children.iter().rev() {
                    stack.push((child, depth + 1));
                }
            }
        }
        rows
    }

    /// Whether a heading has children the search keeps.
    pub fn has_children(&self, index: usize, filter: Option<&HashSet<usize>>) -> bool {
        self.headings[index].children.iter().any(|c| filter.is_none_or(|f| f.contains(c)))
    }

    /// The highlighted row: the current section, or its nearest visible
    /// ancestor when folding hides it.
    pub fn highlighted(&self, section: Option<usize>, visible: &HashSet<usize>) -> Option<usize> {
        let mut current = section;
        while let Some(index) = current {
            if visible.contains(&index) {
                return Some(index);
            }
            current = self.headings[index].parent;
        }
        None
    }
}

/// The heading's label as the pane shows it: `headingText`'s links as
/// their labels, keeping emphasis and code for styling.
pub fn label_text(title: &str) -> String {
    use std::sync::LazyLock;
    static WIKI: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\[\[([^\]|]+)(?:\|([^\]]+))?\]\]").expect("wiki"));
    WIKI.replace_all(title, |c: &regex::Captures| c.get(2).unwrap_or_else(|| c.get(1).unwrap()).as_str().to_owned()).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(outline: &Outline) -> Vec<(String, u8)> {
        outline.headings.iter().map(|h| (h.title.clone(), h.level)).collect()
    }

    #[test]
    fn builds_a_hierarchy_with_full_document_offsets_and_skips_metadata_and_code() {
        let text = "---\ntitle: Hidden\n---\n# Course\n\n### Lesson\n\n## Review\n\n```md\n# Not a heading\n```\n\n    # Neither\n\nSummary\n=======\n";
        let outline = note_outline(text);
        assert_eq!(flat(&outline), [("Course".into(), 1), ("Lesson".into(), 3), ("Review".into(), 2), ("Summary".into(), 1)]);
        let roots: Vec<usize> = outline.roots().collect();
        let children: Vec<&str> = outline.headings[roots[0]].children.iter().map(|&c| outline.headings[c].title.as_str()).collect();
        assert_eq!(children, ["Lesson", "Review"]);
        assert!(text[outline.headings[1].from..].starts_with("### Lesson"));
    }

    #[test]
    fn keeps_duplicates_distinct_and_ids_stable_across_prose_edits() {
        let text = "# Course\n## Answer\nWords\n## Answer\n";
        let before = note_outline(text);
        let after = note_outline(&text.replace("Words", "More words here"));
        let ids = |o: &Outline| o.headings.iter().map(|h| h.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&before), ids(&after));
        assert_ne!(before.headings[1].id, before.headings[2].id);
        assert_ne!(before.headings[1].from, before.headings[2].from);
    }

    #[test]
    fn searches_formatted_titles_and_keeps_ancestors() {
        let outline = note_outline("# Course\n## **Japanese** [[Lesson|Practice]]\n### Recall\n## Other\n");
        let shown = |query: &str| {
            let filter = outline.matching(query);
            outline
                .visible(filter.as_ref(), |_| true)
                .into_iter()
                .map(|(i, _)| heading_text(&outline.headings[i].title))
                .collect::<Vec<_>>()
        };
        assert_eq!(shown("japanese practice"), ["Course", "Japanese Practice", "Recall"]);
        assert_eq!(shown("recall"), ["Course", "Japanese Practice", "Recall"]);
        assert!(shown("missing").is_empty());
        assert_eq!(shown("").len(), 4);
    }

    #[test]
    fn finds_sections_and_visible_ancestors() {
        let text = "# A\ntext\n## B\nmore\n### C\nend\n# D\n";
        let outline = note_outline(text);
        assert_eq!(outline.section(0), Some(0));
        assert_eq!(outline.section(text.find("end").unwrap()), Some(2));
        let rows = outline.visible(None, |i| i != 1);
        let shown: HashSet<usize> = rows.iter().map(|(i, _)| *i).collect();
        assert_eq!(rows.iter().map(|(i, d)| (*i, *d)).collect::<Vec<_>>(), [(0, 0), (1, 1), (3, 0)]);
        assert_eq!(outline.highlighted(Some(2), &shown), Some(1));
        assert_eq!(outline.level_counts()[1..4], [2, 1, 1]);
        assert_eq!(note_outline("plain").section(3), None);
    }

    #[test]
    fn titles_strip_markers_and_closing_hashes() {
        assert_eq!(title_of("## Title ##"), "Title");
        assert_eq!(title_of("#"), "#");
        assert_eq!(title_of("#  "), "Untitled heading");
        assert_eq!(title_of("Setext\n==="), "Setext");
        assert_eq!(label_text("**A** [[Target|Alias]] and [[Plain]]"), "**A** Alias and Plain");
    }
}
