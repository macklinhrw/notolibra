//! Where each vault's pane layout is saved.
//!
//! The Electron app keeps it in its own storage (`localStorage`, key
//! `workspace:v1:<vault root>`), never in the vault. The native app writes
//! one file per vault under its application support folder,
//! `workspaces/<hash of the vault path>.json`, holding the same versioned
//! preference: `{ version: 1, vault, layout, sizingIntent, splitOrigins,
//! focusedNote, paneToggleTargets }`, where `layout` is Dockview's JSON as the Electron app
//! saves it. Verification runs use their temporary profile instead (or
//! `NOTOLIBRA_LAYOUT_DIR`), so a check never reads or replaces a real layout.
//!
//! **Workspaces** (`super::spaces`): the Electron app keeps the list in
//! `localStorage` (`workspaces:v1:<vault>`) and each workspace's layout under
//! its own key, Default keeping the vault's original one. The native app
//! does the same with files beside the layout: `<hash>.workspaces.json`
//! holds `{ version: 1, vault, list: [{ id, name, icon, source? }], active }`
//! and `<hash>.workspace-<id>.json` each other workspace's layout, in the
//! layout's format. Default's layout stays `<hash>.json`, so a layout saved
//! before workspaces is the Default workspace, unchanged, and an older build
//! reading the folder still finds it. Electron's storage is never read or
//! written: the two apps' workspaces are separate.

use pane_layout::layout::{Layout, decode_layout, encode_layout};
use pane_layout::toggle::{ToggleTarget, decode_toggle_target};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct LayoutStore {
    file: PathBuf,
    vault: PathBuf,
    /// The last text written, to skip unchanged saves.
    written: Option<String>,
}

/// What a saved preference holds besides the layout.
#[derive(Default)]
pub struct Saved {
    pub layout: Option<Layout>,
    pub intent: Option<Layout>,
    pub split_origins: HashMap<String, String>,
    pub focused_note: Option<String>,
    /// What the pane toggles show and hide (`paneToggleTargets`).
    pub toggles: super::toggles::ToggleTargets,
    /// A preference existed but couldn't be read.
    pub unreadable: bool,
}

impl LayoutStore {
    /// `dir` holds the layouts (one file per vault).
    pub fn new(dir: &Path, vault: &Path) -> Self {
        let (vault, name) = vault_key(vault);
        LayoutStore { file: dir.join(format!("{name}.json")), vault, written: None }
    }

    /// A workspace's layout: Default's is the vault's own file.
    pub fn for_workspace(dir: &Path, vault: &Path, workspace: &str) -> Self {
        if workspace == pane_layout::workspaces::DEFAULT_ID {
            return Self::new(dir, vault);
        }
        let (vault, name) = vault_key(vault);
        LayoutStore { file: dir.join(format!("{name}.workspace-{workspace}.json")), vault, written: None }
    }

    /// Deletes the saved layout (a deleted workspace's), after any pending
    /// write of it.
    pub fn remove(&mut self) {
        self.written = None;
        writer::remove(self.file.clone());
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    pub fn load(&mut self) -> Saved {
        let Ok(text) = std::fs::read_to_string(&self.file) else { return Saved::default() };
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            return Saved { unreadable: true, ..Saved::default() };
        };
        let layout = decode_layout(&value);
        // Sizing preferences use the same validated schema as the layout.
        let intent = value
            .get("sizingIntent")
            .and_then(|intent| decode_layout(&json!({ "version": 1, "layout": intent })));
        let split_origins = value
            .get("splitOrigins")
            .and_then(Value::as_object)
            .map(|origins| {
                origins
                    .iter()
                    .filter_map(|(id, origin)| Some((id.clone(), origin.as_str()?.to_owned())))
                    .filter(|(id, origin)| !origin.is_empty() && origin != id)
                    .collect()
            })
            .unwrap_or_default();
        let focused_note = value.get("focusedNote").and_then(Value::as_str).map(str::to_owned);
        // Missing means an older layout; an object, even empty, a choice.
        let toggles = match value.get("paneToggleTargets").or_else(|| value.get("sidebars")).and_then(Value::as_object) {
            Some(targets) => super::toggles::ToggleTargets {
                left: targets.get("left").and_then(decode_toggle_target),
                right: targets.get("right").and_then(decode_toggle_target),
                configured: true,
            },
            None => Default::default(),
        };
        self.written = Some(text);
        Saved { unreadable: layout.is_none(), layout, intent, split_origins, focused_note, toggles }
    }

    pub fn save(
        &mut self,
        layout: &Layout,
        intent: Option<&Layout>,
        split_origins: &HashMap<String, String>,
        focused_note: Option<&str>,
        toggles: Option<(Option<ToggleTarget>, Option<ToggleTarget>)>,
    ) {
        let mut value = encode_layout(layout);
        value["vault"] = Value::String(self.vault.to_string_lossy().into_owned());
        if let Some(intent) = intent {
            // The intent's descriptors are the layout's.
            let mut intent = intent.clone();
            intent.panels = layout.panels.clone();
            intent.floating = layout.floating.clone();
            intent.opacity = layout.opacity.clone();
            intent.minimized = layout.minimized.clone();
            intent.blur = layout.blur.clone();
            value["sizingIntent"] = intent.to_value();
        }
        value["splitOrigins"] = json!(split_origins);
        // Only once chosen: a missing key keeps the defaults.
        if let Some((left, right)) = &toggles {
            let mut targets = serde_json::Map::new();
            if let Some(left) = left {
                targets.insert("left".into(), left.to_value());
            }
            if let Some(right) = right {
                targets.insert("right".into(), right.to_value());
            }
            value["paneToggleTargets"] = Value::Object(targets);
        }
        if let Some(note) = focused_note {
            value["focusedNote"] = Value::String(note.to_owned());
        }
        let text = serde_json::to_string_pretty(&value).unwrap_or_default();
        if self.written.as_deref() == Some(text.as_str()) {
            return;
        }
        self.written = Some(text.clone());
        writer::write(self.file.clone(), text);
    }
}

/// The vault's canonical path and the hash naming its files.
fn vault_key(vault: &Path) -> (PathBuf, String) {
    let vault = vault.canonicalize().unwrap_or_else(|_| vault.to_owned());
    let hash = Sha256::digest(vault.to_string_lossy().as_bytes());
    let name: String = hash.iter().take(12).map(|b| format!("{b:02x}")).collect();
    (vault, name)
}

/// The vault's list of workspaces (`workspaces:v1:<vault>` in the Electron
/// app), beside its layouts.
pub struct WorkspaceListStore {
    file: PathBuf,
    vault: PathBuf,
    written: Option<String>,
}

impl WorkspaceListStore {
    pub fn new(dir: &Path, vault: &Path) -> Self {
        let (vault, name) = vault_key(vault);
        WorkspaceListStore { file: dir.join(format!("{name}.workspaces.json")), vault, written: None }
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    /// The saved list, or Default alone (none saved yet, or unreadable).
    pub fn load(&mut self) -> pane_layout::workspaces::Workspaces {
        let Ok(text) = std::fs::read_to_string(&self.file) else { return Default::default() };
        let value = serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
        self.written = Some(text);
        pane_layout::workspaces::Workspaces::decode(&value)
    }

    pub fn save(&mut self, workspaces: &pane_layout::workspaces::Workspaces) {
        let mut value = workspaces.encode();
        value["version"] = json!(1);
        value["vault"] = Value::String(self.vault.to_string_lossy().into_owned());
        let text = serde_json::to_string_pretty(&value).unwrap_or_default();
        if self.written.as_deref() == Some(text.as_str()) {
            return;
        }
        self.written = Some(text.clone());
        writer::write(self.file.clone(), text);
    }
}

/// Writes layouts off the UI thread, in order (a tab switch saves the
/// layout, and the disk shouldn't hold back the switch). Pending writes are
/// finished at quit ([`flush`]).
mod writer {
    use std::path::PathBuf;
    use std::sync::{Arc, Condvar, Mutex, OnceLock, mpsc};
    use std::time::Duration;

    struct Writer {
        sender: Mutex<mpsc::Sender<(PathBuf, Option<String>)>>,
        pending: Arc<(Mutex<usize>, Condvar)>,
    }

    fn writer() -> &'static Writer {
        static WRITER: OnceLock<Writer> = OnceLock::new();
        WRITER.get_or_init(|| {
            let (sender, receiver) = mpsc::channel::<(PathBuf, Option<String>)>();
            let pending: Arc<(Mutex<usize>, Condvar)> = Default::default();
            let done = pending.clone();
            let _ = std::thread::Builder::new().name("layout-writer".into()).spawn(move || {
                for (file, text) in receiver {
                    match text {
                        Some(text) => {
                            if let Some(dir) = file.parent() {
                                let _ = std::fs::create_dir_all(dir);
                            }
                            // Through a temporary file, so a crash never leaves half a layout.
                            let temporary = file.with_extension("json.tmp");
                            if let Err(error) = std::fs::write(&temporary, &text).and_then(|()| std::fs::rename(&temporary, &file)) {
                                log::warn!("workspace: cannot save the layout to {}: {error}", file.display());
                            }
                        }
                        // A deleted workspace's layout.
                        None => {
                            let _ = std::fs::remove_file(&file);
                        }
                    }
                    let (count, changed) = &*done;
                    *count.lock().unwrap() -= 1;
                    changed.notify_all();
                }
            });
            Writer { sender: Mutex::new(sender), pending }
        })
    }

    pub fn write(file: PathBuf, text: String) {
        send(file, Some(text));
    }

    pub fn remove(file: PathBuf) {
        send(file, None);
    }

    fn send(file: PathBuf, text: Option<String>) {
        let writer = writer();
        *writer.pending.0.lock().unwrap() += 1;
        if writer.sender.lock().unwrap().send((file, text)).is_err() {
            *writer.pending.0.lock().unwrap() -= 1;
        }
    }

    /// Waits (up to two seconds) for the layouts sent so far to be written.
    pub fn flush() {
        let writer = writer();
        let (count, changed) = &*writer.pending;
        let guard = count.lock().unwrap();
        let _ = changed.wait_timeout_while(guard, Duration::from_secs(2), |pending| *pending > 0);
    }
}

pub use writer::flush;
