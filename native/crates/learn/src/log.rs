//! A lesson's review log: one line per review, newest last, in local
//! time, split by month (`Review log 2026-11.md`, in its folder) since
//! November 5, 2026, as 300 reviews a day is about 100,000 lines a year.
//! The single `Review log.md` from before is still read (its lines count
//! for their day as before) and never written; new lines go to the month's
//! file.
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
/// A card's first look (`crate::deck`): new, though not an FSRS review.
const LOOK: &str = "first look";
/// A setting changed (`crate::settings`): not a review.
const SETTINGS: &str = "settings";

/// A month's log file: `Review log 2026-11.md`.
pub fn month_file(month: &str) -> String {
    format!("Review log {month}.md")
}

/// The month a log file is (`Review log 2026-11.md` → `2026-11`).
pub fn month_of(file: &str) -> Option<String> {
    let month = file.strip_prefix("Review log ")?.strip_suffix(".md")?;
    let ok = month.len() == 7 && month.as_bytes()[4] == b'-' && month.chars().enumerate().all(|(i, c)| i == 4 || c.is_ascii_digit());
    ok.then(|| month.to_owned())
}

/// A card's first look.
pub fn look_line(at: NaiveDateTime, atom: &str) -> String {
    format!("- {} · {} · {LOOK}", at.format("%Y-%m-%d %H:%M"), link(atom))
}

/// A setting changed, by whom, and why: `- 2026-11-05 14:03 · settings ·
/// new_per_day 15 · set by the tutor · the learner asked for more`.
pub fn settings_line(at: NaiveDateTime, change: &str, by: &str, reason: &str) -> String {
    let reason = reason.lines().next().unwrap_or("").trim();
    let mut out = format!("- {} · {SETTINGS} · {change} · {by}", at.format("%Y-%m-%d %H:%M"));
    if !reason.is_empty() {
        out.push_str(&format!(" · {reason}"));
    }
    out
}
/// An older diagnostic's result (before November 2, 2026, a diagnostic
/// reviewed nothing): neither is counted.
const UNKNOWN: &str = "not known yet";
const KNOWN: &str = "known in the diagnostic";
/// A review credited by a harder skill's success: not the learner's own,
/// so not counted in the day's limits.
const CREDITED: &str = "credited by";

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
pub fn test_line(at: NaiveDateTime, skill: &str, rating: Rating, first: bool, test: &str, tally: (f32, usize), next: &str) -> String {
    occasion_line(at, skill, rating, first, &link(test), tally, next)
}

/// A skill's line after an occasion that covered it, `occasion` as written
/// (`[[Quiz Limits]]`, `[[Rebuild micrograd]] attempt 2`): the questions'
/// or criteria's grades added up, of how many.
pub fn occasion_line(
    at: NaiveDateTime,
    skill: &str,
    rating: Rating,
    first: bool,
    occasion: &str,
    (correct, answered): (f32, usize),
    next: &str,
) -> String {
    let correct = tally(correct);
    let mut out = format!("- {} · {} · {}", at.format("%Y-%m-%d %H:%M"), link(skill), rating.label());
    if first {
        out.push_str(&format!(" · {FIRST}"));
    }
    out.push_str(&format!(" · {occasion} {correct}/{answered} · next in {next}"));
    out
}

/// A prerequisite's review credited by `by`'s success in `occasion`.
pub fn credit_line(at: NaiveDateTime, skill: &str, rating: Rating, first: bool, by: &str, occasion: &str, next: &str) -> String {
    let mut out = format!("- {} · {} · {}", at.format("%Y-%m-%d %H:%M"), link(skill), rating.label());
    if first {
        out.push_str(&format!(" · {FIRST}"));
    }
    out.push_str(&format!(" · {CREDITED} {} in {occasion} · next in {next}", link(by)));
    out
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
        if entry.split(" · ").any(|part| [UNKNOWN, KNOWN].contains(&part.trim()) || part.trim().starts_with(CREDITED))
            || entry.split(" · ").nth(1).is_some_and(|p| p.trim() == SETTINGS)
        {
            continue;
        }
        if entry.split(" · ").any(|part| part.trim() == FIRST || part.trim() == LOOK) {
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
        // An older diagnostic's lines and credited reviews aren't the learner's reviews.
        let found = "- 2026-10-29 14:03 · [[Limits]] · known in the diagnostic · [[Diagnostic Calculus]] 2/2";
        let missed = "- 2026-10-29 14:03 · [[Limits]] · not known yet · [[Diagnostic Calculus]] 0/2";
        let credited = credit_line(at, "Limits", Rating::Good, false, "Chain rule", "[[Quiz Chain rule]]", "4d");
        assert_eq!(credited, "- 2026-10-29 14:03 · [[Limits]] · Good · credited by [[Chain rule]] in [[Quiz Chain rule]] · next in 4d");
        let log = append(Some(&append(Some(&append(Some(&log), "Calculus", found)), "Calculus", missed)), "Calculus", &credited);
        assert_eq!(counts(&log, day), (1, 1), "a diagnostic's lines aren't reviews");
        // A first look is new; a setting's line isn't a review.
        let log = append(Some(&log), "Calculus", &look_line(at, "食べる"));
        let log = append(Some(&log), "Calculus", &settings_line(at, "new_per_day 15", "set by the tutor", "asked for more"));
        assert_eq!(counts(&log, day), (2, 1));
        assert_eq!(month_of("Review log 2026-11.md").as_deref(), Some("2026-11"));
        assert_eq!(month_of("Review log.md"), None);
        assert_eq!(month_of("Review log 2026-1.md"), None);
        assert_eq!(month_file("2026-11"), "Review log 2026-11.md");
        let attempt = occasion_line(at, "Chain rule", Rating::Hard, false, "[[Rebuild]] attempt 2", (2.5, 4), "1d");
        assert_eq!(attempt, "- 2026-10-29 14:03 · [[Chain rule]] · Hard · [[Rebuild]] attempt 2 2.5/4 · next in 1d");
    }
}
