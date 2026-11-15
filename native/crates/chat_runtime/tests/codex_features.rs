//! Codex's agent controls against `fake-codex`: `$skills` sent as Codex
//! reads them, queued follow-ups and `turn/steer`, Stop handing the queue
//! back, `thread/compact/start` with the divider's counts, /usage from
//! `account/rateLimits/read`, "Edit from here" through `thread/revert` with
//! the note cut, and "Fork from here" through `thread/fork`.

mod common;

use chat_model::*;
use chat_runtime::{ChatService, LimitsState};
use common::*;
use std::sync::Arc;

const CHAT: &str = "c0de0000-0000-4000-8000-0000000000b1";
const EDIT: &str = "c0de0000-0000-4000-8000-0000000000b2";
const FORK: &str = "c0de0000-0000-4000-8000-0000000000b3";

#[test]
fn codex_skills_queue_steer_compact_usage_rewind_and_fork() {
    let root = temp("codex-features");
    let vault = root.join("Vault");
    std::fs::create_dir_all(&vault).unwrap();
    use_fakes(&root);
    let log = root.join("codex.jsonl");
    let mut service = ChatService::open(&vault, &root.join("support"), Arc::new(|| {})).unwrap();
    service.probe();
    wait(&mut service, "the probe", |s| s.codex.state != ProviderState::Checking);
    assert_eq!(
        service.codex.skills.iter().map(|s| (s.name.as_str(), s.display_name.as_deref())).collect::<Vec<_>>(),
        [("brain", Some("Brain"))]
    );
    command(&mut service, Command::Create { id: CHAT.into(), settings: SettingsPatch::default() });

    // Codex reads `$brain` itself: the text goes as written.
    send_to(&mut service, CHAT, "u1", "$brain the garden");
    wait(&mut service, "a reply", |s| idle_with(s, CHAT, 1));
    let turn = log_of(&log).into_iter().filter(|e| e["method"] == "turn/start").last().unwrap();
    assert!(turn["params"]["prompt"].as_str().unwrap().starts_with("$brain the garden"));

    // A follow-up steers the running turn; another goes out after it.
    send_to(&mut service, CHAT, "u2", "SLOW");
    wait(&mut service, "streaming", |s| replies(s, CHAT).last().is_some_and(|r| r.contains(". . . .")));
    command(&mut service, Command::Queue { thread: CHAT.into(), item: queued("q1", "Queued later") });
    command(&mut service, Command::Queue { thread: CHAT.into(), item: queued("q2", "Make it short") });
    command(&mut service, Command::SteerQueued { thread: CHAT.into(), id: "q2".into() });
    wait(&mut service, "the steered reply", |s| replies(s, CHAT).iter().any(|r| r == "Steered by “Make it short”."));
    assert_eq!(record(&service, CHAT).messages.iter().find(|m| m.id == "q2").and_then(|m| m.steer), Some(true));
    wait(&mut service, "the queued follow-up", |s| {
        !record(s, CHAT).meta.status.busy() && replies(s, CHAT).last().is_some_and(|r| r.starts_with("Received “Queued later”"))
    });

    // Stop hands the queue back.
    send_to(&mut service, CHAT, "u3", "SLOW");
    wait(&mut service, "streaming again", |s| {
        record(s, CHAT).meta.status == ThreadStatus::Running && replies(s, CHAT).last().is_some_and(|r| r.contains(". . ."))
    });
    command(&mut service, Command::Queue { thread: CHAT.into(), item: queued("q3", "After the stop") });
    command(&mut service, Command::Interrupt { thread: CHAT.into() });
    wait(&mut service, "the stop", |s| !record(s, CHAT).meta.status.busy());
    assert!(service.engine().thread(CHAT).unwrap().held);
    command(&mut service, Command::Unqueue { thread: CHAT.into(), id: "q3".into() });

    // /compact: thread/compact/start, a turn of its own, the divider's counts.
    command(&mut service, Command::Compact { thread: CHAT.into() });
    wait(&mut service, "the compaction", |s| {
        record(s, CHAT).activities.iter().any(|a| a.kind == ActivityKind::Compaction && a.tokens_after.is_some())
            && !record(s, CHAT).meta.status.busy()
    });
    let divider = record(&service, CHAT).activities.iter().find(|a| a.kind == ActivityKind::Compaction).unwrap().title.clone();
    assert!(divider.starts_with("Context compacted ") && divider.ends_with(" → 3k tokens"), "{divider}");
    assert_eq!(record(&service, CHAT).meta.usage.as_ref().map(|u| u.used), Some(3000));

    // /usage.
    service.ask_limits(ProviderId::Codex);
    wait(&mut service, "the limits", |s| matches!(s.limits, Some(LimitsState::Ready(..))));
    let Some(LimitsState::Ready(_, limits)) = service.limits.clone() else { unreachable!() };
    assert_eq!(
        (limits.plan.as_deref(), limits.windows.iter().map(|w| (w.used_percent, w.minutes)).collect::<Vec<_>>()),
        (Some("plus"), vec![(18., Some(300)), (42., Some(10080))])
    );

    // "Edit from here": thread/revert drops the turns, then the chat and its note are cut.
    command(&mut service, Command::Create { id: EDIT.into(), settings: SettingsPatch::default() });
    for (i, text) in ["One", "Two", "Three"].iter().enumerate() {
        send_to(&mut service, EDIT, &format!("e{i}"), text);
        wait(&mut service, "a reply", |s| idle_with(s, EDIT, i + 1));
    }
    wait(&mut service, "the whole note", |s| note_turns(s, EDIT) == 3);
    let thread = record(&service, EDIT).meta.provider_thread_id.clone().unwrap();
    let second = record(&service, EDIT).turns[1].id.clone();
    command(&mut service, Command::Rewind { thread: EDIT.into(), message: "e1".into() });
    wait(&mut service, "the cut", |s| record(s, EDIT).messages.len() == 2);
    assert!(log_of(&log).iter().any(|e| e["method"] == "thread/revert"
        && e["params"]["beforeTurnId"] == second.as_str()
        && e["params"]["threadId"] == thread.as_str()));
    wait(&mut service, "the note cut", |s| note_turns(s, EDIT) == 1);
    send_to(&mut service, EDIT, "e3", "THREAD TURNS");
    wait(&mut service, "the rewound reply", |s| idle_with(s, EDIT, 2));
    assert!(replies(&service, EDIT).last().unwrap().ends_with("Remembered: One."), "{:?}", replies(&service, EDIT));

    // "Fork from here": the fork's first session forks Codex's thread at that turn.
    let first = record(&service, EDIT).turns[0].id.clone();
    command(&mut service, Command::Fork { thread: EDIT.into(), message: "e0".into(), id: FORK.into() });
    send_to(&mut service, FORK, "f0", "THREAD TURNS");
    wait(&mut service, "the fork's reply", |s| idle_with(s, FORK, 2));
    assert!(replies(&service, FORK).last().unwrap().ends_with("Remembered: One."), "{:?}", replies(&service, FORK));
    assert!(log_of(&log).iter().any(|e| e["method"] == "thread/fork"
        && e["params"]["threadId"] == thread.as_str()
        && e["params"]["lastTurnId"] == first.as_str()));
    assert_ne!(record(&service, FORK).meta.provider_thread_id.as_deref(), Some(thread.as_str()));
    service.shutdown();
}
