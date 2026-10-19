//! The Calendar pane's month: `calendarDays`, `noteDay` and
//! `dailyNoteIndex` (`src/calendar/dates.ts`), the labels `CalendarPane.tsx`
//! formats with `Intl` for `en-US`, and its keyboard moves.
//!
//! Days are [`crate::calendar::Day`]s (days since 1970-01-01), the local-noon
//! `Date`s of the TypeScript.

use std::collections::HashMap;

use crate::calendar::{Day, MONTH_NAMES, WEEKDAY_NAMES, date_key, local_day, parse_day, parts, weekday};
use crate::creation::model::{PeriodSettings, date_from_note};

/// A month: its year and month 0–11 (normalized).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Month {
    pub year: i64,
    pub month: i64,
}

impl Month {
    /// `localDay(year, month)`, rolled over as `Date` rolls it.
    pub fn new(year: i64, month: i64) -> Month {
        let (y, m, _) = parts(local_day(year, month, 1));
        Month { year: y, month: m - 1 }
    }

    /// The month holding a day.
    pub fn of(day: Day) -> Month {
        let (y, m, _) = parts(day);
        Month { year: y, month: m - 1 }
    }

    /// A saved `YYYY-MM` (the pane's `month` state).
    pub fn parse(value: &str) -> Option<Month> {
        parse_day(&format!("{value}-01")).map(Month::of)
    }

    /// `dateKey(date).slice(0, 7)`.
    pub fn key(self) -> String {
        format!("{:04}-{:02}", self.year, self.month + 1)
    }

    pub fn first(self) -> Day {
        local_day(self.year, self.month, 1)
    }

    pub fn offset(self, months: i64) -> Month {
        Month::new(self.year, self.month + months)
    }

    pub fn contains(self, day: Day) -> bool {
        Month::of(day) == self
    }

    /// `toLocaleDateString(undefined, { month: 'short' })`: "Sep".
    pub fn short_name(self) -> &'static str {
        &MONTH_NAMES[self.month as usize][..3]
    }

    /// `{ month: 'long', year: 'numeric' }`: "September 2026".
    pub fn title(self) -> String {
        format!("{} {}", MONTH_NAMES[self.month as usize], self.year)
    }
}

/// `calendarDays(month, monday)`: six full weeks from the week holding the
/// first of the month.
pub fn calendar_days(month: Month, monday: bool) -> [Day; 42] {
    let first = month.first();
    let offset = (weekday(first) + if monday { 6 } else { 0 }) % 7;
    std::array::from_fn(|i| first - offset + i as i64)
}

/// The column of a day in a week starting on Sunday or Monday (0–6).
pub fn column(day: Day, monday: bool) -> i64 {
    (weekday(day) + if monday { 6 } else { 0 }) % 7
}

/// The days a key moves by (`ArrowLeft` … `End`), within the week for
/// Home and End.
pub fn key_offset(key: &str, day: Day, monday: bool) -> Option<i64> {
    Some(match key {
        "left" => -1,
        "right" => 1,
        "up" => -7,
        "down" => 7,
        "home" => -column(day, monday),
        "end" => 6 - column(day, monday),
        _ => return None,
    })
}

/// `{ weekday: 'short' }`: "Sun".
pub fn short_weekday(day: Day) -> &'static str {
    &WEEKDAY_NAMES[weekday(day) as usize][..3]
}

/// `{ weekday: 'long' }`: "Sunday".
pub fn long_weekday(day: Day) -> &'static str {
    WEEKDAY_NAMES[weekday(day) as usize]
}

/// `{ weekday: 'long', month: 'long', day: 'numeric', year: 'numeric' }`:
/// "Wednesday, September 23, 2026".
pub fn long_label(day: Day) -> String {
    let (year, month, date) = parts(day);
    format!("{}, {} {date}, {year}", long_weekday(day), MONTH_NAMES[month as usize - 1])
}

/// `noteDay(path)`: a note named exactly `YYYY-MM-DD.md`.
pub fn note_day(path: &str) -> Option<String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let name = match name.len().checked_sub(3) {
        Some(at) if name.is_char_boundary(at) && name[at..].eq_ignore_ascii_case(".md") => &name[..at],
        _ => name,
    };
    parse_day(name).map(|_| name.to_owned())
}

/// `dailyNoteIndex(notes, rule)`: the notes for each day, by path, under
/// the daily rule (else any `YYYY-MM-DD` name).
pub fn daily_note_index<'a>(paths: impl IntoIterator<Item = &'a str>, rule: Option<&PeriodSettings>) -> HashMap<String, Vec<String>> {
    let mut index: HashMap<String, Vec<String>> = HashMap::new();
    for path in paths {
        let key = match rule {
            Some(rule) => date_from_note(path, rule),
            None => note_day(path),
        };
        if let Some(key) = key {
            index.entry(key).or_default().push(path.to_owned());
        }
    }
    for matches in index.values_mut() {
        matches.sort_by(|a, b| crate::collate::LOCALE.compare(a, b));
    }
    index
}

/// `dateKey`, re-exported for the pane.
pub fn key(day: Day) -> String {
    date_key(day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creation::model::{PeriodKind, Periods, dated_path, period_date};
    use chrono::NaiveDate;

    #[test]
    fn six_full_weeks_with_sunday_and_monday_starts_including_leap_years() {
        let days = calendar_days(Month::new(2024, 1), false);
        assert_eq!(days.len(), 42);
        assert_eq!(date_key(days[0]), "2024-01-28");
        assert!(days.iter().any(|&d| date_key(d) == "2024-02-29"));
        assert_eq!(date_key(calendar_days(Month::new(2024, 1), true)[0]), "2024-01-29");
        assert_eq!(Month::new(2025, -1).key(), "2024-12");
        let march: std::collections::HashSet<String> = calendar_days(Month::new(2026, 2), false).iter().map(|&d| date_key(d)).collect();
        assert_eq!(march.len(), 42);
    }

    #[test]
    fn validates_dates_instead_of_rolling_malformed_names() {
        assert!(parse_day("2025-02-29").is_none());
        assert!(parse_day("2024-02-29").is_some());
        assert!(parse_day("2026-13-01").is_none() && parse_day("2026-00-01").is_none());
        assert_eq!(note_day("Journal/2026-09-23.md").as_deref(), Some("2026-09-23"));
        assert_eq!(note_day("Journal/2026-09-23 notes.md"), None);
        assert_eq!(note_day("202609231200.md"), None);
    }

    #[test]
    fn keeps_every_duplicate_and_indexes_only_date_names() {
        let paths = ["Journal/2026-09-23.md", "Inbox/2026-09-23.md", "2026-09-24.md", "2026-02-30.md"];
        let index = daily_note_index(paths, None);
        assert_eq!(index.len(), 2);
        assert_eq!(index["2026-09-23"], ["Inbox/2026-09-23.md", "Journal/2026-09-23.md"]);
    }

    #[test]
    fn follows_the_daily_rule_and_periodic_paths() {
        let periods = Periods::default();
        let daily = periods.daily();
        let index = daily_note_index(["Journal/2026-09-23.md", "Inbox/2026-09-23.md", "Journal/Weekly/2026-W39.md"], Some(daily));
        assert_eq!(index.len(), 1);
        assert_eq!(index["2026-09-23"], ["Journal/2026-09-23.md"]);
        let day = NaiveDate::from_ymd_opt(2026, 9, 23).unwrap();
        let path = |kind| dated_path(periods.get(kind), period_date(kind, day));
        assert_eq!(path(PeriodKind::Monthly), "Journal/Monthly/2026-09.md");
        assert_eq!(path(PeriodKind::Quarterly), "Journal/Quarterly/2026-Q3.md");
        assert_eq!(path(PeriodKind::Yearly), "Journal/Yearly/2026.md");
    }

    #[test]
    fn labels_months_days_and_keys() {
        let day = parse_day("2026-09-23").unwrap();
        assert_eq!(long_label(day), "Wednesday, September 23, 2026");
        assert_eq!(short_weekday(day), "Wed");
        let month = Month::of(day);
        assert_eq!((month.short_name(), month.title(), month.key()), ("Sep", "September 2026".into(), "2026-09".into()));
        assert_eq!(Month::parse("2026-09"), Some(month));
        assert_eq!(Month::parse("2026-9"), None);
        assert_eq!(month.offset(4).key(), "2027-01");
        assert_eq!(key_offset("home", day, false), Some(-3));
        assert_eq!(key_offset("end", day, true), Some(4));
        assert!(month.contains(day) && !month.offset(1).contains(day));
    }
}
