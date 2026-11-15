//! Countdown timers and the stopwatch of the Timer applet
//! (`src/timer/model.ts`, `stopwatch.ts`). Timers count down to a wall-clock
//! end, so they keep time with the window hidden or the app asleep; the
//! stopwatch counts from wall-clock starts. Both are kept per vault.

use serde_json::{Map, Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerStatus {
    Running,
    Paused,
    Done,
}

impl TimerStatus {
    fn id(self) -> &'static str {
        match self {
            TimerStatus::Running => "running",
            TimerStatus::Paused => "paused",
            TimerStatus::Done => "done",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timer {
    pub id: String,
    /// From the words typed beside the length ("5m tea").
    pub label: Option<String>,
    /// Its length in ms, minutes added included.
    pub length: i64,
    /// The length it was set to, which names a timer without a label.
    pub initial: Option<i64>,
    pub status: TimerStatus,
    pub ends_at: Option<i64>,
    pub remaining: Option<i64>,
    /// When it went off; the alert rings until dismissed.
    pub finished_at: Option<i64>,
    pub dismissed: bool,
    pub created_at: i64,
}

/// Longest timer: a day.
pub const MAX_LENGTH: i64 = 24 * 3_600_000;
/// How long an alert keeps ringing without being dismissed.
pub const RING_FOR: i64 = 60_000;
/// The chime repeats this often while a timer rings.
pub const CHIME_EVERY: i64 = 4000;
/// Timers that went off this long ago are marked done without an alert.
pub const ANNOUNCE_WINDOW: i64 = 10 * 60_000;
pub const PRESETS: [u32; 7] = [1, 3, 5, 10, 15, 30, 60];

fn unit(word: &str) -> Option<i64> {
    Some(match word.to_lowercase().as_str() {
        "h" | "hr" | "hrs" | "hour" | "hours" => 3_600_000,
        "m" | "min" | "mins" | "minute" | "minutes" => 60_000,
        "s" | "sec" | "secs" | "second" | "seconds" => 1000,
        _ => return None,
    })
}

/// `parseTimer`: a bare number is minutes; `1:30` is minutes and seconds,
/// `1:02:03` adds hours; units combine (`1h 20m`, `2m30s`). Words beside
/// the length name the timer.
pub fn parse_timer(input: &str) -> Option<(i64, Option<String>)> {
    static CLOCK: std::sync::OnceLock<fancy_regex::Regex> = std::sync::OnceLock::new();
    static UNITS: std::sync::OnceLock<fancy_regex::Regex> = std::sync::OnceLock::new();
    static BARE: std::sync::OnceLock<fancy_regex::Regex> = std::sync::OnceLock::new();
    let clock = CLOCK.get_or_init(|| fancy_regex::Regex::new(r"(?:^|\s)([0-9]{1,2}):([0-5][0-9])(?::([0-5][0-9]))?(?=\s|$)").unwrap());
    let units = UNITS.get_or_init(|| {
        fancy_regex::Regex::new(r"(?i)([0-9]+(?:\.[0-9]+)?)\s*(hours?|hrs?|h|minutes?|mins?|m|seconds?|secs?|s)(?![a-z])").unwrap()
    });
    let bare = BARE.get_or_init(|| fancy_regex::Regex::new(r"(?:^|\s)([0-9]+(?:\.[0-9]+)?)(?=\s|$)").unwrap());
    let mut rest = input.trim().to_owned();
    let mut length = 0f64;
    let mut found = false;
    if let Ok(Some(c)) = clock.captures(rest.as_str()) {
        let a: f64 = c[1].parse().unwrap_or(0.);
        let b: f64 = c[2].parse().unwrap_or(0.);
        length = match c.get(3) {
            None => a * 60_000. + b * 1000.,
            Some(s) => a * 3_600_000. + b * 60_000. + s.as_str().parse::<f64>().unwrap_or(0.) * 1000.,
        };
        found = true;
        let whole = c.get(0).unwrap();
        rest = format!("{}{}", &rest[..whole.start()], &rest[whole.end()..]).trim().to_owned();
    } else {
        for c in units.captures_iter(rest.as_str()).flatten() {
            length += c[1].parse::<f64>().unwrap_or(0.) * unit(&c[2]).unwrap_or(0) as f64;
            found = true;
        }
        rest = units.replace_all(rest.as_str(), " ").into_owned();
        if !found && let Ok(Some(c)) = bare.captures(rest.as_str()) {
            length = c[1].parse::<f64>().unwrap_or(0.) * 60_000.;
            found = true;
            let whole = c.get(0).unwrap();
            rest = format!("{}{}", &rest[..whole.start()], &rest[whole.end()..]);
        }
        rest = rest.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    let length = (length / 1000.).round() as i64 * 1000;
    if !found || length <= 0 || length > MAX_LENGTH {
        return None;
    }
    let lower = rest.to_lowercase();
    let label = if lower.starts_with("for ") {
        &rest[4..]
    } else if lower.starts_with("of ") {
        &rest[3..]
    } else {
        rest.as_str()
    };
    let label: String = label.trim_start().chars().take(80).collect();
    Some((length, (!label.is_empty()).then_some(label)))
}

/// `timerName`: its label, or the length it was set to ("5 min timer").
pub fn timer_name(timer: &Timer) -> String {
    timer.label.clone().unwrap_or_else(|| format!("{} timer", length_label(timer.initial.unwrap_or(timer.length))))
}

pub fn remaining_of(timer: &Timer, now: i64) -> i64 {
    match timer.status {
        TimerStatus::Running => (timer.ends_at.unwrap_or(now) - now).max(0),
        TimerStatus::Paused => timer.remaining.unwrap_or(timer.length),
        TimerStatus::Done => 0,
    }
}

pub fn progress_of(timer: &Timer, now: i64) -> f64 {
    if timer.length == 0 { 1. } else { 1. - remaining_of(timer, now) as f64 / timer.length as f64 }
}

/// `clock`: `4:59`, `1:04:05`; rounds up.
pub fn clock(ms: i64) -> String {
    crate::pomodoro::clock(ms)
}

/// `lengthLabel`: `5 min`, `1 h 20 min`, `90 s`.
pub fn length_label(ms: i64) -> String {
    let total = (ms as f64 / 1000.).round() as i64;
    let (hours, minutes, seconds) = (total / 3600, total % 3600 / 60, total % 60);
    if hours == 0 && minutes == 0 {
        return format!("{seconds} s");
    }
    let mut parts = Vec::new();
    if hours > 0 {
        parts.push(format!("{hours} h"));
    }
    if minutes > 0 {
        parts.push(format!("{minutes} min"));
    }
    if seconds > 0 {
        parts.push(format!("{seconds} s"));
    }
    parts.join(" ")
}

pub fn start_timer(id: String, length: i64, now: i64, label: Option<String>) -> Timer {
    Timer {
        id,
        label,
        length,
        initial: Some(length),
        status: TimerStatus::Running,
        ends_at: Some(now + length),
        remaining: None,
        finished_at: None,
        dismissed: false,
        created_at: now,
    }
}

pub fn pause(timer: &Timer, now: i64) -> Timer {
    if timer.status != TimerStatus::Running {
        return timer.clone();
    }
    Timer { status: TimerStatus::Paused, remaining: Some(remaining_of(timer, now)), ends_at: None, ..timer.clone() }
}

pub fn resume(timer: &Timer, now: i64) -> Timer {
    if timer.status != TimerStatus::Paused {
        return timer.clone();
    }
    Timer { status: TimerStatus::Running, ends_at: Some(now + timer.remaining.unwrap_or(timer.length)), remaining: None, ..timer.clone() }
}

/// Back to its full length, running; also starts a finished timer again.
pub fn restart(timer: &Timer, now: i64) -> Timer {
    Timer {
        status: TimerStatus::Running,
        ends_at: Some(now + timer.length),
        remaining: None,
        finished_at: None,
        dismissed: false,
        ..timer.clone()
    }
}

/// A minute more; a finished timer runs again for that minute.
pub fn add_minute(timer: &Timer, now: i64) -> Timer {
    match timer.status {
        TimerStatus::Running => {
            Timer { ends_at: Some(timer.ends_at.unwrap_or(now) + 60_000), length: timer.length + 60_000, ..timer.clone() }
        }
        TimerStatus::Paused => {
            Timer { remaining: Some(timer.remaining.unwrap_or(timer.length) + 60_000), length: timer.length + 60_000, ..timer.clone() }
        }
        TimerStatus::Done => {
            Timer { status: TimerStatus::Running, ends_at: Some(now + 60_000), finished_at: None, dismissed: false, ..timer.clone() }
        }
    }
}

/// `finishDue`: timers whose end has passed, marked as gone off.
pub fn finish_due(timers: &[Timer], now: i64) -> (Vec<Timer>, Vec<Timer>) {
    let mut finished = Vec::new();
    let next = timers
        .iter()
        .map(|timer| {
            if timer.status != TimerStatus::Running || timer.ends_at.is_none_or(|end| end > now) {
                return timer.clone();
            }
            let done = Timer { status: TimerStatus::Done, finished_at: timer.ends_at, ends_at: None, ..timer.clone() };
            finished.push(done.clone());
            done
        })
        .collect();
    (next, finished)
}

pub fn ringing(timers: &[Timer], now: i64) -> Vec<&Timer> {
    timers.iter().filter(|t| t.status == TimerStatus::Done && !t.dismissed && now - t.finished_at.unwrap_or(0) < RING_FOR).collect()
}

/// The next end among running timers.
pub fn next_end(timers: &[Timer]) -> Option<i64> {
    timers.iter().filter(|t| t.status == TimerStatus::Running).filter_map(|t| t.ends_at).min()
}

impl Timer {
    pub fn to_json(&self) -> Value {
        let mut out = Map::new();
        out.insert("id".into(), json!(self.id));
        if let Some(label) = &self.label {
            out.insert("label".into(), json!(label));
        }
        out.insert("length".into(), json!(self.length));
        if let Some(initial) = self.initial {
            out.insert("initial".into(), json!(initial));
        }
        out.insert("status".into(), json!(self.status.id()));
        for (key, value) in [("endsAt", self.ends_at), ("remaining", self.remaining), ("finishedAt", self.finished_at)] {
            if let Some(value) = value {
                out.insert(key.into(), json!(value));
            }
        }
        if self.dismissed {
            out.insert("dismissed".into(), json!(true));
        }
        out.insert("createdAt".into(), json!(self.created_at));
        Value::Object(out)
    }

    fn from_json(value: &Value) -> Option<Timer> {
        let o = value.as_object()?;
        let number = |key: &str| o.get(key).and_then(Value::as_f64).map(|v| v as i64);
        let status = match o.get("status")?.as_str()? {
            "running" => TimerStatus::Running,
            "paused" => TimerStatus::Paused,
            "done" => TimerStatus::Done,
            _ => return None,
        };
        let length = number("length").filter(|l| *l > 0)?;
        Some(Timer {
            id: o.get("id")?.as_str()?.to_owned(),
            label: o.get("label").and_then(Value::as_str).map(str::to_owned),
            length,
            initial: number("initial"),
            status,
            ends_at: number("endsAt"),
            remaining: number("remaining"),
            finished_at: number("finishedAt"),
            dismissed: o.get("dismissed").and_then(Value::as_bool).unwrap_or(false),
            created_at: number("createdAt")?,
        })
    }
}

/// `restoreTimers`.
pub fn restore_timers(value: &Value) -> Vec<Timer> {
    value.as_array().map(|items| items.iter().filter_map(Timer::from_json).take(50).collect()).unwrap_or_default()
}

pub fn timers_json(timers: &[Timer]) -> Value {
    Value::Array(timers.iter().map(Timer::to_json).collect())
}

// The stopwatch.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchStatus {
    Idle,
    Running,
    Paused,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stopwatch {
    pub status: WatchStatus,
    /// Time counted before the current run.
    pub elapsed: i64,
    pub started_at: Option<i64>,
    /// Total elapsed at each lap, oldest first.
    pub laps: Vec<i64>,
}

impl Default for Stopwatch {
    fn default() -> Self {
        Stopwatch { status: WatchStatus::Idle, elapsed: 0, started_at: None, laps: Vec::new() }
    }
}

pub fn elapsed_of(watch: &Stopwatch, now: i64) -> i64 {
    watch.elapsed + if watch.status == WatchStatus::Running { watch.started_at.map_or(0, |s| (now - s).max(0)) } else { 0 }
}

pub fn start_watch(watch: &Stopwatch, now: i64) -> Stopwatch {
    if watch.status == WatchStatus::Running {
        watch.clone()
    } else {
        Stopwatch { status: WatchStatus::Running, started_at: Some(now), ..watch.clone() }
    }
}

pub fn pause_watch(watch: &Stopwatch, now: i64) -> Stopwatch {
    if watch.status != WatchStatus::Running {
        return watch.clone();
    }
    Stopwatch { status: WatchStatus::Paused, elapsed: elapsed_of(watch, now), started_at: None, ..watch.clone() }
}

pub fn reset_watch() -> Stopwatch {
    Stopwatch::default()
}

pub fn lap(watch: &Stopwatch, now: i64) -> Stopwatch {
    if watch.status != WatchStatus::Running {
        return watch.clone();
    }
    let mut laps = watch.laps.clone();
    laps.push(elapsed_of(watch, now));
    if laps.len() > 500 {
        laps.drain(..laps.len() - 500);
    }
    Stopwatch { laps, ..watch.clone() }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LapRow {
    pub number: usize,
    pub split: i64,
    pub total: i64,
    pub current: bool,
    pub fastest: bool,
    pub slowest: bool,
}

/// `lapRows`: newest first; the fastest and slowest marked from three laps.
pub fn lap_rows(watch: &Stopwatch, now: i64) -> Vec<LapRow> {
    let totals = &watch.laps;
    let splits: Vec<i64> = totals.iter().enumerate().map(|(i, t)| t - if i > 0 { totals[i - 1] } else { 0 }).collect();
    let fastest = (splits.len() >= 3).then(|| *splits.iter().min().unwrap());
    let slowest = (splits.len() >= 3).then(|| *splits.iter().max().unwrap());
    let mut rows = Vec::new();
    if watch.status != WatchStatus::Idle
        && let Some(last) = totals.last()
    {
        let total = elapsed_of(watch, now);
        rows.push(LapRow { number: totals.len() + 1, split: total - last, total, current: true, fastest: false, slowest: false });
    }
    for (index, split) in splits.iter().enumerate().rev() {
        rows.push(LapRow {
            number: index + 1,
            split: *split,
            total: totals[index],
            current: false,
            fastest: Some(*split) == fastest,
            slowest: Some(*split) == slowest,
        });
    }
    rows
}

/// `stopwatchClock`: `0:05.27`, `1:02:03.45`; hundredths rounded down.
pub fn stopwatch_clock(ms: i64) -> String {
    let hundredths = ms.max(0) / 10;
    let total = hundredths / 100;
    let (hours, minutes, seconds) = (total / 3600, total % 3600 / 60, total % 60);
    let fraction = hundredths % 100;
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}.{fraction:02}") } else { format!("{minutes}:{seconds:02}.{fraction:02}") }
}

impl Stopwatch {
    pub fn to_json(&self) -> Value {
        let mut out = json!({ "status": match self.status { WatchStatus::Idle => "idle", WatchStatus::Running => "running", WatchStatus::Paused => "paused" }, "elapsed": self.elapsed, "laps": self.laps });
        if let Some(started) = self.started_at {
            out["startedAt"] = json!(started);
        }
        out
    }

    /// `restoreStopwatch`.
    pub fn restore(value: &Value) -> Stopwatch {
        let Some(o) = value.as_object() else { return Stopwatch::default() };
        let status = match o.get("status").and_then(Value::as_str) {
            Some("idle") => WatchStatus::Idle,
            Some("running") => WatchStatus::Running,
            Some("paused") => WatchStatus::Paused,
            _ => return Stopwatch::default(),
        };
        let Some(elapsed) = o.get("elapsed").and_then(Value::as_f64) else { return Stopwatch::default() };
        Stopwatch {
            status,
            elapsed: elapsed as i64,
            started_at: o.get("startedAt").and_then(Value::as_f64).map(|v| v as i64),
            laps: o
                .get("laps")
                .and_then(Value::as_array)
                .map(|l| l.iter().filter_map(Value::as_f64).map(|v| v as i64).collect())
                .unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(length: i64, label: Option<&str>) -> Option<(i64, Option<String>)> {
        Some((length, label.map(str::to_owned)))
    }

    // tests/timer.test.ts
    #[test]
    fn reads_lengths() {
        assert_eq!(parse_timer("5"), t(300_000, None));
        assert_eq!(parse_timer("5m"), t(300_000, None));
        assert_eq!(parse_timer("5 min tea"), t(300_000, Some("tea")));
        assert_eq!(parse_timer("tea 5m"), t(300_000, Some("tea")));
        assert_eq!(parse_timer("90s"), t(90_000, None));
        assert_eq!(parse_timer("1:30"), t(90_000, None));
        assert_eq!(parse_timer("1:02:03 bread"), t(3_723_000, Some("bread")));
        assert_eq!(parse_timer("1h 20m"), t(4_800_000, None));
        assert_eq!(parse_timer("2m30s"), t(150_000, None));
        assert_eq!(parse_timer("2.5 minutes"), t(150_000, None));
        assert_eq!(parse_timer("25 for laundry"), t(1_500_000, Some("laundry")));
        for refused in ["", "tea", "0", "25h"] {
            assert_eq!(parse_timer(refused), None, "{refused}");
        }
        assert_eq!(
            (clock(299_001), clock(59_000), clock(3_723_000), clock(0)),
            ("5:00".into(), "0:59".into(), "1:02:03".into(), "0:00".into())
        );
        assert_eq!(
            (length_label(300_000), length_label(90_000), length_label(4_800_000)),
            ("5 min".into(), "1 min 30 s".into(), "1 h 20 min".into())
        );
    }

    #[test]
    fn goes_through_its_states() {
        let timer = start_timer("a".into(), 300_000, 0, Some("tea".into()));
        let timer = pause(&timer, 60_000);
        assert_eq!((timer.status, timer.remaining), (TimerStatus::Paused, Some(240_000)));
        let timer = resume(&timer, 100_000);
        assert_eq!(timer.ends_at, Some(340_000));
        let timer = add_minute(&timer, 100_000);
        assert_eq!(timer.ends_at, Some(400_000));
        assert!(finish_due(std::slice::from_ref(&timer), 399_999).1.is_empty());
        let (timers, finished) = finish_due(&[timer], 400_500);
        assert_eq!(finished.len(), 1);
        assert_eq!((timers[0].status, timers[0].finished_at), (TimerStatus::Done, Some(400_000)));
        assert_eq!(ringing(&timers, 430_000).len(), 1);
        assert_eq!(ringing(&timers, 470_000).len(), 0);
        assert_eq!(ringing(&[Timer { dismissed: true, ..timers[0].clone() }], 401_000).len(), 0);
        let again = restart(&timers[0], 500_000);
        assert_eq!((again.status, again.ends_at), (TimerStatus::Running, Some(860_000)));
        let minute = add_minute(&timers[0], 500_000);
        assert_eq!((minute.status, minute.ends_at), (TimerStatus::Running, Some(560_000)));
        assert_eq!(restore_timers(&timers_json(&timers)), timers);
        assert_eq!(timer_name(&Timer { label: None, ..timers[0].clone() }), "5 min timer");
    }

    #[test]
    fn counts_and_laps() {
        let watch = start_watch(&Stopwatch::default(), 1000);
        assert_eq!(elapsed_of(&watch, 6270), 5270);
        let watch = lap(&lap(&watch, 4000), 9000);
        let watch = pause_watch(&watch, 11000);
        assert_eq!(elapsed_of(&watch, 99000), 10000);
        let watch = start_watch(&watch, 20000);
        assert_eq!(elapsed_of(&watch, 21000), 11000);
        let watch = lap(&watch, 22000);
        let rows: Vec<(usize, i64, i64, bool, bool, bool)> =
            lap_rows(&watch, 23000).iter().map(|r| (r.number, r.split, r.total, r.current, r.fastest, r.slowest)).collect();
        assert_eq!(
            rows,
            [
                (4, 1000, 13000, true, false, false),
                (3, 4000, 12000, false, false, false),
                (2, 5000, 8000, false, false, true),
                (1, 3000, 3000, false, true, false)
            ]
        );
        assert_eq!(reset_watch(), Stopwatch::default());
        assert_eq!(lap(&Stopwatch::default(), 5), Stopwatch::default());
        assert_eq!(
            (stopwatch_clock(5279), stopwatch_clock(750_000), stopwatch_clock(3_723_450)),
            ("0:05.27".into(), "12:30.00".into(), "1:02:03.45".into())
        );
        assert_eq!(
            Stopwatch::restore(&json!({ "status": "running", "elapsed": 10, "startedAt": 5, "laps": [3, "x"] })),
            Stopwatch { status: WatchStatus::Running, elapsed: 10, started_at: Some(5), laps: vec![3] }
        );
        assert_eq!(Stopwatch::restore(&json!("nope")), Stopwatch::default());
    }
}
