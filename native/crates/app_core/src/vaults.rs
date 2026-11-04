//! Which vault is open: the folder chosen with Open vault…, remembered in
//! the app's support folder and opened again at launch, as the Electron
//! app's `vault:open` and `vault:restore` do (`electron/vault-service.ts`
//! keeps `{ root, selected }` in its `workspace.json`).
//!
//! - **Remembered** in `<support>/vault.json` as `{ "version": 1, "root":
//!   <canonical path> }`, where `<support>` is
//!   `~/Library/Application Support/Notolibra Native Prototype/` (beside the
//!   `workspaces/` layouts and the `explorer/` state). Verification runs use
//!   their temporary profile, or `NOTOLIBRA_SUPPORT_DIR`, never the real one.
//! - **At launch** an explicit `NOTOLIBRA_VAULT` wins; otherwise the
//!   remembered vault opens. A remembered vault that is missing or
//!   unreadable opens the demo vault instead, with a message (the Electron
//!   app shows the error over its welcome screen; the native app has no
//!   vault-less state). The remembered path is kept, so the vault comes back
//!   once its drive does.
//! - **Generation.** Every switch advances [`generation`]. Work begun for a
//!   vault (a note pane's autosave and watch, the explorer's listing) records
//!   the generation it began in and drops its result once it changed, as the
//!   Electron renderer's `generation` counter does.
//!
//! The switch itself is `PaneWorkspace::open_vault` (`crate::workspace`).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

static GENERATION: AtomicU64 = AtomicU64::new(0);
static SUPPORT: OnceLock<PathBuf> = OnceLock::new();

/// The file in the support folder naming the last vault opened.
pub const REMEMBERED: &str = "vault.json";

/// The open vault's generation: advanced by every switch.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

/// Starts a new generation (a vault switch); returns it.
pub fn advance() -> u64 {
    GENERATION.fetch_add(1, Ordering::AcqRel) + 1
}

/// Sets where the last vault is remembered (once, at launch).
pub fn set_support_dir(dir: PathBuf) {
    let _ = SUPPORT.set(dir);
}

pub fn support_dir() -> Option<&'static Path> {
    SUPPORT.get().map(PathBuf::as_path)
}

/// Checks a folder chosen as a vault and returns its canonical path
/// (`fs.realpath`, as `Vault.open` resolves it): it must be a readable
/// folder, and its `.second-brain` folder, if any, not a symbolic link
/// (`settingsText` refuses one).
pub fn validate(path: &Path) -> Result<PathBuf, String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
    let root = path.canonicalize().map_err(|error| format!("Cannot open “{name}”: {}", reason(&error)))?;
    if !root.is_dir() {
        return Err(format!("Cannot open “{name}”: it is not a folder."));
    }
    std::fs::read_dir(&root).map_err(|error| format!("Cannot open “{name}”: {}", reason(&error)))?;
    let state = root.join(".second-brain");
    if std::fs::symlink_metadata(&state).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(format!("Cannot open “{name}”: {} cannot be a symbolic link.", state.display()));
    }
    Ok(root)
}

fn reason(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::NotFound => "the folder no longer exists. Check its location or connect its drive.".into(),
        std::io::ErrorKind::PermissionDenied => "the app isn’t allowed to read it. Check its permissions.".into(),
        _ => format!("{error}."),
    }
}

/// The vault remembered in `support`, if one was.
pub fn remembered_in(support: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(support.join(REMEMBERED)).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value.get("root")?.as_str().filter(|root| !root.is_empty()).map(PathBuf::from)
}

/// Remembers `root` in `support`: written beside and renamed into place, as
/// the Electron app persists its session.
pub fn remember_in(support: &Path, root: &Path) -> Result<(), String> {
    std::fs::create_dir_all(support).map_err(|error| format!("Cannot remember the vault: {error}"))?;
    let text = serde_json::json!({ "version": 1, "root": root.to_string_lossy() }).to_string();
    let file = support.join(REMEMBERED);
    let temporary = support.join(format!("{REMEMBERED}.tmp"));
    std::fs::write(&temporary, text).map_err(|error| format!("Cannot remember the vault: {error}"))?;
    std::fs::rename(&temporary, &file).map_err(|error| format!("Cannot remember the vault: {error}"))
}

/// Remembers `root` in the support folder set at launch.
pub fn remember(root: &Path) {
    let Some(support) = support_dir() else { return };
    if let Err(error) = remember_in(support, root) {
        log::warn!("vaults: {error}");
    }
}

/// The vault to open at launch when none is named: the remembered one,
/// else `fallback`. A remembered vault that can't be opened gives way to
/// `fallback` with the message to show.
pub fn at_launch(support: &Path, fallback: impl FnOnce() -> PathBuf) -> (PathBuf, Option<String>) {
    let Some(root) = remembered_in(support) else { return (fallback(), None) };
    match validate(&root) {
        Ok(root) => {
            log::info!("vaults: restored {}", root.display());
            (root, None)
        }
        Err(error) => {
            log::warn!("vaults: the last vault, {}, cannot be opened: {error}", root.display());
            (fallback(), Some(format!("{error} The demo vault is open instead.")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("notolibra-vaults-unit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn remembers_and_restores_a_vault() {
        let dir = scratch("restore");
        let (support, vault) = (dir.join("support"), dir.join("Notes"));
        std::fs::create_dir_all(&vault).unwrap();
        let fallback = dir.join("demo");
        assert_eq!(at_launch(&support, || fallback.clone()), (fallback.clone(), None));
        remember_in(&support, &validate(&vault).unwrap()).unwrap();
        assert_eq!(at_launch(&support, || fallback.clone()).0, vault.canonicalize().unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_vault_falls_back_with_a_message() {
        let dir = scratch("missing");
        let support = dir.join("support");
        remember_in(&support, &dir.join("Gone")).unwrap();
        let fallback = dir.join("demo");
        let (vault, message) = at_launch(&support, || fallback.clone());
        assert_eq!(vault, fallback);
        let message = message.unwrap();
        assert!(message.contains("no longer exists") && message.ends_with("The demo vault is open instead."), "{message}");
        // Kept, so the vault comes back with its drive.
        assert_eq!(remembered_in(&support), Some(dir.join("Gone")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuses_files_and_linked_settings_folders() {
        let dir = scratch("refuse");
        std::fs::write(dir.join("note.md"), "").unwrap();
        assert!(validate(&dir.join("note.md")).unwrap_err().contains("not a folder"));
        let vault = dir.join("Linked");
        std::fs::create_dir_all(&vault).unwrap();
        std::os::unix::fs::symlink(&dir, vault.join(".second-brain")).unwrap();
        assert!(validate(&vault).unwrap_err().contains("symbolic link"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unreadable_remembered_file_restores_nothing() {
        let dir = scratch("unreadable");
        std::fs::write(dir.join(REMEMBERED), "{ not json").unwrap();
        assert_eq!(remembered_in(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
