//! Page and block search: `src/search/matching.ts` (filters, terms, the
//! matcher and highlight pattern) and `SearchIndex.update`/`search`
//! (`src/search/index.ts`), with `sortHits` and `pageScore`.
//!
//! The index keeps each note's names and its searchable blocks (mdast's
//! paragraphs, headings, code and HTML of the note body), so queries read
//! no files and parse nothing. The TypeScript narrows block candidates with
//! trigram postings over `indexFold`ed text before verifying matches; here
//! each block keeps its `indexFold`ed text and candidates are the blocks
//! whose folded text contains every folded term (a byte search), verified
//! with the same matcher on the original text. Containment of the folded
//! term is implied by any case-insensitive match the matcher accepts, so the
//! results are the same, without the postings' memory. The scan runs on a
//! few threads.
//!
//! Positions are UTF-8 byte offsets into the note (the TypeScript's are
//! UTF-16); the excerpt's 90/260-unit window is counted in UTF-16 units as
//! the TypeScript counts it.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use markdown::NodeKind;
use memchr::memmem::Finder;
use regex::{Regex, RegexBuilder};

use crate::collate::LOCALE;
use crate::frontmatter::inspect_frontmatter;
use crate::references::{block_range, commonmark_tree, is_heading, is_paragraph, knowledge_text, utf16_back, utf16_forward};
use crate::text::{is_js_space, js_trim};

/// `SearchFilters['kind']`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ResultKind {
    #[default]
    All,
    Pages,
    Blocks,
}

impl ResultKind {
    pub fn value(self) -> &'static str {
        match self {
            ResultKind::All => "all",
            ResultKind::Pages => "pages",
            ResultKind::Blocks => "blocks",
        }
    }
}

/// `SearchFilters`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SearchFilters {
    pub kind: ResultKind,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub exact_phrase: bool,
}

impl SearchFilters {
    /// `searchFilters(value)`: a saved value, anything invalid at its default.
    pub fn from_json(value: Option<&serde_json::Value>) -> SearchFilters {
        let get = |key: &str| value.and_then(|v| v.get(key));
        SearchFilters {
            kind: match get("kind").and_then(|v| v.as_str()) {
                Some("pages") => ResultKind::Pages,
                Some("blocks") => ResultKind::Blocks,
                _ => ResultKind::All,
            },
            case_sensitive: get("caseSensitive").and_then(|v| v.as_bool()) == Some(true),
            whole_word: get("wholeWord").and_then(|v| v.as_bool()) == Some(true),
            exact_phrase: get("exactPhrase").and_then(|v| v.as_bool()) == Some(true),
        }
    }

    pub fn to_json(self) -> serde_json::Value {
        serde_json::json!({
            "kind": self.kind.value(),
            "caseSensitive": self.case_sensitive,
            "wholeWord": self.whole_word,
            "exactPhrase": self.exact_phrase,
        })
    }

    /// The Refine badge's count of active filters.
    pub fn count(self) -> usize {
        usize::from(self.kind != ResultKind::All)
            + usize::from(self.case_sensitive)
            + usize::from(self.whole_word)
            + usize::from(self.exact_phrase)
    }
}

/// `queryTerms(query, filters)`: the trimmed phrase, or its distinct words.
pub fn query_terms(query: &str, filters: SearchFilters) -> Vec<String> {
    let trimmed = js_trim(query);
    let mut seen = HashSet::new();
    let terms: Vec<&str> = if filters.exact_phrase {
        if trimmed.is_empty() { Vec::new() } else { vec![trimmed] }
    } else {
        trimmed.split(is_js_space).filter(|t| !t.is_empty()).collect()
    };
    terms.into_iter().filter(|t| seen.insert(*t)).map(str::to_owned).collect()
}

/// `[\p{L}\p{M}\p{N}_]`, the whole-word boundary's word characters.
fn is_word_char(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || c == '_';
    }
    c.is_alphanumeric() || is_mark(c)
}

/// `\p{M}` (combining marks).
fn is_mark(c: char) -> bool {
    use std::sync::LazyLock;
    static MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\p{M}$").expect("mark"));
    let mut buf = [0u8; 4];
    MARK.is_match(c.encode_utf8(&mut buf))
}

/// A term's literal, case-insensitive unless `caseSensitive` (`/u` or `/iu`).
fn literal(term: &str, filters: SearchFilters) -> Regex {
    RegexBuilder::new(&regex::escape(term)).case_insensitive(!filters.case_sensitive).build().expect("literal")
}

/// The first match of `pattern` in `text` at or after `from` whose ends are
/// word boundaries when `whole` (the lookarounds of `pattern()`).
fn find_term(pattern: &Regex, text: &str, mut from: usize, whole: bool) -> Option<(usize, usize)> {
    while from <= text.len() {
        let found = pattern.find_at(text, from)?;
        if !whole {
            return Some((found.start(), found.end()));
        }
        let before = text[..found.start()].chars().next_back().is_some_and(is_word_char);
        let after = text[found.end()..].chars().next().is_some_and(is_word_char);
        if !before && !after && !found.is_empty() {
            return Some((found.start(), found.end()));
        }
        from = found.start() + text[found.start()..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

/// `queryMatcher(query, filters)`: every term must match; the result is the
/// earliest term's position.
#[derive(Clone, Debug)]
pub struct Matcher {
    terms: Vec<Regex>,
    whole: bool,
}

impl Matcher {
    pub fn new(query: &str, filters: SearchFilters) -> Matcher {
        Matcher { terms: query_terms(query, filters).iter().map(|t| literal(t, filters)).collect(), whole: filters.whole_word }
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// The byte offset of the earliest term's first match, if every term matches.
    pub fn first(&self, text: &str) -> Option<usize> {
        let mut first = usize::MAX;
        for term in &self.terms {
            let (start, _) = find_term(term, text, 0, self.whole)?;
            first = first.min(start);
        }
        (first != usize::MAX).then_some(first)
    }
}

/// `highlightPattern(query, filters)` applied with `split`: the matched
/// ranges of `text`, longest term first at each position.
pub fn highlight_ranges(text: &str, query: &str, filters: SearchFilters) -> Vec<(usize, usize)> {
    let mut terms = query_terms(query, filters);
    if terms.is_empty() {
        return Vec::new();
    }
    // A stable sort by length, longest first, as the TypeScript sorts.
    terms.sort_by_key(|t| std::cmp::Reverse(t.encode_utf16().count()));
    let alternation = terms.iter().map(|t| regex::escape(t)).collect::<Vec<_>>().join("|");
    let Ok(any) = RegexBuilder::new(&alternation).case_insensitive(!filters.case_sensitive).build() else { return Vec::new() };
    let each: Vec<Regex> = terms
        .iter()
        .filter_map(|t| RegexBuilder::new(&format!("^(?:{})", regex::escape(t))).case_insensitive(!filters.case_sensitive).build().ok())
        .collect();
    let mut out = Vec::new();
    let mut at = 0;
    while at <= text.len() {
        let Some(found) = any.find_at(text, at) else { break };
        let start = found.start();
        // At this position, the first alternative whose ends are boundaries.
        let hit = each.iter().find_map(|pattern| {
            let m = pattern.find(&text[start..])?;
            let end = start + m.end();
            if m.is_empty() {
                return None;
            }
            if filters.whole_word {
                let before = text[..start].chars().next_back().is_some_and(is_word_char);
                let after = text[end..].chars().next().is_some_and(is_word_char);
                if before || after {
                    return None;
                }
            }
            Some(end)
        });
        match hit {
            Some(end) => {
                out.push((start, end));
                at = end;
            }
            None => at = start + text[start..].chars().next().map_or(1, char::len_utf8),
        }
    }
    out
}

/// `indexFold`: candidate folding (it may overmatch; the matcher verifies).
pub fn index_fold(text: &str) -> String {
    text.to_lowercase().to_uppercase().to_lowercase()
}

/// Whether `term`'s characters occur in order in `text`, close together:
/// within a window at most twice the term's length plus two. Letters
/// scattered over a long title ("recurson" in a 300-character podcast
/// title) used to match.
pub(crate) fn subsequence(text: &[char], term: &[char]) -> bool {
    let Some(&first) = term.first() else { return true };
    let window = term.len() * 2 + 2;
    for start in (0..text.len()).filter(|&i| text[i] == first) {
        let mut wanted = 1;
        for (offset, &letter) in text[start + 1..].iter().enumerate() {
            if wanted == term.len() || offset + 2 > window {
                break;
            }
            if letter == term[wanted] {
                wanted += 1;
            }
        }
        if wanted == term.len() {
            return true;
        }
    }
    false
}

/// Lower case without apostrophes, so "Bloom's" and "blooms" are one word.
fn plain(text: &str) -> String {
    text.chars().filter(|c| !matches!(c, '\'' | '\u{2019}')).flat_map(char::to_lowercase).collect()
}

/// The optimal string alignment distance (edits and adjacent swaps), or
/// `limit + 1` once it exceeds `limit`. Three rows of at most 64 letters
/// on the stack; longer words don't match.
fn distance(a: &[char], b: &[char], limit: usize) -> usize {
    const MAX: usize = 64;
    if a.len().abs_diff(b.len()) > limit || b.len() >= MAX {
        return limit + 1;
    }
    let (mut before, mut last, mut row) = ([0usize; MAX], [0usize; MAX], [0usize; MAX]);
    for (j, cell) in last.iter_mut().enumerate().take(b.len() + 1) {
        *cell = j;
    }
    for i in 1..=a.len() {
        row[0] = i;
        let mut best = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut d = (last[j] + 1).min(row[j - 1] + 1).min(last[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(before[j - 2] + 1);
            }
            row[j] = d;
            best = best.min(d);
        }
        if best > limit {
            return limit + 1;
        }
        before = last;
        last = row;
    }
    last[b.len()]
}

/// Whether every term is a word of `name` give or take a typo: one edit
/// for terms of 4 to 7 letters, two from 8 (adjacent letters swapped count
/// as one), apostrophes ignored; terms under 4 letters must be in the name
/// as typed. Terms come as ([`plain`], lower-case letters).
pub(crate) fn typo_match(name: &Loose, terms: &[LooseTerm]) -> bool {
    terms.iter().all(|term| {
        if name.plain.contains(term.plain.as_str()) {
            return true;
        }
        let limit = match term.letters.len() {
            0..=3 => return false,
            4..=7 => 1,
            _ => 2,
        };
        name.words.iter().any(|word| distance(&term.letters, word, limit) <= limit)
    })
}

/// A query term prepared once per search for the loose tiers.
pub(crate) struct LooseTerm {
    plain: String,
    letters: Vec<char>,
    pub(crate) lower: Vec<char>,
}

impl LooseTerm {
    pub(crate) fn new(term: &str) -> LooseTerm {
        let plain = plain(term);
        LooseTerm { letters: plain.chars().collect(), plain, lower: term.to_lowercase().chars().collect() }
    }
}

/// `pageScore`: 0 an exact name, 1 a name prefix, 2 a name match, 3 a path
/// match, 4 every term a word of a name give or take a typo, 5 a close
/// fuzzy subsequence of every term in a name; `None` otherwise.
fn page_score(
    names: &[String],
    loose: &[Loose],
    path: &str,
    query: &str,
    terms: &[String],
    loose_terms: &[LooseTerm],
    matcher: &Matcher,
    filters: SearchFilters,
) -> Option<u8> {
    let valid: Vec<&String> = names.iter().filter(|name| matcher.first(name).is_some()).collect();
    let normalize = |value: &str| if filters.case_sensitive { value.to_owned() } else { value.to_lowercase() };
    let query = normalize(query);
    if valid.iter().any(|name| normalize(name) == query) {
        return Some(0);
    }
    if valid.iter().any(|name| normalize(name).starts_with(&query)) {
        return Some(1);
    }
    if !valid.is_empty() {
        return Some(2);
    }
    if matcher.first(path).is_some() {
        return Some(3);
    }
    if !(!filters.whole_word && !filters.exact_phrase && !filters.case_sensitive) {
        return None;
    }
    if loose.iter().any(|name| typo_match(name, loose_terms)) {
        return Some(4);
    }
    if terms.iter().all(|t| t.encode_utf16().count() >= 2)
        && loose.iter().any(|name| loose_terms.iter().all(|t| subsequence(&name.lower, &t.lower)))
    {
        return Some(5);
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HitKind {
    Page,
    Block,
}

/// `SearchHit`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub kind: HitKind,
    pub path: String,
    pub title: String,
    /// A block's excerpt (`…` where cut); empty for pages.
    pub text: String,
    /// A block's match, as a byte offset into the note.
    pub position: usize,
    pub score: u8,
}

/// `SearchResults`: the first `limit` of each kind, and full counts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchResults {
    pub pages: Vec<SearchHit>,
    pub blocks: Vec<SearchHit>,
    pub page_count: usize,
    pub block_count: usize,
}

/// `sortHits`' order: score, title, path, position.
pub fn compare_hits(a: &SearchHit, b: &SearchHit) -> Ordering {
    a.score
        .cmp(&b.score)
        .then_with(|| LOCALE.compare(&a.title, &b.title))
        .then_with(|| LOCALE.compare(&a.path, &b.path))
        .then_with(|| a.position.cmp(&b.position))
}

/// `sortHits(hits).slice(0, limit)` without sorting what the slice drops.
pub fn top_hits(mut hits: Vec<SearchHit>, limit: usize) -> Vec<SearchHit> {
    if hits.len() > limit && limit > 0 {
        hits.select_nth_unstable_by(limit - 1, compare_hits);
        hits.truncate(limit);
    }
    if limit == 0 {
        hits.clear();
    }
    hits.sort_by(compare_hits);
    hits
}

/// One searchable block of a note: mdast's paragraph, heading, code or HTML.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchBlock {
    pub text: String,
    /// The block's start in the (knowledge) text of the note.
    pub position: usize,
}

/// The blocks `SearchIndex.update` indexes, from a note's content (its
/// knowledge text, without a valid header).
pub fn search_blocks(content: &str) -> Vec<SearchBlock> {
    let content = knowledge_text(content);
    let header = inspect_frontmatter(&content);
    let offset = header.body_start().unwrap_or(0);
    let body = &content[offset..];
    let (tree, _) = commonmark_tree(body);
    let raw = tree.raw();
    let mut blocks = Vec::new();
    let mut index = 0usize;
    while index < raw.len() {
        let node = raw[index];
        let code = matches!(
            node.kind,
            NodeKind::FencedCode
                | NodeKind::CodeBlock
                | NodeKind::HTMLBlock
                | NodeKind::CommentBlock
                | NodeKind::ProcessingInstructionBlock
        );
        if is_paragraph(node.kind) || is_heading(node.kind) || code {
            let (from, to) = block_range(&tree, index as u32, body);
            blocks.push(SearchBlock { text: body[from..to].to_owned(), position: offset + from });
            index = node.end as usize;
            continue;
        }
        index += 1;
    }
    blocks
}

/// A note as the index keeps it.
#[derive(Clone, Debug)]
struct Page {
    revision: u64,
    title: String,
    names: Vec<String>,
    /// Each name prepared for loose matching ([`Loose`]).
    loose: Vec<Loose>,
    blocks: Vec<Block>,
}

/// A name as the typo and fuzzy tiers read it, made once per note: lower
/// case without apostrophes, its words, and its lower-case letters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Loose {
    plain: String,
    words: Vec<Vec<char>>,
    pub(crate) lower: Vec<char>,
}

impl Loose {
    pub(crate) fn new(name: &str) -> Loose {
        let plain = plain(name);
        let words = plain.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| w.chars().collect()).collect();
        Loose { plain, words, lower: name.to_lowercase().chars().collect() }
    }
}

fn loose_names(names: &[String]) -> Vec<Loose> {
    names.iter().map(|n| Loose::new(n)).collect()
}

#[derive(Clone, Debug)]
struct Block {
    text: String,
    folded: String,
    position: usize,
    /// A 512-bit set of the folded text's byte trigrams: a block lacking a
    /// term's trigrams can't contain it, so most blocks are passed over
    /// without a scan (Electron narrows with trigram postings).
    grams: [u64; 8],
}

/// The bit a byte trigram sets in a [`Block`]'s set.
fn gram_bit(w: &[u8]) -> usize {
    let gram = (w[0] as u32) << 16 | (w[1] as u32) << 8 | w[2] as u32;
    (gram.wrapping_mul(0x9E37_79B1) >> 23) as usize
}

/// The trigram set of folded text.
pub fn gram_set(folded: &str) -> [u64; 8] {
    let mut set = [0u64; 8];
    for w in folded.as_bytes().windows(3) {
        let bit = gram_bit(w);
        set[bit / 64] |= 1 << (bit % 64);
    }
    set
}

fn has_grams(set: &[u64; 8], wanted: &[u64; 8]) -> bool {
    set.iter().zip(wanted).all(|(a, b)| a & b == *b)
}

/// What [`SearchIndex::search`] takes besides the query.
#[derive(Clone, Debug)]
pub struct SearchOptions<'a> {
    /// A folder: only notes below it.
    pub scope: &'a str,
    /// Paths left out (their unsaved drafts are searched instead).
    pub exclude: &'a [String],
    pub limit: usize,
    pub filters: SearchFilters,
}

impl Default for SearchOptions<'_> {
    fn default() -> Self {
        SearchOptions { scope: "", exclude: &[], limit: 100, filters: SearchFilters::default() }
    }
}

/// `SearchIndex`: a rebuildable, revision-aware index of notes' names and
/// blocks.
#[derive(Clone, Debug, Default)]
pub struct SearchIndex {
    pages: HashMap<String, Page>,
    /// Each page's place in `sortHits`' title-then-path order, so ranking a
    /// search compares integers: built by [`SearchIndex::rank`] (off the
    /// main thread), then kept as single pages come and go. Ranks leave
    /// gaps, so a page joins between its neighbours without renumbering
    /// the rest (a change of one note used to rank the whole vault again).
    ranks: HashMap<String, u64>,
    /// The paths in that order, while ranked.
    order: Vec<String>,
    ranked: bool,
}

/// The gap between consecutive ranks when they're numbered afresh.
const RANK_GAP: u64 = 1 << 32;

fn revision_of(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl SearchIndex {
    pub fn new() -> SearchIndex {
        SearchIndex::default()
    }

    pub fn len(&self) -> usize {
        self.pages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    pub fn contains(&self, path: &str) -> bool {
        self.pages.contains_key(path)
    }

    /// `update(note)`: indexes a note's title, aliases and blocks, unless its
    /// content is unchanged.
    pub fn update(&mut self, path: &str, title: &str, content: &str, aliases: &[String]) {
        let revision = revision_of(content);
        if self.pages.get(path).is_some_and(|page| page.revision == revision) {
            return;
        }
        let page = Self::analyse(title, content, aliases, revision);
        self.put(path, page);
    }

    /// Adds or replaces a page, keeping the ranks when they're kept.
    fn put(&mut self, path: &str, page: Page) {
        let moved = self.pages.get(path).is_none_or(|old| old.title != page.title);
        if moved && self.ranked {
            self.unrank(path);
        }
        self.pages.insert(path.to_owned(), page);
        if moved && self.ranked {
            self.rank_one(path);
        }
    }

    /// `(title, path)` order, as `sortHits` breaks ties.
    fn before(&self, a: &str, b: &str) -> Ordering {
        let title = |p: &str| self.pages.get(p).map_or("", |page| page.title.as_str());
        LOCALE.compare(title(a), title(b)).then_with(|| LOCALE.compare(a, b))
    }

    /// Takes a ranked page out of the order.
    fn unrank(&mut self, path: &str) {
        if self.ranks.remove(path).is_some() {
            let at = self.order.partition_point(|p| self.before(p, path) == Ordering::Less);
            if let Some(i) = (at..self.order.len()).find(|&i| self.order[i] == path).or_else(|| self.order.iter().position(|p| p == path)) {
                self.order.remove(i);
            }
        }
    }

    /// Puts a page in its place in the order, between its neighbours' ranks.
    fn rank_one(&mut self, path: &str) {
        let at = self.order.partition_point(|p| self.before(p, path) == Ordering::Less);
        let low = at.checked_sub(1).map_or(0, |i| self.ranks[&self.order[i]]);
        let high = self.order.get(at).map_or(low + 2 * RANK_GAP, |p| self.ranks[p]);
        self.order.insert(at, path.to_owned());
        if high - low < 2 {
            // No room left here: number them all again.
            self.ranks = self.order.iter().enumerate().map(|(i, p)| (p.clone(), (i as u64 + 1) * RANK_GAP)).collect();
        } else {
            self.ranks.insert(path.to_owned(), low + (high - low) / 2);
        }
    }

    /// Takes an entry made off the index's lock ([`SearchIndex::prepare`]).
    pub fn insert(&mut self, path: &str, prepared: PreparedPage) {
        self.put(path, prepared.0);
    }

    /// Orders the pages by title, then path (`localeCompare`), for ranking.
    pub fn rank(&mut self) {
        if !self.ranked {
            (self.ranks, self.order) = Self::ranks_of(&self.pages);
            self.ranked = true;
        }
    }

    fn ranks_of(pages: &HashMap<String, Page>) -> (HashMap<String, u64>, Vec<String>) {
        let mut order: Vec<(&String, &String)> = pages.iter().map(|(path, page)| (&page.title, path)).collect();
        // Each title's and path's collation elements once, not per comparison.
        order.sort_by_cached_key(|(title, path)| (LOCALE.key(title), LOCALE.key(path)));
        let ranks = order.iter().enumerate().map(|(i, (_, path))| ((*path).clone(), (i as u64 + 1) * RANK_GAP)).collect();
        (ranks, order.into_iter().map(|(_, path)| path.clone()).collect())
    }

    /// Analyses a note without the index, so many can be analysed in
    /// parallel and inserted together.
    pub fn prepare(title: &str, content: &str, aliases: &[String]) -> PreparedPage {
        PreparedPage(Self::analyse(title, content, aliases, revision_of(content)))
    }

    fn analyse(title: &str, content: &str, aliases: &[String], revision: u64) -> Page {
        let blocks = search_blocks(content)
            .into_iter()
            .map(|block| {
                let folded = index_fold(&block.text);
                Block { grams: gram_set(&folded), folded, text: block.text, position: block.position }
            })
            .collect();
        let mut names = vec![title.to_owned()];
        names.extend(aliases.iter().cloned());
        Page { revision, title: title.to_owned(), loose: loose_names(&names), names, blocks }
    }

    pub fn remove(&mut self, path: &str) {
        if self.pages.contains_key(path) {
            if self.ranked {
                self.unrank(path);
            }
            self.pages.remove(path);
        }
    }

    /// `removeTree(directory)`: every note below a folder.
    pub fn remove_tree(&mut self, directory: &str) {
        let prefix = format!("{directory}/");
        self.pages.retain(|path, _| !path.starts_with(&prefix));
        self.ranked = false;
    }

    /// `retain(paths)`: drops notes not in `paths`.
    pub fn retain(&mut self, paths: &HashSet<String>) {
        self.pages.retain(|path, _| paths.contains(path));
        self.ranked = false;
    }

    /// Paths and titles, for callers listing notes.
    pub fn titles(&self) -> impl Iterator<Item = (&str, &str)> {
        self.pages.iter().map(|(path, page)| (path.as_str(), page.title.as_str()))
    }

    /// Whether a note's title or alias is `name`, ignoring case (the
    /// create-page row's `existingPage`).
    pub fn has_name(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        !name.is_empty() && self.pages.values().any(|page| page.names.iter().any(|n| n.to_lowercase() == name))
    }

    /// `search(query, options)`. Hits are ranked by score, then the page's
    /// title and path, then position (`sortHits`), with the excerpts and
    /// strings made only for the hits returned.
    pub fn search(&self, query: &str, options: &SearchOptions) -> SearchResults {
        let filters = options.filters;
        let terms = query_terms(query, filters);
        if terms.is_empty() {
            return SearchResults::default();
        }
        let fallback;
        let ranks = if self.ranked {
            &self.ranks
        } else {
            fallback = Self::ranks_of(&self.pages).0;
            &fallback
        };
        let rank = |path: &String| ranks.get(path).copied().unwrap_or(u64::MAX);
        let matcher = Matcher::new(query, filters);
        // One term that is the whole query: every match is a phrase match.
        let phrase = (terms.len() > 1 || filters.whole_word || filters.exact_phrase)
            .then(|| Matcher::new(query, SearchFilters { exact_phrase: true, ..filters }));
        let omitted: HashSet<&str> = options.exclude.iter().map(String::as_str).collect();
        let scope = if options.scope.is_empty() { String::new() } else { format!("{}/", options.scope) };
        let allowed = |path: &str| !omitted.contains(path) && (scope.is_empty() || path.starts_with(&scope));
        let trimmed = js_trim(query);
        let limit = options.limit;
        // Pages.
        let loose_terms: Vec<LooseTerm> = terms.iter().map(|t| LooseTerm::new(t)).collect();
        let mut pages: Vec<(u8, u64, &String, &Page)> = Vec::new();
        if filters.kind != ResultKind::Blocks {
            for (path, page) in &self.pages {
                if allowed(path)
                    && let Some(score) = page_score(&page.names, &page.loose, path, trimmed, &terms, &loose_terms, &matcher, filters)
                {
                    pages.push((score, rank(path), path, page));
                }
            }
        }
        let page_count = pages.len();
        let page_key = |a: &(u8, u64, &String, &Page)| (a.0, a.1);
        if pages.len() > limit && limit > 0 {
            pages.select_nth_unstable_by_key(limit - 1, page_key);
        }
        pages.truncate(limit);
        pages.sort_by_key(page_key);
        let pages: Vec<SearchHit> = pages
            .into_iter()
            .map(|(score, _, path, page)| SearchHit {
                kind: HitKind::Page,
                path: path.clone(),
                title: page.title.clone(),
                text: String::new(),
                position: 0,
                score,
            })
            .collect();
        if filters.kind == ResultKind::Pages {
            return SearchResults { pages, blocks: Vec::new(), page_count, block_count: 0 };
        }
        // Blocks: candidates by folded containment, verified on the text.
        let folded: Vec<String> = terms.iter().map(|t| index_fold(t)).collect();
        let finders: Vec<Finder> = folded.iter().map(|t| Finder::new(t.as_bytes())).collect();
        let mut wanted = [0u64; 8];
        for term in &folded {
            for (word, bits) in wanted.iter_mut().zip(gram_set(term)) {
                *word |= bits;
            }
        }
        let candidates: Vec<(&String, &Page, u64)> =
            self.pages.iter().filter(|(path, _)| allowed(path)).map(|(path, page)| (path, page, rank(path))).collect();
        /// (score, page rank, position, candidate, block, match).
        type Found = (u8, u64, usize, u32, u32, usize);
        let scan = |offset: usize, part: &[(&String, &Page, u64)]| -> Vec<Found> {
            let mut out = Vec::new();
            for (i, (_, page, rank)) in part.iter().enumerate() {
                for (b, block) in page.blocks.iter().enumerate() {
                    if !has_grams(&block.grams, &wanted) || !finders.iter().all(|finder| finder.find(block.folded.as_bytes()).is_some()) {
                        continue;
                    }
                    let Some(at) = matcher.first(&block.text) else { continue };
                    let score = match &phrase {
                        Some(phrase) if phrase.first(&block.text).is_none() => 1,
                        _ => 0,
                    };
                    out.push((score, *rank, block.position + at, (offset + i) as u32, b as u32, at));
                }
            }
            out
        };
        let threads = if candidates.len() >= 256 { std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(2, 4) } else { 1 };
        let mut found: Vec<Found> = if threads == 1 {
            scan(0, &candidates)
        } else {
            let chunk = candidates.len().div_ceil(threads);
            let scan = &scan;
            std::thread::scope(|s| {
                let handles: Vec<_> =
                    candidates.chunks(chunk).enumerate().map(|(n, part)| s.spawn(move || scan(n * chunk, part))).collect();
                handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
            })
        };
        let block_count = found.len();
        let key = |f: &Found| (f.0, f.1, f.2);
        if found.len() > limit && limit > 0 {
            found.select_nth_unstable_by_key(limit - 1, key);
        }
        found.truncate(limit);
        found.sort_by_key(key);
        let blocks = found
            .into_iter()
            .map(|(score, _, position, page, block, at)| {
                let (path, page, _) = candidates[page as usize];
                let text = &page.blocks[block as usize].text;
                SearchHit { kind: HitKind::Block, path: path.clone(), title: page.title.clone(), text: excerpt(text, at), position, score }
            })
            .collect();
        SearchResults { pages, blocks, page_count, block_count }
    }
}

/// A note analysed for the index ([`SearchIndex::prepare`]).
#[derive(Clone, Debug)]
pub struct PreparedPage(Page);

impl PreparedPage {
    /// What the vault index's cache stores: the revision, title, names, and
    /// each block's text, folded text and position.
    /// The trigram sets are rebuilt from the folded text when read back.
    pub fn parts(&self) -> (u64, &str, &[String], impl Iterator<Item = (&str, &str, usize)>) {
        let page = &self.0;
        (page.revision, &page.title, &page.names, page.blocks.iter().map(|b| (b.text.as_str(), b.folded.as_str(), b.position)))
    }

    /// A page read back from [`PreparedPage::parts`].
    pub fn from_parts(revision: u64, title: String, names: Vec<String>, blocks: Vec<(String, String, usize)>) -> PreparedPage {
        let blocks =
            blocks.into_iter().map(|(text, folded, position)| Block { grams: gram_set(&folded), text, folded, position }).collect();
        PreparedPage(Page { revision, title, loose: loose_names(&names), names, blocks })
    }
}

/// A block's excerpt around a match: 90 UTF-16 units before and 260 after,
/// trimmed, with `…` where cut.
fn excerpt(text: &str, at: usize) -> String {
    let start = utf16_back(text, at, 90);
    let end = utf16_forward(text, at, 260);
    format!("{}{}{}", if start > 0 { "…" } else { "" }, js_trim(&text[start..end]), if end < text.len() { "…" } else { "" })
}

/// Merges search results from the disk index and an overlay of unsaved
/// drafts (`useSearch`): each kind sorted and cut again, counts summed.
pub fn merge_results(a: SearchResults, b: SearchResults, limit: usize) -> SearchResults {
    let mut pages = a.pages;
    pages.extend(b.pages);
    let mut blocks = a.blocks;
    blocks.extend(b.blocks);
    SearchResults {
        pages: top_hits(pages, limit),
        blocks: top_hits(blocks, limit),
        page_count: a.page_count + b.page_count,
        block_count: a.block_count + b.block_count,
    }
}

/// `canCreate`'s name rule: 1–120 characters, none of `<>:"/\|?*` or
/// control characters, not starting or ending with a dot.
pub fn creatable_name(query: &str) -> bool {
    let trimmed = js_trim(query);
    let length = trimmed.encode_utf16().count();
    length > 0
        && length <= 120
        && !query.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 0x20)
        && !trimmed.starts_with('.')
        && !trimmed.ends_with('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(index: &mut SearchIndex, path: &str, content: &str, aliases: &[&str]) {
        let title = path.rsplit('/').next().unwrap().trim_end_matches(".md");
        let aliases: Vec<String> = aliases.iter().map(|a| a.to_string()).collect();
        index.update(path, title, content, &aliases);
    }

    fn with(filters: SearchFilters) -> SearchOptions<'static> {
        SearchOptions { filters, ..Default::default() }
    }

    fn filters(f: impl FnOnce(&mut SearchFilters)) -> SearchFilters {
        let mut value = SearchFilters::default();
        f(&mut value);
        value
    }

    #[test]
    fn ranks_pages_aliases_and_fuzzy_titles_and_finds_blocks_at_their_offsets() {
        let mut index = SearchIndex::new();
        let content = "---\ntags: [hidden]\n---\n# Lesson\n\n- learn Japanese here\n- Japanese later\n\n日本語の練習\n";
        note(&mut index, "Course/Japanese.md", content, &["Nihongo"]);
        note(&mut index, "Japanese history.md", "Background", &[]);
        let titles: Vec<String> = index.search("Japanese", &Default::default()).pages.into_iter().map(|h| h.title).collect();
        assert_eq!(titles, ["Japanese", "Japanese history"]);
        assert_eq!(index.search("Nihongo", &Default::default()).pages[0].path, "Course/Japanese.md");
        assert_eq!(index.search("jpnse", &Default::default()).pages[0].path, "Course/Japanese.md");
        assert_eq!(index.search("here Japanese", &Default::default()).blocks.len(), 1);
        let positions: Vec<usize> = index.search("Japanese", &Default::default()).blocks.iter().map(|h| h.position).collect();
        assert_eq!(positions, [content.find("Japanese").unwrap(), content.rfind("Japanese").unwrap()]);
        assert_eq!(index.search("日本語", &Default::default()).blocks.len(), 1);
        assert_eq!(index.search("hidden", &Default::default()).blocks.len(), 0);
    }

    #[test]
    fn updates_revisions_removes_stale_blocks_respects_scope_and_counts_beyond_the_limit() {
        let mut index = SearchIndex::new();
        note(&mut index, "A/Test.md", "old match\n\nnext match", &[]);
        note(&mut index, "AB/Test.md", "other match", &[]);
        let scoped = index.search("match", &SearchOptions { scope: "A", limit: 1, ..Default::default() });
        assert_eq!(scoped.block_count, 2);
        assert_eq!(scoped.blocks.len(), 1);
        assert_eq!(scoped.blocks[0].text, "old match");
        let exclude = vec!["A/Test.md".to_owned()];
        assert_eq!(index.search("match", &SearchOptions { exclude: &exclude, ..Default::default() }).block_count, 1);
        note(&mut index, "A/Test.md", "new token", &[]);
        assert_eq!(index.search("old", &Default::default()).block_count, 0);
        index.remove("AB/Test.md");
        assert_eq!(index.search("match", &Default::default()).block_count, 0);
        note(&mut index, "A/Child/Test.md", "retained", &[]);
        note(&mut index, "AB/Test.md", "retained", &[]);
        index.remove_tree("A");
        let paths: Vec<String> = index.search("retained", &Default::default()).blocks.into_iter().map(|h| h.path).collect();
        assert_eq!(paths, ["AB/Test.md"]);
        index.retain(&HashSet::new());
        assert_eq!(index.search("Test", &Default::default()).page_count, 0);
    }

    #[test]
    fn limits_result_types_and_keeps_full_counts_before_pagination() {
        let mut index = SearchIndex::new();
        note(&mut index, "Cat.md", "cat one\n\ncat two", &[]);
        let blocks =
            index.search("cat", &SearchOptions { limit: 1, filters: filters(|f| f.kind = ResultKind::Blocks), ..Default::default() });
        assert_eq!((blocks.pages.len(), blocks.page_count, blocks.block_count), (0, 0, 2));
        assert_eq!(blocks.blocks[0].text, "cat one");
        let pages = index.search("cat", &with(filters(|f| f.kind = ResultKind::Pages)));
        assert_eq!((pages.blocks.len(), pages.block_count, pages.page_count), (0, 0, 1));
    }

    #[test]
    fn matches_case_in_names_aliases_and_blocks() {
        let mut index = SearchIndex::new();
        let content = "coffee first, Coffee second";
        note(&mut index, "Coffee.md", content, &["Java"]);
        let case = with(filters(|f| f.case_sensitive = true));
        assert_eq!(index.search("Coffee", &case).blocks[0].position, content.find("Coffee").unwrap());
        assert!(index.search("java", &case).pages.is_empty());
        assert_eq!(index.search("Java", &case).page_count, 1);
        assert_eq!(index.search("COFFEE", &case).block_count, 0);
    }

    #[test]
    fn uses_unicode_word_boundaries_and_skips_earlier_partial_matches() {
        let mut index = SearchIndex::new();
        let content = "scatter cats cat_name (cat)";
        let full = format!("{content}\n\ncafés café\n\n日本語の練習 日本語");
        note(&mut index, "Example.md", &full, &[]);
        let whole = with(filters(|f| f.whole_word = true));
        assert_eq!(index.search("cat", &whole).blocks[0].position, content.find("(cat)").unwrap() + 1);
        assert_eq!(index.search("café", &whole).blocks[0].position, format!("{content}\n\ncafés café").rfind("café").unwrap());
        assert_eq!(index.search("日本語", &whole).block_count, 1);
        let ranges = highlight_ranges(content, "cat", whole.filters);
        assert_eq!(ranges, [(content.find("(cat)").unwrap() + 1, content.find("(cat)").unwrap() + 4)]);
    }

    #[test]
    fn supports_literal_phrases_and_combined_flags_without_fuzzy_fallbacks() {
        let mut index = SearchIndex::new();
        note(&mut index, "Japanese.md", "Red fox\n\nred fast fox\n\nfox red\n\nred foxes\n\nC++ [x]", &[]);
        assert_eq!(index.search("red fox", &Default::default()).block_count, 4);
        assert_eq!(index.search("red fox", &with(filters(|f| f.exact_phrase = true))).block_count, 2);
        let strict = filters(|f| {
            f.exact_phrase = true;
            f.case_sensitive = true;
            f.whole_word = true;
        });
        assert_eq!(index.search("Red fox", &with(strict)).block_count, 1);
        assert_eq!(index.search("C++ [x]", &with(filters(|f| f.exact_phrase = true))).block_count, 1);
        for strict in [filters(|f| f.whole_word = true), filters(|f| f.exact_phrase = true)] {
            assert_eq!(index.search("jpnse", &with(strict)).page_count, 0);
        }
    }

    #[test]
    fn keeps_indexed_unicode_case_matches_and_original_positions() {
        let mut index = SearchIndex::new();
        let content = "İ prefix cat; ΣΟΣ and ſun and GROẞ";
        note(&mut index, "Example.md", content, &[]);
        assert_eq!(index.search("cat", &Default::default()).blocks[0].position, content.find("cat").unwrap());
        assert_eq!(index.search("σος", &Default::default()).block_count, 1);
        assert_eq!(index.search("sun", &Default::default()).block_count, 1);
        assert_eq!(index.search("groß", &Default::default()).block_count, 1);
        assert_eq!(index.search("sun", &with(filters(|f| f.case_sensitive = true))).block_count, 0);
    }

    #[test]
    fn highlights_every_term_longest_first() {
        let text = "Planning the plan";
        assert_eq!(highlight_ranges(text, "plan planning", SearchFilters::default()), [(0, 8), (13, 17)]);
        assert!(highlight_ranges(text, "  ", SearchFilters::default()).is_empty());
    }

    #[test]
    fn indexes_code_and_html_blocks_and_block_ids() {
        let mut index = SearchIndex::new();
        let content = "Intro paragraph ^sb-1234\n\n```rust\nfn needle() {}\n```\n\n<div>markup here</div>\n";
        note(&mut index, "Code.md", content, &[]);
        let hit = &index.search("needle", &Default::default()).blocks[0];
        assert_eq!(hit.position, content.find("needle").unwrap());
        assert_eq!(index.search("markup", &Default::default()).block_count, 1);
        let id = &index.search("sb-1234", &Default::default()).blocks[0];
        assert_eq!(id.text, "Intro paragraph ^sb-1234");
    }

    #[test]
    fn cuts_excerpts_around_the_match() {
        let long = format!("{} needle {}", "a".repeat(200), "b".repeat(400));
        let mut index = SearchIndex::new();
        note(&mut index, "Long.md", &long, &[]);
        let hit = &index.search("needle", &Default::default()).blocks[0];
        assert!(hit.text.starts_with('…') && hit.text.ends_with('…'));
        assert_eq!(hit.text.chars().filter(|&c| c == 'a').count(), 89);
    }

    #[test]
    fn filters_round_trip_and_creatable_names() {
        let value = serde_json::json!({ "kind": "blocks", "caseSensitive": true, "wholeWord": "yes" });
        let filters = SearchFilters::from_json(Some(&value));
        assert_eq!(filters, SearchFilters { kind: ResultKind::Blocks, case_sensitive: true, whole_word: false, exact_phrase: false });
        assert_eq!(SearchFilters::from_json(Some(&filters.to_json())), filters);
        assert_eq!(filters.count(), 2);
        assert!(creatable_name("New idea"));
        assert!(!creatable_name("a/b") && !creatable_name(".hidden") && !creatable_name("end.") && !creatable_name("  "));
    }

    #[test]
    fn finds_titles_through_typos_but_not_scattered_letters() {
        let mut index = SearchIndex::new();
        note(&mut index, "Books/Getting Things Done.md", "A book.", &[]);
        note(&mut index, "Topics/Bloom's taxonomy.md", "Levels.", &[]);
        note(&mut index, "Find shortest weighted paths with Dijkstra.md", "Graphs.", &[]);
        note(&mut index, "Podcasts/Bill Gurley on Investing Rules, Finding Outliers, Insights From Jeff Bezos.md", "Talk.", &[]);
        let pages = |q: &str| index.search(q, &Default::default()).pages.into_iter().map(|h| (h.title, h.score)).collect::<Vec<_>>();
        assert_eq!(pages("getting thigns done"), [("Getting Things Done".to_owned(), 4)]);
        assert_eq!(pages("blooms taxonomy"), [("Bloom's taxonomy".to_owned(), 4)]);
        assert_eq!(pages("dijkstras"), [("Find shortest weighted paths with Dijkstra".to_owned(), 4)]);
        // Letters spread over a long title no longer match.
        assert!(pages("recurson").is_empty());
        // Strict modes have no loose tiers.
        assert!(index.search("getting thigns done", &with(filters(|f| f.whole_word = true))).pages.is_empty());
    }

    /// Ranks kept page by page order pages as ranking them afresh does.
    #[test]
    fn incremental_ranks_match_a_fresh_ranking() {
        let mut index = SearchIndex::new();
        for (path, title) in [("b.md", "b"), ("a.md", "a"), ("Ä.md", "Ä"), ("x/a.md", "a"), ("_c.md", "_c")] {
            index.update(path, title, "text", &[]);
        }
        index.rank();
        index.update("m.md", "m", "text", &[]);
        index.update("a2.md", "a", "other", &[]);
        index.remove("b.md");
        index.update("x/a.md", "zz", "renamed", &[]);
        for i in 0..40 {
            // Many joins at one place use up the gap and renumber.
            index.update(&format!("aa/{i}.md"), "aa", "text", &[]);
        }
        assert!(index.ranked);
        let mut kept: Vec<(&u64, &String)> = index.ranks.iter().map(|(p, r)| (r, p)).collect();
        kept.sort();
        let kept: Vec<&String> = kept.into_iter().map(|(_, p)| p).collect();
        let (_, fresh) = SearchIndex::ranks_of(&index.pages);
        assert_eq!(kept, fresh.iter().collect::<Vec<_>>());
        assert_eq!(index.order, fresh);
    }
}
