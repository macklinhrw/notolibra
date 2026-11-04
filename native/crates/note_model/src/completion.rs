//! Wiki-link completion: the `[[` query, the file catalog, matching and
//! ranking, and the inserted text.
//!
//! - Ranking context: `src/notes/completion-ranking.ts`.
//! - Query, catalog and matching: `src/editor/wiki-matches.ts`.
//! - When the picker opens, keyboard movement, status text and the
//!   inserted text: the pure parts of `src/editor/wiki-completion.ts`.
//!
//! Sorting uses `Intl.Collator(undefined, { numeric: true, sensitivity:
//! 'base' })` in the TypeScript; here an approximation of ICU's root
//! collation (see `collate.rs`), exact for ASCII names.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use markdown::{NodeKind, Tree};

use crate::collate::NAMES;
use crate::text::{encode_uri_char, js_trim, line_start};

/// A snapshot shared by wiki and page-tag completion (`CompletionRanking`):
/// open notes first, then the newest. No file reads while typing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CompletionRanking {
    /// Vault-relative paths of open notes.
    pub open: HashSet<String>,
    /// Creation times (any monotonic unit, e.g. ms since the epoch) by path,
    /// shared: one map for the vault, read by every picker.
    pub created: Arc<HashMap<String, f64>>,
}

/// `compareCompletionContext(a, b, ranking)`: open before closed, then newer
/// before older. Missing, non-finite and non-positive times count as 0.
/// Without a ranking everything ties.
pub fn compare_completion_context(
    a: Option<&str>,
    b: Option<&str>,
    ranking: Option<&CompletionRanking>,
) -> Ordering {
    let Some(ranking) = ranking else {
        return Ordering::Equal;
    };
    let open = |path: Option<&str>| {
        path.is_some_and(|path| !path.is_empty() && ranking.open.contains(path))
    };
    let created = |path: Option<&str>| {
        path.filter(|path| !path.is_empty())
            .and_then(|path| ranking.created.get(path))
            .copied()
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or(0.0)
    };
    open(b).cmp(&open(a)).then_with(|| {
        created(b)
            .partial_cmp(&created(a))
            .unwrap_or(Ordering::Equal)
    })
}

/// An open `[[` query at the caret (`WikiQuery`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WikiQuery {
    /// Start of the target text, after `[[`.
    pub from: usize,
    /// End of the target: the caret, or the next `]`, `#` or `|` on the line.
    pub to: usize,
    /// The target text typed so far (`from..caret`).
    pub query: String,
    /// What follows the target up to and including `]]`, kept on insertion
    /// (`#Heading|Alias]]`), or `"]]"` when the link isn't closed.
    pub suffix: String,
    /// The end of the replaced range: after `]]`, or `to`.
    pub end: usize,
}

/// `wikiQuery(text, cursor)`: completes only a wiki target, not its alias
/// or heading, and not after an escaped `\[[` or a `#[[` tag.
///
/// Quirk kept: when the link has no `]`, `#` or `|` after the caret, `to`
/// is the caret even if more target text follows.
pub fn wiki_query(text: &str, cursor: usize) -> Option<WikiQuery> {
    let line_from = line_start(text, cursor);
    let before = &text[line_from..cursor];
    // `/\[\[([^\[\]\n|#]*)$/`: the `[[` must be the line's last `[`, with no
    // `]`, `|` or `#` after it.
    let last = before.rfind(['[', ']', '\n', '|', '#'])?;
    if last == 0 || before.as_bytes()[last] != b'[' || before.as_bytes()[last - 1] != b'[' {
        return None;
    }
    let start = line_from + last - 1;
    let bytes = text.as_bytes();
    if start > 0 && bytes[start - 1] == b'#' {
        return None;
    }
    let slashes = bytes[..start]
        .iter()
        .rev()
        .take_while(|&&b| b == b'\\')
        .count();
    if slashes % 2 == 1 {
        return None;
    }
    let tail = &text[cursor..];
    let tail = &tail[..tail.find('\n').unwrap_or(tail.len())];
    let to = cursor + tail.find([']', '#', '|']).unwrap_or(0);
    let close = text[to..].find("]]").map(|i| to + i);
    let line_to = text[cursor..].find('\n').map(|i| cursor + i);
    let has_close = close.is_some_and(|close| line_to.is_none_or(|line_to| close < line_to));
    let (suffix, end) = match close {
        Some(close) if has_close => (text[to..close + 2].to_string(), close + 2),
        _ => ("]]".to_string(), to),
    };
    Some(WikiQuery {
        from: start + 2,
        to,
        query: before[last + 1..].to_string(),
        suffix,
        end,
    })
}

/// Whether the wiki picker may open at `cursor`: not in code
/// (`FencedCode`, `CodeBlock` or `InlineCode` around `resolveInner(cursor, -1)`).
/// The picker also requires a focused, editable editor and an empty selection.
pub fn wiki_context(tree: &Tree, cursor: usize) -> bool {
    let node = tree.resolve_inner(cursor as u32, -1);
    !std::iter::once(node).chain(node.ancestors()).any(|node| {
        matches!(
            node.kind(),
            NodeKind::FencedCode | NodeKind::CodeBlock | NodeKind::InlineCode
        )
    })
}

/// A catalog entry (`WikiFile`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WikiFile {
    /// Vault-relative path.
    pub path: String,
    /// File name without `.md` (other extensions stay).
    pub name: String,
    /// The lowercased path, which queries match.
    pub search: String,
    /// The link target to insert: the bare name when it is unique in the
    /// vault (case-insensitively) and doesn't look like a URL scheme,
    /// otherwise the rooted path (`/Course/Lesson`), with `%#|[]?`
    /// percent-encoded.
    pub target: String,
    /// The name prepared for the typo and close-letters tiers, once.
    loose: crate::search::Loose,
}

fn strip_md(name: &str) -> &str {
    if name.len() >= 3
        && name.is_char_boundary(name.len() - 3)
        && name[name.len() - 3..].eq_ignore_ascii_case(".md")
    {
        &name[..name.len() - 3]
    } else {
        name
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `/^[a-z][a-z\d+.-]*:/i`.
fn looks_like_scheme(name: &str) -> bool {
    let mut chars = name.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    for c in chars {
        if c == ':' {
            return true;
        }
        if !(c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')) {
            return false;
        }
    }
    false
}

/// `wikiFiles(paths)`: the catalog, sorted by name and then path.
pub fn wiki_files(paths: &[impl AsRef<str>]) -> Vec<WikiFile> {
    let mut names: HashMap<String, usize> = HashMap::new();
    for path in paths {
        *names
            .entry(strip_md(file_name(path.as_ref())).to_lowercase())
            .or_default() += 1;
    }
    let mut files: Vec<WikiFile> = paths
        .iter()
        .map(|path| {
            let path = path.as_ref();
            let name = strip_md(file_name(path));
            // A rooted target stops ancestor-name resolution from picking the wrong duplicate.
            let raw = if names.get(&name.to_lowercase()) == Some(&1) && !looks_like_scheme(name) {
                name.to_string()
            } else {
                format!("/{}", strip_md(path))
            };
            let mut target = String::with_capacity(raw.len());
            for c in raw.chars() {
                if matches!(c, '%' | '#' | '|' | '[' | ']' | '?') {
                    encode_uri_char(c, &mut target);
                } else {
                    target.push(c);
                }
            }
            WikiFile {
                path: path.to_string(),
                name: name.to_string(),
                search: path.to_lowercase(),
                target,
                loose: crate::search::Loose::new(name),
            }
        })
        .collect();
    files.sort_by(|a, b| {
        NAMES
            .compare(&a.name, &b.name)
            .then_with(|| NAMES.compare(&a.path, &b.path))
    });
    files
}

/// `matchWikiFiles(files, query, ranking)`: files whose path contains every
/// whitespace-separated term, exact names first, then name prefixes, then
/// open and newest (with a ranking), then by name and path. An empty query
/// without a ranking returns the catalog in order. After them, as the
/// palette's search finds pages (`search::page_score`): names with every
/// term a word give or take a typo, then names holding every term's
/// letters close together ([`rank_wiki_files`]).
pub fn match_wiki_files<'a>(
    files: &'a [WikiFile],
    query: &str,
    ranking: Option<&CompletionRanking>,
) -> Vec<&'a WikiFile> {
    rank_wiki_files(files, query, ranking).into_iter().map(|(file, _)| file).collect()
}

/// [`match_wiki_files`] with each file's tier (`files` as [`wiki_files`]
/// makes them, in name and path order): 0 the exact name, 1 a name
/// prefix, 2 the path contains every term, 3 every term a word of the name
/// give or take a typo, 4 every term's letters close together in the name.
pub fn rank_wiki_files<'a>(
    files: &'a [WikiFile],
    query: &str,
    ranking: Option<&CompletionRanking>,
) -> Vec<(&'a WikiFile, u8)> {
    use crate::search::{LooseTerm, subsequence, typo_match};
    let needle = js_trim(query).to_lowercase();
    let terms: Vec<&str> = needle
        .split(crate::text::is_js_space)
        .filter(|term| !term.is_empty())
        .collect();
    if terms.is_empty() && ranking.is_none() {
        return files.iter().map(|file| (file, 2)).collect();
    }
    let loose_terms: Vec<LooseTerm> = terms.iter().map(|t| LooseTerm::new(t)).collect();
    // Letters close together mean little in one or two letters.
    let fuzzy = terms.iter().all(|t| t.chars().count() >= 2);
    let rank = |file: &WikiFile| {
        if terms.iter().all(|term| file.search.contains(term)) {
            let name = file.name.to_lowercase();
            return Some(if name == needle {
                0
            } else if name.starts_with(&needle) {
                1
            } else {
                2
            });
        }
        let loose = &file.loose;
        if typo_match(loose, &loose_terms) {
            Some(3)
        } else if fuzzy && loose_terms.iter().all(|t| subsequence(&loose.lower, &t.lower)) {
            Some(4)
        } else {
            None
        }
    };
    let mut matching: Vec<(&WikiFile, u8)> = files
        .iter()
        .filter_map(|file| rank(file).map(|r| (file, r)))
        .collect();
    // `files` is a catalog from [`wiki_files`], in name and path order: a
    // stable sort keeps that order within a tier and context without
    // comparing names again (the collator made one letter's 40,000 matches
    // take 170 ms).
    matching.sort_by(|(a, ra), (b, rb)| ra.cmp(rb).then_with(|| compare_completion_context(Some(&a.path), Some(&b.path), ranking)));
    matching
}

/// Accepting a file (`accept`): replace `query.from..query.end` with
/// `insert` and put the caret at `caret`, as one `input.complete` change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WikiInsertion {
    pub from: usize,
    pub to: usize,
    pub insert: String,
    pub caret: usize,
}

/// The text a picked file inserts: its target plus the query's suffix.
pub fn wiki_insertion(file: &WikiFile, query: &WikiQuery) -> WikiInsertion {
    let insert = format!("{}{}", file.target, query.suffix);
    WikiInsertion {
        from: query.from,
        to: query.end,
        caret: query.from + insert.len(),
        insert,
    }
}

/// The picker's keys (`key` in wiki-completion.ts). Enter and Tab accept
/// only when there are matches; otherwise they reach the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerKey {
    Up,
    Down,
    PageUp,
    PageDown,
}

/// Rows a page key moves, and the most rows the list shows.
pub const PICKER_PAGE: usize = 7;

/// The selected row after a movement key, clamped to the matches.
pub fn picker_move(selected: usize, count: usize, key: PickerKey) -> usize {
    let delta: isize = match key {
        PickerKey::Down => 1,
        PickerKey::Up => -1,
        PickerKey::PageDown => PICKER_PAGE as isize,
        PickerKey::PageUp => -(PICKER_PAGE as isize),
    };
    let last = count.saturating_sub(1) as isize;
    (selected as isize + delta).clamp(0, last) as usize
}

/// The picker's status line. `count` is formatted with thousands
/// separators, as `toLocaleString()` does in English locales.
pub fn picker_status(count: usize, loading: bool, error: Option<&str>) -> String {
    if let Some(error) = error.filter(|error| !error.is_empty()) {
        return error.to_string();
    }
    if loading {
        return "Loading files…".to_string();
    }
    if count == 0 {
        return "No matching files".to_string();
    }
    let digits = count.to_string();
    let mut grouped = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(c);
    }
    let noun = if count == 1 { "file" } else { "files" };
    format!("{grouped} {noun} · ↑↓ choose · Enter or Tab insert · Esc close")
}

/// The picker's identity for Escape (`signature`): once dismissed, it stays
/// closed until the query's start or text changes.
pub fn picker_signature(query: &WikiQuery) -> String {
    format!("{}:{}", query.from, query.query)
}
