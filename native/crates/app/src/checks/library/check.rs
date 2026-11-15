//! The Library's off-screen check (`NOTOLIBRA_CAPTURE=<dir/native.png>
//! NOTOLIBRA_LIBRARY_TEST=all|perf`), in a hidden window over a scratch
//! vault (`/tmp/notolibra-library-test-<pid>`) with procedural images, a
//! synthetic Eagle library, the in-process clipboard and no panels. Keys and
//! clicks go through AppKit to the window (`capture::mac`), files drop
//! through gpui's own drop events (no OS drag session), drag-like steps run
//! under the screen guard. Never Macklin's library: everything here is made
//! by this file.
//!
//! Steps (`all`):
//! - `create`: New tab → Library writes `Library/Library.md` (`library: v1`)
//!   and shows the grid.
//! - `drop`: images from outside the vault are copied into the files folder
//!   with their sizes; a vault image is linked where it is; palettes fill in.
//! - `paste`: an image on the (test) clipboard is added.
//! - `eagle`: a synthetic Eagle library imports its folders, tags, ratings,
//!   notes, palettes and trash.
//! - `organize`: folders, filing, tags, a rating from the keyboard, notes.
//! - `find`: search, a rating filter, sort by name, colour search.
//! - `viewer`: Space opens it, → steps, ⌘0 is 100%, Esc closes.
//! - `trash`: ⌫ trashes, restore, delete permanently after asking.
//! - `save`: the note is what serializing the library gives; closing and
//!   reopening shows the same library and rewrites nothing; an
//!   Electron-written library opens and saves unchanged.
//! - `media`: a generated movie and tone, a PDF, a font and a text file get
//!   system previews; the viewer plays the movie (muted, looping, Space,
//!   `]`) and the tone, and shows the PDF's preview.
//! - `drags`: a card dragged onto an artboard beside the library is linked
//!   there at the drop point; two cards dragged into a note land as embeds
//!   where they drop, selected; no OS drag session, nothing on screen.
//!
//! `perf`: a library of 10,000 procedural images: time to the first frame
//! and to the first screen of thumbnails, frame work and intervals while
//! scrolling at a simulated 120 Hz, search latency, and memory.
//!
//! Each check logs `library: PASS` or `library: FAIL`, then a summary.

use crate::capture::{mac, screen_guard};
use crate::library::LibraryView;
use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use image_cache::Bitmap;
use library::controller::{ItemPatch, ViewPatch};
use library::model::LibraryItem;
use library::query::{ColorFilter, Filters, RatingFilter, Scope, Sort, SortKey};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-library-test-{}", std::process::id()))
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

fn png(bitmap: &Bitmap) -> Vec<u8> {
    image_cache::decode::encode_png(bitmap).unwrap_or_default()
}

fn write(path: &Path, bytes: &[u8]) {
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    let _ = std::fs::write(path, bytes);
}

/// The check's vault: a welcome note, images in `Refs/`, an Electron-written
/// library; outside it, images to drop and a small Eagle library.
pub fn scratch_vault() -> PathBuf {
    let dir = scratch_dir();
    let _ = std::fs::remove_dir_all(&dir);
    let vault = dir.join("Vault");
    let _ = std::fs::create_dir_all(&vault);
    let _ = std::fs::write(vault.join("Welcome.md"), "# References\n\nThe library lives in Library.\n");
    write(&vault.join("Refs/Sky.png"), &png(&picture(480, 320, [70, 130, 200], [200, 220, 240])));
    write(&dir.join("Outside/Red.png"), &png(&picture(400, 300, [220, 40, 40], [230, 30, 30])));
    write(&dir.join("Outside/Green.png"), &png(&picture(300, 300, [40, 160, 60], [30, 170, 50])));
    write(
        &dir.join("Outside/Wide.jpg"),
        &image_cache::decode::encode_jpeg(&picture(1600, 500, [200, 180, 40], [90, 90, 90]), 0.85).unwrap_or_default(),
    );
    eagle_library(&dir.join("Outside/Refs.library"));
    // Files other than pictures, for system previews and the media viewer.
    let media = dir.join("Outside/Media");
    write(&media.join("Page.pdf"), &crate::library::media_fixtures::pdf());
    write(&media.join("Tone.wav"), &crate::library::media_fixtures::wav(3.));
    write(&media.join("Notes.txt"), b"Shading notes\n\nCore shadow, half tone, reflected light.\n");
    let font = crate::source_dir::app_dir().join("assets/fonts/Inter-Medium.ttf");
    write(&media.join("Face.ttf"), &std::fs::read(font).unwrap_or_default());
    #[cfg(target_os = "macos")]
    if let Err(error) = crate::library::media_fixtures::movie(&media.join("Clip.mov"), 160, 120, 60) {
        log::error!("library: the test movie wasn't written: {error}");
    }
    // An Electron-written library (from the library crate's fixtures).
    let fixture = crate::source_dir::app_dir().join("../library/tests/fixtures/libraries/random-03.md");
    if let Ok(text) = std::fs::read_to_string(fixture) {
        write(&vault.join("Electron/Written.md"), text.as_bytes());
    }
    if std::env::var("NOTOLIBRA_LIBRARY_TEST").as_deref() == Ok("perf") {
        perf_library(&vault);
    }
    vault
}

/// Eagle's layout: `metadata.json` (folders, smart folders), `tags.json`,
/// `images/<ID>.info/{metadata.json, <name>.<ext>, <name>_thumbnail.png}`.
fn eagle_library(root: &Path) {
    write(&root.join("metadata.json"), br#"{"folders":[{"id":"EF1","name":"Figures","iconColor":"yellow","children":[{"id":"EF2","name":"Hands","children":[]}]}],"smartFolders":[{"id":"ES1","name":"Large","conditions":[{"match":"AND","rules":[{"property":"width","method":">","value":[500]}]}]}],"quickAccess":[{"type":"folder","id":"EF1"}],"tagsGroups":[]}"#);
    write(&root.join("tags.json"), br#"{"historyTags":["gesture"],"starredTags":["gesture"]}"#);
    let entries = [
        (
            "EAGLE00001",
            "Hand study",
            [180, 140, 110],
            r#""tags":["gesture","hands"],"folders":["EF2"],"star":5,"annotation":"Foreshortened fingers","url":"https://example.com/hand","isDeleted":false"#,
        ),
        ("EAGLE00002", "Torso", [120, 120, 160], r#""tags":["gesture"],"folders":["EF1"],"star":3,"annotation":"","isDeleted":false"#),
        ("EAGLE00003", "Discarded", [90, 90, 90], r#""tags":[],"folders":[],"isDeleted":true,"deletedTime":1700000000000"#),
    ];
    for (i, (id, name, colour, rest)) in entries.iter().enumerate() {
        let info = root.join(format!("images/{id}.info"));
        let (w, h) = (600 + i as u32 * 100, 400);
        write(&info.join(format!("{name}.png")), &png(&picture(w, h, *colour, *colour)));
        write(&info.join(format!("{name}_thumbnail.png")), &png(&picture(60, 40, *colour, *colour)));
        let meta = format!(
            r#"{{"id":"{id}","name":"{name}","ext":"png","width":{w},"height":{h},"modificationTime":{},"lastModified":{},"palettes":[{{"color":[{},{},{}],"ratio":100}}],{rest}}}"#,
            1_700_000_000_000u64 + i as u64 * 1000,
            1_700_000_000_500u64 + i as u64 * 1000,
            colour[0],
            colour[1],
            colour[2]
        );
        write(&info.join("metadata.json"), meta.as_bytes());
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
            log::info!("library: PASS {name}");
        } else {
            log::error!("library: FAIL {name}: {detail}");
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
    async fn settle(&self, ms: u64, cx: &AsyncApp) {
        let until = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < until {
            self.draw();
            self.wait(16, cx).await;
        }
    }
    /// Draws frames until `done` holds (or `ms` pass); whether it held.
    async fn until(&self, ms: u64, cx: &mut AsyncApp, mut done: impl FnMut(&Run, &mut AsyncApp) -> bool) -> bool {
        let until = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < until {
            self.draw();
            if done(self, cx) {
                return true;
            }
            self.wait(16, cx).await;
        }
        done(self, cx)
    }
    fn shot(&self, name: &str) {
        self.draw();
        let path = self.dir.join(format!("{}-library-{name}.png", self.stem));
        if let Err(error) = mac::save_window_png(self.ns(), &path) {
            log::warn!("library: picture {name}: {error:#}");
        }
    }
    fn click(&self, x: f64, y: f64, flags: usize) {
        mac::send_mouse_with(self.ns(), mac::MouseKind::Down, x, y, flags);
        self.draw();
        mac::send_mouse_with(self.ns(), mac::MouseKind::Up, x, y, flags);
        self.draw();
    }
    fn key(&self, code: u16, chars: &str, flags: usize) {
        mac::post_key_with(self.ns(), code, chars, flags);
        self.draw();
    }
    fn view(&self, cx: &mut AsyncApp) -> Option<Entity<LibraryView>> {
        cx.update(|cx| {
            let ws = self.workspace.read(cx);
            let id = ws.active_pane()?;
            ws.applet_view(&id, cx)?.downcast::<LibraryView>().ok()
        })
    }
    fn read<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&LibraryView, &App) -> R) -> Option<R> {
        let view = self.view(cx)?;
        Some(cx.update(|cx| f(view.read(cx), cx)))
    }
    fn act<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut LibraryView, &mut Window, &mut Context<LibraryView>) -> R) -> Option<R> {
        let view = self.view(cx)?;
        let result = self.window.update(cx, |_, window, cx| view.update(cx, |view, cx| f(view, window, cx))).ok();
        self.draw();
        result
    }
    /// A change through the controller, as the views make them.
    fn edit<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut library::controller::LibraryController) -> R) -> Option<R> {
        self.act(cx, |view, _, cx| view.model.update(cx, |m, cx| m.act(cx, f)))
    }
    fn items(&self, cx: &mut AsyncApp) -> Vec<Arc<LibraryItem>> {
        self.read(cx, |view, cx| view.model.read(cx).controller.data.items.to_vec()).unwrap_or_default()
    }
    fn visible(&self, cx: &mut AsyncApp) -> Vec<Arc<LibraryItem>> {
        self.act(cx, |view, _, cx| view.model.update(cx, |m, _| m.controller.visible().to_vec())).unwrap_or_default()
    }
    fn selection(&self, cx: &mut AsyncApp) -> Vec<String> {
        self.read(cx, |view, cx| view.model.read(cx).controller.view.selection.clone()).unwrap_or_default()
    }
    fn note_path(&self, cx: &mut AsyncApp) -> Option<PathBuf> {
        self.read(cx, |view, cx| view.model.read(cx).location.absolute())
    }
    fn focus_grid(&self, cx: &mut AsyncApp) {
        self.act(cx, |view, window, cx| {
            let focus = view.grid.read(cx).focus_handle().clone();
            window.focus(&focus, cx);
        });
    }
    /// The middle of the card at `index` in the grid, in window points.
    fn card(&self, index: usize, cx: &mut AsyncApp) -> Option<(f64, f64)> {
        self.read(cx, |view, cx| {
            let grid = view.grid.read(cx);
            let tile = grid.layout().tiles.iter().find(|t| t.index == index)?;
            let inset = library::grid::INSET;
            let at = (
                f64::from(grid.bounds.origin.x) + inset + tile.x + tile.w / 2.,
                f64::from(grid.bounds.origin.y) + inset + tile.y + tile.h / 2. - grid.scroll,
            );
            // Only points well inside the grid: never the window's edge, where AppKit would start a resize.
            let b = grid.bounds;
            (at.0 > f64::from(b.origin.x) + 6.
                && at.1 > f64::from(b.origin.y) + 6.
                && at.0 < f64::from(b.origin.x + b.size.width) - 6.
                && at.1 < f64::from(b.origin.y + b.size.height) - 6.)
                .then_some(at)
        })
        .flatten()
    }
}

fn by_name<'a>(items: &'a [Arc<LibraryItem>], name: &str) -> Option<&'a Arc<LibraryItem>> {
    items.iter().find(|i| i.name == name)
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, capture: &Path, cx: &mut AsyncApp) {
    crate::app_clipboard::use_test_clipboard();
    let Some(ns) = window.update(cx, |_, window, _| mac::ns_window(window).map(|p| p as usize)).ok().flatten() else { return };
    let dir = capture.parent().map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir);
    let stem = capture.file_stem().and_then(|s| s.to_str()).unwrap_or("native").to_owned();
    let vault = cx.update(|cx| workspace.read(cx).vault().to_path_buf());
    let run = Run { workspace, window, ns, dir, stem, vault };
    // Room for the sidebar, grid and inspector side by side (over 760 points).
    mac::set_content_size(run.ns(), 2400., 1200.);
    run.settle(600, cx).await;
    let mut check = Check { passed: 0, failed: Vec::new() };
    let steps = std::env::var("NOTOLIBRA_LIBRARY_TEST").unwrap_or_else(|_| "all".into());
    if steps == "perf" {
        perf(&run, &mut check, cx).await;
    } else {
        flow(&run, &mut check, cx).await;
    }
    log::info!("library: summary {} passed, {} failed {:?}", check.passed, check.failed.len(), check.failed);
    let _ = std::fs::remove_dir_all(scratch_dir().join("Outside"));
}

/// As a real drag does: the files enter, a frame finds the target under
/// them (drop targets are hit-tested on the last frame), then they drop.
fn drop_files(paths: Vec<PathBuf>, at: Point<Pixels>, run: &Run, cx: &mut AsyncApp) {
    let paths = ExternalPaths(paths.into_iter().collect());
    let _ = run
        .window
        .update(cx, |_, window, cx| window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Entered { position: at, paths }), cx));
    run.draw();
    let _ =
        run.window.update(cx, |_, window, cx| window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Pending { position: at }), cx));
    run.draw();
    let _ =
        run.window.update(cx, |_, window, cx| window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Submit { position: at }), cx));
    run.draw();
}

async fn flow(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    // ── create ───────────────────────────────────────────────────────────
    let created = Instant::now();
    let _ = run.window.update(cx, |_, window, cx| {
        run.workspace.update(cx, |ws, cx| {
            let id = ws.open_launcher_tab(None, window, cx);
            ws.open_library_for_test(id.as_deref(), window, cx);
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
        check.ok("create: the library shows", false, "no library view in the active pane");
        return;
    };
    log::info!("library: open in {:.0} ms", created.elapsed().as_secs_f64() * 1000.);
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let relative = path.strip_prefix(&run.vault).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    check.ok("create: Library/Library.md", relative == "Library/Library.md", &relative);
    check.ok("create: a library: v1 note", library::format::is_library(&text) && library::format::parse_library(&text).is_ok(), &text);
    let editable = run.read(cx, |view, cx| !view.model.read(cx).controller.readonly).unwrap_or(false);
    check.ok("create: editable", editable, "");
    run.settle(200, cx).await;
    run.shot("empty");

    // ── drop ─────────────────────────────────────────────────────────────
    let bounds = run.read(cx, |view, cx| view.grid.read(cx).bounds).unwrap_or_default();
    let narrow = run.read(cx, |view, cx| view.model.read(cx).narrow).unwrap_or(false);
    check.ok("create: the view is wide enough for every panel", !narrow, format!("grid {:?}", bounds.size));
    let centre = point(bounds.origin.x + bounds.size.width / 2., bounds.origin.y + bounds.size.height / 2.);
    let outside = scratch_dir().join("Outside");
    let files = run.read(cx, |view, cx| view.model.read(cx).files.clone()).unwrap_or_default();
    let watch = screen_guard::watch();
    drop_files(vec![outside.join("Red.png"), outside.join("Green.png"), outside.join("Wide.jpg")], centre, run, cx);
    let added = run.until(3000, cx, |run, cx| run.items(cx).len() >= 3).await;
    let shown = watch.finish(Duration::from_millis(300), cx).await;
    check.ok("drop: nothing shows on screen", shown.is_ok(), format!("{shown:?}"));
    check.ok("drop: three items added", added, run.items(cx).len());
    let items = run.items(cx);
    let copied = ["Red.png", "Green.png", "Wide.jpg"].iter().all(|name| run.vault.join(&files).join(name).is_file());
    check.ok("drop: files are copied into the library's folder", copied, &files);
    let sizes = by_name(&items, "Wide").map(|i| (i.w, i.h, i.ext.clone()));
    check.ok("drop: sizes and kinds from the files", sizes == Some((Some(1600.), Some(500.), "jpg".into())), format!("{sizes:?}"));
    drop_files(vec![run.vault.join("Refs/Sky.png")], centre, run, cx);
    let linked = run.until(3000, cx, |run, cx| by_name(&run.items(cx), "Sky").is_some()).await;
    let sky = by_name(&run.items(cx), "Sky").cloned();
    check.ok(
        "drop: a vault image is linked where it is",
        linked && sky.as_ref().is_some_and(|i| i.src == "[[Refs/Sky.png]]") && !run.vault.join(&files).join("Sky.png").exists(),
        format!("{:?}", sky.map(|i| i.src.clone())),
    );
    let palettes = run.until(5000, cx, |run, cx| run.items(cx).iter().all(|i| i.palette.as_ref().is_some_and(|p| !p.is_empty()))).await;
    check.ok("drop: palettes are extracted off the main thread", palettes, run.items(cx).iter().filter(|i| i.palette.is_none()).count());
    let red = by_name(&run.items(cx), "Red").and_then(|i| i.palette.clone()).unwrap_or_default();
    check.ok(
        "drop: the red image's palette is red",
        red.first().is_some_and(|(hex, _)| hex.starts_with('d') || hex.starts_with('e')),
        format!("{red:?}"),
    );
    run.shot("dropped");

    // ── paste ────────────────────────────────────────────────────────────
    let bytes = png(&picture(160, 120, [240, 200, 40], [60, 60, 60]));
    crate::app_clipboard::set_test_item(ClipboardItem::new_image(&gpui_kit::Image::from_bytes(ImageFormat::Png, bytes)));
    run.focus_grid(cx);
    run.key(9, "v", mac::CMD);
    let pasted = run.until(3000, cx, |run, cx| run.items(cx).len() >= 5).await;
    check.ok(
        "paste: an image on the clipboard is added",
        pasted && run.vault.join(&files).join("Pasted image.png").is_file(),
        run.items(cx).len(),
    );

    // ── eagle ────────────────────────────────────────────────────────────
    let _ = run.act(cx, |view, _, cx| view.model.update(cx, |m, cx| m.import_eagle(outside.join("Refs.library"), cx)));
    let imported = run
        .until(5000, cx, |run, cx| {
            run.read(cx, |view, cx| view.model.read(cx).importing.is_none()).unwrap_or(false) && run.items(cx).len() >= 8
        })
        .await;
    check.ok("eagle: three items import", imported, run.items(cx).len());
    let items = run.items(cx);
    let hand = by_name(&items, "Hand study").cloned();
    let data = run.read(cx, |view, cx| view.model.read(cx).controller.data.clone()).unwrap();
    check.ok(
        "eagle: folders keep their tree",
        data.folder("EF2").is_some_and(|f| f.parent.as_deref() == Some("EF1")) && data.folder("EF1").is_some_and(|f| f.name == "Figures"),
        data.folders.len(),
    );
    check.ok(
        "eagle: ids, tags, rating, note, address",
        hand.as_ref().is_some_and(|i| {
            i.id == "EAGLE00001"
                && i.tags == ["gesture", "hands"]
                && i.rating == Some(5)
                && i.note.as_deref() == Some("Foreshortened fingers")
                && i.url.as_deref() == Some("https://example.com/hand")
                && i.folders == ["EF2"]
        }),
        format!("{hand:?}"),
    );
    check.ok(
        "eagle: palettes come along",
        hand.as_ref().is_some_and(|i| i.palette.as_ref().is_some_and(|p| p.first().is_some_and(|(hex, _)| hex == "b48c6e"))),
        format!("{:?}", hand.as_ref().map(|i| i.palette.clone())),
    );
    check.ok("eagle: its trash stays in the trash", by_name(&items, "Discarded").is_some_and(|i| i.deleted.is_some()), "");
    check.ok(
        "eagle: smart folders and starred tags",
        data.smart_folders.iter().any(|s| s.name == "Large") && data.starred_tags.contains(&"gesture".to_owned()),
        "",
    );
    check.ok(
        "eagle: originals are copied, thumbnails aren't",
        run.vault.join(&files).join("Hand study.png").is_file() && !run.vault.join(&files).join("Hand study_thumbnail.png").exists(),
        "",
    );
    run.shot("imported");

    // ── organize ─────────────────────────────────────────────────────────
    let folder = run.edit(cx, |c| c.create_folder("Colours", None)).unwrap();
    let ids: Vec<String> = ["Red", "Green"].iter().filter_map(|n| by_name(&run.items(cx), n).map(|i| i.id.clone())).collect();
    run.edit(cx, |c| c.file(&ids, &folder.id, false, None));
    run.edit(cx, |c| c.set_view(ViewPatch { scope: Some(Scope::Folder { id: folder.id.clone() }), ..Default::default() }));
    run.settle(100, cx).await;
    let shown: Vec<String> = run.visible(cx).iter().map(|i| i.name.clone()).collect();
    check.ok("organize: items filed in a folder show in it", shown.len() == 2 && shown.contains(&"Red".to_owned()), format!("{shown:?}"));
    run.edit(cx, |c| c.tag(&ids, &["warm".to_owned()], false));
    check.ok("organize: tags", run.items(cx).iter().filter(|i| i.tags.contains(&"warm".to_owned())).count() == 2, "");
    // A click on the first card, then 4: the rating from the keyboard.
    run.focus_grid(cx);
    if let Some((x, y)) = run.card(0, cx) {
        run.click(x, y, 0);
        run.settle(50, cx).await;
        let selected = run.selection(cx);
        check.ok("organize: a click selects the card", selected.len() == 1, format!("{selected:?}"));
        run.key(21, "4", 0);
        let rated = selected.first().and_then(|id| run.items(cx).iter().find(|i| &i.id == id).and_then(|i| i.rating));
        check.ok("organize: 4 rates the selection", rated == Some(4), format!("{rated:?}"));
        run.key(6, "z", mac::CMD);
        let undone = selected.first().and_then(|id| run.items(cx).iter().find(|i| &i.id == id).map(|i| i.rating));
        check.ok("organize: ⌘Z undoes it", undone == Some(None), format!("{undone:?}"));
        run.key(6, "z", mac::CMD | mac::SHIFT);
    } else {
        check.ok("organize: the grid shows cards", false, "no tile");
    }
    let red = by_name(&run.items(cx), "Red").map(|i| i.id.clone()).unwrap_or_default();
    run.edit(cx, |c| c.update_items(&[red.clone()], &ItemPatch { note: Some(Some("Cadmium".into())), ..Default::default() }, "Edit notes"));
    check.ok("organize: notes", by_name(&run.items(cx), "Red").is_some_and(|i| i.note.as_deref() == Some("Cadmium")), "");
    run.shot("organized");

    // ── find ────────────────────────────────────────────────────────────
    run.edit(cx, |c| c.set_view(ViewPatch { scope: Some(Scope::All), ..Default::default() }));
    let _ = run.act(cx, |view, window, cx| view.toolbar.update(cx, |t, cx| t.set_search("cadmium", window, cx)));
    run.settle(100, cx).await;
    let found: Vec<String> = run.visible(cx).iter().map(|i| i.name.clone()).collect();
    check.ok("find: search matches notes", found == ["Red"], format!("{found:?}"));
    let _ = run.act(cx, |view, window, cx| view.toolbar.update(cx, |t, cx| t.set_search("", window, cx)));
    run.edit(cx, |c| {
        c.set_view(ViewPatch {
            search: Some(String::new()),
            filters: Some(Filters { rating: Some(RatingFilter { min: 4, exact: false }), ..Default::default() }),
            ..Default::default()
        })
    });
    let rated: Vec<String> = run.visible(cx).iter().map(|i| i.name.clone()).collect();
    check.ok(
        "find: a rating filter",
        !rated.is_empty() && rated.iter().all(|n| run.items(cx).iter().any(|i| &i.name == n && i.rating.is_some_and(|r| r >= 4))),
        format!("{rated:?}"),
    );
    run.edit(cx, |c| {
        c.set_view(ViewPatch {
            filters: Some(Filters::default()),
            sort: Some(Sort { key: SortKey::Name, descending: false }),
            ..Default::default()
        })
    });
    let names: Vec<String> = run.visible(cx).iter().map(|i| i.name.to_lowercase()).collect();
    let mut sorted = names.clone();
    sorted.sort();
    check.ok("find: sort by name", names == sorted && names.len() >= 6, format!("{names:?}"));
    run.edit(cx, |c| {
        c.set_view(ViewPatch {
            filters: Some(Filters { colors: vec![ColorFilter { hex: "dc2828".into(), tolerance: 40. }], ..Default::default() }),
            ..Default::default()
        })
    });
    let reds: Vec<String> = run.visible(cx).iter().map(|i| i.name.clone()).collect();
    check.ok(
        "find: colour search finds the red image",
        reds.contains(&"Red".to_owned()) && !reds.contains(&"Green".to_owned()),
        format!("{reds:?}"),
    );
    run.shot("colour-search");
    run.edit(cx, |c| c.set_view(ViewPatch { filters: Some(Filters::default()), ..Default::default() }));

    // ── viewer ───────────────────────────────────────────────────────────
    let order: Vec<String> = run.visible(cx).iter().map(|i| i.id.clone()).collect();
    run.edit(cx, |c| c.set_selection(vec![order[0].clone()]));
    run.focus_grid(cx);
    run.key(49, " ", 0);
    let open = run.until(1000, cx, |run, cx| run.read(cx, |view, _| view.viewer.is_some()).unwrap_or(false)).await;
    check.ok("viewer: Space opens it", open, "");
    run.settle(400, cx).await;
    run.shot("viewer");
    run.key(124, "\u{f703}", 0);
    let stepped = run.read(cx, |view, cx| view.model.read(cx).controller.view.viewer.clone()).flatten();
    check.ok("viewer: → steps to the next", stepped.as_deref() == order.get(1).map(String::as_str), format!("{stepped:?}"));
    run.key(29, "0", mac::CMD);
    let zoom = run
        .until(1500, cx, |run, cx| {
            run.read(cx, |view, cx| view.viewer.as_ref().map(|v| (v.read(cx).zoom() - 1.).abs() < 0.01)).flatten().unwrap_or(false)
        })
        .await;
    check.ok("viewer: ⌘0 shows it at 100%", zoom, "");
    run.shot("viewer-100");
    run.key(53, "\u{1b}", 0);
    let closed = run.until(500, cx, |run, cx| run.read(cx, |view, _| view.viewer.is_none()).unwrap_or(false)).await;
    check.ok("viewer: Esc closes it", closed, "");

    // ── trash ────────────────────────────────────────────────────────────
    let green = by_name(&run.items(cx), "Green").map(|i| i.id.clone()).unwrap_or_default();
    run.edit(cx, |c| c.set_selection(vec![green.clone()]));
    run.focus_grid(cx);
    run.key(51, "\u{7f}", 0);
    check.ok("trash: ⌫ trashes the selection", by_name(&run.items(cx), "Green").is_some_and(|i| i.deleted.is_some()), "");
    check.ok("trash: trashed items leave All", !run.visible(cx).iter().any(|i| i.id == green), "");
    run.edit(cx, |c| c.restore(&[green.clone()]));
    check.ok("trash: restore", by_name(&run.items(cx), "Green").is_some_and(|i| i.deleted.is_none()), "");
    run.edit(cx, |c| c.trash(&[green.clone()]));
    run.edit(cx, |c| c.set_view(ViewPatch { scope: Some(Scope::Trash), selection: Some(vec![green.clone()]), ..Default::default() }));
    run.focus_grid(cx);
    run.key(51, "\u{7f}", 0);
    let asking = run.read(cx, |view, _| matches!(view.dialog, Some(crate::library::dialogs::Dialog::ConfirmEmpty { .. }))).unwrap_or(false);
    check.ok("trash: deleting from the trash asks first", asking, "");
    run.settle(100, cx).await;
    run.shot("confirm");
    let _ = run.act(cx, |view, window, cx| crate::library::dialogs::confirm_for_test(view, window, cx));
    let gone = run
        .until(2000, cx, |run, cx| by_name(&run.items(cx), "Green").is_none() && !run.vault.join(&files).join("Green.png").exists())
        .await;
    check.ok("trash: deleted for good, the file to the (test) trash", gone && scratch_dir().join("Trash/Green.png").is_file(), "");
    run.edit(cx, |c| c.set_view(ViewPatch { scope: Some(Scope::All), ..Default::default() }));

    // ── save, close, reopen ──────────────────────────────────────────────
    let _ = run.act(cx, |view, _, cx| {
        crate::note_applet::NoteApplet::commit(view, cx).map(|text| cx.emit(crate::note_applet::NoteAppletEvent::Changed(text)))
    });
    run.settle(1500, cx).await;
    let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
    let expected = run
        .read(cx, |view, cx| {
            library::format::parse_library(&on_disk)
                .ok()
                .map(|parsed| library::format::serialize_library(&parsed, &view.model.read(cx).controller.data))
        })
        .flatten();
    check.ok("save: the note on disk is the library as it is", expected.as_deref() == Some(on_disk.as_str()), "differs");
    let count = library::format::parse_library(&on_disk).map(|p| p.data.items.len()).unwrap_or(0);
    check.ok("save: every item is in the file", count == run.items(cx).len() && count > 0, format!("{count} in the file"));
    let before = run.read(cx, |view, cx| view.model.read(cx).controller.data.clone()).unwrap();
    let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    reopen(run, &path, cx).await;
    let after = run.read(cx, |view, cx| view.model.read(cx).controller.data.clone());
    check.ok(
        "reopen: the same library shows",
        after.as_ref().is_some_and(|a| a.items == before.items && a.folders == before.folders && a.smart_folders == before.smart_folders),
        "",
    );
    let unchanged = std::fs::read_to_string(&path).unwrap_or_default() == on_disk
        && std::fs::metadata(&path).and_then(|m| m.modified()).ok() == modified;
    check.ok("reopen: opening rewrites nothing", unchanged, "");
    run.shot("reopened");
    let before = cx.update(|cx| crate::images::GpuTextures::global(cx).resident_bytes());
    let id = cx.update(|cx| run.workspace.read(cx).active_pane()).unwrap_or_default();
    let _ = run.window.update(cx, |_, window, cx| run.workspace.update(cx, |ws, cx| ws.remove(&id, window, cx)));
    run.settle(300, cx).await;
    let after = cx.update(|cx| crate::images::GpuTextures::global(cx).resident_bytes());
    check.ok("close: the library's thumbnails leave the GPU", before > 0 && after == 0, format!("{before} → {after} bytes"));

    // An Electron-written library opens, and an edit and its undo write it back unchanged.
    let written = run.vault.join("Electron/Written.md");
    let original = std::fs::read_to_string(&written).unwrap_or_default();
    open_note(run, &written, cx).await;
    let items = run.items(cx).len();
    let expected = library::format::parse_library(&original).map(|p| p.data.items.len()).unwrap_or(usize::MAX);
    check.ok("electron: a library written by the Electron app opens", items == expected, format!("{items} of {expected}"));
    if let Some(first) = run.items(cx).first().map(|i| i.id.clone()) {
        run.edit(cx, |c| c.rate(&[first.clone()], 2));
        run.edit(cx, |c| c.undo());
    }
    let _ = run.act(cx, |view, _, cx| {
        crate::note_applet::NoteApplet::commit(view, cx).map(|text| cx.emit(crate::note_applet::NoteAppletEvent::Changed(text)))
    });
    run.settle(1200, cx).await;
    let now = std::fs::read_to_string(&written).unwrap_or_default();
    let serialized = run
        .read(cx, |view, cx| {
            library::format::parse_library(&original)
                .ok()
                .map(|p| library::format::serialize_library(&p, &view.model.read(cx).controller.data))
        })
        .flatten();
    check.ok(
        "electron: after an edit and its undo the library serializes to the same bytes",
        serialized.as_deref() == Some(original.as_str()),
        "differs",
    );
    check.ok("electron: the file is unchanged", now == original, format!("{} bytes, was {}", now.len(), original.len()));
    drags(run, check, &path, cx).await;
    #[cfg(target_os = "macos")]
    media(run, check, &path, cx).await;
}

/// Files other than pictures: QuickLook previews for each kind; the viewer
/// plays the movie (muted, looping as a short clip, with its keys) and the
/// tone, and shows a PDF's preview with its Open button.
#[cfg(target_os = "macos")]
async fn media(run: &Run, check: &mut Check, library_note: &Path, cx: &mut AsyncApp) {
    open_note(run, library_note, cx).await;
    let Some(library) = run.view(cx) else {
        check.ok("media: the library opens", false, "");
        return;
    };
    let names = ["Clip", "Tone", "Page", "Face", "Notes"];
    let files: Vec<PathBuf> =
        std::fs::read_dir(scratch_dir().join("Outside/Media")).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    library.update(cx, |view, cx| view.model.update(cx, |m, cx| m.add_paths(files, cx)));
    let added = run.until(10_000, cx, |run, cx| names.iter().all(|n| by_name(&run.items(cx), n).is_some())).await;
    check.ok(
        "media: a movie, a tone, a PDF, a font and a text file are added",
        added,
        format!("{:?}", run.items(cx).iter().map(|i| i.name.clone()).collect::<Vec<_>>()),
    );
    // A system preview of each, through the shared thumbnail cache.
    let vault = run.vault.clone();
    let items = run.items(cx);
    let started = Instant::now();
    let mut previews = Vec::new();
    for name in names {
        let Some(item) = by_name(&items, name) else { continue };
        let relative = library::model::item_path(&item.src);
        let absolute = vault.join(&relative);
        let ready = run
            .until(20_000, cx, |_, _| {
                matches!(
                    crate::images::thumbs::service().get(&absolute, &relative, 256),
                    crate::images::thumbs::Thumb::Ready { exact: true, .. }
                )
            })
            .await;
        previews.push((name, ready));
    }
    log::info!("library measure: system previews of five files: {:.0} ms", started.elapsed().as_secs_f64() * 1000.);
    for (name, ready) in &previews {
        check.ok(&format!("media: a system preview of {name}"), *ready, "no thumbnail");
    }
    // The movie's preview is a frame of it (blue), not an icon.
    let clip = by_name(&items, "Clip").map(|i| vault.join(library::model::item_path(&i.src)));
    let frame = clip.and_then(|c| image_cache::system::thumbnail(&c, 128));
    let blue = frame.as_ref().map_or(0, |f| f.bgra.chunks_exact(4).filter(|p| p[0] > 150 && p[2] < 80).count());
    check.ok("media: the movie's preview shows its frames", blue > 500, format!("{blue} blue pixels"));
    run.edit(cx, |c| {
        c.set_view(ViewPatch {
            scope: Some(Scope::All),
            search: Some(String::new()),
            filters: Some(Filters::default()),
            ..Default::default()
        })
    });
    run.settle(300, cx).await;
    run.shot("media-grid");

    // The movie plays in the viewer, muted.
    let open = |name: &str, run: &Run, cx: &mut AsyncApp| {
        if let Some(id) = by_name(&run.items(cx), name).map(|i| i.id.clone()) {
            run.edit(cx, |c| c.set_view(ViewPatch { viewer: Some(Some(id.clone())), selection: Some(vec![id]), ..Default::default() }));
        }
    };
    let player = |run: &Run, cx: &mut AsyncApp| -> Option<(bool, f64, Option<f64>, bool, f32, bool)> {
        run.read(cx, |view, cx| {
            let viewer = view.viewer.as_ref()?.read(cx);
            let p = viewer.player.as_ref()?;
            Some((p.playing(), p.position(), p.duration(), p.muted(), p.volume(), viewer.has_frame()))
        })
        .flatten()
    };
    open("Clip", run, cx);
    let playing = run.until(8000, cx, |run, cx| player(run, cx).is_some_and(|p| p.0 && p.1 > 0.2 && p.5)).await;
    let state = player(run, cx);
    check.ok("media viewer: the movie autoplays and its frames show", playing, format!("{state:?}"));
    check.ok("media viewer: verification runs are silent (muted, volume 0)", state.is_some_and(|p| p.3 && p.4 == 0.), format!("{state:?}"));
    run.shot("viewer-video");
    // A two-second clip loops.
    run.settle(2600, cx).await;
    let state = player(run, cx);
    check.ok("media viewer: a clip up to 30 s loops", state.is_some_and(|p| p.0 && p.1 < 2.), format!("{state:?}"));
    let annotated = by_name(&run.items(cx), "Clip").map(|i| (i.duration, i.w, i.h));
    check.ok(
        "media viewer: its length and size are written to the item",
        annotated.is_some_and(|(d, w, h)| d.is_some_and(|d| (d - 2.).abs() < 0.1) && w == Some(160.) && h == Some(120.)),
        format!("{annotated:?}"),
    );
    // Space pauses, ] steps a frame, M doesn't unmute a verification run.
    run.key(49, " ", 0);
    run.settle(150, cx).await;
    let paused = player(run, cx);
    run.key(30, "]", 0);
    run.settle(300, cx).await;
    let stepped = player(run, cx);
    check.ok("media viewer: Space pauses", paused.is_some_and(|p| !p.0), format!("{paused:?}"));
    check.ok(
        "media viewer: ] steps a frame",
        matches!((paused, stepped), (Some(a), Some(b)) if !b.0 && (b.1 - a.1 - 1. / 30.).abs() < 0.02),
        format!("{paused:?} → {stepped:?}"),
    );
    run.key(46, "m", 0);
    run.settle(100, cx).await;
    check.ok("media viewer: M can't unmute a verification run", player(run, cx).is_some_and(|p| p.3), "");
    // The tone plays, muted, under its preview.
    open("Tone", run, cx);
    let playing = run.until(8000, cx, |run, cx| player(run, cx).is_some_and(|p| p.0 && p.1 > 0.2)).await;
    let state = player(run, cx);
    check.ok("media viewer: audio autoplays, silent", playing && state.is_some_and(|p| p.3 && p.4 == 0. && !p.5), format!("{state:?}"));
    run.shot("viewer-audio");
    // A PDF: its preview and an Open button; no player.
    open("Page", run, cx);
    run.settle(800, cx).await;
    let none = run.read(cx, |view, cx| view.viewer.as_ref().is_some_and(|v| v.read(cx).player.is_none())).unwrap_or(false);
    check.ok("media viewer: other files show their preview, with no player", none, "");
    run.shot("viewer-file");
    run.edit(cx, |c| c.set_view(ViewPatch { viewer: Some(None), ..Default::default() }));
    run.settle(200, cx).await;
    // A video card plays under the pointer, muted, and scrubs with it.
    let index = cx.update(|cx| library.read(cx).grid.read(cx).items().iter().position(|i| i.name == "Clip"));
    let tile = index.and_then(|index| {
        run.read(cx, |view, cx| {
            let grid = view.grid.read(cx);
            let tile = grid.layout().tiles.iter().find(|t| t.index == index)?;
            let inset = library::grid::INSET;
            Some((
                f64::from(grid.bounds.origin.x) + inset + tile.x,
                f64::from(grid.bounds.origin.y) + inset + tile.y - grid.scroll,
                tile.w,
                tile.h,
            ))
        })
        .flatten()
    });
    let hover = |run: &Run, cx: &mut AsyncApp| run.read(cx, |view, cx| view.grid.read(cx).hover_video_for_test()).flatten();
    let move_to = |x: f64, y: f64, run: &Run, cx: &mut AsyncApp| {
        let event = PlatformInput::MouseMove(MouseMoveEvent {
            position: point(px(x as f32), px(y as f32)),
            pressed_button: None,
            modifiers: Modifiers::default(),
        });
        let _ = run.window.update(cx, |_, window, cx| window.dispatch_event(event, cx));
        run.draw();
    };
    if let Some((x, y, w, h)) = tile {
        move_to(x + w * 0.2, y + h / 2., run, cx);
        let playing = run.until(5000, cx, |run, cx| hover(run, cx).is_some_and(|h| h.1 && h.2 > 0.1)).await;
        check.ok("grid: a video card plays under the pointer", playing, format!("{:?}", hover(run, cx)));
        move_to(x + w * 0.9, y + h / 2., run, cx);
        run.settle(60, cx).await;
        let scrubbed = hover(run, cx);
        check.ok("grid: moving across it scrubs", scrubbed.is_some_and(|h| h.2 > 1.5), format!("{scrubbed:?}"));
        run.shot("grid-hover-video");
        move_to(x - 40., y - 40., run, cx);
        run.settle(100, cx).await;
        check.ok("grid: leaving the card stops it", hover(run, cx).is_none(), "");
    }
}

/// Library cards dragged out of the grid with real pointer events (gpui's
/// in-app drag, under the screen guard): onto an artboard beside the library
/// the image is linked where it is, at the drop point; into a note the
/// selection lands as one `![[path]]` per line where it is dropped, selected.
async fn drags(run: &Run, check: &mut Check, library_note: &Path, cx: &mut AsyncApp) {
    let board_note = run.vault.join("Drop board.md");
    let text_note = run.vault.join("Drop note.md");
    let _ = std::fs::write(&board_note, artboard::empty_artboard());
    let _ = std::fs::write(&text_note, "# Drops\n\nFirst line\n\nLast line\n");
    open_note(run, library_note, cx).await;
    let Some(library) = run.view(cx) else {
        check.ok("drag: the library opens", false, "");
        return;
    };
    let library_pane = cx.update(|cx| run.workspace.read(cx).active_pane()).unwrap_or_default();
    run.edit(cx, |c| {
        c.set_view(ViewPatch {
            scope: Some(Scope::All),
            search: Some(String::new()),
            filters: Some(Filters::default()),
            sort: Some(Sort { key: SortKey::Name, descending: false }),
            selection: Some(Vec::new()),
            ..Default::default()
        })
    });
    let side = |path: PathBuf, from: String, run: &Run, cx: &mut AsyncApp| {
        run.window
            .update(cx, |_, window, cx| {
                run.workspace.update(cx, |ws, cx| {
                    ws.open_note(
                        &path,
                        Some(&from),
                        crate::host::LinkOptions { keep: true, side: true, ..Default::default() },
                        None,
                        false,
                        window,
                        cx,
                    )
                })
            })
            .ok()
            .flatten()
    };
    let Some(board_pane) = side(board_note.clone(), library_pane.clone(), run, cx) else {
        check.ok("drag: an artboard opens beside the library", false, "");
        return;
    };
    run.settle(800, cx).await;
    let board = cx
        .update(|cx| run.workspace.read(cx).applet_view(&board_pane, cx))
        .and_then(|v| v.downcast::<crate::artboard::ArtboardView>().ok());
    let Some(board) = board else {
        check.ok("drag: an artboard opens beside the library", false, "not a board");
        return;
    };
    // The card of a linked vault image (`Refs/Sky.png`).
    let card_of = |name: &str, run: &Run, cx: &mut AsyncApp| -> Option<(f64, f64)> {
        let index = cx.update(|cx| library.read(cx).grid.read(cx).items().iter().position(|i| i.name == name))?;
        cx.update(|cx| {
            let grid = library.read(cx).grid.read(cx);
            let tile = grid.layout().tiles.iter().find(|t| t.index == index)?;
            let inset = library::grid::INSET;
            Some((
                f64::from(grid.bounds.origin.x) + inset + tile.x + tile.w / 2.,
                f64::from(grid.bounds.origin.y) + inset + tile.y + tile.h / 2. - grid.scroll,
            ))
        })
        .filter(|_| run.ns != 0)
    };
    let drag = async |from: (f64, f64), to: (f64, f64), flags: usize, run: &Run, cx: &mut AsyncApp| -> Vec<String> {
        let watch = screen_guard::watch();
        mac::send_mouse_with(run.ns(), mac::MouseKind::Moved, from.0, from.1, flags);
        run.draw();
        run.settle(50, cx).await;
        mac::send_mouse_with(run.ns(), mac::MouseKind::Down, from.0, from.1, flags);
        run.draw();
        for step in 1..=16 {
            let t = step as f64 / 16.;
            mac::send_mouse_with(run.ns(), mac::MouseKind::Dragged, from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t, flags);
            run.draw();
            run.wait(8, cx).await;
        }
        mac::send_mouse_with(run.ns(), mac::MouseKind::Up, to.0, to.1, flags);
        run.draw();
        run.wait(20, cx).await;
        match watch.finish(Duration::from_millis(300), cx).await {
            Ok(()) => Vec::new(),
            Err(shown) => vec![shown],
        }
    };
    let board_bounds = cx.update(|cx| board.read(cx).board.read(cx).bounds);
    let target = (f64::from(board_bounds.center().x) + 40., f64::from(board_bounds.center().y) - 30.);
    let Some(sky) = card_of("Sky", run, cx) else {
        check.ok("drag: the Sky card shows", false, "");
        return;
    };
    let shown = drag(sky, target, 0, run, cx).await;
    check.ok("drag to artboard: nothing shows on screen (no OS drag session)", shown.is_empty(), shown.join("; "));
    let placed = run.until(3000, cx, |_, cx| cx.update(|cx| board.read(cx).editor(cx).store.len()) > 0).await;
    let (items, at) = cx.update(|cx| {
        let editor = board.read(cx).editor(cx);
        let at = editor.to_world(artboard::geometry::Point {
            x: target.0 - f64::from(board_bounds.origin.x),
            y: target.1 - f64::from(board_bounds.origin.y),
        });
        (editor.store.all().to_vec(), at)
    });
    let linked = items.iter().find_map(|i| i.image().map(|image| (image.src.clone(), i.x, i.y)));
    check.ok(
        "drag to artboard: the image is linked where it is (not copied)",
        placed && linked.as_ref().is_some_and(|(src, _, _)| src == "[[Refs/Sky.png]]") && !run.vault.join("Drop board").exists(),
        format!("{linked:?}"),
    );
    check.ok(
        "drag to artboard: it lands centred on the drop point",
        linked.as_ref().is_some_and(|(_, x, y)| (x - at.x).abs() < 2. && (y - at.y).abs() < 2.),
        format!("{linked:?} vs {at:?}"),
    );
    let library_unchanged = cx.update(|cx| library.read(cx).model.read(cx).controller.data.items.iter().any(|i| i.name == "Sky"));
    check.ok("drag to artboard: the library keeps its item", library_unchanged, "");
    run.settle(200, cx).await;
    run.shot("drag-artboard");

    // Two cards (⌘-click selects the second) into a note between its lines.
    let Some(note_pane) = side(text_note.clone(), board_pane.clone(), run, cx) else {
        check.ok("drag: a note opens beside the library", false, "");
        return;
    };
    run.settle(800, cx).await;
    let names: Vec<String> =
        cx.update(|cx| library.read(cx).grid.read(cx).items().iter().filter(|i| i.ext == "png").take(2).map(|i| i.name.clone()).collect());
    let (Some(first), Some(second)) = (names.first().and_then(|n| card_of(n, run, cx)), names.get(1).and_then(|n| card_of(n, run, cx)))
    else {
        check.ok("drag: two image cards show", false, format!("{names:?}"));
        return;
    };
    run.click(first.0, first.1, 0);
    run.click(second.0, second.1, mac::CMD);
    run.settle(100, cx).await;
    let selected: Vec<String> = cx.update(|cx| {
        let c = &library.read(cx).model.read(cx).controller;
        c.view.selection.iter().filter_map(|id| c.item(id)).map(|i| library::model::item_path(&i.src)).collect()
    });
    let editor = cx.update(|cx| run.workspace.read(cx).note_view(&note_pane)).map(|n| cx.update(|cx| n.read(cx).editor()));
    let Some(editor) = editor else {
        check.ok("drag: a note opens beside the library", false, "no editor");
        return;
    };
    let before = cx.update(|cx| editor.read(cx).text().to_owned());
    let at_line = before.find("Last line").unwrap_or(0) as u32;
    let Some(drop_at) = cx.update(|cx| editor.read(cx).point_for_test(at_line)) else {
        check.ok("drag: the note's last line shows", false, "");
        return;
    };
    let to = (f64::from(drop_at.x) + 1., f64::from(drop_at.y) + 6.);
    let shown = drag(first, to, 0, run, cx).await;
    check.ok("drag to note: nothing shows on screen (no OS drag session)", shown.is_empty(), shown.join("; "));
    run.settle(200, cx).await;
    let (after, selection) = cx.update(|cx| (editor.read(cx).text().to_owned(), editor.read(cx).selection_for_test()));
    let embeds = selected.iter().map(|p| format!("![[{p}]]")).collect::<Vec<_>>().join("\n");
    let expected = format!("{}{}{}", &before[..at_line as usize], embeds, &before[at_line as usize..]);
    check.ok(
        "drag to note: the selection lands as one embed per line where it drops",
        selected.len() == 2 && after == expected,
        format!("{after:?}"),
    );
    check.ok(
        "drag to note: the inserted embeds are selected",
        selection == (at_line, at_line + embeds.len() as u32),
        format!("{selection:?}"),
    );
    run.settle(1500, cx).await;
    run.shot("drag-note");
    let saved = std::fs::read_to_string(&text_note).unwrap_or_default();
    check.ok("drag to note: the note saves with the embeds", saved == expected, format!("{saved:?}"));
}

/// Closes the active pane, then opens `path`.
async fn reopen(run: &Run, path: &Path, cx: &mut AsyncApp) {
    let id = cx.update(|cx| run.workspace.read(cx).active_pane()).unwrap_or_default();
    let _ = run.window.update(cx, |_, window, cx| run.workspace.update(cx, |ws, cx| ws.remove(&id, window, cx)));
    run.settle(300, cx).await;
    open_note(run, path, cx).await;
}

async fn open_note(run: &Run, path: &Path, cx: &mut AsyncApp) {
    let path = path.to_path_buf();
    let _ = run.window.update(cx, |_, window, cx| {
        run.workspace.update(cx, |ws, cx| {
            ws.open_note(&path, None, crate::host::LinkOptions { keep: true, ..Default::default() }, None, false, window, cx);
        })
    });
    run.settle(1000, cx).await;
}

// ── perf ─────────────────────────────────────────────────────────────

const PERF_ITEMS: usize = 10_000;

/// 10,000 small procedural JPEGs (`Library/Perf/`) and the library naming
/// them, with palettes and tags as an imported library has.
fn perf_library(vault: &Path) {
    let started = Instant::now();
    let threads: Vec<_> = (0..8)
        .map(|t| {
            let vault = vault.to_path_buf();
            std::thread::spawn(move || {
                let mut items = Vec::new();
                for i in (t..PERF_ITEMS).step_by(8) {
                    let hue = (i * 37 % 360) as f32;
                    let rgb = |h: f32| {
                        let x = |n: f32| {
                            let k = (n + h / 30.) % 12.;
                            (255. * (0.5 - 0.4 * (k - 3.).min(9. - k).clamp(-1., 1.))) as u8
                        };
                        [x(0.), x(8.), x(4.)]
                    };
                    let (w, h) = [(240, 180), (180, 240), (220, 220), (300, 120)][i % 4];
                    let name = format!("Perf {i:05}");
                    let rel = format!("Library/Perf/{name}.jpg");
                    let bytes =
                        image_cache::decode::encode_jpeg(&picture(w, h, rgb(hue), rgb((hue + 120.) % 360.)), 0.8).unwrap_or_default();
                    write(&vault.join(&rel), &bytes);
                    let mut item = LibraryItem::new(
                        format!("PERF{i:06}"),
                        format!("[[{rel}]]"),
                        name,
                        "jpg",
                        bytes.len() as f64,
                        1_700_000_000_000. + i as f64 * 1000.,
                    );
                    item.w = Some(w as f64);
                    item.h = Some(h as f64);
                    let [r, g, b] = rgb(hue);
                    item.palette = Some(vec![(format!("{r:02x}{g:02x}{b:02x}"), 66.), ("808080".into(), 34.)]);
                    item.tags = vec![["ink", "figure", "landscape", "colour"][i % 4].to_owned()];
                    item.rating = (i % 7 == 0).then_some((i % 5 + 1) as u8);
                    items.push(item);
                }
                items
            })
        })
        .collect();
    let mut items: Vec<LibraryItem> = threads.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect();
    items.sort_by(|a, b| a.id.cmp(&b.id));
    let text = library::format::empty_library(Some("Library/Perf"));
    if let Ok(parsed) = library::format::parse_library(&text) {
        let data = library::model::LibraryData::with_items(items);
        write(&vault.join("Library/Perf library.md"), library::format::serialize_library(&parsed, &data).as_bytes());
    }
    log::info!("library: perf library made in {:.1} s", started.elapsed().as_secs_f64());
}

/// Paint work and the intervals between frames; an interval spanning
/// `paused` (a picture taken mid-run) isn't counted.
fn stats(label: &str, frames: &[(Instant, Duration)], paused: Option<(Instant, Instant)>) {
    if frames.len() < 2 {
        log::info!("library: perf {label}: no frames");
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
        "library: perf {label}: {} frames, paint work p50 {:.2} / p95 {:.2} / max {:.2} ms, intervals over 17 ms: {slow}, longest {:.1} ms",
        frames.len(),
        p(0.5),
        p(0.95),
        work[work.len() - 1],
        intervals.iter().cloned().fold(0., f64::max)
    );
}

/// Whether every card in view has a thumbnail.
fn screen_ready(run: &Run, cx: &mut AsyncApp) -> bool {
    run.read(cx, |view, cx| view.grid.read(cx).all_shown).unwrap_or(false)
}

async fn perf(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let (heap0, footprint0) = crate::images::footprint_mb();
    let path = run.vault.join("Library/Perf library.md");
    let started = Instant::now();
    let _ = run.window.update(cx, |_, window, cx| {
        run.workspace.update(cx, |ws, cx| {
            ws.open_note(&path, None, crate::host::LinkOptions { keep: true, ..Default::default() }, None, false, window, cx);
        })
    });
    let mut first_frame = None;
    let mut first_screen = None;
    for _ in 0..3000 {
        run.draw();
        if first_frame.is_none() && run.read(cx, |view, cx| view.grid.read(cx).items().len() == PERF_ITEMS).unwrap_or(false) {
            first_frame = Some(started.elapsed());
        }
        if first_frame.is_some() && screen_ready(run, cx) {
            first_screen = Some(started.elapsed());
            break;
        }
        run.wait(5, cx).await;
    }
    log::info!(
        "library: perf open: grid of {PERF_ITEMS} in {:.0} ms, first screen of thumbnails in {:.0} ms",
        first_frame.unwrap_or_default().as_secs_f64() * 1000.,
        first_screen.unwrap_or_default().as_secs_f64() * 1000.
    );
    check.ok("perf: 10,000 items open", first_frame.is_some(), "the grid never filled");
    check.ok("perf: the first screen of thumbnails shows", first_screen.is_some(), "");
    run.settle(300, cx).await;
    run.shot("perf-open");
    let Some(view) = run.view(cx) else { return };
    let grid = cx.update(|cx| view.read(cx).grid.clone());
    // Scrolling at a simulated 120 Hz: the grid's own paint work and the intervals.
    for (label, step, ticks) in [("scroll slowly", 6., 480usize), ("fling through the library", 160., 480)] {
        cx.update(|cx| grid.update(cx, |grid, _| grid.frames = Some(Vec::new())));
        let period = Duration::from_micros(8333);
        let mut next = Instant::now();
        let mut paused = None;
        let mut whole = Vec::new();
        let (mut gaps, mut last_tick): (Vec<f64>, Option<Instant>) = (Vec::new(), None);
        let mut skipped = 0;
        for tick in 0..ticks {
            let now = Instant::now();
            if next > now {
                cx.background_executor().timer(next - now).await;
            }
            next = Instant::now() + period;
            if let Some(last) = last_tick {
                gaps.push((Instant::now() - last).as_secs_f64() * 1000.);
            }
            last_tick = Some(Instant::now());
            let _ = run
                .window
                .update(cx, |_, _, cx| grid.update(cx, |grid, cx| grid.scroll_by(if tick < ticks / 2 { step } else { -step }, cx)));
            let drawn = Instant::now();
            let before = cx.update(|cx| grid.read(cx).frames.as_ref().map_or(0, Vec::len));
            run.draw();
            whole.push(drawn.elapsed().as_secs_f64() * 1000.);
            let after = cx.update(|cx| grid.read(cx).frames.as_ref().map_or(0, Vec::len));
            if after == before {
                skipped += 1;
            }
            if tick == ticks / 2 {
                let from = Instant::now();
                run.shot(if step < 10. { "perf-scrolled" } else { "perf-flung" });
                paused = Some((from, Instant::now()));
                next = Instant::now();
                last_tick = None;
            }
        }
        let frames = cx.update(|cx| grid.update(cx, |grid, _| grid.frames.take().unwrap_or_default()));
        stats(label, &frames, paused);
        whole.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let p = |q: f64| whole[((whole.len() - 1) as f64 * q).round() as usize];
        log::info!(
            "library: perf {label}: whole window frames p50 {:.2} / p95 {:.2} / max {:.2} ms, over 8.3 ms: {}; ticks over 17 ms apart: {}, longest {:.1} ms; ticks whose draw didn't paint the grid: {skipped}",
            p(0.5),
            p(0.95),
            whole[whole.len() - 1],
            whole.iter().filter(|w| **w > 8.33).count(),
            gaps.iter().filter(|g| **g > 17.).count(),
            gaps.iter().cloned().fold(0., f64::max)
        );
    }
    // Search: from the change to the new visible list, then to the drawn frame.
    // Search, filter and sort: the controller's new visible list (what the
    // grid lays out), then the frame that shows it.
    let timed = |run: &Run,
                 cx: &mut AsyncApp,
                 label: String,
                 f: Box<dyn FnOnce(&mut LibraryView, &mut Window, &mut Context<LibraryView>) -> usize>| {
        let started = Instant::now();
        let mut listed = Duration::ZERO;
        let count = run.window.update(cx, |_, window, cx| {
            let view = run
                .workspace
                .read(cx)
                .active_pane()
                .and_then(|id| run.workspace.read(cx).applet_view(&id, cx))
                .and_then(|v| v.downcast::<LibraryView>().ok())?;
            let count = view.update(cx, |view, cx| f(view, window, cx));
            listed = started.elapsed();
            Some(count)
        });
        run.draw();
        log::info!(
            "library: perf {label}: {} items listed in {:.1} ms, drawn in {:.1} ms",
            count.ok().flatten().unwrap_or(0),
            listed.as_secs_f64() * 1000.,
            started.elapsed().as_secs_f64() * 1000.
        );
    };
    for query in ["perf 0042", "figure", "zzz-none", ""] {
        timed(
            run,
            cx,
            format!("search {query:?}"),
            Box::new(move |view, window, cx| {
                view.toolbar.update(cx, |t, cx| t.set_search(query, window, cx));
                view.model.update(cx, |m, _| m.controller.visible().len())
            }),
        );
    }
    let set = |patch: ViewPatch| -> Box<dyn FnOnce(&mut LibraryView, &mut Window, &mut Context<LibraryView>) -> usize> {
        Box::new(move |view, _, cx| {
            view.model.update(cx, |m, cx| {
                m.act(cx, |c| {
                    c.set_view(patch);
                    c.visible().len()
                })
            })
        })
    };
    timed(
        run,
        cx,
        "colour search".into(),
        set(ViewPatch {
            filters: Some(Filters { colors: vec![ColorFilter { hex: "e04040".into(), tolerance: 30. }], ..Default::default() }),
            ..Default::default()
        }),
    );
    timed(
        run,
        cx,
        "tag filter".into(),
        set(ViewPatch {
            filters: Some(Filters {
                tags: Some(library::query::TagFilter { values: vec!["ink".into()], mode: library::query::TagMode::Any }),
                ..Default::default()
            }),
            ..Default::default()
        }),
    );
    timed(run, cx, "no filters".into(), set(ViewPatch { filters: Some(Filters::default()), ..Default::default() }));
    timed(
        run,
        cx,
        "sort by name".into(),
        set(ViewPatch { sort: Some(Sort { key: SortKey::Name, descending: true }), ..Default::default() }),
    );
    let (heap, footprint) = crate::images::footprint_mb();
    let resident = cx.update(|cx| crate::images::GpuTextures::global(cx).resident_bytes());
    let (thumb_bytes, thumbs_made, _) = crate::images::thumbs::service().stats();
    log::info!(
        "library: perf memory: heap {heap:.0} MB (+{:.0}), footprint {footprint:.0} MB (+{:.0}); thumbnails in memory {:.0} MB ({} made); atlas holds {:.0} MB",
        heap - heap0,
        footprint - footprint0,
        thumb_bytes as f64 / 1_048_576.,
        thumbs_made,
        resident as f64 / 1_048_576.
    );
    let _ = std::fs::remove_dir_all(run.vault.join("Library/Perf"));
}
