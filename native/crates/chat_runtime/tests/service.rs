//! ChatService against the fake Codex (the real app-server protocol, no
//! model): send, stream, an approval, Stop, the note, a restart and resume.

use chat_model::*;
use chat_runtime::ChatService;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Conversation notes find their chat by a hex id, as Electron's UUIDs are.
const CHAT: &str = "3f1c2a9e-0000-4000-8000-000000000001";

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("chat-runtime-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn wait(service: &mut ChatService, what: &str, mut done: impl FnMut(&ChatService) -> bool) {
    let started = Instant::now();
    while !done(service) {
        let update = service.pump();
        assert!(update.errors.is_empty(), "{what}: {:?}", update.errors);
        assert!(started.elapsed() < Duration::from_secs(20), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn record<'a>(service: &'a ChatService, id: &str) -> &'a ThreadRecord {
    &service.engine().thread(id).unwrap().record
}

fn send(service: &mut ChatService, thread: &str, client: &str, text: &str) {
    let update = service.command(Command::Send { thread: thread.into(), client_id: client.into(), text: text.into(), context: Vec::new(), workspace: None });
    assert!(update.errors.is_empty(), "{:?}", update.errors);
}

fn idle(service: &ChatService, thread: &str, replies: usize) -> bool {
    let r = record(service, thread);
    !r.meta.status.busy() && r.messages.iter().filter(|m| m.role == Role::Assistant).count() >= replies
}

fn log_entries(log: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(log).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

#[test]
fn a_codex_chat_end_to_end() {
    let root = temp("e2e");
    let vault = root.join("Vault");
    std::fs::create_dir_all(vault.join("Ideas")).unwrap();
    std::fs::write(vault.join("Ideas/Garden.md"), "# Garden\n").unwrap();
    let support = root.join("support");
    let log = root.join("codex.jsonl");
    // SAFETY: set before any thread of this test binary reads them.
    unsafe {
        // `CHAT_TEST_CODEX=scripts/fake-codex.mjs` runs the same scenario against the JS fake.
        let fake = std::env::var("CHAT_TEST_CODEX").unwrap_or_else(|_| env!("CARGO_BIN_EXE_fake-codex").to_owned());
        std::env::set_var("NOTOLIBRA_CODEX_PATH", fake);
        std::env::set_var("FAKE_CODEX_LOG", &log);
        // The probe checks Claude Code too: never the installed one here.
        std::env::set_var("NOTOLIBRA_CLAUDE_PATH", env!("CARGO_BIN_EXE_fake-claude"));
        std::env::set_var("FAKE_CLAUDE_HOME", root.join("claude-sessions"));
    }
    let mut service = ChatService::open(&vault, &support, Arc::new(|| {})).unwrap();
    service.probe();
    wait(&mut service, "the probe", |s| s.codex.state != ProviderState::Checking);
    assert_eq!(service.codex.state, ProviderState::Ready);
    assert_eq!(service.codex.models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["fake-model", "fake-large"]);
    assert_eq!(service.codex.version.as_deref(), Some("0.0.1"));

    service.command(Command::Create { id: CHAT.into(), settings: SettingsPatch { model: Some(Some("fake-large".into())), ..Default::default() } });
    send(&mut service, CHAT, "u1", "Hello garden");
    wait(&mut service, "a reply", |s| idle(s, CHAT, 1));
    let reply = record(&service, CHAT).messages[1].text.clone();
    assert_eq!(reply, "Received “Hello garden”.");
    let thread_id = record(&service, CHAT).meta.provider_thread_id.clone().unwrap();
    let starts = log_entries(&log);
    let turn = starts.iter().find(|e| e["method"] == "turn/start").unwrap();
    assert_eq!(turn["params"]["model"], "fake-large");
    assert_eq!(turn["params"]["approvalPolicy"], "on-request");
    assert!(turn["params"]["prompt"].as_str().unwrap().ends_with(instructions::REPLY_FORMAT));

    // An approval: the request waits until answered.
    send(&mut service, CHAT, "u2", "RUN COMMAND please");
    wait(&mut service, "the approval", |s| !s.engine().thread(CHAT).unwrap().approvals.is_empty());
    let request = service.engine().thread(CHAT).unwrap().approvals[0].clone();
    assert_eq!((request.kind, request.command.as_deref()), (ApprovalKind::Command, Some("/bin/zsh -lc 'ls Ideas'")));
    service.command(Command::Respond { thread: CHAT.into(), request: request.request_id, decision: ApprovalDecision::AcceptForSession, answers: None });
    wait(&mut service, "the approved reply", |s| idle(s, CHAT, 3));
    let r = record(&service, CHAT);
    assert_eq!(r.messages.last().unwrap().text, "The folder contains Garden.md.");
    assert!(r.activities.iter().any(|a| a.title == "Listed Ideas" && a.status == ActivityStatus::Completed));

    // Stop: a slow reply is interrupted.
    send(&mut service, CHAT, "u3", "SLOW");
    wait(&mut service, "streaming", |s| record(s, CHAT).messages.last().is_some_and(|m| m.role == Role::Assistant && m.text.contains(". . . .")));
    service.command(Command::Interrupt { thread: CHAT.into() });
    wait(&mut service, "the stop", |s| !record(s, CHAT).meta.status.busy());
    assert_eq!(record(&service, CHAT).turns.last().unwrap().state, TurnState::Interrupted);

    // The conversation note.
    wait(&mut service, "the note", |s| record(s, CHAT).meta.note.is_some());
    let note = record(&service, CHAT).meta.note.clone().unwrap();
    assert!(note.path.starts_with("Conversations/") && note.path.ends_with(" Hello garden.md"), "{}", note.path);
    wait(&mut service, "the whole note", |s| {
        let text = std::fs::read_to_string(s.vault().join(&note.path)).unwrap_or_default();
        text.contains("SLOW") && text.contains("The folder contains Garden.md.")
    });
    let text = std::fs::read_to_string(vault.join(&note.path)).unwrap();
    assert!(text.contains(&format!("chat: {CHAT}\n")) && text.contains("# Hello garden"), "{text}");
    assert!(text.contains("## You · ") && text.contains("Hello garden") && text.contains("## Codex · ") && text.contains("> - Listed Ideas"), "{text}");

    // Restart: the chat comes back from the store and resumes its Codex thread.
    service.shutdown();
    drop(service);
    let mut service = ChatService::open(&vault, &support, Arc::new(|| {})).unwrap();
    let list = service.summaries();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].title, "Hello garden");
    service.load(CHAT);
    wait(&mut service, "the load", |s| s.engine().thread(CHAT).is_some());
    assert_eq!(record(&service, CHAT).messages.len(), 7);
    send(&mut service, CHAT, "u4", "Again");
    wait(&mut service, "the resumed reply", |s| idle(s, CHAT, 5));
    let r = record(&service, CHAT);
    assert_eq!(r.meta.provider_thread_id.as_deref(), Some(thread_id.as_str()));
    assert!(!r.activities.iter().any(|a| a.kind == ActivityKind::Notice), "resumed without a notice");
    assert!(log_entries(&log).iter().any(|e| e["method"] == "thread/resume" && e["params"]["threadId"] == thread_id.as_str()));
    service.shutdown();
}

/// The installed Codex: its native binary is found behind the npm launcher
/// and answers `initialize` (no other request, no model call). Run with
/// `cargo test -p chat_runtime -- --ignored installed_codex`.
#[test]
#[ignore]
fn installed_codex_initializes() {
    let launch = chat_runtime::process::resolve_codex().expect("codex is installed");
    println!("codex: {} (notice: {:?})", launch.program.display(), launch.notice);
    let home = temp("codex-home");
    let started = Instant::now();
    let spawned = chat_runtime::process::spawn(&launch, &["app-server"], &home, &[("CODEX_HOME", home.to_str().unwrap())], chat_runtime::process::codex_stderr).unwrap();
    let process = spawned.process.clone();
    let connection = chat_runtime::transport::Connection::start(spawned.stdin, spawned.stdout, |_| {}, |_| {}, String::new);
    let result = connection
        .request("initialize", serde_json::json!({ "clientInfo": { "name": "notolibra", "version": "0" }, "capabilities": { "experimentalApi": true } }), Duration::from_secs(10))
        .unwrap();
    println!("initialize in {:.1} ms: {}", started.elapsed().as_secs_f64() * 1000., chat_runtime::codex::version_of(&result).unwrap_or_default());
    connection.close();
    process.stop(Duration::from_secs(2));
    assert!(launch.notice.is_none(), "the native binary, not the Node launcher");
}
