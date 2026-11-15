//! `NOTOLIBRA_PANES_TEST=layout`: Edit layout (`super::super::layout_editor`)
//! through real pointer and key events, on Files | Welcome, Practice,
//! Reference | the page.
//!
//! - **In:** the ribbon's action enters it from a maximized pane, which is
//!   restored; one tile per pane.
//! - **Pointer:** the Files tile dropped on the page's middle swaps them
//!   (the preview named "Swap with …" first); ⌘Z puts it back and ⇧⌘Z
//!   again; a tab chip dropped on a tile's right side splits there; a drop
//!   on its own tile changes nothing; a tile's right edge band resizes.
//! - **Keys:** Tab focuses the first tile, ⇧→ swaps it with its neighbour,
//!   Space picks it up and Escape drops it, a second Escape leaves.
//! - **Out:** the arrangement stays, Welcome keeps its editor, the page
//!   shows again; a pane hidden before entering gets a Show button that
//!   shows it.

use super::*;
use crate::capture::mac::{CMD, SHIFT};

fn centre(bounds: Bounds<Pixels>) -> (f32, f32) {
    (f32::from(bounds.center().x), f32::from(bounds.center().y))
}

fn tile(run: &Run, cx: &mut AsyncApp, group: &str) -> Option<Bounds<Pixels>> {
    run.read(cx, |ws, _| ws.layout_tiles_for_test().into_iter().find(|(id, _)| id == group).map(|(_, b)| b))
}

fn group_of_kind(ws: &PaneWorkspace, kind: &str) -> Option<String> {
    ws.layout
        .groups()
        .iter()
        .find(|g| g.views.iter().any(|v| ws.layout.panels.get(v).is_some_and(|p| p.kind == kind)))
        .map(|g| g.id.clone())
}

fn editor(run: &Run, cx: &mut AsyncApp) -> Option<(String, Option<String>, bool, bool)> {
    run.read(cx, |ws, _| ws.layout_editor_for_test())
}

pub(super) async fn layout_editor(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_tabs(run, cx).await;
    let welcome = run.read(cx, |ws, _| ws.pane_titled("Welcome").first().cloned()).unwrap_or_default();
    run.act(cx, |ws, window, cx| ws.activate(&welcome, false, window, cx));
    run.settle(30, cx).await;
    let entity = run.read(cx, |ws, _| ws.note_entity(&welcome));
    let (files, notes, page) = run.read(cx, |ws, _| (group_of_kind(ws, "files"), note_group(ws, "Welcome"), group_of_kind(ws, "browser")));
    let (Some(files), Some(notes), Some(page)) = (files, notes, page) else {
        check.ok("layout setup", false, run.read(cx, |ws, _| ws.summary()));
        return;
    };

    // In, from a maximized pane.
    run.act(cx, |ws, window, cx| ws.toggle_maximize(&notes, window, cx));
    run.settle(60, cx).await;
    run.act(cx, |ws, window, cx| ws.ribbon_action_for_test("layout", window, cx));
    run.settle(60, cx).await;
    let (editing, maximized, tiles) = run.read(cx, |ws, _| (ws.editing_layout(), ws.maximized.clone(), ws.layout_tiles_for_test().len()));
    check.ok(
        "Edit layout opens with one tile per pane, the maximized pane restored",
        editing && maximized.is_none() && tiles == 3,
        format!("{editing} {maximized:?} {tiles}"),
    );
    run.shot("layout-editor");

    // The Files tile dropped on the page's middle swaps them.
    let start = run.read(cx, |ws, _| ws.summary());
    let page_rect = run.read(cx, |ws, _| ws.group_rect(&page));
    if let (Some(from), Some(to)) = (tile(run, cx, &files), tile(run, cx, &page)) {
        let (from, to) = (centre(from), centre(to));
        run.drag(from, to, 16, false, cx).await;
        run.settle(10, cx).await;
        let label = editor(run, cx).and_then(|e| e.1);
        let page_title = run.read(cx, |ws, _| ws.group_title(&page));
        check.ok(
            "dragging a tile previews its placement",
            label.as_deref() == Some(format!("Swap with {page_title}").as_str()),
            format!("{label:?}"),
        );
        run.shot("layout-editor-preview");
        run.mouse(mac::MouseKind::Up, to.0, to.1);
        run.settle(60, cx).await;
        let (rect, state) = (run.read(cx, |ws, _| ws.group_rect(&files)), editor(run, cx));
        check.ok(
            "the drop swaps the panes and can be undone",
            rect == page_rect && state.as_ref().is_some_and(|s| s.0.ends_with("Layout updated.") && s.2 && !s.3),
            format!("{rect:?} {page_rect:?} {state:?}"),
        );
    }
    let swapped = run.read(cx, |ws, _| ws.summary());
    run.key(6, "z", CMD);
    run.settle(60, cx).await;
    let (undone, state) = (run.read(cx, |ws, _| ws.summary()), editor(run, cx));
    check.ok(
        "⌘Z undoes the change",
        undone == start && state.as_ref().is_some_and(|s| s.0 == "Layout change undone." && s.3),
        format!("{undone} {state:?}"),
    );
    run.key(6, "z", CMD | SHIFT);
    run.settle(60, cx).await;
    let redone = run.read(cx, |ws, _| ws.summary());
    check.ok("⇧⌘Z redoes it", redone == swapped, redone);

    // A tab chip onto a tile's right side: a split there.
    let practice = run.read(cx, |ws, _| ws.pane_titled("Practice").first().cloned()).unwrap_or_default();
    run.settle(5, cx).await;
    if let (Some(chip), Some(target)) = (run.read(cx, |ws, _| ws.layout_chip_for_test(&practice)), tile(run, cx, &files)) {
        let from = centre(chip);
        let to = (f32::from(target.right()) - f32::from(target.size.width) * 0.12, f32::from(target.center().y));
        run.drag(from, to, 16, false, cx).await;
        run.settle(10, cx).await;
        let label = editor(run, cx).and_then(|e| e.1);
        run.mouse(mac::MouseKind::Up, to.0, to.1);
        run.settle(60, cx).await;
        let placed = run.read(cx, |ws, _| {
            let group = ws.layout.group_of(&practice)?;
            let (rect, files_rect) = (ws.group_rect(&group.id)?, ws.group_rect(&files)?);
            Some(group.views.len() == 1 && group.id != notes && (rect.x - (files_rect.x + files_rect.width)).abs() < 1.)
        });
        check.ok(
            "a tab dropped on a tile's side splits beside it",
            label.as_deref() == Some("Right of Files") && placed == Some(true),
            format!("{label:?} {placed:?} {}", run.read(cx, |ws, _| ws.summary())),
        );
    } else {
        check.ok("a tab dropped on a tile's side splits beside it", false, "no chip or tile");
    }

    // A tile dropped on itself changes nothing.
    let before = run.read(cx, |ws, _| ws.summary());
    if let Some(own) = tile(run, cx, &notes) {
        let (x, y) = centre(own);
        run.drag((x, y), (x + 20., y + 10.), 6, true, cx).await;
        run.settle(30, cx).await;
        check.ok(
            "a tile dropped on its own middle changes nothing",
            run.read(cx, |ws, _| ws.summary()) == before,
            run.read(cx, |ws, _| ws.summary()),
        );
    }

    // The Files tile's right edge band resizes.
    let width = run.read(cx, |ws, _| ws.group_rect(&files).map(|r| r.width));
    if let Some(rect) = tile(run, cx, &files) {
        let at = (f32::from(rect.right()) - 4., f32::from(rect.center().y));
        run.drag(at, (at.0 + 60., at.1), 12, true, cx).await;
        run.settle(30, cx).await;
        let after = run.read(cx, |ws, _| ws.group_rect(&files).map(|r| r.width));
        let message = editor(run, cx).map(|e| e.0);
        check.ok(
            "an edge band resizes the pane",
            matches!((width, after), (Some(a), Some(b)) if (b - a - 60.).abs() < 2.)
                && message.as_deref() == Some("Pane resized. Drag any shared edge to resize again."),
            format!("{width:?} → {after:?} {message:?}"),
        );
    }

    // Keys: Tab moves on from the tile last pressed (the Files tile's
    // edge) to its tab, as from a focused button; ⇧→ swaps that pane.
    run.key(48, "\t", 0);
    run.settle(5, cx).await;
    let focus = run.read(cx, |ws, _| ws.layout_focus_for_test()).and_then(|f| f.1);
    let files_tab = run.read(cx, |ws, _| ws.layout.group(&files).and_then(|g| g.views.first().cloned()));
    check.ok(
        "Tab moves focus to the next tile item",
        focus.as_ref().is_some_and(|f| f.group == files && f.panel == files_tab),
        format!("{focus:?}"),
    );
    let neighbour = run.read(cx, |ws, _| geometry::neighbor_group(&ws.layout, &files, Edge::Left));
    let before = run.read(cx, |ws, _| ws.group_rect(&files));
    run.key(123, "\u{f702}", SHIFT);
    run.settle(60, cx).await;
    let (after, message) = (run.read(cx, |ws, _| ws.group_rect(&files)), editor(run, cx).map(|e| e.0));
    check.ok(
        "⇧← swaps the focused pane with its neighbour",
        neighbour.is_some() && after.zip(before).is_some_and(|(a, b)| a.x < b.x) && message.as_deref() == Some("Swapped Files left."),
        format!("{neighbour:?} {before:?} → {after:?} {message:?}"),
    );
    run.key(49, " ", 0);
    run.settle(5, cx).await;
    let picked = run.read(cx, |ws, _| ws.layout_focus_for_test()).and_then(|f| f.0);
    run.key(53, "\u{1b}", 0);
    run.settle(5, cx).await;
    let (dropped, still) = (run.read(cx, |ws, _| ws.layout_focus_for_test()).and_then(|f| f.0), run.read(cx, |ws, _| ws.editing_layout()));
    check.ok(
        "Space picks the pane up and Escape drops it",
        picked.is_some() && dropped.is_none() && still,
        format!("{picked:?} {dropped:?} {still}"),
    );
    let kept = run.read(cx, |ws, _| ws.summary());
    run.key(53, "\u{1b}", 0);
    run.settle(60, cx).await;
    let (editing, now, editor_entity) = run.read(cx, |ws, _| (ws.editing_layout(), ws.summary(), ws.note_entity(&welcome)));
    check.ok("a second Escape leaves, keeping the arrangement", !editing && now == kept, format!("{editing} {kept} → {now}"));
    check.ok(
        "the note keeps its editor through Edit layout",
        entity.is_some() && editor_entity == entity,
        format!("{entity:?} {editor_entity:?}"),
    );
    run.settle(30, cx).await;
    let shown =
        run.read(cx, |ws, _| ws.shown_browsers.contains(ws.layout.group(&page).and_then(|g| g.active_view.as_deref()).unwrap_or_default()));
    check.ok("the page shows again", shown, "hidden");
    run.shot("layout-editor-after");

    // A hidden pane: its Show button.
    run.act(cx, |ws, window, cx| {
        ws.set_panes_visible(std::slice::from_ref(&files), false, window, cx);
        ws.toggle_layout_editor(window, cx);
    });
    run.settle(60, cx).await;
    let tiles = run.read(cx, |ws, _| ws.layout_tiles_for_test().len());
    // A few more frames: the arrangement settled before the editor drew.
    for _ in 0..10 {
        run.nudge(cx);
        run.draw();
        run.wait(16, cx).await;
    }
    run.shot("layout-editor-hidden");
    run.act(cx, |ws, window, cx| ws.editor_show(&files, window, cx));
    run.settle(60, cx).await;
    let (visible, tiles_after, state) =
        (run.read(cx, |ws, _| ws.is_group_visible(&files)), run.read(cx, |ws, _| ws.layout_tiles_for_test().len()), editor(run, cx));
    check.ok(
        "a hidden pane's Show button shows it, as one change",
        visible && tiles_after == tiles + 1 && state.is_some_and(|s| s.2),
        format!("{visible} {tiles} → {tiles_after}"),
    );

    // A card lists a pane's first three tabs and "+N"; "+N" lists them all
    // (October 21, 2026: the tiles listed every title).
    let added: Vec<String> = ["Layout tab one", "Layout tab two", "Layout tab three"].iter().map(|s| s.to_string()).collect();
    run.act(cx, |ws, window, cx| {
        let vault = ws.vault.clone();
        for name in &added {
            let path = vault.join(format!("{name}.md"));
            let _ = std::fs::write(&path, "# More\n");
            ws.open_file(&path, true, window, cx);
        }
    });
    run.settle(60, cx).await;
    let group = run
        .read(cx, |ws, _| ws.pane_titled(&added[0]).first().and_then(|p| ws.layout.group_of(p)).map(|g| (g.id.clone(), g.views.clone())));
    let painted = |run: &Run, cx: &mut AsyncApp, views: &[String]| {
        for _ in 0..3 {
            run.draw();
        }
        run.read(cx, |ws, _| views.iter().filter(|v| ws.layout_chip_for_test(v).is_some()).count())
    };
    if let Some((group, views)) = group {
        let first = painted(run, cx, &views);
        run.act(cx, |ws, _, cx| ws.editor_toggle_tabs(&group, cx));
        run.settle(10, cx).await;
        let all = painted(run, cx, &views);
        run.shot("layout-editor-all-tabs");
        check.ok(
            "a card lists three tabs, then all of them after +N",
            views.len() > 3 && first == 3 && all == views.len(),
            format!("{} tabs: {first} then {all}", views.len()),
        );
    } else {
        check.ok("a card lists three tabs, then all of them after +N", false, "no group");
    }
    run.act(cx, |ws, window, cx| {
        for name in &added {
            if let Some(pane) = ws.pane_titled(name).first().cloned() {
                ws.close(&pane, window, cx);
            }
            let _ = std::fs::remove_file(ws.vault.join(format!("{name}.md")));
        }
    });
    run.settle(30, cx).await;
    run.act(cx, |ws, window, cx| ws.toggle_layout_editor(window, cx));
    run.settle(30, cx).await;
}
