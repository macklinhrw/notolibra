//! Browsing history: places (one per address) and their visits.
//!
//! A *place* is an address with its title, host, counts, last visit and
//! frecency (`frecency.rs`); a *visit* is one load of it, at a time, with
//! how it was reached (its [`Transition`]). Visits are unique per place and
//! millisecond, which is what makes re-imports add nothing twice. Places
//! that lose their last visit go too, unless a bookmark holds them.

use crate::frecency;
use crate::store::{Entity, Result, Store, new_guid, now_ms, record_change};
use rusqlite::{Connection, OptionalExtension as _, params};

/// How a page was reached. The numbers are Firefox's `visit_type`s, so
/// imported visits keep theirs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Transition {
    /// A link, a redirect's target, back and forward, a page opening itself.
    Link = 1,
    /// Typed into the address bar, or chosen from its suggestions.
    Typed = 2,
    /// Opened from a bookmark.
    Bookmark = 3,
    /// A frame inside another page (imported only; never listed).
    Embed = 4,
    PermanentRedirect = 5,
    TemporaryRedirect = 6,
    Download = 7,
    /// A link followed inside a frame (imported only; never listed).
    FramedLink = 8,
    Reload = 9,
}

impl Transition {
    pub fn from_code(code: i64) -> Option<Transition> {
        Some(match code {
            1 => Transition::Link,
            2 => Transition::Typed,
            3 => Transition::Bookmark,
            4 => Transition::Embed,
            5 => Transition::PermanentRedirect,
            6 => Transition::TemporaryRedirect,
            7 => Transition::Download,
            8 => Transition::FramedLink,
            9 => Transition::Reload,
            _ => return None,
        })
    }

    pub fn code(self) -> i64 {
        self as i64
    }

    /// What a visit adds to frecency (Firefox's `places.frecency.*VisitBonus`).
    pub fn weight(self) -> f64 {
        match self {
            Transition::Typed => 2000.,
            Transition::Link => 100.,
            Transition::Bookmark => 75.,
            Transition::PermanentRedirect => 50.,
            Transition::Embed | Transition::TemporaryRedirect | Transition::Download | Transition::FramedLink | Transition::Reload => 0.,
        }
    }

    /// Whether the visit counts in a place's visit count (Firefox leaves out
    /// frames, downloads and reloads).
    pub fn counts(self) -> bool {
        !matches!(self, Transition::Embed | Transition::FramedLink | Transition::Download | Transition::Reload)
    }
}

/// A visit to record.
#[derive(Clone, Debug, PartialEq)]
pub struct Visit {
    pub url: String,
    /// The page's title, when known at the time.
    pub title: Option<String>,
    /// Milliseconds since the Unix epoch.
    pub time: i64,
    pub transition: Transition,
}

/// One place, as history lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryEntry {
    pub id: i64,
    pub guid: String,
    pub url: String,
    pub title: String,
    pub host: String,
    pub visit_count: i64,
    pub typed_count: i64,
    pub last_visit: Option<i64>,
    pub bookmarked: bool,
    /// The place's favicon (`Store::icon`).
    pub icon: Option<i64>,
    /// The stored frecency (`frecency.rs`).
    pub frecency: Option<f64>,
}

/// One visit, for a day-by-day view.
#[derive(Clone, Debug, PartialEq)]
pub struct VisitEntry {
    pub id: i64,
    pub place_id: i64,
    pub url: String,
    pub title: String,
    pub time: i64,
    pub transition: Transition,
    pub icon: Option<i64>,
}

/// What `Store::history` lists.
#[derive(Clone, Debug, Default)]
pub struct HistoryQuery {
    /// Words that must each appear in the address or title (case-insensitive).
    pub text: String,
    /// Only places last visited in `[from, to)` (milliseconds).
    pub from: Option<i64>,
    pub to: Option<i64>,
    /// The page after this one: the last entry's (last visit, id).
    pub after: Option<(i64, i64)>,
    pub limit: usize,
}

pub(crate) const PLACE_COLUMNS: &str = "p.id, p.guid, p.url, p.title, p.host, p.visit_count, p.typed_count, p.last_visit, \
     EXISTS (SELECT 1 FROM bookmark_index b WHERE b.key = p.key), p.icon_id, p.frecency";

pub(crate) fn place_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryEntry> {
    Ok(HistoryEntry {
        id: row.get(0)?,
        guid: row.get(1)?,
        url: row.get(2)?,
        title: row.get(3)?,
        host: row.get(4)?,
        visit_count: row.get(5)?,
        typed_count: row.get(6)?,
        last_visit: row.get(7)?,
        bookmarked: row.get(8)?,
        icon: row.get(9)?,
        frecency: row.get(10)?,
    })
}

/// A `LIKE` pattern matching `word` anywhere (escaping `%`, `_` and `\`).
pub(crate) fn like_pattern(word: &str) -> String {
    let mut pattern = String::from("%");
    for c in word.chars() {
        if matches!(c, '%' | '_' | '\\') {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    pattern.push('%');
    pattern
}

/// The place for `url`, created if missing: (id, guid, created).
pub(crate) fn ensure_place(connection: &Connection, url: &str, title: Option<&str>) -> rusqlite::Result<(i64, String, bool)> {
    if let Some((id, guid)) = connection
        .prepare_cached("SELECT id, guid FROM places WHERE url = ?1")?
        .query_row([url], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?
    {
        return Ok((id, guid, false));
    }
    let guid = new_guid();
    connection.prepare_cached("INSERT INTO places (guid, url, title, host, key) VALUES (?1, ?2, ?3, ?4, ?5)")?.execute(params![
        guid,
        url,
        title.unwrap_or(""),
        crate::url::host(url),
        crate::url::normalize(url)
    ])?;
    Ok((connection.last_insert_rowid(), guid, true))
}

/// Brings a place's counts, last visit and frecency up to date with its
/// visits and bookmarks. Returns whether the place still has a reason to
/// exist (a visit or a bookmark).
pub(crate) fn recompute_place(connection: &Connection, place_id: i64) -> rusqlite::Result<bool> {
    let mut visits = Vec::new();
    {
        let mut statement = connection.prepare_cached("SELECT time, transition FROM visits WHERE place_id = ?1")?;
        let rows = statement.query_map([place_id], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))?;
        for row in rows {
            let (time, code) = row?;
            visits.push((time, Transition::from_code(code).unwrap_or(Transition::Link)));
        }
    }
    let bookmarked: Option<i64> = connection
        .prepare_cached("SELECT MIN(b.added) FROM bookmark_index b JOIN places p ON b.key = p.key WHERE p.id = ?1")?
        .query_row([place_id], |row| row.get(0))?;
    let visit_count = visits.iter().filter(|(_, t)| t.counts()).count() as i64;
    let typed_count = visits.iter().filter(|(_, t)| *t == Transition::Typed).count() as i64;
    let last_visit = visits.iter().map(|(time, _)| *time).max();
    let score = frecency::score(
        visits
            .iter()
            .map(|(time, transition)| (transition.weight(), *time))
            .chain(bookmarked.map(|added| (frecency::BOOKMARK_BONUS, added))),
    );
    connection
        .prepare_cached("UPDATE places SET visit_count = ?2, typed_count = ?3, last_visit = ?4, frecency = ?5 WHERE id = ?1")?
        .execute(params![place_id, visit_count, typed_count, last_visit, score])?;
    Ok(!visits.is_empty() || bookmarked.is_some())
}

/// Deletes a place unless something still holds it, logging the change.
fn settle_place(connection: &Connection, place_id: i64) -> rusqlite::Result<()> {
    let guid: Option<String> = connection.query_row("SELECT guid FROM places WHERE id = ?1", [place_id], |row| row.get(0)).optional()?;
    let Some(guid) = guid else { return Ok(()) };
    if recompute_place(connection, place_id)? {
        record_change(connection, Entity::Place, &guid, false)?;
    } else {
        connection.execute("DELETE FROM places WHERE id = ?1", [place_id])?;
        record_change(connection, Entity::Place, &guid, true)?;
    }
    Ok(())
}

impl Store {
    /// Records a visit, unless history is off or the address isn't one
    /// history keeps (`url::is_recordable`). Returns the place's id.
    pub fn record_visit(&self, visit: &Visit) -> Result<Option<i64>> {
        if !crate::url::is_recordable(&visit.url) || !self.records_history() {
            return Ok(None);
        }
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        let title = visit.title.as_deref().filter(|t| !t.is_empty());
        let (place_id, guid, _) = ensure_place(&transaction, &visit.url, title)?;
        if let Some(title) = title {
            transaction.execute("UPDATE places SET title = ?2 WHERE id = ?1", params![place_id, title])?;
        }
        // Two loads in the same millisecond are one visit.
        transaction.execute(
            "INSERT OR IGNORE INTO visits (place_id, time, transition) VALUES (?1, ?2, ?3)",
            params![place_id, visit.time, visit.transition.code()],
        )?;
        if visit.transition.weight() > 0. {
            transaction.execute("UPDATE places SET hidden = 0 WHERE id = ?1", [place_id])?;
        }
        recompute_place(&transaction, place_id)?;
        record_change(&transaction, Entity::Place, &guid, false)?;
        transaction.commit()?;
        self.bump();
        Ok(Some(place_id))
    }

    /// Updates a recorded page's title (pages name themselves after loading).
    pub fn set_title(&self, url: &str, title: &str) -> Result<bool> {
        if title.is_empty() || !self.records_history() {
            return Ok(false);
        }
        let connection = self.lock();
        let guid: Option<String> = connection
            .query_row("SELECT guid FROM places WHERE url = ?1 AND title != ?2", params![url, title], |row| row.get(0))
            .optional()?;
        let Some(guid) = guid else { return Ok(false) };
        connection.execute("UPDATE places SET title = ?2 WHERE url = ?1", params![url, title])?;
        record_change(&connection, Entity::Place, &guid, false)?;
        drop(connection);
        self.bump();
        Ok(true)
    }

    /// The place for an address.
    pub fn place(&self, url: &str) -> Result<Option<HistoryEntry>> {
        let connection = self.lock();
        let sql = format!("SELECT {PLACE_COLUMNS} FROM places p WHERE p.url = ?1");
        Ok(connection.query_row(&sql, [url], place_row).optional()?)
    }

    /// Places with visits, most recently visited first (Firefox's History
    /// view), filtered and paged by `query`.
    pub fn history(&self, query: &HistoryQuery) -> Result<Vec<HistoryEntry>> {
        let mut sql = format!("SELECT {PLACE_COLUMNS} FROM places p WHERE p.last_visit IS NOT NULL AND p.hidden = 0");
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        for word in query.text.split_whitespace() {
            values.push(like_pattern(word).into());
            let n = values.len();
            sql.push_str(&format!(" AND (p.url LIKE ?{n} ESCAPE '\\' OR p.title LIKE ?{n} ESCAPE '\\')"));
        }
        if let Some(from) = query.from {
            values.push(from.into());
            sql.push_str(&format!(" AND p.last_visit >= ?{}", values.len()));
        }
        if let Some(to) = query.to {
            values.push(to.into());
            sql.push_str(&format!(" AND p.last_visit < ?{}", values.len()));
        }
        if let Some((last_visit, id)) = query.after {
            values.push(last_visit.into());
            values.push(id.into());
            let n = values.len();
            sql.push_str(&format!(" AND (p.last_visit < ?{} OR (p.last_visit = ?{} AND p.id < ?{n}))", n - 1, n - 1));
        }
        values.push((query.limit.max(1) as i64).into());
        sql.push_str(&format!(" ORDER BY p.last_visit DESC, p.id DESC LIMIT ?{}", values.len()));
        let connection = self.lock();
        let mut statement = connection.prepare(&sql)?;
        let rows = statement.query_map(rusqlite::params_from_iter(values), place_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Visits in `[from, to)`, newest first, leaving out frames.
    pub fn visits(&self, from: i64, to: i64, limit: usize) -> Result<Vec<VisitEntry>> {
        let connection = self.lock();
        let mut statement = connection.prepare_cached(
            "SELECT v.id, p.id, p.url, p.title, v.time, v.transition, p.icon_id FROM visits v JOIN places p ON p.id = v.place_id
             WHERE v.time >= ?1 AND v.time < ?2 AND v.transition NOT IN (4, 8) AND p.hidden = 0
             ORDER BY v.time DESC LIMIT ?3",
        )?;
        let rows = statement.query_map(params![from, to, limit as i64], |row| {
            Ok(VisitEntry {
                id: row.get(0)?,
                place_id: row.get(1)?,
                url: row.get(2)?,
                title: row.get(3)?,
                time: row.get(4)?,
                transition: Transition::from_code(row.get(5)?).unwrap_or(Transition::Link),
                icon: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// How many places history lists.
    pub fn history_count(&self) -> Result<i64> {
        Ok(self.lock().query_row("SELECT count(*) FROM places WHERE last_visit IS NOT NULL AND hidden = 0", [], |row| row.get(0))?)
    }

    /// Forgets every visit to an address. A bookmarked address keeps its
    /// place, without visits.
    pub fn delete_place(&self, url: &str) -> Result<bool> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        let id: Option<i64> = transaction.query_row("SELECT id FROM places WHERE url = ?1", [url], |row| row.get(0)).optional()?;
        let Some(id) = id else { return Ok(false) };
        transaction.execute("DELETE FROM visits WHERE place_id = ?1", [id])?;
        settle_place(&transaction, id)?;
        transaction.commit()?;
        self.bump();
        Ok(true)
    }

    /// Forgets visits made in `[from, to)` (milliseconds). Returns how many.
    pub fn delete_visits_between(&self, from: i64, to: i64) -> Result<usize> {
        self.delete_visits_where("time >= ?1 AND time < ?2", params![from, to])
    }

    /// Forgets every visit to a host's pages ("Forget about this site").
    pub fn delete_host(&self, host: &str) -> Result<usize> {
        self.delete_visits_where("place_id IN (SELECT id FROM places WHERE host = ?1)", params![host.to_ascii_lowercase()])
    }

    /// Forgets all history. Bookmarks stay, with their places.
    pub fn clear_history(&self) -> Result<usize> {
        self.delete_visits_where("1", params![])
    }

    fn delete_visits_where(&self, condition: &str, values: &[&dyn rusqlite::ToSql]) -> Result<usize> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        let places: Vec<i64> = {
            let mut statement = transaction.prepare(&format!("SELECT DISTINCT place_id FROM visits WHERE {condition}"))?;
            statement.query_map(values, |row| row.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        let deleted = transaction.execute(&format!("DELETE FROM visits WHERE {condition}"), values)?;
        for place in places {
            settle_place(&transaction, place)?;
        }
        transaction.commit()?;
        self.bump();
        Ok(deleted)
    }

    /// Saves a page's icon (PNG bytes) and points its place at it.
    pub fn set_icon(&self, page_url: &str, icon_url: &str, png: &[u8]) -> Result<()> {
        if png.is_empty() {
            return Ok(());
        }
        let connection = self.lock();
        let icon_id = upsert_icon(&connection, icon_url, png, now_ms())?;
        let changed =
            connection.execute("UPDATE places SET icon_id = ?2 WHERE url = ?1 AND icon_id IS NOT ?2", params![page_url, icon_id])?;
        drop(connection);
        if changed > 0 {
            self.bump();
        }
        Ok(())
    }

    /// An icon's PNG bytes.
    pub fn icon(&self, id: i64) -> Result<Option<Vec<u8>>> {
        Ok(self.read().query_row("SELECT png FROM icons WHERE id = ?1", [id], |row| row.get(0)).optional()?)
    }
}

/// Saves an icon, replacing older bytes for the same icon address; its id.
pub(crate) fn upsert_icon(connection: &Connection, icon_url: &str, png: &[u8], updated: i64) -> rusqlite::Result<i64> {
    connection
        .prepare_cached(
            "INSERT INTO icons (url, png, updated) VALUES (?1, ?2, ?3)
             ON CONFLICT(url) DO UPDATE SET png = excluded.png, updated = excluded.updated WHERE excluded.updated >= icons.updated",
        )?
        .execute(params![icon_url, png, updated])?;
    connection.query_row("SELECT id FROM icons WHERE url = ?1", [icon_url], |row| row.get(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400_000;
    const NOW: i64 = 1_792_000_000_000;

    fn visit(url: &str, time: i64, transition: Transition) -> Visit {
        Visit { url: url.into(), title: None, time, transition }
    }

    #[test]
    fn records_visits_counts_and_titles() {
        let store = Store::in_memory().unwrap();
        let revision = store.revision();
        store.record_visit(&Visit { title: Some("Example".into()), ..visit("https://example.com/", NOW, Transition::Typed) }).unwrap();
        store.record_visit(&visit("https://example.com/", NOW + 1000, Transition::Link)).unwrap();
        store.record_visit(&visit("https://example.com/", NOW + 2000, Transition::Reload)).unwrap();
        // The same millisecond twice is one visit.
        store.record_visit(&visit("https://example.com/", NOW + 2000, Transition::Link)).unwrap();
        let place = store.place("https://example.com/").unwrap().unwrap();
        assert_eq!((place.visit_count, place.typed_count, place.last_visit), (2, 1, Some(NOW + 2000)));
        assert_eq!(place.title, "Example");
        assert_eq!(place.host, "example.com");
        assert!(store.revision() > revision);
        assert!(store.set_title("https://example.com/", "Renamed").unwrap());
        assert!(!store.set_title("https://example.com/", "Renamed").unwrap(), "unchanged");
        assert_eq!(store.place("https://example.com/").unwrap().unwrap().title, "Renamed");
    }

    #[test]
    fn skips_unrecordable_addresses_and_honours_the_setting() {
        let store = Store::in_memory().unwrap();
        assert_eq!(store.record_visit(&visit("about:blank", NOW, Transition::Link)).unwrap(), None);
        store.set_records_history(false).unwrap();
        assert_eq!(store.record_visit(&visit("https://a.com/", NOW, Transition::Link)).unwrap(), None);
        store.set_records_history(true).unwrap();
        assert!(store.record_visit(&visit("https://a.com/", NOW, Transition::Link)).unwrap().is_some());
    }

    #[test]
    fn lists_searches_and_pages_history() {
        let store = Store::in_memory().unwrap();
        for i in 0..5 {
            store
                .record_visit(&Visit {
                    title: Some(format!("Page {i}")),
                    ..visit(&format!("https://site{}.com/{i}", i % 2), NOW + i * 1000, Transition::Link)
                })
                .unwrap();
        }
        let all = store.history(&HistoryQuery { limit: 10, ..Default::default() }).unwrap();
        assert_eq!(all.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["Page 4", "Page 3", "Page 2", "Page 1", "Page 0"]);
        let site1 = store.history(&HistoryQuery { text: "SITE1 page".into(), limit: 10, ..Default::default() }).unwrap();
        assert_eq!(site1.len(), 2);
        let first = store.history(&HistoryQuery { limit: 2, ..Default::default() }).unwrap();
        let last = first.last().unwrap();
        let next =
            store.history(&HistoryQuery { limit: 2, after: Some((last.last_visit.unwrap(), last.id)), ..Default::default() }).unwrap();
        assert_eq!(next.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["Page 2", "Page 1"]);
        let range = store.history(&HistoryQuery { from: Some(NOW + 1000), to: Some(NOW + 3000), limit: 10, ..Default::default() }).unwrap();
        assert_eq!(range.len(), 2);
        // `%` and `_` are literal.
        assert!(store.history(&HistoryQuery { text: "%".into(), limit: 10, ..Default::default() }).unwrap().is_empty());
        assert_eq!(store.history_count().unwrap(), 5);
        assert_eq!(store.visits(NOW, NOW + 10_000, 10).unwrap().len(), 5);
    }

    #[test]
    fn deletes_entries_ranges_hosts_and_everything() {
        let store = Store::in_memory().unwrap();
        store.record_visit(&visit("https://a.com/1", NOW - 3 * DAY, Transition::Link)).unwrap();
        store.record_visit(&visit("https://a.com/1", NOW, Transition::Link)).unwrap();
        store.record_visit(&visit("https://a.com/2", NOW, Transition::Link)).unwrap();
        store.record_visit(&visit("https://b.com/", NOW - 2 * DAY, Transition::Link)).unwrap();
        store.record_visit(&visit("https://c.com/", NOW, Transition::Link)).unwrap();

        assert_eq!(store.delete_visits_between(NOW - 4 * DAY, NOW - DAY).unwrap(), 2);
        assert!(store.place("https://b.com/").unwrap().is_none(), "no visits left: gone");
        assert_eq!(store.place("https://a.com/1").unwrap().unwrap().visit_count, 1);

        assert!(store.delete_place("https://c.com/").unwrap());
        assert!(store.place("https://c.com/").unwrap().is_none());

        assert_eq!(store.delete_host("A.com").unwrap(), 2);
        assert_eq!(store.history_count().unwrap(), 0);

        store.record_visit(&visit("https://d.com/", NOW, Transition::Link)).unwrap();
        store.clear_history().unwrap();
        assert_eq!(store.history_count().unwrap(), 0);
        let deletions = store.changes_since(0, 100).unwrap().into_iter().filter(|c| c.deleted).count();
        assert_eq!(deletions, 5, "every forgotten place is logged for sync");
    }

    #[test]
    fn icons_attach_to_places() {
        let store = Store::in_memory().unwrap();
        store.record_visit(&visit("https://a.com/", NOW, Transition::Link)).unwrap();
        store.set_icon("https://a.com/", "https://a.com/favicon.ico", b"\x89PNG one").unwrap();
        let icon = store.place("https://a.com/").unwrap().unwrap().icon.unwrap();
        assert_eq!(store.icon(icon).unwrap().unwrap(), b"\x89PNG one");
        store.set_icon("https://a.com/", "https://a.com/favicon.ico", b"\x89PNG two").unwrap();
        assert_eq!(store.icon(icon).unwrap().unwrap(), b"\x89PNG two", "same icon address, new bytes");
    }
}
