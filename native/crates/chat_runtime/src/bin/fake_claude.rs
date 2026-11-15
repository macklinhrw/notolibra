//! A deterministic stand-in for Claude Code in print mode with stream-json
//! (`claude -p --input-format stream-json --output-format stream-json`)
//! and its control protocol, for the chat tests and the hidden chat check
//! (`NOTOLIBRA_CLAUDE_PATH`). It takes the real CLI's flags, rejects
//! unknown ones as it does, answers `initialize`, `mcp_status`,
//! `get_context_usage`, `set_model`, `set_permission_mode` and `interrupt`,
//! connects to the host's `sdk` MCP server over `mcp_message`, and asks the
//! host `can_use_tool` and `elicitation`. Launches, control requests, user
//! messages and answers are appended to `FAKE_CLAUDE_LOG`.
//!
//! Keywords (those of `archive/electron/scripts/fake-claude-sdk.mjs`): RUN BASH asks to run
//! a Bash command (not in bypassPermissions, like the CLI); RUN TWICE asks
//! twice; ASK ME asks through AskUserQuestion; USE APP asks an MCP
//! elicitation; `TOOL name {json}` calls the host's app tool (permission,
//! then `tools/call`); READ FILE reads Welcome.md; EDIT NOTE asks to Edit
//! `Ideas/Videos.md` (after RUN BASH's command, if both) and writes it,
//! adding lines with em dashes; FAIL fails the turn; SLOW
//! streams until interrupted; THREAD TURNS lists the turns the session
//! remembers; SUBAGENT runs a Task subagent with its own conversation
//! (`parent_tool_use_id`), its `task_started`, `task_progress` and
//! `task_notification`; AWAY AGENT starts a background agent that reports
//! progress and finishes 2.5 s after the reply; BACKGROUND starts a
//! background command that finishes 2.5 s after the reply
//! (`FAKE_CLAUDE_BACKGROUND_MS`; `background_tasks_changed`), after which
//! Claude replies by itself, unless `stop_task` stops it first;
//! `/compact` compacts (120k → 8k tokens; `FAKE_CLAUDE_COMPACT_MS`, stopped
//! by an interrupt); `CONTEXT=<tokens>` makes the session report that much
//! context until it compacts; responses write an hour-long prompt cache
//! (`cache_creation`); `SPEED=<tokens/s>`
//! streams a long reply (`WORDS=<n>`, default 5,000). A message with
//! `priority: "next"` steers the running turn (SLOW ends with "Steered by
//! …"), or runs as the next turn when none runs. A last text block starting
//! `/<skill>` runs that skill (`brain`, `dataviz`); `get_usage`,
//! `reload_skills` and `get_context_usage` answer from fixed data and the
//! session's turns.
//!
//! Sessions are saved after each turn (a stopped one too, once it wrote an
//! entry) in `FAKE_CLAUDE_HOME` (unless
//! `--no-session-persistence`), so `--resume`, `--resume-session-at` and
//! `--fork-session` work across processes; resuming one that isn't there
//! fails as the CLI does ("No conversation found"). `FAKE_CLAUDE_REJECT=<flag>`
//! makes it reject a flag; `FAKE_CLAUDE_VERSION` sets its version.
//!
//! `IGNORE STOP` streams for a minute ignoring interrupts; `OUTLIVE` keeps
//! the process 30 s after its input closes; `SURROGATE` sends a tool result
//! with a lone UTF-16 surrogate escape; `NOISY STDERR` writes bytes that
//! aren't UTF-8 and 200 KB to stderr; `API RETRY` and `REFUSAL` send
//! `api_retry` and `model_refusal_fallback`; `HOLD STEER` streams without
//! reading a steer and answers it as its own turn after a Stop. Launches
//! log their `pid`.
//!
//! With `--json-schema` it is a title run (generated chat titles): it reads
//! the prompt from stdin and answers with the prompt's last `TITLE[words]`
//! (`TITLEDELAY` waits 3 s first, `TITLEBROKEN` fails), logged as `title`.
//! A note-suggestion schema (one asking for `tags`) also gets the prompt's
//! last `TAGS[a,b]` and `RELATED[Title A|Title B]`.

use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const VALUED: &[&str] = &[
    "--input-format",
    "--output-format",
    "--permission-prompt-tool",
    "--mcp-config",
    "--setting-sources",
    "--append-system-prompt",
    "--permission-mode",
    "--model",
    "--effort",
    "--settings",
    "--session-id",
    "--resume",
    "--resume-session-at",
    "--json-schema",
    "--tools",
    "--add-dir",
];
const SWITCHES: &[&str] = &[
    "-p",
    "--print",
    "--verbose",
    "--include-partial-messages",
    "--allow-dangerously-skip-permissions",
    "--fork-session",
    "--no-session-persistence",
    "--strict-mcp-config",
    "--disable-slash-commands",
];

#[derive(Clone, Debug, Default)]
struct Options {
    values: HashMap<String, String>,
    switches: Vec<String>,
}

impl Options {
    fn get(&self, flag: &str) -> Option<&str> {
        self.values.get(flag).map(String::as_str)
    }

    fn has(&self, flag: &str) -> bool {
        self.switches.iter().any(|s| s == flag)
    }
}

/// `OUTLIVE` was asked: the process stays 30 s after its input closes.
static OUTLIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[derive(Default)]
struct State {
    next: u64,
    pending: HashMap<String, Sender<Value>>,
    /// Our `can_use_tool` requests not yet answered.
    asking: Vec<String>,
    model: String,
    mode: String,
    interrupted: bool,
    /// (first line of the prompt, uuid of the turn's last entry)
    turns: Vec<(String, String)>,
    last: String,
    /// `last` when the running turn began: a stopped turn that moved it is saved.
    turn_start: String,
    init_sent: bool,
    mcp: Option<(String, Vec<String>)>,
    /// A turn is running (a steer joins it rather than waiting).
    running: bool,
    steered: Option<String>,
    /// Tasks `stop_task` stopped.
    stopped: Vec<String>,
    /// `CONTEXT=<tokens>`: the context `get_context_usage` reports until a compaction.
    context: Option<i64>,
}

#[derive(Clone)]
struct Fake {
    out: Arc<Mutex<std::io::Stdout>>,
    state: Arc<Mutex<State>>,
    options: Arc<Options>,
    session: String,
}

fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn uuid() -> String {
    // Unique enough for a test session: time and a counter, in UUID form.
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0) as u64;
    let pid = std::process::id() as u64;
    format!(
        "{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}",
        (t >> 20) as u32,
        (pid & 0xffff) as u16,
        n & 0xfff,
        (n >> 12) & 0xfff,
        t & 0xffff_ffff_ffff
    )
}

/// A short id for messages and tool calls, unique across this test's processes.
fn short() -> String {
    let id = uuid();
    format!("{}{}", &id[..8], &id[id.len() - 12..])
}

fn home() -> PathBuf {
    std::env::var_os("FAKE_CLAUDE_HOME").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("fake-claude-sessions"))
}

fn load(session: &str) -> Option<Vec<(String, String)>> {
    let text = std::fs::read_to_string(home().join(format!("{session}.json"))).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    Some(
        value["turns"]
            .as_array()?
            .iter()
            .map(|t| (t["prompt"].as_str().unwrap_or("").to_owned(), t["last"].as_str().unwrap_or("").to_owned()))
            .collect(),
    )
}

fn log(entry: Value) {
    if let Ok(path) = std::env::var("FAKE_CLAUDE_LOG")
        && let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path)
    {
        // One write per line: the reader and turn threads log at once.
        let _ = file.write_all(format!("{entry}\n").as_bytes());
    }
}

/// `TOOL name {json}` calls in a prompt, in order.
fn tool_calls(prompt: &str) -> Vec<(String, Value)> {
    let mut calls = Vec::new();
    let mut rest = prompt;
    while let Some(at) = rest.find("TOOL ") {
        rest = &rest[at + 5..];
        let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        let after = &rest[name.len()..];
        let Some(json) = after.strip_prefix(' ').filter(|j| j.starts_with('{')) else { continue };
        if let Some(Ok(args)) = serde_json::Deserializer::from_str(json).into_iter::<Value>().next()
            && !name.is_empty()
        {
            calls.push((name, args));
        }
    }
    calls
}

/// How long background work runs (`FAKE_CLAUDE_BACKGROUND_MS`, 2.5 s).
fn background_ms() -> u64 {
    std::env::var("FAKE_CLAUDE_BACKGROUND_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(2500)
}

fn keyword_number(prompt: &str, key: &str) -> Option<u64> {
    let at = prompt.find(key)?;
    prompt[at + key.len()..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok()
}

impl Fake {
    fn send(&self, message: Value) {
        let mut out = self.out.lock().unwrap();
        let _ = writeln!(out, "{message}");
        let _ = out.flush();
    }

    /// A session message: its session, no parent, a fresh uuid (remembered
    /// as the latest entry for assistant and user messages and boundaries).
    fn emit(&self, mut message: Value) {
        let id = uuid();
        message["session_id"] = json!(self.session);
        message["parent_tool_use_id"] = Value::Null;
        message["uuid"] = json!(id);
        let kind = message["type"].as_str().unwrap_or("");
        if kind == "assistant" || kind == "user" || message["subtype"] == "compact_boundary" {
            self.state.lock().unwrap().last = id;
        }
        self.send(message);
    }

    /// A subagent's message: its parent is the Task call that launched it.
    fn emit_child(&self, mut message: Value, parent: &str) {
        message["session_id"] = json!(self.session);
        message["parent_tool_use_id"] = json!(parent);
        message["uuid"] = json!(uuid());
        self.send(message);
    }

    fn stream(&self, event: Value) {
        self.emit(json!({ "type": "stream_event", "event": event }));
    }

    /// A control request to the host; waits for its `response`.
    fn request(&self, request: Value) -> Value {
        let id = {
            let mut state = self.state.lock().unwrap();
            state.next += 1;
            format!("fake-{}", state.next)
        };
        let (tx, rx) = mpsc::channel();
        self.state.lock().unwrap().pending.insert(id.clone(), tx);
        if request["subtype"] == "can_use_tool" {
            self.state.lock().unwrap().asking.push(id.clone());
        }
        self.send(json!({ "type": "control_request", "request_id": id, "request": request }));
        let answer = rx.recv().unwrap_or(Value::Null);
        self.state.lock().unwrap().asking.retain(|a| *a != id);
        answer
    }

    fn reply(&self, request_id: &str, response: Value) {
        self.send(
            json!({ "type": "control_response", "response": { "subtype": "success", "request_id": request_id, "response": response } }),
        );
    }

    fn interrupted(&self) -> bool {
        self.state.lock().unwrap().interrupted
    }

    fn model(&self) -> String {
        self.state.lock().unwrap().model.clone()
    }

    fn declared(&self) -> bool {
        self.options.get("--mcp-config").is_some_and(|c| c.contains("\"second-brain\"") && c.contains("\"sdk\""))
    }

    /// The CLI's MCP client meeting the host's `sdk` server over `mcp_message`.
    fn connect(&self) {
        let ask = |message: Value| self.request(json!({ "subtype": "mcp_message", "server_name": "second-brain", "message": message }));
        let init = ask(
            json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "claude-code", "version": "fake" } } }),
        );
        let server = init["mcp_response"]["result"]["serverInfo"]["name"].as_str().unwrap_or("").to_owned();
        ask(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        let tools = ask(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }));
        let names: Vec<String> = tools["mcp_response"]["result"]["tools"]
            .as_array()
            .map(|t| t.iter().filter_map(|t| t["name"].as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        log(json!({ "type": "mcp", "server": server, "tools": names }));
        self.state.lock().unwrap().mcp = Some((if server.is_empty() { "failed".into() } else { "connected".into() }, names));
    }

    fn result(&self, success: bool, reply: &str, errors: &[&str]) {
        let model = self.model();
        let window = if model.ends_with("[1m]") { 1_000_000 } else { 200_000 };
        let usage = json!({ "input_tokens": 900, "output_tokens": 40, "cache_read_input_tokens": 9000, "cache_creation": { "ephemeral_1h_input_tokens": 120, "ephemeral_5m_input_tokens": 0 } });
        self.emit(json!({ "type": "result", "subtype": if success { "success" } else { "error_during_execution" }, "is_error": !success, "result": reply, "errors": errors,
            "usage": usage, "modelUsage": { model: { "contextWindow": window } } }));
    }

    fn remember(&self, prompt: &str) {
        let mut state = self.state.lock().unwrap();
        let last = state.last.clone();
        state.turns.push((prompt.lines().next().unwrap_or("").chars().take(60).collect(), last));
        if self.options.has("--no-session-persistence") {
            return;
        }
        let turns: Vec<Value> = state.turns.iter().map(|(prompt, last)| json!({ "prompt": prompt, "last": last })).collect();
        let _ = std::fs::create_dir_all(home());
        let _ = std::fs::write(home().join(format!("{}.json", self.session)), json!({ "turns": turns }).to_string());
    }

    /// Streams `text` as one assistant message (`pause` ms a word), with a snapshot.
    fn say(&self, text: &str, pause: u64, slow: bool, thinking: bool) -> String {
        let id = format!("msg_{}", short());
        self.stream(json!({ "type": "message_start", "message": { "id": id } }));
        let mut index = 0;
        if thinking {
            self.stream(json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "thinking", "thinking": "" } }));
            self.stream(json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "thinking_delta", "thinking": "Considering the message." } }));
            self.stream(json!({ "type": "content_block_stop", "index": 0 }));
            self.emit(json!({ "type": "assistant", "message": { "id": id, "role": "assistant", "content": [{ "type": "thinking", "thinking": "Considering the message." }] } }));
            index = 1;
        }
        self.stream(json!({ "type": "content_block_start", "index": index, "content_block": { "type": "text", "text": "" } }));
        let mut sent = String::new();
        for word in text.split_inclusive(' ') {
            if self.interrupted() {
                break;
            }
            sleep(pause);
            sent.push_str(word);
            self.stream(json!({ "type": "content_block_delta", "index": index, "delta": { "type": "text_delta", "text": word } }));
        }
        if slow {
            for _ in 0..400 {
                if self.interrupted() || self.state.lock().unwrap().steered.is_some() {
                    break;
                }
                sleep(25);
                sent.push_str(". ");
                self.stream(json!({ "type": "content_block_delta", "index": index, "delta": { "type": "text_delta", "text": ". " } }));
            }
        }
        self.stream(json!({ "type": "content_block_stop", "index": index }));
        self.emit(json!({ "type": "assistant", "message": { "id": id, "role": "assistant", "content": [{ "type": "text", "text": sent }], "usage": { "input_tokens": 900, "output_tokens": 40, "cache_read_input_tokens": 9000, "cache_creation": { "ephemeral_1h_input_tokens": 120, "ephemeral_5m_input_tokens": 0 } } } }));
        sent
    }

    fn turn(&self, message: Value) {
        self.state.lock().unwrap().running = true;
        self.run(message);
        let mut state = self.state.lock().unwrap();
        state.running = false;
        state.steered = None;
    }

    fn run(&self, message: Value) {
        let content = message["message"]["content"].clone();
        let text = match &content {
            Value::String(s) => s.clone(),
            Value::Array(blocks) => {
                blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n")
            }
            _ => String::new(),
        };
        // Images as Claude takes them: base64 blocks, logged by type and size.
        let images: Vec<Value> = content.as_array().map(|b| b.iter().filter(|b| b["type"] == "image").map(|b| json!({ "media_type": b["source"]["media_type"], "type": b["source"]["type"], "bytes": b["source"]["data"].as_str().map(str::len) })).collect()).unwrap_or_default();
        // PDFs as Claude takes them: document blocks, logged by type and size.
        let documents: Vec<Value> = content.as_array().map(|b| b.iter().filter(|b| b["type"] == "document").map(|b| json!({ "media_type": b["source"]["media_type"], "type": b["source"]["type"], "bytes": b["source"]["data"].as_str().map(str::len) })).collect()).unwrap_or_default();
        log(
            json!({ "type": "message", "text": text.chars().take(400).collect::<String>(), "full": text, "uuid": message["uuid"], "priority": message["priority"], "images": images, "documents": documents, "model": self.model() }),
        );
        // Keywords count in the user's own words, not in attached context.
        let prompt = text.split("\n\n<vault_context").next().unwrap_or("").to_owned();
        let first: String = prompt.lines().next().unwrap_or("").chars().take(120).collect();
        {
            let mut state = self.state.lock().unwrap();
            state.interrupted = false;
            state.turn_start = state.last.clone();
            if !state.init_sent {
                state.init_sent = true;
                let mcp: Vec<Value> = state.mcp.iter().map(|(status, _)| json!({ "name": "second-brain", "status": status })).collect();
                let init = json!({ "type": "system", "subtype": "init", "cwd": std::env::current_dir().ok(), "model": state.model, "permissionMode": state.mode, "mcp_servers": mcp, "tools": [] });
                drop(state);
                self.emit(init);
            }
        }
        if text.trim() == "/compact" {
            self.emit(json!({ "type": "system", "subtype": "status", "status": "compacting" }));
            // Stops when interrupted, as the CLI does (a message sent past it).
            let mut left: u64 = std::env::var("FAKE_CLAUDE_COMPACT_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
            while left > 0 && !self.interrupted() {
                sleep(left.min(25));
                left = left.saturating_sub(25);
            }
            if self.interrupted() {
                self.emit(json!({ "type": "system", "subtype": "status", "status": null }));
                self.result(false, "", &["Request interrupted by user"]);
                return;
            }
            self.state.lock().unwrap().context = None;
            self.emit(json!({ "type": "system", "subtype": "compact_boundary", "compact_metadata": { "trigger": "manual", "pre_tokens": 120000, "post_tokens": 8000 } }));
            self.emit(json!({ "type": "system", "subtype": "status", "status": null, "compact_result": "success" }));
            self.remember("/compact");
            self.result(true, "", &[]);
            return;
        }
        if let Some(tokens) = keyword_number(&prompt, "CONTEXT=") {
            self.state.lock().unwrap().context = Some(tokens as i64);
        }
        if prompt.contains("FAIL") {
            self.result(false, "", &["The fake model failed on purpose."]);
            return;
        }
        // `OUTLIVE`: like the real CLI, it goes on after its input closes (for 30 s).
        if prompt.contains("OUTLIVE") {
            OUTLIVE.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        // `IGNORE STOP` streams for a minute and never takes an interrupt
        // (answered, then ignored): only ending the process ends it.
        if prompt.contains("IGNORE STOP") {
            let id = format!("msg_{}", short());
            self.stream(json!({ "type": "message_start", "message": { "id": id } }));
            self.stream(json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }));
            for _ in 0..1200 {
                sleep(50);
                self.stream(json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": ". " } }));
            }
            self.result(true, "", &[]);
            return;
        }
        // `SURROGATE`: a tool's output cut inside an emoji, as JavaScript cuts
        // strings: the line carries a lone `\ud83d` escape.
        if prompt.contains("SURROGATE") {
            let tool = format!("toolu_{}", short());
            self.emit(json!({ "type": "assistant", "message": { "id": format!("msg_{}", short()), "role": "assistant", "content": [{ "type": "tool_use", "id": tool, "name": "Bash", "input": { "command": "cat emoji.txt" } }] } }));
            let line = format!(
                r#"{{"type":"user","session_id":"{}","parent_tool_use_id":null,"uuid":"{}","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"{tool}","content":"cut here \ud83d"}}]}}}}"#,
                self.session,
                uuid()
            );
            {
                let mut out = self.out.lock().unwrap();
                let _ = writeln!(out, "{line}");
                let _ = out.flush();
            }
        }
        // `NOISY STDERR`: a line that isn't UTF-8, then 200 KB more on stderr
        // (more than its pipe holds) before replying.
        if prompt.contains("NOISY STDERR") {
            let mut err = std::io::stderr();
            let _ = err.write_all(b"\xff\xfe not utf-8\n");
            for _ in 0..2000 {
                let _ = err.write_all(&[b'x'; 100]);
                let _ = err.write_all(b"\n");
            }
            let _ = err.flush();
        }
        // `API RETRY`: Claude retrying a failed API request by itself first.
        if prompt.contains("API RETRY") {
            self.emit(json!({ "type": "system", "subtype": "api_retry", "attempt": 1, "max_retries": 10, "retry_delay_ms": 2000, "error_status": 529, "error": "Overloaded" }));
            sleep(30);
        }
        // `REFUSAL`: Claude switching model after a refusal.
        if prompt.contains("REFUSAL") {
            self.emit(
                json!({ "type": "system", "subtype": "model_refusal_fallback", "content": "Switched to Sonnet 5.5 after Opus declined." }),
            );
        }
        // Usage limits as Claude Code 2.1.311 reports them (`SDKRateLimitEvent`):
        // `LIMITWARN` nears the 5-hour limit; `LIMITHIT=<s>` reaches it, resetting in s seconds.
        let epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        if prompt.contains("LIMITWARN") {
            self.emit(json!({ "type": "rate_limit_event", "rate_limit_info": { "status": "allowed_warning", "rateLimitType": "five_hour", "utilization": 0.86, "resetsAt": epoch + 7200, "surpassedThreshold": 0.8 }, "uuid": short() }));
        } else {
            self.emit(json!({ "type": "rate_limit_event", "rate_limit_info": { "status": "allowed" }, "uuid": short() }));
        }
        if let Some(seconds) = keyword_number(&prompt, "LIMITHIT=") {
            let info = json!({ "status": "rejected", "rateLimitType": "five_hour", "utilization": 1.0, "resetsAt": epoch + seconds, "overageStatus": "rejected", "isUsingOverage": false });
            self.emit(json!({ "type": "rate_limit_event", "rate_limit_info": info, "uuid": short() }));
            let text = json!({ "type": "text", "text": "You've hit your limit · resets soon" });
            self.emit(json!({ "type": "assistant", "error": "rate_limit", "api_error_params": { "rate_limit_info": info }, "message": { "id": format!("msg_{}", short()), "role": "assistant", "content": [text] } }));
            self.result(false, "You've hit your limit · resets soon", &[]);
            return;
        }
        let memory = if prompt.contains("THREAD TURNS") {
            let turns = self.state.lock().unwrap().turns.clone();
            let earlier: Vec<String> = turns.into_iter().map(|(p, _)| p).collect();
            format!(" Remembered: {}.", if earlier.is_empty() { "nothing".into() } else { earlier.join(" | ") })
        } else {
            String::new()
        };
        let mut reply = format!("Claude received “{first}” on {}.{memory}", self.model());
        // A skill as Claude reads one: `/name args` starting the last text block.
        let last_block = content
            .as_array()
            .and_then(|b| b.iter().rev().find(|b| b["type"] == "text"))
            .and_then(|b| b["text"].as_str())
            .unwrap_or("")
            .to_owned();
        if let Some(rest) = last_block.strip_prefix('/')
            && let Some(name) = rest.split_whitespace().next().filter(|n| ["brain", "dataviz"].contains(n))
        {
            let args: String = rest[name.len()..].trim().lines().next().unwrap_or("").chars().take(60).collect();
            reply = format!("Ran skill {name} with “{args}”.");
        }
        if prompt.contains("ASK ME") {
            let input = json!({ "questions": [{ "question": "Which tone should the summary take?", "header": "Tone", "multiSelect": false, "options": [{ "label": "Formal", "description": "For sharing" }, { "label": "Casual", "description": "For yourself" }] }] });
            let answer = self.request(json!({ "subtype": "can_use_tool", "tool_name": "AskUserQuestion", "input": input, "tool_use_id": format!("toolu_{}", short()) }));
            log(json!({ "type": "question", "answer": answer }));
            match answer["updatedInput"]["answers"]["Which tone should the summary take?"].as_str() {
                Some(chosen) if answer["behavior"] == "allow" => reply.push_str(&format!(" You chose {chosen}.")),
                _ => reply.push_str(" You skipped the question."),
            }
        }
        if prompt.contains("USE APP") {
            let answer = self.request(json!({ "subtype": "elicitation", "mcp_server_name": "zen", "message": "Allow Claude to use Zen?", "mode": "form", "display_name": "Zen",
                "requested_schema": { "type": "object", "properties": {} } }));
            log(json!({ "type": "elicitation", "answer": answer }));
            reply.push_str(&format!(" App answer: {}.", answer["action"].as_str().unwrap_or("none")));
        }
        // `TOOL name {json}` calls the host's app tool as the CLI does: permission, then `tools/call`.
        for (name, args) in tool_calls(&prompt) {
            let full = format!("mcp__second-brain__{name}");
            let tool = json!({ "type": "tool_use", "id": format!("toolu_{}", short()), "name": full, "input": args });
            self.emit(json!({ "type": "assistant", "message": { "id": format!("msg_tool_{}", short()), "role": "assistant", "content": [tool] } }));
            let permission =
                self.request(json!({ "subtype": "can_use_tool", "tool_name": full, "input": args, "tool_use_id": tool["id"] }));
            let allowed = permission["behavior"] == "allow";
            let called = if allowed {
                self.request(json!({ "subtype": "mcp_message", "server_name": "second-brain", "message": { "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": name, "arguments": args } } }))
            } else {
                Value::Null
            };
            let result = &called["mcp_response"]["result"];
            let text = result["content"][0]["text"].as_str().unwrap_or("").to_owned();
            let failed = !allowed || result["isError"] == json!(true);
            log(json!({ "type": "tool-result", "tool": name, "allowed": allowed, "text": text, "isError": failed }));
            self.emit(json!({ "type": "user", "message": { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": tool["id"], "content": text, "is_error": failed }] } }));
            reply.push_str(&format!(" Tool {name} {}.", if failed { "failed" } else { "answered" }));
        }
        if prompt.contains("READ FILE") {
            let tool = json!({ "type": "tool_use", "id": format!("toolu_{}", short()), "name": "Read", "input": { "file_path": format!("{}/Welcome.md", std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default()) } });
            self.emit(json!({ "type": "assistant", "message": { "id": format!("msg_read_{}", short()), "role": "assistant", "content": [tool] } }));
            self.emit(json!({ "type": "user", "message": { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": tool["id"], "content": "# Welcome" }] } }));
        }
        if let Some(speed) = keyword_number(&prompt, "SPEED=") {
            let words = keyword_number(&prompt, "WORDS=").unwrap_or(5000) as usize;
            let pause = 1000.0 / speed.max(1) as f64;
            let id = format!("msg_{}", short());
            self.stream(json!({ "type": "message_start", "message": { "id": id } }));
            self.stream(json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }));
            let started = Instant::now();
            let mut sent = String::new();
            for (index, word) in long_reply(words).split_inclusive(' ').enumerate() {
                if self.interrupted() {
                    break;
                }
                let due = started + Duration::from_secs_f64(pause * index as f64 / 1000.0);
                if let Some(wait) = due.checked_duration_since(Instant::now()) {
                    std::thread::sleep(wait);
                }
                sent.push_str(word);
                self.stream(json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": word } }));
            }
            self.emit(
                json!({ "type": "assistant", "message": { "id": id, "role": "assistant", "content": [{ "type": "text", "text": sent }] } }),
            );
            return self.finish(&prompt, &sent);
        }
        // `HOLD STEER`: streams until interrupted without taking a steer; a
        // steer still waiting is then answered as a turn of its own, as the
        // CLI does with a `priority: "next"` message the stopped reply never read.
        if prompt.contains("HOLD STEER") {
            let id = format!("msg_{}", short());
            self.stream(json!({ "type": "message_start", "message": { "id": id } }));
            self.stream(json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }));
            for _ in 0..400 {
                if self.interrupted() {
                    break;
                }
                sleep(25);
                self.stream(json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": ". " } }));
            }
            self.finish(&prompt, ". ");
            let held = self.state.lock().unwrap().steered.take();
            if let Some(text) = held {
                self.run(json!({ "message": { "content": text }, "uuid": uuid() }));
            }
            return;
        }
        let slow = prompt.contains("SLOW");
        let mut said = self.say(&reply, if slow { 25 } else { 5 }, slow, true);
        let steered = self.state.lock().unwrap().steered.take();
        if let Some(steered) = steered {
            let words: String = steered.lines().next().unwrap_or("").chars().take(80).collect();
            said = self.say(&format!("Steered by “{words}”."), 5, false, false);
        }
        if prompt.contains("RUN BASH") || prompt.contains("RUN TWICE") {
            for round in 0..if prompt.contains("RUN TWICE") { 2 } else { 1 } {
                if round > 0 {
                    sleep(1500);
                }
                if self.interrupted() {
                    break;
                }
                let input = json!({ "command": format!("ls Ideas {round}"), "description": "List the Ideas folder" });
                let tool = json!({ "type": "tool_use", "id": format!("toolu_{}", short()), "name": "Bash", "input": input });
                self.emit(json!({ "type": "assistant", "message": { "id": format!("msg_tool_{}", short()), "role": "assistant", "content": [tool], "usage": { "input_tokens": 900, "output_tokens": 40, "cache_read_input_tokens": 9000, "cache_creation": { "ephemeral_1h_input_tokens": 120, "ephemeral_5m_input_tokens": 0 } } } }));
                // The CLI asks only outside bypassPermissions.
                let mode = self.state.lock().unwrap().mode.clone();
                let answer = if mode == "bypassPermissions" {
                    json!({ "behavior": "allow", "bypassed": true })
                } else {
                    self.request(json!({ "subtype": "can_use_tool", "tool_name": "Bash", "input": input, "tool_use_id": tool["id"],
                        "permission_suggestions": [{ "type": "addRules", "rules": [{ "toolName": "Bash", "ruleContent": "ls Ideas:*" }], "behavior": "allow", "destination": "localSettings" }] }))
                };
                log(json!({ "type": "permission", "answer": answer, "permissionMode": mode }));
                let allowed = answer["behavior"] == "allow";
                self.emit(json!({ "type": "user", "message": { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": tool["id"], "content": if allowed { "Garden.md" } else { "Denied" }, "is_error": !allowed }] } }));
                if !self.interrupted() {
                    self.say(if allowed { "The folder contains Garden.md." } else { "You declined the command." }, 5, false, false);
                }
            }
        }
        if prompt.contains("EDIT NOTE") && !self.interrupted() {
            let file = std::env::current_dir().unwrap_or_default().join("Ideas/Videos.md");
            let old = "  - https://youtu.be/PaCmpygFfXo?si=nUu9hx1SOuLreCG7\n";
            let new = "  - https://youtu.be/PaCmpygFfXo?si=nUu9hx1SOuLreCG7\n  - Part 2: MLP — https://www.youtube.com/watch?v=TCH_1BHY58I\n  - Part 3: Activations & Gradients, BatchNorm — https://www.youtube.com/watch?v=P6sfmUTpUmc\n  - Part 4: Becoming a Backprop Ninja — https://www.youtube.com/watch?v=q8SA3rM6ckI\n  - Part 5: Building a WaveNet — https://www.youtube.com/watch?v=t3YJ5hKiMQ0\n";
            let input = json!({ "file_path": file.display().to_string(), "old_string": old, "new_string": new });
            let tool = json!({ "type": "tool_use", "id": format!("toolu_{}", short()), "name": "Edit", "input": input });
            self.emit(json!({ "type": "assistant", "message": { "id": format!("msg_tool_{}", short()), "role": "assistant", "content": [tool] } }));
            let mode = self.state.lock().unwrap().mode.clone();
            let answer = if mode == "bypassPermissions" || mode == "acceptEdits" {
                json!({ "behavior": "allow", "bypassed": true })
            } else {
                self.request(json!({ "subtype": "can_use_tool", "tool_name": "Edit", "input": input, "tool_use_id": tool["id"] }))
            };
            log(json!({ "type": "permission", "answer": answer, "permissionMode": mode }));
            let allowed = answer["behavior"] == "allow";
            let written = allowed
                && std::fs::read_to_string(&file)
                    .is_ok_and(|text| text.contains(old) && std::fs::write(&file, text.replacen(old, new, 1)).is_ok());
            let result = if written { format!("The file {} has been updated successfully.", file.display()) } else { "Denied".into() };
            self.emit(json!({ "type": "user", "message": { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": tool["id"], "content": result, "is_error": !written }] } }));
            // Claude goes on working after an edit, so the live work log shows it.
            sleep(1500);
            if !self.interrupted() {
                said = self.say(if written { "I added parts 2 and 3." } else { "You declined the edit." }, 5, false, false);
            }
        }
        if prompt.contains("SUBAGENT") && !self.interrupted() {
            said = self.subagent();
        }
        if prompt.contains("BACKGROUND") && !self.interrupted() {
            said = self.background();
        }
        if prompt.contains("AWAY AGENT") && !self.interrupted() {
            said = self.away_agent();
        }
        self.finish(&prompt, &said);
    }

    /// A Task subagent: launched, working in its own conversation, finished.
    fn subagent(&self) -> String {
        let tool = format!("toolu_{}", short());
        let task = format!("task_{}", short());
        let input = json!({ "description": "Find garden sources", "prompt": "Find three sources about gardening in the vault.", "subagent_type": "general-purpose" });
        self.emit(json!({ "type": "assistant", "message": { "id": format!("msg_tool_{}", short()), "role": "assistant", "content": [{ "type": "tool_use", "id": tool, "name": "Task", "input": input }] } }));
        self.emit(json!({ "type": "system", "subtype": "task_started", "task_id": task, "tool_use_id": tool, "description": "Find garden sources", "subagent_type": "general-purpose",
            "prompt": "Find three sources about gardening in the vault.", "task_type": "local_agent", "is_backgrounded": false, "spawn_depth": 1 }));
        self.emit_child(json!({ "type": "assistant", "message": { "id": format!("msg_{}", short()), "role": "assistant", "content": [{ "type": "text", "text": "I’ll look through the garden notes." }] } }), &tool);
        let read = format!("toolu_{}", short());
        self.emit_child(json!({ "type": "assistant", "message": { "id": format!("msg_{}", short()), "role": "assistant", "content": [{ "type": "tool_use", "id": read, "name": "Read", "input": { "file_path": "Welcome.md" } }] } }), &tool);
        sleep(300);
        self.emit_child(json!({ "type": "user", "message": { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": read, "content": "# Welcome" }] } }), &tool);
        self.emit(json!({ "type": "system", "subtype": "task_progress", "task_id": task, "tool_use_id": tool, "description": "Find garden sources", "summary": "Reading Welcome.md", "last_tool_name": "Read",
            "usage": { "total_tokens": 1200, "tool_uses": 1, "duration_ms": 600 } }));
        // Long enough to be seen working.
        for _ in 0..60 {
            if self.interrupted() || self.state.lock().unwrap().stopped.contains(&task) {
                break;
            }
            sleep(25);
        }
        let stopped = self.state.lock().unwrap().stopped.contains(&task);
        if !stopped {
            self.emit_child(json!({ "type": "assistant", "message": { "id": format!("msg_{}", short()), "role": "assistant", "content": [{ "type": "text", "text": "Found three sources: Garden.md, Welcome.md and the Ideas folder." }] } }), &tool);
        }
        let status = if stopped { "stopped" } else { "completed" };
        let summary = if stopped { "Stopped." } else { "Found three sources." };
        self.emit(json!({ "type": "system", "subtype": "task_notification", "task_id": task, "tool_use_id": tool, "status": status, "summary": summary, "output_file": "",
            "usage": { "total_tokens": 2400, "tool_uses": 2, "duration_ms": 1800 } }));
        self.emit(json!({ "type": "user", "message": { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": tool, "content": summary }] } }));
        self.say(if stopped { "The subagent was stopped." } else { "The subagent found three sources." }, 5, false, false)
    }

    /// A background agent (`run_in_background`): the reply ends while it
    /// works, reporting progress, for `FAKE_CLAUDE_BACKGROUND_MS` (2.5 s).
    fn away_agent(&self) -> String {
        let tool = format!("toolu_{}", short());
        let task = format!("task_{}", short());
        let input = json!({ "description": "Survey the garden notes", "prompt": "Survey every garden note and list the open questions.", "subagent_type": "general-purpose", "run_in_background": true });
        self.emit(json!({ "type": "assistant", "message": { "id": format!("msg_tool_{}", short()), "role": "assistant", "content": [{ "type": "tool_use", "id": tool, "name": "Task", "input": input }] } }));
        self.emit(json!({ "type": "system", "subtype": "task_started", "task_id": task, "tool_use_id": tool, "description": "Survey the garden notes", "subagent_type": "general-purpose",
            "prompt": "Survey every garden note and list the open questions.", "task_type": "local_agent", "is_backgrounded": true, "spawn_depth": 1 }));
        self.emit(json!({ "type": "user", "message": { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": tool, "content": format!("Async agent launched with ID: {task}") }] } }));
        let worker = self.clone();
        std::thread::spawn(move || {
            let steps = ["Reading Garden.md", "Reading Welcome.md", "Comparing the open questions"];
            let total = background_ms();
            for (index, step) in steps.iter().enumerate() {
                if worker.state.lock().unwrap().stopped.contains(&task) {
                    break;
                }
                worker.emit(json!({ "type": "system", "subtype": "task_progress", "task_id": task, "tool_use_id": tool, "description": "Survey the garden notes", "summary": step, "last_tool_name": "Read",
                    "usage": { "total_tokens": 1200 * (index + 1), "tool_uses": index + 1, "duration_ms": 600 } }));
                for _ in 0..(total / 25 / steps.len() as u64) {
                    if worker.state.lock().unwrap().stopped.contains(&task) {
                        break;
                    }
                    sleep(25);
                }
            }
            let stopped = worker.state.lock().unwrap().stopped.contains(&task);
            worker.emit(json!({ "type": "system", "subtype": "task_notification", "task_id": task, "tool_use_id": tool, "status": if stopped { "stopped" } else { "completed" },
                "summary": if stopped { "Stopped." } else { "Listed four open questions." }, "output_file": "" }));
        });
        self.say("An agent is surveying the garden in the background.", 5, false, false)
    }

    /// A background command: the reply ends while it runs; when it
    /// finishes, Claude goes on by itself.
    fn background(&self) -> String {
        let tool = format!("toolu_{}", short());
        let task = format!("bash_{}", short());
        self.emit(json!({ "type": "assistant", "message": { "id": format!("msg_tool_{}", short()), "role": "assistant", "content": [{ "type": "tool_use", "id": tool, "name": "Bash", "input": { "command": "npm test", "run_in_background": true, "description": "Run the tests" } }] } }));
        self.emit(json!({ "type": "system", "subtype": "task_started", "task_id": task, "tool_use_id": tool, "description": "npm test", "task_type": "local_bash", "is_backgrounded": true }));
        self.emit(json!({ "type": "system", "subtype": "background_tasks_changed", "tasks": [{ "task_id": task, "task_type": "local_bash", "description": "npm test" }] }));
        self.emit(json!({ "type": "user", "message": { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": tool, "content": format!("Command running in background with ID: {task}") }] } }));
        let worker = self.clone();
        std::thread::spawn(move || {
            for _ in 0..background_ms() / 25 {
                if worker.state.lock().unwrap().stopped.contains(&task) {
                    break;
                }
                sleep(25);
            }
            let stopped = worker.state.lock().unwrap().stopped.contains(&task);
            worker.emit(json!({ "type": "system", "subtype": "task_notification", "task_id": task, "tool_use_id": tool, "status": if stopped { "stopped" } else { "completed" },
                "summary": if stopped { "npm test was stopped" } else { "npm test exited with code 0" }, "output_file": "" }));
            worker.emit(json!({ "type": "system", "subtype": "background_tasks_changed", "tasks": [] }));
            if stopped {
                return;
            }
            // Claude takes the result as a turn of its own.
            while worker.state.lock().unwrap().running {
                sleep(25);
            }
            worker.state.lock().unwrap().running = true;
            let said = worker.say("The tests passed.", 5, false, false);
            worker.result(true, &said, &[]);
            worker.state.lock().unwrap().running = false;
        });
        self.say("The tests are running in the background.", 5, false, false)
    }

    fn finish(&self, prompt: &str, reply: &str) {
        if self.interrupted() {
            // The CLI saves entries as they come: a stopped reply that wrote any stays in the session.
            let wrote = {
                let state = self.state.lock().unwrap();
                state.last != state.turn_start
            };
            if wrote {
                self.remember(prompt);
            }
            self.result(false, "", &["Request interrupted by user"]);
        } else {
            self.remember(prompt);
            self.result(true, reply, &[]);
        }
    }

    fn control(&self, request_id: &str, request: Value) {
        let subtype = request["subtype"].as_str().unwrap_or("").to_owned();
        log(json!({ "type": "control", "subtype": subtype, "request": request }));
        match subtype.as_str() {
            "initialize" => {
                let state = self.state.lock().unwrap();
                let parked = request["sdkMcpServerManifests"].get("second-brain").map(|_| json!({ "second-brain": "parked" }));
                let response = json!({
                    "commands": [{ "name": "compact", "description": "Clear conversation history but keep a summary in context", "argumentHint": "" }, { "name": "brain", "description": "Works with the vault", "argumentHint": "" }],
                    "agents": [], "output_style": "default", "available_output_styles": ["default"],
                    "models": [
                        { "value": "default", "resolvedModel": "claude-opus-5-5", "displayName": "Default (recommended)", "description": "Opus 5.5", "supportsEffort": true, "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"], "supportsFastMode": true },
                        { "value": "opus", "resolvedModel": "claude-opus-5-5", "displayName": "Opus 5.5", "description": "For complex work", "supportsEffort": true, "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"], "supportsFastMode": true },
                        { "value": "sonnet", "resolvedModel": "claude-sonnet-5-5", "displayName": "Sonnet 5.5", "description": "Most efficient", "supportsEffort": true, "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"] },
                        { "value": "haiku", "resolvedModel": "claude-haiku-4-5", "displayName": "Haiku 4.5", "description": "Fastest" }
                    ],
                    "account": { "email": "test@example.com", "subscriptionType": "Claude Max", "tokenSource": "claude.ai", "apiProvider": "firstParty" },
                    "claude_code_version": std::env::var("FAKE_CLAUDE_VERSION").unwrap_or_else(|_| "2.1.318".into()),
                    "current_permission_mode": state.mode,
                    "pid": std::process::id(),
                    "sdk_mcp_manifests_parked": parked,
                });
                drop(state);
                // Like the CLI, the MCP client connects alongside the answer.
                if self.declared() && request["sdkMcpServers"].as_array().is_some_and(|s| s.iter().any(|n| n == "second-brain")) {
                    let worker = self.clone();
                    std::thread::spawn(move || worker.connect());
                }
                self.reply(request_id, response);
            }
            "mcp_status" => {
                let servers: Vec<Value> = self.state.lock().unwrap().mcp.iter().map(|(status, tools)| json!({ "name": "second-brain", "status": status, "serverInfo": { "name": "second-brain" }, "scope": "dynamic", "source": "sdk",
                    "tools": tools.iter().map(|t| json!({ "name": t })).collect::<Vec<_>>() })).collect();
                let pending: Vec<Value> = if self.declared() && servers.is_empty() { vec![json!({ "name": "second-brain", "status": "pending" })] } else { Vec::new() };
                self.reply(request_id, json!({ "mcpServers": if servers.is_empty() { pending } else { servers } }));
            }
            "get_context_usage" => {
                let window = if self.model().ends_with("[1m]") { 1_000_000 } else { 200_000 };
                // 18,181 tokens before any message, as 2.1.302 reports, 12,000 a remembered
                // turn, and 8,000 left by a compaction.
                let turns = self.state.lock().unwrap().turns.clone();
                let context = self.state.lock().unwrap().context;
                let used = if let Some(context) = context { context } else { match turns.iter().rposition(|(prompt, _)| prompt == "/compact") {
                    Some(at) => 8_000 + 12_000 * (turns.len() - at - 1) as i64,
                    None => 18_181 + 12_000 * turns.len() as i64,
                } };
                self.reply(request_id, json!({ "categories": [], "totalTokens": used, "maxTokens": window, "rawMaxTokens": window, "percentage": used * 100 / window, "model": self.model() }));
            }
            "get_usage" => {
                self.reply(request_id, json!({ "session": { "total_cost_usd": 0 }, "subscription_type": "max", "rate_limits_available": true,
                    // Resets a little ahead, so the Usage page shows a pace.
                    "rate_limits": { "five_hour": { "utilization": 12, "resets_at": (chrono::Utc::now() + chrono::Duration::hours(2)).to_rfc3339() }, "seven_day": { "utilization": 35, "resets_at": (chrono::Utc::now() + chrono::Duration::days(3)).to_rfc3339() } } }));
            }
            "reload_skills" => {
                self.reply(request_id, json!({ "skills": [{ "name": "brain", "description": "Works with the vault's notes" }, { "name": "dataviz", "description": "Charts and graphs" }] }));
            }
            "set_model" => {
                let model = request["model"].as_str().filter(|m| *m != "default").unwrap_or("default").to_owned();
                self.state.lock().unwrap().model = model;
                self.reply(request_id, json!({}));
            }
            "set_permission_mode" => {
                let mode = request["mode"].as_str().unwrap_or("default").to_owned();
                self.state.lock().unwrap().mode = mode.clone();
                self.reply(request_id, json!({ "mode": mode }));
            }
            "interrupt" => {
                // The turn stops; permission prompts still open are withdrawn.
                let asking: Vec<(String, Option<Sender<Value>>)> = {
                    let mut state = self.state.lock().unwrap();
                    state.interrupted = true;
                    let ids = std::mem::take(&mut state.asking);
                    ids.into_iter().map(|id| { let waiter = state.pending.remove(&id); (id, waiter) }).collect()
                };
                for (id, waiter) in asking {
                    self.send(json!({ "type": "control_cancel_request", "request_id": id }));
                    if let Some(waiter) = waiter {
                        let _ = waiter.send(json!({ "behavior": "deny", "message": "cancelled" }));
                    }
                }
                self.reply(request_id, json!({ "still_queued": [] }));
            }
            "stop_task" => {
                let task = request["task_id"].as_str().unwrap_or("").to_owned();
                self.state.lock().unwrap().stopped.push(task);
                self.reply(request_id, json!({}));
            }
            other => self.send(json!({ "type": "control_response", "response": { "subtype": "error", "request_id": request_id, "error": format!("Unsupported control request: {other}") } })),
        }
    }
}

/// The same long Markdown reply as fake-codex's.
fn long_reply(words: usize) -> String {
    let sentences = [
        "Evergreen notes grow slowly, and each one links to the ideas around it so the garden becomes a map.",
        "A **reading list** is only useful when it says why each book is on it and what question it answers.",
        "The `index` note keeps the [[Ideas/Garden|garden]] tidy, and ==highlights== mark what still needs work.",
        "When a note splits in two, both halves keep the links that pointed at the original, so nothing is lost.",
    ];
    let mut out = String::new();
    let mut section = 0;
    while out.split_whitespace().count() < words {
        section += 1;
        out.push_str(&format!("## Section {section}\n\n"));
        for paragraph in 0..3 {
            for s in 0..4 {
                out.push_str(sentences[(section + paragraph + s) % sentences.len()]);
                out.push(' ');
            }
            out.push_str("\n\n");
        }
        out.push_str("- First point about the garden\n- Second point, with `code`\n  - A nested detail\n\n");
    }
    out
}

/// A title run (`-p --output-format json --json-schema …`, the prompt on
/// stdin): answers with the last `TITLE[words]` in the prompt (none: an
/// empty title); TITLEDELAY first waits 3 s, TITLEBROKEN fails as the CLI does.
fn title_run(args: &[String]) {
    let mut prompt = String::new();
    let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut prompt);
    log(json!({ "type": "title", "args": args, "cwd": std::env::current_dir().ok(), "prompt": prompt }));
    if prompt.contains("TITLEDELAY") {
        std::thread::sleep(Duration::from_millis(3000));
    }
    if prompt.contains("TITLEBROKEN") {
        println!(
            "{}",
            json!({ "type": "result", "subtype": "error_during_execution", "is_error": true, "result": "The model is unavailable." })
        );
        std::process::exit(1);
    }
    let title = fake_title(&prompt);
    let schema = args.iter().position(|a| a == "--json-schema").and_then(|i| args.get(i + 1)).map(String::as_str).unwrap_or("");
    let answer = fake_answer(&prompt, schema, &title);
    println!(
        "{}",
        json!({ "type": "result", "subtype": "success", "is_error": false, "result": answer.to_string(), "structured_output": answer })
    );
}

/// The answer object: `{"title"}`, and for a note-suggestion schema (one
/// asking for `tags`) the prompt's last `TAGS[a,b]` and `RELATED[A|B]`.
fn fake_answer(prompt: &str, schema: &str, title: &str) -> serde_json::Value {
    if !schema.contains("\"tags\"") {
        return json!({ "title": title });
    }
    let list = |marker: &str, split: char| -> Vec<String> {
        let inside = prompt
            .rmatch_indices(marker)
            .find_map(|(at, _)| {
                prompt[at + marker.len()..].find(']').map(|end| prompt[at + marker.len()..at + marker.len() + end].to_owned())
            })
            .unwrap_or_default();
        inside.split(split).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
    };
    json!({ "title": title, "tags": list("TAGS[", ','), "related": list("RELATED[", '|') })
}

/// The last `TITLE[…]` in a title prompt.
fn fake_title(prompt: &str) -> String {
    prompt
        .rmatch_indices("TITLE[")
        .find_map(|(at, _)| prompt[at + 6..].find(']').map(|end| prompt[at + 6..at + 6 + end].to_owned()))
        .unwrap_or_default()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut options = Options::default();
    let reject = std::env::var("FAKE_CLAUDE_REJECT").ok();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        let known = VALUED.contains(&arg.as_str()) || SWITCHES.contains(&arg.as_str());
        if !known || reject.as_deref() == Some(arg.as_str()) {
            eprintln!("error: unknown option '{arg}'");
            std::process::exit(1);
        }
        if VALUED.contains(&arg.as_str()) {
            options.values.insert(arg.clone(), args.get(i + 1).cloned().unwrap_or_default());
            i += 2;
        } else {
            options.switches.push(arg.clone());
            i += 1;
        }
    }
    if options.get("--json-schema").is_some() {
        title_run(&args);
        return;
    }
    let fork = options.has("--fork-session");
    let session = match (options.get("--resume"), fork) {
        (Some(_), true) | (None, _) => options.get("--session-id").map(str::to_owned).unwrap_or_else(uuid),
        (Some(resume), false) => resume.to_owned(),
    };
    log(
        json!({ "type": "launch", "pid": std::process::id(), "args": args, "session": session, "model": options.get("--model"), "effort": options.get("--effort"), "permissionMode": options.get("--permission-mode"), "addDir": options.get("--add-dir"),
        "settings": options.get("--settings"), "resume": options.get("--resume"), "resumeSessionAt": options.get("--resume-session-at"), "forkSession": fork,
        "append": options.get("--append-system-prompt").is_some(), "cwd": std::env::current_dir().ok() }),
    );
    let mut turns = Vec::new();
    if let Some(resume) = options.get("--resume") {
        let Some(known) = load(resume) else {
            eprintln!("No conversation found with session ID: {resume}");
            println!(
                "{}",
                json!({ "type": "result", "subtype": "error_during_execution", "is_error": true, "num_turns": 0, "session_id": resume, "errors": [format!("No conversation found with session ID: {resume}")] })
            );
            std::process::exit(1);
        };
        // Resuming at an entry keeps the turns up to it.
        turns = match options.get("--resume-session-at") {
            Some(at) => known.iter().position(|(_, last)| last == at).map(|end| known[..=end].to_vec()).unwrap_or_default(),
            None => known,
        };
    }
    let state = State {
        model: options.get("--model").unwrap_or("default").to_owned(),
        mode: options.get("--permission-mode").unwrap_or("default").to_owned(),
        turns,
        ..Default::default()
    };
    let fake =
        Fake { out: Arc::new(Mutex::new(std::io::stdout())), state: Arc::new(Mutex::new(state)), options: Arc::new(options), session };
    // Turns run one at a time, in order, on their own thread.
    let (turns, queue) = mpsc::channel::<Value>();
    let worker = fake.clone();
    std::thread::spawn(move || {
        while let Ok(message) = queue.recv() {
            worker.turn(message);
        }
    });
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        match message["type"].as_str().unwrap_or("") {
            "control_request" => {
                let id = message["request_id"].as_str().unwrap_or("").to_owned();
                let worker = fake.clone();
                let request = message["request"].clone();
                // Answered off the reading thread, as a request can wait on the host (an MCP handshake).
                std::thread::spawn(move || worker.control(&id, request));
            }
            "control_response" => {
                let response = &message["response"];
                let id = response["request_id"].as_str().unwrap_or("");
                if let Some(waiter) = fake.state.lock().unwrap().pending.remove(id) {
                    let _ = waiter.send(response["response"].clone());
                }
            }
            "user" => {
                // A steer joins the running turn; with none running it is the next turn.
                let steer = message["priority"] == "next" && fake.state.lock().unwrap().running;
                if steer {
                    let text = message["message"]["content"]
                        .as_array()
                        .map(|b| b.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"))
                        .unwrap_or_default();
                    let images = message["message"]["content"]
                        .as_array()
                        .map(|b| b.iter().filter(|b| b["type"] == "image" && b["source"]["type"] == "base64").count())
                        .unwrap_or(0);
                    log(
                        json!({ "type": "steer", "text": text.chars().take(200).collect::<String>(), "uuid": message["uuid"], "images": images }),
                    );
                    fake.state.lock().unwrap().steered = Some(text);
                } else {
                    let _ = turns.send(message);
                }
            }
            _ => {}
        }
    }
    // Stdin closed: the CLI exits (unless asked to outlive it, as the real one does mid-turn).
    if OUTLIVE.load(std::sync::atomic::Ordering::SeqCst) {
        sleep(30_000);
    }
}
