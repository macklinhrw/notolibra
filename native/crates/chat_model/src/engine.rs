//! `ChatEngine` (docs/native-chat.md, D6): a synchronous state machine that
//! ports `ChatService`'s rules (`electron/chat-service.ts`). Commands from
//! the UI, provider events and finished effects go in; view changes and
//! effects come out. The app shell carries the effects out (sessions,
//! journal, notes) and reports back through [`ChatEngine::completed`].
//!
//! It owns no clock, process or file: tests drive it with a fake clock and
//! recorded events.

use crate::events::*;
use crate::instructions;
use crate::journal::JournalEntry;
use crate::lifecycle::{self, OrganizeAction};
use crate::types::*;
use std::collections::HashMap;
use std::sync::Arc;

pub type ThreadId = String;
pub type EffectId = u64;

pub trait Clock: Send {
    fn now(&self) -> Millis;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Millis {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as Millis).unwrap_or(0)
    }
}

#[derive(Clone, Debug)]
pub struct EngineConfig {
    /// The vault root, as Electron writes it (absolute, no trailing slash).
    pub vault: String,
    /// Sessions kept alive while idle (Electron's cap).
    pub max_idle_sessions: usize,
    /// The app tools' paragraphs for the instructions, when tools are offered (D14).
    pub tools: Option<std::sync::Arc<str>>,
    /// Claude compacts by itself at this many tokens (`chatAutoCompact`,
    /// Settings → Chat); `None`: its own default.
    pub auto_compact: Option<i64>,
    /// A new chat's title is generated from its first message
    /// (`chatGeneratedTitles`, Settings → Chat); off, it stays the message.
    pub generated_titles: bool,
    /// The user's own instructions for generated titles (`chatTitleInstructions`).
    pub title_instructions: Option<String>,
    /// The model titles are written with (Settings → Text generation,
    /// resolved by the service); `None`: the chat's own provider's cheap model.
    pub text_model: Option<crate::text_generation::TextModel>,
    /// When idle chats compact (`chatIdleCompaction`, `engine::idle`).
    pub idle_compaction: IdleCompaction,
    /// Each role's instructions, added to the standing ones for a chat
    /// with that role (`ThreadMeta::role`; Learn's agents).
    pub roles: std::collections::HashMap<String, std::sync::Arc<str>>,
}

impl EngineConfig {
    pub fn new(vault: impl Into<String>) -> Self {
        EngineConfig {
            vault: vault.into(),
            max_idle_sessions: 3,
            tools: None,
            auto_compact: None,
            generated_titles: false,
            title_instructions: None,
            text_model: None,
            idle_compaction: IdleCompaction::default(),
            roles: Default::default(),
        }
    }
}

/// A loaded chat and what isn't stored about it.
#[derive(Clone, Debug)]
pub struct ThreadState {
    pub record: ThreadRecord,
    /// Requests waiting on the user (never persisted).
    pub approvals: Vec<ChatApproval>,
    /// The next turn is a compaction this chat asked for.
    pub compacting: bool,
    /// Bumped on every change, for views.
    pub version: u64,
    /// The queue goes back to the composer instead of sending (after a
    /// restart, a Stop or a failed reply); the view takes it with `Unqueue`.
    pub held: bool,
    /// Background work still running (never persisted: it ends with the session).
    pub background: Vec<BackgroundTask>,
    /// A title being generated (never persisted).
    pub titling: Option<Titling>,
    /// Why the compaction asked for was started by the app itself (idle
    /// compaction), until its turn starts.
    pub auto: Option<TurnKind>,
    /// A message is being sent past the compaction under way: it stops,
    /// and the queue goes on rather than coming back to the composer.
    pub skipping: bool,
    /// When the prompt cache of the last reply expires, and its lifetime
    /// (memory only: after a restart no chat compacts by itself, as in T3).
    pub prompt_cache: Option<(Millis, Millis)>,
    /// Questions whose agent request is gone (a restart, the session
    /// ended): answering sends the answers as a message (`questions`).
    pub by_message: Vec<String>,
    /// Codex's goal for the chat, as it last reported it (memory only: a
    /// new session reads it again; `goals`).
    pub goal: Option<crate::goals::ThreadGoal>,
}

/// A title run under way for a chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Titling {
    pub effect: EffectId,
    /// The title when the run started: the answer is used only while the
    /// chat still has it (a rename meanwhile wins).
    pub from: String,
    /// The first message's run, which the first note write waits for.
    pub first: bool,
}

/// How long a new chat's first note write waits for its generated title.
pub const FIRST_TITLE_TIMEOUT_MS: u64 = 20_000;
/// How long Regenerate title may take.
pub const RETITLE_TIMEOUT_MS: u64 = 60_000;
/// How long a reply may take to stop after Stop before the chat ends it
/// itself (T3 `6b1245cce`'s `CLAUDE_STOP_CONFIRM_TIMEOUT_MS`).
pub const STOP_DEADLINE_MS: u64 = 10_000;

impl ThreadState {
    pub fn summary(&self) -> ThreadSummary {
        let mut summary = ThreadSummary::of(&self.record, !self.approvals.is_empty());
        summary.background = self.background.len();
        // A compaction the app ran by itself is no news: the list keeps the
        // reply before it (T3's quiet idle compaction).
        if self.record.turns.last().is_some_and(|t| t.kind.is_some_and(TurnKind::is_automatic)) {
            if self.quiet_compaction() {
                summary.status = ThreadStatus::Idle;
                summary.running_since = None;
            }
            summary.completed_at = self
                .record
                .turns
                .iter()
                .rev()
                .find(|t| !t.kind.is_some_and(TurnKind::is_automatic) && t.state != TurnState::Running)
                .and_then(|t| t.completed_at);
        }
        summary
    }

    /// A compaction the app started by itself before the cache expired is
    /// asked for or running: the chat isn't Working, and a message sent now
    /// goes past it (`engine::idle`).
    pub fn quiet_compaction(&self) -> bool {
        match self.record.running_turn() {
            Some(turn) => turn.kind == Some(TurnKind::CacheCompaction),
            None => self.compacting && self.auto == Some(TurnKind::CacheCompaction),
        }
    }

    fn activity(&self) -> lifecycle::Activity {
        lifecycle::Activity {
            status: self.record.meta.status,
            last_activity_at: self.record.last_activity(),
            waiting: !self.approvals.is_empty(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Command {
    /// A new, empty chat (not stored until its first message).
    Create {
        id: ThreadId,
        settings: SettingsPatch,
    },
    /// A chat read from the store.
    Insert(Box<ThreadRecord>),
    /// `client_id` becomes the message id: sending it again does nothing.
    Send {
        thread: ThreadId,
        client_id: String,
        text: String,
        context: Vec<ContextRecord>,
        workspace: Option<String>,
    },
    /// `Send` with images, already stored in the chat's image folder
    /// (`images/<thread>/<file>`); the text may then be empty.
    SendImages {
        thread: ThreadId,
        client_id: String,
        text: String,
        context: Vec<ContextRecord>,
        workspace: Option<String>,
        images: Vec<ChatImage>,
    },
    /// `Send` with other files too, already stored in the chat's file folder
    /// (`files/<thread>/<file>`) or named by path (a folder); the text may
    /// then be empty. Claude's PDFs are planned as documents here
    /// (`attachments::plan_documents`).
    SendFiles {
        thread: ThreadId,
        client_id: String,
        text: String,
        context: Vec<ContextRecord>,
        workspace: Option<String>,
        images: Vec<ChatImage>,
        files: Vec<ChatFile>,
    },
    Interrupt {
        thread: ThreadId,
    },
    /// Starts a Claude chat's session before its first Send (D3: its 245 ms
    /// start is hidden behind the composer's focus or the provider's choice).
    /// Codex starts in 20 ms and waits for Send.
    Prestart {
        thread: ThreadId,
    },
    Respond {
        thread: ThreadId,
        request: String,
        decision: ApprovalDecision,
        answers: Option<QuestionAnswers>,
    },
    Configure {
        thread: ThreadId,
        patch: SettingsPatch,
    },
    Rename {
        thread: ThreadId,
        title: String,
    },
    Organize {
        thread: ThreadId,
        action: OrganizeAction,
    },
    Compact {
        thread: ThreadId,
    },
    Delete {
        thread: ThreadId,
    },
    /// Leaves memory (its session is retired); the stored chat stays.
    Unload {
        thread: ThreadId,
    },
    /// A follow-up for after the reply under way (or a compaction); sent at
    /// once when nothing runs.
    Queue {
        thread: ThreadId,
        item: QueuedMessage,
    },
    /// Takes a queued message back (to edit it, or a held queue to the composer).
    Unqueue {
        thread: ThreadId,
        id: String,
    },
    /// Moves a queued message before `before`, or to the end.
    Requeue {
        thread: ThreadId,
        id: String,
        before: Option<String>,
    },
    /// Sends a message into the running reply (`item.id` becomes the message id).
    Steer {
        thread: ThreadId,
        item: QueuedMessage,
    },
    /// Steers with a queued message.
    SteerQueued {
        thread: ThreadId,
        id: String,
    },
    /// "Edit from here": the chat goes back to before this user message,
    /// in the record, the agent's history and the conversation note.
    Rewind {
        thread: ThreadId,
        message: String,
    },
    /// "Fork from here": a new chat `id` with the conversation through this
    /// message's turn, the agent's history forked with it.
    Fork {
        thread: ThreadId,
        message: String,
        id: ThreadId,
    },
    /// Stops one of the chat's tasks: a subagent or a background command.
    StopTask {
        thread: ThreadId,
        task: String,
    },
    /// Stops all the chat's background work (the banner's Stop).
    StopBackground {
        thread: ThreadId,
    },
    /// Names the chat again from its conversation (the chat list's
    /// Regenerate title). Only the title changes; its note keeps its name.
    RegenerateTitle {
        thread: ThreadId,
    },
    /// The usage-limit banner's choices (T3's `limitRecovery`): resume at
    /// reset, and snooze (settle) the chat until then. `None` leaves one as is.
    LimitRecovery {
        thread: ThreadId,
        resume: Option<bool>,
        snooze: Option<bool>,
    },
    /// The reset of the limit that stopped the chat has passed (the app's
    /// timer, at launch too): a snoozed chat wakes, and one set to resume
    /// sends "Continue where you left off."
    LimitReset {
        thread: ThreadId,
    },
    /// A compaction the app starts by itself (`engine::idle`):
    /// `CacheCompaction` just before the prompt cache expires (checked again
    /// as of `at`), `ReturnCompaction` before sending to a chat idle past it.
    AutoCompact {
        thread: ThreadId,
        kind: TurnKind,
        at: Millis,
    },
    /// Marks a chat as started by another chat's agent, or run by a
    /// schedule (`Some(None)` clears one; `engine::delegation`).
    SetOrigin {
        thread: ThreadId,
        delegated: Option<Option<crate::delegation::DelegatedFrom>>,
        scheduled: Option<Option<crate::delegation::ScheduledBy>>,
    },
    /// The parent's record of a chat its agent started, added or replaced.
    Delegated {
        thread: ThreadId,
        agent: Box<Subagent>,
    },
    /// Gives a chat a role (`None` clears it): the role's instructions
    /// (`EngineConfig::roles`) join the standing ones from its next session.
    SetRole {
        thread: ThreadId,
        role: Option<String>,
    },
    /// A started chat changed: its parent's record follows, and its end
    /// may wake the parent (`engine::delegation`).
    Settle {
        thread: ThreadId,
    },
    /// Ends the chat's agent session, so the next message starts a new one
    /// (with MCP servers as they are now); refused while a reply runs.
    RestartSession {
        thread: ThreadId,
    },
}

/// What views need to redraw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThreadChange {
    Meta(ThreadId),
    /// Messages, activities or turns were added, replaced or removed.
    Timeline(ThreadId),
    /// Only this message's text grew.
    Delta {
        thread: ThreadId,
        message: String,
    },
    Requests(ThreadId),
    /// The queue of follow-ups changed.
    Queue(ThreadId),
    Removed(ThreadId),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    StartSession {
        thread: ThreadId,
        generation: u64,
        spec: SessionSpec,
        id: EffectId,
    },
    RetireSession {
        thread: ThreadId,
        generation: u64,
    },
    /// Calls on a session run in order, after its start.
    Provider {
        thread: ThreadId,
        generation: u64,
        call: ProviderCall,
        id: EffectId,
    },
    Journal {
        thread: ThreadId,
        entries: Vec<JournalEntry>,
        sync: bool,
    },
    /// Appends what's finished to the chat's note (the record is read from the engine).
    WriteNote {
        thread: ThreadId,
        id: EffectId,
    },
    /// Cuts the conversation note before your `keep`th message (a rewind).
    CutNote {
        thread: ThreadId,
        keep: usize,
    },
    /// The chat's files go (its note stays).
    Delete {
        thread: ThreadId,
    },
    /// Generates a title with the chat's provider; reports [`EffectResult::Title`].
    GenerateTitle {
        thread: ThreadId,
        id: EffectId,
        request: TitleRequest,
    },
    /// Reports `Done(Ok)` after `after_ms` (Stop's deadline).
    Timer {
        thread: ThreadId,
        id: EffectId,
        after_ms: u64,
    },
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub changes: Vec<ThreadChange>,
    pub effects: Vec<Effect>,
    /// A command that couldn't run, in words for the user.
    pub error: Option<String>,
}

impl Outcome {
    fn fail(message: impl Into<String>) -> Outcome {
        Outcome { error: Some(message.into()), ..Default::default() }
    }
}

struct SessionBook {
    generation: u64,
    key: String,
    used: Millis,
}

enum Pending {
    Start {
        thread: ThreadId,
        generation: u64,
    },
    Send {
        thread: ThreadId,
        message: String,
        generation: u64,
    },
    /// Stop's deadline: the reply stopped then (the last message you sent)
    /// must have ended by now.
    Stop {
        thread: ThreadId,
        last_user: Option<String>,
    },
    Respond {
        thread: ThreadId,
    },
    Compact {
        thread: ThreadId,
    },
    Other,
    Note {
        thread: ThreadId,
    },
    Steer {
        thread: ThreadId,
        item: QueuedMessage,
        turn: String,
    },
    Rewind {
        thread: ThreadId,
        message: String,
    },
    Title {
        thread: ThreadId,
    },
    /// A call whose failure is told by what it was for ("stop the reply").
    Call {
        what: &'static str,
    },
}

pub struct ChatEngine {
    config: EngineConfig,
    clock: Box<dyn Clock>,
    threads: HashMap<ThreadId, ThreadState>,
    sessions: HashMap<ThreadId, SessionBook>,
    pending: HashMap<EffectId, Pending>,
    /// One note write at a time per chat; another turn while one runs writes again after it.
    notes: HashMap<ThreadId, bool>,
    /// New chats whose first note write waits for their generated title.
    deferred_notes: std::collections::HashSet<ThreadId>,
    /// Each provider's account limits as last reported (never stored).
    limits: HashMap<ProviderId, crate::limits::AccountLimits>,
    next_effect: EffectId,
    next_generation: u64,
    counter: u64,
    last_now: Millis,
    out: Outcome,
}

impl ChatEngine {
    pub fn new(config: EngineConfig, clock: Box<dyn Clock>) -> Self {
        ChatEngine {
            config,
            clock,
            threads: HashMap::new(),
            sessions: HashMap::new(),
            pending: HashMap::new(),
            notes: HashMap::new(),
            deferred_notes: Default::default(),
            limits: HashMap::new(),
            next_effect: 1,
            next_generation: 1,
            counter: 0,
            last_now: 0,
            out: Outcome::default(),
        }
    }

    /// A provider's account limits, as its sessions or /usage last reported them.
    pub fn limits(&self, provider: ProviderId) -> Option<&crate::limits::AccountLimits> {
        self.limits.get(&provider)
    }

    /// /usage's reading of a provider's limits (it replaces what streamed in).
    pub fn set_limits(&mut self, provider: ProviderId, limits: crate::limits::AccountLimits) {
        self.limits.insert(provider, limits);
    }

    /// What a chat's last stop by a usage limit was, if any.
    pub fn limit_stop(&self, thread: &str) -> Option<crate::limits::UsageLimitStop> {
        self.threads.get(thread)?.record.meta.usage_limit()
    }

    pub fn config(&self) -> &EngineConfig {
        &self.config
    }

    pub fn thread(&self, id: &str) -> Option<&ThreadState> {
        self.threads.get(id)
    }

    pub fn threads(&self) -> impl Iterator<Item = &ThreadState> {
        self.threads.values()
    }

    /// The record as it is now; cheap (messages and activities are shared).
    pub fn snapshot(&self, id: &str) -> Option<ThreadRecord> {
        self.threads.get(id).map(|t| t.record.clone())
    }

    /// The generation of a chat's live session, if any.
    pub fn session(&self, id: &str) -> Option<u64> {
        self.sessions.get(id).map(|s| s.generation)
    }

    /// The clock, strictly increasing: items ingested in one batch keep
    /// their order when the timeline sorts them by time (a thought before
    /// the reply that streamed after it in the same millisecond).
    fn now(&mut self) -> Millis {
        let now = self.clock.now().max(self.last_now + 1);
        self.last_now = now;
        now
    }

    fn take(&mut self) -> Outcome {
        std::mem::take(&mut self.out)
    }

    /// Puts an inner command's outcome back into the one being built.
    fn absorb(&mut self, outcome: Outcome) {
        for change in outcome.changes {
            self.changed(change);
        }
        self.out.effects.extend(outcome.effects);
        if outcome.error.is_some() {
            self.out.error = outcome.error;
        }
    }

    fn effect_id(&mut self, pending: Pending) -> EffectId {
        let id = self.next_effect;
        self.next_effect += 1;
        self.pending.insert(id, pending);
        id
    }

    fn unique(&mut self, prefix: &str) -> String {
        self.counter += 1;
        format!("{prefix}:{}-{}", self.now(), self.counter)
    }

    fn changed(&mut self, change: ThreadChange) {
        if !self.out.changes.contains(&change) {
            self.out.changes.push(change);
        }
    }

    fn journal(&mut self, thread: &str, entries: Vec<JournalEntry>, sync: bool) {
        if entries.is_empty() {
            return;
        }
        // Chats are stored from their first message.
        if self.threads.get(thread).is_some_and(|t| t.record.messages.is_empty() && t.record.turns.is_empty()) {
            return;
        }
        if let Some(Effect::Journal { thread: last, entries: batch, sync: was }) = self.out.effects.last_mut()
            && last == thread
        {
            batch.extend(entries);
            *was |= sync;
            return;
        }
        self.out.effects.push(Effect::Journal { thread: thread.to_owned(), entries, sync });
    }

    /// Bumps the version and `updatedAt`; returns the meta entry for the journal.
    fn touch(&mut self, thread: &str) -> Option<JournalEntry> {
        let now = self.now();
        let state = self.threads.get_mut(thread)?;
        state.version += 1;
        state.record.meta.updated_at = now;
        Some(JournalEntry::Meta { meta: state.record.meta.clone() })
    }

    fn meta_changed(&mut self, thread: &str, sync: bool) {
        if let Some(entry) = self.touch(thread) {
            self.journal(thread, vec![entry], sync);
            self.changed(ThreadChange::Meta(thread.to_owned()));
        }
    }

    // ---- commands ----

    pub fn command(&mut self, command: Command) -> Outcome {
        match command {
            Command::Create { id, settings } => return self.create(id, settings),
            Command::Insert(record) => return self.insert(*record),
            Command::Send { thread, client_id, text, context, workspace } => {
                return self.send(&thread, client_id, text, context, workspace, Vec::new(), Vec::new());
            }
            Command::SendImages { thread, client_id, text, context, workspace, images } => {
                return self.send(&thread, client_id, text, context, workspace, images, Vec::new());
            }
            Command::SendFiles { thread, client_id, text, context, workspace, images, files } => {
                return self.send(&thread, client_id, text, context, workspace, images, files);
            }
            Command::Interrupt { thread } => {
                // Chats it waits on in a tool call stop with it.
                self.stop_waited(&thread);
                return self.interrupt(&thread);
            }
            Command::Prestart { thread } => {
                if self.threads.get(&thread).is_some_and(|t| t.record.provider() == ProviderId::Claude && !t.record.meta.status.busy()) {
                    self.ensure_session(&thread);
                }
            }
            Command::Respond { thread, request, decision, answers } => return self.respond(&thread, request, decision, answers),
            Command::Configure { thread, patch } => return self.configure(&thread, patch),
            Command::Rename { thread, title } => {
                let clean: String = title.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect();
                if let Some(state) = self.threads.get_mut(&thread)
                    && !clean.is_empty()
                {
                    state.record.meta.title = clean;
                    // The user's title wins: a title still being generated
                    // is dropped, and the first note waits no longer.
                    if let Some(titling) = state.titling.as_mut() {
                        titling.first = false;
                    }
                    self.meta_changed(&thread, true);
                    if self.deferred_notes.remove(&thread) {
                        self.write_note(&thread);
                    }
                }
            }
            Command::Organize { thread, action } => {
                let now = self.now();
                if let Some(state) = self.threads.get_mut(&thread) {
                    state.record.meta.lifecycle = lifecycle::organize(&state.record.meta.lifecycle, state.activity(), action, now);
                    self.meta_changed(&thread, true);
                }
            }
            Command::Compact { thread } => return self.compact(&thread),
            Command::Delete { thread } => {
                // Its agents' chats go with it (chats its agent started stay in the list).
                let children: Vec<String> = self
                    .threads
                    .get(&thread)
                    .map(|t| t.record.meta.subagents.iter().filter(|a| !a.is_chat()).filter_map(|a| a.child.clone()).collect())
                    .unwrap_or_default();
                for child in children {
                    if self.threads.remove(&child).is_some() {
                        self.out.effects.push(Effect::Delete { thread: child.clone() });
                        self.changed(ThreadChange::Removed(child));
                    }
                }
                self.deferred_notes.remove(&thread);
                if self.threads.remove(&thread).is_some() {
                    self.retire(&thread);
                    self.out.effects.push(Effect::Delete { thread: thread.clone() });
                    self.changed(ThreadChange::Removed(thread));
                }
            }
            Command::Unload { thread } => {
                if self.unloadable(&thread) {
                    self.retire(&thread);
                    self.threads.remove(&thread);
                }
            }
            Command::Queue { thread, item } => {
                if let Some(state) = self.threads.get_mut(&thread)
                    && !state.record.meta.queued.iter().any(|q| q.id == item.id)
                {
                    state.record.meta.queued.push(item);
                    self.meta_changed(&thread, true);
                    self.changed(ThreadChange::Queue(thread.clone()));
                    self.drain(&thread);
                }
            }
            Command::Unqueue { thread, id } => {
                if let Some(state) = self.threads.get_mut(&thread) {
                    let before = state.record.meta.queued.len();
                    state.record.meta.queued.retain(|q| q.id != id);
                    if state.record.meta.queued.is_empty() {
                        state.held = false;
                    }
                    if state.record.meta.queued.len() != before {
                        self.meta_changed(&thread, true);
                        self.changed(ThreadChange::Queue(thread));
                    }
                }
            }
            Command::Requeue { thread, id, before } => {
                if let Some(state) = self.threads.get_mut(&thread)
                    && let Some(at) = state.record.meta.queued.iter().position(|q| q.id == id)
                    && before.as_ref() != Some(&id)
                {
                    let item = state.record.meta.queued.remove(at);
                    let to = before
                        .and_then(|b| state.record.meta.queued.iter().position(|q| q.id == b))
                        .unwrap_or(state.record.meta.queued.len());
                    let moved = to != at;
                    state.record.meta.queued.insert(to, item);
                    if moved {
                        self.meta_changed(&thread, true);
                        self.changed(ThreadChange::Queue(thread));
                    }
                }
            }
            Command::Steer { thread, item } => return self.steer(&thread, item),
            Command::SteerQueued { thread, id } => {
                let Some(state) = self.threads.get_mut(&thread) else { return self.take() };
                let Some(at) = state.record.meta.queued.iter().position(|q| q.id == id) else { return self.take() };
                let item = state.record.meta.queued.remove(at);
                self.meta_changed(&thread, true);
                self.changed(ThreadChange::Queue(thread.clone()));
                let outcome = self.steer(&thread, item);
                self.absorb(outcome);
            }
            Command::Rewind { thread, message } => return self.rewind(&thread, &message),
            Command::Fork { thread, message, id } => return self.fork(&thread, &message, id),
            Command::StopTask { thread, task } => {
                if self.stop_delegated(&thread, &task) {
                    return self.take();
                }
                return self.stop_tasks(&thread, vec![task]);
            }
            Command::StopBackground { thread } => {
                let tasks: Vec<String> =
                    self.threads.get(&thread).map(|t| t.background.iter().map(|b| b.id.clone()).collect()).unwrap_or_default();
                return self.stop_tasks(&thread, tasks);
            }
            Command::RegenerateTitle { thread } => return self.regenerate_title(&thread),
            Command::LimitRecovery { thread, resume, snooze } => self.limit_recovery(&thread, resume, snooze),
            Command::LimitReset { thread } => self.limit_reset(&thread),
            Command::AutoCompact { thread, kind, at } => return self.auto_compact(&thread, kind, at),
            Command::SetOrigin { thread, delegated, scheduled } => self.set_origin(&thread, delegated, scheduled),
            Command::Delegated { thread, agent } => self.delegated(&thread, *agent),
            Command::SetRole { thread, role } => self.set_role(&thread, role),
            Command::Settle { thread } => self.settle(&thread),
            Command::RestartSession { thread } => return self.restart_session(&thread),
        }
        self.take()
    }

    fn create(&mut self, id: ThreadId, patch: SettingsPatch) -> Outcome {
        let now = self.now();
        let settings = patch_settings(&ChatSettings { mode: patch.mode.unwrap_or_default(), ..Default::default() }, &patch);
        let meta = ThreadMeta {
            id: id.clone(),
            vault: self.config.vault.clone(),
            title: "New chat".into(),
            created_at: now,
            updated_at: now,
            settings,
            provider_thread_id: None,
            status: ThreadStatus::Idle,
            error: None,
            note: None,
            usage: None,
            start: None,
            forked_from: None,
            links_migrated: true,
            queued: Vec::new(),
            subagents: Vec::new(),
            subagent_of: None,
            lifecycle: Lifecycle::default(),
            extra: Default::default(),
        };
        let record = ThreadRecord { meta, messages: Vec::new(), activities: Vec::new(), turns: Vec::new() };
        self.threads.insert(
            id.clone(),
            ThreadState {
                record,
                approvals: Vec::new(),
                compacting: false,
                version: 1,
                held: false,
                background: Vec::new(),
                titling: None,
                auto: None,
                skipping: false,
                prompt_cache: None,
                by_message: Vec::new(),
                goal: None,
            },
        );
        self.changed(ThreadChange::Meta(id));
        self.take()
    }

    fn insert(&mut self, mut record: ThreadRecord) -> Outcome {
        let id = record.meta.id.clone();
        if self.threads.contains_key(&id) {
            return self.take();
        }
        let mut recovered = recover(&mut record);
        // Agents that ran inside its session ended with the app; only chats
        // an agent started run on their own.
        if end_session_agents(&mut record) {
            recovered.get_or_insert_with(Vec::new);
        }
        let needs_note = record.meta.note.is_none() && !record.messages.is_empty();
        // A queue saved before the app closed comes back to the composer; it never sends by itself.
        let held = !record.meta.queued.is_empty();
        // Questions asked before the app closed come back, answered by your next message.
        let questions = record.meta.pending_questions();
        let by_message = questions.iter().map(|q| q.request_id.clone()).collect();
        let approvals = questions.iter().map(crate::questions::StoredQuestion::approval).collect();
        self.threads.insert(
            id.clone(),
            ThreadState {
                record,
                approvals,
                compacting: false,
                version: 1,
                held,
                background: Vec::new(),
                titling: None,
                auto: None,
                skipping: false,
                prompt_cache: None,
                by_message,
                goal: None,
            },
        );
        if let Some(mut entries) = recovered {
            entries.push(JournalEntry::Meta { meta: self.threads[&id].record.meta.clone() });
            self.journal(&id, entries, true);
        }
        if needs_note {
            self.write_note(&id);
        }
        self.changed(ThreadChange::Meta(id.clone()));
        self.changed(ThreadChange::Timeline(id));
        self.take()
    }

    #[allow(clippy::too_many_arguments)]
    fn send(
        &mut self,
        thread: &str,
        client_id: String,
        text: String,
        context: Vec<ContextRecord>,
        workspace: Option<String>,
        images: Vec<ChatImage>,
        mut files: Vec<ChatFile>,
    ) -> Outcome {
        let now = self.now();
        let Some(state) = self.threads.get_mut(thread) else { return Outcome::fail("This chat no longer exists.") };
        if state.record.messages.iter().any(|m| m.id == client_id) {
            return self.take();
        }
        let agent = state.record.provider().name();
        // A message sent during the app's own compaction goes past it (T3 ad068d7c9).
        if state.quiet_compaction() {
            let item = QueuedMessage { id: client_id, text, context, workspace, images, files, compact: false };
            return self.skip_compaction(thread, item);
        }
        if state.record.meta.status.busy() {
            return Outcome::fail(format!("{agent} is still replying. Stop it or wait before sending another message."));
        }
        if text.trim().is_empty() && images.is_empty() && files.is_empty() {
            return Outcome::fail("Write a message first.");
        }
        // `/goal …` is a command to Codex, not a prompt (`goals`).
        let goal = if state.record.provider() == ProviderId::Codex {
            crate::goals::parse(&text, !images.is_empty() || !files.is_empty())
        } else {
            None
        };
        match &goal {
            Some(crate::goals::GoalCall::Set(objective)) if objective.chars().count() > crate::goals::MAX_OBJECTIVE_CHARS => {
                return Outcome::fail(format!("A goal can be at most {} characters.", crate::goals::MAX_OBJECTIVE_CHARS));
            }
            Some(crate::goals::GoalCall::Resume) if state.goal.is_none() => return self.goal_notice(thread, "No goal is set."),
            Some(call @ (crate::goals::GoalCall::Show | crate::goals::GoalCall::Clear | crate::goals::GoalCall::Pause)) => {
                return self.goal_command(thread, call.clone());
            }
            _ => {}
        }
        let Some(state) = self.threads.get_mut(thread) else { return self.take() };
        // Claude reads PDFs as documents while the conversation's budget lasts.
        if state.record.provider() == ProviderId::Claude {
            crate::attachments::plan_documents(state.record.messages.iter().flat_map(|m| m.files.iter().flatten()), &mut files);
        } else {
            files.iter_mut().for_each(|f| f.document = None);
        }
        let message = ChatMessage {
            id: client_id.clone(),
            role: Role::User,
            text: text.clone(),
            created_at: now,
            turn_id: None,
            streaming: None,
            steer: None,
            context: Some(context.clone()),
            workspace: workspace.clone(),
            images: (!images.is_empty()).then(|| images.clone()),
            files: (!files.is_empty()).then(|| files.clone()),
        };
        let first = state.record.messages.is_empty();
        // Sending is real activity: a settled chat wakes.
        state.record.meta.lifecycle = lifecycle::wake(&state.record.meta.lifecycle, state.activity(), now);
        state.record.meta.status = ThreadStatus::Starting;
        state.record.meta.error = None;
        // A message sent by hand (or the resume itself) ends a limit's schedule.
        state.record.meta.set_usage_limit(None);
        if state.record.messages.is_empty() {
            state.record.meta.title = if !text.trim().is_empty() {
                instructions::title_from(&text)
            } else if images.is_empty() && files.len() == 1 {
                files[0].name.clone()
            } else if images.is_empty() {
                "Files".to_owned()
            } else if images.len() == 1 {
                "Image".to_owned()
            } else {
                "Images".to_owned()
            };
        }
        state.record.messages.push(Arc::new(message.clone()));
        let settings = state.record.meta.settings.clone();
        let meta = self.touch(thread).unwrap();
        self.journal(thread, vec![JournalEntry::Message { message }, meta], true);
        self.changed(ThreadChange::Meta(thread.to_owned()));
        self.changed(ThreadChange::Timeline(thread.to_owned()));
        let generation = self.ensure_session(thread);
        let body =
            if text.trim().is_empty() && images.is_empty() && !files.is_empty() { crate::attachments::FILES_ONLY_PROMPT } else { &text };
        let input = TurnInput {
            text: instructions::turn_text(body, &context, workspace.as_deref(), !images.is_empty()),
            mode: settings.mode,
            model: turn_model(&settings),
            effort: settings.effort.clone(),
            // File names in the chat's image folder; the service makes them paths.
            images: images.iter().map(|image| image.file.clone()).collect(),
            files: files.iter().map(crate::attachments::turn_file).collect(),
            client_id: Some(client_id.clone()),
        };
        let id = self.effect_id(Pending::Send { thread: thread.to_owned(), message: client_id, generation });
        // Setting or resuming a goal starts its first turn with this message's settings.
        let call = match goal {
            Some(call) => ProviderCall::Goal { call, input: Some(input) },
            None => ProviderCall::SendTurn(input),
        };
        self.out.effects.push(Effect::Provider { thread: thread.to_owned(), generation, call, id });
        if first {
            self.first_title(thread, &text, &images);
        }
        self.take()
    }

    /// A new chat's first message keeps its words as a provisional title
    /// while a title is generated beside the reply (T3 Code's initial
    /// thread title). Forks, agents' chats and imported chats never come
    /// here: they start with messages. Claude's one-shot run reads text
    /// only, so a chat that starts with pictures alone keeps "Image" when
    /// Claude writes its titles.
    fn first_title(&mut self, thread: &str, text: &str, images: &[ChatImage]) {
        if !self.config.generated_titles {
            return;
        }
        let Some(state) = self.threads.get(thread) else { return };
        let meta = &state.record.meta;
        if meta.forked_from.is_some() || meta.subagent_of.is_some() {
            return;
        }
        let text_model = self.title_model(meta.settings.provider());
        let provider = text_model.provider;
        let message = crate::context::plain_prompt(text);
        let files: Vec<String> =
            if provider == ProviderId::Codex { images.iter().map(|image| image.file.clone()).collect() } else { Vec::new() };
        if message.trim().is_empty() && files.is_empty() {
            return;
        }
        let prompt = instructions::title_prompt(&message, images.len(), self.config.title_instructions.as_deref());
        let from = meta.title.clone();
        self.start_title(
            thread,
            TitleRequest {
                provider,
                model: Some(text_model.model),
                effort: text_model.effort,
                prompt,
                images: files,
                timeout_ms: FIRST_TITLE_TIMEOUT_MS,
            },
            from,
            true,
        );
    }

    /// The model a chat on `provider` writes titles with: the configured
    /// one, else the chat provider's cheap model.
    fn title_model(&self, provider: ProviderId) -> crate::text_generation::TextModel {
        self.config.text_model.clone().unwrap_or_else(|| crate::text_generation::TextModel::default_for(provider))
    }

    fn start_title(&mut self, thread: &str, request: TitleRequest, from: String, first: bool) {
        let id = self.effect_id(Pending::Title { thread: thread.to_owned() });
        if let Some(state) = self.threads.get_mut(thread) {
            state.titling = Some(Titling { effect: id, from, first });
        }
        self.out.effects.push(Effect::GenerateTitle { thread: thread.to_owned(), id, request });
        self.changed(ThreadChange::Meta(thread.to_owned()));
    }

    /// Regenerate title: the conversation so far, with the title it has.
    fn regenerate_title(&mut self, thread: &str) -> Outcome {
        let Some(state) = self.threads.get(thread) else { return Outcome::fail("This chat no longer exists.") };
        if state.titling.is_some() || state.record.meta.subagent_of.is_some() {
            return self.take();
        }
        let messages: Vec<(bool, String)> = state
            .record
            .messages
            .iter()
            .filter(|m| !m.is_streaming())
            .map(|m| match m.role {
                Role::User => (true, crate::context::plain_prompt(&m.text)),
                Role::Assistant => (false, m.text.clone()),
            })
            .collect();
        if messages.iter().all(|(_, text)| text.trim().is_empty()) {
            return Outcome::fail("Send a message before generating a title.");
        }
        let from = state.record.meta.title.clone();
        let text_model = self.title_model(state.record.provider());
        let prompt =
            instructions::retitle_prompt(&from, &instructions::title_conversation(&messages), self.config.title_instructions.as_deref());
        self.start_title(
            thread,
            TitleRequest {
                provider: text_model.provider,
                model: Some(text_model.model),
                effort: text_model.effort,
                prompt,
                images: Vec::new(),
                timeout_ms: RETITLE_TIMEOUT_MS,
            },
            from,
            false,
        );
        self.take()
    }

    /// Whether new chats generate their titles, and the user's instructions for them.
    pub fn set_titles(&mut self, generated: bool, instructions: Option<String>) {
        self.config.generated_titles = generated;
        self.config.title_instructions = instructions;
    }

    /// The model titles are written with (`None`: each chat's own provider's cheap model).
    pub fn set_text_model(&mut self, model: Option<crate::text_generation::TextModel>) {
        self.config.text_model = model;
    }

    /// A title run ended: the title is used if the chat still has the one it
    /// started from; then a first note that waited for it is written.
    fn title_done(&mut self, thread: &str, effect: EffectId, result: EffectResult) {
        let Some(state) = self.threads.get_mut(thread) else {
            self.deferred_notes.remove(thread);
            return;
        };
        let Some(titling) = state.titling.take_if(|t| t.effect == effect) else { return };
        let title = match &result {
            EffectResult::Title(Ok(raw)) => instructions::sanitize_title(raw),
            _ => None,
        };
        match title {
            Some(title) if state.record.meta.title == titling.from && title != titling.from => {
                state.record.meta.title = title;
                self.meta_changed(thread, true);
            }
            _ => self.changed(ThreadChange::Meta(thread.to_owned())),
        }
        if self.deferred_notes.remove(thread) {
            self.write_note(thread);
        }
    }

    /// What a live session was started with that it cannot change later; a
    /// difference restarts it. Codex reads everything per turn.
    fn session_key(settings: &ChatSettings) -> String {
        match settings.provider() {
            ProviderId::Codex => "codex".into(),
            // OpenCode takes the model and its variant with each prompt.
            ProviderId::OpenCode => "opencode".into(),
            // Antigravity switches model and thinking level within its session.
            ProviderId::Antigravity => "antigravity".into(),
            ProviderId::Claude => format!("claude:{:?}:{:?}:{:?}", settings.effort, settings.fast, settings.thinking),
        }
    }

    /// The session key with this engine's Claude auto-compact size, a launch flag too.
    fn key_of(&self, settings: &ChatSettings) -> String {
        match settings.provider() {
            ProviderId::Codex | ProviderId::OpenCode | ProviderId::Antigravity => Self::session_key(settings),
            ProviderId::Claude => format!("{}:{:?}", Self::session_key(settings), self.config.auto_compact),
        }
    }

    /// The roles' instructions for sessions started from now on.
    pub fn set_roles(&mut self, roles: std::collections::HashMap<String, std::sync::Arc<str>>) {
        self.config.roles = roles;
    }

    /// The app tools' instructions for sessions started from now on.
    pub fn set_tool_guide(&mut self, guide: Option<std::sync::Arc<str>>) {
        self.config.tools = guide;
    }

    pub fn set_auto_compact(&mut self, tokens: Option<i64>) {
        self.config.auto_compact = tokens;
    }

    /// The chat's session, started if needed; retires the least recently
    /// used idle sessions beyond the cap.
    fn ensure_session(&mut self, thread: &str) -> u64 {
        let now = self.now();
        let state = &self.threads[thread];
        let key = self.key_of(&state.record.meta.settings);
        // A session running background work keeps going with what it was
        // started with: a restart would end that work (T3 `6049196c5`).
        let background = self.background_work(thread);
        if let Some(book) = self.sessions.get_mut(thread) {
            if book.key == key || background {
                book.used = now;
                return book.generation;
            }
            self.retire(thread);
        }
        let mut idle: Vec<(ThreadId, Millis)> = self
            .sessions
            .iter()
            .filter(|(id, _)| {
                self.threads.get(*id).is_none_or(|t| !t.record.meta.status.busy() && t.approvals.is_empty()) && !self.background_work(id)
            })
            .map(|(id, book)| (id.clone(), book.used))
            .collect();
        idle.sort_by_key(|(_, used)| *used);
        let excess = (self.sessions.len() + 1).saturating_sub(self.config.max_idle_sessions);
        for (id, _) in idle.into_iter().take(excess) {
            self.retire(&id);
        }
        let state = &self.threads[thread];
        let meta = &state.record.meta;
        let fork = meta.start.as_ref().and_then(|s| s.fork.clone());
        // A session that never ran a turn has no history to resume (a prestarted
        // Claude session saves nothing until its first message).
        let history = !state.record.turns.is_empty();
        let spec = SessionSpec {
            provider: meta.settings.provider(),
            cwd: self.config.vault.clone(),
            settings: meta.settings.clone(),
            resume: if fork.is_some() || !history { None } else { meta.provider_thread_id.clone() },
            resume_at: meta.start.as_ref().and_then(|s| s.resume_at.clone()),
            fork,
            instructions: {
                // A chat with a role is one of Learn's: Learn's standing instructions, then the role's.
                match meta.role().and_then(|role| self.config.roles.get(&role).cloned()) {
                    Some(role) => {
                        format!("{}\n\n{role}", instructions::learn_instructions(&self.config.vault, self.config.tools.as_deref()))
                    }
                    None => instructions::developer_instructions(&self.config.vault, self.config.tools.as_deref()),
                }
            },
            auto_compact: self.config.auto_compact.filter(|_| meta.settings.provider() == ProviderId::Claude),
            read_dirs: Vec::new(),
            // Antigravity can't cut or fork its history (ACP has neither): a
            // session it starts afresh for a chat with replies is told them.
            history: (meta.settings.provider() == ProviderId::Antigravity && history).then(|| replay_history(&state.record)),
        };
        let generation = self.next_generation;
        self.next_generation += 1;
        self.sessions.insert(thread.to_owned(), SessionBook { generation, key, used: now });
        let id = self.effect_id(Pending::Start { thread: thread.to_owned(), generation });
        self.out.effects.push(Effect::StartSession { thread: thread.to_owned(), generation, spec, id });
        generation
    }

    /// Ends a chat's session; its background work and agents end with it.
    fn retire(&mut self, thread: &str) {
        if let Some(book) = self.sessions.remove(thread) {
            self.out.effects.push(Effect::RetireSession { thread: thread.to_owned(), generation: book.generation });
            if self.background_work(thread) {
                self.end_tasks(thread, SubagentStatus::Stopped);
            }
        }
    }

    /// The chat's session runs background commands or agents of its own
    /// (not chats its agent started, which have sessions of their own).
    fn background_work(&self, thread: &str) -> bool {
        self.threads
            .get(thread)
            .is_some_and(|t| !t.background.is_empty() || t.record.meta.subagents.iter().any(|a| a.status.active() && !a.is_chat()))
    }

    /// Asks the session to stop the reply, and arms Stop's deadline: a reply
    /// that hasn't ended [`STOP_DEADLINE_MS`] later is ended here (T3
    /// `6b1245cce`, `5f2c27e70`).
    fn send_interrupt(&mut self, thread: &str, generation: u64) {
        let id = self.effect_id(Pending::Call { what: "stop the reply" });
        self.out.effects.push(Effect::Provider { thread: thread.to_owned(), generation, call: ProviderCall::Interrupt, id });
        let Some(state) = self.threads.get(thread) else { return };
        let replying = state.record.meta.status.busy() || state.record.running_turn().is_some();
        // One deadline per reply stopped: an earlier reply's still waiting doesn't count.
        let last_user = last_user_message(&state.record);
        let armed = self.pending.values().any(|p| matches!(p, Pending::Stop { thread: t, last_user: l } if t == thread && *l == last_user));
        if replying && !armed {
            let id = self.effect_id(Pending::Stop { thread: thread.to_owned(), last_user });
            self.out.effects.push(Effect::Timer { thread: thread.to_owned(), id, after_ms: STOP_DEADLINE_MS });
        }
    }

    /// Stop's deadline passed. If the reply stopped then still runs (the
    /// agent ignored or lost the interrupt, or its turn already ended and
    /// we missed it), it ends here as stopped and the session is ended
    /// (its process group stopped), so the next message starts afresh.
    fn stop_overdue(&mut self, thread: &str, last_user: Option<String>) {
        let Some(state) = self.threads.get(thread) else { return };
        let record = &state.record;
        if !(record.meta.status.busy() || record.running_turn().is_some()) || last_user_message(record) != last_user {
            return;
        }
        let name = record.provider().name();
        let mut running: Vec<(Millis, String)> =
            record.turns.iter().filter(|t| t.state == TurnState::Running).map(|t| (t.started_at, t.id.clone())).collect();
        running.sort();
        self.retire(thread);
        if let Some(state) = self.threads.get_mut(thread)
            && !state.approvals.is_empty()
        {
            state.approvals.clear();
            state.by_message.clear();
            self.changed(ThreadChange::Requests(thread.to_owned()));
            self.questions_changed(thread);
        }
        let id = self.unique("notice");
        let turn = running.last().map(|(_, t)| t.clone());
        self.upsert_activity(
            thread,
            id,
            turn,
            ActivityKind::Notice,
            ActivityStatus::Completed,
            format!(
                "{name} didn’t stop within {} seconds, so its session was ended. Your next message starts it again.",
                STOP_DEADLINE_MS / 1000
            ),
            |_| {},
        );
        match running.pop() {
            // The latest ends the older ones with it.
            Some((_, turn)) => self.turn_completed(thread, &turn, TurnState::Interrupted, None, None),
            None => {
                // Stopped before its turn started: nothing more to wait for.
                if let Some(state) = self.threads.get_mut(thread) {
                    state.record.meta.status = ThreadStatus::Idle;
                    if let Some(entries) = recover(&mut state.record) {
                        self.journal(thread, entries, true);
                    }
                }
                self.meta_changed(thread, true);
                self.changed(ThreadChange::Timeline(thread.to_owned()));
            }
        }
    }

    fn interrupt(&mut self, thread: &str) -> Outcome {
        let Some(state) = self.threads.get_mut(thread) else { return self.take() };
        // Stop means stop: queued follow-ups go back to the composer.
        if !state.record.meta.queued.is_empty() {
            state.held = true;
            self.changed(ThreadChange::Queue(thread.to_owned()));
        }
        let Some(state) = self.threads.get_mut(thread) else { return self.take() };
        match self.sessions.get(thread) {
            None => {
                if state.record.meta.status.busy()
                    && let Some(entries) = recover(&mut state.record)
                {
                    let meta = self.touch(thread).unwrap();
                    self.journal(thread, entries.into_iter().chain([meta]).collect(), true);
                    self.changed(ThreadChange::Timeline(thread.to_owned()));
                    self.write_note(thread);
                }
            }
            Some(book) => {
                let generation = book.generation;
                self.send_interrupt(thread, generation);
            }
        }
        self.take()
    }

    fn respond(&mut self, thread: &str, request: String, decision: ApprovalDecision, answers: Option<QuestionAnswers>) -> Outcome {
        if self.threads.get(thread).is_some_and(|t| t.by_message.contains(&request)) {
            return self.answer_by_message(thread, &request, decision, answers);
        }
        let Some(book) = self.sessions.get(thread) else { return Outcome::fail("This request is no longer waiting for an answer.") };
        let generation = book.generation;
        let id = self.effect_id(Pending::Respond { thread: thread.to_owned() });
        self.out.effects.push(Effect::Provider {
            thread: thread.to_owned(),
            generation,
            call: ProviderCall::Respond { request, decision, answers },
            id,
        });
        self.take()
    }

    /// A question whose agent request is gone: the answers go as your next
    /// message (T3 `867112cda`); dismissed, the card just goes.
    fn answer_by_message(&mut self, thread: &str, request: &str, decision: ApprovalDecision, answers: Option<QuestionAnswers>) -> Outcome {
        let Some(state) = self.threads.get(thread) else { return self.take() };
        let questions = state.approvals.iter().find(|a| a.request_id == request).and_then(|a| a.questions.clone()).unwrap_or_default();
        let text = crate::questions::answer_text(&questions, &answers.unwrap_or_default());
        if decision == ApprovalDecision::Accept && text.is_none() {
            return Outcome::fail("Answer the question before sending.");
        }
        let state = self.threads.get_mut(thread).unwrap();
        state.approvals.retain(|a| a.request_id != request);
        state.by_message.retain(|r| r != request);
        state.version += 1;
        self.changed(ThreadChange::Requests(thread.to_owned()));
        self.questions_changed(thread);
        if let Some(text) = text.filter(|_| decision == ApprovalDecision::Accept) {
            self.wake_parent(thread, format!("async-answer:{request}"), text);
        }
        self.take()
    }

    /// The chat's stored questions follow its cards.
    fn questions_changed(&mut self, thread: &str) {
        let Some(state) = self.threads.get_mut(thread) else { return };
        let now: Vec<crate::questions::StoredQuestion> = state.approvals.iter().filter_map(crate::questions::StoredQuestion::of).collect();
        if state.record.meta.pending_questions() != now {
            state.record.meta.set_pending_questions(now);
            self.meta_changed(thread, true);
        }
    }

    /// The session is gone: cards for its requests go, but questions stay,
    /// answered by your next message.
    fn requests_lost(&mut self, thread: &str) {
        let Some(state) = self.threads.get_mut(thread) else { return };
        let before = state.approvals.len();
        state.approvals.retain(|a| crate::questions::StoredQuestion::of(a).is_some());
        state.by_message = state.approvals.iter().map(|a| a.request_id.clone()).collect();
        if state.approvals.len() != before {
            state.version += 1;
            self.changed(ThreadChange::Requests(thread.to_owned()));
        }
        self.questions_changed(thread);
    }

    fn configure(&mut self, thread: &str, patch: SettingsPatch) -> Outcome {
        let Some(state) = self.threads.get_mut(thread) else { return Outcome::fail("This chat no longer exists.") };
        let current = state.record.provider();
        if let Some(provider) = patch.provider
            && provider != current
            && !state.record.messages.is_empty()
        {
            return Outcome::fail(format!("This chat uses {}. Start a new chat to use {}.", current.name(), provider.name()));
        }
        let before = state.record.meta.settings.clone();
        state.record.meta.settings = patch_settings(&state.record.meta.settings, &patch);
        let after = state.record.meta.settings.clone();
        let busy = state.record.meta.status.busy();
        self.note_switch(thread, &before, &after);
        if patch.provider.is_some_and(|p| p != current) {
            if let Some(state) = self.threads.get_mut(thread) {
                state.record.meta.provider_thread_id = None;
            }
            // A prestarted session belongs to the other provider.
            self.retire(thread);
            self.meta_changed(thread, true);
            return self.take();
        }
        self.meta_changed(thread, true);
        let Some(generation) = self.sessions.get(thread).map(|b| b.generation).filter(|_| current == ProviderId::Claude) else {
            return self.take();
        };
        // Effort, fast mode and thinking are launch flags: an idle session
        // restarts with them now (resuming its history), so the next Send
        // doesn't wait; a busy one restarts at the next Send.
        if self.key_of(&after) != self.key_of(&before) && !busy {
            self.ensure_session(thread);
            return self.take();
        }
        // Model and permissions change live. Switching to Full access
        // mid-reply must stop the asking now (Codex reads both per turn).
        if let Some(mode) = patch.mode.filter(|m| *m != before.mode) {
            let id = self.effect_id(Pending::Other);
            self.out.effects.push(Effect::Provider { thread: thread.to_owned(), generation, call: ProviderCall::SetMode(mode), id });
        }
        if turn_model(&after) != turn_model(&before) {
            let id = self.effect_id(Pending::Other);
            self.out.effects.push(Effect::Provider {
                thread: thread.to_owned(),
                generation,
                call: ProviderCall::SetModel(turn_model(&after)),
                id,
            });
        }
        self.take()
    }

    fn compact(&mut self, thread: &str) -> Outcome {
        self.compact_as(thread, None)
    }

    /// `compact`, started by the app itself when `auto` is given.
    fn compact_as(&mut self, thread: &str, auto: Option<TurnKind>) -> Outcome {
        let Some(state) = self.threads.get_mut(thread) else { return self.take() };
        if state.record.meta.provider_thread_id.is_none() || state.record.messages.is_empty() {
            return Outcome::fail("Start a conversation before compacting this chat.");
        }
        // While a reply runs, the compaction waits its turn behind it (T3 queues /compact too).
        if state.record.meta.status.busy() {
            if !state.record.meta.queued.iter().any(|q| q.compact) {
                let id = self.unique("compact");
                let state = self.threads.get_mut(thread).unwrap();
                state.record.meta.queued.push(QueuedMessage {
                    id,
                    text: String::new(),
                    context: Vec::new(),
                    workspace: None,
                    images: Vec::new(),
                    files: Vec::new(),
                    compact: true,
                });
                self.meta_changed(thread, true);
                self.changed(ThreadChange::Queue(thread.to_owned()));
            }
            return self.take();
        }
        state.compacting = true;
        state.auto = auto;
        let generation = self.ensure_session(thread);
        let id = self.effect_id(Pending::Compact { thread: thread.to_owned() });
        self.out.effects.push(Effect::Provider { thread: thread.to_owned(), generation, call: ProviderCall::Compact, id });
        self.take()
    }

    /// Sends the first queued follow-up (or compaction) when the chat is free.
    fn drain(&mut self, thread: &str) {
        let Some(state) = self.threads.get_mut(thread) else { return };
        // A compaction asked for and not yet started counts as under way.
        if state.record.meta.status.busy() || state.compacting || state.held || state.record.meta.queued.is_empty() {
            return;
        }
        let item = state.record.meta.queued.remove(0);
        self.meta_changed(thread, true);
        self.changed(ThreadChange::Queue(thread.to_owned()));
        let outcome = if item.compact {
            self.compact(thread)
        } else {
            self.send(thread, item.id, item.text, item.context, item.workspace, item.images, item.files)
        };
        self.absorb(outcome);
    }

    /// `steer`: the message joins the reply under way; a chat that isn't
    /// replying sends it as a new message instead.
    fn steer(&mut self, thread: &str, item: QueuedMessage) -> Outcome {
        let Some(state) = self.threads.get(thread) else { return Outcome::fail("This chat no longer exists.") };
        let Some(turn) = state.record.running_turn().cloned().filter(|_| state.record.meta.status.busy()) else {
            let outcome = self.send(thread, item.id, item.text, item.context, item.workspace, item.images, item.files);
            return outcome;
        };
        // A compaction can't take a steer: it stops, and the message goes next (T3 ad068d7c9).
        if turn.is_compaction() {
            return self.skip_compaction(thread, item);
        }
        let Some(generation) = self.sessions.get(thread).map(|b| b.generation) else {
            return Outcome::fail("This reply is no longer running.");
        };
        let settings = state.record.meta.settings.clone();
        let body = if item.text.trim().is_empty() && item.images.is_empty() && !item.files.is_empty() {
            crate::attachments::FILES_ONLY_PROMPT
        } else {
            &item.text
        };
        let input = TurnInput {
            text: instructions::turn_text(body, &item.context, item.workspace.as_deref(), !item.images.is_empty()),
            mode: settings.mode,
            model: turn_model(&settings),
            effort: settings.effort.clone(),
            images: item.images.iter().map(|image| image.file.clone()).collect(),
            // A steered message's PDFs go by path (no document budget is planned for it).
            files: item.files.iter().map(|f| crate::events::TurnFile { document: false, ..crate::attachments::turn_file(f) }).collect(),
            client_id: Some(item.id.clone()),
        };
        let id = self.effect_id(Pending::Steer { thread: thread.to_owned(), item, turn: turn.id });
        self.out.effects.push(Effect::Provider { thread: thread.to_owned(), generation, call: ProviderCall::Steer(input), id });
        self.take()
    }

    /// `rewind`: Codex drops the turns from its history first
    /// (`thread/revert`), then the record is cut; Claude restarts at the
    /// anchor of the turn before; a fork that hasn't replied forks earlier.
    fn rewind(&mut self, thread: &str, message_id: &str) -> Outcome {
        let Some(state) = self.threads.get(thread) else { return Outcome::fail("This chat no longer exists.") };
        let record = &state.record;
        let provider = record.provider();
        let name = provider.name();
        if record.meta.status.busy() {
            return Outcome::fail(format!("{name} is still replying. Stop it or wait before rewinding."));
        }
        let Some(message) = record.messages.iter().find(|m| m.id == message_id && m.role == Role::User).cloned() else {
            return Outcome::fail("That message is no longer in this chat.");
        };
        if message.steer == Some(true) {
            return Outcome::fail("Rewind to the message that started this reply instead.");
        }
        let kept = turns_before(&record.turns, message.turn_id.as_deref());
        let mut start = record.meta.start.clone();
        if let (Some(_), Some(fork)) = (&message.turn_id, record.meta.start.as_ref().and_then(|s| s.fork.clone())) {
            // A fork that hasn't replied yet just forks from an earlier point.
            let last = kept.last();
            if provider == ProviderId::Claude && last.is_some_and(|l| l.anchor.is_none()) {
                return Outcome::fail("Claude can’t rewind this fork to here. Start a new chat instead.");
            }
            start = last.map(|l| SessionStart {
                resume_at: None,
                fork: Some(ForkStart { turn_id: l.id.clone(), anchor: l.anchor.clone(), ..fork }),
            });
            self.retire(thread);
        } else if let (Some(turn), Some(_)) = (&message.turn_id, &record.meta.provider_thread_id) {
            match provider {
                ProviderId::Codex | ProviderId::OpenCode => {
                    // Codex (`thread/revert`) and OpenCode (`session.revert`) forget the turns first; Codex's files stay as they are.
                    let generation = self.ensure_session(thread);
                    let id = self.effect_id(Pending::Rewind { thread: thread.to_owned(), message: message.id.clone() });
                    self.out.effects.push(Effect::Provider {
                        thread: thread.to_owned(),
                        generation,
                        call: ProviderCall::Revert { before_turn: turn.clone() },
                        id,
                    });
                    return self.take();
                }
                ProviderId::Antigravity => {
                    // ACP can't cut a session (T3 Code rolls back the same way): the
                    // next session starts afresh and is told the conversation kept.
                    self.retire(thread);
                    if let Some(state) = self.threads.get_mut(thread) {
                        state.record.meta.provider_thread_id = None;
                    }
                }
                ProviderId::Claude => {
                    // Claude resumes at the last entry of the turn before; with none kept, it starts afresh.
                    let anchor = kept.iter().rev().find_map(|t| t.anchor.clone());
                    if !kept.is_empty() && (anchor.is_none() || kept.last().and_then(|t| t.anchor.clone()) != anchor) {
                        return Outcome::fail(
                            "This chat’s earlier replies are from before rewinding was possible, so Claude can’t rewind to here. Fork it or start a new chat instead.",
                        );
                    }
                    self.retire(thread);
                    start = anchor.map(|a| SessionStart { resume_at: Some(a), fork: None });
                }
            }
        }
        self.cut(thread, &message, start);
        self.take()
    }

    /// Cuts the chat back to before `message`, in the record and its note.
    fn cut(&mut self, thread: &str, message: &ChatMessage, start: Option<SessionStart>) {
        let Some(state) = self.threads.get_mut(thread) else { return };
        let record = &mut state.record;
        let kept_turns = turns_before(&record.turns, message.turn_id.as_deref());
        let removed_turns: Vec<String> =
            record.turns.iter().filter(|t| !kept_turns.iter().any(|k| k.id == t.id)).map(|t| t.id.clone()).collect();
        let removed =
            |created: Millis, turn: Option<&String>| created >= message.created_at || turn.is_some_and(|t| removed_turns.contains(t));
        let users_before = record.messages.iter().filter(|m| m.role == Role::User && m.created_at < message.created_at).count();
        record.messages.retain(|m| !removed(m.created_at, m.turn_id.as_ref()));
        record.activities.retain(|a| !removed(a.created_at, a.turn_id.as_ref()));
        record.turns = kept_turns;
        // Claude chats with nothing kept start a new session, as does a fork rewound to its start; Codex keeps its (now empty) thread.
        let fresh = (record.provider() == ProviderId::Claude || record.meta.start.as_ref().is_some_and(|s| s.fork.is_some()))
            && record.turns.is_empty();
        if fresh {
            record.meta.provider_thread_id = None;
            record.meta.usage = None;
            record.meta.start = None;
        } else {
            record.meta.start = start;
        }
        record.meta.status = ThreadStatus::Idle;
        record.meta.error = None;
        record.meta.set_pending_questions(Vec::new());
        state.approvals.clear();
        state.by_message.clear();
        // The conversation note loses the same messages: cut at that message's heading.
        let mut cut_note = None;
        if let Some(note) = record.meta.note.as_mut()
            && message.created_at <= note.through
        {
            note.through =
                record.messages.iter().map(|m| m.created_at).chain(record.activities.iter().map(|a| a.created_at)).max().unwrap_or(0);
            cut_note = Some(users_before);
        }
        let history = JournalEntry::History {
            messages: record.messages.iter().map(|m| (**m).clone()).collect(),
            activities: record.activities.iter().map(|a| (**a).clone()).collect(),
            turns: record.turns.clone(),
        };
        let meta = self.touch(thread).unwrap();
        self.journal(thread, vec![history, meta], true);
        if let Some(keep) = cut_note {
            self.out.effects.push(Effect::CutNote { thread: thread.to_owned(), keep });
        }
        self.changed(ThreadChange::Meta(thread.to_owned()));
        self.changed(ThreadChange::Timeline(thread.to_owned()));
        self.changed(ThreadChange::Requests(thread.to_owned()));
    }

    /// `fork`: a new chat with this one's conversation through a message's
    /// turn; its agent history is forked when its first session starts.
    fn fork(&mut self, thread: &str, message_id: &str, id: ThreadId) -> Outcome {
        let now = self.now();
        let Some(state) = self.threads.get(thread) else { return Outcome::fail("This chat no longer exists.") };
        let source = &state.record;
        let turn = source
            .messages
            .iter()
            .find(|m| m.id == message_id)
            .and_then(|m| m.turn_id.as_ref())
            .and_then(|t| source.turns.iter().position(|turn| &turn.id == t));
        let Some(index) = turn else { return Outcome::fail("That reply is no longer in this chat.") };
        let turn = source.turns[index].clone();
        if turn.state == TurnState::Running {
            return Outcome::fail("Wait for this reply to finish before forking from it.");
        }
        if source.provider() == ProviderId::Claude && source.meta.provider_thread_id.is_some() && turn.anchor.is_none() {
            return Outcome::fail("This reply is from before forking was possible, so Claude can’t fork from here.");
        }
        let turns: Vec<ChatTurn> = source.turns[..=index].to_vec();
        let end = source
            .messages
            .iter()
            .filter(|m| m.turn_id.as_deref() == Some(turn.id.as_str()))
            .map(|m| m.created_at)
            .fold(turn.completed_at.unwrap_or(0), i64::max);
        let within = |turn: Option<&String>, created: Millis| match turn {
            Some(t) => turns.iter().any(|k| &k.id == t),
            None => created <= end,
        };
        let mut meta = source.meta.clone();
        meta.id = id.clone();
        meta.title = format!("{} (fork)", source.meta.title).chars().take(120).collect();
        meta.created_at = now;
        meta.updated_at = now;
        meta.status = ThreadStatus::Idle;
        meta.error = None;
        meta.note = None;
        meta.queued = Vec::new();
        meta.lifecycle = Lifecycle::default();
        meta.forked_from = Some(ForkedFrom { id: source.meta.id.clone(), title: source.meta.title.clone() });
        meta.start = source.meta.provider_thread_id.clone().map(|from| SessionStart {
            resume_at: None,
            fork: Some(ForkStart { provider_thread_id: from, turn_id: turn.id.clone(), anchor: turn.anchor.clone() }),
        });
        meta.provider_thread_id = None;
        let record = ThreadRecord {
            meta,
            messages: source.messages.iter().filter(|m| within(m.turn_id.as_ref(), m.created_at)).cloned().collect(),
            activities: source.activities.iter().filter(|a| within(a.turn_id.as_ref(), a.created_at)).cloned().collect(),
            turns,
        };
        let entries = vec![JournalEntry::Meta { meta: record.meta.clone() }];
        self.threads.insert(
            id.clone(),
            ThreadState {
                record,
                approvals: Vec::new(),
                compacting: false,
                version: 1,
                held: false,
                background: Vec::new(),
                titling: None,
                auto: None,
                skipping: false,
                prompt_cache: None,
                by_message: Vec::new(),
                goal: None,
            },
        );
        // Its first journal line stores it whole; its note is written now, from the conversation it starts with.
        self.journal(&id, entries, true);
        self.write_note(&id);
        self.changed(ThreadChange::Meta(id.clone()));
        self.changed(ThreadChange::Timeline(id));
        self.take()
    }

    fn write_note(&mut self, thread: &str) {
        // A subagent's chat has no note: its work shows in its parent's.
        if self.threads.get(thread).is_some_and(|t| t.record.meta.subagent_of.is_some()) {
            return;
        }
        // A new chat's note is created once its title is settled (generated,
        // failed or timed out), so the file is named by it; never renamed after.
        if self.threads.get(thread).is_some_and(|t| t.record.meta.note.is_none() && t.titling.as_ref().is_some_and(|t| t.first)) {
            self.deferred_notes.insert(thread.to_owned());
            return;
        }
        match self.notes.get_mut(thread) {
            Some(again) => *again = true,
            None => {
                self.notes.insert(thread.to_owned(), false);
                let id = self.effect_id(Pending::Note { thread: thread.to_owned() });
                self.out.effects.push(Effect::WriteNote { thread: thread.to_owned(), id });
            }
        }
    }

    // ---- effects reporting back ----

    pub fn completed(&mut self, effect: EffectId, result: EffectResult) -> Outcome {
        let Some(pending) = self.pending.remove(&effect) else { return self.take() };
        match (pending, result) {
            (Pending::Title { thread }, result) => self.title_done(&thread, effect, result),
            (Pending::Stop { thread, last_user }, _) => self.stop_overdue(&thread, last_user),
            (Pending::Note { thread }, EffectResult::Cancelled) => {
                self.notes.remove(&thread);
            }
            // The session went before the call ran: what it was for doesn't stay half done.
            (Pending::Send { thread, .. }, EffectResult::Cancelled) => {
                if self.threads.get(&thread).is_some_and(|t| t.record.meta.status == ThreadStatus::Starting) {
                    let name = self.threads[&thread].record.provider().name();
                    self.fail_thread(&thread, &format!("{name} stopped before it took your message. Send it again."));
                }
            }
            (Pending::Steer { thread, item, turn }, EffectResult::Cancelled) => self.steer_missed(&thread, item, &turn),
            (Pending::Compact { thread }, EffectResult::Cancelled) => {
                self.reset_compaction(&thread);
                self.drain(&thread);
            }
            (Pending::Rewind { thread, .. }, EffectResult::Cancelled) => {
                let name = self.threads.get(&thread).map(|t| t.record.provider().name()).unwrap_or("The agent");
                self.out.error = Some(format!("{name} stopped before it could rewind. Try again."));
            }
            (_, EffectResult::Cancelled) => {}
            (Pending::Start { thread, generation }, EffectResult::Started(result)) => {
                if self.sessions.get(&thread).map(|b| b.generation) != Some(generation) {
                    return self.take();
                }
                match result {
                    Ok(info) => {
                        let Some(state) = self.threads.get_mut(&thread) else { return self.take() };
                        let meta = &state.record.meta;
                        let lost = meta.provider_thread_id.is_some()
                            && !state.record.turns.is_empty()
                            && meta.start.as_ref().and_then(|s| s.fork.as_ref()).is_none()
                            && !info.resumed;
                        state.record.meta.provider_thread_id = Some(info.provider_thread_id);
                        let name = state.record.provider().name();
                        if lost {
                            let id = self.unique("notice");
                            self.upsert_activity(&thread, id, None, ActivityKind::Notice, ActivityStatus::Completed, format!("{name} could not restore this conversation’s history, so it started a fresh session. Earlier messages remain here for you."), |_| {});
                        }
                        self.meta_changed(&thread, true);
                    }
                    Err(message) => {
                        self.sessions.remove(&thread);
                        self.fail_thread(&thread, &message);
                    }
                }
            }
            // An answer from a session since ended (Stop's deadline retired it) is of no use.
            (Pending::Send { thread, generation, .. }, EffectResult::Turn(_))
                if self.sessions.get(&thread).map(|b| b.generation) != Some(generation) => {}
            (Pending::Send { thread, message, generation }, EffectResult::Turn(result)) => match result {
                Ok(turn) => {
                    let now = self.now();
                    let Some(state) = self.threads.get_mut(&thread) else { return self.take() };
                    // turn/started (or even turn/completed) may already have arrived.
                    let finished = state.record.turns.iter().any(|t| t.id == turn && t.state != TurnState::Running);
                    // A turn that had ended before this message (Codex answering with an
                    // earlier run's turn, T3 `54d0a161b`): the message started nothing.
                    if finished && state.record.meta.status == ThreadStatus::Starting {
                        let name = state.record.provider().name();
                        self.fail_thread(
                            &thread,
                            &format!("{name} answered with a reply that had already finished, so your message wasn’t sent. Send it again."),
                        );
                        return self.take();
                    }
                    if !finished {
                        state.record.meta.status = ThreadStatus::Running;
                    }
                    // Stopped while it was starting: the interrupt may have reached the
                    // agent before this turn did, so it is asked again now (T3 `6d12bb1e9`).
                    let stopped = self.pending.values().any(|p| matches!(p, Pending::Stop { thread: t, last_user } if *t == thread && last_user.as_deref() == Some(message.as_str())));
                    if stopped && !finished {
                        let id = self.effect_id(Pending::Call { what: "stop the reply" });
                        self.out.effects.push(Effect::Provider { thread: thread.clone(), generation, call: ProviderCall::Interrupt, id });
                    }
                    let Some(state) = self.threads.get_mut(&thread) else { return self.take() };
                    let mut entries = Vec::new();
                    if let Some(m) = state.record.messages.iter_mut().find(|m| m.id == message) {
                        Arc::make_mut(m).turn_id = Some(turn.clone());
                        entries.push(JournalEntry::Message { message: (**m).clone() });
                    }
                    if !state.record.turns.iter().any(|t| t.id == turn) {
                        let t = ChatTurn {
                            id: turn.clone(),
                            started_at: now,
                            completed_at: None,
                            state: TurnState::Running,
                            error: None,
                            kind: None,
                            anchor: None,
                        };
                        state.record.turns.push(t.clone());
                        entries.push(JournalEntry::Turn { turn: t });
                    }
                    entries.push(self.touch(&thread).unwrap());
                    self.journal(&thread, entries, false);
                    self.changed(ThreadChange::Meta(thread.clone()));
                    self.changed(ThreadChange::Timeline(thread));
                }
                Err(error) => self.fail_thread(&thread, &error),
            },
            (Pending::Steer { thread, item, turn }, EffectResult::Steered(result)) => match result {
                Ok(true) => {
                    // Shown where it was sent, inside the reply it steers.
                    let now = self.now();
                    let message = ChatMessage {
                        id: item.id,
                        role: Role::User,
                        text: item.text,
                        created_at: now,
                        turn_id: Some(turn),
                        streaming: None,
                        steer: Some(true),
                        context: Some(item.context),
                        workspace: item.workspace,
                        images: (!item.images.is_empty()).then_some(item.images),
                        files: (!item.files.is_empty()).then_some(item.files),
                    };
                    if self.threads.contains_key(&thread) {
                        self.set_message(&thread, message, true);
                    }
                }
                // The reply ended first: the message goes out as the next one.
                other => {
                    if let Err(error) = other {
                        self.out.error = Some(error);
                    }
                    self.steer_missed(&thread, item, &turn);
                }
            },
            (Pending::Rewind { thread, message }, EffectResult::Done(result)) => match result {
                Ok(()) => {
                    let found =
                        self.threads.get(&thread).and_then(|t| t.record.messages.iter().find(|m| m.id == message).map(|m| (**m).clone()));
                    let start = self.threads.get(&thread).and_then(|t| t.record.meta.start.clone());
                    if let Some(message) = found {
                        self.cut(&thread, &message, start);
                    }
                }
                Err(error) => {
                    let name = self.threads.get(&thread).map(|t| t.record.provider().name()).unwrap_or("The agent");
                    self.out.error = Some(format!("{name} couldn’t rewind its history: {error}"));
                }
            },
            (Pending::Respond { thread }, EffectResult::Responded(false)) => {
                let _ = thread;
                self.out.error = Some("This request is no longer waiting for an answer.".into());
            }
            (Pending::Compact { thread }, EffectResult::Done(Err(error))) => {
                self.reset_compaction(&thread);
                self.fail_thread(&thread, &error);
                self.drain(&thread);
            }
            (Pending::Note { thread }, EffectResult::Note(result)) => {
                let again = self.notes.remove(&thread).unwrap_or(false);
                if let Ok(note) = result
                    && let Some(state) = self.threads.get_mut(&thread)
                    && state.record.meta.note.as_ref() != Some(&note)
                {
                    state.record.meta.note = Some(note);
                    self.meta_changed(&thread, true);
                }
                if again {
                    self.write_note(&thread);
                }
            }
            (Pending::Call { what }, EffectResult::Done(Err(error))) => self.out.error = Some(format!("Couldn’t {what}: {error}")),
            (_, EffectResult::Done(Err(error))) => self.out.error = Some(error),
            _ => {}
        }
        self.take()
    }

    // ---- provider events ----

    /// Events from a chat's session `generation`; a retired session's are ignored.
    pub fn ingest(&mut self, thread: &str, generation: u64, events: Vec<RuntimeEvent>) -> Outcome {
        if self.sessions.get(thread).map(|b| b.generation) != Some(generation) || !self.threads.contains_key(thread) {
            return self.take();
        }
        for event in events {
            self.event(thread, event);
        }
        self.take()
    }

    fn event(&mut self, thread: &str, event: RuntimeEvent) {
        let now = self.now();
        match event {
            RuntimeEvent::TurnStarted { turn } => {
                let state = self.threads.get_mut(thread).unwrap();
                let compaction = std::mem::take(&mut state.compacting);
                let kind = if compaction { Some(state.auto.take().unwrap_or(TurnKind::Compaction)) } else { None };
                // A new reply writes a new cache; until it says how long, nothing is due.
                state.prompt_cache = None;
                state.record.meta.status = ThreadStatus::Running;
                state.record.meta.error = None;
                let mut entries = Vec::new();
                if !state.record.turns.iter().any(|t| t.id == turn) {
                    let t = ChatTurn {
                        id: turn,
                        started_at: now,
                        completed_at: None,
                        state: TurnState::Running,
                        error: None,
                        kind,
                        anchor: None,
                    };
                    state.record.turns.push(t.clone());
                    entries.push(JournalEntry::Turn { turn: t });
                }
                entries.push(self.touch(thread).unwrap());
                self.journal(thread, entries, false);
                self.changed(ThreadChange::Meta(thread.to_owned()));
                self.changed(ThreadChange::Timeline(thread.to_owned()));
                // A message sent before the compaction started: it stops now.
                if compaction && self.threads[thread].skipping {
                    self.interrupt_compaction(thread);
                }
            }
            RuntimeEvent::Item { phase, turn, item } => self.item(thread, &turn, item, phase),
            RuntimeEvent::Delta { turn, item, stream, text } => self.delta(thread, &turn, &item, stream, &text),
            RuntimeEvent::RequestOpened(request) => {
                let state = self.threads.get_mut(thread).unwrap();
                // A request waiting on you never stays hidden in the Settled shelf.
                state.record.meta.lifecycle = lifecycle::wake(&state.record.meta.lifecycle, state.activity(), now);
                state.approvals.push(ChatApproval {
                    request_id: request.request_id,
                    turn_id: Some(request.turn_id).filter(|t| !t.is_empty()),
                    item: request.item,
                    kind: request.kind,
                    command: request.command,
                    cwd: request.cwd,
                    reason: request.reason,
                    files: request.files,
                    created_at: now,
                    questions: request.questions,
                    app: request.app,
                    message: request.message,
                    permissions: request.permissions,
                    choices: request.choices,
                });
                self.meta_changed(thread, false);
                self.changed(ThreadChange::Requests(thread.to_owned()));
                // A question is stored with the chat, to outlive a restart.
                self.questions_changed(thread);
            }
            RuntimeEvent::RequestResolved { request, .. } => {
                let state = self.threads.get_mut(thread).unwrap();
                state.approvals.retain(|a| a.request_id != request);
                state.by_message.retain(|r| *r != request);
                state.version += 1;
                self.changed(ThreadChange::Requests(thread.to_owned()));
                self.questions_changed(thread);
            }
            RuntimeEvent::TurnCompleted { turn, state: outcome, error, anchor } => {
                self.turn_completed(thread, &turn, outcome, error, anchor)
            }
            RuntimeEvent::Anchor { turn, anchor } => {
                let state = self.threads.get_mut(thread).unwrap();
                let mut entries = Vec::new();
                if let Some(t) = state.record.turns.iter_mut().find(|t| t.id == turn)
                    && t.anchor.as_deref() != Some(anchor.as_str())
                {
                    t.anchor = Some(anchor);
                    entries.push(JournalEntry::Turn { turn: t.clone() });
                }
                let moved = self.moved_on(thread);
                if moved {
                    entries.push(self.touch(thread).unwrap());
                    self.changed(ThreadChange::Meta(thread.to_owned()));
                }
                self.journal(thread, entries, moved);
            }
            RuntimeEvent::Error { message, will_retry } => {
                if will_retry {
                    // The turn's own notice: it ends when the turn does.
                    let record = &self.threads[thread].record;
                    let last = record.running_turn().or(record.turns.last()).map(|t| t.id.clone()).unwrap_or_default();
                    let turn = Some(last.clone()).filter(|t| !t.is_empty());
                    self.upsert_activity(
                        thread,
                        format!("retry:{last}"),
                        turn,
                        ActivityKind::Notice,
                        ActivityStatus::Running,
                        format!("Retrying: {message}"),
                        |_| {},
                    );
                } else {
                    let id = self.unique("error");
                    self.upsert_activity(thread, id, None, ActivityKind::Error, ActivityStatus::Failed, message, |_| {});
                }
            }
            RuntimeEvent::Warning { message } => {
                let id = self.unique("notice");
                self.upsert_activity(thread, id, None, ActivityKind::Notice, ActivityStatus::Completed, message, |_| {});
            }
            RuntimeEvent::PromptCache { ttl_ms } => {
                let state = self.threads.get_mut(thread).unwrap();
                state.prompt_cache = ttl_ms.filter(|t| *t > 0).map(|ttl| (now + ttl, ttl));
            }
            RuntimeEvent::Limits(report) => {
                let provider = self.threads[thread].record.provider();
                self.limits.entry(provider).or_default().merge(&report, now);
                self.changed(ThreadChange::Meta(thread.to_owned()));
            }
            RuntimeEvent::LimitReached { resets_at, message } => {
                let state = self.threads.get_mut(thread).unwrap();
                let turn = state.record.running_turn().map(|t| t.id.clone());
                let previous = state.record.meta.usage_limit().filter(|p| p.turn == turn && turn.is_some());
                if let Some(mut previous) = previous {
                    // The same turn's limit again (Claude repeats it per blocked
                    // response): it keeps its choices, and learns the reset if it lacked one.
                    if resets_at.is_some() && previous.resets_at != resets_at {
                        previous.resets_at = resets_at;
                        state.record.meta.set_usage_limit(Some(previous));
                        self.meta_changed(thread, true);
                    }
                } else {
                    let stop =
                        crate::limits::UsageLimitStop { resets_at, at: now, message: message.clone(), turn, resume: false, snooze: false };
                    state.record.meta.set_usage_limit(Some(stop));
                    let provider = state.record.provider();
                    let limits = self.limits.entry(provider).or_default();
                    limits.reached = true;
                    limits.checked_at = now;
                    let id = self.unique("limit");
                    self.upsert_activity(thread, id, None, ActivityKind::Error, ActivityStatus::Failed, message, |_| {});
                    self.meta_changed(thread, true);
                }
            }
            RuntimeEvent::Usage { used, max, total } => {
                let state = self.threads.get(thread).unwrap();
                // A compaction Codex just finished learns what it left from the next reading.
                let done = state.record.activities.iter().rev().find(|a| a.kind == ActivityKind::Compaction).cloned();
                if let Some(done) = done
                    && done.status == ActivityStatus::Completed
                    && done.tokens_after.is_none()
                    && let Some(before) = done.tokens_before
                    && now - done.updated_at < 5 * 60_000
                    && used < before
                {
                    let title = compaction_title(ActivityStatus::Completed, Some(before), Some(used), &done.title);
                    self.upsert_activity(
                        thread,
                        done.id.clone(),
                        done.turn_id.clone(),
                        ActivityKind::Compaction,
                        ActivityStatus::Completed,
                        title,
                        |a| a.tokens_after = Some(used),
                    );
                }
                let state = self.threads.get_mut(thread).unwrap();
                let max = max.or(state.record.meta.usage.as_ref().and_then(|u| u.max));
                state.record.meta.usage = Some(ContextUsage { used, max, total, at: now });
                self.meta_changed(thread, false);
            }
            RuntimeEvent::Exited { message } => {
                // The service lets go of the session's thread and process too.
                if let Some(book) = self.sessions.remove(thread) {
                    self.out.effects.push(Effect::RetireSession { thread: thread.to_owned(), generation: book.generation });
                }
                if self.threads[thread].record.meta.status.busy() {
                    self.fail_thread(thread, &message);
                } else {
                    // Nothing waits on a session that's gone (questions are
                    // answered by message); a compaction asked for never starts.
                    self.requests_lost(thread);
                    if self.reset_compaction(thread) {
                        self.drain(thread);
                    }
                }
                // The session's background work and agents end with it.
                self.end_tasks(thread, SubagentStatus::Stopped);
            }
            RuntimeEvent::Task(event) => self.task(thread, event),
            RuntimeEvent::Goal(goal) => {
                let state = self.threads.get_mut(thread).unwrap();
                if state.goal != goal {
                    state.goal = goal;
                    state.version += 1;
                    self.changed(ThreadChange::Meta(thread.to_owned()));
                }
            }
            RuntimeEvent::Background(tasks) => {
                let state = self.threads.get_mut(thread).unwrap();
                if state.background != tasks {
                    state.background = tasks;
                    state.version += 1;
                    self.changed(ThreadChange::Meta(thread.to_owned()));
                }
            }
            RuntimeEvent::Child { task, event } => {
                let Some((child, turn)) = self.child_of(thread, &task) else { return };
                match *event {
                    RuntimeEvent::Item { phase, item, .. } => self.item(&child, &turn, item, phase),
                    RuntimeEvent::Delta { item, stream, text, .. } => self.delta(&child, &turn, &item, stream, &text),
                    _ => {}
                }
            }
        }
    }

    // ---- orchestration: subagents, their chats, background work ----

    /// A task's lifecycle: the chat's record of its agents, and each agent's chat.
    fn task(&mut self, thread: &str, event: TaskEvent) {
        let now = self.now();
        match event {
            TaskEvent::Started { task, tool_use, kind, title, agent_type, prompt, model, background, depth } => {
                if !kind.is_agent() {
                    return;
                }
                let turn = self.threads[thread].record.turns.iter().rev().find(|t| t.state == TurnState::Running).map(|t| t.id.clone());
                let state = self.threads.get_mut(thread).unwrap();
                let found = state
                    .record
                    .meta
                    .subagents
                    .iter()
                    .position(|a| a.answers_to(&task) || tool_use.as_deref().is_some_and(|call| a.launched_by(call)));
                let agent = match found {
                    Some(at) => {
                        let agent = &mut state.record.meta.subagents[at];
                        // A lazily made record (its messages came first) takes the real id.
                        agent.id = task.clone();
                        // A resume comes under a new call; its messages still name the first.
                        if let (Some(new), Some(old)) = (&tool_use, &agent.tool_use)
                            && new != old
                            && !agent.earlier_tool_uses.contains(old)
                        {
                            agent.earlier_tool_uses.push(old.clone());
                        }
                        agent.tool_use = tool_use.or(agent.tool_use.take());
                        agent.kind = kind;
                        if !title.is_empty() {
                            agent.title = title;
                        }
                        agent.agent_type = agent_type.or(agent.agent_type.take());
                        agent.prompt = prompt.or(agent.prompt.take());
                        agent.model = model.or(agent.model.take());
                        agent.background = background;
                        agent.depth = depth.or(agent.depth);
                        // Claude resumes a finished subagent under the same id.
                        if !agent.status.active() {
                            agent.status = SubagentStatus::Running;
                            agent.started_at = now;
                            agent.completed_at = None;
                            agent.result = None;
                        }
                        agent.clone()
                    }
                    None => {
                        let agent = Subagent {
                            id: task.clone(),
                            tool_use,
                            child: None,
                            kind,
                            title: if title.is_empty() { "Subagent".into() } else { title },
                            agent_type,
                            prompt,
                            model,
                            status: SubagentStatus::Running,
                            background,
                            started_at: now,
                            turn,
                            depth,
                            ..Default::default()
                        };
                        state.record.meta.subagents.push(agent.clone());
                        agent
                    }
                };
                self.agent_chat(thread, &agent);
                self.meta_changed(thread, true);
            }
            TaskEvent::Progress { task, summary, last_tool, tool_uses, tokens } => {
                if let Some(agent) = self.agent_mut(thread, &task) {
                    if summary.is_some() {
                        agent.progress = summary.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
                    }
                    agent.last_tool = last_tool.or(agent.last_tool.take());
                    agent.tool_uses = tool_uses.or(agent.tool_uses);
                    agent.tokens = tokens.or(agent.tokens);
                    self.meta_changed(thread, false);
                }
            }
            TaskEvent::Updated { task, status, background, title } => {
                let Some(agent) = self.agent_mut(thread, &task) else { return };
                if let Some(background) = background {
                    agent.background = background;
                }
                if let Some(title) = title.filter(|t| !t.trim().is_empty()) {
                    agent.title = title;
                }
                let ended = status.filter(|s| !s.active());
                if let Some(status) = status {
                    agent.status = status;
                }
                self.meta_changed(thread, true);
                if let Some(status) = ended {
                    self.finish_agent(thread, &task, status, None);
                }
            }
            TaskEvent::Finished { task, status, summary, tool_uses, tokens } => {
                if let Some(agent) = self.agent_mut(thread, &task) {
                    agent.tool_uses = tool_uses.or(agent.tool_uses);
                    agent.tokens = tokens.or(agent.tokens);
                }
                self.finish_agent(thread, &task, status, summary);
            }
        }
    }

    fn agent_mut(&mut self, thread: &str, task: &str) -> Option<&mut Subagent> {
        self.threads.get_mut(thread)?.record.meta.subagents.iter_mut().find(|a| a.answers_to(task))
    }

    /// An agent's work ended: its record, and its chat's turn.
    fn finish_agent(&mut self, thread: &str, task: &str, status: SubagentStatus, summary: Option<String>) {
        let now = self.now();
        let Some(agent) = self.agent_mut(thread, task) else { return };
        agent.status = status;
        agent.completed_at = Some(now);
        if let Some(summary) = summary.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()) {
            agent.result = Some(summary);
        }
        let (child, id) = (agent.child.clone(), agent.id.clone());
        let ended = agent.clone();
        self.meta_changed(thread, true);
        self.wake_codex_parent(thread, &ended);
        let Some(child) = child.filter(|c| self.threads.contains_key(c)) else { return };
        let state = self.threads.get_mut(&child).unwrap();
        state.record.meta.status = if status == SubagentStatus::Failed { ThreadStatus::Error } else { ThreadStatus::Idle };
        let mut entries = Vec::new();
        for turn in state.record.turns.iter_mut().filter(|t| t.state == TurnState::Running) {
            turn.state = match status {
                SubagentStatus::Failed => TurnState::Failed,
                SubagentStatus::Stopped => TurnState::Interrupted,
                _ => TurnState::Completed,
            };
            turn.completed_at = Some(now);
            entries.push(JournalEntry::Turn { turn: turn.clone() });
        }
        // Streaming messages are done.
        for message in state.record.messages.iter_mut().filter(|m| m.is_streaming()) {
            let mut done = (**message).clone();
            done.streaming = Some(false);
            entries.push(JournalEntry::Message { message: done.clone() });
            *message = Arc::new(done);
        }
        let _ = id;
        entries.extend(self.touch(&child));
        self.journal(&child, entries, true);
        self.changed(ThreadChange::Meta(child.clone()));
        self.changed(ThreadChange::Timeline(child));
    }

    /// A Codex subagent of the chat finished after the reply that started it
    /// ended: Codex doesn't wake the chat, so its result goes to it as a
    /// message (T3 `11adcb0e2`, "resume Codex parents after native children
    /// finish"). Only the chat's direct agents; not after you stopped it,
    /// nor while a reply runs.
    fn wake_codex_parent(&mut self, thread: &str, agent: &Subagent) {
        let Some(state) = self.threads.get(thread) else { return };
        let record = &state.record;
        if record.provider() != ProviderId::Codex
            || agent.is_chat()
            || agent.depth.is_some_and(|d| d > 1)
            || !matches!(agent.status, SubagentStatus::Completed | SubagentStatus::Failed)
            || record.meta.status.busy()
        {
            return;
        }
        let Some(started) = agent.turn.as_ref().and_then(|t| record.turns.iter().find(|turn| &turn.id == t)) else { return };
        let stopped = record.turns.last().is_some_and(|t| t.state == TurnState::Interrupted);
        if started.state == TurnState::Running || stopped {
            return;
        }
        // Its result: what it reported, else its chat's last reply.
        let reply = agent.result.clone().or_else(|| {
            let child = agent.child.as_ref().and_then(|c| self.threads.get(c))?;
            child.record.messages.iter().rev().find(|m| m.role == Role::Assistant && !m.text.trim().is_empty()).map(|m| m.text.clone())
        });
        let word = if agent.status == SubagentStatus::Failed { "failed" } else { "completed" };
        let text = format!("Subagent {word}: {} ({})\n\nResult:\n{}", agent.title, agent.id, reply.as_deref().unwrap_or("(no result)"));
        let id = format!("subagent-wake:{}:{}", agent.id, agent.completed_at.unwrap_or(0));
        self.wake_parent(thread, id, text);
    }

    /// The chat of a subagent: made when it starts, its prompt first.
    fn agent_chat(&mut self, thread: &str, agent: &Subagent) {
        let now = self.now();
        let existing = agent.child.clone().filter(|c| self.threads.contains_key(c));
        let child = match existing {
            Some(child) => child,
            None => {
                let safe: String =
                    agent.id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
                let child = format!("{thread}--{safe}");
                if !self.threads.contains_key(&child) {
                    let parent = &self.threads[thread].record;
                    let mut settings = parent.meta.settings.clone();
                    if agent.model.is_some() {
                        settings.model = agent.model.clone();
                    }
                    let meta = ThreadMeta {
                        id: child.clone(),
                        vault: self.config.vault.clone(),
                        title: agent.title.clone(),
                        created_at: now,
                        updated_at: now,
                        settings,
                        provider_thread_id: None,
                        status: ThreadStatus::Running,
                        error: None,
                        note: None,
                        usage: None,
                        start: None,
                        forked_from: None,
                        links_migrated: true,
                        queued: Vec::new(),
                        subagents: Vec::new(),
                        subagent_of: Some(SubagentOf { thread: thread.to_owned(), task: agent.id.clone() }),
                        lifecycle: Lifecycle::default(),
                        extra: Default::default(),
                    };
                    let record = ThreadRecord { meta, messages: Vec::new(), activities: Vec::new(), turns: Vec::new() };
                    self.threads.insert(
                        child.clone(),
                        ThreadState {
                            record,
                            approvals: Vec::new(),
                            compacting: false,
                            version: 1,
                            held: false,
                            background: Vec::new(),
                            titling: None,
                            auto: None,
                            skipping: false,
                            prompt_cache: None,
                            by_message: Vec::new(),
                            goal: None,
                        },
                    );
                }
                if let Some(a) = self.agent_mut(thread, &agent.id) {
                    a.child = Some(child.clone());
                }
                child
            }
        };
        // A run: the prompt it was given, and a turn its work belongs to.
        let state = self.threads.get_mut(&child).unwrap();
        state.record.meta.status = ThreadStatus::Running;
        state.record.meta.title = agent.title.clone();
        let mut entries = Vec::new();
        if let Some(prompt) = agent.prompt.clone().filter(|p| !p.trim().is_empty()) {
            let id = format!("prompt:{}:{}", agent.id, agent.started_at);
            if !state.record.messages.iter().any(|m| m.id == id) {
                let message = ChatMessage {
                    id,
                    role: Role::User,
                    text: prompt,
                    created_at: now,
                    turn_id: None,
                    streaming: None,
                    steer: None,
                    context: None,
                    workspace: None,
                    images: None,
                    files: None,
                };
                state.record.messages.push(Arc::new(message.clone()));
                entries.push(JournalEntry::Message { message });
            }
        }
        if !state.record.turns.iter().any(|t| t.id == agent.id && t.state == TurnState::Running) {
            state.record.turns.retain(|t| t.id != agent.id || t.state != TurnState::Running);
            let turn = ChatTurn {
                id: agent.id.clone(),
                started_at: now,
                completed_at: None,
                state: TurnState::Running,
                error: None,
                kind: None,
                anchor: None,
            };
            state.record.turns.push(turn.clone());
            entries.push(JournalEntry::Turn { turn });
        }
        entries.extend(self.touch(&child));
        self.journal(&child, entries, true);
        self.changed(ThreadChange::Meta(child.clone()));
        self.changed(ThreadChange::Timeline(child));
    }

    /// The chat of the agent behind `task` (its id or the call that
    /// launched it) and its turn there; one is made if its messages came first.
    fn child_of(&mut self, thread: &str, task: &str) -> Option<(String, String)> {
        let known = self.threads.get(thread)?.record.meta.subagents.iter().find(|a| a.answers_to(task)).cloned();
        let agent = match known {
            Some(agent) => agent,
            None => {
                self.task(
                    thread,
                    TaskEvent::Started {
                        task: task.to_owned(),
                        tool_use: Some(task.to_owned()),
                        kind: TaskKind::Agent,
                        title: String::new(),
                        agent_type: None,
                        prompt: None,
                        model: None,
                        background: false,
                        depth: None,
                    },
                );
                self.threads.get(thread)?.record.meta.subagents.iter().find(|a| a.id == task).cloned()?
            }
        };
        if agent.child.as_ref().is_none_or(|c| !self.threads.contains_key(c)) {
            self.agent_chat(thread, &agent);
        }
        let child = self.threads.get(thread)?.record.meta.subagents.iter().find(|a| a.id == agent.id).and_then(|a| a.child.clone())?;
        Some((child, agent.id))
    }

    /// The session ended: its agents and background work with it.
    fn end_tasks(&mut self, thread: &str, status: SubagentStatus) {
        let Some(state) = self.threads.get_mut(thread) else { return };
        state.background.clear();
        // Chats its agent started run in sessions of their own.
        let running: Vec<String> =
            state.record.meta.subagents.iter().filter(|a| a.status.active() && !a.is_chat()).map(|a| a.id.clone()).collect();
        for task in running {
            self.finish_agent(thread, &task, status, None);
        }
        self.changed(ThreadChange::Meta(thread.to_owned()));
    }

    /// Stop: each task the session still runs.
    fn stop_tasks(&mut self, thread: &str, tasks: Vec<String>) -> Outcome {
        let Some(book) = self.sessions.get(thread) else {
            // No session: nothing runs any more.
            self.end_tasks(thread, SubagentStatus::Stopped);
            return self.take();
        };
        let generation = book.generation;
        for task in tasks {
            let id = self.effect_id(Pending::Call { what: "stop the task" });
            self.out.effects.push(Effect::Provider { thread: thread.to_owned(), generation, call: ProviderCall::StopTask { task }, id });
        }
        self.take()
    }

    fn upsert_activity(
        &mut self,
        thread: &str,
        id: String,
        turn: Option<String>,
        kind: ActivityKind,
        status: ActivityStatus,
        title: String,
        extra: impl FnOnce(&mut ChatActivity),
    ) {
        let now = self.now();
        let state = self.threads.get_mut(thread).unwrap();
        let index = state.record.activities.iter().position(|a| a.id == id);
        let mut activity = match index {
            Some(i) => (*state.record.activities[i]).clone(),
            None => ChatActivity {
                id: id.clone(),
                turn_id: None,
                kind,
                status,
                title: String::new(),
                detail: None,
                output: None,
                exit_code: None,
                files: None,
                created_at: now,
                updated_at: now,
                paths: None,
                tokens_before: None,
                tokens_after: None,
                site: None,
            },
        };
        if turn.is_some() {
            activity.turn_id = turn;
        }
        activity.kind = kind;
        activity.status = status;
        activity.title = title;
        activity.updated_at = now;
        extra(&mut activity);
        match index {
            Some(i) => state.record.activities[i] = Arc::new(activity.clone()),
            None => state.record.activities.push(Arc::new(activity.clone())),
        }
        let meta = self.touch(thread).unwrap();
        let sync = status != ActivityStatus::Running;
        self.journal(thread, vec![JournalEntry::Activity { activity }, meta], sync);
        self.changed(ThreadChange::Timeline(thread.to_owned()));
    }

    fn set_message(&mut self, thread: &str, message: ChatMessage, sync: bool) {
        let state = self.threads.get_mut(thread).unwrap();
        match state.record.messages.iter_mut().find(|m| m.id == message.id) {
            Some(existing) => *existing = Arc::new(message.clone()),
            None => state.record.messages.push(Arc::new(message.clone())),
        }
        let meta = self.touch(thread).unwrap();
        self.journal(thread, vec![JournalEntry::Message { message }, meta], sync);
        self.changed(ThreadChange::Timeline(thread.to_owned()));
    }

    fn item(&mut self, thread: &str, turn: &str, item: RuntimeItem, phase: Phase) {
        let now = self.now();
        let turn_id = Some(turn.to_owned()).filter(|t| !t.is_empty());
        let Some(kind) = item.kind else {
            let id = format!("assistant:{}", item.id);
            let existing = self.threads[thread].record.messages.iter().find(|m| m.id == id).cloned();
            let text = match phase {
                Phase::Completed => item.text.or_else(|| existing.as_ref().map(|m| m.text.clone())).unwrap_or_default(),
                Phase::Started => existing.as_ref().map(|m| m.text.clone()).or(item.text).unwrap_or_default(),
            };
            // The per-message reminder never belongs in a reply.
            let text = match phase {
                Phase::Completed => crate::instructions::strip_echoed_reminder(&text).unwrap_or(text),
                Phase::Started => text,
            };
            let message = ChatMessage {
                id,
                role: Role::Assistant,
                text,
                created_at: existing.as_ref().map(|m| m.created_at).unwrap_or(now),
                turn_id,
                streaming: Some(phase == Phase::Started),
                steer: None,
                context: None,
                workspace: None,
                images: None,
                files: None,
            };
            self.set_message(thread, message, phase == Phase::Completed);
            return;
        };
        let vault = self.config.vault.clone();
        let paths = item.paths.map(|paths| {
            let mut seen: Vec<String> = Vec::new();
            for path in paths {
                let relative = path.strip_prefix(&format!("{vault}/")).map(str::to_owned).unwrap_or(path);
                if !seen.contains(&relative) {
                    seen.push(relative);
                }
            }
            seen
        });
        let mut title = item.title.clone();
        let mut tokens_before = item.tokens_before;
        if kind == ActivityKind::Compaction {
            let state = &self.threads[thread];
            let existing = state.record.activities.iter().find(|a| a.id == item.id);
            tokens_before = tokens_before.or(existing.and_then(|a| a.tokens_before)).or(state.record.meta.usage.as_ref().map(|u| u.used));
            title = compaction_title(item.status, tokens_before, item.tokens_after, &item.title);
        }
        let RuntimeItem { id, status, detail, output, exit_code, files, tokens_after, site, .. } = item;
        self.upsert_activity(thread, id, turn_id, kind, status, title, |a| {
            // `{ ...existing, ...activity }`: absent fields keep what was there.
            if detail.is_some() {
                a.detail = detail;
            }
            if output.is_some() {
                a.output = output;
            }
            if exit_code.is_some() {
                a.exit_code = exit_code;
            }
            if files.is_some() {
                a.files = files;
            }
            if paths.is_some() {
                a.paths = paths;
            }
            if tokens_before.is_some() {
                a.tokens_before = tokens_before;
            }
            if tokens_after.is_some() {
                a.tokens_after = tokens_after;
            }
            if site.is_some() {
                a.site = site;
            }
        });
    }

    fn delta(&mut self, thread: &str, turn: &str, item: &str, stream: DeltaStream, text: &str) {
        let now = self.now();
        match stream {
            DeltaStream::AssistantText => {
                let id = format!("assistant:{item}");
                let state = self.threads.get_mut(thread).unwrap();
                match state.record.messages.iter_mut().rev().find(|m| m.id == id) {
                    Some(message) => {
                        Arc::make_mut(message).text.push_str(text);
                        state.version += 1;
                        self.journal(thread, vec![JournalEntry::Append { id: id.clone(), text: text.to_owned() }], false);
                        self.changed(ThreadChange::Delta { thread: thread.to_owned(), message: id });
                    }
                    None => {
                        let message = ChatMessage {
                            id,
                            role: Role::Assistant,
                            text: text.to_owned(),
                            created_at: now,
                            turn_id: Some(turn.to_owned()).filter(|t| !t.is_empty()),
                            streaming: Some(true),
                            steer: None,
                            context: None,
                            workspace: None,
                            images: None,
                            files: None,
                        };
                        self.set_message(thread, message, false);
                    }
                }
            }
            DeltaStream::CommandOutput | DeltaStream::ReasoningSummary => {
                // Shown while it runs (Electron showed nothing until a command finished);
                // the completed item replaces it.
                let state = self.threads.get_mut(thread).unwrap();
                let Some(activity) = state.record.activities.iter_mut().find(|a| a.id == item) else { return };
                let activity = Arc::make_mut(activity);
                let field = if stream == DeltaStream::CommandOutput { &mut activity.output } else { &mut activity.detail };
                let current = field.get_or_insert_with(String::new);
                if current.len() < 6000 {
                    current.push_str(text);
                }
                activity.updated_at = now;
                state.version += 1;
                let activity = activity.clone();
                self.journal(thread, vec![JournalEntry::Activity { activity }], false);
                self.changed(ThreadChange::Timeline(thread.to_owned()));
            }
        }
    }

    fn turn_completed(&mut self, thread: &str, turn: &str, outcome: TurnState, error: Option<String>, anchor: Option<String>) {
        let now = self.now();
        let state = self.threads.get_mut(thread).unwrap();
        let agent = state.record.provider().name();
        // A chat's turns run one after another: one still running that started
        // before this one was left behind (a reply the agent started by
        // itself as you sent), and it ends here as stopped.
        let started = state.record.turns.iter().find(|t| t.id == turn).map(|t| t.started_at);
        let orphans: Vec<String> = state
            .record
            .turns
            .iter()
            .filter(|t| t.state == TurnState::Running && t.id != turn && started.is_some_and(|s| t.started_at <= s))
            .map(|t| t.id.clone())
            .collect();
        let others = state.record.turns.iter().any(|t| t.state == TurnState::Running && t.id != turn && !orphans.contains(&t.id));
        state.record.meta.status = if others {
            ThreadStatus::Running
        } else if outcome == TurnState::Failed {
            ThreadStatus::Error
        } else {
            ThreadStatus::Idle
        };
        state.record.meta.error =
            (outcome == TurnState::Failed).then(|| error.clone().unwrap_or_else(|| format!("{agent} could not finish this reply.")));
        // Requests aren't cleared here: a background agent's or a subagent's
        // may still wait on you after the reply ends (T3 `b7e802bde`); the
        // driver settles the turn's own (`RequestResolved`).
        let skipped = std::mem::take(&mut state.skipping);
        let kind = state.record.turns.iter().find(|t| t.id == turn).and_then(|t| t.kind);
        // Idle compaction's clock (`engine::idle`): Claude said how long its
        // cache lives (`PromptCache`); Codex's lives about 30 minutes. A
        // compaction is never followed by another.
        if kind.is_some_and(TurnKind::is_compaction) || outcome != TurnState::Completed {
            state.prompt_cache = None;
        } else if state.record.provider() == ProviderId::Codex {
            state.prompt_cache = Some((now + idle::CODEX_CACHE_MS, idle::CODEX_CACHE_MS));
        }
        // A reply in the new session means it saved its history; so does a
        // stopped or failed one that left an anchor (T3 bc8d02ffd).
        // A reply that finished went through: no limit stopped it.
        if outcome == TurnState::Completed && state.record.meta.usage_limit().is_some_and(|stop| stop.turn.as_deref() == Some(turn)) {
            state.record.meta.set_usage_limit(None);
        }
        if outcome == TurnState::Completed || anchor.is_some() {
            state.record.meta.start = None;
        }
        let mut entries = Vec::new();
        for t in &mut state.record.turns {
            if t.id == turn {
                t.state = outcome;
                t.completed_at = Some(now);
                if error.is_some() {
                    t.error = error.clone();
                }
                if anchor.is_some() {
                    t.anchor = anchor.clone();
                }
                entries.push(JournalEntry::Turn { turn: t.clone() });
            } else if orphans.contains(&t.id) {
                t.state = TurnState::Interrupted;
                t.completed_at = Some(now);
                entries.push(JournalEntry::Turn { turn: t.clone() });
            }
        }
        let ended = |id: Option<&str>| id.is_some_and(|id| id == turn || orphans.iter().any(|o| o == id));
        for m in &mut state.record.messages {
            if ended(m.turn_id.as_deref()) && m.is_streaming() {
                Arc::make_mut(m).streaming = Some(false);
                entries.push(JournalEntry::Message { message: (**m).clone() });
            }
        }
        for a in &mut state.record.activities {
            if ended(a.turn_id.as_deref()) && a.status == ActivityStatus::Running {
                let own = a.turn_id.as_deref() == Some(turn);
                let activity = Arc::make_mut(a);
                activity.status = if outcome == TurnState::Completed && own { ActivityStatus::Completed } else { ActivityStatus::Failed };
                // A compaction stopped part way says so, not "Compacting" (T3).
                if activity.kind == ActivityKind::Compaction && outcome != TurnState::Completed {
                    activity.title = match outcome {
                        TurnState::Failed => "Context compaction failed".into(),
                        _ if skipped => "Compaction skipped to send your message".into(),
                        _ => "Context compaction stopped".into(),
                    };
                }
                entries.push(JournalEntry::Activity { activity: (**a).clone() });
            }
        }
        // A stopped or failed reply hands the queue back to the composer;
        // a compaction stopped to send a message sends it.
        if outcome != TurnState::Completed && !state.record.meta.queued.is_empty() && !skipped {
            state.held = true;
        }
        entries.push(self.touch(thread).unwrap());
        self.journal(thread, entries, true);
        self.changed(ThreadChange::Meta(thread.to_owned()));
        self.changed(ThreadChange::Timeline(thread.to_owned()));
        self.changed(ThreadChange::Requests(thread.to_owned()));
        self.changed(ThreadChange::Queue(thread.to_owned()));
        self.write_note(thread);
        // A reply that completed moves past a held queue for what nobody reviews.
        if outcome == TurnState::Completed && !kind.is_some_and(TurnKind::is_automatic) {
            self.release_unattended(thread);
        }
        // Queued follow-ups go out when the reply ends (T3 queued follow-up).
        self.drain(thread);
    }

    /// Whether a chat may leave memory (`Unload`): only one that is stored
    /// and settled. Not while a reply, a compaction, a session start or any
    /// other effect for it runs, nor with requests waiting on the user,
    /// queued messages, background work, agents running (its own, or its
    /// parent's agent it is the chat of), a title or a note being written.
    pub fn unloadable(&self, thread: &str) -> bool {
        let Some(state) = self.threads.get(thread) else { return false };
        let record = &state.record;
        let stored = !(record.messages.is_empty() && record.turns.is_empty());
        let settled = !record.meta.status.busy()
            && state.approvals.is_empty()
            && record.meta.queued.is_empty()
            && state.background.is_empty()
            && !state.compacting
            && state.titling.is_none()
            && !record.meta.subagents.iter().any(|a| a.status.active())
            // A compaction is due before the cache expires: it stays to run it.
            && self.idle_window(thread, self.clock.now()).is_none();
        let agent_running = record.meta.subagent_of.as_ref().is_some_and(|of| {
            self.threads.get(&of.thread).is_some_and(|p| p.record.meta.subagents.iter().any(|a| a.id == of.task && a.status.active()))
        });
        let effects = self.notes.contains_key(thread)
            || self.deferred_notes.contains(thread)
            || self.pending.values().any(|p| match p {
                // Stop's deadline outlives the reply it guards: once the
                // chat has settled it has nothing left to do (its timer
                // finds the chat gone or not replying), so it keeps nothing.
                Pending::Stop { .. } => false,
                Pending::Start { thread: t, .. }
                | Pending::Send { thread: t, .. }
                | Pending::Respond { thread: t }
                | Pending::Compact { thread: t }
                | Pending::Note { thread: t }
                | Pending::Steer { thread: t, .. }
                | Pending::Rewind { thread: t, .. }
                | Pending::Title { thread: t } => t == thread,
                Pending::Other | Pending::Call { .. } => false,
            });
        stored && settled && !agent_running && !effects
    }

    /// A steer the reply didn't take (it ended first, or its session went):
    /// it goes first in the queue and out as the next message, unless you
    /// stopped that reply, when it waits in the composer as a stopped
    /// reply's queue does (Stop means stop).
    fn steer_missed(&mut self, thread: &str, item: QueuedMessage, turn: &str) {
        let stopped =
            self.threads.get(thread).is_some_and(|t| t.record.turns.iter().any(|x| x.id == turn && x.state == TurnState::Interrupted))
                || self.pending.values().any(|p| matches!(p, Pending::Stop { thread: t, .. } if t == thread));
        let Some(state) = self.threads.get_mut(thread) else { return };
        state.record.meta.queued.insert(0, item);
        if stopped {
            state.held = true;
        }
        self.meta_changed(thread, true);
        self.changed(ThreadChange::Queue(thread.to_owned()));
        self.drain(thread);
    }

    /// Messages nobody reviews (an agent's wake, a scheduled run, a limit's
    /// resume, an answer sent by message) wait in a held queue only until a
    /// reply completes; then the first goes (T3 `8ab098a4a`).
    fn release_unattended(&mut self, thread: &str) {
        const UNATTENDED: [&str; 5] = ["wake:", "subagent-wake:", "schedule:", "limit-resume:", "async-answer:"];
        let Some(state) = self.threads.get_mut(thread) else { return };
        if !state.held || state.record.meta.status.busy() || state.compacting {
            return;
        }
        let Some(at) = state.record.meta.queued.iter().position(|q| UNATTENDED.iter().any(|p| q.id.starts_with(p))) else { return };
        let item = state.record.meta.queued.remove(at);
        if state.record.meta.queued.is_empty() {
            state.held = false;
        }
        self.meta_changed(thread, true);
        self.changed(ThreadChange::Queue(thread.to_owned()));
        let outcome = self.send(thread, item.id, item.text, item.context, item.workspace, item.images, item.files);
        self.absorb(outcome);
    }

    /// `/goal`, `/goal clear` and `/goal pause`: no message, no turn; the
    /// session answers with the goal (a notice for `/goal`).
    fn goal_command(&mut self, thread: &str, call: crate::goals::GoalCall) -> Outcome {
        if call == crate::goals::GoalCall::Pause && self.threads.get(thread).is_some_and(|t| t.goal.is_none()) {
            return self.goal_notice(thread, "No goal is set.");
        }
        if call == crate::goals::GoalCall::Show && self.sessions.get(thread).is_none() {
            let text = self
                .threads
                .get(thread)
                .and_then(|t| t.goal.as_ref())
                .map_or("No goal is set.".to_owned(), crate::goals::ThreadGoal::describe);
            return self.goal_notice(thread, &text);
        }
        let generation = self.ensure_session(thread);
        let id = self.effect_id(Pending::Call { what: "change the goal" });
        self.out.effects.push(Effect::Provider {
            thread: thread.to_owned(),
            generation,
            call: ProviderCall::Goal { call, input: None },
            id,
        });
        self.take()
    }

    fn goal_notice(&mut self, thread: &str, text: &str) -> Outcome {
        let id = self.unique("notice");
        self.upsert_activity(thread, id, None, ActivityKind::Notice, ActivityStatus::Completed, text.to_owned(), |_| {});
        self.take()
    }

    /// `Command::RestartSession`: the session ends (its process group with
    /// it); the next message resumes the conversation in a new one.
    fn restart_session(&mut self, thread: &str) -> Outcome {
        let Some(state) = self.threads.get(thread) else { return Outcome::fail("This chat no longer exists.") };
        let name = state.record.provider().name();
        if state.record.meta.status.busy() {
            return Outcome::fail(format!("{name} is still replying. Stop it before restarting its session."));
        }
        if self.sessions.get(thread).is_none() {
            return self.goal_notice(thread, &format!("{name}’s session isn’t running: your next message starts a new one."));
        }
        self.retire(thread);
        // Claude starts in the background, as for a new chat (D3).
        let restarted = if state_provider(&self.threads[thread]) == ProviderId::Claude && !self.threads[thread].record.turns.is_empty() {
            self.ensure_session(thread);
            "restarted"
        } else {
            "ended"
        };
        self.goal_notice(thread, &format!("{name}’s session was {restarted}: it picks up your MCP servers and settings as they are now."))
    }

    /// The session saved an entry past where a rewind or fork started it:
    /// the next one resumes its latest entry instead of starting there again
    /// (T3 bc8d02ffd). A turn stopped before Claude saved anything keeps the
    /// start. True when the start was cleared.
    fn moved_on(&mut self, thread: &str) -> bool {
        self.threads.get_mut(thread).is_some_and(|state| state.record.meta.start.take().is_some())
    }

    /// A compaction asked for is no longer coming; whether one was.
    fn reset_compaction(&mut self, thread: &str) -> bool {
        let Some(state) = self.threads.get_mut(thread) else { return false };
        let was = state.compacting;
        state.compacting = false;
        state.auto = None;
        state.skipping = false;
        was
    }

    fn fail_thread(&mut self, thread: &str, message: &str) {
        let now = self.now();
        let error_id = self.unique("error");
        self.reset_compaction(thread);
        let Some(state) = self.threads.get_mut(thread) else { return };
        state.record.meta.status = ThreadStatus::Error;
        state.record.meta.error = Some(message.to_owned());
        // Nothing waits on you in a reply that failed: its cards go, but
        // questions stay, answered by your next message.
        self.requests_lost(thread);
        let Some(state) = self.threads.get_mut(thread) else { return };
        if !state.record.meta.queued.is_empty() {
            state.held = true;
            self.out.changes.push(ThreadChange::Queue(thread.to_owned()));
        }
        let Some(state) = self.threads.get_mut(thread) else { return };
        let mut entries = Vec::new();
        for t in &mut state.record.turns {
            if t.state == TurnState::Running {
                t.state = TurnState::Failed;
                t.error = Some(message.to_owned());
                t.completed_at = Some(now);
                entries.push(JournalEntry::Turn { turn: t.clone() });
            }
        }
        for m in &mut state.record.messages {
            if m.is_streaming() {
                Arc::make_mut(m).streaming = Some(false);
                entries.push(JournalEntry::Message { message: (**m).clone() });
            }
        }
        for a in &mut state.record.activities {
            if a.status == ActivityStatus::Running {
                Arc::make_mut(a).status = ActivityStatus::Failed;
                entries.push(JournalEntry::Activity { activity: (**a).clone() });
            }
        }
        let error = ChatActivity {
            id: error_id,
            turn_id: None,
            kind: ActivityKind::Error,
            status: ActivityStatus::Failed,
            title: message.to_owned(),
            detail: None,
            output: None,
            exit_code: None,
            files: None,
            created_at: now,
            updated_at: now,
            paths: None,
            tokens_before: None,
            tokens_after: None,
            site: None,
        };
        state.record.activities.push(Arc::new(error.clone()));
        entries.push(JournalEntry::Activity { activity: error });
        let conversation = !state.record.messages.is_empty();
        entries.push(self.touch(thread).unwrap());
        self.journal(thread, entries, true);
        self.changed(ThreadChange::Meta(thread.to_owned()));
        self.changed(ThreadChange::Timeline(thread.to_owned()));
        // A prestarted session that failed before any message has nothing to note.
        if conversation {
            self.write_note(thread);
        }
    }

    /// Resume at reset and snooze until reset, as the banner sets them.
    fn limit_recovery(&mut self, thread: &str, resume: Option<bool>, snooze: Option<bool>) {
        let now = self.now();
        let Some(state) = self.threads.get_mut(thread) else { return };
        let Some(mut stop) = state.record.meta.usage_limit() else { return };
        if !stop.schedulable() {
            self.out.error = Some("The limit's reset time isn't known, so it can't be scheduled. Send again once it resets.".into());
            return;
        }
        let passed = stop.resets_at.is_some_and(|at| at <= now);
        if let Some(resume) = resume {
            stop.resume = resume;
        }
        if let Some(snooze) = snooze {
            // T3: a reset that has passed can't be snoozed until.
            if snooze && passed {
                self.out.error = Some("The limit has reset already. Send again to carry on.".into());
                return;
            }
            stop.snooze = snooze;
            let action = if snooze { OrganizeAction::Settle } else { OrganizeAction::Unsettle };
            state.record.meta.lifecycle = lifecycle::organize(&state.record.meta.lifecycle, state.activity(), action, now);
        }
        state.record.meta.set_usage_limit(Some(stop));
        self.meta_changed(thread, true);
        // Set after the reset already passed: it happens now.
        if passed {
            self.limit_reset(thread);
        }
    }

    /// The reset passed: wake a snoozed chat; resume one set to.
    fn limit_reset(&mut self, thread: &str) {
        let now = self.now();
        let Some(state) = self.threads.get_mut(thread) else { return };
        let Some(stop) = state.record.meta.usage_limit() else { return };
        if !stop.due(now) {
            return;
        }
        if stop.snooze {
            state.record.meta.lifecycle =
                lifecycle::organize(&state.record.meta.lifecycle, state.activity(), OrganizeAction::Unsettle, now);
        }
        let busy = state.record.meta.status.busy();
        state.record.meta.set_usage_limit(None);
        self.meta_changed(thread, true);
        // Days after the reset (the app was closed), it doesn't carry on by itself.
        if stop.resume && !busy && !stop.overdue(now) {
            // One resume per stop: the id makes a second delivery a no-op.
            let client_id = format!("limit-resume:{}:{}", stop.turn.as_deref().unwrap_or("turn"), stop.resets_at.unwrap_or(0));
            let outcome = self.command(Command::Send {
                thread: thread.to_owned(),
                client_id,
                text: crate::limits::RESUME_TEXT.into(),
                context: Vec::new(),
                workspace: None,
            });
            self.absorb(outcome);
        }
    }

    /// Summaries of loaded chats, for merging into the stored list.
    pub fn summaries(&self) -> Vec<ThreadSummary> {
        self.threads.values().filter(|t| !t.record.messages.is_empty()).map(ThreadState::summary).collect()
    }
}

fn state_provider(state: &ThreadState) -> ProviderId {
    state.record.provider()
}

/// The id of the last message you sent (not a steer), which a reply answers.
fn last_user_message(record: &ThreadRecord) -> Option<String> {
    record.messages.iter().rev().find(|m| m.role == Role::User && m.steer != Some(true)).map(|m| m.id.clone())
}

/// `turnsBefore`: the turns a rewind keeps, those before `turn` (all of them
/// for a message that never started one).
fn turns_before(turns: &[ChatTurn], turn: Option<&str>) -> Vec<ChatTurn> {
    match turn.and_then(|id| turns.iter().position(|t| t.id == id)) {
        Some(index) => turns[..index].to_vec(),
        None => turns.to_vec(),
    }
}

/// The longest conversation a fresh Antigravity session is told (its tail).
const REPLAY_LIMIT: usize = 200_000;

/// A chat's conversation so far, for a fresh Antigravity session (a rewind,
/// a fork, a session agy lost): each message under who said it, with the
/// oldest dropped past [`REPLAY_LIMIT`] characters.
pub fn replay_history(record: &ThreadRecord) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut size = 0;
    for message in record.messages.iter().rev() {
        let text = message.text.trim();
        if text.is_empty() {
            continue;
        }
        let who = match message.role {
            Role::User => "User",
            Role::Assistant => "Assistant",
        };
        let part = format!("{who}:\n{text}");
        size += part.len() + 2;
        if size > REPLAY_LIMIT && !parts.is_empty() {
            break;
        }
        parts.push(part);
    }
    parts.reverse();
    format!(
        "This conversation continues an earlier one, which is below as it stood. Read it as the history so far, then answer the message after it.\n\n<conversation>\n{}\n</conversation>",
        parts.join("\n\n")
    )
}

/// The model a turn asks for: Codex's own id; for Claude, with `[1m]` for
/// the 1M window (`turnModel`).
fn turn_model(settings: &ChatSettings) -> Option<String> {
    match settings.provider() {
        ProviderId::Codex | ProviderId::OpenCode | ProviderId::Antigravity => settings.model.clone(),
        ProviderId::Claude => crate::models::claude_api_model(settings, &[]),
    }
}

/// Electron's `recover`, with the journal lines for what it changed.
fn recover(record: &mut ThreadRecord) -> Option<Vec<JournalEntry>> {
    let turns: Vec<String> = record.turns.iter().filter(|t| t.state == TurnState::Running).map(|t| t.id.clone()).collect();
    let messages: Vec<String> = record.messages.iter().filter(|m| m.is_streaming()).map(|m| m.id.clone()).collect();
    let activities: Vec<String> = record.activities.iter().filter(|a| a.status == ActivityStatus::Running).map(|a| a.id.clone()).collect();
    if !record.recover(RECOVERED_REASON) {
        return None;
    }
    let mut entries: Vec<JournalEntry> =
        record.turns.iter().filter(|t| turns.contains(&t.id)).map(|t| JournalEntry::Turn { turn: t.clone() }).collect();
    entries.extend(record.messages.iter().filter(|m| messages.contains(&m.id)).map(|m| JournalEntry::Message { message: (**m).clone() }));
    entries.extend(
        record.activities.iter().filter(|a| activities.contains(&a.id)).map(|a| JournalEntry::Activity { activity: (**a).clone() }),
    );
    Some(entries)
}

/// A stored chat comes back without a session: the agents that ran inside
/// its last one stopped with it (as of the chat's last change). Whether any did.
fn end_session_agents(record: &mut ThreadRecord) -> bool {
    let closed = record.meta.updated_at;
    let mut ended = false;
    for agent in record.meta.subagents.iter_mut().filter(|a| a.status.active() && !a.is_chat()) {
        agent.status = SubagentStatus::Stopped;
        agent.completed_at = Some(closed.max(agent.started_at));
        ended = true;
    }
    ended
}

/// `compactionTitle`: "Context compacted 180k → 42k tokens" when both are known.
pub fn compaction_title(status: ActivityStatus, before: Option<i64>, after: Option<i64>, title: &str) -> String {
    fn count(value: i64) -> String {
        if value >= 1_000_000 {
            let text = format!("{:.1}", value as f64 / 1_000_000.);
            format!("{}M", text.trim_end_matches(".0"))
        } else if value >= 1000 {
            format!("{}k", (value as f64 / 1000.).round() as i64)
        } else {
            value.to_string()
        }
    }
    match status {
        ActivityStatus::Running => "Compacting context".into(),
        ActivityStatus::Failed => title.to_owned(),
        _ => match (before, after) {
            (Some(b), Some(a)) => format!("Context compacted {} → {} tokens", count(b), count(a)),
            _ => "Context compacted".into(),
        },
    }
}

mod delegation;
mod idle;
mod switches;
pub use idle::{CLAUDE_FALLBACK_CACHE_MS, CODEX_CACHE_MS, IDLE_LEAD_MS};
pub use switches::{SWITCH_PREFIX, Switch};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_delegation;
#[cfg(test)]
mod tests_idle;
#[cfg(test)]
mod tests_limits;
