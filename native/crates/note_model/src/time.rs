//! The `Date` conversions the TypeScript makes inline: ISO timestamps
//! (`toISOString`), local days and clock times of an instant, and the
//! instant of a local date and time (`new Date(y, m, d, h, mm, s)`).
//! Instants are milliseconds since the epoch, read in a [`Zone`]: the
//! system's in the app, a fixed or US-rules one in tests.
//!
//! Moved here from `organize` (which re-exports it as `organize::time`) so
//! `app_core`'s clock needn't depend on the Organize applets' model.

use crate::calendar;
use crate::js_date::{JsDate, Zone, civil_from_days, days_from_civil};

/// `new Date(ms).toISOString()`: `2026-10-05T07:45:00.000Z`.
pub fn iso(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let within = ms.rem_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        within / 3_600_000,
        within / 60_000 % 60,
        within / 1000 % 60,
        within % 1000
    )
}

/// `new Date(text).getTime()` for the ISO forms the apps write
/// (`YYYY-MM-DDTHH:MM[:SS[.mmm]](Z|±HH:MM)`); `None` when it isn't one.
pub fn parse_iso(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 16 || bytes[4] != b'-' || bytes[7] != b'-' || (bytes[10] != b'T' && bytes[10] != b' ') || bytes[13] != b':' {
        return None;
    }
    let num = |range: std::ops::Range<usize>| -> Option<i64> {
        let part = text.get(range)?;
        part.bytes().all(|b| b.is_ascii_digit()).then(|| part.parse().ok()).flatten()
    };
    let (year, month, day, hour, minute) = (num(0..4)?, num(5..7)?, num(8..10)?, num(11..13)?, num(14..16)?);
    let mut at = 16;
    let mut second = 0;
    let mut ms = 0;
    if bytes.get(at) == Some(&b':') {
        second = num(at + 1..at + 3)?;
        at += 3;
        if bytes.get(at) == Some(&b'.') {
            let start = at + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            let digits = &text[start..end];
            if digits.is_empty() {
                return None;
            }
            let padded = format!("{:0<3}", &digits[..digits.len().min(3)]);
            ms = padded.parse().ok()?;
            at = end;
        }
    }
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 24 || minute > 59 || second > 59 {
        return None;
    }
    let local = days_from_civil(year, month, day) * 86_400_000 + hour * 3_600_000 + minute * 60_000 + second * 1000 + ms;
    match &text[at..] {
        "Z" | "z" => Some(local),
        rest if rest.len() == 6 && (rest.starts_with('+') || rest.starts_with('-')) && rest.as_bytes()[3] == b':' => {
            let sign = if rest.starts_with('-') { -1 } else { 1 };
            let hours: i64 = rest[1..3].parse().ok()?;
            let minutes: i64 = rest[4..6].parse().ok()?;
            Some(local - sign * (hours * 60 + minutes) * 60_000)
        }
        // Without an offset, a date-time is local time; the apps never write one.
        "" => None,
        _ => None,
    }
}

/// The local `YYYY-MM-DD` of an instant (`dateKey(new Date(ms))`).
pub fn local_day(ms: i64, zone: Zone) -> String {
    calendar::date_key_of(JsDate::new(ms, zone))
}

/// The local `HH:MM` of an instant.
pub fn local_hm(ms: i64, zone: Zone) -> String {
    let date = JsDate::new(ms, zone);
    format!("{:02}:{:02}", date.hours(), date.minutes())
}

/// Minutes past local midnight of an instant.
pub fn local_minutes(ms: i64, zone: Zone) -> i64 {
    let date = JsDate::new(ms, zone);
    date.hours() * 60 + date.minutes()
}

/// `localTime(date, time)` (`src/notifications/model.ts`): the instant of a
/// local `YYYY-MM-DD` and `HH:MM[:SS]`; `None` when either is malformed.
pub fn local_time(date: &str, time: &str, zone: Zone) -> Option<i64> {
    let day = calendar::parse_day(date)?;
    let (year, month, dom) = calendar::parts(day);
    let mut parts = time.split(':').map(|part| part.parse::<i64>());
    let hours = parts.next()?.ok()?;
    let minutes = parts.next()?.ok()?;
    let seconds = match parts.next() {
        Some(value) => value.ok()?,
        None => 0,
    };
    Some(JsDate::local(zone, year, month - 1, dom, hours, minutes, seconds, 0).time)
}

/// `{ weekday: 'long', month: 'long', day: 'numeric', year: 'numeric' }` in
/// `en-US`: "Sunday, September 27, 2026".
pub fn long_date(day: &str) -> String {
    let Some(parsed) = calendar::parse_day(day) else { return day.to_owned() };
    let (year, month, date) = calendar::parts(parsed);
    format!("{}, {} {date}, {year}", calendar::WEEKDAY_NAMES[calendar::weekday(parsed) as usize], calendar::MONTH_NAMES[month as usize - 1])
}

/// The current instant, in milliseconds since the epoch.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_round_trips() {
        let ms = 1_791_186_300_000; // 2026-10-05T07:45:00.000Z
        assert_eq!(iso(ms), "2026-10-05T07:45:00.000Z");
        assert_eq!(parse_iso("2026-10-05T07:45:00.000Z"), Some(ms));
        assert_eq!(parse_iso("2026-10-05T09:45:00+02:00"), Some(ms));
        assert_eq!(parse_iso("2026-10-05T07:45Z"), Some(ms));
        assert_eq!(parse_iso("nope"), None);
        assert_eq!(iso(-1), "1969-12-31T23:59:59.999Z");
    }

    #[test]
    fn local_conversions() {
        let zone = Zone::UsRules(-480);
        let at = local_time("2026-10-05", "07:30", zone).unwrap();
        assert_eq!(local_day(at, zone), "2026-10-05");
        assert_eq!(local_hm(at, zone), "07:30");
        assert_eq!(iso(at), "2026-10-05T14:30:00.000Z");
        assert_eq!(local_time("2026-10-05", "07:30:20", zone), Some(at + 20_000));
        assert_eq!(long_date("2026-09-27"), "Sunday, September 27, 2026");
    }
}
