//! Pane descriptors and the serialized layout (`panes.ts`, `layout.ts`).
//!
//! A pane is a stable view identity: its kind, an optional resource (a
//! vault-relative note path, a URL) and serializable view state. Its id
//! survives moving, rearranging and restarting; two views of one note have
//! different ids and the same resource. Group and split positions are never a
//! source reference.

use crate::floating::DockAnchor;
use crate::geometry::Bounds;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Debug, PartialEq)]
pub struct PaneDescriptor {
    pub kind: String,
    pub resource: Option<String>,
    pub state: Map<String, Value>,
}

/// Tool kinds (`toolKinds`): groups made only of these keep their size when a
/// neighbour closes, and lend space last. ("pavilion" is a retired applet's
/// id, kept so layouts saved by older versions still parse.)
pub const TOOL_KINDS: &[&str] = &[
    "files",
    "search",
    "bookmarks",
    "recent",
    "outline",
    "calendar",
    "activity",
    "references",
    "graph",
    "ebooks",
    "chat",
    "tasks",
    "schedule",
    "pomodoro",
    "feeds",
    "terminal",
    "timer",
    "piano",
    "learn",
    "pavilion",
];

pub fn is_tool_kind(kind: &str) -> bool {
    TOOL_KINDS.contains(&kind)
}

/// Kinds that show one vault file, named by `resource` (`fileKinds`).
pub const FILE_KINDS: &[&str] = &["note", "pdf", "epub", "code", "score"];

impl PaneDescriptor {
    pub fn new(kind: &str) -> Self {
        PaneDescriptor { kind: kind.to_owned(), resource: None, state: Map::new() }
    }

    /// `notePane`: a note view, a preview unless `kept`.
    pub fn note(path: &str, kept: bool) -> Self {
        let mut state = Map::new();
        state.insert("kept".into(), Value::Bool(kept));
        state.insert("mode".into(), Value::String("write".into()));
        state.insert("source".into(), Value::Bool(false));
        PaneDescriptor { kind: "note".into(), resource: Some(path.to_owned()), state }
    }

    /// A browser page; its resource is the address it shows.
    pub fn browser(url: &str) -> Self {
        let mut pane = PaneDescriptor::new("browser");
        pane.resource = Some(url.to_owned());
        pane
    }

    pub fn is_file(&self) -> bool {
        FILE_KINDS.contains(&self.kind.as_str()) && self.resource.as_deref().is_some_and(|r| !r.is_empty())
    }

    /// `isDocumentPane`: the documents link navigation and new tabs go among.
    pub fn is_document(&self) -> bool {
        matches!(self.kind.as_str(), "note" | "pdf" | "epub" | "code" | "score" | "launcher" | "browser")
    }

    pub fn is_tool(&self) -> bool {
        is_tool_kind(&self.kind)
    }

    /// `previewPane`: a file view not yet kept, which the next opened file
    /// replaces.
    pub fn is_preview(&self) -> bool {
        let file = matches!(self.kind.as_str(), "note" | "pdf" | "epub")
            || matches!(self.kind.as_str(), "code" | "score") && self.resource.is_some();
        file && self.state.get("kept") != Some(&Value::Bool(true))
    }

    pub fn keep(&mut self) {
        self.state.insert("kept".into(), Value::Bool(true));
    }

    /// `paneTitle`.
    pub fn title(&self) -> String {
        let last = || self.resource.as_deref().and_then(|r| r.rsplit('/').next()).map(str::to_owned);
        match self.kind.as_str() {
            "code" => last().unwrap_or_else(|| "Code".into()),
            // A score's file name without `.ly` (the Score applet, docs/sheet-music.md).
            "score" => last().map(|name| name.strip_suffix(".ly").unwrap_or(&name).to_owned()).unwrap_or_else(|| "Score".into()),
            "note" | "pdf" | "epub" => last().map(|name| strip_md(&name).to_owned()).unwrap_or_else(|| "Note".into()),
            "launcher" => "New tab".into(),
            // A page's title as last known (imported tabs), else its address.
            "browser" => match self.state.get("title") {
                Some(Value::String(title)) if !title.is_empty() => title.clone(),
                _ => self.resource.clone().unwrap_or_else(|| "New tab".into()),
            },
            "files" => "Files".into(),
            "search" => "Search".into(),
            "bookmarks" => "Bookmarks".into(),
            // The browser's (`browsing` in the app).
            "history" => "Web History".into(),
            "web-bookmarks" => "Web bookmarks".into(),
            "bookmarks-browser" => "Bookmarks Browser".into(),
            "recent" => "Recent files".into(),
            "outline" => "Outline".into(),
            "calendar" => "Calendar".into(),
            // `toolTitles`.
            "activity" => "Recent notes".into(),
            "references" => "References".into(),
            "graph" => "Vault graph".into(),
            "tasks" => "Tasks".into(),
            "schedule" => "Schedule".into(),
            "pomodoro" => "Pomodoro".into(),
            "timer" => "Timer".into(),
            "feeds" => "Feeds".into(),
            "piano" => "Piano".into(),
            "learn" => "Learn".into(),
            "design-system" => "Design system".into(),
            "agent-tools" => "Agent tools".into(),
            "chat" => "Chat".into(),
            "tutor" => "Tutor".into(),
            "terminal" => self.state.get("label").and_then(Value::as_str).unwrap_or("Terminal").to_owned(),
            other => other.to_owned(),
        }
    }

    /// `parsePane`.
    pub fn parse(value: &Value) -> Option<PaneDescriptor> {
        let object = value.as_object()?;
        let kind = object.get("kind")?.as_str()?;
        if kind.is_empty() || kind.chars().count() > 100 {
            return None;
        }
        let state = object.get("state")?.as_object()?.clone();
        let resource = match object.get("resource") {
            None => None,
            Some(Value::String(resource)) => Some(resource.clone()),
            Some(_) => return None,
        };
        if matches!(kind, "note" | "pdf" | "epub") && resource.as_deref().is_none_or(str::is_empty) {
            return None;
        }
        Some(PaneDescriptor { kind: kind.to_owned(), resource, state })
    }

    pub fn to_value(&self) -> Value {
        let mut object = Map::new();
        object.insert("kind".into(), Value::String(self.kind.clone()));
        if let Some(resource) = &self.resource {
            object.insert("resource".into(), Value::String(resource.clone()));
        }
        object.insert("state".into(), Value::Object(self.state.clone()));
        Value::Object(object)
    }
}

fn strip_md(name: &str) -> &str {
    if name.len() >= 3 && name[name.len() - 3..].eq_ignore_ascii_case(".md") { &name[..name.len() - 3] } else { name }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: String,
    pub views: Vec<String>,
    pub active_view: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum NodeData {
    Leaf(Group),
    Branch(Vec<GridNode>),
}

/// One node of the nested split tree. `size` is the node's length along its
/// parent's axis (a weight; [`crate::geometry`] scales them to the space).
#[derive(Clone, Debug, PartialEq)]
pub struct GridNode {
    pub size: Option<f64>,
    pub visible: bool,
    pub data: NodeData,
}

impl GridNode {
    pub fn leaf(group: Group, size: f64) -> Self {
        GridNode { size: Some(size), visible: true, data: NodeData::Leaf(group) }
    }

    pub fn branch(size: f64, children: Vec<GridNode>) -> Self {
        GridNode { size: Some(size), visible: true, data: NodeData::Branch(children) }
    }

    pub fn children(&self) -> &[GridNode] {
        match &self.data {
            NodeData::Branch(children) => children,
            NodeData::Leaf(_) => &[],
        }
    }

    pub fn groups(&self) -> Vec<&Group> {
        match &self.data {
            NodeData::Leaf(group) => vec![group],
            NodeData::Branch(children) => children.iter().flat_map(GridNode::groups).collect(),
        }
    }

    pub fn groups_mut(&mut self) -> Vec<&mut Group> {
        match &mut self.data {
            NodeData::Leaf(group) => vec![group],
            NodeData::Branch(children) => children.iter_mut().flat_map(GridNode::groups_mut).collect(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    Horizontal,
    Vertical,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub root: GridNode,
    pub width: f64,
    pub height: f64,
    pub orientation: Orientation,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub panels: BTreeMap<String, PaneDescriptor>,
    pub grid: Grid,
    pub active_group: Option<String>,
    /// Groups floating over the split tree, bottom to top ([`crate::floating`]).
    pub floating: Vec<FloatingGroup>,
    /// Groups' own opacities (0.2–1), where set; the rest take the app's
    /// default. Saved as `groupOpacity` (native only).
    pub opacity: BTreeMap<String, f32>,
    /// Groups' own blur choice, where set (`false`: no blur behind it,
    /// whatever the app's). Saved as `groupBlur` (native only).
    pub blur: BTreeMap<String, bool>,
    /// Groups minimized out of sight, oldest first ([`crate::floating`]).
    /// Not among [`Layout::groups`]: nothing shows or reaches them until
    /// they are restored. Saved as `minimizedGroups` (native only).
    pub minimized: Vec<MinimizedGroup>,
}

/// A minimized group: where it floated (`bounds`, to float there again), or
/// else where it docks back (`anchor`).
#[derive(Clone, Debug, PartialEq)]
pub struct MinimizedGroup {
    pub group: Group,
    pub bounds: Option<Bounds>,
    pub anchor: Option<DockAnchor>,
}

/// The range a group's opacity is kept in.
pub const OPACITY_RANGE: (f32, f32) = (0.2, 1.);

/// A group floating over the split tree (Dockview's `floatingGroups`): its
/// rectangle in the workspace, and where it docks again.
#[derive(Clone, Debug, PartialEq)]
pub struct FloatingGroup {
    pub group: Group,
    pub bounds: Bounds,
    pub anchor: Option<DockAnchor>,
}

/// At most this many groups float at once.
pub const MAX_FLOATING: usize = 20;

impl Layout {
    /// An empty workspace of the given size.
    pub fn empty(width: f64, height: f64) -> Self {
        Layout {
            panels: BTreeMap::new(),
            grid: Grid {
                root: GridNode { size: Some(height), visible: true, data: NodeData::Branch(Vec::new()) },
                width,
                height,
                orientation: Orientation::Horizontal,
            },
            active_group: None,
            floating: Vec::new(),
            opacity: BTreeMap::new(),
            blur: BTreeMap::new(),
            minimized: Vec::new(),
        }
    }

    /// The minimized group `id`.
    pub fn minimized_group(&self, id: &str) -> Option<&MinimizedGroup> {
        self.minimized.iter().find(|m| m.group.id == id)
    }

    /// Every group: the split tree's, then the floating ones.
    pub fn groups(&self) -> Vec<&Group> {
        let mut groups = self.grid.root.groups();
        groups.extend(self.floating.iter().map(|f| &f.group));
        groups
    }

    /// The split tree's groups alone.
    pub fn tiled_groups(&self) -> Vec<&Group> {
        self.grid.root.groups()
    }

    pub fn group(&self, id: &str) -> Option<&Group> {
        self.groups().into_iter().find(|group| group.id == id)
    }

    pub fn group_mut(&mut self, id: &str) -> Option<&mut Group> {
        let floating = self.floating.iter_mut().map(|f| &mut f.group);
        self.grid.root.groups_mut().into_iter().chain(floating).find(|group| group.id == id)
    }

    /// The floating group `id`, if it floats.
    pub fn floating(&self, id: &str) -> Option<&FloatingGroup> {
        self.floating.iter().find(|f| f.group.id == id)
    }

    pub fn floating_mut(&mut self, id: &str) -> Option<&mut FloatingGroup> {
        self.floating.iter_mut().find(|f| f.group.id == id)
    }

    pub fn is_floating(&self, id: &str) -> bool {
        self.floating(id).is_some()
    }

    /// The group holding a pane.
    pub fn group_of(&self, pane: &str) -> Option<&Group> {
        self.groups().into_iter().find(|group| group.views.iter().any(|view| view == pane))
    }

    /// The groups currently shown (not hidden, alone or in a hidden branch),
    /// the floating ones last.
    pub fn visible_groups(&self) -> Vec<&Group> {
        fn walk<'a>(node: &'a GridNode, shown: bool, out: &mut Vec<&'a Group>) {
            let shown = shown && node.visible;
            match &node.data {
                NodeData::Leaf(group) if shown => out.push(group),
                NodeData::Leaf(_) => {}
                NodeData::Branch(children) => children.iter().for_each(|child| walk(child, shown, out)),
            }
        }
        let mut out = Vec::new();
        walk(&self.grid.root, true, &mut out);
        out.extend(self.floating.iter().map(|f| &f.group));
        out
    }

    /// The Dockview JSON the Electron app saves (`api.toJSON()`).
    pub fn to_value(&self) -> Value {
        let panels: Map<String, Value> = self
            .panels
            .iter()
            .map(|(id, pane)| {
                (
                    id.clone(),
                    json!({
                        "id": id,
                        "contentComponent": "pane",
                        "title": pane.title(),
                        "params": { "pane": pane.to_value() },
                        "renderer": "always",
                        "minimumWidth": crate::MIN_WIDTH,
                        "minimumHeight": crate::MIN_HEIGHT,
                    }),
                )
            })
            .collect();
        let mut out = json!({
            "panels": panels,
            "grid": {
                "root": node_value(&self.grid.root),
                "width": self.grid.width,
                "height": self.grid.height,
                "orientation": match self.grid.orientation { Orientation::Horizontal => "HORIZONTAL", Orientation::Vertical => "VERTICAL" },
            },
        });
        if let Some(active) = &self.active_group {
            out["activeGroup"] = Value::String(active.clone());
        }
        if !self.floating.is_empty() {
            out["floatingGroups"] = Value::Array(self.floating.iter().map(floating_value).collect());
        }
        if !self.opacity.is_empty() {
            out["groupOpacity"] = json!(self.opacity);
        }
        if !self.blur.is_empty() {
            out["groupBlur"] = json!(self.blur);
        }
        if !self.minimized.is_empty() {
            out["minimizedGroups"] = Value::Array(self.minimized.iter().map(minimized_value).collect());
        }
        out
    }

    /// Reads layout JSON structurally, without [`decode_layout`]'s checks:
    /// for fixtures and for sizing preferences already validated with their
    /// layout. Panels without a readable descriptor get an empty kind.
    pub fn from_value_unchecked(value: &Value) -> Option<Layout> {
        let object = value.as_object()?;
        let mut panels = BTreeMap::new();
        for (id, entry) in object.get("panels")?.as_object()? {
            let pane = entry
                .get("params")
                .and_then(|params| params.get("pane"))
                .and_then(|pane| {
                    let kind = pane.get("kind")?.as_str()?.to_owned();
                    Some(PaneDescriptor {
                        kind,
                        resource: pane.get("resource").and_then(Value::as_str).map(str::to_owned),
                        state: pane.get("state").and_then(Value::as_object).cloned().unwrap_or_default(),
                    })
                })
                .unwrap_or_else(|| PaneDescriptor::new(""));
            panels.insert(id.clone(), pane);
        }
        let grid = object.get("grid")?;
        fn node(raw: &Value) -> Option<GridNode> {
            let size = raw.get("size").and_then(Value::as_f64);
            let visible = raw.get("visible") != Some(&Value::Bool(false));
            let data = match raw.get("type")?.as_str()? {
                "branch" => NodeData::Branch(raw.get("data")?.as_array()?.iter().map(node).collect::<Option<_>>()?),
                "leaf" => {
                    let group = raw.get("data")?;
                    let views: Vec<String> = group.get("views")?.as_array()?.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect();
                    NodeData::Leaf(Group {
                        id: group.get("id")?.as_str()?.to_owned(),
                        active_view: group.get("activeView").and_then(Value::as_str).map(str::to_owned),
                        views,
                    })
                }
                _ => return None,
            };
            Some(GridNode { size, visible, data })
        }
        Some(Layout {
            panels,
            grid: Grid {
                root: node(grid.get("root")?)?,
                width: grid.get("width").and_then(Value::as_f64).unwrap_or(1200.),
                height: grid.get("height").and_then(Value::as_f64).unwrap_or(800.),
                orientation: if grid.get("orientation").and_then(Value::as_str) == Some("VERTICAL") {
                    Orientation::Vertical
                } else {
                    Orientation::Horizontal
                },
            },
            active_group: object.get("activeGroup").and_then(Value::as_str).map(str::to_owned),
            floating: object
                .get("floatingGroups")
                .and_then(Value::as_array)
                .map(|list| list.iter().filter_map(read_floating).collect())
                .unwrap_or_default(),
            opacity: read_opacity(object.get("groupOpacity")),
            blur: read_blur(object.get("groupBlur")),
            minimized: object
                .get("minimizedGroups")
                .and_then(Value::as_array)
                .map(|list| list.iter().filter_map(read_minimized).collect())
                .unwrap_or_default(),
        })
    }
}

/// Dockview's `{ data: { id, views, activeView }, position: { left, top,
/// width, height } }`, with the dock anchor beside it.
fn floating_value(floating: &FloatingGroup) -> Value {
    let group = &floating.group;
    let mut data = json!({ "id": group.id, "views": group.views });
    if let Some(active) = &group.active_view {
        data["activeView"] = Value::String(active.clone());
    }
    let b = floating.bounds;
    let mut out = json!({ "data": data, "position": { "left": b.x, "top": b.y, "width": b.width, "height": b.height } });
    if let Some(anchor) = &floating.anchor {
        out["anchor"] = anchor.to_value();
    }
    out
}

/// `{ data, position?, anchor? }`, as a floating group's, without a
/// position when it docks back.
fn minimized_value(minimized: &MinimizedGroup) -> Value {
    let group = &minimized.group;
    let mut data = json!({ "id": group.id, "views": group.views });
    if let Some(active) = &group.active_view {
        data["activeView"] = Value::String(active.clone());
    }
    let mut out = json!({ "data": data });
    if let Some(b) = minimized.bounds {
        out["position"] = json!({ "left": b.x, "top": b.y, "width": b.width, "height": b.height });
    }
    if let Some(anchor) = &minimized.anchor {
        out["anchor"] = anchor.to_value();
    }
    out
}

/// A minimized group as saved, unchecked beyond its shape.
fn read_minimized(raw: &Value) -> Option<MinimizedGroup> {
    let data = raw.get("data")?;
    let views: Vec<String> = data.get("views")?.as_array()?.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect();
    let bounds = raw.get("position").and_then(|position| {
        let number = |key: &str| position.get(key).and_then(Value::as_f64).filter(|n| n.is_finite());
        Some(Bounds::new(number("left")?, number("top")?, number("width")?, number("height")?)).filter(|b| b.width > 0. && b.height > 0.)
    });
    Some(MinimizedGroup {
        group: Group {
            id: data.get("id")?.as_str()?.to_owned(),
            active_view: data.get("activeView").and_then(Value::as_str).map(str::to_owned),
            views,
        },
        bounds,
        anchor: raw.get("anchor").and_then(DockAnchor::parse),
    })
}

/// Groups' blur choices as saved: booleans.
fn read_blur(value: Option<&Value>) -> BTreeMap<String, bool> {
    value
        .and_then(Value::as_object)
        .map(|map| map.iter().filter_map(|(id, v)| Some((id.clone(), v.as_bool()?))).take(400).collect())
        .unwrap_or_default()
}

/// Groups' opacities as saved: finite numbers, kept in range.
fn read_opacity(value: Option<&Value>) -> BTreeMap<String, f32> {
    value
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(id, v)| Some((id.clone(), v.as_f64().filter(|v| v.is_finite())? as f32)))
                .map(|(id, v)| (id, v.clamp(OPACITY_RANGE.0, OPACITY_RANGE.1)))
                .take(400)
                .collect()
        })
        .unwrap_or_default()
}

/// A floating group as saved, unchecked beyond its shape.
fn read_floating(raw: &Value) -> Option<FloatingGroup> {
    let data = raw.get("data")?;
    let views: Vec<String> = data.get("views")?.as_array()?.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect();
    let position = raw.get("position")?;
    let number = |key: &str| position.get(key).and_then(Value::as_f64).filter(|n| n.is_finite());
    let bounds = Bounds::new(number("left")?, number("top")?, number("width")?, number("height")?);
    if bounds.width <= 0. || bounds.height <= 0. {
        return None;
    }
    Some(FloatingGroup {
        group: Group {
            id: data.get("id")?.as_str()?.to_owned(),
            active_view: data.get("activeView").and_then(Value::as_str).map(str::to_owned),
            views,
        },
        bounds,
        anchor: raw.get("anchor").and_then(DockAnchor::parse),
    })
}

fn node_value(node: &GridNode) -> Value {
    let mut out = Map::new();
    match &node.data {
        NodeData::Leaf(group) => {
            out.insert("type".into(), "leaf".into());
            let mut data = json!({ "id": group.id, "views": group.views });
            if let Some(active) = &group.active_view {
                data["activeView"] = Value::String(active.clone());
            }
            out.insert("data".into(), data);
        }
        NodeData::Branch(children) => {
            out.insert("type".into(), "branch".into());
            out.insert("data".into(), Value::Array(children.iter().map(node_value).collect()));
        }
    }
    if let Some(size) = node.size {
        out.insert("size".into(), json!(size));
    }
    if !node.visible {
        out.insert("visible".into(), Value::Bool(false));
    }
    Value::Object(out)
}

/// The saved layout's version (`{ version: 1, layout }`).
pub const LAYOUT_VERSION: u64 = 1;

/// `decodeLayout`: checks a saved preference rather than trusting it. Rejects
/// other versions, unreadable descriptors, duplicate or stranded pane ids,
/// duplicate groups, empty groups, non-finite sizes and trees deeper than 20
/// or larger than 300 nodes or 100 panes. An active view or group that isn't
/// there falls back to the first.
pub fn decode_layout(value: &Value) -> Option<Layout> {
    let object = value.as_object()?;
    if object.get("version").and_then(Value::as_f64) != Some(LAYOUT_VERSION as f64) {
        return None;
    }
    let layout = object.get("layout")?.as_object()?;
    let raw_panels = layout.get("panels")?.as_object()?;
    let grid = layout.get("grid")?.as_object()?;
    if raw_panels.len() > 100 {
        return None;
    }
    let mut panels = BTreeMap::new();
    for (id, entry) in raw_panels {
        let entry = entry.as_object()?;
        if entry.get("id").and_then(Value::as_str) != Some(id.as_str()) || id.is_empty() {
            return None;
        }
        let params = entry.get("params")?.as_object()?;
        let pane = PaneDescriptor::parse(params.get("pane").unwrap_or(&Value::Null))?;
        panels.insert(id.clone(), pane);
    }
    let mut used = HashSet::new();
    let mut groups = HashSet::new();
    let mut count = 0;
    let size = |value: Option<&Value>| value.and_then(Value::as_f64).filter(|size| size.is_finite() && *size >= 0.);
    fn walk(
        raw: &Value,
        depth: usize,
        count: &mut usize,
        panels: &BTreeMap<String, PaneDescriptor>,
        used: &mut HashSet<String>,
        groups: &mut HashSet<String>,
        size: &dyn Fn(Option<&Value>) -> Option<f64>,
    ) -> Option<GridNode> {
        let raw = raw.as_object()?;
        *count += 1;
        if depth > 20 || *count > 300 {
            return None;
        }
        let visible = raw.get("visible") != Some(&Value::Bool(false));
        if raw.get("type").and_then(Value::as_str) == Some("branch")
            && let Some(children) = raw.get("data").and_then(Value::as_array)
        {
            let children =
                children.iter().map(|child| walk(child, depth + 1, count, panels, used, groups, size)).collect::<Option<Vec<_>>>()?;
            return Some(GridNode { size: size(raw.get("size")), visible, data: NodeData::Branch(children) });
        }
        if raw.get("type").and_then(Value::as_str) != Some("leaf") {
            return None;
        }
        let group = raw.get("data")?.as_object()?;
        let id = group.get("id")?.as_str()?;
        let views_raw = group.get("views")?.as_array()?;
        if groups.contains(id) || views_raw.is_empty() {
            return None;
        }
        groups.insert(id.to_owned());
        let mut views = Vec::new();
        for view in views_raw {
            let view = view.as_str()?;
            if !panels.contains_key(view) || used.contains(view) {
                return None;
            }
            used.insert(view.to_owned());
            views.push(view.to_owned());
        }
        let active = group
            .get("activeView")
            .and_then(Value::as_str)
            .filter(|active| views.iter().any(|view| view == active))
            .map(str::to_owned)
            .or_else(|| views.first().cloned());
        Some(GridNode {
            size: size(raw.get("size")),
            visible,
            data: NodeData::Leaf(Group { id: id.to_owned(), views, active_view: active }),
        })
    }
    let root = walk(grid.get("root")?, 0, &mut count, &panels, &mut used, &mut groups, &size)?;
    let mut floating = Vec::new();
    if let Some(list) = layout.get("floatingGroups") {
        let list = list.as_array()?;
        if list.len() > MAX_FLOATING {
            return None;
        }
        for raw in list {
            let mut float = read_floating(raw)?;
            let group = &mut float.group;
            if group.id.is_empty() || groups.contains(&group.id) || group.views.is_empty() {
                return None;
            }
            for view in &group.views {
                if !panels.contains_key(view) || !used.insert(view.clone()) {
                    return None;
                }
            }
            if !group.active_view.as_ref().is_some_and(|active| group.views.contains(active)) {
                group.active_view = group.views.first().cloned();
            }
            groups.insert(group.id.clone());
            floating.push(float);
        }
    }
    let mut minimized = Vec::new();
    if let Some(list) = layout.get("minimizedGroups") {
        let list = list.as_array()?;
        if list.len() > 100 {
            return None;
        }
        for raw in list {
            let mut item = read_minimized(raw)?;
            let group = &mut item.group;
            if group.id.is_empty() || groups.contains(&group.id) || group.views.is_empty() {
                return None;
            }
            for view in &group.views {
                if !panels.contains_key(view) || !used.insert(view.clone()) {
                    return None;
                }
            }
            if !group.active_view.as_ref().is_some_and(|active| group.views.contains(active)) {
                group.active_view = group.views.first().cloned();
            }
            groups.insert(group.id.clone());
            minimized.push(item);
        }
    }
    if used.len() != panels.len() {
        return None;
    }
    let active_group = layout
        .get("activeGroup")
        .and_then(Value::as_str)
        .filter(|id| groups.contains(*id) && !minimized.iter().any(|m: &MinimizedGroup| m.group.id == *id))
        .map(str::to_owned);
    Some(Layout {
        panels,
        grid: Grid {
            root,
            width: size(grid.get("width")).unwrap_or(1200.),
            height: size(grid.get("height")).unwrap_or(800.),
            orientation: if grid.get("orientation").and_then(Value::as_str) == Some("VERTICAL") {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            },
        },
        active_group,
        floating,
        // Only the groups that are there.
        opacity: read_opacity(layout.get("groupOpacity")).into_iter().filter(|(id, _)| groups.contains(id)).collect(),
        blur: read_blur(layout.get("groupBlur")).into_iter().filter(|(id, _)| groups.contains(id)).collect(),
        minimized,
    })
}

/// The saved form `decode_layout` reads: `{ version: 1, layout }`.
pub fn encode_layout(layout: &Layout) -> Value {
    json!({ "version": LAYOUT_VERSION, "layout": layout.to_value() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(id: &str, resource: &str) -> Value {
        json!({ "id": id, "params": { "pane": PaneDescriptor::note(resource, false).to_value() }, "contentComponent": "pane" })
    }
    fn leaf(id: &str, views: &[&str]) -> Value {
        json!({ "type": "leaf", "data": { "id": id, "views": views, "activeView": views[0] }, "size": 400 })
    }
    fn fixture() -> Value {
        json!({ "version": 1, "layout": { "panels": { "a": pane("a", "Course.md"), "b": pane("b", "Course.md") },
            "grid": { "root": { "type": "branch", "data": [leaf("left", &["a"]), { "type": "branch", "data": [leaf("right", &["b"])] }] } },
            "activeGroup": "right" } })
    }

    #[test]
    fn restores_stable_view_identities_and_nested_placement_independently_of_a_shared_resource() {
        let decoded = decode_layout(&fixture()).unwrap();
        assert_eq!(decoded.active_group.as_deref(), Some("right"));
        assert_eq!(decoded.panels.keys().collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(decoded.panels["a"].resource, decoded.panels["b"].resource);
    }

    #[test]
    fn rejects_duplicate_and_stranded_pane_identities_instead_of_silently_losing_views() {
        let mut duplicate = fixture();
        duplicate["layout"]["grid"]["root"]["data"] = json!([leaf("left", &["a"]), leaf("right", &["a"])]);
        assert!(decode_layout(&duplicate).is_none());
        let mut stranded = fixture();
        stranded["layout"]["grid"]["root"]["data"] = json!([leaf("left", &["a"])]);
        assert!(decode_layout(&stranded).is_none());
        let mut version = fixture();
        version["version"] = json!(99);
        assert!(decode_layout(&version).is_none());
        assert!(decode_layout(&json!({ "version": 1, "layout": null })).is_none());
    }

    #[test]
    fn retains_future_pane_resources_and_state_without_treating_a_position_as_a_source() {
        let future =
            json!({ "kind": "conversation", "resource": "session-42", "state": { "workingDirectory": "Course", "contextPaneId": "a" } });
        assert_eq!(PaneDescriptor::parse(&future).unwrap().to_value(), future);
        assert!(PaneDescriptor::parse(&json!({ "kind": "note", "state": {} })).is_none());
        assert!(!PaneDescriptor::parse(&future).unwrap().is_preview());
        assert!(PaneDescriptor::note("A.md", false).is_preview());
    }

    #[test]
    fn rejects_bad_sizes_depth_and_empty_groups() {
        let mut empty = fixture();
        empty["layout"]["grid"]["root"]["data"][0]["data"]["views"] = json!([]);
        assert!(decode_layout(&empty).is_none());
        // Non-finite or negative sizes are dropped, not trusted.
        let mut negative = fixture();
        negative["layout"]["grid"]["root"]["data"][0]["size"] = json!(-5);
        assert_eq!(decode_layout(&negative).unwrap().grid.root.children()[0].size, None);
        // A tree deeper than 20 is refused.
        let mut deep = leaf("left", &["a"]);
        for _ in 0..22 {
            deep = json!({ "type": "branch", "data": [deep] });
        }
        let mut layout = fixture();
        layout["layout"]["grid"]["root"] = json!({ "type": "branch", "data": [deep, leaf("right", &["b"])] });
        assert!(decode_layout(&layout).is_none());
        // An active view that isn't in its group falls back to the first.
        let mut active = fixture();
        active["layout"]["grid"]["root"]["data"][0]["data"]["activeView"] = json!("b");
        assert_eq!(decode_layout(&active).unwrap().groups()[0].active_view.as_deref(), Some("a"));
        let mut group = fixture();
        group["layout"]["activeGroup"] = json!("missing");
        assert_eq!(decode_layout(&group).unwrap().active_group, None);
    }

    #[test]
    fn keeps_groups_opacity_in_range_and_only_for_groups_that_are_there() {
        let mut saved = fixture();
        saved["layout"]["groupOpacity"] = json!({ "left": 0.5, "right": 0.05, "gone": 0.7, "bad": "x" });
        let decoded = decode_layout(&saved).unwrap();
        assert_eq!(decoded.opacity.get("left"), Some(&0.5));
        assert_eq!(decoded.opacity.get("right"), Some(&OPACITY_RANGE.0));
        assert_eq!(decoded.opacity.len(), 2);
        assert_eq!(decode_layout(&encode_layout(&decoded)).unwrap(), decoded);
        // Plans keep them.
        let swapped = crate::geometry::plan_swap(&decoded, "left", "right").unwrap().layout;
        assert_eq!(swapped.opacity, decoded.opacity);
        // Blur choices too.
        let mut saved = fixture();
        saved["layout"]["groupBlur"] = json!({ "left": false, "gone": false, "bad": 3 });
        let decoded = decode_layout(&saved).unwrap();
        assert_eq!(decoded.blur.into_iter().collect::<Vec<_>>(), [("left".to_owned(), false)]);
    }

    #[test]
    fn round_trips_through_the_saved_form() {
        let decoded = decode_layout(&fixture()).unwrap();
        assert_eq!(decode_layout(&encode_layout(&decoded)).unwrap(), decoded);
    }

    #[test]
    fn titles_follow_pane_title() {
        assert_eq!(PaneDescriptor::note("Folder/Daily.MD", false).title(), "Daily");
        assert_eq!(PaneDescriptor::new("files").title(), "Files");
        assert_eq!(PaneDescriptor::new("mystery").title(), "mystery");
    }
}
