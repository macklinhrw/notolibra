//! The PDF pane's off-screen check (`NOTOLIBRA_CAPTURE=<dir/native.png>
//! NOTOLIBRA_PDF_TEST=<steps>`), in a hidden window over a scratch vault
//! (`/tmp/notolibra-pdf-test-<pid>`), with copies going to a log instead of
//! the clipboard (`crate::pdf::COPY_LOG`). Nothing real is opened or written.
//!
//! The vault holds `Reading.pdf` (the Electron tests' fixture,
//! `archive/electron/scripts/pdf-fixture.mjs`, byte for byte), `Links.pdf` (the same pages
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
//! - `highlight`: the selection bar's colours write passages into the PDF's
//!   highlights note (created in the Books folder) in document order, which
//!   the pane paints; a click on one opens its editor, which recolours and
//!   removes it; reopening restores the rest.
//! - `balloons`: the page balloon's field goes to a typed page; a zoom
//!   shows the zoom balloon.
//! - `vimzoom`: in Vim mode, zathura's zoom keys as typed: `+` `-` (by
//!   10%), `zi` `zo`, `=` `z0` (actual size), `s` (fit width), `a` (fit page).
//! - `sidebar`: thumbnails, outline and linked annotations; the resize edge.
//! - `tools`: the chat's reader tools (`crate::app_tools::readers`) on the
//!   open Reading.pdf and the closed Links.pdf: what's open, page text,
//!   the outline, search hits and a page as a picture.
//! - `shots`: pictures for comparison with
//!   `archive/electron/scripts/native-editor/capture-electron-pdf.mjs`.
//! - `perf` (with `NOTOLIBRA_PDF_BIG`): time to first page, a fling's frame
//!   intervals at a simulated 120 Hz, zoom re-render latency, memory.
//!
//! Each check logs `pdf: PASS` or `pdf: FAIL`, then a summary.

use crate::capture::mac;
use crate::pdf::{COPY_LOG, PdfPane};
use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-pdf-test-{}", std::process::id()))
}

pub use crate::pdf::fixture::fixture;

/// A page in two columns of 8 pt Courier lines 12 pt apart, the right
/// column's half a line lower, so every gap between two lines of one
/// column is level with a line of the other (as in the paper where a drag
/// below a line jumped to the other column, October 24, 2026). Each line
/// is two runs a little over a space apart (Courier's 4.8 pt), so painting
/// must bridge the gap between spans.
pub fn columns_fixture() -> Vec<u8> {
    let mut stream = String::from("BT /F1 8 Tf");
    for (x, top) in [(50., 720), (318., 714)] {
        for line in 0..24 {
            let y = top - 12 * line;
            let first = format!("Line {line} of the {}", if x < 300. { "left" } else { "right" });
            let second = x + first.len() as f64 * 4.8 + 6.;
            stream.push_str(&format!(" 1 0 0 1 {x} {y} Tm ({first}) Tj 1 0 0 1 {second} {y} Tm (column, its second run.) Tj"));
        }
    }
    stream.push_str(" ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_owned(),
        format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>".to_owned(),
    ];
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
    // `NOTOLIBRA_PDF_COLUMNS` puts a real two-column PDF in its place.
    match std::env::var_os("NOTOLIBRA_PDF_COLUMNS") {
        Some(real) => drop(std::fs::copy(&real, vault.join("Columns.pdf"))),
        None => drop(std::fs::write(vault.join("Columns.pdf"), columns_fixture())),
    }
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
            .args([
                "-c",
                &px_(bounds.size.height).to_string(),
                &px_(bounds.size.width).to_string(),
                "--cropOffset",
                &px_(bounds.origin.y).to_string(),
                &px_(bounds.origin.x).to_string(),
            ])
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
    let steps: Vec<&str> = if steps == "1" || steps == "all" {
        vec![
            "open",
            "zoom",
            "zoomjump",
            "pinchjump",
            "search",
            "select",
            "columns",
            "links",
            "notelink",
            "highlight",
            "noteprop",
            "balloons",
            "sidebar",
            "area",
            "modes",
            "vimzoom",
            "shots",
            "tools",
            "chat",
        ]
    } else {
        steps.split(',').collect()
    };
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
            "highlight" => highlight(&run, &mut check, cx).await,
            "balloons" => balloons(&run, &mut check, cx).await,
            "zoomjump" => zoom_jump(&run, &mut check, cx).await,
            "pinchjump" => pinch_jump(&run, &mut check, cx).await,
            "notelink" => note_link(&run, &mut check, cx).await,
            "noteprop" => note_property(&run, &mut check, cx).await,
            "sidebar" => sidebar(&run, &mut check, cx).await,
            "area" => area(&run, &mut check, cx).await,
            "modes" => modes(&run, &mut check, cx).await,
            "vimzoom" => vim_zoom(&run, &mut check, cx).await,
            "shots" => shots(&run, &mut check, cx).await,
            "tools" => tools(&run, &mut check, cx).await,
            "chat" => add_to_chat(&run, &mut check, cx).await,
            "columns" => columns(&run, &mut check, cx).await,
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
    run.until(8000, cx, move |pdf| pdf.path() == name && ((pdf.is_ready() && pdf.timing.first_page.is_some()) || pdf.failure().is_some()))
        .await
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
    check.ok(
        "a #page=2 link shows page 2 in the same pane",
        at_two && before == after,
        format!("page 2: {at_two}, same pane: {}", before == after),
    );
    // A broken file says so and offers to try again.
    open_file(run, "Broken.pdf", cx).await;
    let failed = run.until(3000, cx, |pdf| pdf.path() == "Broken.pdf" && pdf.failure().is_some()).await;
    check.ok("an invalid PDF shows its error", failed, run.read_pdf(cx, |pdf| pdf.failure()).flatten().unwrap_or_default());
    run.shot("broken");
    open_file(run, "Reading.pdf", cx).await;
}

/// Zooming never moves the view away for a frame and back (Macklin,
/// October 24, 2026: "when zooming in, for a brief moment the text …
/// jumps half way across the screen downward, then returns"). Every drawn
/// frame records where the view's top and centre are in the document; a
/// frame far from both its neighbours, in opposite directions, is a jump.
/// Big.pdf when `NOTOLIBRA_PDF_BIG` names one, else Reading.pdf.
async fn zoom_jump(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let file = if std::env::var_os("NOTOLIBRA_PDF_BIG").is_some() { "Big.pdf" } else { "Reading.pdf" };
    open_file(run, file, cx).await;
    run.on_pdf(cx, |pdf, _, cx| {
        pdf.timing_enabled = true;
        pdf.set_zoom("page-width", cx);
        pdf.go(2, cx);
    });
    run.until(1500, cx, |pdf| pdf.render_idle()).await;
    run.on_pdf(cx, |pdf, _, cx| pdf.scroll_by(0., 250., cx));
    run.until(800, cx, |pdf| pdf.render_idle()).await;
    run.on_pdf(cx, |pdf, _, _| pdf.timing.view_trace.clear());
    let mut spikes: Vec<String> = Vec::new();
    let mut analyse = |phase: &str, trace: Vec<(f64, f64, f64)>| {
        for (field, pick) in [("top", 1usize), ("centre", 2)] {
            let v: Vec<f64> = trace.iter().map(|t| if pick == 1 { t.1 } else { t.2 }).collect();
            for i in 1..v.len().saturating_sub(1) {
                let (d1, d2) = (v[i] - v[i - 1], v[i + 1] - v[i]);
                if d1.abs() > 0.1 && d2.abs() > 0.1 && d1 * d2 < 0. {
                    spikes.push(format!("{phase}: {field} frame {i}: {:?}", &trace[i.saturating_sub(2)..(i + 3).min(trace.len())]));
                }
            }
        }
        log::info!("pdf: zoom trace {phase}: {} frames", trace.len());
    };
    run.on_pdf(cx, |pdf, window, cx| pdf.focus(window, cx));
    // `NOTOLIBRA_PDF_ZOOM_FRAMES=<dir>`: every frame of the first ⌘+ as a
    // picture, drawn only as the app asks (no forced redraws).
    if let Some(dir) = std::env::var_os("NOTOLIBRA_PDF_ZOOM_FRAMES") {
        let dir = PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&dir);
        run.key(24, "=", CMD);
        for frame in 0..30 {
            run.draw();
            let _ = mac::save_window_png(run.ns(), &dir.join(format!("frame-{frame:02}.png")));
            run.wait(12, cx).await;
        }
    }
    for _ in 0..4 {
        run.key(24, "=", CMD);
        run.until(250, cx, |_| false).await;
    }
    analyse("⌘+", run.on_pdf(cx, |pdf, _, _| std::mem::take(&mut pdf.timing.view_trace)).unwrap_or_default());
    for value in ["1.5", "page-fit", "2", "page-width"] {
        run.on_pdf(cx, |pdf, _, cx| pdf.set_zoom(value, cx));
        run.until(250, cx, |_| false).await;
    }
    analyse("menu", run.on_pdf(cx, |pdf, _, _| std::mem::take(&mut pdf.timing.view_trace)).unwrap_or_default());
    let center = run.read_pdf(cx, |pdf| pdf.reading_center()).unwrap_or(point(px(700.), px(500.)));
    run.mouse(mac::MouseKind::Moved, f32::from(center.x), f32::from(center.y));
    if let Some(dir) = std::env::var_os("NOTOLIBRA_PDF_ZOOM_FRAMES") {
        let dir = PathBuf::from(dir);
        for frame in 0..40 {
            if frame < 14 {
                let phase = if frame == 13 { TouchPhase::Ended } else { TouchPhase::Moved };
                run.dispatch(
                    cx,
                    PlatformInput::Pinch(PinchEvent {
                        position: center,
                        delta: if frame == 13 { 0. } else { 0.05 },
                        modifiers: Modifiers::default(),
                        phase,
                    }),
                );
            }
            run.draw();
            let _ = mac::save_window_png(run.ns(), &dir.join(format!("pinch-{frame:02}.png")));
            run.wait(12, cx).await;
        }
    }
    // In and out by small steps around 120–130%, as Macklin found it most
    // often (October 24, 2026), ending and starting gestures between.
    if let Some(dir) = std::env::var_os("NOTOLIBRA_PDF_ZOOM_FRAMES") {
        let dir = PathBuf::from(dir);
        run.on_pdf(cx, |pdf, _, cx| pdf.set_zoom("1.2", cx));
        run.until(400, cx, |pdf| pdf.render_idle()).await;
        let mut frame = 0;
        for gesture in 0..6 {
            run.dispatch(
                cx,
                PlatformInput::Pinch(PinchEvent {
                    position: center,
                    delta: 0.,
                    modifiers: Modifiers::default(),
                    phase: TouchPhase::Started,
                }),
            );
            for step in 0..10 {
                let delta = if gesture % 2 == 0 { 0.012 } else { -0.012 } * if step % 3 == 2 { 0.5 } else { 1. };
                run.dispatch(
                    cx,
                    PlatformInput::Pinch(PinchEvent { position: center, delta, modifiers: Modifiers::default(), phase: TouchPhase::Moved }),
                );
                run.draw();
                let _ = mac::save_window_png(run.ns(), &dir.join(format!("osc-{frame:03}.png")));
                frame += 1;
                run.wait(10, cx).await;
            }
            run.dispatch(
                cx,
                PlatformInput::Pinch(PinchEvent { position: center, delta: 0., modifiers: Modifiers::default(), phase: TouchPhase::Ended }),
            );
            for _ in 0..12 {
                run.draw();
                let _ = mac::save_window_png(run.ns(), &dir.join(format!("osc-{frame:03}.png")));
                frame += 1;
                run.wait(15, cx).await;
            }
        }
        let scale = run.read_pdf(cx, |pdf| pdf.scale()).unwrap_or_default();
        log::info!("pdf: oscillation ended at {scale}");
    }
    for delta in [0.04f32, -0.03] {
        for _ in 0..12 {
            run.dispatch(
                cx,
                PlatformInput::Pinch(PinchEvent { position: center, delta, modifiers: Modifiers::default(), phase: TouchPhase::Moved }),
            );
            run.wait(8, cx).await;
        }
        run.dispatch(
            cx,
            PlatformInput::Pinch(PinchEvent { position: center, delta: 0., modifiers: Modifiers::default(), phase: TouchPhase::Ended }),
        );
        run.until(400, cx, |_| false).await;
    }
    analyse("pinch", run.on_pdf(cx, |pdf, _, _| std::mem::take(&mut pdf.timing.view_trace)).unwrap_or_default());
    // The zoom trace (⌥⇧⌘Z) keeps these pinches and the frames drawn.
    let trace = run.read_pdf(cx, |pdf| pdf.trace_text()).unwrap_or_default();
    let kinds = |kind: &str| trace.lines().filter(|line| line.contains(&format!("\"kind\":\"{kind}\""))).count();
    let parsed = trace.lines().all(|line| serde_json::from_str::<serde_json::Value>(line).is_ok());
    // Saved by itself after the pinches (`latest.jsonl`; the check's
    // support folder is its own).
    let latest = crate::vaults::support_dir().map(|dir| dir.join("pdf-traces/latest.jsonl"));
    let mut saved = String::new();
    for _ in 0..200 {
        run.draw();
        run.wait(15, cx).await;
        saved = latest.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
        if saved.contains("\"kind\":\"pinch\"") {
            break;
        }
    }
    check.ok(
        "the zoom trace saves itself after a pinch",
        saved.contains("\"kind\":\"pinch\"") && saved.contains("\"kind\":\"frame\""),
        format!("{latest:?}: {} bytes", saved.len()),
    );
    check.ok(
        "the zoom trace keeps the pinches and frames",
        parsed && kinds("pinch") >= 26 && kinds("frame") > 50,
        format!("{} pinches, {} frames, parsed {parsed}", kinds("pinch"), kinds("frame")),
    );
    // Earlier zooms' tiles draw only down to the first that covers a page
    // (Macklin's traces of October 25 drew up to 567 images a frame, every
    // zoom cached stacked up).
    let most = trace
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter_map(|v| v["images"].as_u64())
        .max()
        .unwrap_or(0);
    check.ok("a pinch draws at most two zooms' tiles a page", most > 0 && most <= 64, format!("at most {most} images a frame"));
    for _ in 0..4 {
        run.key(27, "-", CMD);
        run.until(250, cx, |_| false).await;
    }
    analyse("⌘−", run.on_pdf(cx, |pdf, _, _| std::mem::take(&mut pdf.timing.view_trace)).unwrap_or_default());
    for spike in &spikes {
        log::error!("pdf: jump {spike}");
    }
    check.ok("zooming never jumps the view for a frame", spikes.is_empty(), format!("{} jumps", spikes.len()));
    run.on_pdf(cx, |pdf, _, cx| {
        pdf.timing_enabled = false;
        pdf.set_zoom("page-width", cx);
        pdf.go(1, cx);
    });
}

/// Pinches as a trackpad sends them, in the places and rhythms that
/// differ from an even pinch over a page: centred on the gap between two
/// pages, beside a page, with a pause mid-gesture, with scrolling mixed
/// in, deep in the document. The point under the fingers must stay put:
/// each frame records the document position at the view's centre (where
/// the pinch is), and any drift is reported.
async fn pinch_jump(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let file = if std::env::var_os("NOTOLIBRA_PDF_BIG").is_some() { "Big.pdf" } else { "Reading.pdf" };
    open_file(run, file, cx).await;
    run.on_pdf(cx, |pdf, _, cx| {
        pdf.timing_enabled = true;
        pdf.set_zoom("page-width", cx);
    });
    run.until(1000, cx, |pdf| pdf.render_idle()).await;
    let center = run.read_pdf(cx, |pdf| pdf.reading_center()).unwrap_or(point(px(700.), px(500.)));
    let mut failures = Vec::new();
    let variants: [(&str, f32, bool, bool, usize); 6] = [
        // name, x offset from the centre, pause mid-gesture, scroll mixed in, page
        ("over a page", 0., false, false, 2),
        ("on the gap between pages", 0., false, false, 0),
        ("beside the page", 1., false, false, 2),
        ("with a pause", 0., true, false, 2),
        ("with scrolling", 0., false, true, 2),
        ("deep in", 0., false, false, 12),
    ];
    for (name, side, pause, scrolling, page) in variants {
        run.on_pdf(cx, |pdf, _, cx| pdf.set_zoom("page-width", cx));
        run.until(300, cx, |_| false).await;
        // Place the view: a page's middle at the centre, or (page 0) the
        // gap below page 2.
        run.on_pdf(cx, |pdf, _, cx| {
            let rects = pdf.page_rects_for_test();
            let count = rects.len();
            let (y, _) = if page == 0 {
                let r = rects[1.min(count - 1)];
                (r.y + r.h + 4., ())
            } else {
                let r = rects[(page - 1).min(count - 1)];
                (r.y + r.h / 2., ())
            };
            let (_, viewport_h) = pdf.viewport_for_test();
            let now = pdf.scroll_for_test();
            pdf.scroll_by(0., y - viewport_h / 2. - now.1, cx);
        });
        run.until(400, cx, |pdf| pdf.render_idle()).await;
        let width = run.read_pdf(cx, |pdf| pdf.viewport_for_test().0).unwrap_or(800.) as f32;
        let at = point(center.x + px(side * (width / 2. - 4.)), center.y);
        run.mouse(mac::MouseKind::Moved, f32::from(at.x), f32::from(at.y));
        run.on_pdf(cx, |pdf, _, _| pdf.timing.view_trace.clear());
        let pinch = |phase: TouchPhase, delta: f32| {
            PlatformInput::Pinch(PinchEvent { position: at, delta, modifiers: Modifiers::default(), phase })
        };
        run.dispatch(cx, pinch(TouchPhase::Started, 0.));
        for step in 0..24 {
            let delta = if step < 12 { 0.03 + step as f32 * 0.004 } else { -0.02 };
            run.dispatch(cx, pinch(TouchPhase::Moved, delta));
            if scrolling && step % 3 == 0 {
                run.dispatch(
                    cx,
                    PlatformInput::ScrollWheel(ScrollWheelEvent {
                        position: at,
                        delta: ScrollDelta::Pixels(point(px(0.), px(1.5))),
                        modifiers: Modifiers::default(),
                        touch_phase: TouchPhase::Moved,
                    }),
                );
            }
            run.draw();
            run.wait(if pause && step == 8 { 260 } else { 8 }, cx).await;
        }
        run.dispatch(cx, pinch(TouchPhase::Ended, 0.));
        for _ in 0..25 {
            run.draw();
            run.wait(12, cx).await;
        }
        let trace = run.on_pdf(cx, |pdf, _, _| std::mem::take(&mut pdf.timing.view_trace)).unwrap_or_default();
        // The view's centre in document position: the first frame's, then
        // the largest departure from it (scrolling moves it a little).
        let first = trace.first().map_or(0., |t| t.2);
        let (worst, at_frame) =
            trace.iter().enumerate().map(|(i, t)| ((t.2 - first).abs(), i)).fold((0., 0), |a, b| if b.0 > a.0 { b } else { a });
        let allowed = if scrolling { 0.08 } else { 0.02 };
        log::info!("pdf: pinch {name}: {} frames, worst drift {worst:.4} pages at frame {at_frame}", trace.len());
        if worst > allowed {
            failures.push(format!(
                "{name}: {worst:.3} pages at frame {at_frame} of {}: {:?}",
                trace.len(),
                &trace[at_frame.saturating_sub(2)..(at_frame + 3).min(trace.len())]
            ));
        }
    }
    for failure in &failures {
        log::error!("pdf: pinch drift {failure}");
    }
    check.ok("the point under a pinch stays under it", failures.is_empty(), failures.join("; "));
    run.on_pdf(cx, |pdf, _, cx| {
        pdf.timing_enabled = false;
        pdf.set_zoom("page-width", cx);
        pdf.go(1, cx);
    });
}

/// A note's link to a passage, from a note beside the PDF (another group):
/// the open PDF goes to the passage, no tab opens, and Back returns.
async fn note_link(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_file(run, "Reading.pdf", cx).await;
    run.on_pdf(cx, |pdf, _, cx| pdf.go(1, cx));
    run.until(2000, cx, |pdf| pdf.page() == 1 && pdf.has_text(0)).await;
    let pdf_panes = |ws: &PaneWorkspace| {
        ws.ordered_panes()
            .into_iter()
            .filter(|id| ws.pane(id).is_some_and(|p| p.kind == "pdf" && p.resource.as_deref() == Some("Reading.pdf")))
            .collect::<Vec<_>>()
    };
    let before = run.act(cx, |ws, _, _| pdf_panes(ws)).unwrap_or_default();
    let note = run
        .act(cx, |ws, window, cx| {
            let from = ws.active_pane();
            let path = ws.vault().join("Annotations.md");
            ws.open_note(&path, from.as_deref(), crate::host::LinkOptions { side: true, ..Default::default() }, None, false, window, cx)
        })
        .flatten();
    run.until(500, cx, |_| false).await;
    let groups = run
        .act(cx, |ws, _, _| (ws.group_of_pane(note.as_deref().unwrap_or_default()), before.first().and_then(|id| ws.group_of_pane(id))))
        .unwrap_or_default();
    check.ok(
        "the note opens beside the PDF, in another group",
        note.is_some() && groups.0.is_some() && groups.0 != groups.1,
        format!("{groups:?}"),
    );
    let opened = run
        .act(cx, |ws, window, cx| {
            ws.open_pdf("Reading.pdf", note.as_deref(), Default::default(), Some("page=2&selection=2,0,2,27"), false, window, cx)
        })
        .flatten();
    // Frames as the app draws them, nothing else asking for a redraw: the
    // pane's balloons show the jump by themselves.
    for _ in 0..25 {
        run.draw();
        run.wait(15, cx).await;
    }
    let drawn = run.read_pdf(cx, |pdf| pdf.balloons_drawn()).unwrap_or_default();
    check.ok("the jump shows in the page and history balloons without another event", drawn == (2, true), format!("{drawn:?}"));
    let shown = run.until(3000, cx, |pdf| pdf.page() == 2).await;
    let after = run.act(cx, |ws, _, _| pdf_panes(ws)).unwrap_or_default();
    check.ok(
        "a note's link goes to the passage in the open PDF, no new tab",
        shown && after == before && opened.as_ref() == before.first(),
        format!("before {before:?}, after {after:?}, opened {opened:?}"),
    );
    let back = run.read_pdf(cx, |pdf| pdf.back_page()).flatten();
    log::info!(
        "pdf: note link: active {:?}, pdf panes {after:?}, read {:?}",
        run.act(cx, |ws, _, _| ws.active_pane()).flatten(),
        run.read_pdf(cx, |pdf| (pdf.path().to_owned(), pdf.page(), pdf.back_page()))
    );
    check.ok("the PDF offers Back to page 1", back == Some(1), format!("{back:?}"));
    run.shot("note-link");
    run.act(cx, |ws, window, cx| {
        if let Some(id) = &note {
            ws.close(id, window, cx);
        }
    });
    run.until(300, cx, |_| false).await;
}

/// The highlights note's `pdf:` property is a link (its file name, not
/// the raw `[[…]]`): a real click opens the PDF.
async fn note_property(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let vault = run.act(cx, |ws, _, _| ws.vault().to_path_buf()).unwrap_or_default();
    let note = vault.join("Book notes/Reading/Reading.md");
    if !note.is_file() {
        let _ = std::fs::create_dir_all(note.parent().unwrap());
        let _ = std::fs::write(&note, crate::pdf::highlights_note::template("Reading.pdf"));
    }
    run.act(cx, |ws, window, cx| ws.open_file(&note, true, window, cx));
    let bounds = |run: &Run, cx: &mut AsyncApp| {
        run.act(cx, |ws, _, cx| {
            ws.active_pane().and_then(|id| ws.note_view(&id)).and_then(|n| n.read(cx).properties().read(cx).link_bounds_for_test("pdf"))
        })
        .flatten()
    };
    let mut link = None;
    for _ in 0..300 {
        run.draw();
        run.wait(15, cx).await;
        link = bounds(run, cx);
        if link.is_some() {
            break;
        }
    }
    run.shot("note-property");
    let note_tab = run.act(cx, |ws, _, _| ws.active_pane()).flatten();
    if let Some(b) = link {
        let at = point(b.origin.x + px(20.), b.origin.y + b.size.height / 2.);
        run.dispatch(cx, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }));
        run.dispatch(
            cx,
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
        );
        run.dispatch(
            cx,
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::default(),
                click_count: 1,
            }),
        );
    }
    let mut opened = false;
    for _ in 0..200 {
        run.draw();
        run.wait(15, cx).await;
        opened = run
            .act(cx, |ws, _, _| {
                ws.active_pane().and_then(|id| ws.pane(&id).map(|p| p.kind == "pdf" && p.resource.as_deref() == Some("Reading.pdf")))
            })
            .flatten()
            .unwrap_or(false);
        if opened {
            break;
        }
    }
    check.ok("the highlights note's pdf property is a link that opens the PDF", link.is_some() && opened, format!("{link:?}"));
    if let Some(id) = note_tab {
        run.act(cx, |ws, window, cx| ws.close(&id, window, cx));
    }
    run.until(300, cx, |_| false).await;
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
        run.dispatch(
            cx,
            PlatformInput::Pinch(PinchEvent { position: center, delta: 0.03, modifiers: Modifiers::default(), phase: TouchPhase::Moved }),
        );
        run.wait(8, cx).await;
    }
    run.dispatch(
        cx,
        PlatformInput::Pinch(PinchEvent { position: center, delta: 0., modifiers: Modifiers::default(), phase: TouchPhase::Ended }),
    );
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
    // The selection bar shows by itself: frames drawn as the app draws
    // them, with nothing else asking for a redraw (until October 24, 2026
    // it waited for the next event, a right click).
    for _ in 0..20 {
        run.draw();
        run.wait(15, cx).await;
    }
    let drawn = run.read_pdf(cx, |pdf| pdf.floating_drawn()).flatten();
    check.ok("a finished selection shows the selection bar without another event", drawn == Some("bar"), format!("{drawn:?}"));
    let passages = run.read_pdf(cx, |pdf| pdf.passages().to_vec()).unwrap_or_default();
    let tuple = passages.first().map(|p| (p.page, p.selection, p.text.clone()));
    check.ok(
        "a drag selects the passage with Electron's tuple",
        tuple == Some((2, [2, 0, 2, 27], "A useful passage on page 2.".into())),
        format!("{tuple:?}"),
    );
    run.shot("selection");
    check.ok("a selection no longer copies itself", run.copies().is_empty(), format!("{:?}", run.copies()));
    // The bar's Copy: the text alone.
    run.on_pdf(cx, |pdf, _, cx| pdf.copy_selection(cx));
    let copies = run.copies();
    check.ok(
        "the bar's Copy gives the text alone",
        copies.last().is_some_and(|c| c == "A useful passage on page 2."),
        format!("{copies:?}"),
    );
    // The menu's Copy quote with link, in the default format.
    run.on_pdf(cx, |pdf, _, cx| {
        let passages = pdf.passages().to_vec();
        pdf.capture(&passages, cx)
    });
    let copies = run.copies();
    check.ok(
        "Copy quote with link gives the quote and its link (same line, p.2)",
        copies.last().is_some_and(|c| c == "“A useful passage on page 2.” ([[/Reading.pdf#page=2&selection=2,0,2,27|p.2]])"),
        format!("{copies:?}"),
    );
    run.on_pdf(cx, |pdf, _, cx| pdf.copy_link(true, cx));
    let quote = run.copies().last().cloned().unwrap_or_default();
    check.ok("Copy quote", quote == "> A useful passage on page 2.\n\n[[/Reading.pdf#page=2&selection=2,0,2,27|Reading, page 2]]", &quote);
    // The selection menu: right-click, then Escape.
    let menu_at = point(px(f32::from(from.x) + 40.), from.y);
    run.dispatch(cx, PlatformInput::MouseMove(MouseMoveEvent { position: menu_at, pressed_button: None, modifiers: Modifiers::default() }));
    run.dispatch(
        cx,
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Right,
            position: menu_at,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }),
    );
    run.dispatch(
        cx,
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Right,
            position: menu_at,
            modifiers: Modifiers::default(),
            click_count: 1,
        }),
    );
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

/// Columns.pdf: a drag from a right-hand column's first line into the
/// margin beside it, level with the gap between its second and third
/// lines (and with a line of the column to its left), ends in that column;
/// pictures of the selection and of a note's highlight, dark and light.
async fn columns(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_file(run, "Columns.pdf", cx).await;
    run.on_pdf(cx, |pdf, _, cx| {
        pdf.set_dark(true, cx);
        pdf.set_zoom("page-width", cx);
        pdf.go(1, cx);
    });
    run.until(3000, cx, |pdf| pdf.has_text(0)).await;
    settle(run, cx).await;
    let Some((from, to, items, highlight)) = run.on_pdf(cx, |pdf, window, _| pdf.column_probe_for_test(0, window)).flatten() else {
        check.ok("Columns.pdf has a right-hand column", false, "no block of six lines");
        return;
    };
    run.mouse(mac::MouseKind::Down, f32::from(from.x) + 0.5, f32::from(from.y));
    for step in 1..=12 {
        let t = step as f32 / 12.;
        let (x, y) =
            (f32::from(from.x) + (f32::from(to.x) - f32::from(from.x)) * t, f32::from(from.y) + (f32::from(to.y) - f32::from(from.y)) * t);
        run.mouse(mac::MouseKind::Dragged, x, y);
        run.wait(8, cx).await;
    }
    // Hold still at the gap, as a reader pausing mid-drag.
    for _ in 0..4 {
        run.mouse(mac::MouseKind::Dragged, f32::from(to.x), f32::from(to.y));
        run.wait(8, cx).await;
    }
    let held = run.read_pdf(cx, |pdf| pdf.passages().to_vec()).unwrap_or_default();
    run.pane_shot("columns-selection", cx);
    run.mouse(mac::MouseKind::Up, f32::from(to.x), f32::from(to.y));
    run.until(300, cx, |_| false).await;
    let inside = |p: &[crate::pdf::links::Passage]| {
        p.len() == 1 && items.contains(&(p[0].selection[0] as usize)) && items.contains(&(p[0].selection[2] as usize))
    };
    check.ok(
        "a drag into the margin between two lines stays in its column",
        inside(&held),
        format!(
            "{:?} (column items {:?}…)",
            held.iter().map(|p| (p.selection, p.text.chars().take(60).collect::<String>())).collect::<Vec<_>>(),
            &items[..items.len().min(4)]
        ),
    );
    // A note's highlight of the column's fourth to sixth lines.
    let link =
        format!("[[/Columns.pdf#page=1&selection={},{},{},{}&color=Yellow|p.1]]", highlight[0], highlight[1], highlight[2], highlight[3]);
    run.act(cx, |ws, _, _| {
        let _ = std::fs::write(ws.vault().join("Columns notes.md"), format!("# Columns\n\n{link}\n"));
    });
    let painted = run.until(5000, cx, |pdf| !pdf.highlight_locations(1).is_empty()).await;
    check.ok("the note's highlight shows", painted, "none");
    settle(run, cx).await;
    run.pane_shot("columns-highlight-dark", cx);
    run.on_pdf(cx, |pdf, _, cx| pdf.set_dark(false, cx));
    settle(run, cx).await;
    run.pane_shot("columns-highlight-light", cx);
    run.on_pdf(cx, |pdf, _, cx| pdf.set_dark(true, cx));
    run.on_pdf(cx, |pdf, _, cx| pdf.clear_selection_for_test(cx));
    settle(run, cx).await;
}

/// The selection menu's Add selection to chat (its first row, pressed):
/// the passage goes to a chat as a chip with its page and source link.
async fn add_to_chat(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_file(run, "Reading.pdf", cx).await;
    // Page 2 from its top, wherever earlier steps left the view.
    run.on_pdf(cx, |pdf, _, cx| pdf.go(1, cx));
    run.until(1000, cx, |pdf| pdf.page() == 1).await;
    run.on_pdf(cx, |pdf, _, cx| pdf.go(2, cx));
    run.until(3000, cx, |pdf| pdf.page() == 2 && pdf.has_text(1)).await;
    run.on_pdf(cx, |pdf, _, cx| pdf.select_for_test(1, 2, 0, 27, cx));
    let Some(from) = text_point(run, cx, 1, 2, 0) else {
        check.ok("the passage is on screen", false, "no geometry");
        return;
    };
    let menu_at = point(px(f32::from(from.x) + 40.), from.y);
    // The chat's provider check uses the fakes beside this executable, never the installed CLIs.
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        // SAFETY: set before the chat runtime first starts; nothing reads them concurrently.
        unsafe {
            std::env::set_var("NOTOLIBRA_CODEX_PATH", dir.join("fake-codex"));
            std::env::set_var("NOTOLIBRA_CLAUDE_PATH", dir.join("fake-claude"));
            std::env::set_var("NOTOLIBRA_CHAT_STORE", run.dir.join("pdf-chat-store"));
        }
    }
    run.dispatch(
        cx,
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Right,
            position: menu_at,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }),
    );
    run.dispatch(
        cx,
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Right,
            position: menu_at,
            modifiers: Modifiers::default(),
            click_count: 1,
        }),
    );
    let opened = run.until(500, cx, |pdf| pdf.menu_open()).await;
    // A frame for the menu to draw, so the press finds its row.
    run.until(200, cx, |_| false).await;
    run.shot("add-to-chat-menu");
    let row = point(menu_at.x + px(40.), menu_at.y + px(18.));
    run.dispatch(cx, PlatformInput::MouseMove(MouseMoveEvent { position: row, pressed_button: None, modifiers: Modifiers::default() }));
    run.dispatch(
        cx,
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: row,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }),
    );
    run.dispatch(
        cx,
        PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: row, modifiers: Modifiers::default(), click_count: 1 }),
    );
    run.until(800, cx, |_| false).await;
    let records = run
        .act(cx, |ws, _, cx| ws.ordered_panes().into_iter().find_map(|id| ws.chat_view(&id)).map(|chat| chat.read(cx).draft_records(cx)))
        .flatten()
        .unwrap_or_default();
    run.shot("add-to-chat");
    let chip = records.iter().find(|r| r.kind == "pdf-selection");
    check.ok(
        "the selection menu's Add selection to chat puts the passage in the chat",
        opened && chip.is_some_and(|c| c.text("text") == Some("A useful passage on page 2.") && c.text("path") == Some("Reading.pdf")),
        format!("{records:?}"),
    );

    // An area marked around the passage: ⌘L sends the area (its page, box
    // and the text inside) and a picture of it, not the whole PDF
    // (Macklin, October 29, 2026: the chat "assumed" what the area was).
    run.on_pdf(cx, |pdf, window, cx| {
        pdf.focus(window, cx);
        pdf.toggle_rect_mode(cx);
    });
    let Some(start) = text_point(run, cx, 1, 2, 0) else { return };
    let (x, y) = (f32::from(start.x), f32::from(start.y));
    run.mouse(mac::MouseKind::Down, x - 12., y - 14.);
    for step in 1..=5 {
        run.mouse(mac::MouseKind::Dragged, x - 12. + 60. * step as f32, y - 14. + 8. * step as f32);
        run.wait(8, cx).await;
    }
    run.mouse(mac::MouseKind::Up, x + 290., y + 30.);
    let marked = run.until(800, cx, |pdf| pdf.marked_area().is_some()).await;
    run.on_pdf(cx, |pdf, window, cx| {
        pdf.focus(window, cx);
        window.dispatch_action(Box::new(crate::host::AddToChat), cx);
    });
    run.until(1500, cx, |_| false).await;
    let (records, images) = run
        .act(cx, |ws, _, cx| {
            ws.ordered_panes()
                .into_iter()
                .find_map(|id| ws.chat_view(&id))
                .map(|chat| (chat.read(cx).draft_records(cx), chat.read(cx).draft_images()))
        })
        .flatten()
        .unwrap_or_default();
    let area = records.iter().find(|r| r.kind == "pdf-selection" && r.object("area").is_some());
    check.ok(
        "⌘L on a marked area sends its page, box and text",
        marked
            && area.is_some_and(|a| {
                a.text("text").is_some_and(|t| t.contains("useful passage")) && a.text("link").is_some_and(|l| l.contains("rect="))
            }),
        format!("{area:?}"),
    );
    check.ok("…and a picture of the area", images.iter().any(|name| name == "Marked area.png"), format!("{images:?}"));
    run.shot("add-area-to-chat");
    // The picture itself, beside the others.
    let pdf = run.pdf(cx);
    let picture = match pdf.and_then(|pdf| cx.update(|cx| pdf.read(cx).marked_area_picture(cx))) {
        Some(task) => task.await,
        None => None,
    };
    let _ = std::fs::write(run.dir.join("area-picture.png"), picture.unwrap_or_default());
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
    // The Back balloon returns to where the link was.
    let back = run.read_pdf(cx, |pdf| pdf.back_page()).flatten();
    check.ok("the Back balloon offers page 1", back == Some(1), format!("{back:?}"));
    run.shot("back-balloon");
    run.on_pdf(cx, |pdf, _, cx| pdf.go_back(cx));
    let returned = run.until(1000, cx, |pdf| pdf.page() == 1 && pdf.back_page().is_none()).await;
    check.ok("Back returns to page 1", returned, run.read_pdf(cx, |pdf| pdf.page()).unwrap_or_default());
    run.on_pdf(cx, |pdf, _, cx| pdf.go_forward(cx));
    let forward = run.until(1000, cx, |pdf| pdf.page() == 3 && pdf.back_page() == Some(1)).await;
    check.ok(
        "Forward goes to page 3 again",
        forward,
        run.read_pdf(cx, |pdf| (pdf.page(), pdf.back_page())).map(|v| format!("{v:?}")).unwrap_or_default(),
    );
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
    run.on_pdf(cx, |pdf, _, cx| pdf.set_sidebar_mode(crate::pdf::SidebarMode::Outline, cx));
    run.until(3000, cx, |pdf| pdf.outline_titles().first().map(String::as_str) == Some("Chapter two")).await;
    run.on_pdf(cx, |pdf, _, cx| pdf.follow_outline_for_test(0, cx));
    let fit = run.until(2000, cx, |pdf| pdf.page() == 2 && pdf.zoom_value() == "page-fit").await;
    check.ok(
        "the outline's Chapter two shows page 2 at Fit page",
        fit,
        format!("{:?}", run.read_pdf(cx, |pdf| (pdf.page(), pdf.zoom_value().to_owned()))),
    );
    run.on_pdf(cx, |pdf, _, cx| pdf.set_zoom("page-width", cx));
}

/// Highlighting: the selection bar's colour writes the passage into the
/// PDF's highlights note (`Book notes/Reading/Reading.md`, created then),
/// which paints it; a click on it opens its editor, which recolours and
/// removes; a second highlight goes in document order; reopening restores.
async fn highlight(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_file(run, "Reading.pdf", cx).await;
    run.on_pdf(cx, |pdf, _, cx| pdf.go(2, cx));
    run.until(3000, cx, |pdf| pdf.has_text(1)).await;
    let vault = run.act(cx, |ws, _, _| ws.vault().to_path_buf()).unwrap_or_default();
    let note = vault.join("Book notes/Reading/Reading.md");
    let _ = std::fs::remove_file(&note);
    COPY_LOG.lock().unwrap().as_mut().unwrap().clear();
    // The third line, then the first: the note keeps document order.
    run.on_pdf(cx, |pdf, _, cx| pdf.select_for_test(1, 4, 0, 38, cx));
    run.on_pdf(cx, |pdf, _, cx| pdf.highlight("Yellow", cx));
    run.until(3000, cx, |_| note.is_file()).await;
    run.on_pdf(cx, |pdf, _, cx| pdf.select_for_test(1, 2, 0, 27, cx));
    run.on_pdf(cx, |pdf, _, cx| pdf.highlight("Important", cx));
    let painted = run
        .until(5000, cx, |pdf| {
            pdf.highlight_locations(2).iter().any(|l| l.selection == Some([2, 0, 2, 27]) && l.color.as_deref() == Some("#bb61e5"))
        })
        .await;
    let text = std::fs::read_to_string(&note).unwrap_or_default();
    check.ok(
        "a colour on the bar writes the highlight into the PDF's highlights note",
        // The vault's new-note properties (date, tags…) come first, as a
        // book note's do.
        text.starts_with("---\n")
            && text.contains("\npdf: \"[[/Reading.pdf]]\"\n")
            && text.ends_with("---\n\n## Notes\n- \n\n## Highlights\n- “A useful passage on page 2.” ([[/Reading.pdf#page=2&selection=2,0,2,27&color=Important|p.2]])\n- “Copy a quote and return to its source.” ([[/Reading.pdf#page=2&selection=4,0,4,38&color=Yellow|p.2]])\n"),
        format!("{text:?}"),
    );
    check.ok("the highlight paints at once", painted, format!("{:?}", run.read_pdf(cx, |pdf| pdf.highlight_locations(2))));
    check.ok("highlighting copies nothing", run.copies().is_empty(), format!("{:?}", run.copies()));
    let known = run.read_pdf(cx, |pdf| pdf.highlights_note().map(str::to_owned)).flatten();
    check.ok("the pane knows its highlights note", known.as_deref() == Some("Book notes/Reading/Reading.md"), format!("{known:?}"));
    run.on_pdf(cx, |pdf, _, cx| pdf.set_zoom("0.75", cx));
    run.until(2000, cx, |pdf| pdf.timing.zoom_started.is_none()).await;
    run.until(600, cx, |_| false).await;
    run.shot("highlight");
    // A click on the highlight opens its editor.
    if let Some(at) = text_point(run, cx, 1, 2, 5) {
        run.mouse(mac::MouseKind::Down, f32::from(at.x), f32::from(at.y));
        run.mouse(mac::MouseKind::Up, f32::from(at.x), f32::from(at.y));
    }
    for _ in 0..20 {
        run.draw();
        run.wait(15, cx).await;
    }
    let editor = run
        .read_pdf(cx, |pdf| {
            pdf.editor_location().is_some_and(|l| l.selection == Some([2, 0, 2, 27])) && pdf.floating_drawn() == Some("editor")
        })
        .unwrap_or(false);
    check.ok(
        "a click on a highlight opens its editor without another event",
        editor,
        format!("{:?}", run.read_pdf(cx, |pdf| (pdf.editor_location(), pdf.floating_drawn()))),
    );
    run.until(200, cx, |_| false).await;
    run.shot("highlight-editor");
    run.on_pdf(cx, |pdf, _, cx| pdf.recolor("Note", cx));
    let recoloured =
        run.until(3000, cx, |_| std::fs::read_to_string(&note).unwrap_or_default().contains("selection=2,0,2,27&color=Note|p.2")).await;
    check.ok("the editor recolours it in the note", recoloured, std::fs::read_to_string(&note).unwrap_or_default());
    run.on_pdf(cx, |pdf, _, cx| pdf.remove_highlight(cx));
    let removed = run
        .until(3000, cx, |pdf| {
            !std::fs::read_to_string(&note).unwrap_or_default().contains("A useful passage")
                && !pdf.highlight_locations(2).iter().any(|l| l.selection == Some([2, 0, 2, 27]) && l.color.as_deref() == Some("#086ddd"))
        })
        .await;
    check.ok("the editor removes it from the note and the page", removed, std::fs::read_to_string(&note).unwrap_or_default());
    // Reopen: the pane's state and the remaining highlight come back.
    run.act(cx, |ws, window, cx| {
        if let Some(id) = ws.active_pane() {
            ws.close(&id, window, cx);
        }
    });
    run.until(500, cx, |_| false).await;
    let reopened = open_file(run, "Reading.pdf", cx).await;
    let restored = run.until(5000, cx, |pdf| pdf.highlight_locations(2).iter().any(|l| l.selection == Some([4, 0, 4, 38]))).await;
    check.ok("reopening restores the highlight", reopened && restored, "missing");
    run.on_pdf(cx, |pdf, _, cx| pdf.set_zoom("page-width", cx));
}

/// The balloons: the page balloon opens a field that goes to a typed
/// page; a zoom shows the zoom balloon.
async fn balloons(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_file(run, "Reading.pdf", cx).await;
    run.on_pdf(cx, |pdf, _, cx| pdf.go(1, cx));
    run.until(1000, cx, |pdf| pdf.page() == 1).await;
    run.shot("page-balloon");
    // Its pill sits in the reading area's bottom-right corner.
    let bounds = run.read_pdf(cx, |pdf| pdf.bounds.get()).unwrap_or_default();
    let (x, y) = (f32::from(bounds.right()) - 19. - 30., f32::from(bounds.bottom()) - 12. - 14.);
    run.mouse(mac::MouseKind::Down, x, y);
    run.mouse(mac::MouseKind::Up, x, y);
    let entry = run.until(1000, cx, |pdf| pdf.page_entry_open()).await;
    check.ok("a click on the page balloon opens its field", entry, format!("clicked at {x}, {y}"));
    run.key(20, "3", 0);
    run.key(36, "\r", 0);
    let went = run.until(1500, cx, |pdf| pdf.page() == 3 && !pdf.page_entry_open()).await;
    check.ok("typing 3 and Enter goes to page 3", went, run.read_pdf(cx, |pdf| pdf.page()).unwrap_or_default());
    run.on_pdf(cx, |pdf, window, cx| pdf.focus(window, cx));
    run.key(24, "=", CMD);
    let zoom = run.until(500, cx, |pdf| pdf.zoom_balloon()).await;
    check.ok("a zoom shows the zoom balloon", zoom, "hidden");
    run.shot("zoom-balloon");
    run.on_pdf(cx, |pdf, _, cx| pdf.set_zoom("page-width", cx));
    run.until(2000, cx, |pdf| !pdf.zoom_balloon()).await;
}

async fn sidebar(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_file(run, "Reading.pdf", cx).await;
    run.on_pdf(cx, |pdf, _, cx| {
        pdf.toggle_sidebar(true, cx);
        pdf.set_sidebar_mode(crate::pdf::SidebarMode::Thumbnails, cx);
    });
    let thumbs = run.until(4000, cx, |pdf| pdf.thumbnails_ready(3)).await;
    check.ok("the sidebar draws the thumbnails", thumbs, "missing previews");
    run.shot("thumbnails");
    run.on_pdf(cx, |pdf, _, cx| pdf.set_sidebar_mode(crate::pdf::SidebarMode::Outline, cx));
    run.until(2000, cx, |pdf| !pdf.outline_titles().is_empty()).await;
    run.until(300, cx, |_| false).await;
    run.shot("outline");
    run.on_pdf(cx, |pdf, _, cx| pdf.set_sidebar_mode(crate::pdf::SidebarMode::Annotations, cx));
    run.until(600, cx, |_| false).await;
    run.shot("annotations");
    // Drag the sidebar's edge 50 px to the right, then on to 120 px, past
    // its maximum (65% of the pane; the pane is 562 px wide here, so 365).
    // The sidebar follows the pointer, stops at the maximum, and stays docked
    // (or overlaid) throughout: its live width once flipped it between the
    // two mid-drag, and the maximum between 365 and about 500 with it.
    let edge = run.read_pdf(cx, |pdf| pdf.sidebar_edge()).unwrap_or(point(px(0.), px(0.)));
    let (max, overlay) = run.read_pdf(cx, |pdf| (pdf.sidebar_max().round(), pdf.sidebar_overlaid)).unwrap_or_default();
    let down = |x: f32, y: f32| {
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: point(px(x), px(y)),
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        })
    };
    let moved = |x: f32, y: f32| {
        PlatformInput::MouseMove(MouseMoveEvent {
            position: point(px(x), px(y)),
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        })
    };
    let up = |x: f32, y: f32| {
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: point(px(x), px(y)),
            modifiers: Modifiers::default(),
            click_count: 1,
        })
    };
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
    // The toolbar's Select an area button shows pressed.
    run.until(200, cx, |_| false).await;
    run.shot("area-mode");
    let Some(start) = text_point(run, cx, 1, 2, 0) else { return };
    let (x, y) = (f32::from(start.x), f32::from(start.y));
    run.mouse(mac::MouseKind::Down, x, y - 20.);
    for step in 1..=5 {
        run.mouse(mac::MouseKind::Dragged, x + 26. * step as f32, y - 20. + 14. * step as f32);
        run.wait(8, cx).await;
    }
    run.mouse(mac::MouseKind::Up, x + 130., y + 50.);
    let bar = run.until(500, cx, |pdf| pdf.selection_bar_open()).await;
    check.ok("an area shows the selection bar", bar, "no bar");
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

const SHIFT: usize = 1 << 17;

/// Zathura's zoom keys in Vim mode, typed as real key events.
async fn vim_zoom(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_file(run, "Reading.pdf", cx).await;
    cx.update(|cx| crate::keymap::set_mode(crate::keymap::Mode::Vim, cx));
    run.on_pdf(cx, |pdf, _, cx| pdf.set_zoom("0.5", cx));
    run.until(2000, cx, |pdf| pdf.timing.zoom_started.is_none()).await;
    run.on_pdf(cx, |pdf, window, cx| pdf.focus(window, cx));
    run.wait(100, cx).await;
    let scale = |run: &Run, cx: &mut AsyncApp| run.read_pdf(cx, |pdf| pdf.scale()).unwrap_or_default();
    // (key code, text, modifiers) per key; what the zoom should then be.
    let steps: [(&str, &[(u16, &str, usize)], f64); 6] = [
        ("`+` zooms in by 10%", &[(24, "+", SHIFT)], 0.55),
        ("`-` zooms out", &[(27, "-", 0)], 0.5),
        ("`zi` zooms in", &[(6, "z", 0), (34, "i", 0)], 0.55),
        ("`zo` zooms out", &[(6, "z", 0), (31, "o", 0)], 0.5),
        ("`=` shows the actual size", &[(24, "=", 0)], 1.0),
        ("`+` with the keypad's plus zooms in", &[(69, "+", 0)], 1.1),
    ];
    for (name, keys, want) in steps {
        for (code, text, mods) in keys {
            run.key(*code, text, *mods);
        }
        let done = run.until(2000, cx, |pdf| (pdf.scale() - want).abs() < 1e-9).await;
        check.ok(&format!("vim: {name}"), done, scale(run, cx));
    }
    run.on_pdf(cx, |pdf, _, cx| pdf.set_zoom("0.5", cx));
    run.key(6, "z", 0);
    run.key(29, "0", 0);
    let actual = run.until(2000, cx, |pdf| pdf.zoom_value() == "1").await;
    check.ok("vim: `z0` shows the actual size", actual, run.read_pdf(cx, |pdf| pdf.zoom_value().to_owned()).unwrap_or_default());
    run.key(1, "s", 0);
    let width = run.until(2000, cx, |pdf| pdf.zoom_value() == "page-width").await;
    check.ok("vim: `s` fits the width", width, run.read_pdf(cx, |pdf| pdf.zoom_value().to_owned()).unwrap_or_default());
    run.key(0, "a", 0);
    let page = run.until(2000, cx, |pdf| pdf.zoom_value() == "page-fit").await;
    check.ok("vim: `a` fits the page", page, run.read_pdf(cx, |pdf| pdf.zoom_value().to_owned()).unwrap_or_default());
    // As a person does it: focus elsewhere, a click on the page, then the keys.
    run.on_pdf(cx, |pdf, _, cx| pdf.set_zoom("0.5", cx));
    run.until(2000, cx, |pdf| pdf.timing.zoom_started.is_none()).await;
    run.act(cx, |_, window, cx| window.blur(cx));
    let center = run.read_pdf(cx, |pdf| pdf.reading_center()).unwrap_or(point(px(700.), px(500.)));
    run.mouse(mac::MouseKind::Moved, f32::from(center.x), f32::from(center.y));
    run.mouse(mac::MouseKind::Down, f32::from(center.x), f32::from(center.y));
    run.mouse(mac::MouseKind::Up, f32::from(center.x), f32::from(center.y));
    run.wait(100, cx).await;
    let contexts = run
        .window
        .update(cx, |_, window, _| window.context_stack().iter().map(|c| format!("{c:?}")).collect::<Vec<_>>().join(" > "))
        .unwrap_or_default();
    log::info!("pdf: after a click on the page, focus contexts: {contexts}");
    run.key(24, "+", SHIFT);
    let clicked_in = run.until(2000, cx, |pdf| (pdf.scale() - 0.55).abs() < 1e-9).await;
    check.ok("vim: after a click on the page, `+` zooms in", clicked_in, scale(run, cx));
    run.key(27, "-", 0);
    let clicked_out = run.until(2000, cx, |pdf| (pdf.scale() - 0.5).abs() < 1e-9).await;
    check.ok("vim: after a click on the page, `-` zooms out", clicked_out, scale(run, cx));
    cx.update(|cx| crate::keymap::set_mode(crate::keymap::Mode::Regular, cx));
    run.on_pdf(cx, |pdf, _, cx| pdf.set_zoom("page-width", cx));
}

async fn modes(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    use crate::pdf::layout::{ScrollMode, SpreadMode};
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
    check.ok(
        "odd spreads pair pages 1 and 2",
        spread.len() == 3 && spread[0].y == spread[1].y && spread[2].y > spread[0].y,
        format!("{spread:?}"),
    );
    run.shot("spreads");
    run.on_pdf(cx, |pdf, _, cx| {
        pdf.set_modes(ScrollMode::Vertical, SpreadMode::None, cx);
        pdf.set_zoom("page-width", cx);
    });
}

/// Calls an app tool as a chat would, through the tools' host.
async fn call_tool(run: &Run, name: &str, args: serde_json::Value, cx: &mut AsyncApp) -> crate::app_tools::ToolResult {
    let vault = run.act(cx, |ws, _, _| ws.vault().to_path_buf()).unwrap_or_default();
    let call = crate::app_tools::Call { name: name.into(), args: crate::app_tools::Args::from_value(&args), vault, chat: None };
    let started = Instant::now();
    let task = cx.update(|cx| crate::app_tools::host::run(call, cx));
    let result = task.await;
    log::info!("pdf: {name} answered in {:.0} ms", started.elapsed().as_secs_f64() * 1000.);
    result
}

async fn tools(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    use serde_json::json;
    // Links.pdf is read as a closed file: earlier steps (`links`) may have left it open.
    run.act(cx, |ws, window, cx| {
        let open: Vec<String> =
            ws.ordered_panes().into_iter().filter(|id| ws.pane(id).is_some_and(|p| p.resource.as_deref() == Some("Links.pdf"))).collect();
        for id in open {
            ws.close(&id, window, cx);
        }
    });
    open_file(run, "Reading.pdf", cx).await;
    run.on_pdf(cx, |pdf, _, cx| pdf.go(2, cx));
    run.until(3000, cx, |pdf| pdf.page() == 2 && pdf.index_state().is_some()).await;
    let page_two = "Reading and remembering - 2\nA useful passage on page 2.\nKnowledge grows through connections.\nCopy a quote and return to its source.";

    let state = call_tool(run, "reader_state", json!({}), cx).await;
    let ok = state.success
        && state.text.contains("PDF Reading.pdf [on screen]\n  page 2 of 3, zoom")
        && state.text.contains("cite as [[Reading.pdf#page=2|Reading, page 2]]")
        && state.text.contains("page 2 text: “Reading and remembering - 2 A useful passage on page 2.");
    check.ok("reader_state describes the open PDF", ok, &state.text);

    let read = call_tool(run, "read_pdf", json!({ "path": "Reading.pdf" }), cx).await;
    let ok = read.success
        && read.text.starts_with("PDF Reading.pdf, 3 pages — the page open in the reader (2).")
        && read.text.contains(&format!("--- page 2 — cite as [[Reading.pdf#page=2]] ---\n{page_two}"));
    check.ok("read_pdf reads the reader's page", ok, &read.text);

    // Links.pdf isn't open: its text index and model are the file's.
    let closed = call_tool(run, "read_pdf", json!({ "path": "Links.pdf", "pages": "2-3" }), cx).await;
    let ok = closed.success
        && closed.text.contains(page_two)
        && closed.text.contains("--- page 3 — cite as [[Links.pdf#page=3]] ---\nReading and remembering - 3")
        && !closed.text.contains("page 1 ");
    check.ok("read_pdf reads a closed PDF's pages", ok, &closed.text);

    let outline = call_tool(run, "document_outline", json!({ "path": "Reading.pdf" }), cx).await;
    let ok = outline.success
        && outline.text == "PDF Reading.pdf\n3 pages; the reader is on page 2\n\nOutline (page numbers):\n- Chapter two — p. 2";
    check.ok("document_outline lists the outline with pages", ok, &outline.text);
    let outline = call_tool(run, "document_outline", json!({ "path": "Links.pdf" }), cx).await;
    check.ok(
        "document_outline reads a closed PDF",
        outline.success && outline.text.ends_with("- Chapter two — p. 2") && outline.text.contains("3 pages\n"),
        &outline.text,
    );

    let found = call_tool(run, "search_document", json!({ "path": "Reading.pdf", "query": "USEFUL passage" }), cx).await;
    let ok = found.success && found.text.starts_with("3 matches for “USEFUL passage” in Reading.pdf (cite pages as [[Reading.pdf#page=N]]):\n- p. 1: Reading and remembering - 1 A useful passage on page 1.") && found.text.contains("\n- p. 3: ");
    check.ok("search_document finds a phrase on every page", ok, &found.text);

    let view = call_tool(run, "view_pdf_page", json!({ "path": "Reading.pdf", "page": 2 }), cx).await;
    let picture = view.images.first().and_then(|image| {
        use base64::Engine as _;
        let png = base64::engine::general_purpose::STANDARD.decode(&image.data).ok()?;
        let decoded = image::load_from_memory(&png).ok()?.to_rgb8();
        // The heading's ink: dark pixels in the page's top quarter.
        let dark = decoded.enumerate_pixels().filter(|(_, y, p)| *y < decoded.height() / 4 && p.0.iter().all(|c| *c < 80)).count();
        Some((image.mime.clone(), decoded.width(), decoded.height(), dark))
    });
    let ok = view.success
        && view.text.starts_with("PDF Reading.pdf, page 2 of 3, drawn 928 × 1200 px")
        && matches!(&picture, Some((mime, 928, 1200, dark)) if mime == "image/png" && *dark > 200);
    check.ok("view_pdf_page returns the page as a PNG", ok, format!("{} {picture:?}", view.text));

    let missing = call_tool(run, "read_pdf", json!({ "path": "Missing.pdf" }), cx).await;
    check.ok(
        "a missing PDF is an answer with a hint",
        !missing.success && missing.text.starts_with("No PDF at \"Missing.pdf\""),
        &missing.text,
    );
    let range = call_tool(run, "read_pdf", json!({ "path": "Reading.pdf", "pages": "4" }), cx).await;
    check.ok("pages outside the PDF say its range", !range.success && range.text == "Pages run from 1 to 3.", &range.text);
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
        pdf.set_sidebar_mode(crate::pdf::SidebarMode::Thumbnails, cx);
    });
    run.until(4000, cx, |pdf| pdf.thumbnails_ready(2)).await;
    settle(run, cx).await;
    run.pane_shot("thumbnails", cx);
    run.on_pdf(cx, |pdf, _, cx| pdf.set_sidebar_mode(crate::pdf::SidebarMode::Outline, cx));
    run.until(2000, cx, |pdf| !pdf.outline_titles().is_empty()).await;
    settle(run, cx).await;
    run.pane_shot("outline", cx);
    run.on_pdf(cx, |pdf, _, cx| pdf.set_sidebar_mode(crate::pdf::SidebarMode::Annotations, cx));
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
        log::info!(
            "pdf: perf: {label} search for {query:?}: first hit {first:?} ms, all {pages} pages {done:?} ms, {total} matches (finished {finished}); index {index:?}"
        );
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
        run.dispatch(
            cx,
            PlatformInput::ScrollWheel(ScrollWheelEvent {
                position: center,
                delta: ScrollDelta::Pixels(point(px(0.), px(-velocity))),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
            }),
        );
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
    log::info!(
        "pdf: perf: fling frame work p50 {w50:.2} / p95 {w95:.2} / max {wmax:.2} ms (the pane's own prepaint p50 {p50:.2} / p95 {p95:.2} / max {pmax:.2} ms over {} frames); intervals p50 {i50:.2} / p95 {i95:.2} / max {imax:.2} ms; load average {}",
        pane_work.len(),
        load_average()
    );
    log::info!(
        "pdf: perf: of {frames} fling frames, {stand_ins} showed a stand-in somewhere (preview or earlier zoom), {missing} page draws had no bitmap at all"
    );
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
