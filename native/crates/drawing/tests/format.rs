//! The format, compact ink, searchable text and link cases of
//! `tests/drawings.test.ts`, ported.

use canvas_core::json::{self, Value};
use drawing::format::*;
use drawing::model::*;
use std::sync::Arc;

fn shape(id: &str, index: &str, kind: ShapeKind) -> Shape {
    Shape {
        id: id.into(),
        index: index.into(),
        x: 0.,
        y: 0.,
        rotation: 0.,
        opacity: 1.,
        color: DrawColor::Black,
        size: DrawSize::M,
        fill: DrawFill::None,
        dash: DrawDash::Draw,
        locked: false,
        groups: Vec::new(),
        frame: None,
        page: None,
        link: None,
        kind,
    }
}
fn geo(id: &str, index: &str, label: &str) -> Shape {
    shape(
        id,
        index,
        ShapeKind::Geo {
            geo: GeoKind::Rectangle,
            w: 100.,
            h: 50.,
            label: label.into(),
            font: DrawFont::Draw,
            align: TextAlign::Middle,
            vertical_align: TextAlign::Middle,
        },
    )
}
fn ink() -> Shape {
    Shape {
        x: 10.,
        y: 10.,
        ..shape("ink", "a1", ShapeKind::Draw { points: vec![0., 0., 0.5, 50., 0., 0.5, 100., 20., 0.5], pen: false, closed: false })
    }
}
fn text_shape(id: &str, text: &str) -> Shape {
    shape(
        id,
        "a0",
        ShapeKind::Text { text: text.into(), w: 200., h: 64., font: DrawFont::Sans, align: TextAlign::Start, auto_size: true, scale: 1. },
    )
}
fn label() -> Shape {
    Shape { index: "a2".into(), y: 100., ..text_shape("label", "Kafka [[cluster]] #queue\nsecond `line` 50% done") }
}
fn parse_value(text: &str) -> Value {
    json::parse(text).unwrap()
}
const EMPTY: Kept<'static> = Kept { frontmatter: "", notes: "", unknown: &[] };

#[test]
fn round_trips_shapes_pages_notes_extra_properties_and_unknown_records() {
    let source = "---\ntags: [diagram]\ndrawing: v1\n---\nNotes about this sketch.\n";
    let parsed = parse_drawing(source).unwrap();
    assert!(parsed.shapes.is_empty());
    assert_eq!(parsed.pages, vec![PageRecord::default_page()]);
    let pages = vec![PageRecord::default_page(), PageRecord { id: "p2".into(), index: "a1".into(), name: "Ideas".into() }];
    let mut boxed = geo("box", "a0", "Queue");
    boxed.page = Some("p2".into());
    let shapes = vec![label(), ink(), boxed];
    let unknown = vec![parse_value(r#"{"id":"future","type":"hologram"}"#)];
    let extras = SerializeExtras { bounds: Some([0., 0., 200., 164.]), frames: vec![("Overview".into(), [0., 0., 300., 200.])] };
    let written = serialize_drawing(Kept { unknown: &unknown, ..parsed.kept() }, &shapes, &pages, &extras);
    assert!(is_drawing(&written));
    assert!(written.starts_with("---\ntags: [diagram]\ndrawing: v1\n---\nNotes about this sketch.\n\n%%\n## Drawing text\n"));
    let again = parse_drawing(&written).unwrap();
    assert_eq!(again.shapes.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["box", "ink", "label"]);
    assert_eq!(shape_json(again.shapes.iter().find(|s| s.id == "label").unwrap()), shape_json(&label()));
    assert_eq!(again.pages, pages);
    assert_eq!(again.notes, "Notes about this sketch.\n");
    assert_eq!(again.unknown, unknown);
    let extras = SerializeExtras { bounds: again.bounds, ..extras };
    assert_eq!(serialize_drawing(again.kept(), &again.shapes, &again.pages, &extras), written);
    let summary = drawing_summary(&written, None).unwrap();
    assert_eq!((summary.width, summary.height, summary.frames), (200., 164., vec![("Overview".into(), 300., 200.)]));
}

#[test]
fn writes_one_record_per_line_omits_defaults_and_escapes_fence_and_comment_characters() {
    let written = serialize_drawing(EMPTY, &[label(), ink()], &[PageRecord::default_page()], &SerializeExtras::default());
    let data = &written[written.find("```drawing\n").unwrap() + 11..written.rfind("\n```").unwrap()];
    assert_eq!(data.split('\n').count(), 4);
    assert!(!data.contains(['`', '%']));
    assert!(!data.contains("\"rotation\""));
    assert!(!data.contains("\"pages\""));
    let parsed = parse_drawing(&written).unwrap();
    assert_eq!(shape_json(parsed.shapes.iter().find(|s| s.id == "label").unwrap()), shape_json(&label()));
    let turned = Shape { rotation: 0.5, opacity: 0.4, locked: true, groups: vec!["g1".into()], ..ink() };
    assert!(shape_json(&turned).contains(r#""rotation":0.5,"opacity":0.4"#));
    assert!(shape_json(&turned).ends_with(r#","locked":true,"groups":["g1"]}"#));
}

#[test]
fn upgrades_first_increment_records() {
    let rect = parse_shape(&parse_value(
        r#"{"id":"r","type":"rect","index":"a0","x":1,"y":2,"w":10,"h":20,"color":"blue","size":"l","fill":"semi","dash":"solid"}"#,
    ))
    .unwrap();
    assert!(matches!(rect.kind, ShapeKind::Geo { geo: GeoKind::Rectangle, w: 10., ref label, .. } if label.is_empty()));
    assert_eq!((rect.rotation, rect.opacity, rect.dash, rect.fill), (0., 1., DrawDash::Draw, DrawFill::Semi));
    let ellipse = parse_shape(&parse_value(
        r#"{"id":"e","type":"ellipse","index":"a0","x":0,"y":0,"w":10,"h":10,"color":"red","size":"s","fill":"none","dash":"dashed"}"#,
    ))
    .unwrap();
    assert!(matches!(ellipse.kind, ShapeKind::Geo { geo: GeoKind::Ellipse, .. }));
    assert_eq!(ellipse.dash, DrawDash::Dashed);
    let line = parse_shape(&parse_value(
        r#"{"id":"l","type":"line","index":"a0","x":0,"y":0,"dx":5,"dy":6,"color":"red","size":"s","fill":"none","dash":"solid"}"#,
    ))
    .unwrap();
    assert_eq!(line.kind, ShapeKind::Line { points: vec![0., 0., 5., 6.], spline: Spline::Line });
    let arrow = parse_shape(&parse_value(r#"{"id":"a","type":"arrow","index":"a0","x":0,"y":0,"dx":5,"dy":6,"color":"red","size":"s","fill":"none","dash":"solid","rotation":1}"#)).unwrap();
    assert!(matches!(arrow.kind, ShapeKind::Arrow { bend: 0., end_head: Arrowhead::Arrow, start_head: Arrowhead::None, .. }));
    assert_eq!(arrow.rotation, 0.);
    assert!(
        parse_shape(&parse_value(
            r#"{"id":"i","type":"image","index":"a0","x":0,"y":0,"w":5,"h":5,"color":"black","size":"m","src":"../outside.png"}"#
        ))
        .is_none()
    );
    // The retired hand-drawn/solid pair both read as the one solid stroke.
    for (dash, expected) in [("solid", DrawDash::Draw), ("draw", DrawDash::Draw), ("dotted", DrawDash::Dotted), ("bogus", DrawDash::Draw)] {
        let record = format!(
            r#"{{"id":"b","type":"geo","geo":"rectangle","index":"a0","x":0,"y":0,"w":200,"h":100,"color":"blue","size":"m","fill":"semi","dash":"{dash}"}}"#
        );
        assert_eq!(parse_shape(&parse_value(&record)).unwrap().dash, expected);
    }
}

#[test]
fn validates_untrusted_records() {
    let base = |extra: &str| {
        parse_shape(&parse_value(&format!(
            r#"{{"id":"g","type":"geo","index":"a0","x":1,"y":2,"w":10,"h":20,"color":"blue","size":"l"{extra}}}"#
        )))
    };
    assert_eq!(base(r#","opacity":0.05"#).unwrap().opacity, 1.);
    assert_eq!(base(r#","opacity":0.1"#).unwrap().opacity, 0.1);
    assert_eq!(base(r#","rotation":7"#).unwrap().rotation, 7. % (std::f64::consts::PI * 2.));
    assert_eq!(base(r#","rotation":-7"#).unwrap().rotation, -7. % (std::f64::consts::PI * 2.));
    assert!(
        base(&format!(r#","groups":[{}]"#, (0..33).map(|i| format!("\"g{i}\"")).collect::<Vec<_>>().join(","))).unwrap().groups.is_empty()
    );
    assert_eq!(
        base(&format!(r#","groups":[{}]"#, (0..32).map(|i| format!("\"g{i}\"")).collect::<Vec<_>>().join(","))).unwrap().groups.len(),
        32
    );
    assert!(base(r#","groups":["ok","bad id"]"#).unwrap().groups.is_empty());
    assert_eq!(base(r#","link":"javascript:alert(1)""#).unwrap().link, None);
    assert_eq!(base(r#","link":"HTTPS://X""#).unwrap().link.as_deref(), Some("HTTPS://X"));
    assert_eq!(base(r#","link":"[[a|b|c]]""#).unwrap().link.as_deref(), Some("[[a|b|c]]"));
    assert_eq!(base(r#","link":"[[a]b]]""#).unwrap().link, None);
    assert!(base(r#","x":10000001"#).is_none());
    assert!(base(r#","color":"pink""#).is_none());
    let long = format!(r#","label":"{}""#, "😀".repeat(50_000) + "x");
    assert!(matches!(base(&long).unwrap().kind, ShapeKind::Geo { ref label, .. } if utf16_len(label) == 100_000 && !label.ends_with('x')));
    // A cut through a surrogate pair keeps JavaScript's length; the lone half reads as U+FFFD.
    let odd = format!(r#","label":"x{}""#, "😀".repeat(50_000));
    assert!(
        matches!(base(&odd).unwrap().kind, ShapeKind::Geo { ref label, .. } if utf16_len(label) == 100_000 && label.ends_with('\u{fffd}'))
    );
    for (src, ok) in [
        ("a/b.png", true),
        ("/abs.png", false),
        ("http://x/y.png", false),
        ("a/./b.png", false),
        ("C:x.png", false),
        ("x..y.png", true),
        ("a/...", true),
        ("ä:x.png", true),
    ] {
        let record =
            format!(r#"{{"id":"i","type":"image","index":"a0","x":0,"y":0,"w":5,"h":5,"color":"black","size":"m","src":"{src}"}}"#);
        assert_eq!(parse_shape(&parse_value(&record)).is_some(), ok, "{src}");
    }
}

#[test]
fn indexes_canvas_text_and_its_links_and_tags_without_shape_data_or_markdown_structure() {
    let structured = geo("box", "a0", "Queue label\n# Heading\n- item **bold**\n1. step `[[Not a link]] #not-a-tag`\n\\[[Escaped]]");
    let written = serialize_drawing(EMPTY, &[label(), ink(), structured], &[PageRecord::default_page()], &SerializeExtras::default());
    let text = knowledge_text(&written);
    assert!(!text.contains("\"points\""));
    assert!(text.contains("Kafka [[cluster]] #queue"));
    assert!(text.contains("Queue label"));
    assert!(
        text.contains(
            "\\# Heading\n\\- item \\*\\*bold\\*\\*\n1\\. step \\`\\[\\[Not a link\\]\\] \\#not-a-tag\\`\n\\\\\\[\\[Escaped\\]\\]"
        )
    );
    // The searchable copy keeps TeX inert.
    let math = text_shape("m", "Area $\\pi r^2$ and $\\frac{a$");
    assert!(
        knowledge_text(&serialize_drawing(EMPTY, &[math], &[PageRecord::default_page()], &SerializeExtras::default()))
            .contains("Area \\$\\\\pi r^2\\$")
    );
    // Lines starting with a live reference stay live; others never start a list.
    assert_eq!(searchable_lines("[[a]] - b\n- [[c]]\n+ x\n2) y\n  #tag z", true), ["[[a]] - b", "\\- [[c]]", "\\+ x", "2\\) y", "#tag z"]);
    assert_eq!(searchable_lines("[[Frame]] #name", false), ["\\[\\[Frame\\]\\] \\#name"]);
}

#[test]
fn reports_unreadable_or_newer_data() {
    let summary = drawing_summary(&empty_drawing(), None).unwrap();
    assert_eq!((summary.width, summary.height, summary.frames.len()), (0., 0., 0));
    assert!(drawing_summary("# Not a drawing", None).is_none());
    assert_eq!(parse_drawing("---\ndrawing: v1\n---\n%%\n```drawing\n{nope\n```\n%%\n"), Err(FormatError::InvalidJson));
    let newer = parse_drawing("---\ndrawing: v1\n---\n%%\n```drawing\n{\"version\":9,\"shapes\":[]}\n```\n%%\n").unwrap_err();
    assert!(newer.to_string().contains("newer version"));
    let twice = serialize_drawing(
        EMPTY,
        &[geo("same", "a0", ""), geo("same", "a1", "")],
        &[PageRecord::default_page()],
        &SerializeExtras::default(),
    );
    assert_eq!(parse_drawing(&twice).unwrap().unknown.len(), 1);
}

#[test]
fn packs_freehand_points_into_base64_at_a_tenth_of_a_unit_and_reads_both_forms() {
    let encoded = encode_points(&[0., 0., 0.5, 12.34, -5.67, 0.8, 3000., 2000., 1.]).unwrap();
    assert!(encoded.starts_with("b64:"));
    assert_eq!(decode_points(&encoded).unwrap(), [0., 0., 0.5, 12.3, -5.7, 0.8, 3000., 2000., 1.]);
    assert_eq!(encode_points(&[0., 0., 0.5, 5000., 0., 0.5]), None);
    let json = shape_json(&ink());
    assert!(json.contains("\"points\":\"b64:"));
    assert!(
        matches!(parse_shape(&parse_value(&json)).unwrap().kind, ShapeKind::Draw { ref points, .. } if points == &[0., 0., 0.5, 50., 0., 0.5, 100., 20., 0.5])
    );
    let long: Vec<f64> = (0..3000).flat_map(|i| [i as f64 * 1.3, (i as f64).sin() * 20., 0.5]).collect();
    let plain = json::stringify(&Value::Array(long.iter().map(|v| Value::Number(*v)).collect()));
    let compact = shape_json(&shape("ink", "a1", ShapeKind::Draw { points: long, pen: false, closed: false }));
    assert!((compact.len() as f64) < plain.len() as f64 / 2.5);
    // `atob` is forgiving: whitespace, missing padding and leftover bits are fine.
    assert_eq!(decode_points("b64:AAAA AH8"), decode_points("b64:AAAAAH8="));
    assert_eq!(decode_points("b64:AAAAAH9="), decode_points("b64:AAAAAH8="));
    for bad in ["b64:", "b64:A", "b64:AAAA", "b64:AA==AAAA", "B64:AAAAAH8=", "b64:!!!!!!!!"] {
        assert_eq!(decode_points(bad), None, "{bad}");
    }
}

#[test]
fn lists_links_as_live_references() {
    assert_eq!(link_from_input("Old Name").as_deref(), Some("[[Old Name]]"));
    assert_eq!(link_from_input("[[Old Name]]").as_deref(), Some("[[Old Name]]"));
    assert_eq!(link_from_input("https://example.com/a").as_deref(), Some("https://example.com/a"));
    assert_eq!(link_from_input("  [[ ]] "), None);
    assert_eq!(link_target("[[Old Name]]"), "brain-note:Old%20Name");
    assert_eq!(link_target("[[a/b ü|alias]]"), "brain-note:a%2Fb%20%C3%BC");
    assert_eq!(link_target("https://x.y"), "https://x.y");
    let boxed = Shape { link: Some("[[Old Name]]".into()), ..geo("box", "a0", "Queue") };
    let written = serialize_drawing(EMPTY, &[boxed], &[PageRecord::default_page()], &SerializeExtras::default());
    assert!(written.contains("## Drawing text\nQueue\nLink: [[Old Name]]\n\n```drawing"));
    let renamed = written.replace("[[Old Name]]", "[[/Notes/New % Name]]");
    assert!(renamed.contains("\"link\":\"[[/Notes/New % Name]]\""));
    assert_eq!(parse_drawing(&renamed).unwrap().shapes[0].link.as_deref(), Some("[[/Notes/New % Name]]"));
}

#[test]
fn caches_records_by_shape_identity() {
    let shapes: Vec<Arc<Shape>> = vec![Arc::new(label()), Arc::new(ink())];
    let mut cache = RecordCache::new();
    let pages = [PageRecord::default_page()];
    let first = serialize_drawing_cached(EMPTY, &shapes, &pages, &SerializeExtras::default(), &mut cache);
    assert_eq!(first, serialize_drawing(EMPTY, &shapes, &pages, &SerializeExtras::default()));
    assert_eq!(cache.len(), 2);
    let mut edited = shapes.clone();
    edited[1] = Arc::new(Shape { x: 99., ..ink() });
    let second = serialize_drawing_cached(EMPTY, &edited, &pages, &SerializeExtras::default(), &mut cache);
    assert_eq!(second, serialize_drawing(EMPTY, &edited, &pages, &SerializeExtras::default()));
    assert!(second.contains("\"x\":99"));
    assert_eq!(cache.len(), 2);
}

#[test]
fn ids_styles_and_rounding_follow_javascript() {
    let id = new_shape_id("s");
    assert!(id.len() == 10 && valid_id(&id) && id != new_shape_id("s"));
    assert!(valid_index("a0") && !valid_index("0a") && !valid_index(&"a".repeat(65)));
    assert_eq!((js_round(-2.5), js_round(2.5), js_round(0.49999999999999994)), (-2., 3., 0.));
    assert_eq!((round(1.005), round(-0.125), round_angle(0.123456)), (1., -0.12, 0.1235));
    assert_eq!(GeoKind::ALL.len(), 19);
    assert_eq!(DrawColor::ALL.iter().map(|c| DARK_PALETTE.ink(*c)).next(), Some("#f1f1f4"));
    assert_eq!(DARK_PALETTE.highlight(DrawColor::Red), "#ff6161");
    assert_eq!((stroke_width(DrawSize::Xl), font_size(DrawSize::L), NOTE_SIZE), (10., 36., 200.));
    assert_eq!(DEFAULT_STYLE.end_head, Arrowhead::Arrow);
    assert!(empty_drawing() == "---\ndrawing: v1\n---\n%%\n```drawing\n{\"version\":1,\"shapes\":[]}\n```\n%%\n");
}
