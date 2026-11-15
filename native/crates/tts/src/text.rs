//! Text into the model's units (`paradee.mjs`, `frontend/tokenizer.mjs`):
//! sentences, phoneme strings cut to the model's window, and token ids.

use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

/// The model's window, in ids.
pub const MAX_IDS: usize = 512;

/// Titles, abbreviations and initials a sentence doesn't end after
/// ("Dr. Smith", "J. R. R. Tolkien", "U.S. Army").
static ABBREV: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:^|[\s"“(])(?:Mr|Mrs|Ms|Dr|St|Jr|Sr|Prof|Rev|Gen|Gov|Sen|Rep|Capt|Lt|Col|Sgt|Adm|Mt|Ft|No|Nos|vs|etc|Inc|Ltd|Co|Corp|Bros|Jan|Feb|Mar|Apr|Jun|Jul|Aug|Sep|Sept|Oct|Nov|Dec|[A-Z]|(?:[A-Za-z]\.)+[A-Za-z])\.$"#).unwrap()
});

const ENDS: &[char] = &['.', '!', '?', '…'];
const CLOSERS: &[char] = &['"', '”', '’', '\'', ')', ']'];

/// Where `splitSentences` splits: after . ! ? … (and closing quotes and
/// brackets), at whitespace followed by a capital, digit, quote or
/// bracket. Byte ranges of `text`, each trimmed, abbreviations rejoined.
pub fn sentence_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut pieces: Vec<(usize, usize)> = Vec::new();
    let mut start = 0;
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        let (at, c) = chars[i];
        if c.is_whitespace() {
            // The text before this run of whitespace ends a sentence?
            let mut k = i;
            while k > 0 && CLOSERS.contains(&chars[k - 1].1) {
                k -= 1;
            }
            let ends = k > 0 && ENDS.contains(&chars[k - 1].1);
            let mut j = i;
            while j < chars.len() && chars[j].1.is_whitespace() {
                j += 1;
            }
            let next = chars.get(j).map(|&(_, c)| c);
            if ends && next.is_some_and(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, '"' | '“' | '(')) {
                pieces.push((start, at));
                start = chars[j].0;
            }
            i = j;
            continue;
        }
        i += 1;
    }
    pieces.push((start, text.len()));
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (a, b) in pieces {
        let piece = &text[a..b];
        let (a, b) = (a + (piece.len() - piece.trim_start().len()), b - (piece.len() - piece.trim_end().len()));
        if a >= b {
            continue;
        }
        match out.last_mut() {
            Some(last) if ABBREV.is_match(&collapse(&text[last.0..last.1])) => last.1 = b,
            _ => out.push((a, b)),
        }
    }
    out
}

/// Runs of whitespace as one space.
pub fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}

/// `splitSentences`: the sentences, whitespace collapsed.
pub fn split_sentences(text: &str) -> Vec<String> {
    let text = collapse(text.trim());
    sentence_ranges(&text).into_iter().map(|(a, b)| text[a..b].to_owned()).collect()
}

/// `splitPhonemes`: a phoneme string longer than the window cut at the
/// last clause punctuation, else the last word break, before the limit.
pub fn split_phonemes(ps: &str) -> Vec<String> {
    let max = MAX_IDS - 12;
    let mut out = Vec::new();
    let mut s: String = ps.to_owned();
    while s.chars().count() > max {
        let head: String = s.chars().take(max).collect();
        let k = [", ", "; ", ": ", "— ", "… "].iter().filter_map(|p| head.rfind(p)).max();
        // Character counts, as the JavaScript's indices are.
        let k = match k {
            Some(k) if head[..k].chars().count() > max / 3 => k + head[k..].chars().next().map_or(1, char::len_utf8),
            _ => head.rfind(' ').unwrap_or(0),
        };
        let k = if k == 0 { head.len() } else { k };
        out.push(s[..k].trim().to_owned());
        s = s[k..].trim().to_owned();
    }
    if !s.is_empty() {
        out.push(s);
    }
    out
}

/// The model's tokenizer: one id per phoneme character, characters
/// outside its set dropped, `$` (0) at both ends.
pub struct Tokenizer {
    vocab: HashMap<char, i32>,
}

impl Tokenizer {
    pub fn new() -> Tokenizer {
        let json: serde_json::Value = serde_json::from_str(include_str!("../assets/tokenizer.json")).expect("tokenizer.json");
        let vocab = json["model"]["vocab"]
            .as_object()
            .expect("vocab")
            .iter()
            .filter_map(|(k, v)| Some((k.chars().next()?, v.as_i64()? as i32)))
            .collect();
        Tokenizer { vocab }
    }

    pub fn ids(&self, ps: &str) -> Vec<i32> {
        let mut ids = vec![0];
        ids.extend(ps.chars().filter_map(|c| self.vocab.get(&c).copied()));
        ids.push(0);
        ids.truncate(MAX_IDS);
        ids
    }
}

impl Default for Tokenizer {
    fn default() -> Self {
        Tokenizer::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_split_after_ends_but_not_after_titles_or_initials() {
        assert_eq!(
            split_sentences("Hello there. How are you?  \"Fine,\" she said."),
            ["Hello there.", "How are you?", "\"Fine,\" she said."]
        );
        assert_eq!(
            split_sentences("Dr. Smith met J. R. R. Tolkien. Then they left."),
            ["Dr. Smith met J. R. R. Tolkien.", "Then they left."]
        );
        assert_eq!(split_sentences("It was 5 p.m. there. ok"), ["It was 5 p.m. there. ok"]);
        assert_eq!(split_sentences("He said \"Stop!\" Then 3 more."), ["He said \"Stop!\"", "Then 3 more."]);
    }

    #[test]
    fn long_phoneme_strings_break_at_clauses() {
        let clause = "ə ".repeat(100);
        let long = format!("{clause}, {clause}, {clause}");
        let parts = split_phonemes(&long);
        assert!(parts.len() >= 2);
        assert!(parts.iter().all(|p| p.chars().count() <= MAX_IDS - 12));
        assert!(parts[0].ends_with(','));
    }
}
