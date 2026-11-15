//! `tests/pane-geometry.test.ts` and the move cases of `tests/tab-recency.test.ts`.

use pane_layout::geometry::{Bounds, Edge, Position, close_geometry, dock_right_tool, equalize, pane_bounds, plan_dock, resize_group_edge};
use pane_layout::layout::{Layout, NodeData, decode_layout, encode_layout};
use pane_layout::recency::TabRecency;
use pane_layout::sizing::{initial_sizing, project, reconcile_sizing};
use serde_json::{Value, json};

fn leaf(id: &str, size: f64, views: &[&str]) -> Value {
    json!({ "type": "leaf", "size": size, "data": { "id": id, "views": views, "activeView": views[0] } })
}
fn leaf1(id: &str, size: f64) -> Value {
    leaf(id, size, &[id])
}
fn layout(value: Value) -> Layout {
    Layout::from_value_unchecked(&value).unwrap()
}
fn panels(kinds: &[(&str, &str)]) -> Value {
    Value::Object(
        kinds
            .iter()
            .map(|(id, kind)| {
                (id.to_string(), json!({ "id": id, "contentComponent": "pane", "params": { "pane": { "kind": kind, "state": {} } } }))
            })
            .collect(),
    )
}
fn with_root(orientation: &str, data: Vec<Value>) -> Layout {
    layout(json!({ "panels": panels(&[("files", "test"), ("left", "test"), ("right", "test"), ("extra", "test")]),
        "grid": { "width": 1400, "height": 800, "orientation": orientation, "root": { "type": "branch", "size": 800, "data": data } }, "activeGroup": "left" }))
}
fn fixture() -> Layout {
    with_root("HORIZONTAL", vec![leaf("tools", 240., &["files", "extra"]), leaf1("left", 700.), leaf1("right", 460.)])
}
fn bounds(layout: &Layout, id: &str) -> Bounds {
    pane_bounds(layout, id).unwrap_or_else(|| panic!("no pane {id}"))
}
fn valid(layout: &Layout) -> bool {
    // The decoder needs readable descriptors; the fixtures' "test" kind is one.
    decode_layout(&encode_layout(layout)).is_some()
}
fn applied(before: &Layout, after: &Layout) -> Layout {
    project(&reconcile_sizing(&initial_sizing(before), before, after))
}
fn close(layout: &Layout, pane: &str) -> Layout {
    close_geometry(layout, pane, None, None)
}

#[test]
fn gives_a_merged_panes_space_to_its_destination_preserving_stacked_tools() {
    for orientation in ["HORIZONTAL", "VERTICAL"] {
        let before = with_root(
            orientation,
            vec![
                leaf1("left", 500.),
                leaf1("right", 500.),
                json!({ "type": "branch", "size": 400, "data": [leaf("tools", 400., &["files"]), leaf1("extra", 400.)] }),
            ],
        );
        let original = before.clone();
        let result = plan_dock(&before, "right", Some("right"), Some("left"), Position::Center, None).unwrap();
        for layout in [&result.layout, &applied(&before, &result.layout)] {
            for id in ["files", "extra"] {
                assert_eq!(pane_bounds(layout, id), pane_bounds(&before, id), "{orientation} {id}");
            }
            assert_eq!(bounds(layout, "left"), result.bounds);
            assert_eq!(bounds(layout, "right"), result.bounds);
        }
        let (got, want) = if orientation == "HORIZONTAL" {
            (result.bounds.width, bounds(&before, "left").width + bounds(&before, "right").width)
        } else {
            (result.bounds.height, bounds(&before, "left").height + bounds(&before, "right").height)
        };
        assert!((got - want).abs() < 1e-6);
        assert_eq!(before, original);
    }
}

#[test]
fn preserves_intervening_pane_sizes_when_merging() {
    for (source, target) in [("left", "right"), ("right", "left")] {
        let before =
            with_root("HORIZONTAL", vec![leaf1("left", 400.), leaf("tools", 300., &["files"]), leaf1("right", 400.), leaf1("extra", 300.)]);
        let result = plan_dock(&before, source, Some(source), Some(target), Position::Center, None).unwrap();
        assert_eq!(bounds(&result.layout, target).width, 800.);
        assert_eq!(bounds(&result.layout, "files").width, 300.);
        assert_eq!(bounds(&result.layout, "extra"), bounds(&before, "extra"));
        assert_eq!(bounds(&result.layout, target), result.bounds);
    }
}

#[test]
fn leaves_geometry_unchanged_when_the_source_still_has_another_tab() {
    let before = fixture();
    let result = plan_dock(&before, "tools", Some("extra"), Some("left"), Position::Center, None).unwrap();
    for id in ["files", "left", "right"] {
        assert_eq!(bounds(&result.layout, id), bounds(&before, id));
    }
}

#[test]
fn grows_a_nested_destination_without_rescaling_its_parallel_siblings() {
    let before = with_root(
        "HORIZONTAL",
        vec![
            json!({ "type": "branch", "size": 900, "data": [
            { "type": "branch", "size": 400, "data": [leaf1("left", 500.), leaf("tools", 400., &["files"])] },
            leaf1("extra", 400.),
        ] }),
            leaf1("right", 500.),
        ],
    );
    let result = plan_dock(&before, "right", None, Some("left"), Position::Center, None).unwrap();
    assert_eq!(bounds(&result.layout, "left"), Bounds::new(0., 0., 1000., 400.));
    assert_eq!(bounds(&result.layout, "files"), Bounds::new(1000., 0., 400., 400.));
    assert_eq!(bounds(&result.layout, "extra"), Bounds::new(0., 400., 1400., 400.));
    let applied = applied(&before, &result.layout);
    assert_eq!(bounds(&applied, "left"), result.bounds);
    assert_eq!(bounds(&applied, "files"), bounds(&result.layout, "files"));
}

#[test]
fn rejects_every_self_edge_of_a_sole_tab_and_whole_group_self_drops() {
    let positions = [
        Position::Edge(Edge::Left),
        Position::Edge(Edge::Right),
        Position::Edge(Edge::Top),
        Position::Edge(Edge::Bottom),
        Position::Center,
    ];
    for position in positions {
        assert!(plan_dock(&fixture(), "right", Some("right"), Some("right"), position, None).is_none());
        assert!(plan_dock(&fixture(), "tools", None, Some("tools"), position, None).is_none());
    }
}

#[test]
fn preserves_custom_widths_when_a_neighboring_pane_closes() {
    let before = fixture();
    let after = close(&before, "left");
    assert_eq!(bounds(&after, "files"), bounds(&before, "files"));
    assert_eq!(bounds(&after, "right"), Bounds::new(240., 0., 1160., 800.));
    assert!(before.panels.contains_key("left"));
    assert!(!after.panels.contains_key("left"));
}

#[test]
fn projects_source_collapse_before_a_cross_axis_drop_and_round_trips_valid_layout_data() {
    let plan = plan_dock(&fixture(), "right", Some("right"), Some("left"), Position::Edge(Edge::Top), None).unwrap();
    assert_eq!(plan.bounds, Bounds::new(240., 0., 1160., 400.));
    assert_eq!(bounds(&plan.layout, "right"), plan.bounds);
    assert_eq!(bounds(&plan.layout, "files").width, 240.);
    assert!(valid(&plan.layout));
    assert_eq!(bounds(&close(&plan.layout, "right"), "files").width, 240.);
}

#[test]
fn does_not_split_a_narrow_pane_or_show_no_op_neighboring_reorders() {
    assert!(plan_dock(&fixture(), "tools", Some("extra"), Some("tools"), Position::Edge(Edge::Left), None).is_none());
    assert!(plan_dock(&fixture(), "right", Some("right"), Some("left"), Position::Edge(Edge::Right), None).is_none());
}

#[test]
fn merges_at_the_indicated_tab_index_and_preserves_unrelated_widths() {
    let result = plan_dock(&fixture(), "right", Some("right"), Some("left"), Position::Center, Some(0)).unwrap();
    assert_eq!(bounds(&result.layout, "files").width, 240.);
    assert_eq!(bounds(&result.layout, "right"), bounds(&result.layout, "left"));
    assert_eq!(result.layout.group("left").unwrap().views, ["right", "left"]);
}

#[test]
fn keeps_every_view_through_repeated_nested_moves_and_closes() {
    let mut layout = fixture();
    for i in 0..20 {
        let side = if i % 2 == 1 { Edge::Bottom } else { Edge::Top };
        if let Some(next) = plan_dock(&layout, "right", Some("right"), Some("left"), Position::Edge(side), None) {
            layout = next.layout;
        }
        assert!(valid(&layout));
        assert_eq!(bounds(&layout, "files").width, 240.);
        assert_eq!(layout.panels.len(), 4);
    }
    for id in ["left", "right", "extra", "files"] {
        layout = close(&layout, id);
    }
    assert!(layout.panels.is_empty());
    // The decoder accepts an empty workspace.
    assert!(decode_layout(&encode_layout(&layout)).is_some());
}

#[test]
fn right_sidebar_preserves_the_file_sidebar_and_allocates_from_adjacent_content() {
    let before = fixture();
    let after = dock_right_tool(&before, "extra", 300.).unwrap();
    assert_eq!(bounds(&after, "files").width, 240.);
    assert_eq!(bounds(&after, "extra"), Bounds::new(1100., 0., 300., 800.));
    assert_eq!(bounds(&after, "right").width, 180.);
    assert_eq!(bounds(&after, "left").width, 680.);
    assert!(valid(&after));
    assert_eq!(bounds(&close(&after, "extra"), "files").width, 240.);
    assert_eq!(bounds(&before, "files").width, 240.);
}

#[test]
fn right_sidebar_preserves_vertical_splits_and_refuses_when_minimum_sizes_cannot_fit() {
    let split = plan_dock(&fixture(), "right", Some("right"), Some("left"), Position::Edge(Edge::Bottom), None).unwrap();
    let after = dock_right_tool(&split.layout, "extra", 300.).unwrap();
    assert_eq!(bounds(&after, "left"), Bounds::new(240., 0., 860., 400.));
    assert_eq!(bounds(&after, "right"), Bounds::new(240., 400., 860., 400.));
    let mut narrow = fixture();
    narrow.grid.width = 600.;
    assert!(dock_right_tool(&narrow, "extra", 300.).is_none());
}

fn collapsed() -> Layout {
    let mut hidden = leaf1("right", 300.);
    hidden["visible"] = json!(false);
    with_root("HORIZONTAL", vec![leaf("tools", 240., &["files", "extra"]), leaf1("left", 1160.), hidden])
}
fn has_hidden_300(layout: &Layout) -> bool {
    layout.grid.root.children().iter().any(|child| !child.visible && child.size == Some(300.))
}

#[test]
fn collapsed_sidebar_retains_visibility_and_cached_width_through_decoding_and_closing_notes() {
    let layout = decode_layout(&encode_layout(&collapsed())).unwrap();
    assert_eq!(bounds(&layout, "left").width, 1160.);
    assert_eq!(bounds(&layout, "right").width, 0.);
    let closed = close(&layout, "left");
    assert_eq!(bounds(&closed, "files").width, 1400.);
    assert!(has_hidden_300(&closed));
}

#[test]
fn collapsed_sidebar_stays_hidden_while_docking_visible_panes() {
    let result = plan_dock(&collapsed(), "tools", Some("extra"), Some("left"), Position::Edge(Edge::Bottom), None).unwrap();
    assert_eq!(bounds(&result.layout, "files").width, 240.);
    assert_eq!(bounds(&result.layout, "right").width, 0.);
    assert!(has_hidden_300(&result.layout));
    assert!(valid(&result.layout));
}

#[test]
fn edge_resizing_moves_only_the_requested_boundary_and_its_immediate_neighbor() {
    let before = fixture();
    let left = resize_group_edge(&before, "left", Edge::Left, 40.).unwrap();
    assert_eq!(bounds(&left, "files"), Bounds::new(0., 0., 280., 800.));
    assert_eq!(bounds(&left, "left"), Bounds::new(280., 0., 660., 800.));
    assert_eq!(bounds(&left, "right"), bounds(&before, "right"));
    let right = resize_group_edge(&before, "left", Edge::Right, 40.).unwrap();
    assert_eq!(bounds(&right, "files"), bounds(&before, "files"));
    assert_eq!(bounds(&right, "left"), Bounds::new(240., 0., 740., 800.));
    assert_eq!(bounds(&right, "right"), Bounds::new(980., 0., 420., 800.));
    assert_eq!(bounds(&before, "left").width, 700.);
}

#[test]
fn edge_resizing_top_and_bottom_in_a_nested_split_clamps_minimum_sizes() {
    let before = plan_dock(&fixture(), "right", Some("right"), Some("left"), Position::Edge(Edge::Bottom), None).unwrap().layout;
    let top = resize_group_edge(&before, "right", Edge::Top, -50.).unwrap();
    assert_eq!(bounds(&top, "left"), Bounds::new(240., 0., 1160., 350.));
    assert_eq!(bounds(&top, "right"), Bounds::new(240., 350., 1160., 450.));
    assert_eq!(bounds(&top, "files"), bounds(&before, "files"));
    let bottom = resize_group_edge(&before, "left", Edge::Bottom, 10000.).unwrap();
    assert_eq!(bounds(&bottom, "left").height, 660.);
    assert_eq!(bounds(&bottom, "right").height, 140.);
    assert!(resize_group_edge(&before, "right", Edge::Bottom, 50.).is_none());
    assert!(resize_group_edge(&before, "tools", Edge::Left, 50.).is_none());
}

#[test]
fn edge_resizing_skips_hidden_neighbors_and_retains_their_saved_dimensions() {
    let mut hidden = leaf1("hidden", 300.);
    hidden["visible"] = json!(false);
    let before = with_root("HORIZONTAL", vec![leaf("tools", 240., &["files", "extra"]), hidden, leaf1("left", 700.), leaf1("right", 460.)]);
    let after = resize_group_edge(&before, "left", Edge::Left, -10000.).unwrap();
    assert_eq!(bounds(&after, "files").width, 180.);
    assert!(has_hidden_300(&after));
}

#[test]
fn closing_an_active_tab_honors_a_surviving_preferred_tab_otherwise_its_left_neighbor() {
    let mut before = with_root("HORIZONTAL", vec![leaf("tabs", 1400., &["files", "left", "right", "extra"])]);
    before.group_mut("tabs").unwrap().active_view = Some("right".into());
    before.active_group = Some("tabs".into());
    let selected = |layout: &Layout| layout.group("tabs").unwrap().active_view.clone().unwrap();
    assert_eq!(selected(&close_geometry(&before, "right", Some("files"), None)), "files");
    assert_eq!(selected(&close_geometry(&before, "right", Some("missing"), None)), "left");
    assert_eq!(selected(&close_geometry(&before, "left", Some("extra"), None)), "right");
}

fn split_layout(data: Vec<Value>) -> Layout {
    let kinds = [
        ("files", "files"),
        ("outline", "outline"),
        ("calendar", "calendar"),
        ("reader", "epub"),
        ("note", "note"),
        ("other", "note"),
        ("third", "note"),
    ];
    layout(json!({ "panels": panels(&kinds), "grid": { "width": 1540, "height": 800, "orientation": "HORIZONTAL",
        "root": { "type": "branch", "size": 800, "data": data } }, "activeGroup": "note" }))
}

#[test]
fn closing_a_split_returns_space_to_the_document_area_instead_of_a_sidebar_on_the_right() {
    let before = split_layout(vec![leaf1("files", 240.), leaf1("reader", 700.), leaf1("note", 300.), leaf1("outline", 300.)]);
    let after = close(&before, "note");
    assert_eq!(bounds(&after, "reader"), Bounds::new(240., 0., 1000., 800.));
    assert_eq!(bounds(&after, "outline"), Bounds::new(1240., 0., 300., 800.));
    assert_eq!(bounds(&after, "files").width, 240.);
}

#[test]
fn closing_a_split_gives_the_space_back_to_the_group_it_was_split_from() {
    let before = split_layout(vec![leaf1("files", 240.), leaf1("reader", 500.), leaf1("note", 400.), leaf1("other", 400.)]);
    assert_eq!(bounds(&close_geometry(&before, "note", None, Some("reader")), "reader").width, 900.);
    assert_eq!(bounds(&close_geometry(&before, "note", None, Some("reader")), "other").width, 400.);
    // Without a known origin the nearest document neighbour still wins over tools.
    assert_eq!(bounds(&close(&before, "note"), "other").width, 800.);
}

#[test]
fn closing_a_split_never_treats_a_sidebar_as_the_origin_while_a_document_neighbour_exists() {
    let before = split_layout(vec![leaf1("files", 240.), leaf1("note", 600.), leaf1("other", 700.)]);
    let after = close_geometry(&before, "note", None, Some("files"));
    assert_eq!(bounds(&after, "files").width, 240.);
    assert_eq!(bounds(&after, "other").width, 1300.);
}

#[test]
fn closing_a_split_falls_back_to_a_tool_neighbour_only_when_nothing_else_can_take_the_space() {
    let before = split_layout(vec![leaf1("files", 240.), leaf1("note", 1000.), leaf1("outline", 300.)]);
    let after = close(&before, "note");
    assert_eq!(bounds(&after, "outline").width, 1300.);
    assert_eq!(bounds(&after, "files").width, 240.);
}

#[test]
fn closing_a_split_grows_a_stacked_origin_column_as_a_whole() {
    let column = json!({ "type": "branch", "size": 700, "data": [leaf1("reader", 500.), leaf1("calendar", 300.)] });
    let before = split_layout(vec![leaf1("files", 240.), column, leaf1("note", 300.), leaf1("outline", 300.)]);
    let after = close_geometry(&before, "note", None, Some("reader"));
    assert_eq!(bounds(&after, "reader"), Bounds::new(240., 0., 1000., 500.));
    assert_eq!(bounds(&after, "calendar"), Bounds::new(240., 500., 1000., 300.));
    assert_eq!(bounds(&after, "outline").width, 300.);
}

// tests/tab-recency.test.ts

fn recency_layout() -> Layout {
    layout(json!({ "activeGroup": "source", "panels": panels(&[("A", "x"), ("B", "x"), ("C", "x"), ("D", "x"), ("X", "x")]),
        "grid": { "width": 1600, "height": 900, "orientation": "HORIZONTAL", "root": { "type": "branch", "data": [
            { "type": "leaf", "size": 1000, "data": { "id": "source", "views": ["A", "B", "C", "D"], "activeView": "D" } },
            { "type": "leaf", "size": 600, "data": { "id": "target", "views": ["X"], "activeView": "X" } },
        ] } } }))
}
fn source_selection(layout: &Layout) -> String {
    layout.group("source").unwrap().active_view.clone().unwrap()
}
fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn recency_chooses_the_latest_surviving_sibling() {
    let mut history = TabRecency::default();
    for id in ["A", "B", "C", "B", "D", "other-pane"] {
        history.viewed(id);
    }
    assert_eq!(history.successor("D", &ids(&["A", "B", "C", "D"])).as_deref(), Some("B"));
    history.remove("B");
    assert_eq!(history.successor("D", &ids(&["A", "C", "D"])).as_deref(), Some("C"));
    assert_eq!(history.successor("C", &ids(&["C", "A"])).as_deref(), Some("A"));
}

#[test]
fn recency_falls_back_to_the_immediate_left_then_right() {
    let mut history = TabRecency::default();
    history.viewed("C");
    assert_eq!(history.successor("C", &ids(&["A", "B", "C", "D"])).as_deref(), Some("B"));
    assert_eq!(history.successor("C", &ids(&["C", "D"])).as_deref(), Some("D"));
    assert_eq!(history.successor("C", &ids(&["C"])), None);
}

#[test]
fn recency_uses_closing_policy_for_active_tab_moves_preserving_destination_focus() {
    for position in [Position::Center, Position::Edge(Edge::Bottom)] {
        let mut history = TabRecency::default();
        for id in ["A", "B", "C", "B", "D", "X"] {
            history.viewed(id);
        }
        let before = recency_layout();
        let mut moved = plan_dock(&before, "source", Some("D"), Some("target"), position, None).unwrap();
        let mut closed = close(&before, "D");
        let destination = moved.layout.active_group.clone();
        assert_eq!(history.select_departures(&before, &mut moved.layout), ["B"]);
        history.select_departures(&before, &mut closed);
        assert_eq!(source_selection(&moved.layout), source_selection(&closed));
        assert_eq!(moved.layout.active_group, destination);
        assert_eq!(source_selection(&before), "D");
        assert!(history.rank("D") > 0);
    }
}

#[test]
fn recency_uses_the_left_neighbor_when_moving_an_active_tab_with_no_viewed_siblings() {
    let mut history = TabRecency::default();
    history.viewed("D");
    let before = recency_layout();
    let mut moved = plan_dock(&before, "source", Some("D"), Some("target"), Position::Center, None).unwrap();
    history.select_departures(&before, &mut moved.layout);
    assert_eq!(source_selection(&moved.layout), "C");
}

#[test]
fn recency_does_not_replace_selection_for_an_inactive_departure_or_unchanged_membership() {
    let mut history = TabRecency::default();
    history.viewed("B");
    let before = recency_layout();
    let mut moved = plan_dock(&before, "source", Some("A"), Some("target"), Position::Center, None).unwrap();
    assert!(history.select_departures(&before, &mut moved.layout).is_empty());
    assert_eq!(source_selection(&moved.layout), "D");
    let mut reordered = recency_layout();
    assert!(history.select_departures(&before, &mut reordered).is_empty());
    assert_eq!(source_selection(&reordered), "D");
}

#[test]
fn an_empty_workspace_is_a_branch_without_children() {
    let layout = close(&close(&close(&close(&fixture(), "files"), "extra"), "left"), "right");
    assert!(matches!(&layout.grid.root.data, NodeData::Branch(children) if children.is_empty()));
    assert_eq!(layout.active_group, None);
}

#[test]
fn every_divider_resizes_through_its_leading_pane() {
    let nested = plan_dock(&fixture(), "right", Some("right"), Some("left"), Position::Edge(Edge::Bottom), None).unwrap().layout;
    for layout in [fixture(), nested] {
        let dividers = pane_layout::geometry::dividers(&layout);
        assert!(!dividers.is_empty());
        for divider in &dividers {
            assert!(resize_group_edge(&layout, &divider.group, divider.edge, 0.).is_some(), "{divider:?}");
            let rect = bounds(&layout, layout.group(&divider.group).unwrap().views[0].as_str());
            let start = if divider.vertical { rect.x } else { rect.y };
            assert_eq!(start, divider.at);
        }
    }
    // Files | left | right: two vertical dividers, full height.
    let flat = pane_layout::geometry::dividers(&fixture());
    assert_eq!(flat.iter().map(|d| (d.vertical, d.at, d.from, d.to)).collect::<Vec<_>>(), [(true, 240., 0., 800.), (true, 940., 0., 800.)]);
}

#[test]
fn equalize_shares_every_split_equally() {
    let before = with_root(
        "HORIZONTAL",
        vec![
            leaf("tools", 240., &["files"]),
            leaf1("left", 760.),
            json!({ "type": "branch", "size": 400, "data": [leaf1("right", 600.), leaf1("extra", 200.)] }),
        ],
    );
    let after = applied(&before, &equalize(&before));
    let (files, left, right, extra) = (bounds(&after, "files"), bounds(&after, "left"), bounds(&after, "right"), bounds(&after, "extra"));
    assert!((files.width - left.width).abs() < 2. && (left.width - right.width).abs() < 2., "{files:?} {left:?} {right:?}");
    assert!((right.height - extra.height).abs() < 2., "{right:?} {extra:?}");
    assert!(valid(&after));
    // Equal already: unchanged.
    assert_eq!(equalize(&equalize(&before)), equalize(&before));
}
