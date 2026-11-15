//! Idle chats leave memory (`NOTOLIBRA_CHAT_TEST=unload`; docs/native-chat.md
//! D7, October 28, 2026), with the fake Codex and the hub's sweep given a
//! later time instead of waiting:
//!
//! - a chat whose pane moved on stays loaded for 5 minutes, then unloads;
//!   the chat list keeps it;
//! - a running chat with no view stays, and once stopped it unloads 5
//!   minutes later;
//! - reopening an unloaded chat loads it back with its messages and its
//!   unsent draft, and a chat a pane shows never unloads.

use crate::chat::unload::UNLOAD_AFTER;
use crate::checks::chat::check::*;
#[allow(unused_imports)]
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;

fn sweep(pane: &Entity<ChatPane>, at: Instant, cx: &mut AsyncApp) -> Vec<String> {
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    hub.update(cx, |hub, cx| hub.sweep_unviewed(at, cx))
}

fn loaded(pane: &Entity<ChatPane>, id: &str, cx: &mut AsyncApp) -> bool {
    cx.update(|cx| pane.read(cx).hub().read(cx).service.engine().thread(id).is_some())
}

fn unloadable(pane: &Entity<ChatPane>, id: &str, cx: &mut AsyncApp) -> bool {
    cx.update(|cx| pane.read(cx).hub().read(cx).service.engine().unloadable(id))
}

fn listed(pane: &Entity<ChatPane>, id: &str, cx: &mut AsyncApp) -> Option<String> {
    cx.update(|cx| pane.read(cx).hub().read(cx).service.summaries().into_iter().find(|s| s.id == id).map(|s| s.title))
}

async fn new_chat(r: &Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let pane = pane.clone();
    r.d.with_window(cx, |window, cx| pane.update(cx, |pane, cx| pane.new_chat(window, cx)));
    r.d.frames(150, cx).await;
}

pub async fn unload_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let base = Instant::now();
    let minutes = |m: u64| base + Duration::from_secs(m * 60);

    // ---- a chat left for another: 5 minutes, then out of memory ----
    r.send(pane, "Hello garden", cx).await;
    let replied = r.idle_with(pane, 1, 5000, cx).await;
    let Some(first) = r.record(pane, cx) else {
        r.d.ok("a chat is sent", false, "no chat");
        return;
    };
    let id = first.meta.id.clone();
    // An unsent draft, typed for real.
    r.focus(pane, cx);
    r.d.type_text("half a thought about the beds");
    r.d.frames(100, cx).await;
    let settled = r.d.until(5000, cx, |cx| unloadable(pane, &id, cx)).await.is_some();
    new_chat(r, pane, cx).await;
    let early = sweep(pane, minutes(0), cx);
    let later = sweep(pane, minutes(4), cx);
    let stayed = early.is_empty() && later.is_empty() && loaded(pane, &id, cx);
    r.d.ok("a chat whose pane moved on stays in memory for 5 minutes", replied && settled && stayed, format!("{early:?} {later:?}"));
    let gone = sweep(pane, minutes(0) + UNLOAD_AFTER, cx);
    let title = listed(pane, &id, cx);
    r.d.ok(
        "then it leaves memory, and the chat list keeps it",
        gone.contains(&id) && !loaded(pane, &id, cx) && title.as_deref() == Some(first.meta.title.as_str()),
        format!("{gone:?} {title:?}"),
    );

    // ---- a running chat stays; stopped, it leaves 5 minutes later ----
    r.send(pane, "SLOW", cx).await;
    let streaming =
        r.d.until(5000, cx, |cx| {
            r.record(pane, cx)
                .is_some_and(|t| t.meta.status.busy() && t.messages.iter().any(|m| m.role == Role::Assistant && m.text.contains(". . ")))
        })
        .await
        .is_some();
    let running = r.record(pane, cx).map(|t| t.meta.id).unwrap_or_default();
    new_chat(r, pane, cx).await;
    sweep(pane, minutes(6), cx);
    let swept = sweep(pane, minutes(20), cx);
    r.d.ok(
        "a running chat with no view stays in memory",
        streaming && swept.is_empty() && loaded(pane, &running, cx),
        format!("{swept:?}"),
    );
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    hub.update(cx, |hub, cx| hub.command(Command::Interrupt { thread: running.clone() }, cx));
    let stopped = r.d.until(5000, cx, |cx| unloadable(pane, &running, cx)).await.is_some();
    let soon = sweep(pane, minutes(24), cx);
    let after = sweep(pane, minutes(25), cx);
    r.d.ok(
        "stopped, it leaves 5 minutes after it settled",
        stopped && soon.is_empty() && after.contains(&running),
        format!(
            "{soon:?} {after:?} stopped {stopped} {:?}",
            cx.update(|cx| pane.read(cx).hub().read(cx).service.engine().thread(&running).map(|t| (
                t.record.meta.status,
                t.approvals.len(),
                t.record.meta.queued.len(),
                t.background.len(),
                t.compacting,
                t.titling.is_some(),
                t.record.messages.len()
            )))
        ),
    );

    // ---- reopening loads it back; a shown chat never unloads ----
    pane.update(cx, |pane, cx| pane.open_thread(Some(id.clone()), cx));
    let back = r.d.until(5000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.messages.len() == first.messages.len())).await.is_some();
    r.d.frames(150, cx).await;
    let rows = cx.update(|cx| pane.read(cx).row_count());
    let draft = r.composer_text(pane, cx);
    r.d.ok(
        "reopening it loads it back with its messages and its unsent draft",
        back && rows >= first.messages.len() && draft == "half a thought about the beds",
        format!("{rows} rows, draft {draft:?}"),
    );
    let swept = sweep(pane, minutes(60), cx);
    let swept_again = sweep(pane, minutes(120), cx);
    r.d.ok(
        "a chat a pane shows stays in memory",
        !swept.contains(&id) && !swept_again.contains(&id) && loaded(pane, &id, cx),
        format!("{swept:?} {swept_again:?}"),
    );
    r.d.shot("unload-reopened", r.bounds(pane, cx), cx).await;
}
