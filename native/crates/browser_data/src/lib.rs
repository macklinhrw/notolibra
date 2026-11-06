//! The browser's own data, without gpui, so every platform's app shares it:
//! history, bookmarks, address-bar suggestions, and importing from other
//! browsers. See docs/browser-data.md for the design and its reasons.
//!
//! - [`store`]: the SQLite store, its schema versions and migrations, the
//!   change log future sync reads.
//! - [`history`]: places and visits, the history view's queries, deleting.
//! - [`bookmark_notes`]: bookmarks are notes in the vault: their format,
//!   writing them, and the index of the vault's bookmark notes.
//! - [`bookmarks`]: the store's derived copy of them (for ranking), import
//!   provenance, and the retired bookmark tree.
//! - [`frecency`], [`suggest`]: ranking, and address-bar suggestions.
//! - [`tracker`]: navigation events from the engine → visits.
//! - [`session`]: other browsers' open tabs, as imported.
//! - [`import`]: the import framework, the contract every importer follows
//!   (cookies, passwords and site storage included), profile discovery, and
//!   the Firefox-family readers.
//! - [`fixtures`]: synthetic Firefox-family profiles for tests and checks.

pub mod bookmark_notes;
pub mod bookmarks;
pub mod fixtures;
pub mod frecency;
pub mod history;
pub mod import;
pub mod session;
pub mod shared;
pub mod store;
pub mod suggest;
pub mod tracker;
pub mod url;

pub use history::{HistoryEntry, HistoryQuery, Transition, Visit};
pub use store::{Store, StoreError};

/// The SQLite binding this crate uses, for importers elsewhere to read
/// source copies with the same version (`ImportContext::sqlite`).
pub use rusqlite;
