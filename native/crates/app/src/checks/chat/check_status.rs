//! The chat's state at the end of the timeline (`NOTOLIBRA_CHAT_TEST=status`;
//! docs/native-chat.md, October 28, 2026; T3 Code's `ThreadNow`,
//! bd3287b64 and 7e713926c), against the fake Claude, in the docked pane
//! (about 400 px: the narrow case):
//!
//! - a background agent and a command running on after the reply: one line
//!   at the timeline's end, "Waiting on …", with the agent's newest progress;
//! - scrolled up, "Scroll to end" names what waits there;
//! - messages queued while a reply runs: dashed bubbles after it, three and
//!   "Show all 4 queued"; Send now steers the first into the reply;
//! - Stop hands the queue back to the composer; the line's Stop ends the
//!   work and the foot goes. Approvals and questions stay above the composer
//!   (`NOTOLIBRA_CHAT_TEST=1` checks them).

use crate::checks::chat::check::*;
#[allow(unused_imports)]
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;

fn foot(pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> bool {
    cx.update(|cx| pane.read(cx).foot_shown())
}

fn summary(pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> Option<String> {
    cx.update(|cx| pane.read(cx).foot_summary(cx))
}

fn work(pane: &Entity<ChatPane>, id: &str, cx: &mut AsyncApp) -> (usize, Option<String>) {
    cx.update(|cx| {
        let hub = pane.read(cx).hub().read(cx);
        let Some(state) = hub.service.engine().thread(id) else { return (0, None) };
        let progress = state.record.meta.subagents.iter().find(|a| a.background && a.status.active()).and_then(|a| a.progress.clone());
        (crate::chat::pane::pending_count(state), progress)
    })
}

pub async fn status_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    // These steps queue with Enter (Settings → Chat, "While a reply runs, send": Queue; the default steers).
    let _ = cx.update(|cx| crate::appearance::save("chatFollowUp", note_model::settings::SettingValue::Id("queue"), cx));
    // SAFETY: before the session these steps start.
    unsafe {
        std::env::set_var("FAKE_CLAUDE_BACKGROUND_MS", "60000");
    }
    pane.update(cx, |pane, cx| {
        pane.open_thread(None, cx);
        pane.configure_for_test(
            SettingsPatch { provider: Some(ProviderId::Claude), model: Some(Some("claude-opus-5-5".into())), ..Default::default() },
            cx,
        );
    });
    r.d.frames(100, cx).await;
    r.send(pane, "Write it out SPEED=8000 WORDS=1500", cx).await;
    r.idle_with(pane, 1, 15000, cx).await;
    let before = cx.update(|cx| pane.read(cx).row_kinds());
    r.send(pane, "Survey the garden: AWAY AGENT and BACKGROUND", cx).await;
    let id = r.record(pane, cx).map(|t| t.meta.id).unwrap_or_default();
    let waiting =
        r.d.until(10000, cx, |cx| {
            r.record(pane, cx)
                .is_some_and(|t| !t.meta.status.busy() && t.messages.iter().filter(|m| m.role == Role::Assistant).count() >= 2)
                && work(pane, &id, cx).0 == 2
                && work(pane, &id, cx).1.is_some()
        })
        .await
        .is_some();
    r.d.frames(300, cx).await;
    let (count, progress) = work(pane, &id, cx);
    let line = summary(pane, cx);
    let rows = cx.update(|cx| pane.read(cx).row_kinds());
    r.d.ok(
        "a background agent and a command running on after the reply wait at the timeline's end, with the agent's newest progress",
        waiting
            && foot(pane, cx)
            && count == 2
            && progress.is_some()
            && line.as_deref().is_some_and(|l| l.starts_with("Waiting on"))
            && rows.len() > before.len(),
        format!("{count} {progress:?} {line:?} {rows:?}"),
    );
    r.d.shot("status-waiting", r.bounds(pane, cx), cx).await;

    // ---- scrolled up: Scroll to end names what waits there ----
    // A real wheel, as the reader scrolls up.
    let at = r.bounds(pane, cx).unwrap_or_default().center();
    for _ in 0..30 {
        let event = PlatformInput::ScrollWheel(ScrollWheelEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(120.))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        });
        r.d.with_window(cx, |window, cx| {
            window.dispatch_event(event, cx);
        });
        r.d.frames(16, cx).await;
    }
    let away = r.d.until(3000, cx, |cx| cx.update(|cx| !pane.read(cx).at_end())).await.is_some();
    r.d.frames(200, cx).await;
    r.d.ok("scrolled up, “Scroll to end · Waiting on …” names what waits at the end", away && line.is_some(), format!("{away} {line:?}"));
    r.d.shot("status-scroll", r.bounds(pane, cx), cx).await;
    pane.update(cx, |pane, cx| pane.scroll_to_end(cx));
    r.d.frames(200, cx).await;

    // ---- queued while a reply runs: dashed, after the reply ----
    r.send(pane, "SLOW", cx).await;
    r.d.until(5000, cx, |cx| {
        r.record(pane, cx).is_some_and(|t| t.meta.status.busy() && t.messages.iter().any(|m| m.text.contains(". . ")))
    })
    .await;
    for text in [
        "Make it short",
        "Then list the beds that need water this week, with the ones in shade first",
        "And the compost",
        "Last: the seeds to order",
    ] {
        r.send(pane, text, cx).await;
    }
    let queued = r.record(pane, cx).map(|t| t.meta.queued.len()).unwrap_or(0);
    let line = summary(pane, cx);
    r.d.ok(
        "four messages queued while a reply runs sit at the timeline's end, not on the composer",
        queued == 4 && foot(pane, cx) && line.as_deref().is_some_and(|l| l.ends_with("4 queued")),
        format!("{queued} {line:?}"),
    );
    r.d.shot("status-queue", r.bounds(pane, cx), cx).await;

    // ---- Send now steers the first into the reply ----
    let first = r.record(pane, cx).and_then(|t| t.meta.queued.first().map(|q| q.id.clone())).unwrap_or_default();
    pane.update(cx, |pane, cx| pane.steer_queued(&first, cx));
    let steered =
        r.d.until(8000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.messages.iter().any(|m| m.id == first && m.steer == Some(true))))
            .await
            .is_some();
    let left = r.record(pane, cx).map(|t| t.meta.queued.len()).unwrap_or(0);
    r.d.ok("Send now on the first steers it into the reply", steered && left == 3, format!("{steered} {left}"));

    // ---- Stop hands the queue back; the line's Stop ends the work ----
    pane.update(cx, |pane, cx| pane.stop(cx));
    let back =
        r.d.until(8000, cx, |cx| {
            r.record(pane, cx).is_some_and(|t| !t.meta.status.busy() && t.meta.queued.is_empty()) && !r.composer_text(pane, cx).is_empty()
        })
        .await
        .is_some();
    r.d.ok(
        "Stop puts the queue back in the composer; the work beside the chat still shows",
        back && foot(pane, cx),
        r.composer_text(pane, cx),
    );
    pane.update(cx, |pane, cx| pane.stop_background(cx));
    let gone = r.d.until(8000, cx, |cx| !foot(pane, cx)).await.is_some();
    r.d.ok("the line's Stop ends the work, and the foot goes", gone, format!("{:?}", work(pane, &id, cx)));
    r.d.shot("status-done", r.bounds(pane, cx), cx).await;
}
