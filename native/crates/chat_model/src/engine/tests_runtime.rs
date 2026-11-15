//! The engine's side of the November 4, 2026 runtime fixes (T3 Code
//! 67eebaca2; docs/research/chat-t3code-parity-2026-11/engine.md): Stop's
//! deadline, requests that outlive a turn, what a dead session or a
//! cancelled call leaves, background work across restarts, orphaned turns.
//! A child of `tests`, so its harness is shared.

use super::*;

fn timer(effects: &[Effect]) -> Option<(EffectId, u64)> {
    effects.iter().find_map(|e| match e {
        Effect::Timer { id, after_ms, .. } => Some((*id, *after_ms)),
        _ => None,
    })
}

/// A chat replying in turn `turn-1`, its Stop pressed; returns the deadline's effect.
fn stopped(h: &mut Harness) -> EffectId {
    h.start("t");
    let turn = h.send("t", "u1", "SLOW");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest(
        "t",
        vec![
            RuntimeEvent::TurnStarted { turn: "turn-1".into() },
            RuntimeEvent::Delta { turn: "turn-1".into(), item: "m".into(), stream: DeltaStream::AssistantText, text: "Thinking".into() },
        ],
    );
    h.drain();
    h.command(Command::Interrupt { thread: "t".into() });
    let (id, after) = timer(&h.drain()).expect("Stop arms its deadline");
    assert_eq!(after, STOP_DEADLINE_MS);
    id
}

#[test]
fn stop_ends_a_reply_the_agent_never_stops() {
    let mut h = Harness::new();
    let deadline = stopped(&mut h);
    let generation = h.engine.session("t").unwrap();
    h.ingest("t", vec![RuntimeEvent::RequestOpened(PendingRequest::new("r1", "turn-1", ApprovalKind::Command))]);
    // Pressing Stop again doesn't arm a second deadline.
    h.command(Command::Interrupt { thread: "t".into() });
    assert!(timer(&h.drain()).is_none());
    // No turn/completed in 10 s: the chat ends the reply and its session.
    h.complete(deadline, EffectResult::Done(Ok(())));
    let record = h.record("t");
    assert_eq!(record.meta.status, ThreadStatus::Idle);
    assert_eq!(record.turns[0].state, TurnState::Interrupted);
    assert!(record.messages.iter().all(|m| !m.is_streaming()));
    assert!(record.activities.iter().any(|a| a.kind == ActivityKind::Notice && a.title.contains("didn’t stop within 10 seconds")));
    assert!(h.engine.thread("t").unwrap().approvals.is_empty());
    assert!(h.drain().iter().any(|e| matches!(e, Effect::RetireSession { generation: g, .. } if *g == generation)));
    assert_eq!(h.engine.session("t"), None);
    // The old session's late words are ignored; the next message starts a new one.
    let late = h.engine.ingest(
        "t",
        generation,
        vec![RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Completed, error: None, anchor: None }],
    );
    assert!(late.changes.is_empty());
    let turn = h.send("t", "u2", "Again");
    assert!(h.engine.session("t").is_some_and(|g| g != generation));
    h.complete(turn, EffectResult::Turn(Ok("turn-2".into())));
    assert_eq!(h.record("t").meta.status, ThreadStatus::Running);
    h.check_journal("t");
}

#[test]
fn a_reply_that_stopped_in_time_or_a_new_message_is_left_alone() {
    let mut h = Harness::new();
    let deadline = stopped(&mut h);
    h.ingest("t", vec![RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Interrupted, error: None, anchor: None }]);
    let generation = h.engine.session("t");
    h.complete(deadline, EffectResult::Done(Ok(())));
    assert_eq!(h.engine.session("t"), generation, "the session stays");
    assert!(!h.drain().iter().any(|e| matches!(e, Effect::RetireSession { .. })));
    // Stopped, ended, then a new message sent before the deadline: that reply runs on.
    let mut h = Harness::new();
    let deadline = stopped(&mut h);
    h.ingest("t", vec![RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Interrupted, error: None, anchor: None }]);
    let turn = h.send("t", "u2", "Next");
    h.complete(turn, EffectResult::Turn(Ok("turn-2".into())));
    h.complete(deadline, EffectResult::Done(Ok(())));
    assert_eq!(h.record("t").meta.status, ThreadStatus::Running);
    assert!(h.engine.session("t").is_some());
}

#[test]
fn stop_before_the_turn_started_ends_too_and_a_late_start_is_ignored() {
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "Hi");
    assert_eq!(h.record("t").meta.status, ThreadStatus::Starting);
    h.command(Command::Interrupt { thread: "t".into() });
    let (deadline, _) = timer(&h.drain()).expect("a deadline while starting");
    h.complete(deadline, EffectResult::Done(Ok(())));
    assert_eq!(h.record("t").meta.status, ThreadStatus::Idle);
    assert_eq!(h.engine.session("t"), None);
    // turn/start answers at last, from the session that was ended.
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    assert_eq!(h.record("t").meta.status, ThreadStatus::Idle);
    assert!(h.record("t").turns.is_empty());
}

#[test]
fn a_background_agents_request_outlives_the_reply() {
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "AWAY AGENT");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest(
        "t",
        vec![
            RuntimeEvent::TurnStarted { turn: "turn-1".into() },
            RuntimeEvent::RequestOpened(PendingRequest::new("agent-ask", "turn-1", ApprovalKind::Command)),
            RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Completed, error: None, anchor: None },
        ],
    );
    // The agent still waits on it: the card stays, and the chat says so.
    let state = h.engine.thread("t").unwrap();
    assert_eq!(state.approvals.len(), 1);
    assert!(state.summary().waiting);
    assert_eq!(state.record.meta.status, ThreadStatus::Idle);
}

#[test]
fn a_dead_session_leaves_no_cards_and_no_compaction_waiting() {
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "Hi");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest(
        "t",
        vec![
            RuntimeEvent::TurnStarted { turn: "turn-1".into() },
            RuntimeEvent::RequestOpened(PendingRequest::new("r1", "turn-1", ApprovalKind::Command)),
        ],
    );
    // The reply fails: its card goes with it.
    h.ingest("t", vec![RuntimeEvent::Exited { message: "Codex stopped.".into() }]);
    assert!(h.engine.thread("t").unwrap().approvals.is_empty());
    assert!(h.changes.contains(&ThreadChange::Requests("t".into())));
    // A compaction asked for whose session dies before it starts: the queue goes on.
    let turn = h.send("t", "u2", "Again");
    h.complete(turn, EffectResult::Turn(Ok("turn-2".into())));
    h.ingest(
        "t",
        vec![
            RuntimeEvent::TurnStarted { turn: "turn-2".into() },
            RuntimeEvent::TurnCompleted { turn: "turn-2".into(), state: TurnState::Completed, error: None, anchor: None },
        ],
    );
    h.command(Command::Compact { thread: "t".into() });
    assert!(h.engine.thread("t").unwrap().compacting);
    h.command(Command::Queue { thread: "t".into(), item: queued("q1", "After the compaction") });
    assert_eq!(h.record("t").meta.queued.len(), 1, "it waits behind the compaction");
    h.drain();
    h.ingest("t", vec![RuntimeEvent::Exited { message: "Codex stopped.".into() }]);
    let state = h.engine.thread("t").unwrap();
    assert!(!state.compacting);
    assert!(state.record.meta.queued.is_empty(), "the queued message went out");
    assert!(starts(&h.drain()).len() == 1, "in a new session");
    // The next reply isn't taken for a compaction.
    h.ingest("t", vec![RuntimeEvent::TurnStarted { turn: "turn-3".into() }]);
    assert_eq!(h.record("t").turns.last().unwrap().kind, None);
}

#[test]
fn a_call_cancelled_with_its_session_doesnt_leave_things_half_done() {
    // A send: the chat isn't left Starting.
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "Hi");
    h.complete(turn, EffectResult::Cancelled);
    assert_eq!(h.record("t").meta.status, ThreadStatus::Error);
    // A steer: the message goes back in the queue and on to the next reply.
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "SLOW");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest("t", vec![RuntimeEvent::TurnStarted { turn: "turn-1".into() }]);
    h.drain();
    h.command(Command::Steer { thread: "t".into(), item: queued("s1", "Also this") });
    let steer = provider_id(&h.drain(), |c| matches!(c, ProviderCall::Steer(_)));
    h.complete(steer, EffectResult::Cancelled);
    assert_eq!(h.record("t").meta.queued.iter().map(|q| q.id.as_str()).collect::<Vec<_>>(), ["s1"]);
    // A compaction: it no longer counts as under way.
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "Hi");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest(
        "t",
        vec![
            RuntimeEvent::TurnStarted { turn: "turn-1".into() },
            RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Completed, error: None, anchor: None },
        ],
    );
    h.drain();
    h.command(Command::Compact { thread: "t".into() });
    let compact = provider_id(&h.drain(), |c| matches!(c, ProviderCall::Compact));
    h.complete(compact, EffectResult::Cancelled);
    assert!(!h.engine.thread("t").unwrap().compacting);
}

#[test]
fn background_work_keeps_its_session_through_the_cap_and_restarts() {
    let mut h = Harness::new();
    claude(&mut h, "c");
    let turn = h.send("c", "u1", "AWAY AGENT");
    h.complete(turn, EffectResult::Turn(Ok("t1".into())));
    h.ingest(
        "c",
        vec![
            RuntimeEvent::TurnStarted { turn: "t1".into() },
            RuntimeEvent::Task(TaskEvent::Started {
                task: "a1".into(),
                tool_use: Some("tu1".into()),
                kind: TaskKind::Agent,
                title: "Away".into(),
                agent_type: None,
                prompt: None,
                model: None,
                background: true,
                depth: None,
            }),
            RuntimeEvent::TurnCompleted { turn: "t1".into(), state: TurnState::Completed, error: None, anchor: Some("e1".into()) },
        ],
    );
    let generation = h.engine.session("c").unwrap();
    h.drain();
    // An effort change would restart the session: not while its agent works.
    h.command(Command::Configure { thread: "c".into(), patch: SettingsPatch { effort: Some(Some("high".into())), ..Default::default() } });
    assert_eq!(h.engine.session("c"), Some(generation));
    // Nor does opening more chats than the idle cap end it.
    for id in ["x", "y", "z"] {
        h.start(id);
        let turn = h.send(id, "u1", "Hi");
        h.complete(turn, EffectResult::Turn(Ok(format!("{id}-1"))));
        h.ingest(
            id,
            vec![
                RuntimeEvent::TurnStarted { turn: format!("{id}-1") },
                RuntimeEvent::TurnCompleted { turn: format!("{id}-1"), state: TurnState::Completed, error: None, anchor: None },
            ],
        );
    }
    assert_eq!(h.engine.session("c"), Some(generation));
    assert!(!h.drain().iter().any(|e| matches!(e, Effect::RetireSession { thread, .. } if thread == "c")));
    // A session that is ended ends its agents in the record too.
    h.engine.retire("c");
    let agent = &h.record("c").meta.subagents[0];
    assert_eq!(agent.status, SubagentStatus::Stopped);
}

#[test]
fn a_turn_left_running_ends_when_a_later_one_does() {
    let mut h = Harness::new();
    claude(&mut h, "c");
    let turn = h.send("c", "u1", "Hi");
    // A reply Claude started by itself as you sent, then yours, which ends first.
    h.ingest("c", vec![RuntimeEvent::TurnStarted { turn: "wake".into() }, RuntimeEvent::TurnStarted { turn: "t1".into() }]);
    h.complete(turn, EffectResult::Turn(Ok("t1".into())));
    h.ingest("c", vec![RuntimeEvent::TurnCompleted { turn: "t1".into(), state: TurnState::Completed, error: None, anchor: None }]);
    let record = h.record("c");
    assert_eq!(record.meta.status, ThreadStatus::Idle, "not Working forever");
    assert_eq!(record.turns.iter().find(|t| t.id == "wake").unwrap().state, TurnState::Interrupted);
    h.check_journal("c");
}

#[test]
fn a_retry_notice_ends_with_its_turn() {
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "Hi");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest(
        "t",
        vec![
            RuntimeEvent::TurnStarted { turn: "turn-1".into() },
            RuntimeEvent::Error { message: "stream disconnected".into(), will_retry: true },
        ],
    );
    let notice = h.record("t").activities.iter().find(|a| a.id == "retry:turn-1").cloned().unwrap();
    assert_eq!((notice.status, notice.turn_id.as_deref()), (ActivityStatus::Running, Some("turn-1")));
    h.ingest("t", vec![RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Completed, error: None, anchor: None }]);
    assert_eq!(h.record("t").activities.iter().find(|a| a.id == "retry:turn-1").unwrap().status, ActivityStatus::Completed);
}

#[test]
fn a_turn_that_had_already_ended_doesnt_leave_the_chat_starting() {
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "Hi");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest(
        "t",
        vec![
            RuntimeEvent::TurnStarted { turn: "turn-1".into() },
            RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Completed, error: None, anchor: None },
        ],
    );
    // Codex answers the next turn/start with the earlier run's turn.
    let turn = h.send("t", "u2", "Next");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    let record = h.record("t");
    assert_eq!(record.meta.status, ThreadStatus::Error);
    assert!(record.meta.error.as_deref().is_some_and(|e| e.contains("already finished")));
}

#[test]
fn a_turn_carries_the_message_id_as_its_client_id() {
    let mut h = Harness::new();
    h.start("t");
    h.command(Command::Send { thread: "t".into(), client_id: "u1".into(), text: "Hi".into(), context: Vec::new(), workspace: None });
    assert_eq!(sent_turn(&h.drain()).client_id.as_deref(), Some("u1"));
}

#[test]
fn a_resume_days_after_the_reset_doesnt_send() {
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "Hi");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest("t", vec![RuntimeEvent::TurnStarted { turn: "turn-1".into() }]);
    // The fake clock is near 1,000,000 ms: a reset two days before it.
    let long_ago = 1_000_000 - 2 * crate::limits::MAX_OVERDUE_RESUME_MS;
    h.ingest(
        "t",
        vec![
            RuntimeEvent::LimitReached { resets_at: Some(long_ago), message: "Limit".into() },
            RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Failed, error: Some("Limit".into()), anchor: None },
        ],
    );
    let mut stop = h.record("t").meta.usage_limit().unwrap();
    stop.resume = true;
    h.engine.threads.get_mut("t").unwrap().record.meta.set_usage_limit(Some(stop));
    h.drain();
    h.command(Command::LimitReset { thread: "t".into() });
    assert!(calls(&h.drain()).is_empty(), "no “Continue where you left off.” days later");
    assert!(h.record("t").meta.usage_limit().is_none(), "the schedule is over");
}

fn question(id: &str) -> PendingRequest {
    let mut request = PendingRequest::new(id, "turn-1", ApprovalKind::Question);
    request.questions = Some(vec![ChatQuestion {
        id: "tone".into(),
        header: "Tone".into(),
        question: "Which tone?".into(),
        options: Vec::new(),
        multi_select: false,
        other: true,
        secret: None,
    }]);
    request
}

#[test]
fn a_question_outlives_a_restart_and_is_answered_by_message() {
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "ASK ME");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest("t", vec![RuntimeEvent::TurnStarted { turn: "turn-1".into() }, RuntimeEvent::RequestOpened(question("q1"))]);
    // Stored with the chat, as the journal has it.
    assert_eq!(h.stored["t"].meta.pending_questions().len(), 1);
    // The app quits mid-question; the chat loads back with its card.
    let stored = h.stored["t"].clone();
    let mut h = Harness::new();
    h.command(Command::Insert(Box::new(stored)));
    let state = h.engine.thread("t").unwrap();
    assert_eq!(state.approvals.len(), 1);
    assert!(state.summary().waiting);
    h.drain();
    // Answering sends the answers as the next message, not to a request that is gone.
    let answers = QuestionAnswers::from([("tone".into(), vec!["Formal".into()])]);
    h.command(Command::Respond { thread: "t".into(), request: "q1".into(), decision: ApprovalDecision::Accept, answers: Some(answers) });
    let effects = h.drain();
    assert!(!calls(&effects).iter().any(|c| matches!(c, ProviderCall::Respond { .. })));
    assert!(sent_turn(&effects).text.contains("Which tone?\nFormal"));
    let record = h.record("t");
    assert_eq!(record.messages.last().unwrap().id, "async-answer:q1");
    assert!(record.meta.pending_questions().is_empty());
    assert!(h.engine.thread("t").unwrap().approvals.is_empty());
}

#[test]
fn a_session_that_ends_keeps_its_questions_but_not_its_approvals() {
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "ASK ME");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest(
        "t",
        vec![
            RuntimeEvent::TurnStarted { turn: "turn-1".into() },
            RuntimeEvent::RequestOpened(question("q1")),
            RuntimeEvent::RequestOpened(PendingRequest::new("a1", "turn-1", ApprovalKind::Command)),
            RuntimeEvent::Exited { message: "Codex stopped.".into() },
        ],
    );
    let state = h.engine.thread("t").unwrap();
    assert_eq!(state.approvals.iter().map(|a| a.request_id.as_str()).collect::<Vec<_>>(), ["q1"]);
    // Dismissed, it just goes.
    h.drain();
    h.command(Command::Respond { thread: "t".into(), request: "q1".into(), decision: ApprovalDecision::Decline, answers: None });
    assert!(calls(&h.drain()).is_empty());
    assert!(h.engine.thread("t").unwrap().approvals.is_empty());
    assert!(h.record("t").meta.pending_questions().is_empty());
}

/// A Codex chat whose reply started agent `a1` and ended.
fn codex_with_agent(h: &mut Harness, ended: TurnState) {
    h.start("t");
    let turn = h.send("t", "u1", "LATE AGENT");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest(
        "t",
        vec![
            RuntimeEvent::TurnStarted { turn: "turn-1".into() },
            RuntimeEvent::Task(TaskEvent::Started {
                task: "a1".into(),
                tool_use: None,
                kind: TaskKind::Agent,
                title: "Darwin".into(),
                agent_type: None,
                prompt: Some("Check links".into()),
                model: None,
                background: true,
                depth: Some(1),
            }),
            RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: ended, error: None, anchor: None },
        ],
    );
    h.drain();
}

#[test]
fn a_codex_agent_that_finishes_after_the_reply_wakes_its_chat() {
    let mut h = Harness::new();
    codex_with_agent(&mut h, TurnState::Completed);
    h.ingest(
        "t",
        vec![RuntimeEvent::Task(TaskEvent::Finished {
            task: "a1".into(),
            status: SubagentStatus::Completed,
            summary: Some("No broken links.".into()),
            tool_uses: None,
            tokens: None,
        })],
    );
    let text = sent_turn(&h.drain()).text;
    assert!(text.contains("Subagent completed: Darwin (a1)\n\nResult:\nNo broken links."), "{text}");
    // Once only.
    h.ingest(
        "t",
        vec![RuntimeEvent::Task(TaskEvent::Updated {
            task: "a1".into(),
            status: Some(SubagentStatus::Completed),
            background: None,
            title: None,
        })],
    );
    assert!(!calls(&h.drain()).iter().any(|c| matches!(c, ProviderCall::SendTurn(_))));
    // Not after you stopped the reply.
    let mut h = Harness::new();
    codex_with_agent(&mut h, TurnState::Interrupted);
    h.ingest(
        "t",
        vec![RuntimeEvent::Task(TaskEvent::Finished {
            task: "a1".into(),
            status: SubagentStatus::Completed,
            summary: Some("Done.".into()),
            tool_uses: None,
            tokens: None,
        })],
    );
    assert!(!calls(&h.drain()).iter().any(|c| matches!(c, ProviderCall::SendTurn(_))));
}

#[test]
fn goal_commands_go_to_codex_and_claude_keeps_its_own() {
    let mut h = Harness::new();
    h.start("t");
    // Setting a goal is a message and a turn; the call is the goal's.
    h.command(Command::Send {
        thread: "t".into(),
        client_id: "g1".into(),
        text: "/goal tests pass".into(),
        context: Vec::new(),
        workspace: None,
    });
    let effects = h.drain();
    assert!(
        calls(&effects)
            .iter()
            .any(|c| matches!(c, ProviderCall::Goal { call: crate::goals::GoalCall::Set(o), input: Some(_) } if o == "tests pass"))
    );
    assert_eq!(h.record("t").messages.last().unwrap().text, "/goal tests pass");
    // Resume with no goal known: a notice, nothing sent.
    let mut h = Harness::new();
    h.start("t");
    h.command(Command::Send {
        thread: "t".into(),
        client_id: "g2".into(),
        text: "/goal resume".into(),
        context: Vec::new(),
        workspace: None,
    });
    assert!(calls(&h.drain()).is_empty());
    assert!(h.record("t").messages.is_empty());
    assert!(h.record("t").activities.iter().any(|a| a.title == "No goal is set."));
    // Too long for Codex.
    h.command(Command::Send {
        thread: "t".into(),
        client_id: "g3".into(),
        text: format!("/goal {}", "x".repeat(4001)),
        context: Vec::new(),
        workspace: None,
    });
    assert!(h.error.as_deref().is_some_and(|e| e.contains("4000")));
    // Claude: an ordinary message.
    let mut h = Harness::new();
    claude(&mut h, "c");
    h.command(Command::Send {
        thread: "c".into(),
        client_id: "g4".into(),
        text: "/goal tests pass".into(),
        context: Vec::new(),
        workspace: None,
    });
    assert!(calls(&h.drain()).iter().any(|c| matches!(c, ProviderCall::SendTurn(_))));
    // Codex's reports keep the chat's goal.
    let mut h = Harness::new();
    h.start("t");
    h.send("t", "u1", "Hi");
    let goal = crate::goals::ThreadGoal {
        objective: "tests pass".into(),
        status: crate::goals::GoalStatus::Active,
        tokens_used: 0,
        token_budget: None,
        time_used_seconds: 0,
    };
    h.ingest("t", vec![RuntimeEvent::Goal(Some(goal.clone()))]);
    assert_eq!(h.engine.thread("t").unwrap().goal, Some(goal));
    h.ingest("t", vec![RuntimeEvent::Goal(None)]);
    assert_eq!(h.engine.thread("t").unwrap().goal, None);
}

#[test]
fn restarting_a_session_waits_for_the_reply_then_ends_it() {
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "Hi");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.command(Command::RestartSession { thread: "t".into() });
    assert!(h.error.as_deref().is_some_and(|e| e.contains("still replying")));
    h.ingest(
        "t",
        vec![
            RuntimeEvent::TurnStarted { turn: "turn-1".into() },
            RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Completed, error: None, anchor: None },
        ],
    );
    let generation = h.engine.session("t").unwrap();
    h.command(Command::RestartSession { thread: "t".into() });
    assert!(h.drain().iter().any(|e| matches!(e, Effect::RetireSession { generation: g, .. } if *g == generation)));
    assert_eq!(h.engine.session("t"), None);
    assert!(h.record("t").activities.iter().any(|a| a.title.contains("session was ended")));
}

// ---- wave 4: steering's edge cases and the features together ----

/// A Codex chat replying in `turn-1`, a steer sent into it; returns the steer's effect.
fn steering(h: &mut Harness) -> EffectId {
    h.start("t");
    let turn = h.send("t", "u1", "SLOW");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest("t", vec![RuntimeEvent::TurnStarted { turn: "turn-1".into() }]);
    h.drain();
    h.command(Command::Steer { thread: "t".into(), item: queued("s1", "Also this") });
    provider_id(&h.drain(), |c| matches!(c, ProviderCall::Steer(_)))
}

#[test]
fn a_steer_the_reply_missed_goes_next_unless_you_stopped_it() {
    // The reply finished first: the steer is the next message.
    let mut h = Harness::new();
    let steer = steering(&mut h);
    h.ingest("t", vec![RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Completed, error: None, anchor: None }]);
    h.complete(steer, EffectResult::Steered(Ok(false)));
    assert_eq!(h.record("t").messages.last().unwrap().id, "s1");
    assert!(sent_turn(&h.drain()).text.contains("Also this"));
    // Stopped while the steer was out: it waits in the composer, nothing is sent.
    let mut h = Harness::new();
    let steer = steering(&mut h);
    h.command(Command::Interrupt { thread: "t".into() });
    h.ingest("t", vec![RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Interrupted, error: None, anchor: None }]);
    h.drain();
    h.complete(steer, EffectResult::Steered(Ok(false)));
    assert!(!calls(&h.drain()).iter().any(|c| matches!(c, ProviderCall::SendTurn(_))));
    let state = h.engine.thread("t").unwrap();
    assert!(state.held && state.record.meta.queued.iter().any(|q| q.id == "s1"));
    // …and when Stop's deadline ended the session before the steer was answered.
    let mut h = Harness::new();
    let steer = steering(&mut h);
    h.command(Command::Interrupt { thread: "t".into() });
    let (deadline, _) = timer(&h.drain()).unwrap();
    h.complete(deadline, EffectResult::Done(Ok(())));
    h.drain();
    h.complete(steer, EffectResult::Cancelled);
    assert!(!calls(&h.drain()).iter().any(|c| matches!(c, ProviderCall::SendTurn(_))));
    assert!(h.engine.thread("t").unwrap().held);
}

#[test]
fn a_steer_the_agent_refuses_waits_for_the_reply_then_goes() {
    let mut h = Harness::new();
    let steer = steering(&mut h);
    h.complete(steer, EffectResult::Steered(Err("Codex refused the input.".into())));
    assert_eq!(h.error.as_deref(), Some("Codex refused the input."));
    // Queued behind the reply still running…
    assert!(calls(&h.drain()).is_empty());
    assert_eq!(h.record("t").meta.queued.first().map(|q| q.id.as_str()), Some("s1"));
    // …and sent when it ends.
    h.ingest("t", vec![RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Completed, error: None, anchor: None }]);
    assert!(sent_turn(&h.drain()).text.contains("Also this"));
}

#[test]
fn a_steer_during_a_compaction_stops_it_and_goes_next() {
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "Hi");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest(
        "t",
        vec![
            RuntimeEvent::TurnStarted { turn: "turn-1".into() },
            RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Completed, error: None, anchor: None },
        ],
    );
    h.command(Command::Compact { thread: "t".into() });
    h.ingest("t", vec![RuntimeEvent::TurnStarted { turn: "compact-1".into() }]);
    h.drain();
    h.command(Command::Steer { thread: "t".into(), item: queued("s1", "Never mind") });
    let effects = h.drain();
    assert!(calls(&effects).iter().any(|c| matches!(c, ProviderCall::Interrupt)), "the compaction stops");
    assert!(timer(&effects).is_some(), "with Stop's deadline");
    h.ingest("t", vec![RuntimeEvent::TurnCompleted { turn: "compact-1".into(), state: TurnState::Interrupted, error: None, anchor: None }]);
    assert!(sent_turn(&h.drain()).text.contains("Never mind"));
}

#[test]
fn stop_while_starting_asks_again_once_the_turn_has_an_id() {
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "Hi");
    h.command(Command::Interrupt { thread: "t".into() });
    h.drain();
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    assert!(calls(&h.drain()).iter().any(|c| matches!(c, ProviderCall::Interrupt)));
}

#[test]
fn a_failed_stop_says_what_failed_and_an_exit_lets_go_of_the_session() {
    let mut h = Harness::new();
    let _ = steering(&mut h);
    h.command(Command::Interrupt { thread: "t".into() });
    let stop = provider_id(&h.drain(), |c| matches!(c, ProviderCall::Interrupt));
    h.complete(stop, EffectResult::Done(Err("Claude Code didn't answer interrupt in time.".into())));
    assert_eq!(h.error.as_deref(), Some("Couldn’t stop the reply: Claude Code didn't answer interrupt in time."));
    let generation = h.engine.session("t").unwrap();
    h.ingest("t", vec![RuntimeEvent::Exited { message: "Codex stopped.".into() }]);
    assert!(h.drain().iter().any(|e| matches!(e, Effect::RetireSession { generation: g, .. } if *g == generation)));
}

#[test]
fn a_held_queue_lets_messages_nobody_reviews_go_once_a_reply_completes() {
    let mut h = Harness::new();
    h.start("t");
    let turn = h.send("t", "u1", "SLOW");
    h.complete(turn, EffectResult::Turn(Ok("turn-1".into())));
    h.ingest("t", vec![RuntimeEvent::TurnStarted { turn: "turn-1".into() }]);
    h.command(Command::Queue { thread: "t".into(), item: queued("q1", "Mine, for later") });
    h.command(Command::Queue { thread: "t".into(), item: queued("wake:child:t9", "The chat you started ended") });
    h.command(Command::Interrupt { thread: "t".into() });
    h.ingest("t", vec![RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Interrupted, error: None, anchor: None }]);
    assert!(h.engine.thread("t").unwrap().held);
    h.drain();
    // You send something else; when that reply completes, the agent's wake goes, yours stays.
    let turn = h.send("t", "u2", "Something else");
    h.complete(turn, EffectResult::Turn(Ok("turn-2".into())));
    h.drain();
    h.ingest(
        "t",
        vec![
            RuntimeEvent::TurnStarted { turn: "turn-2".into() },
            RuntimeEvent::TurnCompleted { turn: "turn-2".into(), state: TurnState::Completed, error: None, anchor: None },
        ],
    );
    assert!(sent_turn(&h.drain()).text.contains("The chat you started ended"));
    let state = h.engine.thread("t").unwrap();
    assert_eq!(state.record.meta.queued.iter().map(|q| q.id.as_str()).collect::<Vec<_>>(), ["q1"]);
    assert!(state.held);
}

#[test]
fn stops_deadline_clears_a_stored_question_with_its_session() {
    let mut h = Harness::new();
    let deadline = stopped(&mut h);
    h.ingest("t", vec![RuntimeEvent::RequestOpened(question("q1"))]);
    assert_eq!(h.record("t").meta.pending_questions().len(), 1);
    h.complete(deadline, EffectResult::Done(Ok(())));
    assert!(h.engine.thread("t").unwrap().approvals.is_empty());
    assert!(h.record("t").meta.pending_questions().is_empty(), "not back after a restart either");
    h.check_journal("t");
}

#[test]
fn a_reply_stopped_soon_after_another_gets_its_own_deadline() {
    let mut h = Harness::new();
    let _first = stopped(&mut h);
    h.ingest("t", vec![RuntimeEvent::TurnCompleted { turn: "turn-1".into(), state: TurnState::Interrupted, error: None, anchor: None }]);
    // The next reply, stopped while the first deadline still waits.
    let turn = h.send("t", "u2", "IGNORE STOP");
    h.complete(turn, EffectResult::Turn(Ok("turn-2".into())));
    h.ingest("t", vec![RuntimeEvent::TurnStarted { turn: "turn-2".into() }]);
    h.drain();
    h.command(Command::Interrupt { thread: "t".into() });
    let (second, _) = timer(&h.drain()).expect("its own deadline");
    h.complete(second, EffectResult::Done(Ok(())));
    assert_eq!(h.record("t").turns.last().unwrap().state, TurnState::Interrupted);
    assert_eq!(h.engine.session("t"), None);
}
