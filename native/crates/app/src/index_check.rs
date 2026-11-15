//! Off-screen checks of the vault index in the app
//! (`NOTOLIBRA_CAPTURE=<dir/name.png> NOTOLIBRA_INDEX_TEST=1`), in a hidden
//! window over a scratch vault under the temporary folder (`docs/vault-index.md`):
//!
//! - **Links, as the Electron app follows them** (`tests/links.test.ts`,
//!   `tests/page-tags.test.ts`), clicked in a note through the note pane:
//!   the current folder's parents before elsewhere, aliases, an ambiguous
//!   name (an error, nothing created), a PDF with its page, a Markdown
//!   path, and a missing page created once in the inbox (not again).
//! - **Live updates from outside the app:** a note written by another
//!   program shows in the target's linked mentions and in `[[` completion,
//!   an edit of the open note reloads it, a deletion takes it out, a new
//!   folder of notes joins, and an edit of `.second-brain/settings.md`
//!   applies, each within the watcher's settling and a few hundred
//!   milliseconds.
//! - **Idle:** with nothing changing, the index reads nothing and reports
//!   nothing.
//!
//! Each check logs `index: PASS` or `index: FAIL`, then a summary.

use crate::capture::mac;
use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-index-test-{}", std::process::id()))
}

/// The scratch vault: `tests/links.test.ts`' notes, an aliased page, a PDF.
pub fn scratch_vault() -> PathBuf {
    let vault = scratch_dir().join("Vault");
    let _ = std::fs::remove_dir_all(&vault);
    let files: [(&str, &str); 9] = [
        (".second-brain/settings.md", "---\ninbox: Inbox\n---\n\n# Workspace settings\n"),
        ("Course/Home.md", "# Home\n\nSee [the target](../Other/Target.md).\n"),
        ("Course/Lesson one.md", "# Lesson one\n"),
        ("Archive/Lesson one.md", "# Archived lesson\n"),
        ("Course/sub/日本語.md", "# 日本語\n\n[[Lesson one]] and [[notes/learning]] and [[Guide.pdf#page=2]].\n"),
        ("Other/Target.md", "# Target\n\nThe target note. [[Lesson one]]\n"),
        ("Learning.md", "---\naliases: [notes/learning]\n---\n# Learning\n"),
        ("Linker.md", "Links to [[Target]].\n"),
        ("notes/learning/.keep", ""),
    ];
    for (file, text) in files {
        let path = vault.join(file);
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        let _ = std::fs::write(path, text);
    }
    let pdf = crate::source_dir::app_dir().join("../../fixtures/embeds/Assets/paper.pdf");
    let _ = std::fs::create_dir_all(vault.join("assets"));
    if std::fs::copy(&pdf, vault.join("assets/Guide.pdf")).is_err() {
        let _ = std::fs::write(vault.join("assets/Guide.pdf"), b"%PDF-1.4\n%%EOF\n");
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
            log::info!("index: PASS {name}");
        } else {
            log::error!("index: FAIL {name}: {detail}");
            self.failed.push(name.to_owned());
        }
    }
}

struct Run {
    workspace: Entity<PaneWorkspace>,
    window: AnyWindowHandle,
    ns: usize,
    vault: PathBuf,
}

impl Run {
    fn draw(&self) {
        mac::draw_frame(self.ns as *mut _);
    }

    async fn wait(&self, ms: u64, cx: &AsyncApp) {
        cx.background_executor().timer(Duration::from_millis(ms)).await;
    }

    async fn frames(&self, ms: u64, cx: &mut AsyncApp) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            self.draw();
            self.wait(8, cx).await;
        }
    }

    /// Draws until `done` or `ms` pass; how long it took.
    async fn until(&self, ms: u64, cx: &mut AsyncApp, mut done: impl FnMut(&mut AsyncApp) -> bool) -> Option<Duration> {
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

    fn act<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut PaneWorkspace, &mut Window, &mut Context<PaneWorkspace>) -> R) -> Option<R> {
        let workspace = self.workspace.clone();
        self.window.update(cx, |_, window, cx| workspace.update(cx, |ws, cx| f(ws, window, cx))).ok()
    }

    fn active(&self, cx: &mut AsyncApp) -> (String, String, Option<String>) {
        cx.update(|cx| {
            let ws = self.workspace.read(cx);
            let id = ws.active_pane().unwrap_or_default();
            let pane = ws.pane(&id);
            (id.clone(), pane.map(|p| p.kind.clone()).unwrap_or_default(), pane.and_then(|p| p.resource.clone()))
        })
    }

    fn open(&self, cx: &mut AsyncApp, path: &str) -> Option<String> {
        let full = self.vault.join(path);
        self.act(cx, |ws, window, cx| {
            ws.open_note(&full, None, crate::host::LinkOptions { keep: true, ..Default::default() }, None, false, window, cx)
        })
        .flatten()
    }

    /// Clicks `target` in the active note, as the editor's link click does.
    fn follow(&self, cx: &mut AsyncApp, target: &str) {
        let (id, _, _) = self.active(cx);
        let Some(note) = cx.update(|cx| self.workspace.read(cx).note_view(&id)) else { return };
        let target = target.to_owned();
        let _ = self.window.update(cx, |_, window, cx| note.update(cx, |note, cx| note.follow_for_test(&target, window, cx)));
    }

    fn status(&self, cx: &mut AsyncApp) -> String {
        let (id, _, _) = self.active(cx);
        cx.update(|cx| self.workspace.read(cx).note_view(&id).map(|n| n.read(cx).status_for_test().to_string()).unwrap_or_default())
    }

    fn index(&self) -> vault_index::VaultIndex {
        crate::index::of(&self.vault)
    }
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, _path: &Path, cx: &mut AsyncApp) {
    let Some(ns) = window.update(cx, |_, window, _| mac::ns_window(window).map(|p| p as usize)).ok().flatten() else {
        log::error!("index: no window");
        return;
    };
    let vault = cx.update(|cx| workspace.read(cx).vault().to_owned());
    let run = Run { workspace, window, ns, vault };
    let mut check = Check { passed: 0, failed: Vec::new() };
    run.frames(300, cx).await;
    let index = run.index();
    let ready = run.until(20_000, cx, |_| index.ready()).await;
    check.ok("the index scans the vault", ready.is_some(), format!("{:?}", index.stats()));
    links(&run, &mut check, cx).await;
    live(&run, &mut check, cx).await;
    idle(&run, &mut check, cx).await;
    let _ = std::fs::remove_dir_all(scratch_dir());
    log::info!(
        "index: {} passed, {} failed{}",
        check.passed,
        check.failed.len(),
        if check.failed.is_empty() { String::new() } else { format!(": {}", check.failed.join("; ")) }
    );
}

/// Opens `from`, clicks `target`, and waits for the active tab to show
/// `expect` (kind, vault path).
async fn click(run: &Run, cx: &mut AsyncApp, from: &str, target: &str, expect: (&str, &str)) -> (String, Option<String>) {
    run.open(cx, from);
    run.frames(80, cx).await;
    run.follow(cx, target);
    let _ = run
        .until(3000, cx, |cx| {
            let (_, kind, resource) = run.active(cx);
            kind == expect.0 && resource.as_deref() == Some(expect.1)
        })
        .await;
    let (_, kind, resource) = run.active(cx);
    (kind, resource)
}

async fn links(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let from = "Course/sub/日本語.md";
    let got = click(run, cx, from, "brain-note:Lesson%20one", ("note", "Course/Lesson one.md")).await;
    check.ok(
        "a short link prefers the nearest folder (pageResolver)",
        got.1.as_deref() == Some("Course/Lesson one.md"),
        format!("{got:?}"),
    );
    let got = click(run, cx, from, "brain-note:notes%2Flearning", ("note", "Learning.md")).await;
    check.ok("an alias names its note, over a folder of that name", got.1.as_deref() == Some("Learning.md"), format!("{got:?}"));
    let got = click(run, cx, from, "brain-note:Guide.pdf%23page%3D2", ("pdf", "assets/Guide.pdf")).await;
    check.ok("a PDF link opens the PDF pane", got == ("pdf".into(), Some("assets/Guide.pdf".into())), format!("{got:?}"));
    let got = click(run, cx, "Course/Home.md", "../Other/Target.md", ("note", "Other/Target.md")).await;
    check.ok("a relative Markdown link", got.1.as_deref() == Some("Other/Target.md"), format!("{got:?}"));
    // Ambiguous from a folder holding neither: an error, nothing created.
    run.open(cx, "Other/Target.md");
    run.frames(80, cx).await;
    run.follow(cx, "brain-note:Lesson%20one");
    let shown = run.until(2000, cx, |cx| run.status(cx).contains("More than one")).await;
    let (_, _, resource) = run.active(cx);
    let inbox = run.vault.join("Inbox");
    check.ok(
        "an ambiguous name says so, as Electron's AMBIGUOUS error",
        shown.is_some() && resource.as_deref() == Some("Other/Target.md") && !inbox.join("Lesson one.md").exists(),
        format!("status {:?}, active {resource:?}", run.status(cx)),
    );
    // A missing page is created in the inbox, once.
    let got = click(run, cx, "Course/Home.md", "brain-note:Brand%20new%20page", ("note", "Inbox/Brand new page.md")).await;
    let text = std::fs::read_to_string(inbox.join("Brand new page.md")).unwrap_or_default();
    check.ok(
        "a missing page is created in the inbox and opened",
        got.1.as_deref() == Some("Inbox/Brand new page.md") && text.contains("# Brand new page"),
        format!("{got:?}, {text:?}"),
    );
    let again = click(run, cx, "Course/Home.md", "brain-note:Brand%20new%20page", ("note", "Inbox/Brand new page.md")).await;
    let pages = std::fs::read_dir(&inbox).map(|d| d.count()).unwrap_or(0);
    check.ok(
        "following it again opens it, creating nothing",
        again.1.as_deref() == Some("Inbox/Brand new page.md") && pages == 1,
        format!("{again:?}, {pages} files in the inbox"),
    );
    // The index answers as the Electron cases do, for a few more.
    let index = run.index();
    let resolve = |from: &str, raw: &str| index.link(from, raw).ok().and_then(|d| d.vault_path().map(str::to_owned));
    check.ok(
        "unique suffixes and case-insensitive names",
        resolve("Linker.md", "brain-note:sub%2F日本語").as_deref() == Some("Course/sub/日本語.md")
            && resolve("Linker.md", "brain-note:learning").as_deref() == Some("Learning.md"),
        "suffix/case",
    );
    check.ok("explicit paths don't fall back", index.link("Course/Home.md", "brain-note:.%2FTarget").is_err(), "./Target resolved");
}

async fn live(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let index = run.index();
    run.open(cx, "Other/Target.md");
    run.frames(150, cx).await;
    let mentions = |cx: &mut AsyncApp| -> Option<usize> {
        let (id, _, _) = run.active(cx);
        cx.update(|cx| run.workspace.read(cx).note_view(&id).and_then(|n| n.read(cx).mentions_for_test().read(cx).counts_for_test().0))
    };
    let before = run.until(2000, cx, |cx| mentions(cx).is_some()).await.and(mentions(cx)).unwrap_or(0);
    // Another program writes a note linking here.
    let written = Instant::now();
    let _ = std::fs::write(run.vault.join("Outside.md"), "# Outside\n\nWritten elsewhere, about [[Target]].\n");
    let shown = run.until(4000, cx, |cx| mentions(cx) == Some(before + 1)).await;
    check.ok(
        "a note written outside shows in linked mentions",
        shown.is_some(),
        format!("{:?} → {:?} after {:?}", before, mentions(cx), written.elapsed()),
    );
    if let Some(after) = shown {
        log::info!("index: an external note reached the open note's mentions in {:.0} ms", after.as_secs_f64() * 1000.);
    }
    let completion = crate::index::note_catalog(&index).wiki.iter().any(|f| f.path == "Outside.md");
    check.ok("and in `[[` completion", completion, "not in the catalog");
    // Another program edits the open note.
    let _ = std::fs::write(run.vault.join("Other/Target.md"), "# Target\n\nEdited by another program.\n");
    let text = |cx: &mut AsyncApp| {
        let (id, _, _) = run.active(cx);
        cx.update(|cx| run.workspace.read(cx).note_view(&id).map(|n| n.read(cx).editor().read(cx).text().to_owned()).unwrap_or_default())
    };
    let reloaded = run.until(4000, cx, |cx| text(cx).contains("Edited by another program")).await;
    check.ok("an edit of the open note outside reloads it", reloaded.is_some(), format!("{:?}", text(cx)));
    // Another program deletes the linking note.
    let _ = std::fs::remove_file(run.vault.join("Outside.md"));
    let gone = run.until(4000, cx, |cx| mentions(cx) == Some(before) && index.note("Outside.md").is_none()).await;
    check.ok("a note deleted outside leaves mentions and the index", gone.is_some(), format!("{:?}", mentions(cx)));
    // A folder of notes appears at once.
    let _ = std::fs::create_dir_all(run.vault.join("Dropped/Deep"));
    let _ = std::fs::write(run.vault.join("Dropped/Deep/One.md"), "[[Target]]\n");
    let _ = std::fs::write(run.vault.join("Dropped/Two.md"), "two\n");
    let joined = run.until(4000, cx, |_| index.note("Dropped/Deep/One.md").is_some() && index.note("Dropped/Two.md").is_some()).await;
    check.ok(
        "a folder of notes made outside joins",
        joined.is_some() && index.catalog().is_folder("Dropped/Deep"),
        format!("{:?}", index.catalog().contains("Dropped")),
    );
    // The settings note, edited by hand.
    let _ =
        std::fs::write(run.vault.join(".second-brain/settings.md"), "---\ninbox: Inbox\ndefaultMode: read\n---\n\n# Workspace settings\n");
    let applied = run
        .until(4000, cx, |cx| cx.update(|cx| crate::appearance::settings(cx).default_mode == note_model::settings::DefaultMode::Read))
        .await;
    check.ok("settings edited outside apply", applied.is_some(), "defaultMode not read");
    let _ = std::fs::write(run.vault.join(".second-brain/settings.md"), "---\ninbox: Inbox\n---\n\n# Workspace settings\n");
}

async fn idle(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let index = run.index();
    run.frames(800, cx).await;
    let (reads, batches, generation) = (index.stats().reads, index.stats().batches, index.generation());
    run.wait(2500, cx).await;
    let stats = index.stats();
    check.ok(
        "idle: nothing read, no events, no work",
        stats.reads == reads && stats.batches == batches && index.generation() == generation,
        format!("reads {reads} → {}, batches {batches} → {}", stats.reads, stats.batches),
    );
}
