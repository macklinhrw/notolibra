//! The `float` step: floating panes and the header's drawer (`floats`),
//! through real pointer and key events where the workspace takes them.
//!
//! The header control is a dropdown: a click opens the drawer and runs
//! nothing, and its rows maximize, restore and float; Float tab and ⌃⌘V float the shown tab and dock it back after its
//! neighbour; a floating pane's header moves it and its corner resizes it;
//! it sits above a tiled page, which stays live, and takes a click over that
//! page; tabs drag into and out of it; Float pane lifts a page's group onto
//! a surface of its own with its page directly above; docking follows the
//! neighbour it remembers after the layout changed, and with nothing
//! remembered joins the group a new tab would open in. A floating pane
//! maximizes from its drawer and restores where it was. Pictures:
//! `-float-tab`, `-float-drawer`, `-float-drawer-hover`, `-float-maximized`,
//! `-float-over-page`, `-float-page`.

use super::super::floats::DrawerAction;
use super::super::{PaneContent, PaneWorkspace, pane_layers};
use super::{Check, Run, note_group, open_tabs};
use crate::capture::mac;
use gpui_kit::*;
use pane_layout::geometry::{self, Bounds as LayoutBounds};
use std::time::{Duration, Instant};

impl PaneWorkspace {
    fn float_of(&self, pane: &str) -> Option<(String, LayoutBounds)> {
        let group = self.layout.group_of(pane)?;
        self.layout.floating(&group.id).map(|f| (f.group.id.clone(), f.bounds))
    }

    fn views_of(&self, group: &str) -> Vec<String> {
        self.layout.group(group).map(|g| g.views.iter().map(|v| self.title(v).title.to_string()).collect()).unwrap_or_default()
    }

    /// A point in the window: `at`, in the workspace.
    pub(super) fn window_point(&self, x: f64, y: f64) -> (f32, f32) {
        let origin = self.drag.origin();
        (x as f32 + f32::from(origin.x), y as f32 + f32::from(origin.y))
    }
}

fn first(run: &Run, cx: &mut AsyncApp, title: &str) -> Option<String> {
    run.read(cx, |ws, _| ws.pane_titled(title).first().cloned())
}

/// Clicks at a window point.
fn click(run: &Run, at: (f32, f32)) {
    run.mouse(mac::MouseKind::Moved, at.0, at.1);
    run.mouse(mac::MouseKind::Down, at.0, at.1);
    run.draw();
    run.mouse(mac::MouseKind::Up, at.0, at.1);
    run.draw();
}

pub(super) async fn floating(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_tabs(run, cx).await;
    let (Some(group), Some(practice), Some(reference), Some(welcome)) = (
        run.read(cx, |ws, _| note_group(ws, "Welcome")),
        first(run, cx, "Practice"),
        first(run, cx, "Reference"),
        first(run, cx, "Welcome"),
    ) else {
        check.ok("float setup", false, "no note group");
        return;
    };

    // ⋯ is last (28 points in 4 of padding); the control is before it.
    let control = |ws: &PaneWorkspace| {
        let rect = ws.group_rect(&group)?;
        let (_, right) = ws.header_insets(super::super::render::to_pixels(rect));
        Some(ws.window_point(rect.x + rect.width - right as f64 - 4. - 28. - 2. - 14., rect.y + 19.5))
    };
    // The control is a dropdown: a click opens the drawer below it and
    // runs nothing; its first row is Maximize pane.
    let button = run.read(cx, |ws, _| control(ws));
    let maximize_row = |at: (f32, f32)| (at.0, at.1 + 35.);
    if let Some(at) = button {
        click(run, at);
        run.settle(20, cx).await;
        let open = run.read(cx, |ws, _| ws.drawer_open.clone());
        check.ok("a click opens the drawer", open.as_deref() == Some(group.as_str()), format!("{open:?}"));
        check.ok(
            "opening the drawer runs nothing",
            run.read(cx, |ws, _| ws.maximized.is_none() && !ws.layout.is_floating(&group)),
            "an action ran",
        );
        click(run, maximize_row(at));
        run.settle(60, cx).await;
        check.ok("the drawer's Maximize pane maximizes", run.read(cx, |ws, _| ws.is_maximized(&group)), "not maximized");
        // Maximized, the header spans the workspace; the same row restores.
        let at = run.read(cx, |ws, _| control(ws)).unwrap_or(at);
        click(run, at);
        run.settle(20, cx).await;
        click(run, maximize_row(at));
        run.settle(60, cx).await;
        check.ok("its Restore panes restores", run.read(cx, |ws, _| ws.maximized.is_none()), "still maximized");
    }

    // Float tab from the drawer, its second row: the shown tab floats.
    run.act(cx, |ws, window, cx| ws.activate(&reference, false, window, cx));
    run.settle(10, cx).await;
    if let Some(at) = button {
        click(run, at);
        run.settle(20, cx).await;
        // As a person does: the pointer rests on it, its tooltip shows.
        let item = (at.0, at.1 + 35. + 30.);
        run.mouse(mac::MouseKind::Moved, item.0, item.1);
        for _ in 0..30 {
            run.nudge(cx);
            run.draw();
            run.wait(40, cx).await;
        }
        run.shot("float-drawer-hover");
        click(run, item);
    }
    run.settle(60, cx).await;
    let floated = run.read(cx, |ws, _| ws.float_of(&reference));
    let left = run.read(cx, |ws, _| ws.views_of(&group));
    check.ok("Float tab floats the shown tab alone", floated.is_some() && left == ["Welcome", "Practice"], format!("{floated:?} {left:?}"));
    run.shot("float-tab");
    let Some((float, _)) = floated else { return };

    // It draws on its own surface, just under the overlays.
    let stacked = run
        .with_window(cx, |window, cx| {
            let surface = run.workspace.read(cx).pane_layers.surface_for_check(&float)?;
            let order = pane_layers::order_for_check(window);
            let overlay = window.enable_window_composition().ok()?.overlay_surface();
            let at = order.iter().position(|s| *s == surface)?;
            Some(order.get(at + 1) == Some(&overlay))
        })
        .flatten();
    check.ok("a floating pane has its own surface under the overlays", stacked == Some(true), format!("{stacked:?}"));

    // The drawer, open.
    run.act(cx, |ws, _, cx| {
        ws.drawer_open = Some(group.clone());
        cx.notify();
    });
    run.settle(20, cx).await;
    run.shot("float-drawer");
    run.act(cx, |ws, _, cx| {
        ws.drawer_open = None;
        cx.notify();
    });

    // Float tab again: Practice, then Dock from its drawer puts it back
    // after Welcome.
    run.act(cx, |ws, window, cx| ws.run_drawer_action(&group, DrawerAction::FloatTab, window, cx));
    run.settle(60, cx).await;
    let practice_float = run.read(cx, |ws, _| ws.float_of(&practice));
    check.ok(
        "Float tab floats the next shown tab",
        practice_float.is_some() && run.read(cx, |ws, _| ws.views_of(&group)) == ["Welcome"],
        format!("{practice_float:?}"),
    );
    if let Some((practice_group, _)) = practice_float {
        run.act(cx, |ws, window, cx| ws.dock(&practice_group, window, cx));
        run.settle(60, cx).await;
        let views = run.read(cx, |ws, _| ws.views_of(&group));
        check.ok("Dock puts a tab back after its neighbour", views == ["Welcome", "Practice"], format!("{views:?}"));
    }

    // ⌃⌘V floats the active tab, and docks it.
    run.act(cx, |ws, window, cx| ws.activate(&welcome, true, window, cx));
    run.settle(10, cx).await;
    run.key(9, "v", mac::CTRL | mac::CMD);
    run.settle(60, cx).await;
    let keyed = run.read(cx, |ws, _| ws.float_of(&welcome));
    check.ok("⌃⌘V floats the active tab", keyed.is_some(), "not floating");
    run.key(9, "v", mac::CTRL | mac::CMD);
    run.settle(60, cx).await;
    let views = run.read(cx, |ws, _| ws.views_of(&group));
    check.ok(
        "⌃⌘V docks it back where it was",
        run.read(cx, |ws, _| ws.float_of(&welcome).is_none()) && views == ["Welcome", "Practice"],
        format!("{views:?}"),
    );

    // Moved by its header, resized by its corner.
    let Some(before) = run.read(cx, |ws, _| ws.layout.floating(&float).map(|f| f.bounds)) else { return };
    let grab = run.read(cx, |ws, _| ws.window_point(before.x + before.width - 100., before.y + 20.));
    run.drag(grab, (grab.0 - 120., grab.1 + 60.), 8, true, cx).await;
    run.settle(20, cx).await;
    let moved = run.read(cx, |ws, _| ws.layout.floating(&float).map(|f| f.bounds));
    check.ok(
        "its header moves it",
        moved.is_some_and(|m| (m.x - (before.x - 120.)).abs() < 1.5 && (m.y - (before.y + 60.)).abs() < 1.5 && m.width == before.width),
        format!("{before:?} → {moved:?}"),
    );
    let Some(moved) = moved else { return };
    let corner = run.read(cx, |ws, _| ws.window_point(moved.x + moved.width + 1., moved.y + moved.height + 1.));
    run.drag(corner, (corner.0 + 80., corner.1 + 40.), 8, true, cx).await;
    run.settle(20, cx).await;
    let resized = run.read(cx, |ws, _| ws.layout.floating(&float).map(|f| f.bounds));
    check.ok(
        "its corner resizes it",
        resized.is_some_and(|r| {
            (r.width - (moved.width + 80.)).abs() < 1.5 && (r.height - (moved.height + 40.)).abs() < 1.5 && r.x == moved.x
        }),
        format!("{moved:?} → {resized:?}"),
    );

    // Maximized from its drawer (Dock, then Maximize), it fills the
    // workspace; the same row, now Restore panes, puts it back where it was.
    let float_control =
        run.read(cx, |ws, _| ws.float_rect(&float).map(|r| ws.window_point(r.x + r.width - 4. - 28. - 2. - 14., r.y + 19.5)));
    let held = run.read(cx, |ws, _| ws.layout.floating(&float).map(|f| f.bounds));
    if let Some(at) = float_control {
        click(run, at);
        run.settle(20, cx).await;
        click(run, (at.0, at.1 + 35. + 30.));
        run.settle(60, cx).await;
        let (maximized, rect, area) = run.read(cx, |ws, _| (ws.is_maximized(&float), ws.float_rect(&float), ws.area()));
        check.ok(
            "a floating pane maximizes from its drawer, in one click",
            maximized && rect == Some(area),
            format!("{maximized} {rect:?}"),
        );
        run.shot("float-maximized");
        let at = run
            .read(cx, |ws, _| ws.float_rect(&float).map(|r| ws.window_point(r.x + r.width - 4. - 28. - 2. - 14., r.y + 19.5)))
            .unwrap_or(at);
        click(run, at);
        run.settle(20, cx).await;
        click(run, (at.0, at.1 + 35. + 30.));
        run.settle(60, cx).await;
        let (maximized, bounds) = run.read(cx, |ws, _| (ws.is_maximized(&float), ws.layout.floating(&float).map(|f| f.bounds)));
        check.ok(
            "its Restore panes puts it back where it floated",
            !maximized && bounds == held,
            format!("{maximized} {held:?} → {bounds:?}"),
        );
    }

    // A click in it, over a tiled note, makes it the active pane.
    run.act(cx, |ws, window, cx| ws.activate(&welcome, false, window, cx));
    let body = run.read(cx, |ws, _| {
        ws.layout.floating(&float).map(|f| ws.window_point(f.bounds.x + f.bounds.width / 2., f.bounds.y + f.bounds.height / 2. + 20.))
    });
    if let Some(at) = body {
        click(run, at);
        run.settle(10, cx).await;
        let active = run.read(cx, |ws, _| ws.active_pane());
        check.ok(
            "a click on a floating pane over a note goes to the pane",
            active.as_deref() == Some(reference.as_str()),
            format!("{active:?}"),
        );
    }
    // Another pane maximized: clicking the floating pane's tab, then its
    // body, makes it active and leaves the other maximized.
    run.act(cx, |ws, window, cx| {
        ws.activate(&welcome, false, window, cx);
        ws.toggle_maximize(&group, window, cx);
    });
    run.settle(60, cx).await;
    for at in [
        run.read(cx, |ws, _| ws.tab_center(&reference)),
        run.read(cx, |ws, _| {
            ws.layout.floating(&float).map(|f| ws.window_point(f.bounds.x + f.bounds.width / 2., f.bounds.y + f.bounds.height / 2. + 20.))
        }),
    ] {
        let Some(at) = at else { continue };
        run.act(cx, |ws, window, cx| ws.activate(&welcome, false, window, cx));
        click(run, at);
        run.settle(20, cx).await;
    }
    let (maximized, active) = run.read(cx, |ws, _| (ws.maximized.clone(), ws.active_pane()));
    check.ok(
        "clicking a floating pane leaves another pane maximized",
        maximized.as_deref() == Some(group.as_str()) && active.as_deref() == Some(reference.as_str()),
        format!("{maximized:?} {active:?}"),
    );
    run.act(cx, |ws, window, cx| ws.toggle_maximize(&group, window, cx));
    run.settle(60, cx).await;

    // Over a live page: the page stays live, the floating pane takes a
    // click over it.
    let browser = run.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.layout.panels[id].kind == "browser"));
    let Some(browser) = browser else {
        check.ok("float over a page: setup", false, "no browser");
        return;
    };
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        run.draw();
        run.wait(50, cx).await;
        let shown = run
            .read(cx, |ws, cx| matches!(ws.contents.get(&browser), Some(PaneContent::Browser(b)) if b.read(cx).reveal_state_for_test().1));
        if shown {
            break;
        }
    }
    let page = run.read(cx, |ws, cx| match ws.contents.get(&browser) {
        Some(PaneContent::Browser(b)) => b.read(cx).page_bounds_for_test(),
        _ => None,
    });
    if let Some(page) = page {
        run.act(cx, |ws, window, cx| {
            let origin = ws.drag.origin();
            let centre = (f64::from(f32::from(page.center().x - origin.x)), f64::from(f32::from(page.center().y - origin.y)));
            if let Some(floating) = ws.layout.floating_mut(&float) {
                floating.bounds = LayoutBounds::new(centre.0 - 180., centre.1 - 130., 360., 260.);
            }
            ws.activate(&browser, false, window, cx);
        });
        run.settle(60, cx).await;
        let live = run.read(cx, |ws, cx| {
            !ws.frozen_browsers.contains(&browser)
                && matches!(ws.contents.get(&browser), Some(PaneContent::Browser(b)) if b.read(cx).reveal_state_for_test().1)
        });
        check.ok("a page under a floating pane stays live", live, "frozen or hidden");
        run.shot("float-over-page");
        let body = run.read(cx, |ws, _| {
            ws.layout.floating(&float).map(|f| ws.window_point(f.bounds.x + f.bounds.width / 2., f.bounds.y + f.bounds.height / 2. + 20.))
        });
        if let Some(at) = body {
            click(run, at);
            run.settle(10, cx).await;
            let active = run.read(cx, |ws, _| ws.active_pane());
            check.ok(
                "a click on a floating pane over a page goes to the pane",
                active.as_deref() == Some(reference.as_str()),
                format!("{active:?}"),
            );
        }
    } else {
        check.ok("float over a page: the page has bounds", false, "none");
    }

    // A tab dragged into the floating pane, and out again.
    let from = run.read(cx, |ws, _| ws.tab_center(&practice));
    let into = run.read(cx, |ws, _| {
        ws.layout.floating(&float).map(|f| ws.window_point(f.bounds.x + f.bounds.width / 2., f.bounds.y + f.bounds.height / 2. + 30.))
    });
    if let (Some(from), Some(into)) = (from, into) {
        run.drag(from, into, 12, true, cx).await;
        run.settle(60, cx).await;
        let views = run.read(cx, |ws, _| ws.views_of(&float));
        check.ok("a tab dragged onto a floating pane joins it", views == ["Reference", "Practice"], format!("{views:?}"));
        let back_from = run.read(cx, |ws, _| ws.tab_center(&practice));
        let back_to = run.read(cx, |ws, _| {
            let rect = geometry::group_bounds(&ws.layout).get(&group).copied()?;
            Some(ws.window_point(rect.x + rect.width / 2., rect.y + rect.height / 2.))
        });
        if let (Some(back_from), Some(back_to)) = (back_from, back_to) {
            run.drag(back_from, back_to, 12, true, cx).await;
            run.settle(60, cx).await;
            let (views, floating) = (run.read(cx, |ws, _| ws.views_of(&group)), run.read(cx, |ws, _| ws.views_of(&float)));
            check.ok(
                "and dragged out, leaves it",
                views == ["Welcome", "Practice"] && floating == ["Reference"],
                format!("{views:?} {floating:?}"),
            );
        }
    }
    // Docked: after Practice, its neighbour.
    run.act(cx, |ws, window, cx| ws.dock(&float, window, cx));
    run.settle(60, cx).await;
    let views = run.read(cx, |ws, _| ws.views_of(&group));
    check.ok(
        "Reference docks back after Practice",
        views == ["Welcome", "Practice", "Reference"] && run.read(cx, |ws, _| ws.layout.floating.is_empty()),
        format!("{views:?}"),
    );

    // Float pane: the page's group lifts, the page directly above its surface.
    let Some(page_group) = run.read(cx, |ws, _| ws.layout.group_of(&browser).map(|g| g.id.clone())) else { return };
    run.act(cx, |ws, window, cx| ws.float_pane(&page_group, window, cx));
    run.settle(60, cx).await;
    for _ in 0..10 {
        run.draw();
        run.wait(30, cx).await;
    }
    let lifted = run.read(cx, |ws, _| ws.layout.is_floating(&page_group) && !ws.layout.tiled_groups().iter().any(|g| g.id == page_group));
    check.ok("Float pane lifts the whole group out of the tree", lifted, run.read(cx, |ws, _| ws.summary()));
    let page_above = run
        .with_window(cx, |window, cx| {
            let ws = run.workspace.read(cx);
            let surface = ws.pane_layers.surface_for_check(&page_group)?;
            let page = match ws.contents.get(&browser) {
                Some(PaneContent::Browser(b)) => pane_layers::page_surface_for_check(b.entity_id())?,
                _ => return None,
            };
            Some(pane_layers::parent_for_check(window, page) == Some(surface))
        })
        .flatten();
    check.ok("a floating page is inside its pane's surface", page_above == Some(true), format!("{page_above:?}"));
    let shown = run.read(cx, |ws, cx| {
        !ws.frozen_browsers.contains(&browser)
            && matches!(ws.contents.get(&browser), Some(PaneContent::Browser(b)) if b.read(cx).reveal_state_for_test().1)
    });
    check.ok("a floating page shows", shown, "frozen or hidden");
    run.shot("float-page");

    // The layout changes meanwhile: Files and Welcome's group swap. Docking
    // follows the neighbour, Welcome's group, to the left of Files now.
    let files_group = run.read(cx, |ws, _| {
        ws.ordered_panes().into_iter().find(|id| ws.layout.panels[id].kind == "files").and_then(|id| ws.group_of_pane(&id))
    });
    if let Some(files_group) = files_group {
        run.act(cx, |ws, window, cx| {
            if let Some(plan) = geometry::plan_swap(&ws.layout, &files_group, &group) {
                ws.apply_geometry(plan.layout, window, cx);
            }
        });
        run.settle(60, cx).await;
        run.act(cx, |ws, window, cx| ws.dock(&page_group, window, cx));
        run.settle(60, cx).await;
        let order = run.read(cx, |ws, _| {
            let mut rects = geometry::group_rects(&ws.layout);
            rects.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
            rects.into_iter().map(|(id, _)| id).collect::<Vec<_>>()
        });
        check.ok(
            "a pane docks beside its neighbour wherever it moved",
            order == [group.clone(), page_group.clone(), files_group.clone()],
            format!("{order:?}"),
        );

        // Nothing remembered: it docks where a new tab opens.
        run.act(cx, |ws, window, cx| {
            ws.activate(&welcome, false, window, cx);
            ws.float_pane(&files_group, window, cx);
            if let Some(floating) = ws.layout.floating_mut(&files_group) {
                floating.anchor = None;
            }
            ws.activate(&welcome, false, window, cx);
            ws.dock(&files_group, window, cx);
        });
        run.settle(60, cx).await;
        let joined = run.read(cx, |ws, _| ws.views_of(&group));
        check.ok(
            "with nothing remembered, it docks where a new tab opens",
            joined.last().map(String::as_str) == Some("Files") && run.read(cx, |ws, _| ws.layout.floating.is_empty()),
            format!("{joined:?}"),
        );
    }
}

/// Settings → Pane drawer (`drawer-settings`): the ribbon's builder over the
/// drawer's buttons. Removing Float tab there takes it out of a pane's
/// drawer; Reset drawer brings it back. Pictures `-drawer-settings`,
/// `-drawer-settings-removed`, `-drawer-settings-drawer`.
pub(super) async fn drawer_settings(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_tabs(run, cx).await;
    let Some(group) = run.read(cx, |ws, _| note_group(ws, "Welcome")) else {
        check.ok("drawer settings setup", false, "no note group");
        return;
    };
    run.with_window(cx, |window, cx| {
        crate::settings_dialog::open_in(window, cx);
        if let Some(dialog) = crate::settings_dialog::dialog_in(window, cx) {
            dialog.update(cx, |d, cx| d.set_category(crate::settings_dialog::Category::PaneDrawer, window, cx));
        }
    });
    run.settle(40, cx).await;
    let builder =
        run.with_window(cx, |window, cx| crate::settings_dialog::dialog_in(window, cx).and_then(|d| d.read(cx).drawer_builder())).flatten();
    let Some(builder) = builder else {
        check.ok("Settings → Pane drawer shows the builder", false, "none");
        return;
    };
    let every = ["maximize", "float-tab", "float-pane", "minimize-pane", "toggle-pane"];
    let order = cx.update(|cx| builder.read(cx).order_for_test(cx));
    check.ok("Settings → Pane drawer lists every button, in order", order.0 == every && order.1.is_empty(), format!("{order:?}"));
    run.shot("drawer-settings");

    // Float tab clicked, then Remove from drawer.
    let center = |b: Bounds<Pixels>| (f32::from(b.center().x), f32::from(b.center().y));
    if let Some((_, tile)) = cx.update(|cx| builder.read(cx).tile_for_test("float-tab")) {
        click(run, center(tile));
        run.settle(20, cx).await;
    }
    if let Some(button) = cx.update(|cx| builder.read(cx).button_for_test("visibility")) {
        click(run, center(button));
        run.settle(20, cx).await;
    }
    let shown = |cx: &mut AsyncApp| {
        cx.update(|cx| super::super::floats::drawer_layout(cx).into_iter().filter(|e| e.visible).map(|e| e.id).collect::<Vec<_>>())
    };
    let after = shown(cx);
    check.ok(
        "Remove from drawer takes Float tab out",
        after == ["maximize", "float-pane", "minimize-pane", "toggle-pane"],
        format!("{after:?}"),
    );
    run.shot("drawer-settings-removed");

    // The pane's drawer follows.
    run.with_window(cx, |window, cx| crate::settings_dialog::close_for_test(window, cx));
    run.act(cx, |ws, _, cx| {
        ws.drawer_open = Some(group.clone());
        cx.notify();
    });
    run.settle(20, cx).await;
    run.shot("drawer-settings-drawer");
    let rows = run.read(cx, |ws, cx| {
        ws.layout.group(&group).map(|g| ws.drawer_choices(g, cx).into_iter().map(|c| c.0.to_string()).collect::<Vec<_>>())
    });
    check.ok(
        "a pane's drawer shows only the chosen buttons",
        rows.as_deref()
            == Some(&["maximize".to_owned(), "float-pane".to_owned(), "minimize-pane".to_owned(), "toggle-pane".to_owned()][..]),
        format!("{rows:?}"),
    );
    // Maximized, Restore panes stays even with Maximize pane removed.
    cx.update(|cx| builder.update(cx, |b, cx| b.set_visible("maximize", false, cx)));
    run.act(cx, |ws, window, cx| {
        ws.drawer_open = None;
        ws.toggle_maximize(&group, window, cx);
    });
    run.settle(60, cx).await;
    let rows = run.read(cx, |ws, cx| {
        ws.layout.group(&group).map(|g| ws.drawer_choices(g, cx).into_iter().map(|c| c.0.to_string()).collect::<Vec<_>>())
    });
    check.ok(
        "a maximized pane's drawer keeps Restore panes",
        rows.as_ref().and_then(|r| r.first()).map(String::as_str) == Some("maximize"),
        format!("{rows:?}"),
    );
    run.act(cx, |ws, window, cx| ws.toggle_maximize(&group, window, cx));
    run.settle(60, cx).await;

    cx.update(|cx| builder.update(cx, |b, cx| b.reset(cx)));
    let reset = shown(cx);
    check.ok("Reset drawer shows every button again", reset == every, format!("{reset:?}"));

    // Show or hide pane, the last row: a right-click chooses its target
    // (the first entry is Column 1, the Files column), a click hides it.
    let control = run.read(cx, |ws, _| {
        let rect = ws.group_rect(&group)?;
        Some(ws.window_point(rect.x + rect.width - 4. - 28. - 2. - 14., rect.y + 19.5))
    });
    let files = run.read(cx, |ws, _| {
        ws.layout
            .tiled_groups()
            .iter()
            .find(|g| g.views.iter().any(|v| ws.pane(v).is_some_and(|p| p.kind == "files")))
            .map(|g| g.id.clone())
    });
    let corner = run.read(cx, |ws, _| ws.toggle_label(super::super::toggles::Slot::Right));
    let (Some(at), Some(files)) = (control, files) else {
        check.ok("drawer toggle setup", false, "no control or Files pane");
        return;
    };
    let row = (at.0, at.1 + 35. + 4. * 30.);
    click(run, at);
    run.settle(20, cx).await;
    right_click(run, row, cx);
    run.settle(20, cx).await;
    let choosing = run.read(cx, |ws, _| ws.drawer_choosing && ws.drawer_open.is_some());
    check.ok("a right-click on Show or hide pane lists its targets in the drawer", choosing, "not choosing");
    run.shot("drawer-toggle-targets");
    // The list's first row (Column 1: Files), below its caption.
    click(run, (at.0 - 60., at.1 + 35. + 24.));
    run.settle(20, cx).await;
    let target = run.read(cx, |ws, _| ws.toggle_target(super::super::toggles::Slot::Right));
    check.ok(
        "a right-click on Show or hide pane chooses its target",
        target.as_ref().is_some_and(|t| t.groups().contains(&files)),
        format!("{corner:?} → {target:?}"),
    );
    let (open, choosing) = run.read(cx, |ws, _| (ws.drawer_open.clone(), ws.drawer_choosing));
    check.ok(
        "after choosing, the drawer shows its buttons again",
        open.as_deref() == Some(group.as_str()) && !choosing,
        format!("{open:?} {choosing}"),
    );
    run.shot("drawer-toggle");
    click(run, row);
    run.settle(60, cx).await;
    check.ok("Show or hide pane hides its target", !run.read(cx, |ws, _| ws.is_group_visible(&files)), "still shown");
    run.act(cx, |ws, window, cx| ws.toggle_pane(super::super::toggles::Slot::Right, window, cx));
    run.settle(60, cx).await;
    check.ok("and shows it again", run.read(cx, |ws, _| ws.is_group_visible(&files)), "still hidden");
}

/// A right-click at a window point, dispatched to GPUI as one: AppKit's
/// synthetic right-clicks arrive as left ones (README, Pane workspace → Checks).
fn right_click(run: &Run, at: (f32, f32), cx: &mut AsyncApp) {
    let position = point(px(at.0), px(at.1));
    run.mouse(mac::MouseKind::Moved, at.0, at.1);
    run.with_window(cx, |window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Right,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Right, position, modifiers: Modifiers::default(), click_count: 1 }),
            cx,
        );
    });
    run.draw();
}
