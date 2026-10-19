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
    #[serde(rename = "full-access")]
    FullAccess,
}

impl RuntimeMode {
    pub const ALL: [RuntimeMode; 3] = [RuntimeMode::ApprovalRequired, RuntimeMode::AutoAcceptEdits, RuntimeMode::FullAccess];

    /// `runtimeModes`' labels and descriptions.
    pub fn label(self) -> &'static str {
        match self {
            RuntimeMode::ApprovalRequired => "Ask first",
            RuntimeMode::AutoAcceptEdits => "Edit vault",
            RuntimeMode::FullAccess => "Full access",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            RuntimeMode::ApprovalRequired => "Read the vault freely; ask before running commands or changing files",
            RuntimeMode::AutoAcceptEdits => "Change files inside the vault without asking; ask for anything else",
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
}

impl ProviderId {
    /// The rail's order (`providerIds`).
    pub const ALL: [ProviderId; 2] = [ProviderId::Codex, ProviderId::Claude];

    pub fn key(self) -> &'static str {
        match self {
            ProviderId::Codex => "codex",
            ProviderId::Claude => "claude",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            ProviderId::Codex => "Codex",
            ProviderId::Claude => "Claude",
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
}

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
    #[serde(flatten)]
    pub lifecycle: Lifecycle,
    #[serde(flatten)]
    pub extra: Extra,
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
        self.choices.clone().unwrap_or_else(|| vec![ApprovalDecision::Decline, ApprovalDecision::AcceptForSession, ApprovalDecision::Accept])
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
    #[serde(flatten)]
    pub lifecycle: Lifecycle,
}

impl ThreadSummary {
    /// `summary(thread)`.
    pub fn of(thread: &ThreadRecord, waiting: bool) -> ThreadSummary {
        let turn = thread.turns.last();
        let completed_at = turn.filter(|t| t.state != TurnState::Running).and_then(|t| t.completed_at);
        let running_since = turn.filter(|t| t.state == TurnState::Running).map(|t| t.started_at);
        let last = thread.messages.iter().rev().next();
        let mut preview: String = crate::lifecycle::preview_text(&crate::context::plain_prompt(last.map(|m| m.text.as_str()).unwrap_or("")))
            .chars()
            .take(120)
            .collect();
        if preview.is_empty()
            && let Some(images) = last.and_then(|m| m.images.as_ref()).filter(|i| !i.is_empty())
        {
            preview = if images.len() == 1 { "An image".into() } else { format!("{} images", images.len()) };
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
            lifecycle: thread.meta.lifecycle.clone(),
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
}

impl ProviderStatus {
    pub fn checking() -> Self {
        ProviderStatus::failed(ProviderState::Checking, None)
    }

    /// A status with nothing known but its state and message.
    pub fn failed(state: ProviderState, message: Option<String>) -> Self {
        ProviderStatus { state, version: None, account: None, message, models: Vec::new(), skills: Vec::new() }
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
