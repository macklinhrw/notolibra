//! Notolibra patch: element state kept for views that aren't drawn.
//!
//! Element state (a scroll offset, a `use_keyed_state` entity) lasts only
//! while its element is drawn in consecutive frames. An app that keeps a view
//! alive but stops drawing it for a while (a hidden workspace's panes, a tab
//! behind another) lost every such state: its scroll areas came back at the
//! top. Here a frame's dropped states are parked when their path runs through
//! a view that is still alive but wasn't drawn, and handed back when an
//! element asks for its state again. When that view is drawn again, what it
//! didn't take back is gone, as before; when it's released, its states go.

use crate::{ElementId, ElementStateBox, EntityId, GlobalElementId, Window};
use collections::FxHashMap;
use std::any::TypeId;

type Key = (GlobalElementId, TypeId);

#[derive(Default)]
pub(crate) struct ParkedStates {
    states: FxHashMap<Key, ElementStateBox>,
    /// By the outermost undrawn view on their path.
    owners: FxHashMap<EntityId, Vec<Key>>,
}

impl ParkedStates {
    /// A state parked under this key, taken back.
    #[inline]
    pub(crate) fn take(&mut self, key: &Key) -> Option<ElementStateBox> {
        if self.states.is_empty() {
            return None;
        }
        self.states.remove(key)
    }
}

/// After a frame: the last frame's states nothing took (in
/// `rendered_frame.element_states` once `Frame::finish` ran) are parked when
/// their view is alive and wasn't drawn, else dropped.
pub(crate) fn park_after_frame(window: &mut Window, cx: &crate::App) {
    let parked = &mut window.parked_states;
    if window.rendered_frame.element_states.is_empty() && parked.owners.is_empty() {
        return;
    }
    let drawn = &window.next_frame.dispatch_tree.view_node_ids;
    let states = &mut parked.states;
    parked.owners.retain(|owner, keys| {
        let keep = !drawn.contains_key(owner) && cx.entities.is_alive(*owner);
        if !keep {
            for key in keys.iter() {
                states.remove(key);
            }
        }
        keep
    });
    for (key, state) in window.rendered_frame.element_states.drain() {
        let owner = key.0.ids.iter().find_map(|id| match id {
            ElementId::View(view) if !drawn.contains_key(view) => Some(*view),
            _ => None,
        });
        let Some(owner) = owner.filter(|&owner| cx.entities.is_alive(owner)) else { continue };
        parked.owners.entry(owner).or_default().push(key.clone());
        parked.states.insert(key, state);
    }
}
