//! The PDF pane's off-screen check (`NOTOLIBRA_CAPTURE=<dir/native.png>
//! NOTOLIBRA_PDF_TEST=<steps>`), in a hidden window over a scratch vault
//! (`/tmp/notolibra-pdf-test-<pid>`), with copies going to a log instead of
//! the clipboard (`super::COPY_LOG`). Nothing real is opened or written.
//!
//! The vault holds `Reading.pdf` (the Electron tests' fixture,
//! `scripts/pdf-fixture.mjs`, byte for byte), `Links.pdf` (the same pages
//! with a link to page 3 and a web link), `Welcome.md` linking them, and a
//! large PDF when `NOTOLIBRA_PDF_BIG` names one (copied in).
//!
//! Steps (comma-separated; `all` runs the first group):
//! - `open`: Files opens Reading.pdf; three pages, the first drawn; a note's
//!   link with `#page=2` shows page 2 in the same pane.
//! - `zoom`: the zoom field, ⌘+, ⌘−, ⌘0, presets and a pinch, keeping the
//!   top-left point; latencies until the view is sharp again.
//! - `search`: ⌘F, a query, its matches and the selected one, next/previous.
//! - `select`: a drag over "A useful passage on page 2."; its passage tuple
//!   (`selection=2,0,2,27`), the automatic copy, Copy quote and Copy link.
//! - `links`: a click on Links.pdf's internal link (page 3) and its web
//!   link (asked of the workspace), the outline's "Chapter two".
//! - `annotate`: Annotate in note with the selection writes a note whose
//!   source link the pane then paints as a highlight; reopening the PDF
//!   restores it with the page and zoom.
//! - `sidebar`: thumbnails, outline and linked annotations; the resize edge.
//! - `shots`: pictures for comparison with
//!   `scripts/native-editor/capture-electron-pdf.mjs`.
//! - `perf` (with `NOTOLIBRA_PDF_BIG`): time to first page, a fling's frame
//!   intervals at a simulated 120 Hz, zoom re-render latency, memory.
//!
//! Each check logs `pdf: PASS` or `pdf: FAIL`, then a summary.

use super::{PdfPane, COPY_LOG};
use crate::capture::mac;
use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-pdf-test-{}", std::process::id()))
}

/// `pdfFixture()` from scripts/pdf-fixture.mjs, byte for byte; with
/// `links`, page 1 also carries a link to page 3 and a web link.
pub fn fixture(links: bool) -> Vec<u8> {
    let mut objects: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R /Outlines 11 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R 5 0 R 7 0 R] /Count 3 >>".into(),
    ];
    for page in 1..=3 {
        let content_id = objects.len() + 2;
        let annots = if links && page == 1 { " /Annots [13 0 R 14 0 R]" } else { "" };
        objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 9 0 R >> /XObject << /Image 10 0 R >> >> /Contents {content_id} 0 R{annots} >>"));
        let stream = format!("BT /F1 24 Tf 60 710 Td (Reading and remembering - {page}) Tj /F1 16 Tf 0 -60 Td (A useful passage on page {page}.) Tj 0 -30 Td (Knowledge grows through connections.) Tj 0 -40 Td (Copy a quote and return to its source.) Tj ET q 240 0 0 140 60 350 cm /Image Do Q");
        objects.push(format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()));
    }
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
    let image = "FFFFFFFF55555588FF000000>";
    objects.push(format!("<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length {} >>\nstream\n{image}\nendstream", image.len()));
    objects.push("<< /Type /Outlines /First 12 0 R /Last 12 0 R /Count 1 >>".into());
    objects.push("<< /Title (Chapter two) /Parent 11 0 R /Dest [5 0 R /Fit] >>".into());
    if links {
        // Over "Knowledge grows through connections." and "Copy a quote…".
        objects.push("<< /Type /Annot /Subtype /Link /Rect [58 616 340 636] /Border [0 0 0] /Dest [7 0 R /XYZ 0 792 null] >>".into());
        objects.push("<< /Type /Annot /Subtype /Link /Rect [58 576 330 596] /Border [0 0 0] /A << /S /URI /URI (https://example.com/source) >> >>".into());
    }
    let mut body = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(body.len());
        body.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let xref = body.len();
    body.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1));
    for offset in offsets {
        body.push_str(&format!("{offset:010} 00000 n \n"));
    }
    body.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1));
    body.into_bytes()
}

/// A note highlighting page 2's passage in red, as Electron's capture's.
const ANNOTATIONS: &str = "# Annotations\n\n> A useful passage on page 2.\n\n[[/Reading.pdf#page=2&selection=2,0,2,27&color=Red|p.2]]\n";

const WELCOME: &str = "# Reading notes\n\n[[Reading.pdf#page=2|Open PDF]]\n\n[[Links.pdf]]\n\nQuotes go here.\n";

/// Writes the check's vault and returns it.
pub fn scratch_vault() -> PathBuf {
    let vault = scratch_dir().join("Notes");
    let _ = std::fs::remove_dir_all(&vault);
    let _ = std::fs::create_dir_all(&vault);
    let _ = std::fs::write(vault.join("Reading.pdf"), fixture(false));
    let _ = std::fs::write(vault.join("Links.pdf"), fixture(true));
    let _ = std::fs::write(vault.join("Broken.pdf"), "not a PDF");
    let _ = std::fs::write(vault.join("Welcome.md"), WELCOME);
    let _ = std::fs::write(vault.join("Annotations.md"), ANNOTATIONS);
    if let Some(big) = std::env::var_os("NOTOLIBRA_PDF_BIG") {
        let _ = std::fs::copy(&big, vault.join("Big.pdf"));
    }
    vault
}

struct Check {
    passed: usize,
    failed: Vec<String>,
}

impl Check {
    fn ok(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        if ok {
            self.passed += 1;
            log::info!("pdf: PASS {name}");
        } else {
            log::error!("pdf: FAIL {name}: {detail}");
            self.failed.push(name.to_owned());
        }
    }
}

struct Run {
    workspace: Entity<PaneWorkspace>,
    window: AnyWindowHandle,
    ns: usize,
    dir: PathBuf,
    stem: String,
}

impl Run {
    fn ns(&self) -> *mut objc2::runtime::AnyObject {
        self.ns as *mut _
    }

    fn draw(&self) {
        mac::draw_frame(self.ns());
    }

    async fn wait(&self, ms: u64, cx: &AsyncApp) {
        cx.background_executor().timer(Duration::from_millis(ms)).await;
    }

    fn shot(&self, name: &str) {
        self.draw();
        let file = self.dir.join(format!("{}-{name}.png", self.stem));
        match mac::save_window_png(self.ns(), &file) {
            Ok(()) => log::info!("pdf: saved {}", file.display()),
            Err(error) => log::error!("pdf: cannot save {}: {error:#}", file.display()),
        }
    }

    /// A picture of the PDF pane alone (`<stem>-pdf-<name>.png`), cropped
    /// from the window's with `sips`, to compare with Electron's
    /// `.pdf-pane` screenshots.
    fn pane_shot(&self, name: &str, cx: &mut AsyncApp) {
        self.draw();
        let window = self.dir.join(format!("{}-window-{name}.png", self.stem));
        if let Err(error) = mac::save_window_png(self.ns(), &window) {
            log::error!("pdf: cannot save {}: {error:#}", window.display());
            return;
        }
        let Some(bounds) = self.read_pdf(cx, |pdf| pdf.bounds.get()) else { return };
        let scale = 2.;
        let px_ = |v: Pixels| (f32::from(v) * scale).round() as i64;
        let file = self.dir.join(format!("{}-pdf-{name}.png", self.stem));
        let status = std::process::Command::new("sips")
            .args(["-c", &px_(bounds.size.height).to_string(), &px_(bounds.size.width).to_string(), "--cropOffset", &px_(bounds.origin.y).to_string(), &px_(bounds.origin.x).to_string()])
            .arg(&window)
            .arg("--out")
            .arg(&file)
            .output();
        let _ = std::fs::remove_file(&window);
        match status {
            Ok(out) if out.status.success() => log::info!("pdf: saved {}", file.display()),
            other => log::error!("pdf: cannot crop {}: {other:?}", file.display()),
        }
    }

    fn act<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut PaneWorkspace, &mut Window, &mut Context<PaneWorkspace>) -> R) -> Option<R> {
        let workspace = self.workspace.clone();
        self.window.update(cx, |_, window, cx| workspace.update(cx, |ws, cx| f(ws, window, cx))).ok()
    }

    fn pdf(&self, cx: &mut AsyncApp) -> Option<Entity<PdfPane>> {
        cx.update(|cx| {
            let ws = self.workspace.read(cx);
            ws.active_pane().and_then(|id| ws.pdf(&id)).or_else(|| ws.first_pdf())
        })
    }

    /// Runs `f` on the active PDF pane with its window.
    fn on_pdf<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut PdfPane, &mut Window, &mut Context<PdfPane>) -> R) -> Option<R> {
        let pdf = self.pdf(cx)?;
        self.window.update(cx, |_, window, cx| pdf.update(cx, |pdf, cx| f(pdf, window, cx))).ok()
    }

    fn read_pdf<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&PdfPane) -> R) -> Option<R> {
        let pdf = self.pdf(cx)?;
        Some(cx.update(|cx| f(pdf.read(cx))))
    }

    /// Draws frames until `done` holds (or `ms` pass).
    async fn until(&self, ms: u64, cx: &mut AsyncApp, done: impl Fn(&PdfPane) -> bool) -> bool {
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(ms) {
            self.nudge(cx);
            self.draw();
            if self.read_pdf(cx, &done).unwrap_or(false) {
                return true;
            }
            self.wait(10, cx).await;
        }
        false
    }

    fn nudge(&self, cx: &mut AsyncApp) {
        if let Some(pdf) = self.pdf(cx) {
            let _ = cx.update(|cx| {
                let canvas = pdf.read(cx).canvas().clone();
                canvas.update(cx, |_, cx| cx.notify());
                pdf.update(cx, |_, cx| cx.notify());
            });
        }
    }

    /// Sends a gpui input event to the window (pointer events through
    /// gpui's dispatch, as the Settings check does).
    fn dispatch(&self, cx: &mut AsyncApp, input: PlatformInput) {
        let _ = self.window.update(cx, |_, window, cx| {
            window.dispatch_event(input, cx);
        });
        self.draw();
    }

    fn mouse(&self, kind: mac::MouseKind, x: f32, y: f32) {
        mac::send_mouse(self.ns(), kind, x as f64, y as f64);
        self.draw();
    }

    fn key(&self, code: u16, text: &str, modifiers: usize) {
        mac::post_key_with(self.ns(), code, text, modifiers);
        self.draw();
    }

    fn copies(&self) -> Vec<String> {
        COPY_LOG.lock().unwrap().clone().unwrap_or_default()
    }
}

const CMD: usize = 1 << 20;

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(ns) = window.update(cx, |_, window, _| mac::ns_window(window).map(|p| p as usize)).ok().flatten() else {
        log::error!("pdf: no window");
        return;
    };
    let _ = window.update(cx, |_, window, _| window.resize(size(px(1400.), px(900.))));
    mac::set_content_size(ns as *mut _, 1400., 900.);
    *COPY_LOG.lock().unwrap() = Some(Vec::new());
    let run = Run {
        workspace,
        window,
        ns,
        dir: path.parent().map(Path::to_owned).unwrap_or_else(std::env::temp_dir),
        stem: path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "native".into()),
    };
    let mut check = Check { passed: 0, failed: Vec::new() };
    let steps = std::env::var("NOTOLIBRA_PDF_TEST").unwrap_or_default();
    let steps: Vec<&str> = if steps == "1" || steps == "all" { vec!["open", "zoom", "search", "select", "links", "annotate", "sidebar", "area", "modes", "shots"] } else { steps.split(',').collect() };
    for _ in 0..10 {
        run.draw();
        run.wait(50, cx).await;
    }
    for step in steps {
        match step {
            "open" => open(&run, &mut check, cx).await,
            "zoom" => zoom(&run, &mut check, cx).await,
            "search" => search(&run, &mut check, cx).await,
            "select" => select(&run, &mut check, cx).await,
            "links" => links(&run, &mut check, cx).await,
            "annotate" => annotate(&run, &mut check, cx).await,
            "sidebar" => sidebar(&run, &mut check, cx).await,
            "area" => area(&run, &mut check, cx).await,
            "modes" => modes(&run, &mut check, cx).await,
            "shots" => shots(&run, &mut check, cx).await,
            "perf" => perf(&run, &mut check, cx).await,
            other => log::error!("pdf: unknown step {other}"),
        }
    }
    log::info!("pdf: {} passed, {} failed {:?}", check.passed, check.failed.len(), check.failed);
    *COPY_LOG.lock().unwrap() = None;
    let _ = std::fs::remove_dir_all(scratch_dir());
}

/// Opens a vault PDF as Files does, and waits for its first page.
async fn open_file(run: &Run, name: &str, cx: &mut AsyncApp) -> bool {
    run.act(cx, |ws, window, cx| {
        let path = ws.vault().to_path_buf().join(name);
        ws.open_note(&path, None, Default::default(), None, false, window, cx);
    });
    let name = name.to_owned();
    run.until(8000, cx, move |pdf| pdf.path() == name && ((pdf.is_ready() && pdf.timing.first_page.is_some()) || pdf.failure().is_some())).await
}

async fn open(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let opened = open_file(run, "Reading.pdf", cx).await;
    check.ok("Files opens Reading.pdf in the PDF pane", opened, "not ready");
    let (pages, page) = run.read_pdf(cx, |pdf| (pdf.page_count(), pdf.page())).unwrap_or_default();
    check.ok("three pages, page 1 shown", pages == 3 && page == 1, format!("{pages} pages, page {page}"));
    let timing = run.read_pdf(cx, |pdf| pdf.timing.clone()).unwrap_or_default();
    log::info!("pdf: opened in {:?}, first page {:?}, model {:?}", timing.opened, timing.first_page, timing.model_ready);
    run.until(3000, cx, |pdf| pdf.has_text(0)).await;
    run.shot("open");
    // A note's link with a fragment shows the page in the same pane.
    let before = run.act(cx, |ws, _, _| ws.active_pane()).flatten();
    run.act(cx, |ws, window, cx| {
        ws.open_pdf("Reading.pdf", None, Default::default(), Some("page=2"), false, window, cx);
    });
    let at_two = run.until(3000, cx, |pdf| pdf.page() == 2).await;
    let after = run.act(cx, |ws, _, _| ws.active_pane()).flatten();
    check.ok("a #page=2 link shows page 2 in the same pane", at_two && before == after, format!("page 2: {at_two}, same pane: {}", before == after));
    // A broken file says so and offers to try again.
    open_file(run, "Broken.pdf", cx).await;
    let failed = run.until(3000, cx, |pdf| pdf.path() == "Broken.pdf" && pdf.failure().is_some()).await;
    check.ok("an invalid PDF shows its error", failed, run.read_pdf(cx, |pdf| pdf.failure()).flatten().unwrap_or_default());
    run.shot("broken");
    open_file(run, "Reading.pdf", cx).await;
}

async fn zoom(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_file(run, "Reading.pdf", cx).await;
    run.on_pdf(cx, |pdf, _, cx| pdf.set_zoom("0.5", cx));
    let half = run.until(3000, cx, |pdf| (pdf.scale() - 0.5).abs() < 1e-9 && pdf.timing.zoom_started.is_none()).await;
    check.ok("50% zoom draws sharp tiles", half, run.read_pdf(cx, |pdf| pdf.scale()).unwrap_or_default());
    run.shot("zoom-50");
    run.on_pdf(cx, |pdf, window, cx| pdf.focus(window, cx));
    run.key(24, "=", CMD);
    let stepped = run.until(2000, cx, |pdf| (pdf.scale() - 0.55).abs() < 1e-9).await;
    check.ok("⌘+ zooms in by 10%", stepped, run.read_pdf(cx, |pdf| pdf.scale()).unwrap_or_default());
    run.key(27, "-", CMD);
    let back = run.until(2000, cx, |pdf| (pdf.scale() - 0.5).abs() < 1e-9).await;
    check.ok("⌘− zooms out", back, run.read_pdf(cx, |pdf| pdf.scale()).unwrap_or_default());
    run.key(29, "0", CMD);
    let width = run.until(2000, cx, |pdf| pdf.zoom_value() == "page-width").await;
    check.ok("⌘0 returns to fit width", width, run.read_pdf(cx, |pdf| pdf.zoom_value().to_owned()).unwrap_or_default());
    run.on_pdf(cx, |pdf, _, cx| pdf.set_zoom("1.3", cx));
    run.until(3000, cx, |pdf| pdf.timing.zoom_started.is_none()).await;
    // A pinch around the page's centre, then its end.
    let center = run.read_pdf(cx, |pdf| pdf.reading_center()).unwrap_or(point(px(700.), px(500.)));
    run.mouse(mac::MouseKind::Moved, f32::from(center.x), f32::from(center.y));
    for _ in 0..10 {
        run.dispatch(cx, PlatformInput::Pinch(PinchEvent { position: center, delta: 0.03, modifiers: Modifiers::default(), phase: TouchPhase::Moved }));
        run.wait(8, cx).await;
    }
    run.dispatch(cx, PlatformInput::Pinch(PinchEvent { position: center, delta: 0., modifiers: Modifiers::default(), phase: TouchPhase::Ended }));
    let pinched = run.until(3000, cx, |pdf| pdf.scale() > 1.6 && pdf.timing.zoom_started.is_none()).await;
    check.ok("a pinch zooms and redraws sharp", pinched, run.read_pdf(cx, |pdf| pdf.scale()).unwrap_or_default());
    let latencies = run.read_pdf(cx, |pdf| pdf.timing.zoom_latencies.clone()).unwrap_or_default();
    log::info!("pdf: zoom re-render latencies (ms): {latencies:?}");
    run.on_pdf(cx, |pdf, _, cx| pdf.set_zoom("page-width", cx));
    run.until(2000, cx, |pdf| pdf.timing.zoom_started.is_none()).await;
}

async fn search(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_file(run, "Reading.pdf", cx).await;
    run.on_pdf(cx, |pdf, window, cx| pdf.focus(window, cx));
    run.key(3, "f", CMD);
    let opened = run.read_pdf(cx, |pdf| pdf.search_open()).unwrap_or(false);
    check.ok("⌘F opens search", opened, "closed");
    run.on_pdf(cx, |pdf, _, cx| pdf.find("Knowledge".into(), cx));
    let found = run.until(4000, cx, |pdf| pdf.search_counts() == (1, 3)).await;
    check.ok("Knowledge: 3 matches, the first selected", found, format!("{:?}", run.read_pdf(cx, |pdf| pdf.search_counts())));
    run.shot("search");
    run.on_pdf(cx, |pdf, _, cx| pdf.find_again(false, cx));
    let next = run.until(1000, cx, |pdf| pdf.search_counts() == (2, 3)).await;
    run.on_pdf(cx, |pdf, _, cx| pdf.find_again(true, cx));
    let previous = run.until(1000, cx, |pdf| pdf.search_counts() == (1, 3)).await;
    check.ok("next and previous match", next && previous, format!("{:?}", run.read_pdf(cx, |pdf| pdf.search_counts())));
    run.on_pdf(cx, |pdf, window, cx| pdf.close_search(window, cx));
}

/// The window point of a text item's offset on a page.
fn text_point(run: &Run, cx: &mut AsyncApp, page: usize, item: usize, offset: u32) -> Option<Point<Pixels>> {
    run.on_pdf(cx, |pdf, window, _| pdf.text_point_for_test(page, item, offset, window)).flatten()
}

async fn select(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_file(run, "Reading.pdf", cx).await;
    run.on_pdf(cx, |pdf, _, cx| pdf.go(2, cx));
    run.until(3000, cx, |pdf| pdf.page() == 2 && pdf.has_text(1)).await;
    COPY_LOG.lock().unwrap().as_mut().unwrap().clear();
    let (Some(from), Some(to)) = (text_point(run, cx, 1, 2, 0), text_point(run, cx, 1, 2, 27)) else {
        check.ok("the passage is on screen", false, "no geometry");
        return;
    };
    run.mouse(mac::MouseKind::Down, f32::from(from.x) + 0.5, f32::from(from.y));
    for step in 1..=8 {
        let t = step as f32 / 8.;
        run.mouse(mac::MouseKind::Dragged, f32::from(from.x) + (f32::from(to.x) - f32::from(from.x)) * t, f32::from(to.y));
        run.wait(8, cx).await;
    }
    run.mouse(mac::MouseKind::Up, f32::from(to.x) - 0.5, f32::from(to.y));
    run.until(500, cx, |_| false).await;
    let passages = run.read_pdf(cx, |pdf| pdf.passages().to_vec()).unwrap_or_default();
    let tuple = passages.first().map(|p| (p.page, p.selection, p.text.clone()));
    check.ok(
        "a drag selects the passage with Electron's tuple",
        tuple == Some((2, [2, 0, 2, 27], "A useful passage on page 2.".into())),
        format!("{tuple:?}"),
    );
    run.shot("selection");
    let copies = run.copies();
    check.ok(
        "the selection copies itself (same line, p.2)",
        copies.last().is_some_and(|c| c == "“A useful passage on page 2.” ([[/Reading.pdf#page=2&selection=2,0,2,27|p.2]])"),
        format!("{copies:?}"),
    );
    run.on_pdf(cx, |pdf, _, cx| pdf.copy_link(true, cx));
    let quote = run.copies().last().cloned().unwrap_or_default();
    check.ok("Copy quote", quote == "> A useful passage on page 2.\n\n[[/Reading.pdf#page=2&selection=2,0,2,27|Reading, page 2]]", &quote);
    // The selection menu: right-click, then Escape.
    let menu_at = point(px(f32::from(from.x) + 40.), from.y);
    run.dispatch(cx, PlatformInput::MouseMove(MouseMoveEvent { position: menu_at, pressed_button: None, modifiers: Modifiers::default() }));
    run.dispatch(cx, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Right, position: menu_at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }));
    run.dispatch(cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Right, position: menu_at, modifiers: Modifiers::default(), click_count: 1 }));
    let menu = run.until(500, cx, |pdf| pdf.menu_open()).await;
    run.until(200, cx, |_| false).await;
    run.shot("menu");
    check.ok("right-click opens the selection menu", menu, "closed");
    run.on_pdf(cx, |pdf, window, cx| pdf.focus(window, cx));
    run.key(53, "\u{1b}", 0);
    let closed = run.until(500, cx, |pdf| !pdf.menu_open()).await;
    check.ok("Escape closes the menu", closed, "open");
    run.key(8, "c", CMD);
    let plain = run.copies().last().cloned().unwrap_or_default();
    check.ok("⌘C copies the text", plain == "A useful passage on page 2.", &plain);
}

async fn links(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_file(run, "Links.pdf", cx).await;
    run.until(3000, cx, |pdf| pdf.has_links(0) && pdf.has_text(0)).await;
    // "Knowledge grows through connections." links to page 3.
    let Some(at) = text_point(run, cx, 0, 3, 4) else {
        check.ok("the link is on screen", false, "no geometry");
        return;
    };
    run.mouse(mac::MouseKind::Down, f32::from(at.x), f32::from(at.y));
    run.mouse(mac::MouseKind::Up, f32::from(at.x), f32::from(at.y));
    let followed = run.until(2000, cx, |pdf| pdf.page() == 3).await;
    check.ok("an internal link goes to page 3", followed, run.read_pdf(cx, |pdf| pdf.page()).unwrap_or_default());
    run.on_pdf(cx, |pdf, _, cx| pdf.go(1, cx));
    run.until(1000, cx, |pdf| pdf.page() == 1).await;
    let Some(web) = text_point(run, cx, 0, 4, 4) else { return };
    log::info!("pdf: web link point {web:?}, links {:?}", run.read_pdf(cx, |pdf| pdf.links_for_test(0)));
    run.on_pdf(cx, |pdf, _, _| pdf.last_url = None);
    run.mouse(mac::MouseKind::Down, f32::from(web.x), f32::from(web.y));
    run.mouse(mac::MouseKind::Up, f32::from(web.x), f32::from(web.y));
    let url = run.read_pdf(cx, |pdf| pdf.last_url.clone()).flatten();
    check.ok("a web link goes to the workspace's browser", url.as_deref() == Some("https://example.com/source"), format!("{url:?}"));
    // The outline's "Chapter two": page 2 at Fit page.
    run.on_pdf(cx, |pdf, _, cx| pdf.set_sidebar_mode(super::SidebarMode::Outline, cx));
    run.until(3000, cx, |pdf| pdf.outline_titles().first().map(String::as_str) == Some("Chapter two")).await;
    run.on_pdf(cx, |pdf, _, cx| pdf.follow_outline_for_test(0, cx));
    let fit = run.until(2000, cx, |pdf| pdf.page() == 2 && pdf.zoom_value() == "page-fit").await;
    check.ok("the outline's Chapter two shows page 2 at Fit page", fit, format!("{:?}", run.read_pdf(cx, |pdf| (pdf.page(), pdf.zoom_value().to_owned()))));
    run.on_pdf(cx, |pdf, _, cx| pdf.set_zoom("page-width", cx));
}

async fn annotate(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_file(run, "Reading.pdf", cx).await;
    run.on_pdf(cx, |pdf, _, cx| pdf.go(2, cx));
    run.until(3000, cx, |pdf| pdf.has_text(1)).await;
    run.on_pdf(cx, |pdf, _, cx| pdf.select_for_test(1, 2, 0, 27, cx));
    run.on_pdf(cx, |pdf, _, cx| pdf.set_color("Important", cx));
    let vault = run.act(cx, |ws, _, _| ws.vault().to_path_buf()).unwrap_or_default();
    let before: Vec<PathBuf> = notes(&vault);
    run.on_pdf(cx, |pdf, _, cx| pdf.annotate(cx));
    let mut created = None;
    for _ in 0..200 {
        run.draw();
        run.wait(20, cx).await;
        if let Some(path) = notes(&vault).into_iter().find(|p| !before.contains(p)) {
            created = Some(path);
            break;
        }
    }
    let text = created.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    check.ok(
        "Annotate in note writes the quote and its source link",
        text.contains("> A useful passage on page 2.") && text.contains("[[/Reading.pdf#page=2&selection=2,0,2,27&color=Important|p.2]]"),
        format!("{created:?}: {text:?}"),
    );
    let note_open = run.act(cx, |ws, _, _| ws.active_pane().and_then(|id| ws.pane(&id).map(|p| p.kind.clone()))).flatten();
    check.ok("the annotation note opens for writing", note_open.as_deref() == Some("note"), format!("{note_open:?}"));
    // Back on the PDF, the note's link is painted as a red highlight.
    open_file(run, "Reading.pdf", cx).await;
    let painted = run.until(5000, cx, |pdf| pdf.highlight_locations(2).iter().any(|l| l.selection == Some([2, 0, 2, 27]) && l.color.as_deref() == Some("#bb61e5"))).await;
    check.ok("the note-backed highlight shows on page 2", painted, format!("{:?}", run.read_pdf(cx, |pdf| pdf.highlight_locations(2))));
    run.on_pdf(cx, |pdf, _, cx| {
        pdf.go(2, cx);
        pdf.set_zoom("0.75", cx);
    });
    run.until(2000, cx, |pdf| pdf.timing.zoom_started.is_none()).await;
    run.until(600, cx, |_| false).await;
    run.shot("highlight");
    // Reopen: the pane's state (page, zoom) and the highlight come back.
    run.act(cx, |ws, window, cx| {
        if let Some(id) = ws.active_pane() {
            ws.close(&id, window, cx);
        }
    });
    run.until(500, cx, |_| false).await;
    let reopened = open_file(run, "Reading.pdf", cx).await;
    let restored = run.until(5000, cx, |pdf| pdf.highlight_locations(2).iter().any(|l| l.selection == Some([2, 0, 2, 27]))).await;
    check.ok("reopening restores the highlight", reopened && restored, "missing");
    let _ = vault;
}

fn notes(vault: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![vault.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() && !entry.file_name().to_string_lossy().starts_with('.') {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "md") {
                out.push(path);
            }
        }
    }
    out
}

async fn sidebar(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_file(run, "Reading.pdf", cx).await;
    run.on_pdf(cx, |pdf, _, cx| {
        pdf.toggle_sidebar(true, cx);
        pdf.set_sidebar_mode(super::SidebarMode::Thumbnails, cx);
    });
    let thumbs = run.until(4000, cx, |pdf| pdf.thumbnails_ready(3)).await;
    check.ok("the sidebar draws the thumbnails", thumbs, "missing previews");
    run.shot("thumbnails");
    run.on_pdf(cx, |pdf, _, cx| pdf.set_sidebar_mode(super::SidebarMode::Outline, cx));
    run.until(2000, cx, |pdf| !pdf.outline_titles().is_empty()).await;
    run.until(300, cx, |_| false).await;
    run.shot("outline");
    run.on_pdf(cx, |pdf, _, cx| pdf.set_sidebar_mode(super::SidebarMode::Annotations, cx));
    run.until(600, cx, |_| false).await;
    run.shot("annotations");
    // Drag the sidebar's edge 50 px to the right, then on to 120 px, past
    // its maximum (65% of the pane; the pane is 562 px wide here, so 365).
    // The sidebar follows the pointer, stops at the maximum, and stays docked
    // (or overlaid) throughout: its live width once flipped it between the
    // two mid-drag, and the maximum between 365 and about 500 with it.
    let edge = run.read_pdf(cx, |pdf| pdf.sidebar_edge()).unwrap_or(point(px(0.), px(0.)));
    let (max, overlay) = run.read_pdf(cx, |pdf| (pdf.sidebar_max().round(), pdf.sidebar_overlaid)).unwrap_or_default();
    let down = |x: f32, y: f32| PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: point(px(x), px(y)), modifiers: Modifiers::default(), click_count: 1, first_mouse: false });
    let moved = |x: f32, y: f32| PlatformInput::MouseMove(MouseMoveEvent { position: point(px(x), px(y)), pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() });
    let up = |x: f32, y: f32| PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: point(px(x), px(y)), modifiers: Modifiers::default(), click_count: 1 });
    let (x, y) = (f32::from(edge.x), f32::from(edge.y));
    run.dispatch(cx, PlatformInput::MouseMove(MouseMoveEvent { position: edge, pressed_button: None, modifiers: Modifiers::default() }));
    run.dispatch(cx, down(x, y));
    let (mut live, mut flipped) = (Vec::new(), false);
    for step in 1..=12 {
        run.dispatch(cx, moved(x + 10. * step as f32, y));
        run.wait(8, cx).await;
        run.draw();
        let (width, overlaid) = run.read_pdf(cx, |pdf| (pdf.sidebar_live, pdf.sidebar_overlaid)).unwrap_or_default();
        live.push(width.unwrap_or_default());
        flipped |= overlaid != overlay;
    }
    run.dispatch(cx, up(x + 120., y));
    run.until(200, cx, |_| false).await;
    let width = run.read_pdf(cx, |pdf| pdf.sidebar_width()).unwrap_or_default();
    check.ok("dragging the sidebar's edge resizes it", live[4] == 350. && !flipped, format!("{live:?}, overlay flipped: {flipped}"));
    check.ok("the drag stops at the sidebar's maximum", width == max.min(420.), format!("{width} (maximum {max})"));
    run.on_pdf(cx, |pdf, _, cx| pdf.set_sidebar_width(420., cx));
    let width = run.read_pdf(cx, |pdf| pdf.sidebar_width()).unwrap_or_default();
    check.ok("the sidebar's width is kept", width == 420., width);
    run.on_pdf(cx, |pdf, _, cx| {
        pdf.set_sidebar_width(300., cx);
        pdf.toggle_sidebar(false, cx);
    });
}

async fn area(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_file(run, "Reading.pdf", cx).await;
    run.on_pdf(cx, |pdf, _, cx| {
        pdf.set_zoom("page-width", cx);
        pdf.go(2, cx);
    });
    run.until(2000, cx, |pdf| pdf.page() == 2).await;
    run.on_pdf(cx, |pdf, _, cx| pdf.toggle_rect_mode(cx));
    let Some(start) = text_point(run, cx, 1, 2, 0) else { return };
    let (x, y) = (f32::from(start.x), f32::from(start.y));
    run.mouse(mac::MouseKind::Down, x, y - 20.);
    for step in 1..=5 {
        run.mouse(mac::MouseKind::Dragged, x + 26. * step as f32, y - 20. + 14. * step as f32);
        run.wait(8, cx).await;
    }
    run.mouse(mac::MouseKind::Up, x + 130., y + 50.);
    run.until(300, cx, |_| false).await;
    run.on_pdf(cx, |pdf, _, cx| pdf.copy_link(false, cx));
    let link = run.copies().last().cloned().unwrap_or_default();
    let ok = link.starts_with("[[/Reading.pdf#page=2&rect=") && link.ends_with("|Reading, page 2]]");
    check.ok("an area copies its rect source link", ok, &link);
    run.shot("area");
    // Escape ends it; the page link comes back.
    run.on_pdf(cx, |pdf, window, cx| pdf.focus(window, cx));
    run.key(53, "\u{1b}", 0);
    run.on_pdf(cx, |pdf, _, cx| pdf.copy_link(false, cx));
    let page = run.copies().last().cloned().unwrap_or_default();
    check.ok("Escape clears the area", page == "[[/Reading.pdf#page=2|Reading, page 2]]", &page);
}

async fn modes(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    use super::layout::{ScrollMode, SpreadMode};
    open_file(run, "Reading.pdf", cx).await;
    run.on_pdf(cx, |pdf, _, cx| pdf.rotate(cx));
    run.until(2000, cx, |pdf| pdf.render_idle()).await;
    let rotated = run.read_pdf(cx, |pdf| pdf.rotation_for_test()).unwrap_or_default();
    check.ok("rotate turns pages 90°", rotated == 90, rotated);
    run.until(300, cx, |_| false).await;
    run.shot("rotated");
    run.on_pdf(cx, |pdf, _, cx| {
        pdf.rotate(cx);
        pdf.rotate(cx);
        pdf.rotate(cx);
        pdf.set_zoom("0.5", cx);
        pdf.set_modes(ScrollMode::Horizontal, SpreadMode::None, cx);
    });
    run.until(2000, cx, |pdf| pdf.render_idle()).await;
    let row = run.read_pdf(cx, |pdf| pdf.page_rects_for_test()).unwrap_or_default();
    check.ok("horizontal scrolling puts pages in a row", row.len() == 3 && row[0].y == row[1].y && row[1].x > row[0].x, format!("{row:?}"));
    run.shot("horizontal");
    run.on_pdf(cx, |pdf, _, cx| pdf.set_modes(ScrollMode::Vertical, SpreadMode::Odd, cx));
    run.until(2000, cx, |pdf| pdf.render_idle()).await;
    let spread = run.read_pdf(cx, |pdf| pdf.page_rects_for_test()).unwrap_or_default();
    check.ok("odd spreads pair pages 1 and 2", spread.len() == 3 && spread[0].y == spread[1].y && spread[2].y > spread[0].y, format!("{spread:?}"));
    run.shot("spreads");
    run.on_pdf(cx, |pdf, _, cx| {
        pdf.set_modes(ScrollMode::Vertical, SpreadMode::None, cx);
        pdf.set_zoom("page-width", cx);
    });
}

async fn settle(run: &Run, cx: &mut AsyncApp) {
    run.until(3000, cx, |pdf| pdf.timing.zoom_started.is_none() && pdf.render_idle()).await;
    run.until(400, cx, |_| false).await;
}

async fn shots(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    // As Electron's capture: the PDF's group maximized, page 1 at fit width.
    open_file(run, "Reading.pdf", cx).await;
    run.act(cx, |ws, window, cx| {
        if let Some(group) = ws.active_group()
            && !ws.is_maximized(&group)
        {
            ws.toggle_maximize(&group, window, cx);
        }
    });
    run.on_pdf(cx, |pdf, _, cx| {
        pdf.toggle_sidebar(false, cx);
        pdf.set_dark(true, cx);
        pdf.set_zoom("page-width", cx);
        pdf.go(1, cx);
    });
    settle(run, cx).await;
    run.pane_shot("page", cx);
    run.on_pdf(cx, |pdf, _, cx| pdf.set_dark(false, cx));
    settle(run, cx).await;
    run.pane_shot("light", cx);
    run.on_pdf(cx, |pdf, _, cx| {
        pdf.set_dark(true, cx);
        pdf.set_zoom("0.5", cx);
    });
    settle(run, cx).await;
    run.pane_shot("zoom-50", cx);
    run.on_pdf(cx, |pdf, window, cx| {
        pdf.set_zoom("page-width", cx);
        pdf.open_search(window, cx);
    });
    run.on_pdf(cx, |pdf, window, cx| pdf.set_search_for_test("Knowledge", window, cx));
    run.until(3000, cx, |pdf| pdf.search_counts().1 == 3).await;
    settle(run, cx).await;
    run.pane_shot("search", cx);
    run.on_pdf(cx, |pdf, window, cx| {
        pdf.close_search(window, cx);
        pdf.go(2, cx);
    });
    run.until(2000, cx, |pdf| pdf.has_text(1)).await;
    run.on_pdf(cx, |pdf, _, cx| pdf.select_for_test(1, 2, 0, 27, cx));
    settle(run, cx).await;
    run.pane_shot("selection", cx);
    run.on_pdf(cx, |pdf, _, cx| {
        pdf.clear_selection_for_test(cx);
        pdf.set_zoom("0.75", cx);
        pdf.go(2, cx);
    });
    run.until(5000, cx, |pdf| !pdf.highlight_locations(2).is_empty()).await;
    settle(run, cx).await;
    run.pane_shot("highlight", cx);
    run.on_pdf(cx, |pdf, _, cx| {
        pdf.set_zoom("page-width", cx);
        pdf.go(1, cx);
        pdf.toggle_sidebar(true, cx);
        pdf.set_sidebar_mode(super::SidebarMode::Thumbnails, cx);
    });
    run.until(4000, cx, |pdf| pdf.thumbnails_ready(2)).await;
    settle(run, cx).await;
    run.pane_shot("thumbnails", cx);
    run.on_pdf(cx, |pdf, _, cx| pdf.set_sidebar_mode(super::SidebarMode::Outline, cx));
    run.until(2000, cx, |pdf| !pdf.outline_titles().is_empty()).await;
    settle(run, cx).await;
    run.pane_shot("outline", cx);
    run.on_pdf(cx, |pdf, _, cx| pdf.set_sidebar_mode(super::SidebarMode::Annotations, cx));
    settle(run, cx).await;
    run.pane_shot("annotations", cx);
    run.on_pdf(cx, |pdf, _, cx| pdf.toggle_sidebar(false, cx));
    run.act(cx, |ws, window, cx| {
        if let Some(group) = ws.active_group()
            && ws.is_maximized(&group)
        {
            ws.toggle_maximize(&group, window, cx);
        }
    });
    check.ok("pictures saved", true, "");
}

async fn perf(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    if std::env::var_os("NOTOLIBRA_PDF_BIG").is_none() {
        log::error!("pdf: perf needs NOTOLIBRA_PDF_BIG");
        return;
    }
    let query = std::env::var("NOTOLIBRA_PDF_QUERY").unwrap_or_else(|_| "the".into());
    // `NOTOLIBRA_PDF_HOLD=<ms>`: pauses before opening and at the end, for
    // `footprint --pid` to break the memory down.
    let hold = std::env::var("NOTOLIBRA_PDF_HOLD").ok().and_then(|v| v.parse::<u64>().ok());
    if let Some(ms) = hold {
        log::info!("pdf: perf: holding before opening");
        run.until(ms, cx, |_| false).await;
    }
    let before = footprint_mb();
    let started = Instant::now();
    let opened = open_file(run, "Big.pdf", cx).await;
    let first_footprint = footprint_mb();
    let timing = run.read_pdf(cx, |pdf| pdf.timing.clone()).unwrap_or_default();
    check.ok("the large PDF opens", opened, "timeout");
    let pages = run.read_pdf(cx, |pdf| pdf.page_count()).unwrap_or_default();
    log::info!("pdf: perf: pages {pages}, opened {:?}, first page {:?} (wall {:?})", timing.opened, timing.first_page, started.elapsed());
    run.until(3000, cx, |pdf| pdf.timing.model_ready.is_some()).await;
    let model_footprint = footprint_mb();
    log::info!("pdf: perf: model ready {:?} after opening began", run.read_pdf(cx, |pdf| pdf.timing.model_ready).flatten());
    // Search at once: the index is still being built (or read back).
    let search = async |run: &Run, cx: &mut AsyncApp, label: &str| {
        let asked = query.clone();
        run.on_pdf(cx, |pdf, window, cx| {
            pdf.open_search(window, cx);
            pdf.find(asked, cx);
        });
        let finished = run.until(180_000, cx, |pdf| pdf.search_times().1.is_some()).await;
        let (first, done) = run.read_pdf(cx, |pdf| pdf.search_times()).unwrap_or_default();
        let total = run.read_pdf(cx, |pdf| pdf.search_counts().1).unwrap_or_default();
        let index = run.read_pdf(cx, |pdf| pdf.index_state()).flatten();
        log::info!("pdf: perf: {label} search for {query:?}: first hit {first:?} ms, all {pages} pages {done:?} ms, {total} matches (finished {finished}); index {index:?}");
        run.on_pdf(cx, |pdf, window, cx| pdf.close_search(window, cx));
    };
    let peak = Peak::start();
    search(run, cx, "first").await;
    let search_peak = peak.stop();
    let search_footprint = footprint_mb();
    run.on_pdf(cx, |pdf, _, _| {
        pdf.timing_enabled = true;
        pdf.timing.frames.clear();
    });
    // A fling: momentum-like wheel deltas, one per 8.33 ms frame.
    let center = run.read_pdf(cx, |pdf| pdf.reading_center()).unwrap_or(point(px(700.), px(500.)));
    run.mouse(mac::MouseKind::Moved, f32::from(center.x), f32::from(center.y));
    let mut intervals = Vec::new();
    let mut work = Vec::new();
    let mut last = Instant::now();
    let frames = 360;
    for frame in 0..frames {
        let velocity = 90. * (1. - frame as f32 / frames as f32).max(0.15);
        let tick = Instant::now();
        run.dispatch(cx, PlatformInput::ScrollWheel(ScrollWheelEvent { position: center, delta: ScrollDelta::Pixels(point(px(0.), px(-velocity))), modifiers: Modifiers::default(), touch_phase: TouchPhase::Moved }));
        work.push(tick.elapsed().as_secs_f64() * 1000.);
        let now = Instant::now();
        intervals.push(now.duration_since(last).as_secs_f64() * 1000.);
        last = now;
        // Always yield to the app's other work (the render threads'
        // results arrive as foreground tasks, as between real frames), even
        // when the frame overran: a frame that waited on the compositor for
        // its drawable used to starve them, which read as blank pages.
        let spent = tick.elapsed();
        run.wait((8333u64.saturating_sub(spent.as_micros() as u64) / 1000).max(1), cx).await;
    }
    let stats = |values: &mut Vec<f64>| {
        values.sort_by(f64::total_cmp);
        let at = |q: f64| values[((values.len() as f64 - 1.) * q).round() as usize];
        (at(0.5), at(0.95), values.last().copied().unwrap_or_default())
    };
    let (w50, w95, wmax) = stats(&mut work);
    let (i50, i95, imax) = stats(&mut intervals[1..].to_vec());
    let (missing, stand_ins) = run.read_pdf(cx, |pdf| (pdf.blank_frames, pdf.stand_in_frames)).unwrap_or_default();
    let mut pane_work: Vec<f64> = run.read_pdf(cx, |pdf| pdf.timing.frames.iter().map(|f| f.1).collect()).unwrap_or_default();
    let (p50, p95, pmax) = if pane_work.is_empty() { Default::default() } else { stats(&mut pane_work) };
    log::info!("pdf: perf: fling frame work p50 {w50:.2} / p95 {w95:.2} / max {wmax:.2} ms (the pane's own prepaint p50 {p50:.2} / p95 {p95:.2} / max {pmax:.2} ms over {} frames); intervals p50 {i50:.2} / p95 {i95:.2} / max {imax:.2} ms; load average {}", pane_work.len(), load_average());
    log::info!("pdf: perf: of {frames} fling frames, {stand_ins} showed a stand-in somewhere (preview or earlier zoom), {missing} page draws had no bitmap at all");
    let page = run.read_pdf(cx, |pdf| pdf.page()).unwrap_or_default();
    check.ok("the fling scrolled through pages", page > 5, page);
    run.until(3000, cx, |pdf| pdf.render_idle()).await;
    run.on_pdf(cx, |pdf, _, _| pdf.timing.zoom_latencies.clear());
    for value in ["1.5", "0.75", "2", "page-width"] {
        run.on_pdf(cx, |pdf, _, cx| pdf.set_zoom(value, cx));
        run.until(5000, cx, |pdf| pdf.timing.zoom_started.is_none()).await;
    }
    let latencies = run.read_pdf(cx, |pdf| pdf.timing.zoom_latencies.clone()).unwrap_or_default();
    log::info!("pdf: perf: zoom re-render latencies (ms): {latencies:?}");
    let mut times = run.read_pdf(cx, |pdf| pdf.take_render_times()).unwrap_or_default();
    if !times.is_empty() {
        let (r50, r95, rmax) = stats(&mut times);
        log::info!("pdf: perf: render jobs {}: p50 {r50:.1} / p95 {r95:.1} / max {rmax:.1} ms", times.len());
    }
    let browsed_footprint = footprint_mb();
    // The same search again, with the index complete.
    search(run, cx, "second").await;
    run.until(3000, cx, |pdf| pdf.render_idle()).await;
    run.until(2000, cx, |_| false).await;
    let (tiles, previews) = run.read_pdf(cx, |pdf| pdf.cache_bytes()).unwrap_or_default();
    if let Some(ms) = hold {
        log::info!("pdf: perf: holding at the end");
        run.until(ms, cx, |_| false).await;
    }
    log::info!(
        "pdf: perf: footprint {before:.0} MB before opening, {first_footprint:.0} at the first page, {model_footprint:.0} with the model, {search_footprint:.0} after the first search (peak {search_peak:.0} during it), {browsed_footprint:.0} after the fling and zooms, {:.0} at the end; caches {:.1} MB tiles, {:.1} MB previews",
        footprint_mb(),
        tiles as f64 / 1e6,
        previews as f64 / 1e6
    );
}

/// The process's physical footprint (Activity Monitor's Memory), from the
/// kernel.
fn footprint_mb() -> f64 {
    // SAFETY: `proc_pid_rusage` fills a `rusage_info_v2` for this process.
    unsafe {
        let mut info: libc::rusage_info_v2 = std::mem::zeroed();
        let ok = libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V2, (&mut info as *mut libc::rusage_info_v2).cast());
        if ok != 0 {
            return 0.;
        }
        info.ri_phys_footprint as f64 / 1024. / 1024.
    }
}

/// The one-minute load average, to read timings against.
fn load_average() -> String {
    let mut loads = [0f64; 3];
    // SAFETY: fills up to three doubles.
    let got = unsafe { libc::getloadavg(loads.as_mut_ptr(), 3) };
    if got < 1 { "?".into() } else { format!("{:.0}", loads[0]) }
}

/// The highest footprint seen until [`Peak::stop`], sampled every 20 ms
/// on a thread of its own.
struct Peak {
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: std::thread::JoinHandle<f64>,
}

impl Peak {
    fn start() -> Peak {
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::spawn(move || {
            let mut peak = footprint_mb();
            while !flag.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(20));
                peak = peak.max(footprint_mb());
            }
            peak
        });
        Peak { stop, thread }
    }

    fn stop(self) -> f64 {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        self.thread.join().unwrap_or_default()
    }
}
