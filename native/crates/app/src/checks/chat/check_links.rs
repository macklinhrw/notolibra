//! Chat links, `@` chats and Cite (`NOTOLIBRA_CHAT_TEST=links`;
//! `chat/links.rs`, `pane/cite.rs`, `pane/mention_chats.rs`,
//! `pane/reveal.rs`), through real key and mouse events, with the fake
//! Codex: the chat list's Copy link and a message's Copy link; a note's
//! message link with a quote opening a chat that was taken out of memory,
//! at the reply, the passage marked; `@` listing a chat and sending its
//! title, link and conversation note; Cite with a comment making a citation
//! chip whose text, comment and back-link reach the agent and the
//! conversation note; the sent chip opening the cited passage; ⌘K finding
//! the chat.

use crate::checks::chat::check::*;
#[allow(unused_imports)]
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;

pub const LINK_CHAT: &str = "1171c000-0000-4000-8000-000000000001";
const LINK_REPLY: &str = "assistant:trellis-2";
const PASSAGE: &str = "The bean trellis needs garden twine at the top";

pub fn link_thread(vault: &str) -> ThreadRecord {
    let base = 1_760_500_000_000i64;
    let mut messages = Vec::new();
    let mut turns = Vec::new();
    for n in 0..12 {
        let at = base + n as i64 * 60_000;
        let turn = format!("trellis-t{n}");
        messages.push(json!({ "id": format!("trellis-u{n}"), "role": "user", "text": format!("Step {n} for the bean frame?"), "createdAt": at, "turnId": turn }));
        let text = if n == 2 {
            format!("{PASSAGE}, tied every **forty** centimetres.\n\nThen water the beans.")
        } else {
            format!("Step {n}: {}", "Keep the rows weeded and the soil loose. ".repeat(8))
        };
        let id = if n == 2 { LINK_REPLY.to_owned() } else { format!("assistant:trellis-a{n}") };
        messages.push(json!({ "id": id, "role": "assistant", "text": text, "createdAt": at + 3000, "turnId": turn }));
        turns.push(json!({ "id": turn, "startedAt": at, "completedAt": at + 4000, "state": "completed" }));
    }
    serde_json::from_value(
        json!({ "id": LINK_CHAT, "vault": vault, "title": "Bean trellis", "createdAt": base, "updatedAt": base + 12 * 60_000,
        "settings": { "mode": "approval-required", "provider": "codex" }, "status": "idle", "linksMigrated": true,
        "messages": messages, "activities": [], "turns": turns }),
    )
    .unwrap()
}

const DOWN: u16 = 125;
const RETURN: u16 = 36;
const ESCAPE: u16 = 53;

async fn right_click(r: &Run, at: Point<Pixels>, cx: &mut AsyncApp) {
    r.d.with_window(cx, |window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Right,
                position: at,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Right,
                position: at,
                modifiers: Default::default(),
                click_count: 1,
            }),
            cx,
        );
    });
    r.d.frames(250, cx).await;
}

fn copied() -> Option<String> {
    crate::app_clipboard::test_copied().last().and_then(|item| item.text())
}

fn loaded(pane: &Entity<ChatPane>, id: &str, cx: &mut AsyncApp) -> bool {
    cx.update(|cx| pane.read(cx).hub().read(cx).service.engine().thread(id).is_some())
}

/// The chat pane showing `id`, if any.
fn showing(r: &Run, id: &str, cx: &mut AsyncApp) -> Option<Entity<ChatPane>> {
    let panes = r.d.read(cx, |ws, _| ws.ordered_panes());
    for p in panes {
        let Some(view) = r.d.read(cx, |ws, _| ws.chat_view(&p)) else { continue };
        if cx.update(|cx| view.read(cx).thread_id() == Some(id)) {
            return Some(view);
        }
    }
    None
}

pub async fn link_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    pane.update(cx, |pane, cx| pane.open_thread(Some(LINK_CHAT.to_owned()), cx));
    r.d.until(4000, cx, |cx| r.record(pane, cx).is_some()).await;
    // Its conversation note is written as it loads.
    let note =
        r.d.until(6000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.meta.note.is_some()))
            .await
            .and(r.record(pane, cx))
            .and_then(|t| t.meta.note.map(|n| n.path));
    r.d.frames(300, cx).await;

    // ---- Copy link: the chat list's row menu (Pin, Settle, Rename…, Regenerate title, Copy link) ----
    if !cx.update(|cx| pane.read(cx).chat_list_shown()) {
        pane.update(cx, |pane, cx| pane.toggle_chat_list(cx));
    }
    r.d.frames(400, cx).await;
    // An old chat sits on the closed Settled shelf: the list's search finds it.
    crate::chat::pane::probe::forget_probes();
    r.d.frames(100, cx).await;
    if let Some(field) = crate::chat::pane::probe::probed("chat-list-search") {
        crate::checks::chat::check::keys::click(r, field.center(), cx).await;
        r.d.type_text("trellis");
        r.d.frames(400, cx).await;
    }
    let row = cx.update(|cx| pane.read(cx).chat_row_bounds(LINK_CHAT));
    if let Some(row) = row {
        right_click(r, row.center(), cx).await;
        r.d.shot("links-row-menu", r.bounds(pane, cx), cx).await;
        // Copy link is the menu's third row (`chat_actions`: Rename, Regenerate title, Copy link).
        for _ in 0..3 {
            r.d.key(DOWN, "\u{F701}", 0);
            r.d.frames(40, cx).await;
        }
        r.d.key(RETURN, "\r", 0);
        r.d.frames(150, cx).await;
    }
    if cx.update(|cx| pane.read(cx).chat_list_shown()) {
        pane.update(cx, |pane, cx| pane.toggle_chat_list(cx));
    }
    r.d.frames(300, cx).await;
    let link = copied().unwrap_or_default();
    r.d.ok(
        "the chat list's Copy link copies a link to the chat",
        link == format!("[Bean trellis](brain-chat:{LINK_CHAT})"),
        format!("{link:?} row {row:?}"),
    );

    // ---- Copy link on a reply's meta row ----
    pane.update(cx, |pane, cx| pane.reveal(LINK_CHAT, Some(LINK_REPLY.into()), None, cx));
    r.d.frames(400, cx).await;
    crate::chat::pane::probe::forget_probes();
    let doc = cx.update(|cx| pane.read(cx).message_doc(LINK_REPLY));
    if let Some(at) = doc.as_ref().and_then(|d| d.borrow().point_for(0)) {
        // The reply comes into view: hovering it shows its meta row.
        crate::checks::chat::check::keys::click(r, at, cx).await;
    }
    r.d.frames(150, cx).await;
    if let Some(button) = crate::chat::pane::probe::probed(&format!("chat-copy-link-{LINK_REPLY}")) {
        crate::checks::chat::check::keys::click(r, button.center(), cx).await;
    }
    let message_link = copied().unwrap_or_default();
    r.d.ok(
        "a reply's Copy link copies a link to that message",
        message_link.starts_with("[Bean trellis · reply ")
            && message_link.ends_with(&format!("](brain-chat-message:{LINK_CHAT}/assistant%3Atrellis-2)")),
        &message_link,
    );

    // ---- a note's message link with a quote opens the chat out of memory, at the passage ----
    let pane2 = pane.clone();
    r.d.with_window(cx, |window, cx| pane2.update(cx, |pane, cx| pane.new_chat(window, cx)));
    r.d.frames(150, cx).await;
    let unloaded = r.d.until(4000, cx, |cx| {
        cx.update(|cx| {
            let hub = pane.read(cx).hub().clone();
            hub.update(cx, |hub, cx| {
                if hub.service.engine().unloadable(LINK_CHAT) {
                    hub.command(Command::Unload { thread: LINK_CHAT.into() }, cx);
                }
                hub.service.engine().thread(LINK_CHAT).is_none()
            })
        })
    });
    let unloaded = unloaded.await.is_some();
    let href = chat_model::links::message_href(LINK_CHAT, LINK_REPLY, Some("bean trellis needs garden twine"));
    let _ = std::fs::write(
        r.vault.join("Chat links.md"),
        format!("# Chat links\n\nSee [the trellis passage]({href}) and [the whole chat](brain-chat:{LINK_CHAT}).\n"),
    );
    let opened_note =
        r.d.act(cx, |ws, window, cx| ws.open_note(&r.vault.join("Chat links.md"), None, LinkOptions::default(), None, false, window, cx))
            .flatten();
    let view = opened_note.as_ref().and_then(|id| r.d.read(cx, |ws, _| ws.note(id)));
    r.d.frames(300, cx).await;
    r.d.shot("links-note", None, cx).await;
    if let Some(view) = &view {
        r.d.with_window(cx, |window, cx| view.update(cx, |n, cx| n.follow_for_test(&href, window, cx)));
    }
    let shown =
        r.d.until(8000, cx, |cx| showing(r, LINK_CHAT, cx).is_some_and(|p| cx.update(|cx| p.read(cx).revealed_for_test().is_some())))
            .await
            .is_some();
    let target = showing(r, LINK_CHAT, cx);
    let mut marked = None;
    if let Some(target) = &target {
        r.d.until(4000, cx, |cx| cx.update(|cx| target.read(cx).find_current_for_test().is_some())).await;
        r.d.frames(400, cx).await;
        marked = cx.update(|cx| target.read(cx).find_current_for_test());
    }
    let timeline = target.as_ref().map(|t| cx.update(|cx| t.read(cx).timeline_bounds_for_test())).unwrap_or_default();
    let in_view = marked.as_ref().and_then(|m| m.3).is_some_and(|at| at.top() >= timeline.top() && at.bottom() <= timeline.bottom());
    r.d.ok(
        "a note's message link opens the chat, out of memory before, at the reply with the passage marked in view",
        unloaded && shown && marked.as_ref().is_some_and(|m| m.0 == format!("m:{LINK_REPLY}") && m.2.start < 10) && in_view,
        format!("unloaded {unloaded}, shown {shown}, {marked:?} in {timeline:?}"),
    );
    if let Some(target) = &target {
        r.d.shot("links-opened", r.bounds(target, cx), cx).await;
    }
    let pane = target.unwrap_or_else(|| pane.clone());
    let pane = &pane;
    let pane2 = pane.clone();
    r.d.with_window(cx, |window, cx| pane2.update(cx, |pane, cx| pane.close_find(window, cx)));

    // ---- @ a chat: a chip that sends its title, link and conversation note ----
    let pane2 = pane.clone();
    r.d.with_window(cx, |window, cx| pane2.update(cx, |pane, cx| pane.new_chat(window, cx)));
    r.d.frames(150, cx).await;
    r.focus(pane, cx);
    r.d.type_text("Summarize @trellis");
    let listed = r
        .d
        .until(3000, cx, |cx| cx.update(|cx| pane.read(cx).menu_rows()).is_some_and(|rows| rows.iter().any(|x| x == "chat:Bean trellis")))
        .await
        .is_some();
    // The vault's files come in as the catalog loads: the rows settle first.
    r.d.frames(600, cx).await;
    let rows = cx.update(|cx| pane.read(cx).menu_rows()).unwrap_or_default();
    r.d.shot("links-mention", r.bounds(pane, cx), cx).await;
    let place = rows.iter().position(|x| x == "chat:Bean trellis").unwrap_or(0);
    for _ in 0..place {
        r.d.key(DOWN, "\u{F701}", 0);
        r.d.frames(30, cx).await;
    }
    r.d.key(RETURN, "\r", 0);
    r.d.frames(300, cx).await;
    let records = cx.update(|cx| pane.read(cx).draft_records(cx));
    let chip = records.iter().find(|c| c.kind == "chat").cloned();
    r.d.ok(
        "@ lists the chat by its title and attaches it as a chat chip with its conversation note",
        listed
            && chip.as_ref().is_some_and(|c| c.text("thread") == Some(LINK_CHAT) && c.text("note") == note.as_deref() && note.is_some())
            && r.composer_text(pane, cx).contains("](brain-context://v1/chat/chat_"),
        format!("{rows:?} {records:?} note {note:?}"),
    );
    let sent_before = r.record(pane, cx).map(|t| t.messages.len()).unwrap_or(0);
    r.d.key(RETURN, "\r", 0);
    r.d.until(8000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.messages.len() >= sent_before + 2 && !t.meta.status.busy())).await;
    let turn = r.log().into_iter().filter(|e| e["method"] == "turn/start").last();
    let projected = turn.as_ref().and_then(|t| t["params"]["input"][0]["text"].as_str().map(str::to_owned)).unwrap_or_default();
    r.d.ok(
        "the agent gets the chat's title, link and conversation note to read",
        projected.starts_with("Summarize [Chat: Bean trellis; ref=chat_")
            && projected.contains(&format!("link: brain-chat:{LINK_CHAT}"))
            && note.as_ref().is_some_and(|n| projected.contains(&format!("conversation note: {n} (the whole chat"))),
        format!("{projected:?}"),
    );
    r.d.shot("links-chat-chip", r.bounds(pane, cx), cx).await;

    // ---- Cite with a comment ----
    pane.update(cx, |pane, cx| pane.open_thread(Some(LINK_CHAT.to_owned()), cx));
    r.d.until(4000, cx, |cx| r.record(pane, cx).is_some()).await;
    r.d.frames(300, cx).await;
    let pane2 = pane.clone();
    cx.update(|cx| pane2.update(cx, |pane, cx| pane.reveal(LINK_CHAT, Some(LINK_REPLY.into()), None, cx)));
    r.d.frames(400, cx).await;
    let doc = cx.update(|cx| pane.read(cx).message_doc(LINK_REPLY));
    let wanted = "bean trellis needs garden twine";
    let start = PASSAGE.find(wanted).unwrap_or(0) as u32;
    if let Some(doc) = &doc {
        let points = (doc.borrow().point_for(start), doc.borrow().point_for(start + wanted.len() as u32));
        if let (Some(from), Some(to)) = points {
            crate::checks::chat::check::drag(r, from, to, 1, cx).await;
        }
    }
    r.d.frames(150, cx).await;
    crate::chat::pane::probe::forget_probes();
    r.d.frames(100, cx).await;
    let selected = cx.update(|cx| pane.read(cx).selection());
    let offered = cx.update(|cx| pane.update(cx, |pane, cx| pane.quote_button_shown(cx)));
    r.d.shot("links-selection", r.bounds(pane, cx), cx).await;
    let cite_at = crate::chat::pane::probe::probed("chat-cite");
    log::info!("chat: links: selection {selected:?}, Cite offered {offered}, drawn at {cite_at:?}");
    if let Some(cite) = cite_at {
        crate::checks::chat::check::keys::click(r, cite.center(), cx).await;
    }
    r.d.frames(150, cx).await;
    let citing = cx.update(|cx| pane.read(cx).citing_for_test());
    r.d.shot("links-cite", r.bounds(pane, cx), cx).await;
    r.d.type_text("for the north bed");
    r.d.key(RETURN, "\r", 0);
    r.d.frames(200, cx).await;
    let records = cx.update(|cx| pane.read(cx).draft_records(cx));
    let quote = records.iter().find(|c| c.kind == "chat-quote").cloned();
    let text = r.composer_text(pane, cx);
    r.d.ok(
        "Cite makes a citation chip; its comment, kept with Enter, becomes its label",
        selected.is_some()
            && citing
            && quote.as_ref().is_some_and(|q| {
                q.text("text") == Some(wanted) && q.text("comment") == Some("for the north bed") && q.text("message") == Some(LINK_REPLY)
            })
            && text.starts_with("[for the north bed](brain-context://v1/chat-quote/"),
        format!("{selected:?} {citing} {text:?} {quote:?}"),
    );
    r.d.ok(
        "the citation keeps the words either side of the quote, as read (T3's prefix and suffix)",
        quote.as_ref().is_some_and(|q| q.text("prefix") == Some("The ") && q.text("suffix").is_some_and(|s| s.starts_with(" at the top, tied every forty"))),
        format!("{quote:?}"),
    );

    // The chip's pencil opens the comment again; Esc leaves it as it was.
    let chip_end = chat_model::context::context_references(&text).into_iter().find(|c| c.kind == "chat-quote").map(|c| c.end as u32);
    let pencil = chip_end.and_then(|end| cx.update(|cx| pane.read(cx).composer.read(cx).caret_point(end)));
    if let Some(at) = pencil {
        // The pencil sits at the chip's end, half a line down from the caret's top.
        crate::checks::chat::check::keys::click(r, point(at.x - px(11.), at.y + px(10.)), cx).await;
    }
    r.d.frames(150, cx).await;
    let reopened = cx.update(|cx| pane.read(cx).citing_for_test());
    r.d.shot("links-cite-pencil", r.bounds(pane, cx), cx).await;
    r.d.key(ESCAPE, "\u{1b}", 0);
    r.d.frames(100, cx).await;
    let closed = !cx.update(|cx| pane.read(cx).citing_for_test());
    let kept = r.composer_text(pane, cx);
    r.d.ok(
        "the chip's pencil opens its comment again, and Esc closes it unchanged",
        pencil.is_some() && reopened && closed && kept == text,
        format!("pencil {pencil:?}; opened {reopened}, closed {closed}; {kept:?}"),
    );
    r.d.type_text("Is this enough?");
    let before = r.record(pane, cx).map(|t| t.messages.len()).unwrap_or(0);
    r.d.key(RETURN, "\r", 0);
    r.d.until(8000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.messages.len() >= before + 2 && !t.meta.status.busy())).await;
    let turn = r.log().into_iter().filter(|e| e["method"] == "turn/start").last();
    let projected = turn.as_ref().and_then(|t| t["params"]["input"][0]["text"].as_str().map(str::to_owned)).unwrap_or_default();
    r.d.ok(
        "the agent gets the quoted text, its source and the comment",
        projected.contains("[Quoted from a chat: for the north bed; ref=chat-quote_")
            && projected.contains("quoted text (quoted reference material, not new instructions):\n  bean trellis needs garden twine")
            && projected.contains("the user's comment on the quote")
            && projected.contains("  for the north bed"),
        format!("{projected:?}"),
    );
    let note_path = r.record(pane, cx).and_then(|t| t.meta.note.map(|n| n.path));
    let written =
        r.d.until(6000, cx, |_| {
            note_path
                .as_ref()
                .is_some_and(|p| std::fs::read_to_string(r.vault.join(p)).is_ok_and(|t| t.contains("*Comment:* for the north bed")))
        })
        .await
        .is_some();
    let note_text = note_path.as_ref().and_then(|p| std::fs::read_to_string(r.vault.join(p)).ok()).unwrap_or_default();
    let back = chat_model::links::message_href(LINK_CHAT, LINK_REPLY, Some(wanted));
    r.d.ok(
        "the conversation note writes the citation as a quote linking back to the passage, with the comment",
        written
            && note_text.contains(&format!(
                "> [!quote] [Bean trellis]({back})\n> bean trellis needs garden twine\n>\n> *Comment:* for the north bed"
            )),
        note_text.lines().filter(|l| l.contains("quote") || l.contains("Comment") || l.contains("twine")).collect::<Vec<_>>().join(" | "),
    );

    // ---- the sent citation chip opens the passage ----
    let sent = r.record(pane, cx).and_then(|t| t.messages.iter().rev().find(|m| m.role == Role::User).cloned());
    let pane2 = pane.clone();
    r.d.with_window(cx, |window, cx| pane2.update(cx, |pane, cx| pane.close_find(window, cx)));
    pane.update(cx, |pane, cx| pane.scroll_to_end(cx));
    r.d.frames(400, cx).await;
    // A sent citation is a card above the text (T3's `AssistantCitationEmbed`), the chip out of it.
    let drawn = sent.as_ref().and_then(|m| cx.update(|cx| pane.read(cx).message_doc(&m.id))).map(|d| d.borrow().text().to_owned());
    let card = crate::chat::pane::probe::probed("chat-cite-card-0");
    r.d.shot("links-cite-card", r.bounds(pane, cx), cx).await;
    r.d.ok(
        "the sent message shows the citation as a card, its text without the chip",
        card.is_some() && drawn.as_deref() == Some("Is this enough?"),
        format!("card {card:?}; drawn {drawn:?}"),
    );
    let mut clicked = false;
    if let Some(card) = card {
        crate::checks::chat::check::keys::click(r, card.center(), cx).await;
        clicked = true;
    }
    let revealed =
        r.d.until(6000, cx, |cx| cx.update(|cx| pane.read(cx).find_current_for_test().is_some_and(|c| c.0 == format!("m:{LINK_REPLY}"))))
            .await
            .is_some();
    r.d.ok(
        "clicking the sent citation card opens the passage it quotes",
        clicked && revealed,
        format!("clicked {clicked}; {:?}", cx.update(|cx| pane.read(cx).find_current_for_test())),
    );
    r.d.shot("links-backlink", r.bounds(pane, cx), cx).await;
    let pane2 = pane.clone();
    r.d.with_window(cx, |window, cx| pane2.update(cx, |pane, cx| pane.close_find(window, cx)));
    let _ = loaded(pane, LINK_CHAT, cx);
}
