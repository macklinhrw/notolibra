//! In-note search: `@codemirror/search` 6's `SearchQuery` (string and
//! RegExp queries), `findNext`, `findPrevious`, `selectMatches`,
//! `replaceNext` and `replaceAll`, which the Electron editor gets from
//! `basicSetup` (Mod-f opens the panel).

use crate::change::ChangeSpec;
use crate::selection::EditorSelection;
use crate::state::{EditorState, Transaction};
use crate::text::{CharCategory, categorize};

/// A search (`SearchQuery`, with the panel's `literal: false`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchQuery {
    pub search: String,
    pub case_sensitive: bool,
    pub regexp: bool,
    pub whole_word: bool,
    pub replace: String,
}

/// One match, with the RegExp's capture groups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub from: usize,
    pub to: usize,
    groups: Vec<Option<String>>,
}

/// `unquote`: `\n`, `\r`, `\t` and `\\` in the field mean those characters.
fn unquote(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\'
            && let Some(&next) = chars.peek()
            && matches!(next, 'n' | 'r' | 't' | '\\')
        {
            chars.next();
            out.push(match next {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                _ => '\\',
            });
        } else {
            out.push(ch);
        }
    }
    out
}

impl SearchQuery {
    fn regex(&self) -> Option<fancy_regex::Regex> {
        // `new RegExp(source, "gm" + (ignoreCase ? "i" : ""))`.
        let flags = if self.case_sensitive { "(?m)" } else { "(?mi)" };
        fancy_regex::Regex::new(&format!("{flags}{}", self.search)).ok()
    }

    /// `valid`: non-empty, and a RegExp that compiles.
    pub fn valid(&self) -> bool {
        !self.search.is_empty() && (!self.regexp || self.regex().is_some())
    }

    /// `defaultQuery(state, fallback)`: the selection (up to 100
    /// characters) as the search, keeping the fallback's options.
    pub fn from_selection(state: &EditorState, fallback: Option<&SearchQuery>) -> SearchQuery {
        let main = state.selection().main();
        let text = if main.is_empty() || main.to > main.from + 100 { "" } else { state.slice(main.from, main.to) };
        if let Some(fallback) = fallback.filter(|_| text.is_empty()) {
            return fallback.clone();
        }
        let base = fallback.cloned().unwrap_or_default();
        SearchQuery { search: text.replace('\n', "\\n"), replace: base.replace, ..base }
    }

    /// `stringWordTest` / `regexpWordTest`: the match isn't inside a word.
    fn word_ok(text: &str, from: usize, to: usize) -> bool {
        let before = |at: usize| text[..at].chars().next_back().map(|c| categorize(&c.to_string()));
        let after = |at: usize| text[at..].chars().next().map(|c| categorize(&c.to_string()));
        let word = Some(CharCategory::Word);
        (before(from) != word || after(from) != word) && (after(to) != word || before(to) != word)
    }

    /// Every match within `from..to` (string queries don't overlap).
    fn matches_in(&self, text: &str, from: usize, to: usize) -> Vec<Match> {
        let mut out = Vec::new();
        if !self.valid() {
            return out;
        }
        if self.regexp {
            let Some(regex) = self.regex() else { return out };
            let mut at = from;
            while at <= to {
                let Ok(Some(captures)) = regex.captures_from_pos(text, at) else { break };
                let whole = captures.get(0).expect("group 0");
                if whole.start() > to || whole.end() > to {
                    break;
                }
                let (start, end) = (whole.start(), whole.end());
                if !self.whole_word || start == end || Self::word_ok(text, start, end) {
                    let groups = (0..captures.len()).map(|i| captures.get(i).map(|m| m.as_str().to_owned())).collect();
                    out.push(Match { from: start, to: end, groups });
                }
                // Empty matches step one character on.
                at = if end > start { end } else { end + text[end..].chars().next().map_or(1, char::len_utf8) };
            }
            return out;
        }
        let needle = unquote(&self.search);
        let fold = |c: char| if self.case_sensitive { c.to_string() } else { c.to_lowercase().to_string() };
        let needle_folded: String = needle.chars().map(fold).collect();
        let mut at = from;
        while at < to {
            // Compare from `at`, character by character, as the cursor's
            // normalising compare does.
            let mut matched = String::new();
            let mut end = at;
            for ch in text[at..to].chars() {
                if matched.len() >= needle_folded.len() {
                    break;
                }
                matched.push_str(&fold(ch));
                end += ch.len_utf8();
                if !needle_folded.starts_with(&matched) {
                    break;
                }
            }
            if matched == needle_folded && (!self.whole_word || Self::word_ok(text, at, end)) {
                out.push(Match { from: at, to: end, groups: Vec::new() });
                at = end;
            } else {
                at += text[at..].chars().next().map_or(1, char::len_utf8);
            }
        }
        out
    }

    /// Matches for highlighting `from..to` (`highlight`, with its margins).
    pub fn highlight(&self, state: &EditorState, from: usize, to: usize) -> Vec<(usize, usize)> {
        let text = state.text();
        let margin = if self.regexp { 250 } else { unquote(&self.search).len() };
        let (lo, hi) = (floor(text, from.saturating_sub(margin)), ceil(text, (to + margin).min(text.len())));
        self.matches_in(text, lo, hi).into_iter().map(|m| (m.from, m.to)).collect()
    }

    /// `nextMatch`: the first match after `cur_to`, wrapping to the start;
    /// not the current one.
    pub fn next_match(&self, state: &EditorState, cur_from: usize, cur_to: usize) -> Option<Match> {
        let text = state.text();
        let first = self.matches_in(text, cur_to, text.len()).into_iter().next().or_else(|| {
            let end = if self.regexp { cur_from } else { (cur_from + unquote(&self.search).len()).min(text.len()) };
            self.matches_in(text, 0, ceil(text, end)).into_iter().next()
        })?;
        (!self.regexp && first.from == cur_from && first.to == cur_to).then_some(()).map_or(Some(first), |_| None)
    }

    /// `prevMatch`: the last match before `cur_from`, wrapping to the end.
    pub fn prev_match(&self, state: &EditorState, cur_from: usize, cur_to: usize) -> Option<Match> {
        let text = state.text();
        let found = self.matches_in(text, 0, cur_from).into_iter().last().or_else(|| {
            let start = if self.regexp { cur_to } else { cur_to.saturating_sub(unquote(&self.search).len()) };
            self.matches_in(text, floor(text, start), text.len()).into_iter().last()
        })?;
        (self.regexp || found.from != cur_from || found.to != cur_to).then_some(found)
    }

    /// `getReplacement`: the replace field unquoted; for RegExps, `$&`, `$$`
    /// and `$n` substituted.
    pub fn replacement(&self, found: &Match) -> String {
        let replace = unquote(&self.replace);
        if !self.regexp {
            return replace;
        }
        let mut out = String::new();
        let bytes = replace.as_bytes();
        let mut i = 0;
        while i < replace.len() {
            if bytes[i] == b'$' && i + 1 < replace.len() {
                let rest = &replace[i + 1..];
                if let Some(after) = rest.strip_prefix('&') {
                    out.push_str(found.groups.first().cloned().flatten().as_deref().unwrap_or(""));
                    i = replace.len() - after.len();
                    continue;
                }
                if rest.starts_with('$') {
                    out.push('$');
                    i += 2;
                    continue;
                }
                let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
                if digits > 0 {
                    // The longest group number that exists.
                    let number = &rest[..digits];
                    let mut done = false;
                    for len in (1..=digits).rev() {
                        let n: usize = number[..len].parse().unwrap_or(0);
                        if n > 0 && n < found.groups.len() {
                            out.push_str(found.groups[n].as_deref().unwrap_or(""));
                            out.push_str(&number[len..]);
                            done = true;
                            break;
                        }
                    }
                    if !done {
                        out.push('$');
                        out.push_str(number);
                    }
                    i += 1 + digits;
                    continue;
                }
            }
            let ch = replace[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
        out
    }
}

fn floor(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn ceil(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at += 1;
    }
    at
}

/// `findNext`: select the next match after the main selection.
pub fn find_next(state: &EditorState, query: &SearchQuery) -> Option<Transaction> {
    let to = state.selection().main().to;
    let next = query.next_match(state, to, to)?;
    Some(state.select(EditorSelection::single(next.from, next.to)).scroll().user_event("select.search"))
}

/// `findPrevious`: select the match before the main selection.
pub fn find_previous(state: &EditorState, query: &SearchQuery) -> Option<Transaction> {
    let from = state.selection().main().from;
    let prev = query.prev_match(state, from, from)?;
    Some(state.select(EditorSelection::single(prev.from, prev.to)).scroll().user_event("select.search"))
}

/// `selectMatches`: every match (up to 1,000) as a range.
pub fn select_matches(state: &EditorState, query: &SearchQuery) -> Option<Transaction> {
    let matches = query.matches_in(state.text(), 0, state.text().len());
    if matches.is_empty() || matches.len() > 1000 {
        return None;
    }
    let ranges = matches.iter().map(|m| EditorSelection::range(m.from, m.to)).collect();
    Some(state.select(EditorSelection::create(ranges, 0)).user_event("select.search.matches"))
}

/// `replaceNext`: replace the match the selection is on and select the
/// next one; otherwise select the next match.
pub fn replace_next(state: &EditorState, query: &SearchQuery) -> Option<Transaction> {
    if state.read_only() {
        return None;
    }
    let main = state.selection().main();
    let found = query.next_match(state, main.from, main.from)?;
    let mut changes = Vec::new();
    let mut next = Some(found.clone());
    if found.from == main.from && found.to == main.to {
        changes.push(ChangeSpec::replace(found.from, found.to, query.replacement(&found)));
        next = query.next_match(state, found.from, found.to);
    }
    let change_set = state.changes(changes.clone());
    let mut tr = state.update(changes).user_event("input.replace");
    if let Some(next) = next {
        let selection = EditorSelection::single(next.from, next.to).map(change_set.desc(), -1);
        tr = tr.with_selection(selection).scroll();
    }
    Some(tr)
}

/// `replaceAll`: every match replaced.
pub fn replace_all(state: &EditorState, query: &SearchQuery) -> Option<Transaction> {
    if state.read_only() {
        return None;
    }
    let matches = query.matches_in(state.text(), 0, state.text().len());
    if matches.is_empty() {
        return None;
    }
    let changes: Vec<ChangeSpec> = matches.iter().map(|m| ChangeSpec::replace(m.from, m.to, query.replacement(m))).collect();
    Some(state.update(changes).user_event("input.replace.all"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Config;

    fn query(search: &str) -> SearchQuery {
        SearchQuery { search: search.into(), ..Default::default() }
    }

    #[test]
    fn finds_and_wraps() {
        let mut state = EditorState::new("One two one TWO", Config::default());
        let q = query("one");
        let tr = find_next(&state, &q).unwrap();
        state.apply(tr);
        assert_eq!((state.selection().main().from, state.selection().main().to), (0, 3));
        let tr = find_next(&state, &q).unwrap();
        state.apply(tr);
        assert_eq!(state.selection().main().from, 8);
        let tr = find_next(&state, &q).unwrap();
        state.apply(tr);
        assert_eq!(state.selection().main().from, 0, "wraps");
        let tr = find_previous(&state, &q).unwrap();
        state.apply(tr);
        assert_eq!(state.selection().main().from, 8);
        let case = SearchQuery { case_sensitive: true, ..query("one") };
        assert_eq!(case.highlight(&state, 0, 15), vec![(8, 11)]);
        let word = SearchQuery { whole_word: true, ..query("tw") };
        assert!(word.highlight(&state, 0, 15).is_empty());
    }

    #[test]
    fn replaces() {
        let mut state = EditorState::new("a1 b22 c3", Config::default());
        let q = SearchQuery { search: "([a-z])(\\d+)".into(), regexp: true, replace: "$2$1".into(), ..Default::default() };
        let tr = replace_all(&state, &q).unwrap();
        state.apply(tr);
        assert_eq!(state.text(), "1a 22b 3c");
        let mut state = EditorState::new("x x x", Config::default()).with_selection(EditorSelection::single(0, 1));
        let q = SearchQuery { search: "x".into(), replace: "y".into(), ..Default::default() };
        let tr = replace_next(&state, &q).unwrap();
        state.apply(tr);
        assert_eq!(state.text(), "y x x");
        assert_eq!((state.selection().main().from, state.selection().main().to), (2, 3));
    }
}
