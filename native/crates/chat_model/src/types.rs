//! The chat record: Electron's stored thread (`ChatThread` without
//! `approvals` and `seq`, `src/shared/chat.ts`; decoded by
//! `electron/chat-schema.ts`), field for field with the same JSON names.
//!
//! Electron's schema keeps known fields only (Effect's `Schema.Struct`
//! ignores excess properties), so its files hold nothing else; the thread and
//! its settings still keep unknown keys in `extra` and write them back, so a
//! file from a newer build loses nothing. Times are Unix milliseconds.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::sync::Arc;

pub type Millis = i64;
pub type Extra = Map<String, Value>;

fn is_false(value: &bool) -> bool {
    !*value
}

/// How much the agent may do without asking (T3 Code's runtime modes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum RuntimeMode {
    #[default]
    #[serde(rename = "approval-required")]
    ApprovalRequired,
    #[serde(rename = "auto-accept-edits")]
    AutoAcceptEdits,
    /// T3 Code's Auto (October 2026): as Edit vault, but what would ask goes
    /// to the provider's own reviewer first (Claude Code's `auto` permission
    /// mode, Codex's `approvalsReviewer: "auto_review"`); what it won't
    /// approve still asks. Offered only where the installed CLI has it
    /// (`models::auto_supported`).
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "full-access")]
    FullAccess,
}

impl RuntimeMode {
    /// In order of how much the agent may do alone (T3's order).
    pub const ALL: [RuntimeMode; 4] =
        [RuntimeMode::ApprovalRequired, RuntimeMode::AutoAcceptEdits, RuntimeMode::Auto, RuntimeMode::FullAccess];

    /// `runtimeModes`' labels and descriptions.
    pub fn label(self) -> &'static str {
        match self {
            RuntimeMode::ApprovalRequired => "Ask first",
            RuntimeMode::AutoAcceptEdits => "Edit vault",
            RuntimeMode::Auto => "Auto",
            RuntimeMode::FullAccess => "Full access",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            RuntimeMode::ApprovalRequired => "Read the vault freely; ask before running commands or changing files",
            RuntimeMode::AutoAcceptEdits => "Change files inside the vault without asking; ask for anything else",
            RuntimeMode::Auto => "As Edit vault, but the agent's own reviewer approves routine actions; risky ones still ask",
            RuntimeMode::FullAccess => "Run commands and change files anywhere without asking",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ProviderId {
    #[default]
    Codex,
    Claude,
    /// OpenCode (`opencode serve`), with whatever providers it is signed in
    /// to (OpenRouter, OpenCode Zen…); its models are `provider/model`.
    OpenCode,
    /// Google Antigravity's CLI (`agy acp`, the Agent Client Protocol), with
    /// the models its Google sign-in offers (Gemini, Claude, GPT-OSS).
    Antigravity,
}

impl ProviderId {
    /// The rail's order (`providerIds`).
    pub const ALL: [ProviderId; 4] = [ProviderId::Codex, ProviderId::Claude, ProviderId::OpenCode, ProviderId::Antigravity];

    pub fn key(self) -> &'static str {
        match self {
            ProviderId::Codex => "codex",
            ProviderId::Claude => "claude",
            ProviderId::OpenCode => "opencode",
            ProviderId::Antigravity => "antigravity",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            ProviderId::Codex => "Codex",
            ProviderId::Claude => "Claude",
            ProviderId::OpenCode => "OpenCode",
            ProviderId::Antigravity => "Antigravity",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ContextWindow {
    #[serde(rename = "200k")]
    K200,
    #[serde(rename = "1m")]
    M1,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSettings {
    pub mode: RuntimeMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Absent means Codex, for chats from before Claude.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<ProviderId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<ContextWindow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<bool>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl ChatSettings {
    pub fn provider(&self) -> ProviderId {
        self.provider.unwrap_or_default()
    }
}

/// `ChatSettingsPatch`: `Some(None)` clears a value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingsPatch {
    pub provider: Option<ProviderId>,
    pub mode: Option<RuntimeMode>,
    pub model: Option<Option<String>>,
    pub effort: Option<Option<String>>,
    pub fast: Option<Option<bool>>,
    pub context_window: Option<Option<ContextWindow>>,
    pub thinking: Option<Option<bool>>,
}

/// `patchSettings`.
pub fn patch_settings(settings: &ChatSettings, patch: &SettingsPatch) -> ChatSettings {
    let mut next = settings.clone();
    if let Some(mode) = patch.mode {
        next.mode = mode;
    }
    if let Some(provider) = patch.provider {
        next.provider = Some(provider);
    }
    if let Some(model) = &patch.model {
        next.model = model.clone();
    }
    if let Some(effort) = &patch.effort {
        next.effort = effort.clone();
    }
    if let Some(fast) = patch.fast {
        next.fast = fast;
    }
    if let Some(window) = patch.context_window {
        next.context_window = window;
    }
    if let Some(thinking) = patch.thinking {
        next.thinking = thinking;
    }
    next
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

/// A record sent with a message (a chip's payload, `SentContextRecord` in
/// `src/shared/chat-context.ts`): `kind`, `id` and the kind's own fields,
/// kept as JSON so every kind round-trips.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContextRecord {
    pub kind: String,
    pub id: String,
    #[serde(flatten)]
    pub fields: Extra,
}

impl ContextRecord {
    pub fn text(&self, key: &str) -> Option<&str> {
        self.fields.get(key).and_then(Value::as_str)
    }

    pub fn number(&self, key: &str) -> Option<f64> {
        self.fields.get(key).and_then(Value::as_f64)
    }

    pub fn object(&self, key: &str) -> Option<&Map<String, Value>> {
        self.fields.get(key).and_then(Value::as_object)
    }
}

/// A file attached to a message that isn't a picture (T3 Code's file
/// attachments): a copy in the chat's file folder (`files/<thread>/`,
/// `file` its name there), or a folder named by its path (`folder`, never
/// copied). `pages`: a PDF's page count, read when it was attached;
/// `document`: sent to Claude as a document block as well as by path;
/// `text`: the name of the text extracted from an office file beside it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChatFile {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub size: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// An image attached to a message; `file` is its name in the chat's image folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChatImage {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub size: i64,
    pub file: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: String,
    pub role: Role,
    pub text: String,
    pub created_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streaming: Option<bool>,
    /// A user message sent into a running reply (steering it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steer: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<Vec<ContextRecord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<Vec<ChatImage>>,
    /// Other files and folders attached (`ChatFile`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<ChatFile>>,
}

impl ChatMessage {
    pub fn is_streaming(&self) -> bool {
        self.streaming == Some(true)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ActivityKind {
    Command,
    FileChange,
    Tool,
    WebSearch,
    Reasoning,
    Plan,
    Error,
    Notice,
    Compaction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActivityStatus {
    Running,
    Completed,
    Failed,
    Declined,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileChangeKind {
    Add,
    Delete,
    Update,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    pub path: String,
    pub kind: FileChangeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatActivity {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    pub kind: ActivityKind,
    pub status: ActivityStatus,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<FileChange>>,
    pub created_at: Millis,
    pub updated_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paths: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_before: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_after: Option<i64>,
    /// The web page an app tool call worked on, for its row's favicon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TurnState {
    Running,
    Completed,
    Interrupted,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TurnKind {
    Compaction,
    /// A compaction the app started by itself just before the prompt cache
    /// expired (idle compaction, T3's `beforeCacheExpires`): quiet.
    #[serde(rename = "cacheCompaction")]
    CacheCompaction,
    /// A compaction the app started before sending to a chat idle past its
    /// cache (T3's `onReturn`); the message waits behind it.
    #[serde(rename = "returnCompaction")]
    ReturnCompaction,
}

impl TurnKind {
    pub fn is_compaction(self) -> bool {
        matches!(self, TurnKind::Compaction | TurnKind::CacheCompaction | TurnKind::ReturnCompaction)
    }

    /// The app compacted by itself (no one asked): no notification.
    pub fn is_automatic(self) -> bool {
        matches!(self, TurnKind::CacheCompaction | TurnKind::ReturnCompaction)
    }
}

impl ChatTurn {
    pub fn is_compaction(&self) -> bool {
        self.kind.is_some_and(TurnKind::is_compaction)
    }
}

/// Settings → Chat, "Compact idle chats" (`chatIdleCompaction`, T3 Code's
/// `idleCompaction`): when a chat idle long enough for its prompt cache to
/// expire, and over [`IDLE_COMPACTION_MIN_TOKENS`], is compacted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum IdleCompaction {
    /// Your next message compacts first (a choice beside Send can keep the
    /// full history instead). T3's default.
    #[default]
    #[serde(rename = "onReturn")]
    OnReturn,
    /// Also compacted by itself shortly before the cache expires.
    #[serde(rename = "beforeCacheExpires")]
    BeforeCacheExpires,
    #[serde(rename = "off")]
    Off,
}

impl IdleCompaction {
    pub fn id(self) -> &'static str {
        match self {
            IdleCompaction::OnReturn => "onReturn",
            IdleCompaction::BeforeCacheExpires => "beforeCacheExpires",
            IdleCompaction::Off => "off",
        }
    }

    pub fn from_id(id: &str) -> Option<IdleCompaction> {
        match id.trim() {
            "onReturn" => Some(IdleCompaction::OnReturn),
            "beforeCacheExpires" => Some(IdleCompaction::BeforeCacheExpires),
            "off" => Some(IdleCompaction::Off),
            _ => None,
        }
    }
}

/// Context below which idle compaction neither runs nor is offered (T3's
/// `COMPACTION_SUGGESTION_MIN_TOKENS`, Claude Code's own idle default):
/// below it, reading the history again uncached is cheap.
pub const IDLE_COMPACTION_MIN_TOKENS: i64 = 200_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatTurn {
    pub id: String,
    pub started_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<Millis>,
    pub state: TurnState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<TurnKind>,
    /// Claude: the session's last entry in this turn (`resumeSessionAt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThreadStatus {
    #[default]
    Idle,
    Starting,
    Running,
    Error,
}

impl ThreadStatus {
    pub fn busy(self) -> bool {
        matches!(self, ThreadStatus::Running | ThreadStatus::Starting)
    }
}

/// The chat's note in the vault, written through `through` (entry time).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChatNote {
    pub path: String,
    pub through: Millis,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContextUsage {
    pub used: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
    pub at: Millis,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForkStart {
    pub provider_thread_id: String,
    pub turn_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
}

/// Where the next session starts, until its first reply (a rewind or fork).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStart {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork: Option<ForkStart>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ForkedFrom {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Settled {
    Settled,
    Active,
}

/// `ThreadLifecycle` (src/shared/chat-threads.ts).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lifecycle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settled: Option<Settled>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settled_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsettled_at: Option<Millis>,
    /// `Some(false)`: this chat never settles by itself (T3's per-thread
    /// "Auto-settle behavior: Disabled"); settling by hand still works.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_settle: Option<bool>,
    /// Snoozed: hidden on the Settled shelf until then (T3's Snooze).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<Millis>,
}

/// `ChatThreadMeta`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadMeta {
    pub id: String,
    pub vault: String,
    pub title: String,
    pub created_at: Millis,
    pub updated_at: Millis,
    pub settings: ChatSettings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_thread_id: Option<String>,
    pub status: ThreadStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<ChatNote>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<ContextUsage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<SessionStart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forked_from: Option<ForkedFrom>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub links_migrated: bool,
    /// Follow-ups waiting for the reply under way (native only; Electron
    /// kept its queue in the renderer). After a restart or a Stop they go
    /// back to the composer rather than sending by themselves.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued: Vec<QueuedMessage>,
    /// The agents this chat launched (T3 Code's subagents): what each is
    /// doing or did, and its own chat.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subagents: Vec<Subagent>,
    /// A subagent's own chat: whose agent it is. Hidden from the chat list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent_of: Option<SubagentOf>,
    #[serde(flatten)]
    pub lifecycle: Lifecycle,
    #[serde(flatten)]
    pub extra: Extra,
}

/// What kind of work a task is: Claude's `task_type` (`local_agent`,
/// `local_workflow`, `local_bash`, a monitor, an MCP task), Codex's collab agents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TaskKind {
    #[default]
    Agent,
    Workflow,
    Command,
    Monitor,
    Other,
}

impl TaskKind {
    /// Agents and workflows have conversations of their own.
    pub fn is_agent(self) -> bool {
        matches!(self, TaskKind::Agent | TaskKind::Workflow)
    }

    /// (singular, plural), as the background banner names them (T3's `BACKGROUND_WORK_KINDS`).
    pub fn nouns(self) -> (&'static str, &'static str) {
        match self {
            TaskKind::Agent | TaskKind::Workflow => ("subagent", "subagents"),
            TaskKind::Command => ("command", "commands"),
            TaskKind::Monitor => ("monitor", "monitors"),
            TaskKind::Other => ("background task", "background tasks"),
        }
    }

    pub fn order(self) -> u8 {
        match self {
            TaskKind::Agent | TaskKind::Workflow => 0,
            TaskKind::Command => 1,
            TaskKind::Monitor => 2,
            TaskKind::Other => 3,
        }
    }
}

/// Where a subagent is (T3's subagent statuses, Stopped for its cancelled and interrupted).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SubagentStatus {
    #[default]
    Pending,
    Running,
    /// Its turn ended but it is waiting (on the user, or on work of its own).
    Waiting,
    Completed,
    Failed,
    Stopped,
}

impl SubagentStatus {
    /// Still working (T3's `isOrchestrationV2WorkActive`).
    pub fn active(self) -> bool {
        matches!(self, SubagentStatus::Pending | SubagentStatus::Running | SubagentStatus::Waiting)
    }

    pub fn label(self) -> &'static str {
        match self {
            SubagentStatus::Pending => "Starting",
            SubagentStatus::Running => "Working",
            SubagentStatus::Waiting => "Waiting",
            SubagentStatus::Completed => "Done",
            SubagentStatus::Failed => "Failed",
            SubagentStatus::Stopped => "Stopped",
        }
    }
}

/// An agent a chat launched: Claude's Task tool (`task_started` …
/// `task_notification`), a Codex collab agent (`spawnAgent`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Subagent {
    /// The provider's id for it: Claude's task id, Codex's child thread id.
    pub id: String,
    /// The tool call that launched it (its row in the work log).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_use: Option<String>,
    /// Calls that launched it before `tool_use`: Claude resumes an agent
    /// under a new call but tags its messages with the first one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier_tool_uses: Vec<String>,
    /// Its own chat here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child: Option<String>,
    #[serde(default)]
    pub kind: TaskKind,
    pub title: String,
    /// Claude's `subagent_type`, Codex's agent role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub status: SubagentStatus,
    /// Runs on while the chat goes on (it doesn't block the reply that launched it).
    #[serde(default, skip_serializing_if = "is_false")]
    pub background: bool,
    /// Its latest one-line status (Claude's progress summary).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<String>,
    /// What it reported when it finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_uses: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<i64>,
    pub started_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<Millis>,
    /// The parent's turn that launched it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<String>,
    /// 1 for an agent the chat launched, 2 for one that agent launched, …
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<i64>,
}

impl Subagent {
    /// Whether `id` names it: its own id, or a call that launched it.
    pub fn answers_to(&self, id: &str) -> bool {
        self.id == id || self.launched_by(id)
    }

    /// Whether the tool call `call` launched it (or resumed it).
    pub fn launched_by(&self, call: &str) -> bool {
        self.tool_use.as_deref() == Some(call) || self.earlier_tool_uses.iter().any(|c| c == call)
    }

    /// How long it has run, or ran.
    pub fn elapsed(&self, now: Millis) -> Millis {
        (self.completed_at.unwrap_or(now) - self.started_at).max(0)
    }
}

/// Work still running beside the chat (Claude's `background_tasks_changed`,
/// Codex's running agents): a reply that ended with some is waiting on it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundTask {
    pub id: String,
    pub kind: TaskKind,
    pub description: String,
}

/// A subagent's chat: the chat that launched it and its task.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentOf {
    pub thread: String,
    pub task: String,
}

/// A message waiting to be sent after the reply under way (T3's queued
/// follow-up), or a compaction waiting for it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedMessage {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub context: Vec<ContextRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    /// Images already stored in the chat's image folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ChatImage>,
    /// Files already stored in the chat's file folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<ChatFile>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub compact: bool,
}

/// A stored chat. Messages and activities are shared, so handing a
/// snapshot to the writer copies pointers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThreadRecord {
    #[serde(flatten)]
    pub meta: ThreadMeta,
    pub messages: Vec<Arc<ChatMessage>>,
    pub activities: Vec<Arc<ChatActivity>>,
    pub turns: Vec<ChatTurn>,
}

impl ThreadRecord {
    pub fn id(&self) -> &str {
        &self.meta.id
    }

    pub fn provider(&self) -> ProviderId {
        self.meta.settings.provider()
    }

    pub fn running_turn(&self) -> Option<&ChatTurn> {
        self.turns.iter().rev().find(|turn| turn.state == TurnState::Running)
    }

    /// `lastActivity`: the latest user message or turn start/end.
    pub fn last_activity(&self) -> Millis {
        let user = self.messages.iter().rev().find(|m| m.role == Role::User).map(|m| m.created_at).unwrap_or(0);
        let turn = self.turns.last().map(|t| t.started_at.max(t.completed_at.unwrap_or(0))).unwrap_or(0);
        self.meta.created_at.max(user).max(turn)
    }

    /// `parseStoredThread`'s clean-up: Claude chats before 2026-10-01 could
    /// store a reply twice (stream and snapshot); the first is kept.
    pub fn drop_doubled_replies(&mut self) -> usize {
        let mut seen = std::collections::HashSet::new();
        let before = self.messages.len();
        self.messages.retain(|message| {
            let Some(turn) = message.turn_id.as_ref().filter(|_| message.role == Role::Assistant) else { return true };
            seen.insert((turn.clone(), message.text.clone()))
        });
        before - self.messages.len()
    }

    /// Electron's `recover`: a thread restored from disk cannot still be
    /// running; its process ended with the app.
    pub fn recover(&mut self, reason: &str) -> bool {
        if !self.meta.status.busy() && !self.turns.iter().any(|t| t.state == TurnState::Running) {
            return false;
        }
        self.meta.status = ThreadStatus::Idle;
        for turn in &mut self.turns {
            if turn.state == TurnState::Running {
                turn.state = TurnState::Interrupted;
                turn.error = Some(reason.to_owned());
            }
        }
        for message in &mut self.messages {
            if message.is_streaming() {
                Arc::make_mut(message).streaming = Some(false);
            }
        }
        for activity in &mut self.activities {
            if activity.status == ActivityStatus::Running {
                Arc::make_mut(activity).status = ActivityStatus::Failed;
            }
        }
        true
    }
}

pub const RECOVERED_REASON: &str = "Notolibra closed before this reply finished.";

impl ThreadRecord {
    /// Its last reply was cut off by the app closing ([`ThreadRecord::recover`])
    /// and nothing has run since: it can pick up where it left off.
    pub fn closed_mid_reply(&self) -> bool {
        !self.meta.status.busy()
            && self.turns.last().is_some_and(|t| t.state == TurnState::Interrupted && t.error.as_deref() == Some(RECOVERED_REASON))
    }
}

/// What a chat waits on the user for (`ChatApproval`); never persisted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ApprovalDecision {
    Accept,
    AcceptForSession,
    AcceptAlways,
    Decline,
    Cancel,
}

impl ApprovalDecision {
    pub fn label(self) -> &'static str {
        match self {
            ApprovalDecision::Accept => "Allow once",
            ApprovalDecision::AcceptForSession => "Allow for this chat",
            ApprovalDecision::AcceptAlways => "Always allow",
            ApprovalDecision::Decline => "Deny",
            ApprovalDecision::Cancel => "Cancel",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ApprovalKind {
    Command,
    FileChange,
    App,
    Permissions,
    Tool,
    Question,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuestionOption {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatQuestion {
    pub id: String,
    pub header: String,
    pub question: String,
    pub options: Vec<QuestionOption>,
    pub multi_select: bool,
    pub other: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<bool>,
}

/// Answers by question id: chosen option labels, or typed text.
pub type QuestionAnswers = std::collections::BTreeMap<String, Vec<String>>;

#[derive(Clone, Debug, PartialEq)]
pub struct ChatApproval {
    pub request_id: String,
    pub turn_id: Option<String>,
    /// The step that asked, when the request names it (`PendingRequest::item`).
    pub item: Option<String>,
    pub kind: ApprovalKind,
    pub command: Option<String>,
    pub cwd: Option<String>,
    pub reason: Option<String>,
    pub files: Option<Vec<FileChange>>,
    pub created_at: Millis,
    pub questions: Option<Vec<ChatQuestion>>,
    pub app: Option<String>,
    pub message: Option<String>,
    pub permissions: Option<String>,
    /// The answers this request accepts; `None`: Deny, Allow for this chat, Allow once.
    pub choices: Option<Vec<ApprovalDecision>>,
}

impl ChatApproval {
    pub fn offered(&self) -> Vec<ApprovalDecision> {
        self.choices
            .clone()
            .unwrap_or_else(|| vec![ApprovalDecision::Decline, ApprovalDecision::AcceptForSession, ApprovalDecision::Accept])
    }
}

/// A chat as the list shows it (`ChatSummary`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadSummary {
    pub id: String,
    pub title: String,
    pub created_at: Millis,
    pub updated_at: Millis,
    pub status: ThreadStatus,
    pub preview: String,
    pub last_activity_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running_since: Option<Millis>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub waiting: bool,
    #[serde(default)]
    pub provider: ProviderId,
    /// A subagent's chat: the chat that launched it (left out of the chat list).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Background work still running (the chat is Waiting once its reply ends).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub background: usize,
    /// Its agents still working.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub agents_running: usize,
    /// The chat it was forked from (the details card lists a chat's forks).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forked_from: Option<String>,
    /// A usage limit stopped its last turn: when it resets, and what then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_limit: Option<crate::limits::UsageLimitStop>,
    /// Started by another chat's agent, or run by a schedule (`delegation`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<crate::delegation::ChatOrigin>,
    #[serde(flatten)]
    pub lifecycle: Lifecycle,
    /// The provider's own session id (Codex's thread, Claude's session):
    /// the Usage page finds the chat's records in the CLIs' transcripts by it.
    #[serde(default, rename = "providerThreadId", skip_serializing_if = "Option::is_none")]
    pub provider_thread_id: Option<String>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

impl ThreadSummary {
    /// `summary(thread)`.
    pub fn of(thread: &ThreadRecord, waiting: bool) -> ThreadSummary {
        let turn = thread.turns.last();
        let completed_at = turn.filter(|t| t.state != TurnState::Running).and_then(|t| t.completed_at);
        let running_since = turn.filter(|t| t.state == TurnState::Running).map(|t| t.started_at);
        let last = thread.messages.iter().rev().next();
        let mut preview: String =
            crate::lifecycle::preview_text(&crate::context::plain_prompt(last.map(|m| m.text.as_str()).unwrap_or("")))
                .chars()
                .take(120)
                .collect();
        if preview.is_empty()
            && let Some(images) = last.and_then(|m| m.images.as_ref()).filter(|i| !i.is_empty())
        {
            preview = if images.len() == 1 { "An image".into() } else { format!("{} images", images.len()) };
        }
        if preview.is_empty()
            && let Some(files) = last.and_then(|m| m.files.as_ref()).filter(|f| !f.is_empty())
        {
            preview = if files.len() == 1 { files[0].name.clone() } else { format!("{} files", files.len()) };
        }
        ThreadSummary {
            id: thread.meta.id.clone(),
            title: thread.meta.title.clone(),
            created_at: thread.meta.created_at,
            updated_at: thread.meta.updated_at,
            status: thread.meta.status,
            preview,
            last_activity_at: thread.last_activity(),
            completed_at,
            running_since,
            waiting,
            provider: thread.provider(),
            parent: thread.meta.subagent_of.as_ref().map(|p| p.thread.clone()),
            background: 0,
            agents_running: thread.meta.subagents.iter().filter(|a| a.status.active()).count(),
            forked_from: thread.meta.forked_from.as_ref().map(|f| f.id.clone()),
            usage_limit: thread.meta.usage_limit(),
            origin: crate::delegation::ChatOrigin::of(&thread.meta),
            lifecycle: thread.meta.lifecycle.clone(),
            provider_thread_id: thread.meta.provider_thread_id.clone(),
        }
    }
}

/// A model a provider offers (`ModelOption`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelOption {
    pub id: String,
    pub label: String,
    pub description: String,
    pub efforts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_effort: Option<String>,
    pub is_default: bool,
    /// Claude traits (T3 TraitsPicker): fast mode, the context windows
    /// offered (the default first), and a thinking switch for models
    /// without effort levels.
    #[serde(default, skip_serializing_if = "is_false")]
    pub fast_mode: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_windows: Option<Vec<ContextWindow>>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub thinking: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderState {
    Checking,
    Ready,
    Unauthenticated,
    Missing,
    Error,
}

/// A provider's availability, models and skills (`ProviderStatus`).
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderStatus {
    pub state: ProviderState,
    pub version: Option<String>,
    pub account: Option<String>,
    pub message: Option<String>,
    pub models: Vec<ModelOption>,
    pub skills: Vec<ChatSkill>,
    /// The provider's own `/` commands (Claude Code's `initialize`
    /// `commands`: built-in, user and plugin commands), for the `/` menu.
    pub commands: Vec<ChatSkill>,
}

impl ProviderStatus {
    pub fn checking() -> Self {
        ProviderStatus::failed(ProviderState::Checking, None)
    }

    /// A status with nothing known but its state and message.
    pub fn failed(state: ProviderState, message: Option<String>) -> Self {
        ProviderStatus { state, version: None, account: None, message, models: Vec::new(), skills: Vec::new(), commands: Vec::new() }
    }
}

/// A skill (`ChatSkill`): Codex's from `skills/list`, Claude Code's from
/// `reload_skills`. A prompt names one as `$name`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSkill {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

/// One rate-limit window (`UsageWindow`): how much is used and when it resets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageWindow {
    pub used_percent: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<Millis>,
}

/// The account's rate-limit windows, for /usage (`UsageLimits`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageLimits {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    pub windows: Vec<UsageWindow>,
    pub reached: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_credits: Option<i64>,
    pub checked_at: Millis,
}
