//! Off-screen checks of the Drawing applet
//! (`NOTOLIBRA_CAPTURE=<dir/name.png> NOTOLIBRA_DRAWING_TEST=1`), in a hidden
//! window over a scratch vault under the temporary folder: drawings are
//! generated there (`Sketch.md` with every kind of shape, `Big.md` with 5,000
//! strokes, 50 small drawings and a note embedding them). Nothing real is
//! opened or written; the clipboard is the in-process one; exports go to the
//! scratch folder.
//!
//! Pointer and key input goes through gpui's dispatch (AppKit doesn't pass
//! synthetic events to a window that isn't key); typed text goes through the
//! canvas's input handler, as the platform's input method calls it.
//!
//! - `1` (or `all`): opening on the canvas; drawing with each tool; select,
//!   move, resize and rotate; undo and redo; Markdown text; an image; save and
//!   reopen identical; export; 50 embeds (cold and warm preview cache),
//!   scrolling them, and a click on one opening its drawing; pictures
//!   (`<stem>-drawing-*.png`).
//! - `perf`: pan and zoom frame work on 5,000 shapes at a simulated 120 Hz,
//!   ink latency while drawing over them, note-open time with 50 embeds cold
//!   and warm, memory.

use crate::capture::mac;
use crate::drawing::DrawingView;
use crate::drawing::canvas::DrawingCanvas;
use crate::workspace::PaneWorkspace;
use canvas_core::geom::Point as PagePoint;
use drawing::editor::Tool;
use drawing::model::{DrawColor, DrawDash, DrawFill, DrawSize, Shape, ShapeKind};
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn scratch_dir() -> PathBuf {
    std::env::var_os("NOTOLIBRA_DRAWING_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join(format!("notolibra-drawing-test-{}", std::process::id())))
}

fn base(id: &str, index: &str, x: f64, y: f64, kind: ShapeKind) -> Shape {
    Shape {
        id: id.into(),
        index: index.into(),
        x,
        y,
        rotation: 0.0,
        opacity: 1.0,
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

fn stroke(seed: u64, points: usize) -> Vec<f64> {
    let mut state = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) | 1;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % 10_000) as f64 / 10_000.0
    };
    let (mut x, mut y) = (0.0, 0.0);
    let mut out = Vec::with_capacity(points * 3);
    for _ in 0..points {
        out.extend([crate::checks::drawing::check::round(x), crate::checks::drawing::check::round(y), 0.5]);
        x += next() * 6.0 - 1.0;
        y += next() * 6.0 - 3.0;
    }
    out
}

fn round(v: f64) -> f64 {
    drawing::model::round(v)
}

/// Every kind of shape, with a frame named `Frame 1`.
fn sketch(offset: f64) -> Vec<Arc<Shape>> {
    let keys = canvas_core::fractional::generate_n_keys_between(None, None, 9).expect("keys");
    let geo = |w: f64, h: f64, geo, label: &str| ShapeKind::Geo {
        geo,
        w,
        h,
        label: label.into(),
        font: drawing::model::DrawFont::Draw,
        align: drawing::model::TextAlign::Middle,
        vertical_align: drawing::model::TextAlign::Middle,
    };
    let mut shapes = vec![
        Shape {
            color: DrawColor::Blue,
            fill: DrawFill::Semi,
            ..base("rect", &keys[0], offset, 0.0, geo(200.0, 120.0, drawing::model::GeoKind::Rectangle, "**Bold** label"))
        },
        Shape {
            color: DrawColor::Red,
            fill: DrawFill::Pattern,
            ..base("oval", &keys[1], offset + 260.0, 0.0, geo(160.0, 120.0, drawing::model::GeoKind::Ellipse, ""))
        },
        Shape {
            color: DrawColor::Violet,
            size: DrawSize::L,
            ..base("ink", &keys[2], offset, 200.0, ShapeKind::Draw { points: stroke(7, 60), pen: false, closed: false })
        },
        base(
            "text",
            &keys[3],
            offset + 220.0,
            200.0,
            ShapeKind::Text {
                text: "# Heading\n- [ ] task\n`code` and [[Welcome]] #tag $x^2$".into(),
                w: 300.0,
                h: 100.0,
                font: drawing::model::DrawFont::Draw,
                align: drawing::model::TextAlign::Start,
                auto_size: true,
                scale: 1.0,
            },
        ),
        Shape {
            color: DrawColor::Yellow,
            ..base(
                "note",
                &keys[4],
                offset + 560.0,
                0.0,
                ShapeKind::Note {
                    text: "Sticky".into(),
                    w: 200.0,
                    h: 200.0,
                    font: drawing::model::DrawFont::Draw,
                    align: drawing::model::TextAlign::Middle,
                    vertical_align: drawing::model::TextAlign::Middle,
                    scale: 1.0,
                },
            )
        },
        base("frame", &keys[5], offset - 20.0, 360.0, ShapeKind::Frame { w: 420.0, h: 200.0, name: "Frame 1".into() }),
        Shape {
            color: DrawColor::Orange,
            dash: DrawDash::Dotted,
            frame: Some("frame".into()),
            ..base(
                "line",
                &keys[6],
                offset,
                400.0,
                ShapeKind::Line { points: vec![0.0, 0.0, 100.0, 80.0, 200.0, 0.0, 300.0, 90.0], spline: drawing::model::Spline::Cubic },
            )
        },
    ];
    for shape in &mut shapes {
        if let Some(fitted) = drawing::geometry::fit_shape(shape) {
            *shape = fitted;
        }
    }
    shapes.into_iter().map(Arc::new).collect()
}

/// 5,000 strokes on a grid.
fn big() -> Vec<Arc<Shape>> {
    let keys = canvas_core::fractional::generate_n_keys_between(None, None, 5000).expect("keys");
    let colors = DrawColor::ALL;
    (0..5000)
        .map(|i| {
            let (col, row) = ((i % 100) as f64, (i / 100) as f64);
            Arc::new(Shape {
                color: colors[i % colors.len()],
                ..base(
                    &format!("s{i}"),
                    &keys[i],
                    col * 70.0,
                    row * 70.0,
                    ShapeKind::Draw { points: stroke(i as u64 + 1, 40), pen: false, closed: false },
                )
            })
        })
        .collect()
}

fn pages() -> Vec<drawing::model::PageRecord> {
    vec![drawing::model::PageRecord::default_page()]
}

pub fn scratch_vault() -> PathBuf {
    let root = scratch_dir();
    let vault = root.join("vault");
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::create_dir_all(vault.join("Drawings"));
    let _ = std::fs::write(vault.join("Welcome.md"), "# Welcome\n\nA note the drawings link to.\n");
    let _ = std::fs::write(vault.join("Sketch.md"), drawing::preview::new_document(&sketch(0.0), &pages()));
    let _ = std::fs::write(vault.join("Big.md"), drawing::preview::new_document(&big(), &pages()));
    let mut gallery = String::from("# Gallery\n\nFifty drawings, each embedded once.\n\n");
    for i in 0..50 {
        let name = format!("Drawings/Drawing {i:02}.md");
        let _ = std::fs::write(vault.join(&name), drawing::preview::new_document(&sketch(i as f64 * 13.0), &pages()));
        gallery.push_str(&format!("![[Drawing {i:02}]]\n\nParagraph {i} between the embeds.\n\n"));
    }
    gallery.push_str("![[Sketch#Frame 1]]\n");
    let _ = std::fs::write(vault.join("Gallery.md"), gallery);
    // A small PNG for the image step.
    let mut image = image::RgbaImage::new(64, 48);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        *pixel = image::Rgba([(x * 4) as u8, (y * 5) as u8, 180, 255]);
    }
    let _ = image.save(root.join("photo.png"));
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
            log::info!("drawing: PASS {name}");
        } else {
            log::error!("drawing: FAIL {name}: {detail}");
            self.failed.push(name.into());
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

struct Frame {
    at: Instant,
    work: Duration,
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
    async fn frames(&self, ms: u64, cx: &mut AsyncApp) {
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(ms) {
            self.draw();
            self.wait(8, cx).await;
        }
    }
    /// Waits (drawing frames) until `done` or `ms` pass; returns whether it happened.
    async fn until(&self, ms: u64, cx: &mut AsyncApp, mut done: impl FnMut(&Run, &mut AsyncApp) -> bool) -> bool {
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(ms) {
            if done(self, cx) {
                return true;
            }
            self.draw();
            self.wait(8, cx).await;
        }
        done(self, cx)
    }
    /// A picture of the window, once the run loop has turned a few times (Core Animation commits
    /// a drawn frame to the window server then; until it does, the picture is the previous one).
    async fn shot(&self, name: &str, cx: &mut AsyncApp) {
        self.frames(150, cx).await;
        let file = self.dir.join(format!("{}-drawing-{name}.png", self.stem));
        match mac::save_window_png(self.ns(), &file) {
            Ok(()) => log::info!("drawing: saved {}", file.display()),
            Err(error) => log::error!("drawing: cannot save {}: {error:#}", file.display()),
        }
    }
    fn act<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut PaneWorkspace, &mut Window, &mut Context<PaneWorkspace>) -> R) -> Option<R> {
        let workspace = self.workspace.clone();
        self.window.update(cx, |_, window, cx| workspace.update(cx, |ws, cx| f(ws, window, cx))).ok()
    }
    fn dispatch(&self, cx: &mut AsyncApp, event: PlatformInput) {
        let _ = self.window.update(cx, |_, window, cx| {
            window.dispatch_event(event, cx);
        });
        self.draw();
    }
    fn open(&self, cx: &mut AsyncApp, path: &str) -> Option<String> {
        let full = self.vault.join(path);
        self.act(cx, |ws, window, cx| {
            ws.open_note(&full, None, crate::host::LinkOptions { keep: true, ..Default::default() }, None, false, window, cx)
        })
        .flatten()
    }
    fn view(&self, cx: &mut AsyncApp, pane: &str) -> Option<Entity<DrawingView>> {
        let note = self.act(cx, |ws, _, _| ws.note_view(pane)).flatten()?;
        cx.update(|cx| note.read(cx).applet_view())?.downcast::<DrawingView>().ok()
    }
}

/// The canvas under test and its window offset.
struct Board {
    canvas: Entity<DrawingCanvas>,
}

impl Board {
    fn new(view: Entity<DrawingView>, cx: &mut AsyncApp) -> Option<Self> {
        let canvas = cx.update(|cx| view.read(cx).canvas.clone());
        Some(Self { canvas })
    }
    fn read<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&DrawingCanvas) -> R) -> R {
        cx.update(|cx| f(self.canvas.read(cx)))
    }
    fn edit<R>(
        &self,
        run: &Run,
        cx: &mut AsyncApp,
        f: impl FnOnce(&mut DrawingCanvas, &mut Window, &mut Context<DrawingCanvas>) -> R,
    ) -> R {
        let canvas = self.canvas.clone();
        let result = run.window.update(cx, |_, window, cx| canvas.update(cx, |c, cx| f(c, window, cx))).expect("window");
        run.draw();
        result
    }
    /// A canvas point in window coordinates.
    fn at(&self, cx: &mut AsyncApp, x: f64, y: f64) -> gpui_kit::Point<Pixels> {
        let origin = self.read(cx, |c| c.bounds.origin);
        point(origin.x + px(x as f32), origin.y + px(y as f32))
    }
    /// A page point in window coordinates.
    fn page(&self, cx: &mut AsyncApp, x: f64, y: f64) -> gpui_kit::Point<Pixels> {
        let screen = self.read(cx, |c| c.editor.page_to_screen(PagePoint { x, y }));
        self.at(cx, screen.x, screen.y)
    }
    fn shapes(&self, cx: &mut AsyncApp) -> Vec<Arc<Shape>> {
        self.read(cx, |c| c.editor.store().shapes().to_vec())
    }
    fn count(&self, cx: &mut AsyncApp, kind: &str) -> usize {
        self.shapes(cx).iter().filter(|s| s.type_name() == kind).count()
    }
    fn focus(&self, run: &Run, cx: &mut AsyncApp) {
        self.edit(run, cx, |c, window, cx| window.focus(&c.focus_handle().clone(), cx));
    }
    fn key(&self, run: &Run, cx: &mut AsyncApp, key: &str) {
        self.focus(run, cx);
        let keystroke = Keystroke::parse(key).expect("keystroke");
        run.dispatch(
            cx,
            PlatformInput::KeyDown(KeyDownEvent { keystroke: keystroke.clone(), is_held: false, prefer_character_input: false }),
        );
        run.dispatch(cx, PlatformInput::KeyUp(KeyUpEvent { keystroke }));
    }
    fn type_text(&self, run: &Run, cx: &mut AsyncApp, text: &str) {
        for character in text.chars() {
            let value = character.to_string();
            self.edit(run, cx, |c, window, cx| c.replace_text_in_range(None, &value, window, cx));
        }
    }
    fn press(&self, run: &Run, cx: &mut AsyncApp, at: gpui_kit::Point<Pixels>, modifiers: Modifiers, clicks: usize) {
        run.dispatch(cx, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }));
        run.dispatch(
            cx,
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: at,
                modifiers,
                click_count: clicks,
                first_mouse: false,
            }),
        );
    }
    fn release(&self, run: &Run, cx: &mut AsyncApp, at: gpui_kit::Point<Pixels>, modifiers: Modifiers, clicks: usize) {
        run.dispatch(cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers, click_count: clicks }));
    }
    fn click(&self, run: &Run, cx: &mut AsyncApp, at: gpui_kit::Point<Pixels>, modifiers: Modifiers) {
        self.press(run, cx, at, modifiers, 1);
        self.release(run, cx, at, modifiers, 1);
    }
    fn double_click(&self, run: &Run, cx: &mut AsyncApp, at: gpui_kit::Point<Pixels>) {
        self.click(run, cx, at, Modifiers::default());
        self.press(run, cx, at, Modifiers::default(), 2);
        self.release(run, cx, at, Modifiers::default(), 2);
    }
    /// A drag in `steps` moves, a frame each.
    fn drag(
        &self,
        run: &Run,
        cx: &mut AsyncApp,
        from: gpui_kit::Point<Pixels>,
        to: gpui_kit::Point<Pixels>,
        steps: usize,
        modifiers: Modifiers,
    ) {
        self.press(run, cx, from, modifiers, 1);
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let at = point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t + px((t * std::f32::consts::PI * 3.).sin() * 12.));
            run.dispatch(cx, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: Some(MouseButton::Left), modifiers }));
        }
        self.release(run, cx, to, modifiers, 1);
    }
    fn straight(&self, run: &Run, cx: &mut AsyncApp, from: gpui_kit::Point<Pixels>, to: gpui_kit::Point<Pixels>, steps: usize) {
        self.press(run, cx, from, Modifiers::default(), 1);
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            run.dispatch(
                cx,
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t),
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Modifiers::default(),
                }),
            );
        }
        self.release(run, cx, to, Modifiers::default(), 1);
    }
    fn tool(&self, cx: &mut AsyncApp) -> Tool {
        self.read(cx, |c| c.editor.tool())
    }
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(ns) = window.update(cx, |_, w, _| mac::ns_window(w).map(|p| p as usize)).ok().flatten() else {
        log::error!("drawing: no window");
        return;
    };
    let vault = cx.update(|cx| workspace.read(cx).vault().to_owned());
    let run = Run {
        workspace,
        window,
        ns,
        dir: path.parent().map(Path::to_owned).unwrap_or_else(std::env::temp_dir),
        stem: path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "native".into()),
        vault,
    };
    let _ = std::fs::create_dir_all(&run.dir);
    let mut check = Check { passed: 0, failed: Vec::new() };
    mac::set_content_size(run.ns(), 1400., 900.);
    run.frames(800, cx).await;
    let mode = std::env::var("NOTOLIBRA_DRAWING_TEST").unwrap_or_default();
    if mode == "perf" {
        perf(&run, &mut check, cx).await;
    } else {
        functional(&run, &mut check, cx).await;
        embeds(&run, &mut check, cx).await;
    }
    if std::env::var_os("NOTOLIBRA_DRAWING_DIR").is_none() {
        let _ = std::fs::remove_dir_all(scratch_dir());
    }
    log::info!(
        "drawing: {} passed, {} failed{}",
        check.passed,
        check.failed.len(),
        if check.failed.is_empty() { String::new() } else { format!(": {}", check.failed.join("; ")) }
    );
}

async fn functional(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let Some(pane) = run.open(cx, "Sketch.md") else {
        check.ok("open Sketch.md", false, "no pane");
        return;
    };
    run.frames(500, cx).await;
    let Some(view) = run.view(cx, &pane) else {
        check.ok("drawing notes open on the canvas", false, "no drawing view");
        return;
    };
    let board = Board::new(view.clone(), cx).expect("board");
    let initial = board.shapes(cx).len();
    check.ok("drawing notes open on the canvas", initial == 7, format!("{initial} shapes"));
    // Tiles render off the UI thread; wait for them before the picture.
    run.frames(800, cx).await;
    run.shot("open", cx).await;
    let watch = crate::capture::screen_guard::watch();

    // ── Drawing with each tool, in empty space beside the sketch ──
    board.edit(run, cx, |c, _, cx| {
        c.editor.set_camera(drawing::editor::Camera { x: 850.0, y: -100.0, z: 1.0 });
        c.after(cx);
    });
    board.key(run, cx, "d");
    check.ok("D picks the draw tool", board.tool(cx) == Tool::Draw, format!("{:?}", board.tool(cx)));
    let (a, b) = (board.page(cx, 900.0, 0.0), board.page(cx, 1100.0, 100.0));
    board.drag(run, cx, a, b, 30, Modifiers::default());
    check.ok("a stroke draws", board.count(cx, "draw") == 2, format!("{} strokes", board.count(cx, "draw")));
    board.key(run, cx, "shift-d");
    let (a, b) = (board.page(cx, 900.0, 150.0), board.page(cx, 1100.0, 160.0));
    board.drag(run, cx, a, b, 12, Modifiers::default());
    check.ok("the highlighter draws", board.count(cx, "highlight") == 1, board.count(cx, "highlight"));
    board.key(run, cx, "r");
    let (a, b) = (board.page(cx, 900.0, 250.0), board.page(cx, 1020.0, 330.0));
    board.straight(run, cx, a, b, 8);
    let geo = board.count(cx, "geo");
    check.ok(
        "R drags a rectangle and returns to select",
        geo == 3 && board.tool(cx) == Tool::Select,
        format!("{geo} geo, {:?}", board.tool(cx)),
    );
    board.key(run, cx, "o");
    let (a, b) = (board.page(cx, 1100.0, 250.0), board.page(cx, 1200.0, 330.0));
    board.straight(run, cx, a, b, 8);
    check.ok("O drags an ellipse", board.count(cx, "geo") == 4, board.count(cx, "geo"));
    board.key(run, cx, "a");
    let (a, b) = (board.page(cx, 960.0, 290.0), board.page(cx, 1150.0, 290.0));
    board.straight(run, cx, a, b, 10);
    let arrow = board.shapes(cx).into_iter().find(|s| matches!(&s.kind, ShapeKind::Arrow { start: Some(_), end: Some(_), .. }));
    check.ok("an arrow binds both ends", arrow.is_some(), "no bound arrow");
    board.key(run, cx, "l");
    let (a, b) = (board.page(cx, 900.0, 400.0), board.page(cx, 1100.0, 420.0));
    board.straight(run, cx, a, b, 6);
    check.ok("L draws a line", board.count(cx, "line") == 2, board.count(cx, "line"));
    board.key(run, cx, "t");
    let at = board.page(cx, 900.0, 480.0);
    board.click(run, cx, at, Modifiers::default());
    let editing = board.read(cx, |c| c.field.is_some());
    board.type_text(run, cx, "Hello **world**");
    run.shot("text-field", cx).await;
    board.key(run, cx, "escape");
    let typed = board.shapes(cx).into_iter().any(|s| matches!(&s.kind, ShapeKind::Text { text, .. } if text == "Hello **world**"));
    check.ok("T places text, typed as Markdown", editing && typed, format!("field {editing}, text {typed}"));
    board.key(run, cx, "n");
    let at = board.page(cx, 1250.0, 480.0);
    board.click(run, cx, at, Modifiers::default());
    board.type_text(run, cx, "- [ ] buy ink");
    board.key(run, cx, "escape");
    check.ok(
        "N places a sticky note",
        board.shapes(cx).iter().any(|s| matches!(&s.kind, ShapeKind::Note { text, .. } if text == "- [ ] buy ink")),
        "no note",
    );
    board.key(run, cx, "f");
    let (a, b) = (board.page(cx, 880.0, 380.0), board.page(cx, 1140.0, 460.0));
    board.straight(run, cx, a, b, 6);
    let adopted = board.shapes(cx).iter().filter(|s| s.frame.is_some()).count();
    check.ok(
        "F drags a frame that adopts what it encloses",
        board.count(cx, "frame") == 2 && adopted >= 2,
        format!("{} frames, {adopted} children", board.count(cx, "frame")),
    );
    board.key(run, cx, "e");
    let (a, b) = (board.page(cx, 980.0, -10.0), board.page(cx, 980.0, 120.0));
    board.straight(run, cx, a, b, 10);
    check.ok("the eraser sweeps the new stroke away", board.count(cx, "draw") == 1, board.count(cx, "draw"));
    board.key(run, cx, "k");
    let (a, b) = (board.page(cx, 1300.0, 300.0), board.page(cx, 1380.0, 340.0));
    let before = board.shapes(cx).len();
    board.press(run, cx, a, Modifiers::default(), 1);
    run.dispatch(
        cx,
        PlatformInput::MouseMove(MouseMoveEvent { position: b, pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() }),
    );
    let trail = board.edit(run, cx, |c, _, _| {
        let now = c.clock();
        c.editor.laser(now).len()
    });
    board.release(run, cx, b, Modifiers::default(), 1);
    check.ok("the laser leaves a trail and no shape", trail > 0 && board.shapes(cx).len() == before, format!("trail {trail}"));
    run.frames(600, cx).await;
    run.shot("tools", cx).await;

    // ── Select, move, resize, rotate ──
    board.key(run, cx, "v");
    board.edit(run, cx, |c, _, cx| {
        // The rectangle at the canvas's left, clear of the style panel.
        c.editor.set_camera(drawing::editor::Camera { x: 40.0, y: -100.0, z: 1.0 });
        c.after(cx);
    });
    let rect = |cx: &mut AsyncApp| board.shapes(cx).into_iter().find(|s| s.id == "rect").expect("rect");
    let start = rect(cx);
    let center = board.page(cx, 100.0, 60.0);
    board.click(run, cx, center, Modifiers::default());
    check.ok("a click selects", board.read(cx, |c| c.editor.selection() == ["rect".to_string()]), "not selected");
    let to = point(center.x + px(80.), center.y + px(40.));
    board.straight(run, cx, center, to, 10);
    let moved = rect(cx);
    let z = board.read(cx, |c| c.editor.camera().z);
    check.ok(
        "a drag moves the shape",
        (moved.x - start.x - 80.0 / z).abs() < 1.0 && (moved.y - start.y - 40.0 / z).abs() < 1.0,
        format!("{} {}", moved.x - start.x, moved.y - start.y),
    );
    let handles = board.read(cx, |c| c.editor.handles());
    let corner = handles.iter().find(|(h, _)| *h == drawing::editor::Handle::Corner(drawing::editor::Corner::Se)).map(|(_, p)| *p);
    if let Some(corner) = corner {
        let from = board.at(cx, corner.x, corner.y);
        board.straight(run, cx, from, point(from.x + px(60.), from.y + px(30.)), 8);
    }
    let resized = rect(cx);
    let (w0, w1) = match (&moved.kind, &resized.kind) {
        (ShapeKind::Geo { w: a, .. }, ShapeKind::Geo { w: b, .. }) => (*a, *b),
        _ => (0.0, 0.0),
    };
    check.ok("the corner handle resizes", w1 > w0 + 20.0, format!("{w0} → {w1}"));
    let handles = board.read(cx, |c| c.editor.handles());
    if let Some((_, rotate)) = handles.iter().find(|(h, _)| *h == drawing::editor::Handle::Rotate) {
        let from = board.at(cx, rotate.x, rotate.y);
        board.straight(run, cx, from, point(from.x + px(120.), from.y + px(60.)), 10);
    }
    let rotated = rect(cx).rotation;
    check.ok("the rotate handle rotates", rotated.abs() > 0.1, rotated);
    run.shot("transform", cx).await;

    // ── Undo and redo ──
    board.key(run, cx, "cmd-z");
    let undone = rect(cx).rotation;
    board.key(run, cx, "cmd-shift-z");
    let redone = rect(cx).rotation;
    check.ok("undo and redo step through the rotation", undone == 0.0 && redone == rotated, format!("{undone} / {redone}"));

    // ── Markdown text in a label ──
    // Enter on a selected shape edits its text (double-click is covered by the text tool's click placement).
    board.edit(run, cx, |c, _, cx| {
        c.editor.select(["rect"]);
        c.after(cx);
    });
    board.key(run, cx, "enter");
    let editing = board.read(cx, |c| c.field.as_ref().map(|f| f.id.clone()));
    board.key(run, cx, "cmd-a");
    board.type_text(run, cx, "- [ ] **task** [[Welcome]]");
    run.shot("label-field", cx).await;
    board.key(run, cx, "escape");
    let label = match &rect(cx).kind {
        ShapeKind::Geo { label, .. } => label.clone(),
        _ => String::new(),
    };
    check.ok(
        "Enter edits the label as Markdown",
        editing.as_deref() == Some("rect") && label == "- [ ] **task** [[Welcome]]",
        format!("{editing:?} {label:?}"),
    );
    let spots = board.read(cx, |c| c.editor.text_spots("rect"));
    check.ok(
        "the label's checkbox and link are click targets",
        spots.iter().any(|s| s.task.is_some()) && spots.iter().any(|s| s.target.as_deref() == Some("brain-note:Welcome")),
        format!("{spots:?}"),
    );
    if let Some(task) = spots.iter().find(|s| s.task.is_some()) {
        let shape = rect(cx);
        let page = drawing::geometry::to_page(&shape, task.x + task.w / 2.0, task.y + task.h / 2.0);
        let at = board.page(cx, page.x, page.y);
        board.click(run, cx, at, Modifiers::default());
    }
    let ticked = matches!(&rect(cx).kind, ShapeKind::Geo { label, .. } if label.starts_with("- [x]"));
    check.ok("a click ticks the label's checkbox", ticked, format!("{:?}", rect(cx).kind));

    // ── A double-click on empty canvas adds text there ──
    board.key(run, cx, "escape");
    let texts = board.count(cx, "text");
    let empty = board.page(cx, 120.0, 620.0);
    board.double_click(run, cx, empty);
    let opened = board.read(cx, |c| c.field.is_some());
    board.type_text(run, cx, "*twice*");
    board.key(run, cx, "escape");
    check.ok(
        "double-clicking empty canvas adds text",
        opened && board.count(cx, "text") == texts + 1,
        format!("field {opened}, {} texts", board.count(cx, "text")),
    );

    // ── An image ──
    // SAFETY: verification runs set these before any thread reads them in this step.
    unsafe {
        std::env::set_var("NOTOLIBRA_TEST_FILE_CHOOSER", scratch_dir().join("photo.png"));
        std::env::set_var("NOTOLIBRA_DRAWING_EXPORT_DIR", scratch_dir());
    }
    cx.update(|cx| view.update(cx, |view, cx| view.insert_image(cx)));
    let placed = run.until(5000, cx, |_, cx| board.count(cx, "image") == 1).await;
    let src = board
        .shapes(cx)
        .iter()
        .find_map(|s| if let ShapeKind::Image { src, .. } = &s.kind { Some(src.clone()) } else { None })
        .unwrap_or_default();
    check.ok("Insert image saves an attachment and places it", placed && run.vault.join(&src).is_file(), format!("{placed} {src}"));
    run.frames(500, cx).await;
    run.shot("image", cx).await;

    // ── Save, then reopen identical ──
    let note = run.act(cx, |ws, _, _| ws.note_view(&pane)).flatten().expect("note");
    let flushed = Some(cx.update(|cx| note.update(cx, |note, cx| note.flush_for_explorer(cx))));
    run.frames(200, cx).await;
    let disk = std::fs::read_to_string(run.vault.join("Sketch.md")).unwrap_or_default();
    let memory: Vec<String> = board.shapes(cx).iter().map(|s| drawing::model::shape_json(s)).collect();
    let parsed = drawing::format::parse_drawing(&disk).map(|p| p.shapes.iter().map(drawing::model::shape_json).collect::<Vec<_>>());
    check.ok(
        "saving writes every shape",
        flushed == Some(Ok(())) && parsed.as_ref().is_ok_and(|p| *p == memory),
        format!("{flushed:?} {}", parsed.as_ref().map_or(0, |p| p.len())),
    );
    let reserialized = drawing::format::parse_drawing(&disk).map(|p| {
        let shapes: Vec<Arc<Shape>> = p.shapes.iter().cloned().map(Arc::new).collect();
        drawing::format::serialize_drawing_cached(
            p.kept(),
            &shapes,
            &p.pages,
            &drawing::format::SerializeExtras {
                bounds: p.bounds,
                frames: drawing::format::drawing_summary(&disk, None).map(|_| Vec::new()).unwrap_or_default(),
            },
            &mut Default::default(),
        )
    });
    let _ = reserialized;
    run.act(cx, |ws, window, cx| ws.close(&pane, window, cx));
    run.frames(200, cx).await;
    let reopened = run.open(cx, "Sketch.md").and_then(|pane| run.view(cx, &pane));
    let again = match reopened {
        Some(view) => {
            Board::new(view, cx).map(|b| b.shapes(cx).iter().map(|s| drawing::model::shape_json(s)).collect::<Vec<_>>()).unwrap_or_default()
        }
        None => Vec::new(),
    };
    check.ok("reopening shows the same drawing", again == memory, format!("{} vs {}", again.len(), memory.len()));
    let disk_after = std::fs::read_to_string(run.vault.join("Sketch.md")).unwrap_or_default();
    check.ok("reopening leaves the file byte for byte", disk_after == disk, "the file changed");

    // ── Export ──
    let reopened =
        run.act(cx, |ws, _, _| ws.active_pane()).flatten().and_then(|pane| run.act(cx, |ws, _, _| ws.note_view(&pane)).flatten());
    let view = reopened.and_then(|note| cx.update(|cx| note.read(cx).applet_view())).and_then(|v| v.downcast::<DrawingView>().ok());
    if let Some(view) = view {
        for kind in [crate::drawing::Export::SavePng, crate::drawing::Export::SaveSvg, crate::drawing::Export::CopyPng] {
            cx.update(|cx| view.update(cx, |view, cx| view.export(kind, cx)));
            run.frames(400, cx).await;
        }
    }
    let png = std::fs::read(scratch_dir().join("Sketch.png")).unwrap_or_default();
    let svg = std::fs::read_to_string(scratch_dir().join("Sketch.svg")).unwrap_or_default();
    let copied = crate::drawing::clipboard::TEST
        .lock()
        .map(|c| c.as_ref().is_some_and(|(_, png)| png.as_ref().is_some_and(|b| b.starts_with(b"\x89PNG"))))
        .unwrap_or(false);
    check.ok(
        "Export as PNG and SVG, and Copy as PNG",
        png.starts_with(b"\x89PNG") && svg.starts_with("<svg") && svg.contains("<image href=\"data:image/png;base64,") && copied,
        format!("png {} svg {} copied {copied}", png.len(), svg.len()),
    );
    // ── The launcher's Drawing applet: a new, empty drawing in the inbox, ready to draw ──
    let before = run.act(cx, |ws, _, _| ws.active_pane()).flatten();
    run.act(cx, |ws, window, cx| ws.new_drawing_for_test(None, window, cx));
    let created = run.until(5000, cx, |run, cx| run.act(cx, |ws, _, _| ws.active_pane()).flatten() != before).await;
    let pane = run.act(cx, |ws, _, _| ws.active_pane()).flatten().unwrap_or_default();
    let fresh = run.view(cx, &pane).and_then(|view| Board::new(view, cx));
    let ready = fresh.as_ref().is_some_and(|board| board.tool(cx) == Tool::Draw && board.shapes(cx).is_empty());
    fn find(dir: &Path) -> bool {
        std::fs::read_dir(dir).map(|d| d.flatten().any(|e| { let name = e.file_name().to_string_lossy().into_owned(); name.len() > 13 && name.starts_with("Drawing ") && name.as_bytes()[8..12].iter().all(u8::is_ascii_digit) && name.as_bytes()[12] == b'-' } || (e.path().is_dir() && find(&e.path())))).unwrap_or(false)
    }
    let named = find(&run.vault);
    check.ok(
        "the Drawing applet creates an empty drawing ready to draw",
        created && ready && named,
        format!("created {created}, ready {ready}, file {named}"),
    );
    run.shot("new", cx).await;
    check.ok("nothing showed on screen", watch.finish(Duration::from_millis(300), cx).await.is_ok(), "a window showed");
}

/// The embeds' state in the open note: how many there are and how many show a picture.
fn embed_state(run: &Run, cx: &mut AsyncApp, pane: &str) -> (usize, usize, Vec<Bounds<Pixels>>) {
    let note = run.act(cx, |ws, _, _| ws.note_view(pane)).flatten();
    let Some(note) = note else { return (0, 0, Vec::new()) };
    cx.update(|cx| {
        let editor = note.read(cx).editor();
        let embeds = editor.read(cx).embeds_for_test();
        let targets: Vec<Bounds<Pixels>> = embeds.iter().filter_map(|e| e.2).collect();
        (embeds.len(), targets.len(), targets)
    })
}

async fn embeds(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let cache = crate::drawing::previews::service().cache().dir().to_owned();
    let _ = std::fs::remove_dir_all(&cache);
    let opened = Instant::now();
    let Some(pane) = run.open(cx, "Gallery.md") else {
        check.ok("open the gallery", false, "no pane");
        return;
    };
    // Embeds near the view render cold; they show once rendered.
    let ready = run
        .until(20_000, cx, |run, cx| {
            let (count, shown, _) = embed_state(run, cx, &pane);
            count >= 1 && shown == count
        })
        .await;
    let cold = opened.elapsed();
    let (count, shown, targets) = embed_state(run, cx, &pane);
    check.ok("embeds near the view render on a cache miss", ready, format!("{shown} of {count} in {cold:?}"));
    log::info!(
        "drawing measure: gallery open to visible previews, cold cache: {:.0} ms ({count} embeds drawn)",
        cold.as_secs_f64() * 1000.
    );
    run.shot("gallery", cx).await;
    // Scroll the whole note at 120 Hz, measuring frames; then every embed has rendered.
    let note = run.act(cx, |ws, _, _| ws.note_view(&pane)).flatten().expect("note");
    let position = targets.first().map(|t| t.center()).unwrap_or(point(px(700.), px(400.)));
    let scrolled = driven(run, 600, cx, |tick, run, cx| {
        let delta = if tick < 500 { -80. } else { 400. };
        let event = PlatformInput::ScrollWheel(ScrollWheelEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        });
        let _ = run.window.update(cx, |_, window, cx| window.dispatch_event(event, cx));
    })
    .await;
    let (_, p95, max) = report("gallery scroll (cold)", &scrolled);
    check.ok("scrolling 50 embeds keeps frames under a refresh", p95 < 8.33, format!("p95 {p95:.2} max {max:.2} ms"));
    let rendered = std::fs::read_dir(&cache)
        .map(|d| d.flatten().map(|f| std::fs::read_dir(f.path()).map_or(0, |e| e.count())).sum::<usize>())
        .unwrap_or(0);
    check.ok("every embed scrolled past has a cached preview", rendered >= 50, format!("{rendered} pictures"));
    let _ = note;
    // Warm: close and open again; pictures come from the cache.
    run.act(cx, |ws, window, cx| ws.close(&pane, window, cx));
    run.frames(200, cx).await;
    let opened = Instant::now();
    let Some(pane) = run.open(cx, "Gallery.md") else { return };
    let ready = run
        .until(10_000, cx, |run, cx| {
            let (count, shown, _) = embed_state(run, cx, &pane);
            count >= 1 && shown == count
        })
        .await;
    let warm = opened.elapsed();
    check.ok("a warm cache shows the previews at once", ready && warm < Duration::from_millis(1500), format!("{warm:?}"));
    log::info!("drawing measure: gallery open to visible previews, warm cache: {:.0} ms", warm.as_secs_f64() * 1000.);
    // A click on a preview opens its drawing.
    let (_, _, targets) = embed_state(run, cx, &pane);
    if let Some(target) = targets.first() {
        let at = target.center();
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
        run.frames(600, cx).await;
    }
    let active = run.act(cx, |ws, _, _| ws.active_pane()).flatten();
    let kind = active
        .as_deref()
        .and_then(|p| run.act(cx, |ws, _, _| ws.note_view(p)).flatten())
        .and_then(|note| cx.update(|cx| note.read(cx).applet_kind()));
    check.ok("clicking a preview opens the drawing", kind == Some("drawing"), format!("{kind:?}"));
    run.shot("opened-from-embed", cx).await;
}

fn percentiles(values: &mut [f64]) -> (f64, f64, f64) {
    if values.is_empty() {
        return (0., 0., 0.);
    }
    values.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let at = |q: f64| values[((values.len() - 1) as f64 * q).round() as usize];
    (at(0.5), at(0.95), values[values.len() - 1])
}

/// Logs a gesture's frames; returns the frame work (p50, p95, max).
fn report(name: &str, frames: &[Frame]) -> (f64, f64, f64) {
    let ms = |d: Duration| d.as_secs_f64() * 1000.;
    let mut intervals: Vec<f64> = frames.windows(2).map(|w| ms(w[1].at - w[0].at)).collect();
    let long = intervals.iter().filter(|i| **i > 17.).count();
    let interval = percentiles(&mut intervals);
    let mut work: Vec<f64> = frames.iter().map(|f| ms(f.work)).collect();
    let work = percentiles(&mut work);
    log::info!(
        "drawing measure {name}: frame work p50 {:.2} p95 {:.2} max {:.2} ms; interval p50 {:.2} p95 {:.2} max {:.2} ms; {long} intervals over 17 ms",
        work.0,
        work.1,
        work.2,
        interval.0,
        interval.1,
        interval.2
    );
    work
}

/// A simulated 120 Hz display (README, Pane workspace, `perf`).
async fn driven(run: &Run, ticks: usize, cx: &mut AsyncApp, mut event: impl FnMut(usize, &Run, &mut AsyncApp)) -> Vec<Frame> {
    let period = Duration::from_micros(8333);
    let mut frames = Vec::with_capacity(ticks);
    let mut next = Instant::now();
    for tick in 0..ticks {
        let now = Instant::now();
        if next > now {
            cx.background_executor().timer(next - now).await;
        }
        let at = Instant::now();
        next = at + period;
        event(tick, run, cx);
        run.draw();
        frames.push(Frame { at, work: at.elapsed() });
    }
    frames
}

/// The malloc heap in use and the physical footprint, MB.
fn memory() -> (f64, f64) {
    #[repr(C)]
    #[derive(Default)]
    struct MallocStatistics {
        blocks_in_use: u32,
        size_in_use: usize,
        max_size_in_use: usize,
        size_allocated: usize,
    }
    unsafe extern "C" {
        fn malloc_zone_statistics(zone: *mut std::ffi::c_void, stats: *mut MallocStatistics);
    }
    let mut stats = MallocStatistics::default();
    // SAFETY: a null zone asks for all zones' totals into our struct.
    unsafe { malloc_zone_statistics(std::ptr::null_mut(), &mut stats) };
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    // SAFETY: our own pid and a correctly sized buffer.
    let ok = unsafe { libc::proc_pid_rusage(std::process::id() as i32, libc::RUSAGE_INFO_V4, &mut info as *mut _ as *mut _) } == 0;
    (stats.size_in_use as f64 / 1048576., if ok { info.ri_phys_footprint as f64 / 1048576. } else { 0. })
}

async fn perf(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let (heap0, foot0) = memory();
    let opened = Instant::now();
    let Some(pane) = run.open(cx, "Big.md") else {
        check.ok("open Big.md", false, "no pane");
        return;
    };
    let Some(view) = run.view(cx, &pane) else {
        check.ok("Big.md opens on the canvas", false, "no view");
        return;
    };
    let board = Board::new(view, cx).expect("board");
    log::info!("drawing measure: Big.md (5,000 strokes) open to first frame {:.0} ms", opened.elapsed().as_secs_f64() * 1000.);
    check.ok("5,000 shapes load", board.shapes(cx).len() == 5000, board.shapes(cx).len());
    // Fit everything, then let the tiles render.
    board.edit(run, cx, |c, _, cx| {
        c.editor.zoom_to_fit(true);
        c.after(cx);
    });
    let settled = Instant::now();
    let ready = run.until(15_000, cx, |_, cx| board.read(cx, |c| c.tiles_ready())).await;
    log::info!(
        "drawing measure: every tile of the fitted view (5,000 strokes) rendered in {:.0} ms ({ready})",
        settled.elapsed().as_secs_f64() * 1000.
    );
    run.frames(300, cx).await;
    run.shot("big", cx).await;
    let (heap1, foot1) = memory();
    log::info!(
        "drawing measure: memory with Big.md open: heap {:.0} MB (+{:.0}), footprint {:.0} MB (+{:.0})",
        heap1,
        heap1 - heap0,
        foot1,
        foot1 - foot0
    );
    let size = board.read(cx, |c| c.bounds.size);
    let center = board.at(cx, f64::from(size.width) / 2.0, f64::from(size.height) / 2.0);
    log::info!("drawing measure: canvas {:.0} × {:.0} points", f64::from(size.width), f64::from(size.height));
    // Pan: trackpad deltas, 2 seconds.
    board.edit(run, cx, |c, _, _| c.paint_times.clear());
    let frames = driven(run, 240, cx, |tick, run, cx| {
        let dx = if (tick / 60) % 2 == 0 { -12. } else { 12. };
        let event = PlatformInput::ScrollWheel(ScrollWheelEvent {
            position: center,
            delta: ScrollDelta::Pixels(point(px(dx), px(dx * 0.5))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        });
        let _ = run.window.update(cx, |_, window, cx| window.dispatch_event(event, cx));
    })
    .await;
    let (_, pan95, _) = report("pan 5,000 strokes", &frames);
    let mut paints: Vec<f64> = board.edit(run, cx, |c, _, _| c.paint_times.drain(..).map(f64::from).collect());
    let paint = percentiles(&mut paints);
    log::info!(
        "drawing measure: canvas paint while panning p50 {:.2} p95 {:.2} max {:.2} ms ({} paints)",
        paint.0,
        paint.1,
        paint.2,
        paints.len()
    );
    check.ok("panning 5,000 shapes stays within a 120 Hz frame", pan95 < 8.33, format!("p95 {pan95:.2} ms"));
    // Zoom: pinches in and out about the centre.
    let frames = driven(run, 240, cx, |tick, run, cx| {
        let delta = if (tick / 60) % 2 == 0 { 0.02 } else { -0.02 };
        let event = PlatformInput::Pinch(PinchEvent { position: center, delta, modifiers: Modifiers::default(), phase: TouchPhase::Moved });
        let _ = run.window.update(cx, |_, window, cx| window.dispatch_event(event, cx));
    })
    .await;
    let (_, zoom95, _) = report("zoom 5,000 strokes", &frames);
    let mut paints: Vec<f64> = board.edit(run, cx, |c, _, _| c.paint_times.drain(..).map(f64::from).collect());
    let paint = percentiles(&mut paints);
    log::info!(
        "drawing measure: canvas paint while zooming p50 {:.2} p95 {:.2} max {:.2} ms ({} paints)",
        paint.0,
        paint.1,
        paint.2,
        paints.len()
    );
    check.ok("zooming 5,000 shapes stays within a 120 Hz frame", zoom95 < 8.33, format!("p95 {zoom95:.2} ms"));
    run.frames(1500, cx).await;
    // Ink latency: from the pointer move to the frame showing it, drawing over the 5,000.
    board.key(run, cx, "d");
    let from = board.at(cx, 40.0, f64::from(size.height) / 2.0);
    board.press(run, cx, from, Modifiers::default(), 1);
    let mut latencies = Vec::new();
    for i in 1..=120 {
        let at = point(from.x + px(i as f32 * 3.5), from.y + px((i as f32 / 6.).sin() * 40.));
        let started = Instant::now();
        let event = PlatformInput::MouseMove(MouseMoveEvent {
            position: at,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        });
        let _ = run.window.update(cx, |_, window, cx| window.dispatch_event(event, cx));
        run.draw();
        latencies.push(started.elapsed().as_secs_f64() * 1000.);
        run.wait(8, cx).await;
    }
    board.release(run, cx, point(from.x + px(420.), from.y), Modifiers::default(), 1);
    log::info!(
        "drawing measure: the stroke over 5,000 has {} points",
        board
            .shapes(cx)
            .iter()
            .filter(|s| s.id.len() > 8)
            .map(|s| if let ShapeKind::Draw { points, .. } = &s.kind { points.len() / 3 } else { 0 })
            .sum::<usize>()
    );
    let ink = percentiles(&mut latencies);
    log::info!("drawing measure: ink, pointer move to drawn frame p50 {:.2} p95 {:.2} max {:.2} ms", ink.0, ink.1, ink.2);
    check.ok("ink reaches the screen within a frame", ink.1 < 8.33, format!("p95 {:.2} ms", ink.1));
    run.shot("big-ink", cx).await;
    // Note-open time with 50 embeds, cold and warm.
    embeds(run, check, cx).await;
}
