//! The chat's keys and the permissions chip (`NOTOLIBRA_CHAT_TEST=keys`;
//! docs/native-chat.md, October 28, 2026), through real key and mouse
//! events, with the fake Codex standing in for codex-cli 0.164.0
//! (`FAKE_CODEX_VERSION`), which takes Auto:
//!
//! - ⌘N makes a new chat from inside the chat; ⌥⌘1–3 show the list's
//!   chats by place; ⌥⌘] and ⌥⌘[ step through them without wrapping, and
//!   from a new chat ⌥⌘] is the first (⇧⌘[ ⇧⌘] are tabs since November 3, 2026);
//! - ⌥⌘/ opens and closes the model dropup; ⇧⌘E opens the traits menu at
//!   the effort, ↓ moves, Esc closes;
//! - ⇧⌘A opens the permissions menu with Auto offered; ↓↓↵ chooses Auto,
//!   the chip shows (it differs from Settings → Chat's), and the turn goes
//!   to Codex with `approvalsReviewer: "auto_review"`; the chip's click
//!   opens the menu and Ask first, the default, hides it again; with Auto as
//!   the default a new chat starts in Auto with no chip;
//! - a key typed or ⌘V while the chat itself has focus goes to the composer.

use crate::checks::chat::check::*;
use crate::checks::code::check::{ALT, CMD};
#[allow(unused_imports)]
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;

const N: u16 = 45;
const LEFT_BRACKET: u16 = 33;
const RIGHT_BRACKET: u16 = 30;
const SLASH: u16 = 44;
const E: u16 = 14;
const A: u16 = 0;
const V: u16 = 9;
const DIGITS: [u16; 9] = [18, 19, 20, 21, 23, 22, 26, 28, 25];
const UP: u16 = 126;
const DOWN: u16 = 125;
const RETURN: u16 = 36;
const ESCAPE: u16 = 53;

fn mouse(r: &Run, event: PlatformInput, cx: &mut AsyncApp) {
    r.d.with_window(cx, |window, cx| window.dispatch_event(event, cx));
    r.d.draw();
}

pub(super) async fn click(r: &Run, at: Point<Pixels>, cx: &mut AsyncApp) {
    let modifiers = Modifiers::default();
    mouse(r, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx);
    mouse(
        r,
        PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers, click_count: 1, first_mouse: false }),
        cx,
    );
    mouse(r, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers, click_count: 1 }), cx);
    r.d.frames(150, cx).await;
}

fn title(r: &Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> Option<String> {
    r.record(pane, cx).map(|t| t.meta.title)
}

fn composer_focused(r: &Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> bool {
    let pane = pane.clone();
    r.d.with_window(cx, |window, cx| pane.read(cx).composer.focus_handle(cx).is_focused(window)).unwrap_or(false)
}

fn menu(pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> Option<(String, Vec<String>, Option<usize>)> {
    cx.update(|cx| pane.read(cx).menu_for_test(cx))
}

async fn press(r: &Run, code: u16, chars: &str, modifiers: usize, cx: &mut AsyncApp) {
    r.d.key(code, chars, modifiers);
    r.d.frames(150, cx).await;
}

pub async fn key_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let new_chat_mode = crate::chat::model_picker::new_chat_mode();
    crate::chat::model_picker::set_new_chat_mode(RuntimeMode::ApprovalRequired);

    // ---- ⌘N, three chats (on Codex; ⌘N keeps the model last used) ----
    pane.update(cx, |pane, cx| {
        pane.configure_for_test(
            SettingsPatch { provider: Some(ProviderId::Codex), model: Some(Some("fake-model".into())), ..Default::default() },
            cx,
        )
    });
    for (index, words) in ["Alpha beds", "Beta seeds", "Gamma soil"].iter().enumerate() {
        r.focus(pane, cx);
        if index > 0 {
            press(r, N, "n", CMD, cx).await;
            let fresh = cx.update(|cx| {
                pane.read(cx)
                    .thread_id()
                    .is_none_or(|id| pane.read(cx).hub().read(cx).service.engine().thread(id).is_none_or(|t| t.record.messages.is_empty()))
            });
            if index == 1 {
                let focused = composer_focused(r, pane, cx);
                r.d.ok(
                    "⌘N in a chat starts a new chat, its composer focused",
                    fresh && focused,
                    format!("fresh {fresh} focused {focused}"),
                );
            }
        }
        r.d.type_text(words);
        r.d.key(RETURN, "\r", 0);
        r.d.frames(50, cx).await;
        r.idle_with(pane, 1, 5000, cx).await;
    }
    let (pinned, active, _, _) = cx.update(|cx| pane.read(cx).chat_list_for_test(cx));
    let order: Vec<String> = pinned.into_iter().chain(active).collect();
    let ours: Vec<String> = order.iter().filter(|t| ["Alpha beds", "Beta seeds", "Gamma soil"].contains(&t.as_str())).cloned().collect();
    r.d.ok("the three chats are listed", ours.len() == 3, format!("{order:?}"));

    // ---- ⌥⌘1–3 by place in the list ----
    let mut jumped = Vec::new();
    for (index, code) in DIGITS.iter().take(3).enumerate() {
        press(r, *code, &(index + 1).to_string(), CMD | ALT, cx).await;
        jumped.push(title(r, pane, cx).unwrap_or_default());
    }
    r.d.ok(
        "⌥⌘1, ⌥⌘2 and ⌥⌘3 show the list's first three chats",
        jumped.as_slice() == &order[..3.min(order.len())],
        format!("{jumped:?} vs {order:?}"),
    );

    // ---- ⌥⌘] and ⌥⌘[ ----
    press(r, DIGITS[0], "1", CMD | ALT, cx).await;
    press(r, RIGHT_BRACKET, "]", CMD | ALT, cx).await;
    let next = title(r, pane, cx);
    press(r, LEFT_BRACKET, "[", CMD | ALT, cx).await;
    let back = title(r, pane, cx);
    press(r, LEFT_BRACKET, "[", CMD | ALT, cx).await;
    let stays = title(r, pane, cx);
    r.d.ok(
        "⌥⌘] shows the next chat and ⌥⌘[ the one before, without wrapping",
        next.as_deref() == order.get(1).map(String::as_str) && back.as_deref() == order.first().map(String::as_str) && stays == back,
        format!("{next:?} {back:?} {stays:?}"),
    );
    press(r, N, "n", CMD, cx).await;
    press(r, RIGHT_BRACKET, "]", CMD | ALT, cx).await;
    r.d.ok(
        "from a new chat ⌥⌘] shows the first",
        title(r, pane, cx).as_deref() == order.first().map(String::as_str),
        format!("{:?}", title(r, pane, cx)),
    );

    // ---- ⌥⌘/ and ⇧⌘E, on one of ours (imported chats are in Edit vault) ----
    let gamma = order.iter().position(|t| t == "Gamma soil").unwrap_or(0).min(8);
    press(r, DIGITS.get(gamma).copied().unwrap_or(18), &(gamma + 1).to_string(), CMD | ALT, cx).await;
    r.focus(pane, cx);
    press(r, SLASH, "/", CMD | ALT, cx).await;
    let opened = cx.update(|cx| pane.read(cx).picker_open_for_test(cx));
    press(r, SLASH, "/", CMD | ALT, cx).await;
    let closed = !cx.update(|cx| pane.read(cx).picker_open_for_test(cx));
    r.d.ok("⌥⌘/ opens the model dropup and closes it", opened && closed, format!("opened {opened} closed {closed}"));
    r.focus(pane, cx);
    press(r, E, "e", CMD | SHIFT, cx).await;
    // T3 67eebaca2: ⇧⌘E opens the model picker with keys on its effort column, on the chosen level.
    let effort_before = cx.update(|cx| pane.read(cx).settings_for_test(cx).effort);
    let row = cx.update(|cx| pane.read(cx).picker_effort_row_for_test(cx));
    press(r, DOWN, "\u{F701}", 0, cx).await;
    let moved = cx.update(|cx| pane.read(cx).picker_effort_row_for_test(cx));
    r.d.shot("keys-effort", r.bounds(pane, cx), cx).await;
    press(r, RETURN, "\r", 0, cx).await;
    let effort_after = cx.update(|cx| pane.read(cx).settings_for_test(cx).effort);
    let still_open = cx.update(|cx| pane.read(cx).picker_open_for_test(cx));
    press(r, ESCAPE, "\u{1b}", 0, cx).await;
    let closed = !cx.update(|cx| pane.read(cx).picker_open_for_test(cx));
    r.d.ok(
        "⇧⌘E opens the model picker on the effort, ↓ moves, ↵ sets it and stays open, Esc closes",
        row.is_some() && moved.is_some() && moved != row && effort_after.is_some() && effort_after != effort_before && still_open && closed,
        format!("row {row:?} → {moved:?}, effort {effort_before:?} → {effort_after:?}, open {still_open}, closed {closed}"),
    );

    // ---- ⇧⌘A: Auto, the chip, the turn ----
    press(r, A, "a", CMD | SHIFT, cx).await;
    let permissions = menu(pane, cx);
    let offered = permissions.as_ref().map(|m| m.1.clone()).unwrap_or_default();
    r.d.ok(
        "⇧⌘A opens the permissions, Auto offered (codex-cli 0.164.0), Ask first marked",
        offered == ["Permissions:Ask first", "Permissions:Edit vault", "Permissions:Auto", "Permissions:Full access"]
            && permissions.as_ref().and_then(|m| m.2) == Some(0),
        format!("{permissions:?}"),
    );
    r.d.ok(
        "no chip while the chat has the default permissions",
        cx.update(|cx| pane.read(cx).permission_chip_for_test(cx)).is_none(),
        "chip shown",
    );
    press(r, DOWN, "\u{F701}", 0, cx).await;
    press(r, DOWN, "\u{F701}", 0, cx).await;
    press(r, RETURN, "\r", 0, cx).await;
    let mode = cx.update(|cx| pane.read(cx).settings_for_test(cx).mode);
    let chip = cx.update(|cx| pane.read(cx).permission_chip_for_test(cx));
    r.d.ok(
        "↓↓↵ chooses Auto; the chip shows it on the composer",
        mode == RuntimeMode::Auto && chip == Some(RuntimeMode::Auto) && menu(pane, cx).is_none(),
        format!("{mode:?} {chip:?}"),
    );
    r.d.shot("keys-permission-chip", r.bounds(pane, cx), cx).await;
    let before = r.log().iter().filter(|e| e["method"] == "turn/start").count();
    r.send(pane, "Tidy the beds", cx).await;
    r.idle_with(pane, 2, 5000, cx).await;
    let turn = r.log().into_iter().filter(|e| e["method"] == "turn/start").nth(before);
    let reviewer = turn.as_ref().map(|t| (t["params"]["approvalsReviewer"].clone(), t["params"]["sandboxPolicy"]["type"].clone()));
    r.d.ok(
        "an Auto turn reaches Codex with approvalsReviewer auto_review in Edit vault's sandbox",
        reviewer == Some((json!("auto_review"), json!("workspaceWrite"))),
        format!("{reviewer:?}"),
    );
    // The chip's click opens the same menu; Ask first, the default, hides the chip.
    let at = cx.update(|cx| pane.read(cx).placed_for_test("permissions"));
    if let Some(at) = at {
        click(r, at.center(), cx).await;
    }
    let clicked = menu(pane, cx).is_some_and(|m| m.0 == "Permissions" && m.2 == Some(2));
    for _ in 0..2 {
        press(r, UP, "\u{F700}", 0, cx).await;
    }
    press(r, RETURN, "\r", 0, cx).await;
    let back = cx.update(|cx| (pane.read(cx).settings_for_test(cx).mode, pane.read(cx).permission_chip_for_test(cx)));
    r.d.ok(
        "a click on the chip opens the permissions at Auto; Ask first hides the chip again",
        clicked && back == (RuntimeMode::ApprovalRequired, None),
        format!("{at:?} {clicked} {back:?}"),
    );

    // ---- the default for new chats ----
    crate::chat::model_picker::set_new_chat_mode(RuntimeMode::Auto);
    r.focus(pane, cx);
    press(r, N, "n", CMD, cx).await;
    let fresh = cx.update(|cx| (pane.read(cx).settings_for_test(cx).mode, pane.read(cx).permission_chip_for_test(cx)));
    press(r, A, "a", CMD | SHIFT, cx).await;
    press(r, DOWN, "\u{F701}", 0, cx).await;
    press(r, RETURN, "\r", 0, cx).await;
    let full = cx.update(|cx| (pane.read(cx).settings_for_test(cx).mode, pane.read(cx).permission_chip_for_test(cx)));
    r.d.ok(
        "with Auto for new chats a new chat starts in Auto, no chip; Full access shows one",
        fresh == (RuntimeMode::Auto, None) && full == (RuntimeMode::FullAccess, Some(RuntimeMode::FullAccess)),
        format!("{fresh:?} {full:?}"),
    );
    crate::chat::model_picker::set_new_chat_mode(new_chat_mode);

    // ---- typing and pasting into the chat ----
    press(r, DIGITS[0], "1", CMD | ALT, cx).await;
    let root = cx.update(|cx| pane.read(cx).focus_handle.clone());
    r.d.with_window(cx, |window, cx| window.focus(&root, cx));
    r.d.draw();
    r.d.frames(50, cx).await;
    let away = !composer_focused(r, pane, cx);
    r.d.type_text("Why");
    r.d.frames(100, cx).await;
    let typed = r.composer_text(pane, cx);
    r.d.ok(
        "typing while the chat has focus goes to the composer",
        away && composer_focused(r, pane, cx) && typed.ends_with("Why"),
        format!("away {away} {typed:?}"),
    );
    r.d.with_window(cx, |window, cx| window.focus(&root, cx));
    r.d.draw();
    crate::app_clipboard::set_test_item(ClipboardItem::new_string(" pasted words".into()));
    press(r, V, "v", CMD, cx).await;
    let pasted = r.composer_text(pane, cx);
    r.d.ok(
        "⌘V while the chat has focus pastes into the composer",
        composer_focused(r, pane, cx) && pasted.ends_with("Why pasted words"),
        format!("{pasted:?}"),
    );
    pane.update(cx, |pane, cx| pane.set_composer_text_for_test(String::new(), cx));
}
