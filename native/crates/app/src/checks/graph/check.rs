//! Off-screen checks of the Vault graph
//! (`NOTOLIBRA_CAPTURE=<dir/name.png> NOTOLIBRA_GRAPH_TEST=1`), in a hidden
//! window over a scratch copy of `native/fixtures/graph`
//! under the temporary folder. Nothing real is opened or written, and
//! nothing goes to the clipboard.
//!
//! - `1`: the applet from ⌘T (it takes the launcher's tab), topology and
//!   counts, the filter typed with real keys and Escape, Tags and Unlinked
//!   notes, Shift-click into a neighbourhood and its depths, Whole vault, a
//!   real click that opens a note and a real drag that moves one without
//!   opening it, panning, wheel, keys and buttons zooming, Fit, the note
//!   list from the keyboard, the layout parking while the pane is hidden, a
//!   prose edit that changes nothing and a link edit that rebuilds, the
//!   saved state, and pictures (`<stem>-graph*.png`).
//! - `perf`: a generated vault of 3,840 notes: catalog and build times,
//!   layout convergence, frame intervals and paint work at a simulated
//!   120 Hz while the layout settles, panning, dragging a node and zooming,
//!   memory, then editor typing latency with the graph on screen beside it.
//! - `persist` then `restore` (same `NOTOLIBRA_GRAPH_DIR` and
//!   `NOTOLIBRA_LAYOUT_DIR`): filters, neighbourhood and camera come back.

use crate::capture::mac;
use crate::graph::GraphPane;
use crate::tools::ToolView;
use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub fn scratch_dir() -> PathBuf {
    std::env::var_os("NOTOLIBRA_GRAPH_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join(format!("notolibra-graph-test-{}", std::process::id())))
}

fn copy_dir(from: &Path, to: &Path) {
    let _ = std::fs::create_dir_all(to);
    for entry in std::fs::read_dir(from).into_iter().flatten().flatten() {
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            let _ = std::fs::copy(&path, &target);
        }
    }
}

const WORDS: &[&str] = &[
    "memory", "practice", "review", "language", "grammar", "reading", "habit", "project", "design", "system", "editor", "search", "index",
    "block", "page", "link", "calendar", "focus", "theory", "music", "piano", "game", "engine", "card", "training", "model", "data",
    "journal", "idea", "question", "evidence", "source", "book", "chapter",
];

/// A generated note: prose, a tag in its header, and links clustered by
/// folder with some across the vault (about 7 a note, as the tools' perf
/// vault has).
fn generated_note(index: usize, total: usize) -> String {
    let mut seed = (index as u64).wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let word = |n: &mut dyn FnMut() -> u64| WORDS[(n() % WORDS.len() as u64) as usize];
    let mut out = format!("---\ntags: [{}]\n---\n# Note {index}\n\n", word(&mut next));
    let paragraphs = 3 + (next() % 9) as usize;
    let cluster = index / 96;
    for _ in 0..paragraphs {
        let words: Vec<&str> = (0..20 + (next() % 40) as usize).map(|_| word(&mut next)).collect();
        out.push_str(&words.join(" "));
        let target = if next() % 4 == 0 { (next() % total as u64) as usize } else { cluster * 96 + (next() % 96) as usize };
        out.push_str(&format!(" See [[Note {}]] and #{}.\n\n", target.min(total - 1), word(&mut next)));
    }
    out
}

pub fn scratch_vault() -> PathBuf {
    let root = scratch_dir();
    let vault = root.join("vault");
    if std::env::var("NOTOLIBRA_GRAPH_TEST").as_deref() == Ok("restore") {
        return vault;
    }
    let _ = std::fs::remove_dir_all(&root);
    copy_dir(&crate::source_dir::app_dir().join("../../fixtures/graph"), &vault);
    if matches!(std::env::var("NOTOLIBRA_GRAPH_TEST").as_deref(), Ok("perf" | "latency-base")) {
        let _ = std::fs::write(vault.join("Long.md"), crate::checks::tools::check::latency_note());
        let total = 3840;
        for i in 0..total {
            let path = vault.join(format!("Generated/{:02}/Note {i}.md", i / 96));
            let _ = std::fs::create_dir_all(path.parent().unwrap());
            let _ = std::fs::write(path, generated_note(i, total));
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
            log::info!("graph: PASS {name}");
        } else {
            log::error!("graph: FAIL {name}: {detail}");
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

    /// Draws about every 8 ms for `ms`.
    async fn frames(&self, ms: u64, cx: &mut AsyncApp) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            self.draw();
            self.wait(8, cx).await;
        }
    }

    async fn until(&self, ms: u64, cx: &mut AsyncApp, mut done: impl FnMut(&Self, &mut AsyncApp) -> bool) -> Option<Duration> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            if done(self, cx) {
                return Some(start.elapsed());
            }
            self.draw();
            self.wait(8, cx).await;
        }
        done(self, cx).then(|| start.elapsed())
    }

    fn shot(&self, name: &str, cx: &mut AsyncApp) {
        self.draw();
        let file = self.dir.join(format!("{}-{name}.png", self.stem));
        #[cfg(feature = "scene-capture")]
        {
            let rect = self.read(cx, |ws, _| {
                let id = ws.active_of_kind("graph")?;
                let (group, _) = ws.group_tabs(&id)?;
                ws.tool_group_rect(&group)
            });
            let image = self.window.update(cx, |_, window, _| window.render_to_image()).map_err(anyhow::Error::from).and_then(|r| r);
            match image {
                Ok(image) => {
                    let scale = image.width() as f64 / 1400.;
                    if let Some((x, y, w, h)) = rect {
                        let header = f64::from(crate::workspace::HEADER_HEIGHT);
                        let ribbon = f64::from(crate::workspace::RIBBON);
                        let crop = image::imageops::crop_imm(
                            &image,
                            ((x + ribbon) * scale) as u32,
                            ((y + header) * scale) as u32,
                            (w * scale) as u32,
                            ((h - header) * scale) as u32,
                        )
                        .to_image();
                        let _ = crop.save(self.dir.join(format!("{}-pane-{name}.png", self.stem)));
                    }
                    match image.save(&file) {
                        Ok(()) => log::info!("graph: saved {}", file.display()),
                        Err(error) => log::error!("graph: cannot save {}: {error:#}", file.display()),
                    }
                }
                Err(error) => log::error!("graph: cannot save {}: {error:#}", file.display()),
            }
            return;
        }
        #[cfg(not(feature = "scene-capture"))]
        let _ = cx;
        #[cfg(not(feature = "scene-capture"))]
        match mac::save_window_png(self.ns(), &file) {
            Ok(()) => log::info!("graph: saved {}", file.display()),
            Err(error) => log::error!("graph: cannot save {}: {error:#}", file.display()),
        }
    }

    fn read<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&PaneWorkspace, &App) -> R) -> R {
        cx.update(|cx| f(self.workspace.read(cx), cx))
    }

    fn act<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut PaneWorkspace, &mut Window, &mut Context<PaneWorkspace>) -> R) -> Option<R> {
        let workspace = self.workspace.clone();
        self.window.update(cx, |_, window, cx| workspace.update(cx, |ws, cx| f(ws, window, cx))).ok()
    }

    fn graph(&self, cx: &mut AsyncApp) -> Option<Entity<GraphPane>> {
        self.read(cx, |ws, _| match ws.first_of_kind("graph").and_then(|id| ws.tool(&id)) {
            Some(ToolView::Graph(view)) => Some(view),
            _ => None,
        })
    }

    fn with_graph<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut GraphPane, &mut Window, &mut Context<GraphPane>) -> R) -> Option<R> {
        let graph = self.graph(cx)?;
        self.window.update(cx, |_, window, cx| graph.update(cx, |g, cx| f(g, window, cx))).ok()
    }

    fn key(&self, code: u16, text: &str, modifiers: usize) {
        mac::post_key_with(self.ns(), code, text, modifiers);
        self.draw();
    }

    fn type_text(&self, text: &str) {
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
            mac::post_key(self.ns(), true, code, &ch.to_string());
            mac::post_key(self.ns(), false, code, &ch.to_string());
            self.draw();
        }
    }

    fn mouse(&self, kind: mac::MouseKind, (x, y): (f32, f32), flags: usize) {
        mac::send_mouse_with(self.ns(), kind, f64::from(x), f64::from(y), flags);
    }

    fn hover(&self, (x, y): (f32, f32), cx: &mut AsyncApp) {
        let event = PlatformInput::MouseMove(MouseMoveEvent {
            position: gpui_kit::point(px(x), px(y)),
            pressed_button: None,
            modifiers: Modifiers::default(),
        });
        let _ = self.window.update(cx, |_, window, cx| {
            window.dispatch_event(event, cx);
        });
        self.draw();
    }

    fn click(&self, at: (f32, f32), flags: usize) {
        self.mouse(mac::MouseKind::Moved, at, 0);
        self.draw();
        self.mouse(mac::MouseKind::Down, at, flags);
        self.mouse(mac::MouseKind::Up, at, flags);
        self.draw();
    }

    async fn drag(&self, from: (f32, f32), to: (f32, f32), steps: usize, cx: &mut AsyncApp) {
        self.mouse(mac::MouseKind::Moved, from, 0);
        self.mouse(mac::MouseKind::Down, from, 0);
        self.draw();
        for step in 1..=steps {
            let t = step as f32 / steps as f32;
            self.mouse(mac::MouseKind::Dragged, (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t), 0);
            self.draw();
            self.wait(8, cx).await;
        }
    }

    fn active(&self, cx: &mut AsyncApp) -> (String, String, Option<String>) {
        self.read(cx, |ws, _| {
            let id = ws.active_pane().unwrap_or_default();
            let pane = ws.pane(&id);
            (id.clone(), pane.map(|p| p.kind.clone()).unwrap_or_default(), pane.and_then(|p| p.resource.clone()))
        })
    }

    fn open_note(&self, cx: &mut AsyncApp, path: &str) -> Option<String> {
        let full = self.vault.join(path);
        self.act(cx, |ws, window, cx| {
            ws.open_note(&full, None, crate::host::LinkOptions { keep: true, ..Default::default() }, None, false, window, cx)
        })
        .flatten()
    }

    /// Waits until the graph has been built and the layout has positions.
    async fn settled(&self, ms: u64, cx: &mut AsyncApp) -> Option<Duration> {
        self.until(ms, cx, |run, cx| {
            let Some(graph) = run.graph(cx) else { return false };
            cx.update(|cx| {
                let g = graph.read(cx);
                let stage = g.stage.read(cx);
                let frame = stage.layout.frame();
                g.is_ready() && frame.version == g.version() && frame.positions.len() == g.graph().nodes.len() * 2
            })
        })
        .await
    }

    /// Waits for the layout to cool.
    async fn cooled(&self, ms: u64, cx: &mut AsyncApp) -> Option<Duration> {
        self.until(ms, cx, |run, cx| {
            let Some(graph) = run.graph(cx) else { return false };
            cx.update(|cx| {
                let g = graph.read(cx);
                let frame = g.stage.read(cx).layout.frame();
                frame.version == g.version() && frame.settled_after.is_some()
            })
        })
        .await
    }

    fn node(&self, cx: &mut AsyncApp, id: &str) -> Option<usize> {
        let graph = self.graph(cx)?;
        cx.update(|cx| graph.read(cx).graph().nodes.iter().position(|n| n.id == id))
    }

    /// A node's centre in window points.
    fn node_at(&self, cx: &mut AsyncApp, id: &str) -> Option<(f32, f32)> {
        let index = self.node(cx, id)?;
        let graph = self.graph(cx)?;
        cx.update(|cx| graph.read(cx).stage.read(cx).node_on_view(index))
    }

    fn counts(&self, cx: &mut AsyncApp) -> (usize, usize) {
        let Some(graph) = self.graph(cx) else { return (0, 0) };
        cx.update(|cx| {
            let g = graph.read(cx).graph().clone();
            (g.nodes.len(), g.edges.len())
        })
    }

    fn stage_rect(&self, cx: &mut AsyncApp) -> (f32, f32, f32, f32) {
        let Some(graph) = self.graph(cx) else { return (0., 0., 0., 0.) };
        cx.update(|cx| {
            let stage = graph.read(cx).stage.read(cx);
            let o = stage.origin();
            (f32::from(o.x), f32::from(o.y), f32::from(stage.size.width), f32::from(stage.size.height))
        })
    }

    fn camera(&self, cx: &mut AsyncApp) -> note_model::graph::Camera {
        let Some(graph) = self.graph(cx) else { return Default::default() };
        cx.update(|cx| graph.read(cx).stage.read(cx).camera)
    }

    fn saved_state(&self, cx: &mut AsyncApp) -> serde_json::Map<String, serde_json::Value> {
        self.read(cx, |ws, _| ws.first_of_kind("graph").and_then(|id| ws.pane(&id).map(|p| p.state.clone())).unwrap_or_default())
    }
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(ns) = window.update(cx, |_, window, _| mac::ns_window(window).map(|p| p as usize)).ok().flatten() else {
        log::error!("graph: no window");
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
    run.frames(600, cx).await;
    let pages: Vec<String> =
        run.read(cx, |ws, _| ws.ordered_panes().into_iter().filter(|id| ws.pane(id).is_some_and(|p| p.kind == "browser")).collect());
    for page in pages {
        run.act(cx, |ws, window, cx| ws.close(&page, window, cx));
    }
    run.frames(300, cx).await;
    let step = std::env::var("NOTOLIBRA_GRAPH_TEST").unwrap_or_default();
    match step.as_str() {
        "perf" => perf(&run, &mut check, cx).await,
        "latency-base" => latency_base(&run, cx).await,
        "persist" => persist(&run, &mut check, cx).await,
        "restore" => restore(&run, &mut check, cx).await,
        _ => functional(&run, &mut check, cx).await,
    }
    if std::env::var_os("NOTOLIBRA_GRAPH_DIR").is_none() {
        let _ = std::fs::remove_dir_all(scratch_dir());
    }
    log::info!(
        "graph: {} passed, {} failed{}",
        check.passed,
        check.failed.len(),
        if check.failed.is_empty() { String::new() } else { format!(": {}", check.failed.join("; ")) }
    );
}

/// ⌘T, "graph", Enter: the applet takes the launcher's tab.
async fn launch(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let note = run.open_note(cx, "Welcome.md").unwrap_or_default();
    run.frames(200, cx).await;
    run.act(cx, |ws, window, cx| ws.activate(&note, true, window, cx));
    run.key(17, "t", mac::CMD);
    run.frames(150, cx).await;
    let (launcher, kind, _) = run.active(cx);
    run.type_text("graph");
    run.key(36, "\r", 0);
    run.frames(200, cx).await;
    let (graph, kind_after, _) = run.active(cx);
    let title = run.read(cx, |ws, _| ws.title(&graph).title.to_string());
    check.ok(
        "the Vault graph applet opens from the launcher popup as a new tab",
        kind == "note" && kind_after == "graph" && graph != launcher && title == "Vault graph",
        format!("{kind} → {kind_after}, {title}"),
    );
}

async fn functional(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    launch(run, check, cx).await;
    let built = run.settled(20_000, cx).await;
    check.ok("the graph builds from the index", built.is_some(), "timed out");
    let (nodes, edges) = run.counts(cx);
    check.ok("notes and resolved links (24 nodes, 22 connections)", (nodes, edges) == (24, 22), format!("{nodes} nodes, {edges} edges"));
    let graph = run.graph(cx).expect("graph");
    let summary = cx.update(|cx| {
        let g = graph.read(cx).graph().clone();
        let degree = |id: &str| g.nodes.iter().find(|n| n.id == id).map(|n| n.degree);
        (
            degree("Hub.md"),
            degree("Japanese.md"),
            degree("Sources/C.md"),
            degree("Orphan.md"),
            degree("Ambiguous.md"),
            g.nodes.iter().any(|n| n.tag),
        )
    });
    check.ok(
        "aliases, fragments and relative links resolve; self, ambiguous, missing and literal links don't",
        summary == (Some(13), Some(4), Some(2), Some(0), Some(0), false),
        format!("{summary:?}"),
    );
    run.cooled(8000, cx).await;
    let pictured = run.until(2000, cx, |_, cx| cx.update(|cx| graph.read(cx).stage.read(cx).stats.cached)).await;
    check.ok("a resting graph draws its edges from one picture", pictured.is_some(), "still a live path");
    run.frames(200, cx).await;
    run.shot("graph", cx);

    // Hover lights a node's links and names its neighbours.
    if let Some(hub) = run.node_at(cx, "Hub.md") {
        // AppKit doesn't pass synthetic mouse-moved events to a window that
        // isn't key; gpui's own dispatch takes them, as the settings check's do.
        run.hover(hub, cx);
        let hover = cx.update(|cx| graph.read(cx).stage.read(cx).hover);
        let hub_index = run.node(cx, "Hub.md");
        check.ok("hovering a node highlights it", hover.is_some() && hover == hub_index, format!("{hover:?}"));
        cx.update(|cx| {
            graph.update(cx, |g, cx| {
                g.stage.update(cx, |s, cx| {
                    s.hover = hub_index;
                    s.hold_hover = true;
                    cx.notify();
                })
            })
        });
        run.frames(50, cx).await;
        run.shot("graph-hover", cx);
        cx.update(|cx| {
            graph.update(cx, |g, cx| {
                g.stage.update(cx, |s, cx| {
                    s.hold_hover = false;
                    s.hover = None;
                    cx.notify();
                })
            })
        });
        run.frames(50, cx).await;
    }

    // The filter, typed into the focused field.
    run.with_graph(cx, |g, window, cx| g.focus_field(window, cx));
    run.type_text("leaf");
    let filtered = run.until(2000, cx, |run, cx| run.counts(cx).0 == 12).await;
    let (n, e) = run.counts(cx);
    check.ok(
        "the text filter keeps matching notes and their links",
        filtered.is_some() && (n, e) == (12, 1),
        format!("{n} nodes, {e} edges"),
    );
    run.cooled(4000, cx).await;
    run.shot("graph-filter", cx);
    run.key(53, "\u{1b}", 0);
    let cleared = run.until(2000, cx, |run, cx| run.counts(cx).0 == 24).await;
    check.ok("Escape clears the filter", cleared.is_some(), format!("{:?}", run.counts(cx)));

    // Tags and unlinked notes.
    run.with_graph(cx, |g, _, cx| g.set_flag("tags", true, cx));
    let tagged = run.until(2000, cx, |run, cx| run.counts(cx) == (26, 27)).await;
    check.ok("Tags adds tags without a note", tagged.is_some(), format!("{:?}", run.counts(cx)));
    run.with_graph(cx, |g, _, cx| g.set_flag("orphans", false, cx));
    let linked = run.until(2000, cx, |run, cx| run.counts(cx).0 == 22).await;
    check.ok("Unlinked notes off hides disconnected notes", linked.is_some(), format!("{:?}", run.counts(cx)));
    run.cooled(4000, cx).await;
    run.shot("graph-tags", cx);
    run.with_graph(cx, |g, _, cx| g.set_flag("tags", false, cx));
    run.with_graph(cx, |g, _, cx| g.set_flag("orphans", true, cx));
    run.until(2000, cx, |run, cx| run.counts(cx).0 == 24).await;
    run.cooled(4000, cx).await;
    run.frames(100, cx).await;

    // Shift-click explores a neighbourhood; depth widens it.
    let japanese = run.node_at(cx, "Japanese.md");
    if let Some(at) = japanese {
        run.click(at, mac::SHIFT);
    }
    let around = run.until(2000, cx, |run, cx| run.counts(cx).0 == 5).await;
    let focus = run.with_graph(cx, |g, _, _| g.filter().focus.clone()).unwrap_or_default();
    let (_, kind, _) = run.active(cx);
    check.ok(
        "Shift-click explores a note's neighbourhood (1 connection)",
        around.is_some() && focus == "Japanese.md" && kind == "graph",
        format!("{focus} {:?} {kind}", run.counts(cx)),
    );
    run.with_graph(cx, |g, _, cx| g.set_depth(2, cx));
    let wider = run.until(2000, cx, |run, cx| run.counts(cx).0 == 19).await;
    check.ok("two connections away", wider.is_some(), format!("{:?}", run.counts(cx)));
    run.cooled(4000, cx).await;
    run.shot("graph-focus", cx);
    run.with_graph(cx, |g, _, cx| g.set_depth(3, cx));
    let widest = run.until(2000, cx, |run, cx| run.counts(cx).0 == 20).await;
    check.ok("three connections away", widest.is_some(), format!("{:?}", run.counts(cx)));
    // A tag without a note explores rather than opening a page.
    run.with_graph(cx, |g, _, cx| {
        g.whole_vault(cx);
        g.set_depth(1, cx);
        g.set_flag("tags", true, cx);
    });
    run.until(2000, cx, |run, cx| run.counts(cx).0 == 26).await;
    run.cooled(4000, cx).await;
    run.frames(100, cx).await;
    let files_before = crate::reference_index::walk(&run.vault).0.len();
    if let Some(at) = run.node_at(cx, "tag:idea") {
        run.click(at, 0);
    }
    let tag_focus = run.until(2000, cx, |run, cx| run.counts(cx).0 == 4).await;
    let files_after = crate::reference_index::walk(&run.vault).0.len();
    check.ok(
        "clicking a tag without a note explores it and creates nothing",
        tag_focus.is_some() && files_before == files_after,
        format!("{:?} files {files_before} → {files_after}", run.counts(cx)),
    );
    run.with_graph(cx, |g, _, cx| {
        g.whole_vault(cx);
        g.set_flag("tags", false, cx);
    });
    let whole = run.until(2000, cx, |run, cx| run.counts(cx).0 == 24).await;
    check.ok("Whole vault returns", whole.is_some(), format!("{:?}", run.counts(cx)));
    run.cooled(4000, cx).await;
    run.frames(150, cx).await;

    // A real drag moves a note and opens nothing.
    let graph_pane = run.read(cx, |ws, _| ws.first_of_kind("graph")).unwrap_or_default();
    if let (Some(from), Some(index)) = (run.node_at(cx, "Orphan.md"), run.node(cx, "Orphan.md")) {
        let to = (from.0 + 90., from.1 + 60.);
        run.drag(from, to, 12, cx).await;
        run.frames(80, cx).await;
        let (stage_pos, layout_pos) = cx.update(|cx| {
            let stage = graph.read(cx).stage.read(cx);
            (stage.node_on_view(index), stage.node_position(index))
        });
        run.mouse(mac::MouseKind::Up, to, 0);
        run.frames(100, cx).await;
        let (_, kind, _) = run.active(cx);
        let near = stage_pos.is_some_and(|(x, y)| (x - to.0).abs() < 2. && (y - to.1).abs() < 2.);
        check.ok(
            "dragging a node moves it with the pointer and opens nothing",
            near && kind == "graph",
            format!("{stage_pos:?} {layout_pos:?} want {to:?}, {kind}"),
        );
        let camera = run.camera(cx);
        check.ok("a drag leaves the automatic camera", !camera.automatic, format!("{camera:?}"));
    }

    // Panning the background.
    let (sx, sy, sw, sh) = run.stage_rect(cx);
    let before = run.camera(cx);
    let empty = (sx + sw - 30., sy + 30.);
    run.drag(empty, (empty.0 - 120., empty.1 + 40.), 10, cx).await;
    run.mouse(mac::MouseKind::Up, (empty.0 - 120., empty.1 + 40.), 0);
    run.frames(60, cx).await;
    let after = run.camera(cx);
    check.ok(
        "dragging the background pans",
        ((after.x - before.x) * after.scale + 120.).abs() < 2. && ((after.y - before.y) * after.scale - 40.).abs() < 2.,
        format!("{before:?} → {after:?}"),
    );

    // Zoom: the wheel about the pointer, the buttons, the keys, Fit.
    let before = run.camera(cx);
    let at = gpui_kit::point(px(sx + sw / 2. + 100.), px(sy + sh / 2.));
    run.window
        .update(cx, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::ScrollWheel(ScrollWheelEvent {
                    position: at,
                    delta: ScrollDelta::Pixels(gpui_kit::point(px(0.), px(200.))),
                    modifiers: Modifiers::default(),
                    touch_phase: TouchPhase::Moved,
                }),
                cx,
            );
        })
        .ok();
    run.frames(50, cx).await;
    let wheel = run.camera(cx);
    check.ok(
        "the wheel zooms about the pointer",
        (wheel.scale / before.scale - (0.3f32).exp()).abs() < 0.01,
        format!("{before:?} → {wheel:?}"),
    );
    let zoom_in = (sx + 16. + 4. + 16., sy + sh - 16. - 4. - 15.);
    let before = run.camera(cx);
    run.click(zoom_in, 0);
    run.frames(40, cx).await;
    let clicked = run.camera(cx);
    check.ok(
        "the Zoom in button zooms by 1.25",
        (clicked.scale / before.scale - 1.25).abs() < 0.01 || clicked.scale == note_model::graph::MAX_SCALE,
        format!("{before:?} → {clicked:?}"),
    );
    run.click((sx + sw - 40., sy + sh - 40.), 0);
    run.key(27, "-", 0);
    run.frames(40, cx).await;
    let minus = run.camera(cx);
    check.ok("− zooms out a focused canvas", (minus.scale / clicked.scale - 0.8).abs() < 0.01, format!("{clicked:?} → {minus:?}"));
    run.key(123, "\u{F702}", 0);
    // The pan glides (app_core::key_scroll) and lands within 250 ms.
    run.frames(300, cx).await;
    let left = run.camera(cx);
    check.ok(
        "arrow keys pan a focused canvas",
        ((left.x - minus.x) * left.scale - 40.).abs() < 0.5 && !left.automatic,
        format!("{minus:?} → {left:?}"),
    );
    run.key(29, "0", 0);
    run.frames(60, cx).await;
    let fitted = run.camera(cx);
    check.ok("0 frames the graph", fitted.automatic, format!("{fitted:?}"));
    run.key(24, "=", 0);
    run.frames(40, cx).await;
    let fit_button = (sx + 16. + 4. + 32. * 2. + 3. * 2. + 16., sy + sh - 16. - 4. - 15.);
    run.click(fit_button, 0);
    run.frames(60, cx).await;
    let fit_again = run.camera(cx);
    check.ok(
        "Fit frames the graph again",
        fit_again.automatic && (fit_again.scale - fitted.scale).abs() < 0.01,
        format!("{fit_again:?} (0 gave {fitted:?})"),
    );
    run.frames(300, cx).await;
    let saved = run.saved_state(cx);
    check.ok(
        "the camera is saved with the pane",
        note_model::graph::Camera::read(saved.get("camera")).is_some_and(|c| c.automatic),
        format!("{:?}", saved.get("camera")),
    );

    // A real click opens the note in a kept tab; the hidden graph's layout parks.
    let welcome_tabs = run.read(cx, |ws, _| ws.ordered_panes().len());
    if let Some(at) = run.node_at(cx, "Topic.md") {
        run.click(at, 0);
    }
    run.frames(300, cx).await;
    let (_, kind, resource) = run.active(cx);
    check.ok(
        "clicking a note opens it",
        kind == "note" && resource.as_deref() == Some("Topic.md"),
        format!("{kind} {resource:?} ({welcome_tabs} panes before)"),
    );
    // Drag the hidden graph's layout warm: it must not tick while unseen.
    let index = run.node(cx, "Hub.md").unwrap_or(0);
    let version = cx.update(|cx| graph.read(cx).version());
    cx.update(|cx| graph.read(cx).stage.read(cx).layout.drag(version, index, Some((300., 300.))));
    cx.update(|cx| graph.read(cx).stage.read(cx).layout.drag(version, index, None));
    run.frames(500, cx).await;
    let parked = cx.update(|cx| graph.read(cx).stage.read(cx).layout.frame());
    run.frames(300, cx).await;
    let later = cx.update(|cx| graph.read(cx).stage.read(cx).layout.frame());
    check.ok(
        "a hidden graph's layout parks",
        parked.paused && later.ticks == parked.ticks,
        format!("paused {} ticks {} → {}", parked.paused, parked.ticks, later.ticks),
    );
    run.act(cx, |ws, window, cx| ws.activate(&graph_pane, true, window, cx));
    run.frames(300, cx).await;
    let shown = cx.update(|cx| graph.read(cx).stage.read(cx).layout.frame());
    check.ok(
        "shown again, it resumes",
        !shown.paused && shown.ticks > later.ticks,
        format!("paused {} ticks {}", shown.paused, shown.ticks),
    );
    run.cooled(6000, cx).await;

    // ⌘-click opens in the background.
    if let Some(at) = run.node_at(cx, "Grammar.md") {
        run.click(at, mac::CMD);
    }
    run.frames(300, cx).await;
    let (_, kind, _) = run.active(cx);
    let opened = run.read(cx, |ws, _| {
        ws.ordered_panes().into_iter().any(|id| ws.pane(&id).is_some_and(|p| p.resource.as_deref() == Some("Grammar.md")))
    });
    check.ok("⌘-click opens a note in the background", kind == "graph" && opened, format!("{kind} {opened}"));

    // The note list from the keyboard: Tab to it, arrows, Enter.
    run.with_graph(cx, |g, _, cx| g.show_list_for_test(true, cx));
    run.frames(100, cx).await;
    run.with_graph(cx, |g, window, cx| g.focus_field(window, cx));
    for _ in 0..4 {
        run.key(48, "\t", 0);
    }
    run.frames(50, cx).await;
    let order: Vec<String> = cx.update(|cx| {
        let g = graph.read(cx);
        g.page_rows().iter().map(|&i| g.graph().nodes[i as usize].title.clone()).collect()
    });
    check.ok(
        "the list is ordered by visible degree, then title",
        order.first().map(String::as_str) == Some("Hub") && order.get(1).map(String::as_str) == Some("Japanese") && order.len() == 24,
        format!("{order:?}"),
    );
    run.key(125, "\u{F701}", 0);
    run.key(125, "\u{F701}", 0);
    run.frames(50, cx).await;
    let selected = run.with_graph(cx, |g, _, _| g.selected()).unwrap_or(0);
    run.shot("graph-list", cx);
    run.key(36, "\r", 0);
    run.frames(300, cx).await;
    let (_, kind, resource) = run.active(cx);
    let want = order.get(2).cloned().unwrap_or_default();
    check.ok(
        "↓ ↓ Enter in the list opens the third note",
        selected == 2 && kind == "note" && resource.as_deref().is_some_and(|r| r.ends_with(&format!("{want}.md"))),
        format!("{selected} {kind} {resource:?} want {want}"),
    );
    run.act(cx, |ws, window, cx| ws.activate(&graph_pane, true, window, cx));
    run.frames(200, cx).await;
    run.with_graph(cx, |g, window, cx| {
        let list = g.focus[2].clone();
        window.focus(&list, cx);
        g.keyboard = true;
    });
    run.key(115, "\u{F729}", 0);
    run.key(124, "\u{F703}", 0);
    let explored = run.until(2000, cx, |run, cx| run.with_graph(cx, |g, _, _| !g.filter().focus.is_empty()).unwrap_or(false)).await;
    let focus = run.with_graph(cx, |g, _, _| g.filter().focus.clone()).unwrap_or_default();
    check.ok("→ in the list explores the row's neighbourhood", explored.is_some() && focus == "Hub.md", focus.clone());
    run.with_graph(cx, |g, _, cx| g.whole_vault(cx));
    run.until(2000, cx, |run, cx| run.counts(cx).0 == 24).await;

    // A prose edit changes nothing; a new link rebuilds.
    let builds = run.with_graph(cx, |g, _, _| g.timings.builds).unwrap_or(0);
    let note = run.vault.join("Orphan.md");
    let _ = std::fs::write(&note, "No links here, but much more prose than before.\n");
    run.frames(3500, cx).await;
    let after_prose = run.with_graph(cx, |g, _, _| (g.timings.builds, g.timings.unchanged)).unwrap_or_default();
    check.ok(
        "a prose edit doesn't rebuild or restart the layout",
        after_prose.0 == builds && after_prose.1 > 0,
        format!("{builds} → {after_prose:?}"),
    );
    let _ = std::fs::write(&note, "Now linked to [[Topic]].\n");
    let rebuilt = run.until(6000, cx, |run, cx| run.counts(cx).1 == 23).await;
    check.ok("a link edit rebuilds the graph", rebuilt.is_some(), format!("{:?}", run.counts(cx)));
    // An unsaved draft's link counts too.
    let draft = run.open_note(cx, "Leaves/Leaf 12.md").unwrap_or_default();
    run.split_beside_graph(&graph_pane, &draft, cx);
    run.frames(400, cx).await;
    run.act(cx, |ws, window, cx| ws.activate(&draft, true, window, cx));
    run.frames(200, cx).await;
    if let Some(note) = run.read(cx, |ws, _| ws.note_view(&draft)) {
        cx.update(|cx| {
            let editor = note.read(cx).editor();
            let end = editor.read(cx).text().trim_end().len() as u32;
            editor.update(cx, |editor, cx| editor.place_caret_for_test(end, cx));
        });
        let link = " Beside [[Welcome]].";
        let _ = run.window.update(cx, |_, window, cx| {
            let editor = note.read(cx).editor();
            editor.update(cx, |editor, cx| editor.insert_template(link, link.len(), None, window, cx));
        });
    }
    let drafted = run.until(6000, cx, |run, cx| run.counts(cx).1 == 24).await;
    check.ok("an unsaved draft's new link reaches the graph", drafted.is_some(), format!("{:?}", run.counts(cx)));
    run.shot("graph-split", cx);

    // The pane's state.
    run.with_graph(cx, |g, window, cx| {
        g.type_query("hub", window, cx);
        g.set_flag("tags", true, cx);
    });
    run.frames(400, cx).await;
    let saved = run.saved_state(cx);
    check.ok(
        "filters are saved with the pane",
        saved.get("query").and_then(|v| v.as_str()) == Some("hub") && saved.get("tags") == Some(&serde_json::Value::Bool(true)),
        format!("{saved:?}"),
    );
    run.with_graph(cx, |g, _, cx| g.reset(cx));
    run.until(2000, cx, |run, cx| run.counts(cx).0 == 24).await;
    let saved = run.saved_state(cx);
    check.ok(
        "Reset filters restores the defaults",
        saved.get("query").and_then(|v| v.as_str()) == Some("")
            && saved.get("tags") == Some(&serde_json::Value::Bool(false))
            && saved.get("orphans") == Some(&serde_json::Value::Bool(true)),
        format!("{saved:?}"),
    );

    // A narrow pane: the list takes the body.
    run.act(cx, |ws, window, cx| {
        if let Some((group, _)) = ws.group_tabs(&graph_pane)
            && let Some((_, _, width, _)) = ws.tool_group_rect(&group)
        {
            ws.resize_edge(&group, pane_layout::geometry::Edge::Right, 380. - width, window, cx);
        }
    });
    run.with_graph(cx, |g, _, cx| g.show_list_for_test(true, cx));
    run.frames(400, cx).await;
    run.shot("graph-narrow", cx);
}

impl Run {
    /// Puts `note` in a split beside the graph, so both show.
    fn split_beside_graph(&self, graph: &str, note: &str, cx: &mut AsyncApp) {
        let (graph, note) = (graph.to_owned(), note.to_owned());
        self.act(cx, |ws, window, cx| {
            let group = ws.group_tabs(&graph).map(|(g, _)| g);
            if ws.group_tabs(&note).map(|(g, _)| g) == group {
                ws.split(&note, pane_layout::geometry::Edge::Right, false, window, cx);
            }
            ws.activate(&graph, false, window, cx);
            ws.activate(&note, true, window, cx);
        });
    }
}

/// One driven frame.
struct Frame {
    at: Instant,
    work: Duration,
}

fn percentiles(values: &mut [f64]) -> (f64, f64, f64) {
    if values.is_empty() {
        return (0., 0., 0.);
    }
    values.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let at = |q: f64| values[((values.len() - 1) as f64 * q).round() as usize];
    (at(0.5), at(0.95), values[values.len() - 1])
}

/// Logs a gesture's frames; returns the main thread's frame work (p50, p95, max).
fn report(name: &str, frames: &[Frame], paints: &mut Vec<f32>) -> (f64, f64, f64) {
    let ms = |d: Duration| d.as_secs_f64() * 1000.;
    let mut intervals: Vec<f64> = frames.windows(2).map(|w| ms(w[1].at - w[0].at)).collect();
    let long = intervals.iter().filter(|i| **i > 17.).count();
    let interval = percentiles(&mut intervals);
    let mut work: Vec<f64> = frames.iter().map(|f| ms(f.work)).collect();
    let work = percentiles(&mut work);
    let mut paint: Vec<f64> = paints.drain(..).map(f64::from).collect();
    let paint = percentiles(&mut paint);
    log::info!(
        "graph perf {name}: frame interval p50 {:.2} p95 {:.2} max {:.2} ms; frame work p50 {:.2} p95 {:.2} max {:.2} ms; stage paint p50 {:.2} p95 {:.2} max {:.2} ms; {long} intervals over 17 ms",
        interval.0,
        interval.1,
        interval.2,
        work.0,
        work.1,
        work.2,
        paint.0,
        paint.1,
        paint.2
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

fn rss_mb() -> f64 {
    let out = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output();
    out.ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<f64>().ok()).map_or(0., |kb| kb / 1024.)
}

async fn perf(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let before = rss_mb();
    let vault = run.vault.clone();
    let index_started = Instant::now();
    // Held here: the service lives while something holds it.
    let service = cx.update(|cx| crate::tools::index::IndexService::of(&vault, cx));
    let ready = run.until(60_000, cx, |_, cx| cx.update(|cx| service.read(cx).ready())).await;
    log::info!("graph perf: index first scan {:.0} ms", index_started.elapsed().as_secs_f64() * 1000.);
    check.ok("the index scans the generated vault", ready.is_some(), "timed out");
    let with_index = rss_mb();
    let opened = Instant::now();
    launch(run, check, cx).await;
    let built = run.settled(30_000, cx).await;
    let (nodes, edges) = run.counts(cx);
    log::info!(
        "graph perf: {nodes} nodes, {edges} connections; first frame with positions {:.0} ms after the applet opened",
        opened.elapsed().as_secs_f64() * 1000.
    );
    check.ok("the graph of 3,840 notes builds", built.is_some() && nodes > 3800, format!("{nodes}"));
    let graph = run.graph(cx).expect("graph");
    let pipeline = cx.update(|cx| graph.read(cx).timings.pipeline_ms.clone());
    log::info!("graph perf: catalog, build and filter off the main thread {pipeline:?} ms");
    cx.update(|cx| graph.update(cx, |g, cx| g.stage.update(cx, |s, _| s.measure = true)));
    // Settling, drawn at 120 Hz.
    let frames = driven(run, 600, cx, |_, _, _| {}).await;
    let mut paints = cx.update(|cx| graph.update(cx, |g, cx| g.stage.update(cx, |s, _| std::mem::take(&mut s.stats.paint_ms))));
    report("settling", &frames, &mut paints);
    let cooled = run.cooled(30_000, cx).await;
    let frame = cx.update(|cx| graph.read(cx).stage.read(cx).layout.frame());
    log::info!("graph perf: layout converged after {:?} ({} ticks, last tick {:.2} ms)", frame.settled_after, frame.ticks, frame.tick_ms);
    check.ok("the layout converges", cooled.is_some(), format!("{frame:?}", frame = frame.settled_after));
    let shown = cx.update(|cx| {
        let s = &graph.read(cx).stage.read(cx).stats;
        (s.nodes_drawn, s.edges_drawn, s.labels_drawn)
    });
    log::info!("graph perf: drawn {shown:?} (nodes, edges, labels) at fit");
    run.shot("perf-fit", cx);
    let (sx, sy, sw, sh) = run.stage_rect(cx);
    // Panning: the background dragged 240 frames, there and back.
    let start = (sx + sw - 20., sy + 20.);
    run.mouse(mac::MouseKind::Moved, start, 0);
    run.mouse(mac::MouseKind::Down, start, 0);
    let frames = driven(run, 241, cx, |tick, run, _| {
        let offset = if tick <= 120 { tick as f32 * 2. } else { (240 - tick) as f32 * 2. };
        run.mouse(mac::MouseKind::Dragged, (start.0 - offset, start.1 + offset * 0.5), 0);
    })
    .await;
    run.mouse(mac::MouseKind::Up, start, 0);
    let mut paints = cx.update(|cx| graph.update(cx, |g, cx| g.stage.update(cx, |s, _| std::mem::take(&mut s.stats.paint_ms))));
    let pan = report("pan (fit, every node and edge on screen)", &frames, &mut paints);
    // Zoomed in: panning with labels.
    cx.update(|cx| graph.update(cx, |g, cx| g.stage.update(cx, |s, cx| s.zoom(8., None, cx))));
    run.frames(100, cx).await;
    cx.update(|cx| graph.update(cx, |g, cx| g.stage.update(cx, |s, _| s.stats.paint_ms.clear())));
    run.mouse(mac::MouseKind::Moved, start, 0);
    run.mouse(mac::MouseKind::Down, start, 0);
    let frames = driven(run, 241, cx, |tick, run, _| {
        let offset = if tick <= 120 { tick as f32 * 3. } else { (240 - tick) as f32 * 3. };
        run.mouse(mac::MouseKind::Dragged, (start.0 - offset, start.1 + offset * 0.5), 0);
    })
    .await;
    run.mouse(mac::MouseKind::Up, start, 0);
    let mut paints = cx.update(|cx| graph.update(cx, |g, cx| g.stage.update(cx, |s, _| std::mem::take(&mut s.stats.paint_ms))));
    let labels = cx.update(|cx| graph.read(cx).stage.read(cx).stats.labels_drawn);
    let pan_zoomed = report(&format!("pan zoomed in ({labels} labels)"), &frames, &mut paints);
    run.shot("perf-zoomed", cx);
    // Zooming: 120 wheel steps in, then out.
    let center = gpui_kit::point(px(sx + sw / 2.), px(sy + sh / 2.));
    let frames = driven(run, 240, cx, |tick, run, cx| {
        let delta = if tick < 120 { -12. } else { 12. };
        let _ = run.window.update(cx, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::ScrollWheel(ScrollWheelEvent {
                    position: center,
                    delta: ScrollDelta::Pixels(gpui_kit::point(px(0.), px(delta))),
                    modifiers: Modifiers::default(),
                    touch_phase: TouchPhase::Moved,
                }),
                cx,
            );
        });
    })
    .await;
    let mut paints = cx.update(|cx| graph.update(cx, |g, cx| g.stage.update(cx, |s, _| std::mem::take(&mut s.stats.paint_ms))));
    let zoom = report("wheel zoom", &frames, &mut paints);
    // Dragging the most connected node: the layout warms and follows.
    run.with_graph(cx, |g, _, cx| g.stage.update(cx, |s, cx| s.fit(true, cx)));
    run.frames(200, cx).await;
    let hub = cx.update(|cx| {
        let g = graph.read(cx).graph().clone();
        (0..g.nodes.len()).max_by_key(|&i| g.nodes[i].degree).unwrap_or(0)
    });
    let from = cx.update(|cx| graph.read(cx).stage.read(cx).node_on_view(hub)).unwrap_or((sx + sw / 2., sy + sh / 2.));
    cx.update(|cx| graph.update(cx, |g, cx| g.stage.update(cx, |s, _| s.stats.paint_ms.clear())));
    run.mouse(mac::MouseKind::Moved, from, 0);
    run.mouse(mac::MouseKind::Down, from, 0);
    let frames = driven(run, 241, cx, |tick, run, _| {
        let t = tick as f32 / 240. * std::f32::consts::TAU;
        run.mouse(mac::MouseKind::Dragged, (from.0 + 120. * t.sin(), from.1 + 80. * (1. - t.cos())), 0);
    })
    .await;
    let mut paints = cx.update(|cx| graph.update(cx, |g, cx| g.stage.update(cx, |s, _| std::mem::take(&mut s.stats.paint_ms))));
    let tick_ms = cx.update(|cx| graph.read(cx).stage.read(cx).layout.frame().tick_ms);
    let drag = report(&format!("node drag (layout warm, last tick {tick_ms:.2} ms)"), &frames, &mut paints);
    run.mouse(mac::MouseKind::Up, from, 0);
    let after = rss_mb();
    log::info!("graph perf: memory (RSS) {before:.0} MB before the index, {with_index:.0} MB with it, {after:.0} MB with the graph open");
    // The driver's timer wakes late (intervals average about 9.3 ms against
    // the 8.33 ms tick, as in the pane workspace's runs), so a frame is
    // judged by its work: it must fit a 120 Hz display's frame.
    check.ok(
        "each frame's work fits 120 Hz while panning, zooming and dragging (p95 under 8.33 ms)",
        pan.1 < 8.33 && pan_zoomed.1 < 8.33 && drag.1 < 8.33 && zoom.1 < 8.33,
        format!("pan {pan:?} zoomed {pan_zoomed:?} zoom {zoom:?} drag {drag:?}"),
    );
    run.cooled(30_000, cx).await;
    // Editor latency with the graph on screen beside the note.
    let graph_pane = run.read(cx, |ws, _| ws.first_of_kind("graph")).unwrap_or_default();
    let long = run.open_note(cx, "Long.md").unwrap_or_default();
    run.split_beside_graph(&graph_pane, &long, cx);
    run.frames(500, cx).await;
    run.act(cx, |ws, window, cx| ws.activate(&long, true, window, cx));
    run.frames(300, cx).await;
    run.shot("perf-latency", cx);
    let Some(note) = run.read(cx, |ws, _| ws.note_view(&long)) else { return };
    // SAFETY: the check runs on the main thread; nothing else reads it now.
    unsafe { std::env::set_var("NOTOLIBRA_EDITOR_FILE", vault.join("Long.md")) };
    let capture = run.dir.join(format!("{}-latency.png", run.stem));
    crate::capture::editor_latency(note, run.window, &capture, cx).await;
    let cached = cx.update(|cx| graph.read(cx).stage.read(cx).stats.cached);
    log::info!("graph perf: beside the editor, the graph's edges were a picture: {cached}");
    let builds = cx.update(|cx| graph.read(cx).timings.clone());
    log::info!("graph perf: after typing, {} builds, {} unchanged pipelines", builds.builds, builds.unchanged);
    check.ok("typing prose doesn't rebuild the graph", builds.builds == 1, format!("{builds:?}"));
}

/// The same editor latency run with no graph open, to compare with `perf`.
async fn latency_base(run: &Run, cx: &mut AsyncApp) {
    let vault = run.vault.clone();
    let service = cx.update(|cx| crate::tools::index::IndexService::of(&vault, cx));
    run.until(60_000, cx, |_, cx| cx.update(|cx| service.read(cx).ready())).await;
    let long = run.open_note(cx, "Long.md").unwrap_or_default();
    run.act(cx, |ws, window, cx| ws.activate(&long, true, window, cx));
    run.frames(800, cx).await;
    let Some(note) = run.read(cx, |ws, _| ws.note_view(&long)) else { return };
    // SAFETY: the check runs on the main thread; nothing else reads it now.
    unsafe { std::env::set_var("NOTOLIBRA_EDITOR_FILE", vault.join("Long.md")) };
    let capture = run.dir.join(format!("{}-latency-base.png", run.stem));
    crate::capture::editor_latency(note, run.window, &capture, cx).await;
}

async fn persist(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    launch(run, check, cx).await;
    run.settled(20_000, cx).await;
    run.with_graph(cx, |g, _, cx| {
        g.set_flag("tags", true, cx);
        g.set_flag("orphans", false, cx);
    });
    run.frames(400, cx).await;
    let hub = run.node(cx, "Hub.md").unwrap_or(0);
    run.with_graph(cx, |g, _, cx| g.focus_node(hub, None, cx));
    run.frames(300, cx).await;
    run.with_graph(cx, |g, _, cx| g.set_depth(2, cx));
    run.settled(5000, cx).await;
    run.cooled(6000, cx).await;
    run.with_graph(cx, |g, _, cx| {
        g.stage.update(cx, |s, cx| {
            s.zoom(1.25, None, cx);
            s.zoom(1.25, None, cx);
        })
    });
    run.frames(600, cx).await;
    let state = run.saved_state(cx);
    log::info!("graph persist: {state:?}");
    let camera = note_model::graph::Camera::read(state.get("camera"));
    check.ok(
        "filters, neighbourhood and a manual camera are saved",
        state.get("focus").and_then(|v| v.as_str()) == Some("Hub.md")
            && state.get("depth").and_then(|v| v.as_f64()) == Some(2.)
            && camera.is_some_and(|c| !c.automatic),
        format!("{state:?}"),
    );
    let _ = std::fs::write(scratch_dir().join("camera.json"), state.get("camera").map(|c| c.to_string()).unwrap_or_default());
}

async fn restore(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    run.frames(500, cx).await;
    let graph_pane = run.read(cx, |ws, _| ws.first_of_kind("graph"));
    if let Some(id) = &graph_pane {
        let id = id.clone();
        run.act(cx, |ws, window, cx| ws.activate(&id, true, window, cx));
    }
    run.settled(20_000, cx).await;
    let filter = run.with_graph(cx, |g, _, _| g.filter().clone());
    let expected =
        std::fs::read_to_string(scratch_dir().join("camera.json")).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    let camera = run.camera(cx);
    let saved = note_model::graph::Camera::read(expected.as_ref());
    check.ok("the graph pane comes back after a restart", graph_pane.is_some(), "no graph pane");
    check.ok(
        "its filters and neighbourhood come back",
        filter.as_ref().is_some_and(|f| f.tags && !f.orphans && f.focus == "Hub.md" && f.depth == 2),
        format!("{filter:?}"),
    );
    check.ok(
        "its camera comes back",
        saved.is_some_and(|s| (s.scale - camera.scale).abs() < 1e-4 && (s.x - camera.x).abs() < 1e-3 && !camera.automatic),
        format!("{saved:?} vs {camera:?}"),
    );
    let (n, _) = run.counts(cx);
    check.ok("the restored neighbourhood is drawn", n == 19, format!("{n} nodes"));
    run.shot("graph-restored", cx);
}
