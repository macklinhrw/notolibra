//! Importing from other browsers: the app's importers (`browser_data::import`;
//! the contract every importer follows is in that module's docs, and in
//! docs/browser-data.md).

use browser_data::import::Registry;

/// The app's importers. Add one with `registry.register(Arc::new(…))`,
/// constructed with its destination: cookies and site storage write the
/// engine's profile, passwords and autofill their own stores. Each runs on
/// the import's background thread (`browser_data::import`, rule 4).
pub fn registry() -> Registry {
    let mut registry = Registry::new();
    // Bookmarks, history and open tabs from Zen and other Firefox-family browsers.
    // Bookmarks become notes in the open vault's bookmarks folder.
    browser_data::import::firefox::register(&mut registry, &super::store(), super::notes::target());
    registry
}
