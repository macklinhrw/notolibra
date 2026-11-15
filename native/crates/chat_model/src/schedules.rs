//! Scheduled chat runs (docs/native-chat.md, October 28, 2026; T3 Code's
//! `scheduledTasks/Schedule.ts`, `ScheduledTaskService.ts` and
//! `packages/contracts/src/scheduledTask.ts` at 125b619, behaviour only).
//!
//! - **Kinds:** every N minutes (at least 1, T3's `MIN_SCHEDULED_TASK_INTERVAL_MS`),
//!   at a local time of day on chosen weekdays (none: every day), or once,
//!   at a local date and time (features audit P2 21; a once run the app was
//!   closed for runs when it opens, as an interval does). T3's
//!   third kind, a webhook, isn't offered: nothing here receives requests.
//! - **Target:** a new chat each run, or one chat every run (T3's
//!   `bindToCurrentThread`). A run into a chat queues behind its reply (T3's
//!   `mode: "queue"`) and follows the chat's own model; a new chat gets the
//!   schedule's model and permissions.
//! - **Catch-up** (T3's `runDueTasks`): runs fire only while the app is
//!   open. When it opens, an interval run that came due while it was closed
//!   runs once, then counts its interval from that run; a time-of-day run
//!   more than [`MISSED_GRACE_MS`] (10 minutes) late is skipped to its next
//!   time instead.
//! - **Usage limits:** a run whose provider is at its limit waits for the
//!   reset ([`limited_until`]) and then runs.

use crate::limits::AccountLimits;
use crate::types::{ChatSettings, Millis, RuntimeMode};
use chrono::{Datelike, Local, TimeZone, Timelike};
use serde::{Deserialize, Serialize};

/// T3's shortest interval.
pub const MIN_INTERVAL_MS: Millis = 60_000;
/// T3's `MISSED_FIXED_TIME_GRACE_MS`.
pub const MISSED_GRACE_MS: Millis = 10 * 60_000;
/// When a limit gives no reset time, the run tries again this much later.
pub const LIMIT_RETRY_MS: Millis = 15 * 60_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ScheduleKind {
    /// Every `every_ms` (elapsed time, across daylight-saving changes too).
    #[serde(rename_all = "camelCase")]
    Interval { every_ms: Millis },
    /// At `hour:minute` local time, on `weekdays` (0 Sunday … 6 Saturday; empty: daily).
    #[serde(rename_all = "camelCase")]
    FixedTime {
        hour: u32,
        minute: u32,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        weekdays: Vec<u32>,
    },
    /// Once, at `at` (a moment; chosen as a local date and time).
    #[serde(rename_all = "camelCase")]
    Once { at: Millis },
}

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

impl ScheduleKind {
    /// "Every 30 minutes", "Daily at 09:30", "Mon, Wed, Fri at 18:00".
    pub fn describe(&self) -> String {
        match self {
            ScheduleKind::Interval { every_ms } => {
                let minutes = (every_ms / 60_000).max(1);
                match minutes {
                    1 => "Every minute".into(),
                    1440 => "Every day".into(),
                    60 => "Every hour".into(),
                    m if m % 60 == 0 => format!("Every {} hours", m / 60),
                    m => format!("Every {m} minutes"),
                }
            }
            ScheduleKind::FixedTime { hour, minute, weekdays } => {
                let days = normal_days(weekdays);
                let when = format!("{hour:02}:{minute:02}");
                match days.as_slice() {
                    [] => format!("Daily at {when}"),
                    [1, 2, 3, 4, 5] => format!("Weekdays at {when}"),
                    [0, 6] => format!("Weekends at {when}"),
                    days => format!("{} at {when}", days.iter().map(|d| WEEKDAYS[*d as usize]).collect::<Vec<_>>().join(", ")),
                }
            }
            ScheduleKind::Once { at } => match Local.timestamp_millis_opt(*at).single() {
                Some(time) => format!("Once on {} at {:02}:{:02}", time.format("%b %-d, %Y"), time.hour(), time.minute()),
                None => "Once".into(),
            },
        }
    }

    /// Whether the run is valid (T3's schema checks).
    pub fn check(&self) -> Result<(), String> {
        match self {
            ScheduleKind::Interval { every_ms } if *every_ms < MIN_INTERVAL_MS => Err("An interval is at least 1 minute.".into()),
            ScheduleKind::FixedTime { hour, minute, .. } if *hour > 23 || *minute > 59 => Err("The time is HH:MM, 00:00 to 23:59.".into()),
            ScheduleKind::FixedTime { weekdays, .. } if weekdays.iter().any(|d| *d > 6) => {
                Err("Weekdays are 0 (Sunday) to 6 (Saturday).".into())
            }
            _ => Ok(()),
        }
    }

    /// T3's `isSameSchedule`: a change that keeps the times keeps the next run.
    pub fn same_times(&self, other: &ScheduleKind) -> bool {
        match (self, other) {
            (ScheduleKind::Interval { every_ms: a }, ScheduleKind::Interval { every_ms: b }) => a == b,
            (
                ScheduleKind::FixedTime { hour: h1, minute: m1, weekdays: w1 },
                ScheduleKind::FixedTime { hour: h2, minute: m2, weekdays: w2 },
            ) => h1 == h2 && m1 == m2 && normal_days(w1) == normal_days(w2),
            (ScheduleKind::Once { at: a }, ScheduleKind::Once { at: b }) => a == b,
            _ => false,
        }
    }
}

/// Sorted, unique; all seven is every day (empty).
fn normal_days(days: &[u32]) -> Vec<u32> {
    let mut days: Vec<u32> = days.iter().copied().filter(|d| *d < 7).collect();
    days.sort_unstable();
    days.dedup();
    if days.len() == 7 { Vec::new() } else { days }
}

/// Where each run's message goes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ScheduleTarget {
    /// A new chat each run.
    NewChat,
    /// This chat, every run.
    Chat { id: String },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunStatus {
    #[default]
    Never,
    /// Sent (T3: success means started, not finished).
    Succeeded,
    Failed,
    /// Waiting for a usage limit's reset.
    Deferred,
    /// A time-of-day run the app was closed for, skipped.
    Missed,
}

impl RunStatus {
    pub fn label(self) -> &'static str {
        match self {
            RunStatus::Never => "Not run yet",
            RunStatus::Succeeded => "Ran",
            RunStatus::Failed => "Failed",
            RunStatus::Deferred => "Waiting for the usage limit",
            RunStatus::Missed => "Missed while closed",
        }
    }
}

/// Who made a schedule.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedBy {
    /// The chat whose agent made it; `None`: the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    pub id: String,
    pub title: String,
    pub prompt: String,
    pub enabled: bool,
    pub kind: ScheduleKind,
    pub target: ScheduleTarget,
    /// A new chat's provider, model, effort and permissions.
    pub settings: ChatSettings,
    #[serde(default)]
    pub created_by: CreatedBy,
    pub created_at: Millis,
    pub updated_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_run_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run_at: Option<Millis>,
    #[serde(default)]
    pub last_run_status: RunStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run_error: Option<String>,
    /// The chat the last run went to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_chat: Option<String>,
    #[serde(default)]
    pub run_count: u32,
}

impl Schedule {
    /// The chat its runs go to, if one.
    pub fn bound_chat(&self) -> Option<&str> {
        match &self.target {
            ScheduleTarget::Chat { id } => Some(id),
            ScheduleTarget::NewChat => None,
        }
    }

    /// When it runs next from `from`, if enabled (T3's `nextRunAt`).
    pub fn next_after(&self, from: Millis) -> Option<Millis> {
        if self.enabled { next_run(&self.kind, from) } else { None }
    }

    /// Due at `now`.
    pub fn due(&self, now: Millis) -> bool {
        self.enabled && self.next_run_at.is_some_and(|at| at <= now)
    }

    /// The permissions a run uses: the new chat's.
    pub fn mode(&self) -> RuntimeMode {
        self.settings.mode
    }
}

/// When `kind` runs next after `from` (T3's `nextScheduledRunAt`).
pub fn next_run(kind: &ScheduleKind, from: Millis) -> Option<Millis> {
    match kind {
        ScheduleKind::Interval { every_ms } => Some(from + (*every_ms).max(MIN_INTERVAL_MS)),
        // Once: then, if still to come; after it, never.
        ScheduleKind::Once { at } => (*at > from).then_some(*at),
        ScheduleKind::FixedTime { hour, minute, weekdays } => {
            let days = normal_days(weekdays);
            let start = Local.timestamp_millis_opt(from).single()?;
            for offset in 0..=7 {
                let day = start.date_naive() + chrono::Duration::days(offset);
                let Some(at) = day.and_hms_opt(*hour, *minute, 0) else { continue };
                // A time skipped by a clock change runs at the next real one.
                let Some(at) = Local.from_local_datetime(&at).earliest() else { continue };
                if at.timestamp_millis() <= from {
                    continue;
                }
                if !days.is_empty() && !days.contains(&at.weekday().num_days_from_sunday()) {
                    continue;
                }
                return Some(at.timestamp_millis());
            }
            None
        }
    }
}

/// T3's `isMissedFixedTimeRun`: a time-of-day run more than 10 minutes late
/// is skipped (the app was closed), never an interval.
pub fn missed(kind: &ScheduleKind, due: Millis, now: Millis) -> bool {
    matches!(kind, ScheduleKind::FixedTime { .. }) && now - due > MISSED_GRACE_MS
}

/// When a provider at its limit can send again: the reset of a full window,
/// else of any window it reports past `now`, else [`LIMIT_RETRY_MS`] from
/// now. `None`: it isn't limited.
pub fn limited_until(limits: Option<&AccountLimits>, now: Millis) -> Option<Millis> {
    let limits = limits?;
    if limits.level(now) != crate::limits::Level::Reached {
        return None;
    }
    let full = limits.windows.iter().filter(|w| w.used_now(now) >= 100.).filter_map(|w| w.resets_at).filter(|at| *at > now).min();
    let any = limits.windows.iter().filter_map(|w| w.resets_at).filter(|at| *at > now).min();
    Some(full.or(any).unwrap_or(now + LIMIT_RETRY_MS))
}

/// "09:30" or "Tue 09:30" (more than a day away), local.
pub fn when(at: Millis, now: Millis) -> String {
    let Some(time) = Local.timestamp_millis_opt(at).single() else { return String::new() };
    let today = Local.timestamp_millis_opt(now).single().map(|n| n.date_naive());
    if today == Some(time.date_naive()) {
        format!("{:02}:{:02}", time.hour(), time.minute())
    } else if (at - now).abs() < 6 * 86_400_000 {
        format!("{} {:02}:{:02}", WEEKDAYS[time.weekday().num_days_from_sunday() as usize], time.hour(), time.minute())
    } else {
        format!("{} {:02}:{:02}", time.format("%b %-d"), time.hour(), time.minute())
    }
}

/// A local date and time ("2026-11-05", "09:30") as a moment.
pub fn local_moment(date: &str, hour: u32, minute: u32) -> Option<Millis> {
    let day = chrono::NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d").ok()?;
    let at = day.and_hms_opt(hour, minute, 0)?;
    Local.from_local_datetime(&at).earliest().map(|t| t.timestamp_millis())
}

/// Parses "09:30" or "9:30" (T3's `TimeOfDay`).
pub fn parse_time(text: &str) -> Option<(u32, u32)> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60 && text.trim().len() <= 5).then_some((h, m))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::LimitWindow;

    fn local(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> Millis {
        Local.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap().timestamp_millis()
    }

    #[test]
    fn intervals_count_elapsed_time_from_the_last_run() {
        let every = ScheduleKind::Interval { every_ms: 30 * 60_000 };
        assert_eq!(next_run(&every, 1_000), Some(1_000 + 30 * 60_000));
        // Below T3's minute it runs every minute.
        assert_eq!(next_run(&ScheduleKind::Interval { every_ms: 10 }, 0), Some(MIN_INTERVAL_MS));
        assert!(ScheduleKind::Interval { every_ms: 10 }.check().is_err());
        assert_eq!(every.describe(), "Every 30 minutes");
        assert_eq!(ScheduleKind::Interval { every_ms: 2 * 3_600_000 }.describe(), "Every 2 hours");
    }

    #[test]
    fn a_time_of_day_runs_next_on_a_chosen_day() {
        // Wednesday 28 October 2026.
        let wednesday_noon = local(2026, 10, 28, 12, 0);
        let daily = ScheduleKind::FixedTime { hour: 9, minute: 30, weekdays: vec![] };
        assert_eq!(next_run(&daily, wednesday_noon), Some(local(2026, 10, 29, 9, 30)));
        assert_eq!(next_run(&daily, local(2026, 10, 28, 9, 0)), Some(local(2026, 10, 28, 9, 30)));
        // Exactly at the time: the next day's (T3: strictly after).
        assert_eq!(next_run(&daily, local(2026, 10, 28, 9, 30)), Some(local(2026, 10, 29, 9, 30)));
        let mondays = ScheduleKind::FixedTime { hour: 8, minute: 0, weekdays: vec![1] };
        assert_eq!(next_run(&mondays, wednesday_noon), Some(local(2026, 11, 2, 8, 0)));
        assert_eq!(ScheduleKind::FixedTime { hour: 9, minute: 5, weekdays: vec![5, 1, 3] }.describe(), "Mon, Wed, Fri at 09:05");
        assert_eq!(ScheduleKind::FixedTime { hour: 9, minute: 5, weekdays: (0..7).collect() }.describe(), "Daily at 09:05");
        assert!(daily.same_times(&ScheduleKind::FixedTime { hour: 9, minute: 30, weekdays: (0..7).collect() }));
        assert_eq!(parse_time("9:05"), Some((9, 5)));
        assert_eq!(parse_time("24:00"), None);
    }

    #[test]
    fn a_once_run_runs_at_its_moment_and_never_again() {
        let at = local_moment("2026-11-05", 9, 30).unwrap();
        assert_eq!(at, local(2026, 11, 5, 9, 30));
        let once = ScheduleKind::Once { at };
        assert_eq!(next_run(&once, at - 1), Some(at));
        assert_eq!(next_run(&once, at), None);
        assert_eq!(once.describe(), "Once on Nov 5, 2026 at 09:30");
        // Missed while closed, it still runs when the app opens.
        assert!(!missed(&once, at, at + 86_400_000));
        assert!(once.same_times(&ScheduleKind::Once { at }));
        assert_eq!(local_moment("5 Nov", 9, 30), None);
        let json = serde_json::to_value(&once).unwrap();
        assert_eq!(json, serde_json::json!({ "type": "once", "at": at }));
    }

    #[test]
    fn t3s_catch_up_skips_only_late_times_of_day() {
        let due = local(2026, 10, 28, 9, 30);
        let daily = ScheduleKind::FixedTime { hour: 9, minute: 30, weekdays: vec![] };
        assert!(!missed(&daily, due, due + 9 * 60_000));
        assert!(missed(&daily, due, due + 11 * 60_000));
        // An interval always runs once, however late.
        assert!(!missed(&ScheduleKind::Interval { every_ms: MIN_INTERVAL_MS }, due, due + 86_400_000));
    }

    #[test]
    fn a_limited_provider_waits_for_its_full_windows_reset() {
        let now = 1_000_000;
        let mut limits = AccountLimits::default();
        assert_eq!(limited_until(Some(&limits), now), None);
        limits.windows = vec![
            LimitWindow { id: "five_hour".into(), used_percent: 100., minutes: Some(300), resets_at: Some(now + 5_000) },
            LimitWindow { id: "seven_day".into(), used_percent: 40., minutes: Some(10_080), resets_at: Some(now + 90_000) },
        ];
        assert_eq!(limited_until(Some(&limits), now), Some(now + 5_000));
        // Reached with no full window: the soonest reset.
        limits.windows[0].used_percent = 50.;
        limits.reached = true;
        limits.checked_at = now - 1;
        assert_eq!(limited_until(Some(&limits), now), Some(now + 5_000));
        limits.windows.clear();
        assert_eq!(limited_until(Some(&limits), now), Some(now + LIMIT_RETRY_MS));
        assert_eq!(limited_until(None, now), None);
    }
}
