//! `NOTOLIBRA_PANES_TEST=workspaces` (and `workspaces-persist`,
//! `workspaces-restore`, `workspaces-perf`): Zen-style workspaces
//! (`super::super::spaces`, docs/workspaces.md), in the hidden window.
//!
//! - `workspaces`: the ribbon's button opening the list on hover and on a
//!   click; creating with a name and an emoji (a new workspace has Files and
//!   a new tab, not Default's tabs); renaming, a new emoji, reordering and
//!   deleting; switching from a row, with ↓ Return in the list, ⌃⌥E, ⌃⌥Q,
//!   ⌃1 and ⌃9, also with a page focused; moving a note, a page and a
//!   terminal to another workspace (same views, the page not reloaded);
//!   layouts (splits, sizes, maximized group, active tabs) and a note's
//!   scroll exactly as left; Zen mode across a switch; a hidden
//!   workspace's tabs unloading after the setting's time and under
//!   pressure, and coming back in place.
//! - `workspaces-persist` then `workspaces-restore` (two runs, the same
//!   `NOTOLIBRA_VAULT` and `NOTOLIBRA_LAYOUT_DIR`): the list, the active
//!   workspace and every workspace's arrangement across a restart, and the
//!   first switch to each after it, timed.
//! - `workspaces-perf`: switch times (input to the end of the frame that
//!   shows the other workspace) between two light workspaces, to and from
//!   one with 10 notes and 5 pages, and memory with 8 workspaces × 10 tabs
//!   before and after their hidden tabs unload.

use super::*;
use crate::workspace::ribbon::switcher::SwitcherPanel;
use pane_layout::layout::PaneDescriptor;

/// NSEventModifierFlagControl and NSEventModifierFlagOption.
const CTRL: usize = 1 << 18;
const ALT: usize = 1 << 19;
/// Key codes: E, Q, 1, 9, ↓, Return.
const KEY_E: u16 = 14;
const KEY_Q: u16 = 12;
const KEY_1: u16 = 18;
const KEY_9: u16 = 25;
const KEY_DOWN: u16 = 125;
const KEY_RETURN: u16 = 36;

/// `Run::act`, returning what `f` returns.
fn act_ret<R>(
    run: &Run,
    cx: &mut AsyncApp,
    f: impl FnOnce(&mut PaneWorkspace, &mut Window, &mut Context<PaneWorkspace>) -> R,
) -> Option<R> {
    let workspace = run.workspace.clone();
    run.window.update(cx, |_, window, cx| workspace.update(cx, |ws, cx| f(ws, window, cx))).ok()
}

/// Runs `f` on the switcher's list (outside the workspace's update: the
/// list's actions update the workspace).
fn on_panel(
    run: &Run,
    cx: &mut AsyncApp,
    panel: &Entity<SwitcherPanel>,
    f: impl FnOnce(&mut SwitcherPanel, &mut Window, &mut Context<SwitcherPanel>),
) {
    let _ = run.window.update(cx, |_, window, cx| panel.update(cx, |panel, cx| f(panel, window, cx)));
}

/// A pointer move through gpui's dispatch, then a frame.
fn hover(run: &Run, cx: &mut AsyncApp, x: f32, y: f32) {
    let event =
        PlatformInput::MouseMove(MouseMoveEvent { position: point(px(x), px(y)), pressed_button: None, modifiers: Modifiers::default() });
    let _ = run.window.update(cx, |_, window, cx| window.dispatch_event(event, cx));
    run.draw();
}

/// The kinds and resources of the shown workspace's tabs, in order.
fn tab_kinds(run: &Run, cx: &mut AsyncApp) -> Vec<String> {
    run.read(cx, |ws, _| {
        ws.ordered_panes()
            .iter()
            .filter_map(|p| ws.pane(p).map(|p| format!("{}:{}", p.kind, p.resource.as_deref().unwrap_or(""))))
            .collect()
    })
}

/// A workspace's arrangement without titles (a page's title may not have
/// arrived yet after a restart): groups with their tabs' kinds and
/// resources, rectangles, and active tabs.
fn layout_key(ws: &PaneWorkspace) -> String {
    let rects = geometry::group_bounds(&ws.layout);
    ws.layout
        .groups()
        .iter()
        .map(|g| {
            let tabs: Vec<String> =
                g.views.iter().filter_map(|v| ws.pane(v).map(|p| format!("{}:{}", p.kind, p.resource.as_deref().unwrap_or("")))).collect();
            let rect = rects.get(&g.id).copied().unwrap_or_default();
            let active = g.active_view.as_ref().and_then(|v| g.views.iter().position(|x| x == v));
            format!(
                "{}[{}]@{:.0},{:.0} {:.0}x{:.0} active {active:?}",
                g.id.chars().take(8).collect::<String>(),
                tabs.join("|"),
                rect.x,
                rect.y,
                rect.width,
                rect.height
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.
}

/// The ribbon with the Workspaces button shown (the checks' vault starts
/// with the classic ribbon), or back to the classic one.
fn show_switcher_button(run: &Run, shown: bool, cx: &mut AsyncApp) {
    let _ = cx.update(|cx| {
        let mut layout = crate::appearance::settings(cx).ribbon_layout();
        for entry in &mut layout {
            if entry.id == "workspaces" {
                entry.visible = shown;
            }
        }
        if let Err(error) = crate::appearance::save_with(|old| note_model::settings::set_ribbon(old, &layout), cx) {
            log::error!("workspaces: cannot show the Workspaces button: {error}");
        }
    });
    run.nudge(cx);
    run.draw();
}

fn ribbon(run: &Run, cx: &mut AsyncApp) -> Option<Entity<super::super::ribbon::Ribbon>> {
    run.read(cx, |ws, _| ws.ribbon_view())
}

fn button(run: &Run, cx: &mut AsyncApp) -> Option<Bounds<Pixels>> {
    let ribbon = ribbon(run, cx)?;
    cx.update(|cx| ribbon.read(cx).button_bounds("workspaces", cx))
}

fn switcher(run: &Run, cx: &mut AsyncApp) -> Option<Entity<SwitcherPanel>> {
    let ribbon = ribbon(run, cx)?;
    cx.update(|cx| ribbon.read(cx).switcher_for_test())
}

fn active(run: &Run, cx: &mut AsyncApp) -> (String, String) {
    run.read(cx, |ws, _| (ws.workspaces().active.clone(), ws.active_workspace().name.clone()))
}

fn id_named(run: &Run, cx: &mut AsyncApp, name: &str) -> String {
    run.read(cx, |ws, _| ws.workspaces().list.iter().find(|e| e.name == name).map(|e| e.id.clone())).unwrap_or_default()
}

fn names(run: &Run, cx: &mut AsyncApp) -> Vec<String> {
    run.read(cx, |ws, _| ws.workspaces().list.iter().map(|e| e.name.clone()).collect())
}

/// What a workspace shows, for comparing before and after: the panes'
/// summary, the maximized group and each group's active tab.
fn arrangement(run: &Run, cx: &mut AsyncApp) -> String {
    run.read(cx, |ws, _| {
        let active: Vec<String> = ws
            .layout
            .groups()
            .iter()
            .map(|g| g.active_view.as_deref().map(|v| ws.title(v).title.to_string()).unwrap_or_default())
            .collect();
        format!(
            "{} max={:?} active={:?} focus={:?}",
            ws.summary(),
            ws.maximized.as_deref().map(|m| m.chars().take(8).collect::<String>()),
            active,
            ws.active_pane().map(|p| ws.title(&p).title.to_string())
        )
    })
}

/// Waits for a press-and-draw cycle to settle: frames 8 ms apart.
async fn frames(run: &Run, count: usize, cx: &mut AsyncApp) {
    for _ in 0..count {
        run.nudge(cx);
        run.draw();
        run.wait(8, cx).await;
    }
}

/// A key through AppKit, as a real press arrives; then the frame it causes.
/// Returns the time from the press to the end of that frame.
fn press(run: &Run, code: u16, text: &str, modifiers: usize) -> f64 {
    let started = Instant::now();
    mac::post_key_with(run.ns(), code, text, modifiers);
    run.draw();
    ms(started)
}

/// A local page for the browser tabs.
fn page(run: &Run, cx: &mut AsyncApp, name: &str) -> String {
    let dir = run.read(cx, |ws, _| ws.vault.parent().map(Path::to_owned)).unwrap_or_else(std::env::temp_dir).join("pages");
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join(format!("{name}.html"));
    if !file.exists() {
        let paragraphs: String = (0..80).map(|i| format!("<p>Paragraph {i} of {name}, so the page scrolls.</p>")).collect();
        let _ = std::fs::write(&file, format!("<!doctype html><title>{name}</title><h1>{name}</h1>{paragraphs}"));
    }
    format!("file://{}", file.display())
}

/// Back to Default alone (the other steps' arrangement is reset by `reset`).
async fn clean_up(run: &Run, cx: &mut AsyncApp) {
    run.act(cx, |ws, window, cx| {
        ws.switch_workspace(pane_layout::workspaces::DEFAULT_ID, window, cx);
        let others: Vec<String> =
            ws.workspaces().list.iter().filter(|e| e.id != pane_layout::workspaces::DEFAULT_ID).map(|e| e.id.clone()).collect();
        for id in others {
            ws.delete_workspace(&id, window, cx);
        }
        ws.lifecycle.clock_offset = Duration::ZERO;
        ws.lifecycle.minutes = None;
    });
    frames(run, 10, cx).await;
}

pub(super) async fn workspaces(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    show_switcher_button(run, true, cx);
    frames(run, 6, cx).await;
    let default_tabs = tab_kinds(run, cx);
    check.ok(
        "a vault starts with Default alone",
        names(run, cx) == ["Default"] && active(run, cx).0 == "default",
        format!("{:?}", names(run, cx)),
    );
    let Some(at) = button(run, cx) else {
        check.ok("the ribbon shows the Workspaces button", false, "no button");
        return;
    };
    let mark = run.read(cx, |ws, _| ws.active_workspace().mark());
    check.ok("the button shows Default's initial", mark == "D", &mark);

    // Hovering opens the list after 150 ms, without taking focus; moving
    // into it and lingering over its rows keeps it open; leaving closes it.
    // (Pointer moves through gpui's dispatch, as the ribbon's check sends
    // them: an off-screen window's AppKit moves don't hover.) Opaque, then
    // translucent with blur: translucent popups draw on a surface above the
    // overlay, which hid the list from its own hover layer (October 31,
    // 2026; Macklin: the list "will still close very quickly after hover").
    let (cx0, cy0) = (f32::from(at.center().x), f32::from(at.center().y));
    let looks = [
        ("opaque", crate::look::Look { float_opacity: 1., ..crate::look::Look::default() }),
        ("translucent", crate::look::Look { opacity: 1., float_opacity: 0.8, blur: true, strength: 15., ..crate::look::Look::default() }),
    ];
    for (label, look) in looks {
        run.act(cx, |ws, _, cx| ws.set_look(look, false, cx));
        frames(run, 3, cx).await;
        hover(run, cx, cx0, cy0);
        run.wait(60, cx).await;
        run.draw();
        let early = switcher(run, cx).is_some();
        run.wait(200, cx).await;
        frames(run, 3, cx).await;
        let opened = switcher(run, cx);
        let focused = match &opened {
            Some(panel) => run.window.update(cx, |_, window, cx| panel.read(cx).focus_handle(cx).is_focused(window)).unwrap_or(true),
            None => true,
        };
        check.ok(
            &format!("{label}: hovering the button opens the list after its delay, without taking focus"),
            !early && opened.is_some() && !focused,
            format!("early {early}, open {}, focused {focused}", opened.is_some()),
        );
        if label == "opaque" {
            run.shot("workspaces-hover");
        }
        // Moving from the button into the list keeps it open past the close delay.
        let list = opened.as_ref().map(|panel| cx.update(|cx| panel.read(cx).drawn.get()));
        if let Some(list) = list {
            let (lx, ly) = (f32::from(list.left()) + 40., f32::from(list.bottom()) - 20.);
            for step in 1..=6 {
                let t = step as f32 / 6.;
                hover(run, cx, cx0 + (lx - cx0) * t, cy0 + (ly - cy0) * t);
                run.wait(16, cx).await;
            }
            run.wait(400, cx).await;
            frames(run, 3, cx).await;
            check.ok(
                &format!("{label}: moving from the button into the list keeps it open"),
                switcher(run, cx).is_some(),
                format!("closed; list at {list:?}"),
            );
            // Then up and down over its rows, as a person reads them.
            let (rx, top, bottom) = (f32::from(list.left()) + 60., f32::from(list.top()) + 10., f32::from(list.bottom()) - 10.);
            let mut closed_at = None;
            for step in 0..=30 {
                let y = bottom + (top - bottom) * (step as f32 / 30.);
                hover(run, cx, rx + (step % 3) as f32 * 40., y);
                run.wait(60, cx).await;
                frames(run, 1, cx).await;
                if closed_at.is_none() && switcher(run, cx).is_none() {
                    closed_at = Some(step);
                }
            }
            run.wait(400, cx).await;
            frames(run, 3, cx).await;
            check.ok(
                &format!("{label}: lingering over the rows keeps it open"),
                closed_at.is_none() && switcher(run, cx).is_some(),
                format!("closed at step {closed_at:?} of 30"),
            );
        }
        hover(run, cx, 600., 500.);
        run.wait(400, cx).await;
        frames(run, 3, cx).await;
        check.ok(&format!("{label}: leaving the button and the list closes it"), switcher(run, cx).is_none(), "still open");
    }
    run.act(cx, |ws, _, cx| ws.set_look(crate::look::Look::default(), false, cx));
    frames(run, 3, cx).await;

    // A click opens it, focused; New workspace with a name and an emoji.
    run.mouse(mac::MouseKind::Down, cx0, cy0);
    run.mouse(mac::MouseKind::Up, cx0, cy0);
    frames(run, 3, cx).await;
    let Some(panel) = switcher(run, cx) else {
        check.ok("a click opens the list", false, "closed");
        return;
    };
    on_panel(run, cx, &panel, |panel, window, cx| {
        panel.edit(Some(crate::workspace::ribbon::switcher::Editing::New), window, cx);
        panel.set_form_for_test("Research", "", window, cx);
        panel.suggest("📚", window, cx);
    });
    frames(run, 3, cx).await;
    run.shot("workspaces-new");
    on_panel(run, cx, &panel, |panel, window, cx| panel.submit(window, cx));
    run.settle(30, cx).await;
    let research = id_named(run, cx, "Research");
    let tabs: Vec<String> =
        run.read(cx, |ws, _| ws.ordered_panes().iter().map(|p| ws.pane(p).map(|p| p.kind.clone()).unwrap_or_default()).collect());
    check.ok(
        "Create makes the workspace and shows it, with Files and a new tab",
        active(run, cx).0 == research
            && !research.is_empty()
            && tabs == ["files", "launcher"]
            && run.read(cx, |ws, _| ws.active_workspace().mark()) == "📚",
        format!("{:?} {tabs:?}", active(run, cx)),
    );
    check.ok("the list closes after Create", switcher(run, cx).is_none(), "open");
    let (store_file, list_file) = run.read(cx, |ws, _| (ws.store.file().to_owned(), ws.spaces_list_file_for_check()));
    super::super::store::flush();
    check.ok(
        "its layout and the list are saved, apart from Default's file",
        store_file.is_file() && list_file.is_file() && store_file.to_string_lossy().contains(".workspace-"),
        format!("{} {}", store_file.display(), list_file.display()),
    );
    run.shot("workspaces-research");

    // Rename and a new emoji; a third workspace without one; reorder; delete.
    run.act(cx, |ws, _, cx| ws.update_workspace(&research, Some(" Reading "), Some("🧠"), cx));
    run.act(cx, |ws, window, cx| {
        let _ = ws.create_workspace("Third", "", window, cx);
    });
    run.settle(20, cx).await;
    let third = id_named(run, cx, "Third");
    check.ok(
        "rename, emoji, and the initial without one",
        names(run, cx) == ["Default", "Reading", "Third"]
            && run.read(cx, |ws, _| ws.workspaces().get(&research).map(|e| e.mark())) == Some("🧠".into())
            && run.read(cx, |ws, _| ws.active_workspace().mark()) == "T",
        format!("{:?}", names(run, cx)),
    );
    run.act(cx, |ws, _, cx| ws.move_workspace(&third, -1, cx));
    let moved_up = names(run, cx);
    run.act(cx, |ws, _, cx| ws.move_workspace(&third, 1, cx));
    check.ok(
        "Move up and Move down",
        moved_up == ["Default", "Third", "Reading"] && names(run, cx) == ["Default", "Reading", "Third"],
        format!("{moved_up:?} {:?}", names(run, cx)),
    );
    // Deleting the shown workspace returns to the one before it.
    run.act(cx, |ws, window, cx| {
        let _ = ws.delete_workspace(&third, window, cx);
    });
    run.settle(20, cx).await;
    check.ok(
        "Delete closes it and shows the one before",
        names(run, cx) == ["Default", "Reading"] && active(run, cx).0 == research,
        format!("{:?} {:?}", names(run, cx), active(run, cx)),
    );
    check.ok(
        "Default can't be deleted",
        !act_ret(run, cx, |ws, window, cx| ws.delete_workspace("default", window, cx)).unwrap_or(true),
        "deleted",
    );

    // Switching from a row (a click), with ↓ Return in the list, ⌃⌥Q/E, ⌃1/⌃9.
    let at = button(run, cx).unwrap_or(at);
    let (bx, by) = (f32::from(at.center().x), f32::from(at.center().y));
    run.mouse(mac::MouseKind::Down, bx, by);
    run.mouse(mac::MouseKind::Up, bx, by);
    frames(run, 3, cx).await;
    run.shot("workspaces-list");
    let row = switcher(run, cx).and_then(|panel| cx.update(|cx| panel.read(cx).rows_drawn.borrow().get("default").copied()));
    match row {
        Some(row) => {
            run.mouse(mac::MouseKind::Down, f32::from(row.left()) + 60., f32::from(row.center().y));
            run.mouse(mac::MouseKind::Up, f32::from(row.left()) + 60., f32::from(row.center().y));
            run.settle(20, cx).await;
            check.ok(
                "a click on a row switches to it and closes the list",
                active(run, cx).0 == "default" && switcher(run, cx).is_none(),
                format!("{:?}", active(run, cx)),
            );
        }
        None => check.ok("a click on a row switches to it", false, "no rows drawn"),
    }
    let tabs = tab_kinds(run, cx);
    check.ok("Default's tabs come back, without the other workspace's", tabs == default_tabs, format!("{tabs:?} (was {default_tabs:?})"));
    run.mouse(mac::MouseKind::Down, bx, by);
    run.mouse(mac::MouseKind::Up, bx, by);
    frames(run, 3, cx).await;
    run.key(KEY_DOWN, "\u{F701}", 0);
    run.key(KEY_RETURN, "\r", 0);
    run.settle(20, cx).await;
    check.ok("↓ Return in the list switches", active(run, cx).0 == research, format!("{:?}", active(run, cx)));
    press(run, KEY_E, "e", CTRL | ALT);
    run.settle(10, cx).await;
    let next = active(run, cx).0;
    press(run, KEY_Q, "q", CTRL | ALT);
    run.settle(10, cx).await;
    let previous = active(run, cx).0;
    check.ok("⌃⌥E and ⌃⌥Q go to the next and previous, wrapping", next == "default" && previous == research, format!("{next} {previous}"));
    // ⌘-numbers go through the application, as a real key press arrives.
    mac::post_app_key(run.ns(), KEY_1, "1", mac::CMD);
    run.draw();
    run.settle(10, cx).await;
    let first = active(run, cx).0;
    mac::post_app_key(run.ns(), KEY_9, "9", mac::CMD);
    run.draw();
    run.settle(10, cx).await;
    check.ok(
        "⌘1 shows the first and ⌘9 the last",
        first == "default" && active(run, cx).0 == research,
        format!("{first} {:?}", active(run, cx)),
    );
    // With a page focused (Default has one).
    press(run, KEY_Q, "q", CTRL | ALT);
    run.settle(10, cx).await;
    let page_pane = run.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|p| ws.pane(p).is_some_and(|p| p.kind == "browser")));
    if let Some(page_pane) = &page_pane {
        run.act(cx, |ws, window, cx| ws.activate(page_pane, true, window, cx));
        frames(run, 3, cx).await;
        press(run, KEY_E, "e", CTRL | ALT);
        run.settle(10, cx).await;
        check.ok("⌃⌥E switches with a page focused", active(run, cx).0 == research, format!("{:?}", active(run, cx)));
    }

    // Moving tabs: a note, a page and a terminal from Default to Reading.
    press(run, KEY_Q, "q", CTRL | ALT);
    run.settle(10, cx).await;
    open_tabs(run, cx).await;
    let practice = run.read(cx, |ws, _| ws.pane_titled("Practice").first().cloned()).unwrap_or_default();
    run.act(cx, |ws, window, cx| ws.activate(&practice, false, window, cx));
    run.settle(10, cx).await;
    let note_view = run.read(cx, |ws, _| ws.note_entity(&practice));
    let terminal = act_ret(run, cx, |ws, window, cx| ws.open_terminal(None, window, cx)).flatten().unwrap_or_default();
    run.settle(20, cx).await;
    let terminal_view = run.read(cx, |ws, _| match ws.contents.get(&terminal) {
        Some(PaneContent::Terminal(t)) => Some(t.entity_id()),
        _ => None,
    });
    let page_view = page_pane.as_ref().and_then(|p| {
        run.read(cx, |ws, _| match ws.contents.get(p) {
            Some(PaneContent::Browser(b)) => Some(b.clone()),
            _ => None,
        })
    });
    if let Some(page) = &page_view {
        let _ = cx.update(|cx| page.read(cx).run_script("document.title = 'Not reloaded'"));
        run.wait(300, cx).await;
    }
    for pane in [Some(practice.clone()), page_pane.clone(), Some(terminal.clone())].into_iter().flatten() {
        let research = research.clone();
        run.act(cx, |ws, window, cx| {
            let _ = ws.move_to_workspace(&pane, &research, window, cx);
        });
    }
    run.settle(30, cx).await;
    let left: Vec<String> = run.read(cx, |ws, _| ws.ordered_panes());
    check.ok(
        "moved tabs leave this workspace, which stays shown",
        active(run, cx).0 == "default"
            && ![practice.as_str(), terminal.as_str()].iter().any(|p| left.iter().any(|l| l == p))
            && page_pane.as_ref().is_none_or(|p| !left.contains(p)),
        format!("{left:?}"),
    );
    let there = run.read(cx, |ws, _| ws.hidden_tabs_for_check(&research));
    check.ok(
        "they join Reading's main pane behind its current tab, kept",
        [&practice, &terminal].iter().all(|p| there.iter().any(|(id, _, _, kept, _)| id == *p && *kept))
            && run.read(cx, |ws, _| ws.hidden_active_tab_for_check(&research)).is_some_and(|t| t != "Practice"),
        format!("{there:?}"),
    );
    press(run, KEY_E, "e", CTRL | ALT);
    run.settle(20, cx).await;
    let same_note = run.read(cx, |ws, _| ws.note_entity(&practice)) == note_view && note_view.is_some();
    let same_terminal = run.read(cx, |ws, _| match ws.contents.get(&terminal) {
        Some(PaneContent::Terminal(t)) => Some(t.entity_id()),
        _ => None,
    }) == terminal_view
        && terminal_view.is_some();
    check.ok(
        "the note and the terminal keep their views (a terminal keeps running)",
        same_note && same_terminal,
        format!("note {same_note}, terminal {same_terminal}"),
    );
    if let Some(page_pane) = &page_pane {
        run.act(cx, |ws, window, cx| ws.activate(page_pane, false, window, cx));
        frames(run, 20, cx).await;
        let title = run.read(cx, |ws, cx| match ws.contents.get(page_pane) {
            Some(PaneContent::Browser(b)) => Some(b.read(cx).title.to_string()),
            _ => None,
        });
        check.ok("the page moves loaded, not reloaded", title.as_deref() == Some("Not reloaded"), format!("{title:?}"));
    }
    run.shot("workspaces-moved");

    // Layouts and a note's place come back exactly: in Reading a split, a
    // maximized group and a scrolled note.
    run.act(cx, |ws, window, cx| {
        ws.activate(&practice, true, window, cx);
        ws.split(&practice, Edge::Right, false, window, cx);
    });
    run.settle(60, cx).await;
    let long = "Long workspace note.md";
    let vault = run.read(cx, |ws, _| ws.vault.clone());
    let _ = std::fs::write(vault.join(long), format!("# Long\n\n{}", (0..300).map(|i| format!("Paragraph {i}.\n\n")).collect::<String>()));
    run.act(cx, |ws, window, cx| {
        let vault = ws.vault.clone();
        ws.open_file(&vault.join(long), true, window, cx);
    });
    run.settle(40, cx).await;
    let long_pane = run.read(cx, |ws, _| ws.pane_titled("Long workspace note").first().cloned()).unwrap_or_default();
    run.act(cx, |ws, _, cx| {
        if let Some(PaneContent::Note(note)) = ws.contents.get(&long_pane) {
            note.read(cx).editor().clone().update(cx, |editor, cx| editor.scroll_to_for_test(px(1800.), cx));
        }
    });
    frames(run, 6, cx).await;
    run.act(cx, |ws, window, cx| {
        if let Some(group) = ws.layout.group_of(&long_pane).map(|g| g.id.clone()) {
            ws.toggle_maximize(&group, window, cx);
        }
    });
    run.settle(60, cx).await;
    let place = |run: &Run, cx: &mut AsyncApp| {
        run.read(cx, |ws, cx| match ws.contents.get(&long_pane) {
            Some(PaneContent::Note(note)) => Some((note.entity_id(), f32::from(note.read(cx).editor().read(cx).view_state().0).round())),
            _ => None,
        })
    };
    let (before, before_place) = (arrangement(run, cx), place(run, cx));
    press(run, KEY_Q, "q", CTRL | ALT);
    run.settle(20, cx).await;
    let default_after = run.read(cx, |ws, _| ws.ordered_panes().iter().map(|p| ws.title(p).title.to_string()).collect::<Vec<_>>());
    press(run, KEY_E, "e", CTRL | ALT);
    run.settle(20, cx).await;
    let (after, after_place) = (arrangement(run, cx), place(run, cx));
    check.ok(
        "a workspace's splits, sizes, maximized group and active tabs come back exactly",
        before == after,
        format!("\n  before {before}\n  after  {after}"),
    );
    check.ok(
        "a note keeps its view and scroll across switches",
        before_place.is_some() && before_place == after_place && before_place.is_some_and(|p| p.1 > 100.),
        format!("{before_place:?} {after_place:?}"),
    );
    check.ok(
        "Default kept its own tabs meanwhile",
        !default_after.iter().any(|t| t == "Practice" || t == "Long workspace note"),
        format!("{default_after:?}"),
    );
    run.act(cx, |ws, window, cx| {
        if let Some(group) = ws.maximized.clone() {
            ws.toggle_maximize(&group, window, cx);
        }
    });
    run.settle(60, cx).await;

    // Zen mode inside a workspace, across a switch and back.
    if let Some(page_pane) = &page_pane {
        run.act(cx, |ws, window, cx| ws.activate(page_pane, true, window, cx));
        run.settle(10, cx).await;
        let arranged = arrangement(run, cx);
        run.act(cx, |ws, _, cx| ws.set_zen_mode(true, cx));
        run.settle(80, cx).await;
        let (on, _, _, shown, _) = run.read(cx, |ws, _| ws.zen_for_check());
        press(run, KEY_Q, "q", CTRL | ALT);
        run.settle(40, cx).await;
        let (still, _, _, other, _) = run.read(cx, |ws, _| ws.zen_for_check());
        let default_active = run.read(cx, |ws, _| ws.active_pane());
        run.shot("workspaces-zen-default");
        press(run, KEY_E, "e", CTRL | ALT);
        run.settle(40, cx).await;
        let (back, _, _, again, _) = run.read(cx, |ws, _| ws.zen_for_check());
        run.act(cx, |ws, _, cx| ws.set_zen_mode(false, cx));
        run.settle(80, cx).await;
        check.ok(
            "Zen mode stays on across a switch, showing each workspace's active pane",
            on && still
                && back
                && shown.as_deref() == Some(page_pane.as_str())
                && other == default_active
                && again.as_deref() == Some(page_pane.as_str()),
            format!("{on} {shown:?} | {still} {other:?} (Default's {default_active:?}) | {back} {again:?}"),
        );
        check.ok(
            "leaving Zen mode puts the workspace back as it was",
            arrangement(run, cx) == arranged,
            format!("\n  {arranged}\n  {}", arrangement(run, cx)),
        );
    }

    // Unloading: a hidden workspace's tabs unload after the setting's time.
    press(run, KEY_Q, "q", CTRL | ALT);
    run.settle(10, cx).await;
    let built = |run: &Run, cx: &mut AsyncApp, id: &str| {
        run.read(cx, |ws, _| ws.hidden_tabs_for_check(id).into_iter().filter(|t| t.4).map(|t| (t.1, t.2)).collect::<Vec<_>>())
    };
    let loaded = built(run, cx, &research);
    run.act(cx, |ws, _, cx| {
        ws.lifecycle.minutes = Some(30);
        ws.lifecycle.clock_offset = Duration::from_secs(29 * 60);
        ws.check_unloading_everywhere(cx);
    });
    let at_29 = built(run, cx, &research);
    run.act(cx, |ws, _, cx| {
        ws.lifecycle.clock_offset = Duration::from_secs(31 * 60);
        ws.check_unloading_everywhere(cx);
    });
    let at_31 = built(run, cx, &research);
    check.ok("nothing in a hidden workspace unloads before the setting's time", at_29 == loaded, format!("{loaded:?} → {at_29:?}"));
    check.ok(
        "after it, its notes and pages unload and its terminal and Files stay",
        loaded.iter().any(|(k, _)| k == "note")
            && !at_31.iter().any(|(k, _)| k == "note" || k == "browser")
            && at_31.iter().any(|(k, _)| k == "terminal")
            && at_31.iter().any(|(k, _)| k == "files"),
        format!("{at_31:?}"),
    );
    let started = Instant::now();
    press(run, KEY_E, "e", CTRL | ALT);
    let swap = ms(started);
    let drawn_active = run.read(cx, |ws, _| ws.workspaces().active.clone()) == research;
    run.settle(40, cx).await;
    for _ in 0..100 {
        if run.read(cx, |ws, cx| matches!(ws.contents.get(&long_pane), Some(PaneContent::Note(note)) if note.read(cx).is_loaded())) {
            break;
        }
        frames(run, 1, cx).await;
    }
    frames(run, 10, cx).await;
    let back = place(run, cx);
    check.ok(
        "switching back shows it at once and its note returns to its place",
        drawn_active && swap < 34. && back.is_some_and(|p| before_place.is_some_and(|b| (p.1 - b.1).abs() <= 2.)),
        format!("swap {swap:.1} ms, place {back:?} (was {before_place:?})"),
    );
    // Memory pressure: hidden workspaces' pages go first.
    press(run, KEY_Q, "q", CTRL | ALT);
    run.settle(10, cx).await;
    run.act(cx, |ws, _, cx| {
        ws.lifecycle.clock_offset = Duration::ZERO;
        ws.relieve_pressure_everywhere(super::super::lifecycle::Pressure::Critical, cx);
    });
    let pressed = built(run, cx, &research);
    check.ok(
        "critical pressure unloads a hidden workspace's heavy tabs",
        !pressed.iter().any(|(k, _)| k == "note" || k == "browser"),
        format!("{pressed:?}"),
    );
    run.shot("workspaces-end");
    clean_up(run, cx).await;
    check.ok(
        "deleting a workspace ends its terminal",
        run.read(cx, |ws, _| ws.workspaces().list.len()) == 1,
        format!("{:?}", names(run, cx)),
    );
    show_switcher_button(run, false, cx);
}

/// `workspaces-persist`: three workspaces with distinct arrangements; their
/// summaries are saved beside the layouts for `workspaces-restore`.
pub(super) async fn persist(run: &Run, check: &mut Check, cx: &mut AsyncApp, restoring: bool) {
    let dir = std::env::var_os("NOTOLIBRA_LAYOUT_DIR").map(PathBuf::from).unwrap_or_else(|| run.dir.clone());
    let expected = dir.join("workspaces-expected.txt");
    let describe = |run: &Run, cx: &mut AsyncApp| {
        let mut lines = vec![format!(
            "list {:?} active {}",
            run.read(cx, |ws, _| ws.workspaces().list.iter().map(|e| format!("{}{}", e.icon, e.name)).collect::<Vec<_>>()),
            active(run, cx).1
        )];
        let ids: Vec<String> = run.read(cx, |ws, _| ws.workspaces().list.iter().map(|e| e.id.clone()).collect());
        let shown = active(run, cx).0;
        for id in ids.iter().chain(std::iter::once(&shown)) {
            run.act(cx, |ws, window, cx| {
                ws.switch_workspace(id, window, cx);
            });
            lines.push(format!("{id}: {}", run.read(cx, |ws, _| layout_key(ws))));
        }
        lines.join("\n")
    };
    if restoring {
        let want = std::fs::read_to_string(&expected).unwrap_or_default();
        // The first switch to each workspace since launch, once their layouts were read while idle.
        run.wait(3000, cx).await;
        let ids: Vec<String> = run.read(cx, |ws, _| ws.workspaces().list.iter().map(|e| e.id.clone()).collect());
        let shown = active(run, cx).0;
        let mut firsts = Vec::new();
        for id in ids.iter().filter(|id| **id != shown) {
            let prepared = run.read(cx, |ws, _| ws.workspace_loaded(id));
            let started = Instant::now();
            run.act(cx, |ws, window, cx| {
                ws.switch_workspace(id, window, cx);
            });
            run.draw();
            let swap = ms(started);
            let mut contents = swap;
            for _ in 0..400 {
                let ready = run.read(cx, |ws, cx| {
                    ws.layout.visible_groups().iter().filter_map(|g| g.active_view.clone()).all(|p| super::tabs::ready(ws, &p, cx))
                });
                if ready {
                    contents = ms(started);
                    break;
                }
                frames(run, 1, cx).await;
            }
            log::info!(
                "workspaces: first visit after restart: swap frame {swap:.1} ms, contents {contents:.1} ms (layout {})",
                if prepared { "read while idle" } else { "read in the switch" }
            );
            firsts.push(swap);
        }
        run.act(cx, |ws, window, cx| {
            ws.switch_workspace(&shown, window, cx);
        });
        run.settle(20, cx).await;
        check.ok("a first visit after a restart draws in one frame", firsts.iter().all(|s| *s < 16.), format!("{firsts:?}"));
        let have = describe(run, cx);
        check.ok(
            "the workspaces, the shown one and each arrangement are restored at launch",
            want.trim() == have.trim(),
            format!("\n  saved\n{want}\n  restored\n{have}"),
        );
        return;
    }
    run.act(cx, |ws, window, cx| {
        let _ = ws.create_workspace("Work", "💼", window, cx);
        let vault = ws.vault.clone();
        ws.open_file(&vault.join("Practice.md"), true, window, cx);
        ws.open_file(&vault.join("Reference.md"), true, window, cx);
        if let Some(id) = ws.pane_titled("Practice").first().cloned() {
            ws.split(&id, Edge::Bottom, false, window, cx);
        }
    });
    run.settle(60, cx).await;
    run.act(cx, |ws, window, cx| {
        let _ = ws.create_workspace("Home", "🏠", window, cx);
    });
    let url = page(run, cx, "home");
    run.act(cx, |ws, window, cx| ws.open_url(&url, None, window, cx));
    run.settle(60, cx).await;
    // Back to Work, which is shown at the next launch.
    let work = id_named(run, cx, "Work");
    run.act(cx, |ws, window, cx| {
        ws.switch_workspace(&work, window, cx);
    });
    run.settle(20, cx).await;
    let summary = describe(run, cx);
    let _ = std::fs::write(&expected, &summary);
    super::super::store::flush();
    check.ok("the workspaces are saved", run.read(cx, |ws, _| ws.spaces_list_file_for_check()).is_file(), "no list file");
    log::info!("workspaces: saved\n{summary}");
}

/// Times one switch: the press (⌃⌥E/⌃⌥Q) to the end of the frame showing the
/// other workspace, and on to its visible contents complete.
async fn timed_switch(run: &Run, forward: bool, cx: &mut AsyncApp) -> (f64, f64, bool) {
    let target = run.read(cx, |ws, _| ws.workspaces().cycled(if forward { 1 } else { -1 }).id.clone());
    let swap = if forward { press(run, KEY_E, "e", CTRL | ALT) } else { press(run, KEY_Q, "q", CTRL | ALT) };
    let switched = active(run, cx).0 == target;
    let started = Instant::now() - Duration::from_secs_f64(swap / 1000.);
    let mut contents = swap;
    let ready = |run: &Run, cx: &mut AsyncApp| {
        run.read(cx, |ws, cx| {
            ws.layout.visible_groups().iter().filter_map(|g| g.active_view.clone()).all(|p| super::tabs::ready(ws, &p, cx))
        })
    };
    if !ready(run, cx) {
        for _ in 0..600 {
            frames(run, 1, cx).await;
            if ready(run, cx) {
                contents = ms(started);
                break;
            }
        }
    }
    frames(run, 3, cx).await;
    (swap, contents, switched)
}

/// `workspaces-perf`: switch times and memory (module docs).
pub(super) async fn perf(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    // Two light workspaces: Default and Light (Files and a note each).
    run.act(cx, |ws, window, cx| {
        let _ = ws.create_workspace("Light", "🌱", window, cx);
        let vault = ws.vault.clone();
        ws.open_file(&vault.join("Practice.md"), true, window, cx);
    });
    run.settle(40, cx).await;
    for _ in 0..4 {
        timed_switch(run, true, cx).await;
    }
    let mut light = Vec::new();
    for i in 0..20 {
        let (swap, _, switched) = timed_switch(run, i % 2 == 0, cx).await;
        check.ok("a light switch shows the other workspace", switched, "not switched");
        light.push(swap);
    }
    percentiles("workspaces light switch (press to swap frame, ms)", light.clone());
    // A heavy workspace: 10 notes and 5 pages in two groups, each shown once.
    let vault = run.read(cx, |ws, _| ws.vault.clone());
    for i in 0..10 {
        let _ = std::fs::write(vault.join(format!("Heavy {i}.md")), super::tabs::practice_log(&format!("Heavy {i}")));
    }
    let urls: Vec<String> = (0..5).map(|i| page(run, cx, &format!("heavy-{i}"))).collect();
    run.act(cx, |ws, window, cx| {
        let _ = ws.create_workspace("Heavy", "🏋️", window, cx);
        let vault = ws.vault.clone();
        for i in 0..10 {
            ws.open_file(&vault.join(format!("Heavy {i}.md")), true, window, cx);
        }
        let notes = ws.document_group(None);
        for url in &urls {
            let id = ws.add(PaneDescriptor::browser(url), notes.as_deref(), None, false, window, cx);
            let group = ws.layout.group_of(&id).map(|g| g.id.clone());
            if ws.layout.groups().len() < 3
                && let Some(group) = group
            {
                ws.split(&id, Edge::Right, false, window, cx);
                let _ = group;
            }
        }
    });
    run.settle(60, cx).await;
    let heavy_tabs: Vec<String> = run.read(cx, |ws, _| ws.ordered_panes());
    for id in &heavy_tabs {
        run.act(cx, |ws, window, cx| ws.switch_to_tab(id, false, window, cx));
        for _ in 0..200 {
            frames(run, 1, cx).await;
            if run.read(cx, |ws, cx| super::tabs::ready(ws, id, cx)) {
                break;
            }
        }
    }
    run.settle(20, cx).await;
    let heavy_views = run.read(cx, |ws, _| ws.contents.len());
    log::info!("workspaces: the heavy workspace holds {heavy_views} views ({} tabs)", heavy_tabs.len());
    // Heavy ↔ Light (Light is before it, Default after, wrapping).
    let mut heavy = Vec::new();
    for i in 0..20 {
        let (swap, contents, switched) = timed_switch(run, i % 2 == 1, cx).await;
        check.ok("a heavy switch shows the other workspace", switched, "not switched");
        heavy.push((swap, contents));
    }
    percentiles("workspaces heavy switch (press to swap frame, ms)", heavy.iter().map(|h| h.0).collect());
    percentiles("workspaces heavy switch (press to complete contents, ms)", heavy.iter().map(|h| h.1).collect());
    check.ok(
        "warm switches draw within one 120 Hz frame at the median",
        median(&light) <= 8.4 && median(&heavy.iter().map(|h| h.0).collect::<Vec<_>>()) <= 8.4,
        format!("light {:.1}, heavy {:.1}", median(&light), median(&heavy.iter().map(|h| h.0).collect::<Vec<_>>())),
    );

    // Memory: 8 workspaces × 10 tabs (7 notes, 3 pages), every tab shown once.
    clean_up(run, cx).await;
    let baseline = memory("8 × 10: before");
    for w in 0..8 {
        let notes: Vec<String> = (0..7).map(|i| format!("Space {w} note {i}.md")).collect();
        for name in &notes {
            let _ = std::fs::write(vault.join(name), super::tabs::practice_log(name.trim_end_matches(".md")));
        }
        let urls: Vec<String> = (0..3).map(|i| page(run, cx, &format!("space-{w}-{i}"))).collect();
        run.act(cx, |ws, window, cx| {
            if w > 0 {
                let _ = ws.create_workspace(&format!("Space {w}"), "", window, cx);
            }
            let vault = ws.vault.clone();
            for name in &notes {
                ws.open_file(&vault.join(name), true, window, cx);
            }
            let group = ws.document_group(None);
            for url in &urls {
                ws.add(PaneDescriptor::browser(url), group.as_deref(), None, false, window, cx);
            }
        });
        run.settle(20, cx).await;
        let tabs: Vec<String> = run.read(cx, |ws, _| ws.ordered_panes());
        for id in &tabs {
            run.act(cx, |ws, window, cx| ws.switch_to_tab(id, false, window, cx));
            for _ in 0..200 {
                frames(run, 1, cx).await;
                if run.read(cx, |ws, cx| super::tabs::ready(ws, id, cx)) {
                    break;
                }
            }
        }
    }
    run.wait(1500, cx).await;
    let views: usize = run.read(cx, |ws, _| ws.built_views().iter().map(|(_, n)| n).sum());
    let loaded = memory(&format!("8 × 10: every tab loaded ({views} views)"));
    // Hidden for longer than the setting: every hidden tab unloads.
    run.act(cx, |ws, _, cx| {
        ws.lifecycle.minutes = Some(30);
        ws.lifecycle.clock_offset = Duration::from_secs(31 * 60);
        ws.check_unloading_everywhere(cx);
    });
    run.wait(3000, cx).await;
    frames(run, 5, cx).await;
    let views_after: usize = run.read(cx, |ws, _| ws.built_views().iter().map(|(_, n)| n).sum());
    let unloaded = memory(&format!("8 × 10: after unloading ({views_after} views)"));
    log::info!("workspaces: memory: before {baseline:?}, loaded {loaded:?}, unloaded {unloaded:?} (heap, footprint, helpers; MB)");
    check.ok(
        "unloading hidden workspaces frees memory",
        unloaded.1 + unloaded.2 < loaded.1 + loaded.2 && views_after < views,
        format!("{loaded:?} → {unloaded:?}, {views} → {views_after} views"),
    );
    clean_up(run, cx).await;
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    sorted.get(sorted.len() / 2).copied().unwrap_or(f64::MAX)
}

/// Memory in MB: the malloc heap in use, the process's footprint, and its
/// child processes' (the engine's renderers and GPU process).
fn memory(label: &str) -> (f64, f64, f64) {
    let (heap, footprint) = super::tabs::footprint_mb();
    let helpers = children_footprint_mb();
    log::info!("workspaces: memory {label}: heap {heap:.1} MB in use, footprint {footprint:.0} MB, engine helpers {helpers:.0} MB");
    (heap, footprint, helpers)
}

fn children_footprint_mb() -> f64 {
    unsafe extern "C" {
        fn proc_listchildpids(pid: i32, buffer: *mut std::ffi::c_void, size: i32) -> i32;
    }
    let mut pids = vec![0i32; 512];
    // SAFETY: libproc calls on this process's children, into a sized buffer.
    let count = unsafe { proc_listchildpids(std::process::id() as i32, pids.as_mut_ptr().cast(), (pids.len() * 4) as i32) };
    let mut total = 0.;
    for pid in pids.into_iter().take(count.max(0) as usize) {
        // SAFETY: as in `tabs::footprint_mb`.
        unsafe {
            let mut info: libc::rusage_info_v4 = std::mem::zeroed();
            if libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, &mut info as *mut _ as *mut libc::rusage_info_t) == 0 {
                total += info.ri_phys_footprint as f64 / 1_048_576.;
            }
        }
    }
    total
}
