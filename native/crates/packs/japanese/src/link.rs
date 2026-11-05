//! The linker for list imports: a row of a learner's list (a word, maybe its
//! reading, gloss and part of speech) to a JMdict entry and the senses it
//! teaches (docs/learn-language-courses.md → Senses). A sure link names the
//! senses its gloss matched; it never falls back to every sense of an
//! entry: a row that can't be narrowed is `Uncertain`, for the deck builder
//! to choose, or `NoMatch`.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::kana::{fold, has_kanji, is_kana_only, katakana_to_hiragana};
use crate::model::Entry;
use crate::pack::Pack;

/// One row of a list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ListRow {
    /// The word as the list writes it: kanji, kana, `(お)酒`, `確か(な)`,
    /// `あいさつ（を）する`, `〜度`.
    pub word: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading: Option<String>,
    /// The list's English: glosses separated by `;` or `|`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gloss: Option<String>,
    /// The list's part of speech, in any common spelling (`N`, `u-Vt`,
    /// `Adj(na)`, `い-adj`, `VN`, `ru`, `Adv`, `Phr`, …).
    #[serde(
        default,
        alias = "partOfSpeech",
        skip_serializing_if = "Option::is_none"
    )]
    pub part_of_speech: Option<String>,
}

/// A sense's score against the row's gloss (0 to 1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SenseScore {
    pub sense: usize,
    pub score: f32,
    pub gloss: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    /// JMdict id.
    pub id: String,
    /// The entry's form the row matched, and its reading.
    pub form: String,
    pub reading: String,
    /// Every sense with its score, in the entry's order.
    pub senses: Vec<SenseScore>,
    /// The senses the gloss picked (each gloss part's best sense, where it
    /// scored well enough).
    pub matched: Vec<usize>,
    /// How sure the link is (0 to 1): the form, the gloss and the part of speech together.
    pub confidence: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "kebab-case")]
pub enum Decision {
    /// One entry, the listed senses (from 0).
    Sure {
        id: String,
        senses: Vec<usize>,
        candidate: Candidate,
    },
    /// Candidates to choose from, best first (at most 8), and why none is sure.
    Uncertain {
        reason: Reason,
        candidates: Vec<Candidate>,
    },
    NoMatch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    /// The row has no gloss, and the entry has more than one sense (or there
    /// is more than one entry).
    NoGloss,
    /// The gloss matched every sense of a many-sense entry: possibly right,
    /// but never taken without a check (docs/learn-language-courses.md → Senses).
    EverySense,
    /// Another entry scored close.
    CloseCandidates,
    /// The gloss matched too little of any sense.
    WeakGloss,
    /// The form matched only loosely (a reading for a kanji, a kana spelling).
    WeakForm,
}

// Thresholds, tuned on Macklin's TOBIRA lists against remlang's links
// (November 5, 2026; PROVENANCE.md has the numbers).
/// A gloss part maps to a sense at this score or above.
const PART_MATCH: f32 = 0.5;
/// A sure link's gloss coverage (mean of its parts' best scores).
const SURE_COVERAGE: f32 = 0.5;
/// …and its lead over the next candidate's confidence.
const SURE_MARGIN: f32 = 0.12;
const SURE_FORM: f32 = 0.65;

const STOPWORDS: &[&str] = &[
    "to",
    "a",
    "an",
    "the",
    "one's",
    "ones",
    "someone",
    "someone's",
    "something",
    "sth",
    "sb",
    "oneself",
    "etc",
    "eg",
    "ie",
    "be",
    "of",
    "s",
    "or",
    "and",
];

/// Words of a gloss, normalised: lowercase, no parentheticals or brackets,
/// no "to", articles and fillers, plurals singular.
pub fn gloss_tokens(text: &str) -> Vec<String> {
    let mut clean = String::new();
    let mut depth = 0i32;
    for c in text.chars() {
        match c {
            '(' | '[' | '{' | '（' | '［' | '｛' => depth += 1,
            ')' | ']' | '}' | '）' | '］' | '｝' => depth = (depth - 1).max(0),
            _ if depth > 0 => {}
            c if c.is_alphanumeric() && c.is_ascii() => clean.push(c.to_ascii_lowercase()),
            '\'' | '’' => clean.push('\''),
            _ => clean.push(' '),
        }
    }
    // A gloss that is all parenthetical ("(time) passes" keeps "passes"; "(polite)" alone keeps its words).
    if clean.trim().is_empty() {
        clean = text
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    ' '
                }
            })
            .collect();
    }
    clean
        .split_whitespace()
        .map(|w| w.trim_matches('\''))
        .filter(|w| !w.is_empty() && !STOPWORDS.contains(w))
        .map(|w| number(w).unwrap_or_else(|| stem(w)))
        .collect()
}

/// Words inside a gloss's parentheses and brackets ("before [earlier in
/// time]" → earlier, time): notes, used only to break ties between senses.
pub fn note_tokens(text: &str) -> Vec<String> {
    let mut inner = String::new();
    let mut depth = 0i32;
    for c in text.chars() {
        match c {
            '(' | '[' | '{' | '（' | '［' | '｛' => {
                depth += 1;
                inner.push(' ');
            }
            ')' | ']' | '}' | '）' | '］' | '｝' => depth = (depth - 1).max(0),
            c if depth > 0 && c.is_ascii_alphanumeric() => inner.push(c.to_ascii_lowercase()),
            _ => inner.push(' '),
        }
    }
    const FILLERS: &[&str] = &[
        "thing", "things", "person", "people", "place", "animal", "event", "activity", "casual",
        "polite", "formal", "ex", "used", "with", "e", "g",
    ];
    inner
        .split_whitespace()
        .filter(|w| !STOPWORDS.contains(w) && !FILLERS.contains(w) && !LIGHT.contains(w))
        .map(|w| number(w).unwrap_or_else(|| stem(w)))
        .collect()
}

/// Numbers and ordinals as one spelling: "2nd", "second" → "2th"; "two", "2" → "2".
fn number(w: &str) -> Option<String> {
    const CARDINAL: &[&str] = &[
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
        "twenty",
    ];
    const ORDINAL: &[&str] = &[
        "zeroth",
        "first",
        "second",
        "third",
        "fourth",
        "fifth",
        "sixth",
        "seventh",
        "eighth",
        "ninth",
        "tenth",
        "eleventh",
        "twelfth",
        "thirteenth",
        "fourteenth",
        "fifteenth",
        "sixteenth",
        "seventeenth",
        "eighteenth",
        "nineteenth",
        "twentieth",
    ];
    if let Some(n) = CARDINAL.iter().position(|c| *c == w) {
        return Some(n.to_string());
    }
    if let Some(n) = ORDINAL.iter().position(|c| *c == w) {
        return Some(format!("{n}th"));
    }
    if w == "thirty" {
        return Some("30".into());
    }
    if w == "thirtieth" {
        return Some("30th".into());
    }
    let digits: String = w.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    let rest = &w[digits.len()..];
    match rest {
        "" => Some(digits),
        "st" | "nd" | "rd" | "th" => Some(format!("{digits}th")),
        _ => None,
    }
}

/// Words that say little alone ("put on" and "decide on" share only "on").
const LIGHT: &[&str] = &[
    "on", "in", "at", "for", "with", "up", "out", "off", "as", "into", "about", "by", "from",
    "over", "down", "away", "back", "around", "through", "not", "very", "much", "some", "any",
    "it", "is", "do", "get", "make", "have", "go",
];

fn weight(w: &str) -> f32 {
    if LIGHT.contains(&w) { 0.3 } else { 1.0 }
}

/// A part of a list's gloss: its words and its notes.
#[derive(Clone, Debug, PartialEq)]
pub struct GlossPart {
    pub words: Vec<String>,
    pub notes: Vec<String>,
}

/// A light stemmer, the same on both sides: plurals, -ing, -ed, -ly,
/// -ness, -ment, -ity, -ty, then a final e or y ("safety" and "safe" are
/// both "saf", "driving" and "drive" "driv").
pub fn stem(word: &str) -> String {
    let mut w = word.to_string();
    let ends = |w: &str, suffix: &str, min_stem: usize| {
        w.len() >= suffix.len() + min_stem && w.ends_with(suffix)
    };
    // Plurals and third persons.
    if ["sses", "shes", "ches", "xes", "zes"]
        .iter()
        .any(|e| ends(&w, e, 1))
    {
        w.truncate(w.len() - 2);
    } else if ends(&w, "ies", 2) {
        w.truncate(w.len() - 3);
        w.push('y');
    } else if ends(&w, "s", 3) && !w.ends_with("ss") && !w.ends_with("us") && !w.ends_with("is") {
        w.truncate(w.len() - 1);
    }
    // One derivational or inflectional ending.
    if ends(&w, "ied", 2) {
        w.truncate(w.len() - 3);
        w.push('y');
    } else {
        for (suffix, min_stem) in [
            ("ness", 3),
            ("ment", 3),
            ("ity", 3),
            ("ty", 4),
            ("ing", 3),
            ("ed", 3),
            ("ly", 3),
        ] {
            if ends(&w, suffix, min_stem) && !(suffix == "ed" && w.ends_with("eed")) {
                w.truncate(w.len() - suffix.len());
                break;
            }
        }
    }
    if w.len() > 3 && (w.ends_with('e') || w.ends_with('y')) {
        w.truncate(w.len() - 1);
    }
    w
}

/// The parts of a list's gloss: split on `;`, `|`, `／` and numbered items.
pub fn gloss_parts(gloss: &str) -> Vec<GlossPart> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut current = String::new();
    for c in gloss.chars() {
        match c {
            '(' | '[' | '（' | '［' => {
                depth += 1;
                current.push(c);
            }
            ')' | ']' | '）' | '］' => {
                depth = (depth - 1).max(0);
                current.push(c);
            }
            ';' | '；' | '|' if depth == 0 => parts.push(std::mem::take(&mut current)),
            c => current.push(c),
        }
    }
    parts.push(current);
    parts
        .into_iter()
        .map(|p| GlossPart {
            words: gloss_tokens(&p),
            notes: note_tokens(&p),
        })
        .filter(|t| !t.words.is_empty())
        .collect()
}

/// Dice overlap, words weighted (`LIGHT` words count 0.3).
fn dice(a: &[String], b: &[String]) -> f32 {
    let sa: HashSet<&String> = a.iter().collect();
    let sb: HashSet<&String> = b.iter().collect();
    let total: f32 =
        sa.iter().map(|w| weight(w)).sum::<f32>() + sb.iter().map(|w| weight(w)).sum::<f32>();
    if total == 0.0 {
        return 0.0;
    }
    2.0 * sa.intersection(&sb).map(|w| weight(w)).sum::<f32>() / total
}

/// How much of the part's (weighted) words the gloss has.
fn containment(part: &[String], gloss: &[String]) -> f32 {
    let sp: HashSet<&String> = part.iter().collect();
    let sg: HashSet<&String> = gloss.iter().collect();
    let total: f32 = sp.iter().map(|w| weight(w)).sum();
    if total == 0.0 {
        return 0.0;
    }
    sp.intersection(&sg).map(|w| weight(w)).sum::<f32>() / total
}

/// A gloss part against one sense: the best of its glosses (equal words
/// 1.0, else the Dice overlap), or the part found whole inside the sense's
/// wording (0.8 × containment, so "put on" scores in "to put on (a tie); to wear").
fn part_score(part: &[String], sense_glosses: &[Vec<String>]) -> f32 {
    let mut best = 0f32;
    let all: Vec<String> = sense_glosses.iter().flatten().cloned().collect();
    for g in sense_glosses {
        let s = if g == part {
            1.0
        } else {
            dice(part, g).max(0.85 * containment(part, g) * containment(g, part).max(0.6))
        };
        best = best.max(s);
    }
    best.max(0.8 * containment(part, &all) * if part.len() == 1 { 0.85 } else { 1.0 })
}

/// JMdict part-of-speech prefixes a list's spelling means.
pub fn pos_hint(pos: &str) -> Vec<&'static str> {
    let p = pos.trim().to_lowercase().replace([' ', '.'], "");
    if p.is_empty() {
        return Vec::new();
    }
    let has = |s: &str| p.contains(s);
    if p == "vn" || has("suru") {
        return vec!["vs", "n"];
    }
    if has("adj(i)") || has("i-adj") || has("い-adj") || has("adj-i") || p == "i" || has("い形")
    {
        return vec!["adj-i"];
    }
    if has("adj(na)") || has("na-adj") || has("な-adj") || has("adj-na") || p == "na" || has("な形")
    {
        return vec!["adj-na"];
    }
    if has("adj(no)") || has("adj-no") {
        return vec!["adj-no", "n"];
    }
    if p == "u"
        || p == "ru"
        || p.starts_with("irr")
        || has("-v")
        || p.starts_with('v')
        || has("verb")
        || p == "動詞"
    {
        return vec!["v"];
    }
    if p.starts_with("adv") || has("adverb") {
        return vec!["adv"];
    }
    if p == "n" || p.starts_with("noun") || p == "名詞" || p == "an" {
        return vec!["n"];
    }
    if p.starts_with("phr") || p.starts_with("exp") {
        return vec!["exp"];
    }
    if p.starts_with("suf") {
        return vec!["suf", "n-suf", "ctr"];
    }
    if p.starts_with("pref") {
        return vec!["pref", "n-pref"];
    }
    if p.starts_with("ctr") || has("counter") {
        return vec!["ctr", "suf"];
    }
    if p.starts_with("int") {
        return vec!["int"];
    }
    if p.starts_with("conj") {
        return vec!["conj"];
    }
    if p.starts_with("prt") || has("particle") {
        return vec!["prt"];
    }
    if p.starts_with("dem") || p == "pn" || has("pronoun") {
        return vec!["pn", "adj-pn"];
    }
    Vec::new()
}

fn pos_matches(hint: &[&str], sense_pos: &[String]) -> bool {
    sense_pos.iter().any(|p| {
        hint.iter().any(|h| {
            if *h == "n" {
                p == "n" || p.starts_with("n-")
            } else {
                p.starts_with(h)
            }
        })
    })
}

/// Ways to read a list's word: `(お)酒` as お酒 and 酒, `確か(な)` as 確かな
/// and 確か, `あいさつ（を）する` as あいさつをする, あいさつする and あいさつ
/// (a する verb), `〜度` as 度. Each with the part of speech its form implies.
pub fn word_variants(word: &str) -> Vec<(String, Option<&'static str>)> {
    let mut out: Vec<(String, Option<&'static str>)> = Vec::new();
    let mut push = |s: String, hint: Option<&'static str>| {
        let s = s.trim().to_string();
        if !s.is_empty() && !out.iter().any(|(x, _)| *x == s) {
            out.push((s, hint));
        }
    };
    // Brackets are notes ("あまり[+ negative]"); "Noun", "Verb" are slots ("あのNoun").
    let mut word: String = {
        let mut out = String::new();
        let mut depth = 0;
        for c in word.chars() {
            match c {
                '[' | '［' => depth += 1,
                ']' | '］' => depth = (depth - 1i32).max(0),
                c if depth == 0 => out.push(c),
                _ => {}
            }
        }
        out
    };
    if !word.is_ascii() {
        for slot in ["Noun", "Verb", "Adj", "NOUN", "VERB"] {
            word = word.replace(slot, "");
        }
    }
    let mut inner_variants = Vec::new();
    for alt in word
        .split(['/', '／', '・'])
        .filter(|a| !a.trim().is_empty())
    {
        let alt = alt
            .trim()
            .trim_matches(|c| matches!(c, '〜' | '~' | '～' | '…' | '＊' | '*'))
            .trim();
        let mut without = String::new();
        let mut with = String::new();
        let mut depth = 0;
        for c in alt.chars() {
            match c {
                '(' | '（' => depth += 1,
                ')' | '）' => depth = (depth - 1i32).max(0),
                c => {
                    with.push(c);
                    if depth == 0 {
                        without.push(c);
                    }
                }
            }
        }
        // What the parentheses hold, on its own: ATM（エーティーエム）.
        if let (Some(a), Some(b)) = (alt.find(['(', '（']), alt.rfind([')', '）'])) {
            let open_len = alt[a..].chars().next().map(char::len_utf8).unwrap_or(1);
            if b > a + open_len {
                inner_variants.push(alt[a + open_len..b].to_string());
            }
        }
        let with = with.replace("スル", "する");
        let without = without.replace("スル", "する");
        push(with.clone(), None);
        push(without.clone(), None);
        for v in [with, without] {
            if let Some(base) = v
                .strip_suffix("をする")
                .or_else(|| v.strip_suffix("する"))
                .filter(|b| !b.is_empty())
            {
                push(base.to_string(), Some("vs"));
            }
            if let Some(base) = v
                .strip_suffix('な')
                .filter(|b| has_kanji(b) || b.chars().count() >= 2)
            {
                push(base.to_string(), Some("adj-na"));
            }
        }
    }
    // An inner part that is a whole word itself (a reading in parentheses), last.
    for inner in inner_variants {
        if inner.chars().count() >= 2 {
            push(inner, None);
        }
    }
    out
}

/// The entry's kana that go with a kanji form.
fn readings_for(entry: &Entry, form: &str) -> Vec<String> {
    if entry.kanji.iter().any(|k| k.text == form) {
        entry.readings_of(form).into_iter().map(fold).collect()
    } else {
        vec![fold(form)]
    }
}

impl Pack {
    /// Links one list row (see the module).
    pub fn link(&self, row: &ListRow) -> Decision {
        let words = word_variants(&row.word);
        let readings: Vec<String> = row
            .reading
            .as_deref()
            .map(word_variants)
            .unwrap_or_default()
            .into_iter()
            .map(|(r, _)| fold(&katakana_to_hiragana(&r)))
            .collect();
        let row_is_kana = is_kana_only(
            &row.word
                .chars()
                .filter(|c| !matches!(c, '(' | ')' | '（' | '）' | '〜' | '~'))
                .collect::<String>(),
        );

        // Candidates: ordinal → (form score, matched form, its reading, variant's
        // POS hint, every form of it the row named).
        type Found = BTreeMap<u32, (f32, String, String, Option<&'static str>, Vec<String>)>;
        let mut found: Found = BTreeMap::new();
        fn consider(
            found: &mut Found,
            ordinal: u32,
            score: f32,
            form: String,
            reading: String,
            hint: Option<&'static str>,
        ) {
            let e = found.entry(ordinal).or_insert((
                0.0,
                String::new(),
                String::new(),
                None,
                Vec::new(),
            ));
            if !e.4.contains(&form) {
                e.4.push(form.clone());
            }
            if score > e.0 {
                (e.0, e.1, e.2, e.3) = (score, form, reading, hint);
            }
        }
        for (i, (variant, hint)) in words.iter().enumerate() {
            // Later variants (a part left out) are a little less sure.
            let variant_penalty = if i == 0 { 1.0 } else { 0.85 };
            let key = fold(variant);
            for ordinal in self.ordinals_for_key(&key) {
                let Some(entry) = self.entry_at(ordinal) else {
                    continue;
                };
                let kanji_form = entry
                    .kanji
                    .iter()
                    .find(|k| fold(&k.text) == key)
                    .map(|k| k.text.clone());
                let score = match &kanji_form {
                    Some(form) => {
                        let rs = readings_for(&entry, form);
                        if readings.is_empty() {
                            0.9
                        } else if readings.iter().any(|r| rs.contains(r)) {
                            1.0
                        } else {
                            0.3
                        }
                    }
                    None => {
                        // A kana match: sure when the entry is written in kana.
                        let usually_kana = entry.kanji.is_empty()
                            || entry.sense.iter().any(|s| s.misc.iter().any(|m| m == "uk"));
                        let reading_ok = readings.is_empty() || readings.contains(&key);
                        let base = if usually_kana {
                            0.95
                        } else if row_is_kana {
                            0.8
                        } else {
                            0.6
                        };
                        if reading_ok { base } else { base * 0.5 }
                    }
                };
                let form = kanji_form.clone().unwrap_or_else(|| {
                    entry
                        .kana
                        .iter()
                        .find(|k| fold(&k.text) == key)
                        .map(|k| k.text.clone())
                        .unwrap_or_default()
                });
                let reading = match &kanji_form {
                    Some(f) => readings
                        .iter()
                        .find(|r| readings_for(&entry, f).contains(r))
                        .cloned()
                        .unwrap_or_else(|| {
                            entry
                                .readings_of(f)
                                .first()
                                .map(|s| s.to_string())
                                .unwrap_or_default()
                        }),
                    None => form.clone(),
                };
                consider(
                    &mut found,
                    ordinal,
                    score * variant_penalty,
                    form,
                    reading,
                    *hint,
                );
            }
        }
        // The word's kanji not found (a variant spelling): try its reading.
        let none_found = found.is_empty();
        if none_found && has_kanji(&row.word) {
            for r in &readings {
                for ordinal in self.ordinals_for_key(r) {
                    consider(&mut found, ordinal, 0.4, r.clone(), r.clone(), None);
                }
            }
        }
        if found.is_empty() {
            return Decision::NoMatch;
        }

        let parts = row.gloss.as_deref().map(gloss_parts).unwrap_or_default();
        let row_hint = row
            .part_of_speech
            .as_deref()
            .map(pos_hint)
            .unwrap_or_default();
        // (candidate, gloss coverage, sense count, form score)
        let mut candidates: Vec<(Candidate, f32, usize, f32)> = Vec::new();
        for (ordinal, (form_score, form, reading, variant_hint, forms)) in found {
            let Some(entry) = self.entry_at(ordinal) else {
                continue;
            };
            let sense_tokens: Vec<Vec<Vec<String>>> = entry
                .sense
                .iter()
                .map(|s| s.gloss.iter().map(|g| gloss_tokens(&g.text)).collect())
                .collect();
            // Senses that don't apply to the matched form are left out.
            let applies: Vec<bool> = entry
                .sense
                .iter()
                .map(|s| {
                    let k = s.applies_to_kanji.is_empty()
                        || s.applies_to_kanji
                            .iter()
                            .any(|a| a == "*" || forms.contains(a))
                        || !forms
                            .iter()
                            .any(|f| entry.kanji.iter().any(|k| k.text == *f));
                    let r = s.applies_to_kana.is_empty()
                        || s.applies_to_kana
                            .iter()
                            .any(|a| a == "*" || fold(a) == fold(&reading));
                    k && r
                })
                .collect();
            let mut scores = vec![0f32; entry.sense.len()];
            let mut matched = Vec::new();
            let mut coverage = 0f32;
            for part in &parts {
                let mut best = (0f32, usize::MAX, 0f32);
                for (i, toks) in sense_tokens.iter().enumerate() {
                    if !applies[i] {
                        continue;
                    }
                    let s = part_score(&part.words, toks);
                    scores[i] = scores[i].max(s);
                    // Notes break ties; then earlier senses win.
                    let all: Vec<String> = toks.iter().flatten().cloned().collect();
                    let ranked = s + 0.05 * containment(&part.notes, &all);
                    if ranked > best.2 + 1e-6 {
                        best = (s, i, ranked);
                    }
                }
                coverage += best.0;
                if best.0 >= PART_MATCH && !matched.contains(&best.1) {
                    matched.push(best.1);
                }
            }
            matched.sort_unstable();
            let coverage = if parts.is_empty() {
                0.0
            } else {
                coverage / parts.len() as f32
            };
            // Part of speech: the list's, else the form's (a する or な variant).
            let hint: Vec<&str> = if !row_hint.is_empty() {
                row_hint.clone()
            } else {
                variant_hint.map(|h| vec![h]).unwrap_or_default()
            };
            let pos_factor = if hint.is_empty() {
                1.0
            } else {
                let senses: Vec<usize> = if matched.is_empty() {
                    (0..entry.sense.len()).collect()
                } else {
                    matched.clone()
                };
                if senses
                    .iter()
                    .any(|&i| pos_matches(&hint, &entry.sense[i].part_of_speech))
                {
                    1.0
                } else {
                    0.8
                }
            };
            let prior = if entry.is_common() { 1.0 } else { 0.95 };
            let gloss_part = if parts.is_empty() {
                0.6
            } else {
                0.35 + 0.65 * coverage
            };
            let confidence = (form_score * gloss_part * pos_factor * prior).clamp(0.0, 1.0);
            let senses = entry
                .sense
                .iter()
                .enumerate()
                .map(|(i, s)| SenseScore {
                    sense: i,
                    score: (scores[i] * 100.0).round() / 100.0,
                    gloss: s.gloss_text(),
                })
                .collect();
            candidates.push((
                Candidate {
                    id: entry.id.clone(),
                    form,
                    reading,
                    senses,
                    matched,
                    confidence: (confidence * 1000.0).round() / 1000.0,
                },
                coverage,
                entry.sense.len(),
                form_score,
            ));
        }
        candidates.sort_by(|a, b| {
            b.0.confidence
                .total_cmp(&a.0.confidence)
                .then_with(|| a.0.id.len().cmp(&b.0.id.len()))
        });

        let (best, coverage, sense_count, form_score) = candidates[0].clone();
        let second = candidates.get(1).map(|c| c.0.confidence).unwrap_or(0.0);
        let ahead = candidates.len() == 1 || best.confidence - second >= SURE_MARGIN;
        let every_sense = sense_count > 1 && best.matched.len() == sense_count;
        let reason = if parts.is_empty() {
            // No gloss to check a sense against: only a lone single-sense entry is sure.
            if candidates.len() == 1 && sense_count == 1 && form_score >= SURE_FORM {
                None
            } else {
                Some(Reason::NoGloss)
            }
        } else if form_score < SURE_FORM {
            Some(Reason::WeakForm)
        } else if coverage < SURE_COVERAGE || best.matched.is_empty() {
            Some(Reason::WeakGloss)
        } else if !ahead {
            Some(Reason::CloseCandidates)
        } else if every_sense {
            // Never every sense of a many-sense entry.
            Some(Reason::EverySense)
        } else {
            None
        };
        if reason.is_none() {
            let senses = if parts.is_empty() {
                vec![0]
            } else {
                best.matched.clone()
            };
            return Decision::Sure {
                id: best.id.clone(),
                senses,
                candidate: best,
            };
        }
        Decision::Uncertain {
            reason: reason.expect("not sure"),
            candidates: candidates.into_iter().take(8).map(|c| c.0).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gloss_tokens_drop_fillers_and_parentheticals() {
        assert_eq!(gloss_tokens("to eat"), vec!["eat"]);
        assert_eq!(gloss_tokens("to put on (a tie)"), vec!["put", "on"]);
        assert_eq!(gloss_tokens("to greet [person に]"), vec!["greet"]);
        assert_eq!(gloss_tokens("(time) passes"), vec!["pass"]);
        assert_eq!(gloss_tokens("the cities"), gloss_tokens("city"));
        assert_eq!(gloss_tokens("greetings"), gloss_tokens("to greet"));
        assert_eq!(gloss_tokens("safety"), gloss_tokens("safe"));
        assert_eq!(gloss_tokens("driving"), gloss_tokens("to drive"));
        assert_eq!(gloss_tokens("security"), gloss_tokens("secure"));
        assert_eq!(gloss_tokens("quickly"), gloss_tokens("quick"));
        let words: Vec<Vec<String>> = gloss_parts("to eat; to live on | food")
            .into_iter()
            .map(|p| p.words)
            .collect();
        assert_eq!(words, vec![vec!["eat"], vec!["liv", "on"], vec!["food"]]);
        let place = gloss_parts("a place (town; city)");
        assert_eq!(place[0].words, gloss_tokens("place"));
        assert_eq!(
            place[0].notes,
            [gloss_tokens("town"), gloss_tokens("city")].concat()
        );
        assert_eq!(
            note_tokens("before [earlier in time]"),
            [gloss_tokens("earlier"), gloss_tokens("time")].concat()
        );
        assert_eq!(gloss_tokens("2nd day"), gloss_tokens("second day"));
        assert_eq!(gloss_tokens("two days"), gloss_tokens("2 days"));
        assert!(dice(&gloss_tokens("put on"), &gloss_tokens("decide on")) < 0.5);
    }

    #[test]
    fn word_variants_cover_list_spellings() {
        let v: Vec<String> = word_variants("(お)酒")
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        assert_eq!(v, vec!["お酒", "酒"]);
        let v = word_variants("あいさつ（を）する");
        assert!(v.contains(&("あいさつ".to_string(), Some("vs"))));
        let v: Vec<String> = word_variants("確か(な)")
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        assert!(v.contains(&"確か".to_string()));
        let v: Vec<String> = word_variants("〜度").into_iter().map(|(s, _)| s).collect();
        assert_eq!(v, vec!["度"]);
        let v: Vec<String> = word_variants("参加スル")
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        assert!(v.contains(&"参加".to_string()));
    }

    #[test]
    fn pos_hints() {
        assert_eq!(pos_hint("u-Vt"), vec!["v"]);
        assert_eq!(pos_hint("ru"), vec!["v"]);
        assert_eq!(pos_hint("Adj(na)"), vec!["adj-na"]);
        assert_eq!(pos_hint("Adj(i)"), vec!["adj-i"]);
        assert_eq!(pos_hint("VN"), vec!["vs", "n"]);
        assert_eq!(pos_hint("N"), vec!["n"]);
        assert!(pos_hint("").is_empty());
    }
}
