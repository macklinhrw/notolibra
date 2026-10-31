//! One replica of a text document (`src/text/buffer.ts`): a sequence CRDT
//! in the style of Zed's.
//!
//! Every participant (an editor, the disk, an agent, later a collaborator)
//! owns a replica. Each edits locally, sends its ops, and applies everyone
//! else's; the replicas converge to the same text in whatever order
//! concurrent ops arrive (ops from one replica arrive in the order it made
//! them, and after the ops it had seen, as a relay delivers them).

use crate::clock::Id;
use crate::diff::Edit;
use crate::fragments::{FragId, Fragment, FragmentList};
use std::collections::{HashMap, HashSet};

/// One character: the insertion that typed it, and its byte offset in that
/// insertion's text (its last byte, for a character [`Op::Insert`] names
/// as `after`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CharId {
    pub op: Id,
    pub offset: usize,
}

/// Part of one insertion's text: byte offsets `start <= i < end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CharRange {
    pub op: Id,
    pub start: usize,
    pub end: usize,
}

/// What replicas send each other. Positions are character ids, never
/// offsets, so they mean the same thing on every replica.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    /// Put `text` right after a character, or at the very start if `after` is `None`.
    Insert { id: Id, after: Option<CharId>, text: String },
    /// Hide some ranges of characters, leaving tombstones.
    Delete { id: Id, ranges: Vec<CharRange> },
    /// Raise the undo counts of some operations. Odd means undone.
    Undo { id: Id, counts: Vec<(Id, u32)> },
}

impl Op {
    pub fn id(&self) -> Id {
        match self {
            Op::Insert { id, .. } | Op::Delete { id, .. } | Op::Undo { id, .. } => *id,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bias {
    Left,
    Right,
}

/// A position that moves with the text around it. `Left` sticks to the
/// character before it (`None`: the start of the document); `Right` to the
/// character after it (`None`: the end).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anchor {
    pub char: Option<CharId>,
    pub bias: Bias,
}

/// Replace `start..end` with `text`. A change's patches apply one after
/// another, each in the text the ones before it left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub ops: Vec<Op>,
    pub patches: Vec<Patch>,
}

impl Change {
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }
}

/// A replica's full state, for starting a new replica of the same document
/// (a collaborator joining from the server's state).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BufferState {
    pub fragments: Vec<(Id, usize, String, Vec<Id>)>,
    pub deletions: Vec<(Id, Vec<CharRange>)>,
    pub undos: Vec<(Id, u32)>,
    pub seen: Vec<(u64, u64)>,
}

/// Longest fragment created, so finding a line inside one stays cheap.
const CHUNK: usize = 512;

#[derive(Clone, Debug)]
pub struct TextBuffer {
    replica: u64,
    /// Counts changes applied here.
    version: u64,
    clock: u64,
    fragments: FragmentList,
    /// Each insertion's fragments, sorted by start: finds a character from its id.
    insertions: HashMap<Id, Vec<FragId>>,
    /// Each deletion, so it can be undone.
    deletions: HashMap<Id, Vec<CharRange>>,
    /// Undo counts. Odd means undone. They only grow, so replicas merge them with max.
    undos: HashMap<Id, u32>,
    /// The highest clock seen from each replica: a version vector.
    seen: HashMap<u64, u64>,
    /// Each replica's insertions and deletions: who did what.
    authored: HashMap<u64, Vec<Id>>,
}

impl TextBuffer {
    pub fn new(replica: u64) -> TextBuffer {
        TextBuffer {
            replica,
            version: 0,
            clock: 0,
            fragments: FragmentList::default(),
            insertions: HashMap::new(),
            deletions: HashMap::new(),
            undos: HashMap::new(),
            seen: HashMap::new(),
            authored: HashMap::new(),
        }
    }

    /// A new replica, `replica`, of this one's document as it is now (in
    /// process, without going through [`BufferState`]).
    pub fn fork(&self, replica: u64) -> TextBuffer {
        TextBuffer { replica, version: 0, ..self.clone() }
    }

    pub fn replica(&self) -> u64 {
        self.replica
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    // Reading ------------------------------------------------------------------

    pub fn len(&self) -> usize {
        self.fragments.length()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Fragments held, tombstones included.
    pub fn fragment_count(&self) -> usize {
        self.fragments.count()
    }

    pub fn line_count(&self) -> usize {
        self.fragments.newlines() + 1
    }

    pub fn text(&self) -> String {
        self.slice(0, self.len())
    }

    pub fn slice(&self, start: usize, end: usize) -> String {
        if start >= end {
            return String::new();
        }
        let Some((first, mut position)) = self.fragments.find(start) else { return String::new() };
        let mut text = String::with_capacity(end - start);
        for id in self.fragments.iter_from(Some(first)) {
            let fragment = self.fragments.get(id);
            if !fragment.visible {
                continue;
            }
            let from = start.saturating_sub(position);
            let to = (end - position).min(fragment.text.len());
            text.push_str(&fragment.text[from..to]);
            position += fragment.text.len();
            if position >= end {
                break;
            }
        }
        text
    }

    pub fn line_start(&self, row: usize) -> usize {
        self.fragments.line_start(row)
    }

    pub fn line_end(&self, row: usize) -> usize {
        if row + 1 < self.line_count() { self.line_start(row + 1) - 1 } else { self.len() }
    }

    pub fn line(&self, row: usize) -> String {
        self.slice(self.line_start(row), self.line_end(row))
    }

    /// `(row, column)`, the column in bytes.
    pub fn point_at(&self, offset: usize) -> (usize, usize) {
        let row = self.fragments.row_at(offset);
        (row, offset - self.line_start(row))
    }

    pub fn offset_at(&self, row: usize, column: usize) -> usize {
        let row = row.min(self.line_count() - 1);
        (self.line_start(row) + column).min(self.line_end(row))
    }

    /// Which insertion each part of `start..end` came from, and so who typed it.
    pub fn authors(&self, start: usize, end: usize) -> Vec<(usize, usize, Id)> {
        let mut runs: Vec<(usize, usize, Id)> = Vec::new();
        let found = if start < end { self.fragments.find(start) } else { None };
        let Some((first, mut position)) = found else { return runs };
        for id in self.fragments.iter_from(Some(first)) {
            if position >= end {
                break;
            }
            let fragment = self.fragments.get(id);
            if !fragment.visible {
                continue;
            }
            let from = start.max(position);
            let to = end.min(position + fragment.text.len());
            match runs.last_mut() {
                Some(last) if last.1 == from && last.2 == fragment.op => last.1 = to,
                _ => runs.push((from, to, fragment.op)),
            }
            position += fragment.text.len();
        }
        runs
    }

    /// The highest clock seen from each replica. An op is known here when
    /// its clock is at most its replica's entry.
    pub fn version_vector(&self) -> HashMap<u64, u64> {
        self.seen.clone()
    }

    pub fn has_seen(&self, id: Id) -> bool {
        self.seen.get(&id.replica).is_some_and(|clock| *clock >= id.clock)
    }

    // Anchors ------------------------------------------------------------------

    pub fn anchor_at(&self, offset: usize, bias: Bias) -> Anchor {
        let char = match bias {
            Bias::Left => (offset > 0).then(|| self.char_at(offset - 1)),
            Bias::Right => (offset < self.len()).then(|| self.char_at(offset)),
        };
        Anchor { char, bias }
    }

    pub fn resolve(&self, anchor: Anchor) -> usize {
        let Some(char) = anchor.char else {
            return if anchor.bias == Bias::Left { 0 } else { self.len() };
        };
        let (id, _) = self.fragment_of(char.op, char.offset);
        let fragment = self.fragments.get(id);
        let start = self.fragments.offset_of(id);
        // A deleted character has no width: anchors to it collapse to where it was.
        if !fragment.visible {
            return start;
        }
        start + char.offset - fragment.start + if anchor.bias == Bias::Left { 1 } else { 0 }
    }

    /// The id of the visible byte at `offset`.
    fn char_at(&self, offset: usize) -> CharId {
        let (id, start) = self.fragments.find(offset).expect("offset inside the text");
        let fragment = self.fragments.get(id);
        CharId { op: fragment.op, offset: fragment.start + offset - start }
    }

    /// The fragment holding byte `offset` of insertion `op`, and its index in
    /// the insertion's list.
    fn fragment_of(&self, op: Id, offset: usize) -> (FragId, usize) {
        let list = self.insertions.get(&op).unwrap_or_else(|| panic!("unknown insertion {op:?}"));
        let index = list.partition_point(|&id| self.fragments.get(id).start <= offset).saturating_sub(1);
        (list[index], index)
    }

    // Editing ------------------------------------------------------------------

    /// Makes local edits, given as byte offsets in the current text
    /// (non-overlapping, in any order). Returns the ops to send and the
    /// patches.
    pub fn edit(&mut self, edits: &[Edit]) -> Change {
        let mut ops = Vec::new();
        let mut patches = Vec::new();
        let mut sorted: Vec<&Edit> = edits.iter().collect();
        // Last edit first, so the offsets of earlier ones stay valid.
        sorted.sort_by(|a, b| b.start.cmp(&a.start));
        for edit in sorted {
            if edit.end > edit.start {
                let ranges = self.ranges_in(edit.start, edit.end);
                let op = Op::Delete { id: self.tick(), ranges };
                self.integrate(&op, &mut patches);
                ops.push(op);
            }
            if !edit.text.is_empty() {
                // Typed text is placed after the character before it: named, not counted.
                let after = (edit.start > 0).then(|| self.char_at(edit.start - 1));
                let op = Op::Insert { id: self.tick(), after, text: edit.text.clone() };
                self.integrate(&op, &mut patches);
                ops.push(op);
            }
        }
        if !ops.is_empty() {
            self.version += 1;
        }
        Change { ops, patches }
    }

    /// Undoes or redoes operations: moves each one's undo count to the next number.
    pub fn flip(&mut self, ids: &[Id]) -> Change {
        let counts = ids.iter().map(|id| (*id, self.undos.get(id).copied().unwrap_or(0) + 1)).collect();
        let op = Op::Undo { id: self.tick(), counts };
        let mut patches = Vec::new();
        self.integrate(&op, &mut patches);
        self.version += 1;
        Change { ops: vec![op], patches }
    }

    /// Undoes (`undone`) or redoes operations: moves each one's undo count
    /// to the next number of that parity, leaving those already there.
    /// Unlike [`Self::flip`], doing it twice changes nothing more. Returns
    /// an empty change when every op was already so.
    pub fn set_undone(&mut self, ids: &[Id], undone: bool) -> Change {
        let counts: Vec<(Id, u32)> = ids
            .iter()
            .filter_map(|id| {
                let count = self.undos.get(id).copied().unwrap_or(0);
                ((count % 2 == 1) != undone).then_some((*id, count + 1))
            })
            .collect();
        if counts.is_empty() {
            return Change::default();
        }
        let op = Op::Undo { id: self.tick(), counts };
        let mut patches = Vec::new();
        self.integrate(&op, &mut patches);
        self.version += 1;
        Change { ops: vec![op], patches }
    }

    /// Whether `id` is an insertion or deletion this replica holds.
    pub fn knows(&self, id: Id) -> bool {
        self.insertions.contains_key(&id) || self.deletions.contains_key(&id)
    }

    /// Applies ops from other replicas. Ops this replica has already seen are
    /// skipped; the change holds the fresh ones.
    pub fn apply(&mut self, ops: &[Op]) -> Change {
        let mut fresh = Vec::new();
        let mut patches = Vec::new();
        for op in ops {
            let id = op.id();
            if self.has_seen(id) {
                continue;
            }
            self.clock = self.clock.max(id.clock);
            self.seen.insert(id.replica, id.clock);
            self.integrate(op, &mut patches);
            fresh.push(op.clone());
        }
        if !fresh.is_empty() {
            self.version += 1;
        }
        Change { ops: fresh, patches }
    }

    pub fn is_undone(&self, id: Id) -> bool {
        self.undos.get(&id).is_some_and(|count| count % 2 == 1)
    }

    /// The insertions and deletions `replica` has made, oldest first.
    pub fn authored_by(&self, replica: u64) -> &[Id] {
        self.authored.get(&replica).map(Vec::as_slice).unwrap_or(&[])
    }

    fn tick(&mut self) -> Id {
        self.clock += 1;
        self.seen.insert(self.replica, self.clock);
        Id { replica: self.replica, clock: self.clock }
    }

    fn integrate(&mut self, op: &Op, patches: &mut Vec<Patch>) {
        match op {
            Op::Insert { id, after, text } => self.integrate_insert(*id, *after, text, patches),
            Op::Delete { id, ranges } => self.integrate_delete(*id, ranges, patches),
            Op::Undo { counts, .. } => self.integrate_undo(counts, patches),
        }
    }

    fn integrate_insert(&mut self, id: Id, after: Option<CharId>, text: &str, patches: &mut Vec<Patch>) {
        // Start right after the character this text was typed after.
        let mut previous: Option<FragId> = None;
        if let Some(after) = after {
            let (fragment, _) = self.fragment_of(after.op, after.offset);
            if after.offset + 1 < self.fragments.get(fragment).end() {
                self.split(fragment, after.offset + 1);
            }
            previous = Some(fragment);
        }
        // Then skip text inserted at the same spot by ops with later ids, and
        // everything typed inside it. Every replica makes the same choice, so
        // concurrent insertions end up in the same order everywhere.
        let mut place = previous;
        for fragment in self.fragments.iter_from(previous) {
            if Some(fragment) == previous {
                continue;
            }
            if self.fragments.get(fragment).op < id {
                break;
            }
            place = Some(fragment);
        }
        let visible = !self.is_undone(id);
        let mut created = Vec::new();
        let mut i = 0;
        while i < text.len() {
            let mut end = (i + CHUNK).min(text.len());
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            if end == i {
                end = i + text[i..].chars().next().map_or(1, char::len_utf8);
            }
            created.push(self.fragments.add(Fragment::new(id, i, text[i..end].to_owned(), Vec::new(), visible)));
            i = end;
        }
        self.fragments.insert(place, &created);
        if visible && let Some(&first) = created.first() {
            let start = self.fragments.offset_of(first);
            patches.push(Patch { start, end: start, text: text.to_owned() });
        }
        self.insertions.insert(id, created);
        self.author(id);
    }

    fn integrate_delete(&mut self, id: Id, ranges: &[CharRange], patches: &mut Vec<Patch>) {
        self.deletions.insert(id, ranges.to_vec());
        self.author(id);
        for fragment in self.fragments_in(ranges) {
            self.fragments.get_mut(fragment).deletes.push(id);
            self.update_visibility(fragment, patches);
        }
    }

    fn integrate_undo(&mut self, counts: &[(Id, u32)], patches: &mut Vec<Patch>) {
        let mut changed = Vec::new();
        for &(id, count) in counts {
            if count > self.undos.get(&id).copied().unwrap_or(0) {
                self.undos.insert(id, count);
                changed.push(id);
            }
        }
        let ranges: Vec<CharRange> = changed.iter().flat_map(|id| self.deletions.get(id).cloned().unwrap_or_default()).collect();
        // First pass: cut fragments at every range boundary.
        self.fragments_in(&ranges);
        let mut affected = self.fragments_in(&ranges);
        for id in &changed {
            affected.extend(self.insertions.get(id).into_iter().flatten().copied());
        }
        let mut done = HashSet::new();
        for fragment in affected {
            if done.insert(fragment) {
                self.update_visibility(fragment, patches);
            }
        }
    }

    /// Visible text is in no undone insertion, and every deletion of it was undone.
    fn update_visibility(&mut self, id: FragId, patches: &mut Vec<Patch>) {
        let fragment = self.fragments.get(id);
        let visible = !self.is_undone(fragment.op) && fragment.deletes.iter().all(|d| self.is_undone(*d));
        if visible == fragment.visible {
            return;
        }
        let start = self.fragments.offset_of(id);
        patches.push(if visible {
            Patch { start, end: start, text: fragment.text.clone() }
        } else {
            Patch { start, end: start + fragment.text.len(), text: String::new() }
        });
        self.fragments.get_mut(id).visible = visible;
        self.fragments.changed(id);
    }

    /// The character ranges that make up the visible text `start..end`.
    fn ranges_in(&self, start: usize, end: usize) -> Vec<CharRange> {
        let mut ranges = Vec::new();
        let Some((first, mut position)) = self.fragments.find(start) else { return ranges };
        for id in self.fragments.iter_from(Some(first)) {
            if position >= end {
                break;
            }
            let fragment = self.fragments.get(id);
            if !fragment.visible {
                continue;
            }
            let from = start.max(position);
            let to = end.min(position + fragment.text.len());
            ranges.push(CharRange { op: fragment.op, start: fragment.start + from - position, end: fragment.start + to - position });
            position += fragment.text.len();
        }
        ranges
    }

    /// The fragments covering some character ranges, cut so they cover them exactly.
    fn fragments_in(&mut self, ranges: &[CharRange]) -> Vec<FragId> {
        let mut covered = Vec::new();
        for range in ranges {
            let (first, mut i) = self.fragment_of(range.op, range.start);
            if self.fragments.get(first).start < range.start {
                self.split(first, range.start);
                i += 1;
            }
            loop {
                let list = &self.insertions[&range.op];
                let Some(&fragment) = list.get(i) else { break };
                if self.fragments.get(fragment).start >= range.end {
                    break;
                }
                if self.fragments.get(fragment).end() > range.end {
                    self.split(fragment, range.end);
                }
                covered.push(fragment);
                i += 1;
            }
        }
        covered
    }

    /// Cuts a fragment at a byte offset in its insertion. It keeps the left
    /// part; the right is new.
    fn split(&mut self, id: FragId, at: usize) -> FragId {
        let fragment = self.fragments.get_mut(id);
        let length = at - fragment.start;
        let text = fragment.split_off(length);
        let right = Fragment::new(fragment.op, at, text, fragment.deletes.clone(), fragment.visible);
        let op = fragment.op;
        let right = self.fragments.add(right);
        self.fragments.insert(Some(id), &[right]);
        self.fragments.changed(id);
        let list = self.insertions.get_mut(&op).expect("insertion");
        let index = list.iter().position(|&f| f == id).expect("fragment in its insertion");
        list.insert(index + 1, right);
        right
    }

    fn author(&mut self, id: Id) {
        self.authored.entry(id.replica).or_default().push(id);
    }

    // Starting a replica from another's state ------------------------------------

    pub fn state(&self) -> BufferState {
        BufferState {
            fragments: self
                .fragments
                .iter_from(None)
                .map(|id| {
                    let f = self.fragments.get(id);
                    (f.op, f.start, f.text.clone(), f.deletes.clone())
                })
                .collect(),
            deletions: self.deletions.iter().map(|(id, ranges)| (*id, ranges.clone())).collect(),
            undos: self.undos.iter().map(|(id, count)| (*id, *count)).collect(),
            seen: self.seen.iter().map(|(replica, clock)| (*replica, *clock)).collect(),
        }
    }

    pub fn from_state(replica: u64, state: &BufferState) -> TextBuffer {
        let mut buffer = TextBuffer::new(replica);
        for (id, count) in &state.undos {
            buffer.undos.insert(*id, *count);
        }
        for (replica, clock) in &state.seen {
            buffer.seen.insert(*replica, *clock);
            buffer.clock = buffer.clock.max(*clock);
        }
        let mut ids = Vec::new();
        for (op, start, text, deletes) in &state.fragments {
            let visible = !buffer.is_undone(*op) && deletes.iter().all(|d| buffer.is_undone(*d));
            let id = buffer.fragments.add(Fragment::new(*op, *start, text.clone(), deletes.clone(), visible));
            ids.push(id);
            if !buffer.insertions.contains_key(op) {
                buffer.author(*op);
            }
            buffer.insertions.entry(*op).or_default().push(id);
        }
        // In leaves of at most 128, as inserting them one leaf at a time keeps them.
        let mut previous = None;
        for chunk in ids.chunks(64) {
            buffer.fragments.insert(previous, chunk);
            previous = chunk.last().copied();
        }
        let fragments = &buffer.fragments;
        for list in buffer.insertions.values_mut() {
            list.sort_by_key(|&id| fragments.get(id).start);
        }
        for (id, ranges) in &state.deletions {
            buffer.deletions.insert(*id, ranges.clone());
            buffer.author(*id);
        }
        for list in buffer.authored.values_mut() {
            list.sort();
        }
        buffer
    }
}
