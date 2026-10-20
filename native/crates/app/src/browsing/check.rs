//! The hidden check for history, bookmarks and importing
//! (`NOTOLIBRA_CAPTURE=<dir/name.png> NOTOLIBRA_BROWSING_TEST=1`).
//!
//! It runs over local pages served from a scratch folder on 127.0.0.1 (no
//! network), a scratch vault, the run's own browser data store (in its
//! temporary profile), a scratch Trash, and a synthetic Zen installation
//! (`browser_data::fixtures`) that `NOTOLIBRA_IMPORT_HOME` points discovery
//! at, so no real profile or vault is ever read. Steps:
//! - **visits:** the first page's visit; a typed address (the address
//!   bar's Enter); the title arriving after the commit; a link the page
//!   follows itself; a same-document navigation (`pushState`); a reload
//!   that isn't counted.
//! - **suggestions:** "page" typed into the address bar with real keys
//!   lists the visited pages; ↓ and Enter open the first as a typed visit.
//! - **star:** ⌘D makes a note for the page in the scratch vault's
//!   bookmarks folder and opens the editor; renaming there moves the note;
//!   the star again opens that note; a rename outside the app keeps the
//!   star; deleting the note un-stars; Move to Trash un-stars, undoably.
//! - **history view:** ⇧⌘H opens it; newest first; search; delete an entry;
//!   a click opens the page; clearing empties it.
//! - **import:** the dialog lists the synthetic Zen profile and its probes;
//!   importing brings 5 bookmarks (as notes), 9 visits and 7 tabs; the
//!   source's files are unchanged; Zen's spaces listed with their tab counts,
//!   two chosen and made workspaces with their tabs' titles, kept and
//!   active as in Zen; importing again adds nothing, and makes no
//!   workspace or tab twice; a deleted bookmark note
//!   isn't brought back.
//! - **bookmarks view:** the bookmark notes by folder; a folder folds; a
//!   bookmark opened from it is recorded as a bookmark visit.
//!
//! Pictures go beside the capture path. Each step logs `browsing: PASS` or
//! `browsing: FAIL`, then a summary.

use crate::capture::mac;
use crate::tools::ToolView;
use crate::workspace::PaneWorkspace;
use browser_data::Transition;
use gpui_kit::component::WindowExt as _;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The run's scratch folder.
pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-browsing-test-{}", std::process::id()))
}

/// The local server's port (`serve`).
static PORT: std::sync::OnceLock<u16> = std::sync::OnceLock::new();

/// A page of the scratch site, served from 127.0.0.1 (bookmarks are web
/// pages; nothing leaves the machine).
fn page_url(name: &str) -> String {
    format!("http://127.0.0.1:{}/{name}", PORT.get().copied().unwrap_or(0))
}

/// Serves `pages` over HTTP on a local port, for the run's lifetime.
fn serve(pages: PathBuf) -> std::io::Result<u16> {
    use std::io::{BufRead as _, BufReader, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let pages = pages.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    return;
                }
                let path = line.split_whitespace().nth(1).unwrap_or("/").split(['?', '#']).next().unwrap_or("/").trim_start_matches('/').to_owned();
                let mut writer = &stream;
                match (!path.contains("..")).then(|| std::fs::read(pages.join(&path))).and_then(Result::ok) {
                    Some(body) => {
                        let kind = if path.ends_with(".png") { "image/png" } else { "text/html; charset=utf-8" };
                        let _ = write!(writer, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                        let _ = writer.write_all(&body);
                    }
                    None => {
                        let _ = write!(writer, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                }
            });
        }
    });
    Ok(port)
}

const OLDER_NOTE: &str = "---\nurl: \"https://older.example/\"\ndate: \"2026-10-18\"\ntags:\n  - reading\n---\nMy own text.\n";
const CLIPPED_NOTE: &str = "---\nurl: \"https://clipped.example/\"\ntags: []\n---\n";

/// The scratch vault, the local pages, and the synthetic Zen installation;
/// points the first page and discovery at them.
pub fn scratch_vault() -> PathBuf {
    let root = scratch_dir();
    let _ = std::fs::remove_dir_all(&root);
    let vault = root.join("vault");
    let _ = std::fs::create_dir_all(&vault);
    let _ = std::fs::write(vault.join("Welcome.md"), "# Welcome\n");
    // A bookmark note from before the bookmark tag, and a note of the
    // user's own with an address, outside the folder (`older_notes`).
    let _ = std::fs::create_dir_all(vault.join("Web bookmarks"));
    let _ = std::fs::write(vault.join("Web bookmarks/Older page.md"), OLDER_NOTE);
    let _ = std::fs::write(vault.join("Clipped.md"), CLIPPED_NOTE);
    let pages = root.join("pages");
    let _ = std::fs::create_dir_all(&pages);
    for (name, title) in [("a.html", "Page A"), ("b.html", "Page B"), ("c.html", "Page C")] {
        let _ = std::fs::write(pages.join(name), format!("<!doctype html><title>{title}</title><h1>{title}</h1><p>A page for the browsing check.</p>"));
    }
    let _ = std::fs::write(pages.join("icon.html"), "<!doctype html><title>Icon page</title><link rel=icon href=icon.png><h1>Icon page</h1>");
    let _ = std::fs::write(pages.join("icon.png"), crate::engine_ui_check::ICON_PNG);
    match serve(pages) {
        Ok(port) => {
            let _ = PORT.set(port);
        }
        Err(error) => log::error!("browsing: can’t serve the pages: {error}"),
    }
    let home = root.join("home");
    if let Err(error) = browser_data::fixtures::write_zen_install(&home) {
        log::error!("browsing: can’t write the synthetic Zen profile: {error}");
    }
    // SAFETY: set at startup, before the app's threads read the environment.
    unsafe {
        std::env::set_var("NOTOLIBRA_IMPORT_HOME", &home);
        if std::env::var_os("NOTOLIBRA_URL").is_none() {
            std::env::set_var("NOTOLIBRA_URL", page_url("a.html"));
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
            log::info!("browsing: PASS {name}");
        } else {
            log::error!("browsing: FAIL {name}: {detail}");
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

    async fn frames(&self, ms: u64, cx: &mut AsyncApp) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            self.draw();
            cx.background_executor().timer(Duration::from_millis(8)).await;
        }
    }

    async fn until(&self, ms: u64, cx: &mut AsyncApp, mut done: impl FnMut(&Self, &mut AsyncApp) -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            if done(self, cx) {
                return true;
            }
            self.draw();
            cx.background_executor().timer(Duration::from_millis(10)).await;
        }
        done(self, cx)
    }

    fn shot(&self, name: &str) {
        self.draw();
        let file = self.dir.join(format!("{}-{name}.png", self.stem));
        match mac::save_window_png(self.ns(), &file) {
            Ok(()) => log::info!("browsing: saved {}", file.display()),
            Err(error) => log::error!("browsing: cannot save {}: {error:#}", file.display()),
        }
    }

    fn read<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&PaneWorkspace, &App) -> R) -> R {
        cx.update(|cx| f(self.workspace.read(cx), cx))
    }

    fn act<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut PaneWorkspace, &mut Window, &mut Context<PaneWorkspace>) -> R) -> Option<R> {
        let workspace = self.workspace.clone();
        self.window.update(cx, |_, window, cx| workspace.update(cx, |ws, cx| f(ws, window, cx))).ok()
    }

    fn browser(&self, cx: &mut AsyncApp) -> Option<Entity<crate::browser_pane::BrowserPane>> {
        self.read(cx, |ws, _| ws.recent_browser().or_else(|| ws.first_browser()))
    }

    fn with_browser<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut crate::browser_pane::BrowserPane, &mut Window, &mut Context<crate::browser_pane::BrowserPane>) -> R) -> Option<R> {
        let browser = self.browser(cx)?;
        self.window.update(cx, |_, window, cx| browser.update(cx, |b, cx| f(b, window, cx))).ok()
    }

    /// The page's address and whether it's loading.
    fn page(&self, cx: &mut AsyncApp) -> (String, bool) {
        let Some(browser) = self.browser(cx) else { return (String::new(), true) };
        cx.update(|cx| {
            let state = browser.read(cx).page_state();
            let state = state.lock().unwrap();
            (state.url.clone(), state.loading)
        })
    }

    /// Waits until the page shows `url` loaded, then for its visits to be written.
    async fn loaded(&self, url: &str, cx: &mut AsyncApp) -> bool {
        let done = self.until(15_000, cx, |run, cx| {
            let (shown, loading) = run.page(cx);
            shown == url && !loading
        })
        .await;
        // The pane's poll, then the writer.
        self.frames(100, cx).await;
        super::flush();
        done
    }

    fn key(&self, code: u16, text: &str, modifiers: usize) {
        mac::post_key_with(self.ns(), code, text, modifiers);
        self.draw();
    }

    fn type_text(&self, text: &str) {
        for ch in text.chars() {
            let code: u16 = match ch {
                'a' => 0, 'g' => 5, 'e' => 14, 'p' => 35,
                _ => continue,
            };
            mac::post_key(self.ns(), true, code, &ch.to_string());
            mac::post_key(self.ns(), false, code, &ch.to_string());
            self.draw();
        }
    }

    fn tool(&self, cx: &mut AsyncApp, kind: &str) -> Option<ToolView> {
        self.read(cx, |ws, _| ws.first_of_kind(kind).and_then(|id| ws.tool(&id)))
    }
}

/// The transitions of a page's visits, oldest first.
fn transitions(url: &str) -> Vec<Transition> {
    let store = super::store();
    let Some(place) = store.place(url).ok().flatten() else { return Vec::new() };
    let mut visits: Vec<_> = store.visits(0, i64::MAX, 10_000).unwrap_or_default().into_iter().filter(|v| v.place_id == place.id).collect();
    visits.sort_by_key(|v| v.time);
    visits.into_iter().map(|v| v.transition).collect()
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(ns) = window.update(cx, |_, window, _| mac::ns_window(window).map(|p| p as usize)).ok().flatten() else {
        log::error!("browsing: no window");
        return;
    };
    let run = Run {
        workspace,
        window,
        ns,
        dir: path.parent().map(Path::to_owned).unwrap_or_else(std::env::temp_dir),
        stem: path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "native".into()),
    };
    let _ = std::fs::create_dir_all(&run.dir);
    let mut check = Check { passed: 0, failed: Vec::new() };
    mac::set_content_size(run.ns(), 1400., 900.);
    run.frames(500, cx).await;
    visits(&run, &mut check, cx).await;
    suggestions(&run, &mut check, cx).await;
    tab_icon(&run, &mut check, cx).await;
    older_notes(&run, &mut check, cx).await;
    star(&run, &mut check, cx).await;
    history_view(&run, &mut check, cx).await;
    import(&run, &mut check, cx).await;
    bookmarks_view(&run, &mut check, cx).await;
    bookmarks_browser(&run, &mut check, cx).await;
    // Last: its note takes the document group's place.
    property_link(&run, &mut check, cx).await;
    let _ = std::fs::remove_dir_all(scratch_dir());
    log::info!("browsing: {} passed, {} failed{}", check.passed, check.failed.len(), if check.failed.is_empty() { String::new() } else { format!(": {}", check.failed.join("; ")) });
}

async fn visits(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let (a, b, c) = (page_url("a.html"), page_url("b.html"), page_url("c.html"));
    let loaded = run.loaded(&a, cx).await;
    check.ok("the first page loads", loaded, format!("{:?}", run.page(cx)));
    let store = super::store();
    let place = store.place(&a).ok().flatten();
    check.ok("its visit is recorded with its title", place.as_ref().is_some_and(|p| p.visit_count == 1 && p.title == "Page A"), format!("{place:?}"));

    // A typed address: the address bar's Enter.
    let browser = run.browser(cx);
    run.with_browser(cx, |pane, window, cx| {
        let address = pane.address.clone();
        address.update(cx, |input, cx| {
            input.set_value(b.clone(), window, cx);
            input.focus(window, cx);
        });
        window.dispatch_action(Box::new(gpui_kit::component::input::Enter { secondary: false, shift: false }), cx);
    });
    run.loaded(&b, cx).await;
    let place = store.place(&b).ok().flatten();
    check.ok("an address typed in the address bar is a typed visit", place.as_ref().is_some_and(|p| p.typed_count == 1 && p.title == "Page B"), format!("{place:?} {:?}", transitions(&b)));

    // A link the page follows itself.
    if let Some(browser) = &browser {
        let script = format!("location.href = {}", serde_json::to_string(&c).unwrap_or_default());
        cx.update(|cx| browser.read(cx).run_script(&script));
    }
    run.loaded(&c, cx).await;
    check.ok("a page following a link is a link visit", transitions(&c) == [Transition::Link], format!("{:?}", transitions(&c)));

    // A same-document navigation.
    let fragment = format!("{c}#two");
    if let Some(browser) = &browser {
        cx.update(|cx| browser.read(cx).run_script("history.pushState({}, '', '#two')"));
    }
    run.loaded(&fragment, cx).await;
    check.ok("a same-document navigation is a visit", transitions(&fragment) == [Transition::Link], format!("{:?}", transitions(&fragment)));

    // A reload: a visit that doesn't count.
    run.with_browser(cx, |pane, _, _| {
        if let Some(page) = pane.page() {
            page.reload();
        }
    });
    run.frames(300, cx).await;
    run.loaded(&fragment, cx).await;
    let place = store.place(&fragment).ok().flatten();
    check.ok("a reload is recorded but not counted", transitions(&fragment) == [Transition::Link, Transition::Reload] && place.as_ref().is_some_and(|p| p.visit_count == 1), format!("{:?} {place:?}", transitions(&fragment)));
}

/// A web page's tab shows the page's favicon in place of the globe.
async fn tab_icon(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let page = page_url("icon.html");
    let script = format!("location.href = {}", serde_json::to_string(&page).unwrap_or_default());
    if let Some(browser) = run.browser(cx) {
        cx.update(|cx| browser.read(cx).run_script(&script));
    }
    run.loaded(&page, cx).await;
    let shown = run
        .until(5000, cx, |run, cx| {
            run.read(cx, |ws, _| ws.ordered_panes().iter().any(|id| ws.title(id).title.as_ref() == "Icon page" && ws.title(id).favicon.is_some()))
        })
        .await;
    check.ok("a web page's tab shows its favicon", shown, "");
    run.shot("tab-favicon");
}

async fn suggestions(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    run.with_browser(cx, |pane, window, cx| {
        let address = pane.address.clone();
        address.update(cx, |input, cx| {
            input.set_value(String::new(), window, cx);
            input.focus(window, cx);
        });
    });
    run.frames(100, cx).await;
    run.type_text("page");
    let shown = run.until(5_000, cx, |run, cx| run.read(cx, |ws, cx| ws.recent_browser().is_some_and(|b| b.read(cx).suggestions_for_test().1.len() >= 3))).await;
    let (open, urls) = run.read(cx, |ws, cx| ws.recent_browser().map(|b| b.read(cx).suggestions_for_test()).unwrap_or_default());
    check.ok("typing lists pages from history", shown && open && urls.contains(&page_url("a.html")) && urls.contains(&page_url("b.html")), format!("{open} {urls:?}"));
    run.frames(200, cx).await;
    run.shot("suggestions");
    let first = urls.first().cloned().unwrap_or_default();
    let typed_before = super::store().place(&first).ok().flatten().map(|p| p.typed_count).unwrap_or(0);
    run.key(125, "\u{F701}", 0);
    run.frames(50, cx).await;
    run.key(36, "\r", 0);
    run.loaded(&first, cx).await;
    let typed_after = super::store().place(&first).ok().flatten().map(|p| p.typed_count).unwrap_or(0);
    check.ok("↓ and Enter open the first as a typed visit", run.page(cx).0 == first && typed_after == typed_before + 1, format!("{:?} typed {typed_before} → {typed_after}", run.page(cx)));
}

/// The scratch vault.
fn vault(run: &Run, cx: &mut AsyncApp) -> PathBuf {
    run.read(cx, |ws, _| ws.vault().to_owned())
}

fn starred(run: &Run, cx: &mut AsyncApp) -> bool {
    run.read(cx, |ws, cx| ws.recent_browser().is_some_and(|b| b.read(cx).starred_for_test()))
}

/// Bookmark notes in the folder from before the bookmark tag get it (first,
/// their own tags and text kept); a note elsewhere with an address doesn't.
async fn older_notes(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let root = vault(run, cx);
    let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap_or_default();
    let tagged = run.until(5_000, cx, |_, _| read("Web bookmarks/Older page.md") != OLDER_NOTE).await;
    let older = read("Web bookmarks/Older page.md");
    let expected = OLDER_NOTE.replace("tags:\n  - reading", "tags:\n  - \"web-bookmark\"\n  - \"reading\"");
    check.ok("an older bookmark note gets the bookmark tag, the rest kept", tagged && older == expected, format!("{older:?}"));
    let indexed = run.until(3_000, cx, |_, _| super::notes::index().is_some_and(|i| i.notes_for("https://older.example/").first().is_some_and(|n| n.tags == ["web-bookmark", "reading"]))).await;
    check.ok("the index sees the tag", indexed, "");
    check.ok("a note outside the folder keeps its tags", read("Clipped.md") == CLIPPED_NOTE, read("Clipped.md"));
    // Gone again, for the Web bookmarks pane's own steps.
    let paths = ["Web bookmarks/Older page.md".to_owned(), "Clipped.md".to_owned()];
    for path in &paths {
        let _ = std::fs::remove_file(root.join(path));
    }
    super::notes::touched(&paths);
    run.until(3_000, cx, |_, _| super::notes::index().is_some_and(|i| !i.is_bookmarked("https://older.example/") && !i.is_bookmarked("https://clipped.example/"))).await;
}

/// A note's web address property is a link: a real click on it opens the
/// page in the browser.
async fn property_link(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let root = vault(run, cx);
    let c = page_url("c.html");
    let note = root.join("Link test.md");
    let _ = std::fs::write(&note, format!("---\nurl: \"{c}\"\n---\n"));
    run.act(cx, |ws, window, cx| ws.open_file(&note, true, window, cx));
    let bounds = |run: &Run, cx: &mut AsyncApp| {
        run.read(cx, |ws, cx| ws.active_pane().and_then(|id| ws.note_view(&id)).and_then(|n| n.read(cx).properties().read(cx).link_bounds_for_test("url")))
    };
    run.until(5_000, cx, |run, cx| bounds(run, cx).is_some()).await;
    run.frames(100, cx).await;
    let link = bounds(run, cx);
    let note_tab = run.read(cx, |ws, _| ws.active_pane());
    run.shot("property-link");
    // Through gpui's dispatch: AppKit doesn't hand synthetic events to a
    // window that isn't key (the check's hidden one).
    if let Some(b) = link {
        let at = point(b.origin.x + px(20.), b.origin.y + b.size.height / 2.);
        let events = [
            PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }),
            PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }),
            PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 }),
        ];
        for event in events {
            let _ = run.window.update(cx, |_, window, cx| window.dispatch_event(event, cx));
            run.frames(30, cx).await;
        }
    }
    let opened = run.loaded(&c, cx).await;
    check.ok("a web address property is a link: a click opens the page", link.is_some() && opened, format!("{link:?}, {:?}", run.page(cx)));
    // Gone again: it would show among the bookmarks.
    if let Some(id) = note_tab {
        run.act(cx, |ws, window, cx| ws.close(&id, window, cx));
    }
    // The keyboard back on the page, as before the note took it.
    run.with_browser(cx, |pane, window, cx| {
        let focus = pane.page_focus_for_test();
        window.focus(&focus, cx);
    });
    let _ = std::fs::remove_file(&note);
    super::notes::touched(&["Link test.md".to_owned()]);
    run.until(3_000, cx, |_, _| super::notes::index().is_some_and(|i| !i.is_bookmarked(&c))).await;
}

async fn star(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let a = page_url("a.html");
    let root = vault(run, cx);
    run.with_browser(cx, |pane, _, _| pane.navigate(&page_url("a.html")));
    run.loaded(&a, cx).await;
    run.until(5_000, cx, |_, _| super::notes::index().is_some_and(|i| i.ready())).await;
    // Focus the page, then ⌘D.
    run.with_browser(cx, |pane, window, cx| {
        let focus = pane.page_focus_for_test();
        window.focus(&focus, cx);
    });
    run.frames(50, cx).await;
    run.key(2, "d", mac::CMD);
    let opened = run.until(5_000, cx, |run, cx| run.read(cx, |ws, cx| ws.recent_browser().is_some_and(|b| b.read(cx).star_editor_for_test().1))).await;
    let note = root.join("Web bookmarks/Page A.md");
    let text = std::fs::read_to_string(&note).unwrap_or_default();
    check.ok(
        "⌘D makes a note for the page in the bookmarks folder and opens the editor",
        opened && text.starts_with(&format!("---\nurl: \"{a}\"\ndate: ")) && text.contains("related:"),
        format!("{opened} {text:?}"),
    );
    let star_shown = run.until(3_000, cx, starred).await;
    check.ok("the star shows the page bookmarked", star_shown, "not starred");
    run.frames(200, cx).await;
    run.shot("star");
    // Rename in the editor: a move through the vault's file operations.
    let editor = run.read(cx, |ws, cx| ws.recent_browser().map(|b| b.read(cx).star_editor_for_test().0));
    if let Some(editor) = &editor {
        let _ = run.window.update(cx, |_, window, cx| {
            editor.update(cx, |editor, cx| {
                editor.set_name_for_test("Renamed A", window, cx);
                editor.done(cx);
            })
        });
    }
    let renamed = root.join("Web bookmarks/Renamed A.md");
    let moved = run.until(5_000, cx, |_, _| renamed.exists() && !note.exists()).await;
    let closed = run.read(cx, |ws, cx| ws.recent_browser().is_some_and(|b| !b.read(cx).star_editor_for_test().1));
    check.ok("Done renames the note (a vault move) and closes", moved && closed && starred(run, cx), format!("moved {moved} closed {closed}"));
    // The star again: the editor for that note, no second note.
    run.with_browser(cx, |pane, window, cx| pane.star(window, cx));
    let opened = run.until(3_000, cx, |run, cx| run.read(cx, |ws, cx| ws.recent_browser().is_some_and(|b| b.read(cx).star_editor_for_test().1))).await;
    let shown = editor.as_ref().and_then(|e| cx.update(|cx| e.read(cx).bookmark().map(|b| b.path.clone())));
    let notes_for_a = super::notes::index().map(|i| i.notes_for(&a).len()).unwrap_or(0);
    check.ok("the star on a bookmarked page opens its note", opened && notes_for_a == 1 && shown.as_deref() == Some("Web bookmarks/Renamed A.md"), format!("{opened} {shown:?} {notes_for_a}"));
    if let Some(editor) = &editor {
        cx.update(|cx| editor.update(cx, |editor, cx| editor.done(cx)));
    }
    // Renamed in Finder: the star stays (the vault's walk reports it).
    let finder = root.join("Web bookmarks/Renamed in Finder.md");
    let _ = std::fs::rename(&renamed, &finder);
    let followed = run.until(6_000, cx, |_, _| super::notes::index().is_some_and(|i| i.notes_for(&a).first().is_some_and(|n| n.title == "Renamed in Finder"))).await;
    check.ok("a note renamed outside the app keeps the star", followed && starred(run, cx), format!("{followed}"));
    // Deleted outside the app: the star goes.
    let _ = std::fs::remove_file(&finder);
    let gone = run.until(6_000, cx, |run, cx| !starred(run, cx)).await;
    check.ok("deleting the note un-stars the page", gone, "still starred");
    // Starred again, then Move to Trash from the editor.
    run.with_browser(cx, |pane, window, cx| pane.star(window, cx));
    run.until(5_000, cx, starred).await;
    if let Some(editor) = &editor {
        cx.update(|cx| editor.update(cx, |editor, cx| editor.remove_for_test(cx)));
    }
    let trashed = run.until(5_000, cx, |run, cx| !starred(run, cx) && !note.exists()).await;
    let in_trash = std::fs::read_dir(std::env::temp_dir().join(format!("notolibra-explorer-test-{}", std::process::id())).join("trash")).map(|d| d.count()).unwrap_or(0);
    check.ok("Move to Trash un-stars the page (into the run's scratch Trash)", trashed && in_trash == 1, format!("{trashed} {in_trash}"));
    let undo = crate::explorer::operations(&root).lock().map(|ops| ops.history().0).unwrap_or_default();
    check.ok("the trash is undoable from Files", undo.is_some(), format!("{undo:?}"));
}

async fn history_view(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let (a, b) = (page_url("a.html"), page_url("b.html"));
    // ⇧⌘H, from the workspace.
    run.act(cx, |_, window, cx| window.dispatch_action(Box::new(super::ShowHistory), cx));
    let view = match run.until(3_000, cx, |run, cx| run.tool(cx, "history").is_some()).await {
        true => match run.tool(cx, "history") {
            Some(ToolView::History(view)) => Some(view),
            _ => None,
        },
        false => None,
    };
    check.ok("⇧⌘H opens History", view.is_some(), "no History pane");
    let Some(view) = view else { return };
    let ready = |cx: &mut AsyncApp| cx.update(|cx| !view.read(cx).loading_for_test());
    run.until(3_000, cx, |_, cx| ready(cx)).await;
    let urls = cx.update(|cx| view.read(cx).urls_for_test());
    check.ok("History lists the visited pages, newest first", urls.first() == Some(&a) && urls.contains(&b) && urls.len() >= 4, format!("{urls:?}"));
    run.frames(200, cx).await;
    run.shot("history");
    let _ = run.window.update(cx, |_, window, cx| view.update(cx, |view, cx| view.search_for_test("b.html", window, cx)));
    run.until(3_000, cx, |_, cx| cx.update(|cx| view.read(cx).urls_for_test() == [page_url("b.html")])).await;
    let urls = cx.update(|cx| view.read(cx).urls_for_test());
    check.ok("searching History filters it", urls == [b.clone()], format!("{urls:?}"));
    // Delete the entry.
    let deleted = b.clone();
    super::submit(move |store| {
        let _ = store.delete_place(&deleted);
    });
    super::flush();
    run.until(3_000, cx, |_, cx| cx.update(|cx| view.read(cx).urls_for_test().is_empty())).await;
    let urls = cx.update(|cx| view.read(cx).urls_for_test());
    check.ok("a deleted entry leaves History", urls.is_empty() && super::store().place(&b).ok().flatten().is_none(), format!("{urls:?}"));
    let _ = run.window.update(cx, |_, window, cx| view.update(cx, |view, cx| view.search_for_test("", window, cx)));
    run.until(3_000, cx, |_, cx| cx.update(|cx| view.read(cx).urls_for_test().len() >= 3)).await;
    // A click opens the page (here a page that isn't showing) in a new tab,
    // leaving the page that was showing.
    let c = page_url("c.html");
    let tabs = |run: &Run, cx: &mut AsyncApp| run.read(cx, |ws, _| ws.browser_tabs_for_test());
    let before = tabs(run, cx);
    cx.update(|cx| view.update(cx, |view, cx| view.open_for_test(&c, cx)));
    let opened = run.loaded(&c, cx).await;
    let after = tabs(run, cx);
    check.ok("a click in History opens the page in a new tab", opened && after == before + 1, format!("{:?}; {before} tabs, then {after}", run.page(cx)));
    // Clear everything.
    super::submit(|store| {
        let _ = store.clear_history();
    });
    super::flush();
    run.until(3_000, cx, |_, cx| cx.update(|cx| view.read(cx).urls_for_test().is_empty())).await;
    let urls = cx.update(|cx| view.read(cx).urls_for_test());
    check.ok("clearing history empties it", urls.is_empty() && super::store().history_count().unwrap_or(-1) == 0, format!("{urls:?}"));
}

/// Every file in a folder with its bytes.
fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            out.extend(snapshot(&entry.path()));
        } else if let Ok(bytes) = std::fs::read(entry.path()) {
            out.push((entry.path(), bytes));
        }
    }
    out.sort();
    out
}

async fn import_once(run: &Run, cx: &mut AsyncApp) -> Option<(Entity<super::import_dialog::ImportDialog>, browser_data::import::ImportReport)> {
    run.act(cx, |_, window, cx| window.dispatch_action(Box::new(super::ImportBrowserData), cx));
    run.until(3_000, cx, |_, _| super::import_dialog::current().is_some()).await;
    let dialog = super::import_dialog::current()?;
    run.until(10_000, cx, |_, cx| cx.update(|cx| dialog.read(cx).probes().is_some() && !dialog.read(cx).spaces_for_test().is_empty())).await;
    // The spaces imported the first time.
    cx.update(|cx| dialog.update(cx, |dialog, _| dialog.choose_spaces_for_test(&["Work", "Personal"])));
    cx.update(|cx| dialog.update(cx, |dialog, cx| dialog.start(cx)));
    run.until(30_000, cx, |_, cx| cx.update(|cx| matches!(dialog.read(cx).stage, super::import_dialog::Stage::Done(_)))).await;
    let report = cx.update(|cx| match &dialog.read(cx).stage {
        super::import_dialog::Stage::Done(report) => Some(report.clone()),
        _ => None,
    })?;
    Some((dialog, report))
}

fn added(report: &browser_data::import::ImportReport, kind: browser_data::import::DataKind) -> Option<u64> {
    report.kinds.iter().find(|k| k.kind == kind).and_then(|k| k.result.as_ref().ok()).map(|o| o.added)
}

async fn import(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    use browser_data::fixtures;
    use browser_data::import::{DataKind, Probe};
    let source = std::env::var_os("NOTOLIBRA_IMPORT_HOME").map(PathBuf::from).unwrap_or_default();
    let before = snapshot(&source);
    run.act(cx, |_, window, cx| window.dispatch_action(Box::new(super::ImportBrowserData), cx));
    run.until(3_000, cx, |_, _| super::import_dialog::current().is_some()).await;
    let Some(dialog) = super::import_dialog::current() else {
        check.ok("the import dialog opens", false, "no dialog");
        return;
    };
    run.until(10_000, cx, |_, cx| cx.update(|cx| dialog.read(cx).probes().is_some())).await;
    let (profiles, probes) = cx.update(|cx| {
        let dialog = dialog.read(cx);
        (dialog.profiles().iter().map(|p| p.label()).collect::<Vec<_>>(), dialog.probes().map(|p| p.to_vec()).unwrap_or_default())
    });
    check.ok("the dialog lists the synthetic Zen profile", profiles == ["Zen — Default (release)"], format!("{profiles:?}"));
    check.ok(
        "it probes what the profile has",
        probes
            == [
                (DataKind::Bookmarks, Probe::Available { detail: Some("5 bookmarks".into()) }),
                (DataKind::History, Probe::Available { detail: Some("8 pages".into()) }),
                (DataKind::OpenTabs, Probe::Available { detail: None }),
                (DataKind::Cookies, Probe::Unavailable("No cookies".into())),
                (DataKind::SiteStorage, Probe::Unavailable("No site data".into())),
            ],
        format!("{probes:?}"),
    );
    // Zen's spaces, each to become a workspace, with emoji and tab counts.
    run.until(5_000, cx, |_, cx| cx.update(|cx| !dialog.read(cx).spaces_for_test().is_empty())).await;
    let spaces = cx.update(|cx| dialog.read(cx).spaces_for_test());
    check.ok(
        "the dialog lists Zen's spaces with their tab counts, every one chosen",
        spaces == [("Work".to_owned(), 3, true), ("Personal".to_owned(), 2, true), ("Archive".to_owned(), 1, true)],
        format!("{spaces:?}"),
    );
    // Two of the three.
    cx.update(|cx| dialog.update(cx, |dialog, cx| {
        dialog.choose_spaces_for_test(&["Work", "Personal"]);
        cx.notify();
    }));
    run.frames(200, cx).await;
    run.shot("import-choose");
    let workspaces_before = run.read(cx, |ws, _| ws.workspaces().list.len());
    cx.update(|cx| dialog.update(cx, |dialog, cx| dialog.start(cx)));
    run.until(30_000, cx, |_, cx| cx.update(|cx| matches!(dialog.read(cx).stage, super::import_dialog::Stage::Done(_)))).await;
    let report = cx.update(|cx| match &dialog.read(cx).stage {
        super::import_dialog::Stage::Done(report) => Some(report.clone()),
        _ => None,
    });
    let Some(report) = report else {
        check.ok("the import finishes", false, "still running");
        return;
    };
    check.ok(
        "the import brings bookmarks, history and tabs",
        added(&report, DataKind::Bookmarks) == Some(fixtures::IMPORTED_BOOKMARKS) && added(&report, DataKind::History) == Some(fixtures::IMPORTED_VISITS) && added(&report, DataKind::OpenTabs) == Some(fixtures::SESSION_TABS as u64),
        report.summary().join("; "),
    );
    check.ok("the source profile is unchanged", snapshot(&source) == before, "files changed");
    let root = vault(run, cx);
    let written: Vec<bool> = ["Web bookmarks/Rust.md", "Web bookmarks/Reading/std docs.md", "Web bookmarks/Reading/Tagged page.md", "Web bookmarks/Bookmarks menu/Zen Browser.md", "Web bookmarks/An article.md"]
        .iter()
        .map(|path| root.join(path).is_file())
        .collect();
    check.ok("bookmarks arrive as notes in the scratch vault's bookmarks folder", written.iter().all(|w| *w), format!("{written:?}"));
    // The chosen spaces became workspaces, beside the shown one.
    run.until(3_000, cx, |_, cx| cx.update(|cx| dialog.read(cx).workspaces.is_some())).await;
    let made = cx.update(|cx| dialog.read(cx).workspaces.clone()).unwrap_or_default();
    check.ok(
        "the chosen spaces become workspaces with their names and emoji",
        made.created == [("💼".to_owned(), "Work".to_owned(), 4), ("🏠".to_owned(), "Personal".to_owned(), 2)] && made.updated.is_empty(),
        format!("{made:?}"),
    );
    let (list, active) = run.read(cx, |ws, _| (ws.workspaces().list.iter().map(|e| (e.icon.clone(), e.name.clone())).collect::<Vec<_>>(), ws.workspaces().active.clone()));
    check.ok(
        "the list gains Work and Personal, not Archive, and the shown workspace stays",
        list.len() == workspaces_before + 2 && list.iter().any(|(i, n)| i == "💼" && n == "Work") && !list.iter().any(|(_, n)| n == "Archive") && active == "default",
        format!("{list:?} active {active}"),
    );
    let work = run.read(cx, |ws, _| ws.workspaces().list.iter().find(|e| e.name == "Work").map(|e| e.id.clone())).unwrap_or_default();
    let tabs: Vec<(String, String, bool, bool)> = run.read(cx, |ws, _| {
        ws.hidden_tabs_for_check(&work).into_iter().filter(|(_, kind, ..)| kind == "browser").map(|(_, _, title, kept, built)| (title, String::new(), kept, built)).collect()
    });
    let titles: Vec<&str> = tabs.iter().map(|(t, ..)| t.as_str()).collect();
    check.ok(
        "Work's tabs: the essential and the pinned tab first and kept, then the rest, none loaded",
        titles == ["Mail", "Calendar", "Rust Programming Language", "std - Rust"] && tabs[0].2 && tabs[1].2 && !tabs[3].2 && tabs.iter().all(|t| !t.3),
        format!("{tabs:?}"),
    );
    let selected = run.read(cx, |ws, _| ws.hidden_active_tab_for_check(&work));
    check.ok("the tab that was selected in Zen is Work's active tab", selected.as_deref() == Some("std - Rust"), format!("{selected:?}"));
    run.frames(200, cx).await;
    run.shot("import-report");
    // Again (the same two spaces): nothing new, no workspace or tab twice.
    let _ = run.window.update(cx, |_, window, cx| dialog.update(cx, |dialog, cx| dialog.close(window, cx)));
    run.frames(20, cx).await;
    let again = import_once(run, cx).await;
    let nothing = again.as_ref().is_some_and(|(_, report)| [DataKind::Bookmarks, DataKind::History, DataKind::OpenTabs].iter().all(|kind| added(report, *kind) == Some(0)));
    check.ok("importing again adds nothing", nothing, again.as_ref().map(|(_, r)| r.summary().join("; ")).unwrap_or_default());
    if let Some((dialog, _)) = &again {
        run.until(3_000, cx, |_, cx| cx.update(|cx| dialog.read(cx).workspaces.is_some())).await;
        let made = cx.update(|cx| dialog.read(cx).workspaces.clone()).unwrap_or_default();
        let count = run.read(cx, |ws, _| ws.workspaces().list.len());
        let work_tabs = run.read(cx, |ws, _| ws.hidden_tabs_for_check(&work).len());
        check.ok(
            "re-importing makes no workspace or tab twice",
            made.created.is_empty() && made.updated.is_empty() && made.skipped == 6 && count == workspaces_before + 2 && work_tabs == tabs.len() + 1,
            format!("{made:?}, {count} workspaces, Work has {work_tabs} panes"),
        );
    }
    if super::import_dialog::current().is_some() {
        let _ = run.window.update(cx, |_, window, cx| window.close_dialog(cx));
    }
    // A bookmark note deleted here stays deleted.
    let _ = std::fs::remove_file(root.join("Web bookmarks/Rust.md"));
    run.until(6_000, cx, |_, _| super::notes::index().is_some_and(|i| !i.is_bookmarked("https://www.rust-lang.org/"))).await;
    let third = import_once(run, cx).await;
    let stayed = !root.join("Web bookmarks/Rust.md").exists() && third.as_ref().is_some_and(|(_, report)| added(report, DataKind::Bookmarks) == Some(0));
    check.ok("a deleted bookmark note isn't brought back by a re-import", stayed, third.map(|(_, r)| r.summary().join("; ")).unwrap_or_default());
    if super::import_dialog::current().is_some() {
        let _ = run.window.update(cx, |_, window, cx| window.close_dialog(cx));
    }
    run.frames(200, cx).await;
}

/// The Bookmarks Browser applet: every bookmark newest first, 50 to a page.
/// Sixty older notes (2020) join the run's own, so there are two pages.
async fn bookmarks_browser(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    use super::bookmarks_browser::PAGE;
    let root = vault(run, cx);
    let _ = std::fs::create_dir_all(root.join("Web bookmarks/Paged"));
    let start = chrono::NaiveDate::from_ymd_opt(2020, 1, 1).unwrap_or_default();
    let paths: Vec<String> = (1..=60)
        .map(|i| {
            let path = format!("Web bookmarks/Paged/Paged {i:02}.md");
            let date = (start + chrono::Days::new(i)).format("%Y-%m-%d");
            let _ = std::fs::write(root.join(&path), format!("---\nurl: \"https://paged-{i}.example/\"\ndate: \"{date}\"\n---\n"));
            path
        })
        .collect();
    super::notes::touched(&paths);
    let total = run.until(5_000, cx, |_, _| super::notes::index().is_some_and(|i| i.all().len() >= 60)).await;
    let total = if total { super::notes::index().map_or(0, |i| i.all().len()) } else { 0 };
    let opened = run.act(cx, |ws, window, cx| ws.open_tool("bookmarks-browser", serde_json::Map::new(), None, window, cx)).flatten().is_some();
    let Some(ToolView::BookmarksBrowser(view)) = run.tool(cx, "bookmarks-browser") else {
        check.ok("Applets → Bookmarks Browser opens", false, format!("opened {opened}"));
        return;
    };
    run.until(5_000, cx, |_, cx| cx.update(|cx| !view.read(cx).loading_for_test())).await;
    run.frames(200, cx).await;
    run.shot("bookmarks-browser");
    let (page, pages, first) = cx.update(|cx| view.read(cx).page_for_test());
    // Newest first: the run's own (October 2026) before 2020's, those newest first.
    let newest_first = first.first().is_some_and(|t| !t.starts_with("Paged")) && first.iter().filter(|t| t.starts_with("Paged")).take(2).eq(["Paged 60", "Paged 59"].iter());
    check.ok("Bookmarks Browser lists every bookmark newest first, 50 to a page", page == 0 && pages == total.div_ceil(PAGE) && first.len() == PAGE && newest_first, format!("{total} notes; page {page} of {pages}: {first:?}"));
    cx.update(|cx| view.update(cx, |view, cx| view.turn_for_test(true, cx)));
    let (page, _, second) = cx.update(|cx| view.read(cx).page_for_test());
    run.frames(200, cx).await;
    run.shot("bookmarks-browser-older");
    check.ok("Older shows the next page, the oldest last", page == 1 && second.len() == total - PAGE && second.last().map(String::as_str) == Some("Paged 01"), format!("page {page}: {second:?}"));
    cx.update(|cx| view.update(cx, |view, cx| view.turn_for_test(false, cx)));
    let (page, _, again) = cx.update(|cx| view.read(cx).page_for_test());
    check.ok("Newer goes back", page == 0 && again == first, format!("page {page}"));
    let local = page_url("a.html");
    cx.update(|cx| view.update(cx, |view, cx| view.open_for_test("Local page", cx)));
    let loaded = run.loaded(&local, cx).await;
    check.ok("a click opens the bookmark's page", loaded, format!("{:?}", run.page(cx)));
    let _ = std::fs::remove_dir_all(root.join("Web bookmarks/Paged"));
    super::notes::touched(&paths);
}

async fn bookmarks_view(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let a = page_url("a.html");
    let made = super::notes::create(&a, "Local page");
    check.ok("a bookmark note for a local page", made.is_ok(), format!("{made:?}"));
    run.act(cx, |_, window, cx| window.dispatch_action(Box::new(super::ShowBookmarks), cx));
    run.until(3_000, cx, |run, cx| run.tool(cx, "web-bookmarks").is_some()).await;
    let Some(ToolView::WebBookmarks(view)) = run.tool(cx, "web-bookmarks") else {
        check.ok("⇧⌘O opens Web bookmarks", false, "no pane");
        return;
    };
    let expected: Vec<(bool, String)> = [
        (false, "Web bookmarks"),
        (true, "An article"),
        (true, "Local page"),
        (false, "Web bookmarks › Bookmarks menu"),
        (true, "Zen Browser"),
        (false, "Web bookmarks › Reading"),
        (true, "std docs"),
        (true, "Tagged page"),
    ]
    .iter()
    .map(|(n, t)| (*n, t.to_string()))
    .collect();
    run.until(3_000, cx, |_, cx| cx.update(|cx| !view.read(cx).loading_for_test() && view.read(cx).rows_for_test() == expected)).await;
    let rows = cx.update(|cx| view.read(cx).rows_for_test());
    check.ok("⇧⌘O lists the bookmark notes by folder", rows == expected, format!("{rows:?}"));
    run.frames(200, cx).await;
    run.shot("bookmarks");
    cx.update(|cx| view.update(cx, |view, cx| view.toggle_for_test("Web bookmarks/Reading", cx)));
    run.until(3_000, cx, |_, cx| cx.update(|cx| view.read(cx).rows_for_test().len() == expected.len() - 2)).await;
    let rows = cx.update(|cx| view.read(cx).rows_for_test());
    check.ok("a folder folds", rows.len() == expected.len() - 2, format!("{rows:?}"));
    // Open the local bookmark: a bookmark visit.
    cx.update(|cx| view.update(cx, |view, cx| view.open_for_test("Local page", cx)));
    run.loaded(&a, cx).await;
    let last = transitions(&a).last().copied();
    check.ok("a bookmark opened from the pane is a bookmark visit", last == Some(Transition::Bookmark), format!("{:?}", transitions(&a)));
}
