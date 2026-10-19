//! Moment 2.30.1's `format` (MIT) in its `en` locale, and the strict parse
//! `moment(value, format, true)` that `dateFromNote` relies on, for the
//! formats note creation uses: unique filenames (`YYYYMMDDHHmm`), periodic
//! paths (`gggg-[W]ww`, `YYYY/MM/YYYY-MM-DD`), and template dates.
//!
//! A moment here is a local wall-clock time ([`NaiveDateTime`]); `X`, `x`
//! and `Z` read the system zone's offset at that time. The `en` locale's
//! weeks start on Sunday and week 1 holds January 1st (`dow: 0, doy: 6`);
//! `W`, `GGGG` and `E` are ISO weeks.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, TimeZone, Timelike};

const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const WEEKDAYS_MIN: [&str; 7] = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];

/// The `en` locale's week rule.
const DOW: i64 = 0;
const DOY: i64 = 6;

/// `zeroFill(number, width, forceSign)`.
fn zero_fill(number: i64, width: usize, force_sign: bool) -> String {
    let digits = number.unsigned_abs().to_string();
    let sign = if number >= 0 { if force_sign { "+" } else { "" } } else { "-" };
    format!("{sign}{}{digits}", "0".repeat(width.saturating_sub(digits.len())))
}

/// The `en` locale's `ordinal`.
pub fn ordinal(number: i64) -> String {
    let b = number % 10;
    let suffix = if (number % 100) / 10 == 1 {
        "th"
    } else {
        match b {
            1 => "st",
            2 => "nd",
            3 => "rd",
            _ => "th",
        }
    };
    format!("{number}{suffix}")
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_year(year: i64) -> i64 {
    if is_leap(year) { 366 } else { 365 }
}

/// 0 = Sunday.
fn weekday(date: NaiveDate) -> i64 {
    i64::from(date.weekday().num_days_from_sunday())
}

/// `firstWeekOffset(year, dow, doy)`.
fn first_week_offset(year: i64, dow: i64, doy: i64) -> i64 {
    let fwd = 7 + dow - doy;
    let day = NaiveDate::from_yo_opt(year as i32, 1).map(|jan1| jan1 + Duration::days(fwd - 1)).map_or(0, weekday);
    let fwdlw = (7 + day - dow) % 7;
    -fwdlw + fwd - 1
}

fn weeks_in_year(year: i64, dow: i64, doy: i64) -> i64 {
    (days_in_year(year) - first_week_offset(year, dow, doy) + first_week_offset(year + 1, dow, doy)) / 7
}

/// `weekOfYear(mom, dow, doy)`: (week, week year).
fn week_of_year(date: NaiveDate, dow: i64, doy: i64) -> (i64, i64) {
    let year = i64::from(date.year());
    let offset = first_week_offset(year, dow, doy);
    let week = (i64::from(date.ordinal()) - offset - 1).div_euclid(7) + 1;
    if week < 1 {
        (week + weeks_in_year(year - 1, dow, doy), year - 1)
    } else if week > weeks_in_year(year, dow, doy) {
        (week - weeks_in_year(year, dow, doy), year + 1)
    } else {
        (week, year)
    }
}

/// `dayOfYearFromWeeks`: the date of `weekday` in `week` of week year `year`.
fn date_from_weeks(year: i64, week: i64, weekday: i64, dow: i64, doy: i64) -> Option<NaiveDate> {
    let local = (7 + weekday - dow) % 7;
    let day_of_year = 1 + 7 * (week - 1) + local + first_week_offset(year, dow, doy);
    let jan1 = NaiveDate::from_yo_opt(year as i32, 1)?;
    Some(jan1 + Duration::days(day_of_year - 1))
}

/// The system zone's offset east of UTC, in minutes, at a local time.
fn offset_minutes(at: NaiveDateTime) -> i64 {
    chrono::Local
        .from_local_datetime(&at)
        .earliest()
        .map_or(0, |local| i64::from(local.offset().local_minus_utc()) / 60)
}

/// The value of one formatting token, or `None` for text that isn't one
/// (`formatTokenFunctions[token]`).
fn token_value(token: &str, at: NaiveDateTime) -> Option<String> {
    let date = at.date();
    let (year, month, day) = (i64::from(date.year()), i64::from(date.month()), i64::from(date.day()));
    let hour = i64::from(at.hour());
    let (minute, second) = (i64::from(at.minute()), i64::from(at.second()));
    let millis = i64::from(at.nanosecond() / 1_000_000).min(999);
    let wd = weekday(date);
    let h12 = if hour % 12 == 0 { 12 } else { hour % 12 };
    let local_week = || week_of_year(date, DOW, DOY);
    let iso_week = || week_of_year(date, 1, 4);
    let offset = || {
        let minutes = offset_minutes(at);
        let sign = if minutes < 0 { '-' } else { '+' };
        (sign, minutes.abs() / 60, minutes.abs() % 60)
    };
    Some(match token {
        "M" => month.to_string(),
        "Mo" => ordinal(month),
        "MM" => zero_fill(month, 2, false),
        "MMM" => MONTHS[month as usize - 1][..3].to_owned(),
        "MMMM" => MONTHS[month as usize - 1].to_owned(),
        "Q" => ((month + 2) / 3).to_string(),
        "Qo" => ordinal((month + 2) / 3),
        "D" => day.to_string(),
        "Do" => ordinal(day),
        "DD" => zero_fill(day, 2, false),
        "DDD" => date.ordinal().to_string(),
        "DDDo" => ordinal(i64::from(date.ordinal())),
        "DDDD" => zero_fill(i64::from(date.ordinal()), 3, false),
        "d" => wd.to_string(),
        "do" => ordinal(wd),
        "dd" => WEEKDAYS_MIN[wd as usize].to_owned(),
        "ddd" => WEEKDAYS[wd as usize][..3].to_owned(),
        "dddd" => WEEKDAYS[wd as usize].to_owned(),
        "e" => ((wd + 7 - DOW) % 7).to_string(),
        "E" => (if wd == 0 { 7 } else { wd }).to_string(),
        "w" => local_week().0.to_string(),
        "wo" => ordinal(local_week().0),
        "ww" => zero_fill(local_week().0, 2, false),
        "W" => iso_week().0.to_string(),
        "Wo" => ordinal(iso_week().0),
        "WW" => zero_fill(iso_week().0, 2, false),
        "Y" => {
            if year <= 9999 {
                zero_fill(year, 4, false)
            } else {
                format!("+{year}")
            }
        }
        "YY" => zero_fill(year % 100, 2, false),
        "YYYY" => zero_fill(year, 4, false),
        "YYYYY" => zero_fill(year, 5, false),
        "YYYYYY" => zero_fill(year, 6, true),
        // The era year: the year itself in the Anno Domini era.
        "y" => year.to_string(),
        "yo" => ordinal(year),
        "yy" => zero_fill(year, 2, false),
        "yyy" => zero_fill(year, 3, false),
        "yyyy" => zero_fill(year, 4, false),
        "N" | "NN" | "NNN" | "NNNNN" => "AD".to_owned(),
        "NNNN" => "Anno Domini".to_owned(),
        "gg" => zero_fill(local_week().1 % 100, 2, false),
        "gggg" => zero_fill(local_week().1, 4, false),
        "ggggg" => zero_fill(local_week().1, 5, false),
        "GG" => zero_fill(iso_week().1 % 100, 2, false),
        "GGGG" => zero_fill(iso_week().1, 4, false),
        "GGGGG" => zero_fill(iso_week().1, 5, false),
        "a" => (if hour < 12 { "am" } else { "pm" }).to_owned(),
        "A" => (if hour < 12 { "AM" } else { "PM" }).to_owned(),
        "H" => hour.to_string(),
        "HH" => zero_fill(hour, 2, false),
        "h" => h12.to_string(),
        "hh" => zero_fill(h12, 2, false),
        "k" => (if hour == 0 { 24 } else { hour }).to_string(),
        "kk" => zero_fill(if hour == 0 { 24 } else { hour }, 2, false),
        "Hmm" => format!("{hour}{}", zero_fill(minute, 2, false)),
        "Hmmss" => format!("{hour}{}{}", zero_fill(minute, 2, false), zero_fill(second, 2, false)),
        "hmm" => format!("{h12}{}", zero_fill(minute, 2, false)),
        "hmmss" => format!("{h12}{}{}", zero_fill(minute, 2, false), zero_fill(second, 2, false)),
        "m" => minute.to_string(),
        "mm" => zero_fill(minute, 2, false),
        "s" => second.to_string(),
        "ss" => zero_fill(second, 2, false),
        "S" => (millis / 100).to_string(),
        "SS" => zero_fill(millis / 10, 2, false),
        "SSS" => zero_fill(millis, 3, false),
        "SSSS" | "SSSSS" | "SSSSSS" | "SSSSSSS" | "SSSSSSSS" | "SSSSSSSSS" => {
            format!("{}{}", zero_fill(millis, 3, false), "0".repeat(token.len() - 3))
        }
        "X" => {
            let utc = at - Duration::minutes(offset_minutes(at));
            utc.and_utc().timestamp().to_string()
        }
        "x" => {
            let utc = at - Duration::minutes(offset_minutes(at));
            utc.and_utc().timestamp_millis().to_string()
        }
        "Z" => {
            let (sign, h, m) = offset();
            format!("{sign}{}:{}", zero_fill(h, 2, false), zero_fill(m, 2, false))
        }
        "ZZ" => {
            let (sign, h, m) = offset();
            format!("{sign}{}{}", zero_fill(h, 2, false), zero_fill(m, 2, false))
        }
        // `zoneAbbr` is empty for a local moment without moment-timezone.
        "z" | "zz" => String::new(),
        _ => return None,
    })
}

/// How many characters of `s` repeat `c`, up to `max`.
fn run(s: &[char], c: char, max: usize) -> usize {
    s.iter().take(max).take_while(|&&x| x == c).count()
}

/// The length of the token at the start of `s` (after any backslash), as
/// the `formattingTokens` alternation picks it: the first alternative that
/// matches, not the longest. `None` at a line terminator, which `.` skips.
fn token_len(s: &[char]) -> Option<usize> {
    let at = |i: usize| s.get(i).copied();
    let starts = |text: &str| text.chars().enumerate().all(|(i, c)| at(i) == Some(c));
    let first = at(0)?;
    // `[Hh]mm(ss)?`
    if (first == 'H' || first == 'h') && at(1) == Some('m') && at(2) == Some('m') {
        return Some(if at(3) == Some('s') && at(4) == Some('s') { 5 } else { 3 });
    }
    if starts("Mo") {
        return Some(2);
    }
    if first == 'M' {
        return Some(run(s, 'M', 4));
    }
    if starts("Do") {
        return Some(2);
    }
    if starts("DDDo") {
        return Some(4);
    }
    if first == 'D' {
        return Some(run(s, 'D', 4));
    }
    // `ddd?d?`, then `do?`.
    if starts("dd") {
        return Some(run(s, 'd', 4));
    }
    if first == 'd' {
        return Some(if at(1) == Some('o') { 2 } else { 1 });
    }
    // `w[o|w]?` and `W[o|W]?` (the `|` is literal inside the class).
    if first == 'w' {
        return Some(if matches!(at(1), Some('o' | '|' | 'w')) { 2 } else { 1 });
    }
    if first == 'W' {
        return Some(if matches!(at(1), Some('o' | '|' | 'W')) { 2 } else { 1 });
    }
    if first == 'Q' {
        return Some(if at(1) == Some('o') { 2 } else { 1 });
    }
    if first == 'N' {
        return Some(run(s, 'N', 5));
    }
    for exact in ["YYYYYY", "YYYYY", "YYYY", "YY"] {
        if starts(exact) {
            return Some(exact.len());
        }
    }
    if starts("yy") {
        return Some(run(s, 'y', 4));
    }
    if first == 'y' {
        return Some(if at(1) == Some('o') { 2 } else { 1 });
    }
    // `gg(ggg?)?` and `GG(GGG?)?`: 2, 4 or 5.
    for g in ['g', 'G'] {
        if first == g && at(1) == Some(g) {
            let count = run(s, g, 5);
            return Some(match count {
                5 => 5,
                4 => 4,
                _ => 2,
            });
        }
    }
    if matches!(first, 'e' | 'E' | 'a' | 'A' | 'x' | 'X') {
        return Some(1);
    }
    for c in ['h', 'H', 'k', 'm', 's', 'z', 'Z'] {
        if first == c {
            return Some(run(s, c, 2));
        }
    }
    if first == 'S' {
        return Some(run(s, 'S', 9));
    }
    // `.` doesn't match line terminators: `format.match` drops them.
    if matches!(first, '\n' | '\r' | '\u{2028}' | '\u{2029}') {
        return None;
    }
    Some(1)
}

/// `\[[^\[]*\]` at the start of `s` (which is `[`): the index of the last
/// `]` before the next `[`, as the greedy class backtracks to it.
fn bracket_close(s: &[char]) -> Option<usize> {
    let next = s[1..].iter().position(|&c| c == '[').map_or(s.len(), |p| p + 1);
    s[1..next].iter().rposition(|&c| c == ']').map(|p| p + 1)
}

/// One piece of a format: a token, or text shown as it is.
#[derive(Clone, Debug, PartialEq)]
enum Piece {
    Token(String),
    Text(String),
}

/// `format.match(formattingTokens)`, each piece resolved as
/// `makeFormatFunction` resolves it: a known token, or text with its
/// brackets or backslashes removed (`removeFormattingTokens`).
fn pieces(format: &str) -> Vec<Piece> {
    let chars: Vec<char> = format.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        // `\[[^\[]*\]`
        if chars[i] == '['
            && let Some(close) = bracket_close(&chars[i..])
        {
            out.push(Piece::Text(chars[i + 1..i + close].iter().collect()));
            i += close + 1;
            continue;
        }
        let backslash = chars[i] == '\\' && i + 1 < chars.len() && token_len(&chars[i + 1..]).is_some();
        let start = if backslash { i + 1 } else { i };
        let Some(len) = token_len(&chars[start..]) else {
            i += 1;
            continue;
        };
        let token: String = chars[start..start + len].iter().collect();
        if backslash {
            out.push(Piece::Text(token));
        } else if token_value(&token, NaiveDate::default().and_hms_opt(0, 0, 0).unwrap()).is_some() {
            out.push(Piece::Token(token));
        } else {
            out.push(Piece::Text(token.replace('\\', "")));
        }
        i = start + len;
    }
    out
}

/// The `en` locale's long date formats (`expandFormat`): `LT`, `LTS`, `L`
/// to `LLLL` and `l` to `llll`.
fn expand(format: &str) -> String {
    let long = |key: &str| -> Option<&'static str> {
        Some(match key {
            "LTS" => "h:mm:ss A",
            "LT" => "h:mm A",
            "L" => "MM/DD/YYYY",
            "LL" => "MMMM D, YYYY",
            "LLL" => "MMMM D, YYYY h:mm A",
            "LLLL" => "dddd, MMMM D, YYYY h:mm A",
            "l" => "M/D/YYYY",
            "ll" => "MMM D, YYYY",
            "lll" => "MMM D, YYYY h:mm A",
            "llll" => "ddd, MMM D, YYYY h:mm A",
            _ => return None,
        })
    };
    let mut text = format.to_owned();
    for _ in 0..5 {
        if !text.contains(['L', 'l']) {
            break;
        }
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::with_capacity(text.len());
        let mut i = 0;
        let mut changed = false;
        while i < chars.len() {
            if chars[i] == '['
                && let Some(close) = bracket_close(&chars[i..])
            {
                out.extend(&chars[i..=i + close]);
                i += close + 1;
                continue;
            }
            if chars[i] == '\\' && i + 1 < chars.len() && matches!(chars[i + 1], 'L' | 'l') {
                out.push(chars[i]);
                out.push(chars[i + 1]);
                i += 2;
                continue;
            }
            let rest: String = chars[i..chars.len().min(i + 4)].iter().collect();
            let key = ["LTS", "LT", "LLLL", "LLL", "LL", "L", "llll", "lll", "ll", "l"].into_iter().find(|key| rest.starts_with(key));
            match key.and_then(|key| long(key).map(|value| (key, value))) {
                Some((key, value)) => {
                    out.push_str(value);
                    i += key.len();
                    changed = true;
                }
                None => {
                    out.push(chars[i]);
                    i += 1;
                }
            }
        }
        text = out;
        if !changed {
            break;
        }
    }
    text
}

/// `moment(at).format(format)` in the `en` locale.
pub fn format(at: NaiveDateTime, format: &str) -> String {
    pieces(&expand(format))
        .into_iter()
        .map(|piece| match piece {
            Piece::Token(token) => token_value(&token, at).unwrap_or_default(),
            Piece::Text(text) => text,
        })
        .collect()
}

/// `moment(date).format(format)` for a day (its local midnight).
pub fn format_date(date: NaiveDate, format_text: &str) -> String {
    format(date.and_hms_opt(0, 0, 0).unwrap(), format_text)
}

/// `moment(value, format, true)`'s date, for the formats periodic notes
/// use; `None` where strict parsing fails. Callers check that the date
/// formats back to `value`, as `dateFromNote` does, which also rejects a
/// weekday name that doesn't match its date.
pub fn parse_strict(value: &str, format: &str) -> Option<NaiveDate> {
    let mut rest = value;
    let (mut year, mut month, mut day, mut day_of_year) = (None::<i64>, None::<i64>, None::<i64>, None::<i64>);
    let (mut week_year, mut week, mut iso_year, mut iso_week, mut quarter) = (None::<i64>, None::<i64>, None::<i64>, None::<i64>, None::<i64>);
    // Exactly `width` digits, or between `min` and `max`.
    fn digits(rest: &mut &str, min: usize, max: usize) -> Option<i64> {
        let count = rest.chars().take(max).take_while(char::is_ascii_digit).count();
        if count < min {
            return None;
        }
        let value = rest[..count].parse().ok()?;
        *rest = &rest[count..];
        Some(value)
    }
    fn word(rest: &mut &str, names: &[&str]) -> Option<i64> {
        // The longest name that matches, as the locale's regexes do.
        let (index, name) = names.iter().enumerate().filter(|(_, name)| rest.starts_with(**name)).max_by_key(|(_, name)| name.len())?;
        *rest = &rest[name.len()..];
        Some(index as i64)
    }
    fn ordinal_suffix(rest: &mut &str) -> Option<()> {
        let suffix = ["st", "nd", "rd", "th"].into_iter().find(|s| rest.starts_with(s))?;
        *rest = &rest[suffix.len()..];
        Some(())
    }
    let months_short: Vec<&str> = MONTHS.iter().map(|m| &m[..3]).collect();
    let weekdays_short: Vec<&str> = WEEKDAYS.iter().map(|d| &d[..3]).collect();
    for piece in pieces(&expand(format)) {
        match piece {
            Piece::Text(text) => rest = rest.strip_prefix(text.as_str())?,
            Piece::Token(token) => match token.as_str() {
                "YYYY" => year = Some(digits(&mut rest, 4, 4)?),
                "YY" => year = Some(digits(&mut rest, 2, 2).map(|y| y + if y > 68 { 1900 } else { 2000 })?),
                "Y" | "YYYYY" | "YYYYYY" => year = Some(digits(&mut rest, 1, 6)?),
                "gggg" => week_year = Some(digits(&mut rest, 4, 4)?),
                "gg" => week_year = Some(digits(&mut rest, 2, 2).map(|y| y + if y > 68 { 1900 } else { 2000 })?),
                "GGGG" => iso_year = Some(digits(&mut rest, 4, 4)?),
                "GG" => iso_year = Some(digits(&mut rest, 2, 2).map(|y| y + if y > 68 { 1900 } else { 2000 })?),
                "ww" => week = Some(digits(&mut rest, 2, 2)?),
                "w" => week = Some(digits(&mut rest, 1, 2)?),
                "wo" => {
                    week = Some(digits(&mut rest, 1, 2)?);
                    ordinal_suffix(&mut rest)?;
                }
                "WW" => iso_week = Some(digits(&mut rest, 2, 2)?),
                "W" => iso_week = Some(digits(&mut rest, 1, 2)?),
                "Q" => quarter = Some(digits(&mut rest, 1, 1)?),
                "MM" => month = Some(digits(&mut rest, 2, 2)?),
                "M" => month = Some(digits(&mut rest, 1, 2)?),
                "Mo" => {
                    month = Some(digits(&mut rest, 1, 2)?);
                    ordinal_suffix(&mut rest)?;
                }
                "MMM" => month = Some(word(&mut rest, &months_short)? + 1),
                "MMMM" => month = Some(word(&mut rest, &MONTHS)? + 1),
                "DD" => day = Some(digits(&mut rest, 2, 2)?),
                "D" => day = Some(digits(&mut rest, 1, 2)?),
                "Do" => {
                    day = Some(digits(&mut rest, 1, 2)?);
                    ordinal_suffix(&mut rest)?;
                }
                "DDDD" => day_of_year = Some(digits(&mut rest, 3, 3)?),
                "DDD" => day_of_year = Some(digits(&mut rest, 1, 3)?),
                "dddd" => {
                    word(&mut rest, &WEEKDAYS)?;
                }
                "ddd" => {
                    word(&mut rest, &weekdays_short)?;
                }
                "dd" => {
                    word(&mut rest, &WEEKDAYS_MIN)?;
                }
                "d" | "e" | "E" => {
                    digits(&mut rest, 1, 1)?;
                }
                _ => return None,
            },
        }
    }
    if !rest.is_empty() {
        return None;
    }
    if let (Some(year), Some(week)) = (week_year, week) {
        return date_from_weeks(year, week, DOW, DOW, DOY);
    }
    if let (Some(year), Some(week)) = (iso_year, iso_week) {
        return date_from_weeks(year, week, 1, 1, 4);
    }
    let year = year?;
    if let Some(ordinal) = day_of_year {
        return NaiveDate::from_yo_opt(year as i32, ordinal as u32);
    }
    let month = month.or(quarter.map(|q| (q - 1) * 3 + 1)).unwrap_or(1);
    NaiveDate::from_ymd_opt(year as i32, month as u32, day.unwrap_or(1) as u32)
}

/// Period starts (`startOf`): day, the locale's week (Sunday), month,
/// quarter and year.
pub fn start_of_week(date: NaiveDate) -> NaiveDate {
    date - Duration::days((weekday(date) - DOW).rem_euclid(7))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, mo, d).unwrap().and_hms_opt(h, mi, 7).unwrap()
    }

    #[test]
    fn formats_the_tokens_creation_uses() {
        let now = at(2026, 9, 23, 14, 35);
        assert_eq!(format(now, "YYYYMMDDHHmm"), "202609231435");
        assert_eq!(format(now, "YYYY-MM-DD"), "2026-09-23");
        assert_eq!(format(now, "dddd, MMMM D"), "Wednesday, September 23");
        assert_eq!(format(now, "HH:mm"), "14:35");
        assert_eq!(format(now, "YYYY/MM/DD"), "2026/09/23");
        assert_eq!(format(now, "gggg-[W]ww"), "2026-W39");
        assert_eq!(format(now, "YYYY-[Q]Q"), "2026-Q3");
        assert_eq!(format(now, "YYYY-MM-DD HH.mm.ss"), "2026-09-23 14.35.07");
        assert_eq!(format(now, "Do MMM YY, ddd dd d E"), "23rd Sep 26, Wed We 3 3");
        assert_eq!(format(now, "h:mm a A k"), "2:35 pm PM 14");
        assert_eq!(format(now, "DDD DDDD [Week] w W"), "266 266 Week 39 39");
        // Escapes: brackets and backslashes.
        assert_eq!(format(now, "[YYYY] \\Y"), "YYYY Y");
        // Long formats.
        assert_eq!(format(now, "L"), "09/23/2026");
        assert_eq!(format(now, "LL"), "September 23, 2026");
        assert_eq!(format(now, "llll"), "Wed, Sep 23, 2026 2:35 PM");
        // Not tokens: kept.
        assert_eq!(format(now, "[Notes] - YYYY"), "Notes - 2026");
        // Letters are tokens even inside words, as in Moment.
        assert_eq!(format(now, "Notes"), "ADot37");
        assert_eq!(ordinal(11), "11th");
        assert_eq!(ordinal(22), "22nd");
        assert_eq!(ordinal(101), "101st");
    }

    #[test]
    fn locale_and_iso_weeks() {
        // January 1st 2027 is a Friday: locale week 1 of 2027, ISO week 53 of 2026.
        let jan1 = at(2027, 1, 1, 0, 0);
        assert_eq!(format(jan1, "gggg-[W]ww"), "2027-W01");
        assert_eq!(format(jan1, "GGGG-[W]WW"), "2026-W53");
        // Sunday December 27th 2026 starts locale week 1 of 2027.
        assert_eq!(format(at(2026, 12, 27, 0, 0), "gggg-[W]ww"), "2027-W01");
        assert_eq!(format(at(2026, 12, 26, 0, 0), "gggg-[W]ww"), "2026-W52");
    }

    #[test]
    fn parses_strictly() {
        let date = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        assert_eq!(parse_strict("2026-02-14", "YYYY-MM-DD"), Some(date(2026, 2, 14)));
        assert_eq!(parse_strict("2026/02/2026-02-14", "YYYY/MM/YYYY-MM-DD"), Some(date(2026, 2, 14)));
        assert_eq!(parse_strict("2026-2-14", "YYYY-MM-DD"), None);
        assert_eq!(parse_strict("2026-02-14x", "YYYY-MM-DD"), None);
        assert_eq!(parse_strict("2026-W39", "gggg-[W]ww"), Some(date(2026, 9, 20)));
        assert_eq!(parse_strict("2026-Q3", "YYYY-[Q]Q"), Some(date(2026, 7, 1)));
        assert_eq!(parse_strict("2026", "YYYY"), Some(date(2026, 1, 1)));
        assert_eq!(parse_strict("Saturday, 26 September 2026", "dddd, D MMMM YYYY"), Some(date(2026, 9, 26)));
        assert_eq!(parse_strict("2026-02-30", "YYYY-MM-DD"), None);
    }
}
