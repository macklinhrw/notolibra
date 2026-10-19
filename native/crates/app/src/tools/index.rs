//! The vault index the tool panes query: the shared per-vault index
//! (`crate::index`, `vault_index::VaultIndex`), which holds the search
//! index (names and blocks), the activity index (dates, tags, reference
//! targets and their history, kept in the index's cache) and the note list
//! the Calendar indexes. Until October 18, 2026 the tools kept an index of
//! their own, refreshed every two seconds while a tool pane was open.

pub use crate::index::IndexService;
