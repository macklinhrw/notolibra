//! The Chat applet's hidden check (`NOTOLIBRA_CAPTURE=<dir/native.png>
//! NOTOLIBRA_CHAT_TEST=1`), in an off-screen window with a scratch vault
//! (`/tmp/notolibra-chat-test-<pid>/Vault`), a scratch chat store
//! (`NOTOLIBRA_CHAT_STORE`), a synthetic Electron app-data folder
//! (`NOTOLIBRA_ELECTRON_DATA`) and the fake Codex (`fake-codex`, beside this
//! executable, or `NOTOLIBRA_CODEX_PATH`). No model is ever called and
//! nothing outside the scratch folder is read or written.
//!
//! It opens Chat from the ribbon and the launcher; checks the one-time
//! Electron import (lossless, read-only, idempotent); then, through real
//! key events into the composer: a message sent with Enter and its streamed
//! reply, Shift-Enter for a new line, the per-chat model and permissions,
//! an approval answered, Stop, the conversation note, and a restart of the
//! chat runtime that resumes the Codex thread. `NOTOLIBRA_CHAT_TEST=perf`
//! (or `all`) measures opening a synthetic 1,000-turn chat, frames while a
//! reply streams fast, and scrolling. `=claude` (or `all`) checks Claude
//! Code against `fake-claude` (`NOTOLIBRA_CLAUDE_PATH`): the model dropup
//! (rail, search, favourites), prestart on choosing Claude and on the
//! composer's focus, the first Send on the started session, the provider
//! fixed after it, traits, a live model switch, a restart for a launch
//! flag, and an approval. The probe always uses the fake: no check starts
//! the installed `claude`. Pictures: `native-chat-<state>.png`.

use super::ChatPane;
use crate::code::check::{Driver, SHIFT, stats};
use crate::workspace::PaneWorkspace;
use chat_model::*;
use chat_model::Role;
use gpui_kit::*;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-chat-test-{}", std::process::id()))
}

pub fn scratch_vault() -> PathBuf {
    let vault = scratch_dir().join("Vault");
    let _ = std::fs::remove_dir_all(scratch_dir());
    let _ = std::fs::create_dir_all(vault.join("Ideas"));
    let _ = std::fs::write(vault.join("Welcome.md"), "# Welcome\n\nThe garden grows ideas slowly.\n");
    let _ = std::fs::write(vault.join("Ideas/Garden.md"), "# Garden\n\nEvergreen notes are gardened, not written once.\n");
    vault
}

/// Electron's stored thread for the synthetic import, in its own schema.
fn electron_thread(id: &str, vault: &str, title: &str, at: i64) -> serde_json::Value {
    json!({
        "id": id, "vault": vault, "title": title, "createdAt": at, "updatedAt": at + 60_000,
        "settings": { "mode": "auto-accept-edits", "model": "fake-large", "effort": "medium" },
        "providerThreadId": format!("thread-electron-{id}"), "status": "idle", "linksMigrated": true, "pinnedAt": at + 1000,
        "messages": [
            { "id": format!("{id}-u1"), "role": "user", "text": "What grows in the [Garden](brain-context://v1/note/note_g1)?", "createdAt": at + 1000, "turnId": format!("{id}-t1"),
              "context": [{ "kind": "note", "id": "note_g1", "path": "Ideas/Garden.md", "title": "Garden", "capture": { "revision": "r1", "content": "# Garden", "truncated": false, "unsaved": false } }] },
            { "id": format!("assistant:{id}-m1"), "role": "assistant", "createdAt": at + 5000, "turnId": format!("{id}-t1"),
              "text": "## Evergreen notes\n\nThe [[Ideas/Garden|garden]] holds **evergreen** notes:\n\n- written once\n- *tended* often\n\n```rust\nfn grow() {}\n```\n\n> Gardening, not writing." }
        ],
        "activities": [{ "id": format!("{id}-cmd"), "turnId": format!("{id}-t1"), "kind": "command", "status": "completed", "title": "Read Garden.md", "detail": "/bin/zsh -lc 'cat Ideas/Garden.md'",
            "output": "# Garden", "exitCode": 0, "createdAt": at + 2000, "updatedAt": at + 3000, "paths": ["Ideas/Garden.md"] }],
        "turns": [{ "id": format!("{id}-t1"), "startedAt": at + 1000, "completedAt": at + 6000, "state": "completed" }]
    })
}

/// A synthetic 1,000-turn chat about the size of the plan's (D5): per turn
/// a question, two replies with Markdown and seven steps with output.
fn big_thread(vault: &str) -> ThreadRecord {
    let base = 1_760_000_000_000i64;
    let reply = |n: usize| {
        format!(
            "## Turn {n}\n\nThe garden note links to **{n} ideas**, and each one grows from the `index` note. A paragraph long enough to wrap twice across the chat column, so lines are shaped at the row's width like a real reply would be.\n\n- First point about [[Ideas/Garden|the garden]]\n- Second point, with `code`\n  - A nested detail\n\n```rust\nfn turn_{n}() -> usize {{\n    {n}\n}}\n```\n\n> A quoted line from the reading, number {n}.\n\n{}",
            "More words to make the reply about the size of a real one. ".repeat(20)
        )
    };
    let mut messages = Vec::new();
    let mut activities = Vec::new();
    let mut turns = Vec::new();
    for n in 0..1000usize {
        let at = base + n as i64 * 60_000;
        let turn = format!("turn-{n}");
        messages.push(Arc::new(ChatMessage { id: format!("u-{n}"), role: Role::User, text: format!("Question {n}: how does the garden grow this time?"), created_at: at, turn_id: Some(turn.clone()), streaming: None, steer: None, context: None, workspace: None, images: None }));
        for k in 0..7 {
            activities.push(Arc::new(ChatActivity {
                id: format!("a-{n}-{k}"),
                turn_id: Some(turn.clone()),
                kind: ActivityKind::Command,
                status: ActivityStatus::Completed,
                title: format!("Read note {k}.md"),
                detail: Some(format!("/bin/zsh -lc 'cat note{k}.md'")),
                output: Some("output line of the command\n".repeat(60)),
                exit_code: Some(0),
                files: None,
                created_at: at + 1000 + k as i64 * 100,
                updated_at: at + 1050 + k as i64 * 100,
                paths: Some(vec![format!("note{k}.md")]),
                tokens_before: None,
                tokens_after: None,
            }));
        }
        messages.push(Arc::new(ChatMessage { id: format!("assistant:a-{n}"), role: Role::Assistant, text: reply(n), created_at: at + 500, turn_id: Some(turn.clone()), streaming: None, steer: None, context: None, workspace: None, images: None }));
        messages.push(Arc::new(ChatMessage { id: format!("assistant:b-{n}"), role: Role::Assistant, text: reply(n + 1), created_at: at + 3000, turn_id: Some(turn.clone()), streaming: None, steer: None, context: None, workspace: None, images: None }));
        turns.push(ChatTurn { id: turn, started_at: at, completed_at: Some(at + 4000), state: TurnState::Completed, error: None, kind: None, anchor: None });
    }
    let meta: ThreadMeta = serde_json::from_value(json!({ "id": "b16a0000-0000-4000-8000-000000001000", "vault": vault, "title": "A thousand turns", "createdAt": base, "updatedAt": base + 60_000_000,
        "settings": { "mode": "approval-required" }, "status": "idle", "linksMigrated": true, "note": { "path": "Conversations/big.md", "through": base + 60_000_000 } }))
    .unwrap();
    ThreadRecord { meta, messages, activities, turns }
}

fn fake_codex() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("NOTOLIBRA_CODEX_PATH") {
        return Some(PathBuf::from(path));
    }
    let exe = std::env::current_exe().ok()?;
    let beside = exe.parent()?.join("fake-codex");
    beside.is_file().then_some(beside)
}

fn fake_claude() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("NOTOLIBRA_CLAUDE_PATH") {
        return Some(PathBuf::from(path));
    }
    let exe = std::env::current_exe().ok()?;
    let beside = exe.parent()?.join("fake-claude");
    beside.is_file().then_some(beside)
}

fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                stack.push(entry.path());
            } else {
                out.push((entry.path(), std::fs::read(entry.path()).unwrap_or_default()));
            }
        }
    }
    out.sort();
    out
}

struct Run {
    d: Driver,
    vault: PathBuf,
    log: PathBuf,
}

impl Run {
    fn pane(&self, cx: &mut AsyncApp) -> Option<Entity<ChatPane>> {
        self.d.read(cx, |ws, _| ws.active_pane().and_then(|id| ws.chat_view(&id)))
    }

    fn record(&self, pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> Option<ThreadRecord> {
        cx.update(|cx| {
            let pane = pane.read(cx);
            let id = pane.thread_id()?;
            pane.hub().read(cx).service.engine().thread(id).map(|t| t.record.clone())
        })
    }

    fn approvals(&self, pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> Vec<ChatApproval> {
        cx.update(|cx| {
            let pane = pane.read(cx);
            pane.thread_id().and_then(|id| pane.hub().read(cx).service.engine().thread(id)).map(|t| t.approvals.clone()).unwrap_or_default()
        })
    }

    fn focus(&self, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
        let pane = pane.clone();
        self.d.with_window(cx, |window, cx| {
            let handle = pane.read(cx).composer.focus_handle(cx);
            window.focus(&handle, cx);
        });
        self.d.draw();
    }

    fn composer_text(&self, pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> String {
        cx.update(|cx| pane.read(cx).composer.read(cx).text().to_owned())
    }

    fn bounds(&self, pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> Option<Bounds<Pixels>> {
        Some(cx.update(|cx| pane.read(cx).bounds.get())).filter(|b| b.size.width > px(0.))
    }

    fn log(&self) -> Vec<serde_json::Value> {
        std::fs::read_to_string(&self.log).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
    }

    /// Types `text` and presses Enter, through real key events.
    async fn send(&mut self, pane: &Entity<ChatPane>, text: &str, cx: &mut AsyncApp) {
        self.focus(pane, cx);
        self.d.type_text(text);
        self.d.key(36, "\r", 0);
        self.d.frames(50, cx).await;
    }

    async fn idle_with(&self, pane: &Entity<ChatPane>, replies: usize, ms: u64, cx: &mut AsyncApp) -> bool {
        self.d
            .until(ms, cx, |cx| self.record(pane, cx).is_some_and(|r| !r.meta.status.busy() && r.messages.iter().filter(|m| m.role == Role::Assistant).count() >= replies))
            .await
            .is_some()
    }
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(d) = Driver::new("chat", workspace, window, path, cx) else {
        log::error!("chat: no window");
        return;
    };
    let steps = std::env::var("NOTOLIBRA_CHAT_TEST").unwrap_or_default();
    let vault = d.read(cx, |ws, _| ws.vault().to_owned());
    let vault_key = vault.to_string_lossy().trim_end_matches('/').to_owned();
    let scratch = scratch_dir();
    let store = scratch.join("store");
    let electron = scratch.join("electron");
    let log_file = scratch.join("codex.jsonl");
    // The synthetic Electron chats for this vault, and one for another vault.
    let source = chat_store::import::electron_folder(&electron, &vault_key);
    let _ = std::fs::create_dir_all(source.join("images/e1a00000-0000-4000-8000-000000000001"));
    let base = 1_759_000_000_000i64;
    let _ = std::fs::write(source.join("e1a00000-0000-4000-8000-000000000001.json"), serde_json::to_vec(&electron_thread("e1a00000-0000-4000-8000-000000000001", &vault_key, "Garden questions", base)).unwrap());
    let _ = std::fs::write(source.join("e1a00000-0000-4000-8000-000000000002.json"), serde_json::to_vec(&electron_thread("e1a00000-0000-4000-8000-000000000002", &vault_key, "Second Electron chat", base + 86_400_000)).unwrap());
    let _ = std::fs::write(source.join("images/e1a00000-0000-4000-8000-000000000001/x.png"), b"\x89PNG");
    let _ = std::fs::write(source.join("other.json"), serde_json::to_vec(&electron_thread("e1a00000-0000-4000-8000-000000000003", "/elsewhere", "Elsewhere", base)).unwrap());
    let electron_before = tree(&electron);
    // The big chat for the performance steps, written into the native store directly.
    let perf = steps.contains("perf") || steps.contains("all");
    if perf {
        let store = chat_store::ThreadStore::open(&store, &vault_key).unwrap();
        let _ = store.snapshot(&big_thread(&vault_key));
    }
    let Some(codex) = fake_codex() else {
        log::error!("chat: FAIL no fake-codex (build it with `cargo build -p chat_runtime --bin fake-codex`, or set NOTOLIBRA_CODEX_PATH)");
        return;
    };
    let Some(claude) = fake_claude() else {
        log::error!("chat: FAIL no fake-claude (build it with `cargo build -p chat_runtime --bin fake-claude`, or set NOTOLIBRA_CLAUDE_PATH)");
        return;
    };
    // SAFETY: set before the chat runtime starts; nothing reads them concurrently.
    unsafe {
        std::env::set_var("NOTOLIBRA_CHAT_STORE", &store);
        std::env::set_var("NOTOLIBRA_ELECTRON_DATA", &electron);
        std::env::set_var("NOTOLIBRA_CODEX_PATH", &codex);
        std::env::set_var("FAKE_CODEX_LOG", &log_file);
        std::env::set_var("NOTOLIBRA_CLAUDE_PATH", &claude);
        std::env::set_var("FAKE_CLAUDE_LOG", scratch.join("claude.jsonl"));
        std::env::set_var("FAKE_CLAUDE_HOME", scratch.join("claude-sessions"));
    }
    let mut r = Run { d, vault: vault.clone(), log: log_file };
    r.d.frames(400, cx).await;

    // ---- opening: the ribbon, then the launcher ----
    r.d.act(cx, |ws, window, cx| ws.ribbon_action_for_test("chat", window, cx));
    let opened = r.d.until(3000, cx, |cx| r.pane(cx).is_some()).await.is_some();
    let (pane_id, kind, _) = r.d.active(cx);
    let title = r.d.read(cx, |ws, _| ws.pane(&pane_id).map(|p| p.title()).unwrap_or_default());
    r.d.ok("the ribbon's Chat opens a chat pane", opened && kind == "chat" && title == "Chat", format!("{kind} {title}"));
    let Some(pane) = r.pane(cx) else {
        r.d.summary();
        return;
    };
    r.d.until(2000, cx, |cx| r.bounds(&pane, cx).is_some()).await;
    // The panes settle (their motion) before the width is read.
    r.d.frames(800, cx).await;
    let pane_width = r.bounds(&pane, cx).map(|b| f32::from(b.size.width)).unwrap_or(0.);
    r.d.ok("it docks beside the documents, 360–520 px wide", (355. ..=525.).contains(&pane_width), format!("{pane_width} px"));
    let ready = r.d.until(5000, cx, |cx| cx.update(|cx| pane.read(cx).hub().read(cx).service.codex.state == ProviderState::Ready)).await.is_some();
    let models = cx.update(|cx| pane.read(cx).hub().read(cx).service.codex.models.iter().map(|m| m.id.clone()).collect::<Vec<_>>());
    r.d.ok("Codex is found and lists its models", ready && models == ["fake-model", "fake-large"], format!("{models:?}"));
    r.d.shot("empty", r.bounds(&pane, cx), cx).await;
    if steps == "claude" {
        claude_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }

    // ---- the one-time Electron import ----
    let (import, list) = cx.update(|cx| {
        let hub = pane.read(cx).hub().read(cx);
        (hub.import.clone(), hub.service.summaries())
    });
    let import_ok = import.as_ref().is_some_and(|i| i.imported == 2 && i.other_vault == 1 && i.images == 1 && i.unreadable.is_empty());
    r.d.ok("the Electron chats for this vault are imported once, with their images", import_ok, format!("{import:?}"));
    let titles: Vec<String> = list.iter().map(|s| s.title.clone()).collect();
    r.d.ok("the imported chats are listed", titles.contains(&"Garden questions".to_owned()) && titles.contains(&"Second Electron chat".to_owned()), format!("{titles:?}"));
    r.d.ok("Electron's files are untouched", tree(&electron) == electron_before, "changed");
    let first = "e1a00000-0000-4000-8000-000000000001".to_owned();
    let shown = first.clone();
    pane.update(cx, |pane, cx| pane.open_thread(Some(shown), cx));
    let loaded = r.d.until(3000, cx, |cx| r.record(&pane, cx).is_some()).await.is_some();
    let imported = r.record(&pane, cx);
    let lossless = imported.as_ref().is_some_and(|t| {
        t.messages.len() == 2
            && t.activities.len() == 1
            && t.meta.provider_thread_id.as_deref() == Some("thread-electron-e1a00000-0000-4000-8000-000000000001")
            && t.meta.settings.model.as_deref() == Some("fake-large")
            && t.meta.settings.mode == RuntimeMode::AutoAcceptEdits
            && t.meta.lifecycle.pinned_at == Some(base + 1000)
            && t.messages[0].context.as_ref().is_some_and(|c| c[0].text("path") == Some("Ideas/Garden.md"))
    });
    r.d.ok("an imported chat opens with its messages, work, settings, pin and Codex thread", loaded && lossless, format!("{:?}", imported.map(|t| (t.messages.len(), t.meta.settings))));
    r.d.frames(300, cx).await;
    let rows = cx.update(|cx| pane.read(cx).row_count());
    r.d.ok("its timeline shows the question, the work and the reply", rows == 3, format!("{rows} rows"));
    r.d.shot("imported", r.bounds(&pane, cx), cx).await;
    let again = cx.update(|cx| pane.read(cx).hub().clone()).update(cx, |hub, _| hub.service.import_electron(&electron).ok());
    r.d.ok("running the import again changes nothing", again.as_ref().is_some_and(|a| a.imported == 0 && a.existing == 2), format!("{again:?}"));

    // ---- a new chat: Enter sends, the reply streams ----
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    r.d.frames(100, cx).await;
    r.focus(&pane, cx);
    r.d.type_text("line one");
    r.d.key(36, "\r", SHIFT);
    r.d.type_text("line two");
    r.d.frames(100, cx).await;
    let composed = r.composer_text(&pane, cx);
    r.d.ok("Shift-Enter makes a new line in the composer", composed == "line one\nline two", format!("{composed:?}"));
    // Cleared by hand: select all, delete.
    r.d.key(0, "a", crate::code::check::CMD);
    r.d.key(51, "\u{8}", 0);
    r.d.frames(50, cx).await;
    // The model and permissions for this chat, chosen before it starts.
    pane.update(cx, |pane, cx| pane.configure_for_test(SettingsPatch { model: Some(Some("fake-large".into())), effort: Some(Some("medium".into())), mode: Some(RuntimeMode::AutoAcceptEdits), ..Default::default() }, cx));
    let sent_at = Instant::now();
    r.send(&pane, "Hello garden", cx).await;
    let cleared = r.composer_text(&pane, cx).is_empty();
    let replied = r.idle_with(&pane, 1, 8000, cx).await;
    let record = r.record(&pane, cx);
    let reply = record.as_ref().and_then(|t| t.messages.iter().find(|m| m.role == Role::Assistant)).map(|m| m.text.clone());
    r.d.ok("Enter sends; the composer clears and the reply streams in", cleared && replied && reply.as_deref() == Some("Received “Hello garden”."), format!("{reply:?} in {:?}", sent_at.elapsed()));
    let turn = r.log().into_iter().filter(|e| e["method"] == "turn/start").last();
    let settings_ok = turn.as_ref().is_some_and(|t| t["params"]["model"] == "fake-large" && t["params"]["effort"] == "medium" && t["params"]["sandboxPolicy"]["type"] == "workspaceWrite");
    r.d.ok("the turn carries the chat's model, reasoning and permissions", settings_ok, format!("{turn:?}"));
    let title = record.as_ref().map(|t| t.meta.title.clone()).unwrap_or_default();
    r.d.ok("the chat is titled from its first message", title == "Hello garden", &title);

    // ---- an approval ----
    r.send(&pane, "RUN COMMAND please", cx).await;
    let asked = r.d.until(5000, cx, |cx| !r.approvals(&pane, cx).is_empty()).await.is_some();
    let approval = r.approvals(&pane, cx).first().cloned();
    r.d.ok("an approval waits above the composer", asked && approval.as_ref().is_some_and(|a| a.kind == ApprovalKind::Command), format!("{approval:?}"));
    r.d.shot("approval", r.bounds(&pane, cx), cx).await;
    if let Some(approval) = approval {
        pane.update(cx, |pane, cx| pane.respond(approval.request_id.clone(), ApprovalDecision::Accept, cx));
    }
    let answered = r.idle_with(&pane, 3, 5000, cx).await;
    let last = r.record(&pane, cx).and_then(|t| t.messages.last().map(|m| m.text.clone()));
    r.d.ok("allowing it lets the command run", answered && last.as_deref() == Some("The folder contains Garden.md.") && r.approvals(&pane, cx).is_empty(), format!("{last:?}"));

    // ---- Stop ----
    r.send(&pane, "SLOW", cx).await;
    let streaming = r.d.until(5000, cx, |cx| r.record(&pane, cx).and_then(|t| t.messages.last().cloned()).is_some_and(|m| m.role == Role::Assistant && m.text.contains(". . . ."))).await.is_some();
    r.d.shot("streaming", r.bounds(&pane, cx), cx).await;
    pane.update(cx, |pane, cx| pane.stop(cx));
    let stopped = r.d.until(5000, cx, |cx| r.record(&pane, cx).is_some_and(|t| !t.meta.status.busy())).await.is_some();
    let state = r.record(&pane, cx).and_then(|t| t.turns.last().map(|t| t.state));
    r.d.ok("Stop interrupts a streaming reply", streaming && stopped && state == Some(TurnState::Interrupted), format!("{state:?}"));

    // ---- the conversation note ----
    let noted = r.d.until(5000, cx, |cx| r.record(&pane, cx).and_then(|t| t.meta.note).is_some_and(|n| std::fs::read_to_string(r.vault.join(&n.path)).is_ok_and(|t| t.contains("SLOW")))).await.is_some();
    let thread = r.record(&pane, cx);
    let note = thread.as_ref().and_then(|t| t.meta.note.clone());
    let text = note.as_ref().and_then(|n| std::fs::read_to_string(r.vault.join(&n.path)).ok()).unwrap_or_default();
    let id = thread.as_ref().map(|t| t.meta.id.clone()).unwrap_or_default();
    let note_ok = note.as_ref().is_some_and(|n| n.path.starts_with("Conversations/") && n.path.ends_with(" Hello garden.md"))
        && text.contains(&format!("\nchat: {id}\n"))
        && text.contains("# Hello garden\n")
        && text.contains("## You · ")
        && text.contains("\n\nHello garden\n\n## Codex · ")
        && text.contains("> [!summary]- Codex worked through 1 step\n> - Listed Ideas")
        && text.contains("The folder contains Garden.md.");
    r.d.ok("the conversation note is written to Conversations/ and appended after each turn", noted && note_ok, &text);

    // ---- restart: the runtime goes away and comes back from the store ----
    let codex_thread = thread.as_ref().and_then(|t| t.meta.provider_thread_id.clone());
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    hub.update(cx, |hub, _| hub.service.shutdown());
    let messages_before = thread.as_ref().map(|t| t.messages.len()).unwrap_or(0);
    cx.update(|cx| super::forget_hub_for_test(&r.vault, cx));
    drop(hub);
    // The pane is closed and the layout reopens it (its `threadId` saved with it).
    let reopened = r.d.act(cx, |ws, window, cx| ws.reload_pane_for_test(&pane_id, window, cx)).unwrap_or(false);
    r.d.frames(200, cx).await;
    let Some(pane) = r.pane(cx) else {
        r.d.ok("the chat pane comes back", false, "no pane");
        r.d.summary();
        return;
    };
    let restored = r.d.until(5000, cx, |cx| r.record(&pane, cx).is_some_and(|t| t.messages.len() == messages_before)).await.is_some();
    r.d.ok("after a restart the chat reopens from the store", reopened && restored, format!("{messages_before} messages"));
    r.send(&pane, "THREAD TURNS again", cx).await;
    let resumed = r.idle_with(&pane, 5, 5000, cx).await;
    let record = r.record(&pane, cx);
    let resumed_ok = record.as_ref().is_some_and(|t| t.meta.provider_thread_id == codex_thread && !t.activities.iter().any(|a| a.kind == ActivityKind::Notice))
        && r.log().iter().any(|e| e["method"] == "thread/resume" && Some(e["params"]["threadId"].as_str().unwrap_or("")) == codex_thread.as_deref());
    r.d.ok("and resumes its Codex thread", resumed && resumed_ok, format!("{:?}", record.map(|t| t.meta.provider_thread_id)));
    r.d.shot("resumed", r.bounds(&pane, cx), cx).await;

    if perf {
        perf_steps(&mut r, &pane, cx).await;
    }
    if steps.contains("claude") || steps.contains("all") {
        claude_steps(&mut r, &pane, cx).await;
    }
    r.d.summary();
}

/// The plan's targets that M1 touches (docs/native-chat.md, Performance targets).
async fn perf_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    use super::perf;
    // Open the 1,000-turn chat: the load on the persistence thread, then the first frame.
    let big = "b16a0000-0000-4000-8000-000000001000".to_owned();
    let open = big.clone();
    perf::take();
    let started = Instant::now();
    pane.update(cx, |pane, cx| pane.open_thread(Some(open), cx));
    let opened = cx.update(|cx| pane.read(cx).hub().clone());
    let loaded_at = r.d.until(10_000, cx, |cx| cx.update(|cx| opened.read(cx).service.engine().thread(&big).is_some())).await;
    let (_, before) = perf::take();
    let frame = Instant::now();
    r.d.draw();
    let first_frame = frame.elapsed().as_secs_f64() * 1000.;
    let (work, shaped) = perf::take();
    let rows = cx.update(|cx| pane.read(cx).row_count());
    log::info!("chat: perf open: 1,000 turns loaded in {:?} (background), first frame {first_frame:.2} ms with {work:.2} ms of chat work, {shaped} lines shaped, {rows} rows ({before} shaped before)", loaded_at.unwrap_or_default());
    let bytes = std::fs::metadata(chat_store::ThreadStore::open(&scratch_dir().join("store"), &r.vault.to_string_lossy()).unwrap().dir().join(format!("threads/{big}.json"))).map(|m| m.len()).unwrap_or(0);
    r.d.ok("the 1,000-turn chat opens: first frame's chat work under 8 ms", loaded_at.is_some() && work < 8.3, format!("{work:.2} ms, {bytes} bytes, load {:?}, {}", loaded_at, started.elapsed().as_millis()));
    r.d.shot("big", r.bounds(pane, cx), cx).await;

    // Scrolling it from the end to the start.
    let bounds = r.bounds(pane, cx).unwrap_or_default();
    let at = bounds.center();
    let (mut works, mut draws) = (Vec::new(), Vec::new());
    for _ in 0..240 {
        let event = PlatformInput::ScrollWheel(ScrollWheelEvent { position: at, delta: ScrollDelta::Pixels(point(px(0.), px(120.))), modifiers: Modifiers::default(), touch_phase: TouchPhase::Moved });
        r.d.with_window(cx, |window, cx| {
            window.dispatch_event(event, cx);
        });
        perf::take();
        let frame = Instant::now();
        r.d.draw();
        draws.push(frame.elapsed().as_secs_f64() * 1000.);
        works.push(perf::take().0);
        r.d.wait(4, cx).await;
    }
    let top = cx.update(|cx| pane.read(cx).list_state().logical_scroll_top().item_ix);
    log::info!("chat: perf scroll: chat work {} ; whole draw {} ; reached row {top}", stats(&works), stats(&draws));
    let p95 = |v: &[f64]| {
        let mut s = v.to_vec();
        s.sort_by(f64::total_cmp);
        s[(s.len() * 95) / 100]
    };
    r.d.ok("scrolling: chat work p95 under 4 ms", p95(&works) < 4.0, stats(&works));

    // A fast stream: 200 tokens a second into a long reply, following the tail.
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    r.d.frames(100, cx).await;
    r.send(pane, "SPEED=200 WORDS=5000", cx).await;
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.meta.status == ThreadStatus::Running)).await;
    let (mut works, mut draws) = (Vec::new(), Vec::new());
    let started = Instant::now();
    perf::take();
    super::perf::take_buckets();
    let mut shaped_lines = Vec::new();
    while started.elapsed() < Duration::from_secs(12) {
        r.d.wait(8, cx).await;
        perf::take();
        let frame = Instant::now();
        r.d.draw();
        draws.push(frame.elapsed().as_secs_f64() * 1000.);
        let (work, shaped) = perf::take();
        works.push(work);
        shaped_lines.push(shaped as f64);
    }
    log::info!("chat: perf stream lines shaped per frame: {}", stats(&shaped_lines));
    log::info!("chat: perf stream buckets (ms over the run): {:?}", super::perf::take_buckets());
    let words = r.record(pane, cx).and_then(|t| t.messages.last().map(|m| m.text.split_whitespace().count())).unwrap_or(0);
    let following = cx.update(|cx| pane.read(cx).list_state().is_following_tail());
    log::info!("chat: perf stream (200 tokens/s, {words} words after 12 s): chat work {} ; whole draw {} ; following {following}", stats(&works), stats(&draws));
    r.d.ok("streaming 200 tokens/s: chat work per frame p95 under 1 ms", p95(&works) < 1.0, stats(&works));
    r.d.ok("the list follows the tail while it streams", following, "not following");
    r.d.shot("stream", r.bounds(pane, cx), cx).await;
    pane.update(cx, |pane, cx| pane.stop(cx));
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some_and(|t| !t.meta.status.busy())).await;
}

/// Claude Code (M2), against `fake-claude`.
async fn claude_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    use chat_model::models;
    let log_file = scratch_dir().join("claude.jsonl");
    let entries = |kind: &str| -> Vec<serde_json::Value> {
        std::fs::read_to_string(&log_file).unwrap_or_default().lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).filter(|e| e["type"] == kind).collect()
    };
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    let ready = r.d.until(5000, cx, |cx| cx.update(|cx| hub.read(cx).service.claude.state == ProviderState::Ready)).await.is_some();
    let ids = cx.update(|cx| hub.read(cx).service.claude.models.iter().map(|m| m.id.clone()).collect::<Vec<_>>());
    r.d.ok("Claude Code is found and lists its models", ready && ids == ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-4-5"], format!("{ids:?}"));

    // ---- the dropup: rail, search, favourites ----
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    r.d.frames(100, cx).await;
    let picker = cx.update(|cx| pane.read(cx).picker.clone());
    let open_picker = |r: &Run, cx: &mut AsyncApp| {
        let pane = pane.clone();
        r.d.with_window(cx, |window, cx| pane.update(cx, |pane, cx| pane.toggle_picker(window, cx)));
    };
    open_picker(r, cx);
    r.d.frames(150, cx).await;
    let rows = |cx: &mut AsyncApp| cx.update(|cx| picker.read(cx).rows(cx).into_iter().map(|(p, m)| (p, m.id)).collect::<Vec<_>>());
    let open = cx.update(|cx| picker.read(cx).is_open());
    let shown = rows(cx);
    r.d.ok("the model dropup opens on the chat's provider", open && shown.iter().map(|(_, id)| id.as_str()).eq(["fake-model", "fake-large"]), format!("{shown:?}"));
    picker.update(cx, |picker, cx| picker.show_section(Some(ProviderId::Claude), cx));
    r.d.frames(100, cx).await;
    let shown = rows(cx);
    r.d.ok("the rail shows Claude's models", shown.iter().all(|(p, _)| *p == ProviderId::Claude) && shown.len() == 3, format!("{shown:?}"));
    r.d.shot("picker", r.bounds(pane, cx), cx).await;
    r.d.type_text("son");
    r.d.frames(150, cx).await;
    let found = rows(cx);
    r.d.ok("search looks through every provider", found == [(ProviderId::Claude, "claude-sonnet-5-5".to_owned())], format!("{found:?}"));
    {
        let picker = picker.clone();
        r.d.with_window(cx, |window, cx| picker.update(cx, |picker, cx| picker.clear_search(window, cx)));
    }
    picker.update(cx, |picker, cx| {
        picker.toggle_favorite(ProviderId::Claude, "claude-sonnet-5-5", cx);
        picker.show_section(None, cx);
    });
    r.d.frames(150, cx).await;
    let favorites = rows(cx);
    let saved = std::fs::read_to_string(scratch_dir().join("store/chat-favorite-models.json")).unwrap_or_default();
    r.d.ok("a starred model is kept under Favourites (in the scratch store)", favorites == [(ProviderId::Claude, "claude-sonnet-5-5".to_owned())] && saved.contains("claude:claude-sonnet-5-5"), format!("{favorites:?} {saved}"));
    r.d.shot("picker-favorites", r.bounds(pane, cx), cx).await;

    // ---- choosing Claude starts its session; so does the composer's focus ----
    let launches = entries("launch").len();
    picker.update(cx, |picker, cx| {
        picker.show_section(Some(ProviderId::Claude), cx);
        picker.pick(0, cx);
    });
    let thread = |cx: &mut AsyncApp| cx.update(|cx| pane.read(cx).thread_id().map(str::to_owned));
    let started = r
        .d
        .until(5000, cx, |cx| {
            let id = thread(cx);
            id.is_some_and(|id| cx.update(|cx| hub.read(cx).service.engine().thread(&id).is_some_and(|t| t.record.meta.provider_thread_id.is_some())))
        })
        .await;
    let record = r.record(pane, cx);
    let settings = record.as_ref().map(|t| t.meta.settings.clone());
    r.d.ok(
        "choosing a Claude model starts its session before the first message",
        started.is_some() && record.as_ref().is_some_and(|t| t.messages.is_empty()) && settings.as_ref().is_some_and(|s| s.provider() == ProviderId::Claude && s.model.as_deref() == Some("claude-opus-5-5")) && entries("launch").len() == launches + 1,
        format!("{started:?} {settings:?}"),
    );
    // The composer loses focus (to the pane), a new chat opens, and the composer gains it again.
    {
        let pane = pane.clone();
        r.d.with_window(cx, |window, cx| {
            let handle = pane.read(cx).focus_handle.clone();
            window.focus(&handle, cx);
        });
    }
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    r.d.frames(100, cx).await;
    r.focus(pane, cx);
    let focused = r.d.until(5000, cx, |_| entries("launch").len() == launches + 2).await;
    r.d.ok("focusing a new Claude chat's composer starts its session", focused.is_some() && r.record(pane, cx).is_some_and(|t| t.messages.is_empty()), format!("{} launches", entries("launch").len() - launches));
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.meta.provider_thread_id.is_some())).await;
    r.d.frames(300, cx).await;

    // ---- the first Send takes that session ----
    let before = entries("launch").len();
    let sent = Instant::now();
    r.send(pane, "Hello garden", cx).await;
    let first = r.d.until(8000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.messages.iter().any(|m| m.role == Role::Assistant))).await;
    let replied = r.idle_with(pane, 1, 8000, cx).await;
    let reply = r.record(pane, cx).and_then(|t| t.messages.iter().rev().find(|m| m.role == Role::Assistant).map(|m| m.text.clone()));
    log::info!("chat: claude first reply text {:?} after Enter (session started before)", first.map(|_| sent.elapsed()));
    r.d.ok(
        "the first Send uses the started session; the reply streams in",
        replied && reply.as_deref() == Some("Claude received “Hello garden” on claude-opus-5-5[1m].") && entries("launch").len() == before,
        format!("{reply:?}, {} new launches", entries("launch").len() - before),
    );
    r.d.shot("claude", r.bounds(pane, cx), cx).await;

    // ---- the provider is fixed; traits; a live switch; a restart for a launch flag ----
    open_picker(r, cx);
    r.d.frames(100, cx).await;
    let blocked = picker.update(cx, |picker, cx| {
        picker.show_section(Some(ProviderId::Codex), cx);
        let picked = picker.pick(0, cx);
        picker.close(cx);
        picked
    });
    let provider = r.record(pane, cx).map(|t| t.meta.settings.provider());
    r.d.ok("the provider is fixed after the first message", !blocked && provider == Some(ProviderId::Claude), format!("{blocked} {provider:?}"));
    let settings = r.record(pane, cx).map(|t| t.meta.settings.clone()).unwrap_or_default();
    let label = cx.update(|cx| {
        let catalog = hub.read(cx).service.claude.models.clone();
        models::traits_label(&models::traits(ProviderId::Claude, &settings, models::chosen(&settings, &catalog)))
    });
    r.d.ok("Opus's traits read Medium · 1M", label == "Medium · 1M", &label);
    let launches = entries("launch").len();
    pane.update(cx, |pane, cx| pane.configure_for_test(SettingsPatch { model: Some(Some("claude-sonnet-5-5".into())), ..Default::default() }, cx));
    let switched = r.d.until(5000, cx, |_| entries("control").iter().any(|c| c["subtype"] == "set_model" && c["request"]["model"] == "claude-sonnet-5-5")).await;
    r.d.ok("the model switches live, without a restart", switched.is_some() && entries("launch").len() == launches, format!("{switched:?}"));
    let session = r.record(pane, cx).and_then(|t| t.meta.provider_thread_id);
    pane.update(cx, |pane, cx| pane.configure_for_test(SettingsPatch { effort: Some(Some("high".into())), ..Default::default() }, cx));
    let restarted = r.d.until(5000, cx, |_| entries("launch").len() == launches + 1).await;
    let relaunch = entries("launch").pop().unwrap_or_default();
    r.d.ok(
        "effort restarts the session, resuming it",
        restarted.is_some() && relaunch["effort"] == "high" && relaunch["resume"].as_str() == session.as_deref() && relaunch["model"] == "claude-sonnet-5-5",
        format!("{relaunch}"),
    );

    // ---- an approval ----
    r.send(pane, "RUN BASH please", cx).await;
    let asked = r.d.until(5000, cx, |cx| !r.approvals(pane, cx).is_empty()).await.is_some();
    let approval = r.approvals(pane, cx).first().cloned();
    r.d.ok("Claude's approval waits above the composer", asked && approval.as_ref().is_some_and(|a| a.kind == ApprovalKind::Command && a.command.as_deref() == Some("ls Ideas 0")), format!("{approval:?}"));
    r.d.shot("claude-approval", r.bounds(pane, cx), cx).await;
    if let Some(approval) = approval {
        pane.update(cx, |pane, cx| pane.respond(approval.request_id.clone(), ApprovalDecision::Accept, cx));
    }
    let answered = r.idle_with(pane, 3, 5000, cx).await;
    let last = r.record(pane, cx).and_then(|t| t.messages.last().map(|m| m.text.clone()));
    r.d.ok("allowing it lets the command run", answered && last.as_deref() == Some("The folder contains Garden.md."), format!("{last:?}"));
}
