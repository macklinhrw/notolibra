//! The pane workspace's off-screen checks (`NOTOLIBRA_CAPTURE=<dir/name.png>
//! NOTOLIBRA_PANES_TEST=<steps>`), through real pointer and key events in a
//! hidden window. The run gets a scratch vault under the temporary folder
//! ([`scratch_vault`]) and its layout lives in the run's profile (or
//! `NOTOLIBRA_LAYOUT_DIR`), so nothing real is opened or saved.
//!
//! Steps (comma-separated; `all` runs the first group):
//! - `shots`: pictures of the default arrangement, three tabs, a hovered
//!   tab, a split opening (mid-motion and settled), maximized, the pane
//!   menu and narrow icon tabs, beside the capture path, for comparison with
//!   `scripts/native-editor/capture-electron-panes.mjs`'s.
//! - `drag`: a tab dragged onto another group's side (the preview, then the
//!   drop), into another strip at a position, back onto its own position
//!   (no change) and cancelled with Escape; a whole group ⌥-dragged; checks
//!   the layouts and that each note keeps its editor entity.
//! - `page-tabdrag`: a browser tab, beside notes in its strip, dragged
//!   along its strip and onto another after the page was clicked, had text
//!   selected, lost a press's release or was hovered; then in a maximized
//!   group, where it reorders but can't split the pane.
//! - `keys`: ⌘\, ⇧⌘\, F6, ⇧F6, ⇧⌘M, ⇧⌘↵ and ⌘W through key events.
//! - `divider`: a divider dragged 60px and back, pushing past a minimum,
//!   and cancelled with Escape.
//! - `close`: closing tabs and groups; the neighbour takes the space, the
//!   most recently viewed tab takes over.
//! - `anchors`: links to headings and blocks, shown from the first frame
//!   (`check/anchors.rs`).
//! - `persist`: saves the arrangement's summary beside the layout; a second
//!   run with `restore` (and the same `NOTOLIBRA_LAYOUT_DIR`) compares the
//!   restored one, and checks that an unreadable preference falls back.
//! - `tabswitch`: tab switches to never-shown, recent and long-hidden
//!   tabs, timed from the press to the swap frame and to complete
//!   contents (`check/tabs.rs`).
//! - `unload`: tab unloading on a fake clock, its exemptions, memory, and
//!   views returning to their places (`check/tabs.rs`).
//! - `workspaces`, `workspaces-persist`/`workspaces-restore` and
//!   `workspaces-perf`: Zen-style workspaces (`check/workspaces.rs`).
//! - `layout`: Edit layout's tiles, by pointer and keys
//!   (`check/layout.rs`).
//! - `newtab`: the +'s choice of the Applets launcher or the home page,
//!   the home page and the search engine (Settings → Web pages).
//! - `icons`: pictures of every place the app draws icons, beside the
//!   Electron capture's (`check/icons.rs`); run it alone.
//! - `perf`: drives a divider drag, a tab drag across groups with its drop
//!   preview, splits opening and closing, and maximize and restore at a
//!   simulated 120 Hz display (`perf` below), with and without a browser
//!   page on screen, and logs frame intervals and the main thread's work.
//!
//! Each check logs `panes: PASS` or `panes: FAIL`, then a summary.

mod anchors;
mod icons;
mod layout;
mod tabs;
mod workspaces;

use super::{PaneContent, PaneWorkspace, perf};
use crate::capture::mac;
use gpui_kit::*;
use pane_layout::geometry::{self, Edge};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const NOTES: &[(&str, &str)] = &[
    ("Welcome.md", "# A connected workspace\n\n[[Practice]] · [[Reference]]\n\nKeep notes and references side by side.\n\n- Read the source\n- Write your own explanation\n"),
    ("Practice.md", "# Practice\n\n[[Welcome]] · [[Reference]]\n\nPractice in small steps.\n\n- One thing at a time\n- Then the next\n"),
    ("Reference.md", "# Reference\n\n[[Welcome]]\n\nKeep the original context nearby.\n\nA longer paragraph, so the note has some text to wrap when its pane narrows and grows again during the checks.\n"),
];

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-panes-test-{}", std::process::id()))
}

/// Writes the check's notes to a fresh scratch vault and returns it.
pub fn scratch_vault() -> PathBuf {
    let vault = scratch_dir().join("Notes");
    let _ = std::fs::remove_dir_all(&vault);
    let _ = std::fs::create_dir_all(&vault);
    for (name, text) in NOTES {
        let _ = std::fs::write(vault.join(name), text);
    }
    // The ribbon these checks click (the left pane toggle at the top,
    // Settings at the foot); the default is now Macklin's layout.
    let _ = std::fs::create_dir_all(vault.join(".second-brain"));
    let _ = std::fs::write(vault.join(".second-brain/settings.md"), super::ribbon::classic_settings());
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
            log::info!("panes: PASS {name}");
        } else {
            log::error!("panes: FAIL {name}: {detail}");
            self.failed.push(name.to_owned());
        }
    }

    /// Asserts that no window of the run showed on screen since `watch`
    /// began, nor a moment after (`capture::screen_guard`).
    async fn off_screen(&mut self, name: &str, watch: crate::capture::screen_guard::Watch, cx: &AsyncApp) {
        let result = watch.finish(Duration::from_millis(300), cx).await;
        self.ok(&format!("nothing on screen {name}"), result.is_ok(), result.err().unwrap_or_default());
    }
}

/// The hidden window and its workspace, with the event helpers.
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

    /// Draws frames 8 ms apart until motion settles (or `max` frames).
    async fn settle(&self, max: usize, cx: &mut AsyncApp) -> usize {
        for frame in 0..max {
            self.nudge(cx);
            self.draw();
            self.wait(8, cx).await;
            if !self.read(cx, |ws, _| ws.motion_animating()) {
                return frame + 1;
            }
        }
        max
    }

    /// Asks the workspace for a frame: the test window is off screen and
    /// never active, so gpui wouldn't deliver animation frames by itself
    /// (README, "Background verification").
    fn nudge(&self, cx: &mut AsyncApp) {
        let _ = cx.update(|cx| self.workspace.update(cx, |_, cx| cx.notify()));
    }

    fn shot(&self, name: &str) {
        self.draw();
        let file = self.dir.join(format!("{}-{name}.png", self.stem));
        match mac::save_window_png(self.ns(), &file) {
            Ok(()) => log::info!("panes: saved {}", file.display()),
            Err(error) => log::error!("panes: cannot save {}: {error:#}", file.display()),
        }
    }

    fn read<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&PaneWorkspace, &App) -> R) -> R {
        cx.update(|cx| {
            let ws = self.workspace.read(cx);
            f(ws, cx)
        })
    }

    fn act(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut PaneWorkspace, &mut Window, &mut Context<PaneWorkspace>)) {
        let workspace = self.workspace.clone();
        let _ = self.window.update(cx, |_, window, cx| workspace.update(cx, |ws, cx| f(ws, window, cx)));
    }

    fn with_window<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut Window, &mut App) -> R) -> Option<R> {
        self.window.update(cx, |_, window, cx| f(window, cx)).ok()
    }

    fn mouse(&self, kind: mac::MouseKind, x: f32, y: f32) {
        mac::send_mouse(self.ns(), kind, x as f64, y as f64);
    }

    /// A press, moves in `steps` 8 ms apart along a straight line, and a
    /// release (unless `release` is false). Draws after every event.
    async fn drag(&self, from: (f32, f32), to: (f32, f32), steps: usize, release: bool, cx: &mut AsyncApp) {
        self.mouse(mac::MouseKind::Down, from.0, from.1);
        self.draw();
        for step in 1..=steps {
            let t = step as f32 / steps as f32;
            self.mouse(mac::MouseKind::Dragged, from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            self.nudge(cx);
            self.draw();
            self.wait(8, cx).await;
        }
        if release {
            self.mouse(mac::MouseKind::Up, to.0, to.1);
            self.draw();
        }
    }

    fn key(&self, code: u16, text: &str, modifiers: usize) {
        mac::post_key_with(self.ns(), code, text, modifiers);
        self.draw();
    }
}

/// Pane, group and geometry queries, by note title.
impl PaneWorkspace {
    fn motion_animating(&self) -> bool {
        self.motion.animating_for_check()
    }

    fn pane_titled(&self, title: &str) -> Vec<String> {
        self.ordered_panes().into_iter().filter(|id| self.title(id).title.as_ref() == title).collect()
    }

    fn group_rect(&self, group: &str) -> Option<geometry::Bounds> {
        let rect = geometry::group_bounds(&self.layout).get(group).copied()?;
        Some(if self.is_maximized(group) { self.area() } else { rect })
    }

    /// The centre of a pane's tab, in window points.
    fn tab_center(&self, pane: &str) -> Option<(f32, f32)> {
        let group = self.layout.group_of(pane)?.id.clone();
        let (x, width) = self.motion.tab_rect(pane)?;
        let rect = self.group_rect(&group)?;
        Some((x + width / 2. + f32::from(self.drag.origin().x), rect.y as f32 + 20. + f32::from(self.drag.origin().y)))
    }

    fn note_entity(&self, pane: &str) -> Option<EntityId> {
        match self.contents.get(pane) {
            Some(PaneContent::Note(note)) => Some(note.entity_id()),
            _ => None,
        }
    }

    fn summary(&self) -> String {
        let groups: Vec<String> = self
            .layout
            .groups()
            .iter()
            .map(|g| {
                let titles: Vec<String> = g.views.iter().map(|v| self.title(v).title.to_string()).collect();
                let rect = geometry::group_bounds(&self.layout).get(&g.id).copied().unwrap_or_default();
                format!("{}[{}]@{:.0},{:.0} {:.0}x{:.0}", g.id.chars().take(8).collect::<String>(), titles.join("|"), rect.x, rect.y, rect.width, rect.height)
            })
            .collect();
        groups.join(" ")
    }
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(ns) = window
        .update(cx, |_, window, _| mac::ns_window(window).map(|p| p as usize))
        .ok()
        .flatten()
    else {
        log::error!("panes: no window");
        return;
    };
    let run = Run {
        workspace,
        window,
        ns,
        dir: path.parent().map(Path::to_owned).unwrap_or_else(std::env::temp_dir),
        stem: path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "native".into()),
    };
    perf::DRIVEN.store(true, std::sync::atomic::Ordering::Relaxed);
    let mut check = Check { passed: 0, failed: Vec::new() };
    let steps = std::env::var("NOTOLIBRA_PANES_TEST").unwrap_or_default();
    let steps: Vec<&str> = if steps == "1" || steps == "all" {
        vec!["shots", "drag", "keys", "divider", "close", "drafts", "links", "web-link", "page-reveal", "history", "toggles", "toggle-motion", "titlebar", "page-tabdrag", "strip", "idle", "anchors", "workspaces", "layout", "newtab", "persist"]
    } else {
        steps.split(',').collect()
    };
    // A restart check names its vault (`NOTOLIBRA_VAULT`, under the
    // temporary folder) so both runs open the same one.
    let vault = run.read(cx, |ws, _| ws.vault.clone());
    if vault.starts_with(std::env::temp_dir()) || vault.starts_with("/tmp") || vault.starts_with("/private/tmp") {
        for (name, text) in NOTES {
            if !vault.join(name).exists() {
                let _ = std::fs::write(vault.join(name), text);
            }
        }
    }
    // Let the page and the notes load.
    for _ in 0..20 {
        run.draw();
        run.wait(50, cx).await;
    }
    log::info!("panes: start {}", run.read(cx, |ws, _| ws.summary()));
    for step in steps {
        reset(&run, cx).await;
        // Nothing of the run may show on screen during a step (a drag that
        // became a system drag did; `capture::screen_guard`). Timing steps
        // go unwatched, so the guard's fast polling doesn't disturb them.
        let watch = (!matches!(step, "perf" | "tabswitch")).then(crate::capture::screen_guard::watch);
        match step {
            "shots" => shots(&run, &mut check, cx).await,
            "drag" => drag(&run, &mut check, cx).await,
            "keys" => keys(&run, &mut check, cx).await,
            "divider" => divider(&run, &mut check, cx).await,
            "close" => close(&run, &mut check, cx).await,
            "persist" => persist(&run, &mut check, cx, false).await,
            "drafts" => drafts(&run, &mut check, cx).await,
            "links" => links(&run, &mut check, cx).await,
            "anchors" => anchors::anchors(&run, &mut check, cx).await,
            "web-link" => web_link(&run, &mut check, cx).await,
            "page-reveal" => page_reveal(&run, &mut check, cx).await,
            "history" => history(&run, &mut check, cx).await,
            "toggles" => toggles(&run, &mut check, cx).await,
            "strip" => strip(&run, &mut check, cx).await,
            "idle" => idle(&run, &mut check, cx).await,
            "titlebar" => titlebar(&run, &mut check, cx).await,
            "page-tabdrag" => page_tab_drag(&run, &mut check, cx).await,
            "toggle-motion" => toggle_motion(&run, &mut check, cx).await,
            "restore" => persist(&run, &mut check, cx, true).await,
            "perf" => performance(&run, cx).await,
            "icons" => icons::icons(&run, &mut check, cx).await,
            "tabswitch" => tabs::tab_switch(&run, &mut check, cx).await,
            "unload" => tabs::unload(&run, &mut check, cx).await,
            "workspaces" => workspaces::workspaces(&run, &mut check, cx).await,
            "layout" => layout::layout_editor(&run, &mut check, cx).await,
            "newtab" => new_tab_choice(&run, &mut check, cx).await,
            "workspaces-persist" => workspaces::persist(&run, &mut check, cx, false).await,
            "workspaces-restore" => workspaces::persist(&run, &mut check, cx, true).await,
            "workspaces-perf" => workspaces::perf(&run, &mut check, cx).await,
            other => log::error!("panes: unknown step {other}"),
        }
        if let Some(watch) = watch {
            check.off_screen(&format!("during the {step} step"), watch, cx).await;
        }
    }
    log::info!("panes: {} passed, {} failed {:?}", check.passed, check.failed.len(), check.failed);
    let _ = std::fs::remove_dir_all(scratch_dir());
}

/// Back to a known arrangement: Files | Welcome (kept) | browser, unless
/// this is the restore step.
async fn reset(run: &Run, cx: &mut AsyncApp) {
    if std::env::var("NOTOLIBRA_PANES_TEST").is_ok_and(|s| s.contains("restore")) {
        return;
    }
    run.act(cx, |ws, window, cx| {
        let vault = ws.vault.clone();
        let url = ws.default_url.clone();
        let size = (ws.layout.grid.width, ws.layout.grid.height);
        let ids: Vec<String> = ws.ordered_panes();
        for id in ids {
            ws.unmount(&id, cx);
            ws.contents.remove(&id);
        }
        ws.maximized = None;
        ws.split_origins.clear();
        let mut layout = super::default_layout(&vault, &url, size.0, size.1);
        for pane in layout.panels.values_mut() {
            if pane.kind == "note" {
                pane.keep();
            }
        }
        ws.intent = Some(pane_layout::sizing::initial_sizing(&layout));
        ws.measured = Some(layout.clone());
        ws.layout = layout;
        ws.toggles = Default::default();
        ws.navigation = Default::default();
        ws.record_active_visits();
        ws.motion.snap_next();
        ws.after_change(window, cx);
    });
    run.settle(60, cx).await;
}

fn note_group(ws: &PaneWorkspace, title: &str) -> Option<String> {
    let pane = ws.pane_titled(title).into_iter().next()?;
    Some(ws.layout.group_of(&pane)?.id.clone())
}

async fn open_tabs(run: &Run, cx: &mut AsyncApp) {
    run.act(cx, |ws, window, cx| {
        let vault = ws.vault.clone();
        ws.open_file(&vault.join("Practice.md"), true, window, cx);
        ws.open_file(&vault.join("Reference.md"), true, window, cx);
    });
    run.settle(60, cx).await;
}

async fn shots(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    run.shot("default");
    open_tabs(run, cx).await;
    let tabs = run.read(cx, |ws, _| note_group(ws, "Welcome").and_then(|g| ws.layout.group(&g).map(|g| g.views.len())));
    check.ok("three tabs in the note group", tabs == Some(3), format!("{tabs:?}"));
    run.shot("three-tabs");
    if let Some((x, y)) = run.read(cx, |ws, _| ws.pane_titled("Practice").first().and_then(|p| ws.tab_center(p))) {
        run.mouse(mac::MouseKind::Moved, x, y);
        run.draw();
        run.wait(50, cx).await;
        run.shot("three-tabs-hover");
        run.mouse(mac::MouseKind::Moved, 5., 600.);
    }
    // A split opening: a frame mid-motion, then settled.
    let before = run.read(cx, |ws, _| ws.layout.groups().len());
    run.act(cx, |ws, window, cx| {
        if let Some(id) = ws.pane_titled("Reference").first().cloned() {
            ws.split(&id, Edge::Right, true, window, cx);
        }
    });
    for _ in 0..4 {
        run.nudge(cx);
        run.draw();
        run.wait(8, cx).await;
    }
    run.shot("split-mid");
    let frames = run.settle(80, cx).await;
    run.shot("split-right");
    let after = run.read(cx, |ws, _| ws.layout.groups().len());
    check.ok("split right adds a group", after == before + 1, format!("{before} → {after}"));
    log::info!("panes: the split settled in {frames} frames{}", if super::motion::reduce_motion() { " (Reduce motion)" } else { "" });
    check.ok("a split settles within 200 ms", frames <= 26, format!("{frames} frames"));
    // Maximize, mid-motion and settled, then restore.
    run.act(cx, |ws, window, cx| {
        if let Some(group) = note_group(ws, "Welcome") {
            ws.toggle_maximize(&group, window, cx);
        }
    });
    for _ in 0..4 {
        run.nudge(cx);
        run.draw();
        run.wait(8, cx).await;
    }
    run.shot("maximize-mid");
    run.settle(80, cx).await;
    run.shot("maximized");
    run.act(cx, |ws, window, cx| {
        if let Some(group) = ws.maximized.clone() {
            ws.toggle_maximize(&group, window, cx);
        }
    });
    run.settle(80, cx).await;
    // The pane menu, from the header's ⋯.
    if let Some((x, y)) = run.read(cx, |ws, _| {
        let group = note_group(ws, "Welcome")?;
        let rect = ws.group_rect(&group)?;
        let inset = if (rect.x + rect.width) >= ws.layout.grid.width - 0.5 { 38. } else { 0. };
        Some(((rect.x + rect.width) as f32 - 4. - 14. - inset + f32::from(ws.drag.origin().x), rect.y as f32 + 19.5))
    }) {
        run.mouse(mac::MouseKind::Down, x, y);
        run.mouse(mac::MouseKind::Up, x, y);
        run.draw();
        run.wait(100, cx).await;
        run.draw();
        run.shot("pane-menu");
        run.key(53, "\u{1b}", 0);
        run.wait(50, cx).await;
    }
    // Narrow: icon tabs once the note group is small.
    run.act(cx, |ws, window, cx| {
        if let Some(group) = note_group(ws, "Welcome") {
            let width = ws.group_rect(&group).map_or(0., |r| r.width);
            ws.resize_edge(&group, Edge::Right, 300. - width, window, cx);
        }
    });
    run.settle(60, cx).await;
    run.shot("narrow");
}

async fn drag(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_tabs(run, cx).await;
    run.act(cx, |ws, window, cx| {
        if let Some(id) = ws.pane_titled("Reference").first().cloned() {
            ws.split(&id, Edge::Right, true, window, cx);
        }
    });
    run.settle(80, cx).await;
    // Practice's editor before the move.
    let (practice, entity) = run.read(cx, |ws, _| {
        let id = ws.pane_titled("Practice").first().cloned().unwrap_or_default();
        (id.clone(), ws.note_entity(&id))
    });
    // Practice hasn't shown yet: show it once so it has a view.
    run.act(cx, |ws, window, cx| ws.activate(&practice, false, window, cx));
    run.settle(30, cx).await;
    let entity = entity.or_else(|| run.read(cx, |ws, _| ws.note_entity(&practice)));
    let start = run.read(cx, |ws, _| ws.tab_center(&practice));
    // Onto the right half of the second Reference group.
    let target = run.read(cx, |ws, _| {
        let reference = ws.pane_titled("Reference");
        let group = ws.layout.group_of(reference.last()?)?.id.clone();
        let rect = ws.group_rect(&group)?;
        let ox = f32::from(ws.drag.origin().x);
        Some((group, ((rect.x + rect.width * 0.5) as f32 + ox, (rect.y + rect.height * 0.85) as f32)))
    });
    let (Some(start), Some((target_group, to))) = (start, target) else {
        check.ok("drag setup", false, "no tab or target");
        return;
    };
    run.drag(start, to, 24, false, cx).await;
    run.wait(30, cx).await;
    run.settle(10, cx).await;
    let label = run.read(cx, |ws, _| ws.motion.preview.as_ref().map(|p| p.label.to_string()));
    check.ok("the drop preview names its target", label.as_deref() == Some("Below Reference"), format!("{label:?}"));
    run.shot("drag-preview");
    run.mouse(mac::MouseKind::Up, to.0, to.1);
    run.settle(60, cx).await;
    let after = run.read(cx, |ws, _| {
        let group = ws.layout.group_of(&practice)?.clone();
        let rect = ws.group_rect(&group.id)?;
        let target = ws.group_rect(&target_group)?;
        Some((group.views.len(), rect.y > target.y, ws.note_entity(&practice)))
    });
    check.ok("dropping on a side makes a split there", matches!(after, Some((1, true, _))), format!("{after:?}"));
    check.ok("the moved note keeps its editor", after.and_then(|a| a.2) == entity && entity.is_some(), format!("{entity:?} → {:?}", after.and_then(|a| a.2)));
    run.shot("drag-dropped");

    // Into another strip at a position: Practice before Welcome.
    let welcome = run.read(cx, |ws, _| ws.pane_titled("Welcome").first().cloned()).unwrap_or_default();
    let (from, to) = run.read(cx, |ws, _| (ws.tab_center(&practice), ws.tab_center(&welcome)));
    if let (Some(from), Some(to)) = (from, to) {
        // Just inside Welcome's leading half: before it.
        let to = (to.0 - 10., to.1);
        run.drag(from, to, 20, false, cx).await;
        run.settle(10, cx).await;
        run.shot("drag-insert");
        run.mouse(mac::MouseKind::Up, to.0, to.1);
        run.settle(60, cx).await;
        let views = run.read(cx, |ws, _| ws.layout.group_of(&welcome).map(|g| g.views.iter().map(|v| ws.title(v).title.to_string()).collect::<Vec<_>>()));
        check.ok("a tab dropped on a strip goes at the pointer", views.as_ref().is_some_and(|v| v.first().map(String::as_str) == Some("Practice")), format!("{views:?}"));
        check.ok("an emptied source group disappears", run.read(cx, |ws, _| ws.layout.groups().len()) == 4, run.read(cx, |ws, _| ws.summary()));
        check.ok("the note still has its editor", run.read(cx, |ws, _| ws.note_entity(&practice)) == entity, "replaced");
    }

    // Back onto its own position: nothing changes.
    let before = run.read(cx, |ws, _| ws.summary());
    if let Some(from) = run.read(cx, |ws, _| ws.tab_center(&practice)) {
        run.drag(from, (from.0 + 6., from.1), 6, true, cx).await;
        run.settle(30, cx).await;
        check.ok("a tab dropped on its own place changes nothing", run.read(cx, |ws, _| ws.summary()) == before, run.read(cx, |ws, _| ws.summary()));
    }
    // Escape cancels.
    if let Some(from) = run.read(cx, |ws, _| ws.tab_center(&practice)) {
        run.drag(from, (from.0 + 400., from.1 + 300.), 12, false, cx).await;
        run.key(53, "\u{1b}", 0);
        run.mouse(mac::MouseKind::Up, from.0 + 400., from.1 + 300.);
        run.settle(30, cx).await;
        check.ok("Escape cancels a drag", run.read(cx, |ws, _| ws.summary()) == before, run.read(cx, |ws, _| ws.summary()));
    }
    // A whole group, ⌥-dragged onto the Files group's centre: they swap.
    let files = run.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.layout.panels[id].kind == "files"));
    let pair = run.read(cx, |ws, _| {
        let files = files.clone()?;
        let group = ws.layout.group_of(&files)?.id.clone();
        let rect = ws.group_rect(&group)?;
        let ox = f32::from(ws.drag.origin().x);
        Some((ws.tab_center(&welcome)?, ((rect.x + rect.width / 2.) as f32 + ox, (rect.y + rect.height / 2.) as f32), group))
    });
    if let Some((from, to, files_group)) = pair {
        let welcome_group = run.read(cx, |ws, _| ws.layout.group_of(&welcome).map(|g| g.id.clone()));
        let before = run.read(cx, |ws, _| ws.group_rect(welcome_group.as_deref().unwrap_or_default()));
        mac::send_mouse_with(run.ns(), mac::MouseKind::Down, from.0 as f64, from.1 as f64, 1 << 19);
        run.draw();
        for step in 1..=16 {
            let t = step as f32 / 16.;
            run.mouse(mac::MouseKind::Dragged, from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            run.nudge(cx);
            run.draw();
            run.wait(8, cx).await;
        }
        let label = run.read(cx, |ws, _| ws.motion.preview.as_ref().map(|p| p.label.to_string()));
        run.mouse(mac::MouseKind::Up, to.0, to.1);
        run.settle(60, cx).await;
        let after = run.read(cx, |ws, _| ws.group_rect(&files_group));
        check.ok("⌥-dragging a pane onto another's centre swaps them", label.as_deref() == Some("Swap with Files") && after == before, format!("{label:?} {before:?} {after:?}"));
    }
}

async fn keys(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_tabs(run, cx).await;
    // Focus the note so the keys reach the workspace through it.
    let reference = run.read(cx, |ws, _| ws.pane_titled("Reference").first().cloned()).unwrap_or_default();
    run.act(cx, |ws, window, cx| ws.activate(&reference, true, window, cx));
    run.settle(10, cx).await;
    let groups = |run: &Run, cx: &mut AsyncApp| run.read(cx, |ws, _| ws.layout.groups().len());
    let before = groups(run, cx);
    run.key(42, "\\", mac::CMD);
    run.settle(60, cx).await;
    check.ok("⌘\\ splits right", groups(run, cx) == before + 1, run.read(cx, |ws, _| ws.summary()));
    run.key(42, "\\", mac::CMD | mac::SHIFT);
    run.settle(60, cx).await;
    let vertical = run.read(cx, |ws, _| {
        let id = ws.active_pane()?;
        let group = ws.layout.group_of(&id)?.id.clone();
        let rect = ws.group_rect(&group)?;
        Some(rect.y > 1.)
    });
    check.ok("⇧⌘\\ splits down", groups(run, cx) == before + 2 && vertical == Some(true), run.read(cx, |ws, _| ws.summary()));
    let active = run.read(cx, |ws, _| ws.active_group());
    run.key(97, "\u{F709}", 0);
    run.settle(10, cx).await;
    let next = run.read(cx, |ws, _| ws.active_group());
    run.key(97, "\u{F709}", mac::SHIFT);
    run.settle(10, cx).await;
    let back = run.read(cx, |ws, _| ws.active_group());
    check.ok("F6 and ⇧F6 move between groups", next != active && back == active, format!("{active:?} {next:?} {back:?}"));
    run.key(46, "m", mac::CMD | mac::SHIFT);
    run.settle(80, cx).await;
    let maximized = run.read(cx, |ws, _| ws.maximized.clone());
    run.key(46, "m", mac::CMD | mac::SHIFT);
    run.settle(80, cx).await;
    check.ok("⇧⌘M maximizes and restores", maximized.is_some() && maximized == active && run.read(cx, |ws, _| ws.maximized.is_none()), format!("{maximized:?}"));
    // A preview kept with ⇧⌘↵: open a clean preview first.
    run.act(cx, |ws, window, cx| {
        let vault = ws.vault.clone();
        ws.open_file(&vault.join("Welcome.md"), false, window, cx);
    });
    run.settle(30, cx).await;
    let pane = run.read(cx, |ws, _| ws.active_pane()).unwrap_or_default();
    run.act(cx, |ws, window, cx| ws.focus_pane(&pane, window, cx));
    run.key(36, "\r", mac::CMD | mac::SHIFT);
    run.draw();
    check.ok("⇧⌘↵ keeps the preview", run.read(cx, |ws, _| ws.pane(&pane).is_some_and(|p| !p.is_preview())), "still a preview");
    let count = run.read(cx, |ws, _| ws.layout.panels.len());
    run.key(13, "w", mac::CMD);
    run.settle(60, cx).await;
    check.ok("⌘W closes the active tab", run.read(cx, |ws, _| ws.layout.panels.len()) == count - 1, run.read(cx, |ws, _| ws.summary()));
}

async fn divider(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let files = run.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.layout.panels[id].kind == "files")).unwrap_or_default();
    let welcome = run.read(cx, |ws, _| ws.pane_titled("Welcome").first().cloned()).unwrap_or_default();
    let entity = run.read(cx, |ws, _| ws.note_entity(&welcome));
    let width = |run: &Run, cx: &mut AsyncApp| run.read(cx, |ws, _| geometry::pane_bounds(&ws.layout, &files).map_or(0., |b| b.width));
    let before = width(run, cx);
    let ox = run.read(cx, |ws, _| f32::from(ws.drag.origin().x));
    let x = before as f32 + ox;
    run.drag((x, 500.), (x + 60., 500.), 15, true, cx).await;
    run.settle(10, cx).await;
    let after = width(run, cx);
    check.ok("a divider follows the pointer", (after - before - 60.).abs() < 1.5, format!("{before} → {after}"));
    check.ok("resizing keeps the note's editor", run.read(cx, |ws, _| ws.note_entity(&welcome)) == entity, "replaced");
    // Mid-drag the boundary is where the pointer is.
    run.drag((x + 60., 500.), (x + 20., 500.), 10, false, cx).await;
    let mid = width(run, cx);
    check.ok("mid-drag the boundary is under the pointer", (mid - before - 20.).abs() < 1.5, format!("{mid}"));
    run.key(53, "\u{1b}", 0);
    run.mouse(mac::MouseKind::Up, x + 20., 500.);
    run.settle(10, cx).await;
    check.ok("Escape restores the divider", (width(run, cx) - after).abs() < 0.5, format!("{}", width(run, cx)));
    // Far left: Files stops at its minimum.
    let x = width(run, cx) as f32 + ox;
    run.drag((x, 500.), (x - 400., 500.), 10, true, cx).await;
    check.ok("a pane stops at its minimum width", (width(run, cx) - 180.).abs() < 0.5, format!("{}", width(run, cx)));
    // The note group's right edge pushes the browser to its minimum, then stops.
    let note_group = run.read(cx, |ws, _| ws.layout.group_of(&welcome).map(|g| g.id.clone())).unwrap_or_default();
    let rect = run.read(cx, |ws, _| ws.group_rect(&note_group)).unwrap_or_default();
    let edge = (rect.x + rect.width) as f32 + ox;
    run.drag((edge, 500.), (edge + 2000., 500.), 10, true, cx).await;
    let browser = run.read(cx, |ws, _| {
        let id = ws.ordered_panes().into_iter().find(|id| ws.layout.panels[id].kind == "browser")?;
        geometry::pane_bounds(&ws.layout, &id).map(|b| b.width)
    });
    check.ok("pushing a neighbour stops at its minimum", browser.is_some_and(|w| (w - 180.).abs() < 0.5), format!("{browser:?}"));
    run.shot("divider");
}

async fn close(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_tabs(run, cx).await;
    // Recency: view Practice, then Reference; closing Reference shows Practice.
    let ids = run.read(cx, |ws, _| (ws.pane_titled("Welcome")[0].clone(), ws.pane_titled("Practice")[0].clone(), ws.pane_titled("Reference")[0].clone()));
    run.act(cx, |ws, window, cx| {
        ws.activate(&ids.1, false, window, cx);
        ws.activate(&ids.0, false, window, cx);
        ws.activate(&ids.2, false, window, cx);
    });
    run.settle(10, cx).await;
    run.act(cx, |ws, window, cx| ws.close(&ids.2, window, cx));
    run.settle(60, cx).await;
    let active = run.read(cx, |ws, _| ws.active_pane());
    check.ok("closing a tab shows the most recently viewed", active.as_ref() == Some(&ids.0), format!("{active:?}"));
    // A split closed returns its space to the group it came from.
    let before = run.read(cx, |ws, _| ws.summary());
    let group = run.read(cx, |ws, _| ws.layout.group_of(&ids.0).map(|g| g.id.clone())).unwrap_or_default();
    let width = run.read(cx, |ws, _| ws.group_rect(&group).map(|r| r.width)).unwrap_or_default();
    run.act(cx, |ws, window, cx| ws.split(&ids.0, Edge::Right, true, window, cx));
    run.settle(60, cx).await;
    let new = run.read(cx, |ws, _| ws.active_pane()).unwrap_or_default();
    run.act(cx, |ws, window, cx| ws.close(&new, window, cx));
    let frames = run.settle(80, cx).await;
    run.shot("closed");
    let restored = run.read(cx, |ws, _| ws.group_rect(&group).map(|r| r.width)).unwrap_or_default();
    check.ok("closing a split gives its space back", (restored - width).abs() < 0.5 && run.read(cx, |ws, _| ws.summary()) == before, format!("{width} → {restored}"));
    check.ok("closing settles within 200 ms", frames <= 26, format!("{frames} frames"));
    // The last tab of a group: the group disappears, the neighbour grows.
    let groups = run.read(cx, |ws, _| ws.layout.groups().len());
    let browser = run.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.layout.panels[id].kind == "browser")).unwrap_or_default();
    run.act(cx, |ws, window, cx| ws.close(&browser, window, cx));
    run.settle(80, cx).await;
    let grown = run.read(cx, |ws, _| ws.group_rect(&group).map(|r| r.x + r.width));
    check.ok("an empty group disappears and its neighbour absorbs it", run.read(cx, |ws, _| ws.layout.groups().len()) == groups - 1 && grown.is_some_and(|right| (right - ws_width(run, cx)).abs() < 0.5), run.read(cx, |ws, _| ws.summary()));
}

fn ws_width(run: &Run, cx: &mut AsyncApp) -> f64 {
    run.read(cx, |ws, _| ws.layout.grid.width)
}

async fn persist(run: &Run, check: &mut Check, cx: &mut AsyncApp, restoring: bool) {
    let dir = std::env::var_os("NOTOLIBRA_LAYOUT_DIR").map(PathBuf::from).unwrap_or_else(|| run.dir.clone());
    let expected = dir.join("panes-expected.txt");
    if restoring {
        let want = std::fs::read_to_string(&expected).unwrap_or_default();
        let have = run.read(cx, |ws, _| ws.summary());
        check.ok("the arrangement is restored at launch", want.trim() == have.trim(), format!("\n  saved    {want}\n  restored {have}"));
        // An unreadable preference falls back to a usable arrangement.
        let scratch = scratch_dir().join("bad-layouts");
        let vault = run.read(cx, |ws, _| ws.vault.clone());
        let mut store = super::store::LayoutStore::new(&scratch, &vault);
        let _ = std::fs::create_dir_all(&scratch);
        let _ = std::fs::write(store.file(), "{ \"version\": 1, \"layout\": { \"panels\": {");
        let saved = store.load();
        check.ok("an unreadable layout is refused", saved.layout.is_none() && saved.unreadable, "accepted");
        // A missing note keeps a retryable pane.
        let missing = run.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| matches!(ws.contents.get(id), Some(PaneContent::Missing))));
        check.ok("a missing note keeps its pane", missing.is_some(), "no missing pane");
        if let Some(missing) = missing {
            let _ = std::fs::write(vault.join("Gone.md"), "# Back again\n");
            run.act(cx, |ws, window, cx| ws.retry(&missing, window, cx));
            run.draw();
            check.ok("retrying a missing note opens it", run.read(cx, |ws, _| matches!(ws.contents.get(&missing), Some(PaneContent::Note(_)))), "still missing");
        }
        return;
    }
    // An arrangement worth restoring: three tabs, a split, a moved divider,
    // and a note that will be missing next time.
    open_tabs(run, cx).await;
    let _ = std::fs::write(run.read(cx, |ws, _| ws.vault.join("Gone.md")), "# Soon gone\n");
    run.act(cx, |ws, window, cx| {
        let vault = ws.vault.clone();
        ws.open_file(&vault.join("Gone.md"), true, window, cx);
        if let Some(id) = ws.pane_titled("Practice").first().cloned() {
            ws.split(&id, Edge::Bottom, false, window, cx);
        }
    });
    run.settle(60, cx).await;
    // And Files hidden with the left toggle: restored hidden, its width kept.
    run.act(cx, |ws, window, cx| ws.toggle_pane(super::toggles::Slot::Left, window, cx));
    run.settle(60, cx).await;
    let _ = std::fs::remove_file(run.read(cx, |ws, _| ws.vault.join("Gone.md")));
    let summary = run.read(cx, |ws, _| ws.summary());
    let _ = std::fs::write(&expected, &summary);
    super::store::flush();
    let file = run.read(cx, |ws, _| ws.store.file().to_owned());
    check.ok("the layout is saved", file.is_file(), file.display());
    log::info!("panes: saved arrangement {summary} to {}", file.display());
}

/// One driven frame's measurements.
struct Frame {
    at: Instant,
    /// Sending the event and drawing the frame: the main thread's work.
    work: Duration,
}

fn percentiles(name: &str, mut values: Vec<f64>) {
    if values.is_empty() {
        log::info!("perf {name}: none");
        return;
    }
    values.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let at = |q: f64| values[((values.len() - 1) as f64 * q).round() as usize];
    log::info!("perf {name}: n {} p50 {:.2} p95 {:.2} max {:.2} ms", values.len(), at(0.5), at(0.95), values[values.len() - 1]);
}

fn report(name: &str, frames: &[Frame]) {
    let ms = |d: Duration| d.as_secs_f64() * 1000.;
    let intervals: Vec<f64> = frames.windows(2).map(|w| ms(w[1].at - w[0].at)).collect();
    let long = intervals.iter().filter(|i| **i > 17.).count();
    percentiles(&format!("{name} frame interval"), intervals);
    percentiles(&format!("{name} frame work"), frames.iter().map(|f| ms(f.work)).collect());
    let renders: Vec<f64> = perf::RENDERS.lock().unwrap().drain(..).map(|(_, d)| ms(d)).collect();
    percentiles(&format!("{name} workspace render"), renders);
    log::info!("perf {name}: {long} frame intervals over 17 ms");
}

/// A simulated 120 Hz display: each tick (8.33 ms after the last began)
/// runs `event` and draws a frame. The test window is off screen and never
/// active, so gpui's display link doesn't run (README, "Background
/// verification"); the driver asks for each frame the way the display link
/// would. An interval longer than a tick means the frame's work, or other
/// work on the main thread, took longer than the display allows.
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
        run.nudge(cx);
        run.draw();
        frames.push(Frame { at, work: at.elapsed() });
    }
    frames
}

async fn performance(run: &Run, cx: &mut AsyncApp) {
    use std::sync::atomic::Ordering;
    open_tabs(run, cx).await;
    run.act(cx, |ws, window, cx| {
        if let Some(id) = ws.pane_titled("Reference").first().cloned() {
            ws.split(&id, Edge::Right, true, window, cx);
        }
    });
    run.settle(80, cx).await;
    for with_browser in [false, true] {
        let suffix = if with_browser { " (browser on screen)" } else { "" };
        if !with_browser {
            // Note and tool panes only: the browser's group closes.
            let browser = run.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.layout.panels[id].kind == "browser"));
            if let Some(browser) = browser {
                run.act(cx, |ws, window, cx| ws.remove(&browser, window, cx));
                run.settle(80, cx).await;
            }
        } else {
            run.act(cx, |ws, window, cx| {
                let group = ws.active_group();
                let id = ws.add(pane_layout::PaneDescriptor::browser(&ws.default_url.clone()), group.as_deref(), Some(Edge::Right), false, window, cx);
                let _ = id;
            });
            run.settle(80, cx).await;
            run.wait(1500, cx).await;
            run.settle(10, cx).await;
        }
        log::info!("perf layout{suffix}: {}", run.read(cx, |ws, _| ws.summary()));
        perf::RENDERS.lock().unwrap().clear();
        perf::ENABLED.store(true, Ordering::Relaxed);

        // A divider drag: 120 moves, 2 px each, there and back.
        let files = run.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.layout.panels[id].kind == "files")).unwrap_or_default();
        let x = run.read(cx, |ws, _| geometry::pane_bounds(&ws.layout, &files).map_or(240., |b| b.width) as f32 + f32::from(ws.drag.origin().x));
        run.mouse(mac::MouseKind::Down, x, 500.);
        let frames = driven(run, 121, cx, |tick, run, _| {
            let offset = if tick <= 60 { tick as f32 * 2. } else { (120 - tick) as f32 * 2. };
            run.mouse(mac::MouseKind::Dragged, x + offset, 500.);
        })
        .await;
        run.mouse(mac::MouseKind::Up, x, 500.);
        report(&format!("divider drag{suffix}"), &frames);

        // A tab dragged across groups, with the drop preview gliding
        // between targets, then dropped.
        let practice = run.read(cx, |ws, _| ws.pane_titled("Practice").first().cloned()).unwrap_or_default();
        run.act(cx, |ws, window, cx| ws.activate(&practice, false, window, cx));
        run.settle(30, cx).await;
        perf::RENDERS.lock().unwrap().clear();
        if let Some(from) = run.read(cx, |ws, _| ws.tab_center(&practice)) {
            let width = ws_width(run, cx) as f32;
            run.mouse(mac::MouseKind::Down, from.0, from.1);
            let frames = driven(run, 150, cx, |tick, run, _| {
                // Across the workspace and back down through the groups.
                let t = tick as f32 / 149.;
                let x = from.0 + (width - 80. - from.0) * (t * 2.).min(1.) - (width * 0.5) * (t * 2. - 1.).max(0.);
                let y = from.1 + 400. * (t * 3.).min(1.);
                run.mouse(mac::MouseKind::Dragged, x, y);
            })
            .await;
            let drop = run.read(cx, |ws, _| ws.motion.preview.as_ref().map(|p| p.label.to_string()));
            let (x, y) = (from.0 + (width - 80. - from.0) - width * 0.5, from.1 + 400.);
            run.mouse(mac::MouseKind::Up, x, y);
            report(&format!("tab drag{suffix}"), &frames);
            log::info!("perf tab drag{suffix}: dropped onto {drop:?}");
            // The drop's motion.
            perf::RENDERS.lock().unwrap().clear();
            let frames = driven(run, 30, cx, |_, _, _| {}).await;
            report(&format!("tab drop motion{suffix}"), &frames);
        }

        // Splits opening and closing, five times each, frame by frame.
        perf::RENDERS.lock().unwrap().clear();
        let mut all = Vec::new();
        for _ in 0..5 {
            // The widest note group splits.
            let source = run.read(cx, |ws, _| {
                ws.pane_titled("Reference").into_iter().max_by_key(|p| ws.layout.group_of(p).and_then(|g| ws.group_rect(&g.id)).map_or(0, |r| r.width as i64))
            }).unwrap_or_default();
            let before = run.read(cx, |ws, _| ws.layout.panels.len());
            run.act(cx, |ws, window, cx| ws.split(&source, Edge::Right, true, window, cx));
            all.extend(driven(run, 28, cx, |_, _, _| {}).await);
            let new = run.read(cx, |ws, _| ws.active_pane()).unwrap_or_default();
            if run.read(cx, |ws, _| ws.layout.panels.len()) != before + 1 {
                log::error!("perf: the split was refused");
                break;
            }
            run.act(cx, |ws, window, cx| ws.close(&new, window, cx));
            all.extend(driven(run, 28, cx, |_, _, _| {}).await);
        }
        report(&format!("split open and close{suffix}"), &all);

        // Maximize and restore, three times.
        perf::RENDERS.lock().unwrap().clear();
        let mut all = Vec::new();
        for _ in 0..3 {
            let group = run.read(cx, |ws, _| ws.pane_titled("Welcome").first().and_then(|p| ws.layout.group_of(p)).map(|g| g.id.clone())).unwrap_or_default();
            run.act(cx, |ws, window, cx| ws.toggle_maximize(&group, window, cx));
            all.extend(driven(run, 28, cx, |_, _, _| {}).await);
            run.act(cx, |ws, window, cx| ws.toggle_maximize(&group, window, cx));
            all.extend(driven(run, 28, cx, |_, _, _| {}).await);
        }
        report(&format!("maximize and restore{suffix}"), &all);
        perf::ENABLED.store(false, Ordering::Relaxed);
    }
    run.shot("perf");
}

/// Types lowercase letters and spaces through real key events.
fn type_text(run: &Run, text: &str) {
    for ch in text.chars() {
        let code: u16 = match ch {
            'a' => 0, 's' => 1, 'd' => 2, 'f' => 3, 'h' => 4, 'g' => 5, 'z' => 6, 'x' => 7, 'c' => 8, 'v' => 9, 'b' => 11, 'q' => 12,
            'w' => 13, 'e' => 14, 'r' => 15, 'y' => 16, 't' => 17, 'o' => 31, 'u' => 32, 'i' => 34, 'p' => 35, 'l' => 37, 'j' => 38,
            'k' => 40, 'n' => 45, 'm' => 46, ' ' => 49,
            _ => continue,
        };
        mac::post_key(run.ns(), true, code, &ch.to_string());
        mac::post_key(run.ns(), false, code, &ch.to_string());
        run.draw();
    }
}

fn note_text(run: &Run, cx: &mut AsyncApp, pane: &str) -> String {
    run.read(cx, |ws, cx| match ws.contents.get(pane) {
        Some(PaneContent::Note(note)) => note.read(cx).editor().read(cx).text().to_owned(),
        _ => String::new(),
    })
}

/// Two views of one note share one draft.
async fn drafts(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let a = run.read(cx, |ws, _| ws.pane_titled("Welcome")[0].clone());
    run.act(cx, |ws, window, cx| ws.split(&a, Edge::Right, true, window, cx));
    run.settle(60, cx).await;
    let b = run.read(cx, |ws, _| ws.pane_titled("Welcome").into_iter().find(|id| *id != a)).unwrap_or_default();
    // Type at the end of the first view.
    run.act(cx, |ws, window, cx| {
        ws.activate(&a, true, window, cx);
        if let Some(PaneContent::Note(note)) = ws.contents.get(&a) {
            let editor = note.read(cx).editor();
            let end = editor.read(cx).text().len() as u32;
            editor.update(cx, |editor, cx| editor.place_caret_for_test(end, cx));
        }
    });
    run.draw();
    type_text(run, " shared");
    let seen = note_text(run, cx, &b);
    check.ok("an edit in one view appears in the other at once", seen.ends_with(" shared"), format!("{:?}", seen.chars().rev().take(20).collect::<String>()));
    let dirty = run.read(cx, |ws, _| (ws.title(&a).dirty, ws.title(&b).dirty));
    check.ok("both views show the unsaved state", dirty == (true, true), format!("{dirty:?}"));
    // Type at the start of the second view, then undo there.
    run.act(cx, |ws, window, cx| {
        ws.activate(&b, true, window, cx);
        if let Some(PaneContent::Note(note)) = ws.contents.get(&b) {
            note.read(cx).editor().update(cx, |editor, cx| editor.place_caret_for_test(0, cx));
        }
    });
    run.draw();
    type_text(run, "xy");
    let first = note_text(run, cx, &a);
    check.ok("the other way too", first.starts_with("xy"), format!("{:?}", first.chars().take(10).collect::<String>()));
    run.key(6, "z", mac::CMD);
    run.draw();
    let (left, right) = (note_text(run, cx, &a), note_text(run, cx, &b));
    check.ok(
        "undo is local to its view and keeps the other view's edits",
        !right.starts_with("xy") && right.ends_with(" shared") && left == right,
        format!("{:?} / {:?}", right.chars().take(10).collect::<String>(), right.chars().rev().take(10).collect::<String>()),
    );
    // One save for both: after the autosave neither is dirty.
    for _ in 0..12 {
        run.wait(100, cx).await;
        run.draw();
    }
    let dirty = run.read(cx, |ws, _| (ws.title(&a).dirty, ws.title(&b).dirty));
    let disk = run.read(cx, |ws, _| std::fs::read_to_string(ws.vault.join("Welcome.md")).unwrap_or_default());
    check.ok("saving is shared", dirty == (false, false) && disk.contains(" shared") && !disk.starts_with("xy"), format!("{dirty:?}"));
    run.shot("drafts");
    // Closing the duplicate keeps the draft in the first view.
    type_text(run, " more");
    run.act(cx, |ws, window, cx| ws.close(&b, window, cx));
    run.settle(40, cx).await;
    let kept = note_text(run, cx, &a);
    check.ok("closing a duplicate keeps the draft", kept.contains(" more") && run.read(cx, |ws, _| ws.pane(&b).is_none()), format!("{:?}", kept.chars().rev().take(12).collect::<String>()));
}

/// Links open in the originating note's group (`openNote`).
async fn links(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let welcome = run.read(cx, |ws, _| ws.pane_titled("Welcome")[0].clone());
    let group = run.read(cx, |ws, _| ws.layout.group_of(&welcome).map(|g| g.id.clone())).unwrap_or_default();
    let vault = run.read(cx, |ws, _| ws.vault.clone());
    let open = |run: &Run, cx: &mut AsyncApp, name: &str, from: &str, options: super::LinkOptions| {
        let (path, from) = (vault.join(name), from.to_owned());
        let mut shown = None;
        run.act(cx, |ws, window, cx| shown = ws.open_note(&path, Some(&from), options, None, false, window, cx));
        shown.unwrap_or_default()
    };
    let practice = open(run, cx, "Practice.md", &welcome, super::LinkOptions::default());
    let state = run.read(cx, |ws, _| (ws.layout.group_of(&practice).map(|g| g.id.clone()), ws.pane(&practice).is_some_and(|p| p.is_preview()), ws.active_pane()));
    check.ok("a link opens a preview tab in its note's group", state == (Some(group.clone()), true, Some(practice.clone())), format!("{state:?}"));
    let reference = open(run, cx, "Reference.md", &practice, super::LinkOptions::default());
    let tabs = run.read(cx, |ws, _| ws.layout.group(&group).map(|g| g.views.len()));
    check.ok("a link from a clean preview shows the note in it", reference == practice && tabs == Some(2), format!("{tabs:?}"));
    let background = open(run, cx, "Practice.md", &welcome, super::LinkOptions { keep: true, background: true, side: false });
    let state = run.read(cx, |ws, _| (ws.active_pane(), ws.pane(&background).is_some_and(|p| !p.is_preview()), ws.layout.group_of(&background).map(|g| g.id.clone())));
    check.ok("⌘-click opens a kept tab behind", state == (Some(reference.clone()), true, Some(group.clone())), format!("{state:?}"));
    let again = open(run, cx, "Practice.md", &welcome, super::LinkOptions::default());
    check.ok("an open destination in the group is reused", again == background && run.read(cx, |ws, _| ws.active_pane()) == Some(background.clone()), again);
    let groups = run.read(cx, |ws, _| ws.layout.groups().len());
    let side = open(run, cx, "Welcome.md", &reference, super::LinkOptions { keep: false, background: false, side: true });
    run.settle(60, cx).await;
    let state = run.read(cx, |ws, _| (ws.layout.groups().len(), ws.layout.group_of(&side).map(|g| g.id.clone()) != Some(group.clone())));
    check.ok("⇧-click opens beside", state == (groups + 1, true), format!("{state:?}"));
    // A mention's offset shows in the note.
    let offset = NOTES[2].1.find("Keep").unwrap_or(0);
    let mut shown = None;
    let path = vault.join("Reference.md");
    run.act(cx, |ws, window, cx| shown = ws.open_note(&path, Some(&welcome), super::LinkOptions::default(), Some(offset), false, window, cx));
    run.draw();
    let caret = run.read(cx, |ws, cx| match shown.as_ref().and_then(|id| ws.contents.get(id)) {
        Some(PaneContent::Note(note)) => note.read(cx).editor().read(cx).selection().head as usize,
        _ => 0,
    });
    check.ok("a mention opens at its offset", caret > 0, caret);
}

/// A web link from a note's second tab, with no browser open: the page
/// opens in a split, and the note's group keeps showing that tab. (It fell
/// back to the group's first tab until October 18, 2026: the new pane
/// passes through the group on its way to the split.)
async fn web_link(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let browsers: Vec<String> = run.read(cx, |ws, _| ws.ordered_panes().into_iter().filter(|id| ws.layout.panels[id].kind == "browser").collect());
    for id in browsers {
        run.act(cx, |ws, window, cx| ws.close(&id, window, cx));
    }
    run.act(cx, |ws, window, cx| {
        let vault = ws.vault.clone();
        ws.open_file(&vault.join("Practice.md"), false, window, cx);
    });
    run.settle(60, cx).await;
    let practice = run.read(cx, |ws, _| ws.pane_titled("Practice").first().cloned().unwrap_or_default());
    let group = run.read(cx, |ws, _| ws.layout.group_of(&practice).map(|g| g.id.clone())).unwrap_or_default();
    run.act(cx, |ws, window, cx| ws.open_url("file:///tmp/notolibra-missing/REFRESHERS.md", Some(&practice), window, cx));
    run.settle(60, cx).await;
    let state = run.read(cx, |ws, _| {
        let shown = ws.layout.group(&group).and_then(|g| g.active_view.clone());
        let browser = ws.active_pane().is_some_and(|id| ws.layout.panels[&id].kind == "browser" && ws.layout.group_of(&id).is_some_and(|g| g.id != group));
        (shown == Some(practice.clone()), browser)
    });
    check.ok("a web link opens a split and its note's group keeps the tab", state == (true, true), format!("{state:?}"));
    // A second link opens a tab beside the first page, which keeps its own.
    run.act(cx, |ws, window, cx| ws.open_url("data:text/html,<p>Second</p>", Some(&practice), window, cx));
    run.settle(60, cx).await;
    let tabs = run.read(cx, |ws, _| {
        let browsers: Vec<String> = ws.ordered_panes().into_iter().filter(|id| ws.layout.panels[id].kind == "browser").collect();
        let groups: std::collections::BTreeSet<String> = browsers.iter().filter_map(|id| ws.layout.group_of(id).map(|g| g.id.clone())).collect();
        let first = ws.pane_showing_for_test("file:///tmp/notolibra-missing/REFRESHERS.md").is_some();
        let second = ws.active_pane().is_some_and(|id| ws.layout.panels[&id].resource.as_deref() == Some("data:text/html,<p>Second</p>"));
        (browsers.len(), groups.len(), first, second)
    });
    check.ok("a second web link opens a new tab beside the first page", tabs == (2, 1, true, true), format!("{tabs:?}"));
}

/// A new page stays hidden over the theme's surface until it has painted
/// content, then shows: never Chromium's white empty page.
async fn page_reveal(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let browsers: Vec<String> = run.read(cx, |ws, _| ws.ordered_panes().into_iter().filter(|id| ws.layout.panels[id].kind == "browser").collect());
    for id in browsers {
        run.act(cx, |ws, window, cx| ws.close(&id, window, cx));
    }
    run.settle(30, cx).await;
    let welcome = run.read(cx, |ws, _| ws.pane_titled("Welcome")[0].clone());
    run.act(cx, |ws, window, cx| ws.open_url("data:text/html,<p>A page</p>", Some(&welcome), window, cx));
    let start = std::time::Instant::now();
    let mut states = Vec::new();
    while start.elapsed() < std::time::Duration::from_secs(2) {
        run.draw();
        run.wait(8, cx).await;
        let state = run.read(cx, |ws, cx| ws.contents.values().find_map(|c| match c {
            PaneContent::Browser(b) => Some(b.read(cx).reveal_state_for_test()),
            _ => None,
        }));
        if states.last() != Some(&state) {
            states.push(state);
        }
    }
    // (painted, shown, frame)
    let early = states.iter().any(|s| s.is_some_and(|(painted, shown, _)| shown && !painted));
    let shown = states.last().copied().flatten().is_some_and(|(_, shown, frame)| shown && frame);
    check.ok("a new page shows only once it has painted", !early && shown, format!("{states:?}"));
}

/// Back and forward per group, with ⌘[ and ⌘].
async fn history(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let welcome = run.read(cx, |ws, _| ws.pane_titled("Welcome")[0].clone());
    let vault = run.read(cx, |ws, _| ws.vault.clone());
    run.act(cx, |ws, window, cx| {
        ws.activate(&welcome, true, window, cx);
        let practice = ws.open_note(&vault.join("Practice.md"), Some(&welcome), super::LinkOptions::default(), None, false, window, cx);
        if let Some(practice) = practice {
            ws.open_note(&vault.join("Reference.md"), Some(&practice), super::LinkOptions::default(), None, false, window, cx);
        }
    });
    run.settle(30, cx).await;
    let shown = |run: &Run, cx: &mut AsyncApp| run.read(cx, |ws, _| ws.active_pane().and_then(|id| ws.pane(&id).and_then(|p| p.resource.clone())).unwrap_or_default());
    let buttons = |run: &Run, cx: &mut AsyncApp| run.read(cx, |ws, cx| match ws.active_pane().and_then(|id| ws.contents.get(&id)) {
        Some(PaneContent::Note(note)) => note.read(cx).history(),
        _ => (false, false),
    });
    check.ok("the note header can go back", buttons(run, cx) == (true, false), format!("{:?}", buttons(run, cx)));
    run.key(33, "[", mac::CMD);
    run.settle(20, cx).await;
    let back = shown(run, cx);
    let middle = buttons(run, cx);
    run.key(33, "[", mac::CMD);
    run.settle(20, cx).await;
    let start = shown(run, cx);
    run.key(30, "]", mac::CMD);
    run.settle(20, cx).await;
    let forward = shown(run, cx);
    check.ok("⌘[ and ⌘] go back and forward in the group", back == "Practice.md" && start == "Welcome.md" && forward == "Practice.md", format!("{back} {start} {forward}"));
    check.ok("both buttons are enabled mid-history", middle == (true, true), format!("{middle:?}"));
    run.shot("history");
}

/// The pane toggles hide and show their targets, reversibly.
async fn toggles(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let before = run.read(cx, |ws, _| geometry::group_bounds(&ws.layout));
    let files = run.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.layout.panels[id].kind == "files").and_then(|id| ws.layout.group_of(&id).map(|g| g.id.clone()))).unwrap_or_default();
    // The ribbon's left pane toggle.
    run.mouse(mac::MouseKind::Down, 22., 64.);
    run.mouse(mac::MouseKind::Up, 22., 64.);
    for _ in 0..4 {
        run.nudge(cx);
        run.draw();
        run.wait(8, cx).await;
    }
    run.shot("toggle-mid");
    run.settle(60, cx).await;
    let hidden = run.read(cx, |ws, _| !ws.is_group_visible(&files));
    let left = run.read(cx, |ws, _| geometry::group_bounds(&ws.layout).values().filter(|b| b.width > 0.).map(|b| b.x).fold(f64::MAX, f64::min));
    check.ok("the left toggle hides Files and its neighbour takes the space", hidden && left == 0., format!("{hidden} {left}"));
    run.shot("toggle-hidden");
    run.mouse(mac::MouseKind::Down, 22., 64.);
    run.mouse(mac::MouseKind::Up, 22., 64.);
    run.settle(60, cx).await;
    let after = run.read(cx, |ws, _| geometry::group_bounds(&ws.layout));
    check.ok("showing it again restores every size", after == before, format!("{before:?}\n{after:?}"));
    // (Right-click chooses the target. Synthetic right-clicks arrive in
    // gpui as left clicks, since `mouseEventWithType` leaves the button
    // number 0, so the choice is made through the menu's own call.)
    // The right toggle on the browser's group.
    let browser = run.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.layout.panels[id].kind == "browser").and_then(|id| ws.layout.group_of(&id).map(|g| g.id.clone()))).unwrap_or_default();
    run.act(cx, |ws, window, cx| {
        ws.set_toggle_target(super::toggles::Slot::Right, Some(pane_layout::toggle::ToggleTarget::Group(browser.clone())), cx);
        ws.toggle_pane(super::toggles::Slot::Right, window, cx);
    });
    run.settle(60, cx).await;
    let gone = run.read(cx, |ws, _| !ws.is_group_visible(&browser));
    run.act(cx, |ws, window, cx| ws.toggle_pane(super::toggles::Slot::Right, window, cx));
    run.settle(60, cx).await;
    let after = run.read(cx, |ws, _| geometry::group_bounds(&ws.layout));
    let same = after.len() == before.len()
        && after.iter().all(|(id, b)| before.get(id).is_some_and(|a| (a.x - b.x).abs() < 0.01 && (a.width - b.width).abs() < 0.01 && (a.y - b.y).abs() < 0.01 && (a.height - b.height).abs() < 0.01));
    check.ok("the right toggle hides and shows its target", gone && same, format!("{gone}\n{before:?}\n{after:?}"));
}

/// An overflowing tab strip scrolls with the wheel.
async fn strip(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    open_tabs(run, cx).await;
    run.act(cx, |ws, window, cx| {
        let vault = ws.vault.clone();
        for name in ["Gone.md"] {
            let _ = std::fs::write(vault.join(name), "# Another\n");
            ws.open_file(&vault.join(name), true, window, cx);
        }
        if let Some(group) = note_group(ws, "Welcome") {
            let width = ws.group_rect(&group).map_or(0., |r| r.width);
            ws.resize_edge(&group, Edge::Right, 181. - width, window, cx);
        }
    });
    run.settle(60, cx).await;
    let group = run.read(cx, |ws, _| note_group(ws, "Welcome")).unwrap_or_default();
    let (lane, before) = run.read(cx, |ws, _| {
        let rect = ws.group_rect(&group).unwrap_or_default();
        ((rect.x as f32 + 30. + f32::from(ws.drag.origin().x), rect.y as f32 + 20.), ws.motion.strip_offset(&group))
    });
    let at = point(px(lane.0), px(lane.1));
    for _ in 0..3 {
        let event = PlatformInput::ScrollWheel(ScrollWheelEvent { position: at, delta: ScrollDelta::Pixels(point(px(0.), px(12.))), modifiers: Modifiers::default(), touch_phase: TouchPhase::Moved });
        let _ = run.window.update(cx, |_, window, cx| {
            window.dispatch_event(event, cx);
        });
        run.draw();
    }
    run.settle(30, cx).await;
    let after = run.read(cx, |ws, _| ws.motion.strip_offset(&group));
    check.ok("an overflowing strip scrolls with the wheel", after != before, format!("{before} → {after}"));
    run.shot("strip");
    let _ = std::fs::remove_file(run.read(cx, |ws, _| ws.vault.join("Gone.md")));
}

/// The workspace never builds again for its contents' own changes: idle
/// frames, editor scrolling and typing leave it alone.
async fn idle(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    use std::sync::atomic::Ordering;
    let welcome = run.read(cx, |ws, _| ws.pane_titled("Welcome")[0].clone());
    run.act(cx, |ws, window, cx| ws.activate(&welcome, true, window, cx));
    run.settle(60, cx).await;
    let count = |run: &Run, cx: &mut AsyncApp, f: &mut dyn FnMut(&Run, &mut AsyncApp)| {
        perf::RENDERS.lock().unwrap().clear();
        perf::ENABLED.store(true, Ordering::Relaxed);
        for _ in 0..40 {
            f(run, cx);
            run.draw();
        }
        perf::ENABLED.store(false, Ordering::Relaxed);
        let renders = perf::RENDERS.lock().unwrap();
        (renders.len(), renders.iter().map(|(_, d)| d.as_secs_f64() * 1000.).fold(0., f64::max))
    };
    let idle = count(run, cx, &mut |_, _| {});
    let mut y = 0.;
    let scrolled = count(run, cx, &mut |run, cx| {
        y += 10.;
        let at = y;
        let _ = run.read(cx, |_, _| ());
        run.act(cx, |ws, _, cx| {
            if let Some(PaneContent::Note(note)) = ws.contents.get(&welcome) {
                note.read(cx).editor().update(cx, |editor, cx| editor.scroll_to_for_test(px(at), cx));
            }
        });
    });
    let typed = count(run, cx, &mut |run, _| type_text(run, "a"));
    // A window-level layer redrawing (the Pomodoro widget, the palette,
    // dialogs and Settings live in gpui-base's `Root`, above the workspace).
    let overlay = count(run, cx, &mut |run, cx| {
        let _ = run.window.update(cx, |_, window, cx| {
            if let Some(Some(root)) = window.root::<gpui_kit::base::Root>() {
                root.update(cx, |_, cx| cx.notify());
            }
        });
    });
    log::info!("panes: workspace renders over 40 frames (count, longest ms): idle {idle:?}, scrolling {scrolled:?}, typing {typed:?}, window layer redrawing {overlay:?}");
    check.ok("a window layer's redraw doesn't build the workspace", overlay.0 == 0, format!("{overlay:?}"));
    // Idle frames build nothing. A note's frames still run the workspace's
    // render (GPUI Fast builds the view around one whose layout changed),
    // which must stay a small part of a frame.
    check.ok("idle frames don't build the workspace", idle.0 == 0, format!("{idle:?}"));
    check.ok("a note's frames cost the workspace under 0.5 ms", scrolled.1 < 0.5 && typed.1 < 0.5, format!("{scrolled:?} {typed:?}"));
}

/// Closing and opening the left pane with its toggle, with a note and then
/// with a browser page in the pane that grows: pictures mid-motion, and
/// frame times at a simulated 120 Hz.
async fn toggle_motion(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    use std::sync::atomic::Ordering;
    for (name, keep) in [("note", "note"), ("browser", "browser")] {
        // Files beside one pane of the kind under test.
        let others: Vec<String> = run.read(cx, |ws, _| {
            ws.ordered_panes().into_iter().filter(|id| { let kind = &ws.layout.panels[id].kind; kind != "files" && kind != keep }).collect()
        });
        for id in others {
            run.act(cx, |ws, window, cx| ws.remove(&id, window, cx));
        }
        if run.read(cx, |ws, _| !ws.ordered_panes().iter().any(|id| ws.layout.panels[id].kind == keep)) {
            run.act(cx, |ws, window, cx| {
                let url = ws.default_url.clone();
                let files = ws.active_group();
                ws.add(pane_layout::PaneDescriptor::browser(&url), files.as_deref(), Some(Edge::Right), false, window, cx);
            });
        }
        run.settle(60, cx).await;
        run.wait(if name == "browser" { 1500 } else { 200 }, cx).await;
        run.settle(10, cx).await;
        // Pictures mid-motion first (saving one takes longer than a frame).
        for phase in ["close", "open"] {
            run.act(cx, |ws, window, cx| ws.toggle_pane(super::toggles::Slot::Left, window, cx));
            for tick in 0..28 {
                run.nudge(cx);
                run.draw();
                if tick == 3 || tick == 7 {
                    run.shot(&format!("toggle-{name}-{phase}-{tick}"));
                }
                run.wait(8, cx).await;
            }
        }
        for (phase, label) in [("close", "hidden"), ("open", "shown")] {
            perf::RENDERS.lock().unwrap().clear();
            perf::ENABLED.store(true, Ordering::Relaxed);
            run.act(cx, |ws, window, cx| ws.toggle_pane(super::toggles::Slot::Left, window, cx));
            let mut frames = Vec::new();
            for tick in 0..28 {
                let at = Instant::now();
                run.nudge(cx);
                run.draw();
                frames.push(Frame { at, work: at.elapsed() });
                let _ = tick;
                let elapsed = at.elapsed();
                if elapsed < Duration::from_micros(8333) {
                    cx.background_executor().timer(Duration::from_micros(8333) - elapsed).await;
                }
            }
            perf::ENABLED.store(false, Ordering::Relaxed);
            report(&format!("toggle {phase} with a {name}"), &frames);
            let files_shown = run.read(cx, |ws, _| ws.ordered_panes().iter().find(|id| ws.layout.panels[*id].kind == "files").and_then(|id| ws.layout.group_of(id)).is_some_and(|g| ws.is_group_visible(&g.id)));
            check.ok(&format!("the left toggle {phase}s with a {name} beside it"), files_shown == (label == "shown"), files_shown);
        }
    }
}

/// The top row is also the titlebar (`app_owns_titlebar_drag`): tabs there
/// click and drag as anywhere, its empty space moves the window, and a
/// double-click there zooms. A hidden window can't show AppKit moving or
/// zooming it, so the check counts the requests.
async fn titlebar(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    use std::sync::atomic::Ordering;
    open_tabs(run, cx).await;
    let ids = run.read(cx, |ws, _| (ws.pane_titled("Welcome")[0].clone(), ws.pane_titled("Practice")[0].clone(), ws.pane_titled("Reference")[0].clone()));
    // A single click on a top-row tab shows it at once.
    let welcome = run.read(cx, |ws, _| ws.tab_center(&ids.0)).unwrap_or_default();
    run.mouse(mac::MouseKind::Down, welcome.0, 14.);
    run.mouse(mac::MouseKind::Up, welcome.0, 14.);
    run.draw();
    check.ok("a click on a top-row tab registers at once", run.read(cx, |ws, _| ws.active_pane()) == Some(ids.0.clone()), "not active");
    // A drag starting in the first 28 points reorders.
    let (from, to) = run.read(cx, |ws, _| (ws.tab_center(&ids.0), ws.tab_center(&ids.2)));
    if let (Some(from), Some(to)) = (from, to) {
        run.drag((from.0, 14.), (to.0 + 20., 14.), 16, true, cx).await;
        run.settle(40, cx).await;
        let order = run.read(cx, |ws, _| ws.layout.group_of(&ids.0).map(|g| g.views.iter().map(|v| ws.title(v).title.to_string()).collect::<Vec<_>>()));
        check.ok("a tab dragged in the titlebar row reorders", order.as_ref().is_some_and(|o| o.last().map(String::as_str) == Some("Welcome")), format!("{order:?}"));
    }
    // Empty titlebar space: a press moves the window, a double-click zooms.
    let void = run.read(cx, |ws, _| {
        let group = ws.layout.group_of(&ids.0)?.id.clone();
        let rect = ws.group_rect(&group)?;
        Some(((rect.x + rect.width) as f32 - 130. + f32::from(ws.drag.origin().x), 14.))
    });
    if let Some((x, y)) = void {
        let moves = super::perf::WINDOW_MOVES.load(Ordering::Relaxed);
        run.mouse(mac::MouseKind::Down, x, y);
        run.mouse(mac::MouseKind::Dragged, x + 30., y + 5.);
        run.mouse(mac::MouseKind::Up, x + 30., y + 5.);
        run.draw();
        check.ok("pressing the titlebar's empty space moves the window", super::perf::WINDOW_MOVES.load(Ordering::Relaxed) == moves + 1, "no move");
    }
    // The right pane toggle and a top-row ⋯ still take clicks.
    let width = run.read(cx, |ws, _| ws.layout.grid.width as f32 + f32::from(ws.drag.origin().x));
    let browser = run.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.layout.panels[id].kind == "browser").and_then(|id| ws.layout.group_of(&id).map(|g| g.id.clone()))).unwrap_or_default();
    run.act(cx, |ws, _, cx| ws.set_toggle_target(super::toggles::Slot::Right, Some(pane_layout::toggle::ToggleTarget::Group(browser.clone())), cx));
    run.draw();
    run.mouse(mac::MouseKind::Moved, width - 18., 19.);
    run.draw();
    run.mouse(mac::MouseKind::Down, width - 18., 19.);
    run.draw();
    run.mouse(mac::MouseKind::Up, width - 18., 19.);
    run.draw();
    log::info!("panes: right toggle clicked at {} (window {}): shown {}", width - 18., run.read(cx, |ws, _| ws.layout.grid.width), run.read(cx, |ws, _| ws.is_group_visible(&browser)));
    run.settle(60, cx).await;
    run.wait(50, cx).await;
    run.draw();
    let hidden = run.read(cx, |ws, _| !ws.is_group_visible(&browser));
    log::info!("panes: after the right toggle: {}", run.read(cx, |ws, _| ws.summary()));
    run.act(cx, |ws, window, cx| ws.toggle_pane(super::toggles::Slot::Right, window, cx));
    run.settle(60, cx).await;
    check.ok("the right pane toggle in the titlebar row works", hidden, hidden);
    if let Some((x, y)) = run.read(cx, |ws, _| {
        let group = ws.layout.group_of(&ids.0)?.id.clone();
        let rect = ws.group_rect(&group)?;
        Some(((rect.x + rect.width) as f32 - 18. + f32::from(ws.drag.origin().x), 19.))
    }) {
        run.mouse(mac::MouseKind::Down, x, y);
        run.mouse(mac::MouseKind::Up, x, y);
        run.draw();
        run.wait(100, cx).await;
        run.draw();
        run.shot("titlebar-menu");
        run.key(53, "\u{1b}", 0);
    }
    // The zoom itself isn't asked of AppKit in checks: it would bring the
    // hidden window on screen.
    if let Some((x, y)) = void {
        let zooms = super::perf::ZOOMS.load(Ordering::Relaxed);
        mac::send_mouse_clicks(run.ns(), mac::MouseKind::Down, x as f64, y as f64, 0, 1);
        mac::send_mouse_clicks(run.ns(), mac::MouseKind::Up, x as f64, y as f64, 0, 1);
        mac::send_mouse_clicks(run.ns(), mac::MouseKind::Down, x as f64, y as f64, 0, 2);
        mac::send_mouse_clicks(run.ns(), mac::MouseKind::Up, x as f64, y as f64, 0, 2);
        run.draw();
        check.ok("double-clicking it zooms", super::perf::ZOOMS.load(Ordering::Relaxed) == zooms + 1, "no zoom");
    }
}

/// A browser tab drags whatever the page under it did with the pointer
/// first (Macklin, October 18, 2026: "for some reason unable to drag this
/// tab right now", the active tab of a live Twitch page).
async fn page_tab_drag(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let browser = run.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.layout.panels[id].kind == "browser"));
    let welcome = run.read(cx, |ws, _| ws.pane_titled("Welcome").first().cloned());
    let (Some(browser), Some(welcome)) = (browser, welcome) else {
        check.ok("page tab drag setup", false, "no browser or note");
        return;
    };
    // As in Macklin's window: notes beside the page in its strip.
    run.act(cx, |ws, window, cx| {
        let group = ws.layout.group_of(&browser).map(|g| g.id.clone());
        for note in ["Practice.md", "Reference.md"] {
            ws.add(pane_layout::layout::PaneDescriptor::note(note, true), group.as_deref(), None, true, window, cx);
        }
        ws.activate(&browser, true, window, cx);
    });
    run.settle(30, cx).await;
    // Until the page shows (a live page takes a few seconds).
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        run.draw();
        run.wait(50, cx).await;
        let shown = run.read(cx, |ws, cx| match ws.contents.get(&browser) {
            Some(PaneContent::Browser(b)) => b.read(cx).reveal_state_for_test() == (true, true, true),
            _ => false,
        });
        if shown && start.elapsed() > Duration::from_secs(3) {
            break;
        }
    }
    let page = run.read(cx, |ws, cx| match ws.contents.get(&browser) {
        Some(PaneContent::Browser(b)) => b.read(cx).page_bounds_for_test().map(|b| {
            let c = b.center();
            (f32::from(c.x), f32::from(c.y))
        }),
        _ => None,
    });
    let Some(page) = page else {
        check.ok("page tab drag setup", false, "the page has no bounds");
        return;
    };
    type Preamble = fn(&Run, (f32, f32));
    let cases: Vec<(&str, Preamble)> = vec![
        ("untouched", |_, _| {}),
        ("after a click on the page", |run, at| {
            run.mouse(mac::MouseKind::Moved, at.0, at.1);
            run.mouse(mac::MouseKind::Down, at.0, at.1);
            run.draw();
            run.mouse(mac::MouseKind::Up, at.0, at.1);
            run.draw();
        }),
        ("after a selection drag in the page", |run, at| {
            run.mouse(mac::MouseKind::Down, at.0, at.1);
            for step in 1..=8 {
                run.mouse(mac::MouseKind::Dragged, at.0 + step as f32 * 10., at.1 + step as f32 * 3.);
            }
            run.mouse(mac::MouseKind::Up, at.0 + 80., at.1 + 24.);
            run.draw();
        }),
        ("after a page press whose release was lost", |run, at| {
            run.mouse(mac::MouseKind::Down, at.0, at.1);
            run.draw();
        }),
        ("after hovering the page", |run, at| {
            run.mouse(mac::MouseKind::Moved, at.0, at.1);
            run.draw();
            run.mouse(mac::MouseKind::Moved, at.0, at.1 - 100.);
            run.draw();
        }),
    ];
    // Within its own strip (to the front), and onto another group's strip.
    let runs = cases.iter().flat_map(|case| {
        let lost = case.0.contains("lost");
        [Some((case, "own", true)), lost.then_some((case, "own", false)), Some((case, "other", true))]
    });
    for ((name, preamble), onto, hover) in runs.flatten() {
        let name = format!("{name}, onto {onto} strip{}", if hover { "" } else { " (no move to the tab first)" });
        let watch = crate::capture::screen_guard::watch();
        // The preambles' presses land wherever the page's centre is: on a
        // link, an image or text the last case selected, a press and move
        // start a page drag, which the engine refuses in a hidden window
        // (README, Background verification). The step doesn't lean on that:
        // the page's drags are cancelled before they start, and its
        // selection cleared.
        run.read(cx, |ws, cx| match ws.contents.get(&browser) {
            Some(PaneContent::Browser(b)) => b.read(cx).run_script(
                "if (!window.__noDrags) { window.__noDrags = true; addEventListener('dragstart', e => e.preventDefault(), true) } getSelection().removeAllRanges()",
            ),
            _ => {}
        });
        run.wait(50, cx).await;
        preamble(run, page);
        run.settle(10, cx).await;
        let first = run.read(cx, |ws, _| ws.layout.group_of(&browser).and_then(|g| g.views.first().cloned())).unwrap_or_default();
        let (from, to) = run.read(cx, |ws, _| (ws.tab_center(&browser), ws.tab_center(if onto == "own" { &first } else { &welcome })));
        let (Some(from), Some(to)) = (from, to) else { continue };
        let to = (to.0 - 10., to.1);
        if hover {
            run.mouse(mac::MouseKind::Moved, from.0, from.1);
            run.draw();
        }
        run.drag(from, to, 16, false, cx).await;
        run.settle(5, cx).await;
        let (dragged, active) = run.read(cx, |ws, _| (ws.drag.dragged_pane(), ws.drag.active()));
        run.key(53, "\u{1b}", 0);
        run.mouse(mac::MouseKind::Up, to.0, to.1);
        run.settle(30, cx).await;
        check.ok(&format!("a browser tab drags {name}"), dragged.as_deref() == Some(browser.as_str()), format!("dragged {dragged:?}, drag active {active}"));
        check.off_screen(&format!("while a browser tab drags {name}"), watch, cx).await;
    }

    // Macklin's window had its group maximized (the header showed Restore
    // panes). Its tabs still reorder along the strip; placing one beside or
    // into another pane waits for a restore (docs/pane-system.md).
    let group = run.read(cx, |ws, _| ws.layout.group_of(&browser).map(|g| g.id.clone())).unwrap_or_default();
    run.act(cx, |ws, window, cx| ws.toggle_maximize(&group, window, cx));
    run.settle(60, cx).await;
    let order = |run: &Run, cx: &mut AsyncApp| run.read(cx, |ws, _| ws.layout.group(&group).map(|g| g.views.clone()).unwrap_or_default());
    let before = order(run, cx);
    let (from, to) = run.read(cx, |ws, _| (ws.tab_center(&browser), before.first().and_then(|first| ws.tab_center(first))));
    if let (Some(from), Some(to)) = (from, to) {
        run.mouse(mac::MouseKind::Moved, from.0, from.1);
        run.drag(from, (to.0 - 10., to.1), 16, false, cx).await;
        run.settle(5, cx).await;
        let dragged = run.read(cx, |ws, _| ws.drag.dragged_pane());
        run.shot("maximized-tab-drag");
        run.mouse(mac::MouseKind::Up, to.0 - 10., to.1);
        run.settle(60, cx).await;
        let after = order(run, cx);
        let maximized = run.read(cx, |ws, _| ws.is_maximized(&group));
        check.ok(
            "a maximized group's tab reorders along its strip",
            dragged.as_deref() == Some(browser.as_str()) && after.first() == Some(&browser) && maximized,
            format!("dragged {dragged:?}, {before:?} → {after:?}, maximized {maximized}"),
        );
    }
    // Over the maximized pane's content: no preview, and the drop changes
    // nothing.
    let summary = run.read(cx, |ws, _| ws.summary());
    let content = run.read(cx, |ws, _| {
        let area = ws.area();
        let origin = ws.drag.origin();
        ((area.x + area.width * 0.85) as f32 + f32::from(origin.x), (area.y + area.height * 0.5) as f32 + f32::from(origin.y))
    });
    if let Some(from) = run.read(cx, |ws, _| ws.tab_center(&browser)) {
        run.drag(from, content, 16, false, cx).await;
        run.settle(5, cx).await;
        let preview = run.read(cx, |ws, _| ws.motion.preview.as_ref().map(|p| p.label.to_string()));
        run.mouse(mac::MouseKind::Up, content.0, content.1);
        run.settle(60, cx).await;
        let unchanged = run.read(cx, |ws, _| ws.summary()) == summary && run.read(cx, |ws, _| ws.is_maximized(&group));
        check.ok("a maximized group's tab doesn't split its pane", preview.is_none() && unchanged, format!("preview {preview:?}, {}", run.read(cx, |ws, _| ws.summary())));
    }
    run.act(cx, |ws, window, cx| ws.toggle_maximize(&group, window, cx));
    run.settle(60, cx).await;
}

/// The +'s choice: Applets, or the address bar (`address_bar`); the home
/// page setting and the search engine (`browsing::settings`).
async fn new_tab_choice(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    use crate::browsing::settings as web;
    use note_model::settings::SettingValue;
    use super::address_bar;
    let new_tab = |run: &Run, cx: &mut AsyncApp| {
        let mut id = None;
        run.act(cx, |ws, window, cx| {
            let group = ws.active_group();
            id = ws.open_new_tab(group.as_deref(), window, cx);
        });
        id.and_then(|id| run.read(cx, |ws, _| ws.pane(&id).map(|p| (id.clone(), p.kind.clone(), p.resource.clone()))))
    };
    let first = new_tab(run, cx);
    check.ok("a new tab opens Applets by default", first.as_ref().is_some_and(|p| p.1 == "launcher"), format!("{first:?}"));
    // As a normal run sees it: no page named by a check.
    let named = run.read(cx, |ws, _| ws.default_url.clone());
    run.act(cx, |ws, _, _| ws.default_url.clear());
    check.ok("the home page is Google unless set", web::home_page() == web::DEFAULT_HOME, web::home_page());
    let _ = web::save("browserNewTab", &SettingValue::Id("page"));
    let tabs = |run: &Run, cx: &mut AsyncApp| run.read(cx, |ws, _| ws.browser_tabs_for_test());
    let before = tabs(run, cx);
    let none = new_tab(run, cx);
    run.settle(20, cx).await;
    let bar = address_bar::current();
    let open = run.with_window(cx, |window, cx| gpui_kit::component::WindowExt::has_active_dialog(window, cx)).unwrap_or(false);
    check.ok("with the address bar chosen, a new tab opens the bar and no tab yet", none.is_none() && bar.is_some() && open && tabs(run, cx) == before, format!("{none:?}, bar {}, dialog {open}", bar.is_some()));
    run.shot("newtab-address-bar");
    let focused = address_bar::current().and_then(|bar| run.with_window(cx, |window, cx| bar.read(cx).focused_for_test(window, cx))).unwrap_or(false);
    check.ok("the bar's field has the keys", focused, "not focused");
    // Typing: what's typed first and chosen, a search with the engine.
    let type_in = |run: &Run, cx: &mut AsyncApp, text: &str| {
        if let Some(bar) = address_bar::current() {
            run.with_window(cx, |window, cx| bar.update(cx, |bar, cx| bar.type_for_test(text, window, cx)));
        }
    };
    type_in(run, cx, "notes app");
    run.settle(20, cx).await;
    let search = address_bar::current().map(|bar| cx.update(|cx| bar.read(cx).rows_for_test()));
    let expected = web::search_url("notes app");
    check.ok("words typed in the bar search with the chosen engine", search.as_ref().is_some_and(|(rows, selected)| rows.first() == Some(&expected) && *selected == Some(0)), format!("{search:?}"));
    // Escape: the bar closes and opens nothing.
    run.with_window(cx, |window, cx| gpui_kit::component::WindowExt::close_dialog(window, cx));
    run.settle(20, cx).await;
    check.ok("closing the bar opens no tab", tabs(run, cx) == before, format!("{} tabs", tabs(run, cx)));
    // An address: Enter opens it in a new tab in the group.
    let group = run.read(cx, |ws, _| ws.active_group());
    let _ = new_tab(run, cx);
    run.settle(20, cx).await;
    type_in(run, cx, "example.invalid/typed");
    run.settle(20, cx).await;
    if let Some(bar) = address_bar::current() {
        run.with_window(cx, |window, cx| bar.update(cx, |bar, cx| bar.enter_for_test(window, cx)));
    }
    run.settle(60, cx).await;
    let opened = run.read(cx, |ws, _| ws.pane_showing_for_test("https://example.invalid/typed").map(|id| ws.layout.group_of(&id).map(|g| g.id.clone())));
    let closed = !run.with_window(cx, |window, cx| gpui_kit::component::WindowExt::has_active_dialog(window, cx)).unwrap_or(true);
    check.ok("Enter opens the typed address in a new tab in the +'s group", opened == Some(group.clone()) && closed && tabs(run, cx) == before + 1, format!("{opened:?} in {group:?}, closed {closed}"));
    let typed = run.read(cx, |ws, _| ws.pane_showing_for_test("https://example.invalid/typed"));
    let _ = crate::browsing::store().set_setting("home-page", "https://example.invalid/home");
    check.ok("a home page set in Settings is kept", web::home_page() == "https://example.invalid/home", web::home_page());
    let _ = web::save("browserNewTab", &SettingValue::Id("launcher"));
    let back = new_tab(run, cx);
    check.ok("switching back opens Applets again", back.as_ref().is_some_and(|p| p.1 == "launcher"), format!("{back:?}"));
    check.ok("searches go to Google unless set", web::search_url("notes app").starts_with("https://www.google.com/search?q=notes+app"), web::search_url("notes app"));
    let _ = web::save("browserSearchEngine", &SettingValue::Id("duckduckgo"));
    check.ok("DuckDuckGo can be chosen", web::search_url("notes app") == "https://duckduckgo.com/?q=notes+app", web::search_url("notes app"));
    // Put everything back.
    let _ = web::save("browserSearchEngine", &SettingValue::Id("google"));
    let _ = crate::browsing::store().set_setting("home-page", "");
    run.act(cx, |ws, _, _| ws.default_url = named);
    for id in [first.map(|p| p.0), back.map(|p| p.0), typed].into_iter().flatten() {
        run.act(cx, |ws, window, cx| ws.close(&id, window, cx));
    }
    run.settle(30, cx).await;
}
