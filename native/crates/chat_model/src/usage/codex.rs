//! Codex's rollouts (`~/.codex/sessions/**/rollout-*.jsonl`; T3's
//! `codexUsage.ts`, ported rule for rule). `token_count` events carry
//! `last_token_usage` (the request) and usually `total_token_usage` (the
//! session's running total), but no model or service tier, so those are
//! carried forward from the latest `turn_context` and
//! `thread_settings_applied`. The cumulative counters check each request:
//! a repeat, a replay or a stale event isn't billed again, a session
//! resumed in a new process restarts its counters, and requests an
//! interrupted turn ended before a snapshot reported (`token_usage_record`)
//! are billed when the records explain the whole gap. A forked or spawned
//! rollout first copies its parent's history in a re-stamped burst; that is
//! billed in the parent and skipped here.

use super::*;
use serde_json::Value;

/// The six counters a `token_count` reports, as integers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input: i64,
    pub cached_input: i64,
    pub cache_write: i64,
    pub output: i64,
    pub reasoning: i64,
    pub total: i64,
}

impl Usage {
    fn fields(&self) -> [i64; 6] {
        [self.input, self.cached_input, self.cache_write, self.output, self.reasoning, self.total]
    }

    fn of(f: [i64; 6]) -> Option<Usage> {
        let usage = Usage { input: f[0], cached_input: f[1], cache_write: f[2], output: f[3], reasoning: f[4], total: f[5] };
        usage.valid().then_some(usage)
    }

    /// T3's schema checks.
    fn valid(&self) -> bool {
        self.fields().iter().all(|v| *v >= 0)
            && self.cached_input + self.cache_write <= self.input
            && self.reasoning <= self.output
            && self.total >= self.input + self.output
    }

    fn zip(a: &Usage, b: &Usage, f: impl Fn(i64, i64) -> i64) -> [i64; 6] {
        let (a, b) = (a.fields(), b.fields());
        std::array::from_fn(|i| f(a[i], b[i]))
    }
}

/// `readCodexTokenUsage`: missing optional counters are 0 (total: input + output).
fn read_usage(value: Option<&Value>) -> Option<Usage> {
    let raw = value?.as_object()?;
    let int = |key: &str| -> Option<Option<i64>> {
        match raw.get(key) {
            None => Some(None),
            Some(v) => {
                let n = v.as_f64()?;
                (n.fract() == 0. && n.is_finite()).then_some(Some(n as i64))
            }
        }
    };
    let input = int("input_tokens")??;
    let output = int("output_tokens")??;
    Usage::of([
        input,
        int("cached_input_tokens")?.unwrap_or(0),
        int("cache_write_input_tokens")?.unwrap_or(0),
        output,
        int("reasoning_output_tokens")?.unwrap_or(0),
        int("total_tokens")?.unwrap_or(input + output),
    ])
}

/// A request read under the attribution of its time (`CodexUnreportedRequest`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Unreported {
    pub timestamp_ms: i64,
    pub model: String,
    pub speed: Speed,
    pub usage: Usage,
}

/// What a rollout's earlier lines say about the next (`CodexScanState`),
/// kept in the scan cache so a grown file resumes with it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScanState {
    pub model: String,
    pub speed: Speed,
    pub session_id: String,
    pub last_usage_signature: Option<[i64; 6]>,
    pub last_cumulative: Option<Usage>,
    pub sequence_start: Option<(i64, [i64; 6])>,
    pub unreported: Option<Vec<Unreported>>,
    pub malformed: u32,
    pub saw_session_meta: bool,
    pub suppressing_fork_copies: bool,
    pub fork_copy_anchor_ms: i64,
}

/// Forks copy and restamp parent history in a burst (0–40 ms gaps); real
/// child usage follows a model turn (5 s and more).
const FORK_COPY_MAX_GAP_MS: i64 = 1000;

/// The markers a line must contain to be worth parsing; metadata lines carry
/// model, tier and session without usage.
pub const MARKERS: &[&[u8]] =
    &[b"\"token_count\"", b"\"token_usage_record\"", b"\"turn_context\"", b"\"thread_settings_applied\"", b"\"session_meta\""];

/// Only what usage needs from a line.
#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: Option<Value>,
    timestamp: Option<Value>,
    payload: Option<Payload>,
}

#[derive(Deserialize)]
struct Payload {
    #[serde(rename = "type")]
    kind: Option<Value>,
    id: Option<Value>,
    session_id: Option<Value>,
    model: Option<Value>,
    thread_settings: Option<Value>,
    forked_from_id: Option<Value>,
    source: Option<Value>,
    info: Option<Value>,
    usage: Option<Value>,
}

fn rebase(state: &mut ScanState, cumulative: Usage) {
    state.last_cumulative = Some(cumulative);
    state.unreported = None;
    if cumulative.input + cumulative.output == 0 {
        state.sequence_start = None;
    }
}

fn advance(previous: Option<&Usage>, last: &Usage) -> Option<Usage> {
    Usage::of(Usage::zip(&previous.copied().unwrap_or_default(), last, |a, b| a + b))
}

/// `unreportedRequests`: the interrupted requests that explain the gap, the last trimmed to what `last` didn't cover.
fn unreported_requests(
    previous: Option<&Usage>,
    cumulative: &Usage,
    last: &Usage,
    pending: Option<&Vec<Unreported>>,
) -> Option<Vec<Unreported>> {
    let (previous, pending) = (previous?, pending?);
    let sums = pending.iter().fold([0i64; 6], |mut acc, r| {
        for (a, v) in acc.iter_mut().zip(r.usage.fields()) {
            *a += v;
        }
        acc
    });
    if Usage::zip(cumulative, previous, |a, b| a - b) != sums {
        return None;
    }
    let final_request = pending.last()?;
    let remainder = Usage::of(Usage::zip(&final_request.usage, last, |a, b| a - b))?;
    let mut requests: Vec<Unreported> = pending[..pending.len() - 1].to_vec();
    requests.push(Unreported { usage: remainder, ..final_request.clone() });
    Some(requests.into_iter().filter(|r| r.usage.input + r.usage.output > 0).collect())
}

fn is_forked(payload: &Payload) -> bool {
    payload.forked_from_id.as_ref().is_some_and(Value::is_string)
        || payload
            .source
            .as_ref()
            .and_then(|s| s.get("subagent"))
            .and_then(|s| s.get("thread_spawn"))
            .and_then(|s| s.get("parent_thread_id"))
            .is_some_and(Value::is_string)
}

/// The first usage line past the copied burst ends suppression for the rest of the rollout.
fn is_fork_copy(state: &mut ScanState, timestamp_ms: i64) -> bool {
    if !state.suppressing_fork_copies {
        return false;
    }
    if timestamp_ms - state.fork_copy_anchor_ms < FORK_COPY_MAX_GAP_MS {
        state.fork_copy_anchor_ms = timestamp_ms;
        return true;
    }
    state.suppressing_fork_copies = false;
    state.last_usage_signature = None;
    false
}

/// Missing, default and standard tiers bill as standard; fast aliases priority.
fn speed_of(tier: Option<&Value>) -> Speed {
    match tier.and_then(Value::as_str) {
        Some("priority" | "fast") => Speed::Fast,
        Some("ultrafast") => Speed::Ultrafast,
        _ => Speed::Standard,
    }
}

fn record(state: &ScanState, usage: &Usage, timestamp_ms: i64, model: &str, speed: Speed) -> UsageRecord {
    UsageRecord {
        provider: Provider::Codex,
        timestamp_ms,
        model: model.to_owned(),
        session_id: state.session_id.clone(),
        totals: Totals {
            // Codex's input_tokens include the cached part.
            uncached_input: usage.input - usage.cached_input - usage.cache_write,
            cached_input: usage.cached_input,
            cache_creation: usage.cache_write,
            output: usage.output,
            // Inside output_tokens, shown apart in the token mix.
            reasoning: usage.reasoning,
        },
        reported_cost_usd: None,
        speed,
        dedupe_key: None,
    }
}

/// A rollout line's records (T3's `parseCodexLine`); `state` carries forward.
pub fn parse_line(line: &[u8], state: &mut ScanState) -> Vec<UsageRecord> {
    let Ok(line) = serde_json::from_slice::<Line>(line) else { return Vec::new() };
    let Some(payload) = line.payload else { return Vec::new() };
    let kind = line.kind.as_ref().and_then(Value::as_str);
    let payload_kind = payload.kind.as_ref().and_then(Value::as_str);
    let timestamp = timestamp_ms(line.timestamp.as_ref());

    if kind == Some("session_meta") {
        // Only the first meta names this session; copied ancestors' would misattribute.
        if state.saw_session_meta {
            return Vec::new();
        }
        state.saw_session_meta = true;
        if let Some(id) = payload.id.as_ref().or(payload.session_id.as_ref()).and_then(Value::as_str) {
            state.session_id = id.to_owned();
        }
        if let Some(at) = timestamp
            && is_forked(&payload)
        {
            state.suppressing_fork_copies = true;
            state.fork_copy_anchor_ms = at;
        }
        return Vec::new();
    }
    if kind == Some("turn_context") {
        if let Some(model) = payload.model.as_ref().and_then(Value::as_str) {
            state.model = model.to_owned();
        }
        return Vec::new();
    }
    // Several may sit between two snapshots: they only explain a gap in the counters.
    if kind == Some("token_usage_record") {
        let (Some(at), Some(usage)) = (timestamp, read_usage(payload.usage.as_ref())) else { return Vec::new() };
        if state.model.is_empty() || is_fork_copy(state, at) {
            return Vec::new();
        }
        let request = Unreported { timestamp_ms: at, model: state.model.clone(), speed: state.speed, usage };
        state.unreported.get_or_insert_with(Vec::new).push(request);
        return Vec::new();
    }
    if payload_kind == Some("thread_settings_applied") {
        if let Some(settings) = payload.thread_settings.as_ref().filter(|s| s.is_object()) {
            state.speed = speed_of(settings.get("service_tier"));
        }
        return Vec::new();
    }
    if payload_kind != Some("token_count") {
        return Vec::new();
    }
    let Some(info) = payload.info.as_ref().filter(|i| i.is_object()) else { return Vec::new() };
    // Codex may re-emit these once the model or timestamp is known.
    let Some(at) = timestamp else { return Vec::new() };
    if state.model.is_empty() {
        return Vec::new();
    }
    let last = read_usage(info.get("last_token_usage"));
    let raw_cumulative = info.get("total_token_usage").filter(|v| !v.is_null());
    let has_cumulative = raw_cumulative.is_some();
    let cumulative = raw_cumulative.and_then(|v| read_usage(Some(v)));

    if is_fork_copy(state, at) {
        // Billed in the parent, but sets the child's baseline.
        let signature = last.map(|l| l.fields());
        if let Some(cumulative) = cumulative {
            rebase(state, cumulative);
        } else if !has_cumulative
            && let Some(last) = last
            && signature != state.last_usage_signature
        {
            state.last_cumulative = advance(state.last_cumulative.as_ref(), &last);
        }
        state.last_usage_signature = signature;
        return Vec::new();
    }

    let previous = state.last_cumulative;
    let pending = state.unreported.clone();
    // A valid snapshot stays the next baseline even when its paired request is malformed.
    if let Some(cumulative) = cumulative {
        rebase(state, cumulative);
    }
    let Some(last) = last.filter(|_| !(has_cumulative && cumulative.is_none())) else {
        state.malformed += 1;
        return Vec::new();
    };
    // Zero counters report context size, not a request (a fill marker, or the post-compaction one).
    if last.input + last.output == 0 {
        state.last_usage_signature = None;
        return Vec::new();
    }
    if let (Some(cumulative), Some(previous)) = (cumulative, previous)
        && cumulative == previous
    {
        return Vec::new();
    }
    if last.total != last.input + last.output {
        state.malformed += 1;
        return Vec::new();
    }
    let signature = last.fields();
    let mut unreported = Vec::new();
    if let Some(cumulative) = cumulative {
        // A session resumed in a new process restarts its counters at this request.
        let restarted = cumulative == last;
        let sequence_start = (at, last.fields());
        // Only the same event is a replay; a later request may restart with equal counters.
        if restarted && state.sequence_start == Some(sequence_start) {
            state.last_cumulative = previous;
            return Vec::new();
        }
        // Forks and continuations can inherit totals without a copied snapshot:
        // bill the latest request when the unseen prefix is valid usage too.
        let reconciled = match previous {
            None => Usage::of(Usage::zip(&cumulative, &last, |a, b| a - b)).is_some(),
            Some(previous) => Usage::zip(&cumulative, &previous, |a, b| a - b) == last.fields(),
        };
        if !restarted && !reconciled {
            match unreported_requests(previous.as_ref(), &cumulative, &last, pending.as_ref()) {
                Some(bridged) => unreported = bridged,
                None => {
                    state.malformed += 1;
                    return Vec::new();
                }
            }
        }
        if restarted {
            state.sequence_start = Some(sequence_start);
        }
    } else {
        if Some(signature) == state.last_usage_signature {
            return Vec::new();
        }
        // Legacy requests advance the expected totals, so a cumulative re-emission is stale.
        match advance(previous.as_ref(), &last) {
            Some(advanced) => state.last_cumulative = Some(advanced),
            None => {
                state.malformed += 1;
                return Vec::new();
            }
        }
    }
    state.last_usage_signature = Some(signature);
    let mut records: Vec<UsageRecord> = unreported.iter().map(|r| record(state, &r.usage, r.timestamp_ms, &r.model, r.speed)).collect();
    let (model, speed) = (state.model.clone(), state.speed);
    records.push(record(state, &last, at, &model, speed));
    records
}

#[cfg(test)]
mod tests {
    // T3's `codexUsage.test.ts`, case for case where they apply.
    use super::*;
    use serde_json::json;

    const TURN_CONTEXT: &str =
        r#"{"type":"turn_context","timestamp":"2026-08-01T05:17:42.694Z","payload":{"type":"turn_context","model":"gpt-5.6-sol"}}"#;
    const SESSION_META: &str = r#"{"type":"session_meta","timestamp":"2026-08-01T05:17:41.289Z","payload":{"type":"session_meta","id":"019fbbc1-b12c-7360-a685-28c181f0025f"}}"#;

    fn one(line: &str, state: &mut ScanState) -> Option<UsageRecord> {
        let records = parse_line(line.as_bytes(), state);
        assert!(records.len() <= 1, "{records:?}");
        records.into_iter().next()
    }

    fn token_count(input: i64, cached: i64, output: i64, reasoning: i64) -> String {
        json!({ "type": "event_msg", "timestamp": "2026-08-01T05:17:49.919Z", "payload": { "type": "token_count", "info": { "last_token_usage": { "input_tokens": input, "cached_input_tokens": cached, "cache_write_input_tokens": 0, "output_tokens": output, "reasoning_output_tokens": reasoning } } } }).to_string()
    }

    fn counters(input: i64, output: i64) -> Value {
        json!({ "input_tokens": input, "cached_input_tokens": 0, "cache_write_input_tokens": 0, "output_tokens": output, "reasoning_output_tokens": 0, "total_tokens": input + output })
    }

    fn counted(last: Value, total: Option<Value>) -> String {
        counted_with(last, total, json!({}))
    }

    fn counted_with(last: Value, total: Option<Value>, extra: Value) -> String {
        let mut info = json!({ "last_token_usage": last });
        if let Some(total) = total {
            info["total_token_usage"] = total;
        }
        for (k, v) in extra.as_object().unwrap() {
            info[k] = v.clone();
        }
        json!({ "type": "event_msg", "timestamp": "2026-08-01T05:17:49.919Z", "payload": { "type": "token_count", "info": info } })
            .to_string()
    }

    fn billed(line: &str, state: &mut ScanState) -> i64 {
        one(line, state).map_or(0, |r| r.totals.total())
    }

    #[test]
    fn attributes_usage_to_the_model_from_the_preceding_turn_context() {
        let mut state = ScanState::default();
        one(SESSION_META, &mut state);
        one(TURN_CONTEXT, &mut state);
        let record = one(&token_count(19239, 11008, 299, 116), &mut state).unwrap();
        assert_eq!(
            (record.provider, record.model.as_str(), record.session_id.as_str()),
            (Provider::Codex, "gpt-5.6-sol", "019fbbc1-b12c-7360-a685-28c181f0025f")
        );
        assert_eq!((record.totals.uncached_input, record.totals.cached_input, record.totals.reasoning), (19239 - 11008, 11008, 116));
    }

    #[test]
    fn skips_a_repeated_token_count() {
        let mut state = ScanState::default();
        one(TURN_CONTEXT, &mut state);
        assert!(one(&token_count(100, 0, 10, 0), &mut state).is_some());
        assert!(one(&token_count(100, 0, 10, 0), &mut state).is_none());
    }

    #[test]
    fn does_not_consume_counters_before_the_model_and_timestamp_are_valid() {
        let mut state = ScanState::default();
        assert!(one(&token_count(100, 0, 10, 0), &mut state).is_none());
        one(TURN_CONTEXT, &mut state);
        assert!(one(&token_count(100, 0, 10, 0), &mut state).is_some());
        let mut state = ScanState::default();
        let line = counted(counters(100, 20), Some(counters(100, 20)));
        assert!(one(&line, &mut state).is_none());
        one(TURN_CONTEXT, &mut state);
        assert!(one(&line.replace("2026-08-01T05:17:49.919Z", "invalid"), &mut state).is_none());
        assert_eq!(one(&line, &mut state).unwrap().totals.output, 20);
        assert_eq!(state.malformed, 0);
    }

    #[test]
    fn ignores_stale_requests_but_counts_equal_ones_when_totals_advance() {
        let mut state = ScanState::default();
        one(TURN_CONTEXT, &mut state);
        let request = counters(100, 20);
        assert_eq!(one(&counted(request.clone(), Some(request.clone())), &mut state).unwrap().totals.output, 20);
        assert!(one(&counted(counters(20, 5), Some(request.clone())), &mut state).is_none());
        let mut estimate = counters(0, 0);
        estimate["total_tokens"] = json!(20330);
        assert!(one(&counted_with(estimate, Some(request.clone()), json!({ "model_context_window": 258400 })), &mut state).is_none());
        assert_eq!(one(&counted(request.clone(), Some(counters(200, 40))), &mut state).unwrap().totals.output, 20);
        for (index, tier) in ["priority", "ultrafast"].iter().enumerate() {
            one(r#"{"type":"turn_context","payload":{"model":"gpt-6-astra"}}"#, &mut state);
            one(&json!({ "type": "event_msg", "payload": { "type": "thread_settings_applied", "thread_settings": { "service_tier": tier } } }).to_string(), &mut state);
            let n = index as i64 + 3;
            let record = one(&counted(request.clone(), Some(counters(100 * n, 20 * n))), &mut state).unwrap();
            assert_eq!(
                (record.model.as_str(), record.speed, record.totals.uncached_input, record.totals.output),
                ("gpt-6-astra", if index == 0 { Speed::Fast } else { Speed::Ultrafast }, 100, 20)
            );
        }
        assert_eq!(state.malformed, 0);
    }

    #[test]
    fn does_not_rebill_legacy_requests_or_drop_the_next_cumulative_delta() {
        for initial in [false, true] {
            let mut state = ScanState::default();
            one(TURN_CONTEXT, &mut state);
            let first = counters(100, 20);
            assert_eq!(one(&counted(first.clone(), initial.then(|| first.clone())), &mut state).unwrap().totals.output, 20);
            assert!(one(&counted(first.clone(), None), &mut state).is_none());
            assert_eq!(one(&counted(counters(20, 5), None), &mut state).unwrap().totals.output, 5);
            assert!(one(&counted(counters(20, 5), Some(counters(120, 25))), &mut state).is_none());
            assert_eq!(one(&counted(counters(10, 2), Some(counters(130, 27))), &mut state).unwrap().totals.output, 2);
            assert_eq!(state.malformed, 0);
        }
    }

    #[test]
    fn bills_only_the_reported_request_when_records_sit_between_reconciling_snapshots() {
        let mut state = ScanState::default();
        let usage_record = |usage: Value| {
            json!({ "type": "token_usage_record", "timestamp": "2026-08-01T05:17:45.000Z", "payload": { "usage": usage } }).to_string()
        };
        one(TURN_CONTEXT, &mut state);
        one(&counted(counters(100, 20), Some(counters(100, 20))), &mut state);
        for usage in [counters(40, 5), counters(60, 15), counters(30, 3)] {
            assert!(one(&usage_record(usage), &mut state).is_none());
        }
        assert_eq!(one(&counted(counters(100, 20), Some(counters(200, 40))), &mut state).unwrap().totals.output, 20);
        // Records an earlier snapshot explained can't bridge a later gap.
        one(&usage_record(counters(10, 2)), &mut state);
        assert!(one(&counted(counters(10, 2), Some(counters(340, 65))), &mut state).is_none());
        assert_eq!(state.malformed, 1);
    }

    #[test]
    fn bills_each_interrupted_request_with_the_model_tier_and_time_it_was_read_under() {
        let mut state = ScanState::default();
        let line = |kind: &str, time: &str, payload: Value| {
            json!({ "type": kind, "timestamp": format!("2026-11-0{time}Z"), "payload": payload }).to_string()
        };
        let context = |time: &str, turn: &str, model: &str| line("turn_context", time, json!({ "turn_id": turn, "model": model }));
        let tier = |time: &str, t: &str| {
            line("event_msg", time, json!({ "type": "thread_settings_applied", "thread_settings": { "service_tier": t } }))
        };
        let request = |time: &str, usage: Value| line("token_usage_record", time, json!({ "usage": usage }));
        let snapshot = |time: &str, last: Value, total: Value| {
            line("event_msg", time, json!({ "type": "token_count", "info": { "last_token_usage": last, "total_token_usage": total } }))
        };
        let lines = [
            line("session_meta", "1T23:59:50", json!({ "id": "session-a", "model_provider": "openai" })),
            context("1T23:59:50", "turn-1", "gpt-6-sol"),
            request("1T23:59:51", counters(100, 20)),
            snapshot("1T23:59:52", counters(100, 20), counters(100, 20)),
            request("1T23:59:59", counters(150, 10)),
            request("2T00:00:01", counters(50, 5)),
            tier("2T00:00:02", "priority"),
            context("2T00:00:02", "turn-2", "gpt-6-astra"),
            request("2T00:00:03", counters(50, 5)),
            request("2T00:00:04", counters(30, 5)),
            tier("2T00:00:05", "default"),
            context("2T00:00:05", "turn-3", "gpt-6-sol"),
            request("2T00:00:06", counters(200, 30)),
            snapshot("2T00:00:07", counters(200, 30), counters(580, 75)),
        ];
        let parsed: Vec<UsageRecord> = lines.iter().flat_map(|l| parse_line(l.as_bytes(), &mut state)).collect();
        let at = |time: &str| chrono::DateTime::parse_from_rfc3339(&format!("2026-11-0{time}Z")).unwrap().timestamp_millis();
        let got: Vec<(i64, &str, Speed, i64)> =
            parsed.iter().map(|r| (r.totals.total(), r.model.as_str(), r.speed, r.timestamp_ms)).collect();
        assert_eq!(
            got,
            [
                (120, "gpt-6-sol", Speed::Standard, at("1T23:59:52")),
                (160, "gpt-6-sol", Speed::Standard, at("1T23:59:59")),
                (55, "gpt-6-sol", Speed::Standard, at("2T00:00:01")),
                (55, "gpt-6-astra", Speed::Fast, at("2T00:00:03")),
                (35, "gpt-6-astra", Speed::Fast, at("2T00:00:04")),
                (230, "gpt-6-sol", Speed::Standard, at("2T00:00:07")),
            ]
        );
        assert_eq!(state.malformed, 0);
    }

    #[test]
    fn does_not_bill_a_context_estimate_or_a_post_compaction_marker() {
        let mut state = ScanState::default();
        one(TURN_CONTEXT, &mut state);
        one(&counted(counters(100, 20), Some(counters(100, 20))), &mut state);
        let mut estimate = counters(0, 0);
        estimate["total_tokens"] = json!(1000);
        let mut last = estimate.clone();
        last["total_tokens"] = json!(880);
        assert!(one(&counted_with(last, Some(estimate), json!({ "model_context_window": 1000 })), &mut state).is_none());
        let mut total = counters(10, 2);
        total["total_tokens"] = json!(1012);
        assert_eq!(one(&counted(counters(10, 2), Some(total)), &mut state).unwrap().totals.output, 2);
        assert_eq!(state.malformed, 0);
        for prior in [false, true] {
            let mut state = ScanState::default();
            one(TURN_CONTEXT, &mut state);
            if prior {
                one(&counted(counters(100, 20), Some(counters(100, 20))), &mut state);
            }
            let mut marker = counters(0, 0);
            marker["total_tokens"] = json!(26387);
            assert!(one(&counted_with(marker, Some(counters(0, 0)), json!({ "model_context_window": 475000 })), &mut state).is_none());
            assert_eq!(one(&counted(counters(30, 5), Some(counters(30, 5))), &mut state).unwrap().totals.output, 5);
            assert_eq!(state.malformed, 0);
        }
    }

    #[test]
    fn restarts_replays_and_genuine_repeats() {
        // A resume restarts the counters at the first request.
        let mut state = ScanState::default();
        one(TURN_CONTEXT, &mut state);
        one(&counted(counters(100, 20), Some(counters(100, 20))), &mut state);
        assert_eq!(one(&counted(counters(30, 5), Some(counters(30, 5))), &mut state).unwrap().totals.output, 5);
        assert_eq!(one(&counted(counters(10, 2), Some(counters(40, 7))), &mut state).unwrap().totals.output, 2);
        // A replay of the sequence's first request isn't billed.
        let mut state = ScanState::default();
        one(TURN_CONTEXT, &mut state);
        let request = counters(100, 20);
        let processed: Vec<i64> = [
            counted(request.clone(), Some(request.clone())),
            counted(request.clone(), Some(counters(200, 40))),
            counted(request.clone(), Some(request.clone())),
            counted(request.clone(), Some(counters(300, 60))),
        ]
        .iter()
        .map(|l| billed(l, &mut state))
        .collect();
        assert_eq!((processed, state.malformed), (vec![120, 120, 0, 120], 0));
        // The same counters at a new time are a genuine restart.
        let mut state = ScanState::default();
        one(TURN_CONTEXT, &mut state);
        let lines = [
            counted(request.clone(), Some(request.clone())),
            counted(request.clone(), Some(counters(200, 40))),
            counted(request.clone(), Some(request.clone())).replace("05:17:49.919Z", "05:18:49.919Z"),
            counted(counters(30, 5), Some(counters(130, 25))),
        ];
        let processed: Vec<i64> = lines.iter().map(|l| billed(l, &mut state)).collect();
        assert_eq!((processed, state.malformed), (vec![120, 120, 120, 35], 0));
        // A malformed pair that zeroes the baseline forgets the old sequence start.
        let mut state = ScanState::default();
        one(TURN_CONTEXT, &mut state);
        let lines = [
            counted(request.clone(), Some(request.clone())),
            counted(counters(30, 5), Some(counters(0, 0))),
            counted(request.clone(), Some(request.clone())),
            counted(counters(30, 5), Some(counters(130, 25))),
        ];
        let processed: Vec<i64> = lines.iter().map(|l| billed(l, &mut state)).collect();
        assert_eq!((processed, state.malformed), (vec![120, 0, 120, 35], 1));
    }

    #[test]
    fn a_request_equal_to_the_old_sequence_start_after_a_context_marker() {
        for (marker_total, next_total, expected) in [
            (counters(0, 0), counters(130, 25), vec![120, 120, 0, 120, 35]),
            (counters(200, 40), counters(230, 45), vec![120, 120, 0, 0, 35]),
        ] {
            let mut state = ScanState::default();
            one(TURN_CONTEXT, &mut state);
            let request = counters(100, 20);
            let mut last = counters(0, 0);
            last["total_tokens"] = json!(26387);
            let marker = counted_with(last, Some(marker_total), json!({ "model_context_window": 475000 }));
            let lines = [
                counted(request.clone(), Some(request.clone())),
                counted(request.clone(), Some(counters(200, 40))),
                marker,
                counted(request.clone(), Some(request.clone())),
                counted(counters(30, 5), Some(next_total)),
            ];
            let processed: Vec<i64> = lines.iter().map(|l| billed(l, &mut state)).collect();
            assert_eq!((processed, state.malformed), (expected, 0));
        }
    }

    fn meta(id: &str, timestamp: &str, forked_from: Option<&str>, spawn_parent: Option<&str>) -> String {
        let mut payload = json!({ "type": "session_meta", "id": id });
        if let Some(f) = forked_from {
            payload["forked_from_id"] = json!(f);
        }
        if let Some(p) = spawn_parent {
            payload["source"] = json!({ "subagent": { "thread_spawn": { "parent_thread_id": p } } });
        }
        json!({ "type": "session_meta", "timestamp": timestamp, "payload": payload }).to_string()
    }

    fn stamped(timestamp: &str, line: &str) -> String {
        let mut v: Value = serde_json::from_str(line).unwrap();
        v["timestamp"] = json!(timestamp);
        v.to_string()
    }

    #[test]
    fn a_fork_drops_its_restamped_copied_burst() {
        let mut state = ScanState::default();
        let fork = "2026-08-01T05:00:00.000Z";
        one(&meta("child", fork, Some("parent"), None), &mut state);
        one(&meta("parent", fork, None, None), &mut state);
        one(&stamped(fork, TURN_CONTEXT), &mut state);
        assert!(one(&stamped("2026-08-01T05:00:00.001Z", &counted(counters(100, 10), Some(counters(100, 10)))), &mut state).is_none());
        assert!(one(&stamped("2026-08-01T05:00:00.002Z", &counted(counters(200, 20), Some(counters(300, 30)))), &mut state).is_none());
        let real = one(&stamped("2026-08-01T05:00:06.000Z", &counted(counters(200, 20), Some(counters(500, 50)))), &mut state).unwrap();
        assert_eq!((real.session_id.as_str(), real.totals.output), ("child", 20));
        assert!(one(&stamped("2026-08-01T05:00:06.100Z", &counted(counters(400, 40), Some(counters(900, 90)))), &mut state).is_some());
        assert_eq!(state.malformed, 0);
        // A spawned subagent without forked_from_id too; a root rollout suppresses nothing.
        let mut state = ScanState::default();
        one(&meta("child", fork, None, Some("parent")), &mut state);
        one(&stamped(fork, TURN_CONTEXT), &mut state);
        assert!(one(&stamped("2026-08-01T05:00:00.001Z", &token_count(100, 0, 10, 0)), &mut state).is_none());
        let mut state = ScanState::default();
        one(&meta("root", fork, None, None), &mut state);
        one(&stamped("2026-08-01T05:00:00.100Z", TURN_CONTEXT), &mut state);
        assert!(one(&stamped("2026-08-01T05:00:00.200Z", &token_count(100, 0, 10, 0)), &mut state).is_some());
    }

    #[test]
    fn a_forks_interrupted_first_turn_is_billed() {
        let mut state = ScanState::default();
        let fork = "2026-08-01T05:00:00.000Z";
        let request = |timestamp: &str, usage: Value| {
            json!({ "type": "token_usage_record", "timestamp": timestamp, "payload": { "usage": usage } }).to_string()
        };
        let lines = [
            meta("child", fork, Some("parent"), None),
            stamped(fork, TURN_CONTEXT),
            request("2026-08-01T05:00:00.001Z", counters(100, 20)),
            stamped("2026-08-01T05:00:00.001Z", &counted(counters(100, 20), Some(counters(100, 20)))),
            request("2026-08-01T05:00:06.000Z", counters(150, 10)),
            request("2026-08-01T05:00:10.000Z", counters(200, 30)),
            stamped("2026-08-01T05:00:10.000Z", &counted(counters(200, 30), Some(counters(450, 60)))),
        ];
        let billed: Vec<i64> = lines.iter().flat_map(|l| parse_line(l.as_bytes(), &mut state)).map(|r| r.totals.total()).collect();
        assert_eq!((billed, state.malformed), (vec![160, 230], 0));
    }
}
