//! Ports of tests/drawings.test.ts: geometry, history, the editor, shape links and clicks on
//! Markdown text. Text is measured with the real fonts here, so cases assert behaviour rather
//! than the TypeScript's pixel values.

use canvas_core::geom::{Point, Rect};
use drawing::editor::{Align, Axis, Camera, Editor, KeyInput, PointerInput, Request, StylePatch, Tool};
use drawing::geometry::{brush_hits, eraser_hits, geometry_bounds, hit_shape, resize_shape, rotate_shape, scale_local, visual_bounds};
use drawing::layout::{family, font_pixels, measure_text_shape};
use drawing::model::{Arrowhead, DrawColor, DrawDash, DrawFill, DrawFont, DrawSize, GeoKind, PageRecord, Shape, ShapeKind, TextAlign};
use drawing::store::DrawingStore;
use std::f64::consts::PI;

fn base(id: &str, index: &str, x: f64, y: f64, kind: ShapeKind) -> Shape {
    Shape {
        id: id.into(),
        index: index.into(),
        x,
        y,
        rotation: 0.0,
        opacity: 1.0,
        color: DrawColor::Black,
        size: DrawSize::M,
        fill: DrawFill::None,
        dash: DrawDash::Draw,
        locked: false,
        groups: vec![],
        frame: None,
        page: None,
        link: None,
        kind,
    }
}
fn geo(id: &str, index: &str, x: f64, y: f64, w: f64, h: f64) -> Shape {
    base(
        id,
        index,
        x,
        y,
        ShapeKind::Geo {
            geo: GeoKind::Rectangle,
            w,
            h,
            label: String::new(),
            font: DrawFont::Draw,
            align: TextAlign::Middle,
            vertical_align: TextAlign::Middle,
        },
    )
}
fn labelled(shape: Shape, text: &str) -> Shape {
    let mut shape = shape;
    if let ShapeKind::Geo { label, .. } = &mut shape.kind {
        *label = text.into();
    }
    shape
}
fn ink() -> Shape {
    base(
        "ink",
        "a1",
        10.0,
        10.0,
        ShapeKind::Draw { points: vec![0.0, 0.0, 0.5, 50.0, 0.0, 0.5, 100.0, 20.0, 0.5], pen: false, closed: false },
    )
}
fn text_shape(id: &str, text: &str) -> Shape {
    let (w, h) = measure_text_shape(text, family(DrawFont::Sans), font_pixels(DrawSize::M, 1.0), None);
    base(
        id,
        "a0",
        100.0,
        100.0,
        ShapeKind::Text { text: text.into(), w, h, font: DrawFont::Sans, align: TextAlign::Start, auto_size: true, scale: 1.0 },
    )
}
fn p(x: f64, y: f64) -> Point {
    Point::new(x, y)
}
fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

// ── Geometry ─────────────────────────────────────────────────────────

#[test]
fn hits_hollow_shapes_near_strokes_filled_shapes_inside_and_labels() {
    let hollow = geo("r", "a0", 0.0, 0.0, 100.0, 50.0);
    assert!(hit_shape(&hollow, p(50.0, 1.0), 2.0));
    assert!(!hit_shape(&hollow, p(50.0, 25.0), 2.0));
    assert!(hit_shape(&Shape { fill: DrawFill::Solid, ..hollow.clone() }, p(50.0, 25.0), 2.0));
    assert!(hit_shape(&labelled(geo("r", "a0", 0.0, 0.0, 200.0, 100.0), "Hi"), p(100.0, 50.0), 2.0));
    assert!(hit_shape(&ink(), p(35.0, 11.0), 2.0));
    assert!(!hit_shape(&ink(), p(35.0, 40.0), 2.0));
}

#[test]
fn accounts_for_rotation_in_hit_tests_and_bounds() {
    let tall = Shape { fill: DrawFill::Solid, rotation: PI / 2.0, ..geo("t", "a0", 0.0, 0.0, 100.0, 10.0) };
    assert!(hit_shape(&tall, p(-5.0, 50.0), 1.0));
    assert!(!hit_shape(&tall, p(50.0, 5.0), 1.0));
    let bounds = geometry_bounds(&tall);
    assert!(close(bounds.w, 10.0) && close(bounds.h, 100.0));
}

#[test]
fn selects_by_enclosure_or_crossing_and_erases_along_a_swept_segment() {
    let ink = ink();
    assert!(brush_hits(&ink, Rect::new(0.0, 0.0, 200.0, 200.0)));
    assert!(brush_hits(&ink, Rect::new(55.0, 0.0, 5.0, 40.0)));
    assert!(!brush_hits(&ink, Rect::new(0.0, 60.0, 200.0, 20.0)));
    assert!(eraser_hits(&ink, p(30.0, -20.0), p(30.0, 60.0), 2.0));
    assert!(!eraser_hits(&ink, p(300.0, -20.0), p(300.0, 60.0), 2.0));
}

#[test]
fn resizes_by_baking_scale_into_geometry_including_flips_and_rotated_shapes() {
    let ink = ink();
    let from = geometry_bounds(&ink);
    let scaled = resize_shape(&ink, from, Rect::new(from.x, from.y, from.w * 2.0, from.h * 2.0), None);
    assert_eq!(geometry_bounds(&scaled), Rect::new(10.0, 10.0, 200.0, 40.0));
    let flipped =
        resize_shape(&geo("r", "a0", 0.0, 0.0, 100.0, 50.0), Rect::new(0.0, 0.0, 100.0, 50.0), Rect::new(100.0, 0.0, -100.0, 50.0), None);
    assert_eq!(geometry_bounds(&flipped), Rect::new(0.0, 0.0, 100.0, 50.0));
    let stretched = scale_local(&Shape { rotation: 0.3, ..geo("r", "a0", 0.0, 0.0, 100.0, 50.0) }, 2.0, 1.0, Point::default(), None);
    assert!(matches!(stretched.kind, ShapeKind::Geo { w: 200.0, h: 50.0, .. }) && stretched.rotation == 0.3);
    let turned = rotate_shape(&geo("r", "a0", 0.0, 0.0, 100.0, 50.0), p(50.0, 25.0), PI);
    assert!(close(turned.x, 100.0) && close(turned.y, 50.0));
    assert!(visual_bounds(&ink).w > geometry_bounds(&ink).w);
}

#[test]
fn caches_bounds_of_stored_shapes_without_confusing_replacements() {
    let mut store = DrawingStore::new();
    store.put([ink()]);
    let first = geometry_bounds(store.get("ink").unwrap());
    assert_eq!(first, geometry_bounds(store.get("ink").unwrap()));
    let mut moved = ink();
    moved.x += 40.0;
    store.put([moved]);
    assert_eq!(geometry_bounds(store.get("ink").unwrap()).x, first.x + 40.0);
    assert_eq!(visual_bounds(store.get("ink").unwrap()), visual_bounds(&store.get("ink").unwrap().clone()));
}

#[test]
fn measures_headerless_files_for_their_summary() {
    let measure = drawing::geometry::summary_measure();
    let shape = geo("r", "a0", 0.0, 0.0, 100.0, 50.0);
    assert_eq!((measure.geometry_bounds)(&shape), [0.0, 0.0, 100.0, 50.0]);
    assert!((measure.visual_bounds)(&shape)[2] > 100.0);
}

// ── History ──────────────────────────────────────────────────────────

#[test]
fn undoes_a_gesture_as_one_step_and_discards_cancelled_gestures() {
    let at = |x: f64| geo("a", "a0", x, 0.0, 100.0, 50.0);
    let mut store = DrawingStore::new();
    store.begin();
    store.put([at(0.0)]);
    store.put([at(5.0)]);
    store.put([at(9.0)]);
    store.end();
    store.put([geo("b", "a1", 0.0, 0.0, 100.0, 50.0)]);
    assert_eq!(store.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    store.undo();
    assert!(!store.has("b"));
    store.undo();
    assert!(!store.has("a"));
    store.redo();
    assert_eq!(store.get("a").unwrap().x, 9.0);
    store.begin();
    store.put([at(50.0)]);
    store.cancel();
    assert_eq!(store.get("a").unwrap().x, 9.0);
    store.load([geo("c", "a0", 0.0, 0.0, 1.0, 1.0)], [PageRecord::default_page()]);
    assert!(!store.can_undo());
    assert_eq!(store.pages(), [PageRecord::default_page()]);
}

#[test]
fn keeps_shapes_sorted_through_reorders_and_removals() {
    let mut store = DrawingStore::new();
    store.put((0..50).map(|i| geo(&format!("s{i}"), &format!("a{}", i % 10), 0.0, 0.0, 1.0, 1.0)));
    store.put([Shape { index: "Zz".into(), ..geo("s7", "a0", 0.0, 0.0, 1.0, 1.0) }]);
    store.remove(["s3", "s4"]);
    let sorted: Vec<(String, String)> = store.iter().map(|s| (s.index.clone(), s.id.clone())).collect();
    let mut expected = sorted.clone();
    expected.sort();
    assert_eq!(sorted, expected);
    assert_eq!(store.len(), 48);
    assert_eq!(store.shapes()[0].id, "s7");
    store.undo();
    assert_eq!(store.len(), 50);
}

// ── The editor ───────────────────────────────────────────────────────

fn input(x: f64, y: f64) -> PointerInput {
    PointerInput::mouse(x, y)
}
fn drag_with(editor: &mut Editor, from: (f64, f64), to: (f64, f64), extra: impl Fn(PointerInput) -> PointerInput) {
    editor.pointer_down(extra(input(from.0, from.1)));
    for step in 1..=5 {
        let t = step as f64 / 5.0;
        editor.pointer_move(extra(input(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t)));
    }
    editor.pointer_up(extra(input(to.0, to.1)));
}
fn drag(editor: &mut Editor, from: (f64, f64), to: (f64, f64)) {
    drag_with(editor, from, to, |i| i);
}
fn click(editor: &mut Editor, x: f64, y: f64) {
    editor.pointer_down(input(x, y));
    editor.pointer_up(input(x, y));
}
fn fresh() -> Editor {
    let mut editor = Editor::new();
    editor.set_viewport(1000.0, 800.0);
    editor.set_camera(Camera::new(0.0, 0.0, 1.0));
    editor
}
fn shapes(editor: &Editor) -> Vec<Shape> {
    editor.store().iter().cloned().collect()
}
fn follows(editor: &mut Editor) -> Vec<String> {
    editor.take_requests().into_iter().filter_map(|r| if let Request::Follow { target, .. } = r { Some(target) } else { None }).collect()
}
fn text_of(editor: &Editor, id: &str) -> String {
    drawing::model::shape_text(editor.store().get(id).unwrap()).to_owned()
}

#[test]
fn creates_shapes_with_each_tool_and_returns_to_select() {
    let mut editor = fresh();
    editor.set_tool(Tool::Geo, Some(GeoKind::Triangle));
    drag(&mut editor, (100.0, 100.0), (200.0, 180.0));
    assert_eq!(editor.store().len(), 1);
    assert!(matches!(shapes(&editor)[0].kind, ShapeKind::Geo { geo: GeoKind::Triangle, w: 100.0, h: 80.0, .. }));
    assert_eq!(editor.tool(), Tool::Select);
    editor.set_tool(Tool::Draw, None);
    drag(&mut editor, (300.0, 300.0), (360.0, 320.0));
    editor.set_tool(Tool::Line, None);
    drag(&mut editor, (400.0, 100.0), (500.0, 150.0));
    editor.set_tool(Tool::Frame, None);
    click(&mut editor, 600.0, 600.0);
    editor.set_tool(Tool::Note, None);
    click(&mut editor, 800.0, 200.0);
    let editing = editor.ui().editing.clone().expect("the note edits");
    assert!(editor.take_requests().contains(&Request::EditingStarted(editing.clone())));
    editor.update_text(&editing, "Sticky");
    editor.finish_editing();
    let mut types: Vec<&str> = shapes(&editor).iter().map(|s| s.type_name()).collect();
    types.sort();
    assert_eq!(types, ["draw", "frame", "geo", "line", "note"]);
    editor.undo();
    assert!(!shapes(&editor).iter().any(|s| s.type_name() == "note"), "creating a note and typing its text is one step");
    // Free text: a click places auto-width text that vanishes if left empty.
    editor.set_tool(Tool::Text, None);
    click(&mut editor, 100.0, 500.0);
    let text = editor.editing().expect("text edits").to_owned();
    editor.finish_editing();
    assert!(editor.store().get(&text).is_none());
    // Highlighter and eraser.
    editor.set_tool(Tool::Highlight, None);
    drag(&mut editor, (100.0, 700.0), (300.0, 700.0));
    let count = editor.store().len();
    editor.set_tool(Tool::Eraser, None);
    drag(&mut editor, (200.0, 650.0), (200.0, 750.0));
    assert_eq!(editor.store().len(), count - 1);
}

#[test]
fn binds_arrows_to_shapes_so_they_follow_when_moved() {
    let mut editor = fresh();
    editor.set_tool(Tool::Geo, Some(GeoKind::Rectangle));
    drag(&mut editor, (100.0, 100.0), (200.0, 200.0));
    editor.set_tool(Tool::Geo, Some(GeoKind::Ellipse));
    drag(&mut editor, (400.0, 100.0), (500.0, 200.0));
    editor.set_tool(Tool::Arrow, None);
    drag(&mut editor, (150.0, 150.0), (450.0, 150.0));
    let made = shapes(&editor).into_iter().find(|s| s.type_name() == "arrow").unwrap();
    let ShapeKind::Arrow { dx, start, end, .. } = &made.kind else { panic!() };
    assert!(start.is_some() && end.is_some());
    assert!(made.x > 200.0 && made.x + dx < 400.0);
    let ellipse = shapes(&editor).into_iter().find(|s| matches!(s.kind, ShapeKind::Geo { geo: GeoKind::Ellipse, .. })).unwrap();
    editor.select([&ellipse.id]);
    drag(&mut editor, (420.0, 106.0), (420.0, 406.0));
    let moved = editor.store().get(&made.id).unwrap().clone();
    let ShapeKind::Arrow { dy, .. } = moved.kind else { panic!() };
    assert!(moved.y + dy > 300.0);
    editor.select([&ellipse.id]);
    editor.delete_selection();
    assert!(matches!(editor.store().get(&made.id).unwrap().kind, ShapeKind::Arrow { end: None, .. }));
}

#[test]
fn groups_enters_groups_aligns_distributes_and_flips() {
    let mut editor = fresh();
    for (x, y) in [(100.0, 100.0), (300.0, 150.0), (600.0, 120.0)] {
        editor.set_tool(Tool::Geo, None);
        drag(&mut editor, (x, y), (x + 50.0, y + 50.0));
    }
    let ids: Vec<String> = shapes(&editor).iter().map(|s| s.id.clone()).collect();
    editor.select(&ids);
    assert!(editor.key_down(KeyInput { modifier: true, ..KeyInput::new("g") }));
    editor.select(Vec::<String>::new());
    click(&mut editor, 125.0, 101.0);
    assert_eq!(editor.selection().len(), 3);
    editor.double_click(p(125.0, 101.0));
    assert!(editor.ui().focused_group.is_some());
    editor.select(&ids);
    editor.align(Align::Top);
    assert!(shapes(&editor).iter().all(|s| s.y == 100.0));
    editor.distribute(Axis::X);
    let mut xs: Vec<f64> = shapes(&editor).iter().map(|s| s.x).collect();
    xs.sort_by(f64::total_cmp);
    assert!(close(xs[1] - xs[0], xs[2] - xs[1]));
    let before: Vec<f64> = shapes(&editor).iter().map(|s| s.x).collect();
    editor.flip(Axis::X);
    assert_ne!(shapes(&editor).iter().map(|s| s.x).collect::<Vec<_>>(), before);
    editor.key_down(KeyInput { modifier: true, shift: true, ..KeyInput::new("g") });
    assert!(shapes(&editor).iter().all(|s| s.groups.is_empty()));
}

#[test]
fn keeps_frame_contents_together_and_clips_resizing_to_the_frame() {
    let mut editor = fresh();
    editor.set_tool(Tool::Geo, None);
    drag(&mut editor, (150.0, 150.0), (250.0, 250.0));
    editor.set_tool(Tool::Frame, None);
    drag(&mut editor, (100.0, 100.0), (400.0, 400.0));
    let frame = shapes(&editor).into_iter().find(|s| s.type_name() == "frame").unwrap();
    let inside = shapes(&editor).into_iter().find(|s| s.type_name() == "geo").unwrap();
    assert_eq!(editor.store().get(&inside.id).unwrap().frame.as_deref(), Some(frame.id.as_str()));
    // Paint order puts a frame's children right after it.
    assert_eq!(editor.page_shapes().iter().map(|s| s.id.clone()).collect::<Vec<_>>(), [frame.id.clone(), inside.id.clone()]);
    editor.select([&frame.id]);
    drag(&mut editor, (110.0, 100.0), (210.0, 100.0));
    assert!(close(editor.store().get(&inside.id).unwrap().x, inside.x + 100.0));
    // Resizing the frame alone crops rather than scales its contents.
    let frame_now = editor.store().get(&frame.id).unwrap().clone();
    let inside_now = editor.store().get(&inside.id).unwrap().clone();
    editor.select([&frame.id]);
    drag(&mut editor, (500.0, 400.0), (450.0, 350.0));
    assert!(matches!(editor.store().get(&frame.id).unwrap().kind, ShapeKind::Frame { w, .. } if w < 300.0));
    assert_eq!(editor.store().get(&inside.id).unwrap(), &inside_now);
    assert_ne!(editor.store().get(&frame.id).unwrap(), &frame_now);
    editor.select([&inside.id]);
    drag(&mut editor, (270.0, 151.0), (770.0, 651.0));
    assert_eq!(editor.store().get(&inside.id).unwrap().frame, None);
    editor.select([&frame.id]);
    editor.delete_selection();
    assert_eq!(editor.store().len(), 1);
}

#[test]
fn rotates_with_the_rotate_handle_and_snaps_to_15_degrees_with_shift() {
    let mut editor = fresh();
    editor.set_tool(Tool::Geo, None);
    drag(&mut editor, (400.0, 300.0), (600.0, 400.0));
    let id = shapes(&editor)[0].id.clone();
    // The rotate handle sits 22px above the top-center of the selection.
    drag_with(&mut editor, (500.0, 278.0), (640.0, 350.0), |i| PointerInput { shift: true, ..i });
    let rotation = editor.store().get(&id).unwrap().rotation;
    assert!(rotation.abs() > 0.2);
    assert!(((rotation / (PI / 12.0)).round() - rotation / (PI / 12.0)).abs() < 0.001);
}

#[test]
fn duplicates_with_alt_drag_pastes_with_remapped_relations_and_manages_pages() {
    let mut editor = fresh();
    editor.set_tool(Tool::Geo, None);
    drag(&mut editor, (100.0, 100.0), (200.0, 200.0));
    let original = shapes(&editor)[0].clone();
    editor.select([&original.id]);
    drag_with(&mut editor, (120.0, 101.0), (420.0, 101.0), |i| PointerInput { alt: true, ..i });
    assert_eq!(editor.store().len(), 2);
    assert_eq!(editor.store().get(&original.id).unwrap().x, original.x);
    let all: Vec<String> = shapes(&editor).iter().map(|s| s.id.clone()).collect();
    editor.select(&all);
    editor.group();
    let copied = editor.copy();
    assert!(copied.starts_with("{\"second-brain-drawing\":1,\"shapes\":[{\"id\":"));
    editor.paste(&copied);
    assert_eq!(editor.store().len(), 4);
    let groups: std::collections::HashSet<String> = shapes(&editor).iter().map(|s| s.groups[0].clone()).collect();
    assert_eq!(groups.len(), 2);
    editor.add_page();
    assert_eq!(editor.ui().pages.len(), 2);
    assert!(editor.page_shapes().is_empty());
    editor.set_tool(Tool::Geo, None);
    drag(&mut editor, (100.0, 100.0), (200.0, 200.0));
    let page = editor.ui().page.clone();
    assert_eq!(editor.store().shapes().last().unwrap().page.as_deref(), Some(page.as_str()));
    editor.delete_page(&page);
    assert_eq!(editor.ui().pages.len(), 1);
    assert_eq!(editor.store().len(), 4);
    editor.undo();
    assert_eq!(editor.ui().pages.len(), 2);
    assert_eq!(editor.store().len(), 5);
}

#[test]
fn snaps_dragged_shapes_to_neighbours_while_command_is_held() {
    let mut editor = fresh();
    editor.set_tool(Tool::Geo, None);
    drag(&mut editor, (100.0, 100.0), (200.0, 200.0));
    editor.set_tool(Tool::Geo, None);
    drag(&mut editor, (300.0, 300.0), (400.0, 400.0));
    let second = shapes(&editor)[1].clone();
    editor.select([&second.id]);
    drag_with(&mut editor, (320.0, 301.0), (223.0, 251.0), |i| PointerInput { modifier: true, ..i });
    assert_eq!(editor.store().get(&second.id).unwrap().x, 200.0);
}

#[test]
fn applies_styles_to_the_selection_as_one_step() {
    let mut editor = fresh();
    editor.set_tool(Tool::Geo, None);
    drag(&mut editor, (100.0, 100.0), (200.0, 200.0));
    editor.set_tool(Tool::Arrow, None);
    drag(&mut editor, (300.0, 300.0), (400.0, 350.0));
    let all: Vec<String> = shapes(&editor).iter().map(|s| s.id.clone()).collect();
    editor.select(&all);
    // Type-specific controls show only when every selected shape uses them.
    assert!(
        editor.ui().styles.contains(&drawing::editor::StyleKey::Color) && !editor.ui().styles.contains(&drawing::editor::StyleKey::Geo)
    );
    editor.set_style(StylePatch { color: Some(DrawColor::Red), end_head: Some(Arrowhead::Dot), ..Default::default() });
    assert!(shapes(&editor).iter().all(|s| s.color == DrawColor::Red));
    assert!(shapes(&editor).iter().any(|s| matches!(s.kind, ShapeKind::Arrow { end_head: Arrowhead::Dot, .. })));
    editor.undo();
    assert!(shapes(&editor).iter().all(|s| s.color == DrawColor::Black));
    assert_eq!(editor.style().color, DrawColor::Red, "new shapes keep the chosen style");
}

#[test]
fn keys_switch_tools_nudge_reorder_and_escape() {
    let mut editor = fresh();
    assert!(editor.key_down(KeyInput::new("r")));
    assert_eq!((editor.tool(), editor.style().geo), (Tool::Geo, GeoKind::Rectangle));
    drag(&mut editor, (100.0, 100.0), (200.0, 200.0));
    editor.key_down(KeyInput::new("o"));
    drag(&mut editor, (150.0, 150.0), (250.0, 250.0));
    let [a, b] = [shapes(&editor)[0].clone(), shapes(&editor)[1].clone()];
    editor.select([&b.id]);
    editor.key_down(KeyInput { shift: true, ..KeyInput::new("arrowright") });
    assert_eq!(editor.store().get(&b.id).unwrap().x, b.x + 10.0);
    editor.key_down(KeyInput::new("["));
    assert_eq!(editor.store().shapes()[0].id, b.id, "sent backward past the overlapping shape");
    editor.key_down(KeyInput { shift: true, ..KeyInput::new("]") });
    assert_eq!(editor.store().shapes()[1].id, b.id);
    editor.key_down(KeyInput::new("escape"));
    assert!(editor.selection().is_empty());
    editor.key_down(KeyInput::new("d"));
    editor.key_down(KeyInput::new("escape"));
    assert_eq!(editor.tool(), Tool::Select);
    assert!(editor.key_down(KeyInput { modifier: true, ..KeyInput::new("z") }));
    assert!(editor.store().get(&a.id).is_some());
    assert!(!editor.key_down(KeyInput::new("j")));
}

#[test]
fn edits_text_with_one_undo_step_and_reports_the_field_layout() {
    let mut editor = fresh();
    editor.set_tool(Tool::Geo, None);
    drag(&mut editor, (100.0, 100.0), (300.0, 200.0));
    let id = shapes(&editor)[0].id.clone();
    editor.double_click(p(200.0, 150.0));
    assert_eq!(editor.editing(), Some(id.as_str()));
    assert_eq!(editor.take_editing_point(), Some(p(200.0, 150.0)));
    let layout = editor.editing_layout(&id).unwrap();
    assert_eq!((layout.origin, layout.zoom, layout.pixels), (p(100.0, 100.0), 1.0, 24.0));
    editor.update_text(&id, "First");
    editor.update_text(&id, "First line\nand a much longer second line that wraps inside the box");
    editor.finish_editing();
    let ShapeKind::Geo { h, .. } = editor.store().get(&id).unwrap().kind else { panic!() };
    assert!(h > 100.0, "the box grew to fit its label");
    editor.undo();
    assert_eq!(text_of(&editor, &id), "");
}

#[test]
fn edge_scrolls_while_dragging_against_the_viewport_edge() {
    let mut editor = fresh();
    editor.set_tool(Tool::Geo, None);
    editor.pointer_down(input(500.0, 400.0));
    editor.pointer_move(input(990.0, 400.0));
    assert!(editor.wants_edge_scroll());
    let x = editor.camera().x;
    assert!(editor.edge_scroll_step());
    assert!(editor.camera().x > x);
    assert!(editor.live().len() == 1 && editor.active().len() == 1);
    editor.pointer_up(input(990.0, 400.0));
    assert!(!editor.wants_edge_scroll());
}

// ── Shape links ──────────────────────────────────────────────────────

#[test]
fn follows_links_from_the_badge_and_pastes_urls_as_linked_text() {
    let mut editor = fresh();
    editor.load(vec![geo("box", "a0", 100.0, 100.0, 100.0, 60.0)], vec![PageRecord::default_page()]);
    editor.set_camera(Camera::new(0.0, 0.0, 1.0));
    editor.select(["box"]);
    editor.set_link(Some("Project plan"));
    assert_eq!(editor.store().get("box").unwrap().link.as_deref(), Some("[[Project plan]]"));
    // The badge sits just outside the top-right corner.
    assert_eq!(editor.link_badges(), [("box".to_owned(), p(214.0, 102.0))]);
    editor.take_requests();
    editor.pointer_down(input(214.0, 102.0));
    assert_eq!(follows(&mut editor), ["brain-note:Project%20plan"]);
    editor.pointer_down(PointerInput { modifier: true, ..input(214.0, 102.0) });
    assert_eq!(
        editor.take_requests(),
        [Request::Follow { target: "brain-note:Project%20plan".into(), keep: true, background: true, side: false }]
    );
    editor.select(Vec::<String>::new());
    editor.paste("https://tldraw.dev");
    let text = shapes(&editor).into_iter().find(|s| s.type_name() == "text").unwrap();
    assert!(matches!(&text.kind, ShapeKind::Text { text, .. } if text == "https://tldraw.dev"));
    assert_eq!(text.link.as_deref(), Some("https://tldraw.dev"));
}

// ── Clicks on Markdown text ──────────────────────────────────────────

#[test]
fn opens_links_in_selected_text_ticks_tasks_and_never_follows_on_a_double_click() {
    let mut editor = fresh();
    let shape = text_shape("md", "[[Project plan]] and more\n- [ ] task");
    editor.load(vec![shape.clone()], vec![PageRecord::default_page()]);
    editor.set_camera(Camera::new(0.0, 0.0, 1.0));
    let shape = editor.store().get("md").unwrap().clone();
    let spots = editor.text_spots("md");
    let link = spots.iter().find(|s| s.target.is_some()).unwrap().clone();
    let task = spots.iter().find(|s| s.task.is_some()).unwrap().clone();
    let link_y = shape.y + link.y + link.h / 2.0;
    // The first click selects; a click on the selected shape's link opens it.
    click(&mut editor, shape.x + link.x + 4.0, link_y);
    assert_eq!(editor.ui().selection, ["md"]);
    assert!(follows(&mut editor).is_empty());
    click(&mut editor, shape.x + link.x + link.w - 4.0, link_y);
    assert_eq!(follows(&mut editor), ["brain-note:Project%20plan"]);
    // The second press of a double-click doesn't.
    click(&mut editor, shape.x + link.x + link.w - 4.0, link_y);
    assert!(follows(&mut editor).is_empty());
    click(&mut editor, shape.x + task.x + task.w / 2.0, shape.y + task.y + task.h / 2.0);
    assert_eq!(text_of(&editor, "md"), "[[Project plan]] and more\n- [x] task");
    editor.undo();
    assert_eq!(text_of(&editor, "md"), "[[Project plan]] and more\n- [ ] task");
    // View only opens links on any click, and never edits.
    editor.select(Vec::<String>::new());
    editor.set_readonly(true);
    click(&mut editor, shape.x + link.x + 4.0, link_y);
    assert_eq!(follows(&mut editor), ["brain-note:Project%20plan"]);
    click(&mut editor, shape.x + task.x + task.w / 2.0, shape.y + task.y + task.h / 2.0);
    assert!(text_of(&editor, "md").contains("- [ ] task"));
    editor.set_tool(Tool::Draw, None);
    assert_eq!(editor.tool(), Tool::Select, "View only keeps to select, hand and laser");
}

#[test]
fn drags_connector_handles_inserts_and_removes_vertices() {
    use drawing::editor::Handle;
    let mut editor = fresh();
    editor.set_tool(Tool::Line, None);
    drag(&mut editor, (100.0, 100.0), (300.0, 100.0));
    let line = editor.selection()[0].clone();
    let handles = editor.handles();
    assert_eq!(handles.iter().map(|(h, _)| *h).collect::<Vec<_>>(), [Handle::Point(0), Handle::Point(1), Handle::Insert(0)]);
    assert_eq!(handles[2].1, p(200.0, 100.0));
    drag(&mut editor, (200.0, 100.0), (200.0, 200.0));
    assert!(
        matches!(&editor.store().get(&line).unwrap().kind, ShapeKind::Line { points, .. } if points == &[0.0, 0.0, 100.0, 100.0, 200.0, 0.0])
    );
    editor.double_click(p(200.0, 200.0));
    assert!(matches!(&editor.store().get(&line).unwrap().kind, ShapeKind::Line { points, .. } if points.len() == 4));
    // Arrows bend through their middle handle.
    editor.set_tool(Tool::Arrow, None);
    drag(&mut editor, (100.0, 400.0), (300.0, 400.0));
    let arrow = editor.selection()[0].clone();
    assert!(editor.handles().contains(&(Handle::Bend, p(200.0, 400.0))));
    drag(&mut editor, (200.0, 400.0), (200.0, 440.0));
    assert!(matches!(editor.store().get(&arrow).unwrap().kind, ShapeKind::Arrow { bend: 40.0, .. }));
}

#[test]
fn resizes_with_corner_handles_and_sets_text_wrap_width_from_the_sides() {
    let mut editor = fresh();
    editor.set_tool(Tool::Geo, None);
    drag(&mut editor, (100.0, 100.0), (200.0, 200.0));
    let id = editor.selection()[0].clone();
    drag(&mut editor, (200.0, 200.0), (300.0, 250.0));
    assert!(matches!(editor.store().get(&id).unwrap().kind, ShapeKind::Geo { w: 200.0, h: 150.0, .. }));
    drag_with(&mut editor, (300.0, 250.0), (400.0, 260.0), |i| PointerInput { shift: true, ..i });
    let ShapeKind::Geo { w, h, .. } = editor.store().get(&id).unwrap().kind else { panic!() };
    assert!(close(w / h, 200.0 / 150.0), "shift keeps the aspect ratio");
    let text = text_shape("t", "a few words of text");
    editor.load(vec![text.clone()], vec![PageRecord::default_page()]);
    editor.set_camera(Camera::new(0.0, 0.0, 1.0));
    editor.select(["t"]);
    let ShapeKind::Text { w, .. } = editor.store().get("t").unwrap().kind else { panic!() };
    let right = text.x + w;
    let middle = text.y
        + match text.kind {
            ShapeKind::Text { h, .. } => h / 2.0,
            _ => 0.0,
        };
    drag(&mut editor, (right, middle), (right - w / 2.0, middle));
    let ShapeKind::Text { w: narrow, h, auto_size, scale, .. } = editor.store().get("t").unwrap().kind else { panic!() };
    assert!(narrow < w && !auto_size && scale == 1.0, "{narrow} {w}");
    assert!(h > font_pixels(DrawSize::M, 1.0) * 1.35 + 1.0, "the text wraps onto more lines");
}

#[test]
fn menus_images_pages_locks_laser_and_pinch() {
    let mut editor = fresh();
    editor.set_tool(Tool::Geo, None);
    drag(&mut editor, (100.0, 100.0), (200.0, 200.0));
    let id = editor.selection()[0].clone();
    editor.select(Vec::<String>::new());
    editor.take_requests();
    editor.pointer_down(PointerInput { button: 2, ..input(150.0, 101.0) });
    assert_eq!((editor.menu(), editor.selection().to_vec()), (Some(p(150.0, 101.0)), vec![id.clone()]));
    assert_eq!(editor.take_requests(), [Request::MenuOpened(p(150.0, 101.0))]);
    editor.key_down(KeyInput::new("escape"));
    assert_eq!(editor.menu(), None);
    // Images fit within 640 and cascade.
    let placed = editor.insert_images(vec![("a.png".into(), 1280.0, 640.0), ("b.png".into(), 10.0, 10.0)], Some(p(0.0, 0.0)));
    assert_eq!((placed[0].x, placed[0].y), (-320.0, -160.0));
    assert!(matches!(placed[0].kind, ShapeKind::Image { w: 640.0, h: 320.0, .. }));
    assert_eq!((placed[1].x, placed[1].y), (19.0, 19.0));
    // Pages: rename, and move the selection to another.
    editor.add_page();
    let second = editor.page().to_owned();
    editor.rename_page(&second, "  Ideas  ");
    assert_eq!(editor.pages()[1].name, "Ideas");
    editor.set_page("page");
    editor.select([&id]);
    editor.move_selection_to_page(&second);
    assert_eq!(editor.store().get(&id).unwrap().page.as_deref(), Some(second.as_str()));
    // Locking takes shapes out of reach until unlocked.
    editor.set_page(&second);
    editor.select([&id]);
    editor.key_down(KeyInput { shift: true, ..KeyInput::new("l") });
    assert!(editor.store().get(&id).unwrap().locked && editor.selection().is_empty());
    editor.select_all();
    assert!(editor.selection().is_empty());
    editor.unlock_all();
    assert!(!editor.store().get(&id).unwrap().locked);
    // The laser trail fades over 900 ms.
    editor.set_tool(Tool::Laser, None);
    editor.pointer_down(input(10.0, 10.0));
    editor.pointer_move(PointerInput { time: 100.0, ..input(20.0, 20.0) });
    editor.pointer_up(input(20.0, 20.0));
    let trail = editor.laser(550.0);
    assert_eq!(trail.len(), 2);
    assert!(close(trail[1].1, 0.5));
    assert!(editor.laser(1000.0).is_empty());
    // Two fingers pinch-zoom about their middle.
    let touch = |id: u64, x: f64| PointerInput { id, kind: drawing::editor::PointerKind::Touch, ..input(x, 300.0) };
    editor.set_tool(Tool::Hand, None);
    let z = editor.camera().z;
    editor.pointer_down(touch(1, 400.0));
    editor.pointer_down(touch(2, 600.0));
    editor.pointer_move(touch(2, 800.0));
    assert!(close(editor.camera().z, z * 2.0), "the fingers spread from 200 to 400 apart");
    editor.pointer_up(touch(2, 800.0));
    editor.pointer_up(touch(1, 400.0));
    assert!(!editor.interacting());
}

/// Timing for the bounds cache and a busy editor (`cargo test --release -- --ignored --nocapture`).
#[test]
#[ignore]
fn measure_bounds_and_strokes() {
    use std::time::Instant;
    let stroke: Vec<f64> = (0..300).flat_map(|i| [i as f64, (i as f64 * 0.1).sin() * 30.0, 0.5]).collect();
    let shapes: Vec<Shape> = (0..10_000)
        .map(|i| {
            base(
                &format!("s{i}"),
                &format!("a{i:05}"),
                (i % 100) as f64 * 50.0,
                (i / 100) as f64 * 50.0,
                ShapeKind::Draw { points: stroke.clone(), pen: false, closed: false },
            )
        })
        .collect();
    let started = Instant::now();
    for shape in &shapes {
        std::hint::black_box(visual_bounds(shape));
    }
    println!("uncached visual_bounds, 10k strokes of 300 points: {:?}", started.elapsed());
    let mut store = DrawingStore::new();
    store.put(shapes);
    for pass in 0..2 {
        let started = Instant::now();
        for shape in store.iter() {
            std::hint::black_box(visual_bounds(shape));
        }
        println!("stored visual_bounds pass {pass}: {:?}", started.elapsed());
    }
    let mut editor = fresh();
    editor.load(store.iter().cloned().collect(), vec![PageRecord::default_page()]);
    editor.set_camera(Camera::new(0.0, 0.0, 1.0));
    editor.set_tool(Tool::Draw, None);
    let started = Instant::now();
    editor.pointer_down(input(10.0, 10.0));
    for i in 0..500 {
        editor.pointer_move(input(10.0 + i as f64, 10.0 + (i as f64 * 0.05).sin() * 40.0));
    }
    editor.pointer_up(input(510.0, 10.0));
    println!("500-sample stroke over 10k shapes: {:?}", started.elapsed());
    editor.set_tool(Tool::Select, None);
    let started = Instant::now();
    for i in 0..200 {
        editor.pointer_move(input(100.0 + i as f64, 300.0));
    }
    println!("200 hover moves over 10k shapes: {:?}", started.elapsed());
}

#[test]
fn a_dragged_corner_resizes_after_a_move() {
    let mut editor = Editor::new();
    editor.load(vec![Shape { fill: DrawFill::Semi, ..geo("rect", "a1", 0.0, 0.0, 200.0, 120.0) }], vec![PageRecord::default_page()]);
    editor.set_viewport(800.0, 600.0);
    editor.set_camera(Camera { x: -100.0, y: -100.0, z: 1.0 });
    let at = |x: f64, y: f64, t: f64| PointerInput { time: t, ..PointerInput::mouse(x, y) };
    // Click to select, then drag to move.
    editor.pointer_down(at(200.0, 160.0, 0.0));
    editor.pointer_up(at(200.0, 160.0, 10.0));
    editor.pointer_down(at(200.0, 160.0, 1000.0));
    for i in 1..=10 {
        editor.pointer_move(at(200.0 + i as f64 * 8.0, 160.0 + i as f64 * 4.0, 1000.0 + i as f64 * 8.0));
    }
    editor.pointer_up(at(280.0, 200.0, 1100.0));
    let corner =
        editor.handles().into_iter().find(|(h, _)| matches!(h, drawing::editor::Handle::Corner(drawing::editor::Corner::Se))).unwrap().1;
    editor.pointer_down(at(corner.x, corner.y, 2000.0));
    for i in 1..=8 {
        editor.pointer_move(at(corner.x + i as f64 * 7.5, corner.y + i as f64 * 3.75, 2000.0 + i as f64 * 8.0));
    }
    editor.pointer_up(at(corner.x + 60.0, corner.y + 30.0, 2100.0));
    let ShapeKind::Geo { w, .. } = editor.store().get("rect").unwrap().kind else { panic!() };
    assert!(w > 220.0, "{w}");
}

#[test]
fn the_laser_leaves_a_fading_trail() {
    let mut editor = Editor::new();
    editor.load(Vec::new(), vec![PageRecord::default_page()]);
    editor.set_viewport(800.0, 600.0);
    assert!(editor.key_down(KeyInput::new("k")));
    assert_eq!(editor.tool(), Tool::Laser);
    editor.pointer_down(PointerInput { time: 100.0, ..PointerInput::mouse(100.0, 100.0) });
    editor.pointer_move(PointerInput { time: 120.0, ..PointerInput::mouse(150.0, 120.0) });
    assert!(editor.laser(130.0).len() >= 2);
    editor.pointer_up(PointerInput { time: 140.0, ..PointerInput::mouse(150.0, 120.0) });
    assert!(editor.store().shapes().is_empty());
    assert!(editor.laser(2000.0).is_empty());
}
