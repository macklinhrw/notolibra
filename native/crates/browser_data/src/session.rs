//! Another browser's open tabs, as imported: its windows' tabs grouped by
//! Zen's workspaces ("spaces"), with essentials, pinned tabs and folders.
//! The store keeps the latest import of each source, so the tabs can be
//! opened again later; opening them is the app's (it maps each space to a
//! tab group, `docs/browser-data.md`).

use crate::store::{Entity, Result, Store, StoreError, new_guid, now_ms, record_change};
use rusqlite::{OptionalExtension as _, params};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportedSession {
    /// The source profile's key (`SourceProfile::key`).
    pub source: String,
    /// "Zen — Default (release)".
    pub label: String,
    /// When the browser last saved the session (ms; 0 if unknown).
    pub collected: i64,
    /// Zen's essentials: shared by every space, shown first.
    pub essentials: Vec<SessionTab>,
    /// Spaces in the browser's order. Browsers without spaces get one per window.
    pub spaces: Vec<SessionSpace>,
    /// The space that was showing.
    pub active_space: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionSpace {
    pub id: String,
    pub name: String,
    /// An emoji or icon name, as Zen keeps it.
    pub icon: Option<String>,
    /// Pinned tabs first, then the others, each in the browser's order.
    pub tabs: Vec<SessionTab>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionTab {
    pub url: String,
    pub title: String,
    pub pinned: bool,
    /// A Zen folder or Firefox tab group holding it.
    pub folder: Option<String>,
    /// The tab that was selected in its window.
    pub selected: bool,
    /// When the tab was last looked at (ms; 0 if unknown).
    pub last_accessed: i64,
}

impl ImportedSession {
    pub fn tab_count(&self) -> usize {
        self.essentials.len() + self.spaces.iter().map(|s| s.tabs.len()).sum::<usize>()
    }
}

impl Store {
    /// Saves a source's session, replacing that source's last one.
    pub fn save_session(&self, session: &ImportedSession) -> Result<bool> {
        let json = serde_json::to_string(session).map_err(|e| StoreError::Invalid(e.to_string()))?;
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        let existing: Option<(String, String)> = transaction
            .query_row("SELECT guid, json FROM sessions WHERE source = ?1", [&session.source], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        let changed = existing.as_ref().is_none_or(|(_, old)| *old != json);
        let guid = existing.map(|(guid, _)| guid).unwrap_or_else(new_guid);
        if changed {
            transaction.execute(
                "INSERT INTO sessions (guid, source, imported, json) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(source) DO UPDATE SET imported = excluded.imported, json = excluded.json",
                params![guid, session.source, now_ms(), json],
            )?;
            record_change(&transaction, Entity::Session, &guid, false)?;
        }
        transaction.commit()?;
        drop(connection);
        if changed {
            self.bump();
        }
        Ok(changed)
    }

    /// A source's last imported session.
    pub fn session(&self, source: &str) -> Result<Option<ImportedSession>> {
        let json: Option<String> =
            self.lock().query_row("SELECT json FROM sessions WHERE source = ?1", [source], |row| row.get(0)).optional()?;
        Ok(json.and_then(|json| serde_json::from_str(&json).ok()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_one_session_per_source() {
        let store = Store::in_memory().unwrap();
        let mut session = ImportedSession { source: "zen:a".into(), label: "Zen".into(), ..Default::default() };
        session.spaces.push(SessionSpace {
            id: "1".into(),
            name: "Work".into(),
            icon: Some("💼".into()),
            tabs: vec![SessionTab { url: "https://a.com/".into(), ..Default::default() }],
        });
        assert!(store.save_session(&session).unwrap());
        assert!(!store.save_session(&session).unwrap(), "unchanged: nothing written");
        session.spaces[0].tabs.clear();
        assert!(store.save_session(&session).unwrap());
        assert_eq!(store.session("zen:a").unwrap().unwrap(), session);
        assert_eq!(store.lock().query_row("SELECT count(*) FROM sessions", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }
}
