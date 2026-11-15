//! Synthetic Firefox-family profiles for tests and the app's hidden import
//! check: a Zen installation with one profile whose `places.sqlite`,
//! `favicons.sqlite` and session files follow Zen 1.23's schema (Firefox's
//! places `user_version` 87). Every value is invented; nothing is read from
//! a real profile.
//!
//! `places.sqlite` is left in WAL mode with its rows still in the `-wal`
//! file, as a running browser leaves it, so readers must copy the WAL too.

use crate::import::firefox::session::encode_mozlz4;
use rusqlite::{Connection, params};
use serde_json::json;
use std::path::{Path, PathBuf};

/// The fixture's clock: 2026-10-14T00:00:00Z, in milliseconds.
pub const NOW_MS: i64 = 1_791_936_000_000;
const DAY_MS: i64 = 86_400_000;

/// A 1×1 PNG.
pub const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
    0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63,
    0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44,
    0xAE, 0x42, 0x60, 0x82,
];

/// Firefox's places schema (version 87), the tables the importers read and
/// Zen's own.
pub const PLACES_SCHEMA: &str = r#"
CREATE TABLE moz_origins ( id INTEGER PRIMARY KEY, prefix TEXT NOT NULL, host TEXT NOT NULL, frecency INTEGER NOT NULL, recalc_frecency INTEGER NOT NULL DEFAULT 0, alt_frecency INTEGER, recalc_alt_frecency INTEGER NOT NULL DEFAULT 0, block_until_ms INTEGER, block_pages_until_ms INTEGER, UNIQUE (host, prefix) );
CREATE TABLE moz_places (   id INTEGER PRIMARY KEY, url LONGVARCHAR, title LONGVARCHAR, rev_host LONGVARCHAR, visit_count INTEGER DEFAULT 0, hidden INTEGER DEFAULT 0 NOT NULL, typed INTEGER DEFAULT 0 NOT NULL, frecency INTEGER DEFAULT -1 NOT NULL, last_visit_date INTEGER , guid TEXT, foreign_count INTEGER DEFAULT 0 NOT NULL, url_hash INTEGER DEFAULT 0 NOT NULL , description TEXT, preview_image_url TEXT, site_name TEXT, origin_id INTEGER REFERENCES moz_origins(id), recalc_frecency INTEGER NOT NULL DEFAULT 0, alt_frecency INTEGER, recalc_alt_frecency INTEGER NOT NULL DEFAULT 0);
CREATE UNIQUE INDEX moz_places_guid_uniqueindex ON moz_places (guid);
CREATE TABLE moz_historyvisits (  id INTEGER PRIMARY KEY, from_visit INTEGER, place_id INTEGER, visit_date INTEGER, visit_type INTEGER, session INTEGER, source INTEGER DEFAULT 0 NOT NULL, triggeringPlaceId INTEGER);
CREATE TABLE moz_bookmarks (  id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER DEFAULT NULL, parent INTEGER, position INTEGER, title LONGVARCHAR, keyword_id INTEGER, folder_type TEXT, dateAdded INTEGER, lastModified INTEGER, guid TEXT, syncStatus INTEGER NOT NULL DEFAULT 0, syncChangeCounter INTEGER NOT NULL DEFAULT 1);
CREATE UNIQUE INDEX moz_bookmarks_guid_uniqueindex ON moz_bookmarks (guid);
CREATE TABLE moz_bookmarks_deleted (  guid TEXT PRIMARY KEY, dateRemoved INTEGER NOT NULL DEFAULT 0);
CREATE TABLE moz_keywords (  id INTEGER PRIMARY KEY AUTOINCREMENT, keyword TEXT UNIQUE, place_id INTEGER, post_data TEXT);
CREATE TABLE moz_meta (key TEXT PRIMARY KEY, value NOT NULL) WITHOUT ROWID ;
CREATE TABLE zen_workspaces ( id INTEGER PRIMARY KEY, uuid TEXT UNIQUE NOT NULL, name TEXT NOT NULL, icon TEXT, is_default INTEGER NOT NULL DEFAULT 0, container_id INTEGER, position INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL , theme_type TEXT, theme_colors TEXT, theme_opacity REAL, theme_rotation INTEGER, theme_texture REAL);
PRAGMA user_version = 87;
"#;

pub const FAVICONS_SCHEMA: &str = r#"
CREATE TABLE moz_icons ( id INTEGER PRIMARY KEY, icon_url TEXT NOT NULL, fixed_icon_url_hash INTEGER NOT NULL, width INTEGER NOT NULL DEFAULT 0, root INTEGER NOT NULL DEFAULT 0, color INTEGER, expire_ms INTEGER NOT NULL DEFAULT 0, flags INTEGER NOT NULL DEFAULT 0, data BLOB );
CREATE TABLE moz_pages_w_icons ( id INTEGER PRIMARY KEY, page_url TEXT NOT NULL, page_url_hash INTEGER NOT NULL );
CREATE TABLE moz_icons_to_pages ( page_id INTEGER NOT NULL, icon_id INTEGER NOT NULL, expire_ms INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (page_id, icon_id), FOREIGN KEY (page_id) REFERENCES moz_pages_w_icons ON DELETE CASCADE, FOREIGN KEY (icon_id) REFERENCES moz_icons ON DELETE CASCADE ) WITHOUT ROWID ;
"#;

fn us(ms: i64) -> i64 {
    ms * 1000
}

/// A fixture page: (url, title, hidden, visits as (days ago, Firefox visit type)).
pub type Page = (&'static str, &'static str, bool, &'static [(i64, i64)]);

/// The fixture's pages.
pub const PAGES: &[Page] = &[
    ("https://www.rust-lang.org/", "Rust Programming Language", false, &[(1, 2), (2, 1)]),
    ("https://doc.rust-lang.org/std/", "std - Rust", false, &[(1, 1), (3, 1), (4, 1)]),
    ("https://news.example.com/redirect", "", true, &[(2, 6)]),
    ("https://news.example.com/article", "An article", false, &[(2, 1)]),
    ("https://ads.example.net/frame", "Ad frame", false, &[(2, 4)]),
    ("https://zen-browser.app/", "Zen Browser", false, &[(5, 3)]),
    ("https://example.org/tagged", "Tagged page", false, &[(6, 1)]),
    ("about:preferences", "Settings", false, &[(1, 1)]),
    ("place:sort=8&maxResults=10", "", false, &[]),
];

/// Visits the importer brings over: all but the frame and the browser page.
pub const IMPORTED_VISITS: u64 = 9;
/// Bookmarks it brings: all but the saved search.
pub const IMPORTED_BOOKMARKS: u64 = 5;

/// Writes places.sqlite into `profile`, leaving its rows in the WAL.
pub fn write_places(profile: &Path) -> rusqlite::Result<()> {
    let path = profile.join("places.sqlite");
    let connection = Connection::open(&path)?;
    connection.pragma_update(None, "journal_mode", "wal")?;
    connection.pragma_update(None, "wal_autocheckpoint", 0)?;
    connection.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    connection.execute_batch(PLACES_SCHEMA)?;
    for (i, (url, title, hidden, visits)) in PAGES.iter().enumerate() {
        let id = i as i64 + 1;
        let last = visits.iter().map(|(days, _)| NOW_MS - days * DAY_MS).max().map(us);
        let typed = visits.iter().any(|(_, kind)| *kind == 2);
        connection.execute(
            "INSERT INTO moz_places (id, url, title, rev_host, visit_count, hidden, typed, last_visit_date, guid) VALUES (?1, ?2, ?3, '', ?4, ?5, ?6, ?7, ?8)",
            params![id, url, if title.is_empty() { None } else { Some(*title) }, visits.len() as i64, *hidden as i64, typed as i64, last, format!("place{id:07}")],
        )?;
        for (j, (days, kind)) in visits.iter().enumerate() {
            // Distinct milliseconds per visit (Firefox's are microseconds).
            let time = NOW_MS - days * DAY_MS + j as i64 * 1000;
            connection.execute(
                "INSERT INTO moz_historyvisits (place_id, visit_date, visit_type, session) VALUES (?1, ?2, ?3, 0)",
                params![id, us(time), kind],
            )?;
        }
    }
    // The tree: roots with Firefox's GUIDs, then the user's entries.
    let added = us(NOW_MS - 10 * DAY_MS);
    type Row = (i64, i64, Option<i64>, i64, i64, &'static str, &'static str);
    let rows: &[Row] = &[
        // (id, type, fk, parent, position, title, guid)
        (1, 2, None, 0, 0, "", "root________"),
        (2, 2, None, 1, 0, "menu", "menu________"),
        (3, 2, None, 1, 1, "toolbar", "toolbar_____"),
        (4, 2, None, 1, 2, "tags", "tags________"),
        (5, 2, None, 1, 3, "unfiled", "unfiled_____"),
        (6, 2, None, 1, 4, "mobile", "mobile______"),
        (10, 1, Some(9), 3, 0, "Most Visited", "toolbarMostV"),
        (11, 1, Some(1), 3, 1, "Rust", "toolbarRust_"),
        (12, 2, None, 3, 2, "Reading", "folderReadin"),
        (13, 1, Some(2), 12, 0, "std docs", "readingStd__"),
        (14, 3, None, 12, 1, "", "readingSep__"),
        (15, 1, Some(7), 12, 2, "Tagged page", "readingTag__"),
        (16, 1, Some(6), 2, 0, "Zen Browser", "menuZen_____"),
        (17, 1, Some(4), 5, 0, "An article", "unfiledArtic"),
        (20, 2, None, 4, 0, "lang", "tagLang_____"),
        (21, 1, Some(1), 20, 0, "", "tagLangRust_"),
        (22, 2, None, 4, 1, "reading", "tagReading__"),
        (23, 1, Some(7), 22, 0, "", "tagReadingTg"),
    ];
    for (id, kind, fk, parent, position, title, guid) in rows {
        connection.execute(
            "INSERT INTO moz_bookmarks (id, type, fk, parent, position, title, dateAdded, lastModified, guid) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8)",
            params![id, kind, fk, parent, position, title, added, guid],
        )?;
    }
    // An older Zen's space table, naming a space the session file doesn't.
    connection.execute(
        "INSERT INTO zen_workspaces (uuid, name, icon, position, created_at, updated_at) VALUES ('{legacy-space}', 'Archive', '🗄️', 9, 0, 0)",
        [],
    )?;
    Ok(())
}

/// Writes favicons.sqlite: a PNG for rust-lang.org (16 and 32 px) and an
/// SVG for zen-browser.app (left out).
pub fn write_favicons(profile: &Path) -> rusqlite::Result<()> {
    let connection = Connection::open(profile.join("favicons.sqlite"))?;
    connection.execute_batch(FAVICONS_SCHEMA)?;
    connection.execute("INSERT INTO moz_pages_w_icons (id, page_url, page_url_hash) VALUES (1, 'https://www.rust-lang.org/', 0), (2, 'https://zen-browser.app/', 0)", [])?;
    connection.execute("INSERT INTO moz_icons (id, icon_url, fixed_icon_url_hash, width, data) VALUES (1, 'https://www.rust-lang.org/favicon-16.png', 0, 16, ?1)", [PNG])?;
    connection.execute("INSERT INTO moz_icons (id, icon_url, fixed_icon_url_hash, width, data) VALUES (2, 'https://www.rust-lang.org/favicon-32.png', 0, 32, ?1)", [PNG])?;
    connection.execute("INSERT INTO moz_icons (id, icon_url, fixed_icon_url_hash, width, data) VALUES (3, 'https://zen-browser.app/icon.svg', 0, 65535, ?1)", [b"<svg/>".as_slice()])?;
    connection.execute("INSERT INTO moz_icons_to_pages (page_id, icon_id) VALUES (1, 1), (1, 2), (2, 3)", [])?;
    Ok(())
}

fn tab(url: &str, title: &str, space: &str) -> serde_json::Value {
    json!({
        "entries": [{ "url": "https://start.example/", "title": "Start" }, { "url": url, "title": title }],
        "index": 2, "lastAccessed": NOW_MS, "hidden": false, "zenWorkspace": space,
        "zenEssential": false, "pinned": false, "zenIsEmpty": false, "zenIsGlance": false
    })
}

/// The fixture's open tabs: 2 spaces, 1 essential, 6 tabs.
pub const SESSION_TABS: usize = 7;

/// Writes `zen-sessions.jsonlz4` (the newest) and an older
/// `sessionstore-backups/recovery.jsonlz4`.
pub fn write_sessions(profile: &Path) -> std::io::Result<()> {
    let mut essential = tab("https://mail.example.com/", "Mail", "{work}");
    essential["zenEssential"] = json!(true);
    essential["pinned"] = json!(true);
    let mut pinned = tab("https://calendar.example.com/", "Calendar", "{work}");
    pinned["pinned"] = json!(true);
    let mut active = tab("https://doc.rust-lang.org/std/", "std - Rust", "{work}");
    active["_zenIsActiveTab"] = json!(true);
    let mut foldered = tab("https://recipes.example.com/soup", "Soup", "{personal}");
    foldered["groupId"] = json!("folder-1");
    let zen = json!({
        "lastCollected": NOW_MS,
        "spaces": [
            { "uuid": "{personal}", "name": "Personal", "icon": "🏠", "position": 1, "containerTabId": 0, "hasCollapsedPinnedTabs": false, "theme": {} },
            { "uuid": "{work}", "name": "Work", "icon": "💼", "position": 0, "containerTabId": 0, "hasCollapsedPinnedTabs": false, "theme": {} }
        ],
        "folders": [{ "id": "folder-1", "name": "Cooking" }],
        "groups": [], "splitViewData": [],
        "tabs": [
            essential,
            pinned,
            tab("https://www.rust-lang.org/", "Rust Programming Language", "{work}"),
            active,
            foldered,
            tab("https://music.example.com/", "Music", "{personal}"),
            tab("https://old.example.com/", "Old space tab", "{legacy-space}"),
            { "entries": [{ "url": "about:newtab", "title": "New Tab" }], "index": 1, "zenWorkspace": "{work}" },
            { "entries": [{ "url": "https://empty.example/" }], "index": 1, "zenWorkspace": "{work}", "zenIsEmpty": true }
        ]
    });
    std::fs::write(profile.join("zen-sessions.jsonlz4"), encode_mozlz4(zen.to_string().as_bytes()))?;
    let stale = json!({ "version": ["sessionrestore", 1], "session": { "lastUpdate": NOW_MS - DAY_MS }, "windows": [{ "tabs": [tab("https://stale.example.com/", "Stale", "{work}")] }] });
    std::fs::create_dir_all(profile.join("sessionstore-backups"))?;
    std::fs::write(profile.join("sessionstore-backups/recovery.jsonlz4"), encode_mozlz4(stale.to_string().as_bytes()))?;
    Ok(())
}

/// The profile folder's name (with Firefox's random salt).
pub const PROFILE_FOLDER: &str = "x1y2z3w4.Default (release)";

/// Writes a Zen installation into `home` (as `discover` looks for it on
/// this platform) with one complete profile; returns the profile folder.
pub fn write_zen_install(home: &Path) -> std::io::Result<PathBuf> {
    let root = if cfg!(target_os = "macos") {
        home.join("Library/Application Support/zen")
    } else if cfg!(windows) {
        home.join("AppData/Roaming/zen")
    } else {
        home.join(".zen")
    };
    let profile = root.join("Profiles").join(PROFILE_FOLDER);
    std::fs::create_dir_all(&profile)?;
    std::fs::write(
        root.join("profiles.ini"),
        format!(
            "[Install0123456789ABCDEF]\nDefault=Profiles/{PROFILE_FOLDER}\nLocked=1\n\n[Profile0]\nName=Default (release)\nIsRelative=1\nPath=Profiles/{PROFILE_FOLDER}\n\n[General]\nStartWithLastProfile=1\nVersion=2\n"
        ),
    )?;
    let io = |e: rusqlite::Error| std::io::Error::other(e.to_string());
    write_places(&profile).map_err(io)?;
    write_favicons(&profile).map_err(io)?;
    write_sessions(&profile)?;
    Ok(profile)
}

/// Firefox's cookie schema, `user_version` 17 (Zen 1.x / Firefox 14x):
/// expiry in milliseconds, `sameSite` 256 for unset, no `rawSameSite`.
pub const COOKIES_SCHEMA: &str = r#"
CREATE TABLE moz_cookies (id INTEGER PRIMARY KEY, originAttributes TEXT NOT NULL DEFAULT '', name TEXT, value TEXT, host TEXT, path TEXT, expiry INTEGER, lastAccessed INTEGER, creationTime INTEGER, isSecure INTEGER, isHttpOnly INTEGER, inBrowserElement INTEGER DEFAULT 0, sameSite INTEGER DEFAULT 0, schemeMap INTEGER DEFAULT 0, isPartitionedAttributeSet INTEGER DEFAULT 0, updateTime INTEGER, CONSTRAINT moz_uniqueid UNIQUE (name, host, path, originAttributes));
PRAGMA user_version = 17;
"#;

/// Firefox's local storage schema (`storage/default/<origin>/ls/data.sqlite`).
pub const LOCAL_STORAGE_SCHEMA: &str = r#"
CREATE TABLE database( origin TEXT NOT NULL, usage INTEGER NOT NULL DEFAULT 0, last_vacuum_time INTEGER NOT NULL DEFAULT 0, last_analyze_time INTEGER NOT NULL DEFAULT 0, last_vacuum_size INTEGER NOT NULL DEFAULT 0);
CREATE TABLE data( key TEXT PRIMARY KEY, utf16_length INTEGER NOT NULL, conversion_type INTEGER NOT NULL, compression_type INTEGER NOT NULL, last_access_time INTEGER NOT NULL DEFAULT 0, value BLOB NOT NULL);
"#;

/// Cookies an import brings from [`write_web_data`]'s profile: 11 of the
/// 16 in `cookies.sqlite` (one of them expired, which the engine leaves
/// out) and 2 of the 5 session cookies.
pub const IMPORTED_COOKIES: usize = 13;
/// Local storage values an import brings: 6 on the page's origin, 1 on another.
pub const IMPORTED_STORAGE_ITEMS: u64 = 7;

/// A long local storage value, stored Snappy-compressed.
pub fn big_storage_value() -> String {
    "session-token-0123456789abcdef;".repeat(64)
}

/// Writes sign-in state into a fixture profile: `cookies.sqlite`, session
/// cookies in `sessionstore-backups/recovery.jsonlz4`, and local storage
/// under `storage/default`. `origin` (`http://app.notolibra.localhost:8123`)
/// is the site the cookies and storage belong to, so a check can serve it;
/// times are relative to `now_ms`. Names start with `nl_`; each is a case
/// (`firefox::cookies`'s tests and the app's hidden import check list them).
pub fn write_web_data(profile: &Path, now_ms: i64, origin: &str) -> std::io::Result<()> {
    let io = |e: rusqlite::Error| std::io::Error::other(e.to_string());
    let host = origin.split_once("://").map(|(_, rest)| rest).unwrap_or(origin).split(':').next().unwrap_or_default().to_owned();
    let parent = format!(".{}", host.split_once('.').map(|(_, rest)| rest).unwrap_or(&host));
    let us = |ms: i64| ms * 1000;
    let day = DAY_MS;

    let _ = std::fs::remove_file(profile.join("cookies.sqlite"));
    let connection = Connection::open(profile.join("cookies.sqlite")).map_err(io)?;
    connection.execute_batch(COOKIES_SCHEMA).map_err(io)?;
    // (attributes, name, value, host, path, expiry ms, secure, httponly, sameSite, schemeMap, CHIPS)
    #[allow(clippy::type_complexity)]
    let rows: Vec<(&str, &str, &str, &str, &str, i64, bool, bool, i64, i64, bool)> = vec![
        ("", "nl_plain", "plain-value", &host, "/", now_ms + 30 * day, false, false, 256, 1, false),
        ("", "nl_http", "http-only-value", &parent, "/", now_ms + 30 * day, false, true, 1, 2, false),
        ("", "nl_secure", "secure-value", &host, "/", now_ms + 30 * day, true, false, 0, 2, false),
        ("", "nl_strict", "strict-value", &host, "/", now_ms + 30 * day, false, false, 2, 1, false),
        ("", "nl_none_insecure", "none-value", &host, "/", now_ms + 30 * day, false, false, 0, 1, false),
        ("", "nl_path", "path-value", &host, "/private", now_ms + 30 * day, false, false, 256, 1, false),
        ("^partitionKey=%28https%2Ctop.example.test%29", "nl_chips", "chips-value", &host, "/", now_ms + 30 * day, true, false, 0, 2, true),
        (
            "^partitionKey=%28https%2Ctop.example.test%2Cf%29",
            "nl_chips_aba",
            "aba-value",
            &host,
            "/",
            now_ms + 30 * day,
            true,
            false,
            0,
            2,
            true,
        ),
        ("", "nl_both", "from-database", &host, "/", now_ms + 30 * day, false, false, 256, 1, false),
        // Five years ahead: past Chromium's 400-day cap, and created three years ago.
        ("", "nl_long", "long-value", &host, "/", now_ms + 5 * 365 * day, false, false, 256, 1, false),
        ("", "nl_expired", "expired-value", &host, "/", now_ms - day, false, false, 256, 1, false),
        ("^userContextId=2", "nl_container", "container-value", &host, "/", now_ms + 30 * day, false, false, 256, 1, false),
        ("^privateBrowsingId=1", "nl_private", "private-value", &host, "/", now_ms + 30 * day, false, false, 256, 1, false),
        ("^partitionKey=%28https%2Ctop.example.test%29", "nl_tcp", "tcp-value", &host, "/", now_ms + 30 * day, true, false, 0, 2, false),
        ("^firstPartyDomain=example.test", "nl_fpi", "fpi-value", &host, "/", now_ms + 30 * day, false, false, 256, 1, false),
        ("", "nl_file", "file-value", "", "/", now_ms + 30 * day, false, false, 256, 4, false),
    ];
    for (attributes, name, value, cookie_host, path, expiry, secure, http_only, same_site, scheme_map, chips) in rows {
        let created = if name == "nl_long" { now_ms - 3 * 365 * day } else { now_ms - day };
        connection
            .execute(
                "INSERT INTO moz_cookies (originAttributes, name, value, host, path, expiry, lastAccessed, creationTime, isSecure, isHttpOnly, sameSite, schemeMap, isPartitionedAttributeSet, updateTime)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![attributes, name, value, cookie_host, path, expiry, us(now_ms - 3_600_000), us(created), secure, http_only, same_site, scheme_map, chips, us(now_ms - 7_200_000)],
            )
            .map_err(io)?;
    }
    drop(connection);

    // Session cookies, in the saved session (kept with its tabs if there is one).
    let file = profile.join("sessionstore-backups/recovery.jsonlz4");
    let mut session = std::fs::read(&file)
        .ok()
        .and_then(|bytes| crate::import::firefox::session::decode_mozlz4(&bytes).ok())
        .and_then(|text| serde_json::from_slice::<serde_json::Value>(&text).ok())
        .unwrap_or_else(|| json!({ "version": ["sessionrestore", 1], "session": { "lastUpdate": now_ms }, "windows": [] }));
    let attributes = |context: u64, partition: &str| json!({ "firstPartyDomain": "", "geckoViewSessionContextId": "", "partitionKey": partition, "privateBrowsingId": 0, "userContextId": context });
    session["cookies"] = json!([
        { "host": parent, "name": "nl_session", "value": "session-value", "path": "/", "secure": true, "httponly": true, "sameSite": 1, "schemeMap": 2, "originAttributes": attributes(0, "") },
        { "host": host, "name": "nl_session_plain", "value": "session-plain-value", "path": "/", "sameSite": 256, "schemeMap": 1, "originAttributes": attributes(0, "") },
        { "host": host, "name": "nl_both", "value": "from-session", "path": "/", "sameSite": 256, "schemeMap": 1, "originAttributes": attributes(0, "") },
        { "host": host, "name": "nl_session_container", "value": "x", "path": "/", "sameSite": 256, "schemeMap": 1, "originAttributes": attributes(4, "") },
        { "host": host, "name": "nl_session_partitioned", "value": "x", "path": "/", "secure": true, "sameSite": 0, "schemeMap": 2, "isPartitioned": true, "originAttributes": attributes(0, "(https,top.example.test)") }
    ]);
    std::fs::create_dir_all(profile.join("sessionstore-backups"))?;
    std::fs::write(&file, encode_mozlz4(session.to_string().as_bytes()))?;

    // Local storage: the page's origin, another, and three left out.
    let folder = |origin: &str| origin.replacen("://", "+++", 1).replace(':', "+");
    let write_area = |name: &str, recorded: &str, items: &[(&str, Vec<u8>, i64, i64, i64)]| -> std::io::Result<()> {
        let dir = profile.join("storage/default").join(name).join("ls");
        std::fs::create_dir_all(&dir)?;
        let _ = std::fs::remove_file(dir.join("data.sqlite"));
        let connection = Connection::open(dir.join("data.sqlite")).map_err(io)?;
        connection.execute_batch(LOCAL_STORAGE_SCHEMA).map_err(io)?;
        connection.execute("INSERT INTO database (origin) VALUES (?1)", [recorded]).map_err(io)?;
        for (key, value, length, conversion, compression) in items {
            connection
                .execute(
                    "INSERT INTO data (key, utf16_length, conversion_type, compression_type, value) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![key, length, conversion, compression, value],
                )
                .map_err(io)?;
        }
        Ok(())
    };
    let utf8 = |text: &str| (text.as_bytes().to_vec(), text.encode_utf16().count() as i64, 1, 0);
    let big = big_storage_value();
    let compressed = snap::raw::Encoder::new().compress_vec(big.as_bytes()).map_err(std::io::Error::other)?;
    let (token, token_len, _, _) = utf8("token-123");
    let (latin1, latin1_len, _, _) = utf8("café");
    let (emoji, emoji_len, _, _) = utf8("🔑 key");
    write_area(
        &folder(origin),
        origin,
        &[
            ("nl_token", token, token_len, 1, 0),
            ("nl_big", compressed, big.len() as i64, 1, 1),
            ("nl_latin1", latin1, latin1_len, 1, 0),
            ("nl_emoji", emoji, emoji_len, 1, 0),
            // A lone surrogate, kept as raw UTF-16 code units.
            ("nl_lone", vec![0x00, 0xD8, 0x41, 0x00], 2, 0, 0),
        ],
    )?;
    // One value stored as TEXT rather than a BLOB.
    let connection = Connection::open(profile.join("storage/default").join(folder(origin)).join("ls/data.sqlite")).map_err(io)?;
    connection
        .execute(
            "INSERT INTO data (key, utf16_length, conversion_type, compression_type, value) VALUES ('nl_text', 14, 1, 0, 'stored as text')",
            [],
        )
        .map_err(io)?;
    drop(connection);
    let other = "https://other.example.test:8443";
    write_area(&folder(other), other, &[("nl_other", b"other".to_vec(), 5, 1, 0)])?;
    write_area(
        &format!("{}^userContextId=1", folder(origin)),
        &format!("{origin}^userContextId=1"),
        &[("nl_container", b"x".to_vec(), 1, 1, 0)],
    )?;
    write_area(
        &format!("{}^partitionKey=%28https%2Ctop.example.test%29", folder(origin)),
        origin,
        &[("nl_partitioned", b"x".to_vec(), 1, 1, 0)],
    )?;
    write_area(
        "moz-extension+++0b1c2d3e-aaaa-bbbb-cccc-000000000000",
        "moz-extension://0b1c2d3e-aaaa-bbbb-cccc-000000000000",
        &[("nl_extension", b"x".to_vec(), 1, 1, 0)],
    )?;
    Ok(())
}
