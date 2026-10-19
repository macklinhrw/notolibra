//! Session viewing order (`tab-recency.ts`): it follows tab identity across
//! moves, independently of link history.

use crate::layout::{Group, Layout};
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct TabRecency {
    order: HashMap<String, u64>,
    sequence: u64,
}

impl TabRecency {
    pub fn viewed(&mut self, id: &str) {
        self.sequence += 1;
        self.order.insert(id.to_owned(), self.sequence);
    }

    pub fn rank(&self, id: &str) -> u64 {
        self.order.get(id).copied().unwrap_or(0)
    }

    pub fn remove(&mut self, id: &str) {
        self.order.remove(id);
    }

    /// `selectDepartures`: resolves departures in a pending change before any
    /// replacement is painted. A group whose active tab left selects its most
    /// recently viewed survivor. Reorders, resizes and whole-group moves keep
    /// their selection. Returns the newly selected tabs.
    pub fn select_departures(&self, before: &Layout, next: &mut Layout) -> Vec<String> {
        let previous: HashMap<&str, &Group> = before.groups().into_iter().map(|g| (g.id.as_str(), g)).collect();
        let mut selected = Vec::new();
        for group in next.grid.root.groups_mut() {
            let Some(old) = previous.get(group.id.as_str()) else { continue };
            let Some(old_active) = &old.active_view else { continue };
            if group.views.contains(old_active) {
                continue;
            }
            let siblings: Vec<String> = old
                .views
                .iter()
                .filter(|id| *id == old_active || group.views.contains(id))
                .cloned()
                .collect();
            if let Some(successor) = self.successor(old_active, &siblings) {
                group.active_view = Some(successor.clone());
                selected.push(successor);
            }
        }
        selected
    }

    /// The tab to show when `closing` leaves: the latest viewed sibling, else
    /// its left neighbour, else its right.
    pub fn successor(&self, closing: &str, siblings: &[String]) -> Option<String> {
        let mut latest: Option<&String> = None;
        let mut rank = 0;
        for id in siblings {
            let viewed = self.rank(id);
            if id != closing && viewed > rank {
                latest = Some(id);
                rank = viewed;
            }
        }
        if let Some(latest) = latest {
            return Some(latest.clone());
        }
        let Some(index) = siblings.iter().position(|id| id == closing) else {
            return siblings.first().cloned();
        };
        index.checked_sub(1).and_then(|i| siblings.get(i)).or_else(|| siblings.get(index + 1)).cloned()
    }
}
