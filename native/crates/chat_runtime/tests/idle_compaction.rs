//! Idle compaction against the fakes (`chat_model::engine::idle`): a Claude
//! chat over 200k tokens whose reply wrote an hour-long cache compacts by
//! itself at the sweep two minutes before it expires, quietly, with `/compact`;
//! a message sent during it stops it and goes out next. A Codex chat compacts
//! with `thread/compact/start` before its half-hour cache expires. The time
//! is passed to the sweep, never waited for.

mod common;

use chat_model::*;
use chat_runtime::ChatService;
use common::*;
use std::sync::Arc;

const CLAUDE: &str = "1d1e0000-0000-4000-8000-0000000000c1";
const CODEX: &str = "1d1e0000-0000-4000-8000-0000000000c2";

fn now() -> Millis {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as Millis
}

#[test]
fn idle_chats_compact_before_their_cache_expires_and_a_message_skips_it() {
    let root = temp("idle-compaction");
    let vault = root.join("Vault");
    std::fs::create_dir_all(&vault).unwrap();
    use_fakes(&root);
    // SAFETY: before any session starts.
    unsafe {
        std::env::set_var("FAKE_CLAUDE_COMPACT_MS", "1500");
        std::env::set_var("FAKE_CODEX_COMPACT_MS", "60");
    }
    let mut service = ChatService::open(&vault, &root.join("support"), Arc::new(|| {})).unwrap();
    let mode = IdleCompaction::BeforeCacheExpires;

    // Claude: a reply over 200k tokens, its cache an hour long.
    command(
        &mut service,
        Command::Create { id: CLAUDE.into(), settings: SettingsPatch { provider: Some(ProviderId::Claude), ..Default::default() } },
    );
    send_to(&mut service, CLAUDE, "u1", "Plan the garden CONTEXT=250000");
    wait(&mut service, "the reply and its context", |s| {
        idle_with(s, CLAUDE, 1) && record(s, CLAUDE).meta.usage.as_ref().is_some_and(|u| u.used == 250_000)
    });
    let (end, ttl) = service.engine().thread(CLAUDE).unwrap().prompt_cache.expect("the cache's lifetime is known");
    assert_eq!(ttl, 60 * 60_000);
    assert!(service.idle_sweep(mode, now()).0.is_empty(), "not before its time");
    assert_eq!(service.next_idle_compaction(now()), Some(end - IDLE_LEAD_MS));
    let (due, _) = service.idle_sweep(mode, end - IDLE_LEAD_MS);
    assert_eq!(due, [CLAUDE]);
    wait(&mut service, "the compaction to start", |s| s.engine().thread(CLAUDE).unwrap().record.running_turn().is_some());
    let state = service.engine().thread(CLAUDE).unwrap();
    assert!(state.quiet_compaction() && state.summary().status == ThreadStatus::Idle, "quiet: no Working");
    // A message sent now stops it and goes out next.
    send_to(&mut service, CLAUDE, "u2", "Back already");
    wait(&mut service, "the message past the compaction", |s| idle_with(s, CLAUDE, 2));
    let claude = record(&service, CLAUDE);
    assert_eq!(claude.turns[1].kind, Some(TurnKind::CacheCompaction));
    assert_eq!(claude.turns[1].state, TurnState::Interrupted);
    assert!(claude.activities.iter().any(|a| a.kind == ActivityKind::Compaction && a.title == "Compaction skipped to send your message"));
    assert!(replies(&service, CLAUDE).last().unwrap().contains("Back already"));
    assert!(log_of(&root.join("claude.jsonl")).iter().any(|e| e["type"] == "message" && e["text"] == "/compact"));

    // Codex: thread/compact/start, half an hour after its reply less two minutes.
    command(
        &mut service,
        Command::Create { id: CODEX.into(), settings: SettingsPatch { provider: Some(ProviderId::Codex), ..Default::default() } },
    );
    send_to(&mut service, CODEX, "u1", "Plan the garden CONTEXT=220000");
    wait(&mut service, "the Codex reply", |s| {
        idle_with(s, CODEX, 1) && record(s, CODEX).meta.usage.as_ref().is_some_and(|u| u.used == 220_000)
    });
    let (end, ttl) = service.engine().thread(CODEX).unwrap().prompt_cache.unwrap();
    assert_eq!(ttl, CODEX_CACHE_MS);
    let (due, _) = service.idle_sweep(mode, end - IDLE_LEAD_MS);
    assert_eq!(due, [CODEX]);
    wait(&mut service, "the Codex compaction", |s| {
        let r = record(s, CODEX);
        !r.meta.status.busy()
            && r.turns.last().is_some_and(|t| t.kind == Some(TurnKind::CacheCompaction) && t.state == TurnState::Completed)
    });
    assert!(log_of(&root.join("codex.jsonl")).iter().any(|e| e["method"] == "thread/compact/start"));
    // Once compacted, nothing more is due.
    assert_eq!(service.idle_sweep(mode, end - 60_000).0, Vec::<String>::new());
}
