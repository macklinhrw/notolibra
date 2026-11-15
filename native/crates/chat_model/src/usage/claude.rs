//! Claude Code's transcripts (`~/.claude/projects/**/*.jsonl`; T3's
//! `claudeUsage.ts`): each `assistant` line carries its message's whole
//! `usage`. Claude Code writes one line per content block and every one
//! repeats the same usage, so records carry `message id:request id` as
//! their dedupe key and only the first counts (T3: summing them overcounts
//! about 2.4×). An advisor call (`usage.iterations[].type ==
//! "advisor_message"`) runs on another model at its own rates and is a
//! record of its own.

use super::*;
use serde_json::Value;

/// Claude Code's model for local placeholders that never reached the API.
pub const SYNTHETIC_MODEL: &str = "<synthetic>";

/// Only what usage needs: the rest of a line (its content, often large) is skipped unread.
#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: Option<Value>,
    timestamp: Option<Value>,
    #[serde(rename = "requestId")]
    request_id: Option<Value>,
    #[serde(rename = "sessionId")]
    session_id: Option<Value>,
    #[serde(rename = "costUSD")]
    cost_usd: Option<Value>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<Value>,
    model: Option<Value>,
    usage: Option<Value>,
}

/// The markers a line must contain to be worth parsing (T3's `usageMarkers`).
pub const MARKERS: &[&[u8]] = &[b"\"usage\""];

/// A transcript line's records (T3's `parseClaudeLine`).
pub fn parse_line(line: &[u8]) -> Vec<UsageRecord> {
    let Ok(line) = serde_json::from_slice::<Line>(line) else { return Vec::new() };
    if line.kind.as_ref().and_then(Value::as_str) != Some("assistant") {
        return Vec::new();
    }
    let Some(message) = line.message else { return Vec::new() };
    let Some(usage) = message.usage.filter(Value::is_object) else { return Vec::new() };
    let Some(timestamp_ms) = timestamp_ms(line.timestamp.as_ref()) else { return Vec::new() };
    let model = message.model.as_ref().and_then(Value::as_str).unwrap_or("").to_owned();
    if model.is_empty() || model == SYNTHETIC_MODEL {
        return Vec::new();
    }
    let message_id = message.id.as_ref().and_then(Value::as_str);
    let request_id = line.request_id.as_ref().and_then(Value::as_str);
    let dedupe_key =
        (message_id.is_some() || request_id.is_some()).then(|| format!("{}:{}", message_id.unwrap_or(""), request_id.unwrap_or("")));
    let session_id = line.session_id.as_ref().and_then(Value::as_str).unwrap_or("").to_owned();
    let speed = if usage.get("speed").and_then(Value::as_str) == Some("fast") { Speed::Fast } else { Speed::Standard };
    let totals = |u: &Value| Totals {
        uncached_input: token_count(u.get("input_tokens")),
        cached_input: token_count(u.get("cache_read_input_tokens")),
        cache_creation: token_count(u.get("cache_creation_input_tokens")),
        output: token_count(u.get("output_tokens")),
        // Anthropic folds thinking into output and doesn't break it out.
        reasoning: 0,
    };
    let executor = UsageRecord {
        provider: Provider::Claude,
        timestamp_ms,
        model,
        session_id: session_id.clone(),
        totals: totals(&usage),
        reported_cost_usd: line.cost_usd.as_ref().and_then(Value::as_f64).filter(|c| c.is_finite()),
        speed,
        dedupe_key: dedupe_key.clone(),
    };
    let mut records = vec![executor];
    // Top-level usage is the executor's alone; each advisor call is its own record.
    for (index, iteration) in usage.get("iterations").and_then(Value::as_array).into_iter().flatten().enumerate() {
        if iteration.get("type").and_then(Value::as_str) != Some("advisor_message") {
            continue;
        }
        let advisor = iteration.get("model").and_then(Value::as_str).unwrap_or("");
        if advisor.is_empty() || advisor == SYNTHETIC_MODEL {
            continue;
        }
        records.push(UsageRecord {
            provider: Provider::Claude,
            timestamp_ms,
            model: advisor.to_owned(),
            session_id: session_id.clone(),
            totals: totals(iteration),
            reported_cost_usd: None,
            speed,
            dedupe_key: dedupe_key.as_ref().map(|k| format!("{k}:advisor:{index}")),
        });
    }
    records
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // T3's `claudeUsage.test.ts`.
    fn claude_line(message_id: &str, content: &str, model: &str, speed: Option<&str>) -> Vec<u8> {
        let mut usage =
            json!({ "input_tokens": 2, "cache_creation_input_tokens": 66818, "cache_read_input_tokens": 1000, "output_tokens": 286 });
        if let Some(speed) = speed {
            usage["speed"] = json!(speed);
        }
        json!({ "type": "assistant", "timestamp": "2026-08-07T04:05:13.944Z", "sessionId": "5a128faa-8253-489e-b935-6c08e8e670c0", "cwd": "/home/theo/project",
            "message": { "id": message_id, "role": "assistant", "model": model, "content": [{ "type": content }], "usage": usage } }).to_string().into_bytes()
    }

    #[test]
    fn extracts_token_totals_and_a_dedupe_key() {
        let records = parse_line(&claude_line("msg_1", "text", "claude-fable-5", None));
        let record = &records[0];
        assert_eq!((record.provider, record.model.as_str(), record.speed), (Provider::Claude, "claude-fable-5", Speed::Standard));
        assert_eq!(record.totals, Totals { uncached_input: 2, cached_input: 1000, cache_creation: 66818, output: 286, reasoning: 0 });
        assert_eq!(record.dedupe_key.as_deref(), Some("msg_1:"));
        assert_eq!(parse_line(&claude_line("msg_1", "text", "claude-fable-5", Some("fast")))[0].speed, Speed::Fast);
    }

    #[test]
    fn every_content_block_of_one_message_has_the_same_key() {
        let text = parse_line(&claude_line("msg_2", "text", "claude-fable-5", None));
        let tool = parse_line(&claude_line("msg_2", "tool_use", "claude-fable-5", None));
        assert_eq!((&text[0].dedupe_key, text[0].totals), (&tool[0].dedupe_key, tool[0].totals));
    }

    #[test]
    fn skips_local_placeholders_but_keeps_real_zero_token_responses() {
        let zero = json!({ "type": "assistant", "timestamp": "2026-08-07T04:05:13.944Z", "message": { "model": "claude-fable-5", "usage": { "input_tokens": 0, "output_tokens": 0 } } });
        let records = parse_line(zero.to_string().as_bytes());
        assert_eq!((records.len(), records[0].totals.total(), records[0].dedupe_key.is_none()), (1, 0, true));
        let mut synthetic = zero.clone();
        synthetic["message"]["model"] = json!("<synthetic>");
        assert!(parse_line(synthetic.to_string().as_bytes()).is_empty());
        assert!(parse_line(b"{\"type\":\"user\",\"message\":{\"usage\":{}}}").is_empty());
        assert!(parse_line(b"not json").is_empty());
    }

    #[test]
    fn an_advisor_call_is_its_own_record() {
        let turn = json!({ "type": "assistant", "timestamp": "2026-10-22T01:31:11.984Z", "sessionId": "s", "requestId": "req_1",
            "message": { "id": "msg_1", "model": "claude-opus-5-5", "usage": { "input_tokens": 4, "cache_read_input_tokens": 118320, "cache_creation_input_tokens": 2676, "output_tokens": 4506, "speed": "standard",
                "iterations": [
                    { "type": "message", "input_tokens": 2, "cache_read_input_tokens": 58352, "cache_creation_input_tokens": 1616, "output_tokens": 141 },
                    { "type": "advisor_message", "model": "claude-fable-5-1", "input_tokens": 54204, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0, "output_tokens": 4229 },
                    { "type": "advisor_message", "model": "", "input_tokens": 9 },
                    { "type": "message", "input_tokens": 2, "cache_read_input_tokens": 59968, "cache_creation_input_tokens": 1060, "output_tokens": 4365 }] } } });
        let records = parse_line(turn.to_string().as_bytes());
        assert_eq!(records.len(), 2);
        assert_eq!(
            (records[0].model.as_str(), records[0].totals.output, records[0].dedupe_key.as_deref()),
            ("claude-opus-5-5", 4506, Some("msg_1:req_1"))
        );
        assert_eq!(
            (records[1].model.as_str(), records[1].totals.uncached_input, records[1].totals.output, records[1].dedupe_key.as_deref()),
            ("claude-fable-5-1", 54204, 4229, Some("msg_1:req_1:advisor:1"))
        );
    }
}
