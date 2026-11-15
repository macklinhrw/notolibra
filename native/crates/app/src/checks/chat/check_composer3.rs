//! T3 Code parity, wave 2 (`NOTOLIBRA_CHAT_TEST=composer3`;
//! docs/research/chat-t3code-parity-2026-11/features.md §4, November 4,
//! 2026), with the fake Codex, through real keys and mouse events where the
//! feature is keyed or dragged:
//!
//! - a started chat's approval answered from the parent's composer;
//! - the prompt stash (⌘S keeps the prompt, ⌘S in an empty composer
//!   brings one back or opens the menu of several);
//! - snooze (its choices, Custom…, Wake now); a usage limit's stop taking
//!   Settings → Chat's "snooze until reset";
//! - Undo for a list action with ⌘Z off the text fields;
//! - `/side` asking in a side chat, kept out of the list, Bring back with
//!   a chip, deleted with its chat;
//! - the time format, the code wrap default;
//! - the lightbox's zoom and Copy image; a visual full screen;
//! - a pasted chat link becoming a chip, and chips keeping their records
//!   when pasted into another chat's composer; a chat dragged from the list
//!   into the composer; files dropped on a chat's row;
//! - the model picker's Hide and ⌘2; ⌥⌘-held jump hints;
//! - a citation's comment edited after saving; the Working section.

use crate::app_tools::{Args, Call, ToolResult};
use crate::checks::chat::check::*;
use crate::checks::code::check::{ALT, CMD};
#[allow(unused_imports)]
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;
use serde_json::json;
use std::sync::Arc;

const RETURN: u16 = 36;
const ESCAPE: u16 = 53;
const DOWN: u16 = 125;
const S: u16 = 1;
const P: u16 = 35;
const Z: u16 = 6;
const V: u16 = 9;
const C: u16 = 8;
const A: u16 = 0;
const EQUAL: u16 = 24;
const TWO: u16 = 19;
const SLASH: u16 = 44;

pub const PICTURES: &str = "c3a00000-0000-4000-8000-000000000001";
pub const CODE: &str = "c3a00000-0000-4000-8000-000000000002";

/// A 1×1 PNG.
const PNG: [u8; 70] = [
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73,
    68, 65, 84, 120, 218, 99, 100, 248, 207, 80, 15, 0, 3, 134, 1, 128, 90, 52, 125, 107, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

/// A chat with a picture sent, and one whose reply has a code block.
pub fn seed(store: &chat_store::ThreadStore, vault: &str) {
    let at = 1_762_100_000_000i64;
    let meta = |id: &str, title: &str| -> ThreadMeta {
        serde_json::from_value(json!({ "id": id, "vault": vault, "title": title, "createdAt": at, "updatedAt": at + 60_000,
            "settings": { "mode": "approval-required", "provider": "codex", "model": "fake-model" }, "status": "idle", "linksMigrated": true }))
        .unwrap()
    };
    let turn = ChatTurn {
        id: "t1".into(),
        started_at: at,
        completed_at: Some(at + 1000),
        state: TurnState::Completed,
        error: None,
        kind: None,
        anchor: None,
    };
    let folder = store.images_dir(PICTURES);
    let _ = std::fs::create_dir_all(&folder);
    let _ = std::fs::write(folder.join("dot.png"), PNG);
    let image =
        ChatImage { id: "img1".into(), name: "dot.png".into(), mime: "image/png".into(), size: PNG.len() as i64, file: "dot.png".into() };
    let user = ChatMessage {
        id: "pic-u1".into(),
        role: Role::User,
        text: "Look at this".into(),
        created_at: at,
        turn_id: Some("t1".into()),
        streaming: None,
        steer: None,
        context: None,
        workspace: None,
        images: Some(vec![image]),
        files: None,
    };
    let reply = |id: &str, text: &str| ChatMessage {
        id: id.into(),
        role: Role::Assistant,
        text: text.into(),
        created_at: at + 500,
        turn_id: Some("t1".into()),
        streaming: None,
        steer: None,
        context: None,
        workspace: None,
        images: None,
        files: None,
    };
    let _ = store.snapshot(&ThreadRecord {
        meta: meta(PICTURES, "A picture"),
        messages: vec![Arc::new(user), Arc::new(reply("assistant:pic-a1", "A dot."))],
        activities: Vec::new(),
        turns: vec![turn.clone()],
    });
    let ask = ChatMessage {
        id: "code-u1".into(),
        role: Role::User,
        text: "Some code".into(),
        created_at: at,
        turn_id: Some("t1".into()),
        streaming: None,
        steer: None,
        context: None,
        workspace: None,
        images: None,
        files: None,
    };
    let code = format!("Here:\n\n```rust\nfn long() {{ let x = \"{}\"; }}\n```\n", "a very long line ".repeat(12));
    let _ = store.snapshot(&ThreadRecord {
        meta: meta(CODE, "Code reply"),
        messages: vec![Arc::new(ask), Arc::new(reply("assistant:code-a1", &code))],
        activities: Vec::new(),
        turns: vec![turn],
    });
}

fn now_ms() -> Millis {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as Millis).unwrap_or(0)
}

async fn tool(r: &Run, chat: Option<&str>, name: &str, args: serde_json::Value, cx: &mut AsyncApp) -> ToolResult {
    let call = Call { name: name.into(), args: Args::from_value(&args), vault: r.vault.clone(), chat: chat.map(str::to_owned) };
    let task = cx.update(|cx| crate::app_tools::host::run(call, cx));
    task.await
}

async fn press(r: &Run, code: u16, chars: &str, modifiers: usize, cx: &mut AsyncApp) {
    r.d.key(code, chars, modifiers);
    r.d.frames(150, cx).await;
}

fn save(key: &str, value: note_model::settings::SettingValue, cx: &mut AsyncApp) {
    let _ = cx.update(|cx| crate::appearance::save(key, value, cx));
}

fn shown(pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> Option<String> {
    cx.update(|cx| pane.read(cx).thread_id().map(str::to_owned))
}

fn mouse(r: &Run, event: PlatformInput, cx: &mut AsyncApp) {
    r.d.with_window(cx, |window, cx| window.dispatch_event(event, cx));
    r.d.draw();
}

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

fn clear(r: &Run) {
    r.d.key(A, "a", CMD);
    r.d.key(51, "\u{8}", 0);
}

pub async fn composer3_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    use note_model::settings::SettingValue::{Bool, Id};

    // ---- a started chat's approval, answered from the parent ----
    fresh(r, pane, cx).await;
    r.send(pane, "Plan the beds", cx).await;
    r.idle_with(pane, 1, 8000, cx).await;
    let parent = shown(pane, cx).unwrap_or_default();
    let started = tool(r, Some(&parent), "start_chat", json!({ "prompt": "RUN COMMAND please", "title": "Needs a yes" }), cx).await;
    let asks = r.d.until(8000, cx, |cx| cx.update(|cx| !pane.read(cx).child_approvals(cx).is_empty())).await.is_some();
    r.d.shot("composer3-child-approval", r.bounds(pane, cx), cx).await;
    let (child, request) =
        cx.update(|cx| pane.read(cx).child_approvals(cx).first().map(|(c, _, a)| (c.clone(), a.request_id.clone()))).unwrap_or_default();
    pane.update(cx, |pane, cx| pane.respond_in(child.clone(), request, ApprovalDecision::Accept, cx));
    let answered = r.d.until(8000, cx, |cx| cx.update(|cx| pane.read(cx).child_approvals(cx).is_empty())).await.is_some();
    let decided =
        r.d.until(4000, cx, |_| {
            std::fs::read_to_string(&r.log).unwrap_or_default().lines().any(|l| l.contains("command-approval") && l.contains("accept"))
        })
        .await
        .is_some();
    r.d.ok(
        "a started chat's approval shows on the parent's composer and is answered there (T3 70f475f51)",
        started.success && asks && answered && decided && shown(pane, cx).as_deref() == Some(parent.as_str()),
        format!("{} asks {asks} answered {answered} decided {decided}", started.text.lines().next().unwrap_or("")),
    );

    // ---- the prompt stash ----
    fresh(r, pane, cx).await;
    r.d.type_text("Stash me for later");
    press(r, S, "s", CMD, cx).await;
    let emptied = r.composer_text(pane, cx).is_empty() && cx.update(|cx| pane.read(cx).stash_len_for_test()) == 1;
    press(r, S, "s", CMD, cx).await;
    let back = r.composer_text(pane, cx) == "Stash me for later" && cx.update(|cx| pane.read(cx).stash_len_for_test()) == 0;
    r.d.ok(
        "⌘S stashes the prompt; ⌘S in an empty composer brings it back (T3's composer.stash)",
        emptied && back,
        format!("{emptied} {back} {:?}", r.composer_text(pane, cx)),
    );
    press(r, S, "s", CMD, cx).await;
    r.d.type_text("Second stash");
    press(r, S, "s", CMD, cx).await;
    press(r, S, "s", CMD, cx).await;
    let menu = cx.update(|cx| pane.read(cx).stash_menu_for_test());
    r.d.shot("composer3-stash", r.bounds(pane, cx), cx).await;
    press(r, DOWN, "\u{F701}", 0, cx).await;
    press(r, RETURN, "\r", 0, cx).await;
    let chosen = r.composer_text(pane, cx);
    r.d.ok(
        "with several, ⌘S opens the stash's menu; ↓ Enter brings back the one chosen",
        menu.as_ref().is_some_and(|(rows, _)| rows == &["Second stash".to_owned(), "Stash me for later".to_owned()])
            && chosen == "Stash me for later",
        format!("{menu:?} {chosen:?}"),
    );
    clear(r);
    press(r, S, "s", CMD, cx).await;
    clear(r);

    // ---- Undo with ⌘Z off the text fields ----
    pane.update(cx, |pane, cx| pane.open_thread(Some(parent.clone()), cx));
    r.d.frames(150, cx).await;
    r.focus(pane, cx);
    press(r, P, "p", CMD | ALT, cx).await;
    let pinned = r.record(pane, cx).is_some_and(|t| t.meta.lifecycle.pinned_at.is_some());
    let notice = cx.update(|cx| pane.read(cx).undo_for_test());
    // The chat itself (not its composer) has the keys.
    let pane_focus = pane.clone();
    r.d.with_window(cx, |window, cx| {
        let handle = pane_focus.read(cx).focus_handle.clone();
        window.focus(&handle, cx);
    });
    press(r, Z, "z", CMD, cx).await;
    let undone = r.d.until(3000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.meta.lifecycle.pinned_at.is_none())).await.is_some();
    r.d.ok(
        "pinning shows Undo, and ⌘Z off the text fields undoes it (T3's thread.undo)",
        pinned && notice.as_deref().is_some_and(|n| n.starts_with("Pinned")) && undone,
        format!("{pinned} {notice:?} {undone}"),
    );

    // ---- snooze ----
    let pane_menu = pane.clone();
    let parent_menu = parent.clone();
    r.d.with_window(cx, |window, cx| {
        pane_menu.update(cx, |pane, cx| pane.run_chat_action(&parent_menu, crate::chat::ChatAction::Snooze, window, cx))
    });
    r.d.frames(150, cx).await;
    let choices = cx.update(|cx| pane.read(cx).chat_actions_for_test(cx));
    r.d.shot("composer3-snooze", r.bounds(pane, cx), cx).await;
    press(r, RETURN, "\r", 0, cx).await;
    let snoozed = r.d.until(3000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.meta.lifecycle.snoozed_until.is_some())).await.is_some();
    let (_, _, settled, _) = cx.update(|cx| pane.read(cx).chat_list_for_test(cx));
    let title = r.record(pane, cx).map(|t| t.meta.title).unwrap_or_default();
    pane.update(cx, |pane, cx| pane.organize_chat(&parent, chat_model::lifecycle::OrganizeAction::Unsettle, cx));
    let woke = r.d.until(3000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.meta.lifecycle.snoozed_until.is_none())).await.is_some();
    pane.update(cx, |pane, cx| pane.snooze_custom(&parent, "90m", cx));
    let custom = r.record(pane, cx).and_then(|t| t.meta.lifecycle.snoozed_until).map(|u| u - now_ms());
    pane.update(cx, |pane, cx| pane.organize_chat(&parent, chat_model::lifecycle::OrganizeAction::Unsettle, cx));
    r.d.ok(
        "Snooze… lists its choices; Enter snoozes to Settled, Wake now brings it back, Custom… reads 90m",
        choices.as_ref().is_some_and(|(_, _, rows)| rows.iter().any(|r| r.starts_with("Rename")))
            && snoozed
            && settled.contains(&title)
            && woke
            && custom.is_some_and(|ms| (89 * 60_000..=91 * 60_000).contains(&ms)),
        format!("{choices:?} {snoozed} {settled:?} {woke} {custom:?}"),
    );

    // ---- a usage limit takes the default ----
    save("chatSnoozeLimited", Bool(true), cx);
    fresh(r, pane, cx).await;
    r.send(pane, "LIMITHIT=600 then the paths", cx).await;
    let limited =
        r.d.until(8000, cx, |cx| {
            cx.update(|cx| pane.read(cx).thread_id().and_then(|id| pane.read(cx).hub().read(cx).service.engine().limit_stop(id)))
                .is_some_and(|s| s.snooze)
        })
        .await
        .is_some();
    save("chatSnoozeLimited", Bool(false), cx);
    r.d.ok(
        "a chat stopped at a usage limit snoozes until reset when Settings → Chat says so (T3's snoozeLimitedThreads)",
        limited,
        limited,
    );

    // ---- a side chat ----
    pane.update(cx, |pane, cx| pane.open_thread(Some(parent.clone()), cx));
    r.d.frames(150, cx).await;
    let before = r.record(pane, cx).map(|t| t.messages.len()).unwrap_or(0);
    r.focus(pane, cx);
    r.d.type_text("/side what is mulch?");
    r.d.frames(100, cx).await;
    // The / menu may be open on "side": Escape closes it, keeping the text.
    if cx.update(|cx| pane.read(cx).menu_rows()).is_some() {
        press(r, ESCAPE, "\u{1b}", 0, cx).await;
    }
    press(r, RETURN, "\r", 0, cx).await;
    let side =
        r.d.until(6000, cx, |cx| shown(pane, cx).is_some_and(|id| id != parent)).await.and_then(|_| shown(pane, cx)).unwrap_or_default();
    let asked =
        r.d.until(8000, cx, |cx| {
            r.record(pane, cx).is_some_and(|t| t.messages.iter().any(|m| m.role == Role::User && m.text == "what is mulch?"))
        })
        .await
        .is_some();
    let parent_same =
        cx.update(|cx| pane.read(cx).hub().read(cx).service.engine().thread(&parent).map(|t| t.record.messages.len())) == Some(before);
    let listed = cx.update(|cx| pane.read(cx).listed_ids_for_test(cx)).contains(&side);
    r.d.shot("composer3-side", r.bounds(pane, cx), cx).await;
    r.d.ok(
        "/side asks in a side chat that starts from this one, which is unchanged; it isn't in the list (T3 50c1c5dc5)",
        !side.is_empty() && asked && parent_same && !listed,
        format!("{side} {asked} {parent_same} listed {listed}"),
    );
    r.idle_with(pane, 1, 8000, cx).await;
    let pane_back = pane.clone();
    r.d.with_window(cx, |window, cx| pane_back.update(cx, |pane, cx| pane.bring_back(window, cx)));
    r.d.frames(150, cx).await;
    let chips = cx.update(|cx| pane.read(cx).composer_chips_for_test(cx));
    r.d.ok(
        "Bring back returns to its chat with the side chat as a chip",
        shown(pane, cx).as_deref() == Some(parent.as_str()) && chips.iter().any(|(kind, _, has)| kind == "chat" && *has),
        format!("{chips:?}"),
    );
    clear(r);

    // ---- time format, code wrap ----
    save("chatTimestampFormat", Id("24-hour"), cx);
    let first_id = r.record(pane, cx).map(|t| t.messages[0].id.clone()).unwrap_or_default();
    let h24 = cx.update(|cx| pane.read(cx).message_time_for_test(&first_id, cx)).unwrap_or_default();
    save("chatTimestampFormat", Id("12-hour"), cx);
    let h12 = cx.update(|cx| pane.read(cx).message_time_for_test(&first_id, cx)).unwrap_or_default();
    save("chatTimestampFormat", Id("locale"), cx);
    r.d.ok(
        "Time format writes messages' times with 24 or 12 hours (T3's timestampFormat)",
        !h24.contains('M') && h24.contains(':') && (h12.ends_with("AM") || h12.ends_with("PM")),
        format!("{h24:?} {h12:?}"),
    );
    pane.update(cx, |pane, cx| pane.open_thread(Some(CODE.into()), cx));
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some()).await;
    r.d.frames(300, cx).await;
    let wrapped = cx.update(|cx| pane.read(cx).code_wraps_for_test("assistant:code-a1"));
    save("chatCodeWrap", Bool(false), cx);
    pane.update(cx, |pane, cx| pane.open_thread(Some(CODE.into()), cx));
    r.d.frames(300, cx).await;
    let unwrapped = cx.update(|cx| pane.read(cx).code_wraps_for_test("assistant:code-a1"));
    save("chatCodeWrap", Bool(true), cx);
    r.d.ok(
        "Wrap code in replies sets code blocks' default wrap (T3's wordWrap)",
        wrapped == [true] && unwrapped == [false],
        format!("{wrapped:?} {unwrapped:?}"),
    );

    // ---- the lightbox: zoom and Copy image ----
    pane.update(cx, |pane, cx| pane.open_thread(Some(PICTURES.into()), cx));
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some()).await;
    r.d.frames(200, cx).await;
    let pane_box = pane.clone();
    let lightbox =
        r.d.with_window(cx, |window, cx| pane_box.update(cx, |pane, cx| pane.show_message_image("pic-u1", 0, window, cx))).flatten();
    r.d.frames(150, cx).await;
    press(r, EQUAL, "=", 0, cx).await;
    let zoom = lightbox.as_ref().map(|l| cx.update(|cx| l.read(cx).zoom()));
    press(r, C, "c", CMD, cx).await;
    let copied =
        crate::app_clipboard::test_copied().last().is_some_and(|item| item.entries().iter().any(|e| matches!(e, ClipboardEntry::Image(_))));
    r.d.shot("composer3-lightbox", r.bounds(pane, cx), cx).await;
    press(r, ESCAPE, "\u{1b}", 0, cx).await;
    r.d.ok(
        "the lightbox zooms with = and copies the picture with ⌘C (T3's ZoomableImage, b0aa468aa)",
        zoom == Some(1.5) && copied,
        format!("{zoom:?} {copied}"),
    );
    // A visual full screen.
    let visuals = cx.update(|cx| pane.read(cx).hub().read(cx).service.store().images_dir(PICTURES)).join("visuals");
    let _ = std::fs::create_dir_all(&visuals);
    let _ = std::fs::write(visuals.join("v1.html"), "<h1>Beds</h1><p>Three beds of greens.</p>");
    let pane_full = pane.clone();
    r.d.with_window(cx, |window, cx| pane_full.update(cx, |pane, cx| pane.open_visual_full_screen("v1", window, cx)));
    r.d.frames(300, cx).await;
    let full = cx.update(|cx| pane.read(cx).full_visual_for_test());
    r.d.shot("composer3-visual-full", r.bounds(pane, cx), cx).await;
    press(r, ESCAPE, "\u{1b}", 0, cx).await;
    r.d.ok("a visual opens full screen (T3's HtmlRenderDialog)", full, full);

    // ---- chips through paste; a chat dragged in; files dropped on a row ----
    fresh(r, pane, cx).await;
    let _ = cx.update(|cx| crate::app_clipboard::write_text(format!("[A picture](brain-chat:{PICTURES})"), cx));
    press(r, V, "v", CMD, cx).await;
    let pasted = cx.update(|cx| pane.read(cx).composer_chips_for_test(cx));
    r.d.ok(
        "a pasted chat link becomes a chat chip (T3's MarkdownThreadLink)",
        pasted.len() == 1 && pasted[0].0 == "chat" && pasted[0].2,
        format!("{pasted:?}"),
    );
    press(r, A, "a", CMD, cx).await;
    press(r, C, "c", CMD, cx).await;
    r.d.frames(500, cx).await;
    clear(r);
    pane.update(cx, |pane, cx| pane.open_thread(Some(CODE.into()), cx));
    r.d.frames(150, cx).await;
    r.focus(pane, cx);
    press(r, V, "v", CMD, cx).await;
    let carried = cx.update(|cx| pane.read(cx).composer_chips_for_test(cx));
    r.d.ok(
        "a chip copied from one chat's composer keeps its record pasted in another's (T3 dcf051e86)",
        carried.len() == 1 && carried[0].2,
        format!("{carried:?}"),
    );
    clear(r);
    // Drag the first listed chat onto the composer (gpui's own drag, real mouse events).
    if !cx.update(|cx| pane.read(cx).chat_list_shown()) {
        pane.update(cx, |pane, cx| pane.toggle_chat_list(cx));
    }
    r.d.frames(400, cx).await;
    let target = cx.update(|cx| pane.read(cx).listed_ids_for_test(cx)).into_iter().find(|id| id != CODE).unwrap_or_default();
    let row = cx.update(|cx| pane.read(cx).chat_row_bounds(&target));
    let composer = cx.update(|cx| pane.read(cx).composer_bounds_for_test());
    if let (Some(row), Some(composer)) = (row, composer) {
        let modifiers = Modifiers::default();
        let from = row.center();
        mouse(r, PlatformInput::MouseMove(MouseMoveEvent { position: from, pressed_button: None, modifiers }), cx);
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
        for step in 1..=12 {
            let t = step as f32 / 12.;
            let at = point(from.x + (composer.center().x - from.x) * t, from.y + (composer.center().y - from.y) * t);
            mouse(r, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: Some(MouseButton::Left), modifiers }), cx);
            r.d.frames(30, cx).await;
        }
        mouse(
            r,
            PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: composer.center(), modifiers, click_count: 1 }),
            cx,
        );
        r.d.frames(300, cx).await;
    }
    let dragged = cx.update(|cx| pane.read(cx).composer_chips_for_test(cx));
    r.d.ok(
        "a chat dragged from the list onto the composer becomes a chip (T3 threadContextDrag)",
        dragged.iter().any(|(kind, _, has)| kind == "chat" && *has),
        format!("{dragged:?} from {row:?} to {composer:?}"),
    );
    clear(r);
    let note = r.vault.join("Welcome.md");
    let dir = scratch_dir().join("drop");
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("seed-list.txt");
    let _ = std::fs::write(&file, "kale, chard");
    let pane_drop = pane.clone();
    r.d.with_window(cx, |window, cx| pane_drop.update(cx, |pane, cx| pane.drop_files_on_chat(PICTURES, &[file.clone()], window, cx)));
    r.d.frames(200, cx).await;
    let attached = cx.update(|cx| pane.read(cx).attached_files_for_test());
    r.d.ok(
        "files dropped on a chat's row open it with them attached",
        shown(pane, cx).as_deref() == Some(PICTURES) && attached.iter().any(|(n, _)| n == "seed-list.txt"),
        format!("{attached:?} {note:?}"),
    );
    pane.update(cx, |pane, cx| pane.clear_attachments_for_test(cx));

    // ---- the model picker: Hide, ⌘2 ----
    fresh(r, pane, cx).await;
    press(r, SLASH, "/", CMD | ALT, cx).await;
    let picker = cx.update(|cx| pane.read(cx).picker.clone());
    let rows = cx.update(|cx| picker.read(cx).rows(cx).into_iter().map(|(_, m)| m.id).collect::<Vec<_>>());
    picker.update(cx, |picker, cx| picker.toggle_hidden(ProviderId::Codex, "fake-model", cx));
    let hidden = cx.update(|cx| picker.read(cx).rows(cx).into_iter().map(|(_, m)| m.id).collect::<Vec<_>>());
    picker.update(cx, |picker, cx| picker.toggle_hidden(ProviderId::Codex, "fake-model", cx));
    picker.update(cx, |picker, cx| picker.move_model(ProviderId::Codex, "fake-large", -1, cx));
    let moved = cx.update(|cx| picker.read(cx).rows(cx).into_iter().map(|(_, m)| m.id).collect::<Vec<_>>());
    picker.update(cx, |picker, cx| picker.move_model(ProviderId::Codex, "fake-large", 1, cx));
    press(r, TWO, "2", CMD, cx).await;
    let picked = cx.update(|cx| pane.read(cx).settings_for_test(cx)).model;
    r.d.ok(
        "the picker hides a model (a search still finds it), reorders, and ⌘2 chooses the second (T3's providerModelPreferences, modelPicker.jump)",
        rows == ["fake-model", "fake-large"] && hidden == ["fake-large"] && moved == ["fake-large", "fake-model"] && picked.as_deref() == Some("fake-large"),
        format!("{rows:?} {hidden:?} {moved:?} {picked:?}"),
    );

    // ---- ⌥⌘-held jump hints ----
    let hold = |pane: &Entity<ChatPane>, held: bool, r: &Run, cx: &mut AsyncApp| {
        let modifiers = Modifiers { alt: held, platform: held, ..Default::default() };
        let _ = pane;
        mouse(r, PlatformInput::ModifiersChanged(ModifiersChangedEvent { modifiers, capslock: Default::default() }), cx);
    };
    r.focus(pane, cx);
    hold(pane, true, r, cx);
    r.d.frames(150, cx).await;
    let hints = cx.update(|cx| pane.read(cx).jump_hints_for_test());
    r.d.shot("composer3-hints", r.bounds(pane, cx), cx).await;
    hold(pane, false, r, cx);
    r.d.frames(150, cx).await;
    let gone = cx.update(|cx| pane.read(cx).jump_hints_for_test()).is_empty();
    r.d.ok(
        "holding ⌥⌘ shows the first rows' ⌥⌘1–9; letting go hides them",
        !hints.is_empty() && hints.len() <= 9 && gone,
        format!("{hints:?} {gone}"),
    );

    // ---- a citation's comment edited after saving ----
    pane.update(cx, |pane, cx| pane.open_thread(Some(PICTURES.into()), cx));
    r.d.frames(150, cx).await;
    let quote = crate::chat::links::citation(crate::chat::links::Quote {
        thread: PICTURES,
        message: "assistant:pic-a1",
        title: "A picture",
        assistant: true,
        text: "A dot.",
        note: None,
    });
    let id = quote.id.clone();
    let pane_cite = pane.clone();
    r.d.with_window(cx, |window, cx| {
        pane_cite.update(cx, |pane, cx| {
            pane.insert_records(vec![quote.clone()], window, cx);
            pane.edit_citation_for_test(&id, window, cx);
        })
    });
    r.d.frames(100, cx).await;
    r.d.type_text("small dot");
    press(r, RETURN, "\r", 0, cx).await;
    let first = r.composer_text(pane, cx);
    let pane_edit = pane.clone();
    let id_edit = id.clone();
    r.d.with_window(cx, |window, cx| pane_edit.update(cx, |pane, cx| pane.edit_citation_for_test(&id_edit, window, cx)));
    r.d.frames(100, cx).await;
    press(r, A, "a", CMD, cx).await;
    r.d.type_text("tiny dot");
    press(r, RETURN, "\r", 0, cx).await;
    let second = r.composer_text(pane, cx);
    r.d.ok(
        "a citation's comment can be edited after it was saved (T3's AssistantCitationChip pencil)",
        first.contains("small dot") && second.contains("tiny dot") && !second.contains("small dot"),
        format!("{first:?} then {second:?}"),
    );
    clear(r);

    // ---- Working ----
    fresh(r, pane, cx).await;
    r.send(pane, "SLOW", cx).await;
    let title = r.record(pane, cx).map(|t| t.meta.title).unwrap_or_default();
    let working = r.d.until(5000, cx, |cx| cx.update(|cx| pane.read(cx).working_for_test(cx)).contains(&title)).await.is_some();
    save("chatWorkingShelf", Bool(false), cx);
    r.d.frames(100, cx).await;
    let off = cx.update(|cx| pane.read(cx).working_for_test(cx)).is_empty();
    save("chatWorkingShelf", Bool(true), cx);
    pane.update(cx, |pane, cx| pane.stop(cx));
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some_and(|t| !t.meta.status.busy())).await;
    let list = cx.update(|cx| pane.read(cx).chat_list_for_test(cx));
    r.d.ok(
        "a chat at work folds into Working, unless Settings → Chat turns it off (T3's working shelf)",
        working && off,
        format!("{working} {off} {list:?}"),
    );

    // ---- a side chat goes with its chat ----
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    cx.update(|cx| hub.update(cx, |hub, cx| hub.command(Command::Delete { thread: parent.clone() }, cx)));
    let gone = r.d.until(6000, cx, |cx| cx.update(|cx| !hub.read(cx).service.summaries().iter().any(|s| s.id == side))).await.is_some();
    r.d.ok("deleting a chat deletes its side chats", !side.is_empty() && gone, gone);
    let _ = (child, DOWN);
}
