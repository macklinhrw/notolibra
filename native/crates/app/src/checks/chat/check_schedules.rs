//! Scheduled chats (`NOTOLIBRA_CHAT_TEST=schedules`; docs/native-chat.md,
//! October 28, 2026), with the fake Codex and later times handed to the
//! hub's clock instead of waiting:
//!
//! - the chat list's clock opens Scheduled chats; New schedule's form
//!   (Name typed for real) makes an interval schedule into new chats and a
//!   time-of-day one into this chat;
//! - due, the interval run makes a chat marked as scheduled, titled by the
//!   schedule, whose reply is told (the chat isn't on screen); T3's catch-up:
//!   an interval hours late runs once, a time of day two hours late is
//!   skipped; Run now from the list sends into this chat;
//! - a provider at its usage limit defers the run to the reset;
//! - the agent's schedule_chat and manage_schedules make and list them, and
//!   can't touch a schedule broader than its chat; the details card lists
//!   this chat's schedules.
//!
//! Pictures: `native-chat-schedules-<list|form|details|deferred>.png`,
//! `native-chat-window-schedules-<list|form|deferred>.png`.

use crate::chat::schedules_dialog::{self, SchedulesDialog};
use crate::checks::chat::check::*;
#[allow(unused_imports)]
use chat_model::Role;
use chat_model::schedules::{RunStatus, Schedule, ScheduleTarget};
#[allow(unused_imports)]
use gpui_kit::*;

const MIN: Millis = 60_000;

fn now() -> Millis {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as Millis).unwrap_or(0)
}

fn schedules(pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> Vec<Schedule> {
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    hub.update(cx, |hub, _| hub.service.schedules())
}

fn by_title(pane: &Entity<ChatPane>, title: &str, cx: &mut AsyncApp) -> Option<Schedule> {
    schedules(pane, cx).into_iter().find(|s| s.title == title)
}

fn sweep(pane: &Entity<ChatPane>, at: Millis, cx: &mut AsyncApp) -> Option<Millis> {
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    hub.update(cx, |hub, cx| hub.sweep_schedules(at, cx))
}

async fn press(r: &Run, name: &str, cx: &mut AsyncApp) -> bool {
    crate::chat::pane::probe::forget_probes();
    // A dialog draws again only when it changes: nudge it so its controls report where they are.
    if let Some(view) = schedules_dialog::current() {
        view.update(cx, |_, cx| cx.notify());
    }
    r.d.frames(200, cx).await;
    match crate::chat::pane::probe::probed(name) {
        Some(at) => {
            crate::checks::chat::check::keys::click(r, at.center(), cx).await;
            true
        }
        None => false,
    }
}

fn dialog() -> Option<Entity<SchedulesDialog>> {
    schedules_dialog::current()
}

async fn new_schedule(r: &Run, title: &str, prompt: &str, at: &str, every: &str, interval: bool, in_chat: bool, cx: &mut AsyncApp) -> bool {
    if !press(r, "chat-schedule-new", cx).await {
        return false;
    }
    let Some(view) = dialog() else { return false };
    // The title field has focus: typed for real.
    r.d.type_text(title);
    r.d.frames(100, cx).await;
    let v = view.clone();
    r.d.with_window(cx, |window, cx| {
        v.update(cx, |d, cx| {
            d.fill_for_test(prompt, at, every, window, cx);
            d.set_form_for_test(interval, Vec::new(), in_chat, cx);
        })
    });
    r.d.frames(150, cx).await;
    true
}

pub async fn schedule_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let pane2 = pane.clone();
    r.d.with_window(cx, |window, cx| pane2.update(cx, |pane, cx| pane.new_chat(window, cx)));
    r.d.frames(150, cx).await;
    r.send(pane, "Hello garden", cx).await;
    r.idle_with(pane, 1, 8000, cx).await;
    let Some(here) = r.record(pane, cx) else {
        r.d.ok("a chat to schedule into", false, "no chat");
        return;
    };
    let here_id = here.meta.id.clone();

    // ---- the list's clock opens Scheduled chats; the form makes two ----
    if !cx.update(|cx| pane.read(cx).chat_list_shown()) {
        pane.update(cx, |pane, cx| pane.toggle_chat_list(cx));
    }
    r.d.frames(300, cx).await;
    let opened = press(r, "chat-list-schedules", cx).await && dialog().is_some();
    r.d.ok("the chat list's clock opens Scheduled chats", opened, "");
    if !opened {
        return;
    }
    let made = new_schedule(r, "Morning ideas", "List three ideas for the garden", "09:00", "30", true, false, cx).await;
    r.d.shot("schedules-form", None, cx).await;
    let saved = press(r, "chat-schedule-save", cx).await;
    let every = by_title(pane, "Morning ideas", cx);
    r.d.ok(
        "New schedule saves an interval into new chats, with the new-chat model and permissions",
        made && saved
            && every.as_ref().is_some_and(|s| {
                s.target == ScheduleTarget::NewChat
                    && s.kind.describe() == "Every 30 minutes"
                    && s.prompt == "List three ideas for the garden"
                    && s.enabled
                    && s.next_run_at.is_some_and(|n| n > now() + 29 * MIN)
            }),
        format!("{every:?}"),
    );
    new_schedule(r, "Evening review", "Review the day's notes", "21:30", "60", false, true, cx).await;
    press(r, "chat-schedule-save", cx).await;
    let daily = by_title(pane, "Evening review", cx);
    r.d.ok(
        "…and a time of day into this chat",
        daily.as_ref().is_some_and(|s| s.target == ScheduleTarget::Chat { id: here_id.clone() } && s.kind.describe() == "Daily at 21:30"),
        format!("{daily:?}"),
    );
    r.d.shot("schedules-list", None, cx).await;
    let (Some(every), Some(daily)) = (every, daily) else { return };

    // ---- due: a new chat, marked, and its reply told ----
    let organize = cx.update(|cx| crate::organize::Organize::get(cx));
    let recorder = cx.update(|cx| organize.read(cx).recorder.clone());
    let before = recorder.as_ref().map(|r| r.posted.lock().unwrap().len()).unwrap_or(0);
    let due = every.next_run_at.unwrap();
    sweep(pane, due - MIN, cx);
    let early = by_title(pane, "Morning ideas", cx).is_some_and(|s| s.run_count == 0);
    sweep(pane, due, cx);
    let ran = by_title(pane, "Morning ideas", cx).unwrap_or(every.clone());
    let chat = ran.last_chat.clone().unwrap_or_default();
    let replied =
        r.d.until(8000, cx, |cx| {
            cx.update(|cx| {
                pane.read(cx)
                    .hub()
                    .read(cx)
                    .service
                    .engine()
                    .thread(&chat)
                    .is_some_and(|t| !t.record.meta.status.busy() && t.record.messages.iter().any(|m| m.role == Role::Assistant))
            })
        })
        .await
        .is_some();
    let listed = cx.update(|cx| pane.read(cx).hub().read(cx).service.summaries().into_iter().find(|s| s.id == chat));
    r.d.ok(
        "due, it runs once in a new chat titled by the schedule and marked as scheduled",
        early
            && replied
            && ran.run_count == 1
            && ran.last_run_status == RunStatus::Succeeded
            && listed.as_ref().is_some_and(|s| {
                s.title == "Morning ideas" && s.origin.as_ref().and_then(|o| o.schedule.as_deref()) == Some("Morning ideas")
            }),
        format!("{ran:?} {listed:?}"),
    );
    let told =
        r.d.until(5000, cx, |_| {
            recorder.as_ref().is_some_and(|rec| {
                rec.posted.lock().unwrap().iter().skip(before).any(|p| p.id == format!("chat:{chat}") && p.title == "Reply finished")
            })
        })
        .await
        .is_some();
    r.d.ok("its reply is told, as any chat's (Settings → Chat's notifications)", told, "");
    // T3's catch-up.
    sweep(pane, due + 300 * MIN, cx);
    let late = by_title(pane, "Morning ideas", cx).unwrap();
    let skipped_at = daily.next_run_at.unwrap() + 120 * MIN;
    sweep(pane, skipped_at, cx);
    let missed = by_title(pane, "Evening review", cx).unwrap();
    r.d.ok(
        "catch-up (T3's): an interval hours late runs once; a time of day 2 hours late is skipped to its next",
        late.run_count == 2
            && late.next_run_at == Some(due + 330 * MIN)
            && missed.last_run_status == RunStatus::Missed
            && missed.run_count == 0
            && missed.next_run_at.is_some_and(|n| n > skipped_at),
        format!("{:?} {:?} / {:?}", late.run_count, late.next_run_at, missed.last_run_status),
    );
    // Run now from the list: into this chat.
    let ran_now = press(r, &format!("chat-schedule-run-{}", daily.id), cx).await;
    let arrived =
        r.d.until(8000, cx, |cx| {
            cx.update(|cx| {
                pane.read(cx)
                    .hub()
                    .read(cx)
                    .service
                    .engine()
                    .thread(&here_id)
                    .is_some_and(|t| t.record.messages.iter().any(|m| m.text == "Review the day's notes") && !t.record.meta.status.busy())
            })
        })
        .await
        .is_some();
    let marked = cx.update(|cx| {
        pane.read(cx)
            .hub()
            .read(cx)
            .service
            .summaries()
            .into_iter()
            .find(|s| s.id == here_id)
            .and_then(|s| s.origin)
            .and_then(|o| o.schedule)
    });
    r.d.ok(
        "Run now sends the prompt into its chat, which is then marked",
        ran_now && arrived && marked.as_deref() == Some("Evening review"),
        format!("{marked:?}"),
    );

    // ---- a provider at its limit defers the run ----
    r.d.with_window(cx, |window, cx| ::ui::close_dialog(window, cx));
    if cx.update(|cx| pane.read(cx).chat_list_shown()) {
        pane.update(cx, |pane, cx| pane.toggle_chat_list(cx));
    }
    r.d.frames(150, cx).await;
    r.send(pane, "LIMITHIT=600 one more", cx).await;
    let stopped =
        r.d.until(8000, cx, |cx| cx.update(|cx| pane.read(cx).hub().read(cx).service.engine().limit_stop(&here_id).is_some()))
            .await
            .is_some();
    let at = now();
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    let waited = hub.update(cx, |hub, _| hub.service.run_schedule(&daily.id, at, false).map(|(c, _)| c.is_none()).unwrap_or(false));
    let deferred = by_title(pane, "Evening review", cx).unwrap();
    let reset = cx.update(|cx| pane.read(cx).hub().read(cx).service.engine().limit_stop(&here_id)).and_then(|s| s.resets_at);
    r.d.ok(
        "a run whose provider is at its usage limit waits for the reset (the limits clock)",
        stopped
            && waited
            && deferred.last_run_status == RunStatus::Deferred
            && deferred.next_run_at == reset
            && reset.is_some_and(|r| r > at),
        format!("{:?} {:?} {reset:?}", deferred.last_run_status, deferred.next_run_at),
    );
    let pane2 = pane.clone();
    r.d.with_window(cx, |window, cx| pane2.update(cx, |pane, cx| pane.open_schedules(window, cx)));
    r.d.frames(300, cx).await;
    r.d.shot("schedules-deferred", None, cx).await;
    r.d.with_window(cx, |window, cx| ::ui::close_dialog(window, cx));
    r.d.frames(150, cx).await;

    // ---- the agent's tools ----
    let hub2 = hub.clone();
    hub2.update(cx, |hub, _| {
        let strict = Schedule {
            id: "strict".into(),
            title: "Full access job".into(),
            settings: ChatSettings { mode: RuntimeMode::FullAccess, ..every.settings.clone() },
            target: ScheduleTarget::NewChat,
            ..every.clone()
        };
        let _ = hub.service.save_schedule(strict, now());
    });
    r.send(pane, r#"TOOL schedule_chat {"prompt":"Water the plants","every_minutes":60,"title":"Plants"} TOOL manage_schedules {"action":"delete","schedule_id":"strict"} TOOL manage_schedules {}"#, cx).await;
    let here2 = here_id.clone();
    r.d.until(8000, cx, |cx| {
        let busy =
            cx.update(|cx| pane.read(cx).hub().read(cx).service.engine().thread(&here2).is_some_and(|t| t.record.meta.status.busy()));
        !busy && by_title(pane, "Plants", cx).is_some()
    })
    .await;
    let plants = by_title(pane, "Plants", cx);
    let strict = by_title(pane, "Full access job", cx);
    let log = std::fs::read_to_string(&r.log).unwrap_or_default();
    let refused = log.lines().any(|l| l.contains("tool-result") && l.contains("manage_schedules") && l.contains("broader than this chat"));
    let listed = log.lines().any(|l| l.contains("tool-result") && l.contains("manage_schedules") && l.contains("Plants (schedule_id"));
    r.d.ok(
        "schedule_chat makes one into this chat at its permissions; manage_schedules lists them and can't touch a broader one",
        plants.as_ref().is_some_and(|s| {
            s.target == ScheduleTarget::Chat { id: here_id.clone() }
                && s.created_by.chat.as_deref() == Some(here_id.as_str())
                && s.settings.mode == here.meta.settings.mode
        }) && strict.is_some()
            && refused
            && listed,
        format!("{plants:?} refused {refused} listed {listed}"),
    );
    // The dialog again, for a run once.
    if dialog().is_none() {
        let pane2 = pane.clone();
        r.d.with_window(cx, |window, cx| pane2.update(cx, |pane, cx| pane.open_schedules(window, cx)));
        r.d.frames(300, cx).await;
    }
    // Once, at a date and time (features audit P2 21): it runs then, and never again.
    let date = (chrono::Local::now() + chrono::Duration::days(2)).format("%Y-%m-%d").to_string();
    let had_dialog = dialog().is_some();
    let made_once = new_schedule(r, "Seed order", "Order the seeds", "08:15", "60", false, false, cx).await;
    if let Some(view) = dialog() {
        let date = date.clone();
        r.d.with_window(cx, |window, cx| view.update(cx, |d, cx| d.set_once_for_test(&date, window, cx)));
        r.d.frames(100, cx).await;
    }
    r.d.shot("schedules-once", None, cx).await;
    press(r, "chat-schedule-save", cx).await;
    let once = by_title(pane, "Seed order", cx);
    let at = chat_model::schedules::local_moment(&date, 8, 15);
    let ran_once = match (&once, at) {
        (Some(s), Some(at)) => {
            sweep(pane, at, cx);
            r.d.frames(100, cx).await;
            let after = by_title(pane, "Seed order", cx);
            sweep(pane, at + 2 * 86_400_000, cx);
            let later = by_title(pane, "Seed order", cx);
            s.next_run_at == Some(at)
                && after.as_ref().is_some_and(|a| a.run_count == 1 && a.next_run_at.is_none())
                && later.is_some_and(|l| l.run_count == 1)
        }
        _ => false,
    };
    r.d.ok(
        "…and once, at a date and time: it runs then, and never again",
        once.as_ref().is_some_and(|s| s.kind.describe().starts_with("Once on ")) && ran_once,
        format!("dialog {had_dialog} form {made_once}: {once:?}"),
    );
    if cx.update(|cx| pane.read(cx).chat_list_shown()) {
        pane.update(cx, |pane, cx| pane.toggle_chat_list(cx));
    }
    pane.update(cx, |pane, cx| {
        if !pane.details_open() {
            pane.toggle_details(cx);
        }
    });
    r.d.frames(300, cx).await;
    r.d.shot("schedules-details", r.bounds(pane, cx), cx).await;
    let _ = sweep(pane, now(), cx);
}
