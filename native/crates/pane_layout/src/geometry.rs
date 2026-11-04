//! Split, move and close geometry (`geometry.ts`).
//!
//! Every plan reads the layout into a tree of rectangles, edits it, and
//! writes the result back with each node's length along its parent's axis.
//! Preview and commit use the same prospective layout, including the source
//! group disappearing, so a drop highlight is never a fraction of stale
//! bounds. Plans that recreate the arrangement unchanged, or would leave a
//! visible pane under 180×140, are refused.

use crate::layout::{Grid, GridNode, Group, Layout, NodeData, Orientation, is_tool_kind};
use crate::{MIN_HEIGHT, MIN_WIDTH};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Bounds {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Bounds { x, y, width, height }
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x <= self.x + self.width && y >= self.y && y <= self.y + self.height
    }

    pub(crate) fn len(&self, axis: Axis) -> f64 {
        match axis {
            Axis::Width => self.width,
            Axis::Height => self.height,
        }
    }

    pub(crate) fn start(&self, axis: Axis) -> f64 {
        match axis {
            Axis::Width => self.x,
            Axis::Height => self.y,
        }
    }

    pub(crate) fn with_len(mut self, axis: Axis, value: f64) -> Self {
        match axis {
            Axis::Width => self.width = value,
            Axis::Height => self.height = value,
        }
        self
    }

    pub(crate) fn with_start(mut self, axis: Axis, value: f64) -> Self {
        match axis {
            Axis::Width => self.x = value,
            Axis::Height => self.y = value,
        }
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    pub const ALL: [Edge; 4] = [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom];

    /// Whether the edge runs along the start of its axis (left or top).
    pub fn leading(self) -> bool {
        matches!(self, Edge::Left | Edge::Top)
    }

    pub fn horizontal(self) -> bool {
        matches!(self, Edge::Left | Edge::Right)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Axis {
    Width,
    Height,
}

impl Axis {
    pub(crate) fn other(self) -> Axis {
        match self {
            Axis::Width => Axis::Height,
            Axis::Height => Axis::Width,
        }
    }

    pub(crate) fn of(orientation: Orientation) -> Axis {
        match orientation {
            Orientation::Horizontal => Axis::Width,
            Orientation::Vertical => Axis::Height,
        }
    }

    pub(crate) fn minimum(self) -> f64 {
        match self {
            Axis::Width => MIN_WIDTH,
            Axis::Height => MIN_HEIGHT,
        }
    }
}

pub(crate) fn axis_for(edge: Edge) -> Axis {
    if edge.horizontal() { Axis::Width } else { Axis::Height }
}

/// A node of the working tree: its rectangle, and for a hidden node the
/// length it keeps for when it shows again.
#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub(crate) rect: Bounds,
    pub(crate) hidden_size: Option<f64>,
    pub(crate) body: Body,
}

#[derive(Clone, Debug)]
pub(crate) enum Body {
    Group(Group),
    Split { axis: Axis, children: Vec<Node> },
}

impl Node {
    pub(crate) fn shown(&self) -> bool {
        self.hidden_size.is_none()
    }

    pub(crate) fn group(&self) -> Option<&Group> {
        match &self.body {
            Body::Group(group) => Some(group),
            Body::Split { .. } => None,
        }
    }

    pub(crate) fn leaves(&self) -> Vec<&Node> {
        match &self.body {
            Body::Group(_) => vec![self],
            Body::Split { children, .. } => children.iter().flat_map(Node::leaves).collect(),
        }
    }

    pub(crate) fn has_group(&self, id: &str) -> bool {
        match &self.body {
            Body::Group(group) => group.id == id,
            Body::Split { children, .. } => children.iter().any(|child| child.has_group(id)),
        }
    }

    fn leaf_mut(&mut self, id: &str) -> Option<&mut Node> {
        self.find_mut(&|group| group.id == id)
    }

    fn leaf_with_view_mut(&mut self, view: &str) -> Option<&mut Node> {
        self.find_mut(&|group| group.views.iter().any(|v| v == view))
    }

    fn find_mut(&mut self, wanted: &dyn Fn(&Group) -> bool) -> Option<&mut Node> {
        if let Body::Group(group) = &self.body {
            return wanted(group).then_some(self);
        }
        match &mut self.body {
            Body::Split { children, .. } => children.iter_mut().find_map(|child| child.find_mut(wanted)),
            Body::Group(_) => None,
        }
    }

    pub(crate) fn group_mut(&mut self) -> Option<&mut Group> {
        match &mut self.body {
            Body::Group(group) => Some(group),
            Body::Split { .. } => None,
        }
    }
}

fn read(node: &GridNode, axis: Axis, rect: Bounds) -> Node {
    let hidden_size = (!node.visible).then(|| node.size.unwrap_or(180.));
    match &node.data {
        NodeData::Leaf(group) => Node { rect, hidden_size, body: Body::Group(group.clone()) },
        NodeData::Branch(children) => {
            let total: f64 = children.iter().map(|child| if child.visible { child.size.unwrap_or(1.) } else { 0. }).sum();
            let total = if total == 0. { 1. } else { total };
            let mut offset = rect.start(axis);
            let children = children
                .iter()
                .map(|child| {
                    let length = if child.visible { rect.len(axis) * child.size.unwrap_or(1.) / total } else { 0. };
                    let result = read(child, axis.other(), rect.with_start(axis, offset).with_len(axis, length));
                    offset += length;
                    result
                })
                .collect();
            Node { rect, hidden_size, body: Body::Split { axis, children } }
        }
    }
}

/// Lays a node out in `rect`, its children keeping their proportions.
pub(crate) fn resize(node: &mut Node, rect: Bounds) {
    let old = node.rect;
    if let Body::Split { axis, children } = &mut node.body {
        let axis = *axis;
        let mut offset = rect.start(axis);
        for child in children {
            let length = if old.len(axis) != 0. { child.rect.len(axis) / old.len(axis) * rect.len(axis) } else { 0. };
            resize(child, rect.with_start(axis, offset).with_len(axis, length));
            offset += length;
        }
    }
    node.rect = rect;
}

/// Puts a split's children end to end from its start, at their lengths.
pub(crate) fn reposition(node: &mut Node) {
    let start = node.rect;
    if let Body::Split { axis, children } = &mut node.body {
        let axis = *axis;
        let mut offset = start.start(axis);
        for child in children {
            let rect = child.rect.with_start(axis, offset);
            resize(child, rect);
            offset += child.rect.len(axis);
        }
    }
}

/// Flattens nested splits along one axis and lifts a sole child.
pub(crate) fn compact(node: Node) -> Node {
    let Node { rect, hidden_size, body } = node;
    match body {
        Body::Group(_) => Node { rect, hidden_size, body },
        Body::Split { axis, children } => {
            let children: Vec<Node> = children
                .into_iter()
                .map(compact)
                .flat_map(|child| match child.body {
                    Body::Split { axis: inner, children } if child.hidden_size.is_none() && inner == axis => children,
                    body => vec![Node { body, ..child }],
                })
                .collect();
            if children.len() == 1 && hidden_size.is_none() {
                children.into_iter().next().unwrap()
            } else {
                Node { rect, hidden_size, body: Body::Split { axis, children } }
            }
        }
    }
}

pub(crate) fn tree(layout: &Layout) -> Node {
    compact(read(
        &layout.grid.root,
        Axis::of(layout.grid.orientation),
        Bounds::new(0., 0., layout.grid.width, layout.grid.height),
    ))
}

fn write(node: &Node, parent_axis: Axis) -> GridNode {
    GridNode {
        size: Some(node.hidden_size.unwrap_or(node.rect.len(parent_axis))),
        visible: node.hidden_size.is_none(),
        data: match &node.body {
            Body::Group(group) => NodeData::Leaf(group.clone()),
            Body::Split { axis, children } => NodeData::Branch(children.iter().map(|child| write(child, *axis)).collect()),
        },
    }
}

pub(crate) fn save(layout: &Layout, node: Node, active_group: Option<String>) -> Layout {
    let node = compact(node);
    let (axis, root) = match &node.body {
        Body::Split { axis, .. } => (*axis, write(&node, axis.other())),
        Body::Group(_) => (
            Axis::Width,
            GridNode { size: Some(node.rect.height), visible: true, data: NodeData::Branch(vec![write(&node, Axis::Width)]) },
        ),
    };
    Layout {
        panels: layout.panels.clone(),
        grid: Grid {
            root,
            width: layout.grid.width,
            height: layout.grid.height,
            orientation: if axis == Axis::Width { Orientation::Horizontal } else { Orientation::Vertical },
        },
        active_group,
        floating: layout.floating.clone(),
        opacity: layout.opacity.clone(),
        blur: layout.blur.clone(),
        minimized: layout.minimized.clone(),
    }
}

/// Grows toward a merge destination, keeping parallel siblings' sizes.
fn grow_destination(node: &mut Node, axis: Axis, amount: f64, target: &str, leading: bool) {
    if let Body::Split { axis: own, children } = &mut node.body {
        let own = *own;
        let shown: Vec<usize> = (0..children.len()).filter(|&i| children[i].shown()).collect();
        if own == axis {
            let recipient = shown
                .iter()
                .copied()
                .find(|&i| children[i].has_group(target))
                .or(if leading { shown.first().copied() } else { shown.last().copied() });
            if let Some(i) = recipient {
                grow_destination(&mut children[i], axis, amount, target, leading);
            }
        } else {
            for i in shown {
                grow_destination(&mut children[i], axis, amount, target, leading);
            }
        }
        reposition(node);
    }
    node.rect = node.rect.with_len(axis, node.rect.len(axis) + amount);
}

/// Who receives a closed group's space: the group it was split from, else
/// the nearest sibling that is not purely tools, else the nearest sibling.
pub(crate) struct ClosePolicy<'a> {
    pub(crate) origin: Option<&'a str>,
    pub(crate) fixed: HashSet<String>,
}

/// Removes a group. Merges prefer their destination's branch; closing
/// follows the close policy; otherwise the next visible sibling absorbs the
/// space, falling back to the previous one.
pub(crate) fn remove_group(mut node: Node, id: &str, merge_target: Option<&str>, policy: Option<&ClosePolicy>) -> Option<Node> {
    let Body::Split { axis, children } = &mut node.body else {
        return if node.group().is_some_and(|group| group.id == id) { None } else { Some(node) };
    };
    let axis = *axis;
    let Some(index) = children.iter().position(|child| child.has_group(id)) else {
        return Some(node);
    };
    let old = children.remove(index);
    let old_length = old.rect.len(axis);
    match remove_group(old, id, merge_target, policy) {
        Some(next) => children.insert(index, next),
        None => {
            let flexible = |child: &Node| {
                child.shown()
                    && child.leaves().iter().any(|leaf| {
                        policy.is_none_or(|policy| !leaf.group().is_some_and(|g| policy.fixed.contains(&g.id)))
                    })
            };
            let target = merge_target.or(policy.and_then(|policy| policy.origin));
            let preferred = target.and_then(|target| {
                children.iter().position(|child| {
                    (if merge_target.is_some() { child.shown() } else { flexible(child) }) && child.has_group(target)
                })
            });
            let nearest: Vec<usize> = (index..children.len()).chain((0..index).rev()).collect();
            let neighbor = preferred
                .or_else(|| nearest.iter().copied().find(|&i| flexible(&children[i])))
                .or_else(|| nearest.iter().copied().find(|&i| children[i].shown()))
                .or_else(|| (index < children.len()).then_some(index))
                .or_else(|| index.checked_sub(1).filter(|&i| i < children.len()));
            let neighbor = neighbor?;
            match (preferred, target) {
                (Some(preferred), Some(target)) => {
                    grow_destination(&mut children[preferred], axis, old_length, target, preferred >= index)
                }
                _ => {
                    let rect = children[neighbor].rect;
                    resize(&mut children[neighbor], rect.with_len(axis, rect.len(axis) + old_length));
                }
            }
            // A nonadjacent destination can grow while intervening panes
            // translate at their existing size.
            reposition(&mut node);
        }
    }
    Some(compact(node))
}

/// The arrangement's shape and tab order, without sizes.
#[derive(PartialEq)]
pub(crate) enum Topology {
    Views(Vec<String>),
    Split(Axis, Vec<Topology>),
}

pub(crate) fn topology(node: &Node) -> Topology {
    match &node.body {
        Body::Group(group) => Topology::Views(group.views.clone()),
        Body::Split { axis, children } => Topology::Split(*axis, children.iter().map(topology).collect()),
    }
}

/// Replaces the leaf `id` (or the whole tree, for `None`) with `f(leaf)`.
fn replace(node: Node, id: Option<&str>, f: &mut Option<impl FnOnce(Node) -> Node>) -> Node {
    let matches = match id {
        None => true,
        Some(id) => node.group().is_some_and(|group| group.id == id),
    };
    if matches && let Some(f) = f.take() {
        return f(node);
    }
    match node.body {
        Body::Split { axis, children } => Node {
            body: Body::Split { axis, children: children.into_iter().map(|child| replace(child, id, f)).collect() },
            ..node
        },
        body => Node { body, ..node },
    }
}

/// The bounds of the group showing a pane.
pub fn pane_bounds(layout: &Layout, pane: &str) -> Option<Bounds> {
    tree(layout)
        .leaves()
        .into_iter()
        .find(|node| node.group().is_some_and(|g| g.views.iter().any(|v| v == pane)))
        .map(|node| node.rect)
}

/// Every group's bounds; hidden groups have no area.
pub fn group_bounds(layout: &Layout) -> BTreeMap<String, Bounds> {
    group_rects(layout).into_iter().collect()
}

/// [`group_bounds`] in the tree's order, as hit tests walk them.
pub fn group_rects(layout: &Layout) -> Vec<(String, Bounds)> {
    tree(layout)
        .leaves()
        .into_iter()
        .filter_map(|node| Some((node.group()?.id.clone(), node.rect)))
        .collect()
}

/// Groups made only of tool panes keep their size when a neighbour closes.
pub(crate) fn tool_groups(layout: &Layout, root: &Node) -> HashSet<String> {
    root.leaves()
        .into_iter()
        .filter_map(Node::group)
        .filter(|group| {
            !group.views.is_empty()
                && group.views.iter().all(|view| layout.panels.get(view).is_some_and(|pane| is_tool_kind(&pane.kind)))
        })
        .map(|group| group.id.clone())
        .collect()
}

/// `closeGeometry`: removes a pane. An emptied group disappears and its
/// space returns to `origin` (the group it was split from), like undoing the
/// split, else to the nearest non-tool sibling. A closed active tab is
/// replaced by `active_view` when it survives, else its left neighbour.
pub fn close_geometry(layout: &Layout, pane: &str, active_view: Option<&str>, origin: Option<&str>) -> Layout {
    if layout.floating.iter().any(|f| f.group.views.iter().any(|v| v == pane)) || layout.minimized.iter().any(|m| m.group.views.iter().any(|v| v == pane)) {
        return crate::floating::close_floating(layout, pane, active_view);
    }
    let mut root = tree(layout);
    let Some(source) = root.leaf_with_view_mut(pane) else {
        return layout.clone();
    };
    let group = source.group_mut().unwrap();
    let index = group.views.iter().position(|v| v == pane).unwrap_or(0);
    group.views.retain(|v| v != pane);
    if group.active_view.as_deref() == Some(pane) {
        group.active_view = match active_view.filter(|preferred| group.views.iter().any(|v| v == preferred)) {
            Some(preferred) => Some(preferred.to_owned()),
            None => group.views.get(index.saturating_sub(1)).cloned(),
        };
    }
    let (emptied, source_id) = (group.views.is_empty(), group.id.clone());
    let mut panels = layout.panels.clone();
    panels.remove(pane);
    let next = Layout { panels, ..layout.clone() };
    if emptied {
        let policy = ClosePolicy { origin, fixed: tool_groups(layout, &root) };
        match remove_group(root, &source_id, None, Some(&policy)) {
            Some(remaining) => root = remaining,
            None => {
                return Layout {
                    grid: Grid {
                        root: GridNode { size: layout.grid.root.size, visible: true, data: NodeData::Branch(Vec::new()) },
                        ..next.grid
                    },
                    active_group: None,
                    ..next
                };
            }
        }
    }
    let leaves: Vec<String> = root.leaves().iter().filter_map(|l| l.group().map(|g| g.id.clone())).collect();
    let active = match &layout.active_group {
        Some(active) if leaves.contains(active) => Some(active.clone()),
        _ => leaves.first().cloned(),
    };
    save(&next, root, active)
}

/// A planned arrangement: `bounds` is where the moved item lands,
/// `displaced` where a swapped pane goes.
#[derive(Clone, Debug, PartialEq)]
pub struct DockPlan {
    pub layout: Layout,
    pub bounds: Bounds,
    pub panel_ids: Vec<String>,
    pub displaced: Option<Bounds>,
    /// The group the moved item ends up in.
    pub group: String,
}

/// Where a drop goes relative to its target group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    Edge(Edge),
    Center,
}

fn fresh_group_id(root: &Node, active: &str) -> String {
    let mut id = format!("split-{active}");
    while root.has_group(&id) {
        id = format!("split-{id}");
    }
    id
}

/// `planDock`: moves a tab (`panel`), or a whole group, beside or into
/// `target`. The source group disappearing is part of the plan. A floating
/// source leaves its floating group; a floating target takes tabs only
/// (`crate::floating`).
pub fn plan_dock(
    layout: &Layout,
    source_id: &str,
    panel: Option<&str>,
    target_id: Option<&str>,
    position: Position,
    index: Option<usize>,
) -> Option<DockPlan> {
    if !layout.floating.is_empty() {
        return crate::floating::plan_dock(layout, source_id, panel, target_id, position, index);
    }
    plan_dock_tiled(layout, source_id, panel, target_id, position, index)
}

/// [`plan_dock`] within the split tree.
pub(crate) fn plan_dock_tiled(
    layout: &Layout,
    source_id: &str,
    panel: Option<&str>,
    target_id: Option<&str>,
    position: Position,
    index: Option<usize>,
) -> Option<DockPlan> {
    let mut root = tree(layout);
    let before = topology(&root);
    let source = root.leaf_mut(source_id)?.group_mut()?;
    if Some(source_id) == target_id && (panel.is_none() || source.views.len() == 1 || position == Position::Center) {
        return None;
    }
    let ids: Vec<String> = match panel {
        Some(panel) => source.views.iter().filter(|v| *v == panel).cloned().collect(),
        None => source.views.clone(),
    };
    if ids.is_empty() {
        return None;
    }
    let active = panel
        .map(str::to_owned)
        .or_else(|| source.active_view.clone())
        .unwrap_or_else(|| ids[0].clone());
    source.views.retain(|v| !ids.contains(v));
    if source.active_view.as_ref().is_some_and(|a| ids.contains(a)) {
        source.active_view = source.views.first().cloned();
    }
    let source_remains = !source.views.is_empty();
    if !source_remains {
        let merge = if position == Position::Center { target_id } else { None };
        root = remove_group(root, source_id, merge, None)?;
    }
    let destination: Group;
    let destination_rect: Bounds;
    match position {
        Position::Center => {
            let target = root.leaf_mut(target_id?)?;
            let rect = target.rect;
            let group = target.group_mut()?;
            let at = index.unwrap_or(group.views.len()).min(group.views.len());
            group.views.splice(at..at, ids.iter().cloned());
            group.active_view = Some(active.clone());
            destination = group.clone();
            destination_rect = rect;
        }
        Position::Edge(edge) => {
            let target_rect = match target_id {
                Some(id) => root.leaf_mut(id)?.rect,
                None => root.rect,
            };
            let axis = axis_for(edge);
            let start = edge.leading();
            let length = target_rect.len(axis) / 2.;
            let group_id = if source_remains { fresh_group_id(&root, &active) } else { source_id.to_owned() };
            destination = Group { id: group_id, views: ids.clone(), active_view: Some(active.clone()) };
            destination_rect = target_rect
                .with_len(axis, length)
                .with_start(axis, target_rect.start(axis) + if start { 0. } else { length });
            let new_leaf = Node { rect: destination_rect, hidden_size: None, body: Body::Group(destination.clone()) };
            let mut f = Some(move |mut target: Node| {
                let rect = target.rect;
                resize(
                    &mut target,
                    rect.with_len(axis, length).with_start(axis, rect.start(axis) + if start { length } else { 0. }),
                );
                Node {
                    rect,
                    hidden_size: None,
                    body: Body::Split { axis, children: if start { vec![new_leaf, target] } else { vec![target, new_leaf] } },
                }
            });
            root = replace(root, target_id, &mut f);
        }
    }
    let root = compact(root);
    // A drop that merely recreates the same arrangement is not a gesture.
    let too_small = root.leaves().iter().any(|node| node.shown() && (node.rect.width < MIN_WIDTH || node.rect.height < MIN_HEIGHT));
    if topology(&root) == before || too_small {
        return None;
    }
    let group = destination.id.clone();
    Some(DockPlan {
        layout: save(layout, root, Some(group.clone())),
        bounds: destination_rect,
        panel_ids: ids,
        displaced: None,
        group,
    })
}

/// `planReorder`: one tab to `index` within its own group.
pub fn plan_reorder(layout: &Layout, group_id: &str, panel: &str, index: usize) -> Option<DockPlan> {
    if layout.is_floating(group_id) {
        return crate::floating::plan_reorder(layout, group_id, panel, index);
    }
    let mut root = tree(layout);
    let node = root.leaf_mut(group_id)?;
    let rect = node.rect;
    let group = node.group_mut()?;
    let from = group.views.iter().position(|v| v == panel)?;
    let wanted = if index > from { index as isize - 1 } else { index as isize };
    let to = wanted.clamp(0, group.views.len() as isize - 1) as usize;
    if to == from {
        return None;
    }
    let moved = group.views.remove(from);
    group.views.insert(to, moved);
    group.active_view = Some(panel.to_owned());
    Some(DockPlan {
        layout: save(layout, root, Some(group_id.to_owned())),
        bounds: rect,
        panel_ids: vec![panel.to_owned()],
        displaced: None,
        group: group_id.to_owned(),
    })
}

/// The path of child indices to the split directly holding a group.
fn parent_path(node: &Node, id: &str) -> Option<Vec<usize>> {
    let Body::Split { children, .. } = &node.body else { return None };
    for (i, child) in children.iter().enumerate() {
        if child.group().is_some_and(|g| g.id == id) {
            return Some(Vec::new());
        }
        if let Some(mut path) = parent_path(child, id) {
            path.insert(0, i);
            return Some(path);
        }
    }
    None
}

fn at_path<'a>(node: &'a mut Node, path: &[usize]) -> &'a mut Node {
    match path.split_first() {
        None => node,
        Some((first, rest)) => match &mut node.body {
            Body::Split { children, .. } => at_path(&mut children[*first], rest),
            Body::Group(_) => unreachable!("paths lead through splits"),
        },
    }
}

/// `planStep` (i3's `move`): steps a group past its sibling in the same row
/// or column. Both keep their sizes; only the order changes.
pub fn plan_step(layout: &Layout, group_id: &str, side: Edge) -> Option<DockPlan> {
    let mut root = tree(layout);
    let axis = axis_for(side);
    let dir: isize = if side.leading() { -1 } else { 1 };
    let leaf = root.leaves().into_iter().find(|n| n.group().is_some_and(|g| g.id == group_id))?;
    if !leaf.shown() {
        return None;
    }
    let views = leaf.group()?.views.clone();
    let path = parent_path(&root, group_id)?;
    let parent = at_path(&mut root, &path);
    let Body::Split { axis: parent_axis, children } = &mut parent.body else { return None };
    if *parent_axis != axis {
        return None;
    }
    let from = children.iter().position(|c| c.group().is_some_and(|g| g.id == group_id))? as isize;
    let mut to = from + dir;
    while to >= 0 && (to as usize) < children.len() && !children[to as usize].shown() {
        to += dir;
    }
    if to < 0 || to as usize >= children.len() {
        return None;
    }
    children.swap(from as usize, to as usize);
    reposition(parent);
    let bounds = root.leaves().into_iter().find(|n| n.group().is_some_and(|g| g.id == group_id))?.rect;
    Some(DockPlan {
        layout: save(layout, root, Some(group_id.to_owned())),
        bounds,
        panel_ids: views,
        displaced: None,
        group: group_id.to_owned(),
    })
}

/// `planSwap`: two groups exchange places, each taking the other's slot.
/// Group identities move with their tabs.
pub fn plan_swap(layout: &Layout, source_id: &str, target_id: &str) -> Option<DockPlan> {
    if source_id == target_id {
        return None;
    }
    let mut root = tree(layout);
    let first_path = leaf_path(&root, source_id)?;
    let second_path = leaf_path(&root, target_id)?;
    let (first_rect, first_group) = {
        let first = at_path(&mut root, &first_path);
        if !first.shown() {
            return None;
        }
        (first.rect, first.group()?.clone())
    };
    let (second_rect, second_group) = {
        let second = at_path(&mut root, &second_path);
        if !second.shown() {
            return None;
        }
        (second.rect, std::mem::replace(second.group_mut()?, first_group.clone()))
    };
    *at_path(&mut root, &first_path).group_mut()? = second_group;
    Some(DockPlan {
        layout: save(layout, root, Some(source_id.to_owned())),
        bounds: second_rect,
        panel_ids: first_group.views.clone(),
        displaced: Some(first_rect),
        group: source_id.to_owned(),
    })
}

/// The path of child indices to a group's leaf.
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

/// The visible group across one side of a group, sharing the longest
/// boundary.
pub fn neighbor_group(layout: &Layout, group_id: &str, side: Edge) -> Option<String> {
    let root = tree(layout);
    let shown: Vec<&Node> = root.leaves().into_iter().filter(|n| n.shown() && n.rect.width > 0. && n.rect.height > 0.).collect();
    let me = shown.iter().find(|n| n.group().is_some_and(|g| g.id == group_id))?;
    let a = me.rect;
    let across = axis_for(side).other();
    let mut best: Option<(String, f64)> = None;
    for node in &shown {
        if std::ptr::eq(*node, *me) {
            continue;
        }
        let b = node.rect;
        let touching = match side {
            Edge::Right => (b.x - a.x - a.width).abs() < 2.,
            Edge::Left => (b.x + b.width - a.x).abs() < 2.,
            Edge::Bottom => (b.y - a.y - a.height).abs() < 2.,
            Edge::Top => (b.y + b.height - a.y).abs() < 2.,
        };
        let overlap = (a.start(across) + a.len(across)).min(b.start(across) + b.len(across)) - a.start(across).max(b.start(across));
        if touching && overlap > 1. && best.as_ref().is_none_or(|(_, o)| overlap > *o) {
            best = Some((node.group()?.id.clone(), overlap));
        }
    }
    best.map(|(id, _)| id)
}

fn minimum_along(node: &Node, axis: Axis) -> f64 {
    if !node.shown() {
        return 0.;
    }
    match &node.body {
        Body::Group(_) => axis.minimum(),
        Body::Split { axis: own, children } if *own == axis => children.iter().map(|c| minimum_along(c, axis)).sum(),
        Body::Split { children, .. } => children.iter().map(|c| minimum_along(c, axis)).fold(0., f64::max),
    }
}

/// Gives up `amount` along an axis from the content nearest one end,
/// keeping other panes' sizes.
fn shrink_along(node: &mut Node, axis: Axis, from_start: bool, amount: f64) {
    if !node.shown() {
        return;
    }
    if let Body::Split { axis: own, children } = &mut node.body {
        if *own != axis {
            for child in children.iter_mut() {
                shrink_along(child, axis, from_start, amount);
            }
        } else {
            let mut remaining = amount;
            let order: Vec<usize> = if from_start { (0..children.len()).collect() } else { (0..children.len()).rev().collect() };
            for i in order {
                let child = &mut children[i];
                let take = remaining.min((child.rect.len(axis) - minimum_along(child, axis)).max(0.));
                shrink_along(child, axis, from_start, take);
                remaining -= take;
            }
        }
    }
    let rect = node.rect;
    node.rect = rect
        .with_len(axis, rect.len(axis) - amount)
        .with_start(axis, rect.start(axis) + if from_start { amount } else { 0. });
    if matches!(&node.body, Body::Split { axis: own, .. } if *own == axis) {
        reposition(node);
    }
}

/// `planEdge`: places a pane or tab along a whole workspace edge (full
/// height or width), keeping its size up to 40% of the workspace and taking
/// space from the nearest content.
pub fn plan_edge(layout: &Layout, source_id: &str, panel: Option<&str>, side: Edge) -> Option<DockPlan> {
    if let Some(floating) = layout.floating(source_id) {
        // As long as it was floating.
        let wanted = if side.horizontal() { floating.bounds.width } else { floating.bounds.height };
        return crate::floating::through_tree(layout, source_id, |tiled| plan_edge_from(tiled, source_id, panel, side, Some(wanted)));
    }
    plan_edge_from(layout, source_id, panel, side, None)
}

/// [`plan_edge`]; a source standing in for a floating group (hidden, so
/// with no length of its own) asks for `wanted`.
fn plan_edge_from(layout: &Layout, source_id: &str, panel: Option<&str>, side: Edge, wanted: Option<f64>) -> Option<DockPlan> {
    let mut root = tree(layout);
    let before = topology(&root);
    let source_node = root.leaf_mut(source_id)?;
    if !source_node.shown() && wanted.is_none() {
        return None;
    }
    let axis = axis_for(side);
    let start = side.leading();
    let wanted = wanted.unwrap_or(source_node.rect.len(axis));
    let source = source_node.group_mut()?;
    let ids: Vec<String> = match panel {
        Some(panel) => source.views.iter().filter(|v| *v == panel).cloned().collect(),
        None => source.views.clone(),
    };
    if ids.is_empty() {
        return None;
    }
    let active = panel
        .map(str::to_owned)
        .or_else(|| source.active_view.clone())
        .unwrap_or_else(|| ids[0].clone());
    source.views.retain(|v| !ids.contains(v));
    if source.active_view.as_ref().is_some_and(|a| ids.contains(a)) {
        source.active_view = source.views.first().cloned();
    }
    let source_remains = !source.views.is_empty();
    if !source_remains {
        root = remove_group(root, source_id, None, None)?;
    }
    let rect = root.rect;
    let length = wanted.min(rect.len(axis) * 0.4).max(axis.minimum()).round();
    if rect.len(axis) - length < minimum_along(&root, axis) {
        return None;
    }
    shrink_along(&mut root, axis, start, length);
    let group_id = if source_remains { fresh_group_id(&root, &active) } else { source_id.to_owned() };
    let destination_rect = rect
        .with_len(axis, length)
        .with_start(axis, if start { rect.start(axis) } else { rect.start(axis) + rect.len(axis) - length });
    let destination = Node {
        rect: destination_rect,
        hidden_size: None,
        body: Body::Group(Group { id: group_id.clone(), views: ids.clone(), active_view: Some(active) }),
    };
    let root = compact(Node {
        rect,
        hidden_size: None,
        body: Body::Split { axis, children: if start { vec![destination, root] } else { vec![root, destination] } },
    });
    if topology(&root) == before {
        return None;
    }
    Some(DockPlan {
        layout: save(layout, root, Some(group_id.clone())),
        bounds: destination_rect,
        panel_ids: ids,
        displaced: None,
        group: group_id,
    })
}

/// `dockRightTool`: opening a tool sidebar takes space from the rightmost
/// content, keeping other pane widths.
pub fn dock_right_tool(layout: &Layout, pane: &str, requested_width: f64) -> Option<Layout> {
    let mut root = tree(layout);
    let source = root.leaf_with_view_mut(pane)?.group_mut()?;
    source.views.retain(|v| v != pane);
    if source.active_view.as_deref() == Some(pane) {
        source.active_view = source.views.first().cloned();
    }
    if source.views.is_empty() {
        let id = source.id.clone();
        root = remove_group(root, &id, None, None)?;
    }
    fn minimum(node: &Node) -> f64 {
        if !node.shown() {
            return 0.;
        }
        match &node.body {
            Body::Group(_) => MIN_WIDTH,
            Body::Split { axis: Axis::Width, children } => children.iter().map(minimum).sum(),
            Body::Split { children, .. } => children.iter().map(minimum).fold(f64::NEG_INFINITY, f64::max),
        }
    }
    let width = requested_width.min(root.rect.width - minimum(&root));
    if width < MIN_WIDTH {
        return None;
    }
    fn shrink(node: &mut Node, amount: f64) {
        if !node.shown() {
            return;
        }
        if let Body::Split { axis, children } = &mut node.body {
            if *axis == Axis::Height {
                for child in children.iter_mut() {
                    shrink(child, amount);
                }
            } else {
                let mut remaining = amount;
                for child in children.iter_mut().rev() {
                    let take = remaining.min(child.rect.width - minimum(child));
                    shrink(child, take);
                    remaining -= take;
                }
                let mut x = node.rect.x;
                for child in children.iter_mut() {
                    let rect = Bounds { x, ..child.rect };
                    resize(child, rect);
                    x += child.rect.width;
                }
            }
        }
        node.rect.width -= amount;
    }
    let rect = root.rect;
    shrink(&mut root, width);
    let mut group_id = format!("sidebar-{pane}");
    while root.has_group(&group_id) {
        group_id.push_str("-right");
    }
    let sidebar = Node {
        rect: Bounds { x: rect.x + rect.width - width, width, ..rect },
        hidden_size: None,
        body: Body::Group(Group { id: group_id.clone(), views: vec![pane.to_owned()], active_view: Some(pane.to_owned()) }),
    };
    Some(save(layout, Node { rect, hidden_size: None, body: Body::Split { axis: Axis::Width, children: vec![root, sidebar] } }, Some(group_id)))
}

/// Equalize (Vim's ⌃W =, Ghostty's `equalize_splits`): every split's
/// visible children share its length equally, all the way down the tree.
/// Hidden children keep their sizes (and so their slots, as `sizing` keeps
/// them); floating groups don't move.
pub fn equalize(layout: &Layout) -> Layout {
    fn shown(node: &GridNode) -> bool {
        match &node.data {
            NodeData::Branch(children) => children.iter().any(shown),
            NodeData::Leaf(_) => node.visible,
        }
    }
    fn walk(node: &mut GridNode) {
        let NodeData::Branch(children) = &mut node.data else { return };
        let visible: Vec<usize> = (0..children.len()).filter(|&i| shown(&children[i])).collect();
        let total: f64 = visible.iter().filter_map(|&i| children[i].size).sum();
        if visible.len() > 1 && total > 0. {
            let share = total / visible.len() as f64;
            for &i in &visible {
                children[i].size = Some(share);
            }
        }
        for child in children.iter_mut() {
            walk(child);
        }
    }
    let mut out = layout.clone();
    walk(&mut out.grid.root);
    out
}

/// `resizeGroupEdge`: moves a shared boundary. Panes beside it give way
/// first; one at its minimum pushes the next boundary along, so the move
/// stops only when every pane on that side is at its minimum. Only
/// boundary-facing descendants change: a perpendicular branch shares the
/// boundary across its children, a parallel one changes its boundary child
/// first.
pub fn resize_group_edge(layout: &Layout, group_id: &str, edge: Edge, delta: f64) -> Option<Layout> {
    if !delta.is_finite() {
        return None;
    }
    let mut root = tree(layout);
    let axis = axis_for(edge);
    let leading = edge.leading();
    // The visible siblings on each side of the boundary, nearest first: the
    // path to their split, and the two index lists.
    fn find(node: &Node, id: &str, axis: Axis, leading: bool) -> Option<(Vec<usize>, Vec<usize>, Vec<usize>)> {
        let Body::Split { axis: own, children } = &node.body else { return None };
        if !node.shown() {
            return None;
        }
        let index = children.iter().position(|child| child.has_group(id))?;
        let child = &children[index];
        if !child.shown() {
            return None;
        }
        if let Some((mut path, before, after)) = find(child, id, axis, leading) {
            path.insert(0, index);
            return Some((path, before, after));
        }
        if *own != axis {
            return None;
        }
        let previous: Vec<usize> = (0..index).rev().filter(|&i| children[i].shown()).collect();
        let next: Vec<usize> = (index + 1..children.len()).filter(|&i| children[i].shown()).collect();
        let mut own_side = vec![index];
        own_side.extend(if leading { &next } else { &previous });
        let across = if leading { previous } else { next };
        if across.is_empty() {
            return None;
        }
        Some(if leading { (Vec::new(), across, own_side) } else { (Vec::new(), own_side, across) })
    }
    let (path, before, after) = find(&root, group_id, axis, leading)?;
    fn capacity(node: &Node, axis: Axis) -> f64 {
        if !node.shown() {
            return f64::INFINITY;
        }
        match &node.body {
            Body::Group(_) => (node.rect.len(axis) - axis.minimum()).max(0.),
            Body::Split { axis: own, children } => {
                let shown: Vec<&Node> = children.iter().filter(|c| c.shown()).collect();
                if shown.is_empty() {
                    return f64::INFINITY;
                }
                if *own == axis {
                    shown.iter().map(|c| capacity(c, axis)).sum()
                } else {
                    shown.iter().map(|c| capacity(c, axis)).fold(f64::INFINITY, f64::min)
                }
            }
        }
    }
    /// Grows the nearest node, or shrinks nodes nearest first, each down to
    /// its minimum.
    fn share(nodes: &mut [&mut Node], start: bool, amount: f64, axis: Axis) {
        if amount >= 0. {
            if let Some(first) = nodes.first_mut() {
                change(first, start, amount, axis);
            }
            return;
        }
        let mut remaining = -amount;
        for node in nodes.iter_mut() {
            let take = remaining.min(capacity(node, axis));
            if take > 0. {
                change(node, start, -take, axis);
                remaining -= take;
            }
        }
    }
    fn change(node: &mut Node, start: bool, amount: f64, axis: Axis) {
        if !node.shown() {
            return;
        }
        if let Body::Split { axis: own, children } = &mut node.body {
            let parallel = *own == axis;
            let mut shown: Vec<&mut Node> = children.iter_mut().filter(|c| c.shown()).collect();
            if parallel {
                if !start {
                    shown.reverse();
                }
                share(&mut shown, start, amount, axis);
            } else {
                for child in shown {
                    change(child, start, amount, axis);
                }
            }
        }
        let rect = node.rect;
        node.rect = rect
            .with_start(axis, rect.start(axis) - if start { amount } else { 0. })
            .with_len(axis, rect.len(axis) + amount);
    }
    let parent = at_path(&mut root, &path);
    let Body::Split { children, .. } = &mut parent.body else { return None };
    let room = |nodes: &[usize], children: &[Node]| nodes.iter().map(|&i| capacity(&children[i], axis)).sum::<f64>();
    let movement = (-room(&before, children)).max(delta.min(room(&after, children)));
    // Disjoint index lists into one children vector.
    fn pick<'a>(children: &'a mut [Node], indices: &[usize]) -> Vec<&'a mut Node> {
        let mut refs: Vec<Option<&mut Node>> = children.iter_mut().map(Some).collect();
        indices.iter().map(|&i| refs[i].take().unwrap()).collect()
    }
    share(&mut pick(children, &before), false, movement, axis);
    share(&mut pick(children, &after), true, -movement, axis);
    Some(save(layout, root, layout.active_group.clone()))
}


/// A boundary between two visible siblings of a split, as a draggable
/// divider: `vertical` dividers separate side-by-side panes and move
/// horizontally. Dragging it moves `edge` of `group` (the leading pane
/// after the boundary) through [`resize_group_edge`].
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    pub vertical: bool,
    /// The boundary's position along the split's axis.
    pub at: f64,
    /// Its extent across the axis.
    pub from: f64,
    pub to: f64,
    pub group: String,
    pub edge: Edge,
}

/// Every divider of the displayed layout, outer splits first.
pub fn dividers(layout: &Layout) -> Vec<Divider> {
    fn leading(node: &Node) -> Option<&Group> {
        match &node.body {
            Body::Group(group) => Some(group),
            Body::Split { children, .. } => children.iter().filter(|c| c.shown()).find_map(leading),
        }
    }
    fn walk(node: &Node, out: &mut Vec<Divider>) {
        let Body::Split { axis, children } = &node.body else { return };
        if !node.shown() {
            return;
        }
        let shown: Vec<&Node> = children.iter().filter(|c| c.shown()).collect();
        for pair in shown.windows(2) {
            let Some(group) = leading(pair[1]) else { continue };
            let vertical = *axis == Axis::Width;
            out.push(Divider {
                vertical,
                at: pair[1].rect.start(*axis),
                from: node.rect.start(axis.other()),
                to: node.rect.start(axis.other()) + node.rect.len(axis.other()),
                group: group.id.clone(),
                edge: if vertical { Edge::Left } else { Edge::Top },
            });
        }
        for child in shown {
            walk(child, out);
        }
    }
    let mut out = Vec::new();
    walk(&tree(layout), &mut out);
    out
}
