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
//! unreadable file's banner), checks autosave and
//! CRLF, the `openCodeInApplet` switch, Settings → Code, and, when the
//! servers are installed, Pyright's and clangd's problems, hover,
//! completion and go to definition (skipped with a note otherwise). It
//! measures typing and scrolling, and with `NOTOLIBRA_CODE_TEST=perf` a 5 MB
//! file. Pictures go beside the capture path (`native-code-<state>.png`,
//! the pane alone) for `scripts/native-editor/capture-electron-code.mjs`'s.

use super::{CodeEditor, CodePane, Command, service};
use crate::capture::mac;
use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-code-test-{}", std::process::id()))
}

const TWO_SUM: &str = "import os\n\n\ndef two_sum(nums: list[int], target: int) -> list[int]:\n    \"\"\"Return the indices of the two numbers that add up to target.\"\"\"\n    seen: dict[int, int] = {}\n    for i, n in enumerate(nums):\n        # The number that completes the pair.\n        if target - n in seen:\n            return [seen[target - n], i]\n        seen[n] = i\n    return []\n\n\nprint(two_sum([2, 7, 11, 15], 9))\n";
const TYPES: &str = "import os\n\n\ndef greet(name: str) -> str:\n    return \"Hello, \" + name\n\n\ncount: int = greet(\"x\")\nos.pa\n";
const MAIN_C: &str = "#include <stdio.h>\n\nint add(int a, int b) { return a + b; }\n\nint main(void) {\n    int x = undefined_name;\n    printf(\"%d\\n\", add(x, 1));\n    return 0;\n}\n";
const APP_TS: &str = "interface Point {\n  x: number;\n  y: number;\n}\n\nexport function distance(a: Point, b: Point): number {\n  // Pythagoras.\n  return Math.hypot(a.x - b.x, a.y - b.y);\n}\n\nconst origin: Point = { x: 0, y: 0 };\nconsole.log(distance(origin, { x: 3, y: 4 }), `done`);\n";
const LIB_RS: &str = "/// A point.\n#[derive(Debug, Clone, Copy)]\npub struct Point {\n    pub x: f64,\n    pub y: f64,\n}\n\nimpl Point {\n    pub fn distance(self, other: Point) -> f64 {\n        ((self.x - other.x).powi(2) + (self.y - other.y).powi(2)).sqrt()\n    }\n}\n\nfn main() {\n    let p = Point { x: 3.0, y: 4.0 };\n    println!(\"{}\", p.distance(Point { x: 0.0, y: 0.0 }));\n}\n";
const MAIN_GO: &str = "package main\n\nimport \"fmt\"\n\n// Greet says hello.\nfunc Greet(name string) string {\n\treturn \"Hello, \" + name\n}\n\nfunc main() {\n\tfmt.Println(Greet(\"world\"), len(\"x\"))\n}\n";
const NOTE: &str = "# Interview prep\n\nToday: [[two_sum.py]] and [the C one](Code/main.c).\n";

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
    write("Code/run.sh", "#!/usr/bin/env bash\necho hi\n");
    write("Scripts/data.json", "{\"name\": \"x\", \"items\": [1, 2, true, null]}\n");
    write("Interview prep.md", NOTE);
    if std::env::var("NOTOLIBRA_CODE_TEST").as_deref() == Ok("perf") {
        let unit = "def greet(name: str) -> str:\n    \"\"\"Say hello.\"\"\"\n    # A comment.\n    return f\"Hello, {name}!\" + str(42)\n\n";
        write("Code/large.py", &unit.repeat(5_000_000 / unit.len()));
    }
    vault
}

/// Real key events, with US keyboard key codes.
pub fn key_code(ch: char) -> Option<(u16, bool)> {
    let lower = ch.to_ascii_lowercase();
    let letter = match lower {
        'a' => 0, 's' => 1, 'd' => 2, 'f' => 3, 'h' => 4, 'g' => 5, 'z' => 6, 'x' => 7, 'c' => 8, 'v' => 9, 'b' => 11, 'q' => 12,
        'w' => 13, 'e' => 14, 'r' => 15, 'y' => 16, 't' => 17, 'o' => 31, 'u' => 32, 'i' => 34, 'p' => 35, 'l' => 37, 'j' => 38,
        'k' => 40, 'n' => 45, 'm' => 46,
        _ => u16::MAX,
    };
    if letter != u16::MAX {
        return Some((letter, ch.is_ascii_uppercase()));
    }
    Some(match ch {
        '1' => (18, false), '2' => (19, false), '3' => (20, false), '4' => (21, false), '5' => (23, false), '6' => (22, false),
        '7' => (26, false), '8' => (28, false), '9' => (25, false), '0' => (29, false), '=' => (24, false), '-' => (27, false),
        ']' => (30, false), '[' => (33, false), '\'' => (39, false), ';' => (41, false), '\\' => (42, false), ',' => (43, false),
        '/' => (44, false), '.' => (47, false), '`' => (50, false), ' ' => (49, false),
        '!' => (18, true), '@' => (19, true), '#' => (20, true), '$' => (21, true), '%' => (23, true), '^' => (22, true),
        '&' => (26, true), '*' => (28, true), '(' => (25, true), ')' => (29, true), '_' => (27, true), '+' => (24, true),
        '{' => (33, true), '}' => (30, true), '|' => (42, true), ':' => (41, true), '"' => (39, true), '<' => (43, true),
        '>' => (47, true), '?' => (44, true), '~' => (50, true),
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
    pub fn new(tag: &'static str, workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) -> Option<Driver> {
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

    pub fn act<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut PaneWorkspace, &mut Window, &mut Context<PaneWorkspace>) -> R) -> Option<R> {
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
        let image: anyhow::Result<image::RgbaImage> = self.window.update(cx, |_, window, _| window.render_to_image()).map_err(anyhow::Error::from).and_then(|r| r);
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
    format!("p50 {:.2} / p95 {:.2} / max {:.2} ms ({} samples)", percentile(samples, 0.5), percentile(samples, 0.95), percentile(samples, 1.), samples.len())
}

struct Run {
    d: Driver,
    vault: PathBuf,
}

impl Run {
    fn code(&self, cx: &mut AsyncApp) -> Option<Entity<CodePane>> {
        self.d.read(cx, |ws, _| ws.active_pane().and_then(|id| ws.code(&id)))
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
        self.d.until(3000, cx, |cx| self.code(cx).is_some_and(|code| cx.update(|cx| code.read(cx).path() == Some(name.as_str()) && code.read(cx).editor().is_some()))).await.is_some()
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
    start_page(&mut run, cx).await;
    editing(&mut run, cx).await;
    find_and_lines(&mut run, cx).await;
    disk(&mut run, cx).await;
    links_and_settings(&mut run, cx).await;
    languages(&mut run, cx).await;
    latency(&mut run, cx).await;
    shots(&mut run, cx).await;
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
    let shown = run.d.until(3000, cx, |cx| run.code(cx).is_some_and(|code| cx.update(|cx| code.read(cx).start().is_some()))).await.is_some();
    let (_, kind, resource) = run.d.active(cx);
    run.d.ok("the launcher's Code applet opens the start page in its tab", shown && kind == "code" && resource.is_none(), format!("{kind} {resource:?}"));
    let start = run.code(cx).and_then(|code| cx.update(|cx| code.read(cx).start()));
    let listed = run.d.until(3000, cx, |cx| start.as_ref().is_some_and(|s| cx.update(|cx| s.read(cx).files_for_test().len() >= 7))).await.is_some();
    let files = start.as_ref().map(|s| cx.update(|cx| s.read(cx).files_for_test().to_vec())).unwrap_or_default();
    run.d.ok("the start page lists the vault's code files", listed && files.contains(&"Code/two_sum.py".to_owned()) && files.contains(&"Scripts/data.json".to_owned()) && !files.iter().any(|f| f.ends_with(".md")), format!("{files:?}"));
    run.d.frames(300, cx).await;
    run.shot("start", cx).await;
    // A new file in the Code folder, with a subfolder, from Java's template.
    if let Some(start) = &start {
        run.d.with_window(cx, |window, cx| start.update(cx, |s, cx| {
            s.set_for_test("Interview Prep/Solution", "java", window, cx);
            s.create(cx);
        }));
    }
    let created = run.vault.join("Code/Interview Prep/Solution.java");
    let opened = run.d.until(3000, cx, |cx| run.code(cx).is_some_and(|code| cx.update(|cx| code.read(cx).path() == Some("Code/Interview Prep/Solution.java")))).await.is_some();
    let template = std::fs::read_to_string(&created).unwrap_or_default();
    run.d.ok("Create writes the file from its template in the Code folder", template == "class Main {\n    public static void main(String[] args) {\n        \n    }\n}\n", format!("{template:?}"));
    run.d.frames(200, cx).await;
    let position = run.editor(cx).map(|e| cx.update(|cx| e.read(cx).position()));
    run.d.ok("the new file opens in the start page's tab at the template's cursor", opened && position == Some((3, 9, 0)), format!("{opened} {position:?}"));
    // An existing file is never replaced.
    let _ = run.d.act(cx, |ws, window, cx| ws.open_code_start(None, window, cx));
    run.d.frames(200, cx).await;
    let start = run.code(cx).and_then(|code| cx.update(|cx| code.read(cx).start()));
    if let Some(start) = &start {
        run.d.with_window(cx, |window, cx| start.update(cx, |s, cx| {
            s.set_for_test("Interview Prep/Solution", "java", window, cx);
            s.create(cx);
        }));
    }
    let error = start.as_ref().and_then(|s| cx.update(|cx| s.read(cx).error_for_test().map(str::to_owned)));
    run.d.ok("an existing file is never replaced", error.as_deref().is_some_and(|e| e.contains("already exists")), format!("{error:?}"));
}

async fn editing(run: &mut Run, cx: &mut AsyncApp) {
    let opened = run.open("Code/two_sum.py", cx).await;
    run.d.ok("Files opens a Python file in a Code pane", opened && run.text(cx) == TWO_SUM, "not opened");
    // Colours: tree-sitter's captures in the theme's syntax colours.
    let editor = run.editor(cx);
    let coloured = run.d.until(3000, cx, |cx| {
        let Some(editor) = &editor else { return false };
        let tokens = run.d.window.update(cx, |_, _, cx| editor.update(cx, |e, cx| e.tokens_for_test(cx))).unwrap_or_default();
        let style = |text: &str| tokens.iter().find(|(t, _)| t == text).map(|(_, s)| *s);
        style("def") == Some(code_syntax::Style { color: code_syntax::Color::Keyword, italic: false })
            && style("# The number that completes the pair.") == Some(code_syntax::Style { color: code_syntax::Color::Comment, italic: true })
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
    run.d.ok("Enter after a colon indents and a bracket closes itself", text.ends_with("def check(x):\n    return (x)"), format!("{:?}", &text[text.len().saturating_sub(40)..]));
    run.d.type_text(")");
    let text = run.text(cx);
    run.d.ok("typing the closer steps over it", text.ends_with("return (x)") && run.on_editor(cx, |e, _, _| e.primary().head) == Some(text.len()), format!("{:?}", &text[text.len().saturating_sub(20)..]));
    // Backspace takes an empty pair; a quote pairs.
    run.d.type_text(" + [");
    run.d.key(51, "\u{7f}", 0);
    run.d.type_text(" + \"a");
    let text = run.text(cx);
    run.d.ok("Backspace removes an empty pair and quotes pair", text.ends_with("return (x) +  + \"a\""), format!("{:?}", &text[text.len().saturating_sub(24)..]));
    // Autosave: 400 ms after typing settles.
    let saved = run.d.until(3000, cx, |cx| run.disk("Code/two_sum.py") == run.text(cx)).await;
    run.d.ok("edits autosave", saved.is_some(), "not saved");
    if let Some(saved) = saved {
        log::info!("code: saved {saved:?} after the last key");
    }
    // Undo, as this pane's own history.
    for _ in 0..6 {
        run.d.key(6, "z", CMD);
    }
    run.d.frames(50, cx).await;
    let text = run.text(cx);
    run.d.ok("⌘Z undoes the pane's edits", text.len() < TWO_SUM.len() + 30 && text.starts_with(TWO_SUM), format!("{:?}", &text[TWO_SUM.len().min(text.len())..]));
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
    run.d.ok("Replace All replaces every match as one step", text.matches("visited").count() == 4 && !text.contains("seen"), format!("{}", text.matches("visited").count()));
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
    run.d.ok("⌘D adds the next occurrence and typing edits both", cursors == 2 && text.matches("values").count() == 2, format!("{cursors} cursors, {}", text.matches("values").count()));
    run.d.key(53, "\u{1b}", 0);
    // ⌥↓ moves the line; ⇧⌘K deletes it.
    run.caret(0, cx);
    run.d.key(125, "\u{F701}", ALT);
    let moved = run.text(cx).starts_with("\nimport os");
    run.d.key(40, "k", CMD | SHIFT);
    run.d.ok("⌥↓ moves a line and ⇧⌘K deletes it", moved && !run.text(cx).contains("import os"), "differs");
    for _ in 0..10 {
        run.d.key(6, "z", CMD);
    }
    run.d.frames(30, cx).await;
    run.d.ok("and they undo", run.text(cx) == TWO_SUM, "differs");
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
    run.d.ok("a clean file follows the disk and the cursor stays put", clean && reloaded && head == at + 5, format!("clean {clean}, {reloaded} head {head} (want {}): {:?}", at + 5, run.text(cx)));
    // Unsaved edits and a disk change elsewhere: they merge in the file's
    // text CRDT, with no banner, and autosave writes the merged text.
    let file = run.vault.join("Code/two_sum.py");
    run.d.type_text("#");
    std::fs::write(&file, TWO_SUM).unwrap();
    let unreadable = |cx: &mut AsyncApp| document.as_ref().is_some_and(|d| cx.update(|cx| d.read(cx).unreadable.is_some()));
    let merged = TWO_SUM.replacen("print", "#print", 1);
    let shown = run.d.until(4000, cx, |cx| run.text(cx) == merged).await.is_some();
    let saved = run.d.until(3000, cx, |_| run.disk("Code/two_sum.py") == merged).await.is_some();
    let banner = unreadable(cx);
    run.d.ok("a disk change under unsaved edits merges with them, and the merge saves", shown && saved && !banner, format!("shown {shown}, saved {saved}, banner {banner}: {:?}", run.text(cx).lines().next()));
    run.shot("merged", cx).await;
    // Both sides changed the same words: both sides' text is kept.
    run.caret("import os".len(), cx);
    run.d.type_text(", re");
    std::fs::write(&file, merged.replacen("import os", "import sys", 1)).unwrap();
    let both = merged.replacen("import os", "import sys, re", 1);
    let shown = run.d.until(4000, cx, |cx| run.text(cx) == both).await.is_some();
    let saved = run.d.until(3000, cx, |_| run.disk("Code/two_sum.py") == both).await.is_some();
    run.d.ok("overlapping edits keep both sides' text (typed after a word the disk replaced)", shown && saved && !unreadable(cx), format!("{:?}", run.text(cx).lines().next()));
    // A file whose new text can't be read: the one banner left; Keep my
    // edits writes this version over it.
    std::fs::write(&file, [0xff, 0xfe, b'x', b'\n']).unwrap();
    let banner = run.d.until(4000, cx, |cx| unreadable(cx)).await.is_some();
    run.d.frames(300, cx).await;
    let untouched = std::fs::read(&file).ok() == Some(vec![0xff, 0xfe, b'x', b'\n']);
    run.d.ok("a file that isn't UTF-8 any more shows the banner and isn't saved over", banner && untouched && run.text(cx) == both, format!("banner {banner}, untouched {untouched}"));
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
    run.d.ok("undo and redo after a disk change take back and restore only the pane's typing", undone && redone, format!("{:?}", run.text(cx).lines().nth(4)));
    std::fs::write(&file, TWO_SUM).unwrap();
    run.on_editor(cx, |editor, _, cx| {
        let len = editor.rope().len_bytes();
        editor.set_selection_for_test(len - 1, len, cx);
    });
    run.d.key(51, "\u{7f}", 0);
    let back = run.d.until(4000, cx, |_| run.disk("Code/two_sum.py") == TWO_SUM).await.is_some() && run.d.until(2000, cx, |cx| run.text(cx) == TWO_SUM).await.is_some();
    run.d.ok("set back", back, format!("{:?}", run.text(cx)));
    // CRLF stays CRLF.
    if run.open("Code/crlf.py", cx).await {
        run.caret(5, cx);
        run.d.type_text("0");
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
    let followed = run.d.until(3000, cx, |cx| run.code(cx).is_some_and(|c| cx.update(|cx| c.read(cx).path() == Some("Code/two_sum.py")))).await.is_some();
    run.d.ok("a wiki link to a code file opens it in the Code applet", followed, "not opened");
    run.d.act(cx, |ws, window, cx| ws.open_file(&note, true, window, cx));
    run.d.frames(200, cx).await;
    let notes = run.d.read(cx, |ws, _| ws.active_pane().and_then(|id| ws.note(&id)));
    if let Some(notes) = &notes {
        run.d.with_window(cx, |window, cx| notes.update(cx, |n, cx| n.follow_for_test("Code/main.c", window, cx)));
    }
    let followed = run.d.until(3000, cx, |cx| run.code(cx).is_some_and(|c| cx.update(|cx| c.read(cx).path() == Some("Code/main.c")))).await.is_some();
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
    run.d.ok("with the setting off, code files open in the system's app (a script is revealed)", opened && revealed && before == after, format!("{log:?}"));
    let _ = cx.update(|cx| crate::appearance::save("openCodeInApplet", note_model::settings::SettingValue::Bool(true), cx));

    // Settings → Code.
    cx.update(|cx| crate::settings_dialog::open_at(crate::settings_dialog::Category::Code, cx));
    run.d.frames(1500, cx).await;
    let category = run.d.with_window(cx, |window, cx| crate::settings_dialog::dialog_in(window, cx).map(|d| d.read(cx).category())).flatten();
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
    run.d.ok("Settings → Code lists the six servers", listed && servers.len() == 6, format!("{}", servers.len()));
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
        let list = document.as_ref().map(|d| cx.update(|cx| d.read(cx).problems.iter().map(|p| (p.message.clone(), p.start, p.end)).collect::<Vec<_>>())).unwrap_or_default();
        run.d.ok("Pyright's type error is underlined and counted", problems.is_some() && list.iter().any(|(m, _, _)| m.contains("not assignable")), format!("{list:?}"));
        log::info!("code: Pyright's first problems {:?} after opening", started.elapsed());
        run.d.frames(300, cx).await;
        run.shot("diagnostics", cx).await;
        // Hover over the problem: its message.
        if let Some((_, start, _)) = list.iter().find(|(m, _, _)| m.contains("not assignable")) {
            let at = *start + 1;
            run.on_editor(cx, |e, _, cx| e.hover_at_for_test(at, cx));
            let hovered = run.d.until(10_000, cx, |cx| run.on_editor(cx, |e, _, _| e.hover_for_test().is_some()).unwrap_or(false)).await.is_some();
            let hover = run.on_editor(cx, |e, _, _| e.hover_for_test()).flatten();
            run.d.ok("hovering a problem shows it and the server's description", hovered && hover.as_ref().is_some_and(|(p, i)| !p.is_empty() && i.is_some()), format!("{hover:?}"));
            run.d.frames(200, cx).await;
            run.shot("hover", cx).await;
        }
        // Completion: `os.pa` at the end, then ⌃Space.
        let end = TYPES.len() - 1;
        run.caret(end, cx);
        run.d.key(49, " ", CTRL);
        let listed = run.d.until(15_000, cx, |cx| run.on_editor(cx, |e, _, _| e.completion_labels_for_test().is_some_and(|l| !l.is_empty())).unwrap_or(false)).await.is_some();
        let labels = run.on_editor(cx, |e, _, _| e.completion_labels_for_test()).flatten().unwrap_or_default();
        run.d.ok("⌃Space completes os.pa with path, ranked first", listed && labels.first().is_some_and(|l| l == "path"), format!("{:?}", labels.iter().take(5).collect::<Vec<_>>()));
        run.d.frames(200, cx).await;
        run.shot("completion", cx).await;
        run.d.key(36, "\r", 0);
        run.d.frames(50, cx).await;
        let text = run.text(cx);
        run.d.ok("Enter accepts the suggestion", text.ends_with("os.path\n"), format!("{:?}", &text[text.len().saturating_sub(12)..]));
        // Typing a name opens completion by itself.
        run.d.type_text("\ngre");
        let auto = run.d.until(10_000, cx, |cx| run.on_editor(cx, |e, _, _| e.completion_labels_for_test().is_some_and(|l| l.iter().any(|l| l == "greet"))).unwrap_or(false)).await.is_some();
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
        run.d.ok("the status bar's server is Pyright, ready", state.as_ref().is_some_and(|s| s.server.as_deref() == Some("Pyright") && s.status == code_lsp::Status::Ready), format!("{state:?}"));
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
        let list = document.as_ref().map(|d| cx.update(|cx| d.read(cx).problems.iter().map(|p| p.message.clone()).collect::<Vec<_>>())).unwrap_or_default();
        run.d.ok("clangd's undeclared identifier is a problem", problems.is_some() && list.iter().any(|m| m.contains("undefined_name")), format!("{list:?}"));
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
    run.d.ok("typing stays under a frame at the median, with no stall", percentile(&samples, 0.5) < 16. && percentile(&samples, 1.) < 100., stats(&samples));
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
    let coloured = run.d.until(20_000, cx, |cx| {
        let Some(editor) = &editor else { return false };
        let tokens = run.d.window.update(cx, |_, _, cx| editor.update(cx, |e, cx| {
            let len = e.rope().len_bytes();
            e.document().update(cx, |d, cx| d.tokens(0, 4000.min(len), cx))
        })).unwrap_or_default();
        !tokens.is_empty()
    })
    .await;
    log::info!("code: 5 MB file opened in {open_time:?}, first colours {:?} later", coloured);
    run.d.ok("a 5 MB file opens and colours", opened && coloured.is_some(), "not coloured");
    let middle = run.text(cx).len() / 2;
    let middle = run.editor(cx).map(|e| cx.update(|cx| {
        let rope = e.read(cx).rope().clone();
        rope.line_to_byte(rope.byte_to_line(middle))
    })).unwrap_or(0);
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
    run.d.ok("typing in the 5 MB file stays under a frame at the median, with no stall", percentile(&samples, 0.5) < 16. && percentile(&samples, 1.) < 100., stats(&samples));
    for _ in 0..60 {
        run.d.key(6, "z", CMD);
    }
}

/// The states `scripts/native-editor/capture-electron-code.mjs` pictures,
/// with the code pane maximized in the 1400 × 900 window as there.
async fn shots(run: &mut Run, cx: &mut AsyncApp) {
    let maximized = |run: &Run, on: bool, cx: &mut AsyncApp| {
        run.d.act(cx, |ws, window, cx| ws.maximize_active(on, window, cx));
    };
    let show = |name: &'static str| name;
    // Each file from a new tab, maximized, the cursor at the start.
    for (file, name) in [("Code/two_sum.py", "python"), ("Code/main.c", "c"), ("Code/lib.rs", "rust"), ("Code/main.go", "go"), ("Code/app.ts", "typescript"), ("Scripts/data.json", "json"), ("Code/types.py", "diagnostics")] {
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
    let problem = run.code(cx).and_then(|c| cx.update(|cx| c.read(cx).document())).and_then(|d| cx.update(|cx| d.read(cx).problems.first().map(|p| p.start)));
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
    run.d.until(15_000, cx, |cx| run.on_editor(cx, |e, _, _| e.completion_labels_for_test().is_some_and(|l| !l.is_empty())).unwrap_or(false)).await;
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
