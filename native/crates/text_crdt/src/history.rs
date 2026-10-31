//! One replica's undo and redo stacks (`src/text/history.ts`). An entry is a
//! set of operations that undo flips together. Only this replica's edits go
//! in, so undo never takes back what someone else typed.

use crate::buffer::{Change, Op, TextBuffer};
use crate::clock::Id;

#[derive(Clone, Debug, Default)]
pub struct History {
    undo_stack: Vec<(Vec<Id>, u64)>,
    redo_stack: Vec<Vec<Id>>,
    open: bool,
}

impl History {
    pub fn new() -> History {
        History::default()
    }

    /// Records local edits made at `now` (milliseconds). Edits under 300 ms
    /// apart share an undo step, until it's closed.
    pub fn record(&mut self, ops: &[Op], now: u64) {
        let ids: Vec<Id> = ops.iter().filter(|op| !matches!(op, Op::Undo { .. })).map(Op::id).collect();
        if ids.is_empty() {
            return;
        }
        match self.undo_stack.last_mut() {
            Some((last, at)) if self.open && now.saturating_sub(*at) < 300 => {
                last.extend(ids);
                *at = now;
            }
            _ => self.undo_stack.push((ids, now)),
        }
        self.open = true;
        self.redo_stack.clear();
    }

    /// Makes the next edit start a new undo step, for example after the cursor moves.
    pub fn close(&mut self) {
        self.open = false;
    }

    /// A step for operations just flipped (say, rejecting an agent's edits):
    /// undo flips them back.
    pub fn push(&mut self, ids: Vec<Id>) {
        self.undo_stack.push((ids, 0));
        self.open = false;
        self.redo_stack.clear();
    }

    pub fn undo(&mut self, buffer: &mut TextBuffer) -> Option<Change> {
        let (ids, _) = self.undo_stack.pop()?;
        let change = buffer.flip(&ids);
        self.redo_stack.push(ids);
        self.open = false;
        Some(change)
    }

    pub fn redo(&mut self, buffer: &mut TextBuffer) -> Option<Change> {
        let ids = self.redo_stack.pop()?;
        let change = buffer.flip(&ids);
        self.undo_stack.push((ids, 0));
        self.open = false;
        Some(change)
    }
}
