//! Recurrence rules, ported from `src/tasks/recurrence.ts`: the Obsidian
//! Tasks wording (`every week on Monday`, `every month on the 15th`,
//! `… when done`) plus Todoist's shorthands (`daily`, `every other week`,
//! `every mon, fri`, `every!`). Dates are day numbers ([`calendar`]); the
//! TypeScript's local-noon `Date`s do the same arithmetic.

use crate::calendar::{self, Day};
use regex::Regex;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Day,
    Week,
    Month,
    Year,
}

impl Unit {
    fn name(self) -> &'static str {
        match self {
            Unit::Day => "day",
            Unit::Week => "week",
            Unit::Month => "month",
            Unit::Year => "year",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recurrence {
    pub interval: u32,
    pub unit: Unit,
    /// 0 = Sunday … 6 = Saturday, sorted.
    pub weekdays: Option<Vec<u8>>,
    /// 1–31, or -1 for the month's last day.
    pub month_day: Option<i32>,
    /// Repeat from the completion date instead of the planned date.
    pub from_completion: bool,
    /// YYYY-MM-DD: the last day the series may fall on (`… until 2026-12-31`).
    pub until: Option<String>,
}

const WEEKDAY_NAMES: [&str; 7] = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];

fn weekday(word: &str) -> Option<u8> {
    let lower = word.to_lowercase();
    let value = lower.strip_suffix(['.', ',']).unwrap_or(&lower);
    if value.chars().count() < 2 {
        return None;
    }
    let short_ok = value.chars().count() >= 3 || matches!(value, "tu" | "th" | "sa" | "su");
    WEEKDAY_NAMES.iter().position(|name| name.starts_with(value) && short_ok).map(|i| i as u8)
}

fn unit_word(word: &str) -> Option<Unit> {
    Some(match word {
        "day" | "days" => Unit::Day,
        "week" | "weeks" => Unit::Week,
        "month" | "months" => Unit::Month,
        "year" | "years" => Unit::Year,
        _ => return None,
    })
}

fn number_word(word: &str) -> Option<u32> {
    Some(match word {
        "other" | "two" => 2,
        "three" => 3,
        "four" => 4,
        "five" => 5,
        "six" => 6,
        "seven" => 7,
        "eight" => 8,
        "nine" => 9,
        "ten" => 10,
        "twelve" => 12,
        _ => return None,
    })
}

fn ordinal(word: &str) -> Option<i32> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^([0-9]{1,2})(?:st|nd|rd|th)?$").unwrap());
    let value: i32 = re.captures(word)?.get(1)?.as_str().parse().ok()?;
    (1..=31).contains(&value).then_some(value)
}

fn weekday_list(words: &[&str]) -> Option<Vec<u8>> {
    let mut days = Vec::new();
    for word in words {
        if *word == "and" || *word == "," || word.is_empty() {
            continue;
        }
        let day = weekday(word)?;
        if !days.contains(&day) {
            days.push(day);
        }
    }
    days.sort();
    (!days.is_empty()).then_some(days)
}

/// `the 15th`, `the last day`, `15`, `last` → a month day.
fn month_day(words: &[&str]) -> Option<i32> {
    let rest: Vec<&&str> = words.iter().filter(|word| **word != "the" && **word != "day").collect();
    if rest.len() != 1 {
        return None;
    }
    if *rest[0] == "last" { Some(-1) } else { ordinal(rest[0]) }
}

fn rule(interval: u32, unit: Unit, from_completion: bool) -> Recurrence {
    Recurrence { interval, unit, weekdays: None, month_day: None, from_completion, until: None }
}

/// `parseRecurrence`.
pub fn parse_recurrence(text: &str) -> Option<Recurrence> {
    static UNTIL: OnceLock<Regex> = OnceLock::new();
    static SPACES: OnceLock<Regex> = OnceLock::new();
    static WHEN_DONE: OnceLock<Regex> = OnceLock::new();
    let until = UNTIL.get_or_init(|| Regex::new(r"(?i)\s+until\s+([0-9]{4}-[0-9]{2}-[0-9]{2})\s*$").unwrap());
    if let Some(ending) = until.captures(text) {
        let whole = ending.get(0).unwrap();
        let mut parsed = parse_recurrence(&text[..whole.start()])?;
        let day = ending.get(1).unwrap().as_str();
        calendar::parse_day(day)?;
        parsed.until = Some(day.to_string());
        return Some(parsed);
    }
    let spaces = SPACES.get_or_init(|| Regex::new(r"\s+").unwrap());
    let mut value = spaces.replace_all(&text.trim().to_lowercase(), " ").into_owned();
    let mut from_completion = false;
    let when_done = WHEN_DONE.get_or_init(|| Regex::new(r"(?:^|[^a-z0-9_])when done$|^when done$").unwrap());
    if when_done.is_match(&value) || value == "when done" {
        from_completion = true;
        let cut = value.len() - "when done".len();
        value = value[..cut].trim_end().to_string();
    }
    if let Some(rest) = value.strip_prefix("every!") {
        from_completion = true;
        value = format!("every {}", rest.trim());
    }
    match value.as_str() {
        "daily" => return Some(rule(1, Unit::Day, from_completion)),
        "weekly" => return Some(rule(1, Unit::Week, from_completion)),
        "monthly" => return Some(rule(1, Unit::Month, from_completion)),
        "yearly" | "annually" => return Some(rule(1, Unit::Year, from_completion)),
        _ => {}
    }
    let spaced = value.replace(',', " , ");
    let mut words: Vec<&str> = spaced.split(' ').filter(|w| !w.is_empty()).collect();
    if words.is_empty() || words.remove(0) != "every" || words.is_empty() {
        return None;
    }
    if words == ["weekday"] {
        return Some(Recurrence { weekdays: Some(vec![1, 2, 3, 4, 5]), ..rule(1, Unit::Week, from_completion) });
    }
    if words == ["weekend"] {
        return Some(Recurrence { weekdays: Some(vec![0, 6]), ..rule(1, Unit::Week, from_completion) });
    }
    if let Some(days) = weekday_list(&words) {
        return Some(Recurrence { weekdays: Some(days), ..rule(1, Unit::Week, from_completion) });
    }
    if let Some(day) = month_day(&words) {
        return Some(Recurrence { month_day: Some(day), ..rule(1, Unit::Month, from_completion) });
    }
    let mut interval: f64 = 1.;
    if words[0].bytes().all(|b| b.is_ascii_digit()) {
        interval = words.remove(0).parse().unwrap_or(f64::INFINITY);
    } else if let Some(n) = number_word(words[0]) {
        words.remove(0);
        interval = n as f64;
    }
    let unit = unit_word(if words.is_empty() { "" } else { words.remove(0) })?;
    if !(1.0..=999.0).contains(&interval) {
        return None;
    }
    let interval = interval as u32;
    if words.is_empty() {
        return Some(rule(interval, unit, from_completion));
    }
    if words.remove(0) != "on" {
        return None;
    }
    match unit {
        Unit::Week => weekday_list(&words).map(|days| Recurrence { weekdays: Some(days), ..rule(interval, unit, from_completion) }),
        Unit::Month => month_day(&words).map(|day| Recurrence { month_day: Some(day), ..rule(interval, unit, from_completion) }),
        _ => None,
    }
}

fn suffix(day: i32) -> &'static str {
    if (11..=13).contains(&(day % 100)) {
        return "th";
    }
    match day % 10 {
        1 => "st",
        2 => "nd",
        3 => "rd",
        _ => "th",
    }
}

/// `formatRecurrence`: canonical Obsidian Tasks wording.
pub fn format_recurrence(rule: &Recurrence) -> String {
    let every =
        if rule.interval == 1 { format!("every {}", rule.unit.name()) } else { format!("every {} {}s", rule.interval, rule.unit.name()) };
    let mut text = every.clone();
    if let (Unit::Week, Some(days)) = (rule.unit, &rule.weekdays) {
        if !days.is_empty() {
            text = if rule.interval == 1 && days == &[1, 2, 3, 4, 5] {
                "every weekday".to_string()
            } else {
                let names: Vec<String> = days
                    .iter()
                    .map(|d| {
                        let name = WEEKDAY_NAMES[*d as usize];
                        format!("{}{}", name[..1].to_uppercase(), &name[1..])
                    })
                    .collect();
                format!("{every} on {}", names.join(", "))
            };
        }
    }
    if let (Unit::Month, Some(day)) = (rule.unit, rule.month_day) {
        text = format!("{every} on the {}", if day == -1 { "last day".to_string() } else { format!("{day}{}", suffix(day)) });
    }
    if rule.from_completion {
        text.push_str(" when done");
    }
    match &rule.until {
        Some(until) => format!("{text} until {until}"),
        None => text,
    }
}

fn days_in(year: i64, month: i64) -> i64 {
    calendar::parts(calendar::local_day(year, month + 1, 0)).2
}

fn with_month_day(year: i64, month: i64, day: i32) -> Day {
    let last = days_in(year, month);
    calendar::local_day(year, month, if day == -1 { last } else { (day as i64).min(last) })
}

/// Whole Monday-to-Sunday weeks (ISO, RRULE's default).
fn week_index(day: Day) -> i64 {
    (day + 3).div_euclid(7)
}

fn matches(rule: &Recurrence, day: Day) -> bool {
    let (year, month, date) = calendar::parts(day);
    if let (Unit::Week, Some(days)) = (rule.unit, &rule.weekdays) {
        if !days.is_empty() {
            return days.contains(&(calendar::weekday(day) as u8));
        }
    }
    if let (Unit::Month, Some(month_day)) = (rule.unit, rule.month_day) {
        return date == if month_day == -1 { days_in(year, month - 1) } else { month_day as i64 };
    }
    true
}

/// The first occurrence strictly after `from`.
fn step(rule: &Recurrence, from: Day) -> Day {
    let interval = rule.interval as i64;
    let (year, month, date) = calendar::parts(from);
    let month0 = month - 1;
    match rule.unit {
        Unit::Day => from + interval,
        Unit::Week => {
            let Some(days) = rule.weekdays.as_ref().filter(|d| !d.is_empty()) else { return from + 7 * interval };
            let start = week_index(from);
            for offset in 1..=7 * interval + 7 {
                let day = from + offset;
                if days.contains(&(calendar::weekday(day) as u8)) && (week_index(day) - start) % interval == 0 {
                    return day;
                }
            }
            from + 7 * interval
        }
        Unit::Month => {
            if let Some(month_day) = rule.month_day {
                let same = with_month_day(year, month0, month_day);
                if same > from && interval == 1 {
                    return same;
                }
                return with_month_day(year, month0 + interval, month_day);
            }
            with_month_day(year, month0 + interval, date as i32)
        }
        Unit::Year => with_month_day(year + interval, month0, date as i32),
    }
}

/// `fallsOn`: whether the series falls on `day`, counting intervals from
/// `anchor` in either direction.
pub fn falls_on(rule: &Recurrence, anchor: &str, day: &str) -> bool {
    if rule.until.as_deref().is_some_and(|until| day > until) {
        return false;
    }
    let (Some(start), Some(date)) = (calendar::parse_day(anchor), calendar::parse_day(day)) else { return false };
    let interval = rule.interval as i64;
    let days = date - start;
    let (sy, sm, sd) = calendar::parts(start);
    let (dy, dm, dd) = calendar::parts(date);
    let months = (dy - sy) * 12 + dm - sm;
    let same_month_day = |day: i64| dd == day.min(days_in(dy, dm - 1));
    match rule.unit {
        Unit::Day => days.rem_euclid(interval) == 0,
        Unit::Week => match rule.weekdays.as_ref().filter(|d| !d.is_empty()) {
            None => days.rem_euclid(7 * interval) == 0,
            Some(weekdays) => {
                weekdays.contains(&(calendar::weekday(date) as u8)) && (week_index(date) - week_index(start)).rem_euclid(interval) == 0
            }
        },
        Unit::Month => {
            if months.rem_euclid(interval) != 0 {
                return false;
            }
            if rule.month_day == Some(-1) { dd == days_in(dy, dm - 1) } else { same_month_day(rule.month_day.map_or(sd, |d| d as i64)) }
        }
        Unit::Year => dm == sm && (dy - sy).rem_euclid(interval) == 0 && same_month_day(sd),
    }
}

/// `firstOccurrence`: the first date on or after `today` that the rule allows.
pub fn first_occurrence(rule: &Recurrence, today: &str) -> String {
    let day = calendar::parse_day(today).expect("a valid day");
    calendar::date_key(if matches(rule, day) { day } else { step(rule, day) })
}

/// `nextOccurrence`: the date after completing an occurrence.
pub fn next_occurrence(rule: &Recurrence, planned: Option<&str>, completed: &str) -> String {
    let today = calendar::parse_day(completed).expect("a valid day");
    let base = if rule.from_completion || planned.is_none() { today } else { planned.and_then(calendar::parse_day).unwrap_or(today) };
    let mut next = step(rule, base);
    let mut guard = 0;
    while !rule.from_completion && next <= today && guard < 5000 {
        next = step(rule, next);
        guard += 1;
    }
    calendar::date_key(next)
}

/// `occurrenceAfter`.
pub fn occurrence_after(rule: &Recurrence, day: &str) -> Option<String> {
    let next = calendar::date_key(step(rule, calendar::parse_day(day)?));
    if rule.until.as_deref().is_some_and(|until| next.as_str() > until) { None } else { Some(next) }
}

/// `occurrences`: dates a series from `anchor` falls on within `from..=to`.
pub fn occurrences(rule: &Recurrence, anchor: &str, from: &str, to: &str, limit: usize) -> Vec<String> {
    let (Some(start), Some(end)) = (calendar::parse_day(from), calendar::parse_day(to)) else { return Vec::new() };
    let mut found = Vec::new();
    let mut day = calendar::parse_day(anchor);
    let mut guard = 0;
    while let Some(current) = day {
        if current > end || found.len() >= limit || guard >= 20_000 {
            break;
        }
        let key = calendar::date_key(current);
        if rule.until.as_deref().is_some_and(|until| key.as_str() > until) {
            break;
        }
        if current >= start {
            found.push(key);
        }
        day = Some(step(rule, current));
        guard += 1;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(text: &str) -> Recurrence {
        parse_recurrence(text).unwrap_or_else(|| panic!("{text}"))
    }

    // tests/tasks.test.ts › recurrence
    #[test]
    fn reads_rules() {
        assert_eq!(parse_recurrence("every day"), Some(rule(1, Unit::Day, false)));
        assert_eq!((p("every 3 days").interval, p("every 3 days").unit), (3, Unit::Day));
        assert_eq!((p("every other week").interval, p("every other week").unit), (2, Unit::Week));
        assert_eq!(p("every weekday").weekdays, Some(vec![1, 2, 3, 4, 5]));
        assert_eq!(p("every mon, wed and fri").weekdays, Some(vec![1, 3, 5]));
        let r = p("every 2 weeks on Tuesday");
        assert_eq!((r.interval, r.weekdays), (2, Some(vec![2])));
        assert_eq!(p("every month on the 15th").month_day, Some(15));
        assert_eq!(p("every last day").month_day, Some(-1));
        let r = p("every! 2 days");
        assert_eq!((r.interval, r.from_completion), (2, true));
        let r = p("every week when done");
        assert_eq!((r.unit, r.from_completion), (Unit::Week, true));
        assert_eq!(p("monthly").unit, Unit::Month);
        assert_eq!(parse_recurrence("every blue moon"), None);
        assert_eq!(parse_recurrence("every"), None);
    }

    #[test]
    fn formats_rules() {
        assert_eq!(format_recurrence(&p("every mon, fri")), "every week on Monday, Friday");
        assert_eq!(format_recurrence(&p("every weekday")), "every weekday");
        assert_eq!(format_recurrence(&p("every 22nd")), "every month on the 22nd");
        assert_eq!(format_recurrence(&p("every! 3 months")), "every 3 months when done");
    }

    #[test]
    fn next_and_first_occurrences() {
        let n = |rule: &str, planned: &str, done: &str| next_occurrence(&p(rule), Some(planned), done);
        assert_eq!(n("every day", "2026-09-26", "2026-09-26"), "2026-09-27");
        assert_eq!(n("every day", "2026-09-20", "2026-09-26"), "2026-09-27");
        assert_eq!(n("every week", "2026-09-30", "2026-09-26"), "2026-10-07");
        assert_eq!(n("every weekday", "2026-09-25", "2026-09-25"), "2026-09-28");
        assert_eq!(n("every mon, wed", "2026-09-28", "2026-09-28"), "2026-09-30");
        assert_eq!(n("every 2 weeks on monday", "2026-09-28", "2026-09-28"), "2026-10-12");
        assert_eq!(n("every month", "2026-01-31", "2026-01-31"), "2026-02-28");
        assert_eq!(n("every last day", "2026-01-31", "2026-01-31"), "2026-02-28");
        assert_eq!(n("every 15th", "2026-09-10", "2026-09-10"), "2026-09-15");
        assert_eq!(n("every year", "2028-02-29", "2028-02-29"), "2029-02-28");
        assert_eq!(n("every! 3 days", "2026-09-01", "2026-09-26"), "2026-09-29");
        assert_eq!(first_occurrence(&p("every monday"), "2026-09-26"), "2026-09-28");
        assert_eq!(first_occurrence(&p("every saturday"), "2026-09-26"), "2026-09-26");
    }

    // tests/task-occurrences.test.ts › recurrence
    #[test]
    fn end_dates_and_falls_on() {
        let r = p("every weekday until 2026-12-31");
        assert_eq!((r.unit, r.weekdays.clone(), r.until.as_deref()), (Unit::Week, Some(vec![1, 2, 3, 4, 5]), Some("2026-12-31")));
        assert_eq!(format_recurrence(&p("every week on Monday until 2027-01-04")), "every week on Monday until 2027-01-04");
        assert_eq!(parse_recurrence("every day until someday"), None);
        let fortnight = p("every 2 weeks on Monday");
        assert!(falls_on(&fortnight, "2026-10-05", "2026-10-19"));
        assert!(!falls_on(&fortnight, "2026-10-05", "2026-10-12"));
        assert!(falls_on(&fortnight, "2026-10-05", "2026-09-21"));
        assert!(falls_on(&p("every month on the last day"), "2026-09-30", "2027-02-28"));
        assert!(falls_on(&p("every 3 days"), "2026-10-05", "2026-10-02"));
        assert!(!falls_on(&p("every weekday until 2026-10-06"), "2026-10-05", "2026-10-07"));
    }

    // tests/reminders.test.ts › expands recurring series within a range
    #[test]
    fn expands_series() {
        assert_eq!(
            occurrences(&p("every weekday"), "2026-09-25", "2026-09-26", "2026-09-30", 400),
            ["2026-09-28", "2026-09-29", "2026-09-30"]
        );
        assert_eq!(
            occurrences(&p("every week"), "2026-09-01", "2026-09-01", "2026-09-30", 400),
            ["2026-09-01", "2026-09-08", "2026-09-15", "2026-09-22", "2026-09-29"]
        );
    }
}
