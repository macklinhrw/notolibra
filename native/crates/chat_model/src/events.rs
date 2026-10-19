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
    TurnStarted { turn: String },
    TurnCompleted { turn: String, state: TurnState, error: Option<String>, anchor: Option<String> },
    Item { phase: Phase, turn: String, item: RuntimeItem },
    Delta { turn: String, item: String, stream: DeltaStream, text: String },
    RequestOpened(PendingRequest),
    RequestResolved { request: String, decision: ApprovalDecision },
    Error { message: String, will_retry: bool },
    /// Shown in the chat as a notice (a feature that degrades, a CLI outside the tested range).
    Warning { message: String },
    /// Context use after the latest response.
    Usage { used: i64, max: Option<i64>, total: Option<i64> },
    Exited { message: String },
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
}

/// A call into a live session.
#[derive(Clone, Debug, PartialEq)]
pub enum ProviderCall {
    SendTurn(TurnInput),
    /// Adds the user's words to the running turn (Codex `turn/steer`;
    /// Claude a message with `priority: "next"`).
    Steer(TurnInput),
    Interrupt,
    Respond { request: String, decision: ApprovalDecision, answers: Option<QuestionAnswers> },
    Compact,
    /// Claude changes permissions live; Codex reads them with each turn.
    SetMode(RuntimeMode),
    /// Claude switches model live (the id it is called with, `[1m]`
    /// included; `None`: its default). Codex reads it with each turn.
    SetModel(Option<String>),
    /// Codex drops this turn and every later one from its history
    /// (`thread/revert`); Claude rewinds by resuming at an entry instead.
    Revert { before_turn: String },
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
    /// The session went away before the call ran.
    Cancelled,
}
