//! Byte compatibility with the Electron app's drawing format, over the corpus
//! `archive/electron/scripts/native-editor/drawing-fixtures.ts` generates (see that file for the
//! commands): every shape type, geo kind and style, odd numbers and key
//! orders, future records, CRLF frontmatter, header-less and malformed files.
//!
//! For each file: `parse_drawing` → `serialize_drawing`, with the bounds and
//! frames Electron's editor computed, must reproduce Electron's own output byte
//! for byte; each record line must be `shape_json` of the parsed shape; and
//! `is_drawing`, `knowledge_text` and `drawing_summary` must agree.
//!
//! `write_rust_files` (ignored; opt in with `--ignored`) writes the Rust
//! serializations, plus drawings built natively, to `DRAWING_RUST_OUT` (default
//! `/tmp/drawing-rust-written`) for the generator's `--verify` mode.

use canvas_core::json::{self, Value};
use drawing::format::*;
use drawing::model::*;
use std::io::Read;

fn corpus() -> Vec<Value> {
    let file = std::fs::File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/electron/corpus.json.zst")).expect("corpus");
    let mut text = String::new();
    ruzstd::decoding::StreamingDecoder::new(file).expect("zstd corpus").read_to_string(&mut text).expect("corpus text");
    match json::parse(&text).expect("corpus JSON") {
        Value::Array(cases) => cases,
        _ => panic!("corpus is a list"),
    }
}

fn str_of<'a>(case: &'a Value, key: &str) -> Option<&'a str> {
    case.get(key).and_then(Value::as_str)
}
fn bounds(value: Option<&Value>) -> Option<Bounds> {
    let items = value?.as_array()?;
    Some([0, 1, 2, 3].map(|i| items[i].as_f64().unwrap()))
}
fn extras(case: &Value) -> SerializeExtras {
    let extras = case.get("extras").unwrap();
    let frames = extras.get("frames").and_then(Value::as_array).unwrap();
    SerializeExtras {
        bounds: bounds(extras.get("bounds")),
        frames: frames
            .iter()
            .map(|f| (f.as_array().unwrap()[0].as_str().unwrap().to_owned(), bounds(f.as_array().unwrap().get(1)).unwrap()))
            .collect(),
    }
}
fn summary_value(summary: Option<DrawingSummary>) -> Value {
    let Some(summary) = summary else { return Value::Null };
    let mut map = json::Map::new();
    map.insert("width", summary.width.into());
    map.insert("height", summary.height.into());
    map.insert(
        "frames",
        Value::Array(summary.frames.into_iter().map(|(name, w, h)| Value::Array(vec![name.into(), w.into(), h.into()])).collect()),
    );
    map.into()
}
fn summary_of(content: &str, case: &Value, measure: &str) -> Value {
    let measured = case.get(measure).and_then(Value::as_object);
    let lookup = |shape: &Shape, offset: usize| -> Bounds {
        let list = measured
            .and_then(|m| m.get(&shape.id))
            .and_then(Value::as_array)
            .unwrap_or_else(|| panic!("{}: no measure for {}", str_of(case, "name").unwrap(), shape.id));
        [0, 1, 2, 3].map(|i| list[offset + i].as_f64().unwrap())
    };
    let visual = |shape: &Shape| lookup(shape, 0);
    let geometry = |shape: &Shape| lookup(shape, 4);
    let measure = Measure { visual_bounds: &visual, geometry_bounds: &geometry };
    summary_value(drawing_summary(content, measured.map(|_| &measure)))
}

/// The record lines of a written file's data block.
fn record_lines(content: &str) -> Vec<&str> {
    // The written block is the last one; notes may hold others.
    let start = content.rfind("```drawing\n").unwrap() + 11;
    let data = &content[start..content.rfind("\n```").unwrap()];
    data.split('\n').skip(1).map(|line| line.strip_suffix(',').unwrap_or(line)).collect()
}

fn first_difference(a: &str, b: &str) -> String {
    let at = a.bytes().zip(b.bytes()).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
    let mut from = at.saturating_sub(80);
    while !a.is_char_boundary(from) {
        from -= 1;
    }
    let window = |s: &str| {
        let mut to = (at + 80).min(s.len());
        while !s.is_char_boundary(to) {
            to -= 1;
        }
        s.get(from..to).unwrap_or("").to_owned()
    };
    format!("at byte {at}:\n  rust:     {:?}\n  electron: {:?}", window(a), window(b))
}

#[test]
fn round_trips_the_electron_corpus_byte_for_byte() {
    let cases = corpus();
    assert!(cases.len() >= 200, "corpus has {} drawings", cases.len());
    let mut failures = Vec::new();
    let (mut shapes, mut checks) = (0, 0);
    let mut fail = |name: &str, what: &str, detail: String| failures.push(format!("{name}: {what} {detail}"));
    for case in &cases {
        let name = str_of(case, "name").unwrap();
        let input = str_of(case, "input").unwrap();
        checks += 3;
        if is_drawing(input) != case.get("isDrawing").and_then(Value::as_bool).unwrap() {
            fail(name, "isDrawing", String::new());
        }
        let knowledge_in = str_of(case, "knowledgeIn").unwrap();
        if knowledge_text(input) != knowledge_in {
            fail(name, "knowledgeText(input)", first_difference(&knowledge_text(input), knowledge_in));
        }
        let summary = summary_of(input, case, "measureIn");
        if &summary != case.get("summaryIn").unwrap() {
            fail(
                name,
                "drawingSummary(input)",
                format!("{} vs {}", json::stringify(&summary), json::stringify(case.get("summaryIn").unwrap())),
            );
        }
        let parsed = parse_drawing(input);
        if let Some(error) = str_of(case, "error") {
            checks += 1;
            match parsed {
                Err(found) if found.message() == error => {}
                other => fail(name, "error", format!("{other:?} vs {error}")),
            }
            continue;
        }
        let parsed = match parsed {
            Ok(parsed) => parsed,
            Err(error) => {
                fail(name, "parse", error.to_string());
                continue;
            }
        };
        checks += 8;
        shapes += parsed.shapes.len();
        if parsed.frontmatter != str_of(case, "frontmatter").unwrap() || parsed.notes != str_of(case, "notes").unwrap() {
            fail(name, "frontmatter/notes", format!("{:?} {:?}", parsed.frontmatter, parsed.notes));
        }
        if parsed.bounds != bounds(case.get("bounds")) {
            fail(name, "bounds", format!("{:?}", parsed.bounds));
        }
        let pages: Vec<Value> = parsed.pages.iter().map(|p| Value::from(vec![p.id.as_str(), p.index.as_str(), p.name.as_str()])).collect();
        if Some(pages.as_slice()) != case.get("pages").and_then(Value::as_array) {
            fail(name, "pages", format!("{:?}", parsed.pages));
        }
        let unknown: Vec<Value> = parsed.unknown.iter().map(|value| json::stringify(value).into()).collect();
        if Some(unknown.as_slice()) != case.get("unknown").and_then(Value::as_array) {
            fail(name, "unknown", format!("{unknown:?}"));
        }
        if parsed.shapes.len() as f64 != case.get("shapes").and_then(Value::as_f64).unwrap() {
            fail(name, "shape count", parsed.shapes.len().to_string());
        }
        let expected = str_of(case, "output").unwrap_or(input);
        let output = serialize_drawing(parsed.kept(), &parsed.shapes, &parsed.pages, &extras(case));
        if output != expected {
            fail(name, "serializeDrawing", first_difference(&output, expected));
        }
        let lines = record_lines(expected);
        for (shape, line) in parsed.shapes.iter().zip(&lines) {
            if inert(&shape_json(shape)) != *line {
                fail(name, "shapeJson", first_difference(&inert(&shape_json(shape)), line));
                break;
            }
        }
        // The cached path writes the same bytes, before and after an edit.
        let store: Vec<std::sync::Arc<Shape>> = parsed.shapes.iter().cloned().map(std::sync::Arc::new).collect();
        let mut cache = RecordCache::new();
        let cached = serialize_drawing_cached(parsed.kept(), &store, &parsed.pages, &extras(case), &mut cache);
        if cached != expected || serialize_drawing_cached(parsed.kept(), &store, &parsed.pages, &extras(case), &mut cache) != expected {
            fail(name, "cached serializeDrawing", String::new());
        }
        let summary = summary_of(expected, case, "measureOut");
        if &summary != case.get("summaryOut").unwrap() {
            fail(
                name,
                "drawingSummary(output)",
                format!("{} vs {}", json::stringify(&summary), json::stringify(case.get("summaryOut").unwrap())),
            );
        }
        let knowledge_out = str_of(case, "knowledgeOut").unwrap_or(knowledge_in);
        if knowledge_text(expected) != knowledge_out {
            fail(name, "knowledgeText(output)", first_difference(&knowledge_text(expected), knowledge_out));
        }
    }
    eprintln!("{} drawings, {shapes} shapes, {checks} checks, {} failures", cases.len(), failures.len());
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
}

/// Drawings built with the Rust API alone, for Electron to read back.
fn native_drawings() -> Vec<(String, String)> {
    let pages = vec![PageRecord::default_page(), PageRecord { id: new_shape_id("p"), index: "a1".into(), name: "Zweite Seite 😀".into() }];
    let base = |kind: ShapeKind, index: &str| Shape {
        id: new_shape_id("s"),
        index: index.into(),
        x: 12.5,
        y: -3.25,
        rotation: 0.,
        opacity: 1.,
        color: DrawColor::LightViolet,
        size: DrawSize::L,
        fill: DrawFill::Pattern,
        dash: DrawDash::Dotted,
        locked: false,
        groups: Vec::new(),
        frame: None,
        page: None,
        link: None,
        kind,
    };
    let frame = base(ShapeKind::Frame { w: 400., h: 300., name: "10".into() }, "a0");
    let mut shapes = vec![frame.clone()];
    for (i, geo) in GeoKind::ALL.iter().enumerate() {
        let mut shape = base(
            ShapeKind::Geo {
                geo: *geo,
                w: 40. + i as f64,
                h: 30.1,
                label: format!("{} [[Link {i}]] #tag{i} 50% `x`", geo.as_str()),
                font: DrawFont::ALL[i % 4],
                align: TextAlign::ALL[i % 3],
                vertical_align: TextAlign::End,
            },
            &format!("a{i}V"),
        );
        shape.rotation = round_angle(i as f64 * 0.7) % (std::f64::consts::PI * 2.);
        shape.opacity = if i % 3 == 0 { 0.5 } else { 1. };
        shape.color = DrawColor::ALL[i % 12];
        shape.size = DrawSize::ALL[i % 4];
        shape.fill = DrawFill::ALL[i % 4];
        shape.frame = (i % 2 == 0).then(|| frame.id.clone());
        shape.groups = if i % 5 == 0 { vec!["g1".into(), "outer".into()] } else { Vec::new() };
        shape.page = (i % 7 == 0).then(|| pages[1].id.clone());
        shape.link = (i % 4 == 0).then(|| link_from_input(&format!("Note {i}")).unwrap());
        shapes.push(shape);
    }
    let walk: Vec<f64> =
        (0..400).flat_map(|i| [round(i as f64 * 1.37), round((i as f64 * 0.3).sin() * 40.), (i % 10) as f64 / 10.]).collect();
    shapes.push(base(ShapeKind::Draw { points: walk.clone(), pen: true, closed: true }, "b0"));
    shapes.push(base(ShapeKind::Highlight { points: vec![0., 0., 0.5, 4000., 0., 0.5], pen: false }, "b1"));
    for (i, head) in Arrowhead::ALL.iter().enumerate() {
        let binding = Binding { id: frame.id.clone(), nx: 0.25, ny: 1., precise: i % 2 == 0 };
        shapes.push(base(
            ShapeKind::Arrow {
                dx: 100.,
                dy: -40.5,
                bend: i as f64 * 3.,
                start_head: *head,
                end_head: Arrowhead::ALL[6 - i],
                label: "→ arrow".into(),
                font: DrawFont::Mono,
                start: Some(binding.clone()),
                end: (i % 3 == 0).then_some(binding),
            },
            &format!("c{i}"),
        ));
    }
    shapes.push(base(ShapeKind::Line { points: vec![0., 0., 10.5, 20.25, -30., 1e-7], spline: Spline::Cubic }, "d0"));
    shapes.push(base(
        ShapeKind::Text {
            text: "# Title\n- [ ] task [[Plan]]\n日本語 #タグ\n```\ncode\n```".into(),
            w: 220.,
            h: 140.,
            font: DrawFont::Serif,
            align: TextAlign::End,
            auto_size: false,
            scale: 1.5,
        },
        "e0",
    ));
    shapes.push(base(
        ShapeKind::Note {
            text: "Sticky $x^2$ %% done".into(),
            w: NOTE_SIZE,
            h: NOTE_SIZE,
            font: DrawFont::Draw,
            align: TextAlign::Start,
            vertical_align: TextAlign::Start,
            scale: 1.,
        },
        "e1",
    ));
    shapes.push(base(ShapeKind::Image { w: 64., h: 48., src: "Attachments/picture 1.png".into() }, "f0"));
    let extras = SerializeExtras {
        bounds: Some([-20.123, -3.25, 512.456, 300.]),
        frames: vec![("10".into(), [12.5, -3.25, 400., 300.]), ("2".into(), [0., 0., 1., 1.])],
    };
    let unknown = vec![json::parse(r#"{"id":"future","type":"hologram","n":1e21,"m":-0,"s":"`%"}"#).unwrap()];
    let notes = "Notes written natively.\n";
    vec![
        (
            "native-all.md".into(),
            serialize_drawing(Kept { frontmatter: "---\ntags: [native]\n---\n", notes, unknown: &unknown }, &shapes, &pages, &extras),
        ),
        ("native-empty.md".into(), empty_drawing()),
        (
            "native-crlf.md".into(),
            serialize_drawing(
                Kept { frontmatter: "---\r\ndrawing: v1\r\n---\r\n", notes: "", unknown: &[] },
                &shapes[..3],
                &pages,
                &SerializeExtras::default(),
            ),
        ),
    ]
}

#[test]
#[ignore = "writes Rust-serialized drawings for `drawing-fixtures.mjs --verify`"]
fn write_rust_files() {
    let dir = std::path::PathBuf::from(std::env::var("DRAWING_RUST_OUT").unwrap_or_else(|_| "/tmp/drawing-rust-written".into()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut written = 0;
    let mut write = |file: &str, content: &str| {
        let parsed = parse_drawing(content).expect("Rust output parses");
        std::fs::write(dir.join(file), content).unwrap();
        let records: Vec<String> = parsed.shapes.iter().map(shape_json).collect();
        std::fs::write(dir.join(format!("{file}.records")), records.join("\n")).unwrap();
        written += 1;
    };
    for (i, case) in corpus().iter().enumerate() {
        let Ok(parsed) = parse_drawing(str_of(case, "input").unwrap()) else { continue };
        let output = serialize_drawing(parsed.kept(), &parsed.shapes, &parsed.pages, &extras(case));
        write(&format!("{i:03}-{}.md", str_of(case, "name").unwrap()), &output);
    }
    for (file, content) in native_drawings() {
        write(&file, &content);
    }
    eprintln!("wrote {written} drawings to {}", dir.display());
}
