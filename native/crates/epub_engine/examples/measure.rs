//! Opens a book, renders spreads and times each step; saves pictures.
//! `cargo run -p epub_engine --release --example measure -- <book.epub> [out-prefix] [width] [height] [columns]`
use epub_engine::book::{Book, Place, Target};
use epub_engine::geometry::{Geometry, paginator_css};
use epub_engine::{Layout, paint};
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args[1] == "--fixture" {
        epub_engine::fixture::write(std::path::Path::new(&args[2])).expect("write");
        return;
    }
    // `--fixture-kind rtl|fixed|fixed-rtl|breaks <path>`: the generated hard books.
    if args[1] == "--fixture-kind" {
        epub_engine::fixture::write_kind(std::path::Path::new(&args[3]), &args[2]).expect("write");
        return;
    }
    let path = std::path::Path::new(&args[1]);
    let out = args.get(2).cloned().unwrap_or("/tmp/epub-shots/engine".into());
    let width: f32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1200.);
    let height: f32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(900.);
    let columns: usize = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(1);
    let started = Instant::now();
    let (package, files, sizes) = epub_engine::open(path).expect("open");
    let opened = started.elapsed();
    let geometry = Geometry::new(width, height, 680., columns);
    let colors = epub::preferences::ReaderColors {
        bg: "rgb(10 11 17)".into(),
        text: "rgb(218 218 218)".into(),
        link: "rgb(130 170 255)".into(),
        selection: "rgb(60 70 110)".into(),
        scheme: "dark".into(),
    };
    let prefs = epub::preferences::ReaderPreferences::default();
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
    let mut book = Book::new(package, files, sizes, layout, geometry.columns);
    // Whole pages as pictures, to look at; `TEXT=1` measures the split.
    book.text = std::env::var("TEXT").is_ok();
    let start = book.start();
    let t = Instant::now();
    let spreads = book.spreads(start.section);
    let laid = t.elapsed();
    let t = Instant::now();
    let pages = book.render(start);
    let rendered = t.elapsed();
    let info = book.info(start);
    for (i, page) in pages.iter().enumerate() {
        println!(
            "  column {i}: picture {}, {} text runs ({} glyphs)",
            page.picture.is_some(),
            page.text.len(),
            page.text.iter().map(|r| r.glyphs.len()).sum::<usize>()
        );
    }
    println!(
        "{}: open {:.1} ms, first section layout {:.1} ms ({spreads} spreads), first spread render {:.1} ms, total to first page {:.1} ms",
        path.display(),
        opened.as_secs_f64() * 1e3,
        laid.as_secs_f64() * 1e3,
        rendered.as_secs_f64() * 1e3,
        started.elapsed().as_secs_f64() * 1e3
    );
    println!("  info: page {}/{}, fraction {:.4}, chapter {:?}, cfi {}", info.page, info.pages, info.fraction, info.chapter, info.cfi);
    println!("  opening: {}", info.opening);
    for (i, page) in pages.iter().filter_map(|p| p.picture.as_ref()).enumerate() {
        let rgba = paint::over_color(page, [10, 11, 17]);
        image::save_buffer(format!("{out}-0-{i}.png"), &rgba, page.width, page.height, image::ColorType::Rgba8).unwrap();
    }
    // Turn a few pages and time them; check CFI round trips.
    let mut place = start;
    let mut times = Vec::new();
    for n in 1..=8 {
        let Some(next) = book.next(place) else { break };
        let t = Instant::now();
        let pages = book.render(next);
        let info = book.info(next);
        times.push(t.elapsed().as_secs_f64() * 1e3);
        let back = book.resolve(&Target::Cfi(info.start.clone()));
        println!(
            "  spread {n}: {:?} page {}/{} {:.1} ms; start resolves to {:?}{}",
            next,
            info.page,
            info.pages,
            times.last().unwrap(),
            back,
            if back == Some(next) { String::new() } else { format!("  MISMATCH start {} cfi {}", info.start, info.cfi) }
        );
        if n <= 2 {
            for (i, page) in pages.iter().filter_map(|p| p.picture.as_ref()).enumerate() {
                let rgba = paint::over_color(page, [10, 11, 17]);
                image::save_buffer(format!("{out}-{n}-{i}.png"), &rgba, page.width, page.height, image::ColorType::Rgba8).unwrap();
            }
        }
        place = next;
    }
    let _ = Place { section: 0, spread: 0 };
    if let Ok(section) = std::env::var("PAGES") {
        let section: usize = section.parse().unwrap();
        let chapter = book.chapter(section).unwrap();
        println!("  section {section} pages {:?} content {}", chapter.pages, chapter.content_height);
        for root in chapter.roots.iter().rev().take(3) {
            println!("   root lines {:?}", root.lines.last());
        }
    }
    // Relayout cost: a new width.
    let g2 = Geometry::new(width - 100., height, 680., columns);
    let mut l2 = book.layout.clone();
    l2.column_width = g2.column_width;
    let t = Instant::now();
    book.set_layout(l2, g2.columns);
    let spreads2 = book.spreads(place.section);
    println!("  relayout after resize: {:.1} ms ({spreads2} spreads)", t.elapsed().as_secs_f64() * 1e3);
    println!("  refused network: {:?}", book.net().refused());
    println!("  loaded sections: {:?}", book.loaded());
}
