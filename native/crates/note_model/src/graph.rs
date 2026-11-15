//! The vault graph's model (`src/graph/model.ts`, `projection.ts` and the
//! camera rules of `canvas.ts`): an undirected, deduplicated note graph
//! built with the page resolver note navigation uses, its filters and
//! local neighbourhoods, and the flat camera.
//!
//! - **Edges** come from each note's references (wiki and Markdown links,
//!   aliases, page-backed tags, heading and block fragments, all resolved to
//!   their note). Self links, ambiguous or unresolved names and attachments
//!   are left out. Tags without a note become tag nodes (`tag:<name>`),
//!   shown only when the filter asks for them; a pair joined by both a link
//!   and a tag keeps the link.
//! - **Projection:** [`GraphNote`] holds only what the graph depends on
//!   (aliases, tags, the sorted unique reference targets), so
//!   [`GraphCatalog::key`] is unchanged by prose edits and the layout isn't
//!   restarted for them.
//! - Nodes and edges are indices, not ids, so the layout and the canvas
//!   share them without lookups.

use crate::rename::{PageResolver, page_link};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

/// What the graph needs of a note (`GraphNote`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct GraphNote {
    pub path: String,
    pub title: String,
    pub aliases: Vec<String>,
    pub tags: Vec<String>,
    /// Reference targets, sorted and deduplicated (excerpts and offsets are
    /// stripped, as `graphProjection` strips them).
    pub references: Vec<String>,
}

impl GraphNote {
    /// A note's projection from its raw reference targets.
    pub fn new(
        path: &str,
        title: &str,
        aliases: Vec<String>,
        tags: Vec<String>,
        references: impl IntoIterator<Item = String>,
    ) -> GraphNote {
        let mut references: Vec<String> = references.into_iter().collect();
        references.sort();
        references.dedup();
        GraphNote { path: path.to_owned(), title: title.to_owned(), aliases, tags, references }
    }

    /// A note's projection from its text (`noteReferences`, `extractTags`,
    /// `pageAliases` over `knowledgeText`), for unsaved drafts and tests.
    pub fn from_text(path: &str, title: &str, text: &str) -> GraphNote {
        let knowledge = crate::references::knowledge_text(text);
        let note = crate::activity::activity_note(path, title, &knowledge, 0., 0.);
        GraphNote::new(path, title, note.aliases, note.tags, note.references)
    }
}

/// The catalog the graph is built from (`GraphCatalog`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct GraphCatalog {
    pub root: String,
    /// Sorted by path.
    pub notes: Vec<GraphNote>,
    pub folders: Vec<String>,
    /// Every file, attachments included (`linkPaths`).
    pub files: Vec<String>,
}

impl GraphCatalog {
    /// Sorts the parts, so equal vaults compare and hash equal.
    pub fn normalize(mut self) -> GraphCatalog {
        self.notes.sort_by(|a, b| a.path.cmp(&b.path));
        self.folders.sort();
        self.files.sort();
        self
    }

    /// A hash of everything the graph depends on: equal keys build equal graphs.
    pub fn key(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.hash(&mut hasher);
        hasher.finish()
    }

    /// The catalog with some notes replaced (unsaved drafts' projections).
    pub fn with_drafts(&self, drafts: &[GraphNote]) -> GraphCatalog {
        if drafts.is_empty() {
            return self.clone();
        }
        let by_path: HashMap<&str, &GraphNote> = drafts.iter().map(|d| (d.path.as_str(), d)).collect();
        let notes = self.notes.iter().map(|note| by_path.get(note.path.as_str()).map_or_else(|| note.clone(), |d| (*d).clone())).collect();
        GraphCatalog { notes, ..self.clone() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphNode {
    /// The note's path, or `tag:<lowercased name>`.
    pub id: String,
    pub title: String,
    /// The note's path; `None` for a tag without a note.
    pub path: Option<String>,
    pub tag: bool,
    /// Connections in this graph.
    pub degree: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GraphEdge {
    /// Indices into the nodes, `source < target` by id.
    pub source: u32,
    pub target: u32,
    /// Made only by tags (no link joins the pair).
    pub tag: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GraphData {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

impl GraphData {
    /// Each node's neighbours, as indices.
    pub fn neighbors(&self) -> Vec<Vec<u32>> {
        let mut out = vec![Vec::new(); self.nodes.len()];
        for edge in &self.edges {
            out[edge.source as usize].push(edge.target);
            out[edge.target as usize].push(edge.source);
        }
        out
    }

    /// The note list's order: visible degree, then title (`localeCompare`).
    pub fn list_order(&self) -> Vec<u32> {
        let mut order: Vec<u32> = (0..self.nodes.len() as u32).collect();
        order.sort_by(|&a, &b| {
            let (a, b) = (&self.nodes[a as usize], &self.nodes[b as usize]);
            b.degree.cmp(&a.degree).then_with(|| crate::collate::LOCALE.compare(&a.title, &b.title))
        });
        order
    }
}

/// `GraphFilter`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GraphFilter {
    /// Tags without a note.
    pub tags: bool,
    /// Unlinked notes.
    pub orphans: bool,
    pub query: String,
    /// The node whose neighbourhood is shown; empty for the whole vault.
    pub focus: String,
    /// 1–3 connections.
    pub depth: u8,
}

impl Default for GraphFilter {
    fn default() -> GraphFilter {
        GraphFilter { tags: false, orphans: true, query: String::new(), focus: String::new(), depth: 1 }
    }
}

impl GraphFilter {
    /// The pane state's filter (`GraphPane`'s defaults and clamping).
    pub fn from_state(state: &Map<String, Value>) -> GraphFilter {
        let text = |key: &str| state.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
        GraphFilter {
            query: text("query"),
            focus: text("focus"),
            tags: state.get("tags") == Some(&Value::Bool(true)),
            orphans: state.get("orphans") != Some(&Value::Bool(false)),
            depth: state.get("depth").and_then(Value::as_f64).map_or(1, |d| d.clamp(1., 3.) as u8),
        }
    }
}

/// `buildGraph(vault)`: one node per note, tag nodes for tags without a
/// note, and one undirected edge per connected pair.
pub fn build_graph(catalog: &GraphCatalog) -> GraphData {
    let notes: Vec<(String, Vec<String>)> = catalog.notes.iter().map(|n| (n.path.clone(), n.aliases.clone())).collect();
    let resolver = PageResolver::new(&catalog.root, &notes, &catalog.folders, &catalog.files);
    let mut nodes: Vec<GraphNode> = catalog
        .notes
        .iter()
        .map(|n| GraphNode { id: n.path.clone(), title: n.title.clone(), path: Some(n.path.clone()), tag: false, degree: 0 })
        .collect();
    let mut index: HashMap<String, u32> = nodes.iter().enumerate().map(|(i, n)| (n.id.clone(), i as u32)).collect();
    let mut edges: Vec<GraphEdge> = Vec::new();
    let mut pairs: HashMap<(u32, u32), usize> = HashMap::new();
    let mut connect = |nodes: &[GraphNode], edges: &mut Vec<GraphEdge>, from: u32, to: u32, tag: bool| {
        if from == to {
            return;
        }
        let (a, b) = if nodes[from as usize].id < nodes[to as usize].id { (from, to) } else { (to, from) };
        match pairs.get(&(a, b)) {
            Some(&at) => edges[at].tag = tag && edges[at].tag,
            None => {
                pairs.insert((a, b), edges.len());
                edges.push(GraphEdge { source: a, target: b, tag });
            }
        }
    };
    for (from, note) in catalog.notes.iter().enumerate() {
        let from = from as u32;
        for target in &note.references {
            if let Some(path) = resolver.resolve(&note.path, target)
                && let Some(&to) = index.get(&path)
            {
                connect(&nodes, &mut edges, from, to, false);
            }
        }
        for tag in &note.tags {
            let id = match resolver.resolve_state(&note.path, &page_link(tag)) {
                // Ambiguous names must not create false connections.
                Some(None) => continue,
                Some(Some(path)) => path,
                None => format!("tag:{}", tag.to_lowercase()),
            };
            let to = match index.get(&id) {
                Some(&to) => to,
                // A path that isn't a note (an attachment) is no node.
                None if !id.starts_with("tag:") => continue,
                None => {
                    let at = nodes.len() as u32;
                    nodes.push(GraphNode { id: id.clone(), title: format!("#{tag}"), path: None, tag: true, degree: 0 });
                    index.insert(id, at);
                    at
                }
            };
            connect(&nodes, &mut edges, from, to, true);
        }
    }
    for edge in &edges {
        nodes[edge.source as usize].degree += 1;
        nodes[edge.target as usize].degree += 1;
    }
    GraphData { nodes, edges }
}

/// `filterGraph(graph, filter)`: tags, the neighbourhood, the text filter,
/// then unlinked notes, with degrees counted in what remains.
pub fn filter_graph(graph: &GraphData, filter: &GraphFilter) -> GraphData {
    let n = graph.nodes.len();
    let mut keep: Vec<bool> = graph.nodes.iter().map(|node| filter.tags || !node.tag).collect();
    let edges: Vec<&GraphEdge> = graph.edges.iter().filter(|e| filter.tags || !e.tag).collect();
    if !filter.focus.is_empty() {
        let mut neighbors: Vec<Vec<u32>> = vec![Vec::new(); n];
        for edge in &edges {
            neighbors[edge.source as usize].push(edge.target);
            neighbors[edge.target as usize].push(edge.source);
        }
        let mut near = vec![false; n];
        if let Some(focus) = graph.nodes.iter().position(|node| node.id == filter.focus) {
            near[focus] = true;
            let mut frontier = vec![focus as u32];
            for _ in 0..filter.depth.clamp(1, 3) {
                let mut next = Vec::new();
                for id in frontier {
                    for &other in &neighbors[id as usize] {
                        if !near[other as usize] {
                            near[other as usize] = true;
                            next.push(other);
                        }
                    }
                }
                frontier = next;
            }
        }
        for (k, near) in keep.iter_mut().zip(near) {
            *k &= near;
        }
    }
    let words: Vec<String> = filter.query.trim().to_lowercase().split_whitespace().map(str::to_owned).collect();
    if !words.is_empty() {
        for (i, node) in graph.nodes.iter().enumerate() {
            if keep[i] {
                let text = format!("{} {}", node.title, node.path.as_deref().unwrap_or("")).to_lowercase();
                keep[i] = words.iter().all(|word| text.contains(word.as_str()));
            }
        }
    }
    let mut degree = vec![0u32; n];
    let kept: Vec<&GraphEdge> = edges.into_iter().filter(|e| keep[e.source as usize] && keep[e.target as usize]).collect();
    for edge in &kept {
        degree[edge.source as usize] += 1;
        degree[edge.target as usize] += 1;
    }
    let mut remap = vec![u32::MAX; n];
    let mut nodes = Vec::new();
    for (i, node) in graph.nodes.iter().enumerate() {
        if keep[i] && (filter.orphans || degree[i] > 0) {
            remap[i] = nodes.len() as u32;
            nodes.push(GraphNode { degree: degree[i], ..node.clone() });
        }
    }
    let edges =
        kept.into_iter().map(|e| GraphEdge { source: remap[e.source as usize], target: remap[e.target as usize], tag: e.tag }).collect();
    GraphData { nodes, edges }
}

/// The flat graph's camera (`GraphCamera`): the world point at the view's
/// centre is `(-x, -y)`, drawn `scale` pixels per unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    /// An explicit Fit, which follows resizing and the settling layout
    /// until a manual pan or zoom.
    pub automatic: bool,
}

pub const MIN_SCALE: f32 = 0.04;
pub const MAX_SCALE: f32 = 6.;

impl Default for Camera {
    fn default() -> Camera {
        Camera { x: 0., y: 0., scale: 1., automatic: false }
    }
}

impl Camera {
    /// `readCamera(value)`: a saved camera, if valid.
    pub fn read(value: Option<&Value>) -> Option<Camera> {
        let object = value?.as_object()?;
        let number = |key: &str| object.get(key)?.as_f64().filter(|n| n.is_finite());
        let (x, y, scale) = (number("x")?, number("y")?, number("scale")?);
        if !(f64::from(MIN_SCALE)..=f64::from(MAX_SCALE)).contains(&scale) {
            return None;
        }
        Some(Camera { x: x as f32, y: y as f32, scale: scale as f32, automatic: object.get("automatic") == Some(&Value::Bool(true)) })
    }

    pub fn to_value(self) -> Value {
        let mut map = Map::new();
        map.insert("x".into(), Value::from(f64::from(self.x)));
        map.insert("y".into(), Value::from(f64::from(self.y)));
        map.insert("scale".into(), Value::from(f64::from(self.scale)));
        if self.automatic {
            map.insert("automatic".into(), Value::Bool(true));
        } else {
            // `{ ...camera, automatic: false }` after a pan.
            map.insert("automatic".into(), Value::Bool(false));
        }
        Value::Object(map)
    }

    /// `fit()`: frames `positions` (x, y pairs) in a `width` × `height` view.
    pub fn fit(positions: &[f32], width: f32, height: f32) -> Option<Camera> {
        if positions.len() < 2 {
            return None;
        }
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for point in positions.chunks_exact(2) {
            min_x = min_x.min(point[0]);
            max_x = max_x.max(point[0]);
            min_y = min_y.min(point[1]);
            max_y = max_y.max(point[1]);
        }
        let scale = ((width - 100.) / (max_x - min_x).max(100.)).min((height - 100.) / (max_y - min_y).max(100.)).min(1.6).max(MIN_SCALE);
        Some(Camera { x: -(min_x + max_x) / 2., y: -(min_y + max_y) / 2., scale, automatic: true })
    }

    /// `zoom(factor, cx, cy)`: about a view point, clamped.
    pub fn zoom(self, factor: f32, cx: f32, cy: f32, width: f32, height: f32) -> Camera {
        let next = (self.scale * factor).clamp(MIN_SCALE, MAX_SCALE);
        Camera {
            x: self.x + (cx - width / 2.) * (1. / next - 1. / self.scale),
            y: self.y + (cy - height / 2.) * (1. / next - 1. / self.scale),
            scale: next,
            automatic: false,
        }
    }

    /// A world point on the view.
    pub fn to_view(&self, x: f32, y: f32, width: f32, height: f32) -> (f32, f32) {
        ((x + self.x) * self.scale + width / 2., (y + self.y) * self.scale + height / 2.)
    }

    /// A view point in the world.
    pub fn to_world(&self, x: f32, y: f32, width: f32, height: f32) -> (f32, f32) {
        ((x - width / 2.) / self.scale - self.x, (y - height / 2.) / self.scale - self.y)
    }
}

/// A node's drawn radius in world units (`radius(i)` in `canvas.ts`).
pub fn node_radius(degree: u32) -> f32 {
    3.5 + ((degree as f32).sqrt() * 1.5).min(9.)
}

/// A node's collision radius in the layout (`graph.worker.ts`).
pub fn collision_radius(degree: u32) -> f32 {
    7. + ((degree as f32).sqrt() * 2.).min(10.)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(path: &str, content: &str, aliases: &[&str]) -> GraphNote {
        let mut note = GraphNote::from_text(path, path.trim_end_matches(".md"), content);
        note.aliases = aliases.iter().map(|a| (*a).to_owned()).collect();
        note
    }

    fn catalog(notes: Vec<GraphNote>) -> GraphCatalog {
        GraphCatalog { root: "/vault".into(), notes, folders: Vec::new(), files: vec!["paper.pdf".into()] }.normalize()
    }

    fn ids(graph: &GraphData) -> Vec<&str> {
        graph.nodes.iter().map(|n| n.id.as_str()).collect()
    }

    fn pairs(graph: &GraphData) -> Vec<(&str, &str, bool)> {
        graph
            .edges
            .iter()
            .map(|e| (graph.nodes[e.source as usize].id.as_str(), graph.nodes[e.target as usize].id.as_str(), e.tag))
            .collect()
    }

    #[test]
    fn resolves_aliases_relative_links_and_fragments_and_excludes_the_rest() {
        let graph = build_graph(&catalog(vec![
            note("a.md", "[[Alias]] [[b#^block]] [b](b.md) [[a]] [[Missing]] [[paper.pdf]] `[[c]]` [[dup]]", &[]),
            note("b.md", "[[a]]", &["Alias"]),
            note("c.md", "", &[]),
            note("x/dup.md", "", &[]),
            note("y/dup.md", "", &[]),
        ]));
        assert_eq!(pairs(&graph), [("a.md", "b.md", false)]);
        assert_eq!(graph.nodes.iter().find(|n| n.id == "a.md").unwrap().degree, 1);
    }

    #[test]
    fn adds_unbacked_tags_optionally_while_page_backed_tags_link_pages() {
        let graph = build_graph(&catalog(vec![note("a.md", "#Topic #Missing", &[]), note("Topic.md", "", &[])]));
        assert_eq!(graph.nodes.len(), 3);
        let defaults = GraphFilter::default();
        assert_eq!(filter_graph(&graph, &defaults).edges.len(), 1);
        assert_eq!(filter_graph(&graph, &GraphFilter { tags: true, ..defaults.clone() }).edges.len(), 2);
        assert_eq!(filter_graph(&graph, &GraphFilter { orphans: false, ..defaults.clone() }).nodes.len(), 2);
        let missing = filter_graph(&graph, &GraphFilter { tags: true, query: "missing".into(), ..defaults });
        assert!(missing.nodes[0].tag && missing.nodes[0].id == "tag:missing" && missing.nodes[0].path.is_none());
    }

    #[test]
    fn keeps_a_link_when_the_pair_also_has_a_tag() {
        let graph = build_graph(&catalog(vec![note("a.md", "[[Topic]] #Topic", &[]), note("Topic.md", "", &[])]));
        assert_eq!(pairs(&filter_graph(&graph, &GraphFilter::default())), [("Topic.md", "a.md", false)]);
    }

    #[test]
    fn bounded_neighbourhoods_then_filters_and_counts_visible_connections() {
        let graph = build_graph(&catalog(vec![
            note("a.md", "[[b]]", &[]),
            note("b.md", "[[c]]", &[]),
            note("c.md", "[[d]]", &[]),
            note("d.md", "", &[]),
            note("orphan.md", "", &[]),
        ]));
        let defaults = GraphFilter::default();
        assert_eq!(ids(&filter_graph(&graph, &GraphFilter { focus: "a.md".into(), ..defaults.clone() })), ["a.md", "b.md"]);
        assert_eq!(
            ids(&filter_graph(&graph, &GraphFilter { focus: "a.md".into(), depth: 2, ..defaults.clone() })),
            ["a.md", "b.md", "c.md"]
        );
        assert_eq!(
            ids(&filter_graph(&graph, &GraphFilter { focus: "b.md".into(), depth: 9, ..defaults.clone() })),
            ["a.md", "b.md", "c.md", "d.md"]
        );
        assert_eq!(filter_graph(&graph, &GraphFilter { orphans: false, ..defaults.clone() }).nodes.len(), 4);
        assert_eq!(filter_graph(&graph, &GraphFilter { query: "b".into(), ..defaults.clone() }).nodes[0].degree, 0);
        assert!(filter_graph(&graph, &GraphFilter { query: "absent".into(), ..defaults.clone() }).nodes.is_empty());
        assert!(filter_graph(&graph, &GraphFilter { focus: "gone.md".into(), ..defaults }).nodes.is_empty());
    }

    #[test]
    fn tag_neighbourhoods_and_the_list_order() {
        let graph = build_graph(&catalog(vec![
            note("a.md", "#idea [[b]]", &[]),
            note("b.md", "#idea", &[]),
            note("c.md", "#idea", &[]),
            note("d.md", "", &[]),
        ]));
        let around = filter_graph(&graph, &GraphFilter { tags: true, focus: "tag:idea".into(), ..GraphFilter::default() });
        assert_eq!(ids(&around), ["a.md", "b.md", "c.md", "tag:idea"]);
        let order: Vec<&str> = around.list_order().into_iter().map(|i| around.nodes[i as usize].title.as_str()).collect();
        assert_eq!(order, ["#idea", "a", "b", "c"]);
    }

    #[test]
    fn a_ten_thousand_note_ring() {
        let notes: Vec<GraphNote> = (0..10_000)
            .map(|i| {
                GraphNote::new(&format!("{i}.md"), &i.to_string(), Vec::new(), Vec::new(), [page_link(&((i + 1) % 10_000).to_string())])
            })
            .collect();
        let started = std::time::Instant::now();
        let graph = build_graph(&catalog(notes));
        let around = filter_graph(&graph, &GraphFilter { focus: "500.md".into(), depth: 2, ..GraphFilter::default() });
        assert_eq!(graph.edges.len(), 10_000);
        assert_eq!(around.nodes.len(), 5);
        assert!(started.elapsed().as_secs_f64() < 2.);
    }

    #[test]
    fn prose_edits_keep_the_key_and_link_edits_change_it() {
        let first = catalog(vec![note("a.md", "Some prose [[b]]", &[]), note("b.md", "", &[])]);
        let prose = catalog(vec![note("a.md", "Different prose, longer now. [[b]] and [[b]] again", &[]), note("b.md", "", &[])]);
        assert_eq!(first.key(), prose.key());
        let unlinked = catalog(vec![note("a.md", "No links", &[]), note("b.md", "", &[])]);
        assert_ne!(first.key(), unlinked.key());
        let drafted = first.with_drafts(&[note("a.md", "No links", &[])]);
        assert_eq!(drafted.key(), unlinked.key());
    }

    #[test]
    fn reads_filters_from_pane_state() {
        let state: Map<String, Value> =
            serde_json::from_str(r#"{"query":"x","focus":"a.md","tags":true,"orphans":false,"depth":7}"#).unwrap();
        assert_eq!(
            GraphFilter::from_state(&state),
            GraphFilter { query: "x".into(), focus: "a.md".into(), tags: true, orphans: false, depth: 3 }
        );
        assert_eq!(GraphFilter::from_state(&Map::new()), GraphFilter::default());
    }

    #[test]
    fn rejects_invalid_cameras_and_frames_and_zooms() {
        let value: Value = serde_json::from_str(r#"{"x":0,"y":0,"scale":1}"#).unwrap();
        assert_eq!(Camera::read(Some(&value)), Some(Camera::default()));
        for bad in [r#"null"#, r#"{}"#, r#"{"x":0,"y":0,"scale":-2}"#, r#"{"x":0,"y":0,"scale":7}"#, r#"{"x":"0","y":0,"scale":1}"#] {
            assert_eq!(Camera::read(Some(&serde_json::from_str(bad).unwrap())), None, "{bad}");
        }
        let saved = Camera { x: -100., y: -200., scale: 1.6, automatic: true };
        assert_eq!(Camera::read(Some(&saved.to_value())), Some(saved));
        // One point: centred, at the 1.6 cap.
        assert_eq!(Camera::fit(&[100., 200.], 600., 400.), Some(saved));
        let wide = Camera::fit(&[-500., 0., 500., 0.], 600., 400.).unwrap();
        assert!((wide.scale - 0.5).abs() < 1e-6 && wide.x == 0.);
        // Zooming keeps the point under the pointer.
        let camera = Camera { x: 10., y: -20., scale: 1., automatic: true };
        let before = camera.to_world(400., 100., 600., 400.);
        let zoomed = camera.zoom(1.25, 400., 100., 600., 400.);
        let after = zoomed.to_world(400., 100., 600., 400.);
        assert!((before.0 - after.0).abs() < 1e-3 && (before.1 - after.1).abs() < 1e-3 && !zoomed.automatic);
        assert_eq!(camera.zoom(100., 0., 0., 600., 400.).scale, MAX_SCALE);
        assert_eq!(camera.zoom(0.0001, 0., 0., 600., 400.).scale, MIN_SCALE);
    }
}
