//! The Artboard's off-screen check (`NOTOLIBRA_CAPTURE=<dir/native.png>
//! NOTOLIBRA_ARTBOARD_TEST=all|perf`), in a hidden window over a scratch
//! vault (`/tmp/notolibra-artboard-test-<pid>`) with procedural images, the
//! in-process clipboard (`crate::app_clipboard`) and no panels. Pointer and
//! key input goes through AppKit to the window (`capture::mac`), files are
//! dropped through gpui's own drop events (no OS drag session), drag-like
//! steps run under the screen guard (`capture::screen_guard`).
//!
//! Steps (`all`):
//! - `create`: New tab → Artboard writes `Artboards/Artboard <date>.md`
//!   (`artboard: v1`, the new-note properties) and shows the board.
//! - `drop`: two images dropped from outside the vault are copied in as
//!   attachments, placed, selected and packed; one from inside is linked.
//! - `paste`: an image on the (test) clipboard is saved and placed.
//! - `move`, `undo`, `redo`, `rotate`, `scale`, `flip`, `crop`, `opacity`,
//!   `arrange`, `align`, `normalize`, `group`, `note`, `pan`, `zoom`.
//! - `turned note`: keys typed into a new note reach it through the field's
//!   input handler; a turned, then mirrored, note edits on a double-click
//!   with its caret and text turned (and mirrored) with it.
//! - `save`: the note on disk is what serializing the board gives; closing
//!   and reopening the note shows the same board and rewrites nothing.
//! - `embeds`: a note embedding thirty boards shows previews rendered off the
//!   UI thread on a cold cache, scrolls at a simulated 120 Hz, shows them at
//!   once from a warm cache, and opens a board on a click.
//!
//! `perf`: a board of 500 images (procedural JPEGs, ten of them 6000 × 4000):
//! time to the first frame and until every image shows, frame work and
//! intervals while panning and zooming at a simulated 120 Hz, and memory.
//!
//! Each check logs `artboard: PASS` or `artboard: FAIL`, then a summary.

use crate::artboard::ArtboardView;
use crate::capture::{mac, screen_guard};
use crate::workspace::PaneWorkspace;
use artboard::geometry::Point as BoardPoint;
use artboard::model::{Item, Kind};
use gpui_kit::*;
use image_cache::Bitmap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const ALT: usize = 1 << 19;

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-artboard-test-{}", std::process::id()))
}

/// A procedural picture: two colours split at a third, a marker corner.
fn picture(width: u32, height: u32, a: [u8; 3], b: [u8; 3]) -> Bitmap {
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let c = if x < width / 3 { a } else { b };
            let marker = x < width / 10 && y < height / 10;
            rgba.extend_from_slice(&if marker { [255, 255, 255, 255] } else { [c[0], c[1], c[2], 255] });
        }
    }
    Bitmap::from_rgba(width, height, rgba)
}

fn write_png(path: &Path, bitmap: &Bitmap) {
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    let _ = std::fs::write(path, image_cache::decode::encode_png(bitmap).unwrap_or_default());
}

fn write_jpeg(path: &Path, bitmap: &Bitmap) {
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    let _ = std::fs::write(path, image_cache::decode::encode_jpeg(bitmap, 0.85).unwrap_or_default());
}

/// The check's vault: a welcome note and three images in `Refs/`; two more
/// images outside it, to drop.
pub fn scratch_vault() -> PathBuf {
    let dir = scratch_dir();
    let _ = std::fs::remove_dir_all(&dir);
    let vault = dir.join("Vault");
    let _ = std::fs::create_dir_all(&vault);
    // `compare`: a copy of the vault `capture-electron-images.mjs` wrote.
    if std::env::var("NOTOLIBRA_ARTBOARD_TEST").as_deref() == Ok("compare")
        && let Some(source) = std::env::var_os("NOTOLIBRA_COMPARE_VAULT")
    {
        copy_dir(Path::new(&source), &vault);
        return vault;
    }
    let _ = std::fs::write(vault.join("Welcome.md"), "# Boards\n\nReference boards live in Artboards.\n");
    write_png(&vault.join("Refs/Sky.png"), &picture(480, 320, [70, 130, 200], [200, 220, 240]));
    write_png(&vault.join("Refs/Grass.png"), &picture(300, 300, [40, 140, 60], [120, 200, 90]));
    write_png(&vault.join("Refs/Clay.png"), &picture(200, 400, [160, 90, 60], [210, 150, 110]));
    write_png(&dir.join("Outside/Red.png"), &picture(400, 300, [220, 40, 40], [250, 160, 160]));
    write_jpeg(&dir.join("Outside/Blue.jpg"), &picture(1200, 800, [30, 60, 200], [150, 170, 240]));
    if std::env::var("NOTOLIBRA_ARTBOARD_TEST").as_deref() == Ok("perf") {
        perf_board(&vault);
    } else {
        gallery(&vault);
    }
    vault
}

/// Boards embedded in notes: thirty small boards (turned, cropped, mirrored,
/// grey and faded images, notes, ink, a named group, a missing image) and a
/// note embedding each once.
const GALLERY: usize = 30;

fn gallery(vault: &Path) {
    use artboard::model::{DrawColor, DrawDash, DrawSize, Group, Image, Note, Stroke};
    let mut note = String::from("# Board gallery\n\nThirty boards, each embedded once.\n\n");
    for i in 0..GALLERY {
        let keys = artboard::fractional::keys_between(None, None, 6).unwrap_or_default();
        let image = |id: &str, z: usize, src: &str, w: f64, h: f64, x: f64, y: f64| {
            let mut item = Item::new(
                id,
                keys[z].clone(),
                Kind::Image(Image { src: format!("[[{src}]]"), w, h, crop: None, gray: false, pixel: false }),
            );
            (item.x, item.y, item.added) = (x, y, z as f64 + 1.);
            item
        };
        let mut sky = image("sky", 0, "Refs/Sky.png", 480., 320., 0., 0.);
        sky.rotation = (i as f64 * 0.21).sin() * 0.4;
        let mut grass = image("grass", 1, "Refs/Grass.png", 300., 300., 420., 40.);
        grass.flip_x = i % 2 == 1;
        grass.opacity = 0.8;
        if let Kind::Image(picture) = &mut grass.kind {
            picture.crop = Some([40., 40., 200., 160.]);
            picture.gray = i % 3 == 0;
        }
        let missing = if i % 10 == 9 { "Refs/Gone.png" } else { "Refs/Clay.png" };
        let mut clay = image("clay", 2, missing, 200., 400., 720., 80.);
        clay.scale = 0.6;
        clay.parent = Some("group".into());
        let mut group = Item::new(
            "group",
            keys[3].clone(),
            Kind::Group(Group { name: Some(format!("Set {i}")), color: Some(DrawColor::Violet), open: false }),
        );
        group.added = 4.;
        let mut card = Item::new(
            "note",
            keys[4].clone(),
            Kind::Note(Note {
                text: format!("**Board {i}** — values"),
                w: 260.,
                h: 56.,
                fixed: false,
                compact: false,
                color: (i % 2 == 0).then_some(DrawColor::Yellow),
            }),
        );
        (card.x, card.y, card.rotation, card.added) = (60., 260., -0.15, 5.);
        let points: Vec<f64> = (0..24)
            .flat_map(|k| {
                let t = k as f64 / 23.;
                [t * 300. - 150., (t * 9.).sin() * 30., 0.5]
            })
            .collect();
        let mut ink = Item::new("ink", keys[5].clone(), Kind::Stroke(Stroke::new(points, DrawColor::Red, DrawSize::L, DrawDash::Draw)));
        (ink.x, ink.y, ink.added) = (400., 300., 6.);
        let items = vec![sky, grass, clay, group, card, ink];
        let store = artboard::store::BoardStore::with(items.clone());
        let all: Vec<std::sync::Arc<Item>> = store.all().to_vec();
        let parsed = artboard::ParsedArtboard { frontmatter: "---\nartboard: v1\n---\n".into(), ..Default::default() };
        let text = artboard::serialize_artboard(&parsed, &all, artboard::board_bounds(&store), &mut artboard::RecordCache::default());
        let _ = std::fs::create_dir_all(vault.join("Boards"));
        let _ = std::fs::write(vault.join(format!("Boards/Board {i:02}.md")), text);
        note.push_str(&format!("![[Board {i:02}]]\n\nParagraph {i} between the boards.\n\n"));
    }
    let _ = std::fs::write(vault.join("Board gallery.md"), note);
}

fn copy_dir(from: &Path, to: &Path) {
    let _ = std::fs::create_dir_all(to);
    for entry in std::fs::read_dir(from).into_iter().flatten().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            let _ = std::fs::copy(entry.path(), target);
        }
    }
}

struct Check {
    passed: usize,
    failed: Vec<String>,
}

impl Check {
    fn ok(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        if ok {
            self.passed += 1;
            log::info!("artboard: PASS {name}");
        } else {
            log::error!("artboard: FAIL {name}: {detail}");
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
    /// Waits `ms` while drawing frames (the hidden window draws only when asked).
    async fn settle(&self, ms: u64, cx: &AsyncApp) {
        let until = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < until {
            self.draw();
            self.wait(16, cx).await;
        }
    }
    fn shot(&self, name: &str) {
        self.draw();
        let path = self.dir.join(format!("{}-artboard-{name}.png", self.stem));
        if let Err(error) = mac::save_window_png(self.ns(), &path) {
            log::warn!("artboard: picture {name}: {error:#}");
        }
    }
    fn mouse(&self, kind: mac::MouseKind, x: f64, y: f64, flags: usize) {
        mac::send_mouse_with(self.ns(), kind, x, y, flags);
        self.draw();
    }
    /// A press, `steps` moves and a release, with `flags` held, under the screen guard.
    async fn drag(&self, from: (f64, f64), to: (f64, f64), flags: usize, cx: &mut AsyncApp) -> Vec<String> {
        // Never press outside the board: at the window's edge AppKit starts a
        // resize or window drag and waits for real mouse events.
        let b = self.bounds(cx);
        let inside = |(x, y): (f64, f64)| {
            x > f64::from(b.origin.x) + 6.
                && y > f64::from(b.origin.y) + 6.
                && x < f64::from(b.origin.x + b.size.width) - 6.
                && y < f64::from(b.origin.y + b.size.height) - 6.
        };
        if !inside(from) || !inside(to) {
            return vec![format!("not dragged: {from:?} → {to:?} leaves the board {b:?}")];
        }
        let watch = screen_guard::watch();
        self.mouse(mac::MouseKind::Down, from.0, from.1, flags);
        for step in 1..=12 {
            let t = step as f64 / 12.;
            self.mouse(mac::MouseKind::Dragged, from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t, flags);
            self.wait(8, cx).await;
        }
        self.mouse(mac::MouseKind::Up, to.0, to.1, flags);
        self.wait(20, cx).await;
        match watch.finish(Duration::from_millis(300), cx).await {
            Ok(()) => Vec::new(),
            Err(shown) => vec![shown],
        }
    }
    fn key(&self, code: u16, chars: &str, flags: usize) {
        mac::post_key_with(self.ns(), code, chars, flags);
        self.draw();
    }
    fn key_down(&self, code: u16, chars: &str) {
        mac::post_key(self.ns(), true, code, chars);
        self.draw();
    }
    fn key_up(&self, code: u16, chars: &str) {
        mac::post_key(self.ns(), false, code, chars);
        self.draw();
    }
    fn view(&self, cx: &mut AsyncApp) -> Option<Entity<ArtboardView>> {
        cx.update(|cx| {
            let ws = self.workspace.read(cx);
            let id = ws.active_pane()?;
            ws.applet_view(&id, cx)?.downcast::<ArtboardView>().ok()
        })
    }
    fn read<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&ArtboardView, &App) -> R) -> Option<R> {
        let view = self.view(cx)?;
        Some(cx.update(|cx| f(view.read(cx), cx)))
    }
    fn act(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut ArtboardView, &mut Window, &mut Context<ArtboardView>)) {
        let Some(view) = self.view(cx) else { return };
        let _ = self.window.update(cx, |_, window, cx| view.update(cx, |view, cx| f(view, window, cx)));
        self.draw();
    }
    fn items(&self, cx: &mut AsyncApp) -> Vec<std::sync::Arc<Item>> {
        self.read(cx, |view, cx| view.editor(cx).store.all().to_vec()).unwrap_or_default()
    }
    /// The board's bounds in window points.
    fn bounds(&self, cx: &mut AsyncApp) -> Bounds<Pixels> {
        self.read(cx, |view, cx| view.board.read(cx).bounds).unwrap_or_default()
    }
    /// A board point in window points.
    fn screen(&self, p: BoardPoint, cx: &mut AsyncApp) -> (f64, f64) {
        let bounds = self.bounds(cx);
        let s = self.read(cx, |view, cx| view.editor(cx).to_screen(p)).unwrap_or_default();
        (f64::from(bounds.origin.x) + s.x, f64::from(bounds.origin.y) + s.y)
    }
    fn note_path(&self, cx: &mut AsyncApp) -> Option<PathBuf> {
        self.read(cx, |view, _| view.location.absolute())
    }
    fn focus_board(&self, cx: &mut AsyncApp) {
        self.act(cx, |view, window, cx| {
            let focus = view.board.read(cx).focus_handle().clone();
            window.focus(&focus, cx);
        });
    }
}

fn find<'a>(items: &'a [std::sync::Arc<Item>], src: &str) -> Option<&'a std::sync::Arc<Item>> {
    items.iter().find(|i| i.image().is_some_and(|image| image.src.contains(src)))
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, capture: &Path, cx: &mut AsyncApp) {
    crate::app_clipboard::use_test_clipboard();
    let Some(ns) = window.update(cx, |_, window, _| mac::ns_window(window).map(|p| p as usize)).ok().flatten() else { return };
    let dir = capture.parent().map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir);
    let stem = capture.file_stem().and_then(|s| s.to_str()).unwrap_or("native").to_owned();
    let vault = cx.update(|cx| workspace.read(cx).vault().to_path_buf());
    let run = Run { workspace, window, ns, dir, stem, vault };
    let steps = std::env::var("NOTOLIBRA_ARTBOARD_TEST").unwrap_or_else(|_| "all".into());
    // A board wide enough that handles stay well inside the window; the Electron capture's size to compare.
    if steps == "compare" {
        mac::set_content_size(run.ns(), 1400., 900.);
    } else {
        mac::set_content_size(run.ns(), 2400., 1200.);
    }
    run.settle(600, cx).await;
    let mut check = Check { passed: 0, failed: Vec::new() };
    if steps == "compare" {
        compare(&run, cx).await;
    } else if steps == "perf" {
        perf(&run, &mut check, cx).await;
    } else {
        flow(&run, &mut check, cx).await;
    }
    log::info!("artboard: summary {} passed, {} failed {:?}", check.passed, check.failed.len(), check.failed);
    let _ = std::fs::remove_dir_all(scratch_dir().join("Outside"));
}

async fn flow(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    // ── create ───────────────────────────────────────────────────────────
    let created = Instant::now();
    let _ = run.window.update(cx, |_, window, cx| {
        run.workspace.update(cx, |ws, cx| {
            let id = ws.open_launcher_tab(None, window, cx);
            ws.new_artboard_for_test(id.as_deref(), window, cx);
        })
    });
    let mut path = None;
    for _ in 0..100 {
        run.settle(30, cx).await;
        if let Some(found) = run.note_path(cx) {
            path = Some(found);
            break;
        }
    }
    let Some(path) = path else {
        check.ok("create: the board shows", false, "no artboard view in the active pane");
        return;
    };
    log::info!("artboard: board open in {:.0} ms", created.elapsed().as_secs_f64() * 1000.);
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let relative = path.strip_prefix(&run.vault).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    check.ok(
        "create: in Artboards, named for its time",
        relative.starts_with("Artboards/Artboard ") && relative.ends_with(".md"),
        &relative,
    );
    check.ok(
        "create: artboard: v1 and the new-note properties",
        artboard::is_artboard(&text) && text.contains("```artboard") && text.lines().count() > 6,
        &text,
    );
    // The board is laid out (and has bounds to drop on) after a frame or two.
    run.settle(300, cx).await;
    run.shot("empty");

    // ── drop ─────────────────────────────────────────────────────────────
    let bounds = run.bounds(cx);
    let center_point = point(bounds.origin.x + bounds.size.width / 2., bounds.origin.y + bounds.size.height / 2.);
    let outside = scratch_dir().join("Outside");
    // As a real drag does: the files enter, a frame finds the target under
    // them (drop targets are hit-tested on the last frame), then they drop.
    let drop = |paths: Vec<PathBuf>, at: Point<Pixels>, run: &Run, cx: &mut AsyncApp| {
        let paths = ExternalPaths(paths.into_iter().collect());
        let _ = run
            .window
            .update(cx, |_, window, cx| window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Entered { position: at, paths }), cx));
        run.draw();
        let _ = run
            .window
            .update(cx, |_, window, cx| window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Pending { position: at }), cx));
        run.draw();
        let _ = run
            .window
            .update(cx, |_, window, cx| window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Submit { position: at }), cx));
        run.draw();
    };
    let watch = screen_guard::watch();
    drop(vec![outside.join("Red.png"), outside.join("Blue.jpg")], center_point, run, cx);
    run.settle(500, cx).await;
    let shown = watch.finish(Duration::from_millis(300), cx).await;
    check.ok("drop: nothing shows on screen", shown.is_ok(), format!("{shown:?}"));
    let items = run.items(cx);
    let attachments = ["Red.png", "Blue.jpg"].iter().all(|name| run.vault.join(name).is_file());
    check.ok(
        "drop: images from outside become attachments",
        attachments,
        format!("{:?}", std::fs::read_dir(&run.vault).map(|d| d.flatten().map(|e| e.file_name()).collect::<Vec<_>>()).unwrap_or_default()),
    );
    let (red, blue) = (find(&items, "Red.png").cloned(), find(&items, "Blue.jpg").cloned());
    check.ok("drop: both placed", red.is_some() && blue.is_some(), items.len());
    if let (Some(red), Some(blue)) = (&red, &blue) {
        let selection = run.read(cx, |view, cx| view.editor(cx).selection().to_vec()).unwrap_or_default();
        check.ok("drop: placed images are selected", selection.len() == 2, format!("{selection:?}"));
        // Packed: their boxes don't overlap.
        let (a, b) = run.read(cx, |view, cx| (view.editor(cx).r#box(red), view.editor(cx).r#box(blue))).unwrap_or_default();
        let apart = a.x + a.w <= b.x + 0.5 || b.x + b.w <= a.x + 0.5 || a.y + a.h <= b.y + 0.5 || b.y + b.h <= a.y + 0.5;
        check.ok("drop: two or more are packed", apart, format!("{a:?} {b:?}"));
        check.ok(
            "drop: natural sizes from the files",
            (red.image().unwrap().w, red.image().unwrap().h) == (400., 300.)
                && (blue.image().unwrap().w, blue.image().unwrap().h) == (1200., 800.),
            "",
        );
    }
    drop(vec![run.vault.join("Refs/Sky.png")], point(center_point.x + px(150.), center_point.y), run, cx);
    run.settle(400, cx).await;
    let items = run.items(cx);
    check.ok(
        "drop: a vault image is linked where it is",
        find(&items, "[[Refs/Sky.png]]").is_some() && !run.vault.join("Sky.png").exists(),
        items.len(),
    );
    run.shot("dropped");

    // ── paste ────────────────────────────────────────────────────────────
    let png = image_cache::decode::encode_png(&picture(160, 120, [240, 200, 40], [60, 60, 60])).unwrap_or_default();
    crate::app_clipboard::set_test_item(ClipboardItem::new_image(&gpui_kit::Image::from_bytes(ImageFormat::Png, png)));
    run.focus_board(cx);
    run.key(9, "v", mac::CMD);
    run.settle(500, cx).await;
    let items = run.items(cx);
    check.ok(
        "paste: an image is saved as an attachment and placed",
        run.vault.join("Pasted image.png").is_file() && find(&items, "Pasted image.png").is_some(),
        items.len(),
    );

    // ── select and move ─────────────────────────────────────────────────
    run.focus_board(cx);
    run.key(53, "\u{1b}", 0);
    let Some(red) = find(&run.items(cx), "Red.png").cloned() else { return };
    let at = run.screen(BoardPoint { x: red.x, y: red.y }, cx);
    let shown = run.drag(at, (at.0 + 120., at.1 + 40.), 0, cx).await;
    check.ok("move: no window shows during the drag", shown.is_empty(), format!("{shown:?}"));
    let zoom = run.read(cx, |view, cx| view.editor(cx).camera.z).unwrap_or(1.);
    let moved = find(&run.items(cx), "Red.png").cloned().unwrap();
    check.ok(
        "move: dragging moves the image",
        ((moved.x - red.x) * zoom - 120.).abs() < 2. && ((moved.y - red.y) * zoom - 40.).abs() < 2.,
        format!("{:?} → {:?} at zoom {zoom}", (red.x, red.y), (moved.x, moved.y)),
    );
    let selection = run.read(cx, |view, cx| view.editor(cx).selection().to_vec()).unwrap_or_default();
    check.ok("move: the dragged image is selected", selection == [red.id.clone()], format!("{selection:?}"));
    run.shot("moved");

    // ── undo and redo ──────────────────────────────────────────────────
    run.key(6, "z", mac::CMD);
    let back = find(&run.items(cx), "Red.png").cloned().unwrap();
    check.ok("undo: ⌘Z puts it back", (back.x - red.x).abs() < 1e-6 && (back.y - red.y).abs() < 1e-6, format!("{:?}", (back.x, back.y)));
    run.key(6, "z", mac::CMD | mac::SHIFT);
    let again = find(&run.items(cx), "Red.png").cloned().unwrap();
    check.ok("redo: ⇧⌘Z moves it again", (again.x - moved.x).abs() < 1e-6, format!("{:?}", (again.x, again.y)));

    // ── rotate (⌘ drag about the item's centre) ────────────────────────
    let c = run.screen(BoardPoint { x: again.x, y: again.y }, cx);
    let shown = run.drag((c.0 + 60., c.1), (c.0, c.1 + 60.), mac::CMD, cx).await;
    let rotated = find(&run.items(cx), "Red.png").cloned().unwrap();
    check.ok(
        "rotate: ⌘ drag turns it a quarter",
        (rotated.rotation - std::f64::consts::FRAC_PI_2).abs() < 0.05 && shown.is_empty(),
        rotated.rotation,
    );
    run.shot("rotated");
    run.key(6, "z", mac::CMD);

    // ── scale (a corner handle) ───────────────────────────────────────
    let start = find(&run.items(cx), "Red.png").cloned().unwrap();
    let corner = run.read(cx, |view, cx| view.editor(cx).frame_corners()).flatten();
    if let Some(corner) = corner {
        let se = run.screen(corner[2], cx);
        let shown = run.drag(se, (se.0 + 40., se.1 + 30.), 0, cx).await;
        let scaled = find(&run.items(cx), "Red.png").cloned().unwrap();
        check.ok(
            "scale: a corner handle scales about the opposite one",
            scaled.scale > start.scale * 1.05 && shown.is_empty(),
            format!("{} → {} {shown:?}", start.scale, scaled.scale),
        );
        run.key(6, "z", mac::CMD);
    } else {
        check.ok("scale: the transform box shows", false, "no frame");
    }

    // ── flip, grayscale, pixelated ───────────────────────────────────
    run.key(4, "h", mac::SHIFT | ALT);
    let flipped = find(&run.items(cx), "Red.png").cloned().unwrap();
    check.ok("flip: ⇧⌥H mirrors it", flipped.flip_x, "");
    run.key(5, "g", ALT);
    let gray = find(&run.items(cx), "Red.png").cloned().unwrap();
    check.ok("grayscale: ⌥G", gray.image().is_some_and(|i| i.gray), "");
    run.shot("flipped");

    // ── crop (hold C and drag a region) ──────────────────────────────
    let before = find(&run.items(cx), "Red.png").cloned().unwrap();
    let c = run.screen(BoardPoint { x: before.x, y: before.y }, cx);
    run.key_down(8, "c");
    let shown = run.drag((c.0 - 40., c.1 - 30.), (c.0 + 40., c.1 + 30.), 0, cx).await;
    run.key_up(8, "c");
    let cropped = find(&run.items(cx), "Red.png").cloned().unwrap();
    let crop = cropped.image().and_then(|i| i.crop);
    check.ok(
        "crop: C drag crops to the region",
        crop.is_some_and(|c| c[2] < 400. && c[3] < 300.) && shown.is_empty(),
        format!("{crop:?} {shown:?}"),
    );
    run.shot("cropped");
    run.key(8, "c", mac::CMD | mac::SHIFT);
    let reset = find(&run.items(cx), "Red.png").cloned().unwrap();
    check.ok("crop: ⇧⌘C resets it", reset.image().is_some_and(|i| i.crop.is_none()), "");

    // ── opacity (⇧⌘⌥ drag) ───────────────────────────────────────────
    let c = run.screen(BoardPoint { x: reset.x, y: reset.y }, cx);
    let shown = run.drag(c, (c.0 - 60., c.1), mac::CMD | mac::SHIFT | ALT, cx).await;
    let faded = find(&run.items(cx), "Red.png").cloned().unwrap();
    check.ok(
        "opacity: ⇧⌘⌥ drag left fades it",
        (faded.opacity - 0.7).abs() < 0.03 && shown.is_empty(),
        format!("{} {shown:?}", faded.opacity),
    );

    // ── arrange, align, normalize, group ─────────────────────────────
    run.key(0, "a", mac::CMD);
    let selected = run.read(cx, |view, cx| view.editor(cx).selection().len()).unwrap_or(0);
    check.ok("select all: ⌘A", selected == run.items(cx).len(), selected);
    let before: Vec<_> = run.items(cx).iter().map(|i| (i.id.clone(), i.x, i.y)).collect();
    let entries = run.read(cx, |view, cx| {
        let editor = view.editor(cx);
        let (w, h, _) = editor.viewport();
        let entries: Vec<artboard::layout::Entry> = editor
            .store
            .children("")
            .iter()
            .map(|i| artboard::layout::Entry {
                id: i.id.clone(),
                r#box: editor.r#box(i),
                scale: i.scale,
                name: String::new(),
                z: i.z.clone(),
                added: i.added,
            })
            .collect();
        (entries, (w + 1.) / (h + 1.), editor.preferences().padding)
    });
    // ⌃⌘P: ⌘P is the app's Commands palette (docs/keymaps.md).
    run.key(35, "p", mac::CMD | mac::CTRL);
    let after = run.items(cx);
    if let Some((entries, aspect, pad)) = entries {
        let moves = artboard::layout::pack_optimal(&entries, aspect, pad);
        let matches = before.iter().all(|(id, x, y)| {
            let item = after.iter().find(|i| &i.id == id).unwrap();
            let m = moves.get(id).copied().unwrap_or_default();
            (item.x - (x + m.0)).abs() < 1e-6 && (item.y - (y + m.1)).abs() < 1e-6
        });
        check.ok("arrange: ⌃⌘P packs as the guillotine packer places them", matches && !moves.is_empty(), moves.len());
    }
    let boxes = run
        .read(cx, |view, cx| view.editor(cx).store.children("").iter().map(|i| view.editor(cx).r#box(i)).collect::<Vec<_>>())
        .unwrap_or_default();
    let overlapping = boxes.iter().enumerate().any(|(i, a)| {
        boxes.iter().skip(i + 1).any(|b| a.x < b.x + b.w - 0.5 && b.x < a.x + a.w - 0.5 && a.y < b.y + b.h - 0.5 && b.y < a.y + a.h - 0.5)
    });
    check.ok("arrange: nothing overlaps after packing", !overlapping, "");
    run.shot("arranged");
    run.key(123, "\u{f702}", mac::CMD);
    let lefts: Vec<f64> = run
        .read(cx, |view, cx| view.editor(cx).store.children("").iter().map(|i| view.editor(cx).r#box(i).x).collect())
        .unwrap_or_default();
    let min = lefts.iter().cloned().fold(f64::INFINITY, f64::min);
    check.ok(
        "align: ⌘← pushes left, some against the edge",
        lefts.iter().filter(|x| (*x - min).abs() < 1e-6).count() >= 1,
        format!("{lefts:?}"),
    );
    run.key(123, "\u{f702}", mac::CMD | ALT);
    let heights: Vec<f64> = run
        .read(cx, |view, cx| view.editor(cx).store.children("").iter().map(|i| view.editor(cx).r#box(i).h).collect())
        .unwrap_or_default();
    let mean = heights.iter().sum::<f64>() / heights.len().max(1) as f64;
    check.ok("normalize: ⌘⌥← gives every item the same height", heights.iter().all(|h| (h - mean).abs() < 0.5), format!("{heights:?}"));
    run.key(5, "g", mac::CMD);
    let groups = run.items(cx).iter().filter(|i| i.is_group()).count();
    check.ok("group: ⌘G groups the selection", groups == 1, groups);
    run.key(5, "g", mac::CMD | mac::SHIFT);
    let groups = run.items(cx).iter().filter(|i| i.is_group()).count();
    check.ok("ungroup: ⇧⌘G", groups == 0, groups);
    run.shot("normalized");

    // ── a note ───────────────────────────────────────────────────────
    run.key(53, "\u{1b}", 0);
    run.key(45, "n", 0);
    run.settle(100, cx).await;
    let editing = run.read(cx, |view, cx| view.editor(cx).editing().map(str::to_owned)).flatten();
    check.ok("note: N adds a note and edits it", editing.is_some(), "");
    if let Some(id) = editing {
        run.act(cx, |view, _, cx| {
            view.board.update(cx, |board, cx| {
                board.editor.update_note_text(&id, "**Value** study");
                board.editor.finish_editing();
                board.changed(cx);
            })
        });
        let note = run.items(cx).into_iter().find(|i| i.id == id);
        check.ok(
            "note: its text and laid-out size",
            note.as_ref().and_then(|n| n.note().map(|n| n.text == "**Value** study" && n.w >= 48.)).unwrap_or(false),
            "",
        );
        run.settle(300, cx).await;
        run.shot("note");
    }

    turned_note(run, check, cx).await;

    // ── pan and zoom ─────────────────────────────────────────────────
    let camera = run.read(cx, |view, cx| view.editor(cx).camera).unwrap_or_default();
    let _ = run.window.update(cx, |_, window, cx| {
        let position = point(center_point.x, center_point.y);
        window.dispatch_event(
            PlatformInput::ScrollWheel(ScrollWheelEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(-40.), px(-30.))),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
            }),
            cx,
        );
    });
    run.draw();
    let panned = run.read(cx, |view, cx| view.editor(cx).camera).unwrap_or_default();
    check.ok(
        "pan: two-finger scrolling pans",
        ((panned.x - camera.x) * camera.z - 40.).abs() < 1. && ((panned.y - camera.y) * camera.z - 30.).abs() < 1.,
        format!("{camera:?} → {panned:?}"),
    );
    let _ = run.window.update(cx, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::Pinch(PinchEvent {
                position: center_point,
                delta: 0.25,
                modifiers: Modifiers::default(),
                phase: TouchPhase::Moved,
            }),
            cx,
        );
    });
    run.draw();
    let zoomed = run.read(cx, |view, cx| view.editor(cx).camera).unwrap_or_default();
    check.ok("zoom: a pinch zooms about its centre", zoomed.z > panned.z * 1.1, format!("{} → {}", panned.z, zoomed.z));
    run.key(18, "!", mac::SHIFT);
    run.settle(400, cx).await;
    // ⇧1 (gpui reports "!" without Shift; the binding is `Shift+Digit1`) fits every item in view.
    let fitted = run.read(cx, |view, cx| {
        let editor = view.editor(cx);
        let view_box = editor.view();
        editor.store.children("").iter().all(|item| {
            let b = editor.r#box(item);
            b.x >= view_box.x - 0.5
                && b.y >= view_box.y - 0.5
                && b.x + b.w <= view_box.x + view_box.w + 0.5
                && b.y + b.h <= view_box.y + view_box.h + 0.5
        })
    });
    check.ok("fit: ⇧1 fits everything in view", fitted == Some(true), format!("{fitted:?}"));
    run.shot("fitted");

    // ── save, close, reopen ──────────────────────────────────────────
    run.settle(1500, cx).await;
    let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
    let expected = run
        .read(cx, |view, cx| {
            let parsed = artboard::parse_artboard(&on_disk).ok();
            let editor = view.editor(cx);
            parsed.map(|parsed| {
                let mut cache = artboard::RecordCache::default();
                artboard::serialize_artboard(&parsed, &editor.store.all(), artboard::board_bounds(&editor.store), &mut cache)
            })
        })
        .flatten();
    check.ok("save: the note on disk is the board as it is", expected.as_deref() == Some(on_disk.as_str()), "differs");
    let parsed = artboard::parse_artboard(&on_disk).map(|p| p.items.len()).unwrap_or(0);
    check.ok("save: every item is in the file", parsed == run.items(cx).len(), format!("{parsed} in the file"));
    let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    let id = cx.update(|cx| run.workspace.read(cx).active_pane()).unwrap_or_default();
    let _ = run.window.update(cx, |_, window, cx| run.workspace.update(cx, |ws, cx| ws.remove(&id, window, cx)));
    run.settle(300, cx).await;
    let reopen = path.clone();
    let _ = run.window.update(cx, |_, window, cx| {
        run.workspace.update(cx, |ws, cx| {
            ws.open_note(&reopen, None, crate::host::LinkOptions { keep: true, ..Default::default() }, None, false, window, cx);
        })
    });
    run.settle(1200, cx).await;
    let reopened = run.items(cx).len();
    check.ok("reopen: the same board shows", reopened == parsed && reopened > 0, reopened);
    let unchanged = std::fs::read_to_string(&path).unwrap_or_default() == on_disk
        && std::fs::metadata(&path).and_then(|m| m.modified()).ok() == modified;
    check.ok("reopen: opening rewrites nothing", unchanged, "");
    run.shot("reopened");
    // Copy as PNG goes to the (test) clipboard.
    run.act(cx, |view, _, cx| {
        view.board.update(cx, |board, cx| {
            board.editor.run_by_id("copy-png");
            board.changed(cx);
        })
    });
    run.settle(1500, cx).await;
    let copied = crate::app_clipboard::test_copied()
        .iter()
        .any(|item| item.entries().iter().any(|e| matches!(e, ClipboardEntry::Image(image) if image.bytes.starts_with(&[0x89, b'P']))));
    check.ok("copy as PNG: a PNG of the board on the clipboard", copied, "");
    // Closing the board's tab releases its images from the GPU at once.
    let before = cx.update(|cx| crate::images::GpuTextures::global(cx).resident_bytes());
    let id = cx.update(|cx| run.workspace.read(cx).active_pane()).unwrap_or_default();
    let _ = run.window.update(cx, |_, window, cx| run.workspace.update(cx, |ws, cx| ws.remove(&id, window, cx)));
    run.settle(300, cx).await;
    let after = cx.update(|cx| crate::images::GpuTextures::global(cx).resident_bytes());
    check.ok("close: the board's images leave the GPU", before > 0 && after == 0, format!("{before} → {after} bytes"));
    embeds(run, check, cx).await;
}

/// The states `archive/electron/scripts/native-editor/capture-electron-images.mjs` pictures in
/// the Electron app, over the same vault: `native-artboard-compare-<state>.png`.
async fn compare(run: &Run, cx: &mut AsyncApp) {
    let open = |file: &str, run: &Run, cx: &mut AsyncApp| {
        let path = run.vault.join(file);
        let _ = run.window.update(cx, |_, window, cx| {
            run.workspace.update(cx, |ws, cx| ws.open_note(&path, None, crate::host::LinkOptions::default(), None, false, window, cx))
        });
    };
    let click = |x: f64, y: f64, right: bool, run: &Run, cx: &mut AsyncApp| {
        if right {
            // gpui's own events: the menu opens on a right press.
            let position = point(px(x as f32), px(y as f32));
            for event in [
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Right,
                    position,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Right,
                    position,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                }),
            ] {
                let _ = run.window.update(cx, |_, window, cx| window.dispatch_event(event, cx));
                run.draw();
            }
        } else {
            run.mouse(mac::MouseKind::Down, x, y, 0);
            run.mouse(mac::MouseKind::Up, x, y, 0);
        }
    };
    // The Electron window has no page beside the note; neither does this one.
    let _ = run.window.update(cx, |_, window, cx| {
        run.workspace.update(cx, |ws, cx| {
            let pages: Vec<String> = ws.ordered_panes().into_iter().filter(|id| ws.pane(id).is_some_and(|p| p.kind == "browser")).collect();
            for id in pages {
                ws.remove(&id, window, cx);
            }
        })
    });
    open("Artboards/Compare board.md", run, cx);
    run.settle(1500, cx).await;
    let b = run.bounds(cx);
    let (x, y, w, h) = (f64::from(b.origin.x), f64::from(b.origin.y), f64::from(b.size.width), f64::from(b.size.height));
    click(x + w - 40., y + h / 2., false, run, cx);
    run.focus_board(cx);
    run.key(18, "!", mac::SHIFT);
    run.settle(800, cx).await;
    run.shot("compare-board");
    click(x + w * 0.3, y + h * 0.45, false, run, cx);
    run.settle(300, cx).await;
    run.shot("compare-board-selected");
    click(x + w - 30., y + h - 120., true, run, cx);
    run.settle(300, cx).await;
    run.shot("compare-board-menu");
    run.key(53, "\u{1b}", 0);
    open("Library/Compare.md", run, cx);
    run.settle(1500, cx).await;
    let library = cx.update(|cx| {
        let ws = run.workspace.read(cx);
        ws.active_pane().and_then(|id| ws.applet_view(&id, cx)).and_then(|v| v.downcast::<crate::library::LibraryView>().ok())
    });
    if let Some(library) = library {
        let at = cx.update(|cx| {
            let grid = library.read(cx).grid.read(cx);
            let index = grid.items().iter().position(|i| i.name == "Sky")?;
            let tile = grid.layout().tiles.iter().find(|t| t.index == index)?;
            let inset = library::grid::INSET;
            Some((
                f64::from(grid.bounds.origin.x) + inset + tile.x + tile.w / 2.,
                f64::from(grid.bounds.origin.y) + inset + tile.y + tile.h / 2. - grid.scroll,
            ))
        });
        if let Some((x, y)) = at {
            click(x, y, false, run, cx);
        }
        run.settle(800, cx).await;
        run.shot("compare-library");
        run.key(36, "\r", 0);
        run.settle(800, cx).await;
        run.shot("compare-library-viewer");
        for _ in 0..3 {
            run.key(124, "\u{f703}", 0);
        }
        run.settle(800, cx).await;
        run.shot("compare-library-viewer-file");
        run.key(53, "\u{1b}", 0);
    }
    open("Compare embeds.md", run, cx);
    run.settle(2500, cx).await;
    run.shot("compare-embed");
}

fn type_text(run: &Run, text: &str) {
    for ch in text.chars() {
        let code: u16 = match ch.to_ascii_lowercase() {
            'a' => 0,
            's' => 1,
            'd' => 2,
            'f' => 3,
            'h' => 4,
            'g' => 5,
            'z' => 6,
            'x' => 7,
            'c' => 8,
            'v' => 9,
            'b' => 11,
            'q' => 12,
            'w' => 13,
            'e' => 14,
            'r' => 15,
            'y' => 16,
            't' => 17,
            'o' => 31,
            'u' => 32,
            'i' => 34,
            'p' => 35,
            'l' => 37,
            'j' => 38,
            'k' => 40,
            'n' => 45,
            'm' => 46,
            ' ' => 49,
            _ => continue,
        };
        let flags = if ch.is_ascii_uppercase() { mac::SHIFT } else { 0 };
        mac::post_key_with(run.ns(), code, &ch.to_string(), flags);
        run.draw();
    }
}

/// A turned (then mirrored) note edits in place: typing reaches it through the
/// field's input handler, and the caret runs along the note's turned text.
async fn turned_note(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    run.focus_board(cx);
    run.key(53, "\u{1b}", 0);
    run.key(45, "n", 0);
    run.settle(100, cx).await;
    let Some(id) = run.read(cx, |view, cx| view.editor(cx).editing().map(str::to_owned)).flatten() else {
        check.ok("turned note: N edits a new note", false, "not editing");
        return;
    };
    type_text(run, "Turned");
    run.settle(60, cx).await;
    let text = |run: &Run, cx: &mut AsyncApp| {
        run.items(cx).into_iter().find(|i| i.id == id).and_then(|i| i.note().map(|n| n.text.clone())).unwrap_or_default()
    };
    let typed = text(run, cx);
    check.ok("note field: typed keys reach the note through the input handler", typed == "Turned", &typed);
    run.key(53, "\u{1b}", 0);
    run.settle(60, cx).await;
    let finished = run.read(cx, |view, cx| view.editor(cx).editing().is_none() && view.board.read(cx).field.is_none()).unwrap_or(false);
    check.ok("note field: Escape finishes editing", finished, "");
    for (rotation, flip) in [(0.6, false), (0.6, true)] {
        let edited = id.clone();
        run.act(cx, |view, _, cx| {
            view.board.update(cx, |board, cx| {
                let Some(item) = board.editor.store.get(&edited) else { return };
                let mut next = (*item).clone();
                (next.rotation, next.flip_x, next.scale) = (rotation, flip, 1.5);
                board.editor.store.begin();
                board.editor.store.put(vec![next]);
                board.editor.store.end();
                board.editor.store_changed();
                board.changed(cx);
            })
        });
        run.settle(100, cx).await;
        let Some(item) = run.items(cx).into_iter().find(|i| i.id == id) else { return };
        let (x, y) = run.screen(BoardPoint { x: item.x, y: item.y }, cx);
        for clicks in 1..=2 {
            mac::send_mouse_clicks(run.ns(), mac::MouseKind::Down, x, y, 0, clicks);
            run.draw();
            mac::send_mouse_clicks(run.ns(), mac::MouseKind::Up, x, y, 0, clicks);
            run.draw();
        }
        run.settle(100, cx).await;
        let len = text(run, cx).len();
        let carets = run
            .read(cx, |view, cx| {
                let board = view.board.read(cx);
                Some((board.editor.editing()? == id.as_str(), board.caret_line(0)?, board.caret_line(len)?))
            })
            .flatten();
        let name = if flip { "mirrored" } else { "turned" };
        let Some((editing, (start, _), (end, bottom))) = carets else {
            check.ok(&format!("{name} note: a double-click edits it"), false, "no field");
            continue;
        };
        let angle = f64::from(end.y - start.y).atan2(f64::from(end.x - start.x));
        let want = if flip { rotation + std::f64::consts::PI } else { rotation };
        let off = (angle - want + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
        // The caret itself stands across the line, turned with it.
        let across = f64::from(bottom.y - end.y).atan2(f64::from(bottom.x - end.x));
        let across_off = (across - rotation - std::f64::consts::FRAC_PI_2 + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
            - std::f64::consts::PI;
        check.ok(
            &format!("{name} note: a double-click edits it and the field follows its turn"),
            editing && off.abs() < 0.05 && across_off.abs() < 0.05,
            format!("text runs at {angle:.3} (want {want:.3}), caret at {across:.3}"),
        );
        if !flip {
            type_text(run, " study");
            run.settle(60, cx).await;
            let typed = text(run, cx);
            check.ok("turned note: typing while turned edits its text", typed == "Turned study", &typed);
        }
        run.shot(&format!("note-{name}"));
        run.key(53, "\u{1b}", 0);
        run.settle(60, cx).await;
    }
}

/// Thirty boards embedded in a note show cached pictures of the boards,
/// rendered off the UI thread on a miss; scrolling stays smooth; a warm cache
/// shows them at once; a click opens the board.
async fn embeds(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let cache = crate::drawing::previews::service().cache().dir().to_owned();
    let _ = std::fs::remove_dir_all(&cache);
    let state = |run: &Run, cx: &mut AsyncApp, pane: &str| -> (usize, usize, Vec<Bounds<Pixels>>) {
        let workspace = run.workspace.clone();
        cx.update(|cx| {
            let Some(note) = workspace.read(cx).note_view(pane) else { return (0, 0, Vec::new()) };
            let embeds = note.read(cx).editor().read(cx).embeds_for_test();
            let targets: Vec<Bounds<Pixels>> = embeds.iter().filter_map(|e| e.2).collect();
            (embeds.len(), targets.len(), targets)
        })
    };
    let open = |run: &Run, cx: &mut AsyncApp| -> Option<String> {
        let full = run.vault.join("Board gallery.md");
        run.window
            .update(cx, |_, window, cx| {
                run.workspace.update(cx, |ws, cx| {
                    ws.open_note(&full, None, crate::host::LinkOptions { keep: true, ..Default::default() }, None, false, window, cx)
                })
            })
            .ok()
            .flatten()
    };
    let until = async |run: &Run, cx: &mut AsyncApp, pane: &str, ms: u64| -> bool {
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(ms) {
            let (count, shown, _) = state(run, cx, pane);
            if count >= 1 && shown == count {
                return true;
            }
            run.draw();
            run.wait(8, cx).await;
        }
        false
    };
    let opened = Instant::now();
    let Some(pane) = open(run, cx) else {
        check.ok("embeds: open the gallery", false, "no pane");
        return;
    };
    let ready = until(run, cx, &pane, 30_000).await;
    let cold = opened.elapsed();
    let (count, shown, targets) = state(run, cx, &pane);
    check.ok("embeds: boards near the view show previews rendered on a cache miss", ready, format!("{shown} of {count} in {cold:?}"));
    log::info!(
        "artboard measure: gallery open to visible board previews, cold cache: {:.0} ms ({count} embeds drawn)",
        cold.as_secs_f64() * 1000.
    );
    run.settle(200, cx).await;
    run.shot("embeds");
    // What a preview shows: the sky picture's blue, and the note's yellow card.
    let first = std::fs::read_dir(&cache)
        .ok()
        .and_then(|dirs| dirs.flatten().flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten()).map(|f| f.path()).next());
    let colours = first.and_then(|file| image::open(file).ok()).map(|picture| {
        let picture = picture.to_rgba8();
        let near = |c: [u8; 3]| picture.pixels().filter(|p| p[3] > 200 && (0..3).all(|k| (p[k] as i32 - c[k] as i32).abs() < 24)).count();
        (picture.width(), near([70, 130, 200]), near([200, 220, 240]))
    });
    check.ok(
        "embeds: a preview shows the board's pictures",
        colours.is_some_and(|(w, a, b)| w > 100 && a > 200 && b > 200),
        format!("{colours:?}"),
    );
    // Scroll the whole note at 120 Hz, measuring frame work; misses keep rendering meanwhile.
    let position = targets.first().map(|t| t.center()).unwrap_or(point(px(900.), px(500.)));
    let mut work = Vec::new();
    let mut next = Instant::now();
    for tick in 0..720 {
        let now = Instant::now();
        if next > now {
            cx.background_executor().timer(next - now).await;
        }
        let at = Instant::now();
        next = at + Duration::from_micros(8333);
        let delta = if tick < 600 { -60. } else { 400. };
        let event = PlatformInput::ScrollWheel(ScrollWheelEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        });
        let _ = run.window.update(cx, |_, window, cx| window.dispatch_event(event, cx));
        run.draw();
        work.push(at.elapsed().as_secs_f64() * 1000.);
    }
    work.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let (p50, p95, max) = (work[work.len() / 2], work[work.len() * 95 / 100], work[work.len() - 1]);
    log::info!("artboard measure: scrolling {GALLERY} board embeds: frame work p50 {p50:.2} p95 {p95:.2} max {max:.2} ms");
    check.ok("embeds: scrolling thirty board embeds keeps frames under a refresh", p95 < 8.33, format!("p95 {p95:.2} max {max:.2} ms"));
    let started = Instant::now();
    let mut rendered = 0;
    while started.elapsed() < Duration::from_secs(30) {
        rendered = std::fs::read_dir(&cache)
            .map(|d| d.flatten().map(|f| std::fs::read_dir(f.path()).map_or(0, |e| e.count())).sum::<usize>())
            .unwrap_or(0);
        if rendered >= GALLERY {
            break;
        }
        run.settle(50, cx).await;
    }
    check.ok("embeds: every board scrolled past has a cached preview", rendered >= GALLERY, format!("{rendered} pictures"));
    // Warm: close and open again; pictures come from the cache.
    let _ = run.window.update(cx, |_, window, cx| run.workspace.update(cx, |ws, cx| ws.remove(&pane, window, cx)));
    run.settle(200, cx).await;
    let opened = Instant::now();
    let Some(pane) = open(run, cx) else { return };
    let ready = until(run, cx, &pane, 10_000).await;
    let warm = opened.elapsed();
    check.ok("embeds: a warm cache shows the board previews at once", ready && warm < Duration::from_millis(1500), format!("{warm:?}"));
    log::info!("artboard measure: gallery open to visible board previews, warm cache: {:.0} ms", warm.as_secs_f64() * 1000.);
    // A click on a preview opens its board.
    let (_, _, targets) = state(run, cx, &pane);
    if let Some(target) = targets.first() {
        let at = target.center();
        for event in [
            PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }),
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::default(),
                click_count: 1,
            }),
        ] {
            let _ = run.window.update(cx, |_, window, cx| window.dispatch_event(event, cx));
            run.draw();
        }
        run.settle(800, cx).await;
    }
    let opened = run.view(cx).map(|view| cx.update(|cx| view.read(cx).location.note.clone()));
    check.ok(
        "embeds: clicking a board preview opens the board",
        opened.as_deref().is_some_and(|n| n.starts_with("Boards/Board ")),
        format!("{opened:?}"),
    );
    run.shot("opened-from-embed");
}

// ── perf ─────────────────────────────────────────────────────────────

/// 500 images in a grid of 25 columns, with ten 6000 × 4000 photos.
fn perf_board(vault: &Path) {
    let started = Instant::now();
    let mut items = Vec::new();
    let threads: Vec<_> = (0..8)
        .map(|t| {
            let vault = vault.to_path_buf();
            std::thread::spawn(move || {
                for i in (t..500).step_by(8) {
                    let (w, h) =
                        if i % 50 == 7 { (6000, 4000) } else { [(800, 600), (1200, 900), (640, 960), (1600, 1000), (2400, 1600)][i % 5] };
                    let hue = (i * 37 % 255) as u8;
                    write_jpeg(&vault.join(format!("Perf/{i:03}.jpg")), &picture(w, h, [hue, 255 - hue, 120], [40, hue / 2, 200]));
                }
            })
        })
        .collect();
    for thread in threads {
        let _ = thread.join();
    }
    let keys = artboard::fractional::keys_between(None, None, 500).unwrap_or_default();
    for i in 0..500usize {
        let (w, h) =
            if i % 50 == 7 { (6000., 4000.) } else { [(800., 600.), (1200., 900.), (640., 960.), (1600., 1000.), (2400., 1600.)][i % 5] };
        let mut item = Item::new(
            format!("perf{i:03}"),
            keys[i].clone(),
            Kind::Image(artboard::model::Image { src: format!("[[Perf/{i:03}.jpg]]"), w, h, crop: None, gray: false, pixel: false }),
        );
        let scale = 300. / w.max(h);
        item.x = (i % 25) as f64 * 320.;
        item.y = (i / 25) as f64 * 320.;
        item.scale = scale;
        item.added = i as f64 + 1.;
        items.push(item);
    }
    let parsed = artboard::ParsedArtboard {
        frontmatter: "---\nartboard: v1\n---\n".into(),
        notes: String::new(),
        items: Vec::new(),
        unknown: Vec::new(),
        bounds: None,
    };
    let all: Vec<std::sync::Arc<Item>> = items.into_iter().map(std::sync::Arc::new).collect();
    let store = artboard::store::BoardStore::with(all.iter().map(|i| (**i).clone()).collect());
    let text = artboard::serialize_artboard(&parsed, &all, artboard::board_bounds(&store), &mut artboard::RecordCache::default());
    let _ = std::fs::create_dir_all(vault.join("Artboards"));
    let _ = std::fs::write(vault.join("Artboards/Perf board.md"), text);
    log::info!("artboard: perf board written in {:.1} s", started.elapsed().as_secs_f64());
}

/// Paint work and the intervals between frames; an interval spanning
/// `paused` (a picture taken mid-run) isn't counted.
fn stats(label: &str, frames: &[(Instant, Duration)], paused: Option<(Instant, Instant)>) {
    if frames.len() < 2 {
        log::info!("artboard: perf {label}: no frames");
        return;
    }
    let mut work: Vec<f64> = frames.iter().map(|(_, d)| d.as_secs_f64() * 1000.).collect();
    work.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let intervals: Vec<f64> = frames
        .windows(2)
        .filter(|w| paused.is_none_or(|(from, to)| w[1].0 < from || w[0].0 > to))
        .map(|w| (w[1].0 - w[0].0).as_secs_f64() * 1000.)
        .collect();
    let slow = intervals.iter().filter(|i| **i > 17.).count();
    let p = |q: f64| work[((work.len() - 1) as f64 * q).round() as usize];
    log::info!(
        "artboard: perf {label}: {} frames, paint work p50 {:.2} / p95 {:.2} / max {:.2} ms, intervals over 17 ms: {slow}, longest {:.1} ms",
        frames.len(),
        p(0.5),
        p(0.95),
        work[work.len() - 1],
        intervals.iter().cloned().fold(0., f64::max)
    );
}

async fn perf(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let (heap0, footprint0) = crate::images::footprint_mb();
    let path = run.vault.join("Artboards/Perf board.md");
    let started = Instant::now();
    let _ = run.window.update(cx, |_, window, cx| {
        run.workspace.update(cx, |ws, cx| {
            ws.open_note(&path, None, crate::host::LinkOptions { keep: true, ..Default::default() }, None, false, window, cx);
        })
    });
    let mut first_frame = None;
    let mut all_shown = None;
    for _ in 0..2000 {
        run.draw();
        if first_frame.is_none() && run.view(cx).is_some() {
            first_frame = Some(started.elapsed());
        }
        let ready = run.read(cx, |view, cx| {
            let editor = view.editor(cx);
            editor
                .store
                .all()
                .iter()
                .filter(|i| {
                    i.image().is_some_and(|image| {
                        crate::images::mips().status(&view.location.vault.join(artboard::model::image_path(&image.src)))
                            == image_cache::Status::Ready
                    })
                })
                .count()
        });
        if ready == Some(500) {
            all_shown = Some(started.elapsed());
            break;
        }
        run.wait(10, cx).await;
    }
    log::info!(
        "artboard: perf open: view in {:.0} ms, every image's first picture in {:.0} ms",
        first_frame.unwrap_or_default().as_secs_f64() * 1000.,
        all_shown.unwrap_or_default().as_secs_f64() * 1000.
    );
    check.ok("perf: 500 images open", all_shown.is_some(), "not all images loaded");
    run.settle(500, cx).await;
    run.shot("perf-open");
    // Panning and zooming at a simulated 120 Hz: the board's own paint work and the intervals.
    let Some(view) = run.view(cx) else { return };
    let board = cx.update(|cx| view.read(cx).board.clone());
    for (label, ticks) in [("pan across the board", 240usize), ("zoom in and out on a photo", 240), ("pan zoomed in", 240)] {
        cx.update(|cx| board.update(cx, |board, _| board.frames = Some(Vec::new())));
        let period = Duration::from_micros(8333);
        let mut next = Instant::now();
        let mut paused = None;
        let (mut whole, mut skipped) = (Vec::new(), 0);
        for tick in 0..ticks {
            let now = Instant::now();
            if next > now {
                cx.background_executor().timer(next - now).await;
            }
            next = Instant::now() + period;
            let _ = run.window.update(cx, |_, _, cx| {
                board.update(cx, |board, cx| {
                    let editor = &mut board.editor;
                    match label {
                        "pan across the board" => editor.pan_by(if tick < 120 { 24. } else { -24. }, if tick < 120 { 12. } else { -12. }),
                        "zoom in and out on a photo" => {
                            let (w, h, _) = editor.viewport();
                            editor.zoom_at(
                                editor.camera.z * if tick < 120 { 1.03 } else { 1. / 1.03 },
                                Some(BoardPoint { x: w / 2., y: h / 2. }),
                            );
                        }
                        _ => editor.pan_by(if tick < 120 { 30. } else { -30. }, 0.),
                    }
                    board.changed(cx);
                })
            });
            let before = cx.update(|cx| board.read(cx).frames.as_ref().map_or(0, Vec::len));
            let drawn = Instant::now();
            run.draw();
            whole.push(drawn.elapsed().as_secs_f64() * 1000.);
            if cx.update(|cx| board.read(cx).frames.as_ref().map_or(0, Vec::len)) == before {
                skipped += 1;
            }
            if label == "zoom in and out on a photo" && tick == 119 {
                let from = Instant::now();
                run.shot("perf-zoomed");
                paused = Some((from, Instant::now()));
                next = Instant::now();
            }
        }
        let frames = cx.update(|cx| board.update(cx, |board, _| board.frames.take().unwrap_or_default()));
        stats(label, &frames, paused);
        whole.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let p = |q: f64| whole[((whole.len() - 1) as f64 * q).round() as usize];
        log::info!(
            "artboard: perf {label}: whole window frames p50 {:.2} / p95 {:.2} / max {:.2} ms, over 8.3 ms: {}; ticks whose draw didn't paint the board: {skipped}",
            p(0.5),
            p(0.95),
            whole[whole.len() - 1],
            whole.iter().filter(|w| **w > 8.33).count()
        );
        if label == "zoom in and out on a photo" {
            // Zoomed onto one photo before the next pan: focus a 6000 × 4000 image.
            let _ = run.window.update(cx, |_, _, cx| {
                board.update(cx, |board, cx| {
                    board.editor.select(["perf007".to_owned()]);
                    board.editor.focus_selection();
                    board.changed(cx);
                })
            });
            run.settle(1500, cx).await;
            run.shot("perf-photo");
        }
    }
    let (heap, footprint) = crate::images::footprint_mb();
    let mips = crate::images::mips().stats();
    let resident = cx.update(|cx| crate::images::GpuTextures::global(cx).resident_bytes());
    log::info!(
        "artboard: perf memory: heap {heap:.0} MB (+{:.0}), footprint {footprint:.0} MB (+{:.0}); decoded levels {:.0} MB of {:.0} MB in {} decodes; atlas holds {:.0} MB",
        heap - heap0,
        footprint - footprint0,
        mips.bytes as f64 / 1_048_576.,
        mips.budget as f64 / 1_048_576.,
        mips.decodes,
        resident as f64 / 1_048_576.
    );
    let _ = std::fs::remove_dir_all(run.vault.join("Perf"));
}
