//! Pane toggle targets (`toggle-targets.ts`): what the titlebar's left and
//! right pane toggles show and hide. A target is one group or a column (the
//! stacked groups of a vertical split, hidden or shown together). Groups
//! have no special sidebar role; the button owns the target.

use crate::layout::{GridNode, Layout, NodeData, Orientation};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToggleTarget {
    Group(String),
    Column(Vec<String>),
}

impl ToggleTarget {
    pub fn groups(&self) -> Vec<String> {
        match self {
            ToggleTarget::Group(id) => vec![id.clone()],
            ToggleTarget::Column(groups) => groups.clone(),
        }
    }

    pub fn to_value(&self) -> Value {
        match self {
            ToggleTarget::Group(id) => Value::String(id.clone()),
            ToggleTarget::Column(groups) => json!({ "kind": "column", "groups": groups }),
        }
    }
}

/// `decodeToggleTarget`: a group id, or a column of at least two distinct
/// group ids (one id reads as that group).
pub fn decode_toggle_target(value: &Value) -> Option<ToggleTarget> {
    if let Some(id) = value.as_str() {
        return (!id.is_empty()).then(|| ToggleTarget::Group(id.to_owned()));
    }
    let object = value.as_object()?;
    if object.get("kind").and_then(Value::as_str) != Some("column") {
        return None;
    }
    let raw = object.get("groups")?.as_array()?;
    if raw.len() > 100 {
        return None;
    }
    let mut groups: Vec<String> = Vec::new();
    for id in raw {
        let id = id.as_str().filter(|id| !id.is_empty())?;
        if !groups.iter().any(|g| g == id) {
            groups.push(id.to_owned());
        }
    }
    match groups.len() {
        0 => None,
        1 => Some(ToggleTarget::Group(groups.remove(0))),
        _ => Some(ToggleTarget::Column(groups)),
    }
}

/// `retainToggleTarget`: the target's groups that still exist.
pub fn retain_toggle_target(target: Option<&ToggleTarget>, available: &[String]) -> Option<ToggleTarget> {
    let mut groups: Vec<String> = target?.groups().into_iter().filter(|id| available.contains(id)).collect();
    match groups.len() {
        0 => None,
        1 => Some(ToggleTarget::Group(groups.remove(0))),
        _ => Some(ToggleTarget::Column(groups)),
    }
}

/// `columnTargets`: stacked leaves of a vertical split form a column,
/// hidden ones included.
pub fn column_targets(layout: &Layout) -> Vec<ToggleTarget> {
    fn visit(node: &GridNode, vertical: bool, out: &mut Vec<ToggleTarget>) {
        let NodeData::Branch(children) = &node.data else { return };
        if vertical && children.len() > 1 && children.iter().all(|c| matches!(c.data, NodeData::Leaf(_))) {
            out.push(ToggleTarget::Column(
                children.iter().filter_map(|c| if let NodeData::Leaf(g) = &c.data { Some(g.id.clone()) } else { None }).collect(),
            ));
        }
        for child in children {
            visit(child, !vertical, out);
        }
    }
    let mut out = Vec::new();
    visit(&layout.grid.root, layout.grid.orientation == Orientation::Vertical, &mut out);
    out
}

/// `sameToggleTarget`: the same groups, in any order.
pub fn same_toggle_target(a: Option<&ToggleTarget>, b: Option<&ToggleTarget>) -> bool {
    let (left, right) = (a.map(ToggleTarget::groups).unwrap_or_default(), b.map(ToggleTarget::groups).unwrap_or_default());
    left.len() == right.len() && left.iter().all(|id| right.contains(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::group_bounds;
    use crate::sizing::{project, set_sizing_visibility};

    fn leaf(id: &str, size: f64) -> Value {
        json!({ "type": "leaf", "size": size, "data": { "id": id, "views": [id] } })
    }
    fn fixture() -> Layout {
        Layout::from_value_unchecked(&json!({ "panels": {}, "grid": { "width": 1400, "height": 800, "orientation": "HORIZONTAL",
            "root": { "type": "branch", "data": [leaf("pdf", 500.), leaf("note", 600.), { "type": "branch", "size": 300, "data": [leaf("calendar", 300.), leaf("files", 500.)] }] } } }))
        .unwrap()
    }
    const IDS: [&str; 2] = ["calendar", "files"];
    fn column() -> ToggleTarget {
        ToggleTarget::Column(IDS.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn finds_vertical_stacks_including_hidden_members_without_grouping_neighboring_columns() {
        assert_eq!(column_targets(&fixture()), [column()]);
        assert_eq!(column_targets(&set_sizing_visibility(&fixture(), &IDS, false).unwrap()), column_targets(&fixture()));
        let mut transposed = fixture();
        transposed.grid.orientation = Orientation::Vertical;
        assert!(column_targets(&transposed).is_empty());
    }

    #[test]
    fn hides_the_whole_column_atomically_and_restores_its_width_and_unequal_pane_heights() {
        let layout = fixture();
        let hidden = set_sizing_visibility(&layout, &IDS, false).unwrap();
        let bounds = group_bounds(&project(&hidden));
        // The column's width is shared equally by the remaining panes.
        assert_eq!(bounds["pdf"].width, 650.);
        assert_eq!(bounds["note"].width, 750.);
        assert_eq!(bounds["calendar"].width, 0.);
        assert_eq!(bounds["files"].width, 0.);
        assert_eq!(group_bounds(&project(&set_sizing_visibility(&hidden, &IDS, true).unwrap())), group_bounds(&layout));
        assert_eq!(group_bounds(&layout)["calendar"].height, 300.);
    }

    #[test]
    fn refuses_hiding_every_remaining_pane_or_restoring_a_column_that_cannot_fit() {
        let hidden_note = set_sizing_visibility(&fixture(), &["pdf", "note"], false).unwrap();
        assert!(set_sizing_visibility(&hidden_note, &IDS, false).is_none());
        let mut hidden = set_sizing_visibility(&fixture(), &IDS, false).unwrap();
        hidden.grid.height = 200.;
        assert!(set_sizing_visibility(&hidden, &IDS, true).is_none());
        assert_eq!(group_bounds(&project(&hidden))["calendar"].width, 0.);
    }

    #[test]
    fn supports_partly_hidden_columns_without_changing_saved_sizes() {
        let partial = set_sizing_visibility(&fixture(), &["files"], false).unwrap();
        let hidden = set_sizing_visibility(&partial, &IDS, false).unwrap();
        assert_eq!(group_bounds(&project(&set_sizing_visibility(&hidden, &IDS, true).unwrap())), group_bounds(&fixture()));
    }

    #[test]
    fn retains_old_pane_bindings_and_validates_persisted_column_targets() {
        assert_eq!(decode_toggle_target(&json!("old-pane")), Some(ToggleTarget::Group("old-pane".into())));
        let target = json!({ "kind": "column", "groups": IDS });
        assert_eq!(decode_toggle_target(&target), Some(column()));
        assert_eq!(decode_toggle_target(&json!({ "kind": "column", "groups": ["a", 3] })), None);
        assert_eq!(decode_toggle_target(&json!({ "kind": "column", "groups": [] })), None);
        assert_eq!(
            retain_toggle_target(decode_toggle_target(&target).as_ref(), &["files".into()]),
            Some(ToggleTarget::Group("files".into()))
        );
        assert_eq!(retain_toggle_target(decode_toggle_target(&target).as_ref(), &[]), None);
        assert_eq!(decode_toggle_target(&column().to_value()), Some(column()));
    }
}
