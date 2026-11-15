//! Word-beginning emphasis ("bionic reading"): the pure part of
//! `src/epub/bionic.ts` (`prefixLength`, `fixations`, the skipped tags and
//! the `unspaced` language test). Wrapping the text (`applyBionic`,
//! `removeBionic`) belongs to the caller's DOM; the wrappers are
//! [`crate::cfi::INJECTED_TAG`] elements, which CFIs ignore.

use crate::js;
use crate::unicode::{is_latin_greek_cyrillic, is_letter, is_mark};
use serde::{Deserialize, Serialize};

/// `BionicStrength`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Strength {
    Light,
    #[default]
    Medium,
    Strong,
}

impl Strength {
    pub const ALL: [Strength; 3] = [Strength::Light, Strength::Medium, Strength::Strong];

    /// The JSON spelling.
    pub fn id(self) -> &'static str {
        match self {
            Strength::Light => "light",
            Strength::Medium => "medium",
            Strength::Strong => "strong",
        }
    }

    pub fn from_id(id: &str) -> Option<Strength> {
        Strength::ALL.into_iter().find(|strength| strength.id() == id)
    }
}

/// The wrapper element (`injectedTag`).
pub const INJECTED_TAG: &str = crate::cfi::INJECTED_TAG;

/// `skipped`: elements whose text is not prose. Code keeps its exact
/// glyphs; ruby annotations, formulas and drawings have their own layout.
pub const SKIPPED_TAGS: &[&str] =
    &["code", "pre", "kbd", "samp", "tt", "var", "script", "style", "svg", "math", "rt", "rp", "textarea", INJECTED_TAG];

/// `prefixLength[strength](n)`: emphasised letters for a word of `n`
/// letters, never the whole word. Strong (the first half) is the studied
/// rule; Medium and Light are lighter design choices.
pub fn prefix_length(strength: Strength, n: usize) -> usize {
    let x = n as f64;
    match strength {
        Strength::Light => {
            if n <= 3 {
                0
            } else {
                (x / 4.0).round().clamp(1.0, 3.0) as usize
            }
        }
        Strength::Medium => {
            if n <= 2 {
                0
            } else if n == 3 {
                1
            } else {
                (0.4 * x).ceil().min(5.0) as usize
            }
        }
        Strength::Strong => {
            if n <= 1 {
                0
            } else {
                (n - 1).min((x / 2.0).ceil() as usize)
            }
        }
    }
}

/// `/\W/` without the `i` flag: not `[A-Za-z0-9_]`.
fn is_non_word(c: char) -> bool {
    !(c.is_ascii_alphanumeric() || c == '_')
}

/// `notWords`: `/\d|^\W*(https?:\/\/|www\.)|\S@\S/u` — digits, URLs and
/// email addresses.
fn is_not_word(token: &str) -> bool {
    let rest = token.trim_start_matches(is_non_word);
    let at = token.char_indices().any(|(i, c)| c == '@' && i > 0 && i + 1 < token.len());
    token.bytes().any(|b| b.is_ascii_digit())
        || rest.starts_with("http://")
        || rest.starts_with("https://")
        || rest.starts_with("www.")
        || at
}

/// `/[\p{M}­]/u`
fn is_mark_or_soft_hyphen(c: char) -> bool {
    is_mark(c) || c == '\u{AD}'
}

/// `spaced`: `/^[\p{sc=Latin}\p{sc=Greek}\p{sc=Cyrillic}\p{M}­]+$/u`.
fn is_spaced(word: &str) -> bool {
    !word.is_empty() && word.chars().all(|c| is_latin_greek_cyrillic(c) || is_mark_or_soft_hyphen(c))
}

/// `acronym(word, letters)`: an all-caps word of 2–5 letters.
fn is_acronym(word: &str, letters: usize) -> bool {
    (2..=5).contains(&letters) && word == word.to_uppercase() && word != word.to_lowercase()
}

/// `run`: `/\p{L}[\p{L}\p{M}­]*/gu`, as byte ranges of `token`.
fn letter_runs(token: &str) -> Vec<std::ops::Range<usize>> {
    let mut runs = Vec::new();
    let mut start: Option<usize> = None;
    for (i, c) in token.char_indices() {
        match start {
            Some(_) if is_letter(c) || is_mark_or_soft_hyphen(c) => {}
            Some(s) => {
                runs.push(s..i);
                start = is_letter(c).then_some(i);
            }
            None if is_letter(c) => start = Some(i),
            None => {}
        }
    }
    if let Some(s) = start {
        runs.push(s..token.len());
    }
    runs
}

/// `fixations(text, strength)`: the emphasised prefixes, as `[start, end)`
/// UTF-8 byte offsets. Words are letter runs (with combining marks and soft
/// hyphens); tokens with digits, URLs, email addresses, all-caps words of
/// 2–5 letters and runs not wholly Latin, Greek or Cyrillic are skipped.
pub fn fixations(text: &str, strength: Strength) -> Vec<(usize, usize)> {
    let mut result = Vec::new();
    let mut at = 0;
    while at < text.len() {
        // `/\S+/gu`
        let Some(start) = text[at..].find(|c: char| !js::is_space(c)).map(|i| at + i) else { break };
        let end = text[start..].find(js::is_space).map_or(text.len(), |i| start + i);
        let token = &text[start..end];
        at = end;
        if is_not_word(token) {
            continue;
        }
        for run in letter_runs(token) {
            let word = &token[run.clone()];
            if !is_spaced(word) {
                continue;
            }
            let letters = word.chars().filter(|c| is_letter(*c)).count();
            if is_acronym(word, letters) {
                continue;
            }
            let mut count = prefix_length(strength, letters);
            if count == 0 {
                continue;
            }
            // Cut after the counted letter and any marks that belong to it.
            let mut cut = 0;
            for c in word.chars() {
                if is_letter(c) {
                    if count == 0 {
                        break;
                    }
                    count -= 1;
                } else if count == 0 && !is_mark_or_soft_hyphen(c) {
                    break;
                }
                cut += c.len_utf8();
            }
            while word[..cut].ends_with('\u{AD}') {
                cut -= '\u{AD}'.len_utf8();
            }
            let begin = start + run.start;
            result.push((begin, begin + cut));
        }
    }
    result
}

/// [`fixations`] as UTF-16 offsets, as the TypeScript returns them.
pub fn fixations_utf16(text: &str, strength: Strength) -> Vec<(usize, usize)> {
    let spans = fixations(text, strength);
    let mut out = Vec::with_capacity(spans.len());
    let (mut byte, mut unit) = (0, 0);
    let mut advance = |to: usize| {
        unit += js::utf16_len(&text[byte..to]);
        byte = to;
        unit
    };
    for (start, end) in spans {
        let a = advance(start);
        let b = advance(end);
        out.push((a, b));
    }
    out
}

/// `unspaced.test(lang)`: CJK, South-East Asian, right-to-left and Indic
/// languages, where word beginnings don't apply or a weight change breaks
/// shaping: `/^(zh|ja|ko|th|…|ti)(-|$)/i`.
pub fn is_unspaced_language(lang: &str) -> bool {
    const LANGUAGES: &[&str] = &[
        "zh", "ja", "ko", "th", "lo", "km", "my", "bo", "ar", "fa", "ur", "ps", "he", "yi", "syr", "dv", "hi", "mr", "ne", "sa", "bn",
        "as", "pa", "gu", "or", "ta", "te", "kn", "ml", "si", "am", "ti",
    ];
    LANGUAGES.iter().any(|code| {
        lang.len() >= code.len()
            && lang.is_char_boundary(code.len())
            && lang[..code.len()].eq_ignore_ascii_case(code)
            && (lang.len() == code.len() || lang[code.len()..].starts_with('-'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Marks each fixation with brackets, for readable expectations.
    fn show(text: &str, strength: Strength) -> String {
        let mut out = String::new();
        let mut at = 0;
        for (start, end) in fixations(text, strength) {
            out.push_str(&format!("{}[{}]", &text[at..start], &text[start..end]));
            at = end;
        }
        out + &text[at..]
    }

    fn medium(text: &str) -> String {
        show(text, Strength::Medium)
    }

    /// tests/epub-bionic.test.ts
    #[test]
    fn emphasises_a_share_of_each_word_that_grows_with_its_length() {
        let table = |strength| [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 14].map(|n| prefix_length(strength, n));
        assert_eq!(table(Strength::Light), [0, 0, 0, 1, 1, 2, 2, 2, 2, 3, 3, 3]);
        assert_eq!(table(Strength::Medium), [0, 0, 1, 2, 2, 3, 3, 4, 4, 4, 5, 5]);
        assert_eq!(table(Strength::Strong), [0, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 7]);
        for strength in Strength::ALL {
            for n in 1..40 {
                assert!(prefix_length(strength, n) < n);
            }
        }
    }

    #[test]
    fn splits_words_at_hyphens_and_apostrophes_and_skips_punctuation() {
        assert_eq!(medium("A well-known reader, I think."), "A [we]ll-[kn]own [rea]der, I [th]ink.");
        assert_eq!(medium("Don't l'homme’s"), "[D]on't l'[ho]mme’s");
        assert_eq!(show("«Quoted»", Strength::Strong), "«[Quo]ted»");
    }

    #[test]
    fn leaves_numbers_links_addresses_and_acronyms_alone() {
        assert_eq!(
            medium("On 3rd May 2024 see https://example.com/page or ask me@example.com about NASA and UNESCO."),
            "On 3rd [M]ay 2024 [s]ee https://example.com/page or [a]sk me@example.com [ab]out NASA [a]nd [UNE]SCO."
        );
        assert_eq!(medium("www.example.org h2o"), "www.example.org h2o");
        assert_eq!(medium("ENCYCLOPAEDIA"), "[ENCYC]LOPAEDIA");
    }

    #[test]
    fn applies_to_latin_greek_and_cyrillic_keeping_accents_with_their_letters() {
        assert_eq!(medium("Καλημέρα κόσμε"), "[Καλη]μέρα [κό]σμε");
        assert_eq!(medium("Привет мир"), "[При]вет [м]ир");
        // A decomposed é stays whole; the soft hyphen joins one word.
        assert_eq!(medium("Ame\u{301}lie"), "[Ame\u{301}]lie");
        assert_eq!(medium("read\u{AD}ing"), "[rea]d\u{AD}ing");
        assert_eq!(medium("漢字かな交じり文 مرحبا بالعالم שלום"), "漢字かな交じり文 مرحبا بالعالم שלום");
    }

    #[test]
    fn utf16_offsets_and_languages() {
        assert_eq!(fixations_utf16("😀 Hello", Strength::Medium), [(3, 5)]);
        assert_eq!(fixations("😀 Hello", Strength::Medium), [(5, 7)]);
        assert!(is_unspaced_language("zh-Hant"));
        assert!(is_unspaced_language("AR"));
        assert!(!is_unspaced_language("zhx"));
        assert!(!is_unspaced_language("en"));
        assert_eq!(serde_json::to_string(&Strength::Strong).unwrap(), "\"strong\"");
    }
}

#[cfg(test)]
mod golden {
    use super::*;

    /// tests/data/bionic-golden.json: `fixations` run by Node over generated
    /// text mixing scripts, marks, letterlike symbols and non-words
    /// (tests/data/bionic-golden.mjs).
    #[test]
    fn matches_bionic_ts() {
        let cases: Vec<(String, String, Vec<(usize, usize)>)> =
            serde_json::from_str(include_str!("../tests/data/bionic-golden.json")).unwrap();
        let mut failures = Vec::new();
        for (text, strength, expected) in &cases {
            let actual = fixations_utf16(text, Strength::from_id(strength).unwrap());
            if &actual != expected {
                failures.push(format!("{text:?} {strength}: {actual:?}, expected {expected:?}"));
            }
        }
        assert!(failures.is_empty(), "{} of {} differ:\n{}", failures.len(), cases.len(), failures[..failures.len().min(20)].join("\n"));
    }
}
