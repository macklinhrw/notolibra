//! Record-level merges of drawing notes (docs/note-merging.md, Native app →
//! Structured notes): concurrent edits to different shapes all survive, the
//! same shape converges, and the header's bounds come from the merged shapes.

use drawing::format::parse_drawing;
use drawing::merge::merge3;
use drawing::model::Shape;
use std::sync::Arc;

fn rect(id: &str, index: &str, x: f64, y: f64, w: f64, h: f64, label: &str) -> String {
    format!(
        r#"{{"id":"{id}","type":"geo","index":"{index}","x":{x},"y":{y},"color":"black","size":"m","fill":"none","dash":"draw","geo":"rectangle","w":{w},"h":{h},"font":"draw","align":"middle","verticalAlign":"middle","label":"{label}"}}"#
    )
}

/// A drawing note as the applet writes it (header bounds included).
fn note(shapes: &[String]) -> String {
    let raw = format!("---\ndrawing: v1\n---\n%%\n```drawing\n{{\"version\":1,\"shapes\":[\n{}\n]}}\n```\n%%\n", shapes.join(",\n"));
    let parsed = parse_drawing(&raw).expect("test drawing parses");
    let shapes: Vec<Arc<Shape>> = parsed.shapes.into_iter().map(Arc::new).collect();
    drawing::preview::new_document(&shapes, &parsed.pages)
}

fn shape<'a>(text: &'a str, id: &str) -> Option<Shape> {
    parse_drawing(text).ok()?.shapes.into_iter().find(|s| s.id == id)
}

#[test]
fn edits_to_different_shapes_that_move_the_bounds_both_survive() {
    let base = note(&[rect("a", "a1", 0., 0., 100., 50., ""), rect("b", "a2", 200., 0., 100., 50., "")]);
    // Each side moves a different shape outward, so each changes the header's bounds.
    let ours = note(&[rect("a", "a1", -300., 0., 100., 50., ""), rect("b", "a2", 200., 0., 100., 50., "")]);
    let theirs = note(&[rect("a", "a1", 0., 0., 100., 50., ""), rect("b", "a2", 900., 0., 100., 50., "")]);
    let merged = merge3(&base, &ours, &theirs);
    let parsed = parse_drawing(&merged).expect("the merged drawing parses");
    assert_eq!(shape(&merged, "a").map(|s| s.x), Some(-300.));
    assert_eq!(shape(&merged, "b").map(|s| s.x), Some(900.));
    // Recomputed from the merged shapes, not merged as text.
    assert_eq!(parsed.bounds.map(|b| b.map(|v| (v * 1e6).round() / 1e6)), expected_bounds(&merged));
    assert_eq!(merged, note(&[rect("a", "a1", -300., 0., 100., 50., ""), rect("b", "a2", 900., 0., 100., 50., "")]));
}

/// The bounds the applet would write for the shapes in `text`.
fn expected_bounds(text: &str) -> Option<[f64; 4]> {
    let parsed = parse_drawing(text).ok()?;
    let shapes: Vec<Arc<Shape>> = parsed.shapes.into_iter().map(Arc::new).collect();
    let round = |v: f64| (v * 1e6).round() / 1e6;
    drawing::preview::save_extras(&shapes, &parsed.pages).bounds.map(|b| b.map(round))
}

#[test]
fn a_shape_edited_on_one_side_and_deleted_on_the_other_is_kept() {
    let base = note(&[rect("a", "a1", 0., 0., 100., 50., ""), rect("b", "a2", 200., 0., 100., 50., "")]);
    let ours = note(&[rect("a", "a1", 0., 0., 100., 50., "")]);
    let theirs = note(&[rect("a", "a1", 0., 0., 100., 50., ""), rect("b", "a2", 900., 0., 100., 50., "x")]);
    for merged in [merge3(&base, &ours, &theirs), merge3(&base, &theirs, &ours)] {
        assert!(parse_drawing(&merged).is_ok(), "{merged}");
        assert_eq!(shape(&merged, "b").map(|s| s.x), Some(900.));
    }
}

#[test]
fn edits_to_one_shape_merge_by_field_and_converge() {
    let base = note(&[rect("a", "a1", 0., 0., 100., 50., "label")]);
    // Different fields of the same shape: both kept.
    let ours = note(&[rect("a", "a1", 40., 0., 100., 50., "label")]);
    let theirs = note(&[rect("a", "a1", 0., 0., 100., 80., "label")]);
    let merged = merge3(&base, &ours, &theirs);
    assert_eq!(merged, note(&[rect("a", "a1", 40., 0., 100., 80., "label")]));
    // The same field changed both ways: one value wins, the same in either direction.
    let ours = note(&[rect("a", "a1", 0., 0., 100., 50., "mine")]);
    let theirs = note(&[rect("a", "a1", 0., 0., 100., 50., "theirs")]);
    let one = merge3(&base, &ours, &theirs);
    let other = merge3(&base, &theirs, &ours);
    assert_eq!(one, other);
    let label = shape(&one, "a").map(|s| drawing::model::shape_text(&s).to_owned());
    assert!(label.as_deref() == Some("mine") || label.as_deref() == Some("theirs"), "{one}");
}

/// Reading a drawing into records and writing them back gives what the
/// applet itself would save, for every drawing of the Electron corpus: the
/// merge never changes what it didn't merge.
#[test]
fn records_write_back_as_the_applet_saves_over_the_electron_corpus() {
    use canvas_core::json::{self, Value};
    use std::io::Read;
    use text_crdt::RecordFormat;
    let file = std::fs::File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/electron/corpus.json.zst")).expect("corpus");
    let mut text = String::new();
    ruzstd::decoding::StreamingDecoder::new(file).expect("zstd").read_to_string(&mut text).expect("text");
    let Value::Array(cases) = json::parse(&text).expect("corpus JSON") else { panic!("a list") };
    let mut checked = 0;
    for case in &cases {
        let save = |text: &str| {
            let parsed = parse_drawing(text).ok()?;
            let shapes: Vec<Arc<Shape>> = parsed.shapes.iter().cloned().map(Arc::new).collect();
            Some(drawing::format::serialize_drawing(
                parsed.kept(),
                &shapes,
                &parsed.pages,
                &drawing::preview::save_extras(&shapes, &parsed.pages),
            ))
        };
        // A drawing as the applet has saved it once (a first save packs ink
        // points, which moves their bounds by a fraction).
        let Some(input) = save(case.get("input").and_then(Value::as_str).unwrap()) else { continue };
        let saved = save(&input).unwrap();
        let format = drawing::merge::DrawingFormat;
        let written = format.write(&format.read(&input).expect("reads"));
        assert_eq!(written, saved, "{}", case.get("name").and_then(Value::as_str).unwrap());
        checked += 1;
    }
    assert!(checked >= 200, "{checked}");
}

/// The cost of a record merge on a large drawing (docs/note-merging.md →
/// Cost): `cargo test -p drawing --release --test merge -- --ignored --nocapture`.
#[test]
#[ignore]
fn measure_a_large_merge() {
    let shapes = |moved: usize, x: f64| {
        (0..2000)
            .map(|i| {
                rect(
                    &format!("s{i}"),
                    &format!("a{i}"),
                    if i == moved { x } else { (i % 50) as f64 * 120. },
                    (i / 50) as f64 * 80.,
                    100.,
                    50.,
                    "",
                )
            })
            .collect::<Vec<_>>()
    };
    let base = note(&shapes(usize::MAX, 0.));
    let ours = note(&shapes(10, -900.));
    let theirs = note(&shapes(1990, 9000.));
    let started = std::time::Instant::now();
    let rounds = 5;
    for _ in 0..rounds {
        let merged = merge3(&base, &ours, &theirs);
        assert!(merged.contains("-900") && merged.contains("9000"));
    }
    println!(
        "record merge of a {} KB drawing with 2,000 shapes: {:.1} ms",
        base.len() / 1000,
        started.elapsed().as_secs_f64() * 1000. / rounds as f64
    );
}
