//! Session navigation history per pane group (`navigation.ts`), independent
//! of preview tab identities: going back or forward reopens a location in
//! the group without recording a visit; a new visit drops the forward
//! entries. Renamed and deleted notes are followed.
//!
//! The native app opens notes synchronously, so the TypeScript's pending
//! state (refusing a second traversal while one loads) has no counterpart.

use std::collections::HashMap;

/// An entry: a file, the link fragment it was shown at (a heading or
/// block, `#page=…` for a PDF), and the note's viewport when it was left.
#[derive(Clone, Debug, PartialEq)]
pub struct Location {
    pub path: String,
    pub fragment: Option<String>,
    /// Saved when the group leaves the entry (`saveViewport`); going back
    /// or forward restores it in place of the fragment.
    pub viewport: Option<Viewport>,
}

/// A note view's place (`NoteViewport`): its view (`live`, `source` or
/// `read`), scroll offset, selection and collapsed folds.
#[derive(Clone, Debug, PartialEq)]
pub struct Viewport {
    pub view: String,
    pub scroll_top: f32,
    pub selection: (u32, u32),
    pub collapsed: Vec<usize>,
}

impl Location {
    pub fn new(path: &str) -> Self {
        Location { path: path.to_owned(), fragment: None, viewport: None }
    }

    /// A visit shown at `fragment` (none when empty, as `location.fragment || undefined`).
    pub fn at(path: &str, fragment: Option<&str>) -> Self {
        Location { path: path.to_owned(), fragment: fragment.filter(|f| !f.is_empty()).map(str::to_owned), viewport: None }
    }
}

#[derive(Clone, Debug, Default)]
struct Trail {
    entries: Vec<Location>,
    index: usize,
}

#[derive(Clone, Debug, Default)]
pub struct PaneNavigation {
    trails: HashMap<String, Trail>,
}

const LIMIT: usize = 100;

fn under(path: &str, root: &str) -> bool {
    path == root || path.starts_with(&format!("{root}/"))
}

impl PaneNavigation {
    /// A visit: unless it repeats the current entry, it follows it and drops
    /// the forward entries (at most 100 kept).
    pub fn record(&mut self, group: &str, location: Location) {
        let trail = self.trails.entry(group.to_owned()).or_default();
        if trail.entries.get(trail.index).is_some_and(|current| current.path == location.path && current.fragment == location.fragment) {
            return;
        }
        let keep = if trail.entries.is_empty() { 0 } else { trail.index + 1 };
        trail.entries.truncate(keep);
        trail.entries.push(location);
        let excess = trail.entries.len().saturating_sub(LIMIT);
        trail.entries.drain(..excess);
        trail.index = trail.entries.len() - 1;
    }

    /// The viewport a group's current entry was left at, if that entry is
    /// `path` (`saveViewport`).
    pub fn save_viewport(&mut self, group: &str, path: &str, viewport: Viewport) {
        if let Some(trail) = self.trails.get_mut(group)
            && let Some(current) = trail.entries.get_mut(trail.index)
            && current.path == path
        {
            current.viewport = Some(viewport);
        }
    }

    pub fn can_go(&self, group: &str, direction: i32) -> bool {
        self.trails.get(group).is_some_and(|trail| {
            let target = trail.index as i64 + direction as i64;
            target >= 0 && (target as usize) < trail.entries.len()
        })
    }

    /// Opens the entry `direction` steps away with `open`; the position
    /// moves only when it succeeds.
    pub fn go(&mut self, group: &str, direction: i32, open: impl FnOnce(&Location) -> bool) -> bool {
        if !self.can_go(group, direction) {
            return false;
        }
        let trail = self.trails.get(group).unwrap();
        let index = (trail.index as i64 + direction as i64) as usize;
        let location = trail.entries[index].clone();
        if !open(&location) {
            return false;
        }
        if let Some(trail) = self.trails.get_mut(group) {
            trail.index = index.min(trail.entries.len().saturating_sub(1));
        }
        true
    }

    /// The entry `direction` steps away, for opening it before [`moved`].
    ///
    /// [`moved`]: PaneNavigation::moved
    pub fn target(&self, group: &str, direction: i32) -> Option<&Location> {
        let trail = self.trails.get(group)?;
        let index = trail.index as i64 + direction as i64;
        if index < 0 {
            return None;
        }
        trail.entries.get(index as usize)
    }

    /// Steps after a successful open of [`target`](PaneNavigation::target).
    pub fn moved(&mut self, group: &str, direction: i32) {
        if self.can_go(group, direction)
            && let Some(trail) = self.trails.get_mut(group)
        {
            trail.index = (trail.index as i64 + direction as i64) as usize;
        }
    }

    /// A note or folder renamed or moved.
    pub fn rename(&mut self, from: &str, to: &str) {
        for trail in self.trails.values_mut() {
            for entry in &mut trail.entries {
                if under(&entry.path, from) {
                    entry.path = format!("{to}{}", &entry.path[from.len()..]);
                }
            }
        }
    }

    /// A note or folder deleted: its entries go, the position staying on the
    /// nearest surviving earlier visit.
    pub fn remove(&mut self, path: &str) {
        for trail in self.trails.values_mut() {
            let before = trail.entries[..(trail.index + 1).min(trail.entries.len())].iter().filter(|e| !under(&e.path, path)).count();
            trail.entries.retain(|entry| !under(&entry.path, path));
            trail.index = before.saturating_sub(1).min(trail.entries.len().saturating_sub(1));
        }
    }

    /// A group that closed takes its history with it.
    pub fn forget(&mut self, group: &str) {
        self.trails.remove(group);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visit(history: &mut PaneNavigation, group: &str, direction: i32, visits: &mut Vec<String>) -> bool {
        history.go(group, direction, |location| {
            visits.push(location.path.clone());
            true
        })
    }

    #[test]
    fn goes_back_and_forward_without_inserting_visits_and_truncates_forward_history_on_a_new_branch() {
        let mut history = PaneNavigation::default();
        for path in ["A", "B", "B", "C"] {
            history.record("left", Location::new(path));
        }
        let mut visits = Vec::new();
        visit(&mut history, "left", -1, &mut visits);
        visit(&mut history, "left", -1, &mut visits);
        assert_eq!(visits, ["B", "A"]);
        assert!(!history.can_go("left", -1));
        visit(&mut history, "left", 1, &mut visits);
        assert_eq!(visits.last().unwrap(), "B");
        history.record("left", Location::new("D"));
        assert!(!history.can_go("left", 1));
        visit(&mut history, "left", -1, &mut visits);
        assert_eq!(visits.last().unwrap(), "B");
    }

    #[test]
    fn keeps_split_groups_independent_retains_fragments_and_leaves_history_unchanged_after_load_failure() {
        let mut history = PaneNavigation::default();
        history.record("left", Location::at("A", Some("Heading")));
        history.record("left", Location::new("B"));
        history.record("right", Location::new("C"));
        assert!(!history.can_go("right", -1));
        history.go("left", -1, |_| false);
        assert!(history.can_go("left", -1));
        assert!(!history.can_go("left", 1));
        history.go("left", -1, |location| {
            assert_eq!(location, &Location::at("A", Some("Heading")));
            true
        });
        assert!(history.can_go("left", 1));
    }

    #[test]
    fn saves_the_viewport_of_the_entry_left_and_repeats_no_visit_for_the_same_fragment() {
        let mut history = PaneNavigation::default();
        let viewport = Viewport { view: "live".into(), scroll_top: 120., selection: (4, 4), collapsed: vec![] };
        history.record("g", Location::at("A", None));
        // Only the current entry, and only when it is that file.
        history.save_viewport("g", "B", viewport.clone());
        assert_eq!(history.target("g", 0).unwrap().viewport, None);
        history.save_viewport("g", "A", viewport.clone());
        history.record("g", Location::at("A", Some("Heading")));
        history.record("g", Location::at("A", Some("Heading")));
        history.record("g", Location::at("B", Some("")));
        assert_eq!(history.target("g", 0).unwrap(), &Location::new("B"));
        assert_eq!(history.target("g", -1).unwrap(), &Location::at("A", Some("Heading")));
        assert_eq!(history.target("g", -2).unwrap().viewport.as_ref(), Some(&viewport));
    }

    #[test]
    fn removes_deleted_notes_from_back_and_forward_history_without_losing_surviving_visits() {
        let mut history = PaneNavigation::default();
        for path in ["A", "Deleted", "B", "Deleted", "C"] {
            history.record("g", Location::new(path));
        }
        history.remove("Deleted");
        let mut visits = Vec::new();
        for direction in [-1, -1, 1, 1] {
            visit(&mut history, "g", direction, &mut visits);
        }
        assert_eq!(visits, ["B", "A", "B", "C"]);
        history.remove("C");
        assert!(!history.can_go("g", 1));
        history.remove("B");
        history.remove("A");
        assert!(!history.can_go("g", -1));
        assert!(!history.can_go("g", 1));
    }

    #[test]
    fn follows_renamed_folders() {
        let mut history = PaneNavigation::default();
        history.record("g", Location::new("Old/A.md"));
        history.record("g", Location::new("B.md"));
        history.rename("Old", "New");
        let mut visits = Vec::new();
        visit(&mut history, "g", -1, &mut visits);
        assert_eq!(visits, ["New/A.md"]);
    }
}
