//! What every ChatService test sets before anything starts: the fake CLIs,
//! and temporary `CLAUDE_CONFIG_DIR` and `CODEX_HOME`, so even a probe that
//! somehow reached a real CLI would never read or write the user's config.
//! Each test binary uses what it needs of the helpers below.
#![allow(dead_code)]

use std::path::Path;

/// Points both providers at the fakes, with their logs and homes under `root`.
pub fn use_fakes(root: &Path) {
    let config = root.join("cli-config");
    let _ = std::fs::create_dir_all(config.join("claude"));
    let _ = std::fs::create_dir_all(config.join("codex"));
    // SAFETY: called first in each test binary, before any thread reads the environment.
    unsafe {
        // `CHAT_TEST_CODEX=<a Codex app-server>` runs the Codex scenarios against another fake (or the real `codex`).
        let codex = std::env::var("CHAT_TEST_CODEX").unwrap_or_else(|_| env!("CARGO_BIN_EXE_fake-codex").to_owned());
        std::env::set_var("NOTOLIBRA_CODEX_PATH", codex);
        std::env::set_var("NOTOLIBRA_CLAUDE_PATH", env!("CARGO_BIN_EXE_fake-claude"));
        std::env::set_var("FAKE_CODEX_LOG", root.join("codex.jsonl"));
        std::env::set_var("FAKE_CODEX_HOME", root.join("codex-threads"));
        std::env::set_var("FAKE_CLAUDE_LOG", root.join("claude.jsonl"));
        std::env::set_var("FAKE_CLAUDE_HOME", root.join("claude-sessions"));
        std::env::set_var("CLAUDE_CONFIG_DIR", config.join("claude"));
        std::env::set_var("CODEX_HOME", config.join("codex"));
    }
}

use chat_model::*;
use chat_runtime::ChatService;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("chat-runtime-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Pumps until `done` holds (20 s at most); any error fails the test.
pub fn wait(service: &mut ChatService, what: &str, mut done: impl FnMut(&ChatService) -> bool) {
    let started = Instant::now();
    while !done(service) {
        let update = service.pump();
        assert!(update.errors.is_empty(), "{what}: {:?}", update.errors);
        assert!(started.elapsed() < Duration::from_secs(20), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn record<'a>(service: &'a ChatService, id: &str) -> &'a ThreadRecord {
    &service.engine().thread(id).unwrap().record
}

pub fn send_to(service: &mut ChatService, thread: &str, client: &str, text: &str) {
    let update = service.command(Command::Send {
        thread: thread.into(),
        client_id: client.into(),
        text: text.into(),
        context: Vec::new(),
        workspace: None,
    });
    assert!(update.errors.is_empty(), "{:?}", update.errors);
}

pub fn command(service: &mut ChatService, command: Command) {
    let update = service.command(command);
    assert!(update.errors.is_empty(), "{:?}", update.errors);
}

pub fn replies(service: &ChatService, thread: &str) -> Vec<String> {
    record(service, thread).messages.iter().filter(|m| m.role == Role::Assistant).map(|m| m.text.clone()).collect()
}

pub fn idle_with(service: &ChatService, thread: &str, replies: usize) -> bool {
    let r = record(service, thread);
    !r.meta.status.busy() && r.messages.iter().filter(|m| m.role == Role::Assistant).count() >= replies
}

pub fn queued(id: &str, text: &str) -> QueuedMessage {
    QueuedMessage {
        id: id.into(),
        text: text.into(),
        context: Vec::new(),
        workspace: None,
        images: Vec::new(),
        files: Vec::new(),
        compact: false,
    }
}

pub fn log_of(path: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(path).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// The note's `## You · ` headings.
pub fn note_turns(service: &ChatService, thread: &str) -> usize {
    record(service, thread)
        .meta
        .note
        .as_ref()
        .and_then(|n| std::fs::read_to_string(service.vault().join(&n.path)).ok())
        .map(|t| t.matches("## You · ").count())
        .unwrap_or(0)
}
