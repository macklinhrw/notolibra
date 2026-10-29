//! A zoom trace: the last 15 seconds of pinch and scroll events reaching
//! the reading area and of every frame it drew, kept in memory and saved
//! with ⌥⇧⌘Z to `<support>/pdf-traces/zoom-<time>.jsonl` (one JSON object a
//! line). Macklin saw the page jump "half way across the screen downward,
//! then return" while pinching (October 24, 2026), which synthetic pinches
//! in the hidden check never reproduced; a trace of the real gesture can
//! be replayed by the check (`NOTOLIBRA_PDF_REPLAY`, `check.rs`).

use serde_json::{Value, json};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const KEEP: Duration = Duration::from_secs(15);

pub struct Trace {
    start: Instant,
    entries: VecDeque<(Instant, Value)>,
}

impl Default for Trace {
    fn default() -> Self {
        Trace { start: Instant::now(), entries: VecDeque::new() }
    }
}

impl Trace {
    pub fn push(&mut self, entry: Value) {
        let now = Instant::now();
        self.entries.push_back((now, entry));
        while self.entries.front().is_some_and(|(at, _)| now.duration_since(*at) > KEEP) {
            self.entries.pop_front();
        }
    }

    /// The kept entries as JSON lines, each with `t`, seconds from the first.
    pub fn lines(&self) -> String {
        let first = self.entries.front().map_or(self.start, |(at, _)| *at);
        let mut out = String::new();
        for (at, entry) in &self.entries {
            let mut entry = entry.clone();
            if let Value::Object(map) = &mut entry {
                map.insert("t".into(), json!((at.duration_since(first).as_secs_f64() * 1e4).round() / 1e4));
            }
            out.push_str(&entry.to_string());
            out.push('\n');
        }
        out
    }
}
