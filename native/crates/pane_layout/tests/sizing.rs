//! `tests/pane-sizing.test.ts` and `tests/pane-sizing-drift.test.ts`.

use pane_layout::geometry::{Bounds, Edge, group_bounds, resize_group_edge};
use pane_layout::layout::{Layout, NodeData, decode_layout, encode_layout};
use pane_layout::sizing::{align_sizing, initial_sizing, project, project_sizing, reconcile_sizing, set_sizing_visibility};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn leaf(id: &str, size: f64) -> Value {
    json!({ "type": "leaf", "size": size, "data": { "id": id, "views": [id], "activeView": id } })
}
fn branch(size: f64, data: Vec<Value>) -> Value {
    json!({ "type": "branch", "size": size, "data": data })
}
fn make(width: f64, height: f64, orientation: &str, root: Value, panels: Value) -> Layout {
    Layout::from_value_unchecked(
        &json!({ "panels": panels, "grid": { "width": width, "height": height, "orientation": orientation, "root": root } }),
    )
    .unwrap()
}
fn fixture() -> Layout {
    make(1400., 800., "HORIZONTAL", branch(800., vec![leaf("a", 240.), leaf("b", 860.), leaf("c", 300.)]), json!({}))
}
fn nested() -> Layout {
    make(
        1200.,
        800.,
        "HORIZONTAL",
        branch(800., vec![branch(800., vec![branch(400., vec![leaf("a", 400.), leaf("b", 400.)]), leaf("c", 400.)]), leaf("d", 400.)]),
        json!({}),
    )
}
fn toggle(layout: &Layout, id: &str, show: bool) -> Layout {
    set_sizing_visibility(layout, &[id], show).unwrap()
}
fn gb(layout: &Layout) -> BTreeMap<String, Bounds> {
    group_bounds(layout)
}
fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.005
}

#[test]
fn shares_a_hidden_slot_equally_with_every_visible_sibling() {
    let layout = fixture();
    let hidden = project(&toggle(&layout, "a", false));
    assert_eq!(gb(&hidden)["b"], Bounds::new(0., 0., 980., 800.));
    assert_eq!(gb(&hidden)["c"], Bounds::new(980., 0., 420., 800.));
    // Showing it again takes the same amount back from each.
    assert_eq!(gb(&project(&toggle(&toggle(&layout, "a", false), "a", true))), gb(&layout));
}

#[test]
fn keeps_sidebar_widths_while_document_panes_share_the_space() {
    let kinds = [("files", "files"), ("one", "note"), ("two", "note"), ("outline", "outline")];
    let panels: serde_json::Map<String, Value> = kinds
        .iter()
        .map(|(id, kind)| {
            (id.to_string(), json!({ "id": id, "contentComponent": "pane", "params": { "pane": { "kind": kind, "state": {} } } }))
        })
        .collect();
    let layout = make(
        1400.,
        800.,
        "HORIZONTAL",
        branch(800., vec![leaf("files", 240.), leaf("one", 430.), leaf("two", 430.), leaf("outline", 300.)]),
        Value::Object(panels),
    );
    let no_outline = gb(&project(&toggle(&layout, "outline", false)));
    assert_eq!([no_outline["files"].width, no_outline["one"].width, no_outline["two"].width], [240., 580., 580.]);
    let no_files = gb(&project(&toggle(&layout, "files", false)));
    assert_eq!([no_files["one"].width, no_files["two"].width, no_files["outline"].width], [550., 550., 300.]);
    // Only when nothing else is left do sidebars absorb the space.
    let only_tools = toggle(&toggle(&toggle(&layout, "one", false), "two", false), "outline", false);
    assert_eq!(gb(&project(&only_tools))["files"].width, 1400.);
    let mut intent = layout.clone();
    for id in ["outline", "files", "one"] {
        intent = toggle(&intent, id, false);
    }
    for id in ["one", "outline", "files"] {
        intent = toggle(&intent, id, true);
    }
    assert_eq!(gb(&project(&intent)), gb(&layout));
}

#[test]
fn restores_identical_bounds_through_every_two_pane_toggle_order() {
    for hide in [["a", "c"], ["c", "a"]] {
        for show in [["a", "c"], ["c", "a"]] {
            let mut intent = fixture();
            for id in hide {
                intent = toggle(&intent, id, false);
            }
            for id in show {
                intent = toggle(&intent, id, true);
            }
            assert_eq!(gb(&project(&intent)), gb(&fixture()));
        }
    }
}

#[test]
fn keeps_a_hidden_reservation_and_explicit_resize_on_reopening() {
    let intent = toggle(&fixture(), "a", false);
    let before = project(&intent);
    let resized = resize_group_edge(&before, "b", Edge::Right, -100.).unwrap();
    let edited = reconcile_sizing(&intent, &before, &resized);
    assert_eq!(gb(&project(&edited))["b"].width, 880.);
    let shown = gb(&project(&toggle(&edited, "a", true)));
    assert_eq!(shown["a"].width, 240.);
    assert_eq!(shown["b"].width, 760.);
    assert_eq!(shown["c"].width, 400.);
}

#[test]
fn does_not_treat_viewport_resizing_as_an_explicit_change_to_preferences() {
    let intent = toggle(&fixture(), "a", false);
    let before = project(&intent);
    let small = project_sizing(&intent, 1000., 700.);
    let next = reconcile_sizing(&intent, &before, &small);
    assert_eq!(gb(&project_sizing(&toggle(&next, "a", true), 1400., 800.)), gb(&fixture()));
}

#[test]
fn handles_entirely_hidden_branches_and_refuses_the_last_visible_pane_or_impossible_restoration() {
    let mut intent = nested();
    for id in ["a", "b", "c"] {
        intent = toggle(&intent, id, false);
    }
    assert_eq!(gb(&project(&intent))["d"].width, 1200.);
    assert!(set_sizing_visibility(&intent, &["d"], false).is_none());
    for id in ["b", "c", "a"] {
        intent = toggle(&intent, id, true);
    }
    assert_eq!(gb(&project(&intent)), gb(&nested()));
    let mut small = toggle(&fixture(), "a", false);
    small.grid.width = 500.;
    assert!(set_sizing_visibility(&small, &["a"], true).is_none());
}

#[test]
fn round_trips_preferences_through_json_without_losing_hidden_dimensions() {
    let intent = toggle(&fixture(), "a", false);
    let intent = Layout::from_value_unchecked(&intent.to_value()).unwrap();
    assert_eq!(gb(&project(&toggle(&intent, "a", true))), gb(&fixture()));
    let hidden = project(&toggle(&fixture(), "a", false));
    assert_eq!(gb(&project(&initial_sizing(&hidden))), gb(&hidden));
}

#[test]
fn keeps_the_opposite_boundary_fixed_across_an_intervening_perpendicular_split_until_a_pane_reaches_its_minimum() {
    let resized = gb(&resize_group_edge(&nested(), "b", Edge::Right, 100.).unwrap());
    assert_eq!(resized["a"].width, 400.);
    assert_eq!(resized["b"].x, 400.);
    assert_eq!(resized["b"].width, 500.);
    assert_eq!(resized["c"].width, 900.);
    assert_eq!(resized["d"].width, 300.);
    let small = gb(&resize_group_edge(&nested(), "d", Edge::Left, -150.).unwrap());
    assert_eq!(small["a"].width, 400.);
    assert_eq!(small["b"].width, 250.);
    assert_eq!(small["c"].width, 650.);
    assert_eq!(small["d"].width, 550.);
    // Once b reaches its minimum it pushes a; the move stops when both are at theirs.
    let clamped = gb(&resize_group_edge(&nested(), "d", Edge::Left, -10000.).unwrap());
    assert_eq!(clamped["a"].width, 180.);
    assert_eq!(clamped["b"].width, 180.);
    assert_eq!(clamped["c"].width, 360.);
    assert_eq!(clamped["d"].width, 840.);
}

#[test]
fn pushes_stacked_panes_past_a_pane_at_its_minimum_height() {
    // A row of book, note and a Calendar-over-Files column, above a full-width drawing.
    let layout = make(
        1400.,
        1000.,
        "VERTICAL",
        branch(
            1400.,
            vec![
                branch(640., vec![leaf("book", 500.), leaf("note", 500.), branch(400., vec![leaf("calendar", 500.), leaf("files", 140.)])]),
                leaf("drawing", 360.),
            ],
        ),
        json!({}),
    );
    let up = gb(&resize_group_edge(&layout, "note", Edge::Bottom, -200.).unwrap());
    assert_eq!(up["files"].height, 140.);
    assert_eq!(up["calendar"].height, 300.);
    assert_eq!(up["note"].height, 440.);
    assert_eq!(up["drawing"].height, 560.);
    // It stops when every pane in the column is at its minimum; the other way grows only Files.
    let top = gb(&resize_group_edge(&layout, "drawing", Edge::Top, -10000.).unwrap());
    assert_eq!(top["calendar"].height, 140.);
    assert_eq!(top["files"].height, 140.);
    assert_eq!(top["drawing"].height, 720.);
    let down = gb(&resize_group_edge(&layout, "note", Edge::Bottom, 100.).unwrap());
    assert_eq!(down["calendar"].height, 500.);
    assert_eq!(down["files"].height, 240.);
    assert_eq!(down["drawing"].height, 260.);
}

#[test]
fn clamps_nested_edits_once_while_preserving_hidden_sibling_reservations() {
    let intent = toggle(&nested(), "a", false);
    let before = project(&intent);
    let requested = resize_group_edge(&before, "b", Edge::Right, -500.).unwrap();
    let edited = reconcile_sizing(&intent, &before, &requested);
    let current = gb(&project(&edited));
    assert_eq!(current["b"].x, 0.);
    assert!(close(current["b"].width, 580.));
    assert!(close(current["c"].width, 580.));
    assert!(close(current["d"].width, 620.));
    let restored = gb(&project(&toggle(&edited, "a", true)));
    assert!(close(restored["a"].width, 400.));
    assert!(close(restored["b"].x, 400.));
    assert!(close(restored["b"].width, 180.));
}

#[test]
fn preserves_the_opposite_edge_in_the_transposed_vertical_nested_layout() {
    let mut layout = nested();
    layout.grid.orientation = pane_layout::Orientation::Vertical;
    layout.grid.width = 800.;
    layout.grid.height = 1200.;
    let next = gb(&resize_group_edge(&layout, "b", Edge::Bottom, 100.).unwrap());
    assert_eq!(next["a"].height, 400.);
    assert_eq!(next["b"].y, 400.);
    assert_eq!(next["b"].height, 500.);
    assert_eq!(next["c"].height, 900.);
    assert_eq!(next["d"].height, 300.);
}

#[test]
fn does_not_lose_preferences_after_tab_metadata_changes() {
    let intent = toggle(&fixture(), "a", false);
    let before = project(&intent);
    let mut after = before.clone();
    let group = after.group_mut("b").unwrap();
    group.views.push("new".into());
    group.active_view = Some("new".into());
    let next = reconcile_sizing(&intent, &before, &after);
    assert_eq!(gb(&project(&toggle(&next, "a", true))), gb(&fixture()));
}

#[test]
fn keeps_finite_covered_rectangles_over_seeded_repeated_hide_resize_restore_sequences() {
    let mut seed: u32 = 12345;
    let mut random = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed as f64 / 2f64.powi(32)
    };
    let mut intent = fixture();
    for _ in 0..100 {
        let id = if random() < 0.5 { "a" } else { "c" };
        intent = toggle(&intent, id, false);
        let before = project(&intent);
        let edge = if id == "a" { Edge::Right } else { Edge::Left };
        let changed = resize_group_edge(&before, "b", edge, (random() - 0.5) * 80.).unwrap();
        intent = reconcile_sizing(&intent, &before, &changed);
        intent = toggle(&intent, id, true);
        let projected = project(&intent);
        let bounds = gb(&projected);
        let list = [bounds["a"], bounds["b"], bounds["c"]];
        assert!(close(list.iter().map(|b| b.width).sum(), 1400.));
        assert!(list.iter().all(|b| b.x.is_finite() && b.width >= 180. - 0.01));
        assert!(close(list[1].x, list[0].width));
        assert!(close(list[2].x, list[0].width + list[1].width));
    }
}

// tests/pane-sizing-drift.test.ts: Macklin's saved Electron workspace on
// 2026-10-02 (pane kinds and geometry only): the terminal below the notes
// was 299.5 px tall on screen while its remembered size was 463 px.

fn drift() -> (Layout, Layout, String) {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pane-sizing-drift.json")).unwrap();
    let layout = Layout::from_value_unchecked(&fixture["layout"]).unwrap();
    let intent = Layout::from_value_unchecked(&fixture["intent"]).unwrap();
    let terminal = layout.panels.iter().find(|(_, pane)| pane.kind == "terminal").unwrap().0.clone();
    let group = gb(&layout).keys().find(|id| id.contains(&terminal)).unwrap().clone();
    (layout, intent, group)
}
fn plan(layout: &Layout, from: &Layout, group: &str, delta: f64) -> Layout {
    project(&reconcile_sizing(from, layout, &resize_group_edge(layout, group, Edge::Top, delta).unwrap()))
}

#[test]
fn drift_reproduces_the_jump_without_aligning() {
    let (layout, intent, group) = drift();
    let before = gb(&layout)[&group].height;
    let after = gb(&plan(&layout, &intent, &group, -1.))[&group].height;
    assert!(after - before > 100.);
}

#[test]
fn drift_moves_the_terminal_with_the_pointer_once_aligned_keeping_other_panes() {
    let (layout, intent, group) = drift();
    let aligned = align_sizing(&intent, &layout);
    let before = gb(&layout);
    for delta in [-1., -10., -40.] {
        let after = gb(&plan(&layout, &aligned, &group, delta));
        assert!((after[&group].height - before[&group].height + delta).abs() < 0.5);
        // The right column doesn't move.
        let edge = before[&group].x + before[&group].width;
        for (id, rect) in &before {
            if rect.x > edge {
                assert_eq!(after[id], *rect);
            }
        }
    }
}

#[test]
fn drift_leaves_remembered_sizes_alone_when_they_agree_with_the_screen() {
    let (layout, intent, _) = drift();
    let agreeing = align_sizing(&intent, &layout);
    assert_eq!(align_sizing(&agreeing, &project_sizing(&agreeing, layout.grid.width, layout.grid.height)), agreeing);
}

#[test]
fn hidden_branches_survive_the_decoder() {
    let mut intent = nested();
    for id in ["a", "b"] {
        intent = toggle(&intent, id, false);
    }
    let shown = project(&intent);
    let NodeData::Branch(_) = &shown.grid.root.data else { panic!() };
    // The fixtures have no descriptors, so give each group one for the decoder.
    let mut with_panes = shown.clone();
    for id in ["a", "b", "c", "d"] {
        with_panes.panels.insert(id.into(), pane_layout::PaneDescriptor::new("test"));
    }
    let decoded = decode_layout(&encode_layout(&with_panes)).unwrap();
    assert_eq!(gb(&decoded), gb(&shown));
}
