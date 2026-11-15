//! Where a link's fragment points in a note: `anchorPosition`
//! (`src/notes/anchors.ts`), which `NoteDocument` uses to show
//! `[[Note#Heading]]`, `[[Note#Heading#Subheading]]`, `[[Note#^id]]`,
//! `[[#Heading]]` and Markdown links' `#fragment`s.
//!
//! - An empty fragment is the note's start.
//! - `^id` is the one block carrying that id (`identifiedBlocks`); none, or
//!   more than one, is not found.
//! - Anything else is a path of headings separated by `#`, each compared
//!   with the headings in document order, case-insensitively and without
//!   `*_`~`, by title or by slug (`Japanese practice` and
//!   `japanese-practice` both match `## Japanese practice`). Each segment
//!   matches the next heading after the previous segment's, at any level,
//!   so `A#B` is the first `B` after the first `A`, and the first of
//!   duplicate headings wins (`A#A` is the second `A`).
//!
//! The TypeScript reads headings from a GFM tree without `$` math; this
//! reads the editor's tree, so a `#` line inside a `$$` block isn't a
//! heading here (as in [`crate::outline`]).

use std::ops::Range;
use std::sync::LazyLock;

use markdown::{NodeKind, Tree};

use crate::embeds::identified_blocks;
use crate::text::{heading_level, is_js_space as js_space, js_trim};

/// JavaScript's `\s`, as a regex class body.
const JS_SPACE: &str = r"\t\n\x{0B}\x{0C}\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";

/// `value.replace(/[*_`~]/g, '').trim().toLocaleLowerCase()`.
pub fn normalized(value: &str) -> String {
    let stripped: String = value.chars().filter(|c| !matches!(c, '*' | '_' | '`' | '~')).collect();
    js_trim(&stripped).to_lowercase()
}

/// `normalized(value).replace(/[^\p{L}\p{N}\s-]/gu, '').replace(/\s+/g, '-')`.
pub fn slug(value: &str) -> String {
    static OTHER: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(&format!(r"[^\p{{L}}\p{{N}}{JS_SPACE}-]")).unwrap());
    static SPACES: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(&format!("[{JS_SPACE}]+")).unwrap());
    let normal = normalized(value);
    let kept = OTHER.replace_all(&normal, "");
    SPACES.replace_all(&kept, "-").into_owned()
}

/// A heading's title as `anchorPosition` reads it:
/// `.replace(/^#{1,6}\s+/, '').replace(/\s+#+\s*$/, '').split('\n')[0]`.
fn title(source: &str) -> &str {
    let mut text = source;
    let hashes = text.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) && text[hashes..].starts_with(js_space) {
        text = text[hashes..].trim_start_matches(js_space);
    }
    // `\s+#+\s*$`: whitespace, the last run of hashes, trailing whitespace.
    let end = text.trim_end_matches(js_space);
    let before_hashes = end.trim_end_matches('#');
    if before_hashes.len() < end.len() {
        let before = before_hashes.trim_end_matches(js_space);
        if before.len() < before_hashes.len() {
            text = before;
        }
    }
    text.split('\n').next().unwrap_or("")
}

fn is_heading(kind: NodeKind) -> bool {
    heading_level(kind) > 0
}

/// `anchorPosition(content, fragment)`, as the range of what it finds: the
/// heading, or the identified block (a paragraph, a list item with its
/// children, or the structured block before a standalone id). `None` when
/// nothing matches; an empty fragment is `0..0`. `tree` is `content`'s.
pub fn anchor(content: &str, tree: &Tree, fragment: &str) -> Option<Range<usize>> {
    if fragment.is_empty() {
        return Some(0..0);
    }
    if let Some(id) = fragment.strip_prefix('^') {
        let blocks = identified_blocks(content, tree);
        let mut matches = blocks.iter().filter(|block| block.id == id);
        let block = matches.next()?;
        return matches.next().is_none().then(|| block.from..block.to);
    }
    let path: Vec<String> = fragment.split('#').map(normalized).collect();
    let mut index = 0;
    let raw = tree.raw();
    for node in raw {
        if !is_heading(node.kind) {
            continue;
        }
        let (from, to) = (node.from as usize, node.to as usize);
        let title = title(&content[from..to]);
        if normalized(title) == path[index] || slug(title) == path[index] {
            index += 1;
            if index == path.len() {
                return Some(from..to);
            }
        }
    }
    None
}

/// [`anchor`]'s start, parsing `content` itself: `anchorPosition`.
pub fn anchor_position(content: &str, fragment: &str) -> Option<usize> {
    anchor(content, &markdown::parse(content), fragment).map(|range| range.start)
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/links.test.ts: 'locates headings, slugs and block references outside code'.
    #[test]
    fn locates_headings_slugs_and_block_references_outside_code() {
        let content = "# First\n\n```\n## Skip\n```\n\n## Japanese practice\n\nA thought. ^note-id\n";
        assert_eq!(anchor_position(content, "Japanese practice"), content.find("## Japanese"));
        assert_eq!(anchor_position(content, "japanese-practice"), content.find("## Japanese"));
        assert_eq!(anchor_position(content, "^note-id"), content.find("A thought"));
        assert_eq!(anchor_position(content, "Skip"), None);
    }

    // tests/markdown-compatibility.test.ts: 'uses nested list block
    // identities and standalone structured-block IDs'.
    #[test]
    fn nested_list_items_and_standalone_ids() {
        let text =
            "Paragraph ^para\n\n- parent ^parent\n  - child ^child\n\n> Quoted\n\n^quote\n\n```\nignored ^code\n```\n\nEscaped \\^literal";
        assert_eq!(anchor_position(text, "^child"), text.find("- child"));
        assert_eq!(anchor_position(text, "^parent"), text.find("- parent"));
        assert_eq!(anchor_position(text, "^quote"), text.find("> Quoted"));
        assert_eq!(anchor_position(text, "^para"), Some(0));
        assert_eq!(anchor_position(text, "^code"), None);
        assert_eq!(anchor_position(text, "^literal"), None);
        // A list item's block runs to the end of its children.
        let parent = anchor(text, &markdown::parse(text), "^parent").unwrap();
        assert_eq!(&text[parent], "- parent ^parent\n  - child ^child");
    }

    #[test]
    fn an_empty_fragment_is_the_start() {
        assert_eq!(anchor_position("# A\n", ""), Some(0));
    }

    #[test]
    fn nested_paths_match_headings_in_order_at_any_level() {
        let text = "# Intro\n\n## Setup\n\n# Usage\n\n### Setup\n\ntext\n";
        let usage_setup = text.find("### Setup");
        assert_eq!(anchor_position(text, "Usage#Setup"), usage_setup);
        assert_eq!(anchor_position(text, "Intro#Setup"), text.find("## Setup"));
        // Not necessarily a child: the next match after the previous one.
        assert_eq!(anchor_position(text, "Intro#Usage"), text.find("# Usage"));
        // Each segment must come after the previous one's heading.
        assert_eq!(anchor_position(text, "Usage#Intro"), None);
        assert_eq!(anchor_position(text, "Setup#Setup"), usage_setup);
        assert_eq!(anchor_position(text, "Usage#Missing"), None);
    }

    #[test]
    fn duplicate_headings_take_the_first() {
        let text = "## Notes\n\none\n\n## Notes\n\ntwo\n";
        assert_eq!(anchor_position(text, "Notes"), Some(0));
        assert_eq!(anchor_position(text, "Notes#Notes"), text.rfind("## Notes"));
    }

    #[test]
    fn case_formatting_and_slugs() {
        let text = "## **Bold** `code` heading ##\n\n## Café, déjà vu!\n\nSetext title\n---\n";
        assert_eq!(anchor_position(text, "bold code heading"), Some(0));
        assert_eq!(anchor_position(text, "BOLD CODE HEADING"), Some(0));
        assert_eq!(anchor_position(text, "bold-code-heading"), Some(0));
        let cafe = text.find("## Café");
        assert_eq!(anchor_position(text, "Café, déjà vu!"), cafe);
        assert_eq!(anchor_position(text, "café-déjà-vu"), cafe);
        assert_eq!(anchor_position(text, "  café, DÉJÀ vu!  "), cafe);
        // Punctuation is only dropped by the slug, not from the fragment.
        assert_eq!(anchor_position(text, "cafe deja vu"), None);
        assert_eq!(anchor_position(text, "setext-title"), text.find("Setext title"));
    }

    #[test]
    fn headings_in_quotes_and_lists_count_and_ids_on_headings() {
        let text = "> ## Quoted heading\n\n- ## Listed\n\n## With id ^head\n";
        assert_eq!(anchor_position(text, "Quoted heading"), text.find("## Quoted"));
        assert_eq!(anchor_position(text, "listed"), text.find("## Listed"));
        assert_eq!(anchor_position(text, "^head"), text.find("## With id"));
        // The id is part of the heading's title, as in the TypeScript.
        assert_eq!(anchor_position(text, "With id"), None);
        assert_eq!(anchor_position(text, "with-id-head"), text.find("## With id"));
    }

    #[test]
    fn a_block_id_used_twice_is_not_found() {
        let text = "One ^same\n\nTwo ^same\n";
        assert_eq!(anchor_position(text, "^same"), None);
        assert_eq!(anchor_position(text, "^missing"), None);
    }

    #[test]
    fn titles_strip_markers_as_the_typescript_does() {
        assert_eq!(title("## A ##"), "A");
        assert_eq!(title("## A#"), "A#");
        assert_eq!(title("## a ## ##"), "a ##");
        assert_eq!(title("####### seven"), "####### seven");
        assert_eq!(title("Setext\n==="), "Setext");
    }
}
