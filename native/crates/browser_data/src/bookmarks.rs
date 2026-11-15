//! The store's side of bookmarks, which live as notes (`bookmark_notes.rs`):
//!
//! - **`bookmark_index`**, a derived copy of the vault's bookmark notes (one
//!   row per normalized address: its address, a title, tags, when it was
//!   bookmarked), kept in step with [`Store::sync_bookmarks`] whenever the
//!   vault's bookmarks change. It is what lets suggestions rank bookmarks
//!   with history in one query, and gives a bookmarked place its frecency
//!   bonus. It can always be rebuilt from the vault; nothing reads it as
//!   the bookmarks themselves.
//! - **Import provenance:** which address each imported source bookmark
//!   became (`import_map`, kind `bookmark-url`), so re-imports recognise
//!   what came before, wherever its note has moved since.
//! - **The retired bookmark tree** (schema 1's `bookmarks`, renamed by
//!   version 2), read once so the app can write it into the vault as notes,
//!   then dropped.

use crate::history::{ensure_place, recompute_place};
use crate::import::firefox::places::{SourceBookmark, SourceBookmarks};
use crate::store::{Result, Store, now_ms};
use crate::url::normalize;
use rusqlite::{Connection, OptionalExtension as _, params};
use std::collections::HashMap;

/// One bookmarked address, as the vault's notes have it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookmarkRef {
    pub url: String,
    pub title: String,
    pub tags: Vec<String>,
    /// When it was bookmarked (ms; 0 if unknown).
    pub added: i64,
}

impl From<&crate::bookmark_notes::BookmarkNote> for BookmarkRef {
    fn from(note: &crate::bookmark_notes::BookmarkNote) -> Self {
        BookmarkRef { url: note.url.clone(), title: note.title.clone(), tags: note.tags.clone(), added: note.added_ms() }
    }
}

/// Recomputes the places of a normalized address after its bookmark
/// changed; places nothing holds any more go.
fn refresh_key(connection: &Connection, key: &str) -> rusqlite::Result<()> {
    let places: Vec<i64> = connection
        .prepare_cached("SELECT id FROM places WHERE key = ?1")?
        .query_map([key], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for place in places {
        if !recompute_place(connection, place)? {
            connection.execute("DELETE FROM places WHERE id = ?1", [place])?;
        }
    }
    Ok(())
}

impl Store {
    /// Makes `bookmark_index` match the vault's bookmarks (several notes for
    /// one address are one row: the first's title, every note's tags, the
    /// earliest date). Each newly bookmarked address gets a place, so it is
    /// suggested before it's visited. Returns how many rows changed.
    pub fn sync_bookmarks(&self, bookmarks: &[BookmarkRef]) -> Result<usize> {
        let mut wanted: HashMap<String, (String, String, Vec<String>, i64)> = HashMap::new();
        for bookmark in bookmarks {
            let key = normalize(&bookmark.url);
            let entry = wanted.entry(key).or_insert_with(|| (bookmark.url.clone(), bookmark.title.clone(), Vec::new(), bookmark.added));
            for tag in &bookmark.tags {
                if !entry.2.contains(tag) {
                    entry.2.push(tag.clone());
                }
            }
            if bookmark.added > 0 && (entry.3 == 0 || bookmark.added < entry.3) {
                entry.3 = bookmark.added;
            }
        }
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        let existing: HashMap<String, (String, String, String, i64)> = {
            let mut statement = transaction.prepare("SELECT key, url, title, tags, added FROM bookmark_index")?;
            statement
                .query_map([], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))))?
                .collect::<rusqlite::Result<_>>()?
        };
        let mut changed = 0;
        let now = now_ms();
        for (key, (url, title, tags, added)) in &wanted {
            let tags = tags.join(" ");
            let same = existing.get(key).is_some_and(|(u, t, g, a)| u == url && t == title && *g == tags && (*a == *added || *added == 0));
            if same {
                continue;
            }
            let added = if *added > 0 { *added } else { existing.get(key).map_or(now, |(_, _, _, a)| *a) };
            transaction.execute(
                "INSERT INTO bookmark_index (key, url, title, tags, added) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(key) DO UPDATE SET url = excluded.url, title = excluded.title, tags = excluded.tags, added = excluded.added",
                params![key, url, title, tags, added],
            )?;
            ensure_place(&transaction, url, None)?;
            refresh_key(&transaction, key)?;
            changed += 1;
        }
        for key in existing.keys().filter(|key| !wanted.contains_key(*key)) {
            transaction.execute("DELETE FROM bookmark_index WHERE key = ?1", [key])?;
            refresh_key(&transaction, key)?;
            changed += 1;
        }
        transaction.commit()?;
        drop(connection);
        if changed > 0 {
            self.bump();
        }
        Ok(changed)
    }

    /// Whether the vault bookmarks `url` (as last synced).
    pub fn is_bookmarked(&self, url: &str) -> Result<bool> {
        Ok(self.lock().query_row("SELECT EXISTS (SELECT 1 FROM bookmark_index WHERE key = ?1)", [normalize(url)], |row| row.get(0))?)
    }

    /// How many addresses are bookmarked (as last synced).
    pub fn bookmark_count(&self) -> Result<i64> {
        Ok(self.lock().query_row("SELECT count(*) FROM bookmark_index", [], |row| row.get(0))?)
    }

    /// The address a source bookmark became when it was imported.
    pub fn imported_bookmark(&self, source: &str, source_id: &str) -> Result<Option<String>> {
        Ok(self
            .lock()
            .query_row(
                "SELECT guid FROM import_map WHERE source = ?1 AND kind = 'bookmark-url' AND source_id = ?2",
                params![source, source_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Records the address a source bookmark became.
    pub fn record_imported_bookmark(&self, source: &str, source_id: &str, url: &str) -> Result<()> {
        self.lock().execute(
            "INSERT OR REPLACE INTO import_map (source, kind, source_id, guid) VALUES (?1, 'bookmark-url', ?2, ?3)",
            params![source, source_id, url],
        )?;
        Ok(())
    }

    /// The retired bookmark tree (schema 1), in the shape the Firefox
    /// reader gives, for writing into the vault; None once retired.
    pub fn legacy_bookmarks(&self) -> Result<Option<SourceBookmarks>> {
        let connection = self.lock();
        let exists: bool = connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'legacy_bookmarks')",
            [],
            |row| row.get(0),
        )?;
        if !exists {
            return Ok(None);
        }
        let mut by_parent: HashMap<Option<i64>, Vec<(SourceBookmark, i64)>> = HashMap::new();
        let mut roots: HashMap<String, i64> = HashMap::new();
        {
            let mut statement = connection
                .prepare("SELECT id, guid, parent, kind, title, url, added, modified FROM legacy_bookmarks ORDER BY parent, position")?;
            let rows = statement.query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, i64>(7)?,
                ))
            })?;
            for row in rows {
                let (id, guid, parent, kind, title, url, added, modified) = row?;
                roots.insert(guid.clone(), id);
                by_parent.entry(parent).or_default().push((
                    SourceBookmark { id, guid, kind, title, url, added_ms: added, modified_ms: modified, children: Vec::new() },
                    id,
                ));
            }
        }
        let mut tags: HashMap<String, Vec<String>> = HashMap::new();
        {
            let mut statement = connection.prepare(
                "SELECT b.url, t.tag FROM legacy_bookmark_tags t JOIN legacy_bookmarks b ON b.id = t.bookmark_id WHERE b.url IS NOT NULL",
            )?;
            for row in statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))? {
                let (url, tag) = row?;
                tags.entry(url).or_default().push(tag);
            }
        }
        fn build(parent: i64, by_parent: &mut HashMap<Option<i64>, Vec<(SourceBookmark, i64)>>, depth: usize) -> Vec<SourceBookmark> {
            let children = by_parent.remove(&Some(parent)).unwrap_or_default();
            children
                .into_iter()
                .map(|(mut item, id)| {
                    if item.kind == 2 && depth < 200 {
                        item.children = build(id, by_parent, depth + 1);
                    }
                    item
                })
                .collect()
        }
        let mut out = SourceBookmarks { tags, ..Default::default() };
        for guid in ["toolbar_____", "menu________", "unfiled_____", "mobile______"] {
            if let Some(id) = roots.get(guid).copied() {
                out.roots.push((guid, build(id, &mut by_parent, 0)));
            }
        }
        Ok(Some(out))
    }

    /// Drops the retired bookmark tree, once it is in the vault.
    pub fn retire_legacy_bookmarks(&self) -> Result<()> {
        self.lock().execute_batch("DROP TABLE IF EXISTS legacy_bookmark_tags; DROP TABLE IF EXISTS legacy_bookmarks;")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{Transition, Visit};

    fn reference(url: &str, title: &str) -> BookmarkRef {
        BookmarkRef { url: url.into(), title: title.into(), tags: Vec::new(), added: 1_792_000_000_000 }
    }

    #[test]
    fn syncs_the_vaults_bookmarks_and_their_ranking() {
        let store = Store::in_memory().unwrap();
        store
            .record_visit(&Visit { url: "https://a.com/".into(), title: None, time: 1_792_000_000_000, transition: Transition::Link })
            .unwrap();
        let unbookmarked = store.place("https://a.com/").unwrap().unwrap().frecency.unwrap();
        // Spelled differently in the note: still the same page.
        assert_eq!(store.sync_bookmarks(&[reference("HTTPS://A.com", "A"), reference("https://b.com/x", "B")]).unwrap(), 2);
        assert!(store.is_bookmarked("https://a.com/").unwrap());
        assert!(store.place("https://a.com/").unwrap().unwrap().frecency.unwrap() > unbookmarked);
        // A bookmark never visited has a place, so it is suggested.
        assert!(store.place("https://b.com/x").unwrap().unwrap().bookmarked);
        assert_eq!(
            store.sync_bookmarks(&[reference("HTTPS://A.com", "A"), reference("https://b.com/x", "B")]).unwrap(),
            0,
            "nothing changed"
        );
        // Unbookmarked: the visited place stays without its bonus; the other goes.
        assert_eq!(store.sync_bookmarks(&[]).unwrap(), 2);
        assert!(!store.is_bookmarked("https://a.com/").unwrap());
        assert!((store.place("https://a.com/").unwrap().unwrap().frecency.unwrap() - unbookmarked).abs() < 1e-9);
        assert!(store.place("https://b.com/x").unwrap().is_none());
        assert_eq!(store.bookmark_count().unwrap(), 0);
    }

    #[test]
    fn import_provenance() {
        let store = Store::in_memory().unwrap();
        assert_eq!(store.imported_bookmark("zen:p", "abc").unwrap(), None);
        store.record_imported_bookmark("zen:p", "abc", "https://a.com/").unwrap();
        assert_eq!(store.imported_bookmark("zen:p", "abc").unwrap().as_deref(), Some("https://a.com/"));
    }

    #[test]
    fn version_two_retires_the_tree_and_keeps_what_it_held() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(crate::store::FILE_NAME);
        // A version 1 database with a tree and an imported bookmark.
        {
            let connection = Connection::open(&path).unwrap();
            let crate::store::Step::Sql(first) = &crate::store::MIGRATIONS[0] else { panic!() };
            connection.execute_batch(first).unwrap();
            connection.pragma_update(None, "user_version", 1).unwrap();
            connection
                .execute_batch(
                    "INSERT INTO bookmarks (id, guid, parent, kind, position, title, added, modified) VALUES (1, 'root________', NULL, 2, 0, '', 0, 0), (2, 'toolbar_____', 1, 2, 0, 'Bookmarks toolbar', 0, 0), (3, 'unfiled_____', 1, 2, 1, 'Other bookmarks', 0, 0);
                     INSERT INTO bookmarks (id, guid, parent, kind, position, title, url, added, modified) VALUES (4, 'folderguid01', 2, 2, 0, 'Reading', NULL, 5, 5), (5, 'bookmarkg001', 4, 1, 0, 'Rust', 'https://rust-lang.org/', 7, 7), (6, 'bookmarkg002', 3, 1, 0, 'Mine', 'https://mine.example/', 8, 8);
                     INSERT INTO bookmark_tags VALUES (5, 'lang');
                     INSERT INTO places (guid, url, title, host) VALUES ('p1', 'https://Rust-Lang.org/', '', 'rust-lang.org');
                     INSERT INTO import_map VALUES ('zen:p', 'bookmark', 'srcguid', 'bookmarkg001');",
                )
                .unwrap();
        }
        let store = Store::open(&path).unwrap();
        let legacy = store.legacy_bookmarks().unwrap().unwrap();
        assert_eq!(legacy.count(), 2);
        let toolbar = &legacy.roots.iter().find(|(root, _)| *root == "toolbar_____").unwrap().1;
        assert_eq!((toolbar[0].title.as_str(), toolbar[0].children[0].title.as_str()), ("Reading", "Rust"));
        assert_eq!(legacy.tags["https://rust-lang.org/"], ["lang"]);
        assert_eq!(store.imported_bookmark("zen:p", "srcguid").unwrap().as_deref(), Some("https://rust-lang.org/"));
        let key: String = store.lock().query_row("SELECT key FROM places WHERE guid = 'p1'", [], |r| r.get(0)).unwrap();
        assert_eq!(key, "https://rust-lang.org/");
        store.retire_legacy_bookmarks().unwrap();
        assert!(store.legacy_bookmarks().unwrap().is_none());
    }
}
