//! Reading Firefox's `places.sqlite` (history and bookmarks) and
//! `favicons.sqlite`, from private copies.
//!
//! **History:** `moz_places` (one row per address: `url`, `title`,
//! `hidden`, `typed`) and `moz_historyvisits` (`place_id`, `visit_date`,
//! `visit_type`). Dates are microseconds since the Unix epoch (PRTime).
//!
//! **Bookmarks:** `moz_bookmarks` is the tree: `type` 1 bookmark (`fk` →
//! its place), 2 folder, 3 separator; `parent`, `position`, `title`,
//! `dateAdded`, `lastModified` (PRTime), `guid`. The roots have fixed GUIDs
//! (`root________`, `menu________`, `toolbar_____`, `unfiled_____`,
//! `mobile______`, `tags________`) since Firefox 29; earlier profiles name
//! them in `moz_bookmarks_roots` (`root_name` → `folder_id`). Tags are
//! folders under the tags root, holding a bookmark of each tagged address.
//! `place:` addresses are saved searches ("Most visited"), not pages.
//!
//! **Schema differences** are read from the copy rather than assumed: each
//! optional column (`guid`, `hidden`, `typed`, `visit_type`) is used only if
//! `PRAGMA table_info` lists it. The schema this was written against is
//! Firefox 145 / Zen 1.23's, `user_version` 87.

use rusqlite::Connection;
use std::collections::{HashMap, HashSet};

/// PRTime (µs) to milliseconds.
pub fn prtime_ms(us: i64) -> i64 {
    us / 1000
}

fn columns(connection: &Connection, table: &str) -> rusqlite::Result<HashSet<String>> {
    let mut statement = connection.prepare(&format!("PRAGMA table_info({table})"))?;
    let names = statement.query_map([], |row| row.get::<_, String>(1))?.collect::<rusqlite::Result<_>>()?;
    Ok(names)
}

pub fn has_table(connection: &Connection, table: &str) -> rusqlite::Result<bool> {
    connection.query_row("SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)", [table], |row| row.get(0))
}

/// One visit, as Firefox stored it.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceVisit {
    pub url: String,
    pub title: String,
    /// The place is hidden in Firefox (a redirect source, a frame).
    pub hidden: bool,
    pub time_ms: i64,
    pub visit_type: i64,
}

/// How many visits the profile has.
pub fn visit_count(connection: &Connection) -> rusqlite::Result<u64> {
    if !has_table(connection, "moz_historyvisits")? {
        return Ok(0);
    }
    connection.query_row("SELECT count(*) FROM moz_historyvisits", [], |row| row.get::<_, i64>(0).map(|n| n as u64))
}

/// Calls `batch` with the profile's visits, `size` at a time, grouped by
/// place. Stops early when `batch` returns false.
pub fn read_visits(connection: &Connection, size: usize, mut batch: impl FnMut(Vec<SourceVisit>) -> bool) -> rusqlite::Result<()> {
    if !has_table(connection, "moz_historyvisits")? || !has_table(connection, "moz_places")? {
        return Ok(());
    }
    let places = columns(connection, "moz_places")?;
    let visits = columns(connection, "moz_historyvisits")?;
    let hidden = if places.contains("hidden") { "p.hidden" } else { "0" };
    let visit_type = if visits.contains("visit_type") { "v.visit_type" } else { "1" };
    let sql = format!(
        "SELECT p.url, COALESCE(p.title, ''), {hidden}, v.visit_date, {visit_type}
         FROM moz_historyvisits v JOIN moz_places p ON p.id = v.place_id
         WHERE p.url IS NOT NULL AND v.visit_date IS NOT NULL ORDER BY v.place_id, v.visit_date"
    );
    let mut statement = connection.prepare(&sql)?;
    let mut rows = statement.query([])?;
    let mut current = Vec::with_capacity(size);
    while let Some(row) = rows.next()? {
        current.push(SourceVisit {
            url: row.get(0)?,
            title: row.get(1)?,
            hidden: row.get::<_, Option<i64>>(2)?.unwrap_or(0) != 0,
            time_ms: prtime_ms(row.get(3)?),
            visit_type: row.get::<_, Option<i64>>(4)?.unwrap_or(1),
        });
        if current.len() >= size && !batch(std::mem::take(&mut current)) {
            return Ok(());
        }
    }
    if !current.is_empty() {
        batch(current);
    }
    Ok(())
}

/// A bookmark-tree entry, as Firefox stored it.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceBookmark {
    pub id: i64,
    /// Firefox's GUID, or `id:<n>` on profiles too old to have them.
    pub guid: String,
    pub kind: i64,
    pub title: String,
    pub url: Option<String>,
    pub added_ms: i64,
    pub modified_ms: i64,
    pub children: Vec<SourceBookmark>,
}

/// The profile's bookmarks: each root's tree, with tags by address.
#[derive(Clone, Debug, Default)]
pub struct SourceBookmarks {
    /// (root GUID, its entries) for the toolbar, menu, unfiled and mobile roots.
    pub roots: Vec<(&'static str, Vec<SourceBookmark>)>,
    pub tags: HashMap<String, Vec<String>>,
    /// Saved searches (`place:`) left out.
    pub queries_skipped: u64,
}

impl SourceBookmarks {
    /// How many bookmarks (not folders or separators) there are.
    pub fn count(&self) -> u64 {
        fn count(items: &[SourceBookmark]) -> u64 {
            items.iter().map(|item| u64::from(item.kind == 1) + count(&item.children)).sum()
        }
        self.roots.iter().map(|(_, items)| count(items)).sum()
    }
}

const ROOT_NAMES: [(&str, &str); 6] = [
    ("root________", "places"),
    ("menu________", "menu"),
    ("toolbar_____", "toolbar"),
    ("unfiled_____", "unfiled"),
    ("mobile______", "mobile"),
    ("tags________", "tags"),
];

/// Reads the bookmark tree.
pub fn read_bookmarks(connection: &Connection) -> rusqlite::Result<SourceBookmarks> {
    let mut out = SourceBookmarks::default();
    if !has_table(connection, "moz_bookmarks")? {
        return Ok(out);
    }
    let bookmark_columns = columns(connection, "moz_bookmarks")?;
    let guid = if bookmark_columns.contains("guid") { "b.guid" } else { "NULL" };
    let sql = format!(
        "SELECT b.id, b.type, b.parent, COALESCE(b.title, ''), p.url, COALESCE(b.dateAdded, 0), COALESCE(b.lastModified, 0), {guid}
         FROM moz_bookmarks b LEFT JOIN moz_places p ON p.id = b.fk ORDER BY b.parent, b.position, b.id"
    );
    let mut statement = connection.prepare(&sql)?;
    let mut by_parent: HashMap<i64, Vec<(SourceBookmark, i64)>> = HashMap::new();
    let mut guid_ids: HashMap<String, i64> = HashMap::new();
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let parent: Option<i64> = row.get(2)?;
        let guid: Option<String> = row.get(7)?;
        let guid = guid.filter(|g| !g.is_empty()).unwrap_or_else(|| format!("id:{id}"));
        guid_ids.insert(guid.clone(), id);
        let item = SourceBookmark {
            id,
            guid,
            kind: row.get::<_, Option<i64>>(1)?.unwrap_or(1),
            title: row.get(3)?,
            url: row.get(4)?,
            added_ms: prtime_ms(row.get(5)?),
            modified_ms: prtime_ms(row.get(6)?),
            children: Vec::new(),
        };
        by_parent.entry(parent.unwrap_or(0)).or_default().push((item, id));
    }
    drop(rows);
    // The roots' ids: by GUID, else from the old roots table.
    let mut root_ids: HashMap<&'static str, i64> = HashMap::new();
    for (guid, name) in ROOT_NAMES {
        if let Some(id) = guid_ids.get(guid) {
            root_ids.insert(guid, *id);
        } else if has_table(connection, "moz_bookmarks_roots")? {
            let id: Option<i64> =
                connection.query_row("SELECT folder_id FROM moz_bookmarks_roots WHERE root_name = ?1", [name], |row| row.get(0)).ok();
            if let Some(id) = id {
                root_ids.insert(guid, id);
            }
        }
    }
    fn build(
        parent: i64,
        by_parent: &mut HashMap<i64, Vec<(SourceBookmark, i64)>>,
        skipped: &mut u64,
        depth: usize,
    ) -> Vec<SourceBookmark> {
        let Some(children) = by_parent.remove(&parent) else { return Vec::new() };
        let mut out = Vec::new();
        for (mut item, id) in children {
            match item.kind {
                1 => match item.url.as_deref() {
                    Some(url) if url.starts_with("place:") => *skipped += 1,
                    Some(_) => out.push(item),
                    None => {}
                },
                2 => {
                    // A corrupt tree can loop; a real one isn't 200 deep.
                    if depth < 200 {
                        item.children = build(id, by_parent, skipped, depth + 1);
                    }
                    out.push(item);
                }
                3 => out.push(item),
                // Old livemarks and dynamic containers: nothing to bring.
                _ => {}
            }
        }
        out
    }
    if let Some(tags_root) = root_ids.get("tags________").copied() {
        for (tag_folder, folder_id) in by_parent.remove(&tags_root).unwrap_or_default() {
            for (entry, _) in by_parent.remove(&folder_id).unwrap_or_default() {
                if let Some(url) = entry.url {
                    let tags = out.tags.entry(url).or_default();
                    if !tags.contains(&tag_folder.title) {
                        tags.push(tag_folder.title.clone());
                    }
                }
            }
        }
    }
    let mut skipped = 0;
    for guid in ["toolbar_____", "menu________", "unfiled_____", "mobile______"] {
        if let Some(id) = root_ids.get(guid).copied() {
            out.roots.push((guid, build(id, &mut by_parent, &mut skipped, 0)));
        }
    }
    out.queries_skipped = skipped;
    Ok(out)
}

/// Older Zen's spaces (`zen_workspaces`): uuid → name, icon, position.
pub fn read_zen_workspaces(connection: &Connection) -> rusqlite::Result<HashMap<String, super::session::LegacySpace>> {
    let mut spaces = HashMap::new();
    if !has_table(connection, "zen_workspaces")? {
        return Ok(spaces);
    }
    let mut statement = connection.prepare("SELECT uuid, name, icon, COALESCE(position, 0) FROM zen_workspaces")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, Option<String>>(2)?, row.get::<_, i64>(3)?))
    })?;
    for row in rows {
        let (uuid, name, icon, position) = row?;
        spaces.insert(uuid, super::session::LegacySpace { name, icon: icon.filter(|i| !i.is_empty()), position });
    }
    Ok(spaces)
}

/// The best PNG icon for each of `pages` that favicons.sqlite has: the
/// smallest at least 32 px wide, else the largest. SVG and other formats
/// are left out (the app draws PNG). Returns page → (icon address, bytes).
pub fn read_icons(connection: &Connection, pages: &HashSet<String>) -> rusqlite::Result<HashMap<String, (String, Vec<u8>)>> {
    let mut found = HashMap::new();
    if pages.is_empty()
        || !has_table(connection, "moz_icons")?
        || !has_table(connection, "moz_pages_w_icons")?
        || !has_table(connection, "moz_icons_to_pages")?
    {
        return Ok(found);
    }
    // The page index has only Firefox's own hash, so walk it once.
    let mut best: HashMap<String, (i64, i64)> = HashMap::new();
    {
        let mut statement = connection.prepare(
            "SELECT pg.page_url, i.id, i.width FROM moz_pages_w_icons pg
             JOIN moz_icons_to_pages ip ON ip.page_id = pg.id JOIN moz_icons i ON i.id = ip.icon_id",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let page: String = row.get(0)?;
            if !pages.contains(&page) {
                continue;
            }
            let (id, width): (i64, i64) = (row.get(1)?, row.get(2)?);
            let better = |old: (i64, i64)| match (old.1 >= 32, width >= 32) {
                (true, true) => width < old.1,
                (false, true) => true,
                (true, false) => false,
                (false, false) => width > old.1,
            };
            if best.get(&page).is_none_or(|old| better(*old)) {
                best.insert(page, (id, width));
            }
        }
    }
    let mut statement = connection.prepare("SELECT icon_url, data FROM moz_icons WHERE id = ?1")?;
    for (page, (id, _)) in best {
        let Ok((icon_url, data)) = statement.query_row([id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<Vec<u8>>>(1)?)))
        else {
            continue;
        };
        if let Some(data) = data.filter(|d| d.starts_with(b"\x89PNG\r\n\x1a\n")) {
            found.insert(page, (icon_url, data));
        }
    }
    Ok(found)
}
