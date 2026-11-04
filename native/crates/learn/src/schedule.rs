//! Scheduling with FSRS-7 (fsrs-rs, `FSRS::default()`), at 90% desired
//! retention. FSRS-7 models same-day reviews itself (fractional elapsed
//! days), so there are no learning steps: every review asks the model.
//!
//! Skill atoms are scheduled as memory atoms are, and their **mastery** is
//! their retrievability now: the chance of applying the skill
//! successfully. A skill counts as mastered at or above its lesson's
//! threshold (90% by default), which is also where FSRS puts its next
//! review, so a skill below mastery is exactly a skill that is due.

use chrono::{DateTime, Duration, Utc};
use fsrs::{FSRS, MemoryState};

/// The retention FSRS schedules for.
pub const DESIRED_RETENTION: f32 = 0.9;
/// The shortest wait before an atom comes back.
const MIN_INTERVAL_SECONDS: f64 = 60.;
/// The longest (100 years, as Anki's maximum).
const MAX_INTERVAL_DAYS: f64 = 36500.;

/// Ordered worst to best.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rating {
    Again,
    Hard,
    Good,
    Easy,
}

impl Rating {
    pub const ALL: [Rating; 4] = [Rating::Again, Rating::Hard, Rating::Good, Rating::Easy];

    pub fn label(self) -> &'static str {
        match self {
            Rating::Again => "Again",
            Rating::Hard => "Hard",
            Rating::Good => "Good",
            Rating::Easy => "Easy",
        }
    }

    /// FSRS's rating, 1 to 4.
    pub fn number(self) -> u32 {
        match self {
            Rating::Again => 1,
            Rating::Hard => 2,
            Rating::Good => 3,
            Rating::Easy => 4,
        }
    }

    pub fn parse(text: &str) -> Option<Rating> {
        Rating::ALL.into_iter().find(|r| r.label().eq_ignore_ascii_case(text.trim()))
    }
}

/// An atom's memory: FSRS's state, and when it was last and is next reviewed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Memory {
    pub state: Option<MemoryState>,
    pub last_review: Option<DateTime<Utc>>,
    pub due: Option<DateTime<Utc>>,
    pub reps: u32,
    pub lapses: u32,
}

impl Memory {
    /// Never reviewed.
    pub fn is_new(&self) -> bool {
        self.state.is_none() || self.last_review.is_none()
    }

    pub fn is_due(&self, now: DateTime<Utc>) -> bool {
        !self.is_new() && self.due.is_none_or(|due| due <= now)
    }
}

#[derive(Default)]
pub struct Scheduler {
    fsrs: FSRS,
}

fn days_between(from: DateTime<Utc>, to: DateTime<Utc>) -> f32 {
    ((to - from).num_seconds().max(0) as f64 / 86400.) as f32
}

fn interval(days: f32) -> Duration {
    let seconds = (f64::from(days) * 86400.).clamp(MIN_INTERVAL_SECONDS, MAX_INTERVAL_DAYS * 86400.);
    Duration::seconds(seconds.round() as i64)
}

impl Scheduler {
    /// The chance of recalling the atom (or, for a skill, of applying it) now.
    pub fn retrievability(&self, memory: &Memory, now: DateTime<Utc>) -> f32 {
        match (memory.state, memory.last_review) {
            (Some(state), Some(last)) => self.fsrs.current_retrievability(state, days_between(last, now)).clamp(0., 1.),
            _ => 0.,
        }
    }

    /// How long until the atom comes back after each rating.
    pub fn preview(&self, memory: &Memory, now: DateTime<Utc>) -> Result<[(Rating, Duration); 4], String> {
        let next = self.next(memory, now)?;
        Ok([
            (Rating::Again, interval(next.again.interval)),
            (Rating::Hard, interval(next.hard.interval)),
            (Rating::Good, interval(next.good.interval)),
            (Rating::Easy, interval(next.easy.interval)),
        ])
    }

    /// The memory after a review rated `rating` at `now`.
    pub fn review(&self, memory: &Memory, rating: Rating, now: DateTime<Utc>) -> Result<Memory, String> {
        let next = self.next(memory, now)?;
        let item = match rating {
            Rating::Again => next.again,
            Rating::Hard => next.hard,
            Rating::Good => next.good,
            Rating::Easy => next.easy,
        };
        Ok(Memory {
            state: Some(item.memory),
            last_review: Some(now),
            due: Some(now + interval(item.interval)),
            reps: memory.reps + 1,
            lapses: memory.lapses + u32::from(rating == Rating::Again && !memory.is_new()),
        })
    }

    fn next(&self, memory: &Memory, now: DateTime<Utc>) -> Result<fsrs::NextStates, String> {
        let (state, elapsed) = match (memory.state, memory.last_review) {
            (Some(state), Some(last)) => (Some(state), days_between(last, now)),
            _ => (None, 0.),
        };
        self.fsrs.next_states_with_elapsed_days(state, DESIRED_RETENTION, elapsed).map_err(|e| format!("FSRS: {e:?}"))
    }
}

/// A wait as the review buttons show it: `1m`, `10m`, `3h`, `2d`, `3mo`, `1.5y`.
pub fn short_interval(wait: Duration) -> String {
    let minutes = wait.num_minutes().max(1);
    let days = wait.num_seconds() as f64 / 86400.;
    if minutes < 60 {
        format!("{minutes}m")
    } else if minutes < 60 * 24 {
        format!("{}h", (minutes as f64 / 60.).round() as i64)
    } else if days < 30. {
        format!("{}d", days.round() as i64)
    } else if days < 365. {
        format!("{}mo", (days / 30.).round() as i64)
    } else {
        let years = days / 365.;
        if years < 10. { format!("{:.1}y", years).replace(".0y", "y") } else { format!("{}y", years.round() as i64) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn a_new_atom_is_scheduled_by_its_first_rating() {
        let s = Scheduler::default();
        let now = at("2026-10-29T09:00:00Z");
        let new = Memory::default();
        assert!(new.is_new() && !new.is_due(now));
        assert_eq!(s.retrievability(&new, now), 0.);
        let waits = s.preview(&new, now).unwrap();
        // Better ratings wait longer.
        assert!(waits.windows(2).all(|w| w[0].1 <= w[1].1), "{waits:?}");
        let good = s.review(&new, Rating::Good, now).unwrap();
        assert_eq!((good.reps, good.lapses), (1, 0));
        assert!(good.due.unwrap() > now);
        assert!(s.retrievability(&good, now) > 0.99);
        // Forgetting sets in; by the due time it is at the desired retention.
        let due = good.due.unwrap();
        let r = s.retrievability(&good, due);
        assert!((r - DESIRED_RETENTION).abs() < 0.03, "{r}");
        assert!(good.is_due(due) && !good.is_due(now));
    }

    #[test]
    fn again_lapses_and_comes_back_sooner() {
        let s = Scheduler::default();
        let mut memory = s.review(&Memory::default(), Rating::Good, at("2026-10-01T09:00:00Z")).unwrap();
        memory = s.review(&memory, Rating::Good, memory.due.unwrap()).unwrap();
        let when = memory.due.unwrap();
        let good = s.review(&memory, Rating::Good, when).unwrap();
        let again = s.review(&memory, Rating::Again, when).unwrap();
        assert_eq!(again.lapses, 1);
        assert!(again.due.unwrap() < good.due.unwrap());
        assert!(again.state.unwrap().stability < good.state.unwrap().stability);
    }

    #[test]
    fn short_intervals() {
        assert_eq!(short_interval(Duration::seconds(30)), "1m");
        assert_eq!(short_interval(Duration::minutes(10)), "10m");
        assert_eq!(short_interval(Duration::hours(5)), "5h");
        assert_eq!(short_interval(Duration::days(3)), "3d");
        assert_eq!(short_interval(Duration::days(90)), "3mo");
        assert_eq!(short_interval(Duration::days(365 * 2)), "2y");
        assert_eq!(short_interval(Duration::days(548)), "1.5y");
    }
}
