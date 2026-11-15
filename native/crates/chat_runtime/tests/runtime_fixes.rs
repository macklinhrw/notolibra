//! The November 4, 2026 runtime fixes against the fakes (T3 Code 67eebaca2;
//! docs/research/chat-t3code-parity-2026-11/engine.md): Stop ending a reply
//! the agent ignores, Codex settling requests itself, its notices and retry
//! notice, Claude's retry and refusal notices, a lone surrogate in a line,
//! stderr that isn't UTF-8, and agents stopped when the app quits.

mod common;

use chat_model::*;
use chat_runtime::ChatService;
use common::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

const CODEX: &str = "f1c50000-0000-4000-8000-0000000000c1";
const CLAUDE: &str = "f1c50000-0000-4000-8000-0000000000c2";
const QUIT: &str = "f1c50000-0000-4000-8000-0000000000c3";
const UNSAVED: &str = "f1c50000-0000-4000-8000-0000000000c4";
const ASKED: &str = "f1c50000-0000-4000-8000-0000000000c5";

/// Pumps until `done`, collecting the errors shown meanwhile.
fn errors_until(service: &mut ChatService, mut done: impl FnMut(&ChatService) -> bool) -> Vec<String> {
    let started = Instant::now();
    let mut errors = Vec::new();
    while !done(service) {
        errors.extend(service.pump().errors);
        assert!(started.elapsed() < Duration::from_secs(20), "timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
    errors
}

fn notices(service: &ChatService, thread: &str) -> Vec<(String, ActivityStatus)> {
    record(service, thread).activities.iter().filter(|a| a.kind == ActivityKind::Notice).map(|a| (a.title.clone(), a.status)).collect()
}

/// Stop; then, the agent ignoring it, the chat ends the reply itself within the deadline.
fn stop_one_that_ignores_it(service: &mut ChatService, thread: &str) {
    wait(service, "streaming", |s| {
        record(s, thread).meta.status == ThreadStatus::Running && replies(s, thread).last().is_some_and(|r| r.contains(". . ."))
    });
    let generation = service.engine().session(thread);
    let stopped = Instant::now();
    command(service, Command::Interrupt { thread: thread.into() });
    wait(service, "the stop's deadline", |s| !record(s, thread).meta.status.busy());
    let took = stopped.elapsed();
    assert!(took >= Duration::from_millis(STOP_DEADLINE_MS - 500) && took < Duration::from_millis(STOP_DEADLINE_MS + 5_000), "{took:?}");
    let record = record(service, thread);
    assert_eq!(record.turns.last().unwrap().state, TurnState::Interrupted);
    assert!(notices(service, thread).iter().any(|(title, _)| title.contains("didn’t stop within 10 seconds")));
    assert_ne!(service.engine().session(thread), generation, "its session was ended");
}

fn alive(pid: u32) -> bool {
    let out = std::process::Command::new("/bin/ps").args(["-o", "stat=", "-p", &pid.to_string()]).output().unwrap();
    let stat = String::from_utf8_lossy(&out.stdout);
    !stat.trim().is_empty() && !stat.trim().starts_with('Z')
}

#[test]
fn stop_deadline_settled_requests_notices_framing_and_quit() {
    let root = temp("runtime-fixes");
    let vault = root.join("Vault");
    std::fs::create_dir_all(&vault).unwrap();
    use_fakes(&root);
    // Codex's writer lock: a thread another live app server has loaded can't be resumed.
    // SAFETY: before anything starts a thread that reads the environment.
    unsafe { std::env::set_var("FAKE_CODEX_LOCKS", "1") };
    let mut service = ChatService::open(&vault, &root.join("support"), Arc::new(|| {})).unwrap();

    // ---- Codex ----
    command(&mut service, Command::Create { id: CODEX.into(), settings: SettingsPatch::default() });
    // Requests Codex settles itself leave no card and free their slot: past
    // the 32-request cap, a new approval still reaches the user (T3 13c7de296).
    send_to(&mut service, CODEX, "x1", "RESOLVE ITSELF=40");
    wait(&mut service, "the settled requests", |s| idle_with(s, CODEX, 1));
    assert_eq!(replies(&service, CODEX).last().map(String::as_str), Some("Resolved 40 requests."));
    wait(&mut service, "no cards left", |s| s.engine().thread(CODEX).unwrap().approvals.is_empty());
    send_to(&mut service, CODEX, "x2", "RUN COMMAND");
    wait(&mut service, "the approval card", |s| !s.engine().thread(CODEX).unwrap().approvals.is_empty() || idle_with(s, CODEX, 3));
    let request =
        service.engine().thread(CODEX).unwrap().approvals.first().map(|a| a.request_id.clone()).expect("an approval card, not -32001");
    command(&mut service, Command::Respond { thread: CODEX.into(), request, decision: ApprovalDecision::Accept, answers: None });
    wait(&mut service, "the command's reply", |s| replies(s, CODEX).last().is_some_and(|r| r == "The folder contains Garden.md."));
    wait(&mut service, "idle", |s| !record(s, CODEX).meta.status.busy());

    // Codex's notices, and a retry notice that ends with its turn.
    send_to(&mut service, CODEX, "x3", "WARN ME RETRY ONCE");
    wait(&mut service, "the noticed reply", |s| idle_with(s, CODEX, 4));
    let shown = notices(&service, CODEX);
    for expected in [
        "The fake model is warming up.",
        "Codex: Unknown key in config.toml. Remove `fake_key`.",
        "Codex: The fake flag is deprecated.",
        "Codex answered this with fake-model instead of fake-large",
        "Codex couldn’t start the MCP server “linear”: it needs you to sign in again.",
    ] {
        assert!(shown.iter().any(|(title, _)| title.starts_with(expected)), "{expected} in {shown:?}");
    }
    let retry = shown.iter().find(|(title, _)| title.starts_with("Retrying: stream disconnected")).expect("a retry notice");
    assert_eq!(retry.1, ActivityStatus::Completed, "not left Retrying");

    // Stop with an agent that ignores it. The ended app server takes a while
    // to exit and holds the thread until then; the thread was archived
    // meanwhile in another client: the next session waits for the old one,
    // unarchives the thread and resumes it (T3 a445272c7, 9c8942480).
    send_to(&mut service, CODEX, "x4", "IGNORE STOP SLOW EXIT");
    stop_one_that_ignores_it(&mut service, CODEX);
    let thread = record(&service, CODEX).meta.provider_thread_id.clone().unwrap();
    std::fs::write(root.join("codex-threads").join(format!("{thread}.archived")), "").unwrap();
    send_to(&mut service, CODEX, "x5", "Again");
    wait(&mut service, "a reply after the stop", |s| {
        replies(s, CODEX).last().is_some_and(|r| r.starts_with("Received “Again”")) && !record(s, CODEX).meta.status.busy()
    });
    assert_eq!(record(&service, CODEX).meta.provider_thread_id.as_deref(), Some(thread.as_str()), "the same thread, resumed");

    // A hook's stop says why; the task list is one row, updated; a generated image is a row with its file.
    send_to(&mut service, CODEX, "x6", "HOOK STOP");
    wait(&mut service, "the hook's stop", |s| !record(s, CODEX).meta.status.busy() && record(s, CODEX).turns.len() >= 6);
    assert_eq!(record(&service, CODEX).turns.last().unwrap().state, TurnState::Interrupted);
    assert!(
        notices(&service, CODEX).iter().any(|(title, _)| title == "Stopped by the stop hook (user): Tests must pass first."),
        "{:?}",
        notices(&service, CODEX)
    );
    send_to(&mut service, CODEX, "x7", "PLAN IMAGE GEN");
    wait(&mut service, "the plan's reply", |s| idle_with(s, CODEX, 7));
    let activities = record(&service, CODEX).activities.clone();
    let plans: Vec<_> = activities.iter().filter(|a| a.kind == ActivityKind::Plan).collect();
    assert_eq!(plans.len(), 1, "one row per turn");
    assert_eq!(plans[0].title, "Tasks 1/2 · Write the summary");
    assert!(plans[0].detail.as_deref().is_some_and(|d| d.contains("- [x] Read the notes")));
    let image = activities.iter().find(|a| a.title == "Generated fox.png").expect("the image row");
    let generated = root.join("codex-threads/generated_images/fox.png").to_string_lossy().into_owned();
    assert_eq!(image.paths.as_deref(), Some(&[generated][..]));
    // …and the picture in the reply, copied into the chat's image folder, where reply pictures are drawn from.
    let picture = record(&service, CODEX).messages.iter().find(|m| m.id.contains("generated-image:")).cloned().expect("the picture reply");
    let folder = service.store().images_dir(CODEX).to_string_lossy().into_owned();
    assert!(picture.text.starts_with("![A red fox in snow](<") && picture.text.contains(&folder), "{}", picture.text);
    let copied = picture.text.rsplit_once("](<").unwrap().1.trim_end_matches(">)").to_owned();
    assert!(std::path::Path::new(&copied).is_file());
    // Auto's reviewer's decisions are work rows.
    send_to(&mut service, CODEX, "x9", "AUTO REVIEW");
    wait(&mut service, "the reviewed reply", |s| {
        !record(s, CODEX).meta.status.busy() && record(s, CODEX).activities.iter().any(|a| a.id == "review:r2")
    });
    let reviews: Vec<(String, ActivityStatus)> =
        record(&service, CODEX).activities.iter().filter(|a| a.id.starts_with("review:")).map(|a| (a.title.clone(), a.status)).collect();
    assert_eq!(
        reviews,
        [
            ("Auto-review approved `ls Ideas`".to_owned(), ActivityStatus::Completed),
            ("Auto-review denied network access to example.com".to_owned(), ActivityStatus::Declined)
        ]
    );
    // A turn Codex ends at capacity is continued, shown as the same turn (T3 740de0e64).
    let turns = record(&service, CODEX).turns.len();
    send_to(&mut service, CODEX, "x10", "AT CAPACITY=1");
    wait(&mut service, "the continued reply", |s| {
        replies(s, CODEX).last().is_some_and(|r| r == "Continued after the capacity error.") && !record(s, CODEX).meta.status.busy()
    });
    let record_now = record(&service, CODEX);
    assert_eq!(record_now.turns.len(), turns + 1, "one turn");
    assert_eq!(record_now.turns.last().unwrap().state, TurnState::Completed);
    assert!(
        notices(&service, CODEX).iter().any(|(title, status)| title.starts_with("Retrying: Selected model is at capacity")
            && title.contains("(attempt 1 of 5)")
            && *status == ActivityStatus::Completed),
        "{:?}",
        notices(&service, CODEX)
    );
    // Goals: set (its first turn starts), paused, shown, cleared.
    send_to(&mut service, CODEX, "g1", "/goal all the links work");
    wait(&mut service, "the goal's first turn", |s| {
        replies(s, CODEX).last().is_some_and(|r| r.starts_with("Received “Start working toward this goal: all the links work”"))
            && !record(s, CODEX).meta.status.busy()
    });
    let goal = service.engine().thread(CODEX).unwrap().goal.clone().expect("a goal");
    assert_eq!((goal.objective.as_str(), goal.status), ("all the links work", chat_model::goals::GoalStatus::Active));
    send_to(&mut service, CODEX, "g2", "/goal pause");
    wait(&mut service, "the goal paused", |s| {
        s.engine().thread(CODEX).unwrap().goal.as_ref().is_some_and(|g| g.status == chat_model::goals::GoalStatus::Paused)
    });
    send_to(&mut service, CODEX, "g3", "/goal");
    wait(&mut service, "the goal shown", |s| notices(s, CODEX).iter().any(|(title, _)| title == "Goal paused: all the links work"));
    send_to(&mut service, CODEX, "g4", "/goal clear");
    wait(&mut service, "the goal cleared", |s| s.engine().thread(CODEX).unwrap().goal.is_none());
    assert!(
        !record(&service, CODEX).messages.iter().any(|m| m.id == "g2" || m.id == "g3" || m.id == "g4"),
        "only a goal that starts work is a message"
    );
    // Stop while a capacity continuation waits: the turn ends now, and nothing continues it.
    send_to(&mut service, CODEX, "c1", "AT CAPACITY=3");
    wait(&mut service, "the capacity retry", |s| {
        notices(s, CODEX).iter().any(|(t, st)| t.contains("(attempt 1 of 5)") && *st == ActivityStatus::Running)
    });
    let stopped = Instant::now();
    command(&mut service, Command::Interrupt { thread: CODEX.into() });
    wait(&mut service, "the stop", |s| !record(s, CODEX).meta.status.busy());
    assert!(stopped.elapsed() < Duration::from_secs(3), "{:?}", stopped.elapsed());
    assert_eq!(record(&service, CODEX).turns.last().unwrap().state, TurnState::Interrupted);
    let pause = Instant::now();
    while pause.elapsed() < Duration::from_secs(3) {
        service.pump();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        !replies(&service, CODEX).iter().any(|r| r == "Continued after the capacity error.")
            || replies(&service, CODEX).iter().filter(|r| *r == "Continued after the capacity error.").count() == 1,
        "no continuation after the stop"
    );
    assert_eq!(record(&service, CODEX).turns.last().unwrap().state, TurnState::Interrupted);
    // Stop on a goal at work pauses the goal, so Codex doesn't start its next turn (T3 cc0b86ddf).
    send_to(&mut service, CODEX, "g5", "/goal SLOW tidy the garden");
    wait(&mut service, "the goal at work", |s| {
        s.engine().thread(CODEX).unwrap().goal.as_ref().is_some_and(|g| g.status == chat_model::goals::GoalStatus::Active)
            && record(s, CODEX).meta.status == ThreadStatus::Running
    });
    command(&mut service, Command::Interrupt { thread: CODEX.into() });
    wait(&mut service, "the goal paused by Stop", |s| {
        !record(s, CODEX).meta.status.busy()
            && s.engine().thread(CODEX).unwrap().goal.as_ref().is_some_and(|g| g.status == chat_model::goals::GoalStatus::Paused)
    });
    send_to(&mut service, CODEX, "g6", "/goal clear");
    wait(&mut service, "the goal cleared", |s| s.engine().thread(CODEX).unwrap().goal.is_none());
    // Restart agent session: the next message starts a new one.
    let before = service.engine().session(CODEX);
    command(&mut service, Command::RestartSession { thread: CODEX.into() });
    assert!(service.engine().session(CODEX).is_none() && before.is_some());
    send_to(&mut service, CODEX, "x11", "After the restart");
    wait(&mut service, "a reply after the restart", |s| {
        replies(s, CODEX).last().is_some_and(|r| r.starts_with("Received “After the restart”")) && !record(s, CODEX).meta.status.busy()
    });
    // A subagent that finishes after the reply wakes the chat with its result (T3 11adcb0e2).
    send_to(&mut service, CODEX, "x8", "LATE AGENT");
    wait(&mut service, "the wake's reply", |s| {
        replies(s, CODEX).last().is_some_and(|r| r.starts_with("Received “Subagent completed: Darwin"))
            && !record(s, CODEX).meta.status.busy()
    });
    assert!(record(&service, CODEX).messages.iter().any(|m| m.role == Role::User && m.text.contains("Result:\nEvery link works.")));

    // ---- Claude ----
    command(
        &mut service,
        Command::Create {
            id: CLAUDE.into(),
            settings: SettingsPatch {
                provider: Some(ProviderId::Claude),
                model: Some(Some("claude-opus-5-5".into())),
                ..Default::default()
            },
        },
    );
    // A tool result with a lone surrogate isn't dropped; stderr that isn't
    // UTF-8, and more of it than the pipe holds, doesn't stall the reply.
    send_to(&mut service, CLAUDE, "y1", "SURROGATE NOISY STDERR API RETRY REFUSAL");
    wait(&mut service, "the reply", |s| idle_with(s, CLAUDE, 1));
    let tool = record(&service, CLAUDE).activities.iter().find(|a| a.kind == ActivityKind::Command).cloned().expect("the Bash row");
    assert_eq!(tool.output.as_deref(), Some("cut here \u{fffd}"));
    assert_eq!(tool.status, ActivityStatus::Completed);
    let shown = notices(&service, CLAUDE);
    assert!(
        shown
            .iter()
            .any(|(title, status)| title == "Retrying: Overloaded (attempt 1 of 10) in 2 s" && *status == ActivityStatus::Completed),
        "{shown:?}"
    );
    assert!(shown.iter().any(|(title, _)| title == "Switched to Sonnet 5.5 after Opus declined."), "{shown:?}");
    // A steer Claude hadn't read when you pressed Stop: it would answer it as a
    // turn of its own after the stop; that turn is stopped too (audit §2.1 #8).
    send_to(&mut service, CLAUDE, "y1b", "HOLD STEER");
    wait(&mut service, "streaming", |s| {
        record(s, CLAUDE).meta.status == ThreadStatus::Running && replies(s, CLAUDE).last().is_some_and(|r| r.contains(". . ."))
    });
    command(&mut service, Command::Steer { thread: CLAUDE.into(), item: queued("y1c", "SLOW also this") });
    wait(&mut service, "the steer sent", |s| record(s, CLAUDE).messages.iter().any(|m| m.id == "y1c"));
    let turns = record(&service, CLAUDE).turns.len();
    let stopped = Instant::now();
    command(&mut service, Command::Interrupt { thread: CLAUDE.into() });
    wait(&mut service, "both stopped", |s| {
        !record(s, CLAUDE).meta.status.busy()
            && record(s, CLAUDE).turns.len() > turns
            && record(s, CLAUDE).turns.iter().all(|t| t.state != TurnState::Running)
    });
    let pause = Instant::now();
    while pause.elapsed() < Duration::from_millis(1500) {
        service.pump();
        std::thread::sleep(Duration::from_millis(20));
    }
    let after: Vec<TurnState> = record(&service, CLAUDE).turns[turns - 1..].iter().map(|t| t.state).collect();
    assert!(after.iter().all(|s| *s == TurnState::Interrupted), "{after:?}");
    assert!(stopped.elapsed() < Duration::from_secs(8), "stopped by the driver, not the deadline: {:?}", stopped.elapsed());
    assert!(!record(&service, CLAUDE).meta.status.busy());
    // Stop with an agent that ignores it.
    send_to(&mut service, CLAUDE, "y2", "IGNORE STOP");
    stop_one_that_ignores_it(&mut service, CLAUDE);

    // ---- A chat that can't be saved says so, once ----
    command(&mut service, Command::Create { id: UNSAVED.into(), settings: SettingsPatch::default() });
    send_to(&mut service, UNSAVED, "w1", "Hello");
    wait(&mut service, "the reply", |s| idle_with(s, UNSAVED, 1));
    service.flush();
    let threads = service.store().dir().join("threads");
    let journal = std::fs::read_dir(&threads)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "journal") && p.file_name().unwrap().to_string_lossy().contains(UNSAVED))
        .expect("its journal");
    std::fs::remove_file(&journal).unwrap();
    std::fs::create_dir(&journal).unwrap();
    let mut shown = Vec::new();
    for (i, text) in ["Two", "Three"].iter().enumerate() {
        let update = service.command(Command::Send {
            thread: UNSAVED.into(),
            client_id: format!("w{}", i + 2),
            text: (*text).into(),
            context: Vec::new(),
            workspace: None,
        });
        shown.extend(update.errors);
        shown.extend(errors_until(&mut service, |s| idle_with(s, UNSAVED, i + 2)));
    }
    service.flush();
    shown.extend(service.pump().errors);
    assert_eq!(shown.iter().filter(|e| e.contains("couldn’t be saved")).count(), 1, "{shown:?}");

    // A question left waiting when the app quits (answered after the restart, below).
    command(&mut service, Command::Create { id: ASKED.into(), settings: SettingsPatch::default() });
    send_to(&mut service, ASKED, "v1", "ASK ME");
    wait(&mut service, "the question", |s| !s.engine().thread(ASKED).unwrap().approvals.is_empty());

    // ---- Quit: no agent outlives the app (T3 5ffe04593) ----
    command(
        &mut service,
        Command::Create {
            id: QUIT.into(),
            settings: SettingsPatch {
                provider: Some(ProviderId::Claude),
                model: Some(Some("claude-opus-5-5".into())),
                ..Default::default()
            },
        },
    );
    send_to(&mut service, QUIT, "z1", "OUTLIVE hello");
    wait(&mut service, "the reply", |s| idle_with(s, QUIT, 1));
    let pid =
        log_of(&root.join("claude.jsonl")).iter().rev().find(|e| e["type"] == "launch").and_then(|e| e["pid"].as_u64()).unwrap() as u32;
    assert!(alive(pid));
    service.shutdown();
    assert!(!alive(pid), "the agent outlived the app's quit");
    drop(service);

    // ---- After the restart, the question is answered by message (T3 867112cda) ----
    let mut service = ChatService::open(&vault, &root.join("support"), Arc::new(|| {})).unwrap();
    service.load(ASKED);
    wait(&mut service, "the chat loaded", |s| s.engine().thread(ASKED).is_some());
    let card = service.engine().thread(ASKED).unwrap().approvals.first().cloned().expect("the question came back");
    let answers = QuestionAnswers::from([("tone".into(), vec!["Formal".into()])]);
    command(
        &mut service,
        Command::Respond {
            thread: ASKED.into(),
            request: card.request_id.clone(),
            decision: ApprovalDecision::Accept,
            answers: Some(answers),
        },
    );
    wait(&mut service, "the answer's reply", |s| {
        replies(s, ASKED).last().is_some_and(|r| r.starts_with("Received “Which tone should the summary take?”"))
            && !record(s, ASKED).meta.status.busy()
    });
    let message = record(&service, ASKED).messages.iter().rev().find(|m| m.role == Role::User).cloned().unwrap();
    assert_eq!(
        (message.id.as_str(), message.text.as_str()),
        (format!("async-answer:{}", card.request_id).as_str(), "Which tone should the summary take?\nFormal")
    );
    assert!(service.engine().thread(ASKED).unwrap().approvals.is_empty());
    service.shutdown();
}
