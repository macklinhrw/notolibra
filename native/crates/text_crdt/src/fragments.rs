//! The document as an ordered list of fragments (`src/text/fragments.ts`).
//!
//! A fragment is a run of text from one insertion. Deleted text stays,
//! invisible, as a tombstone. Fragments live in an arena and are kept, in
//! document order, in leaves of at most 128; each leaf caches its visible
//! length and line count, so finding an offset or a line skips whole
//! leaves. It's a B-tree with two levels, which is plenty for notes and
//! source files.
//!
//! Offsets are UTF-8 bytes (the TypeScript counts UTF-16 units). Fragments
//! are only ever cut at character boundaries: every cut is at an edit's
//! start or end, or right after a character an insertion names.

use crate::clock::Id;
use std::cell::Cell;

pub(crate) type FragId = usize;

#[derive(Clone, Debug)]
pub(crate) struct Fragment {
    pub op: Id,
    /// Where this fragment starts in its insertion's text.
    pub start: usize,
    pub text: String,
    pub newlines: usize,
    pub deletes: Vec<Id>,
    pub visible: bool,
    leaf: usize,
}

impl Fragment {
    pub fn new(op: Id, start: usize, text: String, deletes: Vec<Id>, visible: bool) -> Fragment {
        let newlines = count_newlines(&text);
        Fragment { op, start, text, newlines, deletes, visible, leaf: 0 }
    }

    /// Where this fragment ends in its insertion's text.
    pub fn end(&self) -> usize {
        self.start + self.text.len()
    }

    /// Visible length: zero for tombstones.
    pub fn len(&self) -> usize {
        if self.visible { self.text.len() } else { 0 }
    }

    /// Visible line breaks.
    pub fn lines(&self) -> usize {
        if self.visible { self.newlines } else { 0 }
    }

    /// Keeps the first `length` bytes and returns the rest.
    pub fn split_off(&mut self, length: usize) -> String {
        let right = self.text.split_off(length);
        self.newlines = count_newlines(&self.text);
        right
    }
}

pub(crate) fn count_newlines(text: &str) -> usize {
    text.bytes().filter(|b| *b == b'\n').count()
}

const MAX_LEAF: usize = 128;

#[derive(Clone, Debug)]
struct Leaf {
    items: Vec<FragId>,
    /// Position in the list of leaves.
    index: usize,
    /// Visible length of this leaf.
    len: Cell<usize>,
    /// Visible line breaks in this leaf.
    lines: Cell<usize>,
    /// Visible length of every leaf before this one.
    start: Cell<usize>,
    /// Line breaks before this one.
    start_line: Cell<usize>,
    /// `len` and `lines` need recounting.
    dirty: Cell<bool>,
}

impl Leaf {
    fn new(items: Vec<FragId>, index: usize) -> Leaf {
        Leaf { items, index, len: Cell::new(0), lines: Cell::new(0), start: Cell::new(0), start_line: Cell::new(0), dirty: Cell::new(true) }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct FragmentList {
    fragments: Vec<Fragment>,
    /// Leaves by id; `order` lists them in document order.
    leaves: Vec<Leaf>,
    order: Vec<usize>,
    /// Leaves before this position in `order` have up-to-date `start` and `start_line`.
    valid: Cell<usize>,
}

impl Default for FragmentList {
    fn default() -> Self {
        FragmentList { fragments: Vec::new(), leaves: vec![Leaf::new(Vec::new(), 0)], order: vec![0], valid: Cell::new(0) }
    }
}

impl FragmentList {
    pub fn get(&self, id: FragId) -> &Fragment {
        &self.fragments[id]
    }

    pub fn get_mut(&mut self, id: FragId) -> &mut Fragment {
        &mut self.fragments[id]
    }

    /// Adds a fragment to the arena; [`Self::insert`] places it.
    pub fn add(&mut self, fragment: Fragment) -> FragId {
        self.fragments.push(fragment);
        self.fragments.len() - 1
    }

    pub fn count(&self) -> usize {
        self.fragments.len()
    }

    pub fn length(&self) -> usize {
        let last = self.refresh();
        last.start.get() + last.len.get()
    }

    pub fn newlines(&self) -> usize {
        let last = self.refresh();
        last.start_line.get() + last.lines.get()
    }

    fn leaf_at(&self, position: usize) -> &Leaf {
        &self.leaves[self.order[position]]
    }

    /// Recounts dirty leaves, and recomputes where each leaf starts from the
    /// first stale one on.
    fn refresh(&self) -> &Leaf {
        for i in self.valid.get()..self.order.len() {
            let leaf = self.leaf_at(i);
            if leaf.dirty.get() {
                let (mut len, mut lines) = (0, 0);
                for &id in &leaf.items {
                    len += self.fragments[id].len();
                    lines += self.fragments[id].lines();
                }
                leaf.len.set(len);
                leaf.lines.set(lines);
                leaf.dirty.set(false);
            }
            let (start, start_line) = match i.checked_sub(1).map(|p| self.leaf_at(p)) {
                Some(previous) => (previous.start.get() + previous.len.get(), previous.start_line.get() + previous.lines.get()),
                None => (0, 0),
            };
            leaf.start.set(start);
            leaf.start_line.set(start_line);
        }
        self.valid.set(self.order.len());
        self.leaf_at(self.order.len() - 1)
    }

    /// Call after changing a fragment's text or visibility.
    pub fn changed(&mut self, id: FragId) {
        let leaf = &self.leaves[self.fragments[id].leaf];
        leaf.dirty.set(true);
        self.valid.set(self.valid.get().min(leaf.index));
    }

    /// Inserts fragments (already added) after `previous`, or at the very start.
    pub fn insert(&mut self, previous: Option<FragId>, ids: &[FragId]) {
        let (leaf_id, at) = match previous {
            Some(previous) => {
                let leaf_id = self.fragments[previous].leaf;
                (leaf_id, self.leaves[leaf_id].items.iter().position(|&i| i == previous).expect("fragment in its leaf") + 1)
            }
            None => (self.order[0], 0),
        };
        for &id in ids {
            self.fragments[id].leaf = leaf_id;
        }
        let leaf = &mut self.leaves[leaf_id];
        leaf.items.splice(at..at, ids.iter().copied());
        leaf.dirty.set(true);
        self.valid.set(self.valid.get().min(leaf.index));
        if leaf.items.len() > MAX_LEAF {
            self.split(leaf_id);
        }
    }

    /// Breaks an overfull leaf into half-full ones.
    fn split(&mut self, leaf_id: usize) {
        let index = self.leaves[leaf_id].index;
        let items = std::mem::take(&mut self.leaves[leaf_id].items);
        let mut parts = items.chunks(MAX_LEAF / 2);
        self.leaves[leaf_id].items = parts.next().unwrap_or_default().to_vec();
        self.leaves[leaf_id].dirty.set(true);
        let mut added = Vec::new();
        for part in parts {
            let id = self.leaves.len();
            for &fragment in part {
                self.fragments[fragment].leaf = id;
            }
            self.leaves.push(Leaf::new(part.to_vec(), 0));
            added.push(id);
        }
        self.order.splice(index + 1..index + 1, added);
        for i in index..self.order.len() {
            let id = self.order[i];
            self.leaves[id].index = i;
        }
        self.valid.set(self.valid.get().min(index));
    }

    /// The last leaf position for which `test` holds; `test` must hold for a
    /// prefix of the leaves.
    fn last(&self, test: impl Fn(&Leaf) -> bool) -> usize {
        let (mut low, mut high) = (0, self.order.len() - 1);
        while low < high {
            let middle = (low + high).div_ceil(2);
            if test(self.leaf_at(middle)) {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        low
    }

    /// The visible fragment containing `offset`, and the offset where it starts.
    pub fn find(&self, offset: usize) -> Option<(FragId, usize)> {
        self.refresh();
        let leaf = self.leaf_at(self.last(|leaf| leaf.start.get() <= offset));
        let mut start = leaf.start.get();
        for &id in &leaf.items {
            let len = self.fragments[id].len();
            if offset < start + len {
                return Some((id, start));
            }
            start += len;
        }
        // At or past the end of this leaf: the next visible fragment, if any
        // (a leaf of tombstones ends where the next leaf starts).
        let mut position = leaf.index + 1;
        while position < self.order.len() {
            let leaf = self.leaf_at(position);
            let mut start = leaf.start.get();
            for &id in &leaf.items {
                let len = self.fragments[id].len();
                if offset < start + len {
                    return Some((id, start));
                }
                start += len;
            }
            position += 1;
        }
        None
    }

    /// The visible offset where a fragment starts.
    pub fn offset_of(&self, id: FragId) -> usize {
        self.refresh();
        let leaf = &self.leaves[self.fragments[id].leaf];
        let mut start = leaf.start.get();
        for &item in &leaf.items {
            if item == id {
                return start;
            }
            start += self.fragments[item].len();
        }
        unreachable!("fragment is not in its leaf")
    }

    /// Where line `row` starts.
    pub fn line_start(&self, row: usize) -> usize {
        if row == 0 {
            return 0;
        }
        self.refresh();
        let mut position = self.last(|leaf| leaf.start_line.get() < row);
        while position < self.order.len() {
            let leaf = self.leaf_at(position);
            let mut line = leaf.start_line.get();
            let mut start = leaf.start.get();
            for &id in &leaf.items {
                let fragment = &self.fragments[id];
                if line + fragment.lines() >= row {
                    // The line starts after the (row - line)th line break in this fragment.
                    let (index, _) =
                        fragment.text.bytes().enumerate().filter(|(_, b)| *b == b'\n').nth(row - line - 1).expect("line break");
                    return start + index + 1;
                }
                line += fragment.lines();
                start += fragment.len();
            }
            position += 1;
        }
        self.length()
    }

    /// The row `offset` is on: how many line breaks come before it.
    pub fn row_at(&self, offset: usize) -> usize {
        self.refresh();
        let leaf = self.leaf_at(self.last(|leaf| leaf.start.get() <= offset));
        let mut row = leaf.start_line.get();
        let mut start = leaf.start.get();
        for &id in &leaf.items {
            let fragment = &self.fragments[id];
            if offset < start + fragment.len() {
                return row + count_newlines(&fragment.text[..offset - start]);
            }
            row += fragment.lines();
            start += fragment.len();
        }
        row
    }

    /// Every fragment in order, from `first` (or the start).
    pub fn iter_from(&self, first: Option<FragId>) -> Iter<'_> {
        let (position, item) = match first {
            Some(id) => {
                let leaf = &self.leaves[self.fragments[id].leaf];
                (leaf.index, leaf.items.iter().position(|&i| i == id).expect("fragment in its leaf"))
            }
            None => (0, 0),
        };
        Iter { list: self, position, item }
    }
}

pub(crate) struct Iter<'a> {
    list: &'a FragmentList,
    position: usize,
    item: usize,
}

impl Iterator for Iter<'_> {
    type Item = FragId;

    fn next(&mut self) -> Option<FragId> {
        while self.position < self.list.order.len() {
            let items = &self.list.leaf_at(self.position).items;
            if self.item < items.len() {
                self.item += 1;
                return Some(items[self.item - 1]);
            }
            self.position += 1;
            self.item = 0;
        }
        None
    }
}
