//! Counting records into buckets (T3's `usageAggregation.ts`): by day in
//! the Mac's time zone, or by hour from the window's exact start for the
//! past 24 hours; then provider, model and (ours) session, so the page can
//! show each chat. Duplicates are dropped by key across the whole scan
//! (Claude copies records into resumed and forked transcripts); models the
//! user mapped to another are counted and priced as that model.

use super::pricing::{CostSource, RateTable, cache_savings, price};
use super::*;
use std::collections::{HashMap, HashSet};

pub const HOUR_MS: i64 = 60 * 60 * 1000;
const QUARTER_HOUR_MS: i64 = 15 * 60 * 1000;

/// One cell (T3's `UsageBucket`, plus the session).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bucket {
    /// "YYYY-MM-DD" in the window's time zone.
    pub day: String,
    /// The hour's start for an hourly window.
    pub hour_start_ms: Option<i64>,
    pub provider: Option<Provider>,
    pub model: String,
    pub session_id: String,
    pub totals: Totals,
    pub cost_usd: f64,
    pub cache_savings_usd: f64,
    pub categories: Option<pricing::Categories>,
    pub fast_cost_usd: f64,
    pub ultrafast_cost_usd: f64,
    pub speed_premium_usd: f64,
    pub records: u32,
    pub unpriced_records: u32,
    pub provider_reported_records: u32,
    /// The last record's time (for "last active" on a chat row).
    pub last_ms: i64,
}

impl Bucket {
    pub fn source(&self) -> CostSource {
        if self.unpriced_records == self.records {
            CostSource::Unpriced
        } else if self.provider_reported_records == self.records {
            CostSource::ProviderReported
        } else {
            CostSource::ModelPriced
        }
    }
}

/// The window and prices to count with (`AggregateOptions`).
pub struct Options<'a> {
    /// A time's calendar day, "YYYY-MM-DD" (the page passes the Mac's zone).
    pub day_of: &'a dyn Fn(i64) -> String,
    pub since_day: String,
    pub until_day: String,
    /// `[since, until)` for an hourly window; days otherwise.
    pub hours: Option<(i64, i64)>,
    pub rates: &'a RateTable,
    pub overrides: &'a RateTable,
    /// Resolved "Map to" models (`resolve_aliases`).
    pub aliases: &'a HashMap<String, String>,
}

/// `resolveModelAliases`: chains followed to their end; chains that loop are dropped.
pub fn resolve_aliases(aliases: &HashMap<String, String>) -> HashMap<String, String> {
    let mut resolved = HashMap::new();
    for model in aliases.keys() {
        let mut seen = HashSet::from([model.as_str()]);
        let mut target = aliases[model].as_str();
        while let Some(next) = aliases.get(target)
            && !seen.contains(target)
        {
            seen.insert(target);
            target = next;
        }
        if !aliases.contains_key(target) {
            resolved.insert(model.clone(), target.to_owned());
        }
    }
    resolved
}

pub struct Aggregator<'a> {
    options: Options<'a>,
    buckets: HashMap<(String, i64, Provider, String, String), Bucket>,
    seen: HashSet<String>,
    days: HashMap<i64, Option<String>>,
    pub duplicates_dropped: u32,
    pub out_of_window: u32,
}

impl<'a> Aggregator<'a> {
    pub fn new(options: Options<'a>) -> Self {
        Aggregator { options, buckets: HashMap::new(), seen: HashSet::new(), days: HashMap::new(), duplicates_dropped: 0, out_of_window: 0 }
    }

    /// Quarter-hour slots cached; a slot a zone's midnight splits is formatted exactly.
    fn day(&mut self, at: i64) -> String {
        let slot = at.div_euclid(QUARTER_HOUR_MS);
        let day_of = self.options.day_of;
        let cached = self.days.entry(slot).or_insert_with(|| {
            let (first, last) = (day_of(slot * QUARTER_HOUR_MS), day_of((slot + 1) * QUARTER_HOUR_MS - 1));
            (first == last).then_some(first)
        });
        cached.clone().unwrap_or_else(|| day_of(at))
    }

    /// Counts a record; false when it's a duplicate or outside the window.
    pub fn add(&mut self, record: &UsageRecord) -> bool {
        let mapped;
        let record = match self.options.aliases.get(&record.model) {
            Some(model) => {
                mapped = UsageRecord { model: model.clone(), ..record.clone() };
                &mapped
            }
            None => record,
        };
        if let Some(key) = &record.dedupe_key
            && !self.seen.insert(key.clone())
        {
            self.duplicates_dropped += 1;
            return false;
        }
        if let Some((since, until)) = self.options.hours
            && (record.timestamp_ms < since || record.timestamp_ms >= until)
        {
            self.out_of_window += 1;
            return false;
        }
        let day = self.day(record.timestamp_ms);
        if self.options.hours.is_none() && (day < self.options.since_day || day > self.options.until_day) {
            self.out_of_window += 1;
            return false;
        }
        let hour = self.options.hours.map_or(-1, |(since, _)| (record.timestamp_ms - since).div_euclid(HOUR_MS));
        let priced = price(self.options.rates, self.options.overrides, record);
        let savings = cache_savings(self.options.rates, self.options.overrides, record);
        let hours = self.options.hours;
        let bucket = self
            .buckets
            .entry((day.clone(), hour, record.provider, record.model.clone(), record.session_id.clone()))
            .or_insert_with(|| Bucket {
                day,
                hour_start_ms: hours.map(|(since, _)| since + hour * HOUR_MS),
                provider: Some(record.provider),
                model: record.model.clone(),
                session_id: record.session_id.clone(),
                ..Bucket::default()
            });
        bucket.totals.add(&record.totals);
        bucket.cost_usd += priced.cost_usd;
        if let Some(categories) = priced.categories {
            bucket.categories.get_or_insert_default().add(&categories);
        }
        match record.speed {
            Speed::Fast => bucket.fast_cost_usd += priced.cost_usd,
            Speed::Ultrafast => bucket.ultrafast_cost_usd += priced.cost_usd,
            Speed::Standard => {}
        }
        bucket.speed_premium_usd += priced.speed_premium_usd;
        bucket.cache_savings_usd += savings;
        bucket.records += 1;
        match priced.source {
            CostSource::Unpriced => bucket.unpriced_records += 1,
            CostSource::ProviderReported => bucket.provider_reported_records += 1,
            CostSource::ModelPriced => {}
        }
        bucket.last_ms = bucket.last_ms.max(record.timestamp_ms);
        true
    }

    /// The buckets in time, provider, model order.
    pub fn finish(self) -> Vec<Bucket> {
        let mut buckets: Vec<Bucket> = self.buckets.into_values().collect();
        buckets.sort_by(|a, b| {
            (&a.day, a.hour_start_ms, a.provider, &a.model, &a.session_id).cmp(&(
                &b.day,
                b.hour_start_ms,
                b.provider,
                &b.model,
                &b.session_id,
            ))
        });
        buckets
    }
}

/// The Mac's calendar day of a time.
pub fn local_day(at_ms: i64) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_millis_opt(at_ms).single() {
        Some(t) => t.format("%Y-%m-%d").to_string(),
        None => utc_day(at_ms),
    }
}

pub fn utc_day(at_ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(at_ms).map(|t| t.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    // T3's `usageAggregation.test.ts`; zones as fixed offsets (no tz database here).
    use super::*;
    use crate::usage::pricing::{ModelRate, Rates};

    fn rates() -> RateTable {
        let mut doc = serde_json::Map::new();
        doc.insert(
            "claude-fable-5".into(),
            serde_json::json!({ "input_cost_per_token": 1e-5, "output_cost_per_token": 5e-5, "cache_read_input_token_cost": 1e-6, "cache_creation_input_token_cost": 1.25e-5, "provider_specific_entry": { "fast": 2 } }),
        );
        let table = RateTable::parse(&serde_json::Value::Object(doc));
        let expected = ModelRate {
            standard: Rates { input: 1e-5, output: 5e-5, cache_read: 1e-6, cache_write: 1.25e-5 },
            fast: Some(Rates { input: 2e-5, output: 1e-4, cache_read: 2e-6, cache_write: 2.5e-5 }),
            ultrafast: None,
        };
        assert_eq!(table.lookup("claude-fable-5"), Some(&expected));
        table
    }

    fn at(text: &str) -> i64 {
        chrono::DateTime::parse_from_rfc3339(text).unwrap().timestamp_millis()
    }

    fn record() -> UsageRecord {
        UsageRecord {
            provider: Provider::Claude,
            timestamp_ms: at("2026-08-07T04:05:13.944Z"),
            model: "claude-fable-5".into(),
            session_id: "session-a".into(),
            totals: Totals { uncached_input: 100, cached_input: 1000, cache_creation: 10, output: 50, reasoning: 0 },
            reported_cost_usd: None,
            speed: Speed::Standard,
            dedupe_key: None,
        }
    }

    fn offset_day(minutes: i64) -> impl Fn(i64) -> String {
        move |ms| utc_day(ms + minutes * 60_000)
    }

    fn aggregate(records: &[UsageRecord], day_of: &dyn Fn(i64) -> String, hourly: bool) -> (Vec<Bucket>, u32, u32) {
        let (rates, none, aliases) = (rates(), RateTable::default(), HashMap::new());
        let mut aggregator = Aggregator::new(Options {
            day_of,
            since_day: "2026-08-01".into(),
            until_day: "2026-08-31".into(),
            hours: hourly.then(|| (at("2026-08-06T04:37:00.000Z"), at("2026-08-07T04:37:00.000Z"))),
            rates: &rates,
            overrides: &none,
            aliases: &aliases,
        });
        for record in records {
            aggregator.add(record);
        }
        let (dropped, out) = (aggregator.duplicates_dropped, aggregator.out_of_window);
        (aggregator.finish(), dropped, out)
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    /// T3's figures here (0.016875, 0.01125, 0.005625) pass only through
    /// `closeTo`'s default ±0.005; these are the sums of its own rates.
    #[test]
    fn splits_a_buckets_cost_by_category_and_speed() {
        let (buckets, ..) = aggregate(&[record(), UsageRecord { speed: Speed::Fast, ..record() }], &utc_day, false);
        let bucket = &buckets[0];
        let c = bucket.categories.unwrap();
        assert!(
            close(bucket.cost_usd, 0.013875)
                && close(c.input, 0.003)
                && close(c.cache_read, 0.003)
                && close(c.cache_write, 0.000375)
                && close(c.output, 0.0075)
        );
        assert!(close(bucket.fast_cost_usd, 0.00925) && close(bucket.speed_premium_usd, 0.004625) && bucket.ultrafast_cost_usd == 0.);
    }

    #[test]
    fn keeps_only_the_first_record_for_a_repeated_key() {
        let keyed = UsageRecord { dedupe_key: Some("msg_1:".into()), ..record() };
        let (buckets, dropped, _) = aggregate(&[keyed.clone(), keyed.clone(), keyed], &utc_day, false);
        assert_eq!((dropped, buckets.len(), buckets[0].records, buckets[0].totals.output), (2, 1, 1, 50));
    }

    #[test]
    fn buckets_by_the_day_in_the_time_zone() {
        assert_eq!(aggregate(&[record()], &utc_day, false).0[0].day, "2026-08-07");
        assert_eq!(aggregate(&[record()], &offset_day(-7 * 60), false).0[0].day, "2026-08-06");
    }

    #[test]
    fn finds_the_day_at_a_quarter_hour_zones_midnight() {
        // Kathmandu, +05:45.
        let records = [
            UsageRecord { timestamp_ms: at("2026-08-01T18:14:59.999Z"), ..record() },
            UsageRecord { timestamp_ms: at("2026-08-01T18:15:00.000Z"), ..record() },
            UsageRecord { timestamp_ms: at("2026-08-01T18:15:00.000Z"), model: "claude-opus-5".into(), ..record() },
            UsageRecord { timestamp_ms: at("2026-08-01T18:16:00.000Z"), ..record() },
        ];
        let got: Vec<(String, String, u32)> =
            aggregate(&records, &offset_day(5 * 60 + 45), false).0.into_iter().map(|b| (b.day, b.model, b.records)).collect();
        assert_eq!(
            got,
            [
                ("2026-08-01".into(), "claude-fable-5".into(), 1),
                ("2026-08-02".into(), "claude-fable-5".into(), 2),
                ("2026-08-02".into(), "claude-opus-5".into(), 1)
            ]
        );
        // A fixed offset's midnight between quarter hours.
        let records = [
            UsageRecord { timestamp_ms: at("2026-08-01T23:58:59.999Z"), ..record() },
            UsageRecord { timestamp_ms: at("2026-08-01T23:59:00.000Z"), ..record() },
        ];
        let got: Vec<(String, u32)> = aggregate(&records, &offset_day(1), false).0.into_iter().map(|b| (b.day, b.records)).collect();
        assert_eq!(got, [("2026-08-01".into(), 1), ("2026-08-02".into(), 1)]);
    }

    #[test]
    fn hourly_buckets_anchor_to_the_windows_exact_start() {
        let records = [
            UsageRecord { timestamp_ms: at("2026-08-07T02:40:13.944Z"), ..record() },
            UsageRecord { timestamp_ms: at("2026-08-07T03:40:13.944Z"), ..record() },
        ];
        let got: Vec<(String, Option<i64>)> =
            aggregate(&records, &offset_day(-7 * 60), true).0.into_iter().map(|b| (b.day, b.hour_start_ms)).collect();
        assert_eq!(
            got,
            [("2026-08-06".into(), Some(at("2026-08-07T02:37:00.000Z"))), ("2026-08-06".into(), Some(at("2026-08-07T03:37:00.000Z")))]
        );
        // Inclusive start, exclusive end.
        let records = ["2026-08-06T04:36:59.999Z", "2026-08-06T04:37:00.000Z", "2026-08-07T04:36:59.999Z", "2026-08-07T04:37:00.000Z"]
            .map(|t| UsageRecord { timestamp_ms: at(t), ..record() });
        let (buckets, _, out) = aggregate(&records, &utc_day, true);
        assert_eq!(out, 2);
        assert_eq!(
            buckets.iter().map(|b| b.hour_start_ms).collect::<Vec<_>>(),
            [Some(at("2026-08-06T04:37:00.000Z")), Some(at("2026-08-07T03:37:00.000Z"))]
        );
    }

    #[test]
    fn unknown_models_count_tokens_and_reported_costs_win() {
        let (buckets, ..) = aggregate(&[UsageRecord { model: "kimi-k3".into(), ..record() }], &utc_day, false);
        assert_eq!(
            (buckets[0].cost_usd, buckets[0].source(), buckets[0].unpriced_records, buckets[0].totals.output),
            (0., CostSource::Unpriced, 1, 50)
        );
        let (buckets, ..) = aggregate(&[UsageRecord { reported_cost_usd: Some(1.25), ..record() }], &utc_day, false);
        assert_eq!((buckets[0].cost_usd, buckets[0].source()), (1.25, CostSource::ProviderReported));
    }

    #[test]
    fn a_mapped_model_folds_into_its_target_and_prices_there() {
        let (rates, none) = (rates(), RateTable::default());
        let aliases = resolve_aliases(&HashMap::from([("example-preview".to_owned(), "claude-fable-5".to_owned())]));
        let mut aggregator = Aggregator::new(Options {
            day_of: &utc_day,
            since_day: "2026-08-01".into(),
            until_day: "2026-08-31".into(),
            hours: None,
            rates: &rates,
            overrides: &none,
            aliases: &aliases,
        });
        aggregator.add(&record());
        aggregator.add(&UsageRecord { model: "example-preview".into(), ..record() });
        let buckets = aggregator.finish();
        assert_eq!(
            (buckets.len(), buckets[0].model.as_str(), buckets[0].records, buckets[0].unpriced_records),
            (1, "claude-fable-5", 2, 0)
        );
        assert!((buckets[0].cost_usd - 0.00925).abs() < 1e-9);
    }

    #[test]
    fn aliases_follow_chains_and_drop_loops() {
        let pairs = [
            ("preview[1m]", "preview"),
            ("preview", "example-model"),
            ("loop", "back"),
            ("back", "loop"),
            ("intoLoop", "loop"),
            ("self", "self"),
        ];
        let resolved = resolve_aliases(&pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect());
        assert_eq!(
            resolved,
            HashMap::from([("preview[1m]".to_owned(), "example-model".to_owned()), ("preview".to_owned(), "example-model".to_owned())])
        );
    }
}
