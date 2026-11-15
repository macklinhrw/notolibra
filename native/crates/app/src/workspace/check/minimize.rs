//! The `minimize` step: minimizing tabs and panes, and restoring them from
//! the ribbon's Minimized tabs (`floats`).
//!
//! A minimized tab leaves its group and is listed; restored, it is back
//! after its neighbour. A minimized pane leaves the tree and comes back to
//! its place; a minimized floating pane floats again where it was. The
//! drawer's Minimize pane minimizes the shown pane. The ribbon button shows
//! how many are minimized and, clicked, lists them (picture
//! `-minimized-menu`); Restore all brings everything back; a minimized tab
//! is saved with the layout.

use super::super::PaneWorkspace;
use super::super::floats::DrawerAction;
use super::{Check, Run, note_group, open_tabs};
use crate::capture::mac;
use gpui_kit::*;
use pane_layout::geometry;

impl PaneWorkspace {
    fn titles_of(&self, group: &str) -> Vec<String> {
        self.layout.group(group).map(|g| g.views.iter().map(|v| self.title(v).title.to_string()).collect()).unwrap_or_default()
    }

    /// The tiled groups from left to right.
    fn columns_now(&self) -> Vec<String> {
        let mut rects = geometry::group_rects(&self.layout);
        rects.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
        rects.into_iter().map(|(id, _)| id).collect()
    }
}

pub(super) async fn minimize(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_tabs(run, cx).await;
    let (Some(notes), Some(reference)) =
        (run.read(cx, |ws, _| note_group(ws, "Welcome")), run.read(cx, |ws, _| ws.pane_titled("Reference").first().cloned()))
    else {
        check.ok("minimize setup", false, "no notes");
        return;
    };

    // A tab.
    run.act(cx, |ws, window, cx| ws.minimize(&reference, false, window, cx));
    run.settle(40, cx).await;
    let (views, list) = run.read(cx, |ws, _| (ws.titles_of(&notes), ws.minimized_list()));
    check.ok(
        "a minimized tab leaves its pane and is listed",
        views == ["Welcome", "Practice"] && list.len() == 1 && list[0].1 == "Reference",
        format!("{views:?} {list:?}"),
    );
    check.ok("a minimized tab is in no pane", run.read(cx, |ws, _| ws.layout.group_of(&reference).is_none()), "still in a pane");

    // The ribbon's button, clicked, lists it.
    let button = run.read(cx, |ws, cx| ws.ribbon.as_ref().and_then(|r| r.read(cx).button_bounds("minimized", cx)));
    if let Some(button) = button {
        let at = (f32::from(button.center().x), f32::from(button.center().y));
        run.mouse(mac::MouseKind::Moved, at.0, at.1);
        run.mouse(mac::MouseKind::Down, at.0, at.1);
        run.draw();
        run.mouse(mac::MouseKind::Up, at.0, at.1);
        run.draw();
        run.settle(20, cx).await;
        run.shot("minimized-menu");
        let open = run.read(cx, |ws, cx| ws.ribbon.as_ref().is_some_and(|r| r.read(cx).minimized_open_for_test()));
        check.ok("the ribbon's button opens the Minimized tabs panel", open, "closed");
        run.key(53, "\u{1b}", 0);
        run.settle(10, cx).await;
        let closed = run.read(cx, |ws, cx| ws.ribbon.as_ref().is_some_and(|r| !r.read(cx).minimized_open_for_test()));
        check.ok("Escape closes the Minimized tabs panel", closed, "still open");
    } else {
        check.ok("the ribbon shows Minimized tabs", false, "no button");
    }
    let saved = run.read(cx, |ws, _| pane_layout::layout::encode_layout(&ws.layout)["layout"]["minimizedGroups"].as_array().map(Vec::len));
    check.ok("a minimized tab is saved with the layout", saved == Some(1), format!("{saved:?}"));

    // Restored: back after its neighbour.
    let id = run.read(cx, |ws, _| ws.minimized_list().first().map(|m| m.0.clone()));
    if let Some(id) = id {
        run.act(cx, |ws, window, cx| ws.restore_minimized(&id, window, cx));
        run.settle(40, cx).await;
    }
    let views = run.read(cx, |ws, _| ws.titles_of(&notes));
    check.ok(
        "restored, a tab is back after its neighbour",
        views == ["Welcome", "Practice", "Reference"] && run.read(cx, |ws, _| ws.layout.minimized.is_empty()),
        format!("{views:?}"),
    );

    // A whole pane: the page's, at the right.
    let before = run.read(cx, |ws, _| ws.columns_now());
    let Some(page_group) = before.last().cloned() else { return };
    let page = run.read(cx, |ws, _| ws.layout.group(&page_group).and_then(|g| g.active_view.clone()));
    if let Some(page) = page {
        run.act(cx, |ws, window, cx| ws.minimize(&page, true, window, cx));
        run.settle(40, cx).await;
        let gone = run.read(cx, |ws, _| !ws.columns_now().contains(&page_group) && ws.layout.minimized_group(&page_group).is_some());
        check.ok("a minimized pane leaves the layout", gone, run.read(cx, |ws, _| ws.summary()));
        run.act(cx, |ws, window, cx| ws.restore_minimized(&page_group, window, cx));
        run.settle(40, cx).await;
        let after = run.read(cx, |ws, _| ws.columns_now());
        check.ok("restored, a pane is back in its place", after == before, format!("{before:?} → {after:?}"));
    }

    // A floating pane floats again where it was.
    let practice = run.read(cx, |ws, _| ws.pane_titled("Practice").first().cloned());
    if let Some(practice) = practice {
        // Macklin's look (October 31, 2026): opaque tiles, translucent
        // blurred floats; restoring one blanked the panes under it.
        run.act(cx, |ws, _, cx| {
            ws.set_look(
                crate::look::Look { opacity: 1., float_opacity: 0.8, blur: true, strength: 15., ..crate::look::Look::default() },
                false,
                cx,
            )
        });
        run.settle(20, cx).await;
        run.act(cx, |ws, window, cx| ws.float_tab(&practice, window, cx));
        run.settle(40, cx).await;
        run.shot("minimize-float");
        let float = run.read(cx, |ws, _| ws.layout.floating.last().map(|f| (f.group.id.clone(), f.bounds)));
        if let Some((float, bounds)) = float {
            run.act(cx, |ws, window, cx| ws.minimize(&practice, true, window, cx));
            run.settle(40, cx).await;
            run.shot("minimize-float-gone");
            check.ok("a minimized floating pane leaves the screen", run.read(cx, |ws, _| ws.layout.floating.is_empty()), "still floating");
            run.act(cx, |ws, window, cx| ws.restore_minimized(&float, window, cx));
            run.settle(40, cx).await;
            run.shot("minimize-float-restored");
            let back = run.read(cx, |ws, _| ws.layout.floating(&float).map(|f| f.bounds));
            check.ok("restored, it floats where it was", back == Some(bounds), format!("{bounds:?} → {back:?}"));
            run.act(cx, |ws, window, cx| ws.dock(&float, window, cx));
            run.settle(40, cx).await;
        }
    }

    // As Macklin had it (October 31, 2026): a Code tab tiled, the Files
    // sidebar floating, minimized, then restored.
    let vault = run.read(cx, |ws, _| ws.vault.clone());
    let _ = std::fs::write(
        vault.join("test.py"),
        "def two_sum(nums, target):\n    seen = {}\n    for i, n in enumerate(nums):\n        if target - n in seen:\n            return [seen[target - n], i]\n        seen[n] = i\n",
    );
    let notes_pane = run.read(cx, |ws, _| ws.pane_titled("Welcome").first().cloned());
    run.act(cx, |ws, window, cx| {
        ws.open_code("test.py", notes_pane.as_deref(), Default::default(), false, window, cx);
    });
    run.settle(60, cx).await;
    let files = run.read(cx, |ws, _| ws.layout.panels.iter().find(|(_, p)| p.kind == "files").map(|(id, _)| id.clone()));
    let files_group = files.as_ref().and_then(|f| run.read(cx, |ws, _| ws.layout.group_of(f).map(|g| g.id.clone())));
    if let (Some(files), Some(group)) = (files, files_group) {
        run.act(cx, |ws, window, cx| ws.float_pane(&group, window, cx));
        run.settle(40, cx).await;
        run.shot("files-float");
        run.act(cx, |ws, window, cx| ws.minimize(&files, true, window, cx));
        run.settle(40, cx).await;
        run.shot("files-float-gone");
        run.act(cx, |ws, window, cx| ws.restore_minimized(&group, window, cx));
        run.settle(40, cx).await;
        run.shot("files-float-restored");
        let points = sweep_points(run, &group, cx);
        hover_keeps_panes(run, check, "files-float", &points, cx).await;
        run.act(cx, |ws, window, cx| ws.dock(&group, window, cx));
        run.settle(40, cx).await;
    } else {
        check.ok("files float setup", false, "no Files pane");
    }
    run.act(cx, |ws, window, cx| {
        let code: Vec<String> = ws.layout.panels.iter().filter(|(_, p)| p.kind == "code").map(|(id, _)| id.clone()).collect();
        for id in code {
            ws.close(&id, window, cx);
        }
        ws.set_look(crate::look::Look { opacity: 1., blur: false, ..crate::look::Look::default() }, false, cx);
    });
    run.settle(20, cx).await;

    // The drawer's Minimize pane, then Restore all.
    run.act(cx, |ws, window, cx| {
        if let Some(welcome) = ws.pane_titled("Welcome").first().cloned() {
            ws.activate(&welcome, false, window, cx);
        }
        ws.run_drawer_action(&notes, DrawerAction::MinimizePane, window, cx);
    });
    run.settle(40, cx).await;
    let (count, gone) = run
        .read(cx, |ws, _| (ws.layout.minimized.iter().map(|m| m.group.views.len()).collect::<Vec<_>>(), ws.layout.group(&notes).is_none()));
    check.ok("the drawer's Minimize pane minimizes the whole pane", count == [3] && gone, format!("{count:?} {gone}"));
    run.act(cx, |ws, window, cx| {
        ws.restore_all_minimized(window, cx);
        ws.run_drawer_action(&notes, DrawerAction::Maximize, window, cx);
        ws.toggle_maximize(&notes, window, cx);
    });
    run.settle(40, cx).await;
    let views = run.read(cx, |ws, _| ws.titles_of(&notes));
    check.ok(
        "Restore all brings every tab back",
        run.read(cx, |ws, _| ws.layout.minimized.is_empty()) && views.len() == 3,
        format!("{views:?}"),
    );

    // Minimized tabs' × closes a minimized tab where it is.
    let practice = run.read(cx, |ws, _| ws.pane_titled("Practice").first().cloned());
    if let Some(practice) = practice.clone() {
        run.act(cx, |ws, window, cx| ws.minimize(&practice, false, window, cx));
        run.settle(20, cx).await;
        let group = run.read(cx, |ws, _| ws.layout.minimized.first().map(|m| m.group.id.clone()));
        if let Some(group) = group {
            run.act(cx, |ws, window, cx| ws.close_minimized(&group, window, cx));
            run.settle(20, cx).await;
        }
    }
    let (left, gone) =
        run.read(cx, |ws, _| (ws.layout.minimized.len(), practice.as_ref().is_some_and(|p| !ws.layout.panels.contains_key(p))));
    check.ok("Minimized tabs' × closes a minimized tab", practice.is_some() && left == 0 && gone, format!("{left} left, closed {gone}"));

    // The drawer's Search tabs opens the palette in tabs mode.
    let mode = std::cell::Cell::new(None);
    run.act(cx, |ws, window, cx| {
        ws.run_drawer_action(&notes, DrawerAction::SearchTabs, window, cx);
        mode.set(crate::tools::palette::current(window, cx).map(|p| p.read(cx).mode));
        ws.close_palette(window, cx);
    });
    run.settle(20, cx).await;
    check.ok(
        "the drawer's Search tabs opens the palette's Open tabs",
        mode.get() == Some(crate::tools::palette::Mode::Tabs),
        format!("{:?}", mode.get()),
    );
}

/// A layout saved with a floating pane minimized, as the app starts with
/// it: the pane, never drawn this session, restored over the tiled ones
/// (Macklin, October 31, 2026: restoring the Files float blanked the panes).
pub(super) async fn restore_saved_float(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    run.act(cx, |ws, _, cx| {
        ws.set_look(
            crate::look::Look { opacity: 1., float_opacity: 0.8, blur: true, strength: 15., ..crate::look::Look::default() },
            false,
            cx,
        )
    });
    run.settle(60, cx).await;
    run.shot("saved-before");
    let Some(id) = run.read(cx, |ws, _| ws.layout.minimized.first().map(|m| m.group.id.clone())) else {
        check.ok("a saved minimized pane", false, "none");
        return;
    };
    run.act(cx, |ws, window, cx| ws.restore_minimized(&id, window, cx));
    for i in 0..4 {
        run.draw();
        run.wait(16, cx).await;
        if i == 1 {
            run.shot("saved-restoring");
        }
    }
    run.settle(60, cx).await;
    run.shot("saved-restored");
    run.wait(1500, cx).await;
    run.draw();
    run.shot("saved-restored-later");
    check.ok("the saved float is restored", run.read(cx, |ws, _| ws.layout.is_floating(&id)), "not floating");
    let points = sweep_points(run, &id, cx);
    hover_keeps_panes(run, check, "saved-float", &points, cx).await;
}

/// Window points to move the pointer through: down the floating pane
/// `float` (its rows), then across the window outside it.
fn sweep_points(run: &Run, float: &str, cx: &mut AsyncApp) -> Vec<(f32, f32)> {
    run.read(cx, |ws, _| {
        let mut points = Vec::new();
        if let Some(rect) = ws.float_rect(float) {
            for i in 0..8 {
                points.push(ws.window_point(rect.x + rect.width * 0.4, rect.y + 60. + i as f64 * 22.));
            }
        }
        let area = ws.area();
        for i in 0..6 {
            points.push(ws.window_point(area.x + area.width * (0.1 + 0.16 * i as f64), area.y + area.height * 0.6));
        }
        points
    })
}

/// Moves gpui's pointer through `points`, one frame each, and checks each
/// frame put what it drew on the surfaces a full redraw does. Hovering
/// redraws only what changed; views it redrew inside a floating pane, or
/// under translucency (`main`), once landed on the base surface, under the
/// window's blur, so panes went blank and came back as the pointer moved
/// (Macklin, October 31, 2026). A picture can't tell: the blur isn't in
/// it, so the base shows through as if nothing were wrong.
async fn hover_keeps_panes(run: &Run, check: &mut Check, label: &str, points: &[(f32, f32)], cx: &mut AsyncApp) {
    let counts = |cx: &mut AsyncApp| run.window.update(cx, |_, window, _| window.surface_primitives_for_test()).unwrap_or_default();
    let mut differs = Vec::new();
    for (i, &(x, y)) in points.iter().enumerate() {
        let event = PlatformInput::MouseMove(MouseMoveEvent {
            position: point(px(x), px(y)),
            pressed_button: None,
            modifiers: Modifiers::default(),
        });
        let _ = run.window.update(cx, |_, window, cx| window.dispatch_event(event, cx));
        run.draw();
        let partial = counts(cx);
        // The same state drawn whole: the workspace built again.
        run.nudge(cx);
        run.draw();
        let whole = counts(cx);
        if partial != whole {
            log::info!("panes: {label} hover {i} at ({x:.0}, {y:.0}): drawn in part {partial:?}, whole {whole:?}");
            differs.push(i);
        }
    }
    run.shot(&format!("{label}-hovered"));
    check.ok(
        &format!("hovering draws on the surfaces a full redraw does ({label})"),
        differs.is_empty(),
        format!("moves {differs:?} of {}", points.len()),
    );
}
