//! Renders a drawing with every kind of shape: previews, PNG and SVG export.
use drawing::format::parse_drawing;
use drawing::preview::{export_svg, render_preview};
use drawing::render::PaintCache;
use std::sync::Arc;

pub const SAMPLE: &str = r##"---
drawing: v1
---
%%
```drawing
{"version":1,"shapes":[
{"id":"a1","type":"geo","index":"a1","x":0,"y":0,"color":"blue","size":"m","fill":"semi","dash":"draw","geo":"rectangle","w":200,"h":120,"font":"draw","align":"middle","verticalAlign":"middle","label":"**Bold** label"}
,{"id":"a2","type":"geo","index":"a2","x":240,"y":0,"color":"red","size":"l","fill":"pattern","dash":"draw","geo":"ellipse","w":160,"h":120,"font":"draw","align":"middle","verticalAlign":"middle","label":""}
,{"id":"a3","type":"geo","index":"a3","x":440,"y":0,"color":"green","size":"m","fill":"solid","dash":"dashed","geo":"star","w":120,"h":120,"font":"sans","align":"middle","verticalAlign":"middle","label":"Star"}
,{"id":"a4","type":"arrow","index":"a4","x":100,"y":180,"color":"black","size":"m","dash":"draw","dx":300,"dy":40,"bend":40,"startHead":"dot","endHead":"triangle","font":"draw","label":"an arrow"}
,{"id":"a5","type":"draw","index":"a5","x":0,"y":260,"color":"violet","size":"l","fill":"none","dash":"draw","pen":false,"points":[0,0,0.5,20,10,0.5,40,30,0.5,60,25,0.5,90,40,0.5,120,10,0.5,150,30,0.5]}
,{"id":"a6","type":"text","index":"a6","x":200,"y":260,"color":"yellow","size":"m","w":300,"h":120,"font":"draw","align":"start","autoSize":true,"scale":1,"text":"# Heading\n- [x] done task\n- item with `code` and ==mark==\nmath $x^2+\\frac{a}{b}$ [[Link]] #tag"}
,{"id":"a7","type":"note","index":"a7","x":540,"y":200,"color":"yellow","size":"m","w":200,"h":200,"font":"draw","align":"middle","verticalAlign":"middle","scale":1,"text":"Sticky note"}
,{"id":"a8","type":"frame","index":"a8","x":-20,"y":430,"color":"black","size":"m","w":400,"h":160,"name":"Frame 1"}
,{"id":"a9","type":"line","index":"a9","x":0,"y":460,"color":"orange","size":"m","dash":"dotted","spline":"cubic","points":[0,0,100,80,200,0,300,90,500,40],"frame":"a8"}
,{"id":"b1","type":"highlight","index":"b1","x":20,"y":520,"color":"yellow","size":"m","pen":false,"points":[0,0,0.5,100,5,0.5,200,0,0.5]}
]}
```
%%
"##;

#[test]
fn renders_every_shape_kind() {
    let cache = PaintCache::new();
    let pixmap = render_preview(SAMPLE, 960, None, &cache, &|_| None).unwrap();
    if let Ok(dir) = std::env::var("DRAWING_RENDER_OUT") {
        std::fs::write(format!("{dir}/sample.png"), canvas_core::raster::encode_png(&pixmap)).unwrap();
    }
    assert!((960..=961).contains(&pixmap.width()) && pixmap.height() > 400, "{}x{}", pixmap.width(), pixmap.height());
    let painted = pixmap.data().iter().filter(|p| p.a > 0).count();
    assert!(painted > 50_000, "{painted}");
    // The frame alone, cropped to its edges.
    let frame = render_preview(SAMPLE, 480, Some("Frame 1"), &cache, &|_| None).unwrap();
    assert!((480..=481).contains(&frame.width()));
    assert!((192..=193).contains(&frame.height()));
    let shapes: Vec<_> = parse_drawing(SAMPLE).unwrap().shapes.into_iter().map(Arc::new).collect();
    let svg = export_svg(&shapes, true, &cache, &|_| None).unwrap();
    assert!(
        svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\"")
            && svg.contains("<clipPath id=\"clip-a8\">")
            && svg.contains("pattern id=\"hatch0\"")
    );
    assert!(svg.contains("Sticky note") && svg.contains("&#39;Shantell Sans&#39;"));
}

/// Paint and tile costs for 5,000 strokes (`cargo test -p drawing --release --test render -- --ignored --nocapture`).
#[test]
#[ignore]
fn timings_for_five_thousand_strokes() {
    use drawing::model::{DrawColor, DrawDash, DrawFill, DrawSize, Shape, ShapeKind};
    use std::time::Instant;
    let keys = canvas_core::fractional::generate_n_keys_between(None, None, 5000).unwrap();
    let mut seed = 1u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % 1000) as f64 / 1000.0
    };
    let shapes: Vec<Arc<Shape>> = (0..5000)
        .map(|i| {
            let mut points = Vec::new();
            let (mut x, mut y) = (0.0, 0.0);
            for _ in 0..40 {
                points.extend([x, y, 0.5]);
                x += next() * 6.0 - 1.0;
                y += next() * 6.0 - 3.0;
            }
            Arc::new(Shape {
                id: format!("s{i}"),
                index: keys[i].clone(),
                x: (i % 100) as f64 * 70.0,
                y: (i / 100) as f64 * 70.0,
                rotation: 0.0,
                opacity: 1.0,
                color: DrawColor::ALL[i % 12],
                size: DrawSize::M,
                fill: DrawFill::None,
                dash: DrawDash::Draw,
                locked: false,
                groups: vec![],
                frame: None,
                page: None,
                link: None,
                kind: ShapeKind::Draw { points, pen: false, closed: false },
            })
        })
        .collect();
    let cache = PaintCache::new();
    let started = Instant::now();
    for shape in &shapes {
        cache.get(shape, &drawing::model::DARK_PALETTE);
    }
    println!("paint 5,000 strokes: {:.1} ms", started.elapsed().as_secs_f64() * 1000.0);
    for (label, scale, rect) in [
        ("tile at fit (all shapes)", 0.073, canvas_core::geom::Rect { x: 0.0, y: 0.0, w: 7000.0, h: 3500.0 }),
        ("tile at 100%", 2.0, canvas_core::geom::Rect { x: 0.0, y: 0.0, w: 256.0, h: 256.0 }),
    ] {
        let started = Instant::now();
        let pixmap = drawing::render::render_view(
            &shapes,
            rect,
            scale,
            512,
            512,
            None,
            &drawing::model::DARK_PALETTE,
            &cache,
            &|_| None,
            &Default::default(),
        );
        println!("{label}: {:.1} ms ({} px)", started.elapsed().as_secs_f64() * 1000.0, pixmap.width());
    }
}

/// The Electron-written drawings of the editor's embed fixture render as previews.
#[test]
fn electron_written_drawings_render() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/embeds/Drawings");
    let cache = PaintCache::new();
    let sketch = std::fs::read_to_string(format!("{dir}/Sketch.md")).unwrap();
    let pixmap = render_preview(&sketch, 960, None, &cache, &|_| None).unwrap();
    assert!(pixmap.data().iter().filter(|p| p.a > 0).count() > 1000);
    let summary = note_model::embeds::drawing_summary(&sketch).unwrap();
    assert!(summary.width > 0.0);
    let empty = std::fs::read_to_string(format!("{dir}/Empty sketch.md")).unwrap();
    assert!(render_preview(&empty, 480, None, &cache, &|_| None).is_ok());
}
