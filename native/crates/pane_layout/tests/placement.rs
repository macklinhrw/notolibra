//! `tests/pane-placement.test.ts`.

use pane_layout::geometry::{Bounds, Edge, group_rects, neighbor_group, pane_bounds, plan_edge, plan_step, plan_swap};
use pane_layout::layout::{Layout, decode_layout, encode_layout};
use pane_layout::placement::{Drag, Placement, placement_at, placement_label, plan_placement};
use serde_json::{Value, json};

fn leaf(id: &str, size: f64, views: &[&str]) -> Value {
    json!({ "type": "leaf", "size": size, "data": { "id": id, "views": views, "activeView": views[0] } })
}
fn leaf1(id: &str, size: f64) -> Value {
    leaf(id, size, &[id])
}
fn branch(size: f64, data: Vec<Value>) -> Value {
    json!({ "type": "branch", "size": size, "data": data })
}
/// Files 240 | Reader 700 | [Note / Calendar] 460, 1400×800.
fn layout() -> Layout {
    let panels: serde_json::Map<String, Value> = ["files", "search", "reader", "note", "calendar"]
        .iter()
        .map(|id| (id.to_string(), json!({ "id": id, "contentComponent": "pane", "params": { "pane": { "kind": "test", "state": {} } } })))
        .collect();
    Layout::from_value_unchecked(&json!({ "panels": panels, "grid": { "width": 1400, "height": 800, "orientation": "HORIZONTAL",
        "root": branch(800., vec![leaf("tools", 240., &["files", "search"]), leaf1("reader", 700.), branch(460., vec![leaf1("note", 500.), leaf1("calendar", 300.)])]) },
        "activeGroup": "reader" }))
    .unwrap()
}
const AREA: Bounds = Bounds::new(0., 0., 1400., 800.);
fn pane() -> Drag {
    Drag { group: "tools".into(), panel: None }
}
fn tab() -> Drag {
    Drag { group: "tools".into(), panel: Some("search".into()) }
}
fn at(x: f64, y: f64, drag: &Drag) -> Option<Placement> {
    placement_at(&group_rects(&layout()), AREA, x, y, drag)
}
fn beside(group: &str, side: Edge) -> Option<Placement> {
    Some(Placement::Beside { group: group.into(), side })
}
fn bounds(layout: &Layout, id: &str) -> Bounds {
    pane_bounds(layout, id).unwrap()
}

#[test]
fn uses_triangles_so_most_of_a_pane_places_beside_it() {
    // Reader: x 240–940, y 0–800, centre (590, 400).
    assert_eq!(at(900., 400., &pane()), beside("reader", Edge::Right));
    assert_eq!(at(760., 120., &pane()), beside("reader", Edge::Top));
    assert_eq!(at(780., 400., &pane()), beside("reader", Edge::Right));
    assert_eq!(at(590., 760., &pane()), beside("reader", Edge::Bottom));
    assert_eq!(at(300., 700., &pane()), beside("reader", Edge::Left));
}

#[test]
fn swaps_a_dragged_pane_in_the_centre_and_takes_a_dragged_tab() {
    assert_eq!(at(590., 400., &pane()), Some(Placement::Swap { group: "reader".into() }));
    assert_eq!(at(590., 400., &tab()), Some(Placement::Combine { group: "reader".into(), index: None }));
}

#[test]
fn never_targets_the_dragged_pane_itself_but_a_tab_can_split_out_of_it() {
    assert_eq!(at(120., 400., &pane()), None);
    assert_eq!(at(200., 400., &pane()), None);
    assert_eq!(at(120., 400., &tab()), None);
    assert_eq!(at(220., 400., &tab()), beside("tools", Edge::Right));
}

#[test]
fn reserves_bands_along_the_workspace_edges() {
    let reader = Drag { group: "reader".into(), panel: None };
    assert_eq!(at(1390., 400., &reader), Some(Placement::Edge { side: Edge::Right }));
    assert_eq!(at(600., 795., &reader), Some(Placement::Edge { side: Edge::Bottom }));
    assert_eq!(at(1500., 400., &reader), None);
}

#[test]
fn labels_every_result() {
    let title = |id: &str| {
        let mut chars = id.chars();
        chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
    };
    assert_eq!(placement_label(&Placement::Beside { group: "reader".into(), side: Edge::Right }, title), "Right of Reader");
    assert_eq!(placement_label(&Placement::Swap { group: "note".into() }, title), "Swap with Note");
    assert_eq!(placement_label(&Placement::Combine { group: "note".into(), index: None }, title), "Add to Note");
    assert_eq!(placement_label(&Placement::Edge { side: Edge::Left }, title), "Full height at left edge");
}

#[test]
fn swap_exchanges_two_panes_each_taking_the_other_slot() {
    let before = layout();
    let plan = plan_swap(&before, "tools", "reader").unwrap();
    assert_eq!(bounds(&plan.layout, "files"), bounds(&before, "reader"));
    assert_eq!(bounds(&plan.layout, "reader"), bounds(&before, "files"));
    assert_eq!(plan.bounds, bounds(&before, "reader"));
    assert_eq!(plan.displaced, Some(bounds(&before, "files")));
    assert_eq!(bounds(&plan.layout, "calendar"), bounds(&before, "calendar"));
    assert_eq!(plan.layout.group("tools").unwrap().views, ["files", "search"]);
    assert!(decode_layout(&encode_layout(&plan.layout)).is_some());
}

#[test]
fn swaps_across_nesting_levels_and_refuses_self_or_hidden_panes() {
    let plan = plan_swap(&layout(), "reader", "calendar").unwrap();
    assert_eq!(bounds(&plan.layout, "reader"), Bounds::new(940., 500., 460., 300.));
    assert!(plan_swap(&layout(), "reader", "reader").is_none());
    let mut hidden = layout();
    if let pane_layout::NodeData::Branch(children) = &mut hidden.grid.root.data {
        children[0].visible = false;
    }
    assert!(plan_swap(&hidden, "tools", "reader").is_none());
}

#[test]
fn finds_the_pane_sharing_the_longest_edge_on_each_side() {
    assert_eq!(neighbor_group(&layout(), "reader", Edge::Right).as_deref(), Some("note"));
    assert_eq!(neighbor_group(&layout(), "reader", Edge::Left).as_deref(), Some("tools"));
    assert_eq!(neighbor_group(&layout(), "calendar", Edge::Top).as_deref(), Some("note"));
    assert_eq!(neighbor_group(&layout(), "calendar", Edge::Left).as_deref(), Some("reader"));
    assert_eq!(neighbor_group(&layout(), "tools", Edge::Left), None);
}

#[test]
fn moves_a_pane_to_a_full_height_edge_keeping_its_width_and_other_widths() {
    let plan = plan_edge(&layout(), "tools", None, Edge::Right).unwrap();
    assert_eq!(bounds(&plan.layout, "files"), Bounds::new(1160., 0., 240., 800.));
    // The closing gap and the new column come from the content nearest that edge.
    assert!((bounds(&plan.layout, "reader").width - 940.).abs() < 0.5);
    assert!((bounds(&plan.layout, "note").width - 220.).abs() < 0.5);
    assert!(plan_edge(&plan.layout, "tools", None, Edge::Right).is_none());
}

#[test]
fn spans_a_whole_edge_even_from_inside_a_nested_column() {
    let plan = plan_edge(&layout(), "calendar", None, Edge::Bottom).unwrap();
    assert_eq!(bounds(&plan.layout, "calendar"), Bounds::new(0., 500., 1400., 300.));
    assert_eq!(bounds(&plan.layout, "files").width, 240.);
}

#[test]
fn plans_every_kind_through_one_entry_point() {
    let tools = Drag { group: "tools".into(), panel: None };
    assert!(plan_placement(&layout(), &tools, &Placement::Beside { group: "reader".into(), side: Edge::Right }).is_some());
    assert!(plan_placement(&layout(), &tab(), &Placement::Combine { group: "reader".into(), index: None }).is_some());
    assert!(plan_placement(&layout(), &tab(), &Placement::Swap { group: "reader".into() }).is_none());
    let reader = Drag { group: "reader".into(), panel: None };
    assert!(plan_placement(&layout(), &reader, &Placement::Edge { side: Edge::Left }).is_some());
}

#[test]
fn step_reorders_siblings_in_a_row_keeping_both_sizes() {
    let plan = plan_step(&layout(), "reader", Edge::Left).unwrap();
    assert_eq!(bounds(&plan.layout, "reader"), Bounds::new(0., 0., 700., 800.));
    assert_eq!(bounds(&plan.layout, "files"), Bounds::new(700., 0., 240., 800.));
    // Stepping right past a column keeps the column's width.
    let right = plan_step(&layout(), "reader", Edge::Right).unwrap();
    assert_eq!(bounds(&right.layout, "reader"), Bounds::new(700., 0., 700., 800.));
    assert_eq!(bounds(&right.layout, "note").width, 460.);
    assert!(plan_step(&layout(), "tools", Edge::Left).is_none());
    // Inside a column, up and down step among its rows; left and right need the next level.
    assert_eq!(bounds(&plan_step(&layout(), "calendar", Edge::Top).unwrap().layout, "calendar").y, 0.);
    assert!(plan_step(&layout(), "calendar", Edge::Left).is_none());
}

#[test]
fn reorders_within_a_strip_and_refuses_unchanged_positions() {
    let drag = Drag { group: "tools".into(), panel: Some("files".into()) };
    // "files" is first: dropping it before or after itself changes nothing.
    assert!(plan_placement(&layout(), &drag, &Placement::Combine { group: "tools".into(), index: Some(0) }).is_none());
    assert!(plan_placement(&layout(), &drag, &Placement::Combine { group: "tools".into(), index: Some(1) }).is_none());
    let plan = plan_placement(&layout(), &drag, &Placement::Combine { group: "tools".into(), index: Some(2) }).unwrap();
    assert_eq!(plan.layout.group("tools").unwrap().views, ["search", "files"]);
}
