//! Durable split allocations, separate from the displayed grid (`sizing.ts`,
//! `sizing-align.ts`).
//!
//! A hidden group keeps its slot and weight. Its visible siblings share the
//! vacant display space, preferring those that are not purely tools, so
//! sidebars keep their widths; projection always starts from these
//! preferences, so a temporary expansion is never saved as a desired size.
//! Explicit edits update preferences by the difference between the displayed
//! layouts before and after, clamped once for the whole nested edit.

use crate::geometry::{Axis, group_bounds};
use crate::layout::{GridNode, Layout, NodeData, PaneDescriptor, is_tool_kind};
use std::collections::{BTreeMap, HashMap};

type Panels = BTreeMap<String, PaneDescriptor>;

fn axis_of(layout: &Layout) -> Axis {
    Axis::of(layout.grid.orientation)
}

fn key(node: &GridNode) -> String {
    match &node.data {
        NodeData::Branch(children) => format!("[{}]", children.iter().map(key).collect::<Vec<_>>().join(",")),
        NodeData::Leaf(group) => group.id.clone(),
    }
}

/// `visible`: a branch shows while any child does.
fn visible(node: &GridNode) -> bool {
    match &node.data {
        NodeData::Branch(children) => children.iter().any(visible),
        NodeData::Leaf(_) => node.visible,
    }
}

fn minimum(node: &GridNode, split: Axis, dimension: Axis) -> f64 {
    if !visible(node) {
        return 0.;
    }
    match &node.data {
        NodeData::Leaf(_) => dimension.minimum(),
        NodeData::Branch(children) if split == dimension => children.iter().map(|c| minimum(c, split.other(), dimension)).sum(),
        NodeData::Branch(children) => children.iter().map(|c| minimum(c, split.other(), dimension)).fold(0., f64::max),
    }
}

fn tool_only(panels: &Panels, node: &GridNode) -> bool {
    match &node.data {
        NodeData::Branch(children) => children.iter().all(|child| tool_only(panels, child)),
        NodeData::Leaf(group) => {
            !group.views.is_empty() && group.views.iter().all(|view| panels.get(view).is_some_and(|p| is_tool_kind(&p.kind)))
        }
    }
}

/// Who lends space to a hidden slot: every visible sibling equally,
/// preferring those that are not purely tools. Hiding and showing use the
/// same set, so a toggle round trip restores every size.
fn lenders(panels: &Panels, data: &[GridNode], shown: &[bool], hidden: usize) -> Vec<usize> {
    let siblings: Vec<usize> = (0..data.len()).filter(|&i| i != hidden && shown[i]).collect();
    let flexible: Vec<usize> = siblings.iter().copied().filter(|&i| !tool_only(panels, &data[i])).collect();
    if flexible.is_empty() { siblings } else { flexible }
}

/// Fits visible minima by taking only available surplus.
fn fit(sizes: &[f64], minima: &[f64], total: f64) -> Vec<f64> {
    let mut result: Vec<f64> = sizes.iter().zip(minima).map(|(size, min)| size.max(*min)).collect();
    let excess = result.iter().sum::<f64>() - total;
    let surplus: f64 = result.iter().zip(minima).map(|(size, min)| (size - min).max(0.)).sum();
    if excess > 0. && surplus > 0. {
        for i in 0..result.len() {
            result[i] -= excess * (result[i] - minima[i]).max(0.) / surplus;
        }
    }
    result
}

/// `projectSizing`: the displayed layout of `intent` at a size. Hidden slots
/// keep their weight; their allocation goes to their lenders.
pub fn project_sizing(intent: &Layout, width: f64, height: f64) -> Layout {
    fn walk(panels: &Panels, node: &GridNode, axis: Axis, w: f64, h: f64) -> GridNode {
        let NodeData::Branch(children) = &node.data else { return node.clone() };
        let total = if axis == Axis::Width { w } else { h };
        let sum: f64 = children.iter().map(|c| c.size.unwrap_or(1.)).sum();
        let sum = if sum == 0. { 1. } else { sum };
        let sizes: Vec<f64> = children.iter().map(|c| total * c.size.unwrap_or(1.) / sum).collect();
        let shown: Vec<bool> = children.iter().map(visible).collect();
        let mut displayed: Vec<f64> = sizes.iter().zip(&shown).map(|(s, v)| if *v { *s } else { 0. }).collect();
        for (i, size) in sizes.iter().enumerate() {
            if shown[i] {
                continue;
            }
            let takers = lenders(panels, children, &shown, i);
            for &j in &takers {
                displayed[j] += size / takers.len() as f64;
            }
        }
        let minima: Vec<f64> = children.iter().map(|c| minimum(c, axis.other(), axis)).collect();
        let fitted = fit(&displayed, &minima, total);
        GridNode {
            size: node.size,
            visible: shown.iter().any(|v| *v),
            data: NodeData::Branch(
                children
                    .iter()
                    .enumerate()
                    .map(|(i, child)| {
                        let (cw, ch) = if axis == Axis::Width { (fitted[i], h) } else { (w, fitted[i]) };
                        let mut next = walk(panels, child, axis.other(), cw, ch);
                        next.size = Some(if shown[i] { fitted[i] } else { sizes[i] });
                        next.visible = shown[i];
                        next
                    })
                    .collect(),
            ),
        }
    }
    fn shown_groups(node: &GridNode, out: &mut Vec<String>) {
        match &node.data {
            NodeData::Branch(children) => children.iter().for_each(|c| shown_groups(c, out)),
            NodeData::Leaf(group) if visible(node) => out.push(group.id.clone()),
            NodeData::Leaf(_) => {}
        }
    }
    let mut groups = Vec::new();
    shown_groups(&intent.grid.root, &mut groups);
    // A floating group stays active.
    groups.extend(intent.floating.iter().map(|f| f.group.id.clone()));
    let active_group = intent.active_group.clone().filter(|id| groups.contains(id)).or_else(|| groups.first().cloned());
    let mut out = intent.clone();
    out.active_group = active_group;
    out.grid.width = width;
    out.grid.height = height;
    out.grid.root = walk(&intent.panels, &intent.grid.root, axis_of(intent), width, height);
    out
}

/// `setSizingVisibility`: shows or hides groups. Refuses to hide the last
/// visible pane, or to show panes whose minima can't fit.
pub fn set_sizing_visibility(intent: &Layout, groups: &[&str], show: bool) -> Option<Layout> {
    fn walk(node: &mut GridNode, groups: &[&str], show: bool) {
        match &mut node.data {
            NodeData::Branch(children) => children.iter_mut().for_each(|c| walk(c, groups, show)),
            NodeData::Leaf(group) if groups.contains(&group.id.as_str()) => node.visible = show,
            NodeData::Leaf(_) => {}
        }
    }
    let mut next = intent.clone();
    walk(&mut next.grid.root, groups, show);
    let axis = axis_of(&next);
    if !visible(&next.grid.root)
        || show
            && (minimum(&next.grid.root, axis, Axis::Width) > next.grid.width
                || minimum(&next.grid.root, axis, Axis::Height) > next.grid.height)
    {
        return None;
    }
    Some(next)
}

/// `initialSizing`: preferences from displayed sizes, subtracting hidden
/// reservations from their lenders by the rule `project_sizing` uses.
pub fn initial_sizing(layout: &Layout) -> Layout {
    fn walk(panels: &Panels, node: &GridNode) -> GridNode {
        let NodeData::Branch(children) = &node.data else { return node.clone() };
        let mut data: Vec<GridNode> = children.iter().map(|c| walk(panels, c)).collect();
        let shown: Vec<bool> = data.iter().map(visible).collect();
        for i in 0..data.len() {
            if shown[i] {
                continue;
            }
            let reserved = data[i].size.unwrap_or(0.);
            let takers = lenders(panels, &data, &shown, i);
            for &j in &takers {
                data[j].size = Some((data[j].size.unwrap_or(1.) - reserved / takers.len() as f64).max(1.));
            }
        }
        GridNode { data: NodeData::Branch(data), ..node.clone() }
    }
    let mut out = layout.clone();
    out.grid.root = walk(&layout.panels, &layout.grid.root);
    out
}

/// `reconcileSizing`: carries explicit geometry edits (`before` → `after`,
/// both displayed) back into preferences, without saving temporary hide
/// expansion. Hidden reservations stay; new and removed splits adopt the new
/// geometry while matching subtrees keep their preferences. A change of
/// viewport is not an edit.
pub fn reconcile_sizing(intent: &Layout, before: &Layout, after: &Layout) -> Layout {
    struct Old<'a> {
        intent: &'a GridNode,
        displayed: &'a GridNode,
    }
    let mut old: HashMap<String, Old> = HashMap::new();
    fn axis_key(axis: Axis, node: &GridNode) -> String {
        format!("{}{}", if axis == Axis::Width { "width" } else { "height" }, key(node))
    }
    fn collect<'a>(old: &mut HashMap<String, Old<'a>>, a: &'a GridNode, b: &'a GridNode, axis: Axis) {
        old.insert(axis_key(axis, a), Old { intent: a, displayed: b });
        for (i, child) in a.children().iter().enumerate() {
            if let Some(displayed) = b.children().get(i) {
                collect(old, child, displayed, axis.other());
            }
        }
    }
    collect(&mut old, &intent.grid.root, &before.grid.root, axis_of(intent));
    let viewport_changed = (before.grid.width - after.grid.width).abs() > 1. || (before.grid.height - after.grid.height).abs() > 1.;
    struct Edit {
        /// The preferred sizes before the edit.
        preferred: Vec<f64>,
        deltas: Vec<f64>,
        scale: f64,
    }
    let edit = |node: &GridNode, axis: Axis| -> Option<Edit> {
        let previous = old.get(&axis_key(axis, node))?;
        let (NodeData::Branch(children), NodeData::Branch(preferred), NodeData::Branch(displayed)) =
            (&node.data, &previous.intent.data, &previous.displayed.data)
        else {
            return None;
        };
        let total: f64 = preferred.iter().map(|c| c.size.unwrap_or(1.)).sum();
        let display_total: f64 = displayed.iter().map(|c| if visible(c) { c.size.unwrap_or(0.) } else { 0. }).sum();
        let display_total = if display_total == 0. { total } else { display_total };
        let deltas: Vec<f64> = children
            .iter()
            .enumerate()
            .map(|(i, child)| match displayed.get(i) {
                Some(shown) if !viewport_changed && visible(child) && visible(shown) => {
                    (child.size.unwrap_or(0.) - shown.size.unwrap_or(0.)) * total / display_total
                }
                _ => 0.,
            })
            .collect();
        fn full_minimum(node: &GridNode, split: Axis, axis: Axis) -> f64 {
            match &node.data {
                NodeData::Leaf(_) => axis.minimum(),
                NodeData::Branch(children) if split == axis => children.iter().map(|c| full_minimum(c, split.other(), axis)).sum(),
                NodeData::Branch(children) => children.iter().map(|c| full_minimum(c, split.other(), axis)).fold(0., f64::max),
            }
        }
        let scale = deltas
            .iter()
            .enumerate()
            .map(|(i, delta)| {
                if *delta < -1. {
                    let size = preferred.get(i).and_then(|p| p.size).unwrap_or(1.);
                    let min = preferred.get(i).map_or(0., |p| full_minimum(p, axis.other(), axis));
                    ((size - min * total / display_total) / -delta).max(0.)
                } else {
                    1.
                }
            })
            .fold(1., f64::min);
        Some(Edit { preferred: preferred.iter().map(|p| p.size.unwrap_or(1.)).collect(), deltas, scale })
    };
    // Clamp the entire edit once: independent inner and outer clamps would
    // move the opposite edge.
    fn limit(node: &GridNode, axis: Axis, edit: &dyn Fn(&GridNode, Axis) -> Option<Edit>) -> f64 {
        let own = edit(node, axis).map_or(1., |e| e.scale);
        node.children().iter().map(|child| limit(child, axis.other(), edit)).fold(own, f64::min)
    }
    let scale = limit(&after.grid.root, axis_of(after), &edit);
    fn walk(
        node: &GridNode,
        axis: Axis,
        scale: f64,
        edit: &dyn Fn(&GridNode, Axis) -> Option<Edit>,
        old_size: &dyn Fn(Axis, &GridNode) -> Option<Option<f64>>,
        panels: &Panels,
    ) -> GridNode {
        let NodeData::Branch(children) = &node.data else { return node.clone() };
        let change = edit(node, axis);
        let mut data: Vec<GridNode> = children.iter().map(|c| walk(c, axis.other(), scale, edit, old_size, panels)).collect();
        if let Some(change) = change {
            let changed = change.deltas.iter().any(|d| d.abs() > 1.);
            for (i, child) in data.iter_mut().enumerate() {
                let preferred = change.preferred.get(i).copied().unwrap_or(1.);
                child.size = Some(preferred + if changed { change.deltas[i] * scale } else { 0. });
            }
        } else {
            // A topology edit is deliberate. Keep hidden slots without
            // double-counting their allocation.
            let shown: Vec<bool> = data.iter().map(visible).collect();
            for i in 0..data.len() {
                if shown[i] {
                    continue;
                }
                if let Some(saved) = old_size(axis.other(), &data[i]) {
                    data[i].size = saved.or(data[i].size);
                }
                let reserved = data[i].size.unwrap_or(0.);
                let takers = lenders(panels, &data, &shown, i);
                for &j in &takers {
                    data[j].size = Some((data[j].size.unwrap_or(1.) - reserved / takers.len() as f64).max(1.));
                }
            }
        }
        GridNode { data: NodeData::Branch(data), ..node.clone() }
    }
    let old_size = |axis: Axis, node: &GridNode| old.get(&axis_key(axis, node)).map(|o| o.intent.size);
    let mut out = after.clone();
    out.grid.root = walk(&after.grid.root, axis_of(after), scale, &edit, &old_size, &after.panels);
    out
}

/// `alignSizing`: the remembered sizes made to agree with the layout on
/// screen when they drifted apart. Planning a divider drag from drifted
/// sizes made the pane jump to them as soon as it moved (Electron,
/// 2026-10-02). The difference counts as a resize, so hidden panes keep
/// their remembered sizes.
pub fn align_sizing(intent: &Layout, layout: &Layout) -> Layout {
    let projected = project_sizing(intent, layout.grid.width, layout.grid.height);
    let want = group_bounds(layout);
    let have = group_bounds(&projected);
    let drifted = want.iter().any(|(id, rect)| {
        if rect.width <= 0. || rect.height <= 0. {
            return false;
        }
        match have.get(id) {
            None => true,
            Some(other) => {
                (other.x - rect.x).abs() > 1.
                    || (other.y - rect.y).abs() > 1.
                    || (other.width - rect.width).abs() > 1.
                    || (other.height - rect.height).abs() > 1.
            }
        }
    });
    if drifted { reconcile_sizing(intent, &projected, layout) } else { intent.clone() }
}

/// `projectSizing` at the intent's own size.
pub fn project(intent: &Layout) -> Layout {
    project_sizing(intent, intent.grid.width, intent.grid.height)
}
