//! The Code applet's off-screen check (`NOTOLIBRA_CAPTURE=<dir/native.png>
//! NOTOLIBRA_CODE_TEST=1`), in a hidden window over a scratch vault
//! (`/tmp/notolibra-code-test-<pid>/Vault`), with copies and system opens
//! going to a log (`service::TEST_LOG`) instead of the clipboard, Finder and
//! other apps. Nothing real is opened or written; the language servers it
//! starts are stopped at the end, and their processes checked gone.
//!
//! It opens the start page from a new tab's launcher, creates a file from
//! its template, opens files from Files and from a note's link, checks the
//! colours, types through real key events (pairs, indentation, Enter after
//! `:`), undoes, finds and replaces, comments, adds cursors, follows the
//! disk (a clean reload, merges with unsaved edits, overlapping edits, an
//! unreadable file's banner), checks manual saving (⌘S) and
//! CRLF, the `openCodeInApplet` switch, Settings → Code, and, when the
//! servers are installed, Pyright's and clangd's problems, hover,
//! completion and go to definition (skipped with a note otherwise). It
//! measures typing and scrolling, and with `NOTOLIBRA_CODE_TEST=perf` a 5 MB
//! file. Pictures go beside the capture path (`native-code-<state>.png`,
//! the pane alone) for `archive/electron/scripts/native-editor/capture-electron-code.mjs`'s.

use crate::capture::mac;
use crate::code::{CodeEditor, CodePane, Command, service};
use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[path = "check_notebook_keys.rs"]
mod notebook_keys;

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-code-test-{}", std::process::id()))
}

const TWO_SUM: &str = "import os\n\n\ndef two_sum(nums: list[int], target: int) -> list[int]:\n    \"\"\"Return the indices of the two numbers that add up to target.\"\"\"\n    seen: dict[int, int] = {}\n    for i, n in enumerate(nums):\n        # The number that completes the pair.\n        if target - n in seen:\n            return [seen[target - n], i]\n        seen[n] = i\n    return []\n\n\nprint(two_sum([2, 7, 11, 15], 9))\n";
const TYPES: &str = "import os\n\n\ndef greet(name: str) -> str:\n    return \"Hello, \" + name\n\n\ncount: int = greet(\"x\")\nos.pa\n";
const MAIN_C: &str = "#include <stdio.h>\n\nint add(int a, int b) { return a + b; }\n\nint main(void) {\n    int x = undefined_name;\n    printf(\"%d\\n\", add(x, 1));\n    return 0;\n}\n";
const APP_TS: &str = "interface Point {\n  x: number;\n  y: number;\n}\n\nexport function distance(a: Point, b: Point): number {\n  // Pythagoras.\n  return Math.hypot(a.x - b.x, a.y - b.y);\n}\n\nconst origin: Point = { x: 0, y: 0 };\nconsole.log(distance(origin, { x: 3, y: 4 }), `done`);\n";
const LIB_RS: &str = "/// A point.\n#[derive(Debug, Clone, Copy)]\npub struct Point {\n    pub x: f64,\n    pub y: f64,\n}\n\nimpl Point {\n    pub fn distance(self, other: Point) -> f64 {\n        ((self.x - other.x).powi(2) + (self.y - other.y).powi(2)).sqrt()\n    }\n}\n\nfn main() {\n    let p = Point { x: 3.0, y: 4.0 };\n    println!(\"{}\", p.distance(Point { x: 0.0, y: 0.0 }));\n}\n";
const MAIN_GO: &str = "package main\n\nimport \"fmt\"\n\n// Greet says hello.\nfunc Greet(name string) string {\n\treturn \"Hello, \" + name\n}\n\nfunc main() {\n\tfmt.Println(Greet(\"world\"), len(\"x\"))\n}\n";
const FEATURES: &str = "class Shape:\n    def area(self):\n        return 0\n\n    def name(self):\n        if True:\n            return \"shape\"\n        return \"x\"\n\n\ndef helper(value):\n    return value\n\n\nLONG = \"alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau upsilon phi chi psi omega alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau upsilon phi chi psi omega\"\n";
const NOTE: &str = "# Interview prep\n\nToday: [[two_sum.py]] and [the C one](Code/main.c).\n";

const DOCS_PY: &str = include_str!("../../../../../../docs/research/hover-samples/samples/sample.py");
const DOCS_TS: &str = include_str!("../../../../../../docs/research/hover-samples/samples/sample.ts");
const DOCS_GO: &str = include_str!("../../../../../../docs/research/hover-samples/samples/sample.go");
const DOCS_C: &str = include_str!("../../../../../../docs/research/hover-samples/samples/sample.c");

/// A docstring in PyTorch's conventions: reST math blocks, inline `:math:`,
/// a named link and its target.
const MATHS_PY: &str = "def normal(n):\n    r\"\"\"Draw samples, PyTorch style.\n\n    .. math::\n        \\text{out}_{i} \\sim \\mathcal{N}(0, \\frac{1}{2})\n\n    Each :math:`\\text{out}_i` is drawn on its own; see the `normal distribution`_.\n\n    .. _normal distribution: https://en.wikipedia.org/wiki/Normal_distribution\n    \"\"\"\n    return n\n\n\nnormal(3)\n";

/// Writes the check's vault and returns it.
pub fn scratch_vault() -> PathBuf {
    let vault = scratch_dir().join("Vault");
    let _ = std::fs::remove_dir_all(&vault);
    let write = |name: &str, text: &str| {
        let path = vault.join(name);
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        let _ = std::fs::write(path, text);
    };
    write("Code/two_sum.py", TWO_SUM);
    write("Code/types.py", TYPES);
    write("Code/main.c", MAIN_C);
    write("Code/app.ts", APP_TS);
    write("Code/lib.rs", LIB_RS);
    write("Code/main.go", MAIN_GO);
    write("Code/crlf.py", "a = 1\r\nb = 2\r\n");
    write("Code/features.py", FEATURES);
    write("Code/run.sh", "#!/usr/bin/env bash\necho hi\n");
    write("Scripts/data.json", "{\"name\": \"x\", \"items\": [1, 2, true, null]}\n");
    write("Projects/web/src/app.ts", "export const app = 1;\n");
    write("Projects/web/src/util.ts", "export const util = 2;\n");
    write("Projects/web/node_modules/left-pad/index.js", "module.exports = 1;\n");
    write("Interview prep.md", NOTE);
    write("Notebooks/demo.ipynb", DEMO_NOTEBOOK);
    write("Docs/sample.py", DOCS_PY);
    write("Docs/sample.ts", DOCS_TS);
    write("Docs/go/sample.go", DOCS_GO);
    write("Docs/go/go.mod", "module sample\n\ngo 1.21\n");
    write("Docs/sample.c", DOCS_C);
    write("Docs/maths.py", MATHS_PY);
    write("Docs/typing.py", "import torch\n\nt = torch.tensor(3)\nt.dtype\n\nones = torch.ones(27, 1)\nones\n");
    write("Docs/bottom.py", &format!("import os\n{}\n", "value = 1\n".repeat(70)));
    if std::env::var("NOTOLIBRA_CODE_TEST").as_deref() == Ok("perf") {
        let unit =
            "def greet(name: str) -> str:\n    \"\"\"Say hello.\"\"\"\n    # A comment.\n    return f\"Hello, {name}!\" + str(42)\n\n";
        write("Code/large.py", &unit.repeat(5_000_000 / unit.len()));
    }
    vault
}

/// Real key events, with US keyboard key codes.
pub fn key_code(ch: char) -> Option<(u16, bool)> {
    let lower = ch.to_ascii_lowercase();
    let letter = match lower {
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
        _ => u16::MAX,
    };
    if letter != u16::MAX {
        return Some((letter, ch.is_ascii_uppercase()));
    }
    Some(match ch {
        '1' => (18, false),
        '2' => (19, false),
        '3' => (20, false),
        '4' => (21, false),
        '5' => (23, false),
        '6' => (22, false),
        '7' => (26, false),
        '8' => (28, false),
        '9' => (25, false),
        '0' => (29, false),
        '=' => (24, false),
        '-' => (27, false),
        ']' => (30, false),
        '[' => (33, false),
        '\'' => (39, false),
        ';' => (41, false),
        '\\' => (42, false),
        ',' => (43, false),
        '/' => (44, false),
        '.' => (47, false),
        '`' => (50, false),
        ' ' => (49, false),
        '!' => (18, true),
        '@' => (19, true),
        '#' => (20, true),
        '$' => (21, true),
        '%' => (23, true),
        '^' => (22, true),
        '&' => (26, true),
        '*' => (28, true),
        '(' => (25, true),
        ')' => (29, true),
        '_' => (27, true),
        '+' => (24, true),
        '{' => (33, true),
        '}' => (30, true),
        '|' => (42, true),
        ':' => (41, true),
        '"' => (39, true),
        '<' => (43, true),
        '>' => (47, true),
        '?' => (44, true),
        '~' => (50, true),
        _ => return None,
    })
}

pub const CMD: usize = 1 << 20;
pub const SHIFT: usize = 1 << 17;
pub const ALT: usize = 1 << 19;
pub const CTRL: usize = 1 << 18;

/// What both applets' checks share: the hidden window, keys, pictures and
/// the PASS/FAIL tally.
pub struct Driver {
    pub tag: &'static str,
    pub workspace: Entity<PaneWorkspace>,
    pub window: AnyWindowHandle,
    ns: usize,
    pub dir: PathBuf,
    pub passed: usize,
    pub failed: Vec<String>,
}

impl Driver {
    pub fn new(
        tag: &'static str,
        workspace: Entity<PaneWorkspace>,
        window: AnyWindowHandle,
        path: &Path,
        cx: &mut AsyncApp,
    ) -> Option<Driver> {
        let ns = window.update(cx, |_, window, _| mac::ns_window(window).map(|p| p as usize)).ok().flatten()?;
        let _ = window.update(cx, |_, window, _| window.resize(size(px(1400.), px(900.))));
        mac::set_content_size(ns as *mut _, 1400., 900.);
        let dir = path.parent().map(Path::to_owned).unwrap_or_else(std::env::temp_dir);
        let _ = std::fs::create_dir_all(&dir);
        Some(Driver { tag, workspace, window, ns, dir, passed: 0, failed: Vec::new() })
    }

    pub fn ok(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        if ok {
            self.passed += 1;
            log::info!("{}: PASS {name}", self.tag);
        } else {
            log::error!("{}: FAIL {name}: {detail}", self.tag);
            self.failed.push(name.to_owned());
        }
    }

    pub fn skip(&self, name: &str, why: impl std::fmt::Display) {
        log::warn!("{}: SKIP {name}: {why}", self.tag);
    }

    pub fn ns(&self) -> *mut objc2::runtime::AnyObject {
        self.ns as *mut _
    }

    pub fn draw(&self) {
        mac::draw_frame(self.ns());
    }

    pub async fn wait(&self, ms: u64, cx: &AsyncApp) {
        cx.background_executor().timer(Duration::from_millis(ms)).await;
    }

    /// Draws frames until `done` holds or `ms` pass; how long it took.
    pub async fn until(&self, ms: u64, cx: &mut AsyncApp, mut done: impl FnMut(&mut AsyncApp) -> bool) -> Option<Duration> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            if done(cx) {
                return Some(start.elapsed());
            }
            self.draw();
            self.wait(10, cx).await;
        }
        done(cx).then(|| start.elapsed())
    }

    pub async fn frames(&self, ms: u64, cx: &mut AsyncApp) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            self.draw();
            self.wait(16, cx).await;
        }
    }

    pub fn key(&self, code: u16, chars: &str, modifiers: usize) {
        mac::post_key_with(self.ns(), code, chars, modifiers);
        self.draw();
    }

    /// Types text through real key events; `\n` is Return.
    pub fn type_text(&self, text: &str) {
        for ch in text.chars() {
            if ch == '\n' {
                self.key(36, "\r", 0);
                continue;
            }
            let Some((code, shift)) = key_code(ch) else { continue };
            self.key(code, &ch.to_string(), if shift { SHIFT } else { 0 });
        }
    }

    pub fn act<R>(
        &self,
        cx: &mut AsyncApp,
        f: impl FnOnce(&mut PaneWorkspace, &mut Window, &mut Context<PaneWorkspace>) -> R,
    ) -> Option<R> {
        let workspace = self.workspace.clone();
        self.window.update(cx, |_, window, cx| workspace.update(cx, |ws, cx| f(ws, window, cx))).ok()
    }

    pub fn read<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&PaneWorkspace, &App) -> R) -> R {
        cx.update(|cx| f(self.workspace.read(cx), cx))
    }

    pub fn with_window<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut Window, &mut App) -> R) -> Option<R> {
        self.window.update(cx, |_, window, cx| f(window, cx)).ok()
    }

    /// The active pane: id, kind and resource.
    pub fn active(&self, cx: &mut AsyncApp) -> (String, String, Option<String>) {
        self.read(cx, |ws, _| {
            let id = ws.active_pane().unwrap_or_default();
            let pane = ws.pane(&id);
            (id.clone(), pane.map(|p| p.kind.clone()).unwrap_or_default(), pane.and_then(|p| p.resource.clone()))
        })
    }

    /// A picture of the window, and of `bounds` alone (`<tag>-<name>.png`
    /// beside the window's `<tag>-window-<name>.png`).
    pub async fn shot(&self, name: &str, bounds: Option<Bounds<Pixels>>, cx: &mut AsyncApp) {
        // The window server's picture trails the last frame: settle first.
        for _ in 0..3 {
            self.draw();
            self.wait(120, cx).await;
        }
        self.draw();
        let window_file = self.dir.join(format!("native-{}-window-{name}.png", self.tag));
        #[cfg(feature = "scene-capture")]
        let image: anyhow::Result<image::RgbaImage> =
            self.window.update(cx, |_, window, _| window.render_to_image()).map_err(anyhow::Error::from).and_then(|r| r);
        #[cfg(not(feature = "scene-capture"))]
        let image: anyhow::Result<image::RgbaImage> = {
            let _ = cx;
            mac::save_window_png(self.ns(), &window_file).and_then(|_| Ok(image::open(&window_file)?.to_rgba8()))
        };
        match image {
            Ok(image) => {
                let _ = image.save(&window_file);
                if let Some(bounds) = bounds {
                    // The window may have been resized: scale by its width now.
                    let width = self.window.update(cx, |_, window, _| f32::from(window.viewport_size().width)).unwrap_or(1400.);
                    let scale = image.width() as f32 / width;
                    let (x, y) = ((f32::from(bounds.left()) * scale) as u32, (f32::from(bounds.top()) * scale) as u32);
                    let (w, h) = ((f32::from(bounds.size.width) * scale) as u32, (f32::from(bounds.size.height) * scale) as u32);
                    let (w, h) = (w.min(image.width().saturating_sub(x)), h.min(image.height().saturating_sub(y)));
                    let crop = image::imageops::crop_imm(&image, x, y, w, h).to_image();
                    let file = self.dir.join(format!("native-{}-{name}.png", self.tag));
                    match crop.save(&file) {
                        Ok(()) => log::info!("{}: saved {}", self.tag, file.display()),
                        Err(error) => log::error!("{}: cannot save {}: {error}", self.tag, file.display()),
                    }
                }
            }
            Err(error) => log::error!("{}: cannot save {}: {error:#}", self.tag, window_file.display()),
        }
    }

    /// The totals, with the corner guard's faults as one more check
    /// (`capture::move_offscreen`; docs/design-system.md, Corners and shadows).
    pub fn summary(&self) {
        let (mut passed, mut failed) = (self.passed, self.failed.clone());
        let name = "no fill past a rounded corner and no cut shadow (corner guard)";
        let faults = corner_faults();
        if faults.is_empty() {
            passed += 1;
            log::info!("{}: PASS {name}", self.tag);
        } else {
            log::error!("{}: FAIL {name}: {}", self.tag, faults.join(" | "));
            failed.push(name.to_owned());
        }
        // The floating guard: surfaces over the window without the floating
        // material (docs/design-system.md, Verification).
        let name = "every surface over the window has the floating material (floating guard)";
        let faults = gpui_kit::floating_faults();
        if faults.is_empty() {
            passed += 1;
            log::info!("{}: PASS {name}", self.tag);
        } else {
            log::error!("{}: FAIL {name}: {}", self.tag, faults.join(" | "));
            failed.push(name.to_owned());
        }
        log::info!("{}: {} passed, {} failed {:?}", self.tag, passed, failed.len(), failed);
    }
}

fn percentile(samples: &[f64], p: f64) -> f64 {
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    if sorted.is_empty() {
        return 0.;
    }
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

pub fn stats(samples: &[f64]) -> String {
    format!(
        "p50 {:.2} / p95 {:.2} / max {:.2} ms ({} samples)",
        percentile(samples, 0.5),
        percentile(samples, 0.95),
        percentile(samples, 1.),
        samples.len()
    )
}

struct Run {
    d: Driver,
    vault: PathBuf,
}

impl Run {
    fn code(&self, cx: &mut AsyncApp) -> Option<Entity<CodePane>> {
        self.d.read(cx, |ws, _| ws.active_pane().and_then(|id| ws.code(&id)))
    }

    /// Whether the active editor has focus, and whether its suggestions show.
    fn editor_focus_for_test(&self, window: &mut Window, cx: &mut App) -> Option<(bool, bool)> {
        let ws = self.d.workspace.read(cx);
        let id = ws.active_pane()?;
        let editor = ws.code(&id)?.read(cx).editor()?;
        let e = editor.read(cx);
        Some((e.focus_handle.is_focused(window), e.completion.visible()))
    }

    fn editor(&self, cx: &mut AsyncApp) -> Option<Entity<CodeEditor>> {
        let code = self.code(cx)?;
        cx.update(|cx| code.read(cx).editor())
    }

    fn on_editor<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut CodeEditor, &mut Window, &mut Context<CodeEditor>) -> R) -> Option<R> {
        let editor = self.editor(cx)?;
        self.d.window.update(cx, |_, window, cx| editor.update(cx, |editor, cx| f(editor, window, cx))).ok()
    }

    fn text(&self, cx: &mut AsyncApp) -> String {
        self.editor(cx).map(|e| cx.update(|cx| e.read(cx).text_for_test())).unwrap_or_default()
    }

    /// ⌘S in the focused editor.
    fn save(&self) {
        self.d.key(1, "s", CMD);
    }

    fn disk(&self, name: &str) -> String {
        std::fs::read_to_string(self.vault.join(name)).unwrap_or_default()
    }

    fn pane_bounds(&self, cx: &mut AsyncApp) -> Option<Bounds<Pixels>> {
        let code = self.code(cx)?;
        Some(cx.update(|cx| code.read(cx).bounds.get()))
    }

    async fn open(&self, name: &str, cx: &mut AsyncApp) -> bool {
        let path = self.vault.join(name);
        self.d.act(cx, |ws, window, cx| ws.open_file(&path, true, window, cx));
        let name = name.to_owned();
        self.d
            .until(3000, cx, |cx| {
                self.code(cx)
                    .is_some_and(|code| cx.update(|cx| code.read(cx).path() == Some(name.as_str()) && code.read(cx).editor().is_some()))
            })
            .await
            .is_some()
    }

    /// Focuses the editor and puts the cursor at `offset`.
    fn caret(&self, offset: usize, cx: &mut AsyncApp) {
        self.on_editor(cx, |editor, window, cx| {
            window.focus(&editor.focus_handle(cx), cx);
            editor.set_selection_for_test(offset, offset, cx);
        });
        self.d.draw();
    }

    async fn shot(&self, name: &str, cx: &mut AsyncApp) {
        let bounds = self.pane_bounds(cx);
        self.d.shot(name, bounds, cx).await;
    }
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(d) = Driver::new("code", workspace, window, path, cx) else {
        log::error!("code: no window");
        return;
    };
    *service::TEST_LOG.lock().unwrap() = Some(Vec::new());
    let vault = d.read(cx, |ws, _| ws.vault().to_owned());
    let mut run = Run { d, vault };
    run.d.frames(500, cx).await;
    let step = std::env::var("NOTOLIBRA_CODE_TEST").unwrap_or_default();
    if step == "docs" || step == "typing" {
        if step == "docs" {
            hover_docs(&mut run, cx).await;
        }
        typing_feedback(&mut run, cx).await;
        cx.update(service::dispose);
        run.d.summary();
        *service::TEST_LOG.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(scratch_dir());
        return;
    }
    if step == "notebook-first" {
        notebook_first_runs(&mut run, cx).await;
        run.d.summary();
        *service::TEST_LOG.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(scratch_dir());
        return;
    }
    if step == "notebook-keys" {
        notebook_keys::notebook_keys(&mut run, cx).await;
        run.d.summary();
        *service::TEST_LOG.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(scratch_dir());
        return;
    }
    if step == "notebook" {
        notebooks(&mut run, cx).await;
        run.d.summary();
        *service::TEST_LOG.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(scratch_dir());
        return;
    }
    start_page(&mut run, cx).await;
    editing(&mut run, cx).await;
    find_and_lines(&mut run, cx).await;
    editor_features(&mut run, cx).await;
    disk(&mut run, cx).await;
    links_and_settings(&mut run, cx).await;
    languages(&mut run, cx).await;
    latency(&mut run, cx).await;
    shots(&mut run, cx).await;
    notebooks(&mut run, cx).await;
    if step == "perf" {
        large_file(&mut run, cx).await;
    }
    // Every server this run started is stopped, and gone.
    let pids = cx.update(service::server_pids);
    cx.update(service::dispose);
    run.d.wait(300, cx).await;
    let alive: Vec<i32> = pids.iter().copied().filter(|pid| unsafe { libc::kill(*pid, 0) } == 0).collect();
    run.d.ok("the language servers it started are gone", alive.is_empty(), format!("{alive:?} of {pids:?}"));
    run.d.summary();
    *service::TEST_LOG.lock().unwrap() = None;
    let _ = std::fs::remove_dir_all(scratch_dir());
}

/// The start page from a new tab's launcher; a file from its template.
async fn start_page(run: &mut Run, cx: &mut AsyncApp) {
    run.d.act(cx, |ws, window, cx| {
        ws.open_launcher_tab(None, window, cx);
    });
    run.d.frames(200, cx).await;
    run.d.type_text("code");
    run.d.frames(100, cx).await;
    run.d.key(36, "\r", 0);
    let shown =
        run.d.until(3000, cx, |cx| run.code(cx).is_some_and(|code| cx.update(|cx| code.read(cx).start().is_some()))).await.is_some();
    let (_, kind, resource) = run.d.active(cx);
    run.d.ok(
        "the launcher's Code applet opens the start page in its tab",
        shown && kind == "code" && resource.is_none(),
        format!("{kind} {resource:?}"),
    );
    let start = run.code(cx).and_then(|code| cx.update(|cx| code.read(cx).start()));
    let listed =
        run.d.until(3000, cx, |cx| start.as_ref().is_some_and(|s| cx.update(|cx| s.read(cx).files_for_test().len() >= 7))).await.is_some();
    let files = start.as_ref().map(|s| cx.update(|cx| s.read(cx).files_for_test().to_vec())).unwrap_or_default();
    run.d.ok(
        "the start page lists the vault's code files",
        listed
            && files.contains(&"Code/two_sum.py".to_owned())
            && files.contains(&"Scripts/data.json".to_owned())
            && !files.iter().any(|f| f.ends_with(".md")),
        format!("{files:?}"),
    );
    let shown = start.as_ref().map(|s| cx.update(|cx| s.read(cx).shown_for_test())).unwrap_or_default();
    run.d.ok(
        "the home page hides JSON and build output",
        shown.contains(&"Projects/web/src/app.ts".to_owned()) && !shown.iter().any(|f| f.ends_with(".json") || f.contains("node_modules")),
        format!("{shown:?}"),
    );
    run.d.frames(300, cx).await;
    run.shot("start", cx).await;
    // A new file in the Code folder, with a subfolder, from Java's template.
    if let Some(start) = &start {
        run.d.with_window(cx, |window, cx| {
            start.update(cx, |s, cx| {
                s.set_for_test("Interview Prep/Solution", Some("java"), window, cx);
                s.create(cx);
            })
        });
    }
    let created = run.vault.join("Code/Interview Prep/Solution.java");
    let opened = run
        .d
        .until(3000, cx, |cx| {
            run.code(cx).is_some_and(|code| cx.update(|cx| code.read(cx).path() == Some("Code/Interview Prep/Solution.java")))
        })
        .await
        .is_some();
    let template = std::fs::read_to_string(&created).unwrap_or_default();
    run.d.ok(
        "Create writes the file from its template in the Code folder",
        template == "class Main {\n    public static void main(String[] args) {\n        \n    }\n}\n",
        format!("{template:?}"),
    );
    run.d.frames(200, cx).await;
    let position = run.editor(cx).map(|e| cx.update(|cx| e.read(cx).position()));
    run.d.ok(
        "the new file opens in the start page's tab at the template's cursor",
        opened && position == Some((3, 9, 0)),
        format!("{opened} {position:?}"),
    );
    // An existing file is never replaced.
    let _ = run.d.act(cx, |ws, window, cx| ws.open_code_start(None, window, cx));
    run.d.frames(200, cx).await;
    let start = run.code(cx).and_then(|code| cx.update(|cx| code.read(cx).start()));
    if let Some(start) = &start {
        run.d.with_window(cx, |window, cx| {
            start.update(cx, |s, cx| {
                s.set_for_test("Interview Prep/Solution", Some("java"), window, cx);
                s.create(cx);
            })
        });
    }
    let error = start.as_ref().and_then(|s| cx.update(|cx| s.read(cx).error_for_test().map(str::to_owned)));
    run.d.ok("an existing file is never replaced", error.as_deref().is_some_and(|e| e.contains("already exists")), format!("{error:?}"));
    // Any extension: the name's own wins over the menu's language. (Joining
    // the start page goes through Recent, which checks don't write.)
    if let Some(start) = &start {
        run.d.with_window(cx, |window, cx| {
            start.update(cx, |s, cx| {
                s.set_for_test("Tools/settings.toml", Some("java"), window, cx);
                s.create(cx);
            })
        });
    }
    let opened = run
        .d
        .until(3000, cx, |cx| run.code(cx).is_some_and(|code| cx.update(|cx| code.read(cx).path() == Some("Code/Tools/settings.toml"))))
        .await
        .is_some();
    let content = std::fs::read_to_string(run.vault.join("Code/Tools/settings.toml")).ok();
    run.d.ok(
        "a name with any extension creates that file, empty, and opens it",
        opened && content.as_deref() == Some("\n"),
        format!("{opened} {content:?}"),
    );
    // Code home from the file's tab: the tab turns back into Code home, at
    // the file's folder.
    run.open("Code/Interview Prep/Solution.java", cx).await;
    if let Some(code) = run.code(cx) {
        run.d.with_window(cx, |_, cx| code.update(cx, |_, cx| cx.emit(crate::code::CodePaneEvent::OpenHome)));
    }
    let home = run
        .d
        .until(3000, cx, |cx| {
            run.code(cx)
                .and_then(|code| cx.update(|cx| code.read(cx).start()))
                .is_some_and(|s| cx.update(|cx| s.read(cx).view_for_test() == "Code/Interview Prep"))
        })
        .await
        .is_some();
    let (_, kind, resource) = run.d.active(cx);
    run.d.ok(
        "Code home turns the file's tab back into Code home, at the file's folder",
        home && kind == "code" && resource.is_none(),
        format!("{home} {kind} {resource:?}"),
    );
    // Recent folders and bookmarks.
    let start = run.code(cx).and_then(|code| cx.update(|cx| code.read(cx).start()));
    if let Some(start) = &start {
        run.d.with_window(cx, |window, cx| start.update(cx, |s, cx| s.go_for_test("Projects", window, cx)));
    }
    let recent = start.as_ref().map(|s| cx.update(|cx| s.read(cx).recent_folders_for_test())).unwrap_or_default();
    run.d.ok("a folder shown comes first in Recent folders", recent.first().map(String::as_str) == Some("Projects"), format!("{recent:?}"));
    let vault = run.vault.clone();
    cx.update(|_| {
        crate::code::start::toggle_bookmark(&vault, "Projects", true);
        crate::code::start::toggle_bookmark(&vault, "Code/two_sum.py", false);
    });
    let marks = crate::code::start::bookmarks(&vault);
    run.d.ok(
        "folders and files can be bookmarked",
        marks.len() == 2
            && crate::code::start::is_bookmarked(&vault, "Projects", true)
            && crate::code::start::is_bookmarked(&vault, "Code/two_sum.py", false),
        format!("{marks:?}"),
    );
    if let Some(start) = &start {
        run.d.with_window(cx, |_, cx| start.update(cx, |s, cx| s.show_rail_for_test(cx)));
    }
    run.d.frames(200, cx).await;
    run.shot("start-bookmarks", cx).await;
    cx.update(|_| crate::code::start::toggle_bookmark(&vault, "Projects", true));
    run.d.ok("a second click removes a bookmark", !crate::code::start::is_bookmarked(&vault, "Projects", true), "still set");
}

async fn editing(run: &mut Run, cx: &mut AsyncApp) {
    let opened = run.open("Code/two_sum.py", cx).await;
    run.d.ok("Files opens a Python file in a Code pane", opened && run.text(cx) == TWO_SUM, "not opened");
    // Colours: tree-sitter's captures in the theme's syntax colours.
    let editor = run.editor(cx);
    let coloured = run
        .d
        .until(3000, cx, |cx| {
            let Some(editor) = &editor else { return false };
            let tokens = run.d.window.update(cx, |_, _, cx| editor.update(cx, |e, cx| e.tokens_for_test(cx))).unwrap_or_default();
            let style = |text: &str| tokens.iter().find(|(t, _)| t == text).map(|(_, s)| *s);
            style("def") == Some(code_syntax::Style { color: code_syntax::Color::Keyword, italic: false })
                && style("# The number that completes the pair.")
                    == Some(code_syntax::Style { color: code_syntax::Color::Comment, italic: true })
                && style("two_sum").is_some_and(|s| s.color == code_syntax::Color::Function)
        })
        .await;
    run.d.ok("Python is coloured by tree-sitter, off the UI thread", coloured.is_some(), "no colours");
    if let Some(at) = coloured {
        log::info!("code: first colours {at:?} after opening");
    }
    run.d.frames(300, cx).await;
    run.shot("python", cx).await;

    // Typing through real keys at the end: a pair, Enter after `:`.
    let end = TWO_SUM.len();
    run.caret(end, cx);
    run.d.type_text("def check(x):\nreturn (x");
    run.d.frames(50, cx).await;
    let text = run.text(cx);
    run.d.ok(
        "Enter after a colon indents and a bracket closes itself",
        text.ends_with("def check(x):\n    return (x)"),
        format!("{:?}", &text[text.len().saturating_sub(40)..]),
    );
    run.d.type_text(")");
    let text = run.text(cx);
    run.d.ok(
        "typing the closer steps over it",
        text.ends_with("return (x)") && run.on_editor(cx, |e, _, _| e.primary().head) == Some(text.len()),
        format!("{:?}", &text[text.len().saturating_sub(20)..]),
    );
    // Backspace takes an empty pair; a quote pairs.
    run.d.type_text(" + [");
    run.d.key(51, "\u{7f}", 0);
    run.d.type_text(" + \"a");
    let text = run.text(cx);
    run.d.ok(
        "Backspace removes an empty pair and quotes pair",
        text.ends_with("return (x) +  + \"a\""),
        format!("{:?}", &text[text.len().saturating_sub(24)..]),
    );
    // Saving is manual, as in VS Code: edits wait for ⌘S.
    let unsaved = run.d.until(1500, cx, |cx| run.disk("Code/two_sum.py") == run.text(cx)).await.is_none();
    run.d.ok("edits don't save themselves", unsaved, "saved without ⌘S");
    run.save();
    let saved = run.d.until(3000, cx, |cx| run.disk("Code/two_sum.py") == run.text(cx)).await;
    run.d.ok("⌘S saves", saved.is_some(), "not saved");
    // Undo, as this pane's own history.
    for _ in 0..6 {
        run.d.key(6, "z", CMD);
    }
    run.d.frames(50, cx).await;
    let text = run.text(cx);
    run.d.ok(
        "⌘Z undoes the pane's edits",
        text.len() < TWO_SUM.len() + 30 && text.starts_with(TWO_SUM),
        format!("{:?}", &text[TWO_SUM.len().min(text.len())..]),
    );
    for _ in 0..20 {
        run.d.key(6, "z", CMD);
    }
    run.d.frames(50, cx).await;
    run.d.ok("undoing everything gives the file back", run.text(cx) == TWO_SUM, "differs");
    run.d.key(6, "z", CMD | SHIFT);
    run.d.ok("⇧⌘Z redoes", run.text(cx) != TWO_SUM, "nothing redone");
    for _ in 0..30 {
        run.d.key(6, "z", CMD);
    }
    run.save();
    let restored = run.d.until(3000, cx, |cx| run.disk("Code/two_sum.py") == TWO_SUM && run.text(cx) == TWO_SUM).await;
    run.d.ok("the undone file saves back to the original", restored.is_some(), "differs");
}

async fn find_and_lines(run: &mut Run, cx: &mut AsyncApp) {
    run.caret(0, cx);
    run.d.key(3, "f", CMD);
    run.d.frames(100, cx).await;
    let bar = run.on_editor(cx, |e, _, _| e.find_bar_for_test()).flatten();
    run.d.ok("⌘F opens the find bar", bar.is_some(), "no bar");
    if let Some(bar) = &bar {
        run.d.with_window(cx, |window, cx| bar.update(cx, |bar, cx| bar.set_find_for_test("seen", window, cx)));
    }
    run.d.frames(100, cx).await;
    let count = run.on_editor(cx, |e, _, _| e.find_count_for_test()).unwrap_or_default();
    run.d.ok("matches are counted and the nearest selected", count == "1 of 4", &count);
    run.d.key(99, "\u{F706}", 0);
    run.d.frames(50, cx).await;
    let count = run.on_editor(cx, |e, _, _| e.find_count_for_test()).unwrap_or_default();
    run.d.ok("F3 goes to the next match", count == "2 of 4", &count);
    run.d.frames(200, cx).await;
    run.shot("find", cx).await;
    if let Some(bar) = &bar {
        run.d.with_window(cx, |window, cx| bar.update(cx, |bar, cx| bar.set_replace_for_test("visited", window, cx)));
    }
    run.on_editor(cx, |e, window, cx| e.command_for_test(Command::Replace, window, cx));
    run.d.frames(50, cx).await;
    run.shot("replace", cx).await;
    run.d.key(36, "\r", CMD | ALT);
    run.d.frames(50, cx).await;
    let text = run.text(cx);
    run.d.ok(
        "Replace All replaces every match as one step",
        text.matches("visited").count() == 4 && !text.contains("seen"),
        format!("{}", text.matches("visited").count()),
    );
    run.on_editor(cx, |e, window, cx| e.command_for_test(Command::SingleCursor, window, cx));
    run.d.key(53, "\u{1b}", 0);
    run.d.frames(50, cx).await;
    let open = run.on_editor(cx, |e, _, _| e.find_bar_for_test().is_some()).unwrap_or(true);
    run.d.ok("Escape closes the find bar", !open, "still open");
    run.on_editor(cx, |e, window, cx| e.command_for_test(Command::Undo, window, cx));
    run.d.frames(30, cx).await;
    run.d.ok("one ⌘Z undoes Replace All", run.text(cx) == TWO_SUM, "differs");

    // ⌘/ comments the line; again uncomments.
    run.caret(0, cx);
    run.d.key(44, "/", CMD);
    let commented = run.text(cx).starts_with("# import os");
    run.d.key(44, "/", CMD);
    run.d.ok("⌘/ toggles a line comment", commented && run.text(cx) == TWO_SUM, "no comment");
    // ⌘D: the word, then its next occurrence; typing replaces both.
    let at = TWO_SUM.find("nums").unwrap() + 1;
    run.caret(at, cx);
    run.d.key(2, "d", CMD);
    run.d.key(2, "d", CMD);
    let cursors = run.on_editor(cx, |e, _, _| e.selections().len()).unwrap_or(0);
    run.d.type_text("values");
    let text = run.text(cx);
    run.d.ok(
        "⌘D adds the next occurrence and typing edits both",
        cursors == 2 && text.matches("values").count() == 2,
        format!("{cursors} cursors, {}", text.matches("values").count()),
    );
    run.d.key(53, "\u{1b}", 0);
    // ⌥↓ moves the line; ⌃⇧K deletes it (⇧⌘K is Open tabs; docs/keymaps.md).
    run.caret(0, cx);
    run.d.key(125, "\u{F701}", ALT);
    let moved = run.text(cx).starts_with("\nimport os");
    run.d.key(40, "k", CTRL | SHIFT);
    run.d.ok("⌥↓ moves a line and ⌃⇧K deletes it", moved && !run.text(cx).contains("import os"), "differs");
    for _ in 0..10 {
        run.d.key(6, "z", CMD);
    }
    run.d.frames(30, cx).await;
    run.d.ok("and they undo", run.text(cx) == TWO_SUM, "differs");
}

/// Folding, word wrap, whole-line copy and paste, joining, selecting every
/// occurrence and ⌘U, expanding the selection, Enter on a blank line, the
/// Python `else:` dedent, pasting at another indentation, ⌘⌫, go to line.
async fn editor_features(run: &mut Run, cx: &mut AsyncApp) {
    let opened = run.open("Code/features.py", cx).await;
    run.d.ok("features.py opens", opened && run.text(cx) == FEATURES, "not opened");
    let rows = |run: &Run, cx: &mut AsyncApp| run.on_editor(cx, |e, _, _| e.display_rows_for_test()).unwrap_or(0);
    let lines = FEATURES.lines().count() + 1;
    let at = |needle: &str| FEATURES.find(needle).unwrap();
    // Folding: the block around the cursor, then everything.
    run.caret(at("return 0"), cx);
    run.d.key(33, "[", CMD | ALT);
    run.d.frames(50, cx).await;
    let folded = rows(run, cx);
    let head = run.on_editor(cx, |e, _, _| e.primary().head).unwrap_or(0);
    run.d.ok(
        "⌥⌘[ folds the block around the cursor and the cursor moves to its header",
        folded == lines - 1 && head == at("def area(self):") + "def area(self):".len(),
        format!("rows {folded} of {lines}, head {head}"),
    );
    run.caret(at("return \"shape\""), cx);
    run.d.key(33, "[", CMD | ALT);
    run.d.frames(200, cx).await;
    run.shot("folded", cx).await;
    run.d.key(30, "]", CMD | ALT);
    run.d.frames(30, cx).await;
    run.d.ok("⌥⌘] opens it again", rows(run, cx) == lines - 1, format!("rows {}", rows(run, cx)));
    run.d.key(33, "[", CMD | ALT | SHIFT);
    run.d.frames(30, cx).await;
    let all = rows(run, cx);
    run.d.key(30, "]", CMD | ALT | SHIFT);
    run.d.frames(30, cx).await;
    run.d.ok(
        "⇧⌥⌘[ folds every block and ⇧⌥⌘] opens them",
        all == lines - 8 && rows(run, cx) == lines,
        format!("all {all}, then {} of {lines}", rows(run, cx)),
    );
    // Typing into a folded header keeps the fold; moving into it opens it.
    run.caret(at("return 0"), cx);
    run.d.key(33, "[", CMD | ALT);
    run.d.key(125, "\u{F701}", 0);
    run.d.frames(30, cx).await;
    let line = run.on_editor(cx, |e, _, _| e.position().0).unwrap_or(0);
    run.d.ok(
        "↓ from a folded header skips the hidden lines",
        line == 4 && rows(run, cx) == lines - 1,
        format!("line {line}, rows {}", rows(run, cx)),
    );
    run.on_editor(cx, |e, window, cx| e.command_for_test(Command::UnfoldAll, window, cx));
    // Word wrap: the long line takes several rows; ⌥Z again, one.
    run.caret(0, cx);
    run.d.key(6, "z", ALT);
    run.d.frames(100, cx).await;
    let wrapped = rows(run, cx);
    run.d.ok("⌥Z wraps the long line", wrapped > lines, format!("rows {wrapped} of {lines}"));
    run.caret(at("omega\""), cx);
    run.d.frames(200, cx).await;
    run.shot("wrapped", cx).await;
    run.d.key(6, "z", ALT);
    run.d.frames(50, cx).await;
    run.d.ok("⌥Z again unwraps", rows(run, cx) == lines, format!("rows {}", rows(run, cx)));
    // Copy and cut with nothing selected take the line; pasting puts it above.
    run.caret(at("def helper") + 3, cx);
    run.d.key(8, "c", CMD);
    run.d.key(9, "v", CMD);
    let text = run.text(cx);
    let head = run.on_editor(cx, |e, _, _| e.primary().head).unwrap_or(0);
    run.d.ok(
        "⌘C with nothing selected copies the line; ⌘V puts it above",
        text.contains("def helper(value):\ndef helper(value):\n") && head == at("def helper") + 3 + "def helper(value):\n".len(),
        format!("head {head}"),
    );
    run.d.key(7, "x", CMD);
    run.d.ok("⌘X with nothing selected cuts the line", run.text(cx) == FEATURES, "differs");
    // ⌘J joins the next line.
    run.caret(at("def helper"), cx);
    run.d.key(38, "j", CMD);
    run.d.ok(
        "⌘J joins the next line",
        run.text(cx).contains("def helper(value): return value\n"),
        format!("{:?}", run.text(cx).lines().nth(10)),
    );
    undo_to(run, FEATURES, cx).await;
    // ⇧⌘L selects every occurrence of the word; ⌘U steps back.
    run.caret(at("(value)") + 2, cx);
    run.d.key(37, "l", CMD | SHIFT);
    let count = run.on_editor(cx, |e, _, _| e.selections().len()).unwrap_or(0);
    run.d.key(32, "u", CMD);
    let back = run.on_editor(cx, |e, _, _| e.selections().len()).unwrap_or(0);
    run.d.ok("⇧⌘L selects every occurrence and ⌘U goes back to one cursor", count == 2 && back == 1, format!("{count} then {back}"));
    // ⌃⇧⌘→ grows the selection: the word, then the string's quotes.
    run.caret(at("shape\"") + 1, cx);
    run.d.key(124, "\u{F703}", CMD | SHIFT | CTRL);
    let word = run.on_editor(cx, |e, _, _| e.primary()).map(|s| (s.start(), s.end()));
    run.d.key(124, "\u{F703}", CMD | SHIFT | CTRL);
    let string = run.on_editor(cx, |e, _, _| e.primary()).map(|s| (s.start(), s.end()));
    run.d.key(123, "\u{F702}", CMD | SHIFT | CTRL);
    let shrunk = run.on_editor(cx, |e, _, _| e.primary()).map(|s| (s.start(), s.end()));
    let shape = at("shape\"");
    run.d.ok(
        "⌃⇧⌘→ selects the word, then the string; ⌃⇧⌘← shrinks back",
        word == Some((shape, shape + 5)) && string == Some((shape - 1, shape + 6)) && shrunk == word,
        format!("{word:?} {string:?} {shrunk:?}"),
    );
    // Enter twice: the line left with only indentation is emptied.
    run.caret(at("def helper(value):") + "def helper(value):".len(), cx);
    run.d.key(36, "\r", 0);
    run.d.key(36, "\r", 0);
    run.d.ok(
        "Enter on a blank indented line leaves it empty",
        run.text(cx).contains("def helper(value):\n\n    \n    return value"),
        format!("{:?}", run.text(cx).lines().skip(10).take(4).collect::<Vec<_>>()),
    );
    undo_to(run, FEATURES, cx).await;
    // Python: `else:` moves out to its `if`.
    run.caret(at("if True:") + "if True:".len(), cx);
    run.d.key(36, "\r", 0);
    run.d.type_text("x = 1\nelse:");
    run.d.ok(
        "typing else: lines it up with its if",
        run.text(cx).contains("if True:\n            x = 1\n        else:\n"),
        format!("{:?}", run.text(cx).lines().skip(5).take(3).collect::<Vec<_>>()),
    );
    undo_to(run, FEATURES, cx).await;
    run.d.ok("and it undoes", run.text(cx) == FEATURES, format!("{:?}", run.text(cx).lines().nth(7)));
    // Pasting lines at another indentation keeps their shape there.
    let method = at("    def area");
    let method_end = at("return 0") + "return 0".len();
    run.on_editor(cx, |e, _, cx| e.set_selection_for_test(method, method_end, cx));
    run.d.key(8, "c", CMD);
    run.caret(FEATURES.len(), cx);
    run.d.key(9, "v", CMD);
    run.d.ok(
        "lines pasted at the start of a line take its indentation",
        run.text(cx).ends_with("\ndef area(self):\n    return 0"),
        format!("{:?}", &run.text(cx)[FEATURES.len().min(run.text(cx).len())..]),
    );
    undo_to(run, FEATURES, cx).await;
    // ⌘⌫ deletes back to the indentation.
    run.caret(at("return value") + "return value".len(), cx);
    run.d.key(51, "\u{7f}", CMD);
    run.d.ok(
        "⌘⌫ deletes back to the line's indentation",
        run.text(cx).contains("def helper(value):\n    \n"),
        format!("{:?}", run.text(cx).lines().nth(11)),
    );
    undo_to(run, FEATURES, cx).await;
    // ⌃G: a line number, Enter.
    run.caret(0, cx);
    run.d.key(5, "g", CTRL);
    run.d.frames(50, cx).await;
    let bar = run.on_editor(cx, |e, _, _| e.go_to_line_for_test()).flatten();
    if let Some(bar) = &bar {
        run.d.with_window(cx, |window, cx| bar.update(cx, |bar, cx| bar.set_for_test("11:5", window, cx)));
    }
    run.d.frames(30, cx).await;
    run.shot("goto", cx).await;
    run.d.key(36, "\r", 0);
    run.d.frames(30, cx).await;
    let position = run.on_editor(cx, |e, _, _| e.position());
    let closed = run.on_editor(cx, |e, _, _| e.go_to_line_for_test().is_none()).unwrap_or(false);
    run.d.ok(
        "⌃G goes to a line and column",
        bar.is_some() && closed && position == Some((11, 5, 0)),
        format!("{position:?}, closed {closed}"),
    );
    let saved = run.d.until(3000, cx, |cx| run.disk("Code/features.py") == run.text(cx)).await.is_some();
    run.d.ok("features.py is back as it was", saved && run.text(cx) == FEATURES, format!("{:?}", run.text(cx).lines().next()));
    // The checks after these work on two_sum.py.
    run.open("Code/two_sum.py", cx).await;
}

/// ⌘Z until the text is `want` (at most ten times): how many steps an edit
/// takes depends on undo's grouping, which isn't what these checks are about.
async fn undo_to(run: &Run, want: &str, cx: &mut AsyncApp) {
    for _ in 0..10 {
        if run.text(cx) == want {
            return;
        }
        run.d.key(6, "z", CMD);
        run.d.frames(16, cx).await;
    }
}

async fn disk(run: &mut Run, cx: &mut AsyncApp) {
    // A clean file takes changes from disk; the cursor stays on its text.
    // (The undos above save first: a change on disk under unsaved edits
    // would merge with them instead, checked next.)
    let document = run.code(cx).and_then(|c| cx.update(|cx| c.read(cx).document()));
    let clean = run.d.until(4000, cx, |cx| document.as_ref().is_some_and(|d| cx.update(|cx| !d.read(cx).dirty))).await.is_some();
    let at = TWO_SUM.find("print").unwrap();
    run.caret(at, cx);
    let changed = TWO_SUM.replacen("import os", "import os, sys", 1);
    std::fs::write(run.vault.join("Code/two_sum.py"), &changed).unwrap();
    let reloaded = run.d.until(4000, cx, |cx| run.text(cx) == changed).await.is_some();
    let head = run.on_editor(cx, |e, _, _| e.primary().head).unwrap_or(0);
    run.d.ok(
        "a clean file follows the disk and the cursor stays put",
        clean && reloaded && head == at + 5,
        format!("clean {clean}, {reloaded} head {head} (want {}): {:?}", at + 5, run.text(cx)),
    );
    // Unsaved edits and a disk change elsewhere: they merge in the file's
    // text CRDT, with no banner, and ⌘S writes the merged text.
    let file = run.vault.join("Code/two_sum.py");
    run.d.type_text("#");
    std::fs::write(&file, TWO_SUM).unwrap();
    let unreadable = |cx: &mut AsyncApp| document.as_ref().is_some_and(|d| cx.update(|cx| d.read(cx).unreadable.is_some()));
    let merged = TWO_SUM.replacen("print", "#print", 1);
    let shown = run.d.until(4000, cx, |cx| run.text(cx) == merged).await.is_some();
    run.save();
    let saved = run.d.until(3000, cx, |_| run.disk("Code/two_sum.py") == merged).await.is_some();
    let banner = unreadable(cx);
    run.d.ok(
        "a disk change under unsaved edits merges with them, and the merge saves",
        shown && saved && !banner,
        format!("shown {shown}, saved {saved}, banner {banner}: {:?}", run.text(cx).lines().next()),
    );
    run.shot("merged", cx).await;
    // Both sides changed the same words: both sides' text is kept.
    run.caret("import os".len(), cx);
    run.d.type_text(", re");
    std::fs::write(&file, merged.replacen("import os", "import sys", 1)).unwrap();
    let both = merged.replacen("import os", "import sys, re", 1);
    let shown = run.d.until(4000, cx, |cx| run.text(cx) == both).await.is_some();
    run.save();
    let saved = run.d.until(3000, cx, |_| run.disk("Code/two_sum.py") == both).await.is_some();
    run.d.ok(
        "overlapping edits keep both sides' text (typed after a word the disk replaced)",
        shown && saved && !unreadable(cx),
        format!("{:?}", run.text(cx).lines().next()),
    );
    // A file whose new text can't be read: the one banner left; Keep my
    // edits writes this version over it.
    std::fs::write(&file, [0xff, 0xfe, b'x', b'\n']).unwrap();
    let banner = run.d.until(4000, cx, |cx| unreadable(cx)).await.is_some();
    run.d.frames(300, cx).await;
    let untouched = std::fs::read(&file).ok() == Some(vec![0xff, 0xfe, b'x', b'\n']);
    run.d.ok(
        "a file that isn't UTF-8 any more shows the banner and isn't saved over",
        banner && untouched && run.text(cx) == both,
        format!("banner {banner}, untouched {untouched}"),
    );
    run.shot("unreadable", cx).await;
    if let Some(document) = &document {
        cx.update(|cx| document.update(cx, |d, cx| d.overwrite(cx)));
    }
    run.d.frames(100, cx).await;
    run.d.ok("Keep my edits writes this version", run.disk("Code/two_sum.py") == both && !unreadable(cx), "differs");
    // Back to the original: a clean document takes the disk's text.
    std::fs::write(&file, TWO_SUM).unwrap();
    let back = run.d.until(4000, cx, |cx| run.text(cx) == TWO_SUM).await.is_some();
    run.d.ok("a clean document takes the disk's text again", back, "differs");
    // Undo goes through the CRDT's own undo: a word deleted and brought
    // back with ⌘Z is the same characters again, so a disk change to it
    // lands on it, even while the draft also differs elsewhere. (When undo
    // made new ops, "positions" landed beside the restored "indices".)
    run.caret(TWO_SUM.len(), cx);
    run.d.type_text("x");
    let word = TWO_SUM.find("indices ").unwrap();
    run.on_editor(cx, |editor, _, cx| editor.set_selection_for_test(word, word + "indices ".len(), cx));
    run.d.key(51, "\u{7f}", 0);
    let deleted = run.text(cx) == format!("{}x", TWO_SUM.replacen("indices ", "", 1));
    run.d.key(6, "z", CMD);
    let restored = run.text(cx) == format!("{TWO_SUM}x");
    std::fs::write(&file, TWO_SUM.replacen("indices", "positions", 1)).unwrap();
    let expected = format!("{}x", TWO_SUM.replacen("indices", "positions", 1));
    let shown = run.d.until(4000, cx, |cx| run.text(cx) == expected).await.is_some();
    run.save();
    let saved = run.d.until(3000, cx, |_| run.disk("Code/two_sum.py") == expected).await.is_some();
    run.d.ok(
        "a word deleted and undone takes a disk change to it in place, beside other unsaved typing",
        deleted && restored && shown && saved,
        format!("deleted {deleted}, restored {restored}, saved {saved}: {:?}", run.text(cx).lines().nth(4)),
    );
    // Undo and redo after that disk change: only this pane's typing comes and goes.
    run.d.key(6, "z", CMD);
    let undone = run.d.until(2000, cx, |cx| run.text(cx) == TWO_SUM.replacen("indices", "positions", 1)).await.is_some();
    run.d.key(6, "z", CMD | SHIFT);
    let redone = run.d.until(2000, cx, |cx| run.text(cx) == expected).await.is_some();
    run.d.ok(
        "undo and redo after a disk change take back and restore only the pane's typing",
        undone && redone,
        format!("{:?}", run.text(cx).lines().nth(4)),
    );
    std::fs::write(&file, TWO_SUM).unwrap();
    run.on_editor(cx, |editor, _, cx| {
        let len = editor.rope().len_bytes();
        editor.set_selection_for_test(len - 1, len, cx);
    });
    run.d.key(51, "\u{7f}", 0);
    let back = run.d.until(4000, cx, |_| run.disk("Code/two_sum.py") == TWO_SUM).await.is_some()
        && run.d.until(2000, cx, |cx| run.text(cx) == TWO_SUM).await.is_some();
    run.d.ok("set back", back, format!("{:?}", run.text(cx)));
    // CRLF stays CRLF.
    if run.open("Code/crlf.py", cx).await {
        run.caret(5, cx);
        run.d.type_text("0");
        run.save();
        let saved = run.d.until(3000, cx, |_| run.disk("Code/crlf.py") == "a = 10\r\nb = 2\r\n").await;
        run.d.ok("a CRLF file keeps its line endings", saved.is_some(), format!("{:?}", run.disk("Code/crlf.py")));
    }
}

async fn links_and_settings(run: &mut Run, cx: &mut AsyncApp) {
    // A note's wiki link and Markdown link open code files.
    let note = run.vault.join("Interview prep.md");
    run.d.act(cx, |ws, window, cx| ws.open_file(&note, true, window, cx));
    run.d.frames(300, cx).await;
    let notes = run.d.read(cx, |ws, _| ws.active_pane().and_then(|id| ws.note(&id)));
    if let Some(notes) = &notes {
        run.d.with_window(cx, |window, cx| notes.update(cx, |n, cx| n.follow_for_test("brain-note:two_sum.py", window, cx)));
    }
    let followed = run
        .d
        .until(3000, cx, |cx| run.code(cx).is_some_and(|c| cx.update(|cx| c.read(cx).path() == Some("Code/two_sum.py"))))
        .await
        .is_some();
    run.d.ok("a wiki link to a code file opens it in the Code applet", followed, "not opened");
    run.d.act(cx, |ws, window, cx| ws.open_file(&note, true, window, cx));
    run.d.frames(200, cx).await;
    let notes = run.d.read(cx, |ws, _| ws.active_pane().and_then(|id| ws.note(&id)));
    if let Some(notes) = &notes {
        run.d.with_window(cx, |window, cx| notes.update(cx, |n, cx| n.follow_for_test("Code/main.c", window, cx)));
    }
    let followed =
        run.d.until(3000, cx, |cx| run.code(cx).is_some_and(|c| cx.update(|cx| c.read(cx).path() == Some("Code/main.c")))).await.is_some();
    run.d.ok("a Markdown link to a code file opens it", followed, "not opened");

    // openCodeInApplet off: the system's app; a shell script only revealed.
    let _ = cx.update(|cx| crate::appearance::save("openCodeInApplet", note_model::settings::SettingValue::Bool(false), cx));
    run.d.frames(100, cx).await;
    let (before, _, _) = run.d.active(cx);
    for name in ["Code/app.ts", "Code/run.sh"] {
        let path = run.vault.join(name);
        run.d.act(cx, |ws, window, cx| ws.open_file(&path, true, window, cx));
    }
    run.d.frames(100, cx).await;
    let log = service::TEST_LOG.lock().unwrap().clone().unwrap_or_default();
    let (after, _, _) = run.d.active(cx);
    let opened = log.iter().any(|l| l.starts_with("open:") && l.ends_with("Code/app.ts"));
    let revealed = log.iter().any(|l| l.starts_with("reveal:") && l.ends_with("Code/run.sh"));
    run.d.ok(
        "with the setting off, code files open in the system's app (a script is revealed)",
        opened && revealed && before == after,
        format!("{log:?}"),
    );
    let _ = cx.update(|cx| crate::appearance::save("openCodeInApplet", note_model::settings::SettingValue::Bool(true), cx));

    // Settings → Code.
    cx.update(|cx| crate::settings_dialog::open_at(crate::settings_dialog::Category::Code, cx));
    run.d.frames(1500, cx).await;
    let category =
        run.d.with_window(cx, |window, cx| crate::settings_dialog::dialog_in(window, cx).map(|d| d.read(cx).category())).flatten();
    run.d.ok("Settings opens at Code", category == Some(crate::settings_dialog::Category::Code), format!("{category:?}"));
    // The servers are found on a background thread.
    let languages = run.d.read(cx, |ws, _| ws.vault().to_owned());
    let listed = run.d.until(20_000, cx, |cx| cx.update(|cx| service::servers(&languages, cx, |_| {}).is_some())).await.is_some();
    run.d.frames(300, cx).await;
    run.d.shot("settings", Some(Bounds::new(point(px(0.), px(0.)), size(px(1400.), px(900.)))), cx).await;
    let servers = cx.update(|cx| service::servers(&languages, cx, |_| {})).unwrap_or_default();
    for server in &servers {
        log::info!("code: server {} {} {:?}", server.name, if server.available { "found" } else { "missing" }, server.path);
    }
    run.d.ok(
        "Settings → Code lists the seven servers (ty and Pyright for Python)",
        listed && servers.len() == 7,
        format!("{}", servers.len()),
    );
    // Scrolled to its end, the page's scrollbar thumb is at the bottom.
    run.d.with_window(cx, |window, cx| {
        crate::settings_dialog::dialog_in(window, cx).map(|d| d.update(cx, |d, cx| d.scroll_to_end_for_test(cx)))
    });
    run.d.frames(300, cx).await;
    run.d.shot("settings-scrolled", Some(Bounds::new(point(px(0.), px(0.)), size(px(1400.), px(900.)))), cx).await;
    run.d.with_window(cx, crate::settings_dialog::close_for_test);
    run.d.frames(100, cx).await;
}

async fn languages(run: &mut Run, cx: &mut AsyncApp) {
    // Pyright: a type error underlined and counted, hover, `os.pa` → path, F12.
    let vault = run.vault.clone();
    let servers = cx.update(|cx| service::servers(&vault, cx, |_| {})).unwrap_or_default();
    let found = |id: &str| servers.iter().any(|s| s.id == id && s.available);
    if found("pyright") {
        run.open("Code/types.py", cx).await;
        let document = run.code(cx).and_then(|c| cx.update(|cx| c.read(cx).document()));
        let started = Instant::now();
        let problems = run.d.until(60_000, cx, |cx| document.as_ref().is_some_and(|d| cx.update(|cx| d.read(cx).errors() >= 1))).await;
        let list = document
            .as_ref()
            .map(|d| cx.update(|cx| d.read(cx).problems.iter().map(|p| (p.message.clone(), p.start, p.end)).collect::<Vec<_>>()))
            .unwrap_or_default();
        run.d.ok(
            "Pyright's type error is underlined and counted",
            problems.is_some() && list.iter().any(|(m, _, _)| m.contains("not assignable")),
            format!("{list:?}"),
        );
        log::info!("code: Pyright's first problems {:?} after opening", started.elapsed());
        run.d.frames(300, cx).await;
        run.shot("diagnostics", cx).await;
        // Hover over the problem: its message.
        if let Some((_, start, _)) = list.iter().find(|(m, _, _)| m.contains("not assignable")) {
            let at = *start + 1;
            run.on_editor(cx, |e, _, cx| e.hover_at_for_test(at, cx));
            let hovered =
                run.d.until(10_000, cx, |cx| run.on_editor(cx, |e, _, _| e.hover_for_test().is_some()).unwrap_or(false)).await.is_some();
            let hover = run.on_editor(cx, |e, _, _| e.hover_for_test()).flatten();
            run.d.ok(
                "hovering a problem shows it and the server's description",
                hovered && hover.as_ref().is_some_and(|(p, i)| !p.is_empty() && i.is_some()),
                format!("{hover:?}"),
            );
            run.d.frames(200, cx).await;
            run.shot("hover", cx).await;
            // F8: the cursor to the problem, shown under it.
            run.caret(0, cx);
            run.d.key(100, "\u{F70B}", 0);
            run.d.frames(100, cx).await;
            let head = run.on_editor(cx, |e, _, _| e.primary().head);
            let shown = run.on_editor(cx, |e, _, _| e.hover_for_test()).flatten();
            run.d.ok(
                "F8 goes to the next problem and shows it",
                head == Some(*start) && shown.is_some_and(|(p, _)| !p.is_empty()),
                format!("head {head:?}"),
            );
            run.d.frames(300, cx).await;
            run.shot("problem", cx).await;
            run.d.key(53, "\u{1b}", 0);
        }
        // Completion: `os.pa` at the end, then ⌃Space.
        let end = TYPES.len() - 1;
        run.caret(end, cx);
        run.d.key(49, " ", CTRL);
        let listed = run
            .d
            .until(15_000, cx, |cx| {
                run.on_editor(cx, |e, _, _| e.completion_labels_for_test().is_some_and(|l| !l.is_empty())).unwrap_or(false)
            })
            .await
            .is_some();
        let labels = run.on_editor(cx, |e, _, _| e.completion_labels_for_test()).flatten().unwrap_or_default();
        run.d.ok(
            "⌃Space completes os.pa with path, ranked first",
            listed && labels.first().is_some_and(|l| l == "path"),
            format!("{:?}", labels.iter().take(5).collect::<Vec<_>>()),
        );
        run.d.frames(200, cx).await;
        run.shot("completion", cx).await;
        // The wheel over the list scrolls the list, not the code under it.
        let before = run.on_editor(cx, |e, _, _| e.scroll_for_test());
        if let Some(at) = run.on_editor(cx, |e, _, cx| e.completion_point_for_test(cx)).flatten() {
            for phase in [TouchPhase::Started, TouchPhase::Moved, TouchPhase::Moved, TouchPhase::Ended] {
                let event = PlatformInput::ScrollWheel(ScrollWheelEvent {
                    position: at,
                    delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
                    modifiers: Modifiers::default(),
                    touch_phase: phase,
                });
                run.d.with_window(cx, |window, cx| {
                    window.dispatch_event(event, cx);
                });
                run.d.frames(16, cx).await;
            }
        }
        let after = run.on_editor(cx, |e, _, _| e.scroll_for_test());
        let open = run.on_editor(cx, |e, _, _| e.completion_labels_for_test().is_some()).unwrap_or(false);
        run.d.ok(
            "the wheel over the suggestions leaves the code where it is",
            before.is_some() && before == after && open,
            format!("{before:?} → {after:?}, open {open}"),
        );
        run.d.key(36, "\r", 0);
        run.d.frames(50, cx).await;
        let text = run.text(cx);
        run.d.ok("Enter accepts the suggestion", text.ends_with("os.path\n"), format!("{:?}", &text[text.len().saturating_sub(12)..]));
        // Typing a name opens completion by itself.
        run.d.type_text("\ngre");
        let auto = run
            .d
            .until(10_000, cx, |cx| {
                run.on_editor(cx, |e, _, _| e.completion_labels_for_test().is_some_and(|l| l.iter().any(|l| l == "greet"))).unwrap_or(false)
            })
            .await
            .is_some();
        run.d.ok("typing a name opens completion", auto, "no list");
        run.d.key(53, "\u{1b}", 0);
        // F12 on a call goes to the definition.
        let call = TYPES.find("greet(\"x\")").unwrap() + 1;
        run.caret(call, cx);
        run.d.key(111, "\u{F70F}", 0);
        let target = TYPES.find("def greet").unwrap() + 4;
        let went = run.d.until(10_000, cx, |cx| run.on_editor(cx, |e, _, _| e.primary().head == target).unwrap_or(false)).await.is_some();
        run.d.ok("F12 goes to the definition", went, format!("head {:?}, want {target}", run.on_editor(cx, |e, _, _| e.primary().head)));
        // The status bar names the server.
        let state = document.as_ref().map(|d| cx.update(|cx| d.read(cx).server.clone()));
        // Automatic: ty when uv or ty is installed, else Pyright.
        let automatic = cx.update(|cx| service::languages(&run.vault, cx)).and_then(|l| l.chosen("python", code_lsp::Surface::File).0);
        let want = if automatic == Some("ty") { "ty" } else { "Pyright" };
        run.d.ok(
            "the status bar names the Python server (Automatic's: ty, else Pyright), ready",
            state.as_ref().is_some_and(|s| s.server.as_deref() == Some(want) && s.status == code_lsp::Status::Ready),
            format!("{state:?}"),
        );
        // Leave the file as it was.
        for _ in 0..20 {
            run.d.key(6, "z", CMD);
        }
    } else {
        run.d.skip("Pyright", "not found (no Electron checkout or installed Second Brain, and no pyright-langserver on the PATH)");
    }
    if found("clangd") {
        run.open("Code/main.c", cx).await;
        let document = run.code(cx).and_then(|c| cx.update(|cx| c.read(cx).document()));
        let problems = run.d.until(30_000, cx, |cx| document.as_ref().is_some_and(|d| cx.update(|cx| d.read(cx).errors() >= 1))).await;
        let list = document
            .as_ref()
            .map(|d| cx.update(|cx| d.read(cx).problems.iter().map(|p| p.message.clone()).collect::<Vec<_>>()))
            .unwrap_or_default();
        run.d.ok(
            "clangd's undeclared identifier is a problem",
            problems.is_some() && list.iter().any(|m| m.contains("undefined_name")),
            format!("{list:?}"),
        );
        run.d.frames(200, cx).await;
        run.shot("c", cx).await;
    } else {
        run.d.skip("clangd", "not installed");
    }
    if found("typescript") {
        run.open("Code/app.ts", cx).await;
        run.d.frames(1500, cx).await;
        run.shot("typescript", cx).await;
    }
    if !found("rust-analyzer") {
        run.d.skip("rust-analyzer", "not installed (only rustup's stub)");
    }
    run.open("Code/lib.rs", cx).await;
    run.d.frames(800, cx).await;
    run.shot("rust", cx).await;
    run.open("Code/main.go", cx).await;
    run.d.frames(800, cx).await;
    run.shot("go", cx).await;
}

/// Typing and scrolling in a normal file, through real key events.
async fn latency(run: &mut Run, cx: &mut AsyncApp) {
    run.open("Code/two_sum.py", cx).await;
    let end = TWO_SUM.len();
    run.caret(end, cx);
    run.d.frames(300, cx).await;
    let mut samples = Vec::new();
    for round in 0..8 {
        for ch in "value = compute(alpha, beta) + 42".chars() {
            let Some((code, shift)) = key_code(ch) else { continue };
            let start = Instant::now();
            mac::post_key_with(run.d.ns(), code, &ch.to_string(), if shift { SHIFT } else { 0 });
            run.d.draw();
            samples.push(start.elapsed().as_secs_f64() * 1000.);
            run.d.wait(30, cx).await;
        }
        run.d.key(36, "\r", 0);
        if round % 3 == 2 {
            run.d.wait(600, cx).await;
        }
    }
    log::info!("code: typing latency (key to drawn frame) {}", stats(&samples));
    // A median under a frame, and no stall: a key never waits on a parse
    // or a language server.
    run.d.ok(
        "typing stays under a frame at the median, with no stall",
        percentile(&samples, 0.5) < 16. && percentile(&samples, 1.) < 100.,
        stats(&samples),
    );
    for _ in 0..40 {
        run.d.key(6, "z", CMD);
    }
}

/// A 5 MB file: opening, first colours, typing in its middle, scrolling.
async fn large_file(run: &mut Run, cx: &mut AsyncApp) {
    let started = Instant::now();
    let opened = run.open("Code/large.py", cx).await;
    let open_time = started.elapsed();
    let editor = run.editor(cx);
    let coloured = run
        .d
        .until(20_000, cx, |cx| {
            let Some(editor) = &editor else { return false };
            let tokens = run
                .d
                .window
                .update(cx, |_, _, cx| {
                    editor.update(cx, |e, cx| {
                        let len = e.rope().len_bytes();
                        e.document().update(cx, |d, cx| d.tokens(0, 4000.min(len), cx))
                    })
                })
                .unwrap_or_default();
            !tokens.is_empty()
        })
        .await;
    log::info!("code: 5 MB file opened in {open_time:?}, first colours {:?} later", coloured);
    run.d.ok("a 5 MB file opens and colours", opened && coloured.is_some(), "not coloured");
    let middle = run.text(cx).len() / 2;
    let middle = run
        .editor(cx)
        .map(|e| {
            cx.update(|cx| {
                let rope = e.read(cx).rope().clone();
                rope.line_to_byte(rope.byte_to_line(middle))
            })
        })
        .unwrap_or(0);
    run.caret(middle, cx);
    run.d.frames(500, cx).await;
    let mut samples = Vec::new();
    for ch in "value = compute(alpha, beta) + 42 and more typing here".chars() {
        let Some((code, shift)) = key_code(ch) else { continue };
        let start = Instant::now();
        mac::post_key_with(run.d.ns(), code, &ch.to_string(), if shift { SHIFT } else { 0 });
        run.d.draw();
        samples.push(start.elapsed().as_secs_f64() * 1000.);
        run.d.wait(30, cx).await;
    }
    log::info!("code: typing in the 5 MB file {}", stats(&samples));
    let mut scroll = Vec::new();
    for step in 0..240 {
        let start = Instant::now();
        run.on_editor(cx, |e, _, cx| {
            let y = e.scroll_for_test().y + px(if step < 120 { 40. } else { -40. });
            e.set_scroll_for_test(y, cx);
        });
        run.d.draw();
        scroll.push(start.elapsed().as_secs_f64() * 1000.);
        run.d.wait(4, cx).await;
    }
    log::info!("code: scrolling the 5 MB file {}", stats(&scroll));
    // Typing makes the parse recover from errors, which takes seconds in a
    // 5 MB file; keys must not wait for it.
    run.d.ok(
        "typing in the 5 MB file stays under a frame at the median, with no stall",
        percentile(&samples, 0.5) < 16. && percentile(&samples, 1.) < 100.,
        stats(&samples),
    );
    for _ in 0..60 {
        run.d.key(6, "z", CMD);
    }
}

/// The states `archive/electron/scripts/native-editor/capture-electron-code.mjs` pictures,
/// with the code pane maximized in the 1400 × 900 window as there.
async fn shots(run: &mut Run, cx: &mut AsyncApp) {
    let maximized = |run: &Run, on: bool, cx: &mut AsyncApp| {
        run.d.act(cx, |ws, window, cx| ws.maximize_active(on, window, cx));
    };
    let show = |name: &'static str| name;
    // Each file from a new tab, maximized, the cursor at the start.
    for (file, name) in [
        ("Code/two_sum.py", "python"),
        ("Code/main.c", "c"),
        ("Code/lib.rs", "rust"),
        ("Code/main.go", "go"),
        ("Code/app.ts", "typescript"),
        ("Scripts/data.json", "json"),
        ("Code/types.py", "diagnostics"),
    ] {
        maximized(run, false, cx);
        run.open(file, cx).await;
        maximized(run, true, cx);
        run.caret(0, cx);
        if name == "c" || name == "diagnostics" {
            let document = run.code(cx).and_then(|c| cx.update(|cx| c.read(cx).document()));
            run.d.until(30_000, cx, |cx| document.as_ref().is_some_and(|d| cx.update(|cx| d.read(cx).errors() >= 1))).await;
        }
        run.d.frames(800, cx).await;
        run.shot(show(name), cx).await;
        if name == "python" {
            run.d.key(3, "f", CMD);
            if let Some(bar) = run.on_editor(cx, |e, _, _| e.find_bar_for_test()).flatten() {
                run.d.with_window(cx, |window, cx| bar.update(cx, |bar, cx| bar.set_find_for_test("seen", window, cx)));
            }
            run.d.key(99, "\u{F706}", 0);
            run.d.frames(300, cx).await;
            run.shot("find", cx).await;
            run.d.key(53, "\u{1b}", 0);
        }
    }
    // types.py: hover on the problem, then completion at `os.pa`.
    let problem = run
        .code(cx)
        .and_then(|c| cx.update(|cx| c.read(cx).document()))
        .and_then(|d| cx.update(|cx| d.read(cx).problems.first().map(|p| p.start)));
    if let Some(start) = problem {
        run.on_editor(cx, |e, _, cx| e.hover_at_for_test(start + 1, cx));
        run.d.until(10_000, cx, |cx| run.on_editor(cx, |e, _, _| e.hover_for_test().is_some()).unwrap_or(false)).await;
        run.d.frames(300, cx).await;
        run.shot("hover", cx).await;
        run.on_editor(cx, |e, _, cx| e.hover_at_for_test(0, cx));
        run.d.frames(500, cx).await;
    }
    run.caret(TYPES.len() - 1, cx);
    run.d.key(49, " ", CTRL);
    run.d
        .until(15_000, cx, |cx| run.on_editor(cx, |e, _, _| e.completion_labels_for_test().is_some_and(|l| !l.is_empty())).unwrap_or(false))
        .await;
    run.d.frames(300, cx).await;
    run.shot("completion", cx).await;
    run.d.key(53, "\u{1b}", 0);
    // The start page, maximized.
    maximized(run, false, cx);
    run.d.act(cx, |ws, window, cx| {
        ws.open_launcher_tab(None, window, cx);
    });
    run.d.frames(200, cx).await;
    run.d.type_text("code");
    run.d.key(36, "\r", 0);
    run.d.frames(300, cx).await;
    maximized(run, true, cx);
    run.d.frames(800, cx).await;
    run.shot("start", cx).await;
    maximized(run, false, cx);
}

/// A notebook as Jupyter writes it: a Markdown cell and a code cell.
const DEMO_NOTEBOOK: &str = r##"{
 "cells": [
  {
   "cell_type": "markdown",
   "id": "aa000001",
   "metadata": {},
   "source": [
    "# Demo\n",
    "\n",
    "Some **bold** text."
   ]
  },
  {
   "cell_type": "code",
   "execution_count": null,
   "id": "aa000002",
   "metadata": {},
   "outputs": [],
   "source": [
    "x = 21"
   ]
  }
 ],
 "metadata": {
  "kernelspec": {
   "display_name": "Python 3 (ipykernel)",
   "language": "python",
   "name": "python3"
  }
 },
 "nbformat": 4,
 "nbformat_minor": 5
}
"##;

/// A notebook: its cells, typing in one, running on a real kernel (when one
/// is installed), outputs of each kind, saving as Jupyter writes, and the
/// kernel gone when the tab closes.
/// Repro: a fresh notebook's first Run, clicked as soon as the notebook
/// opens and again once its kernels are found, many times over.
async fn notebook_first_runs(run: &mut Run, cx: &mut AsyncApp) {
    let rounds: usize = std::env::var("NOTOLIBRA_NOTEBOOK_ROUNDS").ok().and_then(|n| n.parse().ok()).unwrap_or(10);
    let mut failures = Vec::new();
    for round in 0..rounds {
        let early = round % 2 == 0;
        let name = format!("Notebooks/first-{round}.ipynb");
        let path = run.vault.join(&name);
        let _ = std::fs::write(&path, DEMO_NOTEBOOK);
        run.d.act(cx, |ws, window, cx| ws.open_file(&path, true, window, cx));
        let view = run
            .d
            .until(5000, cx, |cx| {
                run.code(cx)
                    .is_some_and(|code| cx.update(|cx| code.read(cx).notebook().is_some_and(|n| n.read(cx).absolute().ends_with(&name))))
            })
            .await
            .and_then(|_| run.code(cx))
            .and_then(|code| cx.update(|cx| code.read(cx).notebook()));
        let Some(view) = view else {
            failures.push(format!("{round}: no view"));
            continue;
        };
        if !early {
            run.d.until(20_000, cx, |cx| cx.update(|cx| view.read(cx).kernels_for_test().is_some())).await;
        }
        let started = std::time::Instant::now();
        cx.update(|cx| view.update(cx, |v, cx| v.click_run_for_test(1, cx)));
        let ran = run.d.until(30_000, cx, |cx| cx.update(|cx| view.read(cx).notebook().cells[1].execution_count.is_some())).await.is_some();
        let state = cx.update(|cx| view.read(cx).run_state_for_test());
        let problem = cx.update(|cx| view.read(cx).problem_for_test());
        let count = cx.update(|cx| view.read(cx).notebook().cells[1].execution_count);
        log::info!(
            "code: first run {round} ({}): ran {ran} count {count:?} after {:?}; {state}; problem {problem:?}",
            if early { "at once" } else { "after discovery" },
            started.elapsed()
        );
        if !ran {
            failures.push(format!("{round} {}: {state} {problem:?}", if early { "at once" } else { "after discovery" }));
        }
    }
    run.d.ok("a fresh notebook's first Run runs the cell", failures.is_empty(), format!("{failures:?}"));
}

async fn notebooks(run: &mut Run, cx: &mut AsyncApp) {
    let name = "Notebooks/demo.ipynb";
    let path = run.vault.join(name);
    run.d.act(cx, |ws, window, cx| ws.open_file(&path, true, window, cx));
    let view = run
        .d
        .until(3000, cx, |cx| run.code(cx).is_some_and(|code| cx.update(|cx| code.read(cx).notebook().is_some())))
        .await
        .and_then(|_| run.code(cx))
        .and_then(|code| cx.update(|cx| code.read(cx).notebook()));
    let Some(view) = view else {
        run.d.ok("a notebook opens in the Code applet as cells", false, "no notebook view");
        return;
    };
    let cells = cx.update(|cx| view.read(cx).notebook().cells.len());
    run.d.ok("a notebook opens in the Code applet as cells", cells == 2, format!("{cells} cells"));
    // Typing in the code cell goes into the notebook.
    let editor = cx.update(|cx| view.read(cx).cell_editor_for_test(1));
    if let Some(editor) = &editor {
        run.d.with_window(cx, |window, cx| {
            window.focus(&editor.read(cx).focus_handle(cx), cx);
            editor.update(cx, |e, cx| e.set_selection_for_test(6, 6, cx));
        });
    }
    run.d.frames(100, cx).await;
    run.d.type_text("\nprint(x * 2)");
    run.d.frames(200, cx).await;
    let source = cx.update(|cx| view.read(cx).notebook().cells[1].source.clone());
    run.d.ok("typing in a cell edits the notebook", source == "x = 21\nprint(x * 2)", format!("{source:?}"));
    // The tab's unsaved dot follows the notebook's edits and saves.
    let tab_dirty = |run: &Run, cx: &mut AsyncApp| run.d.read(cx, |ws, _| ws.active_pane().map(|id| ws.title(&id).dirty));
    let unsaved = run.d.until(2000, cx, |cx| tab_dirty(run, cx) == Some(true)).await.is_some();
    run.d.ok("an edited notebook's tab shows the unsaved dot", unsaved, format!("{:?}", tab_dirty(run, cx)));
    let saved = cx.update(|cx| view.update(cx, |v, cx| v.flush(cx)));
    let clean = run.d.until(2000, cx, |cx| tab_dirty(run, cx) == Some(false)).await.is_some();
    run.d.ok("saving the notebook clears the tab's dot", saved.is_ok() && clean, format!("{saved:?} {:?}", tab_dirty(run, cx)));
    notebook_undo(run, &view, cx).await;
    // Kernels: found in the background.
    let found = run.d.until(20_000, cx, |cx| cx.update(|cx| view.read(cx).kernels_for_test().is_some())).await.is_some();
    let kernels = cx.update(|cx| view.read(cx).kernels_for_test().unwrap_or_default());
    run.d.ok("the installed Jupyter kernels are found", found, format!("{kernels:?}"));
    if kernels.is_empty() {
        log::warn!("code: no Jupyter kernel installed; the notebook's running steps are skipped");
        return;
    }
    // ⇧↵ runs the cell (starting the kernel) and makes a new one after it.
    run.d.key(36, "\r", SHIFT);
    let printed = run
        .d
        .until(30_000, cx, |cx| {
            cx.update(|cx| {
                view.read(cx)
                    .notebook()
                    .cells
                    .get(1)
                    .is_some_and(|c| c.outputs.iter().any(|o| o.get("text").and_then(|t| t.as_str()) == Some("42\n")))
            })
        })
        .await
        .is_some();
    let (outputs, count, total) = cx.update(|cx| {
        let nb = view.read(cx).notebook();
        (format!("{:?}", nb.cells[1].outputs), nb.cells[1].execution_count, nb.cells.len())
    });
    let problem = cx.update(|cx| view.read(cx).problem_for_test());
    run.d.ok(
        "⇧↵ runs the cell on the kernel and shows what it prints",
        printed && count.is_some(),
        format!("{outputs} count {count:?} {problem:?}"),
    );
    run.d.ok("⇧↵ on the last cell adds a cell after it", total == 3, format!("{total} cells"));
    // An error, a value and a picture.
    let run_source = |run: &Run, cx: &mut AsyncApp, index: usize, code: &'static str| {
        run.d.with_window(cx, |window, cx| {
            view.update(cx, |v, cx| v.run_source_for_test(index, code, window, cx));
        });
    };
    run_source(run, cx, 2, "1/0");
    let errored = run
        .d
        .until(10_000, cx, |cx| {
            cx.update(|cx| {
                view.read(cx).notebook().cells[2]
                    .outputs
                    .iter()
                    .any(|o| o.get("ename").and_then(|e| e.as_str()) == Some("ZeroDivisionError"))
            })
        })
        .await
        .is_some();
    // The kernel drops requests that arrive just after an error (stop_on_error).
    run.d.wait(500, cx).await;
    run.d.ok(
        "an exception shows as an error output with its traceback",
        errored,
        cx.update(|cx| format!("{:?}", view.read(cx).notebook().cells[2].outputs)),
    );
    run_source(
        run,
        cx,
        2,
        "from IPython.display import Image, display\nimport base64\ndisplay(Image(data=base64.b64decode('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==')))\n6 * 7",
    );
    let pictured = run
        .d
        .until(10_000, cx, |cx| {
            cx.update(|cx| {
                let cell = &view.read(cx).notebook().cells[2];
                cell.outputs.iter().any(|o| o.get("data").and_then(|d| d.get("image/png")).is_some())
                    && cell.outputs.iter().any(|o| o.get("output_type").and_then(|t| t.as_str()) == Some("execute_result"))
            })
        })
        .await
        .is_some();
    run.d.frames(300, cx).await;
    let decoded = cx.update(|cx| view.read(cx).decoded_images_for_test());
    run.d.ok("a picture and a value show under the cell", pictured && decoded > 0, format!("{decoded} pictures decoded"));
    run.shot("notebook", cx).await;
    widgets(run, &view, cx).await;
    pyright_in_cells(run, &view, cx).await;
    // A narrow pane: margins tighten, the cells' tools fold into ⋯.
    let _ = run.d.window.update(cx, |_, window, _| window.resize(size(px(1000.), px(900.))));
    run.d.frames(600, cx).await;
    run.shot("notebook-narrow", cx).await;
    let _ = run.d.window.update(cx, |_, window, _| window.resize(size(px(1400.), px(900.))));
    run.d.frames(300, cx).await;
    // Saved as Jupyter writes it, outputs included.
    // Nothing is written until ⌘S (manual saving, as for code files).
    run.d.wait(1500, cx).await;
    let unsaved = cx.update(|cx| view.read(cx).dirty(cx)) && !run.disk(name).contains("undefined_name");
    run.d.ok("a notebook doesn't save by itself", unsaved, format!("dirty {}", cx.update(|cx| view.read(cx).dirty(cx))));
    run.d.key(1, "s", CMD);
    let saved = run.d.until(5000, cx, |cx| cx.update(|cx| !view.read(cx).dirty(cx))).await.is_some();
    let disk = run.disk(name);
    let reread = notebook::Notebook::parse(&disk);
    let same = reread.as_ref().is_ok_and(|nb| nb.to_json() == disk && nb.cells[1].outputs.iter().any(|o| o.get("text").is_some()));
    run.d.ok("⌘S saves the notebook with its outputs, as Jupyter writes it", saved && same, format!("{saved} {:?}", reread.err()));
    // Closing the tab shuts the kernel down.
    let pid = cx.update(|cx| view.read(cx).kernel_pid_for_test());
    let (id, _, _) = run.d.active(cx);
    run.d.act(cx, |ws, window, cx| ws.close(&id, window, cx));
    drop(view);
    let gone = run.d.until(5000, cx, |_| pid.is_none_or(|pid| unsafe { libc::kill(pid as i32, 0) } != 0)).await.is_some();
    run.d.ok("closing the notebook's tab shuts its kernel down", pid.is_some() && gone, format!("{pid:?}"));
}

/// ⌘Z and ⇧⌘Z over changes to the cells and typing in them, in order
/// (the notebook is as it was after).
async fn notebook_undo(run: &mut Run, view: &Entity<crate::code::notebook::NotebookView>, cx: &mut AsyncApp) {
    let shape = |cx: &mut AsyncApp| {
        cx.update(|cx| view.read(cx).notebook().cells.iter().map(|c| format!("{:?}:{}", c.kind, c.source)).collect::<Vec<_>>())
    };
    let ids = |cx: &mut AsyncApp| cx.update(|cx| view.read(cx).notebook().cells.iter().map(|c| c.id.clone()).collect::<Vec<_>>());
    let act = |run: &Run, action: &str, index: usize, cx: &mut AsyncApp| {
        run.d.with_window(cx, |window, cx| view.update(cx, |v, cx| v.cell_action_for_test(action, index, window, cx)));
    };
    let start = shape(cx);
    let start_ids = ids(cx);
    // Deleting a cell, undone and redone.
    act(run, "delete", 0, cx);
    run.d.frames(100, cx).await;
    let deleted = shape(cx).len() == start.len() - 1;
    run.d.key(6, "z", CMD);
    run.d.frames(100, cx).await;
    let back = shape(cx) == start && ids(cx) == start_ids;
    run.d.key(6, "z", CMD | SHIFT);
    run.d.frames(100, cx).await;
    let redone = shape(cx).len() == start.len() - 1;
    run.d.key(6, "z", CMD);
    run.d.frames(100, cx).await;
    run.d.ok(
        "⌘Z brings a deleted cell back, ⇧⌘Z deletes it again",
        deleted && back && redone && shape(cx) == start,
        format!("{:?}", shape(cx)),
    );
    // Moving a cell.
    act(run, "up", 1, cx);
    run.d.frames(100, cx).await;
    let moved = ids(cx) == start_ids.iter().rev().cloned().collect::<Vec<_>>();
    run.d.key(6, "z", CMD);
    run.d.frames(100, cx).await;
    run.d.ok("⌘Z moves a moved cell back", moved && ids(cx) == start_ids, format!("{:?}", ids(cx)));
    // Making a code cell Markdown.
    act(run, "kind", 1, cx);
    run.d.frames(100, cx).await;
    let changed = shape(cx) != start;
    run.d.key(6, "z", CMD);
    run.d.frames(100, cx).await;
    run.d.ok("⌘Z makes a cell its old kind again, its text kept", changed && shape(cx) == start, format!("{:?}", shape(cx)));
    // Then the typing before them, and back.
    let typed = cx.update(|cx| view.read(cx).notebook().cells[1].source.clone());
    run.d.key(6, "z", CMD);
    run.d.frames(200, cx).await;
    let undone = cx.update(|cx| view.read(cx).notebook().cells[1].source.clone());
    run.d.key(6, "z", CMD | SHIFT);
    run.d.frames(200, cx).await;
    let again = cx.update(|cx| view.read(cx).notebook().cells[1].source.clone());
    run.d.ok(
        "⌘Z after them undoes the typing before them",
        undone != typed && typed.starts_with(&undone) && again == typed,
        format!("{typed:?} → {undone:?} → {again:?}"),
    );
}

/// ipywidgets, drawn natively: a slider the user moves, a button whose
/// callback prints into an Output widget, a progress bar the kernel moves.
/// On a kernel with ipywidgets (its own, so the notebook's kernel changes).
async fn widgets(run: &mut Run, view: &Entity<crate::code::notebook::NotebookView>, cx: &mut AsyncApp) {
    let chosen =
        ["llm-reasoning", "cs224n", "tl"].iter().any(|part| cx.update(|cx| view.update(cx, |v, cx| v.choose_kernel_for_test(part, cx))));
    if !chosen {
        log::warn!("code: no kernel with ipywidgets; the widget steps are skipped");
        return;
    }
    let code = "import ipywidgets as w\ns = w.IntSlider(value=3, min=0, max=10, description='n')\nout = w.Output()\nb = w.Button(description='Go')\ndef go(_):\n    with out:\n        print('clicked', s.value)\nb.on_click(go)\np = w.IntProgress(max=10, description='Done')\ndisplay(w.VBox([s, b, p, out]))\np.value = 5";
    run.d.with_window(cx, |window, cx| view.update(cx, |v, cx| v.run_source_for_test(2, code, window, cx)));
    let shown = run
        .d
        .until(30_000, cx, |cx| cx.update(|cx| view.read(cx).widgets_for_test().iter().any(|(_, n)| n == "VBoxModel")))
        .await
        .is_some();
    let models = cx.update(|cx| view.read(cx).widgets_for_test());
    let find = |name: &str| models.iter().find(|(_, n)| n == name).map(|(id, _)| id.clone());
    let in_cell = run
        .d
        .until(5000, cx, |cx| {
            cx.update(|cx| {
                view.read(cx).notebook().cells[2]
                    .outputs
                    .iter()
                    .any(|o| o.get("data").and_then(|d| d.get(crate::code::notebook::WIDGET_VIEW_MIME)).is_some())
            })
        })
        .await
        .is_some();
    run.d.ok(
        "ipywidgets arrive as models and show in the cell",
        shown && in_cell && find("IntSliderModel").is_some(),
        format!("{models:?} in cell {in_cell}"),
    );
    let (Some(slider), Some(button), Some(progress), Some(output)) =
        (find("IntSliderModel"), find("ButtonModel"), find("IntProgressModel"), find("OutputModel"))
    else {
        return;
    };
    let moved = run
        .d
        .until(5000, cx, |cx| cx.update(|cx| view.read(cx).widget_state_for_test(&progress, "value") == Some(serde_json::json!(5))))
        .await
        .is_some();
    run.d.ok(
        "the kernel moving a progress bar moves it here",
        moved,
        cx.update(|cx| format!("{:?}", view.read(cx).widget_state_for_test(&progress, "value"))),
    );
    cx.update(|cx| view.update(cx, |v, cx| v.widget_set_for_test(&slider, "value", serde_json::json!(7), cx)));
    run.d.frames(300, cx).await;
    cx.update(|cx| view.update(cx, |v, _| v.widget_click_for_test(&button)));
    let printed = run
        .d
        .until(10_000, cx, |cx| {
            cx.update(|cx| {
                view.read(cx).widget_outputs_for_test(&output).iter().any(|o| o.get("text").and_then(|t| t.as_str()) == Some("clicked 7\n"))
            })
        })
        .await
        .is_some();
    run.d.ok(
        "moving the slider and clicking the button run the Python callback, printing into the Output widget",
        printed,
        cx.update(|cx| format!("{:?}", view.read(cx).widget_outputs_for_test(&output))),
    );
    run.d.frames(300, cx).await;
    run.shot("notebook-widgets", cx).await;
    // HTML and SVG outputs, drawn by the HTML engine (a DataFrame when pandas is there).
    let code = "from IPython.display import HTML, SVG, display\ndisplay(HTML('<b>Scores</b><table><tr><th>name</th><th>score</th></tr><tr><td>Ada</td><td>91</td></tr><tr><td>Alan</td><td>87</td></tr></table>'))\ndisplay(SVG('<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"120\" height=\"60\"><circle cx=\"30\" cy=\"30\" r=\"25\" fill=\"#e5534b\"/><rect x=\"70\" y=\"10\" width=\"40\" height=\"40\" fill=\"#539bf5\"/></svg>'))\ntry:\n    import pandas as pd\n    display(pd.DataFrame({'x': [1, 2, 3], 'y': [0.5, 0.25, 0.125]}))\nexcept ImportError:\n    pass";
    let before = cx.update(|cx| view.read(cx).drawn_snippets_for_test());
    run.d.with_window(cx, |window, cx| view.update(cx, |v, cx| v.run_source_for_test(2, code, window, cx)));
    let drawn = run.d.until(20_000, cx, |cx| cx.update(|cx| view.read(cx).drawn_snippets_for_test() >= before + 2)).await.is_some();
    run.d.ok(
        "HTML tables and SVG outputs are drawn",
        drawn,
        cx.update(|cx| {
            format!(
                "{} drawn; {:?}",
                view.read(cx).drawn_snippets_for_test(),
                view.read(cx).notebook().cells[2]
                    .outputs
                    .iter()
                    .map(|o| o.get("data").map(|d| d.as_object().map(|m| m.keys().cloned().collect::<Vec<_>>())))
                    .collect::<Vec<_>>()
            )
        }),
    );
    run.d.frames(500, cx).await;
    run.shot("notebook-html", cx).await;
    // Outputs that run JavaScript: a Plotly figure (as JupyterLab's renderer
    // gets it) and HTML with a script, each a live page drawn in the cell.
    let code = "from IPython.display import display, HTML\nfig = {'data': [{'type': 'scatter', 'x': [1, 2, 3, 4], 'y': [10, 15, 13, 17], 'mode': 'lines+markers'}], 'layout': {'title': {'text': 'Scores'}, 'height': 360}}\ndisplay({'application/vnd.plotly.v1+json': fig, 'text/plain': 'Figure'}, raw=True)\ndisplay(HTML('<div id=\"x\" style=\"padding:8px\">waiting</div><script>document.getElementById(\"x\").textContent = \"drawn by a script\";</script>'))\ntry:\n    import altair as alt, pandas as pd\n    display(alt.Chart(pd.DataFrame({'a': ['x', 'y', 'z'], 'b': [3, 5, 2]})).mark_bar().encode(x='a', y='b'))\nexcept ImportError:\n    pass";
    run.d.with_window(cx, |window, cx| view.update(cx, |v, cx| v.run_source_for_test(2, code, window, cx)));
    let live = run
        .d
        .until(30_000, cx, |cx| {
            cx.update(|cx| {
                let pages = view.read(cx).web_outputs_for_test(cx);
                pages.len() >= 3 && pages.iter().all(|(frame, height)| *frame && height.is_some())
            })
        })
        .await
        .is_some();
    let pages = cx.update(|cx| view.read(cx).web_outputs_for_test(cx));
    let tall = pages.iter().any(|(_, h)| h.is_some_and(|h| h > 300.));
    run.d.ok(
        "outputs that run JavaScript (Plotly, Altair/Vega-Lite, scripted HTML) draw as live pages, sized to their content",
        live && tall,
        format!("{pages:?}"),
    );
    run.d.frames(800, cx).await;
    run.shot("notebook-js", cx).await;
}

/// Pyright across the cells: a name from an earlier cell is known (no
/// problem, and completion after `x.` offers int's methods), an undefined
/// one is a problem in its own cell.
async fn pyright_in_cells(run: &mut Run, view: &Entity<crate::code::notebook::NotebookView>, cx: &mut AsyncApp) {
    // The joined file opens once the kernels are found.
    run.d.until(20_000, cx, |cx| cx.update(|cx| view.read(cx).kernels_for_test().is_some())).await;
    let index = run
        .d
        .with_window(cx, |window, cx| view.update(cx, |v, cx| v.add_cell_for_test("print(x + undefined_name)", window, cx)))
        .unwrap_or(0);
    let Some(document) = cx.update(|cx| view.read(cx).cell_document_for_test(index)) else {
        run.d.ok("Pyright checks a notebook's cells together", false, "no cell document");
        return;
    };
    let flagged = run
        .d
        .until(30_000, cx, |cx| cx.update(|cx| document.read(cx).problems.iter().any(|p| p.message.contains("undefined_name"))))
        .await
        .is_some();
    let problems = cx.update(|cx| document.read(cx).problems.iter().map(|p| p.message.clone()).collect::<Vec<_>>());
    let x_known = !problems.iter().any(|m| m.contains("\"x\""));
    run.d.ok(
        "Pyright checks a notebook's cells together: a name from an earlier cell is known, an undefined one is a problem in its cell",
        flagged && x_known,
        format!("{problems:?}"),
    );
    // A cell that runs fine but whose types Pyright can't be sure of (as
    // untyped libraries' returns are) isn't flagged: type checking is off in
    // notebooks, as Pylance has it.
    let guessed = run
        .d
        .with_window(cx, |window, cx| {
            view.update(cx, |v, cx| {
                v.add_cell_for_test("def pick(flag):\n    return [1, 2] if flag else 3\nw = pick(False) - 1", window, cx)
            })
        })
        .unwrap_or(0);
    if let Some(guess_doc) = cx.update(|cx| view.read(cx).cell_document_for_test(guessed)) {
        // Wait for the server to have checked it (the other cell's problem stays).
        run.d.until(10_000, cx, |cx| cx.update(|cx| document.read(cx).problems.iter().any(|p| p.message.contains("undefined_name")))).await;
        run.d.wait(1500, cx).await;
        let problems = cx.update(|cx| guess_doc.read(cx).problems.iter().map(|p| p.message.clone()).collect::<Vec<_>>());
        run.d.ok(
            "type guesses that may be wrong aren't problems in notebooks (Pylance's default), undefined names still are",
            problems.is_empty(),
            format!("{problems:?}"),
        );
    }
    run.d.frames(400, cx).await;
    run.shot("notebook-pyright", cx).await;
    // Hovering the problem: the popup isn't cut by the cell's border.
    if let Some(editor) = cx.update(|cx| view.read(cx).cell_editor_for_test(index)) {
        let at = "print(x + undefined_name)".find("undefined").unwrap_or(0) + 2;
        cx.update(|cx| editor.update(cx, |e, cx| e.hover_at_for_test(at, cx)));
        let hovered = run.d.until(10_000, cx, |cx| cx.update(|cx| editor.read(cx).hover_for_test().is_some())).await.is_some();
        run.d.frames(300, cx).await;
        run.shot("notebook-hover", cx).await;
        run.d.ok(
            "hovering a problem in a cell shows its popup",
            hovered,
            cx.update(|cx| format!("{:?}", editor.read(cx).hover_for_test())),
        );
    }
    // Completion after `x.` knows x is the int from the first code cell.
    cx.update(|cx| document.update(cx, |d, cx| d.set_text("x.", cx)));
    let request = cx.update(|cx| document.read(cx).lsp_completion(2, code_lsp::Trigger::Character(".".into())));
    let items = match request {
        Some(request) => request.await.map(|list| list.value.items.into_iter().map(|i| i.label).collect::<Vec<_>>()).unwrap_or_default(),
        None => Vec::new(),
    };
    run.d.ok(
        "completion in a cell knows the earlier cells' names (x. offers int's methods)",
        items.iter().any(|l| l == "bit_length"),
        format!("{} items: {:?}", items.len(), items.iter().take(8).collect::<Vec<_>>()),
    );
    cx.update(|cx| document.update(cx, |d, cx| d.set_text("", cx)));
    // Notebooks use ty unless Settings → Code chooses another server; the
    // choice moves the notebook to it, and back.
    let server = cx.update(|cx| view.read(cx).server_for_test());
    run.d.ok("a notebook's cells use ty by default", server.as_deref() == Some("ty"), format!("{server:?}"));
    let _ = cx.update(|cx| {
        crate::appearance::save("codeServers", note_model::settings::SettingValue::Text("python.notebook=pyright".into()), cx)
    });
    let moved = run.d.until(20_000, cx, |cx| cx.update(|cx| view.read(cx).server_for_test().as_deref() == Some("Pyright"))).await.is_some();
    let flagged = run.d.until(30_000, cx, |cx| cx.update(|cx| document.read(cx).problems.is_empty())).await.is_some();
    let _ = cx.update(|cx| crate::appearance::save("codeServers", note_model::settings::SettingValue::Text(String::new()), cx));
    let back = run.d.until(20_000, cx, |cx| cx.update(|cx| view.read(cx).server_for_test().as_deref() == Some("ty"))).await.is_some();
    run.d.ok(
        "choosing Pyright for notebooks in Settings moves the notebook to it, and Automatic back to ty",
        moved && back,
        format!("moved {moved}, back {back}, {flagged}"),
    );
    // A notebook opened while servers are off starts them when they're
    // turned on (it used to stay without one).
    cx.update(service::toggle);
    let name = "Notebooks/opened-off.ipynb";
    let path = run.vault.join(name);
    let _ = std::fs::write(&path, DEMO_NOTEBOOK);
    run.d.act(cx, |ws, window, cx| ws.open_file(&path, true, window, cx));
    let later = run
        .d
        .until(5000, cx, |cx| {
            run.code(cx).is_some_and(|code| cx.update(|cx| code.read(cx).notebook().is_some_and(|n| n.read(cx).absolute().ends_with(name))))
        })
        .await
        .and_then(|_| run.code(cx))
        .and_then(|code| cx.update(|cx| code.read(cx).notebook()));
    let mut started = false;
    if let Some(later) = &later {
        run.d.until(20_000, cx, |cx| cx.update(|cx| later.read(cx).kernels_for_test().is_some())).await;
        let off = cx.update(|cx| later.read(cx).server_for_test().is_none());
        cx.update(service::toggle);
        started =
            off && run.d.until(20_000, cx, |cx| cx.update(|cx| later.read(cx).server_for_test().as_deref() == Some("ty"))).await.is_some();
        let (id, _, _) = run.d.active(cx);
        run.d.act(cx, |ws, window, cx| ws.close(&id, window, cx));
    } else {
        cx.update(service::toggle);
    }
    run.d.ok(
        "turning language servers on starts them in a notebook opened while they were off",
        started,
        format!("{:?}", later.as_ref().map(|v| cx.update(|cx| v.read(cx).server_for_test()))),
    );
    // The first notebook's tab is active again.
    let first = run.vault.join("Notebooks/demo.ipynb");
    run.d.act(cx, |ws, window, cx| ws.open_file(&first, true, window, cx));
    run.d.frames(100, cx).await;
}

/// `NOTOLIBRA_CODE_TEST=docs`: hover docs from each installed server drawn
/// as Quick Help (signature, summary, sections), then the completion list's
/// docs and the parameter hint's, with a picture of each.
async fn hover_docs(run: &mut Run, cx: &mut AsyncApp) {
    let vault = run.vault.clone();
    // Finding the servers takes a moment (the login shell's PATH).
    let _ = cx.update(|cx| service::servers(&vault, cx, |_| {}));
    run.d.until(20_000, cx, |cx| cx.update(|cx| service::servers(&vault, cx, |_| {}).is_some())).await;
    let servers = cx.update(|cx| service::servers(&vault, cx, |_| {})).unwrap_or_default();
    let found = |id: &str| servers.iter().any(|s| s.id == id && s.available);
    // (server, file, the name hovered (its last use), what its docs must have)
    let cases: [(&str, &str, &str, &str, &[&str]); 9] = [
        ("ty", "Docs/sample.py", "google(1", "Join things", &["Parameters", "Returns", "Raises"]),
        ("ty", "Docs/sample.py", "rest(\"x", "Read a file", &["Parameters"]),
        ("ty", "Docs/sample.py", "join(\"a", "Join two or more", &[]),
        ("ty", "Docs/sample.py", "dumps({", "Serialize", &[]),
        ("typescript", "Docs/sample.ts", "add(x", "Adds two numbers", &["Parameters", "Returns"]),
        ("typescript", "Docs/sample.ts", "stringify(", "Converts", &[]),
        ("gopls", "Docs/go/sample.go", "Greet(\"x", "Greet returns", &[]),
        ("gopls", "Docs/go/sample.go", "Split(", "Split slices", &[]),
        ("clangd", "Docs/sample.c", "add(1", "Adds two numbers", &["Parameters"]),
    ];
    for (i, (server, file, needle, summary, sections)) in cases.iter().enumerate() {
        if !found(server) {
            run.d.skip(&format!("{server}'s hover docs"), "not installed");
            continue;
        }
        if !run.open(file, cx).await {
            run.d.ok(&format!("{file} opens"), false, "");
            continue;
        }
        let text = run.disk(file);
        let Some(at) = text.rfind(needle) else { continue };
        let mut doc = None;
        // The server may still be starting: ask again until it answers.
        for _ in 0..12 {
            run.on_editor(cx, |e, _, cx| e.hover_at_for_test(at + 1, cx));
            if run.d.until(5_000, cx, |cx| run.on_editor(cx, |e, _, _| e.hover_doc_for_test().is_some()).unwrap_or(false)).await.is_some() {
                doc = run.on_editor(cx, |e, _, _| e.hover_doc_for_test()).flatten();
                break;
            }
        }
        let good = doc.as_ref().is_some_and(|(signature, text, labels)| {
            signature.is_some() && text.contains(summary) && sections.iter().all(|s| labels.iter().any(|l| l == s))
        });
        run.d.ok(&format!("{server}: hovering {needle:?} shows its signature, summary and sections"), good, format!("{doc:?}"));
        run.d.frames(300, cx).await;
        run.shot(&format!("docs-{i}-{server}"), cx).await;
        // Expand: the whole doc in a large dialog.
        if i == 0 || i == 4 {
            run.on_editor(cx, |e, window, cx| e.expand_docs(window, cx));
            run.d.frames(400, cx).await;
            let open = run.d.with_window(cx, ::ui::has_dialog).unwrap_or(false);
            run.d.ok(&format!("{server}: Expand shows the docs in a dialog"), open, "");
            run.d.shot(&format!("docs-dialog-{server}"), Some(Bounds::new(point(px(0.), px(0.)), size(px(1400.), px(900.)))), cx).await;
            run.d.with_window(cx, ::ui::close_dialog);
            run.d.frames(200, cx).await;
        }
        run.d.key(53, "\u{1b}", 0);
        run.on_editor(cx, |e, _, cx| e.hover_at_for_test(0, cx));
        run.d.frames(100, cx).await;
    }
    // Math in docs: display formulas drawn, inline ones as Unicode, named links resolved.
    if found("ty") && run.open("Docs/maths.py", cx).await {
        let text = run.disk("Docs/maths.py");
        let at = text.rfind("normal(3").unwrap_or(0) + 1;
        let mut doc = None;
        for _ in 0..12 {
            run.on_editor(cx, |e, _, cx| e.hover_at_for_test(at, cx));
            if run
                .d
                .until(5_000, cx, |cx| run.on_editor(cx, |e, _, _| e.hover_doc_full_for_test().is_some()).unwrap_or(false))
                .await
                .is_some()
            {
                doc = run.on_editor(cx, |e, _, _| e.hover_doc_full_for_test()).flatten();
                break;
            }
        }
        let blocks = doc.as_ref().map(|d| d.body.clone()).unwrap_or_default();
        let display = blocks.iter().any(|b| matches!(b, hover_docs::Block::Math(m) if m.contains("\\mathcal{N}")));
        let inline = blocks
            .iter()
            .any(|b| matches!(b, hover_docs::Block::Paragraph(p) if p.iter().any(|i| matches!(i, hover_docs::Inline::Math(_)))));
        let linked = blocks.iter().any(|b| matches!(b, hover_docs::Block::Paragraph(p) if p.iter().any(|i| matches!(i, hover_docs::Inline::Link(l) if matches!(&l.target, hover_docs::LinkTarget::Web(u) if u.contains("Normal_distribution"))))));
        run.d.ok(
            "ty: a docstring's math shows as math (a formula block, inline math) and its named link links",
            display && inline && linked,
            format!("{blocks:?}"),
        );
        run.d.frames(300, cx).await;
        run.shot("docs-math", cx).await;
        run.on_editor(cx, |e, window, cx| e.expand_docs(window, cx));
        run.d.frames(400, cx).await;
        run.d.shot("docs-math-dialog", Some(Bounds::new(point(px(0.), px(0.)), size(px(1400.), px(900.)))), cx).await;
        run.d.with_window(cx, ::ui::close_dialog);
        run.d.frames(200, cx).await;
    }
    // Hover timing with real pointer moves, as VS Code and Zed time it.
    if found("ty") && run.open("Docs/sample.py", cx).await {
        let text = run.disk("Docs/sample.py");
        let google = text.rfind("google(1").unwrap_or(0);
        let rest = text.rfind("rest(\"x").unwrap_or(0);
        let line_end = text[google..].find('\n').map_or(google, |i| google + i);
        let at =
            |offset: usize, run: &Run, cx: &mut AsyncApp| run.on_editor(cx, |e, _, cx| e.point_for_offset_for_test(offset, cx)).flatten();
        let move_to = |p: Point<Pixels>, run: &Run, cx: &mut AsyncApp| {
            run.d.with_window(cx, |window, cx| {
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent { position: p, pressed_button: None, modifiers: Modifiers::default() }),
                    cx,
                )
            });
        };
        let shown = |run: &Run, cx: &mut AsyncApp| run.on_editor(cx, |e, _, _| e.hover_offset_for_test()).flatten();
        // The lines in view, the pointer starting off them.
        run.caret(text.len().saturating_sub(1), cx);
        run.d.frames(200, cx).await;
        run.d.key(53, "\u{1b}", 0);
        // Blank space past a line's end: no hover.
        if let Some(p) = at(line_end, run, cx) {
            move_to(point(p.x + px(120.), p.y), run, cx);
            run.d.frames(900, cx).await;
            let none = shown(run, cx).is_none();
            run.d.ok("resting on blank space past a line's end shows no hover", none, format!("{:?}", shown(run, cx)));
        }
        if let (Some(g), Some(r)) = (at(google + 2, run, cx), at(rest + 1, run, cx)) {
            // A word: its hover after the delay.
            move_to(g, run, cx);
            let opened = run.d.until(8_000, cx, |cx| shown(run, cx).is_some()).await;
            run.d.ok("resting on a name shows its hover", opened.is_some(), format!("{opened:?}"));
            let first = shown(run, cx);
            // Crossing another word briefly (under the hiding delay) and back keeps it.
            move_to(r, run, cx);
            run.d.frames(120, cx).await;
            move_to(g, run, cx);
            run.d.frames(500, cx).await;
            run.d.ok(
                "passing over another name for a moment keeps the hover",
                shown(run, cx) == first,
                format!("{:?} then {:?}", first, shown(run, cx)),
            );
            // Resting on another word: the old one closes after the grace, the new one waits its own delay.
            move_to(r, run, cx);
            run.d.frames(200, cx).await;
            let kept = shown(run, cx) == first;
            run.d.frames(250, cx).await;
            let closed = shown(run, cx).is_none();
            let switched = run.d.until(8_000, cx, |cx| shown(run, cx).is_some_and(|o| Some(o) != first)).await;
            run.d.ok(
                "resting on another name: the hover stays for the grace, closes, then the new one shows",
                kept && closed && switched.is_some(),
                format!("kept {kept}, closed {closed}, switched {switched:?}"),
            );
        }
        run.d.key(53, "\u{1b}", 0);
    }
    // Completion docs and the parameter hint, in Python.
    if found("ty") && run.open("Docs/sample.py", cx).await {
        let end = run.disk("Docs/sample.py").len();
        run.caret(end, cx);
        run.d.type_text("goo");
        run.d.frames(100, cx).await;
        run.d.key(49, " ", CTRL);
        let shown = run.d.until(15_000, cx, |cx| run.on_editor(cx, |e, _, _| e.popup_docs_for_test().0).unwrap_or(false)).await.is_some();
        run.d.ok("the completion list shows the selected item's docs", shown, "");
        run.d.frames(300, cx).await;
        run.shot("docs-completion", cx).await;
        run.d.key(36, "\r", 0);
        run.d.frames(100, cx).await;
        run.d.key(25, "(", SHIFT);
        let hinted = run.d.until(15_000, cx, |cx| run.on_editor(cx, |e, _, _| e.popup_docs_for_test().1).unwrap_or(false)).await.is_some();
        run.d.ok("the parameter hint shows the function's docs", hinted, "");
        run.d.frames(300, cx).await;
        run.shot("docs-signature", cx).await;
    }
}

/// Squiggles and suggestions while typing (docs/research/typing-feedback.md):
/// a half-typed name isn't underlined until typing pauses (or the word
/// ends); names in comments don't open the list; Escape keeps it closed for
/// the rest of the word; backspace never opens it and closes it when the
/// word is gone.
async fn typing_feedback(run: &mut Run, cx: &mut AsyncApp) {
    let vault = run.vault.clone();
    let _ = cx.update(|cx| service::servers(&vault, cx, |_| {}));
    run.d.until(20_000, cx, |cx| cx.update(|cx| service::servers(&vault, cx, |_| {}).is_some())).await;
    let servers = cx.update(|cx| service::servers(&vault, cx, |_| {})).unwrap_or_default();
    if !servers.iter().any(|s| s.id == "ty" && s.available) {
        run.d.skip("typing feedback", "ty isn't installed");
        return;
    }
    if !run.open("Docs/typing.py", cx).await {
        run.d.ok("typing.py opens", false, "");
        return;
    }
    let document = run.code(cx).and_then(|c| cx.update(|cx| c.read(cx).document()));
    let Some(document) = document else { return };
    // The server is up: `os.` lists completions.
    let end = run.disk("Docs/typing.py").len();
    run.caret(end, cx);
    run.d.until(30_000, cx, |cx| cx.update(|cx| document.read(cx).server.status == code_lsp::Status::Ready)).await;
    let at_word = |cx: &mut AsyncApp, word: &str| {
        cx.update(|cx| {
            let d = document.read(cx);
            let text = d.text().to_string();
            let Some(start) = text.rfind(word) else { return false };
            d.problems.iter().any(|p| p.start <= start + word.len() && start <= p.end)
        })
    };
    // 1. A half-typed name: no squiggle while typing or just after, then it shows.
    slow_type(run, "print(undefined_nam", cx).await;
    let typed_at = Instant::now();
    let mut early = false;
    let mut seen = Vec::new();
    // `slow_type` waited 90 ms after the last key; the hold lasts 500 ms.
    while typed_at.elapsed() < Duration::from_millis(330) {
        if at_word(cx, "undefined_nam") && !early {
            early = true;
            seen = cx.update(|cx| {
                document.read(cx).problems.iter().map(|p| format!("{}..{} {}", p.start, p.end, p.message)).collect::<Vec<_>>()
            });
        }
        run.d.frames(30, cx).await;
    }
    let held = cx.update(|cx| document.read(cx).held_for_test());
    let shown = run.d.until(6_000, cx, |cx| at_word(cx, "undefined_nam")).await;
    run.d.ok(
        "a half-typed name isn't underlined until typing pauses, then it is",
        !early && shown.is_some(),
        format!("early {early} {seen:?}, held {held}, shown after {shown:?}"),
    );
    run.d.frames(200, cx).await;
    run.shot("typing-settled", cx).await;
    // 2. Ending the word shows held problems at once.
    run.d.type_text("e");
    run.d.frames(350, cx).await;
    let before = at_word(cx, "undefined_name");
    run.d.type_text(")");
    run.d.frames(60, cx).await;
    let held_after = cx.update(|cx| document.read(cx).held_for_test());
    run.d.ok("typing a bracket ends the word: nothing stays held", held_after == 0, format!("held {held_after} (shown before {before})"));
    run.d.type_text("\n");
    run.d.frames(300, cx).await;
    // 3. Names in comments don't open the list.
    let listed = |run: &Run, cx: &mut AsyncApp| {
        run.on_editor(cx, |e, _, _| e.completion_labels_for_test().is_some_and(|l| !l.is_empty())).unwrap_or(false)
    };
    slow_type(run, "# pri", cx).await;
    run.d.frames(700, cx).await;
    let in_comment = listed(run, cx);
    run.d.ok("typing a name in a comment opens no suggestions", !in_comment, "");
    run.d.type_text("\n");
    run.d.frames(200, cx).await;
    // 4. In code it opens; Escape keeps it closed for the rest of the word.
    slow_type(run, "pri", cx).await;
    let opened = run.d.until(5_000, cx, |cx| listed(run, cx)).await.is_some();
    run.d.ok("typing a name opens suggestions", opened, "");
    run.d.key(53, "\u{1b}", 0);
    run.d.frames(100, cx).await;
    slow_type(run, "n", cx).await;
    run.d.frames(600, cx).await;
    let reopened = listed(run, cx);
    run.d.ok("after Escape, typing on in the same word doesn't reopen them", !reopened, "");
    // 5. Backspace never opens a closed list; deleting the word closes an open one.
    for _ in 0..4 {
        run.d.key(51, "\u{7f}", 0);
        run.d.frames(60, cx).await;
    }
    run.d.frames(600, cx).await;
    let after_backspace = listed(run, cx);
    run.d.ok("backspace doesn't open suggestions", !after_backspace, "");
    slow_type(run, "pri", cx).await;
    let open_again = run.d.until(5_000, cx, |cx| listed(run, cx)).await.is_some();
    for _ in 0..3 {
        run.d.key(51, "\u{7f}", 0);
        run.d.frames(60, cx).await;
    }
    run.d.frames(300, cx).await;
    let closed = !listed(run, cx);
    run.d.ok(
        "deleting the typed word closes the suggestions it opened",
        open_again && closed,
        format!("opened {open_again}, closed {closed}"),
    );
    run.d.key(53, "\u{1b}", 0);
    // Suggestions as you type off (the language menu): typing opens none, ⌃Space still does.
    cx.update(service::toggle_suggestions);
    run.d.type_text("\n");
    slow_type(run, "pri", cx).await;
    run.d.frames(600, cx).await;
    let quiet = !listed(run, cx);
    run.d.key(49, " ", CTRL);
    let invoked = run.d.until(5_000, cx, |cx| listed(run, cx)).await.is_some();
    run.d.ok(
        "with suggestions as you type off, typing opens none and ⌃Space still does",
        quiet && invoked,
        format!("quiet {quiet}, invoked {invoked}"),
    );
    run.d.key(53, "\u{1b}", 0);
    // Servers off too: the file's own words follow the same switch.
    cx.update(service::toggle);
    run.d.frames(300, cx).await;
    run.d.type_text("\n");
    slow_type(run, "pri", cx).await;
    run.d.frames(600, cx).await;
    let words_quiet = !listed(run, cx);
    run.d.key(53, "\u{1b}", 0);
    cx.update(service::toggle_suggestions);
    run.d.type_text("\n");
    slow_type(run, "pri", cx).await;
    let words_open = run.d.until(3_000, cx, |cx| listed(run, cx)).await.is_some();
    run.d.ok(
        "with servers off, word suggestions follow suggestions as you type",
        words_quiet && words_open,
        format!("quiet while off {words_quiet}, open while on {words_open}"),
    );
    run.d.key(53, "\u{1b}", 0);
    cx.update(service::toggle);
    run.d.frames(300, cx).await;
    popups_clear_the_line(run, cx).await;
    // A whole line selected upward (Shift+↑ from the next line's start).
    if run.open("Docs/typing.py", cx).await {
        let text = run.disk("Docs/typing.py");
        let (line2, line3) = (text.find("t = ").unwrap_or(0), text.find("t.dtype").unwrap_or(0));
        run.caret(line3, cx);
        run.d.key(126, "\u{F700}", SHIFT);
        run.d.frames(300, cx).await;
        run.shot("select-up", cx).await;
        run.caret(line2, cx);
        run.d.key(125, "\u{F701}", SHIFT);
        run.d.frames(300, cx).await;
        run.shot("select-down", cx).await;
        // Closing the tab on unsaved edits asks Save, Don't Save or Cancel;
        // Cancel (as Escape) keeps the tab and its edits.
        run.d.type_text("x");
        run.d.frames(100, cx).await;
        if let Some(id) = run.d.read(cx, |ws, _| ws.active_pane()) {
            let close_id = id.clone();
            run.d.act(cx, move |ws, window, cx| ws.close(&close_id, window, cx));
            run.d.frames(400, cx).await;
            let asked = run.d.with_window(cx, ::ui::has_dialog).unwrap_or(false);
            let focus = run.d.with_window(cx, |window, cx| run.editor_focus_for_test(window, cx)).flatten();
            run.d.ok(
                "a dialog taking focus closes the editor's suggestions",
                focus.is_some_and(|(_, listed)| !listed),
                format!("{focus:?}"),
            );
            run.d.shot("close-unsaved", Some(Bounds::new(point(px(0.), px(0.)), size(px(1400.), px(900.)))), cx).await;
            run.d.key(53, "\u{1b}", 0);
            run.d.frames(300, cx).await;
            let kept = run.d.read(cx, |ws, _| ws.code(&id).is_some());
            run.d.ok(
                "closing a tab with unsaved edits asks first, and Cancel keeps the tab",
                asked && kept,
                format!("asked {asked}, kept {kept}"),
            );
            if let Some(code) = run.code(cx) {
                cx.update(|cx| code.update(cx, |code, cx| code.revert(cx)));
            }
        }
    }
}

/// The suggestions, their docs and the parameter hint never cover the line
/// being typed: at the bottom of the view they open above it, at the top
/// below it.
async fn popups_clear_the_line(run: &mut Run, cx: &mut AsyncApp) {
    if !run.open("Docs/bottom.py", cx).await {
        return;
    }
    let overlaps = |a: Bounds<Pixels>, b: Bounds<Pixels>| a.top() < b.bottom() - px(0.5) && b.top() < a.bottom() - px(0.5);
    let listed = |run: &Run, cx: &mut AsyncApp| {
        run.on_editor(cx, |e, _, _| e.completion_labels_for_test().is_some_and(|l| !l.is_empty())).unwrap_or(false)
    };
    for (place, at_end) in [("the bottom", true), ("the top", false)] {
        let text = run.disk("Docs/bottom.py");
        let offset = if at_end { text.len() } else { text.find('\n').map_or(0, |i| i + 1) };
        run.caret(offset, cx);
        run.d.frames(200, cx).await;
        if !at_end {
            run.d.type_text("\n");
            run.d.key(126, "\u{F700}", 0);
        }
        slow_type(run, "pri", cx).await;
        run.d.until(6_000, cx, |cx| listed(run, cx)).await;
        run.d.frames(400, cx).await;
        let (list, docs, _, line) = run.on_editor(cx, |e, _, cx| e.popup_bounds_for_test(cx)).unwrap_or_default();
        let clear = list.zip(line).is_some_and(|(l, line)| !overlaps(l, line)) && docs.zip(line).is_none_or(|(d, line)| !overlaps(d, line));
        run.d.ok(
            &format!("at {place} of the view, the suggestions and their docs don't cover the line"),
            clear,
            format!("list {list:?} docs {docs:?} line {line:?}"),
        );
        run.shot(&format!("popups-{}", if at_end { "bottom" } else { "top" }), cx).await;
        run.d.key(53, "\u{1b}", 0);
        slow_type(run, "nt(", cx).await;
        run.d.until(6_000, cx, |cx| run.on_editor(cx, |e, _, cx| e.popup_bounds_for_test(cx).2.is_some()).unwrap_or(false)).await;
        run.d.frames(300, cx).await;
        let (_, _, hint, line) = run.on_editor(cx, |e, _, cx| e.popup_bounds_for_test(cx)).unwrap_or_default();
        let clear = hint.zip(line).is_some_and(|(h, line)| !overlaps(h, line));
        run.d.ok(
            &format!("at {place} of the view, the parameter hint doesn't cover the line"),
            clear,
            format!("hint {hint:?} line {line:?}"),
        );
        run.d.key(53, "\u{1b}", 0);
        run.d.frames(100, cx).await;
    }
}

/// Types `text` a key at a time, 90 ms apart, as a person does.
async fn slow_type(run: &Run, text: &str, cx: &mut AsyncApp) {
    for ch in text.chars() {
        run.d.type_text(&ch.to_string());
        run.d.frames(90, cx).await;
    }
}
