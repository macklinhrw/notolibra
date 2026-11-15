//! Usage limits (T3 Code's live rate limits, `claudeUsageLimits.ts`,
//! `codexUsageLimits.ts`, `usageLimits.ts`, and its usage-limit recovery,
//! `UsageLimitRecoveryWorker.ts`, `UsageLimitRecoveryBanner.tsx`, at
//! `125b619`; behaviour only, nothing copied).
//!
//! - **Live limits.** Each provider reports its account's windows as it
//!   works: Claude's `rate_limit_event` (one window per event: `five_hour`,
//!   `seven_day`, …, `utilization` 0–1, `resetsAt` in seconds), Codex's
//!   `account/rateLimits/updated` (a sparse snapshot: `primary`,
//!   `secondary`, `usedPercent`, `resetsAt` in seconds). Drivers turn them
//!   into a [`LimitReport`]; the engine merges reports per provider
//!   ([`AccountLimits`]), and /usage's reading replaces them.
//! - **Warning.** A window at [`WARN_PERCENT`] or more, or Claude's own
//!   `allowed_warning`, warns; a window at 100% or a rejected request is
//!   reached.
//! - **A turn stopped by a limit** records a [`UsageLimitStop`] on the chat
//!   (stored with it, so a schedule survives a restart): when the limit
//!   resets, and whether to resume then ("Continue where you left off.",
//!   T3's words) and whether the chat is snoozed (settled) until then.

use crate::types::{Millis, ProviderId, ThreadMeta, UsageLimits};
use serde::{Deserialize, Serialize};

/// A window this full warns (T3 shows bars only; Claude warns by itself
/// near its limits; our line, recorded in docs/native-chat.md).
pub const WARN_PERCENT: f64 = 80.;
/// What an automatic resume sends (T3's `limitRecoveryCommand`).
pub const RESUME_TEXT: &str = "Continue where you left off.";
/// Where the stop is kept in the chat's meta (`ThreadMeta::extra`).
const KEY: &str = "usageLimit";

/// One rate-limit window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitWindow {
    /// The provider's name for it: `five_hour`, `seven_day`, `primary`, …
    pub id: String,
    pub used_percent: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<Millis>,
}

impl LimitWindow {
    /// "5-hour limit", "Weekly limit", "Weekly Opus limit".
    pub fn label(&self) -> String {
        let scoped = |model: &str| format!("Weekly {model} limit");
        match self.id.as_str() {
            "seven_day_opus" => return scoped("Opus"),
            "seven_day_sonnet" => return scoped("Sonnet"),
            "seven_day_overage_included" => return scoped("model"),
            "overage" => return "Extra usage".into(),
            _ => {}
        }
        match self.minutes {
            Some(10_080) => "Weekly limit".into(),
            Some(m) if m >= 28 * 24 * 60 => "Monthly limit".into(),
            Some(m) if m > 0 && m < 24 * 60 => format!("{}-hour limit", (m as f64 / 60.).round()),
            Some(m) if m > 0 => format!("{}-day limit", (m as f64 / (24. * 60.)).round()),
            _ => "Usage limit".into(),
        }
    }

    /// Used share now: a window whose reset has passed is empty again.
    pub fn used_now(&self, now: Millis) -> f64 {
        if self.resets_at.is_some_and(|at| at <= now) { 0. } else { self.used_percent.clamp(0., 100.) }
    }
}

/// What a driver reports: some windows (others keep their last reading).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LimitReport {
    pub windows: Vec<LimitWindow>,
    /// Claude: `allowed_warning` (`Some(true)`) or `allowed` (`Some(false)`).
    pub warning: Option<bool>,
    /// The account can't send now (Claude `rejected`; Codex `rateLimitReachedType`).
    pub reached: Option<bool>,
    pub plan: Option<String>,
}

/// An account's limits as last read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AccountLimits {
    pub windows: Vec<LimitWindow>,
    pub warning: bool,
    pub reached: bool,
    pub plan: Option<String>,
    pub checked_at: Millis,
    /// Codex's banked reset credits, as last read.
    pub reset_credits: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Fine,
    Warning,
    Reached,
}

impl AccountLimits {
    /// A report merged in: its windows replace theirs by id.
    pub fn merge(&mut self, report: &LimitReport, now: Millis) {
        for window in &report.windows {
            match self.windows.iter_mut().find(|w| w.id == window.id) {
                Some(existing) => *existing = window.clone(),
                None => self.windows.push(window.clone()),
            }
        }
        self.windows.sort_by_key(|w| (w.minutes.unwrap_or(i64::MAX), w.id.clone()));
        if let Some(warning) = report.warning {
            self.warning = warning;
        }
        if let Some(reached) = report.reached {
            self.reached = reached;
        }
        if report.plan.is_some() {
            self.plan = report.plan.clone();
        }
        self.checked_at = now;
    }

    /// /usage's reading: the whole picture, replacing what streamed in.
    pub fn from_probe(limits: &UsageLimits, provider: ProviderId) -> AccountLimits {
        let windows = limits
            .windows
            .iter()
            .enumerate()
            .map(|(i, w)| LimitWindow {
                id: probe_id(provider, i, w.minutes),
                used_percent: w.used_percent,
                minutes: w.minutes,
                resets_at: w.resets_at,
            })
            .collect();
        AccountLimits {
            windows,
            warning: false,
            reached: limits.reached,
            plan: limits.plan.clone(),
            checked_at: limits.checked_at,
            reset_credits: limits.reset_credits,
        }
    }

    /// The fullest window now.
    pub fn fullest(&self, now: Millis) -> Option<&LimitWindow> {
        self.windows.iter().max_by(|a, b| a.used_now(now).total_cmp(&b.used_now(now)))
    }

    pub fn level(&self, now: Millis) -> Level {
        let used = self.fullest(now).map_or(0., |w| w.used_now(now));
        // A flag read before a window reset is stale.
        let reset_since = self.windows.iter().any(|w| w.resets_at.is_some_and(|at| at > self.checked_at && at <= now));
        if (self.reached && !reset_since) || used >= 100. {
            Level::Reached
        } else if used >= WARN_PERCENT || (self.warning && !reset_since) {
            Level::Warning
        } else {
            Level::Fine
        }
    }
}

/// The id a probed window gets, so streamed updates replace it.
fn probe_id(provider: ProviderId, index: usize, minutes: Option<i64>) -> String {
    match (provider, minutes) {
        (ProviderId::Claude, Some(300)) => "five_hour".into(),
        (ProviderId::Claude, Some(10_080)) => "seven_day".into(),
        (ProviderId::Codex, _) if index == 0 => "primary".into(),
        (ProviderId::Codex, _) if index == 1 => "secondary".into(),
        _ => format!("window-{index}"),
    }
}

/// How long after its reset a resume still goes out (T3's `MAX_OVERDUE_ARM_MS`).
pub const MAX_OVERDUE_RESUME_MS: Millis = 24 * 60 * 60_000;

/// A chat whose turn a usage limit stopped.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageLimitStop {
    /// When the limit resets, if the provider said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<Millis>,
    /// When the turn was stopped.
    pub at: Millis,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<String>,
    /// Resume at reset: send [`RESUME_TEXT`] then.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resume: bool,
    /// Snoozed (settled) until reset.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub snooze: bool,
}

impl UsageLimitStop {
    /// Resume and snooze can be scheduled: the reset is known and was
    /// after the stop (T3: an already-expired window reported with a fresh
    /// failure can't start a retry loop).
    pub fn schedulable(&self) -> bool {
        self.resets_at.is_some_and(|at| at > self.at)
    }

    /// Something should happen at reset, and the reset has passed.
    pub fn due(&self, now: Millis) -> bool {
        (self.resume || self.snooze) && self.resets_at.is_some_and(|at| at <= now)
    }

    /// The reset passed more than [`MAX_OVERDUE_RESUME_MS`] ago (the app
    /// was closed meanwhile): too late to carry on by itself (T3
    /// `63b0e3d82`); a snoozed chat still wakes.
    pub fn overdue(&self, now: Millis) -> bool {
        self.resets_at.is_some_and(|at| now - at > MAX_OVERDUE_RESUME_MS)
    }
}

impl ThreadMeta {
    pub fn usage_limit(&self) -> Option<UsageLimitStop> {
        self.extra.get(KEY).and_then(|v| serde_json::from_value(v.clone()).ok())
    }

    pub fn set_usage_limit(&mut self, stop: Option<UsageLimitStop>) {
        match stop.and_then(|s| serde_json::to_value(s).ok()) {
            Some(value) => {
                self.extra.insert(KEY.into(), value);
            }
            None => {
                self.extra.remove(KEY);
            }
        }
    }
}

/// "2h 5m", "45m", "3d 4h" (T3's `formatDuration`).
pub fn wait(ms: Millis) -> String {
    let minutes = (ms.max(0) as f64 / 60_000.).ceil() as i64;
    let (days, hours, mins) = (minutes / (24 * 60), (minutes / 60) % 24, minutes % 60);
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        if mins == 0 { format!("{hours}h") } else { format!("{hours}h {mins}m") }
    } else {
        format!("{mins}m")
    }
}

/// "Resets in 2h 5m" (or "Resets now").
pub fn resets_in(at: Millis, now: Millis) -> String {
    if at <= now { "Resets now".into() } else { format!("Resets in {}", wait(at - now)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: &str, used: f64, minutes: i64, resets: Millis) -> LimitWindow {
        LimitWindow { id: id.into(), used_percent: used, minutes: Some(minutes), resets_at: Some(resets) }
    }

    #[test]
    fn reports_merge_by_window_and_levels_follow_the_fullest() {
        let mut limits = AccountLimits::default();
        limits.merge(&LimitReport { windows: vec![window("seven_day", 40., 10_080, 9_000)], ..Default::default() }, 1);
        limits.merge(&LimitReport { windows: vec![window("five_hour", 50., 300, 5_000)], warning: Some(false), ..Default::default() }, 2);
        assert_eq!(limits.windows.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), ["five_hour", "seven_day"]);
        assert_eq!(limits.level(100), Level::Fine);
        limits.merge(&LimitReport { windows: vec![window("five_hour", 85., 300, 5_000)], ..Default::default() }, 3);
        assert_eq!(limits.level(100), Level::Warning);
        assert_eq!(limits.windows.len(), 2);
        limits.merge(&LimitReport { windows: vec![window("five_hour", 100., 300, 5_000)], reached: Some(true), ..Default::default() }, 4);
        assert_eq!(limits.level(100), Level::Reached);
        // Past its reset the window is empty again; the weekly one decides.
        assert_eq!(limits.level(6_000), Level::Fine);
        assert_eq!(limits.windows[0].label(), "5-hour limit");
        assert_eq!(limits.windows[1].label(), "Weekly limit");
        // Claude's own warning warns.
        let mut warned = AccountLimits::default();
        warned.merge(&LimitReport { warning: Some(true), ..Default::default() }, 1);
        assert_eq!(warned.level(2), Level::Warning);
    }

    #[test]
    fn a_stop_is_kept_in_the_meta_and_schedulable_only_with_a_later_reset() {
        let mut meta: ThreadMeta = serde_json::from_value(serde_json::json!({ "id": "t", "vault": "/v", "title": "T", "createdAt": 1, "updatedAt": 1, "settings": { "mode": "full-access" }, "status": "idle" })).unwrap();
        let stop = UsageLimitStop {
            resets_at: Some(5_000),
            at: 1_000,
            message: "limit".into(),
            turn: Some("turn-1".into()),
            resume: true,
            snooze: false,
        };
        meta.set_usage_limit(Some(stop.clone()));
        let stored: ThreadMeta = serde_json::from_value(serde_json::to_value(&meta).unwrap()).unwrap();
        assert_eq!(stored.usage_limit(), Some(stop.clone()));
        assert!(stop.schedulable() && !stop.due(4_999) && stop.due(5_000));
        assert!(!UsageLimitStop { resets_at: Some(900), ..stop.clone() }.schedulable());
        assert!(!UsageLimitStop { resets_at: None, ..stop }.schedulable());
        meta.set_usage_limit(None);
        assert_eq!(meta.usage_limit(), None);
        assert_eq!(wait(2 * 3_600_000 + 5 * 60_000), "2h 5m");
        assert_eq!(wait(45 * 60_000 - 10), "45m");
        assert_eq!(wait(3 * 86_400_000 + 4 * 3_600_000), "3d 4h");
    }
}
