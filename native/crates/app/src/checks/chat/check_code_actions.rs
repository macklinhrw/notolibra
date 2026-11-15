//! Code-block and table actions' hidden check (`NOTOLIBRA_CHAT_TEST=blocks`),
//! through real mouse and key events on a stored reply with a long shell
//! block and a table: the block's header (language, Wrap, Copy) drawn
//! before the mouse is on it (T3 Code's, November 4, 2026; before, a
//! toolbar on hover), and nothing moves on hover; Copy puts the code (without its
//! fences) on the in-process clipboard and shows a check; Wrap off makes
//! each line one row and a sideways scroll moves the block, Wrap on again
//! restores it; pressing the toolbar never starts a selection; the table's
//! menu copies it as CSV (quoted, inline Markdown taken out) and as
//! Markdown. Pictures: `native-chat-code-<toolbar|copied|nowrap>.png`,
//! `native-chat-table-menu.png`.

use crate::checks::chat::check::*;
use crate::message_markdown::{ActionKind, MessageDoc};
#[allow(unused_imports)]
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;
use std::cell::RefCell;
use std::rc::Rc;

pub const BLOCKS_CHAT: &str = "b10c0000-0000-4000-8000-0000000000a1";
const REPLY_ID: &str = "assistant:blocks-a";

pub const CODE: &str = "echo \"a very long line that keeps going past the edge of the chat column, so it wraps while wrap is on\" && echo second-command-with-a-long-unbroken-argument-0123456789abcdef0123456789\nls -la ~/Documents/a/longer/path/than/the/column/allows/for/one/row/of/code/at/twelve/pixels";

pub fn reply() -> String {
    format!(
        "Here is the script:\n\n```sh\n{CODE}\n```\n\n| Tool | Use | Note |\n| --- | --- | --- |\n| **grep** | find text | fast, \"simple\" |\n| [[Ideas/Garden\\|garden]] | `notes` | $x^2$ |\n\nDone."
    )
}

/// A reply with a `<details>` block and a Mermaid diagram (wave 4).
const EXTRAS_ID: &str = "assistant:blocks-b";
pub const EXTRAS: &str = "Here are the notes:\n\n<details>\n<summary>Watering schedule</summary>\n\nWater the ferns on Mondays.\n\n</details>\n\nAnd the flow:\n\n```mermaid\nflowchart LR\n  Seed --> Sprout --> Bloom\n```\n\nDone.";

pub const CSV: &str = "Tool,Use,Note\ngrep,find text,\"fast, \"\"simple\"\"\"\ngarden,notes,x^2";

pub fn blocks_thread(vault: &str) -> ThreadRecord {
    thread_of(vault, BLOCKS_CHAT, "Code and a table", vec![("blocks-u", "Give me a script and a table.".to_owned()), (REPLY_ID, reply())])
}

/// A chat whose reply folds notes in `<details>` and draws a Mermaid flow.
pub const EXTRAS_CHAT: &str = "b10c0000-0000-4000-8000-0000000000a2";

pub fn extras_thread(vault: &str) -> ThreadRecord {
    thread_of(
        vault,
        EXTRAS_CHAT,
        "Details and a diagram",
        vec![("extras-u", "Fold the notes and draw the flow.".to_owned()), (EXTRAS_ID, EXTRAS.to_owned())],
    )
}

/// A finished chat of a message you sent and its reply.
fn thread_of(vault: &str, id: &str, title: &str, texts: Vec<(&str, String)>) -> ThreadRecord {
    let at = 1_760_800_000_000i64;
    let message = |id: &str, role: Role, text: String, created_at: i64| {
        Arc::new(ChatMessage {
            id: id.into(),
            role,
            text,
            created_at,
            turn_id: Some("blocks-turn".into()),
            streaming: None,
            steer: None,
            context: None,
            workspace: None,
            images: None,
            files: None,
        })
    };
    let meta: ThreadMeta = serde_json::from_value(json!({ "id": id, "vault": vault, "title": title, "createdAt": at, "updatedAt": at + 5000,
        "settings": { "mode": "approval-required", "provider": "codex" }, "status": "idle", "linksMigrated": true, "note": { "path": "Conversations/blocks.md", "through": at + 5000 } }))
    .unwrap();
    ThreadRecord {
        meta,
        messages: texts
            .into_iter()
            .enumerate()
            .map(|(index, (id, text))| {
                message(id, if index % 2 == 0 { Role::User } else { Role::Assistant }, text, at + 2000 * index as i64)
            })
            .collect(),
        activities: Vec::new(),
        turns: vec![ChatTurn {
            id: "blocks-turn".into(),
            started_at: at,
            completed_at: Some(at + 3000),
            state: TurnState::Completed,
            error: None,
            kind: None,
            anchor: None,
        }],
    }
}

fn last_copied() -> String {
    crate::app_clipboard::test_copied().last().and_then(|item| item.text()).unwrap_or_default()
}

async fn hover(r: &Run, at: Point<Pixels>, cx: &mut AsyncApp) {
    mouse(r, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
    r.d.frames(120, cx).await;
}

async fn click(r: &Run, at: Point<Pixels>, cx: &mut AsyncApp) {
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

/// A toolbar's buttons from its laid-out box: 20 px buttons 2 px apart at
/// its right end, 6 px in for a code block's header and flush for a
/// table's; `index` of `count`, from the left.
fn button(toolbar: Bounds<Pixels>, index: usize, count: usize, inset: f32) -> Point<Pixels> {
    let from_right = (count - 1 - index) as f32;
    point(toolbar.right() - px(inset) - px(10.) - px(22. * from_right), toolbar.center().y)
}

pub async fn block_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    pane.update(cx, |pane, cx| pane.open_thread(Some(BLOCKS_CHAT.to_owned()), cx));
    let loaded = r.d.until(3000, cx, |cx| r.record(pane, cx).is_some()).await.is_some();
    r.d.frames(400, cx).await;
    let doc = cx.update(|cx| pane.read(cx).message_doc(REPLY_ID));
    let Some(doc) = doc.filter(|_| loaded) else {
        r.d.ok("the chat with a code block and a table opens", false, "no reply");
        return;
    };
    let blocks: Vec<_> = doc.borrow().action_blocks().to_vec();
    let (Some(code), Some(table)) =
        (blocks.iter().find(|b| b.kind == ActionKind::Code).cloned(), blocks.iter().find(|b| b.kind == ActionKind::Table).cloned())
    else {
        r.d.ok("the reply's code block and table are found", false, format!("{blocks:?}"));
        return;
    };
    let reply = reply();
    let done = reply.find("Done.").unwrap_or(0) as u32;
    let text_at = |offset: u32| doc.borrow().point_for(offset);
    let (before_done, inside) = (text_at(done), text_at(code.body.start + 5));
    r.d.ok(
        "the code block's header shows before the mouse is on it",
        doc.borrow().hovered_block().is_none() && doc.borrow().toolbar_for_test().is_some_and(|(from, _)| from == code.from),
        format!("{:?}", doc.borrow().toolbar_for_test()),
    );

    // ---- hovering shows the toolbar; nothing moves ----
    let Some(inside) = inside else {
        r.d.ok("the code block is drawn", false, "no point");
        return;
    };
    hover(r, inside, cx).await;
    let toolbar = doc.borrow().toolbar_for_test().filter(|(from, _)| *from == code.from).map(|(_, b)| b);
    let pane_bounds = r.bounds(pane, cx).unwrap_or_default();
    r.d.ok(
        "hovering the code block keeps its header across its top, inside the pane",
        doc.borrow().hovered_block() == Some(code.from)
            && toolbar.is_some_and(|t| t.right() <= pane_bounds.right() && t.size.width > px(30.) && t.size.height < px(34.)),
        format!("{toolbar:?} in {pane_bounds:?}"),
    );
    r.d.ok(
        "the layout doesn't move when it appears",
        text_at(done) == before_done && before_done.is_some(),
        format!("{before_done:?} → {:?}", text_at(done)),
    );
    r.d.shot("code-toolbar", r.bounds(pane, cx), cx).await;
    let Some(toolbar) = toolbar else { return };

    // ---- Copy ----
    let copies = crate::app_clipboard::test_copied().len();
    click(r, button(toolbar, 1, 2, 6.), cx).await;
    r.d.ok(
        "Copy copies the code, without its fences, and shows a check",
        crate::app_clipboard::test_copied().len() == copies + 1 && last_copied() == CODE && doc.borrow().copied_block() == Some(code.from),
        format!("{:?}", last_copied()),
    );
    r.d.ok(
        "pressing the toolbar starts no selection",
        doc.borrow().selection().is_none_or(|(a, b)| a == b),
        format!("{:?}", doc.borrow().selection()),
    );
    r.d.shot("code-copied", r.bounds(pane, cx), cx).await;
    let cleared = r.d.until(2500, cx, |_| doc.borrow().copied_block().is_none()).await.is_some();
    r.d.ok("the check goes after about a second", cleared, "still copied");

    // ---- Wrap off: one row a line, sideways scroll; on again ----
    let height = |doc: &Rc<RefCell<MessageDoc>>| doc.borrow().point_for(done).map(|p| p.y);
    let wrapped_at = height(&doc);
    click(r, button(toolbar, 0, 2, 6.), cx).await;
    r.d.frames(200, cx).await;
    let unwrapped_at = height(&doc);
    r.d.ok(
        "Wrap off: long lines run on, each one row (the text after the block moves up)",
        !doc.borrow().is_wrapped(code.from) && matches!((wrapped_at, unwrapped_at), (Some(a), Some(b)) if b < a - px(15.)),
        format!("{wrapped_at:?} → {unwrapped_at:?}"),
    );
    let inside = text_at(code.body.start + 5).unwrap_or(inside);
    hover(r, inside, cx).await;
    let event = PlatformInput::ScrollWheel(ScrollWheelEvent {
        position: inside,
        delta: ScrollDelta::Pixels(point(px(-160.), px(0.))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
    });
    r.d.with_window(cx, |window, cx| window.dispatch_event(event, cx));
    r.d.frames(150, cx).await;
    let scrolled = doc.borrow().code_scroll(code.from);
    r.d.ok("a sideways scroll moves the unwrapped block, not the chat", scrolled > px(100.), format!("{scrolled:?}"));
    r.d.shot("code-nowrap", r.bounds(pane, cx), cx).await;
    let toolbar = doc.borrow().toolbar_for_test().map(|(_, b)| b).unwrap_or(toolbar);
    click(r, button(toolbar, 0, 2, 6.), cx).await;
    r.d.frames(200, cx).await;
    r.d.ok(
        "Wrap on again wraps it as before",
        doc.borrow().is_wrapped(code.from) && height(&doc) == wrapped_at && doc.borrow().code_scroll(code.from) == px(0.),
        format!("{:?} vs {wrapped_at:?}", height(&doc)),
    );

    // ---- the table's menu: Copy as CSV, Copy as Markdown ----
    let Some(cell) = text_at(table.from + 3) else {
        r.d.ok("the table is drawn", false, "no point");
        return;
    };
    hover(r, cell + point(px(20.), px(10.)), cx).await;
    let table_bar = doc.borrow().toolbar_for_test().filter(|(from, _)| *from == table.from).map(|(_, b)| b);
    r.d.ok(
        "the table's copy button is under it",
        doc.borrow().hovered_block() == Some(table.from) && table_bar.is_some(),
        format!("{table_bar:?}"),
    );
    let Some(table_bar) = table_bar else { return };
    let markdown = doc.borrow().table_markdown(table.from).unwrap_or_default();
    for (presses, wanted, name) in [
        (2usize, CSV.to_owned(), "Copy as CSV copies each cell's text, quoted where needed"),
        (1, markdown, "Copy as Markdown copies the table's source"),
    ] {
        click(r, button(table_bar, 0, 1, 0.), cx).await;
        r.d.frames(150, cx).await;
        if presses == 2 {
            r.d.shot("table-menu", r.bounds(pane, cx), cx).await;
        }
        for _ in 0..presses {
            r.d.key(125, "\u{F701}", 0);
            r.d.frames(40, cx).await;
        }
        r.d.key(36, "\r", 0);
        r.d.frames(150, cx).await;
        r.d.ok(name, last_copied() == wanted && !wanted.is_empty(), format!("{:?}", last_copied()));
    }
    r.d.ok(
        "the Markdown copy is the table as written",
        last_copied().starts_with("| Tool | Use | Note |") && last_copied().ends_with("| $x^2$ |"),
        last_copied(),
    );

    // ---- moving away hides it ----
    let away = point(pane_bounds.left() + px(10.), pane_bounds.top() + px(60.));
    hover(r, away, cx).await;
    r.d.frames(1500, cx).await;
    r.d.ok(
        "moving off the blocks ends their hover (header and copy button stay)",
        doc.borrow().hovered_block().is_none(),
        format!("{:?}", doc.borrow().hovered_block()),
    );

    // ---- a <details> block folds; a Mermaid fence becomes its diagram ----
    pane.update(cx, |pane, cx| pane.open_thread(Some(EXTRAS_CHAT.to_owned()), cx));
    r.d.until(3000, cx, |cx| r.record(pane, cx).is_some()).await;
    r.d.frames(300, cx).await;
    let Some(extras) = cx.update(|cx| pane.read(cx).message_doc(EXTRAS_ID)) else {
        r.d.ok("the reply with details and a diagram is drawn", false, "no doc");
        return;
    };
    let details = extras.borrow().action_blocks().iter().find(|b| b.kind == ActionKind::Details).cloned();
    let folded =
        details.as_ref().is_some_and(|b| !extras.borrow().details_open(b.from) && b.language.as_deref() == Some("Watering schedule"));
    r.d.ok("a <details> block starts folded behind its summary", folded, format!("{details:?}"));
    let drawn = r.d.until(8000, cx, |_| extras.borrow().rendered_kinds().contains(&"diagram")).await.is_some();
    r.d.shot("details-diagram", r.bounds(pane, cx), cx).await;
    r.d.ok("a Mermaid fence is drawn as its diagram once ready", drawn, format!("{:?}", extras.borrow().rendered_kinds()));
    if let Some(block) = &details {
        let toolbar = extras.borrow().toolbar_for_test().filter(|(from, _)| *from == block.from).map(|(_, b)| b);
        if let Some(bar) = toolbar {
            click(r, point(bar.left() + px(40.), bar.center().y), cx).await;
        } else {
            extras.borrow_mut().toggle_details(block.from);
        }
        r.d.frames(150, cx).await;
        r.d.shot("details-open", r.bounds(pane, cx), cx).await;
        r.d.ok("its summary opens it", extras.borrow().details_open(block.from), format!("{toolbar:?}"));
    }
}
