//! Saved reading positions: `src/epub/position.ts` (`readPosition`'s
//! sanitizing and `savePosition`'s record), with a small file store in
//! place of local storage. Entries are keyed by `JSON.stringify([root,
//! path])`, the Electron key's suffix (`second-brain:epub:<key>`).

use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// `ReadingPosition`: what the reader saves.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadingPosition {
    pub cfi: String,
    pub fraction: f64,
    pub chapter: String,
}

/// `SavedPosition`: a position and when it was last read (ms since the
/// epoch; 0 for positions saved before 0.2.174), for the library's Recent order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavedPosition {
    pub cfi: String,
    pub fraction: f64,
    pub chapter: String,
    pub updated: f64,
}

impl SavedPosition {
    /// `readPosition`'s checks: a `cfi` string starting `epubcfi(` and a
    /// finite `fraction` (clamped to 0–1); `chapter` and `updated` default.
    pub fn parse(value: &Value) -> Option<SavedPosition> {
        let map = value.as_object()?;
        let cfi = map.get("cfi")?.as_str().filter(|cfi| cfi.starts_with("epubcfi("))?;
        let fraction = map.get("fraction")?.as_f64().filter(|f| f.is_finite())?;
        Some(SavedPosition {
            cfi: cfi.to_owned(),
            fraction: fraction.clamp(0.0, 1.0),
            chapter: map.get("chapter").and_then(Value::as_str).unwrap_or("").to_owned(),
            updated: map.get("updated").and_then(Value::as_f64).filter(|u| u.is_finite()).unwrap_or(0.0),
        })
    }

    /// The stored record, `{ ...position, updated }`.
    pub fn to_json(&self) -> Value {
        json!({ "cfi": self.cfi, "fraction": self.fraction, "chapter": self.chapter, "updated": self.updated })
    }
}

/// The store key for a book: `JSON.stringify([root, path])`.
pub fn position_key(root: &str, path: &str) -> String {
    serde_json::to_string(&[root, path]).unwrap_or_default()
}

/// Saved positions in one JSON file, written atomically.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PositionStore {
    file: PathBuf,
    entries: Map<String, Value>,
}

impl PositionStore {
    /// Reads `file`; a missing or corrupt file is an empty store (a corrupt
    /// position must not stop a book opening).
    pub fn load(file: &Path) -> PositionStore {
        let entries = std::fs::read(file)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|value| value.as_object().cloned())
            .unwrap_or_default();
        PositionStore { file: file.to_owned(), entries }
    }

    /// `readPosition(root, path)`.
    pub fn get(&self, root: &str, path: &str) -> Option<SavedPosition> {
        SavedPosition::parse(self.entries.get(&position_key(root, path))?)
    }

    /// `savePosition(root, path, value)` with `updated: now_ms`; call
    /// [`PositionStore::save`] to write.
    pub fn set(&mut self, root: &str, path: &str, cfi: &str, fraction: f64, chapter: &str, now_ms: f64) {
        let saved = SavedPosition { cfi: cfi.to_owned(), fraction, chapter: chapter.to_owned(), updated: now_ms };
        self.entries.insert(position_key(root, path), saved.to_json());
    }

    /// [`PositionStore::set`] from a [`ReadingPosition`].
    pub fn set_position(&mut self, root: &str, path: &str, position: &ReadingPosition, now_ms: f64) {
        self.set(root, path, &position.cfi, position.fraction, &position.chapter, now_ms);
    }

    /// Writes the store: a temporary file beside it, then a rename.
    pub fn save(&self) -> Result<(), String> {
        if let Some(parent) = self.file.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let name = self.file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| "positions.json".into());
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let temporary = self.file.with_file_name(format!(".{name}.{}-{stamp}.tmp", std::process::id()));
        let text = serde_json::to_string(&Value::Object(self.entries.clone())).map_err(|error| error.to_string())?;
        let written = std::fs::write(&temporary, text).and_then(|_| std::fs::rename(&temporary, &self.file));
        if let Err(error) = written {
            let _ = std::fs::remove_file(&temporary);
            return Err(error.to_string());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_like_read_position() {
        assert_eq!(
            SavedPosition::parse(&json!({ "cfi": "epubcfi(/6/2!/4)", "fraction": 1.5 })),
            Some(SavedPosition { cfi: "epubcfi(/6/2!/4)".into(), fraction: 1.0, chapter: String::new(), updated: 0.0 })
        );
        assert_eq!(SavedPosition::parse(&json!({ "cfi": "/6/2", "fraction": 0.5 })), None);
        assert_eq!(SavedPosition::parse(&json!({ "cfi": "epubcfi(/6/2)", "fraction": "0.5" })), None);
        assert_eq!(
            SavedPosition::parse(&json!({ "cfi": "epubcfi(/6/2)", "fraction": 0.25, "chapter": 3, "updated": 7 }))
                .map(|p| (p.chapter, p.updated)),
            Some((String::new(), 7.0))
        );
        assert_eq!(position_key("/vault", "Books/a \"b\".epub"), r#"["/vault","Books/a \"b\".epub"]"#);
    }

    #[test]
    fn stores_positions_atomically() {
        let dir = PathBuf::from(format!("/tmp/epub-position-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("nested/positions.json");
        let mut store = PositionStore::load(&file);
        assert_eq!(store.get("/vault", "a.epub"), None);
        store.set("/vault", "a.epub", "epubcfi(/6/4!/4/2/1:0)", 0.25, "One", 1000.0);
        store.save().unwrap();
        let reloaded = PositionStore::load(&file);
        assert_eq!(
            reloaded.get("/vault", "a.epub"),
            Some(SavedPosition { cfi: "epubcfi(/6/4!/4/2/1:0)".into(), fraction: 0.25, chapter: "One".into(), updated: 1000.0 })
        );
        assert_eq!(reloaded.get("/other", "a.epub"), None);
        assert_eq!(std::fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
        std::fs::write(&file, "not json").unwrap();
        assert_eq!(PositionStore::load(&file).get("/vault", "a.epub"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
