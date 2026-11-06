//! The Organize applets' clock: the wall clock, which verification runs move
//! forward (`advance_for_test`) to check timers, phases and notifications
//! without waiting for them. Everything that counts down reads [`now_ms`].

use note_model::js_date::Zone;
use std::sync::atomic::{AtomicI64, Ordering};

static OFFSET: AtomicI64 = AtomicI64::new(0);

/// Milliseconds since the epoch.
pub fn now_ms() -> i64 {
    note_model::time::now_ms() + OFFSET.load(Ordering::Relaxed)
}

/// The zone days and clock times are read in.
pub fn zone() -> Zone {
    Zone::Local
}

/// Today, `YYYY-MM-DD`.
pub fn today() -> String {
    note_model::time::local_day(now_ms(), zone())
}

/// `HH:MM` now.
pub fn clock_time() -> String {
    note_model::time::local_hm(now_ms(), zone())
}

/// Minutes past local midnight.
pub fn minutes_now() -> i64 {
    note_model::time::local_minutes(now_ms(), zone())
}

/// Moves the clock forward (verification runs only).
pub fn advance_for_test(ms: i64) {
    OFFSET.fetch_add(ms, Ordering::Relaxed);
}

pub fn offset_for_test() -> i64 {
    OFFSET.load(Ordering::Relaxed)
}

/// `ago(time, now)`: `now`, `5m ago`, `3h ago`, `yesterday`, `3d ago`, then `Sep 28`.
pub fn ago(time: i64, now: i64) -> String {
    let minutes = ((now - time) as f64 / 60_000.).round() as i64;
    if minutes < 1 {
        "now".into()
    } else if minutes < 60 {
        format!("{minutes}m ago")
    } else if minutes < 24 * 60 {
        let hours = (minutes as f64 / 60.).round() as i64;
        format!("{hours}h ago")
    } else if minutes < 7 * 24 * 60 {
        let days = (minutes as f64 / 1440.).round() as i64;
        if days == 1 { "yesterday".into() } else { format!("{days}d ago") }
    } else {
        short_day(time)
    }
}

pub fn local(time: i64) -> chrono::DateTime<chrono::Local> {
    use chrono::TimeZone as _;
    chrono::Local.timestamp_millis_opt(time).single().unwrap_or_else(chrono::Local::now)
}

/// `Sep 28`.
pub fn short_day(time: i64) -> String {
    let t = local(time);
    format!("{} {}", t.format("%b"), t.format("%-d"))
}

