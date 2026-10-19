//! One placement model for dragging (`placement.ts`), after tiling window
//! managers (Hyprland's dwindle `smart_split`, `swap`, `movetoroot`; i3's
//! tiling drag):
//! - a pane's four triangles place the dragged item beside it on that side;
//! - its centre swaps with a dragged pane, or takes a dragged tab into its tabs;
//! - its tab bar takes tabs at the exact position (the caller's hit test);
//! - a band along the workspace edge places it full height or full width.

use crate::geometry::{Bounds, DockPlan, Edge, Position, plan_dock, plan_edge, plan_reorder, plan_swap};
use crate::layout::Layout;

/// What is dragged: a tab (`panel`) or a whole group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drag {
    pub group: String,
    pub panel: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Placement {
    Beside { group: String, side: Edge },
    Swap { group: String },
    Combine { group: String, index: Option<usize> },
    Edge { side: Edge },
}

/// The centre box spans this fraction of a pane's width and height.
pub const CENTRE_FRACTION: f64 = 0.36;
pub const EDGE_BAND: f64 = 24.;

/// `placementAt`: `panes` (in tree order) and `area` share one coordinate
/// space; hidden panes have no area.
pub fn placement_at(panes: &[(String, Bounds)], area: Bounds, x: f64, y: f64, drag: &Drag) -> Option<Placement> {
    if !area.contains(x, y) {
        return None;
    }
    let band = EDGE_BAND.min(area.width / 10.).min(area.height / 10.);
    let distances = [
        (Edge::Left, x - area.x),
        (Edge::Right, area.x + area.width - x),
        (Edge::Top, y - area.y),
        (Edge::Bottom, area.y + area.height - y),
    ];
    let (edge, distance) = distances.iter().copied().fold(distances[0], |nearest, entry| if entry.1 < nearest.1 { entry } else { nearest });
    if distance < band {
        return Some(Placement::Edge { side: edge });
    }
    let (group, rect) = panes.iter().find(|(_, rect)| rect.width > 0. && rect.height > 0. && rect.contains(x, y))?;
    let dx = (x - rect.x) / rect.width - 0.5;
    let dy = (y - rect.y) / rect.height - 0.5;
    let own = *group == drag.group;
    if dx.abs() < CENTRE_FRACTION / 2. && dy.abs() < CENTRE_FRACTION / 2. {
        return if own {
            None
        } else if drag.panel.is_some() {
            Some(Placement::Combine { group: group.clone(), index: None })
        } else {
            Some(Placement::Swap { group: group.clone() })
        };
    }
    // A whole pane cannot be placed beside itself; one of several tabs can split out.
    if own && drag.panel.is_none() {
        return None;
    }
    let side = if dx.abs() >= dy.abs() {
        if dx > 0. { Edge::Right } else { Edge::Left }
    } else if dy > 0. {
        Edge::Bottom
    } else {
        Edge::Top
    };
    Some(Placement::Beside { group: group.clone(), side })
}

/// `planPlacement`: every placement through one entry point.
pub fn plan_placement(layout: &Layout, drag: &Drag, placement: &Placement) -> Option<DockPlan> {
    let panel = drag.panel.as_deref();
    match placement {
        Placement::Beside { group, side } => plan_dock(layout, &drag.group, panel, Some(group), Position::Edge(*side), None),
        Placement::Combine { group, index } => {
            if *group == drag.group {
                match (panel, index) {
                    (Some(panel), Some(index)) => plan_reorder(layout, &drag.group, panel, *index),
                    _ => None,
                }
            } else {
                plan_dock(layout, &drag.group, panel, Some(group), Position::Center, *index)
            }
        }
        Placement::Edge { side } => plan_edge(layout, &drag.group, panel, *side),
        Placement::Swap { group } => {
            if panel.is_some() {
                None
            } else {
                plan_swap(layout, &drag.group, group)
            }
        }
    }
}

/// `placementLabel`.
pub fn placement_label(placement: &Placement, title: impl Fn(&str) -> String) -> String {
    match placement {
        Placement::Beside { group, side } => {
            let side = match side {
                Edge::Left => "Left of",
                Edge::Right => "Right of",
                Edge::Top => "Above",
                Edge::Bottom => "Below",
            };
            format!("{side} {}", title(group))
        }
        Placement::Swap { group } => format!("Swap with {}", title(group)),
        Placement::Combine { group, .. } => format!("Add to {}", title(group)),
        Placement::Edge { side } => match side {
            Edge::Left => "Full height at left edge",
            Edge::Right => "Full height at right edge",
            Edge::Top => "Full width at top edge",
            Edge::Bottom => "Full width at bottom edge",
        }
        .to_owned(),
    }
}
