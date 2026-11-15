//! Importing from other browsers: the app's importers (`browser_data::import`;
//! the contract every importer follows is in that module's docs, and in
//! docs/browser-data.md).

use browser_data::import::Registry;
use browser_data::import::cookies::{Cookie, CookieStore, CookieWrite};
use browser_data::import::firefox::cookies::CookiesImporter;
use browser_data::import::firefox::local_storage::SiteStorageImporter;
use browser_data::import::site_storage::{LocalStorageStore, OriginStorage, StorageWrite};
use std::sync::Arc;

/// The app's importers. Add one with `registry.register(Arc::new(…))`,
/// constructed with its destination: cookies and site storage write the
/// engine's profile, passwords and autofill their own stores. Each runs on
/// the import's background thread (`browser_data::import`, rule 4).
pub fn registry() -> Registry {
    let mut registry = Registry::new();
    // Bookmarks, history and open tabs from Zen and other Firefox-family browsers.
    // Bookmarks become notes in the open vault's bookmarks folder.
    browser_data::import::firefox::register(&mut registry, &super::store(), super::notes::target());
    // Cookies and sites' local storage, into the engine's profile.
    registry.register(Arc::new(CookiesImporter::new(Arc::new(EngineProfile))));
    registry.register(Arc::new(SiteStorageImporter::new(Arc::new(EngineProfile))));
    registry
}

/// The engine's profile, as an import destination: each batch goes to the
/// main thread, and the import's thread waits for the engine to store it
/// (`engine_notolibra::import_cookies`, `import_local_storage`). Never
/// Chromium's files: the cookie database is encrypted with the profile's
/// key (mock or keychain), and both stores are open while the app runs.
struct EngineProfile;

impl CookieStore for EngineProfile {
    fn ready(&self) -> Result<(), String> {
        crate::engine_notolibra::import_ready()
    }

    fn write(&self, cookies: &[Cookie]) -> Result<CookieWrite, String> {
        crate::engine_notolibra::import_cookies(cookies)
    }
}

impl LocalStorageStore for EngineProfile {
    fn ready(&self) -> Result<(), String> {
        crate::engine_notolibra::import_ready()
    }

    fn write(&self, origins: &[OriginStorage], overwrite: bool) -> Result<StorageWrite, String> {
        crate::engine_notolibra::import_local_storage(origins, overwrite)
    }
}

/// Set once `import_at_launch`'s import has finished (for checks).
pub static LAUNCH_IMPORT_DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `NOTOLIBRA_IMPORT_ZEN`: a one-shot import of Zen's sign-in state at
/// launch, without the dialog. `1` imports cookies and site data; a list of
/// kind ids (`cookies,site-storage`) picks. The profile is Zen's default
/// (the one Zen opens), or the one whose name or folder contains
/// `NOTOLIBRA_IMPORT_ZEN_PROFILE`. Runs on a thread of its own once the
/// engine's profile is open, and logs one line per kind and its notes:
/// counts only. Importing again changes nothing, so leaving the variable set
/// is harmless. Verification runs never read a real profile: there it's
/// ignored unless `NOTOLIBRA_IMPORT_HOME` points discovery at a synthetic
/// one (`cookie_check`'s `launch` step).
pub fn import_at_launch(verification_run: bool) {
    use browser_data::import::{DataKind, Decline, ImportRequest};
    let Some(value) = std::env::var("NOTOLIBRA_IMPORT_ZEN").ok().filter(|v| !v.is_empty() && v != "0") else { return };
    if verification_run && std::env::var_os("NOTOLIBRA_IMPORT_HOME").is_none() {
        log::warn!("import from Zen: NOTOLIBRA_IMPORT_ZEN is ignored in verification runs");
        return;
    }
    let kinds: Vec<DataKind> = if matches!(value.as_str(), "1" | "all") {
        vec![DataKind::Cookies, DataKind::SiteStorage]
    } else {
        value
            .split(',')
            .filter_map(|id| DataKind::ALL.into_iter().find(|kind| kind.id() == id.trim()))
            .filter(|kind| matches!(kind, DataKind::Cookies | DataKind::SiteStorage))
            .collect()
    };
    if kinds.is_empty() {
        log::error!("import from Zen: NOTOLIBRA_IMPORT_ZEN={value} names nothing to import (cookies, site-storage)");
        return;
    }
    let wanted = std::env::var("NOTOLIBRA_IMPORT_ZEN_PROFILE").ok();
    let profiles: Vec<_> = browser_data::import::discover(&super::import_home()).into_iter().filter(|p| p.browser.id == "zen").collect();
    let profile = match &wanted {
        Some(wanted) => profiles.iter().find(|p| p.name.contains(wanted.as_str()) || p.path.to_string_lossy().contains(wanted.as_str())),
        None => profiles.iter().find(|p| p.default).or(profiles.first()),
    };
    let Some(profile) = profile.cloned() else {
        log::error!("import from Zen: no Zen profile found{}", wanted.map(|w| format!(" matching {w:?}")).unwrap_or_default());
        return;
    };
    let mut registry = Registry::new();
    registry.register(Arc::new(CookiesImporter::new(Arc::new(EngineProfile))));
    registry.register(Arc::new(SiteStorageImporter::new(Arc::new(EngineProfile))));
    let spawned = std::thread::Builder::new().name("zen-import".into()).spawn(move || {
        log::info!("import from Zen: {} ({})", profile.label(), kinds.iter().map(|k| k.id()).collect::<Vec<_>>().join(", "));
        let request = ImportRequest { profile, kinds };
        let report = registry.run(&request, &|_| {}, &std::sync::atomic::AtomicBool::new(false), &Decline);
        for line in report.summary() {
            log::info!("import from Zen: {line}");
        }
        for kind in &report.kinds {
            for note in kind.result.iter().flat_map(|outcome| outcome.notes.iter()) {
                log::info!("import from Zen:   {note}");
            }
        }
        log::info!("import from Zen: done");
        LAUNCH_IMPORT_DONE.store(true, std::sync::atomic::Ordering::Release);
    });
    if let Err(error) = spawned {
        log::error!("import from Zen: can’t start: {error}");
    }
}
