//! What provider drivers report and what they are asked to do,
//! provider-neutral (T3 Code's canonical runtime events, as the Electron
//! port reduced them: `RuntimeEvent` in `electron/codex/session.ts`).

use crate::types::*;

/// A step or reply as a driver reports it (`RuntimeItem`).
#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeItem {
    pub id: String,
    /// `None`: the agent's reply text.
    pub kind: Option<ActivityKind>,
    pub status: ActivityStatus,
    pub title: String,
    pub detail: Option<String>,
    pub text: Option<String>,
    pub output: Option<String>,
    pub exit_code: Option<i64>,
    pub files: Option<Vec<FileChange>>,
    pub paths: Option<Vec<String>>,
    pub tokens_before: Option<i64>,
    pub tokens_after: Option<i64>,
    /// The web page an app tool call worked on (`ChatActivity::site`).
    pub site: Option<String>,
}

impl RuntimeItem {
    pub fn new(id: impl Into<String>, kind: Option<ActivityKind>, status: ActivityStatus, title: impl Into<String>) -> Self {
        RuntimeItem {
            id: id.into(),
            kind,
            status,
            title: title.into(),
            detail: None,
            text: None,
            output: None,
            exit_code: None,
            files: None,
            paths: None,
            tokens_before: None,
            tokens_after: None,
            site: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Phase {
    Started,
    Completed,
}

/// Streamed text, merged per (item, stream) before it reaches the engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeltaStream {
    AssistantText,
    ReasoningSummary,
    CommandOutput,
}

/// A request waiting on the user (`approval.requested`).
#[derive(Clone, Debug, PartialEq)]
pub struct PendingRequest {
    pub request_id: String,
    pub turn_id: String,
    /// The step that asked (Codex's `itemId`, Claude's `tool_use_id`), when
    /// the request names one: its approval shows on that step's row.
    pub item: Option<String>,
    pub kind: ApprovalKind,
    pub command: Option<String>,
    pub cwd: Option<String>,
    pub reason: Option<String>,
    pub files: Option<Vec<FileChange>>,
    pub app: Option<String>,
    pub message: Option<String>,
    pub permissions: Option<String>,
    pub choices: Option<Vec<ApprovalDecision>>,
    pub questions: Option<Vec<ChatQuestion>>,
}

impl PendingRequest {
    pub fn new(request_id: impl Into<String>, turn_id: impl Into<String>, kind: ApprovalKind) -> Self {
        PendingRequest {
            request_id: request_id.into(),
            turn_id: turn_id.into(),
            item: None,
            kind,
            command: None,
            cwd: None,
            reason: None,
            files: None,
            app: None,
            message: None,
            permissions: None,
            choices: None,
            questions: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RuntimeEvent {
    TurnStarted {
        turn: String,
    },
    TurnCompleted {
        turn: String,
        state: TurnState,
        error: Option<String>,
        anchor: Option<String>,
    },
    /// Claude saved an entry of this turn to its session (its uuid): the
    /// session has moved past where a rewind or fork started it, even if the
    /// turn is then stopped, fails or the app quits.
    Anchor {
        turn: String,
        anchor: String,
    },
    Item {
        phase: Phase,
        turn: String,
        item: RuntimeItem,
    },
    Delta {
        turn: String,
        item: String,
        stream: DeltaStream,
        text: String,
    },
    RequestOpened(PendingRequest),
    RequestResolved {
        request: String,
        decision: ApprovalDecision,
    },
    Error {
        message: String,
        will_retry: bool,
    },
    /// Shown in the chat as a notice (a feature that degrades, a CLI outside the tested range).
    Warning {
        message: String,
    },
    /// Context use after the latest response.
    Usage {
        used: i64,
        max: Option<i64>,
        total: Option<i64>,
    },
    /// How long the prompt cache written by the turn's last request lives
    /// (Claude's `cache_creation`: 1 h or 5 min), `None` when it wrote none
    /// (a request served from cache reports no lifetime). Idle compaction.
    PromptCache {
        ttl_ms: Option<i64>,
    },
    /// The account's rate limits as the provider reports them while it works.
    Limits(crate::limits::LimitReport),
    /// A usage limit stopped the turn under way: when it resets, if known.
    LimitReached {
        resets_at: Option<Millis>,
        message: String,
    },
    Exited {
        message: String,
    },
    /// A task's lifecycle: an agent, a workflow, a background command.
    Task(TaskEvent),
    /// Every piece of background work still running (replaces the last set).
    Background(Vec<BackgroundTask>),
    /// Something in a subagent's own conversation (an item or a delta), for its chat.
    Child {
        task: String,
        event: Box<RuntimeEvent>,
    },
    /// The chat's goal as Codex reports it (`None`: cleared or none).
    Goal(Option<crate::goals::ThreadGoal>),
}

/// A task's lifecycle (Claude's `task_started`, `task_progress`,
/// `task_updated` and `task_notification`; Codex's collab agents).
#[derive(Clone, Debug, PartialEq)]
pub enum TaskEvent {
    Started {
        task: String,
        tool_use: Option<String>,
        kind: TaskKind,
        title: String,
        agent_type: Option<String>,
        prompt: Option<String>,
        model: Option<String>,
        background: bool,
        depth: Option<i64>,
    },
    Progress {
        task: String,
        summary: Option<String>,
        last_tool: Option<String>,
        tool_uses: Option<i64>,
        tokens: Option<i64>,
    },
    Updated {
        task: String,
        status: Option<SubagentStatus>,
        background: Option<bool>,
        title: Option<String>,
    },
    Finished {
        task: String,
        status: SubagentStatus,
        summary: Option<String>,
        tool_uses: Option<i64>,
        tokens: Option<i64>,
    },
}

/// How a session starts (D1's `SessionSpec`).
#[derive(Clone, Debug, PartialEq)]
pub struct SessionSpec {
    pub provider: ProviderId,
    pub cwd: String,
    pub settings: ChatSettings,
    /// The provider thread or session to resume.
    pub resume: Option<String>,
    /// Start as a copy of another chat's history through a turn.
    pub fork: Option<ForkStart>,
    /// Claude: resume at an earlier entry (a rewind).
    pub resume_at: Option<String>,
    pub instructions: String,
    /// Claude compacts by itself at this many tokens (`chatAutoCompact`); `None`: its default.
    pub auto_compact: Option<i64>,
    /// Folders the agent may read beside the vault: the chat store's
    /// attached files (Claude `--add-dir`, as T3 adds its attachments
    /// folder). The engine leaves it empty; the service fills it in.
    pub read_dirs: Vec<String>,
    /// Antigravity: the chat's conversation so far, told to a session it
    /// starts afresh (a rewind, a fork, a lost session), since ACP can't
    /// cut or fork one (`engine::replay_history`).
    pub history: Option<String>,
}

/// What a started session reports.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionInfo {
    pub provider_thread_id: String,
    /// The requested history came back (`false`: a fresh session replaced a lost one).
    pub resumed: bool,
    pub model: Option<String>,
}

/// One turn's input.
#[derive(Clone, Debug, PartialEq)]
pub struct TurnInput {
    pub text: String,
    pub mode: RuntimeMode,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Images to attach: file names in the chat's image folder from the
    /// engine, absolute paths once the service has resolved them. Codex
    /// sends them as `localImage`; Claude reads them and sends base64.
    pub images: Vec<String>,
    /// Other files and folders: named in the text by path (T3's
    /// `[Attached file "…" is saved at: …]`, added by the service once the
    /// paths are known), and PDFs marked `document` also as Claude
    /// document blocks.
    pub files: Vec<TurnFile>,
    /// The user message's id (Codex's `clientUserMessageId`), when the turn
    /// starts with one.
    pub client_id: Option<String>,
}

/// A file attached to a turn ([`crate::ChatFile`] as sent).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TurnFile {
    pub name: String,
    pub mime: String,
    /// The file's name in the chat's file folder from the engine, its
    /// absolute path once the service has resolved it; a folder's path.
    pub path: String,
    pub folder: bool,
    /// Claude: also a document block (a PDF within the budget).
    pub document: bool,
    /// Text extracted from an office file: as `path`.
    pub text: Option<String>,
}

/// A call into a live session.
#[derive(Clone, Debug, PartialEq)]
pub enum ProviderCall {
    SendTurn(TurnInput),
    /// Adds the user's words to the running turn (Codex `turn/steer`;
    /// Claude a message with `priority: "next"`).
    Steer(TurnInput),
    Interrupt,
    Respond {
        request: String,
        decision: ApprovalDecision,
        answers: Option<QuestionAnswers>,
    },
    Compact,
    /// Claude changes permissions live; Codex reads them with each turn.
    SetMode(RuntimeMode),
    /// Claude switches model live (the id it is called with, `[1m]`
    /// included; `None`: its default). Codex reads it with each turn.
    SetModel(Option<String>),
    /// Codex drops this turn and every later one from its history
    /// (`thread/revert`); Claude rewinds by resuming at an entry instead.
    Revert {
        before_turn: String,
    },
    /// Stops a task: an agent or a background command (Claude `stop_task`,
    /// Codex `turn/interrupt` on the agent's thread).
    StopTask {
        task: String,
    },
    /// A `/goal` command (Codex). Setting or resuming starts a turn with
    /// `input`'s settings and answers `Turn`; the others answer `Done`.
    Goal {
        call: crate::goals::GoalCall,
        input: Option<TurnInput>,
    },
}

/// A one-shot run that names a chat (T3 Code's thread titles): the chat's
/// own provider through its local CLI, with a small model, no tools and no
/// saved session. The app shell runs it and reports [`EffectResult::Title`].
#[derive(Clone, Debug, PartialEq)]
pub struct TitleRequest {
    pub provider: ProviderId,
    /// The model and effort (Settings → Text generation); `None`: the
    /// provider's cheap default (`text_generation::TextModel::default_for`).
    pub model: Option<String>,
    pub effort: Option<String>,
    pub prompt: String,
    /// Pictures to look at: file names in the chat's image folder from the
    /// engine, absolute paths once the service has resolved them (Codex only).
    pub images: Vec<String>,
    /// The run is stopped after this long and reported as failed.
    pub timeout_ms: u64,
}

impl TitleRequest {
    /// The provider, model and effort the run uses.
    pub fn text_model(&self) -> crate::text_generation::TextModel {
        match &self.model {
            Some(model) => crate::text_generation::TextModel { provider: self.provider, model: model.clone(), effort: self.effort.clone() },
            None => crate::text_generation::TextModel::default_for(self.provider),
        }
    }
}

/// What a finished effect reports back.
#[derive(Clone, Debug, PartialEq)]
pub enum EffectResult {
    Started(Result<SessionInfo, String>),
    /// `turn/start`'s turn id.
    Turn(Result<String, String>),
    /// `respond`: whether the request was still waiting.
    Responded(bool),
    /// `steer`: whether the running turn took the message.
    Steered(Result<bool, String>),
    Done(Result<(), String>),
    /// The note's path and how far it now goes.
    Note(Result<crate::types::ChatNote, String>),
    /// A title run's answer, as the model wrote it (the engine sanitises it).
    Title(Result<String, String>),
    /// The session went away before the call ran.
    Cancelled,
}
