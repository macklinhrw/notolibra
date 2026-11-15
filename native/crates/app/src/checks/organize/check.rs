//! The Organize applets' off-screen check (`NOTOLIBRA_CAPTURE=<dir/native.png>
//! NOTOLIBRA_ORGANIZE_TEST=1`, with `NOTOLIBRA_SUPPORT_DIR` a scratch
//! folder), in a hidden window on a scratch vault
//! (`/tmp/notolibra-organize-test-<pid>/Vault`, [`fixture`]). Notifications
//! and chimes go to the recorder (`sink::Recorder`), the clock moves by
//! `clock::advance_for_test`, and sync talks to a stand-in hub on
//! 127.0.0.1, never the Macklin Life server.
//!
//! It opens each applet from a new tab's launcher, then: Tasks' views,
//! quick add with natural dates, completion and its Undo, a routine's
//! completion in the ledger, the completion log; the Schedule's day, week
//! and month and moving a task on it; the Pomodoro's start, its once-a-second
//! dial, a finished focus session (notification, chime, log note, the
//! break waiting), the floating timer over a note; the Timer's countdown,
//! its alert and Dismiss, and the stopwatch; a due task's notification and
//! its click; Settings → Notifications, Tasks and Pomodoro; and a sync
//! round trip. Pictures go beside the capture path
//! (`native-organize-<state>.png`), to compare with
//! `archive/electron/scripts/native-editor/capture-electron-organize.mjs`'s.

use crate::capture::mac::MouseKind;
use crate::checks::code::check::{Driver, stats};
use crate::organize::service::Organize;
use crate::organize::tasks::View;
use crate::organize::{OrganizeView, clock};
use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use organize::format::add_days;
use serde_json::{Value, json};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-organize-test-{}", std::process::id()))
}

/// The vault's notes for a day `today` (the Electron capture writes the same).
pub fn fixture(today: &str) -> Vec<(String, String)> {
    let d = |n: i64| add_days(today, n);
    vec![
        (
            ".second-brain/settings.md".into(),
            "---\ntheme: second-brain\nsystemNotifications: true\ntaskNotifications: true\nnotificationSound: true\n---\n".into(),
        ),
        (
            "Tasks/Inbox.md".into(),
            format!(
                "- [ ] Call the bank 📅 {} ⏰ 09:30 ⏱ 30m ⏫\n- [ ] Buy milk #errand\n- [ ] Read [[Reading list]] 📅 {}\n- [ ] Renew passport 📅 {} 🔺\n- [ ] Book flights 📅 {} ⏰ 18:00 ⏱ 1h\n",
                d(0),
                d(1),
                d(-2),
                d(4)
            ),
        ),
        (
            "Tasks/Home.md".into(),
            format!(
                "- [ ] Water the plants ⏰ 08:00 ⏱ 15m 🔁 every day 📅 {}\n- [ ] Fix the shelf 📅 {}\n\n## Garden\n\n- [ ] Plant tulips 📅 {} ⏰ 14:00 ⏱ 1h 🔼\n\t- [ ] Buy bulbs\n- [x] Rake leaves ✅ {}\n",
                d(0),
                d(3),
                d(0),
                d(0)
            ),
        ),
        (
            "Tasks/Work/Launch.md".into(),
            format!("- [ ] Draft announcement 📅 {} ⏰ 11:00 ⏱ 45m #writing\n- [ ] Review slides 📅 {} ⏰ 10:00 ⏱ 1h\n", d(0), d(1)),
        ),
        ("Reading list.md".into(), "# Reading list\n".into()),
        ("Welcome.md".into(), "# Welcome\n\nA note to switch to.\n".into()),
        (
            format!("Pomodoro/{} Pomodoro.md", d(-1)),
            format!(
                "{}\n\n- 🍅 09:00–09:25 Draft announcement\n- 🍅 09:30–09:55 Draft announcement\n- 🍅 14:00–14:25\n",
                organize::pomodoro::pomodoro_note_title(&d(-1))
            ),
        ),
        (
            format!("Pomodoro/{} Pomodoro.md", d(-3)),
            format!("{}\n\n- 🍅 10:00–10:50 Review slides ⏱ 50m\n", organize::pomodoro::pomodoro_note_title(&d(-3))),
        ),
        (
            format!("Pomodoro/{} Pomodoro.md", d(0)),
            format!("{}\n\n- 🍅 08:30–08:55 Call the bank\n", organize::pomodoro::pomodoro_note_title(&d(0))),
        ),
    ]
}

pub fn scratch_vault() -> PathBuf {
    let vault = scratch_dir().join("Vault");
    let _ = std::fs::remove_dir_all(&vault);
    for (path, content) in fixture(&clock::today()) {
        let file = vault.join(path);
        let _ = std::fs::create_dir_all(file.parent().unwrap());
        let _ = std::fs::write(file, content);
    }
    vault
}

fn read(vault: &Path, path: &str) -> String {
    std::fs::read_to_string(vault.join(path)).unwrap_or_default()
}

fn organize(cx: &mut AsyncApp) -> Entity<Organize> {
    cx.update(|cx| Organize::current(cx).expect("organize"))
}

fn posted(cx: &mut AsyncApp) -> Vec<String> {
    let o = organize(cx);
    cx.update(|cx| {
        o.read(cx)
            .recorder
            .as_ref()
            .map(|r| r.posted.lock().unwrap().iter().map(|p| format!("{} — {}", p.title, p.body)).collect())
            .unwrap_or_default()
    })
}

fn chimes(cx: &mut AsyncApp) -> usize {
    let o = organize(cx);
    cx.update(|cx| o.read(cx).recorder.as_ref().map_or(0, |r| r.chimes.lock().unwrap().len()))
}

/// Moves the clock and wakes the scheduler.
async fn advance(d: &Driver, ms: i64, cx: &mut AsyncApp) {
    clock::advance_for_test(ms);
    let o = organize(cx);
    cx.update(|cx| o.read(cx).poke_for_test());
    d.frames(400, cx).await;
}

/// Opens an applet from a new tab's launcher, by typing its name.
async fn from_launcher(d: &mut Driver, name: &str, kind: &str, cx: &mut AsyncApp) -> Option<(String, OrganizeView)> {
    d.act(cx, |ws, window, cx| {
        ws.open_launcher_tab(None, window, cx);
    });
    d.frames(200, cx).await;
    d.type_text(name);
    d.frames(150, cx).await;
    d.key(36, "\r", 0);
    let opened = d
        .until(3000, cx, |cx| {
            let (id, k, _) = d.active(cx);
            k == kind && d.read(cx, |ws, _| ws.organize_view(&id).is_some())
        })
        .await
        .is_some();
    let (id, _, _) = d.active(cx);
    let title = d.read(cx, |ws, _| ws.pane(&id).map(|p| p.title()).unwrap_or_default());
    d.ok(&format!("the launcher's {name} applet opens in its tab"), opened && title.eq_ignore_ascii_case(name), &title);
    d.frames(300, cx).await;
    d.read(cx, |ws, _| ws.organize_view(&id)).map(|view| (id, view))
}

fn pane_bounds() -> Option<Bounds<Pixels>> {
    // Maximized: the workspace right of the ribbon, under no header.
    Some(Bounds::new(point(px(crate::workspace::RIBBON), px(0.)), size(px(1400. - crate::workspace::RIBBON), px(900.))))
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(mut d) = Driver::new("organize", workspace, window, path, cx) else {
        log::error!("organize: no window");
        return;
    };
    let vault = d.read(cx, |ws, _| ws.vault().to_owned());
    let today = clock::today();
    d.frames(800, cx).await;
    let ready = d
        .until(5000, cx, |cx| {
            let o = organize(cx);
            cx.update(|cx| o.read(cx).index.ready && o.read(cx).index.tasks.len() >= 10)
        })
        .await
        .is_some();
    d.ok("the tasks folder is read", ready, "not ready");

    tasks(&mut d, &vault, &today, cx).await;
    schedule(&mut d, &vault, &today, cx).await;
    pomodoro(&mut d, &vault, &today, cx).await;
    timer(&mut d, cx).await;
    notifications(&mut d, &vault, cx).await;
    // Every scheduler pass above that notified or chimed (a focus session's
    // end with its log note, a timer, its repeated chimes, a due task) held
    // the UI thread briefly (Macklin, October 21, 2026: "when a
    // notification sounds/triggers, it seems to cause a bit of lag to my
    // typing, it should never interrupt").
    let costs = crate::organize::service::ALERT_COSTS.lock().unwrap().clone();
    let worst = costs.iter().copied().fold(0., f64::max);
    log::info!("organize: alert costs {costs:?}");
    d.ok(
        "a notification or chime holds the UI thread under 1 ms",
        costs.len() >= 4 && worst < 1.,
        format!("{} alerts, worst {worst:.2} ms: {costs:.2?}", costs.len()),
    );
    settings(&mut d, cx).await;
    sync(&mut d, &vault, cx).await;
    chat_tools(&mut d, &vault, &today, cx).await;
    today_blocks(&mut d, &vault, &today, cx).await;
    schedule_screens(&mut d, &vault, &today, cx).await;
    d.summary();
}

async fn tasks(d: &mut Driver, vault: &Path, today: &str, cx: &mut AsyncApp) {
    let Some((_, OrganizeView::Tasks(pane))) = from_launcher(d, "Tasks", "tasks", cx).await else { return };
    d.act(cx, |ws, window, cx| ws.maximize_active(true, window, cx));
    d.frames(300, cx).await;
    let rows =
        |pane: &Entity<crate::organize::tasks::TasksPane>, cx: &mut AsyncApp| cx.update(|cx| pane.update(cx, |p, cx| p.rows_for_test(cx)));
    let today_rows = rows(&pane, cx);
    log::info!("organize: Today {today_rows:?}");
    let has = |rows: &[String], text: &str| rows.iter().any(|r| r.contains(text));
    d.ok(
        "Today lists overdue and today's tasks, sub-tasks under theirs",
        has(&today_rows, "Renew passport")
            && has(&today_rows, "Call the bank")
            && has(&today_rows, "Water the plants")
            && has(&today_rows, "Plant tulips")
            && !has(&today_rows, "Review slides"),
        format!("{today_rows:?}"),
    );
    d.shot("tasks-today", pane_bounds(), cx).await;
    // Re-plan clicked twice: open, then closed, not opened again (`ui::press`).
    let replan = |cx: &mut AsyncApp| cx.update(|cx| pane.read(cx).replan_menu_for_test());
    let (button, _) = replan(cx);
    let click = |d: &Driver, cx: &mut AsyncApp| {
        let at = button.center();
        d.with_window(cx, |window, cx| {
            for input in [
                PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }),
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: at,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position: at,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                }),
            ] {
                window.dispatch_event(input, cx);
            }
        });
        d.draw();
    };
    click(d, cx);
    d.frames(150, cx).await;
    let opened = replan(cx).1;
    click(d, cx);
    d.frames(150, cx).await;
    let closed = !replan(cx).1;
    d.ok(
        "Re-plan clicked again closes its menu, not opening it again",
        button.size.width > px(0.) && opened && closed,
        format!("{button:?} opened {opened}, closed {closed}"),
    );
    for (view, name) in [(View::Inbox, "inbox"), (View::Upcoming, "upcoming"), (View::Project("Tasks/Home.md".into()), "project")] {
        let view2 = view.clone();
        cx.update(|cx| pane.update(cx, |p, cx| p.set_view_for_test(view2, cx)));
        d.frames(300, cx).await;
        let list = rows(&pane, cx);
        log::info!("organize: {name} {list:?}");
        let expected = match name {
            "inbox" => has(&list, "Buy milk") && !has(&list, "Plant tulips"),
            "upcoming" => has(&list, "Review slides") && has(&list, "Book flights"),
            _ => has(&list, "## Garden") && has(&list, "Buy bulbs"),
        };
        d.ok(&format!("the {name} view lists its tasks"), expected, format!("{list:?}"));
        d.shot(&format!("tasks-{name}"), pane_bounds(), cx).await;
    }

    // Quick add with natural dates and priority, in the Inbox.
    cx.update(|cx| pane.update(cx, |p, cx| p.set_view_for_test(View::Inbox, cx)));
    d.frames(200, cx).await;
    let composer = d.with_window(cx, |window, cx| pane.update(cx, |p, cx| p.open_composer_for_test(window, cx))).flatten();
    if let Some(composer) = composer {
        d.with_window(cx, |window, cx| composer.update(cx, |c, cx| c.set_text_for_test("Pay rent tomorrow 5pm p1 #bills", window, cx)));
        d.frames(200, cx).await;
        d.shot("tasks-quick-add", pane_bounds(), cx).await;
        d.with_window(cx, |window, cx| composer.update(cx, |c, cx| c.submit_for_test(window, cx)));
        d.frames(600, cx).await;
    }
    let inbox = read(vault, "Tasks/Inbox.md");
    let tomorrow = add_days(today, 1);
    d.ok(
        "quick add writes the task with its date, time, priority and label",
        inbox.lines().any(|l| {
            l.starts_with("- [ ] Pay rent")
                && l.contains("#bills")
                && l.contains(&format!("📅 {tomorrow}"))
                && l.contains("⏰ 17:00")
                && l.contains("🔺")
        }),
        &inbox,
    );

    // Completion, its Undo, and the completion log.
    let milk = cx.update(|cx| pane.read(cx).task_for_test("Buy milk", cx));
    if let Some(milk) = milk {
        cx.update(|cx| pane.update(cx, |p, cx| p.toggle(&milk, None, cx)));
        d.frames(700, cx).await;
    }
    let inbox = read(vault, "Tasks/Inbox.md");
    d.ok("completing a task checks it with its done date", inbox.contains(&format!("- [x] Buy milk #errand ✅ {today}")), &inbox);
    d.shot("tasks-completed-notice", pane_bounds(), cx).await;
    let log_path = organize::log::task_log_path("Tasks", today);
    let logged = d.until(3000, cx, |_| read(vault, &log_path).contains("Buy milk")).await.is_some();
    d.ok("the completion log lists it", logged, read(vault, &log_path));
    cx.update(|cx| pane.update(cx, |p, cx| p.undo_notice_for_test(cx)));
    d.frames(700, cx).await;
    let inbox = read(vault, "Tasks/Inbox.md");
    // (Every task has its 🆔 by now, as `useTaskIds` gives them.)
    d.ok("Undo reopens it", inbox.lines().any(|l| l.starts_with("- [ ] Buy milk #errand") && !l.contains('✅')), &inbox);
    let unlogged = d.until(3000, cx, |_| !read(vault, &log_path).contains("Buy milk")).await.is_some();
    d.ok("and takes it off the log", unlogged, read(vault, &log_path));

    // A routine's completion is the day's, in the ledger; the line stays open.
    let water = cx.update(|cx| pane.read(cx).task_for_test("Water the plants", cx));
    if let Some(water) = water {
        cx.update(|cx| pane.update(cx, |p, cx| p.toggle(&water, Some(today.to_owned()), cx)));
        d.frames(600, cx).await;
    }
    let home = read(vault, "Tasks/Home.md");
    let o = organize(cx);
    let done = cx.update(|cx| {
        o.read(cx).store.data.completions.values().any(|row| {
            row.get("task_id").and_then(Value::as_str).is_some_and(|id| home.contains(&format!("🆔 {id}")))
                && row.get("occurrence_date").and_then(Value::as_str) == Some(today)
        })
    });
    d.ok("a routine's completion goes to the ledger, the line stays open", home.contains("- [ ] Water the plants") && done, &home);
    let rows_now = rows(&pane, cx);
    log::info!("organize: after routine {rows_now:?}");
}

async fn schedule(d: &mut Driver, vault: &Path, today: &str, cx: &mut AsyncApp) {
    let Some((_, OrganizeView::Tasks(pane))) = from_launcher(d, "Schedule", "schedule", cx).await else { return };
    d.act(cx, |ws, window, cx| ws.maximize_active(true, window, cx));
    d.frames(400, cx).await;
    let calendar = cx.update(|cx| pane.read(cx).calendar.clone());
    let blocks = cx.update(|cx| calendar.update(cx, |c, cx| c.blocks_for_test(today, cx)));
    log::info!("organize: schedule blocks {blocks:?}");
    d.ok(
        "the day shows the timed tasks",
        blocks.iter().any(|(t, _)| t == "Call the bank") && blocks.iter().any(|(t, _)| t == "Plant tulips"),
        format!("{blocks:?}"),
    );
    let mode = |name: &str| {
        let mut state = serde_json::Map::new();
        state.insert("mode".into(), json!(name));
        state.insert("anchor".into(), json!(today));
        state
    };
    for name in ["day", "week", "month"] {
        let state = mode(name);
        cx.update(|cx| pane.update(cx, |p, cx| p.set_state(&state, cx)));
        d.frames(400, cx).await;
        let shown = cx.update(|cx| calendar.read(cx).mode_for_test().0.id());
        d.ok(&format!("the Schedule shows the {name}"), shown == name, shown);
        d.shot(&format!("schedule-{name}"), pane_bounds(), cx).await;
    }
    let state = mode("day");
    cx.update(|cx| pane.update(cx, |p, cx| p.set_state(&state, cx)));
    d.frames(200, cx).await;
    cx.update(|cx| calendar.update(cx, |c, cx| c.place_for_test("Draft announcement", today, Some("15:30"), cx)));
    d.frames(600, cx).await;
    let launch = read(vault, "Tasks/Work/Launch.md");
    d.ok("moving a task on the day retimes its line", launch.contains("Draft announcement") && launch.contains("⏰ 15:30"), &launch);
}

async fn pomodoro(d: &mut Driver, vault: &Path, today: &str, cx: &mut AsyncApp) {
    let Some((pane_id, OrganizeView::Pomodoro(pane))) = from_launcher(d, "Pomodoro", "pomodoro", cx).await else { return };
    d.act(cx, |ws, window, cx| ws.maximize_active(true, window, cx));
    d.frames(400, cx).await;
    d.shot("pomodoro-idle", pane_bounds(), cx).await;
    // Idle: nothing redraws.
    let before =
        crate::organize::pomodoro::PANE_DRAWS.load(Ordering::Relaxed) + crate::organize::pomodoro::DIAL_DRAWS.load(Ordering::Relaxed);
    d.frames(2000, cx).await;
    let idle = crate::organize::pomodoro::PANE_DRAWS.load(Ordering::Relaxed)
        + crate::organize::pomodoro::DIAL_DRAWS.load(Ordering::Relaxed)
        - before;
    d.ok("an idle Pomodoro doesn't redraw", idle == 0, format!("{idle} draws in 2 s"));
    cx.update(|cx| pane.update(cx, |p, cx| p.link_for_test("Draft announcement", cx)));
    d.frames(100, cx).await;
    // Space starts it.
    let focus = cx.update(|cx| pane.read(cx).focus_handle.clone());
    d.with_window(cx, |window, cx| window.focus(&focus, cx));
    d.key(49, " ", 0);
    d.frames(200, cx).await;
    let o = organize(cx);
    let running = cx.update(|cx| o.read(cx).pomodoro.status == organize::pomodoro::Status::Running);
    d.ok("Space starts the focus session", running, "not running");
    let dial = crate::organize::pomodoro::DIAL_DRAWS.load(Ordering::Relaxed);
    let pane_draws = crate::organize::pomodoro::PANE_DRAWS.load(Ordering::Relaxed);
    d.frames(3000, cx).await;
    let dial = crate::organize::pomodoro::DIAL_DRAWS.load(Ordering::Relaxed) - dial;
    let pane_draws = crate::organize::pomodoro::PANE_DRAWS.load(Ordering::Relaxed) - pane_draws;
    log::info!("organize: running 3 s: dial {dial} draws, pane {pane_draws}");
    // gpui redraws a view's ancestors with it, so the pane's tree (not its
    // data) is rebuilt with the dial.
    d.ok(
        "while running the dial redraws once a second",
        (2..=5).contains(&dial) && pane_draws <= dial,
        format!("dial {dial}, pane {pane_draws}"),
    );
    d.shot("pomodoro-running", pane_bounds(), cx).await;

    // The floating timer over a note.
    let welcome = vault.join("Welcome.md");
    d.act(cx, |ws, window, cx| {
        ws.open_note(&welcome, None, crate::host::LinkOptions { keep: true, ..Default::default() }, None, false, window, cx)
    });
    d.frames(500, cx).await;
    let shown = cx.update(|cx| crate::organize::widget::active(o.read(cx)));
    d.ok("the floating timer shows over other panes while a session runs", shown, "hidden");
    let widget_draws = crate::organize::widget::DRAWS.load(Ordering::Relaxed);
    d.frames(3000, cx).await;
    let widget_draws = crate::organize::widget::DRAWS.load(Ordering::Relaxed) - widget_draws;
    d.ok("it redraws about once a second", (2..=6).contains(&widget_draws), format!("{widget_draws} in 3 s"));
    d.shot("pomodoro-widget", Some(Bounds::new(point(px(900.), px(780.)), size(px(500.), px(120.)))), cx).await;
    widget_drag(d, cx).await;
    d.act(cx, |ws, window, cx| ws.activate(&pane_id, true, window, cx));
    d.frames(400, cx).await;
    let hidden = cx.update(|cx| !crate::organize::widget::active(o.read(cx)));
    d.ok("and steps aside while the Pomodoro is on screen", hidden, "still shown");

    // The session ends: a notification, the chime, the log, the break waits.
    let chimes_before = chimes(cx);
    advance(d, 25 * 60_000 + 500, cx).await;
    d.frames(600, cx).await;
    let notes = posted(cx);
    log::info!("organize: posted {notes:?}");
    let state = cx.update(|cx| o.read(cx).pomodoro.clone());
    d.ok(
        "a finished focus session notifies and chimes",
        notes.iter().any(|n| n.to_lowercase().contains("focus")) && chimes(cx) > chimes_before,
        format!("{notes:?}"),
    );
    d.ok(
        "the short break starts by itself",
        state.phase == organize::pomodoro::Phase::Short && state.status == organize::pomodoro::Status::Running,
        format!("{state:?}"),
    );
    let log_note = read(vault, &organize::pomodoro::pomodoro_note_path("Pomodoro", today));
    d.ok("the session is logged with its task", log_note.contains("Draft announcement") && log_note.matches("🍅").count() == 2, &log_note);
    // With Pause between sessions, the next focus waits for Start.
    let _ = cx.update(|cx| crate::appearance::save("pomodoroPauseBetween", note_model::settings::SettingValue::Bool(true), cx));
    d.frames(300, cx).await;
    advance(d, 5 * 60_000 + 500, cx).await;
    let state = cx.update(|cx| o.read(cx).pomodoro.clone());
    d.ok(
        "with Pause between sessions, the next focus waits for Start",
        state.phase == organize::pomodoro::Phase::Focus && state.waiting && state.status == organize::pomodoro::Status::Idle,
        format!("{state:?}"),
    );
    d.shot("pomodoro-waiting", pane_bounds(), cx).await;
    let _ = cx.update(|cx| crate::appearance::save("pomodoroPauseBetween", note_model::settings::SettingValue::Bool(false), cx));
    cx.update(|cx| pane.update(cx, |p, cx| p.reset(cx)));
    d.frames(200, cx).await;
}

async fn timer(d: &mut Driver, cx: &mut AsyncApp) {
    let Some((_, OrganizeView::Timer(pane))) = from_launcher(d, "Timer", "timer", cx).await else { return };
    d.act(cx, |ws, window, cx| ws.maximize_active(true, window, cx));
    d.frames(300, cx).await;
    d.shot("timer-empty", pane_bounds(), cx).await;
    d.with_window(cx, |window, cx| pane.update(cx, |p, cx| p.start_for_test("nonsense", window, cx)));
    d.frames(200, cx).await;
    let error = cx.update(|cx| pane.read(cx).error_for_test());
    d.ok(
        "an unreadable length explains itself",
        error.as_deref() == Some("Type a length such as 5, 5m, 1:30, 90s or 1h 20m."),
        format!("{error:?}"),
    );
    d.with_window(cx, |window, cx| pane.update(cx, |p, cx| p.start_for_test("1:30 tea", window, cx)));
    d.with_window(cx, |window, cx| pane.update(cx, |p, cx| p.start_for_test("25 laundry", window, cx)));
    d.frames(1200, cx).await;
    let o = organize(cx);
    let timers = cx.update(|cx| o.read(cx).timers.iter().map(|t| organize::timer::timer_name(t)).collect::<Vec<_>>());
    d.ok(
        "typed timers start, newest first",
        timers.first().is_some_and(|n| n.contains("laundry")) && timers.iter().any(|n| n.contains("tea")),
        format!("{timers:?}"),
    );
    d.shot("timer-running", pane_bounds(), cx).await;
    let before = posted(cx).len();
    advance(d, 91_000, cx).await;
    d.frames(600, cx).await;
    let notes = posted(cx);
    d.ok(
        "a finished timer notifies",
        notes.len() > before && notes.iter().any(|n| n.contains("tea") && n.contains("time’s up")),
        format!("{notes:?}"),
    );
    let ringing = cx.update(|cx| organize::timer::ringing(&o.read(cx).timers, clock::now_ms()).len());
    d.ok("and rings until dismissed", ringing == 1, format!("{ringing}"));
    let chimes_before = chimes(cx);
    advance(d, 4_100, cx).await;
    d.ok("the chime repeats every four seconds while it rings", chimes(cx) > chimes_before, format!("{}", chimes(cx)));
    d.shot("timer-alert", pane_bounds(), cx).await;
    cx.update(|cx| pane.update(cx, |p, cx| p.dismiss_for_test(cx)));
    d.frames(300, cx).await;
    let ringing = cx.update(|cx| organize::timer::ringing(&o.read(cx).timers, clock::now_ms()).len());
    d.ok("Dismiss silences it", ringing == 0, format!("{ringing}"));

    // The stopwatch.
    cx.update(|cx| pane.update(cx, |p, cx| p.set_mode_for_test(true, cx)));
    cx.update(|cx| pane.update(cx, |p, cx| p.toggle_watch_for_test(cx)));
    d.frames(600, cx).await;
    cx.update(|cx| pane.update(cx, |p, cx| p.lap_for_test(cx)));
    d.frames(400, cx).await;
    cx.update(|cx| pane.update(cx, |p, cx| p.lap_for_test(cx)));
    d.frames(300, cx).await;
    let watch = cx.update(|cx| o.read(cx).stopwatch.clone());
    d.ok(
        "the stopwatch runs and records laps",
        watch.status == organize::timer::WatchStatus::Running && watch.laps.len() == 2,
        format!("{watch:?}"),
    );
    d.shot("stopwatch", pane_bounds(), cx).await;
    cx.update(|cx| pane.update(cx, |p, cx| p.toggle_watch_for_test(cx)));
    d.frames(100, cx).await;
}

async fn notifications(d: &mut Driver, vault: &Path, cx: &mut AsyncApp) {
    // A task due in two minutes, written to the inbox.
    let at = clock::now_ms() + 2 * 60_000;
    let zone = clock::zone();
    let (day, time) = (organize::time::local_day(at, zone), organize::time::local_hm(at, zone));
    let inbox = read(vault, "Tasks/Inbox.md");
    let _ = std::fs::write(vault.join("Tasks/Inbox.md"), format!("{inbox}- [ ] Take out the bins 📅 {day} ⏰ {time}\n"));
    let o = organize(cx);
    let seen = d
        .until(5000, cx, |cx| cx.update(|cx| o.read(cx).index.tasks.iter().any(|t| t.title.contains("Take out the bins"))))
        .await
        .is_some();
    d.ok("a task written to its note is read", seen, "not read");
    // Only this task counts: the fixture's own timed tasks (Plant tulips at
    // 14:00) can come due meanwhile when the run starts shortly before.
    let before = posted(cx).len();
    advance(d, 60_000, cx).await;
    let early = !posted(cx).iter().skip(before).any(|n| n.contains("Take out the bins"));
    advance(d, 70_000, cx).await;
    let notes = posted(cx);
    d.ok(
        "a due task notifies at its time, not before",
        early && notes.iter().skip(before).any(|n| n.contains("Take out the bins")),
        format!("{notes:?}"),
    );
    let id = cx.update(|cx| {
        o.read(cx)
            .recorder
            .as_ref()
            .and_then(|r| r.posted.lock().unwrap().iter().rev().find(|p| p.title.contains("Take out the bins")).map(|p| p.id.clone()))
    });
    if let Some(id) = id {
        cx.update(|cx| o.update(cx, |o, cx| o.click_for_test(&id, cx)));
        d.frames(600, cx).await;
        let (_, kind, resource) = d.active(cx);
        d.ok("clicking it shows its note", kind == "note" && resource.as_deref() == Some("Tasks/Inbox.md"), format!("{kind} {resource:?}"));
    }
}

async fn settings(d: &mut Driver, cx: &mut AsyncApp) {
    use crate::settings_dialog::Category;
    for (category, name) in [(Category::Notifications, "notifications"), (Category::Tasks, "tasks"), (Category::Pomodoro, "pomodoro")] {
        cx.update(|cx| crate::settings_dialog::open_at(category, cx));
        d.frames(800, cx).await;
        let open = d.with_window(cx, |window, cx| crate::settings_dialog::dialog_in(window, cx).map(|d| d.read(cx).category())).flatten();
        d.ok(&format!("Settings opens at {}", category.label()), open == Some(category), format!("{open:?}"));
        d.shot(&format!("settings-{name}"), Some(Bounds::new(point(px(0.), px(0.)), size(px(1400.), px(900.)))), cx).await;
        d.with_window(cx, crate::settings_dialog::close_for_test);
        d.frames(150, cx).await;
    }
}

/// A stand-in for the Macklin Life hub: `/sync/push` appends to its log,
/// `/sync/pull` returns the log after a cursor (docs/tasks-sync-contract.md).
#[derive(Default)]
struct Hub {
    log: Vec<Value>,
    authorizations: Vec<String>,
}

fn serve(hub: Arc<Mutex<Hub>>) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request = String::new();
            if reader.read_line(&mut request).is_err() {
                continue;
            }
            let (mut length, mut authorization) = (0, String::new());
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                let lower = line.to_lowercase();
                if let Some(value) = lower.strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap_or(0);
                }
                if lower.starts_with("authorization:") {
                    authorization = line["authorization:".len()..].trim().to_owned();
                }
            }
            let mut body = vec![0; length];
            let _ = reader.read_exact(&mut body);
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let mut hub = hub.lock().unwrap();
            hub.authorizations.push(authorization.clone());
            let (status, answer) = if authorization != "Bearer check-token" {
                (401, json!({ "error": "unauthorized" }))
            } else if request.contains("/sync/push") {
                let changes = body["changes"].as_array().cloned().unwrap_or_default();
                let through = changes.last().and_then(|c| c["sequence"].as_i64()).unwrap_or(0);
                for change in &changes {
                    let mut entry = change.clone();
                    entry["sequence"] = json!(hub.log.len() + 1);
                    hub.log.push(entry);
                }
                (200, json!({ "acknowledgedThrough": through }))
            } else {
                let cursor = body["cursor"].as_str().and_then(|c| c.parse::<usize>().ok()).unwrap_or(0);
                let changes: Vec<Value> = hub.log.iter().skip(cursor).cloned().collect();
                (200, json!({ "cursor": hub.log.len().to_string(), "changes": changes, "hasMore": false }))
            };
            let text = answer.to_string();
            let mut stream = stream;
            let _ = write!(
                stream,
                "HTTP/1.1 {status} OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
                text.len()
            );
        }
    });
    format!("http://127.0.0.1:{}", address.port())
}

async fn sync(d: &mut Driver, vault: &Path, cx: &mut AsyncApp) {
    use note_model::settings::SettingValue;
    let hub = Arc::new(Mutex::new(Hub::default()));
    let url = serve(hub.clone());
    let o = organize(cx);
    let off = cx.update(|cx| o.read(cx).sync.state == crate::organize::service::SyncState::Off);
    d.ok("sync is off by default", off, "on");
    let saved = cx.update(|cx| {
        crate::appearance::save("tasksSyncUrl", SettingValue::Text(url.clone()), cx)?;
        o.update(cx, |o, cx| o.set_token(Some("check-token"), cx))?;
        crate::appearance::save("tasksSync", SettingValue::Bool(true), cx)
    });
    d.ok("the address, token and toggle save", saved.is_ok(), format!("{saved:?}"));
    let synced = d
        .until(15_000, cx, |cx| {
            cx.update(|cx| o.read(cx).sync.last_sync.is_some() && o.read(cx).sync.state == crate::organize::service::SyncState::Idle)
        })
        .await
        .is_some();
    let sent = hub.lock().unwrap().log.len();
    let status = cx.update(|cx| o.read(cx).sync.clone());
    d.ok("turning sync on pushes the vault's tasks to the hub", synced && sent >= 10, format!("{sent} changes, {status:?}"));
    d.ok("with the bearer token", hub.lock().unwrap().authorizations.iter().all(|a| a == "Bearer check-token"), "other");
    // The phone adds a task to Home.
    {
        let mut hub = hub.lock().unwrap();
        let at = organize::time::iso(clock::now_ms());
        let mut row = organize::rows::row([
            ("id", json!("stretch")),
            ("title", json!("Stretch")),
            ("notes", Value::Null),
            ("project", json!("Home")),
            ("section", Value::Null),
            ("parent_id", Value::Null),
            ("labels", json!([])),
            ("priority", json!(4)),
            ("date", Value::Null),
            ("time", Value::Null),
            ("duration", Value::Null),
            ("recurrence", Value::Null),
            ("starts_on", Value::Null),
            ("ends_on", Value::Null),
            ("completed_at", Value::Null),
            ("position", json!(9)),
            ("created_at", json!(at.clone())),
            ("deleted_at", Value::Null),
        ]);
        row = organize::rows::stamp_row(None, row, &at);
        let sequence = hub.log.len() as i64 + 1;
        hub.log.push(json!({ "sequence": sequence, "entityType": "task", "entityId": "stretch", "operation": "upsert", "payload": row, "createdAt": at }));
    }
    cx.update(|cx| o.update(cx, |o, cx| o.sync_now(cx)));
    let written = d.until(15_000, cx, |_| read(vault, "Tasks/Home.md").contains("Stretch")).await.is_some();
    d.ok("a task from Macklin Life is written to its note", written, read(vault, "Tasks/Home.md"));
    let _ = cx.update(|cx| crate::appearance::save("tasksSync", SettingValue::Bool(false), cx));
    d.frames(300, cx).await;
}

/// Drags the floating timer with window events: its grab offset, the cost of
/// each move, a release the window never sees, a click that doesn't move,
/// and minimizing (kept in the saved place).
async fn widget_drag(d: &mut Driver, cx: &mut AsyncApp) {
    let Some(widget) = d.with_window(cx, |window, cx| crate::organize::widget::widget(window, cx)).flatten() else {
        d.ok("the floating timer is a window layer", false, "none");
        return;
    };
    let read = |cx: &mut AsyncApp| {
        cx.update(|cx| (widget.read(cx).bounds_for_test(), widget.read(cx).place_for_test(), widget.read(cx).pressed_for_test()))
    };
    // GPUI input events, dispatched to the window: the test window is never
    // the key window, and AppKit keeps a first click from a GPUI overlay
    // view, which doesn't take one (`acceptsFirstMouse`). Which view gets a
    // release over a page's native surface is gpui-fast-macos's composition
    // routing (a press that began on GPUI keeps its release with GPUI); a
    // release lost all the same is what the move with no button covers.
    let input = |d: &Driver, cx: &mut AsyncApp, event: PlatformInput| {
        d.with_window(cx, |window, cx| {
            window.dispatch_event(event, cx);
        });
    };
    let send = |d: &Driver, cx: &mut AsyncApp, kind: MouseKind, at: Point<Pixels>| {
        let event = match kind {
            MouseKind::Up => PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::default(),
                click_count: 1,
            }),
            MouseKind::Dragged => PlatformInput::MouseMove(MouseMoveEvent {
                position: at,
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            }),
            _ => PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }),
        };
        input(d, cx, event);
    };
    let press = |d: &Driver, cx: &mut AsyncApp, at: Point<Pixels>| {
        input(
            d,
            cx,
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
        );
    };
    let (start, place, _) = read(cx);
    let center = |b: Bounds<Pixels>| point(b.left() + px(30.), b.top() + b.size.height / 2.);

    // Minimize, then a click without movement restores it.
    let minimize = point(start.right() - px(5. + 13.), start.top() + start.size.height / 2.);
    press(d, cx, minimize);
    send(d, cx, MouseKind::Up, minimize);
    d.frames(200, cx).await;
    let (small, minimized, _) = read(cx);
    d.ok(
        "Minimize shrinks the floating timer to its ring and time",
        minimized.minimized && small.size.width < start.size.width - px(80.) && crate::organize::widget::saved_place().minimized,
        format!("{small:?} {minimized:?}"),
    );
    d.shot("pomodoro-widget-minimized", Some(Bounds::new(point(px(900.), px(780.)), size(px(500.), px(120.)))), cx).await;
    let click = center(small);
    press(d, cx, click);
    send(d, cx, MouseKind::Up, click);
    d.frames(200, cx).await;
    let (restored, after, pressed) = read(cx);
    d.ok(
        "a click without movement restores it, without moving it or starting a drag",
        !after.minimized
            && !pressed
            && (after.right - place.right).abs() < 0.5
            && (after.bottom - place.bottom).abs() < 0.5
            && !crate::organize::widget::saved_place().minimized,
        format!("{after:?} pressed {pressed}"),
    );

    // For comparison: the pointer moving over the note without a press.
    crate::host::perf::ENABLED.store(true, Ordering::Relaxed);
    crate::host::perf::RENDERS.lock().unwrap().clear();
    let mut plain = Vec::new();
    for step in 1..=30 {
        let started = std::time::Instant::now();
        send(d, cx, MouseKind::Moved, point(px(400. + step as f32 * 8.), px(400. + step as f32 * 5.)));
        d.draw();
        plain.push(started.elapsed().as_secs_f64() * 1000.);
    }
    let plain_renders = crate::host::perf::RENDERS.lock().unwrap().len();
    log::info!("organize: plain pointer moves over the workspace: move + frame {}; workspace renders {plain_renders}", stats(&plain));

    // For comparison: another root layer (the palette's) asking to be drawn again.
    crate::host::perf::RENDERS.lock().unwrap().clear();
    for _ in 0..10 {
        d.with_window(cx, |window, cx| {
            if let Some(layer) = crate::tools::palette::layer(window, cx) {
                layer.update(cx, |_, cx| cx.notify());
            }
        });
        d.draw();
    }
    let layer_renders = crate::host::perf::RENDERS.lock().unwrap().len();
    crate::host::perf::RENDERS.lock().unwrap().clear();
    for _ in 0..10 {
        cx.update(|cx| widget.update(cx, |_, cx| cx.notify()));
        d.draw();
    }
    let widget_renders = crate::host::perf::RENDERS.lock().unwrap().len();
    log::info!("organize: workspace renders for 10 redraws of the palette layer {layer_renders}, of the floating timer {widget_renders}");

    // A drag: 60 moves, the pill's corner kept at the grab offset.
    let from = center(restored);
    let grab = from - restored.origin;
    crate::host::perf::RENDERS.lock().unwrap().clear();
    crate::host::perf::ENABLED.store(true, Ordering::Relaxed);
    press(d, cx, from);
    d.draw();
    crate::host::perf::RENDERS.lock().unwrap().clear();
    let (mut costs, mut errors) = (Vec::new(), Vec::new());
    for step in 1..=60 {
        let at = point(from.x - px(step as f32 * 8.), from.y - px(step as f32 * 5.));
        let started = std::time::Instant::now();
        send(d, cx, MouseKind::Dragged, at);
        d.draw();
        costs.push(started.elapsed().as_secs_f64() * 1000.);
        let (b, _, _) = read(cx);
        let want = at - grab;
        errors.push(f32::from(b.origin.x - want.x).abs().max(f32::from(b.origin.y - want.y).abs()) as f64);
    }
    crate::host::perf::ENABLED.store(false, Ordering::Relaxed);
    let workspace_renders = crate::host::perf::RENDERS.lock().unwrap().len();
    let worst = errors.iter().cloned().fold(0., f64::max);
    log::info!(
        "organize: widget drag: move + frame {}; offset error max {worst:.2} px; workspace renders {workspace_renders}",
        stats(&costs)
    );
    d.ok("dragging follows the pointer at the grab offset", worst <= 1.0, format!("max error {worst:.2} px"));
    // Any root layer's redraw builds the workspace view again (gpui-base's
    // `Root` draws it uncached; see the palette's comparison above), so each
    // move costs one workspace render; it must stay well inside a 120 Hz frame.
    let p95 = {
        let mut c = costs.clone();
        c.sort_by(f64::total_cmp);
        c[(c.len() * 95) / 100 - 1]
    };
    d.ok(
        "a drag move and its frame fit well inside a 120 Hz frame",
        p95 < 4.0,
        format!("p95 {p95:.2} ms, {workspace_renders} workspace renders in 60 moves"),
    );
    // The release lands on something else (a page's native surface): the
    // window never sees it. The next move, with no button held, ends the drag.
    let dropped = point(from.x - px(480.), from.y - px(300.));
    let (b, held, _) = read(cx);
    send(d, cx, MouseKind::Moved, point(dropped.x - px(200.), dropped.y + px(100.)));
    d.draw();
    let (after, place, pressed) = read(cx);
    d.ok(
        "a move with no button held ends a drag whose release was missed",
        !pressed && after.origin == b.origin && place == held,
        format!("pressed {pressed}, {b:?} -> {after:?}"),
    );
    send(d, cx, MouseKind::Moved, point(dropped.x - px(100.), dropped.y + px(160.)));
    d.draw();
    let (later, _, _) = read(cx);
    d.ok("and later moves don't move it", later.origin == b.origin, format!("{b:?} -> {later:?}"));
    d.ok(
        "the dragged place is saved",
        crate::organize::widget::saved_place() == place,
        format!("{:?} vs {place:?}", crate::organize::widget::saved_place()),
    );
    // A release outside the pill, seen by the window, ends a drag too.
    let from = center(later);
    press(d, cx, from);
    d.draw();
    send(d, cx, MouseKind::Dragged, point(from.x + px(40.), from.y + px(30.)));
    send(d, cx, MouseKind::Up, point(from.x + px(300.), from.y + px(200.)));
    d.draw();
    let (_, _, pressed) = read(cx);
    d.ok("a release anywhere in the window ends the drag", !pressed, "still pressed");
    // Escape ends one as well.
    let (b, _, _) = read(cx);
    let from = center(b);
    press(d, cx, from);
    d.draw();
    send(d, cx, MouseKind::Dragged, point(from.x + px(20.), from.y + px(10.)));
    d.key(53, "\u{1b}", 0);
    let (_, _, pressed) = read(cx);
    d.ok("Escape ends a drag", !pressed, "still pressed");
    send(d, cx, MouseKind::Up, point(from.x + px(20.), from.y + px(10.)));
    d.frames(200, cx).await;
    // A smaller window keeps the pill inside it.
    d.with_window(cx, |window, _| window.resize(size(px(700.), px(500.))));
    crate::capture::mac::set_content_size(d.ns(), 700., 500.);
    d.frames(300, cx).await;
    let (inside, _, _) = read(cx);
    d.ok(
        "the floating timer stays inside a smaller window",
        inside.right() <= px(693.5) && inside.bottom() <= px(493.5) && inside.left() >= px(6.5) && inside.top() >= px(6.5),
        format!("{inside:?}"),
    );
    d.with_window(cx, |window, _| window.resize(size(px(1400.), px(900.))));
    crate::capture::mac::set_content_size(d.ns(), 1400., 900.);
    d.frames(300, cx).await;
}

/// The Tasks applet in chat: Schedule's Ask chat puts a Tasks chip in the
/// chat, captured at send with the days, the guide and the planning rules;
/// and the chat's ten task tools change tasks through the applet's actions
/// (`organize::agent`, answered as the chat's tool host answers them).
async fn chat_tools(d: &mut Driver, vault: &Path, today: &str, cx: &mut AsyncApp) {
    use crate::organize::agent::{describe, run_tool};
    let Some((_, OrganizeView::Tasks(pane))) = from_launcher(d, "Schedule", "schedule", cx).await else { return };
    let calendar = cx.update(|cx| pane.read(cx).calendar.clone());
    let mut state = serde_json::Map::new();
    state.insert("mode".into(), json!("week"));
    state.insert("anchor".into(), json!(today));
    cx.update(|cx| pane.update(cx, |p, cx| p.set_state(&state, cx)));
    d.frames(200, cx).await;
    cx.update(|cx| calendar.update(cx, |c, cx| c.ask_chat(cx)));
    d.frames(600, cx).await;
    let chat = d.read(cx, |ws, _| ws.ordered_panes().into_iter().find_map(|id| ws.chat_view(&id)));
    let records = chat.as_ref().map(|c| cx.update(|cx| c.read(cx).draft_records(cx))).unwrap_or_default();
    let chip = records.iter().find(|r| r.kind == "tasks");
    let week = organize::format::week_start(today, cx.update(|cx| crate::appearance::settings(cx).calendar_monday));
    d.ok(
        "Schedule's Ask chat puts the week in the chat as a Tasks chip",
        chip.is_some_and(|c| {
            c.text("from") == Some(week.as_str())
                && c.text("to") == Some(add_days(&week, 6).as_str())
                && c.text("title").is_some_and(|t| t.starts_with("Tasks · week of"))
        }),
        format!("{records:?}"),
    );
    d.shot("ask-chat", None, cx).await;
    let text = cx.update(|cx| describe(today, today, Some("Inbox"), cx));
    d.ok(
        "the chip's capture lists the day with ids, the guide and the rules",
        text.contains("— today:")
            && text.contains("Call the bank (id ")
            && text.contains("open tasks in Inbox")
            && text.contains("How tasks work in this vault")
            && text.contains("planning rules"),
        &text,
    );

    let call = |name: &str, args: Value, cx: &mut AsyncApp| cx.update(|cx| run_tool(name, &args, cx));
    // Schedule changes are proposed; the user applies them (docs/tasks.md → Redesign D).
    let apply = |cx: &mut AsyncApp| cx.update(|cx| organize_of(cx).update(cx, |o, cx| o.apply_proposal(cx)));
    let proposed = |text: &str| text.starts_with("Proposed, not applied") && chat_model::proposals::proposal_id(text).is_some();
    let schedule = call("tasks_schedule", json!({}), cx);
    d.ok(
        "tasks_schedule reads today's routines and tasks",
        schedule.success && schedule.text.contains("Water the plants") && schedule.text.contains("(id "),
        &schedule.text,
    );
    let added = call(
        "task_add",
        json!({ "title": "Stretch", "date": today, "time": "16:00", "duration": 20, "project": "Health", "labels": ["body"], "rule": "Move every afternoon" }),
        cx,
    );
    let before = read(vault, "Tasks/Health.md");
    d.ok(
        "task_add of a timed task proposes it and writes nothing yet",
        added.success && proposed(&added.text) && before.is_empty(),
        format!("{} / {before}", added.text),
    );
    let water = cx
        .update(|cx| {
            organize_of(cx).read(cx).index.tasks.iter().find(|t| t.title.starts_with("Water the plants")).and_then(|t| t.id.clone())
        })
        .unwrap_or_default();
    let other =
        cx.update(|cx| crate::organize::agent::run_tool_in("task_skip", &json!({ "id": water, "date": today }), Some("another-chat"), cx));
    d.ok("another chat's change waits while a proposal is pending", !other.success && other.text.contains("Another chat"), &other.text);
    let outcome = apply(cx);
    d.frames(300, cx).await;
    let health = read(vault, "Tasks/Health.md");
    d.ok(
        "applied, task_add creates the project and writes the timed task",
        matches!(outcome, Some(organize::proposal::Outcome::Applied { count: 1 }))
            && health.lines().any(|l| {
                l.starts_with("- [ ] Stretch #body") && l.contains(&format!("📅 {today}")) && l.contains("⏰ 16:00") && l.contains("⏱ 20m")
            }),
        format!("{outcome:?} / {health}"),
    );
    let found = call("tasks_find", json!({ "query": "stretch" }), cx);
    let id_of = |text: &str| text.split("(id ").nth(1).and_then(|r| r.split(';').next()).unwrap_or("").to_owned();
    let stretch = id_of(&found.text);
    d.ok("tasks_find finds it with its id and project", found.success && !stretch.is_empty() && found.text.contains("Health"), &found.text);
    let updated = call("task_update", json!({ "id": stretch, "time": "16:30" }), cx);
    let unchanged = read(vault, "Tasks/Health.md").contains("⏰ 16:00");
    apply(cx);
    d.ok(
        "task_update retimes it once applied",
        updated.success && proposed(&updated.text) && unchanged && read(vault, "Tasks/Health.md").contains("⏰ 16:30"),
        &updated.text,
    );
    let renamed = call("task_update", json!({ "id": stretch, "notes": "Hips and back" }), cx);
    d.ok(
        "a description changes at once",
        renamed.success && !proposed(&renamed.text) && read(vault, "Tasks/Health.md").contains("Hips and back"),
        &renamed.text,
    );
    let skipped = call("task_skip", json!({ "id": water, "date": today }), cx);
    let pending = call("tasks_schedule", json!({ "from": today }), cx);
    d.ok(
        "tasks_schedule lists the pending proposal apart from the schedule",
        pending.text.contains("Pending proposal") && pending.text.contains("Water the plants: was") && !pending.text.contains("[skipped]"),
        &pending.text,
    );
    apply(cx);
    let day = call("tasks_schedule", json!({ "from": today }), cx);
    d.ok(
        "task_skip skips today's routine only",
        skipped.success && day.text.lines().any(|l| l.contains("[skipped]") && l.contains("Water the plants")),
        &day.text,
    );
    let reset = call("day_reset", json!({ "date": today }), cx);
    apply(cx);
    let day = call("tasks_schedule", json!({ "from": today }), cx);
    d.ok(
        "day_reset restores it",
        reset.success && reset.text.contains("1 skip restored") && !day.text.contains("[skipped]"),
        format!("{} / {}", reset.text, day.text),
    );
    let tomorrow = add_days(today, 1);
    let moved = call("task_move_occurrence", json!({ "id": water, "date": tomorrow, "time": "09:00" }), cx);
    apply(cx);
    let next = call("tasks_schedule", json!({ "from": tomorrow }), cx);
    d.ok(
        "task_move_occurrence retimes one day's occurrence",
        moved.success
            && next.text.lines().any(|l| l.contains("09:00") && l.contains("Water the plants"))
            && read(vault, "Tasks/Home.md").contains("⏰ 08:00"),
        &next.text,
    );
    let routine = call("task_complete", json!({ "id": water }), cx);
    d.ok("task_complete asks for a routine's date", !routine.success && routine.text.contains("give the occurrence `date`"), &routine.text);
    let done = call("task_complete", json!({ "id": stretch }), cx);
    d.ok("task_complete checks a task off at once", done.success && read(vault, "Tasks/Health.md").contains("- [x] Stretch"), &done.text);
    let deleted = call("task_delete", json!({ "id": stretch }), cx);
    d.ok("task_delete removes it", deleted.success && !read(vault, "Tasks/Health.md").contains("Stretch"), &deleted.text);
    let missing = call("task_update", json!({ "id": "nope", "time": "10:00" }), cx);
    d.ok("an unknown id fails with a hint", !missing.success && missing.text.contains("tasks_find"), &missing.text);
}

/// Today's blocks (docs/tasks.md → Redesign A), last, as its routines'
/// times follow the clock and would notify during the checks above: a
/// finished block folded, the current one open with its placed tasks, an
/// empty one with Fill from its project, a coming one over its length, a
/// run of short steps, the rail; Fill and its undo, a drop placing a task,
/// +15 m; and the chat's proposal drawn in Today and the calendar, applied
/// with a row left out (one undo step), then another discarded.
async fn today_blocks(d: &mut Driver, vault: &Path, today: &str, cx: &mut AsyncApp) {
    use organize::layout::time_of;
    let now = clock::minutes_now();
    if !(150..=1230).contains(&now) {
        log::info!("organize: Today's blocks skipped: the clock ({}) leaves no room for the day's blocks", time_of(now));
        return;
    }
    let (p0, c0) = (now - 150, now - 20);
    let (n0, n1) = (c0 + 60, c0 + 125);
    let w0 = n1 + 70;
    let yesterday = add_days(today, -1);
    let t = time_of;
    let routines = format!(
        "## Day\n- [ ] Morning routine #care ⏰ {} ⏱ 45m 🔁 every day 📅 {today} 🆔 rtmorn\n- [ ] Interview prep 2 #interview ⏰ {} ⏱ 1h 🔁 every day 📅 {today} 🆔 rtiv2\n\tFrom [[Graphs]].\n- [ ] Interview prep 3 #interview ⏰ {} ⏱ 1h 🔁 every day 📅 {today} 🆔 rtiv3\n- [ ] Work block 3 #work ⏰ {} ⏱ 1h 🔁 every day 📅 {today} 🆔 rtwk3\n\n## Wind-down\n- [ ] Floss ⏰ {} ⏱ 5m 🔁 every day 📅 {today} 🆔 rtfl\n- [ ] Face care ⏰ {} ⏱ 10m 🔁 every day 📅 {today} 🆔 rtfc\n- [ ] Read ⏰ {} ⏱ 15m 🔁 every day 📅 {today} 🆔 rtrd\n",
        t(p0),
        t(c0),
        t(n0),
        t(n1),
        t(w0),
        t(w0 + 5),
        t(w0 + 15)
    );
    let prep = format!(
        "- [ ] Course Schedule II ⏱ 25m 🧱 rtiv2 {today} 📅 {today} 🆔 tkcs2\n- [ ] Network Delay Time ⏱ 30m 🧱 rtiv2 {today} ⏫ 📅 {today} 🆔 tknet\n- [ ] Rate limiter mock ⏱ 1h 🔼 🆔 tkmock\n- [ ] Review missed practice ⏱ 10m 🔺 📅 {yesterday} 🆔 tkrev\n- [ ] Graph notes ⏱ 20m 🆔 tkgn\n"
    );
    let work = format!(
        "- [ ] Redesign mockups #work ⏱ 45m 🧱 rtwk3 {today} ⏫ 🆔 tkmk\n- [ ] Budget bar #work ⏱ 30m 🧱 rtwk3 {today} 🆔 tkbb\n- [ ] Hover lag #work 📅 {today} 🆔 tkhv\n"
    );
    for (path, text) in [("Tasks/Weekdays.md", routines), ("Tasks/Interview prep.md", prep), ("Tasks/Notolibra.md", work)] {
        let _ = std::fs::write(vault.join(path), text);
    }
    let read_in = d
        .until(8000, cx, |cx| {
            cx.update(|cx| ["rtiv2", "tkhv", "rtrd"].iter().all(|id| organize_of(cx).read(cx).index.by_id.contains_key(*id)))
        })
        .await
        .is_some();
    d.ok("Today's routines and placed tasks are read", read_in, "not indexed");
    let Some((_, OrganizeView::Tasks(pane))) = from_launcher(d, "Tasks", "tasks", cx).await else { return };
    d.act(cx, |ws, window, cx| ws.maximize_active(true, window, cx));
    cx.update(|cx| pane.update(cx, |p, cx| p.set_view_for_test(View::Today, cx)));
    let morning = cx.update(|cx| pane.read(cx).task_for_test("Morning routine", cx));
    if let Some(morning) = morning {
        cx.update(|cx| pane.update(cx, |p, cx| p.toggle(&morning, Some(today.to_owned()), cx)));
    }
    d.frames(600, cx).await;
    let lines =
        |pane: &Entity<crate::organize::tasks::TasksPane>, cx: &mut AsyncApp| cx.update(|cx| pane.update(cx, |p, cx| p.today_for_test(cx)));
    let shown = lines(&pane, cx);
    log::info!("organize: Today's blocks {shown:?}");
    let line =
        |shown: &[String], start: &str, has: &[&str]| shown.iter().any(|l| l.starts_with(start) && has.iter().all(|h| l.contains(h)));
    d.ok(
        "a finished block folds to one line with what got done",
        line(&shown, "Past block Morning routine", &["Done"]),
        format!("{shown:?}"),
    );
    d.ok(
        "the current block opens with the tasks placed in it",
        line(&shown, "Now block Interview prep 2", &["Course Schedule II, Network Delay Time"]),
        format!("{shown:?}"),
    );
    d.ok(
        "an empty block offers Fill from its project",
        line(&shown, "Next block Interview prep 3", &["empty · Fill from Interview prep"]),
        format!("{shown:?}"),
    );
    d.ok(
        "a coming block says its estimates run over",
        line(&shown, "Next block Work block 3", &["Redesign mockups, Budget bar", "15 m over"]),
        format!("{shown:?}"),
    );
    d.ok("a run of short steps is one card", shown.iter().any(|l| l.starts_with("run 3 steps")), format!("{shown:?}"));
    d.ok(
        "the rail totals each label's time and lists the tasks not yet placed",
        shown.iter().any(|l| l.starts_with("time interview ") && l.ends_with(" of 120"))
            && !shown.iter().any(|l| ["time Weekdays ", "time Home ", "time Inbox "].iter().any(|p| l.starts_with(p)))
            && shown.iter().any(|l| l == "unplaced Hover lag")
            && shown.iter().any(|l| l == "unplaced Review missed practice")
            && !shown.iter().any(|l| l == "unplaced Course Schedule II"),
        format!("{shown:?}"),
    );
    d.shot("tasks-today-blocks", pane_bounds(), cx).await;
    // Narrow: the rail goes under the timeline.
    d.with_window(cx, |window, _| window.resize(size(px(820.), px(900.))));
    crate::capture::mac::set_content_size(d.ns(), 820., 900.);
    d.frames(500, cx).await;
    d.shot(
        "tasks-today-narrow",
        Some(Bounds::new(point(px(crate::workspace::RIBBON), px(0.)), size(px(820. - crate::workspace::RIBBON), px(900.)))),
        cx,
    )
    .await;
    d.with_window(cx, |window, _| window.resize(size(px(1400.), px(900.))));
    crate::capture::mac::set_content_size(d.ns(), 1400., 900.);
    d.frames(400, cx).await;

    // Fill from the project: by priority, then date, until the estimates fill it; one undo step.
    cx.update(|cx| pane.update(cx, |p, cx| p.fill_for_test("Interview prep 3", cx)));
    d.frames(500, cx).await;
    let note = read(vault, "Tasks/Interview prep.md");
    let slot = format!("🧱 rtiv3 {today}");
    let placed = |note: &str, id: &str| note.lines().any(|l| l.contains(&format!("🆔 {id}")) && l.contains(&slot));
    d.ok(
        "Fill from Interview prep places its open tasks by priority until the hour is full",
        placed(&note, "tkrev") && placed(&note, "tkgn") && !placed(&note, "tkmock"),
        &note,
    );
    cx.update(|cx| pane.update(cx, |p, cx| p.undo(organize::history::Direction::Undo, cx)));
    d.frames(400, cx).await;
    let note = read(vault, "Tasks/Interview prep.md");
    d.ok("one ⌘Z takes the whole fill back", !placed(&note, "tkrev") && !placed(&note, "tkgn"), &note);
    // A task dropped on a block is placed in it.
    cx.update(|cx| pane.update(cx, |p, cx| p.place_for_test("Hover lag", "Interview prep 3", cx)));
    d.frames(500, cx).await;
    let shown = lines(&pane, cx);
    d.ok(
        "dropping a task on a block places it there, off the rail",
        read(vault, "Tasks/Notolibra.md").lines().any(|l| l.contains("🆔 tkhv") && l.contains(&slot))
            && line(&shown, "Next block Interview prep 3", &["Hover lag"])
            && !shown.iter().any(|l| l == "unplaced Hover lag"),
        format!("{shown:?}"),
    );
    // +15 m: this day's occurrence only, with undo.
    cx.update(|cx| pane.update(cx, |p, cx| p.extend_for_test("Interview prep 2", cx)));
    d.frames(300, cx).await;
    let o = organize(cx);
    let length = cx.update(|cx| {
        o.update(cx, |o, _| organize::ledger::Ledger::exception(o.ledger().as_ref(), "rtiv2", today).and_then(|e| e.duration))
    });
    d.ok(
        "+15 m lengthens today's current block only",
        length == Some(75)
            && read(vault, "Tasks/Weekdays.md").contains("Interview prep 2 #interview ⏰")
            && read(vault, "Tasks/Weekdays.md").contains("⏱ 1h"),
        format!("{length:?}"),
    );
    cx.update(|cx| pane.update(cx, |p, cx| p.undo(organize::history::Direction::Undo, cx)));
    d.frames(300, cx).await;

    // The chat proposes; Today and the calendar draw it; the user applies part of it.
    let chat = Some("check-chat");
    let tool = |name: &str, args: Value, cx: &mut AsyncApp| cx.update(|cx| crate::organize::agent::run_tool_in(name, &args, chat, cx));
    let moved = tool(
        "task_move_occurrence",
        json!({ "id": "rtiv3", "date": today, "time": t(n0 + 30), "duration": 30, "rule": "Sleep anchor" }),
        cx,
    );
    let added = tool(
        "task_add",
        json!({ "title": "Interview prep 3 (rest)", "date": today, "time": t(w0 - 35), "duration": 30, "project": "Interview prep" }),
        cx,
    );
    d.frames(400, cx).await;
    let shown = lines(&pane, cx);
    let untouched = cx.update(|cx| o.update(cx, |o, _| organize::ledger::Ledger::exception(o.ledger().as_ref(), "rtiv3", today).is_none()));
    d.ok(
        "the chat's changes are a proposal: drawn in Today, nothing changed yet",
        moved.success
            && added.success
            && untouched
            && shown.iter().any(|l| l.starts_with("was #1 Interview prep 3"))
            && line(&shown, "Next block #1 Interview prep 3", &[])
            && shown.iter().any(|l| l.starts_with("new #2 Interview prep 3 (rest)")),
        format!("{} / {} / {shown:?}", moved.text, added.text),
    );
    d.shot("tasks-today-proposal", pane_bounds(), cx).await;
    cx.update(|cx| pane.update(cx, |p, cx| p.set_view_for_test(View::Calendar, cx)));
    let mut state = serde_json::Map::new();
    state.insert("mode".into(), json!("day"));
    state.insert("anchor".into(), json!(today));
    cx.update(|cx| pane.update(cx, |p, cx| p.set_state(&state, cx)));
    d.frames(500, cx).await;
    d.shot("schedule-day-proposal", pane_bounds(), cx).await;
    cx.update(|cx| pane.update(cx, |p, cx| p.set_view_for_test(View::Today, cx)));
    d.frames(300, cx).await;
    cx.update(|cx| o.update(cx, |o, cx| o.set_proposal_row(2, false, cx)));
    cx.update(|cx| pane.update(cx, |p, cx| p.apply_proposal(cx)));
    d.frames(500, cx).await;
    let retimed = cx.update(|cx| o.update(cx, |o, _| organize::ledger::Ledger::exception(o.ledger().as_ref(), "rtiv3", today)));
    let outcome = cx.update(|cx| o.update(cx, |o, _| o.take_outcome("check-chat")));
    d.ok(
        "Apply applies the checked rows and leaves the rest out; the chat hears it",
        retimed.as_ref().is_some_and(|e| e.time.as_deref() == Some(t(n0 + 30).as_str()) && e.duration == Some(30))
            && !read(vault, "Tasks/Interview prep.md").contains("Interview prep 3 (rest)")
            && outcome.as_deref().is_some_and(|o| o.contains("applied 1 of") && o.contains("#2 Interview prep 3 (rest)")),
        format!("{retimed:?} / {outcome:?}"),
    );
    cx.update(|cx| pane.update(cx, |p, cx| p.undo(organize::history::Direction::Undo, cx)));
    d.frames(300, cx).await;
    let back = cx.update(|cx| o.update(cx, |o, _| organize::ledger::Ledger::exception(o.ledger().as_ref(), "rtiv3", today).is_none()));
    d.ok("one ⌘Z undoes the applied proposal", back, "still moved");
    let again = tool("task_skip", json!({ "id": "rtwk3", "date": today }), cx);
    cx.update(|cx| pane.update(cx, |p, cx| p.discard_proposal(cx)));
    d.frames(300, cx).await;
    let skipped = cx.update(|cx| o.update(cx, |o, _| organize::ledger::Ledger::exception(o.ledger().as_ref(), "rtwk3", today).is_some()));
    let outcome = cx.update(|cx| o.update(cx, |o, _| o.take_outcome("check-chat")));
    d.ok(
        "Discard changes nothing, and the chat hears it",
        again.success && !skipped && outcome.as_deref().is_some_and(|o| o.contains("discarded")),
        format!("{} / {outcome:?}", again.text),
    );
}

/// Every screen in one design (docs/tasks.md, November 5, 2026): Upcoming's
/// folded routines, a project's head and its rows' blocks, the details
/// panel replacing the task dialog (fields, placing, moving with sub-tasks,
/// a routine's scope, Skip today, +15 m, delete), Week, 3 days, Month and its
/// day panel, a drop onto a block in the calendar, a proposal in the week,
/// Completed, Quick add's block suggestions (⇥, "Don't place it"), and the
/// narrow list. Its routines start yesterday and fall at noon, so it needn't
/// follow the clock.
async fn schedule_screens(d: &mut Driver, vault: &Path, today: &str, cx: &mut AsyncApp) {
    use crate::organize::details::Scope;
    let (yesterday, tomorrow) = (add_days(today, -1), add_days(today, 1));
    let japanese = format!(
        "- [ ] Japanese block 1 #japanese ⏰ 12:15 ⏱ 2h 🔁 every day 📅 {yesterday} 🆔 rtjp1\n- [ ] Japanese block 2 #japanese ⏰ 20:30 ⏱ 1h 🔁 every day 📅 {yesterday} 🆔 rtjp2\n\n## Vocabulary\n\n- [ ] Tobira 4 vocab #japanese ⏱ 1h 📅 {tomorrow} 🆔 tkvoc\n\t- [ ] Make flash cards 🆔 tkcards\n- [ ] Kanji drill #japanese ⏱ 30m 🆔 tkkanji\n- [x] Lesson 4.2 #japanese ⏱ 45m ✅ {today} 🆔 tkl42\n"
    );
    let _ = std::fs::write(vault.join("Tasks/Japanese.md"), japanese);
    let read_in = d
        .until(8000, cx, |cx| {
            cx.update(|cx| ["rtjp1", "tkvoc", "tkcards"].iter().all(|id| organize_of(cx).read(cx).index.by_id.contains_key(*id)))
        })
        .await
        .is_some();
    d.ok("screens: the Japanese project and its routines are read", read_in, "not indexed");
    let o = organize(cx);
    // Yesterday's block done, for Completed and the streaks.
    let block = cx.update(|cx| o.read(cx).index.by_id.get("rtjp1").cloned());
    let Some((_, OrganizeView::Tasks(pane))) = from_launcher(d, "Tasks", "tasks", cx).await else { return };
    d.act(cx, |ws, window, cx| ws.maximize_active(true, window, cx));
    d.with_window(cx, |window, _| window.resize(size(px(1400.), px(900.))));
    crate::capture::mac::set_content_size(d.ns(), 1400., 900.);
    if let Some(block) = &block {
        let block = block.clone();
        let day = yesterday.clone();
        cx.update(|cx| pane.update(cx, |p, cx| p.toggle(&block, Some(day), cx)));
    }
    let rows =
        |pane: &Entity<crate::organize::tasks::TasksPane>, cx: &mut AsyncApp| cx.update(|cx| pane.update(cx, |p, cx| p.rows_for_test(cx)));
    let has = |rows: &[String], text: &str| rows.iter().any(|r| r.contains(text));

    // Upcoming: each day's routines fold to one line that opens.
    cx.update(|cx| pane.update(cx, |p, cx| p.set_view_for_test(View::Upcoming, cx)));
    d.frames(400, cx).await;
    let list = rows(&pane, cx);
    log::info!("organize: screens Upcoming {list:?}");
    d.ok(
        "screens: Upcoming folds each day's routines into one line, tasks not in a block say so",
        has(&list, &format!("routines {tomorrow} "))
            && !list.iter().any(|r| r.contains("[ ] Japanese block"))
            && has(&list, "Tobira 4 vocab [not placed]"),
        format!("{list:?}"),
    );
    d.shot("screen-upcoming", pane_bounds(), cx).await;
    cx.update(|cx| pane.update(cx, |p, cx| p.show_routines_for_test(true, cx)));
    d.frames(200, cx).await;
    let list = rows(&pane, cx);
    d.ok("screens: Show routines opens the folds", has(&list, "routine Japanese block 1"), format!("{list:?}"));
    cx.update(|cx| pane.update(cx, |p, cx| p.show_routines_for_test(false, cx)));

    // A project: its head, sections, rows with their blocks.
    cx.update(|cx| pane.update(cx, |p, cx| p.set_view_for_test(View::Project("Tasks/Japanese.md".into()), cx)));
    d.frames(400, cx).await;
    let list = rows(&pane, cx);
    log::info!("organize: screens project {list:?}");
    d.ok(
        "screens: a project shows its head, sections and sub-tasks",
        has(&list, "project head") && has(&list, "## Vocabulary") && has(&list, "  [ ] Make flash cards"),
        format!("{list:?}"),
    );
    d.shot("screen-project", pane_bounds(), cx).await;

    // The details panel, opened by a click, in place of the dialog.
    let details =
        d.with_window(cx, |window, cx| pane.update(cx, |p, cx| p.open_details_for_test("Tobira 4 vocab", None, window, cx))).flatten();
    d.frames(300, cx).await;
    let Some(details) = details else {
        d.ok("screens: a task's details open in the right panel", false, "no panel");
        return;
    };
    let fields = |cx: &mut AsyncApp| cx.update(|cx| details.update(cx, |p, cx| p.rows_for_test(cx)));
    let shown = fields(cx);
    log::info!("organize: screens details {shown:?}");
    d.ok(
        "screens: a task's details open in the right panel with every field",
        shown.contains(&"kind: Task".to_owned())
            && shown.iter().any(|l| l.starts_with("when: Tomorrow"))
            && shown.contains(&"labels: japanese".to_owned())
            && shown.contains(&"block: not placed".to_owned())
            && shown.contains(&"sub-tasks: Make flash cards".to_owned()),
        format!("{shown:?}"),
    );
    d.shot("screen-project-details", pane_bounds(), cx).await;
    let note = |vault: &Path| read(vault, "Tasks/Japanese.md");
    cx.update(|cx| details.update(cx, |p, cx| p.place_for_test(Some(organize::task::BlockSlot::new("rtjp1", &tomorrow)), cx)));
    d.frames(400, cx).await;
    let placed = note(vault).lines().any(|l| l.contains("🆔 tkvoc") && l.contains(&format!("🧱 rtjp1 {tomorrow}")));
    let shown = fields(cx);
    d.ok(
        "screens: Place puts the task in a block, shown in its details",
        placed && shown.iter().any(|l| l.starts_with("block: Japanese block 1 · ")),
        format!("{shown:?}"),
    );
    cx.update(|cx| pane.update(cx, |p, cx| p.undo(organize::history::Direction::Undo, cx)));
    d.frames(300, cx).await;
    d.ok("screens: ⌘Z takes it out again", !note(vault).contains("🧱 rtjp1"), note(vault));
    cx.update(|cx| {
        details.update(cx, |p, cx| {
            p.set_priority_for_test(2, cx);
            p.add_label_for_test("vocab", cx);
        })
    });
    d.with_window(cx, |window, cx| {
        details.update(cx, |p, cx| {
            p.set_title_for_test("Tobira 4 vocabulary #japanese #vocab", window, cx);
            p.set_description_for_test("Chapter 4, see [[Tobira]].", window, cx);
            p.add_subtask_for_test("Listen to the audio", window, cx);
        })
    });
    d.frames(500, cx).await;
    let text = note(vault);
    let shown = fields(cx);
    d.ok(
        "screens: edits in the panel apply at once (title, priority, label, notes, sub-task)",
        text.lines().any(|l| l.starts_with("- [ ] Tobira 4 vocabulary #japanese #vocab") && l.contains('⏫'))
            && text.contains("Chapter 4, see [[Tobira]].")
            && text.contains("Listen to the audio")
            && shown.contains(&"links: Tobira".to_owned()),
        format!("{text} / {shown:?}"),
    );
    let field = cx.update(|cx| details.read(cx).title_field_for_test(cx));
    d.with_window(cx, |window, cx| details.update(cx, |p, cx| p.set_title_for_test("Tobira 4 vocab list", window, cx)));
    d.frames(400, cx).await;
    let text = note(vault);
    d.ok(
        "screens: the title field leaves out the label tags, and an edit keeps them",
        field == "Tobira 4 vocabulary" && text.lines().any(|l| l.starts_with("- [ ] Tobira 4 vocab list #japanese #vocab")),
        format!("{field:?} / {text}"),
    );
    d.with_window(cx, |window, cx| details.update(cx, |p, cx| p.set_title_for_test("Tobira 4 vocabulary", window, cx)));
    d.frames(300, cx).await;
    cx.update(|cx| details.update(cx, |p, cx| p.move_for_test("Tasks/Home.md", cx)));
    d.frames(500, cx).await;
    let home = read(vault, "Tasks/Home.md");
    d.ok(
        "screens: moving to another project takes the sub-tasks along",
        home.contains("Tobira 4 vocabulary") && home.contains("Make flash cards") && !note(vault).contains("Make flash cards"),
        &home,
    );
    cx.update(|cx| details.update(cx, |p, cx| p.delete_for_test(cx)));
    d.frames(500, cx).await;
    let closed = cx.update(|cx| pane.read(cx).details_for_test().is_none());
    d.ok(
        "screens: Delete, confirmed, removes it and closes the panel",
        !read(vault, "Tasks/Home.md").contains("Tobira 4 vocabulary") && closed,
        read(vault, "Tasks/Home.md"),
    );

    // A routine's details: its scope for When, Skip today, +15 m.
    let details = d
        .with_window(cx, |window, cx| pane.update(cx, |p, cx| p.open_details_for_test("Japanese block 1", Some(&tomorrow), window, cx)))
        .flatten();
    d.frames(300, cx).await;
    if let Some(details) = details {
        let shown = cx.update(|cx| details.update(cx, |p, cx| p.rows_for_test(cx)));
        log::info!("organize: screens routine details {shown:?}");
        d.ok(
            "screens: a routine's details show its day, repeat and scope, what's placed and its source",
            shown.contains(&"kind: Routine".to_owned())
                && shown.iter().any(|l| l.starts_with("repeats: every day · this day only"))
                && shown.iter().any(|l| l.starts_with("placed here:"))
                && shown.contains(&"fills from: #japanese".to_owned()),
            format!("{shown:?}"),
        );
        cx.update(|cx| details.update(cx, |p, cx| p.retime_for_test("13:00", 90, Scope::Day, cx)));
        d.frames(300, cx).await;
        let moved = cx.update(|cx| o.update(cx, |o, _| organize::ledger::Ledger::exception(o.ledger().as_ref(), "rtjp1", &tomorrow)));
        d.ok(
            "screens: this day only retimes that day's occurrence",
            moved.as_ref().is_some_and(|e| e.time.as_deref() == Some("13:00") && e.duration == Some(90))
                && note(vault).contains("Japanese block 1 #japanese ⏰ 12:15 ⏱ 2h"),
            format!("{moved:?}"),
        );
        cx.update(|cx| pane.update(cx, |p, cx| p.undo(organize::history::Direction::Undo, cx)));
        d.frames(300, cx).await;
        cx.update(|cx| details.update(cx, |p, cx| p.retime_for_test("12:45", 120, Scope::All, cx)));
        d.frames(400, cx).await;
        d.ok("screens: every day changes the routine itself", note(vault).contains("Japanese block 1 #japanese ⏰ 12:45"), note(vault));
        cx.update(|cx| pane.update(cx, |p, cx| p.undo(organize::history::Direction::Undo, cx)));
        d.frames(300, cx).await;
        cx.update(|cx| details.update(cx, |p, cx| p.skip_for_test(cx)));
        d.frames(300, cx).await;
        let skipped = cx.update(|cx| {
            o.update(cx, |o, _| {
                organize::ledger::Ledger::exception(o.ledger().as_ref(), "rtjp1", &tomorrow)
                    .is_some_and(|e| e.kind == organize::ledger::ExceptionKind::Skip)
            })
        });
        cx.update(|cx| pane.update(cx, |p, cx| p.undo(organize::history::Direction::Undo, cx)));
        d.frames(300, cx).await;
        cx.update(|cx| details.update(cx, |p, cx| p.extend_for_test(cx)));
        d.frames(300, cx).await;
        let longer = cx.update(|cx| {
            o.update(cx, |o, _| organize::ledger::Ledger::exception(o.ledger().as_ref(), "rtjp1", &tomorrow).and_then(|e| e.duration))
        });
        cx.update(|cx| pane.update(cx, |p, cx| p.undo(organize::history::Direction::Undo, cx)));
        d.frames(300, cx).await;
        d.ok(
            "screens: Skip today and +15 m change that day, each one undo step",
            skipped && longer == Some(135),
            format!("skipped {skipped}, length {longer:?}"),
        );
    }
    d.with_window(cx, |window, cx| pane.update(cx, |p, cx| p.close_details_for_test(window, cx)));

    // The calendar: Week, 3 days, Month and its day panel, Day with a block's details.
    cx.update(|cx| pane.update(cx, |p, cx| p.set_view_for_test(View::Calendar, cx)));
    let calendar = cx.update(|cx| pane.read(cx).calendar.clone());
    let mode = |name: &str, anchor: &str| {
        let mut state = serde_json::Map::new();
        state.insert("mode".into(), json!(name));
        state.insert("anchor".into(), json!(anchor));
        state
    };
    for (name, shot) in [("week", "screen-week"), ("three", "screen-3days")] {
        let state = mode(name, today);
        cx.update(|cx| pane.update(cx, |p, cx| p.set_state(&state, cx)));
        d.frames(600, cx).await;
        d.shot(shot, pane_bounds(), cx).await;
    }
    cx.update(|cx| calendar.update(cx, |c, cx| c.place_task_for_test("Kanji drill", "Japanese block 1", &tomorrow, cx)));
    d.frames(400, cx).await;
    d.ok(
        "screens: a task dropped on a block in the calendar is placed there",
        note(vault).lines().any(|l| l.contains("🆔 tkkanji") && l.contains(&format!("🧱 rtjp1 {tomorrow}"))),
        note(vault),
    );
    // A proposal drawn in the week.
    let proposed = cx.update(|cx| {
        crate::organize::agent::run_tool_in(
            "task_move_occurrence",
            &json!({ "id": "rtjp1", "date": tomorrow, "time": "14:00" }),
            Some("screens-chat"),
            cx,
        )
    });
    let state = mode("week", today);
    cx.update(|cx| pane.update(cx, |p, cx| p.set_state(&state, cx)));
    d.frames(500, cx).await;
    d.shot("screen-week-proposal", pane_bounds(), cx).await;
    cx.update(|cx| pane.update(cx, |p, cx| p.discard_proposal(cx)));
    d.ok("screens: the chat's proposal is drawn in the week, then discarded", proposed.success, &proposed.text);
    let state = mode("month", today);
    cx.update(|cx| pane.update(cx, |p, cx| p.set_state(&state, cx)));
    d.frames(400, cx).await;
    let cells = cx.update(|cx| calendar.update(cx, |c, cx| c.month_for_test(cx)));
    let cell = cells.iter().find(|c| c.starts_with(&tomorrow)).cloned().unwrap_or_default();
    d.ok(
        "screens: Month shows a day's planned time by label and counts its routines",
        cell.contains("japanese 180") && cell.contains("routines"),
        format!("{cell} / {cells:?}"),
    );
    cx.update(|cx| calendar.update(cx, |c, cx| c.select_day_for_test(&tomorrow, cx)));
    d.frames(400, cx).await;
    d.shot("screen-month", pane_bounds(), cx).await;
    let state = mode("day", &tomorrow);
    cx.update(|cx| pane.update(cx, |p, cx| p.set_state(&state, cx)));
    d.with_window(cx, |window, cx| pane.update(cx, |p, cx| p.open_details_for_test("Japanese block 1", Some(&tomorrow), window, cx)));
    d.frames(600, cx).await;
    d.shot("screen-day-details", pane_bounds(), cx).await;
    d.with_window(cx, |window, cx| pane.update(cx, |p, cx| p.close_details_for_test(window, cx)));

    // Completed: by day, with the routines missed.
    cx.update(|cx| pane.update(cx, |p, cx| p.set_view_for_test(View::Completed, cx)));
    d.frames(400, cx).await;
    let list = rows(&pane, cx);
    log::info!("organize: screens Completed {list:?}");
    d.ok(
        "screens: Completed lists each day's done tasks and routines under a day header",
        has(&list, &format!("## done {today}")) && has(&list, "✓ Lesson 4.2") && has(&list, &format!("## done {yesterday}")),
        format!("{list:?}"),
    );
    d.shot("screen-completed", pane_bounds(), cx).await;

    // Quick add: blocks with room, ⇥ through them, "Don't place it".
    cx.update(|cx| pane.update(cx, |p, cx| p.set_view_for_test(View::Inbox, cx)));
    d.frames(200, cx).await;
    let quick = d.with_window(cx, |window, cx| pane.update(cx, |p, cx| p.add_dialog_for_test(window, cx))).flatten();
    if let Some(quick) = quick {
        d.with_window(cx, |window, cx| {
            quick.update(cx, |q, cx| q.set_text_for_test("Grammar review #japanese tomorrow for 30m", window, cx))
        });
        d.frames(300, cx).await;
        let first = cx.update(|cx| quick.update(cx, |q, cx| q.suggestions_for_test(cx)));
        d.shot("screen-quick-add", None, cx).await;
        let title_before = d.with_window(cx, |window, cx| quick.update(cx, |q, cx| q.focus(window, cx)));
        let _ = title_before;
        d.frames(100, cx).await;
        d.key(48, "\t", 0);
        d.frames(150, cx).await;
        let tabbed = cx.update(|cx| quick.update(cx, |q, cx| q.suggestions_for_test(cx)));
        log::info!("organize: screens quick add {first:?} → {tabbed:?}");
        d.ok(
            "screens: Quick add suggests blocks with room, and ⇥ moves to the next",
            first.first().is_some_and(|l| l.starts_with("> Japanese block") && l.contains(&tomorrow))
                && first.last().is_some_and(|l| l == "Don't place it")
                && tabbed.first().is_some_and(|l| !l.starts_with('>')),
            format!("{first:?} → {tabbed:?}"),
        );
        // Back to the first, then Enter adds it placed there.
        for _ in 0..first.len() {
            if cx.update(|cx| quick.update(cx, |q, cx| q.suggestions_for_test(cx))).first().is_some_and(|l| l.starts_with('>')) {
                break;
            }
            cx.update(|cx| quick.update(cx, |q, cx| q.cycle(cx)));
        }
        let back = cx.update(|cx| quick.update(cx, |q, cx| q.suggestions_for_test(cx)));
        let slot_routine = if back.first().is_some_and(|l| l.contains("Japanese block 1")) { "rtjp1" } else { "rtjp2" };
        d.with_window(cx, |window, cx| quick.update(cx, |q, cx| q.submit_for_test(window, cx)));
        d.frames(500, cx).await;
        // `#japanese` is the project in Quick add's syntax.
        let text = note(vault);
        d.ok(
            "screens: Enter adds the task placed in the block chosen",
            text.lines().any(|l| l.starts_with("- [ ] Grammar review") && l.contains(&format!("🧱 {slot_routine} {tomorrow}"))),
            &text,
        );
        d.with_window(cx, |window, cx| ::ui::close_dialog(window, cx));
        d.frames(200, cx).await;
    }

    // Narrow: the panel goes under the list.
    cx.update(|cx| pane.update(cx, |p, cx| p.set_view_for_test(View::Upcoming, cx)));
    d.with_window(cx, |window, _| window.resize(size(px(820.), px(900.))));
    crate::capture::mac::set_content_size(d.ns(), 820., 900.);
    d.frames(500, cx).await;
    let list = rows(&pane, cx);
    d.ok("screens: in a narrow pane the panel goes under the list", has(&list, "rail"), format!("{list:?}"));
    d.shot(
        "screen-upcoming-narrow",
        Some(Bounds::new(point(px(crate::workspace::RIBBON), px(0.)), size(px(820. - crate::workspace::RIBBON), px(900.)))),
        cx,
    )
    .await;
    d.with_window(cx, |window, _| window.resize(size(px(1400.), px(900.))));
    crate::capture::mac::set_content_size(d.ns(), 1400., 900.);
    d.frames(300, cx).await;
}

fn organize_of(cx: &App) -> Entity<Organize> {
    Organize::current(cx).expect("organize")
}
