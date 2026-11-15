//! Calendar days and their labels: `localDay`, `dateKey` and `parseDay`
//! (`src/calendar/dates.ts`), and `dayLabel`, `timeLabel` and `addDays`
//! (`src/tasks/format.ts`). The TypeScript holds days as local-noon `Date`s;
//! here a day is its number since 1970-01-01, which does the same arithmetic.
//!
//! Labels are written as `Intl.DateTimeFormat` writes them for `en-US`, the
//! Electron app's locale on Macklin's machine.

use crate::js_date::{self, JsDate};

/// Days since 1970-01-01.
pub type Day = i64;

/// `localDay(year, month, day)` with month 0–11, overflow rolling over.
pub fn local_day(year: i64, month: i64, day: i64) -> Day {
    js_date::make_local(year, month, day, 0, 0, 0, 0).div_euclid(86_400_000)
}

/// (year, month 1–12, day).
pub fn parts(day: Day) -> (i64, i64, i64) {
    js_date::civil_from_days(day)
}

/// 0 = Sunday.
pub fn weekday(day: Day) -> i64 {
    (day + 4).rem_euclid(7)
}

/// The local day of a date.
pub fn day_of(date: JsDate) -> Day {
    local_day(date.full_year(), date.month(), date.date())
}

/// `dateKey`: YYYY-MM-DD.
pub fn date_key(day: Day) -> String {
    let (year, month, date) = parts(day);
    format!("{year:04}-{month:02}-{date:02}")
}

/// `dateKey(date)` for a `Date`.
pub fn date_key_of(date: JsDate) -> String {
    date_key(day_of(date))
}

/// `parseDay`: a valid YYYY-MM-DD.
pub fn parse_day(value: &str) -> Option<Day> {
    let bytes = value.as_bytes();
    if bytes.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !bytes.iter().enumerate().all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
    {
        return None;
    }
    let year: i64 = value[..4].parse().ok()?;
    let month: i64 = value[5..7].parse().ok()?;
    let date: i64 = value[8..].parse().ok()?;
    let day = local_day(year, month - 1, date);
    (date_key(day) == value).then_some(day)
}

/// `addDays`.
pub fn add_days(day: &str, days: i64) -> Option<String> {
    Some(date_key(parse_day(day)? + days))
}

/// `daysBetween`.
pub fn days_between(from: &str, to: &str) -> Option<i64> {
    Some(parse_day(to)? - parse_day(from)?)
}

pub const WEEKDAY_NAMES: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
pub const MONTH_NAMES: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// `{ month: 'short', day: 'numeric' }`: "Sep 27".
pub fn short_date(day: Day) -> String {
    let (_, month, date) = parts(day);
    format!("{} {date}", &MONTH_NAMES[month as usize - 1][..3])
}

/// `dayLabel`: Today, Tomorrow, Yesterday, a weekday this week, then dates.
pub fn day_label(day: &str, today: &str) -> String {
    let (Some(date), Some(now)) = (parse_day(day), parse_day(today)) else { return day.to_string() };
    match date - now {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        offset if offset > 1 && offset < 7 => WEEKDAY_NAMES[weekday(date) as usize].into(),
        _ if parts(date).0 == parts(now).0 => short_date(date),
        _ => format!("{}, {}", short_date(date), parts(date).0),
    }
}

/// `{ hour: 'numeric', minute: '2-digit' }`, with seconds when given: "9:05 PM".
pub fn clock(hours: i64, minutes: i64, seconds: Option<i64>) -> String {
    let hour = if hours % 12 == 0 { 12 } else { hours % 12 };
    let meridiem = if hours < 12 { "AM" } else { "PM" };
    match seconds {
        Some(seconds) => format!("{hour}:{minutes:02}:{seconds:02} {meridiem}"),
        None => format!("{hour}:{minutes:02} {meridiem}"),
    }
}

/// `timeLabel("HH:MM")`.
pub fn time_label(time: &str) -> String {
    let mut parts = time.split(':').map(|part| part.parse::<i64>().unwrap_or(0));
    let hours = parts.next().unwrap_or(0);
    let minutes = parts.next().unwrap_or(0);
    // `new Date(2000, 0, 1, hours, minutes)` rolls minutes over.
    let total = (hours * 60 + minutes).rem_euclid(24 * 60);
    clock(total / 60, total % 60, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_labels() {
        assert_eq!(parse_day("2026-02-29"), None);
        assert_eq!(parse_day("2026-09-27").map(date_key).as_deref(), Some("2026-09-27"));
        assert_eq!(weekday(parse_day("2026-09-27").unwrap()), 0);
        assert_eq!(day_label("2026-09-28", "2026-09-27"), "Tomorrow");
        assert_eq!(day_label("2026-09-30", "2026-09-27"), "Wednesday");
        assert_eq!(day_label("2026-10-04", "2026-09-27"), "Oct 4");
        assert_eq!(day_label("2027-01-03", "2026-09-27"), "Jan 3, 2027");
        assert_eq!(time_label("21:05"), "9:05 PM");
        assert_eq!(time_label("00:00"), "12:00 AM");
        assert_eq!(add_days("2026-12-31", 1).as_deref(), Some("2027-01-01"));
    }
}
