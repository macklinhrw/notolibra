//! The EPUB reader's layout engine, on Blitz (DioxusLabs' HTML and CSS
//! engine: Stylo for CSS, Taffy for layout, Parley for text) and vello_cpu.
//!
//! - [`chapter`]: a section as a Blitz document, styled as the Electron
//!   reader styles it, laid out in one column and cut into pages.
//! - [`book`]: an open book in spreads: pictures, positions (EPUB CFIs),
//!   navigation, highlight rectangles.
//! - [`worker`]: the book's thread and its command/event protocol.
//! - [`paint`]: pages rastered by vello_cpu on two threads.
//! - [`net`]: the only way a document loads anything (the book's files).
//! - [`plain`]: a section as plain text, for the chat's reader tools.
//! - [`snippet`]: an HTML fragment or SVG drawn once (notebook outputs).
//! - [`speech`]: a section as sentences with CFIs, for reading aloud.
//! - [`sanitize`], [`bionic`], [`text_map`], [`dom`], [`geometry`].
//!
//! No gpui here: the reader pane (`crates/app/src/epub`) shows the pictures
//! and draws highlights and selection under them.

pub mod bionic;
pub mod book;
pub mod chapter;
pub mod css;
pub mod dom;
pub mod fixture;
pub mod geometry;
pub mod hyphenate;
pub mod net;
pub mod paint;
pub mod plain;
pub mod sanitize;
pub mod snippet;
pub mod speech;
pub mod text;
pub mod text_map;
pub mod worker;

pub use book::{Book, Place, SpreadInfo, Target};
pub use chapter::Layout;
pub use worker::{Command, Event, Pointer, Spread, Worker};

use epub::archive::Archive;
use epub::package::Package;
use net::BookFiles;
use std::path::Path;
use std::sync::Arc;

impl BookFiles for Archive {
    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        Archive::read(self, path)
    }
}

/// Opens a book file: the bounded archive, its package document, and each
/// section's expanded size (for progress, as `getSize`).
pub fn open(path: &Path) -> Result<(Package, Arc<dyn BookFiles>, Vec<u64>), String> {
    let archive = Archive::open_file(path)?;
    open_archive(archive)
}

pub fn open_archive(archive: Archive) -> Result<(Package, Arc<dyn BookFiles>, Vec<u64>), String> {
    let package = Package::parse(&mut |name: &str| archive.read(name))?;
    let sizes = package.sections.iter().map(|section| archive.entry_size(&section.href)).collect();
    Ok((package, Arc::new(archive), sizes))
}
