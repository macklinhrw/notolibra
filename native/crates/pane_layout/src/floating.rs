//! Floating groups, and where they dock again.
//!
//! A group can float over the split tree, as a Hyprland window floats over
//! the tiled ones: a pane taken out whole (its space goes as closing it
//! would), or one tab taken out of its group into a group of its own.
//!
//! Docking puts it back where it was. That place is remembered by what was
//! around it, never by tree position, so it survives the layout changing
//! meanwhile (as a CRDT names an insertion by its neighbour, not an index):
//!
//! - A **tab** remembers its neighbours in its group, nearest first. It
//!   rejoins the group holding the nearest one still open, beside it,
//!   wherever that group now is.
//! - A **pane** remembers, at each level of the tree from its own split up
//!   to the root, the panes on either side and the share of the split it
//!   had. It docks beside the first of those still open: beside the largest
//!   part of the tree made only of their groups, on the side it was on, at
//!   that share.
//!
//! A tab whose group is gone falls back to where its group was. When
//! nothing remembered is left, [`plan_dock_back`] answers `None` and the
//! workspace docks the group where a new tab would open ([`dock_into`]).

use crate::geometry::{self, Axis, Body, Bounds, ClosePolicy, DockPlan, Edge, Node, Position};
use crate::layout::{FloatingGroup, Grid, GridNode, Group, Layout, MAX_FLOATING, MinimizedGroup, NodeData};
use crate::{MIN_HEIGHT, MIN_WIDTH};
use serde_json::{Value, json};

/// One remembered neighbour of a docked pane: dock on `edge` of the part of
/// the tree holding `panes`, taking `share` of its length.
#[derive(Clone, Debug, PartialEq)]
pub struct Side {
    /// Pane ids, nearest the floated pane first.
    pub panes: Vec<String>,
    pub edge: Edge,
    pub share: f64,
}

/// Where a floating group docks.
#[derive(Clone, Debug, PartialEq)]
pub struct DockAnchor {
    /// The group it came from: the one it was (a pane), or the one it was a
    /// tab of.
    pub group: String,
    /// It was one tab of `group`.
    pub tab: bool,
    /// A tab's neighbours in its group, nearest first.
    pub before: Vec<String>,
    pub after: Vec<String>,
    /// Where the group sat in the split tree, nearest level first.
    pub sides: Vec<Side>,
}

const MAX_SIDES: usize = 40;
const MAX_PANES: usize = 100;

fn edge_name(edge: Edge) -> &'static str {
    match edge {
        Edge::Left => "left",
        Edge::Right => "right",
        Edge::Top => "top",
        Edge::Bottom => "bottom",
    }
}

fn parse_edge(name: &str) -> Option<Edge> {
    Some(match name {
        "left" => Edge::Left,
        "right" => Edge::Right,
        "top" => Edge::Top,
        "bottom" => Edge::Bottom,
        _ => return None,
    })
}

fn strings(value: Option<&Value>) -> Option<Vec<String>> {
    let list = match value {
        None => return Some(Vec::new()),
        Some(value) => value.as_array()?,
    };
    if list.len() > MAX_PANES {
        return None;
    }
    list.iter().map(|v| v.as_str().map(str::to_owned)).collect()
}

impl DockAnchor {
    pub fn to_value(&self) -> Value {
        json!({
            "group": self.group,
            "tab": self.tab,
            "before": self.before,
            "after": self.after,
            "sides": self.sides.iter().map(|side| json!({ "panes": side.panes, "edge": edge_name(side.edge), "share": side.share })).collect::<Vec<_>>(),
        })
    }

    /// A saved anchor; anything unreadable gives none, and the group docks
    /// where a new tab would.
    pub fn parse(value: &Value) -> Option<DockAnchor> {
        let raw_sides = value.get("sides").and_then(Value::as_array).cloned().unwrap_or_default();
        if raw_sides.len() > MAX_SIDES {
            return None;
        }
        let sides = raw_sides
            .iter()
            .map(|side| {
                let share = side.get("share")?.as_f64().filter(|s| s.is_finite() && *s > 0. && *s < 1.)?;
                Some(Side { panes: strings(side.get("panes"))?, edge: parse_edge(side.get("edge")?.as_str()?)?, share })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(DockAnchor {
            group: value.get("group")?.as_str()?.to_owned(),
            tab: value.get("tab").and_then(Value::as_bool).unwrap_or(false),
            before: strings(value.get("before"))?,
            after: strings(value.get("after"))?,
            sides,
        })
    }
}

/// The child indices from `node` down to the leaf `id`.
fn leaf_path(node: &Node, id: &str) -> Option<Vec<usize>> {
    match &node.body {
        Body::Group(group) => (group.id == id).then(Vec::new),
        Body::Split { children, .. } => children.iter().enumerate().find_map(|(i, child)| {
            let mut path = leaf_path(child, id)?;
            path.insert(0, i);
            Some(path)
        }),
    }
}

fn node_at<'a>(node: &'a Node, path: &[usize]) -> &'a Node {
    match (path.split_first(), &node.body) {
        (Some((first, rest)), Body::Split { children, .. }) => node_at(&children[*first], rest),
        _ => node,
    }
}

fn panes_of(node: &Node, nearest_last: bool) -> Vec<String> {
    let mut leaves = node.leaves();
    if nearest_last {
        leaves.reverse();
    }
    leaves.into_iter().filter_map(Node::group).flat_map(|g| g.views.iter().cloned()).take(MAX_PANES).collect()
}

/// Where the leaf `id` sits: at each level from its own split up, the shown
/// sibling before it (it lies on that one's far edge) and after it.
fn sides_of(root: &Node, id: &str) -> Vec<Side> {
    let Some(path) = leaf_path(root, id) else { return Vec::new() };
    let mut sides = Vec::new();
    for depth in (0..path.len()).rev() {
        let parent = node_at(root, &path[..depth]);
        let Body::Split { axis, children } = &parent.body else { continue };
        let index = path[depth];
        let unit = children[index].rect.len(*axis);
        let (trailing, leading) = if *axis == Axis::Width { (Edge::Right, Edge::Left) } else { (Edge::Bottom, Edge::Top) };
        let share = |other: &Node| {
            let total = unit + other.rect.len(*axis);
            if total > 0. { (unit / total).clamp(0.05, 0.95) } else { 0.5 }
        };
        if let Some(before) = children[..index].iter().rev().find(|c| c.shown()) {
            sides.push(Side { panes: panes_of(before, true), edge: trailing, share: share(before) });
        }
        if let Some(after) = children[index + 1..].iter().find(|c| c.shown()) {
            sides.push(Side { panes: panes_of(after, false), edge: leading, share: share(after) });
        }
    }
    sides.truncate(MAX_SIDES);
    sides
}

fn empty_tree(layout: &Layout) -> Layout {
    Layout {
        grid: Grid {
            root: GridNode { size: layout.grid.root.size, visible: true, data: NodeData::Branch(Vec::new()) },
            ..layout.grid.clone()
        },
        active_group: None,
        ..layout.clone()
    }
}

/// Floats the tiled group `id` at `bounds`. Its space goes as closing it
/// would: to `origin`, the group it was split from, else a neighbour.
pub fn float_group(layout: &Layout, id: &str, bounds: Bounds, origin: Option<&str>) -> Option<Layout> {
    if layout.floating.len() >= MAX_FLOATING {
        return None;
    }
    lift_group(layout, id, bounds, origin)
}

/// [`float_group`] without the limit (minimizing passes through it).
fn lift_group(layout: &Layout, id: &str, bounds: Bounds, origin: Option<&str>) -> Option<Layout> {
    let root = geometry::tree(layout);
    let group = root.leaves().into_iter().find_map(|leaf| leaf.group().filter(|g| g.id == id))?.clone();
    let sides = sides_of(&root, id);
    let policy = ClosePolicy { origin, fixed: geometry::tool_groups(layout, &root) };
    let mut next = match geometry::remove_group(root, id, None, Some(&policy)) {
        Some(remaining) => geometry::save(layout, remaining, None),
        None => empty_tree(layout),
    };
    let anchor = DockAnchor { group: id.to_owned(), tab: false, before: Vec::new(), after: Vec::new(), sides };
    next.floating.push(FloatingGroup { group, bounds, anchor: Some(anchor) });
    next.active_group = Some(id.to_owned());
    Some(next)
}

/// Floats one tab, `pane`, of a group holding others, as the group `new_id`
/// at `bounds`. `None` for a tab alone in its group: float the group.
pub fn float_tab(layout: &Layout, pane: &str, new_id: &str, bounds: Bounds) -> Option<Layout> {
    if layout.floating.len() >= MAX_FLOATING {
        return None;
    }
    lift_tab(layout, pane, new_id, bounds)
}

/// [`float_tab`] without the limit (minimizing passes through it).
fn lift_tab(layout: &Layout, pane: &str, new_id: &str, bounds: Bounds) -> Option<Layout> {
    if layout.group(new_id).is_some() || layout.minimized_group(new_id).is_some() {
        return None;
    }
    let group = layout.group_of(pane)?.clone();
    if group.views.len() < 2 {
        return None;
    }
    let index = group.views.iter().position(|v| v == pane)?;
    let sides = match layout.floating(&group.id) {
        // A tab of a floating group docks back into it, else where it docks.
        Some(floating) => floating.anchor.as_ref().map(|a| a.sides.clone()).unwrap_or_default(),
        None => sides_of(&geometry::tree(layout), &group.id),
    };
    let anchor = DockAnchor {
        group: group.id.clone(),
        tab: true,
        before: group.views[..index].iter().rev().cloned().collect(),
        after: group.views[index + 1..].to_vec(),
        sides,
    };
    let mut next = layout.clone();
    let source = next.group_mut(&group.id)?;
    source.views.remove(index);
    if source.active_view.as_deref() == Some(pane) {
        source.active_view = source.views.get(index.saturating_sub(1)).cloned();
    }
    let floated = Group { id: new_id.to_owned(), views: vec![pane.to_owned()], active_view: Some(pane.to_owned()) };
    next.floating.push(FloatingGroup { group: floated, bounds, anchor: Some(anchor) });
    next.active_group = Some(new_id.to_owned());
    Some(next)
}

/// A docked floating group: the layout, and for a group placed in the tree,
/// the rectangle it lands in.
#[derive(Clone, Debug, PartialEq)]
pub struct Docked {
    pub layout: Layout,
    /// The group the floated tabs are now in.
    pub group: String,
    pub bounds: Option<Bounds>,
}

/// The layout without the floating group `id`, and that group.
fn lift(layout: &Layout, id: &str) -> Option<(Layout, FloatingGroup)> {
    let index = layout.floating.iter().position(|f| f.group.id == id)?;
    let mut base = layout.clone();
    let floating = base.floating.remove(index);
    Some((base, floating))
}

/// Puts `views` into `target`'s tabs at `index` (else the end), showing `active`.
fn join(mut base: Layout, target: &str, index: Option<usize>, views: &[String], active: Option<String>) -> Option<Docked> {
    let group = base.group_mut(target)?;
    let at = index.unwrap_or(group.views.len()).min(group.views.len());
    group.views.splice(at..at, views.iter().cloned());
    group.active_view = active.or_else(|| views.first().cloned());
    base.active_group = Some(target.to_owned());
    let bounds = geometry::group_bounds(&base).get(target).copied();
    Some(Docked { layout: base, group: target.to_owned(), bounds })
}

/// The path of the part of the tree to dock beside for `panes`: from the
/// group holding the nearest one still open, up while every group in the
/// larger part holds one of them.
fn target_path(root: &Node, panes: &[String]) -> Option<Vec<usize>> {
    let member = |group: &Group| group.views.iter().any(|v| panes.contains(v));
    let first = panes.iter().find_map(|pane| {
        root.leaves().into_iter().find_map(|leaf| leaf.group().filter(|g| g.views.contains(pane)).map(|g| g.id.clone()))
    })?;
    let mut path = leaf_path(root, &first)?;
    while !path.is_empty() {
        let parent = node_at(root, &path[..path.len() - 1]);
        if parent.leaves().iter().all(|leaf| leaf.group().is_some_and(member)) {
            path.pop();
        } else {
            break;
        }
    }
    Some(path)
}

/// Splits the node at `path`, putting `leaf` on its `edge` with `share` of
/// its length. `None` when either part would be under the minimum size.
fn insert_beside(root: Node, path: &[usize], edge: Edge, group: Group, share: f64) -> Option<(Node, Bounds)> {
    fn rebuild(node: Node, path: &[usize], f: &mut Option<impl FnOnce(Node) -> Option<(Node, Bounds)>>) -> Option<(Node, Option<Bounds>)> {
        let Some((first, rest)) = path.split_first() else {
            let (node, bounds) = f.take()?(node)?;
            return Some((node, Some(bounds)));
        };
        let Node { rect, hidden_size, body } = node;
        let Body::Split { axis, mut children } = body else { return None };
        let child = children.remove(*first);
        let (child, bounds) = rebuild(child, rest, f)?;
        children.insert(*first, child);
        Some((Node { rect, hidden_size, body: Body::Split { axis, children } }, bounds))
    }
    let axis = geometry::axis_for(edge);
    let minimum = axis.minimum();
    let mut f = Some(move |mut target: Node| {
        let rect = target.rect;
        let total = rect.len(axis);
        if !target.shown() || total < 2. * minimum {
            return None;
        }
        let length = (total * share).clamp(minimum, total - minimum);
        let start = edge.leading();
        let new_rect = rect.with_len(axis, length).with_start(axis, rect.start(axis) + if start { 0. } else { total - length });
        geometry::resize(
            &mut target,
            rect.with_len(axis, total - length).with_start(axis, rect.start(axis) + if start { length } else { 0. }),
        );
        let leaf = Node { rect: new_rect, hidden_size: None, body: Body::Group(group) };
        let children = if start { vec![leaf, target] } else { vec![target, leaf] };
        Some((Node { rect, hidden_size: None, body: Body::Split { axis, children } }, new_rect))
    });
    let (root, bounds) = rebuild(root, path, &mut f)?;
    Some((geometry::compact(root), bounds?))
}

/// Puts `group` beside the node at `path` as a sibling in its parent split
/// (along `edge`'s axis), at the length that restores its old proportion
/// to that node, the children with room to spare making it, in proportion
/// to what they can spare.
/// For when the node itself is too small to split. `None` without such a
/// parent or room.
fn insert_sibling(root: Node, path: &[usize], edge: Edge, group: Group, share: f64) -> Option<(Node, Bounds)> {
    let (index, parent_path) = path.split_last()?;
    let axis = geometry::axis_for(edge);
    if !matches!(&node_at(&root, parent_path).body, Body::Split { axis: own, .. } if *own == axis) {
        return None;
    }
    let minimum = axis.minimum();
    let index = *index;
    let mut f = Some(move |parent: Node| {
        let Node { rect, hidden_size, body } = parent;
        let Body::Split { axis, mut children } = body else { return None };
        let total = rect.len(axis);
        let spare = |child: &Node| if child.shown() { (child.rect.len(axis) - minimum).max(0.) } else { 0. };
        let room: f64 = children.iter().map(spare).sum();
        let wanted = children[index].rect.len(axis) * share / (1. - share);
        let length = wanted.min(total * 0.6).min(room).max(minimum);
        if length > room {
            return None;
        }
        for child in &mut children {
            let r = child.rect;
            let give = length * spare(child) / room;
            geometry::resize(child, r.with_len(axis, r.len(axis) - give));
        }
        let at = if edge.leading() { index } else { index + 1 };
        let leaf = Node { rect: rect.with_len(axis, length), hidden_size: None, body: Body::Group(group) };
        children.insert(at, leaf);
        let mut node = Node { rect, hidden_size, body: Body::Split { axis, children } };
        geometry::reposition(&mut node);
        let Body::Split { children, .. } = &node.body else { return None };
        let bounds = children[at].rect;
        Some((node, bounds))
    });
    fn rebuild(node: Node, path: &[usize], f: &mut Option<impl FnOnce(Node) -> Option<(Node, Bounds)>>) -> Option<(Node, Option<Bounds>)> {
        let Some((first, rest)) = path.split_first() else {
            let (node, bounds) = f.take()?(node)?;
            return Some((node, Some(bounds)));
        };
        let Node { rect, hidden_size, body } = node;
        let Body::Split { axis, mut children } = body else { return None };
        let child = children.remove(*first);
        let (child, bounds) = rebuild(child, rest, f)?;
        children.insert(*first, child);
        Some((Node { rect, hidden_size, body: Body::Split { axis, children } }, bounds))
    }
    let (root, bounds) = rebuild(root, parent_path, &mut f)?;
    Some((geometry::compact(root), bounds?))
}

/// Docks the floating group `id` back where it came from (see the module
/// notes). `None` when nothing it remembers is left in the layout.
pub fn plan_dock_back(layout: &Layout, id: &str) -> Option<Docked> {
    let (base, floating) = lift(layout, id)?;
    let anchor = floating.anchor.clone()?;
    let FloatingGroup { group, .. } = floating;
    if anchor.tab {
        let find = |pane: &String| base.group_of(pane).map(|g| (g.id.clone(), g.views.iter().position(|v| v == pane).unwrap_or(0)));
        if let Some((target, at)) = anchor.before.iter().find_map(find) {
            return join(base, &target, Some(at + 1), &group.views, group.active_view.clone());
        }
        if let Some((target, at)) = anchor.after.iter().find_map(find) {
            return join(base, &target, Some(at), &group.views, group.active_view.clone());
        }
        if base.group(&anchor.group).is_some() {
            return join(base, &anchor.group, None, &group.views, group.active_view.clone());
        }
    }
    let root = geometry::tree(&base);
    if root.leaves().iter().all(|leaf| leaf.group().is_none()) {
        return None;
    }
    // It keeps its id unless a group took it meanwhile.
    let mut group = group;
    if base.group(&group.id).is_some() {
        let mut fresh = format!("dock-{}", group.id);
        while base.group(&fresh).is_some() {
            fresh = format!("dock-{fresh}");
        }
        group.id = fresh;
    }
    for side in &anchor.sides {
        let Some(path) = target_path(&root, &side.panes) else { continue };
        // Splitting the neighbour restores the space it took; one grown too
        // small to split makes room with its row instead.
        let placed = [
            insert_beside(root.clone(), &path, side.edge, group.clone(), side.share),
            insert_sibling(root.clone(), &path, side.edge, group.clone(), side.share),
        ];
        for (next, bounds) in placed.into_iter().flatten() {
            let too_small =
                next.leaves().iter().any(|node| node.shown() && (node.rect.width < MIN_WIDTH - 0.5 || node.rect.height < MIN_HEIGHT - 0.5));
            if too_small {
                continue;
            }
            let layout = geometry::save(&base, next, Some(group.id.clone()));
            return Some(Docked { layout, group: group.id, bounds: Some(bounds) });
        }
    }
    None
}

/// Docks the floating group `id` where a new tab opens: as tabs of `target`,
/// or as the whole tree when the tree is empty (`target` `None`).
pub fn dock_into(layout: &Layout, id: &str, target: Option<&str>) -> Option<Docked> {
    let (mut base, floating) = lift(layout, id)?;
    let group = floating.group;
    match target {
        Some(target) if base.tiled_groups().iter().any(|g| g.id == target) => {
            join(base, target, None, &group.views, group.active_view.clone())
        }
        Some(_) => None,
        None => {
            if !base.tiled_groups().is_empty() {
                return None;
            }
            let id = group.id.clone();
            base.grid.root = GridNode::branch(base.grid.height, vec![GridNode::leaf(group, base.grid.width)]);
            base.grid.orientation = crate::layout::Orientation::Horizontal;
            base.active_group = Some(id.clone());
            let bounds = Some(Bounds::new(0., 0., base.grid.width, base.grid.height));
            Some(Docked { layout: base, group: id, bounds })
        }
    }
}

/// Removes `pane` from its floating group; an emptied group goes. A closed
/// active tab is replaced by `active_view` when it is there, else its left
/// neighbour. Unchanged when the pane doesn't float.
pub fn close_floating(layout: &Layout, pane: &str, active_view: Option<&str>) -> Layout {
    let mut next = layout.clone();
    // A minimized tab closes out of sight; an emptied group goes.
    if let Some(index) = next.minimized.iter().position(|m| m.group.views.iter().any(|v| v == pane)) {
        next.panels.remove(pane);
        let group = &mut next.minimized[index].group;
        group.views.retain(|v| v != pane);
        if group.active_view.as_deref() == Some(pane) {
            group.active_view = group.views.first().cloned();
        }
        if group.views.is_empty() {
            next.minimized.remove(index);
        }
        return next;
    }
    let Some(index) = next.floating.iter().position(|f| f.group.views.iter().any(|v| v == pane)) else { return next };
    next.panels.remove(pane);
    let group = &mut next.floating[index].group;
    let at = group.views.iter().position(|v| v == pane).unwrap_or(0);
    group.views.remove(at);
    if group.active_view.as_deref() == Some(pane) {
        group.active_view = match active_view.filter(|preferred| group.views.iter().any(|v| v == preferred)) {
            Some(preferred) => Some(preferred.to_owned()),
            None => group.views.get(at.saturating_sub(1)).cloned(),
        };
    }
    if group.views.is_empty() {
        let id = next.floating.remove(index).group.id;
        if next.active_group.as_deref() == Some(id.as_str()) {
            next.active_group =
                next.floating.last().map(|f| f.group.id.clone()).or_else(|| next.tiled_groups().first().map(|g| g.id.clone()));
        }
    }
    next
}

/// `planReorder` within a floating group.
pub(crate) fn plan_reorder(layout: &Layout, group_id: &str, panel: &str, index: usize) -> Option<DockPlan> {
    let mut next = layout.clone();
    let floating = next.floating_mut(group_id)?;
    let bounds = floating.bounds;
    let group = &mut floating.group;
    let from = group.views.iter().position(|v| v == panel)?;
    let wanted = if index > from { index as isize - 1 } else { index as isize };
    let to = wanted.clamp(0, group.views.len() as isize - 1) as usize;
    if to == from {
        return None;
    }
    let moved = group.views.remove(from);
    group.views.insert(to, moved);
    group.active_view = Some(panel.to_owned());
    next.active_group = Some(group_id.to_owned());
    Some(DockPlan { layout: next, bounds, panel_ids: vec![panel.to_owned()], displaced: None, group: group_id.to_owned() })
}

/// [`geometry::plan_dock`] when groups float: into a floating group's tabs,
/// or out of a floating group into the tree.
pub(crate) fn plan_dock(
    layout: &Layout,
    source_id: &str,
    panel: Option<&str>,
    target_id: Option<&str>,
    position: Position,
    index: Option<usize>,
) -> Option<DockPlan> {
    if let Some(target) = target_id.filter(|t| layout.is_floating(t)) {
        return if position == Position::Center { into_floating(layout, source_id, panel, target, index) } else { None };
    }
    if layout.is_floating(source_id) {
        return through_tree(layout, source_id, |tiled| geometry::plan_dock_tiled(tiled, source_id, panel, target_id, position, index));
    }
    geometry::plan_dock_tiled(layout, source_id, panel, target_id, position, index)
}

/// Moves a tab (or a whole group's tabs) into the floating group `target`
/// at `index`.
fn into_floating(layout: &Layout, source_id: &str, panel: Option<&str>, target: &str, index: Option<usize>) -> Option<DockPlan> {
    if source_id == target {
        return None;
    }
    let source = layout.group(source_id)?;
    let ids: Vec<String> = match panel {
        Some(panel) => source.views.iter().filter(|v| *v == panel).cloned().collect(),
        None => source.views.clone(),
    };
    let active = panel.map(str::to_owned).or_else(|| source.active_view.clone())?;
    if ids.is_empty() {
        return None;
    }
    // The tabs leave their group: a floating one keeps the rest or goes; a
    // tiled one emptied gives up its space as a merge does.
    let mut next = layout.clone();
    if source.views.len() == ids.len() {
        if let Some(at) = next.floating.iter().position(|f| f.group.id == source_id) {
            next.floating.remove(at);
        } else {
            let root = geometry::remove_group(geometry::tree(&next), source_id, None, None);
            next = match root {
                Some(root) => geometry::save(&next, root, None),
                None => empty_tree(&next),
            };
        }
    } else {
        let group = next.group_mut(source_id)?;
        group.views.retain(|v| !ids.contains(v));
        if group.active_view.as_ref().is_some_and(|a| ids.contains(a)) {
            group.active_view = group.views.first().cloned();
        }
    }
    let floating = next.floating_mut(target)?;
    let bounds = floating.bounds;
    let group = &mut floating.group;
    let at = index.unwrap_or(group.views.len()).min(group.views.len());
    group.views.splice(at..at, ids.iter().cloned());
    group.active_view = Some(active);
    next.active_group = Some(target.to_owned());
    Some(DockPlan { layout: next, bounds, panel_ids: ids, displaced: None, group: target.to_owned() })
}

/// Runs a tree plan with the floating group `source_id` standing in the
/// tree as a hidden pane (no area, so its leaving moves nothing). What is
/// left of it afterwards floats again where it was.
pub(crate) fn through_tree(layout: &Layout, source_id: &str, plan: impl FnOnce(&Layout) -> Option<DockPlan>) -> Option<DockPlan> {
    let index = layout.floating.iter().position(|f| f.group.id == source_id)?;
    if layout.tiled_groups().is_empty() {
        return None;
    }
    let mut tiled = layout.clone();
    let floating = tiled.floating.remove(index);
    let NodeData::Branch(children) = &mut tiled.grid.root.data else { return None };
    children.push(GridNode { size: Some(0.), visible: false, data: NodeData::Leaf(floating.group.clone()) });
    let mut planned = plan(&tiled)?;
    let root = geometry::tree(&planned.layout);
    // The stand-in, still hidden; a whole group placed keeps its id, shown.
    let left = root.leaves().into_iter().filter(|leaf| !leaf.shown()).find_map(|leaf| leaf.group().filter(|g| g.id == source_id)).cloned();
    if let Some(left) = left {
        let root = geometry::remove_group(root, source_id, None, None)?;
        let active = planned.layout.active_group.clone();
        planned.layout = geometry::save(&planned.layout, root, active);
        let at = index.min(planned.layout.floating.len());
        planned.layout.floating.insert(at, FloatingGroup { group: left, ..floating });
    }
    Some(planned)
}

/// Minimizes `pane`'s tab, or (`whole`, or a tab alone in its group) its
/// whole group, out of sight. It is remembered as floating is: a tab by its
/// neighbours, a tiled group by its place in the tree, a floating group by
/// its rectangle. A tab taken from a group becomes the group `new_id`.
pub fn minimize(layout: &Layout, pane: &str, whole: bool, new_id: &str) -> Option<Layout> {
    let group = layout.group_of(pane)?.clone();
    let alone = whole || group.views.len() == 1;
    let (mut next, id, keep_bounds) = if alone {
        if layout.is_floating(&group.id) {
            (layout.clone(), group.id.clone(), true)
        } else {
            (lift_group(layout, &group.id, Bounds::new(0., 0., 1., 1.), None)?, group.id.clone(), false)
        }
    } else {
        (lift_tab(layout, pane, new_id, Bounds::new(0., 0., 1., 1.))?, new_id.to_owned(), false)
    };
    let index = next.floating.iter().position(|f| f.group.id == id)?;
    let floating = next.floating.remove(index);
    next.minimized.push(MinimizedGroup { group: floating.group, bounds: keep_bounds.then_some(floating.bounds), anchor: floating.anchor });
    if next.active_group.as_deref() == Some(id.as_str()) || next.active_group.is_none() {
        next.active_group = next.floating.last().map(|f| f.group.id.clone()).or_else(|| next.tiled_groups().first().map(|g| g.id.clone()));
    }
    Some(next)
}

/// Brings the minimized group `id` back as a floating group: where it
/// floated, or (`false`) for the caller to dock back where it was
/// ([`plan_dock_back`], else [`dock_into`]), at `fallback` meanwhile.
pub fn unminimize(layout: &Layout, id: &str, fallback: Bounds) -> Option<(Layout, bool)> {
    let index = layout.minimized.iter().position(|m| m.group.id == id)?;
    let mut next = layout.clone();
    let minimized = next.minimized.remove(index);
    let floats = minimized.bounds.is_some();
    next.floating.push(FloatingGroup { group: minimized.group, bounds: minimized.bounds.unwrap_or(fallback), anchor: minimized.anchor });
    next.active_group = Some(id.to_owned());
    Some((next, floats))
}

/// Raises the floating group `id` above the others. Whether it moved./// Raises the floating group `id` above the others. Whether it moved.
pub fn raise(layout: &mut Layout, id: &str) -> bool {
    let Some(index) = layout.floating.iter().position(|f| f.group.id == id) else { return false };
    if index + 1 == layout.floating.len() {
        return false;
    }
    let floating = layout.floating.remove(index);
    layout.floating.push(floating);
    true
}

/// A floating rectangle kept usable inside a `width` × `height` workspace:
/// at least the minimum pane size, at most the workspace, wholly inside it.
pub fn clamp_bounds(bounds: Bounds, width: f64, height: f64) -> Bounds {
    let w = bounds.width.max(MIN_WIDTH).min(width.max(MIN_WIDTH));
    let h = bounds.height.max(MIN_HEIGHT).min(height.max(MIN_HEIGHT));
    let x = bounds.x.min(width - w).max(0.);
    let y = bounds.y.min(height - h).max(0.);
    Bounds::new(x, y, w, h)
}

/// Where a group floated from `from` first goes in a `width` × `height`
/// workspace: `scale` of its size (at most 3/4 of the workspace), centred
/// where it was and nudged down and right, so it visibly lifts off.
pub fn initial_bounds(from: Bounds, scale: f64, width: f64, height: f64) -> Bounds {
    let w = (from.width * scale).min(width * 0.75).max(MIN_WIDTH.max(360.).min(width));
    let h = (from.height * scale).min(height * 0.75).max(MIN_HEIGHT.max(260.).min(height));
    let x = from.x + (from.width - w) / 2. + 24.;
    let y = from.y + (from.height - h) / 2. + 24.;
    clamp_bounds(Bounds::new(x, y, w, h), width, height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{PaneDescriptor, decode_layout, encode_layout};

    fn layout(value: Value) -> Layout {
        Layout::from_value_unchecked(&value).unwrap()
    }
    fn panel(id: &str) -> (String, Value) {
        (id.to_owned(), json!({ "id": id, "params": { "pane": PaneDescriptor::note(&format!("{id}.md"), true).to_value() } }))
    }
    fn leaf(id: &str, views: &[&str], size: f64) -> Value {
        json!({ "type": "leaf", "data": { "id": id, "views": views, "activeView": views[0] }, "size": size })
    }
    /// Three columns, A | B | C, 300 wide each, the middle one split B over D.
    fn three_columns() -> Layout {
        let panels: serde_json::Map<String, Value> = ["a", "a2", "b", "c", "d"].iter().map(|id| panel(id)).collect();
        layout(json!({
            "panels": panels,
            "grid": { "root": { "type": "branch", "data": [
                leaf("A", &["a", "a2"], 300.),
                { "type": "branch", "size": 300, "data": [leaf("B", &["b"], 400.), leaf("D", &["d"], 400.)] },
                leaf("C", &["c"], 300.),
            ] }, "width": 900, "height": 800, "orientation": "HORIZONTAL" },
            "activeGroup": "A",
        }))
    }
    fn columns(layout: &Layout) -> Vec<Vec<String>> {
        layout.grid.root.children().iter().map(|c| c.groups().iter().map(|g| g.id.clone()).collect()).collect()
    }

    #[test]
    fn a_floated_pane_docks_back_into_its_place() {
        let start = three_columns();
        let floated = float_group(&start, "C", Bounds::new(100., 100., 400., 300.), None).unwrap();
        assert_eq!(columns(&floated), [vec!["A"], vec!["B", "D"]]);
        assert!(floated.is_floating("C"));
        assert_eq!(floated.active_group.as_deref(), Some("C"));
        let docked = plan_dock_back(&floated, "C").unwrap();
        assert_eq!(columns(&docked.layout), [vec!["A"], vec!["B", "D"], vec!["C"]]);
        assert!(docked.layout.floating.is_empty());
        // Its old width, a third.
        let bounds = docked.bounds.unwrap();
        assert!((bounds.width - 300.).abs() < 1., "{bounds:?}");
    }

    #[test]
    fn a_floated_pane_follows_its_neighbours_when_the_layout_changes() {
        // D floats out from under B; B then swaps to the far left.
        let floated = float_group(&three_columns(), "D", Bounds::new(0., 0., 300., 300.), None).unwrap();
        assert_eq!(columns(&floated), [vec!["A"], vec!["B"], vec!["C"]]);
        let moved = geometry::plan_swap(&floated, "B", "A").unwrap().layout;
        assert_eq!(columns(&moved), [vec!["B"], vec!["A"], vec!["C"]]);
        let docked = plan_dock_back(&moved, "D").unwrap().layout;
        // Under B again, wherever B is.
        assert_eq!(columns(&docked), [vec!["B", "D"], vec!["A"], vec!["C"]]);
    }

    #[test]
    fn a_pane_whose_near_neighbour_closed_docks_beside_the_next_one() {
        let floated = float_group(&three_columns(), "D", Bounds::new(0., 0., 300., 300.), None).unwrap();
        // B, above it, closes; it goes beside its column's neighbours instead.
        let closed = geometry::close_geometry(&floated, "b", None, None);
        assert_eq!(columns(&closed), [vec!["A"], vec!["C"]]);
        let docked = plan_dock_back(&closed, "D").unwrap().layout;
        assert_eq!(columns(&docked), [vec!["A"], vec!["D"], vec!["C"]]);
    }

    #[test]
    fn beside_a_neighbour_too_narrow_to_split_it_makes_room_in_the_row() {
        // B is 200 wide between A and C. C floats, its space going to A (as
        // if split from it): B is too narrow to split, so C goes right of
        // it, A making the room.
        let panels: serde_json::Map<String, Value> = ["a", "b", "c"].iter().map(|id| panel(id)).collect();
        let start = layout(json!({
            "panels": panels,
            "grid": { "root": { "type": "branch", "data": [leaf("A", &["a"], 400.), leaf("B", &["b"], 200.), leaf("C", &["c"], 300.)] },
                "width": 900, "height": 800, "orientation": "HORIZONTAL" },
        }));
        let floated = float_group(&start, "C", Bounds::new(0., 0., 300., 300.), Some("A")).unwrap();
        let narrow = geometry::group_bounds(&floated)["B"].width;
        assert!(narrow < 2. * MIN_WIDTH, "{narrow}");
        let docked = plan_dock_back(&floated, "C").unwrap();
        assert_eq!(columns(&docked.layout), [vec!["A"], vec!["B"], vec!["C"]]);
        let widths = geometry::group_bounds(&docked.layout);
        // Each gives in proportion to what it can spare: B little.
        assert!(widths["B"].width >= MIN_WIDTH - 0.5 && widths["B"].width <= narrow, "{widths:?}");
        assert!((widths["C"].width - 300.).abs() < 1., "{widths:?}");
    }

    #[test]
    fn nothing_remembered_left_docks_nowhere() {
        let mut floated = float_group(&three_columns(), "C", Bounds::new(0., 0., 300., 300.), None).unwrap();
        for pane in ["a", "a2", "b", "d"] {
            floated = geometry::close_geometry(&floated, pane, None, None);
        }
        assert!(floated.tiled_groups().is_empty());
        assert!(plan_dock_back(&floated, "C").is_none());
        // Where a new tab opens: here, the empty tree.
        let docked = dock_into(&floated, "C", None).unwrap().layout;
        assert_eq!(columns(&docked), [vec!["C"]]);
    }

    #[test]
    fn a_floated_tab_rejoins_its_neighbour_wherever_it_went() {
        let start = three_columns();
        let floated = float_tab(&start, "a2", "F", Bounds::new(0., 0., 300., 300.)).unwrap();
        assert_eq!(floated.group("A").unwrap().views, ["a"]);
        assert_eq!(floated.floating("F").unwrap().group.views, ["a2"]);
        // Back after its left neighbour.
        let docked = plan_dock_back(&floated, "F").unwrap().layout;
        assert_eq!(docked.group("A").unwrap().views, ["a", "a2"]);
        // Its neighbour moves into C: it follows.
        let moved = geometry::plan_dock(&floated, "A", Some("a"), Some("C"), geometry::Position::Center, None).unwrap().layout;
        assert_eq!(moved.group_of("a").unwrap().id, "C");
        let docked = plan_dock_back(&moved, "F").unwrap().layout;
        assert_eq!(docked.group("C").unwrap().views, ["c", "a", "a2"]);
        assert_eq!(docked.group("C").unwrap().active_view.as_deref(), Some("a2"));
    }

    #[test]
    fn a_floated_tab_whose_group_closed_docks_where_the_group_was() {
        let floated = float_tab(&three_columns(), "a2", "F", Bounds::new(0., 0., 300., 300.)).unwrap();
        let closed = geometry::close_geometry(&floated, "a", None, None);
        assert_eq!(columns(&closed), [vec!["B", "D"], vec!["C"]]);
        let docked = plan_dock_back(&closed, "F").unwrap().layout;
        assert_eq!(columns(&docked), [vec!["F"], vec!["B", "D"], vec!["C"]]);
    }

    #[test]
    fn a_lone_tab_floats_as_its_group() {
        assert!(float_tab(&three_columns(), "c", "F", Bounds::new(0., 0., 300., 300.)).is_none());
    }

    #[test]
    fn floating_groups_round_trip_and_are_checked() {
        let floated = float_tab(&three_columns(), "a2", "F", Bounds::new(10., 20., 300., 200.)).unwrap();
        let saved = encode_layout(&floated);
        let decoded = decode_layout(&saved).unwrap();
        assert_eq!(decoded.floating, floated.floating);
        assert_eq!(decoded.active_group.as_deref(), Some("F"));
        // A pane both floating and tiled is refused.
        let mut twice = saved.clone();
        twice["layout"]["floatingGroups"][0]["data"]["views"] = json!(["a"]);
        assert!(decode_layout(&twice).is_none());
        // A floating group's id can't repeat a tiled one.
        let mut clash = saved.clone();
        clash["layout"]["floatingGroups"][0]["data"]["id"] = json!("A");
        assert!(decode_layout(&clash).is_none());
        // An unreadable anchor docks where a new tab would.
        let mut anchor = saved;
        anchor["layout"]["floatingGroups"][0]["anchor"] = json!({ "sides": "nonsense" });
        assert_eq!(decode_layout(&anchor).unwrap().floating[0].anchor, None);
    }

    #[test]
    fn plans_keep_the_floating_groups() {
        let floated = float_group(&three_columns(), "C", Bounds::new(0., 0., 300., 300.), None).unwrap();
        let swapped = geometry::plan_swap(&floated, "A", "B").unwrap().layout;
        assert_eq!(swapped.floating, floated.floating);
        let closed = close_floating(&floated, "c", None);
        assert!(closed.floating.is_empty());
        assert!(!closed.panels.contains_key("c"));
        assert_eq!(closed.active_group.as_deref(), Some("A"));
    }

    #[test]
    fn tabs_move_into_and_out_of_floating_groups() {
        let floated = float_tab(&three_columns(), "a2", "F", Bounds::new(0., 0., 300., 300.)).unwrap();
        // C's tab into the floating group: C's space goes to its neighbour.
        let into = geometry::plan_dock(&floated, "C", Some("c"), Some("F"), Position::Center, Some(0)).unwrap().layout;
        assert_eq!(into.floating("F").unwrap().group.views, ["c", "a2"]);
        assert_eq!(columns(&into), [vec!["A"], vec!["B", "D"]]);
        // Floating groups take no splits.
        assert!(geometry::plan_dock(&floated, "C", Some("c"), Some("F"), Position::Edge(Edge::Left), None).is_none());
        // Out again, beside B: the floating group keeps its other tab.
        let out = geometry::plan_dock(&into, "F", Some("c"), Some("B"), Position::Edge(Edge::Right), None).unwrap();
        assert_eq!(out.layout.floating("F").unwrap().group.views, ["a2"]);
        assert_eq!(out.layout.group_of("c").unwrap().id, out.group);
        assert!(out.layout.tiled_groups().iter().any(|g| g.id == out.group));
        // Its last tab out: the floating group goes.
        let last = geometry::plan_dock(&floated, "F", Some("a2"), Some("C"), Position::Center, None).unwrap().layout;
        assert!(last.floating.is_empty());
        assert_eq!(last.group("C").unwrap().views, ["c", "a2"]);
        // To the workspace edge.
        let edge = geometry::plan_edge(&floated, "F", None, Edge::Bottom).unwrap();
        assert!(edge.layout.floating.is_empty());
        assert_eq!(edge.layout.group_of("a2").unwrap().id, "F");
        // Reordering inside one.
        let two = geometry::plan_dock(&floated, "C", Some("c"), Some("F"), Position::Center, None).unwrap().layout;
        let reordered = geometry::plan_reorder(&two, "F", "c", 0).unwrap().layout;
        assert_eq!(reordered.floating("F").unwrap().group.views, ["c", "a2"]);
    }

    #[test]
    fn a_minimized_tab_comes_back_beside_its_neighbour() {
        let start = three_columns();
        let minimized = minimize(&start, "a2", false, "M").unwrap();
        assert_eq!(minimized.group("A").unwrap().views, ["a"]);
        assert!(minimized.group("M").is_none() && minimized.minimized_group("M").is_some());
        assert!(minimized.floating.is_empty());
        assert_ne!(minimized.active_group.as_deref(), Some("M"));
        // It round-trips, and it isn't among the groups.
        let decoded = decode_layout(&encode_layout(&minimized)).unwrap();
        assert_eq!(decoded.minimized, minimized.minimized);
        assert!(decoded.group_of("a2").is_none());
        let (floated, floats) = unminimize(&minimized, "M", Bounds::new(0., 0., 300., 300.)).unwrap();
        assert!(!floats);
        let docked = plan_dock_back(&floated, "M").unwrap().layout;
        assert_eq!(docked.group("A").unwrap().views, ["a", "a2"]);
        assert!(docked.minimized.is_empty() && docked.floating.is_empty());
    }

    #[test]
    fn a_minimized_pane_comes_back_to_its_place_and_a_floating_one_floats_again() {
        let minimized = minimize(&three_columns(), "c", true, "M").unwrap();
        assert_eq!(columns(&minimized), [vec!["A"], vec!["B", "D"]]);
        let (floated, floats) = unminimize(&minimized, "C", Bounds::new(0., 0., 300., 300.)).unwrap();
        assert!(!floats);
        assert_eq!(columns(&plan_dock_back(&floated, "C").unwrap().layout), [vec!["A"], vec!["B", "D"], vec!["C"]]);
        // Floating, it floats again where it was.
        let float = float_group(&three_columns(), "C", Bounds::new(40., 50., 300., 200.), None).unwrap();
        let minimized = minimize(&float, "c", true, "M").unwrap();
        assert!(minimized.floating.is_empty());
        let (back, floats) = unminimize(&minimized, "C", Bounds::new(0., 0., 1., 1.)).unwrap();
        assert!(floats);
        assert_eq!(back.floating("C").unwrap().bounds, Bounds::new(40., 50., 300., 200.));
        // Closing its tab while minimized lets it go.
        let closed = close_floating(&minimized, "c", None);
        assert!(closed.minimized.is_empty() && !closed.panels.contains_key("c"));
    }

    #[test]
    fn bounds_stay_inside_the_workspace() {
        assert_eq!(clamp_bounds(Bounds::new(800., -50., 400., 300.), 900., 800.), Bounds::new(500., 0., 400., 300.));
        assert_eq!(clamp_bounds(Bounds::new(0., 0., 50., 50.), 900., 800.), Bounds::new(0., 0., MIN_WIDTH, MIN_HEIGHT));
        let lifted = initial_bounds(Bounds::new(600., 0., 300., 800.), 1., 900., 800.);
        assert!(lifted.x + lifted.width <= 900. && lifted.height <= 600.);
    }

    #[test]
    fn raising_puts_a_group_on_top() {
        let mut layout = float_group(&three_columns(), "C", Bounds::new(0., 0., 300., 300.), None).unwrap();
        layout = float_group(&layout, "A", Bounds::new(0., 0., 300., 300.), None).unwrap();
        assert!(raise(&mut layout, "C"));
        assert_eq!(layout.floating.iter().map(|f| f.group.id.as_str()).collect::<Vec<_>>(), ["A", "C"]);
        assert!(!raise(&mut layout, "C"));
    }
}
