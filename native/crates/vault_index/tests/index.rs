//! The vault index end to end, on temporary vaults: each note read once
//! for every consumer, the cache (warm starts, damaged rows and files, the
//! old history file), the watcher (external edits, settling, the app's own
//! writes not read twice) and moves.

use note_model::activity::{ActivityMode, ActivityQuery};
use note_model::search::SearchOptions;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use vault_index::{Change, Options, VaultIndex};

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("vault-index-it-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("vault")).unwrap();
        std::fs::create_dir_all(dir.join("support")).unwrap();
        Temp(dir.canonicalize().unwrap())
    }

    fn vault(&self) -> PathBuf {
        self.0.join("vault")
    }

    fn support(&self) -> PathBuf {
        self.0.join("support")
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.vault().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn open(&self, watch: bool, cache: bool) -> VaultIndex {
        let index = VaultIndex::open(&self.vault(), Options { support: cache.then(|| self.support()), watch, threads: 2 });
        assert!(index.wait_ready(Duration::from_secs(20)), "ready");
        index
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sample(temp: &Temp, notes: usize) {
    temp.write("Target.md", "---\naliases: [Goal]\n---\n# Target\n\nA block ^b1\n");
    for i in 0..notes {
        temp.write(
            &format!("Area {}/Note {i}.md", i % 3),
            &format!(
                "# Note {i}\n\nLinks to [[Target]] and mentions the Goal. #tag{}\n\nCall @reminder 2026-11-02 09:30 the bank\n",
                i % 2
            ),
        );
    }
    temp.write("Assets/Guide.pdf", "%PDF-1.4");
}

/// Events, collected.
fn events(index: &VaultIndex) -> mpsc::Receiver<Change> {
    let (tx, rx) = mpsc::channel();
    let tx = std::sync::Mutex::new(tx);
    index.subscribe(std::sync::Arc::new(move |change: &Change| {
        let _ = tx.lock().unwrap().send(change.clone());
    }));
    rx
}

/// Waits for an event matching `test`.
fn wait_for(rx: &mpsc::Receiver<Change>, timeout: Duration, test: impl Fn(&Change) -> bool) -> Option<Change> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(change) = rx.recv_timeout(Duration::from_millis(50))
            && test(&change)
        {
            return Some(change);
        }
    }
    None
}

#[test]
fn every_consumer_shares_one_read_of_each_note() {
    let temp = Temp::new("once");
    sample(&temp, 30);
    let index = temp.open(false, false);
    assert_eq!(index.stats().reads, 31, "each note read once");
    let _ = events(&index);
    let (groups, dates) = index.linked("Target.md");
    assert_eq!(groups.len(), 30);
    assert_eq!(dates.len(), 30);
    assert_eq!(index.names("Target.md"), ["Target", "Goal"]);
    assert_eq!(index.unlinked("Target.md", &index.names("Target.md"), &[]).len(), 30);
    assert_eq!(index.search("mentions", &SearchOptions::default()).block_count, 30);
    assert_eq!(index.blocks().search(None, "block", None, 10).len(), 1);
    assert_eq!(index.page_options(Some("Target.md")).0.len(), 31 + 2);
    assert_eq!(index.graph_catalog().notes.len(), 31);
    assert_eq!(index.reminders().len(), 30);
    assert_eq!(
        index.activity(&ActivityQuery { mode: ActivityMode::Popular, ..Default::default() }).rows[0].path.as_deref(),
        Some("Target.md")
    );
    assert_eq!(index.catalog().with_extension("pdf").count(), 1);
    assert!(index.note("Target.md").unwrap().header.contains("aliases"));
    assert_eq!(index.stats().reads, 31, "queries read nothing");
}

/// The trigram filter finds what matching every prose block finds.
#[test]
fn unlinked_mentions_match_an_unfiltered_scan() {
    let temp = Temp::new("unlinked");
    temp.write("Café crème.md", "---\naliases: [CC, Ünïcode Name]\n---\n# Café crème\n");
    temp.write("a.md", "We had a CAFÉ CRÈME, then **café crème**. ünïcode name too.\n\n- cc in a list\n");
    temp.write("b.md", "Café\ncrème split across lines, and Café-crème joined.\n\n[café crème](https://x.org) is a link label.\n");
    temp.write("c.md", "Nothing here at all.\n");
    let index = temp.open(false, false);
    let names = index.names("Café crème.md");
    let records = index.records();
    let all = note_model::unlinked::unlinked_mentions(
        records.iter().map(|n| note_model::unlinked::ProseNote { path: &n.path, title: &n.title, blocks: &n.prose }),
        "Café crème.md",
        &names,
        &[],
    );
    let filtered = index.unlinked("Café crème.md", &names, &[]);
    assert!(!all.is_empty());
    assert_eq!(filtered, all);
}

#[test]
fn a_warm_start_reads_only_what_changed() {
    let temp = Temp::new("warm");
    sample(&temp, 20);
    let index = temp.open(false, true);
    assert_eq!(index.stats().reads, 21);
    index.shutdown();
    // Changed, added and removed while closed.
    std::thread::sleep(Duration::from_millis(10));
    temp.write("Area 0/Note 0.md", "# Note 0\n\nNow about lanterns.\n");
    temp.write("New.md", "# New\n\n[[Target]]\n");
    std::fs::remove_file(temp.vault().join("Area 1/Note 1.md")).unwrap();
    let index = temp.open(false, true);
    let stats = index.stats();
    assert_eq!((stats.reads, stats.cached), (2, 19), "{stats:?}");
    assert_eq!(index.search("lanterns", &SearchOptions::default()).block_count, 1);
    assert!(index.note("Area 1/Note 1.md").is_none());
    assert_eq!(index.linked("Target.md").0.len(), 19, "mentions rebuilt from cached records");
    index.shutdown();
    // Nothing changed: nothing read.
    let index = temp.open(false, true);
    assert_eq!(index.stats().reads, 0);
}

#[test]
fn damaged_rows_and_files_are_misses() {
    let temp = Temp::new("damage");
    sample(&temp, 5);
    temp.open(false, true).shutdown();
    let file = vault_index::cache::file_for(&temp.support(), &temp.vault());
    {
        let db = rusqlite::Connection::open(&file).unwrap();
        db.execute("UPDATE notes SET payload = X'00' WHERE path = 'Target.md'", []).unwrap();
    }
    let index = temp.open(false, true);
    assert_eq!(index.stats().reads, 1, "only the damaged row's note");
    assert_eq!(index.names("Target.md"), ["Target", "Goal"]);
    index.shutdown();
    std::fs::write(&file, vec![b'x'; 4096]).unwrap();
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", file.display()));
    }
    let index = temp.open(false, true);
    assert_eq!(index.stats().reads, 6, "rebuilt");
    let aside = std::fs::read_dir(file.parent().unwrap()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains("corrupt"));
    assert!(aside);
}

#[test]
fn migrates_the_old_reference_history_once() {
    let temp = Temp::new("migrate");
    temp.write("Source.md", "[[Target]]\n");
    temp.write("Target.md", "# Target\n");
    let legacy = vault_index::cache::legacy_activity_file(&temp.support(), &temp.vault());
    std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
    std::fs::write(&legacy, r#"{"version":1,"paths":{"Source.md":[{"target":"brain-note:Target","count":1,"added":1700000000000}]}}"#)
        .unwrap();
    let index = temp.open(false, true);
    let rows = index.activity(&ActivityQuery { mode: ActivityMode::Referenced, ..Default::default() }).rows;
    assert_eq!(rows[0].date, 1700000000000., "the saved date, not the scan's");
    assert!(!legacy.exists() && legacy.with_extension("json.migrated").exists());
    index.shutdown();
    let index = temp.open(false, true);
    let rows = index.activity(&ActivityQuery { mode: ActivityMode::Referenced, ..Default::default() }).rows;
    assert_eq!(rows[0].date, 1700000000000., "kept in the cache");
}

#[test]
fn follows_external_edits_through_the_watcher() {
    let temp = Temp::new("watch");
    sample(&temp, 3);
    let index = temp.open(true, false);
    let rx = events(&index);
    // FSEvents delivers from shortly after the stream starts.
    std::thread::sleep(Duration::from_millis(300));
    let written = Instant::now();
    temp.write("Outside.md", "# Outside\n\nWritten by another app, about [[Target]].\n");
    let change = wait_for(&rx, Duration::from_secs(5), |c| c.changed.iter().any(|p| p == "Outside.md")).expect("a new note");
    let latency = written.elapsed();
    assert!(change.structure && change.resolver);
    assert!(latency >= vault_index::watch::SETTLE, "settled first ({latency:?})");
    assert_eq!(index.linked("Target.md").0.len(), 4);
    temp.write("Outside.md", "# Outside\n\nNo link any more.\n");
    wait_for(&rx, Duration::from_secs(5), |c| c.changed.iter().any(|p| p == "Outside.md") && c.touched.contains("Target.md"))
        .expect("an edit");
    assert_eq!(index.linked("Target.md").0.len(), 3);
    // A folder made with notes inside, then removed whole.
    temp.write("Made/Inside/Deep.md", "deep [[Target]]");
    wait_for(&rx, Duration::from_secs(5), |c| c.changed.iter().any(|p| p == "Made/Inside/Deep.md")).expect("a new folder's note");
    assert!(index.catalog().is_folder("Made/Inside"));
    std::fs::remove_dir_all(temp.vault().join("Made")).unwrap();
    wait_for(&rx, Duration::from_secs(5), |c| c.removed.iter().any(|p| p == "Made/Inside/Deep.md")).expect("removed with its folder");
    assert!(!index.catalog().contains("Made"));
    // Hidden files never reach the index.
    temp.write(".obsidian/workspace.md", "x");
    temp.write("Area 0/node_modules/pkg/README.md", "x");
    std::thread::sleep(Duration::from_millis(600));
    assert!(index.note(".obsidian/workspace.md").is_none() && index.note("Area 0/node_modules/pkg/README.md").is_none());
}

#[test]
fn the_apps_own_saves_are_not_read_again() {
    let temp = Temp::new("echo");
    sample(&temp, 3);
    let index = temp.open(true, false);
    let rx = events(&index);
    std::thread::sleep(Duration::from_millis(300));
    let reads = index.stats().reads;
    let text = "# Note 0\n\nSaved by the app: [[Target]] twice [[Target]].\n";
    std::fs::write(temp.vault().join("Area 0/Note 0.md"), text).unwrap();
    index.note_saved("Area 0/Note 0.md", text);
    // Not the first scan's round: the index is ready before that round
    // reaches its listeners, so a listener added at once may still hear it.
    wait_for(&rx, Duration::from_secs(5), |c| !c.initial && c.changed.iter().any(|p| p == "Area 0/Note 0.md")).expect("the save");
    assert_eq!(index.linked("Target.md").0.iter().find(|g| g.path == "Area 0/Note 0.md").unwrap().mentions.len(), 2);
    // The watcher's echo arrives after settling: one stat, no read.
    std::thread::sleep(Duration::from_millis(800));
    index.flush();
    assert_eq!(index.stats().reads, reads + 1, "the save counted once");
    assert!(index.stats().batches >= 1, "the echo arrived");
    // A save that another write overtook: the disk's version is taken.
    std::fs::write(temp.vault().join("Area 0/Note 0.md"), "overtaken").unwrap();
    index.note_saved("Area 0/Note 0.md", text);
    index.flush();
    assert!(index.linked("Target.md").0.iter().all(|g| g.path != "Area 0/Note 0.md"));
}

#[test]
fn moves_keep_reference_history_and_settings_are_reported() {
    let temp = Temp::new("move");
    temp.write("Source.md", "[[Target]]\n");
    temp.write("Target.md", "# Target\n");
    let index = temp.open(false, false);
    let rx = events(&index);
    let before = index.activity(&ActivityQuery { mode: ActivityMode::Referenced, ..Default::default() }).rows[0].clone();
    std::fs::create_dir_all(temp.vault().join("Moved")).unwrap();
    std::fs::rename(temp.vault().join("Source.md"), temp.vault().join("Moved/Source.md")).unwrap();
    index.moved(&[("Source.md".into(), "Moved/Source.md".into())]);
    index.flush();
    let after = index.activity(&ActivityQuery { mode: ActivityMode::Referenced, ..Default::default() }).rows[0].clone();
    assert_eq!(after.from.as_deref(), Some("Moved/Source.md"));
    assert_eq!(after.date, before.date, "the move isn't new activity");
    assert!(
        wait_for(&rx, Duration::from_secs(2), |c| c.removed.contains(&"Source.md".to_owned())
            && c.changed.contains(&"Moved/Source.md".to_owned()))
        .is_some()
    );
    // Rename candidates come from the indexed link targets: only the source.
    let moves = std::collections::HashMap::from([("Target.md".to_owned(), "Renamed.md".to_owned())]);
    assert_eq!(index.rename_candidates(&moves).unwrap(), ["Moved/Source.md", "Target.md"]);
}

#[test]
fn links_before_the_first_scan_wait_and_never_miss() {
    let temp = Temp::new("early");
    for i in 0..400 {
        temp.write(&format!("Bulk/Note {i}.md"), &format!("# {i}\n\n{}\n", "text ".repeat(200)));
    }
    temp.write("Deep/Down/Wanted.md", "# Wanted\n");
    let index = VaultIndex::open(&temp.vault(), Options { support: None, watch: false, threads: 1 });
    // Asked at once: the answer waits for the scan (or resolves on a walk).
    let found = index.link("Bulk/Note 1.md", "brain-note:Wanted");
    assert_eq!(found.ok().and_then(|d| d.vault_path().map(str::to_owned)).as_deref(), Some("Deep/Down/Wanted.md"));
}

/// After every kind of catalog change, the incrementally kept links and
/// mentions are what a fresh index of the same vault finds.
#[test]
fn incremental_relinking_matches_a_fresh_index() {
    let temp = Temp::new("relink");
    let notes = [
        ("Course/Home.md", "[[Lesson one]] [[notes/learning]] [[Target]] [x](../Other/Target.md) [[..]] [[Guide.pdf]]"),
        ("Course/Lesson one.md", "# One [[Target]]"),
        ("Archive/Lesson one.md", "# Archived"),
        ("Other/Target.md", "[[Lesson one]] [[Course]]"),
        ("Learning.md", "---\naliases: [notes/learning]\n---\n[[Home]]"),
        ("Linker.md", "[[Target]] [[Lesson one]] [[New page]] [[Alias two]] [[target]]"),
    ];
    for (path, text) in notes {
        temp.write(path, text);
    }
    // Notes the changes don't concern, so the index resolves only some again.
    for i in 0..40 {
        temp.write(&format!("Filler/Filler {i}.md"), &format!("[[Filler {}]]", (i + 1) % 40));
    }
    let index = temp.open(false, false);
    let partial = std::cell::Cell::new(0);
    let check = |index: &VaultIndex, step: &str| {
        if index.stats().relinked > 0 {
            partial.set(partial.get() + 1);
        }
        let fresh = VaultIndex::open(&temp.vault(), Options { support: None, watch: false, threads: 2 });
        assert!(fresh.wait_ready(Duration::from_secs(10)));
        let (mine, theirs) = (index.resolver().0, fresh.resolver().0);
        for note in fresh.records() {
            for reference in note.references.iter() {
                assert_eq!(
                    mine.resolve_state(&note.path, &reference.target),
                    theirs.resolve_state(&note.path, &reference.target),
                    "{step}: {} → {}",
                    note.path,
                    reference.target
                );
            }
        }
        let mut paths: Vec<String> = fresh.note_paths().as_ref().clone();
        paths.extend(["Course/Lesson one.md".into(), "Gone.md".into()]);
        for path in paths {
            assert_eq!(index.linked(&path).0, fresh.linked(&path).0, "{step}: mentions of {path}");
        }
        fresh.shutdown();
    };
    let apply = |paths: &[&str]| {
        index.touched(paths.iter().map(|p| p.to_string()));
        index.flush();
    };
    check(&index, "start");
    temp.write("Course/sub/Lesson one.md", "# Nearer");
    apply(&["Course/sub/Lesson one.md"]);
    check(&index, "a nearer note");
    std::fs::remove_file(temp.vault().join("Archive/Lesson one.md")).unwrap();
    apply(&["Archive/Lesson one.md"]);
    check(&index, "an ambiguity resolved by a deletion");
    temp.write("Elsewhere/Target.md", "# Second target");
    apply(&["Elsewhere/Target.md"]);
    check(&index, "an ambiguity made");
    temp.write("Linker.md", "---\naliases: [Alias two]\n---\n[[Target]] [[Lesson one]] [[New page]] [[Alias two]]");
    apply(&["Linker.md"]);
    check(&index, "an alias added");
    temp.write("Other/New page.md", "# New page");
    apply(&["Other/New page.md"]);
    check(&index, "a missing page created");
    std::fs::create_dir_all(temp.vault().join("notes/learning")).unwrap();
    temp.write("Course/Target", "a file without an extension");
    apply(&["notes", "Course/Target"]);
    check(&index, "a folder and a file occupying names");
    std::fs::rename(temp.vault().join("Course"), temp.vault().join("Lessons")).unwrap();
    apply(&["Course", "Lessons"]);
    check(&index, "a folder renamed");
    std::fs::rename(temp.vault().join("Learning.md"), temp.vault().join("Lessons/Learning.md")).unwrap();
    apply(&["Learning.md", "Lessons/Learning.md"]);
    check(&index, "a note moved");
    temp.write("Lessons/Learning.md", "# no alias now");
    apply(&["Lessons/Learning.md"]);
    check(&index, "an alias removed");
    assert!(partial.get() >= 8, "most steps resolved again only in part ({})", partial.get());
}
