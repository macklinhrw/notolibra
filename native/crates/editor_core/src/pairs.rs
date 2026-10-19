//! Port of `src/editor/markdown-pairs.ts`: the pure Markdown delimiter
//! pairing rule. Only generated delimiters are skipped or deleted; existing
//! Markdown stays ordinary text.
//!
//! Offsets are UTF-8 bytes. Where the TypeScript reads one UTF-16 unit
//! (`text[i]`), this reads the whole character there, which only differs for
//! characters outside the Basic Multilingual Plane next to a delimiter.

use crate::text::{char_at, char_before, is_blank, js_slice, line_end, line_start};

/// A generated pair: `marker` at `from` and again at `close`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MarkdownPair {
    pub from: usize,
    pub close: usize,
    pub marker: String,
}

impl MarkdownPair {
    pub fn new(from: usize, close: usize, marker: impl Into<String>) -> Self {
        MarkdownPair {
            from,
            close,
            marker: marker.into(),
        }
    }
}

/// The edit pairing makes instead of the plain one: replace `from..to` with
/// `insert`, select `anchor..head`, and track `pair` if one was generated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairEdit {
    pub from: usize,
    pub to: usize,
    pub insert: String,
    pub anchor: usize,
    pub head: Option<usize>,
    pub pair: Option<MarkdownPair>,
}

impl PairEdit {
    fn new(from: usize, to: usize, insert: impl Into<String>, anchor: usize) -> PairEdit {
        PairEdit {
            from,
            to,
            insert: insert.into(),
            anchor,
            head: None,
            pair: None,
        }
    }

    fn with_pair(mut self, pair: MarkdownPair) -> PairEdit {
        self.pair = Some(pair);
        self
    }
}

/// Port of `escaped`: an odd number of backslashes directly before `at`.
fn escaped(text: &str, at: usize) -> bool {
    text[..at].bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1
}

/// Port of `word`: `/[\p{L}\p{N}_]/`.
fn word(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_alphabetic() || c.is_numeric() || c == '_')
}

/// `/^ {0,3}$/`.
fn small_indent(s: &str) -> bool {
    s.len() <= 3 && s.bytes().all(|b| b == b' ')
}

/// `/^`{3,}$/`.
fn fence_marker(s: &str) -> bool {
    s.len() >= 3 && s.bytes().all(|b| b == b'`')
}

/// Port of `validPairs`: pairs whose delimiters are both still in `text`.
pub fn valid_pairs(pairs: &[MarkdownPair], text: &str) -> Vec<MarkdownPair> {
    let at = |pos: usize, marker: &str| text.get(pos..pos + marker.len()) == Some(marker);
    pairs
        .iter()
        .filter(|pair| {
            at(pair.from, &pair.marker)
                && at(pair.close, &pair.marker)
                && pair.close >= pair.from + pair.marker.len()
        })
        .cloned()
        .collect()
}

/// Port of `pairEdit`. `typed` is one typed character, `"\n"` for Enter or
/// `"Backspace"`. `literal` keeps formatting characters literal (code,
/// metadata). `fences`: a fence typed on its own line closes on the next one
/// (the editor sets it; table cells stay one line).
pub fn pair_edit(
    text: &str,
    from: usize,
    to: usize,
    typed: &str,
    pairs: &[MarkdownPair],
    literal: bool,
    fences: bool,
) -> Option<PairEdit> {
    let typed_char = {
        let mut chars = typed.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => Some(c),
            _ => None,
        }
    };
    let empty = pairs
        .iter()
        .find(|pair| from == to && from == pair.close && from == pair.from + pair.marker.len());
    // A generated fence whose closing line still directly follows the opening one.
    let empty_fence = pairs.iter().find(|pair| {
        from == to && fence_marker(&pair.marker) && from == pair.from + pair.marker.len() && {
            let between = js_slice(text, from, pair.close);
            between.starts_with('\n') && small_indent(&between[1..])
        }
    });
    if typed == "Backspace" {
        if let Some(pair) = empty.or(empty_fence) {
            return Some(PairEdit::new(
                pair.from,
                pair.close + pair.marker.len(),
                "",
                pair.from,
            ));
        }
        return None;
    }
    // Another backtick lengthens both fences: a four-backtick fence isn't
    // closed by three, so everything below became code (2026-10-04).
    if let Some(fence) = empty_fence
        && typed == "`"
    {
        let marker = format!("{}`", fence.marker);
        let between = js_slice(text, from, fence.close);
        return Some(
            PairEdit::new(
                fence.from,
                fence.close + fence.marker.len(),
                format!("{marker}{between}{marker}"),
                fence.from + marker.len(),
            )
            .with_pair(MarkdownPair::new(
                fence.from,
                fence.from + marker.len() + between.len(),
                marker,
            )),
        );
    }
    let fence = pairs.iter().find(|pair| {
        from == to
            && from == pair.close
            && pair.marker == "```"
            && !js_slice(text, pair.from + 3, from).contains(['`', '\n'])
    });
    if let Some(fence) = fence
        && typed == "\n"
    {
        let indent = &text[line_start(text, fence.from)..fence.from];
        if small_indent(indent) {
            return Some(PairEdit::new(
                from,
                to,
                format!("\n{indent}\n{indent}"),
                from + 1 + indent.len(),
            ));
        }
    }
    // A leading star followed by a space is a list marker, not an empty italic span.
    if let Some(pair) = empty
        && pair.marker == "*"
        && typed == " "
        && is_blank(&text[line_start(text, pair.from)..pair.from])
    {
        return Some(PairEdit::new(from, from + 1, " ", from + 1));
    }
    if let Some(pair) = empty
        && typed_char.is_some_and(|c| pair.marker.starts_with(c))
        && pair.marker.len()
            < match typed {
                "*" | "`" => 3,
                "_" => 2,
                _ => 0,
            }
    {
        let marker = format!("{}{typed}", pair.marker);
        // On its own line, ```|``` would be one six-backtick fence that never
        // closes, turning everything below it into code until Enter
        // (2026-10-04). The closing fence goes on the next line instead.
        let line_from = line_start(text, pair.from);
        let line_to = line_end(text, pair.close);
        let indent = &text[line_from..pair.from];
        let own_line = fences && small_indent(indent) && line_to == pair.close + pair.marker.len();
        if own_line && marker == "```" {
            return Some(
                PairEdit::new(
                    pair.from,
                    line_to,
                    format!("{marker}\n{indent}{marker}"),
                    pair.from + 3,
                )
                .with_pair(MarkdownPair::new(
                    pair.from,
                    pair.from + 4 + indent.len(),
                    marker,
                )),
            );
        }
        // Two backticks paired on their own line are four, which open a fence:
        // everything below became code before the third was typed (2026-10-04).
        // The second stays unpaired; the third makes the fence.
        if own_line && marker == "``" {
            return Some(PairEdit::new(pair.from, line_to, marker, pair.from + 2));
        }
        return Some(
            PairEdit::new(
                pair.from,
                pair.close + pair.marker.len(),
                format!("{marker}{marker}"),
                pair.from + marker.len(),
            )
            .with_pair(MarkdownPair::new(
                pair.from,
                pair.from + marker.len(),
                marker,
            )),
        );
    }
    // The third backtick after two unpaired ones on their own line: the
    // fence, closed on the next line.
    if fences && !literal && typed == "`" && from == to {
        let line_from = line_start(text, from);
        let line_to = line_end(text, from);
        let before = &text[line_from..from];
        if let Some(indent) = before.strip_suffix("``")
            && small_indent(indent)
            && line_to == from
        {
            let start = from - 2;
            return Some(
                PairEdit::new(start, from, format!("```\n{indent}```"), start + 3)
                    .with_pair(MarkdownPair::new(start, start + 4 + indent.len(), "```")),
            );
        }
    }
    if from == to
        && typed_char.is_some()
        && pairs.iter().any(|pair| {
            from >= pair.close
                && from < pair.close + pair.marker.len()
                && char_at(text, from) == typed_char
        })
    {
        return Some(PairEdit::new(from, to, "", from + typed.len()));
    }
    if literal || escaped(text, from) || !matches!(typed, "*" | "_" | "~" | "`" | "=") {
        return None;
    }
    let typed_char = typed_char.expect("matched a single-character marker");
    if from != to {
        let marker = if typed == "~" { "~~" } else { typed };
        return Some(PairEdit {
            from,
            to,
            insert: format!("{marker}{}{marker}", &text[from..to]),
            anchor: from + marker.len(),
            head: Some(to + marker.len()),
            pair: Some(MarkdownPair::new(from, to + marker.len(), marker)),
        });
    }
    let mut start = from;
    let mut marker = typed.to_string();
    if typed == "~" || typed == "=" {
        if char_before(text, from) != Some(typed_char)
            || escaped(text, from - 1)
            || char_before(text, from - 1) == Some(typed_char)
        {
            return None;
        }
        start -= 1;
        marker = typed.repeat(2);
    }
    if word(char_before(text, start))
        || word(char_at(text, to))
        || char_at(text, to) == Some(typed_char)
    {
        return None;
    }
    Some(
        PairEdit::new(start, to, format!("{marker}{marker}"), start + marker.len())
            .with_pair(MarkdownPair::new(start, start + marker.len(), marker)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pure_rule_basics() {
        let edit = pair_edit("", 0, 0, "*", &[], false, true).unwrap();
        assert_eq!((edit.insert.as_str(), edit.anchor), ("**", 1));
        assert_eq!(edit.pair, Some(MarkdownPair::new(0, 1, "*")));
        assert!(
            pair_edit("a", 1, 1, "*", &[], false, true).is_none(),
            "no pair after a word"
        );
        assert!(
            pair_edit("", 0, 0, "*", &[], true, true).is_none(),
            "literal context"
        );
        let pairs = [MarkdownPair::new(0, 1, "*")];
        assert_eq!(
            pair_edit("**", 1, 1, "Backspace", &pairs, false, true).map(|e| (e.from, e.to)),
            Some((0, 2))
        );
        assert_eq!(valid_pairs(&pairs, "*x"), vec![]);
        assert_eq!(valid_pairs(&pairs, "**"), pairs.to_vec());
    }
}
