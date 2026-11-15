//! Re-planning a day that drifted (`src/tasks/replan.ts`): the day's
//! remaining timed blocks move later, pack from now, or squeeze into the
//! time left. Changes start at least five minutes from now, on a
//! five-minute mark.

use crate::layout::{minutes_of, time_of};
use crate::occurrences::Occurrence;

#[derive(Clone, Debug, PartialEq)]
pub struct Retimed {
    pub occurrence: Occurrence,
    pub time: String,
    pub duration: u32,
}

const FALLBACK: u32 = 30;

fn length_of(item: &Occurrence) -> u32 {
    item.duration.unwrap_or(FALLBACK)
}

/// Five minutes from now, rounded up to the next five-minute mark.
pub fn start_after(now: i64) -> i64 {
    ((now + 5) as f64 / 5.).ceil() as i64 * 5
}

/// The day's open timed blocks not yet finished, in time order.
pub fn remaining(items: &[Occurrence], day: &str, now: i64) -> Vec<Occurrence> {
    let mut rest: Vec<Occurrence> = items
        .iter()
        .filter(|i| i.date == day && !i.done && !i.skipped && i.time.as_deref().is_some_and(|t| minutes_of(t) + length_of(i) as i64 > now))
        .cloned()
        .collect();
    rest.sort_by(|a, b| {
        minutes_of(a.time.as_deref().unwrap_or("")).cmp(&minutes_of(b.time.as_deref().unwrap_or(""))).then_with(|| a.key.cmp(&b.key))
    });
    rest
}

/// Every remaining block later by `minutes`, none before the buffer.
pub fn shift(items: &[Occurrence], minutes: i64, now: i64) -> Vec<Retimed> {
    let mut floor = start_after(now);
    items
        .iter()
        .map(|item| {
            let start = (minutes_of(item.time.as_deref().unwrap_or("")) + minutes).max(floor);
            floor = floor.max(start + length_of(item) as i64);
            Retimed { occurrence: item.clone(), time: time_of(start.min(24 * 60 - 5)), duration: length_of(item) }
        })
        .collect()
}

/// The remaining blocks one after another from the buffer, keeping lengths and gaps.
pub fn pack_from_now(items: &[Occurrence], now: i64) -> Vec<Retimed> {
    let Some(first) = items.first() else { return Vec::new() };
    let offset = start_after(now) - minutes_of(first.time.as_deref().unwrap_or(""));
    if offset > 0 { shift(items, offset, now) } else { Vec::new() }
}

/// The remaining blocks squeezed to end when the last ends now, none
/// shorter than `floor` minutes; gaps go first.
pub fn compress(items: &[Occurrence], now: i64, floor: u32) -> Vec<Retimed> {
    if items.is_empty() {
        return Vec::new();
    }
    let start = start_after(now);
    let end = items.iter().map(|i| minutes_of(i.time.as_deref().unwrap_or("")) + length_of(i) as i64).max().unwrap_or(start);
    let total: u32 = items.iter().map(length_of).sum();
    let room = end - start;
    if room <= 0 {
        return Vec::new();
    }
    let scale = (room as f64 / total as f64).min(1.);
    let mut at = start;
    items
        .iter()
        .map(|item| {
            let rounded = (length_of(item) as f64 * scale / 5.).round() as u32 * 5;
            let duration = floor.max(if rounded == 0 { floor } else { rounded });
            let result = Retimed { occurrence: item.clone(), time: time_of(at.min(24 * 60 - 5)), duration };
            at += duration as i64;
            result
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::parse_task_note;
    use std::sync::Arc;

    fn block(key: &str, time: &str, duration: u32, done: bool) -> Occurrence {
        let task = Arc::new(parse_task_note("Tasks/A.md", &format!("- [ ] {key}")).tasks[0].as_ref().clone());
        Occurrence {
            key: key.into(),
            task,
            day: "2026-10-05".into(),
            date: "2026-10-05".into(),
            time: Some(time.into()),
            duration: Some(duration),
            done,
            skipped: false,
            changed: false,
            recurring: true,
        }
    }

    // tests/task-sync.test.ts › re-planning
    #[test]
    fn replans_the_rest_of_the_day() {
        let day = [
            block("a", "09:00", 30, false),
            block("b", "10:00", 60, false),
            block("c", "12:00", 30, false),
            block("done", "13:00", 30, true),
            block("past", "07:00", 30, false),
        ];
        let rest = remaining(&day, "2026-10-05", 9 * 60 + 10);
        assert_eq!(rest.iter().map(|i| i.key.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
        assert_eq!(shift(&rest, 30, 9 * 60 + 10).iter().map(|i| i.time.as_str()).collect::<Vec<_>>(), ["09:30", "10:30", "12:30"]);
        assert_eq!(pack_from_now(&rest, 9 * 60 + 12).iter().map(|i| i.time.as_str()).collect::<Vec<_>>(), ["09:20", "10:20", "12:20"]);
        let squeezed = compress(&rest, 11 * 60, 5);
        assert_eq!(
            squeezed.iter().map(|i| (i.time.as_str(), i.duration)).collect::<Vec<_>>(),
            [("11:05", 20), ("11:25", 45), ("12:10", 20)]
        );
    }
}
