//! Workspaces, after Zen Browser's (`src/workspace/workspaces.ts`): separate
//! sets of tabs and panes in one vault, each with a name and an emoji,
//! switched from the ribbon or with ⌃⌥Q / ⌃⌥E. Each keeps its own pane
//! layout. The first, "Default", is the layout from before workspaces and
//! can't be deleted.
//!
//! This is the list and its edits, with the Electron decoder's rules
//! (`decodeWorkspaces`): ids of 1–64 word characters or `-`, unique; names
//! trimmed to 40 characters, "Workspace" when empty; at most four emoji
//! characters; at most 30 workspaces; Default always present. The native
//! app adds `source` to an entry imported from another browser's space, so a
//! re-import finds it instead of making another.

use serde_json::{Map, Value, json};

pub const DEFAULT_ID: &str = "default";
/// The most workspaces a vault keeps (`decodeWorkspaces`' `slice(0, 30)`).
pub const MAX: usize = 30;
const NAME_UNITS: usize = 40;
const ICON_CHARS: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceEntry {
    pub id: String,
    pub name: String,
    /// An emoji (up to four characters), or empty for the name's initial.
    pub icon: String,
    /// Where an imported workspace came from (`"zen:<profile>#<space id>"`).
    pub source: Option<String>,
}

impl WorkspaceEntry {
    pub fn default_entry() -> Self {
        WorkspaceEntry { id: DEFAULT_ID.into(), name: "Default".into(), icon: String::new(), source: None }
    }

    /// What the ribbon shows (`workspaceMark`): the emoji, else the name's
    /// first character in upper case, else a middle dot.
    pub fn mark(&self) -> String {
        if !self.icon.is_empty() {
            return self.icon.clone();
        }
        self.name.trim().chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "·".into())
    }
}

/// `name.trim().slice(0, 40)`: JavaScript counts UTF-16 units; a character
/// that would be split is left out.
pub fn clean_name(name: &str) -> String {
    let mut units = 0;
    name.trim()
        .chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= NAME_UNITS
        })
        .collect()
}

/// `[...icon.trim()].slice(0, 4).join('')`.
pub fn clean_icon(icon: &str) -> String {
    icon.trim().chars().take(ICON_CHARS).collect()
}

fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspaces {
    pub list: Vec<WorkspaceEntry>,
    pub active: String,
}

impl Default for Workspaces {
    fn default() -> Self {
        Workspaces { list: vec![WorkspaceEntry::default_entry()], active: DEFAULT_ID.into() }
    }
}

impl Workspaces {
    /// `decodeWorkspaces`: anything unreadable gives Default alone.
    pub fn decode(value: &Value) -> Self {
        let Some(items) = value.get("list").and_then(Value::as_array) else { return Self::default() };
        let mut list: Vec<WorkspaceEntry> = Vec::new();
        for item in items {
            let (Some(id), Some(name)) = (item.get("id").and_then(Value::as_str), item.get("name").and_then(Value::as_str)) else {
                continue;
            };
            if !valid_id(id) || list.iter().any(|e| e.id == id) {
                continue;
            }
            let name = clean_name(name);
            list.push(WorkspaceEntry {
                id: id.to_owned(),
                name: if name.is_empty() { "Workspace".into() } else { name },
                icon: item.get("icon").and_then(Value::as_str).map(|icon| icon.chars().take(ICON_CHARS).collect()).unwrap_or_default(),
                source: item.get("source").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned),
            });
        }
        list.truncate(MAX);
        if !list.iter().any(|e| e.id == DEFAULT_ID) {
            list.insert(0, WorkspaceEntry::default_entry());
        }
        let active = value
            .get("active")
            .and_then(Value::as_str)
            .filter(|a| list.iter().any(|e| e.id == *a))
            .map(str::to_owned)
            .unwrap_or_else(|| list[0].id.clone());
        Workspaces { list, active }
    }

    /// The stored form: Electron's `{ list: [{ id, name, icon }], active }`,
    /// with `source` on imported entries.
    pub fn encode(&self) -> Value {
        let list: Vec<Value> = self
            .list
            .iter()
            .map(|e| {
                let mut item = Map::new();
                item.insert("id".into(), json!(e.id));
                item.insert("name".into(), json!(e.name));
                item.insert("icon".into(), json!(e.icon));
                if let Some(source) = &e.source {
                    item.insert("source".into(), json!(source));
                }
                Value::Object(item)
            })
            .collect();
        json!({ "list": list, "active": self.active })
    }

    pub fn get(&self, id: &str) -> Option<&WorkspaceEntry> {
        self.list.iter().find(|e| e.id == id)
    }

    pub fn index(&self, id: &str) -> Option<usize> {
        self.list.iter().position(|e| e.id == id)
    }

    pub fn active_entry(&self) -> &WorkspaceEntry {
        self.get(&self.active).unwrap_or(&self.list[0])
    }

    pub fn can_create(&self) -> bool {
        self.list.len() < MAX
    }

    /// Makes `id` active; false if it's already active or unknown.
    pub fn switch_to(&mut self, id: &str) -> bool {
        if id == self.active || self.get(id).is_none() {
            return false;
        }
        self.active = id.to_owned();
        true
    }

    /// The workspace `step` places along the list from the active one,
    /// wrapping around (`cycle`).
    pub fn cycled(&self, step: isize) -> &WorkspaceEntry {
        let index = self.index(&self.active).unwrap_or(0) as isize;
        &self.list[(index + step).rem_euclid(self.list.len() as isize) as usize]
    }

    /// Adds a workspace at the end and makes it active (`create`). `id` is
    /// the caller's fresh id. None when the list is full or the id taken.
    pub fn create(&mut self, id: &str, name: &str, icon: &str, source: Option<String>) -> Option<String> {
        if !self.can_create() || !valid_id(id) || self.get(id).is_some() {
            return None;
        }
        let name = clean_name(name);
        self.list.push(WorkspaceEntry {
            id: id.to_owned(),
            name: if name.is_empty() { "Workspace".into() } else { name },
            icon: clean_icon(icon),
            source,
        });
        self.active = id.to_owned();
        Some(id.to_owned())
    }

    /// Renames or changes the emoji (`update`): an empty name keeps the old
    /// one; an empty emoji clears it.
    pub fn update(&mut self, id: &str, name: Option<&str>, icon: Option<&str>) -> bool {
        let Some(entry) = self.list.iter_mut().find(|e| e.id == id) else { return false };
        let before = entry.clone();
        if let Some(name) = name {
            let name = clean_name(name);
            if !name.is_empty() {
                entry.name = name;
            }
        }
        if let Some(icon) = icon {
            entry.icon = clean_icon(icon);
        }
        *entry != before
    }

    /// Removes a workspace (`remove`); Default stays. When it was active,
    /// the one before it becomes active. Returns whether it was removed.
    pub fn remove(&mut self, id: &str) -> bool {
        if id == DEFAULT_ID {
            return false;
        }
        let Some(index) = self.index(id) else { return false };
        self.list.remove(index);
        if self.active == id {
            self.active = self.list[index.saturating_sub(1).min(self.list.len() - 1)].id.clone();
        }
        true
    }

    /// Moves a workspace one place up (-1) or down (1) (`move`).
    pub fn shift(&mut self, id: &str, step: isize) -> bool {
        let Some(index) = self.index(id) else { return false };
        let target = index as isize + step;
        if target < 0 || target >= self.list.len() as isize {
            return false;
        }
        self.list.swap(index, target as usize);
        true
    }

    /// The workspace imported from `source`, if any.
    pub fn by_source(&self, source: &str) -> Option<&WorkspaceEntry> {
        self.list.iter().find(|e| e.source.as_deref() == Some(source))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_as_the_electron_app_does() {
        assert_eq!(Workspaces::decode(&Value::Null), Workspaces::default());
        assert_eq!(Workspaces::decode(&json!({ "list": "nope" })), Workspaces::default());
        let decoded = Workspaces::decode(&json!({
            "list": [
                { "id": "a1", "name": "  Research  ", "icon": "📚🧠🎯🌱🎨" },
                { "id": "a1", "name": "Duplicate" },
                { "id": "bad id", "name": "Spaces" },
                { "id": "b2", "name": "   ", "icon": 7 },
                { "id": "c3" },
                { "id": "z9", "name": "x".repeat(50), "source": "zen:p#{work}" }
            ],
            "active": "missing"
        }));
        let names: Vec<(&str, &str, &str)> = decoded.list.iter().map(|e| (e.id.as_str(), e.name.as_str(), e.icon.as_str())).collect();
        assert_eq!(names[0], ("default", "Default", ""), "Default comes first when the list lacks it");
        assert_eq!(names[1], ("a1", "Research", "📚🧠🎯🌱"));
        assert_eq!(names[2], ("b2", "Workspace", ""));
        assert_eq!(decoded.list[3].name.len(), 40);
        assert_eq!(decoded.list[3].source.as_deref(), Some("zen:p#{work}"));
        assert_eq!(decoded.list.len(), 4);
        assert_eq!(decoded.active, "default", "an unknown active falls back to the first");
        let again = Workspaces::decode(&decoded.encode());
        assert_eq!(again, decoded, "encode and decode round-trip");
    }

    #[test]
    fn keeps_default_where_it_was_and_at_most_thirty() {
        let mut items: Vec<Value> = (0..40).map(|i| json!({ "id": format!("w{i}"), "name": format!("W{i}") })).collect();
        items.insert(3, json!({ "id": "default", "name": "Home" }));
        let decoded = Workspaces::decode(&json!({ "list": items, "active": "w1" }));
        assert_eq!(decoded.list.len(), MAX);
        assert_eq!(decoded.list[3].id, "default");
        assert_eq!(decoded.list[3].name, "Home", "Default can be renamed");
        assert_eq!(decoded.active, "w1");
    }

    #[test]
    fn creates_switches_cycles_and_moves() {
        let mut spaces = Workspaces::default();
        assert_eq!(spaces.create("r", " Research ", " 📚 ", None).as_deref(), Some("r"));
        assert_eq!(spaces.active, "r", "a new workspace becomes active");
        spaces.create("w", "", "", None);
        assert_eq!(spaces.get("w").unwrap().name, "Workspace");
        assert!(spaces.create("w", "Again", "", None).is_none(), "ids are unique");
        assert_eq!(spaces.cycled(1).id, "default", "next wraps around");
        assert_eq!(spaces.cycled(-1).id, "r");
        assert!(spaces.switch_to("default"));
        assert!(!spaces.switch_to("default"), "already active");
        assert!(!spaces.switch_to("nope"));
        assert!(spaces.shift("w", -1));
        assert_eq!(spaces.list.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["default", "w", "r"]);
        assert!(!spaces.shift("default", -1), "nothing above the first");
        assert!(!spaces.shift("r", 1), "nothing below the last");
    }

    #[test]
    fn updates_and_removes() {
        let mut spaces = Workspaces::default();
        spaces.create("a", "A", "🅰️", None);
        spaces.create("b", "B", "", None);
        assert!(!spaces.update("a", Some("  "), None), "an empty name keeps the old one");
        assert!(spaces.update("a", Some("Alpha"), Some("")));
        assert_eq!(spaces.get("a").unwrap().mark(), "A", "no emoji: the initial");
        assert!(spaces.update("b", None, Some("💼")));
        assert_eq!(spaces.get("b").unwrap().mark(), "💼");
        assert!(!spaces.remove("default"), "Default can't be deleted");
        assert_eq!(spaces.active, "b");
        assert!(spaces.remove("b"));
        assert_eq!(spaces.active, "a", "the one before it becomes active");
        assert!(spaces.remove("a"));
        assert_eq!(spaces.active, "default");
        assert!(!spaces.remove("a"));
    }

    #[test]
    fn marks_and_limits() {
        let entry = |name: &str, icon: &str| WorkspaceEntry { id: "x".into(), name: name.into(), icon: icon.into(), source: None };
        assert_eq!(entry("  éclair", "").mark(), "É");
        assert_eq!(entry("", "").mark(), "·");
        assert_eq!(clean_name(&"😀".repeat(30)).chars().count(), 20, "40 UTF-16 units: 20 emoji, none split");
        let mut spaces = Workspaces::default();
        for i in 1..MAX {
            assert!(spaces.create(&format!("w{i}"), "W", "", None).is_some());
        }
        assert!(!spaces.can_create());
        assert!(spaces.create("one-more", "W", "", None).is_none(), "the list holds 30");
    }

    #[test]
    fn finds_imported_workspaces_by_source() {
        let mut spaces = Workspaces::default();
        spaces.create("z", "Work", "💼", Some("zen:p#{work}".into()));
        assert_eq!(spaces.by_source("zen:p#{work}").map(|e| e.id.as_str()), Some("z"));
        assert!(spaces.by_source("zen:p#{home}").is_none());
    }
}
