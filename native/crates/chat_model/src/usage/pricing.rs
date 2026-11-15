//! Prices (T3's `usagePricing.ts`): LiteLLM's public table of per-token
//! rates, with priority/fast and ultrafast tiers, bare-name aliases that
//! prefer the model maker's own price, and the user's per-million overrides.
//! A model with no rate is unpriced, never guessed.

use super::*;
use serde_json::Value;
use std::collections::HashMap;

/// Dollars per token for each kind of token (`TokenRates`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rates {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
}

impl Rates {
    fn scaled(&self, by: f64) -> Rates {
        Rates { input: self.input * by, output: self.output * by, cache_read: self.cache_read * by, cache_write: self.cache_write * by }
    }

    fn cost(&self, totals: &Totals) -> Categories {
        Categories {
            input: totals.uncached_input as f64 * self.input,
            cache_read: totals.cached_input as f64 * self.cache_read,
            cache_write: totals.cache_creation as f64 * self.cache_write,
            output: totals.output as f64 * self.output,
        }
    }
}

/// A model's rates at each speed (`ModelRate`); LiteLLM's above-272k, flex
/// and batch variants are left out, transcripts don't record them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModelRate {
    pub standard: Rates,
    pub fast: Option<Rates>,
    pub ultrafast: Option<Rates>,
}

impl ModelRate {
    fn at(&self, speed: Speed) -> Rates {
        match speed {
            Speed::Standard => self.standard,
            Speed::Fast => self.fast.unwrap_or(self.standard),
            Speed::Ultrafast => self.ultrafast.unwrap_or(self.standard),
        }
    }
}

/// Cost split by kind of token (`UsageCategoryCost`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Categories {
    pub input: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    pub output: f64,
}

impl Categories {
    pub fn sum(&self) -> f64 {
        self.input + self.cache_read + self.cache_write + self.output
    }

    fn scaled(&self, by: f64) -> Categories {
        Categories {
            input: self.input * by,
            cache_read: self.cache_read * by,
            cache_write: self.cache_write * by,
            output: self.output * by,
        }
    }

    pub fn add(&mut self, other: &Categories) {
        self.input += other.input;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
        self.output += other.output;
    }
}

/// Where a cost came from (`UsageCostSource`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CostSource {
    ProviderReported,
    ModelPriced,
    Unpriced,
}

/// A user's price for a model, per million tokens (`UsageModelPriceOverride`);
/// cache rates default to the input rate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceOverride {
    pub input_cost_per_million_tokens: f64,
    pub output_cost_per_million_tokens: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read_cost_per_million_tokens: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_cost_per_million_tokens: Option<f64>,
}

/// Rates by lowercased model id, with a memo of resolved lookups.
#[derive(Clone, Debug, Default)]
pub struct RateTable {
    rates: HashMap<String, ModelRate>,
}

impl RateTable {
    pub fn len(&self) -> usize {
        self.rates.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rates.is_empty()
    }

    /// `createOverrideRateTable`: keyed by the exact trimmed id, no tiers.
    pub fn overrides<'a>(overrides: impl IntoIterator<Item = (&'a String, &'a PriceOverride)>) -> RateTable {
        let rates = overrides
            .into_iter()
            .map(|(model, p)| {
                let per = |v: f64| v / 1_000_000.;
                let standard = Rates {
                    input: per(p.input_cost_per_million_tokens),
                    output: per(p.output_cost_per_million_tokens),
                    cache_read: per(p.cache_read_cost_per_million_tokens.unwrap_or(p.input_cost_per_million_tokens)),
                    cache_write: per(p.cache_write_cost_per_million_tokens.unwrap_or(p.input_cost_per_million_tokens)),
                };
                (model.trim().to_owned(), ModelRate { standard, fast: None, ultrafast: None })
            })
            .collect();
        RateTable { rates }
    }

    fn exact(&self, model: &str) -> Option<&ModelRate> {
        self.rates.get(model.trim())
    }

    /// `parseRateTable`: models missing an input or output rate are dropped
    /// rather than understated.
    pub fn parse(document: &Value) -> RateTable {
        let mut table = RateTable::default();
        let Some(entries) = document.as_object() else { return table };
        // Insertion order where serde_json keeps it; nothing below depends on it but ties.
        let mut keys: Vec<String> = Vec::new();
        for (name, entry) in entries {
            let Some(entry) = entry.as_object() else { continue };
            let Some(standard) = read_rates(entry, "", None) else { continue };
            let key = name.trim().to_lowercase();
            if key.is_empty() {
                continue;
            }
            let fast = match fast_multiplier(entry) {
                Some(multiple) => Some(standard.scaled(multiple)),
                None => read_rates(entry, "_priority", Some(&standard)),
            };
            let rate = ModelRate { standard, fast, ultrafast: read_rates(entry, "_ultrafast", Some(&standard)) };
            if table.rates.insert(key.clone(), rate).is_none() {
                keys.push(key);
            }
        }
        // A bare name prices like its qualified entries when they agree, the
        // model maker's own entry beating a cloud's or reseller's.
        let mut candidates: Vec<(String, Option<ModelRate>, bool)> = Vec::new();
        for key in &keys {
            let alias = bare(key);
            if alias.is_empty() || alias == key || table.rates.contains_key(alias) {
                continue;
            }
            let rate = table.rates[key];
            let first_party = key.split_once('/').is_some_and(|(prefix, _)| FIRST_PARTY.contains(&prefix));
            match candidates.iter_mut().find(|(a, ..)| a == alias) {
                None => candidates.push((alias.to_owned(), Some(rate), first_party)),
                Some(held) if first_party && !held.2 => *held = (alias.to_owned(), Some(rate), true),
                Some(held) => {
                    if let Some(prior) = held.1
                        && first_party == held.2
                    {
                        held.1 = merge(&prior, &rate);
                    }
                }
            }
        }
        for (alias, rate, _) in candidates {
            if let Some(rate) = rate {
                table.rates.insert(alias, rate);
            }
        }
        table
    }

    /// `lookupRate`: case-insensitive, a bracketed context variant
    /// (`[1m]`) at the base rate, bare family names never.
    pub fn lookup(&self, model: &str) -> Option<&ModelRate> {
        let key = model.trim().to_lowercase();
        let key = key.split('[').next().unwrap_or_default();
        let name = bare(key);
        if name.is_empty() || UNPRICEABLE.contains(&name) {
            return None;
        }
        self.rates.get(key)
    }
}

/// LiteLLM prefixes for the makers' own APIs.
const FIRST_PARTY: &[&str] = &["anthropic", "deepseek", "gemini", "meta", "mistral", "openai", "xai"];

/// Synthetic messages aren't billed; bare family names are ambiguous across generations.
const UNPRICEABLE: &[&str] = &["<synthetic>", "synthetic", "opus", "sonnet", "haiku", "fable"];

fn bare(key: &str) -> &str {
    key.rsplit_once('/').map_or(key, |(_, name)| name)
}

fn finite(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|v| v.is_finite())
}

/// Missing cache rates follow input (scaled like the standard tier's for a tier).
fn read_rates(entry: &serde_json::Map<String, Value>, suffix: &str, standard: Option<&Rates>) -> Option<Rates> {
    let input = finite(entry.get(&format!("input_cost_per_token{suffix}")))?;
    let output = finite(entry.get(&format!("output_cost_per_token{suffix}")))?;
    let cache = |name: &str, of: fn(&Rates) -> f64| {
        finite(entry.get(&format!("{name}{suffix}"))).unwrap_or_else(|| match standard {
            Some(s) if s.input > 0. => of(s) / s.input * input,
            _ => input,
        })
    };
    Some(Rates {
        input,
        output,
        cache_read: cache("cache_read_input_token_cost", |r| r.cache_read),
        cache_write: cache("cache_creation_input_token_cost", |r| r.cache_write),
    })
}

fn fast_multiplier(entry: &serde_json::Map<String, Value>) -> Option<f64> {
    finite(entry.get("provider_specific_entry")?.as_object()?.get("fast")).filter(|v| *v > 0.)
}

/// Resellers often omit tiers: a missing tier fills from the other entry.
fn merge(a: &ModelRate, b: &ModelRate) -> Option<ModelRate> {
    let fast = a.fast.or(b.fast);
    let ultrafast = a.ultrafast.or(b.ultrafast);
    (a.standard == b.standard && b.fast.or(fast) == fast && b.ultrafast.or(ultrafast) == ultrafast).then_some(ModelRate {
        standard: a.standard,
        fast,
        ultrafast,
    })
}

/// A record's price (`PricedUsage`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Priced {
    pub cost_usd: f64,
    pub source: CostSource,
    pub categories: Option<Categories>,
    pub speed_premium_usd: f64,
}

/// `priceUsage`: an override beats a reported cost, which beats the table;
/// a reported cost keeps the table's split, scaled to it. Reasoning is
/// inside output and isn't charged twice.
pub fn price(table: &RateTable, overrides: &RateTable, record: &UsageRecord) -> Priced {
    let rate = overrides.exact(&record.model);
    let reported = record.reported_cost_usd.filter(|c| rate.is_none() && c.is_finite());
    let unsplit = |cost_usd, source| Priced { cost_usd, source, categories: None, speed_premium_usd: 0. };
    let Some(rate) = rate.or_else(|| table.lookup(&record.model)) else {
        return match reported {
            Some(cost) => unsplit(cost, CostSource::ProviderReported),
            None => unsplit(0., CostSource::Unpriced),
        };
    };
    let list = rate.at(record.speed).cost(&record.totals);
    let list_usd = list.sum();
    if let Some(cost) = reported
        && list_usd <= 0.
    {
        return unsplit(cost, CostSource::ProviderReported);
    }
    let premium = if record.speed == Speed::Standard { 0. } else { list_usd - rate.standard.cost(&record.totals).sum() };
    let scale = reported.map_or(1., |cost| cost / list_usd);
    Priced {
        cost_usd: reported.unwrap_or(list_usd),
        source: if reported.is_some() { CostSource::ProviderReported } else { CostSource::ModelPriced },
        categories: Some(list.scaled(scale)),
        speed_premium_usd: premium * scale,
    }
}

/// `cacheSavingsUsd`: what cached input saved against the input rate.
pub fn cache_savings(table: &RateTable, overrides: &RateTable, record: &UsageRecord) -> f64 {
    let Some(rate) = overrides.exact(&record.model).or_else(|| table.lookup(&record.model)) else { return 0. };
    let rates = rate.at(record.speed);
    record.totals.cached_input as f64 * (rates.input - rates.cache_read)
}

#[cfg(test)]
mod tests {
    // T3's `usagePricing.test.ts`, minus Cursor's rate models (no Cursor here).
    use super::*;
    use serde_json::json;

    fn rate(input: f64, cache_read: Option<f64>) -> Value {
        let mut v = json!({ "input_cost_per_token": input, "output_cost_per_token": input * 5. });
        if let Some(c) = cache_read {
            v["cache_read_input_token_cost"] = json!(c);
        }
        v
    }

    fn with(base: Value, extra: Value) -> Value {
        let mut v = base;
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    }

    fn record(model: &str, reported: Option<f64>, speed: Speed) -> UsageRecord {
        UsageRecord {
            provider: Provider::Claude,
            timestamp_ms: 0,
            model: model.into(),
            session_id: String::new(),
            totals: Totals {
                uncached_input: 1_000_000,
                cached_input: 1_000_000,
                cache_creation: 1_000_000,
                output: 1_000_000,
                reasoning: 500_000,
            },
            reported_cost_usd: reported,
            speed,
            dedupe_key: None,
        }
    }

    fn overrides(entries: &[(&str, PriceOverride)]) -> RateTable {
        let owned: Vec<(String, PriceOverride)> = entries.iter().map(|(k, v)| (k.to_string(), *v)).collect();
        RateTable::overrides(owned.iter().map(|(k, v)| (k, v)))
    }

    fn per_million(input: f64, output: f64, read: Option<f64>, write: Option<f64>) -> PriceOverride {
        PriceOverride {
            input_cost_per_million_tokens: input,
            output_cost_per_million_tokens: output,
            cache_read_cost_per_million_tokens: read,
            cache_write_cost_per_million_tokens: write,
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6 * b.abs().max(1.)
    }

    #[test]
    fn custom_rates_beat_public_and_reported_costs() {
        let table = RateTable::parse(&json!({ "example-model": rate(1., None) }));
        let custom = overrides(&[("example-model", per_million(2., 8., Some(0.5), Some(3.)))]);
        for reported in [None, Some(99.)] {
            let priced = price(&table, &custom, &record("example-model", reported, Speed::Standard));
            assert_eq!((priced.cost_usd, priced.source), (13.5, CostSource::ModelPriced));
        }
        assert_eq!(cache_savings(&table, &custom, &record("example-model", None, Speed::Standard)), 1.5);
    }

    #[test]
    fn prices_unknown_models_offline_with_input_prices_for_omitted_cache_rates() {
        let table = RateTable::parse(&json!({}));
        let custom = overrides(&[("example-model", per_million(2., 8., None, None))]);
        let priced = price(&table, &custom, &record("example-model", None, Speed::Standard));
        assert_eq!((priced.cost_usd, priced.source), (14., CostSource::ModelPriced));
        assert_eq!(cache_savings(&table, &custom, &record("example-model", None, Speed::Standard)), 0.);
    }

    #[test]
    fn keeps_explicit_zero_rates_and_matches_only_the_exact_trimmed_id() {
        let table = RateTable::default();
        let custom = overrides(&[(" vendor/example-model[1m] ", per_million(0., 0., None, None))]);
        let priced = price(&table, &custom, &record(" vendor/example-model[1m] ", Some(99.), Speed::Standard));
        assert_eq!((priced.cost_usd, priced.source), (0., CostSource::ModelPriced));
        for model in ["example-model[1m]", "vendor/example-model", "vendor/Example-model[1m]", "other/example-model[1m]"] {
            assert_eq!(price(&table, &custom, &record(model, None, Speed::Standard)).source, CostSource::Unpriced);
            assert_eq!(
                price(&table, &custom, &record(model, Some(99.), Speed::Standard)),
                Priced { cost_usd: 99., source: CostSource::ProviderReported, categories: None, speed_premium_usd: 0. }
            );
        }
    }

    #[test]
    fn fast_requests_cost_the_published_fast_multiple() {
        let table = RateTable::parse(&json!({
            "claude-opus-5-5": with(rate(4e-6, Some(2e-7)), json!({ "provider_specific_entry": { "fast": 2, "us": 1.1 } })),
            "claude-fable-5-1": with(rate(1e-5, Some(2.5e-7)), json!({ "provider_specific_entry": { "us": 1.1 } })),
        }));
        let custom = overrides(&[("claude-opus-5-5", per_million(4., 20., None, None))]);
        let none = RateTable::default();
        let cost = |model: &str, speed, o: &RateTable| price(&table, o, &record(model, None, speed)).cost_usd;
        assert!(close(cost("claude-opus-5-5", Speed::Fast, &none), 2. * cost("claude-opus-5-5", Speed::Standard, &none)));
        assert!(close(
            cache_savings(&table, &none, &record("claude-opus-5-5", None, Speed::Fast)),
            2. * cache_savings(&table, &none, &record("claude-opus-5-5", None, Speed::Standard))
        ));
        assert_eq!(cost("claude-fable-5-1", Speed::Fast, &none), cost("claude-fable-5-1", Speed::Standard, &none));
        assert_eq!(cost("claude-opus-5-5", Speed::Fast, &custom), cost("claude-opus-5-5", Speed::Standard, &custom));
    }

    #[test]
    fn splits_cost_by_category_and_prices_the_speed_premium() {
        let table = RateTable::parse(
            &json!({ "claude-opus-5-5": with(rate(4e-6, Some(4e-7)), json!({ "cache_creation_input_token_cost": 5e-6, "provider_specific_entry": { "fast": 2 } })) }),
        );
        let none = RateTable::default();
        let check = |p: Priced, cost: f64, split: [f64; 4], premium: f64| {
            let c = p.categories.unwrap();
            assert!(close(p.cost_usd, cost) && close(p.speed_premium_usd, premium), "{p:?}");
            assert!(
                close(c.input, split[0]) && close(c.cache_read, split[1]) && close(c.cache_write, split[2]) && close(c.output, split[3]),
                "{c:?}"
            );
        };
        let fast = price(&table, &none, &record("claude-opus-5-5", None, Speed::Fast));
        assert_eq!(fast.source, CostSource::ModelPriced);
        check(fast, 58.8, [8., 0.8, 10., 40.], 29.4);
        let reported = price(&table, &none, &record("claude-opus-5-5", Some(29.4), Speed::Fast));
        assert_eq!((reported.cost_usd, reported.source), (29.4, CostSource::ProviderReported));
        check(reported, 29.4, [4., 0.4, 5., 20.], 14.7);
        let unknown = price(&table, &none, &record("unknown-model", Some(29.4), Speed::Fast));
        assert_eq!((unknown.cost_usd, unknown.categories, unknown.speed_premium_usd), (29.4, None, 0.));
    }

    #[test]
    fn codex_priority_and_ultrafast_use_their_tier_rates() {
        let table = RateTable::parse(&json!({
            "gpt-6-astra": with(rate(1e-5, Some(1e-6)), json!({
                "input_cost_per_token_priority": 2e-5, "output_cost_per_token_priority": 1e-4, "cache_read_input_token_cost_priority": 2e-6,
                "input_cost_per_token_ultrafast": 6e-5, "output_cost_per_token_ultrafast": 3e-4,
            })),
            "gpt-6-sol": rate(2e-6, Some(2e-7)),
        }));
        let none = RateTable::default();
        let cost = |model: &str, speed| price(&table, &none, &record(model, None, speed)).cost_usd;
        let standard = cost("gpt-6-astra", Speed::Standard);
        assert!(close(cost("gpt-6-astra", Speed::Fast), 2. * standard));
        assert!(close(cost("gpt-6-astra", Speed::Ultrafast), 6. * standard));
        assert!(close(
            cache_savings(&table, &none, &record("gpt-6-astra", None, Speed::Ultrafast)),
            6. * cache_savings(&table, &none, &record("gpt-6-astra", None, Speed::Standard))
        ));
        assert_eq!(cost("gpt-6-sol", Speed::Ultrafast), cost("gpt-6-sol", Speed::Standard));
    }

    #[test]
    fn the_canonical_rate_stays_apart_from_a_reseller_in_either_order() {
        for (a, b) in [("claude-fable-5", "deepinfra/anthropic/claude-fable-5"), ("deepinfra/anthropic/claude-fable-5", "claude-fable-5")] {
            let mut doc = serde_json::Map::new();
            for key in [a, b] {
                doc.insert(key.into(), if key == "claude-fable-5" { rate(1e-5, Some(1e-6)) } else { rate(1e-5, None) });
            }
            let table = RateTable::parse(&Value::Object(doc));
            assert_eq!(table.lookup("claude-fable-5").unwrap().standard.cache_read, 1e-6);
            assert_eq!(table.lookup("deepinfra/anthropic/claude-fable-5").unwrap().standard.cache_read, 1e-5);
            assert!(table.lookup("other/claude-fable-5").is_none());
        }
    }

    #[test]
    fn a_bracketed_context_variant_prices_at_the_base_rate() {
        let table = RateTable::parse(&json!({ "claude-fable-5-1": rate(1e-5, Some(2.5e-7)) }));
        assert_eq!(table.lookup("claude-fable-5-1[1m]"), table.lookup("claude-fable-5-1"));
        assert!(table.lookup("claude-fable-5-1[1m]").is_some());
        assert!(table.lookup("anthropic/Claude-Fable-5-1[1m]").is_none());
        // Bare family names are never priced.
        let table = RateTable::parse(&json!({ "opus": rate(1., None) }));
        assert!(table.lookup("opus").is_none());
    }

    #[test]
    fn bare_aliases_agree_fill_tiers_or_stay_unpriced() {
        let table = RateTable::parse(&json!({ "provider-a/example-model": rate(1., None), "provider-b/example-model": rate(1., None) }));
        assert_eq!(table.lookup("example-model"), table.lookup("provider-a/example-model"));
        let table = RateTable::parse(&json!({
            "provider-a/example-model": with(rate(1., None), json!({ "input_cost_per_token_priority": 2, "output_cost_per_token_priority": 10 })),
            "provider-b/example-model": rate(1., None),
        }));
        assert_eq!(table.lookup("example-model"), table.lookup("provider-a/example-model"));
        let table = RateTable::parse(&json!({ "provider-a/example-model": rate(1., None), "provider-b/example-model": rate(3., None) }));
        assert_eq!(table.lookup("provider-a/example-model").unwrap().standard.input, 1.);
        assert_eq!(table.lookup("provider-b/example-model").unwrap().standard.input, 3.);
        assert!(table.lookup("example-model").is_none());
    }

    #[test]
    fn a_bare_name_takes_the_makers_rate_over_a_reseller_markup() {
        let table = RateTable::parse(
            &json!({ "kyma/gemini-4-argon": rate(5.4e-6, None), "gemini/gemini-4-argon": rate(2e-6, Some(1e-7)), "vertex_ai/gemini-4-argon": rate(2e-6, Some(1e-7)) }),
        );
        assert_eq!(table.lookup("gemini-4-argon"), table.lookup("gemini/gemini-4-argon"));
        let table = RateTable::parse(
            &json!({ "openai/example-model": rate(1., None), "xai/example-model": rate(3., None), "kyma/example-model": rate(1., None) }),
        );
        assert!(table.lookup("example-model").is_none());
    }
}
