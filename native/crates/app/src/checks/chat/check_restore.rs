//! Where chats were left, what is open, and draft pictures
//! (`NOTOLIBRA_CHAT_TEST=restore`; docs/native-chat.md D9 and D10,
//! October 28, 2026):
//!
//! - a chat scrolled into its history comes back at the same row and
//!   offset after another chat is shown, after it was unloaded from memory,
//!   and after the chat runtime and the pane restart (read from the file);
//! - a chat left at its end that got a reply meanwhile opens at its end,
//!   still following;
//! - `<workspace_state>` reaches the fake Codex and the fake Claude with the
//!   open note in it, and stops when the pane's Share what's open is off
//!   (a choice kept with the layout);
//! - a draft's pictures stay with their chat, the first 4 MB survive a
//!   restart (the larger one doesn't), and sending removes their files.

use crate::checks::chat::check::*;
#[allow(unused_imports)]
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;

/// A finished Codex chat long enough to scroll.
pub const LONG: &str = "4e570000-0000-4000-8000-000000000001";

pub fn restore_thread(vault: &str) -> ThreadRecord {
    let at = 1_760_700_000_000i64;
    let mut messages = Vec::new();
    let mut turns = Vec::new();
    for n in 0..40 {
        let turn = format!("restore-turn-{n}");
        let at = at + n as i64 * 10_000;
        let message = |id: String, role: Role, text: String, created_at: i64| {
            Arc::new(ChatMessage {
                id,
                role,
                text,
                created_at,
                turn_id: Some(turn.clone()),
                streaming: None,
                steer: None,
                context: None,
                workspace: None,
                images: None,
                files: None,
            })
        };
        messages.push(message(format!("restore-u-{n}"), Role::User, format!("Question {n} about the garden."), at));
        let reply = (0..6)
            .map(|p| format!("Answer {n}, paragraph {p}: the beds are watered at dawn and the paths are kept clear of weeds."))
            .collect::<Vec<_>>()
            .join("\n\n");
        messages.push(message(format!("assistant:restore-a-{n}"), Role::Assistant, reply, at + 2000));
        turns.push(ChatTurn {
            id: turn,
            started_at: at,
            completed_at: Some(at + 3000),
            state: TurnState::Completed,
            error: None,
            kind: None,
            anchor: None,
        });
    }
    let meta: ThreadMeta = serde_json::from_value(
        json!({ "id": LONG, "vault": vault, "title": "A long garden chat", "createdAt": at, "updatedAt": at + 400_000,
        "settings": { "mode": "approval-required", "provider": "codex" }, "status": "idle", "linksMigrated": true }),
    )
    .unwrap();
    ThreadRecord { meta, messages, activities: Vec::new(), turns }
}

fn place(pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> (usize, f32, bool) {
    cx.update(|cx| pane.read(cx).scroll_place_for_test())
}

async fn show(r: &Run, pane: &Entity<ChatPane>, id: Option<&str>, cx: &mut AsyncApp) {
    let id = id.map(str::to_owned);
    pane.update(cx, |pane, cx| pane.open_thread(id, cx));
    r.d.until(3000, cx, |cx| cx.update(|cx| pane.read(cx).thread_id().is_none_or(|_| pane.read(cx).row_count() > 0))).await;
    r.d.frames(250, cx).await;
}

fn thread(pane: &Entity<ChatPane>, id: &str, cx: &mut AsyncApp) -> Option<ThreadRecord> {
    cx.update(|cx| pane.read(cx).hub().read(cx).service.engine().thread(id).map(|t| t.record.clone()))
}

/// The prompts the fake Codex got.
fn codex_prompts(r: &Run) -> Vec<String> {
    r.log().into_iter().filter(|e| e["method"] == "turn/start").map(|e| e["params"]["prompt"].as_str().unwrap_or("").to_owned()).collect()
}

fn big_png() -> Vec<u8> {
    // A real picture with 4.5 MB after its end: past what a draft keeps.
    let mut bytes = png(40);
    bytes.resize(bytes.len() + 4_500_000, 0);
    bytes
}

pub async fn restore_steps(r: &mut Run, first: Entity<ChatPane>, cx: &mut AsyncApp) {
    let pane = &first;
    let store = scratch_dir().join("store");
    // A note open beside the chat, for the workspace state.
    let note = r.vault.join("Ideas/Garden.md");
    r.d.act(cx, |ws, window, cx| ws.open_note(&note, None, LinkOptions::default(), None, false, window, cx));
    r.d.frames(300, cx).await;

    // ---- a chat scrolled into its history keeps its place ----
    show(r, pane, Some(LONG), cx).await;
    let rows = cx.update(|cx| pane.read(cx).row_count());
    let opened = place(pane, cx);
    r.d.ok("a chat opened the first time starts at its end, following", rows >= 80 && opened.2, format!("{rows} rows, {opened:?}"));
    pane.update(cx, |pane, _| pane.list_state().scroll_to(ListOffset { item_ix: 12, offset_in_item: px(30.) }));
    r.d.frames(250, cx).await;
    let scrolled = place(pane, cx);
    r.d.ok("scrolled into its history", scrolled.0 == 12 && (scrolled.1 - 30.).abs() < 1. && !scrolled.2, format!("{scrolled:?}"));

    // A second chat, left at its end while its reply is still to come.
    show(r, pane, None, cx).await;
    r.send(pane, "PAUSE hello from the other chat", cx).await;
    let other = cx.update(|cx| pane.read(cx).thread_id().map(str::to_owned)).unwrap_or_default();
    let at_end = place(pane, cx).2 && cx.update(|cx| pane.read(cx).at_end());
    show(r, pane, Some(LONG), cx).await;
    let back = place(pane, cx);
    r.d.ok(
        "switching back, the chat opens at the row and offset it was left at",
        at_end && back.0 == 12 && (back.1 - 30.).abs() < 1. && !back.2 && !cx.update(|cx| pane.read(cx).at_end()),
        format!("{back:?}"),
    );
    let replied =
        r.d.until(8000, cx, |cx| {
            thread(pane, &other, cx).is_some_and(|t| !t.meta.status.busy() && t.messages.iter().any(|m| m.role == Role::Assistant))
        })
        .await
        .is_some();
    show(r, pane, Some(&other), cx).await;
    let tail = place(pane, cx);
    let rows = cx.update(|cx| pane.read(cx).row_count());
    r.d.ok(
        "a chat left at its end that got a reply meanwhile opens at its end, still following",
        replied && tail.2 && cx.update(|cx| pane.read(cx).at_end()),
        format!("{tail:?} of {rows} rows"),
    );

    // ---- the workspace state goes with each message ----
    let prompt = codex_prompts(r).into_iter().rfind(|p| p.contains("hello from the other chat")).unwrap_or_default();
    let stored = thread(pane, &other, cx).and_then(|t| t.messages.iter().find(|m| m.role == Role::User).and_then(|m| m.workspace.clone()));
    r.d.ok(
        "Codex gets <workspace_state>: the vault, where notes go, the open note on screen",
        prompt.contains("<workspace_state>\nvault: Vault (")
            && prompt.contains("new notes default to: ")
            && prompt.contains("- note: Ideas/Garden.md [on screen]")
            && stored.as_deref().is_some_and(|s| s.contains("Ideas/Garden.md")),
        &prompt,
    );
    pane.update(cx, |pane, cx| pane.set_share_workspace(false, cx));
    r.send(pane, "nothing about the workspace please", cx).await;
    r.d.until(5000, cx, |_| codex_prompts(r).iter().any(|p| p.contains("nothing about the workspace please"))).await;
    let prompt = codex_prompts(r).into_iter().rfind(|p| p.contains("nothing about the workspace please")).unwrap_or_default();
    r.d.ok("with Share what's open off, it doesn't", !prompt.is_empty() && !prompt.contains("<workspace_state>"), &prompt);
    r.d.until(5000, cx, |cx| thread(pane, &other, cx).is_some_and(|t| !t.meta.status.busy())).await;

    // ---- a chat unloaded from memory keeps its place ----
    show(r, pane, Some(LONG), cx).await;
    pane.update(cx, |pane, _| pane.list_state().scroll_to(ListOffset { item_ix: 20, offset_in_item: px(12.) }));
    r.d.frames(250, cx).await;
    show(r, pane, Some(&other), cx).await;
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    hub.update(cx, |hub, cx| hub.command(Command::Unload { thread: LONG.into() }, cx));
    let unloaded = thread(pane, LONG, cx).is_none();
    show(r, pane, Some(LONG), cx).await;
    let reloaded = place(pane, cx);
    r.d.ok(
        "a chat unloaded from memory reopens where it was left",
        unloaded && reloaded.0 == 20 && (reloaded.1 - 12.).abs() < 1. && !reloaded.2,
        format!("unloaded {unloaded}, {reloaded:?}"),
    );

    // ---- draft pictures stay with their chat ----
    pane.update(cx, |pane, cx| {
        pane.set_composer_text_for_test("a draft with pictures".into(), cx);
        pane.add_images(vec![("small.png".into(), png(90)), ("big.png".into(), big_png())], cx);
    });
    r.d.frames(700, cx).await;
    let folder = store.join("chat-draft-images").join(LONG);
    let files = std::fs::read_dir(&folder).map(|d| d.count()).unwrap_or(0);
    r.d.ok("a draft's pictures are kept on disk, the first 4 MB of them", files == 1, format!("{files} files in {}", folder.display()));
    show(r, pane, Some(&other), cx).await;
    let elsewhere = cx.update(|cx| pane.read(cx).draft_images());
    show(r, pane, Some(LONG), cx).await;
    let returned = cx.update(|cx| pane.read(cx).draft_images());
    r.d.ok(
        "another chat's draft has none; back in the chat, both are there",
        elsewhere.is_empty() && returned == ["small.png", "big.png"],
        format!("{elsewhere:?} {returned:?}"),
    );

    // ---- restart: the runtime and the pane come back ----
    let Some(pane_id) = r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.chat_view(id).is_some_and(|v| v == *pane))) else {
        r.d.ok("the chat pane is in the layout", false, "no pane");
        return;
    };
    // The check lets go of the pane as a restart would; nothing else may
    // keep it (a live old pane wrote its stale draft back after the send).
    let old_pane = pane.downgrade();
    hub.update(cx, |hub, _| hub.service.shutdown());
    cx.update(|cx| crate::chat::forget_hub_for_test(&r.vault, cx));
    drop(hub);
    drop(first);
    crate::chat::pane::forget_positions_for_test();
    r.d.act(cx, |ws, window, cx| ws.reload_pane_for_test(&pane_id, window, cx));
    r.d.frames(200, cx).await;
    let Some(pane) = r.d.read(cx, |ws, _| ws.chat_view(&pane_id)) else {
        r.d.ok("the chat pane comes back", false, "no pane");
        return;
    };
    let pane = &pane;
    r.d.until(5000, cx, |cx| cx.update(|cx| pane.read(cx).row_count() > 0)).await;
    r.d.frames(300, cx).await;
    r.d.ok("the pane from before the restart is gone", old_pane.upgrade().is_none(), "still alive");
    let restarted = place(pane, cx);
    r.d.ok(
        "after a restart the chat reopens where it was left",
        cx.update(|cx| pane.read(cx).thread_id() == Some(LONG)) && restarted.0 == 20 && (restarted.1 - 12.).abs() < 1. && !restarted.2,
        format!("{restarted:?}"),
    );
    let (text, images) = (r.composer_text(pane, cx), cx.update(|cx| pane.read(cx).draft_images()));
    r.d.ok(
        "its draft comes back with the picture kept; the one past 4 MB doesn't",
        text == "a draft with pictures" && images == ["small.png"],
        format!("{text:?} {images:?}"),
    );
    let shares = cx.update(|cx| pane.read(cx).shares_workspace());
    r.d.ok("the pane's Share what's open stays off", !shares, format!("{shares}"));
    pane.update(cx, |pane, cx| pane.set_share_workspace(true, cx));

    // ---- sending takes the draft's files ----
    r.focus(pane, cx);
    // A focused, idle composer (its cursor blinking) doesn't write the
    // unchanged draft again.
    r.d.frames(300, cx).await;
    let modified = || std::fs::metadata(store.join("chat-drafts.json")).and_then(|m| m.modified()).ok();
    let before = modified();
    r.d.frames(1500, cx).await;
    r.d.ok("an unchanged draft isn't written again", before.is_some() && modified() == before, format!("{before:?} → {:?}", modified()));
    r.d.key(36, "\r", 0);
    r.d.frames(50, cx).await;
    r.d.until(8000, cx, |cx| {
        r.record(pane, cx)
            .is_some_and(|t| !t.meta.status.busy() && t.messages.last().is_some_and(|m| m.role == Role::Assistant) && t.messages.len() > 80)
    })
    .await;
    r.d.frames(600, cx).await;
    let record = r.record(pane, cx);
    let sent = record
        .as_ref()
        .and_then(|t| t.messages.iter().rfind(|m| m.role == Role::User))
        .map(|m| (m.text.clone(), m.images.as_ref().map_or(0, Vec::len), m.workspace.is_some()));
    let drafts = std::fs::read_to_string(store.join("chat-drafts.json")).unwrap_or_default();
    r.d.ok(
        "sent, the draft goes with its picture and the workspace state, and its files are removed",
        sent == Some(("a draft with pictures".into(), 1, true)) && !folder.exists() && !drafts.contains(LONG),
        format!("{sent:?}, folder {}", folder.exists()),
    );
    let end = place(pane, cx);
    r.d.ok("and the chat follows its end again", end.2 && cx.update(|cx| pane.read(cx).at_end()), format!("{end:?}"));

    // ---- Claude gets the workspace state too ----
    claude_workspace(r, pane, cx).await;
}

async fn claude_workspace(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let log = scratch_dir().join("claude.jsonl");
    let messages = || -> Vec<String> {
        std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|e| e["type"] == "message")
            .map(|e| e["text"].as_str().unwrap_or("").to_owned())
            .collect()
    };
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    r.d.until(5000, cx, |cx| cx.update(|cx| hub.read(cx).service.claude.state == ProviderState::Ready)).await;
    show(r, pane, None, cx).await;
    pane.update(cx, |pane, cx| {
        pane.configure_for_test(
            SettingsPatch { provider: Some(ProviderId::Claude), model: Some(Some("claude-sonnet-5-5".into())), ..Default::default() },
            cx,
        )
    });
    r.send(pane, "hello claude", cx).await;
    r.d.until(8000, cx, |_| messages().iter().any(|m| m.starts_with("hello claude"))).await;
    let text = messages().into_iter().find(|m| m.starts_with("hello claude")).unwrap_or_default();
    r.d.ok(
        "Claude gets <workspace_state> too",
        text.contains("<workspace_state>\nvault: Vault (") && text.contains("Ideas/Garden.md"),
        &text,
    );
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some_and(|t| !t.meta.status.busy())).await;
    pane.update(cx, |pane, cx| pane.set_share_workspace(false, cx));
    r.send(pane, "quiet claude", cx).await;
    r.d.until(8000, cx, |_| messages().iter().any(|m| m.starts_with("quiet claude"))).await;
    let text = messages().into_iter().find(|m| m.starts_with("quiet claude")).unwrap_or_default();
    r.d.ok("and not when the pane doesn't share it", !text.is_empty() && !text.contains("<workspace_state>"), &text);
    pane.update(cx, |pane, cx| pane.set_share_workspace(true, cx));
}
