//! Scheduled runs and started chats through the service, against the
//! fakes: a due run makes a chat marked as scheduled and sends the prompt
//! once; a time of day missed while closed is skipped and an interval runs
//! once (T3's catch-up); a run into a chat queues there; a provider at its
//! limit defers the run to the reset; schedules survive a restart. A chat
//! started for another (as `start_chat` does) settles into its parent's
//! record and wakes it when it ends, the parent loaded from the store first.

mod common;

use chat_model::delegation::{self, DelegatedFrom};
use chat_model::schedules::*;
use chat_model::*;
use chat_runtime::ChatService;
use common::*;
use std::sync::Arc;

const MIN: Millis = 60_000;

fn now() -> Millis {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as Millis
}

fn schedule(id: &str, kind: ScheduleKind, target: ScheduleTarget) -> Schedule {
    Schedule {
        id: id.into(),
        title: format!("Run {id}"),
        prompt: format!("Scheduled prompt {id}"),
        enabled: true,
        kind,
        target,
        settings: ChatSettings { provider: Some(ProviderId::Codex), mode: RuntimeMode::AutoAcceptEdits, ..Default::default() },
        created_by: CreatedBy::default(),
        created_at: 0,
        updated_at: 0,
        next_run_at: None,
        last_run_at: None,
        last_run_status: RunStatus::Never,
        last_run_error: None,
        last_chat: None,
        run_count: 0,
    }
}

#[test]
fn schedules_run_catch_up_queue_and_defer() {
    let root = temp("schedules");
    let vault = root.join("Vault");
    std::fs::create_dir_all(&vault).unwrap();
    use_fakes(&root);
    let support = root.join("support");
    let mut service = ChatService::open(&vault, &support, Arc::new(|| {})).unwrap();
    let t0 = now();
    let every =
        service.save_schedule(schedule("every", ScheduleKind::Interval { every_ms: 30 * MIN }, ScheduleTarget::NewChat), t0).unwrap();
    assert_eq!(every.next_run_at, Some(t0 + 30 * MIN));
    assert_eq!(service.next_schedule_due(), Some(t0 + 30 * MIN));
    // Not due yet; then due: a new chat, marked, titled, the prompt sent once.
    assert!(service.schedule_sweep(t0 + MIN).0.is_empty());
    let (ran, update) = service.schedule_sweep(t0 + 30 * MIN);
    assert_eq!(ran, ["every"], "{:?}", update.errors);
    let after = service.schedule("every").unwrap();
    let chat = after.last_chat.clone().unwrap();
    assert_eq!((after.run_count, after.last_run_status, after.next_run_at), (1, RunStatus::Succeeded, Some(t0 + 60 * MIN)));
    wait(&mut service, "the scheduled reply", |s| idle_with(s, &chat, 1));
    let first = record(&service, &chat);
    assert_eq!(first.meta.title, "Run every");
    assert_eq!(first.meta.settings.mode, RuntimeMode::AutoAcceptEdits);
    assert!(first.messages[0].text == "Scheduled prompt every" && first.messages[0].id.starts_with("schedule:every:"));
    assert_eq!(
        service.summaries().iter().find(|s| s.id == chat).and_then(|s| s.origin.clone()).and_then(|o| o.schedule).as_deref(),
        Some("Run every")
    );

    // T3's catch-up: an interval hours late runs once; a time of day 2 hours late is skipped.
    let (ran, _) = service.schedule_sweep(t0 + 300 * MIN);
    assert_eq!(ran, ["every"]);
    assert_eq!(service.schedule("every").unwrap().next_run_at, Some(t0 + 330 * MIN));
    let mut daily = schedule("daily", ScheduleKind::FixedTime { hour: 9, minute: 0, weekdays: vec![] }, ScheduleTarget::NewChat);
    daily = service.save_schedule(daily, t0).unwrap();
    let due = daily.next_run_at.unwrap();
    let (ran, _) = service.schedule_sweep(due + 120 * MIN);
    assert!(!ran.contains(&"daily".to_owned()));
    let skipped = service.schedule("daily").unwrap();
    assert_eq!(skipped.last_run_status, RunStatus::Missed);
    assert!(skipped.next_run_at.unwrap() > due + 120 * MIN);
    service.delete_schedule("daily");

    // Into a chat: queued there (here at once, as it's idle), its model kept.
    let bound = service
        .save_schedule(schedule("bound", ScheduleKind::Interval { every_ms: MIN }, ScheduleTarget::Chat { id: chat.clone() }), t0)
        .unwrap();
    let (ran, _) = service.schedule_sweep(bound.next_run_at.unwrap());
    assert_eq!(ran, ["bound"]);
    wait(&mut service, "the second reply", |s| idle_with(s, &chat, 2));
    assert!(record(&service, &chat).messages.iter().any(|m| m.text == "Scheduled prompt bound"));

    // At its limit: deferred to the reset, then runs.
    send_to(&mut service, &chat, "hit", "LIMITHIT=3 more");
    wait(&mut service, "the limit", |s| s.engine().limit_stop(&chat).is_some() && !record(s, &chat).meta.status.busy());
    let stop = service.engine().limit_stop(&chat).unwrap();
    // A run before the reset (the fake's resets in 3 s) waits for it.
    let at = now();
    let (chat_run, _) = service.run_schedule("bound", at, false).unwrap();
    assert!(chat_run.is_none());
    let deferred = service.schedule("bound").unwrap();
    assert_eq!(deferred.last_run_status, RunStatus::Deferred, "{deferred:?}");
    assert_eq!(deferred.next_run_at, stop.resets_at, "{deferred:?} {stop:?}");
    assert!(service.run_schedule("bound", at, true).is_err(), "Run now says why it waits");
    // At the reset it runs.
    let (ran, _) = service.schedule_sweep(stop.resets_at.unwrap() + 1);
    assert_eq!(ran, ["bound"]);

    // A restart keeps the schedules.
    drop(service);
    let mut again = ChatService::open(&vault, &support, Arc::new(|| {})).unwrap();
    assert_eq!(again.schedules().iter().map(|s| s.id.clone()).collect::<Vec<_>>(), ["every", "bound"]);
}

#[test]
fn a_started_chat_settles_into_its_parent_and_wakes_it() {
    let root = temp("delegate");
    let vault = root.join("Vault");
    std::fs::create_dir_all(&vault).unwrap();
    use_fakes(&root);
    let support = root.join("support");
    let mut service = ChatService::open(&vault, &support, Arc::new(|| {})).unwrap();
    command(
        &mut service,
        Command::Create { id: "parent".into(), settings: SettingsPatch { provider: Some(ProviderId::Codex), ..Default::default() } },
    );
    send_to(&mut service, "parent", "p1", "Hello parent");
    wait(&mut service, "the parent's reply", |s| idle_with(s, "parent", 1));
    // The parent leaves memory; the started chat's end loads it to wake it.
    service.flush();
    command(
        &mut service,
        Command::Create { id: "child".into(), settings: SettingsPatch { provider: Some(ProviderId::Codex), ..Default::default() } },
    );
    let task = delegation::task_id("child");
    command(
        &mut service,
        Command::SetOrigin {
            thread: "child".into(),
            delegated: Some(Some(DelegatedFrom {
                thread: "parent".into(),
                task: task.clone(),
                depth: 1,
                wake: true,
                reported: None,
                delivered: None,
            })),
            scheduled: None,
        },
    );
    command(
        &mut service,
        Command::Delegated {
            thread: "parent".into(),
            agent: Box::new(Subagent {
                id: task,
                child: Some("child".into()),
                kind: TaskKind::Agent,
                title: "Child".into(),
                agent_type: Some(delegation::CHAT_AGENT.into()),
                status: SubagentStatus::Running,
                background: true,
                started_at: now(),
                ..Default::default()
            }),
        },
    );
    wait(&mut service, "nothing under way", |s| s.engine().unloadable("parent") || s.engine().running_chats("parent") > 0);
    send_to(&mut service, "child", "c1", "Hello child");
    wait(&mut service, "the child's reply", |s| idle_with(s, "child", 1));
    wait(&mut service, "the wake's reply", |s| s.engine().thread("parent").is_some_and(|_| idle_with(s, "parent", 2)));
    let parent = record(&service, "parent");
    let wake = parent.messages.iter().find(|m| m.id.starts_with("wake:child:")).expect("the wake");
    assert!(wake.text.contains("[completed]") && wake.text.contains("Received"), "{}", wake.text);
    let agent = parent.meta.subagents.iter().find(|a| a.child.as_deref() == Some("child")).unwrap();
    assert_eq!(agent.status, SubagentStatus::Completed);
    assert!(service.summaries().iter().any(|s| s.id == "child" && s.origin.as_ref().and_then(|o| o.parent.as_deref()) == Some("parent")));
}
