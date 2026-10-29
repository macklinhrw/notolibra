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
    let (Some(notes), Some(reference)) = (run.read(cx, |ws, _| note_group(ws, "Welcome")), run.read(cx, |ws, _| ws.pane_titled("Reference").first().cloned())) else {
        check.ok("minimize setup", false, "no notes");
        return;
    };

    // A tab.
    run.act(cx, |ws, window, cx| ws.minimize(&reference, false, window, cx));
    run.settle(40, cx).await;
    let (views, list) = run.read(cx, |ws, _| (ws.titles_of(&notes), ws.minimized_list()));
    check.ok("a minimized tab leaves its pane and is listed", views == ["Welcome", "Practice"] && list.len() == 1 && list[0].1 == "Reference", format!("{views:?} {list:?}"));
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
        run.key(53, "\u{1b}", 0);
        run.settle(10, cx).await;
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
    check.ok("restored, a tab is back after its neighbour", views == ["Welcome", "Practice", "Reference"] && run.read(cx, |ws, _| ws.layout.minimized.is_empty()), format!("{views:?}"));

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
        run.act(cx, |ws, window, cx| ws.float_tab(&practice, window, cx));
        run.settle(40, cx).await;
        let float = run.read(cx, |ws, _| ws.layout.floating.last().map(|f| (f.group.id.clone(), f.bounds)));
        if let Some((float, bounds)) = float {
            run.act(cx, |ws, window, cx| ws.minimize(&practice, true, window, cx));
            run.settle(40, cx).await;
            check.ok("a minimized floating pane leaves the screen", run.read(cx, |ws, _| ws.layout.floating.is_empty()), "still floating");
            run.act(cx, |ws, window, cx| ws.restore_minimized(&float, window, cx));
            run.settle(40, cx).await;
            let back = run.read(cx, |ws, _| ws.layout.floating(&float).map(|f| f.bounds));
            check.ok("restored, it floats where it was", back == Some(bounds), format!("{bounds:?} → {back:?}"));
            run.act(cx, |ws, window, cx| ws.dock(&float, window, cx));
            run.settle(40, cx).await;
        }
    }

    // The drawer's Minimize pane, then Restore all.
    run.act(cx, |ws, window, cx| {
        if let Some(welcome) = ws.pane_titled("Welcome").first().cloned() {
            ws.activate(&welcome, false, window, cx);
        }
        ws.run_drawer_action(&notes, DrawerAction::MinimizePane, window, cx);
    });
    run.settle(40, cx).await;
    let (count, gone) = run.read(cx, |ws, _| (ws.layout.minimized.iter().map(|m| m.group.views.len()).collect::<Vec<_>>(), ws.layout.group(&notes).is_none()));
    check.ok("the drawer's Minimize pane minimizes the whole pane", count == [3] && gone, format!("{count:?} {gone}"));
    run.act(cx, |ws, window, cx| {
        ws.restore_all_minimized(window, cx);
        ws.run_drawer_action(&notes, DrawerAction::Maximize, window, cx);
        ws.toggle_maximize(&notes, window, cx);
    });
    run.settle(40, cx).await;
    let views = run.read(cx, |ws, _| ws.titles_of(&notes));
    check.ok("Restore all brings every tab back", run.read(cx, |ws, _| ws.layout.minimized.is_empty()) && views.len() == 3, format!("{views:?}"));

    // The drawer's Search tabs opens the palette in tabs mode.
    let mode = std::cell::Cell::new(None);
    run.act(cx, |ws, window, cx| {
        ws.run_drawer_action(&notes, DrawerAction::SearchTabs, window, cx);
        mode.set(crate::tools::palette::current(window, cx).map(|p| p.read(cx).mode));
        ws.close_palette(window, cx);
    });
    run.settle(20, cx).await;
    check.ok("the drawer's Search tabs opens the palette's Open tabs", mode.get() == Some(crate::tools::palette::Mode::Tabs), format!("{:?}", mode.get()));
}
