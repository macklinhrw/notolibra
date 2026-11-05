//! Pitch accent: patterns and levels for the renderers, and the pack
//! builder's merge of UniDic and Kanjium accents into JMdict entries, ported
//! from remlang's `scripts/seed/languages/ja/pitchAccent.ts` (its hardening
//! of April 12, 2026: lemma, script and part-of-speech checks on UniDic rows;
//! Kanjium unchanged and used only for entries UniDic doesn't cover).
//!
//! Two deliberate differences from remlang, both fixes:
//! - UniDic's CSV is read as CSV: a multi-accent field is quoted (`"0,2"`),
//!   which remlang's `split(",")` broke, losing ~150,000 rows' accents.
//! - Kanjium accents written with a part of speech (`(名)3`) keep their
//!   number; a Kanjium row with no reading uses its form when that is kana.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::kana::{is_kana_only, katakana_to_hiragana, mora_count};
use crate::model::Entry;

/// The four accent patterns of standard Japanese.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PitchPattern {
    /// No drop: low then high, the next particle high too (0).
    Heiban,
    /// Drop after the first mora (1).
    Atamadaka,
    /// Drop inside the word (2 to morae − 1).
    Nakadaka,
    /// Drop after the last mora: the next particle is low (morae).
    Odaka,
}

/// The pattern of a drop position in a word of `morae` morae (remlang's
/// `classifyAccentPattern`). None when the drop is past the word.
pub fn pitch_pattern(drop: u8, morae: usize) -> Option<PitchPattern> {
    let drop = drop as usize;
    if drop == 0 {
        return Some(PitchPattern::Heiban);
    }
    if morae == 0 {
        return None;
    }
    if drop == 1 {
        Some(PitchPattern::Atamadaka)
    } else if drop == morae {
        Some(PitchPattern::Odaka)
    } else if drop > 1 && drop < morae {
        Some(PitchPattern::Nakadaka)
    } else {
        None
    }
}

/// High (true) or low for each mora and then a following particle
/// (`morae + 1` values), for the pitch graph: the first mora is low unless
/// the drop is after it; morae after the drop are low.
pub fn pitch_levels(drop: u8, morae: usize) -> Vec<bool> {
    let drop = drop as usize;
    (0..=morae)
        .map(|i| {
            if drop == 1 {
                i == 0
            } else if i == 0 {
                false
            } else {
                drop == 0 || i < drop
            }
        })
        .collect()
}

// The merge.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MatchType {
    FormReading,
    LemmaFormReading,
    ReadingReading,
    CanonicalFormReading,
    LemmaCanonicalFormReading,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PosClass {
    Verb,
    Adjective,
    Adverb,
    Interjection,
    Pronoun,
    Counter,
    Numeral,
    NounGeneral,
    NounProper,
    SuffixPrefixAuxiliary,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Rejection {
    Lemma,
    Script,
    Pos,
}

/// A merged accent row, as remlang's `JaPitchAccentInsert`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PitchRow {
    pub entry_id: String,
    pub surface_form: String,
    /// Hiragana.
    pub reading: String,
    /// Hiragana (from katakana, ー kept).
    pub pronunciation: String,
    pub accent_number: u8,
    pub accent_order: u8,
    pub accent_pattern: Option<PitchPattern>,
    pub raw_accent_type: String,
    pub mora_count: u8,
    pub source_pos_class: Option<PosClass>,
    pub source_lexeme_id: Option<String>,
    pub source_lemma_id: Option<String>,
    pub source_line: u32,
    pub match_type: MatchType,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportStats {
    pub total_source_rows: u32,
    pub rows_without_accent: u32,
    pub rows_without_headword: u32,
    pub rows_with_accent: u32,
    pub matched_rows: u32,
    pub matched_variants: u32,
    pub duplicate_variants_skipped: u32,
    pub invalid_accent_rows: u32,
    pub no_candidate_rows: u32,
    pub skipped_covered_entry_rows: u32,
    pub ambiguous_form_reading_rows: u32,
    pub ambiguous_reading_rows: u32,
    pub ambiguous_canonical_rows: u32,
    pub rejected_lemma_mismatch_rows: u32,
    pub rejected_script_mismatch_rows: u32,
    pub rejected_pos_mismatch_rows: u32,
    pub rejected_ambiguous_compatible_rows: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Import {
    pub rows: Vec<PitchRow>,
    pub stats: ImportStats,
}

struct IndexEntry {
    forms: HashSet<String>,
    kana_forms: HashSet<String>,
    pos_classes: HashSet<PosClass>,
    allows_proper_noun: bool,
}

/// remlang's `JaEntryPitchAccentIndex`.
pub struct EntryIndex {
    by_form_reading: HashMap<(String, String), BTreeSet<String>>,
    by_reading_reading: HashMap<(String, String), BTreeSet<String>>,
    by_canonical_form_reading: HashMap<(String, String), BTreeSet<String>>,
    by_entry_id: HashMap<String, IndexEntry>,
}

fn normalize_kana(value: &str) -> Option<String> {
    if value.is_empty() || value == "*" {
        None
    } else {
        Some(katakana_to_hiragana(value))
    }
}

fn normalize_form(value: &str) -> Option<String> {
    if value.is_empty() || value == "*" {
        return None;
    }
    let n: String = value.nfc().collect::<String>().trim().to_string();
    if n.is_empty() { None } else { Some(n) }
}

const PROPER_NOUN_MISC: &[&str] = &[
    "person",
    "surname",
    "given",
    "place",
    "company",
    "organization",
    "product",
    "group",
    "ship",
    "work",
];

fn jmdict_pos_class(value: &str) -> Option<PosClass> {
    let n = value.trim().to_lowercase();
    Some(match n.as_str() {
        "ctr" => PosClass::Counter,
        "num" => PosClass::Numeral,
        "pn" => PosClass::Pronoun,
        "int" => PosClass::Interjection,
        "adv" | "adv-to" => PosClass::Adverb,
        _ if n.starts_with("adj") => PosClass::Adjective,
        _ if n.starts_with('v') => PosClass::Verb,
        "pref" | "suf" | "n-suf" | "n-pref" => PosClass::SuffixPrefixAuxiliary,
        _ if n.starts_with("aux") => PosClass::SuffixPrefixAuxiliary,
        _ if n.starts_with('n') => PosClass::NounGeneral,
        _ => return None,
    })
}

fn unidic_pos_class(pos1: &str, pos2: &str) -> PosClass {
    match pos1 {
        "動詞" => PosClass::Verb,
        "形容詞" => PosClass::Adjective,
        "副詞" => PosClass::Adverb,
        "感動詞" => PosClass::Interjection,
        "代名詞" => PosClass::Pronoun,
        "接頭辞" | "接尾辞" | "助動詞" => PosClass::SuffixPrefixAuxiliary,
        "名詞" if pos2 == "固有名詞" => PosClass::NounProper,
        "名詞" if pos2 == "数詞" => PosClass::Numeral,
        "名詞" => PosClass::NounGeneral,
        _ => PosClass::Other,
    }
}

fn add(map: &mut HashMap<(String, String), BTreeSet<String>>, form: &str, reading: &str, id: &str) {
    if form.is_empty() {
        return;
    }
    map.entry((form.to_string(), reading.to_string()))
        .or_default()
        .insert(id.to_string());
}

impl EntryIndex {
    pub fn new(words: &[Entry]) -> Self {
        let mut index = EntryIndex {
            by_form_reading: HashMap::new(),
            by_reading_reading: HashMap::new(),
            by_canonical_form_reading: HashMap::new(),
            by_entry_id: HashMap::new(),
        };
        for word in words {
            let id = word.id.as_str();
            let first_kana = word.kana.first().map(|k| k.text.as_str());
            let canonical = word.kanji.first().map(|k| k.text.as_str()).or(first_kana);
            let mut forms = HashSet::new();
            let mut kana_forms = HashSet::new();
            let mut add_form = |value: &str| {
                if let Some(n) = normalize_form(value) {
                    if is_kana_only(&n)
                        && let Some(k) = normalize_kana(&n)
                    {
                        kana_forms.insert(k);
                    }
                    forms.insert(n);
                }
            };
            if let Some(c) = canonical {
                add_form(c);
            }
            word.kanji.iter().for_each(|k| add_form(&k.text));
            word.kana.iter().for_each(|k| add_form(&k.text));
            let mut pos_classes = HashSet::new();
            let mut allows_proper_noun = false;
            for sense in &word.sense {
                for pos in &sense.part_of_speech {
                    if let Some(class) = jmdict_pos_class(pos) {
                        pos_classes.insert(class);
                    }
                }
                if sense
                    .misc
                    .iter()
                    .any(|m| PROPER_NOUN_MISC.contains(&m.as_str()))
                {
                    allows_proper_noun = true;
                }
            }
            if pos_classes.is_empty() {
                pos_classes.insert(PosClass::NounGeneral);
            }
            index.by_entry_id.insert(
                id.to_string(),
                IndexEntry {
                    forms,
                    kana_forms,
                    pos_classes,
                    allows_proper_noun,
                },
            );
            if let (Some(c), Some(k)) = (canonical, first_kana) {
                add(&mut index.by_canonical_form_reading, c, k, id);
            }
            for kana in &word.kana {
                let reading = kana.text.as_str();
                add(&mut index.by_reading_reading, reading, reading, id);
                let all = kana.applies_to_kanji.is_empty()
                    || kana.applies_to_kanji.iter().any(|a| a == "*");
                for kanji in &word.kanji {
                    if all || kana.applies_to_kanji.contains(&kanji.text) {
                        add(&mut index.by_form_reading, &kanji.text, reading, id);
                    }
                }
            }
        }
        index
    }
}

/// (matched, used kana normalization)
fn matches_orthography(value: Option<&str>, entry: &IndexEntry) -> (bool, bool) {
    let Some(n) = value.and_then(normalize_form) else {
        return (false, false);
    };
    if entry.forms.contains(&n) {
        return (true, false);
    }
    if is_kana_only(&n)
        && let Some(k) = normalize_kana(&n)
        && entry.kana_forms.contains(&k)
    {
        return (true, true);
    }
    (false, false)
}

fn pos_compatible(class: PosClass, entry: &IndexEntry) -> bool {
    match class {
        PosClass::NounProper => entry.allows_proper_noun,
        PosClass::Other | PosClass::SuffixPrefixAuxiliary => true,
        PosClass::NounGeneral => {
            entry.pos_classes.contains(&PosClass::NounGeneral)
                || entry.pos_classes.contains(&PosClass::Numeral)
        }
        c => entry.pos_classes.contains(&c),
    }
}

struct Row<'a> {
    surface_form: &'a str,
    reading: &'a str,
    lemma: Option<&'a str>,
    pos1: &'a str,
    pos2: &'a str,
}

fn rejections(row: &Row, entry: &IndexEntry) -> BTreeSet<Rejection> {
    let mut reasons = BTreeSet::new();
    let lemma = matches_orthography(row.lemma, entry);
    let surface = matches_orthography(Some(row.surface_form), entry);
    let distinct_lemma = row
        .lemma
        .is_some_and(|l| !l.is_empty() && l != row.surface_form && l != row.reading);
    let compatible = lemma.0 || (!distinct_lemma && surface.0);
    if !compatible {
        if lemma.1 || surface.1 {
            reasons.insert(Rejection::Script);
        } else {
            reasons.insert(Rejection::Lemma);
        }
    }
    if !pos_compatible(unidic_pos_class(row.pos1, row.pos2), entry) {
        reasons.insert(Rejection::Pos);
    }
    reasons
}

#[derive(Clone, Copy, PartialEq)]
enum Bucket {
    FormReading,
    ReadingReading,
    Canonical,
}

/// remlang's `resolveDeterministicMatch`.
fn resolve(
    row: &Row,
    index: &EntryIndex,
    stats: &mut ImportStats,
    validate: bool,
) -> Option<(String, MatchType)> {
    let key = |form: &str| (form.to_string(), row.reading.to_string());
    let distinct_lemma = row.lemma.filter(|l| *l != row.surface_form);
    let mut strategies: Vec<(MatchType, Bucket, Option<&BTreeSet<String>>)> = vec![(
        MatchType::FormReading,
        Bucket::FormReading,
        index.by_form_reading.get(&key(row.surface_form)),
    )];
    if let Some(l) = distinct_lemma {
        strategies.push((
            MatchType::LemmaFormReading,
            Bucket::FormReading,
            index.by_form_reading.get(&key(l)),
        ));
    }
    strategies.push((
        MatchType::CanonicalFormReading,
        Bucket::Canonical,
        index.by_canonical_form_reading.get(&key(row.surface_form)),
    ));
    if let Some(l) = distinct_lemma {
        strategies.push((
            MatchType::LemmaCanonicalFormReading,
            Bucket::Canonical,
            index.by_canonical_form_reading.get(&key(l)),
        ));
    }
    if row
        .lemma
        .is_none_or(|l| l == row.reading || l == row.surface_form)
    {
        strategies.push((
            MatchType::ReadingReading,
            Bucket::ReadingReading,
            index.by_reading_reading.get(&key(row.surface_form)),
        ));
    }
    let mut found_any = false;
    let mut reasons = BTreeSet::new();
    for (match_type, bucket, candidates) in strategies {
        let Some(candidates) = candidates.filter(|c| !c.is_empty()) else {
            continue;
        };
        found_any = true;
        if candidates.len() > 1 {
            match bucket {
                Bucket::FormReading => stats.ambiguous_form_reading_rows += 1,
                Bucket::ReadingReading => stats.ambiguous_reading_rows += 1,
                Bucket::Canonical => stats.ambiguous_canonical_rows += 1,
            }
        }
        if !validate {
            return (candidates.len() == 1)
                .then(|| (candidates.iter().next().expect("one").clone(), match_type));
        }
        let mut compatible = Vec::new();
        for id in candidates {
            let Some(entry) = index.by_entry_id.get(id) else {
                continue;
            };
            let r = rejections(row, entry);
            if r.is_empty() {
                compatible.push(id.clone());
            } else {
                reasons.extend(r);
            }
        }
        if compatible.len() == 1 {
            return Some((compatible.remove(0), match_type));
        }
        if compatible.len() > 1 {
            stats.rejected_ambiguous_compatible_rows += 1;
            return None;
        }
    }
    if found_any && !reasons.is_empty() {
        if reasons.contains(&Rejection::Lemma) {
            stats.rejected_lemma_mismatch_rows += 1;
        }
        if reasons.contains(&Rejection::Script) {
            stats.rejected_script_mismatch_rows += 1;
        }
        if reasons.contains(&Rejection::Pos) {
            stats.rejected_pos_mismatch_rows += 1;
        }
        return None;
    }
    stats.no_candidate_rows += 1;
    None
}

/// Splits one CSV line, with `"` quoting (`""` inside quotes is a quote).
pub fn split_csv(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => fields.push(std::mem::take(&mut field)),
            c => field.push(c),
        }
    }
    fields.push(field);
    fields
}

/// Accent numbers in order; tokens that aren't numbers are skipped. A token
/// written with a part of speech (`(名)3`) keeps its number.
fn parse_accents(raw: &str) -> Vec<u8> {
    if raw.is_empty() || raw == "*" {
        return Vec::new();
    }
    raw.split(',')
        .map(|t| t.trim())
        .map(|t| match t.rfind(')') {
            Some(i) if t.starts_with('(') => &t[i + 1..],
            _ => t,
        })
        .filter(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()))
        .filter_map(|t| t.parse::<u8>().ok())
        .collect()
}

/// UniDic CWJ's `lex_3_1.csv` lines into accent rows for `words`
/// (remlang's `buildJaPitchAccentImport`).
pub fn import_unidic(
    lines: impl Iterator<Item = String>,
    words: &[Entry],
    index: Option<&EntryIndex>,
    covered: Option<&HashSet<String>>,
) -> Import {
    let owned;
    let index = match index {
        Some(i) => i,
        None => {
            owned = EntryIndex::new(words);
            &owned
        }
    };
    let mut out = Import::default();
    let mut seen = HashSet::new();
    for (n, line) in lines.enumerate() {
        let line_number = n as u32 + 1;
        out.stats.total_source_rows += 1;
        let parts = split_csv(&line);
        if parts.len() < 33 {
            continue;
        }
        let field = |i: usize| parts[i].as_str();
        let raw_accent = field(28);
        if raw_accent.is_empty() || raw_accent == "*" {
            out.stats.rows_without_accent += 1;
            continue;
        }
        let orth_base = field(14);
        let surface_form = normalize_form(if !orth_base.is_empty() && orth_base != "*" {
            orth_base
        } else {
            field(0)
        })
        .unwrap_or_default();
        let lemma = normalize_form(field(11));
        let reading = normalize_kana(field(25)).or_else(|| normalize_kana(field(10)));
        let Some(reading) = reading.filter(|_| !surface_form.is_empty() && surface_form != "*")
        else {
            out.stats.rows_without_headword += 1;
            continue;
        };
        out.stats.rows_with_accent += 1;
        let accents = parse_accents(raw_accent);
        if accents.is_empty() {
            out.stats.invalid_accent_rows += 1;
            continue;
        }
        let row = Row {
            surface_form: &surface_form,
            reading: &reading,
            lemma: lemma.as_deref(),
            pos1: field(4),
            pos2: field(5),
        };
        let Some((entry_id, match_type)) = resolve(&row, index, &mut out.stats, true) else {
            continue;
        };
        if covered.is_some_and(|c| c.contains(&entry_id)) {
            out.stats.skipped_covered_entry_rows += 1;
            continue;
        }
        out.stats.matched_rows += 1;
        let pronunciation = normalize_kana(field(15)).unwrap_or_else(|| reading.clone());
        let morae = mora_count(&pronunciation);
        let lexeme = Some(field(31).to_string()).filter(|s| !s.is_empty());
        let lemma_id = Some(field(32).to_string()).filter(|s| !s.is_empty());
        for (order, &accent) in accents.iter().enumerate() {
            let key = (
                entry_id.clone(),
                surface_form.clone(),
                reading.clone(),
                pronunciation.clone(),
                accent,
                order,
            );
            if !seen.insert(key) {
                out.stats.duplicate_variants_skipped += 1;
                continue;
            }
            out.stats.matched_variants += 1;
            out.rows.push(PitchRow {
                entry_id: entry_id.clone(),
                surface_form: surface_form.clone(),
                reading: reading.clone(),
                pronunciation: pronunciation.clone(),
                accent_number: accent,
                accent_order: order as u8 + 1,
                accent_pattern: pitch_pattern(accent, morae),
                raw_accent_type: raw_accent.to_string(),
                mora_count: morae as u8,
                source_pos_class: Some(unidic_pos_class(field(4), field(5))),
                source_lexeme_id: lexeme.clone(),
                source_lemma_id: lemma_id.clone(),
                source_line: line_number,
                match_type,
            });
        }
    }
    out
}

/// Kanjium's `accents.txt` (form, reading, accents; tab separated) into
/// accent rows for entries UniDic didn't cover
/// (remlang's `buildJaPitchAccentImportFromKanjium`).
pub fn import_kanjium(
    lines: impl Iterator<Item = String>,
    words: &[Entry],
    index: Option<&EntryIndex>,
    covered: Option<&HashSet<String>>,
) -> Import {
    let owned;
    let index = match index {
        Some(i) => i,
        None => {
            owned = EntryIndex::new(words);
            &owned
        }
    };
    let mut out = Import::default();
    let mut seen = HashSet::new();
    for (n, line) in lines.enumerate() {
        let line_number = n as u32 + 1;
        out.stats.total_source_rows += 1;
        if line.trim().is_empty() {
            continue;
        }
        let mut cols = line.split('\t');
        let surface_form = cols.next().unwrap_or("").trim().to_string();
        let raw_reading = cols.next().unwrap_or("").trim();
        let raw_accent = cols.next().unwrap_or("").trim().to_string();
        let raw_reading = if raw_reading.is_empty() && is_kana_only(&surface_form) {
            surface_form.as_str()
        } else {
            raw_reading
        };
        let reading = normalize_kana(raw_reading);
        if raw_accent.is_empty() {
            out.stats.rows_without_accent += 1;
            continue;
        }
        let Some(reading) = reading.filter(|_| !surface_form.is_empty()) else {
            out.stats.rows_without_headword += 1;
            continue;
        };
        out.stats.rows_with_accent += 1;
        let accents = parse_accents(&raw_accent);
        if accents.is_empty() {
            out.stats.invalid_accent_rows += 1;
            continue;
        }
        let row = Row {
            surface_form: &surface_form,
            reading: &reading,
            lemma: None,
            pos1: "名詞",
            pos2: "一般",
        };
        let Some((entry_id, match_type)) = resolve(&row, index, &mut out.stats, false) else {
            continue;
        };
        if covered.is_some_and(|c| c.contains(&entry_id)) {
            out.stats.skipped_covered_entry_rows += 1;
            continue;
        }
        out.stats.matched_rows += 1;
        let morae = mora_count(&reading);
        for (order, &accent) in accents.iter().enumerate() {
            let key = (
                entry_id.clone(),
                surface_form.clone(),
                reading.clone(),
                accent,
                order,
            );
            if !seen.insert(key) {
                out.stats.duplicate_variants_skipped += 1;
                continue;
            }
            out.stats.matched_variants += 1;
            out.rows.push(PitchRow {
                entry_id: entry_id.clone(),
                surface_form: surface_form.clone(),
                reading: reading.clone(),
                pronunciation: reading.clone(),
                accent_number: accent,
                accent_order: order as u8 + 1,
                accent_pattern: pitch_pattern(accent, morae),
                raw_accent_type: raw_accent.clone(),
                mora_count: morae as u8,
                source_pos_class: None,
                source_lexeme_id: None,
                source_lemma_id: None,
                source_line: line_number,
                match_type,
            });
        }
    }
    out
}

/// The offline part of remlang's pitch audit (`audit-ja-pitch-accent-import.ts`):
/// entry and reading buckets with more than one accent, split by source.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Audit {
    pub total_ambiguous: u32,
    pub kanjium_only: u32,
    pub suspicious_unidic_multi_lemma: u32,
    pub unidic_single_lemma_multi_variant: u32,
    /// The first suspicious buckets (UniDic rows from several lemmas), by form.
    pub samples: Vec<AuditSample>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditSample {
    pub entry_id: String,
    pub canonical_form: String,
    pub canonical_reading: String,
    pub display_reading: String,
    pub accents: Vec<u8>,
    pub unidic_lemma_count: u32,
}

/// `rows` are tagged with their source (true for UniDic).
pub fn audit(
    rows: &[(PitchRow, bool)],
    words: &HashMap<String, (String, String)>,
    sample_limit: usize,
) -> Audit {
    // (entry, display reading) → distinct (source, accent, pattern) → lemma ids
    #[derive(Default)]
    struct BucketAcc {
        variants: BTreeSet<(bool, u8, Option<String>)>,
        unidic_variants: BTreeSet<(u8, Option<String>)>,
        kanjium_variants: u32,
        unidic_lemmas: BTreeSet<String>,
        unidic_accents: BTreeSet<u8>,
    }
    let mut buckets: BTreeMap<(String, String), BucketAcc> = BTreeMap::new();
    for (row, unidic) in rows {
        let bucket = buckets
            .entry((row.entry_id.clone(), row.pronunciation.clone()))
            .or_default();
        let pattern = row.accent_pattern.map(|p| format!("{p:?}"));
        if bucket
            .variants
            .insert((*unidic, row.accent_number, pattern.clone()))
        {
            if *unidic {
                bucket.unidic_variants.insert((row.accent_number, pattern));
                bucket.unidic_accents.insert(row.accent_number);
                if let Some(l) = &row.source_lemma_id {
                    bucket.unidic_lemmas.insert(l.clone());
                }
            } else {
                bucket.kanjium_variants += 1;
            }
        } else if *unidic && let Some(l) = &row.source_lemma_id {
            bucket.unidic_lemmas.insert(l.clone());
        }
    }
    let mut audit = Audit::default();
    let mut samples = Vec::new();
    for ((entry_id, reading), b) in &buckets {
        let unidic = b.unidic_variants.len() as u32;
        if b.variants.len() > 1 {
            audit.total_ambiguous += 1;
            if b.kanjium_variants > 1 && unidic == 0 {
                audit.kanjium_only += 1;
            }
            if unidic > 1 && b.unidic_lemmas.len() > 1 {
                audit.suspicious_unidic_multi_lemma += 1;
            }
            if unidic > 1 && b.unidic_lemmas.len() <= 1 {
                audit.unidic_single_lemma_multi_variant += 1;
            }
        }
        if unidic > 1 && b.unidic_lemmas.len() > 1 {
            let (form, first) = words.get(entry_id).cloned().unwrap_or_default();
            samples.push(AuditSample {
                entry_id: entry_id.clone(),
                canonical_form: form,
                canonical_reading: first,
                display_reading: reading.clone(),
                accents: b.unidic_accents.iter().copied().collect(),
                unidic_lemma_count: b.unidic_lemmas.len() as u32,
            });
        }
    }
    samples.sort_by(|a, b| {
        (&a.canonical_form, &a.canonical_reading, &a.display_reading).cmp(&(
            &b.canonical_form,
            &b.canonical_reading,
            &b.display_reading,
        ))
    });
    samples.truncate(sample_limit);
    audit.samples = samples;
    audit
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Gloss, KanaForm, KanjiForm, Sense};

    fn word(id: &str, kanji: &[&str], kana: &[&str], pos: &[&str]) -> Entry {
        Entry {
            id: id.into(),
            kanji: kanji
                .iter()
                .map(|t| KanjiForm {
                    text: t.to_string(),
                    ..Default::default()
                })
                .collect(),
            kana: kana
                .iter()
                .map(|t| KanaForm {
                    text: t.to_string(),
                    applies_to_kanji: vec!["*".into()],
                    ..Default::default()
                })
                .collect(),
            sense: if pos.is_empty() {
                vec![]
            } else {
                vec![Sense {
                    part_of_speech: pos.iter().map(|p| p.to_string()).collect(),
                    gloss: vec![Gloss {
                        text: "x".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                }]
            },
            ..Default::default()
        }
    }

    /// remlang's `createLexRow`: 33 fields, `*` where not given.
    #[allow(clippy::too_many_arguments)]
    fn lex(
        surface: &str,
        l_form: &str,
        lemma: &str,
        orth_base: &str,
        pron_base: &str,
        kana_base: &str,
        accent: &str,
        lexeme: &str,
        lemma_id: &str,
        pos: [&str; 4],
    ) -> String {
        let mut row = vec!["*".to_string(); 33];
        row[0] = surface.into();
        row[4] = pos[0].into();
        row[5] = pos[1].into();
        row[6] = pos[2].into();
        row[7] = pos[3].into();
        row[10] = l_form.into();
        row[11] = lemma.into();
        row[14] = orth_base.into();
        row[15] = pron_base.into();
        row[25] = kana_base.into();
        row[28] = if accent.contains(',') {
            format!("\"{accent}\"")
        } else {
            accent.into()
        };
        row[31] = lexeme.into();
        row[32] = lemma_id.into();
        row.join(",")
    }

    const NOUN: [&str; 4] = ["名詞", "一般", "*", "*"];

    fn run(lines: Vec<String>, words: &[Entry]) -> Import {
        import_unidic(lines.into_iter(), words, None, None)
    }

    #[test]
    fn lemma_matching_prevents_cross_lemma_reading_collisions() {
        let words = [word("1577140", &["何処"], &["どこ"], &[])];
        let r = run(
            vec![
                lex(
                    "どこ",
                    "ドコ",
                    "床",
                    "どこ",
                    "ドコ",
                    "ドコ",
                    "0",
                    "7246889795863040",
                    "26364",
                    NOUN,
                ),
                lex(
                    "どこ",
                    "ドコ",
                    "何処",
                    "どこ",
                    "ドコ",
                    "ドコ",
                    "1",
                    "7490706465759744",
                    "27251",
                    NOUN,
                ),
            ],
            &words,
        );
        assert_eq!(r.rows.len(), 1);
        assert_eq!(r.rows[0].entry_id, "1577140");
        assert_eq!(r.rows[0].accent_number, 1);
        assert_eq!(r.rows[0].match_type, MatchType::LemmaFormReading);
        assert_eq!(r.stats.no_candidate_rows, 1);
    }

    #[test]
    fn kana_only_entries_still_import() {
        let words = [word("1000520", &[], &["あら"], &[])];
        let r = run(
            vec![lex(
                "あら", "アラ", "あら", "あら", "アラ", "アラ", "1", "1100", "1100", NOUN,
            )],
            &words,
        );
        assert_eq!(r.rows.len(), 1);
        assert_eq!(r.rows[0].entry_id, "1000520");
        assert_eq!(r.rows[0].accent_number, 1);
        assert_eq!(r.rows[0].match_type, MatchType::CanonicalFormReading);
    }

    #[test]
    fn proper_name_rows_do_not_override_numerals() {
        let words = [word("1585310", &["六", "６", "陸"], &["ろく"], &["num"])];
        let r = run(
            vec![
                lex(
                    "六",
                    "ロク",
                    "六",
                    "六",
                    "ロク",
                    "ロク",
                    "2",
                    "11251311144215040",
                    "40932",
                    ["名詞", "数詞", "*", "*"],
                ),
                lex(
                    "六",
                    "ロク",
                    "ロク",
                    "六",
                    "ロク",
                    "ロク",
                    "1",
                    "56563009958584832",
                    "205775",
                    ["名詞", "固有名詞", "人名", "一般"],
                ),
            ],
            &words,
        );
        assert_eq!(r.rows.len(), 1);
        assert_eq!(r.rows[0].accent_number, 2);
        assert_eq!(r.stats.rejected_pos_mismatch_rows, 1);
    }

    #[test]
    fn unrelated_lemmas_do_not_attach_through_rewritten_surfaces() {
        let words = [word("2761830", &["〆る"], &["しめる"], &["v1", "vt"])];
        let r = run(
            vec![lex(
                "〆れ",
                "シメル",
                "締める",
                "〆る",
                "シメル",
                "シメル",
                "2",
                "1001",
                "1001",
                ["動詞", "*", "*", "*"],
            )],
            &words,
        );
        assert_eq!(r.rows.len(), 0);
        assert_eq!(r.stats.rejected_lemma_mismatch_rows, 1);
    }

    #[test]
    fn katakana_loanwords_do_not_collide_with_hiragana_verbs() {
        let words = [word("1003910", &[], &["くねる"], &["v1"])];
        let r = run(
            vec![lex(
                "クネル",
                "クネル",
                "クネル-quenelle",
                "クネル",
                "クネル",
                "クネル",
                "1",
                "2001",
                "2001",
                NOUN,
            )],
            &words,
        );
        assert_eq!(r.rows.len(), 0);
        assert_eq!(r.stats.no_candidate_rows, 1);
    }

    #[test]
    fn pos_blocks_nouns_from_interjections() {
        let words = [word("2122310", &[], &["え"], &["int"])];
        let r = run(
            vec![
                lex(
                    "え",
                    "エ",
                    "え",
                    "え",
                    "エ",
                    "エ",
                    "0",
                    "3001",
                    "3001",
                    ["感動詞", "*", "*", "*"],
                ),
                lex(
                    "え", "エ", "衣", "え", "エ", "エ", "1", "3002", "3002", NOUN,
                ),
            ],
            &words,
        );
        assert_eq!(r.rows.len(), 1);
        assert_eq!(r.rows[0].accent_number, 0);
        assert_eq!(r.stats.rejected_lemma_mismatch_rows, 1);
        assert_eq!(r.stats.rejected_pos_mismatch_rows, 1);
    }

    #[test]
    fn kanjium_matching_is_unchanged_for_non_nouns() {
        let words = [word("2122310", &[], &["え"], &["int"])];
        let r = import_kanjium(
            vec!["え\tえ\t0".to_string()].into_iter(),
            &words,
            None,
            None,
        );
        assert_eq!(r.rows.len(), 1);
        assert_eq!(r.rows[0].entry_id, "2122310");
        assert_eq!(r.rows[0].accent_number, 0);
        assert_eq!(r.stats.rejected_pos_mismatch_rows, 0);
    }

    // Beyond remlang's cases: the two fixes.

    #[test]
    fn quoted_multi_accent_rows_keep_every_accent() {
        let words = [word("1", &["鴨"], &["かも"], &["n"])];
        let r = run(
            vec![lex(
                "鴨", "カモ", "鴨", "鴨", "カモ", "カモ", "1,0", "9", "9", NOUN,
            )],
            &words,
        );
        assert_eq!(
            r.rows
                .iter()
                .map(|r| (r.accent_number, r.accent_order))
                .collect::<Vec<_>>(),
            vec![(1, 1), (0, 2)]
        );
        assert_eq!(r.stats.invalid_accent_rows, 0);
    }

    #[test]
    fn kanjium_keeps_accents_written_with_a_part_of_speech_and_covered_entries_skip() {
        let words = [
            word("1", &["２つ"], &["ふたつ"], &["num"]),
            word("2", &[], &["かさかさ"], &["adv"]),
        ];
        let r = import_kanjium(
            vec![
                "２つ\tふたつ\t(副)0,(名)3".into(),
                "かさかさ\t\t(副)1,(形動)0".into(),
            ]
            .into_iter(),
            &words,
            None,
            None,
        );
        assert_eq!(
            r.rows
                .iter()
                .map(|r| (r.entry_id.as_str(), r.accent_number))
                .collect::<Vec<_>>(),
            vec![("1", 0), ("1", 3), ("2", 1), ("2", 0)]
        );
        let covered: HashSet<String> = ["1".to_string()].into();
        let r = import_kanjium(
            vec!["２つ\tふたつ\t3".into()].into_iter(),
            &words,
            None,
            Some(&covered),
        );
        assert!(r.rows.is_empty());
        assert_eq!(r.stats.skipped_covered_entry_rows, 1);
    }

    #[test]
    fn patterns_and_levels() {
        assert_eq!(pitch_pattern(0, 3), Some(PitchPattern::Heiban));
        assert_eq!(pitch_pattern(1, 3), Some(PitchPattern::Atamadaka));
        assert_eq!(pitch_pattern(2, 3), Some(PitchPattern::Nakadaka));
        assert_eq!(pitch_pattern(3, 3), Some(PitchPattern::Odaka));
        assert_eq!(pitch_pattern(4, 3), None);
        // さかな (0): low high high, particle high.
        assert_eq!(pitch_levels(0, 3), vec![false, true, true, true]);
        // いのち (1): high low low, particle low.
        assert_eq!(pitch_levels(1, 3), vec![true, false, false, false]);
        // たべる (2): low high low, particle low.
        assert_eq!(pitch_levels(2, 3), vec![false, true, false, false]);
        // おとこ (3): low high high, particle low.
        assert_eq!(pitch_levels(3, 3), vec![false, true, true, false]);
    }

    #[test]
    fn csv_split_honours_quotes() {
        assert_eq!(split_csv("a,\"1,2\",b"), vec!["a", "1,2", "b"]);
        assert_eq!(split_csv("\"x\"\"y\",z"), vec!["x\"y", "z"]);
    }
}
