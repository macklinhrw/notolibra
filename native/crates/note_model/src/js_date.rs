//! JavaScript's `Date` in local time, for the ports of chrono-node and the
//! Tasks applet's date code. An instant is milliseconds since the epoch; the
//! local getters and setters go through a [`Zone`], as `Date`'s do through
//! the system time zone. Setters rebuild the instant from local fields with
//! ECMAScript's `MakeDay`/`MakeTime` overflow rules, so `setDate(32)` rolls
//! into the next month and `setHours(h + 1)` adds a wall-clock hour.

/// The time zone local getters read (the system zone in the app).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    /// The system time zone, through `chrono::Local`.
    Local,
    /// A fixed offset east of UTC, in minutes.
    Fixed(i32),
    /// United States rules for a zone with this standard offset: daylight
    /// time (+60) from the second Sunday of March at 2:00 to the first Sunday
    /// of November at 2:00. Used by tests to match Node under
    /// `TZ=America/Los_Angeles` (`UsRules(-480)`).
    UsRules(i32),
}

const DAY_MS: i64 = 86_400_000;

/// Days since 1970-01-01 of a proleptic Gregorian date (month 1–12).
pub fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The date (year, month 1–12, day) of a day number.
pub fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { yoe + era * 400 + 1 } else { yoe + era * 400 }, month, day)
}

/// `MakeDay(year, month, date)` then `MakeTime` and `MakeDate`: local
/// milliseconds for fields that may overflow (month 0–11).
pub fn make_local(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64, ms: i64) -> i64 {
    let y = year + month.div_euclid(12);
    let m = month.rem_euclid(12);
    let days = days_from_civil(y, m + 1, 1) + day - 1;
    days * DAY_MS + hour * 3_600_000 + minute * 60_000 + second * 1000 + ms
}

/// The second Sunday of March and first Sunday of November at 2:00, local.
fn us_transitions(year: i64) -> (i64, i64) {
    let sunday_on_or_after = |month: i64, day: i64| {
        let days = days_from_civil(year, month, day);
        let weekday = (days + 4).rem_euclid(7);
        days + (7 - weekday) % 7
    };
    (sunday_on_or_after(3, 8) * DAY_MS + 2 * 3_600_000, sunday_on_or_after(11, 1) * DAY_MS + 2 * 3_600_000)
}

impl Zone {
    /// Minutes east of UTC at an instant (`-getTimezoneOffset()`).
    pub fn offset_at(self, utc: i64) -> i32 {
        match self {
            Zone::Fixed(offset) => offset,
            Zone::UsRules(standard) => {
                let local_standard = utc + standard as i64 * 60_000;
                let (year, _, _) = civil_from_days(local_standard.div_euclid(DAY_MS));
                let (start, end) = us_transitions(year);
                // Start is in standard time; end is in daylight time (an hour later in standard).
                if local_standard >= start && local_standard < end - 3_600_000 { standard + 60 } else { standard }
            }
            Zone::Local => {
                use chrono::{Local, Offset, TimeZone};
                let Some(at) = chrono::DateTime::from_timestamp_millis(utc) else { return 0 };
                Local.offset_from_utc_datetime(&at.naive_utc()).fix().local_minus_utc() / 60
            }
        }
    }

    /// The instant of a local time. A repeated hour takes its first instant,
    /// and a skipped one is read with the offset before the change, as
    /// ECMAScript's `UTC(t)` does.
    pub fn to_utc(self, local: i64) -> i64 {
        let before = self.offset_at(local - DAY_MS);
        let after = self.offset_at(local + DAY_MS);
        let mut candidates = [before, after];
        candidates.sort_by(|a, b| b.cmp(a));
        for offset in candidates {
            let utc = local - offset as i64 * 60_000;
            if self.offset_at(utc) == offset {
                return utc;
            }
        }
        local - before as i64 * 60_000
    }
}

/// A JavaScript `Date`: an instant read in a [`Zone`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JsDate {
    pub time: i64,
    pub zone: Zone,
}

/// Local fields of a date: year, month 0–11, day, hours, minutes, seconds, ms.
#[derive(Clone, Copy)]
struct Fields {
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
    ms: i64,
}

impl JsDate {
    pub fn new(time: i64, zone: Zone) -> JsDate {
        JsDate { time, zone }
    }

    /// `new Date(year, month, day, hours, minutes, seconds, ms)`, without the
    /// two-digit-year mapping (callers follow it with `setFullYear`).
    pub fn local(zone: Zone, year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64, ms: i64) -> JsDate {
        JsDate { time: zone.to_utc(make_local(year, month, day, hour, minute, second, ms)), zone }
    }

    /// `Date.UTC(…)`.
    pub fn utc(zone: Zone, year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64, ms: i64) -> JsDate {
        JsDate { time: make_local(year, month, day, hour, minute, second, ms), zone }
    }

    fn fields_of(ms_local: i64) -> Fields {
        let days = ms_local.div_euclid(DAY_MS);
        let within = ms_local.rem_euclid(DAY_MS);
        let (year, month, day) = civil_from_days(days);
        Fields {
            year,
            month: month - 1,
            day,
            hour: within / 3_600_000,
            minute: within / 60_000 % 60,
            second: within / 1000 % 60,
            ms: within % 1000,
        }
    }

    fn fields(&self) -> Fields {
        Self::fields_of(self.time + self.zone.offset_at(self.time) as i64 * 60_000)
    }

    fn set(&mut self, f: Fields) {
        *self = JsDate::local(self.zone, f.year, f.month, f.day, f.hour, f.minute, f.second, f.ms);
    }

    pub fn full_year(&self) -> i64 {
        self.fields().year
    }
    /// 0–11.
    pub fn month(&self) -> i64 {
        self.fields().month
    }
    pub fn date(&self) -> i64 {
        self.fields().day
    }
    /// 0 = Sunday.
    pub fn day(&self) -> i64 {
        ((self.time + self.zone.offset_at(self.time) as i64 * 60_000).div_euclid(DAY_MS) + 4).rem_euclid(7)
    }
    pub fn hours(&self) -> i64 {
        self.fields().hour
    }
    pub fn minutes(&self) -> i64 {
        self.fields().minute
    }
    pub fn seconds(&self) -> i64 {
        self.fields().second
    }
    pub fn milliseconds(&self) -> i64 {
        self.fields().ms
    }
    /// `-getTimezoneOffset()`.
    pub fn offset(&self) -> i32 {
        self.zone.offset_at(self.time)
    }

    pub fn utc_full_year(&self) -> i64 {
        Self::fields_of(self.time).year
    }
    pub fn utc_month(&self) -> i64 {
        Self::fields_of(self.time).month
    }
    pub fn utc_date(&self) -> i64 {
        Self::fields_of(self.time).day
    }
    pub fn utc_hours(&self) -> i64 {
        Self::fields_of(self.time).hour
    }
    pub fn utc_minutes(&self) -> i64 {
        Self::fields_of(self.time).minute
    }

    pub fn set_full_year(&mut self, year: i64) {
        let mut f = self.fields();
        f.year = year;
        self.set(f)
    }
    /// `setFullYear(year, month, day)`.
    pub fn set_full_date(&mut self, year: i64, month: i64, day: i64) {
        let mut f = self.fields();
        f.year = year;
        f.month = month;
        f.day = day;
        self.set(f)
    }
    pub fn set_month(&mut self, month: i64) {
        let mut f = self.fields();
        f.month = month;
        self.set(f)
    }
    pub fn set_date(&mut self, day: i64) {
        let mut f = self.fields();
        f.day = day;
        self.set(f)
    }
    pub fn set_hours(&mut self, hour: i64) {
        let mut f = self.fields();
        f.hour = hour;
        self.set(f)
    }
    pub fn set_minutes(&mut self, minute: i64) {
        let mut f = self.fields();
        f.minute = minute;
        self.set(f)
    }
    pub fn set_seconds(&mut self, second: i64) {
        let mut f = self.fields();
        f.second = second;
        self.set(f)
    }
    pub fn set_milliseconds(&mut self, ms: i64) {
        let mut f = self.fields();
        f.ms = ms;
        self.set(f)
    }
    /// `setMinutes(m, s, ms)`.
    pub fn set_minutes_full(&mut self, minute: i64, second: i64, ms: i64) {
        let mut f = self.fields();
        f.minute = minute;
        f.second = second;
        f.ms = ms;
        self.set(f)
    }
    pub fn set_utc_full_year(&mut self, year: i64) {
        let f = Self::fields_of(self.time);
        self.time = make_local(year, f.month, f.day, f.hour, f.minute, f.second, f.ms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_round_trip() {
        for days in [-800_000, -1, 0, 1, 20_000, 20_724, 2_000_000] {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), days);
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
    }

    #[test]
    fn setters_overflow_like_javascript() {
        let zone = Zone::Fixed(0);
        let mut date = JsDate::local(zone, 2026, 0, 31, 12, 0, 0, 0);
        date.set_month(1);
        assert_eq!((date.month(), date.date()), (2, 3));
        date.set_date(0);
        assert_eq!((date.month(), date.date()), (1, 28));
        assert_eq!(JsDate::local(zone, 2026, 8, 27, 0, 0, 0, 0).day(), 0);
    }

    #[test]
    fn us_rules_follow_daylight_time() {
        let zone = Zone::UsRules(-480);
        assert_eq!(JsDate::local(zone, 2026, 8, 27, 12, 0, 0, 0).offset(), -420);
        assert_eq!(JsDate::local(zone, 2026, 11, 1, 12, 0, 0, 0).offset(), -480);
        // 2026-11-01 01:30 happens twice; the first is daylight time.
        assert_eq!(JsDate::local(zone, 2026, 10, 1, 1, 30, 0, 0).offset(), -420);
        // 2026-03-08 02:30 is skipped; it reads as 03:30 daylight time.
        assert_eq!(JsDate::local(zone, 2026, 2, 8, 2, 30, 0, 0).hours(), 3);
    }
}
