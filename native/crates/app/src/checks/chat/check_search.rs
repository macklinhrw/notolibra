//! Searching messages across chats (`NOTOLIBRA_CHAT_TEST=search`;
//! `chat/pane/chat_search.rs`, `chat_store::search`), through real key and
//! mouse events: a big store (240 stored chats of 20 turns, the 1,000-turn
//! chat and a 30-turn chat whose one mention of "zucchini" sits in an old
//! reply) indexed off the UI thread; typing "zucchini" in the list's search
//! shows the chat titled for it and, under Messages, the old reply's chat
//! with a snippet; a click opens it at that reply with Find marking the word;
//! a message sent now is found a moment later; ⌘K lists chats too. Frame
//! work while typing and the time from a key to results are measured.

use crate::checks::chat::check::*;
use crate::checks::code::check::CMD;
#[allow(unused_imports)]
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;

pub const NEEDLE_CHAT: &str = "5ea0c000-0000-4000-8000-000000000001";
const TITLED_CHAT: &str = "5ea0c000-0000-4000-8000-000000000002";
const NEEDLE_MESSAGE: &str = "assistant:needle-5";

fn thread(id: &str, vault: &str, title: &str, base: i64, turns: usize, special: impl Fn(usize) -> Option<String>) -> ThreadRecord {
    let mut messages = Vec::new();
    let mut list = Vec::new();
    for n in 0..turns {
        let at = base + n as i64 * 60_000;
        let turn = format!("{id}-t{n}");
        messages.push(json!({ "id": format!("{id}-u{n}"), "role": "user", "text": format!("Question {n} about the allotment rows and the shed."), "createdAt": at, "turnId": turn }));
        let reply = special(n).unwrap_or_else(|| {
            format!(
                "Answer {n}: beans, onions and leeks in rows, watered every second evening. {}",
                "A sentence to give the reply some length. ".repeat(6)
            )
        });
        messages.push(json!({ "id": format!("assistant:{}", if special(n).is_some() { format!("needle-{n}") } else { format!("{id}-a{n}") }), "role": "assistant", "text": reply, "createdAt": at + 4000, "turnId": turn }));
        list.push(json!({ "id": turn, "startedAt": at, "completedAt": at + 5000, "state": "completed" }));
    }
    serde_json::from_value(json!({ "id": id, "vault": vault, "title": title, "createdAt": base, "updatedAt": base + turns as i64 * 60_000,
        "settings": { "mode": "approval-required", "provider": "codex" }, "status": "idle", "linksMigrated": true,
        "messages": messages, "activities": [], "turns": list }))
    .unwrap()
}

/// The store the check searches.
pub fn seed(store: &chat_store::ThreadStore, vault: &str) {
    let base = 1_758_000_000_000i64;
    for n in 0..240 {
        let id = format!("5ea0c000-0000-4000-8000-1{n:011}");
        let _ = store.snapshot(&thread(&id, vault, &format!("Allotment week {n}"), base + n as i64 * 3_600_000, 20, |_| None));
    }
    let _ = store.snapshot(&thread(NEEDLE_CHAT, vault, "Old allotment plans", base - 86_400_000, 30, |n| {
        (n == 5).then(|| "Plant the **Zucchini** along the south fence, two feet apart, and mulch them well.".to_owned())
    }));
    let _ = store.snapshot(&thread(TITLED_CHAT, vault, "Zucchini harvest", base + 1_000, 2, |_| None));
    let _ = store.snapshot(&big_thread(vault));
}

fn p95(samples: &[f64]) -> f64 {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted.get(((sorted.len() as f64 * 0.95).ceil() as usize).saturating_sub(1)).copied().unwrap_or(0.)
}

async fn click(r: &Run, at: Point<Pixels>, cx: &mut AsyncApp) {
    crate::checks::chat::check::keys::click(r, at, cx).await;
}

fn index(r: &Run, cx: &mut AsyncApp) -> Option<chat_store::search::SearchIndex> {
    let vault = r.vault.clone();
    cx.update(|cx| crate::chat::search::index(&vault, cx))
}

pub async fn search_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let started = Instant::now();
    let Some(index) = index(r, cx) else {
        r.d.ok("the chat search index opens", false, "no index");
        return;
    };
    let ready = r.d.until(30_000, cx, |_| index.ready()).await.is_some();
    let built = index.stats_blocking(Duration::from_secs(5)).unwrap_or_default();
    r.d.ok(
        "the index reads every stored chat off the UI thread",
        ready && built.chats >= 243 && built.messages > 11_000,
        format!(
            "{} chats, {} messages, {:.1} MB in {:.0} ms on its thread ({:.0} ms to ready from the check's start)",
            built.chats,
            built.messages,
            built.bytes as f64 / 1e6,
            built.build_ms,
            started.elapsed().as_secs_f64() * 1000.
        ),
    );
    if !cx.update(|cx| pane.read(cx).chat_list_shown()) {
        pane.update(cx, |pane, cx| pane.toggle_chat_list(cx));
    }
    r.d.frames(400, cx).await;
    // ---- typing in the list's search: frames and key-to-results ----
    crate::chat::pane::probe::forget_probes();
    // A frame of the pane after forgetting: nothing else may redraw it now
    // (it used to be redrawn by the time 100 ms passed, by chance).
    pane.update(cx, |_, cx| cx.notify());
    r.d.until(1500, cx, |_| crate::chat::pane::probe::probed("chat-list-search").is_some()).await;
    let Some(field) = crate::chat::pane::probe::probed("chat-list-search") else {
        r.d.ok("the chat list shows its search", false, "no search field drawn");
        return;
    };
    click(r, field.center(), cx).await;
    let (mut works, mut waits) = (Vec::new(), Vec::new());
    for ch in "zucchini".chars() {
        let (code, _) = crate::checks::code::check::key_code(ch).unwrap_or((0, false));
        crate::chat::perf::take();
        r.d.key(code, &ch.to_string(), 0);
        works.push(crate::chat::perf::take().0);
        let typed = Instant::now();
        while typed.elapsed() < Duration::from_secs(5) {
            r.d.wait(8, cx).await;
            crate::chat::perf::take();
            r.d.draw();
            works.push(crate::chat::perf::take().0);
            if cx.update(|cx| pane.read(cx).message_search_settled()) {
                break;
            }
        }
        waits.push(typed.elapsed().as_secs_f64() * 1000.);
    }
    r.d.frames(200, cx).await;
    let timings = pane.update(cx, |pane, _| pane.message_search_timings_for_test());
    let index_ms: Vec<f64> = timings.iter().map(|t| t.1).collect();
    r.d.ok(
        "typing stays smooth: chat work per frame p95 under 4 ms",
        p95(&works) < 4.,
        format!("chat work per frame {}; key to results {}; search on the index thread {}", stats(&works), stats(&waits), stats(&index_ms)),
    );
    log::info!(
        "chat: search measured: index {} chats, {} messages, {:.1} MB built in {:.0} ms; chat work per frame {}; key to results {}; index search {}",
        built.chats,
        built.messages,
        built.bytes as f64 / 1e6,
        built.build_ms,
        stats(&works),
        stats(&waits),
        stats(&index_ms)
    );
    let (_, active, settled, _) = cx.update(|cx| pane.read(cx).chat_list_for_test(cx));
    let hits = cx.update(|cx| pane.read(cx).message_hits_for_test());
    r.d.ok(
        "the chat titled for the word is listed as before",
        active.iter().chain(&settled).any(|t| t == "Zucchini harvest"),
        format!("{active:?} {settled:?}"),
    );
    let needle = hits.iter().find(|(id, ..)| id == NEEDLE_CHAT).cloned();
    r.d.ok(
        "Messages lists the chat whose old reply says it, with a snippet, though it isn't in memory",
        needle.as_ref().is_some_and(|(_, m, s)| m.as_deref() == Some(NEEDLE_MESSAGE) && s.contains("Zucchini along the south fence"))
            && cx.update(|cx| pane.read(cx).hub().read(cx).service.engine().thread(NEEDLE_CHAT).is_none()),
        format!("{hits:?}"),
    );
    r.d.shot("search-list", r.bounds(pane, cx), cx).await;
    // ---- a click opens it at the reply, the word marked ----
    let Some(row) = cx.update(|cx| pane.read(cx).message_hit_bounds(NEEDLE_CHAT)) else {
        r.d.ok("the result is drawn", false, "no row");
        return;
    };
    click(r, row.center(), cx).await;
    let opened =
        r.d.until(8000, cx, |cx| {
            cx.update(|cx| {
                pane.read(cx).thread_id() == Some(NEEDLE_CHAT)
                    && pane.read(cx).revealed_for_test().is_some_and(|(m, _)| m == NEEDLE_MESSAGE)
            })
        })
        .await
        .is_some();
    r.d.until(4000, cx, |cx| cx.update(|cx| !pane.read(cx).find_state_for_test().3 && pane.read(cx).find_current_for_test().is_some()))
        .await;
    r.d.frames(400, cx).await;
    let current = cx.update(|cx| pane.read(cx).find_current_for_test());
    let timeline = cx.update(|cx| pane.read(cx).timeline_bounds_for_test());
    let in_view = current.as_ref().and_then(|c| c.3).is_some_and(|at| at.top() >= timeline.top() && at.bottom() <= timeline.bottom());
    r.d.ok(
        "choosing it opens the chat at that reply, Find marking the word in view",
        opened && current.as_ref().is_some_and(|c| c.0 == format!("m:{NEEDLE_MESSAGE}")) && in_view,
        format!("{current:?} in {timeline:?}; count {}", cx.update(|cx| pane.read(cx).find_count_for_test(cx))),
    );
    r.d.shot("search-opened", r.bounds(pane, cx), cx).await;
    // ---- a message sent now is found a moment later ----
    let pane2 = pane.clone();
    r.d.with_window(cx, |window, cx| pane2.update(cx, |pane, cx| pane.close_find(window, cx)));
    let pane2 = pane.clone();
    r.d.with_window(cx, |window, cx| pane2.update(cx, |pane, cx| pane.new_chat(window, cx)));
    r.d.frames(150, cx).await;
    r.send(pane, "Where should the kohlrabi go?", cx).await;
    r.idle_with(pane, 1, 8000, cx).await;
    let sent = Instant::now();
    let found =
        r.d.until(5000, cx, |_| index.search_blocking("kohlrabi", 10, Duration::from_secs(2)).is_some_and(|f| !f.hits.is_empty()))
            .await
            .is_some();
    log::info!("chat: search measured: new message findable {:.0} ms after its reply", sent.elapsed().as_secs_f64() * 1000.);
    r.d.ok(
        "a new chat's message is found as soon as it's sent",
        found,
        format!("{:.0} ms after the reply", sent.elapsed().as_secs_f64() * 1000.),
    );
    // ---- ⌘K lists chats ----
    r.focus(pane, cx);
    r.d.key(40, "k", CMD);
    r.d.frames(200, cx).await;
    r.d.type_text("zucchini");
    let lens = |r: &Run, cx: &mut AsyncApp| {
        r.d.with_window(cx, |window, cx| crate::tools::palette::current(window, cx).map(|p| p.read(cx).search.clone())).flatten()
    };
    let view = lens(r, cx);
    if let Some(view) = &view {
        r.d.until(5000, cx, |cx| {
            cx.update(|cx| view.read(cx).ready_for_test() && view.read(cx).rows_for_test().iter().any(|r| r.0 == "chat"))
        })
        .await;
    }
    let rows = view.as_ref().map(|v| cx.update(|cx| v.read(cx).rows_for_test())).unwrap_or_default();
    let chats: Vec<&(&str, String, String)> = rows.iter().filter(|r| r.0 == "chat").collect();
    r.d.ok(
        "⌘K lists chats by title and by message",
        chats.iter().any(|c| c.2 == "Zucchini harvest")
            && chats.iter().any(|c| c.2 == "Old allotment plans" && c.1.contains("brain-chat-message:")),
        format!("{chats:?}"),
    );
    r.d.shot("search-palette", None, cx).await;
    r.d.key(53, "\u{1b}", 0);
    r.d.frames(150, cx).await;
}
