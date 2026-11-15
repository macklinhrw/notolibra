//! What the page shows, summed from buckets (T3's `usageMerge.ts` for one
//! Mac, `usageBreakdown.ts`, `usageFormat.ts`'s window and the limit pace
//! from `usageLimits.ts`). Hidden providers and the model dialog's model
//! filter the buckets before summing.

use super::aggregate::{Bucket, HOUR_MS};
use super::pricing::{Categories, CostSource};
use super::*;
use crate::limits::LimitWindow;
use std::collections::{HashMap, HashSet};

/// The page's periods (T3's `WINDOW_OPTIONS`): past 24 hours by hour, or days.
pub const PERIODS: [u16; 4] = [1, 7, 30, 90];

pub fn period_label(days: u16) -> &'static str {
    match days {
        1 => "Past 24h",
        7 => "7 days",
        30 => "30 days",
        _ => "90 days",
    }
}

/// A window to read (`makeWindow`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    pub days: u16,
    pub since_day: String,
    pub until_day: String,
    /// `[since, until)` for the past 24 hours, to the minute.
    pub hours: Option<(i64, i64)>,
}

impl Window {
    pub fn new(days: u16, now_ms: i64, day_of: &dyn Fn(i64) -> String) -> Window {
        let until_day = day_of(now_ms);
        if days == 1 {
            let until = now_ms.div_euclid(60_000) * 60_000;
            let since = until - 24 * HOUR_MS;
            return Window { days, since_day: day_of(since), until_day: day_of(until), hours: Some((since, until)) };
        }
        // Calendar arithmetic: subtracting milliseconds crosses DST days wrongly.
        let since_day = chrono::NaiveDate::parse_from_str(&until_day, "%Y-%m-%d")
            .ok()
            .and_then(|d| d.checked_sub_days(chrono::Days::new(days as u64 - 1)))
            .map_or_else(|| until_day.clone(), |d| d.format("%Y-%m-%d").to_string());
        Window { days, since_day, until_day, hours: None }
    }

    /// The days the chart spans (`enumerateDays`).
    pub fn days_list(&self) -> Vec<String> {
        let parse = |d: &str| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok();
        let (Some(mut day), Some(end)) = (parse(&self.since_day), parse(&self.until_day)) else { return Vec::new() };
        let mut out = Vec::new();
        while day <= end {
            out.push(day.format("%Y-%m-%d").to_string());
            day = day.succ_opt().unwrap_or(end.succ_opt().unwrap_or(end));
        }
        out
    }

    /// The hours the chart spans (`enumerateHourStarts`).
    pub fn hour_starts(&self) -> Vec<i64> {
        self.hours.map(|(since, until)| (since..until).step_by(HOUR_MS as usize).collect()).unwrap_or_default()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProviderTotals {
    pub provider: Option<Provider>,
    pub cost_usd: f64,
    pub tokens: i64,
    pub records: u32,
    pub sessions: usize,
    pub cost_share: f64,
    pub token_share: f64,
}

/// A model's figures (`ModelTotals`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelTotals {
    pub provider: Option<Provider>,
    pub model: String,
    pub cost_usd: f64,
    pub tokens: i64,
    pub totals: Totals,
    pub records: u32,
    pub unpriced_records: u32,
    pub unpriced_tokens: f64,
    pub cost_share: f64,
    pub token_share: f64,
}

impl ModelTotals {
    /// Every record lacked a rate: the cost is unknown, not $0 (`isModelCostUnknown`).
    pub fn cost_unknown(&self) -> bool {
        self.records > 0 && self.unpriced_records >= self.records
    }

    /// `modelShare`: no cost share when the cost is unknown.
    pub fn share(&self, tokens: bool) -> Option<f64> {
        if tokens { Some(self.token_share) } else { (!self.cost_unknown()).then_some(self.cost_share) }
    }

    /// `cacheHitRate`: cache writes count as misses.
    pub fn cache_hit_rate(&self) -> Option<f64> {
        let input = self.totals.uncached_input + self.totals.cached_input + self.totals.cache_creation;
        (input > 0).then(|| self.totals.cached_input as f64 / input as f64)
    }

    /// `costPerMillionTokens` over priced tokens.
    pub fn cost_per_million(&self) -> Option<f64> {
        let priced = self.tokens as f64 - self.unpriced_tokens;
        (priced > 0. && !self.cost_unknown()).then(|| self.cost_usd / priced * 1_000_000.)
    }
}

/// A day or hour (`DailyTotals`/`HourlyTotals`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Period {
    pub day: String,
    pub hour_start_ms: Option<i64>,
    pub cost_usd: f64,
    pub tokens: i64,
    /// Cost and tokens per provider, in `Provider::ALL` order.
    pub by_provider: [(f64, i64); 2],
}

/// A session's figures: one of our chats, or a CLI session outside the app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionTotals {
    pub provider: Option<Provider>,
    pub session_id: String,
    pub cost_usd: f64,
    pub tokens: i64,
    pub records: u32,
    pub unpriced_records: u32,
    pub last_ms: i64,
    /// Its models, most tokens first.
    pub models: Vec<String>,
}

impl SessionTotals {
    pub fn cost_unknown(&self) -> bool {
        self.records > 0 && self.unpriced_records >= self.records
    }
}

/// Cost split by kind, plus what has no split (`CategoryCost`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CategoryCost {
    pub split: Categories,
    pub unsplit: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpeedCost {
    pub standard: f64,
    pub fast: f64,
    pub ultrafast: f64,
    pub premium: f64,
}

/// The page's figures (`MergedUsage`, one Mac).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub cost_usd: f64,
    pub totals: Totals,
    pub tokens: i64,
    pub records: u32,
    pub sessions: usize,
    pub providers: Vec<ProviderTotals>,
    pub models: Vec<ModelTotals>,
    pub periods: Vec<Period>,
    pub provider_reported_share: f64,
    pub unpriced_share: f64,
    pub cache_savings_usd: f64,
    pub category: CategoryCost,
    pub speed: SpeedCost,
    pub sessions_list: Vec<SessionTotals>,
}

/// Which buckets count.
#[derive(Clone, Copy, Debug, Default)]
pub struct Filter<'a> {
    pub hidden: &'a [Provider],
    pub model: Option<(Provider, &'a str)>,
}

impl Filter<'_> {
    fn keeps(&self, bucket: &Bucket) -> bool {
        let Some(provider) = bucket.provider else { return false };
        !self.hidden.contains(&provider) && self.model.is_none_or(|(p, m)| p == provider && m == bucket.model)
    }
}

fn index(provider: Provider) -> usize {
    Provider::ALL.iter().position(|p| *p == provider).unwrap_or(0)
}

pub fn summarize(buckets: &[Bucket], filter: Filter) -> Summary {
    let mut s = Summary::default();
    let mut provider_sessions: [HashSet<&str>; 2] = Default::default();
    let mut providers: [ProviderTotals; 2] = Default::default();
    let mut models: HashMap<(Provider, &str), ModelTotals> = HashMap::new();
    let mut periods: HashMap<(String, Option<i64>), Period> = HashMap::new();
    let mut sessions: HashMap<(Provider, &str), (SessionTotals, HashMap<&str, i64>)> = HashMap::new();
    let (mut reported, mut unpriced) = (0u32, 0u32);
    for bucket in buckets.iter().filter(|b| filter.keeps(b)) {
        let provider = bucket.provider.unwrap_or(Provider::Codex);
        let tokens = bucket.totals.total();
        s.cost_usd += bucket.cost_usd;
        s.cache_savings_usd += bucket.cache_savings_usd;
        s.totals.add(&bucket.totals);
        s.records += bucket.records;
        unpriced += bucket.unpriced_records;
        if bucket.source() == CostSource::ProviderReported {
            reported += bucket.records;
        }
        if let Some(categories) = &bucket.categories {
            s.category.split.add(categories);
        }
        s.speed.fast += bucket.fast_cost_usd;
        s.speed.ultrafast += bucket.ultrafast_cost_usd;
        s.speed.premium += bucket.speed_premium_usd;

        let p = &mut providers[index(provider)];
        p.provider = Some(provider);
        p.cost_usd += bucket.cost_usd;
        p.tokens += tokens;
        p.records += bucket.records;
        if !bucket.session_id.is_empty() {
            provider_sessions[index(provider)].insert(&bucket.session_id);
        }

        let m = models.entry((provider, &bucket.model)).or_insert_with(|| ModelTotals {
            provider: Some(provider),
            model: bucket.model.clone(),
            ..ModelTotals::default()
        });
        m.cost_usd += bucket.cost_usd;
        m.tokens += tokens;
        m.totals.add(&bucket.totals);
        m.records += bucket.records;
        m.unpriced_records += bucket.unpriced_records;
        if bucket.records > 0 {
            m.unpriced_tokens += tokens as f64 * bucket.unpriced_records as f64 / bucket.records as f64;
        }

        let period = periods.entry((bucket.day.clone(), bucket.hour_start_ms)).or_insert_with(|| Period {
            day: bucket.day.clone(),
            hour_start_ms: bucket.hour_start_ms,
            ..Period::default()
        });
        period.cost_usd += bucket.cost_usd;
        period.tokens += tokens;
        period.by_provider[index(provider)].0 += bucket.cost_usd;
        period.by_provider[index(provider)].1 += tokens;

        if !bucket.session_id.is_empty() {
            let (session, by_model) = sessions.entry((provider, &bucket.session_id)).or_insert_with(|| {
                (
                    SessionTotals { provider: Some(provider), session_id: bucket.session_id.clone(), ..SessionTotals::default() },
                    HashMap::new(),
                )
            });
            session.cost_usd += bucket.cost_usd;
            session.tokens += tokens;
            session.records += bucket.records;
            session.unpriced_records += bucket.unpriced_records;
            session.last_ms = session.last_ms.max(bucket.last_ms);
            *by_model.entry(&bucket.model).or_default() += tokens;
        }
    }
    s.tokens = s.totals.total();
    let share = |part: f64, whole: f64| if whole == 0. { 0. } else { part / whole };
    for (i, mut p) in providers.into_iter().enumerate() {
        if p.provider.is_none() {
            continue;
        }
        p.sessions = provider_sessions[i].len();
        p.cost_share = share(p.cost_usd, s.cost_usd);
        p.token_share = share(p.tokens as f64, s.tokens as f64);
        s.sessions += p.sessions;
        s.providers.push(p);
    }
    s.providers.sort_by(|a, b| b.cost_usd.total_cmp(&a.cost_usd));
    s.models = models
        .into_values()
        .map(|mut m| {
            m.cost_share = share(m.cost_usd, s.cost_usd);
            m.token_share = share(m.tokens as f64, s.tokens as f64);
            m
        })
        .collect();
    s.models.sort_by(|a, b| b.cost_usd.total_cmp(&a.cost_usd).then(b.tokens.cmp(&a.tokens)).then(a.model.cmp(&b.model)));
    s.periods = periods.into_values().collect();
    s.periods.sort_by(|a, b| (&a.day, a.hour_start_ms).cmp(&(&b.day, b.hour_start_ms)));
    s.sessions_list = sessions
        .into_values()
        .map(|(mut session, by_model)| {
            let mut models: Vec<(&str, i64)> = by_model.into_iter().collect();
            models.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
            session.models = models.into_iter().map(|(m, _)| m.to_owned()).collect();
            session
        })
        .collect();
    s.sessions_list.sort_by(|a, b| b.cost_usd.total_cmp(&a.cost_usd).then(b.tokens.cmp(&a.tokens)).then(b.last_ms.cmp(&a.last_ms)));
    s.provider_reported_share = share(reported as f64, s.records as f64);
    s.unpriced_share = share(unpriced as f64, s.records as f64);
    s.category.unsplit = (s.cost_usd - s.category.split.sum()).max(0.);
    s.speed.standard = (s.cost_usd - s.speed.fast - s.speed.ultrafast).max(0.);
    s
}

/// `sortModelsByTokens`.
pub fn models_by_tokens(models: &[ModelTotals]) -> Vec<ModelTotals> {
    let mut sorted = models.to_vec();
    sorted.sort_by(|a, b| b.tokens.cmp(&a.tokens).then(b.cost_usd.total_cmp(&a.cost_usd)));
    sorted
}

// ---- limits (`usageLimits.ts`) ----

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * HOUR_MS;

/// Whole percent left.
pub fn remaining_percent(window: &LimitWindow) -> i64 {
    (100. - window.used_percent.clamp(0., 100.)).round() as i64
}

/// How much of the window has passed, 0–1.
pub fn elapsed_share(window: &LimitWindow, now: i64) -> Option<f64> {
    let (resets_at, minutes) = (window.resets_at?, window.minutes?);
    let length = (minutes * MINUTE) as f64;
    (length > 0.).then(|| ((length - (resets_at - now) as f64) / length).clamp(0., 1.))
}

/// Where even spending would leave the bar, percent left.
pub fn pace_remaining_percent(window: &LimitWindow, now: i64) -> Option<i64> {
    elapsed_share(window, now).map(|e| ((1. - e) * 100.).round() as i64)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    Ahead,
    On,
    Under,
}

impl Pace {
    /// T3's words.
    pub fn label(self) -> &'static str {
        match self {
            Pace::Ahead => "Ahead of pace: spending faster than the window elapses",
            Pace::On => "On pace with the window",
            Pace::Under => "Under pace: headroom left for the rest of the window",
        }
    }
}

/// More than 5 points either side of even is ahead or under.
pub fn pace(window: &LimitWindow, now: i64) -> Option<Pace> {
    let gap = window.used_percent - elapsed_share(window, now)? * 100.;
    Some(if gap > 5. {
        Pace::Ahead
    } else if gap < -5. {
        Pace::Under
    } else {
        Pace::On
    })
}

/// "2d 3h", "4h 10m", "7m".
pub fn duration(ms: i64) -> String {
    let left = ms.max(0);
    let (days, hours, minutes) = (left / DAY, left % DAY / HOUR_MS, left % HOUR_MS / MINUTE);
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}

/// "resets in 2d 3h" (`formatResetsIn`).
pub fn resets_in(window: &LimitWindow, now: i64) -> Option<String> {
    let at = window.resets_at?;
    Some(if at <= now {
        "resets now".into()
    } else if at - now < MINUTE {
        "Resets momentarily".into()
    } else {
        format!("resets in {}", duration(at - now))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::aggregate::utc_day;

    fn bucket(day: &str, provider: Provider, model: &str, session: &str, tokens: i64, cost: f64, unpriced: u32) -> Bucket {
        Bucket {
            day: day.into(),
            provider: Some(provider),
            model: model.into(),
            session_id: session.into(),
            totals: Totals { uncached_input: tokens / 2, cached_input: tokens / 4, cache_creation: 0, output: tokens / 4, reasoning: 0 },
            cost_usd: cost,
            records: 2,
            unpriced_records: unpriced,
            last_ms: 1,
            ..Bucket::default()
        }
    }

    #[test]
    fn sums_providers_models_days_and_sessions_like_t3s_merge() {
        let buckets = [
            bucket("2026-11-04", Provider::Codex, "gpt-5.5", "a", 400, 3., 0),
            bucket("2026-11-05", Provider::Codex, "gpt-5.5", "a", 400, 1., 0),
            bucket("2026-11-05", Provider::Claude, "claude-opus-5-5", "b", 800, 4., 0),
            bucket("2026-11-05", Provider::Claude, "kimi-k3", "b", 400, 0., 2),
        ];
        let s = summarize(&buckets, Filter::default());
        assert_eq!((s.cost_usd, s.tokens, s.records, s.sessions), (8., 2000, 8, 2));
        assert_eq!(
            s.providers.iter().map(|p| (p.provider, p.sessions, p.cost_share)).collect::<Vec<_>>(),
            [(Some(Provider::Codex), 1, 0.5), (Some(Provider::Claude), 1, 0.5)]
        );
        assert_eq!(s.models.iter().map(|m| m.model.as_str()).collect::<Vec<_>>(), ["claude-opus-5-5", "gpt-5.5", "kimi-k3"]);
        let unknown = s.models.iter().find(|m| m.model == "kimi-k3").unwrap();
        assert!(unknown.cost_unknown() && unknown.share(false).is_none() && unknown.cost_per_million().is_none());
        assert_eq!(models_by_tokens(&s.models)[0].model, "claude-opus-5-5");
        assert_eq!(
            s.periods.iter().map(|p| (p.day.as_str(), p.cost_usd, p.by_provider)).collect::<Vec<_>>(),
            [("2026-11-04", 3., [(3., 400), (0., 0)]), ("2026-11-05", 5., [(1., 400), (4., 1200)])]
        );
        assert_eq!(
            s.sessions_list.iter().map(|x| (x.session_id.as_str(), x.cost_usd, x.models.clone())).collect::<Vec<_>>(),
            [("b", 4., vec!["claude-opus-5-5".to_owned(), "kimi-k3".to_owned()]), ("a", 4., vec!["gpt-5.5".to_owned()])]
        );
        assert_eq!(s.unpriced_share, 0.25);
        // Hidden providers and the model dialog's filter.
        let codex = summarize(&buckets, Filter { hidden: &[Provider::Claude], model: None });
        assert_eq!((codex.cost_usd, codex.providers.len()), (4., 1));
        let one = summarize(&buckets, Filter { hidden: &[], model: Some((Provider::Claude, "claude-opus-5-5")) });
        assert_eq!((one.tokens, one.models.len(), one.models[0].cache_hit_rate()), (800, 1, Some(0.25 / 0.75)));
    }

    #[test]
    fn windows_span_calendar_days_or_the_past_24_hours() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-11-05T15:42:31Z").unwrap().timestamp_millis();
        let week = Window::new(7, now, &utc_day);
        assert_eq!((week.since_day.as_str(), week.until_day.as_str(), week.days_list().len()), ("2026-10-30", "2026-11-05", 7));
        let day = Window::new(1, now, &utc_day);
        let (since, until) = day.hours.unwrap();
        assert_eq!((until - since, until % 60_000, day.hour_starts().len(), day.since_day.as_str()), (24 * HOUR_MS, 0, 24, "2026-11-04"));
    }

    #[test]
    fn limit_pace_and_reset_wording() {
        let now = 1_000_000_000_000;
        let window = LimitWindow { id: "primary".into(), used_percent: 70., minutes: Some(300), resets_at: Some(now + 150 * MINUTE) };
        assert_eq!(
            (remaining_percent(&window), pace_remaining_percent(&window, now), pace(&window, now)),
            (30, Some(50), Some(Pace::Ahead))
        );
        assert_eq!(pace(&LimitWindow { used_percent: 52., ..window.clone() }, now), Some(Pace::On));
        assert_eq!(pace(&LimitWindow { used_percent: 10., ..window.clone() }, now), Some(Pace::Under));
        assert_eq!(resets_in(&window, now).as_deref(), Some("resets in 2h 30m"));
        assert_eq!(resets_in(&window, now + 150 * MINUTE).as_deref(), Some("resets now"));
        assert_eq!((duration(2 * DAY + 3 * HOUR_MS + 5 * MINUTE), duration(7 * MINUTE)), ("2d 3h".into(), "7m".into()));
        assert_eq!(pace(&LimitWindow { minutes: None, ..window }, now), None);
    }
}
