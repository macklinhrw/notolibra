//! A file's text as a CRDT (`src/text/replica.ts`'s `NoteReplica`,
//! docs/note-merging.md). Two replicas of the same document:
//!
//! - the disk replica, replica 0, holds what the file holds. A change on
//!   disk becomes ops made by this replica, named against the characters it
//!   already had;
//! - the draft replica is what people edit, with a random site id. Every
//!   edit made there is an op too.
//!
//! The draft has seen everything the disk replica has, plus its own unsaved
//! ops. So a disk change merges into the draft as ops from another replica,
//! the way two people's typing merges, and the unsaved edits stay where they
//! were typed. Saving hands the draft's ops to the disk replica.
//!
//! Collaborators later are more replicas exchanging the same ops
//! ([`FileText::receive`], and the ops in each [`Change`] a local edit
//! returns). Each needs a site id of its own, which is why sites are random.

use crate::buffer::{Change, Op, TextBuffer};
use crate::clock::Id;
use crate::diff::{DiffOptions, Edit, diff_text};
use crate::mirror::apply_patches;
use crate::records::{RecordFormat, Structured, merge_structured};
use std::collections::BTreeMap;

/// The disk's replica id.
pub const DISK_REPLICA: u64 = 0;

/// A replica id for an editing session: random (48 bits), so independent
/// sessions, and later people, never collide.
pub fn new_site() -> u64 {
    use std::hash::{BuildHasher as _, Hasher as _};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    if let Ok(now) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        hasher.write_u128(now.as_nanos());
    }
    1 + hasher.finish() % ((1 << 48) - 2)
}

/// Past this many fragments with nothing unsaved, a save starts the
/// replicas afresh from the text, dropping tombstones (only while nothing
/// outside holds a replica, as now).
const COMPACT_FRAGMENTS: usize = 20_000;

#[derive(Clone, Debug)]
pub struct FileText {
    site: u64,
    disk: TextBuffer,
    doc: TextBuffer,
    /// Ops the draft has that the disk replica hasn't: unsaved edits (and,
    /// later, collaborators' ones), in order.
    unsaved: Vec<Op>,
    /// The draft's text and the disk's, kept so reading them costs nothing.
    text: String,
    disk_text: String,
    /// The ops each editor undo step made ([`Self::edit_step`]), by the
    /// step's number, so undoing it flips them ([`Self::undo_steps`]).
    steps: BTreeMap<u64, Vec<Id>>,
}

/// Steps remembered at most; older ones undo by making new ops.
const STEPS_KEPT: usize = 20_000;

/// What [`FileText::ingest_structured`] did.
#[derive(Clone, Debug, Default)]
pub struct Ingested {
    /// The draft's change.
    pub change: Change,
    /// The disk's text, when it couldn't be read and so didn't merge: the
    /// caller keeps it recoverable.
    pub set_aside: Option<String>,
}

impl FileText {
    /// The file holds `text`, and the draft starts as it.
    pub fn new(site: u64, text: &str) -> FileText {
        let disk = disk_replica(text);
        FileText {
            site,
            doc: disk.fork(site),
            disk,
            unsaved: Vec::new(),
            text: text.to_owned(),
            disk_text: text.to_owned(),
            steps: BTreeMap::new(),
        }
    }

    pub fn site(&self) -> u64 {
        self.site
    }

    /// The draft's text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// What the disk replica holds: the file as last read or written.
    pub fn disk_text(&self) -> &str {
        &self.disk_text
    }

    /// Whether the draft has ops the disk hasn't (it may still read the same).
    pub fn has_unsaved(&self) -> bool {
        !self.unsaved.is_empty()
    }

    /// Whether the draft's text differs from the disk's.
    pub fn dirty(&self) -> bool {
        self.text != self.disk_text
    }

    /// The draft's replica, for anchors or authorship.
    pub fn buffer(&self) -> &TextBuffer {
        &self.doc
    }

    /// A local edit given exactly, as byte offsets in the current text
    /// (an editor's change set). Returns the ops to send and the patches.
    pub fn edit(&mut self, edits: &[Edit]) -> Change {
        let change = self.doc.edit(edits);
        apply_patches(&mut self.text, &change.patches);
        self.unsaved.extend(change.ops.iter().cloned());
        change
    }

    /// A local edit that came as a new text (an editor that only gives its
    /// result): diffed character by character against the current one.
    pub fn edit_text(&mut self, after: &str) -> Change {
        let edits = diff_text(&self.text, after, DiffOptions::default());
        if edits.is_empty() {
            return Change::default();
        }
        self.edit(&edits)
    }

    /// A local edit an editor's undo history recorded as `step` (a number
    /// unique to that edit): its ops are remembered, so undoing the step
    /// flips them ([`Self::undo_steps`]) instead of making new ones.
    pub fn edit_step(&mut self, edits: &[Edit], step: u64) -> Change {
        let change = self.edit(edits);
        let ids: Vec<Id> = change.ops.iter().map(Op::id).collect();
        if !ids.is_empty() {
            self.steps.entry(step).or_default().extend(ids);
            while self.steps.len() > STEPS_KEPT {
                self.steps.pop_first();
            }
        }
        change
    }

    /// An editor undoes (`undo`) or redoes its steps: their ops are undone
    /// or done again through the CRDT's undo (Tessera's `History`), so the
    /// characters keep their identity and other replicas' edits stay. `None`
    /// when a step isn't known here (never recorded, forgotten, or the
    /// replicas started afresh): the editor then makes its edits as new ops.
    pub fn undo_steps(&mut self, steps: &[u64], undo: bool) -> Option<Change> {
        let mut ids = Vec::new();
        for step in steps {
            ids.extend(self.steps.get(step)?.iter().copied());
        }
        if steps.is_empty() || !ids.iter().all(|id| self.doc.knows(*id)) {
            return None;
        }
        let change = self.doc.set_undone(&ids, undo);
        apply_patches(&mut self.text, &change.patches);
        self.unsaved.extend(change.ops.iter().cloned());
        Some(change)
    }

    /// Ops from another editing replica (a collaborator). They join the unsaved edits.
    pub fn receive(&mut self, ops: &[Op]) -> Change {
        let change = self.doc.apply(ops);
        apply_patches(&mut self.text, &change.patches);
        self.unsaved.extend(change.ops.iter().cloned());
        change
    }

    /// Where saving starts: everything up to here is in the text being written.
    pub fn mark(&self) -> usize {
        self.unsaved.len()
    }

    /// The draft's text as of `mark` is now on disk. The disk replica takes
    /// those ops, so it names the saved characters as the draft does.
    /// `written` is what was written: if the replicas disagree with it, they
    /// start over from it.
    pub fn saved(&mut self, mark: usize, written: &str) {
        let ops: Vec<Op> = self.unsaved.drain(..mark.min(self.unsaved.len())).collect();
        let change = self.disk.apply(&ops);
        apply_patches(&mut self.disk_text, &change.patches);
        if self.disk_text != written {
            let draft = self.text.clone();
            self.restart(written, &draft);
        } else if self.unsaved.is_empty() && self.doc.fragment_count() > COMPACT_FRAGMENTS {
            self.restart(written, written);
        }
    }

    /// The file now holds `disk`. Its changes merge with the unsaved edits,
    /// as another person's typing would: always, wherever they are. Where
    /// both changed the same words, both sides' text is kept, in the order
    /// every replica agrees on (docs/note-merging.md). Returns the draft's
    /// change (empty when the disk replica already had this text).
    pub fn ingest(&mut self, disk: &str) -> Change {
        if self.disk_text == disk {
            return Change::default();
        }
        self.settle();
        // Word by word, so a replaced word is one change rather than a few
        // letters that happen to line up.
        let edits = diff_text(&self.disk_text, disk, DiffOptions { words: true, ..DiffOptions::default() });
        let made = self.disk.edit(&edits);
        apply_patches(&mut self.disk_text, &made.patches);
        debug_assert_eq!(self.disk_text, disk);
        let change = self.doc.apply(&made.ops);
        apply_patches(&mut self.text, &change.patches);
        change
    }

    /// [`Self::ingest`] for a structured note (a drawing, artboard or
    /// library): where the draft and the disk both changed, they merge by
    /// record ([`crate::records`]) rather than as text, and the draft
    /// becomes that merge. A draft the format can't read (being edited as
    /// text) merges as text. A disk text it can't read doesn't merge at all
    /// (a text merge that happens to read could still have lost records):
    /// the draft stays as it was, and the disk's text is returned to be kept
    /// recoverable.
    pub fn ingest_structured(&mut self, disk: &str, format: &dyn RecordFormat) -> Ingested {
        if self.disk_text == disk {
            return Ingested::default();
        }
        let (base, ours) = (self.disk_text.clone(), self.text.clone());
        let mut change = self.ingest(disk);
        if ours == base {
            return Ingested { change, set_aside: None };
        }
        let mut set_aside = None;
        let target = match merge_structured(format, &base, &ours, disk) {
            Structured::Merged(merged) => Some(merged),
            Structured::OursUnreadable => None,
            Structured::TheirsUnreadable => {
                set_aside = Some(disk.to_owned());
                Some(ours)
            }
        };
        if let Some(target) = target.filter(|target| *target != self.text) {
            let more = self.edit_text(&target);
            change.ops.extend(more.ops);
            change.patches.extend(more.patches);
        }
        Ingested { change, set_aside }
    }

    /// Unsaved ops that leave the draft reading exactly as the disk (typing
    /// undone, a line moved and moved back) go to the disk replica, so both
    /// name the visible characters the same way. Otherwise a disk change,
    /// named against the disk's characters, would land beside their
    /// tombstones instead of the text the draft shows (October 30, 2026: an
    /// edit after `import os` landed after the next blank line).
    fn settle(&mut self) {
        if self.unsaved.is_empty() || self.text != self.disk_text {
            return;
        }
        let ops = std::mem::take(&mut self.unsaved);
        let change = self.disk.apply(&ops);
        apply_patches(&mut self.disk_text, &change.patches);
        if self.disk_text != self.text {
            let text = self.text.clone();
            self.restart(&text, &text);
        }
    }

    /// Sets both texts outright: the file holds `disk`, the draft holds
    /// `draft`. For changes made outside the merge (a reload, a rename's
    /// link rewrites). The disk's change merges, then the draft is edited to
    /// match. Returns the draft's patches, in order.
    pub fn force(&mut self, disk: &str, draft: &str) -> Vec<crate::Patch> {
        let mut patches = self.ingest(disk).patches;
        if self.text != draft {
            patches.extend(self.edit_text(draft).patches);
        }
        // Edits that end up matching the disk aren't unsaved any more.
        if draft == disk {
            let ops = std::mem::take(&mut self.unsaved);
            let change = self.disk.apply(&ops);
            apply_patches(&mut self.disk_text, &change.patches);
            if self.disk_text != disk {
                self.restart(disk, draft);
            }
        }
        patches
    }

    /// Begins again from plain text, dropping the CRDT history (tombstones
    /// included). Only while nobody else holds a replica.
    pub fn restart(&mut self, disk: &str, draft: &str) {
        self.disk = disk_replica(disk);
        self.doc = self.disk.fork(self.site);
        self.unsaved.clear();
        // New replicas name characters afresh: old steps no longer apply.
        self.steps.clear();
        self.text = disk.to_owned();
        self.disk_text = disk.to_owned();
        if draft != disk {
            self.edit_text(draft);
        }
    }
}

/// The file's text is always typed by the disk replica as its first op, so
/// every replica started from the same text names its characters the same way.
fn disk_replica(text: &str) -> TextBuffer {
    let mut disk = TextBuffer::new(DISK_REPLICA);
    if !text.is_empty() {
        disk.edit(&[Edit { start: 0, end: 0, text: text.to_owned() }]);
    }
    disk
}

/// A three-way merge by the same rule: `ours` and `theirs` both started
/// from `base`; the result keeps both sides' changes (where they overlap,
/// both sides' text). For writers that read a file, changed it and write it
/// back while something else changed it meanwhile.
pub fn merge3(base: &str, ours: &str, theirs: &str) -> String {
    if ours == base || ours == theirs {
        return theirs.to_owned();
    }
    if theirs == base {
        return ours.to_owned();
    }
    let mut file = FileText::new(1, base);
    file.edit_text(ours);
    file.ingest(theirs);
    file.text
}

/// [`merge3`] for a structured note: by record when all three read
/// ([`crate::records`]), else as text.
pub fn merge3_structured(format: &dyn RecordFormat, base: &str, ours: &str, theirs: &str) -> String {
    if ours == base || ours == theirs {
        return theirs.to_owned();
    }
    if theirs == base {
        return ours.to_owned();
    }
    match merge_structured(format, base, ours, theirs) {
        Structured::Merged(merged) => merged,
        _ => merge3(base, ours, theirs),
    }
}
