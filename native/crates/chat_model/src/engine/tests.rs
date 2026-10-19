//! Engine scenarios with a fake clock and recorded events (D12): each
//! Electron rule as a test, and the journal checked against the engine's own
//! state after every scenario.

use super::*;
use std::sync::atomic::{AtomicI64, Ordering};

struct FakeClock(Arc<AtomicI64>);

impl Clock for FakeClock {
    fn now(&self) -> Millis {
        self.0.fetch_add(1, Ordering::SeqCst)
    }
}

struct Harness {
    engine: ChatEngine,
    /// The stored record, rebuilt from the journal the engine emitted.
    stored: HashMap<ThreadId, ThreadRecord>,
    effects: Vec<Effect>,
    changes: Vec<ThreadChange>,
    error: Option<String>,
}

impl Harness {
    fn new() -> Self {
        let clock = Arc::new(AtomicI64::new(1_000_000));
        Harness { engine: ChatEngine::new(EngineConfig::new("/vault"), Box::new(FakeClock(clock))), stored: HashMap::new(), effects: Vec::new(), changes: Vec::new(), error: None }
    }

    fn take(&mut self, outcome: Outcome) {
        for effect in &outcome.effects {
            if let Effect::Journal { thread, entries, .. } = effect {
                let record = self.stored.entry(thread.clone()).or_insert_with(|| {
                    // The host writes a snapshot of the record as it was before this batch.
                    let mut base = self.engine.snapshot(thread).unwrap();
                    base.messages.clear();
                    base.activities.clear();
                    base.turns.clear();
                    base
                });
                for entry in crate::journal::coalesce(entries.clone()) {
                    crate::journal::apply(record, &entry);
                }
            }
        }
        self.effects.extend(outcome.effects);
        self.changes.extend(outcome.changes);
        self.error = outcome.error;
    }

    fn command(&mut self, command: Command) {
        let outcome = self.engine.command(command);
        self.take(outcome);
    }

    fn ingest(&mut self, thread: &str, events: Vec<RuntimeEvent>) {
        let generation = self.engine.session(thread).expect("a live session");
        let outcome = self.engine.ingest(thread, generation, events);
        self.take(outcome);
    }

    fn complete(&mut self, id: EffectId, result: EffectResult) {
        let outcome = self.engine.completed(id, result);
        self.take(outcome);
    }

    fn drain(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects).into_iter().filter(|e| !matches!(e, Effect::Journal { .. })).collect()
    }

    fn record(&self, thread: &str) -> &ThreadRecord {
        &self.engine.thread(thread).unwrap().record
    }

    /// The journal replays to the engine's record (bar `updatedAt` races, which the meta carries).
    fn check_journal(&self, thread: &str) {
        let stored = &self.stored[thread];
        let live = self.record(thread);
        assert_eq!(stored.messages, live.messages, "messages");
        assert_eq!(stored.activities, live.activities, "activities");
        assert_eq!(stored.turns, live.turns, "turns");
        assert_eq!(stored.meta, live.meta, "meta");
    }

    fn start(&mut self, id: &str) {
        self.command(Command::Create { id: id.into(), settings: SettingsPatch::default() });
    }

    /// Sends and starts the session; returns the turn effect's id.
    fn send(&mut self, thread: &str, client: &str, text: &str) -> EffectId {
        self.command(Command::Send { thread: thread.into(), client_id: client.into(), text: text.into(), context: Vec::new(), workspace: None });
        let mut turn = None;
        for effect in self.drain() {
            match effect {
                Effect::StartSession { id, .. } => self.complete(id, EffectResult::Started(Ok(SessionInfo { provider_thread_id: format!("pt-{thread}"), resumed: false, model: None }))),
                Effect::Provider { call: ProviderCall::SendTurn(_), id, .. } => turn = Some(id),
                _ => {}
            }
        }
        turn.expect("a turn was sent")
    }
}

fn assistant(id: &str, text: Option<&str>) -> RuntimeItem {
    let mut item = RuntimeItem::new(id, None, ActivityStatus::Completed, "Assistant message");
    item.text = text.map(str::to_owned);
    item
}

fn reply(h: &mut Harness, thread: &str, turn: &str, words: &[&str]) {
    h.ingest(thread, vec![RuntimeEvent::TurnStarted { turn: turn.into() }, RuntimeEvent::Item { phase: Phase::Started, turn: turn.into(), item: assistant("m1", Some("")) }]);
    for word in words {
        h.ingest(thread, vec![RuntimeEvent::Delta { turn: turn.into(), item: "m1".into(), stream: DeltaStream::AssistantText, text: (*word).into() }]);
    }
    let full: String = words.concat();
    h.ingest(thread, vec![
        RuntimeEvent::Item { phase: Phase::Completed, turn: turn.into(), item: assistant("m1", Some(&full)) },
        RuntimeEvent::TurnCompleted { turn: turn.into(), state: TurnState::Completed, error: None, anchor: None },
    ]);
}

#[test]
fn a_send_streams_a_reply_and_writes_the_note() {
    let mut h = Harness::new();
    h.start("t");
    // Nothing is stored before the first message.
    assert!(h.effects.is_empty());
    let turn = h.send("t", "u1", "Hello [Garden](brain-context://v1/note/note_a)");
    assert_eq!(h.record("t").meta.title, "Hello Garden");
    assert_eq!(h.record("t").meta.status, ThreadStatus::Starting);
    assert_eq!(h.record("t").meta.provider_thread_id.as_deref(), Some("pt-t"));
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    assert_eq!(h.record("t").meta.status, ThreadStatus::Running);
    assert_eq!(h.record("t").messages[0].turn_id.as_deref(), Some("turn-1"));
    reply(&mut h, "t", "turn-1", &["Hi ", "there", "."]);
    let record = h.record("t");
    assert_eq!(record.meta.status, ThreadStatus::Idle);
    assert_eq!(record.messages[1].text, "Hi there.");
    assert_eq!(record.messages[1].streaming, Some(false));
    assert_eq!(record.turns[0].state, TurnState::Completed);
    assert!(h.changes.iter().any(|c| matches!(c, ThreadChange::Delta { message, .. } if message == "assistant:m1")));
    let notes: Vec<_> = h.drain().into_iter().filter(|e| matches!(e, Effect::WriteNote { .. })).collect();
    assert_eq!(notes.len(), 1);
    h.check_journal("t");
}

#[test]
fn the_turn_text_carries_the_projection_and_the_reminder() {
    let mut h = Harness::new();
    h.start("t");
    let record: ContextRecord = serde_json::from_value(serde_json::json!({ "kind": "note", "id": "note_a", "path": "Ideas/Garden.md", "title": "Garden" })).unwrap();
    h.command(Command::Send { thread: "t".into(), client_id: "u1".into(), text: "See [Garden](brain-context://v1/note/note_a)".into(), context: vec![record], workspace: Some("open tabs: none".into()) });
    let text = h.effects.iter().find_map(|e| match e {
        Effect::Provider { call: ProviderCall::SendTurn(input), .. } => Some(input.text.clone()),
        _ => None,
    });
    let text = text.unwrap();
    assert!(text.starts_with("See [Note: Garden; ref=note_a]\n\n<vault_context version=\"1\">"), "{text}");
    assert!(text.ends_with(&format!("<workspace_state>\nopen tabs: none\n</workspace_state>\n\n{}", instructions::REPLY_FORMAT)));
}

#[test]
fn images_go_with_the_message_and_the_turn() {
    let mut h = Harness::new();
    h.start("t");
    let image = ChatImage { id: "i1".into(), name: "shot.png".into(), mime: "image/png".into(), size: 4, file: "i1.png".into() };
    h.command(Command::SendImages { thread: "t".into(), client_id: "u1".into(), text: "  ".into(), context: Vec::new(), workspace: None, images: vec![image.clone()] });
    let input = h.effects.iter().find_map(|e| match e {
        Effect::Provider { call: ProviderCall::SendTurn(input), .. } => Some(input.clone()),
        _ => None,
    });
    let input = input.unwrap();
    assert_eq!(input.images, ["i1.png"]);
    assert!(input.text.starts_with(instructions::IMAGES_ONLY_PROMPT), "{}", input.text);
    let record = h.engine.snapshot("t").unwrap();
    assert_eq!(record.messages[0].images.as_deref(), Some(&[image][..]));
    assert_eq!(record.meta.title, "Image");
}

#[test]
fn sending_twice_with_one_client_id_posts_once_and_a_busy_chat_refuses() {
    let mut h = Harness::new();
    h.start("t");
    h.send("t", "u1", "One");
    h.command(Command::Send { thread: "t".into(), client_id: "u1".into(), text: "One".into(), context: Vec::new(), workspace: None });
    assert!(h.drain().is_empty());
    assert!(h.error.is_none());
    h.command(Command::Send { thread: "t".into(), client_id: "u2".into(), text: "Two".into(), context: Vec::new(), workspace: None });
    assert_eq!(h.error.as_deref(), Some("Codex is still replying. Stop it or wait before sending another message."));
    assert_eq!(h.record("t").messages.len(), 1);
}

#[test]
fn approvals_wait_on_the_user_and_clear_with_the_turn() {
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "RUN COMMAND");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.command(Command::Organize { thread: "t".into(), action: OrganizeAction::Settle });
    let mut request = PendingRequest::new("r1", "turn-1", ApprovalKind::Command);
    request.command = Some("ls Ideas".into());
    h.ingest("t", vec![RuntimeEvent::TurnStarted { turn: "turn-1".into() }, RuntimeEvent::RequestOpened(request)]);
    let state = h.engine.thread("t").unwrap();
    assert_eq!(state.approvals.len(), 1);
    assert_eq!(state.approvals[0].offered(), [ApprovalDecision::Decline, ApprovalDecision::AcceptForSession, ApprovalDecision::Accept]);
    // A request waiting on you wakes a settled chat.
    assert_eq!(state.record.meta.lifecycle.settled, None);
    assert!(state.summary().waiting);
    h.drain();
    h.command(Command::Respond { thread: "t".into(), request: "r1".into(), decision: ApprovalDecision::Accept, answers: None });
    assert!(matches!(&h.drain()[..], [Effect::Provider { call: ProviderCall::Respond { decision: ApprovalDecision::Accept, .. }, .. }]));
    h.ingest("t", vec![RuntimeEvent::RequestResolved { request: "r1".into(), decision: ApprovalDecision::Accept }]);
    assert!(h.engine.thread("t").unwrap().approvals.is_empty());
    let mut again = PendingRequest::new("r2", "turn-1", ApprovalKind::FileChange);
    again.choices = Some(vec![ApprovalDecision::Decline, ApprovalDecision::Accept]);
    h.ingest("t", vec![RuntimeEvent::RequestOpened(again), RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Interrupted, error: None, anchor: None }]);
    assert!(h.engine.thread("t").unwrap().approvals.is_empty());
    h.check_journal("t");
}

#[test]
fn stop_interrupts_a_live_session_or_recovers_without_one() {
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "SLOW");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.command(Command::Interrupt { thread: "t".into() });
    assert!(matches!(&h.drain()[..], [Effect::Provider { call: ProviderCall::Interrupt, .. }]));
    // The session went away with the turn still running: Stop recovers the chat.
    h.ingest("t", vec![RuntimeEvent::TurnStarted { turn: "turn-1".into() }, RuntimeEvent::Delta { turn: "turn-1".into(), item: "m".into(), stream: DeltaStream::AssistantText, text: ". . ".into() }]);
    let generation = h.engine.session("t").unwrap();
    h.command(Command::Unload { thread: "t".into() });
    assert!(h.engine.thread("t").is_some(), "a running chat stays loaded");
    h.engine.sessions.remove("t");
    h.command(Command::Interrupt { thread: "t".into() });
    let record = h.record("t");
    assert_eq!(record.meta.status, ThreadStatus::Idle);
    assert_eq!(record.turns[0].state, TurnState::Interrupted);
    assert_eq!(record.messages[1].streaming, Some(false));
    // Late events from the old session are ignored.
    let outcome = h.engine.ingest("t", generation, vec![RuntimeEvent::TurnStarted { turn: "turn-9".into() }]);
    assert!(outcome.changes.is_empty());
    h.check_journal("t");
}

#[test]
fn a_lost_resume_is_noted_and_an_exit_fails_the_running_turn() {
    let mut h = Harness::new();
    let mut record = {
        h.start("seed");
        h.send("seed", "u0", "Hi");
        h.engine.snapshot("seed").unwrap()
    };
    record.meta.id = "old".into();
    record.meta.status = ThreadStatus::Running;
    record.turns.push(ChatTurn { id: "turn-0".into(), started_at: 1, completed_at: None, state: TurnState::Running, error: None, kind: None, anchor: None });
    record.meta.note = Some(ChatNote { path: "Conversations/x.md".into(), through: 0 });
    h.stored.insert("old".into(), record.clone());
    h.command(Command::Insert(Box::new(record)));
    // Restored from disk: a running turn is interrupted.
    assert_eq!(h.record("old").turns[0].state, TurnState::Interrupted);
    h.command(Command::Send { thread: "old".into(), client_id: "u1".into(), text: "Again".into(), context: Vec::new(), workspace: None });
    let effects = h.drain();
    let (start, spec) = effects.iter().find_map(|e| match e {
        Effect::StartSession { id, spec, .. } => Some((*id, spec.clone())),
        _ => None,
    }).unwrap();
    assert_eq!(spec.resume.as_deref(), Some("pt-seed"));
    h.complete(start, EffectResult::Started(Ok(SessionInfo { provider_thread_id: "pt-new".into(), resumed: false, model: None })));
    let notice = h.record("old").activities.iter().find(|a| a.kind == ActivityKind::Notice).unwrap();
    assert!(notice.title.starts_with("Codex could not restore this conversation’s history"));
    let turn = effects.iter().find_map(|e| match e {
        Effect::Provider { call: ProviderCall::SendTurn(_), id, .. } => Some(*id),
        _ => None,
    }).unwrap();
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest("old", vec![RuntimeEvent::Exited { message: "Codex exited (code 1)".into() }]);
    let record = h.record("old");
    assert_eq!(record.meta.status, ThreadStatus::Error);
    assert_eq!(record.turns.last().unwrap().state, TurnState::Failed);
    assert_eq!(record.activities.last().unwrap().title, "Codex exited (code 1)");
    assert!(h.engine.session("old").is_none());
    h.check_journal("old");
}

#[test]
fn idle_sessions_beyond_three_retire_least_recent_first() {
    let mut h = Harness::new();
    for (i, id) in ["a", "b", "c", "d"].iter().enumerate() {
        h.start(id);
        let turn = h.send(id, &format!("u{i}"), "Hi");
        h.complete(turn, EffectResult::Turn(Ok(format!("turn-{id}"))));
        if *id != "d" {
            h.ingest(id, vec![RuntimeEvent::TurnCompleted { turn: format!("turn-{id}"), state: TurnState::Completed, error: None, anchor: None }]);
        }
    }
    let live: Vec<bool> = ["a", "b", "c", "d"].iter().map(|id| h.engine.session(id).is_some()).collect();
    assert_eq!(live, [false, true, true, true]);
}

#[test]
fn a_failed_start_fails_the_chat_once() {
    let mut h = Harness::new();
    h.start("t");
    h.command(Command::Send { thread: "t".into(), client_id: "u1".into(), text: "Hi".into(), context: Vec::new(), workspace: None });
    let effects = h.drain();
    for effect in effects {
        match effect {
            Effect::StartSession { id, .. } => h.complete(id, EffectResult::Started(Err("Install the Codex CLI.".into()))),
            Effect::Provider { id, .. } => h.complete(id, EffectResult::Cancelled),
            _ => {}
        }
    }
    let record = h.record("t");
    assert_eq!(record.meta.status, ThreadStatus::Error);
    assert_eq!(record.activities.iter().filter(|a| a.kind == ActivityKind::Error).count(), 1);
    h.check_journal("t");
}

#[test]
fn compaction_runs_as_a_turn_and_learns_what_it_left() {
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "Hi");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    reply(&mut h, "t", "turn-1", &["Hello"]);
    h.ingest("t", vec![RuntimeEvent::Usage { used: 180_000, max: Some(200_000), total: None }]);
    h.command(Command::Compact { thread: "t".into() });
    assert!(h.drain().iter().any(|e| matches!(e, Effect::Provider { call: ProviderCall::Compact, .. })));
    let item = |status| RuntimeItem::new("c1", Some(ActivityKind::Compaction), status, "Context compacted");
    h.ingest("t", vec![
        RuntimeEvent::TurnStarted { turn: "turn-2".into() },
        RuntimeEvent::Item { phase: Phase::Started, turn: "turn-2".into(), item: item(ActivityStatus::Running) },
        RuntimeEvent::Item { phase: Phase::Completed, turn: "turn-2".into(), item: item(ActivityStatus::Completed) },
        RuntimeEvent::Usage { used: 42_000, max: None, total: None },
        RuntimeEvent::TurnCompleted { turn: "turn-2".into(), state: TurnState::Completed, error: None, anchor: None },
    ]);
    let record = h.record("t");
    assert_eq!(record.turns[1].kind, Some(TurnKind::Compaction));
    let compaction = record.activities.iter().find(|a| a.kind == ActivityKind::Compaction).unwrap();
    assert_eq!(compaction.title, "Context compacted 180k → 42k tokens");
    assert_eq!(record.meta.usage.as_ref().unwrap().max, Some(200_000));
    h.check_journal("t");
}

#[test]
fn notes_write_one_at_a_time_and_again_after() {
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "Hi");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    reply(&mut h, "t", "turn-1", &["One"]);
    let first = h.drain().into_iter().find_map(|e| match e {
        Effect::WriteNote { id, .. } => Some(id),
        _ => None,
    }).unwrap();
    // A second turn ends while the first write runs: it writes again after.
    h.engine.sessions.get_mut("t").unwrap();
    h.command(Command::Send { thread: "t".into(), client_id: "u2".into(), text: "More".into(), context: Vec::new(), workspace: None });
    let turn = h.drain().into_iter().find_map(|e| match e {
        Effect::Provider { call: ProviderCall::SendTurn(_), id, .. } => Some(id),
        _ => None,
    }).unwrap();
    h.complete(turn, EffectResult::Turn(Ok("turn-2".into())));
    h.ingest("t", vec![RuntimeEvent::TurnCompleted { turn: "turn-2".into(), state: TurnState::Completed, error: None, anchor: None }]);
    assert!(!h.drain().iter().any(|e| matches!(e, Effect::WriteNote { .. })));
    h.complete(first, EffectResult::Note(Ok(ChatNote { path: "Conversations/2026 Hi.md".into(), through: 5 })));
    assert_eq!(h.record("t").meta.note.as_ref().unwrap().path, "Conversations/2026 Hi.md");
    assert!(h.drain().iter().any(|e| matches!(e, Effect::WriteNote { .. })));
    h.check_journal("t");
}

#[test]
fn the_provider_is_fixed_after_the_first_message() {
    let mut h = Harness::new();
    h.start("t");
    h.command(Command::Configure { thread: "t".into(), patch: SettingsPatch { provider: Some(ProviderId::Claude), ..Default::default() } });
    assert!(h.error.is_none());
    h.command(Command::Configure { thread: "t".into(), patch: SettingsPatch { provider: Some(ProviderId::Codex), model: Some(Some("gpt".into())), ..Default::default() } });
    h.send("t", "u1", "Hi");
    h.command(Command::Configure { thread: "t".into(), patch: SettingsPatch { provider: Some(ProviderId::Claude), ..Default::default() } });
    assert_eq!(h.error.as_deref(), Some("This chat uses Codex. Start a new chat to use Claude."));
    h.command(Command::Configure { thread: "t".into(), patch: SettingsPatch { mode: Some(RuntimeMode::FullAccess), effort: Some(Some("high".into())), ..Default::default() } });
    let settings = &h.record("t").meta.settings;
    assert_eq!((settings.mode, settings.model.as_deref(), settings.effort.as_deref()), (RuntimeMode::FullAccess, Some("gpt"), Some("high")));
}

fn claude(h: &mut Harness, id: &str) {
    h.command(Command::Create { id: id.into(), settings: SettingsPatch { provider: Some(ProviderId::Claude), model: Some(Some("claude-opus-5-5".into())), ..Default::default() } });
}

fn starts(effects: &[Effect]) -> Vec<(EffectId, SessionSpec)> {
    effects.iter().filter_map(|e| match e {
        Effect::StartSession { id, spec, .. } => Some((*id, spec.clone())),
        _ => None,
    }).collect()
}

#[test]
fn a_claude_chat_prestarts_and_its_first_send_uses_that_session() {
    let mut h = Harness::new();
    claude(&mut h, "c");
    h.command(Command::Prestart { thread: "c".into() });
    let effects = h.drain();
    let started = starts(&effects);
    assert_eq!(started.len(), 1);
    assert_eq!((started[0].1.provider, started[0].1.resume.as_deref()), (ProviderId::Claude, None));
    h.complete(started[0].0, EffectResult::Started(Ok(SessionInfo { provider_thread_id: "s-1".into(), resumed: false, model: None })));
    // Focusing again changes nothing; nothing is stored before the first message.
    h.command(Command::Prestart { thread: "c".into() });
    assert!(starts(&h.drain()).is_empty());
    assert!(h.stored.is_empty());
    h.command(Command::Send { thread: "c".into(), client_id: "u1".into(), text: "Hi".into(), context: Vec::new(), workspace: None });
    let effects = h.drain();
    assert!(starts(&effects).is_empty(), "the prestarted session takes the turn");
    let input = effects.iter().find_map(|e| match e {
        Effect::Provider { call: ProviderCall::SendTurn(input), .. } => Some(input.clone()),
        _ => None,
    }).unwrap();
    assert_eq!(input.model.as_deref(), Some("claude-opus-5-5[1m]"));
    // Codex chats don't prestart.
    h.start("x");
    h.command(Command::Prestart { thread: "x".into() });
    assert!(starts(&h.drain()).is_empty());
}

#[test]
fn claude_switches_model_and_mode_live_and_restarts_for_launch_flags() {
    let mut h = Harness::new();
    claude(&mut h, "c");
    let turn = h.send("c", "u1", "Hi");
    h.complete(turn, EffectResult::Turn(Ok("t1".into())));
    h.ingest("c", vec![RuntimeEvent::TurnCompleted { turn: "t1".into(), state: TurnState::Completed, error: None, anchor: Some("e1".into()) }]);
    assert_eq!(h.record("c").turns[0].anchor.as_deref(), Some("e1"));
    let calls = |effects: Vec<Effect>| -> Vec<ProviderCall> { effects.into_iter().filter_map(|e| match e { Effect::Provider { call, .. } => Some(call), _ => None }).collect() };
    h.command(Command::Configure { thread: "c".into(), patch: SettingsPatch { model: Some(Some("claude-sonnet-5-5".into())), mode: Some(RuntimeMode::FullAccess), ..Default::default() } });
    assert_eq!(calls(h.drain()), [ProviderCall::SetMode(RuntimeMode::FullAccess), ProviderCall::SetModel(Some("claude-sonnet-5-5".into()))]);
    h.command(Command::Configure { thread: "c".into(), patch: SettingsPatch { context_window: Some(Some(ContextWindow::M1)), ..Default::default() } });
    assert_eq!(calls(h.drain()), [ProviderCall::SetModel(Some("claude-sonnet-5-5[1m]".into()))]);
    // Effort is a launch flag: the idle session restarts at once, resuming its history.
    let generation = h.engine.session("c").unwrap();
    h.command(Command::Configure { thread: "c".into(), patch: SettingsPatch { effort: Some(Some("high".into())), ..Default::default() } });
    let effects = h.drain();
    assert!(effects.iter().any(|e| matches!(e, Effect::RetireSession { generation: g, .. } if *g == generation)));
    let started = starts(&effects);
    assert_eq!(started.len(), 1);
    assert_eq!((started[0].1.resume.as_deref(), started[0].1.settings.effort.as_deref()), (Some("pt-c"), Some("high")));
    h.complete(started[0].0, EffectResult::Started(Ok(SessionInfo { provider_thread_id: "pt-c".into(), resumed: true, model: None })));
    assert!(!h.record("c").activities.iter().any(|a| a.kind == ActivityKind::Notice));
    // Switching the provider of an empty chat retires its prestarted session.
    claude(&mut h, "d");
    h.command(Command::Prestart { thread: "d".into() });
    h.drain();
    h.command(Command::Configure { thread: "d".into(), patch: SettingsPatch { provider: Some(ProviderId::Codex), ..Default::default() } });
    assert!(h.drain().iter().any(|e| matches!(e, Effect::RetireSession { .. })));
    assert!(h.engine.session("d").is_none());
}

#[test]
fn a_prestart_that_fails_or_restarts_never_claims_lost_history() {
    let mut h = Harness::new();
    claude(&mut h, "c");
    h.command(Command::Prestart { thread: "c".into() });
    let started = starts(&h.drain());
    h.complete(started[0].0, EffectResult::Started(Ok(SessionInfo { provider_thread_id: "s-1".into(), resumed: false, model: None })));
    // Retired before any message; the next start is fresh, without a notice.
    h.command(Command::Configure { thread: "c".into(), patch: SettingsPatch { fast: Some(Some(true)), ..Default::default() } });
    let started = starts(&h.drain());
    assert_eq!(started[0].1.resume, None);
    h.complete(started[0].0, EffectResult::Started(Ok(SessionInfo { provider_thread_id: "s-2".into(), resumed: false, model: None })));
    assert!(h.record("c").activities.is_empty());
    // A failed prestart shows its error but writes no note.
    claude(&mut h, "e");
    h.command(Command::Prestart { thread: "e".into() });
    let started = starts(&h.drain());
    h.complete(started[0].0, EffectResult::Started(Err("Claude Code isn’t installed.".into())));
    assert_eq!(h.record("e").meta.error.as_deref(), Some("Claude Code isn’t installed."));
    assert!(!h.drain().iter().any(|e| matches!(e, Effect::WriteNote { .. })));
    // A warning from the driver is a notice in the chat.
    h.send("c", "u1", "Hi");
    h.ingest("c", vec![RuntimeEvent::Warning { message: "Rewind needs a newer Claude Code.".into() }]);
    assert!(h.record("c").activities.iter().any(|a| a.kind == ActivityKind::Notice && a.title == "Rewind needs a newer Claude Code."));
}

fn queued(id: &str, text: &str) -> QueuedMessage {
    QueuedMessage { id: id.into(), text: text.into(), context: Vec::new(), workspace: None, images: Vec::new(), compact: false }
}

fn calls(effects: &[Effect]) -> Vec<ProviderCall> {
    effects.iter().filter_map(|e| match e {
        Effect::Provider { call, .. } => Some(call.clone()),
        _ => None,
    }).collect()
}

fn provider_id(effects: &[Effect], wanted: fn(&ProviderCall) -> bool) -> EffectId {
    effects.iter().find_map(|e| match e {
        Effect::Provider { call, id, .. } if wanted(call) => Some(*id),
        _ => None,
    }).expect("the call")
}

/// A sent turn that completes with an anchor.
fn turn(h: &mut Harness, thread: &str, client: &str, text: &str, turn: &str) {
    let id = h.send(thread, client, text);
    h.complete(id, EffectResult::Turn(Ok(turn.into())));
    let item = format!("m-{turn}");
    h.ingest(thread, vec![
        RuntimeEvent::TurnStarted { turn: turn.into() },
        RuntimeEvent::Item { phase: Phase::Completed, turn: turn.into(), item: assistant(&item, Some(&format!("Re: {text}"))) },
        RuntimeEvent::TurnCompleted { turn: turn.into(), state: TurnState::Completed, error: None, anchor: None },
    ]);
    let anchor = format!("anchor-{turn}");
    if let Some(t) = h.engine.threads.get_mut(thread).and_then(|s| s.record.turns.iter_mut().find(|t| t.id == turn)) {
        t.anchor = Some(anchor);
    }
}

#[test]
fn follow_ups_queue_behind_the_reply_and_go_back_to_the_composer_on_stop() {
    let mut h = Harness::new();
    h.start("t");
    let first = h.send("t", "u1", "One");
    h.complete(first, EffectResult::Turn(Ok("turn-1".into())));
    h.command(Command::Queue { thread: "t".into(), item: queued("q1", "Two") });
    h.command(Command::Queue { thread: "t".into(), item: queued("q2", "Three") });
    assert_eq!(h.record("t").meta.queued.len(), 2);
    assert!(calls(&h.drain()).iter().all(|c| !matches!(c, ProviderCall::SendTurn(_))), "nothing sends while the reply runs");
    // The reply ends: the first follow-up goes out.
    reply(&mut h, "t", "turn-1", &["Hi"]);
    let effects = h.drain();
    assert!(calls(&effects).iter().any(|c| matches!(c, ProviderCall::SendTurn(input) if input.text.starts_with("Two"))));
    assert_eq!(h.record("t").meta.queued.iter().map(|q| q.id.as_str()).collect::<Vec<_>>(), ["q2"]);
    assert!(h.record("t").messages.iter().any(|m| m.id == "q1"));
    // Stop: the rest is held for the composer, and taken back with Unqueue.
    h.command(Command::Interrupt { thread: "t".into() });
    assert!(h.engine.thread("t").unwrap().held);
    h.command(Command::Unqueue { thread: "t".into(), id: "q2".into() });
    assert!(!h.engine.thread("t").unwrap().held && h.record("t").meta.queued.is_empty());
    h.check_journal("t");
}

#[test]
fn a_saved_queue_comes_back_held_and_compaction_waits_for_the_reply() {
    let mut h = Harness::new();
    let mut record = {
        h.start("seed");
        h.send("seed", "u0", "Hi");
        h.engine.snapshot("seed").unwrap()
    };
    record.meta.id = "old".into();
    record.meta.provider_thread_id = Some("pt".into());
    record.meta.queued = vec![queued("q1", "Later")];
    h.command(Command::Insert(Box::new(record)));
    assert!(h.engine.thread("old").unwrap().held, "never sends by itself after a restart");
    // /compact while a reply runs is queued, then runs as a turn of its own.
    h.start("c");
    let id = h.send("c", "u1", "Hi");
    h.complete(id, EffectResult::Turn(Ok("turn-1".into())));
    h.command(Command::Compact { thread: "c".into() });
    assert!(h.record("c").meta.queued[0].compact);
    reply(&mut h, "c", "turn-1", &["Hi"]);
    assert!(calls(&h.drain()).contains(&ProviderCall::Compact));
    h.ingest("c", vec![RuntimeEvent::TurnStarted { turn: "turn-c".into() }]);
    // A steer into a compaction is refused.
    h.command(Command::Steer { thread: "c".into(), item: queued("s1", "Now") });
    assert_eq!(h.error.as_deref(), Some(COMPACTING));
}

#[test]
fn steering_joins_the_running_reply_or_queues_when_it_ended() {
    let mut h = Harness::new();
    h.start("t");
    let id = h.send("t", "u1", "SLOW");
    h.complete(id, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest("t", vec![RuntimeEvent::TurnStarted { turn: "turn-1".into() }]);
    h.command(Command::Queue { thread: "t".into(), item: queued("s1", "Shorter please") });
    h.command(Command::SteerQueued { thread: "t".into(), id: "s1".into() });
    let effects = h.drain();
    let steer = provider_id(&effects, |c| matches!(c, ProviderCall::Steer(input) if input.text.starts_with("Shorter please")));
    assert!(h.record("t").meta.queued.is_empty());
    h.complete(steer, EffectResult::Steered(Ok(true)));
    let steered = h.record("t").messages.iter().find(|m| m.id == "s1").unwrap().clone();
    assert_eq!((steered.steer, steered.turn_id.as_deref()), (Some(true), Some("turn-1")));
    // A steer the reply finished before taking goes out as the next message.
    h.command(Command::Steer { thread: "t".into(), item: queued("s2", "And more") });
    let steer = provider_id(&h.drain(), |c| matches!(c, ProviderCall::Steer(_)));
    reply(&mut h, "t", "turn-1", &["Done"]);
    h.drain();
    h.complete(steer, EffectResult::Steered(Ok(false)));
    assert!(calls(&h.drain()).iter().any(|c| matches!(c, ProviderCall::SendTurn(input) if input.text.starts_with("And more"))));
    h.check_journal("t");
}

#[test]
fn rewinding_cuts_the_chat_and_its_note_for_both_providers() {
    // Codex: the thread forgets the turns first, then the record is cut.
    let mut h = Harness::new();
    h.start("x");
    turn(&mut h, "x", "u1", "One", "turn-1");
    turn(&mut h, "x", "u2", "Two", "turn-2");
    h.engine.threads.get_mut("x").unwrap().record.meta.note = Some(ChatNote { path: "Conversations/x.md".into(), through: i64::MAX });
    h.command(Command::Rewind { thread: "x".into(), message: "u2".into() });
    let effects = h.drain();
    let revert = provider_id(&effects, |c| matches!(c, ProviderCall::Revert { before_turn } if before_turn == "turn-2"));
    assert_eq!(h.record("x").messages.len(), 4, "nothing is cut until Codex has");
    h.complete(revert, EffectResult::Done(Ok(())));
    let r = h.record("x");
    assert_eq!((r.messages.len(), r.turns.len(), r.meta.provider_thread_id.as_deref()), (2, 1, Some("pt-x")));
    assert!(h.drain().iter().any(|e| matches!(e, Effect::CutNote { keep: 1, .. })));
    h.check_journal("x");

    // Claude: restarts at the anchor of the turn before.
    claude(&mut h, "c");
    turn(&mut h, "c", "v1", "One", "t1");
    turn(&mut h, "c", "v2", "Two", "t2");
    h.command(Command::Rewind { thread: "c".into(), message: "v2".into() });
    assert!(h.error.is_none(), "{:?}", h.error);
    assert!(h.drain().iter().any(|e| matches!(e, Effect::RetireSession { .. })));
    assert_eq!(h.record("c").meta.start.as_ref().and_then(|s| s.resume_at.as_deref()), Some("anchor-t1"));
    h.send("c", "v3", "Again");
    // (the harness started the session; its spec resumes at the anchor)
    // Rewinding to the first message starts Claude afresh.
    claude(&mut h, "d");
    turn(&mut h, "d", "w1", "One", "d1");
    h.command(Command::Rewind { thread: "d".into(), message: "w1".into() });
    let r = h.record("d");
    assert!(r.messages.is_empty() && r.meta.provider_thread_id.is_none() && r.meta.start.is_none());
    // A Claude chat whose turns have no anchors can't rewind: it says so.
    claude(&mut h, "e");
    turn(&mut h, "e", "z1", "One", "e1");
    turn(&mut h, "e", "z2", "Two", "e2");
    h.engine.threads.get_mut("e").unwrap().record.turns[0].anchor = None;
    h.command(Command::Rewind { thread: "e".into(), message: "z2".into() });
    assert!(h.error.as_deref().is_some_and(|e| e.contains("before rewinding was possible")));
}

#[test]
fn forking_copies_the_conversation_through_a_turn() {
    let mut h = Harness::new();
    claude(&mut h, "c");
    turn(&mut h, "c", "u1", "One", "t1");
    turn(&mut h, "c", "u2", "Two", "t2");
    h.command(Command::Fork { thread: "c".into(), message: "u1".into(), id: "f".into() });
    let fork = h.record("f").clone();
    assert_eq!(fork.meta.title, "One (fork)");
    assert_eq!((fork.messages.len(), fork.turns.len()), (2, 1));
    assert_eq!(fork.meta.forked_from.as_ref().map(|f| f.id.as_str()), Some("c"));
    let start = fork.meta.start.as_ref().and_then(|s| s.fork.clone()).unwrap();
    assert_eq!((start.provider_thread_id.as_str(), start.turn_id.as_str(), start.anchor.as_deref()), ("pt-c", "t1", Some("anchor-t1")));
    assert!(h.drain().iter().any(|e| matches!(e, Effect::WriteNote { thread, .. } if thread == "f")));
    // Its first session forks the source's history.
    h.command(Command::Send { thread: "f".into(), client_id: "u3".into(), text: "Three".into(), context: Vec::new(), workspace: None });
    let spec = starts(&h.drain()).remove(0).1;
    assert_eq!((spec.resume, spec.fork.map(|f| f.turn_id)), (None, Some("t1".into())));
    // A reply without an anchor can't be forked on Claude.
    h.engine.threads.get_mut("c").unwrap().record.turns[1].anchor = None;
    h.command(Command::Fork { thread: "c".into(), message: "u2".into(), id: "g".into() });
    assert!(h.error.as_deref().is_some_and(|e| e.contains("before forking was possible")));
}
