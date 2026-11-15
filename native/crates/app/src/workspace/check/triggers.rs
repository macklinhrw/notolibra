//! The `triggers` step: a trigger clicked again closes what it opened, and
//! it stays closed (Macklin, October 27, 2026: "clicking that trigger again
//! will always close that thing, not re-open it with a flash"; `ui::press`).
//!
//! Real AppKit clicks, two on each trigger, with frames drawn between and
//! after: a pane header's ⋯ (a dropdown menu), its drawer (a popover), and
//! the ribbon's Workspace views and Minimized tabs (menus the ribbon opens
//! itself). Each must be open after the first click and closed, without
//! opening again, after the second; and a click on another ribbon button
//! closes one menu and opens its own.

use super::super::PaneWorkspace;
use super::{Check, Run, note_group, open_tabs};
use crate::capture::mac;
use gpui_kit::*;

/// Clicks at a window point with AppKit events, as a person does.
fn click(run: &Run, at: (f32, f32)) {
    run.mouse(mac::MouseKind::Moved, at.0, at.1);
    run.mouse(mac::MouseKind::Down, at.0, at.1);
    run.draw();
    run.mouse(mac::MouseKind::Up, at.0, at.1);
    run.draw();
}

/// Open after the first click; closed after the second, and still closed
/// a few frames later (no flash back open).
async fn toggles(run: &Run, check: &mut Check, name: &str, at: (f32, f32), open: &dyn Fn(&Run, &mut AsyncApp) -> bool, cx: &mut AsyncApp) {
    click(run, at);
    run.settle(20, cx).await;
    let first = open(run, cx);
    click(run, at);
    let mut reopened = false;
    for _ in 0..12 {
        run.draw();
        run.wait(20, cx).await;
        reopened |= open(run, cx);
    }
    let last = open(run, cx);
    check.ok(
        &format!("{name}: a second click closes it, with no flash open"),
        first && !last && !reopened,
        format!("open after the first {first}, seen open after the second {reopened}, open at the end {last}"),
    );
    if last {
        run.key(53, "\u{1b}", 0);
        run.settle(10, cx).await;
    }
}

pub(super) async fn triggers(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_tabs(run, cx).await;
    let Some(group) = run.read(cx, |ws, _| note_group(ws, "Welcome")) else {
        check.ok("triggers setup", false, "no note group");
        return;
    };
    // ⋯ is last in the header (28 points in 4 of padding), the drawer before it.
    let header = |ws: &PaneWorkspace, from_right: f64| {
        let rect = ws.group_rect(&group)?;
        Some(ws.window_point(rect.x + rect.width - 4. - from_right, rect.y + 19.5))
    };
    let (Some(dots), Some(drawer)) = (run.read(cx, |ws, _| header(ws, 14.)), run.read(cx, |ws, _| header(ws, 28. + 2. + 14.))) else {
        check.ok("triggers setup", false, "no header");
        return;
    };
    // gpui-base's popovers register while open; the drawer is one too.
    let any_popover = |_: &Run, cx: &mut AsyncApp| cx.update(|cx| gpui_kit::base::GlobalState::is_in_deferred_context(cx));
    toggles(run, check, "the header's ⋯", dots, &any_popover, cx).await;
    let drawer_open = |run: &Run, cx: &mut AsyncApp| run.read(cx, |ws, _| ws.drawer_open.is_some());
    toggles(run, check, "the header's drawer", drawer, &drawer_open, cx).await;

    let Some(ribbon) = run.read(cx, |ws, _| ws.ribbon_view()) else {
        check.ok("triggers: the ribbon", false, "no ribbon");
        return;
    };
    for (id, name) in [("workspace", "the ribbon's Workspace views"), ("minimized", "the ribbon's Minimized tabs")] {
        let Some(button) = cx.update(|cx| ribbon.read(cx).button_bounds(id, cx)) else {
            check.ok(&format!("triggers: {name}"), false, "not on the ribbon");
            continue;
        };
        let at = (f32::from(button.center().x), f32::from(button.center().y));
        let ribbon = ribbon.clone();
        let open = move |_: &Run, cx: &mut AsyncApp| cx.update(|cx| ribbon.read(cx).menu_open_for_test() == Some(id));
        toggles(run, check, name, at, &open, cx).await;
    }
    // Another trigger still opens in one click: Workspace views open, then
    // Minimized tabs.
    let center = |id: &str, cx: &mut AsyncApp| {
        cx.update(|cx| ribbon.read(cx).button_bounds(id, cx)).map(|b| (f32::from(b.center().x), f32::from(b.center().y)))
    };
    if let (Some(views), Some(minimized)) = (center("workspace", cx), center("minimized", cx)) {
        click(run, views);
        run.settle(20, cx).await;
        click(run, minimized);
        run.settle(20, cx).await;
        let kind = cx.update(|cx| ribbon.read(cx).menu_open_for_test());
        check.ok("a click on another ribbon button closes one menu and opens its own", kind == Some("minimized"), format!("{kind:?}"));
        run.key(53, "\u{1b}", 0);
        run.settle(10, cx).await;
    }
}
