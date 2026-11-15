//! Book notes: `src/epub/book-note.ts`.
//!
//! A book note is ordinary Markdown: chapter headings, one list item per
//! highlight (the quote, ending with its source link in parentheses), and
//! nested bullets for the reader's comment. The bookmarks note has the same
//! shape, one item per bookmarked page. Every edit is a small line splice so
//! the user's own writing is left alone.
//!
//! `compare` orders CFIs (callers pass [`crate::cfi::compare_str`]). The
//! TypeScript's `safeCompare` treats a throwing comparison as equal; the
//! Rust CFI parser never fails, so malformed CFIs compare by what parses.

use crate::highlights::{
    HighlightColor, HighlightLocation, book_link, bookmark_link, highlight_fragment, highlight_link, parse_bookmark_fragment,
    parse_highlight_fragment,
};
use crate::js;
use std::cmp::Ordering;

/// `BookHighlight`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BookHighlight {
    pub cfi: String,
    pub color: HighlightColor,
    pub text: String,
    pub chapter: String,
}

/// `BookBookmark`: where a page starts, its opening words and its chapter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BookBookmark {
    pub cfi: String,
    pub text: String,
    pub chapter: String,
}

/// `NoteEntry`: an item's lines `start..end`, its link's line, its
/// heading's line (`None` before any heading; -1 in the TypeScript) and
/// comment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteEntry {
    pub cfi: String,
    pub color: HighlightColor,
    pub start: usize,
    pub end: usize,
    pub link: usize,
    pub section: Option<usize>,
    pub comment: String,
}

/// `CompareCfi`.
pub type Compare<'a> = &'a dyn Fn(&str, &str) -> Ordering;

/// `fallbackChapter`.
pub const FALLBACK_CHAPTER: &str = "Highlights";

/// Which links make an entry: highlight (`cfi=`) or bookmark (`bookmark=`) links.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Highlight,
    Bookmark,
}

impl Kind {
    fn parse(self, fragment: &str) -> Option<HighlightLocation> {
        match self {
            Kind::Highlight => parse_highlight_fragment(fragment),
            // A bookmark has no colour: `highlightColor(undefined)`.
            Kind::Bookmark => parse_bookmark_fragment(fragment).map(|cfi| HighlightLocation { cfi, color: HighlightColor::default() }),
        }
    }
}

/// `/^[-*+] /`
fn is_bullet(line: &str) -> bool {
    line.len() >= 2 && matches!(line.as_bytes()[0], b'-' | b'*' | b'+') && line.as_bytes()[1] == b' '
}

/// `/^( {2,4})[-*+] (.*)$/`: the item text.
fn child_bullet(line: &str) -> Option<&str> {
    let spaces = line.bytes().take_while(|b| *b == b' ').count();
    let rest = &line[spaces..];
    ((2..=4).contains(&spaces) && is_bullet(rest) && !line.contains(js::is_line_terminator)).then(|| &rest[2..])
}

/// `/^## +(.*?)(?: +#+)? *$/`: a level-2 heading's text.
fn heading(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("##")?;
    if !rest.starts_with(' ') || line.contains(js::is_line_terminator) {
        return None;
    }
    let text = rest.trim_start_matches(' ');
    // The lazy group: the shortest text whose remainder is spaces, or
    // spaces, hashes and spaces.
    let tail = |s: &str| {
        if s.bytes().all(|b| b == b' ') {
            return true;
        }
        let after_spaces = s.trim_start_matches(' ');
        let after_hashes = after_spaces.trim_start_matches('#');
        after_spaces.len() < s.len() && after_hashes.len() < after_spaces.len() && after_hashes.bytes().all(|b| b == b' ')
    };
    let end = text.char_indices().map(|(i, _)| i).chain(std::iter::once(text.len())).find(|&i| tail(&text[i..])).unwrap_or(text.len());
    Some(&text[..end])
}

/// `/^#{1,2} /`
fn is_section_end(line: &str) -> bool {
    line.starts_with("# ") || line.starts_with("## ")
}

/// A match of `/\[\[([^\]|#]*)#([^\]|]*)(?:\|([^\]]*))?\]\]/g`.
struct WikiLink<'a> {
    range: std::ops::Range<usize>,
    target: &'a str,
    fragment: &'a str,
    label: Option<&'a str>,
}

fn wiki_link_at(line: &str, start: usize) -> Option<WikiLink<'_>> {
    let rest = line[start..].strip_prefix("[[")?;
    let base = start + 2;
    let target_end = rest.find([']', '|', '#'])?;
    if rest.as_bytes()[target_end] != b'#' {
        return None;
    }
    let after = &rest[target_end + 1..];
    let fragment_end = after.find([']', '|']).unwrap_or(after.len());
    let fragment = &after[..fragment_end];
    let tail = &after[fragment_end..];
    let fragment_at = base + target_end + 1;
    let (label, close) = if let Some(label_text) = tail.strip_prefix('|') {
        let label_end = label_text.find(']')?;
        (Some(&label_text[..label_end]), fragment_at + fragment_end + 1 + label_end)
    } else {
        (None, fragment_at + fragment_end)
    };
    line[close..].starts_with("]]").then(|| WikiLink { range: start..close + 2, target: &rest[..target_end], fragment, label })
}

fn wiki_links(line: &str) -> Vec<WikiLink<'_>> {
    let mut links = Vec::new();
    let mut at = 0;
    while at < line.len() {
        match line[at..].find("[[") {
            Some(offset) => {
                let start = at + offset;
                match wiki_link_at(line, start) {
                    Some(link) => {
                        at = link.range.end;
                        links.push(link);
                    }
                    None => at = start + 1,
                }
            }
            None => break,
        }
    }
    links
}

/// `normal`: trimmed, collapsed, lowercase.
fn normal(text: &str) -> String {
    js::collapse_spaces(js::trim(text)).to_lowercase()
}

/// `lines(markdown)`: `\r\n` and `\r` as `\n`, without a final empty line.
fn lines(markdown: &str) -> Vec<String> {
    let normalized = markdown.replace("\r\n", "\n").replace('\r', "\n");
    let mut list: Vec<String> = normalized.split('\n').map(str::to_owned).collect();
    if list.last().is_some_and(String::is_empty) {
        list.pop();
    }
    list
}

/// `join(list)`: without trailing blank lines, ending in a newline.
fn join(mut list: Vec<String>) -> String {
    while list.last().is_some_and(|line| js::trim(line).is_empty()) {
        list.pop();
    }
    format!("{}\n", list.join("\n"))
}

fn blank(line: &str) -> bool {
    js::trim(line).is_empty()
}

/// `bodyStart(list)`: the line after the frontmatter.
fn body_start(list: &[String]) -> usize {
    if list.first().map(String::as_str) != Some("---") {
        return 0;
    }
    list.iter().enumerate().skip(1).find(|(_, line)| *line == "---" || *line == "...").map_or(0, |(index, _)| index + 1)
}

/// `sameBook(target, book)`.
fn same_book(target: &str, book: &str) -> bool {
    let decoded = js::decode_uri_component(target).unwrap_or_else(|| target.to_owned());
    let value = decoded.trim_start_matches('/');
    let lower = book.to_ascii_lowercase();
    let without = if lower.ends_with(".epub") { &book[..book.len() - 5] } else { book };
    value == book || book.ends_with(&format!("/{value}")) || value == without || book.ends_with(&format!("/{value}.epub"))
}

struct Found {
    cfi: String,
    color: HighlightColor,
    link: usize,
}

/// `linkIn(list, from, to, book, parse)`: the first link to this book.
fn link_in(list: &[String], from: usize, to: usize, book: &str, kind: Kind) -> Option<Found> {
    for index in from..to {
        for link in wiki_links(&list[index]) {
            if !same_book(link.target, book) {
                continue;
            }
            if let Some(location) = kind.parse(link.fragment) {
                return Some(Found { cfi: location.cfi, color: location.color, link: index });
            }
        }
    }
    None
}

/// `commentOf(list, from, to)`: nested bullets, continuation lines joined.
fn comment_of(list: &[String], from: usize, to: usize) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut current: Option<String> = None;
    for line in &list[from..to] {
        if let Some(child) = child_bullet(line) {
            parts.extend(current.take());
            current = Some(js::trim(child).to_owned());
        } else if let Some(text) = current.as_mut()
            && !blank(line)
        {
            text.push(' ');
            text.push_str(js::trim(line));
        }
    }
    parts.extend(current);
    parts.join("\n")
}

struct Heading {
    line: usize,
    text: String,
}

/// `/^(`{3,}|~{3,})/`: a fence marker.
fn fence_marker(line: &str) -> Option<&str> {
    let first = *line.as_bytes().first()?;
    if first != b'`' && first != b'~' {
        return None;
    }
    let run = line.bytes().take_while(|b| *b == first).count();
    (run >= 3).then(|| &line[..run])
}

/// `structure(list, book, parse)`: headings and entries, outside code fences.
fn structure(list: &[String], book: &str, kind: Kind) -> (Vec<Heading>, Vec<NoteEntry>) {
    let mut headings = Vec::new();
    let mut entries = Vec::new();
    let mut section = None;
    let mut fence = String::new();
    let mut index = body_start(list);
    while index < list.len() {
        let line = &list[index];
        if let Some(marker) = fence_marker(line)
            && (fence.is_empty() || marker.starts_with(fence.as_str()))
        {
            fence = if fence.is_empty() { marker.to_owned() } else { String::new() };
            index += 1;
            continue;
        }
        if !fence.is_empty() {
            index += 1;
            continue;
        }
        if let Some(title) = heading(line) {
            headings.push(Heading { line: index, text: title.to_owned() });
            section = Some(index);
            index += 1;
            continue;
        }
        if !is_bullet(line) {
            index += 1;
            continue;
        }
        let mut last = index;
        for next in index + 1..list.len() {
            if blank(&list[next]) {
                continue;
            }
            if list[next].starts_with(js::is_space) {
                last = next;
                continue;
            }
            break;
        }
        let end = last + 1;
        if let Some(found) = link_in(list, index, end, book, kind) {
            entries.push(NoteEntry {
                cfi: found.cfi,
                color: found.color,
                start: index,
                end,
                link: found.link,
                section,
                comment: comment_of(list, index + 1, end),
            });
        }
        index = end;
    }
    (headings, entries)
}

/// `noteEntries(markdown, book)`: every highlight of this book in the note,
/// in document order.
pub fn note_entries(markdown: &str, book: &str) -> Vec<NoteEntry> {
    structure(&lines(markdown), book, Kind::Highlight).1
}

/// `bookmarkEntries(markdown, book)`: every bookmark of this book.
pub fn bookmark_entries(markdown: &str, book: &str) -> Vec<NoteEntry> {
    structure(&lines(markdown), book, Kind::Bookmark).1
}

/// `findEntry(markdown, book, cfi)`.
pub fn find_entry(markdown: &str, book: &str, cfi: &str) -> Option<NoteEntry> {
    note_entries(markdown, book).into_iter().find(|entry| entry.cfi == cfi)
}

/// `escapeText`: Markdown punctuation escaped so a quote reads literally.
fn escape_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '|') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    let escaped = escaped.replace("==", "=\\=");
    // `/^(#{1,6}\s|>|[-+]\s)/`
    let hashes = escaped.bytes().take_while(|b| *b == b'#').count();
    let after_hashes = escaped[hashes..].chars().next();
    let starts_block = ((1..=6).contains(&hashes) && after_hashes.is_some_and(js::is_space))
        || escaped.starts_with('>')
        || (escaped.starts_with(['-', '+']) && escaped[1..].chars().next().is_some_and(js::is_space));
    let escaped = if starts_block { format!("\\{escaped}") } else { escaped };
    // `/^(\d+)([.)]\s)/`
    let digits = escaped.bytes().take_while(u8::is_ascii_digit).count();
    let mut rest = escaped[digits..].chars();
    if digits > 0 && matches!(rest.next(), Some('.' | ')')) && rest.next().is_some_and(js::is_space) {
        return format!("{}\\{}", &escaped[..digits], &escaped[digits..]);
    }
    escaped
}

/// `commentLines`.
fn comment_lines(comment: &str) -> Vec<String> {
    comment.split('\n').map(js::trim).filter(|line| !line.is_empty()).map(|line| format!("  - {line}")).collect()
}

/// `.split(/\s*\n\s*/)`: split at whitespace runs that contain a newline.
fn paragraphs(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut run = String::new();
    for c in text.chars() {
        if js::is_space(c) {
            run.push(c);
            continue;
        }
        if run.contains('\n') {
            parts.push(std::mem::take(&mut current));
        } else {
            current.push_str(&run);
        }
        run.clear();
        current.push(c);
    }
    if run.contains('\n') {
        parts.push(std::mem::take(&mut current));
    } else {
        current.push_str(&run);
    }
    parts.push(current);
    parts
}

/// `entryLines(book, highlight, comment)`.
fn entry_lines(book: &str, highlight: &BookHighlight, comment: &str) -> Vec<String> {
    let link = highlight_link(book, &HighlightLocation { cfi: highlight.cfi.clone(), color: highlight.color }, &highlight.chapter);
    let paragraphs: Vec<String> = paragraphs(&highlight.text)
        .iter()
        .map(|part| escape_text(js::trim(&js::collapse_spaces(part))))
        .filter(|part| !part.is_empty())
        .collect();
    let Some((first, rest)) = paragraphs.split_first() else {
        let mut block = vec![format!("- {link}")];
        block.extend(comment_lines(comment));
        return block;
    };
    let mut quote = vec![format!("- {first}")];
    quote.extend(rest.iter().map(|part| format!("  {part}")));
    if let Some(last) = quote.last_mut() {
        last.push_str(&format!(" ({link})"));
    }
    quote.extend(comment_lines(comment));
    quote
}

/// `/^\s+\[\[[^\]]+\]\]\s*$/`: a link alone on an indented line.
fn is_own_line_link(line: &str) -> bool {
    if !line.starts_with(js::is_space) {
        return false;
    }
    let Some(inner) = js::trim_start(line).strip_prefix("[[") else { return false };
    let Some(close) = inner.find(']') else { return false };
    close > 0 && inner[close..].starts_with("]]") && js::trim(&inner[close + 2..]).is_empty()
}

/// `inlineLinks(list, book)`: links of notes written before 0.2.201, on
/// their own line under the quote, moved to the quote's end.
fn inline_links(mut list: Vec<String>, book: &str) -> Vec<String> {
    let (_, entries) = structure(&list, book, Kind::Highlight);
    for entry in entries.iter().rev() {
        if entry.link <= entry.start {
            continue;
        }
        let quote = entry.link - 1;
        if !is_own_line_link(&list[entry.link]) || child_bullet(&list[quote]).is_some() || blank(&list[quote]) {
            continue;
        }
        let link = js::trim(&list[entry.link]).to_owned();
        list[quote] = format!("{} ({link})", js::trim_end(&list[quote]));
        list.remove(entry.link);
    }
    list
}

/// `bookmarkLines(book, bookmark)`: the page's opening words, then its link.
fn bookmark_lines(book: &str, bookmark: &BookBookmark) -> Vec<String> {
    let link = bookmark_link(book, &bookmark.cfi, &bookmark.chapter);
    let collapsed = js::collapse_spaces(&bookmark.text);
    let words: Vec<&str> = js::trim(&collapsed).split(' ').filter(|word| !word.is_empty()).collect();
    let opening = if words.len() > 12 { format!("{}…", words[..12].join(" ")) } else { words.join(" ") };
    vec![if opening.is_empty() { format!("- {link}") } else { format!("- {} ({link})", escape_text(&opening)) }]
}

/// `insert(list, at, block, spaced)`: a blank line only where a heading needs one.
fn insert(list: &[String], at: usize, block: Vec<String>, spaced: bool) -> Vec<String> {
    let mut lines = block;
    if spaced && at > 0 && !blank(&list[at - 1]) && lines.first().is_none_or(|line| !line.is_empty()) {
        lines.insert(0, String::new());
    }
    if spaced && at < list.len() && !blank(&list[at]) {
        lines.push(String::new());
    }
    let mut out = list[..at].to_vec();
    out.extend(lines);
    out.extend_from_slice(&list[at..]);
    out
}

fn frontmatter(key: &str, book: &str, author: &str) -> String {
    let mut lines = vec!["---".to_owned(), format!("{key}: {}", js::json_string(&book_link(book)))];
    if !author.is_empty() {
        lines.push(format!("author: {}", js::json_string(author)));
    }
    lines.push("---".into());
    lines.push(String::new());
    lines.join("\n")
}

/// `bookNoteTemplate(book, author)`.
pub fn book_note_template(book: &str, author: &str) -> String {
    frontmatter("book", book, author)
}

/// `bookmarkNoteTemplate(book, author)`: `bookmarks:` names the book, so the
/// note is never taken for the highlights note.
pub fn bookmark_note_template(book: &str, author: &str) -> String {
    frontmatter("bookmarks", book, author)
}

/// `.replace(/\s*:\s*/g, ' - ')`.
fn colons_as_dashes(title: &str) -> String {
    let chars: Vec<char> = title.chars().collect();
    let mut out = String::with_capacity(title.len());
    let mut i = 0;
    let skip_spaces = |mut j: usize| {
        while j < chars.len() && js::is_space(chars[j]) {
            j += 1;
        }
        j
    };
    while i < chars.len() {
        let run_end = skip_spaces(i);
        if chars.get(run_end) == Some(&':') {
            out.push_str(" - ");
            i = skip_spaces(run_end + 1);
        } else if run_end > i {
            out.extend(&chars[i..run_end]);
            i = run_end;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// `bookNoteTitle(title)`: a usable note filename for a book title.
pub fn book_note_title(title: &str) -> String {
    let replaced: String = colons_as_dashes(title)
        .chars()
        .map(|c| if matches!(c, '<' | '>' | '"' | '/' | '\\' | '|' | '?' | '*' | '\u{0}'..='\u{1f}') { ' ' } else { c })
        .collect();
    let collapsed = js::collapse_spaces(&replaced);
    let cleaned = js::trim(collapsed.trim_matches(|c: char| c == '.' || js::is_space(c)));
    // `.slice(0, 180)`, in UTF-16 units.
    let mut units = 0;
    let cut: String = cleaned
        .chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= 180
        })
        .collect();
    let cut = js::trim(&cut);
    if cut.is_empty() { "Untitled book".into() } else { cut.to_owned() }
}

/// `bookmarkNoteTitle(title)`.
pub fn bookmark_note_title(title: &str) -> String {
    format!("{} - Bookmarks", book_note_title(title))
}

/// `addHighlight`: in book order under its chapter heading; an existing
/// highlight at the same CFI changes colour instead of duplicating.
pub fn add_highlight(markdown: &str, book: &str, highlight: &BookHighlight, compare: Compare, comment: &str) -> String {
    let list = inline_links(lines(markdown), book);
    if structure(&list, book, Kind::Highlight).1.iter().any(|entry| entry.cfi == highlight.cfi) {
        return set_highlight_color(markdown, book, &highlight.cfi, highlight.color);
    }
    let chapter = chapter_or_fallback(&highlight.chapter);
    let block = entry_lines(book, &BookHighlight { chapter: chapter.clone(), ..highlight.clone() }, comment);
    insert_entry(&list, book, &chapter, &highlight.cfi, block, compare, Kind::Highlight)
}

/// `addBookmark`: in book order under its chapter heading; an existing one is kept.
pub fn add_bookmark(markdown: &str, book: &str, bookmark: &BookBookmark, compare: Compare) -> String {
    let list = lines(markdown);
    if structure(&list, book, Kind::Bookmark).1.iter().any(|entry| entry.cfi == bookmark.cfi) {
        return markdown.to_owned();
    }
    let chapter = chapter_or_fallback(&bookmark.chapter);
    let block = bookmark_lines(book, &BookBookmark { chapter: chapter.clone(), ..bookmark.clone() });
    insert_entry(&list, book, &chapter, &bookmark.cfi, block, compare, Kind::Bookmark)
}

fn chapter_or_fallback(chapter: &str) -> String {
    let chapter = js::trim(chapter);
    if chapter.is_empty() { FALLBACK_CHAPTER.into() } else { chapter.to_owned() }
}

/// `insertEntry`.
fn insert_entry(list: &[String], book: &str, chapter: &str, cfi: &str, block: Vec<String>, compare: Compare, kind: Kind) -> String {
    let (headings, entries) = structure(list, book, kind);
    let after = |entry: &NoteEntry| compare(&entry.cfi, cfi) == Ordering::Greater;
    if let Some(section) = headings.iter().find(|item| normal(&item.text) == normal(chapter)) {
        let inside: Vec<&NoteEntry> = entries.iter().filter(|entry| entry.section == Some(section.line)).collect();
        if let Some(later) = inside.iter().find(|entry| after(entry)) {
            return join(insert(list, later.start, block, false));
        }
        if let Some(last) = inside.last() {
            return join(insert(list, last.end, block, false));
        }
        let mut spaced = vec![String::new()];
        spaced.extend(block);
        return join(insert(list, section.line + 1, spaced, true));
    }
    let mut at = list.len();
    if let Some(later) = entries.iter().find(|entry| after(entry)) {
        let first_of_section = entries.iter().find(|entry| entry.section == later.section).is_some_and(|first| std::ptr::eq(first, later));
        at = match later.section {
            Some(section) if first_of_section => section,
            _ => later.start,
        };
    }
    let mut lines = vec![format!("## {chapter}"), String::new()];
    lines.extend(block);
    join(insert(list, at, lines, true))
}

/// `setHighlightColor`: only the matching link changes.
pub fn set_highlight_color(markdown: &str, book: &str, cfi: &str, color: HighlightColor) -> String {
    let mut list = inline_links(lines(markdown), book);
    let Some(entry) = structure(&list, book, Kind::Highlight).1.into_iter().find(|item| item.cfi == cfi) else {
        return markdown.to_owned();
    };
    let line = list[entry.link].clone();
    let mut out = String::with_capacity(line.len());
    let mut at = 0;
    for link in wiki_links(&line) {
        out.push_str(&line[at..link.range.start]);
        let location = if same_book(link.target, book) { parse_highlight_fragment(link.fragment) } else { None };
        if location.is_some_and(|location| location.cfi == cfi) {
            let fragment = highlight_fragment(&HighlightLocation { cfi: cfi.to_owned(), color });
            let label = link.label.map(|label| format!("|{label}")).unwrap_or_default();
            out.push_str(&format!("[[{}#{fragment}{label}]]", link.target));
        } else {
            out.push_str(&line[link.range.clone()]);
        }
        at = link.range.end;
    }
    out.push_str(&line[at..]);
    list[entry.link] = out;
    join(list)
}

/// `setHighlightComment`: replaces the nested comment bullets; an empty
/// comment removes them.
pub fn set_highlight_comment(markdown: &str, book: &str, cfi: &str, comment: &str) -> String {
    let list = inline_links(lines(markdown), book);
    let Some(entry) = structure(&list, book, Kind::Highlight).1.into_iter().find(|item| item.cfi == cfi) else {
        return markdown.to_owned();
    };
    let mut children = entry.start + 1;
    while children < entry.end && child_bullet(&list[children]).is_none() {
        children += 1;
    }
    let mut keep = children;
    while keep > entry.start + 1 && blank(&list[keep - 1]) {
        keep -= 1;
    }
    let mut out = list[..keep].to_vec();
    out.extend(comment_lines(comment));
    out.extend_from_slice(&list[entry.end..]);
    join(out)
}

/// `removeHighlight`: the item, and its chapter heading once empty.
pub fn remove_highlight(markdown: &str, book: &str, cfi: &str) -> String {
    remove_entry(markdown, book, cfi, Kind::Highlight)
}

/// `removeBookmark`.
pub fn remove_bookmark(markdown: &str, book: &str, cfi: &str) -> String {
    remove_entry(markdown, book, cfi, Kind::Bookmark)
}

fn remove_entry(markdown: &str, book: &str, cfi: &str, kind: Kind) -> String {
    let mut list = lines(markdown);
    let Some(entry) = structure(&list, book, kind).1.into_iter().find(|item| item.cfi == cfi) else { return markdown.to_owned() };
    list.drain(entry.start..entry.end);
    let mut at = entry.start;
    if let Some(section) = entry.section {
        let mut next = section + 1;
        while next < list.len() && blank(&list[next]) {
            next += 1;
        }
        if next >= list.len() || is_section_end(&list[next]) {
            list.drain(section..next);
            at = section;
        }
    }
    if at > 0 && at < list.len() && blank(&list[at - 1]) && blank(&list[at]) {
        list.remove(at);
    }
    join(list)
}

#[cfg(test)]
mod tests;
