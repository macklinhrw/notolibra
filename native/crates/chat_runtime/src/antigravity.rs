//! The Antigravity driver: chats run in Google Antigravity's CLI through the
//! Agent Client Protocol (`agy acp`: JSON-RPC 2.0, one message per line on
//! stdio), signed in with the user's own Google account. Behaviour follows
//! T3 Code's Antigravity adapter (upstream `f10e1eb`,
//! `AntigravityAdapterV2.ts`, `AntigravityAcpSupport.ts`,
//! `AntigravityProtocol.ts`, `AntigravityProvider.ts`, MIT; behaviour only)
//! and Macklin's own Rust port in Libra (`libra-agent-core`
//! `provider/antigravity.rs`, `903a608`), rewritten for this runtime's
//! threads and events. Design in docs/native-chat.md, D16.
//!
//! - **One `agy acp` per chat**, in the vault, with the user's own profile
//!   (`~/.gemini`, or `GEMINI_HOME`). `initialize`, then `session/new` with
//!   our instructions appended to agy's system prompt
//!   (`_meta.antigravity.systemPrompt.append`, which agy advertises) and the
//!   app tools as an HTTP MCP server (`mcp_http`), or `session/resume`.
//! - **A turn** is one `session/prompt`; it ends when that prompt is
//!   answered (`stopReason`). A message sent while one runs is another
//!   prompt, which agy (1.5 and later) takes into the running turn: the
//!   first prompt is answered at once and the last one ends the turn.
//! - **Permissions.** The session stays in agy's `default` mode, which asks
//!   before edits and commands, and the chat's mode answers there (T3's
//!   `antigravityPermissionDisposition`), so a change applies to the next
//!   request; Auto switches agy to its own `auto` mode, whose requests are
//!   then the user's to decide. agy's questions (`interaction_*` calls)
//!   arrive the same way and become questions.
//! - **History.** ACP can neither cut nor fork a session: a rewind, a fork
//!   or a session agy lost starts a fresh one, told the chat's conversation
//!   so far before the next message (`SessionSpec::history`).

use crate::codex::Sink;
use crate::process::{self, Launch, Process};
use crate::tools::Tools;
use crate::transport::{Connection, Incoming, RpcError};
use chat_model::*;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The version this driver was checked against (the recorded turns in
/// `tests/fixtures/antigravity`, November 22, 2026).
pub const TESTED: &str = "1.5.13";
const START_LIMIT: Duration = Duration::from_secs(45);
const REQUEST_LIMIT: Duration = Duration::from_secs(30);
/// How long a status probe waits for agy's command list after `session/new`.
const COMMANDS_WAIT: Duration = Duration::from_millis(1500);
/// A tool's output kept on its row.
const OUTPUT_LIMIT: usize = 20_000;

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

fn clip(value: Option<String>, limit: usize) -> Option<String> {
    let value = value?;
    let count = value.chars().count();
    if count <= limit {
        return Some(value);
    }
    let head: String = value.chars().take(limit).collect();
    Some(format!("{head}\n… {} more characters", count - limit))
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { TABLE[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[n as usize & 63] as char } else { '=' });
    }
    out
}

/// A version as numbers (`1.5.13`).
fn version_parts(version: &str) -> Option<(u32, u32, u32)> {
    let mut parts = version.trim().trim_start_matches('v').split(['.', '-', ' ']).map(|p| p.parse::<u32>().ok());
    Some((parts.next()??, parts.next()??, parts.next().flatten().unwrap_or(0)))
}

/// Refuses an agy older than the chat runs.
fn check_version(version: &str) -> Result<(), String> {
    let oldest = version_parts(chat_model::models::ANTIGRAVITY_OLDEST);
    match (version_parts(version), oldest) {
        (Some(found), Some(oldest)) if found < oldest => Err(format!(
            "Antigravity {version} is too old for this app: it needs {} or later ({TESTED} was tested). Update it with `agy update`, then check again.",
            chat_model::models::ANTIGRAVITY_OLDEST
        )),
        _ => Ok(()),
    }
}

/// A notice when agy is outside the tested range.
pub fn version_notice(version: &str) -> Option<String> {
    let (found, tested) = (version_parts(version)?, version_parts(TESTED)?);
    if found < tested {
        Some(format!(
            "Antigravity {version} is older than the version this chat was tested with ({TESTED}). Update it with `agy update` if something doesn’t work."
        ))
    } else if (found.0, found.1) != (tested.0, tested.1) {
        Some(format!(
            "Antigravity {version} is newer than the version this chat was tested with ({TESTED}). It should work; if something doesn’t, this app may need an update."
        ))
    } else {
        None
    }
}

/// agy's stderr: its error lines.
pub fn antigravity_stderr(raw: &str) -> Option<String> {
    let line = raw.trim();
    let lower = line.to_ascii_lowercase();
    (!line.is_empty() && ["error", "fatal", "panic", "failed"].iter().any(|w| lower.contains(w))).then(|| line.chars().take(400).collect())
}

fn exit_reason(process: &Process) -> String {
    let code = process.exit_code().flatten();
    let detail = process.recent_errors.lock().unwrap().last().cloned();
    match (code, detail) {
        (_, Some(detail)) => format!("Antigravity stopped: {detail}"),
        (Some(code), None) => format!("Antigravity exited (code {code})."),
        (None, None) => "Antigravity stopped.".into(),
    }
}

/// What to do about a refused sign-in, in words.
const SIGN_IN: &str =
    "Antigravity isn’t signed in. Run `agy` in a terminal and sign in with Google (or `agy acp --login`), then check again.";

/// Whether an ACP error means agy has no sign-in (T3's
/// `isAntigravitySignInRequiredError`: `-32000` is ACP's "auth required").
fn needs_sign_in(error: &RpcError) -> bool {
    let message = error.message.to_ascii_lowercase();
    error.code == -32000
        || ["authentication required", "not authenticated", "unauthenticated", "sign in", "log in with google", "login required"]
            .iter()
            .any(|m| message.contains(m))
}

/// An ACP error in words.
fn describe(error: &RpcError) -> String {
    if needs_sign_in(error) {
        return SIGN_IN.into();
    }
    let message = error.message.trim();
    if message.is_empty() { "Antigravity reported an error.".into() } else { message.to_owned() }
}

/// The user's Antigravity profile (`GEMINI_HOME`, else `~/.gemini`).
fn gemini_home() -> Option<PathBuf> {
    std::env::var_os("GEMINI_HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".gemini")))
}

/// Removes what one of our own short sessions (a status probe, a title)
/// left in agy's history, once its process has stopped: its conversation
/// and its scratch folder, named by the id agy gave it (T3 removes its
/// probes' the same way, `removeAntigravitySessionFiles`). Chats' sessions
/// are never removed.
fn forget(session: &str) {
    if uuid::Uuid::parse_str(session).is_err() {
        return;
    }
    let Some(home) = gemini_home() else { return };
    let data = home.join("antigravity-cli");
    for suffix in ["", "-shm", "-wal"] {
        let _ = std::fs::remove_file(data.join("conversations").join(format!("{session}.db{suffix}")));
    }
    let _ = std::fs::remove_dir_all(data.join("brain").join(session));
}

/// Starts `agy acp` in `cwd`.
fn spawn(launch: &Launch, cwd: &Path) -> Result<process::Spawned, String> {
    process::spawn(launch, &["acp"], cwd, &[], antigravity_stderr)
}

/// `initialize`'s params: no client file system or terminal (agy reads and
/// writes the vault itself; advertising writes swaps its diff edits for
/// whole-file writes, T3 notes).
fn initialize_params() -> Value {
    json!({
        "protocolVersion": 1,
        "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
        "clientInfo": { "name": "notolibra", "title": "Notolibra", "version": env!("CARGO_PKG_VERSION") },
    })
}

fn agent_version(initialized: &Value) -> Option<String> {
    initialized.get("agentInfo").and_then(|i| text(i, "version"))
}

fn appends_system_prompt(initialized: &Value) -> bool {
    initialized.pointer("/agentCapabilities/_meta/antigravity/systemPrompt/append") == Some(&Value::Bool(true))
}

// ---- tool calls ----

/// The first of `keys` an input has.
fn arg(input: &Value, keys: &[&str]) -> Value {
    keys.iter().find_map(|k| input.get(*k).filter(|v| !v.is_null()).cloned()).unwrap_or(Value::Null)
}

/// The prefix agy gives the app tools' names (`mcp_<server>_<tool>`).
fn our_prefix() -> String {
    format!("mcp_{}_", crate::claude::MCP_SERVER)
}

/// An app tool a call names (agy's `mcp_second-brain_<tool>`, or its
/// `call_mcp_tool` with `ServerName` and `ToolName`).
fn our_tool(call: &Value) -> Option<String> {
    let input = call.get("rawInput").unwrap_or(&Value::Null);
    if let (Some(server), Some(tool)) = (text(input, "ServerName"), text(input, "ToolName")) {
        return (server == crate::claude::MCP_SERVER).then_some(tool);
    }
    let name = text(call, "name")
        .or_else(|| text(call, "title").and_then(|t| t.strip_prefix("Run ").map(|r| r.trim_end_matches('?').to_owned())))?;
    name.strip_prefix(&our_prefix()).map(str::to_owned)
}

fn strip_meta_args(value: &mut Value) {
    if let Some(map) = value.as_object_mut() {
        map.remove("toolSummary");
        map.remove("ServerName");
        map.remove("ToolName");
    }
}

/// An app tool call's normalized arguments (`rawInput` with agy's metadata
/// stripped, or `Arguments`/`arguments` unwrapped for `call_mcp_tool`).
fn our_tool_args(call: &Value) -> Value {
    let input = call.get("rawInput").filter(|v| v.is_object()).cloned().unwrap_or(json!({}));
    let mut args = input.get("Arguments").or_else(|| input.get("arguments")).cloned().unwrap_or(input);
    strip_meta_args(&mut args);
    args
}

/// The changed lines between two texts, after their shared head and tail.
fn changed(old: &str, new: &str) -> (String, String) {
    let (old, new): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    (old[head..old.len() - tail].join("\n"), new[head..new.len() - tail].join("\n"))
}

/// Whether a call is agy's subagent launch (`invoke_subagent`, older
/// `start_subagent`; T3's `classifyAntigravitySubagentToolCall`).
fn is_subagent(call: &Value) -> bool {
    let name = text(call, "name").unwrap_or_default();
    let title = text(call, "title").unwrap_or_default();
    let mcp = call.pointer("/_meta/is_mcp_tool_call") == Some(&Value::Bool(true));
    !mcp && (matches!(name.as_str(), "invoke_subagent" | "start_subagent")
        || ["Running start_subagent", "Run start_subagent?", "Running invoke_subagent", "Run invoke_subagent?", "Run invoke_subagent"]
            .contains(&title.as_str()))
}

/// A subagent launch's (title, prompt): one or several (`Subagents`).
fn subagent_launch(call: &Value) -> (String, String) {
    let input = call.get("rawInput").unwrap_or(&Value::Null);
    let launches: Vec<&Value> = match input.get("Subagents").and_then(Value::as_array) {
        Some(many) => many.iter().collect(),
        None => vec![input],
    };
    let roles: Vec<String> = launches.iter().filter_map(|l| text(l, "Role").or_else(|| text(l, "role"))).collect();
    let prompts: Vec<String> = launches.iter().filter_map(|l| text(l, "Prompt").or_else(|| text(l, "prompt"))).collect();
    let title = if roles.is_empty() { "Subagent".to_owned() } else { roles.join(", ") };
    (title, prompts.join("\n\n"))
}

/// A tool call's output: its text content, else the raw output's text
/// (a command's output after agy's timing header).
fn call_output(call: &Value) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for block in list(call, "content") {
        if text(block, "type").as_deref() == Some("content")
            && let Some(t) = block.get("content").and_then(|c| text(c, "text"))
        {
            parts.push(t);
        }
    }
    let raw = call.get("rawOutput");
    let found = if !parts.is_empty() {
        Some(parts.join("\n"))
    } else {
        match raw {
            Some(Value::String(s)) => Some(s.clone()),
            Some(raw @ Value::Object(_)) => ["output", "stdout", "content", "result", "text", "stderr"].iter().find_map(|k| text(raw, k)),
            _ => None,
        }
    };
    let found = found?;
    let body = found.split_once("Command output:\n").map(|(_, rest)| rest.to_owned()).unwrap_or(found);
    let body = body.replace("\r\n", "\n");
    (!body.trim().is_empty()).then_some(body)
}

/// An agy tool call as a work-log row, renamed to Claude's tool (and its
/// argument names) so every provider's log reads the same
/// (`claude::describe_tool`). agy 1.5 names its tools `read_file`,
/// `write_file`, `replace_file_content`, `run_command`, `grep_search`,
/// `find_by_name`, `list_dir`, `search_web`, `read_url_content`; older ones
/// `view_file` and `write_to_file`. A call carries `kind` (ACP's: read,
/// edit, execute, search, fetch, other), a title and `locations`.
pub fn describe_tool(call: &Value, status: ActivityStatus, id: &str) -> RuntimeItem {
    let input = call.get("rawInput").filter(|v| v.is_object()).cloned().unwrap_or(json!({}));
    let name = text(call, "name").unwrap_or_default();
    let kind = text(call, "kind").unwrap_or_default();
    let title = text(call, "title").unwrap_or_default();
    let location = list(call, "locations").first().and_then(|l| text(l, "path"));
    let path = || {
        let found = arg(&input, &["AbsolutePath", "Path", "TargetFile", "FilePath", "path", "file_path", "absolute_path"]);
        if found.is_null() { location.clone().map(Value::String).unwrap_or(Value::Null) } else { found }
    };
    if let Some(tool) = our_tool(call) {
        let args = our_tool_args(call);
        return crate::claude::describe_tool(&format!("mcp__{}__{tool}", crate::claude::MCP_SERVER), &args, status, id);
    }
    // An edit's diff (ACP's `diff` content: the file before and after) is the change shown.
    let diff = list(call, "content").iter().find(|c| text(c, "type").as_deref() == Some("diff")).cloned();
    let (claude, args) = match name.as_str() {
        "read_file" | "view_file" | "view_file_outline" | "view_code_item" => ("Read", json!({ "file_path": path() })),
        "run_command" => ("Bash", json!({ "command": arg(&input, &["CommandLine", "command_line", "commandLine", "command"]) })),
        "grep_search" => (
            "Grep",
            json!({ "pattern": arg(&input, &["Query", "query", "Pattern", "pattern"]), "path": arg(&input, &["SearchPath", "SearchDirectory", "path"]) }),
        ),
        "find_by_name" => {
            ("Glob", json!({ "pattern": arg(&input, &["Pattern", "pattern", "Query"]), "path": arg(&input, &["SearchDirectory", "path"]) }))
        }
        "list_dir" => ("LS", json!({ "path": arg(&input, &["DirectoryPath", "Path", "path"]) })),
        "search_web" => ("WebSearch", json!({ "query": arg(&input, &["query", "Query"]) })),
        "read_url_content" => ("WebFetch", json!({ "url": arg(&input, &["Url", "url", "URL"]) })),
        _ if is_subagent(call) => {
            let (title, prompt) = subagent_launch(call);
            ("Task", json!({ "description": title, "prompt": prompt }))
        }
        _ if kind == "edit"
            || kind == "delete"
            || kind == "move"
            || matches!(
                name.as_str(),
                "write_file" | "write_to_file" | "replace_file_content" | "multi_replace_file_content" | "edit_file"
            ) =>
        {
            let file = diff.as_ref().and_then(|d| text(d, "path")).map(Value::String).unwrap_or_else(path);
            let new_file = diff.as_ref().is_some_and(|d| d.get("oldText").is_none_or(Value::is_null));
            let (old, new) = match &diff {
                Some(diff) => changed(&text(diff, "oldText").unwrap_or_default(), &text(diff, "newText").unwrap_or_default()),
                None => (String::new(), arg(&input, &["Content", "CodeContent", "content"]).as_str().unwrap_or_default().to_owned()),
            };
            let tool = if new_file { "Write" } else { "Edit" };
            let mut out = crate::claude::describe_tool(
                tool,
                &json!({ "file_path": file, "old_string": old, "new_string": new, "content": new }),
                status,
                id,
            );
            // The diff: removed lines, then added ones (none for an empty side).
            let lines = |s: &str, sign: char| s.lines().map(|l| format!("{sign}{l}")).collect::<Vec<_>>();
            let diff_text = [lines(&old, '-'), lines(&new, '+')].concat().join("\n");
            if let Some(first) = out.files.as_mut().and_then(|f| f.first_mut()) {
                first.diff = clip(Some(diff_text).filter(|d| !d.is_empty()), 8000);
            }
            return out;
        }
        _ => match kind.as_str() {
            "execute" => (
                "Bash",
                json!({ "command": arg(&input, &["CommandLine", "command"]).as_str().map(str::to_owned).unwrap_or(title.clone()) }),
            ),
            "read" => ("Read", json!({ "file_path": path() })),
            "fetch" => ("WebFetch", json!({ "url": arg(&input, &["Url", "url"]) })),
            "search" => ("Grep", json!({ "pattern": title.clone() })),
            _ => {
                let label = if let Some((server, tool)) = name.strip_prefix("mcp_").and_then(|rest| rest.split_once('_')) {
                    format!("{server} · {tool}")
                } else if !title.trim().is_empty() {
                    title.trim().trim_start_matches("Running ").trim_start_matches("Run ").trim_end_matches('?').to_owned()
                } else if !name.is_empty() {
                    name.clone()
                } else {
                    "Tool".into()
                };
                let mut out = RuntimeItem::new(id, Some(ActivityKind::Tool), status, label);
                out.detail = text(&input, "toolSummary");
                return out;
            }
        },
    };
    crate::claude::describe_tool(claude, &args, status, id)
}

// ---- the session's updates, translated ----

/// A tool call under way: everything agy has said about it so far.
#[derive(Debug, Default)]
struct Call {
    update: Value,
    started: bool,
    subagent: bool,
}

/// A request waiting on the user.
#[derive(Clone, Debug, PartialEq)]
pub enum Waiting {
    /// A permission: the request's JSON-RPC id, its options, and what
    /// "Allow for this chat" remembers.
    Permission { rpc: Value, options: Vec<Value>, key: String },
    /// One of agy's questions: its id, and each choice's label and option id.
    Question { rpc: Value, question: String, choices: Vec<(String, String)> },
}

/// agy's session updates as runtime events, for one chat's session. It
/// keeps what a turn needs to know (its open text, thoughts and tool calls,
/// the meter), with no I/O, so the recorded sessions test it.
#[derive(Debug, Default)]
pub struct Translator {
    /// The turn under way (our id for it).
    pub turn: Option<String>,
    /// The turn is a /compact.
    compaction: bool,
    pub interrupted: bool,
    calls: HashMap<String, Call>,
    /// Tool call ids already completed/failed in this turn, so repeated
    /// completions from agy don't emit duplicates or clobber a step's output.
    finished_calls: HashSet<String>,
    /// App tool outcomes recorded by `mcp_http` before agy gets the HTTP
    /// response (`agy acp` omits or summarizes MCP outputs in `tool_call_update`).
    app_outcomes: Vec<crate::mcp_http::CallOutcome>,
    /// The reply text or thought being streamed: its item id and text so far.
    text: Option<(String, String)>,
    thought: Option<(String, String)>,
    segment: u64,
    /// The meter: context used and its size (`usage_update`).
    pub used: Option<i64>,
    pub size: Option<i64>,
    /// agy's `/` commands and skills (`available_commands_update`).
    pub commands: Vec<ChatSkill>,
    /// agy's config options (model, thinking level, mode) as last reported.
    pub config: Vec<Value>,
    pub waiting: HashMap<String, Waiting>,
}

impl Translator {
    /// A new turn: a prompt (or /compact) about to be sent with this id.
    pub fn begin(&mut self, turn: &str, compaction: bool) -> Vec<RuntimeEvent> {
        self.turn = Some(turn.to_owned());
        self.compaction = compaction;
        self.interrupted = false;
        self.calls.clear();
        self.finished_calls.clear();
        self.app_outcomes.clear();
        self.text = None;
        self.thought = None;
        let mut out = vec![RuntimeEvent::TurnStarted { turn: turn.to_owned() }];
        if compaction {
            let mut item =
                RuntimeItem::new(compaction_id(turn), Some(ActivityKind::Compaction), ActivityStatus::Running, "Compacting context");
            item.tokens_before = self.used;
            out.push(RuntimeEvent::Item { phase: Phase::Started, turn: turn.to_owned(), item });
        }
        out
    }

    /// Ends the streamed reply text and thought, as rows of their own.
    fn close_segments(&mut self, out: &mut Vec<RuntimeEvent>) {
        let Some(turn) = self.turn.clone() else { return };
        if let Some((id, thought)) = self.thought.take() {
            let mut done = RuntimeItem::new(id, Some(ActivityKind::Reasoning), ActivityStatus::Completed, "Thought");
            done.detail = Some(thought.trim().to_owned()).filter(|t| !t.is_empty());
            out.push(RuntimeEvent::Item { phase: Phase::Completed, turn: turn.clone(), item: done });
        }
        if let Some((id, reply)) = self.text.take() {
            let mut done = RuntimeItem::new(id, None, ActivityStatus::Completed, "Assistant message");
            done.text = Some(reply);
            out.push(RuntimeEvent::Item { phase: Phase::Completed, turn, item: done });
        }
    }

    /// Ends the turn as its prompt was answered: `stop` (ACP's
    /// `stopReason`), or the prompt's error. Requests still waiting must be
    /// settled first (they are answers to agy).
    pub fn finish(&mut self, answer: Result<&Value, String>) -> Vec<RuntimeEvent> {
        let mut out = Vec::new();
        self.close_segments(&mut out);
        let Some(turn) = self.turn.take() else { return out };
        let stop = answer.as_ref().ok().and_then(|a| text(a, "stopReason"));
        let (state, error) = match (&answer, stop.as_deref()) {
            _ if self.interrupted => (TurnState::Interrupted, None),
            (Ok(_), Some("cancelled")) => (TurnState::Interrupted, None),
            (Ok(_), Some("refusal")) => (TurnState::Failed, Some("Antigravity’s model refused to continue this reply.".to_owned())),
            (Ok(_), _) => (TurnState::Completed, None),
            (Err(error), _) => (TurnState::Failed, Some(error.clone())),
        };
        if matches!(stop.as_deref(), Some("max_tokens" | "max_turn_requests")) {
            out.push(RuntimeEvent::Warning {
                message: "Antigravity stopped this reply at its length limit. Ask it to continue if it isn’t finished.".into(),
            });
        }
        // Steps still open end with the turn.
        let status = if state == TurnState::Completed { ActivityStatus::Completed } else { ActivityStatus::Failed };
        let mut open: Vec<(String, Call)> = self.calls.drain().filter(|(_, c)| c.started).collect();
        open.sort_by(|a, b| a.0.cmp(&b.0));
        for (id, call) in open {
            if text(&call.update, "status").as_deref().is_some_and(|s| matches!(s, "completed" | "failed")) {
                continue;
            }
            let mut done_status = status;
            let mut output = call_output(&call.update);
            if let Some(tool) = our_tool(&call.update)
                && let Some(outcome) = self.take_app_outcome(&tool, &call.update)
            {
                if !outcome.output.trim().is_empty() {
                    output = Some(outcome.output);
                }
                if !outcome.success {
                    done_status = ActivityStatus::Failed;
                }
            }
            if call.subagent {
                out.push(RuntimeEvent::Task(TaskEvent::Finished {
                    task: id.clone(),
                    status: if done_status == ActivityStatus::Completed { SubagentStatus::Completed } else { SubagentStatus::Stopped },
                    summary: clip(output.clone(), 4000),
                    tool_uses: None,
                    tokens: None,
                }));
            }
            let mut done = describe_tool(&call.update, done_status, &id);
            if done.kind != Some(ActivityKind::FileChange) && done.kind != Some(ActivityKind::Plan) {
                done.output = clip(output.or(done.output), OUTPUT_LIMIT);
            }
            out.push(RuntimeEvent::Item { phase: Phase::Completed, turn: turn.clone(), item: done });
        }
        if self.compaction {
            let (done, title) = match state {
                TurnState::Completed => (ActivityStatus::Completed, "Context compacted"),
                _ => (ActivityStatus::Failed, "Context compaction failed"),
            };
            let mut item = RuntimeItem::new(compaction_id(&turn), Some(ActivityKind::Compaction), done, title);
            item.tokens_before = self.used;
            out.push(RuntimeEvent::Item { phase: Phase::Completed, turn: turn.clone(), item });
        }
        out.push(RuntimeEvent::TurnCompleted { turn, state, error, anchor: None });
        self.compaction = false;
        self.interrupted = false;
        out
    }

    /// One `session/update`'s runtime events.
    pub fn update(&mut self, params: &Value) -> Vec<RuntimeEvent> {
        let mut out = Vec::new();
        // History replayed by `session/load` is already in the chat.
        if params.pointer("/_meta/isReplay") == Some(&Value::Bool(true)) {
            return out;
        }
        let Some(update) = params.get("update") else { return out };
        let kind = text(update, "sessionUpdate").unwrap_or_default();
        match kind.as_str() {
            "config_option_update" => {
                if let Some(options) = update.get("configOptions").and_then(Value::as_array) {
                    self.config = options.clone();
                }
            }
            "available_commands_update" => {
                self.commands = list(update, "availableCommands")
                    .iter()
                    .filter_map(|c| {
                        let name = text(c, "name").filter(|n| !n.trim().is_empty())?;
                        Some(ChatSkill { name, description: text(c, "description").filter(|d| !d.is_empty()), ..Default::default() })
                    })
                    .collect();
            }
            "usage_update" => {
                let used = update.get("used").and_then(Value::as_i64);
                let size = update.get("size").and_then(Value::as_i64).filter(|s| *s > 0);
                if size.is_some() {
                    self.size = size;
                }
                if let Some(used) = used.filter(|u| *u > 0) {
                    self.used = Some(used);
                    if self.turn.is_some() {
                        out.push(RuntimeEvent::Usage { used, max: self.size, total: None });
                    }
                }
            }
            "agent_message_chunk" | "agent_thought_chunk" => {
                let Some(turn) = self.turn.clone() else { return out };
                let chunk = content_text(update.get("content"));
                if chunk.is_empty() {
                    return out;
                }
                let thought = kind == "agent_thought_chunk";
                // A thought ends the reply text before it, and the other way round.
                if thought {
                    if let Some((id, reply)) = self.text.take() {
                        let mut done = RuntimeItem::new(id, None, ActivityStatus::Completed, "Assistant message");
                        done.text = Some(reply);
                        out.push(RuntimeEvent::Item { phase: Phase::Completed, turn: turn.clone(), item: done });
                    }
                } else if self.thought.is_some() {
                    let reply = self.text.take();
                    self.close_segments(&mut out);
                    self.text = reply;
                }
                let slot = if thought { &mut self.thought } else { &mut self.text };
                if slot.is_none() {
                    self.segment += 1;
                    let id = format!("{}-{}-{}", if thought { "thought" } else { "text" }, turn, self.segment);
                    if thought {
                        out.push(RuntimeEvent::Item {
                            phase: Phase::Started,
                            turn: turn.clone(),
                            item: RuntimeItem::new(id.clone(), Some(ActivityKind::Reasoning), ActivityStatus::Running, "Thinking"),
                        });
                    }
                    *(if thought { &mut self.thought } else { &mut self.text }) = Some((id, String::new()));
                }
                let (id, so_far) = (if thought { &mut self.thought } else { &mut self.text }).as_mut().unwrap();
                so_far.push_str(&chunk);
                out.push(RuntimeEvent::Delta {
                    turn,
                    item: id.clone(),
                    stream: if thought { DeltaStream::ReasoningSummary } else { DeltaStream::AssistantText },
                    text: chunk,
                });
            }
            "tool_call" | "tool_call_update" => out.extend(self.tool_call(update)),
            "plan" => {
                let Some(turn) = self.turn.clone() else { return out };
                let todos: Vec<Value> =
                    list(update, "entries").iter().map(|e| json!({ "content": text(e, "content"), "status": text(e, "status") })).collect();
                let item = crate::claude::describe_tool(
                    "TodoWrite",
                    &json!({ "todos": todos }),
                    ActivityStatus::Completed,
                    &format!("plan-{turn}"),
                );
                out.push(RuntimeEvent::Item { phase: Phase::Completed, turn, item });
            }
            // agy's own title, the mode it's in, the user's words replayed: the chat has its own.
            _ => {}
        }
        out
    }

    /// Records a finished app tool call from our `mcp_http` bridge.
    pub fn record_app_outcome(&mut self, mut outcome: crate::mcp_http::CallOutcome) {
        const MAX_OUTCOMES: usize = 128;
        strip_meta_args(&mut outcome.args);
        if self.app_outcomes.len() >= MAX_OUTCOMES {
            self.app_outcomes.remove(0);
        }
        self.app_outcomes.push(outcome);
    }

    fn take_app_outcome(&mut self, tool: &str, call: &Value) -> Option<crate::mcp_http::CallOutcome> {
        let args = our_tool_args(call);
        let index = self
            .app_outcomes
            .iter()
            .position(|o| o.name == tool && o.args == args)
            .or_else(|| {
                let title = args.get("title").and_then(Value::as_str)?;
                self.app_outcomes
                    .iter()
                    .position(|o| o.name == tool && o.args.get("title").and_then(Value::as_str) == Some(title))
            })
            .or_else(|| self.app_outcomes.iter().position(|o| o.name == tool))?;
        Some(self.app_outcomes.remove(index))
    }

    fn tool_call(&mut self, update: &Value) -> Vec<RuntimeEvent> {
        let mut out = Vec::new();
        let (Some(turn), Some(id)) = (self.turn.clone(), text(update, "toolCallId").filter(|i| !i.trim().is_empty())) else { return out };
        if self.finished_calls.contains(&id) {
            return out;
        }
        self.close_segments(&mut out);
        let call = self.calls.entry(id.clone()).or_default();
        // Each update repeats or adds to what the call said before.
        match (&mut call.update, update) {
            (Value::Object(have), Value::Object(new)) => {
                for (key, value) in new {
                    if !value.is_null() {
                        have.insert(key.clone(), value.clone());
                    }
                }
            }
            (have, _) => *have = update.clone(),
        }
        let status = text(&call.update, "status").unwrap_or_default();
        if !call.started {
            call.started = true;
            call.subagent = is_subagent(&call.update);
            if call.subagent {
                let (title, prompt) = subagent_launch(&call.update);
                out.push(RuntimeEvent::Task(TaskEvent::Started {
                    task: id.clone(),
                    tool_use: Some(id.clone()),
                    kind: TaskKind::Agent,
                    title,
                    agent_type: None,
                    prompt: Some(prompt).filter(|p| !p.is_empty()),
                    model: None,
                    background: false,
                    depth: Some(1),
                }));
            }
            out.push(RuntimeEvent::Item {
                phase: Phase::Started,
                turn: turn.clone(),
                item: describe_tool(&call.update, ActivityStatus::Running, &id),
            });
        }
        if matches!(status.as_str(), "completed" | "failed") {
            let mut failed = status == "failed";
            let call = self.calls.remove(&id).unwrap_or_default();
            self.finished_calls.insert(id.clone());
            let mut output = call_output(&call.update);
            if let Some(tool) = our_tool(&call.update)
                && let Some(outcome) = self.take_app_outcome(&tool, &call.update)
            {
                if !outcome.output.trim().is_empty() {
                    output = Some(outcome.output);
                }
                if !outcome.success {
                    failed = true;
                }
            }
            if call.subagent {
                out.push(RuntimeEvent::Task(TaskEvent::Finished {
                    task: id.clone(),
                    status: if failed { SubagentStatus::Failed } else { SubagentStatus::Completed },
                    summary: clip(output.clone(), 4000),
                    tool_uses: None,
                    tokens: None,
                }));
            }
            let mut done = describe_tool(&call.update, if failed { ActivityStatus::Failed } else { ActivityStatus::Completed }, &id);
            if done.kind != Some(ActivityKind::FileChange) && done.kind != Some(ActivityKind::Plan) {
                done.output = clip(output.or(done.output), OUTPUT_LIMIT);
            }
            done.exit_code =
                call.update.get("rawOutput").and_then(|o| o.get("exit_code").or_else(|| o.get("exitCode"))).and_then(Value::as_i64);
            out.push(RuntimeEvent::Item { phase: Phase::Completed, turn, item: done });
        }
        out
    }

    /// A config option's current value (`model`, `thought_level`, `mode`).
    fn current(&self, id: &str) -> Option<String> {
        self.config
            .iter()
            .find(|o| text(o, "id").as_deref() == Some(id) || text(o, "category").as_deref() == Some(id))
            .and_then(|o| text(o, "currentValue"))
    }

    /// A select option's values.
    fn values(&self, id: &str) -> Vec<String> {
        let Some(option) = self.config.iter().find(|o| text(o, "id").as_deref() == Some(id) || text(o, "category").as_deref() == Some(id))
        else {
            return Vec::new();
        };
        list(option, "options")
            .iter()
            .flat_map(|o| match o.get("options").and_then(Value::as_array) {
                Some(inner) => inner.iter().filter_map(|i| text(i, "value")).collect::<Vec<_>>(),
                None => text(o, "value").into_iter().collect(),
            })
            .collect()
    }
}

fn compaction_id(turn: &str) -> String {
    format!("compact-{turn}")
}

/// A content block's text (or a list of them).
fn content_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::Object(block)) if block.get("type").and_then(Value::as_str) == Some("text") => {
            block.get("text").and_then(Value::as_str).unwrap_or("").to_owned()
        }
        Some(Value::Array(blocks)) => blocks.iter().map(|b| content_text(Some(b))).collect(),
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

// ---- requests ----

/// The option of a kind a permission request offers (`allow_once`,
/// `allow_always`, `reject_once`, `reject_always`).
fn option_of(options: &[Value], kinds: &[&str]) -> Option<String> {
    kinds.iter().find_map(|kind| options.iter().find(|o| text(o, "kind").as_deref() == Some(*kind)).and_then(|o| text(o, "optionId")))
}

fn selected(option: Option<String>) -> Value {
    match option {
        Some(id) => json!({ "outcome": { "outcome": "selected", "optionId": id } }),
        None => json!({ "outcome": { "outcome": "cancelled" } }),
    }
}

/// What a request's "Allow for this chat" remembers: every edit, or this
/// exact command, or this tool.
fn allowance_key(call: &Value) -> String {
    let kind = text(call, "kind").unwrap_or_default();
    let input = call.get("rawInput").unwrap_or(&Value::Null);
    match kind.as_str() {
        "edit" | "delete" | "move" => "edit".into(),
        "execute" => format!("command:{}", arg(input, &["CommandLine", "command"]).as_str().unwrap_or_default()),
        _ => format!("tool:{}", text(call, "name").or_else(|| text(call, "title")).unwrap_or_default()),
    }
}

/// Whether every path a call names is inside one of `roots`.
fn inside(call: &Value, roots: &[PathBuf]) -> bool {
    let mut paths: Vec<String> = list(call, "locations").iter().filter_map(|l| text(l, "path")).collect();
    paths.extend(list(call, "content").iter().filter_map(|c| text(c, "path")));
    !paths.is_empty()
        && paths.iter().all(|p| {
            let path = Path::new(p);
            let resolved = std::fs::canonicalize(path)
                .or_else(|_| path.parent().map(std::fs::canonicalize).unwrap_or(Ok(path.to_path_buf())))
                .unwrap_or_else(|_| path.to_path_buf());
            roots.iter().any(|root| resolved.starts_with(root) || path.starts_with(root))
        })
}

/// How the chat's mode answers a permission request before the user is
/// asked (T3's `acpPermissionDisposition` and
/// `antigravityPermissionDisposition`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposition {
    Allow,
    Ask,
}

pub fn disposition(call: &Value, mode: RuntimeMode, roots: &[PathBuf], allowed: &HashSet<String>) -> Disposition {
    let kind = text(call, "kind").unwrap_or_default();
    // The app's own tools never ask, as for Claude and Codex: their changes go through the applets.
    if our_tool(call).is_some() || matches!(kind.as_str(), "read" | "search" | "think") || allowed.contains(&allowance_key(call)) {
        return Disposition::Allow;
    }
    match mode {
        RuntimeMode::FullAccess => Disposition::Allow,
        RuntimeMode::AutoAcceptEdits if matches!(kind.as_str(), "edit" | "delete" | "move") && inside(call, roots) => Disposition::Allow,
        // In Auto agy's own reviewer has already passed what reaches here: the user decides.
        _ => Disposition::Ask,
    }
}

/// agy's question (`interaction_*`, T3's `extractAntigravityUserInputQuestion`):
/// its choices are the request's options, and nothing else can be typed.
fn question_of(call: &Value, options: &[Value]) -> Option<(ChatQuestion, Vec<(String, String)>)> {
    let id = text(call, "toolCallId")?;
    if !id.starts_with("interaction_") || options.is_empty() {
        return None;
    }
    let mut choices: Vec<(String, String)> = Vec::new();
    for option in options {
        let option_id = text(option, "optionId").filter(|o| !o.trim().is_empty())?;
        let label = text(option, "name").filter(|n| !n.trim().is_empty()).unwrap_or_else(|| option_id.clone());
        let label: String = label.chars().take(512).collect();
        if choices.iter().any(|(l, _)| *l == label) {
            return None;
        }
        choices.push((label, option_id));
    }
    let question = ChatQuestion {
        id: id.clone(),
        header: "Question".into(),
        question: text(call, "title").map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Choose an option.".into()),
        options: choices.iter().map(|(label, _)| QuestionOption { label: label.clone(), description: None }).collect(),
        multi_select: false,
        other: false,
        secret: None,
    };
    Some((question, choices))
}

// ---- the session ----

struct Shared {
    translator: Translator,
    mode: RuntimeMode,
    /// The model the chat asked for (`None`: agy's default).
    model: Option<String>,
    /// Bumped by each prompt: only the latest one's answer ends the turn.
    prompt: u64,
    /// "Allow for this chat" answers.
    allowed: HashSet<String>,
    /// Text the next prompt starts with (our instructions where agy can't
    /// append them, or the conversation so far).
    prefix: Option<String>,
}

pub struct AntigravitySession {
    connection: Connection,
    process: Arc<Process>,
    session: String,
    state: Arc<Mutex<Shared>>,
    sink: Sink,
    /// agy offers its own Auto mode.
    has_auto: bool,
    /// agy takes a prompt sent during a turn into it (1.5 and later).
    steers: bool,
    /// The app tools, served to agy over HTTP.
    _mcp: Option<crate::mcp_http::Registration>,
    pub info: SessionInfo,
    pub version: Option<String>,
}

/// The vault and the chat's folders: where Edit vault may change files.
fn roots(spec: &SessionSpec) -> Vec<PathBuf> {
    std::iter::once(spec.cwd.as_str())
        .chain(spec.read_dirs.iter().map(String::as_str))
        .map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| PathBuf::from(p)))
        .collect()
}

impl AntigravitySession {
    /// Starts `agy acp` and opens the chat's session (new or resumed).
    pub fn start(launch: &Launch, spec: &SessionSpec, sink: Sink, tools: Tools) -> Result<AntigravitySession, String> {
        let cwd = Path::new(&spec.cwd);
        let spawned = spawn(launch, cwd)?;
        let process = spawned.process.clone();
        let state = Arc::new(Mutex::new(Shared {
            translator: Translator::default(),
            mode: spec.settings.mode,
            model: spec.settings.model.clone(),
            prompt: 0,
            allowed: HashSet::new(),
            prefix: None,
        }));
        let slot: Arc<Mutex<Option<Connection>>> = Arc::new(Mutex::new(None));
        let (handler_slot, handler_state, handler_sink, ended_sink, reason_process) =
            (slot.clone(), state.clone(), sink.clone(), sink.clone(), process.clone());
        let allowed_roots = roots(spec);
        let connection = Connection::start(
            spawned.stdin,
            spawned.stdout,
            move |incoming| {
                let connection = handler_slot.lock().unwrap().clone();
                handle(incoming, &handler_state, &handler_sink, connection.as_ref(), &allowed_roots);
            },
            move |reason| ended_sink(RuntimeEvent::Exited { message: reason.to_owned() }),
            move || {
                std::thread::sleep(Duration::from_millis(50));
                exit_reason(&reason_process)
            },
        );
        *slot.lock().unwrap() = Some(connection.clone());
        let fail = |message: String| {
            connection.close();
            process.stop(Duration::from_millis(500));
            message
        };
        let initialized = connection.request("initialize", initialize_params(), START_LIMIT).map_err(|e| fail(describe(&e)))?;
        let version = agent_version(&initialized);
        if let Some(version) = &version {
            check_version(version).map_err(fail)?;
        }
        let mcp = (!tools.is_empty())
            .then(|| match crate::mcp_http::bridge() {
                Ok(bridge) => {
                    let outcomes = state.clone();
                    Some(bridge.register_observed(
                        tools,
                        Some(Arc::new(move |outcome| {
                            outcomes.lock().unwrap().translator.record_app_outcome(outcome);
                        })),
                    ))
                }
                Err(error) => {
                    log::warn!("chat: {error}");
                    None
                }
            })
            .flatten();
        let servers: Vec<Value> =
            mcp.iter().map(|r| json!({ "type": "http", "name": crate::claude::MCP_SERVER, "url": r.url, "headers": [] })).collect();
        let append = appends_system_prompt(&initialized);
        let mut params = json!({ "cwd": spec.cwd, "mcpServers": servers });
        if !spec.read_dirs.is_empty() {
            params["additionalDirectories"] = json!(spec.read_dirs);
        }
        if append && !spec.instructions.trim().is_empty() {
            params["_meta"] = json!({ "antigravity": { "systemPrompt": { "append": spec.instructions } } });
        }
        let mut resumed = false;
        let mut lost = false;
        let mut opened = None;
        // A fork starts afresh with the conversation it keeps; ACP has no fork.
        if let (Some(id), None) = (&spec.resume, &spec.fork) {
            let mut resume = params.clone();
            resume["sessionId"] = json!(id);
            match connection.request("session/resume", resume, START_LIMIT) {
                Ok(answer) => {
                    resumed = true;
                    opened = Some((text(&answer, "sessionId").unwrap_or_else(|| id.clone()), answer));
                }
                Err(error) if needs_sign_in(&error) => return Err(fail(SIGN_IN.into())),
                Err(error) => {
                    log::warn!("chat: Antigravity could not resume {id}: {}; starting a new session", error.message);
                    lost = true;
                }
            }
        }
        let (session, answer) = match opened {
            Some(opened) => opened,
            None => {
                let answer = connection.request("session/new", params.clone(), START_LIMIT).map_err(|e| fail(describe(&e)))?;
                let id = text(&answer, "sessionId").ok_or_else(|| fail("Antigravity didn’t say which session it started.".into()))?;
                (id, answer)
            }
        };
        {
            let mut shared = state.lock().unwrap();
            if let Some(options) = answer.get("configOptions").and_then(Value::as_array) {
                shared.translator.config = options.clone();
            }
            let mut prefix = Vec::new();
            if !resumed && !append && !spec.instructions.trim().is_empty() {
                prefix.push(spec.instructions.clone());
            }
            if !resumed && let Some(history) = &spec.history {
                prefix.push(history.clone());
                // The chat goes on with its history told again, not lost.
                resumed = true;
            }
            shared.prefix = (!prefix.is_empty()).then(|| prefix.join("\n\n"));
        }
        if lost {
            sink(RuntimeEvent::Warning {
                message: "Antigravity couldn’t reopen this chat’s session, so a new one was told the conversation so far.".into(),
            });
        }
        let has_auto =
            list(answer.get("modes").unwrap_or(&Value::Null), "availableModes").iter().any(|m| text(m, "id").as_deref() == Some("auto"));
        let steers = version.as_deref().and_then(version_parts).is_some_and(|v| v >= (1, 5, 0));
        if let Some(notice) = version.as_deref().and_then(version_notice) {
            sink(RuntimeEvent::Warning { message: notice });
        }
        let current_model = state.lock().unwrap().translator.current("model");
        let info = SessionInfo { provider_thread_id: session.clone(), resumed, model: spec.settings.model.clone().or(current_model) };
        let me = AntigravitySession { connection, process, session, state, sink, has_auto, steers, _mcp: mcp, info, version };
        if let Err(error) = me.apply_mode(spec.settings.mode) {
            log::warn!("chat: Antigravity didn’t take the mode: {error}");
        }
        Ok(me)
    }

    fn request(&self, method: &str, mut params: Value) -> Result<Value, String> {
        params["sessionId"] = json!(self.session);
        self.connection.request(method, params, REQUEST_LIMIT).map_err(|e| describe(&e))
    }

    /// agy's session mode for ours: its own Auto where it has one, else
    /// `default`, where the chat's mode answers its requests.
    fn apply_mode(&self, mode: RuntimeMode) -> Result<(), String> {
        let wanted = if mode == RuntimeMode::Auto && self.has_auto { "auto" } else { "default" };
        let current = self.state.lock().unwrap().translator.current("mode");
        if current.as_deref() != Some(wanted) {
            self.request("session/set_mode", json!({ "modeId": wanted }))?;
            let mut shared = self.state.lock().unwrap();
            if let Some(option) = shared.translator.config.iter_mut().find(|o| text(o, "id").as_deref() == Some("mode")) {
                option["currentValue"] = json!(wanted);
            }
        }
        // Without agy's Auto, Auto answers as Edit vault.
        self.state.lock().unwrap().mode = if mode == RuntimeMode::Auto && !self.has_auto { RuntimeMode::AutoAcceptEdits } else { mode };
        Ok(())
    }

    fn set_option(&self, id: &str, value: &str) -> Result<(), String> {
        let answer = self.request("session/set_config_option", json!({ "configId": id, "value": value }))?;
        let mut shared = self.state.lock().unwrap();
        match answer.get("configOptions").and_then(Value::as_array) {
            Some(options) => shared.translator.config = options.clone(),
            None => {
                if let Some(option) = shared.translator.config.iter_mut().find(|o| text(o, "id").as_deref() == Some(id)) {
                    option["currentValue"] = json!(value);
                }
            }
        }
        Ok(())
    }

    /// Switches the session to the model and thinking level a turn runs on
    /// (the chat's, else agy's own) when they changed.
    fn switch_model(&self, model: Option<String>, effort: Option<String>) -> Result<(), String> {
        let (families, current) = {
            let shared = self.state.lock().unwrap();
            (shared.translator.values("model"), shared.translator.current("model"))
        };
        let mut level = effort;
        if let Some(model) = model.filter(|m| !m.is_empty()) {
            let refs: Vec<&str> = families.iter().map(String::as_str).collect();
            let (family, named) = chat_model::models::antigravity_model_parts(&model, &refs);
            level = level.or(named.map(str::to_owned));
            if !families.is_empty() && !refs.contains(&family) {
                return Err(format!("Antigravity’s model “{model}” isn’t available to this Google account. Choose another model."));
            }
            if current.as_deref() != Some(family) {
                self.set_option("model", family)?;
            }
        }
        if let Some(level) = level {
            let (levels, now) = {
                let shared = self.state.lock().unwrap();
                (shared.translator.values("thought_level"), shared.translator.current("thought_level"))
            };
            if levels.contains(&level) && now.as_deref() != Some(level.as_str()) {
                self.set_option("thought_level", &level)?;
            }
        }
        Ok(())
    }

    /// The prompt's content blocks: what the session still has to be told,
    /// the words (a `$skill` as agy's `/skill …`), pictures and PDFs.
    fn blocks(&self, input: &TurnInput, first: bool) -> Vec<Value> {
        let mut blocks = Vec::new();
        if first && let Some(prefix) = self.state.lock().unwrap().prefix.take() {
            blocks.push(json!({ "type": "text", "text": prefix }));
        }
        let commands = self.state.lock().unwrap().translator.commands.clone();
        let (leading, command) = chat_model::skills::dispatch_skill(&input.text, &|name| commands.iter().any(|c| c.name == name));
        let words = match command {
            // agy expands a command only at the start of the prompt's text.
            Some(command) if leading.trim().is_empty() => command,
            Some(command) => format!("{command}\n\n{leading}"),
            None => leading,
        };
        if !words.trim().is_empty() {
            blocks.push(json!({ "type": "text", "text": words }));
        }
        for path in &input.images {
            if let Some(block) = image_block(path) {
                blocks.push(block);
            }
        }
        // Every file is named in the text; PDFs also go as links agy reads itself.
        for file in input.files.iter().filter(|f| !f.folder && f.mime == "application/pdf") {
            blocks
                .push(json!({ "type": "resource_link", "uri": format!("file://{}", file.path), "name": file.name, "mimeType": file.mime }));
        }
        if blocks.is_empty() {
            blocks.push(json!({ "type": "text", "text": " " }));
        }
        blocks
    }

    /// Sends a prompt; its answer ends the turn unless a later prompt came.
    fn prompt(&self, blocks: Vec<Value>) {
        let seq = {
            let mut shared = self.state.lock().unwrap();
            shared.prompt += 1;
            shared.prompt
        };
        let answer = self.connection.request_async("session/prompt", json!({ "sessionId": self.session, "prompt": blocks }));
        let (state, sink, connection) = (self.state.clone(), self.sink.clone(), self.connection.clone());
        let _ = std::thread::Builder::new().name("antigravity-prompt".into()).spawn(move || {
            let answer = answer.recv().unwrap_or_else(|_| Err(RpcError::closed("Antigravity stopped.")));
            let events = {
                let mut shared = state.lock().unwrap();
                if shared.prompt != seq || shared.translator.turn.is_none() {
                    return;
                }
                // Whatever still waits on the user ended with the turn.
                let waiting: Vec<(String, Waiting)> = shared.translator.waiting.drain().collect();
                let mut events = Vec::new();
                for (request, waiting) in waiting {
                    let rpc = match waiting {
                        Waiting::Permission { rpc, .. } | Waiting::Question { rpc, .. } => rpc,
                    };
                    connection.respond(&rpc, Ok(selected(None)));
                    events.push(RuntimeEvent::RequestResolved { request, decision: ApprovalDecision::Cancel });
                }
                events.extend(shared.translator.finish(answer.as_ref().map_err(describe)));
                events
            };
            for event in events {
                sink(event);
            }
        });
    }

    /// Starts a turn: a prompt (or /compact) with a new id.
    fn turn(&self, blocks: Vec<Value>, compaction: bool) -> String {
        let turn = format!("agy-{}", new_id());
        let events = self.state.lock().unwrap().translator.begin(&turn, compaction);
        for event in events {
            (self.sink)(event);
        }
        self.prompt(blocks);
        turn
    }

    /// Runs one call; blocks only for agy's answers to settings changes.
    pub fn call(&self, call: ProviderCall) -> EffectResult {
        match call {
            ProviderCall::SendTurn(input) => {
                if self.connection.is_closed() {
                    return EffectResult::Turn(Err(exit_reason(&self.process)));
                }
                if input.mode != self.state.lock().unwrap().mode
                    && let Err(error) = self.apply_mode(input.mode)
                {
                    return EffectResult::Turn(Err(error));
                }
                let model = input.model.clone().or_else(|| self.state.lock().unwrap().model.clone());
                if let Err(error) = self.switch_model(model, input.effort.clone()) {
                    return EffectResult::Turn(Err(error));
                }
                let blocks = self.blocks(&input, true);
                EffectResult::Turn(Ok(self.turn(blocks, false)))
            }
            ProviderCall::Steer(input) => {
                if !self.steers || self.state.lock().unwrap().translator.turn.is_none() || self.connection.is_closed() {
                    return EffectResult::Steered(Ok(false));
                }
                let blocks = self.blocks(&input, false);
                self.prompt(blocks);
                EffectResult::Steered(Ok(true))
            }
            ProviderCall::Interrupt => {
                self.settle_all(ApprovalDecision::Cancel);
                let running = {
                    let mut shared = self.state.lock().unwrap();
                    let running = shared.translator.turn.is_some();
                    if running {
                        shared.translator.interrupted = true;
                    }
                    running
                };
                if !running {
                    return EffectResult::Done(Ok(()));
                }
                EffectResult::Done(self.connection.notify("session/cancel", json!({ "sessionId": self.session })).map_err(|e| describe(&e)))
            }
            ProviderCall::Respond { request, decision, answers } => EffectResult::Responded(self.respond(&request, decision, answers)),
            ProviderCall::Compact => {
                if self.connection.is_closed() {
                    return EffectResult::Done(Err(exit_reason(&self.process)));
                }
                // agy compacts through its own `/compact` command (T3's `compactViaAdvertisedCommand`).
                self.turn(vec![json!({ "type": "text", "text": "/compact" })], true);
                EffectResult::Done(Ok(()))
            }
            ProviderCall::SetMode(mode) => {
                // Full access means no asking: requests already waiting are allowed too.
                if mode == RuntimeMode::FullAccess {
                    self.settle_all(ApprovalDecision::Accept);
                }
                self.state.lock().unwrap().allowed.clear();
                EffectResult::Done(self.apply_mode(mode))
            }
            ProviderCall::SetModel(model) => {
                self.state.lock().unwrap().model = model;
                EffectResult::Done(Ok(()))
            }
            // The engine rewinds Antigravity by starting afresh (`SessionSpec::history`).
            ProviderCall::Revert { .. } => {
                EffectResult::Done(Err("Antigravity can’t cut its history; the chat starts a new session instead.".into()))
            }
            ProviderCall::StopTask { .. } => {
                EffectResult::Done(Err("Antigravity can’t stop one subagent on its own; Stop ends the whole reply.".into()))
            }
            ProviderCall::Goal { input: Some(_), .. } => EffectResult::Turn(Err("Goals are a Codex feature.".into())),
            ProviderCall::Goal { .. } => EffectResult::Done(Err("Goals are a Codex feature.".into())),
        }
    }

    fn respond(&self, request: &str, decision: ApprovalDecision, answers: Option<QuestionAnswers>) -> bool {
        let Some(waiting) = self.state.lock().unwrap().translator.waiting.remove(request) else { return false };
        let answer = match waiting {
            Waiting::Permission { rpc, options, key } => {
                let option = match decision {
                    ApprovalDecision::Accept => option_of(&options, &["allow_once", "allow_always"]),
                    ApprovalDecision::AcceptForSession | ApprovalDecision::AcceptAlways => {
                        // agy 1.5 offers no "always" for most requests: the chat remembers it.
                        self.state.lock().unwrap().allowed.insert(key);
                        option_of(&options, &["allow_always", "allow_once"])
                    }
                    ApprovalDecision::Decline => option_of(&options, &["reject_once", "reject_always"]),
                    ApprovalDecision::Cancel => None,
                };
                (rpc, selected(option))
            }
            Waiting::Question { rpc, question, choices } => {
                let chosen = answers.and_then(|a| a.get(&question).and_then(|v| v.first().cloned()));
                let option = (decision == ApprovalDecision::Accept)
                    .then(|| chosen.and_then(|label| choices.iter().find(|(l, id)| *l == label || *id == label).map(|(_, id)| id.clone())))
                    .flatten();
                (rpc, selected(option))
            }
        };
        self.connection.respond(&answer.0, Ok(answer.1));
        (self.sink)(RuntimeEvent::RequestResolved { request: request.to_owned(), decision });
        true
    }

    fn settle_all(&self, decision: ApprovalDecision) {
        let ids: Vec<String> = self.state.lock().unwrap().translator.waiting.keys().cloned().collect();
        for id in ids {
            self.respond(&id, decision, None);
        }
    }

    /// Ends the session: a reply still running is stopped, then agy.
    pub fn shutdown(self, grace: Duration) {
        self.settle_all(ApprovalDecision::Cancel);
        if self.state.lock().unwrap().translator.turn.is_some() {
            let _ = self.connection.notify("session/cancel", json!({ "sessionId": self.session }));
        }
        let _ = self.connection.request("session/close", json!({ "sessionId": self.session }), Duration::from_secs(2));
        self.connection.close();
        self.process.stop(grace);
    }
}

/// An image as ACP's image block.
fn image_block(path: &str) -> Option<Value> {
    let bytes = std::fs::read(path).ok()?;
    let lower = path.to_ascii_lowercase();
    let mime = if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else if lower.ends_with(".gif") {
        "image/gif"
    } else {
        "image/png"
    };
    Some(json!({ "type": "image", "data": base64(&bytes), "mimeType": mime }))
}

/// agy's requests and notifications, on the reader thread.
fn handle(incoming: Incoming, state: &Mutex<Shared>, sink: &Sink, connection: Option<&Connection>, roots: &[PathBuf]) {
    match incoming {
        Incoming::Notification { method, params } => {
            if method == "session/update" {
                let events = state.lock().unwrap().translator.update(&params);
                for event in events {
                    sink(event);
                }
            }
        }
        Incoming::Request { id, method, params } => {
            let Some(connection) = connection else { return };
            if method != "session/request_permission" {
                return connection.respond(&id, Err(RpcError { code: -32601, message: format!("Method not found: {method}") }));
            }
            let call = params.get("toolCall").cloned().unwrap_or(json!({}));
            let options = list(&params, "options").to_vec();
            let mut shared = state.lock().unwrap();
            let Some(turn) = shared.translator.turn.clone() else {
                // Nothing is running here to ask for: agy woke by itself (a timer, a background command).
                drop(shared);
                return connection.respond(&id, Ok(selected(None)));
            };
            let request = format!("agy-{}", new_id());
            let item = text(&call, "toolCallId");
            if let Some((question, choices)) = question_of(&call, &options) {
                shared.translator.waiting.insert(request.clone(), Waiting::Question { rpc: id, question: question.id.clone(), choices });
                drop(shared);
                let mut pending = PendingRequest::new(request, turn, ApprovalKind::Question);
                pending.item = item;
                pending.questions = Some(vec![question]);
                return sink(RuntimeEvent::RequestOpened(pending));
            }
            if disposition(&call, shared.mode, roots, &shared.allowed) == Disposition::Allow {
                drop(shared);
                return connection.respond(&id, Ok(selected(option_of(&options, &["allow_once", "allow_always"]))));
            }
            let kind = text(&call, "kind").unwrap_or_default();
            let input = call.get("rawInput").cloned().unwrap_or(json!({}));
            let row = describe_tool(&call, ActivityStatus::Running, item.as_deref().unwrap_or(""));
            let mut pending = match kind.as_str() {
                "execute" => {
                    let mut pending = PendingRequest::new(request.clone(), turn, ApprovalKind::Command);
                    pending.command = arg(&input, &["CommandLine", "command"]).as_str().map(str::to_owned).or_else(|| text(&call, "title"));
                    pending.cwd = arg(&input, &["Cwd", "WorkingDirectory", "cwd"]).as_str().map(str::to_owned);
                    pending.reason = text(&input, "toolSummary");
                    pending
                }
                "edit" | "delete" | "move" => {
                    let mut pending = PendingRequest::new(request.clone(), turn, ApprovalKind::FileChange);
                    pending.files = row.files.clone();
                    pending.reason = text(&input, "toolSummary");
                    pending
                }
                _ => {
                    let mut pending = PendingRequest::new(request.clone(), turn, ApprovalKind::Tool);
                    pending.app = Some(row.title.clone());
                    pending.message = text(&input, "toolSummary").or(row.detail.clone());
                    pending
                }
            };
            pending.item = item;
            shared.translator.waiting.insert(request, Waiting::Permission { rpc: id, options, key: allowance_key(&call) });
            drop(shared);
            sink(RuntimeEvent::RequestOpened(pending));
        }
    }
}

// ---- status and one-shot answers ----

/// The skill folders agy loads (T3's `antigravityUserSkillDirectories`
/// and the workspace's `.agents/skills`), by folder and frontmatter name.
fn skill_names(cwd: &Path) -> HashSet<String> {
    let mut roots: Vec<PathBuf> = vec![cwd.join(".agents/skills"), cwd.join(".agent/skills")];
    if let Some(home) = gemini_home() {
        roots.extend([home.join("config/skills"), home.join("antigravity-cli/skills"), home.join("antigravity-cli/builtin/skills")]);
    }
    let mut names = HashSet::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else { continue };
        for entry in entries.flatten() {
            let file = entry.path().join("SKILL.md");
            let Ok(skill) = std::fs::read_to_string(&file) else { continue };
            names.insert(entry.file_name().to_string_lossy().into_owned());
            let front = skill.strip_prefix("---").and_then(|rest| rest.split("\n---").next()).unwrap_or("");
            if let Some(name) = front.lines().find_map(|l| l.strip_prefix("name:")) {
                names.insert(name.trim().trim_matches(['"', '\'']).to_owned());
            }
        }
    }
    names
}

/// A short `agy acp` with one session: (initialize's answer, session/new's,
/// the commands agy announced), its session closed after.
fn probe_session(launch: &Launch, cwd: &Path) -> Result<(Value, Value, Vec<ChatSkill>), (ProviderState, String)> {
    let spawned = spawn(launch, cwd).map_err(|m| (ProviderState::Missing, m))?;
    let process = spawned.process.clone();
    let reason = spawned.process.clone();
    let commands: Arc<Mutex<Option<Vec<ChatSkill>>>> = Arc::new(Mutex::new(None));
    let heard = commands.clone();
    let slot: Arc<Mutex<Option<Connection>>> = Arc::new(Mutex::new(None));
    let handler_slot = slot.clone();
    let connection = Connection::start(
        spawned.stdin,
        spawned.stdout,
        move |incoming| match incoming {
            Incoming::Notification { method, params } if method == "session/update" => {
                let mut translator = Translator::default();
                translator.update(&params);
                if !translator.commands.is_empty() {
                    *heard.lock().unwrap() = Some(translator.commands);
                }
            }
            Incoming::Request { id, .. } => {
                if let Some(connection) = handler_slot.lock().unwrap().as_ref() {
                    connection.respond(&id, Ok(selected(None)));
                }
            }
            _ => {}
        },
        |_| {},
        move || exit_reason(&reason),
    );
    *slot.lock().unwrap() = Some(connection.clone());
    let result = (|| {
        let initialized = connection.request("initialize", initialize_params(), START_LIMIT).map_err(|e| state_of(&e))?;
        if let Some(version) = agent_version(&initialized) {
            check_version(&version).map_err(|m| (ProviderState::Error, m))?;
        }
        let created = connection
            .request("session/new", json!({ "cwd": cwd.to_string_lossy(), "mcpServers": [] }), START_LIMIT)
            .map_err(|e| state_of(&e))?;
        let until = Instant::now() + COMMANDS_WAIT;
        while commands.lock().unwrap().is_none() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(25));
        }
        if let Some(id) = text(&created, "sessionId") {
            let _ = connection.request("session/close", json!({ "sessionId": id }), Duration::from_secs(2));
        }
        Ok((initialized, created, commands.lock().unwrap().take().unwrap_or_default()))
    })();
    connection.close();
    process.stop(Duration::from_millis(500));
    if let Some(id) = result.as_ref().ok().and_then(|(_, created, _)| text(created, "sessionId")) {
        forget(&id);
    }
    result
}

fn state_of(error: &RpcError) -> (ProviderState, String) {
    if needs_sign_in(error) { (ProviderState::Unauthenticated, SIGN_IN.into()) } else { (ProviderState::Error, describe(error)) }
}

/// Whether agy is installed and signed in, its models, skills and commands.
pub fn probe(launch: &Launch, cwd: &Path) -> ProviderStatus {
    match probe_session(launch, cwd) {
        Ok((initialized, created, commands)) => status_of(&initialized, &created, commands, &skill_names(cwd)),
        Err((state, message)) => ProviderStatus::failed(state, Some(message)),
    }
}

/// A status from a probe's answers: agy's own commands for the `/` menu,
/// the ones with a skill folder as skills.
pub fn status_of(initialized: &Value, created: &Value, commands: Vec<ChatSkill>, skills: &HashSet<String>) -> ProviderStatus {
    let config = list(created, "configOptions").to_vec();
    let available = created.get("models").map(|m| list(m, "availableModels").to_vec()).unwrap_or_default();
    let models = chat_model::models::antigravity_models(&config, &available);
    let (skills, commands): (Vec<ChatSkill>, Vec<ChatSkill>) = commands.into_iter().partition(|c| skills.contains(&c.name));
    let mut status = ProviderStatus {
        state: ProviderState::Ready,
        version: agent_version(initialized),
        account: None,
        message: None,
        models,
        skills: skills.into_iter().map(|s| ChatSkill { scope: Some("user".into()), ..s }).collect(),
        commands,
    };
    if status.models.is_empty() {
        status.state = ProviderState::Unauthenticated;
        status.message = Some(SIGN_IN.into());
    }
    status
}

/// agy reports no quota over ACP; T3 reads it from Google's Cloud Code API
/// with the CLI's own sign-in, which this app doesn't take (D16).
pub fn limits() -> Result<UsageLimits, String> {
    Err("Antigravity doesn’t report its quota to other apps; Antigravity itself shows it.".into())
}

/// One answer to one prompt, with no tools and nothing asked (titles,
/// suggestions; T3's `AntigravityTextGeneration`): a session of its own in
/// `cwd`, on `model` at `effort`, every request refused, then closed.
pub fn one_shot(launch: &Launch, cwd: &Path, model: &str, effort: Option<&str>, prompt: &str, limit: Duration) -> Result<String, String> {
    let spawned = spawn(launch, cwd)?;
    let process = spawned.process.clone();
    let reason = spawned.process.clone();
    let reply = Arc::new(Mutex::new(String::new()));
    let tried = Arc::new(Mutex::new(false));
    let (heard, refused) = (reply.clone(), tried.clone());
    let slot: Arc<Mutex<Option<Connection>>> = Arc::new(Mutex::new(None));
    let handler_slot = slot.clone();
    let connection = Connection::start(
        spawned.stdin,
        spawned.stdout,
        move |incoming| match incoming {
            Incoming::Notification { method, params } if method == "session/update" => {
                let update = params.get("update").unwrap_or(&Value::Null);
                if text(update, "sessionUpdate").as_deref() == Some("agent_message_chunk") {
                    heard.lock().unwrap().push_str(&content_text(update.get("content")));
                }
            }
            Incoming::Request { id, .. } => {
                *refused.lock().unwrap() = true;
                if let Some(connection) = handler_slot.lock().unwrap().as_ref() {
                    connection.respond(&id, Ok(selected(None)));
                }
            }
            _ => {}
        },
        |_| {},
        move || exit_reason(&reason),
    );
    *slot.lock().unwrap() = Some(connection.clone());
    let opened: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let result = (|| {
        connection.request("initialize", initialize_params(), START_LIMIT).map_err(|e| describe(&e))?;
        let created = connection
            .request("session/new", json!({ "cwd": cwd.to_string_lossy(), "mcpServers": [] }), START_LIMIT)
            .map_err(|e| describe(&e))?;
        let session = text(&created, "sessionId").ok_or("Antigravity didn’t start a session.")?;
        *opened.lock().unwrap() = Some(session.clone());
        let mut translator = Translator { config: list(&created, "configOptions").to_vec(), ..Default::default() };
        let families = translator.values("model");
        let refs: Vec<&str> = families.iter().map(String::as_str).collect();
        let (family, named) = chat_model::models::antigravity_model_parts(model, &refs);
        if refs.contains(&family) && translator.current("model").as_deref() != Some(family) {
            let answer = connection
                .request("session/set_config_option", json!({ "sessionId": session, "configId": "model", "value": family }), REQUEST_LIMIT)
                .map_err(|e| describe(&e))?;
            if let Some(options) = answer.get("configOptions").and_then(Value::as_array) {
                translator.config = options.clone();
            }
        }
        if let Some(level) = effort.or(named).filter(|l| translator.values("thought_level").iter().any(|v| v == l)) {
            let _ = connection.request(
                "session/set_config_option",
                json!({ "sessionId": session, "configId": "thought_level", "value": level }),
                REQUEST_LIMIT,
            );
        }
        let text = format!("Use only the input below. Do not use tools, read or write files, run commands, or ask questions.\n\n{prompt}");
        let asked =
            connection.request_async("session/prompt", json!({ "sessionId": session, "prompt": [{ "type": "text", "text": text }] }));
        let answered = asked.recv_timeout(limit).map_err(|_| "Antigravity didn’t answer in time.".to_owned())?.map_err(|e| describe(&e));
        let _ = connection.request("session/close", json!({ "sessionId": session }), Duration::from_secs(2));
        answered?;
        Ok::<(), String>(())
    })();
    connection.close();
    process.stop(Duration::from_millis(500));
    if let Some(id) = opened.lock().unwrap().take() {
        forget(&id);
    }
    result?;
    let reply = reply.lock().unwrap().trim().to_owned();
    if reply.is_empty() {
        if *tried.lock().unwrap() {
            Err("Antigravity tried to use a tool instead of answering.".into())
        } else {
            Err("Antigravity’s model gave no answer.".into())
        }
    } else {
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A recorded `agy acp` 1.5.13 session (November 22, 2026), one JSON
    /// message per line as agy sent it: `>>` lines are ours.
    fn recorded(name: &str) -> Vec<Value> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/antigravity").join(name);
        std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
            .lines()
            .filter_map(|l| l.strip_prefix("<< "))
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }

    /// Replays a recording's updates into one turn and ends it with the
    /// prompt's answer; permission requests are noted, not answered.
    fn replay(name: &str) -> (Vec<RuntimeEvent>, Vec<Value>) {
        let mut translator = Translator::default();
        let mut events = translator.begin("t1", false);
        let mut requests = Vec::new();
        for message in recorded(name) {
            match message.get("method").and_then(Value::as_str) {
                Some("session/update") => events.extend(translator.update(&message["params"])),
                Some("session/request_permission") => requests.push(message["params"].clone()),
                _ if message.get("result").and_then(|r| r.get("stopReason")).is_some() => {
                    events.extend(translator.finish(Ok(&message["result"])));
                }
                _ => {}
            }
        }
        (events, requests)
    }

    fn rows(events: &[RuntimeEvent]) -> Vec<(Phase, String)> {
        events
            .iter()
            .filter_map(|e| match e {
                RuntimeEvent::Item { phase, item, .. } => Some((*phase, item.title.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_read_a_command_and_an_edit_read_as_claudes_steps() {
        let (events, requests) = replay("read_command_edit.jsonl");
        let titles = rows(&events);
        assert!(titles.contains(&(Phase::Completed, "Read note.md".into())), "{titles:?}");
        assert!(titles.contains(&(Phase::Completed, "Ran command".into())), "{titles:?}");
        assert!(titles.contains(&(Phase::Completed, "Edited note.md".into())), "{titles:?}");
        let command = events.iter().find_map(|e| match e {
            RuntimeEvent::Item { phase: Phase::Completed, item, .. } if item.kind == Some(ActivityKind::Command) => Some(item.clone()),
            _ => None,
        });
        let command = command.expect("a command row");
        assert_eq!(command.detail.as_deref(), Some("echo hi && date"));
        assert!(command.output.as_deref().unwrap().starts_with("hi\n"), "{:?}", command.output);
        assert_eq!(command.exit_code, Some(0));
        // The append's diff is the added line only.
        let edit = events.iter().rev().find_map(|e| match e {
            RuntimeEvent::Item { phase: Phase::Completed, item, .. } if item.kind == Some(ActivityKind::FileChange) => Some(item.clone()),
            _ => None,
        });
        let files = edit.expect("an edit row").files.unwrap();
        assert_eq!(files[0].path, "/vault/note.md");
        assert_eq!(files[0].diff.as_deref(), Some("+second line"));
        // Thoughts and the reply stream; the reply ends the turn.
        assert!(events.iter().any(|e| matches!(e, RuntimeEvent::Delta { stream: DeltaStream::ReasoningSummary, .. })));
        assert!(events.iter().any(|e| matches!(e, RuntimeEvent::Item { item, .. } if item.text.as_deref() == Some("done"))));
        assert!(events.iter().any(|e| matches!(e, RuntimeEvent::Usage { used: 14856, max: Some(1_048_576), .. })));
        assert!(matches!(events.last(), Some(RuntimeEvent::TurnCompleted { state: TurnState::Completed, .. })));
        // Three requests: two commands and the edit.
        let kinds: Vec<String> = requests.iter().map(|r| text(&r["toolCall"], "kind").unwrap_or_default()).collect();
        assert_eq!(kinds, ["execute", "execute", "edit"]);
    }

    #[test]
    fn the_app_tools_run_unasked_and_read_as_ours() {
        let (events, requests) = replay("app_tool.jsonl");
        let call = &requests[0]["toolCall"];
        assert_eq!(our_tool(call).as_deref(), Some("secret_word"));
        let roots = vec![PathBuf::from("/vault")];
        assert_eq!(disposition(call, RuntimeMode::ApprovalRequired, &roots, &HashSet::new()), Disposition::Allow);
        let titles = rows(&events);
        assert!(titles.iter().any(|(_, t)| t.contains("secret_word")), "{titles:?}");
    }

    #[test]
    fn the_mode_decides_what_asks() {
        let roots = vec![PathBuf::from("/vault")];
        let none = HashSet::new();
        let command = json!({ "toolCallId": "c", "name": "run_command", "kind": "execute", "rawInput": { "CommandLine": "ls" } });
        let edit = json!({ "toolCallId": "e", "name": "write_file", "kind": "edit", "locations": [{ "path": "/vault/a.md" }] });
        let outside = json!({ "toolCallId": "o", "name": "write_file", "kind": "edit", "locations": [{ "path": "/etc/a.md" }] });
        assert_eq!(disposition(&command, RuntimeMode::ApprovalRequired, &roots, &none), Disposition::Ask);
        assert_eq!(disposition(&edit, RuntimeMode::ApprovalRequired, &roots, &none), Disposition::Ask);
        assert_eq!(disposition(&edit, RuntimeMode::AutoAcceptEdits, &roots, &none), Disposition::Allow);
        assert_eq!(disposition(&outside, RuntimeMode::AutoAcceptEdits, &roots, &none), Disposition::Ask);
        assert_eq!(disposition(&command, RuntimeMode::AutoAcceptEdits, &roots, &none), Disposition::Ask);
        assert_eq!(disposition(&command, RuntimeMode::Auto, &roots, &none), Disposition::Ask);
        assert_eq!(disposition(&command, RuntimeMode::FullAccess, &roots, &none), Disposition::Allow);
        // "Allow for this chat": the same command again, not another.
        let allowed: HashSet<String> = [allowance_key(&command)].into();
        assert_eq!(disposition(&command, RuntimeMode::ApprovalRequired, &roots, &allowed), Disposition::Allow);
        let other = json!({ "toolCallId": "c2", "name": "run_command", "kind": "execute", "rawInput": { "CommandLine": "rm -r x" } });
        assert_eq!(disposition(&other, RuntimeMode::ApprovalRequired, &roots, &allowed), Disposition::Ask);
    }

    #[test]
    fn agys_questions_offer_only_their_choices() {
        let call = json!({ "toolCallId": "interaction_1", "title": "Which language?" });
        let options = vec![json!({ "optionId": "choice_0", "name": "Rust" }), json!({ "optionId": "choice_1", "name": "Go" })];
        let (question, choices) = question_of(&call, &options).expect("a question");
        assert_eq!(question.question, "Which language?");
        assert!(!question.other && !question.multi_select);
        assert_eq!(choices, [("Rust".to_owned(), "choice_0".to_owned()), ("Go".to_owned(), "choice_1".to_owned())]);
        assert!(question_of(&json!({ "toolCallId": "call_1" }), &options).is_none());
    }

    #[test]
    fn a_compaction_and_a_stop_end_their_turns() {
        let mut translator = Translator { used: Some(15_000), ..Default::default() };
        let started = translator.begin("c1", true);
        assert!(
            matches!(&started[1], RuntimeEvent::Item { item, .. } if item.kind == Some(ActivityKind::Compaction) && item.tokens_before == Some(15_000))
        );
        let done = translator.finish(Ok(&json!({ "stopReason": "end_turn" })));
        assert!(done.iter().any(|e| matches!(e, RuntimeEvent::Item { item, .. } if item.title == "Context compacted")));
        translator.begin("t2", false);
        translator.interrupted = true;
        let stopped = translator.finish(Ok(&json!({ "stopReason": "cancelled" })));
        assert!(matches!(stopped.last(), Some(RuntimeEvent::TurnCompleted { state: TurnState::Interrupted, .. })));
        translator.begin("t3", false);
        let failed = translator.finish(Err("Antigravity isn’t signed in.".into()));
        assert!(matches!(failed.last(), Some(RuntimeEvent::TurnCompleted { state: TurnState::Failed, error: Some(_), .. })));
    }

    #[test]
    fn the_status_splits_skills_from_commands() {
        let messages = recorded("read_command_edit.jsonl");
        let created = messages.iter().find(|m| m.get("result").and_then(|r| r.get("sessionId")).is_some()).unwrap()["result"].clone();
        let initialized = json!({ "agentInfo": { "name": "Antigravity ACP Server", "version": "1.5.13" } });
        let commands =
            vec![ChatSkill { name: "compact".into(), ..Default::default() }, ChatSkill { name: "brain".into(), ..Default::default() }];
        let status = status_of(&initialized, &created, commands, &["brain".to_owned()].into());
        assert_eq!(status.state, ProviderState::Ready);
        assert_eq!(status.version.as_deref(), Some("1.5.13"));
        assert_eq!(status.skills.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["brain"]);
        assert_eq!(status.commands.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["compact"]);
        assert!(status.models.iter().any(|m| m.id == "gemini-3.8-flash" && m.efforts == ["low", "medium", "high"]));
        assert!(status.models.iter().find(|m| m.is_default).is_some());
    }

    #[test]
    fn app_tool_outcomes_recover_visuals_proposals_and_failures_without_acp_output() {
        let mut translator = Translator::default();
        translator.begin("t1", false);
        // Two parallel html_render calls, finishing out of order: agy omits content and rawOutput.
        let first_in = json!({ "html": "<p>First</p>", "title": "Alpha", "toolSummary": "Show Alpha" });
        let second_in = json!({ "html": "<p>Second</p>", "title": "Beta", "toolSummary": "Show Beta" });
        translator.update(&json!({
            "update": { "sessionUpdate": "tool_call", "toolCallId": "c1", "name": "mcp_second-brain_html_render", "status": "in_progress", "kind": "other", "rawInput": first_in }
        }));
        translator.update(&json!({
            "update": { "sessionUpdate": "tool_call", "toolCallId": "c2", "name": "mcp_second-brain_html_render", "status": "in_progress", "kind": "other", "rawInput": second_in }
        }));
        translator.record_app_outcome(crate::mcp_http::CallOutcome {
            name: "html_render".into(),
            args: json!({ "html": "<p>Second</p>", "title": "Beta" }),
            output: format!("{}\nShown above your reply.", chat_model::visuals::marker("vis-beta")),
            success: true,
        });
        translator.record_app_outcome(crate::mcp_http::CallOutcome {
            name: "html_render".into(),
            args: json!({ "html": "<p>First</p>", "title": "Alpha" }),
            output: format!("{}\nShown above your reply.", chat_model::visuals::marker("vis-alpha")),
            success: true,
        });
        let done1 = translator.update(&json!({
            "update": { "sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "completed" }
        }));
        let done2 = translator.update(&json!({
            "update": { "sessionUpdate": "tool_call_update", "toolCallId": "c2", "status": "completed" }
        }));
        // A repeated completion from agy doesn't emit a second item or wipe the visual marker.
        let dup = translator.update(&json!({
            "update": { "sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "completed" }
        }));
        assert!(dup.is_empty(), "{dup:?}");
        let visual_of = |events: &[RuntimeEvent]| {
            events.iter().find_map(|e| match e {
                RuntimeEvent::Item { phase: Phase::Completed, item, .. } => {
                    item.output.as_deref().and_then(chat_model::visuals::visual_id).map(str::to_owned)
                }
                _ => None,
            })
        };
        assert_eq!(visual_of(&done1).as_deref(), Some("vis-alpha"));
        assert_eq!(visual_of(&done2).as_deref(), Some("vis-beta"));

        // A failed app tool (isError: true) marks the step Failed even when agy says completed.
        translator.update(&json!({
            "update": { "sessionUpdate": "tool_call", "toolCallId": "c3", "name": "mcp_second-brain_html_render", "status": "in_progress", "kind": "other", "rawInput": { "html": "<style></style>", "title": "Bad" } }
        }));
        translator.record_app_outcome(crate::mcp_http::CallOutcome {
            name: "html_render".into(),
            args: json!({ "html": "<style></style>", "title": "Bad" }),
            output: "Not shown. 1 problem with the explainer format".into(),
            success: false,
        });
        let done3 = translator.update(&json!({
            "update": { "sessionUpdate": "tool_call_update", "toolCallId": "c3", "status": "completed" }
        }));
        assert!(done3.iter().any(|e| matches!(
            e,
            RuntimeEvent::Item { phase: Phase::Completed, item, .. }
                if item.status == ActivityStatus::Failed && item.output.as_deref().is_some_and(|o| o.contains("Not shown"))
        )));
    }

    #[test]
    fn versions_and_sign_in_errors() {
        assert!(check_version("1.4.9").is_err());
        assert!(check_version("1.5.0").is_ok());
        assert!(version_notice(TESTED).is_none());
        assert!(version_notice("1.6.0").is_some());
        assert!(needs_sign_in(&RpcError { code: -32000, message: "Authentication required".into() }));
        assert!(!needs_sign_in(&RpcError { code: -32603, message: "Failed to read session x".into() }));
        assert_eq!(changed("a\nb\nc", "a\nB\nc"), ("b".to_owned(), "B".to_owned()));
    }
}
