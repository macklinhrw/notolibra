//! The Organize applets' clock: the wall clock, which verification runs move
//! forward (`advance_for_test`) to check timers, phases and notifications
//! without waiting for them. Everything that counts down reads [`now_ms`].

use note_model::js_date::Zone;
use std::sync::atomic::{AtomicI64, Ordering};

static OFFSET: AtomicI64 = AtomicI64::new(0);

/// Milliseconds since the epoch.
pub fn now_ms() -> i64 {
    organize::time::now_ms() + OFFSET.load(Ordering::Relaxed)
}

/// The zone days and clock times are read in.
pub fn zone() -> Zone {
    Zone::Local
}

/// Today, `YYYY-MM-DD`.
pub fn today() -> String {
    organize::time::local_day(now_ms(), zone())
}

/// `HH:MM` now.
pub fn clock_time() -> String {
    organize::time::local_hm(now_ms(), zone())
}

/// Minutes past local midnight.
pub fn minutes_now() -> i64 {
    organize::time::local_minutes(now_ms(), zone())
}

/// Moves the clock forward (verification runs only).
pub fn advance_for_test(ms: i64) {
    OFFSET.fetch_add(ms, Ordering::Relaxed);
}

pub fn offset_for_test() -> i64 {
    OFFSET.load(Ordering::Relaxed)
}
