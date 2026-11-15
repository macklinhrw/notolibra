//! misaki-lite (`frontend/misaki_lite.mjs` in the bundle, Apache-2.0),
//! ported: misaki 0.9's American-English G2P without spaCy. The us_gold and
//! us_silver lexicons (grown as misaki grows them, at lookup time), special
//! cases, -s / -ed / -ing stemming, stress rules, the right-to-left
//! future-vowel context, sub-token groups, numbers and punctuation, line for
//! line. Where misaki falls back to eSpeak NG (GPL, not shipped), words are
//! read by [`fallback`]: the longest known pieces, then letter rules.

use fancy_regex::Regex as FancyRegex;
use regex::Regex;
use std::collections::HashMap;
use std::io::Read as _;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization as _;

const PRIMARY: char = 'ˈ';
const SECONDARY: char = 'ˌ';
const STRESSES: &str = "ˌˈ";
const VOWELS: &str = "AIOQWYaiuæɑɒɔəɛɜɪʊʌᵻ";
const CONSONANTS: &str = "bdfhjklmnpstvwzðŋɡɹɾʃʒʤʧθ";
const US_TAUS: &str = "AIOWYiuæɑəɛɪɹʊʌ";
const PUNCTS: &str = ";:,.!?—…\"“”";
const NON_QUOTE_PUNCTS: &str = ";:,.!?—…";
const DIPHTHONGS: &str = "AIOQWYʤʧ";
const SUBTOKEN_JUNKS: &str = "',-._‘’/";
const ORDINALS: [&str; 4] = ["st", "nd", "rd", "th"];
const ABBREVS: &str = "Adm Ala Apr Ariz Ark Aug Bros Calif Capt Cmdr Co Col Colo Conn Corp Dec Del Dr Feb Fla Ft Ga Gen Gov Ill Inc Ind \
    Jan Jr Jul Jun Kan Kans Ky La Lt Ltd Mar Mass Md Messrs Mfg Mich Minn Miss Mo Mont Mr Mrs Ms Mt Neb Nebr Nev Nov Oct Okla Ore Pa \
    Ph Prof Rep Rev Sen Sep Sept Sgt Sr St Tenn Va Wash Wis co vs etc";

static SUBTOKEN: LazyLock<FancyRegex> = LazyLock::new(|| {
    FancyRegex::new(r"^['‘’]+|\p{Lu}(?=\p{Lu}\p{Ll})|(?:^-)?(?:[0-9]?[,.]?[0-9])+|[-_]+|['‘’]{2,}|\p{L}*?(?:['‘’]\p{L})*?\p{Ll}(?=\p{Lu})|\p{L}+(?:['‘’]\p{L})*|[^-_\p{L}'‘’0-9]|['‘’]+$").unwrap()
});
static INITIALS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:[A-Za-z]{1,2}\.)+[A-Za-z]{1,2}$").unwrap());
static NUMBER_SUFFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[a-z']+$").unwrap());

fn symbol(word: &str) -> Option<&'static str> {
    Some(match word {
        "%" => "percent",
        "&" => "and",
        "+" => "plus",
        "@" => "at",
        _ => return None,
    })
}

fn currency_units(c: &str) -> Option<[&'static str; 2]> {
    Some(match c {
        "$" => ["dollar", "cent"],
        "£" => ["pound", "pence"],
        "€" => ["euro", "cent"],
        _ => return None,
    })
}

// ---- strings, by character as the JavaScript's are by UTF-16 unit ----

fn len(w: &str) -> usize {
    w.chars().count()
}

fn drop_last(w: &str, n: usize) -> &str {
    let mut end = w.len();
    for (i, (at, _)) in w.char_indices().rev().enumerate() {
        if i == n {
            break;
        }
        end = at;
    }
    if n == 0 { w } else { &w[..end] }
}

fn tail(w: &str) -> &str {
    w.char_indices().nth(1).map_or("", |(at, _)| &w[at..])
}

fn last(w: &str) -> Option<char> {
    w.chars().next_back()
}

fn second_last(w: &str) -> Option<char> {
    w.chars().rev().nth(1)
}

fn lower(w: &str) -> String {
    w.to_lowercase()
}

fn upper(w: &str) -> String {
    w.to_uppercase()
}

fn is_alpha(w: &str) -> bool {
    !w.is_empty() && w.chars().all(char::is_alphabetic)
}

fn is_digit(w: &str) -> bool {
    !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit())
}

fn is_ascii_alpha(w: &str) -> bool {
    !w.is_empty() && w.bytes().all(|b| b.is_ascii_alphabetic())
}

// ---- the lexicon ----

/// A lexicon value: a pronunciation, or one per part of speech (misaki's
/// `{"DEFAULT": …, "NOUN": null}`).
#[derive(Clone, Debug)]
enum Entry {
    Str(String),
    Tagged(serde_json::Map<String, serde_json::Value>),
}

impl Entry {
    fn tag(&self, tag: &str) -> Option<String> {
        match self {
            Entry::Str(s) => Some(s.clone()),
            Entry::Tagged(map) => map.get(tag).and_then(|v| v.as_str()).map(str::to_owned),
        }
    }

    fn as_str(&self) -> Option<String> {
        match self {
            Entry::Str(s) => Some(s.clone()),
            Entry::Tagged(_) => None,
        }
    }
}

/// misaki's dictionary; `grow_dictionary` (Capitalised and lower-case
/// twins of every entry, real entries winning) is applied at lookup.
#[derive(Default)]
struct Lex {
    map: HashMap<String, String>,
}

impl Lex {
    /// `tools/lexicon_pack.mjs`'s format: sorted, front-coded.
    fn parse(text: &str) -> Lex {
        let mut map = HashMap::new();
        let mut prev = String::new();
        for line in text.split('\n') {
            let Some(tab) = line.find('\t') else { continue };
            let Some(first) = line.chars().next() else { continue };
            let shared = (first as u32).saturating_sub(48) as usize;
            let mut key: String = prev.chars().take(shared).collect();
            key.push_str(&line[first.len_utf8()..tab]);
            map.insert(key.clone(), line[tab + 1..].to_owned());
            prev = key;
        }
        Lex { map }
    }

    fn raw(&self, w: &str) -> Option<Entry> {
        let value = self.map.get(w)?;
        if value.starts_with('{') {
            match serde_json::from_str::<serde_json::Value>(value) {
                Ok(serde_json::Value::Object(map)) => Some(Entry::Tagged(map)),
                _ => Some(Entry::Str(value.clone())),
            }
        } else {
            Some(Entry::Str(value.clone()))
        }
    }

    fn get(&self, w: &str) -> Option<Entry> {
        if let Some(v) = self.raw(w) {
            return Some(v);
        }
        if len(w) < 2 {
            return None;
        }
        let lo = lower(w);
        let mut chars = w.chars();
        let cap: String = chars.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default() + &lower(chars.as_str());
        if w == cap && w != lo {
            return self.raw(&lo);
        }
        if w == lo && w != cap {
            return self.raw(&cap);
        }
        None
    }

    fn has(&self, w: &str) -> bool {
        self.get(w).is_some()
    }
}

/// The right-to-left context (`G2P.token_context`).
#[derive(Clone, Copy, Debug, Default)]
struct Ctx {
    future_vowel: Option<bool>,
    next_is_word: bool,
}

fn apply_stress(ps: Option<String>, stress: Option<f64>) -> Option<String> {
    let (Some(ps), Some(stress)) = (ps.clone(), stress) else { return ps };
    let restress = |ps: String| -> String {
        let mut ips: Vec<(f64, char)> = ps.chars().enumerate().map(|(i, p)| (i as f64, p)).collect();
        let mut moved = Vec::new();
        for (i, &(_, p)) in ips.iter().enumerate() {
            if STRESSES.contains(p)
                && let Some(j) = ips[i..].iter().find(|(_, v)| VOWELS.contains(*v))
            {
                moved.push((i, j.0 - 0.5));
            }
        }
        for (i, j) in moved {
            ips[i].0 = j;
        }
        ips.sort_by(|a, b| a.0.total_cmp(&b.0));
        ips.into_iter().map(|(_, p)| p).collect()
    };
    if stress < -1. {
        return Some(ps.replace(PRIMARY, "").replace(SECONDARY, ""));
    }
    if stress == -1. || ((stress == 0. || stress == -0.5) && ps.contains(PRIMARY)) {
        return Some(ps.replace(SECONDARY, "").replace(PRIMARY, &SECONDARY.to_string()));
    }
    let has_stress = ps.chars().any(|c| STRESSES.contains(c));
    let has_vowel = ps.chars().any(|c| VOWELS.contains(c));
    if (stress == 0. || stress == 0.5 || stress == 1.) && !has_stress {
        return Some(if has_vowel { restress(format!("{SECONDARY}{ps}")) } else { ps });
    }
    if stress >= 1. && !ps.contains(PRIMARY) && ps.contains(SECONDARY) {
        return Some(ps.replace(SECONDARY, &PRIMARY.to_string()));
    }
    if stress > 1. && !has_stress {
        return Some(if has_vowel { restress(format!("{PRIMARY}{ps}")) } else { ps });
    }
    Some(ps)
}

fn stress_weight(ps: &str) -> usize {
    ps.chars().map(|c| if DIPHTHONGS.contains(c) { 2 } else { 1 }).sum()
}

fn plural(st: Option<String>) -> Option<String> {
    let st = st.filter(|s| !s.is_empty())?;
    let l = last(&st)?;
    Some(if "ptkfθ".contains(l) {
        st + "s"
    } else if "szʃʒʧʤ".contains(l) {
        st + "ᵻz"
    } else {
        st + "z"
    })
}

fn past(st: Option<String>) -> Option<String> {
    let st = st.filter(|s| !s.is_empty())?;
    let l = last(&st)?;
    if "pkfθʃsʧ".contains(l) {
        return Some(st + "t");
    }
    if l == 'd' {
        return Some(st + "ᵻd");
    }
    if l != 't' {
        return Some(st + "d");
    }
    if len(&st) < 2 {
        return Some(st + "ɪd");
    }
    if second_last(&st).is_some_and(|c| US_TAUS.contains(c)) {
        return Some(drop_last(&st, 1).to_owned() + "ɾᵻd");
    }
    Some(st + "ᵻd")
}

fn gerund(st: Option<String>) -> Option<String> {
    let st = st.filter(|s| !s.is_empty())?;
    if len(&st) > 1 && last(&st) == Some('t') && second_last(&st).is_some_and(|c| US_TAUS.contains(c)) {
        Some(drop_last(&st, 1).to_owned() + "ɾɪŋ")
    } else {
        Some(st + "ɪŋ")
    }
}

// ---- numbers (num2words, English) ----

const ONES: [&str; 20] = [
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
];
const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
const SCALES: [(u64, &str); 4] = [(1_000_000_000_000, "trillion"), (1_000_000_000, "billion"), (1_000_000, "million"), (1_000, "thousand")];

fn cardinal(n: u64) -> Vec<&'static str> {
    if n < 20 {
        return vec![ONES[n as usize]];
    }
    if n < 100 {
        return if n % 10 != 0 { vec![TENS[(n / 10) as usize], ONES[(n % 10) as usize]] } else { vec![TENS[(n / 10) as usize]] };
    }
    if n < 1000 {
        let mut out = vec![ONES[(n / 100) as usize], "hundred"];
        if n % 100 != 0 {
            out.extend(cardinal(n % 100));
        }
        return out;
    }
    if n < 1_000_000_000_000_000 {
        for (v, w) in SCALES {
            if n >= v {
                let (h, r) = (n / v, n % v);
                let mut out = cardinal(h);
                out.push(w);
                if r != 0 {
                    out.extend(cardinal(r));
                }
                return out;
            }
        }
    }
    n.to_string().bytes().map(|d| ONES[(d - b'0') as usize]).collect()
}

fn ordinal(n: u64) -> Vec<String> {
    let mut w: Vec<String> = cardinal(n).into_iter().map(str::to_owned).collect();
    let l = w.pop().unwrap_or_default();
    let irregular = match l.as_str() {
        "one" => Some("first"),
        "two" => Some("second"),
        "three" => Some("third"),
        "five" => Some("fifth"),
        "eight" => Some("eighth"),
        "nine" => Some("ninth"),
        "twelve" => Some("twelfth"),
        _ => None,
    };
    w.push(match irregular {
        Some(word) => word.to_owned(),
        None if l.ends_with('y') => format!("{}ieth", drop_last(&l, 1)),
        None => format!("{l}th"),
    });
    w
}

fn year(n: u64) -> Vec<&'static str> {
    let (hi, lo) = (n / 100, n % 100);
    if hi == 0 || (hi % 10 == 0 && lo < 10) || hi >= 100 {
        return cardinal(n);
    }
    let mut out = cardinal(hi);
    if lo == 0 {
        out.push("hundred");
    } else if lo < 10 {
        out.push("oh");
        out.extend(cardinal(lo));
    } else {
        out.extend(cardinal(lo));
    }
    out
}

/// `+string` for the digit strings numbers are read from.
fn num(s: &str) -> u64 {
    s.parse::<f64>().map(|v| v.max(0.) as u64).unwrap_or(0)
}

fn is_number(word: &str, is_head: bool) -> bool {
    if !word.bytes().any(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut word = word;
    for s in ["ing", "'d", "ed", "'s", "st", "nd", "rd", "th", "s"] {
        if let Some(stem) = word.strip_suffix(s) {
            word = stem;
            break;
        }
    }
    word.chars().enumerate().all(|(i, c)| c.is_ascii_digit() || c == ',' || c == '.' || (is_head && i == 0 && c == '-'))
}

pub struct Phonemizer {
    gold: Lex,
    silver: Lex,
    /// CMUdict's words that the lexicons lack, in ARPAbet
    /// (`tools/cmudict_subset.py`).
    cmudict: HashMap<String, String>,
}

impl Phonemizer {
    /// Loads both complete lexicons and the CMUdict words (about 0.2 s).
    pub fn new() -> Phonemizer {
        let unzip = |bytes: &[u8]| {
            let mut text = String::new();
            flate2::read::GzDecoder::new(bytes).read_to_string(&mut text).expect("lexicon");
            text
        };
        let cmudict = unzip(include_bytes!("../assets/cmudict-extra.txt.gz"))
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .map(|(w, p)| (w.to_owned(), p.to_owned()))
            .collect();
        Phonemizer {
            gold: Lex::parse(&unzip(include_bytes!("../assets/us_gold.fc.txt.gz"))),
            silver: Lex::parse(&unzip(include_bytes!("../assets/us_silver.fc.txt.gz"))),
            cmudict,
        }
    }

    fn nnp(&self, word: &str) -> Option<String> {
        let mut ps = String::new();
        for c in word.chars().filter(|c| c.is_alphabetic()) {
            ps.push_str(&self.gold.get(&c.to_uppercase().collect::<String>())?.as_str()?);
        }
        let s = apply_stress(Some(ps), Some(0.))?;
        Some(match s.rfind(SECONDARY) {
            Some(k) => format!("{}{PRIMARY}{}", &s[..k], &s[k + SECONDARY.len_utf8()..]),
            None => s,
        })
    }

    fn lookup(&self, word: &str, stress: Option<f64>, ctx: Option<&Ctx>) -> Option<String> {
        let mut word = word.to_owned();
        if word == upper(&word) && !self.gold.has(&word) {
            word = lower(&word);
        }
        let entry = self.gold.get(&word).or_else(|| self.silver.get(&word));
        let ps = match entry {
            Some(Entry::Tagged(map)) => {
                // No tagger: an all-caps word whose noun reading is spelled
                // out (US, IT) is taken as that proper noun.
                if word == upper(&word) && len(&word) > 1 && map.get("NOUN").is_some_and(|v| v.is_null()) {
                    None
                } else if ctx.is_some_and(|c| c.future_vowel.is_none()) && map.contains_key("None") {
                    Entry::Tagged(map).tag("None")
                } else {
                    Entry::Tagged(map).tag("DEFAULT")
                }
            }
            Some(Entry::Str(s)) => Some(s),
            None => None,
        };
        match ps {
            None => self.nnp(&word),
            ps => apply_stress(ps, stress),
        }
    }

    fn is_known(&self, word: &str) -> bool {
        if self.gold.has(word) || symbol(word).is_some() || self.silver.has(word) {
            return true;
        }
        if !is_ascii_alpha(word) {
            return false;
        }
        if len(word) == 1 {
            return true;
        }
        if word == upper(word) && self.gold.has(&lower(word)) {
            return true;
        }
        tail(word) == upper(tail(word))
    }

    fn stem_s(&self, w: &str, stress: Option<f64>, ctx: Option<&Ctx>) -> Option<String> {
        if len(w) < 3 || !w.ends_with('s') {
            return None;
        }
        let st = if !w.ends_with("ss") && self.is_known(drop_last(w, 1)) {
            drop_last(w, 1).to_owned()
        } else if (w.ends_with("'s") || (len(w) > 4 && w.ends_with("es") && !w.ends_with("ies"))) && self.is_known(drop_last(w, 2)) {
            drop_last(w, 2).to_owned()
        } else if len(w) > 4 && w.ends_with("ies") && self.is_known(&format!("{}y", drop_last(w, 3))) {
            format!("{}y", drop_last(w, 3))
        } else {
            return None;
        };
        plural(self.lookup(&st, stress, ctx))
    }

    fn stem_ed(&self, w: &str, stress: Option<f64>, ctx: Option<&Ctx>) -> Option<String> {
        if len(w) < 4 || !w.ends_with('d') {
            return None;
        }
        let st = if !w.ends_with("dd") && self.is_known(drop_last(w, 1)) {
            drop_last(w, 1)
        } else if len(w) > 4 && w.ends_with("ed") && !w.ends_with("eed") && self.is_known(drop_last(w, 2)) {
            drop_last(w, 2)
        } else {
            return None;
        };
        past(self.lookup(st, stress, ctx))
    }

    fn stem_ing(&self, w: &str, stress: Option<f64>, ctx: Option<&Ctx>) -> Option<String> {
        if len(w) < 5 || !w.ends_with("ing") {
            return None;
        }
        let stem = drop_last(w, 3);
        let doubled = {
            let c: Vec<char> = w.chars().collect();
            let n = c.len();
            (n >= 5 && c[n - 5] == c[n - 4] && "bcdgklmnprstvxz".contains(c[n - 4])) || w.ends_with("cking")
        };
        let st = if len(w) > 5 && self.is_known(stem) {
            stem.to_owned()
        } else if self.is_known(&format!("{stem}e")) {
            format!("{stem}e")
        } else if len(w) > 5 && doubled && self.is_known(drop_last(w, 4)) {
            drop_last(w, 4).to_owned()
        } else {
            return None;
        };
        gerund(self.lookup(&st, stress, ctx))
    }

    fn special_case(&self, word: &str, ctx: &Ctx) -> Option<String> {
        if let Some(s) = symbol(word) {
            return self.lookup(s, None, Some(ctx));
        }
        if word.trim_matches('.').contains('.') && is_alpha(&word.replace('.', "")) && word.split('.').map(len).max().unwrap_or(0) < 3 {
            return self.nnp(word);
        }
        let gold = |w: &str| self.gold.get(w).and_then(|e| e.tag("DEFAULT"));
        match word {
            "a" | "A" => Some(if ctx.next_is_word { "ɐ" } else { "ˈA" }.to_owned()),
            "am" | "Am" | "AM" => {
                if ctx.future_vowel.is_none() || word != "am" {
                    gold("am")
                } else {
                    Some("ɐm".to_owned())
                }
            }
            "an" | "An" | "AN" => Some("ɐn".to_owned()),
            "I" => Some(format!("{SECONDARY}I")),
            "to" | "To" => match ctx.future_vowel {
                None => gold("to"),
                Some(true) => Some("tʊ".to_owned()),
                Some(false) => Some("tə".to_owned()),
            },
            "in" | "In" | "IN" => Some(format!("{}ɪn", if ctx.future_vowel.is_none() { "ˈ" } else { "" })),
            "the" | "The" | "THE" => Some(if ctx.future_vowel == Some(true) { "ði" } else { "ðə" }.to_owned()),
            _ if word.eq_ignore_ascii_case("vs") || word.eq_ignore_ascii_case("vs.") => self.lookup("versus", None, Some(ctx)),
            "used" | "Used" | "USED" => gold("used"),
            _ => None,
        }
    }

    fn get_word(&self, word: &str, stress: Option<f64>, ctx: &Ctx) -> Option<String> {
        if let Some(sc) = self.special_case(word, ctx) {
            return Some(sc);
        }
        let wl = lower(word);
        let mut word = word.to_owned();
        if len(&word) > 1
            && is_alpha(&word.replace('\'', ""))
            && word != wl
            && !self.gold.has(&word)
            && !self.silver.has(&word)
            && (word == upper(&word) || tail(&word) == lower(tail(&word)))
            && (self.gold.has(&wl)
                || self.silver.has(&wl)
                || self.stem_s(&wl, stress, Some(ctx)).is_some()
                || self.stem_ed(&wl, stress, Some(ctx)).is_some()
                || self.stem_ing(&wl, stress, Some(ctx)).is_some())
        {
            word = wl;
        }
        if self.is_known(&word) {
            return self.lookup(&word, stress, Some(ctx));
        }
        if let Some(stem) = word.strip_suffix("s'")
            && self.is_known(&format!("{stem}'s"))
        {
            return self.lookup(&format!("{stem}'s"), stress, Some(ctx));
        }
        if let Some(stem) = word.strip_suffix('\'')
            && self.is_known(stem)
        {
            return self.lookup(stem, stress, Some(ctx));
        }
        self.stem_s(&word, stress, Some(ctx))
            .or_else(|| self.stem_ed(&word, stress, Some(ctx)))
            .or_else(|| self.stem_ing(&word, Some(stress.unwrap_or(0.5)), Some(ctx)))
    }

    fn get_number(&self, word: &str, currency: Option<&str>, is_head: bool) -> Option<String> {
        let suffix = NUMBER_SUFFIX.find(word).map(|m| m.as_str().to_owned());
        let mut word = match &suffix {
            Some(s) => word[..word.len() - s.len()].to_owned(),
            None => word.to_owned(),
        };
        let suffix = suffix.as_deref();
        let units = currency.and_then(currency_units);
        let mut res: Vec<Option<String>> = Vec::new();
        if let Some(rest) = word.strip_prefix('-') {
            res.push(self.lookup("minus", None, None));
            word = rest.to_owned();
        }
        let ext = |res: &mut Vec<Option<String>>, words: &[&str], stress: Option<f64>| {
            for &w in words {
                res.push(self.lookup(w, if w == "point" { Some(-2.) } else { stress }, None));
            }
        };
        let digits_of = |res: &mut Vec<Option<String>>, s: &str| {
            for d in s.bytes().filter(u8::is_ascii_digit) {
                ext(res, &cardinal((d - b'0') as u64), None);
            }
        };
        let is_ordinal = suffix.is_some_and(|s| ORDINALS.contains(&s));
        if is_digit(&word) && is_ordinal {
            let words = ordinal(num(&word));
            ext(&mut res, &words.iter().map(String::as_str).collect::<Vec<_>>(), None);
        } else if res.is_empty() && word.len() == 4 && units.is_none() && is_digit(&word) {
            ext(&mut res, &year(num(&word)), None);
        } else if !is_head && !word.contains('.') {
            let n = word.replace(',', "");
            let b = n.as_bytes();
            if b.first() == Some(&b'0') || n.len() > 3 {
                digits_of(&mut res, &n);
            } else if n.len() == 3 && !n.ends_with("00") {
                ext(&mut res, &cardinal(num(&n[..1])), None);
                if b[1] == b'0' {
                    res.push(self.lookup("O", Some(-2.), None));
                    ext(&mut res, &cardinal(num(&n[2..])), None);
                } else {
                    ext(&mut res, &cardinal(num(&n[1..])), None);
                }
            } else {
                ext(&mut res, &cardinal(num(&n)), None);
            }
        } else if word.matches('.').count() > 1 || !is_head {
            for n in word.replace(',', "").split('.') {
                if n.is_empty() {
                    continue;
                }
                if n.starts_with('0') || (n.len() != 2 && n[1..].bytes().any(|d| d != b'0')) {
                    digits_of(&mut res, n);
                } else {
                    ext(&mut res, &cardinal(num(n)), None);
                }
            }
        } else if let Some(units) = units.filter(|_| !word.contains('.') || word.split('.').nth(1).is_some_and(|f| f.len() < 3)) {
            let plain = word.replace(',', "");
            let mut pairs: Vec<(u64, &str)> = plain
                .split('.')
                .enumerate()
                .filter(|(i, _)| *i < 2)
                .map(|(i, n)| (if n.is_empty() { 0 } else { num(n) }, units[i]))
                .collect();
            if pairs.len() > 1 {
                if pairs[1].0 == 0 {
                    pairs.truncate(1);
                } else if pairs[0].0 == 0 {
                    pairs.remove(0);
                }
            }
            for (i, (n, unit)) in pairs.into_iter().enumerate() {
                if i > 0 {
                    res.push(self.lookup("and", None, None));
                }
                ext(&mut res, &cardinal(n), None);
                res.push(if n != 1 && unit != "pence" {
                    self.stem_s(&format!("{unit}s"), None, None)
                } else {
                    self.lookup(unit, None, None)
                });
            }
        } else if !word.contains('.') {
            let n = num(&word.replace(',', ""));
            if is_ordinal {
                let words = ordinal(n);
                ext(&mut res, &words.iter().map(String::as_str).collect::<Vec<_>>(), None);
            } else {
                ext(&mut res, &cardinal(n), None);
            }
        } else {
            let value: f64 = word.replace(',', "").parse().unwrap_or(0.);
            let shown = value.to_string();
            let (ip, fp) = shown.split_once('.').unwrap_or((&shown, ""));
            let mut words: Vec<&str> = Vec::new();
            if !word.starts_with('.') {
                words.extend(cardinal(num(ip)));
            }
            words.push("point");
            let fraction = if word.starts_with('.') {
                word[1..].to_owned()
            } else if fp.is_empty() {
                "0".to_owned()
            } else {
                fp.to_owned()
            };
            for d in fraction.bytes().filter(u8::is_ascii_digit) {
                words.extend(cardinal((d - b'0') as u64));
            }
            ext(&mut res, &words, None);
        }
        if res.is_empty() || res.iter().any(Option::is_none) {
            return None;
        }
        let ps = res.into_iter().flatten().collect::<Vec<_>>().join(" ");
        match suffix {
            Some("s" | "'s") => plural(Some(ps)),
            Some("ed" | "'d") => past(Some(ps)),
            Some("ing") => gerund(Some(ps)),
            _ => Some(ps),
        }
    }

    /// `Lexicon.__call__`.
    fn lexicon(&self, text: &str, is_head: bool, currency: Option<&str>, ctx: &Ctx) -> Option<String> {
        let w: String = text.replace(['‘', '’'], "'").nfkc().collect();
        let stress = if w == lower(&w) {
            None
        } else if w == upper(&w) {
            Some(2.)
        } else {
            Some(0.5)
        };
        if let Some(ps) = self.get_word(&w, stress, ctx) {
            return Some(match currency.and_then(currency_units) {
                Some(units) => format!("{ps} {}", self.stem_s(&format!("{}s", units[0]), None, None).unwrap_or_default()),
                None => ps,
            });
        }
        if is_number(&w, is_head) {
            return self.get_number(&w, currency, is_head);
        }
        None
    }

    /// One sentence (or any text) as a misaki phoneme string.
    pub fn phonemize(&self, text: &str) -> String {
        let mut toks = tokenize(crate::text::collapse(text).trim());
        let mut ctx = Ctx::default();
        for i in (0..toks.len()).rev() {
            if toks[i].punct {
                let t = &toks[i];
                ctx = Ctx { future_vowel: next_vowel(ctx.future_vowel, t.ps.as_deref()), next_is_word: false };
                continue;
            }
            let w = toks[i].subs.clone();
            let mut ps: Vec<Option<String>> = vec![None; w.len()];
            let (mut left, mut right, mut fallback) = (0, w.len(), false);
            while left < right {
                let merged = w[left..right].concat();
                let currency = if right == w.len() { toks[i].currency.as_deref() } else { None };
                if let Some(p) = self.lexicon(&merged, left == 0, currency, &ctx) {
                    ctx = Ctx { future_vowel: next_vowel(ctx.future_vowel, Some(&p)), next_is_word: true };
                    ps[left] = Some(p);
                    for slot in &mut ps[left + 1..right] {
                        *slot = Some(String::new());
                    }
                    right = left;
                    left = 0;
                } else if left + 1 < right {
                    left += 1;
                } else {
                    right -= 1;
                    if ps[right].is_none() {
                        if w[right].chars().all(|c| SUBTOKEN_JUNKS.contains(c)) {
                            ps[right] = Some(String::new());
                        } else {
                            fallback = true;
                            break;
                        }
                    }
                    left = 0;
                }
            }
            let phonemes = if fallback {
                let word = w.concat();
                let p = self.fallback(&word);
                ctx = Ctx { future_vowel: next_vowel(ctx.future_vowel, Some(&p)), next_is_word: true };
                p
            } else if w.len() == 1 {
                ps[0].clone().unwrap_or_default()
            } else {
                resolve_group(&w, ps)
            };
            toks[i].ps = Some(phonemes);
        }
        let out: String = toks.iter().map(|t| format!("{}{}", t.ps.as_deref().unwrap_or(""), t.ws)).collect();
        out.trim().replace('ɾ', "T").replace('ʔ', "t")
    }

    /// A word misaki would give to eSpeak NG (GPL, not shipped), mostly
    /// names: CMUdict's pronunciation, else as pinyin when it spells pinyin
    /// syllables (Zhen, Huang, Mingrui), else the longest pieces the lexicon
    /// knows (four letters or more) and letter rules; one primary stress.
    pub fn fallback(&self, word: &str) -> String {
        let word = word.replace(['‘', '’'], "'");
        if let Some(stem) = word.strip_suffix("'s").or_else(|| word.strip_suffix("s'")).filter(|s| !s.is_empty()) {
            return plural(Some(self.fallback(stem))).unwrap_or_default();
        }
        let mut out = String::new();
        let mut pieces: Vec<String> = Vec::new();
        let mut current = String::new();
        for c in word.chars() {
            if c.is_alphanumeric() {
                current.push(c);
            } else if !current.is_empty() {
                pieces.push(std::mem::take(&mut current));
            }
        }
        if !current.is_empty() {
            pieces.push(current);
        }
        for piece in pieces {
            if piece.chars().all(|c| c.is_ascii_digit()) {
                if let Some(p) = self.get_number(&piece, None, false) {
                    out.push_str(&p);
                }
                continue;
            }
            let letters: Vec<char> = piece.to_lowercase().nfd().filter(|c| c.is_ascii_alphabetic()).collect();
            if letters.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push(' ');
            }
            let spelled: String = letters.iter().collect();
            let read = self
                .cmudict
                .get(&spelled)
                .map(|arpabet| from_arpabet(arpabet))
                .or_else(|| pinyin(&spelled))
                .unwrap_or_else(|| self.sound_out(&letters));
            out.push_str(&read);
        }
        // One primary stress: the first; others secondary.
        let mut seen = false;
        let out: String = out
            .chars()
            .map(|c| {
                if c == PRIMARY {
                    if seen {
                        return SECONDARY;
                    }
                    seen = true;
                }
                c
            })
            .collect();
        if seen || !out.chars().any(|c| VOWELS.contains(c)) {
            return out;
        }
        apply_stress(Some(out.clone()), Some(2.)).unwrap_or(out)
    }

    fn sound_out(&self, letters: &[char]) -> String {
        let mut out = String::new();
        let mut i = 0;
        while i < letters.len() {
            // The longest known word starting here, of four letters or more.
            let mut known = None;
            for end in (i + 4..=letters.len()).rev() {
                let piece: String = letters[i..end].iter().collect();
                if let Some(p) = self.gold.get(&piece).and_then(|e| e.tag("DEFAULT")) {
                    known = Some((end, p));
                    break;
                }
            }
            if let Some((end, p)) = known {
                out.push_str(&p);
                i = end;
                continue;
            }
            let (used, p) = letter_rule(letters, i);
            out.push_str(p);
            i += used;
        }
        out
    }
}

impl Default for Phonemizer {
    fn default() -> Self {
        Phonemizer::new()
    }
}

/// CMUdict's ARPAbet as misaki writes American English: the stress mark
/// before its vowel, stressed ER as ɜɹ and unstressed as əɹ, AH as ʌ or ə.
fn from_arpabet(arpabet: &str) -> String {
    let mut out = String::new();
    for phone in arpabet.split_whitespace() {
        let (base, stress) = match phone.as_bytes().last() {
            Some(d @ b'0'..=b'2') => (&phone[..phone.len() - 1], Some(d - b'0')),
            _ => (phone, None),
        };
        match stress {
            Some(1) => out.push(PRIMARY),
            Some(2) => out.push(SECONDARY),
            _ => {}
        }
        out.push_str(match (base, stress) {
            ("AA", _) => "ɑ",
            ("AE", _) => "æ",
            ("AH", Some(0)) => "ə",
            ("AH", _) => "ʌ",
            ("AO", _) => "ɔ",
            ("AW", _) => "W",
            ("AY", _) => "I",
            ("EH", _) => "ɛ",
            ("ER", Some(0)) => "əɹ",
            ("ER", _) => "ɜɹ",
            ("EY", _) => "A",
            ("IH", _) => "ɪ",
            ("IY", _) => "i",
            ("OW", _) => "O",
            ("OY", _) => "Y",
            ("UH", _) => "ʊ",
            ("UW", _) => "u",
            ("B", _) => "b",
            ("CH", _) => "ʧ",
            ("D", _) => "d",
            ("DH", _) => "ð",
            ("F", _) => "f",
            ("G", _) => "ɡ",
            ("HH", _) => "h",
            ("JH", _) => "ʤ",
            ("K", _) => "k",
            ("L", _) => "l",
            ("M", _) => "m",
            ("N", _) => "n",
            ("NG", _) => "ŋ",
            ("P", _) => "p",
            ("R", _) => "ɹ",
            ("S", _) => "s",
            ("SH", _) => "ʃ",
            ("T", _) => "t",
            ("TH", _) => "θ",
            ("V", _) => "v",
            ("W", _) => "w",
            ("Y", _) => "j",
            ("Z", _) => "z",
            ("ZH", _) => "ʒ",
            _ => "",
        });
    }
    out
}

const PINYIN_INITIALS: [&str; 23] =
    ["zh", "ch", "sh", "b", "p", "m", "f", "d", "t", "n", "l", "g", "k", "h", "j", "q", "x", "r", "z", "c", "s", "y", "w"];
const PINYIN_FINALS: [&str; 35] = [
    "iang", "iong", "uang", "ang", "eng", "ong", "ian", "iao", "ing", "uai", "uan", "ai", "ei", "ao", "ou", "an", "en", "er", "ia", "ie",
    "iu", "in", "ua", "uo", "ui", "un", "ue", "a", "o", "e", "i", "u", "v", "ve", "van",
];

/// One pinyin syllable read as an English reader says it, or None when
/// `initial` + `fin` isn't one.
fn pinyin_syllable(initial: &str, fin: &str) -> Option<String> {
    let palatal = matches!(initial, "j" | "q" | "x");
    let starts = |s: &str| fin.starts_with(s);
    // Which finals go with which initials (loosely: names, not a checker).
    let valid = match initial {
        "" => matches!(fin, "a" | "ai" | "an" | "ang" | "ao" | "e" | "ei" | "en" | "eng" | "er" | "o" | "ou"),
        "j" | "q" | "x" => starts("i") || matches!(fin, "u" | "uan" | "ue" | "un"),
        "y" => matches!(fin, "a" | "ao" | "an" | "ang" | "e" | "i" | "in" | "ing" | "o" | "ong" | "ou" | "u" | "uan" | "ue" | "un"),
        "w" => matches!(fin, "a" | "ai" | "an" | "ang" | "ei" | "en" | "eng" | "o" | "u"),
        "z" | "c" | "s" | "zh" | "ch" | "sh" | "r" => !starts("i") || fin == "i",
        "b" | "p" | "m" | "f" => !matches!(fin, "ong" | "ua" | "uo" | "uai" | "uan" | "uang" | "ui" | "un" | "ue" | "er" | "iong"),
        _ => fin != "er" && !fin.starts_with('v'),
    } && !(fin.starts_with('v') && !matches!(initial, "n" | "l"));
    if !valid {
        return None;
    }
    let onset = match initial {
        "zh" | "j" => "ʤ",
        "ch" | "q" => "ʧ",
        "sh" | "x" => "ʃ",
        "z" => "dz",
        "c" => "ts",
        "r" => "ɹ",
        "g" => "ɡ",
        "y" | "w" => "",
        other => other,
    };
    let rhyme = match (initial, fin) {
        ("y", "i" | "in" | "ing") | ("w", "u") => match fin {
            "i" => "i",
            "in" => "in",
            "ing" => "iŋ",
            _ => "u",
        },
        ("y", "an") => "jɛn",
        ("y", "e") => "jɛ",
        ("y", "u") => "ju",
        ("y", "uan") => "jwɛn",
        ("y", "ue") => "jwɛ",
        ("y", "un") => "jʊn",
        ("z" | "c" | "s", "i") => "ə",
        ("zh" | "ch" | "sh" | "r", "i") => "ɜɹ",
        (_, "uan") if palatal => "wɛn",
        (_, "un") if palatal => "jʊn",
        (_, "ue" | "ve") => "wɛ",
        (_, "v") => "ju",
        (_, "van") => "jwɛn",
        (_, fin) => match fin {
            "a" => "ɑ",
            "o" => "ɔ",
            "e" => "ə",
            "i" => "i",
            "u" => "u",
            "ai" => "I",
            "ei" => "A",
            "ao" => "W",
            "ou" => "O",
            "an" => "ɑn",
            "en" => "ən",
            "ang" => "ɑŋ",
            "eng" => "əŋ",
            "ong" => "ʊŋ",
            "er" => "ɑɹ",
            "ia" => "jɑ",
            "ie" => "jɛ",
            "iao" => "jW",
            "iu" => "jO",
            "ian" => "jɛn",
            "in" => "in",
            "iang" => "jɑŋ",
            "ing" => "iŋ",
            "iong" => "jʊŋ",
            "ua" => "wɑ",
            "uo" => "wɔ",
            "uai" => "wI",
            "ui" => "wA",
            "un" => "wən",
            "uang" => "wɑŋ",
            _ => return None,
        },
    };
    let glide = if initial == "y" && !rhyme.starts_with(['j', 'i']) {
        "j"
    } else if initial == "w" && !rhyme.starts_with('u') && !rhyme.starts_with('w') {
        "w"
    } else {
        ""
    };
    // The stress mark goes before the vowel, after any glide.
    let (lead, vowel) = match rhyme.find(|c: char| VOWELS.contains(c)) {
        Some(at) => rhyme.split_at(at),
        None => ("", rhyme),
    };
    Some(format!("{onset}{glide}{lead}\u{0}{vowel}"))
}

/// A word that spells pinyin syllables (fewest syllables wins), each read as
/// an English reader says it: the first stressed, the rest half-stressed.
fn pinyin(word: &str) -> Option<String> {
    let n = word.len();
    if n < 2 || !word.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    // best[i]: the fewest syllables spelling word[..i], and their sounds.
    let mut best: Vec<Option<Vec<String>>> = vec![None; n + 1];
    best[0] = Some(Vec::new());
    for i in 0..n {
        let Some(before) = best[i].clone() else { continue };
        let rest = &word[i..];
        let initials = PINYIN_INITIALS.iter().copied().filter(|p| rest.starts_with(p)).chain([""]);
        for initial in initials {
            for fin in PINYIN_FINALS {
                if !rest[initial.len()..].starts_with(fin) {
                    continue;
                }
                let Some(sound) = pinyin_syllable(initial, fin) else { continue };
                let end = i + initial.len() + fin.len();
                if best[end].as_ref().is_none_or(|b| b.len() > before.len() + 1) {
                    let mut next = before.clone();
                    next.push(sound);
                    best[end] = Some(next);
                }
            }
        }
    }
    let syllables = best[n].take()?;
    Some(syllables.iter().enumerate().map(|(i, s)| s.replace('\u{0}', if i == 0 { "ˈ" } else { "ˌ" })).collect::<Vec<_>>().join(""))
}

/// English spelling to misaki phonemes, a grapheme at a time, for words no
/// dictionary holds. The first vowel sound takes the primary stress.
fn letter_rule(letters: &[char], i: usize) -> (usize, &'static str) {
    let rest: String = letters[i..].iter().take(4).collect();
    let next = letters.get(i + 1).copied();
    let at_end = |n: usize| i + n >= letters.len();
    let vowel = |c: Option<char>| c.is_some_and(|c| "aeiouy".contains(c));
    const DIGRAPHS: &[(&str, &str)] = &[
        ("tch", "ʧ"),
        ("sch", "sk"),
        ("igh", "ˈI"),
        ("eau", "ˈO"),
        ("th", "θ"),
        ("sh", "ʃ"),
        ("ch", "ʧ"),
        ("ph", "f"),
        ("gh", "ɡ"),
        ("ck", "k"),
        ("ng", "ŋ"),
        ("qu", "kw"),
        ("wh", "w"),
        ("wr", "ɹ"),
        ("kn", "n"),
        ("ee", "ˈi"),
        ("ea", "ˈi"),
        ("ie", "ˈi"),
        ("oo", "ˈu"),
        ("ou", "ˈW"),
        ("ow", "ˈO"),
        ("oa", "ˈO"),
        ("oi", "ˈY"),
        ("oy", "ˈY"),
        ("ai", "ˈA"),
        ("ay", "ˈA"),
        ("ei", "ˈA"),
        ("ey", "ˈA"),
        ("au", "ˈɔ"),
        ("aw", "ˈɔ"),
        ("ue", "ˈu"),
        ("ui", "ˈu"),
        ("ar", "ˈɑɹ"),
        ("er", "əɹ"),
        ("ir", "ˈɜɹ"),
        ("ur", "ˈɜɹ"),
        ("or", "ˈɔɹ"),
    ];
    for (graph, sound) in DIGRAPHS {
        if rest.starts_with(graph) && !(graph.len() == 2 && *graph == "ng" && vowel(letters.get(i + 2).copied())) {
            return (graph.len(), sound);
        }
    }
    let c = letters[i];
    let sound = match c {
        'a' => "ˈæ",
        'e' if at_end(1) && i > 0 => "",
        'e' => "ˈɛ",
        'i' => "ˈɪ",
        'o' => "ˈɑ",
        'u' => "ˈʌ",
        'y' if i == 0 && vowel(next) => "j",
        'y' if at_end(1) => "i",
        'y' => "ˈɪ",
        'c' if next.is_some_and(|n| "eiy".contains(n)) => "s",
        'c' | 'k' | 'q' => "k",
        'g' if next.is_some_and(|n| "eiy".contains(n)) && !at_end(2) => "ʤ",
        'g' => "ɡ",
        'j' => "ʤ",
        'x' if i == 0 => "z",
        'x' => "ks",
        'r' => "ɹ",
        's' if i > 0 && at_end(1) && vowel(letters.get(i - 1).copied()) => "z",
        'b' => "b",
        'd' => "d",
        'f' => "f",
        'h' => "h",
        'l' => "l",
        'm' => "m",
        'n' => "n",
        'p' => "p",
        's' => "s",
        't' => "t",
        'v' => "v",
        'w' => "w",
        'z' => "z",
        _ => "",
    };
    // A doubled consonant sounds once.
    if next == Some(c) && !"aeiou".contains(c) {
        return (2, sound);
    }
    (1, sound)
}

fn next_vowel(future_vowel: Option<bool>, ps: Option<&str>) -> Option<bool> {
    if let Some(ps) = ps {
        for c in ps.chars() {
            if VOWELS.contains(c) || CONSONANTS.contains(c) || NON_QUOTE_PUNCTS.contains(c) {
                return if NON_QUOTE_PUNCTS.contains(c) { None } else { Some(VOWELS.contains(c)) };
            }
        }
    }
    future_vowel
}

/// `G2P.resolve_tokens` + `merge_tokens`: a sub-token group's phonemes.
fn resolve_group(subs: &[String], mut ps: Vec<Option<String>>) -> String {
    let text = subs.concat();
    let mut kinds = std::collections::HashSet::new();
    for c in text.chars().filter(|c| !SUBTOKEN_JUNKS.contains(*c)) {
        kinds.insert(if c.is_alphabetic() {
            0
        } else if c.is_ascii_digit() {
            1
        } else {
            2
        });
    }
    let prespace = text.contains('/') || kinds.len() > 1;
    if !prespace {
        let mut idx: Vec<(usize, usize, usize)> = ps
            .iter()
            .enumerate()
            .filter(|(_, p)| p.as_deref().is_some_and(|p| !p.is_empty()))
            .map(|(i, p)| {
                let p = p.as_deref().unwrap_or("");
                (usize::from(p.contains(PRIMARY)), stress_weight(p), i)
            })
            .collect();
        if idx.len() == 2 && len(&subs[idx[0].2]) == 1 {
            let i = idx[1].2;
            ps[i] = apply_stress(ps[i].take(), Some(-0.5));
        } else if idx.len() >= 2 && idx.iter().map(|x| x.0).sum::<usize>() > idx.len().div_ceil(2) {
            idx.sort();
            let half = idx.len() >> 1;
            for &(_, _, i) in &idx[..half] {
                ps[i] = apply_stress(ps[i].take(), Some(-0.5));
            }
        }
    }
    let mut out = String::new();
    for (i, p) in ps.into_iter().enumerate() {
        let p = p.unwrap_or_default();
        if i > 0 && prespace && !out.is_empty() && !out.ends_with(char::is_whitespace) && !p.is_empty() {
            out.push(' ');
        }
        out.push_str(&p);
    }
    out
}

// ---- tokens ----

#[derive(Clone, Debug, Default)]
struct Token {
    punct: bool,
    ps: Option<String>,
    subs: Vec<String>,
    ws: &'static str,
    currency: Option<String>,
}

const PRE: &str = "\"“‘([{$£€";
const POST: &str = "\"”)]}.,;:!?…";

/// The spaCy-like split: whitespace chunks; opening quotes, brackets and
/// currency peeled off the front; closing punctuation off the back unless
/// the chunk is an abbreviation; dashes and ellipses split out; the rest
/// through misaki's subtokenizer into groups.
fn tokenize(text: &str) -> Vec<Token> {
    let mut toks: Vec<Token> = Vec::new();
    let mut quote_open = false;
    let punct = |toks: &mut Vec<Token>, ps: &str| toks.push(Token { punct: true, ps: Some(ps.to_owned()), ..Default::default() });
    let abbrevs: Vec<&str> = ABBREVS.split(' ').collect();
    // `(\S+)(\s*)`
    let mut chunks: Vec<(&str, bool)> = Vec::new();
    {
        let mut rest = text;
        while let Some(start) = rest.find(|c: char| !c.is_whitespace()) {
            rest = &rest[start..];
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let after = &rest[end..];
            let ws = after.starts_with(char::is_whitespace);
            chunks.push((&rest[..end], ws));
            rest = after;
        }
    }
    for (chunk, ws) in chunks {
        let mut c = chunk;
        let mut tail_puncts: Vec<(String, Option<&'static str>)> = Vec::new();
        while let Some(first) = c.chars().next().filter(|f| PRE.contains(*f)) {
            let s = first.to_string();
            if currency_units(&s).is_some() {
                toks.push(Token { punct: true, ps: Some(String::new()), currency: Some(s), ..Default::default() });
            } else {
                let ps = if first == '"' {
                    let closing = quote_open && c[1..].chars().all(|ch| !ch.is_alphabetic() && !ch.is_ascii_digit());
                    quote_open = !closing;
                    if quote_open { "“" } else { "”" }
                } else if first == '“' || first == '‘' {
                    quote_open = true;
                    "“"
                } else if "([{".contains(first) {
                    "("
                } else {
                    ""
                };
                punct(&mut toks, ps);
            }
            c = &c[first.len_utf8()..];
        }
        while let Some(l) = last(c).filter(|l| POST.contains(*l)) {
            let body = drop_last(c, 1);
            if l == '.' && (INITIALS.is_match(body) || (body.len() == 1 && is_ascii_alpha(body)) || abbrevs.contains(&body)) {
                break;
            }
            if l == '.' && c.ends_with("...") {
                tail_puncts.insert(0, ("...".to_owned(), Some("...")));
                c = drop_last(c, 3);
                continue;
            }
            let ps = if l == '"' || l == '”' {
                None
            } else if ")]}".contains(l) {
                Some(")")
            } else if PUNCTS.contains(l) {
                Some(match l {
                    ';' => ";",
                    ':' => ":",
                    ',' => ",",
                    '.' => ".",
                    '!' => "!",
                    '?' => "?",
                    '—' => "—",
                    '…' => "…",
                    _ => "",
                })
            } else {
                Some("")
            };
            tail_puncts.insert(0, (l.to_string(), ps));
            c = body;
        }
        for piece in split_dashes(c) {
            if piece.is_empty() {
                continue;
            }
            if matches!(piece, "—" | "–" | "…" | "--") {
                punct(&mut toks, if piece == "…" { "…" } else { "—" });
                continue;
            }
            if piece == "-" {
                punct(&mut toks, "—");
                continue;
            }
            let subs: Vec<String> = SUBTOKEN.find_iter(piece).filter_map(Result::ok).map(|m| m.as_str().to_owned()).collect();
            let joins = toks.last().is_some_and(|t| !t.punct && t.ws.is_empty());
            if !joins {
                toks.push(Token::default());
            }
            toks.last_mut().unwrap().subs.extend(subs);
        }
        for (_, ps) in tail_puncts {
            let ps = match ps {
                Some(ps) => ps,
                None => {
                    quote_open = false;
                    "”"
                }
            };
            punct(&mut toks, ps);
        }
        if ws && let Some(t) = toks.last_mut() {
            t.ws = " ";
        }
    }
    // Currency: the last number-like token after $ / £ / €.
    let numeric = |t: Option<&Token>| {
        t.is_some_and(|t| {
            !t.punct
                && (t.subs.first().is_some_and(|s| s.bytes().any(|b| b.is_ascii_digit()))
                    || ["hundred", "thousand", "million", "billion", "trillion"].contains(&lower(&t.subs.concat()).as_str()))
        })
    };
    for i in 0..toks.len() {
        if toks[i].punct
            && let Some(currency) = toks[i].currency.clone()
        {
            let mut j = i + 1;
            while numeric(toks.get(j + 1)) {
                j += 1;
            }
            if numeric(toks.get(j)) {
                toks[j].currency = Some(currency);
            }
        }
    }
    toks
}

/// `c.split(/(—|–|…|--)/)`: pieces with the separators kept.
fn split_dashes(c: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < c.len() {
        let rest = &c[i..];
        let sep = ["—", "–", "…", "--"].into_iter().find(|s| rest.starts_with(s));
        if let Some(sep) = sep {
            out.push(&c[start..i]);
            out.push(&c[i..i + sep.len()]);
            i += sep.len();
            start = i;
        } else {
            i += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    out.push(&c[start..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_as_num2words() {
        assert_eq!(cardinal(1250), ["one", "thousand", "two", "hundred", "fifty"]);
        assert_eq!(year(1990), ["nineteen", "ninety"]);
        assert_eq!(year(2005), ["two", "thousand", "five"]);
        assert_eq!(year(1905), ["nineteen", "oh", "five"]);
        assert_eq!(ordinal(21), ["twenty", "first"]);
        assert_eq!(ordinal(40), ["fortieth"]);
    }

    #[test]
    fn unknown_words_read_from_cmudict_pinyin_or_letters() {
        let p = Phonemizer::new();
        assert_eq!(from_arpabet("K L AY1 N"), "klˈIn");
        assert_eq!(from_arpabet("L EH1 N ER0 D"), "lˈɛnəɹd");
        assert_eq!(p.fallback("Klein"), "klˈIn");
        assert_eq!(p.fallback("Klein’s"), "klˈInz");
        assert_eq!(pinyin("zhen").as_deref(), Some("ʤˈən"));
        assert_eq!(pinyin("huang").as_deref(), Some("hwˈɑŋ"));
        assert_eq!(pinyin("mingrui").as_deref(), Some("mˈiŋɹwˌA"));
        assert_eq!(pinyin("xiao").as_deref(), Some("ʃjˈW"));
        assert_eq!(pinyin("longsword"), None);
        assert_eq!(pinyin("klein"), None);
        // Names in a sentence: no eSpeak, still spoken (CMUdict first: its "Zi"
        // is "zee").
        let ps = p.phonemize("Zhen Zi met Klein at Backlund.");
        assert_eq!(ps, "ʤˈən zˈi mˈɛt klˈIn æt bˈæklənd.");
    }

    #[test]
    fn dashes_split_with_separators() {
        assert_eq!(split_dashes("a—b--c"), ["a", "—", "b", "--", "c"]);
        assert_eq!(split_dashes("well-known"), ["well-known"]);
    }
}
