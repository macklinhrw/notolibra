//! Idle compaction (`engine::idle`, after T3 Code's `IdleCompaction.ts`):
//! when a chat compacts by itself before its cache expires, when it offers
//! to compact before your next message, what stops either, and a message
//! sent past a compaction. The clock is set, never waited for.

use super::*;
use std::sync::atomic::{AtomicI64, Ordering};

struct SetClock(Arc<AtomicI64>);

impl Clock for SetClock {
    fn now(&self) -> Millis {
        self.0.load(Ordering::SeqCst)
    }
}

const START: Millis = 1_000_000;
const HOUR: Millis = 60 * 60_000;

struct H {
    engine: ChatEngine,
    time: Arc<AtomicI64>,
    effects: Vec<Effect>,
    error: Option<String>,
    /// Turns sent so far: each gets its own id.
    sent: usize,
}

impl H {
    fn new(provider: ProviderId, mode: IdleCompaction) -> H {
        let time = Arc::new(AtomicI64::new(START));
        let mut engine = ChatEngine::new(EngineConfig::new("/vault"), Box::new(SetClock(time.clone())));
        engine.set_idle_compaction(mode);
        let mut h = H { engine, time, effects: Vec::new(), error: None, sent: 0 };
        h.command(Command::Create { id: "t".into(), settings: SettingsPatch { provider: Some(provider), ..Default::default() } });
        h
    }

    fn at(&self, now: Millis) {
        self.time.store(now, Ordering::SeqCst);
    }

    fn take(&mut self, outcome: Outcome) {
        self.effects.extend(outcome.effects);
        self.error = outcome.error;
    }

    fn command(&mut self, command: Command) {
        let outcome = self.engine.command(command);
        self.take(outcome);
    }

    fn ingest(&mut self, events: Vec<RuntimeEvent>) {
        let generation = self.engine.session("t").unwrap();
        let outcome = self.engine.ingest("t", generation, events);
        self.take(outcome);
    }

    /// Answers starts and turns; returns the provider calls made.
    fn run(&mut self) -> Vec<ProviderCall> {
        let mut calls = Vec::new();
        for effect in std::mem::take(&mut self.effects) {
            match effect {
                Effect::StartSession { id, .. } => {
                    let outcome = self.engine.completed(
                        id,
                        EffectResult::Started(Ok(SessionInfo { provider_thread_id: "pt".into(), resumed: false, model: None })),
                    );
                    self.take(outcome);
                    calls.extend(self.run());
                }
                Effect::Provider { call, id, .. } => {
                    let result = match &call {
                        ProviderCall::SendTurn(_) => {
                            self.sent += 1;
                            EffectResult::Turn(Ok(format!("turn-{}", self.sent)))
                        }
                        _ => EffectResult::Done(Ok(())),
                    };
                    calls.push(call);
                    let outcome = self.engine.completed(id, result);
                    self.take(outcome);
                    calls.extend(self.run());
                }
                _ => {}
            }
        }
        calls
    }

    fn send(&mut self, id: &str, text: &str) -> Vec<ProviderCall> {
        self.command(Command::Send { thread: "t".into(), client_id: id.into(), text: text.into(), context: Vec::new(), workspace: None });
        self.run()
    }

    /// A reply that finishes with `used` tokens in context; Claude reports its cache's lifetime.
    fn reply(&mut self, turn: &str, used: i64, ttl: Option<Millis>) {
        self.ingest(vec![RuntimeEvent::TurnStarted { turn: turn.into() }]);
        let mut events = vec![RuntimeEvent::Usage { used, max: Some(1_000_000), total: None }];
        if self.engine.thread("t").unwrap().record.provider() == ProviderId::Claude {
            events.push(RuntimeEvent::PromptCache { ttl_ms: ttl });
        }
        events.push(RuntimeEvent::TurnCompleted { turn: turn.into(), state: TurnState::Completed, error: None, anchor: None });
        self.ingest(events);
    }

    fn state(&self) -> &ThreadState {
        self.engine.thread("t").unwrap()
    }

    /// When the last reply's cache expires.
    fn end(&self) -> Millis {
        self.state().prompt_cache.expect("a known cache").0
    }

    fn compact_at(&mut self, at: Millis) -> Vec<ProviderCall> {
        self.at(at);
        let (due, _) = self.engine.idle_compactions(at);
        for thread in due {
            self.command(Command::AutoCompact { thread, kind: TurnKind::CacheCompaction, at });
        }
        self.run()
    }
}

#[test]
fn a_claude_chat_compacts_quietly_two_minutes_before_its_hour_long_cache_expires() {
    let mut h = H::new(ProviderId::Claude, IdleCompaction::BeforeCacheExpires);
    h.send("u1", "Plan the garden");
    h.reply("turn-1", 250_000, Some(HOUR));
    let finished = h.state().record.turns[0].completed_at;
    let end = h.end();
    assert!((START..START + 100).contains(&(end - HOUR)), "an hour from the reply");
    // Due from 58 minutes, while the cache lasts.
    assert_eq!(h.engine.idle_window("t", START + 1_000), Some((end - IDLE_LEAD_MS, end)));
    assert_eq!(h.engine.idle_compactions(START + 1_000), (Vec::new(), Some(end - IDLE_LEAD_MS)));
    assert!(!h.engine.unloadable("t"), "it stays loaded to compact");
    assert!(h.compact_at(START + 30 * 60_000).is_empty(), "not yet");
    let calls = h.compact_at(end - IDLE_LEAD_MS);
    assert_eq!(calls, [ProviderCall::Compact]);
    assert!(h.state().quiet_compaction(), "asked for: quiet");
    h.ingest(vec![RuntimeEvent::TurnStarted { turn: "turn-c".into() }]);
    let state = h.state();
    assert_eq!(state.record.turns[1].kind, Some(TurnKind::CacheCompaction));
    assert!(state.quiet_compaction());
    // The list shows no Working, and keeps the reply's time.
    let summary = state.summary();
    assert_eq!((summary.status, summary.running_since), (ThreadStatus::Idle, None));
    h.ingest(vec![
        RuntimeEvent::Item {
            phase: Phase::Completed,
            turn: "turn-c".into(),
            item: {
                let mut i = RuntimeItem::new("c1", Some(ActivityKind::Compaction), ActivityStatus::Completed, "Context compacted");
                i.tokens_before = Some(250_000);
                i.tokens_after = Some(9_000);
                i
            },
        },
        RuntimeEvent::Usage { used: 9_000, max: Some(1_000_000), total: None },
        RuntimeEvent::TurnCompleted { turn: "turn-c".into(), state: TurnState::Completed, error: None, anchor: None },
    ]);
    assert_eq!(h.state().summary().completed_at, finished, "the list keeps the reply's time");
    // Never a compaction after a compaction.
    assert_eq!(h.engine.idle_window("t", end - 60_000), None);
}

#[test]
fn nothing_compacts_by_itself_below_200k_or_while_something_waits() {
    // Under the threshold.
    let mut h = H::new(ProviderId::Claude, IdleCompaction::BeforeCacheExpires);
    h.send("u1", "Hi");
    h.reply("turn-1", 199_999, Some(HOUR));
    assert_eq!(h.engine.idle_window("t", START + 1), None);
    // An unknown lifetime (served wholly from cache) or another setting.
    let mut h = H::new(ProviderId::Claude, IdleCompaction::BeforeCacheExpires);
    h.send("u1", "Hi");
    h.reply("turn-1", 300_000, None);
    assert_eq!(h.engine.idle_window("t", START + 1), None);
    let mut h = H::new(ProviderId::Claude, IdleCompaction::OnReturn);
    h.send("u1", "Hi");
    h.reply("turn-1", 300_000, Some(HOUR));
    assert_eq!(h.engine.idle_window("t", START + 1), None);
    // A queued message, background work, a running agent, a question.
    let waits: Vec<Box<dyn Fn(&mut H)>> = vec![
        Box::new(|h| {
            h.command(Command::Queue {
                thread: "t".into(),
                item: QueuedMessage {
                    id: "q".into(),
                    text: "Later".into(),
                    context: Vec::new(),
                    workspace: None,
                    images: Vec::new(),
                    files: Vec::new(),
                    compact: false,
                },
            })
        }),
        Box::new(|h| {
            h.ingest(vec![RuntimeEvent::Background(vec![BackgroundTask {
                id: "b1".into(),
                kind: TaskKind::Command,
                description: "npm test".into(),
            }])])
        }),
        Box::new(|h| h.ingest(vec![RuntimeEvent::RequestOpened(PendingRequest::new("r1", "", ApprovalKind::Question))])),
    ];
    for wait in waits {
        let mut h = H::new(ProviderId::Claude, IdleCompaction::BeforeCacheExpires);
        h.send("u1", "Hi");
        h.reply("turn-1", 300_000, Some(HOUR));
        assert!(h.engine.idle_window("t", START + 1_000).is_some());
        let end = h.end();
        wait(&mut h);
        h.run();
        assert_eq!(h.engine.idle_window("t", START + 1_000), None);
        assert!(h.compact_at(end - 60_000).is_empty());
    }
    // Past the cache, compacting would read it all uncached: nothing.
    let mut h = H::new(ProviderId::Claude, IdleCompaction::BeforeCacheExpires);
    h.send("u1", "Hi");
    h.reply("turn-1", 300_000, Some(5 * 60_000));
    let end = h.end();
    assert_eq!(h.engine.idle_window("t", end - 3 * 60_000).map(|w| w.0), Some(end - IDLE_LEAD_MS));
    assert!(h.compact_at(end).is_empty());
}

#[test]
fn codex_compacts_before_its_half_hour_cache_with_thread_compact() {
    let mut h = H::new(ProviderId::Codex, IdleCompaction::BeforeCacheExpires);
    h.send("u1", "Hi");
    h.reply("turn-1", 220_000, None);
    let done = h.state().record.turns[0].completed_at.unwrap();
    assert_eq!(h.end(), done + CODEX_CACHE_MS);
    assert_eq!(h.engine.idle_window("t", done + 1), Some((done + CODEX_CACHE_MS - IDLE_LEAD_MS, done + CODEX_CACHE_MS)));
    assert_eq!(h.compact_at(done + CODEX_CACHE_MS - IDLE_LEAD_MS), [ProviderCall::Compact]);
}

#[test]
fn a_message_sent_during_the_quiet_compaction_stops_it_and_goes_next() {
    let mut h = H::new(ProviderId::Claude, IdleCompaction::BeforeCacheExpires);
    h.send("u1", "Hi");
    h.reply("turn-1", 300_000, Some(HOUR));
    let end = h.end();
    assert_eq!(h.compact_at(end - IDLE_LEAD_MS), [ProviderCall::Compact]);
    h.ingest(vec![
        RuntimeEvent::TurnStarted { turn: "turn-c".into() },
        RuntimeEvent::Item {
            phase: Phase::Started,
            turn: "turn-c".into(),
            item: RuntimeItem::new("c1", Some(ActivityKind::Compaction), ActivityStatus::Running, "Compacting"),
        },
    ]);
    let calls = h.send("u2", "Back again");
    assert_eq!(h.error, None);
    assert_eq!(calls, [ProviderCall::Interrupt]);
    assert_eq!(h.state().record.meta.queued[0].text, "Back again");
    h.ingest(vec![RuntimeEvent::TurnCompleted { turn: "turn-c".into(), state: TurnState::Interrupted, error: None, anchor: None }]);
    let calls = h.run();
    assert!(calls.iter().any(|c| matches!(c, ProviderCall::SendTurn(input) if input.text.starts_with("Back again"))), "{calls:?}");
    let state = h.state();
    assert!(!state.held && state.record.meta.queued.is_empty());
    let divider = state.record.activities.iter().find(|a| a.kind == ActivityKind::Compaction).unwrap();
    assert_eq!((divider.status, divider.title.as_str()), (ActivityStatus::Failed, "Compaction skipped to send your message"));
}

#[test]
fn a_message_sent_before_the_compaction_starts_stops_it_as_it_starts() {
    let mut h = H::new(ProviderId::Claude, IdleCompaction::BeforeCacheExpires);
    h.send("u1", "Hi");
    h.reply("turn-1", 300_000, Some(HOUR));
    let end = h.end();
    assert_eq!(h.compact_at(end - IDLE_LEAD_MS), [ProviderCall::Compact]);
    assert!(h.send("u2", "Quick question").is_empty());
    h.ingest(vec![RuntimeEvent::TurnStarted { turn: "turn-c".into() }]);
    assert_eq!(h.run(), [ProviderCall::Interrupt]);
}

#[test]
fn when_you_return_after_the_cache_the_next_message_compacts_first() {
    // A chat stored before a restart: nothing known of its cache.
    let mut h = H::new(ProviderId::Claude, IdleCompaction::OnReturn);
    h.send("u1", "Hi");
    h.reply("turn-1", 240_000, Some(HOUR));
    let mut record = h.engine.snapshot("t").unwrap();
    record.meta.id = "old".into();
    let at = record.meta.usage.as_ref().unwrap().at;
    h.command(Command::Insert(Box::new(record)));
    // Nothing on launch: no window without a known cache.
    assert_eq!(h.engine.idle_compactions(at + 10 * HOUR).0, Vec::<String>::new());
    // Claude's fallback is 70 minutes.
    assert_eq!(h.engine.return_compaction("old", at + 69 * 60_000), None);
    assert_eq!(h.engine.return_compaction("old", at + 70 * 60_000), Some(240_000));
    // A known lifetime wins (5 minutes on an API key).
    let mut h = H::new(ProviderId::Claude, IdleCompaction::BeforeCacheExpires);
    h.send("u1", "Hi");
    h.reply("turn-1", 240_000, Some(5 * 60_000));
    let at = h.state().record.meta.usage.as_ref().unwrap().at;
    assert_eq!(h.engine.return_compaction("t", at + 5 * 60_000), Some(240_000));
    // The pane asks to compact, then queues the message behind it.
    h.at(at + 5 * 60_000);
    h.command(Command::AutoCompact { thread: "t".into(), kind: TurnKind::ReturnCompaction, at: at + 5 * 60_000 });
    h.command(Command::Queue {
        thread: "t".into(),
        item: QueuedMessage {
            id: "q".into(),
            text: "Back".into(),
            context: Vec::new(),
            workspace: None,
            images: Vec::new(),
            files: Vec::new(),
            compact: false,
        },
    });
    assert_eq!(h.run(), [ProviderCall::Compact]);
    h.ingest(vec![RuntimeEvent::TurnStarted { turn: "turn-c".into() }]);
    assert!(!h.state().quiet_compaction(), "you wait on it: not quiet");
    assert_eq!(h.state().record.turns[1].kind, Some(TurnKind::ReturnCompaction));
    h.ingest(vec![RuntimeEvent::TurnCompleted { turn: "turn-c".into(), state: TurnState::Completed, error: None, anchor: None }]);
    assert!(h.run().iter().any(|c| matches!(c, ProviderCall::SendTurn(input) if input.text.starts_with("Back"))));
    // Off: never offered. Codex: after its half hour.
    let mut h = H::new(ProviderId::Claude, IdleCompaction::Off);
    h.send("u1", "Hi");
    h.reply("turn-1", 240_000, Some(HOUR));
    assert_eq!(h.engine.return_compaction("t", START + 10 * HOUR), None);
    let mut h = H::new(ProviderId::Codex, IdleCompaction::OnReturn);
    h.send("u1", "Hi");
    h.reply("turn-1", 240_000, None);
    let at = h.state().record.meta.usage.as_ref().unwrap().at;
    assert_eq!(h.engine.return_compaction("t", at + CODEX_CACHE_MS - 1), None);
    assert_eq!(h.engine.return_compaction("t", at + CODEX_CACHE_MS), Some(240_000));
}
