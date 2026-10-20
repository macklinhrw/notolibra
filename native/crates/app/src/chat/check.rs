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

/// A reply with a table, a callout and formulas (`replies` step).
pub const RICH_REPLY: &str = "## Results\n\n| Plant | Water | Light |\n| --- | :-: | --: |\n| Fern | **weekly** | shade |\n| Cactus | monthly | sun |\n\n> [!tip] Gardening rule\n> Water the roots, not the leaves.\n\nThe growth rate is $r = \\frac{\\Delta h}{\\Delta t}$ per week.\n\n$$\nE = mc^2\n$$\n\nCopy this sentence exactly, then a few more words.\n\nSee [[Ideas/Garden|the garden note]] for more, or [the first page](https://example.invalid/one) and [the second](https://example.invalid/two).";

/// A finished chat whose reply is [`RICH_REPLY`].
fn rich_thread(vault: &str) -> ThreadRecord {
    let at = 1_760_500_000_000i64;
    let message = |id: &str, role: Role, text: &str, created_at: i64| Arc::new(ChatMessage { id: id.into(), role, text: text.into(), created_at, turn_id: Some("rich-turn".into()), streaming: None, steer: None, context: None, workspace: None, images: None });
    let meta: ThreadMeta = serde_json::from_value(json!({ "id": "41c40000-0000-4000-8000-000000000001", "vault": vault, "title": "Rich reply", "createdAt": at, "updatedAt": at + 5000,
        "settings": { "mode": "approval-required" }, "status": "idle", "linksMigrated": true, "note": { "path": "Conversations/rich.md", "through": at + 5000 } }))
    .unwrap();
    ThreadRecord {
        meta,
        messages: vec![message("rich-u", Role::User, "Show me **everything** you can draw.", at), message("assistant:rich-a", Role::Assistant, RICH_REPLY, at + 2000)],
        activities: Vec::new(),
        turns: vec![ChatTurn { id: "rich-turn".into(), started_at: at, completed_at: Some(at + 3000), state: TurnState::Completed, error: None, kind: None, anchor: None }],
    }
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

const LONG_CHAT: &str = "10c10000-0000-4000-8000-000000000001";

/// A Claude chat 150k tokens full, last used two hours ago: the resume banner's case.
fn long_claude_thread(vault: &str) -> ThreadRecord {
    let at = now() - 2 * 3_600_000;
    let message = |id: &str, role: Role, text: &str, created_at: i64| Arc::new(ChatMessage { id: id.into(), role, text: text.into(), created_at, turn_id: Some("long-turn".into()), streaming: None, steer: None, context: None, workspace: None, images: None });
    let meta: ThreadMeta = serde_json::from_value(json!({ "id": LONG_CHAT, "vault": vault, "title": "A long Claude chat", "createdAt": at - 60_000, "updatedAt": at,
        "settings": { "mode": "approval-required", "provider": "claude", "model": "claude-opus-5-5" }, "status": "idle", "linksMigrated": true,
        "usage": { "used": 150_000, "max": 1_000_000, "at": at } }))
    .unwrap();
    ThreadRecord {
        meta,
        messages: vec![message("long-u", Role::User, "Read everything in the garden.", at - 60_000), message("assistant:long-a", Role::Assistant, "Done: the garden holds many notes.", at - 30_000)],
        activities: Vec::new(),
        turns: vec![ChatTurn { id: "long-turn".into(), started_at: at - 60_000, completed_at: Some(at), state: TurnState::Completed, error: None, kind: None, anchor: None }],
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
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
    {
        let store = chat_store::ThreadStore::open(&store, &vault_key).unwrap();
        let _ = store.snapshot(&rich_thread(&vault_key));
        if perf {
            let _ = store.snapshot(&big_thread(&vault_key));
        }
        if steps.contains("controls") || steps.contains("all") {
            let _ = store.snapshot(&long_claude_thread(&vault_key));
        }
    }
    // Copies go to an in-process clipboard, never the system's.
    crate::app_clipboard::use_test_clipboard();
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
        // Codex thread histories on disk, so a forked chat's process finds its source's.
        std::env::set_var("FAKE_CODEX_HOME", scratch.join("codex-threads"));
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
    // New chats start on Claude until a model is used; these steps start on Codex.
    let fresh = cx.update(|cx| pane.read(cx).settings_for_test(cx));
    r.d.ok("a new chat starts on Claude's default before any model is used", fresh.provider() == ProviderId::Claude && fresh.model.is_none(), format!("{fresh:?}"));
    super::model_picker::remember_model(&ChatSettings { provider: Some(ProviderId::Codex), ..Default::default() });
    if steps == "controls" {
        controls_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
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
    let rows = cx.update(|cx| pane.read(cx).row_kinds());
    r.d.ok("its timeline shows the question, the work folded behind “Worked for”, and the reply", rows == ["user", "fold:Worked for 5.0s", "assistant"], format!("{rows:?}"));
    r.d.shot("imported", r.bounds(&pane, cx), cx).await;
    // Opening the fold shows the step, its file as a chip.
    let turn = cx.update(|cx| pane.read(cx).turn_of_fold(0)).unwrap_or_default();
    pane.update(cx, |pane, cx| pane.toggle_fold(&turn, cx));
    r.d.frames(150, cx).await;
    let rows = cx.update(|cx| pane.read(cx).row_kinds());
    let titled = chat_model::timeline::path_title("Read Garden.md", &["Ideas/Garden.md".to_owned()]);
    r.d.ok("a click opens the fold: its steps show, titled beside their file chips", rows == ["user", "fold:Worked for 5.0s (open)", "work:1", "assistant"] && titled == "Read", format!("{rows:?} {titled}"));
    r.d.shot("fold-open", r.bounds(&pane, cx), cx).await;
    pane.update(cx, |pane, cx| pane.toggle_fold(&turn, cx));
    r.d.frames(100, cx).await;
    let rows = cx.update(|cx| pane.read(cx).row_kinds());
    r.d.ok("and closes it again", rows == ["user", "fold:Worked for 5.0s", "assistant"], format!("{rows:?}"));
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
    r.d.key(51, "\u{7f}", 0);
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
    r.d.frames(100, cx).await;
    let rows = cx.update(|cx| pane.read(cx).row_kinds());
    let folded = rows.len() == 5 && rows[..3] == ["user", "assistant", "user"] && rows[3].starts_with("fold:Worked for ") && rows[4] == "assistant";
    r.d.ok("the finished turn folds its step and first reply behind “Worked for”", folded, format!("{rows:?}"));
    r.d.shot("folded", r.bounds(&pane, cx), cx).await;

    // ---- Stop ----
    r.send(&pane, "SLOW", cx).await;
    let streaming = r.d.until(5000, cx, |cx| r.record(&pane, cx).and_then(|t| t.messages.last().cloned()).is_some_and(|m| m.role == Role::Assistant && m.text.contains(". . . ."))).await.is_some();
    let rows = cx.update(|cx| pane.read(cx).row_kinds());
    let label = cx.update(|cx| pane.read(cx).working_label(cx));
    let working = rows.iter().rposition(|k| k == "user").is_some_and(|u| rows.get(u + 1).map(String::as_str) == Some("working"));
    r.d.ok("the live turn shows “Working for …” under your message", working && label.as_deref().is_some_and(|l| l.starts_with("Working for ") && l.ends_with('s')), format!("{rows:?} {label:?}"));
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

    replies_steps(&mut r, &pane, cx).await;
    context_steps(&mut r, &pane, cx).await;
    terminal_steps(&mut r, &pane, cx).await;

    if perf {
        perf_steps(&mut r, &pane, cx).await;
    }
    if steps.contains("claude") || steps.contains("all") {
        claude_steps(&mut r, &pane, cx).await;
    }
    if steps.contains("all") {
        controls_steps(&mut r, &pane, cx).await;
    }
    r.d.summary();
}

fn mouse(r: &Run, event: PlatformInput, cx: &mut AsyncApp) {
    r.d.with_window(cx, |window, cx| {
        window.dispatch_event(event, cx);
    });
    r.d.draw();
}

/// Presses at `from`, drags to `to` and lets go, in process (no window-server events).
async fn drag(r: &Run, from: Point<Pixels>, to: Point<Pixels>, clicks: usize, cx: &mut AsyncApp) {
    let modifiers = Modifiers::default();
    mouse(r, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: from, modifiers, click_count: clicks, first_mouse: false }), cx);
    if from != to {
        let middle = point((from.x + to.x) / 2., (from.y + to.y) / 2.);
        for position in [middle, to] {
            mouse(r, PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: Some(MouseButton::Left), modifiers }), cx);
        }
    }
    mouse(r, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: to, modifiers, click_count: clicks }), cx);
    r.d.frames(60, cx).await;
}

/// Replies: tables, callouts and formulas drawn as notes draw them;
/// selecting, ⌘C and the copy button (into the in-process clipboard).
async fn replies_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let rich = "41c40000-0000-4000-8000-000000000001".to_owned();
    let open = rich.clone();
    pane.update(cx, |pane, cx| pane.open_thread(Some(open), cx));
    r.d.until(3000, cx, |cx| r.record(pane, cx).is_some()).await;
    r.d.frames(300, cx).await;
    let reply = "assistant:rich-a";
    let doc = cx.update(|cx| pane.read(cx).message_doc(reply));
    let kinds = doc.as_ref().map(|d| d.borrow().rendered_kinds()).unwrap_or_default();
    r.d.ok("a reply draws its table, callout and formulas as notes do", ["table", "callout", "inline-math", "math"].iter().all(|k| kinds.contains(k)), format!("{kinds:?}"));
    r.d.shot("rich", r.bounds(pane, cx), cx).await;
    let Some(doc) = doc else { return };

    // A drag across words selects their Markdown; ⌘C copies it.
    let wanted = "Copy this sentence";
    let start = RICH_REPLY.find(wanted).unwrap_or(0) as u32;
    let points = (doc.borrow().point_for(start), doc.borrow().point_for(start + wanted.len() as u32));
    if let (Some(from), Some(to)) = points {
        drag(r, from, to, 1, cx).await;
    }
    let selected = cx.update(|cx| pane.read(cx).selection());
    r.d.ok("dragging over a reply selects its text", selected.as_ref().is_some_and(|(m, t)| m == reply && t == wanted), format!("{selected:?} from {points:?}"));
    r.d.shot("selection", r.bounds(pane, cx), cx).await;
    r.d.key(8, "c", crate::code::check::CMD);
    r.d.frames(50, cx).await;
    let copied = crate::app_clipboard::test_copied().last().and_then(|item| item.text());
    r.d.ok("⌘C copies the selection's Markdown", copied.as_deref() == Some(wanted), format!("{copied:?}"));

    // A double click selects a word.
    let word = RICH_REPLY.find("sentence").unwrap_or(0) as u32 + 3;
    let at = doc.borrow().point_for(word);
    if let Some(at) = at {
        drag(r, at, at, 2, cx).await;
    }
    let selected = cx.update(|cx| pane.read(cx).selection());
    r.d.ok("a double click selects a word", selected.as_ref().is_some_and(|(_, t)| t == "sentence"), format!("{selected:?}"));

    // Across the formula and the table: their source comes with it.
    let (a, b) = (RICH_REPLY.find("| Plant").unwrap_or(0) as u32, RICH_REPLY.find("per week").unwrap_or(0) as u32);
    let points = (doc.borrow().point_for(a), doc.borrow().point_for(b));
    if let (Some(from), Some(to)) = points {
        drag(r, from, to, 1, cx).await;
    }
    let selected = cx.update(|cx| pane.read(cx).selection()).map(|(_, t)| t).unwrap_or_default();
    r.d.ok("a selection over a table and a formula copies their Markdown", selected.starts_with("| Plant") && selected.contains("[!tip]") && selected.contains("\\frac") && selected.ends_with("$ "), format!("{selected:?}"));

    // A press outside the messages clears it.
    if let Some(bounds) = r.bounds(pane, cx) {
        let empty = point(bounds.left() + px(8.), bounds.top() + px(60.));
        drag(r, empty, empty, 1, cx).await;
    }
    let cleared = cx.update(|cx| pane.read(cx).selection()).is_none();
    r.d.ok("a press elsewhere clears the selection", cleared, "still selected");

    // The copy button copies the whole message.
    let message = r.record(pane, cx).and_then(|t| t.messages.iter().find(|m| m.id == reply).map(|m| (**m).clone()));
    if let Some(message) = message {
        pane.update(cx, |pane, cx| pane.copy_message(&message, cx));
    }
    r.d.frames(50, cx).await;
    let copied = crate::app_clipboard::test_copied().last().and_then(|item| item.text());
    r.d.ok("a message's copy button copies its Markdown", copied.as_deref() == Some(RICH_REPLY), format!("{:?}", copied.map(|c| c.len())));

    // A click on a wiki link opens its note beside the chat, also while
    // the message holds a selection (that click panicked: the message stayed
    // borrowed while the selection cleared).
    let chat = r.d.read(cx, |ws, _| ws.active_pane());
    let word = doc.borrow().point_for(RICH_REPLY.find("sentence").unwrap_or(0) as u32 + 3);
    if let Some(at) = word {
        drag(r, at, at, 2, cx).await;
    }
    let held = cx.update(|cx| pane.read(cx).selection()).is_some();
    let link = RICH_REPLY.find("[[Ideas").unwrap_or(0) as u32;
    let at = doc.borrow().point_for(link);
    if let Some(at) = at {
        let at = point(at.x + px(6.), at.y);
        let rects = doc.borrow().link_rects_for_test();
        r.d.ok("a link shows the pointing hand", rects.iter().any(|rect| rect.contains(&at)), format!("{at:?} {rects:?}"));
        drag(r, at, at, 1, cx).await;
    }
    r.d.ok("the selection held before the link's click", held, "nothing selected");
    let garden = |cx: &mut AsyncApp| r.d.read(cx, |ws, _| ws.active_pane().filter(|id| ws.pane(id).and_then(|p| p.resource.as_deref()) == Some("Ideas/Garden.md")));
    r.d.until(3000, cx, |cx| garden(cx).is_some()).await;
    let opened = garden(cx);
    let selected = cx.update(|cx| pane.read(cx).selection());
    r.d.ok("a click on a link opens its note and selects nothing", opened.is_some() && selected.is_none(), format!("{opened:?} {selected:?}"));
    if let Some(note) = opened {
        r.d.act(cx, |ws, window, cx| ws.close(&note, window, cx));
    }
    if let Some(chat) = chat.clone() {
        r.d.act(cx, |ws, window, cx| ws.activate(&chat, true, window, cx));
    }
    r.d.frames(100, cx).await;

    // Web links open new tabs: the page already open keeps its address.
    let before = pages(r, cx);
    for (n, (label, url)) in [("[the first page]", "https://example.invalid/one"), ("[the second]", "https://example.invalid/two")].into_iter().enumerate() {
        if let Some(chat) = chat.clone() {
            r.d.act(cx, |ws, window, cx| ws.activate(&chat, true, window, cx));
            r.d.frames(60, cx).await;
        }
        let Some(at) = doc.borrow().point_for(RICH_REPLY.find(label).unwrap_or(0) as u32) else { continue };
        drag(r, point(at.x + px(6.), at.y), point(at.x + px(6.), at.y), 1, cx).await;
        r.d.until(3000, cx, |cx| pages(r, cx).iter().any(|(_, u)| u == url)).await;
        let after = pages(r, cx);
        let kept = before.iter().all(|page| after.contains(page));
        r.d.ok(&format!("web link {} opens a new tab, the open page kept", n + 1), after.len() == before.len() + n + 1 && kept && after.iter().any(|(_, u)| u == url), format!("{before:?} → {after:?}"));
    }
    for (id, url) in pages(r, cx) {
        if url.starts_with("https://example.invalid/") {
            r.d.act(cx, |ws, window, cx| ws.close(&id, window, cx));
        }
    }
    if let Some(chat) = chat {
        r.d.act(cx, |ws, window, cx| ws.activate(&chat, true, window, cx));
    }
    r.d.frames(100, cx).await;
}

/// The web pages open: (pane, address).
fn pages(r: &Run, cx: &mut AsyncApp) -> Vec<(String, String)> {
    r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().filter_map(|id| ws.pane(&id).filter(|p| p.kind == "browser").map(|p| (id.clone(), p.resource.clone().unwrap_or_default()))).collect())
}

/// A small PNG, as a pasted screenshot would be.
fn png(shade: u8) -> Vec<u8> {
    let image = image::RgbaImage::from_pixel(64, 48, image::Rgba([shade, 120, 200, 255]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png).expect("a PNG");
    bytes.into_inner()
}

/// Context (M3): `@` and its menu, chips on the baseline, live references
/// captured at send, images pasted and dropped, ⌘L from a note and code.
async fn context_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    r.d.frames(100, cx).await;
    // `@` opens the menu: the vault's notes, matched as you type.
    r.focus(pane, cx);
    r.d.type_text("Compare @");
    let listed = r.d.until(4000, cx, |cx| cx.update(|cx| pane.read(cx).menu_rows()).is_some_and(|rows| rows.iter().any(|p| p == "Ideas/Garden.md") && rows.iter().any(|p| p == "Welcome.md"))).await.is_some();
    let rows = cx.update(|cx| pane.read(cx).menu_rows());
    r.d.ok("typing @ opens the menu of the vault's notes", listed, format!("{rows:?}"));
    r.d.shot("mention-menu", r.bounds(pane, cx), cx).await;
    r.d.type_text("gar");
    r.d.frames(100, cx).await;
    let rows = cx.update(|cx| pane.read(cx).menu_rows()).unwrap_or_default();
    r.d.ok("it narrows as you type", rows.first().map(String::as_str) == Some("Ideas/Garden.md"), format!("{rows:?}"));
    r.d.key(36, "\r", 0);
    r.d.frames(100, cx).await;
    let text = r.composer_text(pane, cx);
    let records = cx.update(|cx| pane.read(cx).draft_records(cx));
    let chip = text.starts_with("Compare [Garden](brain-context://v1/note/note_") && text.ends_with(") ") && records.len() == 1 && records[0].text("path") == Some("Ideas/Garden.md");
    r.d.ok("↵ attaches the note as a chip in the prompt", chip && cx.update(|cx| pane.read(cx).menu_rows()).is_none(), format!("{text:?} {records:?}"));
    r.d.type_text("and ");
    r.d.frames(50, cx).await;
    r.d.shot("chips", r.bounds(pane, cx), cx).await;
    // A second chip from the vault, through the menu's mouse-free path: Esc closes it.
    r.d.type_text("@wel");
    r.d.until(2000, cx, |cx| cx.update(|cx| pane.read(cx).menu_rows()).is_some_and(|rows| rows.first().map(String::as_str) == Some("Welcome.md"))).await;
    r.d.key(53, "\u{1b}", 0);
    r.d.frames(50, cx).await;
    let closed = cx.update(|cx| pane.read(cx).menu_rows()).is_none();
    r.d.ok("Esc closes the menu, leaving the text", closed && r.composer_text(pane, cx).ends_with("and @wel"), r.composer_text(pane, cx));
    for _ in 0..4 {
        r.d.key(51, "\u{7f}", 0);
    }
    r.d.frames(50, cx).await;
    let text = r.composer_text(pane, cx);
    r.d.ok("backspace takes the @ query back out", text.ends_with("and "), format!("{text:?}"));
    // A chip is one character to the caret: one backspace takes it whole.
    for _ in 0..6 {
        r.d.key(51, "\u{7f}", 0);
    }
    r.d.frames(50, cx).await;
    let text = r.composer_text(pane, cx);
    r.d.ok("backspace deletes a chip whole", text == "Compare ", format!("{text:?}"));
    r.d.type_text("@gar");
    r.d.until(2000, cx, |cx| cx.update(|cx| pane.read(cx).menu_rows()).is_some_and(|rows| rows.first().map(String::as_str) == Some("Ideas/Garden.md"))).await;
    r.d.key(36, "\r", 0);
    r.d.type_text("and ");
    // Images: pasted (the in-process clipboard) and dropped.
    crate::app_clipboard::set_test_item(ClipboardItem { entries: vec![ClipboardEntry::Image(Image::from_bytes(ImageFormat::Png, png(40)))] });
    r.d.key(9, "v", crate::code::check::CMD);
    r.d.frames(50, cx).await;
    let dropped = scratch_dir().join("Dropped.png");
    let _ = std::fs::write(&dropped, png(200));
    let not_image = scratch_dir().join("notes.png");
    let _ = std::fs::write(&not_image, b"not a picture");
    pane.update(cx, |pane, cx| pane.add_image_files(&[dropped.clone(), not_image.clone()], cx));
    r.d.frames(100, cx).await;
    let images = cx.update(|cx| pane.read(cx).draft_images());
    let error = cx.update(|cx| pane.read(cx).image_error());
    r.d.ok("pasted and dropped images wait in the composer; other files are refused", images == ["Pasted image.png", "Dropped.png"] && error.as_deref() == Some("notes.png isn’t a PNG, JPEG, GIF or WebP image."), format!("{images:?} {error:?}"));
    r.d.shot("composer-images", r.bounds(pane, cx), cx).await;
    // Sending: the chip's note is captured then, the images go as files.
    r.d.type_text("what grows?");
    r.d.key(36, "\r", 0);
    let replied = r.idle_with(pane, 1, 8000, cx).await;
    let record = r.record(pane, cx);
    let sent = record.as_ref().and_then(|t| t.messages.iter().find(|m| m.role == Role::User)).cloned();
    let context = sent.as_ref().and_then(|m| m.context.clone()).unwrap_or_default();
    let captured = context.first().and_then(|c| c.object("capture")).and_then(|c| c.get("content")).and_then(|c| c.as_str()).is_some_and(|c| c.contains("Evergreen notes are gardened"));
    let turn = r.log().into_iter().filter(|e| e["method"] == "turn/start").last();
    let projected = turn.as_ref().and_then(|t| t["params"]["input"][0]["text"].as_str().map(str::to_owned)).unwrap_or_default();
    r.d.ok(
        "sending captures the note's text and projects the chip for Codex",
        replied && captured && projected.starts_with("Compare [Note: Garden; ref=note_") && projected.contains("<context kind=\"note\"") && projected.contains("Evergreen notes are gardened"),
        format!("{projected:?}"),
    );
    let thread = record.as_ref().map(|t| t.meta.id.clone()).unwrap_or_default();
    let folder = cx.update(|cx| pane.read(cx).hub().read(cx).service.store().images_dir(&thread));
    let images = sent.as_ref().and_then(|m| m.images.clone()).unwrap_or_default();
    let inputs: Vec<String> = turn.as_ref().and_then(|t| t["params"]["input"].as_array().cloned()).unwrap_or_default().iter().filter(|i| i["type"] == "localImage").filter_map(|i| i["path"].as_str().map(str::to_owned)).collect();
    let stored = images.len() == 2 && images.iter().all(|i| folder.join(&i.file).is_file()) && inputs.len() == 2 && inputs.iter().all(|p| p.starts_with(&*folder.to_string_lossy()));
    r.d.ok("its images are stored with the chat and sent to Codex as localImage", stored, format!("{images:?} {inputs:?}"));
    r.d.frames(200, cx).await;
    let user = sent.as_ref().map(|m| m.id.clone()).unwrap_or_default();
    let doc = cx.update(|cx| pane.read(cx).message_doc(&user));
    let kinds = doc.as_ref().map(|d| d.borrow().rendered_kinds()).unwrap_or_default();
    let baseline = doc.as_ref().map(|d| d.borrow().chips_on_baseline()).unwrap_or_default();
    r.d.ok("the sent message shows its chip on the text's baseline", kinds.contains(&"chip") && baseline.0 == 1 && baseline.1 == 1, format!("{kinds:?} {baseline:?}"));
    r.d.shot("sent-context", r.bounds(pane, cx), cx).await;

    // ⌘L from a note: its selection goes to the chat as a chip.
    let note = r.vault.join("Ideas/Garden.md");
    let opened = r.d.act(cx, |ws, window, cx| ws.open_note(&note, None, crate::workspace::LinkOptions::default(), None, false, window, cx)).flatten();
    r.d.frames(400, cx).await;
    let editor = r.d.read(cx, |ws, cx| ws.first_note().map(|n| n.read(cx).editor()));
    if let (Some(id), Some(editor)) = (opened.clone(), editor.clone()) {
        r.d.act(cx, |ws, window, cx| ws.activate(&id, true, window, cx));
        let at = cx.update(|cx| editor.read(cx).text().find("Evergreen").unwrap_or(0) as u32);
        editor.update(cx, |editor, cx| editor.select_for_test(at, at + "Evergreen notes".len() as u32, cx));
        r.d.with_window(cx, |window, cx| {
            let handle = editor.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        });
        r.d.frames(100, cx).await;
        r.d.key(37, "l", crate::code::check::CMD);
        r.d.frames(200, cx).await;
    }
    let chat = r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().find_map(|id| ws.chat_view(&id)));
    let records = chat.as_ref().map(|c| cx.update(|cx| c.read(cx).draft_records(cx))).unwrap_or_default();
    let quoted = records.iter().find(|r| r.kind == "note-selection");
    let focused = chat.as_ref().is_some_and(|c| r.d.with_window(cx, |window, cx| c.read(cx).composer.focus_handle(cx).is_focused(window)).unwrap_or(false));
    r.d.ok(
        "⌘L in a note adds its selection to the chat, with its lines",
        quoted.is_some_and(|q| q.text("text") == Some("Evergreen notes") && q.text("path") == Some("Ideas/Garden.md") && chat_model::context::record_label(q) == "Garden line 3") && focused,
        format!("{records:?} focused {focused}"),
    );
    r.d.shot("add-to-chat", None, cx).await;

    // ⌘L from code: the selected lines.
    let _ = std::fs::create_dir_all(r.vault.join("scripts"));
    let _ = std::fs::write(r.vault.join("scripts/hello.py"), "def hello():\n    return 'garden'\n");
    let code = r.vault.join("scripts/hello.py");
    let opened = r.d.act(cx, |ws, window, cx| ws.open_note(&code, None, crate::workspace::LinkOptions::default(), None, false, window, cx)).flatten();
    r.d.frames(600, cx).await;
    if let Some(id) = opened {
        r.d.act(cx, |ws, window, cx| ws.activate(&id, true, window, cx));
        r.d.frames(100, cx).await;
        r.d.key(0, "a", crate::code::check::CMD);
        r.d.frames(50, cx).await;
        r.d.key(37, "l", crate::code::check::CMD);
        r.d.frames(200, cx).await;
    }
    let records = chat.as_ref().map(|c| cx.update(|cx| c.read(cx).draft_records(cx))).unwrap_or_default();
    let code = records.iter().find(|r| r.kind == "code-selection");
    r.d.ok(
        "⌘L in code adds the selected lines",
        code.is_some_and(|c| c.text("path") == Some("scripts/hello.py") && c.text("language") == Some("python") && chat_model::context::record_label(c) == "hello.py lines 1–2"),
        format!("{records:?}"),
    );
}

/// ⌘L from a terminal (no selection: the whole terminal) and `@`'s
/// terminal row; its recent output is captured when the message goes.
async fn terminal_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let opened = r.d.act(cx, |ws, window, cx| ws.open_terminal(None, window, cx)).flatten();
    let Some(id) = opened else {
        r.d.ok("a terminal opens for ⌘L", false, "no terminal");
        return;
    };
    // The shell prints a marker to find in the capture.
    let ready = r.d.until(8000, cx, |cx| r.d.read(cx, |ws, cx| ws.terminal_text_for_test(&id, cx)).is_some_and(|t| !t.is_empty())).await.is_some();
    r.d.act(cx, |ws, window, cx| ws.activate(&id, true, window, cx));
    r.d.frames(200, cx).await;
    r.d.type_text("echo garden-terminal-marker\n");
    r.d.until(5000, cx, |cx| r.d.read(cx, |ws, cx| ws.terminal_text_for_test(&id, cx)).is_some_and(|t| t.matches("garden-terminal-marker").count() >= 2)).await;
    r.d.key(37, "l", crate::code::check::CMD);
    r.d.frames(200, cx).await;
    let records = cx.update(|cx| pane.read(cx).draft_records(cx));
    let terminal = records.iter().find(|r| r.kind == "terminal").cloned();
    r.d.ok("⌘L in a terminal adds the terminal", ready && terminal.as_ref().is_some_and(|t| t.text("title") == Some("Terminal")), format!("{records:?}"));
    r.d.type_text("@term");
    r.d.until(2000, cx, |cx| cx.update(|cx| pane.read(cx).menu_rows()).is_some()).await;
    let rows = cx.update(|cx| pane.read(cx).menu_rows()).unwrap_or_default();
    r.d.ok("@ lists open terminals first", rows.first().map(String::as_str) == Some("terminal:Terminal"), format!("{rows:?}"));
    r.d.key(53, "\u{1b}", 0);
    let sent_before = r.record(pane, cx).map(|t| t.messages.len()).unwrap_or(0);
    r.d.key(36, "\r", 0);
    r.idle_with(pane, sent_before / 2 + 1, 8000, cx).await;
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.messages.len() >= sent_before + 2)).await;
    let sent = r.record(pane, cx).and_then(|t| t.messages.iter().rev().find(|m| m.role == Role::User).cloned());
    let captured = sent.as_ref().and_then(|m| m.context.as_ref()).and_then(|c| c.iter().find(|r| r.kind == "terminal").cloned());
    let text = captured.as_ref().and_then(|c| c.object("capture")).and_then(|c| c.get("text")).and_then(|t| t.as_str()).unwrap_or("").to_owned();
    r.d.ok("sending captures the terminal's recent output", text.contains("garden-terminal-marker"), format!("{captured:?}"));
    r.d.act(cx, |ws, window, cx| ws.close(&id, window, cx));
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
    // Waited for without drawing, so the first frame below is the first with the chat.
    let mut loaded_at = None;
    while started.elapsed() < Duration::from_secs(10) {
        if cx.update(|cx| opened.read(cx).service.engine().thread(&big).is_some() && pane.read(cx).row_count() > 0) {
            loaded_at = Some(started.elapsed());
            break;
        }
        r.d.wait(2, cx).await;
    }
    // Rows derived on load count toward the first frame's work.
    let (derived, before) = perf::take();
    let buckets = perf::take_buckets();
    let bucket = |name: &str| buckets.iter().find(|(n, _)| *n == name).map(|(_, ms)| *ms).unwrap_or(0.);
    log::info!("chat: perf open: rows derived in {:.2} ms ({:.2} ms of it the timeline's entries)", bucket("derive"), bucket("derive-entries"));
    let frame = Instant::now();
    r.d.draw();
    let first_frame = frame.elapsed().as_secs_f64() * 1000.;
    let (work, shaped) = perf::take();
    let work = work + derived;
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
    let started_on = r.record(pane, cx).map(|t| t.meta.settings);
    r.d.ok("a new chat starts on the model last chosen", started_on.as_ref().is_some_and(|s| s.provider() == ProviderId::Claude && s.model.as_deref() == Some("claude-opus-5-5")), format!("{started_on:?}"));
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

    // ---- a command, then an Edit of a note open in a tab (October 20, 2026: the app quit here) ----
    let videos = r.vault.join("Ideas/Videos.md");
    let _ = std::fs::write(&videos, "---\ndate: \"2026-10-20\"\ntags:\n  - unique-note\naliases: []\nrelated: \n- \"[[2026-10-20]]\"\n\n---\n# Tuesday, October 20\n---\n\n- Micrograd -> Makemore -> GPT Tokenizer -> Make GPT\n\n\nLinks\n- micrograd\n  - https://www.youtube.com/watch?v=VMj-3S1tku0\n- makemore (parts 1 through 5)\n  - https://youtu.be/PaCmpygFfXo?si=nUu9hx1SOuLreCG7\n- gpt tokenizer\n  - https://youtu.be/zduSFxRajkE?si=Y3ET_-JaLJoT9WwA\n- make gpt from scratch\n  - https://youtu.be/kCc8FmEb1nY?si=h22KCwDZYQ5zjQ9M\n- reproduce gpt2\n  - https://youtu.be/l8pRSuU81PU?si=qHAGdpW850UfOQuF\n");
    // A kept tab behind the chat, in the chat's own tab strip.
    let chat_id = r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.chat_view(id).is_some_and(|c| c == *pane)));
    let background = crate::workspace::LinkOptions { keep: true, background: true, side: false };
    let opened = r.d.act(cx, |ws, window, cx| ws.open_note(&videos, chat_id.as_deref(), background, None, false, window, cx)).flatten();
    r.d.frames(300, cx).await;
    let (_, active_kind, _) = r.d.active(cx);
    r.d.ok("the note opens as a kept tab behind the chat", opened.is_some() && active_kind == "chat", format!("{opened:?} {active_kind}"));
    let replies = r.record(pane, cx).map(|t| t.messages.iter().filter(|m| m.role == Role::Assistant).count()).unwrap_or(0);
    r.send(pane, "RUN BASH EDIT NOTE", cx).await;
    for _ in 0..2 {
        let asked = r.d.until(5000, cx, |cx| !r.approvals(pane, cx).is_empty()).await;
        if let (Some(_), Some(approval)) = (asked, r.approvals(pane, cx).first().cloned()) {
            pane.update(cx, |pane, cx| pane.respond(approval.request_id.clone(), ApprovalDecision::Accept, cx));
        }
        r.d.frames(100, cx).await;
    }
    r.d.frames(500, cx).await;
    r.d.shot("claude-edit-live", r.bounds(pane, cx), cx).await;
    let done = r.idle_with(pane, replies + 2, 8000, cx).await;
    r.d.frames(600, cx).await;
    // The tab, brought forward, shows the edit.
    if let Some(id) = opened.clone() {
        r.d.act(cx, |ws, window, cx| ws.activate(&id, false, window, cx));
    }
    r.d.frames(400, cx).await;
    let shown = opened.as_ref().and_then(|id| r.d.read(cx, |ws, cx| ws.note_view(id).map(|n| n.read(cx).editor().read(cx).text().to_owned())));
    if let Some(id) = chat_id.clone() {
        r.d.act(cx, |ws, window, cx| ws.activate(&id, false, window, cx));
    }
    let edit = r.record(pane, cx).and_then(|t| t.activities.iter().rev().find(|a| a.kind == ActivityKind::FileChange).map(|a| (a.status, a.files.clone())));
    r.d.ok(
        "after a command, an allowed Edit of an open note shows in its tab and the work log",
        done && shown.as_deref().is_some_and(|t| t.contains("Part 2: MLP — https://www.youtube.com/watch?v=TCH_1BHY58I")) && edit.as_ref().is_some_and(|(status, files)| *status == ActivityStatus::Completed && files.as_ref().is_some_and(|f| f.len() == 1)),
        format!("{done} {shown:?} {edit:?}"),
    );
    r.d.shot("claude-edit", r.bounds(pane, cx), cx).await;

    // ---- Settings → Chat's model for new chats ----
    let choices: Vec<String> = cx.update(|cx| super::model_picker::new_chat_choices(cx)).into_iter().map(|(_, label)| label).collect();
    super::model_picker::set_new_chat_setting(Some((ProviderId::Codex, "fake-large".into())));
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    let pinned = cx.update(|cx| pane.read(cx).settings_for_test(cx));
    super::model_picker::set_new_chat_setting(None);
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    let automatic = cx.update(|cx| pane.read(cx).settings_for_test(cx));
    r.d.ok(
        "a model chosen for new chats is where they start; Automatic is the last used",
        choices.len() == 6 && choices[0] == "Automatic" && pinned.provider() == ProviderId::Codex && pinned.model.as_deref() == Some("fake-large") && automatic.provider() == ProviderId::Claude && automatic.model.as_deref() == Some("claude-sonnet-5-5"),
        format!("{choices:?} {pinned:?} {automatic:?}"),
    );
}

/// The agent controls (M4, and M5's rewind and fork), with Codex unless
/// said: `/` commands and `$` skills in the `@` menu's popup, prompt
/// history, queued follow-ups and Steer, Stop handing the queue back, the
/// meter and /compact, /usage, the resume banner and Claude's auto-compact
/// size, "Edit from here" and "Fork from here".
async fn controls_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    use crate::code::check::CMD;
    let up = |r: &Run| r.d.key(126, "\u{F700}", 0);
    let down = |r: &Run| r.d.key(125, "\u{F701}", 0);
    let clear = |r: &Run| {
        r.d.key(0, "a", CMD);
        r.d.key(51, "\u{8}", 0);
    };
    let rows = |cx: &mut AsyncApp| cx.update(|cx| pane.read(cx).menu_rows());
    // A new Codex chat (the draft may be Claude's after earlier steps).
    pane.update(cx, |pane, cx| {
        pane.open_thread(None, cx);
        pane.configure_for_test(SettingsPatch { provider: Some(ProviderId::Codex), model: Some(Some("fake-model".into())), ..Default::default() }, cx);
    });
    r.d.until(5000, cx, |cx| cx.update(|cx| !pane.read(cx).hub().read(cx).service.codex.skills.is_empty())).await;
    r.d.frames(100, cx).await;

    // ---- / and $ ----
    r.focus(pane, cx);
    r.d.type_text("/");
    r.d.frames(150, cx).await;
    let shown = rows(cx).unwrap_or_default();
    r.d.ok("/ lists the commands, then the skills, in the shared menu", shown == ["/model", "/new", "/compact", "/usage", "$brain"], format!("{shown:?}"));
    r.d.shot("slash", r.bounds(pane, cx), cx).await;
    clear(r);
    r.d.type_text("Use $br");
    r.d.frames(150, cx).await;
    let shown = rows(cx).unwrap_or_default();
    r.d.key(36, "\r", 0);
    r.d.frames(100, cx).await;
    let text = r.composer_text(pane, cx);
    r.d.ok("$ lists skills; Enter writes $name", shown == ["$brain"] && text == "Use $brain ", format!("{shown:?} {text:?}"));
    r.d.type_text("the garden");
    r.d.key(36, "\r", 0);
    let sent = r.idle_with(pane, 1, 8000, cx).await;
    let turn = r.log().into_iter().filter(|e| e["method"] == "turn/start").last();
    r.d.ok("Codex gets the $skill as written", sent && turn.as_ref().is_some_and(|t| t["params"]["prompt"].as_str().is_some_and(|p| p.starts_with("Use $brain the garden"))), format!("{turn:?}"));

    // ---- prompt history ----
    r.focus(pane, cx);
    up(r);
    r.d.frames(80, cx).await;
    let recalled = r.composer_text(pane, cx);
    down(r);
    r.d.frames(80, cx).await;
    let restored = r.composer_text(pane, cx);
    r.d.ok("↑ in an empty composer recalls the last prompt; ↓ restores the draft", recalled == "Use $brain the garden" && restored.is_empty(), format!("{recalled:?} then {restored:?}"));

    // ---- queue and Steer ----
    r.send(pane, "SLOW", cx).await;
    r.d.until(5000, cx, |cx| r.record(pane, cx).and_then(|t| t.messages.last().cloned()).is_some_and(|m| m.role == Role::Assistant && m.text.contains(". . ."))).await;
    r.send(pane, "Make it short", cx).await;
    r.send(pane, "Queued later", cx).await;
    let queued: Vec<String> = r.record(pane, cx).map(|t| t.meta.queued.iter().map(|q| q.text.clone()).collect()).unwrap_or_default();
    r.d.ok("Enter while a reply runs queues the message above the composer", queued == ["Make it short", "Queued later"] && r.composer_text(pane, cx).is_empty(), format!("{queued:?}"));
    r.d.shot("queue", r.bounds(pane, cx), cx).await;
    let first = r.record(pane, cx).and_then(|t| t.meta.queued.first().map(|q| q.id.clone())).unwrap_or_default();
    pane.update(cx, |pane, cx| pane.steer_queued(&first, cx));
    let steered = r.d.until(8000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.messages.iter().any(|m| m.text == "Steered by “Make it short”."))).await.is_some();
    let drained = r.d.until(8000, cx, |cx| r.record(pane, cx).is_some_and(|t| !t.meta.status.busy() && t.meta.queued.is_empty() && t.messages.last().is_some_and(|m| m.text.starts_with("Received “Queued later”")))).await.is_some();
    r.d.ok("Steer sends it into the reply; the rest goes out when the reply ends", steered && drained, format!("{steered} {drained}"));

    // ---- Stop hands the queue back ----
    r.send(pane, "SLOW", cx).await;
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.meta.status == ThreadStatus::Running)).await;
    r.send(pane, "After the stop", cx).await;
    pane.update(cx, |pane, cx| pane.stop(cx));
    let back = r.d.until(5000, cx, |cx| r.record(pane, cx).is_some_and(|t| !t.meta.status.busy() && t.meta.queued.is_empty()) && r.composer_text(pane, cx) == "After the stop").await.is_some();
    r.d.ok("Stop puts the queue back in the composer", back, r.composer_text(pane, cx));
    r.focus(pane, cx);
    clear(r);

    // ---- the meter, /compact and /usage ----
    let usage = r.record(pane, cx).and_then(|t| t.meta.usage);
    pane.update(cx, |pane, cx| pane.toggle_meter(cx));
    r.d.shot("meter", r.bounds(pane, cx), cx).await;
    pane.update(cx, |pane, cx| pane.toggle_meter(cx));
    r.d.ok("the meter shows the context Codex reported", usage.as_ref().is_some_and(|u| u.used > 0 && u.max == Some(200_000)), format!("{usage:?}"));
    r.send(pane, "/compact", cx).await;
    let compacted = r.d.until(8000, cx, |cx| r.record(pane, cx).is_some_and(|t| !t.meta.status.busy() && t.activities.iter().any(|a| a.kind == ActivityKind::Compaction && a.title.ends_with("→ 3k tokens")))).await.is_some();
    r.d.ok("/compact runs a compaction, shown as a divider with its counts", compacted && r.log().iter().any(|e| e["method"] == "thread/compact/start"), "no compaction");
    r.d.shot("compacted", r.bounds(pane, cx), cx).await;
    r.send(pane, "/usage", cx).await;
    let limits = r.d.until(8000, cx, |cx| cx.update(|cx| matches!(pane.read(cx).hub().read(cx).service.limits, Some(chat_runtime::LimitsState::Ready(..))))).await.is_some();
    r.d.ok("/usage shows the account's limits above the composer", limits, "no limits");
    r.d.shot("usage", r.bounds(pane, cx), cx).await;
    cx.update(|cx| pane.read(cx).hub().clone()).update(cx, |hub, _| hub.service.dismiss_limits());

    // ---- Edit from here and Fork from here ----
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    r.d.frames(100, cx).await;
    for (i, text) in ["One", "Two", "Three"].iter().enumerate() {
        r.send(pane, text, cx).await;
        r.idle_with(pane, i + 1, 8000, cx).await;
    }
    r.d.until(5000, cx, |cx| r.record(pane, cx).and_then(|t| t.meta.note).is_some_and(|n| std::fs::read_to_string(r.vault.join(&n.path)).is_ok_and(|t| t.matches("## You · ").count() == 3))).await;
    let record = r.record(pane, cx).unwrap_or_else(|| unreachable!());
    let two = record.messages.iter().find(|m| m.text == "Two").map(|m| m.id.clone()).unwrap_or_default();
    let one = record.messages.iter().find(|m| m.text == "One").map(|m| m.id.clone()).unwrap_or_default();
    pane.update(cx, |pane, cx| pane.ask_rewind(&two, cx));
    r.d.shot("rewind", r.bounds(pane, cx), cx).await;
    pane.update(cx, |pane, cx| pane.rewind_to(&two, cx));
    let cut = r.d.until(5000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.messages.len() == 2)).await.is_some();
    let note = r.d.until(5000, cx, |cx| r.record(pane, cx).and_then(|t| t.meta.note).is_some_and(|n| std::fs::read_to_string(r.vault.join(&n.path)).is_ok_and(|t| t.matches("## You · ").count() == 1))).await.is_some();
    let composer = r.composer_text(pane, cx);
    r.d.ok("Edit from here cuts the chat and its note, and the message comes back to edit", cut && note && composer == "Two" && r.log().iter().any(|e| e["method"] == "thread/revert"), format!("{cut} {note} {composer:?}"));
    r.focus(pane, cx);
    clear(r);
    r.send(pane, "THREAD TURNS", cx).await;
    r.idle_with(pane, 2, 8000, cx).await;
    let remembered = r.record(pane, cx).and_then(|t| t.messages.last().map(|m| m.text.clone())).unwrap_or_default();
    r.d.ok("Codex remembers only what was kept", remembered.ends_with("Remembered: One."), &remembered);
    let source = r.record(pane, cx).map(|t| t.meta.id.clone());
    let one_id = one.clone();
    let pane_for_fork = pane.clone();
    r.d.with_window(cx, |window, cx| pane_for_fork.update(cx, |pane, cx| pane.fork_from(&one_id, window, cx)));
    r.d.frames(100, cx).await;
    let fork = r.record(pane, cx);
    r.d.ok("Fork from here opens a new chat with the conversation through that reply", fork.as_ref().is_some_and(|t| Some(&t.meta.id) != source.as_ref() && t.meta.title == "One (fork)" && t.messages.len() == 2), format!("{:?}", fork.map(|t| (t.meta.title, t.messages.len()))));
    r.send(pane, "THREAD TURNS", cx).await;
    r.idle_with(pane, 2, 8000, cx).await;
    let remembered = r.record(pane, cx).and_then(|t| t.messages.last().map(|m| m.text.clone())).unwrap_or_default();
    r.d.ok("the fork's Codex thread is forked at that turn", remembered.ends_with("Remembered: One.") && r.log().iter().any(|e| e["method"] == "thread/fork"), &remembered);
    r.d.shot("fork", r.bounds(pane, cx), cx).await;

    // ---- Claude: the resume banner and the auto-compact size ----
    let long = LONG_CHAT.to_owned();
    pane.update(cx, |pane, cx| pane.open_thread(Some(long), cx));
    let offered = r.d.until(5000, cx, |cx| cx.update(|cx| pane.read(cx).resume_offered(cx))).await.is_some();
    r.d.ok("a long Claude chat left for a while offers to resume with less context", offered, "no banner");
    r.d.shot("resume", r.bounds(pane, cx), cx).await;
    // The scratch vault's settings, with Settings → Chat's size; put back afterwards.
    let settings_file = r.vault.join(".second-brain/settings.md");
    let previous = std::fs::read_to_string(&settings_file).ok();
    let _ = std::fs::create_dir_all(r.vault.join(".second-brain"));
    let _ = std::fs::write(&settings_file, "---\nchatAutoCompact: 200000\n---\n");
    let claude_log = scratch_dir().join("claude.jsonl");
    let launches = |kind: &str| -> Vec<serde_json::Value> { std::fs::read_to_string(&claude_log).unwrap_or_default().lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).filter(|e| e["type"] == kind).collect() };
    let before = launches("launch").len();
    r.send(pane, "Hello again", cx).await;
    r.idle_with(pane, 2, 8000, cx).await;
    let launch = launches("launch").into_iter().skip(before).last().unwrap_or_default();
    let settings: serde_json::Value = launch["settings"].as_str().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
    r.d.ok("Settings → Chat's size reaches Claude as its auto-compact window", settings["autoCompactWindow"] == 200_000, format!("{launch}"));
    let gone = r.d.until(3000, cx, |cx| cx.update(|cx| !pane.read(cx).resume_offered(cx))).await.is_some();
    r.d.ok("the banner goes once the chat is used again", gone, "still offered");
    match previous {
        Some(text) => drop(std::fs::write(&settings_file, text)),
        None => drop(std::fs::remove_file(&settings_file)),
    }
}
