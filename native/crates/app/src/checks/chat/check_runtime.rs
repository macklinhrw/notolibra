//! The chat runtime's wave of November 4, 2026 in the app
//! (`NOTOLIBRA_CHAT_TEST=runtime`; docs/native-chat.md), with the fake Codex,
//! through real keys and clicks:
//!
//! - `/goal` typed sets a goal: its line at the timeline's end, "/goal
//!   pause" pausing it, Resume (clicked) working again, Clear (clicked)
//!   removing it;
//! - Restart agent session from the palette's action and from the details
//!   card ending the chat's session;
//! - a picture Codex generated drawn from the chat's image folder;
//! - the Dock badge counting a chat waiting on an approval;
//! - Show chat usage (the palette's action) opening the Usage page;
//! - Settings → Chat's "When a chat needs me" at Sound: a reply finishing
//!   away chimes and posts no notification.

use crate::checks::chat::check::*;
#[allow(unused_imports)]
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;

/// Clicks a probed control. Rows of the timeline are drawn from cache once
/// laid out, so their probes are kept, not forgotten first.
async fn press(r: &Run, name: &str, cx: &mut AsyncApp) -> bool {
    r.d.frames(150, cx).await;
    match crate::chat::pane::probe::probed(name) {
        Some(at) => {
            crate::checks::chat::check::keys::click(r, at.center(), cx).await;
            true
        }
        None => false,
    }
}

fn goal(pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> Option<String> {
    cx.update(|cx| pane.read(cx).goal_line_for_test(cx))
}

fn session(pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> Option<u64> {
    cx.update(|cx| {
        let pane = pane.read(cx);
        pane.hub().read(cx).service.engine().session(pane.thread_id()?)
    })
}

pub async fn runtime_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    pane.update(cx, |pane, cx| {
        pane.open_thread(None, cx);
        pane.configure_for_test(
            SettingsPatch { provider: Some(ProviderId::Codex), model: Some(Some("fake-model".into())), ..Default::default() },
            cx,
        );
    });
    r.d.frames(100, cx).await;

    // ---- goals ----
    r.send(pane, "/goal all the links work", cx).await;
    let set =
        r.d.until(8000, cx, |cx| {
            goal(pane, cx).is_some_and(|g| g.starts_with("Goal set") && g.ends_with("all the links work"))
                && r.record(pane, cx).is_some_and(|t| !t.meta.status.busy())
        })
        .await
        .is_some();
    r.d.ok("/goal sets a goal, shown at the timeline's end", set, format!("{:?}", goal(pane, cx)));
    r.d.shot("goal", r.bounds(pane, cx), cx).await;
    r.send(pane, "/goal pause", cx).await;
    let paused = r.d.until(5000, cx, |cx| goal(pane, cx).is_some_and(|g| g.starts_with("Goal paused"))).await.is_some();
    r.d.ok("/goal pause pauses it", paused, format!("{:?}", goal(pane, cx)));
    let pressed = press(r, "chat-goal-resume", cx).await;
    let resumed = pressed
        && r.d
            .until(8000, cx, |cx| {
                goal(pane, cx).is_some_and(|g| g.starts_with("Goal set") || g.starts_with("Pursuing goal"))
                    && r.record(pane, cx).is_some_and(|t| !t.meta.status.busy())
            })
            .await
            .is_some();
    r.d.ok("Resume (clicked) works toward it again", resumed, format!("pressed {pressed}: {:?}", goal(pane, cx)));
    let cleared = press(r, "chat-goal-clear", cx).await && r.d.until(5000, cx, |cx| goal(pane, cx).is_none()).await.is_some();
    r.d.ok("Clear (clicked) removes it", cleared, format!("{:?}", goal(pane, cx)));

    // ---- restart agent session ----
    let before = session(pane, cx);
    r.focus(pane, cx);
    r.d.with_window(cx, |window, cx| window.dispatch_action(Box::new(crate::chat::pane::session::RestartSession), cx));
    r.d.frames(100, cx).await;
    let ended = before.is_some()
        && session(pane, cx).is_none()
        && r.record(pane, cx).is_some_and(|t| t.activities.iter().any(|a| a.title.contains("session was ended")));
    r.d.ok("Restart the agent's session (the palette's action) ends it", ended, format!("{before:?} → {:?}", session(pane, cx)));
    r.send(pane, "After the restart", cx).await;
    r.d.until(8000, cx, |cx| session(pane, cx).is_some() && r.record(pane, cx).is_some_and(|t| !t.meta.status.busy())).await;
    let again = session(pane, cx);
    pane.update(cx, |pane, cx| pane.toggle_details(cx));
    let clicked = press(r, "chat-details-restart-session", cx).await;
    r.d.frames(100, cx).await;
    r.d.ok(
        "…and from the details card",
        again.is_some() && clicked && session(pane, cx).is_none(),
        format!("{again:?} → {:?}", session(pane, cx)),
    );
    pane.update(cx, |pane, cx| pane.toggle_details(cx));

    // ---- a generated picture in the reply ----
    r.send(pane, "IMAGE GEN", cx).await;
    let shown =
        r.d.until(8000, cx, |cx| {
            let folder = cx.update(|cx| {
                let pane = pane.read(cx);
                pane.thread_id().map(|id| pane.hub().read(cx).service.store().images_dir(id))
            });
            r.record(pane, cx).is_some_and(|t| {
                t.messages
                    .iter()
                    .any(|m| m.id.contains("generated-image:") && folder.as_ref().is_some_and(|f| m.text.contains(&*f.to_string_lossy())))
            })
        })
        .await
        .is_some();
    r.d.frames(300, cx).await;
    r.d.ok("a picture Codex generated shows in the reply, from the chat's image folder", shown, String::new());
    r.d.shot("generated-image", r.bounds(pane, cx), cx).await;

    // ---- the Dock badge ----
    r.send(pane, "RUN COMMAND", cx).await;
    let counted = r.d.until(8000, cx, |_| app_core::dock::badge().as_deref() == Some("1")).await.is_some();
    r.d.ok("the Dock badge counts a chat waiting on an approval", counted, format!("{:?}", app_core::dock::badge()));
    if let Some(request) = r.approvals(pane, cx).first().map(|a| a.request_id.clone()) {
        let thread = cx.update(|cx| pane.read(cx).thread_id().map(str::to_owned)).unwrap_or_default();
        let hub = cx.update(|cx| pane.read(cx).hub().clone());
        hub.update(cx, |hub, cx| hub.command(Command::Respond { thread, request, decision: ApprovalDecision::Accept, answers: None }, cx));
    }
    let cleared = r.d.until(8000, cx, |_| app_core::dock::badge().is_none()).await.is_some();
    r.d.ok("…and clears once it is answered", cleared, format!("{:?}", app_core::dock::badge()));
    r.idle_with(pane, 1, 8000, cx).await;

    // ---- the Usage page ----
    r.focus(pane, cx);
    r.d.with_window(cx, |window, cx| window.dispatch_action(Box::new(crate::chat::pane::session::ShowUsage), cx));
    // The page itself has its own mode (`NOTOLIBRA_CHAT_TEST=usage`); here it opens from a chat.
    let opened = r.d.until(8000, cx, |cx| cx.update(|cx| crate::chat::usage_page::current(cx).is_some())).await.is_some();
    r.d.frames(60, cx).await;
    r.d.ok("Show usage opens the Usage page from a chat", opened, String::new());
    r.d.with_window(cx, |window, cx| ::ui::close_dialog(window, cx));
    r.d.frames(100, cx).await;

    // ---- "When a chat needs me": Sound ----
    let _ = cx.update(|cx| crate::appearance::save("chatNotifyMode", note_model::settings::SettingValue::Id("sound".into()), cx));
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    r.send(pane, "SLOW sound only", cx).await;
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.meta.status == ThreadStatus::Running)).await;
    let chat = cx.update(|cx| pane.read(cx).thread_id().map(str::to_owned)).unwrap_or_default();
    let organize = cx.update(|cx| crate::organize::Organize::get(cx));
    let recorder = cx.update(|cx| organize.read(cx).recorder.clone());
    let (posted_before, chimes_before) =
        recorder.as_ref().map(|rec| (rec.posted.lock().unwrap().len(), rec.chimes.lock().unwrap().len())).unwrap_or_default();
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    let chimed =
        r.d.until(15000, cx, |_| recorder.as_ref().is_some_and(|rec| rec.chimes.lock().unwrap().len() > chimes_before)).await.is_some();
    r.d.frames(200, cx).await;
    let posted: Vec<String> = recorder
        .as_ref()
        .map(|rec| {
            rec.posted
                .lock()
                .unwrap()
                .iter()
                .skip(posted_before)
                .filter(|p| p.id == format!("chat:{chat}"))
                .map(|p| p.title.clone())
                .collect()
        })
        .unwrap_or_default();
    r.d.ok("at Sound, a reply finishing away chimes and posts no notification", chimed && posted.is_empty(), format!("{posted:?}"));
    let _ = cx.update(|cx| crate::appearance::save("chatNotifyMode", note_model::settings::SettingValue::Id("both".into()), cx));
}
