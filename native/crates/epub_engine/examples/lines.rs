//! Each section's laid-out lines, as JSON, to compare line breaks with the
//! Electron reader's (`EPUB_LINES=` in archive/electron/scripts/native-editor/capture-electron-epub.mjs):
//! `cargo run -p epub_engine --example lines -- <book.epub> <out.json> [width] [height] [sections]`
//! with the reader's default preferences at a pane of `width` × `height`
//! (1556 × 960 is the checks' maximized pane). `sections` is a
//! comma-separated list of spine indices (default: all).
use epub_engine::Layout;
use epub_engine::book::Book;
use epub_engine::geometry::{Geometry, paginator_css};
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = std::path::Path::new(&args[1]);
    let out = &args[2];
    let width: f32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1556.);
    let height: f32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(960.);
    let (package, files, sizes) = epub_engine::open(path).expect("open");
    let prefs = epub::preferences::ReaderPreferences::default();
    let columns = epub::preferences::spread_columns(width, &prefs);
    let geometry = Geometry::new(width, height, prefs.width.pixels(), columns);
    let colors = epub::preferences::ReaderColors {
        bg: "rgb(10 11 17)".into(),
        text: "rgb(218 218 218)".into(),
        link: "rgb(130 170 255)".into(),
        selection: "rgb(60 70 110)".into(),
        scheme: "dark".into(),
    };
    let (before, after) = paginator_css(&geometry);
    let layout = Layout {
        column_width: geometry.column_width,
        column_height: geometry.container_height,
        scale: 2.,
        before_css: before,
        after_css: format!("{}\n{after}", epub::preferences::book_styles(&colors, &prefs)),
        bionic: None,
        dark: true,
        container: (geometry.width, geometry.height),
    };
    eprintln!("column width {} (gap {}), {} columns", geometry.column_width, geometry.gap, geometry.columns);
    let mut book = Book::new(package, files, sizes, layout, geometry.columns);
    let count = book.section_count();
    let sections: Vec<usize> = match args.get(5) {
        Some(list) => list.split(',').filter_map(|s| s.parse().ok()).collect(),
        None => (0..count).collect(),
    };
    let mut result = serde_json::Map::new();
    for section in sections {
        let started = Instant::now();
        let Some(chapter) = book.chapter(section) else { continue };
        let laid = started.elapsed().as_secs_f64() * 1e3;
        let mut lines = Vec::new();
        // Room left on each line (CSS px), before justification.
        let mut slack = Vec::new();
        for root in &chapter.roots {
            let Some(text) = epub_engine::text_map::layout_text(&chapter.doc, root.node) else { continue };
            let Some(layout) = chapter.doc.tree()[root.node].element_data().and_then(|data| data.inline_layout_data.as_ref()) else {
                continue;
            };
            for line in layout.layout.lines() {
                let range = line.text_range();
                let line_text = text.get(range).unwrap_or("").replace(['\u{AD}', '\u{2060}'], "");
                let line_text = line_text.split_whitespace().collect::<Vec<_>>().join(" ");
                if !line_text.is_empty() {
                    let metrics = line.metrics();
                    let scale = layout.layout.scale();
                    slack.push(serde_json::json!(
                        ((metrics.inline_max_coord - metrics.inline_min_coord - metrics.indent - metrics.advance
                            + metrics.hanging_advance)
                            / scale
                            * 100.)
                            .round()
                            / 100.
                    ));
                    lines.push(serde_json::Value::String(line_text));
                }
            }
        }
        eprintln!("section {section}: {} lines, {} pages, laid out in {laid:.1} ms", lines.len(), chapter.pages.len());
        result.insert(section.to_string(), serde_json::json!({ "lines": lines, "slack": slack, "pages": chapter.pages.len(), "ms": laid }));
    }
    eprintln!("hyphenation hook: {:.1} ms", epub_engine::hyphenate::HOOK_NANOS.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1e6);
    std::fs::write(out, serde_json::to_string(&result).unwrap()).unwrap();
}
