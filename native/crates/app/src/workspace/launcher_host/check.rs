//! The launcher and note creation's off-screen check
//! (`NOTOLIBRA_CAPTURE=<dir/name.png> NOTOLIBRA_LAUNCHER_TEST=1`), through
//! real key events in a hidden window, in a scratch vault under the
//! temporary folder ([`scratch_vault`]) with its layout in the run's
//! profile. Nothing real is opened or written.
//!
//! It opens the launcher with ⌘T and checks that no file appeared and that
//! it drew in the same frame; searches by typing, clears with Escape,
//! filters by category; walks the grid with the arrows (Up from the first
//! row returns to the search field); launches New note with Enter and
//! checks the unique note's name, folder, properties, template expansion,
//! caret and that it took the launcher's tab; creates and then reopens
//! today's daily note; makes a note with ⌘N; makes a named note from a
//! template through ⇧⌘N's dialog; opens Files and a web page in place of
//! launchers; disables daily notes; and takes pictures (wide, search,
//! empty, Notes, keyboard focus, each theme, narrow, a split, daily
//! disabled, the dialog) to compare with
//! `archive/electron/scripts/native-editor/capture-electron-launcher.mjs`'s. Each check logs
//! `launcher: PASS` or `launcher: FAIL`, then a summary and the timings.

use super::super::{PaneContent, PaneWorkspace};
use crate::capture::mac;
use crate::launcher;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const UNIQUE: &str = "---<%*\n// Title prompt from Templater\nlet title = tp.file.title\nif (title.startsWith(\"Untitled\")) {\n    title = await tp.system.prompt(\"Title\") ?? \"Untitled\";\n    await tp.file.rename(`${title}`);\n} %>\ndate: \"<% tp.file.creation_date(\"YYYY-MM-DD\") %>\"\ntags: [unique-note]\n---\n# <% tp.date.now(\"dddd, MMMM D\", 0, tp.file.title, \"YYYY-MM-DD\") %>\n<% tp.file.cursor(1) %>";
const DAILY: &str = "# {{date:dddd, MMMM D}}\n\n## Journal\n";
const MEETING: &str = "---\ntags: [meeting]\n---\n# {{title}}\n\nAttendees: <% tp.file.cursor(1) %>";
const SETTINGS: &str = "---\nuniqueFolder: Inbox/Zettels\nuniqueTemplate: Templates/Unique.md\nperiodicNotes:\n  daily:\n    enabled: true\n    folder: Journal\n    format: YYYY-MM-DD\n    template: Templates/Daily.md\n  weekly:\n    enabled: false\n    folder: Journal/Weekly\n    format: gggg-[W]ww\n    template: \"\"\n  monthly:\n    enabled: false\n    folder: Journal/Monthly\n    format: YYYY-MM\n    template: \"\"\n  quarterly:\n    enabled: false\n    folder: Journal/Quarterly\n    format: YYYY-[Q]Q\n    template: \"\"\n  yearly:\n    enabled: false\n    folder: Journal/Yearly\n    format: YYYY\n    template: \"\"\n---\n\n# Workspace settings\n";

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-launcher-test-{}", std::process::id()))
}

/// A fresh scratch vault: a note, the templates and creation settings.
pub fn scratch_vault() -> PathBuf {
    let vault = scratch_dir().join("Notes");
    let _ = std::fs::remove_dir_all(&vault);
    for (file, text) in [
        ("Welcome.md", "# Welcome\n\nA note.\n"),
        ("Templates/Unique.md", UNIQUE),
        ("Templates/Daily.md", DAILY),
        ("Templates/Meeting.md", MEETING),
        ("Insert target.md", "---\ntype: note\ntags: [old]\n---\nExisting body\n"),
        (".second-brain/settings.md", SETTINGS),
    ] {
        let path = vault.join(file);
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        let _ = std::fs::write(path, text);
    }
    vault
}

/// Every file in the vault, for "nothing was written" checks.
/// The launcher popup, for `launcher_read` and `launcher_act`.
const POPUP: &str = "popup";

fn files(vault: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![vault.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push(path.strip_prefix(vault).unwrap().to_string_lossy().into_owned());
            }
        }
    }
    out.sort();
    out
}

struct Check {
    passed: usize,
    failed: Vec<String>,
}

impl Check {
    fn ok(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        if ok {
            self.passed += 1;
            log::info!("launcher: PASS {name}");
        } else {
            log::error!("launcher: FAIL {name}: {detail}");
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

    /// Draws frames for `ms`, so motion settles and tasks finish.
    async fn frames(&self, ms: u64, cx: &mut AsyncApp) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            let _ = cx.update(|cx| self.workspace.update(cx, |_, cx| cx.notify()));
            self.draw();
            self.wait(8, cx).await;
        }
    }

    fn shot(&self, name: &str) {
        self.draw();
        let file = self.dir.join(format!("{}-{name}.png", self.stem));
        match mac::save_window_png(self.ns(), &file) {
            Ok(()) => log::info!("launcher: saved {}", file.display()),
            Err(error) => log::error!("launcher: cannot save {}: {error:#}", file.display()),
        }
    }

    fn read<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&PaneWorkspace, &App) -> R) -> R {
        cx.update(|cx| f(self.workspace.read(cx), cx))
    }

    fn act(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut PaneWorkspace, &mut Window, &mut Context<PaneWorkspace>)) {
        let workspace = self.workspace.clone();
        let _ = self.window.update(cx, |_, window, cx| workspace.update(cx, |ws, cx| f(ws, window, cx)));
    }

    fn key(&self, code: u16, text: &str, modifiers: usize) {
        mac::post_key_with(self.ns(), code, text, modifiers);
        self.draw();
    }

    fn type_text(&self, text: &str) {
        for ch in text.chars() {
            let code: u16 = match ch {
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

    fn active(&self, cx: &mut AsyncApp) -> (String, String) {
        self.read(cx, |ws, _| {
            let id = ws.active_pane().unwrap_or_default();
            let kind = ws.pane(&id).map(|p| p.kind.clone()).unwrap_or_default();
            (id, kind)
        })
    }

    fn launcher_read<R>(&self, cx: &mut AsyncApp, id: &str, f: impl FnOnce(&launcher::LauncherPane, &Window, &App) -> R) -> Option<R> {
        let workspace = self.workspace.clone();
        let id = id.to_owned();
        self.window
            .update(cx, |_, window, cx| {
                let launcher = if id == POPUP { super::super::launcher_popup::current(cx)? } else { workspace.read(cx).launcher(&id)? };
                Some(f(launcher.read(cx), window, cx))
            })
            .ok()
            .flatten()
    }

    fn launcher_act(
        &self,
        cx: &mut AsyncApp,
        id: &str,
        f: impl FnOnce(&mut launcher::LauncherPane, &mut Window, &mut Context<launcher::LauncherPane>),
    ) {
        let workspace = self.workspace.clone();
        let id = id.to_owned();
        let _ = self.window.update(cx, |_, window, cx| {
            let launcher = if id == POPUP { super::super::launcher_popup::current(cx) } else { workspace.read(cx).launcher(&id) };
            if let Some(launcher) = launcher {
                launcher.update(cx, |launcher, cx| f(launcher, window, cx));
            }
        });
    }

    /// ⌘T: opens the launcher popup ([`POPUP`] names it), and how long
    /// until its frame was drawn.
    fn new_tab(&self, _: &mut AsyncApp) -> (String, Duration) {
        let started = Instant::now();
        self.key(17, "t", mac::CMD);
        let took = started.elapsed();
        (POPUP.to_owned(), took)
    }

    /// Whether the launcher popup is open.
    fn popup_open(&self, cx: &mut AsyncApp) -> bool {
        let dialog = self.window.update(cx, |_, window, cx| gpui_kit::component::WindowExt::has_active_dialog(window, cx)).unwrap_or(false);
        dialog && cx.update(|cx| super::super::launcher_popup::current(cx).is_some())
    }

    fn close_popup(&self, cx: &mut AsyncApp) {
        let _ = self.window.update(cx, |_, window, cx| gpui_kit::component::WindowExt::close_dialog(window, cx));
    }

    /// A launcher tab in the active group (what fills an emptied group).
    fn launcher_tab(&self, cx: &mut AsyncApp) -> String {
        let workspace = self.workspace.clone();
        self.window
            .update(cx, |_, window, cx| workspace.update(cx, |ws, cx| ws.open_launcher_tab(None, window, cx)))
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    fn group_of(&self, cx: &mut AsyncApp, pane: &str) -> Option<String> {
        self.read(cx, |ws, _| ws.layout.group_of(pane).map(|g| g.id.clone()))
    }

    /// Waits until the active pane is a note (a creation finished).
    async fn until_note(&self, cx: &mut AsyncApp) -> bool {
        for _ in 0..200 {
            self.draw();
            self.wait(10, cx).await;
            if !cx.update(|cx| launcher::busy(cx)) && self.active(cx).1 == "note" {
                return true;
            }
        }
        false
    }

    fn note_state(&self, cx: &mut AsyncApp, id: &str) -> Option<(String, usize, usize)> {
        self.read(cx, |ws, cx| match ws.contents.get(id) {
            Some(PaneContent::Note(note)) => {
                let note = note.read(cx);
                let editor = note.editor();
                let editor = editor.read(cx);
                let path = note.open_path()?.strip_prefix(&ws.vault).ok()?.to_string_lossy().into_owned();
                Some((path, editor.selection_for_test().1 as usize, editor.text().len()))
            }
            _ => None,
        })
    }
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(ns) = window.update(cx, |_, window, _| mac::ns_window(window).map(|p| p as usize)).ok().flatten() else {
        log::error!("launcher: no window");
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
    // 1100 points wide with Files and no page: the documents get Electron's
    // 816 (1400 less its 300px right sidebar), for comparable pictures.
    mac::set_content_size(run.ns(), 1100., 900.);
    let vault = run.read(cx, |ws, _| ws.vault.clone());
    run.frames(800, cx).await;
    let pages: Vec<String> =
        run.read(cx, |ws, _| ws.ordered_panes().into_iter().filter(|id| ws.pane(id).is_some_and(|p| p.kind == "browser")).collect());
    for page in pages {
        run.act(cx, |ws, window, cx| ws.close(&page, window, cx));
    }
    run.frames(400, cx).await;
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();

    // A new tab opens the launcher in the same frame and writes nothing.
    let note =
        run.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.pane(id).is_some_and(|p| p.kind == "note"))).unwrap_or_default();
    run.act(cx, |ws, window, cx| ws.activate(&note, true, window, cx));
    run.frames(100, cx).await;
    let before = files(&vault);
    let group_before = run.read(cx, |ws, _| ws.active_group());
    let _ = cx.update(launcher::recent::clear_for_test);
    launcher::perf::ENABLED.store(true, std::sync::atomic::Ordering::Relaxed);
    let panes_before = run.read(cx, |ws, _| ws.layout.panels.len());
    let (tab, opened) = run.new_tab(cx);
    let renders = launcher::perf::RENDERS.lock().unwrap().len();
    let open = run.popup_open(cx);
    let panes = run.read(cx, |ws, _| ws.layout.panels.len());
    check.ok(
        "⌘T opens the launcher popup and adds no tab",
        open && panes == panes_before && run.read(cx, |ws, _| ws.active_group()) == group_before,
        format!("open {open}, {panes_before} → {panes} panes"),
    );
    check.ok(
        "the launcher draws in the frame that opens it",
        renders >= 1 && opened < Duration::from_millis(50),
        format!("{renders} renders, {:.1} ms", opened.as_secs_f64() * 1000.),
    );
    log::info!("launcher: ⌘T to drawn frame {:.2} ms", opened.as_secs_f64() * 1000.);
    check.ok("a new tab creates no file", files(&vault) == before, format!("{:?}", files(&vault)));
    let focused = run.launcher_read(cx, &tab, |l, w, cx| l.focused(w, cx)).flatten();
    check.ok("the search field takes focus", focused.as_deref() == Some("search"), format!("{focused:?}"));
    let note_still = run.read(cx, |ws, _| ws.active_pane()) == Some(note.clone());
    check.ok("the tab underneath stays active", note_still, "changed");
    run.frames(300, cx).await;
    run.shot("launcher");
    let all = run.launcher_read(cx, &tab, |l, _, cx| l.shown(cx)).unwrap_or_default();
    let mut listed: Vec<&str> = launcher::applets::APPLETS.iter().map(|applet| applet.name).collect();
    listed.sort_by_key(|name| name.to_lowercase());
    let recents = run.launcher_read(cx, &tab, |l, _, cx| l.recent_row(cx)).unwrap_or_default();
    check.ok(
        "it lists every applet by name, with no recents row before any is used",
        all == listed && recents.is_empty(),
        format!("{all:?}, recents {recents:?}"),
    );

    // Search, Escape, the empty state and categories.
    let started = Instant::now();
    run.type_text("dai");
    let typed = started.elapsed();
    let shown = run.launcher_read(cx, &tab, |l, _, cx| l.shown(cx)).unwrap_or_default();
    // Pomodoro's description ends "logged to your daily note"; Calendar's is
    // "Browse daily and periodic notes".
    check.ok("typing filters at once", shown == ["Daily note", "Pomodoro", "Calendar"], format!("{shown:?}"));
    log::info!("launcher: three keystrokes filtered and drawn in {:.2} ms", typed.as_secs_f64() * 1000.);
    run.frames(150, cx).await;
    run.shot("search");
    run.key(53, "\u{1b}", 0);
    let query = run.launcher_read(cx, &tab, |l, _, cx| l.query_text(cx)).unwrap_or_default();
    check.ok("Escape clears the search", query.is_empty(), &query);
    run.type_text("nothing matches this");
    run.frames(150, cx).await;
    let shown = run.launcher_read(cx, &tab, |l, _, cx| l.shown(cx)).unwrap_or_default();
    check.ok("no match shows the empty state", shown.is_empty(), format!("{shown:?}"));
    run.shot("empty");
    run.key(53, "\u{1b}", 0);
    run.launcher_act(cx, &tab, |l, _, cx| l.set_category(launcher::applets::Category::Notes, cx));
    run.frames(100, cx).await;
    let shown = run.launcher_read(cx, &tab, |l, _, cx| l.shown(cx)).unwrap_or_default();
    check.ok(
        "the Notes category filters",
        shown == ["Artboard", "Daily note", "Drawing", "New note", "Recent notes"],
        format!("{shown:?}"),
    );
    run.shot("notes");
    run.launcher_act(cx, &tab, |l, _, cx| l.set_category(launcher::applets::Category::All, cx));

    // rofi's keys: typing stays in the field, the arrows move the chosen
    // tile, Tab changes the category.
    run.launcher_act(cx, &tab, |l, window, cx| l.focus_search(window, cx));
    run.frames(50, cx).await;
    let chosen = |run: &Run, cx: &mut AsyncApp| run.launcher_read(cx, &tab, |l, _, cx| l.selected_name(cx)).flatten().unwrap_or_default();
    let first = chosen(&run, cx);
    run.key(124, "\u{F703}", 0);
    let right = chosen(&run, cx);
    run.key(125, "\u{F701}", 0);
    let down = chosen(&run, cx);
    run.frames(100, cx).await;
    run.shot("focus");
    run.key(126, "\u{F700}", 0);
    let up = chosen(&run, cx);
    run.key(123, "\u{F702}", 0);
    run.key(123, "\u{F702}", 0);
    let left = chosen(&run, cx);
    let focused = run.launcher_read(cx, &tab, |l, w, cx| l.focused(w, cx)).flatten();
    let columns = (3..=7).find(|c| down == listed.get(1 + c).copied().unwrap_or_default()).unwrap_or(0);
    check.ok("the first applet is chosen", first == listed[0], &first);
    check.ok("Right chooses the next applet", right == listed[1], &right);
    check.ok("Down chooses the one below, Up comes back", columns > 0 && up == listed[1], format!("{down}, {up}"));
    check.ok(
        "Left stops at the first, and the field keeps the keys",
        left == listed[0] && focused.as_deref() == Some("search"),
        format!("{left}, {focused:?}"),
    );
    run.key(48, "\t", 0);
    let category = run.launcher_read(cx, &tab, |l, _, _| l.category());
    run.key(48, "\t", mac::SHIFT);
    let back = run.launcher_read(cx, &tab, |l, _, _| l.category());
    check.ok(
        "Tab and Shift-Tab change the category",
        category == Some(launcher::applets::Category::Notes) && back == Some(launcher::applets::Category::All),
        format!("{category:?} {back:?}"),
    );
    // Escape with nothing typed closes the popup and opens nothing.
    let panes_before = run.read(cx, |ws, _| ws.layout.panels.len());
    run.key(53, "\u{1b}", 0);
    run.frames(100, cx).await;
    let closed = !run.popup_open(cx);
    check.ok(
        "Escape with nothing typed closes the popup",
        closed && run.read(cx, |ws, _| ws.layout.panels.len()) == panes_before,
        format!("closed {closed}"),
    );
    let (tab, _) = run.new_tab(cx);
    run.frames(100, cx).await;

    // Themes.
    for theme in note_model::palette::ThemeId::ALL {
        let _ = cx.update(|cx| crate::appearance::choose_theme(theme, cx));
        run.frames(150, cx).await;
        run.shot(&format!("theme-{}", theme.id()));
    }
    let _ = cx.update(|cx| crate::appearance::choose_theme(note_model::palette::ThemeId::SecondBrain, cx));
    run.frames(300, cx).await;

    // Enter launches the first result: New note, a unique note from the template.
    run.launcher_act(cx, &tab, |l, window, cx| l.focus_search(window, cx));
    run.type_text("new note");
    run.key(36, "\r", 0);
    let created = run.until_note(cx).await;
    let (pane, kind) = run.active(cx);
    let closed = !run.popup_open(cx);
    check.ok(
        "Enter launches New note as a new tab in the group, closing the popup",
        created && closed && kind == "note" && pane != note && run.group_of(cx, &pane) == group_before,
        format!("{pane} {kind}, closed {closed}"),
    );
    let state = run.note_state(cx, &pane);
    let file = state.as_ref().map(|s| s.0.clone()).unwrap_or_default();
    let name_ok = file
        .strip_prefix("Inbox/Zettels/")
        .and_then(|n| n.strip_suffix(".md"))
        .is_some_and(|n| n.len() == 12 && n.bytes().all(|b| b.is_ascii_digit()));
    check.ok("the unique note is named by the format in the unique folder", name_ok, &file);
    let text = std::fs::read_to_string(vault.join(&file)).unwrap_or_default();
    let header = note_model::frontmatter::inspect_frontmatter(&text);
    let props: Vec<(String, note_model::frontmatter::PropertyValue)> =
        header.properties().iter().map(|p| (p.name.clone(), p.value.clone())).collect();
    let expected_link = format!("[[{today}]]");
    use note_model::frontmatter::PropertyValue as V;
    let props_ok = props.iter().any(|(n, v)| n == "date" && *v == V::Text(today.clone()))
        && props.iter().any(|(n, v)| n == "tags" && matches!(v, V::List(items) if items.contains(&"unique-note".to_owned())))
        && props.iter().any(|(n, v)| n == "aliases" && *v == V::List(vec![]))
        && props.iter().any(|(n, v)| n == "related" && matches!(v, V::List(items) if items.contains(&expected_link)));
    check.ok("it has the Unique Note properties", props_ok, &text);
    let heading = format!("# {}", chrono::Local::now().format("%A, %B %-d"));
    check.ok("the template expanded", !text.contains("<%") && text.contains(&heading), &text);
    let caret = state.map(|(_, head, len)| head == len).unwrap_or(false);
    check.ok("the caret is at the template's cursor", caret, "caret not at the end");
    let timing = *super::LAST_CREATION.lock().unwrap();
    if let Some((written, shown)) = timing {
        log::info!(
            "launcher: unique note written in {:.1} ms, editable in {:.1} ms",
            written.as_secs_f64() * 1000.,
            shown.as_secs_f64() * 1000.
        );
    }
    let kept = run.read(cx, |ws, _| ws.pane(&pane).is_some_and(|p| !p.is_preview()));
    check.ok("the new note's tab is kept", kept, "a preview");

    // Daily note, then again: the same file, untouched.
    let (tab, _) = run.new_tab(cx);
    run.launcher_act(cx, &tab, |l, _, cx| l.launch_named("Daily note", cx));
    let created = run.until_note(cx).await;
    let daily = format!("Journal/{today}.md");
    let text = std::fs::read_to_string(vault.join(&daily)).unwrap_or_default();
    let day_heading = format!("# {}", chrono::Local::now().format("%A, %B %-d"));
    check.ok(
        "Daily note creates today's note from its template",
        created && text.starts_with(&day_heading) && text.contains("## Journal"),
        &text,
    );
    let daily_pane = run.active(cx).0;
    check.ok(
        "the daily note opens as a tab in the group",
        run.group_of(cx, &daily_pane) == group_before && !run.popup_open(cx),
        &daily_pane,
    );
    std::fs::write(vault.join(&daily), "My real entry\n").unwrap();
    run.frames(1700, cx).await;
    let (again, _) = run.new_tab(cx);
    run.launcher_act(cx, &again, |l, _, cx| l.launch_named("Daily note", cx));
    run.until_note(cx).await;
    let journal = std::fs::read_dir(vault.join("Journal")).map(|d| d.count()).unwrap_or(0);
    check.ok(
        "the second Daily note reopens it unchanged",
        journal == 1 && std::fs::read_to_string(vault.join(&daily)).unwrap_or_default() == "My real entry\n",
        format!("{journal} files"),
    );

    // The most recently used applets come first, and the order is saved.
    let (recent_tab, _) = run.new_tab(cx);
    let recents = run.launcher_read(cx, &recent_tab, |l, _, cx| l.recent_row(cx)).unwrap_or_default();
    let chosen = run.launcher_read(cx, &recent_tab, |l, _, cx| l.selected_name(cx)).flatten();
    check.ok(
        "the popup's first row is the most recently used, and the last is chosen",
        recents == ["Daily note", "New note"] && chosen == Some("Daily note"),
        format!("{recents:?}, {chosen:?}"),
    );
    run.frames(200, cx).await;
    let saved = crate::vaults::support_dir().map(crate::launcher::recent::read_in).unwrap_or_default();
    check.ok("the order is saved in the support folder", saved == ["daily-note", "new-note"], format!("{saved:?}"));
    run.shot("recent");
    run.close_popup(cx);
    run.frames(100, cx).await;

    // ⌘N from a note: a new kept tab in the note's group.
    let (from, _) = run.active(cx);
    let group = run.read(cx, |ws, _| ws.layout.group_of(&from).map(|g| g.id.clone()));
    let count = files(&vault).len();
    run.key(45, "n", mac::CMD);
    run.until_note(cx).await;
    let (pane, _) = run.active(cx);
    let same_group = run.read(cx, |ws, _| ws.layout.group_of(&pane).map(|g| g.id.clone())) == group;
    check.ok(
        "⌘N creates a unique note in a new tab of the note's group",
        pane != from && same_group && files(&vault).len() == count + 1,
        format!("{pane} {from}"),
    );

    // ⇧⌘N: a named note from a template.
    run.key(45, "n", mac::CMD | mac::SHIFT);
    run.frames(200, cx).await;
    let dialog = launcher::creation_dialog::current();
    check.ok("⇧⌘N opens New note options", dialog.is_some(), "no dialog");
    if let Some(dialog) = dialog {
        let _ = run.window.update(cx, |_, window, cx| {
            dialog.update(cx, |d, cx| {
                d.fill_for_test(vault_ops::creation::CreateKind::Named, "Meeting notes", Some("Templates/Meeting.md"), window, cx)
            })
        });
        for _ in 0..100 {
            run.frames(20, cx).await;
            if cx.update(|cx| dialog.read(cx).ready_for_test()) {
                break;
            }
        }
        let _ = cx.update(|cx| dialog.update(cx, |d, cx| d.open_preview_for_test(cx)));
        run.frames(200, cx).await;
        run.shot("creation-dialog");
        run.key(36, "\r", 0);
        run.until_note(cx).await;
        run.frames(200, cx).await;
        let text = std::fs::read_to_string(vault.join("01 Inbox/Meeting notes.md")).unwrap_or_default();
        check.ok(
            "the dialog creates a named note from the template",
            text.contains("# Meeting notes") && text.contains("Attendees: ") && text.contains("meeting"),
            &text,
        );
        check.ok("the dialog closed", launcher::creation_dialog::current().is_none(), "still open");
    }

    // Insert template (⌥⇧⌘T) at the caret, with the properties merged.
    let target = vault.join("Insert target.md");
    run.act(cx, |ws, window, cx| ws.open_file(&target, true, window, cx));
    run.frames(300, cx).await;
    let (pane, _) = run.active(cx);
    run.act(cx, |ws, window, cx| ws.activate(&pane, true, window, cx));
    run.act(cx, |ws, _, cx| {
        if let Some(PaneContent::Note(note)) = ws.contents.get(&pane) {
            let editor = note.read(cx).editor();
            let end = editor.read(cx).text().len() as u32;
            editor.update(cx, |editor, cx| editor.place_caret_for_test(end, cx));
        }
    });
    run.key(17, "t", mac::CMD | mac::ALT | mac::SHIFT);
    run.frames(200, cx).await;
    let dialog = launcher::creation_dialog::current();
    check.ok("⌥⇧⌘T opens Insert template", dialog.is_some(), "no dialog");
    if let Some(dialog) = dialog {
        let _ = cx.update(|cx| dialog.update(cx, |d, cx| d.choose_template_for_test("Templates/Meeting.md", cx)));
        for _ in 0..100 {
            run.frames(20, cx).await;
            if cx.update(|cx| dialog.read(cx).ready_for_test()) {
                break;
            }
        }
        let _ = cx.update(|cx| dialog.update(cx, |d, cx| d.open_preview_for_test(cx)));
        run.frames(200, cx).await;
        run.shot("insert-template");
        run.key(36, "\r", 0);
        run.frames(1500, cx).await;
        let text = std::fs::read_to_string(&target).unwrap_or_default();
        let merged = text.starts_with("---\ntype: note\ntags: [ old, meeting ]\n---\n");
        check.ok("the template's properties merge, keeping the note's values", merged, &text);
        check.ok("the template's body goes in at the caret", text.ends_with("Existing body\n# Insert target\n\nAttendees: "), &text);
        let caret = run.note_state(cx, &pane).map(|(_, head, len)| head == len).unwrap_or(false);
        check.ok("the caret is at the template's cursor", caret, "caret elsewhere");
        check.ok("Insert template closed", launcher::creation_dialog::current().is_none(), "still open");
    }

    // Files and a web page from the popup: new tabs in the group.
    let panes_before = run.read(cx, |ws, _| ws.layout.panels.len());
    let group = run.read(cx, |ws, _| ws.active_group());
    let (tab, _) = run.new_tab(cx);
    run.launcher_act(cx, &tab, |l, _, cx| l.launch_named("Files", cx));
    run.frames(200, cx).await;
    let (files_pane, kind) = run.active(cx);
    let panes = run.read(cx, |ws, _| ws.layout.panels.len());
    check.ok(
        "Files opens as a new tab in the group, closing the popup",
        kind == "files" && panes == panes_before + 1 && run.group_of(cx, &files_pane) == group && !run.popup_open(cx),
        format!("{kind}, {panes_before} → {panes} panes"),
    );
    run.act(cx, |ws, window, cx| ws.close(&files_pane, window, cx));
    run.frames(100, cx).await;
    // Terminal, with a terminal already open: another terminal, a new tab in
    // the group (Macklin, October 21, 2026: "it doesn't create another
    // terminal window it just focuses the existing").
    // SAFETY: set before this run's terminals spawn; nothing reads it concurrently.
    unsafe { std::env::set_var("NOTOLIBRA_TERMINAL_SHELL", "/bin/sh") };
    let terminals = |run: &Run, cx: &mut AsyncApp| {
        run.read(cx, |ws, _| ws.layout.panels.iter().filter(|(_, p)| p.kind == "terminal").map(|(id, _)| id.clone()).collect::<Vec<_>>())
    };
    let mut opened = Vec::new();
    for _ in 0..2 {
        let (tab, _) = run.new_tab(cx);
        run.launcher_act(cx, &tab, |l, _, cx| l.launch_named("Terminal", cx));
        run.frames(300, cx).await;
        opened.push(run.active(cx));
    }
    let all = terminals(&run, cx);
    let groups: Vec<Option<String>> = opened.iter().map(|(id, _)| run.group_of(cx, id)).collect();
    check.ok(
        "Terminal from the popup opens another terminal, as a new tab in the group",
        all.len() == 2
            && opened[0].0 != opened[1].0
            && opened.iter().all(|(_, kind)| kind == "terminal")
            && groups[0] == group
            && groups[1] == group,
        format!("{} terminals, opened {opened:?} in {groups:?}", all.len()),
    );
    for id in all {
        run.act(cx, |ws, window, cx| ws.close(&id, window, cx));
    }
    run.frames(100, cx).await;
    // In a launcher tab (an emptied group's), Files takes the launcher's tab.
    let tab = run.launcher_tab(cx);
    run.frames(100, cx).await;
    run.launcher_act(cx, &tab, |l, _, cx| l.launch_named("Files", cx));
    run.frames(200, cx).await;
    let kind = run.read(cx, |ws, _| ws.pane(&tab).map(|p| p.kind.clone()));
    check.ok("in a launcher tab, Files replaces the launcher", kind.as_deref() == Some("files"), format!("{kind:?}"));
    run.act(cx, |ws, window, cx| ws.close(&tab, window, cx));
    run.frames(100, cx).await;
    // Web page opens the address bar; the page chosen is a new tab.
    let panes_before = run.read(cx, |ws, _| ws.layout.panels.len());
    let group = run.read(cx, |ws, _| ws.active_group());
    let (tab, _) = run.new_tab(cx);
    run.launcher_act(cx, &tab, |l, _, cx| l.launch_named("Web page", cx));
    run.frames(200, cx).await;
    let bar = super::super::address_bar::current();
    let dialog = run.window.update(cx, |_, window, cx| gpui_kit::component::WindowExt::has_active_dialog(window, cx)).unwrap_or(false);
    let panes = run.read(cx, |ws, _| ws.layout.panels.len());
    check.ok(
        "Web page opens the address bar in the popup's place, no tab yet",
        bar.is_some() && dialog && !run.popup_open(cx) && panes == panes_before,
        format!("bar {}, dialog {dialog}, {panes_before} → {panes}", bar.is_some()),
    );
    let focused =
        bar.as_ref().and_then(|bar| run.window.update(cx, |_, window, cx| bar.read(cx).focused_for_test(window, cx)).ok()).unwrap_or(false);
    check.ok("the bar's field has the keys", focused, "not focused");
    run.shot("web-page-bar");
    if let Some(bar) = &bar {
        let _ =
            run.window.update(cx, |_, window, cx| bar.update(cx, |bar, cx| bar.type_for_test("example.invalid/from-applets", window, cx)));
        run.frames(200, cx).await;
        let _ = run.window.update(cx, |_, window, cx| bar.update(cx, |bar, cx| bar.enter_for_test(window, cx)));
    }
    run.frames(200, cx).await;
    let page = run.read(cx, |ws, _| ws.pane_showing_for_test("https://example.invalid/from-applets"));
    let panes = run.read(cx, |ws, _| ws.layout.panels.len());
    let page_group = match &page {
        Some(page) => run.group_of(cx, page),
        None => None,
    };
    check.ok(
        "the address entered opens as a new tab in the group",
        page.is_some() && page_group == group && panes == panes_before + 1,
        format!("{page:?} in {page_group:?}, {panes_before} → {panes} panes"),
    );
    if let Some(page) = page {
        run.act(cx, |ws, window, cx| ws.close(&page, window, cx));
    }
    run.frames(200, cx).await;

    // Narrow: a smaller window, then a split, with a launcher tab.
    let tab = run.launcher_tab(cx);
    run.frames(200, cx).await;
    let wide_columns = run.launcher_read(cx, &tab, |l, _, _| l.columns()).unwrap_or_default();
    log::info!("launcher: {wide_columns} columns at 1100×900");
    // Electron's 1000×740 leaves its documents 416 points.
    mac::set_content_size(run.ns(), 700., 740.);
    run.frames(400, cx).await;
    run.shot("narrow");
    let columns = run.launcher_read(cx, &tab, |l, _, _| l.columns()).unwrap_or_default();
    log::info!("launcher: {columns} columns at 700×740");
    mac::set_content_size(run.ns(), 1100., 900.);
    run.frames(300, cx).await;
    run.key(42, "\\", mac::CMD);
    run.frames(400, cx).await;
    run.shot("split");
    let split = run.active(cx).0;
    let split_columns = run.launcher_read(cx, &split, |l, _, _| l.columns()).unwrap_or_default();
    check.ok(
        "a narrow pane gets fewer columns",
        split_columns > 0 && split_columns < wide_columns,
        format!("{split_columns} vs {wide_columns} at full width"),
    );

    // Settings → Notes & templates: a saved folder is where ⌘N creates.
    let _ = run.window.update(cx, |_, window, cx| crate::settings_dialog::open_in(window, cx));
    run.frames(150, cx).await;
    let _ = run.window.update(cx, |_, window, cx| {
        if let Some(dialog) = crate::settings_dialog::dialog_in(window, cx) {
            dialog.update(cx, |d, cx| d.set_category(crate::settings_dialog::Category::Notes, window, cx));
        }
    });
    run.frames(300, cx).await;
    run.shot("settings-notes");
    // Suggestions: the templates list on focus, filtered by typing, Enter
    // chooses; Escape closes the list and leaves Settings open.
    let form = || {
        let window = run.window;
        move |cx: &mut AsyncApp| {
            window
                .update(cx, |_, window, cx| crate::settings_dialog::dialog_in(window, cx).and_then(|d| d.read(cx).creation_form()))
                .ok()
                .flatten()
        }
    };
    if let Some(form) = form()(cx) {
        let _ = run.window.update(cx, |_, window, cx| form.update(cx, |f, cx| f.focus_for_test("uniqueTemplate", window, cx)));
        run.frames(200, cx).await;
        // Select the field's text so typing replaces it.
        run.key(0, "a", mac::CMD);
        run.frames(50, cx).await;
        let opened = cx.update(|cx| form.read(cx).picker_for_test());
        check.ok(
            "a template field lists the templates on focus",
            opened.as_ref().is_some_and(|(key, found, _)| key == "uniqueTemplate" && found.len() == 3),
            format!("{opened:?}"),
        );
        run.type_text("mee");
        run.frames(100, cx).await;
        let typed = cx.update(|cx| form.read(cx).picker_for_test());
        check.ok(
            "typing filters the suggestions",
            typed.as_ref().is_some_and(|(_, found, _)| found == &["Templates/Meeting.md".to_owned()]),
            format!("{typed:?}"),
        );
        run.key(36, "\r", 0);
        run.frames(100, cx).await;
        let chosen = cx.update(|cx| {
            (form.read(cx).picker_for_test(), crate::launcher::creation_settings::draft_text_for_test(form.read(cx), "uniqueTemplate"))
        });
        check.ok("Enter chooses a suggestion", chosen.0.is_none() && chosen.1 == "Templates/Meeting.md", format!("{chosen:?}"));
        let _ = run.window.update(cx, |_, window, cx| form.update(cx, |f, cx| f.focus_for_test("inbox", window, cx)));
        run.frames(150, cx).await;
        run.key(125, "\u{F701}", 0);
        let moved = cx.update(|cx| form.read(cx).picker_for_test());
        run.frames(100, cx).await;
        run.shot("settings-picker");
        run.key(53, "\u{1b}", 0);
        run.frames(100, cx).await;
        let closed = cx.update(|cx| form.read(cx).picker_for_test()).is_none();
        let settings_open = run.window.update(cx, |_, window, cx| crate::settings_dialog::dialog_in(window, cx).is_some()).unwrap_or(false);
        check.ok(
            "Down moves through folders and Escape closes only the list",
            moved.as_ref().is_some_and(|(key, found, active)| key == "inbox" && found.len() >= 3 && *active == 1)
                && closed
                && settings_open,
            format!("{moved:?} {closed} {settings_open}"),
        );
    }
    let _ = run.window.update(cx, |_, window, cx| {
        let form = crate::settings_dialog::dialog_in(window, cx).and_then(|d| d.read(cx).creation_form());
        if let Some(form) = form {
            form.update(cx, |f, cx| f.set_text_for_test("uniqueTemplate", "Templates/Unique.md", window, cx));
            form.update(cx, |f, cx| f.set_text_for_test("uniqueFolder", "Captures/New", window, cx));
            form.update(cx, |f, cx| f.save(cx));
        }
        crate::settings_dialog::close_in(window, cx);
    });
    let saved = std::fs::read_to_string(vault.join(".second-brain/settings.md")).unwrap_or_default();
    check.ok(
        "Save note settings writes the creation keys",
        saved.contains("uniqueFolder: Captures/New\n")
            && saved.contains("newNoteMode: unique\n")
            && saved.contains("periodicNotes:\n  daily:\n    enabled: true"),
        &saved,
    );
    run.frames(400, cx).await;
    let note =
        run.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.pane(id).is_some_and(|p| p.kind == "note"))).unwrap_or_default();
    run.act(cx, |ws, window, cx| ws.activate(&note, true, window, cx));
    run.frames(100, cx).await;
    run.key(45, "n", mac::CMD);
    run.until_note(cx).await;
    let made = std::fs::read_dir(vault.join("Captures/New")).map(|d| d.count()).unwrap_or(0);
    check.ok("⌘N then creates in the saved folder", made == 1, format!("{made} files"));

    // Daily notes disabled: the tile is disabled and does nothing.
    let settings = std::fs::read_to_string(vault.join(".second-brain/settings.md")).unwrap_or_default();
    std::fs::write(vault.join(".second-brain/settings.md"), settings.replacen("enabled: true", "enabled: false", 1)).unwrap();
    let _ = cx.update(|cx| crate::appearance::reload(cx));
    run.frames(500, cx).await;
    let (tab, _) = run.new_tab(cx);
    let count = files(&vault).len();
    run.launcher_act(cx, &tab, |l, _, cx| l.launch_named("Daily note", cx));
    run.frames(300, cx).await;
    let open = run.popup_open(cx);
    check.ok("disabled daily notes leave the launcher and create nothing", open && files(&vault).len() == count, format!("open {open}"));
    run.shot("daily-disabled");
    run.close_popup(cx);

    // Timings.
    let renders: Vec<Duration> = launcher::perf::RENDERS.lock().unwrap().clone();
    if !renders.is_empty() {
        let mut ms: Vec<f64> = renders.iter().map(|d| d.as_secs_f64() * 1000.).collect();
        ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
        log::info!(
            "launcher: {} renders, p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms",
            ms.len(),
            ms[ms.len() / 2],
            ms[ms.len() * 95 / 100],
            ms[ms.len() - 1]
        );
    }
    let faults = corner_faults();
    check.ok("no fill past a rounded corner and no cut shadow (corner guard)", faults.is_empty(), faults.join(" | "));
    log::info!("launcher: {} passed, {} failed {:?}", check.passed, check.failed.len(), check.failed);
    let _ = std::fs::remove_dir_all(scratch_dir());
}
