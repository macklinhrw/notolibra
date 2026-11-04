//! Where chat rendering time goes (the chat's perf check): message
//! layout and paint, counted while a check runs.
// Main-thread time spent on chat work (pumping, rendering rows, Markdown
// updates, layout and paint), for the performance checks: the check reads
// and resets it around each frame.

use std::cell::Cell;
use std::time::Instant;

thread_local! {
    static WORK: Cell<f64> = const { Cell::new(0.) };
    static SHAPED: Cell<usize> = const { Cell::new(0) };
}

pub fn time<R>(f: impl FnOnce() -> R) -> R {
    let started = Instant::now();
    let result = f();
    WORK.with(|w| w.set(w.get() + started.elapsed().as_secs_f64() * 1000.));
    result
}

thread_local! {
    static BUCKETS: std::cell::RefCell<std::collections::BTreeMap<&'static str, f64>> = Default::default();
}

/// `time`, also counted under `name` (for finding where chat work goes).
pub fn timed<R>(name: &'static str, f: impl FnOnce() -> R) -> R {
    let started = Instant::now();
    let result = f();
    BUCKETS.with(|b| *b.borrow_mut().entry(name).or_default() += started.elapsed().as_secs_f64() * 1000.);
    result
}

pub fn take_buckets() -> Vec<(&'static str, f64)> {
    BUCKETS.with(|b| std::mem::take(&mut *b.borrow_mut()).into_iter().collect())
}

pub fn shaped(lines: usize) {
    SHAPED.with(|s| s.set(s.get() + lines));
}

/// Milliseconds of chat work and lines shaped since the last call.
pub fn take() -> (f64, usize) {
    (WORK.with(|w| w.replace(0.)), SHAPED.with(|s| s.replace(0)))
}
