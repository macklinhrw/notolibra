//! Vault file operations for the native explorer, ported from the Electron
//! app. Nothing here depends on gpui; the explorer view (`notolibra-native`'s
//! `explorer` module) calls these on a background thread and draws the
//! results.
//!
//! | Module | Source |
//! | --- | --- |
//! | [`paths`] | `safePath`, `hidden` (`electron/vault-files.ts`), `selectionRoots`, `remapPath` (`src/shared/file-operations.ts`), `parentOf`, `ancestors` |
//! | [`listing`] | `entriesOf`, `sortedEntries`, `visibleEntries`, `sortOptions` (`src/explorer/model.ts`) over `scanVault`'s walk |
//! | [`ops`] | `FileOperations` (`electron/file-operations.ts`) |
//! | [`links`] | its link pass, over `note_model::rename` (`electron/rename-links.ts`) |
//! | [`creation`] | `createConfiguredNote`, `templatePreview` (`electron/note-creation.ts`), `readWorkspaceSettings` with `obsidianNoteSettings` |
//! | [`settings`] | the explorer's settings (`src/shared/settings.ts`), `patchSettingsDocument` for moved folders, `withNoteProperties` for new notes |

pub mod creation;
pub mod links;
pub mod listing;
pub mod ops;
pub mod paths;
pub mod settings;

pub use listing::{Entry, SortOrder, Tree};
pub use ops::{FileOperations, Kind, Outcome, Request};
