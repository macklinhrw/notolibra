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
        Harness {
            engine: ChatEngine::new(EngineConfig::new("/vault"), Box::new(FakeClock(clock))),
            stored: HashMap::new(),
            effects: Vec::new(),
            changes: Vec::new(),
            error: None,
        }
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
        self.command(Command::Send {
            thread: thread.into(),
            client_id: client.into(),
            text: text.into(),
            context: Vec::new(),
            workspace: None,
        });
        let mut turn = None;
        for effect in self.drain() {
            match effect {
                Effect::StartSession { id, .. } => self.complete(
                    id,
                    EffectResult::Started(Ok(SessionInfo { provider_thread_id: format!("pt-{thread}"), resumed: false, model: None })),
                ),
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
    h.ingest(
        thread,
        vec![
            RuntimeEvent::TurnStarted { turn: turn.into() },
            RuntimeEvent::Item { phase: Phase::Started, turn: turn.into(), item: assistant("m1", Some("")) },
        ],
    );
    for word in words {
        h.ingest(
            thread,
            vec![RuntimeEvent::Delta { turn: turn.into(), item: "m1".into(), stream: DeltaStream::AssistantText, text: (*word).into() }],
        );
    }
    let full: String = words.concat();
    h.ingest(
        thread,
        vec![
            RuntimeEvent::Item { phase: Phase::Completed, turn: turn.into(), item: assistant("m1", Some(&full)) },
            RuntimeEvent::TurnCompleted { turn: turn.into(), state: TurnState::Completed, error: None, anchor: None },
        ],
    );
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
    let record: ContextRecord =
        serde_json::from_value(serde_json::json!({ "kind": "note", "id": "note_a", "path": "Ideas/Garden.md", "title": "Garden" }))
            .unwrap();
    h.command(Command::Send {
        thread: "t".into(),
        client_id: "u1".into(),
        text: "See [Garden](brain-context://v1/note/note_a)".into(),
        context: vec![record],
        workspace: Some("open tabs: none".into()),
    });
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
    h.command(Command::SendImages {
        thread: "t".into(),
        client_id: "u1".into(),
        text: "  ".into(),
        context: Vec::new(),
        workspace: None,
        images: vec![image.clone()],
    });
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
fn approvals_wait_on_the_user_until_the_driver_settles_them() {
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
    h.ingest(
        "t",
        vec![
            RuntimeEvent::RequestOpened(again),
            RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Interrupted, error: None, anchor: None },
        ],
    );
    // The turn's end doesn't clear cards: the driver settles its own requests (T3 b7e802bde).
    assert_eq!(h.engine.thread("t").unwrap().approvals.len(), 1);
    h.ingest("t", vec![RuntimeEvent::RequestResolved { request: "r2".into(), decision: ApprovalDecision::Cancel }]);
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
    // The interrupt, and Stop's deadline.
    assert!(matches!(
        &h.drain()[..],
        [Effect::Provider { call: ProviderCall::Interrupt, .. }, Effect::Timer { after_ms: STOP_DEADLINE_MS, .. }]
    ));
    // The session went away with the turn still running: Stop recovers the chat.
    h.ingest(
        "t",
        vec![
            RuntimeEvent::TurnStarted { turn: "turn-1".into() },
            RuntimeEvent::Delta { turn: "turn-1".into(), item: "m".into(), stream: DeltaStream::AssistantText, text: ". . ".into() },
        ],
    );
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
    record.turns.push(ChatTurn {
        id: "turn-0".into(),
        started_at: 1,
        completed_at: None,
        state: TurnState::Running,
        error: None,
        kind: None,
        anchor: None,
    });
    record.meta.note = Some(ChatNote { path: "Conversations/x.md".into(), through: 0 });
    h.stored.insert("old".into(), record.clone());
    h.command(Command::Insert(Box::new(record)));
    // Restored from disk: a running turn is interrupted, marked cut off by the app closing
    // until something runs again.
    assert_eq!(h.record("old").turns[0].state, TurnState::Interrupted);
    assert!(h.record("old").closed_mid_reply());
    h.command(Command::Send { thread: "old".into(), client_id: "u1".into(), text: "Again".into(), context: Vec::new(), workspace: None });
    let effects = h.drain();
    let (start, spec) = effects
        .iter()
        .find_map(|e| match e {
            Effect::StartSession { id, spec, .. } => Some((*id, spec.clone())),
            _ => None,
        })
        .unwrap();
    assert_eq!(spec.resume.as_deref(), Some("pt-seed"));
    assert!(!h.record("old").closed_mid_reply(), "sending picks it up");
    h.complete(start, EffectResult::Started(Ok(SessionInfo { provider_thread_id: "pt-new".into(), resumed: false, model: None })));
    let notice = h.record("old").activities.iter().find(|a| a.kind == ActivityKind::Notice).unwrap();
    assert!(notice.title.starts_with("Codex could not restore this conversation’s history"));
    let turn = effects
        .iter()
        .find_map(|e| match e {
            Effect::Provider { call: ProviderCall::SendTurn(_), id, .. } => Some(*id),
            _ => None,
        })
        .unwrap();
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
            h.ingest(
                id,
                vec![RuntimeEvent::TurnCompleted { turn: format!("turn-{id}"), state: TurnState::Completed, error: None, anchor: None }],
            );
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
    h.ingest(
        "t",
        vec![
            RuntimeEvent::TurnStarted { turn: "turn-2".into() },
            RuntimeEvent::Item { phase: Phase::Started, turn: "turn-2".into(), item: item(ActivityStatus::Running) },
            RuntimeEvent::Item { phase: Phase::Completed, turn: "turn-2".into(), item: item(ActivityStatus::Completed) },
            RuntimeEvent::Usage { used: 42_000, max: None, total: None },
            RuntimeEvent::TurnCompleted { turn: "turn-2".into(), state: TurnState::Completed, error: None, anchor: None },
        ],
    );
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
    let first = h
        .drain()
        .into_iter()
        .find_map(|e| match e {
            Effect::WriteNote { id, .. } => Some(id),
            _ => None,
        })
        .unwrap();
    // A second turn ends while the first write runs: it writes again after.
    h.engine.sessions.get_mut("t").unwrap();
    h.command(Command::Send { thread: "t".into(), client_id: "u2".into(), text: "More".into(), context: Vec::new(), workspace: None });
    let turn = h
        .drain()
        .into_iter()
        .find_map(|e| match e {
            Effect::Provider { call: ProviderCall::SendTurn(_), id, .. } => Some(id),
            _ => None,
        })
        .unwrap();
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
    h.command(Command::Configure {
        thread: "t".into(),
        patch: SettingsPatch { provider: Some(ProviderId::Codex), model: Some(Some("gpt".into())), ..Default::default() },
    });
    h.send("t", "u1", "Hi");
    h.command(Command::Configure { thread: "t".into(), patch: SettingsPatch { provider: Some(ProviderId::Claude), ..Default::default() } });
    assert_eq!(h.error.as_deref(), Some("This chat uses Codex. Start a new chat to use Claude."));
    h.command(Command::Configure {
        thread: "t".into(),
        patch: SettingsPatch { mode: Some(RuntimeMode::FullAccess), effort: Some(Some("high".into())), ..Default::default() },
    });
    let settings = &h.record("t").meta.settings;
    assert_eq!(
        (settings.mode, settings.model.as_deref(), settings.effort.as_deref()),
        (RuntimeMode::FullAccess, Some("gpt"), Some("high"))
    );
}

fn claude(h: &mut Harness, id: &str) {
    h.command(Command::Create {
        id: id.into(),
        settings: SettingsPatch { provider: Some(ProviderId::Claude), model: Some(Some("claude-opus-5-5".into())), ..Default::default() },
    });
}

fn starts(effects: &[Effect]) -> Vec<(EffectId, SessionSpec)> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::StartSession { id, spec, .. } => Some((*id, spec.clone())),
            _ => None,
        })
        .collect()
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
    let input = effects
        .iter()
        .find_map(|e| match e {
            Effect::Provider { call: ProviderCall::SendTurn(input), .. } => Some(input.clone()),
            _ => None,
        })
        .unwrap();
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
    h.ingest(
        "c",
        vec![RuntimeEvent::TurnCompleted { turn: "t1".into(), state: TurnState::Completed, error: None, anchor: Some("e1".into()) }],
    );
    assert_eq!(h.record("c").turns[0].anchor.as_deref(), Some("e1"));
    let calls = |effects: Vec<Effect>| -> Vec<ProviderCall> {
        effects
            .into_iter()
            .filter_map(|e| match e {
                Effect::Provider { call, .. } => Some(call),
                _ => None,
            })
            .collect()
    };
    h.command(Command::Configure {
        thread: "c".into(),
        patch: SettingsPatch { model: Some(Some("claude-sonnet-5-5".into())), mode: Some(RuntimeMode::FullAccess), ..Default::default() },
    });
    assert_eq!(
        calls(h.drain()),
        [ProviderCall::SetMode(RuntimeMode::FullAccess), ProviderCall::SetModel(Some("claude-sonnet-5-5".into()))]
    );
    h.command(Command::Configure {
        thread: "c".into(),
        patch: SettingsPatch { context_window: Some(Some(ContextWindow::M1)), ..Default::default() },
    });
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
    // No notice but the changes' divider (`switches`).
    assert!(!h.record("c").activities.iter().any(|a| a.kind == ActivityKind::Notice && !a.id.starts_with(SWITCH_PREFIX)));
    assert_eq!(h.record("c").activities.iter().filter_map(|a| Switch::of(a)).count(), 1);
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
    QueuedMessage {
        id: id.into(),
        text: text.into(),
        context: Vec::new(),
        workspace: None,
        images: Vec::new(),
        files: Vec::new(),
        compact: false,
    }
}

fn calls(effects: &[Effect]) -> Vec<ProviderCall> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Provider { call, .. } => Some(call.clone()),
            _ => None,
        })
        .collect()
}

fn provider_id(effects: &[Effect], wanted: fn(&ProviderCall) -> bool) -> EffectId {
    effects
        .iter()
        .find_map(|e| match e {
            Effect::Provider { call, id, .. } if wanted(call) => Some(*id),
            _ => None,
        })
        .expect("the call")
}

/// A sent turn that completes with an anchor.
fn turn(h: &mut Harness, thread: &str, client: &str, text: &str, turn: &str) {
    let id = h.send(thread, client, text);
    h.complete(id, EffectResult::Turn(Ok(turn.into())));
    let item = format!("m-{turn}");
    h.ingest(
        thread,
        vec![
            RuntimeEvent::TurnStarted { turn: turn.into() },
            RuntimeEvent::Item { phase: Phase::Completed, turn: turn.into(), item: assistant(&item, Some(&format!("Re: {text}"))) },
            RuntimeEvent::TurnCompleted { turn: turn.into(), state: TurnState::Completed, error: None, anchor: None },
        ],
    );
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
fn queued_follow_ups_reorder_and_the_new_order_sends() {
    let mut h = Harness::new();
    h.start("t");
    let first = h.send("t", "u1", "One");
    h.complete(first, EffectResult::Turn(Ok("turn-1".into())));
    for (id, text) in [("q1", "Two"), ("q2", "Three"), ("q3", "Four")] {
        h.command(Command::Queue { thread: "t".into(), item: queued(id, text) });
    }
    let order = |h: &Harness| h.record("t").meta.queued.iter().map(|q| q.id.clone()).collect::<Vec<_>>();
    h.command(Command::Requeue { thread: "t".into(), id: "q3".into(), before: Some("q1".into()) });
    assert_eq!(order(&h), ["q3", "q1", "q2"]);
    h.command(Command::Requeue { thread: "t".into(), id: "q3".into(), before: None });
    assert_eq!(order(&h), ["q1", "q2", "q3"]);
    // Onto itself, or an unknown message: nothing moves.
    h.command(Command::Requeue { thread: "t".into(), id: "q2".into(), before: Some("q2".into()) });
    h.command(Command::Requeue { thread: "t".into(), id: "nope".into(), before: None });
    assert_eq!(order(&h), ["q1", "q2", "q3"]);
    h.command(Command::Requeue { thread: "t".into(), id: "q2".into(), before: Some("q1".into()) });
    reply(&mut h, "t", "turn-1", &["Hi"]);
    let effects = h.drain();
    assert!(
        calls(&effects).iter().any(|c| matches!(c, ProviderCall::SendTurn(input) if input.text.starts_with("Three"))),
        "the first in the new order goes out"
    );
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
    // A steer into a compaction stops it and goes next (T3 ad068d7c9).
    h.drain();
    h.command(Command::Steer { thread: "c".into(), item: queued("s1", "Now") });
    assert_eq!(h.error, None);
    assert!(calls(&h.drain()).contains(&ProviderCall::Interrupt));
    assert_eq!(h.record("c").meta.queued[0].id, "s1");
    h.ingest("c", vec![RuntimeEvent::TurnCompleted { turn: "turn-c".into(), state: TurnState::Interrupted, error: None, anchor: None }]);
    assert!(!h.engine.thread("c").unwrap().held, "the queue goes on");
    assert!(calls(&h.drain()).iter().any(|c| matches!(c, ProviderCall::SendTurn(input) if input.text.starts_with("Now"))));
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
fn antigravity_rewinds_and_forks_by_telling_a_fresh_session_the_conversation() {
    // ACP can't cut a session: a rewind retires it, and the next one starts
    // afresh with the turns kept as its history.
    let mut h = Harness::new();
    h.command(Command::Create {
        id: "a".into(),
        settings: SettingsPatch { provider: Some(ProviderId::Antigravity), model: Some(Some("gemini-4-neon".into())), ..Default::default() },
    });
    turn(&mut h, "a", "u1", "One", "a1");
    turn(&mut h, "a", "u2", "Two", "a2");
    h.command(Command::Rewind { thread: "a".into(), message: "u2".into() });
    assert!(h.error.is_none(), "{:?}", h.error);
    assert!(h.drain().iter().any(|e| matches!(e, Effect::RetireSession { .. })));
    let r = h.record("a");
    assert_eq!((r.messages.len(), r.turns.len(), r.meta.provider_thread_id.as_deref()), (2, 1, None));
    h.check_journal("a");
    h.command(Command::Send { thread: "a".into(), client_id: "u3".into(), text: "Three".into(), context: Vec::new(), workspace: None });
    let spec = starts(&h.drain()).remove(0).1;
    assert_eq!(spec.resume, None);
    let history = spec.history.expect("the kept conversation");
    assert!(history.contains("User:\nOne") && history.contains("Assistant:\nRe: One") && !history.contains("Two"), "{history}");
    // A fork starts afresh too, told the conversation through its turn.
    let mut h = Harness::new();
    h.command(Command::Create { id: "b".into(), settings: SettingsPatch { provider: Some(ProviderId::Antigravity), ..Default::default() } });
    turn(&mut h, "b", "v1", "One", "b1");
    turn(&mut h, "b", "v2", "Two", "b2");
    h.command(Command::Fork { thread: "b".into(), message: "v1".into(), id: "f".into() });
    h.command(Command::Send { thread: "f".into(), client_id: "v3".into(), text: "Three".into(), context: Vec::new(), workspace: None });
    let spec = starts(&h.drain()).remove(0).1;
    assert!(spec.history.as_deref().is_some_and(|h| h.contains("Re: One") && !h.contains("Re: Two")));
    // Other providers are never told one.
    let mut h = Harness::new();
    claude(&mut h, "c");
    turn(&mut h, "c", "w1", "One", "c1");
    assert!(restarted(&mut h, "c").history.is_none());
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

/// A Claude chat rewound to before `v2`, with the next message sent: the
/// new session resumes at `anchor-t1`, and `t3` is its running turn.
fn rewound_and_resent(h: &mut Harness) {
    claude(h, "c");
    turn(h, "c", "v1", "One", "t1");
    turn(h, "c", "v2", "Two", "t2");
    h.command(Command::Rewind { thread: "c".into(), message: "v2".into() });
    let turn = h.send("c", "v3", "The secret word is apricot. Then run sleep 60.");
    h.complete(turn, EffectResult::Turn(Ok("t3".into())));
    h.ingest("c", vec![RuntimeEvent::TurnStarted { turn: "t3".into() }]);
    h.drain();
}

/// The next session's spec, after an effort change restarts the idle chat.
fn restarted(h: &mut Harness, thread: &str) -> SessionSpec {
    h.command(Command::Configure {
        thread: thread.into(),
        patch: SettingsPatch { effort: Some(Some("high".into())), ..Default::default() },
    });
    starts(&h.drain()).pop().expect("a restart").1
}

#[test]
fn a_stopped_reply_after_a_rewind_that_reached_claude_resumes_after_it() {
    // T3 bc8d02ffd: the interrupted turn wrote to Claude's session, so the
    // next session must not branch from the pre-rewind anchor again.
    let mut h = Harness::new();
    rewound_and_resent(&mut h);
    assert_eq!(h.record("c").meta.start.as_ref().and_then(|s| s.resume_at.as_deref()), Some("anchor-t1"));
    h.ingest(
        "c",
        vec![
            RuntimeEvent::Item {
                phase: Phase::Completed,
                turn: "t3".into(),
                item: assistant("m-t3", Some("Noted apricot. Running sleep.")),
            },
            RuntimeEvent::TurnCompleted { turn: "t3".into(), state: TurnState::Interrupted, error: None, anchor: Some("e3".into()) },
        ],
    );
    assert_eq!(h.record("c").meta.start, None);
    let spec = restarted(&mut h, "c");
    assert_eq!((spec.resume.as_deref(), spec.resume_at.as_deref()), (Some("pt-c"), None));
    h.check_journal("c");

    // A failed one too.
    let mut h = Harness::new();
    rewound_and_resent(&mut h);
    h.ingest(
        "c",
        vec![RuntimeEvent::TurnCompleted {
            turn: "t3".into(),
            state: TurnState::Failed,
            error: Some("Overloaded".into()),
            anchor: Some("e3".into()),
        }],
    );
    assert_eq!(restarted(&mut h, "c").resume_at, None);
}

#[test]
fn a_reply_that_reached_claude_before_a_crash_or_quit_resumes_after_it() {
    // Claude exits mid-reply after saving an entry: no TurnCompleted, but the
    // anchor came as it was saved.
    let mut h = Harness::new();
    rewound_and_resent(&mut h);
    h.ingest(
        "c",
        vec![
            RuntimeEvent::Anchor { turn: "t3".into(), anchor: "e3".into() },
            RuntimeEvent::Exited { message: "Claude exited (code 1)".into() },
        ],
    );
    assert_eq!(h.record("c").turns.last().map(|t| (t.state, t.anchor.as_deref())), Some((TurnState::Failed, Some("e3"))));
    h.check_journal("c");
    h.command(Command::Send {
        thread: "c".into(),
        client_id: "v4".into(),
        text: "What is the secret word?".into(),
        context: Vec::new(),
        workspace: None,
    });
    let spec = starts(&h.drain()).pop().expect("a new session").1;
    assert_eq!((spec.resume.as_deref(), spec.resume_at.as_deref()), (Some("pt-c"), None));

    // The app quits mid-reply: the stored chat comes back resuming after it.
    let mut h = Harness::new();
    rewound_and_resent(&mut h);
    h.ingest("c", vec![RuntimeEvent::Anchor { turn: "t3".into(), anchor: "e3".into() }]);
    let stored = h.stored["c"].clone();
    assert_eq!((stored.meta.start.as_ref(), stored.turns.last().and_then(|t| t.anchor.as_deref())), (None, Some("e3")));
    let mut h = Harness::new();
    h.command(Command::Insert(Box::new(stored)));
    assert_eq!(h.record("c").turns.last().map(|t| t.state), Some(TurnState::Interrupted));
    h.command(Command::Send {
        thread: "c".into(),
        client_id: "v4".into(),
        text: "What is the secret word?".into(),
        context: Vec::new(),
        workspace: None,
    });
    let spec = starts(&h.drain()).pop().expect("a new session").1;
    assert_eq!((spec.resume.as_deref(), spec.resume_at.as_deref()), (Some("pt-c"), None));
}

#[test]
fn a_stopped_reply_after_a_rewind_that_saved_nothing_keeps_the_anchor() {
    let mut h = Harness::new();
    rewound_and_resent(&mut h);
    h.ingest("c", vec![RuntimeEvent::TurnCompleted { turn: "t3".into(), state: TurnState::Interrupted, error: None, anchor: None }]);
    assert_eq!(h.record("c").meta.start.as_ref().and_then(|s| s.resume_at.as_deref()), Some("anchor-t1"));
    let spec = restarted(&mut h, "c");
    assert_eq!((spec.resume.as_deref(), spec.resume_at.as_deref()), (Some("pt-c"), Some("anchor-t1")));
}

#[test]
fn a_fork_whose_first_reply_stopped_after_saving_resumes_its_own_session() {
    let mut h = Harness::new();
    claude(&mut h, "c");
    turn(&mut h, "c", "u1", "One", "t1");
    h.command(Command::Fork { thread: "c".into(), message: "u1".into(), id: "f".into() });
    let turn = h.send("f", "u2", "Two");
    h.complete(turn, EffectResult::Turn(Ok("f1".into())));
    h.ingest(
        "f",
        vec![
            RuntimeEvent::TurnStarted { turn: "f1".into() },
            RuntimeEvent::TurnCompleted { turn: "f1".into(), state: TurnState::Interrupted, error: None, anchor: Some("ef1".into()) },
        ],
    );
    // Forking again would lose f1; the forked session (`pt-f`) has it.
    let spec = restarted(&mut h, "f");
    assert_eq!((spec.fork, spec.resume.as_deref(), spec.resume_at), (None, Some("pt-f"), None));
    // Stopped before saving anything, a fork still forks from the source next time.
    h.command(Command::Fork { thread: "c".into(), message: "u1".into(), id: "g".into() });
    let turn = h.send("g", "u3", "Three");
    h.complete(turn, EffectResult::Turn(Ok("g1".into())));
    h.ingest("g", vec![RuntimeEvent::TurnCompleted { turn: "g1".into(), state: TurnState::Interrupted, error: None, anchor: None }]);
    let spec = restarted(&mut h, "g");
    assert_eq!((spec.resume, spec.fork.map(|f| f.provider_thread_id)), (None, Some("pt-c".into())));
}

#[test]
fn a_subagent_gets_its_own_chat_and_background_work_keeps_the_chat_waiting() {
    let mut h = Harness::new();
    h.start("t");
    let first = h.send("t", "u1", "Research the garden");
    h.complete(first, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest(
        "t",
        vec![
            RuntimeEvent::TurnStarted { turn: "turn-1".into() },
            RuntimeEvent::Task(TaskEvent::Started {
                task: "task-a".into(),
                tool_use: Some("toolu_1".into()),
                kind: TaskKind::Agent,
                title: "Find sources".into(),
                agent_type: Some("general-purpose".into()),
                prompt: Some("Find three sources".into()),
                model: None,
                background: false,
                depth: Some(1),
            }),
            // A background command doesn't make a chat.
            RuntimeEvent::Task(TaskEvent::Started {
                task: "task-b".into(),
                tool_use: None,
                kind: TaskKind::Command,
                title: "npm test".into(),
                agent_type: None,
                prompt: None,
                model: None,
                background: true,
                depth: None,
            }),
        ],
    );
    let agent = h.record("t").meta.subagents[0].clone();
    assert_eq!(h.record("t").meta.subagents.len(), 1);
    assert_eq!((agent.status, agent.title.as_str()), (SubagentStatus::Running, "Find sources"));
    let child = agent.child.clone().expect("a chat for the agent");
    assert_eq!(h.record(&child).meta.subagent_of, Some(SubagentOf { thread: "t".into(), task: "task-a".into() }));
    assert_eq!(h.record(&child).messages[0].text, "Find three sources");
    assert_eq!(h.engine.thread(&child).unwrap().summary().parent.as_deref(), Some("t"));
    // Its conversation goes to its chat, keyed by the call that launched it.
    h.ingest(
        "t",
        vec![
            RuntimeEvent::Child {
                task: "toolu_1".into(),
                event: Box::new(RuntimeEvent::Item {
                    phase: Phase::Completed,
                    turn: String::new(),
                    item: assistant("c1", Some("Looking at the library.")),
                }),
            },
            RuntimeEvent::Task(TaskEvent::Progress {
                task: "task-a".into(),
                summary: Some("Reading Garden.md".into()),
                last_tool: Some("Read".into()),
                tool_uses: Some(2),
                tokens: None,
            }),
            RuntimeEvent::Background(vec![BackgroundTask { id: "task-b".into(), kind: TaskKind::Command, description: "npm test".into() }]),
        ],
    );
    assert!(h.record(&child).messages.iter().any(|m| m.text == "Looking at the library."));
    assert!(h.record("t").messages.iter().all(|m| m.text != "Looking at the library."), "it stays out of the parent");
    assert_eq!(h.record("t").meta.subagents[0].progress.as_deref(), Some("Reading Garden.md"));
    assert_eq!(h.engine.thread("t").unwrap().summary().background, 1);
    assert_eq!(h.engine.thread("t").unwrap().summary().agents_running, 1);
    // It finishes: its chat's turn ends and its result is kept.
    h.ingest(
        "t",
        vec![RuntimeEvent::Task(TaskEvent::Finished {
            task: "task-a".into(),
            status: SubagentStatus::Completed,
            summary: Some("Three sources found.".into()),
            tool_uses: Some(5),
            tokens: Some(1200),
        })],
    );
    let agent = h.record("t").meta.subagents[0].clone();
    assert_eq!(
        (agent.status, agent.result.as_deref(), agent.tool_uses),
        (SubagentStatus::Completed, Some("Three sources found."), Some(5))
    );
    assert!(h.record(&child).turns.iter().all(|t| t.state == TurnState::Completed));
    assert_eq!(h.record(&child).meta.status, ThreadStatus::Idle);
    // Stop: each background task.
    h.drain();
    h.command(Command::StopBackground { thread: "t".into() });
    let stops: Vec<_> = calls(&h.drain())
        .into_iter()
        .filter_map(|c| match c {
            ProviderCall::StopTask { task } => Some(task),
            _ => None,
        })
        .collect();
    assert_eq!(stops, ["task-b"]);
    // The session ends: its work with it.
    h.ingest("t", vec![RuntimeEvent::Exited { message: "gone".into() }]);
    assert_eq!(h.engine.thread("t").unwrap().summary().background, 0);
    h.check_journal("t");
    h.check_journal(&child);
    // Deleting the chat deletes its agents' chats.
    h.command(Command::Delete { thread: "t".into() });
    assert!(h.engine.thread(&child).is_none());
}

/// Claude resumes an agent under a new call but tags its messages with the
/// call that first launched it: they reach the same agent, not a new one.
#[test]
fn a_resumed_agent_keeps_its_first_call() {
    let mut h = Harness::new();
    h.start("t");
    let first = h.send("t", "u1", "Run the pilot");
    h.complete(first, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest(
        "t",
        vec![
            RuntimeEvent::TurnStarted { turn: "turn-1".into() },
            RuntimeEvent::Task(TaskEvent::Started {
                task: "a1".into(),
                tool_use: Some("toolu_1".into()),
                kind: TaskKind::Agent,
                title: "Pilot".into(),
                agent_type: Some("worker".into()),
                prompt: None,
                model: None,
                background: true,
                depth: Some(1),
            }),
            RuntimeEvent::Task(TaskEvent::Finished {
                task: "a1".into(),
                status: SubagentStatus::Stopped,
                summary: None,
                tool_uses: None,
                tokens: None,
            }),
            // Resumed by a second call.
            RuntimeEvent::Task(TaskEvent::Started {
                task: "a1".into(),
                tool_use: Some("toolu_2".into()),
                kind: TaskKind::Agent,
                title: "Pilot".into(),
                agent_type: Some("worker".into()),
                prompt: None,
                model: None,
                background: true,
                depth: Some(1),
            }),
            RuntimeEvent::Child {
                task: "toolu_1".into(),
                event: Box::new(RuntimeEvent::Item {
                    phase: Phase::Completed,
                    turn: String::new(),
                    item: assistant("c1", Some("Resuming.")),
                }),
            },
            RuntimeEvent::Task(TaskEvent::Finished {
                task: "a1".into(),
                status: SubagentStatus::Completed,
                summary: Some("Done.".into()),
                tool_uses: None,
                tokens: None,
            }),
        ],
    );
    let agents = &h.record("t").meta.subagents;
    assert_eq!(agents.len(), 1, "{agents:?}");
    assert_eq!(
        (agents[0].status, agents[0].tool_use.as_deref(), agents[0].earlier_tool_uses.clone()),
        (SubagentStatus::Completed, Some("toolu_2"), vec!["toolu_1".to_owned()])
    );
    let child = agents[0].child.clone().unwrap();
    assert!(h.record(&child).messages.iter().any(|m| m.text == "Resuming."));
    h.check_journal("t");
}

/// A chat restored from disk has no session: agents that ran in it stopped
/// with the app; a chat an agent started runs on its own.
#[test]
fn a_restored_chat_ends_the_agents_its_session_ran() {
    let mut h = Harness::new();
    let mut record = {
        h.start("seed");
        h.send("seed", "u0", "Hi");
        h.engine.snapshot("seed").unwrap()
    };
    record.meta.id = "old".into();
    record.meta.updated_at = 5_000;
    let agent = |id: &str, agent_type: Option<&str>| Subagent {
        id: id.into(),
        kind: TaskKind::Agent,
        title: id.into(),
        agent_type: agent_type.map(Into::into),
        status: SubagentStatus::Running,
        started_at: 1_000,
        ..Default::default()
    };
    record.meta.subagents = vec![agent("inside", Some("worker")), agent("own-chat", Some(crate::delegation::CHAT_AGENT))];
    h.stored.insert("old".into(), record.clone());
    h.command(Command::Insert(Box::new(record)));
    let agents = &h.record("old").meta.subagents;
    assert_eq!((agents[0].status, agents[0].completed_at), (SubagentStatus::Stopped, Some(5_000)));
    assert_eq!(agents[1].status, SubagentStatus::Running);
    h.check_journal("old");
}

// ---- generated titles (T3 Code's thread titles) ----

fn titles(effects: &[Effect]) -> Vec<(EffectId, TitleRequest)> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::GenerateTitle { id, request, .. } => Some((*id, request.clone())),
            _ => None,
        })
        .collect()
}

fn note_writes(effects: &[Effect]) -> usize {
    effects.iter().filter(|e| matches!(e, Effect::WriteNote { .. })).count()
}

fn titled() -> Harness {
    let mut h = Harness::new();
    h.engine.set_titles(true, Some("Prefer English.".into()));
    h
}

/// The first message is the title until the generated one arrives; the
/// first note waits for it, so the file is named by it.
#[test]
fn a_first_message_is_titled_beside_the_reply_and_the_note_waits_for_it() {
    let mut h = titled();
    h.start("t");
    h.command(Command::Send {
        thread: "t".into(),
        client_id: "u1".into(),
        text: "How do I start a [Garden](brain-context://v1/note/n1) this spring?".into(),
        context: Vec::new(),
        workspace: None,
    });
    let effects = std::mem::take(&mut h.effects);
    let requests = titles(&effects);
    assert_eq!(requests.len(), 1);
    let (title_id, request) = requests[0].clone();
    assert_eq!((request.provider, request.timeout_ms, request.images.len()), (ProviderId::Codex, FIRST_TITLE_TIMEOUT_MS, 0));
    assert!(
        request.prompt.contains("How do I start a Garden this spring?") && request.prompt.contains("Prefer English."),
        "{}",
        request.prompt
    );
    // In parallel with the reply: the turn went out in the same outcome.
    assert!(calls(&effects).iter().any(|c| matches!(c, ProviderCall::SendTurn(_))));
    assert_eq!(h.record("t").meta.title, "How do I start a Garden this spring?");
    h.effects = effects;
    let turn = h.drain().into_iter().find_map(|e| match e {
        Effect::StartSession { id, .. } => {
            h.complete(id, EffectResult::Started(Ok(SessionInfo { provider_thread_id: "pt".into(), resumed: false, model: None })));
            None
        }
        Effect::Provider { call: ProviderCall::SendTurn(_), id, .. } => Some(id),
        _ => None,
    });
    h.complete(turn.unwrap(), EffectResult::Turn(Ok("turn-1".into())));
    reply(&mut h, "t", "turn-1", &["Dig ", "first."]);
    assert_eq!(note_writes(&h.drain()), 0, "the note waits for the title");
    h.complete(title_id, EffectResult::Title(Ok("{\"title\":\"“Spring Garden Planning.”\"}".into())));
    assert_eq!(h.record("t").meta.title, "Spring Garden Planning");
    assert_eq!(note_writes(&h.drain()), 1);
    assert!(h.engine.thread("t").unwrap().titling.is_none());
    h.check_journal("t");
}

/// A rename while the title is generated wins, and the note no longer waits.
#[test]
fn a_rename_while_titling_wins() {
    let mut h = titled();
    h.start("t");
    let turn = h.send("t", "u1", "Plan the week");
    let title_id = h.engine.thread("t").unwrap().titling.as_ref().unwrap().effect;
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.command(Command::Rename { thread: "t".into(), title: "My week".into() });
    reply(&mut h, "t", "turn-1", &["Sure."]);
    assert_eq!(note_writes(&h.drain()), 1, "a renamed chat's note doesn't wait");
    h.complete(title_id, EffectResult::Title(Ok("Weekly Planning".into())));
    assert_eq!(h.record("t").meta.title, "My week");
    assert_eq!(note_writes(&h.drain()), 0);
    h.check_journal("t");
}

/// A failed or empty title keeps the first message's words, and the note is
/// written then (the service stops a run after 20 s, which reports a failure).
#[test]
fn a_failed_title_keeps_the_provisional_one() {
    for answer in [Err("timed out".to_owned()), Ok("  \"New chat\"  ".to_owned()), Ok(String::new())] {
        let mut h = titled();
        h.start("t");
        let turn = h.send("t", "u1", "Plan the week");
        let title_id = h.engine.thread("t").unwrap().titling.as_ref().unwrap().effect;
        h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
        reply(&mut h, "t", "turn-1", &["Sure."]);
        assert_eq!(note_writes(&h.drain()), 0);
        h.complete(title_id, EffectResult::Title(answer));
        assert_eq!(h.record("t").meta.title, "Plan the week");
        assert_eq!(note_writes(&h.drain()), 1);
    }
}

/// Regenerate title: from the conversation and the current title; only the
/// title changes (the note keeps its file name).
#[test]
fn regenerate_title_renames_the_chat_only() {
    let mut h = titled();
    h.start("t");
    let turn = h.send("t", "u1", "Plan the week");
    let first = h.engine.thread("t").unwrap().titling.as_ref().unwrap().effect;
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    reply(&mut h, "t", "turn-1", &["Monday: gym."]);
    h.complete(first, EffectResult::Title(Ok("Weekly Plan".into())));
    let note = h
        .drain()
        .into_iter()
        .find_map(|e| match e {
            Effect::WriteNote { id, .. } => Some(id),
            _ => None,
        })
        .unwrap();
    h.complete(note, EffectResult::Note(Ok(ChatNote { path: "Conversations/2026 Weekly Plan.md".into(), through: 2 })));
    h.command(Command::RegenerateTitle { thread: "t".into() });
    let requests = titles(&h.drain());
    assert_eq!(requests.len(), 1);
    let (id, request) = requests[0].clone();
    assert_eq!(request.timeout_ms, RETITLE_TIMEOUT_MS);
    assert!(
        request.prompt.contains("\"Weekly Plan\"")
            && request.prompt.contains("USER:\nPlan the week")
            && request.prompt.contains("ASSISTANT:\nMonday: gym."),
        "{}",
        request.prompt
    );
    // A second Regenerate while one runs does nothing.
    h.command(Command::RegenerateTitle { thread: "t".into() });
    assert!(titles(&h.drain()).is_empty());
    h.complete(id, EffectResult::Title(Ok("Gym-First Week Plan".into())));
    assert_eq!(h.record("t").meta.title, "Gym-First Week Plan");
    assert_eq!(h.record("t").meta.note.as_ref().unwrap().path, "Conversations/2026 Weekly Plan.md");
    assert_eq!(note_writes(&h.drain()), 0);
    h.check_journal("t");
}

/// Forks, imported chats, agents' chats and a setting turned off never
/// generate; pictures go to Codex's run, and a Claude chat that starts with
/// pictures alone keeps "Image".
#[test]
fn what_never_generates_a_title() {
    // Off in Settings.
    let mut h = Harness::new();
    h.start("t");
    h.send("t", "u1", "Hello");
    assert!(h.engine.thread("t").unwrap().titling.is_none());
    // A fork starts with messages: its sends aren't first messages.
    let mut h = titled();
    claude(&mut h, "c");
    turn(&mut h, "c", "u1", "One", "t1");
    let first = h.engine.thread("c").unwrap().titling.as_ref().unwrap().effect;
    h.complete(first, EffectResult::Title(Ok("First".into())));
    h.command(Command::Fork { thread: "c".into(), message: "u1".into(), id: "f".into() });
    assert!(note_writes(&h.drain()) > 0, "a fork's note is written at once");
    h.command(Command::Send { thread: "f".into(), client_id: "u3".into(), text: "Three".into(), context: Vec::new(), workspace: None });
    assert!(titles(&h.drain()).is_empty() && h.engine.thread("f").unwrap().titling.is_none());
    // An imported chat (inserted with its messages).
    let mut record = h.engine.snapshot("c").unwrap();
    record.meta.id = "imported".into();
    h.command(Command::Insert(Box::new(record)));
    h.command(Command::Send {
        thread: "imported".into(),
        client_id: "u9".into(),
        text: "More".into(),
        context: Vec::new(),
        workspace: None,
    });
    assert!(titles(&h.drain()).is_empty());
    // Pictures alone: Claude keeps "Image"; Codex looks at them.
    let image = ChatImage { id: "i1".into(), name: "shot.png".into(), mime: "image/png".into(), size: 4, file: "i1.png".into() };
    claude(&mut h, "pic");
    h.command(Command::SendImages {
        thread: "pic".into(),
        client_id: "p1".into(),
        text: String::new(),
        context: Vec::new(),
        workspace: None,
        images: vec![image.clone()],
    });
    assert!(titles(&h.drain()).is_empty());
    assert_eq!(h.record("pic").meta.title, "Image");
    h.start("cx");
    h.command(Command::SendImages {
        thread: "cx".into(),
        client_id: "p2".into(),
        text: String::new(),
        context: Vec::new(),
        workspace: None,
        images: vec![image],
    });
    let requests = titles(&h.drain());
    assert_eq!(requests[0].1.images, ["i1.png"]);
    assert!(requests[0].1.prompt.contains("[1 attached image]"));
}

#[test]
fn unload_lets_go_only_of_a_stored_settled_chat() {
    let mut h = Harness::new();
    let loaded = |h: &Harness| h.engine.thread("t").is_some();
    let unload = |h: &mut Harness| h.command(Command::Unload { thread: "t".into() });
    // A new chat isn't stored until its first message: unloading would lose it.
    h.start("t");
    unload(&mut h);
    assert!(loaded(&h), "an unsaved chat stays");
    // Running, and with a request waiting on the user.
    let turn = h.send("t", "u1", "Hi");
    unload(&mut h);
    assert!(loaded(&h), "a reply about to start stays");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest(
        "t",
        vec![
            RuntimeEvent::TurnStarted { turn: "turn-1".into() },
            RuntimeEvent::RequestOpened(PendingRequest::new("r1", "turn-1", ApprovalKind::Command)),
        ],
    );
    unload(&mut h);
    assert!(loaded(&h), "a running chat stays");
    h.ingest("t", vec![RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Completed, error: None, anchor: None }]);
    unload(&mut h);
    assert!(loaded(&h), "a chat with a request waiting stays");
    h.ingest("t", vec![RuntimeEvent::RequestResolved { request: "r1".into(), decision: ApprovalDecision::Cancel }]);
    // Its note is being written.
    let note = h.drain().into_iter().find_map(|e| match e {
        Effect::WriteNote { id, .. } => Some(id),
        _ => None,
    });
    unload(&mut h);
    assert!(loaded(&h), "a chat whose note is being written stays");
    h.complete(note.expect("a note write"), EffectResult::Note(Ok(ChatNote { path: "Conversations/t.md".into(), through: i64::MAX })));
    // Queued messages, background work, a running agent.
    h.engine.threads.get_mut("t").unwrap().record.meta.queued.push(queued("q1", "Later"));
    unload(&mut h);
    assert!(loaded(&h), "a chat with queued messages stays");
    h.engine.threads.get_mut("t").unwrap().record.meta.queued.clear();
    h.engine.threads.get_mut("t").unwrap().background.push(BackgroundTask {
        id: "b1".into(),
        kind: TaskKind::Command,
        description: "npm test".into(),
    });
    unload(&mut h);
    assert!(loaded(&h), "a chat with background work stays");
    h.engine.threads.get_mut("t").unwrap().background.clear();
    h.engine.threads.get_mut("t").unwrap().record.meta.status = ThreadStatus::Running;
    unload(&mut h);
    assert!(loaded(&h));
    h.engine.threads.get_mut("t").unwrap().record.meta.status = ThreadStatus::Idle;
    // Settled: it leaves memory and its session ends; the stored chat loads back as it was.
    let snapshot = h.engine.snapshot("t").unwrap();
    let generation = h.engine.session("t").unwrap();
    h.drain();
    unload(&mut h);
    assert!(!loaded(&h));
    assert!(h.drain().iter().any(|e| matches!(e, Effect::RetireSession { generation: g, .. } if *g == generation)));
    h.command(Command::Insert(Box::new(snapshot.clone())));
    assert_eq!(h.record("t").messages, snapshot.messages);
    let turn = h.send("t", "u2", "Again");
    h.complete(turn, EffectResult::Turn(Ok("turn-2".into())));
    assert_eq!(h.record("t").meta.status, ThreadStatus::Running);
}

fn attached(id: &str, name: &str, mb: i64, pages: Option<u32>) -> ChatFile {
    ChatFile {
        id: id.into(),
        name: name.into(),
        mime: crate::attachments::mime_for(name).into(),
        size: mb * 1024 * 1024,
        file: format!("{id}-{name}"),
        pages,
        ..Default::default()
    }
}

fn sent_turn(effects: &[Effect]) -> TurnInput {
    calls(effects)
        .into_iter()
        .find_map(|c| match c {
            ProviderCall::SendTurn(input) => Some(input),
            _ => None,
        })
        .expect("a turn")
}

#[test]
fn files_go_with_the_message_and_claude_gets_pdfs_as_documents_within_the_budget() {
    let mut h = Harness::new();
    claude(&mut h, "c");
    let folder = ChatFile {
        id: "f".into(),
        name: "Photos".into(),
        mime: "inode/directory".into(),
        folder: Some("/Users/m/Photos".into()),
        ..Default::default()
    };
    let files = vec![
        attached("a", "Paper.pdf", 2, Some(60)),
        attached("b", "Letter.docx", 1, None),
        attached("c", "Scan.pdf", 1, None),
        folder.clone(),
    ];
    h.command(Command::SendFiles {
        thread: "c".into(),
        client_id: "u1".into(),
        text: String::new(),
        context: Vec::new(),
        workspace: None,
        images: Vec::new(),
        files,
    });
    let effects = h.drain();
    for (id, _) in starts(&effects) {
        h.complete(id, EffectResult::Started(Ok(SessionInfo { provider_thread_id: "s-1".into(), resumed: false, model: None })));
    }
    let input = sent_turn(&effects);
    assert!(input.text.starts_with(crate::attachments::FILES_ONLY_PROMPT), "{}", input.text);
    let shown: Vec<(&str, &str, bool, bool)> =
        input.files.iter().map(|f| (f.name.as_str(), f.path.as_str(), f.document, f.folder)).collect();
    // A PDF whose pages weren't counted goes by path only; the folder by its path.
    assert_eq!(
        shown,
        [
            ("Paper.pdf", "a-Paper.pdf", true, false),
            ("Letter.docx", "b-Letter.docx", false, false),
            ("Scan.pdf", "c-Scan.pdf", false, false),
            ("Photos", "/Users/m/Photos", false, true)
        ]
    );
    let message = &h.record("c").messages[0];
    assert_eq!(message.files.as_ref().map(|f| f.iter().map(|f| f.document).collect::<Vec<_>>()), Some(vec![Some(true), None, None, None]));
    assert_eq!(h.record("c").meta.title, "Files");
    let summary = h.engine.summaries().into_iter().find(|s| s.id == "c").map(|s| s.preview);
    assert_eq!(summary.as_deref(), Some("4 files"));
    // The conversation's earlier documents count: 60 + 50 pages is past 100.
    let turn_id = provider_id(&effects, |c| matches!(c, ProviderCall::SendTurn(_)));
    h.complete(turn_id, EffectResult::Turn(Ok("turn-1".into())));
    reply(&mut h, "c", "turn-1", &["Read them."]);
    h.drain();
    h.command(Command::SendFiles {
        thread: "c".into(),
        client_id: "u2".into(),
        text: "And these".into(),
        context: Vec::new(),
        workspace: None,
        images: Vec::new(),
        files: vec![attached("d", "Long.pdf", 1, Some(50)), attached("e", "Short.pdf", 1, Some(40))],
    });
    let input = sent_turn(&h.drain());
    assert_eq!(input.files.iter().map(|f| f.document).collect::<Vec<_>>(), [false, true]);
    assert!(input.text.starts_with("And these"), "{}", input.text);
    h.check_journal("c");
    // The conversation note names them.
    let record = h.record("c");
    let note = crate::note::conversation_turns(&record.messages.iter().map(|m| &**m).collect::<Vec<_>>(), &[], "/vault", 0, "Claude");
    assert!(
        note.contains("*Attached 4 files: Paper.pdf, Letter.docx, Scan.pdf, Photos*")
            || note.contains("*Attached 4 files and folders: Paper.pdf, Letter.docx, Scan.pdf, Photos*"),
        "{note}"
    );
}

#[test]
fn codex_gets_files_by_path_only_and_queued_files_wait_with_their_message() {
    let mut h = Harness::new();
    h.start("t");
    let first = h.send("t", "u1", "One");
    h.complete(first, EffectResult::Turn(Ok("turn-1".into())));
    let mut item = queued("q1", "Two");
    item.files = vec![attached("a", "Paper.pdf", 2, Some(3))];
    h.command(Command::Queue { thread: "t".into(), item });
    reply(&mut h, "t", "turn-1", &["Hi"]);
    let input = sent_turn(&h.drain());
    assert_eq!(input.files.iter().map(|f| (f.path.as_str(), f.document)).collect::<Vec<_>>(), [("a-Paper.pdf", false)]);
    assert_eq!(h.record("t").messages.iter().find(|m| m.id == "q1").and_then(|m| m.files.clone()).map(|f| f.len()), Some(1));
}

#[test]
fn a_roles_instructions_join_its_sessions() {
    let mut h = Harness::new();
    let mut roles = HashMap::new();
    roles.insert("tutor".to_owned(), Arc::<str>::from("You are the lesson's tutor."));
    h.engine.set_roles(roles);
    for (id, role) in [("plain", None), ("tutor", Some("tutor")), ("unknown", Some("nobody"))] {
        h.command(Command::Create { id: id.into(), settings: SettingsPatch::default() });
        h.command(Command::SetRole { thread: id.into(), role: role.map(str::to_owned) });
        assert_eq!(h.record(id).meta.role().as_deref(), role, "{id}: the role is kept in the record");
        h.command(Command::Send { thread: id.into(), client_id: "u1".into(), text: "Hello".into(), context: Vec::new(), workspace: None });
        let spec = h
            .drain()
            .iter()
            .find_map(|e| match e {
                Effect::StartSession { spec, .. } => Some(spec.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(spec.instructions.ends_with("You are the lesson's tutor."), id == "tutor", "{id}");
        // A role's chat is one of Learn's: Learn's standing instructions, with its links opening in Learn.
        let learn = id == "tutor";
        assert_eq!(
            spec.instructions.starts_with("You work inside Notolibra's Learn applet"),
            learn,
            "{id}: Learn's standing instructions come first"
        );
        assert_eq!(spec.instructions.starts_with("You are the AI assistant inside Notolibra"), !learn, "{id}: other chats keep the chat's");
        assert_eq!(spec.instructions.contains("Links in Learn."), learn, "{id}");
    }
}

// The November 4, 2026 runtime fixes, with this harness.
#[path = "tests_runtime.rs"]
mod runtime;

#[test]
fn a_stopped_chat_can_leave_memory_before_stops_deadline() {
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "SLOW");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest("t", vec![RuntimeEvent::TurnStarted { turn: "turn-1".into() }]);
    h.command(Command::Interrupt { thread: "t".into() });
    h.drain();
    // The reply stops at once; Stop's 10-second deadline is still armed.
    h.ingest("t", vec![RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Interrupted, error: None, anchor: None }]);
    // Its note is written (the host answers the effect).
    for effect in h.drain() {
        if let Effect::WriteNote { id, .. } = effect {
            h.complete(id, EffectResult::Note(Ok(ChatNote { path: "Conversations/t.md".into(), through: i64::MAX })));
        }
    }
    assert!(h.engine.pending.values().any(|p| matches!(p, Pending::Stop { .. })), "Stop's deadline is still armed");
    assert!(h.engine.unloadable("t"), "the deadline keeps nothing once the chat has settled");
}
