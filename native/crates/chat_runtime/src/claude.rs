//! The Claude Code driver (docs/native-chat.md, D3): one long-lived
//! `claude -p` process per chat, spoken to over stream-json (NDJSON) with
//! its control protocol. Behaviour follows the Electron session
//! (`electron/claude/session.ts`, after T3 Code's ClaudeAdapter, upstream
//! 5cc99e1, MIT), reimplemented in Rust.
//!
//! **Clean room.** The Claude Agent SDK is "© Anthropic PBC. All rights
//! reserved." Nothing here comes from its JavaScript: the wire protocol was
//! implemented from observed traffic, `claude --help` and the type shapes
//! in `sdk.d.ts` (an interface description).
//!
//! - **Launch** with D3's flags; the hidden ones (`--permission-prompt-tool`,
//!   `--resume-session-at`) are dropped with a notice if the CLI ever
//!   rejects them, and the feature they serve degrades.
//! - **Control:** `initialize` (declaring our in-channel MCP server),
//!   `interrupt`, `set_model`, `set_permission_mode`; the CLI asks us
//!   `can_use_tool` (approvals and AskUserQuestion), `mcp_message` (our MCP
//!   server, answered here) and `elicitation`, and may withdraw a request
//!   with `control_cancel_request`.
//! - **Turns:** a turn's id is its user message's `uuid`; each turn records
//!   its anchor, the uuid of the session's last entry in it, for rewind and
//!   fork.
//! - **Resume:** a session the CLI can't find ("No conversation found")
//!   starts fresh and reports it (`SessionInfo::resumed == false`), so the
//!   chat shows the "could not restore" notice Codex chats get.

use crate::codex::Sink;
use crate::process::{self, Launch, Process};
use crate::tools::Tools;
use chat_model::models::claude_permission_mode;
use chat_model::*;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::io::{BufReader, Write};
use std::path::Path;
use std::process::{ChildStdin, ChildStdout};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const REQUEST_LIMIT: Duration = Duration::from_secs(60);
/// `initialize` answers in about 250 ms; a cold disk or a slow plugin sync can take longer.
const START_LIMIT: Duration = Duration::from_secs(30);
/// How long Stop waits for the CLI to take an interrupt (T3 `7195b6995`):
/// the session's other calls wait behind it.
const INTERRUPT_LIMIT: Duration = Duration::from_secs(10);

/// The version the driver and its hidden flags were checked against: the
/// live smoke test (`tests/live_claude.rs`) and every launch flag and
/// control subtype found in the binary, November 4, 2026.
pub const TESTED: &str = "2.1.318";
/// Our MCP server, declared as an `sdk` server and served over the control channel.
pub const MCP_SERVER: &str = "second-brain";
/// The MCP protocol version Claude Code 2.1.302's client asks for (still 2.1.318's: its manifest is parked); a manifest
/// with another version is not used (`sdk_mcp_manifests_parked`).
const MCP_PROTOCOL: &str = "2025-11-25";

// ---- the control channel ----

type Waiter = Sender<Result<Value, String>>;

struct Shared {
    pending: Mutex<HashMap<String, Waiter>>,
    closed: AtomicBool,
    reason: Mutex<Option<String>>,
}

/// NDJSON over the child's stdio: one writer thread owns stdin; one reader
/// thread routes `control_response`s to their waiting callers and hands
/// everything else to the session. Nothing blocks the reader on the user.
#[derive(Clone)]
struct Channel {
    shared: Arc<Shared>,
    writer: Sender<Option<Vec<u8>>>,
    next: Arc<AtomicU64>,
}

impl Channel {
    fn start(
        stdin: ChildStdin,
        stdout: ChildStdout,
        handle: impl Fn(Value) + Send + 'static,
        ended: impl FnOnce(&str) + Send + 'static,
        describe_end: impl FnOnce() -> String + Send + 'static,
    ) -> Channel {
        let shared = Arc::new(Shared { pending: Mutex::new(HashMap::new()), closed: AtomicBool::new(false), reason: Mutex::new(None) });
        let (writer, lines): (Sender<Option<Vec<u8>>>, Receiver<Option<Vec<u8>>>) = mpsc::channel();
        std::thread::Builder::new()
            .name("claude-writer".into())
            .spawn(move || {
                let mut stdin = stdin;
                while let Ok(Some(line)) = lines.recv() {
                    if stdin.write_all(&line).and_then(|_| stdin.flush()).is_err() {
                        break;
                    }
                }
                // Dropping stdin closes it: the CLI exits when its input ends.
            })
            .expect("spawn the writer");
        let reader_shared = shared.clone();
        std::thread::Builder::new()
            .name("claude-reader".into())
            .spawn(move || {
                let mut reader = BufReader::with_capacity(64 * 1024, stdout);
                let mut line = Vec::new();
                loop {
                    match crate::transport::read_line(&mut reader, &mut line, crate::transport::MAX_LINE_BYTES) {
                        Ok(crate::transport::Line::End) | Err(_) => break,
                        Ok(crate::transport::Line::TooLong(bytes)) => {
                            log::warn!("chat: skipped a line from Claude Code over the size limit ({bytes} bytes)");
                            continue;
                        }
                        Ok(crate::transport::Line::Read) => {}
                    }
                    let text = line.trim_ascii();
                    if text.is_empty() {
                        continue;
                    }
                    // A lone surrogate escape no longer drops the whole line.
                    let Some(mut message) = crate::transport::parse_line(text) else {
                        log::warn!("chat: an unreadable line from Claude Code ({} bytes)", text.len());
                        continue;
                    };
                    if message.get("type").and_then(Value::as_str) == Some("control_response") {
                        let response = message.get_mut("response").map(Value::take).unwrap_or(Value::Null);
                        let Some(id) = response.get("request_id").and_then(Value::as_str) else { continue };
                        let Some(waiter) = reader_shared.pending.lock().unwrap().remove(id) else { continue };
                        let result = match response.get("subtype").and_then(Value::as_str) {
                            Some("error") => {
                                Err(response.get("error").and_then(Value::as_str).unwrap_or("Claude Code reported an error.").to_owned())
                            }
                            _ => Ok(response.get("response").cloned().unwrap_or_else(|| json!({}))),
                        };
                        let _ = waiter.send(result);
                        continue;
                    }
                    handle(message);
                }
                let reason = describe_end();
                reader_shared.closed.store(true, Ordering::SeqCst);
                *reader_shared.reason.lock().unwrap() = Some(reason.clone());
                for (_, waiter) in reader_shared.pending.lock().unwrap().drain() {
                    let _ = waiter.send(Err(reason.clone()));
                }
                ended(&reason);
            })
            .expect("spawn the reader");
        Channel { shared, writer, next: Arc::new(AtomicU64::new(1)) }
    }

    fn send(&self, message: &Value) -> Result<(), String> {
        if self.shared.closed.load(Ordering::SeqCst) {
            return Err(self.shared.reason.lock().unwrap().clone().unwrap_or_else(|| "Claude Code stopped.".into()));
        }
        let mut bytes = serde_json::to_vec(message).map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        self.writer.send(Some(bytes)).map_err(|_| "Claude Code's input is closed.".to_owned())
    }

    /// A control request; the answer (`response`) arrives on the returned channel.
    fn request_async(&self, request: Value) -> Receiver<Result<Value, String>> {
        self.request_with_id(request).1
    }

    fn request_with_id(&self, request: Value) -> (String, Receiver<Result<Value, String>>) {
        let id = format!("notolibra-{}", self.next.fetch_add(1, Ordering::SeqCst));
        let (tx, rx) = mpsc::channel();
        self.shared.pending.lock().unwrap().insert(id.clone(), tx.clone());
        if let Err(error) = self.send(&json!({ "type": "control_request", "request_id": id, "request": request })) {
            self.shared.pending.lock().unwrap().remove(&id);
            let _ = tx.send(Err(error));
        }
        (id, rx)
    }

    fn request(&self, request: Value, limit: Duration) -> Result<Value, String> {
        let subtype = request.get("subtype").and_then(Value::as_str).unwrap_or("request").to_owned();
        let (id, rx) = self.request_with_id(request);
        rx.recv_timeout(limit).unwrap_or_else(|_| {
            // Its waiter goes (an answer after this is dropped).
            self.shared.pending.lock().unwrap().remove(&id);
            Err(format!("Claude Code didn't answer {subtype} in time."))
        })
    }

    /// Answers one of the CLI's control requests.
    fn answer(&self, request_id: &str, result: Result<Value, String>) {
        let response = match result {
            Ok(response) => json!({ "subtype": "success", "request_id": request_id, "response": response }),
            Err(error) => json!({ "subtype": "error", "request_id": request_id, "error": error }),
        };
        let _ = self.send(&json!({ "type": "control_response", "response": response }));
    }

    fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::SeqCst)
    }

    fn close(&self) {
        let _ = self.writer.send(None);
    }
}

// ---- helpers ----

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

fn basename(file: &str) -> String {
    file.rsplit(['/', '\\']).find(|s| !s.is_empty()).unwrap_or(file).to_owned()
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
    uuid::Uuid::new_v4().to_string()
}

/// A version as numbers (`2.1.302 (Claude Code)` → 2, 1, 302).
fn version_parts(version: &str) -> Option<(u32, u32, u32)> {
    let mut parts = version.split_whitespace().next()?.split('.').map(|p| p.parse::<u32>().ok());
    Some((parts.next()??, parts.next()??, parts.next().flatten().unwrap_or(0)))
}

/// A notice when the CLI is outside the tested range: older than
/// [`TESTED`], or a newer minor or major version.
pub fn version_notice(version: &str) -> Option<String> {
    let (found, tested) = (version_parts(version)?, version_parts(TESTED)?);
    if found < tested {
        Some(format!(
            "Claude Code {version} is older than the version this chat was tested with ({TESTED}). Update it with `claude update` if something doesn’t work."
        ))
    } else if (found.0, found.1) != (tested.0, tested.1) {
        Some(format!(
            "Claude Code {version} is newer than the version this chat was tested with ({TESTED}). It should work; if something doesn’t, this app may need an update."
        ))
    } else {
        None
    }
}

/// `describeTool`: a tool call as a work-log row (titles are this app's).
pub fn describe_tool(name: &str, input: &Value, status: ActivityStatus, id: &str) -> RuntimeItem {
    let running = status == ActivityStatus::Running;
    let file = text(input, "file_path").or_else(|| text(input, "notebook_path")).or_else(|| text(input, "path"));
    let path = text(input, "path");
    let item = |kind, title: String| RuntimeItem::new(id, Some(kind), status, title);
    if let Some(tool) = name.strip_prefix(&format!("mcp__{MCP_SERVER}__")) {
        let mut out = item(ActivityKind::Tool, crate::tools::title(tool, input, running));
        out.paths = path.map(|p| vec![p]);
        out.site = crate::tools::site(tool, input);
        return out;
    }
    match name {
        "Bash" => {
            let mut out = item(ActivityKind::Command, if running { "Running command" } else { "Ran command" }.into());
            out.detail = text(input, "command");
            out
        }
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => {
            let lines = |s: Option<String>, sign: char| {
                s.unwrap_or_default().split('\n').map(|l| format!("{sign}{l}")).collect::<Vec<_>>().join("\n")
            };
            let diff = if name == "Write" {
                text(input, "content").map(|c| lines(Some(c), '+'))
            } else {
                let edits: Vec<&Value> = if name == "MultiEdit" { list(input, "edits").iter().collect() } else { vec![input] };
                Some(
                    edits
                        .iter()
                        .map(|e| format!("{}\n{}", lines(text(e, "old_string"), '-'), lines(text(e, "new_string"), '+')))
                        .collect::<Vec<_>>()
                        .join("\n"),
                )
            };
            let files = file
                .clone()
                .map(|path| {
                    vec![FileChange {
                        path,
                        kind: if name == "Write" { FileChangeKind::Add } else { FileChangeKind::Update },
                        moved_to: None,
                        diff: clip(diff.filter(|d| !d.is_empty()), 8000),
                    }]
                })
                .unwrap_or_default();
            let verb = if running {
                "Editing"
            } else if name == "Write" {
                "Wrote"
            } else {
                "Edited"
            };
            let mut out =
                item(ActivityKind::FileChange, format!("{verb} {}", file.as_deref().map(basename).unwrap_or_else(|| "a file".into())));
            out.files = Some(files);
            out
        }
        "Read" | "NotebookRead" => {
            let mut out = item(
                ActivityKind::Tool,
                format!(
                    "{} {}",
                    if running { "Reading" } else { "Read" },
                    file.as_deref().map(basename).unwrap_or_else(|| "a file".into())
                ),
            );
            out.paths = file.map(|f| vec![f]);
            out
        }
        "Grep" => {
            let mut out = item(
                ActivityKind::Tool,
                format!("{} “{}”", if running { "Searching for" } else { "Searched for" }, text(input, "pattern").unwrap_or_default()),
            );
            out.detail = path.clone();
            out.paths = path.map(|p| vec![p]);
            out
        }
        "Glob" => {
            let mut out = item(
                ActivityKind::Tool,
                format!("{} files matching {}", if running { "Finding" } else { "Found" }, text(input, "pattern").unwrap_or_default()),
            );
            out.paths = path.map(|p| vec![p]);
            out
        }
        "LS" => {
            let mut out = item(
                ActivityKind::Tool,
                format!(
                    "{} {}",
                    if running { "Listing" } else { "Listed" },
                    path.as_deref().map(basename).unwrap_or_else(|| "files".into())
                ),
            );
            out.paths = path.map(|p| vec![p]);
            out
        }
        "WebSearch" => {
            let mut out = item(ActivityKind::WebSearch, if running { "Searching the web" } else { "Searched the web" }.into());
            out.detail = text(input, "query");
            out
        }
        "WebFetch" => {
            let url = text(input, "url");
            let host = url
                .as_deref()
                .and_then(|u| u.split_once("://"))
                .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(rest).to_owned())
                .or(url.clone());
            let mut out = item(
                ActivityKind::WebSearch,
                format!("{} {}", if running { "Reading" } else { "Read" }, host.unwrap_or_else(|| "a web page".into())),
            );
            out.detail = url;
            out
        }
        "Task" | "Agent" => {
            let mut out = item(ActivityKind::Tool, if running { "Running a subagent" } else { "Ran a subagent" }.into());
            out.detail = text(input, "description");
            // Its prompt, for the subagent's row and its chat.
            out.output = text(input, "prompt").map(|p| p.chars().take(4000).collect());
            out
        }
        // The task list: "Tasks 1/3 · …" opening to every step (T3's `todo_list` row).
        "TodoWrite" => {
            let steps: Vec<chat_model::plan::PlanStep> = list(input, "todos")
                .iter()
                .map(|todo| {
                    let status = match text(todo, "status").as_deref() {
                        Some("completed") => chat_model::plan::StepStatus::Completed,
                        Some("in_progress") => chat_model::plan::StepStatus::Running,
                        _ => chat_model::plan::StepStatus::Pending,
                    };
                    // The step under way reads as Claude says it ("Writing the tests").
                    let words = if status == chat_model::plan::StepStatus::Running {
                        text(todo, "activeForm").or_else(|| text(todo, "content"))
                    } else {
                        text(todo, "content")
                    };
                    chat_model::plan::PlanStep { text: words.unwrap_or_default(), status }
                })
                .collect();
            let title = if steps.is_empty() { "Plan".to_owned() } else { chat_model::plan::title(&steps) };
            let mut out = RuntimeItem::new(id, Some(ActivityKind::Plan), ActivityStatus::Completed, title);
            out.detail = Some(chat_model::plan::checklist(&steps, None)).filter(|d| !d.is_empty());
            out
        }
        "Skill" => item(
            ActivityKind::Tool,
            format!(
                "{} skill {}",
                if running { "Using" } else { "Used" },
                text(input, "skill").or_else(|| text(input, "command")).unwrap_or_default()
            )
            .trim()
            .to_owned(),
        ),
        _ => {
            let title = name
                .strip_prefix("mcp__")
                .and_then(|rest| rest.split_once("__"))
                .map(|(server, tool)| format!("{server} · {tool}"))
                .unwrap_or_else(|| name.to_owned());
            item(ActivityKind::Tool, title)
        }
    }
}

/// Our MCP server's answer to one JSON-RPC message from the CLI's client
/// (`None` for notifications). It lists the app tools the host offers;
/// their calls are answered later ([`mcp_call`]), so this answers only
/// calls of tools it doesn't have.
pub fn mcp_reply(message: &Value, tools: &Tools) -> Option<Value> {
    let id = message.get("id").cloned()?;
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let result = match method {
        "initialize" => initialize_result(),
        "tools/list" => tools.mcp_tools(),
        "ping" => json!({}),
        "tools/call" => {
            let name = message.get("params").and_then(|p| text(p, "name")).unwrap_or_default();
            json!({ "content": [{ "type": "text", "text": format!("Notolibra has no tool named {name}.") }], "isError": true })
        }
        _ => {
            return Some(
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("Method not found: {method}") } }),
            );
        }
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn initialize_result() -> Value {
    json!({ "protocolVersion": MCP_PROTOCOL, "capabilities": { "tools": {} }, "serverInfo": { "name": MCP_SERVER, "version": env!("CARGO_PKG_VERSION") } })
}

/// A `tools/call` of a tool the host offers: (JSON-RPC id, tool, arguments).
pub(crate) fn mcp_call(message: &Value, tools: &Tools) -> Option<(Value, String, Value)> {
    if message.get("method").and_then(Value::as_str) != Some("tools/call") {
        return None;
    }
    let id = message.get("id").cloned()?;
    let params = message.get("params")?;
    let name = text(params, "name")?;
    if !tools.offers(&name) {
        return None;
    }
    Some((id, name, params.get("arguments").cloned().filter(Value::is_object).unwrap_or(json!({}))))
}

/// `initialize`: our MCP server, with its handshake answers up front
/// (`sdkMcpServerManifests`); the CLI may still ask over `mcp_message`, and
/// is always answered.
fn initialize_request(tools: &Tools) -> Value {
    json!({
        "subtype": "initialize",
        "sdkMcpServers": [MCP_SERVER],
        "sdkMcpServerManifests": { MCP_SERVER: { "initializeResult": initialize_result(), "toolsListResult": tools.mcp_tools() } },
        // Each agent reports a one-line status as it works (`task_progress.summary`).
        "agentProgressSummaries": true,
        // We stop tasks one by one (`stop_task`), so Stop spares background agents.
        "perTaskStopAffordance": true,
    })
}

/// A minimal base64 (standard alphabet, padded) for image blocks.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            out.push(if i <= chunk.len() { ALPHABET[(n >> shift & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// A PDF as a base64 document block (as T3 sends them since `532023a24`);
/// one that can't be read goes by its path alone.
fn document_block(file: &TurnFile) -> Option<Value> {
    let bytes = std::fs::read(&file.path).ok().filter(|b| b.starts_with(b"%PDF-"))?;
    Some(json!({ "type": "document", "source": { "type": "base64", "media_type": "application/pdf", "data": base64(&bytes) } }))
}

fn image_block(path: &str) -> Option<Value> {
    let bytes = std::fs::read(path).ok()?;
    let lower = path.to_ascii_lowercase();
    let mime = if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".gif") {
        "image/gif"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else {
        "image/png"
    };
    Some(json!({ "type": "image", "source": { "type": "base64", "media_type": mime, "data": base64(&bytes) } }))
}

// ---- launching ----

/// Flags the CLI might stop accepting, and what goes without them. The
/// first two are hidden (not in `--help`).
fn degraded(flag: &str) -> Option<&'static str> {
    Some(match flag {
        "--permission-prompt-tool" => {
            "This version of Claude Code can’t ask for approvals here, so anything that needs one is refused. Choose Full access, or update Claude Code."
        }
        "--resume-session-at" => {
            "This version of Claude Code can’t resume at an earlier reply, so this chat continues from its latest one. Update Claude Code to rewind."
        }
        "--fork-session" => {
            "This version of Claude Code can’t fork a session, so this chat starts with no history from the one it came from."
        }
        "--include-partial-messages" => "This version of Claude Code doesn’t stream replies; each one appears when it’s finished.",
        "--allow-dangerously-skip-permissions" => {
            "This version of Claude Code can’t switch to Full access during a chat; it applies from the next start."
        }
        _ => return None,
    })
}

/// D3's command line for a session. `skip`: flags the CLI rejected.
pub fn launch_args(spec: &SessionSpec, start: &Start, skip: &[String]) -> Vec<String> {
    let mut args: Vec<String> =
        ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"].map(str::to_owned).to_vec();
    let mut flag = |name: &str, value: Option<String>| {
        if skip.iter().any(|s| s == name) {
            return;
        }
        args.push(name.to_owned());
        args.extend(value);
    };
    flag("--include-partial-messages", None);
    flag("--permission-prompt-tool", Some("stdio".into()));
    flag("--mcp-config", Some(json!({ "mcpServers": { MCP_SERVER: { "type": "sdk", "name": MCP_SERVER } } }).to_string()));
    flag("--setting-sources", Some("user,project,local".into()));
    flag("--append-system-prompt", Some(spec.instructions.clone()));
    // The chat store's attached files, readable without asking (T3 adds its attachments folder).
    for dir in &spec.read_dirs {
        flag("--add-dir", Some(dir.clone()));
    }
    flag("--permission-mode", Some(claude_permission_mode(spec.settings.mode).into()));
    // Always allowed, so switching to Full access mid-chat can enter bypassPermissions.
    flag("--allow-dangerously-skip-permissions", None);
    if let Some(model) = chat_model::models::claude_api_model(&spec.settings, &[]) {
        flag("--model", Some(model));
    }
    if let Some(effort) = &spec.settings.effort {
        flag("--effort", Some(effort.clone()));
    }
    let mut settings = Map::new();
    if spec.settings.fast == Some(true) {
        settings.insert("fastMode".into(), json!(true));
    }
    if let Some(thinking) = spec.settings.thinking {
        settings.insert("alwaysThinkingEnabled".into(), json!(thinking));
    }
    // Settings → Chat's size; without it Claude compacts at its own default.
    if let Some(tokens) = spec.auto_compact {
        settings.insert("autoCompactWindow".into(), json!(tokens));
    }
    if !settings.is_empty() {
        flag("--settings", Some(Value::Object(settings).to_string()));
    }
    match start {
        Start::New { session } => flag("--session-id", Some(session.clone())),
        Start::Resume { session, at } => {
            flag("--resume", Some(session.clone()));
            if let Some(at) = at {
                flag("--resume-session-at", Some(at.clone()));
            }
        }
        Start::Fork { from, at, session } => {
            flag("--resume", Some(from.clone()));
            flag("--fork-session", None);
            flag("--session-id", Some(session.clone()));
            if let Some(at) = at {
                flag("--resume-session-at", Some(at.clone()));
            }
        }
    }
    args
}

/// Where a session starts.
#[derive(Clone, Debug, PartialEq)]
pub enum Start {
    New { session: String },
    Resume { session: String, at: Option<String> },
    Fork { from: String, at: Option<String>, session: String },
}

impl Start {
    fn of(spec: &SessionSpec) -> Start {
        match (&spec.fork, &spec.resume) {
            (Some(fork), _) => Start::Fork { from: fork.provider_thread_id.clone(), at: fork.anchor.clone(), session: new_id() },
            (None, Some(session)) => Start::Resume { session: session.clone(), at: spec.resume_at.clone() },
            (None, None) => Start::New { session: new_id() },
        }
    }

    fn session(&self) -> &str {
        match self {
            Start::New { session } | Start::Resume { session, .. } | Start::Fork { session, .. } => session,
        }
    }
}

/// Why a launch didn't reach `initialize`.
enum Failed {
    /// "No conversation found": the session to resume is gone.
    Missing,
    /// "error: unknown option '--flag'".
    Rejected(String),
    Other(String),
}

fn classify(stderr: &[String], reason: String) -> Failed {
    for line in stderr {
        if line.contains("No conversation found") {
            return Failed::Missing;
        }
        if let Some(rest) = line.split("unknown option '").nth(1) {
            return Failed::Rejected(rest.split('\'').next().unwrap_or("").to_owned());
        }
    }
    Failed::Other(reason)
}

fn exit_reason(process: &Process) -> String {
    let code = process.exit_code().flatten();
    let detail = process.recent_errors.lock().unwrap().last().cloned();
    match (code, detail) {
        (_, Some(detail)) => format!("Claude Code stopped: {detail}"),
        (Some(code), None) => format!("Claude Code exited (code {code})."),
        (None, None) => "Claude Code stopped.".into(),
    }
}

// ---- the session ----

/// How a waiting request is answered.
enum Answer {
    /// `can_use_tool`: allow (with session rules) or deny.
    Permission { name: String, input: Value, suggestions: Vec<Value> },
    /// AskUserQuestion, through `can_use_tool`.
    Question { input: Value, questions: Vec<ChatQuestion> },
    /// An MCP elicitation, in Codex's shape so its rules apply.
    Elicitation(Value),
}

struct Waiting {
    /// The CLI's control request id.
    control: String,
    answer: Answer,
}

/// A streamed text block of one API message.
struct Streamed {
    item: String,
    text: String,
    done: bool,
}

struct OpenTool {
    name: String,
    input: Value,
    turn: String,
}

struct State {
    session: String,
    mode: RuntimeMode,
    model: Option<String>,
    active_turn: Option<String>,
    /// The session's latest entry (assistant and tool-result messages, compaction boundaries).
    last_entry: Option<String>,
    interrupted: bool,
    message: String,
    /// Open thinking blocks by stream index: (item id, text).
    thinking: HashMap<i64, (String, String)>,
    streamed: HashMap<String, Vec<Streamed>>,
    tools: HashMap<String, OpenTool>,
    waiting: HashMap<String, Waiting>,
    last_usage: Option<Map<String, Value>>,
    compacting: Option<String>,
    /// The first message's `session_id` was compared with the one asked for.
    checked: bool,
    /// A steer went out: if the reply ends before taking it, Claude answers
    /// it as a turn of its own, which gets an id as it starts.
    follow_up: bool,
    /// Stop came while a steer was out: the turn Claude would start for it
    /// is stopped too (audit §2.1 #8; Stop means stop).
    stop_follow_up: bool,
    /// Slash commands and skills the CLI knows, for `$name` dispatch.
    commands: Vec<String>,
    /// Tool calls inside subagents, by id: the call that launched the agent, and the tool.
    child_tools: HashMap<String, (String, OpenTool)>,
    /// The app tools, served by our MCP server.
    app_tools: Tools,
}

pub struct ClaudeSession {
    channel: Channel,
    process: Arc<Process>,
    state: Arc<Mutex<State>>,
    sink: Sink,
    pub info: SessionInfo,
    pub version: Option<String>,
    /// The CLI's `initialize` answer (commands, models, account).
    pub initialized: Value,
}

struct Launched {
    channel: Channel,
    process: Arc<Process>,
    state: Arc<Mutex<State>>,
    initialized: Value,
    armed: Arc<AtomicBool>,
}

fn launch(launch: &Launch, spec: &SessionSpec, start: &Start, skip: &[String], sink: &Sink, tools: &Tools) -> Result<Launched, Failed> {
    let args = launch_args(spec, start, skip);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let spawned = process::spawn(launch, &args, Path::new(&spec.cwd), &[("CLAUDE_CODE_AUTO_CONNECT_IDE", "0")], process::claude_stderr)
        .map_err(Failed::Other)?;
    let state = Arc::new(Mutex::new(State {
        session: start.session().to_owned(),
        mode: spec.settings.mode,
        model: chat_model::models::claude_api_model(&spec.settings, &[]),
        active_turn: None,
        last_entry: None,
        interrupted: false,
        message: String::new(),
        thinking: HashMap::new(),
        streamed: HashMap::new(),
        tools: HashMap::new(),
        child_tools: HashMap::new(),
        waiting: HashMap::new(),
        last_usage: None,
        compacting: None,
        checked: false,
        follow_up: false,
        stop_follow_up: false,
        commands: Vec::new(),
        app_tools: tools.clone(),
    }));
    let process = spawned.process.clone();
    let reason_process = spawned.process.clone();
    // Exits before the start succeeded are the start's to report, not the chat's.
    let armed = Arc::new(AtomicBool::new(false));
    let (ended_sink, ended_armed) = (sink.clone(), armed.clone());
    let (handler_state, handler_sink) = (state.clone(), sink.clone());
    let slot: Arc<Mutex<Option<Channel>>> = Arc::new(Mutex::new(None));
    let handler_slot = slot.clone();
    let channel = Channel::start(
        spawned.stdin,
        spawned.stdout,
        move |message| {
            let channel = handler_slot.lock().unwrap().clone();
            if let Some(channel) = channel {
                handle(message, &handler_state, &handler_sink, &channel);
            }
        },
        move |reason| {
            if ended_armed.load(Ordering::SeqCst) {
                ended_sink(RuntimeEvent::Exited { message: reason.to_owned() })
            }
        },
        move || {
            // Give the process a moment to report its exit status and last words.
            std::thread::sleep(Duration::from_millis(50));
            exit_reason(&reason_process)
        },
    );
    *slot.lock().unwrap() = Some(channel.clone());
    match channel.request(initialize_request(tools), START_LIMIT) {
        Ok(initialized) => Ok(Launched { channel, process, state, initialized, armed }),
        Err(reason) => {
            channel.close();
            process.stop(Duration::from_millis(500));
            let stderr = process.recent_errors.lock().unwrap().clone();
            Err(classify(&stderr, reason))
        }
    }
}

impl ClaudeSession {
    /// Starts `claude` for the chat (new, resumed, rewound or forked) and
    /// initializes it. No message is sent, so nothing is saved yet.
    pub fn start(program: &Launch, spec: &SessionSpec, sink: Sink, tools: Tools) -> Result<ClaudeSession, String> {
        let mut start = Start::of(spec);
        let mut skip: Vec<String> = Vec::new();
        let mut resumed = !matches!(start, Start::New { .. });
        let mut notices: Vec<String> = Vec::new();
        let launched = loop {
            match launch(program, spec, &start, &skip, &sink, &tools) {
                Ok(launched) => break launched,
                // The session (or the fork's source) is gone: start afresh and say so.
                Err(Failed::Missing) if resumed => {
                    log::warn!("chat: Claude Code could not find session {}; starting a new one", start.session());
                    start = Start::New { session: new_id() };
                    resumed = false;
                }
                Err(Failed::Rejected(flag)) if !skip.contains(&flag) && degraded(&flag).is_some() => {
                    log::warn!("chat: Claude Code rejected {flag}; going on without it");
                    notices.push(degraded(&flag).unwrap_or_default().to_owned());
                    if flag == "--fork-session" {
                        start = Start::New { session: new_id() };
                        resumed = false;
                    }
                    skip.push(flag);
                }
                Err(Failed::Rejected(flag)) => {
                    return Err(format!("Claude Code doesn’t accept {flag}. Update Claude Code, then try again."));
                }
                Err(Failed::Missing) => return Err("Claude Code could not find this conversation.".into()),
                Err(Failed::Other(message)) => return Err(message),
            }
        };
        let Launched { channel, process, state, initialized, armed } = launched;
        armed.store(true, Ordering::SeqCst);
        if channel.is_closed() {
            process.stop(Duration::from_millis(200));
            return Err(exit_reason(&process));
        }
        let version = text(&initialized, "claude_code_version");
        state.lock().unwrap().commands = list(&initialized, "commands").iter().filter_map(|c| text(c, "name")).collect();
        for notice in notices {
            sink(RuntimeEvent::Warning { message: notice });
        }
        let model = state.lock().unwrap().model.clone();
        let info = SessionInfo { provider_thread_id: start.session().to_owned(), resumed, model };
        Ok(ClaudeSession { channel, process, state, sink, info, version, initialized })
    }

    fn set_mode(&self, mode: RuntimeMode) -> Result<(), String> {
        // Auto on a Claude Code too old for it runs as Edit vault.
        let sent = chat_model::models::effective_mode(mode, ProviderId::Claude, self.version.as_deref());
        self.channel.request(json!({ "subtype": "set_permission_mode", "mode": claude_permission_mode(sent) }), REQUEST_LIMIT)?;
        self.state.lock().unwrap().mode = mode;
        Ok(())
    }

    fn set_model(&self, model: Option<String>) -> Result<(), String> {
        self.channel.request(json!({ "subtype": "set_model", "model": model }), REQUEST_LIMIT)?;
        self.state.lock().unwrap().model = model;
        Ok(())
    }

    /// Sends a user message as the start of a turn; its uuid is the turn's id.
    /// A reply Claude started by itself may be under way (a wake run the
    /// chat hadn't seen yet): the message joins it, so that turn ends with
    /// its own `result` instead of being left running (its id is returned).
    fn send_message(&self, content: Vec<Value>) -> String {
        let fresh = new_id();
        let (turn, joined) = {
            let mut state = self.state.lock().unwrap();
            match state.active_turn.clone() {
                Some(running) => (running, true),
                None => {
                    state.active_turn = Some(fresh.clone());
                    state.last_usage = None;
                    state.interrupted = false;
                    state.follow_up = false;
                    state.stop_follow_up = false;
                    (fresh.clone(), false)
                }
            }
        };
        if joined {
            // Answered after the running reply, as a turn of its own (it gets an id as it starts).
            self.state.lock().unwrap().follow_up = true;
        } else {
            (self.sink)(RuntimeEvent::TurnStarted { turn: turn.clone() });
        }
        let message = json!({ "type": "user", "session_id": "", "parent_tool_use_id": null, "uuid": fresh, "message": { "role": "user", "content": content } });
        if let Err(error) = self.channel.send(&message) {
            log::warn!("chat: could not send to Claude Code: {error}");
        }
        turn
    }

    /// Runs one call; blocks for Claude Code's answer (milliseconds).
    pub fn call(&self, call: ProviderCall) -> EffectResult {
        match call {
            ProviderCall::SendTurn(input) => {
                let (mode, model) = {
                    let state = self.state.lock().unwrap();
                    (state.mode, state.model.clone())
                };
                if input.mode != mode
                    && let Err(error) = self.set_mode(input.mode)
                {
                    return EffectResult::Turn(Err(error));
                }
                if input.model.is_some()
                    && input.model != model
                    && let Err(error) = self.set_model(input.model.clone())
                {
                    return EffectResult::Turn(Err(error));
                }
                if self.channel.is_closed() {
                    return EffectResult::Turn(Err(exit_reason(&self.process)));
                }
                let mut content: Vec<Value> = input.images.iter().filter_map(|path| image_block(path)).collect();
                // PDFs within the budget as documents too (T3 `532023a24`); every file is named in the text.
                content.extend(input.files.iter().filter(|f| f.document).filter_map(document_block));
                // A `$skill` becomes Claude's `/skill …`, which must start the last text block.
                let commands = self.state.lock().unwrap().commands.clone();
                let (leading, command) = chat_model::skills::dispatch_skill(&input.text, &|name| commands.iter().any(|c| c == name));
                if !leading.trim().is_empty() || command.is_none() {
                    content.push(json!({ "type": "text", "text": leading }));
                }
                if let Some(command) = command {
                    content.push(json!({ "type": "text", "text": command }));
                }
                EffectResult::Turn(Ok(self.send_message(content)))
            }
            ProviderCall::Steer(input) => {
                // Claude takes the words at its next tool call, or answers them
                // straight after the reply as a turn of their own.
                if self.state.lock().unwrap().active_turn.is_none() {
                    return EffectResult::Steered(Ok(false));
                }
                let mut content: Vec<Value> = input.images.iter().filter_map(|path| image_block(path)).collect();
                content.push(json!({ "type": "text", "text": input.text }));
                self.state.lock().unwrap().follow_up = true;
                let message = json!({ "type": "user", "session_id": "", "parent_tool_use_id": null, "priority": "next", "uuid": new_id(), "message": { "role": "user", "content": content } });
                EffectResult::Steered(self.channel.send(&message).map(|_| true))
            }
            // Claude rewinds by resuming at an entry: the engine restarts it.
            ProviderCall::Revert { .. } => EffectResult::Done(Ok(())),
            ProviderCall::Interrupt => {
                // Parked approvals are settled first so a pending card can't hold up the stop.
                self.settle_all(ApprovalDecision::Cancel);
                {
                    let mut state = self.state.lock().unwrap();
                    state.interrupted = true;
                    state.stop_follow_up = state.follow_up;
                }
                EffectResult::Done(self.channel.request(json!({ "subtype": "interrupt" }), INTERRUPT_LIMIT).map(|_| ()))
            }
            ProviderCall::Respond { request, decision, answers } => EffectResult::Responded(self.respond(&request, decision, answers)),
            ProviderCall::Compact => {
                if self.channel.is_closed() {
                    return EffectResult::Done(Err(exit_reason(&self.process)));
                }
                self.send_message(vec![json!({ "type": "text", "text": "/compact" })]);
                EffectResult::Done(Ok(()))
            }
            ProviderCall::SetMode(mode) => {
                // Full access means no asking: requests already waiting are allowed too.
                if mode == RuntimeMode::FullAccess {
                    self.settle_all(ApprovalDecision::Accept);
                }
                EffectResult::Done(self.set_mode(mode))
            }
            ProviderCall::SetModel(model) => EffectResult::Done(self.set_model(model)),
            ProviderCall::StopTask { task } => {
                EffectResult::Done(self.channel.request(json!({ "subtype": "stop_task", "task_id": task }), REQUEST_LIMIT).map(|_| ()))
            }
            // Goals are Codex's (the engine sends none to Claude).
            ProviderCall::Goal { input: Some(_), .. } => EffectResult::Turn(Err("Goals are a Codex feature.".into())),
            ProviderCall::Goal { .. } => EffectResult::Done(Err("Goals are a Codex feature.".into())),
        }
    }

    fn respond(&self, request: &str, decision: ApprovalDecision, answers: Option<QuestionAnswers>) -> bool {
        let Some(waiting) = self.state.lock().unwrap().waiting.remove(request) else { return false };
        let result = match waiting.answer {
            Answer::Permission { name, input, suggestions } => match decision {
                ApprovalDecision::Decline => json!({ "behavior": "deny", "message": "The user declined this tool call." }),
                ApprovalDecision::Cancel => json!({ "behavior": "deny", "message": "The tool call was cancelled." }),
                ApprovalDecision::Accept => json!({ "behavior": "allow", "updatedInput": input }),
                // "For this chat" and "always" both last as long as this session.
                _ => {
                    let lasting: Vec<Value> = if suggestions.is_empty() {
                        vec![json!({ "type": "addRules", "rules": [{ "toolName": name }], "behavior": "allow", "destination": "session" })]
                    } else {
                        suggestions
                            .into_iter()
                            .map(|mut update| {
                                update["destination"] = json!("session");
                                update
                            })
                            .collect()
                    };
                    json!({ "behavior": "allow", "updatedInput": input, "updatedPermissions": lasting })
                }
            },
            Answer::Question { input, questions } => {
                if decision == ApprovalDecision::Accept {
                    // Claude reads answers by question text; several choices are comma-separated.
                    let answers = answers.unwrap_or_default();
                    let map: Map<String, Value> = questions
                        .iter()
                        .map(|q| (q.question.clone(), json!(answers.get(&q.id).map(|a| a.join(", ")).unwrap_or_default())))
                        .collect();
                    json!({ "behavior": "allow", "updatedInput": { "questions": input.get("questions").cloned().unwrap_or(Value::Null), "answers": map } })
                } else if decision == ApprovalDecision::Decline {
                    json!({ "behavior": "deny", "message": "The user dismissed the question without answering. Go on as best you can, or ask in your reply." })
                } else {
                    json!({ "behavior": "deny", "message": "The question was cancelled." })
                }
            }
            Answer::Elicitation(params) => {
                let mut answer = crate::codex::elicitation_response(&params, decision);
                if let Some(answer) = answer.as_object_mut() {
                    answer.remove("_meta");
                }
                answer
            }
        };
        self.channel.answer(&waiting.control, Ok(result));
        (self.sink)(RuntimeEvent::RequestResolved { request: request.to_owned(), decision });
        true
    }

    fn settle_all(&self, decision: ApprovalDecision) {
        let ids: Vec<String> = self.state.lock().unwrap().waiting.keys().cloned().collect();
        for id in ids {
            self.respond(&id, decision, None);
        }
    }

    /// Asks the CLI for something read-only (`mcp_status`, `get_context_usage`).
    pub fn control(&self, request: Value) -> Result<Value, String> {
        self.channel.request(request, REQUEST_LIMIT)
    }

    /// Closes stdin and stops the process group. The last thing a session's owner does.
    pub fn shutdown(self, grace: Duration) {
        self.settle_all(ApprovalDecision::Cancel);
        self.channel.close();
        self.process.stop(grace);
    }
}

/// Builds Codex's elicitation params from Claude's request, so one set of
/// rules decides what an elicitation offers and answers.
fn elicitation_params(request: &Value) -> Value {
    json!({
        "serverName": text(request, "mcp_server_name"),
        "message": text(request, "message").unwrap_or_default(),
        "mode": text(request, "mode").unwrap_or_else(|| "form".into()),
        "url": request.get("url"),
        "requestedSchema": request.get("requested_schema").cloned().unwrap_or(json!({ "type": "object", "properties": {} })),
        "_meta": { "app_name": text(request, "display_name").or_else(|| text(request, "title")).or_else(|| text(request, "mcp_server_name")) },
    })
}

fn finish_turn(state: &Mutex<State>, sink: &Sink, outcome: TurnState, error: Option<String>) {
    let (turn, closing, anchor) = {
        let mut state = state.lock().unwrap();
        let Some(turn) = state.active_turn.take() else { return };
        let closing: Vec<(String, OpenTool)> = {
            let ids: Vec<String> = state.tools.iter().filter(|(_, t)| t.turn == turn).map(|(id, _)| id.clone()).collect();
            ids.into_iter().filter_map(|id| state.tools.remove(&id).map(|t| (id, t))).collect()
        };
        state.interrupted = false;
        (turn, closing, state.last_entry.clone())
    };
    for (id, tool) in closing {
        let status = if outcome == TurnState::Completed { ActivityStatus::Completed } else { ActivityStatus::Failed };
        sink(RuntimeEvent::Item { phase: Phase::Completed, turn: turn.clone(), item: describe_tool(&tool.name, &tool.input, status, &id) });
    }
    // The turn's last session entry: a rewind to after this turn, or a fork from it, resumes there.
    sink(RuntimeEvent::TurnCompleted { turn, state: outcome, error, anchor });
}

fn is_tool_block(block: &Value) -> bool {
    matches!(block.get("type").and_then(Value::as_str), Some("tool_use" | "server_tool_use" | "mcp_tool_use"))
}

/// One message from the CLI. Runs on the reader thread and never blocks:
/// requests that need the user wait in `state.waiting`.
fn handle(message: Value, state: &Mutex<State>, sink: &Sink, channel: &Channel) {
    let kind = message.get("type").and_then(Value::as_str).unwrap_or("");
    match kind {
        "control_request" => return control_request(&message, state, sink, channel),
        "control_cancel_request" => {
            let Some(control) = text(&message, "request_id") else { return };
            let id = {
                let mut state = state.lock().unwrap();
                let id = state.waiting.iter().find(|(_, w)| w.control == control).map(|(id, _)| id.clone());
                if let Some(id) = &id {
                    state.waiting.remove(id);
                }
                id
            };
            if let Some(id) = id {
                sink(RuntimeEvent::RequestResolved { request: id, decision: ApprovalDecision::Cancel });
            }
            return;
        }
        _ => {}
    }
    // A subagent's own messages go to its chat (keyed by the call that launched it).
    if let Some(parent) = message.get("parent_tool_use_id").and_then(Value::as_str) {
        return child_message(&message, parent, state, sink);
    }
    // A session other than the one asked for means the CLI lost it (D3, `ResumeOutcome::Fresh`).
    if let Some(session) = text(&message, "session_id").filter(|s| !s.is_empty()) {
        let mut state = state.lock().unwrap();
        if !state.checked {
            state.checked = true;
            if session != state.session {
                log::warn!("chat: Claude Code answered as session {session}, not {}", state.session);
                state.session = session;
                drop(state);
                sink(RuntimeEvent::Warning { message: "Claude could not restore this conversation’s history, so it started a fresh session. Earlier messages remain here for you.".into() });
            }
        }
    }
    // A steer the reply finished before taking runs as its own turn: it gets
    // an id as it starts. So does a reply Claude starts by itself, when
    // background work it was waiting on finishes.
    if matches!(kind, "stream_event" | "assistant") {
        let started = {
            let mut state = state.lock().unwrap();
            if state.active_turn.is_none() {
                let turn = new_id();
                state.active_turn = Some(turn.clone());
                state.follow_up = false;
                state.last_usage = None;
                // The steer's own turn after a Stop: it is stopped as it starts.
                let stop = std::mem::take(&mut state.stop_follow_up);
                state.interrupted = stop;
                Some((turn, stop))
            } else {
                None
            }
        };
        if let Some((turn, stop)) = started {
            sink(RuntimeEvent::TurnStarted { turn });
            if stop {
                let _ = channel.request_async(json!({ "subtype": "interrupt" }));
            }
        }
    }
    let subtype = message.get("subtype").and_then(Value::as_str);
    let uuid = text(&message, "uuid");
    if matches!(kind, "assistant" | "user") || (kind == "system" && subtype == Some("compact_boundary")) {
        if let Some(uuid) = &uuid {
            let turn = {
                let mut state = state.lock().unwrap();
                state.last_entry = Some(uuid.clone());
                state.active_turn.clone()
            };
            // Reported as it's saved, so a reply that is stopped, fails or
            // outlives the app still moves the chat past a rewind's start.
            if let Some(turn) = turn {
                sink(RuntimeEvent::Anchor { turn, anchor: uuid.clone() });
            }
        }
    }
    let turn = state.lock().unwrap().active_turn.clone().unwrap_or_default();
    match kind {
        "stream_event" => {
            let event = message.get("event").cloned().unwrap_or(Value::Null);
            let index = event.get("index").and_then(Value::as_i64).unwrap_or(-1);
            match event.get("type").and_then(Value::as_str) {
                Some("message_start") => {
                    let mut state = state.lock().unwrap();
                    state.message = event.get("message").and_then(|m| text(m, "id")).unwrap_or_else(new_id);
                    state.thinking.clear();
                }
                Some("message_delta") => {
                    if let Some(usage) = event.get("usage").and_then(Value::as_object) {
                        let mut state = state.lock().unwrap();
                        let merged = state.last_usage.get_or_insert_with(Map::new);
                        for (k, v) in usage {
                            merged.insert(k.clone(), v.clone());
                        }
                    }
                }
                Some("content_block_start") => {
                    let block = event.get("content_block").cloned().unwrap_or(Value::Null);
                    let mut guard = state.lock().unwrap();
                    let message_id = guard.message.clone();
                    match block.get("type").and_then(Value::as_str) {
                        Some("text") => guard.streamed.entry(message_id.clone()).or_default().push(Streamed {
                            item: format!("{message_id}:{index}"),
                            text: String::new(),
                            done: false,
                        }),
                        Some("thinking") => {
                            let item = format!("{message_id}:{index}:thinking");
                            guard.thinking.insert(index, (item.clone(), String::new()));
                            drop(guard);
                            sink(RuntimeEvent::Item {
                                phase: Phase::Started,
                                turn,
                                item: RuntimeItem::new(item, Some(ActivityKind::Reasoning), ActivityStatus::Running, "Thinking"),
                            });
                        }
                        _ if is_tool_block(&block) => {
                            let (Some(id), Some(name)) = (text(&block, "id"), text(&block, "name")) else { return };
                            guard.tools.insert(id.clone(), OpenTool { name: name.clone(), input: json!({}), turn: turn.clone() });
                            drop(guard);
                            sink(RuntimeEvent::Item {
                                phase: Phase::Started,
                                turn,
                                item: describe_tool(&name, &json!({}), ActivityStatus::Running, &id),
                            });
                        }
                        _ => {}
                    }
                }
                Some("content_block_delta") => {
                    let delta = event.get("delta").cloned().unwrap_or(Value::Null);
                    match delta.get("type").and_then(Value::as_str) {
                        Some("text_delta") => {
                            let Some(words) = text(&delta, "text").filter(|t| !t.is_empty()) else { return };
                            let item = {
                                let mut state = state.lock().unwrap();
                                let message_id = state.message.clone();
                                let item = format!("{message_id}:{index}");
                                if let Some(open) = state.streamed.get_mut(&message_id).and_then(|l| l.iter_mut().find(|s| s.item == item))
                                {
                                    open.text.push_str(&words);
                                }
                                item
                            };
                            sink(RuntimeEvent::Delta { turn, item, stream: DeltaStream::AssistantText, text: words });
                        }
                        Some("thinking_delta") => {
                            let Some(words) = text(&delta, "thinking").filter(|t| !t.is_empty()) else { return };
                            let item = {
                                let mut state = state.lock().unwrap();
                                let Some((item, text)) = state.thinking.get_mut(&index) else { return };
                                text.push_str(&words);
                                item.clone()
                            };
                            sink(RuntimeEvent::Delta { turn, item, stream: DeltaStream::ReasoningSummary, text: words });
                        }
                        _ => {}
                    }
                }
                Some("content_block_stop") => {
                    let Some((item, thought)) = state.lock().unwrap().thinking.remove(&index) else { return };
                    let mut done = RuntimeItem::new(item, Some(ActivityKind::Reasoning), ActivityStatus::Completed, "Thought");
                    done.detail = Some(thought.trim().to_owned()).filter(|t| !t.is_empty());
                    sink(RuntimeEvent::Item { phase: Phase::Completed, turn, item: done });
                }
                _ => {}
            }
        }
        "assistant" => {
            let body = message.get("message").cloned().unwrap_or(Value::Null);
            let message_id = text(&body, "id").unwrap_or_default();
            if let Some(usage) = body.get("usage").and_then(Value::as_object) {
                state.lock().unwrap().last_usage = Some(usage.clone());
            }
            for (index, block) in list(&body, "content").iter().enumerate() {
                match block.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        let Some(full) = text(block, "text").filter(|t| !t.is_empty()) else { continue };
                        // Claude Code's snapshots split a message into one assistant message per
                        // block, so a snapshot's index is not the stream's: it completes the streamed
                        // block with the same text, else the next open one.
                        let item = {
                            let mut state = state.lock().unwrap();
                            let blocks = state.streamed.entry(message_id.clone()).or_default();
                            let same = |s: &Streamed| s.text.trim() == full.trim();
                            let found = blocks
                                .iter()
                                .position(|s| !s.done && same(s))
                                .or_else(|| blocks.iter().position(same))
                                .or_else(|| blocks.iter().position(|s| !s.done));
                            match found {
                                Some(at) => {
                                    blocks[at].done = true;
                                    blocks[at].item.clone()
                                }
                                None => format!("{message_id}:snapshot:{index}"),
                            }
                        };
                        let mut reply = RuntimeItem::new(item, None, ActivityStatus::Completed, "Assistant message");
                        reply.text = Some(full);
                        sink(RuntimeEvent::Item { phase: Phase::Completed, turn: turn.clone(), item: reply });
                    }
                    _ if is_tool_block(block) => {
                        let (Some(id), Some(name)) = (text(block, "id"), text(block, "name")) else { continue };
                        let input = block.get("input").cloned().filter(Value::is_object).unwrap_or(json!({}));
                        state
                            .lock()
                            .unwrap()
                            .tools
                            .insert(id.clone(), OpenTool { name: name.clone(), input: input.clone(), turn: turn.clone() });
                        sink(RuntimeEvent::Item {
                            phase: Phase::Started,
                            turn: turn.clone(),
                            item: describe_tool(&name, &input, ActivityStatus::Running, &id),
                        });
                    }
                    _ => {}
                }
            }
            match text(&message, "error").as_deref() {
                Some("rate_limit") => {
                    // The blocked reply repeats the limit (undeclared `api_error_params`, as T3 reads it).
                    let info = message.get("api_error_params").and_then(|p| p.get("rate_limit_info")).cloned().unwrap_or(Value::Null);
                    sink(RuntimeEvent::LimitReached {
                        resets_at: crate::limits::claude_resets_at(&info),
                        message: crate::limits::claude_message(&info, crate::limits::now_ms()),
                    });
                }
                Some("authentication_failed") => sink(RuntimeEvent::Error {
                    message: "Claude is not signed in. Run `claude` in a terminal and sign in, then try again.".into(),
                    will_retry: false,
                }),
                _ => {}
            }
        }
        "user" => {
            let body = message.get("message").cloned().unwrap_or(Value::Null);
            for block in list(&body, "content") {
                if block.get("type").and_then(Value::as_str) != Some("tool_result") {
                    continue;
                }
                let Some(id) = text(block, "tool_use_id") else { continue };
                let Some(open) = state.lock().unwrap().tools.remove(&id) else { continue };
                let output = match block.get("content") {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Array(items)) => items.iter().filter_map(|i| text(i, "text")).collect::<Vec<_>>().join("\n"),
                    _ => String::new(),
                };
                let failed = block.get("is_error") == Some(&Value::Bool(true));
                let mut item =
                    describe_tool(&open.name, &open.input, if failed { ActivityStatus::Failed } else { ActivityStatus::Completed }, &id);
                if !output.is_empty() && item.kind != Some(ActivityKind::Plan) {
                    item.output = clip(Some(output), 4000);
                }
                sink(RuntimeEvent::Item { phase: Phase::Completed, turn: open.turn, item });
            }
        }
        "system" if task_message(&message, sink) => {}
        // Claude retries a failed API request by itself: shown while it waits (T3's provider retry).
        "system" if subtype == Some("api_retry") => {
            let number = |key: &str| message.get(key).and_then(Value::as_i64);
            let why = text(&message, "error")
                .filter(|e| !e.trim().is_empty())
                .or_else(|| number("error_status").map(|s| format!("the API answered {s}")))
                .unwrap_or_else(|| "the API request failed".into());
            let attempt = match (number("attempt"), number("max_retries")) {
                (Some(a), Some(m)) => format!(" (attempt {} of {})", a.max(1), m.max(1)),
                _ => String::new(),
            };
            let delay = number("retry_delay_ms").filter(|d| *d >= 1000).map(|d| format!(" in {} s", (d + 500) / 1000)).unwrap_or_default();
            sink(RuntimeEvent::Error { message: format!("{why}{attempt}{delay}"), will_retry: true });
        }
        // Claude switched model after a refusal, or says something worth seeing (T3's system notices).
        "system"
            if subtype == Some("model_refusal_fallback")
                || (subtype == Some("informational") && text(&message, "level").as_deref() != Some("info")) =>
        {
            if let Some(content) = text(&message, "content").filter(|c| !c.trim().is_empty()) {
                sink(RuntimeEvent::Warning { message: content });
            }
        }
        "system" => {
            // Compaction, manual or automatic: running from the "compacting" status to its
            // boundary, which reports the context before and after.
            if subtype == Some("status") && text(&message, "status").as_deref() == Some("compacting") {
                let id = {
                    let mut state = state.lock().unwrap();
                    if state.compacting.is_some() {
                        return;
                    }
                    let id = format!("compact:{}", new_id());
                    state.compacting = Some(id.clone());
                    id
                };
                sink(RuntimeEvent::Item {
                    phase: Phase::Started,
                    turn,
                    item: RuntimeItem::new(id, Some(ActivityKind::Compaction), ActivityStatus::Running, "Compacting context"),
                });
            } else if subtype == Some("status") && text(&message, "compact_result").as_deref() == Some("failed") {
                let id = state.lock().unwrap().compacting.take().unwrap_or_else(|| format!("compact:{}", new_id()));
                let mut item = RuntimeItem::new(id, Some(ActivityKind::Compaction), ActivityStatus::Failed, "Context compaction failed");
                item.detail = text(&message, "compact_error");
                sink(RuntimeEvent::Item { phase: Phase::Completed, turn, item });
            } else if subtype == Some("compact_boundary") {
                let id = state.lock().unwrap().compacting.take().unwrap_or_else(|| format!("compact:{}", new_id()));
                let meta = message.get("compact_metadata").cloned().unwrap_or(Value::Null);
                let mut item = RuntimeItem::new(id, Some(ActivityKind::Compaction), ActivityStatus::Completed, "Context compacted");
                item.tokens_before = meta.get("pre_tokens").and_then(Value::as_i64);
                item.tokens_after = meta.get("post_tokens").and_then(Value::as_i64);
                let after = item.tokens_after;
                sink(RuntimeEvent::Item { phase: Phase::Completed, turn, item });
                // The meter starts again from what the summary left.
                if let Some(after) = after.filter(|a| *a > 0) {
                    sink(RuntimeEvent::Usage { used: after, max: None, total: None });
                }
                state.lock().unwrap().last_usage = None;
            }
        }
        "rate_limit_event" => {
            // Live limits (T3's `claudeRateLimitEventToUpdate`); a rejection
            // that overage doesn't cover stops the turn under way.
            let info = message.get("rate_limit_info").cloned().unwrap_or(Value::Null);
            sink(RuntimeEvent::Limits(crate::limits::claude_report(&info)));
            if crate::limits::claude_blocked(&info) && state.lock().unwrap().active_turn.is_some() {
                sink(RuntimeEvent::LimitReached {
                    resets_at: crate::limits::claude_resets_at(&info),
                    message: crate::limits::claude_message(&info, crate::limits::now_ms()),
                });
            }
        }
        "result" => {
            let (usage, interrupted, active) = {
                let mut state = state.lock().unwrap();
                state.streamed.clear();
                (state.last_usage.take(), state.interrupted, state.active_turn.is_some())
            };
            if !active {
                return;
            }
            // Context in use after the turn: the latest response's input, cache and output.
            let usage = usage.or_else(|| message.get("usage").and_then(Value::as_object).cloned()).unwrap_or_default();
            let number = |key: &str| usage.get(key).and_then(Value::as_i64).unwrap_or(0);
            let used = number("input_tokens")
                + number("cache_creation_input_tokens")
                + number("cache_read_input_tokens")
                + number("output_tokens");
            let max = message
                .get("modelUsage")
                .and_then(Value::as_object)
                .map(|m| m.values().filter_map(|v| v.get("contextWindow").and_then(Value::as_i64)).max().unwrap_or(0))
                .unwrap_or(0);
            if used > 0 {
                sink(RuntimeEvent::Usage { used, max: (max > 0).then_some(max), total: None });
            }
            // How long the last request's cache lives, for idle compaction (T3's `claudePromptCacheTtlMs`).
            sink(RuntimeEvent::PromptCache { ttl_ms: prompt_cache_ttl(&usage) });
            let mut errors: Vec<String> = list(&message, "errors")
                .iter()
                .filter_map(|e| e.as_str().map(str::to_owned))
                .filter(|e| !e.starts_with("[ede_diagnostic]"))
                .collect();
            if text(&message, "terminal_reason").as_deref() == Some("rapid_refill_breaker") {
                errors.insert(
                    0,
                    "Claude stopped: the context filled up again right after compacting. Start a new chat, or attach less.".into(),
                );
            }
            // The meter from Claude's own count (`get_context_usage`, answered
            // locally); the usage above shows until it answers.
            let reply = channel.request_async(json!({ "subtype": "get_context_usage", "detail": "summary" }));
            let usage_sink = sink.clone();
            let _ = std::thread::Builder::new().name("claude-context".into()).spawn(move || {
                if let Ok(Ok(usage)) = reply.recv_timeout(REQUEST_LIMIT)
                    && let Some(used) = usage.get("totalTokens").and_then(Value::as_i64).filter(|u| *u > 0)
                {
                    // `maxTokens` is the auto-compact size when one is set; `rawMaxTokens` the window.
                    let max = usage.get("rawMaxTokens").or_else(|| usage.get("maxTokens")).and_then(Value::as_i64).filter(|m| *m > 0);
                    usage_sink(RuntimeEvent::Usage { used, max, total: None });
                }
            });
            let success = subtype == Some("success") && message.get("is_error") != Some(&Value::Bool(true));
            if success {
                finish_turn(state, sink, TurnState::Completed, None);
            } else if interrupted || errors.iter().any(|e| e.to_lowercase().contains("interrupt") || e.to_lowercase().contains("abort")) {
                finish_turn(state, sink, TurnState::Interrupted, None);
            } else {
                let error = Some(errors.join(" "))
                    .filter(|e| !e.is_empty())
                    .or_else(|| text(&message, "result").filter(|r| !r.is_empty()))
                    .unwrap_or_else(|| "Claude could not finish this reply.".into());
                // An API 429: a usage limit too (T3), its reset from "(reset after …)" when given.
                if message.get("api_error_status").and_then(Value::as_i64) == Some(429) {
                    let resets_at = crate::limits::reset_after(&error, crate::limits::now_ms());
                    sink(RuntimeEvent::LimitReached { resets_at, message: "Claude’s API rate limit was reached.".into() });
                }
                finish_turn(state, sink, TurnState::Failed, Some(error));
            }
        }
        _ => {}
    }
}

/// Claude's `task_type`: its agents, workflows, shell commands, monitors.
fn task_kind(task_type: Option<&str>) -> TaskKind {
    match task_type.unwrap_or("local_agent") {
        "local_agent" | "remote_agent" | "agent" | "subagent" => TaskKind::Agent,
        "local_workflow" | "workflow" => TaskKind::Workflow,
        "local_bash" | "shell" | "bash" => TaskKind::Command,
        other if other.contains("monitor") => TaskKind::Monitor,
        _ => TaskKind::Other,
    }
}

/// `task_updated`'s and `task_notification`'s statuses.
fn task_status(status: &str) -> Option<SubagentStatus> {
    Some(match status {
        "pending" => SubagentStatus::Pending,
        "running" => SubagentStatus::Running,
        "paused" => SubagentStatus::Waiting,
        "completed" => SubagentStatus::Completed,
        "failed" => SubagentStatus::Failed,
        "killed" | "stopped" => SubagentStatus::Stopped,
        _ => return None,
    })
}

/// A task's lifecycle and the background set (`task_started`,
/// `task_progress`, `task_updated`, `task_notification`,
/// `background_tasks_changed`). `false` for other system messages.
fn task_message(message: &Value, sink: &Sink) -> bool {
    let subtype = message.get("subtype").and_then(Value::as_str).unwrap_or("");
    let task = || text(message, "task_id").unwrap_or_default();
    let usage = |key: &str| message.get("usage").and_then(|u| u.get(key)).and_then(Value::as_i64);
    match subtype {
        "task_started" => {
            let kind = task_kind(text(message, "task_type").as_deref());
            let title = text(message, "workflow_name")
                .filter(|_| kind == TaskKind::Workflow)
                .or_else(|| text(message, "description"))
                .unwrap_or_default();
            sink(RuntimeEvent::Task(TaskEvent::Started {
                task: task(),
                tool_use: text(message, "tool_use_id"),
                kind,
                title,
                agent_type: text(message, "subagent_type"),
                prompt: text(message, "prompt"),
                model: None,
                background: message.get("is_backgrounded") == Some(&Value::Bool(true)),
                depth: message.get("spawn_depth").and_then(Value::as_i64),
            }));
        }
        "task_progress" => sink(RuntimeEvent::Task(TaskEvent::Progress {
            task: task(),
            summary: text(message, "summary"),
            last_tool: text(message, "last_tool_name"),
            tool_uses: usage("tool_uses"),
            tokens: usage("total_tokens"),
        })),
        "task_updated" => {
            let patch = message.get("patch").cloned().unwrap_or(Value::Null);
            sink(RuntimeEvent::Task(TaskEvent::Updated {
                task: task(),
                status: text(&patch, "status").and_then(|s| task_status(&s)),
                background: patch.get("is_backgrounded").and_then(Value::as_bool),
                title: text(&patch, "description"),
            }));
        }
        "task_notification" => sink(RuntimeEvent::Task(TaskEvent::Finished {
            task: task(),
            status: text(message, "status").and_then(|s| task_status(&s)).unwrap_or(SubagentStatus::Completed),
            summary: text(message, "summary"),
            tool_uses: usage("tool_uses"),
            tokens: usage("total_tokens"),
        })),
        // The live set, replaced whole; ambient tasks aren't activity.
        "background_tasks_changed" => {
            let tasks = list(message, "tasks")
                .iter()
                .filter(|t| t.get("ambient") != Some(&Value::Bool(true)))
                .filter_map(|t| {
                    Some(BackgroundTask {
                        id: text(t, "task_id")?,
                        kind: task_kind(text(t, "task_type").as_deref()),
                        description: text(t, "description").unwrap_or_default(),
                    })
                })
                .collect();
            sink(RuntimeEvent::Background(tasks));
        }
        _ => return false,
    }
    true
}

/// A subagent's own message, for its chat: its replies and its tool calls.
/// Whole messages only (its stream is left out: the snapshot follows it).
fn child_message(message: &Value, parent: &str, state: &Mutex<State>, sink: &Sink) {
    let child = |event: RuntimeEvent| RuntimeEvent::Child { task: parent.to_owned(), event: Box::new(event) };
    let body = message.get("message").cloned().unwrap_or(Value::Null);
    match message.get("type").and_then(Value::as_str) {
        Some("assistant") => {
            let message_id = text(&body, "id").unwrap_or_else(new_id);
            for (index, block) in list(&body, "content").iter().enumerate() {
                match block.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        let Some(full) = text(block, "text").filter(|t| !t.trim().is_empty()) else { continue };
                        let mut reply =
                            RuntimeItem::new(format!("{message_id}:{index}"), None, ActivityStatus::Completed, "Assistant message");
                        reply.text = Some(full);
                        sink(child(RuntimeEvent::Item { phase: Phase::Completed, turn: String::new(), item: reply }));
                    }
                    _ if is_tool_block(block) => {
                        let (Some(id), Some(name)) = (text(block, "id"), text(block, "name")) else { continue };
                        let input = block.get("input").cloned().filter(Value::is_object).unwrap_or(json!({}));
                        state.lock().unwrap().child_tools.insert(
                            id.clone(),
                            (parent.to_owned(), OpenTool { name: name.clone(), input: input.clone(), turn: String::new() }),
                        );
                        sink(child(RuntimeEvent::Item {
                            phase: Phase::Started,
                            turn: String::new(),
                            item: describe_tool(&name, &input, ActivityStatus::Running, &id),
                        }));
                    }
                    _ => {}
                }
            }
        }
        Some("user") => {
            for block in list(&body, "content") {
                if block.get("type").and_then(Value::as_str) != Some("tool_result") {
                    continue;
                }
                let Some(id) = text(block, "tool_use_id") else { continue };
                let Some((_, open)) = state.lock().unwrap().child_tools.remove(&id) else { continue };
                let output = match block.get("content") {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Array(items)) => items.iter().filter_map(|i| text(i, "text")).collect::<Vec<_>>().join("\n"),
                    _ => String::new(),
                };
                let failed = block.get("is_error") == Some(&Value::Bool(true));
                let mut item =
                    describe_tool(&open.name, &open.input, if failed { ActivityStatus::Failed } else { ActivityStatus::Completed }, &id);
                if !output.is_empty() && item.kind != Some(ActivityKind::Plan) {
                    item.output = clip(Some(output), 4000);
                }
                sink(child(RuntimeEvent::Item { phase: Phase::Completed, turn: String::new(), item }));
            }
        }
        _ => {}
    }
}

/// The CLI asking us: approvals and questions wait on the user; our MCP
/// server answers at once; anything else is refused.
fn control_request(message: &Value, state: &Mutex<State>, sink: &Sink, channel: &Channel) {
    let Some(control) = text(message, "request_id") else { return };
    let request = message.get("request").cloned().unwrap_or(Value::Null);
    let turn = state.lock().unwrap().active_turn.clone().unwrap_or_default();
    let wait = |pending: PendingRequest, answer: Answer| {
        state.lock().unwrap().waiting.insert(pending.request_id.clone(), Waiting { control: control.clone(), answer });
        sink(RuntimeEvent::RequestOpened(pending));
    };
    match request.get("subtype").and_then(Value::as_str).unwrap_or("") {
        "mcp_message" => {
            let tools = state.lock().unwrap().app_tools.clone();
            let message = request.get("message").cloned().unwrap_or(Value::Null);
            // An app tool answers later, from the app; the reader goes on.
            if let Some((id, name, args)) = mcp_call(&message, &tools) {
                let (channel, control) = (channel.clone(), control.clone());
                let reply = crate::tools::ToolReply::new(move |result| {
                    channel.answer(&control, Ok(json!({ "mcp_response": { "jsonrpc": "2.0", "id": id, "result": result.mcp() } })));
                });
                return tools.call(&name, args, reply);
            }
            let reply = mcp_reply(&message, &tools).unwrap_or_else(|| json!({ "jsonrpc": "2.0", "result": {}, "id": 0 }));
            channel.answer(&control, Ok(json!({ "mcp_response": reply })));
        }
        "can_use_tool" => {
            let name = text(&request, "tool_name").unwrap_or_default();
            let input = request.get("input").cloned().filter(Value::is_object).unwrap_or(json!({}));
            if name == "ExitPlanMode" {
                return channel.answer(&control, Ok(json!({ "behavior": "deny", "message": "This chat cannot show that prompt. Ask the user in your reply instead, then stop and wait for their answer." })));
            }
            // Questions come to the user as a card, whatever the permissions.
            if name == "AskUserQuestion" {
                let questions: Vec<ChatQuestion> = list(&input, "questions")
                    .iter()
                    .enumerate()
                    .filter_map(|(index, q)| {
                        Some(ChatQuestion {
                            id: index.to_string(),
                            header: text(q, "header").unwrap_or_default(),
                            question: text(q, "question")?,
                            options: list(q, "options")
                                .iter()
                                .filter_map(|o| Some(QuestionOption { label: text(o, "label")?, description: text(o, "description") }))
                                .collect(),
                            multi_select: q.get("multiSelect") == Some(&Value::Bool(true)),
                            other: true,
                            secret: None,
                        })
                    })
                    .collect();
                if questions.is_empty() {
                    return channel.answer(&control, Ok(json!({ "behavior": "deny", "message": "The question had nothing to ask." })));
                }
                let mut pending = PendingRequest::new(new_id(), turn, ApprovalKind::Question);
                pending.questions = Some(questions.clone());
                return wait(pending, Answer::Question { input, questions });
            }
            // The app's own tools never ask, as for Codex's dynamic tools:
            // their changes go through the applets (Tasks keeps an undo).
            let ours = name.strip_prefix(&format!("mcp__{MCP_SERVER}__")).is_some_and(|tool| state.lock().unwrap().app_tools.offers(tool));
            // Read on every call: a permission change applies to the running session.
            if ours || state.lock().unwrap().mode == RuntimeMode::FullAccess {
                return channel.answer(&control, Ok(json!({ "behavior": "allow", "updatedInput": input })));
            }
            let suggestions = list(&request, "permission_suggestions").to_vec();
            let mut pending = match name.as_str() {
                "Bash" => {
                    let mut pending = PendingRequest::new(new_id(), turn, ApprovalKind::Command);
                    pending.command = text(&input, "command");
                    pending.reason = text(&input, "description");
                    pending
                }
                "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => {
                    let mut pending = PendingRequest::new(new_id(), turn, ApprovalKind::FileChange);
                    let files = describe_tool(&name, &input, ActivityStatus::Running, "").files.unwrap_or_default();
                    pending.files = Some(files).filter(|f| !f.is_empty()).or_else(|| {
                        text(&input, "file_path")
                            .map(|path| vec![FileChange { path, kind: FileChangeKind::Update, moved_to: None, diff: None }])
                    });
                    pending
                }
                _ => {
                    let mut pending = PendingRequest::new(new_id(), turn, ApprovalKind::Tool);
                    pending.app =
                        Some(text(&request, "title").unwrap_or_else(|| describe_tool(&name, &input, ActivityStatus::Running, "").title));
                    pending.permissions = clip(serde_json::to_string_pretty(&input).ok(), 1500);
                    pending
                }
            };
            if pending.reason.is_none() {
                pending.reason = text(&request, "decision_reason").or_else(|| text(&request, "description"));
            }
            pending.item = text(&request, "tool_use_id");
            // A request that must not offer a lasting rule gets only Deny and Allow once.
            if request.get("suppress_always_allow_rule") == Some(&Value::Bool(true)) {
                pending.choices = Some(vec![ApprovalDecision::Decline, ApprovalDecision::Accept]);
            }
            wait(pending, Answer::Permission { name, input, suggestions });
        }
        "elicitation" => {
            let params = elicitation_params(&request);
            match crate::codex::describe_elicitation(&params) {
                None => channel.answer(&control, Ok(json!({ "action": "decline" }))),
                Some((app, message, choices)) => {
                    let mut pending = PendingRequest::new(new_id(), turn, ApprovalKind::App);
                    pending.app = Some(app);
                    pending.message = Some(message);
                    pending.choices = Some(choices);
                    wait(pending, Answer::Elicitation(params));
                }
            }
        }
        other => channel.answer(&control, Err(format!("Notolibra doesn’t handle {other}."))),
    }
}

/// Status for the chat: installed, signed in, version and models, from a
/// short-lived process that only initializes (T3 ClaudeProvider's probe):
/// no message is sent and no session is saved.
/// A short-lived process that only initializes, then asks `requests`
/// (read-only control requests: no message is sent and no session saved).
fn probe_process(launch: &Launch, cwd: &Path, requests: &[Value]) -> Result<(Value, Vec<Result<Value, String>>), (ProviderState, String)> {
    let args = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--no-session-persistence",
        "--strict-mcp-config",
        "--settings",
        r#"{"disableAllHooks":true}"#,
    ];
    let spawned = process::spawn(
        launch,
        &args,
        cwd,
        &[("CLAUDE_CODE_AUTO_CONNECT_IDE", "0"), ("ENABLE_CLAUDEAI_MCP_SERVERS", "false")],
        process::claude_stderr,
    )
    .map_err(|m| (ProviderState::Missing, m))?;
    let process = spawned.process.clone();
    let reason_process = spawned.process.clone();
    let channel = Channel::start(spawned.stdin, spawned.stdout, |_| {}, |_| {}, move || exit_reason(&reason_process));
    let result = channel.request(json!({ "subtype": "initialize" }), START_LIMIT);
    let answers = if result.is_ok() { requests.iter().map(|r| channel.request(r.clone(), REQUEST_LIMIT)).collect() } else { Vec::new() };
    channel.close();
    process.stop(Duration::from_millis(500));
    result.map(|initialized| (initialized, answers)).map_err(|m| (ProviderState::Error, m))
}

pub fn probe(launch: &Launch, cwd: &Path) -> ProviderStatus {
    match probe_process(launch, cwd, &[]) {
        Ok((initialized, _)) => {
            let mut status = status_of(&initialized);
            status.skills = crate::claude_skills::discover(cwd);
            status
        }
        Err((state, message)) => ProviderStatus::failed(state, Some(message)),
    }
}

/// /usage: the plan's windows from `get_usage` (`claudeUsage`).
pub fn limits(launch: &Launch, cwd: &Path, now: Millis) -> Result<UsageLimits, String> {
    let (_, answers) = probe_process(launch, cwd, &[json!({ "subtype": "get_usage" })]).map_err(|(_, m)| m)?;
    let usage = answers.into_iter().next().unwrap_or_else(|| Err("Claude Code did not answer.".into()))?;
    limits_of(&usage, now)
        .ok_or_else(|| "Claude Code reports no plan limits for this account (API keys and cloud providers have none).".into())
}

pub fn limits_of(usage: &Value, now: Millis) -> Option<UsageLimits> {
    let rates = usage.get("rate_limits").filter(|r| r.is_object())?;
    let windows: Vec<UsageWindow> = [("five_hour", 300), ("seven_day", 7 * 24 * 60)]
        .iter()
        .filter_map(|(key, minutes)| {
            let window = rates.get(key)?;
            Some(UsageWindow {
                used_percent: window.get("utilization")?.as_f64()?,
                minutes: Some(*minutes),
                resets_at: text(window, "resets_at").and_then(|at| chrono_millis(&at)),
            })
        })
        .collect();
    Some(UsageLimits {
        plan: text(usage, "subscription_type").map(|p| p.trim_start_matches("claude ").trim_start_matches("Claude ").to_owned()),
        reached: windows.iter().any(|w| w.used_percent >= 100.),
        windows,
        reset_credits: None,
        checked_at: now,
    })
}

/// An RFC 3339 time as Unix milliseconds (`2026-10-19T20:00:00Z`, with an
/// optional fraction and offset).
fn chrono_millis(at: &str) -> Option<Millis> {
    let (date, time) = at.split_once('T')?;
    let mut d = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let (clock, offset) = match time.find(['Z', '+', '-']) {
        Some(i) => (&time[..i], &time[i..]),
        None => (time, "Z"),
    };
    let mut c = clock.split(':');
    let (h, min) = (c.next()?.parse::<i64>().ok()?, c.next()?.parse::<i64>().ok()?);
    let sec: f64 = c.next().unwrap_or("0").parse().ok()?;
    let offset_minutes = if offset == "Z" || offset.is_empty() {
        0
    } else {
        let sign = if offset.starts_with('-') { -1 } else { 1 };
        let mut o = offset[1..].split(':');
        sign * (o.next()?.parse::<i64>().ok()? * 60 + o.next().unwrap_or("0").parse::<i64>().ok()?)
    };
    // Days from the civil date (Howard Hinnant's algorithm).
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(((days * 86_400 + h * 3600 + min * 60 - offset_minutes * 60) as f64 * 1000. + sec * 1000.) as Millis)
}

/// Claude Code's own `/` commands from an `initialize` answer
/// (`commands: [{ name, description, argumentHint }]`), for the `/` menu.
pub fn commands_of(initialized: &Value) -> Vec<ChatSkill> {
    list(initialized, "commands")
        .iter()
        .filter_map(|c| {
            let name = text(c, "name").filter(|n| !n.trim().is_empty())?;
            Some(ChatSkill { name, description: text(c, "description").filter(|d| !d.is_empty()), ..Default::default() })
        })
        .collect()
}

/// A provider status from an `initialize` answer.
pub fn status_of(initialized: &Value) -> ProviderStatus {
    let version = text(initialized, "claude_code_version");
    let account = initialized.get("account").cloned().unwrap_or(Value::Null);
    let first_party = text(&account, "apiProvider").is_none_or(|p| p == "firstParty");
    let email = text(&account, "email");
    let key = text(&account, "apiKeySource").filter(|k| k != "none");
    let token = text(&account, "tokenSource").filter(|t| t != "none");
    let signed_out = first_party && email.is_none() && key.is_none() && token.is_none();
    let name = email
        .or_else(|| key.map(|_| "API key".to_owned()))
        .or_else(|| (!first_party).then(|| text(&account, "apiProvider")).flatten())
        .or(token);
    ProviderStatus {
        skills: Vec::new(),
        commands: commands_of(initialized),
        state: if signed_out { ProviderState::Unauthenticated } else { ProviderState::Ready },
        message: if signed_out {
            Some("Claude Code is not signed in. Run `claude` in a terminal and sign in, then check again.".into())
        } else {
            version.as_deref().and_then(version_notice)
        },
        version,
        account: name,
        models: chat_model::models::claude_models(list(initialized, "models")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_todo_list_is_a_tasks_row() {
        let input = json!({ "todos": [
            { "content": "Read the notes", "activeForm": "Reading the notes", "status": "completed" },
            { "content": "Write the summary", "activeForm": "Writing the summary", "status": "in_progress" },
            { "content": "Link it", "activeForm": "Linking it", "status": "pending" }] });
        let row = describe_tool("TodoWrite", &input, ActivityStatus::Completed, "tu1");
        assert_eq!((row.kind, row.title.as_str()), (Some(ActivityKind::Plan), "Tasks 1/3 · Writing the summary"));
        assert_eq!(row.detail.as_deref(), Some("- [x] Read the notes\n- [ ] Writing the summary *(in progress)*\n- [ ] Link it"));
    }

    fn spec(settings: ChatSettings) -> SessionSpec {
        SessionSpec {
            provider: ProviderId::Claude,
            cwd: "/vault".into(),
            settings,
            resume: None,
            fork: None,
            resume_at: None,
            instructions: "Be brief.".into(),
            auto_compact: Some(200_000),
            read_dirs: Vec::new(),
            history: None,
        }
    }

    #[test]
    fn launches_with_d3s_flags() {
        let settings = ChatSettings {
            provider: Some(ProviderId::Claude),
            mode: RuntimeMode::AutoAcceptEdits,
            model: Some("claude-opus-5-5".into()),
            effort: Some("high".into()),
            fast: Some(true),
            thinking: Some(false),
            ..Default::default()
        };
        let args = launch_args(&spec(settings), &Start::Resume { session: "s1".into(), at: Some("e9".into()) }, &[]);
        let joined = args.join(" ");
        for expected in [
            "-p --input-format stream-json --output-format stream-json --verbose --include-partial-messages --permission-prompt-tool stdio",
            "--setting-sources user,project,local --append-system-prompt Be brief. --permission-mode acceptEdits --allow-dangerously-skip-permissions",
            "--model claude-opus-5-5[1m] --effort high --settings",
            "--resume s1 --resume-session-at e9",
        ] {
            assert!(joined.contains(expected), "{expected}\nin {joined}");
        }
        let value = |flag: &str| serde_json::from_str::<Value>(&args[args.iter().position(|a| a == flag).unwrap() + 1]).unwrap();
        assert_eq!(value("--settings"), json!({ "fastMode": true, "alwaysThinkingEnabled": false, "autoCompactWindow": 200_000 }));
        assert_eq!(value("--mcp-config"), json!({ "mcpServers": { "second-brain": { "type": "sdk", "name": "second-brain" } } }));
        let fork = launch_args(
            &spec(ChatSettings::default()),
            &Start::Fork { from: "s1".into(), at: Some("e3".into()), session: "s2".into() },
            &["--resume-session-at".into()],
        )
        .join(" ");
        assert!(fork.ends_with("--resume s1 --fork-session --session-id s2"), "{fork}");
        assert!(!fork.contains("--model"), "the CLI's default model");
    }

    #[test]
    fn auto_and_the_attachments_folder_reach_the_command_line() {
        let settings = ChatSettings { provider: Some(ProviderId::Claude), mode: RuntimeMode::Auto, ..Default::default() };
        let spec = SessionSpec { read_dirs: vec!["/store/files".into()], ..spec(settings) };
        let joined = launch_args(&spec, &Start::New { session: "s1".into() }, &[]).join(" ");
        assert!(joined.contains("--add-dir /store/files --permission-mode auto --allow-dangerously-skip-permissions"), "{joined}");
    }

    #[test]
    fn pdfs_become_document_blocks() {
        let dir = std::env::temp_dir().join(format!("claude-doc-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let pdf = dir.join("a.pdf");
        std::fs::write(&pdf, b"%PDF-1.4 tiny").unwrap();
        let file = TurnFile {
            name: "a.pdf".into(),
            mime: "application/pdf".into(),
            path: pdf.to_string_lossy().into(),
            document: true,
            ..Default::default()
        };
        let block = document_block(&file).unwrap();
        assert_eq!(
            (block["type"].as_str(), block["source"]["media_type"].as_str(), block["source"]["data"].as_str()),
            (Some("document"), Some("application/pdf"), Some(base64(b"%PDF-1.4 tiny").as_str()))
        );
        std::fs::write(&pdf, b"not a pdf").unwrap();
        assert!(document_block(&file).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_plan_limits() {
        let limits = limits_of(&json!({ "subscription_type": "max", "rate_limits": { "five_hour": { "utilization": 12, "resets_at": "2026-10-19T21:00:00Z" }, "seven_day": { "utilization": 100 } } }), 0).unwrap();
        assert_eq!((limits.plan.as_deref(), limits.windows.len(), limits.reached), (Some("max"), 2, true));
        assert_eq!(limits.windows[0].resets_at, Some(1_792_443_600_000));
        assert!(limits_of(&json!({ "rate_limits": null }), 0).is_none());
    }

    #[test]
    fn classifies_launch_failures() {
        assert!(matches!(classify(&["No conversation found with session ID: x".into()], String::new()), Failed::Missing));
        assert!(
            matches!(classify(&["error: unknown option '--resume-session-at'".into()], String::new()), Failed::Rejected(flag) if flag == "--resume-session-at")
        );
        assert!(matches!(classify(&[], "gone".into()), Failed::Other(m) if m == "gone"));
    }

    #[test]
    fn versions_outside_the_tested_range_get_a_notice() {
        assert_eq!(version_notice("2.1.318"), None);
        assert_eq!(version_notice("2.1.330 (Claude Code)"), None);
        assert!(version_notice("2.1.302").unwrap().contains("older"));
        assert!(version_notice("2.1.250").unwrap().contains("older"));
        assert!(version_notice("2.2.0").unwrap().contains("newer"));
    }

    #[test]
    fn our_mcp_server_answers_the_handshake_and_lists_no_tools_yet() {
        let init = mcp_reply(&json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {} }), &Tools::none()).unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], MCP_SERVER);
        assert_eq!(init["result"]["protocolVersion"], MCP_PROTOCOL);
        assert_eq!(
            mcp_reply(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }), &Tools::none()).unwrap()["result"]["tools"],
            json!([])
        );
        assert!(mcp_reply(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }), &Tools::none()).is_none());
        assert_eq!(
            mcp_reply(&json!({ "jsonrpc": "2.0", "id": 2, "method": "resources/list" }), &Tools::none()).unwrap()["error"]["code"],
            -32601
        );
    }

    #[test]
    fn describes_tools_as_electron_does() {
        let edit =
            describe_tool("Edit", &json!({ "file_path": "/v/a.md", "old_string": "x", "new_string": "y" }), ActivityStatus::Completed, "t");
        assert_eq!((edit.kind, edit.title.as_str()), (Some(ActivityKind::FileChange), "Edited a.md"));
        assert_eq!(edit.files.unwrap()[0].diff.as_deref(), Some("-x\n+y"));
        assert_eq!(
            describe_tool("WebFetch", &json!({ "url": "https://example.com/a?b" }), ActivityStatus::Running, "w").title,
            "Reading example.com"
        );
        assert_eq!(describe_tool("mcp__zen__open", &json!({}), ActivityStatus::Running, "m").title, "zen · open");
        assert_eq!(describe_tool("Bash", &json!({ "command": "ls" }), ActivityStatus::Completed, "b").detail.as_deref(), Some("ls"));
    }

    #[test]
    fn reads_status_from_initialize() {
        let signed_in = status_of(
            &json!({ "claude_code_version": "2.1.318", "account": { "email": "a@b.c", "tokenSource": "claude.ai" }, "models": [{ "value": "opus", "resolvedModel": "claude-opus-5-5", "displayName": "Opus", "description": "" }] }),
        );
        assert_eq!(
            (signed_in.state, signed_in.account.as_deref(), signed_in.message.as_deref()),
            (ProviderState::Ready, Some("a@b.c"), None)
        );
        assert_eq!(signed_in.models[0].id, "claude-opus-5-5");
        let signed_out = status_of(
            &json!({ "claude_code_version": "2.1.318", "account": { "tokenSource": "none", "apiProvider": "firstParty" }, "models": [] }),
        );
        assert_eq!(signed_out.state, ProviderState::Unauthenticated);
        // Its own `/` commands, for the menu (T3's provider commands).
        let commands = status_of(&json!({ "commands": [{ "name": "review", "description": "Review a pull request", "argumentHint": "" }, { "name": "", "description": "nameless" }, { "name": "init" }] })).commands;
        assert_eq!(
            commands.iter().map(|c| (c.name.as_str(), c.description.as_deref())).collect::<Vec<_>>(),
            [("review", Some("Review a pull request")), ("init", None)]
        );
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }
}

/// The lifetime of the cache a response wrote (`usage.cache_creation`): 1 h
/// when it wrote any hour-long entry, else 5 min; `None` when it wrote none
/// (served from cache, so no lifetime is reported). T3's `claudePromptCacheTtlMs`.
pub fn prompt_cache_ttl(usage: &serde_json::Map<String, Value>) -> Option<i64> {
    let creation = usage.get("cache_creation")?;
    let tokens = |key: &str| creation.get(key).and_then(Value::as_i64).unwrap_or(0);
    if tokens("ephemeral_1h_input_tokens") > 0 {
        Some(60 * 60_000)
    } else if tokens("ephemeral_5m_input_tokens") > 0 {
        Some(5 * 60_000)
    } else {
        None
    }
}
