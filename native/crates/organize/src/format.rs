//! Labels and orderings of `src/tasks/format.ts`, as `Intl` writes them for
//! `en-US` (the Electron app's locale on Macklin's machine).

use crate::document::TaskEntry;
use note_model::calendar;
use std::cmp::Ordering;

pub use note_model::calendar::{add_days as add_days_opt, day_label, time_label};

/// `addDays`, for a valid day.
pub fn add_days(day: &str, days: i64) -> String {
    calendar::add_days(day, days).unwrap_or_else(|| day.to_owned())
}

pub fn days_between(from: &str, to: &str) -> i64 {
    calendar::days_between(from, to).unwrap_or(0)
}

/// `weekStart`: the first day of the week holding `day`.
pub fn week_start(day: &str, monday: bool) -> String {
    let Some(parsed) = calendar::parse_day(day) else { return day.to_owned() };
    let weekday = calendar::weekday(parsed);
    add_days(day, -((weekday + if monday { 6 } else { 0 }) % 7))
}

const SHORT_WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// `{ weekday: 'short' }`: "Sat".
pub fn short_weekday(day: &str) -> &'static str {
    calendar::parse_day(day).map_or("", |d| SHORT_WEEKDAYS[calendar::weekday(d) as usize])
}

/// `{ weekday: 'narrow' }`: "S".
pub fn narrow_weekday(day: &str) -> &'static str {
    calendar::parse_day(day).map_or("", |d| &SHORT_WEEKDAYS[calendar::weekday(d) as usize][..1])
}

/// `longDay`: `{ weekday: 'short', month: 'short', day: 'numeric' }`: "Sat, Sep 26".
pub fn long_day(day: &str) -> String {
    let Some(parsed) = calendar::parse_day(day) else { return day.to_owned() };
    format!("{}, {}", SHORT_WEEKDAYS[calendar::weekday(parsed) as usize], calendar::short_date(parsed))
}

/// `toLocaleDateString(undefined, { dateStyle: 'full' })`: "Saturday, September 26, 2026".
pub fn full_day(day: &str) -> String {
    crate::time::long_date(day)
}

/// `{ month: 'long', year: 'numeric' }`: "September 2026".
pub fn month_year(day: &str) -> String {
    let Some(parsed) = calendar::parse_day(day) else { return day.to_owned() };
    let (year, month, _) = calendar::parts(parsed);
    format!("{} {year}", calendar::MONTH_NAMES[month as usize - 1])
}

/// `{ month: 'short' }` (and the year when asked): "Sep", "Sep 2026".
pub fn short_month(day: &str, year: bool) -> String {
    let Some(parsed) = calendar::parse_day(day) else { return day.to_owned() };
    let (y, month, _) = calendar::parts(parsed);
    let name = &calendar::MONTH_NAMES[month as usize - 1][..3];
    if year { format!("{name} {y}") } else { name.to_owned() }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayTone {
    Overdue,
    Today,
    Tomorrow,
    Week,
    Later,
    /// A timed one-off task whose day has passed: missed, not overdue.
    Past,
}

/// `dayTone`.
pub fn day_tone(day: &str, today: &str) -> DayTone {
    match days_between(today, day) {
        offset if offset < 0 => DayTone::Overdue,
        0 => DayTone::Today,
        1 => DayTone::Tomorrow,
        offset if offset < 7 => DayTone::Week,
        _ => DayTone::Later,
    }
}

/// `compactTime`: short times for crowded cells, `11a`, `4:30p`.
pub fn compact_time(time: &str) -> String {
    let mut parts = time.split(':').map(|p| p.parse::<i64>().unwrap_or(0));
    let (hours, minutes) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    let hour = if hours % 12 == 0 { 12 } else { hours % 12 };
    let tail = if minutes != 0 { format!(":{minutes:02}") } else { String::new() };
    format!("{hour}{tail}{}", if hours < 12 { "a" } else { "p" })
}

/// `durationLabel`: "45 min", "1 h 30 min".
pub fn duration_label(minutes: u32) -> String {
    let (hours, rest) = (minutes / 60, minutes % 60);
    match (hours, rest) {
        (0, rest) => format!("{rest} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, rest) => format!("{hours} h {rest} min"),
    }
}

/// `new Intl.DateTimeFormat(undefined, { hour: 'numeric' })`: "1 AM".
pub fn hour_label(hour: i64) -> String {
    let h = if hour % 12 == 0 { 12 } else { hour % 12 };
    format!("{h} {}", if hour % 24 < 12 { "AM" } else { "PM" })
}

/// `byTime`: timed tasks first in time order, then by priority, then as

/// The ISO 8601 week number of `day` (`YYYY-MM-DD`): weeks start on
/// Monday, and week 1 holds the year's first Thursday.
pub fn iso_week(day: &str) -> u32 {
    let Some(date) = calendar::parse_day(day) else { return 0 };
    let (year, _, _) = calendar::parts(date);
    let ordinal = days_between(&format!("{year:04}-01-01"), day) + 1;
    // 2024-01-01 was a Monday: 1 is Monday, 7 Sunday.
    let weekday = days_between("2024-01-01", day).rem_euclid(7) + 1;
    let week = (ordinal - weekday + 10) / 7;
    if week < 1 {
        return iso_week(&format!("{:04}-12-28", year - 1));
    }
    if week == 53 && days_between(day, &format!("{:04}-01-04", year + 1)) < 8 - weekday {
        return 1;
    }
    week as u32
}

/// they appear in their notes.
pub fn by_time(a: &TaskEntry, b: &TaskEntry) -> Ordering {
    match (&a.time, &b.time) {
        (Some(x), Some(y)) if x != y => return x.cmp(y),
        (Some(_), None) => return Ordering::Less,
        (None, Some(_)) => return Ordering::Greater,
        _ => {}
    }
    a.priority.cmp(&b.priority).then_with(|| note_model::locale_compare(&a.path, &b.path)).then(a.line.cmp(&b.line))
}

/// `byDate`.
pub fn by_date(a: &TaskEntry, b: &TaskEntry) -> Ordering {
    let x = a.date.as_deref().unwrap_or("9999");
    let y = b.date.as_deref().unwrap_or("9999");
    x.cmp(y).then_with(|| by_time(a, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(long_day("2026-09-26"), "Sat, Sep 26");
        assert_eq!(week_start("2026-09-30", false), "2026-09-27");
        assert_eq!(week_start("2026-09-30", true), "2026-09-28");
        assert_eq!(week_start("2026-09-27", true), "2026-09-21");
        assert_eq!(compact_time("11:00"), "11a");
        assert_eq!(compact_time("16:30"), "4:30p");
        assert_eq!(compact_time("00:05"), "12:05a");
        assert_eq!(duration_label(90), "1 h 30 min");
        assert_eq!(duration_label(45), "45 min");
        assert_eq!(duration_label(60), "1 h");
        assert_eq!(hour_label(13), "1 PM");
        assert_eq!(day_tone("2026-09-25", "2026-09-26"), DayTone::Overdue);
        assert_eq!(month_year("2026-09-26"), "September 2026");
        assert_eq!(iso_week("2026-11-05"), 45);
        assert_eq!(iso_week("2026-01-01"), 1);
        assert_eq!(iso_week("2027-01-01"), 53);
        assert_eq!(iso_week("2024-12-30"), 1);
    }
}
