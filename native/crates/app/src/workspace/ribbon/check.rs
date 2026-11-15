//! The ribbon's off-screen check (`NOTOLIBRA_CAPTURE=<dir>/native.png
//! NOTOLIBRA_RIBBON_TEST=1`, with `NOTOLIBRA_SUPPORT_DIR` a scratch folder),
//! in a hidden window on a scratch vault ([`scratch_vault`]) whose settings
//! file is a flow map, as the Electron app writes one it created. Pointer
//! events go through gpui's dispatch (`Window::dispatch_event`), keys
//! through AppKit; nothing real is opened or saved.
//!
//! It checks the default layout (Macklin's, without the actions the native
//! app doesn't have), tooltips (delay, hand-off, dismissal), hold-and-drag
//! reordering (the slot, a still pointer, motion, the drop saved, no action
//! fired), Escape and a release outside, an early move, an ordinary click,
//! ⌥↑ ⌥↓, the ribbon's and the left pane toggle's menus, Settings → Ribbon
//! (selecting, Add/Remove, dragging within the preview, from and back to
//! the collection, cancelling, Delete, search, Reset), every action hidden
//! with right-click and ⌘, recovery, the control centre (opened by the bell
//! and by ⌃⌘B, a toggle clicked, a stack fanned out, Vim mode's letters,
//! closed by a second click and by Escape, its redraws with a session
//! running, the session's ring round the bell), the Pomodoro badge's
//! redraws, and what each step left in the scratch vault's settings file.
//! Pictures go beside the capture path (`native-ribbon-<state>.png`), to
//! compare with `archive/electron/scripts/native-editor/capture-electron-ribbon.mjs`'s.

use super::{Ribbon, shown_ids};
use crate::checks::code::check::{ALT, CMD, CTRL, Driver};
use crate::clock;
use crate::organize::service::Organize;
use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use note_model::ribbon::{RibbonEntry, default_ribbon};
use std::path::{Path, PathBuf};

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-ribbon-test-{}", std::process::id()))
}

/// The settings file the Electron app writes for a vault it gave settings
/// to from nothing: one flow map (Macklin's vault has this shape).
const SETTINGS: &str = "---\n{\n  theme: second-brain,\n  fontSize: 16,\n  periodicNotes:\n    {\n      daily: { enabled: true, folder: Journal, format: YYYY-MM-DD, template: \"\" },\n      weekly: { enabled: false, folder: Reviews, format: \"gggg-[W]ww\", template: \"\" },\n      monthly: { enabled: false, folder: Reviews, format: YYYY-MM, template: \"\" },\n      quarterly: { enabled: false, folder: Reviews, format: \"YYYY-[Q]Q\", template: \"\" },\n      yearly: { enabled: false, folder: Reviews, format: YYYY, template: \"\" }\n    }\n}\n---\n\n# Workspace settings\n";

pub fn scratch_vault() -> PathBuf {
    let vault = scratch_dir().join("Notes");
    let _ = std::fs::remove_dir_all(&vault);
    let now = clock::now_ms();
    // Two tasks that came due two and three minutes ago (one stack of two
    // in the control centre; times are whole minutes, so "three" can be
    // nearly four, inside the five minutes before the first run that still
    // arrive), and a reading an hour and a half from now (Next up, when
    // that is still today).
    let at = |offset: i64| (organize::time::local_day(now + offset, clock::zone()), organize::time::local_hm(now + offset, clock::zone()));
    let (today, due) = at(-2 * 60_000);
    let (earlier_day, earlier) = at(-3 * 60_000);
    let (later_day, later) = at(90 * 60_000);
    for (path, text) in [
        ("Welcome.md".to_owned(), "# Welcome\n\nRibbon test.\n".to_owned()),
        ("Practice.md".to_owned(), "# Practice\n\nAnother note.\n".to_owned()),
        (
            "Tasks/Inbox.md".to_owned(),
            format!(
                "- [ ] Water the ferns 📅 {today} ⏰ {due}\n- [ ] Send invoice 📅 {earlier_day} ⏰ {earlier}\n- [ ] Tobira ch. 4 reading 📅 {later_day} ⏰ {later}\n"
            ),
        ),
        (".second-brain/settings.md".to_owned(), SETTINGS.to_owned()),
    ] {
        let file = vault.join(path);
        let _ = std::fs::create_dir_all(file.parent().unwrap());
        let _ = std::fs::write(file, text);
    }
    vault
}

fn settings_file(vault: &Path) -> String {
    std::fs::read_to_string(vault.join(".second-brain/settings.md")).unwrap_or_default()
}

/// The ribbon the file holds (completed), as the ribbon reads it.
fn saved(vault: &Path) -> Vec<RibbonEntry> {
    note_model::settings::read_settings(&settings_file(vault)).map(|s| s.ribbon_layout()).unwrap_or_default()
}

fn shown_saved(vault: &Path) -> Vec<String> {
    shown_ids(&saved(vault))
}

struct Run {
    d: Driver,
    vault: PathBuf,
    ribbon: Entity<Ribbon>,
}

impl Run {
    fn input(&self, event: PlatformInput, cx: &mut AsyncApp) {
        self.d.with_window(cx, |window, cx| window.dispatch_event(event, cx));
        self.d.draw();
    }

    fn move_to(&self, at: Point<Pixels>, held: bool, cx: &mut AsyncApp) {
        self.input(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: at,
                pressed_button: held.then_some(MouseButton::Left),
                modifiers: Modifiers::default(),
            }),
            cx,
        );
    }

    fn down(&self, at: Point<Pixels>, button: MouseButton, cx: &mut AsyncApp) {
        self.input(
            PlatformInput::MouseDown(MouseDownEvent {
                button,
                position: at,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
    }

    fn up(&self, at: Point<Pixels>, button: MouseButton, cx: &mut AsyncApp) {
        self.input(PlatformInput::MouseUp(MouseUpEvent { button, position: at, modifiers: Modifiers::default(), click_count: 1 }), cx);
    }

    fn click(&self, at: Point<Pixels>, cx: &mut AsyncApp) {
        self.move_to(at, false, cx);
        self.down(at, MouseButton::Left, cx);
        self.up(at, MouseButton::Left, cx);
    }

    async fn glide(&self, from: Point<Pixels>, to: Point<Pixels>, steps: usize, cx: &mut AsyncApp) {
        for step in 1..=steps {
            let t = step as f32 / steps as f32;
            self.move_to(from + (to - from) * t, true, cx);
            self.d.wait(12, cx).await;
        }
    }

    fn ribbon<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&Ribbon, &App) -> R) -> R {
        cx.update(|cx| f(self.ribbon.read(cx), cx))
    }

    fn button(&self, id: &str, cx: &mut AsyncApp) -> Option<Bounds<Pixels>> {
        self.ribbon(cx, |r, cx| r.button_bounds(id, cx))
    }

    fn center(&self, id: &str, cx: &mut AsyncApp) -> Point<Pixels> {
        self.button(id, cx).map_or(point(px(22.), px(64.)), |b| b.center())
    }

    fn shown(&self, cx: &mut AsyncApp) -> Vec<String> {
        cx.update(|cx| shown_ids(&Ribbon::layout(cx)))
    }

    fn kinds(&self, cx: &mut AsyncApp) -> Vec<String> {
        self.d.read(cx, |ws, _| ws.ordered_panes().into_iter().filter_map(|id| ws.pane(&id).map(|p| p.kind.clone())).collect())
    }

    async fn settle(&self, cx: &mut AsyncApp) {
        for _ in 0..60 {
            self.d.draw();
            self.d.wait(10, cx).await;
            if !self.ribbon(cx, |r, _| r.animating()) {
                break;
            }
        }
    }

    fn dialog(&self, cx: &mut AsyncApp) -> Option<Entity<crate::settings_dialog::SettingsDialog>> {
        self.d.with_window(cx, |window, cx| crate::settings_dialog::dialog_in(window, cx)).flatten()
    }

    fn builder(&self, cx: &mut AsyncApp) -> Option<Entity<super::builder::RibbonBuilder>> {
        let dialog = self.dialog(cx)?;
        cx.update(|cx| dialog.read(cx).ribbon_builder())
    }

    /// Wheels Settings' content (over the collection, which doesn't scroll
    /// itself): negative goes down.
    async fn wheel(&self, dy: f32, cx: &mut AsyncApp) {
        self.input(
            PlatformInput::ScrollWheel(ScrollWheelEvent {
                position: point(px(1000.), px(420.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
            }),
            cx,
        );
        self.d.frames(120, cx).await;
    }

    /// Clicks one of Settings → Ribbon's buttons below the trays, scrolling
    /// down to it first and back up after.
    async fn press_button(&self, builder: &Entity<super::builder::RibbonBuilder>, name: &str, cx: &mut AsyncApp) -> bool {
        self.wheel(-600., cx).await;
        let button = cx.update(|cx| builder.read(cx).button_for_test(name));
        if let Some(button) = button {
            self.click(button.center(), cx);
            self.d.frames(150, cx).await;
        }
        self.wheel(600., cx).await;
        button.is_some()
    }

    async fn shot(&self, name: &str, bounds: Option<Bounds<Pixels>>, cx: &mut AsyncApp) {
        self.d.shot(name, bounds, cx).await;
    }
}

fn strip() -> Option<Bounds<Pixels>> {
    Some(Bounds::new(point(px(0.), px(0.)), size(px(44.), px(900.))))
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(mut d) = Driver::new("ribbon", workspace, window, path, cx) else {
        log::error!("ribbon: no window");
        return;
    };
    let vault = d.read(cx, |ws, _| ws.vault().to_owned());
    d.frames(800, cx).await;
    let Some(ribbon) = d.read(cx, |ws, _| ws.ribbon_view()) else {
        d.ok("the ribbon is a view of its own", false, "none");
        d.summary();
        return;
    };
    let mut r = Run { d, vault, ribbon };
    defaults(&mut r, cx).await;
    tooltips(&mut r, cx).await;
    reorder(&mut r, cx).await;
    keyboard(&mut r, cx).await;
    menus(&mut r, cx).await;
    settings(&mut r, cx).await;
    recovery(&mut r, cx).await;
    control(&mut r, cx).await;
    badges(&mut r, cx).await;
    let file = settings_file(&r.vault);
    r.d.ok(
        "the settings file stays a flow map the Electron app reads, with the ribbon in it",
        file.starts_with("---\n{\n") && file.contains("  ribbon:\n    [\n      { id: ") && file.contains("theme: second-brain"),
        &file,
    );
    log::info!("ribbon: final settings file:\n{file}");
    r.d.summary();
}

async fn defaults(r: &mut Run, cx: &mut AsyncApp) {
    let shown = r.shown(cx);
    // Macklin's recorded layout (`note_model::ribbon::DEFAULT`), every
    // visible action in its place: Workspaces since the Workspaces port
    // (October 19, 2026), Chat since the chat port, and Edit layout, between
    // References and Chat as in the Electron app, since layout mode's port
    // (October 20, 2026).
    // Pomodoro, Audio, Minimized tabs and Tutor mode default hidden since
    // the control centre holds them (November 10, 2026).
    let expected = [
        "new-note",
        "daily-note",
        "search",
        "launcher",
        "activity",
        "references",
        "layout",
        "chat",
        "schedule",
        "tasks",
        "space",
        "notifications",
        "workspaces",
        "settings",
    ];
    r.d.ok("a vault without a ribbon key shows Macklin's layout", shown == expected, format!("{shown:?}"));
    let layout = r.ribbon(cx, |_, cx| Ribbon::layout(cx));
    r.d.ok(
        "the default keeps every action, piano and code added hidden",
        layout == default_ribbon() && layout.len() == note_model::ribbon::RIBBON_IDS.len(),
        format!("{layout:?}"),
    );
    let foot = r.button("settings", cx).map(|b| f32::from(b.bottom())).unwrap_or_default();
    let top = r.button("new-note", cx).map(|b| f32::from(b.top())).unwrap_or_default();
    r.d.ok(
        "the first button sits 48px down and the last 8px above the foot",
        (top - 48.).abs() < 0.5 && (foot - 892.).abs() < 0.5,
        format!("{top} {foot}"),
    );
    r.shot("default", strip(), cx).await;

    // App launcher (October 27, 2026): the applet launcher popup, no tab added.
    let panes = r.kinds(cx).len();
    let at = r.center("launcher", cx);
    r.click(at, cx);
    r.d.frames(60, cx).await;
    let open = cx.update(|cx| super::super::launcher_popup::current(cx).is_some());
    r.d.ok(
        "App launcher opens the launcher popup without adding a tab",
        open && r.kinds(cx).len() == panes,
        format!("open {open}, panes {panes} → {}", r.kinds(cx).len()),
    );
    r.shot("launcher", None, cx).await;
    r.d.key(53, "\u{1b}", 0);
    r.d.frames(60, cx).await;
    let closed = cx.update(|cx| super::super::launcher_popup::current(cx).is_none());
    r.d.ok("Escape closes it", closed, "still open");
}

async fn tooltips(r: &mut Run, cx: &mut AsyncApp) {
    let new_note = r.center("new-note", cx);
    r.move_to(point(px(300.), px(400.)), false, cx);
    r.move_to(new_note, false, cx);
    r.d.wait(250, cx).await;
    r.d.draw();
    let early = r.ribbon(cx, |r, _| r.tip_for_test());
    r.d.ok("a tooltip waits for a sustained hover", early.is_none(), format!("{early:?}"));
    let shown = r.d.until(900, cx, |cx| cx.update(|cx| r.ribbon.read(cx).tip_for_test()).as_deref() == Some("new-note")).await;
    r.d.ok("after 600 ms it names the button, with its shortcut", shown.is_some_and(|t| t.as_millis() >= 250), format!("{shown:?}"));
    r.shot("tooltip", Some(Bounds::new(point(px(0.), px(30.)), size(px(320.), px(110.)))), cx).await;
    let search = r.center("search", cx);
    r.move_to(search, false, cx);
    r.d.wait(60, cx).await;
    r.d.draw();
    let handed = r.ribbon(cx, |r, _| r.tip_for_test());
    r.d.ok("moving to a neighbour shows its tooltip at once", handed.as_deref() == Some("search"), format!("{handed:?}"));
    // Holding dismisses it; Escape then drops what was picked up and no action fires.
    r.down(search, MouseButton::Left, cx);
    r.d.draw();
    let dismissed = r.ribbon(cx, |r, _| r.tip_for_test()).is_none();
    r.d.wait(360, cx).await;
    r.d.draw();
    let picked = r.ribbon(cx, |r, _| r.drag_for_test());
    r.d.ok(
        "pressing dismisses the tooltip, and holding 300 ms picks the button up",
        dismissed && picked.as_ref().is_some_and(|(id, _, _)| id == "search"),
        format!("{picked:?}"),
    );
    r.d.key(53, "\u{1b}", 0);
    r.up(search, MouseButton::Left, cx);
    r.d.frames(150, cx).await;
    let palette = r.d.with_window(cx, |window, cx| crate::tools::palette::current(window, cx).is_some()).unwrap_or(false);
    let dropped = r.ribbon(cx, |r, _| r.drag_for_test()).is_none();
    r.d.ok(
        "Escape cancels the pickup and the release doesn't search",
        dropped && !palette,
        format!("drag gone {dropped}, palette {palette}"),
    );
    r.move_to(point(px(600.), px(400.)), false, cx);
}

async fn reorder(r: &mut Run, cx: &mut AsyncApp) {
    let before_file = settings_file(&r.vault);
    let initial = r.shown(cx);
    let kinds = r.kinds(cx);
    // Recent notes up to the top: the slot and its neighbours move live.
    let from = r.center("activity", cx);
    let target = r.button("new-note", cx).unwrap();
    r.move_to(from, false, cx);
    r.down(from, MouseButton::Left, cx);
    r.d.wait(360, cx).await;
    r.d.draw();
    r.glide(from, point(target.center().x, target.top() + px(1.)), 8, cx).await;
    let preview = r.ribbon(cx, |r, _| r.drag_for_test());
    let drawn = r.ribbon(cx, |r, cx| super::shown_ids(&r.displayed(cx)));
    let moving = r.ribbon(cx, |r, _| r.animating());
    r.d.ok(
        "dragging shows the action ahead of New note before it is dropped",
        preview.as_ref().is_some_and(|(_, before, valid)| before.as_deref() == Some("new-note") && *valid)
            && drawn.first().map(String::as_str) == Some("activity"),
        format!("{preview:?} {drawn:?}"),
    );
    r.d.ok("the neighbours glide aside (springs, not a jump)", moving || crate::motion::reduce_motion(), moving);
    r.shot("drag", Some(Bounds::new(point(px(0.), px(30.)), size(px(120.), px(260.)))), cx).await;
    // A still pointer in the slot keeps the arrangement.
    let slot = r.button("activity", cx).unwrap();
    r.move_to(slot.center(), true, cx);
    r.move_to(slot.center() + point(px(1.), px(1.)), true, cx);
    let steady = r.ribbon(cx, |r, _| r.drag_for_test());
    r.d.ok(
        "a pointer resting in the slot doesn't shuffle it",
        steady.as_ref().map(|(_, b, _)| b.clone()) == preview.as_ref().map(|(_, b, _)| b.clone()),
        format!("{steady:?}"),
    );
    r.up(slot.center(), MouseButton::Left, cx);
    r.d.frames(120, cx).await;
    let saved_order = shown_saved(&r.vault);
    r.d.ok(
        "the drop is saved to the vault's settings, in its flow map",
        saved_order.first().map(String::as_str) == Some("activity") && settings_file(&r.vault).starts_with("---\n{\n"),
        format!("{saved_order:?}"),
    );
    r.d.ok("reordering never runs the action", r.kinds(cx) == kinds, format!("{:?}", r.kinds(cx)));
    r.settle(cx).await;
    let settled = r.button("activity", cx).map(|b| f32::from(b.top()));
    r.d.ok("the drop settles in its place", settled.is_some_and(|y| (y - 48.).abs() < 0.5), format!("{settled:?}"));
    let after_drop = settings_file(&r.vault);
    let _ = before_file;

    // A release away from the ribbon puts everything back.
    let order = r.shown(cx);
    let from = r.center("search", cx);
    r.move_to(from, false, cx);
    r.down(from, MouseButton::Left, cx);
    r.d.wait(360, cx).await;
    r.d.draw();
    r.glide(from, point(px(200.), from.y + px(40.)), 6, cx).await;
    let outside = r.ribbon(cx, |r, _| r.drag_for_test()).is_some_and(|(_, _, valid)| !valid);
    r.up(point(px(200.), from.y + px(40.)), MouseButton::Left, cx);
    r.d.frames(100, cx).await;
    r.d.ok(
        "dropping outside the ribbon changes nothing",
        outside && r.shown(cx) == order && settings_file(&r.vault) == after_drop,
        format!("outside {outside}"),
    );

    // Escape mid-drag.
    let from = r.center("tasks", cx);
    let to = r.center("new-note", cx);
    r.move_to(from, false, cx);
    r.down(from, MouseButton::Left, cx);
    r.d.wait(360, cx).await;
    r.d.draw();
    r.glide(from, to, 6, cx).await;
    r.d.key(53, "\u{1b}", 0);
    r.up(to, MouseButton::Left, cx);
    r.d.frames(100, cx).await;
    r.d.ok(
        "Escape mid-drag restores the arrangement and saves nothing",
        r.shown(cx) == order && settings_file(&r.vault) == after_drop,
        format!("{:?}", r.shown(cx)),
    );

    // Moving before the hold completes is an ordinary press: References opens.
    let at = r.center("references", cx);
    r.move_to(at, false, cx);
    r.down(at, MouseButton::Left, cx);
    r.d.wait(80, cx).await;
    r.move_to(at + point(px(8.), px(0.)), true, cx);
    r.d.wait(320, cx).await;
    r.d.draw();
    let no_pickup = r.ribbon(cx, |r, _| r.drag_for_test()).is_none();
    r.up(at + point(px(8.), px(0.)), MouseButton::Left, cx);
    let opened = r
        .d
        .until(1500, cx, |cx| r.d.read(cx, |ws, _| ws.ordered_panes().iter().any(|id| ws.pane(id).is_some_and(|p| p.kind == "references"))))
        .await
        .is_some();
    r.d.ok("an early move doesn't pick up, and the press still opens References", no_pickup && opened, format!("{no_pickup} {opened}"));
    // An ordinary click: Recent notes.
    let at = r.center("activity", cx);
    r.click(at, cx);
    let opened = r
        .d
        .until(1500, cx, |cx| r.d.read(cx, |ws, _| ws.ordered_panes().iter().any(|id| ws.pane(id).is_some_and(|p| p.kind == "activity"))))
        .await
        .is_some();
    r.d.ok("a click on Recent notes opens it", opened, opened);
    let _ = initial;
}

async fn keyboard(r: &mut Run, cx: &mut AsyncApp) {
    let ribbon = r.ribbon.clone();
    r.d.with_window(cx, |window, cx| ribbon.update(cx, |ribbon, cx| ribbon.focus_with_keyboard(Some("references"), window, cx)));
    r.d.frames(80, cx).await;
    let before = r.shown(cx);
    r.d.key(126, "\u{F700}", ALT);
    r.d.frames(80, cx).await;
    let up = r.shown(cx);
    let i = before.iter().position(|id| id == "references").unwrap_or(0);
    let moved = up.iter().position(|id| id == "references") == Some(i.saturating_sub(1));
    r.d.ok(
        "⌥↑ moves the focused button above its neighbour, and saves",
        moved && shown_saved(&r.vault) == up,
        format!("{before:?} → {up:?}"),
    );
    r.shot("keyboard", Some(Bounds::new(point(px(0.), px(30.)), size(px(320.), px(260.)))), cx).await;
    r.d.key(125, "\u{F701}", ALT);
    r.d.frames(80, cx).await;
    r.d.ok("⌥↓ moves it back", r.shown(cx) == before, format!("{:?}", r.shown(cx)));
    // A save that fails (the settings folder read-only) keeps the order and says so.
    let folder = r.vault.join(".second-brain");
    let mode = |m: u32| {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(m));
    };
    mode(0o555);
    r.d.key(126, "\u{F700}", ALT);
    r.d.frames(150, cx).await;
    mode(0o755);
    let error = r.ribbon(cx, |r, _| r.error_for_test());
    r.d.ok(
        "a save that fails keeps the order and shows “Couldn’t save ribbon order.”",
        r.shown(cx) == before && shown_saved(&r.vault) == before && error.as_deref() == Some("Couldn’t save ribbon order. Try again."),
        format!("{error:?}"),
    );
    r.shot("save-error", Some(Bounds::new(point(px(0.), px(780.)), size(px(460.), px(120.)))), cx).await;
    let ribbon = r.ribbon.clone();
    cx.update(|cx| {
        ribbon.update(cx, |ribbon, cx| {
            ribbon.error = None;
            cx.notify();
        })
    });
    let ribbon = r.ribbon.clone();
    r.d.with_window(cx, |window, cx| ribbon.update(cx, |ribbon, cx| ribbon.focus_with_keyboard(Some("references"), window, cx)));
    r.d.frames(60, cx).await;
    r.d.key(125, "\u{F701}", 0);
    let focused = r.ribbon(cx, |r, _| r.focused_for_test());
    let next = before.get(i + 1).cloned();
    r.d.ok(
        "↓ moves keyboard focus to the next button, and its tooltip shows",
        focused == next && r.ribbon(cx, |r, _| r.tip_for_test()) == next,
        format!("{focused:?}"),
    );
    r.d.key(53, "\u{1b}", 0);
    r.d.frames(60, cx).await;
}

async fn menus(r: &mut Run, cx: &mut AsyncApp) {
    // Right-clicking the ribbon's blank space: Configure ribbon….
    let space = r.button("space", cx).map_or(point(px(22.), px(500.)), |b| b.center());
    r.move_to(space, false, cx);
    r.down(space, MouseButton::Right, cx);
    r.up(space, MouseButton::Right, cx);
    r.d.frames(150, cx).await;
    let kind = r.ribbon(cx, |r, _| r.menu_open_for_test());
    r.d.ok("right-clicking the ribbon's blank space opens its menu", kind == Some("ribbon"), format!("{kind:?}"));
    r.shot("menu", Some(Bounds::new(point(px(0.), space.y - px(20.)), size(px(320.), px(90.)))), cx).await;
    r.d.key(125, "\u{F701}", 0);
    r.d.key(36, "\r", 0);
    let opened =
        r.d.until(1500, cx, |cx| {
            let dialog = r.d.with_window(cx, |window, cx| crate::settings_dialog::dialog_in(window, cx)).flatten();
            dialog.is_some_and(|d| cx.update(|cx| d.read(cx).category()) == crate::settings_dialog::Category::Ribbon)
        })
        .await
        .is_some();
    r.d.ok("Configure ribbon… opens Settings → Ribbon", opened, opened);
    r.d.frames(200, cx).await;
}

/// Settings → Ribbon, opened by the menu above.
async fn settings(r: &mut Run, cx: &mut AsyncApp) {
    let Some(builder) = r.builder(cx) else {
        r.d.ok("Settings → Ribbon shows the builder", false, "none");
        return;
    };
    r.d.frames(200, cx).await;
    let dialog_box = Some(Bounds::new(point(px(210.), px(95.)), size(px(980.), px(710.))));
    r.shot("settings", dialog_box, cx).await;
    let order = |cx: &mut AsyncApp| cx.update(|cx| builder.read(cx).order_for_test(cx));
    let tile = |id: &str, cx: &mut AsyncApp| cx.update(|cx| builder.read(cx).tile_for_test(id)).map(|(_, b)| b);
    let (bar, collection) = order(cx);
    let layout = saved(&r.vault);
    let visible: Vec<String> = layout.iter().filter(|e| e.visible).map(|e| e.id.clone()).collect();
    let hidden: Vec<String> = note_model::ribbon::RIBBON_IDS
        .iter()
        .filter(|id| layout.iter().any(|e| &e.id == *id && !e.visible))
        .map(|id| id.to_string())
        .collect();
    r.d.ok(
        "the preview lists the ribbon's actions in order, the collection the rest in catalog order",
        bar == visible && collection == hidden,
        format!("{bar:?} {collection:?}"),
    );
    let marked = bar.iter().any(|id| id == "chat");
    r.d.ok("the preview lists Chat and Edit layout with the rest", marked && bar.iter().any(|id| id == "layout"), format!("{bar:?}"));

    // Select Search, then Remove from ribbon.
    let Some(search) = tile("search", cx) else { return };
    r.click(search.center(), cx);
    r.d.frames(100, cx).await;
    let selected = cx.update(|cx| builder.read(cx).selected_for_test());
    r.d.ok("clicking an icon selects it", selected.as_deref() == Some("search"), format!("{selected:?}"));
    r.shot("settings-selected", dialog_box, cx).await;
    r.press_button(&builder, "visibility", cx).await;
    r.d.ok(
        "Remove from ribbon hides it on the ribbon and in the file",
        !r.shown(cx).contains(&"search".to_owned()) && !shown_saved(&r.vault).contains(&"search".to_owned()),
        format!("{:?}", r.shown(cx)),
    );
    r.press_button(&builder, "visibility", cx).await;
    r.d.ok("Add to ribbon shows it again", r.shown(cx).contains(&"search".to_owned()), format!("{:?}", r.shown(cx)));

    let drag = |r: &Run, from: Bounds<Pixels>, to: Point<Pixels>, cancel: bool, cx: &mut AsyncApp| {
        let start = from.center();
        r.move_to(start, false, cx);
        r.down(start, MouseButton::Left, cx);
        r.move_to(start + point(px(8.), px(8.)), true, cx);
        let steps = 10;
        for step in 1..=steps {
            let t = step as f32 / steps as f32;
            r.move_to(start + (to - start) * t, true, cx);
        }
        r.move_to(to, true, cx);
        if cancel {
            r.d.key(53, "\u{1b}", 0);
        }
        r.up(to, MouseButton::Left, cx);
    };

    // Within the preview: References before Open today's note (Escape first, then for real).
    let file = settings_file(&r.vault);
    let (bar_before, _) = order(cx);
    let (Some(references), Some(daily)) = (tile("references", cx), tile("daily-note", cx)) else { return };
    drag(r, references, point(daily.center().x, daily.top() + px(2.)), true, cx);
    r.d.frames(120, cx).await;
    r.d.ok(
        "Escape during a settings drag rolls back without saving",
        order(cx).0 == bar_before && settings_file(&r.vault) == file,
        format!("{:?}", order(cx).0),
    );
    // The ghost while dragging: a picture mid-drag.
    let start = references.center();
    r.move_to(start, false, cx);
    r.down(start, MouseButton::Left, cx);
    r.move_to(start + point(px(8.), px(8.)), true, cx);
    let to = point(daily.center().x, daily.top() + px(2.));
    for step in 1..=10 {
        r.move_to(start + (to - start) * (step as f32 / 10.), true, cx);
    }
    let dragging = cx.update(|cx| builder.read(cx).dragging_for_test());
    r.shot("settings-drag", dialog_box, cx).await;
    r.up(to, MouseButton::Left, cx);
    r.d.frames(150, cx).await;
    let (bar_after, _) = order(cx);
    let daily_index = bar_after.iter().position(|id| id == "daily-note");
    let ref_index = bar_after.iter().position(|id| id == "references");
    r.d.ok(
        "dragging within the preview reorders the ribbon and saves",
        dragging.as_deref() == Some("references")
            && ref_index.is_some()
            && ref_index.map(|i| i + 1) == daily_index
            && shown_saved(&r.vault).iter().position(|id| id == "references").map(|i| i + 1)
                == shown_saved(&r.vault).iter().position(|id| id == "daily-note"),
        format!("{bar_after:?}"),
    );

    // From the collection onto the preview, and back.
    let catalog = order(cx).1;
    let (Some(files), Some(first)) = (tile("files", cx), tile(&bar_after[0], cx)) else { return };
    drag(r, files, point(first.center().x, first.top() + px(2.)), false, cx);
    r.d.frames(150, cx).await;
    r.d.ok(
        "dragging Files onto the preview adds it to the ribbon, at the top",
        r.shown(cx).first().map(String::as_str) == Some("files"),
        format!("{:?}", r.shown(cx)),
    );
    let (Some(files), Some(collection_box)) = (tile("files", cx), Some(cx.update(|cx| builder.read(cx).regions_for_test().1))) else {
        return;
    };
    drag(r, files, collection_box.center(), false, cx);
    r.d.frames(150, cx).await;
    r.d.ok(
        "dragging it back to the collection removes it, at its catalog place",
        !r.shown(cx).contains(&"files".to_owned()) && order(cx).1 == catalog,
        format!("{:?}", order(cx).1),
    );
    // Within the collection: the catalog keeps its order, and nothing saves.
    let file = settings_file(&r.vault);
    let (Some(files), Some(calendar)) = (tile("files", cx), tile("calendar", cx)) else { return };
    drag(r, files, calendar.center(), false, cx);
    r.d.frames(120, cx).await;
    r.d.ok(
        "the collection can't be reordered by dragging",
        order(cx).1 == catalog && settings_file(&r.vault) == file,
        format!("{:?}", order(cx).1),
    );
    // A release outside both regions.
    let (Some(files), Some(bar_first)) = (tile("files", cx), tile(&order(cx).0[0], cx)) else { return };
    let _ = bar_first;
    drag(r, files, point(files.center().x, px(880.)), false, cx);
    r.d.frames(120, cx).await;
    r.d.ok(
        "a release outside both regions rolls back",
        order(cx).1 == catalog && settings_file(&r.vault) == file,
        format!("{:?}", order(cx)),
    );

    // The left pane toggle, from the collection with Add to ribbon.
    if let Some(left) = tile("left-pane", cx) {
        r.click(left.center(), cx);
        r.d.frames(80, cx).await;
        r.press_button(&builder, "visibility", cx).await;
    }
    r.d.ok(
        "Add to ribbon puts the left pane toggle on the ribbon",
        r.shown(cx).contains(&"left-pane".to_owned()),
        format!("{:?}", r.shown(cx)),
    );
    // Delete toggles the focused icon (Calendar, after a click).
    if let Some(calendar) = tile("calendar", cx) {
        r.click(calendar.center(), cx);
        r.d.frames(60, cx).await;
        r.d.key(51, "\u{7f}", 0);
        r.d.frames(120, cx).await;
    }
    let added = r.shown(cx).contains(&"calendar".to_owned());
    r.d.key(51, "\u{7f}", 0);
    r.d.frames(120, cx).await;
    r.d.ok("Delete adds the focused icon, and again removes it", added && !r.shown(cx).contains(&"calendar".to_owned()), added);
    // ⌥↓ on a preview icon.
    let bar_now = order(cx).0;
    if let Some(new_note) = tile("new-note", cx) {
        r.click(new_note.center(), cx);
        r.d.frames(60, cx).await;
        r.d.key(125, "\u{F701}", ALT);
        r.d.frames(120, cx).await;
    }
    let bar_moved = order(cx).0;
    let i = bar_now.iter().position(|id| id == "new-note");
    r.d.ok(
        "⌥↓ on a preview icon moves it past its neighbour",
        i.is_some() && bar_moved.iter().position(|id| id == "new-note") == i.map(|i| i + 1),
        format!("{bar_now:?} → {bar_moved:?}"),
    );

    // Search.
    let dialog = r.dialog(cx).unwrap();
    r.d.with_window(cx, |window, cx| dialog.update(cx, |d, cx| d.set_query_for_test("flexible space", window, cx)));
    r.d.frames(150, cx).await;
    let found = order(cx);
    r.d.ok("search keeps only matching icons", found.0 == ["space"] && found.1.is_empty(), format!("{found:?}"));
    r.shot("settings-search", dialog_box, cx).await;
    r.d.with_window(cx, |window, cx| dialog.update(cx, |d, cx| d.set_query_for_test("ribbon nonexistent", window, cx)));
    r.d.frames(100, cx).await;
    let none = r.builder(cx).is_none_or(|b| cx.update(|cx| b.read(cx).order_for_test(cx)) == (vec![], vec![]));
    r.d.ok("a query matching nothing shows no icons", none, none);
    r.d.with_window(cx, |window, cx| dialog.update(cx, |d, cx| d.set_query_for_test("", window, cx)));
    r.d.with_window(cx, |window, cx| dialog.update(cx, |d, cx| d.set_category(crate::settings_dialog::Category::Ribbon, window, cx)));
    r.d.frames(150, cx).await;

    // Close; the toggle's menu has Configure ribbon… above its targets.
    r.d.key(53, "\u{1b}", 0);
    r.d.frames(150, cx).await;
    let closed = r.dialog(cx).is_none();
    let toggle = r.center("left-pane", cx);
    r.move_to(toggle, false, cx);
    r.down(toggle, MouseButton::Right, cx);
    r.up(toggle, MouseButton::Right, cx);
    r.d.frames(150, cx).await;
    let kind = r.ribbon(cx, |r, _| r.menu_open_for_test());
    r.d.ok(
        "right-clicking the left pane toggle opens its target menu with Configure ribbon…",
        closed && kind == Some("toggle"),
        format!("{closed} {kind:?}"),
    );
    r.shot("toggle-menu", Some(Bounds::new(point(px(0.), toggle.y - px(30.)), size(px(420.), px(240.)))), cx).await;
    r.d.key(53, "\u{1b}", 0);
    r.d.frames(100, cx).await;
    // Left click on the toggle still hides its target.
    let files_group = r.d.read(cx, |ws, _| ws.toggle_target(super::Slot::Left).map(|t| t.groups()));
    r.click(toggle, cx);
    r.d.frames(400, cx).await;
    let hidden = r.d.read(cx, |ws, _| {
        files_group.as_ref().is_some_and(|g| !ws.target_visible(&pane_layout::toggle::ToggleTarget::Group(g[0].clone())))
    });
    r.click(toggle, cx);
    r.d.frames(400, cx).await;
    r.d.ok("a click on the left pane toggle hides and shows its target", hidden, format!("{files_group:?}"));

    // Reset, from Settings again (opened with ⌘, this time, then the category).
    r.d.key(43, ",", CMD);
    r.d.frames(200, cx).await;
    if let Some(dialog) = r.dialog(cx) {
        r.d.with_window(cx, |window, cx| dialog.update(cx, |d, cx| d.set_category(crate::settings_dialog::Category::Ribbon, window, cx)));
    }
    r.d.frames(200, cx).await;
    if let Some(builder) = r.builder(cx) {
        r.press_button(&builder, "reset", cx).await;
    }
    r.d.ok(
        "Reset ribbon restores Macklin's layout, in the file too",
        saved(&r.vault) == default_ribbon() && r.ribbon(cx, |_, cx| Ribbon::layout(cx)) == default_ribbon(),
        format!("{:?}", shown_saved(&r.vault)),
    );
    let footer = r.dialog(cx).map(|d| cx.update(|cx| d.read(cx).footer_for_test()));
    r.d.ok("the footer says the change saved", footer.as_deref() == Some("Changes saved"), format!("{footer:?}"));
    r.d.key(53, "\u{1b}", 0);
    r.d.frames(100, cx).await;
    // A clicked button in the dialog holds focus; Escape still closes it.
    let closed = r.d.with_window(cx, |window, cx| crate::settings_dialog::dialog_in(window, cx).is_none()).unwrap_or(false);
    r.d.ok("Escape closes Settings after a button in it was clicked", closed, "still open");
    r.d.frames(150, cx).await;
}

async fn recovery(r: &mut Run, cx: &mut AsyncApp) {
    let hidden: Vec<RibbonEntry> = default_ribbon().into_iter().map(|e| RibbonEntry::new(&e.id, false)).collect();
    let saved_all = cx.update(|cx| crate::appearance::save_with(|old| note_model::settings::set_ribbon(old, &hidden), cx));
    r.d.frames(150, cx).await;
    r.d.ok(
        "with every action hidden the ribbon is empty",
        saved_all.is_ok() && r.shown(cx).is_empty(),
        format!("{saved_all:?} {:?}", r.shown(cx)),
    );
    r.shot("empty", strip(), cx).await;
    let at = point(px(22.), px(400.));
    r.move_to(at, false, cx);
    r.down(at, MouseButton::Right, cx);
    r.up(at, MouseButton::Right, cx);
    r.d.frames(150, cx).await;
    let kind = r.ribbon(cx, |r, _| r.menu_open_for_test());
    r.d.key(53, "\u{1b}", 0);
    r.d.frames(80, cx).await;
    r.d.key(43, ",", CMD);
    let opened = r
        .d
        .until(1500, cx, |cx| r.d.with_window(cx, |window, cx| crate::settings_dialog::dialog_in(window, cx).is_some()).unwrap_or(false))
        .await
        .is_some();
    r.d.ok("an empty ribbon still has its menu, and ⌘, opens Settings", kind == Some("ribbon") && opened, format!("{kind:?} {opened}"));
    r.d.key(53, "\u{1b}", 0);
    let _ = cx.update(|cx| crate::appearance::save_with(|old| note_model::settings::set_ribbon(old, &default_ribbon()), cx));
    r.d.frames(150, cx).await;
}

async fn badges(r: &mut Run, cx: &mut AsyncApp) {
    use organize::pomodoro as pomo;
    let Some(organize) = cx.update(|cx| Organize::current(cx)) else {
        r.d.ok("the Organize state runs", false, "none");
        return;
    };
    // The Pomodoro button, hidden by default since the control centre, is
    // shown for these steps.
    let shown = note_model::ribbon::set_visible(&default_ribbon(), "pomodoro", true);
    let _ = cx.update(|cx| crate::appearance::save_with(|old| note_model::settings::set_ribbon(old, &shown), cx));
    r.d.frames(200, cx).await;
    let foot = Some(Bounds::new(point(px(0.), px(740.)), size(px(44.), px(160.))));

    // The Pomodoro badge: the minutes left, redrawn by the minute.
    cx.update(|cx| organize.update(cx, |o, cx| o.pomodoro_change(cx, |state, settings, now| pomo::start(state, settings, now))));
    r.d.frames(300, cx).await;
    let minutes = cx.update(|cx| r.ribbon.read(cx).pomodoro_badge().read(cx).minutes_for_test());
    r.d.ok("a running session shows its minutes on the Pomodoro button", minutes == Some(25), format!("{minutes:?}"));
    r.shot("pomodoro", foot, cx).await;
    let draws = |cx: &mut AsyncApp| {
        cx.update(|cx| {
            (r.ribbon.read(cx).pomodoro_badge().read(cx).draws + r.ribbon.read(cx).bell_ring().read(cx).draws, r.ribbon.read(cx).renders)
        })
    };
    // Three seconds of a running session, frames drawn as a display would:
    // first without the floating timer (which redraws itself, and with it
    // the window's root, every second), then with it.
    let measure = |widget: bool, cx: &mut AsyncApp| {
        cx.update(|cx| crate::appearance::save("pomodoroWidget", note_model::settings::SettingValue::Bool(widget), cx))
    };
    let mut counts = Vec::new();
    for widget in [false, true] {
        let _ = measure(widget, cx);
        r.d.frames(300, cx).await;
        crate::host::perf::ENABLED.store(true, std::sync::atomic::Ordering::Relaxed);
        crate::host::perf::RENDERS.lock().unwrap().clear();
        let (badge0, ribbon0) = draws(cx);
        r.d.frames(3000, cx).await;
        let (badge1, ribbon1) = draws(cx);
        let workspace_renders = crate::host::perf::RENDERS.lock().unwrap().len();
        crate::host::perf::ENABLED.store(false, std::sync::atomic::Ordering::Relaxed);
        log::info!(
            "ribbon: 3 s of a running session, floating timer {}: badge {} draws, ribbon {}, workspace {}",
            if widget { "on" } else { "off" },
            badge1 - badge0,
            ribbon1 - ribbon0,
            workspace_renders
        );
        counts.push((badge1 - badge0, ribbon1 - ribbon0, workspace_renders));
    }
    r.d.ok(
        "the badge, the bell's ring, the ribbon and the panes don't redraw every second",
        counts[0].0 <= 2 && counts[0].1 <= 1 && counts[0].2 <= 1,
        format!("{counts:?}"),
    );
    clock::advance_for_test(61_000);
    cx.update(|cx| organize.read(cx).poke_for_test());
    // The badge's own minute timer runs on real time; the moved clock shows
    // at its next redraw (the floating timer's, within a second, here).
    r.d.until(2500, cx, |cx| cx.update(|cx| r.ribbon.read(cx).pomodoro_badge().read(cx).minutes_for_test()) == Some(24)).await;
    let later = cx.update(|cx| r.ribbon.read(cx).pomodoro_badge().read(cx).minutes_for_test());
    let state = cx.update(|cx| {
        let o = organize.read(cx);
        (o.pomodoro.status, o.pomodoro.ends_at.map(|e| e - clock::now_ms()))
    });
    log::info!("ribbon: after a minute: badge {later:?}, pomodoro {state:?}");
    r.d.ok("a minute later it shows one less", later == Some(24), format!("{later:?}"));
    // Its own timer: without the floating timer, the clock 1.2 s before a
    // minute ends; the badge alone redraws when it does.
    let _ = measure(false, cx);
    r.d.frames(300, cx).await;
    let left = cx.update(|cx| organize.read(cx).pomodoro.ends_at.map(|e| e - clock::now_ms())).unwrap_or(0);
    clock::advance_for_test(left.rem_euclid(60_000) - 1200);
    let badge = cx.update(|cx| r.ribbon.read(cx).pomodoro_badge().clone());
    cx.update(|cx| badge.update(cx, |_, cx| cx.notify()));
    r.d.frames(100, cx).await;
    crate::host::perf::ENABLED.store(true, std::sync::atomic::Ordering::Relaxed);
    crate::host::perf::RENDERS.lock().unwrap().clear();
    let (badge0, _) = draws(cx);
    let ticked = r.d.until(3000, cx, |cx| cx.update(|cx| badge.read(cx).minutes_for_test()) == Some(23)).await;
    r.d.frames(200, cx).await;
    let (badge1, _) = draws(cx);
    let workspace_renders = crate::host::perf::RENDERS.lock().unwrap().len();
    crate::host::perf::ENABLED.store(false, std::sync::atomic::Ordering::Relaxed);
    r.d.ok(
        "at the minute the badge redraws by itself, once, and the panes don't",
        ticked.is_some_and(|t| t.as_millis() >= 900) && badge1 - badge0 <= 2 && workspace_renders <= 1,
        format!("{ticked:?} badge {} workspace {workspace_renders}", badge1 - badge0),
    );
    let hint = cx.update(|cx| super::badges::pomodoro_hint(cx));
    r.d.ok("its tooltip says the phase and the minutes", hint == "Focus · 23 min left", &hint);
    cx.update(|cx| organize.update(cx, |o, cx| o.pomodoro_change(cx, |state, _, _| pomo::reset(state))));
    r.d.frames(200, cx).await;
    let gone = cx.update(|cx| r.ribbon.read(cx).pomodoro_badge().read(cx).minutes_for_test()).is_none();
    r.d.ok("reset, the badge goes", gone, gone);
    let _ = cx.update(|cx| crate::appearance::save_with(|old| note_model::settings::set_ribbon(old, &default_ribbon()), cx));
    r.d.frames(150, cx).await;
}

/// The control centre (`control`): opened by the bell, what it shows, a
/// toggle clicked, a stack fanned out, Vim mode's letters, closed by a
/// second click on the bell, ⌃⌘B and Escape, the session's ring round the
/// bell and what redraws while a session runs.
async fn control(r: &mut Run, cx: &mut AsyncApp) {
    use crate::keymap::{Mode, set_mode};
    use organize::pomodoro as pomo;
    let Some(organize) = cx.update(|cx| Organize::current(cx)) else {
        r.d.ok("the Organize state runs", false, "none");
        return;
    };
    let foot = Some(Bounds::new(point(px(0.), px(740.)), size(px(44.), px(160.))));
    let unread = r.d.until(5000, cx, |cx| cx.update(|cx| r.ribbon.read(cx).bell_badge().read(cx).unread) == 2).await.is_some();
    r.d.ok("the bell counts the two arrived tasks", unread, unread);
    r.shot("bell-badge", foot, cx).await;
    let bell = r.center("notifications", cx);
    r.click(bell, cx);
    r.d.frames(250, cx).await;
    let control = r.ribbon(cx, |r, _| r.control_for_test());
    let panel = r.ribbon(cx, |r, cx| r.bell_for_test(cx));
    let read = cx.update(|cx| r.ribbon.read(cx).bell_badge().read(cx).unread) == 0;
    r.d.ok(
        "the bell opens the control centre and marks its notifications read",
        control.is_some() && panel.is_some() && read,
        format!("{} {read}", control.is_some()),
    );
    let (Some(control), Some(panel)) = (control, panel) else { return };
    r.d.frames(800, cx).await;
    let drawn = cx.update(|cx| control.read(cx).drawn.get());
    let window = r.d.with_window(cx, |window, _| window.viewport_size()).unwrap_or(size(px(1400.), px(900.)));
    log::info!("ribbon: the control centre drawn at {drawn:?}");
    // Beside the bell as its panel was: 4 px from the button.
    let inside = r.button("notifications", cx).is_some_and(|b| drawn.left() >= b.right())
        && drawn.top() >= px(0.)
        && drawn.bottom() <= window.height
        && (f32::from(drawn.size.width) - super::control::WIDTH).abs() < 1.;
    r.d.ok("it sits beside the ribbon, 356 px wide, inside the window", inside, format!("{drawn:?}"));
    let around = Bounds::new(drawn.origin - point(px(52.), px(8.)), size(drawn.size.width + px(60.), drawn.size.height + px(16.)));
    r.shot("control", Some(around), cx).await;
    let (next, _) = cx.update(|cx| control.read(cx).shown_for_test());
    let later_today = organize::time::local_day(clock::now_ms() + 90 * 60_000, clock::zone()) == clock::today();
    r.d.ok(
        "Next up names the reading later today",
        !later_today || next.first().is_some_and(|(_, title)| title == "Tobira ch. 4 reading"),
        format!("{next:?}"),
    );
    let stack = cx.update(|cx| panel.read(cx).stacks_drawn.get("tasks").map(|b| b.get()));
    r.d.ok("the two tasks fold into one stack", stack.is_some_and(|b| b.size.width > px(0.)), format!("{stack:?}"));

    // A toggle: Dark pages, by a real click.
    let spot = |control: &Entity<super::control::ControlCentre>, which: super::control::Control, cx: &mut AsyncApp| {
        cx.update(|cx| control.read(cx).spots.get(&which).map(|b| b.get().center()))
    };
    let dark = crate::dark_mode::settings().enabled;
    if let Some(at) = spot(&control, super::control::Control::Dark, cx) {
        r.click(at, cx);
        r.d.frames(200, cx).await;
    }
    let flipped = crate::dark_mode::settings().enabled;
    r.d.ok("a click on Dark pages switches dark mode for web pages", flipped != dark, format!("{dark} → {flipped}"));
    r.shot("control-toggled", Some(around), cx).await;

    // The stack fans out in place, and folds again.
    if let Some(stack) = stack {
        r.click(stack.center(), cx);
        r.d.frames(250, cx).await;
    }
    let expanded = cx.update(|cx| panel.read(cx).expanded_for_test());
    r.d.ok("a click on the stack fans it out", expanded == ["tasks"], format!("{expanded:?}"));
    let drawn = cx.update(|cx| control.read(cx).drawn.get());
    let around = Bounds::new(drawn.origin - point(px(52.), px(8.)), size(drawn.size.width + px(60.), drawn.size.height + px(16.)));
    r.shot("control-stack", Some(around), cx).await;
    cx.update(|cx| panel.update(cx, |p, cx| p.set_expanded(organize::notify::Source::Task, false, cx)));
    r.d.frames(150, cx).await;

    // Vim mode: letters on every toggle and row, and a letter acts.
    cx.update(|cx| set_mode(Mode::Vim, cx));
    r.d.frames(300, cx).await;
    let still = r.ribbon(cx, |r, _| r.control_for_test()).is_some();
    let drawn = cx.update(|cx| control.read(cx).drawn.get());
    let around = Bounds::new(drawn.origin - point(px(52.), px(8.)), size(drawn.size.width + px(60.), drawn.size.height + px(16.)));
    r.shot("control-keys", Some(around), cx).await;
    r.d.key(2, "d", 0);
    r.d.frames(200, cx).await;
    let back = crate::dark_mode::settings().enabled;
    r.d.ok("in Vim mode the letter d switches Dark pages back", still && back == dark, format!("open {still}, {flipped} → {back}"));
    r.d.key(11, "b", 0);
    r.d.frames(200, cx).await;
    let closed = r.ribbon(cx, |r, _| r.control_for_test()).is_none();
    r.d.ok("and b closes it", closed, closed);
    cx.update(|cx| set_mode(Mode::Regular, cx));
    r.d.frames(200, cx).await;

    // A second click on the bell closes it; ⌃⌘B opens it, Escape closes it.
    r.click(bell, cx);
    r.d.frames(200, cx).await;
    let opened = r.ribbon(cx, |r, _| r.control_for_test()).is_some();
    r.click(bell, cx);
    r.d.frames(200, cx).await;
    let closed = r.ribbon(cx, |r, _| r.control_for_test()).is_none();
    r.d.ok("a second click on the bell closes it", opened && closed, format!("{opened} {closed}"));
    r.move_to(point(px(600.), px(400.)), false, cx);
    r.d.act(cx, |ws, window, cx| {
        if let Some(active) = ws.active_pane() {
            ws.focus_pane(&active, window, cx);
        }
    });
    r.d.frames(100, cx).await;
    r.d.key(11, "b", CTRL | CMD);
    r.d.frames(250, cx).await;
    let keyed = r.ribbon(cx, |r, _| r.control_for_test()).is_some();
    r.d.key(53, "\u{1b}", 0);
    r.d.frames(200, cx).await;
    let escaped = r.ribbon(cx, |r, _| r.control_for_test()).is_none();
    r.d.ok("⌃⌘B opens it and Escape closes it", keyed && escaped, format!("{keyed} {escaped}"));

    // The session: a ring round the bell, and a row that alone redraws each
    // second (the floating timer off: it redraws the window's root each
    // second by itself; see `badges`).
    let _ = cx.update(|cx| crate::appearance::save("pomodoroWidget", note_model::settings::SettingValue::Bool(false), cx));
    cx.update(|cx| organize.update(cx, |o, cx| o.pomodoro_change(cx, |state, settings, now| pomo::start(state, settings, now))));
    r.d.frames(300, cx).await;
    let ring = cx.update(|cx| r.ribbon.read(cx).bell_ring().read(cx).minutes_for_test());
    r.d.ok("a running session draws its ring round the bell", ring == Some(25), format!("{ring:?}"));
    r.shot("bell-ring", foot, cx).await;
    r.click(bell, cx);
    r.d.frames(400, cx).await;
    let Some(control) = r.ribbon(cx, |r, _| r.control_for_test()) else {
        r.d.ok("the bell opens it again", false, "closed");
        return;
    };
    let draws = |cx: &mut AsyncApp| {
        cx.update(|cx| {
            let c = control.read(cx);
            (c.draws, c.pomodoro_row().read(cx).draws, r.ribbon.read(cx).renders)
        })
    };
    crate::host::perf::ENABLED.store(true, std::sync::atomic::Ordering::Relaxed);
    crate::host::perf::RENDERS.lock().unwrap().clear();
    let before = draws(cx);
    r.d.frames(3000, cx).await;
    let after = draws(cx);
    let workspace_renders = crate::host::perf::RENDERS.lock().unwrap().len();
    crate::host::perf::ENABLED.store(false, std::sync::atomic::Ordering::Relaxed);
    let (panel_draws, row_draws, ribbon_draws) = (after.0 - before.0, after.1 - before.1, after.2 - before.2);
    log::info!(
        "ribbon: 3 s of the control centre with a session running: panel {panel_draws}, Pomodoro row {row_draws}, ribbon {ribbon_draws}, workspace {workspace_renders}"
    );
    // The row is drawn in the ribbon's popup, so the ribbon's view is drawn
    // again with it (its children reused); the panel and the panes aren't.
    r.d.ok(
        "with a session running its row redraws each second, the panel and the panes don't",
        (2..=5).contains(&row_draws) && panel_draws <= 1 && ribbon_draws <= row_draws + 1 && workspace_renders <= 1,
        format!("panel {panel_draws} row {row_draws} ribbon {ribbon_draws} workspace {workspace_renders}"),
    );
    let drawn = cx.update(|cx| control.read(cx).drawn.get());
    let around = Bounds::new(drawn.origin - point(px(52.), px(8.)), size(drawn.size.width + px(60.), drawn.size.height + px(16.)));
    r.shot("control-pomodoro", Some(around), cx).await;

    // Dismiss, as the bell did.
    let arrived =
        cx.update(|cx| organize.update(cx, |o, _| o.notification_view().arrived.iter().map(|a| a.item.id.clone()).collect::<Vec<_>>()));
    if let (Some(panel), Some(id)) = (r.ribbon(cx, |r, cx| r.bell_for_test(cx)), arrived.first().cloned()) {
        cx.update(|cx| panel.update(cx, |p, cx| p.dismiss(&id, cx)));
        r.d.frames(120, cx).await;
    }
    let left = cx.update(|cx| organize.update(cx, |o, _| o.notification_view().arrived.len()));
    r.d.ok("Dismiss clears the item", left + 1 == arrived.len(), format!("{left} of {}", arrived.len()));
    r.d.key(53, "\u{1b}", 0);
    cx.update(|cx| organize.update(cx, |o, cx| o.pomodoro_change(cx, |state, _, _| pomo::reset(state))));
    r.move_to(point(px(600.), px(400.)), false, cx);
    r.d.frames(200, cx).await;
}
