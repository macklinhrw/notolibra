//! The engine on a generated book (the content of archive/electron/scripts/epub-fixture.py,
//! with a table, a list, an image and unsafe markup): pagination, positions
//! (CFIs through the real DOM), selection, highlights, word-beginning
//! emphasis, the memory budget and the network boundary.

use epub_engine::book::{Book, Place, Target};
use epub_engine::geometry::{Geometry, paginator_css};
use epub_engine::{Layout, open};
use std::path::{Path, PathBuf};

/// The fixture book in a folder of its own, removed when the test ends.
struct Fixture(PathBuf);

impl std::ops::Deref for Fixture {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(dir) = self.0.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

fn fixture() -> Fixture {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "epub-engine-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("fixture.epub");
    epub_engine::fixture::write(&path).unwrap();
    Fixture(path)
}

/// A generated book of another kind (`fixture::write_kind`).
fn fixture_kind(kind: &str) -> Fixture {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "epub-engine-test-{kind}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{kind}.epub"));
    epub_engine::fixture::write_kind(&path, kind).unwrap();
    Fixture(path)
}

fn book_at(path: &Path, width: f32, height: f32) -> Book {
    let (package, files, sizes) = open(path).unwrap();
    let (layout, geometry) = layout(width, height, false);
    Book::new(package, files, sizes, layout, geometry.columns)
}

#[test]
fn forced_breaks_start_chapters_on_new_pages() {
    let path = fixture_kind("breaks");
    let mut book = book_at(&path, 900., 700.);
    let chapter = book.chapter(0).unwrap();
    // Each heading after the first starts a page, through the stylesheet
    // (`page-break-before`, rewritten to a column break as the paginator
    // does) or an inline `break-before: column`.
    let mut tops = Vec::new();
    let mut stack = vec![chapter.doc.root_node().id];
    while let Some(id) = stack.pop() {
        let node = &chapter.doc.tree()[id];
        if node.element_data().is_some_and(|e| &*e.name.local == "h2") {
            let rect = chapter.doc.get_client_bounding_rect(id).unwrap();
            tops.push(rect.y as f32 - node.final_layout().margin.top);
        }
        stack.extend(node.children.iter().rev().copied());
    }
    assert_eq!(tops.len(), 3);
    for top in &tops[1..] {
        assert!(chapter.pages.iter().any(|page| (page.top - top).abs() < 0.5), "{top} not a page start: {:?}", chapter.pages);
    }
}

#[test]
fn long_words_are_hyphenated_in_layout_only() {
    let path = fixture_kind("breaks");
    let mut book = book_at(&path, 900., 700.);
    let chapter = book.chapter(0).unwrap();
    let laid: String = chapter.roots.iter().filter_map(|root| epub_engine::text_map::layout_text(&chapter.doc, root.node)).collect();
    if cfg!(target_os = "macos") {
        assert!(laid.contains('\u{AD}'), "no soft hyphens in {laid:.200}");
    }
    // The DOM and selections keep the book's text.
    let start = chapter.roots[1].node;
    let dom_text: String = chapter.doc.tree()[start].children.iter().filter_map(|&child| chapter.text(child)).collect();
    assert!(!dom_text.contains('\u{AD}'));
}

#[test]
fn right_to_left_sections_are_marked() {
    let path = fixture_kind("rtl");
    let mut book = book_at(&path, 1500., 900.);
    assert!(book.rtl(0));
    assert!(book.chapter(0).unwrap().pages.len() > 1);
    let fixture = fixture();
    let mut ltr = book_at(&fixture, 1500., 900.);
    assert!(!ltr.rtl(0));
}

#[test]
fn fixed_layout_pages_pair_into_spreads() {
    let path = fixture_kind("fixed");
    let mut book = book_at(&path, 1500., 900.);
    let spreads = epub_engine::book::fixed_spreads(&book.package);
    let pairs: Vec<(Option<usize>, Option<usize>, Option<usize>)> = spreads.iter().map(|s| (s.left, s.right, s.center)).collect();
    // The first page alone on the right, a centred plate, pairs around it.
    assert_eq!(
        pairs,
        vec![(None, Some(0), None), (Some(1), Some(2), None), (None, None, Some(3)), (Some(4), Some(5), None), (Some(6), None, None)]
    );
    // Landscape: a turn shows the next spread.
    let mut place = book.canonical(book.start());
    let mut seen = vec![place.section];
    while let Some(next) = book.next(place) {
        place = book.canonical(next);
        seen.push(place.section);
    }
    assert_eq!(seen, vec![0, 1, 3, 4, 6]);
    assert_eq!(book.previous(Place { section: 4, spread: 0 }).map(|p| book.canonical(p).section), Some(3));
    // Two pages side by side, fitted together and centred; one page keeps
    // the blank side's room.
    let pages = book.fixed_pages(Place { section: 1, spread: 0 });
    assert_eq!(pages.len(), 2);
    assert!((pages[0].x + pages[0].width - pages[1].x).abs() < 0.01, "{pages:?}");
    assert!((pages[0].height - 900.).abs() < 0.5 || (pages[0].width * 2. - 1500.).abs() < 0.5, "{pages:?}");
    let first = book.fixed_pages(Place { section: 0, spread: 0 });
    assert_eq!(first.len(), 1);
    assert!(first[0].x >= 1500. / 2. - 0.5, "{first:?}");
    assert_eq!(book.columns(Place { section: 1, spread: 0 }), vec![(1, 0), (2, 0)]);
    assert_eq!(book.render(Place { section: 1, spread: 0 }).len(), 2);
}

#[test]
fn fixed_layout_reads_right_to_left_and_one_page_in_portrait() {
    let path = fixture_kind("fixed-rtl");
    let mut book = book_at(&path, 1500., 900.);
    let spreads = epub_engine::book::fixed_spreads(&book.package);
    assert_eq!((spreads[0].left, spreads[0].right), (Some(0), None));
    assert_eq!((spreads[1].left, spreads[1].right), (Some(2), Some(1)));
    // Reading order: the right page first.
    assert_eq!(book.canonical(Place { section: 2, spread: 0 }).section, 1);
    // Portrait: one page at a time, both sides of a spread in turn.
    let mut tall = book_at(&path, 700., 1000.);
    assert!(tall.portrait());
    assert_eq!(tall.next(Place { section: 1, spread: 0 }), Some(Place { section: 2, spread: 0 }));
    assert_eq!(tall.fixed_pages(Place { section: 1, spread: 0 }).len(), 1);
}

fn layout(width: f32, height: f32, bionic: bool) -> (Layout, Geometry) {
    let geometry = Geometry::new(width, height, 680., 1);
    let colors = epub::preferences::ReaderColors {
        bg: "rgb(10 11 17)".into(),
        text: "rgb(218 218 218)".into(),
        link: "rgb(130 170 255)".into(),
        selection: "rgb(60 70 110)".into(),
        scheme: "dark".into(),
    };
    let prefs = epub::preferences::ReaderPreferences { bionic, ..Default::default() };
    let (before, after) = paginator_css(&geometry);
    let layout = Layout {
        column_width: geometry.column_width,
        column_height: geometry.container_height,
        scale: 1.,
        before_css: before,
        after_css: format!("{}\n{after}", epub::preferences::book_styles(&colors, &prefs)),
        bionic: bionic.then_some(prefs.bionic_strength),
        dark: true,
        container: (geometry.width, geometry.height),
    };
    (layout, geometry)
}

fn book(path: &Path, bionic: bool) -> Book {
    let (package, files, sizes) = open(path).unwrap();
    let (layout, geometry) = layout(900., 700., bionic);
    Book::new(package, files, sizes, layout, geometry.columns)
}

#[test]
fn pages_cover_the_section_and_positions_round_trip() {
    let path = fixture();
    let mut book = book(&path, false);
    assert_eq!(book.package.title, "The Art of Paying Attention");
    let spreads = book.spreads(0);
    assert!(spreads > 2, "{spreads}");
    let height = book.layout.column_height;
    let chapter = book.chapter(0).unwrap();
    for pair in chapter.pages.windows(2) {
        assert!(pair[0].bottom <= pair[1].top + 0.01, "{pair:?}");
    }
    assert!(chapter.pages.iter().all(|p| p.bottom - p.top <= height + 0.01));
    // Every spread's start leads back to it.
    for spread in 0..spreads {
        let place = Place { section: 0, spread };
        let info = book.info(place);
        assert!(info.cfi.starts_with("epubcfi(/6/2!/4"), "{}", info.cfi);
        assert_eq!(book.resolve(&Target::Cfi(info.start.clone())), Some(place), "spread {spread}: {}", info.cfi);
        assert_eq!(info.page, spread + 1);
        assert_eq!(info.pages, spreads);
    }
    // The first page starts at the heading, wholly visible (as foliate's
    // `getVisibleRange` accepts it).
    let first = book.info(Place { section: 0, spread: 0 });
    assert_eq!(first.start, "epubcfi(/6/2!/4/2)");
    assert_eq!(first.chapter, "Beginning with attention");
    assert!(first.opening.starts_with("Beginning with attention Chapter 1 begins here. Reading is"), "{}", first.opening);
    // Section-level CFIs and hrefs.
    assert_eq!(book.resolve(&Target::Cfi("epubcfi(/6/4)".into())), Some(Place { section: 1, spread: 0 }));
    assert_eq!(book.resolve(&Target::Href("OEBPS/two.xhtml".into())), Some(Place { section: 1, spread: 0 }));
    // A fraction lands in the right section.
    let last = book.resolve(&Target::Fraction(0.99)).unwrap();
    assert_eq!(last.section, 2);
}

#[test]
fn selections_become_cfis_that_resolve_to_the_same_text() {
    let path = fixture();
    let mut book = book(&path, false);
    let place = Place { section: 0, spread: 1 };
    let pages = book.spread_pages(place);
    let chapter = book.chapter(0).unwrap();
    let slice = chapter.pages[pages[0]];
    // A word in the middle of the page.
    let root = chapter.roots.iter().find(|r| r.lines.first().is_some_and(|l| l.0 > slice.top + 50.)).unwrap().clone();
    let (x, y) = (root.x + 60., root.lines[0].0 + 5.);
    let (start, end) = chapter.word_at(x, y).expect("a word");
    let word = chapter.range_text(start, end, "\n");
    assert!(!word.trim().is_empty() && !word.contains(' '), "{word:?}");
    let cfi = book.range_cfi(0, start, end).unwrap();
    assert!(cfi.contains(','), "{cfi}");
    // Resolving it gives the same DOM range, text and place.
    let (section, local) = book.package.resolve_cfi(&cfi).unwrap();
    assert_eq!(section, 0);
    let chapter = book.chapter(0).unwrap();
    let (a, b) = epub::cfi::to_range(&epub_engine::dom::ChapterDom(&chapter.doc), &local).unwrap();
    let a = chapter.text_boundary(a, true).unwrap();
    let b = chapter.text_boundary(b, false).unwrap();
    assert_eq!(chapter.range_text(a, b, "\n"), word);
    assert_eq!(book.resolve(&Target::Cfi(epub::cfi::collapse_str(&cfi, false))), Some(place));
    // Highlight rectangles cover it on its page.
    let rects = book.range_rects(place, &[cfi.clone()]);
    assert_eq!(rects.len(), 1);
    let (_, placed) = &rects[0];
    assert!(!placed.is_empty() && placed.iter().all(|(column, r)| *column == 0 && r.width > 0. && r.y >= 0.), "{placed:?}");
    // A selection across paragraphs reads with a line break between them.
    let chapter = book.chapter(0).unwrap();
    let second = chapter.roots.iter().find(|r| r.lines.first().is_some_and(|l| l.0 > root.lines.last().unwrap().1)).unwrap().clone();
    let from = chapter.position_at(root.x + 5., root.lines[0].0 + 5.).unwrap();
    let to = chapter.position_at(second.x + 40., second.lines[0].0 + 5.).unwrap();
    let text = chapter.range_text(from, to, "\n");
    assert!(text.contains('\n'), "{text:?}");
}

#[test]
fn emphasis_keeps_every_cfi() {
    let path = fixture();
    let mut plain = book(&path, false);
    let mut bold = book(&path, true);
    for spread in 0..3 {
        let place = Place { section: 0, spread };
        let a = plain.info(place);
        let b = bold.info(place);
        assert_eq!(a.start, b.start, "spread {spread}");
    }
    // The emphasised document has wrappers, and a CFI made in it names the
    // same passage as in the plain one.
    let chapter = bold.chapter(0).unwrap();
    let wrappers = chapter.doc.tree().len();
    assert!(wrappers > plain.chapter(0).unwrap().doc.tree().len());
    let chapter = bold.chapter(0).unwrap();
    let root = chapter.roots[3].clone();
    let (start, end) = chapter.word_at(root.x + 80., root.lines[0].0 + 5.).unwrap();
    let word = chapter.range_text(start, end, "\n");
    let cfi = bold.range_cfi(0, start, end).unwrap();
    let (_, local) = plain.package.resolve_cfi(&cfi).unwrap();
    let chapter = plain.chapter(0).unwrap();
    let (a, b) = epub::cfi::to_range(&epub_engine::dom::ChapterDom(&chapter.doc), &local).unwrap();
    let (a, b) = (chapter.text_boundary(a, true).unwrap(), chapter.text_boundary(b, false).unwrap());
    assert_eq!(chapter.range_text(a, b, "\n"), word);
}

#[test]
fn book_content_stays_inert_and_offline() {
    let path = fixture();
    let mut book = book(&path, false);
    for section in 0..3 {
        let _ = book.spreads(section);
    }
    let refused = book.net().refused();
    // Asked for while parsing, refused: nothing outside the book loads.
    assert!(refused.iter().any(|u| u.contains("epub-test.invalid/pixel")), "{refused:?}");
    assert!(refused.iter().all(|u| u.starts_with("https://epub-test.invalid/")), "{refused:?}");
    let chapter = book.chapter(0).unwrap();
    let mut names = Vec::new();
    let mut stack = vec![chapter.doc.root_node().id];
    while let Some(id) = stack.pop() {
        let node = &chapter.doc.tree()[id];
        if let Some(element) = node.element_data() {
            names.push(element.name.local.to_string());
        }
        stack.extend(node.children.iter().copied());
    }
    for forbidden in ["script", "iframe", "form", "input"] {
        assert!(!names.iter().any(|n| n == forbidden), "{forbidden} in {names:?}");
    }
}

#[test]
fn far_sections_are_evicted() {
    let path = fixture();
    let mut book = book(&path, false);
    for round in 0..3 {
        for section in 0..3 {
            let _ = book.spreads(section);
            assert!(book.loaded().len() <= epub_engine::book::SECTION_BUDGET, "round {round}");
        }
    }
}

#[test]
fn text_maps_round_trip() {
    let path = fixture();
    let mut book = book(&path, false);
    let chapter = book.chapter(0).unwrap();
    let mut checked = 0;
    for (root, map) in &chapter.maps {
        let text = epub_engine::text_map::layout_text(&chapter.doc, *root).unwrap();
        for node in &map.nodes {
            let source = chapter.text(node.node).unwrap();
            for (unit, c) in source.encode_utf16().enumerate() {
                if char::from_u32(c as u32).is_some_and(|c| c.is_whitespace()) {
                    continue;
                }
                let byte = map.to_layout(node.node, unit).unwrap();
                assert_eq!(text[byte..].chars().next().map(|c| c as u32), Some(c as u32));
                assert_eq!(map.to_dom(byte), Some((node.node, unit)));
                checked += 1;
            }
        }
    }
    assert!(checked > 1000, "{checked}");
}

#[test]
fn the_worker_renders_neighbours_ahead() {
    use epub_engine::worker::{Command, Event, Worker};
    use std::sync::mpsc::channel;
    use std::time::Duration;
    let path = fixture();
    let (layout, geometry) = layout(900., 700., false);
    let (sender, events) = channel();
    let open_path = path.to_path_buf();
    let worker = Worker::spawn(
        move || open(&open_path),
        move |event| {
            let _ = sender.send(event);
        },
    );
    worker.send(Command::Open { position: None, layout, columns: geometry.columns });
    let mut current = None;
    let mut neighbours = std::collections::HashSet::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let mut turns = 0;
    while std::time::Instant::now() < deadline && turns < 12 {
        match events.recv_timeout(Duration::from_secs(5)) {
            Ok(Event::Current(spread)) => current = Some(*spread),
            Ok(Event::Neighbor(spread)) => {
                neighbours.insert(spread.place);
            }
            Ok(_) => {}
            Err(_) => break,
        }
        // Turn as the reader does once the next spread is ready.
        if let Some(next) = current.as_ref().and_then(|c| c.next).filter(|n| neighbours.contains(n)) {
            worker.send(Command::Shown(next));
            let mut shown = current.take().unwrap();
            shown.place = next;
            shown.next = Some(Place { section: next.section, spread: next.spread + 1 });
            // The worker answers with the next neighbour, not a new current.
            current = Some(shown);
            turns += 1;
        }
    }
    assert!(turns >= 3, "only {turns} turns had their next spread ready");
}

/// Text in a system face (Charter, the default) goes to the UI as glyph
/// runs; a page needs a picture only for what else it shows.
#[cfg(target_os = "macos")]
#[test]
fn text_leaves_the_picture_when_its_face_is_a_system_one() {
    let path = fixture();
    let mut book = book(&path, false);
    let first = book.render(Place { section: 0, spread: 0 });
    assert!(first.iter().all(|page| !page.text.is_empty()), "no text runs");
    assert!(first.iter().all(|page| page.picture.is_none()), "a text page made a picture");
    assert!(first[0].text.iter().any(|run| run.face.family == "Charter"), "{:?}", first[0].text.first().map(|r| &r.face));
    // The last spread holds the table's borders and the SVG image.
    let last = book.spreads(0) - 1;
    let end = book.render(Place { section: 0, spread: last });
    assert!(end.iter().any(|page| page.picture.is_some()), "the image page has no picture");
    // Pictures only, when asked.
    book.text = false;
    let pictures = book.render(Place { section: 0, spread: 0 });
    assert!(pictures.iter().all(|page| page.picture.is_some() && page.text.is_empty()));
}

/// Each spread's glyph count, rendered.
fn glyph_counts(book: &mut Book, section: usize) -> Vec<usize> {
    (0..book.spreads(section))
        .map(|spread| {
            book.render(Place { section, spread }).iter().map(|page| page.text.iter().map(|run| run.glyphs.len()).sum::<usize>()).sum()
        })
        .collect()
}

#[test]
fn narrowing_keeps_every_page_drawn() {
    // November 14, 2026: after a wide layout, a narrower one left the later
    // pages blank but for their hyphens: Blitz culled the paint against
    // each box's overflow from the wider (shorter) layout. At a Retina
    // scale, as the app draws.
    let retina = |width: f32| {
        let (mut layout, geometry) = layout(width, 700., false);
        layout.scale = 2.;
        (layout, geometry.columns)
    };
    let path = fixture();
    let (package, files, sizes) = open(&path).unwrap();
    let (wide, columns) = retina(900.);
    let mut book = Book::new(package, files, sizes, wide, columns);
    let _ = glyph_counts(&mut book, 0);
    let (narrow, columns) = retina(360.);
    book.set_layout(narrow.clone(), columns);
    let resized = glyph_counts(&mut book, 0);
    let (package, files, sizes) = open(&path).unwrap();
    let mut fresh = Book::new(package, files, sizes, narrow, columns);
    assert_eq!(resized, glyph_counts(&mut fresh, 0));
}

#[test]
fn highlights_reach_the_end_of_lines_they_run_past() {
    // November 14, 2026: justified lines' highlights stopped short, the
    // first line before its hyphen and middle lines at their width before
    // justification.
    let path = fixture();
    let mut book = book_at(&path, 360., 700.);
    let chapter = book.chapter(0).unwrap();
    let root = chapter.roots.iter().find(|r| r.lines.len() >= 4).expect("a paragraph of four lines").clone();
    let from = chapter.position_at(root.x + root.width / 2., root.lines[0].0 + 5.).unwrap();
    let to = chapter.position_at(root.x + 20., root.lines[3].0 + 5.).unwrap();
    let rects = chapter.range_rects(from, to);
    assert_eq!(rects.len(), 4, "{rects:?}");
    // The paragraph is justified: lines it runs past end at the column's edge.
    for rect in &rects[..3] {
        assert!((rect.x + rect.width - (root.x + root.width)).abs() < 1., "{rect:?} vs {}", root.x + root.width);
    }
}
