//! The Usage page's model (T3 Code's Usage at upstream 67eebaca2, behaviour
//! only; docs/native-chat.md, November 5, 2026): token records read from
//! the CLIs' own transcripts (`claude`, `codex`), priced from LiteLLM's
//! public table with the user's overrides (`pricing`), counted into
//! buckets by day or hour, provider and model (`aggregate`), and summed
//! for the page (`report`). No IO here: `chat_runtime::usage` finds and
//! reads the files, keeps the scan cache and fetches the prices.

pub mod aggregate;
pub mod claude;
pub mod codex;
pub mod pricing;
pub mod report;

use serde::{Deserialize, Serialize};

/// The two providers whose transcripts are read (T3's `UsageProviderKind`, ours).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Codex,
    Claude,
}

impl Provider {
    /// T3's order (`PROVIDER_ORDER`).
    pub const ALL: [Provider; 2] = [Provider::Codex, Provider::Claude];

    /// T3's labels (`PROVIDER_PRESENTATION`).
    pub fn label(self) -> &'static str {
        match self {
            Provider::Codex => "Codex",
            Provider::Claude => "Claude Code",
        }
    }

    pub fn id(self) -> crate::ProviderId {
        match self {
            Provider::Codex => crate::ProviderId::Codex,
            Provider::Claude => crate::ProviderId::Claude,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Provider::Codex => "codex",
            Provider::Claude => "claude",
        }
    }

    pub fn from_key(key: &str) -> Option<Provider> {
        match key {
            "codex" => Some(Provider::Codex),
            "claude" => Some(Provider::Claude),
            _ => None,
        }
    }
}

/// The tier a request was billed at (T3's `UsageSpeed`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Speed {
    #[default]
    Standard,
    Fast,
    Ultrafast,
}

/// Token counts (T3's `UsageTokenTotals`): input is uncached + cache reads +
/// cache writes; reasoning is already inside output.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Totals {
    pub uncached_input: i64,
    pub cached_input: i64,
    pub cache_creation: i64,
    pub output: i64,
    pub reasoning: i64,
}

impl Totals {
    /// T3's `totalTokens`: reasoning isn't added again.
    pub fn total(&self) -> i64 {
        self.uncached_input + self.cached_input + self.cache_creation + self.output
    }

    pub fn add(&mut self, other: &Totals) {
        self.uncached_input += other.uncached_input;
        self.cached_input += other.cached_input;
        self.cache_creation += other.cache_creation;
        self.output += other.output;
        self.reasoning += other.reasoning;
    }
}

/// One billed request (T3's `UsageRecord`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageRecord {
    pub provider: Provider,
    pub timestamp_ms: i64,
    pub model: String,
    pub session_id: String,
    pub totals: Totals,
    /// What the transcript says it cost, if it says (Claude's `costUSD`).
    pub reported_cost_usd: Option<f64>,
    pub speed: Speed,
    /// Records with the same key are one request (Claude repeats a message's
    /// usage on every content block); `None`: always counted.
    pub dedupe_key: Option<String>,
}

/// A positive whole number of tokens, else 0 (T3's `tokenCount`).
pub fn token_count(value: Option<&serde_json::Value>) -> i64 {
    match value.and_then(serde_json::Value::as_f64) {
        Some(n) if n.is_finite() && n > 0. => n.trunc() as i64,
        _ => 0,
    }
}

/// An RFC 3339 timestamp in milliseconds (T3's `parseTimestampMs`).
pub fn timestamp_ms(value: Option<&serde_json::Value>) -> Option<i64> {
    let text = value?.as_str()?;
    chrono::DateTime::parse_from_rfc3339(text).ok().map(|t| t.timestamp_millis())
}

// ---- figures as T3 writes them (`usageFormat.ts`) ----

/// "$1,234.56" (`formatUsd`, en-US currency).
pub fn usd(value: f64) -> String {
    let negative = value < 0.;
    let cents = (value.abs() * 100.).round() as i64;
    let (whole, frac) = (cents / 100, cents % 100);
    let digits = whole.to_string();
    let mut grouped = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    format!("{}${grouped}.{frac:02}", if negative { "-" } else { "" })
}

/// "12.3K", "4.5M", "950" (`formatTokens`).
pub fn tokens(value: f64) -> String {
    let abs = value.abs();
    let trim = |v: f64| {
        let digits = if v.abs() >= 100. {
            0
        } else if v.abs() >= 10. {
            1
        } else {
            2
        };
        let text = format!("{v:.digits$}");
        if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_owned() } else { text }
    };
    if abs >= 1e12 {
        format!("{}T", trim(value / 1e12))
    } else if abs >= 1e9 {
        format!("{}B", trim(value / 1e9))
    } else if abs >= 1e6 {
        format!("{}M", trim(value / 1e6))
    } else if abs >= 1e3 {
        format!("{}K", trim(value / 1e3))
    } else {
        count(value)
    }
}

/// "1,234" (`formatCount`).
pub fn count(value: f64) -> String {
    let digits = (value.round() as i64).abs().to_string();
    let mut grouped = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    if value < 0. { format!("-{grouped}") } else { grouped }
}

/// "12.5%", "<0.1%" (`formatPercent`, one digit).
pub fn percent(share: f64) -> String {
    let percent = share * 100.;
    if percent > 0. && percent < 0.1 {
        return "<0.1%".into();
    }
    format!("{percent:.1}%")
}

/// "Nov 5" (`formatDayShort`).
pub fn day_short(day: &str) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let parts: Vec<u32> = day.split('-').filter_map(|p| p.parse().ok()).collect();
    match parts.as_slice() {
        [_, month, d] if (1..=12).contains(month) => format!("{} {d}", MONTHS[*month as usize - 1]),
        _ => day.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_read_as_t3_writes_them() {
        assert_eq!((usd(1234.567), usd(0.004), usd(-2.5)), ("$1,234.57".into(), "$0.00".into(), "-$2.50".into()));
        assert_eq!(
            (tokens(12_345.), tokens(4_500_000.), tokens(950.), tokens(123_456_789.)),
            ("12.3K".into(), "4.5M".into(), "950".into(), "123M".into())
        );
        assert_eq!((tokens(1_000_000.), tokens(2_000_000_000.)), ("1M".into(), "2B".into()));
        assert_eq!((percent(0.125), percent(0.0004), percent(0.)), ("12.5%".into(), "<0.1%".into(), "0.0%".into()));
        assert_eq!((count(1_234_567.), day_short("2026-11-05")), ("1,234,567".into(), "Nov 5".into()));
    }
}
