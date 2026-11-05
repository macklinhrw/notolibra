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
    wait(service, "streaming", |s| record(s, thread).meta.status == ThreadStatus::Running && replies(s, thread).last().is_some_and(|r| r.contains(". . .")));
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
    let request = service.engine().thread(CODEX).unwrap().approvals.first().map(|a| a.request_id.clone()).expect("an approval card, not -32001");
    command(&mut service, Command::Respond { thread: CODEX.into(), request, decision: ApprovalDecision::Accept, answers: None });
    wait(&mut service, "the command's reply", |s| replies(s, CODEX).last().is_some_and(|r| r == "The folder contains Garden.md."));
    wait(&mut service, "idle", |s| !record(s, CODEX).meta.status.busy());

    // Codex's notices, and a retry notice that ends with its turn.
    send_to(&mut service, CODEX, "x3", "WARN ME RETRY ONCE");
    wait(&mut service, "the noticed reply", |s| idle_with(s, CODEX, 4));
    let shown = notices(&service, CODEX);
    for expected in ["The fake model is warming up.", "Codex: Unknown key in config.toml. Remove `fake_key`.", "Codex: The fake flag is deprecated.", "Codex answered this with fake-model instead of fake-large"] {
        assert!(shown.iter().any(|(title, _)| title.starts_with(expected)), "{expected} in {shown:?}");
    }
    let retry = shown.iter().find(|(title, _)| title.starts_with("Retrying: stream disconnected")).expect("a retry notice");
    assert_eq!(retry.1, ActivityStatus::Completed, "not left Retrying");

    // Stop with an agent that ignores it.
    send_to(&mut service, CODEX, "x4", "IGNORE STOP");
    stop_one_that_ignores_it(&mut service, CODEX);
    send_to(&mut service, CODEX, "x5", "Again");
    wait(&mut service, "a reply after the stop", |s| replies(s, CODEX).last().is_some_and(|r| r.starts_with("Received “Again”")) && !record(s, CODEX).meta.status.busy());

    // ---- Claude ----
    command(&mut service, Command::Create { id: CLAUDE.into(), settings: SettingsPatch { provider: Some(ProviderId::Claude), model: Some(Some("claude-opus-5-5".into())), ..Default::default() } });
    // A tool result with a lone surrogate isn't dropped; stderr that isn't
    // UTF-8, and more of it than the pipe holds, doesn't stall the reply.
    send_to(&mut service, CLAUDE, "y1", "SURROGATE NOISY STDERR API RETRY REFUSAL");
    wait(&mut service, "the reply", |s| idle_with(s, CLAUDE, 1));
    let tool = record(&service, CLAUDE).activities.iter().find(|a| a.kind == ActivityKind::Command).cloned().expect("the Bash row");
    assert_eq!(tool.output.as_deref(), Some("cut here \u{fffd}"));
    assert_eq!(tool.status, ActivityStatus::Completed);
    let shown = notices(&service, CLAUDE);
    assert!(shown.iter().any(|(title, status)| title == "Retrying: Overloaded (attempt 1 of 10) in 2 s" && *status == ActivityStatus::Completed), "{shown:?}");
    assert!(shown.iter().any(|(title, _)| title == "Switched to Sonnet 5.5 after Opus declined."), "{shown:?}");
    // Stop with an agent that ignores it.
    send_to(&mut service, CLAUDE, "y2", "IGNORE STOP");
    stop_one_that_ignores_it(&mut service, CLAUDE);

    // ---- A chat that can't be saved says so, once ----
    command(&mut service, Command::Create { id: UNSAVED.into(), settings: SettingsPatch::default() });
    send_to(&mut service, UNSAVED, "w1", "Hello");
    wait(&mut service, "the reply", |s| idle_with(s, UNSAVED, 1));
    service.flush();
    let threads = service.store().dir().join("threads");
    let journal = std::fs::read_dir(&threads).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "journal") && p.file_name().unwrap().to_string_lossy().contains(UNSAVED)).expect("its journal");
    std::fs::remove_file(&journal).unwrap();
    std::fs::create_dir(&journal).unwrap();
    let mut shown = Vec::new();
    for (i, text) in ["Two", "Three"].iter().enumerate() {
        let update = service.command(Command::Send { thread: UNSAVED.into(), client_id: format!("w{}", i + 2), text: (*text).into(), context: Vec::new(), workspace: None });
        shown.extend(update.errors);
        shown.extend(errors_until(&mut service, |s| idle_with(s, UNSAVED, i + 2)));
    }
    service.flush();
    shown.extend(service.pump().errors);
    assert_eq!(shown.iter().filter(|e| e.contains("couldn’t be saved")).count(), 1, "{shown:?}");

    // ---- Quit: no agent outlives the app (T3 5ffe04593) ----
    command(&mut service, Command::Create { id: QUIT.into(), settings: SettingsPatch { provider: Some(ProviderId::Claude), model: Some(Some("claude-opus-5-5".into())), ..Default::default() } });
    send_to(&mut service, QUIT, "z1", "OUTLIVE hello");
    wait(&mut service, "the reply", |s| idle_with(s, QUIT, 1));
    let pid = log_of(&root.join("claude.jsonl")).iter().rev().find(|e| e["type"] == "launch").and_then(|e| e["pid"].as_u64()).unwrap() as u32;
    assert!(alive(pid));
    service.shutdown();
    assert!(!alive(pid), "the agent outlived the app's quit");
}
