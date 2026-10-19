//! Port of `src/code/editor/filter.ts`: fuzzy-matching completion items
//! against the typed word, and the document's own words as a fallback.
//!
//! Scores count UTF-16 units, as the TypeScript does, so they come out the
//! same for any text.

use std::cmp::Ordering;
use std::collections::HashSet;

/// `/[A-Za-z0-9]/` on one UTF-16 unit.
fn alnum(u: u16) -> bool {
    u < 128 && (u as u8).is_ascii_alphanumeric()
}

fn is_upper(u: u16) -> bool {
    u < 128 && (u as u8).is_ascii_uppercase()
}

fn is_lower(u: u16) -> bool {
    u < 128 && (u as u8).is_ascii_lowercase()
}

/// `String.fromCharCode(u).toLowerCase()` when that is one unit; `None` when
/// it lowercases to more (and so can't equal one pattern unit).
fn lower_unit(u: u16) -> Option<u16> {
    let Some(c) = char::from_u32(u32::from(u)) else {
        return Some(u);
    };
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(l), None) if (l as u32) < 0x10000 => Some(l as u16),
        _ => None,
    }
}

/// A place a word starts: the first character, after a separator, or a
/// camelCase hump.
fn boundary(text: &[u16], i: usize) -> bool {
    if i == 0 {
        return alnum(text[0]);
    }
    let prev = text[i - 1];
    let char = text[i];
    if !alnum(char) {
        return false;
    }
    !alnum(prev) || (is_lower(prev) && is_upper(char))
}

/// Can the pattern be spelled by word starts, each followed by any run of
/// the characters after it?
fn word_starts(pattern: &[u16], text: &[u16]) -> bool {
    if text.len() > 120 {
        return false;
    }
    fn go(pattern: &[u16], text: &[u16], p: usize, from: usize, contiguous: bool) -> bool {
        if p == pattern.len() {
            return true;
        }
        for j in from..text.len() {
            if lower_unit(text[j]) != Some(pattern[p]) {
                continue;
            }
            if (boundary(text, j) || (contiguous && j == from)) && go(pattern, text, p + 1, j + 1, true) {
                return true;
            }
        }
        false
    }
    go(pattern, text, 0, 0, false)
}

/// `haystack.indexOf(needle, from)` over UTF-16 units.
fn index_of(haystack: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return Some(from.min(haystack.len()));
    }
    if from >= haystack.len() {
        return None;
    }
    haystack[from..].windows(needle.len()).position(|w| w == needle).map(|at| from + at)
}

/// How well `pattern` matches `text`, or `None` for no match. Tiers, best
/// first: exact-case prefix, prefix, word starts ("gc" for getCount),
/// substring, subsequence.
pub fn fuzzy_score(pattern: &str, text: &str) -> Option<f64> {
    if pattern.is_empty() {
        return Some(0.0);
    }
    let lower: Vec<u16> = pattern.to_lowercase().encode_utf16().collect();
    let haystack: Vec<u16> = text.to_lowercase().encode_utf16().collect();
    let text16: Vec<u16> = text.encode_utf16().collect();
    let pattern16: Vec<u16> = pattern.encode_utf16().collect();
    let slack = 50f64.min((text16.len() as f64 - pattern16.len() as f64) * 0.5);
    if text16.starts_with(&pattern16) {
        return Some(1000.0 - slack);
    }
    if haystack.starts_with(&lower) {
        return Some(900.0 - slack);
    }
    if word_starts(&lower, &text16) {
        return Some(700.0 - slack);
    }
    if let Some(found) = index_of(&haystack, &lower, 0) {
        return Some(500.0 - found.min(100) as f64 - slack);
    }
    let mut at: Option<usize> = None;
    let mut first: Option<usize> = None;
    // `for (const char of lower)` goes by code points.
    for c in pattern.to_lowercase().chars() {
        let mut units = [0u16; 2];
        let from = at.map_or(0, |at| at + 1);
        let found = index_of(&haystack, c.encode_utf16(&mut units), from)?;
        at = Some(found);
        first.get_or_insert(found);
    }
    let (at, first) = (at.unwrap_or(0), first.unwrap_or(0));
    Some(300.0 - (at - first).min(200) as f64 * 0.5 - slack)
}

/// A completion item as the ranking sees it.
pub trait Rankable {
    fn label(&self) -> &str;
    /// What the typed word is matched against; the label when empty.
    fn filter_text(&self) -> &str;
    /// The server's order for equal scores.
    fn sort_text(&self) -> &str;
}

/// JavaScript's `<` on strings: UTF-16 code unit order.
fn utf16_cmp(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// An approximation of `localeCompare` without ICU: letters compared
/// ignoring case first, then lowercase before uppercase.
fn locale_cmp(a: &str, b: &str) -> Ordering {
    let folded = a.to_lowercase().cmp(&b.to_lowercase());
    folded.then_with(|| b.cmp(a))
}

/// The items that match the typed word, best first; equal scores keep the
/// server's order (`sort_text`), then the labels' order.
pub fn rank_completions<'a, T: Rankable>(items: &'a [T], typed: &str) -> Vec<&'a T> {
    let mut scored: Vec<(&T, f64)> = items
        .iter()
        .filter_map(|item| {
            let against = if item.filter_text().is_empty() { item.label() } else { item.filter_text() };
            fuzzy_score(typed, against).map(|score| (item, score))
        })
        .collect();
    scored.sort_by(|(a, x), (b, y)| {
        y.partial_cmp(x)
            .unwrap_or(Ordering::Equal)
            .then_with(|| utf16_cmp(a.sort_text(), b.sort_text()))
            .then_with(|| locale_cmp(a.label(), b.label()))
    });
    scored.into_iter().map(|(item, _)| item).collect()
}

/// Identifiers in a document (`/[A-Za-z_$][\w$]{2,}/g`), once each in
/// first-seen order, for completing words when no language server can. The
/// word ending at `skip_offset` (the one being typed) and `typed` itself are
/// left out.
pub fn word_candidates(text: &str, typed: &str, skip_offset: usize) -> Vec<String> {
    let bytes = text.as_bytes();
    let start = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b == b'$';
    let part = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'$';
    let mut seen = HashSet::new();
    let mut words = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if !start(bytes[i]) {
            i += 1;
            continue;
        }
        let end = i + 1 + bytes[i + 1..].iter().take_while(|&&b| part(b)).count();
        if end - i < 3 {
            i += 1;
            continue;
        }
        let word = &text[i..end];
        // The word being typed isn't a suggestion.
        if end != skip_offset && word != typed && seen.insert(word) {
            words.push(word.to_string());
        }
        i = end;
    }
    words
}
