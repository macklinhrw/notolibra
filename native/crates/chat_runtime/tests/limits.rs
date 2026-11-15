//! Usage limits through the real drivers, against the fakes (which emit the
//! event shapes of Claude Code 2.1.311 and codex-cli 0.164.0): live limits
//! reach the engine, a turn a limit stops records its reset, and Resume at
//! reset sends "Continue where you left off." once it passes, from a chat
//! that was taken out of memory and read back from the store too.

mod common;

use chat_model::limits::{Level, RESUME_TEXT};
use chat_model::*;
use chat_runtime::ChatService;
use common::*;
use std::sync::Arc;

fn now() -> Millis {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as Millis
}

fn chat(service: &mut ChatService, id: &str, provider: ProviderId) {
    let model = if provider == ProviderId::Claude { Some(Some("claude-opus-5-5".into())) } else { None };
    command(service, Command::Create { id: id.into(), settings: SettingsPatch { provider: Some(provider), model, ..Default::default() } });
}

fn limited(service: &mut ChatService, id: &str, provider: ProviderId) {
    chat(service, id, provider);
    send_to(service, id, &format!("{id}-warn"), "LIMITWARN plan the garden");
    wait(service, "a reply", |s| idle_with(s, id, 1));
    let warned = service.engine().limits(provider).cloned().unwrap_or_default();
    assert_eq!(warned.level(now()), Level::Warning, "{provider:?}: {warned:?}");
    assert!(warned.windows.iter().any(|w| w.minutes == Some(300) && w.used_percent >= 80.), "{warned:?}");
    send_to(service, id, &format!("{id}-hit"), "LIMITHIT=3 and more");
    wait(service, "the stop", |s| !record(s, id).meta.status.busy() && s.engine().limit_stop(id).is_some());
}

fn check(provider: ProviderId, name: &str) {
    let root = temp(name);
    let vault = root.join("Vault");
    std::fs::create_dir_all(&vault).unwrap();
    use_fakes(&root);
    let mut service = ChatService::open(&vault, &root.join("support"), Arc::new(|| {})).unwrap();
    let id = format!("{name}-chat");
    let started = now();
    limited(&mut service, &id, provider);
    let stop = service.engine().limit_stop(&id).unwrap();
    let resets = stop.resets_at.expect("the reset time");
    assert!(resets >= started + 2_000 && resets <= now() + 4_000, "{stop:?}");
    assert_eq!(record(&service, &id).meta.status, ThreadStatus::Error);
    assert_eq!(service.engine().limits(provider).map(|l| l.level(now())), Some(Level::Reached));
    // Resume at reset, then out of memory: the stored chat carries the schedule.
    command(&mut service, Command::LimitRecovery { thread: id.clone(), resume: Some(true), snooze: None });
    assert_eq!(service.next_limit_reset(), Some(resets));
    wait(&mut service, "nothing under way", |s| s.engine().unloadable(&id));
    command(&mut service, Command::Unload { thread: id.clone() });
    assert!(service.engine().thread(&id).is_none(), "unloaded");
    assert!(service.summaries().iter().any(|s| s.id == id && s.usage_limit.as_ref().is_some_and(|l| l.resume)));
    // Before the reset nothing happens.
    let (due, _) = service.limit_sweep(now());
    assert!(due.is_empty());
    while now() <= resets {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let (due, _) = service.limit_sweep(now());
    assert_eq!(due, [id.clone()]);
    wait(&mut service, "the resumed reply", |s| {
        s.engine().thread(&id).is_some_and(|t| t.record.messages.iter().any(|m| m.text == RESUME_TEXT)) && idle_with(s, &id, 2)
    });
    assert_eq!(service.engine().limit_stop(&id), None);
    let reply = replies(&service, &id).last().cloned().unwrap();
    assert!(reply.contains("Continue where you left off"), "{reply}");
    service.shutdown();
}

#[test]
fn codex_limits_stop_a_turn_and_resume_at_reset() {
    check(ProviderId::Codex, "limits-codex");
}

#[test]
fn claude_limits_stop_a_turn_and_resume_at_reset() {
    check(ProviderId::Claude, "limits-claude");
}
