//! The EPUB reader's pure parts (no gpui, no layout engine), ported from the
//! Electron app's `src/epub` (docs/epub-reader.md):
//!
//! - [`cfi`]: EPUB CFIs (`vendor/epubcfi.js`), generic over the caller's DOM;
//! - [`package`]: the package document (`vendor/epub.js`);
//! - [`archive`]: the bounded ZIP archive (`archive-limits.ts`, `archive.ts`)
//!   with font deobfuscation;
//! - [`progress`]: reading progress (`vendor/progress.js`);
//! - [`highlights`], [`book_note`], [`annotations`]: highlight and bookmark
//!   links and the book notes that store them;
//! - [`names`], [`bionic`], [`preferences`], [`position`], [`notes_folder`].
//!
//! The foliate-js ports (`cfi`, `package`, `progress`, the archive's
//! deobfuscation) are MIT, Copyright (c) 2022 John Factotum
//! (src/epub/vendor/LICENSE), revision 78914aef4466eb960965702401634c2cb348e9b1.

pub mod annotations;
pub mod archive;
pub mod bionic;
pub mod book_note;
pub mod cfi;
pub mod highlights;
pub mod names;
pub mod notes_folder;
pub mod package;
pub mod position;
pub mod preferences;
pub mod progress;

mod js;
mod unicode;
mod url;
