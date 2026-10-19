//! An approximation of the ICU root collation that `Intl.Collator` and
//! `String.prototype.localeCompare` use in the Electron app.
//!
//! What it reproduces:
//! - CLDR root group order: whitespace, punctuation and symbols (ASCII in
//!   CLDR's exact order, others by code point), digits, then letters.
//! - Letters compare by base letter: canonical decomposition, combining
//!   marks dropped, lowercase. `numeric` compares ASCII digit runs by value.
//! - `Base` sensitivity stops there (`sensitivity: 'base'`); `Variant`
//!   (`localeCompare`'s default) breaks ties by accents (unaccented first),
//!   then case (lowercase first).
//!
//! What it doesn't: script-specific orders beyond code point order,
//! contractions and expansions (`æ`, `ß`), completely ignorable characters.

use std::cmp::Ordering;

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sensitivity {
    Base,
    Variant,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Collator {
    pub numeric: bool,
    pub sensitivity: Sensitivity,
}

/// `new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' })`.
pub(crate) const NAMES: Collator = Collator {
    numeric: true,
    sensitivity: Sensitivity::Base,
};
/// `a.localeCompare(b)`.
pub(crate) const LOCALE: Collator = Collator {
    numeric: false,
    sensitivity: Sensitivity::Variant,
};

/// CLDR root order of ASCII punctuation and symbols.
const ASCII_PUNCTUATION: &str = "_-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";
const ASCII_SPACE: &str = "\t\n\u{0B}\u{0C}\r ";

#[derive(Clone, Debug, PartialEq, Eq)]
enum Primary {
    /// `(group, weight)`: 0 whitespace, 1 punctuation/symbols, 2 a digit
    /// (non-numeric mode), 3 letters and everything else.
    Char(u8, u32),
    /// A digit run's value, without leading zeros (numeric mode).
    Number(String),
}

impl Primary {
    fn group(&self) -> u8 {
        match self {
            Primary::Char(group, _) => *group,
            Primary::Number(_) => 2,
        }
    }
}

impl Ord for Primary {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Primary::Number(a), Primary::Number(b)) => {
                a.len().cmp(&b.len()).then_with(|| a.cmp(b))
            }
            (Primary::Char(ga, a), Primary::Char(gb, b)) => ga.cmp(gb).then(a.cmp(b)),
            // A digit run sorts against a lone digit (impossible in one
            // mode) or another group by group.
            _ => self.group().cmp(&other.group()).then(Ordering::Equal),
        }
    }
}

impl PartialOrd for Primary {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Debug)]
struct Element {
    primary: Primary,
    accents: Vec<char>,
    upper: bool,
}

fn elements(text: &str, numeric: bool) -> Vec<Element> {
    let mut result: Vec<Element> = Vec::new();
    let chars: Vec<char> = text.nfd().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if is_combining_mark(c) {
            if let Some(last) = result.last_mut() {
                last.accents.push(c);
            }
            i += 1;
            continue;
        }
        if numeric && c.is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            let digits: String = chars[start..i].iter().collect();
            let value = digits.trim_start_matches('0');
            result.push(Element {
                primary: Primary::Number(value.to_string()),
                accents: Vec::new(),
                upper: false,
            });
            continue;
        }
        let primary = if let Some(rank) = ASCII_SPACE.find(c) {
            Primary::Char(0, rank as u32)
        } else if c.is_whitespace() || crate::text::is_js_space(c) {
            Primary::Char(0, 100 + c as u32)
        } else if let Some(rank) = ASCII_PUNCTUATION.find(c) {
            Primary::Char(1, rank as u32)
        } else if c.is_ascii_digit() {
            Primary::Char(2, c as u32)
        } else if c.is_alphanumeric() {
            Primary::Char(3, c.to_lowercase().next().unwrap_or(c) as u32)
        } else {
            Primary::Char(1, 100 + c as u32)
        };
        result.push(Element {
            primary,
            accents: Vec::new(),
            upper: c.is_uppercase(),
        });
        i += 1;
    }
    result
}

/// A string's collation elements, compared as [`Collator::compare`]
/// compares the strings: precomputed, so a sort builds each once.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CollationKey {
    primary: Vec<Primary>,
    accents: Vec<Vec<char>>,
    upper: Vec<bool>,
}

impl Collator {
    /// The key that orders as `compare` does (`Variant` sensitivity).
    pub(crate) fn key(&self, text: &str) -> CollationKey {
        let elements = elements(text, self.numeric);
        CollationKey {
            primary: elements.iter().map(|e| e.primary.clone()).collect(),
            accents: elements.iter().map(|e| e.accents.clone()).collect(),
            upper: elements.iter().map(|e| e.upper).collect(),
        }
    }

    pub(crate) fn compare(&self, a: &str, b: &str) -> Ordering {
        if a == b {
            return Ordering::Equal;
        }
        let ea = elements(a, self.numeric);
        let eb = elements(b, self.numeric);
        let primary = ea
            .iter()
            .map(|e| &e.primary)
            .cmp(eb.iter().map(|e| &e.primary));
        if primary != Ordering::Equal || self.sensitivity == Sensitivity::Base {
            return primary;
        }
        let secondary = ea
            .iter()
            .map(|e| &e.accents)
            .cmp(eb.iter().map(|e| &e.accents));
        if secondary != Ordering::Equal {
            return secondary;
        }
        ea.iter().map(|e| e.upper).cmp(eb.iter().map(|e| e.upper))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_numeric_order() {
        let mut names = vec!["b10", "B2", "a", "Ä", "_x", "1", "zeta", "Zeta"];
        names.sort_by(|a, b| NAMES.compare(a, b));
        assert_eq!(names, ["_x", "1", "a", "Ä", "B2", "b10", "zeta", "Zeta"]);
        assert_eq!(NAMES.compare("Lesson", "lesson"), Ordering::Equal);
        assert_eq!(NAMES.compare("Rank", "Rank oldest"), Ordering::Less);
    }

    #[test]
    fn keys_order_as_compare_does() {
        let words = ["a", "A", "é", "e", "f", "item10", "item2", "_x", "B2", "b10", "Ä", "zeta", "Zeta", "a b", "ab", "1", "", "ünï", "uni"];
        for a in words {
            for b in words {
                assert_eq!(LOCALE.key(a).cmp(&LOCALE.key(b)), LOCALE.compare(a, b), "{a} {b}");
            }
        }
    }

    #[test]
    fn locale_tie_breaks() {
        assert_eq!(LOCALE.compare("a", "A"), Ordering::Less);
        assert_eq!(LOCALE.compare("e", "é"), Ordering::Less);
        assert_eq!(LOCALE.compare("é", "f"), Ordering::Less);
        assert_eq!(LOCALE.compare("item10", "item2"), Ordering::Less);
    }
}
