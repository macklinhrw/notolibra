//! The reader's off-screen check
//! (`NOTOLIBRA_CAPTURE=<dir/name.png> NOTOLIBRA_EPUB_TEST=1`): a hidden
//! window, a scratch vault under the temporary folder ([`scratch_vault`])
//! holding the generated fixture book (`epub_engine::fixture`) and a
//! settings note naming a books folder, the run's own profile for positions
//! and preferences. Nothing real is opened or written, and the system
//! clipboard is never touched (copied quotes are recorded here instead).
//!
//! It opens the book from Files, as a click does; turns pages with keys and
//! with taps in the outer thirds; toggles the chrome with a centre tap;
//! goes through the contents; changes text size, page colour and
//! emphasis; selects a word with a double click and highlights it; adds a
//! comment, a bookmark; checks the book note and bookmarks note in the
//! books folder; resizes the window; closes the tab and reopens the book at
//! its saved position. It measures the time to the first page, page-turn
//! frames, relayout after a resize and a setting change, and memory, and
//! saves pictures beside the capture path to compare with the Electron
//! reader's (`archive/electron/scripts/native-editor/capture-electron-epub.mjs`; native/README.md).
//! `NOTOLIBRA_EPUB_TEST=tools` checks the chat's reader tools on the
//! open book and on a copy that isn't open.
//! `NOTOLIBRA_EPUB_TEST=chat` checks the selection bar's Add to chat.
//! `NOTOLIBRA_EPUB_TEST=read` checks reading aloud, with the voice silent
//! (`NOTOLIBRA_TTS_SILENT`, 20 times real time).
//! `NOTOLIBRA_EPUB_TEST=keys` drives the library and the reader by keyboard
//! alone (`check/keys.rs`).
//! `NOTOLIBRA_EPUB_TEST=library` checks the Books library's folders
//! (`check/library.rs`).
//! `NOTOLIBRA_EPUB_TEST=hard` checks the generated hard books instead
//! (forced breaks, right to left, fixed-layout spreads), `=all` both.
//! Each check logs `epub: PASS` or `epub: FAIL`, then a summary.

use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod keys;
mod library;

pub use crate::epub::clipboard_seam::{clipboard, set_testing};

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-epub-test-{}", std::process::id()))
}

/// The book under test: `NOTOLIBRA_EPUB_FILE` (copied), else the fixture.
pub const BOOK: &str = "Books/Attention.epub";

/// A fresh scratch vault: a note, the book, and settings naming the books
/// folder `Reading`.
pub fn scratch_vault() -> PathBuf {
    let vault = scratch_dir().join("Notes");
    let _ = std::fs::remove_dir_all(&vault);
    let _ = std::fs::create_dir_all(vault.join("Books"));
    let _ = std::fs::create_dir_all(vault.join(".second-brain"));
    let _ = std::fs::write(vault.join("Welcome.md"), "# Welcome\n\nA note.\n");
    let _ = std::fs::write(vault.join(".second-brain/settings.md"), "---\nreadingNotesFolder: Reading\n---\n\n# Workspace settings\n");
    let book = vault.join(BOOK);
    match std::env::var_os("NOTOLIBRA_EPUB_FILE") {
        Some(file) => {
            let _ = std::fs::copy(file, &book);
        }
        None => {
            let _ = epub_engine::fixture::write(&book);
        }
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
            log::info!("epub: PASS {name}");
        } else {
            log::error!("epub: FAIL {name}: {detail}");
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
    vault: PathBuf,
}

/// The process's physical footprint in MB (what Activity Monitor shows).
fn footprint_mb() -> f64 {
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    let result =
        unsafe { libc::proc_pid_rusage(std::process::id() as i32, libc::RUSAGE_INFO_V4, &mut info as *mut _ as *mut libc::rusage_info_t) };
    if result == 0 { info.ri_phys_footprint as f64 / 1_048_576. } else { 0. }
}

fn percentile(values: &[f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

impl Run {
    fn ns(&self) -> *mut objc2::runtime::AnyObject {
        self.ns as *mut _
    }

    fn draw(&self) {
        crate::capture::mac::draw_frame(self.ns());
    }

    async fn wait(&self, ms: u64, cx: &AsyncApp) {
        cx.background_executor().timer(Duration::from_millis(ms)).await;
    }

    /// Draws frames for `ms`, so tasks finish and fades settle.
    async fn frames(&self, ms: u64, cx: &mut AsyncApp) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            self.notify(cx);
            self.draw();
            self.wait(8, cx).await;
        }
    }

    fn notify(&self, cx: &mut AsyncApp) {
        if let Some(reader) = self.reader(cx) {
            let _ = cx.update(|cx| reader.update(cx, |_, cx| cx.notify()));
        }
    }

    fn shot(&self, name: &str) {
        self.draw();
        let file = self.dir.join(format!("{}-{name}.png", self.stem));
        match crate::capture::mac::save_window_png(self.ns(), &file) {
            Ok(()) => log::info!("epub: saved {}", file.display()),
            Err(error) => log::error!("epub: cannot save {}: {error:#}", file.display()),
        }
    }

    fn reader(&self, cx: &mut AsyncApp) -> Option<Entity<crate::epub::EpubPane>> {
        cx.update(|cx| self.workspace.read(cx).first_epub())
    }

    fn read<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&crate::epub::EpubPane, &App) -> R) -> Option<R> {
        let reader = self.reader(cx)?;
        Some(cx.update(|cx| f(reader.read(cx), cx)))
    }

    fn act(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut crate::epub::EpubPane, &mut Window, &mut Context<crate::epub::EpubPane>)) {
        let Some(reader) = self.reader(cx) else { return };
        let _ = self.window.update(cx, |_, window, cx| reader.update(cx, |reader, cx| f(reader, window, cx)));
    }

    fn workspace_act(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut PaneWorkspace, &mut Window, &mut Context<PaneWorkspace>)) {
        let workspace = self.workspace.clone();
        let _ = self.window.update(cx, |_, window, cx| workspace.update(cx, |ws, cx| f(ws, window, cx)));
    }

    fn key(&self, code: u16, text: &str) {
        crate::capture::mac::post_key_with(self.ns(), code, text, 0);
        self.draw();
    }

    fn mouse(&self, cx: &mut AsyncApp, position: Point<Pixels>, clicks: usize) {
        let _ = self.window.update(cx, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: Modifiers::default(),
                    click_count: clicks,
                    first_mouse: false,
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: Modifiers::default(),
                    click_count: clicks,
                }),
                cx,
            );
        });
        self.draw();
    }

    fn hover(&self, cx: &mut AsyncApp, position: Point<Pixels>) {
        let _ = self.window.update(cx, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: None, modifiers: Modifiers::default() }),
                cx,
            );
        });
        self.draw();
    }

    /// The page label (`n of m`) and position shown now.
    fn page(&self, cx: &mut AsyncApp) -> (usize, usize, usize, String) {
        self.read(cx, |reader, _| reader.current().map(|s| (s.place.section, s.info.page, s.info.pages, s.info.start.clone())))
            .flatten()
            .unwrap_or_default()
    }

    async fn until(&self, cx: &mut AsyncApp, ms: u64, f: impl Fn(&crate::epub::EpubPane) -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            if self.read(cx, |reader, _| f(reader)).unwrap_or(false) {
                return true;
            }
            self.notify(cx);
            self.draw();
            self.wait(5, cx).await;
        }
        false
    }

    /// A point on the reading row at fraction `x` of its width, mid-height.
    fn row_point(&self, cx: &mut AsyncApp, x: f32, y: f32) -> Point<Pixels> {
        self.read(cx, |reader, _| {
            let bounds = reader.reading_bounds.get();
            point(bounds.left() + bounds.size.width * x, bounds.top() + bounds.size.height * y)
        })
        .unwrap_or_default()
    }

    /// A point inside the first column's text, at the first line of the
    /// third paragraph on the page, in the reading row's centre third (a
    /// double click in the outer thirds turns pages instead).
    fn word_point(&self, cx: &mut AsyncApp) -> Option<Point<Pixels>> {
        self.read(cx, |reader, _| {
            let shown = reader.shown()?;
            let book = reader.book_bounds.get();
            let row = reader.reading_bounds.get();
            let g = shown.geometry;
            let column_right = book.left() + px(g.column_x(0) + g.column_width);
            let x = (row.left() + row.size.width * 0.36).max(book.left() + px(g.column_x(0) + 40.)).min(column_right - px(40.));
            Some(point(x, book.top() + px(g.container_y + 200.)))
        })
        .flatten()
    }

    fn files(&self, folder: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut stack = vec![self.vault.join(folder)];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if let Ok(relative) = path.strip_prefix(&self.vault) {
                    out.push(relative.to_string_lossy().into_owned());
                }
            }
        }
        out.sort();
        out
    }
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, capture: &Path, cx: &mut AsyncApp) {
    set_testing();
    let ns = window.update(cx, |_, window, _| crate::capture::mac::ns_window(window).map_or(0, |p| p as usize)).unwrap_or(0);
    let vault = cx.update(|cx| crate::appearance::vault(cx).map(Path::to_path_buf)).unwrap_or_else(scratch_vault);
    let run = Run {
        workspace,
        window,
        ns,
        dir: capture.parent().map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir),
        stem: capture.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "native".into()),
        vault: vault.clone(),
    };
    let _ = std::fs::create_dir_all(&run.dir);
    let mut check = Check { passed: 0, failed: Vec::new() };
    let (width, height) = std::env::var("NOTOLIBRA_EPUB_SIZE")
        .ok()
        .and_then(|s| s.split_once('x').map(|(w, h)| (w.parse().unwrap_or(1600.), h.parse().unwrap_or(1000.))))
        .unwrap_or((1600., 1000.));
    crate::capture::mac::set_content_size(run.ns(), width, height);
    run.frames(300, cx).await;
    let memory_before = footprint_mb();
    if std::env::var_os("NOTOLIBRA_EPUB_FOOTPRINT").is_some()
        && let Ok(out) = std::process::Command::new("/usr/bin/footprint").arg("-p").arg(std::process::id().to_string()).output()
    {
        for line in String::from_utf8_lossy(&out.stdout).lines().take(40) {
            log::info!("epub: footprint-before {line}");
        }
    }

    // `NOTOLIBRA_EPUB_TEST=hard` checks only the generated hard books;
    // `=all` runs them after the fixture's checks.
    let mode = std::env::var("NOTOLIBRA_EPUB_TEST").unwrap_or_default();
    if mode == "turns" {
        turn_latency(&run, &mut check, &vault, cx).await;
        log::info!("epub: {} passed, {} failed {:?}", check.passed, check.failed.len(), check.failed);
        let _ = std::fs::remove_dir_all(scratch_dir());
        return;
    }
    if mode == "chrome" {
        chrome_checks(&run, &mut check, &vault, cx).await;
        log::info!("epub: {} passed, {} failed {:?}", check.passed, check.failed.len(), check.failed);
        let _ = std::fs::remove_dir_all(scratch_dir());
        return;
    }
    if mode == "tools" {
        reader_tools(&run, &mut check, &vault, cx).await;
        log::info!("epub: {} passed, {} failed {:?}", check.passed, check.failed.len(), check.failed);
        let _ = std::fs::remove_dir_all(scratch_dir());
        return;
    }
    if mode == "chat" {
        add_to_chat(&run, &mut check, &vault, cx).await;
        log::info!("epub: {} passed, {} failed {:?}", check.passed, check.failed.len(), check.failed);
        let _ = std::fs::remove_dir_all(scratch_dir());
        return;
    }
    if mode == "read" {
        read_aloud(&run, &mut check, &vault, cx).await;
        log::info!("epub: {} passed, {} failed {:?}", check.passed, check.failed.len(), check.failed);
        let _ = std::fs::remove_dir_all(scratch_dir());
        return;
    }
    if mode == "keys" {
        keys::run(&run, &mut check, &vault, cx).await;
        log::info!("epub: {} passed, {} failed {:?}", check.passed, check.failed.len(), check.failed);
        let _ = std::fs::remove_dir_all(scratch_dir());
        return;
    }
    if mode == "library" {
        library::run(&run, &mut check, &vault, cx).await;
        log::info!("epub: {} passed, {} failed {:?}", check.passed, check.failed.len(), check.failed);
        let _ = std::fs::remove_dir_all(scratch_dir());
        return;
    }
    if mode == "hard" {
        hard_books(&run, &mut check, &vault, cx).await;
        log::info!("epub: {} passed, {} failed {:?}", check.passed, check.failed.len(), check.failed);
        let _ = std::fs::remove_dir_all(scratch_dir());
        return;
    }

    // Open the book as Files does.
    let book = vault.join(BOOK);
    let opened = Instant::now();
    run.workspace_act(cx, |ws, window, cx| {
        ws.open_note(&book, None, crate::host::LinkOptions::default(), None, false, window, cx);
    });
    let ready = run.until(cx, 15000, |reader| reader.is_ready()).await;
    let first_page = opened.elapsed().as_secs_f64() * 1e3;
    check.ok("opens from Files", ready, run.read(cx, |r, _| r.error().map(str::to_owned)).flatten().unwrap_or_default());
    let engine_first = run.read(cx, |r, _| r.first_page_ms).flatten().unwrap_or(0.);
    log::info!(
        "epub: METRIC first page {first_page:.1} ms after the open request (engine reports {engine_first:.1} ms from the worker's start)"
    );
    // The reader's group fills the workspace, as in the Electron capture.
    run.workspace_act(cx, |ws, window, cx| {
        if let Some(group) = ws.active_group() {
            ws.toggle_maximize(&group, window, cx);
        }
    });
    run.frames(600, cx).await;
    let title = run.read(cx, |r, _| r.title().to_string()).unwrap_or_default();
    check.ok("title from the package", title == "The Art of Paying Attention", &title);
    run.frames(1500, cx).await;
    let centre = run.row_point(cx, 0.5, 0.5);
    run.hover(cx, centre);
    run.frames(1300, cx).await;
    run.shot("hidden");
    let bottom = run.row_point(cx, 0.5, 0.98);
    run.hover(cx, bottom);
    run.frames(400, cx).await;
    run.shot("revealed");

    // Keys.
    let (_, page, pages, _) = run.page(cx);
    check.ok("starts on the first page", page == 1 && pages > 2, format!("{page} of {pages}"));
    run.key(124, "\u{f703}");
    run.frames(150, cx).await;
    run.key(121, "\u{f72d}");
    run.frames(150, cx).await;
    let (_, after, _, _) = run.page(cx);
    check.ok("→ and Page Down turn pages", after == 3, format!("page {after}"));
    run.key(123, "\u{f702}");
    run.frames(150, cx).await;
    check.ok("← turns back", run.page(cx).1 == 2, format!("page {}", run.page(cx).1));

    // Taps: outer thirds turn after the double-click delay; the centre pins the chrome.
    let right = run.row_point(cx, 0.85, 0.5);
    run.mouse(cx, right, 1);
    run.frames(400, cx).await;
    check.ok("a tap in the right third turns forward", run.page(cx).1 == 3, format!("page {}", run.page(cx).1));
    let left = run.row_point(cx, 0.15, 0.5);
    run.mouse(cx, left, 1);
    run.frames(400, cx).await;
    check.ok("a tap in the left third turns back", run.page(cx).1 == 2, format!("page {}", run.page(cx).1));
    run.mouse(cx, centre, 1);
    run.frames(400, cx).await;
    let pinned = run.read(cx, |r, _| r.pinned).unwrap_or(false);
    check.ok("a centre tap pins the chrome", pinned && run.page(cx).1 == 2, format!("pinned {pinned}"));
    run.mouse(cx, centre, 1);
    run.frames(400, cx).await;

    // Page-turn frames, with neighbours ready: 30 turns forward, 30 back.
    run.frames(600, cx).await;
    let mut frames = Vec::new();
    let mut stalls = 0;
    for index in 0..60 {
        let forward = index < 30;
        let before = run.page(cx);
        let possible = run
            .read(cx, |reader, _| reader.current().is_some_and(|s| if forward { s.next.is_some() } else { s.previous.is_some() }))
            .unwrap_or(false);
        if !possible {
            continue;
        }
        let started = Instant::now();
        run.act(cx, |reader, _, cx| reader.turn(forward, cx));
        run.draw();
        frames.push(started.elapsed().as_secs_f64() * 1e3);
        if run.page(cx) == before {
            stalls += 1;
            run.until(cx, 2000, |reader| reader.current().is_some()).await;
        }
        run.frames(40, cx).await;
    }
    log::info!(
        "epub: METRIC page turn frame p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms over {} turns ({} waited for the engine)",
        percentile(&frames, 0.5),
        percentile(&frames, 0.95),
        frames.iter().copied().fold(0., f64::max),
        frames.len(),
        stalls
    );
    check.ok("page turns draw within a 120 Hz frame", percentile(&frames, 0.95) < 8.3, format!("p95 {:.2} ms", percentile(&frames, 0.95)));
    let memory_reading = footprint_mb();
    if std::env::var_os("NOTOLIBRA_EPUB_FOOTPRINT").is_some() {
        // Where the memory is, for the README's breakdown.
        if let Ok(out) = std::process::Command::new("/usr/bin/footprint").arg("-p").arg(std::process::id().to_string()).output() {
            for line in String::from_utf8_lossy(&out.stdout).lines().take(40) {
                log::info!("epub: footprint {line}");
            }
        }
    }

    // Contents.
    run.act(cx, |reader, _, cx| reader.set_sidebar(Some(crate::epub::SidebarTab::Contents), cx));
    run.frames(300, cx).await;
    run.shot("contents");
    run.act(cx, |reader, _, cx| {
        reader.go_to(epub_engine::Target::Href("OEBPS/two.xhtml".into()), cx);
        reader.set_sidebar(None, cx);
    });
    let chapter = run.until(cx, 5000, |reader| reader.current().is_some_and(|s| s.info.chapter == "The shape of a question")).await;
    check.ok(
        "contents go to a chapter",
        chapter,
        run.read(cx, |r, _| r.current().map(|s| s.info.chapter.clone())).flatten().unwrap_or_default(),
    );
    check.ok("the pane state remembers the drawer closed", run.read(cx, |r, _| r.sidebar().is_none()).unwrap_or(false), "open");
    run.act(cx, |reader, _, cx| reader.chapter(true, cx));
    let next = run.until(cx, 5000, |reader| reader.current().is_some_and(|s| s.info.chapter == "Keeping a reading practice")).await;
    check.ok("the next-chapter margin goes to chapter three", next, "");
    run.act(cx, |reader, _, cx| reader.chapter(false, cx));
    run.until(cx, 5000, |reader| reader.current().is_some_and(|s| s.info.chapter == "The shape of a question")).await;
    run.frames(300, cx).await;

    // Settings: text size, page colour, emphasis.
    let anchor = run.page(cx).3;
    let layouts = run.read(cx, |r, _| r.layouts).unwrap_or(0);
    let started = Instant::now();
    run.act(cx, |reader, _, cx| reader.change_preferences(|p| p.size += 2, cx));
    let relaid =
        run.until(cx, 5000, |reader| reader.layouts > layouts && reader.current().is_some_and(|s| s.generation == reader.generation)).await;
    let relayout = started.elapsed().as_secs_f64() * 1e3;
    log::info!(
        "epub: METRIC relayout after a text size change {relayout:.1} ms (engine {:.1} ms)",
        run.read(cx, |r, _| r.last_render_ms).unwrap_or(0.)
    );
    check.ok("text size lays the book out again", relaid, "");
    let saved = std::fs::read_to_string(crate::vaults::support_dir().unwrap_or(Path::new("/nonexistent")).join("epub-preferences.json"))
        .unwrap_or_default();
    check.ok("preferences are saved per vault", saved.contains("\"size\": 21") || saved.contains("\"size\":21"), &saved);
    let kept = run.page(cx).3;
    check.ok(
        "the passage stays after a relayout",
        epub::cfi::compare_str(&kept, &anchor) != std::cmp::Ordering::Greater || kept == anchor,
        format!("{anchor} → {kept}"),
    );
    run.act(cx, |reader, _, cx| {
        reader.settings_open = true;
        reader.more_open = true;
        cx.notify();
    });
    run.frames(300, cx).await;
    run.shot("settings");
    run.act(cx, |reader, _, cx| {
        reader.settings_open = false;
        reader.change_preferences(|p| p.theme = epub::preferences::PageTheme::Paper, cx);
    });
    run.until(cx, 5000, |reader| reader.current().is_some_and(|s| s.generation == reader.generation)).await;
    run.frames(1400, cx).await;
    run.shot("paper");
    let before_bionic = run.page(cx).3;
    run.act(cx, |reader, _, cx| reader.change_preferences(|p| p.bionic = true, cx));
    run.until(cx, 8000, |reader| reader.current().is_some_and(|s| s.generation == reader.generation)).await;
    run.frames(400, cx).await;
    run.shot("bionic");
    check.ok("emphasis keeps the position", run.page(cx).3 == before_bionic, format!("{before_bionic} → {}", run.page(cx).3));
    run.act(cx, |reader, _, cx| reader.reset_preferences(cx));
    run.until(cx, 8000, |reader| reader.current().is_some_and(|s| s.generation == reader.generation)).await;
    run.frames(400, cx).await;

    // Highlight a word: double click selects it, a swatch highlights it.
    if let Some(at) = run.word_point(cx) {
        run.mouse(cx, at, 1);
        run.frames(100, cx).await;
        let _ = run.window.update(cx, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: at,
                    modifiers: Modifiers::default(),
                    click_count: 2,
                    first_mouse: false,
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position: at,
                    modifiers: Modifiers::default(),
                    click_count: 2,
                }),
                cx,
            );
        });
        let selected = run.until(cx, 3000, |reader| reader.selection().is_some_and(|s| !s.dragging)).await;
        let word = run.read(cx, |r, _| r.selection().map(|s| s.text.clone())).flatten().unwrap_or_default();
        check.ok("a double click selects a word", selected && word.chars().count() > 1 && word.chars().all(char::is_alphabetic), &word);
        run.frames(200, cx).await;
        run.shot("selection");
        run.act(cx, |reader, _, cx| reader.copy_quote(cx));
        let copied = clipboard();
        check.ok(
            "copy makes a quote with its link",
            copied.last().is_some_and(|q| q.starts_with("> ") && q.contains("[[Books/Attention.epub#cfi=epubcfi(")),
            format!("{copied:?}"),
        );
        // Select again and highlight.
        let _ = run.window.update(cx, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: at,
                    modifiers: Modifiers::default(),
                    click_count: 2,
                    first_mouse: false,
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position: at,
                    modifiers: Modifiers::default(),
                    click_count: 2,
                }),
                cx,
            );
        });
        run.until(cx, 3000, |reader| reader.selection().is_some_and(|s| !s.dragging)).await;
        let cfi = run.read(cx, |r, _| r.selection().map(|s| s.cfi.clone())).flatten().unwrap_or_default();
        run.act(cx, |reader, _, cx| reader.highlight_selection(epub::highlights::HighlightColor::Yellow, false, None, cx));
        let note_path = "Reading/The Art of Paying Attention/The Art of Paying Attention.md";
        let written = run.until(cx, 5000, |_| run_file(&vault, note_path).is_some_and(|t| t.contains("color=yellow"))).await;
        let note = run_file(&vault, note_path).unwrap_or_default();
        check.ok(
            "the highlight is written to the book note in the books folder",
            written
                && note.contains("book: \"[[Books/Attention.epub]]\"")
                && note.contains(&format!("cfi={}", cfi.replace('[', "%5B").replace(']', "%5D").replace('^', "%5E"))),
            &note,
        );
        check.ok("the note groups it under its chapter", note.contains("## The shape of a question"), &note);
        let drawn = run
            .until(cx, 6000, |reader| {
                reader.current().is_some_and(|s| s.highlights.iter().any(|(c, rects)| *c == cfi && !rects.is_empty()))
            })
            .await;
        check.ok("the highlight is drawn from the note", drawn, &cfi);
        run.frames(300, cx).await;
        run.shot("highlight");
        // Recolour and comment through the editor.
        let anchor = run
            .read(cx, |reader, _| {
                reader.current().and_then(|s| s.highlights.iter().find(|(c, _)| *c == cfi).and_then(|(_, rects)| reader.anchor_of(rects)))
            })
            .flatten();
        if let Some(anchor) = anchor {
            run.act(cx, |reader, _, cx| reader.open_editor(cfi.clone(), anchor, true, cx));
            run.frames(300, cx).await;
            run.act(cx, |reader, _, cx| reader.recolor(epub::highlights::HighlightColor::Note, cx));
            run.frames(300, cx).await;
            run.act(cx, |reader, window, cx| {
                if let Some(field) = reader.comment.clone() {
                    field.update(cx, |field, cx| field.set_value("A thought about this.", window, cx));
                }
                reader.flush_comment(cx);
            });
            let commented = run
                .until(cx, 5000, |_| {
                    run_file(&vault, note_path).is_some_and(|t| t.contains("  - A thought about this.") && t.contains("color=note"))
                })
                .await;
            run.shot("highlight-editor");
            check.ok("recolouring and a comment edit the note's item", commented, run_file(&vault, note_path).unwrap_or_default());
            run.act(cx, |reader, _, cx| reader.close_editor(cx));
        } else {
            check.ok("the highlight has an anchor", false, "none");
        }
    } else {
        check.ok("a word to select", false, "no spread");
    }

    // A bookmark.
    run.act(cx, |reader, _, cx| reader.toggle_bookmark(cx));
    let marks_path = "Reading/The Art of Paying Attention/The Art of Paying Attention - Bookmarks.md";
    let marked = run.until(cx, 5000, |_| run_file(&vault, marks_path).is_some_and(|t| t.contains("#bookmark=epubcfi("))).await;
    let marks = run_file(&vault, marks_path).unwrap_or_default();
    check.ok(
        "a bookmark goes to the bookmarks note beside it",
        marked && marks.contains("bookmarks: \"[[Books/Attention.epub]]\""),
        &marks,
    );
    let filled = run.until(cx, 6000, |reader| !reader.marked().is_empty()).await;
    check.ok("the bookmark button shows the page is marked", filled, "");
    run.act(cx, |reader, _, cx| reader.set_sidebar(Some(crate::epub::SidebarTab::Bookmarks), cx));
    run.frames(400, cx).await;
    run.shot("bookmarks");
    run.act(cx, |reader, _, cx| reader.set_sidebar(Some(crate::epub::SidebarTab::Notes), cx));
    run.frames(600, cx).await;
    run.shot("notes");
    run.act(cx, |reader, _, cx| reader.set_sidebar(None, cx));
    check.ok("both notes share the book's folder", run.files("Reading").len() == 2, format!("{:?}", run.files("Reading")));

    // Resize: one layout after the size settles, the passage kept.
    let anchor = run.page(cx).3;
    let layouts = run.read(cx, |r, _| r.layouts).unwrap_or(0);
    let mut started = Instant::now();
    for step in 0..10 {
        crate::capture::mac::set_content_size(run.ns(), width - 30. * step as f64, height);
        started = Instant::now();
        run.frames(16, cx).await;
    }
    let settled =
        run.until(cx, 5000, |reader| reader.layouts > layouts && reader.current().is_some_and(|s| s.generation == reader.generation)).await;
    log::info!(
        "epub: METRIC relayout after resizing {:.1} ms after the last size change, 120 ms of it the settle delay (engine {:.1} ms); layouts {}",
        started.elapsed().as_secs_f64() * 1e3,
        run.read(cx, |r, _| r.last_render_ms).unwrap_or(0.),
        run.read(cx, |r, _| r.layouts).unwrap_or(0) - layouts
    );
    check.ok(
        "a resize lays out once, after it settles",
        settled && run.read(cx, |r, _| r.layouts).unwrap_or(0) == layouts + 1,
        format!("{} layouts", run.read(cx, |r, _| r.layouts).unwrap_or(0) - layouts),
    );
    let kept = run.page(cx).3;
    check.ok(
        "the passage stays after a resize",
        !kept.is_empty() && epub::cfi::compare_str(&kept, &anchor) != std::cmp::Ordering::Greater,
        format!("{anchor} → {kept}"),
    );
    crate::capture::mac::set_content_size(run.ns(), width, height);
    run.until(cx, 5000, |reader| reader.current().is_some_and(|s| s.generation == reader.generation)).await;
    run.frames(800, cx).await;

    // Close and reopen at the saved position.
    let position = run.page(cx);
    run.frames(400, cx).await;
    let saved = crate::epub::store::position(&vault, BOOK);
    check.ok(
        "the position is saved",
        saved.as_ref().is_some_and(|p| p.cfi.starts_with("epubcfi(") && p.fraction > 0.),
        format!("{saved:?}"),
    );
    let id = cx
        .update(|cx| {
            run.workspace.read(cx).ordered_panes().into_iter().find(|id| run.workspace.read(cx).pane(id).is_some_and(|p| p.kind == "epub"))
        })
        .unwrap_or_default();
    run.workspace_act(cx, |ws, window, cx| ws.close(&id, window, cx));
    run.frames(300, cx).await;
    check.ok("closing the tab ends the reader", run.reader(cx).is_none(), "still open");
    run.workspace_act(cx, |ws, window, cx| {
        ws.open_note(&book, None, crate::host::LinkOptions::default(), None, false, window, cx);
    });
    run.until(cx, 15000, |reader| reader.is_ready()).await;
    let reopened = run.page(cx);
    check.ok(
        "reopening shows the saved passage",
        reopened.0 == position.0 && reopened.1 == position.1,
        format!("{position:?} → {reopened:?}"),
    );
    run.frames(1500, cx).await;
    run.shot("reopened");
    let memory_after = footprint_mb();
    log::info!(
        "epub: METRIC memory footprint {memory_before:.0} MB before opening, {memory_reading:.0} MB after reading, {memory_after:.0} MB at the end"
    );

    // The Books library: the book with its metadata title, in Continue reading.
    run.workspace_act(cx, |ws, window, cx| {
        ws.open_books(None, window, cx);
    });
    let mut listed = false;
    for _ in 0..400 {
        run.draw();
        run.wait(10, cx).await;
        let found = cx.update(|cx| {
            run.workspace.read(cx).first_books().map(|books| {
                let books = books.read(cx);
                (books.cards(), books.continue_reading())
            })
        });
        if let Some((cards, reading)) = found
            && cards.iter().any(|(path, title, status)| path == BOOK && title == "The Art of Paying Attention" && status.ends_with('%'))
            && reading == [BOOK.to_owned()]
        {
            listed = true;
            break;
        }
    }
    check.ok(
        "the Books library lists the book, its title and progress, under Continue reading",
        listed,
        format!("{:?}", cx.update(|cx| run.workspace.read(cx).first_books().map(|b| (b.read(cx).cards(), b.read(cx).continue_reading())))),
    );
    run.frames(500, cx).await;
    run.shot("books");

    // A broken book shows a clear message.
    let open_reader = cx.update(|cx| {
        run.workspace.read(cx).ordered_panes().into_iter().find(|id| run.workspace.read(cx).pane(id).is_some_and(|p| p.kind == "epub"))
    });
    if let Some(id) = open_reader {
        run.workspace_act(cx, |ws, window, cx| ws.close(&id, window, cx));
    }
    let broken = vault.join("Books/Broken.epub");
    let _ = std::fs::write(&broken, b"not a zip");
    run.workspace_act(cx, |ws, window, cx| {
        ws.open_note(&broken, None, crate::host::LinkOptions { keep: true, ..Default::default() }, None, false, window, cx);
    });
    let failed = run.until(cx, 5000, |reader| reader.path == "Books/Broken.epub" && reader.error().is_some()).await;
    check.ok(
        "a broken book says it can't be opened, with the reason",
        failed,
        run.read(cx, |r, _| r.error().map(str::to_owned)).flatten().unwrap_or_default(),
    );
    run.frames(300, cx).await;
    run.shot("broken");

    if mode == "all" {
        hard_books(&run, &mut check, &vault, cx).await;
        chrome_checks(&run, &mut check, &vault, cx).await;
    }
    log::info!("epub: {} passed, {} failed {:?}", check.passed, check.failed.len(), check.failed);
    let _ = std::fs::remove_dir_all(scratch_dir());
}

/// The generated hard books (`epub_engine::fixture::write_kind`): forced
/// breaks with hyphenation, right-to-left, fixed-layout spreads in both
/// directions. Each gets a picture (`<stem>-hard-<kind>.png`).
/// Calls an app tool as a chat would, through the tools' host.
async fn call_tool(run: &Run, name: &str, args: serde_json::Value, cx: &mut AsyncApp) -> crate::app_tools::ToolResult {
    let call =
        crate::app_tools::Call { name: name.into(), args: crate::app_tools::Args::from_value(&args), vault: run.vault.clone(), chat: None };
    let started = Instant::now();
    let task = cx.update(|cx| crate::app_tools::host::run(call, cx));
    let result = task.await;
    log::info!("epub: {name} answered in {:.0} ms", started.elapsed().as_secs_f64() * 1e3);
    result
}

/// The chat's reader tools (`crate::app_tools::readers`) on the open book,
/// at chapter 2, and on a copy that isn't open.
async fn reader_tools(run: &Run, check: &mut Check, vault: &Path, cx: &mut AsyncApp) {
    use serde_json::json;
    let _ = std::fs::copy(vault.join(BOOK), vault.join("Books/Closed.epub"));
    let book = vault.join(BOOK);
    run.workspace_act(cx, |ws, window, cx| {
        ws.open_note(&book, None, crate::host::LinkOptions::default(), None, false, window, cx);
    });
    run.until(cx, 15000, |reader| reader.is_ready()).await;
    run.act(cx, |reader, _, cx| reader.go_to(epub_engine::Target::Section(1, false), cx));
    let moved = run.until(cx, 5000, |reader| reader.current().is_some_and(|spread| spread.place.section == 1)).await;
    check.ok("the reader shows chapter 2", moved, format!("{:?}", run.page(cx)));

    let state = call_tool(run, "reader_state", json!({}), cx).await;
    let ok = state.success
        && state.text.contains("BOOK Books/Attention.epub — “The Art of Paying Attention” by Reader test [on screen]\n  at chapter “The shape of a question”, page 1 of ")
        && state.text.contains("cite as [[Books/Attention.epub#epubcfi(")
        && state.text.contains("visible text: “The shape of a question Chapter 2 begins here. Reading is a conversation");
    check.ok("reader_state describes the open book", ok, &state.text);

    let outline = call_tool(run, "document_outline", json!({ "path": BOOK }), cx).await;
    let ok = outline.success && outline.text.starts_with("BOOK Books/Attention.epub — “The Art of Paying Attention” by Reader test\nThe reader is in chapter 2, ") && outline.text.ends_with("Chapters (use these numbers with read_book):\n1. Beginning with attention\n2. The shape of a question  ← reader is here\n3. Keeping a reading practice");
    check.ok("document_outline numbers the chapters and marks the reader's", ok, &outline.text);

    let here = call_tool(run, "read_book", json!({ "path": BOOK }), cx).await;
    let ok = here.success
        && here.text.starts_with(
            "BOOK Books/Attention.epub — “The Art of Paying Attention”, chapter 2 of 3: The shape of a question (where the reader is, ",
        )
        && here.text.contains("Cite the reader's passage as [[Books/Attention.epub#epubcfi(")
        && here.text.contains("\n\n⟦the reader’s page begins here⟧The shape of a question\n\nChapter 2 begins here.")
        && here.text.ends_with("[end of chapter; next is chapter 3: Keeping a reading practice]");
    check.ok("read_book reads around the reader's page", ok, &here.text);

    // The copy isn't open: chapters from its file, no position.
    let third = call_tool(run, "read_book", json!({ "path": "Books/Closed.epub", "chapter": 3 }), cx).await;
    let ok = third.success
        && third.text.starts_with(
            "BOOK Books/Closed.epub — “The Art of Paying Attention”, chapter 3 of 3: Keeping a reading practice. Characters 0–",
        )
        && third.text.contains("\n\nKeeping a reading practice\n\nChapter 3 begins here.")
        && third.text.contains("- First item\n- Second item")
        && third.text.ends_with("Continue to chapter two\n[end of book]");
    check.ok("read_book reads a chapter of a closed book", ok, &third.text);
    let part = call_tool(run, "read_book", json!({ "path": "Books/Closed.epub", "chapter": 1, "offset": 5000 }), cx).await;
    check.ok(
        "read_book continues from an offset",
        part.success && part.text.contains(", chapter 1 of 3: Beginning with attention. Characters 5000–"),
        &part.text,
    );

    let found = call_tool(run, "search_document", json!({ "path": "Attention.epub", "query": "begins HERE" }), cx).await;
    let ok = found.success && found.text.starts_with("3 matches for “begins HERE” in Books/Attention.epub; read around them with read_book:\n- chapter 1 (Beginning with attention): Beginning with attention Chapter 1 begins here.");
    check.ok("search_document finds a phrase in each chapter (by file name)", ok, &found.text);

    let wrong = call_tool(run, "read_book", json!({ "path": BOOK, "chapter": 9 }), cx).await;
    check.ok(
        "a chapter past the end says the range",
        !wrong.success && wrong.text == "Chapters run from 1 to 3; see document_outline.",
        &wrong.text,
    );
    let _ = std::fs::remove_file(vault.join("Books/Closed.epub"));
}

async fn hard_books(run: &Run, check: &mut Check, vault: &Path, cx: &mut AsyncApp) {
    let close_readers = |cx: &mut AsyncApp| {
        let open: Vec<_> = cx.update(|cx| {
            run.workspace
                .read(cx)
                .ordered_panes()
                .into_iter()
                .filter(|id| run.workspace.read(cx).pane(id).is_some_and(|p| p.kind == "epub"))
                .collect()
        });
        for id in open {
            run.workspace_act(cx, |ws, window, cx| ws.close(&id, window, cx));
        }
    };
    let frames_of = |cx: &mut AsyncApp| -> Vec<(usize, f32, f32)> {
        run.read(cx, |reader, _| {
            reader.shown().map(|shown| {
                (0..shown.images.len().max(shown.text.len()))
                    .map(|c| {
                        let f = crate::epub::view::column_frame(shown, c);
                        (c, f.x, f.width)
                    })
                    .collect()
            })
        })
        .flatten()
        .unwrap_or_default()
    };
    for kind in ["breaks", "rtl", "fixed", "fixed-rtl"] {
        close_readers(cx);
        let relative = format!("Books/{kind}.epub");
        let path = vault.join(&relative);
        if let Err(error) = epub_engine::fixture::write_kind(&path, kind) {
            check.ok(&format!("{kind}: the generated book is written"), false, error);
            continue;
        }
        run.workspace_act(cx, |ws, window, cx| {
            ws.open_note(&path, None, crate::host::LinkOptions { keep: true, ..Default::default() }, None, false, window, cx);
        });
        let ready = run.until(cx, 15000, |reader| reader.path == relative && reader.is_ready()).await;
        check.ok(&format!("{kind}: opens"), ready, run.read(cx, |r, _| r.error().map(str::to_owned)).flatten().unwrap_or_default());
        run.workspace_act(cx, |ws, window, cx| {
            if let Some(group) = ws.active_group() {
                if !ws.is_maximized(&group) {
                    ws.toggle_maximize(&group, window, cx);
                }
            }
        });
        // Keys go to the reader, as after a click on it.
        run.act(cx, |reader, window, cx| window.focus(&reader.focus_handle(), cx));
        run.frames(900, cx).await;
        let centre = run.row_point(cx, 0.5, 0.5);
        run.hover(cx, centre);
        run.frames(1300, cx).await;
        run.shot(&format!("hard-{kind}"));
        let place =
            |cx: &mut AsyncApp| run.read(cx, |r, _| r.current().map(|s| (s.place.section, s.place.spread, s.rtl, s.fixed.len()))).flatten();
        match kind {
            "breaks" => {
                // Three chapters in one file, each starting a page: the
                // section has more pages than its text alone would fill.
                let pages = run.read(cx, |r, _| r.current().map(|s| s.info.pages)).flatten().unwrap_or(0);
                // Three columns (two spreads); without the breaks they share one.
                check.ok("breaks: chapters start new pages", pages >= 2, format!("{pages} spreads"));
            }
            "rtl" => {
                let frames = frames_of(cx);
                let rtl = place(cx).is_some_and(|p| p.2);
                check.ok("rtl: the section reads right to left", rtl, format!("{:?}", place(cx)));
                check.ok(
                    "rtl: the first page of a spread is on the right",
                    frames.len() < 2 || frames[0].1 > frames[1].1,
                    format!("{frames:?}"),
                );
                let before = place(cx);
                run.key(124, "\u{f703}");
                let turned = run
                    .until(cx, 3000, |r| {
                        r.current().is_some_and(|s| Some((s.place.section, s.place.spread, s.rtl, s.fixed.len())) != before)
                    })
                    .await;
                check.ok(
                    "rtl: → turns to the next page, as in Electron",
                    turned && place(cx).is_some_and(|p| p.1 == 1),
                    format!("{before:?} → {:?}", place(cx)),
                );
                run.frames(400, cx).await;
                run.shot("hard-rtl-next");
            }
            "fixed" | "fixed-rtl" => {
                let first = frames_of(cx);
                let area = run.read(cx, |r, _| r.book_bounds.get().size.width).map(f32::from).unwrap_or(0.);
                let alone_on = if kind == "fixed" {
                    first.first().is_some_and(|f| f.1 >= area / 2. - 1.)
                } else {
                    first.first().is_some_and(|f| f.1 + f.2 <= area / 2. + 1.)
                };
                check.ok(
                    &format!("{kind}: the first page is alone on its side of the spread"),
                    first.len() == 1 && alone_on,
                    format!("{first:?} in {area}"),
                );
                run.key(124, "\u{f703}");
                let paired = run.until(cx, 3000, |r| r.current().is_some_and(|s| s.fixed.len() == 2)).await;
                run.frames(600, cx).await;
                let frames = frames_of(cx);
                check.ok(
                    &format!("{kind}: the next spread shows two pages side by side"),
                    paired && frames.len() == 2 && (frames[0].1 + frames[0].2 - frames[1].1).abs() < 1.,
                    format!("{frames:?}"),
                );
                let section = place(cx).map(|p| p.0);
                // Its first page in reading order: the left one, or the right
                // one reading right to left (both section 1).
                check.ok(&format!("{kind}: the spread is read from its first page"), section == Some(1), format!("{section:?}"));
                run.shot(&format!("hard-{kind}-spread"));
            }
            _ => {}
        }
    }
    close_readers(cx);
}

/// Input to complete page (`NOTOLIBRA_EPUB_TEST=turns`): real key events
/// and taps, frames drawn at 120 Hz, and for each turn the frames until the
/// first one showing the new spread complete (its text and pictures). Runs
/// on the fixture, or `NOTOLIBRA_EPUB_FILE`, and on the generated long
/// chapters (`large`): turns at a reading pace, at 150 ms, held keys (33 ms
/// repeat), both ways, and across chapter boundaries.
async fn turn_latency(run: &Run, check: &mut Check, vault: &Path, cx: &mut AsyncApp) {
    const FRAME: Duration = Duration::from_micros(8333);
    let books = [("book", BOOK.to_owned()), ("large", "Books/large.epub".to_owned())];
    let _ = epub_engine::fixture::write_kind(&vault.join("Books/large.epub"), "large");
    for (label, relative) in books {
        let open: Vec<_> = cx.update(|cx| {
            run.workspace
                .read(cx)
                .ordered_panes()
                .into_iter()
                .filter(|id| run.workspace.read(cx).pane(id).is_some_and(|p| p.kind == "epub"))
                .collect()
        });
        for id in open {
            run.workspace_act(cx, |ws, window, cx| ws.close(&id, window, cx));
        }
        let path = vault.join(&relative);
        run.workspace_act(cx, |ws, window, cx| {
            ws.open_note(&path, None, crate::host::LinkOptions { keep: true, ..Default::default() }, None, false, window, cx);
        });
        if !run.until(cx, 15000, |reader| reader.path == relative && reader.is_ready()).await {
            check.ok(&format!("{label}: opens"), false, "not ready");
            continue;
        }
        run.workspace_act(cx, |ws, window, cx| {
            if let Some(group) = ws.active_group()
                && !ws.is_maximized(&group)
            {
                ws.toggle_maximize(&group, window, cx);
            }
        });
        run.act(cx, |reader, window, cx| window.focus(&reader.focus_handle(), cx));
        run.frames(1500, cx).await;
        // The spread on screen and whether it is complete.
        let state = |cx: &mut AsyncApp| {
            run.read(cx, |reader, _| {
                reader.shown().map(|shown| {
                    // A spread reaches the view only with every column's picture made
                    // and its glyph runs: there is no partial state to show.
                    let complete = shown.images.len() == shown.text.len();
                    (shown.spread.place, shown.spread.next, shown.spread.previous, complete)
                })
            })
            .flatten()
        };
        // One turn: the key (or tap), then frames until the target spread
        // is shown complete. Returns frames and milliseconds.
        let mut all: Vec<(String, usize, f64, bool)> = Vec::new();
        for (scenario, count, gap_ms, forward_first, by_tap) in [
            ("reading pace", 8usize, 700u64, true, false),
            ("150 ms apart", 16, 150, true, false),
            ("held key, 33 ms repeat", 40, 33, true, false),
            ("held key, 15 ms repeat", 40, 15, true, false),
            ("held key back", 40, 33, false, false),
            ("taps", 6, 700, true, true),
        ] {
            for index in 0..count {
                let forward = if scenario == "held key back" {
                    false
                } else if index < count / 2 || !forward_first {
                    forward_first
                } else {
                    !forward_first
                };
                let Some((place, next, previous, _)) = state(cx) else { break };
                let Some(target) = (if forward { next } else { previous }) else { continue };
                let boundary = target.section != place.section;
                let started = Instant::now();
                // The event alone: frames come from the loop below, as the
                // display's would.
                if by_tap {
                    let position = run.row_point(cx, if forward { 0.9 } else { 0.1 }, 0.5);
                    let _ = run.window.update(cx, |_, window, cx| {
                        window.dispatch_event(
                            PlatformInput::MouseDown(MouseDownEvent {
                                button: MouseButton::Left,
                                position,
                                modifiers: Modifiers::default(),
                                click_count: 1,
                                first_mouse: false,
                            }),
                            cx,
                        );
                        window.dispatch_event(
                            PlatformInput::MouseUp(MouseUpEvent {
                                button: MouseButton::Left,
                                position,
                                modifiers: Modifiers::default(),
                                click_count: 1,
                            }),
                            cx,
                        );
                    });
                } else {
                    crate::capture::mac::post_key_with(
                        run.ns(),
                        if forward { 124 } else { 123 },
                        if forward { "\u{f703}" } else { "\u{f702}" },
                        0,
                    );
                }
                let mut frames = 0usize;
                let mut incomplete = false;
                let mut shown_at = None;
                let deadline = Instant::now() + Duration::from_millis(3000);
                while Instant::now() < deadline {
                    // A frame at the display's next tick.
                    let tick = started + FRAME * (frames as u32 + 1);
                    if let Some(wait) = tick.checked_duration_since(Instant::now()) {
                        run.wait(wait.as_micros().div_ceil(1000) as u64, cx).await;
                    }
                    run.notify(cx);
                    let drawn = Instant::now();
                    run.draw();
                    let draw_ms = drawn.elapsed().as_secs_f64() * 1e3;
                    frames += 1;
                    if let Some((now, _, _, complete)) = state(cx)
                        && now == target
                    {
                        incomplete |= !complete;
                        if complete {
                            shown_at = Some((started.elapsed().as_secs_f64() * 1e3, draw_ms));
                            break;
                        }
                    }
                }
                let (ms, draw_ms) = shown_at.unwrap_or((3000., 0.));
                let name =
                    format!("{label} {scenario}{}{}", if forward { " →" } else { " ←" }, if boundary { " (chapter boundary)" } else { "" });
                log::info!(
                    "epub: TURN {name}: {frames} frames, {ms:.1} ms (that frame drew in {draw_ms:.1} ms){}",
                    if incomplete { ", an incomplete frame" } else { "" }
                );
                // Within a 120 Hz frame: shown at the first tick, drawn in it.
                all.push((name, if draw_ms > 8.3 { frames + 1 } else { frames }, ms, incomplete));
                // The rest of the gap before the next key.
                let spent = started.elapsed();
                if let Some(rest) = Duration::from_millis(gap_ms).checked_sub(spent) {
                    let ticks = rest.as_micros() / FRAME.as_micros();
                    for _ in 0..ticks {
                        run.wait(8, cx).await;
                        run.notify(cx);
                        run.draw();
                    }
                }
            }
        }
        // Right after a jump (the contents, a link): the next page, two
        // frames later.
        for section in [1usize, 2, 3] {
            run.act(cx, |reader, _, cx| reader.go_to(epub_engine::book::Target::Section(section, false), cx));
            let jumped = run.until(cx, 3000, |reader| reader.current().is_some_and(|s| s.place.section == section)).await;
            if !jumped {
                continue;
            }
            for _ in 0..2 {
                run.wait(8, cx).await;
                run.notify(cx);
                run.draw();
            }
            let Some((_, Some(target), _, _)) = state(cx) else { continue };
            let started = Instant::now();
            crate::capture::mac::post_key_with(run.ns(), 124, "\u{f703}", 0);
            let mut frames = 0usize;
            let mut shown_at = None;
            while started.elapsed() < Duration::from_millis(3000) {
                let tick = started + FRAME * (frames as u32 + 1);
                if let Some(wait) = tick.checked_duration_since(Instant::now()) {
                    run.wait(wait.as_micros().div_ceil(1000) as u64, cx).await;
                }
                run.notify(cx);
                run.draw();
                frames += 1;
                if state(cx).is_some_and(|(now, _, _, complete)| now == target && complete) {
                    shown_at = Some(started.elapsed().as_secs_f64() * 1e3);
                    break;
                }
            }
            let name = format!("{label} just after a jump to section {section} →");
            let ms = shown_at.unwrap_or(3000.);
            log::info!("epub: TURN {name}: {frames} frames, {ms:.1} ms");
            all.push((name, frames, ms, false));
        }
        // Chapter boundaries: from each section's last spread forward, and
        // back from the next section's first.
        for section in 1..4usize {
            for forward in [true, false] {
                let target = if forward {
                    epub_engine::book::Target::Section(section - 1, true)
                } else {
                    epub_engine::book::Target::Section(section, false)
                };
                run.act(cx, |reader, _, cx| reader.go_to(target, cx));
                run.frames(1200, cx).await;
                let Some((place, next, previous, _)) = state(cx) else { continue };
                let Some(target) = (if forward { next } else { previous }) else { continue };
                if target.section == place.section {
                    continue;
                }
                let started = Instant::now();
                crate::capture::mac::post_key_with(
                    run.ns(),
                    if forward { 124 } else { 123 },
                    if forward { "\u{f703}" } else { "\u{f702}" },
                    0,
                );
                let mut frames = 0usize;
                let mut shown_at = None;
                while started.elapsed() < Duration::from_millis(3000) {
                    let tick = started + FRAME * (frames as u32 + 1);
                    if let Some(wait) = tick.checked_duration_since(Instant::now()) {
                        run.wait(wait.as_micros().div_ceil(1000) as u64, cx).await;
                    }
                    run.notify(cx);
                    run.draw();
                    frames += 1;
                    if state(cx).is_some_and(|(now, _, _, complete)| now == target && complete) {
                        shown_at = Some(started.elapsed().as_secs_f64() * 1e3);
                        break;
                    }
                }
                let name = format!("{label} chapter boundary {}{}", section, if forward { " →" } else { " ←" });
                let ms = shown_at.unwrap_or(3000.);
                log::info!("epub: TURN {name}: {frames} frames, {ms:.1} ms");
                all.push((name, frames, ms, false));
            }
        }
        // Click bursts (the long chapters only): N clicks in a turning zone,
        // with AppKit's rising click counts, end exactly N spreads away,
        // never showing a spread out of order.
        if label == "large" {
            click_bursts(run, check, cx).await;
        }
        let slow: Vec<&(String, usize, f64, bool)> = all.iter().filter(|t| t.1 > 1 || t.3).collect();
        let ms: Vec<f64> = all.iter().map(|t| t.2).collect();
        log::info!(
            "epub: METRIC {label} turn latency p50 {:.1} ms, p95 {:.1} ms, max {:.1} ms; {} of {} turns took more than one frame",
            percentile(&ms, 0.5),
            percentile(&ms, 0.95),
            ms.iter().copied().fold(0., f64::max),
            slow.len(),
            all.len()
        );
        for (name, frames, ms, incomplete) in &slow {
            log::info!("epub: SLOW {name}: {frames} frames, {ms:.1} ms{}", if *incomplete { ", incomplete frame" } else { "" });
        }
        check.ok(
            &format!("{label}: every turn shows the complete page in the next frame"),
            slow.is_empty(),
            format!("{} slow", slow.len()),
        );
    }
}

/// Bursts of 10 and 30 clicks at 30, 60 and 100 ms, in both turning zones,
/// in mid-chapter and across a chapter boundary. The expected spreads come
/// from turning one page at a time first; the burst must end on the Nth and
/// show only spreads of that walk, in order.
async fn click_bursts(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    use epub_engine::book::{Place, Target};
    let place = |cx: &mut AsyncApp| run.read(cx, |r, _| r.current().map(|s| s.place)).flatten();
    let complete = |cx: &mut AsyncApp| run.read(cx, |r, _| r.shown().is_none_or(|s| s.images.len() == s.text.len())).unwrap_or(false);
    let go = async |target: Target, cx: &mut AsyncApp| {
        run.act(cx, |reader, _, cx| reader.go_to(target, cx));
        run.frames(400, cx).await;
    };
    let mut failures = 0;
    let mut total = 0;
    for forward in [true, false] {
        for count in [10usize, 30] {
            for interval in [30u64, 60, 100] {
                for boundary in [false, true] {
                    // Start: mid-chapter, or a few spreads before a boundary in
                    // the clicking direction.
                    let start_target = match (forward, boundary) {
                        (true, false) => Target::Section(2, false),
                        (false, false) => Target::Section(3, true),
                        (true, true) => Target::Section(4, true),
                        (false, true) => Target::Section(6, false),
                    };
                    go(start_target.clone(), cx).await;
                    let Some(start) = place(cx) else { continue };
                    // The walk, one page at a time.
                    let mut walk: Vec<Place> = vec![start];
                    for _ in 0..count {
                        let before = place(cx);
                        run.act(cx, |reader, _, cx| reader.turn(forward, cx));
                        run.until(cx, 2000, |r| r.current().map(|s| s.place) != before).await;
                        if let Some(now) = place(cx) {
                            walk.push(now);
                        }
                    }
                    let expected = *walk.last().unwrap();
                    go(start_target, cx).await;
                    if place(cx) != Some(start) {
                        continue;
                    }
                    // The burst: real clicks with rising counts, frames at 120 Hz.
                    let point = run.row_point(cx, if forward { 0.9 } else { 0.1 }, 0.5);
                    let (x, y) = (f64::from(f32::from(point.x)), f64::from(f32::from(point.y)));
                    let mut seen: Vec<Place> = Vec::new();
                    let mut order_ok = true;
                    let mut all_complete = true;
                    let mut last_index = 0usize;
                    let started = Instant::now();
                    let mut note = |cx: &mut AsyncApp, seen: &mut Vec<Place>| {
                        let now = place(cx);
                        all_complete &= complete(cx);
                        if let Some(now) = now
                            && seen.last() != Some(&now)
                        {
                            seen.push(now);
                            match walk.iter().position(|p| *p == now) {
                                Some(index) if index >= last_index => last_index = index,
                                _ => order_ok = false,
                            }
                        }
                    };
                    for index in 0..count {
                        let clicks = index as isize + 1;
                        crate::capture::mac::send_mouse_clicks(run.ns(), crate::capture::mac::MouseKind::Down, x, y, 0, clicks);
                        crate::capture::mac::send_mouse_clicks(run.ns(), crate::capture::mac::MouseKind::Up, x, y, 0, clicks);
                        let until = started + Duration::from_millis(interval * (index as u64 + 1));
                        while Instant::now() < until {
                            run.wait(8, cx).await;
                            run.notify(cx);
                            run.draw();
                            note(cx, &mut seen);
                        }
                    }
                    // Settles: the last turn's spread, then nothing more.
                    let settle = Instant::now();
                    let mut last_change = Instant::now();
                    let mut last_seen = place(cx);
                    while settle.elapsed() < Duration::from_millis(3000) && last_change.elapsed() < Duration::from_millis(400) {
                        run.wait(8, cx).await;
                        run.notify(cx);
                        run.draw();
                        note(cx, &mut seen);
                        if place(cx) != last_seen {
                            last_seen = place(cx);
                            last_change = Instant::now();
                        }
                    }
                    let end = place(cx);
                    let ok = end == Some(expected) && order_ok && all_complete;
                    total += 1;
                    if !ok {
                        failures += 1;
                    }
                    log::info!(
                        "epub: BURST {} clicks every {interval} ms {}{}: from {start:?} to {end:?}, expected {expected:?}; {} spreads shown{}{}",
                        count,
                        if forward { "→" } else { "←" },
                        if boundary { " across a chapter boundary" } else { "" },
                        seen.len(),
                        if order_ok { "" } else { ", OUT OF ORDER" },
                        if all_complete { "" } else { ", an incomplete frame" },
                    );
                }
            }
        }
    }
    check.ok(
        "click bursts end N spreads away, in order, complete",
        failures == 0 && total > 0,
        format!("{failures} of {total} bursts wrong"),
    );
}

/// Clicks on the controls over the page (`NOTOLIBRA_EPUB_TEST=chrome`, and
/// in `all`), with real AppKit events, in a single-column portrait pane
/// of about 960 × 1200: the edge arrows turn one page each (and N quick
/// clicks N pages), and Aa, the bookmark, the contents button and a click
/// inside the settings popover turn nothing.
async fn chrome_checks(run: &Run, check: &mut Check, vault: &Path, cx: &mut AsyncApp) {
    use crate::capture::mac::{MouseKind, send_mouse_clicks};
    let open: Vec<_> = cx.update(|cx| {
        run.workspace
            .read(cx)
            .ordered_panes()
            .into_iter()
            .filter(|id| run.workspace.read(cx).pane(id).is_some_and(|p| p.kind == "epub"))
            .collect()
    });
    for id in open {
        run.workspace_act(cx, |ws, window, cx| ws.close(&id, window, cx));
    }
    let relative = "Books/large.epub";
    let _ = epub_engine::fixture::write_kind(&vault.join(relative), "large");
    crate::capture::mac::set_content_size(run.ns(), 1020., 1460.);
    run.frames(300, cx).await;
    let path = vault.join(relative);
    run.workspace_act(cx, |ws, window, cx| {
        ws.open_note(&path, None, crate::host::LinkOptions { keep: true, ..Default::default() }, None, false, window, cx);
    });
    if !run.until(cx, 15000, |reader| reader.path == relative && reader.is_ready()).await {
        check.ok("chrome: the book opens", false, "not ready");
        return;
    }
    run.workspace_act(cx, |ws, window, cx| {
        if let Some(group) = ws.active_group()
            && !ws.is_maximized(&group)
        {
            ws.toggle_maximize(&group, window, cx);
        }
    });
    run.act(cx, |reader, _, cx| reader.go_to(epub_engine::book::Target::Section(2, false), cx));
    run.frames(1500, cx).await;
    let (area, columns) =
        run.read(cx, |r, _| (r.reading_bounds.get(), r.shown().map(|s| s.geometry.columns).unwrap_or(0))).unwrap_or_default();
    log::info!("epub: chrome pane {:.0} × {:.0}, {columns} column(s)", f32::from(area.size.width), f32::from(area.size.height));
    check.ok("chrome: a portrait pane shows one column", columns == 1 && area.size.height > area.size.width, format!("{columns} columns"));
    let place = |cx: &mut AsyncApp| run.read(cx, |r, _| r.current().map(|s| (s.place, s.previous, s.next))).flatten();
    let click = |at: Point<Pixels>, clicks: isize| {
        let (x, y) = (f64::from(f32::from(at.x)), f64::from(f32::from(at.y)));
        send_mouse_clicks(run.ns(), MouseKind::Down, x, y, 0, clicks);
        send_mouse_clicks(run.ns(), MouseKind::Up, x, y, 0, clicks);
    };
    let reveal = async |cx: &mut AsyncApp| {
        let top = point(area.center().x, area.top() + px(20.));
        run.hover(cx, top);
        run.frames(400, cx).await;
    };
    // The controls, where the view lays them out (toolbar: 14 px sides,
    // 12 px top, 3 px capsule padding, 32 px buttons 2 px apart; the edge
    // arrows fill the row's sides).
    let edge = if area.size.width <= px(560.) { px(32.) } else { px(44.) };
    let next_arrow = point(area.right() - edge / 2., area.center().y);
    let previous_arrow = point(area.left() + edge / 2., area.center().y);
    let settings = point(area.right() - px(14. + 3. + 16.), area.top() + px(12. + 3. + 16.));
    let bookmark = point(settings.x - px(34.), settings.y);
    let contents = point(area.left() + px(14. + 3. + 16.), settings.y);

    // The arrows: one page per click, and N pages for N quick clicks.
    for (forward, at) in [(true, next_arrow), (false, previous_arrow)] {
        reveal(cx).await;
        let Some((before, previous, next)) = place(cx) else { continue };
        click(at, 1);
        run.frames(300, cx).await;
        let after = place(cx).map(|p| p.0);
        let wanted = if forward { next } else { previous };
        check.ok(
            &format!("chrome: the {} arrow turns one page", if forward { "›" } else { "‹" }),
            after == wanted,
            format!("{before:?} → {after:?}, wanted {wanted:?}"),
        );
    }
    {
        reveal(cx).await;
        let Some((start, _, _)) = place(cx) else { return };
        for index in 0..8isize {
            click(next_arrow, index + 1);
            run.frames(40, cx).await;
        }
        run.frames(600, cx).await;
        let end = place(cx).map(|p| p.0);
        // Long chapters: eight spreads on in the same section.
        let wanted = epub_engine::book::Place { section: start.section, spread: start.spread + 8 };
        check.ok("chrome: eight quick clicks on › turn eight pages", end == Some(wanted), format!("{start:?} → {end:?}"));
    }
    // The pointer resting on a toolbar button keeps the controls shown
    // (the button and its tooltip take hover from the pane; until
    // November 5, 2026 the controls hid 400 ms later under the pointer).
    {
        reveal(cx).await;
        run.hover(cx, bookmark);
        run.frames(1500, cx).await;
        let shown = run.read(cx, |r, _| r.chrome_visible()).unwrap_or(false);
        check.ok("chrome: pointing at a toolbar button keeps the controls shown", shown, format!("shown {shown}"));
    }
    // The rest turn nothing.
    for (name, at) in [("Aa (reader settings)", settings), ("the bookmark", bookmark), ("the contents button", contents)] {
        reveal(cx).await;
        let before = place(cx).map(|p| p.0);
        click(at, 1);
        run.frames(400, cx).await;
        let after = place(cx).map(|p| p.0);
        let effect = run.read(cx, |r, _| match name {
            "Aa (reader settings)" => r.settings_open,
            "the contents button" => r.sidebar().is_some(),
            _ => !r.marked().is_empty(),
        });
        check.ok(
            &format!("chrome: a click on {name} doesn’t turn the page, and works"),
            before == after && effect == Some(true),
            format!("{before:?} → {after:?}, effect {effect:?}"),
        );
        match name {
            "Aa (reader settings)" => {
                // Inside the open popover, away from its controls.
                let before = place(cx).map(|p| p.0);
                click(point(settings.x - px(150.), settings.y + px(60.)), 1);
                run.frames(400, cx).await;
                let after = place(cx).map(|p| p.0);
                let still = run.read(cx, |r, _| r.settings_open).unwrap_or(false);
                check.ok(
                    "chrome: a click inside the settings popover doesn’t turn the page",
                    before == after && still,
                    format!("{before:?} → {after:?}, open {still}"),
                );
                run.act(cx, |reader, _, cx| {
                    reader.settings_open = false;
                    cx.notify();
                });
            }
            "the contents button" => run.act(cx, |reader, _, cx| reader.set_sidebar(None, cx)),
            _ => {
                // Bookmarked: click again to remove it.
                click(at, 1);
                run.frames(400, cx).await;
            }
        }
    }
    crate::capture::mac::set_content_size(run.ns(), 1600., 1000.);
    run.frames(300, cx).await;
}

fn run_file(vault: &Path, path: &str) -> Option<String> {
    std::fs::read_to_string(vault.join(path)).ok()
}

/// The selection bar's Add to chat (`NOTOLIBRA_EPUB_TEST=chat`): a word
/// selected with a double click goes to a chat as a chip with its chapter.
async fn add_to_chat(run: &Run, check: &mut Check, vault: &Path, cx: &mut AsyncApp) {
    // The chat's provider check uses the fakes beside this executable, never the installed CLIs.
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        // SAFETY: set before the chat runtime first starts; nothing reads them concurrently.
        unsafe {
            std::env::set_var("NOTOLIBRA_CODEX_PATH", dir.join("fake-codex"));
            std::env::set_var("NOTOLIBRA_CLAUDE_PATH", dir.join("fake-claude"));
            std::env::set_var("NOTOLIBRA_CHAT_STORE", scratch_dir().join("chat-store"));
        }
    }
    let book = vault.join(BOOK);
    run.workspace_act(cx, |ws, window, cx| {
        ws.open_note(&book, None, crate::host::LinkOptions::default(), None, false, window, cx);
    });
    let ready = run.until(cx, 15000, |reader| reader.is_ready()).await;
    check.ok("the book opens", ready, "not ready");
    run.frames(600, cx).await;
    let Some(at) = run.word_point(cx) else {
        check.ok("a word is on the page", false, "no word");
        return;
    };
    let _ = run.window.update(cx, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::default(),
                click_count: 2,
                first_mouse: false,
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::default(),
                click_count: 2,
            }),
            cx,
        );
    });
    run.until(cx, 3000, |reader| reader.selection().is_some_and(|s| !s.dragging)).await;
    let word = run.read(cx, |r, _| r.selection().map(|s| s.text.clone())).flatten().unwrap_or_default();
    run.frames(200, cx).await;
    run.shot("selection-chat-bar");
    // What the bar's chat button does.
    run.act(cx, |reader, window, cx| reader.add_selection_to_chat(window, cx));
    run.frames(600, cx).await;
    let records = {
        let workspace = run.workspace.clone();
        cx.update(|cx| {
            let ws = workspace.read(cx);
            ws.ordered_panes().into_iter().find_map(|id| ws.chat_view(&id)).map(|chat| chat.read(cx).draft_records(cx)).unwrap_or_default()
        })
    };
    run.shot("add-to-chat");
    let chip = records.iter().find(|r| r.kind == "epub-selection");
    check.ok(
        "the selection bar's Add to chat puts the selection in the chat",
        !word.is_empty() && chip.is_some_and(|c| c.text("text") == Some(word.as_str()) && c.text("path") == Some(BOOK)),
        format!("{word:?} {records:?}"),
    );
}

/// The sentence being read aloud.
fn spoken(reader: &crate::epub::EpubPane) -> Option<String> {
    reader.reading().and_then(|r| r.current.clone())
}

/// The sentence being read is drawn on the spread shown.
fn spoken_drawn(reader: &crate::epub::EpubPane) -> bool {
    let Some(current) = spoken(reader) else { return false };
    reader.shown().is_some_and(|s| s.spread.highlights.iter().any(|(cfi, rects)| *cfi == current && !rects.is_empty()))
}

/// Reading aloud (`NOTOLIBRA_EPUB_TEST=read`), silent and 20 times faster
/// than real time: from a selected word, the sentence drawn under the text,
/// moving on, the page turning with it, pause, speed, stop, and on into the
/// next section.
async fn read_aloud(run: &Run, check: &mut Check, vault: &Path, cx: &mut AsyncApp) {
    // SAFETY: set before the voice's first use; nothing reads it concurrently.
    unsafe { std::env::set_var("NOTOLIBRA_TTS_SILENT", "20") };
    let book = vault.join(BOOK);
    run.workspace_act(cx, |ws, window, cx| {
        ws.open_note(&book, None, crate::host::LinkOptions::default(), None, false, window, cx);
    });
    let ready = run.until(cx, 15000, |reader| reader.is_ready()).await;
    check.ok("the book opens", ready, "not ready");
    run.frames(600, cx).await;
    let Some(at) = run.word_point(cx) else {
        check.ok("a word is on the page", false, "no word");
        return;
    };
    run.mouse(cx, at, 2);
    run.until(cx, 3000, |reader| reader.selection().is_some_and(|s| !s.dragging)).await;
    let Some(selection) = run.read(cx, |r, _| r.selection().cloned()).flatten() else {
        check.ok("a word is selected", false, "no selection");
        return;
    };
    run.frames(200, cx).await;
    run.shot("read-aloud-selection");
    // What the selection bar's Read aloud button does.
    let started_at = Instant::now();
    run.act(cx, |reader, _, cx| {
        let from = reader.selection().map(|s| s.cfi.clone());
        reader.read_aloud(from, cx);
    });
    let started = run.until(cx, 20000, |r| spoken(r).is_some()).await;
    let first = run.read(cx, |r, _| spoken(r)).flatten().unwrap_or_default();
    let same_start = epub::cfi::compare_str(&epub::cfi::collapse_str(&first, false), &epub::cfi::collapse_str(&selection.cfi, false))
        == std::cmp::Ordering::Equal;
    check.ok(
        "reading aloud starts at the selected word",
        started && same_start,
        format!("{:.0} ms; spoken {first} from {}", started_at.elapsed().as_secs_f64() * 1e3, selection.cfi),
    );
    log::info!("epub: read aloud: first sentence after {:.0} ms (the voice's load included)", started_at.elapsed().as_secs_f64() * 1e3);
    let drawn = run.until(cx, 3000, spoken_drawn).await;
    check.ok("the sentence being read is drawn on the page", drawn, &first);
    run.frames(200, cx).await;
    run.shot("read-aloud");
    let moved = run.until(cx, 20000, |r| spoken(r).is_some_and(|c| c != first)).await;
    check.ok("reading moves on to the next sentence", moved, &first);
    let (section, page, _, _) = run.page(cx);
    let turned = run.until(cx, 60000, |r| r.current().is_some_and(|s| (s.place.section, s.info.page) != (section, page))).await;
    let still_drawn = run.until(cx, 3000, spoken_drawn).await;
    check.ok(
        "the page turns as reading goes on, with the sentence drawn",
        turned && still_drawn,
        format!("from section {section} page {page}: {:?}", run.page(cx)),
    );
    // Pause holds the sentence; resume goes on.
    run.act(cx, |reader, _, cx| reader.toggle_reading_pause(cx));
    run.frames(100, cx).await;
    let held = run.read(cx, |r, _| spoken(r)).flatten();
    run.frames(1500, cx).await;
    let still = run.read(cx, |r, _| spoken(r)).flatten();
    let paused = run.read(cx, |r, _| r.reading().is_some_and(|x| x.paused)).unwrap_or(false);
    run.shot("read-aloud-paused");
    check.ok("pausing holds the sentence", paused && held.is_some() && held == still, format!("{held:?} → {still:?}"));
    run.act(cx, |reader, _, cx| reader.toggle_reading_pause(cx));
    let resumed = run.until(cx, 20000, |r| spoken(r).is_some() && spoken(r) != held).await;
    check.ok("resuming goes on", resumed, "");
    let before = crate::epub::read_aloud::speed();
    run.act(cx, |reader, _, cx| reader.step_reading_speed(cx));
    let after = crate::epub::read_aloud::speed();
    check.ok("the speed button steps the speed", (before - 1.).abs() < 0.01 && (after - 1.2).abs() < 0.01, format!("{before} → {after}"));
    run.act(cx, |reader, _, cx| reader.stop_reading(cx));
    let cleared = run
        .until(cx, 3000, |r| {
            r.reading().is_none()
                && r.shown().is_some_and(|s| s.spread.highlights.iter().all(|(cfi, _)| !cfi.is_empty() && Some(cfi) != Some(&first)))
        })
        .await;
    run.frames(200, cx).await;
    run.shot("read-aloud-stopped");
    check.ok("stopping ends reading and its mark", cleared, "");
    // On into the next section, from the toolbar's button (the page shown):
    // a section's last page.
    let (section, _, _, _) = run.page(cx);
    run.act(cx, |reader, _, cx| reader.go_to(epub_engine::Target::Section(section, true), cx));
    run.until(cx, 5000, |r| r.current().is_some_and(|s| s.place.section == section && s.info.page == s.info.pages)).await;
    run.act(cx, |reader, _, cx| reader.read_aloud(None, cx));
    let next = run.until(cx, 90000, |r| spoken(r).is_some() && r.current().is_some_and(|s| s.place.section > section)).await;
    check.ok("reading goes on into the next section", next, format!("{:?}", run.page(cx)));
    run.act(cx, |reader, _, cx| reader.stop_reading(cx));
}
