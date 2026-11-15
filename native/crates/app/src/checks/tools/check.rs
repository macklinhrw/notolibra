//! Off-screen checks of the navigation tools
//! (`NOTOLIBRA_CAPTURE=<dir/name.png> NOTOLIBRA_TOOLS_TEST=1`), in a hidden
//! window over a scratch vault under the temporary folder, with a scratch
//! Electron `localStorage` database (`NOTOLIBRA_ELECTRON_STORAGE`) standing in
//! for the Electron app's. Nothing real is opened or written, and nothing
//! goes to the clipboard.
//!
//! - `1` or `all`: Search (from the launcher, typed with real keys, ranking,
//!   arrows and Enter to a block's offset, filters, folder scope, an unsaved
//!   draft, Create page), the ⌘K palette (Today and its dashboard, typed
//!   results grouped with previews, ↓, Tab and ⇧Tab through the kinds, both
//!   modes, the shortcuts, Escape, a tab chosen with Enter; Open tabs in All
//!   workspaces with a second workspace and Enter on its tab; pictures in
//!   the theme and in the Daylight palette), Bookmarks and Recent files (read from
//!   only (the default), this app's changes replayed over a change made
//!   there, then the opt-in write-back to the scratch database under /tmp),
//!   Recent notes and References (sorting, modes, filter, pages, a tag page
//!   created), Outline (rows, the current section following the editor's
//!   scroll, a click that keeps focus, Enter that gives it to the editor,
//!   depth, folding, search, following another note), Calendar (dots, today,
//!   the followed daily note, the creation question, creating without it,
//!   keys, Monday weeks), placement and the saved layout, then pictures.
//! - `perf`: the same tools over a generated vault of 3,840 notes: the first
//!   scan, an idle refresh, queries typed to drawn results, then the editor
//!   latency run (`capture::editor_latency`) on a 15,605-word note with
//!   Search and Outline open beside it.
//!
//! Each check logs `tools: PASS` or `tools: FAIL`, then a summary.

use crate::capture::mac;
use crate::tools::ToolView;
use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The run's folder: `NOTOLIBRA_TOOLS_DIR` for the `persist` and `restore`
/// pair (both runs use one vault), else one per run.
pub fn scratch_dir() -> PathBuf {
    std::env::var_os("NOTOLIBRA_TOOLS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join(format!("notolibra-tools-test-{}", std::process::id())))
}

fn day_offset(days: i64) -> String {
    (chrono::Local::now().date_naive() + chrono::Duration::days(days)).format("%Y-%m-%d").to_string()
}

const SETTINGS: &str = "---\ninbox: Inbox\nperiodicNotes:\n  daily:\n    enabled: true\n    folder: Journal\n    format: YYYY-MM-DD\n    template: \"\"\n  weekly:\n    enabled: true\n    folder: Journal/Weekly\n    format: gggg-[W]ww\n    template: \"\"\n  monthly:\n    enabled: false\n    folder: Journal/Monthly\n    format: YYYY-MM\n    template: \"\"\n  quarterly:\n    enabled: false\n    folder: Journal/Quarterly\n    format: YYYY-[Q]Q\n    template: \"\"\n  yearly:\n    enabled: false\n    folder: Journal/Yearly\n    format: YYYY\n    template: \"\"\n---\n\n# Workspace settings\n";

pub const JAPANESE: &str = "---\naliases: [Nihongo]\n---\n# Lesson\n\n- learn Japanese here\n- Japanese later\n\n## Grammar\n\nParticles are small words.\n\n### Wa and ga\n\nTopic markers.\n\n## Vocabulary\n\nWords to keep ^sb-vocab1\n\n# Review\n\nRecap **bold** and `code` text.\n";

/// The latency note of `archive/electron/scripts/test-input-latency.mjs` (100 sections,
/// 15,605 words).
pub fn latency_note() -> String {
    let prose = "Explain the **important details** in your own words, using the surrounding context and [[Other]] references. ";
    let mut out = String::from("# Welcome\n\nType here.\n\n");
    for i in 0..100 {
        out.push_str(&format!(
            "## Section {i}\n\n{}\n\n- Parent {i}\n  - A nested observation {prose}\n    - A deeper observation.\n  - Another observation.\n\n> [!info] Feedback {i}\n> {prose}\n\n| Habit | Response |\n| --- | --- |\n| Morning | {prose} |\n\n",
            prose.repeat(5)
        ));
    }
    out
}

/// Words for generated notes.
const WORDS: &[&str] = &[
    "memory",
    "practice",
    "spaced",
    "review",
    "language",
    "grammar",
    "kanji",
    "reading",
    "listening",
    "habit",
    "morning",
    "evening",
    "project",
    "design",
    "system",
    "editor",
    "pane",
    "search",
    "index",
    "block",
    "page",
    "link",
    "tag",
    "calendar",
    "outline",
    "focus",
    "attention",
    "theory",
    "music",
    "piano",
    "chord",
    "scale",
    "rhythm",
    "game",
    "engine",
    "card",
    "deck",
    "strategy",
    "training",
    "model",
    "data",
    "vault",
    "note",
    "journal",
    "idea",
    "question",
    "answer",
    "evidence",
    "source",
    "quote",
    "book",
    "chapter",
    "summary",
];

/// A deterministic note of a few paragraphs, lists and links.
fn generated_note(index: usize) -> String {
    let mut seed = (index as u64).wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let word = |n: &mut dyn FnMut() -> u64| WORDS[(n() % WORDS.len() as u64) as usize];
    let mut out = format!("---\ntags: [{}]\n---\n# Note {index}\n\n", word(&mut next));
    let paragraphs = 3 + (next() % 10) as usize;
    for p in 0..paragraphs {
        if p % 3 == 2 {
            out.push_str(&format!("## {} {}\n\n", word(&mut next), word(&mut next)));
        }
        let length = 20 + (next() % 60) as usize;
        let words: Vec<&str> = (0..length).map(|_| word(&mut next)).collect();
        out.push_str(&words.join(" "));
        out.push_str(&format!(" See [[Note {}]] and #{}.\n\n", next() % 3840, word(&mut next)));
        if p % 4 == 1 {
            for _ in 0..3 {
                out.push_str(&format!("- {} {} {}\n", word(&mut next), word(&mut next), word(&mut next)));
            }
            out.push('\n');
        }
    }
    out
}

/// The scratch Electron storage: under `/tmp`, the only place the opt-in
/// write-back may write during verification runs (`prefs::writable`).
pub fn scratch_electron() -> PathBuf {
    match std::env::var_os("NOTOLIBRA_TOOLS_DIR") {
        Some(dir) => PathBuf::from(dir).join("electron/leveldb"),
        None => PathBuf::from(format!("/tmp/notolibra-tools-electron-{}", std::process::id())).join("leveldb"),
    }
}

/// The scratch vault, and the scratch Electron storage.
pub fn scratch_vault() -> PathBuf {
    let root = scratch_dir();
    let vault = root.join("vault");
    if std::env::var("NOTOLIBRA_TOOLS_TEST").as_deref() == Ok("restore") {
        // The `persist` run's vault and storage, as it left them.
        // SAFETY: set at startup, before the app's threads read the environment.
        unsafe { std::env::set_var("NOTOLIBRA_ELECTRON_STORAGE", scratch_electron()) };
        return vault;
    }
    let _ = std::fs::remove_dir_all(&root);
    let notes: Vec<(String, String)> = vec![
        ("Welcome.md".into(), "# Welcome\n\nStart here. See [[Japanese]] and #Topic.\n".into()),
        ("Course/Japanese.md".into(), JAPANESE.into()),
        ("Japanese history.md".into(), "Background\n".into()),
        ("Topic.md".into(), "# Topic\n\nA topic page.\n".into()),
        ("Sources/A.md".into(), "Links [[Topic]] and [[Topic]] #Topic\n".into()),
        ("Sources/B.md".into(), "More [[Topic]] and [[Missing page]] with #NewTag\n".into()),
        (format!("Journal/{}.md", day_offset(0)), "# Today\n".into()),
        (format!("Journal/{}.md", day_offset(-1)), "# Yesterday\n".into()),
        ("Long.md".into(), latency_note()),
        (".second-brain/settings.md".into(), SETTINGS.into()),
    ];
    for (file, text) in &notes {
        let path = vault.join(file);
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        let _ = std::fs::write(path, text);
    }
    // Thirty notes with distinct modification times, for Recent notes' pages.
    let base = std::time::SystemTime::now() - Duration::from_secs(10_000);
    for i in 0..30 {
        let path = vault.join(format!("Notes/note-{i:02}.md"));
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        let _ = std::fs::write(&path, format!("Note {i}\n"));
        if let Ok(file) = std::fs::File::options().write(true).open(&path) {
            let _ = file.set_modified(base + Duration::from_secs(i * 60));
        }
    }
    if std::env::var("NOTOLIBRA_TOOLS_TEST").as_deref() == Ok("meaning") {
        // Notes a question finds only by meaning, and search by meaning on.
        let meaning = [
            (
                "Cooking/Kefir.md",
                "# Kefir\n\nKeep the grains in whole milk on the counter for a day, then strain them out. It turns tangy and a little fizzy.\n",
            ),
            ("Tech/Keyboard.md", "# Keyboard\n\nThe Kinesis Advantage360 with Clique switches, split and tented.\n"),
            (".second-brain/settings.md", ""),
        ];
        for (file, text) in meaning {
            let text =
                if text.is_empty() { SETTINGS.replace("inbox: Inbox\n", "inbox: Inbox\nsearchByMeaning: true\n") } else { text.to_owned() };
            let path = vault.join(file);
            let _ = std::fs::create_dir_all(path.parent().unwrap());
            let _ = std::fs::write(path, text);
        }
    }
    if std::env::var("NOTOLIBRA_TOOLS_TEST").as_deref() == Ok("perf") {
        for i in 0..3840 {
            let path = vault.join(format!("Generated/{:02}/Note {i}.md", i % 40));
            let _ = std::fs::create_dir_all(path.parent().unwrap());
            let _ = std::fs::write(path, generated_note(i));
        }
    }
    // The Electron app's storage: a LevelDB database with an empty log, as
    // a closed Electron app leaves it, holding the vault's explorer state.
    let electron = scratch_electron();
    let _ = std::fs::remove_dir_all(&electron);
    let _ = std::fs::create_dir_all(&electron);
    let manifest = {
        let mut edit = Vec::new();
        // comparator, log number 3, next file 5, last sequence 0
        edit.extend([1u8, 26]);
        edit.extend(b"leveldb.BytewiseComparator");
        edit.extend([2u8, 3, 3, 5, 4, 0]);
        edit
    };
    let _ = std::fs::write(electron.join("MANIFEST-000002"), frame_for_test(&manifest));
    let _ = std::fs::write(electron.join("CURRENT"), "MANIFEST-000002\n");
    let _ = std::fs::write(electron.join("000003.log"), []);
    let canonical = vault.canonicalize().unwrap_or_else(|_| vault.clone());
    let key = format!("explorer:{}", canonical.to_string_lossy());
    let value = r#"{"expanded":["Course"],"bookmarks":["Topic.md"],"recent":["Welcome.md"],"sort":"modified-desc"}"#;
    if let Err(error) = crate::tools::leveldb::write(&electron, &key, value, None) {
        log::error!("tools: cannot write the scratch Electron storage: {error}");
    }
    // SAFETY: set at startup, before the app's threads read the environment.
    unsafe { std::env::set_var("NOTOLIBRA_ELECTRON_STORAGE", &electron) };
    vault
}

/// One log record, framed (a MANIFEST is a log of version edits).
fn frame_for_test(record: &[u8]) -> Vec<u8> {
    crate::tools::leveldb::frame_record(record)
}

struct Check {
    passed: usize,
    failed: Vec<String>,
}

impl Check {
    fn ok(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        if ok {
            self.passed += 1;
            log::info!("tools: PASS {name}");
        } else {
            log::error!("tools: FAIL {name}: {detail}");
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

    async fn frames(&self, ms: u64, cx: &mut AsyncApp) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            let _ = cx.update(|cx| self.workspace.update(cx, |_, cx| cx.notify()));
            self.draw();
            self.wait(8, cx).await;
        }
    }

    /// Draws until `done` or `ms` pass; returns how long it took.
    async fn until(&self, ms: u64, cx: &mut AsyncApp, mut done: impl FnMut(&Self, &mut AsyncApp) -> bool) -> Option<Duration> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            if done(self, cx) {
                return Some(start.elapsed());
            }
            self.draw();
            self.wait(4, cx).await;
        }
        done(self, cx).then(|| start.elapsed())
    }

    fn shot(&self, name: &str, cx: &mut AsyncApp) {
        self.shot_pane(name, None, cx);
    }

    /// The window, and with `kind` that pane's content alone
    /// (`<stem>-pane-<name>.png`, as the Electron script's element pictures).
    fn shot_pane(&self, name: &str, kind: Option<&str>, cx: &mut AsyncApp) {
        self.draw();
        let file = self.dir.join(format!("{}-{name}.png", self.stem));
        #[cfg(feature = "scene-capture")]
        {
            let rect = kind.and_then(|kind| {
                self.read(cx, |ws, _| {
                    let id = ws.active_of_kind(kind)?;
                    let (group, _) = ws.group_tabs(&id)?;
                    ws.tool_group_rect(&group)
                })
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
                        Ok(()) => log::info!("tools: saved {}", file.display()),
                        Err(error) => log::error!("tools: cannot save {}: {error:#}", file.display()),
                    }
                }
                Err(error) => log::error!("tools: cannot save {}: {error:#}", file.display()),
            }
            return;
        }
        #[cfg(not(feature = "scene-capture"))]
        let _ = kind;
        #[cfg(not(feature = "scene-capture"))]
        let _ = cx;
        match mac::save_window_png(self.ns(), &file) {
            Ok(()) => log::info!("tools: saved {}", file.display()),
            Err(error) => log::error!("tools: cannot save {}: {error:#}", file.display()),
        }
    }

    fn read<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&PaneWorkspace, &App) -> R) -> R {
        cx.update(|cx| f(self.workspace.read(cx), cx))
    }

    fn act<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut PaneWorkspace, &mut Window, &mut Context<PaneWorkspace>) -> R) -> Option<R> {
        let workspace = self.workspace.clone();
        self.window.update(cx, |_, window, cx| workspace.update(cx, |ws, cx| f(ws, window, cx))).ok()
    }

    fn with_window<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut Window, &mut App) -> R) -> Option<R> {
        self.window.update(cx, |_, window, cx| f(window, cx)).ok()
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

    fn active(&self, cx: &mut AsyncApp) -> (String, String, Option<String>) {
        self.read(cx, |ws, _| {
            let id = ws.active_pane().unwrap_or_default();
            let pane = ws.pane(&id);
            (id.clone(), pane.map(|p| p.kind.clone()).unwrap_or_default(), pane.and_then(|p| p.resource.clone()))
        })
    }

    fn tool(&self, cx: &mut AsyncApp, kind: &str) -> Option<ToolView> {
        self.read(cx, |ws, _| ws.first_of_kind(kind).and_then(|id| ws.tool(&id)))
    }

    fn open_tool(&self, cx: &mut AsyncApp, kind: &str, state: serde_json::Map<String, serde_json::Value>) -> Option<String> {
        self.act(cx, |ws, window, cx| ws.open_tool(kind, state, None, window, cx)).flatten()
    }

    fn open_note(&self, cx: &mut AsyncApp, path: &str) -> Option<String> {
        let full = self.vault.join(path);
        self.act(cx, |ws, window, cx| {
            ws.open_note(&full, None, crate::host::LinkOptions { keep: true, ..Default::default() }, None, false, window, cx)
        })
        .flatten()
    }

    fn search(&self, cx: &mut AsyncApp) -> Option<Entity<crate::tools::search::SearchView>> {
        match self.tool(cx, "search")? {
            ToolView::Search(view) => Some(view),
            _ => None,
        }
    }

    /// The caret and text of the active note's editor.
    fn caret(&self, cx: &mut AsyncApp) -> Option<(u32, String)> {
        let (id, _, _) = self.active(cx);
        self.read(cx, |ws, cx| {
            let note = ws.note_view(&id)?;
            let editor = note.read(cx).editor();
            let editor = editor.read(cx);
            Some((editor.selection_for_test().1, editor.text().to_owned()))
        })
    }

    fn palette_open(&self, cx: &mut AsyncApp) -> Option<crate::tools::palette::Mode> {
        self.with_window(cx, |window, cx| crate::tools::palette::current(window, cx).map(|p| p.read(cx).mode)).flatten()
    }
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(ns) = window.update(cx, |_, window, _| mac::ns_window(window).map(|p| p as usize)).ok().flatten() else {
        log::error!("tools: no window");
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
    let step = std::env::var("NOTOLIBRA_TOOLS_TEST").unwrap_or_default();
    if step == "perf" {
        perf(&run, &mut check, cx).await;
    } else if step == "interop" {
        interop(&run, &mut check, cx).await;
    } else if step == "persist" {
        persist(&run, &mut check, cx).await;
    } else if step == "restore" {
        restore(&run, &mut check, cx).await;
    } else if step == "latency-base" {
        latency_base(&run, cx).await;
    } else if step == "rename-latency" {
        rename_latency(&run, cx).await;
    } else if step == "meaning" {
        meaning(&run, &mut check, cx).await;
    } else {
        functional(&run, &mut check, cx).await;
    }
    if std::env::var_os("NOTOLIBRA_TOOLS_DIR").is_none()
        && std::env::var_os("NOTOLIBRA_ELECTRON_STORAGE").is_some_and(|d| PathBuf::from(d) == scratch_electron())
    {
        let _ = std::fs::remove_dir_all(scratch_electron().parent().unwrap_or(Path::new("/nonexistent")));
    }
    log::info!(
        "tools: {} passed, {} failed{}",
        check.passed,
        check.failed.len(),
        if check.failed.is_empty() { String::new() } else { format!(": {}", check.failed.join("; ")) }
    );
}

/// Search by meaning (`NOTOLIBRA_TOOLS_TEST=meaning`, with the model in
/// `NOTOLIBRA_MODELS_DIR`): it starts with its setting, embeds the vault
/// into the vault, finds a note for a question in other words in the
/// palette and in `search_vault`, and follows a note written later.
async fn meaning(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    wait_index(run, cx).await;
    let vault = run.vault.clone();
    let started = run.until(60_000, cx, |_, _| crate::embeddings::get(&vault).is_some()).await;
    check.ok(
        "search by meaning starts when its setting is on and the model is here",
        started.is_some(),
        format!("{:?}", cx.update(|cx| crate::embeddings::state(cx))),
    );
    let Some(embeddings) = crate::embeddings::get(&vault) else { return };
    let current = run.until(120_000, cx, |_, _| embeddings.status().current && embeddings.status().notes > 0).await;
    check.ok("every note is embedded", current.is_some(), format!("{:?}", embeddings.status()));
    let store = vault.join(".second-brain/embeddings").join(format!("{}.sqlite", crate::embeddings::MODEL.id()));
    check.ok("the vault keeps the vectors", store.is_file(), store.display());
    // The palette: a question sharing no word with the note.
    run.key(40, "k", mac::CMD);
    run.frames(150, cx).await;
    run.type_text("fermented milk drink");
    let view = run.with_window(cx, |window, cx| crate::tools::palette::current(window, cx).map(|p| p.read(cx).search.clone())).flatten();
    // The meaning rows come after the others (none here: no word matches).
    if let Some(view) = &view {
        run.until(5000, cx, |_, cx| cx.update(|cx| view.read(cx).rows_for_test().iter().any(|r| r.0 == "meaning"))).await;
    }
    let rows = view.as_ref().map(|v| cx.update(|cx| v.read(cx).rows_for_test())).unwrap_or_default();
    check.ok(
        "the palette lists a note by meaning for a question in other words",
        rows.iter().any(|r| r.0 == "meaning" && r.1 == "Cooking/Kefir.md"),
        format!("{rows:?}"),
    );
    run.frames(300, cx).await;
    run.shot("lens-meaning", cx);
    run.key(53, "\u{1b}", 0);
    run.frames(150, cx).await;
    // A note written now is found by meaning once the index hears of it.
    let _ = std::fs::write(
        vault.join("Travel/Shikoku.md"),
        "# Shikoku\n\nThe henro walks to all 88 temples on the island, about 1,200 km on foot.\n",
    )
    .or_else(|_| {
        let _ = std::fs::create_dir_all(vault.join("Travel"));
        std::fs::write(
            vault.join("Travel/Shikoku.md"),
            "# Shikoku\n\nThe henro walks to all 88 temples on the island, about 1,200 km on foot.\n",
        )
    });
    let found = run
        .until(30_000, cx, |_, _| {
            embeddings
                .search("pilgrimage on foot around many temples", "", 3)
                .is_ok_and(|hits| hits.first().is_some_and(|h| h.path == "Travel/Shikoku.md"))
        })
        .await;
    check.ok(
        "a note written later is found by meaning",
        found.is_some(),
        format!("{:?}", embeddings.search("pilgrimage on foot around many temples", "", 3)),
    );
    // The Search applet: between the pages and the blocks, badged Meaning.
    run.open_tool(cx, "search", Default::default());
    run.frames(100, cx).await;
    run.act(cx, |ws, window, cx| {
        if let Some(ToolView::Search(view)) = ws.first_of_kind("search").and_then(|id| ws.tool(&id)) {
            view.update(cx, |view, cx| view.type_query("fermented milk drink", window, cx));
        }
    });
    let applet = run.search(cx);
    if let Some(view) = &applet {
        run.until(5000, cx, |_, cx| cx.update(|cx| view.update(cx, |v, cx| v.rows_for_test(cx)).iter().any(|r| r.1 == "meaning"))).await;
    }
    let rows = applet.as_ref().map(|v| cx.update(|cx| v.update(cx, |v, cx| v.rows_for_test(cx)))).unwrap_or_default();
    check.ok(
        "the Search applet lists notes close in meaning",
        rows.iter().any(|r| r.1 == "meaning" && r.0 == "Cooking/Kefir.md"),
        format!("{rows:?}"),
    );
    run.frames(200, cx).await;
    run.shot("search-meaning", cx);
    // The agents' search_vault.
    let call = crate::app_tools::Call {
        name: "search_vault".into(),
        args: crate::app_tools::args::Args::from_value(&serde_json::json!({ "query": "split ergonomic keyboard" })),
        vault: vault.clone(),
        chat: None,
    };
    let task = cx.update(|cx| crate::app_tools::host::run(call, cx));
    let answer = task.await;
    check.ok(
        "search_vault lists notes close in meaning",
        answer.success && answer.text.contains("Notes close in meaning") && answer.text.contains("[[Tech/Keyboard]]"),
        &answer.text,
    );
}

async fn wait_index(run: &Run, cx: &mut AsyncApp) -> Option<Duration> {
    let vault = run.vault.clone();
    run.until(60_000, cx, |_, cx| cx.update(|cx| crate::tools::index::IndexService::of(&vault, cx).read(cx).ready())).await
}

async fn functional(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let vault = run.vault.clone();
    let note = run.open_note(cx, "Welcome.md").unwrap_or_default();
    run.frames(200, cx).await;
    // The Electron app's first layout: Outline and Calendar at the right
    // (`outline-initialized`), so the documents get the same 816 px.
    run.open_tool(cx, "outline", Default::default());
    run.open_tool(cx, "calendar", Default::default());
    let outline_tab = run.read(cx, |ws, _| ws.first_of_kind("outline")).unwrap_or_default();
    run.act(cx, |ws, window, cx| ws.activate(&outline_tab, false, window, cx));
    run.frames(200, cx).await;

    // Search from the launcher popup: ⌘T, "search", Enter.
    run.act(cx, |ws, window, cx| ws.activate(&note, true, window, cx));
    run.key(17, "t", mac::CMD);
    run.frames(100, cx).await;
    let (launcher, kind, _) = run.active(cx);
    run.type_text("search");
    run.key(36, "\r", 0);
    run.frames(200, cx).await;
    let (searched, kind_after, _) = run.active(cx);
    let shown_search = run.read(cx, |ws, _| ws.active_of_kind("search"));
    check.ok(
        "the Search applet opens from the launcher popup as a new tab",
        kind == "note" && kind_after == "search" && searched != launcher && shown_search.as_deref() == Some(searched.as_str()),
        format!("{kind} → {kind_after}"),
    );
    let indexed = wait_index(run, cx).await;
    check.ok("the vault index finishes its first scan", indexed.is_some(), "timed out");
    let Some(search) = run.search(cx) else {
        check.ok("a search view", false, "none");
        return;
    };
    // Typed with real keys into the focused field.
    run.type_text("japanese");
    let shown = run.until(3000, cx, |_, cx| cx.update(|cx| search.read(cx).ready_for_test())).await;
    let rows = cx.update(|cx| search.update(cx, |s, cx| s.rows_for_test(cx)));
    let titles: Vec<&str> = rows.iter().filter(|r| r.1 == "page").map(|r| r.2.as_str()).collect();
    check.ok(
        "typed query ranks the exact page first",
        titles.first() == Some(&"Japanese") && titles.get(1) == Some(&"Japanese history"),
        format!("{rows:?}"),
    );
    check.ok("blocks follow pages", rows.iter().filter(|r| r.1 == "block").count() == 3 && rows[2].1 == "block", format!("{rows:?}"));
    run.frames(30, cx).await;
    let first = cx.update(|cx| search.read(cx).first_results_ms);
    check.ok("results draw soon after typing", shown.is_some() && first.is_some_and(|ms| ms < 200.), format!("{first:?} ms"));
    run.shot_pane("search", Some("search"), cx);
    // Typing on: the rows shown stay until the new answer comes (no empty
    // flash between keystrokes), then backspace back to "japanese".
    run.type_text("h");
    let (pending, kept) = cx.update(|cx| search.update(cx, |s, cx| (!s.ready_for_test(), s.rows_for_test(cx).len())));
    check.ok(
        "typing keeps the last rows until the answer comes",
        !pending || kept == rows.len(),
        format!("pending {pending}, {kept} rows (had {})", rows.len()),
    );
    run.key(51, "\u{7f}", 0);
    run.until(3000, cx, |_, cx| cx.update(|cx| search.read(cx).ready_for_test())).await;
    // ↓ ↓ Enter: the first block opens at its offset.
    run.key(125, "\u{F701}", 0);
    run.key(125, "\u{F701}", 0);
    check.ok(
        "arrows move the selection",
        cx.update(|cx| search.read(cx).selected_for_test()) == 2,
        cx.update(|cx| search.read(cx).selected_for_test()),
    );
    run.key(36, "\r", 0);
    run.frames(300, cx).await;
    let (_, kind, resource) = run.active(cx);
    let caret = run.caret(cx);
    let expected = crate::checks::tools::check::JAPANESE.find("Japanese here").unwrap() - "---\naliases: [Nihongo]\n---\n".len();
    check.ok(
        "Enter opens the block at its match",
        kind == "note"
            && resource.as_deref() == Some("Course/Japanese.md")
            && caret.as_ref().is_some_and(|(at, _)| *at as usize == expected),
        format!("{resource:?} {:?} (want {expected})", caret.map(|c| c.0)),
    );

    // Filters and counts, with the Search tab shown again.
    run.act(cx, |ws, window, cx| {
        if let Some(id) = ws.first_of_kind("search") {
            ws.activate(&id, false, window, cx);
        }
    });
    cx.update(|cx| {
        search.update(cx, |s, cx| {
            s.set_filters(note_model::search::SearchFilters { kind: note_model::search::ResultKind::Blocks, ..Default::default() }, cx)
        })
    });
    run.until(2000, cx, |_, cx| cx.update(|cx| search.read(cx).ready_for_test())).await;
    let counts = cx.update(|cx| search.read(cx).counts_for_test());
    check.ok("Blocks hides pages and keeps counts", counts == Some((0, 3)), format!("{counts:?}"));
    cx.update(|cx| search.update(cx, |s, cx| s.toggle_refine_for_test(cx)));
    run.frames(100, cx).await;
    run.shot_pane("search-refine", Some("search"), cx);
    cx.update(|cx| search.update(cx, |s, cx| s.toggle_refine_for_test(cx)));
    cx.update(|cx| search.update(cx, |s, cx| s.set_filters(Default::default(), cx)));
    let state = run.read(cx, |ws, _| ws.first_of_kind("search").and_then(|id| ws.pane(&id).map(|p| p.state.clone()))).unwrap_or_default();
    check.ok(
        "query and filters live in the pane's state",
        state.get("query").and_then(|v| v.as_str()) == Some("japanese") && state.contains_key("searchFilters"),
        format!("{state:?}"),
    );

    // Search in folder.
    let mut scoped = serde_json::Map::new();
    scoped.insert("scope".into(), "Course".into());
    scoped.insert("query".into(), "".into());
    run.open_tool(cx, "search", scoped);
    run.frames(100, cx).await;
    run.act(cx, |ws, window, cx| {
        if let Some(ToolView::Search(view)) = ws.first_of_kind("search").and_then(|id| ws.tool(&id)) {
            view.update(cx, |view, cx| view.type_query("japanese", window, cx));
        }
    });
    run.until(2000, cx, |_, cx| cx.update(|cx| search.read(cx).ready_for_test())).await;
    let rows = cx.update(|cx| search.update(cx, |s, cx| s.rows_for_test(cx)));
    check.ok(
        "a folder scope keeps results inside it",
        !rows.is_empty()
            && rows.iter().all(|r| r.0.starts_with("Course/"))
            && cx.update(|cx| search.read(cx).scope().to_owned()) == "Course",
        format!("{rows:?}"),
    );
    run.shot("search-scope", cx);
    run.act(cx, |ws, window, cx| {
        if let Some(ToolView::Search(view)) = ws.first_of_kind("search").and_then(|id| ws.tool(&id)) {
            let mut state = serde_json::Map::new();
            state.insert("scope".into(), "".into());
            view.update(cx, |view, cx| view.apply_state(&state, window, cx));
        }
    });

    // An unsaved draft is searched in place of its file.
    let welcome = run.open_note(cx, "Welcome.md").unwrap_or_default();
    run.frames(200, cx).await;
    run.act(cx, |ws, window, cx| ws.activate(&welcome, true, window, cx));
    let end = run.caret(cx).map(|(_, text)| text.len() as u32).unwrap_or(0);
    run.read(cx, |ws, cx| ws.note_view(&welcome).map(|n| n.read(cx).editor()))
        .map(|editor| cx.update(|cx| editor.update(cx, |e, cx| e.place_caret_for_test(end, cx))));
    run.type_text(" zqxjv");
    run.frames(50, cx).await;
    let dirty = run.read(cx, |ws, _| ws.title(&welcome).dirty);
    run.act(cx, |ws, window, cx| {
        if let Some(ToolView::Search(view)) = ws.first_of_kind("search").and_then(|id| ws.tool(&id)) {
            view.update(cx, |view, cx| view.type_query("zqxjv", window, cx));
        }
    });
    run.until(2000, cx, |_, cx| cx.update(|cx| search.read(cx).ready_for_test())).await;
    let counts = cx.update(|cx| search.read(cx).counts_for_test());
    check.ok(
        "an unsaved edit is found before it's saved",
        counts.is_some_and(|(_, blocks)| blocks == 1),
        format!("dirty {dirty}, {counts:?}"),
    );

    // Create page.
    run.act(cx, |ws, window, cx| {
        if let Some(ToolView::Search(view)) = ws.first_of_kind("search").and_then(|id| ws.tool(&id)) {
            view.update(cx, |view, cx| view.type_query("Brand new idea", window, cx));
        }
    });
    run.until(2000, cx, |_, cx| cx.update(|cx| search.read(cx).ready_for_test())).await;
    let can = cx.update(|cx| search.read(cx).can_create_for_test());
    run.act(cx, |ws, window, cx| {
        if let Some(id) = ws.first_of_kind("search") {
            ws.activate(&id, false, window, cx);
        }
    });
    run.frames(80, cx).await;
    run.shot_pane("search-create", Some("search"), cx);
    cx.update(|cx| search.update(cx, |s, cx| s.create_for_test(cx)));
    run.frames(400, cx).await;
    let (_, kind, resource) = run.active(cx);
    check.ok(
        "Create page writes the inbox page and opens it",
        can && vault.join("Inbox/Brand new idea.md").is_file() && kind == "note" && resource.as_deref() == Some("Inbox/Brand new idea.md"),
        format!("{can} {resource:?}"),
    );

    // The ⌘K palette, from the note.
    let (shown_note, _, _) = run.active(cx);
    run.act(cx, |ws, window, cx| ws.activate(&shown_note, true, window, cx));
    run.frames(100, cx).await;
    run.key(40, "k", mac::CMD);
    run.frames(150, cx).await;
    check.ok(
        "⌘K opens the palette on All notes",
        run.palette_open(cx) == Some(crate::tools::palette::Mode::All),
        format!("{:?}", run.palette_open(cx)),
    );
    let lens = |run: &Run, cx: &mut AsyncApp| {
        run.with_window(cx, |window, cx| crate::tools::palette::current(window, cx).map(|p| p.read(cx).search.clone())).flatten()
    };
    // Nothing typed: recent notes, then applets (no Today since October 22, 2026).
    if let Some(view) = lens(run, cx) {
        run.until(2000, cx, |_, cx| cx.update(|cx| view.read(cx).rows_for_test().first().is_some_and(|r| r.0 == "page"))).await;
        let rows = cx.update(|cx| view.read(cx).rows_for_test());
        check.ok(
            "the empty palette lists recent notes, then applets, and no Today",
            rows.first().is_some_and(|r| r.0 == "page") && rows.iter().any(|r| r.0 == "applet") && !rows.iter().any(|r| r.0 == "today"),
            format!("{rows:?}"),
        );
    }
    run.frames(300, cx).await;
    run.shot("lens-today", cx);
    run.type_text("topic");
    let palette_search = lens(run, cx);
    if let Some(view) = &palette_search {
        run.until(2000, cx, |_, cx| cx.update(|cx| view.read(cx).ready_for_test())).await;
    }
    let rows = palette_search.as_ref().map(|v| cx.update(|cx| v.read(cx).rows_for_test())).unwrap_or_default();
    check.ok("the palette searches as you type", rows.first().is_some_and(|r| r.2 == "Topic"), format!("{rows:?}"));
    check.ok("the palette groups pages and blocks", rows.iter().any(|r| r.0 == "block"), format!("{rows:?}"));
    if let Some(view) = &palette_search {
        run.key(125, "\u{F701}", 0);
        run.frames(60, cx).await;
        let place = cx.update(|cx| view.read(cx).selection_for_test().0);
        check.ok("↓ moves the selection to the next row", place == 1, place);
        run.key(126, "\u{F700}", 0);
        run.frames(260, cx).await;
    }
    run.shot("palette", cx);
    // Tapping ⌥ toggles the selection's whole preview over the palette;
    // while it shows, keys go to it and not to the search.
    if let Some(view) = &palette_search {
        let tap = |run: &Run| {
            mac::post_flags(run.ns(), 58, mac::ALT);
            mac::post_flags(run.ns(), 58, 0);
            run.draw();
        };
        tap(run);
        run.frames(60, cx).await;
        let shown = cx.update(|cx| view.read(cx).peeking());
        let loaded = run.until(2000, cx, |_, cx| cx.update(|cx| view.read(cx).selection_for_test().1)).await.is_some();
        check.ok("tapping ⌥ shows the selection's preview over the palette", shown && loaded, format!("{shown} {loaded}"));
        run.frames(200, cx).await;
        run.shot("palette-peek", cx);
        let before = cx.update(|cx| (view.read(cx).query().to_owned(), view.read(cx).selection_for_test().0));
        run.type_text("x");
        run.key(125, "\u{F701}", 0);
        run.frames(60, cx).await;
        let after = cx.update(|cx| (view.read(cx).query().to_owned(), view.read(cx).selection_for_test().0));
        check.ok(
            "while it shows, keys go to the preview, not the search",
            before == after && cx.update(|cx| view.read(cx).peeking()),
            format!("{before:?} {after:?}"),
        );
        tap(run);
        run.frames(60, cx).await;
        let hidden = cx.update(|cx| !view.read(cx).peeking());
        check.ok("tapping ⌥ again closes it", hidden, "still shown");
        // ⌥ used with a key (⌥↑, at the top already) isn't a tap.
        mac::post_flags(run.ns(), 58, mac::ALT);
        run.key(126, "\u{F700}", mac::ALT);
        mac::post_flags(run.ns(), 58, 0);
        run.draw();
        run.frames(60, cx).await;
        let typed = cx.update(|cx| view.read(cx).peeking());
        check.ok("⌥ with a key doesn't open it", !typed, "opened");
        run.until(2000, cx, |_, cx| cx.update(|cx| view.read(cx).ready_for_test())).await;
    }
    // The palette in every theme: it takes the theme's colours, none of its own.
    for index in 0.. {
        let Some((name, colors)) = crate::app_theme::theme_colors(index) else { break };
        run.with_window(cx, |window, cx| crate::tools::palette::set_colors(Some(colors), window, cx));
        run.frames(200, cx).await;
        run.shot(&format!("lens-theme-{}", name.to_lowercase().replace(' ', "-")), cx);
    }
    run.with_window(cx, |window, cx| crate::tools::palette::set_colors(None, window, cx));
    run.frames(200, cx).await;
    run.shot("lens-dark", cx);
    // Refine: its section widens the panel; closed, the filters stay and a
    // chip clears them.
    if let Some(view) = &palette_search {
        let panel_width = |run: &Run, cx: &mut AsyncApp| run.with_window(cx, |_, cx| view.read(cx).refine_width()).unwrap_or(0.);
        cx.update(|cx| view.update(cx, |v, cx| v.toggle_refine(cx)));
        run.frames(300, cx).await;
        check.ok(
            "Refine opens its section, widening the panel",
            (panel_width(run, cx) - crate::tools::lens_chrome::REFINE_WIDTH).abs() < 0.5,
            panel_width(run, cx),
        );
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                let mut f = v.filters();
                f.whole_word = true;
                v.set_filters(f, cx);
            })
        });
        run.frames(200, cx).await;
        run.shot("palette-refine", cx);
        cx.update(|cx| view.update(cx, |v, cx| v.toggle_refine(cx)));
        run.frames(300, cx).await;
        let kept = cx.update(|cx| view.read(cx).filters().whole_word);
        check.ok(
            "Refine closes and its filters still apply",
            panel_width(run, cx) < 0.5 && kept,
            format!("{} {kept}", panel_width(run, cx)),
        );
        run.shot("palette-refined", cx);
        cx.update(|cx| view.update(cx, |v, cx| v.clear_refinements(cx)));
        run.frames(100, cx).await;
        let cleared = cx.update(|cx| !view.read(cx).filters().whole_word && view.read(cx).kind() == crate::tools::lens_model::Kind::All);
        check.ok("the chip's ✕ clears the filters", cleared, "still filtered");
        run.until(2000, cx, |_, cx| cx.update(|cx| view.read(cx).ready_for_test())).await;
    }
    // Motion, frame by frame (`NOTOLIBRA_LENS_MOTION=1`, with
    // `NOTOLIBRA_MOTION_SCALE=10` to slow it): the glide with its shortcut,
    // the kind bar's slide, and counts changing under the indicator.
    if std::env::var_os("NOTOLIBRA_LENS_MOTION").is_some() {
        let scale = ui::motion::scale();
        let step = (30. * scale) as u64;
        run.key(125, "\u{F701}", 0);
        for frame in 0..7 {
            run.shot(&format!("motion-glide-{frame}"), cx);
            run.frames(step, cx).await;
        }
        // Fast down presses: previews swap without a blank or half-built sheet.
        for frame in 0..8 {
            run.key(125, "\u{F701}", 0);
            run.frames(step / 2, cx).await;
            run.shot(&format!("motion-previews-{frame}"), cx);
        }
        for _ in 0..9 {
            run.key(126, "\u{F700}", 0);
            run.frames(step / 3, cx).await;
        }
        run.frames(step * 8, cx).await;
        run.key(48, "\t", 0);
        for frame in 0..7 {
            run.shot(&format!("motion-kinds-{frame}"), cx);
            run.frames(step, cx).await;
        }
        run.key(48, "\t", mac::SHIFT);
        run.frames(step * 8, cx).await;
        run.type_text("s");
        for frame in 0..4 {
            run.shot(&format!("motion-counts-{frame}"), cx);
            run.frames(step, cx).await;
        }
        run.key(51, "\u{7f}", 0);
        run.frames(step * 8, cx).await;
        run.key(126, "\u{F700}", 0);
        run.frames(step * 8, cx).await;
    }
    // Tab and ⇧Tab cycle the kinds.
    let kind = |run: &Run, cx: &mut AsyncApp| lens(run, cx).map(|v| cx.update(|cx| v.read(cx).kind()));
    run.key(48, "\t", 0);
    run.frames(80, cx).await;
    check.ok("Tab shows the next kind", kind(run, cx) == Some(crate::tools::lens_model::Kind::Pages), format!("{:?}", kind(run, cx)));
    if let Some(view) = &palette_search {
        run.until(2000, cx, |_, cx| cx.update(|cx| view.read(cx).ready_for_test())).await;
        let rows = cx.update(|cx| view.read(cx).rows_for_test());
        check.ok("a kind lists only its rows", !rows.is_empty() && rows.iter().all(|r| r.0 == "page"), format!("{rows:?}"));
    }
    run.key(48, "\t", mac::SHIFT);
    run.frames(80, cx).await;
    check.ok("⇧Tab goes back", kind(run, cx) == Some(crate::tools::lens_model::Kind::All), format!("{:?}", kind(run, cx)));
    run.key(53, "\u{1b}", 0);
    run.frames(100, cx).await;
    check.ok("Escape closes the palette", run.palette_open(cx).is_none(), "still open");
    run.key(40, "k", mac::CMD | mac::SHIFT);
    run.frames(150, cx).await;
    check.ok("⇧⌘K opens Open tabs", run.palette_open(cx) == Some(crate::tools::palette::Mode::Tabs), format!("{:?}", run.palette_open(cx)));
    run.frames(200, cx).await;
    run.shot("palette-tabs", cx);
    // ⇧⌘K is the Tabs toggle's shortcut: there, back to search.
    run.key(40, "k", mac::CMD | mac::SHIFT);
    run.frames(80, cx).await;
    check.ok(
        "⇧⌘K there goes back to search",
        run.palette_open(cx) == Some(crate::tools::palette::Mode::All),
        format!("{:?}", run.palette_open(cx)),
    );
    run.key(40, "k", mac::CMD | mac::SHIFT);
    run.frames(80, cx).await;
    run.key(40, "k", mac::CMD);
    run.frames(80, cx).await;
    check.ok(
        "⌘K there switches to All notes",
        run.palette_open(cx) == Some(crate::tools::palette::Mode::All),
        format!("{:?}", run.palette_open(cx)),
    );
    // Escape closed it above: opened again, the search starts empty.
    let query = run
        .with_window(cx, |window, cx| {
            crate::tools::palette::current(window, cx)
                .map(|p| (p.read(cx).search.read(cx).query().to_owned(), p.read(cx).search.read(cx).filters().count()))
        })
        .flatten();
    check.ok("closing and opening the palette clears the search", query == Some((String::new(), 0)), format!("{query:?}"));
    run.key(40, "k", mac::CMD);
    run.frames(80, cx).await;
    check.ok("⌘K on All notes closes it", run.palette_open(cx).is_none(), "still open");
    // "!t " at the start of the search switches to Open tabs with the rest.
    run.key(40, "k", mac::CMD);
    run.frames(100, cx).await;
    run.key(0, "a", mac::CMD);
    // "!" is ⇧1 (`type_text` types letters and spaces only).
    run.key(18, "!", mac::SHIFT);
    run.type_text("t welcome");
    run.frames(100, cx).await;
    check.ok(
        "typing “!t ” switches to Open tabs",
        run.palette_open(cx) == Some(crate::tools::palette::Mode::Tabs),
        format!("{:?}", run.palette_open(cx)),
    );
    let tab_rows = run
        .with_window(cx, |window, cx| crate::tools::palette::current(window, cx).map(|p| p.read(cx).tabs.read(cx).rows_for_test()))
        .flatten()
        .unwrap_or_default();
    check.ok("Open tabs filters with the rest of “!t ”", tab_rows.first().is_some_and(|r| r.1 == "Welcome"), format!("{tab_rows:?}"));
    run.key(36, "\r", 0);
    run.frames(200, cx).await;
    let (id, _, resource) = run.active(cx);
    check.ok(
        "Enter switches to the open tab",
        run.palette_open(cx).is_none() && id == welcome && resource.as_deref() == Some("Welcome.md"),
        format!("{resource:?}"),
    );
    // A note chosen on All notes opens (closing first once dropped the open).
    run.key(40, "k", mac::CMD);
    run.frames(150, cx).await;
    // The search was cleared by "!t ": search "topic" again.
    run.type_text("topic");
    if let Some(view) = lens(run, cx) {
        run.until(2000, cx, |_, cx| cx.update(|cx| view.read(cx).ready_for_test())).await;
        let rows = cx.update(|cx| (view.read(cx).query().to_owned(), view.read(cx).rows_for_test()));
        log::info!("tools: palette before Enter {rows:?}");
    }
    run.key(36, "\r", 0);
    run.frames(200, cx).await;
    let (_, kind, resource) = run.active(cx);
    check.ok(
        "Enter on All notes opens the note",
        run.palette_open(cx).is_none() && kind == "note" && resource.as_deref() == Some("Topic.md"),
        format!("{kind} {resource:?}"),
    );
    palette_workspaces(run, check, cx).await;

    saved(run, check, cx).await;
    activity(run, check, cx).await;
    outline(run, check, cx).await;
    calendar(run, check, cx).await;

    // The saved layout has every tool and its state.
    run.act(cx, |_, _, cx| cx.notify());
    run.frames(300, cx).await;
    let file = run.read(cx, |ws, _| ws.layout_file());
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let kinds = ["search", "bookmarks", "recent", "activity", "references", "outline", "calendar"];
    let missing: Vec<&str> = kinds.iter().copied().filter(|k| !text.contains(&format!("\"{k}\""))).collect();
    check.ok("the layout saves every tool", missing.is_empty(), format!("missing {missing:?}"));
    check.ok(
        "the layout saves their state",
        text.contains("\"searchFilters\"") && text.contains("\"month\"") && text.contains("\"level\""),
        "state keys missing",
    );
}

/// Open tabs across workspaces: a second workspace with a note open,
/// listed under its name in All workspaces, and Enter there switching to
/// it and showing the tab. The first workspace shows again after.
async fn palette_workspaces(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let home = run.read(cx, |ws, _| ws.active_workspace().id.clone());
    let research = run.act(cx, |ws, window, cx| ws.create_workspace("Research", "📚", window, cx)).flatten().unwrap_or_default();
    run.frames(200, cx).await;
    let pane = run.open_note(cx, "Course/Japanese.md").unwrap_or_default();
    run.frames(200, cx).await;
    // A web page beside it, for the picture: its favicon and address.
    run.act(cx, |ws, window, cx| ws.open_url("https://en.wikipedia.org/wiki/Japanese_language?useskin=vector#History", None, window, cx));
    run.frames(900, cx).await;
    run.act(cx, |ws, window, cx| ws.switch_workspace(&home, window, cx));
    run.frames(200, cx).await;
    check.ok(
        "a second workspace with a note, the first shown again",
        !research.is_empty() && !pane.is_empty() && run.read(cx, |ws, _| ws.active_workspace().id.clone()) == home,
        format!("{research} {pane}"),
    );
    run.key(40, "k", mac::CMD | mac::SHIFT);
    run.frames(150, cx).await;
    let tabs = run.with_window(cx, |window, cx| crate::tools::palette::current(window, cx).map(|p| p.read(cx).tabs.clone())).flatten();
    let Some(tabs) = tabs else {
        check.ok("⇧⌘K opens Open tabs", false, "no palette");
        return;
    };
    // The scope from before is This workspace: the other's tab isn't listed.
    let mine = cx.update(|cx| tabs.read(cx).tabs_for_test());
    check.ok("This workspace lists only its tabs", !mine.is_empty() && mine.iter().all(|t| t.0 == home), format!("{mine:?}"));
    run.key(48, "\t", 0);
    run.frames(120, cx).await;
    let scope = cx.update(|cx| tabs.read(cx).scope());
    let lines = cx.update(|cx| tabs.read(cx).lines_for_test());
    let headings: Vec<(String, bool)> = lines
        .iter()
        .filter_map(|l| match l {
            crate::tools::open_tabs::TabLine::Workspace { name, current, .. } => Some((name.clone(), *current)),
            _ => None,
        })
        .collect();
    check.ok(
        "Tab shows All workspaces, grouped, the shown one first",
        scope == crate::tools::open_tabs::Scope::All && headings.len() == 2 && headings[0].1 && headings[1].0 == "Research",
        format!("{scope:?} {headings:?}"),
    );
    let theirs = cx.update(|cx| tabs.read(cx).tabs_for_test()).into_iter().any(|t| t.0 == research && t.1 == pane && t.2 == "Japanese");
    check.ok("the other workspace's note is listed by (workspace, pane)", theirs, "missing");
    // Filtered, for the picture: matches marked in titles and places.
    run.type_text("japan");
    run.frames(200, cx).await;
    run.shot("palette-tabs-query", cx);
    for _ in 0..5 {
        run.key(51, "\u{7f}", 0);
    }
    run.frames(150, cx).await;
    let chosen = run.with_window(cx, |_, cx| tabs.update(cx, |t, cx| t.select_for_test(&research, &pane, cx))).unwrap_or(false);
    run.frames(300, cx).await;
    run.shot("palette-tabs-all", cx);
    run.key(36, "\r", 0);
    run.frames(300, cx).await;
    let (id, _, resource) = run.active(cx);
    let now = run.read(cx, |ws, _| ws.active_workspace().id.clone());
    check.ok(
        "Enter on another workspace's tab switches there and shows it",
        chosen && run.palette_open(cx).is_none() && now == research && id == pane && resource.as_deref() == Some("Course/Japanese.md"),
        format!("{now} {id} {resource:?}"),
    );
    // Back to the first workspace for the remaining checks.
    run.act(cx, |ws, window, cx| ws.switch_workspace(&home, window, cx));
    run.frames(200, cx).await;
}

async fn saved(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let vault = run.vault.clone();
    let electron = PathBuf::from(std::env::var_os("NOTOLIBRA_ELECTRON_STORAGE").unwrap_or_default());
    let key = format!("explorer:{}", vault.canonicalize().unwrap_or_else(|_| vault.clone()).to_string_lossy());
    run.open_tool(cx, "bookmarks", Default::default());
    run.frames(300, cx).await;
    let pane = run.tool(cx, "bookmarks");
    let Some(ToolView::Saved(bookmarks)) = pane else {
        check.ok("a Bookmarks pane", false, "none");
        return;
    };
    let rows = |cx: &mut AsyncApp| cx.update(|cx| bookmarks.update(cx, |b, cx| b.rows(cx).into_iter().map(|r| r.path).collect::<Vec<_>>()));
    run.until(4000, cx, |_, cx| !rows(cx).is_empty()).await;
    check.ok("Bookmarks reads the Electron app's", rows(cx) == ["Topic.md"], format!("{:?}", rows(cx)));
    let group = run.read(cx, |ws, _| ws.first_of_kind("bookmarks").and_then(|id| ws.group_tabs(&id)));
    let files_group = run.read(cx, |ws, _| ws.first_of_kind("files").and_then(|id| ws.group_tabs(&id)));
    check.ok(
        "Bookmarks joins the Files group",
        group.as_ref().map(|g| &g.0) == files_group.as_ref().map(|g| &g.0),
        format!("{group:?} {files_group:?}"),
    );
    cx.update(|cx| {
        crate::shared_prefs::toggle_bookmark(&vault, "Course", cx);
        crate::shared_prefs::toggle_bookmark(&vault, "Welcome.md", cx);
    });
    run.frames(400, cx).await;
    check.ok("bookmarking adds rows in order", rows(cx) == ["Topic.md", "Course", "Welcome.md"], format!("{:?}", rows(cx)));
    // Read only by default: the Electron storage is untouched, and this
    // app's changes are in its own file.
    let stored = crate::tools::leveldb::read(&electron, &key).and_then(|(_, v)| v).unwrap_or_default();
    let value: serde_json::Value = serde_json::from_str(&stored).unwrap_or_default();
    let mirror = std::fs::read_dir(crate::vaults::support_dir().map(|d| d.join("explorer-prefs")).unwrap_or_default())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .any(|text| text.contains("Welcome.md") && text.contains("\"bookmark\""));
    check.ok(
        "by default the Electron storage is only read",
        value["bookmarks"] == serde_json::json!(["Topic.md"]) && !cx.update(|_| crate::shared_prefs::write_back_enabled()),
        stored.clone(),
    );
    check.ok("this app's changes are kept in its own file", mirror, "no operations in explorer-prefs");
    run.shot_pane("bookmarks", Some("bookmarks"), cx);
    cx.update(|cx| crate::shared_prefs::toggle_bookmark(&vault, "Topic.md", cx));
    run.frames(200, cx).await;
    check.ok("removing a bookmark drops its row", rows(cx) == ["Course", "Welcome.md"], format!("{:?}", rows(cx)));
    // A change in the Electron app (its scratch storage written, as it
    // would) is followed, with this app's changes replayed over it.
    let mut changed: serde_json::Value =
        serde_json::from_str(&crate::tools::leveldb::read(&electron, &key).and_then(|(_, v)| v).unwrap_or_default()).unwrap_or_default();
    changed["bookmarks"] = serde_json::json!(["Topic.md", "Japanese history.md"]);
    let _ = crate::tools::leveldb::write(&electron, &key, &changed.to_string(), None);
    let followed = run.until(6000, cx, |_, cx| rows(cx).iter().any(|p| p == "Japanese history.md")).await;
    check.ok(
        "a bookmark added in the Electron app appears over this app's",
        followed.is_some() && rows(cx) == ["Japanese history.md", "Course", "Welcome.md"],
        format!("{:?}", rows(cx)),
    );
    // Opt in: the merged lists are written to the (scratch) Electron storage,
    // its other keys kept, after a backup.
    cx.update(|cx| crate::shared_prefs::set_write_back(true, cx));
    run.frames(1000, cx).await;
    let stored = crate::tools::leveldb::read(&electron, &key).and_then(|(_, v)| v).unwrap_or_default();
    let value: serde_json::Value = serde_json::from_str(&stored).unwrap_or_default();
    let backup = crate::vaults::support_dir().is_some_and(|d| d.join("electron-local-storage-backup/CURRENT").is_file());
    check.ok(
        "with sharing on, changes reach the Electron storage",
        value["bookmarks"] == serde_json::json!(["Japanese history.md", "Course", "Welcome.md"])
            && value["sort"] == "modified-desc"
            && value["expanded"] == serde_json::json!(["Course"])
            && backup,
        format!("{stored} backup {backup}"),
    );
    cx.update(|cx| crate::shared_prefs::set_write_back(false, cx));
    // A click opens the note.
    cx.update(|cx| bookmarks.update(cx, |b, cx| b.open_for_test("Japanese history.md", cx)));
    run.frames(200, cx).await;
    let (_, _, resource) = run.active(cx);
    check.ok("a bookmark opens its note", resource.as_deref() == Some("Japanese history.md"), format!("{resource:?}"));

    // Recent files: the documents shown, newest first.
    run.open_note(cx, "Topic.md");
    run.frames(150, cx).await;
    run.open_note(cx, "Course/Japanese.md");
    run.frames(150, cx).await;
    run.open_tool(cx, "recent", Default::default());
    run.frames(300, cx).await;
    let Some(ToolView::Saved(recent)) = run.tool(cx, "recent") else {
        check.ok("a Recent files pane", false, "none");
        return;
    };
    let recent_rows = cx.update(|cx| recent.update(cx, |r, cx| r.rows(cx).into_iter().map(|r| r.path).collect::<Vec<_>>()));
    check.ok(
        "Recent files lists opened documents, newest first",
        recent_rows.first().map(String::as_str) == Some("Course/Japanese.md") && recent_rows.get(1).map(String::as_str) == Some("Topic.md"),
        format!("{recent_rows:?}"),
    );
    run.shot_pane("recent", Some("recent"), cx);
}

async fn activity(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let mut state = serde_json::Map::new();
    state.insert("mode".into(), "edited".into());
    let id = run.open_tool(cx, "activity", state).unwrap_or_default();
    run.frames(300, cx).await;
    let doc_group = run.read(cx, |ws, _| ws.group_tabs(&id).map(|g| g.1.iter().any(|v| ws.pane(v).is_some_and(|p| p.kind == "note"))));
    check.ok("Recent notes opens among the documents", doc_group == Some(true), format!("{doc_group:?}"));
    let Some(ToolView::Activity(pane)) = run.tool(cx, "activity") else {
        check.ok("an Activity pane", false, "none");
        return;
    };
    let result = |cx: &mut AsyncApp| cx.update(|cx| pane.read(cx).result_for_test().cloned());
    run.until(3000, cx, |_, cx| result(cx).is_some()).await;
    let first = result(cx);
    let top = first.as_ref().and_then(|r| r.rows.first().and_then(|row| row.path.clone()));
    check.ok(
        "Recently edited lists the newest edit first",
        first.as_ref().is_some_and(|r| r.rows.len() == 25 && r.pages >= 2) && top.as_deref() != Some("Notes/note-00.md"),
        format!("{top:?} {:?}", first.as_ref().map(|r| (r.total, r.pages))),
    );
    run.shot_pane("activity", Some("activity"), cx);
    cx.update(|cx| pane.update(cx, |p, cx| p.set_page_for_test(1, cx)));
    run.until(2000, cx, |_, cx| result(cx).is_some_and(|r| r.page == 1)).await;
    check.ok("pages turn", result(cx).is_some_and(|r| r.page == 1 && !r.rows.is_empty()), format!("{:?}", result(cx).map(|r| r.page)));
    run.act(cx, |ws, window, cx| {
        if let Some(ToolView::Activity(view)) = ws.first_of_kind("activity").and_then(|id| ws.tool(&id)) {
            view.update(cx, |view, cx| view.type_query("note-07", window, cx));
        }
    });
    run.until(2000, cx, |_, cx| result(cx).is_some_and(|r| r.total == 1)).await;
    check.ok(
        "the filter matches names and folders before paging",
        result(cx).is_some_and(|r| r.total == 1 && r.page == 0),
        format!("{:?}", result(cx).map(|r| (r.total, r.page))),
    );
    cx.update(|cx| pane.update(cx, |p, cx| p.set_mode_for_test(note_model::activity::ActivityMode::Created, cx)));
    run.frames(150, cx).await;

    // References.
    let mut state = serde_json::Map::new();
    state.insert("mode".into(), "popular".into());
    run.open_tool(cx, "references", state);
    run.frames(300, cx).await;
    let Some(ToolView::Activity(refs)) = run.tool(cx, "references") else {
        check.ok("a References pane", false, "none");
        return;
    };
    let refs_result = |cx: &mut AsyncApp| cx.update(|cx| refs.read(cx).result_for_test().cloned());
    run.until(3000, cx, |_, cx| refs_result(cx).is_some()).await;
    let rows: Vec<(String, usize, usize, bool)> = refs_result(cx)
        .map(|r| r.rows.iter().map(|row| (row.title.clone(), row.count, row.sources, row.tag)).collect())
        .unwrap_or_default();
    check.ok(
        "Most referenced counts links and tags together",
        rows.first().is_some_and(|r| r.0 == "Topic" && r.1 == 5 && r.2 == 3 && r.3),
        format!("{rows:?}"),
    );
    run.shot_pane("references", Some("references"), cx);
    cx.update(|cx| refs.update(cx, |p, cx| p.set_filter_for_test(note_model::activity::ActivityFilter::Tags, cx)));
    run.until(2000, cx, |_, cx| refs_result(cx).is_some_and(|r| r.rows.iter().all(|row| row.tag))).await;
    let tags: Vec<String> = refs_result(cx).map(|r| r.rows.iter().map(|row| row.title.clone()).collect()).unwrap_or_default();
    check.ok(
        "Tags lists tags, including ones with no note",
        tags.contains(&"Topic".to_owned()) && tags.contains(&"NewTag".to_owned()),
        format!("{tags:?}"),
    );
    cx.update(|cx| refs.update(cx, |p, cx| p.open_row_for_test("NewTag", cx)));
    run.frames(400, cx).await;
    let (_, _, resource) = run.active(cx);
    check.ok(
        "a tag with no note opens a new page",
        run.vault.join("Inbox/NewTag.md").is_file() && resource.as_deref() == Some("Inbox/NewTag.md"),
        format!("{resource:?}"),
    );
    cx.update(|cx| refs.update(cx, |p, cx| p.set_mode_for_test(note_model::activity::ActivityMode::Referenced, cx)));
    run.until(2000, cx, |_, cx| refs_result(cx).is_some()).await;
    run.frames(100, cx).await;
    run.shot_pane("recent-references", Some("references"), cx);
}

async fn outline(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let note = run.open_note(cx, "Course/Japanese.md").unwrap_or_default();
    run.frames(200, cx).await;
    let id = run.open_tool(cx, "outline", Default::default()).unwrap_or_default();
    run.frames(300, cx).await;
    let Some(ToolView::Outline(outline)) = run.tool(cx, "outline") else {
        check.ok("an Outline pane", false, "none");
        return;
    };
    let rect = run.read(cx, |ws, _| ws.group_tabs(&id).and_then(|g| ws.tool_group_rect(&g.0)));
    let width = run.read(cx, |ws, _| ws.layout_width());
    check.ok(
        "Outline docks at the right edge, 300 px",
        rect.is_some_and(|(x, _, w, _)| (w - 300.).abs() < 2. && (x + w - width).abs() < 2.),
        format!("{rect:?} of {width}"),
    );
    let rows = |cx: &mut AsyncApp| cx.update(|cx| outline.read(cx).rows_for_test());
    let titles: Vec<(String, usize)> = rows(cx).into_iter().map(|(t, d, _)| (t, d)).collect();
    check.ok(
        "Outline lists the headings as a tree",
        titles == [("Lesson".into(), 0), ("Grammar".into(), 1), ("Wa and ga".into(), 2), ("Vocabulary".into(), 1), ("Review".into(), 0)],
        format!("{titles:?}"),
    );
    check.ok("the first section is current", rows(cx).first().is_some_and(|r| r.2), format!("{:?}", rows(cx)));
    run.shot_pane("outline", Some("outline"), cx);
    // A click keeps focus in the outline; the editor shows the heading.
    let target = cx.update(|cx| outline.read(cx).heading_from_for_test("Grammar")).unwrap_or(0);
    let bounds = cx.update(|cx| outline.read(cx).row_bounds_for_test("Grammar"));
    if let Some(b) = bounds {
        let (x, y) = (f64::from(f32::from(b.left() + px(60.))), f64::from(f32::from(b.top() + px(10.))));
        mac::send_mouse(run.ns(), mac::MouseKind::Down, x, y);
        mac::send_mouse(run.ns(), mac::MouseKind::Up, x, y);
        run.draw();
    }
    run.frames(200, cx).await;
    let caret = run.read(cx, |ws, cx| ws.note_view(&note).map(|n| n.read(cx).editor().read(cx).selection_for_test().1));
    let focus_kept = run.with_window(cx, |window, cx| outline.read(cx).focus_handle.is_focused(window)).unwrap_or(false);
    check.ok(
        "a click shows the heading and keeps the outline's focus",
        bounds.is_some() && caret == Some(target as u32) && focus_kept,
        format!("{bounds:?} caret {caret:?} want {target}, focus {focus_kept}"),
    );
    // ↓ then Enter: the next heading, and the editor takes focus.
    run.key(125, "\u{F701}", 0);
    run.key(36, "\r", 0);
    run.frames(200, cx).await;
    let next = cx.update(|cx| outline.read(cx).heading_from_for_test("Wa and ga")).unwrap_or(0);
    let caret = run.read(cx, |ws, cx| ws.note_view(&note).map(|n| n.read(cx).editor().read(cx).selection_for_test().1));
    let editor_focused = run.with_window(cx, |window, cx| {
        let ws = run.workspace.read(cx);
        ws.note_view(&note).is_some_and(|n| n.read(cx).editor().read(cx).focus_handle(cx).is_focused(window))
    });
    check.ok(
        "↓ and Enter jump and focus the editor",
        caret == Some(next as u32) && editor_focused == Some(true),
        format!("caret {caret:?} want {next}, focus {editor_focused:?}"),
    );
    // Depth, folding, search.
    cx.update(|cx| outline.update(cx, |o, cx| o.set_level_for_test(2, cx)));
    let titles: Vec<String> = rows(cx).into_iter().map(|(t, _, _)| t).collect();
    check.ok("depth 2 hides deeper headings", titles == ["Lesson", "Grammar", "Vocabulary", "Review"], format!("{titles:?}"));
    run.frames(60, cx).await;
    run.shot_pane("outline-depth", Some("outline"), cx);
    // The depth bar under the pointer: a press at the first dot's right
    // neighbour sets depth 1.
    let bar = cx.update(|cx| outline.read(cx).depth_bounds_for_test());
    let (x, y) = (
        f64::from(f32::from(bar.left())) + 4. + f64::from(f32::from(bar.size.width) - 8.) / 6.,
        f64::from(f32::from(bar.top() + bar.size.height / 2.)),
    );
    mac::send_mouse(run.ns(), mac::MouseKind::Down, x, y);
    mac::send_mouse(run.ns(), mac::MouseKind::Up, x, y);
    run.frames(100, cx).await;
    let level = cx.update(|cx| outline.read(cx).level_for_test());
    let titles: Vec<String> = rows(cx).into_iter().map(|(t, _, _)| t).collect();
    check.ok("a press on the depth bar picks its dot", level == 1 && titles == ["Lesson", "Review"], format!("level {level}, {titles:?}"));
    cx.update(|cx| outline.update(cx, |o, cx| o.set_level_for_test(2, cx)));
    cx.update(|cx| outline.update(cx, |o, cx| o.toggle_for_test("Lesson", cx)));
    let titles: Vec<String> = rows(cx).into_iter().map(|(t, _, _)| t).collect();
    check.ok("folding by hand resets the depth", titles == ["Lesson", "Review"], format!("{titles:?}"));
    cx.update(|cx| outline.update(cx, |o, cx| o.toggle_for_test("Lesson", cx)));
    run.act(cx, |ws, window, cx| {
        if let Some(ToolView::Outline(view)) = ws.first_of_kind("outline").and_then(|id| ws.tool(&id)) {
            view.update(cx, |view, cx| view.search_for_test("wa", window, cx));
        }
    });
    let titles: Vec<String> = rows(cx).into_iter().map(|(t, _, _)| t).collect();
    check.ok("search keeps ancestors", titles == ["Lesson", "Grammar", "Wa and ga"], format!("{titles:?}"));
    run.act(cx, |ws, window, cx| {
        if let Some(ToolView::Outline(view)) = ws.first_of_kind("outline").and_then(|id| ws.tool(&id)) {
            view.update(cx, |view, cx| view.search_for_test("", window, cx));
        }
    });
    // Following another note, and its scroll.
    let long = run.open_note(cx, "Long.md").unwrap_or_default();
    run.frames(400, cx).await;
    let titles: Vec<String> = rows(cx).into_iter().map(|(t, _, _)| t).collect();
    check.ok(
        "the outline follows the note shown",
        titles.len() == 101 && titles.first().map(String::as_str) == Some("Welcome"),
        format!("{} rows", titles.len()),
    );
    let section = cx.update(|cx| outline.read(cx).heading_from_for_test("Section 40")).unwrap_or(0);
    run.act(cx, |ws, window, cx| {
        if let Some(note) = ws.note_view(&long) {
            let editor = note.read(cx).editor();
            editor.update(cx, |e, cx| e.navigate_to(section as u32, window, cx));
        }
    });
    run.frames(400, cx).await;
    let current: Option<String> = rows(cx).into_iter().find(|r| r.2).map(|r| r.0);
    let (scroll, top) = run
        .read(cx, |ws, cx| {
            ws.note_view(&long).map(|n| {
                let e = n.read(cx).editor();
                let e = e.read(cx);
                (f32::from(e.scroll_y()), e.top_position())
            })
        })
        .unwrap_or_default();
    let position = cx.update(|cx| outline.read(cx).position_for_test());
    check.ok(
        "the current section follows the editor's scroll",
        current.as_deref() == Some("Section 40"),
        format!("{current:?}: scroll {scroll}, top {top}, outline {position}, section at {section}"),
    );
    run.shot("outline-long", cx);
}

async fn calendar(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let vault = run.vault.clone();
    let yesterday = day_offset(-1);
    let id = run.open_tool(cx, "calendar", Default::default()).unwrap_or_default();
    run.frames(300, cx).await;
    let outline_group = run.read(cx, |ws, _| ws.first_of_kind("outline").and_then(|o| ws.group_tabs(&o)).map(|g| g.0));
    let calendar_group = run.read(cx, |ws, _| ws.group_tabs(&id).map(|g| g.0));
    check.ok(
        "Calendar joins the Outline's group",
        outline_group.is_some() && outline_group == calendar_group,
        format!("{outline_group:?} {calendar_group:?}"),
    );
    let Some(ToolView::Calendar(calendar)) = run.tool(cx, "calendar") else {
        check.ok("a Calendar pane", false, "none");
        return;
    };
    let days = |cx: &mut AsyncApp| cx.update(|cx| calendar.read(cx).days_for_test());
    let today = day_offset(0);
    let shown = days(cx);
    check.ok(
        "today and the notes' dots show",
        shown.iter().any(|d| d.0 == today && d.1 && d.3) && shown.iter().any(|d| d.0 == yesterday && d.3),
        format!("{:?}", shown.iter().filter(|d| d.1 || d.3).collect::<Vec<_>>()),
    );
    // Opening yesterday's note: the day is the followed one.
    run.act(cx, |ws, window, cx| {
        if let Some(ToolView::Calendar(view)) = ws.first_of_kind("calendar").and_then(|id| ws.tool(&id)) {
            let day = day_offset(-1);
            view.update(cx, |view, cx| view.choose_for_test(&day, window, cx));
        }
    });
    run.frames(300, cx).await;
    let (_, _, resource) = run.active(cx);
    let selected = days(cx).into_iter().find(|d| d.2).map(|d| d.0);
    check.ok(
        "a day opens its note, which becomes the selected day",
        resource.as_deref() == Some(format!("Journal/{yesterday}.md").as_str()) && selected.as_deref() == Some(yesterday.as_str()),
        format!("{resource:?} {selected:?}"),
    );
    run.act(cx, |ws, window, cx| {
        if let Some(ToolView::Calendar(view)) = ws.first_of_kind("calendar").and_then(|id| ws.tool(&id)) {
            view.update(cx, |view, cx| view.focus_grid(window, cx));
        }
    });
    run.frames(100, cx).await;
    run.shot_pane("calendar", Some("calendar"), cx);
    // A missing day asks first.
    let missing = day_offset(-2);
    run.act(cx, |ws, window, cx| {
        if let Some(ToolView::Calendar(view)) = ws.first_of_kind("calendar").and_then(|id| ws.tool(&id)) {
            view.update(cx, |view, cx| view.choose_for_test(&missing, window, cx));
        }
    });
    run.frames(200, cx).await;
    let asking = run.with_window(cx, |window, cx| gpui_kit::component::WindowExt::has_active_dialog(window, cx)).unwrap_or(false);
    check.ok(
        "a missing day asks before creating",
        asking && !vault.join(format!("Journal/{missing}.md")).exists(),
        format!("dialog {asking}"),
    );
    run.shot("calendar-confirm", cx);
    run.with_window(cx, |window, cx| gpui_kit::component::WindowExt::close_dialog(window, cx));
    run.frames(100, cx).await;
    // Without confirmation, and with weeks from Monday.
    let settings = vault.join(".second-brain/settings.md");
    let text = std::fs::read_to_string(&settings).unwrap_or_default().replacen(
        "---\ninbox",
        "---\ncalendarConfirmCreate: false\ncalendarWeekStart: monday\ninbox",
        1,
    );
    let _ = std::fs::write(&settings, text);
    let read = run.until(5000, cx, |_, cx| cx.update(|cx| !calendar.read(cx).settings_for_test().confirm)).await;
    check.ok(
        "Settings → Calendar keys apply",
        read.is_some() && cx.update(|cx| calendar.read(cx).settings_for_test().monday),
        format!("{:?}", cx.update(|cx| calendar.read(cx).settings_for_test())),
    );
    let first_column = days(cx).first().map(|d| d.0.clone()).unwrap_or_default();
    let monday = chrono::NaiveDate::parse_from_str(&first_column, "%Y-%m-%d")
        .map(|d| chrono::Datelike::weekday(&d) == chrono::Weekday::Mon)
        .unwrap_or(false);
    check.ok("weeks start on Monday", monday, first_column);
    run.act(cx, |ws, window, cx| {
        if let Some(ToolView::Calendar(view)) = ws.first_of_kind("calendar").and_then(|id| ws.tool(&id)) {
            view.update(cx, |view, cx| view.choose_for_test(&missing, window, cx));
        }
    });
    let created = run.until(3000, cx, |run, cx| run.active(cx).2.as_deref() == Some(format!("Journal/{missing}.md").as_str())).await;
    check.ok(
        "without confirmation a day's note is created and opened",
        created.is_some() && vault.join(format!("Journal/{missing}.md")).is_file(),
        format!("{:?}", run.active(cx).2),
    );
    // Keys: Page Up moves a month back; arrows move days.
    run.act(cx, |ws, window, cx| {
        if let Some(ToolView::Calendar(view)) = ws.first_of_kind("calendar").and_then(|id| ws.tool(&id)) {
            view.update(cx, |view, cx| view.focus_grid(window, cx));
        }
    });
    let before = cx.update(|cx| calendar.read(cx).month_for_test());
    run.key(116, "\u{F72C}", 0);
    run.frames(80, cx).await;
    let after = cx.update(|cx| calendar.read(cx).month_for_test());
    run.key(124, "\u{F703}", 0);
    run.frames(60, cx).await;
    let focused = cx.update(|cx| calendar.read(cx).focused_for_test());
    check.ok(
        "Page Up and → move the focused day",
        after != before && focused.ends_with("-02"),
        format!("{before} → {after}, focused {focused}"),
    );
    run.shot("calendar-monday", cx);
}

async fn perf(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let vault = run.vault.clone();
    let started = Instant::now();
    run.open_tool(cx, "search", Default::default());
    let scan = wait_index(run, cx).await;
    let notes = cx.update(|cx| crate::tools::index::IndexService::of(&vault, cx).read(cx).last);
    check.ok("first scan of the generated vault", scan.is_some() && notes.notes >= 3840, format!("{notes:?}"));
    log::info!(
        "tools perf: first scan {} notes in {:.0} ms (index {:.0} ms)",
        notes.notes,
        started.elapsed().as_secs_f64() * 1000.,
        notes.elapsed_ms
    );
    let index = cx.update(|cx| crate::tools::index::IndexService::of(&vault, cx).read(cx).index.clone());
    let mut idle = Vec::new();
    for _ in 0..3 {
        idle.push(index.refresh().elapsed_ms);
    }
    idle.sort_by(f64::total_cmp);
    log::info!("tools perf: idle refresh {:.1} ms (median of 3)", idle[1]);
    let Some(search) = run.search(cx) else { return };
    let mut first_pages = Vec::new();
    for query in ["memory", "spaced review", "note 3", "kanji practice habit", "zz", "the"] {
        let started = Instant::now();
        let raw = index.search_with_drafts(query, "", 100, Default::default(), &[]);
        let raw_ms = started.elapsed().as_secs_f64() * 1000.;
        run.act(cx, |ws, window, cx| {
            if let Some(ToolView::Search(view)) = ws.first_of_kind("search").and_then(|id| ws.tool(&id)) {
                view.update(cx, |view, cx| view.type_query(query, window, cx));
            }
        });
        let typed = Instant::now();
        let shown = run.until(3000, cx, |_, cx| cx.update(|cx| search.read(cx).ready_for_test())).await;
        run.draw();
        let drawn = typed.elapsed().as_secs_f64() * 1000.;
        first_pages.push(drawn);
        log::info!(
            "tools perf: {query:?}: {} pages, {} blocks; index {raw_ms:.1} ms; typed to drawn {drawn:.1} ms ({:?})",
            raw.page_count,
            raw.block_count,
            shown
        );
    }
    first_pages.sort_by(f64::total_cmp);
    let worst = first_pages.last().copied().unwrap_or(f64::MAX);
    check.ok("first page within 50 ms of typing (3,840 notes)", worst < 50., format!("{first_pages:?}"));
    run.shot("perf-search", cx);
    // Editor latency with Search and Outline open.
    let long = run.open_note(cx, "Long.md").unwrap_or_default();
    run.frames(300, cx).await;
    run.open_tool(cx, "outline", Default::default());
    run.act(cx, |ws, window, cx| {
        if let Some(ToolView::Search(view)) = ws.first_of_kind("search").and_then(|id| ws.tool(&id)) {
            view.update(cx, |view, cx| view.type_query("observation", window, cx));
        }
    });
    run.frames(500, cx).await;
    run.act(cx, |ws, window, cx| ws.activate(&long, true, window, cx));
    run.frames(300, cx).await;
    run.shot("perf-latency", cx);
    let Some(note) = run.read(cx, |ws, _| ws.note_view(&long)) else { return };
    // SAFETY: the check runs on the main thread; nothing else reads it now.
    unsafe { std::env::set_var("NOTOLIBRA_EDITOR_FILE", vault.join("Long.md")) };
    let capture = run.dir.join(format!("{}-latency.png", run.stem));
    crate::capture::editor_latency(note, run.window, &capture, cx).await;
}

/// Bookmarks shared with a scratch Electron profile under /tmp
/// (`archive/electron/scripts/native-editor/capture-electron-tools.mjs` with `NATIVE_APP`):
/// reads the bookmarks its explorer menu made, then adds one.
async fn interop(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let vault = run.vault.clone();
    cx.update(|cx| crate::shared_prefs::sync(&vault, cx));
    run.frames(1500, cx).await;
    let saved = cx.update(|cx| crate::shared_prefs::saved(&vault, cx));
    log::info!("tools: interop read bookmarks {:?}, recent {:?}", saved.bookmarks, saved.recent);
    check.ok(
        "the Electron app's bookmarks are read",
        saved.bookmarks.iter().any(|b| b == "Course") && saved.bookmarks.iter().any(|b| b == "Welcome.md"),
        format!("{:?}", saved.bookmarks),
    );
    // Writing back is opt-in; the script's profile is a scratch copy under /tmp.
    cx.update(|cx| crate::shared_prefs::set_write_back(true, cx));
    cx.update(|cx| crate::shared_prefs::toggle_bookmark(&vault, "Japanese history.md", cx));
    run.frames(1500, cx).await;
    let electron = PathBuf::from(std::env::var_os("NOTOLIBRA_ELECTRON_STORAGE").unwrap_or_default());
    let key = format!("explorer:{}", vault.canonicalize().unwrap_or_else(|_| vault.clone()).to_string_lossy());
    let stored = crate::tools::leveldb::read(&electron, &key).and_then(|(_, v)| v).unwrap_or_default();
    log::info!("tools: interop wrote {stored}");
    check.ok("a bookmark added here is written to the Electron storage", stored.contains("Japanese history.md"), stored.clone());
}

/// The editor latency run on the same note with no tool pane open, to
/// compare with `perf`'s run beside Search and Outline.
async fn latency_base(run: &Run, cx: &mut AsyncApp) {
    let vault = run.vault.clone();
    let long = run.open_note(cx, "Long.md").unwrap_or_default();
    run.act(cx, |ws, window, cx| ws.activate(&long, true, window, cx));
    run.frames(500, cx).await;
    let Some(note) = run.read(cx, |ws, _| ws.note_view(&long)) else { return };
    // SAFETY: the check runs on the main thread; nothing else reads it now.
    unsafe { std::env::set_var("NOTOLIBRA_EDITOR_FILE", vault.join("Long.md")) };
    let capture = run.dir.join(format!("{}-latency-base.png", run.stem));
    crate::capture::editor_latency(note, run.window, &capture, cx).await;
}

/// Typing right after renaming the open note (Macklin, October 28, 2026:
/// renaming a note and editing while it saves "occasionally" lags). Opens
/// `NOTOLIBRA_RENAME_NOTE` (default `Notes 3/Other 3.md`, the large vault's
/// typical note), types, renames it, and keeps typing every 35 ms for three
/// seconds. Logs each keystroke's work (key to drawn frame) and the main
/// thread's stalls between keystrokes (how late each one starts).
async fn rename_latency(run: &Run, cx: &mut AsyncApp) {
    let note_path = std::env::var("NOTOLIBRA_RENAME_NOTE").unwrap_or_else(|_| "Notes 3/Other 3.md".into());
    let Some(id) = run.open_note(cx, &note_path) else {
        log::error!("rename latency: cannot open {note_path}");
        return;
    };
    run.act(cx, |ws, window, cx| ws.activate(&id, true, window, cx));
    run.frames(1500, cx).await;
    let Some(note) = run.read(cx, |ws, _| ws.note_view(&id)) else { return };
    let editor = cx.update(|cx| note.read(cx).editor());
    run.with_window(cx, |window, cx| {
        let handle = editor.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        editor.update(cx, |editor, cx| editor.place_caret_for_test(editor.text().find('\n').unwrap_or(0) as u32, cx));
    });
    run.frames(300, cx).await;
    let xs_before = cx.update(|cx| editor.read(cx).text().matches('x').count());
    let stem = std::path::Path::new(&note_path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let type_for = async |label: &str, keys: usize, cx: &mut AsyncApp| {
        let (mut work, mut late) = (Vec::new(), Vec::new());
        let mut next = Instant::now();
        for k in 0..keys {
            let start = Instant::now();
            late.push(start.saturating_duration_since(next).as_secs_f64() * 1000.);
            run.type_text(if k % 6 == 5 { " " } else { "x" });
            work.push(start.elapsed().as_secs_f64() * 1000.);
            next = start + Duration::from_millis(35);
            let left = next.saturating_duration_since(Instant::now());
            run.wait(left.as_millis() as u64, cx).await;
        }
        let summary = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            let pct = |q: f64| v[((v.len() - 1) as f64 * q) as usize];
            format!("p50 {:.1} p95 {:.1} max {:.1} ms", pct(0.5), pct(0.95), pct(1.))
        };
        let worst: Vec<String> = late.iter().enumerate().filter(|(_, l)| **l > 20.).map(|(i, l)| format!("#{i} +{l:.0}")).collect();
        log::info!(
            "rename latency: {label}: {keys} keys; work {}; stalls {}; stalled keys {worst:?}",
            summary(&mut work),
            summary(&mut late)
        );
    };
    type_for("before", 30, cx).await;
    let renamed = format!("{stem} renamed");
    let started = Instant::now();
    run.with_window(cx, |window, cx| note.update(cx, |note, cx| note.rename_for_test(&renamed, window, cx)));
    log::info!("rename latency: rename call {:.1} ms", started.elapsed().as_secs_f64() * 1000.);
    run.draw();
    // The first keystrokes land while the rename runs.
    type_for("after", 90, cx).await;
    log::info!("rename latency: still renaming after the keys: {}", cx.update(|cx| note.read(cx).renaming_for_test()));
    type_for("later", 30, cx).await;
    run.wait(2500, cx).await;
    let moved = run.vault.join(&note_path).with_file_name(format!("{renamed}.md"));
    let text = cx.update(|cx| editor.read(cx).text().to_owned());
    let saved = std::fs::read_to_string(&moved).unwrap_or_default();
    log::info!(
        "rename latency: old file gone {}, every keystroke saved to the new file {}",
        !run.vault.join(&note_path).exists(),
        saved.ends_with(&text) && text.matches('x').count() == xs_before + 150 - 25,
    );
}

/// The first of two runs: every tool open with state to restore.
async fn persist(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    run.open_note(cx, "Course/Japanese.md");
    let mut search = serde_json::Map::new();
    search.insert("query".into(), "japanese".into());
    search.insert(
        "searchFilters".into(),
        serde_json::json!({ "kind": "blocks", "caseSensitive": false, "wholeWord": true, "exactPhrase": false }),
    );
    run.open_tool(cx, "search", search);
    run.open_tool(cx, "bookmarks", Default::default());
    run.open_tool(cx, "recent", Default::default());
    let mut refs = serde_json::Map::new();
    refs.insert("mode".into(), "referenced".into());
    refs.insert("filter".into(), "tags".into());
    run.open_tool(cx, "references", refs);
    run.open_tool(cx, "activity", Default::default());
    run.open_tool(cx, "outline", Default::default());
    run.open_tool(cx, "calendar", Default::default());
    run.frames(300, cx).await;
    if let Some(ToolView::Outline(outline)) = run.tool(cx, "outline") {
        cx.update(|cx| outline.update(cx, |o, cx| o.set_level_for_test(2, cx)));
    }
    if let Some(ToolView::Calendar(calendar)) = run.tool(cx, "calendar") {
        cx.update(|cx| calendar.update(cx, |c, cx| c.shift_month_for_test(-2, cx)));
    }
    run.frames(400, cx).await;
    let month = run.tool(cx, "calendar").and_then(|t| match t {
        ToolView::Calendar(c) => Some(cx.update(|cx| c.read(cx).month_for_test())),
        _ => None,
    });
    let _ = std::fs::write(scratch_dir().join("month.txt"), month.unwrap_or_default());
    check.ok(
        "tools opened for the next run",
        run.read(cx, |ws, _| {
            ["search", "bookmarks", "recent", "references", "activity", "outline", "calendar"].iter().all(|k| ws.first_of_kind(k).is_some())
        }),
        "a tool is missing",
    );
}

/// The second run: each tool is back with its state.
async fn restore(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    run.frames(800, cx).await;
    let kinds = ["search", "bookmarks", "recent", "references", "activity", "outline", "calendar"];
    let present: Vec<&str> = kinds.iter().copied().filter(|k| run.read(cx, |ws, _| ws.first_of_kind(k).is_some())).collect();
    check.ok("every tool pane is restored", present.len() == kinds.len(), format!("{present:?}"));
    // Panes mount when shown.
    for kind in kinds {
        run.open_tool(cx, kind, Default::default());
        run.frames(120, cx).await;
    }
    if let Some(ToolView::Search(search)) = run.tool(cx, "search") {
        let (query, filters) = cx.update(|cx| (search.read(cx).query().to_owned(), search.read(cx).filters()));
        check.ok(
            "Search keeps its query and filters",
            query == "japanese" && filters.kind == note_model::search::ResultKind::Blocks && filters.whole_word,
            format!("{query:?} {filters:?}"),
        );
    }
    if let Some(ToolView::Activity(refs)) = run.tool(cx, "references") {
        let state = cx.update(|cx| refs.read(cx).state_for_test());
        check.ok(
            "References keeps its mode and filter",
            state.0 == note_model::activity::ActivityMode::Referenced && state.1 == note_model::activity::ActivityFilter::Tags,
            format!("{state:?}"),
        );
    }
    if let Some(ToolView::Outline(outline)) = run.tool(cx, "outline") {
        let level = cx.update(|cx| outline.read(cx).level_for_test());
        check.ok("Outline keeps its depth", level == 2, level);
    }
    if let Some(ToolView::Calendar(calendar)) = run.tool(cx, "calendar") {
        let month = cx.update(|cx| calendar.read(cx).month_for_test());
        let saved = std::fs::read_to_string(scratch_dir().join("month.txt")).unwrap_or_default();
        check.ok("Calendar keeps its month", !saved.is_empty() && month == saved, format!("{month} (saved {saved})"));
    }
}
