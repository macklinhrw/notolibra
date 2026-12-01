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

use crate::chat::ChatPane;
use crate::checks::code::check::{Driver, SHIFT, stats};
use crate::workspace::{LinkOptions, PaneWorkspace};
use chat_model::Role;
use chat_model::*;
use gpui_kit::*;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[path = "check_antigravity.rs"]
mod antigravity;
#[path = "check_attachments.rs"]
mod attachments;
#[path = "check_code_actions.rs"]
mod code_actions;
#[path = "check_composer2.rs"]
mod composer2;
#[path = "check_composer3.rs"]
mod composer3;
#[path = "check_delegate.rs"]
mod delegate;
#[path = "check_find.rs"]
mod find;
#[path = "check_idle_compact.rs"]
mod idle_compact;
#[path = "check_keys.rs"]
mod keys;
#[path = "check_limits.rs"]
mod limits;
#[path = "check_links.rs"]
mod links;
#[path = "check_proposals.rs"]
mod proposals;
#[path = "check_restore.rs"]
mod restore;
#[path = "check_runtime.rs"]
mod runtime;
#[path = "check_schedules.rs"]
mod schedules;
#[path = "check_search.rs"]
mod search;
#[path = "check_status.rs"]
mod status;
#[path = "check_titles.rs"]
mod titles;
#[path = "check_unload.rs"]
mod unload;
#[path = "check_usage.rs"]
mod usage;
#[path = "check_vim.rs"]
mod vim;
#[path = "check_visual_hover.rs"]
mod visual_hover;
#[path = "check_visuals.rs"]
mod visuals;

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-chat-test-{}", std::process::id()))
}

pub fn scratch_vault() -> PathBuf {
    let vault = scratch_dir().join("Vault");
    let _ = std::fs::remove_dir_all(scratch_dir());
    let _ = std::fs::create_dir_all(vault.join("Ideas"));
    let _ = std::fs::write(vault.join("Welcome.md"), "# Welcome\n\nThe garden grows ideas slowly.\n");
    let _ = std::fs::write(vault.join("Ideas/Garden.md"), "# Garden\n\nEvergreen notes are gardened, not written once.\n");
    // `NOTOLIBRA_CHAT_THEME=<theme id>`: the checks' pictures in another theme.
    if let Ok(theme) = std::env::var("NOTOLIBRA_CHAT_THEME") {
        let _ = std::fs::create_dir_all(vault.join(".second-brain"));
        let _ = std::fs::write(vault.join(".second-brain/settings.md"), format!("---\ntheme: {theme}\n---\n"));
    }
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
        messages.push(Arc::new(ChatMessage {
            id: format!("u-{n}"),
            role: Role::User,
            text: format!("Question {n}: how does the garden grow this time?"),
            created_at: at,
            turn_id: Some(turn.clone()),
            streaming: None,
            steer: None,
            context: None,
            workspace: None,
            images: None,
            files: None,
        }));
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
                site: None,
            }));
        }
        messages.push(Arc::new(ChatMessage {
            id: format!("assistant:a-{n}"),
            role: Role::Assistant,
            text: reply(n),
            created_at: at + 500,
            turn_id: Some(turn.clone()),
            streaming: None,
            steer: None,
            context: None,
            workspace: None,
            images: None,
            files: None,
        }));
        messages.push(Arc::new(ChatMessage {
            id: format!("assistant:b-{n}"),
            role: Role::Assistant,
            text: reply(n + 1),
            created_at: at + 3000,
            turn_id: Some(turn.clone()),
            streaming: None,
            steer: None,
            context: None,
            workspace: None,
            images: None,
            files: None,
        }));
        turns.push(ChatTurn {
            id: turn,
            started_at: at,
            completed_at: Some(at + 4000),
            state: TurnState::Completed,
            error: None,
            kind: None,
            anchor: None,
        });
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
    let message = |id: &str, role: Role, text: &str, created_at: i64| {
        Arc::new(ChatMessage {
            id: id.into(),
            role,
            text: text.into(),
            created_at,
            turn_id: Some("rich-turn".into()),
            streaming: None,
            steer: None,
            context: None,
            workspace: None,
            images: None,
            files: None,
        })
    };
    let meta: ThreadMeta = serde_json::from_value(json!({ "id": "41c40000-0000-4000-8000-000000000001", "vault": vault, "title": "Rich reply", "createdAt": at, "updatedAt": at + 5000,
        "settings": { "mode": "approval-required" }, "status": "idle", "linksMigrated": true, "note": { "path": "Conversations/rich.md", "through": at + 5000 } }))
    .unwrap();
    ThreadRecord {
        meta,
        messages: vec![
            message("rich-u", Role::User, "Show me **everything** you can draw.", at),
            message("assistant:rich-a", Role::Assistant, RICH_REPLY, at + 2000),
        ],
        activities: Vec::new(),
        turns: vec![ChatTurn {
            id: "rich-turn".into(),
            started_at: at,
            completed_at: Some(at + 3000),
            state: TurnState::Completed,
            error: None,
            kind: None,
            anchor: None,
        }],
    }
}

pub(crate) fn fake_codex() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("NOTOLIBRA_CODEX_PATH") {
        return Some(PathBuf::from(path));
    }
    let exe = std::env::current_exe().ok()?;
    let beside = exe.parent()?.join("fake-codex");
    beside.is_file().then_some(beside)
}

/// `fake-agy` beside this executable (`cargo build -p chat_runtime --bin fake-agy`).
fn fake_agy() -> Option<PathBuf> {
    let beside = std::env::current_exe().ok()?.parent()?.join("fake-agy");
    beside.is_file().then_some(beside)
}

pub(crate) fn fake_claude() -> Option<PathBuf> {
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
    let message = |id: &str, role: Role, text: &str, created_at: i64| {
        Arc::new(ChatMessage {
            id: id.into(),
            role,
            text: text.into(),
            created_at,
            turn_id: Some("long-turn".into()),
            streaming: None,
            steer: None,
            context: None,
            workspace: None,
            images: None,
            files: None,
        })
    };
    let meta: ThreadMeta = serde_json::from_value(json!({ "id": LONG_CHAT, "vault": vault, "title": "A long Claude chat", "createdAt": at - 60_000, "updatedAt": at,
        "settings": { "mode": "approval-required", "provider": "claude", "model": "claude-opus-5-5" }, "status": "idle", "linksMigrated": true,
        "usage": { "used": 250_000, "max": 1_000_000, "at": at } }))
    .unwrap();
    ThreadRecord {
        meta,
        messages: vec![
            message("long-u", Role::User, "Read everything in the garden.", at - 60_000),
            message("assistant:long-a", Role::Assistant, "Done: the garden holds many notes.", at - 30_000),
        ],
        activities: Vec::new(),
        turns: vec![ChatTurn {
            id: "long-turn".into(),
            started_at: at - 60_000,
            completed_at: Some(at),
            state: TurnState::Completed,
            error: None,
            kind: None,
            anchor: None,
        }],
    }
}

/// A finished chat whose work log and reply carry long titles, commands,
/// paths and unbreakable strings (`NOTOLIBRA_CHAT_TEST=overflow`).
pub const WIDE_CHAT: &str = "41c40000-0000-4000-8000-000000000091";

fn wide_thread(vault: &str) -> ThreadRecord {
    let at = 1_760_600_000_000i64;
    let message = |id: &str, role: Role, text: &str, created_at: i64| {
        Arc::new(ChatMessage {
            id: id.into(),
            role,
            text: text.into(),
            created_at,
            turn_id: Some("wide-turn".into()),
            streaming: None,
            steer: None,
            context: None,
            workspace: None,
            images: None,
            files: None,
        })
    };
    let meta: ThreadMeta = serde_json::from_value(json!({ "id": WIDE_CHAT, "vault": vault, "title": "A chat whose title is long enough to run well past the edge of the header", "createdAt": at, "updatedAt": at + 5000,
        "settings": { "mode": "approval-required" }, "status": "idle", "linksMigrated": true }))
    .unwrap();
    let long = "Ideas/A folder whose name keeps going/Another-folder-without-any-spaces-in-it/A note with a very long name indeed.md";
    let activity = |value: serde_json::Value| Arc::new(serde_json::from_value::<ChatActivity>(value).unwrap());
    let reply = "See https://example.invalid/a/really/long/url/without/any/spaces/that/keeps/going/and/going/0123456789abcdef0123456789abcdef and `a_really_long_inline_code_identifier_that_does_not_break_anywhere_at_all_0123456789`.";
    ThreadRecord {
        meta,
        messages: vec![
            message(
                "wide-u",
                Role::User,
                "Read https://example.invalid/an/unbreakable/address/that/is/longer/than/the/bubble/0123456789abcdef please.",
                at,
            ),
            message("assistant:wide-a", Role::Assistant, reply, at + 4000),
        ],
        activities: vec![
            activity(
                json!({ "id": "wide-cmd", "turnId": "wide-turn", "kind": "command", "status": "completed", "title": "Ran a command whose title alone is long enough to run past the edge of the chat column",
                "detail": "/bin/zsh -lc 'grep -rn something-very-long-and-unbreakable-0123456789abcdef0123456789abcdef Ideas'", "output": "nothing", "exitCode": 0, "createdAt": at + 1000, "updatedAt": at + 1100 }),
            ),
            // A heredoc: its row shows the first line; the script shows when it opens.
            activity(
                json!({ "id": "wide-heredoc", "turnId": "wide-turn", "kind": "command", "status": "completed", "title": "Ran command",
                "detail": format!("/bin/zsh -lc 'cd /tmp && cat > parse.py <<EOF\n{}EOF\npython3 parse.py'", "import json\nprint(json.dumps({\"line\": 1}))\n".repeat(12)), "output": "ok", "exitCode": 0, "createdAt": at + 1100, "updatedAt": at + 1150 }),
            ),
            activity(
                json!({ "id": "wide-read", "turnId": "wide-turn", "kind": "tool", "status": "completed", "title": format!("Read {long}"), "createdAt": at + 1200, "updatedAt": at + 1300, "paths": [long] }),
            ),
            activity(
                json!({ "id": "wide-edit", "turnId": "wide-turn", "kind": "file-change", "status": "completed", "title": "Edited files", "createdAt": at + 1400, "updatedAt": at + 1500,
                "files": [{ "path": long, "kind": "update", "diff": "@@ -1 +1 @@\n-old\n+new" }] }),
            ),
        ],
        turns: vec![ChatTurn {
            id: "wide-turn".into(),
            started_at: at,
            completed_at: Some(at + 5000),
            state: TurnState::Completed,
            error: None,
            kind: None,
            anchor: None,
        }],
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
            .until(ms, cx, |cx| {
                self.record(pane, cx)
                    .is_some_and(|r| !r.meta.status.busy() && r.messages.iter().filter(|m| m.role == Role::Assistant).count() >= replies)
            })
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
    let _ = std::fs::write(
        source.join("e1a00000-0000-4000-8000-000000000001.json"),
        serde_json::to_vec(&electron_thread("e1a00000-0000-4000-8000-000000000001", &vault_key, "Garden questions", base)).unwrap(),
    );
    let _ = std::fs::write(
        source.join("e1a00000-0000-4000-8000-000000000002.json"),
        serde_json::to_vec(&electron_thread("e1a00000-0000-4000-8000-000000000002", &vault_key, "Second Electron chat", base + 86_400_000))
            .unwrap(),
    );
    let _ = std::fs::write(source.join("images/e1a00000-0000-4000-8000-000000000001/x.png"), b"\x89PNG");
    let _ = std::fs::write(
        source.join("other.json"),
        serde_json::to_vec(&electron_thread("e1a00000-0000-4000-8000-000000000003", "/elsewhere", "Elsewhere", base)).unwrap(),
    );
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
        if steps == "overflow" {
            let _ = store.snapshot(&wide_thread(&vault_key));
        }
        if steps == "find" {
            let _ = store.snapshot(&find::find_thread(&vault_key));
            let _ = store.snapshot(&big_thread(&vault_key));
        }
        if steps == "blocks" {
            let _ = store.snapshot(&code_actions::blocks_thread(&vault_key));
            let _ = store.snapshot(&code_actions::extras_thread(&vault_key));
        }
        if steps == "restore" {
            let _ = store.snapshot(&restore::restore_thread(&vault_key));
        }
        if steps == "idlecompact" {
            let _ = store.snapshot(&idle_compact::idle_thread(&vault_key));
        }
        if steps == "search" {
            search::seed(&store, &vault_key);
        }
        if steps == "links" {
            let _ = store.snapshot(&links::link_thread(&vault_key));
        }
        if steps == "composer2" {
            composer2::seed(&store, &vault_key);
        }
        if steps == "composer3" {
            composer3::seed(&store, &vault_key);
        }
        if steps == "usage" {
            usage::seed(&scratch.join("usage"), &store, &vault_key);
        }
    }
    // Copies go to an in-process clipboard, never the system's.
    crate::app_clipboard::use_test_clipboard();
    let Some(codex) = fake_codex() else {
        log::error!("chat: FAIL no fake-codex (build it with `cargo build -p chat_runtime --bin fake-codex`, or set NOTOLIBRA_CODEX_PATH)");
        return;
    };
    let Some(claude) = fake_claude() else {
        log::error!(
            "chat: FAIL no fake-claude (build it with `cargo build -p chat_runtime --bin fake-claude`, or set NOTOLIBRA_CLAUDE_PATH)"
        );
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
        // A chat still loading (the composer2 steps' slow disk).
        if steps == "composer2" {
            std::env::set_var("NOTOLIBRA_CHAT_LOAD_DELAY_MS", "1500");
        }
        // Antigravity is the fake's only for its own steps (the others run without it), its profile in the scratch folder.
        if steps == "antigravity"
            && let Some(agy) = fake_agy()
        {
            std::env::set_var("NOTOLIBRA_ANTIGRAVITY_PATH", agy);
            std::env::set_var("FAKE_AGY_LOG", scratch.join("agy.jsonl"));
            std::env::set_var("GEMINI_HOME", scratch.join("gemini"));
        }
        // The keys check's Auto needs a Codex that has it.
        if steps == "keys" {
            std::env::set_var("FAKE_CODEX_VERSION", "0.164.0");
        }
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
    let ready =
        r.d.until(5000, cx, |cx| cx.update(|cx| pane.read(cx).hub().read(cx).service.codex.state == ProviderState::Ready)).await.is_some();
    let models = cx.update(|cx| pane.read(cx).hub().read(cx).service.codex.models.iter().map(|m| m.id.clone()).collect::<Vec<_>>());
    r.d.ok("Codex is found and lists its models", ready && models == ["fake-model", "fake-large"], format!("{models:?}"));
    r.d.shot("empty", r.bounds(&pane, cx), cx).await;
    // New chats start on Claude until a model is used; these steps start on Codex.
    let fresh = cx.update(|cx| pane.read(cx).settings_for_test(cx));
    r.d.ok(
        "a new chat starts on Claude's default before any model is used",
        fresh.provider() == ProviderId::Claude && fresh.model.is_none(),
        format!("{fresh:?}"),
    );
    crate::chat::model_picker::remember_model(&ChatSettings { provider: Some(ProviderId::Codex), ..Default::default() });
    if steps == "controls" {
        controls_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "replies" {
        replies_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "claude" {
        claude_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "antigravity" {
        antigravity::antigravity_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "overflow" {
        overflow_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "files" {
        file_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "find" {
        find::find_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "visualhover" {
        visual_hover::visual_hover_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "visuals" {
        visuals::visual_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "proposals" {
        proposals::proposal_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "titles" {
        titles::title_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "blocks" {
        code_actions::block_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "restore" {
        restore::restore_steps(&mut r, pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "vim" {
        vim::vim_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "keys" {
        keys::key_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "attachments" {
        attachments::attachment_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "runtime" {
        runtime::runtime_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "unload" {
        unload::unload_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "search" {
        search::search_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "links" {
        links::link_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "limits" {
        limits::limit_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "delegate" || steps == "schedules" {
        if steps == "delegate" {
            delegate::delegate_steps(&mut r, &pane, cx).await
        } else {
            schedules::schedule_steps(&mut r, &pane, cx).await
        }
        r.d.summary();
        return;
    }
    if steps == "idlecompact" {
        idle_compact::idle_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "status" {
        status::status_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "composer2" {
        composer2::composer2_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "composer3" {
        composer3::composer3_steps(&mut r, &pane, cx).await;
        r.d.summary();
        return;
    }
    if steps == "usage" {
        usage::usage_steps(&mut r, &pane, &scratch.join("usage"), cx).await;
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
    r.d.ok(
        "the imported chats are listed",
        titles.contains(&"Garden questions".to_owned()) && titles.contains(&"Second Electron chat".to_owned()),
        format!("{titles:?}"),
    );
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
    r.d.ok(
        "an imported chat opens with its messages, work, settings, pin and Codex thread",
        loaded && lossless,
        format!("{:?}", imported.map(|t| (t.messages.len(), t.meta.settings))),
    );
    r.d.frames(300, cx).await;
    let rows = cx.update(|cx| pane.read(cx).row_kinds());
    r.d.ok(
        "its timeline shows the question, the work folded behind “Worked for”, and the reply",
        rows == ["user", "fold:Worked for 5.0s", "assistant"],
        format!("{rows:?}"),
    );
    r.d.shot("imported", r.bounds(&pane, cx), cx).await;
    // Opening the fold shows the step, its file as a chip.
    let turn = cx.update(|cx| pane.read(cx).turn_of_fold(0)).unwrap_or_default();
    pane.update(cx, |pane, cx| pane.toggle_fold(&turn, cx));
    r.d.frames(150, cx).await;
    let rows = cx.update(|cx| pane.read(cx).row_kinds());
    let titled = chat_model::timeline::path_title("Read Garden.md", &["Ideas/Garden.md".to_owned()]);
    r.d.ok(
        "a click opens the fold: its steps show, titled beside their file chips",
        rows == ["user", "fold:Worked for 5.0s (open)", "work:1", "assistant"] && titled == "Read",
        format!("{rows:?} {titled}"),
    );
    r.d.shot("fold-open", r.bounds(&pane, cx), cx).await;
    pane.update(cx, |pane, cx| pane.toggle_fold(&turn, cx));
    r.d.frames(100, cx).await;
    let rows = cx.update(|cx| pane.read(cx).row_kinds());
    r.d.ok("and closes it again", rows == ["user", "fold:Worked for 5.0s", "assistant"], format!("{rows:?}"));
    let again = cx.update(|cx| pane.read(cx).hub().clone()).update(cx, |hub, _| hub.service.import_electron(&electron).ok());
    r.d.ok(
        "running the import again changes nothing",
        again.as_ref().is_some_and(|a| a.imported == 0 && a.existing == 2),
        format!("{again:?}"),
    );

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
    r.d.key(0, "a", crate::checks::code::check::CMD);
    r.d.key(51, "\u{7f}", 0);
    r.d.frames(50, cx).await;
    // The model and permissions for this chat, chosen before it starts.
    pane.update(cx, |pane, cx| {
        pane.configure_for_test(
            SettingsPatch {
                model: Some(Some("fake-large".into())),
                effort: Some(Some("medium".into())),
                mode: Some(RuntimeMode::AutoAcceptEdits),
                ..Default::default()
            },
            cx,
        )
    });
    let sent_at = Instant::now();
    r.send(&pane, "Hello garden", cx).await;
    let cleared = r.composer_text(&pane, cx).is_empty();
    let replied = r.idle_with(&pane, 1, 8000, cx).await;
    let record = r.record(&pane, cx);
    let reply = record.as_ref().and_then(|t| t.messages.iter().find(|m| m.role == Role::Assistant)).map(|m| m.text.clone());
    r.d.ok(
        "Enter sends; the composer clears and the reply streams in",
        cleared && replied && reply.as_deref() == Some("Received “Hello garden” and workspace state."),
        format!("{reply:?} in {:?}", sent_at.elapsed()),
    );
    let turn = r.log().into_iter().filter(|e| e["method"] == "turn/start").last();
    let settings_ok = turn.as_ref().is_some_and(|t| {
        t["params"]["model"] == "fake-large"
            && t["params"]["effort"] == "medium"
            && t["params"]["sandboxPolicy"]["type"] == "workspaceWrite"
    });
    r.d.ok("the turn carries the chat's model, reasoning and permissions", settings_ok, format!("{turn:?}"));
    let title = record.as_ref().map(|t| t.meta.title.clone()).unwrap_or_default();
    r.d.ok("the chat is titled from its first message", title == "Hello garden", &title);

    // ---- an approval ----
    r.send(&pane, "RUN COMMAND please", cx).await;
    let asked = r.d.until(5000, cx, |cx| !r.approvals(&pane, cx).is_empty()).await.is_some();
    let approval = r.approvals(&pane, cx).first().cloned();
    r.d.ok(
        "an approval waits above the composer",
        asked && approval.as_ref().is_some_and(|a| a.kind == ApprovalKind::Command),
        format!("{approval:?}"),
    );
    r.d.frames(30, cx).await;
    r.d.shot("approval", r.bounds(&pane, cx), cx).await;
    // On the step that asked, a pointer on the composer (November 4, 2026; T3 1f8530ec3).
    let inline = cx.update(|cx| pane.read(cx).inline_approval_for_test(cx));
    r.d.ok(
        "the approval shows on the step that asked",
        inline.is_some() && inline == approval.as_ref().and_then(|a| a.item.clone()),
        format!("{inline:?} for {:?}", approval.as_ref().map(|a| &a.item)),
    );
    if let Some(approval) = approval {
        pane.update(cx, |pane, cx| pane.respond(approval.request_id.clone(), ApprovalDecision::Accept, cx));
    }
    let answered = r.idle_with(&pane, 3, 5000, cx).await;
    let last = r.record(&pane, cx).and_then(|t| t.messages.last().map(|m| m.text.clone()));
    r.d.ok(
        "allowing it lets the command run",
        answered && last.as_deref() == Some("The folder contains Garden.md.") && r.approvals(&pane, cx).is_empty(),
        format!("{last:?}"),
    );
    r.d.frames(100, cx).await;
    let rows = cx.update(|cx| pane.read(cx).row_kinds());
    let folded =
        rows.len() == 5 && rows[..3] == ["user", "assistant", "user"] && rows[3].starts_with("fold:Worked for ") && rows[4] == "assistant";
    r.d.ok("the finished turn folds its step and first reply behind “Worked for”", folded, format!("{rows:?}"));
    r.d.shot("folded", r.bounds(&pane, cx), cx).await;

    // ---- Stop ----
    r.send(&pane, "SLOW", cx).await;
    let streaming =
        r.d.until(5000, cx, |cx| {
            r.record(&pane, cx)
                .and_then(|t| t.messages.last().cloned())
                .is_some_and(|m| m.role == Role::Assistant && m.text.contains(". . . ."))
        })
        .await
        .is_some();
    let rows = cx.update(|cx| pane.read(cx).row_kinds());
    let label = cx.update(|cx| pane.read(cx).working_label(cx));
    let working = rows.iter().rposition(|k| k == "user").is_some_and(|u| rows.get(u + 1).map(String::as_str) == Some("working"));
    r.d.ok(
        "the live turn shows “Working for …” under your message",
        working && label.as_deref().is_some_and(|l| l.starts_with("Working for ") && l.ends_with('s')),
        format!("{rows:?} {label:?}"),
    );
    r.d.shot("streaming", r.bounds(&pane, cx), cx).await;
    pane.update(cx, |pane, cx| pane.stop(cx));
    let stopped = r.d.until(5000, cx, |cx| r.record(&pane, cx).is_some_and(|t| !t.meta.status.busy())).await.is_some();
    let state = r.record(&pane, cx).and_then(|t| t.turns.last().map(|t| t.state));
    r.d.ok("Stop interrupts a streaming reply", streaming && stopped && state == Some(TurnState::Interrupted), format!("{state:?}"));

    // ---- a reply shown a block at a time (T3's default), or whole ----
    let blocks = "Intro paragraph one.\n\n- item one\n- item two\n\n";
    let finished = ["", "Intro paragraph one.\n\n", "Intro paragraph one.\n\n- item one\n", blocks];
    for mode in ["paragraph", "turn"] {
        let _ = cx.update(|cx| crate::appearance::save("chatResponseStreaming", note_model::settings::SettingValue::Id(mode), cx));
        r.d.frames(30, cx).await;
        r.send(&pane, "BLOCKS", cx).await;
        let seen = std::cell::RefCell::new(Vec::<String>::new());
        let partial = std::cell::RefCell::new(None::<String>);
        let list_early = std::cell::Cell::new(false);
        let done =
            r.d.until(12_000, cx, |cx| {
                let shown = cx.update(|cx| pane.read(cx).shown_reply_for_test(cx));
                let busy = r.record(&pane, cx).is_some_and(|t| t.meta.status.busy());
                if let Some((shown, full)) = shown.filter(|(_, full)| full.starts_with("Intro") && busy) {
                    if !finished.contains(&shown.as_str()) || (mode == "turn" && !shown.is_empty()) {
                        partial.borrow_mut().get_or_insert(shown.clone());
                    }
                    if shown == blocks && full.contains("A final paragraph that streams") {
                        list_early.set(true);
                    }
                    if seen.borrow().last() != Some(&shown) {
                        seen.borrow_mut().push(shown);
                    }
                }
                !busy && r.record(&pane, cx).is_some_and(|t| t.messages.last().is_some_and(|m| m.text.ends_with("ends here.")))
            })
            .await
            .is_some();
        r.d.frames(30, cx).await;
        let last = cx.update(|cx| pane.read(cx).shown_reply_for_test(cx));
        let whole = last.as_ref().is_some_and(|(shown, full)| shown == full && full.ends_with("ends here."));
        let seen = seen.into_inner();
        if mode == "paragraph" {
            r.d.ok(
                "while a reply is written, only its finished paragraphs and list items show, the list before the last paragraph ends",
                done && whole && partial.borrow().is_none() && list_early.get(),
                format!("seen {seen:?}, partial {:?}", partial.borrow()),
            );
        } else {
            r.d.ok(
                "“Wait for the full response” shows the reply only when it ends",
                done && whole && partial.borrow().is_none(),
                format!("seen {seen:?}, partial {:?}", partial.borrow()),
            );
        }
    }
    let _ = cx.update(|cx| crate::appearance::save("chatResponseStreaming", note_model::settings::SettingValue::Id("paragraph"), cx));

    // ---- the conversation note ----
    let noted =
        r.d.until(5000, cx, |cx| {
            r.record(&pane, cx)
                .and_then(|t| t.meta.note)
                .is_some_and(|n| std::fs::read_to_string(r.vault.join(&n.path)).is_ok_and(|t| t.contains("SLOW")))
        })
        .await
        .is_some();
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
    cx.update(|cx| crate::chat::forget_hub_for_test(&r.vault, cx));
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
    let resumed_ok = record
        .as_ref()
        .is_some_and(|t| t.meta.provider_thread_id == codex_thread && !t.activities.iter().any(|a| a.kind == ActivityKind::Notice))
        && r.log()
            .iter()
            .any(|e| e["method"] == "thread/resume" && Some(e["params"]["threadId"].as_str().unwrap_or("")) == codex_thread.as_deref());
    r.d.ok("and resumes its Codex thread", resumed && resumed_ok, format!("{:?}", record.map(|t| t.meta.provider_thread_id)));
    r.d.shot("resumed", r.bounds(&pane, cx), cx).await;

    replies_steps(&mut r, &pane, cx).await;
    context_steps(&mut r, &pane, cx).await;
    picture_steps(&mut r, &pane, cx).await;
    terminal_steps(&mut r, &pane, cx).await;
    file_steps(&mut r, &pane, cx).await;
    if steps.contains("web") || steps.contains("all") {
        web_steps(&mut r, &pane, cx).await;
        book_steps(&mut r, &pane, cx).await;
    }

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
    mouse(
        r,
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: from,
            modifiers,
            click_count: clicks,
            first_mouse: false,
        }),
        cx,
    );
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
/// Long titles, commands, paths and unbreakable strings stay inside the
/// timeline's column: nothing is drawn in the margin to its right.
async fn overflow_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    pane.update(cx, |pane, cx| pane.open_thread(Some(WIDE_CHAT.to_owned()), cx));
    let loaded = r.d.until(3000, cx, |cx| r.record(pane, cx).is_some()).await.is_some();
    r.d.frames(200, cx).await;
    let turn = cx.update(|cx| pane.read(cx).turn_of_fold(0)).unwrap_or_default();
    pane.update(cx, |pane, cx| pane.toggle_fold(&turn, cx));
    r.d.frames(150, cx).await;
    if let Some(bounds) = r.bounds(pane, cx) {
        r.d.shot("overflow-folded", Some(bounds), cx).await;
    }
    pane.update(cx, |pane, cx| pane.expand_steps_for_test(cx));
    r.d.frames(150, cx).await;
    let rows = cx.update(|cx| pane.read(cx).row_kinds());
    let Some(bounds) = r.bounds(pane, cx) else {
        r.d.ok("long strings stay inside the chat column", false, "no pane");
        return;
    };
    r.d.shot("overflow", Some(bounds), cx).await;
    let Some(image) = image::open(r.d.dir.join("native-chat-overflow.png")).ok().map(|i| i.to_rgb8()) else {
        r.d.ok("long strings stay inside the chat column", false, "no picture");
        return;
    };
    // `render_row`: the lane (`pane::lane`), centred in the content, 12 px
    // from its edges below 640 px and 48 px from there (T3's gutters,
    // November 4, 2026; it was 20 px).
    let content = cx.update(|cx| pane.read(cx).content_width());
    let gutter = if content < 640. { 12. } else { 48. };
    let column = (content - 2. * gutter).min(736.).max(120.);
    let scale = image.width() as f32 / f32::from(bounds.size.width);
    let right = (content + column) / 2.;
    // The margin 2 px past the column to 2 px short of the pane's edge, against the pane's background on
    // the same line, taken from the empty gutter at its left.
    let mut inked = Vec::new();
    let mut y = 48.;
    while y < 48. + 420. && ((y * scale) as u32) < image.height() {
        let iy = (y * scale) as u32;
        let ground = image.get_pixel((6. * scale) as u32, iy).0;
        let mut x = right + 2.;
        while x < right + gutter - 2. {
            let p = image.get_pixel((x * scale) as u32, iy).0;
            if p.iter().zip(ground).map(|(a, b)| (*a as i32 - b as i32).abs()).sum::<i32>() > 40 {
                inked.push((x as i32, y as i32));
                break;
            }
            x += 1.;
        }
        y += 1.;
    }
    r.d.ok(
        "long titles, commands, paths and addresses stay inside the chat column",
        loaded && rows.iter().any(|k| k.starts_with("work:")) && inked.is_empty(),
        format!("{rows:?} column {column} of {content}; ink past it at {:?}", inked.iter().take(6).collect::<Vec<_>>()),
    );

    // The same chat in a wide pane (48 px gutters, the 736 px lane) and a
    // very narrow one (under 400 px: 12 px gutters, the composer's ⋯),
    // pictured (November 4, 2026).
    if pane.read_with(cx, |pane, _| pane.chat_list_shown()) {
        pane.update(cx, |pane, cx| pane.toggle_chat_list(cx));
    }
    if let Some(chat_pane) = r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.chat_view(id).is_some_and(|c| c == *pane))) {
        r.d.act(cx, |ws, window, cx| {
            ws.activate(&chat_pane, false, window, cx);
            ws.maximize_active(true, window, cx);
        });
        r.d.frames(300, cx).await;
        if pane.read_with(cx, |pane, _| pane.chat_list_shown()) {
            pane.update(cx, |pane, cx| pane.toggle_chat_list(cx));
            r.d.frames(150, cx).await;
        }
        let content = cx.update(|cx| pane.read(cx).content_width());
        r.d.shot("overflow-wide", r.bounds(pane, cx), cx).await;
        r.d.ok("a wide pane centres the 736 px lane between 48 px gutters", content >= 640. + 96., format!("{content} px"));
        r.d.act(cx, |ws, window, cx| ws.maximize_active(false, window, cx));
        r.d.frames(200, cx).await;
    }
    let before = r.d.with_window(cx, |window, _| window.bounds().size);
    if let Some(before) = before {
        r.d.with_window(cx, |window, _| window.resize(size(px(900.), before.height)));
        r.d.frames(300, cx).await;
        let content = cx.update(|cx| pane.read(cx).content_width());
        r.d.shot("overflow-narrow", r.bounds(pane, cx), cx).await;
        r.d.ok("a narrow window gives a chat pane under 400 px", content < 400., format!("{content} px"));
        r.d.with_window(cx, |window, _| window.resize(before));
        r.d.frames(300, cx).await;
    }

    // The engine's rows, pictured: Codex's notices, a retry, the task list
    // and a generated picture (the fake Codex's `WARN ME`, `RETRY ONCE`,
    // `PLAN`, `IMAGE GEN`), each step opened.
    pane.update(cx, |pane, cx| {
        pane.open_thread(None, cx);
        pane.configure_for_test(
            SettingsPatch { provider: Some(ProviderId::Codex), model: Some(Some("fake-model".into())), ..Default::default() },
            cx,
        );
    });
    r.d.frames(100, cx).await;
    r.send(pane, "WARN ME RETRY ONCE PLAN IMAGE GEN", cx).await;
    let done = r.idle_with(pane, 1, 10_000, cx).await;
    pane.update(cx, |pane, cx| {
        pane.unfold_all_for_test(cx);
        pane.expand_steps_for_test(cx);
    });
    r.d.frames(200, cx).await;
    r.d.shot("overflow-notices", r.bounds(pane, cx), cx).await;
    r.d.ok(
        "the engine's notices, task list and picture show as steps",
        done && cx.update(|cx| pane.read(cx).row_kinds()).iter().any(|k| k.starts_with("work:")),
        format!("{:?}", cx.update(|cx| pane.read(cx).row_kinds())),
    );
}

async fn replies_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let rich = "41c40000-0000-4000-8000-000000000001".to_owned();
    let open = rich.clone();
    pane.update(cx, |pane, cx| pane.open_thread(Some(open), cx));
    r.d.until(3000, cx, |cx| r.record(pane, cx).is_some()).await;
    r.d.frames(300, cx).await;
    let reply = "assistant:rich-a";
    let doc = cx.update(|cx| pane.read(cx).message_doc(reply));
    let kinds = doc.as_ref().map(|d| d.borrow().rendered_kinds()).unwrap_or_default();
    r.d.ok(
        "a reply draws its table, callout and formulas as notes do",
        ["table", "callout", "inline-math", "math"].iter().all(|k| kinds.contains(k)),
        format!("{kinds:?}"),
    );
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
    r.d.ok(
        "dragging over a reply selects its text",
        selected.as_ref().is_some_and(|(m, t)| m == reply && t == wanted),
        format!("{selected:?} from {points:?}"),
    );
    r.d.shot("selection", r.bounds(pane, cx), cx).await;
    r.d.key(8, "c", crate::checks::code::check::CMD);
    r.d.frames(50, cx).await;
    let copied = crate::app_clipboard::test_copied().last().and_then(|item| item.text());
    r.d.ok("⌘C copies the selection's Markdown", copied.as_deref() == Some(wanted), format!("{copied:?}"));
    // Cite (Quote until October 28, 2026), at the selection's end, puts it in
    // the composer as a citation chip (`pane/cite.rs`); Esc skips its comment.
    let offered = cx.update(|cx| pane.update(cx, |pane, cx| pane.quote_button_shown(cx)));
    r.d.shot("quote", r.bounds(pane, cx), cx).await;
    r.d.with_window(cx, |window, cx| pane.update(cx, |pane, cx| pane.quote_selection(window, cx)));
    r.d.frames(50, cx).await;
    let quoted = r.composer_text(pane, cx);
    let cited = cx
        .update(|cx| pane.read(cx).draft_records(cx))
        .into_iter()
        .any(|c| c.kind == "chat-quote" && c.text("text") == Some("Copy this sentence"));
    r.d.key(53, "\u{1b}", 0);
    r.d.frames(50, cx).await;
    r.d.ok(
        "a selection in a reply offers Cite, which puts it in the composer as a citation chip",
        offered
            && cited
            && quoted.starts_with("[Copy this sentence](brain-context://v1/chat-quote/chat-quote_")
            && cx.update(|cx| pane.read(cx).selection()).is_none()
            && !cx.update(|cx| pane.read(cx).citing_for_test()),
        format!("{offered} {cited} {quoted:?}"),
    );
    pane.update(cx, |pane, cx| pane.set_composer_text_for_test(String::new(), cx));

    // A double click selects a word.
    let word = RICH_REPLY.find("sentence").unwrap_or(0) as u32 + 3;
    let at = doc.borrow().point_for(word);
    if let Some(at) = at {
        drag(r, at, at, 2, cx).await;
    }
    let selected = cx.update(|cx| pane.read(cx).selection());
    r.d.ok("a double click selects a word", selected.as_ref().is_some_and(|(_, t)| t == "sentence"), format!("{selected:?}"));

    // Inside a table: a drag selects a cell's text, a double click a word in
    // a cell, and ⌘C copies it.
    let shade = RICH_REPLY.find("shade").unwrap_or(0) as u32;
    let points = (doc.borrow().point_for(shade), doc.borrow().point_for(shade + 3));
    if let (Some(from), Some(to)) = points {
        drag(r, from, to, 1, cx).await;
    }
    let selected = cx.update(|cx| pane.read(cx).selection()).map(|(_, t)| t);
    r.d.ok("dragging inside a table cell selects its text", selected.as_deref() == Some("sha"), format!("{selected:?} from {points:?}"));
    r.d.shot("table-selection", r.bounds(pane, cx), cx).await;
    let cactus = RICH_REPLY.find("Cactus").unwrap_or(0) as u32 + 2;
    let at = doc.borrow().point_for(cactus);
    if let Some(at) = at {
        drag(r, at, at, 2, cx).await;
    }
    r.d.key(8, "c", crate::checks::code::check::CMD);
    r.d.frames(50, cx).await;
    let copied = crate::app_clipboard::test_copied().last().and_then(|item| item.text());
    r.d.ok("a double click in a table cell selects its word, and ⌘C copies it", copied.as_deref() == Some("Cactus"), format!("{copied:?}"));

    // Across the formula and the table: their source comes with it.
    let (a, b) = (RICH_REPLY.find("| Plant").unwrap_or(0) as u32, RICH_REPLY.find("per week").unwrap_or(0) as u32);
    let points = (doc.borrow().point_for(a), doc.borrow().point_for(b));
    if let (Some(from), Some(to)) = points {
        drag(r, from, to, 1, cx).await;
    }
    let selected = cx.update(|cx| pane.read(cx).selection()).map(|(_, t)| t).unwrap_or_default();
    r.d.ok(
        "a selection over a table and a formula copies their Markdown",
        selected.starts_with("| Plant") && selected.contains("[!tip]") && selected.contains("\\frac") && selected.ends_with("$ "),
        format!("{selected:?}"),
    );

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
    let garden = |cx: &mut AsyncApp| {
        r.d.read(cx, |ws, _| ws.active_pane().filter(|id| ws.pane(id).and_then(|p| p.resource.as_deref()) == Some("Ideas/Garden.md")))
    };
    r.d.until(3000, cx, |cx| garden(cx).is_some()).await;
    let opened = garden(cx);
    let selected = cx.update(|cx| pane.read(cx).selection());
    r.d.ok(
        "a click on a link opens its note and selects nothing",
        opened.is_some() && selected.is_none(),
        format!("{opened:?} {selected:?}"),
    );
    if let Some(note) = opened {
        r.d.act(cx, |ws, window, cx| ws.close(&note, window, cx));
    }
    if let Some(chat) = chat.clone() {
        r.d.act(cx, |ws, window, cx| ws.activate(&chat, true, window, cx));
    }
    r.d.frames(100, cx).await;

    // Web links open new tabs: the page already open keeps its address.
    let before = pages(r, cx);
    for (n, (label, url)) in
        [("[the first page]", "https://example.invalid/one"), ("[the second]", "https://example.invalid/two")].into_iter().enumerate()
    {
        if let Some(chat) = chat.clone() {
            r.d.act(cx, |ws, window, cx| ws.activate(&chat, true, window, cx));
            r.d.frames(60, cx).await;
        }
        let Some(at) = doc.borrow().point_for(RICH_REPLY.find(label).unwrap_or(0) as u32) else { continue };
        drag(r, point(at.x + px(6.), at.y), point(at.x + px(6.), at.y), 1, cx).await;
        r.d.until(3000, cx, |cx| pages(r, cx).iter().any(|(_, u)| u == url)).await;
        let after = pages(r, cx);
        let kept = before.iter().all(|page| after.contains(page));
        r.d.ok(
            &format!("web link {} opens a new tab, the open page kept", n + 1),
            after.len() == before.len() + n + 1 && kept && after.iter().any(|(_, u)| u == url),
            format!("{before:?} → {after:?}"),
        );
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
    r.d.read(cx, |ws, _| {
        ws.ordered_panes()
            .into_iter()
            .filter_map(|id| ws.pane(&id).filter(|p| p.kind == "browser").map(|p| (id.clone(), p.resource.clone().unwrap_or_default())))
            .collect()
    })
}

/// A small PNG, as a pasted screenshot would be.
fn png(shade: u8) -> Vec<u8> {
    let image = image::RgbaImage::from_pixel(64, 48, image::Rgba([shade, 120, 200, 255]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png).expect("a PNG");
    bytes.into_inner()
}

/// A picture in a reply (the app tools' `save`): a line `![alt](<file>)`
/// naming a file in the chat's image folder draws it; one elsewhere stays
/// Markdown.
async fn picture_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    r.d.frames(100, cx).await;
    r.send(pane, "Show me a picture", cx).await;
    r.idle_with(pane, 1, 8000, cx).await;
    let Some(thread) = r.record(pane, cx).map(|t| t.meta.id.clone()) else {
        r.d.ok("a chat for the picture starts", false, "no thread");
        return;
    };
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    let folder = cx.update(|cx| hub.read(cx).service.store().images_dir(&thread));
    let _ = std::fs::create_dir_all(&folder);
    // A picture with something to see: a sky, a hill and a sun.
    let picture = image::RgbaImage::from_fn(800, 450, |x, y| {
        let hill = (y as f32) > 300. + 60. * ((x as f32) / 130.).sin();
        let sun = ((x as f32 - 620.).powi(2) + (y as f32 - 110.).powi(2)).sqrt() < 55.;
        if sun {
            image::Rgba([250, 200, 60, 255])
        } else if hill {
            image::Rgba([70, 140, 80, 255])
        } else {
            image::Rgba([120, 170, (200 + y / 10).min(255) as u8, 255])
        }
    });
    let file = folder.join("page-picture.png");
    let _ = picture.save(&file);
    let outside = scratch_dir().join("outside.png");
    let _ = picture.save(&outside);
    for text in [
        "REPLY WITH Here is the page:".to_owned(),
        format!("REPLY WITH ![The page](<{}>)", file.display()),
        format!("REPLY WITH ![Elsewhere](<{}>)", outside.display()),
    ] {
        let replies = r.record(pane, cx).map(|t| t.messages.iter().filter(|m| m.role == Role::Assistant).count()).unwrap_or(0);
        cx.update(|cx| {
            hub.update(cx, |hub, cx| {
                hub.command(
                    Command::Send {
                        thread: thread.clone(),
                        client_id: format!("{thread}-{replies}"),
                        text,
                        context: Vec::new(),
                        workspace: None,
                    },
                    cx,
                )
            })
        });
        r.idle_with(pane, replies + 2, 8000, cx).await;
    }
    r.d.frames(300, cx).await;
    let record = r.record(pane, cx);
    let reply = |needle: &str| {
        record
            .as_ref()
            .and_then(|t| t.messages.iter().find(|m| m.role == Role::Assistant && m.text.starts_with(needle)))
            .map(|m| m.id.clone())
            .unwrap_or_default()
    };
    let (shown, kept) = (reply("![The page]"), reply("![Elsewhere]"));
    pane.update(cx, |pane, cx| pane.scroll_to_end(cx));
    r.d.frames(300, cx).await;
    let drawn = cx.update(|cx| pane.read(cx).reply_pictures_for_test(&shown, cx));
    let refused = cx.update(|cx| pane.read(cx).reply_pictures_for_test(&kept, cx));
    r.d.ok(
        "a reply's picture from the chat's image folder draws; one from elsewhere stays text",
        drawn == [file.clone()] && refused.is_empty(),
        format!("{drawn:?} {refused:?} ({shown} {kept})"),
    );
    r.d.shot("reply-picture", r.bounds(pane, cx), cx).await;
}

/// Context (M3): `@` and its menu, chips on the baseline, live references
/// captured at send, images pasted and dropped, ⌘L from a note and code.
async fn context_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    r.d.frames(100, cx).await;
    // `@` opens the menu: the vault's notes, matched as you type.
    r.focus(pane, cx);
    r.d.type_text("Compare @");
    let listed =
        r.d.until(4000, cx, |cx| {
            cx.update(|cx| pane.read(cx).menu_rows())
                .is_some_and(|rows| rows.iter().any(|p| p == "Ideas/Garden.md") && rows.iter().any(|p| p == "Welcome.md"))
        })
        .await
        .is_some();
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
    let chip = text.starts_with("Compare [Garden](brain-context://v1/note/note_")
        && text.ends_with(") ")
        && records.len() == 1
        && records[0].text("path") == Some("Ideas/Garden.md");
    r.d.ok(
        "↵ attaches the note as a chip in the prompt",
        chip && cx.update(|cx| pane.read(cx).menu_rows()).is_none(),
        format!("{text:?} {records:?}"),
    );
    r.d.type_text("and ");
    r.d.frames(50, cx).await;
    r.d.shot("chips", r.bounds(pane, cx), cx).await;
    // A second chip from the vault, through the menu's mouse-free path: Esc closes it.
    r.d.type_text("@wel");
    r.d.until(2000, cx, |cx| {
        cx.update(|cx| pane.read(cx).menu_rows()).is_some_and(|rows| rows.first().map(String::as_str) == Some("Welcome.md"))
    })
    .await;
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
    r.d.until(2000, cx, |cx| {
        cx.update(|cx| pane.read(cx).menu_rows()).is_some_and(|rows| rows.first().map(String::as_str) == Some("Ideas/Garden.md"))
    })
    .await;
    r.d.key(36, "\r", 0);
    r.d.type_text("and ");
    // Images: pasted (the in-process clipboard) and dropped.
    crate::app_clipboard::set_test_item(ClipboardItem {
        entries: vec![ClipboardEntry::Image(Image::from_bytes(ImageFormat::Png, png(40)))],
    });
    r.d.key(9, "v", crate::checks::code::check::CMD);
    r.d.frames(50, cx).await;
    let dropped = scratch_dir().join("Dropped.png");
    let _ = std::fs::write(&dropped, png(200));
    let not_image = scratch_dir().join("notes.png");
    let _ = std::fs::write(&not_image, b"not a picture");
    pane.update(cx, |pane, cx| pane.add_image_files(&[dropped.clone(), not_image.clone()], cx));
    r.d.frames(100, cx).await;
    let images = cx.update(|cx| pane.read(cx).draft_images());
    let error = cx.update(|cx| pane.read(cx).image_error());
    r.d.ok(
        "pasted and dropped images wait in the composer; other files are refused",
        images == ["Pasted image.png", "Dropped.png"] && error.as_deref() == Some("notes.png isn’t a PNG, JPEG, GIF or WebP image."),
        format!("{images:?} {error:?}"),
    );
    r.d.shot("composer-images", r.bounds(pane, cx), cx).await;
    // Sending: the chip's note is captured then, the images go as files.
    r.d.type_text("what grows?");
    r.d.key(36, "\r", 0);
    let replied = r.idle_with(pane, 1, 8000, cx).await;
    let record = r.record(pane, cx);
    let sent = record.as_ref().and_then(|t| t.messages.iter().find(|m| m.role == Role::User)).cloned();
    let context = sent.as_ref().and_then(|m| m.context.clone()).unwrap_or_default();
    let captured = context
        .first()
        .and_then(|c| c.object("capture"))
        .and_then(|c| c.get("content"))
        .and_then(|c| c.as_str())
        .is_some_and(|c| c.contains("Evergreen notes are gardened"));
    let turn = r.log().into_iter().filter(|e| e["method"] == "turn/start").last();
    let projected = turn.as_ref().and_then(|t| t["params"]["input"][0]["text"].as_str().map(str::to_owned)).unwrap_or_default();
    r.d.ok(
        "sending captures the note's text and projects the chip for Codex",
        replied
            && captured
            && projected.starts_with("Compare [Note: Garden; ref=note_")
            && projected.contains("<context kind=\"note\"")
            && projected.contains("Evergreen notes are gardened"),
        format!("{projected:?}"),
    );
    let thread = record.as_ref().map(|t| t.meta.id.clone()).unwrap_or_default();
    let folder = cx.update(|cx| pane.read(cx).hub().read(cx).service.store().images_dir(&thread));
    let images = sent.as_ref().and_then(|m| m.images.clone()).unwrap_or_default();
    let inputs: Vec<String> = turn
        .as_ref()
        .and_then(|t| t["params"]["input"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter(|i| i["type"] == "localImage")
        .filter_map(|i| i["path"].as_str().map(str::to_owned))
        .collect();
    let stored = images.len() == 2
        && images.iter().all(|i| folder.join(&i.file).is_file())
        && inputs.len() == 2
        && inputs.iter().all(|p| p.starts_with(&*folder.to_string_lossy()));
    r.d.ok("its images are stored with the chat and sent to Codex as localImage", stored, format!("{images:?} {inputs:?}"));
    r.d.frames(200, cx).await;
    // A click on one shows it large; → steps to the next, Escape closes.
    let message = sent.as_ref().map(|m| m.id.clone()).unwrap_or_default();
    let shown = r.d.with_window(cx, |window, cx| pane.update(cx, |pane, cx| pane.show_message_image(&message, 0, window, cx))).flatten();
    r.d.frames(200, cx).await;
    r.d.shot("lightbox", None, cx).await;
    r.d.key(124, "\u{F703}", 0);
    r.d.frames(80, cx).await;
    let stepped = shown.as_ref().map(|l| cx.update(|cx| l.read(cx).index()));
    r.d.key(53, "\u{1b}", 0);
    r.d.frames(150, cx).await;
    let closed = r.d.with_window(cx, |window, cx| !::ui::has_dialog(window, cx)).unwrap_or(false);
    r.d.ok(
        "a sent image opens in the lightbox; → shows the next, Escape closes it",
        shown.is_some() && stepped == Some(1) && closed,
        format!("{stepped:?} closed {closed}"),
    );
    let user = sent.as_ref().map(|m| m.id.clone()).unwrap_or_default();
    let doc = cx.update(|cx| pane.read(cx).message_doc(&user));
    let kinds = doc.as_ref().map(|d| d.borrow().rendered_kinds()).unwrap_or_default();
    let baseline = doc.as_ref().map(|d| d.borrow().chips_on_baseline()).unwrap_or_default();
    r.d.ok(
        "the sent message shows its chip on the text's baseline",
        kinds.contains(&"chip") && baseline.0 == 1 && baseline.1 == 1,
        format!("{kinds:?} {baseline:?}"),
    );
    r.d.shot("sent-context", r.bounds(pane, cx), cx).await;

    // ⌘L from a note: its selection goes to the chat as a chip.
    let note = r.vault.join("Ideas/Garden.md");
    let opened =
        r.d.act(cx, |ws, window, cx| ws.open_note(&note, None, crate::host::LinkOptions::default(), None, false, window, cx)).flatten();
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
        r.d.key(37, "l", crate::checks::code::check::CMD);
        r.d.frames(200, cx).await;
    }
    let chat = r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().find_map(|id| ws.chat_view(&id)));
    let records = chat.as_ref().map(|c| cx.update(|cx| c.read(cx).draft_records(cx))).unwrap_or_default();
    let quoted = records.iter().find(|r| r.kind == "note-selection");
    let focused = chat
        .as_ref()
        .is_some_and(|c| r.d.with_window(cx, |window, cx| c.read(cx).composer.focus_handle(cx).is_focused(window)).unwrap_or(false));
    r.d.ok(
        "⌘L in a note adds its selection to the chat, with its lines",
        quoted.is_some_and(|q| {
            q.text("text") == Some("Evergreen notes")
                && q.text("path") == Some("Ideas/Garden.md")
                && chat_model::context::record_label(q) == "Garden line 3"
        }) && focused,
        format!("{records:?} focused {focused}"),
    );
    r.d.shot("add-to-chat", None, cx).await;

    // The note's right-click menu: "Add selection to chat" does what ⌘L does.
    if let (Some(id), Some(editor)) = (opened.clone(), editor.clone()) {
        r.d.act(cx, |ws, window, cx| ws.activate(&id, true, window, cx));
        let at = cx.update(|cx| editor.read(cx).text().find("gardened").unwrap_or(0) as u32);
        editor.update(cx, |editor, cx| editor.select_for_test(at, at + "gardened, not written".len() as u32, cx));
        r.d.with_window(cx, |window, cx| {
            let handle = editor.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        });
        r.d.frames(100, cx).await;
        // AppKit's synthetic events can't carry the right button, so the press goes to gpui.
        let point = cx.update(|cx| editor.read(cx).point_for_test(at + 3)).unwrap_or_default();
        let position = point + gpui_kit::point(px(1.), px(8.));
        r.d.with_window(cx, |window, cx| {
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Right,
                    position,
                    modifiers: Default::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Right,
                    position,
                    modifiers: Default::default(),
                    click_count: 1,
                }),
                cx,
            );
        });
        r.d.frames(200, cx).await;
        r.d.shot("note-menu-add-to-chat", None, cx).await;
        // The menu's first row, through its own keys.
        r.d.key(125, "\u{F701}", 0);
        r.d.frames(50, cx).await;
        r.d.key(36, "\r", 0);
        r.d.frames(200, cx).await;
    }
    let records = chat.as_ref().map(|c| cx.update(|cx| c.read(cx).draft_records(cx))).unwrap_or_default();
    let quoted = records.iter().find(|r| r.kind == "note-selection" && r.text("text") == Some("gardened, not written"));
    r.d.ok(
        "the note's menu adds the selection to the chat (Add selection to chat)",
        quoted.is_some_and(|q| q.text("path") == Some("Ideas/Garden.md")),
        format!("{records:?}"),
    );

    // ⌘L from code: the selected lines.
    let _ = std::fs::create_dir_all(r.vault.join("scripts"));
    let _ = std::fs::write(r.vault.join("scripts/hello.py"), "def hello():\n    return 'garden'\n");
    let code = r.vault.join("scripts/hello.py");
    let opened =
        r.d.act(cx, |ws, window, cx| ws.open_note(&code, None, crate::host::LinkOptions::default(), None, false, window, cx)).flatten();
    r.d.frames(600, cx).await;
    if let Some(id) = opened.as_ref() {
        r.d.act(cx, |ws, window, cx| ws.activate(id, true, window, cx));
        r.d.frames(100, cx).await;
        r.d.key(0, "a", crate::checks::code::check::CMD);
        r.d.frames(50, cx).await;
        r.d.key(37, "l", crate::checks::code::check::CMD);
        r.d.frames(200, cx).await;
    }
    let records = chat.as_ref().map(|c| cx.update(|cx| c.read(cx).draft_records(cx))).unwrap_or_default();
    let code = records.iter().find(|r| r.kind == "code-selection");
    r.d.ok(
        "⌘L in code adds the selected lines",
        code.is_some_and(|c| {
            c.text("path") == Some("scripts/hello.py")
                && c.text("language") == Some("python")
                && chat_model::context::record_label(c) == "hello.py lines 1–2"
        }),
        format!("{records:?}"),
    );

    // The code editor's right-click menu: "Add selection to chat", the second line alone.
    let editor = opened.as_ref().and_then(|id| r.d.read(cx, |ws, _| ws.code(id))).and_then(|code| cx.update(|cx| code.read(cx).editor()));
    if let (Some(id), Some(editor)) = (opened.as_ref(), editor) {
        r.d.act(cx, |ws, window, cx| ws.activate(id, true, window, cx));
        let line = "def hello():\n".len();
        code_menu_add(r, &editor, line + 4, line + "    return 'garden'".len(), "code-menu-add-to-chat", cx).await;
    }
    let records = chat.as_ref().map(|c| cx.update(|cx| c.read(cx).draft_records(cx))).unwrap_or_default();
    let menu = records.iter().find(|r| r.kind == "code-selection" && r.text("text") == Some("return 'garden'"));
    r.d.ok(
        "the code editor's menu adds the selection with its file and line (Add selection to chat)",
        menu.is_some_and(|c| c.text("path") == Some("scripts/hello.py") && chat_model::context::record_label(c) == "hello.py line 2"),
        format!("{records:?}"),
    );

    // A notebook cell's right-click menu: the selection with its cell and its
    // lines in the cell, from a cell that wasn't the active one.
    let notebook = r.vault.join("scripts/fit.ipynb");
    let _ = std::fs::write(
        &notebook,
        r#"{"cells": [{"cell_type": "code", "execution_count": null, "id": "c1", "metadata": {}, "outputs": [], "source": ["import math"]}, {"cell_type": "code", "execution_count": null, "id": "c2", "metadata": {}, "outputs": [], "source": ["x = 1\n", "y = math.sqrt(x)"]}], "metadata": {"kernelspec": {"display_name": "Python 3", "language": "python", "name": "python3"}}, "nbformat": 4, "nbformat_minor": 5}"#,
    );
    let opened =
        r.d.act(cx, |ws, window, cx| ws.open_note(&notebook, None, crate::host::LinkOptions::default(), None, false, window, cx)).flatten();
    r.d.frames(600, cx).await;
    let view = opened.as_ref().and_then(|id| r.d.read(cx, |ws, _| ws.code(id))).and_then(|code| cx.update(|cx| code.read(cx).notebook()));
    if let (Some(id), Some(view)) = (opened.as_ref(), view) {
        r.d.act(cx, |ws, window, cx| ws.activate(id, true, window, cx));
        let cells = cx.update(|cx| (view.read(cx).cell_editor_for_test(0), view.read(cx).cell_editor_for_test(1)));
        if let (Some(first), Some(second)) = cells {
            r.d.with_window(cx, |window, cx| {
                let handle = first.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
            });
            r.d.frames(100, cx).await;
            let start = "x = 1\n".len();
            code_menu_add(r, &second, start + 4, start + "y = math.sqrt(x)".len(), "notebook-menu-add-to-chat", cx).await;
        }
    }
    let records = chat.as_ref().map(|c| cx.update(|cx| c.read(cx).draft_records(cx))).unwrap_or_default();
    let cell = records.iter().find(|r| r.kind == "code-selection" && r.text("text") == Some("math.sqrt(x)"));
    r.d.ok(
        "a notebook cell's menu adds the selection with its cell and line (Add selection to chat)",
        cell.is_some_and(|c| {
            c.text("path") == Some("scripts/fit.ipynb")
                && c.text("language") == Some("python")
                && chat_model::context::record_label(c) == "fit.ipynb cell 2, line 2"
        }),
        format!("{records:?}"),
    );
}

/// Selects `tail..head` in a code editor, right-clicks it and picks the
/// menu's first row (Add selection to chat) with its keys.
async fn code_menu_add(r: &Run, editor: &Entity<crate::code::CodeEditor>, tail: usize, head: usize, shot: &str, cx: &mut AsyncApp) {
    editor.update(cx, |editor, cx| editor.set_selection_for_test(tail, head, cx));
    r.d.frames(100, cx).await;
    // AppKit's synthetic events can't carry the right button, so the press goes to gpui.
    let bounds = cx.update(|cx| editor.read(cx).bounds_for_test());
    let position = bounds.origin + gpui_kit::point(px(80.), px(8.));
    r.d.with_window(cx, |window, cx| {
        let modifiers = Default::default();
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Right, position, modifiers, click_count: 1, first_mouse: false }),
            cx,
        );
        window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Right, position, modifiers, click_count: 1 }), cx);
    });
    r.d.frames(200, cx).await;
    r.d.shot(shot, None, cx).await;
    r.d.key(125, "\u{F701}", 0);
    r.d.frames(50, cx).await;
    r.d.key(36, "\r", 0);
    r.d.frames(200, cx).await;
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
    let ready =
        r.d.until(8000, cx, |cx| r.d.read(cx, |ws, cx| ws.terminal_text_for_test(&id, cx)).is_some_and(|t| !t.is_empty())).await.is_some();
    r.d.act(cx, |ws, window, cx| ws.activate(&id, true, window, cx));
    r.d.frames(200, cx).await;
    r.d.type_text("echo garden-terminal-marker\n");
    r.d.until(5000, cx, |cx| {
        r.d.read(cx, |ws, cx| ws.terminal_text_for_test(&id, cx)).is_some_and(|t| t.matches("garden-terminal-marker").count() >= 2)
    })
    .await;
    r.d.key(37, "l", crate::checks::code::check::CMD);
    r.d.frames(200, cx).await;
    let records = cx.update(|cx| pane.read(cx).draft_records(cx));
    let terminal = records.iter().find(|r| r.kind == "terminal").cloned();
    r.d.ok(
        "⌘L in a terminal adds the terminal",
        ready && terminal.as_ref().is_some_and(|t| t.text("title") == Some("Terminal")),
        format!("{records:?}"),
    );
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
    let text =
        captured.as_ref().and_then(|c| c.object("capture")).and_then(|c| c.get("text")).and_then(|t| t.as_str()).unwrap_or("").to_owned();
    r.d.ok("sending captures the terminal's recent output", text.contains("garden-terminal-marker"), format!("{captured:?}"));
    // Right-click with a selection: Add selection to chat does what ⌘L does.
    cx.update(|cx| pane.update(cx, |pane, cx| pane.set_composer_text_for_test(String::new(), cx)));
    r.d.act(cx, |ws, window, cx| ws.activate(&id, true, window, cx));
    r.d.frames(150, cx).await;
    let view = r.d.read(cx, |ws, _| ws.terminal(&id));
    let span = view.as_ref().and_then(|v| cx.update(|cx| v.read(cx).text_span_for_test("garden-terminal-marker")));
    if let Some((from, to)) = span {
        drag(r, from, to, 1, cx).await;
        r.d.with_window(cx, |window, cx| {
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Right,
                    position: from,
                    modifiers: Default::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Right,
                    position: from,
                    modifiers: Default::default(),
                    click_count: 1,
                }),
                cx,
            );
        });
        r.d.frames(200, cx).await;
        r.d.shot("terminal-menu-add-to-chat", None, cx).await;
        // The menu's first row, through its own keys.
        r.d.key(125, "\u{F701}", 0);
        r.d.frames(50, cx).await;
        r.d.key(36, "\r", 0);
        r.d.frames(200, cx).await;
    }
    let records = cx.update(|cx| pane.read(cx).draft_records(cx));
    let selected = records.iter().find(|r| r.kind == "terminal-selection");
    r.d.ok(
        "the terminal's menu adds its selection to the chat (Add selection to chat)",
        selected.is_some_and(|s| s.text("text") == Some("garden-terminal-marker")),
        format!("span {span:?} {records:?}"),
    );
    cx.update(|cx| pane.update(cx, |pane, cx| pane.set_composer_text_for_test(String::new(), cx)));
    r.d.act(cx, |ws, window, cx| ws.close(&id, window, cx));
}

/// `@` and ⌘L attach a web page open in a browser tab; its readable text
/// is read when attached and goes with the message.
async fn web_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let page = scratch_dir().join("web-garden.html");
    let _ = std::fs::write(
        &page,
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Garden Web Article</title></head><body><nav><a href=\"/\">Home</a></nav><main><article><h1>Growing evergreen notes</h1><p>The web-garden-marker paragraph says that notes grow when they are tended, linked and revisited over many seasons, which is the whole point of a garden of ideas.</p><p>A second paragraph keeps the article long enough for a reader view to choose it as the content.</p></article></main></body></html>",
    );
    let url = format!("file://{}", page.display());
    let chat = r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.chat_view(id).is_some())).unwrap_or_default();
    r.d.act(cx, |ws, window, cx| ws.open_url(&url, Some(&chat), window, cx));
    let source =
        |cx: &mut AsyncApp| r.d.read(cx, |ws, cx| ws.chat_mention_sources(cx).pages.into_iter().find(|p| p.title == "Garden Web Article"));
    let loaded = r.d.until(15000, cx, |cx| source(cx).is_some()).await.is_some();
    r.d.frames(300, cx).await;
    let Some(web) = source(cx) else {
        r.d.ok("a web page opens for @", false, format!("loaded {loaded}"));
        return;
    };
    r.focus(pane, cx);
    r.d.frames(100, cx).await;
    r.d.type_text("Summarize @web");
    r.d.until(2000, cx, |cx| cx.update(|cx| pane.read(cx).menu_rows()).is_some_and(|rows| !rows.is_empty())).await;
    let rows = cx.update(|cx| pane.read(cx).menu_rows()).unwrap_or_default();
    r.d.ok("@ lists the web page open in a tab first", rows.first() == Some(&format!("web:{url}")), format!("{rows:?}"));
    r.d.key(36, "\r", 0);
    let read = |cx: &mut AsyncApp| cx.update(|cx| pane.read(cx).draft_records(cx)).into_iter().find(|r| r.kind == "web-page");
    let captured = r.d.until(10000, cx, |cx| read(cx).is_some_and(|w| w.object("capture").is_some())).await.is_some();
    let record = read(cx);
    let content =
        record.as_ref().and_then(|w| w.object("capture")).and_then(|c| c.get("content")).and_then(|c| c.as_str()).unwrap_or("").to_owned();
    let composer = r.composer_text(pane, cx);
    r.d.ok(
        "choosing it puts a web page chip in the composer and reads the page's text",
        captured
            && composer.contains("brain-context://v1/web-page/")
            && content.contains("web-garden-marker")
            && record.as_ref().and_then(|w| w.text("tab")) == Some(web.tab.as_str()),
        format!("{composer:?} {record:?}"),
    );
    r.d.shot("web-chip", r.bounds(pane, cx), cx).await;
    let sent_before = r.record(pane, cx).map(|t| t.messages.len()).unwrap_or(0);
    r.d.key(36, "\r", 0);
    r.d.until(8000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.messages.len() >= sent_before + 2)).await;
    r.idle_with(pane, sent_before / 2 + 1, 8000, cx).await;
    let turn = r.log().into_iter().filter(|e| e["method"] == "turn/start").last();
    let projected = turn.as_ref().and_then(|t| t["params"]["input"][0]["text"].as_str().map(str::to_owned)).unwrap_or_default();
    r.d.ok(
        "sending gives the agent the page's address and text",
        projected.contains("[Web page: Garden Web Article; ref=web-page_")
            && projected.contains("<context kind=\"web-page\"")
            && projected.contains(&format!("address: {url}"))
            && projected.contains("web-garden-marker"),
        format!("{projected:?}"),
    );
    // ⌘L in the browser tab adds its page.
    r.d.act(cx, |ws, window, cx| ws.activate(&web.tab, true, window, cx));
    r.d.frames(200, cx).await;
    r.d.with_window(cx, |window, cx| window.dispatch_action(Box::new(crate::host::AddToChat), cx));
    let added = r.d.until(10000, cx, |cx| read(cx).is_some_and(|w| w.object("capture").is_some())).await.is_some();
    let record = read(cx);
    r.d.ok(
        "⌘L in a browser tab adds its page to the chat",
        added && record.as_ref().and_then(|w| w.text("url")) == Some(url.as_str()),
        format!("{record:?}"),
    );
    // The chat pane hidden: ⌘L brings it back on a new chat holding the page; on screen, it kept its chat (above).
    let before = cx.update(|cx| pane.read(cx).thread_id().map(str::to_owned));
    cx.update(|cx| pane.update(cx, |pane, cx| pane.set_composer_text_for_test(String::new(), cx)));
    let chat_tab = r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.chat_view(id).is_some_and(|c| c == *pane)));
    let hidden = chat_tab.clone().and_then(|id| {
        r.d.act(cx, |ws, window, cx| {
            let group = ws.group_of_pane(&id)?;
            ws.set_panes_visible(&[group], false, window, cx);
            Some(!ws.visible_for_test(&id))
        })
        .flatten()
    });
    r.d.act(cx, |ws, window, cx| ws.activate(&web.tab, true, window, cx));
    r.d.frames(100, cx).await;
    r.d.with_window(cx, |window, cx| window.dispatch_action(Box::new(crate::host::AddToChat), cx));
    let chip = r.d.until(10000, cx, |cx| r.composer_text(pane, cx).contains("brain-context://v1/web-page/")).await.is_some();
    let after = cx.update(|cx| pane.read(cx).thread_id().map(str::to_owned));
    let shown = chat_tab.as_ref().is_some_and(|id| r.d.read(cx, |ws, _| ws.visible_for_test(id)));
    r.d.ok(
        "⌘L with the chat pane hidden shows it again on a new chat holding the page",
        hidden == Some(true) && chip && shown && before.is_some() && after != before,
        format!("hidden {hidden:?}, chip {chip}, shown {shown}, chat {before:?} → {after:?}"),
    );
    // Marking an area: the page freezes under an overlay; a drag sends the box's picture and the page.
    cx.update(|cx| pane.update(cx, |pane, cx| pane.set_composer_text_for_test(String::new(), cx)));
    let browser = r.d.read(cx, |ws, _| ws.browser_for_test(&web.tab));
    r.d.act(cx, |ws, window, cx| ws.activate(&web.tab, true, window, cx));
    r.d.frames(200, cx).await;
    // The page's place, read while it is live (a frozen page has none):
    // the chat pane shown again above is still moving into place, and the
    // page stays frozen under that motion until it ends.
    let live =
        r.d.until(3000, cx, |cx| browser.as_ref().is_some_and(|b| cx.update(|cx| b.read(cx).page_bounds_for_test()).is_some())).await;
    log::info!("chat: the page was live again after {live:?}");
    let page = browser.as_ref().and_then(|b| cx.update(|cx| b.read(cx).page_bounds_for_test()));
    if let Some(browser) = browser.clone() {
        r.d.with_window(cx, |window, cx| browser.update(cx, |b, cx| b.toggle_annotation(window, cx)));
    }
    r.d.frames(150, cx).await;
    let marking = browser.as_ref().is_some_and(|b| cx.update(|cx| b.read(cx).annotating()));
    if let Some(page) = page {
        let from = page.origin + point(px(40.), px(60.));
        mouse(
            r,
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: from,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        mouse(
            r,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: from + point(px(120.), px(50.)),
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            }),
            cx,
        );
        mouse(
            r,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: from + point(px(240.), px(100.)),
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            }),
            cx,
        );
        r.d.frames(60, cx).await;
        mouse(
            r,
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: from + point(px(240.), px(100.)),
                modifiers: Modifiers::default(),
                click_count: 1,
            }),
            cx,
        );
        r.d.frames(80, cx).await;
        r.d.shot("web-marking", None, cx).await;
    }
    let chosen = browser.as_ref().is_some_and(|b| cx.update(|cx| b.read(cx).mark_chosen()));
    r.d.ok("releasing the drag keeps the box and asks where it goes", chosen, format!("marking {marking} page {page:?}"));
    r.d.key(36, "\r", 0);
    let marked =
        r.d.until(5000, cx, |cx| cx.update(|cx| pane.read(cx).draft_images()).iter().any(|i| i == "Marked area.png")).await.is_some();
    let record = read(cx);
    let region = record
        .as_ref()
        .and_then(|w| w.object("region"))
        .map(|g| [g["x"].as_f64(), g["y"].as_f64(), g["width"].as_f64(), g["height"].as_f64()]);
    let tab = record.as_ref().and_then(|w| w.text("tab")).map(str::to_owned);
    let unfrozen = browser.as_ref().is_some_and(|b| cx.update(|cx| !b.read(cx).annotating()));
    r.d.ok(
        "marking an area freezes the page; a drag sends its picture and the page, with the box, to the chat",
        marking
            && marked
            && unfrozen
            && region == Some([Some(40.), Some(60.), Some(240.), Some(100.)])
            && tab.as_deref() == Some(web.tab.as_str()),
        format!("marking {marking} page {page:?} images {:?} region {region:?} tab {tab:?}", cx.update(|cx| pane.read(cx).draft_images())),
    );
    r.d.shot("web-marked", r.bounds(pane, cx), cx).await;
    cx.update(|cx| pane.update(cx, |pane, cx| pane.clear_draft_images_for_test(cx)));
    cx.update(|cx| pane.update(cx, |pane, cx| pane.set_composer_text_for_test(String::new(), cx)));
    // Copy: the picture on the clipboard; pasted into a note, an attachment embedded with a link to the page.
    // As Macklin's vault has it: attachments in their own folder, the note in another, so the
    // bare `![[name]]` resolves only through the vault index (which hasn't seen the new file yet).
    let settings = r.vault.join(".obsidian/app.json");
    let saved_settings = std::fs::read_to_string(&settings).ok();
    let mut app_json: serde_json::Value =
        saved_settings.as_deref().and_then(|t| serde_json::from_str(t).ok()).unwrap_or_else(|| serde_json::json!({}));
    app_json["attachmentFolderPath"] = serde_json::json!("Clip attachments");
    let _ = std::fs::create_dir_all(r.vault.join(".obsidian"));
    let _ = std::fs::write(&settings, app_json.to_string());
    let _ = std::fs::create_dir_all(r.vault.join("Clips"));
    let clips = r.vault.join("Clips/Web clips.md");
    let _ = std::fs::write(&clips, "");
    let note = r.d.act(cx, |ws, window, cx| ws.open_note(&clips, None, LinkOptions::default(), None, false, window, cx)).flatten();
    r.d.frames(300, cx).await;
    r.d.act(cx, |ws, window, cx| ws.activate(&web.tab, true, window, cx));
    r.d.frames(200, cx).await;
    let page = browser.as_ref().and_then(|b| cx.update(|cx| b.read(cx).page_bounds_for_test()));
    if let (Some(browser), Some(page)) = (browser.clone(), page) {
        r.d.with_window(cx, |window, cx| browser.update(cx, |b, cx| b.toggle_annotation(window, cx)));
        r.d.frames(150, cx).await;
        drag(r, page.origin + point(px(20.), px(20.)), page.origin + point(px(220.), px(120.)), 1, cx).await;
        r.d.key(8, "c", crate::checks::code::check::CMD);
    }
    let copied =
        r.d.until(5000, cx, |_| {
            crate::app_clipboard::test_copied().iter().any(|item| item.entries().iter().any(|e| matches!(e, ClipboardEntry::Image(_))))
        })
        .await
        .is_some();
    let png = crate::app_clipboard::test_copied().iter().rev().find_map(|item| {
        item.entries().iter().find_map(|e| match e {
            ClipboardEntry::Image(image) => Some(image.bytes.clone()),
            _ => None,
        })
    });
    let sourced = png.as_ref().and_then(|png| crate::browser_pane::mark_source(png));
    r.d.ok(
        "Copy puts the marked picture on the clipboard and remembers its page",
        copied && sourced.as_ref().is_some_and(|o| o.url == url && o.title == "Garden Web Article" && o.width == 200),
        format!("{copied} {sourced:?}"),
    );
    if let Some(note) = note.clone() {
        r.d.act(cx, |ws, window, cx| ws.activate(&note, true, window, cx));
        r.d.frames(200, cx).await;
        r.d.key(9, "v", crate::checks::code::check::CMD);
    }
    let text = |cx: &mut AsyncApp| {
        note.as_ref()
            .and_then(|id| {
                r.d.read(cx, |ws, cx| match ws.tab_contents(id, cx) {
                    crate::workspace::TabContents::Text(_, text) => Some(text),
                    _ => None,
                })
            })
            .unwrap_or_default()
    };
    let pasted = r.d.until(5000, cx, |cx| text(cx).contains("![[Marked area ")).await.is_some();
    let shown = text(cx);
    let name = shown.split("![[").nth(1).and_then(|rest| rest.split("|200]]").next()).unwrap_or_default().to_owned();
    let saved = !name.is_empty() && r.vault.join("Clip attachments").join(&name).is_file();
    let editor = note.as_ref().and_then(|id| r.d.read(cx, |ws, cx| ws.note_view(id).map(|n| n.read(cx).editor())));
    let failures = |cx: &mut AsyncApp| editor.as_ref().map(|e| cx.update(|cx| e.read(cx).embed_failures_for_test())).unwrap_or_default();
    r.d.frames(200, cx).await;
    let failed = failures(cx);
    r.d.ok(
        "pasting it into a note saves an attachment in the attachment folder and embeds it, shown, with a link to the page",
        pasted && saved && editor.is_some() && failed.is_empty() && shown.contains(&format!("From [Garden Web Article](<{url}>)")),
        format!("{shown:?} saved {saved} failed {failed:?}"),
    );
    // Selecting it with the pointer, from the link line up into the picture: the picture stays
    // drawn while the button is down (revealing its source would move the text under the pointer
    // and flicker), and its source shows once the button is released.
    let boxes = |cx: &mut AsyncApp| editor.as_ref().map(|e| cx.update(|cx| e.read(cx).embeds_for_test())).unwrap_or_default();
    let shown_box = boxes(cx).first().map(|b| b.1);
    let mut drawn = Vec::new();
    if let Some(bounds) = shown_box {
        let modifiers = Modifiers::default();
        let from = point(bounds.left() + px(8.), bounds.bottom() + px(14.));
        mouse(
            r,
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: from,
                modifiers,
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        for step in 1..=6 {
            let position = point(from.x + px(4. * step as f32), from.y - (from.y - bounds.center().y) * (step as f32 / 6.));
            mouse(r, PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: Some(MouseButton::Left), modifiers }), cx);
            r.d.frames(10, cx).await;
            drawn.push(boxes(cx).len());
        }
        mouse(r, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: from, modifiers, click_count: 1 }), cx);
        r.d.frames(30, cx).await;
    }
    let revealed = boxes(cx).is_empty();
    r.d.ok(
        "dragging a selection over the pasted picture keeps it drawn until the button is released, then shows its source",
        shown_box.is_some() && drawn.len() == 6 && drawn.iter().all(|n| *n == 1) && revealed,
        format!("box {shown_box:?} embeds drawn at each move {drawn:?} revealed after {revealed}"),
    );
    match saved_settings {
        Some(text) => drop(std::fs::write(&settings, text)),
        None => drop(std::fs::remove_file(&settings)),
    }
    r.d.shot("web-pasted-note", None, cx).await;
    if let Some(note) = note {
        r.d.act(cx, |ws, window, cx| ws.close(&note, window, cx));
    }
    r.d.act(cx, |ws, window, cx| ws.close(&web.tab, window, cx));
    cx.update(|cx| pane.update(cx, |pane, cx| pane.set_composer_text_for_test(String::new(), cx)));
}

/// Files open one way from chat and notes (`file_actions`,
/// `PaneWorkspace::follow_destination`): a sound file in the system's app,
/// never the browser; a web page in a browser tab; a chat link, a file
/// chip and a note's link alike. A message link's right-click menu reveals
/// its file in Files and Finder. Finder and the system's apps are only
/// recorded here.
async fn file_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    use crate::chat::ChatEvent;
    use crate::file_actions::{RevealIn, take_for_check};
    let _ = std::fs::create_dir_all(r.vault.join("Audio"));
    let _ = std::fs::create_dir_all(r.vault.join("Pages"));
    let _ = std::fs::write(r.vault.join("Audio/take.mp3"), b"ID3");
    let _ = std::fs::write(r.vault.join("Pages/page.html"), "<h1>Page</h1>");
    let _ = std::fs::write(r.vault.join("Links.md"), "# Links\n\n[[take.mp3]] and [the page](Pages/page.html)\n");
    let index = crate::index::of(&r.vault);
    r.d.until(5000, cx, |_| index.link("", "brain-note:take.mp3").is_ok() && index.link("", "Pages/page.html").is_ok()).await;
    let browsers = |r: &Run, cx: &mut AsyncApp| {
        r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().filter(|id| ws.pane(id).is_some_and(|p| p.kind == "browser")).count())
    };
    let sound = format!("open:{}", r.vault.join("Audio/take.mp3").display());
    take_for_check();

    // A chat link to a sound file: the system's app, no browser tab.
    let before = browsers(r, cx);
    pane.update(cx, |_, cx| {
        cx.emit(ChatEvent::OpenLink { target: "Audio/take.mp3".into(), options: LinkOptions { keep: true, ..Default::default() } })
    });
    r.d.frames(300, cx).await;
    let opened = take_for_check();
    r.d.ok(
        "a chat link to a sound file opens it in the system's app, not the browser",
        opened.contains(&sound) && browsers(r, cx) == before,
        format!("{opened:?}, {} browser panes", browsers(r, cx)),
    );
    // A file chip (a vault path) does the same.
    pane.update(cx, |_, cx| cx.emit(ChatEvent::OpenNote("Audio/take.mp3".into())));
    r.d.frames(100, cx).await;
    let opened = take_for_check();
    r.d.ok(
        "a chat file chip for a sound file opens it in the system's app",
        opened.contains(&sound) && browsers(r, cx) == before,
        format!("{opened:?}"),
    );
    // A chat link to a web page: a browser tab.
    pane.update(cx, |_, cx| {
        cx.emit(ChatEvent::OpenLink { target: "Pages/page.html".into(), options: LinkOptions { keep: true, ..Default::default() } })
    });
    let paged = r.d.until(3000, cx, |cx| browsers(r, cx) == before + 1).await.is_some();
    r.d.ok(
        "a chat link to an HTML file opens it in a browser tab",
        paged && take_for_check().is_empty(),
        format!("{} browser panes", browsers(r, cx)),
    );

    // A note's links open the same way.
    let note =
        r.d.act(cx, |ws, window, cx| ws.open_note(&r.vault.join("Links.md"), None, LinkOptions::default(), None, false, window, cx))
            .flatten();
    let view = note.as_ref().and_then(|id| r.d.read(cx, |ws, _| ws.note(id)));
    if let Some(view) = &view {
        r.d.frames(200, cx).await;
        r.d.with_window(cx, |window, cx| view.update(cx, |n, cx| n.follow_for_test("brain-note:take.mp3", window, cx)));
        let mut opened = Vec::new();
        r.d.until(3000, cx, |_| {
            opened.extend(take_for_check());
            opened.contains(&sound)
        })
        .await;
        r.d.ok(
            "a note's link to a sound file opens it in the system's app, as chat's does",
            opened.contains(&sound),
            format!("{opened:?}"),
        );
        let pages = browsers(r, cx);
        r.d.with_window(cx, |window, cx| view.update(cx, |n, cx| n.follow_for_test("Pages/page.html", window, cx)));
        let paged = r.d.until(3000, cx, |cx| browsers(r, cx) == pages + 1).await.is_some();
        r.d.ok(
            "a note's link to an HTML file opens it in a browser tab, as chat's does",
            paged,
            format!("{} browser panes", browsers(r, cx)),
        );
    } else {
        r.d.ok("the note with links opens", false, format!("{note:?}"));
    }

    // Reveal in Finder and in Files, from a chat's file and a note's link.
    pane.update(cx, |_, cx| cx.emit(ChatEvent::Reveal { path: "Audio/take.mp3".into(), place: RevealIn::Finder }));
    r.d.frames(50, cx).await;
    let revealed = take_for_check();
    r.d.ok(
        "a chat file's Reveal in Finder shows the file in Finder",
        revealed == [format!("finder:{}", r.vault.join("Audio/take.mp3").display())],
        format!("{revealed:?}"),
    );
    pane.update(cx, |_, cx| cx.emit(ChatEvent::Reveal { path: "Audio/take.mp3".into(), place: RevealIn::Files }));
    r.d.frames(200, cx).await;
    let selected = r.d.read(cx, |ws, cx| ws.first_files().map(|f| f.read(cx).selection_for_test())).unwrap_or_default();
    r.d.ok("a chat file's Reveal in Files selects it in Files", selected == ["Audio/take.mp3"], format!("{selected:?}"));
    if let Some(note) = &note {
        let from = "Links.md";
        r.d.act(cx, |ws, window, cx| ws.reveal_link(from, "Pages/page.html", RevealIn::Files, window, cx));
        r.d.frames(300, cx).await;
        let selected = r.d.read(cx, |ws, cx| ws.first_files().map(|f| f.read(cx).selection_for_test())).unwrap_or_default();
        r.d.ok("a note link's Reveal in Files selects its file in Files", selected == ["Pages/page.html"], format!("{selected:?}"));
        r.d.act(cx, |ws, window, cx| ws.close(note, window, cx));
    }

    // A message link's right-click menu: its first row, Reveal in Files.
    let rich = "41c40000-0000-4000-8000-000000000001".to_owned();
    pane.update(cx, |pane, cx| pane.open_thread(Some(rich), cx));
    r.d.frames(300, cx).await;
    let doc = cx.update(|cx| pane.read(cx).message_doc("assistant:rich-a"));
    let at = RICH_REPLY.find("the garden note").map(|i| i as u32 + 4);
    match (doc, at) {
        (Some(doc), Some(at)) => {
            let position = doc.borrow().point_for(at).map(|p| p + point(px(1.), px(6.)));
            if let Some(position) = position {
                mouse(
                    r,
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Right,
                        position,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                mouse(
                    r,
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Right,
                        position,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                    }),
                    cx,
                );
            }
            r.d.frames(200, cx).await;
            r.d.shot("file-link-menu", r.bounds(pane, cx), cx).await;
            // The rows (`file_actions::link_rows`): Open, Open beside, Open in new tab,
            // Reveal in Files, Reveal in Finder, Open with default app, Copy path, Copy link.
            let pick = async |r: &mut Run, row: usize, cx: &mut AsyncApp| {
                if let Some(position) = position {
                    mouse(
                        r,
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Right,
                            position,
                            modifiers: Modifiers::default(),
                            click_count: 1,
                            first_mouse: false,
                        }),
                        cx,
                    );
                    mouse(
                        r,
                        PlatformInput::MouseUp(MouseUpEvent {
                            button: MouseButton::Right,
                            position,
                            modifiers: Modifiers::default(),
                            click_count: 1,
                        }),
                        cx,
                    );
                }
                r.d.frames(200, cx).await;
                for _ in 0..row {
                    r.d.key(125, "\u{F701}", 0);
                    r.d.frames(30, cx).await;
                }
                r.d.key(36, "\r", 0);
                r.d.frames(300, cx).await;
            };
            // The menu opened above is dismissed first.
            r.d.key(53, "\u{1b}", 0);
            r.d.frames(100, cx).await;
            pick(r, 4, cx).await;
            let selected = r.d.read(cx, |ws, cx| ws.first_files().map(|f| f.read(cx).selection_for_test())).unwrap_or_default();
            r.d.ok(
                "a message link's right-click menu reveals its note in Files",
                selected == ["Ideas/Garden.md"],
                format!("{selected:?} at {position:?}"),
            );
            let _ = crate::file_actions::take_for_check();
            pick(r, 5, cx).await;
            let finder = crate::file_actions::take_for_check();
            r.d.ok(
                "…reveals it in Finder",
                finder.iter().any(|f| f.starts_with("finder:") && f.ends_with("Ideas/Garden.md")),
                format!("{finder:?}"),
            );
            pick(r, 7, cx).await;
            let copied = crate::app_clipboard::test_copied().last().and_then(|item| item.text()).unwrap_or_default();
            r.d.ok("…copies its full path", copied.ends_with("/Ideas/Garden.md") && copied.starts_with('/'), &copied);
            pick(r, 1, cx).await;
            let open = r.d.read(cx, |ws, _| {
                ws.ordered_panes().into_iter().any(|id| ws.pane(&id).is_some_and(|p| p.resource.as_deref() == Some("Ideas/Garden.md")))
            });
            r.d.ok("…and opens it", open, "not open");
        }
        _ => r.d.ok("the rich reply has its garden link", false, "no message"),
    }
}

/// `@` lists the tab the user is on first, a book even before web pages,
/// and a book mentioned while open carries the reader's place: chapter,
/// page in the chapter, progress, the chapter's number for read_book and
/// the text on screen.
async fn book_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let page = scratch_dir().join("web-garden.html");
    let url = format!("file://{}", page.display());
    let chat = r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.chat_view(id).is_some())).unwrap_or_default();
    r.d.act(cx, |ws, window, cx| ws.open_url(&url, Some(&chat), window, cx));
    r.d.until(15000, cx, |cx| r.d.read(cx, |ws, cx| ws.chat_mention_sources(cx).pages.iter().any(|p| p.url == url))).await;
    let _ = std::fs::create_dir_all(r.vault.join("Books"));
    let path = "Books/Attention.epub";
    let _ = epub_engine::fixture::write(&r.vault.join(path));
    r.d.act(cx, |ws, window, cx| ws.open_file(&r.vault.join(path), true, window, cx));
    let placed = r.d.until(15000, cx, |cx| r.d.read(cx, |ws, cx| ws.book_place(path, cx)).is_some()).await.is_some();
    r.d.frames(200, cx).await;
    r.focus(pane, cx);
    r.d.frames(100, cx).await;
    cx.update(|cx| pane.update(cx, |pane, cx| pane.set_composer_text_for_test(String::new(), cx)));
    r.d.type_text("What happens here @");
    r.d.until(2000, cx, |cx| cx.update(|cx| pane.read(cx).menu_rows()).is_some_and(|rows| !rows.is_empty())).await;
    let rows = cx.update(|cx| pane.read(cx).menu_rows()).unwrap_or_default();
    r.d.ok(
        "@ lists the tab the user is on first: the open book, above the open web page",
        placed && rows.first().map(String::as_str) == Some(path) && rows.contains(&format!("web:{url}")),
        format!("placed {placed} {rows:?}"),
    );
    r.d.shot("book-mention-menu", r.bounds(pane, cx), cx).await;
    r.d.key(36, "\r", 0);
    let read = |cx: &mut AsyncApp| cx.update(|cx| pane.read(cx).draft_records(cx)).into_iter().find(|r| r.kind == "document");
    let located =
        r.d.until(10000, cx, |cx| read(cx).and_then(|d| d.object("position").and_then(|p| p.get("text")).cloned()).is_some())
            .await
            .is_some();
    let record = read(cx);
    let position = record.as_ref().and_then(|d| d.object("position")).cloned().unwrap_or_default();
    let n = |k: &str| position.get(k).and_then(|v| v.as_f64()).unwrap_or(0.);
    let chapter = position.get("chapter").and_then(|v| v.as_str()).unwrap_or("").to_owned();
    let shown = position.get("text").and_then(|v| v.as_str()).unwrap_or("").to_owned();
    let composer = r.composer_text(pane, cx);
    r.d.ok(
        "a book chosen while open carries the reader's chapter, page, progress, chapter number and the text on screen",
        located
            && record.as_ref().and_then(|d| d.text("title")) == Some("The Art of Paying Attention")
            && chapter == "Beginning with attention"
            && n("page") == 1.
            && n("pages") >= 1.
            && n("chapterNumber") == 1.
            && n("chapters") == 3.
            && shown.contains("Reading is a conversation with an idea")
            && composer.contains("The Art of Paying Attention · Beginning with attention"),
        format!("{composer:?} {record:?}"),
    );
    r.d.shot("book-chip", r.bounds(pane, cx), cx).await;
    let sent_before = r.record(pane, cx).map(|t| t.messages.len()).unwrap_or(0);
    r.d.key(36, "\r", 0);
    r.d.until(8000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.messages.len() >= sent_before + 2)).await;
    r.idle_with(pane, sent_before / 2 + 1, 8000, cx).await;
    let turn = r.log().into_iter().filter(|e| e["method"] == "turn/start").last();
    let projected = turn.as_ref().and_then(|t| t["params"]["input"][0]["text"].as_str().map(str::to_owned)).unwrap_or_default();
    r.d.ok(
        "sending tells the agent where the user was reading, how to cite it and read on, and what was on screen",
        projected.contains("where the user was reading when they mentioned it: chapter “Beginning with attention” (number 1 of 3 in document_outline), page 1 of")
            && projected.contains("cite as: [[Books/Attention.epub#")
            && projected.contains("read on from there: read_book with this path, chapter 1 and offset ")
            && projected.contains("text on the user's screen then:")
            && projected.contains("reading location when the message was sent: chapter “Beginning with attention”"),
        format!("{projected:?}"),
    );
    let opened = r.d.read(cx, |ws, cx| {
        let pages = ws.chat_mention_sources(cx).pages.into_iter().filter(|p| p.url == url).map(|p| p.tab);
        ws.tab_infos(cx).into_iter().filter(|t| t.shows.as_deref() == Some(path)).map(|t| t.id).chain(pages).collect::<Vec<_>>()
    });
    for id in opened {
        r.d.act(cx, |ws, window, cx| ws.close(&id, window, cx));
    }
    cx.update(|cx| pane.update(cx, |pane, cx| pane.set_composer_text_for_test(String::new(), cx)));
}

/// The plan's targets that M1 touches (docs/native-chat.md, Performance targets).
async fn perf_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    use crate::chat::perf;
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
    log::info!(
        "chat: perf open: rows derived in {:.2} ms ({:.2} ms of it the timeline's entries)",
        bucket("derive"),
        bucket("derive-entries")
    );
    let frame = Instant::now();
    r.d.draw();
    let first_frame = frame.elapsed().as_secs_f64() * 1000.;
    let (work, shaped) = perf::take();
    let work = work + derived;
    let rows = cx.update(|cx| pane.read(cx).row_count());
    log::info!(
        "chat: perf open: 1,000 turns loaded in {:?} (background), first frame {first_frame:.2} ms with {work:.2} ms of chat work, {shaped} lines shaped, {rows} rows ({before} shaped before)",
        loaded_at.unwrap_or_default()
    );
    let bytes = std::fs::metadata(
        chat_store::ThreadStore::open(&scratch_dir().join("store"), &r.vault.to_string_lossy())
            .unwrap()
            .dir()
            .join(format!("threads/{big}.json")),
    )
    .map(|m| m.len())
    .unwrap_or(0);
    r.d.ok(
        "the 1,000-turn chat opens: first frame's chat work under 8 ms",
        loaded_at.is_some() && work < 8.3,
        format!("{work:.2} ms, {bytes} bytes, load {:?}, {}", loaded_at, started.elapsed().as_millis()),
    );
    r.d.shot("big", r.bounds(pane, cx), cx).await;

    // Scrolling it from the end to the start.
    let bounds = r.bounds(pane, cx).unwrap_or_default();
    let at = bounds.center();
    let (mut works, mut draws) = (Vec::new(), Vec::new());
    for _ in 0..240 {
        let event = PlatformInput::ScrollWheel(ScrollWheelEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(120.))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        });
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
    r.d.frames(80, cx).await;
    let away = cx.update(|cx| !pane.read(cx).at_end());
    r.d.shot("scroll-to-end", r.bounds(pane, cx), cx).await;
    pane.update(cx, |pane, cx| pane.scroll_to_end(cx));
    r.d.frames(150, cx).await;
    let back = cx.update(|cx| pane.read(cx).at_end() && pane.read(cx).list_state().is_following_tail());
    r.d.ok(
        "scrolled up, Scroll to end shows; it goes back to the newest and follows it",
        away && back,
        format!("away {away}, back {back}"),
    );
    // The minimap: a strip per turn; a click goes to one.
    let minimap = cx.update(|cx| pane.read(cx).minimap.clone());
    let turns = cx.update(|cx| minimap.read(cx).item_count());
    minimap.update(cx, |map, cx| {
        map.hover_for_test(Some(500), cx);
        map.select(500, cx);
    });
    r.d.frames(150, cx).await;
    let row = cx.update(|cx| minimap.read(cx).row_of(500));
    let top = cx.update(|cx| pane.read(cx).list_state().logical_scroll_top().item_ix);
    r.d.shot("minimap", r.bounds(pane, cx), cx).await;
    minimap.update(cx, |map, cx| map.hover_for_test(None, cx));
    r.d.ok(
        "the minimap has a strip per turn; choosing one goes to it",
        turns == 1000 && row == Some(top),
        format!("{turns} turns, row {row:?}, top {top}"),
    );
    pane.update(cx, |pane, cx| pane.scroll_to_end(cx));

    // A fast stream: 200 tokens a second into a long reply, following the tail.
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    r.d.frames(100, cx).await;
    r.send(pane, "SPEED=200 WORDS=5000", cx).await;
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.meta.status == ThreadStatus::Running)).await;
    let (mut works, mut draws) = (Vec::new(), Vec::new());
    let started = Instant::now();
    perf::take();
    crate::chat::perf::take_buckets();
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
    log::info!("chat: perf stream buckets (ms over the run): {:?}", crate::chat::perf::take_buckets());
    let words = r.record(pane, cx).and_then(|t| t.messages.last().map(|m| m.text.split_whitespace().count())).unwrap_or(0);
    let following = cx.update(|cx| pane.read(cx).list_state().is_following_tail());
    log::info!(
        "chat: perf stream (200 tokens/s, {words} words after 12 s): chat work {} ; whole draw {} ; following {following}",
        stats(&works),
        stats(&draws)
    );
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
        std::fs::read_to_string(&log_file)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|e| e["type"] == kind)
            .collect()
    };
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    let ready = r.d.until(5000, cx, |cx| cx.update(|cx| hub.read(cx).service.claude.state == ProviderState::Ready)).await.is_some();
    let ids = cx.update(|cx| hub.read(cx).service.claude.models.iter().map(|m| m.id.clone()).collect::<Vec<_>>());
    r.d.ok(
        "Claude Code is found and lists its models",
        ready && ids == ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-4-5"],
        format!("{ids:?}"),
    );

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
    r.d.ok(
        "the model dropup opens on the chat's provider",
        open && shown.iter().map(|(_, id)| id.as_str()).eq(["fake-model", "fake-large"]),
        format!("{shown:?}"),
    );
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
    r.d.ok(
        "a starred model is kept under Favourites (in the scratch store)",
        favorites == [(ProviderId::Claude, "claude-sonnet-5-5".to_owned())] && saved.contains("claude:claude-sonnet-5-5"),
        format!("{favorites:?} {saved}"),
    );
    r.d.shot("picker-favorites", r.bounds(pane, cx), cx).await;

    // ---- choosing Claude starts its session; so does the composer's focus ----
    let launches = entries("launch").len();
    picker.update(cx, |picker, cx| {
        picker.show_section(Some(ProviderId::Claude), cx);
        picker.pick(0, cx);
        // Docked, a pick leaves the picker open on the model's levels (T3 67eebaca2).
        picker.close(cx);
    });
    let thread = |cx: &mut AsyncApp| cx.update(|cx| pane.read(cx).thread_id().map(str::to_owned));
    let started =
        r.d.until(5000, cx, |cx| {
            let id = thread(cx);
            id.is_some_and(|id| {
                cx.update(|cx| hub.read(cx).service.engine().thread(&id).is_some_and(|t| t.record.meta.provider_thread_id.is_some()))
            })
        })
        .await;
    let record = r.record(pane, cx);
    let settings = record.as_ref().map(|t| t.meta.settings.clone());
    r.d.ok(
        "choosing a Claude model starts its session before the first message",
        started.is_some()
            && record.as_ref().is_some_and(|t| t.messages.is_empty())
            && settings.as_ref().is_some_and(|s| s.provider() == ProviderId::Claude && s.model.as_deref() == Some("claude-opus-5-5"))
            && entries("launch").len() == launches + 1,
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
    r.d.ok(
        "focusing a new Claude chat's composer starts its session",
        focused.is_some() && r.record(pane, cx).is_some_and(|t| t.messages.is_empty()),
        format!("{} launches", entries("launch").len() - launches),
    );
    let started_on = r.record(pane, cx).map(|t| t.meta.settings);
    r.d.ok(
        "a new chat starts on the model last chosen",
        started_on.as_ref().is_some_and(|s| s.provider() == ProviderId::Claude && s.model.as_deref() == Some("claude-opus-5-5")),
        format!("{started_on:?}"),
    );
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
    r.d.ok(
        "the provider is fixed after the first message",
        !blocked && provider == Some(ProviderId::Claude),
        format!("{blocked} {provider:?}"),
    );
    let settings = r.record(pane, cx).map(|t| t.meta.settings.clone()).unwrap_or_default();
    let label = cx.update(|cx| {
        let catalog = hub.read(cx).service.claude.models.clone();
        models::traits_label(&models::traits(ProviderId::Claude, &settings, models::chosen(&settings, &catalog)))
    });
    r.d.ok("Opus's traits read Medium · 1M", label == "Medium · 1M", &label);
    let launches = entries("launch").len();
    pane.update(cx, |pane, cx| {
        pane.configure_for_test(SettingsPatch { model: Some(Some("claude-sonnet-5-5".into())), ..Default::default() }, cx)
    });
    let switched = r
        .d
        .until(5000, cx, |_| entries("control").iter().any(|c| c["subtype"] == "set_model" && c["request"]["model"] == "claude-sonnet-5-5"))
        .await;
    r.d.ok(
        "the model switches live, without a restart",
        switched.is_some() && entries("launch").len() == launches,
        format!("{switched:?}"),
    );
    let session = r.record(pane, cx).and_then(|t| t.meta.provider_thread_id);
    pane.update(cx, |pane, cx| pane.configure_for_test(SettingsPatch { effort: Some(Some("high".into())), ..Default::default() }, cx));
    let restarted = r.d.until(5000, cx, |_| entries("launch").len() == launches + 1).await;
    let relaunch = entries("launch").pop().unwrap_or_default();
    r.d.ok(
        "effort restarts the session, resuming it",
        restarted.is_some()
            && relaunch["effort"] == "high"
            && relaunch["resume"].as_str() == session.as_deref()
            && relaunch["model"] == "claude-sonnet-5-5",
        format!("{relaunch}"),
    );

    // ---- an approval ----
    r.send(pane, "RUN BASH please", cx).await;
    let asked = r.d.until(5000, cx, |cx| !r.approvals(pane, cx).is_empty()).await.is_some();
    let approval = r.approvals(pane, cx).first().cloned();
    r.d.ok(
        "Claude's approval waits above the composer",
        asked && approval.as_ref().is_some_and(|a| a.kind == ApprovalKind::Command && a.command.as_deref() == Some("ls Ideas 0")),
        format!("{approval:?}"),
    );
    r.d.frames(30, cx).await;
    r.d.shot("claude-approval", r.bounds(pane, cx), cx).await;
    let inline = cx.update(|cx| pane.read(cx).inline_approval_for_test(cx));
    r.d.ok(
        "Claude's approval shows on the step that asked",
        inline.is_some() && inline == approval.as_ref().and_then(|a| a.item.clone()),
        format!("{inline:?} for {:?}", approval.as_ref().map(|a| &a.item)),
    );
    if let Some(approval) = approval {
        pane.update(cx, |pane, cx| pane.respond(approval.request_id.clone(), ApprovalDecision::Accept, cx));
    }
    let answered = r.idle_with(pane, 3, 5000, cx).await;
    let last = r.record(pane, cx).and_then(|t| t.messages.last().map(|m| m.text.clone()));
    r.d.ok("allowing it lets the command run", answered && last.as_deref() == Some("The folder contains Garden.md."), format!("{last:?}"));

    // ---- a command, then an Edit of a note open in a tab (October 20, 2026: the app quit here) ----
    let videos = r.vault.join("Ideas/Videos.md");
    let _ = std::fs::write(
        &videos,
        "---\ndate: \"2026-10-20\"\ntags:\n  - unique-note\naliases: []\nrelated: \n- \"[[2026-10-20]]\"\n\n---\n# Tuesday, October 20\n---\n\n- Micrograd -> Makemore -> GPT Tokenizer -> Make GPT\n\n\nLinks\n- micrograd\n  - https://www.youtube.com/watch?v=VMj-3S1tku0\n- makemore (parts 1 through 5)\n  - https://youtu.be/PaCmpygFfXo?si=nUu9hx1SOuLreCG7\n- gpt tokenizer\n  - https://youtu.be/zduSFxRajkE?si=Y3ET_-JaLJoT9WwA\n- make gpt from scratch\n  - https://youtu.be/kCc8FmEb1nY?si=h22KCwDZYQ5zjQ9M\n- reproduce gpt2\n  - https://youtu.be/l8pRSuU81PU?si=qHAGdpW850UfOQuF\n",
    );
    // A kept tab behind the chat, in the chat's own tab strip.
    let chat_id = r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.chat_view(id).is_some_and(|c| c == *pane)));
    // The chat in front first: in `=all` the web and book steps before this
    // leave their browser tab active once the book's tabs close.
    if let Some(id) = chat_id.clone() {
        r.d.act(cx, |ws, window, cx| ws.activate(&id, false, window, cx));
        r.d.frames(100, cx).await;
    }
    let background = crate::host::LinkOptions { keep: true, background: true, side: false };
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
    let shown =
        opened.as_ref().and_then(|id| r.d.read(cx, |ws, cx| ws.note_view(id).map(|n| n.read(cx).editor().read(cx).text().to_owned())));
    if let Some(id) = chat_id.clone() {
        r.d.act(cx, |ws, window, cx| ws.activate(&id, false, window, cx));
    }
    let edit = r
        .record(pane, cx)
        .and_then(|t| t.activities.iter().rev().find(|a| a.kind == ActivityKind::FileChange).map(|a| (a.status, a.files.clone())));
    r.d.ok(
        "after a command, an allowed Edit of an open note shows in its tab and the work log",
        done && shown.as_deref().is_some_and(|t| t.contains("Part 2: MLP — https://www.youtube.com/watch?v=TCH_1BHY58I"))
            && edit
                .as_ref()
                .is_some_and(|(status, files)| *status == ActivityStatus::Completed && files.as_ref().is_some_and(|f| f.len() == 1)),
        format!("{done} {shown:?} {edit:?}"),
    );
    r.d.shot("claude-edit", r.bounds(pane, cx), cx).await;
    // The changed-files card's Open diff: the turn's diff in a dialog (`ui::DiffView`).
    let opened = r.d.with_window(cx, |window, cx| pane.update(cx, |pane, cx| pane.open_last_diff_for_test(window, cx))).unwrap_or(false);
    r.d.frames(120, cx).await;
    r.d.shot("claude-diff", None, cx).await;
    r.d.ok(
        "Open diff shows the turn's changes",
        opened && r.d.with_window(cx, |window, cx| ::ui::has_dialog(window, cx)).unwrap_or(false),
        "no dialog",
    );
    r.d.with_window(cx, |window, cx| ::ui::close_dialog(window, cx));
    r.d.frames(60, cx).await;

    // ---- Settings → Chat's model for new chats ----
    let choices: Vec<String> =
        cx.update(|cx| crate::chat::model_picker::new_chat_choices(cx)).into_iter().map(|(_, label)| label).collect();
    crate::chat::model_picker::set_new_chat_setting(Some(crate::chat::model_picker::ModelChoice {
        effort: Some("high".into()),
        ..crate::chat::model_picker::ModelChoice::chosen(ProviderId::Codex, "fake-large")
    }));
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    let pinned = cx.update(|cx| pane.read(cx).settings_for_test(cx));
    // The tutor follows new chats until it has its own model.
    let tutor_follows = crate::learn::agents::settings_for();
    crate::chat::model_picker::set_tutor_setting(Some(crate::chat::model_picker::ModelChoice {
        effort: Some("low".into()),
        ..crate::chat::model_picker::ModelChoice::chosen(ProviderId::Claude, "claude-opus-5-5")
    }));
    let tutor_own = crate::learn::agents::settings_for();
    crate::chat::model_picker::set_tutor_setting(None);
    r.d.ok(
        "the tutor starts on the model for new chats, or its own with its effort",
        tutor_follows.provider() == ProviderId::Codex
            && tutor_follows.model.as_deref() == Some("fake-large")
            && tutor_follows.effort.as_deref() == Some("high")
            && tutor_own.model.as_deref() == Some("claude-opus-5-5")
            && tutor_own.effort.as_deref() == Some("low"),
        format!("{tutor_follows:?} {tutor_own:?}"),
    );
    crate::chat::model_picker::set_new_chat_setting(None);
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    let automatic = cx.update(|cx| pane.read(cx).settings_for_test(cx));
    r.d.ok(
        "a model and effort chosen for new chats are where they start; Automatic is the last used",
        choices.len() == 6
            && choices[0] == "Automatic"
            && pinned.provider() == ProviderId::Codex
            && pinned.model.as_deref() == Some("fake-large")
            && pinned.effort.as_deref() == Some("high")
            && automatic.provider() == ProviderId::Claude
            && automatic.model.as_deref() == Some("claude-sonnet-5-5"),
        format!("{choices:?} {pinned:?} {automatic:?}"),
    );

    // ---- Settings → Chat's permissions for new chats ----
    let unset = crate::chat::model_picker::new_chat_mode();
    crate::chat::model_picker::set_new_chat_mode(RuntimeMode::FullAccess);
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    let full = cx.update(|cx| pane.read(cx).settings_for_test(cx)).mode;
    // A draft switched to Ask first, then New chat: the setting again.
    pane.update(cx, |pane, cx| {
        pane.configure_for_test(SettingsPatch { mode: Some(RuntimeMode::ApprovalRequired), ..Default::default() }, cx)
    });
    let switched = cx.update(|cx| pane.read(cx).settings_for_test(cx)).mode;
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    let again = cx.update(|cx| pane.read(cx).settings_for_test(cx)).mode;
    let row = crate::settings_dialog::rows(
        &note_model::settings::Settings::default(),
        None,
        crate::keymap::Mode::Regular,
        crate::keymap::Mode::Regular,
    )
    .into_iter()
    .any(|row| row.id == "chatNewChatMode" && row.title == "Permissions for new chats");
    crate::chat::model_picker::set_new_chat_mode(RuntimeMode::ApprovalRequired);
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    let back = cx.update(|cx| pane.read(cx).settings_for_test(cx)).mode;
    r.d.ok(
        "new chats start with Settings → Chat's permissions (Ask first unless set), whatever the last draft had",
        unset == RuntimeMode::ApprovalRequired
            && full == RuntimeMode::FullAccess
            && switched == RuntimeMode::ApprovalRequired
            && again == RuntimeMode::FullAccess
            && back == RuntimeMode::ApprovalRequired
            && row,
        format!("unset {unset:?}, set {full:?}, draft {switched:?}, new chat {again:?}, reset {back:?}, row {row}"),
    );
    question_steps(r, pane, ProviderId::Claude, "claude-sonnet-5-5", cx).await;
    orchestration_steps(r, pane, cx).await;
}

/// The agent controls (M4, and M5's rewind and fork), with Codex unless
/// said: `/` commands and `$` skills in the `@` menu's popup, prompt
/// history, queued follow-ups and Steer, Stop handing the queue back, the
/// meter and /compact, /usage, the resume banner and Claude's auto-compact
/// size, "Edit from here" and "Fork from here".
async fn controls_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    // These steps queue with Enter (Settings → Chat, "While a reply runs, send": Queue; the default steers).
    let _ = cx.update(|cx| crate::appearance::save("chatFollowUp", note_model::settings::SettingValue::Id("queue"), cx));
    use crate::checks::code::check::CMD;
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
        pane.configure_for_test(
            SettingsPatch { provider: Some(ProviderId::Codex), model: Some(Some("fake-model".into())), ..Default::default() },
            cx,
        );
    });
    r.d.until(5000, cx, |cx| cx.update(|cx| !pane.read(cx).hub().read(cx).service.codex.skills.is_empty())).await;
    r.d.frames(100, cx).await;

    // ---- / and $ ----
    r.focus(pane, cx);
    r.d.type_text("/");
    r.d.frames(150, cx).await;
    let shown = rows(cx).unwrap_or_default();
    r.d.ok(
        "/ lists the commands, then the skills, in the shared menu",
        shown == ["/model", "/new", "/compact", "/usage", "/side", "/btw", "/goal", "$brain"],
        format!("{shown:?}"),
    );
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
    r.d.ok(
        "Codex gets the $skill as written",
        sent && turn.as_ref().is_some_and(|t| t["params"]["prompt"].as_str().is_some_and(|p| p.starts_with("Use $brain the garden"))),
        format!("{turn:?}"),
    );

    // ---- prompt history ----
    r.focus(pane, cx);
    up(r);
    r.d.frames(80, cx).await;
    let recalled = r.composer_text(pane, cx);
    down(r);
    r.d.frames(80, cx).await;
    let restored = r.composer_text(pane, cx);
    r.d.ok(
        "↑ in an empty composer recalls the last prompt; ↓ restores the draft",
        recalled == "Use $brain the garden" && restored.is_empty(),
        format!("{recalled:?} then {restored:?}"),
    );

    // ---- queue and Steer ----
    r.send(pane, "SLOW", cx).await;
    r.d.until(5000, cx, |cx| {
        r.record(pane, cx).and_then(|t| t.messages.last().cloned()).is_some_and(|m| m.role == Role::Assistant && m.text.contains(". . ."))
    })
    .await;
    r.send(pane, "Make it short", cx).await;
    r.send(pane, "Queued later", cx).await;
    r.send(pane, "Third thought", cx).await;
    let order = |r: &Run, cx: &mut AsyncApp| -> Vec<String> {
        r.record(pane, cx).map(|t| t.meta.queued.iter().map(|q| q.text.clone()).collect()).unwrap_or_default()
    };
    let queued = order(r, cx);
    let foot = cx.update(|cx| pane.read(cx).foot_shown());
    r.d.ok(
        "Enter while a reply runs queues the message at the timeline's end",
        queued == ["Make it short", "Queued later", "Third thought"] && r.composer_text(pane, cx).is_empty() && foot,
        format!("{queued:?} {foot}"),
    );
    r.d.shot("queue", r.bounds(pane, cx), cx).await;
    let id_of = |r: &Run, cx: &mut AsyncApp, text: &str| {
        r.record(pane, cx).and_then(|t| t.meta.queued.iter().find(|q| q.text == text).map(|q| q.id.clone())).unwrap_or_default()
    };
    let third = id_of(r, cx, "Third thought");
    pane.update(cx, |pane, cx| pane.move_queued(&third, 0, cx));
    let moved = order(r, cx);
    pane.update(cx, |pane, cx| pane.remove_queued(&third, cx));
    let removed = order(r, cx);
    r.d.ok(
        "a queued message moves to a new place, and × removes it",
        moved == ["Third thought", "Make it short", "Queued later"] && removed == ["Make it short", "Queued later"],
        format!("{moved:?} then {removed:?}"),
    );
    // ⌘⇧↩ steers with the first.
    r.focus(pane, cx);
    r.d.key(36, "\r", crate::checks::code::check::CMD | crate::checks::code::check::SHIFT);
    let steered =
        r.d.until(8000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.messages.iter().any(|m| m.text == "Steered by “Make it short”.")))
            .await
            .is_some();
    let drained =
        r.d.until(8000, cx, |cx| {
            r.record(pane, cx).is_some_and(|t| {
                !t.meta.status.busy()
                    && t.meta.queued.is_empty()
                    && t.messages.last().is_some_and(|m| m.text.starts_with("Received “Queued later”"))
            })
        })
        .await
        .is_some();
    r.d.ok("Steer sends it into the reply; the rest goes out when the reply ends", steered && drained, format!("{steered} {drained}"));

    // ---- Stop hands the queue back ----
    r.send(pane, "SLOW", cx).await;
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.meta.status == ThreadStatus::Running)).await;
    r.send(pane, "After the stop", cx).await;
    pane.update(cx, |pane, cx| pane.stop(cx));
    let back =
        r.d.until(5000, cx, |cx| {
            r.record(pane, cx).is_some_and(|t| !t.meta.status.busy() && t.meta.queued.is_empty())
                && r.composer_text(pane, cx) == "After the stop"
        })
        .await
        .is_some();
    r.d.ok("Stop puts the queue back in the composer", back, r.composer_text(pane, cx));
    r.focus(pane, cx);
    clear(r);

    // ---- ⌥↑ takes the last queued message back to edit ----
    r.send(pane, "SLOW", cx).await;
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.meta.status == ThreadStatus::Running)).await;
    r.send(pane, "Edit me later", cx).await;
    r.focus(pane, cx);
    r.d.key(126, "\u{F700}", crate::checks::code::check::ALT);
    r.d.frames(100, cx).await;
    // Edited in place since November 4, 2026 (T3 7561c2e63): it stays queued meanwhile.
    let editing = cx.update(|cx| pane.read(cx).queue_edit_for_test());
    let edited = r.composer_text(pane, cx) == "Edit me later" && order(r, cx) == ["Edit me later"] && editing.is_some();
    r.d.ok(
        "⌥↑ in the composer takes the last queued message to edit in place",
        edited,
        format!("{:?} {:?} {editing:?}", r.composer_text(pane, cx), order(r, cx)),
    );
    pane.update(cx, |pane, cx| pane.stop(cx));
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some_and(|t| !t.meta.status.busy())).await;
    r.focus(pane, cx);
    clear(r);

    // ---- the meter, /compact and /usage ----
    let usage = r.record(pane, cx).and_then(|t| t.meta.usage);
    pane.update(cx, |pane, cx| pane.toggle_meter(cx));
    r.d.shot("meter", r.bounds(pane, cx), cx).await;
    pane.update(cx, |pane, cx| pane.toggle_meter(cx));
    r.d.ok(
        "the meter shows the context Codex reported",
        usage.as_ref().is_some_and(|u| u.used > 0 && u.max == Some(200_000)),
        format!("{usage:?}"),
    );
    r.send(pane, "/compact", cx).await;
    let compacted =
        r.d.until(8000, cx, |cx| {
            r.record(pane, cx).is_some_and(|t| {
                !t.meta.status.busy() && t.activities.iter().any(|a| a.kind == ActivityKind::Compaction && a.title.ends_with("→ 3k tokens"))
            })
        })
        .await
        .is_some();
    r.d.ok(
        "/compact runs a compaction, shown as a divider with its counts",
        compacted && r.log().iter().any(|e| e["method"] == "thread/compact/start"),
        "no compaction",
    );
    r.d.shot("compacted", r.bounds(pane, cx), cx).await;
    r.send(pane, "/usage", cx).await;
    let limits =
        r.d.until(8000, cx, |cx| {
            cx.update(|cx| matches!(pane.read(cx).hub().read(cx).service.limits, Some(chat_runtime::LimitsState::Ready(..))))
        })
        .await
        .is_some();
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
    r.d.until(5000, cx, |cx| {
        r.record(pane, cx)
            .and_then(|t| t.meta.note)
            .is_some_and(|n| std::fs::read_to_string(r.vault.join(&n.path)).is_ok_and(|t| t.matches("## You · ").count() == 3))
    })
    .await;
    let record = r.record(pane, cx).unwrap_or_else(|| unreachable!());
    let two = record.messages.iter().find(|m| m.text == "Two").map(|m| m.id.clone()).unwrap_or_default();
    let one = record.messages.iter().find(|m| m.text == "One").map(|m| m.id.clone()).unwrap_or_default();
    pane.update(cx, |pane, cx| pane.ask_rewind(&two, cx));
    r.d.shot("rewind", r.bounds(pane, cx), cx).await;
    pane.update(cx, |pane, cx| pane.rewind_to(&two, cx));
    let cut = r.d.until(5000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.messages.len() == 2)).await.is_some();
    let note =
        r.d.until(5000, cx, |cx| {
            r.record(pane, cx)
                .and_then(|t| t.meta.note)
                .is_some_and(|n| std::fs::read_to_string(r.vault.join(&n.path)).is_ok_and(|t| t.matches("## You · ").count() == 1))
        })
        .await
        .is_some();
    let composer = r.composer_text(pane, cx);
    r.d.ok(
        "Edit from here cuts the chat and its note, and the message comes back to edit",
        cut && note && composer == "Two" && r.log().iter().any(|e| e["method"] == "thread/revert"),
        format!("{cut} {note} {composer:?}"),
    );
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
    r.d.ok(
        "Fork from here opens a new chat with the conversation through that reply",
        fork.as_ref().is_some_and(|t| Some(&t.meta.id) != source.as_ref() && t.meta.title == "One (fork)" && t.messages.len() == 2),
        format!("{:?}", fork.map(|t| (t.meta.title, t.messages.len()))),
    );
    r.send(pane, "THREAD TURNS", cx).await;
    r.idle_with(pane, 2, 8000, cx).await;
    let remembered = r.record(pane, cx).and_then(|t| t.messages.last().map(|m| m.text.clone())).unwrap_or_default();
    r.d.ok(
        "the fork's Codex thread is forked at that turn",
        remembered.ends_with("Remembered: One.") && r.log().iter().any(|e| e["method"] == "thread/fork"),
        &remembered,
    );
    r.d.shot("fork", r.bounds(pane, cx), cx).await;

    // ---- Claude: compacting before the next message, and the auto-compact size ----
    // (The "Resume with less context" banner until October 28, 2026; `pane/compact.rs`.)
    let long = LONG_CHAT.to_owned();
    pane.update(cx, |pane, cx| pane.open_thread(Some(long), cx));
    let offered = r.d.until(5000, cx, |cx| cx.update(|cx| pane.read(cx).compacts_first(cx))).await.is_some();
    r.d.ok("a long Claude chat idle past its cache compacts before the next message (Compact 250k beside Send)", offered, "not offered");
    r.d.shot("resume", r.bounds(pane, cx), cx).await;
    // The scratch vault's settings, with Settings → Chat's size; put back afterwards.
    let settings_file = r.vault.join(".second-brain/settings.md");
    let previous = std::fs::read_to_string(&settings_file).ok();
    let _ = std::fs::create_dir_all(r.vault.join(".second-brain"));
    let _ = std::fs::write(&settings_file, "---\nchatAutoCompact: 200000\n---\n");
    let claude_log = scratch_dir().join("claude.jsonl");
    let launches = |kind: &str| -> Vec<serde_json::Value> {
        std::fs::read_to_string(&claude_log)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|e| e["type"] == kind)
            .collect()
    };
    let before = launches("launch").len();
    r.send(pane, "Hello again", cx).await;
    r.idle_with(pane, 2, 8000, cx).await;
    let launch = launches("launch").into_iter().skip(before).last().unwrap_or_default();
    let settings: serde_json::Value = launch["settings"].as_str().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
    r.d.ok(
        "Settings → Chat's size reaches Claude as its auto-compact window",
        settings["autoCompactWindow"] == 200_000,
        format!("{launch}"),
    );
    let gone = r.d.until(3000, cx, |cx| cx.update(|cx| pane.read(cx).return_compaction(cx).is_none())).await.is_some();
    let compacted = r.record(pane, cx).is_some_and(|t| t.turns.iter().any(|turn| turn.kind == Some(TurnKind::ReturnCompaction)));
    r.d.ok("sending compacted first, then sent; the offer goes", gone && compacted, format!("{gone} {compacted}"));
    match previous {
        Some(text) => drop(std::fs::write(&settings_file, text)),
        None => drop(std::fs::remove_file(&settings_file)),
    }
    draft_steps(r, pane, cx).await;
    list_steps(r, pane, cx).await;
    notify_steps(r, pane, cx).await;
    question_steps(r, pane, ProviderId::Codex, "fake-model", cx).await;
}

/// Notifications: a reply finishing in a chat that isn't shown is told
/// (to the recorder; nothing real is posted), and clicking it brings the chat up.
async fn notify_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    pane.update(cx, |pane, cx| {
        pane.open_thread(None, cx);
        pane.configure_for_test(
            SettingsPatch { provider: Some(ProviderId::Codex), model: Some(Some("fake-model".into())), ..Default::default() },
            cx,
        );
    });
    r.send(pane, "SLOW notify me", cx).await;
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.meta.status == ThreadStatus::Running)).await;
    let chat = cx.update(|cx| pane.read(cx).thread_id().map(str::to_owned)).unwrap_or_default();
    let organize = cx.update(|cx| crate::organize::Organize::get(cx));
    let recorder = cx.update(|cx| organize.read(cx).recorder.clone());
    let before = recorder.as_ref().map(|r| r.posted.lock().unwrap().len()).unwrap_or(0);
    // Away from it while it works.
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    let told =
        r.d.until(15000, cx, |_| {
            recorder.as_ref().is_some_and(|rec| {
                rec.posted.lock().unwrap().iter().skip(before).any(|p| p.id == format!("chat:{chat}") && p.title == "Reply finished")
            })
        })
        .await
        .is_some();
    let posted: Vec<String> = recorder
        .as_ref()
        .map(|rec| rec.posted.lock().unwrap().iter().skip(before).map(|p| format!("{} {}", p.id, p.title)).collect())
        .unwrap_or_default();
    r.d.ok("a reply finishing in a chat not on screen is told, with the chime", told, format!("{posted:?}"));
    organize.update(cx, |o, cx| o.click_for_test(&format!("chat:{chat}"), cx));
    r.d.frames(200, cx).await;
    let shown = r.d.read(cx, |ws, cx| ws.shows_chat(&chat, cx));
    r.d.ok("clicking the notification brings the chat up", shown, format!("{chat} shown {shown}"));
}

/// The chat list (docs/ai-chat.md): docked or a drawer, pins, settling,
/// renaming, statuses.
async fn list_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let list = |cx: &mut AsyncApp| cx.update(|cx| pane.read(cx).chat_list_for_test(cx));
    if !cx.update(|cx| pane.read(cx).chat_list_shown()) {
        pane.update(cx, |pane, cx| pane.toggle_chat_list(cx));
    }
    r.d.frames(150, cx).await;
    let shown = cx.update(|cx| pane.read(cx).chat_list_shown());
    let (_, active, _, _) = list(cx);
    r.d.ok("the panel button shows the chat list, docked or as a drawer", shown && active.len() >= 2, format!("{active:?}"));
    r.d.shot("chat-list", r.bounds(pane, cx), cx).await;
    // Pin one active chat, settle another, rename a third (loaded first if needed).
    let ids: Vec<(String, String)> = cx.update(|cx| {
        let pane = pane.read(cx);
        pane.hub()
            .read(cx)
            .service
            .summaries()
            .iter()
            .filter(|s| s.lifecycle.pinned_at.is_none())
            .map(|s| (s.id.clone(), s.title.clone()))
            .collect()
    });
    let (_, active, _, _) = list(cx);
    let ids: Vec<(String, String)> = ids.into_iter().filter(|(_, t)| active.contains(t)).collect();
    let (Some((pin, pin_title)), Some((settle, settle_title)), Some((rename, _))) =
        (ids.first().cloned(), ids.get(1).cloned(), ids.get(2).cloned())
    else {
        r.d.ok("the chat list has three active chats to organize", false, format!("{ids:?}"));
        return;
    };
    pane.update(cx, |pane, cx| {
        pane.organize_chat(&pin, chat_model::lifecycle::OrganizeAction::Pin, cx);
        pane.organize_chat(&settle, chat_model::lifecycle::OrganizeAction::Settle, cx);
        pane.rename_chat(&rename, "Renamed from the list", cx);
    });
    let done =
        r.d.until(5000, cx, |cx| {
            let (pinned, active, settled, _) = list(cx);
            pinned.first() == Some(&pin_title)
                && settled.contains(&settle_title)
                && active.iter().chain(&pinned).any(|t| t == "Renamed from the list")
        })
        .await
        .is_some();
    let (pinned, active, settled, statuses) = list(cx);
    r.d.ok(
        "Pin puts a chat on top, Settle shelves one, Rename renames one",
        done,
        format!("pinned {pinned:?} active {active:?} settled {settled:?}"),
    );
    r.d.shot("chat-list-organized", r.bounds(pane, cx), cx).await;
    pane.update(cx, |pane, cx| {
        pane.organize_chat(&pin, chat_model::lifecycle::OrganizeAction::Unpin, cx);
        pane.organize_chat(&settle, chat_model::lifecycle::OrganizeAction::Unsettle, cx);
    });
    r.d.frames(100, cx).await;
    let (pinned, _, settled, _) = list(cx);
    r.d.ok(
        "Unpin and Un-settle put them back",
        !pinned.contains(&pin_title) && !settled.contains(&settle_title),
        format!("{pinned:?} {settled:?} statuses {statuses:?}"),
    );

    // Pressing and dragging: the last active chat to the top of the chats,
    // then the first into Pinned (pinning it), with real mouse events. The
    // row lifts after 6 px; the section labels then open and the rows slide.
    r.d.frames(150, cx).await;
    let summaries = cx.update(|cx| pane.read(cx).hub().read(cx).service.summaries());
    let id_of = |title: &str| summaries.iter().find(|s| s.title == title).map(|s| s.id.clone()).unwrap_or_default();
    let (_, active, _, _) = list(cx);
    let row = |cx: &mut AsyncApp, title: &str| cx.update(|cx| pane.read(cx).chat_row_bounds(&id_of(title)));
    // The last chat still on screen (more chats than fit scroll off the end).
    let bottom = r.bounds(pane, cx).map_or(px(f32::MAX), |b| b.bottom() - px(8.));
    let last = active.iter().rev().find(|title| row(cx, title).is_some_and(|b| b.bottom() <= bottom)).cloned();
    let (Some(first), Some(last)) = (active.first().cloned(), last) else { return };
    let modifiers = Modifiers::default();
    let glide = |r: &Run, cx: &mut AsyncApp, from: Point<Pixels>, to: Point<Pixels>| {
        for step in 1..=10 {
            let t = step as f32 / 10.;
            let position = point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
            mouse(r, PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: Some(MouseButton::Left), modifiers }), cx);
        }
    };
    let Some(from) = row(cx, &last) else {
        r.d.ok("the list's rows can be dragged", false, "rows not drawn");
        return;
    };
    let start = from.center();
    mouse(
        r,
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: start,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
    let lift = point(start.x, start.y - px(12.));
    glide(r, cx, start, lift);
    r.d.frames(400, cx).await;
    let Some(to) = row(cx, &first) else { return };
    let aim = point(to.center().x, to.top() + px(10.));
    glide(r, cx, lift, aim);
    r.d.frames(400, cx).await;
    let lifted = cx.update(|cx| pane.read(cx).chat_drag_for_test());
    r.d.shot("chat-list-drag", r.bounds(pane, cx), cx).await;
    mouse(r, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: aim, modifiers, click_count: 1 }), cx);
    r.d.until(3000, cx, |cx| !cx.update(|cx| pane.read(cx).chat_list_moving())).await;
    let (_, after, _, _) = list(cx);
    r.d.ok(
        "pressing and dragging a chat lifts it, the rows make room, and dropping it puts it there",
        lifted.as_ref().is_some_and(|(id, target)| *id == id_of(&last) && *target == Some((chat_model::lifecycle::Section::Active, 0)))
            && after.first() == Some(&last),
        format!("lifted {lifted:?}; {active:?} → {after:?}"),
    );
    // Onto a pinned chat: pinned, at that place.
    let (pinned_list, _, _, _) = list(cx);
    let Some(pinned_first) = pinned_list.first().cloned() else { return };
    let Some(from) = row(cx, &first) else { return };
    let start = from.center();
    mouse(
        r,
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: start,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
    let lift = point(start.x, start.y - px(12.));
    glide(r, cx, start, lift);
    r.d.frames(400, cx).await;
    let Some(onto) = row(cx, &pinned_first) else { return };
    let aim = point(onto.center().x, onto.top() + px(10.));
    glide(r, cx, lift, aim);
    r.d.frames(400, cx).await;
    let verb = cx.update(|cx| pane.read(cx).chat_drag_for_test());
    r.d.shot("chat-list-drag-pin", r.bounds(pane, cx), cx).await;
    mouse(r, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: aim, modifiers, click_count: 1 }), cx);
    let pinned_now = r.d.until(4000, cx, |cx| list(cx).0.first() == Some(&first)).await.is_some();
    r.d.ok("dragging a chat among the pinned ones pins it there", pinned_now, format!("{verb:?} → {:?}", list(cx).0));
    let first_id = id_of(&first);
    pane.update(cx, |pane, cx| pane.organize_chat(&first_id, chat_model::lifecycle::OrganizeAction::Unpin, cx));
    r.d.frames(100, cx).await;
    // A wide pane docks the list beside the chat.
    if let Some(chat_pane) = r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.chat_view(id).is_some_and(|c| c == *pane))) {
        r.d.act(cx, |ws, window, cx| {
            ws.activate(&chat_pane, false, window, cx);
            ws.maximize_active(true, window, cx);
        });
        r.d.frames(300, cx).await;
        let docked = cx.update(|cx| pane.read(cx).chat_list_shown());
        r.d.shot("chat-list-docked", r.bounds(pane, cx), cx).await;
        // Hovering a card: Settle takes the status's place, the name giving way.
        if let Some(bounds) = row(cx, &last) {
            mouse(r, PlatformInput::MouseMove(MouseMoveEvent { position: bounds.center(), pressed_button: None, modifiers }), cx);
            r.d.frames(150, cx).await;
            r.d.shot("chat-list-hover", r.bounds(pane, cx), cx).await;
        }
        r.d.ok("a wide chat pane docks the list beside the chat", docked, "not shown");
        r.d.act(cx, |ws, window, cx| ws.maximize_active(false, window, cx));
        r.d.frames(200, cx).await;
    }
}

/// Unsent drafts: each chat keeps its own, on disk (`chat-drafts.json`).
async fn draft_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    // Codex: a Claude chat is made as soon as its composer has focus (prestart).
    let new_codex_chat = |cx: &mut AsyncApp| {
        pane.update(cx, |pane, cx| {
            pane.open_thread(None, cx);
            pane.configure_for_test(
                SettingsPatch { provider: Some(ProviderId::Codex), model: Some(Some("fake-model".into())), ..Default::default() },
                cx,
            );
        })
    };
    let saved = || -> serde_json::Value {
        std::fs::read(scratch_dir().join("store").join("chat-drafts.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    };
    new_codex_chat(cx);
    r.send(pane, "Draft home", cx).await;
    r.idle_with(pane, 1, 8000, cx).await;
    let chat = cx.update(|cx| pane.read(cx).thread_id().map(str::to_owned)).unwrap_or_default();
    r.focus(pane, cx);
    r.d.type_text("Half a thought");
    r.d.frames(60, cx).await;
    new_codex_chat(cx);
    r.d.frames(60, cx).await;
    let elsewhere = r.composer_text(pane, cx);
    r.focus(pane, cx);
    r.d.type_text("A new chat's words");
    r.d.frames(60, cx).await;
    // Written to disk, then read back from there.
    pane.update(cx, |pane, _| pane.write_drafts());
    let on_disk = saved();
    let open = chat.clone();
    pane.update(cx, |pane, cx| pane.open_thread(Some(open), cx));
    r.d.frames(60, cx).await;
    let back = r.composer_text(pane, cx);
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    r.d.frames(60, cx).await;
    let new_back = r.composer_text(pane, cx);
    r.d.ok(
        "each chat keeps its unsent draft, saved beside the chats",
        elsewhere.is_empty()
            && back == "Half a thought"
            && new_back == "A new chat's words"
            && on_disk[&chat]["text"] == "Half a thought"
            && on_disk["new"]["text"] == "A new chat's words",
        format!("elsewhere {elsewhere:?}, back {back:?}, new {new_back:?}, saved {on_disk}"),
    );
    pane.update(cx, |pane, cx| pane.set_composer_text_for_test(String::new(), cx));
    let open = chat.clone();
    pane.update(cx, |pane, cx| pane.open_thread(Some(open), cx));
    r.d.frames(60, cx).await;
    pane.update(cx, |pane, cx| pane.set_composer_text_for_test(String::new(), cx));
    r.d.frames(60, cx).await;
    let left = r.composer_text(pane, cx);
    pane.update(cx, |pane, _| pane.write_drafts());
    let on_disk = saved();
    r.d.ok(
        "an emptied draft is forgotten",
        left.is_empty() && on_disk.get(&chat).is_none() && on_disk.get("new").is_none(),
        format!("{left:?} {on_disk}"),
    );
}

/// A question from the agent (M5, T3's pending-input panel), on `provider`:
/// its options in a banner on the composer, chosen with a number key, or
/// answered in the composer; a draft put aside meanwhile comes back.
async fn question_steps(r: &mut Run, pane: &Entity<ChatPane>, provider: ProviderId, model: &str, cx: &mut AsyncApp) {
    let agent = provider.name();
    pane.update(cx, |pane, cx| {
        pane.open_thread(None, cx);
        pane.configure_for_test(SettingsPatch { provider: Some(provider), model: Some(Some(model.into())), ..Default::default() }, cx);
    });
    r.d.frames(100, cx).await;
    let question = |r: &Run, cx: &mut AsyncApp| r.approvals(pane, cx).into_iter().find(|a| a.kind == ApprovalKind::Question);
    let chose = |r: &Run, cx: &mut AsyncApp, answer: &str| {
        r.record(pane, cx).is_some_and(|t| {
            !t.meta.status.busy()
                && t.messages.iter().any(|m| m.role == Role::Assistant && m.text.contains(&format!("You chose {answer}.")))
        })
    };

    // ---- a number key ----
    r.send(pane, "ASK ME about the summary", cx).await;
    let asked = r.d.until(8000, cx, |cx| question(r, cx).is_some()).await.is_some();
    r.d.frames(150, cx).await;
    let options = question(r, cx)
        .and_then(|q| q.questions)
        .map(|q| q[0].options.iter().map(|o| o.label.clone()).collect::<Vec<_>>())
        .unwrap_or_default();
    let placeholder = cx.update(|cx| pane.read(cx).question_placeholder_for_test(cx));
    r.d.ok(
        &format!("{agent}'s question shows its options on the composer"),
        asked && options == ["Formal", "Casual"] && placeholder.is_some(),
        format!("{options:?} {placeholder:?}"),
    );
    r.d.shot(&format!("question-{}", agent.to_lowercase()), r.bounds(pane, cx), cx).await;
    let handle = cx.update(|cx| pane.read(cx).focus_handle.clone());
    r.d.with_window(cx, |window, cx| window.focus(&handle, cx));
    r.d.draw();
    r.d.type_text("2");
    let answered = r.d.until(8000, cx, |cx| chose(r, cx, "Casual")).await.is_some();
    r.d.ok(
        "2 chooses the second option and sends it",
        answered && question(r, cx).is_none(),
        format!("{:?}", r.record(pane, cx).and_then(|t| t.messages.last().map(|m| m.text.clone()))),
    );

    // ---- a typed answer (Codex) or a choice that sets a typed one aside (Claude) ----
    r.send(pane, "ASK ME again", cx).await;
    r.d.until(8000, cx, |cx| question(r, cx).is_some()).await;
    r.d.frames(100, cx).await;
    r.focus(pane, cx);
    r.d.type_text("Brief");
    if provider == ProviderId::Codex {
        r.d.key(36, "\r", 0);
        let typed = r.d.until(8000, cx, |cx| chose(r, cx, "Brief")).await.is_some();
        r.d.ok(
            "an answer typed in the composer goes instead, with Enter",
            typed && r.composer_text(pane, cx).is_empty(),
            r.composer_text(pane, cx),
        );
    } else {
        pane.update(cx, |pane, cx| pane.choose_option(0, cx));
        let chosen = r.d.until(8000, cx, |cx| chose(r, cx, "Formal")).await.is_some();
        r.d.frames(100, cx).await;
        let text = r.composer_text(pane, cx);
        r.d.ok("choosing an option sends it and gives the typed words back to the composer", chosen && text == "Brief", text);
        r.focus(pane, cx);
        r.d.key(0, "a", crate::checks::code::check::CMD);
        r.d.key(51, "\u{8}", 0);
    }

    // ---- Dismiss ----
    r.send(pane, "ASK ME once more", cx).await;
    r.d.until(8000, cx, |cx| question(r, cx).is_some()).await;
    pane.update(cx, |pane, cx| pane.dismiss_question(cx));
    let skipped =
        r.d.until(8000, cx, |cx| r.record(pane, cx).is_some_and(|t| !t.meta.status.busy()) && question(r, cx).is_none()).await.is_some();
    let last = r.record(pane, cx).and_then(|t| t.messages.last().map(|m| m.text.clone())).unwrap_or_default();
    let expected = if provider == ProviderId::Codex { "You chose nothing." } else { "You skipped the question." };
    r.d.ok("× dismisses the question unanswered", skipped && last.contains(expected), last);
}

/// Subagents and background work (D13, T3's orchestration): an agent in the
/// timeline and the details card while it works, its own chat with its bar,
/// a background command's banner and the list's Waiting, a Codex agent.
async fn orchestration_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let agents = |r: &Run, cx: &mut AsyncApp| r.record(pane, cx).map(|t| t.meta.subagents.clone()).unwrap_or_default();
    pane.update(cx, |pane, cx| {
        pane.open_thread(None, cx);
        pane.configure_for_test(
            SettingsPatch { provider: Some(ProviderId::Claude), model: Some(Some("claude-sonnet-5-5".into())), ..Default::default() },
            cx,
        );
    });
    r.d.frames(100, cx).await;
    r.send(pane, "SUBAGENT please", cx).await;
    let working =
        r.d.until(8000, cx, |cx| agents(r, cx).first().is_some_and(|a| a.status == SubagentStatus::Running && a.progress.is_some()))
            .await
            .is_some();
    if !cx.update(|cx| pane.read(cx).details_open()) {
        pane.update(cx, |pane, cx| pane.toggle_details(cx));
    }
    r.d.frames(150, cx).await;
    r.d.shot("agent-working", r.bounds(pane, cx), cx).await;
    r.d.ok("a subagent shows in the timeline and the details card while it works", working, format!("{:?}", agents(r, cx)));
    let done =
        r.d.until(8000, cx, |cx| {
            agents(r, cx).first().is_some_and(|a| a.status == SubagentStatus::Completed)
                && r.record(pane, cx).is_some_and(|t| !t.meta.status.busy())
        })
        .await
        .is_some();
    r.d.frames(150, cx).await;
    r.d.shot("agent-done", r.bounds(pane, cx), cx).await;
    let agent = agents(r, cx).first().cloned();
    r.d.ok(
        "it finishes with its result kept",
        done && agent.as_ref().is_some_and(|a| a.result.as_deref() == Some("Found three sources.")),
        format!("{agent:?}"),
    );
    // Its own chat: read only, its bar in the composer's place; Open parent goes back.
    let parent = cx.update(|cx| pane.read(cx).thread_id().map(str::to_owned)).unwrap_or_default();
    if let Some(child) = agent.and_then(|a| a.child) {
        pane.update(cx, |pane, cx| pane.open_related(&child, cx));
        r.d.frames(200, cx).await;
        r.d.shot("agent-chat", r.bounds(pane, cx), cx).await;
        let words = r.record(pane, cx).map(|t| t.messages.iter().map(|m| m.text.clone()).collect::<Vec<_>>()).unwrap_or_default();
        r.d.ok(
            "its chat holds its prompt and its words",
            words.first().map(String::as_str) == Some("Find three sources about gardening in the vault.") && words.len() == 3,
            format!("{words:?}"),
        );
        pane.update(cx, |pane, cx| pane.open_related(&parent, cx));
        r.d.frames(100, cx).await;
    }
    // A background command: the reply ends with it running; the chat waits on it.
    r.send(pane, "BACKGROUND tests", cx).await;
    let waiting =
        r.d.until(8000, cx, |cx| {
            r.record(pane, cx).is_some_and(|t| !t.meta.status.busy())
                && cx.update(|cx| pane.read(cx).hub().read(cx).service.engine().thread(&parent).is_some_and(|t| t.background.len() == 1))
        })
        .await
        .is_some();
    r.d.frames(150, cx).await;
    r.d.shot("background-waiting", r.bounds(pane, cx), cx).await;
    let statuses = cx.update(|cx| pane.read(cx).chat_list_for_test(cx)).3;
    r.d.ok(
        "work left running shows on the composer, and the chat is Waiting in the list",
        waiting && statuses.iter().any(|s| s.ends_with(": Waiting")),
        format!("{statuses:?}"),
    );
    let resumed =
        r.d.until(8000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.messages.last().is_some_and(|m| m.text == "The tests passed.")))
            .await
            .is_some();
    r.d.ok(
        "when it finishes, Claude replies by itself",
        resumed,
        format!("{:?}", r.record(pane, cx).and_then(|t| t.messages.last().map(|m| m.text.clone()))),
    );
    // A Codex agent.
    pane.update(cx, |pane, cx| {
        pane.open_thread(None, cx);
        pane.configure_for_test(
            SettingsPatch { provider: Some(ProviderId::Codex), model: Some(Some("fake-model".into())), ..Default::default() },
            cx,
        );
    });
    r.send(pane, "SPAWN AGENT please", cx).await;
    let named = r.d.until(8000, cx, |cx| agents(r, cx).first().is_some_and(|a| a.title == "Darwin")).await.is_some();
    r.d.frames(150, cx).await;
    r.d.shot("codex-agent", r.bounds(pane, cx), cx).await;
    let finished = r.d.until(8000, cx, |cx| agents(r, cx).first().is_some_and(|a| a.status == SubagentStatus::Completed)).await.is_some();
    r.d.ok("a Codex agent shows by its nickname and finishes", named && finished, format!("{:?}", agents(r, cx)));
    pane.update(cx, |pane, cx| pane.toggle_details(cx));
}
