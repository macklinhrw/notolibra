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
    /// The app tools are offered (M3).
    pub tools: bool,
    /// Claude compacts by itself at this many tokens (`chatAutoCompact`,
    /// Settings → Chat); `None`: its own default.
    pub auto_compact: Option<i64>,
}

impl EngineConfig {
    pub fn new(vault: impl Into<String>) -> Self {
        EngineConfig { vault: vault.into(), max_idle_sessions: 3, tools: false, auto_compact: None }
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
}

impl ThreadState {
    pub fn summary(&self) -> ThreadSummary {
        ThreadSummary::of(&self.record, !self.approvals.is_empty())
    }

    fn activity(&self) -> lifecycle::Activity {
        lifecycle::Activity { status: self.record.meta.status, last_activity_at: self.record.last_activity(), waiting: !self.approvals.is_empty() }
    }
}

#[derive(Clone, Debug)]
pub enum Command {
    /// A new, empty chat (not stored until its first message).
    Create { id: ThreadId, settings: SettingsPatch },
    /// A chat read from the store.
    Insert(Box<ThreadRecord>),
    /// `client_id` becomes the message id: sending it again does nothing.
    Send { thread: ThreadId, client_id: String, text: String, context: Vec<ContextRecord>, workspace: Option<String> },
    /// `Send` with images, already stored in the chat's image folder
    /// (`images/<thread>/<file>`); the text may then be empty.
    SendImages { thread: ThreadId, client_id: String, text: String, context: Vec<ContextRecord>, workspace: Option<String>, images: Vec<ChatImage> },
    Interrupt { thread: ThreadId },
    /// Starts a Claude chat's session before its first Send (D3: its 245 ms
    /// start is hidden behind the composer's focus or the provider's choice).
    /// Codex starts in 20 ms and waits for Send.
    Prestart { thread: ThreadId },
    Respond { thread: ThreadId, request: String, decision: ApprovalDecision, answers: Option<QuestionAnswers> },
    Configure { thread: ThreadId, patch: SettingsPatch },
    Rename { thread: ThreadId, title: String },
    Organize { thread: ThreadId, action: OrganizeAction },
    Compact { thread: ThreadId },
    Delete { thread: ThreadId },
    /// Leaves memory (its session is retired); the stored chat stays.
    Unload { thread: ThreadId },
    /// A follow-up for after the reply under way (or a compaction); sent at
    /// once when nothing runs.
    Queue { thread: ThreadId, item: QueuedMessage },
    /// Takes a queued message back (to edit it, or a held queue to the composer).
    Unqueue { thread: ThreadId, id: String },
    /// Sends a message into the running reply (`item.id` becomes the message id).
    Steer { thread: ThreadId, item: QueuedMessage },
    /// Steers with a queued message.
    SteerQueued { thread: ThreadId, id: String },
    /// "Edit from here": the chat goes back to before this user message,
    /// in the record, the agent's history and the conversation note.
    Rewind { thread: ThreadId, message: String },
    /// "Fork from here": a new chat `id` with the conversation through this
    /// message's turn, the agent's history forked with it.
    Fork { thread: ThreadId, message: String, id: ThreadId },
}

/// What views need to redraw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThreadChange {
    Meta(ThreadId),
    /// Messages, activities or turns were added, replaced or removed.
    Timeline(ThreadId),
    /// Only this message's text grew.
    Delta { thread: ThreadId, message: String },
    Requests(ThreadId),
    /// The queue of follow-ups changed.
    Queue(ThreadId),
    Removed(ThreadId),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    StartSession { thread: ThreadId, generation: u64, spec: SessionSpec, id: EffectId },
    RetireSession { thread: ThreadId, generation: u64 },
    /// Calls on a session run in order, after its start.
    Provider { thread: ThreadId, generation: u64, call: ProviderCall, id: EffectId },
    Journal { thread: ThreadId, entries: Vec<JournalEntry>, sync: bool },
    /// Appends what's finished to the chat's note (the record is read from the engine).
    WriteNote { thread: ThreadId, id: EffectId },
    /// Cuts the conversation note before your `keep`th message (a rewind).
    CutNote { thread: ThreadId, keep: usize },
    /// The chat's files go (its note stays).
    Delete { thread: ThreadId },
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
    Start { thread: ThreadId, generation: u64 },
    Send { thread: ThreadId, message: String },
    Respond { thread: ThreadId },
    Compact { thread: ThreadId },
    Other,
    Note { thread: ThreadId },
    Steer { thread: ThreadId, item: QueuedMessage, turn: String },
    Rewind { thread: ThreadId, message: String },
}

pub struct ChatEngine {
    config: EngineConfig,
    clock: Box<dyn Clock>,
    threads: HashMap<ThreadId, ThreadState>,
    sessions: HashMap<ThreadId, SessionBook>,
    pending: HashMap<EffectId, Pending>,
    /// One note write at a time per chat; another turn while one runs writes again after it.
    notes: HashMap<ThreadId, bool>,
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
            next_effect: 1,
            next_generation: 1,
            counter: 0,
            last_now: 0,
            out: Outcome::default(),
        }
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
            Command::Send { thread, client_id, text, context, workspace } => return self.send(&thread, client_id, text, context, workspace, Vec::new()),
            Command::SendImages { thread, client_id, text, context, workspace, images } => return self.send(&thread, client_id, text, context, workspace, images),
            Command::Interrupt { thread } => return self.interrupt(&thread),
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
                    self.meta_changed(&thread, true);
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
                if self.threads.remove(&thread).is_some() {
                    self.retire(&thread);
                    self.out.effects.push(Effect::Delete { thread: thread.clone() });
                    self.changed(ThreadChange::Removed(thread));
                }
            }
            Command::Unload { thread } => {
                if self.threads.get(&thread).is_some_and(|t| !t.record.meta.status.busy() && t.approvals.is_empty()) {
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
            Command::Steer { thread, item } => return self.steer(&thread, item),
            Command::SteerQueued { thread, id } => {
                let Some(state) = self.threads.get_mut(&thread) else { return self.take() };
                let Some(at) = state.record.meta.queued.iter().position(|q| q.id == id) else { return self.take() };
                if state.record.running_turn().is_some_and(|t| t.kind == Some(TurnKind::Compaction)) {
                    return Outcome::fail(COMPACTING);
                }
                let item = state.record.meta.queued.remove(at);
                self.meta_changed(&thread, true);
                self.changed(ThreadChange::Queue(thread.clone()));
                let outcome = self.steer(&thread, item);
                self.absorb(outcome);
            }
            Command::Rewind { thread, message } => return self.rewind(&thread, &message),
            Command::Fork { thread, message, id } => return self.fork(&thread, &message, id),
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
            lifecycle: Lifecycle::default(),
            extra: Default::default(),
        };
        let record = ThreadRecord { meta, messages: Vec::new(), activities: Vec::new(), turns: Vec::new() };
        self.threads.insert(id.clone(), ThreadState { record, approvals: Vec::new(), compacting: false, version: 1, held: false });
        self.changed(ThreadChange::Meta(id));
        self.take()
    }

    fn insert(&mut self, mut record: ThreadRecord) -> Outcome {
        let id = record.meta.id.clone();
        if self.threads.contains_key(&id) {
            return self.take();
        }
        let recovered = recover(&mut record);
        let needs_note = record.meta.note.is_none() && !record.messages.is_empty();
        // A queue saved before the app closed comes back to the composer; it never sends by itself.
        let held = !record.meta.queued.is_empty();
        self.threads.insert(id.clone(), ThreadState { record, approvals: Vec::new(), compacting: false, version: 1, held });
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

    fn send(&mut self, thread: &str, client_id: String, text: String, context: Vec<ContextRecord>, workspace: Option<String>, images: Vec<ChatImage>) -> Outcome {
        let now = self.now();
        let Some(state) = self.threads.get_mut(thread) else { return Outcome::fail("This chat no longer exists.") };
        if state.record.messages.iter().any(|m| m.id == client_id) {
            return self.take();
        }
        let agent = state.record.provider().name();
        if state.record.meta.status.busy() {
            return Outcome::fail(format!("{agent} is still replying. Stop it or wait before sending another message."));
        }
        if text.trim().is_empty() && images.is_empty() {
            return Outcome::fail("Write a message first.");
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
        };
        // Sending is real activity: a settled chat wakes.
        state.record.meta.lifecycle = lifecycle::wake(&state.record.meta.lifecycle, state.activity(), now);
        state.record.meta.status = ThreadStatus::Starting;
        state.record.meta.error = None;
        if state.record.messages.is_empty() {
            state.record.meta.title = if !text.trim().is_empty() {
                instructions::title_from(&text)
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
        let input = TurnInput {
            text: instructions::turn_text(&text, &context, workspace.as_deref(), !images.is_empty()),
            mode: settings.mode,
            model: turn_model(&settings),
            effort: settings.effort.clone(),
            // File names in the chat's image folder; the service makes them paths.
            images: images.iter().map(|image| image.file.clone()).collect(),
        };
        let id = self.effect_id(Pending::Send { thread: thread.to_owned(), message: client_id });
        self.out.effects.push(Effect::Provider { thread: thread.to_owned(), generation, call: ProviderCall::SendTurn(input), id });
        self.take()
    }

    /// What a live session was started with that it cannot change later; a
    /// difference restarts it. Codex reads everything per turn.
    fn session_key(settings: &ChatSettings) -> String {
        match settings.provider() {
            ProviderId::Codex => "codex".into(),
            ProviderId::Claude => format!("claude:{:?}:{:?}:{:?}", settings.effort, settings.fast, settings.thinking),
        }
    }

    /// The session key with this engine's Claude auto-compact size, a launch flag too.
    fn key_of(&self, settings: &ChatSettings) -> String {
        match settings.provider() {
            ProviderId::Codex => Self::session_key(settings),
            ProviderId::Claude => format!("{}:{:?}", Self::session_key(settings), self.config.auto_compact),
        }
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
        if let Some(book) = self.sessions.get_mut(thread) {
            if book.key == key {
                book.used = now;
                return book.generation;
            }
            self.retire(thread);
        }
        let mut idle: Vec<(ThreadId, Millis)> = self
            .sessions
            .iter()
            .filter(|(id, _)| self.threads.get(*id).is_none_or(|t| !t.record.meta.status.busy() && t.approvals.is_empty()))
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
            instructions: instructions::developer_instructions(&self.config.vault, self.config.tools),
            auto_compact: self.config.auto_compact.filter(|_| meta.settings.provider() == ProviderId::Claude),
        };
        let generation = self.next_generation;
        self.next_generation += 1;
        self.sessions.insert(thread.to_owned(), SessionBook { generation, key, used: now });
        let id = self.effect_id(Pending::Start { thread: thread.to_owned(), generation });
        self.out.effects.push(Effect::StartSession { thread: thread.to_owned(), generation, spec, id });
        generation
    }

    fn retire(&mut self, thread: &str) {
        if let Some(book) = self.sessions.remove(thread) {
            self.out.effects.push(Effect::RetireSession { thread: thread.to_owned(), generation: book.generation });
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
                let id = self.effect_id(Pending::Other);
                self.out.effects.push(Effect::Provider { thread: thread.to_owned(), generation, call: ProviderCall::Interrupt, id });
            }
        }
        self.take()
    }

    fn respond(&mut self, thread: &str, request: String, decision: ApprovalDecision, answers: Option<QuestionAnswers>) -> Outcome {
        let Some(book) = self.sessions.get(thread) else { return Outcome::fail("This request is no longer waiting for an answer.") };
        let generation = book.generation;
        let id = self.effect_id(Pending::Respond { thread: thread.to_owned() });
        self.out.effects.push(Effect::Provider { thread: thread.to_owned(), generation, call: ProviderCall::Respond { request, decision, answers }, id });
        self.take()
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
        if patch.provider.is_some_and(|p| p != current) {
            state.record.meta.provider_thread_id = None;
            // A prestarted session belongs to the other provider.
            self.retire(thread);
            self.meta_changed(thread, true);
            return self.take();
        }
        self.meta_changed(thread, true);
        let Some(generation) = self.sessions.get(thread).map(|b| b.generation).filter(|_| current == ProviderId::Claude) else { return self.take() };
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
            self.out.effects.push(Effect::Provider { thread: thread.to_owned(), generation, call: ProviderCall::SetModel(turn_model(&after)), id });
        }
        self.take()
    }

    fn compact(&mut self, thread: &str) -> Outcome {
        let Some(state) = self.threads.get_mut(thread) else { return self.take() };
        if state.record.meta.provider_thread_id.is_none() || state.record.messages.is_empty() {
            return Outcome::fail("Start a conversation before compacting this chat.");
        }
        // While a reply runs, the compaction waits its turn behind it (T3 queues /compact too).
        if state.record.meta.status.busy() {
            if !state.record.meta.queued.iter().any(|q| q.compact) {
                let id = self.unique("compact");
                let state = self.threads.get_mut(thread).unwrap();
                state.record.meta.queued.push(QueuedMessage { id, text: String::new(), context: Vec::new(), workspace: None, images: Vec::new(), compact: true });
                self.meta_changed(thread, true);
                self.changed(ThreadChange::Queue(thread.to_owned()));
            }
            return self.take();
        }
        state.compacting = true;
        let generation = self.ensure_session(thread);
        let id = self.effect_id(Pending::Compact { thread: thread.to_owned() });
        self.out.effects.push(Effect::Provider { thread: thread.to_owned(), generation, call: ProviderCall::Compact, id });
        self.take()
    }

    /// Sends the first queued follow-up (or compaction) when the chat is free.
    fn drain(&mut self, thread: &str) {
        let Some(state) = self.threads.get_mut(thread) else { return };
        if state.record.meta.status.busy() || state.held || state.record.meta.queued.is_empty() {
            return;
        }
        let item = state.record.meta.queued.remove(0);
        self.meta_changed(thread, true);
        self.changed(ThreadChange::Queue(thread.to_owned()));
        let outcome = if item.compact { self.compact(thread) } else { self.send(thread, item.id, item.text, item.context, item.workspace, item.images) };
        self.absorb(outcome);
    }

    /// `steer`: the message joins the reply under way; a chat that isn't
    /// replying sends it as a new message instead.
    fn steer(&mut self, thread: &str, item: QueuedMessage) -> Outcome {
        let Some(state) = self.threads.get(thread) else { return Outcome::fail("This chat no longer exists.") };
        let Some(turn) = state.record.running_turn().cloned().filter(|_| state.record.meta.status.busy()) else {
            let outcome = self.send(thread, item.id, item.text, item.context, item.workspace, item.images);
            return outcome;
        };
        // A compaction runs as a turn of its own; the message waits for it (T3 refuses this steer too).
        if turn.kind == Some(TurnKind::Compaction) {
            return Outcome::fail(COMPACTING);
        }
        let Some(generation) = self.sessions.get(thread).map(|b| b.generation) else { return Outcome::fail("This reply is no longer running.") };
        let settings = state.record.meta.settings.clone();
        let input = TurnInput {
            text: instructions::turn_text(&item.text, &item.context, item.workspace.as_deref(), !item.images.is_empty()),
            mode: settings.mode,
            model: turn_model(&settings),
            effort: settings.effort.clone(),
            images: item.images.iter().map(|image| image.file.clone()).collect(),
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
            start = last.map(|l| SessionStart { resume_at: None, fork: Some(ForkStart { turn_id: l.id.clone(), anchor: l.anchor.clone(), ..fork }) });
            self.retire(thread);
        } else if let (Some(turn), Some(_)) = (&message.turn_id, &record.meta.provider_thread_id) {
            match provider {
                ProviderId::Codex => {
                    // Codex forgets the turns first; its files stay as they are.
                    let generation = self.ensure_session(thread);
                    let id = self.effect_id(Pending::Rewind { thread: thread.to_owned(), message: message.id.clone() });
                    self.out.effects.push(Effect::Provider { thread: thread.to_owned(), generation, call: ProviderCall::Revert { before_turn: turn.clone() }, id });
                    return self.take();
                }
                ProviderId::Claude => {
                    // Claude resumes at the last entry of the turn before; with none kept, it starts afresh.
                    let anchor = kept.iter().rev().find_map(|t| t.anchor.clone());
                    if !kept.is_empty() && (anchor.is_none() || kept.last().and_then(|t| t.anchor.clone()) != anchor) {
                        return Outcome::fail("This chat’s earlier replies are from before rewinding was possible, so Claude can’t rewind to here. Fork it or start a new chat instead.");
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
        let removed_turns: Vec<String> = record.turns.iter().filter(|t| !kept_turns.iter().any(|k| k.id == t.id)).map(|t| t.id.clone()).collect();
        let removed = |created: Millis, turn: Option<&String>| created >= message.created_at || turn.is_some_and(|t| removed_turns.contains(t));
        let users_before = record.messages.iter().filter(|m| m.role == Role::User && m.created_at < message.created_at).count();
        record.messages.retain(|m| !removed(m.created_at, m.turn_id.as_ref()));
        record.activities.retain(|a| !removed(a.created_at, a.turn_id.as_ref()));
        record.turns = kept_turns;
        // Claude chats with nothing kept start a new session, as does a fork rewound to its start; Codex keeps its (now empty) thread.
        let fresh = (record.provider() == ProviderId::Claude || record.meta.start.as_ref().is_some_and(|s| s.fork.is_some())) && record.turns.is_empty();
        if fresh {
            record.meta.provider_thread_id = None;
            record.meta.usage = None;
            record.meta.start = None;
        } else {
            record.meta.start = start;
        }
        record.meta.status = ThreadStatus::Idle;
        record.meta.error = None;
        state.approvals.clear();
        // The conversation note loses the same messages: cut at that message's heading.
        let mut cut_note = None;
        if let Some(note) = record.meta.note.as_mut()
            && message.created_at <= note.through
        {
            note.through = record.messages.iter().map(|m| m.created_at).chain(record.activities.iter().map(|a| a.created_at)).max().unwrap_or(0);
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
        let turn = source.messages.iter().find(|m| m.id == message_id).and_then(|m| m.turn_id.as_ref()).and_then(|t| source.turns.iter().position(|turn| &turn.id == t));
        let Some(index) = turn else { return Outcome::fail("That reply is no longer in this chat.") };
        let turn = source.turns[index].clone();
        if turn.state == TurnState::Running {
            return Outcome::fail("Wait for this reply to finish before forking from it.");
        }
        if source.provider() == ProviderId::Claude && source.meta.provider_thread_id.is_some() && turn.anchor.is_none() {
            return Outcome::fail("This reply is from before forking was possible, so Claude can’t fork from here.");
        }
        let turns: Vec<ChatTurn> = source.turns[..=index].to_vec();
        let end = source.messages.iter().filter(|m| m.turn_id.as_deref() == Some(turn.id.as_str())).map(|m| m.created_at).fold(turn.completed_at.unwrap_or(0), i64::max);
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
        meta.start = source.meta.provider_thread_id.clone().map(|from| SessionStart { resume_at: None, fork: Some(ForkStart { provider_thread_id: from, turn_id: turn.id.clone(), anchor: turn.anchor.clone() }) });
        meta.provider_thread_id = None;
        let record = ThreadRecord {
            meta,
            messages: source.messages.iter().filter(|m| within(m.turn_id.as_ref(), m.created_at)).cloned().collect(),
            activities: source.activities.iter().filter(|a| within(a.turn_id.as_ref(), a.created_at)).cloned().collect(),
            turns,
        };
        let entries = vec![JournalEntry::Meta { meta: record.meta.clone() }];
        self.threads.insert(id.clone(), ThreadState { record, approvals: Vec::new(), compacting: false, version: 1, held: false });
        // Its first journal line stores it whole; its note is written now, from the conversation it starts with.
        self.journal(&id, entries, true);
        self.write_note(&id);
        self.changed(ThreadChange::Meta(id.clone()));
        self.changed(ThreadChange::Timeline(id));
        self.take()
    }

    fn write_note(&mut self, thread: &str) {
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
            (Pending::Note { thread }, EffectResult::Cancelled) => {
                self.notes.remove(&thread);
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
                        let lost = meta.provider_thread_id.is_some() && !state.record.turns.is_empty() && meta.start.as_ref().and_then(|s| s.fork.as_ref()).is_none() && !info.resumed;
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
            (Pending::Send { thread, message }, EffectResult::Turn(result)) => match result {
                Ok(turn) => {
                    let now = self.now();
                    let Some(state) = self.threads.get_mut(&thread) else { return self.take() };
                    // turn/started (or even turn/completed) may already have arrived.
                    let finished = state.record.turns.iter().any(|t| t.id == turn && t.state != TurnState::Running);
                    if !finished {
                        state.record.meta.status = ThreadStatus::Running;
                    }
                    let mut entries = Vec::new();
                    if let Some(m) = state.record.messages.iter_mut().find(|m| m.id == message) {
                        Arc::make_mut(m).turn_id = Some(turn.clone());
                        entries.push(JournalEntry::Message { message: (**m).clone() });
                    }
                    if !state.record.turns.iter().any(|t| t.id == turn) {
                        let t = ChatTurn { id: turn.clone(), started_at: now, completed_at: None, state: TurnState::Running, error: None, kind: None, anchor: None };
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
                    if let Some(state) = self.threads.get_mut(&thread) {
                        state.record.meta.queued.insert(0, item);
                        self.meta_changed(&thread, true);
                        self.changed(ThreadChange::Queue(thread.clone()));
                        self.drain(&thread);
                    }
                }
            },
            (Pending::Rewind { thread, message }, EffectResult::Done(result)) => match result {
                Ok(()) => {
                    let found = self.threads.get(&thread).and_then(|t| t.record.messages.iter().find(|m| m.id == message).map(|m| (**m).clone()));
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
                if let Some(state) = self.threads.get_mut(&thread) {
                    state.compacting = false;
                }
                self.fail_thread(&thread, &error);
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
                state.record.meta.status = ThreadStatus::Running;
                state.record.meta.error = None;
                let mut entries = Vec::new();
                if !state.record.turns.iter().any(|t| t.id == turn) {
                    let t = ChatTurn { id: turn, started_at: now, completed_at: None, state: TurnState::Running, error: None, kind: compaction.then_some(TurnKind::Compaction), anchor: None };
                    state.record.turns.push(t.clone());
                    entries.push(JournalEntry::Turn { turn: t });
                }
                entries.push(self.touch(thread).unwrap());
                self.journal(thread, entries, false);
                self.changed(ThreadChange::Meta(thread.to_owned()));
                self.changed(ThreadChange::Timeline(thread.to_owned()));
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
            }
            RuntimeEvent::RequestResolved { request, .. } => {
                let state = self.threads.get_mut(thread).unwrap();
                state.approvals.retain(|a| a.request_id != request);
                state.version += 1;
                self.changed(ThreadChange::Requests(thread.to_owned()));
            }
            RuntimeEvent::TurnCompleted { turn, state: outcome, error, anchor } => self.turn_completed(thread, &turn, outcome, error, anchor),
            RuntimeEvent::Error { message, will_retry } => {
                if will_retry {
                    let last = self.threads[thread].record.turns.last().map(|t| t.id.clone()).unwrap_or_default();
                    self.upsert_activity(thread, format!("retry:{last}"), None, ActivityKind::Notice, ActivityStatus::Running, format!("Retrying: {message}"), |_| {});
                } else {
                    let id = self.unique("error");
                    self.upsert_activity(thread, id, None, ActivityKind::Error, ActivityStatus::Failed, message, |_| {});
                }
            }
            RuntimeEvent::Warning { message } => {
                let id = self.unique("notice");
                self.upsert_activity(thread, id, None, ActivityKind::Notice, ActivityStatus::Completed, message, |_| {});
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
                    self.upsert_activity(thread, done.id.clone(), done.turn_id.clone(), ActivityKind::Compaction, ActivityStatus::Completed, title, |a| a.tokens_after = Some(used));
                }
                let state = self.threads.get_mut(thread).unwrap();
                let max = max.or(state.record.meta.usage.as_ref().and_then(|u| u.max));
                state.record.meta.usage = Some(ContextUsage { used, max, total, at: now });
                self.meta_changed(thread, false);
            }
            RuntimeEvent::Exited { message } => {
                self.sessions.remove(thread);
                if self.threads[thread].record.meta.status.busy() {
                    self.fail_thread(thread, &message);
                }
            }
        }
    }

    fn upsert_activity(&mut self, thread: &str, id: String, turn: Option<String>, kind: ActivityKind, status: ActivityStatus, title: String, extra: impl FnOnce(&mut ChatActivity)) {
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
        let RuntimeItem { id, status, detail, output, exit_code, files, tokens_after, .. } = item;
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
        let others = state.record.turns.iter().any(|t| t.state == TurnState::Running && t.id != turn);
        state.record.meta.status = if others {
            ThreadStatus::Running
        } else if outcome == TurnState::Failed {
            ThreadStatus::Error
        } else {
            ThreadStatus::Idle
        };
        state.record.meta.error = (outcome == TurnState::Failed).then(|| error.clone().unwrap_or_else(|| format!("{agent} could not finish this reply.")));
        state.approvals.clear();
        // A reply in the new session means it saved its history.
        if outcome == TurnState::Completed {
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
            }
        }
        for m in &mut state.record.messages {
            if m.turn_id.as_deref() == Some(turn) && m.is_streaming() {
                Arc::make_mut(m).streaming = Some(false);
                entries.push(JournalEntry::Message { message: (**m).clone() });
            }
        }
        for a in &mut state.record.activities {
            if a.turn_id.as_deref() == Some(turn) && a.status == ActivityStatus::Running {
                Arc::make_mut(a).status = if outcome == TurnState::Completed { ActivityStatus::Completed } else { ActivityStatus::Failed };
                entries.push(JournalEntry::Activity { activity: (**a).clone() });
            }
        }
        // A stopped or failed reply hands the queue back to the composer.
        if outcome != TurnState::Completed && !state.record.meta.queued.is_empty() {
            state.held = true;
        }
        entries.push(self.touch(thread).unwrap());
        self.journal(thread, entries, true);
        self.changed(ThreadChange::Meta(thread.to_owned()));
        self.changed(ThreadChange::Timeline(thread.to_owned()));
        self.changed(ThreadChange::Requests(thread.to_owned()));
        self.changed(ThreadChange::Queue(thread.to_owned()));
        self.write_note(thread);
        // Queued follow-ups go out when the reply ends (T3 queued follow-up).
        self.drain(thread);
    }

    fn fail_thread(&mut self, thread: &str, message: &str) {
        let now = self.now();
        let error_id = self.unique("error");
        let Some(state) = self.threads.get_mut(thread) else { return };
        state.record.meta.status = ThreadStatus::Error;
        state.record.meta.error = Some(message.to_owned());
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

    /// Summaries of loaded chats, for merging into the stored list.
    pub fn summaries(&self) -> Vec<ThreadSummary> {
        self.threads.values().filter(|t| !t.record.messages.is_empty()).map(ThreadState::summary).collect()
    }
}

const COMPACTING: &str = "Wait for the context compaction to finish; your message will send after it.";

/// `turnsBefore`: the turns a rewind keeps, those before `turn` (all of them
/// for a message that never started one).
fn turns_before(turns: &[ChatTurn], turn: Option<&str>) -> Vec<ChatTurn> {
    match turn.and_then(|id| turns.iter().position(|t| t.id == id)) {
        Some(index) => turns[..index].to_vec(),
        None => turns.to_vec(),
    }
}

/// The model a turn asks for: Codex's own id; for Claude, with `[1m]` for
/// the 1M window (`turnModel`).
fn turn_model(settings: &ChatSettings) -> Option<String> {
    match settings.provider() {
        ProviderId::Codex => settings.model.clone(),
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
    let mut entries: Vec<JournalEntry> = record.turns.iter().filter(|t| turns.contains(&t.id)).map(|t| JournalEntry::Turn { turn: t.clone() }).collect();
    entries.extend(record.messages.iter().filter(|m| messages.contains(&m.id)).map(|m| JournalEntry::Message { message: (**m).clone() }));
    entries.extend(record.activities.iter().filter(|a| activities.contains(&a.id)).map(|a| JournalEntry::Activity { activity: (**a).clone() }));
    Some(entries)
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

#[cfg(test)]
mod tests;
