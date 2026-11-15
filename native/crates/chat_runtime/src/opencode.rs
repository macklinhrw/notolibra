//! The OpenCode driver: chats run in OpenCode 2 (`opencode serve`) with
//! whatever providers it is signed in to, OpenRouter and OpenCode Zen among
//! them. Behaviour follows T3 Code's OpenCode 2 adapter (upstream
//! d897d3f3f, `packages/provider-opencode/src/server/v2`, MIT; behaviour
//! only, reimplemented in Rust). OpenCode 1 speaks another API and isn't
//! supported: `opencode upgrade` moves it to 2.
//!
//! - **One server for every chat.** A server holds about 200 MB at start
//!   and grows with use, so chats share one, as T3's do: started when first
//!   needed on a free port with a random password (`OPENCODE_PASSWORD`,
//!   HTTP Basic as `opencode`), with its self-update off, and stopped after
//!   [`IDLE_STOP`] with no chat attached. One `/api/event` stream carries
//!   every session's events; each goes to its chat by session id (a
//!   subagent's child session to its parent's chat).
//! - **A chat is an OpenCode session** in the vault (`location`), resumed
//!   by its id. Our permission modes become the session's rules
//!   ([`permission_rules`], after T3's `sessionRules`). Our instructions
//!   are one of the session's instruction entries; the model and its
//!   variant (our effort) are switched on the session before a turn.
//! - **A turn** is one prompt, whose message id we choose (OpenCode's
//!   sortable form), so the turn's id names that message for rewind
//!   (`revert/stage` + `revert/commit`) and fork (`fork` `before` the next
//!   one). It is one execution: `session.execution.started` to
//!   `succeeded`, `failed` or `interrupted`.
//! - **Tool calls** are named as Claude's, so the work log reads the same
//!   for every provider ([`describe_tool`]).

use crate::codex::Sink;
use crate::process::{self, Launch, Process};
use crate::tools::Tools;
use chat_model::*;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The version this driver was checked against (the recorded turns in
/// `tests/fixtures/opencode`, November 5, 2026).
pub const TESTED: &str = "2.2.5";
/// The server stops after this long with no chat attached.
pub const IDLE_STOP: Duration = Duration::from_secs(5 * 60);
const START_LIMIT: Duration = Duration::from_secs(30);
const REQUEST_LIMIT: Duration = Duration::from_secs(60);
/// Our instruction entry on each session.
const INSTRUCTIONS_KEY: &str = "notolibra";
/// T3's note for a declined request: without a message OpenCode stops the
/// whole execution (that is Cancel), and with a bare one the model retries.
const DECLINED: &str = "The user declined this request. Do not retry it; continue without it or ask the user how to proceed.";

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

fn clip(value: Option<String>, limit: usize) -> Option<String> {
    value.map(|v| if v.len() > limit { format!("{}…", &v[..v.floor_char_boundary(limit)]) } else { v })
}

/// A message id in OpenCode's own form (`msg_` and 12 hex digits of the
/// time in ms × 4096 plus a counter, then random letters): OpenCode orders
/// a session's messages by id, so ours must sort after its own.
pub fn new_message_id() -> String {
    static LAST: Mutex<(u64, u64)> = Mutex::new((0, 0));
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let (at, counter) = {
        let mut last = LAST.lock().unwrap();
        // Never behind an id already made, even if the clock steps back.
        let at = now.max(last.0);
        last.1 = if at == last.0 { last.1 + 1 } else { 1 };
        last.0 = at;
        (at, last.1)
    };
    let time = at.wrapping_mul(0x1000).wrapping_add(counter) & 0xffff_ffff_ffff;
    const ALPHABET: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let random: String = uuid::Uuid::new_v4().as_bytes().iter().take(14).map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char).collect();
    format!("msg_{time:012x}{random}")
}

/// Percent-encodes a query value.
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~/".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// A minimal base64 (standard alphabet, padded).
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

fn major(version: &str) -> Option<u32> {
    version.trim_start_matches('v').split('.').next()?.parse().ok()
}

// ---- the shared server ----

/// What a chat is told by the event stream: its session's events (and its
/// subagents', marked `child`), and the server's end.
#[derive(Clone)]
struct Route {
    event: Arc<dyn Fn(&Value, bool) + Send + Sync>,
    ended: Arc<dyn Fn(&str) + Send + Sync>,
}

/// The `opencode serve` every chat shares.
pub struct Server {
    base: String,
    auth: String,
    pub version: String,
    process: Arc<Process>,
    agent: ureq::Agent,
    routes: Mutex<HashMap<String, Route>>,
    /// Child sessions (a subagent's) to their parent.
    parents: Mutex<HashMap<String, String>>,
    /// When the last chat let go (`None`: one is attached).
    idle_since: Mutex<Option<Instant>>,
    closed: AtomicBool,
    /// Kept open: the server's stdin.
    _stdin: Mutex<Option<std::process::ChildStdin>>,
}

static SERVER: Mutex<Option<Arc<Server>>> = Mutex::new(None);

/// The shared server, started if none is running.
pub fn server(launch: &Launch) -> Result<Arc<Server>, String> {
    let mut slot = SERVER.lock().unwrap();
    if let Some(server) = slot.as_ref()
        && server.alive()
    {
        let mut idle = server.idle_since.lock().unwrap();
        if idle.is_some() {
            // Asked for again: the idle clock starts over.
            *idle = Some(Instant::now());
        }
        return Ok(server.clone());
    }
    if let Some(old) = slot.take() {
        old.stop("OpenCode’s server stopped.");
    }
    let server = Server::start(launch)?;
    *slot = Some(server.clone());
    Ok(server)
}

/// OpenCode's stderr: its error lines.
pub fn opencode_stderr(raw: &str) -> Option<String> {
    let line = raw.trim();
    (!line.is_empty() && line.to_ascii_lowercase().contains("error")).then(|| line.chars().take(500).collect())
}

/// Waits for a new server to answer (`/api/info`, JSON with its version
/// and pid: OpenCode 1 answers that path with its web page).
fn wait_ready(base: &str, auth: &str, process: &Process) -> Result<String, String> {
    let started = Instant::now();
    let probe: ureq::Agent =
        ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(2))).http_status_as_error(false).build().into();
    loop {
        if let Some(code) = process.exit_code() {
            let errors = process.recent_errors.lock().unwrap().join("\n");
            return Err(if errors.is_empty() {
                format!(
                    "OpenCode’s server stopped as it started (exit {}).",
                    code.map(|c| c.to_string()).unwrap_or_else(|| "by a signal".into())
                )
            } else {
                format!("OpenCode’s server couldn’t start: {errors}")
            });
        }
        if let Ok(mut response) = probe.get(format!("{base}/api/info")).header("Authorization", auth).call() {
            let status = response.status().as_u16();
            let body = response.body_mut().read_to_string().unwrap_or_default();
            if status == 401 {
                return Err("OpenCode’s server refused the password it was started with.".into());
            }
            if status == 200 {
                return match serde_json::from_str::<Value>(&body).ok().and_then(|info| text(&info, "version")) {
                    Some(version) => Ok(version),
                    None => Err(format!(
                        "This OpenCode is too old for this app: it needs OpenCode 2 ({TESTED} was tested). Update it with `opencode upgrade`, then check again."
                    )),
                };
            }
        }
        if started.elapsed() > START_LIMIT {
            return Err("OpenCode’s server didn’t answer in time.".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

impl Server {
    fn start(launch: &Launch) -> Result<Arc<Server>, String> {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map_err(|e| format!("Could not find a free port for OpenCode: {e}"))?
            .port();
        let password = uuid::Uuid::new_v4().simple().to_string();
        let (host, port_flag) = ("--hostname=127.0.0.1".to_owned(), format!("--port={port}"));
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
        // OPENCODE_PASSWORD wins over an inherited OpenCode 1 password; its
        // self-update stays off (the app's server shouldn't change the user's install).
        let env = [("OPENCODE_PASSWORD", password.as_str()), ("OPENCODE_SERVER_PASSWORD", ""), ("OPENCODE_DISABLE_AUTOUPDATE", "1")];
        let spawned = process::spawn(launch, &["serve", host.as_str(), port_flag.as_str()], &home, &env, opencode_stderr)?;
        // Its output is read to the end, so it never blocks on a full pipe.
        let stdout = spawned.stdout;
        let _ = std::thread::Builder::new().name("opencode-stdout".into()).spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = Vec::new();
            while reader.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                line.clear();
            }
        });
        let auth = format!("Basic {}", base64(format!("opencode:{password}").as_bytes()));
        let base = format!("http://127.0.0.1:{port}");
        let process = spawned.process;
        let failed = |error: String| {
            process.stop(Duration::from_millis(200));
            Err(error)
        };
        let version = match wait_ready(&base, &auth, &process) {
            Ok(version) => version,
            Err(error) => return failed(error),
        };
        if major(&version).is_none_or(|m| m < 2) {
            return failed(format!(
                "OpenCode {version} is too old for this app: it needs OpenCode 2 ({TESTED} was tested). Update it with `opencode upgrade`, then check again."
            ));
        }
        let agent: ureq::Agent =
            ureq::Agent::config_builder().timeout_global(Some(REQUEST_LIMIT)).http_status_as_error(false).build().into();
        let server = Arc::new(Server {
            base,
            auth,
            version,
            process,
            agent,
            routes: Mutex::new(HashMap::new()),
            parents: Mutex::new(HashMap::new()),
            idle_since: Mutex::new(Some(Instant::now())),
            closed: AtomicBool::new(false),
            _stdin: Mutex::new(Some(spawned.stdin)),
        });
        if let Err(error) = server.listen() {
            server.process.stop(Duration::from_millis(200));
            return Err(error);
        }
        let reaper = Arc::downgrade(&server);
        let _ = std::thread::Builder::new().name("opencode-idle".into()).spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(15));
                let Some(server) = reaper.upgrade() else { return };
                if !server.alive() {
                    return;
                }
                let mut slot = SERVER.lock().unwrap();
                let idle = server.routes.lock().unwrap().is_empty()
                    && server.idle_since.lock().unwrap().is_some_and(|since| since.elapsed() >= IDLE_STOP);
                if idle {
                    if slot.as_ref().is_some_and(|s| Arc::ptr_eq(s, &server)) {
                        *slot = None;
                    }
                    drop(slot);
                    log::info!("chat: OpenCode’s server stopped after {} idle minutes", IDLE_STOP.as_secs() / 60);
                    server.stop("OpenCode’s server stopped.");
                    return;
                }
            }
        });
        Ok(server)
    }

    /// Opens the event stream and routes it on its own thread until it ends.
    fn listen(self: &Arc<Self>) -> Result<(), String> {
        let stream: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
        let response = stream
            .get(format!("{}/api/event", self.base))
            .header("Authorization", &self.auth)
            .header("Accept", "text/event-stream")
            .call()
            .map_err(|e| format!("Could not read OpenCode’s events: {e}"))?;
        if response.status() != 200 {
            return Err(format!("OpenCode’s events answered {}.", response.status()));
        }
        let reader = response.into_body().into_reader();
        let server = Arc::downgrade(self);
        let _ = std::thread::Builder::new().name("opencode-events".into()).spawn(move || {
            let mut reader = BufReader::with_capacity(64 * 1024, reader);
            let mut line = Vec::new();
            let mut data = String::new();
            loop {
                line.clear();
                match reader.read_until(b'\n', &mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let text = String::from_utf8_lossy(&line);
                let text = text.trim_end_matches(['\n', '\r']);
                if let Some(rest) = text.strip_prefix("data:") {
                    data.push_str(rest.strip_prefix(' ').unwrap_or(rest));
                    continue;
                }
                if !text.is_empty() || data.is_empty() {
                    continue;
                }
                let Some(server) = server.upgrade() else { return };
                if let Ok(event) = serde_json::from_str::<Value>(&data) {
                    server.route(&event);
                }
                data.clear();
            }
            if let Some(server) = server.upgrade() {
                server.stop("OpenCode’s server stopped.");
            }
        });
        Ok(())
    }

    fn route(&self, event: &Value) {
        let data = event.get("data").unwrap_or(&Value::Null);
        let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
        if kind == "session.created"
            && let (Some(id), Some(parent)) = (text(data, "sessionID").or_else(|| text(data, "id")), text(data, "parentID"))
        {
            self.parents.lock().unwrap().insert(id, parent);
        }
        let Some(mut session) = text(data, "sessionID")
            .or_else(|| data.get("form").and_then(|f| text(f, "sessionID")))
            .or_else(|| data.get("info").and_then(|i| text(i, "sessionID")))
        else {
            return;
        };
        let mut child = false;
        let route = {
            let parents = self.parents.lock().unwrap();
            let routes = self.routes.lock().unwrap();
            let mut hops = 0;
            loop {
                if let Some(route) = routes.get(&session) {
                    break Some(route.clone());
                }
                match parents.get(&session) {
                    Some(parent) if hops < 16 => {
                        session = parent.clone();
                        child = true;
                        hops += 1;
                    }
                    _ => break None,
                }
            }
        };
        if let Some(route) = route {
            (route.event)(event, child);
        }
    }

    fn attach(&self, session: &str, route: Route) {
        self.routes.lock().unwrap().insert(session.to_owned(), route);
        *self.idle_since.lock().unwrap() = None;
    }

    fn detach(&self, session: &str) {
        let mut routes = self.routes.lock().unwrap();
        routes.remove(session);
        if routes.is_empty() {
            *self.idle_since.lock().unwrap() = Some(Instant::now());
        }
    }

    pub fn alive(&self) -> bool {
        !self.closed.load(Ordering::SeqCst) && self.process.exit_code().is_none()
    }

    fn stop(&self, reason: &str) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        let routes: Vec<Route> = self.routes.lock().unwrap().drain().map(|(_, r)| r).collect();
        for route in routes {
            (route.ended)(reason);
        }
        self.process.stop(Duration::from_millis(500));
    }

    /// One call to OpenCode's API (`path` under `/api`, with `location`'s
    /// directory when given): its JSON answer's `data` (or the whole answer
    /// without one; `Null` when empty), or why it failed in words.
    pub fn call(&self, method: &str, path: &str, location: Option<&str>, body: Option<&Value>) -> Result<Value, String> {
        self.call_with(&self.agent, method, path, location, body)
    }

    fn call_with(
        &self,
        agent: &ureq::Agent,
        method: &str,
        path: &str,
        location: Option<&str>,
        body: Option<&Value>,
    ) -> Result<Value, String> {
        if self.closed.load(Ordering::SeqCst) {
            return Err("OpenCode’s server stopped.".into());
        }
        let mut url = format!("{}/api{path}", self.base);
        if let Some(dir) = location {
            url.push_str(&format!("{}location%5Bdirectory%5D={}", if path.contains('?') { '&' } else { '?' }, encode(dir)));
        }
        let sent = match (method, body) {
            ("GET", _) => agent.get(&url).header("Authorization", &self.auth).call(),
            ("DELETE", _) => agent.delete(&url).header("Authorization", &self.auth).call(),
            (_, body) => {
                let body = body.map(Value::to_string).unwrap_or_else(|| "{}".into());
                let request = match method {
                    "PATCH" => agent.patch(&url),
                    "PUT" => agent.put(&url),
                    _ => agent.post(&url),
                };
                request.header("Authorization", &self.auth).header("Content-Type", "application/json").send(body)
            }
        };
        let mut response = sent.map_err(|e| format!("OpenCode didn’t answer: {e}"))?;
        let status = response.status().as_u16();
        let body = response.body_mut().with_config().limit(256 * 1024 * 1024).read_to_string().unwrap_or_default();
        if status >= 400 {
            return Err(api_error(status, &body));
        }
        let parsed: Value = if body.trim().is_empty() { Value::Null } else { serde_json::from_str(&body).unwrap_or(Value::String(body)) };
        Ok(match parsed {
            Value::Object(mut map) if map.contains_key("data") => map.remove("data").unwrap_or(Value::Null),
            other => other,
        })
    }
}

/// An error answer in words: its message where it has one.
fn api_error(status: u16, body: &str) -> String {
    let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let message = text(&parsed, "message")
        .or_else(|| parsed.get("error").and_then(|e| text(e, "message").or_else(|| e.as_str().map(str::to_owned))))
        .unwrap_or_else(|| body.chars().take(300).collect());
    format!("OpenCode answered {status}: {message}")
}

// ---- permissions ----

/// A mode as OpenCode rules (`sessionRules`, T3 Code d897d3f3f; later rules
/// win, and what no rule names follows OpenCode's defaults). Ask first asks
/// before commands, changes and files outside the vault; Edit vault also
/// changes files without asking; Auto runs as Edit vault (OpenCode has no
/// reviewer); Full access allows all.
/// `mcp`: the chat's own app-tools server; every other chat's is refused
/// (they are all in the vault's OpenCode config while their chats run).
pub fn permission_rules(mode: RuntimeMode, mcp: Option<&str>) -> Value {
    let rule = |action: &str, effect: &str| json!({ "action": action, "resource": "*", "effect": effect });
    let mut rules = if mode == RuntimeMode::FullAccess {
        vec![rule("*", "allow")]
    } else {
        let edits = if matches!(mode, RuntimeMode::AutoAcceptEdits | RuntimeMode::Auto) { "allow" } else { "ask" };
        vec![rule("shell", "ask"), rule("edit", edits), rule("external_directory", "ask")]
    };
    rules.push(rule(&format!("{}-*", crate::claude::MCP_SERVER), "deny"));
    // Our app tools refuse in Ask first by themselves.
    if let Some(name) = mcp {
        rules.push(rule(&format!("{name}_*"), "allow"));
    }
    Value::Array(rules)
}

/// The chat's app-tools server's name in OpenCode (`second-brain-<token>`;
/// its tools are `<name>_<tool>`, under OpenCode's 64-character limit).
fn mcp_name(token: &str) -> String {
    format!("{}-{}", crate::claude::MCP_SERVER, &token[..token.len().min(12)])
}

// ---- tool calls ----

/// The first of `keys` an input has.
fn arg(input: &Value, keys: &[&str]) -> Value {
    keys.iter().find_map(|k| input.get(*k).filter(|v| !v.is_null()).cloned()).unwrap_or(Value::Null)
}

/// An OpenCode tool call as a work-log row: renamed to Claude's tool (and
/// its argument names), so both read the same (`claude::describe_tool`).
/// OpenCode 2 names its tools `shell`, `read`, `write`, `edit`, `fetch`,
/// `search`, `agent`, `todowrite`, `skill` (seen in its binary and its
/// events); 1's older names are read too.
pub fn describe_tool(name: &str, input: &Value, status: ActivityStatus, id: &str) -> RuntimeItem {
    let path = || arg(input, &["path", "filePath", "file_path", "file"]);
    let (claude, args) = match name {
        "shell" | "bash" => ("Bash", json!({ "command": arg(input, &["command", "cmd"]) })),
        "read" => ("Read", json!({ "file_path": path() })),
        "edit" | "multiedit" => (
            "Edit",
            json!({ "file_path": path(), "old_string": arg(input, &["oldString", "old_string", "old"]), "new_string": arg(input, &["newString", "new_string", "new"]) }),
        ),
        "write" => ("Write", json!({ "file_path": path(), "content": arg(input, &["content", "text"]) })),
        "glob" => ("Glob", json!({ "pattern": arg(input, &["pattern", "glob"]), "path": arg(input, &["path", "directory"]) })),
        "grep" => ("Grep", json!({ "pattern": arg(input, &["pattern", "query"]), "path": arg(input, &["path", "directory"]) })),
        "list" | "ls" => ("LS", json!({ "path": arg(input, &["path", "directory"]) })),
        "fetch" | "webfetch" => ("WebFetch", json!({ "url": arg(input, &["url", "uri"]) })),
        "search" | "websearch" | "codesearch" => ("WebSearch", json!({ "query": arg(input, &["query", "q"]) })),
        "agent" | "task" => {
            ("Task", json!({ "description": arg(input, &["description", "title"]), "prompt": arg(input, &["prompt", "task"]) }))
        }
        "todowrite" => ("TodoWrite", json!({ "todos": arg(input, &["todos", "items"]) })),
        "skill" => ("Skill", json!({ "skill": arg(input, &["name", "skill", "id"]) })),
        "apply_patch" | "patch" => {
            let running = status == ActivityStatus::Running;
            let mut out =
                RuntimeItem::new(id, Some(ActivityKind::FileChange), status, if running { "Editing files" } else { "Edited files" });
            let patch = arg(input, &["patchText", "patch"]).as_str().map(str::to_owned);
            let mut files: Vec<FileChange> = patch
                .as_deref()
                .unwrap_or_default()
                .lines()
                .filter_map(|l| {
                    let (kind, path) = if let Some(path) = l.strip_prefix("*** Add File: ") {
                        (FileChangeKind::Add, path)
                    } else if let Some(path) = l.strip_prefix("*** Delete File: ") {
                        (FileChangeKind::Delete, path)
                    } else {
                        (FileChangeKind::Update, l.strip_prefix("*** Update File: ")?)
                    };
                    Some(FileChange { path: path.trim().to_owned(), kind, moved_to: None, diff: None })
                })
                .collect();
            if let [file] = files.as_slice() {
                out.title =
                    format!("{} {}", if running { "Editing" } else { "Edited" }, file.path.rsplit('/').next().unwrap_or(&file.path));
            }
            if let Some(first) = files.first_mut() {
                first.diff = clip(patch, 8000);
            }
            out.files = (!files.is_empty()).then_some(files);
            return out;
        }
        other => {
            // Our app tools come as `second-brain-<token>_<tool>`.
            if let Some(tool) =
                other.strip_prefix(&format!("{}-", crate::claude::MCP_SERVER)).and_then(|rest| rest.split_once('_')).map(|(_, tool)| tool)
            {
                return crate::claude::describe_tool(&format!("mcp__{}__{tool}", crate::claude::MCP_SERVER), input, status, id);
            }
            let mut out = RuntimeItem::new(id, Some(ActivityKind::Tool), status, other.to_owned());
            if let Some((server, tool)) = other.split_once('_').filter(|(s, t)| !s.is_empty() && !t.is_empty()) {
                out.title = format!("{server} · {tool}");
            }
            return out;
        }
    };
    crate::claude::describe_tool(claude, &args, status, id)
}

// ---- the event stream, translated ----

/// A tool call under way.
#[derive(Debug)]
struct Call {
    name: String,
    input: Value,
    started: bool,
}

/// A request waiting on the user.
#[derive(Clone, Debug, PartialEq)]
pub enum Waiting {
    Permission,
    /// A form (OpenCode's questions): its field keys, and which take several answers.
    Form(Vec<(String, bool)>),
}

/// OpenCode's events as runtime events, for one chat's session. It keeps
/// what a turn needs to know (its tool calls, its requests), with no I/O,
/// so the recorded transcripts test it.
#[derive(Debug, Default)]
pub struct Translator {
    /// The turn under way (its user message's id).
    pub turn: Option<String>,
    /// The session took the turn (its message delivered, or an execution
    /// started since it was sent): an end before that is an earlier one's.
    seen: bool,
    pub interrupted: bool,
    error: Option<String>,
    calls: HashMap<String, Call>,
    /// Reasoning so far, by item.
    thoughts: HashMap<String, String>,
    /// The model's context window, for the meter.
    pub context: Option<i64>,
    pub waiting: HashMap<String, Waiting>,
}

impl Translator {
    /// A new turn: a prompt (or compaction) about to be sent with this id.
    pub fn begin(&mut self, turn: &str, context: Option<i64>) {
        self.turn = Some(turn.to_owned());
        self.seen = false;
        self.interrupted = false;
        self.error = None;
        self.calls.clear();
        self.thoughts.clear();
        self.context = context;
    }

    /// Ends the turn, with whatever it left open.
    fn finish(&mut self, state: TurnState, out: &mut Vec<RuntimeEvent>) {
        let Some(turn) = self.turn.take() else { return };
        let state = if self.interrupted { TurnState::Interrupted } else { state };
        // Steps still open end with the turn.
        let status = if state == TurnState::Completed { ActivityStatus::Completed } else { ActivityStatus::Failed };
        for (id, call) in self.calls.drain().filter(|(_, c)| c.started) {
            out.push(RuntimeEvent::Item {
                phase: Phase::Completed,
                turn: turn.clone(),
                item: describe_tool(&call.name, &call.input, status, &id),
            });
        }
        for (request, _) in self.waiting.drain() {
            out.push(RuntimeEvent::RequestResolved { request, decision: ApprovalDecision::Cancel });
        }
        let error = if state == TurnState::Failed {
            self.error.take().or_else(|| Some("OpenCode couldn’t finish this reply.".into()))
        } else {
            None
        };
        out.push(RuntimeEvent::TurnCompleted { turn, state, error, anchor: None });
        self.thoughts.clear();
        self.interrupted = false;
        self.error = None;
    }

    /// One event's runtime events. `child`: from a subagent's session.
    pub fn event(&mut self, event: &Value, child: bool) -> Vec<RuntimeEvent> {
        let mut out = Vec::new();
        let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
        let data = event.get("data").unwrap_or(&Value::Null);
        match kind {
            "permission.asked" => out.extend(self.permission(data, child)),
            "permission.replied" => {
                let request = text(data, "requestID").unwrap_or_default();
                if self.waiting.remove(&request).is_some() {
                    let decision = match data.get("reply").and_then(Value::as_str) {
                        Some("once") => ApprovalDecision::Accept,
                        Some("always") => ApprovalDecision::AcceptForSession,
                        _ => ApprovalDecision::Decline,
                    };
                    out.push(RuntimeEvent::RequestResolved { request, decision });
                }
            }
            "form.created" => out.extend(self.form(data.get("form").unwrap_or(&Value::Null))),
            "form.replied" | "form.cancelled" => {
                let request = text(data, "id").or_else(|| text(data, "formID")).unwrap_or_default();
                if self.waiting.remove(&request).is_some() {
                    let decision = if kind == "form.replied" { ApprovalDecision::Accept } else { ApprovalDecision::Decline };
                    out.push(RuntimeEvent::RequestResolved { request, decision });
                }
            }
            // A subagent's own conversation stays in its session; its requests come above.
            _ if child => {}
            "session.inbox.delivered" | "session.inbox.enqueued" => {
                if self.turn.is_some() && text(data, "inboxID") == self.turn {
                    self.seen = true;
                }
            }
            "session.execution.started" if self.turn.is_some() => self.seen = true,
            "session.execution.succeeded" if self.seen => self.finish(TurnState::Completed, &mut out),
            "session.execution.interrupted" if self.seen => {
                self.interrupted = true;
                self.finish(TurnState::Interrupted, &mut out);
            }
            "session.execution.failed" => {
                let message = describe_error(data.get("error").unwrap_or(&Value::Null));
                if self.seen {
                    self.error = Some(message);
                    self.finish(TurnState::Failed, &mut out);
                } else if self.turn.is_none() {
                    out.push(RuntimeEvent::Error { message, will_retry: false });
                }
            }
            "session.text.delta" | "session.reasoning.delta" => {
                let (Some(turn), Some(delta)) = (self.turn.clone(), text(data, "delta").filter(|d| !d.is_empty())) else { return out };
                let reasoning = kind == "session.reasoning.delta";
                let item = block_id(data, if reasoning { "reasoning" } else { "text" });
                if reasoning {
                    self.thoughts.entry(item.clone()).or_default().push_str(&delta);
                }
                out.push(RuntimeEvent::Delta {
                    turn,
                    item,
                    stream: if reasoning { DeltaStream::ReasoningSummary } else { DeltaStream::AssistantText },
                    text: delta,
                });
            }
            "session.reasoning.started" => {
                let Some(turn) = self.turn.clone() else { return out };
                let item = block_id(data, "reasoning");
                self.thoughts.insert(item.clone(), String::new());
                out.push(RuntimeEvent::Item {
                    phase: Phase::Started,
                    turn,
                    item: RuntimeItem::new(item, Some(ActivityKind::Reasoning), ActivityStatus::Running, "Thinking"),
                });
            }
            "session.reasoning.ended" => {
                let Some(turn) = self.turn.clone() else { return out };
                let item = block_id(data, "reasoning");
                let thought = text(data, "text").or_else(|| self.thoughts.remove(&item)).unwrap_or_default();
                let mut done = RuntimeItem::new(item, Some(ActivityKind::Reasoning), ActivityStatus::Completed, "Thought");
                done.detail = Some(thought.trim().to_owned()).filter(|t| !t.is_empty());
                out.push(RuntimeEvent::Item { phase: Phase::Completed, turn, item: done });
            }
            "session.text.ended" => {
                let Some(turn) = self.turn.clone() else { return out };
                let mut reply = RuntimeItem::new(block_id(data, "text"), None, ActivityStatus::Completed, "Assistant message");
                reply.text = text(data, "text");
                out.push(RuntimeEvent::Item { phase: Phase::Completed, turn, item: reply });
            }
            "session.tool.input.started" => {
                if let (Some(id), Some(name)) = (text(data, "id"), text(data, "name")) {
                    self.calls.entry(id).or_insert(Call { name, input: json!({}), started: false });
                }
            }
            "session.tool.called" => {
                let (Some(turn), Some(id)) = (self.turn.clone(), text(data, "id")) else { return out };
                let input = data.get("input").cloned().filter(Value::is_object).unwrap_or(json!({}));
                let call = self.calls.entry(id.clone()).or_insert(Call {
                    name: text(data, "name").unwrap_or_default(),
                    input: json!({}),
                    started: false,
                });
                call.input = input;
                // Questions show as requests, not steps.
                if call.name == "question" || call.started {
                    return out;
                }
                call.started = true;
                out.push(RuntimeEvent::Item {
                    phase: Phase::Started,
                    turn,
                    item: describe_tool(&call.name, &call.input, ActivityStatus::Running, &id),
                });
            }
            "session.tool.success" | "session.tool.failed" => {
                let (Some(turn), Some(id)) = (self.turn.clone(), text(data, "id")) else { return out };
                let Some(call) = self.calls.remove(&id) else { return out };
                if call.name == "question" {
                    return out;
                }
                let failed = kind == "session.tool.failed";
                let mut done =
                    describe_tool(&call.name, &call.input, if failed { ActivityStatus::Failed } else { ActivityStatus::Completed }, &id);
                let output = if failed {
                    data.get("error")
                        .map(|e| text(e, "message").unwrap_or_else(|| e.as_str().map(str::to_owned).unwrap_or_else(|| e.to_string())))
                } else {
                    content_text(data)
                };
                done.output = clip(output.or(done.output), 20_000);
                done.exit_code = data.get("metadata").and_then(|m| m.get("exit")).and_then(Value::as_i64);
                out.push(RuntimeEvent::Item { phase: Phase::Completed, turn, item: done });
            }
            "session.step.ended" => {
                let tokens = data.get("tokens").unwrap_or(&Value::Null);
                let number = |v: &Value, key: &str| v.get(key).and_then(Value::as_i64).unwrap_or(0);
                let cache = tokens.get("cache").unwrap_or(&Value::Null);
                // The context after this step: what it read (fresh or cached) and wrote.
                let used = number(tokens, "input")
                    + number(tokens, "output")
                    + number(tokens, "reasoning")
                    + number(cache, "read")
                    + number(cache, "write");
                if used > 0 && self.turn.is_some() {
                    out.push(RuntimeEvent::Usage { used, max: self.context, total: None });
                }
            }
            "session.step.failed" => {
                let error = data.get("error").unwrap_or(&Value::Null);
                if text(error, "type").as_deref() != Some("aborted") && self.turn.is_some() {
                    self.error = Some(describe_error(error));
                }
            }
            "session.retry.scheduled" => {
                let message = data
                    .get("error")
                    .map(describe_error)
                    .or_else(|| text(data, "message"))
                    .unwrap_or_else(|| "The model’s API failed; trying again.".into());
                out.push(RuntimeEvent::Error { message, will_retry: true });
            }
            "session.compaction.ended" => {
                if let Some(turn) = self.turn.clone() {
                    let id = text(data, "id").unwrap_or_else(|| format!("compaction:{turn}"));
                    out.push(RuntimeEvent::Item {
                        phase: Phase::Completed,
                        turn,
                        item: RuntimeItem::new(id, Some(ActivityKind::Compaction), ActivityStatus::Completed, "Context compacted"),
                    });
                }
            }
            "session.compaction.failed" => {
                if self.turn.is_some() {
                    self.error =
                        Some(data.get("error").map(describe_error).unwrap_or_else(|| "OpenCode couldn’t compact the conversation.".into()));
                }
            }
            _ => {}
        }
        out
    }

    fn permission(&mut self, data: &Value, child: bool) -> Vec<RuntimeEvent> {
        let Some(id) = text(data, "id") else { return Vec::new() };
        let action = text(data, "action").unwrap_or_default();
        let metadata = data.get("metadata").unwrap_or(&Value::Null);
        let resources: Vec<String> = list(data, "resources").iter().filter_map(|p| p.as_str().map(str::to_owned)).collect();
        let call = data.get("source").and_then(|s| text(s, "id"));
        let kind = match action.as_str() {
            "shell" | "bash" => ApprovalKind::Command,
            "edit" | "write" | "patch" => ApprovalKind::FileChange,
            "external_directory" | "read" => ApprovalKind::Permissions,
            _ => ApprovalKind::Tool,
        };
        let mut request = PendingRequest::new(id.clone(), self.turn.clone().unwrap_or_default(), kind);
        // Its row in the timeline, when it is this chat's own step.
        if !child && let Some(call) = call.as_ref().filter(|c| self.calls.get(*c).is_some_and(|c| c.started)) {
            request.item = Some(call.clone());
        }
        match kind {
            ApprovalKind::Command => {
                let from_call = call.as_ref().and_then(|c| self.calls.get(c)).and_then(|c| text(&c.input, "command"));
                request.command = from_call.or_else(|| (!resources.is_empty()).then(|| resources.join("\n")));
            }
            ApprovalKind::FileChange => {
                let files: Vec<FileChange> = list(metadata, "files")
                    .iter()
                    .filter_map(|f| {
                        let kind = match text(f, "status").as_deref() {
                            Some("added") => FileChangeKind::Add,
                            Some("deleted") => FileChangeKind::Delete,
                            _ => FileChangeKind::Update,
                        };
                        Some(FileChange { path: text(f, "file")?, kind, moved_to: None, diff: clip(text(f, "patch"), 8000) })
                    })
                    .collect();
                request.files = Some(if files.is_empty() {
                    resources
                        .iter()
                        .map(|path| FileChange { path: path.clone(), kind: FileChangeKind::Update, moved_to: None, diff: None })
                        .collect()
                } else {
                    files
                });
            }
            ApprovalKind::Permissions => {
                request.permissions = Some(resources.join("\n"));
                request.message = Some(if action == "external_directory" {
                    "Use files outside the vault".into()
                } else {
                    format!("Read {}", resources.join(", "))
                });
            }
            _ => {
                request.app = Some(action.clone());
                request.message = Some(match action.as_str() {
                    "fetch" | "webfetch" => format!("Read {}", resources.join(", ")),
                    "search" | "websearch" => format!("Search the web for “{}”", resources.join(", ")),
                    _ if resources.is_empty() || resources == ["*"] => format!("Use {action}"),
                    _ => format!("Use {action} on {}", resources.join(", ")),
                });
            }
        }
        if child {
            request.reason = Some("A subagent asks.".into());
        }
        request.choices = Some(vec![ApprovalDecision::Accept, ApprovalDecision::AcceptForSession, ApprovalDecision::Decline]);
        self.waiting.insert(id, Waiting::Permission);
        vec![RuntimeEvent::RequestOpened(request)]
    }

    /// A form as questions (`formQuestions`, T3 d897d3f3f): text and
    /// multiple-choice fields.
    fn form(&mut self, form: &Value) -> Vec<RuntimeEvent> {
        let Some(id) = text(form, "id") else { return Vec::new() };
        let mut questions = Vec::new();
        let mut keys = Vec::new();
        for (index, field) in list(form, "fields").iter().enumerate() {
            let key = text(field, "key").unwrap_or_else(|| format!("q{index}"));
            let kind = text(field, "type").unwrap_or_default();
            let multi = kind == "multiselect";
            let options: Vec<QuestionOption> = list(field, "options")
                .iter()
                .map(|o| QuestionOption {
                    label: text(o, "label").or_else(|| text(o, "value")).unwrap_or_else(|| "Option".into()),
                    description: text(o, "description").filter(|d| !d.is_empty()),
                })
                .collect();
            let header = text(field, "title").filter(|t| !t.trim().is_empty()).unwrap_or_else(|| format!("Question {}", index + 1));
            let question = text(field, "description").filter(|t| !t.trim().is_empty()).unwrap_or_else(|| header.clone());
            let other = field.get("custom") == Some(&Value::Bool(true)) || options.is_empty();
            questions.push(ChatQuestion {
                id: key.clone(),
                header,
                question,
                other,
                multi_select: multi,
                options,
                secret: (kind == "secret" || field.get("secret") == Some(&Value::Bool(true))).then_some(true),
            });
            keys.push((key, multi));
        }
        let mut request = PendingRequest::new(id.clone(), self.turn.clone().unwrap_or_default(), ApprovalKind::Question);
        request.message = text(form, "title").filter(|t| t != "Questions");
        request.questions = Some(questions);
        self.waiting.insert(id, Waiting::Form(keys));
        vec![RuntimeEvent::RequestOpened(request)]
    }
}

/// A text or reasoning block's item: its assistant message and place.
fn block_id(data: &Value, kind: &str) -> String {
    format!("{}:{kind}:{}", text(data, "assistantMessageID").unwrap_or_default(), data.get("ordinal").and_then(Value::as_i64).unwrap_or(0))
}

/// A tool result's text.
fn content_text(data: &Value) -> Option<String> {
    let parts: Vec<String> = list(data, "content").iter().filter_map(|c| text(c, "text")).collect();
    (!parts.is_empty()).then(|| parts.join("\n"))
}

/// An OpenCode error in words, with what to do for a refused sign-in.
pub fn describe_error(error: &Value) -> String {
    let kind = text(error, "type").or_else(|| text(error, "name")).unwrap_or_default();
    let message = text(error, "message")
        .or_else(|| error.get("data").and_then(|d| text(d, "message")))
        .or_else(|| error.as_str().map(str::to_owned))
        .unwrap_or_else(|| "OpenCode reported an error.".into());
    let status = error.get("status").or_else(|| error.get("data").and_then(|d| d.get("statusCode"))).and_then(Value::as_i64);
    let message = message.trim_end_matches('.').to_owned();
    if kind == "provider.auth" || status == Some(401) || status == Some(403) {
        return format!(
            "The model provider refused OpenCode’s sign-in: {message}. Sign in again with `opencode auth login` (or in OpenCode’s settings), then try again."
        );
    }
    if kind.contains("context") || kind.contains("overflow") {
        return format!("The conversation no longer fits the model’s context: {message}. Compact it, or start a new chat.");
    }
    match status {
        Some(code) => format!("{message} ({code})."),
        None => format!("{message}."),
    }
}

// ---- models ----

/// What a session knows of a model: its context window and variants.
#[derive(Clone, Debug, Default)]
struct ModelInfo {
    context: Option<i64>,
    variants: Vec<String>,
    default_variant: Option<String>,
}

fn model_infos(models: &Value) -> HashMap<String, ModelInfo> {
    models
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let (provider, id) = (text(m, "providerID")?, text(m, "id")?);
            let variants: Vec<String> = list(m, "variants").iter().filter_map(|v| text(v, "id")).collect();
            let info = ModelInfo {
                context: m.get("limit").and_then(|l| l.get("context")).and_then(Value::as_i64),
                default_variant: chat_model::models::opencode_default_variant(&provider, &variants),
                variants,
            };
            Some((format!("{provider}/{id}"), info))
        })
        .collect()
}

/// OpenCode's configured model (`model` in its config), else the first
/// model its config names under a provider, else its default.
fn preferred_model(server: &Server, dir: &str) -> Option<String> {
    let config = server.call("GET", "/config", Some(dir), None).ok();
    let documents: Vec<&Value> =
        config.as_ref().and_then(Value::as_array).map(|d| d.iter().filter_map(|doc| doc.get("info")).collect()).unwrap_or_default();
    let configured = documents.iter().find_map(|info| text(info, "model")).or_else(|| {
        documents.iter().find_map(|info| {
            let providers = info.get("providers").or_else(|| info.get("provider"))?.as_object()?;
            providers.iter().find_map(|(pid, p)| p.get("models")?.as_object()?.keys().next().map(|m| format!("{pid}/{m}")))
        })
    });
    configured.or_else(|| {
        let default = server.call("GET", "/model/default", Some(dir), None).ok()?;
        Some(format!("{}/{}", text(&default, "providerID")?, text(&default, "id")?))
    })
}

// ---- the session ----

struct Shared {
    translator: Translator,
    mode: RuntimeMode,
    /// The model the chat asked for (`None`: OpenCode's default).
    model: Option<String>,
    /// The model and variant the session is switched to.
    switched: Option<(String, Option<String>)>,
}

pub struct OpenCodeSession {
    server: Arc<Server>,
    session: String,
    state: Arc<Mutex<Shared>>,
    sink: Sink,
    models: HashMap<String, ModelInfo>,
    default_model: Option<String>,
    /// The chat's app tools, served to OpenCode, and the server's name there.
    mcp: Option<(crate::mcp_http::Registration, String)>,
    dir: String,
    pub info: SessionInfo,
    pub version: Option<String>,
}

/// The source session's user message after `turn`, where a fork through
/// `turn` stops (OpenCode's `before` is exclusive; `None` keeps all).
fn fork_boundary(messages: &Value, turn: &str) -> Option<String> {
    let users: Vec<String> = messages
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| text(m, "type").as_deref() == Some("user"))
        .filter_map(|m| text(m, "id"))
        .collect();
    let at = users.iter().position(|id| id == turn)?;
    users.get(at + 1).cloned()
}

impl OpenCodeSession {
    /// Attaches the chat to its OpenCode session (new, resumed or forked).
    /// Nothing is sent yet.
    pub fn start(launch: &Launch, spec: &SessionSpec, sink: Sink, tools: Tools) -> Result<OpenCodeSession, String> {
        let server = server(launch)?;
        let dir = spec.cwd.clone();
        let mcp = add_tools(&server, &dir, tools);
        let rules = permission_rules(
            chat_model::models::effective_mode(spec.settings.mode, ProviderId::OpenCode, None),
            mcp.as_ref().map(|(_, name)| name.as_str()),
        );
        let create = || server.call("POST", "/session", None, Some(&json!({ "location": { "directory": dir }, "permissions": rules })));
        let mut resumed = spec.resume.is_some() || spec.fork.is_some();
        let session = if let Some(fork) = &spec.fork {
            let source = &fork.provider_thread_id;
            let before = server
                .call("GET", &format!("/session/{source}/message?limit=1000&order=asc"), None, None)
                .ok()
                .and_then(|m| fork_boundary(&m, &fork.turn_id));
            match server.call("POST", &format!("/session/{source}/fork"), None, Some(&json!({ "before": before }))) {
                Ok(forked) => forked,
                Err(error) => {
                    log::warn!("chat: OpenCode could not fork {source}: {error}; starting a new session");
                    resumed = false;
                    create()?
                }
            }
        } else if let Some(id) = &spec.resume {
            match server.call("GET", &format!("/session/{id}"), None, None) {
                Ok(found) if text(&found, "id").is_some() => found,
                _ => {
                    log::warn!("chat: OpenCode could not find session {id}; starting a new one");
                    resumed = false;
                    create()?
                }
            }
        } else {
            create()?
        };
        let session = text(&session, "id").ok_or("OpenCode didn’t say which session it started.")?;
        if resumed {
            // A resumed or forked session takes this chat's permissions.
            server.call("PATCH", &format!("/session/{session}"), None, Some(&json!({ "permissions": rules })))?;
        }
        if !spec.instructions.trim().is_empty() {
            server.call(
                "PUT",
                &format!("/experimental/session/{session}/instructions/entries/{INSTRUCTIONS_KEY}"),
                None,
                Some(&json!({ "value": spec.instructions })),
            )?;
        }
        let models = server.call("GET", "/model", Some(&dir), None).map(|m| model_infos(&m)).unwrap_or_default();
        let default_model = preferred_model(&server, &dir);
        let state = Arc::new(Mutex::new(Shared {
            translator: Translator::default(),
            mode: spec.settings.mode,
            model: spec.settings.model.clone(),
            switched: None,
        }));
        let (event_state, event_sink, ended_sink) = (state.clone(), sink.clone(), sink.clone());
        server.attach(
            &session,
            Route {
                event: Arc::new(move |event, child| {
                    let events = event_state.lock().unwrap().translator.event(event, child);
                    for event in events {
                        event_sink(event);
                    }
                }),
                ended: Arc::new(move |reason| ended_sink(RuntimeEvent::Exited { message: reason.to_owned() })),
            },
        );
        let version = Some(server.version.clone());
        if let Some(notice) = version.as_deref().and_then(version_notice) {
            sink(RuntimeEvent::Warning { message: notice });
        }
        let info =
            SessionInfo { provider_thread_id: session.clone(), resumed, model: spec.settings.model.clone().or(default_model.clone()) };
        Ok(OpenCodeSession { server, session, state, sink, models, default_model, mcp, dir, info, version })
    }

    fn path(&self, rest: &str) -> String {
        format!("/session/{}{rest}", self.session)
    }

    fn set_mode(&self, mode: RuntimeMode) -> Result<(), String> {
        let rules = permission_rules(
            chat_model::models::effective_mode(mode, ProviderId::OpenCode, None),
            self.mcp.as_ref().map(|(_, name)| name.as_str()),
        );
        self.server.call("PATCH", &self.path(""), None, Some(&json!({ "permissions": rules })))?;
        self.state.lock().unwrap().mode = mode;
        Ok(())
    }

    /// Switches the session to the model a turn runs on (the chat's, else
    /// OpenCode's default) and its variant; the context window, for the meter.
    fn switch_model(&self, model: Option<String>, effort: Option<String>) -> Result<Option<i64>, String> {
        let Some(model) = model.or_else(|| self.default_model.clone()) else { return Ok(None) };
        let info = self.models.get(&model).cloned().unwrap_or_default();
        let variant = effort.filter(|e| info.variants.contains(e)).or(info.default_variant);
        let wanted = (model.clone(), variant.clone());
        if self.state.lock().unwrap().switched.as_ref() != Some(&wanted) {
            let (provider, id) = chat_model::models::opencode_model_parts(&model)
                .ok_or_else(|| format!("“{model}” isn’t an OpenCode model (provider/model)."))?;
            let mut body = json!({ "model": { "providerID": provider, "id": id } });
            if let Some(variant) = &variant {
                body["model"]["variant"] = json!(variant);
            }
            self.server.call("POST", &self.path("/model"), None, Some(&body))?;
            self.state.lock().unwrap().switched = Some(wanted);
        }
        Ok(info.context)
    }

    /// Runs one call; blocks for OpenCode's answer (milliseconds).
    pub fn call(&self, call: ProviderCall) -> EffectResult {
        match call {
            ProviderCall::SendTurn(input) => {
                if input.mode != self.state.lock().unwrap().mode
                    && let Err(error) = self.set_mode(input.mode)
                {
                    return EffectResult::Turn(Err(error));
                }
                let chosen = input.model.clone().or_else(|| self.state.lock().unwrap().model.clone());
                let context = match self.switch_model(chosen, input.effort.clone()) {
                    Ok(context) => context,
                    Err(error) => return EffectResult::Turn(Err(error)),
                };
                let turn = new_message_id();
                let files: Vec<Value> = input.images.iter().map(|path| json!({ "uri": format!("file://{path}"), "name": Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() })).collect();
                let mut body = json!({ "id": turn, "text": input.text });
                if !files.is_empty() {
                    body["files"] = Value::Array(files);
                }
                self.state.lock().unwrap().translator.begin(&turn, context);
                (self.sink)(RuntimeEvent::TurnStarted { turn: turn.clone() });
                if let Err(error) = self.server.call("POST", &self.path("/prompt"), None, Some(&body)) {
                    let ended = {
                        let mut state = self.state.lock().unwrap();
                        let ours = state.translator.turn.as_deref() == Some(turn.as_str());
                        if ours {
                            state.translator.turn = None;
                        }
                        ours
                    };
                    if ended {
                        (self.sink)(RuntimeEvent::TurnCompleted {
                            turn: turn.clone(),
                            state: TurnState::Failed,
                            error: Some(error),
                            anchor: None,
                        });
                    }
                }
                EffectResult::Turn(Ok(turn))
            }
            // OpenCode would take it into the running execution; the engine queues it as a turn of its own instead.
            ProviderCall::Steer(_) => EffectResult::Steered(Ok(false)),
            ProviderCall::Interrupt => {
                self.settle_all(ApprovalDecision::Cancel);
                self.state.lock().unwrap().translator.interrupted = true;
                EffectResult::Done(self.server.call("POST", &self.path("/interrupt"), None, None).map(|_| ()))
            }
            ProviderCall::Respond { request, decision, answers } => EffectResult::Responded(self.respond(&request, decision, answers)),
            ProviderCall::Compact => {
                let chosen = self.state.lock().unwrap().model.clone();
                let context = self.switch_model(chosen, None).unwrap_or(None);
                let turn = new_message_id();
                self.state.lock().unwrap().translator.begin(&turn, context);
                (self.sink)(RuntimeEvent::TurnStarted { turn: turn.clone() });
                match self.server.call("POST", &self.path("/compact"), None, Some(&json!({ "id": turn }))) {
                    Ok(_) => EffectResult::Done(Ok(())),
                    Err(error) => {
                        self.state.lock().unwrap().translator.turn = None;
                        (self.sink)(RuntimeEvent::TurnCompleted {
                            turn,
                            state: TurnState::Failed,
                            error: Some(error.clone()),
                            anchor: None,
                        });
                        EffectResult::Done(Err(error))
                    }
                }
            }
            ProviderCall::SetMode(mode) => {
                if mode == RuntimeMode::FullAccess {
                    self.settle_all(ApprovalDecision::Accept);
                }
                EffectResult::Done(self.set_mode(mode))
            }
            ProviderCall::SetModel(model) => {
                self.state.lock().unwrap().model = model;
                EffectResult::Done(Ok(()))
            }
            // The turn and everything after it leave the conversation; the files stay as they are.
            ProviderCall::Revert { before_turn } => EffectResult::Done(
                self.server
                    .call("POST", &self.path("/revert/stage"), None, Some(&json!({ "messageID": before_turn, "files": false })))
                    .and_then(|_| self.server.call("POST", &self.path("/revert/commit"), None, None))
                    .map(|_| ()),
            ),
            ProviderCall::StopTask { .. } => {
                EffectResult::Done(Err("OpenCode can’t stop one subagent on its own; Stop ends the whole reply.".into()))
            }
            ProviderCall::Goal { input: Some(_), .. } => EffectResult::Turn(Err("Goals are a Codex feature.".into())),
            ProviderCall::Goal { .. } => EffectResult::Done(Err("Goals are a Codex feature.".into())),
        }
    }

    fn respond(&self, request: &str, decision: ApprovalDecision, answers: Option<QuestionAnswers>) -> bool {
        let Some(waiting) = self.state.lock().unwrap().translator.waiting.remove(request) else { return false };
        let result = match waiting {
            Waiting::Permission => {
                let body = match decision {
                    ApprovalDecision::Accept => json!({ "decision": "once" }),
                    ApprovalDecision::AcceptForSession | ApprovalDecision::AcceptAlways => json!({ "decision": "always" }),
                    // With a message the model goes on without it; without one the whole reply stops.
                    ApprovalDecision::Decline => json!({ "decision": "reject", "message": DECLINED }),
                    ApprovalDecision::Cancel => json!({ "decision": "reject" }),
                };
                self.server.call("POST", &format!("/session/{}/permission/{request}/reply", self.session), None, Some(&body))
            }
            Waiting::Form(keys) if decision == ApprovalDecision::Accept => {
                let answers = answers.unwrap_or_default();
                let mut answer = serde_json::Map::new();
                for (key, multi) in keys {
                    let values: Vec<String> =
                        answers.get(&key).cloned().unwrap_or_default().into_iter().filter(|v| !v.trim().is_empty()).collect();
                    if !values.is_empty() {
                        answer.insert(key, if multi { json!(values) } else { json!(values.join(", ")) });
                    }
                }
                self.server.call(
                    "POST",
                    &format!("/session/{}/form/{request}/reply", self.session),
                    None,
                    Some(&json!({ "answer": answer })),
                )
            }
            Waiting::Form(_) => self.server.call("DELETE", &format!("/session/{}/form/{request}", self.session), None, None),
        };
        if let Err(error) = result {
            log::warn!("chat: OpenCode didn’t take the answer to {request}: {error}");
        }
        (self.sink)(RuntimeEvent::RequestResolved { request: request.to_owned(), decision });
        true
    }

    fn settle_all(&self, decision: ApprovalDecision) {
        let ids: Vec<String> = self.state.lock().unwrap().translator.waiting.keys().cloned().collect();
        for id in ids {
            self.respond(&id, decision, None);
        }
    }

    /// Lets go of the session: a reply still running is stopped (as closing
    /// a Claude or Codex chat stops its process). The server stays for others.
    pub fn shutdown(self, _grace: Duration) {
        self.settle_all(ApprovalDecision::Cancel);
        let running = self.state.lock().unwrap().translator.turn.is_some();
        if running {
            let _ = self.server.call("POST", &self.path("/interrupt"), None, None);
        }
        self.server.detach(&self.session);
        if let Some((registration, name)) = self.mcp {
            let _ = self.server.call("DELETE", &format!("/experimental/mcp/{name}"), Some(&self.dir), None);
            drop(registration);
        }
    }
}

/// Serves the chat's app tools to OpenCode: a remote MCP server of its own
/// in the vault's OpenCode, called directly (not through Code Mode). `None`
/// when there are none, or OpenCode wouldn't take it (the chat goes on
/// without them).
fn add_tools(server: &Server, dir: &str, tools: Tools) -> Option<(crate::mcp_http::Registration, String)> {
    if tools.is_empty() {
        return None;
    }
    let registration = match crate::mcp_http::bridge() {
        Ok(bridge) => bridge.register(tools),
        Err(error) => {
            log::warn!("chat: {error}");
            return None;
        }
    };
    let name = mcp_name(&registration.token);
    let config = json!({ "config": { "type": "remote", "url": registration.url, "oauth": false, "codemode": false } });
    match server.call("PUT", &format!("/experimental/mcp/{name}"), Some(dir), Some(&config)) {
        Ok(_) => Some((registration, name)),
        Err(error) => {
            log::warn!("chat: OpenCode didn’t take the app tools: {error}");
            None
        }
    }
}

/// A notice when the server is outside the tested range.
pub fn version_notice(version: &str) -> Option<String> {
    let parts = |v: &str| -> Option<(u32, u32)> {
        let mut p = v.trim_start_matches('v').split(['.', '-']).map(|n| n.parse::<u32>().ok());
        Some((p.next()??, p.next()??))
    };
    let (found, tested) = (parts(version)?, parts(TESTED)?);
    if found < tested {
        Some(format!(
            "OpenCode {version} is older than the version this chat was tested with ({TESTED}). Update it with `opencode upgrade` if something doesn’t work."
        ))
    } else if found.0 != tested.0 {
        Some(format!(
            "OpenCode {version} is newer than the version this chat was tested with ({TESTED}). It should work; if something doesn’t, this app may need an update."
        ))
    } else {
        None
    }
}

// ---- status and one-shot answers ----

/// Whether OpenCode is installed, what it is signed in to and its models.
pub fn probe(launch: &Launch, cwd: &Path) -> ProviderStatus {
    let server = match server(launch) {
        Ok(server) => server,
        Err(message) => return ProviderStatus::failed(ProviderState::Error, Some(message)),
    };
    let dir = cwd.to_string_lossy().into_owned();
    let models = match server.call("GET", "/model", Some(&dir), None) {
        Ok(models) => models,
        Err(message) => return ProviderStatus::failed(ProviderState::Error, Some(message)),
    };
    let preferred = preferred_model(&server, &dir);
    let providers = server.call("GET", "/provider", Some(&dir), None).unwrap_or(Value::Null);
    let names: Vec<String> = providers
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| text(p, "activation").as_deref() != Some("disabled"))
        .filter_map(|p| text(p, "name").or_else(|| text(p, "id")))
        .collect();
    let options = chat_model::models::opencode_models(&models, &providers, preferred.as_deref());
    let mut status = ProviderStatus {
        state: ProviderState::Ready,
        version: Some(server.version.clone()),
        account: (!names.is_empty()).then(|| names.join(", ")),
        message: None,
        models: options,
        skills: Vec::new(),
        commands: Vec::new(),
    };
    if status.models.is_empty() {
        status.state = ProviderState::Unauthenticated;
        status.message = Some(
            "OpenCode isn’t signed in to a model provider. Run `opencode auth login` (choose OpenRouter, for example), then check again."
                .into(),
        );
    }
    status
}

/// OpenCode reports no account usage limits here.
pub fn limits() -> Result<UsageLimits, String> {
    Err("OpenCode doesn’t report usage limits; your providers’ own pages (OpenRouter’s Activity page, for example) show them.".into())
}

/// One answer to one prompt, with no tools and nothing kept: a session of
/// its own that may use no tools, asked once (`generate`) and deleted after
/// (titles, suggestions).
pub fn one_shot(launch: &Launch, cwd: &Path, model: &str, effort: Option<&str>, prompt: &str, limit: Duration) -> Result<String, String> {
    let server = server(launch)?;
    let dir = cwd.to_string_lossy().into_owned();
    let deny = json!([{ "action": "*", "resource": "*", "effect": "deny" }]);
    let created = server.call("POST", "/session", None, Some(&json!({ "location": { "directory": dir }, "permissions": deny })))?;
    let session = text(&created, "id").ok_or("OpenCode didn’t start a session.")?;
    let asked = (|| {
        if let Some((provider, id)) = chat_model::models::opencode_model_parts(model) {
            let mut body = json!({ "model": { "providerID": provider, "id": id } });
            if let Some(effort) = effort {
                body["model"]["variant"] = json!(effort);
            }
            server.call("POST", &format!("/session/{session}/model"), None, Some(&body))?;
        }
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(limit)).http_status_as_error(false).build().into();
        server.call_with(&agent, "POST", &format!("/session/{session}/generate"), None, Some(&json!({ "prompt": prompt })))
    })();
    let _ = server.call("DELETE", &format!("/session/{session}"), None, None);
    let reply = text(&asked?, "text").unwrap_or_default();
    if reply.trim().is_empty() { Err("OpenCode’s model gave no answer.".into()) } else { Ok(reply) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A recorded event stream (OpenCode 2.2.5's `/api/event`, November 5,
    /// 2026) replayed through a translator. Each prompt's turn begins as the
    /// session would begin it, just before OpenCode queues the message.
    fn replay(sse: &str, turns: &[&str]) -> Vec<RuntimeEvent> {
        let mut translator = Translator::default();
        let mut out = Vec::new();
        for line in sse.lines() {
            let Some(data) = line.strip_prefix("data: ") else { continue };
            let event: Value = serde_json::from_str(data).unwrap();
            if event["type"] == "session.inbox.enqueued"
                && let Some(turn) = turns.iter().find(|t| event["data"]["inboxID"] == **t)
            {
                translator.begin(turn, Some(200_000));
            }
            out.extend(translator.event(&event, false));
        }
        out
    }

    fn completed(events: &[RuntimeEvent]) -> Vec<(String, TurnState, Option<String>)> {
        events
            .iter()
            .filter_map(|e| {
                if let RuntimeEvent::TurnCompleted { turn, state, error, .. } = e {
                    Some((turn.clone(), *state, error.clone()))
                } else {
                    None
                }
            })
            .collect()
    }

    #[test]
    fn a_shell_command_asks_first_runs_and_the_reply_streams() {
        let turn = "msg_1af700000001AAAAAAAAAAAAAA";
        let events = replay(include_str!("../tests/fixtures/opencode/shell_approval.sse"), &[turn]);
        let call = "call_2ff95dcd8370480685b9f4d6";
        let started = events
            .iter()
            .find_map(|e| if let RuntimeEvent::Item { phase: Phase::Started, item, .. } = e { Some(item.clone()) } else { None })
            .unwrap();
        assert_eq!(
            (started.id.as_str(), started.kind, started.title.as_str(), started.detail.as_deref()),
            (call, Some(ActivityKind::Command), "Running command", Some("ls"))
        );
        let request = events.iter().find_map(|e| if let RuntimeEvent::RequestOpened(r) = e { Some(r.clone()) } else { None }).unwrap();
        assert_eq!(
            (request.kind, request.command.as_deref(), request.item.as_deref(), request.turn_id.as_str()),
            (ApprovalKind::Command, Some("ls"), Some(call), turn)
        );
        assert!(events.iter().any(|e| matches!(e, RuntimeEvent::RequestResolved { decision: ApprovalDecision::Accept, .. })));
        let ran = events
            .iter()
            .find_map(|e| {
                if let RuntimeEvent::Item { phase: Phase::Completed, item, .. } = e {
                    (item.id == call).then(|| item.clone())
                } else {
                    None
                }
            })
            .unwrap();
        assert_eq!(
            (ran.title.as_str(), ran.exit_code, ran.output.as_deref().map(|o| o.lines().count())),
            ("Ran command", Some(0), Some(6))
        );
        let streamed: String = events
            .iter()
            .filter_map(|e| {
                if let RuntimeEvent::Delta { stream: DeltaStream::AssistantText, text, .. } = e { Some(text.as_str()) } else { None }
            })
            .collect();
        let reply = events
            .iter()
            .find_map(
                |e| if let RuntimeEvent::Item { item, .. } = e { item.kind.is_none().then(|| item.text.clone()).flatten() } else { None },
            )
            .unwrap();
        assert_eq!(streamed, reply);
        assert!(reply.starts_with("6 entries"));
        // The meter: the last step read 13,824 cached tokens and 325 new ones, and wrote 30.
        let used: Vec<i64> = events
            .iter()
            .filter_map(|e| {
                if let RuntimeEvent::Usage { used, max, .. } = e {
                    assert_eq!(*max, Some(200_000));
                    Some(*used)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(used.last(), Some(&(325 + 30 + 13_824)));
        assert_eq!(completed(&events), [(turn.to_owned(), TurnState::Completed, None)]);
    }

    #[test]
    fn a_refused_sign_in_fails_the_turn_and_stop_interrupts_the_next() {
        let (first, second) = ("msg_1af752994001IzKBKSmxtfPNkk", "msg_1af752db1001ATOgrbBdZdbsdk");
        let events = replay(include_str!("../tests/fixtures/opencode/failed_then_interrupted.sse"), &[first, second]);
        let ended = completed(&events);
        assert_eq!(ended.len(), 2);
        assert_eq!((ended[0].0.as_str(), ended[0].1), (first, TurnState::Failed));
        let error = ended[0].2.clone().unwrap();
        assert!(error.contains("refused OpenCode’s sign-in: User not found") && error.contains("opencode auth login"), "{error}");
        assert_eq!(ended[1], (second.to_owned(), TurnState::Interrupted, None));
        // The thought that streamed before Stop is kept.
        assert!(events.iter().any(|e| matches!(e, RuntimeEvent::Item { phase: Phase::Completed, item, .. } if item.kind == Some(ActivityKind::Reasoning) && item.detail.as_deref().is_some_and(|d| d.contains("lighthouse")))));
    }

    #[test]
    fn a_question_becomes_a_request_and_an_edit_shows_its_diff() {
        let turn = "msg_1af7592c20010MNdNTfo8stpW2";
        let events = replay(include_str!("../tests/fixtures/opencode/question_and_edit.sse"), &[turn]);
        let requests: Vec<PendingRequest> =
            events.iter().filter_map(|e| if let RuntimeEvent::RequestOpened(r) = e { Some(r.clone()) } else { None }).collect();
        assert_eq!(requests.len(), 2);
        let questions = requests[0].questions.clone().unwrap();
        assert_eq!(
            (requests[0].kind, questions.len(), questions[0].id.as_str(), questions[0].header.as_str()),
            (ApprovalKind::Question, 1, "q0", "Colour")
        );
        assert_eq!(questions[0].options.iter().map(|o| o.label.as_str()).collect::<Vec<_>>(), ["Red", "Blue"]);
        assert!(questions[0].other && !questions[0].multi_select);
        let files = requests[1].files.clone().unwrap();
        assert_eq!(
            (requests[1].kind, files[0].path.as_str(), files[0].kind),
            (ApprovalKind::FileChange, "colour.txt", FileChangeKind::Add)
        );
        assert!(files[0].diff.as_deref().is_some_and(|d| d.contains("+blue")));
        // The question tool is not a step of its own; the write is.
        let steps: Vec<&RuntimeItem> = events
            .iter()
            .filter_map(|e| {
                if let RuntimeEvent::Item { phase: Phase::Completed, item, .. } = e {
                    item.kind.filter(|k| *k != ActivityKind::Reasoning).map(|_| item)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(steps.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["Wrote colour.txt"]);
        assert_eq!(completed(&events), [(turn.to_owned(), TurnState::Completed, None)]);
    }

    #[test]
    fn an_end_before_the_turn_was_taken_is_an_earlier_ones() {
        let mut translator = Translator::default();
        translator.begin("msg_new", None);
        let end = json!({ "type": "session.execution.succeeded", "data": { "sessionID": "ses_1" } });
        assert!(translator.event(&end, false).is_empty());
        translator.event(&json!({ "type": "session.inbox.enqueued", "data": { "sessionID": "ses_1", "inboxID": "msg_new" } }), false);
        assert!(matches!(translator.event(&end, false).as_slice(), [RuntimeEvent::TurnCompleted { state: TurnState::Completed, .. }]));
    }

    #[test]
    fn a_subagents_requests_reach_its_parents_chat_and_nothing_else_does() {
        let mut translator = Translator::default();
        translator.begin("msg_1", None);
        let text = json!({ "type": "session.text.ended", "data": { "sessionID": "ses_child", "assistantMessageID": "m", "ordinal": 0, "text": "inside" } });
        assert!(translator.event(&text, true).is_empty());
        let asked = json!({ "type": "permission.asked", "data": { "id": "per_1", "sessionID": "ses_child", "action": "shell", "resources": ["rm -rf build"], "source": { "type": "tool", "id": "call_x" } } });
        let events = translator.event(&asked, true);
        let [RuntimeEvent::RequestOpened(request)] = events.as_slice() else { panic!("{events:?}") };
        assert_eq!(
            (request.item.as_deref(), request.command.as_deref(), request.reason.as_deref()),
            (None, Some("rm -rf build"), Some("A subagent asks."))
        );
    }

    #[test]
    fn modes_become_rules() {
        let actions = |mode| {
            permission_rules(mode, Some("second-brain-abc"))
                .as_array()
                .unwrap()
                .iter()
                .map(|r| format!("{}={}", r["action"].as_str().unwrap(), r["effect"].as_str().unwrap()))
                .collect::<Vec<_>>()
        };
        // Other chats' app-tool servers are refused; this chat's is allowed (later rules win).
        assert_eq!(
            actions(RuntimeMode::ApprovalRequired),
            ["shell=ask", "edit=ask", "external_directory=ask", "second-brain-*=deny", "second-brain-abc_*=allow"]
        );
        assert_eq!(
            actions(RuntimeMode::AutoAcceptEdits),
            ["shell=ask", "edit=allow", "external_directory=ask", "second-brain-*=deny", "second-brain-abc_*=allow"]
        );
        assert_eq!(actions(RuntimeMode::FullAccess), ["*=allow", "second-brain-*=deny", "second-brain-abc_*=allow"]);
    }

    #[test]
    fn message_ids_sort_after_each_other_in_opencodes_form() {
        let ids: Vec<String> = (0..50).map(|_| new_message_id()).collect();
        assert!(ids.windows(2).all(|w| w[0] < w[1]), "{ids:?}");
        assert!(ids.iter().all(|id| id.len() == 30 && id.starts_with("msg_") && id[4..16].chars().all(|c| c.is_ascii_hexdigit())));
    }

    #[test]
    fn a_fork_stops_before_the_next_message() {
        let messages = json!([
            { "id": "msg_a", "type": "user" }, { "id": "msg_b", "type": "assistant" },
            { "id": "msg_c", "type": "user" }, { "id": "msg_d", "type": "assistant" }
        ]);
        assert_eq!(fork_boundary(&messages, "msg_a").as_deref(), Some("msg_c"));
        assert_eq!(fork_boundary(&messages, "msg_c"), None);
    }

    #[test]
    fn tool_names_read_as_claudes() {
        let row = |name: &str, input: Value| describe_tool(name, &input, ActivityStatus::Completed, "c").title;
        assert_eq!(row("read", json!({ "path": "/vault/Notes/Plan.md" })), "Read Plan.md");
        assert_eq!(row("edit", json!({ "filePath": "/vault/a.md", "oldString": "x", "newString": "y" })), "Edited a.md");
        assert_eq!(row("fetch", json!({ "url": "https://example.com/a" })), "Read example.com");
        assert_eq!(row("second-brain-0123456789ab_read_note", json!({})), "read_note");
        assert_eq!(row("rea_open_binary", json!({})), "rea · open_binary");
    }
}
