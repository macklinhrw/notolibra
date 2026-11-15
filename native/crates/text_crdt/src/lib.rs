//! The app's text CRDT, without gpui (docs/note-merging.md, Native app).
//!
//! Tessera's operation-based sequence CRDT (Tessera is the author's earlier
//! editor; it moved to the Electron app's `src/text`), ported to Rust. Every editable text
//! document in the native app is one: notes, code files and the views that
//! show them share a file's [`FileText`], a disk replica and a draft
//! replica, so a change on disk or from another writer merges with unsaved
//! edits instead of raising a conflict.
//!
//! - [`TextBuffer`]: one replica. Ops name characters (an insertion's id and
//!   an offset in it), never offsets in the document, so they mean the same
//!   on every replica and converge in any delivery order. Deleted text stays
//!   as tombstones; undo is a count per op ([`History`]).
//! - [`FileText`]: a file's disk and draft replicas, saving, merging disk
//!   changes, and the op exchange collaborators will use.
//! - [`diff`]: the word and character diffs that turn a new text into edits.
//! - [`merge3`]: the same rule for a writer holding a base text.
//! - [`records`]: structured notes (drawings, artboards, libraries) merge
//!   by record and field instead of as text.
//! - Editors undo through the CRDT ([`FileText::edit_step`],
//!   [`FileText::undo_steps`]): undoing flips their ops, as Tessera's
//!   `History` does, rather than making new ones.
//!
//! Offsets are UTF-8 bytes, as the native editors count them; the
//! TypeScript counted UTF-16 units. Ops from the Electron app are never
//! exchanged with this, so the two needn't agree.

pub mod buffer;
pub mod clock;
pub mod diff;
mod fragments;
pub mod history;
pub mod mirror;
pub mod records;
pub mod replica;

pub use buffer::{Anchor, Bias, BufferState, Change, CharId, CharRange, Op, Patch, TextBuffer};
pub use clock::Id;
pub use diff::{DiffOptions, Edit, apply_edits, diff_text};
pub use history::History;
pub use mirror::{apply_patches, map_offset};
pub use records::{Parts, Record, RecordFormat, Structured, merge_records, merge_structured};
pub use replica::{DISK_REPLICA, FileText, Ingested, merge3, merge3_structured, new_site};
