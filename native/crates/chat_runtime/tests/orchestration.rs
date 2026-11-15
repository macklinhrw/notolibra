//! Subagents and background work end to end, against `fake-claude` and
//! `fake-codex` (T3 Code's orchestration): a Claude Task agent's lifecycle
//! and its own chat; a background command the reply ends with, Claude
//! replying by itself when it finishes, and `stop_task`; a Codex collab
//! agent whose thread becomes its chat.

mod common;

use chat_model::*;
use chat_runtime::ChatService;
use common::*;
use std::sync::Arc;

const CLAUDE: &str = "0c4e0000-0000-4000-8000-0000000000c1";
const CLAUDE_STOP: &str = "0c4e0000-0000-4000-8000-0000000000c2";
const CODEX: &str = "0c4e0000-0000-4000-8000-0000000000c3";

fn chat(service: &mut ChatService, id: &str, provider: ProviderId, model: &str) {
    command(
        service,
        Command::Create {
            id: id.into(),
            settings: SettingsPatch { provider: Some(provider), model: Some(Some(model.into())), ..Default::default() },
        },
    );
}

fn agents(service: &ChatService, id: &str) -> Vec<Subagent> {
    record(service, id).meta.subagents.clone()
}

#[test]
fn subagents_get_chats_and_background_work_keeps_the_chat_waiting() {
    let root = temp("orchestration");
    let vault = root.join("Vault");
    std::fs::create_dir_all(&vault).unwrap();
    use_fakes(&root);
    let log = root.join("claude.jsonl");
    let mut service = ChatService::open(&vault, &root.join("support"), Arc::new(|| {})).unwrap();
    chat(&mut service, CLAUDE, ProviderId::Claude, "claude-opus-5-5");

    // A Task subagent: its record, then its own chat with its prompt, words and tools.
    send_to(&mut service, CLAUDE, "u1", "SUBAGENT please");
    wait(&mut service, "the agent starts", |s| agents(s, CLAUDE).first().is_some_and(|a| a.status == SubagentStatus::Running));
    let running = agents(&service, CLAUDE)[0].clone();
    assert_eq!((running.title.as_str(), running.agent_type.as_deref()), ("Find garden sources", Some("general-purpose")));
    wait(&mut service, "its progress", |s| agents(s, CLAUDE)[0].progress.as_deref() == Some("Reading Welcome.md"));
    wait(&mut service, "the reply", |s| {
        idle_with(s, CLAUDE, 1) && replies(s, CLAUDE).last().is_some_and(|r| r == "The subagent found three sources.")
    });
    let agent = agents(&service, CLAUDE)[0].clone();
    assert_eq!(
        (agent.status, agent.result.as_deref(), agent.tool_uses),
        (SubagentStatus::Completed, Some("Found three sources."), Some(2)),
        "{agent:?}"
    );
    let child = agent.child.clone().expect("the agent's chat");
    let messages: Vec<String> = record(&service, &child).messages.iter().map(|m| m.text.clone()).collect();
    assert_eq!(
        messages,
        [
            "Find three sources about gardening in the vault.",
            "I’ll look through the garden notes.",
            "Found three sources: Garden.md, Welcome.md and the Ideas folder."
        ],
        "its conversation"
    );
    assert!(
        record(&service, &child).activities.iter().any(|a| a.title.starts_with("Read") && a.status == ActivityStatus::Completed),
        "its tools"
    );
    assert!(replies(&service, CLAUDE).iter().all(|r| !r.contains("look through")), "the parent shows only its own words");
    let initialize = log_of(&log).into_iter().find(|e| e["type"] == "control" && e["subtype"] == "initialize").unwrap();
    assert_eq!(
        (initialize["request"]["agentProgressSummaries"].clone(), initialize["request"]["perTaskStopAffordance"].clone()),
        (serde_json::json!(true), serde_json::json!(true))
    );

    // A background command: the reply ends while it runs; the chat waits on it; Claude goes on by itself.
    send_to(&mut service, CLAUDE, "u2", "BACKGROUND tests");
    wait(&mut service, "the reply that leaves work running", |s| idle_with(s, CLAUDE, 2) && service_background(s, CLAUDE) == 1);
    let summary = service.engine().thread(CLAUDE).unwrap().summary();
    assert_eq!((summary.background, summary.status), (1, ThreadStatus::Idle), "Waiting: idle with work running");
    wait(&mut service, "Claude's own reply", |s| {
        idle_with(s, CLAUDE, 3) && replies(s, CLAUDE).last().is_some_and(|r| r == "The tests passed.")
    });
    assert_eq!(service_background(&service, CLAUDE), 0);

    // Stop: each background task is stopped by id.
    chat(&mut service, CLAUDE_STOP, ProviderId::Claude, "claude-opus-5-5");
    send_to(&mut service, CLAUDE_STOP, "u1", "BACKGROUND again");
    wait(&mut service, "work running", |s| idle_with(s, CLAUDE_STOP, 1) && service_background(s, CLAUDE_STOP) == 1);
    command(&mut service, Command::StopBackground { thread: CLAUDE_STOP.into() });
    wait(&mut service, "the stop", |s| service_background(s, CLAUDE_STOP) == 0);
    assert!(log_of(&log).iter().any(|e| e["type"] == "control" && e["subtype"] == "stop_task"), "stop_task sent");
    std::thread::sleep(std::time::Duration::from_millis(600));
    service.pump();
    assert!(
        replies(&service, CLAUDE_STOP).iter().all(|r| r != "The tests passed."),
        "no reply after a stop: {:?}",
        replies(&service, CLAUDE_STOP)
    );

    // A Codex collab agent: its thread becomes its chat.
    chat(&mut service, CODEX, ProviderId::Codex, "fake-model");
    send_to(&mut service, CODEX, "u1", "SPAWN AGENT please");
    wait(&mut service, "the agent's report", |s| {
        idle_with(s, CODEX, 2) && replies(s, CODEX).last().is_some_and(|r| r == "Darwin found no broken links.")
    });
    let agent = agents(&service, CODEX)[0].clone();
    assert_eq!(
        (agent.status, agent.title.as_str(), agent.result.as_deref()),
        (SubagentStatus::Completed, "Darwin", Some("No broken links in Garden.md.")),
        "{agent:?}"
    );
    let child = agent.child.clone().expect("the agent's chat");
    let messages: Vec<String> = record(&service, &child).messages.iter().map(|m| m.text.clone()).collect();
    assert_eq!(
        messages,
        ["Check the garden notes for broken links.", "Checking the garden notes for broken links.", "No broken links in Garden.md."]
    );
    assert!(record(&service, &child).activities.iter().any(|a| a.kind == ActivityKind::Command), "its command");
    // The chat list leaves agents' chats out.
    assert!(service.summaries().iter().filter(|s| s.parent.is_some()).count() >= 2);

    service.shutdown();
}

fn service_background(service: &ChatService, id: &str) -> usize {
    service.engine().thread(id).map(|t| t.background.len()).unwrap_or(0)
}
