//! ChatService with Claude Code, against `fake-claude` (the CLI's
//! stream-json and control protocol, no model): the probe, prestart, a
//! reply with its thinking and anchor, our MCP server connecting, an
//! approval for this chat, a question, an elicitation, live model and
//! permission switches, Stop, a restart for a launch flag that resumes, a
//! restart of the service, a lost session, and a rejected hidden flag.

mod common;

use chat_model::*;
use chat_runtime::ChatService;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const CHAT: &str = "c1a0de00-0000-4000-8000-000000000001";

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("chat-runtime-claude-{name}-{}", std::process::id()));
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

fn send(service: &mut ChatService, client: &str, text: &str) {
    let update = service.command(Command::Send {
        thread: CHAT.into(),
        client_id: client.into(),
        text: text.into(),
        context: Vec::new(),
        workspace: None,
    });
    assert!(update.errors.is_empty(), "{:?}", update.errors);
}

fn idle(service: &ChatService, replies: usize) -> bool {
    let r = record(service, CHAT);
    !r.meta.status.busy() && r.messages.iter().filter(|m| m.role == Role::Assistant).count() >= replies
}

fn last_reply(service: &ChatService) -> String {
    record(service, CHAT).messages.iter().rev().find(|m| m.role == Role::Assistant).map(|m| m.text.clone()).unwrap_or_default()
}

fn log(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

fn of(entries: &[Value], kind: &str) -> Vec<Value> {
    entries.iter().filter(|e| e["type"] == kind).cloned().collect()
}

fn approval(service: &mut ChatService, what: &str) -> ChatApproval {
    wait(service, what, |s| !s.engine().thread(CHAT).unwrap().approvals.is_empty());
    service.engine().thread(CHAT).unwrap().approvals[0].clone()
}

fn respond(service: &mut ChatService, request: &ChatApproval, decision: ApprovalDecision, answers: Option<QuestionAnswers>) {
    let update = service.command(Command::Respond { thread: CHAT.into(), request: request.request_id.clone(), decision, answers });
    assert!(update.errors.is_empty(), "{:?}", update.errors);
}

#[test]
fn a_claude_chat_end_to_end() {
    let root = temp("e2e");
    let vault = root.join("Vault");
    std::fs::create_dir_all(vault.join("Ideas")).unwrap();
    std::fs::write(vault.join("Welcome.md"), "# Welcome\n").unwrap();
    let support = root.join("support");
    let log_file = root.join("claude.jsonl");
    common::use_fakes(&root);
    let mut service = ChatService::open(&vault, &support, Arc::new(|| {})).unwrap();

    // The probe: installed, signed in, its models folded from the CLI's list.
    service.probe();
    wait(&mut service, "the probe", |s| s.claude.state != ProviderState::Checking && s.codex.state != ProviderState::Checking);
    assert_eq!(service.claude.state, ProviderState::Ready, "{:?}", service.claude.message);
    assert_eq!(
        (service.claude.version.as_deref(), service.claude.account.as_deref()),
        (Some(chat_runtime::claude::TESTED), Some("test@example.com"))
    );
    let ids: Vec<&str> = service.claude.models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-4-5"]);
    assert!(service.claude.models[0].is_default && service.claude.models[0].fast_mode);
    let probe = of(&log(&log_file), "launch").remove(0);
    let probe_args: Vec<String> = serde_json::from_value(probe["args"].clone()).unwrap();
    assert!(probe_args.contains(&"--no-session-persistence".to_owned()), "the probe saves nothing: {probe_args:?}");

    // Prestart: the session starts before the first Send and takes it.
    service.command(Command::Create {
        id: CHAT.into(),
        settings: SettingsPatch { provider: Some(ProviderId::Claude), model: Some(Some("claude-opus-5-5".into())), ..Default::default() },
    });
    service.command(Command::Prestart { thread: CHAT.into() });
    wait(&mut service, "the prestart", |s| record(s, CHAT).meta.provider_thread_id.is_some());
    let session = record(&service, CHAT).meta.provider_thread_id.clone().unwrap();
    wait(&mut service, "our MCP server connecting", |_| !of(&log(&log_file), "mcp").is_empty());
    let mcp = of(&log(&log_file), "mcp").remove(0);
    assert_eq!((mcp["server"].as_str(), mcp["tools"].as_array().map(Vec::len)), (Some("second-brain"), Some(0)));
    let launches = of(&log(&log_file), "launch");
    let launch = launches.last().unwrap();
    assert_eq!(
        (launch["session"].as_str(), launch["model"].as_str(), launch["permissionMode"].as_str()),
        (Some(session.as_str()), Some("claude-opus-5-5[1m]"), Some("default"))
    );
    assert!(launch["append"] == true && launch["resume"].is_null());
    let init = of(&log(&log_file), "control").into_iter().filter(|c| c["subtype"] == "initialize").last().unwrap();
    assert_eq!(init["request"]["sdkMcpServers"][0], "second-brain");
    assert_eq!(init["request"]["sdkMcpServerManifests"]["second-brain"]["toolsListResult"]["tools"], serde_json::json!([]));
    assert!(service.store().ids().is_empty(), "nothing is stored before the first message");

    send(&mut service, "u1", "Hello garden");
    wait(&mut service, "a reply", |s| idle(s, 1));
    assert_eq!(last_reply(&service), "Claude received “Hello garden” on claude-opus-5-5[1m].");
    assert_eq!(of(&log(&log_file), "launch").len(), launches.len(), "no second start");
    let r = record(&service, CHAT).clone();
    let turn = r.turns.last().unwrap().clone();
    let message = of(&log(&log_file), "message").remove(0);
    assert_eq!(message["uuid"].as_str(), Some(turn.id.as_str()), "the turn's id is its message's uuid");
    assert!(turn.anchor.is_some(), "the turn records its anchor");
    assert!(
        r.activities
            .iter()
            .any(|a| a.kind == ActivityKind::Reasoning && a.title == "Thought" && a.detail.as_deref() == Some("Considering the message."))
    );
    // The meter: Claude's own count (`get_context_usage`), after the turn.
    wait(&mut service, "the context count", |s| {
        record(s, CHAT).meta.usage.as_ref().map(|u| (u.used, u.max)) == Some((30_181, Some(1_000_000)))
    });

    // An approval, allowed for this chat: the CLI gets a session rule.
    send(&mut service, "u2", "RUN BASH please");
    let request = approval(&mut service, "the approval");
    assert_eq!(
        (request.kind, request.command.as_deref(), request.reason.as_deref()),
        (ApprovalKind::Command, Some("ls Ideas 0"), Some("List the Ideas folder"))
    );
    respond(&mut service, &request, ApprovalDecision::AcceptForSession, None);
    wait(&mut service, "the approved reply", |s| idle(s, 3));
    assert_eq!(last_reply(&service), "The folder contains Garden.md.");
    let permission = of(&log(&log_file), "permission").remove(0);
    assert_eq!(permission["answer"]["behavior"], "allow");
    assert_eq!(permission["answer"]["updatedPermissions"][0]["destination"], "session");
    assert!(
        record(&service, CHAT)
            .activities
            .iter()
            .any(|a| a.kind == ActivityKind::Command && a.title == "Ran command" && a.output.as_deref() == Some("Garden.md"))
    );

    // A question, answered.
    send(&mut service, "u3", "ASK ME about tone");
    let question = approval(&mut service, "the question");
    assert_eq!(question.kind, ApprovalKind::Question);
    assert_eq!(question.questions.as_ref().unwrap()[0].options.len(), 2);
    respond(&mut service, &question, ApprovalDecision::Accept, Some([("0".to_owned(), vec!["Casual".to_owned()])].into()));
    wait(&mut service, "the answered reply", |s| idle(s, 4));
    assert!(last_reply(&service).ends_with("You chose Casual."), "{}", last_reply(&service));

    // An MCP elicitation, with the choices it accepts.
    send(&mut service, "u4", "USE APP now");
    let app = approval(&mut service, "the elicitation");
    assert_eq!((app.kind, app.app.as_deref()), (ApprovalKind::App, Some("Zen")));
    respond(&mut service, &app, ApprovalDecision::Accept, None);
    wait(&mut service, "the app reply", |s| idle(s, 5));
    assert!(last_reply(&service).ends_with("App answer: accept."), "{}", last_reply(&service));

    // Model and permissions switch live; Full access then runs without asking.
    service.command(Command::Configure {
        thread: CHAT.into(),
        patch: SettingsPatch { model: Some(Some("claude-sonnet-5-5".into())), mode: Some(RuntimeMode::FullAccess), ..Default::default() },
    });
    wait(&mut service, "the live switch", |_| of(&log(&log_file), "control").iter().any(|c| c["subtype"] == "set_model"));
    let controls = of(&log(&log_file), "control");
    assert!(controls.iter().any(|c| c["subtype"] == "set_model" && c["request"]["model"] == "claude-sonnet-5-5"));
    assert!(controls.iter().any(|c| c["subtype"] == "set_permission_mode" && c["request"]["mode"] == "bypassPermissions"));
    send(&mut service, "u5", "RUN BASH again");
    wait(&mut service, "the unasked reply", |s| idle(s, 7));
    assert!(service.engine().thread(CHAT).unwrap().approvals.is_empty());
    assert_eq!(of(&log(&log_file), "permission").last().unwrap()["permissionMode"], "bypassPermissions");
    assert_eq!(of(&log(&log_file), "launch").len(), launches.len(), "switched without a restart");

    // Stop.
    send(&mut service, "u6", "SLOW");
    wait(&mut service, "streaming", |s| last_reply(s).contains(". . . ."));
    service.command(Command::Interrupt { thread: CHAT.into() });
    wait(&mut service, "the stop", |s| !record(s, CHAT).meta.status.busy());
    assert_eq!(record(&service, CHAT).turns.last().unwrap().state, TurnState::Interrupted);

    // Effort is a launch flag: the session restarts at once with it and resumes.
    service.command(Command::Configure {
        thread: CHAT.into(),
        patch: SettingsPatch { effort: Some(Some("high".into())), ..Default::default() },
    });
    wait(&mut service, "the restart", |_| of(&log(&log_file), "launch").len() == launches.len() + 1);
    let relaunch = of(&log(&log_file), "launch").pop().unwrap();
    assert_eq!(
        (relaunch["resume"].as_str(), relaunch["effort"].as_str(), relaunch["permissionMode"].as_str()),
        (Some(session.as_str()), Some("high"), Some("bypassPermissions"))
    );
    send(&mut service, "u7", "THREAD TURNS");
    wait(&mut service, "the resumed reply", |s| idle(s, 9));
    let reply = last_reply(&service);
    assert!(
        reply.contains("Remembered: Hello garden | RUN BASH please | ASK ME about tone | USE APP now | RUN BASH again | SLOW."),
        "{reply}"
    );
    // No notice but the effort change's divider.
    assert!(!record(&service, CHAT).activities.iter().any(|a| a.kind == ActivityKind::Notice && Switch::of(a).is_none()));

    // The conversation note names Claude.
    wait(&mut service, "the note", |s| {
        record(s, CHAT)
            .meta
            .note
            .as_ref()
            .is_some_and(|n| std::fs::read_to_string(s.vault().join(&n.path)).is_ok_and(|t| t.contains("THREAD TURNS")))
    });
    let note = std::fs::read_to_string(vault.join(&record(&service, CHAT).meta.note.as_ref().unwrap().path)).unwrap();
    assert!(note.contains("## Claude · "), "{note}");

    // A restart of the service: the chat resumes its session.
    service.shutdown();
    drop(service);
    let mut service = ChatService::open(&vault, &support, Arc::new(|| {})).unwrap();
    service.load(CHAT);
    wait(&mut service, "the load", |s| s.engine().thread(CHAT).is_some());
    send(&mut service, "u8", "Again");
    wait(&mut service, "the reply after a restart", |s| idle(s, 10));
    assert_eq!(of(&log(&log_file), "launch").pop().unwrap()["resume"].as_str(), Some(session.as_str()));
    assert_eq!(record(&service, CHAT).meta.provider_thread_id.as_deref(), Some(session.as_str()));

    // The session is lost: a fresh one, with the notice.
    service.shutdown();
    drop(service);
    std::fs::remove_file(root.join("claude-sessions").join(format!("{session}.json"))).unwrap();
    let mut service = ChatService::open(&vault, &support, Arc::new(|| {})).unwrap();
    service.load(CHAT);
    wait(&mut service, "the load", |s| s.engine().thread(CHAT).is_some());
    send(&mut service, "u9", "THREAD TURNS once more");
    wait(&mut service, "the fresh reply", |s| idle(s, 11));
    let r = record(&service, CHAT);
    assert_ne!(r.meta.provider_thread_id.as_deref(), Some(session.as_str()));
    assert!(
        r.activities
            .iter()
            .any(|a| a.kind == ActivityKind::Notice && a.title.starts_with("Claude could not restore this conversation’s history"))
    );
    assert!(last_reply(&service).contains("Remembered: nothing."), "{}", last_reply(&service));

    // A hidden flag the CLI rejects: the feature degrades with a notice; the chat goes on.
    service.shutdown();
    drop(service);
    // SAFETY: no other thread reads the environment now (sessions are shut down).
    unsafe { std::env::set_var("FAKE_CLAUDE_REJECT", "--permission-prompt-tool") };
    let mut service = ChatService::open(&vault, &support, Arc::new(|| {})).unwrap();
    service.load(CHAT);
    wait(&mut service, "the load", |s| s.engine().thread(CHAT).is_some());
    send(&mut service, "u10", "Still there?");
    wait(&mut service, "the degraded reply", |s| idle(s, 12));
    unsafe { std::env::remove_var("FAKE_CLAUDE_REJECT") };
    assert!(
        record(&service, CHAT)
            .activities
            .iter()
            .any(|a| a.kind == ActivityKind::Notice && a.title.contains("can’t ask for approvals here"))
    );
    let args: Vec<String> = serde_json::from_value(of(&log(&log_file), "launch").pop().unwrap()["args"].clone()).unwrap();
    assert!(!args.contains(&"--permission-prompt-tool".to_owned()));
    service.shutdown();
}
