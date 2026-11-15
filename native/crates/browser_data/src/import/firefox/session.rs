//! Firefox's and Zen's saved sessions: open windows and tabs, Zen's spaces
//! (workspaces), essentials, pinned tabs and folders.
//!
//! **Files**, newest kept first:
//! - `zen-sessions.jsonlz4` (Zen 1.15 and later): `{ lastCollected, tabs,
//!   spaces, folders, groups, splitViewData }`, every window's tabs in one
//!   list, each naming its space (`zenWorkspace`).
//! - `sessionstore-backups/recovery.jsonlz4` (written every 15 s while the
//!   browser runs), `sessionstore.jsonlz4` (at a clean quit),
//!   `sessionstore-backups/recovery.baklz4` and `previous.jsonlz4`:
//!   `{ session: { lastUpdate }, windows: [{ tabs, groups, spaces?, … }] }`.
//!   Zen's windows carry `spaces` and `activeZenSpace` here too.
//!
//! The newest readable file wins (`lastCollected` against `session.lastUpdate`);
//! on a tie Zen's own file does. Older Zen kept spaces in places.sqlite's
//! `zen_workspaces` table; the importer reads names and icons from there
//! when the session has none.
//!
//! **mozLz4:** the magic `mozLz40\0`, the decompressed size as a 32-bit
//! little-endian number, then one LZ4 block.
//!
//! **A tab** is its `entries` (its back/forward list) with `index`, 1-based,
//! the current entry. Tabs with nothing to restore are left out: Zen's empty
//! placeholder tabs (`zenIsEmpty`), its Glance previews (`zenIsGlance`), and
//! `about:` pages. `hidden` isn't a reason: Zen hides other spaces' tabs.

use crate::session::{ImportedSession, SessionSpace, SessionTab};
use serde_json::Value;
use std::collections::HashMap;

const MAGIC: &[u8] = b"mozLz40\0";

/// Decodes a mozLz4 file's bytes.
pub fn decode_mozlz4(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let body = bytes.strip_prefix(MAGIC).ok_or("not a mozLz4 file")?;
    if body.len() < 4 {
        return Err("truncated mozLz4 file".into());
    }
    let size = u32::from_le_bytes([body[0], body[1], body[2], body[3]]) as usize;
    // Sessions are megabytes; refuse sizes that can't be a session.
    if size > 1 << 30 {
        return Err("mozLz4 size out of range".into());
    }
    let out = lz4_flex::block::decompress(&body[4..], size).map_err(|e| e.to_string())?;
    if out.len() != size {
        return Err(format!("mozLz4 file says {size} bytes, holds {}", out.len()));
    }
    Ok(out)
}

/// Encodes bytes as mozLz4 (fixtures and tests).
pub fn encode_mozlz4(bytes: &[u8]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&lz4_flex::block::compress(bytes));
    out
}

/// The session files to try, Zen's own first.
pub const ZEN_SESSION: &str = "zen-sessions.jsonlz4";
pub const SESSION_FILES: &[&str] = &[
    "sessionstore-backups/recovery.jsonlz4",
    "sessionstore.jsonlz4",
    "sessionstore-backups/recovery.baklz4",
    "sessionstore-backups/previous.jsonlz4",
];

/// A space's name and icon from an older Zen's `zen_workspaces` table.
#[derive(Clone, Debug, Default)]
pub struct LegacySpace {
    pub name: String,
    pub icon: Option<String>,
    pub position: i64,
}

fn str_of<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn bool_of(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn int_of(value: &Value, key: &str) -> Option<i64> {
    value.get(key).and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
}

/// When a parsed session file was saved (ms).
pub fn collected(session: &Value) -> i64 {
    int_of(session, "lastCollected").or_else(|| session.pointer("/session/lastUpdate").and_then(Value::as_i64)).unwrap_or(0)
}

/// What a tab restores to: its current entry's address and title.
fn tab_entry(tab: &Value) -> Option<(String, String)> {
    let entries = tab.get("entries")?.as_array()?;
    if entries.is_empty() {
        // A tab that never loaded keeps what was typed for it.
        let typed = str_of(tab, "userTypedValue")?;
        return Some((typed.to_owned(), String::new()));
    }
    let index = int_of(tab, "index").unwrap_or(entries.len() as i64).clamp(1, entries.len() as i64) as usize;
    let entry = &entries[index - 1];
    Some((str_of(entry, "url")?.to_owned(), str_of(entry, "title").unwrap_or("").to_owned()))
}

fn restorable(url: &str) -> bool {
    !url.is_empty()
        && !url.starts_with("about:")
        && !url.starts_with("chrome:")
        && !url.starts_with("moz-extension:")
        && !url.starts_with("javascript:")
}

/// One parsed tab, before grouping.
struct Tab {
    tab: SessionTab,
    space: Option<String>,
    essential: bool,
}

fn parse_tab(value: &Value, folders: &HashMap<String, String>) -> Option<Tab> {
    if bool_of(value, "zenIsEmpty") || bool_of(value, "zenIsGlance") {
        return None;
    }
    let (url, title) = tab_entry(value)?;
    if !restorable(&url) {
        return None;
    }
    let folder = str_of(value, "groupId").and_then(|id| folders.get(id).cloned());
    Some(Tab {
        tab: SessionTab {
            url,
            title,
            pinned: bool_of(value, "pinned"),
            folder,
            selected: bool_of(value, "_zenIsActiveTab"),
            last_accessed: int_of(value, "lastAccessed").unwrap_or(0),
        },
        space: str_of(value, "zenWorkspace").map(str::to_owned),
        essential: bool_of(value, "zenEssential"),
    })
}

/// Folder and tab-group names by id, from a list of `folders` or `groups`.
fn folder_names(lists: &[&Value]) -> HashMap<String, String> {
    let mut names = HashMap::new();
    for list in lists {
        for folder in list.as_array().into_iter().flatten() {
            if let Some(id) = str_of(folder, "id") {
                names.insert(id.to_owned(), str_of(folder, "name").or(str_of(folder, "label")).unwrap_or("Folder").to_owned());
            }
        }
    }
    names
}

/// Spaces from a `spaces` list: (id, space), in `position` order.
fn spaces_of(list: Option<&Value>) -> Vec<(i64, SessionSpace)> {
    let mut spaces: Vec<(i64, SessionSpace)> = list
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(order, space)| {
            let id = str_of(space, "uuid")?.to_owned();
            let name = str_of(space, "name").unwrap_or("Space").to_owned();
            let icon = str_of(space, "icon").filter(|i| !i.is_empty()).map(str::to_owned);
            Some((int_of(space, "position").unwrap_or(order as i64), SessionSpace { id, name, icon, tabs: Vec::new() }))
        })
        .collect();
    spaces.sort_by_key(|(position, _)| *position);
    spaces
}

/// Builds the session from a parsed session file. `legacy` names spaces an
/// older Zen kept in places.sqlite.
pub fn parse(session: &Value, source: &str, label: &str, legacy: &HashMap<String, LegacySpace>) -> ImportedSession {
    let mut out =
        ImportedSession { source: source.to_owned(), label: label.to_owned(), collected: collected(session), ..Default::default() };
    // Zen's file is one flat window; sessionstore has windows.
    let windows: Vec<&Value> = match session.get("windows").and_then(Value::as_array) {
        Some(windows) => windows.iter().collect(),
        None => vec![session],
    };
    let mut spaces: Vec<SessionSpace> = Vec::new();
    let mut known = std::collections::HashSet::new();
    for window in &windows {
        for (_, space) in spaces_of(window.get("spaces")) {
            if known.insert(space.id.clone()) {
                spaces.push(space);
            }
        }
    }
    let selected_window = int_of(session, "selectedWindow").unwrap_or(1).max(1) as usize;
    for (number, window) in windows.iter().enumerate() {
        let folders = folder_names(&[window.get("folders").unwrap_or(&Value::Null), window.get("groups").unwrap_or(&Value::Null)]);
        if out.active_space.is_none() && (number + 1 == selected_window || windows.len() == 1) {
            out.active_space = str_of(window, "activeZenSpace").or(str_of(window, "workspaceID")).map(str::to_owned);
        }
        let selected = int_of(window, "selected").unwrap_or(0);
        for (index, value) in window.get("tabs").and_then(Value::as_array).into_iter().flatten().enumerate() {
            let Some(mut tab) = parse_tab(value, &folders) else { continue };
            // sessionstore marks the window's selected tab by index (1-based).
            if selected > 0 && index as i64 + 1 == selected && value.get("_zenIsActiveTab").is_none() {
                tab.tab.selected = true;
            }
            if tab.essential {
                if !out.essentials.iter().any(|t| t.url == tab.tab.url) {
                    out.essentials.push(tab.tab);
                }
                continue;
            }
            let space_id = match tab.space {
                Some(id) => id,
                // No spaces (Firefox): one per window.
                None => format!("window-{}", number + 1),
            };
            if !known.contains(&space_id) {
                known.insert(space_id.clone());
                let legacy_space = legacy.get(&space_id);
                let name = legacy_space
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| if space_id.starts_with("window-") { format!("Window {}", number + 1) } else { "Space".into() });
                spaces.push(SessionSpace { id: space_id.clone(), name, icon: legacy_space.and_then(|s| s.icon.clone()), tabs: Vec::new() });
            }
            if let Some(space) = spaces.iter_mut().find(|s| s.id == space_id) {
                space.tabs.push(tab.tab);
            }
        }
    }
    // Spaces named only by an older Zen take their names from places.sqlite.
    for space in &mut spaces {
        if let Some(old) = legacy.get(&space.id) {
            if space.name == "Space" {
                space.name = old.name.clone();
            }
            if space.icon.is_none() {
                space.icon = old.icon.clone();
            }
        }
        // Pinned first, keeping each kind's order.
        space.tabs.sort_by_key(|tab| !tab.pinned);
    }
    out.spaces = spaces.into_iter().filter(|s| !s.tabs.is_empty()).collect();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mozlz4_round_trips_and_rejects_garbage() {
        let text = br#"{"windows":[]}"#.repeat(100);
        let encoded = encode_mozlz4(&text);
        assert!(encoded.starts_with(b"mozLz40\0"));
        assert!(encoded.len() < text.len());
        assert_eq!(decode_mozlz4(&encoded).unwrap(), text);
        assert!(decode_mozlz4(b"{}").is_err());
        assert!(decode_mozlz4(b"mozLz40\0\x01").is_err());
        let mut wrong_size = encoded.clone();
        wrong_size[8] = wrong_size[8].wrapping_add(1);
        assert!(decode_mozlz4(&wrong_size).is_err());
    }

    fn tab(url: &str, space: &str) -> Value {
        json!({ "entries": [{ "url": "https://first.example/", "title": "First" }, { "url": url, "title": format!("T {url}") }], "index": 2, "zenWorkspace": space, "pinned": false, "zenEssential": false, "hidden": true })
    }

    #[test]
    fn zen_sessions_group_by_space_with_essentials_pinned_and_folders() {
        let mut pinned = tab("https://pinned.example/", "{w}");
        pinned["pinned"] = json!(true);
        let mut essential = tab("https://mail.example/", "{w}");
        essential["zenEssential"] = json!(true);
        essential["pinned"] = json!(true);
        let mut foldered = tab("https://in-folder.example/", "{p}");
        foldered["groupId"] = json!("f1");
        let mut active = tab("https://active.example/", "{p}");
        active["_zenIsActiveTab"] = json!(true);
        let session = json!({
            "lastCollected": 1_792_000_000_000i64,
            "spaces": [
                { "uuid": "{p}", "name": "Personal", "icon": "🏠", "position": 2 },
                { "uuid": "{w}", "name": "Work", "icon": "💼", "position": 1 },
                { "uuid": "{e}", "name": "Empty", "position": 3 }
            ],
            "folders": [{ "id": "f1", "name": "Reading" }],
            "tabs": [
                tab("https://work.example/", "{w}"),
                pinned,
                essential,
                foldered,
                active,
                { "entries": [{ "url": "about:newtab" }], "index": 1, "zenWorkspace": "{w}" },
                { "entries": [{ "url": "https://x.example/" }], "index": 1, "zenWorkspace": "{w}", "zenIsEmpty": true },
                { "entries": [{ "url": "https://glance.example/" }], "index": 1, "zenWorkspace": "{w}", "zenIsGlance": true }
            ]
        });
        let parsed = parse(&session, "zen:p", "Zen — p", &HashMap::new());
        assert_eq!(parsed.collected, 1_792_000_000_000);
        assert_eq!(parsed.essentials.iter().map(|t| t.url.as_str()).collect::<Vec<_>>(), ["https://mail.example/"]);
        let spaces: Vec<(&str, Option<&str>, Vec<&str>)> =
            parsed.spaces.iter().map(|s| (s.name.as_str(), s.icon.as_deref(), s.tabs.iter().map(|t| t.url.as_str()).collect())).collect();
        assert_eq!(
            spaces,
            [
                ("Work", Some("💼"), vec!["https://pinned.example/", "https://work.example/"]),
                ("Personal", Some("🏠"), vec!["https://in-folder.example/", "https://active.example/"]),
            ]
        );
        assert_eq!(parsed.spaces[0].tabs[1].title, "T https://work.example/", "the current entry, not the first");
        assert_eq!(parsed.spaces[1].tabs[0].folder.as_deref(), Some("Reading"));
        assert!(parsed.spaces[1].tabs[1].selected);
        assert_eq!(parsed.tab_count(), 5);
    }

    #[test]
    fn firefox_windows_without_spaces_become_one_space_each() {
        let session = json!({
            "session": { "lastUpdate": 5 },
            "selectedWindow": 2,
            "windows": [
                { "tabs": [{ "entries": [{ "url": "https://a.example/", "title": "A" }], "index": 1 }], "selected": 1 },
                { "tabs": [
                    { "entries": [{ "url": "https://b.example/", "title": "B" }], "index": 1, "groupId": "g" },
                    { "entries": [], "userTypedValue": "https://typed.example/" }
                  ], "groups": [{ "id": "g", "name": "Research", "color": "blue" }], "selected": 2 }
            ]
        });
        let parsed = parse(&session, "firefox:x", "Firefox — x", &HashMap::new());
        assert_eq!(parsed.collected, 5);
        let names: Vec<&str> = parsed.spaces.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Window 1", "Window 2"]);
        assert!(parsed.spaces[0].tabs[0].selected);
        assert_eq!(parsed.spaces[1].tabs[0].folder.as_deref(), Some("Research"));
        assert_eq!(parsed.spaces[1].tabs[1].url, "https://typed.example/");
        assert!(parsed.spaces[1].tabs[1].selected);
    }

    #[test]
    fn older_zen_names_spaces_from_places() {
        let session = json!({ "windows": [{ "tabs": [tab("https://a.example/", "{old}")] }] });
        let legacy = HashMap::from([("{old}".to_owned(), LegacySpace { name: "Research".into(), icon: Some("🔬".into()), position: 0 })]);
        let parsed = parse(&session, "zen:x", "Zen", &legacy);
        assert_eq!((parsed.spaces[0].name.as_str(), parsed.spaces[0].icon.as_deref()), ("Research", Some("🔬")));
    }

    #[test]
    fn malformed_values_are_skipped_not_fatal() {
        let session = json!({ "windows": [{ "tabs": [{ "entries": "nope" }, { "index": 3 }, 7, { "entries": [{ "url": "https://ok.example/" }], "index": 9 }] }] });
        let parsed = parse(&session, "zen:x", "Zen", &HashMap::new());
        assert_eq!(parsed.tab_count(), 1);
        assert_eq!(parsed.spaces[0].tabs[0].url, "https://ok.example/");
    }
}
