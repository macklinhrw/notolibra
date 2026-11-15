//! "Edit from here" on a Claude chat, then a reply stopped after Claude
//! saved part of it: the next session resumes after that reply, not at the
//! rewind's anchor again, so Claude keeps it (T3 Code bc8d02ffd). (One
//! stopped before Claude saved anything keeps the anchor: an engine test.)

mod common;

use chat_model::*;
use chat_runtime::ChatService;
use common::*;
use std::sync::Arc;

const EDIT: &str = "c1a0de00-0000-4000-8000-0000000000b1";

fn claude_chat(service: &mut ChatService, id: &str) {
    command(
        service,
        Command::Create {
            id: id.into(),
            settings: SettingsPatch {
                provider: Some(ProviderId::Claude),
                model: Some(Some("claude-opus-5-5".into())),
                ..Default::default()
            },
        },
    );
}

fn launches(log: &std::path::Path) -> Vec<serde_json::Value> {
    log_of(log).into_iter().filter(|e| e["type"] == "launch").collect()
}

/// Two replies, then "Edit from here" on the second message.
fn rewound(service: &mut ChatService, id: &str) -> (String, String) {
    claude_chat(service, id);
    for (i, text) in ["One", "Two"].iter().enumerate() {
        send_to(service, id, &format!("{id}-{i}"), text);
        wait(service, "a reply", |s| idle_with(s, id, i + 1));
    }
    let session = record(service, id).meta.provider_thread_id.clone().unwrap();
    let anchor = record(service, id).turns[0].anchor.clone().unwrap();
    command(service, Command::Rewind { thread: id.into(), message: format!("{id}-1") });
    (session, anchor)
}

/// An effort change restarts the idle session; returns its launch.
fn restart(service: &mut ChatService, id: &str, log: &std::path::Path) -> serde_json::Value {
    let before = launches(log).len();
    command(
        service,
        Command::Configure { thread: id.into(), patch: SettingsPatch { effort: Some(Some("high".into())), ..Default::default() } },
    );
    wait(service, "the restart", |_| launches(log).len() == before + 1);
    launches(log).pop().unwrap()
}

#[test]
fn a_stopped_reply_after_edit_from_here_stays_in_claudes_memory() {
    let root = temp("claude-rewind-stop");
    let vault = root.join("Vault");
    std::fs::create_dir_all(&vault).unwrap();
    use_fakes(&root);
    let log = root.join("claude.jsonl");
    let mut service = ChatService::open(&vault, &root.join("support"), Arc::new(|| {})).unwrap();

    // Stopped after Claude saved part of the reply.
    let (session, anchor) = rewound(&mut service, EDIT);
    send_to(&mut service, EDIT, "s1", "SLOW apricot");
    wait(&mut service, "the resumed session", |_| {
        launches(&log).last().is_some_and(|l| l["resumeSessionAt"].as_str() == Some(anchor.as_str()))
    });
    wait(&mut service, "streaming", |s| replies(s, EDIT).last().is_some_and(|r| r.contains(". . .")));
    command(&mut service, Command::Interrupt { thread: EDIT.into() });
    wait(&mut service, "the stop", |s| !record(s, EDIT).meta.status.busy());
    assert_eq!(record(&service, EDIT).turns.last().unwrap().state, TurnState::Interrupted);
    assert_eq!(record(&service, EDIT).meta.start, None, "the session moved past the anchor");
    let relaunch = restart(&mut service, EDIT, &log);
    assert_eq!((relaunch["resume"].as_str(), relaunch["resumeSessionAt"].as_str()), (Some(session.as_str()), None));
    send_to(&mut service, EDIT, "s2", "THREAD TURNS");
    wait(&mut service, "the reply after the restart", |s| idle_with(s, EDIT, 3));
    let reply = replies(&service, EDIT).last().cloned().unwrap();
    assert!(reply.ends_with("Remembered: One | SLOW apricot."), "{reply}");

    service.shutdown();
}
