//! Chats an agent starts (`engine::delegation`): the parent's record
//! follows the chat; its end wakes the parent by T3's rules (a new turn when
//! idle, a steer into a running Codex reply, queued behind a Claude one, not
//! while the parent's agent waits for it, once per turn); Stop stops waited
//! chats only; deleting the parent keeps them.

use super::*;
use crate::delegation::{self, DelegatedFrom, ScheduledBy};

struct H {
    engine: ChatEngine,
    effects: Vec<Effect>,
    turns: u32,
}

fn reply(id: &str, text: &str) -> RuntimeItem {
    let mut item = RuntimeItem::new(id, None, ActivityStatus::Completed, "");
    item.text = Some(text.into());
    item
}

impl H {
    fn new() -> H {
        H { engine: ChatEngine::new(EngineConfig::new("/vault"), Box::new(SystemClock)), effects: Vec::new(), turns: 0 }
    }

    fn command(&mut self, command: Command) {
        let outcome = self.engine.command(command);
        self.effects.extend(outcome.effects);
    }

    /// Answers session starts and turn starts; returns (thread, text) sent.
    fn run(&mut self) -> Vec<(String, String, bool)> {
        let mut sent = Vec::new();
        while !self.effects.is_empty() {
            for effect in std::mem::take(&mut self.effects) {
                match effect {
                    Effect::StartSession { id, .. } => {
                        let outcome = self.engine.completed(
                            id,
                            EffectResult::Started(Ok(SessionInfo { provider_thread_id: "pt".into(), resumed: false, model: None })),
                        );
                        self.effects.extend(outcome.effects);
                    }
                    Effect::Provider { thread, call: ProviderCall::SendTurn(input), id, .. } => {
                        sent.push((thread, input.text.clone(), false));
                        self.turns += 1;
                        let outcome = self.engine.completed(id, EffectResult::Turn(Ok(format!("turn-{}", self.turns))));
                        self.effects.extend(outcome.effects);
                    }
                    Effect::Provider { thread, call: ProviderCall::Steer(input), id, .. } => {
                        sent.push((thread, input.text.clone(), true));
                        let outcome = self.engine.completed(id, EffectResult::Steered(Ok(true)));
                        self.effects.extend(outcome.effects);
                    }
                    _ => {}
                }
            }
        }
        sent
    }

    fn ingest(&mut self, thread: &str, events: Vec<RuntimeEvent>) {
        let generation = self.engine.session(thread).unwrap();
        let outcome = self.engine.ingest(thread, generation, events);
        self.effects.extend(outcome.effects);
    }

    fn chat(&mut self, id: &str, provider: ProviderId) {
        self.command(Command::Create { id: id.into(), settings: SettingsPatch { provider: Some(provider), ..Default::default() } });
    }

    fn send(&mut self, thread: &str, text: &str) -> Vec<(String, String, bool)> {
        self.command(Command::Send {
            thread: thread.into(),
            client_id: format!("u-{thread}-{text}"),
            text: text.into(),
            context: Vec::new(),
            workspace: None,
        });
        self.run()
    }

    /// A turn of `thread` runs and ends with `text`.
    fn finish(&mut self, thread: &str, text: &str) {
        let turn = self
            .engine
            .thread(thread)
            .unwrap()
            .record
            .running_turn()
            .map(|t| t.id.clone())
            .unwrap_or_else(|| format!("turn-{}", self.turns));
        self.ingest(
            thread,
            vec![
                RuntimeEvent::TurnStarted { turn: turn.clone() },
                RuntimeEvent::Item { phase: Phase::Completed, turn: turn.clone(), item: reply(&format!("r-{turn}"), text) },
                RuntimeEvent::TurnCompleted { turn, state: TurnState::Completed, error: None, anchor: None },
            ],
        );
    }

    /// The parent `p` starts chat `c` with `prompt`, in the background or waited on.
    fn delegate(&mut self, p: &str, c: &str, provider: ProviderId, background: bool) {
        self.chat(c, provider);
        let task = delegation::task_id(c);
        self.command(Command::SetOrigin {
            thread: c.into(),
            delegated: Some(Some(DelegatedFrom {
                thread: p.into(),
                task: task.clone(),
                depth: 1,
                wake: background,
                reported: None,
                delivered: None,
            })),
            scheduled: None,
        });
        self.command(Command::Delegated {
            thread: p.into(),
            agent: Box::new(Subagent {
                id: task,
                child: Some(c.into()),
                kind: TaskKind::Agent,
                title: "Research".into(),
                agent_type: Some(delegation::CHAT_AGENT.into()),
                status: SubagentStatus::Running,
                background,
                started_at: 1,
                depth: Some(1),
                ..Default::default()
            }),
        });
        self.send(c, "Find three sources");
    }

    fn settle(&mut self, c: &str) -> Vec<(String, String, bool)> {
        self.command(Command::Settle { thread: c.into() });
        self.run()
    }

    fn agent(&self, p: &str, c: &str) -> Subagent {
        self.engine.thread(p).unwrap().record.meta.subagents.iter().find(|a| a.child.as_deref() == Some(c)).cloned().unwrap()
    }
}

#[test]
fn a_background_chats_end_starts_a_turn_in_an_idle_parent_once() {
    let mut h = H::new();
    h.chat("p", ProviderId::Codex);
    h.send("p", "Start a research chat");
    h.finish("p", "Started it.");
    h.delegate("p", "c", ProviderId::Claude, true);
    assert!(h.settle("c").is_empty());
    assert_eq!(h.agent("p", "c").status, SubagentStatus::Running);
    assert_eq!(h.engine.running_chats("p"), 1);
    h.finish("c", "Three sources: A, B, C.");
    let sent = h.settle("c");
    let agent = h.agent("p", "c");
    assert_eq!((agent.status, agent.result.as_deref()), (SubagentStatus::Completed, Some("Three sources: A, B, C.")));
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].0 == "p" && !sent[0].2 && sent[0].1.contains("[completed]:\nThree sources: A, B, C."), "{sent:?}");
    let origin = h.engine.thread("c").unwrap().record.meta.delegated_from().unwrap();
    assert!(origin.reported.is_some() && origin.delivered == origin.reported);
    // Settling again changes nothing and wakes nobody.
    assert!(h.settle("c").is_empty());
    assert_eq!(h.engine.thread("p").unwrap().record.messages.iter().filter(|m| m.id.starts_with("wake:")).count(), 1);
}

#[test]
fn into_a_running_parent_the_wake_steers_codex_and_queues_behind_claude() {
    for (provider, steered) in [(ProviderId::Codex, true), (ProviderId::Claude, false)] {
        let mut h = H::new();
        h.chat("p", provider);
        h.send("p", "Start it and keep working");
        h.delegate("p", "c", ProviderId::Codex, true);
        // The parent is still replying when the chat ends.
        h.ingest("p", vec![RuntimeEvent::TurnStarted { turn: "turn-1".into() }]);
        h.finish("c", "Done.");
        let sent = h.settle("c");
        let parent = &h.engine.thread("p").unwrap().record;
        if steered {
            assert!(sent.iter().any(|(t, text, steer)| t == "p" && *steer && text.contains("Done.")), "{sent:?}");
        } else {
            assert!(sent.is_empty(), "{sent:?}");
            assert_eq!(parent.meta.queued.len(), 1);
            assert!(parent.meta.queued[0].text.contains("Done."));
        }
    }
}

#[test]
fn a_waited_chat_wakes_nobody_while_its_parent_waits_but_does_once_the_parent_stopped_waiting() {
    let mut h = H::new();
    h.chat("p", ProviderId::Codex);
    h.send("p", "Ask and wait");
    h.ingest("p", vec![RuntimeEvent::TurnStarted { turn: "turn-1".into() }]);
    h.delegate("p", "c", ProviderId::Codex, false);
    h.finish("c", "The answer.");
    assert!(h.settle("c").is_empty(), "the tool call is waiting for it");
    assert_eq!(h.agent("p", "c").status, SubagentStatus::Completed);
    // A follow-up runs it again after the parent's turn ended: its end wakes the idle parent.
    h.finish("p", "Ok.");
    h.send("c", "One more");
    h.settle("c");
    assert_eq!(h.agent("p", "c").status, SubagentStatus::Running);
    h.finish("c", "Second answer.");
    let sent = h.settle("c");
    assert!(sent.iter().any(|(t, text, _)| t == "p" && text.contains("Second answer.")), "{sent:?}");
}

#[test]
fn approvals_show_on_the_record_and_stop_stops_only_waited_chats() {
    let mut h = H::new();
    h.chat("p", ProviderId::Codex);
    h.send("p", "Two chats");
    h.delegate("p", "waited", ProviderId::Codex, false);
    h.delegate("p", "free", ProviderId::Codex, true);
    h.ingest(
        "waited",
        vec![RuntimeEvent::RequestOpened(PendingRequest {
            command: Some("rm -rf build".into()),
            ..PendingRequest::new("req-1", "turn-2", ApprovalKind::Command)
        })],
    );
    h.settle("waited");
    let agent = h.agent("p", "waited");
    assert_eq!((agent.status, agent.progress.as_deref()), (SubagentStatus::Waiting, Some("Needs your approval")));
    h.command(Command::Interrupt { thread: "p".into() });
    assert_eq!(h.agent("p", "waited").status, SubagentStatus::Stopped);
    assert_eq!(h.agent("p", "free").status, SubagentStatus::Running);
    // The stopped chat's end wakes nobody: the parent asked for it.
    h.ingest(
        "waited",
        vec![RuntimeEvent::TurnCompleted { turn: "turn-2".into(), state: TurnState::Interrupted, error: None, anchor: None }],
    );
    h.finish("p", "Stopped.");
    assert!(h.settle("waited").is_empty());
    // Stopping from the card: the chat stops, its record says so.
    h.command(Command::StopTask { thread: "p".into(), task: delegation::task_id("free") });
    assert_eq!(h.agent("p", "free").status, SubagentStatus::Stopped);
    // The parent's session ending leaves started chats alone; deleting it keeps them.
    h.command(Command::Delete { thread: "p".into() });
    assert!(h.engine.thread("free").is_some() && h.engine.thread("waited").is_some());
}

#[test]
fn origins_reach_the_list() {
    let mut h = H::new();
    h.chat("s", ProviderId::Codex);
    h.command(Command::SetOrigin {
        thread: "s".into(),
        delegated: None,
        scheduled: Some(Some(ScheduledBy { id: "sch".into(), title: "Morning plan".into() })),
    });
    h.send("s", "Plan the day");
    let summary = h.engine.thread("s").unwrap().summary();
    assert_eq!(summary.origin.and_then(|o| o.schedule).as_deref(), Some("Morning plan"));
}
