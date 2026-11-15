//! Firefox-family importers (Zen, Firefox, LibreWolf, Floorp, Waterfox):
//! bookmarks from `places.sqlite` as notes in the vault, history (with
//! icons from `favicons.sqlite`) into the [`Store`], and open tabs from the
//! saved session.
//!
//! **Re-importing** (rule 2 of the contract):
//! - *Bookmarks* are remembered by the address each source bookmark became
//!   (the store's `import_map`); the notes stay plain. A bookmark imported
//!   before whose page still has a note anywhere in the vault (renamed or
//!   moved, it doesn't matter) is left alone; one whose note was deleted
//!   stays deleted. A page that already has a note gets no second one. The
//!   notes are never edited by a re-import: once written they're the user's
//!   (`bookmark_notes::write_tree`).
//! - *Visits* are unique per address and millisecond, so the same visits add
//!   nothing; visits deleted here come back on the next import (it is asked
//!   for). Frames, embeds and downloads aren't imported (Firefox doesn't list
//!   them either), nor are addresses history doesn't keep (`url::is_recordable`).
//! - *Open tabs* replace the source's previously imported session.

pub mod cookies;
pub mod local_storage;
pub mod places;
pub mod session;

use super::{DataKind, Family, ImportContext, ImportError, Importer, Outcome, Probe, SourceProfile};
use crate::bookmark_notes::NoteTarget;
use crate::history::{Transition, ensure_place, recompute_place};
use crate::store::{Entity, Store, record_change};
use rusqlite::{Connection, OptionalExtension as _, params};
use std::collections::HashSet;

/// Visits per transaction.
const BATCH: usize = 2000;

fn destination(error: impl std::fmt::Display) -> ImportError {
    ImportError::Destination(error.to_string())
}

fn count_label(n: u64, one: &str, many: &str) -> String {
    let digits = n.to_string();
    let mut grouped = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(c);
    }
    format!("{grouped} {}", if n == 1 { one } else { many })
}

/// A quick count from a fresh copy for the dialog, without keeping it.
fn probe_count(profile: &SourceProfile, file: &str, f: impl FnOnce(&Connection) -> rusqlite::Result<u64>) -> Result<u64, String> {
    let snapshots = super::snapshot::Snapshots::new();
    let connection =
        snapshots.sqlite(&profile.path, file).map_err(|e| e.to_string())?.ok_or_else(|| format!("No {file} in this profile"))?;
    f(&connection).map_err(|e| e.to_string())
}

/// Adds icons from favicons.sqlite to places that have none.
fn import_icons(cx: &ImportContext<'_>, store: &Store, pages: &HashSet<String>) -> Result<u64, ImportError> {
    if pages.is_empty() {
        return Ok(0);
    }
    let Some(favicons) = cx.sqlite("favicons.sqlite")? else { return Ok(0) };
    let icons = places::read_icons(&favicons, pages)?;
    let mut connection = store.lock();
    let transaction = connection.transaction().map_err(destination)?;
    let mut added = 0;
    for (page, (icon_url, png)) in icons {
        let has_icon: Option<Option<i64>> = transaction
            .query_row("SELECT icon_id FROM places WHERE url = ?1", [&page], |row| row.get(0))
            .optional()
            .map_err(destination)?;
        if has_icon == Some(None) {
            let id = crate::history::upsert_icon(&transaction, &icon_url, &png, 0).map_err(destination)?;
            transaction.execute("UPDATE places SET icon_id = ?2 WHERE url = ?1", params![page, id]).map_err(destination)?;
            added += 1;
        }
    }
    transaction.commit().map_err(destination)?;
    drop(connection);
    store.bump();
    Ok(added)
}

/// Bookmarks from places.sqlite, written into the vault as notes
/// (`bookmark_notes::write_tree`). Without a vault open there's nowhere to
/// put them, and the probe says so.
pub struct BookmarksImporter {
    store: Store,
    target: Option<NoteTarget>,
}

impl BookmarksImporter {
    pub fn new(store: Store, target: Option<NoteTarget>) -> Self {
        BookmarksImporter { store, target }
    }
}

impl Importer for BookmarksImporter {
    fn kind(&self) -> DataKind {
        DataKind::Bookmarks
    }

    fn family(&self) -> Family {
        Family::Firefox
    }

    fn probe(&self, profile: &SourceProfile) -> Probe {
        if self.target.is_none() {
            return Probe::Unavailable("Open a vault to keep bookmarks in".into());
        }
        match probe_count(profile, "places.sqlite", |c| places::read_bookmarks(c).map(|b| b.count())) {
            Ok(0) => Probe::Unavailable("No bookmarks".into()),
            Ok(n) => Probe::Available { detail: Some(count_label(n, "bookmark", "bookmarks")) },
            Err(message) => Probe::Unavailable(message),
        }
    }

    fn import(&self, cx: &ImportContext<'_>) -> Result<Outcome, ImportError> {
        let target = self.target.as_ref().ok_or_else(|| ImportError::Destination("no vault is open".into()))?;
        let places_db = cx.sqlite("places.sqlite")?.ok_or_else(|| ImportError::Source("no places.sqlite in this profile".into()))?;
        let source = places::read_bookmarks(&places_db)?;
        drop(places_db);
        let total = source.count();
        cx.progress(0, Some(total));
        cx.check_cancelled()?;
        let written = crate::bookmark_notes::write_tree(&self.store, target, Some(&cx.source_key()), &source, &|done| {
            cx.progress(done, Some(total));
            !cx.cancelled()
        })
        .map_err(destination)?;
        cx.check_cancelled()?;
        let mut outcome = Outcome { added: written.added, updated: 0, skipped: written.existing + written.deleted_here, notes: Vec::new() };
        outcome
            .notes
            .push(format!("Saved as notes in {}", if target.folder.is_empty() { "the vault".to_owned() } else { target.folder.clone() }));
        if written.deleted_here > 0 {
            outcome.notes.push(format!(
                "{} deleted here since the last import, left out",
                count_label(written.deleted_here, "bookmark", "bookmarks")
            ));
        }
        if written.left_out + source.queries_skipped > 0 {
            outcome.notes.push(format!(
                "{} left out (saved searches and bookmarklets)",
                count_label(written.left_out + source.queries_skipped, "bookmark", "bookmarks")
            ));
        }
        let pages: HashSet<String> = written.pages.into_iter().collect();
        let icons = import_icons(cx, &self.store, &pages)?;
        if icons > 0 {
            outcome.notes.push(format!("{} added", count_label(icons, "icon", "icons")));
        }
        Ok(outcome)
    }
}

/// History from places.sqlite.
pub struct HistoryImporter {
    store: Store,
}

impl HistoryImporter {
    pub fn new(store: Store) -> Self {
        HistoryImporter { store }
    }
}

impl Importer for HistoryImporter {
    fn kind(&self) -> DataKind {
        DataKind::History
    }

    fn family(&self) -> Family {
        Family::Firefox
    }

    fn probe(&self, profile: &SourceProfile) -> Probe {
        let pages = |c: &Connection| -> rusqlite::Result<u64> {
            if !places::has_table(c, "moz_places")? {
                return Ok(0);
            }
            c.query_row("SELECT count(*) FROM moz_places WHERE last_visit_date IS NOT NULL", [], |row| {
                row.get::<_, i64>(0).map(|n| n as u64)
            })
            .or_else(|_| {
                c.query_row("SELECT count(DISTINCT place_id) FROM moz_historyvisits", [], |row| row.get::<_, i64>(0).map(|n| n as u64))
            })
        };
        match probe_count(profile, "places.sqlite", pages) {
            Ok(0) => Probe::Unavailable("No history".into()),
            Ok(n) => Probe::Available { detail: Some(count_label(n, "page", "pages")) },
            Err(message) => Probe::Unavailable(message),
        }
    }

    fn import(&self, cx: &ImportContext<'_>) -> Result<Outcome, ImportError> {
        let places_db = cx.sqlite("places.sqlite")?.ok_or_else(|| ImportError::Source("no places.sqlite in this profile".into()))?;
        let total = places::visit_count(&places_db)?;
        let source = cx.source_key();
        let mut outcome = Outcome::default();
        let mut touched: HashSet<i64> = HashSet::new();
        let mut pages: HashSet<String> = HashSet::new();
        let mut done = 0u64;
        let mut failure: Option<ImportError> = None;
        let mut left_out = 0u64;
        cx.progress(0, Some(total));
        places::read_visits(&places_db, BATCH, |visits| {
            let result = (|| -> Result<(), ImportError> {
                cx.check_cancelled()?;
                let mut connection = self.store.lock();
                let transaction = connection.transaction().map_err(destination)?;
                for visit in &visits {
                    let transition = Transition::from_code(visit.visit_type).unwrap_or(Transition::Link);
                    if matches!(transition, Transition::Embed | Transition::FramedLink | Transition::Download)
                        || !crate::url::is_recordable(&visit.url)
                    {
                        left_out += 1;
                        continue;
                    }
                    let (place, _, created) =
                        ensure_place(&transaction, &visit.url, Some(&visit.title).filter(|t| !t.is_empty()).map(|t| t.as_str()))
                            .map_err(destination)?;
                    if created {
                        if visit.hidden {
                            transaction.execute("UPDATE places SET hidden = 1 WHERE id = ?1", [place]).map_err(destination)?;
                        }
                    } else if !visit.title.is_empty() {
                        transaction
                            .execute("UPDATE places SET title = ?2 WHERE id = ?1 AND title = ''", params![place, visit.title])
                            .map_err(destination)?;
                    }
                    let added = transaction
                        .prepare_cached("INSERT OR IGNORE INTO visits (place_id, time, transition, source) VALUES (?1, ?2, ?3, ?4)")
                        .and_then(|mut s| s.execute(params![place, visit.time_ms, transition.code(), source]))
                        .map_err(destination)?;
                    if added > 0 {
                        outcome.added += 1;
                        touched.insert(place);
                        if !visit.hidden {
                            pages.insert(visit.url.clone());
                        }
                    } else {
                        outcome.skipped += 1;
                    }
                }
                transaction.commit().map_err(destination)?;
                Ok(())
            })();
            done += visits.len() as u64;
            cx.progress(done, Some(total));
            match result {
                Ok(()) => true,
                Err(error) => {
                    failure = Some(error);
                    false
                }
            }
        })?;
        drop(places_db);
        // Counts and frecency once per place, after its visits are in.
        let places: Vec<i64> = touched.into_iter().collect();
        for chunk in places.chunks(BATCH) {
            let mut connection = self.store.lock();
            let transaction = connection.transaction().map_err(destination)?;
            for place in chunk {
                recompute_place(&transaction, *place).map_err(destination)?;
                let guid: String =
                    transaction.query_row("SELECT guid FROM places WHERE id = ?1", [place], |row| row.get(0)).map_err(destination)?;
                record_change(&transaction, Entity::Place, &guid, false).map_err(destination)?;
            }
            transaction.commit().map_err(destination)?;
        }
        self.store.bump();
        if let Some(error) = failure {
            return Err(error);
        }
        if left_out > 0 {
            outcome.notes.push(format!("{} left out (frames, downloads and browser pages)", count_label(left_out, "visit", "visits")));
        }
        let icons = import_icons(cx, &self.store, &pages)?;
        if icons > 0 {
            outcome.notes.push(format!("{} added", count_label(icons, "icon", "icons")));
        }
        Ok(outcome)
    }
}

/// Open tabs, from the saved session.
pub struct OpenTabsImporter {
    store: Store,
}

impl OpenTabsImporter {
    pub fn new(store: Store) -> Self {
        OpenTabsImporter { store }
    }
}

/// The newest readable session file of a profile, parsed, from copies.
fn read_session(read: &dyn Fn(&str) -> Result<Option<std::path::PathBuf>, ImportError>) -> Result<Option<serde_json::Value>, ImportError> {
    let mut best: Option<serde_json::Value> = None;
    for file in std::iter::once(session::ZEN_SESSION).chain(session::SESSION_FILES.iter().copied()) {
        let Some(path) = read(file)? else { continue };
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let Ok(text) = session::decode_mozlz4(&bytes) else {
            log::warn!("import: {file} isn’t a readable mozLz4 file");
            continue;
        };
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&text) else {
            log::warn!("import: {file} isn’t readable JSON");
            continue;
        };
        if best.as_ref().is_none_or(|b| session::collected(&value) > session::collected(b)) {
            best = Some(value);
        }
    }
    Ok(best)
}

/// The profile's open tabs, from private copies: the newest session file,
/// with spaces an older Zen named in places.sqlite.
fn load_session(cx: &ImportContext<'_>) -> Result<Option<crate::session::ImportedSession>, ImportError> {
    let Some(value) = read_session(&|file| cx.file(file))? else { return Ok(None) };
    let legacy = match cx.sqlite("places.sqlite")? {
        Some(places_db) => places::read_zen_workspaces(&places_db).unwrap_or_default(),
        None => Default::default(),
    };
    Ok(Some(session::parse(&value, &cx.source_key(), &cx.profile().label(), &legacy)))
}

/// What importing open tabs would bring, read without writing anywhere: the
/// import dialog lists Zen's spaces from it (names, emoji, tab counts) so
/// the user chooses which become workspaces. Reads private copies, as an
/// import does; call it off the UI thread.
pub fn preview_session(profile: &SourceProfile) -> Result<Option<crate::session::ImportedSession>, ImportError> {
    let snapshots = super::snapshot::Snapshots::new();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let cx = ImportContext::for_test(profile, DataKind::OpenTabs, &snapshots, &cancel);
    load_session(&cx)
}

impl Importer for OpenTabsImporter {
    fn kind(&self) -> DataKind {
        DataKind::OpenTabs
    }

    fn family(&self) -> Family {
        Family::Firefox
    }

    fn probe(&self, profile: &SourceProfile) -> Probe {
        let found = std::iter::once(session::ZEN_SESSION)
            .chain(session::SESSION_FILES.iter().copied())
            .any(|file| profile.path.join(file).is_file());
        if found { Probe::Available { detail: None } } else { Probe::Unavailable("No saved session".into()) }
    }

    fn import(&self, cx: &ImportContext<'_>) -> Result<Outcome, ImportError> {
        let imported = load_session(cx)?.ok_or_else(|| ImportError::Source("no readable saved session".into()))?;
        let tabs = imported.tab_count() as u64;
        cx.progress(tabs, Some(tabs));
        let changed = self.store.save_session(&imported).map_err(destination)?;
        let mut outcome =
            if changed { Outcome { added: tabs, ..Default::default() } } else { Outcome { skipped: tabs, ..Default::default() } };
        if !imported.spaces.is_empty() {
            outcome.notes.push(format!(
                "{} in {}",
                count_label(tabs, "tab", "tabs"),
                count_label(imported.spaces.len() as u64, "space", "spaces")
            ));
        }
        Ok(outcome)
    }
}

/// Registers this module's importers, writing `store` (and bookmark notes
/// into `target`'s vault).
pub fn register(registry: &mut super::Registry, store: &Store, target: Option<NoteTarget>) {
    registry.register(std::sync::Arc::new(BookmarksImporter::new(store.clone(), target)));
    registry.register(std::sync::Arc::new(HistoryImporter::new(store.clone())));
    registry.register(std::sync::Arc::new(OpenTabsImporter::new(store.clone())));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bookmark_notes::BookmarkIndex;
    use crate::fixtures;
    use crate::import::{Decline, ImportReport, ImportRequest, Registry};
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    struct Setup {
        _home: tempfile::TempDir,
        vault: tempfile::TempDir,
        profile: SourceProfile,
        store: Store,
        registry: Registry,
        index: Arc<BookmarkIndex>,
    }

    fn registry_for(store: &Store, vault: &Path) -> (Registry, Arc<BookmarkIndex>) {
        let index = Arc::new(BookmarkIndex::new(vault));
        index.set_ready();
        let mut registry = Registry::new();
        register(&mut registry, store, Some(NoteTarget::new(vault, index.clone())));
        (registry, index)
    }

    fn setup() -> Setup {
        let home = tempfile::tempdir().unwrap();
        fixtures::write_zen_install(home.path()).unwrap();
        let profile = crate::import::discover(home.path()).into_iter().find(|p| p.browser.id == "zen").expect("the fixture is discovered");
        let vault = tempfile::tempdir().unwrap();
        let store = Store::in_memory().unwrap();
        let (registry, index) = registry_for(&store, vault.path());
        Setup { _home: home, vault, profile, store, registry, index }
    }

    fn run(registry: &Registry, profile: &SourceProfile) -> ImportReport {
        let request = ImportRequest { profile: profile.clone(), kinds: vec![DataKind::OpenTabs, DataKind::History, DataKind::Bookmarks] };
        registry.run(&request, &|_| {}, &AtomicBool::new(false), &Decline)
    }

    fn outcome(report: &ImportReport, kind: DataKind) -> Outcome {
        report.kinds.iter().find(|k| k.kind == kind).unwrap().result.clone().unwrap()
    }

    /// Every note in the vault (vault-relative), sorted.
    fn notes(vault: &Path) -> Vec<String> {
        fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                if entry.file_type().unwrap().is_dir() {
                    walk(root, &entry.path(), out);
                } else {
                    out.push(entry.path().strip_prefix(root).unwrap().to_string_lossy().into_owned());
                }
            }
        }
        let mut out = Vec::new();
        walk(vault, vault, &mut out);
        out.sort();
        out
    }

    /// Every file in a folder with its bytes.
    fn snapshot(dir: &Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            if entry.file_type().unwrap().is_dir() {
                out.extend(snapshot(&entry.path()));
            } else {
                out.push((entry.path(), std::fs::read(entry.path()).unwrap()));
            }
        }
        out.sort();
        out
    }

    const IMPORTED_NOTES: [&str; 5] = [
        "Web bookmarks/An article.md",
        "Web bookmarks/Bookmarks menu/Zen Browser.md",
        "Web bookmarks/Reading/Tagged page.md",
        "Web bookmarks/Reading/std docs.md",
        "Web bookmarks/Rust.md",
    ];

    #[test]
    fn previews_the_spaces_without_writing_anything() {
        let setup = setup();
        let before = snapshot(&setup.profile.path);
        let session = preview_session(&setup.profile).unwrap().expect("the fixture has a session");
        let spaces: Vec<(&str, Option<&str>, usize)> =
            session.spaces.iter().map(|s| (s.name.as_str(), s.icon.as_deref(), s.tabs.len())).collect();
        assert_eq!(spaces, [("Work", Some("💼"), 3), ("Personal", Some("🏠"), 2), ("Archive", Some("🗄️"), 1)]);
        assert_eq!(session.essentials.len(), 1);
        assert_eq!(session.source, setup.profile.key());
        assert_eq!(snapshot(&setup.profile.path), before, "the source is unchanged");
        assert!(setup.store.session(&setup.profile.key()).unwrap().is_none(), "a preview saves nothing");
    }

    #[test]
    fn probes_the_fixture() {
        let setup = setup();
        let probes: Vec<(DataKind, Probe)> = setup.registry.available(&setup.profile);
        assert_eq!(
            probes,
            [
                (DataKind::Bookmarks, Probe::Available { detail: Some("5 bookmarks".into()) }),
                (DataKind::History, Probe::Available { detail: Some("8 pages".into()) }),
                (DataKind::OpenTabs, Probe::Available { detail: None }),
            ]
        );
        let mut without_vault = Registry::new();
        register(&mut without_vault, &setup.store, None);
        assert!(!without_vault.available(&setup.profile)[0].1.available(), "bookmarks need a vault");
    }

    #[test]
    fn imports_a_synthetic_zen_profile() {
        let Setup { _home, vault, profile, store, registry, index } = setup();
        let _ = (&vault, &store, &index);
        let before = snapshot(&profile.path);
        let report = run(&registry, &profile);
        assert_eq!(snapshot(&profile.path), before, "the source profile is never written");
        assert!(!report.cancelled);
        assert_eq!(outcome(&report, DataKind::Bookmarks).added, fixtures::IMPORTED_BOOKMARKS);
        assert_eq!(outcome(&report, DataKind::History).added, fixtures::IMPORTED_VISITS);
        assert_eq!(outcome(&report, DataKind::OpenTabs).added, fixtures::SESSION_TABS as u64);

        // Bookmarks as notes: the toolbar and Other bookmarks in the folder
        // itself, the menu in a subfolder, folders as folders, no separator
        // or saved search.
        assert_eq!(notes(vault.path()), IMPORTED_NOTES);
        let rust = std::fs::read_to_string(vault.path().join("Web bookmarks/Rust.md")).unwrap();
        assert_eq!(
            rust,
            "---\nurl: \"https://www.rust-lang.org/\"\ndate: \"2026-10-04\"\ntags:\n  - \"web-bookmark\"\n  - \"lang\"\n---\n"
        );
        assert_eq!(index.notes_for("https://example.org/tagged")[0].tags, ["web-bookmark", "reading"]);
        assert!(store.is_bookmarked("https://zen-browser.app/").unwrap(), "the store's copy follows at once");
        assert!(report.summary()[0].starts_with("Bookmarks: 5 added"));

        // History: counts, typed visits, hidden redirects, no frames or browser pages.
        let rust = store.place("https://www.rust-lang.org/").unwrap().unwrap();
        assert_eq!((rust.visit_count, rust.typed_count, rust.title.as_str()), (2, 1, "Rust Programming Language"));
        assert!(rust.bookmarked);
        assert_eq!(store.icon(rust.icon.expect("an icon from favicons.sqlite")).unwrap().unwrap(), fixtures::PNG);
        assert!(store.place("https://zen-browser.app/").unwrap().unwrap().icon.is_none(), "SVG icons are left out");
        assert!(store.place("https://ads.example.net/frame").unwrap().is_none());
        assert!(store.place("about:preferences").unwrap().is_none());
        assert_eq!(store.place("https://news.example.com/redirect").unwrap().unwrap().visit_count, 1);
        let listed: Vec<String> =
            store.history(&crate::HistoryQuery { limit: 50, ..Default::default() }).unwrap().into_iter().map(|e| e.url).collect();
        assert!(!listed.contains(&"https://news.example.com/redirect".to_owned()), "hidden places aren't listed");
        assert_eq!(store.suggest("rust", 3).unwrap()[0].url, "https://www.rust-lang.org/");

        // Open tabs: Zen's newer file, spaces in order, essentials apart.
        let session = store.session(&profile.key()).unwrap().unwrap();
        assert_eq!(session.essentials.iter().map(|t| t.url.as_str()).collect::<Vec<_>>(), ["https://mail.example.com/"]);
        let spaces: Vec<(&str, usize)> = session.spaces.iter().map(|s| (s.name.as_str(), s.tabs.len())).collect();
        assert_eq!(spaces, [("Work", 3), ("Personal", 2), ("Archive", 1)]);
        assert!(session.spaces[0].tabs[0].pinned);
        assert!(session.spaces[0].tabs.iter().any(|t| t.selected));
        assert_eq!(session.spaces[1].tabs[0].folder.as_deref(), Some("Cooking"));
        assert_eq!(session.spaces[2].icon.as_deref(), Some("🗄️"), "named from an older Zen's table");
    }

    #[test]
    fn importing_again_adds_nothing() {
        let Setup { _home, vault, profile, store, registry, index } = setup();
        let _ = (&vault, &store, &index);
        run(&registry, &profile);
        let counts = |store: &Store| -> (i64, i64) {
            let connection = store.lock();
            let count = |sql: &str| connection.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
            (count("SELECT count(*) FROM visits"), count("SELECT count(*) FROM places"))
        };
        let (first, files) = (counts(&store), notes(vault.path()));
        let report = run(&registry, &profile);
        assert_eq!(counts(&store), first);
        assert_eq!(notes(vault.path()), files);
        for kind in [DataKind::Bookmarks, DataKind::History, DataKind::OpenTabs] {
            assert_eq!(outcome(&report, kind).added, 0, "{kind:?}");
        }
        assert_eq!(outcome(&report, DataKind::Bookmarks).skipped, fixtures::IMPORTED_BOOKMARKS);
        assert_eq!(outcome(&report, DataKind::History).skipped, fixtures::IMPORTED_VISITS);
    }

    #[test]
    fn renamed_notes_are_followed_and_deleted_ones_stay_deleted() {
        let Setup { _home, vault, profile, store, registry, index } = setup();
        let _ = (&vault, &store, &index);
        run(&registry, &profile);
        let root = vault.path();
        // The user renames and moves one note, deletes another, and the
        // vault watcher reports both.
        std::fs::create_dir_all(root.join("Programming")).unwrap();
        std::fs::rename(root.join("Web bookmarks/Rust.md"), root.join("Programming/The Rust language.md")).unwrap();
        std::fs::remove_file(root.join("Web bookmarks/Reading/std docs.md")).unwrap();
        index.notes_changed(
            &["Programming/The Rust language.md".into()],
            &["Web bookmarks/Rust.md".into(), "Web bookmarks/Reading/std docs.md".into()],
        );
        store.delete_place("https://doc.rust-lang.org/std/").unwrap();
        let report = run(&registry, &profile);
        assert_eq!(outcome(&report, DataKind::Bookmarks).added, 0);
        let files = notes(root);
        assert!(
            files.contains(&"Programming/The Rust language.md".to_owned()) && !files.contains(&"Web bookmarks/Rust.md".to_owned()),
            "{files:?}"
        );
        assert!(!files.contains(&"Web bookmarks/Reading/std docs.md".to_owned()), "deleted here stays deleted");
        assert!(outcome(&report, DataKind::Bookmarks).notes.iter().any(|n| n.starts_with("1 bookmark deleted here")));
        assert_eq!(store.place("https://doc.rust-lang.org/std/").unwrap().unwrap().visit_count, 3, "asked-for history comes back");
    }

    #[test]
    fn a_page_that_already_has_a_note_gets_no_second() {
        let Setup { _home, vault, profile, store, registry, index } = setup();
        let _ = (&vault, &store, &index);
        std::fs::create_dir_all(vault.path().join("Notes")).unwrap();
        std::fs::write(vault.path().join("Notes/About Rust.md"), "---\nurl: https://www.rust-lang.org\n---\nMy thoughts.\n").unwrap();
        index.notes_changed(&["Notes/About Rust.md".into()], &[]);
        let report = run(&registry, &profile);
        assert_eq!(outcome(&report, DataKind::Bookmarks).added, fixtures::IMPORTED_BOOKMARKS - 1);
        assert!(!vault.path().join("Web bookmarks/Rust.md").exists());
        assert_eq!(
            std::fs::read_to_string(vault.path().join("Notes/About Rust.md")).unwrap(),
            "---\nurl: https://www.rust-lang.org\n---\nMy thoughts.\n",
            "left as it was"
        );
    }

    #[test]
    fn the_retired_tree_moves_into_the_vault() {
        // A version 1 store's tree, read and written as notes.
        let store = Store::in_memory().unwrap();
        let vault = tempfile::tempdir().unwrap();
        let (_registry, index) = registry_for(&store, vault.path());
        let tree = places::SourceBookmarks {
            roots: vec![(
                "unfiled_____",
                vec![places::SourceBookmark {
                    id: 1,
                    guid: "g1".into(),
                    kind: 1,
                    title: "Mine".into(),
                    url: Some("https://mine.example/".into()),
                    added_ms: 0,
                    modified_ms: 0,
                    children: Vec::new(),
                }],
            )],
            ..Default::default()
        };
        let written =
            crate::bookmark_notes::write_tree(&store, &NoteTarget::new(vault.path(), index.clone()), None, &tree, &|_| true).unwrap();
        assert_eq!(written.added, 1);
        assert_eq!(notes(vault.path()), ["Web bookmarks/Mine.md"]);
        // Again (an interrupted migration rerun): nothing doubles.
        assert_eq!(
            crate::bookmark_notes::write_tree(&store, &NoteTarget::new(vault.path(), index), None, &tree, &|_| true).unwrap().added,
            0
        );
    }

    #[test]
    fn reads_an_old_schema() {
        // Before Firefox 29: no GUIDs, roots named in moz_bookmarks_roots,
        // no `typed` or `hidden` on places.
        let home = tempfile::tempdir().unwrap();
        let profile_dir = home.path().join("old.default");
        std::fs::create_dir_all(&profile_dir).unwrap();
        let connection = Connection::open(profile_dir.join("places.sqlite")).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url LONGVARCHAR, title LONGVARCHAR, rev_host LONGVARCHAR, visit_count INTEGER DEFAULT 0);
                 CREATE TABLE moz_historyvisits (id INTEGER PRIMARY KEY, from_visit INTEGER, place_id INTEGER, visit_date INTEGER, visit_type INTEGER, session INTEGER);
                 CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER DEFAULT NULL, parent INTEGER, position INTEGER, title LONGVARCHAR, keyword_id INTEGER, folder_type TEXT, dateAdded INTEGER, lastModified INTEGER);
                 CREATE TABLE moz_bookmarks_roots (root_name VARCHAR(16) UNIQUE, folder_id INTEGER);
                 INSERT INTO moz_places VALUES (1, 'https://old.example/', 'Old page', '', 1);
                 INSERT INTO moz_historyvisits VALUES (1, 0, 1, 1300000000000000, 1, 0);
                 INSERT INTO moz_bookmarks VALUES (1, 2, NULL, 0, 0, '', NULL, NULL, 0, 0), (2, 2, NULL, 1, 0, 'Bookmarks Menu', NULL, NULL, 0, 0), (3, 2, NULL, 1, 1, 'Bookmarks Toolbar', NULL, NULL, 0, 0),
                   (4, 2, NULL, 1, 2, 'Tags', NULL, NULL, 0, 0), (5, 2, NULL, 1, 3, 'Unsorted', NULL, NULL, 0, 0), (6, 1, 1, 3, 0, 'Old page', NULL, NULL, 1300000000000000, 1300000000000000);
                 INSERT INTO moz_bookmarks_roots VALUES ('places', 1), ('menu', 2), ('toolbar', 3), ('tags', 4), ('unfiled', 5);",
            )
            .unwrap();
        drop(connection);
        let profile = SourceProfile {
            browser: crate::import::profiles::browser("firefox").unwrap(),
            name: "old".into(),
            path: profile_dir,
            default: true,
        };
        let store = Store::in_memory().unwrap();
        let vault = tempfile::tempdir().unwrap();
        let (registry, _index) = registry_for(&store, vault.path());
        let report = registry.run(
            &ImportRequest { profile, kinds: vec![DataKind::Bookmarks, DataKind::History] },
            &|_| {},
            &AtomicBool::new(false),
            &Decline,
        );
        assert_eq!(outcome(&report, DataKind::Bookmarks).added, 1);
        assert_eq!(outcome(&report, DataKind::History).added, 1);
        assert_eq!(notes(vault.path()), ["Web bookmarks/Old page.md"]);
        assert_eq!(store.place("https://old.example/").unwrap().unwrap().last_visit, Some(1_300_000_000_000));
    }

    #[test]
    fn a_profile_without_places_reports_why() {
        let home = tempfile::tempdir().unwrap();
        let profile = SourceProfile {
            browser: crate::import::profiles::browser("zen").unwrap(),
            name: "empty".into(),
            path: home.path().to_owned(),
            default: true,
        };
        let store = Store::in_memory().unwrap();
        let vault = tempfile::tempdir().unwrap();
        let (registry, _index) = registry_for(&store, vault.path());
        assert!(registry.available(&profile).iter().all(|(_, probe)| !probe.available()));
        let report = registry.run(&ImportRequest { profile, kinds: vec![DataKind::History] }, &|_| {}, &AtomicBool::new(false), &Decline);
        assert!(report.kinds[0].result.as_ref().unwrap_err().contains("places.sqlite"));
    }

    #[test]
    fn cancelling_mid_history_keeps_whole_batches() {
        let Setup { _home, vault, profile, store, registry, index } = setup();
        let _ = (&vault, &store, &index);
        let cancel = AtomicBool::new(false);
        let request = ImportRequest { profile: profile.clone(), kinds: vec![DataKind::History, DataKind::OpenTabs] };
        let report = registry.run(
            &request,
            &|event| {
                if let crate::import::ImportEvent::Progress { kind: DataKind::History, done: 0, .. } = event {
                    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            },
            &cancel,
            &Decline,
        );
        assert!(report.cancelled);
        assert!(report.kinds.iter().all(|k| k.result.is_err()));
        assert_eq!(store.history_count().unwrap(), 0);
    }
}
