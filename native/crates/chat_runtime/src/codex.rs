//! The Codex driver (docs/native-chat.md, D2): one `codex app-server`
//! process per chat, spoken to directly. Behaviour follows the Electron
//! port of T3 Code's `CodexSessionRuntime` and `CodexAdapter` item mapping
//! (`electron/codex/session.ts`, `elicitation.ts`; upstream 371b52d and
//! ff1db03, MIT), reimplemented in Rust. Payloads are read field by field,
//! so a newer Codex adding or changing unrelated fields can't drop events.

use crate::process::{self, Launch, Process};
use crate::tools::Tools;
use crate::transport::{Connection, Incoming, RpcError};
use chat_model::*;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const REQUEST_LIMIT: Duration = Duration::from_secs(60);

pub type Sink = Arc<dyn Fn(RuntimeEvent) + Send + Sync>;

/// `threadConfig`: reads run freely in a read-only sandbox; Codex asks
/// (`on-request`) before anything that writes or leaves it.
pub fn thread_config(mode: RuntimeMode) -> (&'static str, &'static str, Value) {
    match mode {
        RuntimeMode::ApprovalRequired => ("on-request", "read-only", json!({ "type": "readOnly", "networkAccess": false })),
        // Auto works as Edit vault; its asks go to the reviewer (`reviewer`), as T3's `auto` does.
        RuntimeMode::AutoAcceptEdits | RuntimeMode::Auto => (
            "on-request",
            "workspace-write",
            json!({ "type": "workspaceWrite", "writableRoots": [], "networkAccess": false, "excludeTmpdirEnvVar": false, "excludeSlashTmp": false }),
        ),
        RuntimeMode::FullAccess => ("never", "danger-full-access", json!({ "type": "dangerFullAccess" })),
    }
}

/// Who answers Codex's approval requests: the user, or in Auto Codex's own
/// reviewer subagent (`approvalsReviewer: "auto_review"`, T3's `auto`),
/// which approves or denies by risk before anything reaches the user.
pub fn reviewer(mode: RuntimeMode) -> &'static str {
    if mode == RuntimeMode::Auto { "auto_review" } else { "user" }
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

fn basename(file: &str) -> String {
    file.rsplit(['/', '\\']).find(|s| !s.is_empty()).unwrap_or(file).to_owned()
}

/// `clip`: at most `limit` characters, with a count of the rest.
fn clip(value: Option<String>, limit: usize) -> Option<String> {
    let value = value?;
    let count = value.chars().count();
    if count <= limit {
        return Some(value);
    }
    let head: String = value.chars().take(limit).collect();
    Some(format!("{head}\n… {} more characters", count - limit))
}

fn item_status(value: Option<&Value>, phase: Phase) -> ActivityStatus {
    match value.and_then(Value::as_str) {
        None if value.is_none() => {
            if phase == Phase::Completed {
                ActivityStatus::Completed
            } else {
                ActivityStatus::Running
            }
        }
        Some("completed") => ActivityStatus::Completed,
        Some("failed") => ActivityStatus::Failed,
        Some("declined") => ActivityStatus::Declined,
        _ => ActivityStatus::Running,
    }
}

fn file_changes(value: &[Value]) -> Vec<FileChange> {
    value
        .iter()
        .filter_map(|change| {
            let path = text(change, "path")?;
            let kind = change.get("kind").cloned().unwrap_or(Value::Null);
            let kind_name = text(&kind, "type");
            Some(FileChange {
                path,
                kind: match kind_name.as_deref() {
                    Some("add") => FileChangeKind::Add,
                    Some("delete") => FileChangeKind::Delete,
                    _ => FileChangeKind::Update,
                },
                moved_to: text(&kind, "move_path"),
                diff: clip(text(change, "diff"), 20_000),
            })
        })
        .collect()
}

/// `commandPaths`: the files a command looked at, from its parsed actions.
pub fn command_paths(actions: &[Value]) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for action in actions {
        let path = text(action, "path")
            .or_else(|| (action.get("type").and_then(Value::as_str) == Some("read")).then(|| text(action, "name")).flatten());
        if let Some(path) = path.filter(|p| !p.is_empty() && p != ".")
            && !paths.contains(&path)
        {
            paths.push(path);
        }
    }
    paths.truncate(12);
    paths
}

fn command_title(actions: &[Value], status: ActivityStatus) -> String {
    let running = status == ActivityStatus::Running;
    let kind = |a: &Value| a.get("type").and_then(Value::as_str).map(str::to_owned);
    if !actions.is_empty() && actions.iter().all(|a| kind(a).as_deref() == Some("read")) {
        let names: Vec<String> =
            actions.iter().map(|a| text(a, "name").unwrap_or_else(|| basename(&text(a, "path").unwrap_or_default()))).collect();
        let mut title =
            format!("{} {}", if running { "Reading" } else { "Read" }, names.iter().take(3).cloned().collect::<Vec<_>>().join(", "));
        if names.len() > 3 {
            title.push_str(&format!(" and {} more", names.len() - 3));
        }
        return title;
    }
    if actions.len() == 1 && kind(&actions[0]).as_deref() == Some("search") {
        let query = text(&actions[0], "query").map(|q| format!(" for “{q}”")).unwrap_or_default();
        return format!("{}{query}", if running { "Searching" } else { "Searched" });
    }
    if actions.len() == 1 && kind(&actions[0]).as_deref() == Some("listFiles") {
        return format!("{} {}", if running { "Listing" } else { "Listed" }, text(&actions[0], "path").unwrap_or_else(|| "files".into()));
    }
    if running { "Running command".into() } else { "Ran command".into() }
}

/// `normalizeItem`: a Codex item as a step or reply; `None` for kinds the chat doesn't show.
pub fn normalize_item(item: &Value, phase: Phase) -> Option<RuntimeItem> {
    let id = text(item, "id")?;
    let kind = text(item, "type")?;
    let status = item_status(item.get("status"), phase);
    let mut out = match kind.as_str() {
        "agentMessage" => {
            let mut out = RuntimeItem::new(id, None, ActivityStatus::Completed, "Assistant message");
            out.text = Some(text(item, "text").unwrap_or_default());
            out
        }
        "reasoning" => {
            let summary: Vec<String> =
                list(item, "summary").iter().filter_map(|s| s.as_str().map(str::to_owned)).filter(|s| !s.is_empty()).collect();
            let mut out = RuntimeItem::new(
                id,
                Some(ActivityKind::Reasoning),
                status,
                if status == ActivityStatus::Running { "Thinking" } else { "Thought" },
            );
            out.detail = Some(summary.join("\n\n")).filter(|s| !s.is_empty());
            out
        }
        "commandExecution" => {
            let actions = list(item, "commandActions");
            let mut out = RuntimeItem::new(id, Some(ActivityKind::Command), status, command_title(actions, status));
            out.detail = Some(text(item, "command").unwrap_or_default());
            out.output = clip(text(item, "aggregatedOutput"), 6000);
            out.exit_code = item.get("exitCode").and_then(Value::as_i64);
            let paths = command_paths(actions);
            out.paths = (!paths.is_empty()).then_some(paths);
            out
        }
        "fileChange" => {
            let files = file_changes(list(item, "changes"));
            let verb = match status {
                ActivityStatus::Running => "Editing",
                ActivityStatus::Declined => "Proposed edit to",
                _ => "Edited",
            };
            let title =
                if files.len() == 1 { format!("{verb} {}", basename(&files[0].path)) } else { format!("{verb} {} files", files.len()) };
            let mut out = RuntimeItem::new(id, Some(ActivityKind::FileChange), status, title);
            out.files = Some(files);
            out
        }
        "mcpToolCall" => {
            let mut out = RuntimeItem::new(
                id,
                Some(ActivityKind::Tool),
                status,
                format!(
                    "{} · {}",
                    text(item, "server").unwrap_or_else(|| "Tool".into()),
                    text(item, "tool").unwrap_or_else(|| "call".into())
                ),
            );
            out.detail = item.get("error").and_then(|e| text(e, "message"));
            out
        }
        "dynamicToolCall" => {
            let tool = text(item, "tool").unwrap_or_else(|| "Tool call".into());
            let output: Vec<String> = list(item, "contentItems").iter().filter_map(|e| text(e, "text")).filter(|t| !t.is_empty()).collect();
            let status = if item.get("success") == Some(&Value::Bool(false)) { ActivityStatus::Failed } else { status };
            let title = crate::tools::title(&tool, item.get("arguments").unwrap_or(&Value::Null), status == ActivityStatus::Running);
            let mut out = RuntimeItem::new(id, Some(ActivityKind::Tool), status, title);
            out.output = clip(Some(output.join("\n")).filter(|s| !s.is_empty()), 4000);
            out.paths = item.get("arguments").and_then(|a| text(a, "path")).map(|p| vec![p]);
            out.site = crate::tools::site(&tool, item.get("arguments").unwrap_or(&Value::Null));
            out
        }
        "webSearch" => {
            let mut out = RuntimeItem::new(
                id,
                Some(ActivityKind::WebSearch),
                status,
                if status == ActivityStatus::Running { "Searching the web" } else { "Searched the web" },
            );
            out.detail = text(item, "query");
            out
        }
        "plan" => {
            let mut out = RuntimeItem::new(id, Some(ActivityKind::Plan), ActivityStatus::Completed, "Plan");
            out.detail = Some(text(item, "text").unwrap_or_default());
            out
        }
        "imageView" => {
            let path = text(item, "path");
            let mut out = RuntimeItem::new(
                id,
                Some(ActivityKind::Tool),
                ActivityStatus::Completed,
                format!("Viewed {}", basename(path.as_deref().unwrap_or("image"))),
            );
            out.paths = path.map(|p| vec![p]);
            out
        }
        // A picture Codex made (0.166): its saved file as a chip, the prompt it used.
        "imageGeneration" => {
            let failed = item.get("failure").is_some_and(|f| !f.is_null());
            let status = if failed {
                ActivityStatus::Failed
            } else if phase == Phase::Completed {
                ActivityStatus::Completed
            } else {
                ActivityStatus::Running
            };
            let title = match status {
                ActivityStatus::Running => "Generating an image".to_owned(),
                ActivityStatus::Failed => "Couldn’t generate an image".to_owned(),
                _ => match text(item, "savedPath") {
                    Some(path) => format!("Generated {}", basename(&path)),
                    None => "Generated an image".to_owned(),
                },
            };
            let mut out = RuntimeItem::new(id, Some(ActivityKind::Tool), status, title);
            out.detail = text(item, "revisedPrompt").filter(|p| !p.trim().is_empty());
            out.paths = text(item, "savedPath").map(|p| vec![p]);
            out
        }
        "collabAgentToolCall" => {
            let agents = list(item, "receiverThreadIds").len().max(1);
            let running = status == ActivityStatus::Running;
            let some = |one: &str, many: &str| if agents == 1 { one.to_owned() } else { format!("{agents} {many}") };
            let title = match text(item, "tool").as_deref() {
                Some("spawnAgent") => format!("{} {}", if running { "Starting" } else { "Started" }, some("a subagent", "subagents")),
                Some("wait") => {
                    if running {
                        "Waiting for subagents".into()
                    } else {
                        "Waited for subagents".into()
                    }
                }
                Some("sendInput" | "sendMessage" | "followupTask") => {
                    format!("Sent {}", some("a subagent a message", "subagents a message"))
                }
                Some("closeAgent") => format!("Closed {}", some("a subagent", "subagents")),
                Some("interruptAgent") => format!("Stopped {}", some("a subagent", "subagents")),
                Some("resumeAgent") => format!("Resumed {}", some("a subagent", "subagents")),
                Some("listAgents") => "Listed subagents".into(),
                _ => "Coordinated subagents".into(),
            };
            let mut out = RuntimeItem::new(id, Some(ActivityKind::Tool), status, title);
            out.detail = text(item, "prompt").map(|p| p.lines().next().unwrap_or("").chars().take(200).collect());
            out.output = clip(text(item, "prompt"), 4000);
            out
        }
        "contextCompaction" => {
            let done = phase == Phase::Completed;
            RuntimeItem::new(
                id,
                Some(ActivityKind::Compaction),
                if done { ActivityStatus::Completed } else { ActivityStatus::Running },
                if done { "Context compacted" } else { "Compacting context" },
            )
        }
        _ => return None,
    };
    if out.kind.is_none() {
        out.status = ActivityStatus::Completed;
    }
    Some(out)
}

// ---- MCP elicitations (`elicitation.ts`) ----

fn persistence(value: &str) -> Option<ApprovalDecision> {
    let lower = value.to_lowercase();
    if lower.contains("session") {
        return Some(ApprovalDecision::AcceptForSession);
    }
    ["always", "permanent", "forever", "persistent"].iter().any(|w| lower.contains(w)).then_some(ApprovalDecision::AcceptAlways)
}

struct Field {
    kind: Value,
    title: Option<String>,
    description: Option<String>,
    default: Option<Value>,
    options: Vec<String>,
}

fn nonempty(value: &Value, key: &str) -> Option<String> {
    text(value, key).filter(|t| !t.trim().is_empty())
}

fn form(params: &Value) -> Option<(Vec<(String, Field)>, Vec<String>)> {
    let schema = params.get("requestedSchema").filter(|s| s.is_object())?;
    if text(params, "mode").as_deref() == Some("url") {
        return None;
    }
    let properties = schema.get("properties")?.as_object()?;
    let mut fields = Vec::new();
    for (key, raw) in properties {
        let options: Vec<String> = match raw.get("oneOf").and_then(Value::as_array) {
            Some(one_of) => one_of.iter().filter_map(|o| nonempty(o, "const")).collect(),
            None => raw
                .get("enum")
                .and_then(Value::as_array)
                .map(|e| e.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
                .unwrap_or_default(),
        };
        fields.push((
            key.clone(),
            Field {
                kind: raw.get("type").cloned().unwrap_or(Value::Null),
                title: nonempty(raw, "title"),
                description: nonempty(raw, "description"),
                default: raw.get("default").cloned(),
                options,
            },
        ));
    }
    let required = list(schema, "required").iter().filter_map(|v| v.as_str().map(str::to_owned)).collect();
    Some((fields, required))
}

fn persistence_field(key: &str, field: &Field) -> bool {
    persistence(key).is_some()
        || key.eq_ignore_ascii_case("persist")
        || field.title.as_deref().and_then(persistence).is_some()
        || field.description.as_deref().and_then(persistence).is_some()
}

/// `elicitationResponse`: the answer Codex expects for a decision.
pub fn elicitation_response(params: &Value, decision: ApprovalDecision) -> Value {
    match decision {
        ApprovalDecision::Decline => return json!({ "action": "decline" }),
        ApprovalDecision::Cancel => return json!({ "action": "cancel" }),
        _ => {}
    }
    if text(params, "mode").as_deref() == Some("url") {
        return json!({ "action": "decline" });
    }
    let persist = match decision {
        ApprovalDecision::AcceptForSession => Some("session"),
        ApprovalDecision::AcceptAlways => Some("always"),
        _ => None,
    };
    let fields = form(params);
    let mut content = serde_json::Map::new();
    if let Some((fields, required)) = &fields {
        for (key, field) in fields {
            let lower_once = |v: &str| {
                let l = v.to_lowercase();
                ["once", "accept", "approve", "allow"].iter().any(|w| l.contains(w)) && persistence(v).is_none()
            };
            let chosen = field.options.iter().find(|o| if persist.is_some() { persistence(o) == Some(decision) } else { lower_once(o) });
            if let Some(chosen) = chosen {
                content.insert(key.clone(), json!(chosen));
            } else if field.kind == "boolean" && persistence_field(key, field) {
                content.insert(key.clone(), json!(decision == ApprovalDecision::AcceptAlways));
            } else if let Some(default) = field.default.clone().filter(|d| !d.is_null()) {
                content.insert(key.clone(), default);
            }
        }
        if required.iter().any(|key| !content.contains_key(key)) {
            return json!({ "action": "decline" });
        }
    }
    let mut response = json!({ "action": "accept" });
    if let Some(persist) = persist {
        response["_meta"] = json!({ "persist": persist });
    }
    if fields.is_some() {
        response["content"] = Value::Object(content);
    }
    response
}

/// `describeElicitation`: who asks and which answers it accepts; `None`
/// for requests the user can't complete here (declined).
pub fn describe_elicitation(params: &Value) -> Option<(String, String, Vec<ApprovalDecision>)> {
    if elicitation_response(params, ApprovalDecision::Accept)["action"] != "accept" {
        return None;
    }
    let meta = params.get("_meta").cloned().unwrap_or(Value::Null);
    let target = meta.get("target").cloned().unwrap_or(Value::Null);
    let tool = meta.get("tool_params").cloned().unwrap_or(Value::Null);
    let message = nonempty(params, "message").unwrap_or_default();
    let from_message = message
        .strip_prefix("Allow ")
        .and_then(|rest| rest.strip_prefix("Codex to use ").or_else(|| rest.strip_prefix("ChatGPT to use ")))
        .and_then(|rest| rest.strip_suffix('?'))
        .map(str::to_owned);
    let app = nonempty(&meta, "app_name")
        .or_else(|| nonempty(&meta, "appName"))
        .or_else(|| nonempty(&meta, "app"))
        .or_else(|| nonempty(&target, "app"))
        .or_else(|| nonempty(&target, "name"))
        .or_else(|| nonempty(&tool, "app_name"))
        .or_else(|| nonempty(&tool, "app"))
        .or(from_message)
        .or_else(|| nonempty(&meta, "connector_name"))
        .or_else(|| nonempty(&meta, "connectorName"))
        .or_else(|| nonempty(params, "serverName"))
        .unwrap_or_else(|| "a tool".into());
    let mut offered = Vec::new();
    let persist: Vec<String> = match meta.get("persist") {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(items)) => items.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect(),
        _ => Vec::new(),
    };
    offered.extend(persist.iter().filter_map(|p| persistence(p)));
    if meta.get("allowPersistentApproval") == Some(&Value::Bool(true)) {
        offered.push(ApprovalDecision::AcceptAlways);
    }
    if let Some((fields, _)) = form(params) {
        for (key, field) in &fields {
            offered.extend(field.options.iter().filter_map(|o| persistence(o)));
            if field.kind == "boolean" && persistence_field(key, field) {
                offered.push(ApprovalDecision::AcceptAlways);
            }
        }
    }
    let mut choices = vec![ApprovalDecision::Decline];
    for choice in [ApprovalDecision::AcceptForSession, ApprovalDecision::AcceptAlways] {
        if offered.contains(&choice) && elicitation_response(params, choice)["action"] == "accept" {
            choices.push(choice);
        }
    }
    choices.push(ApprovalDecision::Accept);
    Some((app, message, choices))
}

// ---- the session ----

/// How a waiting request is answered.
enum Answer {
    /// Commands and file changes: `{decision}`; "always" means this chat.
    Legacy,
    Elicitation(Value),
    Permissions(Value),
    Question,
}

struct Waiting {
    rpc: Value,
    answer: Answer,
    /// The turn that asked (a subagent's own turn for its requests).
    turn: String,
}

struct State {
    thread: Option<String>,
    active_turn: Option<String>,
    /// File-change items of the turn under way, by id: their approval
    /// requests name only the item (other items aren't kept).
    items: HashMap<String, RuntimeItem>,
    waiting: HashMap<String, Waiting>,
    /// The chat's subagents (Codex threads whose parent is ours): each one's running turn.
    children: HashMap<String, Option<String>>,
    /// The app tools, offered as `dynamicTools`.
    app_tools: Tools,
    /// The account's rate limits as this session last saw them (merged; T3 c3f5e363e).
    rate_limits: Option<Value>,
    /// Why a hook stopped a turn, by turn (`hook/completed`, T3 `9b7208832`).
    hook_stops: HashMap<String, String>,
    /// A turn Codex ended at capacity, being continued (T3 `740de0e64`).
    retry: Option<Retry>,
    /// The continuation's turn as Codex starts it, shown as the one it continues.
    aliases: HashMap<String, String>,
    /// The last turn/start's settings, for a continuation.
    last_params: Option<Value>,
    /// The last error Codex reported at capacity, until its turn ends.
    overloaded: Option<String>,
    /// The thread's goal is active: Stop pauses it (T3 `cc0b86ddf`).
    goal_active: bool,
}

/// A capacity continuation: the chat's turn it continues, and how many tries.
struct Retry {
    turn: String,
    attempt: u32,
    /// Waiting for its turn/start (the next turn Codex starts is it).
    starting: bool,
    cancelled: bool,
}

/// Tries at most, as T3 (`CODEX_CAPACITY_MAX_RETRIES`).
const CAPACITY_RETRIES: u32 = 5;

/// The id prefix of a reply that is a picture Codex generated
/// (`ChatService` copies its file into the chat's image folder).
pub const GENERATED_IMAGE: &str = "generated-image:";

/// `codexErrorInfo`'s code: a string, or an object's first key (T3's `codexErrorInfoCode`).
fn error_code(info: &Value) -> Option<String> {
    match info {
        Value::String(code) => Some(code.clone()),
        Value::Object(map) => map.keys().next().cloned(),
        _ => None,
    }
}

/// Continues a turn Codex ended at capacity (T3's `retryCapacityFailure`):
/// after 2 s, 4 s, … (30 s at most) a turn with empty input and the last
/// settings, shown as the same turn, with a "Retrying" notice; `false`
/// once it has tried [`CAPACITY_RETRIES`] times, or after Stop.
fn continue_at_capacity(state: &Arc<Mutex<State>>, sink: &Sink, connection: &Connection, turn: &str, message: &str) -> bool {
    let (attempt, params) = {
        let mut guard = state.lock().unwrap();
        let attempt = match &guard.retry {
            Some(retry) if retry.turn == turn && retry.cancelled => return false,
            Some(retry) if retry.turn == turn => retry.attempt + 1,
            _ => 1,
        };
        let Some(mut params) = guard.last_params.clone() else { return false };
        if attempt > CAPACITY_RETRIES {
            return false;
        }
        params["threadId"] = json!(guard.thread.clone().unwrap_or_default());
        params["input"] = json!([]);
        guard.retry = Some(Retry { turn: turn.to_owned(), attempt, starting: false, cancelled: false });
        (attempt, params)
    };
    let delay = (2_000u64 << (attempt - 1)).min(30_000);
    sink(RuntimeEvent::Error {
        message: format!("{message} (attempt {attempt} of {CAPACITY_RETRIES}) in {} s", delay / 1000),
        will_retry: true,
    });
    let (state, connection, sink, turn) = (state.clone(), connection.clone(), sink.clone(), turn.to_owned());
    let _ = std::thread::Builder::new().name("codex-capacity-retry".into()).spawn(move || {
        std::thread::sleep(Duration::from_millis(delay));
        {
            let mut guard = state.lock().unwrap();
            match guard.retry.as_mut() {
                Some(retry) if retry.turn == turn && !retry.cancelled && retry.attempt == attempt => retry.starting = true,
                _ => return,
            }
        }
        if let Err(error) = connection.request("turn/start", params, REQUEST_LIMIT) {
            state.lock().unwrap().retry = None;
            sink(RuntimeEvent::TurnCompleted { turn, state: TurnState::Failed, error: Some(explain(error)), anchor: None });
        }
    });
    true
}

/// An auto-review's row: what was asked, and what the reviewer decided.
fn auto_review(params: &Value, done: bool) -> Option<RuntimeItem> {
    let id = format!("review:{}", text(params, "reviewId")?);
    let action = params.get("action").cloned().unwrap_or(Value::Null);
    let review = params.get("review").cloned().unwrap_or(Value::Null);
    let what = match text(&action, "type").as_deref() {
        Some("command") => {
            text(&action, "command").map(|c| format!("`{}`", c.chars().take(120).collect::<String>())).unwrap_or_else(|| "a command".into())
        }
        Some("execve") => text(&action, "program").map(|p| format!("`{p}`")).unwrap_or_else(|| "a command".into()),
        Some("writeStdin") => "input to a running command".into(),
        Some("applyPatch") => match list(&action, "files").len() {
            1 => format!("an edit to {}", basename(list(&action, "files")[0].as_str().unwrap_or("a file"))),
            n => format!("edits to {n} files"),
        },
        Some("networkAccess") => text(&action, "host").map(|h| format!("network access to {h}")).unwrap_or_else(|| "network access".into()),
        Some("mcpToolCall") => format!(
            "{} · {}",
            text(&action, "connectorName").or_else(|| text(&action, "server")).unwrap_or_else(|| "MCP".into()),
            text(&action, "toolTitle").or_else(|| text(&action, "toolName")).unwrap_or_else(|| "tool".into())
        ),
        Some("requestPermissions") => "more permissions".into(),
        _ => "a request".into(),
    };
    let (status, verb) = match (done, text(&review, "status").as_deref()) {
        (false, _) | (true, Some("inProgress")) => (ActivityStatus::Running, "Reviewing"),
        (true, Some("approved")) => (ActivityStatus::Completed, "Auto-review approved"),
        (true, Some("denied")) => (ActivityStatus::Declined, "Auto-review denied"),
        (true, Some("timedOut")) => (ActivityStatus::Failed, "Auto-review timed out on"),
        _ => (ActivityStatus::Failed, "Auto-review stopped on"),
    };
    let mut item = RuntimeItem::new(id, Some(ActivityKind::Tool), status, format!("{verb} {what}"));
    let risk = text(&review, "riskLevel").map(|r| format!("Risk: {r}."));
    item.detail = [risk, text(&review, "rationale")].into_iter().flatten().reduce(|a, b| format!("{a} {b}"));
    Some(item)
}

/// Codex's `ThreadGoal`.
fn goal_of(goal: &Value) -> Option<chat_model::goals::ThreadGoal> {
    Some(chat_model::goals::ThreadGoal {
        objective: text(goal, "objective")?,
        status: chat_model::goals::GoalStatus::from_codex(&text(goal, "status").unwrap_or_default()),
        tokens_used: goal.get("tokensUsed").and_then(Value::as_i64).unwrap_or(0),
        token_budget: goal.get("tokenBudget").and_then(Value::as_i64),
        time_used_seconds: goal.get("timeUsedSeconds").and_then(Value::as_i64).unwrap_or(0),
    })
}

/// A collab agent's state (`CollabAgentStatus`).
fn agent_status(status: &str) -> Option<SubagentStatus> {
    Some(match status {
        "pendingInit" => SubagentStatus::Pending,
        "running" => SubagentStatus::Running,
        "interrupted" | "shutdown" => SubagentStatus::Stopped,
        "completed" => SubagentStatus::Completed,
        "errored" => SubagentStatus::Failed,
        _ => return None,
    })
}

/// A `collabAgentToolCall` (T3's Codex subagents): agents it spawned, and
/// what it says of each agent's state.
fn collab_tasks(item: &Value, phase: Phase, sink: &Sink, state: &Mutex<State>) {
    let id = text(item, "id").unwrap_or_default();
    let receivers: Vec<String> = list(item, "receiverThreadIds").iter().filter_map(|r| r.as_str().map(str::to_owned)).collect();
    // The spawn starts its agents once; its completion only reports their states.
    let spawned = |receiver: &String| state.lock().unwrap().children.contains_key(receiver);
    if text(item, "tool").as_deref() == Some("spawnAgent") && (phase == Phase::Started || receivers.iter().any(|r| !spawned(r))) {
        let prompt = text(item, "prompt");
        let title = prompt
            .as_deref()
            .map(|p| p.lines().next().unwrap_or("").chars().take(80).collect::<String>())
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| "Subagent".into());
        for receiver in receivers.iter().filter(|r| phase == Phase::Started || !spawned(r)) {
            state.lock().unwrap().children.entry(receiver.clone()).or_insert(None);
            sink(RuntimeEvent::Task(TaskEvent::Started {
                task: receiver.clone(),
                tool_use: Some(id.clone()),
                kind: TaskKind::Agent,
                title: title.clone(),
                agent_type: None,
                prompt: prompt.clone(),
                model: text(item, "model"),
                background: true,
                depth: Some(1),
            }));
        }
    }
    if let Some(states) = item.get("agentsStates").and_then(Value::as_object) {
        for (agent, agent_state) in states {
            let Some(status) = text(agent_state, "status").and_then(|s| agent_status(&s)) else { continue };
            let message = text(agent_state, "message");
            if status.active() {
                sink(RuntimeEvent::Task(TaskEvent::Updated { task: agent.clone(), status: Some(status), background: None, title: None }));
                if message.is_some() {
                    sink(RuntimeEvent::Task(TaskEvent::Progress {
                        task: agent.clone(),
                        summary: message,
                        last_tool: None,
                        tool_uses: None,
                        tokens: None,
                    }));
                }
            } else {
                sink(RuntimeEvent::Task(TaskEvent::Finished {
                    task: agent.clone(),
                    status,
                    summary: message,
                    tool_uses: None,
                    tokens: None,
                }));
            }
        }
    }
}

/// A notification about one of the chat's subagents (its own Codex thread):
/// its runs and its conversation, for its chat.
fn child_notification(method: &str, params: &Value, child: &str, state: &Mutex<State>, sink: &Sink) {
    let wrap = |event: RuntimeEvent| RuntimeEvent::Child { task: child.to_owned(), event: Box::new(event) };
    match method {
        "turn/started" => {
            let turn = params.get("turn").and_then(|t| text(t, "id"));
            state.lock().unwrap().children.insert(child.to_owned(), turn);
            sink(RuntimeEvent::Task(TaskEvent::Updated {
                task: child.to_owned(),
                status: Some(SubagentStatus::Running),
                background: None,
                title: None,
            }));
        }
        "turn/completed" => {
            state.lock().unwrap().children.insert(child.to_owned(), None);
            let turn = params.get("turn").cloned().unwrap_or(Value::Null);
            let status = match turn.get("status").and_then(Value::as_str) {
                Some("failed") => SubagentStatus::Failed,
                Some("interrupted") => SubagentStatus::Stopped,
                _ => SubagentStatus::Completed,
            };
            let summary = turn.get("error").and_then(|e| text(e, "message"));
            sink(RuntimeEvent::Task(TaskEvent::Finished { task: child.to_owned(), status, summary, tool_uses: None, tokens: None }));
        }
        "item/started" | "item/completed" => {
            let phase = if method == "item/started" { Phase::Started } else { Phase::Completed };
            let Some(item) = params.get("item").and_then(|i| normalize_item(i, phase)) else { return };
            sink(wrap(RuntimeEvent::Item { phase, turn: String::new(), item }));
        }
        "item/agentMessage/delta" | "item/reasoning/summaryTextDelta" | "item/commandExecution/outputDelta" => {
            let (Some(item), Some(delta)) = (text(params, "itemId"), text(params, "delta")) else { return };
            if delta.is_empty() {
                return;
            }
            let stream = match method {
                "item/agentMessage/delta" => DeltaStream::AssistantText,
                "item/reasoning/summaryTextDelta" => DeltaStream::ReasoningSummary,
                _ => DeltaStream::CommandOutput,
            };
            sink(wrap(RuntimeEvent::Delta { turn: String::new(), item, stream, text: delta }));
        }
        _ => {}
    }
}

pub struct CodexSession {
    connection: Connection,
    process: Arc<Process>,
    state: Arc<Mutex<State>>,
    sink: Sink,
    pub info: SessionInfo,
    pub version: Option<String>,
}

fn initialize(connection: &Connection) -> Result<Value, String> {
    let result = connection
        .request("initialize", json!({ "clientInfo": { "name": "notolibra", "title": "Notolibra", "version": env!("CARGO_PKG_VERSION") }, "capabilities": { "experimentalApi": true } }), REQUEST_LIMIT)
        .map_err(|e| e.message)?;
    connection.notify("initialized", Value::Null).map_err(|e| e.message)?;
    Ok(result)
}

/// The CLI's version from `initialize.userAgent` (`codex_cli_rs/0.163.0 (…)`).
pub fn version_of(initialized: &Value) -> Option<String> {
    let agent = text(initialized, "userAgent")?;
    let after = agent.split_once('/')?.1;
    Some(after.split_whitespace().next()?.to_owned())
}

/// T3's words for Codex's per-thread writer lock (`CodexAdapterV2.ts`,
/// `CODEX_THREAD_IN_USE_MESSAGE`, `a445272c7`).
pub const THREAD_IN_USE: &str = "This conversation is open in another Codex client, such as the Codex app, the Codex CLI, or an IDE extension. Codex lets one client write to a conversation at a time. Quit that client, then send your message again.";

/// Codex's error in words for the chat: its writer lock explained.
fn explain(error: RpcError) -> String {
    if error.code == -32600 && error.message.contains("already has an active writer") { THREAD_IN_USE.to_owned() } else { error.message }
}

/// Codex refuses to resume or fork a thread archived elsewhere until it is
/// unarchived (T3 `9c8942480`, `ba962f2d2`).
fn archived(error: &RpcError) -> bool {
    let message = error.message.to_lowercase();
    (message.contains("session ") && message.contains(" is archived")) || message.contains("codex unarchive")
}

fn thread_missing(error: &RpcError) -> bool {
    let message = error.message.to_lowercase();
    message.contains("thread")
        && ["not found", "missing thread", "no such thread", "unknown thread", "does not exist", "no rollout found"]
            .iter()
            .any(|m| message.contains(m))
}

fn exit_reason(process: &Process) -> String {
    let code = process.exit_code().flatten();
    let detail = process.recent_errors.lock().unwrap().last().cloned();
    match (code, detail) {
        (_, Some(detail)) => format!("Codex stopped: {detail}"),
        (Some(code), None) => format!("Codex exited (code {code})."),
        (None, None) => "Codex stopped.".into(),
    }
}

impl CodexSession {
    /// Starts `codex app-server` and opens the chat's thread (start, resume or fork).
    pub fn start(launch: &Launch, spec: &SessionSpec, sink: Sink, tools: Tools) -> Result<CodexSession, String> {
        let cwd = Path::new(&spec.cwd);
        let spawned = process::spawn(launch, &["app-server"], cwd, &[], process::codex_stderr)?;
        let state = Arc::new(Mutex::new(State {
            thread: None,
            active_turn: None,
            items: HashMap::new(),
            waiting: HashMap::new(),
            children: HashMap::new(),
            app_tools: tools.clone(),
            rate_limits: None,
            hook_stops: HashMap::new(),
            retry: None,
            aliases: HashMap::new(),
            last_params: None,
            overloaded: None,
            goal_active: false,
        }));
        let process = spawned.process.clone();
        let reason_process = spawned.process.clone();
        let ended_sink = sink.clone();
        let handler_state = state.clone();
        let handler_sink = sink.clone();
        // The connection answers requests itself only for what needs no user.
        let connection_slot: Arc<Mutex<Option<Connection>>> = Arc::new(Mutex::new(None));
        let slot = connection_slot.clone();
        let connection = Connection::start(
            spawned.stdin,
            spawned.stdout,
            move |incoming| {
                let connection = slot.lock().unwrap().clone();
                handle(incoming, &handler_state, &handler_sink, connection.as_ref());
            },
            move |reason| ended_sink(RuntimeEvent::Exited { message: reason.to_owned() }),
            move || {
                // Give the process a moment to report its exit status.
                std::thread::sleep(Duration::from_millis(50));
                exit_reason(&reason_process)
            },
        );
        *connection_slot.lock().unwrap() = Some(connection.clone());
        let fail = |message: String| {
            connection.close();
            process.stop(Duration::from_millis(500));
            message
        };
        let initialized = initialize(&connection).map_err(fail)?;
        let version = version_of(&initialized);
        let mode = chat_model::models::effective_mode(spec.settings.mode, ProviderId::Codex, version.as_deref());
        let (approval, sandbox, _) = thread_config(mode);
        let mut start = json!({ "cwd": spec.cwd, "approvalPolicy": approval, "sandbox": sandbox, "approvalsReviewer": reviewer(mode), "developerInstructions": spec.instructions });
        if let Some(model) = &spec.settings.model {
            start["model"] = json!(model);
        }
        // Only a new thread takes tools; a resumed or forked one keeps its own.
        let mut fresh_start = start.clone();
        if let Some(dynamic) = tools.codex_dynamic_tools() {
            fresh_start["dynamicTools"] = dynamic;
        }
        let opened = |result: Result<Value, RpcError>, resumed: bool| -> Result<(SessionInfo, bool), RpcError> {
            let value = result?;
            let id = value
                .get("thread")
                .and_then(|t| text(t, "id"))
                .ok_or(RpcError { code: -32700, message: "Codex answered without a thread.".into() })?;
            Ok((SessionInfo { provider_thread_id: id, resumed, model: text(&value, "model") }, resumed))
        };
        let fresh = || opened(connection.request("thread/start", fresh_start.clone(), REQUEST_LIMIT), false);
        let result = if let Some(fork) = &spec.fork {
            let mut params = start.clone();
            params["threadId"] = json!(fork.provider_thread_id);
            params["lastTurnId"] = json!(fork.turn_id);
            params["excludeTurns"] = json!(true);
            let unarchive = || connection.request("thread/unarchive", json!({ "threadId": fork.provider_thread_id }), REQUEST_LIMIT);
            match opened(connection.request("thread/fork", params.clone(), REQUEST_LIMIT), true) {
                Err(error) if archived(&error) && unarchive().is_ok() => {
                    opened(connection.request("thread/fork", params, REQUEST_LIMIT), true)
                }
                other => other,
            }
        } else if let Some(resume) = &spec.resume {
            let mut params = start.clone();
            params["threadId"] = json!(resume);
            params["excludeTurns"] = json!(true);
            let unarchive = || connection.request("thread/unarchive", json!({ "threadId": resume }), REQUEST_LIMIT);
            match opened(connection.request("thread/resume", params.clone(), REQUEST_LIMIT), true) {
                Err(error) if thread_missing(&error) => fresh(),
                Err(error) if archived(&error) && unarchive().is_ok() => {
                    opened(connection.request("thread/resume", params, REQUEST_LIMIT), true)
                }
                other => other,
            }
        } else {
            fresh()
        };
        let (info, _) = result.map_err(|e| fail(explain(e)))?;
        {
            let mut state = state.lock().unwrap();
            state.thread = Some(info.provider_thread_id.clone());
        }
        // A resumed thread's goal, if it has one (a Codex without goals just says no).
        if info.resumed
            && let Ok(answer) =
                connection.request("thread/goal/get", json!({ "threadId": info.provider_thread_id }), Duration::from_secs(5))
            && let Some(goal) = answer.get("goal").and_then(goal_of)
        {
            sink(RuntimeEvent::Goal(Some(goal)));
        }
        Ok(CodexSession { connection, process, state, sink, info, version })
    }

    fn thread_id(&self) -> String {
        self.info.provider_thread_id.clone()
    }

    /// Runs one call; blocks for Codex's answer (milliseconds).
    pub fn call(&self, call: ProviderCall) -> EffectResult {
        match call {
            ProviderCall::SendTurn(input) => {
                let mut items = vec![json!({ "type": "text", "text": input.text, "text_elements": [] })];
                items.extend(input.images.iter().map(|path| json!({ "type": "localImage", "path": path })));
                self.start_turn(&input, items)
            }
            ProviderCall::Goal { call, input } => self.goal(call, input),
            ProviderCall::Steer(input) => {
                let Some(turn) = self.state.lock().unwrap().active_turn.clone() else { return EffectResult::Steered(Ok(false)) };
                let mut items = vec![json!({ "type": "text", "text": input.text, "text_elements": [] })];
                items.extend(input.images.iter().map(|path| json!({ "type": "localImage", "path": path })));
                match self.connection.request(
                    "turn/steer",
                    json!({ "threadId": self.thread_id(), "expectedTurnId": turn, "input": items }),
                    REQUEST_LIMIT,
                ) {
                    Ok(_) => EffectResult::Steered(Ok(true)),
                    // The turn ended before the message reached it: it goes out as the next one.
                    Err(error) if error.message.to_lowercase().contains("turn") => EffectResult::Steered(Ok(false)),
                    Err(error) => EffectResult::Steered(Err(error.message)),
                }
            }
            ProviderCall::Revert { before_turn } => EffectResult::Done(
                self.connection
                    .request("thread/revert", json!({ "threadId": self.thread_id(), "beforeTurnId": before_turn }), REQUEST_LIMIT)
                    .map(|_| ())
                    .map_err(|e| e.message),
            ),
            ProviderCall::Interrupt => {
                // Parked approvals are settled first so a pending card can't hold up the stop.
                self.settle_all(ApprovalDecision::Cancel);
                // A continuation waiting to start doesn't: the turn ends stopped.
                let waiting = {
                    let mut state = self.state.lock().unwrap();
                    let idle = state.active_turn.is_none();
                    match state.retry.as_mut() {
                        Some(retry) if !retry.cancelled && idle => {
                            retry.cancelled = true;
                            Some(retry.turn.clone())
                        }
                        _ => None,
                    }
                };
                // A goal at work pauses, or Codex would start its next turn by itself (T3 `cc0b86ddf`).
                if std::mem::take(&mut self.state.lock().unwrap().goal_active) {
                    let _ = self.set_goal(json!({ "status": "paused" }));
                }
                if let Some(turn) = waiting {
                    (self.sink)(RuntimeEvent::TurnCompleted { turn, state: TurnState::Interrupted, error: None, anchor: None });
                    return EffectResult::Done(Ok(()));
                }
                let active = self.state.lock().unwrap().active_turn.clone();
                match active {
                    Some(turn) => EffectResult::Done(
                        self.connection
                            .request("turn/interrupt", json!({ "threadId": self.thread_id(), "turnId": turn }), REQUEST_LIMIT)
                            .map(|_| ())
                            .map_err(|e| e.message),
                    ),
                    None => EffectResult::Done(Ok(())),
                }
            }
            ProviderCall::Respond { request, decision, answers } => EffectResult::Responded(self.respond(&request, decision, answers)),
            ProviderCall::Compact => EffectResult::Done(
                self.connection
                    .request("thread/compact/start", json!({ "threadId": self.thread_id() }), REQUEST_LIMIT)
                    .map(|_| ())
                    .map_err(|e| e.message),
            ),
            // Codex reads permissions and the model with each turn.
            ProviderCall::SetMode(_) | ProviderCall::SetModel(_) => EffectResult::Done(Ok(())),
            // A subagent is a thread of its own: its running turn is interrupted.
            ProviderCall::StopTask { task } => {
                let turn = self.state.lock().unwrap().children.get(&task).cloned().flatten();
                match turn {
                    Some(turn) => EffectResult::Done(
                        self.connection
                            .request("turn/interrupt", json!({ "threadId": task, "turnId": turn }), REQUEST_LIMIT)
                            .map(|_| ())
                            .map_err(|e| e.message),
                    ),
                    None => EffectResult::Done(Ok(())),
                }
            }
        }
    }

    /// `turn/start` with `input`'s settings and these items.
    fn start_turn(&self, input: &TurnInput, items: Vec<Value>) -> EffectResult {
        let mode = chat_model::models::effective_mode(input.mode, ProviderId::Codex, self.version.as_deref());
        let (approval, _, sandbox) = thread_config(mode);
        let mut params = json!({ "threadId": self.thread_id(), "input": items, "approvalPolicy": approval, "approvalsReviewer": reviewer(mode), "sandboxPolicy": sandbox });
        if let Some(model) = &input.model {
            params["model"] = json!(model);
        }
        if let Some(effort) = &input.effort {
            params["effort"] = json!(effort);
        }
        // Our message id: a turn/start sent twice is one turn (new in Codex 0.166).
        if let Some(client) = input.client_id.clone().filter(|_| chat_model::models::version_at_least(self.version.as_deref(), "0.166.0")) {
            params["clientUserMessageId"] = json!(client);
        }
        {
            let mut state = self.state.lock().unwrap();
            let mut kept = params.clone();
            if let Some(kept) = kept.as_object_mut() {
                kept.remove("input");
                kept.remove("clientUserMessageId");
            }
            state.last_params = Some(kept);
            // A message of yours ends any continuation still waiting.
            state.retry = None;
        }
        match self.connection.request("turn/start", params, REQUEST_LIMIT) {
            Ok(value) => match value.get("turn").and_then(|t| text(t, "id")) {
                Some(id) => {
                    // A follow-up can queue behind a running turn; interrupt targets the running one.
                    self.state.lock().unwrap().active_turn.get_or_insert(id.clone());
                    EffectResult::Turn(Ok(id))
                }
                None => EffectResult::Turn(Err("Codex started a turn without an id.".into())),
            },
            Err(error) => EffectResult::Turn(Err(explain(error))),
        }
    }

    fn set_goal(&self, params: Value) -> Result<Option<chat_model::goals::ThreadGoal>, String> {
        let mut params = params;
        params["threadId"] = json!(self.thread_id());
        let answer = self.connection.request("thread/goal/set", params, REQUEST_LIMIT).map_err(explain)?;
        let goal = answer.get("goal").and_then(goal_of);
        self.state.lock().unwrap().goal_active = goal.as_ref().is_some_and(|g| g.status == chat_model::goals::GoalStatus::Active);
        (self.sink)(RuntimeEvent::Goal(goal.clone()));
        Ok(goal)
    }

    /// A `/goal` command (T3's `runGoalCommand`): setting one keeps it paused
    /// until its first turn has started, with this message's settings (a turn
    /// Codex starts by itself reuses the last turn's), then makes it active.
    fn goal(&self, call: chat_model::goals::GoalCall, input: Option<TurnInput>) -> EffectResult {
        use chat_model::goals::GoalCall;
        let thread = json!({ "threadId": self.thread_id() });
        let current = match self.connection.request("thread/goal/get", thread.clone(), REQUEST_LIMIT) {
            Ok(answer) => answer.get("goal").and_then(goal_of),
            Err(error) => {
                let message = explain(error);
                return if input.is_some() { EffectResult::Turn(Err(message)) } else { EffectResult::Done(Err(message)) };
            }
        };
        (self.sink)(RuntimeEvent::Goal(current.clone()));
        let notice = |text: String| (self.sink)(RuntimeEvent::Warning { message: text });
        let done = |result: Result<(), String>| EffectResult::Done(result);
        match (call, input) {
            (GoalCall::Show, _) => {
                notice(current.as_ref().map_or("No goal is set.".to_owned(), chat_model::goals::ThreadGoal::describe));
                done(Ok(()))
            }
            (GoalCall::Clear, _) => {
                let result = self.connection.request("thread/goal/clear", thread, REQUEST_LIMIT).map_err(explain);
                if let Ok(answer) = &result {
                    (self.sink)(RuntimeEvent::Goal(None));
                    if answer.get("cleared") == Some(&Value::Bool(false)) {
                        notice("No goal is set.".into());
                    }
                }
                done(result.map(|_| ()))
            }
            (GoalCall::Pause, _) if current.is_none() => {
                notice("No goal is set.".into());
                done(Ok(()))
            }
            (GoalCall::Pause, _) => done(self.set_goal(json!({ "status": "paused" })).map(|_| ())),
            (GoalCall::Set(objective), Some(input)) => {
                if current.is_some()
                    && let Err(error) = self.connection.request("thread/goal/clear", thread, REQUEST_LIMIT)
                {
                    return EffectResult::Turn(Err(explain(error)));
                }
                if let Err(error) = self.set_goal(json!({ "objective": objective, "status": "paused" })) {
                    return EffectResult::Turn(Err(error));
                }
                // A bare objective reads like a statement, so the model would echo it back.
                let items =
                    vec![json!({ "type": "text", "text": format!("Start working toward this goal: {objective}"), "text_elements": [] })];
                let started = self.start_turn(&input, items);
                if matches!(started, EffectResult::Turn(Ok(_))) {
                    let _ = self.set_goal(json!({ "status": "active" }));
                }
                started
            }
            (GoalCall::Resume, Some(input)) => {
                if current.is_none() {
                    return EffectResult::Turn(Err("No goal is set.".into()));
                }
                let started = self.start_turn(&input, Vec::new());
                if matches!(started, EffectResult::Turn(Ok(_))) {
                    let _ = self.set_goal(json!({ "status": "active" }));
                }
                started
            }
            (GoalCall::Set(_) | GoalCall::Resume, None) => done(Err("A goal turn needs its settings.".into())),
        }
    }

    fn respond(&self, request: &str, decision: ApprovalDecision, answers: Option<QuestionAnswers>) -> bool {
        let Some(waiting) = self.state.lock().unwrap().waiting.remove(request) else { return false };
        let result = match &waiting.answer {
            Answer::Legacy => {
                json!({ "decision": if decision == ApprovalDecision::AcceptAlways { "acceptForSession" } else { decision_name(decision) } })
            }
            Answer::Elicitation(params) => elicitation_response(params, decision),
            Answer::Permissions(permissions) => match decision {
                ApprovalDecision::Accept => json!({ "permissions": permissions }),
                ApprovalDecision::AcceptForSession | ApprovalDecision::AcceptAlways => {
                    json!({ "permissions": permissions, "scope": "session" })
                }
                _ => json!({ "permissions": {} }),
            },
            Answer::Question => {
                let answers = if decision == ApprovalDecision::Accept { answers.unwrap_or_default() } else { Default::default() };
                let map: serde_json::Map<String, Value> =
                    answers.into_iter().map(|(id, values)| (id, json!({ "answers": values }))).collect();
                json!({ "answers": map })
            }
        };
        self.connection.respond(&waiting.rpc, Ok(result));
        (self.sink)(RuntimeEvent::RequestResolved { request: request.to_owned(), decision });
        true
    }

    fn settle_all(&self, decision: ApprovalDecision) {
        let ids: Vec<String> = self.state.lock().unwrap().waiting.keys().cloned().collect();
        for id in ids {
            self.respond(&id, decision, None);
        }
    }

    /// Closes stdin and stops the process group. The last thing a session's owner does.
    pub fn shutdown(self, grace: Duration) {
        self.settle_all(ApprovalDecision::Cancel);
        self.connection.close();
        self.process.stop(grace);
    }
}

fn decision_name(decision: ApprovalDecision) -> &'static str {
    match decision {
        ApprovalDecision::Accept => "accept",
        ApprovalDecision::AcceptForSession => "acceptForSession",
        ApprovalDecision::AcceptAlways => "acceptAlways",
        ApprovalDecision::Decline => "decline",
        ApprovalDecision::Cancel => "cancel",
    }
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Notifications become events; server requests become waiting requests
/// (or are answered at once). Runs on the reader thread.
fn handle(incoming: Incoming, state: &Arc<Mutex<State>>, sink: &Sink, connection: Option<&Connection>) {
    match incoming {
        Incoming::Notification { method, params } => {
            // Codex settled a request itself (its turn ended, a non-blocking
            // question, Auto's reviewer, a subagent's turn): the card goes and
            // its slot is freed (T3 `13c7de296`), whichever thread asked.
            if method == "serverRequest/resolved" {
                let Some(rpc) = params.get("requestId").cloned() else { return };
                let request = {
                    let mut state = state.lock().unwrap();
                    let found = state.waiting.iter().find(|(_, w)| w.rpc == rpc).map(|(id, _)| id.clone());
                    found.inspect(|id| {
                        state.waiting.remove(id);
                    })
                };
                if let Some(connection) = connection {
                    connection.release(&rpc);
                }
                if let Some(request) = request {
                    sink(RuntimeEvent::RequestResolved { request, decision: ApprovalDecision::Cancel });
                }
                return;
            }
            let (ours, child) = {
                let mut state = state.lock().unwrap();
                let thread = params.get("threadId").and_then(Value::as_str).map(str::to_owned);
                // A subagent's thread announces its parent as it starts.
                if method == "thread/started"
                    && let Some(started) = params.get("thread")
                    && let (Some(id), Some(parent)) = (text(started, "id"), text(started, "parentThreadId"))
                    && state.thread.as_deref() == Some(parent.as_str())
                {
                    state.children.entry(id.clone()).or_insert(None);
                    let title = text(started, "agentNickname").or_else(|| text(started, "agentRole"));
                    drop(state);
                    if let Some(title) = title {
                        sink(RuntimeEvent::Task(TaskEvent::Updated { task: id, status: None, background: None, title: Some(title) }));
                    }
                    return;
                }
                match (&state.thread, thread) {
                    (Some(current), Some(thread)) if *current == thread => (true, None),
                    (Some(_), Some(thread)) if state.children.contains_key(&thread) => (false, Some(thread)),
                    (Some(_), Some(_)) => (false, None),
                    _ => (true, None),
                }
            };
            if let Some(child) = child {
                return child_notification(&method, &params, &child, state, sink);
            }
            if !ours {
                return;
            }
            // A capacity continuation's turn reads as the turn it continues.
            let shown = |id: String| state.lock().unwrap().aliases.get(&id).cloned().unwrap_or(id);
            let turn = shown(text(&params, "turnId").unwrap_or_default());
            match method.as_str() {
                "turn/started" => {
                    let Some(id) = params.get("turn").and_then(|t| text(t, "id")) else { return };
                    let continued = {
                        let mut state = state.lock().unwrap();
                        state.active_turn = Some(id.clone());
                        match state.retry.as_mut().filter(|r| r.starting) {
                            Some(retry) => {
                                retry.starting = false;
                                let shown = retry.turn.clone();
                                state.aliases.insert(id.clone(), shown);
                                true
                            }
                            None => false,
                        }
                    };
                    if !continued {
                        sink(RuntimeEvent::TurnStarted { turn: id });
                    }
                }
                "turn/completed" => {
                    let turn = params.get("turn").cloned().unwrap_or(Value::Null);
                    let native = text(&turn, "id").unwrap_or_default();
                    let id = shown(native.clone());
                    // Requests of the turn still waiting are over with it: their cards go.
                    let settled: Vec<(String, Value)> = {
                        let mut state = state.lock().unwrap();
                        if state.active_turn.as_deref() == Some(native.as_str()) {
                            state.active_turn = None;
                        }
                        state.items.clear();
                        let ids: Vec<String> =
                            state.waiting.iter().filter(|(_, w)| w.turn == id).map(|(request, _)| request.clone()).collect();
                        ids.into_iter().filter_map(|request| state.waiting.remove(&request).map(|w| (request, w.rpc))).collect()
                    };
                    for (request, rpc) in settled {
                        if let Some(connection) = connection {
                            connection.release(&rpc);
                        }
                        sink(RuntimeEvent::RequestResolved { request, decision: ApprovalDecision::Cancel });
                    }
                    let outcome = match turn.get("status").and_then(Value::as_str) {
                        Some("failed") => TurnState::Failed,
                        Some("interrupted") => TurnState::Interrupted,
                        _ => TurnState::Completed,
                    };
                    let mut error = turn.get("error").and_then(|e| text(e, "message"));
                    // Codex ended it at capacity: continue it, with empty input, a few times (T3 `740de0e64`).
                    let code = turn.get("error").and_then(|e| e.get("codexErrorInfo")).and_then(error_code);
                    let overloaded = state.lock().unwrap().overloaded.take();
                    if outcome == TurnState::Failed
                        && (code.as_deref() == Some("serverOverloaded") || (code.is_none() && overloaded.is_some()))
                    {
                        let message = error.clone().or(overloaded).unwrap_or_else(|| "Selected model is at capacity.".into());
                        if let Some(connection) = connection
                            && continue_at_capacity(state, sink, connection, &id, &message)
                        {
                            return;
                        }
                        state.lock().unwrap().retry = None;
                        error = Some(message);
                    } else if let Some(message) = overloaded {
                        // Not a turn that ended at capacity after all: the error shows as it was.
                        sink(RuntimeEvent::Error { message, will_retry: false });
                    }
                    if state.lock().unwrap().retry.as_ref().is_some_and(|r| r.turn == id) {
                        state.lock().unwrap().retry = None;
                    }
                    // A hook that stopped the turn says why.
                    if let Some(reason) = state.lock().unwrap().hook_stops.remove(&id)
                        && outcome == TurnState::Interrupted
                    {
                        sink(RuntimeEvent::Warning { message: format!("Stopped by the {reason}") });
                        error = Some(reason);
                    }
                    // A turn that failed on a usage limit (its error says so too).
                    if outcome == TurnState::Failed
                        && let Some(failure) = turn.get("error").filter(|e| crate::limits::codex_limit_error(e))
                    {
                        let resets_at = crate::limits::codex_resets_at(state.lock().unwrap().rate_limits.as_ref());
                        let message = text(failure, "message").unwrap_or_else(|| "Codex’s usage limit was reached.".into());
                        sink(RuntimeEvent::LimitReached { resets_at, message });
                    }
                    sink(RuntimeEvent::TurnCompleted { turn: id, state: outcome, error, anchor: None });
                }
                "item/started" | "item/completed" => {
                    let phase = if method == "item/started" { Phase::Started } else { Phase::Completed };
                    let raw = params.get("item").cloned().unwrap_or(Value::Null);
                    let Some(item) = normalize_item(&raw, phase) else { return };
                    // Only file changes are read back (by their approvals); the rest isn't kept.
                    if item.files.is_some() {
                        state.lock().unwrap().items.insert(item.id.clone(), item.clone());
                    }
                    sink(RuntimeEvent::Item { phase, turn: turn.clone(), item });
                    // A picture Codex made shows in the reply too, as a reply's
                    // pictures do (the service keeps it with the chat first).
                    if phase == Phase::Completed
                        && text(&raw, "type").as_deref() == Some("imageGeneration")
                        && raw.get("failure").is_none_or(Value::is_null)
                        && let (Some(id), Some(path)) = (text(&raw, "id"), text(&raw, "savedPath"))
                    {
                        let alt: String = text(&raw, "revisedPrompt")
                            .unwrap_or_else(|| "Generated image".into())
                            .chars()
                            .filter(|c| !matches!(c, '[' | ']' | '\n' | '\r'))
                            .take(120)
                            .collect();
                        let mut picture =
                            RuntimeItem::new(format!("{GENERATED_IMAGE}{id}"), None, ActivityStatus::Completed, "Assistant message");
                        picture.text = Some(format!("![{}](<{path}>)", alt.trim()));
                        sink(RuntimeEvent::Item { phase, turn: turn.clone(), item: picture });
                    }
                    if text(&raw, "type").as_deref() == Some("collabAgentToolCall") {
                        collab_tasks(&raw, phase, sink, state);
                    }
                }
                "item/agentMessage/delta" | "item/reasoning/summaryTextDelta" | "item/commandExecution/outputDelta" => {
                    let (Some(item), Some(delta)) = (text(&params, "itemId"), text(&params, "delta")) else { return };
                    if delta.is_empty() {
                        return;
                    }
                    let stream = match method.as_str() {
                        "item/agentMessage/delta" => DeltaStream::AssistantText,
                        "item/reasoning/summaryTextDelta" => DeltaStream::ReasoningSummary,
                        _ => DeltaStream::CommandOutput,
                    };
                    sink(RuntimeEvent::Delta { turn, item, stream, text: delta });
                }
                "thread/tokenUsage/updated" => {
                    let usage = params.get("tokenUsage").cloned().unwrap_or(Value::Null);
                    let used = usage.get("last").and_then(|l| l.get("totalTokens")).and_then(Value::as_i64).unwrap_or(0);
                    if used <= 0 {
                        return;
                    }
                    let total = usage.get("total").and_then(|t| t.get("totalTokens")).and_then(Value::as_i64).filter(|t| *t > used);
                    let max = usage.get("modelContextWindow").and_then(Value::as_i64).filter(|m| *m > 0);
                    sink(RuntimeEvent::Usage { used, max, total });
                }
                "error" => {
                    let Some(message) = params.get("error").and_then(|e| text(e, "message")) else { return };
                    let will_retry = params.get("willRetry") == Some(&Value::Bool(true));
                    let error = params.get("error").cloned().unwrap_or(Value::Null);
                    // At capacity: the turn's end decides whether it is continued.
                    if !will_retry && error.get("codexErrorInfo").and_then(error_code).as_deref() == Some("serverOverloaded") {
                        state.lock().unwrap().overloaded = Some(message);
                        return;
                    }
                    if !will_retry && crate::limits::codex_limit_error(&error) {
                        let resets_at = crate::limits::codex_resets_at(state.lock().unwrap().rate_limits.as_ref());
                        let message = text(&error, "additionalDetails").filter(|d| !d.trim().is_empty()).unwrap_or(message);
                        sink(RuntimeEvent::LimitReached { resets_at, message });
                        return;
                    }
                    sink(RuntimeEvent::Error { message, will_retry });
                }
                // Notices for the chat: Codex's warnings, a config problem, a
                // deprecation, Auto's reviewer, a turn moved to another model.
                "warning" | "guardianWarning" => {
                    if let Some(message) = text(&params, "message").filter(|m| !m.trim().is_empty()) {
                        sink(RuntimeEvent::Warning { message });
                    }
                }
                "configWarning" | "deprecationNotice" => {
                    let Some(summary) = text(&params, "summary").filter(|m| !m.trim().is_empty()) else { return };
                    let message = match text(&params, "details").filter(|d| !d.trim().is_empty()) {
                        Some(details) => format!("{summary} {details}"),
                        None => summary,
                    };
                    sink(RuntimeEvent::Warning { message: format!("Codex: {message}") });
                }
                // Auto's reviewer deciding a request (`item/autoApprovalReview/*`): a work row each.
                "item/autoApprovalReview/started" | "item/autoApprovalReview/completed" => {
                    if let Some(item) = auto_review(&params, method == "item/autoApprovalReview/completed") {
                        let phase = if method.ends_with("completed") { Phase::Completed } else { Phase::Started };
                        sink(RuntimeEvent::Item { phase, turn, item });
                    }
                }
                // The goal as it moves (progress, paused, complete), or gone.
                "thread/goal/updated" => {
                    let goal = params.get("goal").and_then(goal_of);
                    state.lock().unwrap().goal_active = goal.as_ref().is_some_and(|g| g.status == chat_model::goals::GoalStatus::Active);
                    sink(RuntimeEvent::Goal(goal));
                }
                "thread/goal/cleared" => {
                    state.lock().unwrap().goal_active = false;
                    sink(RuntimeEvent::Goal(None));
                }
                "hook/completed" => {
                    let run = params.get("run").cloned().unwrap_or(Value::Null);
                    let Some(turn) = text(&params, "turnId").filter(|_| text(&run, "status").as_deref() == Some("stopped")) else { return };
                    let reason: Vec<String> = list(&run, "entries")
                        .iter()
                        .filter(|e| text(e, "kind").as_deref() == Some("stop"))
                        .filter_map(|e| text(e, "text"))
                        .map(|t| t.trim().to_owned())
                        .filter(|t| !t.is_empty())
                        .collect();
                    if reason.is_empty() {
                        return;
                    }
                    let event = text(&run, "eventName").unwrap_or_else(|| "a".into());
                    let source = text(&run, "source").filter(|s| s != "unknown").map(|s| format!(" ({s})")).unwrap_or_default();
                    state.lock().unwrap().hook_stops.insert(turn, format!("{event} hook{source}: {}", reason.join("\n")));
                }
                // The turn's task list, live (T3's `todo_list` row): one row per turn, updated.
                "turn/plan/updated" => {
                    let Some(turn) = text(&params, "turnId") else { return };
                    let steps: Vec<chat_model::plan::PlanStep> = list(&params, "plan")
                        .iter()
                        .enumerate()
                        .map(|(index, step)| chat_model::plan::PlanStep {
                            text: text(step, "step").filter(|s| !s.trim().is_empty()).unwrap_or_else(|| format!("Step {}", index + 1)),
                            status: match text(step, "status").as_deref() {
                                Some("completed") => chat_model::plan::StepStatus::Completed,
                                Some("inProgress") => chat_model::plan::StepStatus::Running,
                                _ => chat_model::plan::StepStatus::Pending,
                            },
                        })
                        .collect();
                    let mut item = RuntimeItem::new(
                        format!("turn-plan:{turn}"),
                        Some(ActivityKind::Plan),
                        ActivityStatus::Completed,
                        chat_model::plan::title(&steps),
                    );
                    item.detail = Some(chat_model::plan::checklist(&steps, text(&params, "explanation").as_deref()));
                    sink(RuntimeEvent::Item { phase: Phase::Completed, turn, item });
                }
                // An MCP server that failed to start: say which, and why.
                "mcpServer/startupStatus/updated" => {
                    if text(&params, "status").as_deref() != Some("failed") {
                        return;
                    }
                    let name = text(&params, "name").unwrap_or_else(|| "an MCP server".into());
                    let why = match text(&params, "failureReason").as_deref() {
                        Some("reauthenticationRequired") => ": it needs you to sign in again".to_owned(),
                        _ => text(&params, "error").filter(|e| !e.trim().is_empty()).map(|e| format!(": {e}")).unwrap_or_default(),
                    };
                    sink(RuntimeEvent::Warning { message: format!("Codex couldn’t start the MCP server “{name}”{why}.") });
                }
                "model/rerouted" => {
                    let (Some(from), Some(to)) = (text(&params, "fromModel"), text(&params, "toModel")) else { return };
                    let why = match text(&params, "reason").as_deref() {
                        Some("highRiskCyberActivity") => " because the request looked like high-risk security work",
                        _ => "",
                    };
                    sink(RuntimeEvent::Warning { message: format!("Codex answered this with {to} instead of {from}{why}.") });
                }
                // Live limits (T3's `account/rateLimits/updated` handler).
                "account/rateLimits/updated" => {
                    let update = params.get("rateLimits").cloned().unwrap_or(Value::Null);
                    let report = {
                        let mut state = state.lock().unwrap();
                        let previous = state.rate_limits.take();
                        let merged = crate::limits::codex_merge(previous.as_ref(), &update);
                        let report = crate::limits::codex_report(&merged, previous.as_ref());
                        state.rate_limits = Some(merged);
                        report
                    };
                    if let Some(report) = report {
                        sink(RuntimeEvent::Limits(report));
                    }
                }
                _ => {}
            }
        }
        Incoming::Request { id, method, params } => {
            let Some(connection) = connection else { return };
            let turn = text(&params, "turnId").unwrap_or_default();
            let reason = text(&params, "reason");
            let wait = |request: PendingRequest, answer: Answer| {
                state
                    .lock()
                    .unwrap()
                    .waiting
                    .insert(request.request_id.clone(), Waiting { rpc: id.clone(), answer, turn: request.turn_id.clone() });
                sink(RuntimeEvent::RequestOpened(request));
            };
            match method.as_str() {
                "item/commandExecution/requestApproval" => {
                    let mut request = PendingRequest::new(new_id(), turn, ApprovalKind::Command);
                    request.item = text(&params, "itemId");
                    request.command = text(&params, "command");
                    request.cwd = text(&params, "cwd");
                    request.reason = reason;
                    wait(request, Answer::Legacy);
                }
                "item/fileChange/requestApproval" => {
                    // Paths arrive on the file-change item, not on the approval request.
                    let files =
                        text(&params, "itemId").and_then(|item| state.lock().unwrap().items.get(&item).and_then(|i| i.files.clone()));
                    let mut request = PendingRequest::new(new_id(), turn, ApprovalKind::FileChange);
                    request.item = text(&params, "itemId");
                    request.files = files;
                    request.reason = reason;
                    wait(request, Answer::Legacy);
                }
                "mcpServer/elicitation/request" => match describe_elicitation(&params) {
                    None => connection.respond(&id, Ok(json!({ "action": "decline" }))),
                    Some((app, message, choices)) => {
                        let active = if turn.is_empty() { state.lock().unwrap().active_turn.clone().unwrap_or_default() } else { turn };
                        let mut request = PendingRequest::new(new_id(), active, ApprovalKind::App);
                        request.app = Some(app);
                        request.message = Some(message);
                        request.choices = Some(choices);
                        wait(request, Answer::Elicitation(params.clone()));
                    }
                },
                "item/permissions/requestApproval" => {
                    let permissions = params.get("permissions").cloned().unwrap_or(json!({}));
                    let mut request = PendingRequest::new(new_id(), turn, ApprovalKind::Permissions);
                    request.permissions = clip(serde_json::to_string_pretty(&permissions).ok(), 1500);
                    request.reason = reason;
                    request.choices = Some(vec![ApprovalDecision::Decline, ApprovalDecision::AcceptForSession, ApprovalDecision::Accept]);
                    wait(request, Answer::Permissions(permissions));
                }
                "item/tool/requestUserInput" => {
                    let questions: Vec<ChatQuestion> = list(&params, "questions")
                        .iter()
                        .filter_map(|q| {
                            let (id, asked) = (text(q, "id")?, text(q, "question")?);
                            let options: Vec<QuestionOption> = list(q, "options")
                                .iter()
                                .filter_map(|o| Some(QuestionOption { label: text(o, "label")?, description: text(o, "description") }))
                                .collect();
                            Some(ChatQuestion {
                                id,
                                header: text(q, "header").unwrap_or_default(),
                                question: asked,
                                other: q.get("isOther") == Some(&Value::Bool(true)) || options.is_empty(),
                                options,
                                multi_select: false,
                                secret: (q.get("isSecret") == Some(&Value::Bool(true))).then_some(true),
                            })
                        })
                        .collect();
                    if questions.is_empty() {
                        connection.respond(&id, Ok(json!({ "answers": {} })));
                    } else {
                        let mut request = PendingRequest::new(new_id(), turn, ApprovalKind::Question);
                        request.questions = Some(questions);
                        wait(request, Answer::Question);
                    }
                }
                // An app tool answers later, from the app; the reader goes on.
                "item/tool/call" => {
                    let tools = state.lock().unwrap().app_tools.clone();
                    let tool = text(&params, "tool").unwrap_or_default();
                    let namespace = text(&params, "namespace");
                    if !(namespace.as_deref().is_none_or(|n| n == chat_model::instructions::TOOL_NAMESPACE) && tools.offers(&tool)) {
                        return connection.respond(
                            &id,
                            Err(RpcError {
                                code: -32601,
                                message: format!("Method not found: {}", namespace.map_or(tool.clone(), |n| format!("{n}.{tool}"))),
                            }),
                        );
                    }
                    let connection = connection.clone();
                    let args = params.get("arguments").cloned().filter(Value::is_object).unwrap_or(json!({}));
                    tools.call(&tool, args, crate::tools::ToolReply::new(move |result| connection.respond(&id, Ok(result.codex()))));
                }
                _ => connection.respond(&id, Err(RpcError { code: -32601, message: format!("Method not found: {method}") })),
            }
        }
    }
}

/// A short-lived connection for status and the model catalog (`probeCodex`).
pub fn probe(launch: &Launch, cwd: &Path) -> ProviderStatus {
    let failed = |state, message: String| ProviderStatus::failed(state, Some(message));
    let spawned = match process::spawn(launch, &["app-server"], cwd, &[], process::codex_stderr) {
        Ok(spawned) => spawned,
        Err(message) => return failed(ProviderState::Missing, message),
    };
    let process = spawned.process.clone();
    let connection = Connection::start(spawned.stdin, spawned.stdout, |_| {}, |_| {}, || String::from("Codex stopped."));
    let result = (|| -> Result<ProviderStatus, String> {
        let initialized = initialize(&connection)?;
        let account = connection.request("account/read", json!({}), REQUEST_LIMIT).map_err(|e| e.message)?;
        let mut models = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..10 {
            let page = connection
                .request("model/list", cursor.as_ref().map(|c| json!({ "cursor": c })).unwrap_or(json!({})), REQUEST_LIMIT)
                .map_err(|e| e.message)?;
            for model in list(&page, "data") {
                if model.get("hidden") == Some(&Value::Bool(true)) {
                    continue;
                }
                let Some(id) = text(model, "model").or_else(|| text(model, "id")) else { continue };
                models.push(ModelOption {
                    label: text(model, "displayName").unwrap_or_else(|| id.clone()),
                    description: text(model, "description").unwrap_or_default(),
                    efforts: list(model, "supportedReasoningEfforts").iter().filter_map(|e| text(e, "reasoningEffort")).collect(),
                    default_effort: text(model, "defaultReasoningEffort"),
                    is_default: model.get("isDefault") == Some(&Value::Bool(true)),
                    id,
                    ..Default::default()
                });
            }
            cursor = text(&page, "nextCursor");
            if cursor.is_none() {
                break;
            }
        }
        // Skills are a convenience: a Codex without `skills/list` still chats.
        let skills = connection
            .request("skills/list", json!({ "cwds": [cwd] }), REQUEST_LIMIT)
            .map(|r| skills_of(&r, &cwd.to_string_lossy()))
            .unwrap_or_default();
        let signed_in = account.get("account").filter(|a| a.is_object());
        let requires_auth = signed_in.is_none() && account.get("requiresOpenaiAuth") == Some(&Value::Bool(true));
        let account_name = signed_in.and_then(|a| {
            text(a, "email")
                .or_else(|| (text(a, "type").as_deref() == Some("apiKey")).then(|| "API key".to_owned()))
                .or_else(|| text(a, "type"))
        });
        Ok(ProviderStatus {
            state: if requires_auth { ProviderState::Unauthenticated } else { ProviderState::Ready },
            version: version_of(&initialized),
            account: account_name,
            message: requires_auth.then(|| "Codex is not signed in. Run `codex login` in a terminal, then check again.".to_owned()),
            models,
            skills,
            commands: Vec::new(),
        })
    })();
    connection.close();
    process.stop(Duration::from_millis(500));
    result.unwrap_or_else(|message| failed(ProviderState::Error, message))
}

/// `probeSkills`: the skills Codex would use in `cwd`, enabled ones only and
/// one per name (T3's dedupeProviderSkillsByName), sorted.
pub fn skills_of(response: &Value, cwd: &str) -> Vec<ChatSkill> {
    let entries = list(response, "data");
    let matching: Vec<&Value> = match entries.iter().find(|e| text(e, "cwd").as_deref() == Some(cwd)) {
        Some(entry) => vec![entry],
        None => entries.iter().collect(),
    };
    let mut seen: Vec<String> = Vec::new();
    let mut skills = Vec::new();
    for raw in matching.into_iter().flat_map(|e| list(e, "skills")) {
        let (Some(name), Some(path)) = (text(raw, "name"), text(raw, "path")) else { continue };
        if raw.get("enabled") == Some(&Value::Bool(false)) || seen.contains(&name.to_lowercase()) {
            continue;
        }
        seen.push(name.to_lowercase());
        let face = raw.get("interface").cloned().unwrap_or(Value::Null);
        skills.push(ChatSkill {
            display_name: text(&face, "displayName"),
            description: text(&face, "shortDescription").or_else(|| text(raw, "shortDescription")).or_else(|| text(raw, "description")),
            scope: text(raw, "scope"),
            path: Some(path),
            name,
        });
    }
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    skills
}

/// `probeLimits`: the account's rate-limit windows (`account/rateLimits/read`), for /usage.
pub fn limits(launch: &Launch, cwd: &Path, now: Millis) -> Result<UsageLimits, String> {
    let spawned = process::spawn(launch, &["app-server"], cwd, &[], process::codex_stderr)?;
    let process = spawned.process.clone();
    let connection = Connection::start(spawned.stdin, spawned.stdout, |_| {}, |_| {}, || String::from("Codex stopped."));
    let result = initialize(&connection)
        .and_then(|_| connection.request("account/rateLimits/read", Value::Null, REQUEST_LIMIT).map_err(|e| e.message));
    connection.close();
    process.stop(Duration::from_millis(500));
    Ok(limits_of(&result?, now))
}

/// Uses one reset credit on the account (`account/rateLimitResetCredit/consume`,
/// T3's `consumeResetCredit`): its outcome, `reset`, `nothingToReset`,
/// `noCredit` or `alreadyRedeemed`.
pub fn consume_reset_credit(launch: &Launch, cwd: &Path) -> Result<String, String> {
    let spawned = process::spawn(launch, &["app-server"], cwd, &[], process::codex_stderr)?;
    let process = spawned.process.clone();
    let connection = Connection::start(spawned.stdin, spawned.stdout, |_| {}, |_| {}, || String::from("Codex stopped."));
    let key = uuid::Uuid::new_v4().to_string();
    let result = initialize(&connection).and_then(|_| {
        connection
            .request("account/rateLimitResetCredit/consume", json!({ "idempotencyKey": key }), Duration::from_secs(20))
            .map_err(|e| e.message)
    });
    connection.close();
    process.stop(Duration::from_millis(500));
    result?.get("outcome").and_then(Value::as_str).map(str::to_owned).ok_or_else(|| "Codex could not redeem the reset credit.".to_owned())
}

pub fn limits_of(response: &Value, now: Millis) -> UsageLimits {
    let limits = response.get("rateLimits").cloned().unwrap_or(Value::Null);
    let windows = ["primary", "secondary"]
        .iter()
        .filter_map(|key| {
            let window = limits.get(key)?;
            Some(UsageWindow {
                used_percent: window.get("usedPercent")?.as_f64()?,
                minutes: window.get("windowDurationMins").and_then(Value::as_i64),
                resets_at: window.get("resetsAt").and_then(Value::as_i64).map(|s| s * 1000),
            })
        })
        .collect();
    UsageLimits {
        plan: text(&limits, "planType"),
        windows,
        reached: limits.get("rateLimitReachedType").is_some_and(|v| !v.is_null())
            || limits.get("spendControlReached") == Some(&Value::Bool(true)),
        reset_credits: response
            .get("rateLimitResetCredits")
            .and_then(|c| c.get("availableCount"))
            .and_then(Value::as_i64)
            .filter(|c| *c > 0),
        checked_at: now,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_skills_and_limits() {
        let skills = skills_of(
            &json!({ "data": [{ "cwd": "/v", "skills": [
            { "name": "brain", "path": "/s/brain/SKILL.md", "scope": "user", "enabled": true, "interface": { "displayName": "Brain", "shortDescription": "Vault notes" } },
            { "name": "Brain", "path": "/other/SKILL.md" },
            { "name": "off", "path": "/s/off/SKILL.md", "enabled": false }] }] }),
            "/v",
        );
        assert_eq!(skills.len(), 1);
        assert_eq!((skills[0].display_name.as_deref(), skills[0].description.as_deref()), (Some("Brain"), Some("Vault notes")));
        let limits = limits_of(
            &json!({ "rateLimits": { "primary": { "usedPercent": 18, "windowDurationMins": 300, "resetsAt": 1000 }, "secondary": { "usedPercent": 42 }, "planType": "plus" } }),
            5,
        );
        assert_eq!(
            (limits.windows.len(), limits.windows[0].resets_at, limits.plan.as_deref(), limits.reached),
            (2, Some(1_000_000), Some("plus"), false)
        );
    }

    #[test]
    fn maps_permissions_as_electron_does() {
        assert_eq!(thread_config(RuntimeMode::ApprovalRequired).0, "on-request");
        assert_eq!(thread_config(RuntimeMode::ApprovalRequired).1, "read-only");
        assert_eq!(thread_config(RuntimeMode::FullAccess).0, "never");
        assert_eq!(thread_config(RuntimeMode::FullAccess).1, "danger-full-access");
        // Auto: Edit vault's sandbox, Codex's reviewer instead of the user.
        assert_eq!(thread_config(RuntimeMode::Auto), thread_config(RuntimeMode::AutoAcceptEdits));
        assert_eq!(
            (reviewer(RuntimeMode::Auto), reviewer(RuntimeMode::AutoAcceptEdits), reviewer(RuntimeMode::FullAccess)),
            ("auto_review", "user", "user")
        );
    }

    #[test]
    fn summarizes_commands_file_changes_and_tool_calls() {
        let command = normalize_item(&json!({ "type": "commandExecution", "id": "c", "command": "/bin/zsh -lc 'cat a.md'", "status": "completed", "commandActions": [{ "type": "read", "name": "a.md", "path": "a.md", "command": "cat a.md" }], "aggregatedOutput": "x", "exitCode": 0 }), Phase::Completed).unwrap();
        assert_eq!(
            (command.kind, command.title.as_str(), command.output.as_deref(), command.exit_code),
            (Some(ActivityKind::Command), "Read a.md", Some("x"), Some(0))
        );
        let change = normalize_item(&json!({ "type": "fileChange", "id": "f", "status": "inProgress", "changes": [{ "path": "/v/n.md", "kind": { "type": "update", "move_path": null }, "diff": "+a" }] }), Phase::Started).unwrap();
        assert_eq!(change.title, "Editing n.md");
        assert_eq!(change.files.unwrap()[0].diff.as_deref(), Some("+a"));
        let reasoning =
            normalize_item(&json!({ "type": "reasoning", "id": "r", "summary": ["Weighing it"], "content": [] }), Phase::Started).unwrap();
        assert_eq!((reasoning.status, reasoning.title.as_str()), (ActivityStatus::Running, "Thinking"));
        assert!(normalize_item(&json!({ "type": "userMessage", "id": "u", "content": [] }), Phase::Completed).is_none());
        let listing = normalize_item(&json!({ "type": "commandExecution", "id": "l", "status": "inProgress", "commandActions": [{ "type": "listFiles", "path": "Ideas" }] }), Phase::Started).unwrap();
        assert_eq!(listing.title, "Listing Ideas");
    }

    #[test]
    fn elicitations_offer_only_what_the_request_accepts() {
        let params = json!({ "serverName": "computer-use", "mode": "form", "message": "Allow Codex to use Zen?", "_meta": { "app_name": "Zen", "persist": ["session", "always"] }, "requestedSchema": { "type": "object", "properties": {}, "required": [] } });
        let (app, message, choices) = describe_elicitation(&params).unwrap();
        assert_eq!((app.as_str(), message.as_str()), ("Zen", "Allow Codex to use Zen?"));
        assert_eq!(
            choices,
            [ApprovalDecision::Decline, ApprovalDecision::AcceptForSession, ApprovalDecision::AcceptAlways, ApprovalDecision::Accept]
        );
        assert_eq!(
            elicitation_response(&params, ApprovalDecision::AcceptForSession),
            json!({ "action": "accept", "_meta": { "persist": "session" }, "content": {} })
        );
        assert_eq!(elicitation_response(&params, ApprovalDecision::Decline), json!({ "action": "decline" }));
        assert!(describe_elicitation(&json!({ "mode": "url", "url": "https://x" })).is_none());
    }

    #[test]
    fn reads_the_version_from_the_user_agent() {
        assert_eq!(version_of(&json!({ "userAgent": "codex_cli_rs/0.163.0 (Mac OS 26.5.0; arm64)" })).as_deref(), Some("0.163.0"));
    }
}
