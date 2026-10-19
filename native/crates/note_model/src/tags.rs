//! Tags and page names.
//!
//! - `tagQuery`, `tagContext`, `inlineTags`, `matchTags`: `src/notes/tags.ts`.
//! - `pageName` (`cleanTag`) and `tagText`: `src/notes/page-names.ts`.
//! - The candidate filter and inserted text: `src/editor/tag-completion.ts`.
//!
//! Not ported: `extractTags`, which also reads `tags:` from the YAML
//! frontmatter (this crate doesn't parse YAML; see [`crate::frontmatter`]).

use std::sync::LazyLock;

use markdown::{NodeKind, Tree};
use regex::Regex;

use crate::collate::LOCALE;
use crate::completion::{CompletionRanking, compare_completion_context};
use crate::frontmatter::{Frontmatter, inspect_frontmatter};
use crate::text::{
    is_js_line_terminator, is_js_space, js_trim, line_start, prev_char_start, utf16_len,
};

/// `[\p{L}\p{M}\p{N}\p{S}‍_/-]*` at the start of a string.
static TAG_CHARS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[\p{L}\p{M}\p{N}\p{S}\x{200D}_/\-]*").expect("valid tag pattern")
});

/// The length of the leading run of tag characters.
fn tag_chars_len(text: &str) -> usize {
    TAG_CHARS.find(text).map_or(0, |m| m.end())
}

fn is_tag_text(text: &str) -> bool {
    tag_chars_len(text) == text.len()
}

/// A tag option in the completion popup (`TagOption`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagOption {
    pub name: String,
    /// Uses across the vault.
    pub count: usize,
    pub persisted: bool,
    /// The page the tag names, for page tags.
    pub path: Option<String>,
    /// The name exclusion compares, when it isn't `name`.
    pub target: Option<String>,
    pub aliases: Vec<String>,
}

/// `pageName(value)` (`cleanTag`): the reference text of a page or tag, or
/// `None` when malformed. Strips surrounding whitespace, one leading `#`
/// and `[[…]]`; rejects `[]#|\`, control characters, more than 240 UTF-16
/// units, and empty, `.` or `..` path segments.
///
/// Quirk kept: whitespace after the stripped `#` stays (`"# a"` is `" a"`).
pub fn page_name(value: &str) -> Option<String> {
    let name = js_trim(value);
    let mut name = name.strip_prefix('#').unwrap_or(name);
    if let Some(inner) = name
        .strip_prefix("[[")
        .and_then(|rest| rest.strip_suffix("]]"))
    {
        name = js_trim(inner);
    }
    if name.is_empty()
        || utf16_len(name) > 240
        || name.chars().any(|c| {
            matches!(
                c,
                '[' | ']' | '#' | '|' | '\\' | '\u{00}'..='\u{1F}' | '\u{7F}'
            )
        })
        || name
            .strip_prefix('/')
            .unwrap_or(name)
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return None;
    }
    Some(name.to_string())
}

/// `cleanTag`, the same function as [`page_name`].
pub fn clean_tag(value: &str) -> Option<String> {
    page_name(value)
}

/// `tagText(name)`: `#name`, or `#[[name]]` when the name has characters a
/// bare tag can't.
pub fn tag_text(name: &str) -> String {
    if !name.is_empty() && is_tag_text(name) {
        format!("#{name}")
    } else {
        format!("#[[{name}]]")
    }
}

/// An open `#` query at the caret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagQuery {
    /// Start of the replaced text: after `#`, or at `[[` in `#[[…`.
    pub from: usize,
    /// End of the replaced text: the rest of the tag after the caret, or
    /// past `]]` on the same line.
    pub to: usize,
    pub query: String,
}

/// Whether `c` may precede a tag's `#` (`[\s(\[{>]`).
fn opens_tag(c: char) -> bool {
    is_js_space(c) || matches!(c, '(' | '[' | '{' | '>')
}

/// `tagQuery(text, at)`: the tag being typed, if the caret ends one. A `#`
/// must start the line or follow whitespace or `([{>`, so headings,
/// `word#tag`, escapes and URL fragments don't open completion.
pub fn tag_query(text: &str, at: usize) -> Option<TagQuery> {
    let line_from = line_start(text, at);
    let before = &text[line_from..at];
    let preceded =
        |hash: usize| hash == 0 || before[..hash].chars().next_back().is_some_and(opens_tag);
    // `/(?:^|[\s(\[{>])#\[\[([^\]\n]*)$/`: the leftmost valid `#[[`.
    for (hash, _) in before.match_indices("#[[") {
        let query = &before[hash + 3..];
        if preceded(hash) && !query.contains(']') {
            let from = at - query.len() - 2;
            let to = match text[at..].find("]]") {
                Some(end) if !text[at..at + end].contains('\n') => at + end + 2,
                _ => at,
            };
            return Some(TagQuery {
                from,
                to,
                query: query.to_string(),
            });
        }
    }
    // `(?:^|[\s(\[{>])#(chars*)$`: only the last `#` can match, since `#`
    // isn't a tag character.
    let hash = before.rfind('#')?;
    let query = &before[hash + 1..];
    if !preceded(hash) || !is_tag_text(query) {
        return None;
    }
    let rest = tag_chars_len(&text[at..]);
    Some(TagQuery {
        from: at - query.len(),
        to: at + rest,
        query: query.to_string(),
    })
}

/// Nodes in which `#` never starts a tag.
fn blocked(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::InlineCode
            | NodeKind::FencedCode
            | NodeKind::CodeBlock
            | NodeKind::Link
            | NodeKind::Image
            | NodeKind::Autolink
            | NodeKind::URL
            | NodeKind::HTMLBlock
            | NodeKind::HTMLTag
    )
}

/// `(?<!#)\[\[[^\]]*$`: an unclosed `[[` (not `#[[`) before the caret.
fn open_wiki_link(line: &str, allow_hash: bool) -> bool {
    line.match_indices("[[").any(|(i, _)| {
        (allow_hash || i == 0 || line.as_bytes()[i - 1] != b'#') && !line[i + 2..].contains(']')
    })
}

/// `tagContext(text, at, tree)`: whether tag completion may open at `at`:
/// not in frontmatter (or anywhere when it is invalid), not in code, links,
/// URLs or HTML, and not inside an unclosed `[[…` or `](…`.
pub fn tag_context(text: &str, at: usize, tree: &Tree) -> bool {
    match inspect_frontmatter(text) {
        Frontmatter::Valid { body_start, .. } if at < body_start => return false,
        Frontmatter::Invalid { .. } => return false,
        _ => {}
    }
    let node = tree.resolve_inner(at as u32, -1);
    if std::iter::once(node)
        .chain(node.ancestors())
        .any(|node| blocked(node.kind()))
    {
        return false;
    }
    let line = &text[line_start(text, at)..at];
    let open_link = line
        .match_indices("](")
        .any(|(i, _)| !line[i + 2..].contains(')'));
    !open_wiki_link(line, false) && !open_link
}

/// A tag in the note's prose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineTag {
    /// The cleaned name (no `#`, no brackets).
    pub name: String,
    /// The `#`.
    pub from: usize,
    pub to: usize,
}

/// Characters that may precede an inline tag's `#` (`[\s(\[{>*_~]`).
fn opens_inline_tag(c: char) -> bool {
    is_js_space(c) || matches!(c, '(' | '[' | '{' | '>' | '*' | '_' | '~')
}

/// The next match of `/(?:^|[\s(\[{>*_~])#(\[\[[^\]\n]+\]\]|chars+)/gmu`
/// at or after `pos`: `(hash, end)`.
fn next_inline_tag(text: &str, mut pos: usize) -> Option<(usize, usize)> {
    while pos < text.len() {
        let c = text[pos..].chars().next()?;
        let line_begins = pos == 0
            || text[..pos]
                .chars()
                .next_back()
                .is_some_and(is_js_line_terminator);
        let hash = if c == '#' && line_begins {
            Some(pos)
        } else if opens_inline_tag(c) && text[pos + c.len_utf8()..].starts_with('#') {
            Some(pos + c.len_utf8())
        } else {
            None
        };
        if let Some(hash) = hash {
            let body = &text[hash + 1..];
            if let Some(inner) = body.strip_prefix("[[") {
                let len = inner.len() - inner.trim_start_matches(|c| c != ']' && c != '\n').len();
                if len > 0 && inner[len..].starts_with("]]") {
                    return Some((hash, hash + 1 + 2 + len + 2));
                }
            }
            let len = tag_chars_len(body);
            if len > 0 {
                return Some((hash, hash + 1 + len));
            }
        }
        pos += c.len_utf8();
    }
    None
}

/// `inlineTags(content, tree)`: tags in prose, with source ranges shared by
/// rendering and the vault catalog. Skips frontmatter (all tags when it is
/// invalid), code, links, URLs, HTML, link references and unclosed `[[`.
/// A tag ending in emphasis markers (`*#tag*`) stops before them.
pub fn inline_tags(text: &str, tree: &Tree) -> Vec<InlineTag> {
    if !text.contains('#') {
        return Vec::new();
    }
    let offset = match inspect_frontmatter(text) {
        Frontmatter::Invalid { .. } => return Vec::new(),
        Frontmatter::Valid { body_start, .. } => body_start,
        Frontmatter::None => 0,
    };
    let mut result = Vec::new();
    let mut pos = 0;
    while let Some((from, end)) = next_inline_tag(text, pos) {
        pos = end;
        if from < offset {
            continue;
        }
        let mut to = end;
        let last = tree.resolve_inner(prev_char_start(text, end) as u32, 1);
        if last.is(NodeKind::EmphasisMark) && last.from() as usize > from {
            to = last.from() as usize;
        }
        let node = tree.resolve_inner(from as u32 + 1, 1);
        let excluded = std::iter::once(node)
            .chain(node.ancestors())
            .any(|node| blocked(node.kind()) || node.is(NodeKind::LinkReference));
        let line = &text[line_start(text, from)..from];
        if excluded || open_wiki_link(line, true) {
            continue;
        }
        if let Some(name) = clean_tag(&text[from + 1..to]) {
            result.push(InlineTag { name, from, to });
        }
    }
    result
}

/// `matchTags(tags, query, exclude, ranking)`: tags whose name, path or
/// aliases contain the query (case-insensitive, leading `#` ignored),
/// minus those already on the note (`exclude`, compared by `target` or
/// name), ranked exact name, name prefix, open/newest, use count, then by
/// name and path (`localeCompare`).
pub fn match_tags<'a>(
    tags: &'a [TagOption],
    query: &str,
    exclude: &[&str],
    ranking: Option<&CompletionRanking>,
) -> Vec<&'a TagOption> {
    let needle = query.strip_prefix('#').unwrap_or(query).to_lowercase();
    let used: Vec<String> = exclude
        .iter()
        .map(|value| value.strip_prefix('#').unwrap_or(value).to_lowercase())
        .collect();
    let mut result: Vec<&TagOption> = tags
        .iter()
        .filter(|tag| {
            let key = tag.target.as_deref().unwrap_or(&tag.name).to_lowercase();
            let haystack = format!(
                "{} {} {}",
                tag.name,
                tag.path.as_deref().unwrap_or(""),
                tag.aliases.join(" ")
            )
            .to_lowercase();
            !used.contains(&key) && haystack.contains(&needle)
        })
        .collect();
    result.sort_by(|a, b| {
        let (an, bn) = (a.name.to_lowercase(), b.name.to_lowercase());
        (bn == needle)
            .cmp(&(an == needle))
            .then_with(|| bn.starts_with(&needle).cmp(&an.starts_with(&needle)))
            .then_with(|| compare_completion_context(a.path.as_deref(), b.path.as_deref(), ranking))
            .then_with(|| b.count.cmp(&a.count))
            .then_with(|| LOCALE.compare(&a.name, &b.name))
            .then_with(|| {
                LOCALE.compare(
                    a.path.as_deref().unwrap_or(""),
                    b.path.as_deref().unwrap_or(""),
                )
            })
    });
    result
}

/// The popup's candidates while a tag is typed (`TagSuggestions.update`'s
/// input): the unfinished token isn't offered as its own best match unless
/// it is a page or used elsewhere.
pub fn tag_candidates<'a>(tags: &'a [TagOption], query: &str) -> Vec<&'a TagOption> {
    let query = query.to_lowercase();
    tags.iter()
        .filter(|tag| tag.path.is_some() || tag.count > 1 || tag.name.to_lowercase() != query)
        .collect()
}

/// Accepting a tag: replace `query.from..query.to` with `insert` (the tag
/// text without its `#`) and put the caret at `caret`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagInsertion {
    pub from: usize,
    pub to: usize,
    pub insert: String,
    pub caret: usize,
}

pub fn tag_insertion(query: &TagQuery, name: &str) -> TagInsertion {
    let insert = tag_text(name)[1..].to_string();
    TagInsertion {
        from: query.from,
        to: query.to,
        caret: query.from + insert.len(),
        insert,
    }
}
