//! The composer's and the list's T3 Code parity, wave 1
//! (`NOTOLIBRA_CHAT_TEST=composer2`; docs/research/chat-t3code-parity-2026-11/features.md
//! §4, November 4, 2026), through real key events with the fake Codex and
//! Claude, and a slow chat store (`NOTOLIBRA_CHAT_LOAD_DELAY_MS`):
//!
//! - Enter while a stored chat loads sends to it once loaded, not to a new
//!   chat; a model chosen meanwhile is left alone;
//! - ↑ recalls only what you typed (not a wake, a scheduled run or a
//!   resume), and those messages carry their mark in the timeline;
//! - Enter inside a code fence starts a new line; with "⌘↩ always" Enter is
//!   a new line and ⌘↩ sends;
//! - while a reply runs Enter steers (the default) and ⌘↩ queues; with
//!   Queue chosen, the other way round;
//! - a question arriving while you type waits until you stop for 1.5 s,
//!   the composer untouched; a queued message can't be edited into its
//!   answer;
//! - a queued message is edited in place: Save keeps its place, Escape
//!   leaves it as it was, and if it is sent first what you typed stays;
//! - a 40 KiB paste attaches as `pasted-text.txt`, ⇧⌘V pastes it inline,
//!   and a message over 120,000 characters isn't sent;
//! - a model or effort change in a chat with messages leaves a divider;
//! - "Check again" checks the provider again;
//! - `/` lists Claude Code's own commands; Settings → Chat can keep skills
//!   out of `/`; `/tmp/x` and `$5` open no menu;
//! - the list by keyboard (↓ from the search, ↑↓, Enter, F2, ⇧F10), the
//!   header's title menu, ⇧⌘C, ⌥⌘P, ⇧⌘S, Mark unread, never settling,
//!   and a deleted chat leaving no draft, place or order behind.

use crate::checks::chat::check::*;
use crate::checks::code::check::{ALT, CMD, SHIFT};
#[allow(unused_imports)]
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;
use serde_json::json;
use std::sync::Arc;

const RETURN: u16 = 36;
const ESCAPE: u16 = 53;
const UP: u16 = 126;
const DOWN: u16 = 125;
const V: u16 = 9;
const C: u16 = 8;
const S: u16 = 1;
const P: u16 = 35;
const B: u16 = 11;
const F2: u16 = 120;
const F10: u16 = 109;

pub const LOADING: &str = "c2a00000-0000-4000-8000-000000000001";
pub const RECALL: &str = "c2a00000-0000-4000-8000-000000000002";
pub const QUIET: &str = "c2a00000-0000-4000-8000-000000000003";
pub const QUIET_TOO: &str = "c2a00000-0000-4000-8000-000000000004";

/// The stored chats: one to open while it loads, one with app-sent messages.
pub fn seed(store: &chat_store::ThreadStore, vault: &str) {
    let at = 1_762_000_000_000i64;
    let message = |id: &str, role: Role, text: &str, created_at: i64, turn: &str| {
        Arc::new(ChatMessage {
            id: id.into(),
            role,
            text: text.into(),
            created_at,
            turn_id: Some(turn.into()),
            streaming: None,
            steer: None,
            context: None,
            workspace: None,
            images: None,
            files: None,
        })
    };
    let meta = |id: &str, title: &str| -> ThreadMeta {
        serde_json::from_value(json!({ "id": id, "vault": vault, "title": title, "createdAt": at, "updatedAt": at + 60_000,
            "settings": { "mode": "approval-required", "provider": "codex", "model": "fake-model" }, "status": "idle", "linksMigrated": true }))
        .unwrap()
    };
    let turn = |id: &str, start: i64| ChatTurn {
        id: id.into(),
        started_at: start,
        completed_at: Some(start + 1000),
        state: TurnState::Completed,
        error: None,
        kind: None,
        anchor: None,
    };
    let _ = store.snapshot(&ThreadRecord {
        meta: meta(LOADING, "Loads slowly"),
        messages: vec![
            message("load-u1", Role::User, "An old question", at, "lt1"),
            message("assistant:load-a1", Role::Assistant, "An old answer", at + 500, "lt1"),
        ],
        activities: Vec::new(),
        turns: vec![turn("lt1", at)],
    });
    let _ = store.snapshot(&ThreadRecord {
        meta: meta(RECALL, "Typed and sent for me"),
        messages: vec![
            message("recall-u1", Role::User, "What I typed myself", at, "rt1"),
            message("assistant:recall-a1", Role::Assistant, "A reply", at + 500, "rt1"),
            message(
                "wake:child-1:ct1",
                Role::User,
                "The chat “Seed counter” ended [completed]. Its last reply: 42 seeds.",
                at + 1000,
                "rt2",
            ),
            message("assistant:recall-a2", Role::Assistant, "Noted the seeds.", at + 1500, "rt2"),
            message("schedule:sched-1:1762000002000", Role::User, "Morning digest of the garden", at + 2000, "rt3"),
            message("assistant:recall-a3", Role::Assistant, "Digest written.", at + 2500, "rt3"),
            message("limit-resume:rt3:0", Role::User, chat_model::limits::RESUME_TEXT, at + 3000, "rt4"),
            message("assistant:recall-a4", Role::Assistant, "Picked up.", at + 3500, "rt4"),
        ],
        activities: Vec::new(),
        turns: vec![turn("rt1", at), turn("rt2", at + 1000), turn("rt3", at + 2000), turn("rt4", at + 3000)],
    });
    for (id, title) in [(QUIET, "Quiet one"), (QUIET_TOO, "Quiet two")] {
        let _ = store.snapshot(&ThreadRecord {
            meta: meta(id, title),
            messages: vec![
                message(&format!("{id}-u"), Role::User, "Long ago", at, "qt"),
                message(&format!("assistant:{id}-a"), Role::Assistant, "Yes, long ago", at + 500, "qt"),
            ],
            activities: Vec::new(),
            turns: vec![turn("qt", at)],
        });
    }
}

async fn press(r: &Run, code: u16, chars: &str, modifiers: usize, cx: &mut AsyncApp) {
    r.d.key(code, chars, modifiers);
    r.d.frames(150, cx).await;
}

fn clear(r: &Run) {
    r.d.key(0, "a", CMD);
    r.d.key(51, "\u{8}", 0);
}

fn save(key: &str, value: &'static str, cx: &mut AsyncApp) {
    let _ = cx.update(|cx| crate::appearance::save(key, note_model::settings::SettingValue::Id(value), cx));
}

fn shown(pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> Option<String> {
    cx.update(|cx| pane.read(cx).thread_id().map(str::to_owned))
}

fn count_chats(pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> usize {
    cx.update(|cx| pane.read(cx).hub().read(cx).service.summaries().len())
}

fn queued(r: &Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> Vec<String> {
    r.record(pane, cx).map(|t| t.meta.queued.iter().map(|q| q.text.clone()).collect()).unwrap_or_default()
}

/// A new Codex chat, focused.
async fn fresh(r: &Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    pane.update(cx, |pane, cx| {
        pane.open_thread(None, cx);
        pane.configure_for_test(
            SettingsPatch { provider: Some(ProviderId::Codex), model: Some(Some("fake-model".into())), ..Default::default() },
            cx,
        );
    });
    r.d.frames(100, cx).await;
    r.focus(pane, cx);
}

/// Sends `text` and waits for a reply that is still running.
async fn start_slow(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> bool {
    r.send(pane, "SLOW", cx).await;
    r.d.until(6000, cx, |cx| {
        r.record(pane, cx).and_then(|t| t.messages.last().cloned()).is_some_and(|m| m.role == Role::Assistant && m.text.contains(". ."))
    })
    .await
    .is_some()
}

async fn stop(r: &Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    pane.update(cx, |pane, cx| pane.stop(cx));
    r.d.until(6000, cx, |cx| r.record(pane, cx).is_some_and(|t| !t.meta.status.busy())).await;
    r.d.frames(100, cx).await;
}

pub async fn composer2_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    // ---- a chat still loading ----
    let before = count_chats(pane, cx);
    pane.update(cx, |pane, cx| pane.open_thread(Some(LOADING.into()), cx));
    r.d.frames(50, cx).await;
    let loading = cx.update(|cx| pane.read(cx).hub().read(cx).service.is_loading(LOADING));
    r.focus(pane, cx);
    r.d.type_text("Sent while it loaded");
    r.d.key(RETURN, "\r", 0);
    r.d.frames(100, cx).await;
    pane.update(cx, |pane, cx| pane.configure_for_test(SettingsPatch { model: Some(Some("fake-large".into())), ..Default::default() }, cx));
    let still = shown(pane, cx);
    let draft = cx.update(|cx| pane.read(cx).settings_for_test(cx));
    let loaded =
        r.d.until(8000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.messages.iter().any(|m| m.text == "Sent while it loaded")))
            .await
            .is_some();
    let record = r.record(pane, cx);
    r.d.ok(
        "Enter while a stored chat loads sends to it once it has loaded, not to a new chat",
        loading
            && loaded
            && still.as_deref() == Some(LOADING)
            && shown(pane, cx).as_deref() == Some(LOADING)
            && count_chats(pane, cx) == before,
        format!("loading {loading} loaded {loaded} {still:?} chats {before} → {}", count_chats(pane, cx)),
    );
    r.d.ok(
        "a model chosen while it loaded changes neither it nor the new-chat draft",
        record.as_ref().is_some_and(|t| t.meta.settings.model.as_deref() == Some("fake-model"))
            && draft.model.as_deref() != Some("fake-large"),
        format!("{:?} draft {:?}", record.map(|t| t.meta.settings.model), draft.model),
    );
    r.idle_with(pane, 2, 8000, cx).await;

    // ---- ↑ recalls only what you typed; app-sent messages are marked ----
    pane.update(cx, |pane, cx| pane.open_thread(Some(RECALL.into()), cx));
    r.d.until(8000, cx, |cx| r.record(pane, cx).is_some()).await;
    r.d.frames(200, cx).await;
    r.focus(pane, cx);
    press(r, UP, "\u{F700}", 0, cx).await;
    let recalled = r.composer_text(pane, cx);
    press(r, UP, "\u{F700}", 0, cx).await;
    let older = r.composer_text(pane, cx);
    r.d.ok(
        "↑ recalls what you typed, not a wake, a scheduled run or a resume (T3 5569a42bf)",
        recalled == "What I typed myself" && older == recalled,
        format!("{recalled:?} then {older:?}"),
    );
    press(r, DOWN, "\u{F701}", 0, cx).await;
    let labels = cx.update(|cx| pane.read(cx).origin_labels_for_test(cx));
    let marked: Vec<&str> = labels.iter().map(|(id, _)| id.split(':').next().unwrap_or("")).collect();
    r.d.ok(
        "a wake, a scheduled run and a resume are marked as the app's in the timeline",
        marked == ["wake", "schedule", "limit-resume"] && labels[0].1.contains("Seed counter"),
        format!("{labels:?}"),
    );
    r.d.shot("composer2-origins", r.bounds(pane, cx), cx).await;

    // ---- Enter in a code fence; the send key ----
    fresh(r, pane, cx).await;
    r.d.type_text("```");
    r.d.key(RETURN, "\r", 0);
    r.d.type_text("let x = 1;");
    r.d.key(RETURN, "\r", 0);
    r.d.frames(150, cx).await;
    let text = r.composer_text(pane, cx);
    r.d.ok(
        "Enter inside a code fence starts a new line",
        r.record(pane, cx).is_none_or(|t| t.messages.is_empty()) && text.starts_with("```\nlet x = 1;\n"),
        format!("{text:?}"),
    );
    clear(r);
    save("chatSendShortcut", "mod-enter", cx);
    r.d.type_text("First line");
    r.d.key(RETURN, "\r", 0);
    r.d.type_text("second line");
    r.d.frames(100, cx).await;
    let typed = r.composer_text(pane, cx);
    let unsent = r.record(pane, cx).is_none_or(|t| t.messages.is_empty());
    press(r, RETURN, "\r", CMD, cx).await;
    let sent =
        r.d.until(6000, cx, |cx| {
            r.record(pane, cx).is_some_and(|t| t.messages.iter().any(|m| m.role == Role::User && m.text == "First line\nsecond line"))
        })
        .await
        .is_some();
    r.d.ok(
        "with “⌘↩ always”, Enter is a new line and ⌘↩ sends",
        unsent && typed.contains("First line\nsecond line") && sent,
        format!("{typed:?} {unsent} {sent}"),
    );
    save("chatSendShortcut", "enter", cx);
    r.idle_with(pane, 1, 8000, cx).await;

    // ---- follow-ups: Steer by default, ⌘↩ the other ----
    let started = start_slow(r, pane, cx).await;
    let action = cx.update(|cx| pane.read(cx).busy_send_action(cx));
    r.d.type_text("Into the reply");
    r.d.key(RETURN, "\r", 0);
    let steered =
        r.d.until(6000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.messages.iter().any(|m| m.text == "Steered by “Into the reply”.")))
            .await
            .is_some();
    let steer_mark = r.record(pane, cx).is_some_and(|t| t.messages.iter().any(|m| m.text == "Into the reply" && m.steer == Some(true)));
    r.d.ok(
        "while a reply runs, Enter steers by default (T3's followUpBehavior)",
        started && action == crate::chat::SendAction::Steer && steered && steer_mark,
        format!("{started} {action:?} {steered} {steer_mark}"),
    );
    r.idle_with(pane, 1, 8000, cx).await;
    start_slow(r, pane, cx).await;
    r.d.type_text("Wait for it");
    press(r, RETURN, "\r", CMD, cx).await;
    let waiting = queued(r, pane, cx);
    r.d.ok(
        "⌘↩ while a reply runs does the other: it queues",
        waiting == ["Wait for it"] && r.composer_text(pane, cx).is_empty(),
        format!("{waiting:?}"),
    );
    stop(r, pane, cx).await;
    clear(r);
    save("chatFollowUp", "queue", cx);
    start_slow(r, pane, cx).await;
    let action = cx.update(|cx| pane.read(cx).busy_send_action(cx));
    r.d.type_text("Later please");
    r.d.key(RETURN, "\r", 0);
    r.d.frames(150, cx).await;
    let waiting = queued(r, pane, cx);
    r.d.type_text("Now please");
    press(r, RETURN, "\r", CMD, cx).await;
    let steered =
        r.d.until(6000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.messages.iter().any(|m| m.text == "Steered by “Now please”.")))
            .await
            .is_some();
    r.d.ok(
        "with Queue chosen, Enter queues and ⌘↩ steers",
        action == crate::chat::SendAction::Queue && waiting == ["Later please"] && steered,
        format!("{action:?} {waiting:?} {steered}"),
    );
    r.idle_with(pane, 2, 10000, cx).await;
    r.d.until(8000, cx, |cx| r.record(pane, cx).is_some_and(|t| !t.meta.status.busy() && t.meta.queued.is_empty())).await;

    // ---- a question while you type; queue edits can't take its answer ----
    fresh(r, pane, cx).await;
    r.send(pane, "PAUSE ASK ME", cx).await;
    r.d.until(4000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.meta.status.busy())).await;
    r.d.type_text("Queued behind the question");
    r.d.key(RETURN, "\r", 0);
    r.d.frames(100, cx).await;
    let arrived = |pane: &Entity<ChatPane>, cx: &mut AsyncApp| {
        cx.update(|cx| {
            pane.read(cx)
                .thread_id()
                .and_then(|id| pane.read(cx).hub().read(cx).service.engine().thread(id))
                .is_some_and(|t| !t.approvals.is_empty())
        })
    };
    // Typing, a key every 120 ms, until the question has come and a little after.
    let mut typed = String::new();
    let mut came_while_typing = false;
    let mut held_while_typing = false;
    for n in 0..40 {
        let ch = if n % 2 == 0 { "a" } else { "b" };
        r.d.type_text(ch);
        typed.push_str(ch);
        r.d.frames(120, cx).await;
        if arrived(pane, cx) {
            if !came_while_typing {
                came_while_typing = true;
            }
            held_while_typing |= cx.update(|cx| pane.read(cx).requests_held_for_test());
            if n > 30 || typed.len() > 20 && held_while_typing {
                // A few more keys after it came.
                r.d.type_text("cd");
                typed.push_str("cd");
                r.d.frames(120, cx).await;
                break;
            }
        }
    }
    let text_kept = r.composer_text(pane, cx) == typed;
    let not_answering = cx.update(|cx| pane.read(cx).question_placeholder_for_test(cx)).is_none();
    r.d.ok(
        "a question arriving while you type waits, the composer untouched (T3 99d2651dd)",
        came_while_typing && held_while_typing && text_kept && not_answering,
        format!(
            "came {came_while_typing} held {held_while_typing} text {:?} vs {typed:?} placeholder none {not_answering}",
            r.composer_text(pane, cx)
        ),
    );
    let shows = r.d.until(4000, cx, |cx| cx.update(|cx| pane.read(cx).question_placeholder_for_test(cx)).is_some()).await;
    let waited = shows.map(|d| d.as_millis()).unwrap_or(0);
    r.d.ok(
        "it shows once typing stops for 1.5 s, the draft put aside",
        shows.is_some() && waited >= 1000 && r.composer_text(pane, cx).is_empty(),
        format!("after {waited} ms, composer {:?}", r.composer_text(pane, cx)),
    );
    r.d.shot("composer2-question", r.bounds(pane, cx), cx).await;
    // Edit on the queued message, and ⌥↑, leave the answer alone (T3 fe507c5a1).
    let id = r.record(pane, cx).and_then(|t| t.meta.queued.first().map(|q| q.id.clone())).unwrap_or_default();
    pane.update(cx, |pane, cx| pane.edit_queued(&id, cx));
    r.focus(pane, cx);
    press(r, UP, "\u{F700}", ALT, cx).await;
    let answer = r.composer_text(pane, cx);
    let editing = cx.update(|cx| pane.read(cx).queue_edit_for_test());
    r.d.ok(
        "a queued message can't be edited into a question's answer",
        answer.is_empty() && editing.is_none() && queued(r, pane, cx) == ["Queued behind the question"],
        format!("{answer:?} {editing:?} {:?}", queued(r, pane, cx)),
    );
    pane.update(cx, |pane, cx| pane.dismiss_question(cx));
    let back = r.d.until(4000, cx, |cx| r.composer_text(pane, cx) == typed).await.is_some();
    r.d.ok("dismissing it gives the draft back", back, r.composer_text(pane, cx));
    r.d.until(10000, cx, |cx| r.record(pane, cx).is_some_and(|t| !t.meta.status.busy() && t.meta.queued.is_empty())).await;
    r.focus(pane, cx);
    clear(r);

    // ---- a queued message edited in place ----
    start_slow(r, pane, cx).await;
    r.d.type_text("Edit in place");
    r.d.key(RETURN, "\r", 0);
    r.d.type_text("Second queued");
    r.d.key(RETURN, "\r", 0);
    r.d.type_text("My draft");
    r.d.frames(100, cx).await;
    let id_of = |r: &Run, cx: &mut AsyncApp, text: &str| {
        r.record(pane, cx).and_then(|t| t.meta.queued.iter().find(|q| q.text.starts_with(text)).map(|q| q.id.clone())).unwrap_or_default()
    };
    let first = id_of(r, cx, "Edit in place");
    pane.update(cx, |pane, cx| pane.edit_queued(&first, cx));
    r.d.frames(100, cx).await;
    let holds = r.composer_text(pane, cx) == "Edit in place" && queued(r, pane, cx) == ["Edit in place", "Second queued"];
    r.d.shot("composer2-queue-edit", r.bounds(pane, cx), cx).await;
    r.focus(pane, cx);
    r.d.type_text(" now");
    r.d.key(RETURN, "\r", 0);
    r.d.frames(150, cx).await;
    let saved = queued(r, pane, cx);
    let draft_back = r.composer_text(pane, cx) == "My draft";
    r.d.ok(
        "Edit holds the queued message in place; Enter saves it, keeping its place, and the draft comes back",
        holds && saved == ["Edit in place now", "Second queued"] && draft_back,
        format!("{holds} {saved:?} {:?}", r.composer_text(pane, cx)),
    );
    pane.update(cx, |pane, cx| pane.edit_queued(&first, cx));
    r.focus(pane, cx);
    r.d.type_text(" changed");
    press(r, ESCAPE, "\u{1b}", 0, cx).await;
    let kept = queued(r, pane, cx);
    r.d.ok(
        "Escape leaves the edit, the message as it was",
        kept == ["Edit in place now", "Second queued"]
            && r.composer_text(pane, cx) == "My draft"
            && cx.update(|cx| pane.read(cx).queue_edit_for_test()).is_none(),
        format!("{kept:?} {:?}", r.composer_text(pane, cx)),
    );
    pane.update(cx, |pane, cx| pane.edit_queued(&first, cx));
    r.focus(pane, cx);
    r.d.type_text(" too");
    r.d.frames(100, cx).await;
    pane.update(cx, |pane, cx| pane.steer_queued(&first, cx));
    let ended = r.d.until(6000, cx, |cx| cx.update(|cx| pane.read(cx).queue_edit_for_test()).is_none()).await.is_some();
    let after = r.composer_text(pane, cx);
    r.d.ok(
        "sent while being edited, the edit ends and what you typed stays after the draft",
        ended && after == "My draft\n\nEdit in place now too",
        format!("{ended} {after:?}"),
    );
    stop(r, pane, cx).await;
    // Stop hands the rest of the queue back to the composer.
    r.d.until(3000, cx, |cx| r.composer_text(pane, cx).contains("Second queued")).await;
    pane.update(cx, |pane, cx| pane.set_composer_text_for_test(String::new(), cx));
    save("chatFollowUp", "steer", cx);

    // ---- long pastes and the length limit ----
    let long: String = "The garden log line. ".repeat(2000);
    let _ = cx.update(|cx| crate::app_clipboard::write_text(long.clone(), cx));
    r.focus(pane, cx);
    press(r, V, "v", CMD, cx).await;
    let files = cx.update(|cx| pane.read(cx).attached_files_for_test());
    let inline = r.composer_text(pane, cx);
    r.d.ok(
        "a paste of 32 KiB or more attaches as pasted-text.txt (T3 textPaste.ts)",
        inline.is_empty() && files.iter().any(|(name, size)| name == "pasted-text.txt" && *size as usize == long.len()),
        format!("{files:?} {}", inline.len()),
    );
    press(r, V, "v", CMD | SHIFT, cx).await;
    let pasted = r.composer_text(pane, cx);
    r.d.ok("⇧⌘V pastes it inline instead", pasted.trim() == long.trim(), format!("{} chars", pasted.len()));
    pane.update(cx, |pane, cx| {
        pane.clear_attachments_for_test(cx);
        pane.set_composer_text_for_test("x".repeat(120_001), cx);
    });
    let sent_before = r.record(pane, cx).map(|t| t.messages.len()).unwrap_or(0);
    r.focus(pane, cx);
    press(r, RETURN, "\r", 0, cx).await;
    let error = cx.update(|cx| pane.read(cx).error_for_test());
    let kept = r.composer_text(pane, cx).len();
    r.d.ok(
        "a message over 120,000 characters isn't sent and stays",
        error.as_deref().is_some_and(|e| e.contains("120,000"))
            && kept == 120_001
            && r.record(pane, cx).map(|t| t.messages.len()).unwrap_or(0) == sent_before,
        format!("{error:?} {kept}"),
    );
    pane.update(cx, |pane, cx| pane.set_composer_text_for_test(String::new(), cx));

    // ---- a model change leaves a divider ----
    let id = shown(pane, cx).unwrap_or_default();
    pane.update(cx, |pane, cx| pane.configure_for_test(SettingsPatch { model: Some(Some("fake-large".into())), ..Default::default() }, cx));
    r.d.frames(150, cx).await;
    let dividers = cx.update(|cx| pane.read(cx).divider_labels_for_test(cx));
    r.d.ok(
        "a model change in a chat with messages leaves a divider (T3 c65f8d552)",
        dividers.len() == 1 && dividers[0].contains(" → ") && !id.is_empty(),
        format!("{dividers:?}"),
    );
    r.d.shot("composer2-divider", r.bounds(pane, cx), cx).await;
    pane.update(cx, |pane, cx| pane.configure_for_test(SettingsPatch { model: Some(Some("fake-model".into())), ..Default::default() }, cx));
    r.d.frames(150, cx).await;
    let dividers = cx.update(|cx| pane.read(cx).divider_labels_for_test(cx));
    r.d.ok("changed back before anything else, it leaves none", dividers.is_empty(), format!("{dividers:?}"));

    // ---- Check again ----
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    cx.update(|cx| hub.update(cx, |hub, _| hub.service.codex = ProviderStatus::failed(ProviderState::Missing, Some("Not found".into()))));
    cx.update(|cx| crate::chat::model_picker::check_again(&hub, ProviderId::Codex, cx));
    let checking = cx.update(|cx| hub.read(cx).service.codex.state == ProviderState::Checking);
    let ready = r.d.until(8000, cx, |cx| cx.update(|cx| hub.read(cx).service.codex.state == ProviderState::Ready)).await.is_some();
    r.d.ok("Check again checks the provider at once (T3 e27e12d9b)", checking && ready, format!("{checking} {ready}"));

    // ---- / menus ----
    r.focus(pane, cx);
    clear(r);
    r.d.type_text("/tmp/x");
    r.d.frames(150, cx).await;
    let path_rows = cx.update(|cx| pane.read(cx).menu_rows());
    clear(r);
    r.d.type_text("It costs $5");
    r.d.frames(150, cx).await;
    let price_rows = cx.update(|cx| pane.read(cx).menu_rows());
    clear(r);
    r.d.ok(
        "a path opens no / menu and a price no $ menu (T3 deb5b3941, 1ee024173)",
        path_rows.is_none() && price_rows.is_none(),
        format!("{path_rows:?} {price_rows:?}"),
    );
    let _ = cx.update(|cx| crate::appearance::save("chatShowSkillsInSlashMenu", note_model::settings::SettingValue::Bool(false), cx));
    r.d.until(5000, cx, |cx| cx.update(|cx| !pane.read(cx).hub().read(cx).service.codex.skills.is_empty())).await;
    r.d.type_text("/");
    r.d.frames(150, cx).await;
    let without = cx.update(|cx| pane.read(cx).menu_rows()).unwrap_or_default();
    clear(r);
    r.d.type_text("$");
    r.d.frames(150, cx).await;
    let dollar = cx.update(|cx| pane.read(cx).menu_rows()).unwrap_or_default();
    clear(r);
    let _ = cx.update(|cx| crate::appearance::save("chatShowSkillsInSlashMenu", note_model::settings::SettingValue::Bool(true), cx));
    r.d.ok(
        "with skills off in /, it lists commands only; $ still lists skills",
        without == ["/model", "/new", "/compact", "/usage", "/side", "/btw", "/goal"] && dollar.contains(&"$brain".to_owned()),
        format!("{without:?} {dollar:?}"),
    );
    pane.update(cx, |pane, cx| {
        pane.open_thread(None, cx);
        pane.configure_for_test(SettingsPatch { provider: Some(ProviderId::Claude), model: None, ..Default::default() }, cx);
    });
    let commands =
        r.d.until(8000, cx, |cx| cx.update(|cx| pane.read(cx).hub().read(cx).service.claude.commands.iter().any(|c| c.name == "brain")))
            .await
            .is_some();
    r.focus(pane, cx);
    r.d.type_text("/");
    r.d.frames(200, cx).await;
    let claude_rows = cx.update(|cx| pane.read(cx).menu_rows()).unwrap_or_default();
    clear(r);
    r.d.ok(
        "/ lists Claude Code's own commands after the built-in ones, /compact once",
        commands
            && claude_rows.first().map(String::as_str) == Some("/model")
            && claude_rows.contains(&"$brain".to_owned())
            && claude_rows.iter().filter(|r| r.contains("compact")).count() == 1,
        format!("{commands} {claude_rows:?}"),
    );

    // ---- the list by keyboard, the title menu and the thread keys ----
    pane.update(cx, |pane, cx| pane.open_thread(Some(RECALL.into()), cx));
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some()).await;
    r.focus(pane, cx);
    press(r, B, "b", CMD | ALT, cx).await;
    let shown_list = cx.update(|cx| pane.read(cx).chat_list_shown());
    let pane_for_focus = pane.clone();
    r.d.with_window(cx, |window, cx| pane_for_focus.update(cx, |pane, cx| pane.focus_chat_list(window, cx)));
    r.d.frames(100, cx).await;
    press(r, DOWN, "\u{F701}", 0, cx).await;
    let first = cx.update(|cx| pane.read(cx).list_cursor_for_test());
    let ids = cx.update(|cx| pane.read(cx).listed_ids_for_test(cx));
    press(r, DOWN, "\u{F701}", 0, cx).await;
    let second = cx.update(|cx| pane.read(cx).list_cursor_for_test());
    r.d.ok(
        "⌥⌘B shows the list; ↓ from its search goes to the rows, ↓ moves",
        shown_list && first.is_some() && second.is_some() && first != second,
        format!("{shown_list} {first:?} {second:?} of {}", ids.len()),
    );
    press(r, F2, "\u{F705}", 0, cx).await;
    let renaming = cx.update(|cx| pane.read(cx).renaming_for_test());
    press(r, ESCAPE, "\u{1b}", 0, cx).await;
    r.d.ok(
        "F2 renames the row in place",
        renaming.as_ref().is_some_and(|(id, header)| Some(id) == second.as_ref() && !header),
        format!("{renaming:?}"),
    );
    let pane_for_focus = pane.clone();
    r.d.with_window(cx, |window, cx| pane_for_focus.update(cx, |pane, cx| pane.focus_chat_list(window, cx)));
    press(r, DOWN, "\u{F701}", 0, cx).await;
    press(r, F10, "\u{F70D}", SHIFT, cx).await;
    let menu = cx.update(|cx| pane.read(cx).chat_actions_for_test(cx));
    press(r, DOWN, "\u{F701}", 0, cx).await;
    let moved = cx.update(|cx| pane.read(cx).chat_actions_for_test(cx)).map(|m| m.1);
    press(r, ESCAPE, "\u{1b}", 0, cx).await;
    let closed = cx.update(|cx| pane.read(cx).chat_actions_for_test(cx)).is_none();
    r.d.ok(
        "⇧F10 opens the row's menu (Rename … Delete), ↓ moves in it, Escape closes",
        menu.as_ref().is_some_and(|(_, at, rows)| {
            *at == 0 && rows.first().map(String::as_str) == Some("Rename…") && rows.last().map(String::as_str) == Some("Delete chat")
        }) && moved == Some(1)
            && closed,
        format!("{menu:?} {moved:?} {closed}"),
    );
    r.d.shot("composer2-list-keys", r.bounds(pane, cx), cx).await;
    let pane_for_focus = pane.clone();
    r.d.with_window(cx, |window, cx| pane_for_focus.update(cx, |pane, cx| pane.focus_chat_list(window, cx)));
    press(r, DOWN, "\u{F701}", 0, cx).await;
    let target = cx.update(|cx| pane.read(cx).list_cursor_for_test());
    press(r, RETURN, "\r", 0, cx).await;
    r.d.ok("Enter on a row opens that chat", target.is_some() && shown(pane, cx) == target, format!("{target:?} {:?}", shown(pane, cx)));
    // The header's title opens the same menu.
    pane.update(cx, |pane, cx| pane.open_thread(Some(RECALL.into()), cx));
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some()).await;
    r.d.frames(150, cx).await;
    pane.update(cx, |pane, cx| pane.open_title_menu_for_test(cx));
    r.d.frames(100, cx).await;
    let title_menu = cx.update(|cx| pane.read(cx).chat_actions_for_test(cx));
    r.d.shot("composer2-title-menu", r.bounds(pane, cx), cx).await;
    press(r, ESCAPE, "\u{1b}", 0, cx).await;
    r.d.ok(
        "the header's title opens the chat's menu, with Find for the chat shown",
        title_menu.as_ref().is_some_and(|(id, _, rows)| {
            id == RECALL && rows.contains(&"Find in chat".to_owned()) && rows.contains(&"Regenerate title".to_owned())
        }),
        format!("{title_menu:?}"),
    );
    // ⇧⌘C, ⌥⌘P, ⇧⌘S.
    r.focus(pane, cx);
    press(r, C, "c", CMD | SHIFT, cx).await;
    let copied = cx.update(|cx| crate::app_clipboard::read(cx).map(|item| crate::app_clipboard::pasted(&item).text)).unwrap_or_default();
    press(r, P, "p", CMD | ALT, cx).await;
    let pinned = r.record(pane, cx).is_some_and(|t| t.meta.lifecycle.pinned_at.is_some());
    press(r, P, "p", CMD | ALT, cx).await;
    let unpinned = r.record(pane, cx).is_some_and(|t| t.meta.lifecycle.pinned_at.is_none());
    press(r, S, "s", CMD | SHIFT, cx).await;
    let settled = r.record(pane, cx).is_some_and(|t| t.meta.lifecycle.settled == Some(Settled::Settled));
    press(r, S, "s", CMD | SHIFT, cx).await;
    let unsettled = r.record(pane, cx).is_some_and(|t| t.meta.lifecycle.settled == Some(Settled::Active));
    r.d.ok(
        "⇧⌘C copies the chat's link, ⌥⌘P pins and unpins, ⇧⌘S settles and un-settles",
        copied.contains("Typed and sent for me") && pinned && unpinned && settled && unsettled,
        format!("{copied:?} {pinned} {unpinned} {settled} {unsettled}"),
    );
    // Never settling by itself; Settings → Chat's days. The two quiet chats
    // are a year old: after 3 days they settle, unless one is kept, and with
    // Never neither does.
    let (_, _, settled_before, _) = cx.update(|cx| pane.read(cx).chat_list_for_test(cx));
    pane.update(cx, |pane, cx| pane.organize_chat(QUIET, chat_model::lifecycle::OrganizeAction::AutoSettleOff, cx));
    let off =
        r.d.until(8000, cx, |cx| {
            cx.update(|cx| {
                pane.read(cx).hub().read(cx).service.summaries().iter().any(|s| s.id == QUIET && s.lifecycle.auto_settle == Some(false))
            })
        })
        .await
        .is_some();
    r.d.frames(100, cx).await;
    let (_, active_3, settled_3, _) = cx.update(|cx| pane.read(cx).chat_list_for_test(cx));
    save("chatSettleAfterDays", "0", cx);
    r.d.frames(100, cx).await;
    let (_, active_never, settled_never, _) = cx.update(|cx| pane.read(cx).chat_list_for_test(cx));
    save("chatSettleAfterDays", "3", cx);
    let has = |list: &[String], title: &str| list.iter().any(|t| t == title);
    r.d.ok(
        "a chat kept from settling stays out of Settled; with Never, no quiet chat settles",
        off && has(&settled_before, "Quiet one")
            && has(&active_3, "Quiet one")
            && has(&settled_3, "Quiet two")
            && has(&active_never, "Quiet two")
            && !has(&settled_never, "Quiet two"),
        format!("{off} before {settled_before:?}; 3 days: {active_3:?} / {settled_3:?}; never: {active_never:?} / {settled_never:?}"),
    );
    // Mark unread.
    pane.update(cx, |pane, cx| pane.open_thread(Some(LOADING.into()), cx));
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some()).await;
    pane.update(cx, |pane, cx| pane.open_thread(Some(RECALL.into()), cx));
    r.d.frames(100, cx).await;
    pane.update(cx, |pane, cx| pane.mark_unread(LOADING, cx));
    r.d.frames(100, cx).await;
    let (_, _, _, statuses) = cx.update(|cx| pane.read(cx).chat_list_for_test(cx));
    r.d.ok(
        "Mark unread brings back Done until the chat is opened",
        statuses.iter().any(|s| s == "Loads slowly: Done"),
        format!("{statuses:?}"),
    );

    // ---- a deleted chat leaves nothing behind ----
    fresh(r, pane, cx).await;
    r.send(pane, "Soon gone", cx).await;
    r.idle_with(pane, 1, 8000, cx).await;
    let gone = shown(pane, cx).unwrap_or_default();
    r.d.type_text("half a thought");
    r.d.frames(600, cx).await;
    pane.update(cx, |pane, cx| {
        let id = gone.clone();
        pane.drop_chat(&id, chat_model::lifecycle::Section::Active, 0, cx);
    });
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    cx.update(|cx| hub.update(cx, |hub, cx| hub.command(Command::Delete { thread: gone.clone() }, cx)));
    r.d.frames(800, cx).await;
    pane.update(cx, |pane, _| pane.write_drafts());
    let drafts: serde_json::Value = std::fs::read(crate::chat::store_root().join("chat-drafts.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(serde_json::Value::Null);
    let (pinned_order, active_order) = cx.update(|cx| pane.read(cx).chat_order_for_test());
    let visited = cx.update(|cx| pane.read(cx).visited_for_test(&gone));
    let place = crate::chat::pane_position_kept_for_test(&gone);
    r.d.ok(
        "a deleted chat leaves no draft, place, order or visit (T3 1c0cc439f)",
        !gone.is_empty()
            && drafts.get(&gone).is_none()
            && !pinned_order.contains(&gone)
            && !active_order.contains(&gone)
            && visited.is_none()
            && !place
            && shown(pane, cx).is_none(),
        format!("draft {:?} order {active_order:?} visited {visited:?} place {place} shown {:?}", drafts.get(&gone), shown(pane, cx)),
    );
    let _ = Settled::Active;
}
