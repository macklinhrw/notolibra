//! The vault's block index: `BlockIndex` (`src/blocks/index.ts`, as
//! `electron/knowledge-worker.ts` keeps it) and `BlockRuntime.search`
//! (`src/blocks/runtime.ts`). Each note's page is built once, when the
//! vault index reads the note; queries read no files.
//!
//! Positions are into each note's body (after valid frontmatter), as
//! `note_model::blocks` gives them.

use note_model::blocks::{BlockRecord, blocks_in, locale_key};
use note_model::frontmatter::inspect_frontmatter;
use note_model::references::knowledge_text;
use std::borrow::Cow;
use std::sync::Arc;

/// `search`'s default and the chooser's `limit`.
pub const LIMIT: usize = 60;

/// One note's blocks (`BlockPage`), with what queries check first: a set
/// of the page's byte trigrams (`pageTerms`), about a byte per distinct
/// trigram (a sorted list of them took four).
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub path: String,
    pub title: String,
    pub blocks: Vec<BlockRecord>,
    /// A Bloom filter of the lowercased texts' trigrams (one hash; its
    /// length a power of two).
    pub grams: Vec<u64>,
}

impl Page {
    /// A file's page: `blocksIn(knowledgeText(content))`, CRLF read as LF.
    pub fn from_file(path: &str, content: &str) -> Page {
        let content = normalize(content);
        let text = knowledge_text(&content);
        let start = inspect_frontmatter(&text).body_start().unwrap_or(0);
        let body = &text[start..];
        Page::new(path, blocks_in(body, &markdown::parse(body)))
    }

    /// The open note's page, from the editor's body and its parse.
    pub fn from_body(path: &str, body: &str, tree: &markdown::Tree) -> Page {
        Page::new(path, blocks_in(body, tree))
    }

    fn new(path: &str, blocks: Vec<BlockRecord>) -> Page {
        let mut grams = Vec::new();
        for block in &blocks {
            push_grams(&block.text.to_lowercase(), &mut grams);
        }
        grams.sort_unstable();
        grams.dedup();
        // About eight bits per trigram: a false positive per trigram one
        // time in nine, so a few query trigrams pass over nearly every page.
        let bits = (grams.len() * 8).next_power_of_two().clamp(256, 1 << 16);
        let mut set = vec![0u64; bits / 64];
        for gram in grams {
            let bit = gram_bit(gram, bits);
            set[bit / 64] |= 1 << (bit % 64);
        }
        Page { path: path.to_owned(), title: crate::catalog::title_of(path), blocks, grams: set }
    }

    fn has_grams(&self, grams: &[u32]) -> bool {
        let bits = self.grams.len() * 64;
        bits > 0
            && grams.iter().all(|&g| {
                let bit = gram_bit(g, bits);
                self.grams[bit / 64] & (1 << (bit % 64)) != 0
            })
    }
}

/// A trigram's bit in a set of `bits` (a power of two).
fn gram_bit(gram: u32, bits: usize) -> usize {
    (gram.wrapping_mul(0x9E37_79B1) as usize) & (bits - 1)
}

fn push_grams(text: &str, out: &mut Vec<u32>) {
    // Byte trigrams: a substring's trigrams are all in the text, so they
    // narrow pages as the UTF-16 ones do.
    for w in text.as_bytes().windows(3) {
        if !w.contains(&b'\n') {
            out.push((w[0] as u32) << 16 | (w[1] as u32) << 8 | w[2] as u32);
        }
    }
}

pub fn normalize(content: &str) -> Cow<'_, str> {
    if content.contains("\r\n") { Cow::Owned(content.replace("\r\n", "\n")) } else { Cow::Borrowed(content) }
}

/// A search result (`BlockHit`): a block of a page.
#[derive(Clone, Debug)]
pub struct Hit {
    pub page: Arc<Page>,
    pub index: usize,
}

impl Hit {
    pub fn block(&self) -> &BlockRecord {
        &self.page.blocks[self.index]
    }
    pub fn path(&self) -> &str {
        &self.page.path
    }
    pub fn title(&self) -> &str {
        &self.page.title
    }
}

/// The vault's pages in search order (title, then path).
#[derive(Debug, Default)]
pub struct Snapshot {
    pub pages: Vec<Arc<Page>>,
}

impl Snapshot {
    pub fn new(mut pages: Vec<Arc<Page>>) -> Snapshot {
        pages.sort_by_cached_key(|p| (locale_key(&p.title), locale_key(&p.path)));
        Snapshot { pages }
    }

    /// `BlockRuntime.search`: the open note (`live`, which stands in for its
    /// file) first, then the vault by title; blocks in document order; up to
    /// `limit`. `paths` limits the notes searched (the chooser's scopes).
    /// Every term must be in a block's text, ignoring case.
    pub fn search(&self, live: Option<&Arc<Page>>, query: &str, paths: Option<&[&str]>, limit: usize) -> Vec<Hit> {
        let lowered = query.to_lowercase();
        let terms: Vec<&str> = lowered.split_whitespace().collect();
        let mut grams = Vec::new();
        for term in terms.iter().filter(|t| t.len() >= 3) {
            push_grams(term, &mut grams);
        }
        grams.sort_unstable();
        grams.dedup();
        let maximum = limit.min(200);
        let mut results = Vec::new();
        if maximum == 0 {
            return results;
        }
        let current = live.map(|p| p.path.as_str());
        let order = live.into_iter().chain(self.pages.iter().filter(|p| Some(p.path.as_str()) != current));
        for page in order {
            if paths.is_some_and(|paths| !paths.contains(&page.path.as_str())) || !page.has_grams(&grams) {
                continue;
            }
            for (index, block) in page.blocks.iter().enumerate() {
                if block.text.is_empty() {
                    continue;
                }
                let lowered = block.text.to_lowercase();
                if !terms.iter().all(|t| lowered.contains(t)) {
                    continue;
                }
                results.push(Hit { page: page.clone(), index });
                if results.len() >= maximum {
                    return results;
                }
            }
        }
        results
    }

    /// How many blocks carry `id` (as their id or an alias), with `live`
    /// standing in for its file: `resolveBlock`'s count, which `label` needs
    /// to be exactly one.
    pub fn id_count(&self, live: Option<&Arc<Page>>, id: &str) -> usize {
        let current = live.map(|p| p.path.as_str());
        live.into_iter()
            .chain(self.pages.iter().filter(|p| Some(p.path.as_str()) != current))
            .flat_map(|p| p.blocks.iter())
            .filter(|b| b.id.as_deref() == Some(id) || b.aliases.iter().any(|a| a == id))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(path: &str, text: &str) -> Arc<Page> {
        Arc::new(Page::from_file(path, text))
    }

    fn texts(hits: &[Hit]) -> Vec<(String, String)> {
        hits.iter().map(|h| (h.path().to_owned(), h.block().text.clone())).collect()
    }

    #[test]
    fn searches_terms_current_first_then_by_title() {
        let snapshot = Snapshot::new(vec![
            page("b/Zeta.md", "A quiet river runs.\n\n- quiet stones\n"),
            page("Alpha.md", "The river is quiet today.\n"),
            page("Current.md", "On disk: a quiet river.\n"),
        ]);
        let live = Arc::new(Page::from_body("Current.md", "Live: quiet river here.\n", &markdown::parse("Live: quiet river here.\n")));
        let hits = snapshot.search(Some(&live), "RIVER quiet", None, LIMIT);
        assert_eq!(
            texts(&hits),
            vec![
                ("Current.md".into(), "Live: quiet river here.".into()),
                ("Alpha.md".into(), "The river is quiet today.".into()),
                ("b/Zeta.md".into(), "A quiet river runs.".into()),
            ]
        );
        // Short terms aren't trigram-filtered but still have to match.
        assert_eq!(snapshot.search(None, "qu st", None, LIMIT).len(), 1);
        // Scopes, limits, and an empty query matching every block with text.
        assert_eq!(texts(&snapshot.search(Some(&live), "quiet", Some(&["Current.md"]), LIMIT)).len(), 1);
        assert_eq!(snapshot.search(None, "quiet", None, 2).len(), 2);
        assert_eq!(snapshot.search(None, "", None, LIMIT).len(), 4);
        assert!(snapshot.search(None, "absent", None, LIMIT).is_empty());
    }

    #[test]
    fn titles_follow_locale_order() {
        let snapshot = Snapshot::new(vec![page("b.md", "x"), page("Ä.md", "x"), page("a.md", "x"), page("_c.md", "x")]);
        let order: Vec<&str> = snapshot.pages.iter().map(|p| p.path.as_str()).collect();
        assert_eq!(order, vec!["_c.md", "a.md", "Ä.md", "b.md"]);
    }

    #[test]
    fn body_positions_skip_frontmatter() {
        let p = page("Note.md", "---\ntags: [a]\n---\nFirst para ^abc\n");
        assert_eq!(p.blocks[0].from, 0);
        assert_eq!(p.blocks[0].id.as_deref(), Some("abc"));
        assert_eq!(p.title, "Note");
    }

    /// The block index used its own `knowledgeText` port until the vault
    /// index; note_model's gives the same text for its cases.
    #[test]
    fn knowledge_text_replaces_drawing_data() {
        let note = "---\ndrawing: v1\n---\nIntro line\n\n%%\n## Drawing text\nLabel one\n```drawing\n{\"elements\":[]}\n```\n%%\nAfter\n";
        assert_eq!(knowledge_text(note), "---\ndrawing: v1\n---\nIntro line\n\nLabel one\nAfter\n");
        let bare = "---\nartboard: v1\n---\nNotes\n```artboard\n{}\n```\n";
        assert_eq!(knowledge_text(bare), "---\nartboard: v1\n---\nNotes\n");
        let plain = "---\ntitle: x\n---\n```drawing\n{}\n```\n";
        assert_eq!(knowledge_text(plain), plain);
    }
}
