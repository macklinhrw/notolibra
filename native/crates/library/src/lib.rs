//! The Library applet (an Eagle-like asset manager) without gpui: everything
//! of the Electron app's `src/library/` that isn't drawing, and the main
//! process's `electron/library-files.ts` and `electron/eagle-import.ts`
//! (docs/library.md). The app's views call into it and do the drawing, the
//! thumbnails and the file dialogs.
//!
//! - [`model`]: items, folders, smart folders, tag groups and their parsing
//!   (`model.ts`).
//! - [`format`]: the library note, read and written byte for byte as the
//!   Electron app does (`format.ts`).
//! - [`query`]: scopes, search, colour matching, smart-folder rules, filters,
//!   sorting and counts (`query.ts`).
//! - [`layout`]: the grid's justified, waterfall, grid and list layouts, and
//!   geometric neighbours (`layout.ts`); [`grid`]: rubber bands, scrolling a
//!   card into view, the grid's keys (`LibraryView.tsx`).
//! - [`palette`]: dominant colours (`palette.ts`).
//! - [`controller`]: the open library with its view, edits and undo
//!   (`controller.ts`); [`adding`]: new items, duplicates and merging an
//!   import (`LibraryView.tsx`); [`sidebar`]: the sidebar's trees, labels and
//!   filter box.
//! - [`viewer`]: the detail view's smart zoom, wheel steps, presets, panning,
//!   stepping and per-item memory (`Viewer.tsx`).
//! - [`files`]: copying files into the library, free names, header sizes
//!   (`library-files.ts`); [`eagle`]: importing an Eagle library
//!   (`eagle-import.ts`).
//!
//! Times are milliseconds since the epoch and are passed in; randomness comes
//! from the caller or [`model::random_unit`].

pub mod adding;
pub mod controller;
pub mod eagle;
pub mod files;
pub mod format;
pub mod fractional;
pub mod grid;
pub mod js;
pub mod layout;
pub mod merge;
pub mod model;
pub mod palette;
pub mod query;
pub mod sidebar;
pub mod viewer;

pub use controller::{LibraryController, ViewPatch, ViewState};
pub use format::{LibraryFormatError, ParsedLibrary, is_library, parse_library, serialize_library};
pub use model::{LibraryData, LibraryFolder, LibraryItem};
