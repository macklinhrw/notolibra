//! Claude Code's agent controls against `fake-claude` (M4 and M5's rewind
//! and fork): skills dispatched as slash commands, queued follow-ups and
//! steering, Stop handing the queue back, /compact with the meter from
//! `get_context_usage`, /usage from `get_usage`, "Edit from here" resuming
//! at an anchor with the note cut, and "Fork from here" forking the session.

mod common;

use chat_model::*;
use chat_runtime::{ChatService, LimitsState};
use common::*;
use std::sync::Arc;

const CHAT: &str = "c1a0de00-0000-4000-8000-0000000000a1";
const EDIT: &str = "c1a0de00-0000-4000-8000-0000000000a2";
const FORK: &str = "c1a0de00-0000-4000-8000-0000000000a3";

fn claude_chat(service: &mut ChatService, id: &str) {
    command(service, Command::Create { id: id.into(), settings: SettingsPatch { provider: Some(ProviderId::Claude), model: Some(Some("claude-opus-5-5".into())), ..Default::default() } });
}

#[test]
fn claude_skills_queue_steer_compact_usage_rewind_and_fork() {
    let root = temp("claude-features");
    let vault = root.join("Vault");
    std::fs::create_dir_all(&vault).unwrap();
    use_fakes(&root);
    let log = root.join("claude.jsonl");
    let mut service = ChatService::open(&vault, &root.join("support"), Arc::new(|| {})).unwrap();
    service.probe();
    wait(&mut service, "the probe", |s| s.claude.state != ProviderState::Checking);
    let skills: Vec<&str> = service.claude.skills.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(skills, ["brain", "dataviz"], "skills from reload_skills");
    claude_chat(&mut service, CHAT);

    // A `$skill` reaches Claude as `/skill …` starting the last text block.
    send_to(&mut service, CHAT, "u1", "$brain the garden");
    wait(&mut service, "the skill's reply", |s| idle_with(s, CHAT, 1));
    assert_eq!(replies(&service, CHAT).last().map(String::as_str), Some("Ran skill brain with “the garden”."));

    // Follow-ups queue behind a reply; one steers it, the other goes out after it.
    send_to(&mut service, CHAT, "u2", "SLOW");
    wait(&mut service, "streaming", |s| replies(s, CHAT).last().is_some_and(|r| r.contains(". . . .")));
    command(&mut service, Command::Queue { thread: CHAT.into(), item: queued("q1", "Queued later") });
    command(&mut service, Command::Queue { thread: CHAT.into(), item: queued("q2", "Make it short") });
    command(&mut service, Command::SteerQueued { thread: CHAT.into(), id: "q2".into() });
    wait(&mut service, "the steered reply", |s| replies(s, CHAT).iter().any(|r| r == "Steered by “Make it short”."));
    let steered = record(&service, CHAT).messages.iter().find(|m| m.id == "q2").cloned().unwrap();
    assert_eq!(steered.steer, Some(true), "shown inside the reply it steered");
    assert!(log_of(&log).iter().any(|e| e["type"] == "steer" && e["text"].as_str().is_some_and(|t| t.starts_with("Make it short"))));
    wait(&mut service, "the queued follow-up", |s| idle_with(s, CHAT, 4) && replies(s, CHAT).last().is_some_and(|r| r.starts_with("Claude received “Queued later”")));
    assert!(record(&service, CHAT).meta.queued.is_empty());

    // Stop hands the queue back to the composer.
    send_to(&mut service, CHAT, "u3", "SLOW");
    wait(&mut service, "streaming again", |s| record(s, CHAT).meta.status == ThreadStatus::Running && replies(s, CHAT).last().is_some_and(|r| r.contains(". . .")));
    command(&mut service, Command::Queue { thread: CHAT.into(), item: queued("q3", "After the stop") });
    command(&mut service, Command::Interrupt { thread: CHAT.into() });
    wait(&mut service, "the stop", |s| !record(s, CHAT).meta.status.busy());
    let state = service.engine().thread(CHAT).unwrap();
    assert!(state.held && state.record.meta.queued.iter().any(|q| q.id == "q3"), "held for the composer, not sent");
    command(&mut service, Command::Unqueue { thread: CHAT.into(), id: "q3".into() });

    // /compact: a turn of its own, the divider's counts, and the meter after it.
    command(&mut service, Command::Compact { thread: CHAT.into() });
    wait(&mut service, "the compaction", |s| record(s, CHAT).activities.iter().any(|a| a.kind == ActivityKind::Compaction && a.status == ActivityStatus::Completed) && !record(s, CHAT).meta.status.busy());
    let divider = record(&service, CHAT).activities.iter().find(|a| a.kind == ActivityKind::Compaction).unwrap().title.clone();
    assert_eq!(divider, "Context compacted 120k → 8k tokens");
    assert_eq!(record(&service, CHAT).turns.last().unwrap().kind, Some(TurnKind::Compaction));
    wait(&mut service, "the meter after compacting", |s| record(s, CHAT).meta.usage.as_ref().is_some_and(|u| u.used == 8_000));
    assert!(log_of(&log).iter().any(|e| e["type"] == "message" && e["text"] == "/compact"));

    // /usage.
    service.ask_limits(ProviderId::Claude);
    wait(&mut service, "the limits", |s| matches!(s.limits, Some(LimitsState::Ready(..))));
    let Some(LimitsState::Ready(ProviderId::Claude, limits)) = service.limits.clone() else { unreachable!() };
    assert_eq!((limits.plan.as_deref(), limits.windows.iter().map(|w| w.used_percent).collect::<Vec<_>>()), (Some("max"), vec![12., 35.]));

    // "Edit from here": back to before "Two", in the chat, Claude's memory and the note.
    claude_chat(&mut service, EDIT);
    for (i, text) in ["One", "Two", "Three"].iter().enumerate() {
        send_to(&mut service, EDIT, &format!("e{i}"), text);
        wait(&mut service, "a reply", |s| idle_with(s, EDIT, i + 1));
    }
    wait(&mut service, "the whole note", |s| note_turns(s, EDIT) == 3);
    let session = record(&service, EDIT).meta.provider_thread_id.clone().unwrap();
    let anchor = record(&service, EDIT).turns[0].anchor.clone().unwrap();
    command(&mut service, Command::Rewind { thread: EDIT.into(), message: "e1".into() });
    let r = record(&service, EDIT);
    assert_eq!((r.messages.len(), r.turns.len()), (2, 1));
    assert_eq!(r.meta.start.as_ref().and_then(|s| s.resume_at.as_deref()), Some(anchor.as_str()));
    wait(&mut service, "the note cut", |s| note_turns(s, EDIT) == 1);
    send_to(&mut service, EDIT, "e3", "THREAD TURNS");
    wait(&mut service, "the rewound reply", |s| idle_with(s, EDIT, 2));
    assert!(replies(&service, EDIT).last().unwrap().ends_with("Remembered: One."), "{:?}", replies(&service, EDIT));
    let relaunch = log_of(&log).into_iter().filter(|e| e["type"] == "launch").last().unwrap();
    assert_eq!((relaunch["resume"].as_str(), relaunch["resumeSessionAt"].as_str()), (Some(session.as_str()), Some(anchor.as_str())));
    assert_eq!(record(&service, EDIT).meta.provider_thread_id.as_deref(), Some(session.as_str()));

    // "Fork from here": a new chat whose session forks Claude's at that turn.
    command(&mut service, Command::Fork { thread: EDIT.into(), message: "e0".into(), id: FORK.into() });
    assert_eq!(record(&service, FORK).meta.title, "One (fork)");
    send_to(&mut service, FORK, "f0", "THREAD TURNS");
    wait(&mut service, "the fork's reply", |s| idle_with(s, FORK, 2));
    assert!(replies(&service, FORK).last().unwrap().ends_with("Remembered: One."), "{:?}", replies(&service, FORK));
    let fork = log_of(&log).into_iter().filter(|e| e["type"] == "launch").last().unwrap();
    assert_eq!((fork["forkSession"].as_bool(), fork["resume"].as_str(), fork["resumeSessionAt"].as_str()), (Some(true), Some(session.as_str()), Some(anchor.as_str())));
    let forked = record(&service, FORK).meta.provider_thread_id.clone().unwrap();
    assert_ne!(forked, session);
    wait(&mut service, "the fork's note", |s| record(s, FORK).meta.note.is_some());
    service.shutdown();
}
