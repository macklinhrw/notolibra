//! Linked and Unlinked mentions' queries, over the vault index
//! (`crate::index`). Until October 18, 2026 this module kept a reference
//! index of its own (every note's references and prose, scanned every
//! 1.5 s by each note pane's watch); the vault index now holds them, read
//! once per version of each note, and follows the disk with its watcher.

use note_model::mentions::{MentionGroup, NoteDates};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

pub use vault_index::catalog::title_of;

/// A note's incoming mentions and the sources' timestamps (for sorting).
#[derive(Clone, Debug, Default)]
pub struct Linked {
    pub groups: Arc<Vec<MentionGroup>>,
    pub dates: HashMap<String, NoteDates>,
}

/// `target`'s linked mentions.
pub fn linked(index: &vault_index::VaultIndex, target: &str) -> Linked {
    let (groups, dates) = index.linked(target);
    Linked { groups, dates }
}

/// `target`'s unlinked mentions: its title and aliases, as whole words in
/// other notes' prose.
pub fn unlinked(index: &vault_index::VaultIndex, target: &str) -> Vec<MentionGroup> {
    let names = index.names(target);
    index.unlinked(target, &names, &[])
}

/// Every visible file and folder below `root` (vault-relative, `/`), as
/// `scanVault` lists them (checks count files with it).
pub fn walk(root: &Path) -> (Vec<String>, Vec<String>) {
    let mut files = Vec::new();
    let mut folders = Vec::new();
    for entry in vault_index::catalog::walk(root, "") {
        if entry.folder {
            folders.push(entry.path);
        } else {
            files.push(entry.path);
        }
    }
    (files, folders)
}
