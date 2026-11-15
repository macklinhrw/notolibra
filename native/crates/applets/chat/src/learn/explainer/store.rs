//! What the reader changes on explainers, kept across runs: checklist ticks
//! and stopwatches, as `browser.js`'s `store` keeps them in a page's local
//! storage. They live with the app's state in its support folder
//! (`learn-explainers.json`), by vault, then the explainer's vault path, then
//! the key (`checklist:<id>`, `stop-watch:<id or place>`), never in the vault.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const FILE: &str = "learn-explainers.json";

fn file() -> Option<PathBuf> {
    crate::vaults::support_dir().map(|dir| dir.join(FILE))
}

fn read_all() -> Map<String, Value> {
    file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| match v {
            Value::Object(map) => Some(map),
            _ => None,
        })
        .unwrap_or_default()
}

/// Everything kept for one explainer.
pub fn load(vault: &Path, page: &str) -> Map<String, Value> {
    let all = read_all();
    match all.get(&vault.to_string_lossy().into_owned()).and_then(|v| v.get(page)) {
        Some(Value::Object(map)) => map.clone(),
        _ => Map::new(),
    }
}

/// Everything kept for every explainer in the vault, by its vault path.
pub fn load_vault(vault: &Path) -> Map<String, Value> {
    match read_all().get(&vault.to_string_lossy().into_owned()) {
        Some(Value::Object(map)) => map.clone(),
        _ => Map::new(),
    }
}

/// Keeps `value` under `key` for the explainer (`Value::Null` forgets it).
pub fn save(vault: &Path, page: &str, key: &str, value: Value) {
    let Some(file) = file() else { return };
    let mut all = read_all();
    let vault_key = vault.to_string_lossy().into_owned();
    let pages = all.entry(vault_key).or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(pages) = pages else { return };
    let entry = pages.entry(page.to_owned()).or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(entry) = entry else { return };
    if value.is_null() {
        entry.remove(key);
    } else {
        entry.insert(key.to_owned(), value);
    }
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let text = serde_json::to_string_pretty(&Value::Object(all)).unwrap_or_default();
    // Written whole, then moved into place.
    let temp = file.with_extension("json.tmp");
    if std::fs::write(&temp, text).is_ok() {
        let _ = std::fs::rename(&temp, &file);
    }
}

/// A stopwatch, as `browser.js` keeps it: when it was started (the epoch,
/// in milliseconds) if it runs, the time run before that, each lap's time,
/// and the total once stopped.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StopWatch {
    pub start: Option<f64>,
    pub acc: f64,
    pub laps: BTreeMap<String, f64>,
    pub end: Option<f64>,
}

/// Now, as `Date.now()`.
pub fn epoch_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |d| d.as_secs_f64() * 1000.)
}

impl StopWatch {
    pub fn elapsed(&self) -> f64 {
        self.acc + self.start.map_or(0., |s| (epoch_ms() - s).max(0.))
    }

    pub fn running(&self) -> bool {
        self.start.is_some()
    }

    pub fn start(&mut self) {
        if self.start.is_none() {
            self.start = Some(epoch_ms());
            self.end = None;
        }
    }

    pub fn lap(&mut self, name: &str) {
        if self.start.is_some() || self.acc > 0. {
            self.laps.insert(name.to_owned(), self.elapsed());
        }
    }

    pub fn stop(&mut self) {
        self.acc = self.elapsed();
        self.start = None;
        self.end = Some(self.acc);
    }

    pub fn reset(&mut self) {
        *self = StopWatch::default();
    }

    /// The laps line: each lap reached, then the total once stopped.
    pub fn laps_line(&self, names: &[String]) -> String {
        let mut parts: Vec<String> = names.iter().filter_map(|n| self.laps.get(n).map(|t| format!("{n}: {}", mmss(*t)))).collect();
        if let Some(end) = self.end {
            parts.push(format!("total: {}", mmss(end)));
        }
        parts.join(" · ")
    }
}

/// `mm:ss`, as the browser's clock shows it.
pub fn mmss(ms: f64) -> String {
    let s = (ms / 1000.).floor().max(0.) as u64;
    format!("{:02}:{:02}", s / 60, s % 60)
}
