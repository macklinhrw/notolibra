//! A lesson's review log, `Review log.md` in its folder: one line per
//! review, newest last, in local time.
//!
//! ```markdown
//! - 2026-10-29 14:03 · [[Apply the chain rule]] · Good · first review · next in 2d
//! ```
//!
//! It is the history a later FSRS optimisation trains on, and it counts
//! the day's new atoms and reviews for the daily limits.

use crate::props::link;
use crate::schedule::Rating;
use chrono::{NaiveDate, NaiveDateTime};

pub const FILE: &str = "Review log.md";
const FIRST: &str = "first review";
/// A diagnostic's miss: the skill stays new (no review), so it isn't counted.
const UNKNOWN: &str = "not known yet";

/// One review's line.
pub fn line(at: NaiveDateTime, atom: &str, rating: Rating, first: bool, next: &str) -> String {
    let mut out = format!("- {} · {} · {}", at.format("%Y-%m-%d %H:%M"), link(atom), rating.label());
    if first {
        out.push_str(&format!(" · {FIRST}"));
    }
    out.push_str(&format!(" · next in {next}"));
    out
}

/// A count of right answers, where a half-right answer counts 0.5: `2`, `1.5`.
pub fn tally(correct: f32) -> String {
    let rounded = (correct * 100.).round() / 100.;
    format!("{rounded}")
}

/// A skill's line after a test that covered it.
/// `(correct, answered)`: the skill's questions in the test (their grades added up).
pub fn test_line(at: NaiveDateTime, skill: &str, rating: Rating, first: bool, test: &str, (correct, answered): (f32, usize), next: &str) -> String {
    let correct = tally(correct);
    let mut out = format!("- {} · {} · {}", at.format("%Y-%m-%d %H:%M"), link(skill), rating.label());
    if first {
        out.push_str(&format!(" · {FIRST}"));
    }
    out.push_str(&format!(" · {} {correct}/{answered} · next in {next}", link(test)));
    out
}

/// A skill a diagnostic found unknown: no FSRS review, it is taught first.
pub fn unknown_line(at: NaiveDateTime, skill: &str, test: &str, (correct, answered): (f32, usize)) -> String {
    let correct = tally(correct);
    format!("- {} · {} · {UNKNOWN} · {} {correct}/{answered}", at.format("%Y-%m-%d %H:%M"), link(skill), link(test))
}

/// The log with `line` appended (a new log if there was none).
pub fn append(log: Option<&str>, title: &str, line: &str) -> String {
    let mut out = match log {
        Some(text) if !text.trim().is_empty() => text.to_owned(),
        _ => format!("---\ntype: review-log\n---\n# {title}: review log\n\n"),
    };
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(line);
    out.push('\n');
    out
}

/// The day's new atoms and reviews (first reviews count as new).
pub fn counts(log: &str, day: NaiveDate) -> (u32, u32) {
    let prefix = format!("- {}", day.format("%Y-%m-%d"));
    let (mut new, mut reviews) = (0, 0);
    for entry in log.lines().filter(|l| l.starts_with(&prefix)) {
        if entry.split(" · ").any(|part| part.trim() == UNKNOWN) {
            continue;
        }
        if entry.split(" · ").any(|part| part.trim() == FIRST) {
            new += 1;
        } else {
            reviews += 1;
        }
    }
    (new, reviews)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_append_and_count() {
        let day = NaiveDate::from_ymd_opt(2026, 10, 29).unwrap();
        let at = day.and_hms_opt(14, 3, 0).unwrap();
        let first = line(at, "Chain rule", Rating::Good, true, "2d");
        assert_eq!(first, "- 2026-10-29 14:03 · [[Chain rule]] · Good · first review · next in 2d");
        let log = append(None, "Calculus", &first);
        assert!(log.starts_with("---\ntype: review-log\n---\n# Calculus: review log\n\n- 2026-10-29"));
        let log = append(Some(&log), "Calculus", &line(at, "Product rule", Rating::Again, false, "1m"));
        let yesterday = day.pred_opt().unwrap().and_hms_opt(9, 0, 0).unwrap();
        let log = append(Some(&log), "Calculus", &line(yesterday, "Limits", Rating::Easy, true, "9d"));
        assert_eq!(counts(&log, day), (1, 1));
        assert_eq!(counts(&log, day.pred_opt().unwrap()), (1, 0));
        let tested = test_line(at, "Chain rule", Rating::Good, false, "Quiz Chain rule", (2., 3), "5d");
        assert_eq!(tested, "- 2026-10-29 14:03 · [[Chain rule]] · Good · [[Quiz Chain rule]] 2/3 · next in 5d");
        assert_eq!(counts(&append(Some(&log), "Calculus", &tested), day), (1, 2));
    }
}
