//! Sites' local storage from a Firefox-family profile (Firefox's "LSNG",
//! the default since Firefox 92).
//!
//! **Layout:** one folder per origin and context under `storage/default`,
//! named from the origin with `://` and `:` as `+++` and `+`
//! (`https+++example.com+8443`), and the context's attributes after a `^`
//! (`^userContextId=2`, `^partitionKey=%28https%2Cexample.com%29`). Its
//! `ls/data.sqlite` has `database(origin, …)` and `data(key TEXT,
//! utf16_length, conversion_type, compression_type, last_access_time,
//! value)`.
//!
//! **Values** (`dom/localstorage/LSValue.h`): `compression_type` 1 is a raw
//! Snappy block, 0 none; `conversion_type` 1 is UTF-8 (converted from the
//! page's UTF-16), 0 the page's UTF-16 code units as they were (little
//! endian; Firefox keeps those when the string has unpaired surrogates, so
//! UTF-8 would lose them). `utf16_length` tells raw UTF-16 from a Latin-1
//! byte string written by older versions. A value may be stored as TEXT
//! rather than a BLOB. Checked against Macklin's Zen profile (counts only):
//! 9,591 UTF-8 values, 3,349 UTF-8 and Snappy, 4 raw UTF-16; 107 as TEXT.
//!
//! **What comes over:** the default context's http and https origins, as
//! first-party storage. Left out and counted: partitioned (third-party)
//! storage, containers, private windows, and extensions' and `file:`
//! storage. The legacy `webappsstore.sqlite` (before LSNG), session
//! storage, IndexedDB, Cache Storage and service workers aren't read.

use super::super::site_storage::{LocalStorageStore, OriginStorage, StorageWrite};
use super::super::{DataKind, Family, ImportContext, ImportError, Importer, Outcome, Probe, SourceProfile};
use super::count_label;
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use std::path::Path;
use std::sync::Arc;

/// Origins per batch written to the store.
const BATCH: usize = 100;

const ROOT: &str = "storage/default";

/// Why an origin's storage isn't imported.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Skipped {
    /// Third-party storage, partitioned under a top-level site.
    pub partitioned: u64,
    pub containers: u64,
    pub private: u64,
    /// Extensions, `file:` pages and other non-web origins, other contexts.
    pub other: u64,
    /// A database that couldn't be read.
    pub unreadable: u64,
}

/// Where each origin folder with local storage goes.
#[derive(Debug, PartialEq, Eq)]
enum Folder {
    Web(String),
    Partitioned,
    Container,
    Private,
    Other,
}

impl Folder {
    fn count(&self, skipped: &mut Skipped) {
        match self {
            Folder::Web(_) => {}
            Folder::Partitioned => skipped.partitioned += 1,
            Folder::Container => skipped.containers += 1,
            Folder::Private => skipped.private += 1,
            Folder::Other => skipped.other += 1,
        }
    }
}

/// The origin folders with local storage, by name, classified from the name alone.
fn folders(profile: &Path) -> Vec<(String, Folder)> {
    let Ok(entries) = std::fs::read_dir(profile.join(ROOT)) else { return Vec::new() };
    let mut out: Vec<(String, Folder)> = entries
        .flatten()
        .filter(|entry| entry.path().join("ls/data.sqlite").is_file())
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let folder = classify(&name);
            (name, folder)
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn classify(name: &str) -> Folder {
    if let Some((_, attributes)) = name.split_once('^') {
        return if attributes.contains("partitionKey=") {
            Folder::Partitioned
        } else if attributes.contains("privateBrowsingId=") {
            Folder::Private
        } else if attributes.contains("userContextId=") {
            Folder::Container
        } else {
            Folder::Other
        };
    }
    match origin_from_folder(name) {
        Some(origin) => Folder::Web(origin),
        None => Folder::Other,
    }
}

/// `https+++example.com+8443` → `https://example.com:8443`; http(s) only.
pub fn origin_from_folder(name: &str) -> Option<String> {
    let (scheme, rest) = name.split_once("+++")?;
    if !matches!(scheme, "http" | "https") || rest.is_empty() {
        return None;
    }
    let host_port = match rest.rsplit_once('+') {
        Some((host, port)) if !host.is_empty() && port.parse::<u16>().is_ok() => format!("{host}:{port}"),
        _ => rest.to_owned(),
    };
    Some(format!("{scheme}://{host_port}"))
}

/// A value's bytes as the page's UTF-16 code units (module docs).
pub fn decode_value(value: ValueRef<'_>, conversion: i64, compression: i64, utf16_length: i64) -> Option<Vec<u16>> {
    let stored: &[u8] = match value {
        ValueRef::Blob(bytes) | ValueRef::Text(bytes) => bytes,
        ValueRef::Null => &[],
        _ => return None,
    };
    let decompressed;
    let bytes = match compression {
        0 => stored,
        1 => {
            decompressed = snap::raw::Decoder::new().decompress_vec(stored).ok()?;
            &decompressed[..]
        }
        _ => return None,
    };
    match conversion {
        1 => Some(String::from_utf8_lossy(bytes).encode_utf16().collect()),
        0 if utf16_length >= 0 && bytes.len() == 2 * utf16_length as usize && bytes.len() != utf16_length as usize => {
            Some(bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect())
        }
        0 => Some(bytes.iter().map(|&b| b as u16).collect()),
        _ => None,
    }
}

/// One origin's items from a copy of its `ls/data.sqlite`; `Ok(None)` if
/// its recorded origin isn't the default context's (and so not for import).
fn read_origin(connection: &Connection, folder_origin: &str) -> rusqlite::Result<Option<OriginStorage>> {
    let recorded: Option<String> = connection.query_row("SELECT origin FROM database", [], |row| row.get(0)).ok();
    let origin = match recorded {
        Some(origin) if origin.contains('^') => return Ok(None),
        Some(origin) if origin.starts_with("http://") || origin.starts_with("https://") => origin,
        Some(_) => return Ok(None),
        None => folder_origin.to_owned(),
    };
    let mut statement = connection.prepare("SELECT key, utf16_length, conversion_type, compression_type, value FROM data")?;
    let mut rows = statement.query([])?;
    let mut items = Vec::new();
    while let Some(row) = rows.next()? {
        let key: String = match row.get_ref(0)? {
            ValueRef::Text(bytes) | ValueRef::Blob(bytes) => String::from_utf8_lossy(bytes).into_owned(),
            _ => continue,
        };
        let length: i64 = row.get::<_, Option<i64>>(1)?.unwrap_or(-1);
        let conversion: i64 = row.get::<_, Option<i64>>(2)?.unwrap_or(1);
        let compression: i64 = row.get::<_, Option<i64>>(3)?.unwrap_or(0);
        if let Some(value) = decode_value(row.get_ref(4)?, conversion, compression, length) {
            items.push((key.encode_utf16().collect(), value));
        }
    }
    Ok(Some(OriginStorage { origin, items }))
}

/// Sites' local storage into the engine's profile (or any [`LocalStorageStore`]).
pub struct SiteStorageImporter {
    store: Arc<dyn LocalStorageStore>,
}

impl SiteStorageImporter {
    pub fn new(store: Arc<dyn LocalStorageStore>) -> Self {
        SiteStorageImporter { store }
    }
}

impl Importer for SiteStorageImporter {
    fn kind(&self) -> DataKind {
        DataKind::SiteStorage
    }

    fn family(&self) -> Family {
        Family::Firefox
    }

    fn probe(&self, profile: &SourceProfile) -> Probe {
        if let Err(reason) = self.store.ready() {
            return Probe::Unavailable(reason);
        }
        let sites = folders(&profile.path).iter().filter(|(_, folder)| matches!(folder, Folder::Web(_))).count() as u64;
        if sites == 0 {
            Probe::Unavailable("No site data".into())
        } else {
            Probe::Available { detail: Some(format!("Local storage of {}", count_label(sites, "site", "sites"))) }
        }
    }

    fn import(&self, cx: &ImportContext<'_>) -> Result<Outcome, ImportError> {
        self.store.ready().map_err(ImportError::Destination)?;
        let folders = folders(&cx.profile().path);
        if folders.is_empty() {
            return Err(ImportError::Source("no local storage in this profile".into()));
        }
        let mut skipped = Skipped::default();
        let web: Vec<(String, String)> = folders
            .into_iter()
            .filter_map(|(name, folder)| match folder {
                Folder::Web(origin) => Some((name, origin)),
                other => {
                    other.count(&mut skipped);
                    None
                }
            })
            .collect();
        let total = web.len() as u64;
        cx.progress(0, Some(total));
        let mut written = StorageWrite::default();
        let mut read_items = 0u64;
        let mut done = 0u64;
        for chunk in web.chunks(BATCH) {
            cx.check_cancelled()?;
            let mut batch = Vec::with_capacity(chunk.len());
            for (name, origin) in chunk {
                let read = cx.sqlite(&format!("{ROOT}/{name}/ls/data.sqlite")).and_then(|connection| match connection {
                    Some(connection) => read_origin(&connection, origin).map_err(ImportError::from),
                    None => Ok(None),
                });
                match read {
                    Ok(Some(storage)) if !storage.items.is_empty() => {
                        read_items += storage.items.len() as u64;
                        batch.push(storage);
                    }
                    Ok(Some(_)) => {}
                    Ok(None) => skipped.other += 1,
                    // One unreadable site doesn't stop the others.
                    Err(_) => skipped.unreadable += 1,
                }
            }
            if !batch.is_empty() {
                written += self.store.write(&batch, true).map_err(ImportError::Destination)?;
            }
            done += chunk.len() as u64;
            cx.progress(done, Some(total));
        }
        let mut notes = Vec::new();
        if written.origins > 0 {
            notes.push(format!(
                "Local storage of {} ({})",
                count_label(written.origins, "site", "sites"),
                count_label(read_items, "value", "values")
            ));
        }
        let mut values = |n: u64, text: &str| {
            if n > 0 {
                notes.push(format!("{} {text}", count_label(n, "value", "values")));
            }
        };
        values(written.unchanged, "already here");
        values(written.updated, "replaced with Zen’s");
        values(written.refused, "over a site’s storage limit, left out");
        let mut sites = |n: u64, text: &str| {
            if n > 0 {
                notes.push(format!("{text} of {} left out", count_label(n, "site", "sites")));
            }
        };
        sites(skipped.partitioned, "Third-party storage (kept per site by Zen)");
        sites(skipped.containers, "Container storage");
        sites(skipped.private + skipped.other + written.invalid_origins, "Extension, file and other storage");
        sites(skipped.unreadable, "Unreadable storage");
        notes.push("IndexedDB isn’t imported: sites that keep sign-ins there ask again".into());
        Ok(Outcome { added: written.added, updated: written.updated, skipped: written.unchanged + written.kept + written.refused, notes })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;
    use crate::import::{Decline, ImportRequest, Registry};
    use std::collections::{BTreeMap, HashMap};
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;

    type Area = BTreeMap<Vec<u16>, Vec<u16>>;

    #[derive(Default)]
    struct MapStore {
        origins: Mutex<HashMap<String, Area>>,
    }

    impl LocalStorageStore for MapStore {
        fn ready(&self) -> Result<(), String> {
            Ok(())
        }
        fn write(&self, origins: &[OriginStorage], overwrite: bool) -> Result<StorageWrite, String> {
            let mut map = self.origins.lock().unwrap();
            let mut write = StorageWrite::default();
            for origin in origins {
                let area = map.entry(origin.origin.clone()).or_default();
                let mut touched = false;
                for (key, value) in &origin.items {
                    match area.get(key) {
                        Some(here) if here == value => write.unchanged += 1,
                        Some(_) if !overwrite => write.kept += 1,
                        Some(_) => {
                            write.updated += 1;
                            touched = true;
                            area.insert(key.clone(), value.clone());
                        }
                        None => {
                            write.added += 1;
                            touched = true;
                            area.insert(key.clone(), value.clone());
                        }
                    }
                }
                write.origins += touched as u64;
            }
            Ok(write)
        }
    }

    fn utf16(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn names_origins_from_folders() {
        assert_eq!(origin_from_folder("https+++example.com").as_deref(), Some("https://example.com"));
        assert_eq!(origin_from_folder("http+++app.localhost+8443").as_deref(), Some("http://app.localhost:8443"));
        assert_eq!(origin_from_folder("moz-extension+++abcd"), None);
        assert_eq!(origin_from_folder("file++++Users+me+page.html"), None);
        assert_eq!(classify("https+++example.com^partitionKey=%28https%2Ctop.example%29"), Folder::Partitioned);
    }

    #[test]
    fn decodes_each_storage_form() {
        let text = "a long value ".repeat(40);
        let compressed = snap::raw::Encoder::new().compress_vec(text.as_bytes()).unwrap();
        assert_eq!(decode_value(ValueRef::Blob(&compressed), 1, 1, text.len() as i64), Some(utf16(&text)));
        assert_eq!(decode_value(ValueRef::Blob("café".as_bytes()), 1, 0, 4), Some(utf16("café")));
        assert_eq!(decode_value(ValueRef::Text(b"plain"), 1, 0, 5), Some(utf16("plain")));
        assert_eq!(
            decode_value(ValueRef::Blob(&[0x00, 0xD8, 0x41, 0x00]), 0, 0, 2),
            Some(vec![0xD800, 0x41]),
            "raw UTF-16 keeps a lone surrogate"
        );
        assert_eq!(decode_value(ValueRef::Blob(&[0xE9, 0x41]), 0, 0, 2), Some(vec![0xE9, 0x41]), "Latin-1 bytes");
        assert_eq!(decode_value(ValueRef::Blob(b"x"), 7, 0, 1), None);
    }

    #[test]
    fn imports_the_default_context_once() {
        let home = tempfile::tempdir().unwrap();
        let profile_dir = fixtures::write_zen_install(home.path()).unwrap();
        fixtures::write_web_data(&profile_dir, fixtures::NOW_MS, "https://app.example.test").unwrap();
        let profile = crate::import::discover(home.path()).into_iter().find(|p| p.browser.id == "zen").unwrap();
        let store = Arc::new(MapStore::default());
        let mut registry = Registry::new();
        registry.register(Arc::new(SiteStorageImporter::new(store.clone())));
        assert_eq!(
            registry.available(&profile),
            [(DataKind::SiteStorage, Probe::Available { detail: Some("Local storage of 2 sites".into()) })]
        );

        let request = ImportRequest { profile: profile.clone(), kinds: vec![DataKind::SiteStorage] };
        let first = registry.run(&request, &|_| {}, &AtomicBool::new(false), &Decline).kinds[0].result.clone().unwrap();
        assert_eq!(first.added, fixtures::IMPORTED_STORAGE_ITEMS);
        assert!(first.notes.iter().any(|n| n == "Third-party storage (kept per site by Zen) of 1 site left out"), "{:?}", first.notes);
        assert!(first.notes.iter().any(|n| n == "Container storage of 1 site left out"), "{:?}", first.notes);
        assert!(first.notes.iter().any(|n| n == "Extension, file and other storage of 1 site left out"), "{:?}", first.notes);
        {
            let map = store.origins.lock().unwrap();
            let app = &map["https://app.example.test"];
            assert_eq!(app[&utf16("nl_token")], utf16("token-123"));
            assert_eq!(app[&utf16("nl_big")], utf16(&fixtures::big_storage_value()));
            assert_eq!(app[&utf16("nl_latin1")], utf16("café"));
            assert_eq!(app[&utf16("nl_emoji")], utf16("🔑 key"));
            assert_eq!(app[&utf16("nl_lone")], vec![0xD800, 0x41]);
            assert_eq!(app[&utf16("nl_text")], utf16("stored as text"));
            assert_eq!(map["https://other.example.test:8443"].len(), 1);
            assert_eq!(map.len(), 2);
        }

        let again = registry.run(&request, &|_| {}, &AtomicBool::new(false), &Decline).kinds[0].result.clone().unwrap();
        assert_eq!((again.added, again.updated, again.skipped), (0, 0, fixtures::IMPORTED_STORAGE_ITEMS));
    }
}
