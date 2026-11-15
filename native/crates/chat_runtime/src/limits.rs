//! Live usage limits from the CLIs (T3 Code's `claudeUsageLimits.ts`,
//! `codexUsageLimits.ts`, `ClaudeAdapterV2.ts`'s `rate_limit_event`
//! handling and `CodexAdapterV2.ts`'s `account/rateLimits/updated`, at
//! `125b619`, with the stale-limit fix `c3f5e363e`; behaviour only).
//!
//! Shapes, as the installed CLIs declare them (October 28, 2026):
//! - **Claude Code 2.1.311** (Agent SDK 0.3.286, `SDKRateLimitEvent`):
//!   `{"type":"rate_limit_event","rate_limit_info":{"status":"allowed"|"allowed_warning"|"rejected",
//!   "resetsAt":<s>,"rateLimitType":"five_hour"|"seven_day"|"seven_day_opus"|"seven_day_sonnet"|
//!   "seven_day_overage_included"|"overage","utilization":<0–1>,"overageStatus":…,"isUsingOverage":…,
//!   "overageInUse":…,"surpassedThreshold":…}}`. A blocked reply's assistant message also carries
//!   `"error":"rate_limit"` (and, undeclared, `api_error_params.rate_limit_info`).
//! - **codex-cli 0.164.0** (`codex app-server generate-ts --experimental`):
//!   `account/rateLimits/updated` `{"rateLimits":{"limitId","limitName","primary":{"usedPercent",
//!   "windowDurationMins","resetsAt":<s>}|null,"secondary":…,"credits","individualLimit",
//!   "spendControlReached","planType","rateLimitReachedType"}}`, sparse (a null doesn't clear);
//!   a turn's `error` notification `{"error":{"message","codexErrorInfo":"usageLimitExceeded"|
//!   "rateLimitExceeded"|{"responseTooManyFailedAttempts":{"httpStatusCode":429}}|…,
//!   "additionalDetails"},"willRetry",…}`.

use chat_model::Millis;
use chat_model::limits::{LimitReport, LimitWindow};
use serde_json::Value;

const SESSION_MINS: i64 = 5 * 60;

pub fn now_ms() -> Millis {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as Millis).unwrap_or(0)
}
const WEEK_MINS: i64 = 7 * 24 * 60;
const MONTH_MINS: i64 = 30 * 24 * 60;

fn seconds_to_ms(value: Option<&Value>) -> Option<Millis> {
    let s = value?.as_f64()?;
    (s.is_finite() && s > 0. && s < 8.64e12).then(|| (s * 1000.) as Millis)
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

/// Claude's `rate_limit_info`: its window (when it carries a utilization),
/// whether it warns, and whether it's reached.
pub fn claude_report(info: &Value) -> LimitReport {
    let status = text(info, "status");
    let mut report =
        LimitReport { warning: status.map(|s| s == "allowed_warning"), reached: Some(claude_blocked(info)), ..Default::default() };
    if let (Some(kind), Some(utilization)) = (text(info, "rateLimitType"), info.get("utilization").and_then(Value::as_f64)) {
        let minutes = match kind {
            "five_hour" => Some(SESSION_MINS),
            "overage" => None,
            _ => Some(WEEK_MINS),
        };
        report.windows.push(LimitWindow {
            id: kind.to_owned(),
            used_percent: (utilization * 100.).clamp(0., 100.),
            minutes,
            resets_at: seconds_to_ms(info.get("resetsAt")),
        });
    }
    report
}

/// A rejected request that overage didn't cover (T3's `blocked`).
pub fn claude_blocked(info: &Value) -> bool {
    let overage = matches!(text(info, "overageStatus"), Some("allowed" | "allowed_warning"))
        || info.get("isUsingOverage") == Some(&Value::Bool(true))
        || info.get("overageInUse") == Some(&Value::Bool(true));
    text(info, "status") == Some("rejected") && !overage
}

/// What the turn's notice says (T3's `describeClaudeUsageLimit`, our words).
pub fn claude_message(info: &Value, now: Millis) -> String {
    let label = match text(info, "rateLimitType") {
        Some("five_hour") => "5-hour ",
        Some("seven_day") => "weekly ",
        Some("seven_day_opus") => "weekly Opus ",
        Some("seven_day_sonnet") => "weekly Sonnet ",
        Some("overage") => "extra usage ",
        _ => "",
    };
    match seconds_to_ms(info.get("resetsAt")).filter(|at| *at > now) {
        Some(at) => format!("Claude’s {label}usage limit was reached. It resets in {}.", chat_model::limits::wait(at - now)),
        None => format!("Claude’s {label}usage limit was reached."),
    }
}

pub fn claude_resets_at(info: &Value) -> Option<Millis> {
    seconds_to_ms(info.get("resetsAt"))
}

/// A Claude API 429 behind a gateway: "(reset after 1h2m3s)" (T3's `gatewayLimit`).
pub fn reset_after(text: &str, now: Millis) -> Option<Millis> {
    let at = text.find("reset after ")? + "reset after ".len();
    let rest = &text[at..];
    let end = rest.find(')').unwrap_or(rest.len());
    let mut seconds = 0i64;
    let mut number = String::new();
    for c in rest[..end].chars() {
        match c {
            '0'..='9' => number.push(c),
            'h' | 'm' | 's' => {
                let n: i64 = number.parse().ok()?;
                seconds += n * match c {
                    'h' => 3600,
                    'm' => 60,
                    _ => 1,
                };
                number.clear();
            }
            ' ' => {}
            _ => return None,
        }
    }
    (seconds > 0).then_some(now + seconds * 1000)
}

/// Codex's sparse snapshot, merged into the last one (nulls don't clear).
pub fn codex_merge(previous: Option<&Value>, update: &Value) -> Value {
    let mut merged = previous.cloned().unwrap_or_else(|| Value::Object(Default::default()));
    if let (Some(into), Some(from)) = (merged.as_object_mut(), update.as_object()) {
        for (key, value) in from {
            if !value.is_null() {
                into.insert(key.clone(), value.clone());
            }
        }
    }
    merged
}

/// Codex's windows (`primary`, `secondary`, the monthly credit limit); a
/// model-specific limit (another `limitId`) isn't the account's.
pub fn codex_windows(snapshot: &Value) -> Vec<LimitWindow> {
    if text(snapshot, "limitId").is_some_and(|id| id != "codex") {
        return Vec::new();
    }
    let monthly_plan = matches!(text(snapshot, "planType"), Some("free" | "go"));
    let mut windows = Vec::new();
    for (id, fallback) in [("primary", if monthly_plan { MONTH_MINS } else { SESSION_MINS }), ("secondary", WEEK_MINS)] {
        let Some(window) = snapshot.get(id).filter(|w| w.is_object()) else { continue };
        let Some(used) = window.get("usedPercent").and_then(Value::as_f64).filter(|u| u.is_finite()) else { continue };
        let minutes = window.get("windowDurationMins").and_then(Value::as_i64).unwrap_or(fallback);
        windows.push(LimitWindow {
            id: id.into(),
            used_percent: used.clamp(0., 100.),
            minutes: Some(minutes),
            resets_at: seconds_to_ms(window.get("resetsAt")),
        });
    }
    if let Some(individual) = snapshot.get("individualLimit").filter(|w| w.is_object())
        && let Some(remaining) = individual.get("remainingPercent").and_then(Value::as_f64)
    {
        windows.push(LimitWindow {
            id: "individual".into(),
            used_percent: (100. - remaining).clamp(0., 100.),
            minutes: Some(MONTH_MINS),
            resets_at: seconds_to_ms(individual.get("resetsAt")),
        });
    }
    windows
}

/// A Codex update as a report: only the windows that changed since the
/// session's last snapshot (T3 `c3f5e363e`: token ticks repeat limits the
/// session cached, which may predate a reset or a fresher reading).
pub fn codex_report(update: &Value, previous: Option<&Value>) -> Option<LimitReport> {
    let before = previous.map(codex_windows).unwrap_or_default();
    let windows: Vec<LimitWindow> =
        codex_windows(update).into_iter().filter(|w| before.iter().find(|b| b.id == w.id).is_none_or(|b| b != w)).collect();
    let reached = match update.get("rateLimitReachedType") {
        Some(Value::Null) | None => (update.get("spendControlReached") == Some(&Value::Bool(true))).then_some(true),
        Some(_) => Some(true),
    };
    let plan = text(update, "planType").map(str::to_owned);
    (!windows.is_empty() || reached.is_some()).then_some(LimitReport { windows, warning: None, reached, plan })
}

/// When Codex's reached limit resets: the latest reset among full windows
/// (T3's `codexUsageLimitResetAt`); none when one of them doesn't say.
pub fn codex_resets_at(snapshot: Option<&Value>) -> Option<Millis> {
    let full: Vec<LimitWindow> = codex_windows(snapshot?).into_iter().filter(|w| w.used_percent >= 100.).collect();
    if full.is_empty() || full.iter().any(|w| w.resets_at.is_none()) {
        return None;
    }
    full.iter().filter_map(|w| w.resets_at).max()
}

/// Whether a turn error is a usage limit (T3's `codexUsageLimitError`).
pub fn codex_limit_error(error: &Value) -> bool {
    match error.get("codexErrorInfo") {
        Some(Value::String(code)) => code == "usageLimitExceeded" || code == "rateLimitExceeded",
        Some(Value::Object(info)) => {
            info.get("responseTooManyFailedAttempts").and_then(|r| r.get("httpStatusCode")).and_then(Value::as_i64) == Some(429)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn claude_events_become_windows_warnings_and_stops() {
        let info = json!({ "status": "allowed_warning", "rateLimitType": "five_hour", "utilization": 0.83, "resetsAt": 1_800_000_000, "surpassedThreshold": 0.8 });
        let report = claude_report(&info);
        assert_eq!(report.warning, Some(true));
        assert_eq!(report.reached, Some(false));
        assert_eq!(
            report.windows,
            [LimitWindow { id: "five_hour".into(), used_percent: 83., minutes: Some(300), resets_at: Some(1_800_000_000_000) }]
        );
        // T3's fixtures: a bare "allowed" has no window.
        assert!(claude_report(&json!({ "status": "allowed" })).windows.is_empty());
        let rejected = json!({ "status": "rejected", "rateLimitType": "seven_day", "resetsAt": 1_800_007_200 });
        assert!(claude_blocked(&rejected));
        assert!(!claude_blocked(&json!({ "status": "rejected", "overageStatus": "allowed" })));
        assert_eq!(claude_message(&rejected, 1_800_000_000_000), "Claude’s weekly usage limit was reached. It resets in 2h.");
        assert_eq!(reset_after("API Error: 503 [x] [429]: {…} (reset after 1h2m3s)", 0), Some(3_723_000));
    }

    #[test]
    fn codex_updates_merge_and_only_changed_windows_are_reported() {
        let first = json!({ "limitId": "codex", "primary": { "usedPercent": 40, "windowDurationMins": 300, "resetsAt": 1_800_000_000 }, "secondary": { "usedPercent": 10, "windowDurationMins": 10080, "resetsAt": 1_800_500_000 }, "planType": "plus", "rateLimitReachedType": null });
        let report = codex_report(&first, None).unwrap();
        assert_eq!(report.windows.len(), 2);
        assert_eq!(report.plan.as_deref(), Some("plus"));
        // A token tick repeating the cached limits reports nothing (T3 c3f5e363e).
        assert_eq!(codex_report(&first, Some(&first)), None);
        // Sparse: a null secondary keeps the last one.
        let tick = json!({ "limitId": "codex", "primary": { "usedPercent": 100, "windowDurationMins": 300, "resetsAt": 1_800_000_000 }, "secondary": null, "rateLimitReachedType": "primary" });
        let merged = codex_merge(Some(&first), &tick);
        let report = codex_report(&merged, Some(&first)).unwrap();
        assert_eq!(report.windows.iter().map(|w| (w.id.as_str(), w.used_percent)).collect::<Vec<_>>(), [("primary", 100.)]);
        assert_eq!(report.reached, Some(true));
        assert_eq!(codex_resets_at(Some(&merged)), Some(1_800_000_000_000));
        // T3's fixture: an empty update.
        let empty = json!({ "limitId": "codex", "limitName": null, "primary": null, "secondary": null, "credits": null, "individualLimit": null, "spendControlReached": null, "planType": null, "rateLimitReachedType": null });
        assert_eq!(codex_report(&empty, None), None);
        assert!(codex_windows(&json!({ "limitId": "gpt-6-luna", "primary": { "usedPercent": 5 } })).is_empty());
        assert!(codex_limit_error(&json!({ "message": "x", "codexErrorInfo": "usageLimitExceeded" })));
        assert!(codex_limit_error(&json!({ "codexErrorInfo": { "responseTooManyFailedAttempts": { "httpStatusCode": 429 } } })));
        assert!(!codex_limit_error(&json!({ "codexErrorInfo": "contextWindowExceeded" })));
    }
}
