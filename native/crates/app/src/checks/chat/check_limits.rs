//! Usage limits (`NOTOLIBRA_CHAT_TEST=limits`; `chat_model::limits`,
//! `chat_runtime::limits`, `pane/limits.rs`, `chat/limits.rs`), through real
//! key and mouse events with the fake Codex, which reports limits in
//! codex-cli 0.164.0's shapes: a near limit shows the gauge beside the meter
//! and its windows in the meter's popover; a turn stopped by a limit shows
//! "Usage limit reached" with its reset in place of the error; Resume at
//! reset and Snooze until reset (clicked) settle the chat and are stored; the
//! chat runtime then stops (as quitting does), the reset passes while it's
//! down, and when it starts again the chat wakes and sends "Continue where
//! you left off." by itself, its reply arriving.

use crate::checks::chat::check::*;
#[allow(unused_imports)]
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;

async fn click(r: &Run, at: Point<Pixels>, cx: &mut AsyncApp) {
    crate::checks::chat::check::keys::click(r, at, cx).await;
}

fn stop(pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> Option<chat_model::limits::UsageLimitStop> {
    cx.update(|cx| {
        let pane = pane.read(cx);
        pane.hub().read(cx).service.engine().limit_stop(pane.thread_id()?)
    })
}

fn level(pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> Option<chat_model::limits::Level> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as Millis).unwrap_or(0);
    cx.update(|cx| pane.read(cx).hub().read(cx).service.engine().limits(ProviderId::Codex).map(|l| l.level(now)))
}

async fn press(r: &Run, name: &str, cx: &mut AsyncApp) -> bool {
    crate::chat::pane::probe::forget_probes();
    r.d.frames(150, cx).await;
    match crate::chat::pane::probe::probed(name) {
        Some(at) => {
            click(r, at.center(), cx).await;
            true
        }
        None => false,
    }
}

pub async fn limit_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let pane2 = pane.clone();
    r.d.with_window(cx, |window, cx| pane2.update(cx, |pane, cx| pane.new_chat(window, cx)));
    r.d.frames(150, cx).await;
    // ---- nearing a limit ----
    r.send(pane, "LIMITWARN plan the beds", cx).await;
    r.idle_with(pane, 1, 8000, cx).await;
    crate::chat::pane::probe::forget_probes();
    r.d.frames(200, cx).await;
    let gauge = crate::chat::pane::probe::probed("chat-limit-indicator");
    r.d.ok(
        "a limit nearing (86% of the 5-hour window) shows the gauge beside the meter",
        gauge.is_some() && level(pane, cx) == Some(chat_model::limits::Level::Warning),
        format!("{gauge:?} {:?}", level(pane, cx)),
    );
    if let Some(gauge) = gauge {
        let modifiers = Modifiers::default();
        crate::checks::chat::check::mouse(
            r,
            PlatformInput::MouseMove(MouseMoveEvent { position: gauge.center(), pressed_button: None, modifiers }),
            cx,
        );
        r.d.frames(900, cx).await;
        r.d.shot("limits-warning", r.bounds(pane, cx), cx).await;
        crate::checks::chat::check::mouse(
            r,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: point(gauge.left() - px(200.), gauge.top() - px(200.)),
                pressed_button: None,
                modifiers,
            }),
            cx,
        );
    }
    pane.update(cx, |pane, cx| pane.toggle_meter(cx));
    r.d.frames(300, cx).await;
    r.d.shot("limits-meter", r.bounds(pane, cx), cx).await;
    pane.update(cx, |pane, cx| pane.toggle_meter(cx));

    // ---- a limit stops the turn ----
    let title = r.record(pane, cx).map(|t| t.meta.title).unwrap_or_default();
    r.send(pane, "LIMITHIT=14 and the paths", cx).await;
    let stopped =
        r.d.until(8000, cx, |cx| stop(pane, cx).is_some() && r.record(pane, cx).is_some_and(|t| !t.meta.status.busy())).await.is_some();
    let first = stop(pane, cx);
    let shown = cx.update(|cx| pane.read(cx).limit_banner_for_test(cx));
    r.d.ok(
        "a turn stopped by a limit shows Usage limit reached, with its reset, instead of the error",
        stopped && first.as_ref().is_some_and(|s| s.schedulable()) && shown && level(pane, cx) == Some(chat_model::limits::Level::Reached),
        format!("{first:?} banner {shown}"),
    );
    r.d.shot("limits-banner", r.bounds(pane, cx), cx).await;

    // ---- Resume at reset, Snooze until reset ----
    let resumed = press(r, "chat-limit-resume", cx).await;
    r.d.frames(150, cx).await;
    let snoozed = press(r, "chat-limit-snooze", cx).await;
    r.d.frames(200, cx).await;
    let armed = stop(pane, cx);
    let (_, active, settled, _) = cx.update(|cx| pane.read(cx).chat_list_for_test(cx));
    r.d.ok(
        "Resume at reset and Snooze until reset, clicked, schedule the resume and settle the chat until then",
        resumed && snoozed && armed.as_ref().is_some_and(|s| s.resume && s.snooze) && settled.contains(&title) && !active.contains(&title),
        format!("{armed:?} settled {settled:?}"),
    );
    r.d.shot("limits-armed", r.bounds(pane, cx), cx).await;

    // ---- the runtime stops; the reset passes; it starts again ----
    let Some(chat) = cx.update(|cx| pane.read(cx).thread_id().map(str::to_owned)) else { return };
    let Some(pane_id) = r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.chat_view(id).is_some_and(|v| v == *pane))) else {
        return;
    };
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    hub.update(cx, |hub, _| {
        hub.service.shutdown();
        // As quitting does: nothing of this runtime acts again.
        hub._limits = Task::ready(());
    });
    cx.update(|cx| crate::chat::forget_hub_for_test(&r.vault, cx));
    drop(hub);
    let stored = cx.update(|_| {
        chat_store::ThreadStore::open(&crate::chat::store_root(), r.vault.to_string_lossy().trim_end_matches('/')).ok().map(|s| s.indexed())
    });
    let kept = stored.as_ref().and_then(|list| list.iter().find(|s| s.id == chat).and_then(|s| s.usage_limit.clone()));
    r.d.ok("the schedule is stored with the chat", kept.as_ref().is_some_and(|k| k.resume && k.snooze), format!("{kept:?}"));
    let resets = kept.and_then(|k| k.resets_at).unwrap_or(0);
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as Millis).unwrap_or(0);
    while now() <= resets + 500 {
        r.d.wait(200, cx).await;
    }
    let started = Instant::now();
    r.d.act(cx, |ws, window, cx| ws.reload_pane_for_test(&pane_id, window, cx));
    let Some(pane) = r.d.read(cx, |ws, _| ws.chat_view(&pane_id)) else {
        r.d.ok("the chat pane comes back", false, "no pane");
        return;
    };
    let pane = &pane;
    let resumed =
        r.d.until(15_000, cx, |cx| {
            r.record(pane, cx).is_some_and(|t| {
                t.messages.iter().any(|m| m.role == Role::User && m.text == chat_model::limits::RESUME_TEXT)
                    && !t.meta.status.busy()
                    && t.messages.last().is_some_and(|m| m.role == Role::Assistant)
            })
        })
        .await
        .is_some();
    let record = r.record(pane, cx);
    let (_, active, _, _) = cx.update(|cx| pane.read(cx).chat_list_for_test(cx));
    r.d.ok(
        "started again after the reset, the chat wakes and sends Continue where you left off. by itself",
        resumed && record.as_ref().is_some_and(|t| t.meta.usage_limit().is_none()) && active.contains(&title),
        format!(
            "{:.0} ms after the restart; {:?}",
            started.elapsed().as_secs_f64() * 1000.,
            record.as_ref().map(|t| t
                .messages
                .iter()
                .rev()
                .take(2)
                .map(|m| m.text.chars().take(60).collect::<String>())
                .collect::<Vec<_>>())
        ),
    );
    r.d.shot("limits-resumed", r.bounds(pane, cx), cx).await;
}
