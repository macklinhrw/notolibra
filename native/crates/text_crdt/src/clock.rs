//! Operation ids (`src/text/clock.ts`).

use std::cmp::Ordering;

/// Names one operation: the replica that made it, and that replica's
/// Lamport clock at the time. No two operations share an id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Id {
    pub replica: u64,
    pub clock: u64,
}

/// Lamport order: by clock, ties broken by replica. Every replica sorts the
/// same way.
impl Ord for Id {
    fn cmp(&self, other: &Self) -> Ordering {
        self.clock.cmp(&other.clock).then(self.replica.cmp(&other.replica))
    }
}

impl PartialOrd for Id {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
