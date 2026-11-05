//! Token use per chat and per day (features audit P2 24, after T3 Code's
//! Usage page at 67eebaca2; behaviour only). Each finished reply adds what
//! its provider reported spending to its chat, under the local day
//! (`ThreadMeta::extra.usageDays`, journaled with the chat): Codex's
//! thread total grows by the reply's tokens (`tokenUsage.total`), and
//! Claude's `result` counts every request of the reply (`modelUsage`:
//! input, cache reads and writes, output) with its cost at API prices
//! (`total_cost_usd`; a subscription isn't billed by it). Replies from
//! before November 4, 2026 weren't counted.

use crate::types::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const KEY: &str = "usageDays";

/// One chat's use on one day.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayUse {
    pub tokens: i64,
    pub replies: u32,
    /// At API prices, where the provider says (Claude).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
}

impl DayUse {
    fn add(&mut self, other: DayUse) {
        self.tokens += other.tokens;
        self.replies += other.replies;
        self.cost_usd = match (self.cost_usd, other.cost_usd) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(0.) + b.unwrap_or(0.)),
        };
    }
}

impl ThreadMeta {
    /// Use by local day ("2026-11-04").
    pub fn usage_days(&self) -> BTreeMap<String, DayUse> {
        self.extra.get(KEY).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
    }

    /// Adds a reply's use to `day`.
    pub fn add_usage(&mut self, day: &str, tokens: i64, cost_usd: Option<f64>) {
        let mut days = self.usage_days();
        days.entry(day.to_owned()).or_default().add(DayUse { tokens, replies: 1, cost_usd });
        if let Ok(value) = serde_json::to_value(&days) {
            self.extra.insert(KEY.into(), value);
        }
    }
}

/// The local day of a moment ("2026-11-04").
pub fn day_of(at: Millis) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_millis_opt(at).single().map(|t| t.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

/// One chat's line in the report.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatUse {
    pub id: String,
    pub title: String,
    pub provider: ProviderId,
    pub total: DayUse,
    /// Its context now, of its window.
    pub context: Option<(i64, Option<i64>)>,
}

/// The Usage page: days, newest first, and chats by tokens.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UsageReport {
    pub days: Vec<(String, DayUse)>,
    pub chats: Vec<ChatUse>,
    /// Chats read.
    pub read: usize,
}

impl UsageReport {
    /// Sums chats' metas (agents' chats count in their own right).
    pub fn of<'a>(metas: impl IntoIterator<Item = &'a ThreadMeta>) -> UsageReport {
        let mut days: BTreeMap<String, DayUse> = BTreeMap::new();
        let mut chats = Vec::new();
        let mut read = 0;
        for meta in metas {
            read += 1;
            let mut total = DayUse::default();
            for (day, used) in meta.usage_days() {
                days.entry(day).or_default().add(used);
                total.add(used);
            }
            if total.replies > 0 {
                chats.push(ChatUse { id: meta.id.clone(), title: meta.title.clone(), provider: meta.settings.provider(), total, context: meta.usage.as_ref().map(|u| (u.used, u.max)) });
            }
        }
        chats.sort_by(|a, b| b.total.tokens.cmp(&a.total.tokens).then(a.title.cmp(&b.title)));
        UsageReport { days: days.into_iter().rev().collect(), chats, read }
    }

    pub fn total(&self) -> DayUse {
        let mut total = DayUse::default();
        for (_, used) in &self.days {
            total.add(*used);
        }
        total
    }
}

/// "1.2M", "48k", "950".
pub fn tokens(count: i64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.).replace(".0M", "M")
    } else if count >= 1000 {
        format!("{}k", (count as f64 / 1000.).round() as i64)
    } else {
        count.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(id: &str) -> ThreadMeta {
        serde_json::from_value(serde_json::json!({ "id": id, "vault": "/v", "title": id, "createdAt": 1, "updatedAt": 1, "settings": { "mode": "approval-required" }, "status": "idle" })).unwrap()
    }

    #[test]
    fn replies_add_up_by_day_and_by_chat() {
        let mut a = meta("a");
        a.add_usage("2026-11-03", 10_000, None);
        a.add_usage("2026-11-04", 5_000, Some(0.5));
        a.add_usage("2026-11-04", 1_000, Some(0.25));
        let mut b = meta("b");
        b.add_usage("2026-11-04", 40_000, None);
        let quiet = meta("c");
        let report = UsageReport::of([&a, &b, &quiet]);
        assert_eq!(report.days[0], ("2026-11-04".into(), DayUse { tokens: 46_000, replies: 3, cost_usd: Some(0.75) }));
        assert_eq!(report.days[1].1.tokens, 10_000);
        assert_eq!(report.chats.iter().map(|c| (c.id.as_str(), c.total.tokens)).collect::<Vec<_>>(), [("b", 40_000), ("a", 16_000)]);
        assert_eq!((report.read, report.total().tokens), (3, 56_000));
        assert_eq!((tokens(1_250_000), tokens(48_400), tokens(950)), ("1.2M".into(), "48k".into(), "950".into()));
    }
}
