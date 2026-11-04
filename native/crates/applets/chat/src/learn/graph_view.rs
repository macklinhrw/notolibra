//! A lesson's graph, laid out by physics as the Vault graph is
//! (`note_model::graph_layout`, d3-force's algorithms): circles joined by
//! what each atom requires, and each test to the skills it tests.
//!
//! - **Nodes** are circles in the theme's kind colours: skills in the
//!   accent, memories in the warning colour (amber in most themes, so they
//!   read apart from skills in every theme), tests neutral and smaller. A ring
//!   around each shows its mastery (or a test's score), green once
//!   mastered. Nothing is locked or faint (October 31, 2026).
//! - **Order:** physics with a layered target per node
//!   (`Simulation::set_targets`), so the graph reads left to right as the
//!   lesson does. A node's column is its depth (`learn::graph`: right of
//!   everything it requires, held firmly); its row is its place in that
//!   column (by the lesson's sequence, then near its prerequisites, held
//!   softly, so links and spacing can still move it). Each column is
//!   centred. Skills and tests make the main band.
//! - **Memory clouds:** memory atoms are smaller, and gather below the main
//!   band in clouds, one per level: a memory's level is its column, the one
//!   after the skills it builds on, so each cloud holds the facts that
//!   level's objectives use. A cloud's memories are a cluster ([`cluster`]:
//!   staggered rows, about as tall as wide), and the clouds sit side by
//!   side under the graph, each near its column. A cloud is an organic region in the memories'
//!   colour: a smooth curve through the hull of a soft, gently wavy ellipse
//!   around each member and its label, so one memory makes a rounded cloud
//!   and a cluster a flowing one, smoothed so no corner shows, following
//!   the members as they move. Flat, with a dashed edge and its caption
//!   above it. A group pull (`Simulation::set_groups`) keeps each cloud
//!   together; memories' edges are drawn but don't pull them out of it.
//! - **Edges** are curves from a prerequisite to what builds on it, leaving
//!   and arriving horizontally (dashed into a test, which nothing builds
//!   on); those of the hovered or selected node are stronger.
//! - **Physics** runs on the UI thread (a lesson is tens of nodes, a tick
//!   a few microseconds): warmed before the first frame, then ticked each
//!   frame until it settles. Notes edited on disk keep the nodes already
//!   placed where they are.
//! - **Gestures:** a click selects, a double click opens the note; dragging
//!   a node moves it (pinned until released); dragging the background pans;
//!   the wheel and a pinch zoom about the pointer. Until the camera is moved
//!   by hand it follows the layout, fitting the graph to the pane.

use gpui_kit::*;
use note_model::graph::Camera;
use note_model::graph_layout::Simulation;
use std::collections::HashMap;
use std::time::Duration;

/// What a node is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Skill,
    Memory,
    Test,
    /// An assignment: long-form work testing several skills.
    Assignment,
}

impl NodeKind {
    /// Its circle's radius, in layout units.
    fn radius(self) -> f32 {
        match self {
            NodeKind::Skill => 11.,
            NodeKind::Memory => 5.,
            NodeKind::Test => 7.,
            NodeKind::Assignment => 9.,
        }
    }

    pub fn color(self, c: &ui::Colors) -> Hsla {
        match self {
            NodeKind::Skill => c.accent,
            NodeKind::Memory => c.warning,
            NodeKind::Test => c.muted_foreground,
            NodeKind::Assignment => c.info,
        }
    }
}

/// A node as the graph draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphNode {
    /// Its note: the node's identity across rebuilds.
    pub path: String,
    pub title: String,
    pub kind: NodeKind,
    /// 0 to 1: mastery, recall or a test's score.
    pub mastery: f32,
    pub mastered: bool,
}

#[derive(Clone, Debug)]
pub enum GraphEvent {
    /// A node clicked (its note), or the background (`None`).
    Select(Option<String>),
    /// A node double-clicked.
    Open(String),
    /// Nodes moved or the camera did: what is drawn over the graph beside a
    /// node (its card) follows.
    Moved,
}

/// Room around a circle for its label, in layout units.
const LABEL_ROOM: f64 = 24.;
/// The longest label drawn whole; hovering shows a longer title in full.
const LABEL_CHARS: usize = 34;
/// Links' resting length, in layout units (the vault graph's is 65).
const LINK_LENGTH: f64 = 150.;
/// The layered targets: columns and rows apart, and the gap above the
/// memories' band, in layout units.
const COLUMN: f64 = 200.;
const ROW: f64 = 92.;
const BAND_GAP: f64 = 120.;
/// Rows inside a memory cloud, and its places across a row (a memory's
/// label is wide, so they sit further apart across than down).
const MEMORY_ROW: f64 = 40.;
const MEMORY_COLUMN: f64 = 200.;
/// Between two clouds side by side.
const CLOUD_GAP: f64 = 70.;
/// A memory's room for its label (smaller than a skill's: clouds stay tight).
const MEMORY_ROOM: f64 = 13.;
/// A memory's pull toward its row: firm, so the clouds line up below the
/// skills instead of drifting up between them.
const MEMORY_HOLD_Y: f64 = 1.0;
/// The pull holding a cloud together: light, since its targets already
/// gather it (a stronger pull squeezes the labels together).
const CLOUD_PULL: f64 = 0.08;
/// A cloud's padding around its members and their labels, in layout units.
const CLOUD_PAD: f32 = 12.;
/// The pull toward a node's column (firm) and row (soft).
const HOLD_X: f64 = 0.7;
const HOLD_Y: f64 = 0.12;
/// Ticks run before the first frame, so it doesn't open on the start spiral.
const WARM_TICKS: usize = 80;
/// Labels' and captions' sizes in layout units: they zoom with the graph, so
/// a label and its memory cloud keep one shape at every zoom.
const LABEL_SIZE: f32 = 12.;
const MEMORY_LABEL_SIZE: f32 = 11.;
const CAPTION_SIZE: f32 = 11.;
/// Text drawn smaller than this (pixels) is left out, unless its node is
/// hovered or selected (then drawn at [`LIT_MIN`]).
const LEGIBLE: f32 = 7.;
const LIT_MIN: f32 = 10.;
/// Fitting leaves this much more room, across and down, than the vault
/// graph's fit: labels sit beside and under the outer circles, and the
/// lesson's floating bar (with its card) takes the bottom.
const FIT_MARGIN: (f32, f32) = (190., 150.);

/// Each node's layered target: x by its depth, y by its place in its
/// column, skills and tests above, memories in their own band below; each
/// column centred, and the whole centred on the origin.
/// Also each memory's cloud: its level (column).
fn targets(nodes: &[GraphNode], edges: &[(usize, usize)], sequence: &[String]) -> (Vec<(f64, f64)>, Vec<Option<u32>>) {
    let items: Vec<(String, Vec<String>)> = nodes.iter().enumerate().map(|(i, n)| (n.path.clone(), edges.iter().filter(|e| e.1 == i).map(|e| nodes[e.0].path.clone()).collect())).collect();
    let layout = learn::graph::layout_items(&items, sequence);
    let columns = layout.columns.max(1);
    let memory = |i: usize| nodes[i].kind == NodeKind::Memory;
    // Per column, its main-band nodes and its memories, in the layout's row order.
    let mut main: Vec<Vec<usize>> = vec![Vec::new(); columns];
    let mut band: Vec<Vec<usize>> = vec![Vec::new(); columns];
    let mut by_row: Vec<&learn::graph::Node> = layout.nodes.iter().collect();
    by_row.sort_by_key(|n| (n.column, n.row));
    for node in by_row {
        if memory(node.atom) { &mut band[node.column] } else { &mut main[node.column] }.push(node.atom);
    }
    let tallest = main.iter().map(Vec::len).max().unwrap_or(0) as f64;
    // Each column's memories as a cluster: staggered rows, about as tall as wide.
    let clusters: Vec<Vec<(f64, f64)>> = band.iter().map(|members| cluster(members.len())).collect();
    let deepest = clusters.iter().flat_map(|c| c.iter().map(|p| p.1)).fold(0., f64::max) + 1.;
    let main_height = (tallest - 1.).max(0.) * ROW;
    let band_top = if tallest > 0. { main_height / 2. + BAND_GAP + ROW / 2. } else { 0. };
    let band_height = (deepest - 1.).max(0.) * MEMORY_ROW;
    // The clouds side by side, each as near its column as the one before allows, then centred.
    let mut centres = vec![0.; columns];
    let mut right = f64::NEG_INFINITY;
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for column in 0..columns {
        let Some(half) = clusters[column].iter().map(|p| p.0.abs()).reduce(f64::max).map(|h| h + MEMORY_COLUMN / 2.) else { continue };
        let x = (column as f64 - (columns as f64 - 1.) / 2.) * COLUMN;
        let centre = x.max(right + CLOUD_GAP + half);
        right = centre + half;
        centres[column] = centre;
        (lo, hi) = (lo.min(centre - half), hi.max(centre + half));
    }
    let recentre = if lo.is_finite() { (lo + hi) / 2. } else { 0. };
    // Centre the whole: the main band and the memories' band together.
    let shift = if deepest > 0. && tallest > 0. { (band_top + band_height + main_height / 2.) / 2. - main_height / 2. } else { 0. };
    let mut out = vec![(0., 0.); nodes.len()];
    let mut clouds = vec![None; nodes.len()];
    for column in 0..columns {
        let x = (column as f64 - (columns as f64 - 1.) / 2.) * COLUMN;
        let here = main[column].len() as f64;
        for (row, &i) in main[column].iter().enumerate() {
            out[i] = (x, (row as f64 - (here - 1.) / 2.) * ROW - shift);
        }
        let top = if tallest > 0. { band_top } else { -band_height / 2. };
        for (&i, &(dx, row)) in band[column].iter().zip(&clusters[column]) {
            out[i] = (centres[column] - recentre + dx * MEMORY_COLUMN, top + row * MEMORY_ROW - shift);
            clouds[i] = Some(column as u32);
        }
    }
    (out, clouds)
}

/// A cloud of `n` memories as places: (across, in [`MEMORY_COLUMN`]s from
/// its middle; down, in rows), filled row by row, alternate rows shifted
/// half a place so the cloud packs like a honeycomb, about as tall as wide.
fn cluster(n: usize) -> Vec<(f64, f64)> {
    if n == 0 {
        return Vec::new();
    }
    let per_row = (n as f64 * MEMORY_ROW / MEMORY_COLUMN).sqrt().round().clamp(1., n as f64) as usize;
    let rows = n.div_ceil(per_row);
    let mut out = Vec::with_capacity(n);
    for row in 0..rows {
        let here = per_row.min(n - row * per_row);
        let stagger = if per_row == 1 { 0.15 } else { 0.25 } * if row % 2 == 0 { -1. } else { 1. };
        for k in 0..here {
            out.push((k as f64 - (here as f64 - 1.) / 2. + stagger, row as f64));
        }
    }
    out
}

/// The convex hull of `points` (Andrew's monotone chain), counter-clockwise.
fn convex_hull(mut points: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    points.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let cross = |o: (f32, f32), a: (f32, f32), b: (f32, f32)| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let mut hull: Vec<(f32, f32)> = Vec::new();
    for pass in 0..2 {
        let start = hull.len();
        let ordered: Box<dyn Iterator<Item = &(f32, f32)>> = if pass == 0 { Box::new(points.iter()) } else { Box::new(points.iter().rev()) };
        for &p in ordered {
            while hull.len() >= start + 2 && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0. {
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
    }
    hull
}

/// A smooth blob around a convex outline: its distance from the middle all
/// the way round, kept to its slowest few waves (so no corner or straight
/// run survives), then grown just enough that the outline is inside it.
fn blob(hull: &[(f32, f32)]) -> Vec<(f32, f32)> {
    const ANGLES: usize = 144;
    const WAVES: usize = 5;
    let n = hull.len();
    if n < 3 {
        return hull.to_vec();
    }
    let (cx, cy) = (hull.iter().map(|p| p.0).sum::<f32>() / n as f32, hull.iter().map(|p| p.1).sum::<f32>() / n as f32);
    // How far the outline is from the middle at each angle (a ray from the middle meets a convex outline once).
    let reach: Vec<f32> = (0..ANGLES)
        .map(|k| {
            let angle = std::f32::consts::TAU * k as f32 / ANGLES as f32;
            let (dx, dy) = (angle.cos(), angle.sin());
            let mut best: f32 = 0.;
            for i in 0..n {
                let (a, b) = (hull[i], hull[(i + 1) % n]);
                let (ex, ey) = (b.0 - a.0, b.1 - a.1);
                let det = dx * (-ey) - dy * (-ex);
                if det.abs() < 1e-6 {
                    continue;
                }
                let (wx, wy) = (a.0 - cx, a.1 - cy);
                let t = (wx * (-ey) - wy * (-ex)) / det;
                let u = (dx * wy - dy * wx) / det;
                if t > 0. && (-1e-4..=1. + 1e-4).contains(&u) {
                    best = best.max(t);
                }
            }
            best
        })
        .collect();
    // Its slowest waves only.
    let mut smooth = vec![0f32; ANGLES];
    for w in 0..=WAVES {
        let (mut re, mut im) = (0f32, 0f32);
        for (k, r) in reach.iter().enumerate() {
            let angle = std::f32::consts::TAU * (w * k) as f32 / ANGLES as f32;
            re += r * angle.cos();
            im += r * angle.sin();
        }
        let scale = if w == 0 { 1. } else { 2. } / ANGLES as f32;
        for (k, out) in smooth.iter_mut().enumerate() {
            let angle = std::f32::consts::TAU * (w * k) as f32 / ANGLES as f32;
            *out += scale * (re * angle.cos() + im * angle.sin());
        }
    }
    let grow = reach.iter().zip(&smooth).map(|(r, s)| r / s.max(1.)).fold(1f32, f32::max);
    (0..ANGLES)
        .map(|k| {
            let angle = std::f32::consts::TAU * k as f32 / ANGLES as f32;
            let r = smooth[k] * grow;
            (cx + r * angle.cos(), cy + r * angle.sin())
        })
        .collect()
}

/// A closed curve through `points` (Catmull–Rom, as cubic Béziers), so a
/// hull's corners round into one flowing outline.
fn smooth_closed(mut path: PathBuilder, points: &[(f32, f32)]) -> PathBuilder {
    let n = points.len();
    let p = |i: usize| point(px(points[i % n].0), px(points[i % n].1));
    path.move_to(p(0));
    for i in 0..n {
        let (p0, p1, p2, p3) = (p(i + n - 1), p(i), p(i + 1), p(i + 2));
        let c1 = point(p1.x + (p2.x - p0.x) / 6., p1.y + (p2.y - p0.y) / 6.);
        let c2 = point(p2.x - (p3.x - p1.x) / 6., p2.y - (p3.y - p1.y) / 6.);
        path.cubic_bezier_to(p2, c1, c2);
    }
    path.close();
    path
}

/// A memory cloud as drawn: its outline, its caption (none when too small
/// to read) and where the caption goes.
type Cloud = (Vec<(f32, f32)>, Option<ShapedLine>, Point<Pixels>);

struct Gesture {
    start: Point<Pixels>,
    node: Option<usize>,
    moved: bool,
    camera: Camera,
    clicks: usize,
}

pub struct LessonGraph {
    nodes: Vec<GraphNode>,
    edges: Vec<(usize, usize)>,
    selected: Option<String>,
    sim: Option<Simulation>,
    positions: Vec<f32>,
    camera: Camera,
    origin: Point<Pixels>,
    size: (f32, f32),
    ticking: Option<Task<()>>,
    gesture: Option<Gesture>,
    hovered: Option<usize>,
    /// Each memory's cloud (its level).
    clouds: Vec<Option<u32>>,
    /// Each cloud's size as last drawn, in pixels (verification runs).
    drawn_clouds: Vec<(f32, f32)>,
    /// Half each node's label width as last drawn, in pixels: a card beside
    /// a node clears its label too.
    label_half: Vec<f32>,
    /// The labels drawn last frame (node, area) and the circles (for the checks).
    drawn_labels: Vec<(usize, Bounds<Pixels>)>,
    drawn_circles: Vec<Bounds<Pixels>>,
    /// The selected node's card is open: its label is the card's title, so it isn't drawn.
    pub card_open: bool,
}

impl EventEmitter<GraphEvent> for LessonGraph {}

impl LessonGraph {
    pub fn new() -> LessonGraph {
        LessonGraph { nodes: Vec::new(), edges: Vec::new(), selected: None, sim: None, positions: Vec::new(), camera: Camera { automatic: true, ..Camera::default() }, origin: Point::default(), size: (0., 0.), ticking: None, gesture: None, hovered: None, clouds: Vec::new(), drawn_clouds: Vec::new(), label_half: Vec::new(), drawn_labels: Vec::new(), drawn_circles: Vec::new(), card_open: false }
    }

    /// The lesson to draw; `sequence` is the lesson's order, as node paths.
    /// The layout is rebuilt only when nodes or edges change; nodes already
    /// placed keep their places.
    pub fn set_data(&mut self, nodes: Vec<GraphNode>, edges: Vec<(usize, usize)>, sequence: Vec<String>, selected: Option<String>, cx: &mut Context<Self>) {
        let same_shape = nodes.len() == self.nodes.len() && nodes.iter().zip(&self.nodes).all(|(a, b)| a.path == b.path && a.kind == b.kind) && edges == self.edges;
        if same_shape {
            if nodes != self.nodes || selected != self.selected {
                self.nodes = nodes;
                self.selected = selected;
                cx.notify();
            }
            return;
        }
        let old: HashMap<&str, (f64, f64)> = self.nodes.iter().enumerate().filter(|(i, _)| self.positions.len() >= i * 2 + 2).map(|(i, n)| (n.path.as_str(), (f64::from(self.positions[i * 2]), f64::from(self.positions[i * 2 + 1])))).collect();
        let mut degrees = vec![0u32; nodes.len()];
        for &(a, b) in &edges {
            degrees[a] += 1;
            degrees[b] += 1;
        }
        // A memory's place is its cloud's: its edges are drawn, but don't pull it about.
        let links = edges.iter().filter(|&&(a, b)| nodes[a].kind != NodeKind::Memory && nodes[b].kind != NodeKind::Memory).map(|&(a, b)| (a as u32, b as u32)).collect();
        let (targets, clouds) = targets(&nodes, &edges, &sequence);
        // New nodes start at their targets, so a new graph opens in order.
        let start = |i: usize| old.get(nodes[i].path.as_str()).copied().or(Some(targets[i]));
        let mut sim = Simulation::new(&degrees, links, start);
        sim.set_radii(nodes.iter().map(|n| f64::from(n.kind.radius()) + if n.kind == NodeKind::Memory { MEMORY_ROOM } else { LABEL_ROOM }).collect());
        sim.set_groups(clouds.clone(), CLOUD_PULL);
        sim.set_link_distance(LINK_LENGTH);
        sim.set_targets(targets.into_iter().map(Some).collect(), HOLD_X, HOLD_Y);
        sim.set_target_strengths(nodes.iter().map(|n| (HOLD_X, if n.kind == NodeKind::Memory { MEMORY_HOLD_Y } else { HOLD_Y })).collect());
        // A graph that only gained or lost a node moves gently; a new one settles first.
        let kept = nodes.iter().filter(|n| old.contains_key(n.path.as_str())).count();
        if kept == 0 {
            for _ in 0..WARM_TICKS {
                sim.tick();
            }
        } else {
            sim.alpha = 0.3;
        }
        sim.positions(&mut self.positions);
        self.sim = Some(sim);
        self.clouds = clouds;
        self.nodes = nodes;
        self.edges = edges;
        self.selected = selected;
        self.fit_if_automatic();
        self.heat(cx);
        cx.notify();
    }

    /// Ticks the layout each frame until it settles.
    fn heat(&mut self, cx: &mut Context<Self>) {
        if self.ticking.is_some() {
            return;
        }
        self.ticking = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let going = this
                    .update(cx, |this, cx| {
                        let Some(sim) = &mut this.sim else { return false };
                        for _ in 0..2 {
                            sim.tick();
                        }
                        let dragging = this.gesture.as_ref().is_some_and(|g| g.node.is_some() && g.moved);
                        let settled = sim.settled() && !dragging;
                        sim.positions(&mut this.positions);
                        this.fit_if_automatic();
                        cx.emit(GraphEvent::Moved);
                        cx.notify();
                        !settled
                    })
                    .unwrap_or(false);
                if !going {
                    break;
                }
            }
            let _ = this.update(cx, |this, _| this.ticking = None);
        }));
    }

    /// Follows the layout while the camera is automatic, except during a
    /// drag, when the node must stay under the pointer.
    fn fit_if_automatic(&mut self) {
        let dragging = self.gesture.as_ref().is_some_and(|g| g.node.is_some() && g.moved);
        if self.camera.automatic
            && !dragging
            && self.size.0 > 0.
            // Room at the sides for the outer nodes' labels, and below for the last row's.
            && let Some(mut camera) = Camera::fit(&self.positions, (self.size.0 - FIT_MARGIN.0).max(120.), (self.size.1 - FIT_MARGIN.1).max(120.))
        {
            // Lifted clear of the lesson's floating bar at the bottom.
            camera.y -= 36. / camera.scale;
            self.camera = camera;
        }
    }

    /// Fit: the whole graph in the pane, following the layout again.
    pub fn fit(&mut self, cx: &mut Context<Self>) {
        self.camera.automatic = true;
        self.fit_if_automatic();
        cx.emit(GraphEvent::Moved);
        cx.notify();
    }

    /// Each node's centre in the window, those inside the stage: where a
    /// hint presses to select it, as a click does (Vim mode's `f`).
    pub fn node_points(&self) -> Vec<(Point<Pixels>, f32)> {
        (0..self.nodes.len())
            .filter(|&i| self.positions.len() >= (i + 1) * 2)
            .map(|i| (self.view(i), self.radius(i)))
            .filter(|&((x, y), _)| x >= 0. && y >= 0. && x <= self.size.0 && y <= self.size.1)
            .map(|((x, y), r)| (point(self.origin.x + px(x), self.origin.y + px(y)), r))
            .collect()
    }

    /// Where the stage was last drawn, in the window.
    pub fn stage_bounds(&self) -> Bounds<Pixels> {
        Bounds::new(self.origin, size(px(self.size.0), px(self.size.1)))
    }

    /// Moves the camera by `dx`, `dy` view points (Vim mode's `h` `j` `k` `l`).
    pub fn pan_by(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        self.camera.x += dx / self.camera.scale;
        self.camera.y += dy / self.camera.scale;
        self.camera.automatic = false;
        cx.emit(GraphEvent::Moved);
        cx.notify();
    }

    fn view(&self, i: usize) -> (f32, f32) {
        let (x, y) = (self.positions.get(i * 2).copied().unwrap_or(0.), self.positions.get(i * 2 + 1).copied().unwrap_or(0.));
        self.camera.to_view(x, y, self.size.0, self.size.1)
    }

    fn radius(&self, i: usize) -> f32 {
        (self.nodes[i].kind.radius() * self.camera.scale).max(4.)
    }

    fn local(&self, position: Point<Pixels>) -> (f32, f32) {
        (f32::from(position.x - self.origin.x), f32::from(position.y - self.origin.y))
    }

    fn hit(&self, x: f32, y: f32) -> Option<usize> {
        (0..self.nodes.len())
            .map(|i| {
                let (px, py) = self.view(i);
                (i, (px - x).hypot(py - y))
            })
            .filter(|&(i, d)| d <= self.radius(i) + 4.)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let (x, y) = self.local(event.position);
        self.gesture = Some(Gesture { start: event.position, node: self.hit(x, y), moved: false, camera: self.camera, clicks: event.click_count });
        cx.notify();
    }

    fn mouse_drag(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(gesture) = &mut self.gesture else { return };
        let (dx, dy) = (f32::from(position.x - gesture.start.x), f32::from(position.y - gesture.start.y));
        if !gesture.moved && dx.hypot(dy) < 4. {
            return;
        }
        gesture.moved = true;
        match gesture.node {
            Some(node) => {
                let (x, y) = (f32::from(position.x - self.origin.x), f32::from(position.y - self.origin.y));
                let (wx, wy) = self.camera.to_world(x, y, self.size.0, self.size.1);
                if let Some(sim) = &mut self.sim {
                    sim.pin(node, Some((f64::from(wx), f64::from(wy))));
                    sim.positions(&mut self.positions);
                }
                self.heat(cx);
            }
            None => {
                let start = gesture.camera;
                self.camera = Camera { x: start.x + dx / start.scale, y: start.y + dy / start.scale, scale: start.scale, automatic: false };
            }
        }
        cx.emit(GraphEvent::Moved);
        cx.notify();
    }

    fn mouse_up(&mut self, cx: &mut Context<Self>) {
        let Some(gesture) = self.gesture.take() else { return };
        if gesture.moved {
            if let (Some(node), Some(sim)) = (gesture.node, &mut self.sim) {
                sim.pin(node, None);
                self.heat(cx);
            }
        } else {
            match gesture.node {
                Some(node) => {
                    let path = self.nodes[node].path.clone();
                    cx.emit(GraphEvent::Select(Some(path.clone())));
                    if gesture.clicks >= 2 {
                        cx.emit(GraphEvent::Open(path));
                    }
                }
                None => cx.emit(GraphEvent::Select(None)),
            }
        }
        cx.notify();
    }

    fn mouse_move(&mut self, position: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let hovered = position.and_then(|p| {
            let (x, y) = self.local(p);
            self.hit(x, y)
        });
        if hovered != self.hovered {
            self.hovered = hovered;
            cx.notify();
        }
    }

    fn zoom(&mut self, factor: f32, at: (f32, f32), cx: &mut Context<Self>) {
        self.camera = self.camera.zoom(factor, at.0, at.1, self.size.0, self.size.1);
        cx.emit(GraphEvent::Moved);
        cx.notify();
    }

    /// Verification runs: each memory cloud's level and members' titles.
    pub fn clouds_for_test(&self) -> Vec<(u32, Vec<String>)> {
        let mut levels: Vec<u32> = self.clouds.iter().flatten().copied().collect();
        levels.sort_unstable();
        levels.dedup();
        levels.into_iter().map(|level| (level, (0..self.nodes.len()).filter(|&i| self.clouds.get(i) == Some(&Some(level))).map(|i| self.nodes[i].title.clone()).collect())).collect()
    }

    /// Where a node is drawn, in the graph's own coordinates: its centre,
    /// how far its circle or label reaches to each side, and the graph's
    /// size. What a card beside it is placed by.
    pub fn place_of(&self, path: &str) -> Option<(f32, f32, f32, (f32, f32))> {
        let i = self.nodes.iter().position(|n| n.path == path)?;
        if self.positions.len() < (i + 1) * 2 {
            return None;
        }
        let (x, y) = self.view(i);
        // Its circle: the card sits right beside it, and covers its label (hidden while the card shows it).
        Some((x, y, self.radius(i), self.size))
    }

    /// Verification runs: each cloud's drawn size, and the camera's scale.
    pub fn cloud_sizes_for_test(&self) -> (Vec<(f32, f32)>, f32) {
        (self.drawn_clouds.clone(), self.camera.scale)
    }

    /// Verification runs: the stage's top left in the window, and hovering a node by path.
    pub fn origin_for_test(&self) -> Point<Pixels> {
        self.origin
    }

    /// Verification runs: the nodes' notes.
    pub fn node_paths_for_test(&self) -> Vec<String> {
        self.nodes.iter().map(|n| n.path.clone()).collect()
    }

    /// Verification runs: whether another node's label was drawn over node `path`'s circle.
    pub fn covered_for_test(&self, path: &str) -> Option<bool> {
        let i = self.nodes.iter().position(|n| n.path == path)?;
        let circle = self.drawn_circles.get(i)?;
        Some(self.drawn_labels.iter().any(|(j, area)| *j != i && area.intersects(circle)))
    }

    pub fn hover_for_test(&mut self, path: Option<&str>, cx: &mut Context<Self>) {
        self.hovered = path.and_then(|p| self.nodes.iter().position(|n| n.path == p));
        cx.notify();
    }

    /// Zooms about the view's centre (the keys' zoom, which has no pointer).
    pub fn zoom_centre(&mut self, factor: f32, cx: &mut Context<Self>) {
        let centre = (self.size.0 / 2., self.size.1 / 2.);
        self.zoom(factor, centre, cx);
    }

    /// Verification runs: the edges, as node indices.
    pub fn edges_for_test(&self) -> Vec<(usize, usize)> {
        self.edges.clone()
    }

    /// Verification runs: each node's title, kind and where it is drawn
    /// (window points), and whether the layout is still moving.
    pub fn nodes_for_test(&self) -> (Vec<(String, NodeKind, f32, f32)>, bool) {
        let nodes = (0..self.nodes.len()).map(|i| {
            let (x, y) = self.view(i);
            (self.nodes[i].title.clone(), self.nodes[i].kind, x + f32::from(self.origin.x), y + f32::from(self.origin.y))
        });
        (nodes.collect(), self.ticking.is_some())
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let view = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        self.origin = bounds.origin;
        if view != self.size {
            self.size = view;
            self.fit_if_automatic();
        }
        if self.positions.len() < self.nodes.len() * 2 {
            return;
        }
        let c = *ui::colors(cx);
        let selected = self.selected.as_ref().and_then(|s| self.nodes.iter().position(|n| &n.path == s));
        let lit = |i: usize| Some(i) == self.hovered || Some(i) == selected;
        let at = |i: usize| {
            let (x, y) = self.view(i);
            point(bounds.origin.x + px(x), bounds.origin.y + px(y))
        };
        // Labels, shaped first: clouds are drawn around their members' labels
        // too. A label is sized in layout units and zooms with the graph;
        // `labels[i].2` is its width in layout units, for the clouds.
        let font = Font { family: ui::FONT.into(), ..Font::default() };
        let scale = self.camera.scale;
        let labels: Vec<(Option<ShapedLine>, Bounds<Pixels>, f32)> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, node)| {
                let title = cut_label(&node.title);
                let color = if lit(i) { c.foreground } else { c.foreground.opacity(0.85) };
                let run = TextRun { len: title.len(), font: font.clone(), color, background_color: None, underline: None, strikethrough: None };
                let world = if node.kind == NodeKind::Memory { MEMORY_LABEL_SIZE } else { LABEL_SIZE };
                let measured = window.text_system().shape_line(title.clone().into(), px(world), std::slice::from_ref(&run), None);
                let world_width = f32::from(measured.width);
                let mut size_px = world * scale;
                if size_px < LEGIBLE && lit(i) {
                    size_px = LIT_MIN;
                }
                let line = (size_px >= LEGIBLE).then(|| window.text_system().shape_line(title.into(), px(size_px), &[run], None));
                let width = line.as_ref().map_or(px(0.), |l| l.width);
                let center = at(i);
                let area = Bounds::new(point(center.x - width / 2. - px(3.), center.y + px(self.radius(i) + 5. * scale)), size(width + px(6.), px(size_px * 1.4)));
                (line, area, world_width)
            })
            .collect();
        let halves: Vec<f32> = labels.iter().map(|(_, area, _)| f32::from(area.size.width) / 2.).collect();
        // The hovered node's title in full, wrapped to its cut label's width
        // (at least a little wider), when the cut one ends in an ellipsis.
        let hovered_label = self.hovered.filter(|&i| self.nodes[i].title.chars().count() > LABEL_CHARS).and_then(|i| {
            let (Some(cut), area, _) = &labels[i] else { return None };
            let node = &self.nodes[i];
            let size_px = cut.font_size;
            let run = TextRun { len: node.title.len(), font: font.clone(), color: c.foreground, background_color: None, underline: None, strikethrough: None };
            let wrap = (area.size.width - px(6.)).max(px(f32::from(size_px) * 14.));
            let lines = window.text_system().shape_text(node.title.clone().into(), size_px, &[run], Some(wrap), Some(6)).ok()?;
            let line = lines.into_iter().next()?;
            let line_height = px(f32::from(size_px) * 1.4);
            let rows = line.wrap_boundaries().len() + 1;
            let center = at(i);
            let area = Bounds::new(point(center.x - wrap / 2. - px(3.), area.origin.y), size(wrap + px(6.), line_height * rows as f32));
            Some((i, line, area, line_height))
        });
        // Memory clouds, one per level: an organic outline (a smooth curve
        // through the hull of soft ellipses around the members and their
        // labels), with its caption just above it.
        let mut levels: Vec<u32> = self.clouds.iter().flatten().copied().collect();
        levels.sort_unstable();
        levels.dedup();
        let cloud_color = NodeKind::Memory.color(&c);
        let mut clouds: Vec<Cloud> = Vec::new();
        for level in levels {
            let members: Vec<usize> = (0..self.nodes.len()).filter(|&i| self.clouds.get(i) == Some(&Some(level))).collect();
            // One soft ellipse per member, around its circle and its label's
            // place, built in layout units and scaled with the camera, so a
            // cloud keeps its proportions at every zoom. Its edge waves only
            // slightly, so the outline reads as a cloud, not a shape.
            let mut points: Vec<(f32, f32)> = Vec::new();
            for (n, &i) in members.iter().enumerate() {
                let (wx, wy) = (self.positions[i * 2], self.positions[i * 2 + 1]);
                let r = self.nodes[i].kind.radius();
                // The label's room, in layout units: its width at the label's own size.
                let world = if self.nodes[i].kind == NodeKind::Memory { MEMORY_LABEL_SIZE } else { LABEL_SIZE };
                let half_width = ((labels[i].2 + 6.) / 2.).max(r);
                let (top, bottom) = (wy - r, wy + r + 5. + world * 1.4);
                let (cy, rx, ry) = ((top + bottom) / 2., half_width + CLOUD_PAD + 10., (bottom - top) / 2. + CLOUD_PAD + 6.);
                for k in 0..64 {
                    let angle = std::f32::consts::TAU * k as f32 / 64.;
                    let wave = 1. + 0.015 * (3. * angle + level as f32 * 1.7 + n as f32 * 2.3).sin();
                    let (vx, vy) = self.camera.to_view(wx + rx * wave * angle.cos(), cy + ry * wave * angle.sin(), self.size.0, self.size.1);
                    points.push((vx + f32::from(bounds.origin.x), vy + f32::from(bounds.origin.y)));
                }
            }
            let hull = blob(&convex_hull(points));
            if hull.len() < 3 {
                continue;
            }
            let top = hull.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
            let middle = hull.iter().map(|p| p.0).sum::<f32>() / hull.len() as f32;
            // Just the count: "Level n" meant nothing to a learner (Macklin, October 31, 2026).
            let caption = if members.len() == 1 { "1 memory".to_owned() } else { format!("{} memories", members.len()) };
            let run = TextRun { len: caption.len(), font: Font { weight: FontWeight::MEDIUM, ..font.clone() }, color: cloud_color.opacity(0.9), background_color: None, underline: None, strikethrough: None };
            let caption_px = CAPTION_SIZE * scale;
            let line = (caption_px >= LEGIBLE).then(|| window.text_system().shape_line(caption.into(), px(caption_px), &[run], None));
            let width = line.as_ref().map_or(px(0.), |l| l.width);
            let at_caption = point(px(middle) - width / 2., px(top - caption_px * 1.6));
            clouds.push((hull, line, at_caption));
        }
        let drawn: Vec<(f32, f32)> = clouds
            .iter()
            .map(|(hull, _, _)| {
                let (x0, x1) = hull.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), p| (a.min(p.0), b.max(p.0)));
                let (y0, y1) = hull.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), p| (a.min(p.1), b.max(p.1)));
                (x1 - x0, y1 - y0)
            })
            .collect();
        let mut labels_out: Vec<(usize, Bounds<Pixels>)> = Vec::new();
        let mut circles_out: Vec<Bounds<Pixels>> = Vec::new();
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (hull, caption, at_caption) in &clouds {
                if let Ok(path) = smooth_closed(PathBuilder::fill(), hull).build() {
                    window.paint_path(path, cloud_color.opacity(0.07));
                }
                if let Ok(path) = smooth_closed(PathBuilder::stroke(px(1.2)).dash_array(&[px(5.), px(4.)]), hull).build() {
                    window.paint_path(path, cloud_color.opacity(0.45));
                }
                if let Some(caption) = caption {
                    let _ = caption.paint(*at_caption, px(CAPTION_SIZE * scale * 1.3), TextAlign::Left, None, window, cx);
                }
            }
            // Edges, prerequisite to dependent: curves that leave and arrive
            // horizontally (straight when the two are nearly above each
            // other), with an arrowhead at the circle.
            for &(a, b) in &self.edges {
                let (pa, pb) = (at(a), at(b));
                let (ra, rb) = (self.radius(a) + 2., self.radius(b) + 3.);
                let dx = f32::from(pb.x - pa.x);
                let strong = lit(a) || lit(b);
                let color = if strong { c.foreground.opacity(0.55) } else { c.muted_foreground.opacity(0.35) };
                let width = px(if strong { 1.6 } else { 1.1 });
                // A test isn't built on: its edges are dashed.
                let tested = matches!(self.nodes[b].kind, NodeKind::Test | NodeKind::Assignment);
                let head = (6. * self.camera.scale.sqrt()).clamp(3.5, 8.);
                let (from, to, c1, c2, ux, uy);
                if dx.abs() > ra + rb + 12. {
                    let sign = dx.signum();
                    from = point(pa.x + px(sign * ra), pa.y);
                    to = point(pb.x - px(sign * rb), pb.y);
                    let reach = f32::from(to.x - from.x) / 2.;
                    c1 = point(from.x + px(reach), from.y);
                    c2 = point(to.x - px(reach), to.y);
                    (ux, uy) = (sign, 0.);
                } else {
                    let (ddx, ddy) = (dx, f32::from(pb.y - pa.y));
                    let length = ddx.hypot(ddy);
                    if length <= ra + rb {
                        continue;
                    }
                    (ux, uy) = (ddx / length, ddy / length);
                    from = point(pa.x + px(ux * ra), pa.y + px(uy * ra));
                    to = point(pb.x - px(ux * rb), pb.y - px(uy * rb));
                    c1 = from;
                    c2 = to;
                }
                let tip = to;
                let base = point(tip.x - px(ux * head), tip.y - px(uy * head));
                let mut line = PathBuilder::stroke(width);
                if tested {
                    line = line.dash_array(&[px(4.), px(4.)]);
                }
                line.move_to(from);
                line.cubic_bezier_to(base, c1, c2);
                if let Ok(path) = line.build() {
                    window.paint_path(path, color);
                }
                let (bx, by) = (f32::from(base.x), f32::from(base.y));
                let mut arrow = PathBuilder::fill();
                arrow.add_polygon(&[tip, point(px(bx - uy * head * 0.5), px(by + ux * head * 0.5)), point(px(bx + uy * head * 0.5), px(by - ux * head * 0.5))], true);
                if let Ok(path) = arrow.build() {
                    window.paint_path(path, color);
                }
            }
            // Circles, with their mastery rings.
            for (i, node) in self.nodes.iter().enumerate() {
                let center = at(i);
                let r = self.radius(i);
                let kind = node.kind.color(&c);
                let faint = 1.;
                let circle = |radius: f32| Bounds::new(point(center.x - px(radius), center.y - px(radius)), size(px(radius * 2.), px(radius * 2.)));
                if Some(i) == selected || Some(i) == self.hovered {
                    let ring = if Some(i) == selected { c.ring } else { c.muted_foreground.opacity(0.5) };
                    window.paint_quad(quad(circle(r + 5.), px(r + 5.), transparent_black(), px(2.), ring, BorderStyle::Solid));
                }
                // The disc: the pane's background under the kind's colour, deeper with mastery.
                window.paint_quad(fill(circle(r), c.background).corner_radii(px(r)));
                let depth = if node.mastered { 0.42 } else { 0.12 + 0.25 * node.mastery.clamp(0., 1.) };
                window.paint_quad(fill(circle(r), kind.opacity(depth * faint)).corner_radii(px(r)));
                // The ring's track, then the arc of mastery from the top, clockwise.
                let stroke = (r * 0.2).clamp(1.5, 3.5);
                let track = r - stroke / 2.;
                window.paint_quad(quad(circle(r), px(r), transparent_black(), px(stroke), kind.opacity(0.28 * faint), BorderStyle::Solid));
                let share = node.mastery.clamp(0., 1.);
                if share > 0.005 {
                    let arc_color = if node.mastered { c.success } else { kind };
                    let steps = ((48. * share).ceil() as usize).max(2);
                    let mut arc = PathBuilder::stroke(px(stroke));
                    for s in 0..=steps {
                        let angle = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * share * s as f32 / steps as f32;
                        let p = point(center.x + px(track * angle.cos()), center.y + px(track * angle.sin()));
                        if s == 0 { arc.move_to(p) } else { arc.line_to(p) }
                    }
                    if let Ok(path) = arc.build() {
                        window.paint_path(path, arc_color.opacity(faint));
                    }
                }
            }
            // Labels under the circles, lit ones first, then skills, memories
            // and tests; one that would cover a label already drawn is left
            // out until its node is hovered or selected.
            let rank = |i: usize| (!lit(i), self.nodes[i].kind != NodeKind::Skill, self.nodes[i].kind == NodeKind::Test);
            let mut order: Vec<usize> = (0..self.nodes.len()).collect();
            order.sort_by_key(|&i| rank(i));
            // Hovered, a cut title shows whole: its room is taken first, so
            // the labels it would cover give way, and it is drawn last, on top.
            let mut taken: Vec<Bounds<Pixels>> = hovered_label.iter().map(|(_, _, area, _)| *area).collect();
            let mut drawn_labels: Vec<(usize, Bounds<Pixels>)> = Vec::new();
            let circles: Vec<Bounds<Pixels>> = (0..self.nodes.len()).map(|i| { let c = at(i); let r = px(self.radius(i)); Bounds::new(point(c.x - r, c.y - r), size(r * 2., r * 2.)) }).collect();
            // The hovered and selected nodes' circles stay visible: labels that would cover them give way.
            for i in (0..self.nodes.len()).filter(|&i| lit(i)) {
                let center = at(i);
                let r = px(self.radius(i) + 3.);
                taken.push(Bounds::new(point(center.x - r, center.y - r), size(r * 2., r * 2.)));
            }
            for i in order {
                if hovered_label.as_ref().is_some_and(|(h, ..)| *h == i) {
                    continue;
                }
                let (Some(line), area, _) = &labels[i] else { continue };
                if self.card_open && Some(i) == selected && Some(i) != self.hovered {
                    continue;
                }
                if !lit(i) && taken.iter().any(|t| t.intersects(area)) {
                    continue;
                }
                taken.push(*area);
                drawn_labels.push((i, *area));
                window.paint_quad(fill(*area, c.background.opacity(0.85)).corner_radii(px(4.)));
                let _ = line.paint(point(area.origin.x + px(3.), area.origin.y), area.size.height, TextAlign::Left, None, window, cx);
            }
            labels_out = drawn_labels;
            circles_out = circles;
            if let Some((_, full, area, line_height)) = &hovered_label {
                window.paint_quad(fill(*area, c.background.opacity(0.92)).corner_radii(px(4.)));
                let inner = Bounds::new(point(area.origin.x + px(3.), area.origin.y), size(area.size.width - px(6.), area.size.height));
                let _ = full.paint(inner.origin, *line_height, TextAlign::Center, Some(inner), window, cx);
            }
        });
        self.drawn_clouds = drawn;
        self.drawn_labels = labels_out;
        self.drawn_circles = circles_out;
        self.label_half = halves;
    }
}

impl Render for LessonGraph {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().id("learn-graph-stage").size_full().cursor(if self.hovered.is_some() { CursorStyle::PointingHand } else { CursorStyle::Arrow }).child(GraphElement { graph: cx.entity().downgrade() })
    }
}

struct GraphElement {
    graph: WeakEntity<LessonGraph>,
}

impl IntoElement for GraphElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for GraphElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, _: &mut App) -> Self::PrepaintState {
        Some(window.insert_hitbox(bounds, HitboxBehavior::Normal))
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), state: &mut Self::PrepaintState, window: &mut Window, cx: &mut App) {
        let Some(hitbox) = state.take() else { return };
        let Some(graph) = self.graph.upgrade() else { return };
        graph.update(cx, |graph, cx| graph.paint(bounds, window, cx));
        window.on_mouse_event({
            let graph = graph.clone();
            let hitbox = hitbox.clone();
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && event.button == MouseButton::Left && hitbox.is_hovered(window) {
                    graph.update(cx, |graph, cx| graph.mouse_down(event, cx));
                    cx.stop_propagation();
                }
            }
        });
        window.on_mouse_event({
            let graph = graph.clone();
            let hitbox = hitbox.clone();
            move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && event.pressed_button == Some(MouseButton::Left) {
                    graph.update(cx, |graph, cx| graph.mouse_drag(event.position, cx));
                }
                if phase == DispatchPhase::Bubble && event.pressed_button.is_none() {
                    let position = hitbox.is_hovered(window).then_some(event.position);
                    graph.update(cx, |graph, cx| graph.mouse_move(position, cx));
                }
            }
        });
        window.on_mouse_event({
            let graph = graph.clone();
            move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    graph.update(cx, |graph, cx| graph.mouse_up(cx));
                }
            }
        });
        window.on_mouse_event({
            let graph = graph.clone();
            let hitbox = hitbox.clone();
            move |event: &ScrollWheelEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                    let delta = event.delta.pixel_delta(px(40.));
                    graph.update(cx, |graph, cx| {
                        let at = graph.local(event.position);
                        graph.zoom((f32::from(delta.y) * 0.0015).exp(), at, cx);
                    });
                    cx.stop_propagation();
                }
            }
        });
        window.on_mouse_event({
            let graph = graph.clone();
            let hitbox = hitbox.clone();
            move |event: &PinchEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && (hitbox.is_hovered(window) || hitbox.bounds.contains(&event.position)) {
                    graph.update(cx, |graph, cx| {
                        let at = graph.local(event.position);
                        graph.zoom(1. + event.delta, at, cx);
                    });
                    cx.stop_propagation();
                }
            }
        });
    }
}

/// A label of at most [`LABEL_CHARS`] characters: a longer title keeps its
/// start and its end, cut in the middle at word breaks, since titles that
/// share a start ("Backpropagate by hand through …") differ at the end
/// (October 31, 2026: a quiz cut at the end looked like its neighbour's).
fn cut_label(title: &str) -> String {
    let chars: Vec<char> = title.chars().collect();
    if chars.len() <= LABEL_CHARS {
        return title.to_owned();
    }
    let (head, tail) = (LABEL_CHARS * 3 / 5, LABEL_CHARS - LABEL_CHARS * 3 / 5 - 1);
    // Back to a word break, unless that loses more than a third.
    let mut h = head;
    if let Some(space) = chars[..=head].iter().rposition(|&ch| ch == ' ').filter(|&at| at >= head * 2 / 3) {
        h = space;
    }
    // Forward to a word break, likewise.
    let mut t = chars.len() - tail;
    if let Some(space) = chars[t - 1..].iter().position(|&ch| ch == ' ').filter(|&at| at <= tail / 3) {
        t = t + space;
    }
    let start: String = chars[..h].iter().collect();
    let end: String = chars[t..].iter().collect();
    format!("{}… {}", start.trim_end(), end.trim_start())
}

#[cfg(test)]
mod cut_label_tests {
    use super::{LABEL_CHARS, cut_label};

    #[test]
    fn long_titles_keep_their_start_and_end() {
        assert_eq!(cut_label("Limits"), "Limits");
        let tanh = cut_label("Quiz Backpropagate by hand through a tanh neuron");
        let graph = cut_label("Quiz Backpropagate by hand through an expression graph and check it numerically");
        assert!(tanh.starts_with("Quiz Backpropagate") && tanh.ends_with("tanh neuron"), "{tanh}");
        assert!(graph.ends_with("numerically"), "{graph}");
        assert!(tanh.chars().count() <= LABEL_CHARS + 1 && graph.chars().count() <= LABEL_CHARS + 1);
    }
}
