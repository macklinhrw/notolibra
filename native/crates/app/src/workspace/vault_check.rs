//! The vault switching check (`NOTOLIBRA_CAPTURE=<dir/name.png>
//! NOTOLIBRA_VAULT_TEST=1`), in a hidden window. Two scratch vaults are
//! made under the temporary folder ([`scratch_vaults`]), or under
//! `NOTOLIBRA_SUPPORT_DIR` when it is set, each with its own notes and theme;
//! the run's layouts and remembered vault live in its profile (or that
//! folder), so nothing real is opened, saved or remembered.
//!
//! The run opens Alpha, expands a folder, splits its note, and types into
//! it. It then:
//! - makes the note's file read-only and asks to open Beta through the
//!   menu's own path (`choose_vault`, with the folder chosen in place of
//!   the panel): the save fails, the switch stops with the Electron message;
//! - makes it writable again, types, and opens Beta: the edit is in Alpha's
//!   file, Beta's notes, theme and default layout show, Settings closed,
//!   Alpha's views are gone and Beta is remembered;
//! - checks that a view of Alpha still held neither saves nor watches, and
//!   that nothing writes into either vault meanwhile;
//! - closes Beta's page, opens Alpha again (its split, theme, expansion and
//!   saved edit come back) and Beta again (its layout without the page);
//! - reopens Beta (nothing changes), tries a missing folder (refused), and
//!   checks Reveal vault in Finder and New folder at vault root.
//!
//! `NOTOLIBRA_VAULT_TEST=restore`, with the same `NOTOLIBRA_SUPPORT_DIR` and
//! no `NOTOLIBRA_VAULT`, is a second launch: Beta opens again, with its
//! theme and layout. With Beta's folder removed first, the demo vault opens
//! instead, with the message, and Beta stays remembered.
//!
//! Each check logs `vaults: PASS` or `vaults: FAIL`, then a summary.

use super::{PaneContent, PaneWorkspace};
use crate::capture::mac;
use gpui_kit::*;
use note_model::palette::ThemeId;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Where the scratch vaults go.
fn scratch_dir() -> PathBuf {
    match std::env::var_os("NOTOLIBRA_SUPPORT_DIR") {
        Some(dir) => PathBuf::from(dir).join("vaults"),
        None => std::env::temp_dir().join(format!("notolibra-vault-test-{}", std::process::id())),
    }
}

/// Alpha's and Beta's folders (not created).
fn vault_paths() -> (PathBuf, PathBuf) {
    let dir = scratch_dir();
    (dir.join("Alpha vault"), dir.join("Beta vault"))
}

/// Writes both scratch vaults afresh and returns them.
pub fn scratch_vaults() -> (PathBuf, PathBuf) {
    let (a, b) = vault_paths();
    let files: [(&Path, &[(&str, &str)]); 2] = [
        (
            &a,
            &[
                ("Alpha.md", "# Alpha\n\nThe first vault's note.\n"),
                ("Sub/Deep.md", "# Deep\n\nA note in a folder.\n"),
                (".second-brain/settings.md", "---\ntheme: gruvbox\n---\n"),
            ],
        ),
        (&b, &[("Beta.md", "# Beta\n\nThe second vault's note.\n"), (".second-brain/settings.md", "---\ntheme: solarized\n---\n")]),
    ];
    for (vault, notes) in files {
        let _ = std::fs::remove_dir_all(vault);
        for (name, text) in notes {
            let path = vault.join(name);
            let _ = std::fs::create_dir_all(path.parent().unwrap());
            let _ = std::fs::write(path, text);
        }
    }
    (a, b)
}

struct Check {
    passed: usize,
    failed: Vec<String>,
}

impl Check {
    fn ok(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        if ok {
            self.passed += 1;
            log::info!("vaults: PASS {name}");
        } else {
            log::error!("vaults: FAIL {name}: {detail}");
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

    /// Frames for `ms`, so motion and deferred work settle.
    async fn frames(&self, ms: u64, cx: &mut AsyncApp) {
        for _ in 0..ms / 16 {
            let _ = cx.update(|cx| self.workspace.update(cx, |_, cx| cx.notify()));
            self.draw();
            self.wait(16, cx).await;
        }
    }

    fn shot(&self, name: &str) {
        self.draw();
        let file = self.dir.join(format!("{}-{name}.png", self.stem));
        match mac::save_window_png(self.ns(), &file) {
            Ok(()) => log::info!("vaults: saved {}", file.display()),
            Err(error) => log::error!("vaults: cannot save {}: {error:#}", file.display()),
        }
    }

    fn read<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&PaneWorkspace, &App) -> R) -> R {
        cx.update(|cx| f(self.workspace.read(cx), cx))
    }

    fn act<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut PaneWorkspace, &mut Window, &mut Context<PaneWorkspace>) -> R) -> Option<R> {
        let workspace = self.workspace.clone();
        self.window.update(cx, |_, window, cx| workspace.update(cx, |ws, cx| f(ws, window, cx))).ok()
    }

    /// Open vault… as the menu runs it, with `folder` chosen.
    fn choose(&self, cx: &mut AsyncApp, folder: &Path) {
        let folder = folder.to_owned();
        self.act(cx, |ws, window, cx| {
            ws.set_vault_choice_for_check(folder);
            ws.choose_vault(window, cx);
        });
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

    /// Puts the caret at the end of a note pane's text and focuses it.
    fn caret_at_end(&self, cx: &mut AsyncApp, pane: &str) {
        let pane = pane.to_owned();
        self.act(cx, |ws, window, cx| {
            ws.activate(&pane, true, window, cx);
            if let Some(PaneContent::Note(note)) = ws.contents.get(&pane) {
                let editor = note.read(cx).editor();
                let end = editor.read(cx).text().len() as u32;
                editor.update(cx, |editor, cx| editor.place_caret_for_test(end, cx));
            }
        });
        self.draw();
    }
}

/// What the check compares of a workspace.
impl PaneWorkspace {
    /// Each group's tab titles, in tree order.
    fn group_titles(&self) -> Vec<Vec<String>> {
        self.layout.groups().iter().map(|g| g.views.iter().map(|v| self.title(v).title.to_string()).collect()).collect()
    }

    fn panes_of(&self, kind: &str) -> Vec<String> {
        self.ordered_panes().into_iter().filter(|id| self.layout.panels[id].kind == kind).collect()
    }

    fn note_pane(&self, id: &str) -> Option<Entity<crate::note_pane::NotePane>> {
        match self.contents.get(id) {
            Some(PaneContent::Note(note)) => Some(note.clone()),
            _ => None,
        }
    }

    fn files_view(&self) -> Option<Entity<crate::explorer::Explorer>> {
        self.contents.values().find_map(|content| match content {
            PaneContent::Files(explorer) => Some(explorer.clone()),
            _ => None,
        })
    }

    fn status_text(&self) -> String {
        self.status.as_ref().map(|(text, _)| text.to_string()).unwrap_or_default()
    }
}

/// Every file under `root` with its bytes and modification time.
fn snapshot(root: &Path) -> BTreeMap<String, (Vec<u8>, Option<std::time::SystemTime>)> {
    fn walk(dir: &Path, root: &Path, out: &mut BTreeMap<String, (Vec<u8>, Option<std::time::SystemTime>)>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, root, out);
            } else {
                let relative = path.strip_prefix(root).unwrap().to_string_lossy().into_owned();
                let modified = entry.metadata().ok().and_then(|m| m.modified().ok());
                out.insert(relative, (std::fs::read(&path).unwrap_or_default(), modified));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn theme(cx: &mut AsyncApp) -> ThemeId {
    cx.update(|cx| crate::appearance::settings(cx).theme)
}

fn settings_open(run: &Run, cx: &mut AsyncApp) -> bool {
    run.window.update(cx, |_, window, cx| crate::settings_dialog::dialog_in(window, cx).is_some()).unwrap_or(false)
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(ns) = window.update(cx, |_, window, _| mac::ns_window(window).map(|p| p as usize)).ok().flatten() else {
        log::error!("vaults: no window");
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
    run.frames(800, cx).await;
    let restore = std::env::var("NOTOLIBRA_VAULT_TEST").is_ok_and(|step| step == "restore");
    if restore {
        restored(&run, &mut check, cx).await;
    } else {
        switching(&run, &mut check, cx).await;
    }
    log::info!("vaults: {} passed, {} failed {:?}", check.passed, check.failed.len(), check.failed);
    // A run without a shared folder leaves nothing behind.
    if std::env::var_os("NOTOLIBRA_SUPPORT_DIR").is_none() {
        let _ = std::fs::remove_dir_all(scratch_dir());
    }
}

async fn switching(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let (a, b) = vault_paths();
    let (a, b) = (a.canonicalize().unwrap_or(a), b.canonicalize().unwrap_or(b));
    let support = crate::vaults::support_dir().map(Path::to_owned).unwrap_or_default();
    check.ok(
        "a check never uses the real support folder",
        support.starts_with(std::env::temp_dir()) || support.starts_with("/tmp") || support.starts_with("/private/tmp"),
        support.display(),
    );

    // Alpha, as it opened.
    let opened =
        run.read(cx, |ws, cx| (ws.vault().canonicalize().ok(), ws.group_titles(), crate::appearance::vault(cx).map(Path::to_owned)));
    check.ok(
        "Alpha opens with its notes",
        opened.0.as_deref() == Some(a.as_path()) && opened.1.iter().flatten().any(|t| t == "Alpha"),
        format!("{opened:?}"),
    );
    check.ok("Alpha's theme applies", theme(cx) == ThemeId::Gruvbox, theme(cx).id());
    run.shot("alpha");

    // Alpha's own state: a folder expanded, the note split.
    let explorer = run.read(cx, |ws, _| ws.files_view());
    if let Some(explorer) = &explorer {
        let _ = cx.update(|cx| explorer.update(cx, |explorer, cx| explorer.reveal("Sub/Deep.md", cx)));
    }
    let first = run.read(cx, |ws, _| ws.panes_of("note").first().cloned()).unwrap_or_default();
    run.act(cx, |ws, window, cx| ws.split(&first, pane_layout::geometry::Edge::Right, true, window, cx));
    run.frames(400, cx).await;
    let alpha_layout = run.read(cx, |ws, _| ws.group_titles());
    check.ok(
        "Alpha's layout has its split",
        alpha_layout.iter().flatten().filter(|t| *t == "Alpha").count() == 2,
        format!("{alpha_layout:?}"),
    );

    // The Workspace views menu, as the ribbon opens it (a picture).
    let bottom = run.window.update(cx, |_, window, _| f32::from(window.viewport_size().height)).unwrap_or(860.);
    mac::send_mouse(run.ns(), mac::MouseKind::Down, 22., (bottom - 62.) as f64);
    mac::send_mouse(run.ns(), mac::MouseKind::Up, 22., (bottom - 62.) as f64);
    run.frames(300, cx).await;
    run.shot("menu");
    mac::post_key_with(run.ns(), 53, "\u{1b}", 0);
    run.frames(200, cx).await;

    // A save that fails stops the switch.
    let alpha_file = a.join("Alpha.md");
    run.caret_at_end(cx, &first);
    run.type_text(" blocked");
    let readonly = |mode: u32| {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(&alpha_file, std::fs::Permissions::from_mode(mode));
    };
    readonly(0o444);
    let generation = crate::vaults::generation();
    run.choose(cx, &b);
    run.frames(200, cx).await;
    let (vault, status, layout) = run.read(cx, |ws, _| (ws.vault().canonicalize().ok(), ws.status_text(), ws.group_titles()));
    check.ok(
        "a failed save keeps the vault open with Electron's message",
        vault.as_deref() == Some(a.as_path())
            && status == super::vault::UNSAVED
            && layout == alpha_layout
            && crate::vaults::generation() == generation,
        format!("{vault:?} {status:?}"),
    );
    run.shot("blocked");
    readonly(0o644);

    // Settings open, an unsaved edit, and the views to follow.
    let _ = run.window.update(cx, |_, window, cx| crate::settings_dialog::open_in(window, cx));
    run.frames(100, cx).await;
    check.ok("Settings is open before the switch", settings_open(run, cx), "");
    let duplicate = run.read(cx, |ws, _| ws.panes_of("note").get(1).cloned()).unwrap_or_default();
    let released = run.read(cx, |ws, _| ws.note_pane(&first).map(|n| n.downgrade()));
    let stale_note = run.read(cx, |ws, _| ws.note_pane(&duplicate));
    run.caret_at_end(cx, &first);
    run.type_text(" edited");
    let dirty = run.read(cx, |ws, _| ws.title(&first).dirty);
    check.ok("the edit is unsaved when Open vault is chosen", dirty, "");

    // Beta.
    run.choose(cx, &b);
    run.frames(600, cx).await;
    let saved = std::fs::read_to_string(&alpha_file).unwrap_or_default();
    check.ok("Alpha's edit was saved to Alpha before the switch", saved.contains("blocked edited"), format!("{saved:?}"));
    let (vault, titles, files_root) =
        run.read(cx, |ws, cx| (ws.vault().to_owned(), ws.group_titles(), ws.files_view().map(|e| e.read(cx).root().to_owned())));
    check.ok("Beta opens", vault == b && crate::vaults::generation() == generation + 1, vault.display());
    check.ok(
        "Beta's notes show, none of Alpha's",
        titles.iter().flatten().any(|t| t == "Beta") && !titles.iter().flatten().any(|t| t == "Alpha"),
        format!("{titles:?}"),
    );
    check.ok("Beta's default layout opens (Files, its note, a page)", titles.len() == 3, format!("{titles:?}"));
    check.ok("the Files view lists Beta", files_root.as_deref() == Some(b.as_path()), format!("{files_root:?}"));
    let appearance_vault = cx.update(|cx| crate::appearance::vault(cx).map(Path::to_owned));
    check.ok(
        "Beta's theme and settings apply",
        theme(cx) == ThemeId::Solarized && appearance_vault.as_deref() == Some(b.as_path()),
        theme(cx).id(),
    );
    check.ok("Settings closed", !settings_open(run, cx), "");
    check.ok(
        "Beta is remembered",
        crate::vaults::remembered_in(&support).as_deref() == Some(b.as_path()),
        format!("{:?}", crate::vaults::remembered_in(&support)),
    );
    let gone = released.is_some_and(|weak| weak.upgrade().is_none());
    check.ok("Alpha's views are released", gone, "");
    run.shot("beta");

    // Alpha's work stops: a view still held neither saves nor watches, and
    // nothing writes into either vault.
    let (before_a, before_b) = (snapshot(&a), snapshot(&b));
    if let Some(note) = &stale_note {
        let result = cx.update(|cx| {
            note.update(cx, |note, cx| {
                note.editor().update(cx, |editor, cx| editor.set_text("# Stale\n\nWritten after the switch.\n".into(), cx));
                note.flush_for_explorer(cx)
            })
        });
        check.ok(
            "a held view of Alpha refuses to save",
            result.is_err() && std::fs::read_to_string(&alpha_file).unwrap_or_default() == saved,
            format!("{result:?}"),
        );
    } else {
        check.ok("a held view of Alpha refuses to save", false, "no second view");
    }
    let _ = std::fs::write(a.join("Outside.md"), "# Outside\n");
    run.frames(3200, cx).await;
    let stale_listing = explorer.as_ref().map(|e| cx.update(|cx| e.read(cx).row_center_for_test("Outside.md").is_some()));
    check.ok("Alpha's Files view stopped listing Alpha", stale_listing == Some(false), format!("{stale_listing:?}"));
    let beta_listing = run.read(cx, |ws, cx| {
        ws.files_view()
            .map(|e| (e.read(cx).row_center_for_test("Outside.md").is_some(), e.read(cx).row_center_for_test("Beta.md").is_some()))
    });
    check.ok("Beta's Files view lists only Beta", beta_listing == Some((false, true)), format!("{beta_listing:?}"));
    let mut expected_a = before_a.clone();
    let after_a = snapshot(&a);
    expected_a.insert("Outside.md".into(), after_a.get("Outside.md").cloned().unwrap_or_default());
    check.ok("nothing wrote into Alpha after the switch", after_a == expected_a, format!("{:?}", after_a.keys().collect::<Vec<_>>()));
    let after_b = snapshot(&b);
    let changed_b: Vec<&String> = after_b
        .keys()
        .filter(|k| before_b.get(*k) != after_b.get(*k))
        .chain(before_b.keys().filter(|k| !after_b.contains_key(*k)))
        .collect();
    check.ok("nothing wrote into Beta meanwhile", changed_b.is_empty(), format!("{changed_b:?}"));
    drop(stale_note);
    drop(explorer);

    // Beta's own layout: its page closed.
    for page in run.read(cx, |ws, _| ws.panes_of("browser")) {
        run.act(cx, |ws, window, cx| ws.close(&page, window, cx));
    }
    run.frames(400, cx).await;
    let beta_layout = run.read(cx, |ws, _| ws.group_titles());

    // Alpha again: its split, theme, expansion and saved edit.
    run.choose(cx, &a);
    run.frames(600, cx).await;
    let (vault, titles) = run.read(cx, |ws, _| (ws.vault().to_owned(), ws.group_titles()));
    check.ok("Alpha opens again with its own layout", vault == a && titles == alpha_layout, format!("{titles:?} vs {alpha_layout:?}"));
    check.ok("Alpha's theme comes back", theme(cx) == ThemeId::Gruvbox, theme(cx).id());
    let text = run.read(cx, |ws, cx| {
        ws.panes_of("note").first().and_then(|id| ws.note_pane(id)).map(|n| n.read(cx).editor().read(cx).text().to_owned())
    });
    check.ok("Alpha's note shows the saved edit", text.as_deref().is_some_and(|t| t.contains("blocked edited")), format!("{text:?}"));
    run.frames(200, cx).await;
    let expanded = run.read(cx, |ws, cx| {
        ws.files_view()
            .map(|e| (e.read(cx).row_center_for_test("Sub/Deep.md").is_some(), e.read(cx).row_center_for_test("Outside.md").is_some()))
    });
    check.ok("Alpha's expansion comes back, with the file made meanwhile", expanded == Some((true, true)), format!("{expanded:?}"));
    run.shot("alpha-again");

    // Beta again: its layout without the page.
    run.choose(cx, &b);
    run.frames(600, cx).await;
    let titles = run.read(cx, |ws, _| ws.group_titles());
    check.ok(
        "Beta's layout comes back without its page",
        titles == beta_layout && run.read(cx, |ws, _| ws.panes_of("browser").is_empty()),
        format!("{titles:?} vs {beta_layout:?}"),
    );

    // Reopening the open vault changes nothing; a missing folder is refused.
    let generation = crate::vaults::generation();
    let same = run.act(cx, |ws, window, cx| ws.open_vault(b.clone(), window, cx));
    check.ok(
        "reopening the open vault keeps everything",
        same == Some(Ok(())) && crate::vaults::generation() == generation && run.read(cx, |ws, _| ws.group_titles()) == beta_layout,
        format!("{same:?}"),
    );
    let missing = run.act(cx, |ws, window, cx| ws.open_vault(scratch_dir().join("Missing"), window, cx));
    let status = run.read(cx, |ws, _| ws.status_text());
    check.ok(
        "a missing folder is refused and Beta stays open",
        matches!(&missing, Some(Err(message)) if message.contains("no longer exists"))
            && status.contains("no longer exists")
            && run.read(cx, |ws, _| ws.vault().to_owned()) == b,
        format!("{missing:?}"),
    );

    // The menu's other vault items.
    run.act(cx, |ws, _, cx| ws.reveal_vault(cx));
    let revealed = super::vault::REVEALED_FOR_CHECK.lock().unwrap().last().cloned();
    check.ok("Reveal vault in Finder names Beta (logged, not shown)", revealed.as_deref() == Some(b.as_path()), format!("{revealed:?}"));
    run.act(cx, |ws, window, cx| ws.new_folder_at_root(window, cx));
    run.frames(200, cx).await;
    let active_files = run.read(cx, |ws, _| ws.active_pane().is_some_and(|id| ws.layout.panels[&id].kind == "files"));
    check.ok("New folder at vault root opens Files", active_files, "");
    run.shot("new-folder");
}

/// A second launch with the same support folder: Beta, as left.
async fn restored(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let (_, b) = vault_paths();
    let (vault, titles, status) = run.read(cx, |ws, _| (ws.vault().to_owned(), ws.group_titles(), ws.status_text()));
    if !b.exists() {
        // Beta was removed between the runs: the demo vault opens, with why.
        let remembered = crate::vaults::support_dir().and_then(crate::vaults::remembered_in);
        check.ok(
            "a missing remembered vault opens the demo vault with a message",
            vault == crate::default_vault() && status.contains("no longer exists") && status.ends_with("The demo vault is open instead."),
            format!("{} {status:?}", vault.display()),
        );
        check.ok("and stays remembered", remembered.is_some_and(|r| r.ends_with("Beta vault")), "");
        run.shot("restore-missing");
        return;
    }
    let b = b.canonicalize().unwrap_or(b);
    check.ok("the remembered vault opens at launch", vault == b && status.is_empty(), format!("{} {status:?}", vault.display()));
    check.ok("with its theme", theme(cx) == ThemeId::Solarized, theme(cx).id());
    check.ok(
        "and its layout (Files and its note, the page closed)",
        titles.iter().flatten().any(|t| t == "Beta") && run.read(cx, |ws, _| ws.panes_of("browser").is_empty()),
        format!("{titles:?}"),
    );
    run.shot("restored");
}
