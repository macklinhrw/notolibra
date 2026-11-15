//! `closeBrackets` and `deleteBracketPair` from `@codemirror/autocomplete`
//! (6.20.3), which the Electron editor gets from `basicSetup`: typing `(`,
//! `[`, `{`, `'` or `"` inserts its closing partner (when the next character
//! allows it), typing the closer steps over one the extension inserted, and
//! Backspace between an empty pair deletes both. Markdown's language data
//! names no brackets, so the defaults apply.

use crate::change::ChangeSpec;
use crate::selection::EditorSelection;
use crate::state::{EditorState, Effect, RangeChange, Transaction};

const BRACKETS: [&str; 5] = ["(", "[", "{", "'", "\""];
/// `defaults.before`: an opening bracket closes only before these (or
/// whitespace, or the end).
const BEFORE: &str = ")]}:;>";

/// `closing(ch)`.
fn closing(open: char) -> char {
    const DEFINED: [(char, char); 8] = [('(', ')'), ('[', ']'), ('{', '}'), ('<', '>'), ('«', '»'), ('»', '«'), ('［', '］'), ('｛', '｝')];
    DEFINED
        .iter()
        .find(|(o, _)| *o == open)
        .map(|(_, c)| *c)
        .unwrap_or_else(|| if (open as u32) < 128 { open } else { char::from_u32(open as u32 + 1).unwrap_or(open) })
}

fn next_char(state: &EditorState, pos: usize) -> Option<char> {
    state.text()[pos..].chars().next()
}

fn prev_char(state: &EditorState, pos: usize) -> Option<char> {
    state.text()[..pos].chars().next_back()
}

/// CodeMirror's word category: letters, digits and `_`.
fn is_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn closed_at(state: &EditorState, pos: usize) -> bool {
    state.closed_brackets().contains(&pos)
}

/// `insertBracket`: the transaction for typing `bracket` over the
/// selection, when it opens, closes or skips a pair.
pub fn insert_bracket(state: &EditorState, bracket: &str) -> Option<Transaction> {
    for token in BRACKETS {
        let open = token.chars().next()?;
        let close = closing(open);
        if bracket == token {
            return if close == open { handle_same(state, token) } else { handle_open(state, token, close) };
        }
        if bracket.chars().eq(std::iter::once(close)) && closed_at(state, state.selection().main().from) {
            return handle_close(state, close);
        }
    }
    None
}

fn handle_open(state: &EditorState, open: &str, close: char) -> Option<Transaction> {
    let mut declined = false;
    let tr = state.change_by_range(|state, range| {
        let close = close.to_string();
        if !range.is_empty() {
            return RangeChange {
                changes: state.changes([ChangeSpec::insert(range.from, open), ChangeSpec::insert(range.to, close.as_str())]),
                range: EditorSelection::range(range.anchor() + open.len(), range.head() + open.len()),
                effects: vec![Effect::CloseBracket(range.to + open.len())],
            };
        }
        let next = next_char(state, range.head());
        if next.is_none_or(|c| c.is_whitespace() || BEFORE.contains(c)) {
            return RangeChange {
                changes: state.changes([ChangeSpec::insert(range.head(), format!("{open}{close}").as_str())]),
                range: EditorSelection::cursor(range.head() + open.len(), 0),
                effects: vec![Effect::CloseBracket(range.head() + open.len())],
            };
        }
        declined = true;
        RangeChange::keep(state, range)
    });
    (!declined).then(|| tr.scroll().user_event("input.type"))
}

fn handle_close(state: &EditorState, close: char) -> Option<Transaction> {
    let mut declined = false;
    let tr = state.change_by_range(|state, range| {
        if range.is_empty() && next_char(state, range.head()) == Some(close) {
            let len = close.len_utf8();
            return RangeChange {
                changes: state.changes([ChangeSpec::replace(range.head(), range.head() + len, close.to_string().as_str())]),
                range: EditorSelection::cursor(range.head() + len, 0),
                effects: vec![],
            };
        }
        declined = true;
        RangeChange::keep(state, range)
    });
    (!declined).then(|| tr.scroll().user_event("input.type"))
}

/// `nodeStart`: a node (with a parent) starts at `pos`.
fn node_start(state: &EditorState, pos: usize) -> bool {
    let node = state.tree().resolve_inner(pos as u32 + 1, 0);
    node.parent().is_some() && node.from() as usize == pos
}

/// `probablyInString` with no string prefixes: the innermost node at `pos`
/// (or an ancestor ending there) starts with the quote.
fn probably_in_string(state: &EditorState, pos: usize, quote: &str) -> bool {
    let text = state.text();
    let mut node = state.tree().resolve_inner(pos as u32, -1);
    for _ in 0..5 {
        let (from, to) = (node.from() as usize, node.to() as usize);
        // A node starting with a wider character doesn't start with the
        // quote (and slicing into that character would panic).
        let start = text.get(from..to.min(from + quote.len()).max(from)).unwrap_or("");
        let quote_pos = start.find(quote);
        if quote_pos == Some(0) {
            let mut first = node.first_child();
            while let Some(child) = first {
                if child.from() as usize != from || (child.to() - child.from()) as usize <= quote.len() {
                    break;
                }
                if text[child.to() as usize - quote.len()..child.to() as usize] == *quote {
                    return false;
                }
                first = child.first_child();
            }
            return true;
        }
        let Some(parent) = node.parent().filter(|_| to == pos) else { break };
        node = parent;
    }
    false
}

fn handle_same(state: &EditorState, token: &str) -> Option<Transaction> {
    let mut declined = false;
    let tr = state.change_by_range(|state, range| {
        if !range.is_empty() {
            return RangeChange {
                changes: state.changes([ChangeSpec::insert(range.from, token), ChangeSpec::insert(range.to, token)]),
                range: EditorSelection::range(range.anchor() + token.len(), range.head() + token.len()),
                effects: vec![Effect::CloseBracket(range.to + token.len())],
            };
        }
        let pos = range.head();
        let next = next_char(state, pos);
        if next.is_some_and(|c| c.to_string() == token) {
            if node_start(state, pos) {
                return RangeChange {
                    changes: state.changes([ChangeSpec::insert(pos, format!("{token}{token}").as_str())]),
                    range: EditorSelection::cursor(pos + token.len(), 0),
                    effects: vec![Effect::CloseBracket(pos + token.len())],
                };
            } else if closed_at(state, pos) {
                return RangeChange {
                    changes: state.changes([ChangeSpec::replace(pos, pos + token.len(), token)]),
                    range: EditorSelection::cursor(pos + token.len(), 0),
                    effects: vec![],
                };
            }
        } else if !next.is_some_and(is_word) {
            // `canStartStringAt`: no word character before.
            let can_start = !prev_char(state, pos).is_some_and(is_word);
            if can_start && !probably_in_string(state, pos, token) {
                return RangeChange {
                    changes: state.changes([ChangeSpec::insert(pos, format!("{token}{token}").as_str())]),
                    range: EditorSelection::cursor(pos + token.len(), 0),
                    effects: vec![Effect::CloseBracket(pos + token.len())],
                };
            }
        }
        declined = true;
        RangeChange::keep(state, range)
    });
    (!declined).then(|| tr.scroll().user_event("input.type"))
}

/// `deleteBracketPair`: Backspace between an opening bracket and its
/// partner deletes both (for every cursor, or not at all).
pub fn delete_bracket_pair(state: &EditorState) -> Option<Transaction> {
    if state.read_only() {
        return None;
    }
    let mut declined = false;
    let tr = state.change_by_range(|state, range| {
        if range.is_empty() {
            let before = prev_char(state, range.head());
            for token in BRACKETS {
                let open = token.chars().next().unwrap_or_default();
                if before == Some(open) && next_char(state, range.head()) == Some(closing(open)) {
                    let (from, to) = (range.head() - token.len(), range.head() + closing(open).len_utf8());
                    return RangeChange {
                        changes: state.changes([ChangeSpec::replace(from, to, "")]),
                        range: EditorSelection::cursor(from, 0),
                        effects: vec![],
                    };
                }
            }
        }
        declined = true;
        RangeChange::keep(state, range)
    });
    (!declined).then(|| tr.scroll().user_event("delete.backward"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Config;

    fn run(text: &str, typed: &str) -> String {
        let caret = text.find('|').unwrap();
        let doc = text.replace('|', "");
        let mut state = EditorState::new(&doc, Config::default()).with_selection(EditorSelection::single(caret, caret));
        for ch in typed.chars() {
            let s = ch.to_string();
            let tr = insert_bracket(&state, &s).unwrap_or_else(|| state.replace_selection(&s).user_event("input.type"));
            state.apply(tr);
        }
        let head = state.selection().main().head();
        format!("{}|{}", &state.text()[..head], &state.text()[head..])
    }

    #[test]
    fn pairs_and_steps_over() {
        assert_eq!(run("a |", "("), "a (|)");
        assert_eq!(run("a |", "(x)"), "a (x)|");
        assert_eq!(run("|word", "("), "(|word");
        assert_eq!(run("say |", "\""), "say \"|\"");
        assert_eq!(run("don|", "'"), "don'|");
        assert_eq!(run("|", "[]"), "[]|");
    }

    #[test]
    fn backspace_deletes_an_empty_pair() {
        let mut state = EditorState::new("a ()", Config::default()).with_selection(EditorSelection::single(3, 3));
        let tr = delete_bracket_pair(&state).unwrap();
        state.apply(tr);
        assert_eq!(state.text(), "a ");
    }
}
