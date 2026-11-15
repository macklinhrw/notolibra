//! Usage limits in the engine (T3 Code's live limits and usage-limit
//! recovery): live reports merge per provider; a turn a limit stops records
//! when it resets; Resume at reset sends "Continue where you left off." once
//! the reset has passed, from a stored chat too; Snooze settles the chat
//! until then.

use super::*;
use crate::limits::{LimitReport, LimitWindow, RESUME_TEXT};
use std::sync::atomic::{AtomicI64, Ordering};

struct Clock2(Arc<AtomicI64>);

impl Clock for Clock2 {
    fn now(&self) -> Millis {
        self.0.load(Ordering::SeqCst)
    }
}

struct H {
    engine: ChatEngine,
    time: Arc<AtomicI64>,
    effects: Vec<Effect>,
    error: Option<String>,
    /// The meta as the journal stored it last.
    stored: Option<ThreadMeta>,
}

impl H {
    fn new() -> H {
        let time = Arc::new(AtomicI64::new(1_000_000));
        H {
            engine: ChatEngine::new(EngineConfig::new("/vault"), Box::new(Clock2(time.clone()))),
            time,
            effects: Vec::new(),
            error: None,
            stored: None,
        }
    }

    fn at(&self, now: Millis) {
        self.time.store(now, Ordering::SeqCst);
    }

    fn take(&mut self, outcome: Outcome) {
        for effect in &outcome.effects {
            if let Effect::Journal { entries, .. } = effect {
                for entry in entries {
                    if let JournalEntry::Meta { meta } = entry {
                        self.stored = Some(meta.clone());
                    }
                }
            }
        }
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

    /// Sends; answers the session start and the turn; returns the text sent.
    fn send(&mut self, text: &str) -> Vec<String> {
        self.command(Command::Send {
            thread: "t".into(),
            client_id: format!("u-{text}"),
            text: text.into(),
            context: Vec::new(),
            workspace: None,
        });
        self.run_effects()
    }

    /// Answers starts and turns; returns the texts sent to the provider.
    fn run_effects(&mut self) -> Vec<String> {
        let mut sent = Vec::new();
        for effect in std::mem::take(&mut self.effects) {
            match effect {
                Effect::StartSession { id, .. } => {
                    let outcome = self.engine.completed(
                        id,
                        EffectResult::Started(Ok(SessionInfo { provider_thread_id: "pt".into(), resumed: false, model: None })),
                    );
                    self.take(outcome);
                    sent.extend(self.run_effects());
                }
                Effect::Provider { call: ProviderCall::SendTurn(input), id, .. } => {
                    sent.push(input.text.clone());
                    let outcome = self.engine.completed(id, EffectResult::Turn(Ok(format!("turn-{}", sent.len()))));
                    self.take(outcome);
                }
                _ => {}
            }
        }
        sent
    }

    fn stop(&self) -> Option<crate::limits::UsageLimitStop> {
        self.engine.limit_stop("t")
    }
}

fn window(id: &str, used: f64, minutes: i64, resets: Millis) -> LimitWindow {
    LimitWindow { id: id.into(), used_percent: used, minutes: Some(minutes), resets_at: Some(resets) }
}

/// A chat whose turn a limit stops, resetting at `resets`.
fn limited(resets: Option<Millis>) -> H {
    let mut h = H::new();
    h.command(Command::Create { id: "t".into(), settings: SettingsPatch::default() });
    h.send("Plan the garden");
    h.ingest(vec![RuntimeEvent::TurnStarted { turn: "turn-1".into() }]);
    h.at(1_000_100);
    h.ingest(vec![
        RuntimeEvent::LimitReached { resets_at: resets, message: "Codex usage limit reached.".into() },
        RuntimeEvent::TurnCompleted {
            turn: "turn-1".into(),
            state: TurnState::Failed,
            error: Some("You've hit your usage limit.".into()),
            anchor: None,
        },
    ]);
    h
}

#[test]
fn live_reports_merge_per_provider_and_probes_replace_them() {
    let mut h = H::new();
    h.command(Command::Create { id: "t".into(), settings: SettingsPatch::default() });
    h.send("Hi");
    h.ingest(vec![RuntimeEvent::Limits(LimitReport { windows: vec![window("primary", 30., 300, 2_000_000)], ..Default::default() })]);
    h.ingest(vec![RuntimeEvent::Limits(LimitReport { windows: vec![window("secondary", 85., 10_080, 9_000_000)], ..Default::default() })]);
    let limits = h.engine.limits(ProviderId::Codex).unwrap();
    assert_eq!(limits.windows.len(), 2);
    assert_eq!(limits.level(1_000_000), crate::limits::Level::Warning);
    assert!(h.engine.limits(ProviderId::Claude).is_none());
    let probe = UsageLimits {
        plan: Some("plus".into()),
        windows: vec![UsageWindow { used_percent: 10., minutes: Some(300), resets_at: Some(2_000_000) }],
        reached: false,
        reset_credits: None,
        checked_at: 1_000_050,
    };
    h.engine.set_limits(ProviderId::Codex, crate::limits::AccountLimits::from_probe(&probe, ProviderId::Codex));
    let limits = h.engine.limits(ProviderId::Codex).unwrap();
    assert_eq!((limits.windows.len(), limits.windows[0].id.as_str(), limits.plan.as_deref()), (1, "primary", Some("plus")));
}

#[test]
fn a_limit_records_its_reset_in_the_stored_meta_and_the_list() {
    let h = limited(Some(5_000_000));
    let stop = h.stop().expect("the stop is recorded");
    assert_eq!((stop.resets_at, stop.turn.as_deref(), stop.resume, stop.snooze), (Some(5_000_000), Some("turn-1"), false, false));
    assert_eq!(h.stored.as_ref().and_then(|m| m.usage_limit()), Some(stop.clone()));
    assert_eq!(h.engine.thread("t").unwrap().summary().usage_limit, Some(stop));
    let record = &h.engine.thread("t").unwrap().record;
    assert_eq!(record.meta.status, ThreadStatus::Error);
    assert!(record.activities.iter().any(|a| a.kind == ActivityKind::Error && a.title == "Codex usage limit reached."));
    assert!(h.engine.limits(ProviderId::Codex).is_some_and(|l| l.reached));
}

#[test]
fn resume_at_reset_sends_continue_once_the_reset_passes() {
    let mut h = limited(Some(5_000_000));
    h.command(Command::LimitRecovery { thread: "t".into(), resume: Some(true), snooze: None });
    assert!(h.stop().is_some_and(|s| s.resume));
    // Not yet.
    h.at(4_999_999);
    h.command(Command::LimitReset { thread: "t".into() });
    assert!(h.run_effects().is_empty());
    h.at(5_000_001);
    h.command(Command::LimitReset { thread: "t".into() });
    let sent = h.run_effects();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].starts_with(RESUME_TEXT), "{sent:?}");
    assert_eq!(h.stop(), None);
    let messages = &h.engine.thread("t").unwrap().record.messages;
    assert_eq!(messages.last().map(|m| m.text.as_str()), Some(RESUME_TEXT));
    // A second delivery does nothing.
    h.command(Command::LimitReset { thread: "t".into() });
    assert!(h.run_effects().is_empty());
}

#[test]
fn a_stored_schedule_resumes_after_a_restart_whose_reset_already_passed() {
    let h = limited(Some(5_000_000));
    let mut armed = h;
    armed.command(Command::LimitRecovery { thread: "t".into(), resume: Some(true), snooze: None });
    let mut record = armed.engine.snapshot("t").unwrap();
    record.meta = armed.stored.clone().unwrap();
    // The app restarts after the reset: the stored chat comes back and the timer fires.
    let mut h = H::new();
    h.at(6_000_000);
    h.command(Command::Insert(Box::new(record)));
    assert!(h.engine.thread("t").unwrap().summary().usage_limit.is_some_and(|s| s.due(6_000_000)));
    h.command(Command::LimitReset { thread: "t".into() });
    let sent = h.run_effects();
    assert!(sent.first().is_some_and(|t| t.starts_with(RESUME_TEXT)), "{sent:?}");
}

#[test]
fn snooze_settles_until_reset_and_the_reset_wakes_it() {
    let mut h = limited(Some(5_000_000));
    h.command(Command::LimitRecovery { thread: "t".into(), resume: None, snooze: Some(true) });
    let meta = &h.engine.thread("t").unwrap().record.meta;
    assert_eq!(meta.lifecycle.settled, Some(Settled::Settled));
    assert!(meta.usage_limit().is_some_and(|s| s.snooze && !s.resume));
    h.at(5_000_001);
    h.command(Command::LimitReset { thread: "t".into() });
    let meta = &h.engine.thread("t").unwrap().record.meta;
    assert_eq!(meta.lifecycle.settled, Some(Settled::Active));
    assert_eq!(meta.usage_limit(), None);
    // Snoozed only: nothing is sent.
    assert!(h.run_effects().is_empty());
}

#[test]
fn unknown_or_stale_resets_cant_be_scheduled_and_a_send_clears_the_stop() {
    let mut h = limited(None);
    h.command(Command::LimitRecovery { thread: "t".into(), resume: Some(true), snooze: None });
    assert!(h.error.is_some());
    assert!(h.stop().is_some_and(|s| !s.resume));
    // A reset already past when the turn failed (T3: no retry loop).
    let mut h = limited(Some(999_000));
    h.command(Command::LimitRecovery { thread: "t".into(), resume: Some(true), snooze: None });
    assert!(h.error.is_some());
    // Sending by hand ends the stop.
    let mut h = limited(Some(5_000_000));
    h.send("Try again");
    assert_eq!(h.stop(), None);
}

#[test]
fn a_repeated_limit_keeps_its_choices_and_a_finished_reply_clears_it() {
    let mut h = H::new();
    h.command(Command::Create { id: "t".into(), settings: SettingsPatch::default() });
    h.send("Hi");
    h.ingest(vec![
        RuntimeEvent::TurnStarted { turn: "turn-1".into() },
        RuntimeEvent::LimitReached { resets_at: None, message: "Claude usage limit reached.".into() },
    ]);
    h.ingest(vec![RuntimeEvent::LimitReached { resets_at: Some(7_000_000), message: "again".into() }]);
    let stop = h.stop().unwrap();
    assert_eq!(stop.resets_at, Some(7_000_000));
    assert_eq!(h.engine.thread("t").unwrap().record.activities.iter().filter(|a| a.kind == ActivityKind::Error).count(), 1);
    // Overage let the reply finish after all.
    h.ingest(vec![RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Completed, error: None, anchor: None }]);
    assert_eq!(h.stop(), None);
}
