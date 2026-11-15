//! English natural dates: a port of chrono-node 2.10.1's casual English
//! configuration (`chrono.casual`, MIT, Wanasit Tanakitrungruang), with the
//! Tasks applet's extra parser for Todoist's abbreviations and week words
//! (`src/tasks/quick-add.ts`). Quick-add reads only the first result's
//! components (`get`, `isCertain`), index and text, so that is what this
//! keeps; the timezone offset matters only where chrono's refiners compare
//! dates.
//!
//! The parsers and refiners run in chrono's order, with its regular
//! expressions translated to `fancy_regex` (JavaScript's `\w`, `\W`, `\d`
//! and `\b` are ASCII, so they are spelled out). As in chrono, each parser
//! searches the text from where its last match ended, re-anchoring `^` there.
//! Positions are UTF-8 byte offsets; lengths that chrono compares use UTF-16
//! units.

use crate::js_date::{JsDate, Zone};
use fancy_regex::Regex;
use std::sync::OnceLock;

const AM: i64 = 0;
const PM: i64 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Component {
    Day = 0,
    Month,
    Year,
    Hour,
    Minute,
    Second,
    Millisecond,
    Weekday,
    Meridiem,
    TimezoneOffset,
}
use Component::*;

/// `ParsingComponents`: known and implied values with chrono's tags.
#[derive(Clone, Debug)]
pub struct Components {
    known: [Option<i64>; 10],
    implied: [Option<i64>; 10],
    reference: JsDate,
    tags: Vec<&'static str>,
}

/// `Duration` keys present in a time-unit phrase (`"hour" in duration`).
#[derive(Clone, Copy, Debug, Default)]
struct Duration {
    year: Option<f64>,
    quarter: Option<f64>,
    month: Option<f64>,
    week: Option<f64>,
    day: Option<f64>,
    hour: Option<f64>,
    minute: Option<f64>,
    second: Option<f64>,
    millisecond: Option<f64>,
}

impl Duration {
    fn reversed(mut self) -> Duration {
        for value in [
            &mut self.year,
            &mut self.quarter,
            &mut self.month,
            &mut self.week,
            &mut self.day,
            &mut self.hour,
            &mut self.minute,
            &mut self.second,
            &mut self.millisecond,
        ] {
            if let Some(v) = value {
                *v = -*v;
            }
        }
        self
    }
    fn set(&mut self, unit: &str, value: f64) {
        let slot = match unit {
            "year" => &mut self.year,
            "quarter" => &mut self.quarter,
            "month" => &mut self.month,
            "week" => &mut self.week,
            "day" => &mut self.day,
            "hour" => &mut self.hour,
            "minute" => &mut self.minute,
            "second" => &mut self.second,
            _ => &mut self.millisecond,
        };
        *slot = Some(value);
    }
}

fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

/// `addDuration`, which also folds fractions into the next smaller unit of
/// `duration` (callers then test which keys it has).
fn add_duration(reference: JsDate, duration: &mut Duration) -> JsDate {
    let mut date = reference;
    if let Some(year) = duration.year {
        let floor = year.floor();
        date.set_full_year(date.full_year() + floor as i64);
        let fraction = year - floor;
        if fraction > 0. {
            duration.month = Some(duration.month.unwrap_or(0.) + fraction * 12.);
        }
    }
    if let Some(quarter) = duration.quarter {
        date.set_month(date.month() + quarter.floor() as i64 * 3);
    }
    if let Some(month) = duration.month {
        let floor = month.floor();
        date.set_month(date.month() + floor as i64);
        let fraction = month - floor;
        if fraction > 0. {
            duration.week = Some(duration.week.unwrap_or(0.) + fraction * 4.);
        }
    }
    if let Some(week) = duration.week {
        let floor = week.floor();
        date.set_date(date.date() + floor as i64 * 7);
        let fraction = week - floor;
        if fraction > 0. {
            duration.day = Some(duration.day.unwrap_or(0.) + js_round(fraction * 7.));
        }
    }
    if let Some(day) = duration.day {
        let floor = day.floor();
        date.set_date(date.date() + floor as i64);
        let fraction = day - floor;
        if fraction > 0. {
            duration.hour = Some(duration.hour.unwrap_or(0.) + js_round(fraction * 24.));
        }
    }
    if let Some(hour) = duration.hour {
        let floor = hour.floor();
        date.set_hours(date.hours() + floor as i64);
        let fraction = hour - floor;
        if fraction > 0. {
            duration.minute = Some(duration.minute.unwrap_or(0.) + js_round(fraction * 60.));
        }
    }
    if let Some(minute) = duration.minute {
        let floor = minute.floor();
        date.set_minutes(date.minutes() + floor as i64);
        let fraction = minute - floor;
        if fraction > 0. {
            duration.second = Some(duration.second.unwrap_or(0.) + js_round(fraction * 60.));
        }
    }
    if let Some(second) = duration.second {
        let floor = second.floor();
        date.set_seconds(date.seconds() + floor as i64);
        let fraction = second - floor;
        if fraction > 0. {
            duration.millisecond = Some(duration.millisecond.unwrap_or(0.) + js_round(fraction * 1000.));
        }
    }
    if let Some(ms) = duration.millisecond {
        date.set_milliseconds(date.milliseconds() + ms.floor() as i64);
    }
    date
}

fn add_days(date: JsDate, days: i64) -> JsDate {
    add_duration(date, &mut Duration { day: Some(days as f64), ..Duration::default() })
}

impl Components {
    fn new(reference: JsDate, known: &[(Component, i64)]) -> Components {
        let mut c = Components { known: [None; 10], implied: [None; 10], reference, tags: Vec::new() };
        for &(key, value) in known {
            c.known[key as usize] = Some(value);
        }
        c.imply(Day, reference.date());
        c.imply(Month, reference.month() + 1);
        c.imply(Year, reference.full_year());
        c.imply(Hour, 12);
        c.imply(Minute, 0);
        c.imply(Second, 0);
        c.imply(Millisecond, 0);
        c
    }

    pub fn get(&self, key: Component) -> Option<i64> {
        self.known[key as usize].or(self.implied[key as usize])
    }
    /// `get` as JavaScript arithmetic reads it (`null` is 0).
    fn num(&self, key: Component) -> i64 {
        self.get(key).unwrap_or(0)
    }
    pub fn is_certain(&self, key: Component) -> bool {
        self.known[key as usize].is_some()
    }
    fn imply(&mut self, key: Component, value: i64) -> &mut Self {
        if self.known[key as usize].is_none() {
            self.implied[key as usize] = Some(value);
        }
        self
    }
    fn assign(&mut self, key: Component, value: i64) -> &mut Self {
        self.known[key as usize] = Some(value);
        self.implied[key as usize] = None;
        self
    }
    fn delete(&mut self, key: Component) {
        self.known[key as usize] = None;
        self.implied[key as usize] = None;
    }
    fn tag(&mut self, tag: &'static str) -> &mut Self {
        if !self.tags.contains(&tag) {
            self.tags.push(tag);
        }
        self
    }
    fn certain(&self) -> Vec<Component> {
        [Day, Month, Year, Hour, Minute, Second, Millisecond, Weekday, Meridiem, TimezoneOffset]
            .into_iter()
            .filter(|key| self.is_certain(*key))
            .collect()
    }

    fn is_only_date(&self) -> bool {
        !self.is_certain(Hour) && !self.is_certain(Minute) && !self.is_certain(Second)
    }
    fn is_only_time(&self) -> bool {
        !self.is_certain(Weekday) && !self.is_certain(Day) && !self.is_certain(Month) && !self.is_certain(Year)
    }
    fn is_only_weekday(&self) -> bool {
        self.is_certain(Weekday) && !self.is_certain(Day) && !self.is_certain(Month)
    }
    fn is_date_with_unknown_year(&self) -> bool {
        self.is_certain(Month) && !self.is_certain(Year)
    }

    fn is_valid_date(&self) -> bool {
        let year = self.num(Year);
        let mut date = JsDate::utc(
            self.reference.zone,
            year,
            self.num(Month) - 1,
            self.num(Day),
            self.num(Hour),
            self.num(Minute),
            self.num(Second),
            self.num(Millisecond),
        );
        date.set_utc_full_year(year);
        if date.utc_full_year() != year || date.utc_month() != self.num(Month) - 1 || date.utc_date() != self.num(Day) {
            return false;
        }
        if self.get(Hour).is_some_and(|hour| date.utc_hours() != hour) {
            return false;
        }
        if self.get(Minute).is_some_and(|minute| date.utc_minutes() != minute) {
            return false;
        }
        true
    }

    fn date_without_timezone(&self) -> JsDate {
        let year = self.num(Year);
        let mut date = JsDate::local(
            self.reference.zone,
            year,
            self.num(Month) - 1,
            self.num(Day),
            self.num(Hour),
            self.num(Minute),
            self.num(Second),
            self.num(Millisecond),
        );
        date.set_full_year(year);
        date
    }

    /// `date()`.
    pub fn date(&self) -> JsDate {
        match self.get(TimezoneOffset) {
            None => self.date_without_timezone(),
            Some(offset) => {
                let year = self.num(Year);
                let mut date = JsDate::utc(
                    self.reference.zone,
                    year,
                    self.num(Month) - 1,
                    self.num(Day),
                    self.num(Hour),
                    self.num(Minute),
                    self.num(Second),
                    self.num(Millisecond),
                );
                date.set_utc_full_year(year);
                JsDate::new(date.time - offset * 60_000, self.reference.zone)
            }
        }
    }

    fn add_duration_as_implied(&mut self, duration: Duration) -> &mut Self {
        let mut duration = duration;
        let date = add_duration(self.date_without_timezone(), &mut duration);
        if duration.day.is_some() || duration.week.is_some() || duration.month.is_some() || duration.year.is_some() {
            for key in [Day, Weekday, Month, Year] {
                self.delete(key);
            }
            self.imply(Day, date.date());
            self.imply(Weekday, date.day());
            self.imply(Month, date.month() + 1);
            self.imply(Year, date.full_year());
        }
        if duration.second.is_some() || duration.minute.is_some() || duration.hour.is_some() {
            for key in [Second, Minute, Hour] {
                self.delete(key);
            }
            self.imply(Second, date.seconds());
            self.imply(Minute, date.minutes());
            self.imply(Hour, date.hours());
        }
        self
    }

    fn assign_similar_date(&mut self, target: JsDate) {
        self.assign(Day, target.date());
        self.assign(Month, target.month() + 1);
        self.assign(Year, target.full_year());
    }
    fn imply_similar_date(&mut self, target: JsDate) {
        self.imply(Day, target.date());
        self.imply(Month, target.month() + 1);
        self.imply(Year, target.full_year());
    }
    fn assign_similar_time(&mut self, target: JsDate) {
        self.assign(Hour, target.hours());
        self.assign(Minute, target.minutes());
        self.assign(Second, target.seconds());
        self.assign(Millisecond, target.milliseconds());
        self.assign(Meridiem, if target.hours() < 12 { AM } else { PM });
    }
    fn imply_similar_time(&mut self, target: JsDate) {
        self.imply(Hour, target.hours());
        self.imply(Minute, target.minutes());
        self.imply(Second, target.seconds());
        self.imply(Millisecond, target.milliseconds());
        self.imply(Meridiem, if target.hours() < 12 { AM } else { PM });
    }

    /// `ParsingComponents.createRelativeFromReference`.
    fn relative(reference: JsDate, duration: Duration) -> Components {
        let mut duration = duration;
        let date = add_duration(reference, &mut duration);
        let mut c = Components::new(reference, &[]);
        c.tag("result/relativeDate");
        if duration.hour.is_some() || duration.minute.is_some() || duration.second.is_some() || duration.millisecond.is_some() {
            c.tag("result/relativeDateAndTime");
            c.assign_similar_time(date);
            c.assign_similar_date(date);
            c.assign(TimezoneOffset, reference.offset() as i64);
        } else {
            c.imply_similar_time(date);
            c.imply(TimezoneOffset, reference.offset() as i64);
            if duration.day.is_some() {
                c.assign_similar_date(date);
                c.assign(Weekday, date.day());
            } else if duration.week.is_some() {
                c.assign_similar_date(date);
                c.imply(Weekday, date.day());
            } else {
                c.imply(Day, date.date());
                if duration.month.is_some() {
                    c.assign(Month, date.month() + 1);
                    c.assign(Year, date.full_year());
                } else {
                    c.imply(Month, date.month() + 1);
                    if duration.year.is_some() {
                        c.assign(Year, date.full_year());
                    } else {
                        c.imply(Year, date.full_year());
                    }
                }
            }
        }
        c
    }
}

/// A `ParsingResult`.
#[derive(Clone, Debug)]
pub struct ParsedDate {
    /// Byte offset of the phrase.
    pub index: usize,
    pub text: String,
    pub start: Components,
    pub end: Option<Components>,
}

impl ParsedDate {
    fn new(reference: JsDate, index: usize, text: &str) -> ParsedDate {
        ParsedDate { index, text: text.to_string(), start: Components::new(reference, &[]), end: None }
    }
    fn end_index(&self) -> usize {
        self.index + self.text.len()
    }
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

struct Context<'a> {
    text: &'a str,
    reference: JsDate,
    forward_date: bool,
}

// ---- Dictionaries (locales/en/constants.js) ----

const WEEKDAYS: &[(&str, i64)] = &[
    ("sunday", 0),
    ("sun", 0),
    ("sun.", 0),
    ("monday", 1),
    ("mon", 1),
    ("mon.", 1),
    ("tuesday", 2),
    ("tue", 2),
    ("tue.", 2),
    ("wednesday", 3),
    ("wed", 3),
    ("wed.", 3),
    ("thursday", 4),
    ("thurs", 4),
    ("thurs.", 4),
    ("thur", 4),
    ("thur.", 4),
    ("thu", 4),
    ("thu.", 4),
    ("friday", 5),
    ("fri", 5),
    ("fri.", 5),
    ("saturday", 6),
    ("sat", 6),
    ("sat.", 6),
];
const FULL_MONTHS: &[(&str, i64)] = &[
    ("january", 1),
    ("february", 2),
    ("march", 3),
    ("april", 4),
    ("may", 5),
    ("june", 6),
    ("july", 7),
    ("august", 8),
    ("september", 9),
    ("october", 10),
    ("november", 11),
    ("december", 12),
];
const SHORT_MONTHS: &[(&str, i64)] = &[
    ("jan", 1),
    ("jan.", 1),
    ("feb", 2),
    ("feb.", 2),
    ("mar", 3),
    ("mar.", 3),
    ("apr", 4),
    ("apr.", 4),
    ("jun", 6),
    ("jun.", 6),
    ("jul", 7),
    ("jul.", 7),
    ("aug", 8),
    ("aug.", 8),
    ("sep", 9),
    ("sep.", 9),
    ("sept", 9),
    ("sept.", 9),
    ("oct", 10),
    ("oct.", 10),
    ("nov", 11),
    ("nov.", 11),
    ("dec", 12),
    ("dec.", 12),
];
const INTEGER_WORDS: &[(&str, i64)] = &[
    ("one", 1),
    ("two", 2),
    ("three", 3),
    ("four", 4),
    ("five", 5),
    ("six", 6),
    ("seven", 7),
    ("eight", 8),
    ("nine", 9),
    ("ten", 10),
    ("eleven", 11),
    ("twelve", 12),
];
const ORDINAL_WORDS: &[(&str, i64)] = &[
    ("first", 1),
    ("second", 2),
    ("third", 3),
    ("fourth", 4),
    ("fifth", 5),
    ("sixth", 6),
    ("seventh", 7),
    ("eighth", 8),
    ("ninth", 9),
    ("tenth", 10),
    ("eleventh", 11),
    ("twelfth", 12),
    ("thirteenth", 13),
    ("fourteenth", 14),
    ("fifteenth", 15),
    ("sixteenth", 16),
    ("seventeenth", 17),
    ("eighteenth", 18),
    ("nineteenth", 19),
    ("twentieth", 20),
    ("twenty first", 21),
    ("twenty-first", 21),
    ("twenty second", 22),
    ("twenty-second", 22),
    ("twenty third", 23),
    ("twenty-third", 23),
    ("twenty fourth", 24),
    ("twenty-fourth", 24),
    ("twenty fifth", 25),
    ("twenty-fifth", 25),
    ("twenty sixth", 26),
    ("twenty-sixth", 26),
    ("twenty seventh", 27),
    ("twenty-seventh", 27),
    ("twenty eighth", 28),
    ("twenty-eighth", 28),
    ("twenty ninth", 29),
    ("twenty-ninth", 29),
    ("thirtieth", 30),
    ("thirty first", 31),
    ("thirty-first", 31),
];
const TIME_UNITS: &[(&str, &str)] = &[
    ("s", "second"),
    ("sec", "second"),
    ("second", "second"),
    ("seconds", "second"),
    ("m", "minute"),
    ("min", "minute"),
    ("mins", "minute"),
    ("minute", "minute"),
    ("minutes", "minute"),
    ("h", "hour"),
    ("hr", "hour"),
    ("hrs", "hour"),
    ("hour", "hour"),
    ("hours", "hour"),
    ("d", "day"),
    ("day", "day"),
    ("days", "day"),
    ("w", "week"),
    ("week", "week"),
    ("weeks", "week"),
    ("mo", "month"),
    ("mon", "month"),
    ("mos", "month"),
    ("month", "month"),
    ("months", "month"),
    ("qtr", "quarter"),
    ("quarter", "quarter"),
    ("quarters", "quarter"),
    ("y", "year"),
    ("yr", "year"),
    ("year", "year"),
    ("years", "year"),
];

fn lookup<T: Copy>(dictionary: &[(&str, T)], key: &str) -> Option<T> {
    dictionary.iter().find(|(name, _)| *name == key).map(|(_, value)| *value)
}
fn month_of(name: &str) -> Option<i64> {
    lookup(FULL_MONTHS, name).or_else(|| lookup(SHORT_MONTHS, name))
}

/// `matchAnyPattern`: longest terms first (stable), dots escaped.
fn any_of<'a>(terms: impl Iterator<Item = &'a str>) -> String {
    let mut terms: Vec<&str> = terms.collect();
    terms.sort_by_key(|term| std::cmp::Reverse(utf16_len(term)));
    format!("(?:{})", terms.join("|").replace('.', "\\."))
}

/// `\b` in a JavaScript regex: an ASCII word boundary.
const B: &str = r"(?:(?<=[A-Za-z0-9_])(?![A-Za-z0-9_])|(?<![A-Za-z0-9_])(?=[A-Za-z0-9_]))";
/// `(?=\W|$)`.
const END: &str = r"(?=[^A-Za-z0-9_]|$)";
/// `(\W|^)`, AbstractParserWithWordBoundaryChecking's left boundary.
const LEFT: &str = r"([^A-Za-z0-9_]|^)";

struct Patterns {
    months: String,
    weekdays: String,
    units: String,
    number: String,
    ordinal: String,
    year: String,
    time_units: String,
}

fn patterns() -> &'static Patterns {
    static P: OnceLock<Patterns> = OnceLock::new();
    P.get_or_init(|| {
        let months = any_of(FULL_MONTHS.iter().chain(SHORT_MONTHS).map(|(k, _)| *k));
        let weekdays = any_of(WEEKDAYS.iter().map(|(k, _)| *k));
        let units = any_of(TIME_UNITS.iter().map(|(k, _)| *k));
        let ints = any_of(INTEGER_WORDS.iter().map(|(k, _)| *k));
        let number = format!(r"(?:{ints}|[0-9]+|[0-9]+\.[0-9]+|half(?:\s{{0,2}}an?)?|an?{B}(?:\s{{0,2}}few)?|few|several|the|a?\s{{0,2}}couple\s{{0,2}}(?:of)?)");
        let ordinal = format!(r"(?:{}|[0-9]{{1,2}}(?:st|nd|rd|th)?)", any_of(ORDINAL_WORDS.iter().map(|(k, _)| *k)));
        let year = r"(?:[1-9][0-9]{0,3}\s{0,2}(?:BE|AD|BC|BCE|CE)|[1-9][0-9]{3}|[0-9]{2}(?![A-Za-z0-9_]|:[0-9]|\s+(?:am|pm|o\s*clock|jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)))".to_string();
        let single = format!(r"(?:{number})\s{{0,3}}(?:{units})");
        let connector = r"\s{0,5},?(?:\s*and)?\s{0,5}";
        let time_units = format!(r"(?:(?:about|around)\s{{0,3}})?{single}(?:{connector}{single}){{0,10}}");
        Patterns { months, weekdays, units, number, ordinal, year, time_units }
    })
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|error| panic!("bad pattern {pattern}: {error}"))
}

macro_rules! cached {
    ($name:ident, $build:expr) => {
        fn $name() -> &'static Regex {
            static R: OnceLock<Regex> = OnceLock::new();
            R.get_or_init(|| regex(&$build))
        }
    };
}

fn test(re: &Regex, text: &str) -> bool {
    re.is_match(text).unwrap_or(false)
}

cached!(single_time_unit, format!(r"(?i)({})\s{{0,3}}({})", patterns().number, patterns().units));
cached!(letters_only, r"^[a-zA-Z]+$".to_string());

/// `parseNumberPattern`.
fn parse_number(text: &str) -> f64 {
    let num = text.to_lowercase();
    if let Some(value) = lookup(INTEGER_WORDS, &num) {
        return value as f64;
    }
    if num == "a" || num == "an" || num == "the" {
        return 1.;
    }
    if num.contains("few") {
        return 3.;
    }
    if num.contains("half") {
        return 0.5;
    }
    if num.contains("couple") {
        return 2.;
    }
    if num.contains("several") {
        return 7.;
    }
    parse_float(&num)
}

/// `parseFloat`: the longest leading decimal number.
fn parse_float(text: &str) -> f64 {
    let text = text.trim_start();
    let end = text
        .char_indices()
        .scan(false, |dot, (i, c)| {
            if c.is_ascii_digit() || (c == '.' && !*dot) {
                if c == '.' {
                    *dot = true;
                }
                Some(i + 1)
            } else {
                None
            }
        })
        .last()
        .unwrap_or(0);
    text[..end].parse().unwrap_or(f64::NAN)
}

/// `parseInt(text)` (base 10): leading digits after optional whitespace and sign.
pub(crate) fn parse_int(text: &str) -> Option<i64> {
    let text = text.trim_start();
    let (sign, rest) = match text.as_bytes().first() {
        Some(b'-') => (-1, &text[1..]),
        Some(b'+') => (1, &text[1..]),
        _ => (1, text),
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<i64>().ok().map(|value| sign * value)
}

fn int(text: &str) -> i64 {
    parse_int(text).unwrap_or(0)
}

/// `parseOrdinalNumberPattern`.
fn parse_ordinal(text: &str) -> i64 {
    let num = text.to_lowercase();
    if let Some(value) = lookup(ORDINAL_WORDS, &num) {
        return value;
    }
    let trimmed = ["st", "nd", "rd", "th"].iter().find_map(|suffix| num.strip_suffix(suffix)).unwrap_or(&num);
    int(trimmed)
}

/// `findMostLikelyADYear`.
fn likely_ad_year(year: i64) -> i64 {
    if year < 100 { if year > 50 { year + 1900 } else { year + 2000 } } else { year }
}

/// `parseYear`.
fn parse_year(text: &str) -> i64 {
    let upper = text.to_uppercase();
    if upper.contains("BE") {
        return int(&replace_first_ci(text, "BE")) - 543;
    }
    if upper.contains("BC") {
        let without = if upper.contains("BCE") { replace_first_ci(text, "BCE") } else { replace_first_ci(text, "BC") };
        return -int(&without);
    }
    if upper.contains("AD") {
        return int(&replace_first_ci(text, "AD"));
    }
    if upper.contains("CE") {
        return int(&replace_first_ci(text, "CE"));
    }
    likely_ad_year(int(text))
}

fn replace_first_ci(text: &str, needle: &str) -> String {
    match text.to_uppercase().find(needle) {
        Some(at) => format!("{}{}", &text[..at], &text[at + needle.len()..]),
        None => text.to_string(),
    }
}

/// `findYearClosestToRef`.
fn year_closest_to(reference: JsDate, day: i64, month: i64) -> i64 {
    let mut date = reference;
    date.set_month(month - 1);
    date.set_date(day);
    let next = add_duration(date, &mut Duration { year: Some(1.), ..Duration::default() });
    let last = add_duration(date, &mut Duration { year: Some(-1.), ..Duration::default() });
    let distance = |d: JsDate| (d.time - reference.time).abs();
    if distance(next) < distance(date) {
        date = next;
    } else if distance(last) < distance(date) {
        date = last;
    }
    date.full_year()
}

/// `parseDuration`.
fn parse_duration(text: &str) -> Option<Duration> {
    let mut fragments = Duration::default();
    let mut found = false;
    let mut remaining = text.to_string();
    while let Ok(Some(m)) = single_time_unit().captures(&remaining) {
        let whole = m.get(0).unwrap().as_str();
        if !test(letters_only(), whole) {
            let num = parse_number(m.get(1).map_or("", |g| g.as_str()));
            let unit = lookup(TIME_UNITS, &m.get(2).map_or("", |g| g.as_str()).to_lowercase()).unwrap_or("second");
            fragments.set(unit, num);
            found = true;
        }
        // chrono drops the match's length from the front, wherever it matched.
        let skip = skip_utf16(&remaining, utf16_len(whole));
        remaining = remaining[skip..].trim().to_string();
    }
    found.then_some(fragments)
}

/// The byte length of the first `units` UTF-16 units of `text`.
fn skip_utf16(text: &str, units: usize) -> usize {
    let mut count = 0;
    for (i, c) in text.char_indices() {
        if count >= units {
            return i;
        }
        count += c.len_utf16();
    }
    text.len()
}

// ---- Casual references (common/casualReferences.js) ----

fn casual_now(reference: JsDate) -> Components {
    let mut c = Components::new(reference, &[]);
    c.assign_similar_date(reference);
    c.assign_similar_time(reference);
    c.assign(TimezoneOffset, reference.offset() as i64);
    c.tag("casualReference/now");
    c
}
fn casual_today(reference: JsDate) -> Components {
    let mut c = Components::new(reference, &[]);
    c.assign_similar_date(reference);
    c.imply_similar_time(reference);
    c.delete(Meridiem);
    c.tag("casualReference/today");
    c
}
fn day_after(reference: JsDate, days: i64) -> Components {
    let mut c = Components::new(reference, &[]);
    let mut date = reference;
    date.set_date(date.date() + days);
    c.assign_similar_date(date);
    c.imply_similar_time(date);
    c.delete(Meridiem);
    c
}
fn casual_tonight(reference: JsDate) -> Components {
    let mut c = Components::new(reference, &[]);
    c.assign_similar_date(reference);
    c.imply(Hour, 22);
    c.imply(Meridiem, PM);
    c.tag("casualReference/tonight");
    c
}
fn casual_part(reference: JsDate, meridiem: i64, hour: i64, tag: &'static str, exact: bool) -> Components {
    let mut c = Components::new(reference, &[]);
    c.imply(Meridiem, meridiem);
    if exact {
        c.assign(Hour, hour);
    } else {
        c.imply(Hour, hour);
    }
    if tag != "casualReference/evening" {
        c.imply(Minute, 0);
        c.imply(Second, 0);
        c.imply(Millisecond, 0);
    }
    c.tag(tag);
    c
}
fn casual_midnight(reference: JsDate) -> Components {
    let mut c = Components::new(reference, &[]);
    if reference.hours() > 2 {
        c.add_duration_as_implied(Duration { day: Some(1.), ..Duration::default() });
    }
    c.assign(Hour, 0);
    c.imply(Minute, 0);
    c.imply(Second, 0);
    c.imply(Millisecond, 0);
    c.tag("casualReference/midnight");
    c
}

// ---- Weekdays (calculation/weekdays.js) ----

fn days_forward_to_weekday(reference: JsDate, weekday: i64) -> i64 {
    let mut count = weekday - reference.day();
    if count < 0 {
        count += 7;
    }
    count
}
fn days_back_to_weekday(reference: JsDate, weekday: i64) -> i64 {
    let mut count = weekday - reference.day();
    if count >= 0 {
        count -= 7;
    }
    count
}
fn days_to_weekday(reference: JsDate, weekday: i64, modifier: Option<&str>) -> i64 {
    let ref_weekday = reference.day();
    match modifier {
        Some("this") => days_forward_to_weekday(reference, weekday),
        Some("last") => days_back_to_weekday(reference, weekday),
        Some("next") => {
            if ref_weekday == 0 {
                return if weekday == 0 { 7 } else { weekday };
            }
            if ref_weekday == 6 {
                return match weekday {
                    6 => 7,
                    0 => 8,
                    _ => 1 + weekday,
                };
            }
            if weekday < ref_weekday && weekday != 0 {
                days_forward_to_weekday(reference, weekday)
            } else {
                days_forward_to_weekday(reference, weekday) + 7
            }
        }
        _ => {
            let back = days_back_to_weekday(reference, weekday);
            let forward = days_forward_to_weekday(reference, weekday);
            if forward < -back { forward } else { back }
        }
    }
}
fn at_weekday(reference: JsDate, weekday: i64, modifier: Option<&str>) -> Components {
    let days = days_to_weekday(reference, weekday, modifier);
    let mut c = Components::new(reference, &[]);
    c.add_duration_as_implied(Duration { day: Some(days as f64), ..Duration::default() });
    c.assign(Weekday, weekday);
    c
}

// ---- Parsers ----

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Parser {
    QuickAddWords,
    YearMonthDay,
    Iso,
    SlashDate,
    TimeUnitWithin,
    MonthNameLittleEndian,
    MonthNameMiddleEndian,
    Weekday,
    SlashMonth,
    TimeExpression,
    TimeUnitAgo,
    TimeUnitLater,
    YearMonthName,
    CasualDate,
    CasualTime,
    MonthName,
    RelativeDate,
    TimeUnitCasualRelative,
}

/// `chrono.casual.clone()` with quick-add's parser first.
const PARSERS: &[Parser] = &[
    Parser::QuickAddWords,
    Parser::YearMonthDay,
    Parser::Iso,
    Parser::SlashDate,
    Parser::TimeUnitWithin,
    Parser::MonthNameLittleEndian,
    Parser::MonthNameMiddleEndian,
    Parser::Weekday,
    Parser::SlashMonth,
    Parser::TimeExpression,
    Parser::TimeUnitAgo,
    Parser::TimeUnitLater,
    Parser::YearMonthName,
    Parser::CasualDate,
    Parser::CasualTime,
    Parser::MonthName,
    Parser::RelativeDate,
    Parser::TimeUnitCasualRelative,
];

/// Whether the parser's pattern starts with `(\W|^)` (`AbstractParserWithWordBoundaryChecking`).
fn word_bounded(parser: Parser) -> bool {
    !matches!(parser, Parser::QuickAddWords | Parser::SlashDate | Parser::TimeExpression)
}

fn inner_pattern(parser: Parser) -> String {
    let p = patterns();
    let (months, weekdays, units, ordinal, year, time_units) = (&p.months, &p.weekdays, &p.units, &p.ordinal, &p.year, &p.time_units);
    match parser {
        Parser::QuickAddWords => {
            r"(?<![A-Za-z0-9_])(tod|tom|tmrw|tmr|next week|this weekend|next weekend|weekend)(?![A-Za-z0-9_])".to_string()
        }
        Parser::YearMonthDay => format!(r"([0-9]{{4}})[-./\s](?:({months})|([0-9]{{1,2}}))[-./\s]([0-9]{{1,2}}){END}"),
        Parser::Iso => format!(
            r"([0-9]{{4}})-([0-9]{{1,2}})-([0-9]{{1,2}})(?:T([0-9]{{1,2}}):([0-9]{{1,2}})(?::([0-9]{{1,2}})(?:\.([0-9]{{1,4}}))?)?(Z|([+-][0-9]{{2}}):?([0-9]{{2}})?)?)?{END}"
        ),
        Parser::SlashDate => {
            r"([^0-9]|^)([0-3]{0,1}[0-9]{1})[/.\-]([0-3]{0,1}[0-9]{1})(?:[/.\-]([0-9]{4}|[0-9]{2}))?([^A-Za-z0-9_]|$)".to_string()
        }
        Parser::TimeUnitWithin => {
            format!(r"(?:(?:within|in|for)\s*)?(?:(?:about|around|roughly|approximately|just)\s*(?:~\s*)?)?({time_units}){END}")
        }
        Parser::MonthNameLittleEndian => format!(
            r"(?:on\s{{0,3}})?({ordinal})(?:\s{{0,3}}(?:to|-|–|until|through|till)\s{{0,3}}({ordinal}))?(?:-|/|\s{{0,3}}(?:of)?\s{{0,3}})({months})(?:(?:-|/|,?\s{{0,3}})({year}(?![A-Za-z0-9_])))?{END}"
        ),
        Parser::MonthNameMiddleEndian => format!(
            r"({months})(?:-|/|\s*,?\s*)({ordinal})(?!\s*(?:am|pm))\s*(?:(?:to|-)\s*({ordinal})\s*)?(?:(?:-|/|\s*,\s*|\s+)({year}))?{END}(?!:[0-9])"
        ),
        Parser::Weekday => format!(
            r"(?:(?:,|\(|（)\s*)?(?:on\s*?)?(?:(this|last|past|next)\s*)?({weekdays}|weekend|weekday)(?:\s*(?:,|\)|）))?(?:\s*(?:of\s*)?(this|last|past|next)\s*week)?{END}"
        ),
        Parser::SlashMonth => r"([0-9]|0[1-9]|1[012])/([0-9]{4})".to_string(),
        Parser::TimeExpression => format!(
            r"(^|\s|T|{B})(?:(?:at|from)\s*)??([0-9]{{1,4}})(?:(?:\.|:|：)([0-9]{{1,2}})(?:(?::|：)([0-9]{{2}})(?:\.([0-9]{{1,6}}))?)?)?(?:\s*(a\.m\.|p\.m\.|am?|pm?))?(?:\s*(?:o[^A-Za-z0-9_]*clock|at\s*night|in\s*the\s*(?:morning|afternoon)))?(?!/){END}"
        ),
        Parser::TimeUnitAgo => format!(r"({time_units})\s{{0,5}}(?:ago|before|earlier){END}"),
        Parser::TimeUnitLater => format!(r"({time_units})\s{{0,5}}(?:later|after|from now|henceforth|forward|out){END}"),
        Parser::YearMonthName => format!(
            r"((?:[1-9][0-9]{{0,3}}\s{{0,2}}(?:BE|AD|BC|BCE|CE)|[1-9][0-9]{{3}}))(?:\s*[-./,]?\s*|\s+of\s+)({months})(?=[^\sA-Za-z0-9_]|\s+[^0-9]|\s+$|$)"
        ),
        Parser::CasualDate => format!(r"(now|today|tonight|tomorrow|overmorrow|tmr|tmrw|yesterday|last\s*night){END}"),
        Parser::CasualTime => format!(r"(?:this)?\s{{0,3}}(morning|afternoon|evening|night|midnight|midday|noon){END}"),
        Parser::MonthName => format!(r"((?:in)\s*)?({months})\s*(?:(?:,|-|of)?\s*({year})?)?(?=[^\sA-Za-z0-9_]|\s+[^0-9]|\s+$|$)"),
        Parser::RelativeDate => format!(r"(this|last|past|next|after\s*this)\s*({units}){END}"),
        Parser::TimeUnitCasualRelative => format!(r"(this|last|past|next|after|\+|-)\s*({time_units}){END}"),
    }
}

fn parser_regex(parser: Parser) -> &'static Regex {
    static ALL: OnceLock<Vec<Regex>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        PARSERS
            .iter()
            .map(|&parser| {
                let inner = inner_pattern(parser);
                regex(&if word_bounded(parser) { format!("(?i){LEFT}{inner}") } else { format!("(?i){inner}") })
            })
            .collect()
    });
    &all[PARSERS.iter().position(|p| *p == parser).unwrap()]
}

/// A regex match as chrono's parsers see it: absolute `index`, `groups[0]` the text.
struct Match {
    index: usize,
    groups: Vec<Option<String>>,
}

impl Match {
    fn g(&self, i: usize) -> Option<&str> {
        self.groups.get(i).and_then(|g| g.as_deref())
    }
    fn s(&self, i: usize) -> &str {
        self.g(i).unwrap_or("")
    }
}

enum Extracted {
    Components(Components),
    Result(ParsedDate),
}

/// `Chrono.executeParser`.
fn execute(context: &Context, parser: Parser) -> Vec<ParsedDate> {
    let text = context.text;
    let re = parser_regex(parser);
    let mut results = Vec::new();
    let mut from = 0usize;
    while from <= text.len() {
        let Ok(Some(caps)) = re.captures(&text[from..]) else { break };
        let whole = caps.get(0).unwrap();
        let mut m =
            Match { index: from + whole.start(), groups: (0..caps.len()).map(|i| caps.get(i).map(|g| g.as_str().to_string())).collect() };
        if word_bounded(parser) {
            // AbstractParserWithWordBoundaryChecking.extract drops the boundary group.
            let header = m.s(1).len();
            m.index += header;
            m.groups[0] = Some(m.s(0)[header..].to_string());
            m.groups.remove(1);
        }
        match extract(context, parser, &mut m) {
            None => {
                let at = m.index.min(text.len());
                from = at + text[at..].chars().next().map_or(1, char::len_utf8);
            }
            Some(extracted) => {
                let result = match extracted {
                    Extracted::Result(result) => result,
                    Extracted::Components(start) => ParsedDate { index: m.index, text: m.s(0).to_string(), start, end: None },
                };
                from = result.end_index();
                results.push(result);
            }
        }
    }
    results
}

fn extract(context: &Context, parser: Parser, m: &mut Match) -> Option<Extracted> {
    let reference = context.reference;
    let known = |pairs: &[(Component, i64)]| Components::new(reference, pairs);
    match parser {
        Parser::QuickAddWords => {
            let today = local_noon(reference);
            let word = m.s(1).to_lowercase();
            let weekday = today.day();
            let to_saturday = (6 - weekday + 7) % 7;
            let offset = |days: i64| local_day(reference.zone, today.full_year(), today.month(), today.date() + days);
            let day = if word == "tod" {
                today
            } else if word.starts_with('t') {
                offset(1)
            } else if word == "next week" {
                let days = (8 - weekday) % 7;
                offset(if days == 0 { 7 } else { days })
            } else if word == "next weekend" {
                offset(to_saturday + 7)
            } else {
                offset(to_saturday)
            };
            Some(Extracted::Components(known(&[(Day, day.date()), (Month, day.month() + 1), (Year, day.full_year())])))
        }
        Parser::YearMonthDay => {
            let year = int(m.s(1));
            let mut day = int(m.s(4));
            let mut month = match m.g(3) {
                Some(number) => int(number),
                None => month_of(&m.s(2).to_lowercase()).unwrap_or(0),
            };
            if !(1..=12).contains(&month) && (1..=12).contains(&day) {
                std::mem::swap(&mut month, &mut day);
            }
            if !(1..=31).contains(&day) {
                return None;
            }
            Some(Extracted::Components(known(&[(Day, day), (Month, month), (Year, year)])))
        }
        Parser::Iso => {
            let mut c = known(&[(Year, int(m.s(1))), (Month, int(m.s(2))), (Day, int(m.s(3)))]);
            if let Some(hour) = m.g(4) {
                c.assign(Hour, int(hour));
                c.assign(Minute, int(m.s(5)));
                if let Some(second) = m.g(6) {
                    c.assign(Second, int(second));
                }
                if let Some(ms) = m.g(7) {
                    c.assign(Millisecond, int(ms));
                }
                if m.g(8).is_some() {
                    let mut offset = 0;
                    if let Some(hours) = m.g(9).filter(|h| !h.is_empty()) {
                        let minutes = m.g(10).map_or(0, int);
                        offset = int(hours) * 60;
                        offset = if offset < 0 { offset - minutes } else { offset + minutes };
                    }
                    c.assign(TimezoneOffset, offset);
                }
            }
            c.tag("parser/ISOFormatParser");
            Some(Extracted::Components(c))
        }
        Parser::SlashDate => {
            let index = m.index + m.s(1).len();
            let index_end = m.index + m.s(0).len() - m.s(5).len();
            let text = context.text;
            if index > 0 && test(cached_regex(r"[0-9]/?$"), &text[..index]) {
                return None;
            }
            if index_end < text.len() && test(cached_regex(r"^/?[0-9]"), &text[index_end..]) {
                return None;
            }
            let phrase = &text[index..index_end];
            if test(cached_regex(r"^[0-9]\.[0-9]$"), phrase) || test(cached_regex(r"^[0-9]\.[0-9]{1,2}\.[0-9]{1,2}\s*$"), phrase) {
                return None;
            }
            if m.g(4).is_none() && !phrase.contains('/') {
                return None;
            }
            let mut result = ParsedDate::new(reference, index, phrase);
            let mut month = int(m.s(2));
            let mut day = int(m.s(3));
            if (month < 1 || month > 12) && month > 12 {
                if (1..=12).contains(&day) && month <= 31 {
                    std::mem::swap(&mut day, &mut month);
                } else {
                    return None;
                }
            }
            if !(1..=31).contains(&day) {
                return None;
            }
            result.start.assign(Day, day);
            result.start.assign(Month, month);
            if let Some(year) = m.g(4) {
                result.start.assign(Year, likely_ad_year(int(year)));
            } else {
                let year = year_closest_to(reference, day, month);
                result.start.imply(Year, year);
            }
            result.start.tag("parser/SlashDateFormatParser");
            Some(Extracted::Result(result))
        }
        Parser::TimeUnitWithin => {
            if test(cached_regex(r"^for\s*the\s*[A-Za-z0-9_]+"), m.s(0)) {
                return None;
            }
            let duration = parse_duration(m.s(1))?;
            Some(Extracted::Components(Components::relative(reference, duration)))
        }
        Parser::MonthNameLittleEndian => {
            let mut result = ParsedDate::new(reference, m.index, m.s(0));
            let month = month_of(&m.s(3).to_lowercase()).unwrap_or(0);
            let day = parse_ordinal(m.s(1));
            if day > 31 {
                m.index += m.s(1).len();
                return None;
            }
            result.start.assign(Month, month);
            result.start.assign(Day, day);
            if let Some(year) = m.g(4) {
                result.start.assign(Year, parse_year(year));
            } else {
                let year = year_closest_to(reference, day, month);
                result.start.imply(Year, year);
            }
            if let Some(to) = m.g(2) {
                let mut end = result.start.clone();
                end.assign(Day, parse_ordinal(to));
                result.end = Some(end);
            }
            Some(Extracted::Result(result))
        }
        Parser::MonthNameMiddleEndian => {
            let month = month_of(&m.s(1).to_lowercase()).unwrap_or(0);
            let day = parse_ordinal(m.s(2));
            if day > 31 {
                return None;
            }
            let mut c = known(&[(Day, day), (Month, month)]);
            c.tag("parser/ENMonthNameMiddleEndianParser");
            if let Some(year) = m.g(4) {
                c.assign(Year, parse_year(year));
            } else {
                let year = year_closest_to(reference, day, month);
                c.imply(Year, year);
            }
            let Some(to) = m.g(3) else { return Some(Extracted::Components(c)) };
            let mut end = c.clone();
            end.assign(Day, parse_ordinal(to));
            Some(Extracted::Result(ParsedDate { index: m.index, text: m.s(0).to_string(), start: c, end: Some(end) }))
        }
        Parser::Weekday => {
            let modifier_word = m.g(1).or(m.g(3)).unwrap_or("").to_lowercase();
            let modifier = match modifier_word.as_str() {
                "last" | "past" => Some("last"),
                "next" => Some("next"),
                "this" => Some("this"),
                _ => None,
            };
            let word = m.s(2).to_lowercase();
            let weekday = if let Some(day) = lookup(WEEKDAYS, &word) {
                day
            } else if word == "weekend" {
                if modifier == Some("last") { 0 } else { 6 }
            } else if word == "weekday" {
                let ref_weekday = reference.day();
                if ref_weekday == 0 || ref_weekday == 6 {
                    if modifier == Some("last") { 5 } else { 1 }
                } else {
                    let w = ref_weekday - 1;
                    let w = if modifier == Some("last") { w - 1 } else { w + 1 };
                    w % 5 + 1
                }
            } else {
                return None;
            };
            Some(Extracted::Components(at_weekday(reference, weekday, modifier)))
        }
        Parser::SlashMonth => {
            let mut c = known(&[]);
            c.imply(Day, 1).assign(Month, int(m.s(1))).assign(Year, int(m.s(2)));
            Some(Extracted::Components(c))
        }
        Parser::TimeExpression => time_expression(context, m),
        Parser::TimeUnitAgo => {
            let duration = parse_duration(m.s(1))?;
            Some(Extracted::Components(Components::relative(reference, duration.reversed())))
        }
        Parser::TimeUnitLater => {
            let duration = parse_duration(m.s(1))?;
            Some(Extracted::Components(Components::relative(reference, duration)))
        }
        Parser::YearMonthName => {
            let mut result = ParsedDate::new(reference, m.index, m.s(0));
            result.start.imply(Day, 1);
            result.start.assign(Month, month_of(&m.s(2).to_lowercase()).unwrap_or(0));
            result.start.assign(Year, parse_year(m.s(1)));
            result.start.tag("parser/ENYearMonthNameParser");
            Some(Extracted::Result(result))
        }
        Parser::CasualDate => {
            let lower = m.s(0).to_lowercase();
            let mut c = match lower.as_str() {
                "now" => casual_now(reference),
                "today" => casual_today(reference),
                "yesterday" => {
                    let mut c = day_after(reference, -1);
                    c.tag("casualReference/yesterday");
                    c
                }
                "tomorrow" | "tmr" | "tmrw" => {
                    let mut c = day_after(reference, 1);
                    c.tag("casualReference/tomorrow");
                    c
                }
                "tonight" => casual_tonight(reference),
                "overmorrow" => day_after(reference, 2),
                _ => {
                    let mut c = known(&[]);
                    let mut target = reference;
                    if target.hours() > 6 {
                        target.set_date(target.date() - 1);
                    }
                    c.assign_similar_date(target);
                    c.imply(Hour, 0);
                    c
                }
            };
            c.tag("parser/ENCasualDateParser");
            Some(Extracted::Components(c))
        }
        Parser::CasualTime => {
            let mut c = match m.s(1).to_lowercase().as_str() {
                "afternoon" => casual_part(reference, PM, 15, "casualReference/afternoon", false),
                "evening" | "night" => casual_part(reference, PM, 20, "casualReference/evening", false),
                "midnight" => casual_midnight(reference),
                "morning" => casual_part(reference, AM, 6, "casualReference/morning", false),
                _ => casual_part(reference, AM, 12, "casualReference/noon", true),
            };
            c.tag("parser/ENCasualTimeParser");
            Some(Extracted::Components(c))
        }
        Parser::MonthName => {
            let name = m.s(2).to_lowercase();
            if utf16_len(m.s(0)) <= 3 && lookup(FULL_MONTHS, &name).is_none() {
                return None;
            }
            let index = m.index + m.s(1).len();
            let mut result = ParsedDate::new(reference, index, &context.text[index..m.index + m.s(0).len()]);
            result.start.imply(Day, 1);
            result.start.tag("parser/ENMonthNameParser");
            let month = month_of(&name).unwrap_or(0);
            result.start.assign(Month, month);
            if let Some(year) = m.g(3) {
                result.start.assign(Year, parse_year(year));
            } else {
                let year = year_closest_to(reference, 1, month);
                result.start.imply(Year, year);
            }
            Some(Extracted::Result(result))
        }
        Parser::RelativeDate => {
            let modifier = m.s(1).to_lowercase();
            let unit_word = m.s(2).to_lowercase();
            let unit = lookup(TIME_UNITS, &unit_word).unwrap_or("second");
            if modifier == "next" || modifier.starts_with("after") {
                let mut duration = Duration::default();
                duration.set(unit, 1.);
                return Some(Extracted::Components(Components::relative(reference, duration)));
            }
            if modifier == "last" || modifier == "past" {
                let mut duration = Duration::default();
                duration.set(unit, -1.);
                return Some(Extracted::Components(Components::relative(reference, duration)));
            }
            let mut c = known(&[]);
            let mut date = reference;
            if unit_word.contains("week") {
                date.set_date(date.date() - date.day());
                c.imply(Day, date.date());
                c.imply(Month, date.month() + 1);
                c.imply(Year, date.full_year());
            } else if unit_word.contains("month") {
                date.set_date(1);
                c.imply(Day, date.date());
                c.assign(Year, date.full_year());
                c.assign(Month, date.month() + 1);
            } else if unit_word.contains("year") {
                date.set_date(1);
                date.set_month(0);
                c.imply(Day, date.date());
                c.imply(Month, date.month() + 1);
                c.assign(Year, date.full_year());
            }
            Some(Extracted::Components(c))
        }
        Parser::TimeUnitCasualRelative => {
            let prefix = m.s(1).to_lowercase();
            let mut duration = parse_duration(m.s(2))?;
            if matches!(prefix.as_str(), "last" | "past" | "-") {
                duration = duration.reversed();
            }
            Some(Extracted::Components(Components::relative(reference, duration)))
        }
    }
}

fn cached_regex(pattern: &'static str) -> &'static Regex {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static CACHE: OnceLock<Mutex<HashMap<&'static str, &'static Regex>>> = OnceLock::new();
    let mut cache = CACHE.get_or_init(Default::default).lock().unwrap();
    cache.entry(pattern).or_insert_with(|| Box::leak(Box::new(regex(pattern))))
}

fn local_noon(date: JsDate) -> JsDate {
    local_day(date.zone, date.full_year(), date.month(), date.date())
}

/// `localDay`: local noon on a (possibly overflowing) date.
pub(crate) fn local_day(zone: Zone, year: i64, month: i64, day: i64) -> JsDate {
    let mut date = JsDate::local(zone, 2000, 0, 1, 12, 0, 0, 0);
    date.set_full_date(year, month, day);
    date
}

// ---- Time expressions (common/parsers/AbstractTimeExpressionParser.js, ENTimeExpressionParser) ----

cached!(
    following_time,
    format!(
        r"(?i)^(\s*(?:-|–|~|〜|to|until|through|till|\?)\s*)([0-9]{{1,4}})(?:(?:\.|:|：)([0-9]{{1,2}})(?:(?:\.|:|：)([0-9]{{1,2}})(?:\.([0-9]{{1,6}}))?)?)?(?:\s*(a\.m\.|p\.m\.|am?|pm?))?(?!/){END}"
    )
);

fn time_expression(context: &Context, m: &mut Match) -> Option<Extracted> {
    let Some(start) = primary_time(context, m) else {
        if test(cached_regex(r"^[0-9]{4}"), m.s(0)) {
            m.index += 4;
        } else {
            m.index += m.s(0).len();
        }
        return None;
    };
    let index = m.index + m.s(1).len();
    let text = m.s(0)[m.s(1).len()..].to_string();
    let mut result = ParsedDate { index, text: text.clone(), start, end: None };
    m.index += m.s(0).len();
    let remaining = &context.text[m.index.min(context.text.len())..];
    let following = following_time()
        .captures(remaining)
        .ok()
        .flatten()
        .map(|caps| Match { index: 0, groups: (0..caps.len()).map(|i| caps.get(i).map(|g| g.as_str().to_string())).collect() });
    if test(cached_regex(r"^[0-9]{3,4}"), &text) {
        if let Some(f) = &following {
            if test(cached_regex(r"^\s*([+-])\s*[0-9]{2,4}$"), f.s(0))
                || test(cached_regex(r"^\s*([+-])\s*[0-9]{2}[^A-Za-z0-9_][0-9]{2}"), f.s(0))
            {
                return None;
            }
        }
    }
    let Some(following) = following.filter(|f| !test(cached_regex(r"^\s*([+-])\s*[0-9]{3,4}$"), f.s(0))) else {
        return check_without_following(result).map(Extracted::Result);
    };
    result.end = following_time_components(context, &following, &mut result);
    if result.end.is_some() {
        result.text.push_str(following.s(0));
    }
    check_with_following(result).map(Extracted::Result)
}

fn primary_time(context: &Context, m: &Match) -> Option<Components> {
    let mut c = Components::new(context.reference, &[]);
    let mut minute = 0;
    let mut meridiem = None;
    let mut hour = int(m.s(2));
    if hour > 100 {
        if m.s(2).len() == 4 && m.g(3).is_none() && m.g(6).is_none_or(str::is_empty) {
            return None;
        }
        if m.g(3).is_some() {
            return None;
        }
        minute = hour % 100;
        hour /= 100;
    }
    if hour > 24 {
        return None;
    }
    if let Some(minutes) = m.g(3) {
        if minutes.len() == 1 && m.g(6).is_none_or(str::is_empty) {
            return None;
        }
        minute = int(minutes);
    }
    if minute >= 60 {
        return None;
    }
    if hour > 12 {
        meridiem = Some(PM);
    }
    if let Some(ampm) = m.g(6) {
        if hour > 12 {
            return None;
        }
        match ampm.chars().next().map(|c| c.to_ascii_lowercase()) {
            Some('a') => {
                meridiem = Some(AM);
                if hour == 12 {
                    hour = 0;
                }
            }
            Some('p') => {
                meridiem = Some(PM);
                if hour != 12 {
                    hour += 12;
                }
            }
            _ => {}
        }
    }
    c.assign(Hour, hour);
    c.assign(Minute, minute);
    match meridiem {
        Some(value) => {
            c.assign(Meridiem, value);
        }
        None => {
            c.imply(Meridiem, if hour < 12 { AM } else { PM });
        }
    }
    if let Some(ms) = m.g(5) {
        let ms = int(&ms[..ms.len().min(3)]);
        if ms >= 1000 {
            return None;
        }
        c.assign(Millisecond, ms);
    }
    if let Some(second) = m.g(4) {
        let second = int(second);
        if second >= 60 {
            return None;
        }
        c.assign(Second, second);
    }
    // ENTimeExpressionParser's suffixes.
    let whole = m.s(0);
    if whole.ends_with("night") {
        let hour = c.num(Hour);
        if (6..12).contains(&hour) {
            c.assign(Hour, hour + 12);
            c.assign(Meridiem, PM);
        } else if hour < 6 {
            c.assign(Meridiem, AM);
        }
    }
    if whole.ends_with("afternoon") {
        c.assign(Meridiem, PM);
        let hour = c.num(Hour);
        if (0..=6).contains(&hour) {
            c.assign(Hour, hour + 12);
        }
    }
    if whole.ends_with("morning") {
        c.assign(Meridiem, AM);
    }
    c.tag("parser/ENTimeExpressionParser");
    Some(c)
}

fn following_time_components(context: &Context, m: &Match, result: &mut ParsedDate) -> Option<Components> {
    let mut c = Components::new(context.reference, &[]);
    if let Some(ms) = m.g(5) {
        let ms = int(&ms[..ms.len().min(3)]);
        if ms >= 1000 {
            return None;
        }
        c.assign(Millisecond, ms);
    }
    if let Some(second) = m.g(4) {
        let second = int(second);
        if second >= 60 {
            return None;
        }
        c.assign(Second, second);
    }
    let mut hour = int(m.s(2));
    let mut minute = 0;
    let mut meridiem = -1;
    if let Some(minutes) = m.g(3) {
        minute = int(minutes);
    } else if hour > 100 {
        minute = hour % 100;
        hour /= 100;
    }
    if minute >= 60 || hour > 24 {
        return None;
    }
    if hour >= 12 {
        meridiem = PM;
    }
    if let Some(ampm) = m.g(6) {
        if hour > 12 {
            return None;
        }
        match ampm.chars().next().map(|c| c.to_ascii_lowercase()) {
            Some('a') => {
                meridiem = AM;
                if hour == 12 {
                    hour = 0;
                    if !c.is_certain(Day) {
                        let day = c.num(Day) + 1;
                        c.imply(Day, day);
                    }
                }
            }
            Some('p') => {
                meridiem = PM;
                if hour != 12 {
                    hour += 12;
                }
            }
            _ => {}
        }
        if !result.start.is_certain(Meridiem) {
            if meridiem == AM {
                result.start.imply(Meridiem, AM);
                if result.start.num(Hour) == 12 {
                    result.start.assign(Hour, 0);
                }
            } else {
                result.start.imply(Meridiem, PM);
                if result.start.num(Hour) != 12 {
                    let hour = result.start.num(Hour) + 12;
                    result.start.assign(Hour, hour);
                }
            }
        }
    }
    c.assign(Hour, hour);
    c.assign(Minute, minute);
    if meridiem >= 0 {
        c.assign(Meridiem, meridiem);
    } else {
        let start_at_pm = result.start.is_certain(Meridiem) && result.start.num(Hour) > 12;
        if start_at_pm {
            if result.start.num(Hour) - 12 > hour {
                c.imply(Meridiem, AM);
            } else if hour <= 12 {
                c.assign(Hour, hour + 12);
                c.assign(Meridiem, PM);
            }
        } else if hour > 12 {
            c.imply(Meridiem, PM);
        } else {
            c.imply(Meridiem, AM);
        }
    }
    if c.date().time < result.start.date().time {
        let day = c.num(Day) + 1;
        c.imply(Day, day);
    }
    c.tag("parser/ENTimeExpressionParser");
    Some(c)
}

fn check_without_following(result: ParsedDate) -> Option<ParsedDate> {
    let text = &result.text;
    if test(cached_regex(r"^[0-9]$"), text) || test(cached_regex(r"^[0-9][0-9][0-9]+$"), text) || test(cached_regex(r"[0-9][apAP]$"), text)
    {
        return None;
    }
    if let Ok(Some(caps)) = cached_regex(r"[^0-9:.]([0-9][0-9.]+)$").captures(text) {
        let ending = caps.get(1).unwrap().as_str();
        if ending.contains('.') && !test(cached_regex(r"[0-9](\.[0-9]{2})+$"), ending) {
            return None;
        }
        if int(ending) > 24 {
            return None;
        }
    }
    Some(result)
}

fn check_with_following(result: ParsedDate) -> Option<ParsedDate> {
    let text = &result.text;
    if test(cached_regex(r"^[0-9]+-[0-9]+$"), text) {
        return None;
    }
    if let Ok(Some(caps)) = cached_regex(r"[^0-9:.]([0-9][0-9.]+)\s*-\s*([0-9][0-9.]+)$").captures(text) {
        let starting = caps.get(1).unwrap().as_str();
        let ending = caps.get(2).unwrap().as_str();
        if ending.contains('.') && !test(cached_regex(r"[0-9](\.[0-9]{2})+$"), ending) {
            return None;
        }
        if int(ending) > 24 || int(starting) > 24 {
            return None;
        }
    }
    Some(result)
}

// ---- Refiners ----

/// `MergingRefiner.refine`.
fn merging(
    context: &Context,
    results: Vec<ParsedDate>,
    should: impl Fn(&str, &ParsedDate, &ParsedDate) -> bool,
    merge: impl Fn(&str, ParsedDate, ParsedDate) -> ParsedDate,
) -> Vec<ParsedDate> {
    if results.len() < 2 {
        return results;
    }
    let mut merged = Vec::new();
    let mut iter = results.into_iter();
    let mut current = iter.next().unwrap();
    for next in iter {
        let between = &context.text[current.end_index().min(next.index)..next.index];
        let between = between.to_string();
        if !should(&between, &current, &next) {
            merged.push(std::mem::replace(&mut current, next));
        } else {
            current = merge(&between, current, next);
        }
    }
    merged.push(current);
    merged
}

fn overlap_removal(results: Vec<ParsedDate>) -> Vec<ParsedDate> {
    if results.len() < 2 {
        return results;
    }
    let mut filtered = Vec::new();
    let mut iter = results.into_iter();
    let mut previous = iter.next().unwrap();
    for result in iter {
        if result.index >= previous.end_index() {
            filtered.push(std::mem::replace(&mut previous, result));
            continue;
        }
        if utf16_len(&result.text) > utf16_len(&previous.text) {
            previous = result;
        }
    }
    filtered.push(previous);
    filtered
}

fn starts_with_sign(text: &str) -> bool {
    text.starts_with('+') || text.starts_with('-')
}

fn merge_relative_after_date(context: &Context, results: Vec<ParsedDate>) -> Vec<ParsedDate> {
    merging(
        context,
        results,
        |between, _, next| between.trim().is_empty() && between.chars().all(char::is_whitespace) && starts_with_sign(&next.text),
        |between, current, next| {
            let mut units = parse_duration(&next.text).unwrap_or_default();
            if next.text.starts_with('-') {
                units = units.reversed();
            }
            let start = Components::relative(current.start.date(), units);
            ParsedDate { index: current.index, text: format!("{}{}{}", current.text, between, next.text), start, end: None }
        },
    )
}

cached!(implied_earlier, r"(?i)\s+(before|from)$".to_string());
cached!(implied_later, r"(?i)\s+(after|since)$".to_string());

fn merge_relative_follow_by_date(context: &Context, results: Vec<ParsedDate>) -> Vec<ParsedDate> {
    merging(
        context,
        results,
        |between, current, next| {
            between.chars().all(char::is_whitespace)
                && (test(implied_earlier(), &current.text) || test(implied_later(), &current.text))
                && next.start.get(Day).is_some_and(|v| v != 0)
                && next.start.get(Month).is_some_and(|v| v != 0)
                && next.start.get(Year).is_some_and(|v| v != 0)
        },
        |between, current, next| {
            let mut duration = parse_duration(&current.text).unwrap_or_default();
            if test(implied_earlier(), &current.text) {
                duration = duration.reversed();
            }
            let start = Components::relative(next.start.date(), duration);
            ParsedDate { index: current.index, text: format!("{}{}{}", current.text, between, next.text), start, end: None }
        },
    )
}

cached!(timezone_offset, r"(?i)^\s*(?:\(?(?:GMT|UTC)\s?)?([+-])([0-9]{1,2})(?::?([0-9]{2}))?\)?".to_string());

fn extract_timezone_offset(context: &Context, results: &mut [ParsedDate]) {
    for result in results.iter_mut() {
        if result.start.is_certain(TimezoneOffset) {
            continue;
        }
        let suffix = &context.text[result.end_index().min(context.text.len())..];
        let Ok(Some(m)) = timezone_offset().captures(suffix) else { continue };
        let hours = int(m.get(2).unwrap().as_str());
        let minutes = m.get(3).map_or(0, |g| int(g.as_str()));
        let mut offset = hours * 60 + minutes;
        if offset > 14 * 60 {
            continue;
        }
        if m.get(1).unwrap().as_str() == "-" {
            offset = -offset;
        }
        if let Some(end) = &mut result.end {
            end.assign(TimezoneOffset, offset);
        }
        result.start.assign(TimezoneOffset, offset);
        result.text.push_str(m.get(0).unwrap().as_str());
    }
}

fn merge_weekday(context: &Context, results: Vec<ParsedDate>) -> Vec<ParsedDate> {
    merging(
        context,
        results,
        |between, current, next| {
            current.start.is_only_weekday()
                && !current.start.is_certain(Hour)
                && next.start.is_certain(Day)
                && test(cached_regex(r"^,?\s*$"), between)
        },
        |between, current, next| {
            let mut result = next.clone();
            result.index = current.index;
            result.text = format!("{}{}{}", current.text, between, result.text);
            let weekday = current.start.num(Weekday);
            result.start.assign(Weekday, weekday);
            if let Some(end) = &mut result.end {
                end.assign(Weekday, weekday);
            }
            result
        },
    )
}

/// `mergeDateTimeComponent`.
fn merge_date_time_component(date: &Components, time: &Components) -> Components {
    let mut c = date.clone();
    if time.is_certain(Hour) {
        c.assign(Hour, time.num(Hour));
        c.assign(Minute, time.num(Minute));
        if time.is_certain(Second) {
            c.assign(Second, time.num(Second));
            if time.is_certain(Millisecond) {
                c.assign(Millisecond, time.num(Millisecond));
            } else {
                c.imply(Millisecond, time.num(Millisecond));
            }
        } else {
            c.imply(Second, time.num(Second));
            c.imply(Millisecond, time.num(Millisecond));
        }
    } else {
        c.imply(Hour, time.num(Hour));
        c.imply(Minute, time.num(Minute));
        c.imply(Second, time.num(Second));
        c.imply(Millisecond, time.num(Millisecond));
    }
    if time.is_certain(TimezoneOffset) {
        c.assign(TimezoneOffset, time.num(TimezoneOffset));
    }
    let date_meridiem =
        date.get(Meridiem).is_some() && (date.is_certain(Meridiem) || date.tags.iter().any(|t| t.starts_with("casualReference/")));
    if time.is_certain(Meridiem) {
        c.assign(Meridiem, time.num(Meridiem));
    } else if time.get(Meridiem).is_some() && !date_meridiem {
        c.imply(Meridiem, time.num(Meridiem));
    }
    if c.get(Meridiem) == Some(PM) && c.num(Hour) < 12 {
        let hour = c.num(Hour) + 12;
        if time.is_certain(Hour) {
            c.assign(Hour, hour);
        } else {
            c.imply(Hour, hour);
        }
    }
    for tag in date.tags.iter().chain(&time.tags) {
        c.tag(tag);
    }
    c
}

/// `mergeDateTimeResult`.
fn merge_date_time_result(date: ParsedDate, time: &ParsedDate) -> ParsedDate {
    let mut result = date.clone();
    result.start = merge_date_time_component(&date.start, &time.start);
    if date.end.is_some() || time.end.is_some() {
        let end_date = date.end.as_ref().unwrap_or(&date.start);
        let end_time = time.end.as_ref().unwrap_or(&time.start);
        let mut end = merge_date_time_component(end_date, end_time);
        if date.end.is_none() && end.date().time < result.start.date().time {
            let mut next_day = end.date();
            next_day.set_date(next_day.date() + 1);
            if end.is_certain(Day) {
                end.assign_similar_date(next_day);
            } else {
                end.imply_similar_date(next_day);
            }
        }
        result.end = Some(end);
    }
    result
}

cached!(date_time_between, r"^\s*(T|at|after|before|on|of|,|-|\.|∙|:)?\s*$".to_string());

fn merge_date_time(context: &Context, results: Vec<ParsedDate>) -> Vec<ParsedDate> {
    merging(
        context,
        results,
        |between, current, next| {
            ((current.start.is_only_date() && next.start.is_only_time()) || (next.start.is_only_date() && current.start.is_only_time()))
                && test(date_time_between(), between)
        },
        |between, current, next| {
            let (index, text) = (current.index, format!("{}{}{}", current.text, between, next.text));
            let mut result =
                if current.start.is_only_date() { merge_date_time_result(current, &next) } else { merge_date_time_result(next, &current) };
            result.index = index;
            result.text = text;
            result
        },
    )
}

/// chrono's `TIMEZONE_ABBR_MAP`: fixed offsets, or US/EU daylight rules.
enum TimezoneRule {
    Fixed(i64),
    /// Offsets during and outside daylight time; `us` picks the American rules.
    Dst {
        during: i64,
        outside: i64,
        us: bool,
    },
}

fn timezone_rule(abbr: &str) -> Option<TimezoneRule> {
    const FIXED: &[(&str, i64)] = &[
        ("ACDT", 630),
        ("ACST", 570),
        ("ADT", -180),
        ("AEDT", 660),
        ("AEST", 600),
        ("AFT", 270),
        ("AKDT", -480),
        ("AKST", -540),
        ("ALMT", 360),
        ("AMST", -180),
        ("AMT", -240),
        ("ANAST", 720),
        ("ANAT", 720),
        ("AQTT", 300),
        ("ART", -180),
        ("AST", -240),
        ("AWDT", 540),
        ("AWST", 480),
        ("AZOST", 0),
        ("AZOT", -60),
        ("AZST", 300),
        ("AZT", 240),
        ("BNT", 480),
        ("BOT", -240),
        ("BRST", -120),
        ("BRT", -180),
        ("BST", 60),
        ("BTT", 360),
        ("CAST", 480),
        ("CAT", 120),
        ("CCT", 390),
        ("CDT", -300),
        ("CEST", 120),
        ("CHADT", 825),
        ("CHAST", 765),
        ("CKT", -600),
        ("CLST", -180),
        ("CLT", -240),
        ("COT", -300),
        ("CST", -360),
        ("CVT", -60),
        ("CXT", 420),
        ("DAVT", 420),
        ("EASST", -300),
        ("EAST", -360),
        ("EAT", 180),
        ("ECT", -300),
        ("EDT", -240),
        ("EEST", 180),
        ("EET", 120),
        ("EGST", 0),
        ("EGT", -60),
        ("EST", -300),
        ("FJST", 780),
        ("FJT", 720),
        ("FKST", -180),
        ("FKT", -240),
        ("FNT", -120),
        ("GALT", -360),
        ("GAMT", -540),
        ("GET", 240),
        ("GFT", -180),
        ("GILT", 720),
        ("GMT", 0),
        ("GST", 240),
        ("GYT", -240),
        ("HAA", -180),
        ("HAC", -300),
        ("HADT", -540),
        ("HAE", -240),
        ("HAP", -420),
        ("HAR", -360),
        ("HAST", -600),
        ("HAT", -90),
        ("HAY", -480),
        ("HKT", 480),
        ("HLV", -210),
        ("HNA", -240),
        ("HNC", -360),
        ("HNE", -300),
        ("HNP", -480),
        ("HNR", -420),
        ("HNT", -150),
        ("HNY", -540),
        ("HOVT", 420),
        ("ICT", 420),
        ("IDT", 180),
        ("IOT", 360),
        ("IRDT", 270),
        ("IRKST", 540),
        ("IRKT", 540),
        ("IRST", 210),
        ("IST", 330),
        ("JST", 540),
        ("KGT", 360),
        ("KRAST", 480),
        ("KRAT", 480),
        ("KST", 540),
        ("KUYT", 240),
        ("LHDT", 660),
        ("LHST", 630),
        ("LINT", 840),
        ("MAGST", 720),
        ("MAGT", 720),
        ("MART", -510),
        ("MAWT", 300),
        ("MDT", -360),
        ("MESZ", 120),
        ("MEZ", 60),
        ("MHT", 720),
        ("MMT", 390),
        ("MSD", 240),
        ("MSK", 180),
        ("MST", -420),
        ("MUT", 240),
        ("MVT", 300),
        ("MYT", 480),
        ("NCT", 660),
        ("NDT", -90),
        ("NFT", 690),
        ("NOVST", 420),
        ("NOVT", 360),
        ("NPT", 345),
        ("NST", -150),
        ("NUT", -660),
        ("NZDT", 780),
        ("NZST", 720),
        ("OMSST", 420),
        ("OMST", 420),
        ("PDT", -420),
        ("PET", -300),
        ("PETST", 720),
        ("PETT", 720),
        ("PGT", 600),
        ("PHOT", 780),
        ("PHT", 480),
        ("PKT", 300),
        ("PMDT", -120),
        ("PMST", -180),
        ("PONT", 660),
        ("PST", -480),
        ("PWT", 540),
        ("PYST", -180),
        ("PYT", -240),
        ("RET", 240),
        ("SAMT", 240),
        ("SAST", 120),
        ("SBT", 660),
        ("SCT", 240),
        ("SGT", 480),
        ("SRT", -180),
        ("SST", -660),
        ("TAHT", -600),
        ("TFT", 300),
        ("TJT", 300),
        ("TKT", 780),
        ("TLT", 540),
        ("TMT", 300),
        ("TVT", 720),
        ("ULAT", 480),
        ("UTC", 0),
        ("UYST", -120),
        ("UYT", -180),
        ("UZT", 300),
        ("VET", -210),
        ("VLAST", 660),
        ("VLAT", 660),
        ("VUT", 660),
        ("WAST", 120),
        ("WAT", 60),
        ("WEST", 60),
        ("WESZ", 60),
        ("WET", 0),
        ("WEZ", 0),
        ("WFT", 720),
        ("WGST", -120),
        ("WGT", -180),
        ("WIB", 420),
        ("WIT", 540),
        ("WITA", 480),
        ("WST", 780),
        ("WT", 0),
        ("YAKST", 600),
        ("YAKT", 600),
        ("YAPT", 600),
        ("YEKST", 360),
        ("YEKT", 360),
    ];
    if let Some(offset) = lookup(FIXED, abbr) {
        return Some(TimezoneRule::Fixed(offset));
    }
    Some(match abbr {
        "CET" => TimezoneRule::Dst { during: 120, outside: 60, us: false },
        "CT" => TimezoneRule::Dst { during: -300, outside: -360, us: true },
        "ET" => TimezoneRule::Dst { during: -240, outside: -300, us: true },
        "MT" => TimezoneRule::Dst { during: -360, outside: -420, us: true },
        "PT" => TimezoneRule::Dst { during: -420, outside: -480, us: true },
        _ => return None,
    })
}

/// `getNthWeekdayOfMonth`.
fn nth_weekday_of_month(zone: Zone, year: i64, month: i64, weekday: i64, n: i64, hour: i64) -> JsDate {
    let mut day = 0;
    let mut i = 0;
    while i < n {
        day += 1;
        if JsDate::local(zone, year, month - 1, day, 0, 0, 0, 0).day() == weekday {
            i += 1;
        }
    }
    JsDate::local(zone, year, month - 1, day, hour, 0, 0, 0)
}

/// `getLastWeekdayOfMonth`.
fn last_weekday_of_month(zone: Zone, year: i64, month: i64, weekday: i64, hour: i64) -> JsDate {
    let one_indexed = if weekday == 0 { 7 } else { weekday };
    let mut date = JsDate::local(zone, year, month, 1, 12, 0, 0, 0);
    let first_next = if date.day() == 0 { 7 } else { date.day() };
    let diff = if first_next == one_indexed {
        7
    } else if first_next < one_indexed {
        7 + first_next - one_indexed
    } else {
        first_next - one_indexed
    };
    date.set_date(date.date() - diff);
    JsDate::local(zone, year, month - 1, date.date(), hour, 0, 0, 0)
}

/// `toTimezoneOffset`.
fn timezone_offset_of(abbr: &str, date: JsDate) -> Option<i64> {
    match timezone_rule(abbr)? {
        TimezoneRule::Fixed(offset) => Some(offset),
        TimezoneRule::Dst { during, outside, us } => {
            let year = date.full_year();
            let (start, end) = if us {
                (nth_weekday_of_month(date.zone, year, 3, 0, 2, 2), nth_weekday_of_month(date.zone, year, 11, 0, 1, 2))
            } else {
                (last_weekday_of_month(date.zone, year, 3, 0, 2), last_weekday_of_month(date.zone, year, 10, 0, 3))
            };
            Some(if date.time > start.time && !(date.time > end.time) { during } else { outside })
        }
    }
}

cached!(timezone_name, r"(?i)^\s*,?\s*\(?([A-Z]{2,4})\)?(?=[^A-Za-z0-9_]|$)".to_string());

fn extract_timezone_abbr(context: &Context, results: &mut [ParsedDate]) {
    for result in results.iter_mut() {
        let suffix = &context.text[result.end_index().min(context.text.len())..];
        let Ok(Some(m)) = timezone_name().captures(suffix) else { continue };
        let written = m.get(1).unwrap().as_str();
        let abbr = written.to_uppercase();
        let Some(extracted) = timezone_offset_of(&abbr, result.start.date()) else { continue };
        let current = result.start.get(TimezoneOffset);
        if current.is_some_and(|current| extracted != current) {
            if result.start.is_certain(TimezoneOffset) || abbr != written {
                continue;
            }
        }
        if result.start.is_only_date() && abbr != written {
            continue;
        }
        result.text.push_str(m.get(0).unwrap().as_str());
        if !result.start.is_certain(TimezoneOffset) {
            result.start.assign(TimezoneOffset, extracted);
        }
        if let Some(end) = &mut result.end {
            if !end.is_certain(TimezoneOffset) {
                end.assign(TimezoneOffset, extracted);
            }
        }
    }
}

fn forward_dates(context: &Context, results: &mut [ParsedDate]) {
    if !context.forward_date {
        return;
    }
    let reference = context.reference;
    for result in results.iter_mut() {
        if result.start.is_only_time() && reference.time > result.start.date().time {
            let mut following = reference;
            following.set_date(following.date() + 1);
            result.start.imply_similar_date(following);
            if let Some(end) = &mut result.end {
                if end.is_only_time() {
                    end.imply_similar_date(following);
                    if result.start.date().time > end.date().time {
                        following.set_date(following.date() + 1);
                        end.imply_similar_date(following);
                    }
                }
            }
        }
        if result.start.is_only_weekday() && reference.time > result.start.date().time {
            let days = match days_forward_to_weekday(reference, result.start.num(Weekday)) {
                0 => 7,
                days => days,
            };
            let forwarded = add_days(reference, days);
            result.start.imply_similar_date(forwarded);
            let start_time = result.start.date().time;
            if let Some(end) = &mut result.end {
                if start_time > end.date().time {
                    end.imply_similar_date(forwarded);
                }
            }
        }
        if result.start.is_date_with_unknown_year() && reference.time > result.start.date().time {
            let mut i = 0;
            while i < 3 && reference.time > result.start.date().time {
                let year = result.start.num(Year) + 1;
                result.start.imply(Year, year);
                if let Some(end) = &mut result.end {
                    if !end.is_certain(Year) {
                        let year = end.num(Year) + 1;
                        end.imply(Year, year);
                    }
                }
                i += 1;
            }
        }
    }
}

fn unlikely_format(results: Vec<ParsedDate>) -> Vec<ParsedDate> {
    results
        .into_iter()
        .filter(|result| {
            let squeezed = result.text.replacen(' ', "", 1);
            if test(cached_regex(r"^[0-9]*(\.[0-9]*)?$"), &squeezed) {
                return false;
            }
            result.start.is_valid_date() && result.end.as_ref().is_none_or(Components::is_valid_date)
        })
        .collect()
}

cached!(year_suffix, format!(r"(?i)^\s*({})", patterns().year));

fn extract_year_suffix(context: &Context, results: &mut [ParsedDate]) {
    for result in results.iter_mut() {
        if !result.start.is_date_with_unknown_year() {
            continue;
        }
        let suffix = &context.text[result.end_index().min(context.text.len())..];
        let Ok(Some(m)) = year_suffix().captures(suffix) else { continue };
        let whole = m.get(0).unwrap().as_str();
        if utf16_len(whole.trim()) <= 3 {
            continue;
        }
        let year = parse_year(m.get(1).unwrap().as_str());
        if let Some(end) = &mut result.end {
            end.assign(Year, year);
        }
        result.start.assign(Year, year);
        result.text.push_str(whole);
    }
}

cached!(date_range_between, r"(?i)^\s*(to|-|–|until|through|till)\s*$".to_string());

fn merge_date_range(context: &Context, results: Vec<ParsedDate>) -> Vec<ParsedDate> {
    merging(
        context,
        results,
        |between, current, next| current.end.is_none() && next.end.is_none() && test(date_range_between(), between),
        |between, mut from, mut to| {
            if !from.start.is_only_weekday() && !to.start.is_only_weekday() {
                for key in to.start.certain() {
                    if !from.start.is_certain(key) {
                        let value = to.start.num(key);
                        from.start.imply(key, value);
                    }
                }
                for key in from.start.certain() {
                    if !to.start.is_certain(key) {
                        let value = from.start.num(key);
                        to.start.imply(key, value);
                    }
                }
            }
            if from.start.date().time > to.start.date().time {
                let from_date = from.start.date();
                let to_date = to.start.date();
                let shifted = |date: JsDate, duration: Duration| add_duration(date, &mut duration.clone());
                if to.start.is_only_weekday() && shifted(to_date, Duration { day: Some(7.), ..Default::default() }).time > from_date.time {
                    let d = shifted(to_date, Duration { day: Some(7.), ..Default::default() });
                    to.start.imply(Day, d.date()).imply(Month, d.month() + 1).imply(Year, d.full_year());
                } else if from.start.is_only_weekday()
                    && shifted(from_date, Duration { day: Some(-7.), ..Default::default() }).time < to_date.time
                {
                    let d = shifted(from_date, Duration { day: Some(-7.), ..Default::default() });
                    from.start.imply(Day, d.date()).imply(Month, d.month() + 1).imply(Year, d.full_year());
                } else if to.start.is_date_with_unknown_year()
                    && shifted(to_date, Duration { year: Some(1.), ..Default::default() }).time > from_date.time
                {
                    let d = shifted(to_date, Duration { year: Some(1.), ..Default::default() });
                    to.start.imply(Year, d.full_year());
                } else if from.start.is_date_with_unknown_year()
                    && shifted(from_date, Duration { year: Some(-1.), ..Default::default() }).time < to_date.time
                {
                    let d = shifted(from_date, Duration { year: Some(-1.), ..Default::default() });
                    from.start.imply(Year, d.full_year());
                } else {
                    std::mem::swap(&mut from, &mut to);
                }
            }
            let index = from.index.min(to.index);
            let text = if from.index < to.index {
                format!("{}{}{}", from.text, between, to.text)
            } else {
                format!("{}{}{}", to.text, between, from.text)
            };
            ParsedDate { index, text, start: from.start, end: Some(to.start) }
        },
    )
}

cached!(in_before, r"(?i)(?<![A-Za-z0-9_])(in)$".to_string());

fn en_unlikely_format(context: &Context, results: Vec<ParsedDate>) -> Vec<ParsedDate> {
    results
        .into_iter()
        .filter(|result| {
            let text = result.text.trim();
            if text == context.text.trim() {
                return true;
            }
            if text.to_lowercase() == "may" {
                let before = context.text[..result.index].trim();
                if !test(in_before(), before) {
                    return false;
                }
            }
            !text.to_lowercase().ends_with("the second")
        })
        .collect()
}

/// `parser.parse(text, { instant: now }, { forwardDate })`: every date and
/// time phrase in `text`, in order.
pub fn parse(text: &str, now: JsDate, forward_date: bool) -> Vec<ParsedDate> {
    let context = Context { text, reference: now, forward_date };
    let mut results: Vec<ParsedDate> = PARSERS.iter().flat_map(|&parser| execute(&context, parser)).collect();
    results.sort_by_key(|result| result.index);
    // The casual configuration's refiners, in order.
    results = overlap_removal(results);
    results = merge_relative_after_date(&context, results);
    results = merge_relative_follow_by_date(&context, results);
    results = overlap_removal(results);
    extract_timezone_offset(&context, &mut results);
    results = merge_weekday(&context, results);
    results = merge_date_time(&context, results);
    extract_timezone_abbr(&context, &mut results);
    results = overlap_removal(results);
    forward_dates(&context, &mut results);
    results = unlikely_format(results);
    results = merge_date_time(&context, results);
    extract_year_suffix(&context, &mut results);
    results = merge_date_range(&context, results);
    en_unlikely_format(&context, results)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i64, mo: i64, d: i64, h: i64, mi: i64) -> JsDate {
        JsDate::local(Zone::Fixed(0), y, mo - 1, d, h, mi, 0, 0)
    }

    fn first(text: &str, now: JsDate) -> (String, Option<i64>, Option<i64>, Option<i64>, Option<i64>, Option<i64>) {
        let r = parse(text, now, true).into_iter().next().expect("a date");
        (r.text, r.start.get(Year), r.start.get(Month), r.start.get(Day), r.start.get(Hour), r.start.get(Minute))
    }

    #[test]
    fn relative_times_keep_their_seconds() {
        let now = JsDate::local(Zone::Fixed(0), 2026, 8, 27, 21, 15, 40, 0);
        let r = parse("in 10 seconds make a reminder", now, true).remove(0);
        assert_eq!(r.text, "in 10 seconds");
        assert_eq!((r.start.get(Hour), r.start.get(Minute), r.start.get(Second)), (Some(21), Some(15), Some(50)));
        assert!(r.start.is_certain(Second));
    }

    #[test]
    fn weekdays_times_and_casual_words() {
        let now = at(2026, 9, 27, 20, 48);
        assert_eq!(first("fri 3pm", now), ("fri 3pm".into(), Some(2026), Some(10), Some(2), Some(15), Some(0)));
        assert_eq!(first("tomorrow 9am", now).0, "tomorrow 9am");
        assert_eq!(first("next monday", now).3, Some(28));
        assert_eq!(first("Meet at 3", now).0, "at 3");
        assert_eq!(first("on March 5th", now), ("March 5th".into(), Some(2027), Some(3), Some(5), Some(12), Some(0)));
    }
}
