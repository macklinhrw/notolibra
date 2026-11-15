//! The atom map (November 4, 2026): a lesson's atoms, or every lesson's,
//! as circles laid out by physics (`note_model::graph_layout`, d3-force's
//! algorithms), in the Flow layout Macklin chose. The map's model is
//! `learn::map`; this draws it.
//!
//! - **Nodes** are circles in the theme's kind colours: skills in the
//!   accent, memories in the warning colour, tests neutral, assignments in
//!   the info colour. A ring around each shows its mastery (or a test's
//!   score), green once mastered; the current skill has a dashed ring.
//! - **Flow:** each skill is pulled toward its column (its depth in its
//!   lesson, firmly) and row (softly), so a lesson reads left to right;
//!   links between skills and spacing do the rest. In the whole map each
//!   lesson is a band of its own, one under another.
//! - **Moons:** a memory or a quiz on one skill orbits it, held by a tether
//!   at its own place in an arc above the skill, and moves with it; no line
//!   is drawn for it. This replaced the memory clouds, whose lines up to
//!   their skills crossed the whole graph (Macklin's screenshot of
//!   Makemore, November 4, 2026).
//! - **Card moons** (docs/learn-language-courses.md, section 4): a skill's
//!   deck cards are one moon with their count and a recall ring (the share
//!   of ready reviews at the threshold), not a moon each; a deck's cards
//!   that wait for no skill are one node of their own. The pane opens a
//!   group of at most 40 cards into its cards once it is focused and the
//!   zoom is past 1.2; a bigger one never opens and links to the Cards tab.
//! - **Hubs** (assignments, tests of several skills) sit right of what they
//!   test; their lines show only when they or one of their skills is in focus.
//! - **Lines** are the skills' prerequisites that no longer chain implies,
//!   as curves leaving and arriving horizontally; dashed between lessons.
//! - **Focus:** hovering or selecting a node lights what it builds on and
//!   what builds on it (with its moons and hubs) and dims the rest.
//! - **Detail with zoom:** far out, skills without labels and the lessons'
//!   regions captioned; then skills' labels; close in, the moons' labels.
//!   Labels keep their size on screen and give way where they would cover
//!   another, lit ones and the current skill first.
//! - **Lesson regions** (the whole map): each lesson's nodes inside one
//!   outline, the hull of its nodes grown by a margin. Its bends are arcs
//!   that meet its straight runs tangentially, so it has no corner at any
//!   zoom ([`outline`]; Macklin: jagged corners "should never happen").
//! - **Camera:** it opens near the current skill, following the settling
//!   layout; Fit shows everything; a pan or zoom by hand stops following.
//! - **Gestures:** a click selects, a double click opens the note; dragging
//!   a node moves it (pinned until released, its moons following); dragging
//!   the background pans; the wheel and a pinch zoom about the pointer.

use gpui_kit::*;
pub use learn::map::EdgeKind;
use note_model::graph::Camera;
use note_model::graph_layout::Simulation;
pub use note_model::region::{Piece, outline, turns};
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
    /// A skill's or a deck's cards, as one moon with their count.
    Cards,
}

impl NodeKind {
    /// Its circle's radius, in layout units.
    fn radius(self) -> f32 {
        match self {
            NodeKind::Skill => 11.,
            NodeKind::Memory => 4.5,
            NodeKind::Test => 4.,
            NodeKind::Assignment => 8.,
            NodeKind::Cards => 8.5,
        }
    }

    pub fn color(self, c: &ui::Colors) -> Hsla {
        match self {
            NodeKind::Skill => c.accent,
            NodeKind::Memory => c.warning,
            NodeKind::Test => c.muted_foreground,
            NodeKind::Assignment => c.info,
            NodeKind::Cards => c.warning,
        }
    }
}

/// A node as the map draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphNode {
    /// Its note: the node's identity across rebuilds.
    pub path: String,
    pub title: String,
    pub kind: NodeKind,
    /// 0 to 1: mastery, recall or a test's score.
    pub mastery: f32,
    pub mastered: bool,
    /// Its lesson (an index into the map's lessons).
    pub lesson: usize,
    /// The skill it orbits (a node index): a moon.
    pub parent: Option<usize>,
    /// Its column and row in its lesson (`learn::map`).
    pub depth: usize,
    pub row: f32,
    /// A card group's count of cards, drawn in its circle.
    pub count: Option<usize>,
}

/// A lesson on the map: its region's caption.
#[derive(Clone, Debug, PartialEq)]
pub struct MapLesson {
    pub title: String,
    /// Its skills mastered, of all.
    pub done: usize,
    pub total: usize,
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

/// What the camera follows until it is moved by hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Follow {
    /// The current skill and its neighbours.
    Near,
    /// Everything (Fit).
    All,
    Manual,
}

/// The longest label drawn whole; hovering shows a longer title in full.
const LABEL_CHARS: usize = 34;
/// Columns and rows apart, and the gap between lessons' bands, in layout units.
const COLUMN: f64 = 190.;
const ROW: f64 = 78.;
const LESSON_GAP: f64 = 260.;
/// The pull toward a skill's column (firm) and row (soft); a hub's.
const HOLD: (f64, f64) = (0.7, 0.08);
const HUB_HOLD: (f64, f64) = (0.12, 0.05);
/// Links' resting lengths and strengths: a prerequisite (at least the
/// columns it spans, so a long one doesn't drag its skill out of its
/// column), one across lessons (long and loose, so lessons keep their
/// bands), a hub's.
const REQUIRES_LINK: (f64, f64) = (120., 0.15);
const ACROSS_LINK: (f64, f64) = (260., 0.04);
const TESTS_LINK: (f64, f64) = (90., 0.08);
/// Repulsion: skills space out, hubs a little, moons not at all.
const SKILL_CHARGE: f64 = -220.;
const HUB_CHARGE: f64 = -90.;
/// Collision radii, in layout units.
const SKILL_ROOM: f64 = 24.;
const HUB_ROOM: f64 = 16.;
const MOON_ROOM: f64 = 6.;
/// A moon's distance from its skill's centre, the angle between moons
/// (degrees), and the tether's pull.
const ORBIT: f64 = 34.;
const ORBIT_STEP: f64 = 34.;
const TETHER: f64 = 0.35;
/// Ticks run before the first frame, so it doesn't open still settling.
const WARM_TICKS: usize = 120;
/// Zoom levels: below `FAR`, skills alone without labels (and lessons'
/// regions captioned large); from `MOON_LABELS`, moons' labels too.
const FAR: f32 = 0.38;
const MOON_LABELS: f32 = 1.2;
/// Labels' sizes on screen (points), a little smaller zoomed out.
const LABEL_SIZE: f32 = 12.;
const SMALL_LABEL_SIZE: f32 = 10.5;
/// The most the camera zooms in when it follows the current skill.
const NEAR_SCALE: f32 = 1.25;
/// A lesson region's margin around its nodes, in layout units.
const REGION_PAD: f32 = 46.;
/// Fitting leaves this much more room, across and down: labels sit beside
/// and under the outer circles, and the lesson's floating bar takes the bottom.
const FIT_MARGIN: (f32, f32) = (190., 150.);

/// Each moon's place beside its skill: an arc above it, centred on the top.
fn moon_offsets(nodes: &[GraphNode]) -> Vec<Option<(f64, f64)>> {
    let mut count: HashMap<usize, usize> = HashMap::new();
    for n in nodes {
        if let Some(p) = n.parent {
            *count.entry(p).or_default() += 1;
        }
    }
    let mut seen: HashMap<usize, usize> = HashMap::new();
    nodes
        .iter()
        .map(|n| {
            let p = n.parent?;
            let total = count[&p];
            let k = seen.entry(p).or_default();
            let step = ORBIT_STEP.min(300. / total as f64);
            let angle = (-90. + (*k as f64 - (total as f64 - 1.) / 2.) * step).to_radians();
            *k += 1;
            Some((ORBIT * angle.cos(), ORBIT * angle.sin()))
        })
        .collect()
}

/// Each node's target: a skill's from its column and row, its lesson's band
/// one under the last; a hub's right of what it tests, at their mean
/// height; none for a moon.
fn targets(nodes: &[GraphNode], edges: &[(usize, usize, EdgeKind)], lessons: usize) -> Vec<Option<(f64, f64)>> {
    let lessons = lessons.max(1);
    let mut columns = vec![0usize; lessons];
    let mut per_column: HashMap<(usize, usize), usize> = HashMap::new();
    for n in nodes.iter().filter(|n| n.kind == NodeKind::Skill) {
        columns[n.lesson] = columns[n.lesson].max(n.depth + 1);
        *per_column.entry((n.lesson, n.depth)).or_default() += 1;
    }
    let tallest: Vec<usize> =
        (0..lessons).map(|l| per_column.iter().filter(|((li, _), _)| *li == l).map(|(_, &k)| k).max().unwrap_or(1)).collect();
    // Bands one under another, the whole centred on the origin.
    let mut middle = vec![0.; lessons];
    let mut top = 0.;
    for l in 0..lessons {
        let height = (tallest[l] as f64 - 1.).max(0.) * ROW;
        middle[l] = top + height / 2.;
        top += height + LESSON_GAP;
    }
    let shift = (top - LESSON_GAP) / 2.;
    let column_x = |l: usize, depth: f64| (depth - (columns[l] as f64 - 1.) / 2.) * COLUMN;
    let mut out: Vec<Option<(f64, f64)>> = nodes
        .iter()
        .map(|n| {
            if n.parent.is_some() {
                return None;
            }
            let here = per_column.get(&(n.lesson, n.depth)).copied().unwrap_or(1) as f64;
            Some((column_x(n.lesson, n.depth as f64), middle[n.lesson] - shift + (f64::from(n.row) - (here - 1.) / 2.) * ROW))
        })
        .collect();
    for (i, n) in nodes.iter().enumerate() {
        if n.kind == NodeKind::Skill || n.parent.is_some() {
            continue;
        }
        let tested: Vec<(f64, f64)> = edges.iter().filter(|e| e.1 == i && e.2 == EdgeKind::Tests).filter_map(|e| out[e.0]).collect();
        if !tested.is_empty() {
            let y = tested.iter().map(|t| t.1).sum::<f64>() / tested.len() as f64;
            out[i] = out[i].map(|(x, _)| (x, y));
        }
    }
    out
}

struct Gesture {
    start: Point<Pixels>,
    node: Option<usize>,
    moved: bool,
    camera: Camera,
    clicks: usize,
}

pub struct LessonGraph {
    nodes: Vec<GraphNode>,
    edges: Vec<(usize, usize, EdgeKind)>,
    lessons: Vec<MapLesson>,
    /// The lesson the pane is on.
    home: usize,
    /// The current skill (its note).
    current: Option<String>,
    selected: Option<String>,
    sim: Option<Simulation>,
    positions: Vec<f32>,
    camera: Camera,
    follow: Follow,
    origin: Point<Pixels>,
    size: (f32, f32),
    ticking: Option<Task<()>>,
    gesture: Option<Gesture>,
    hovered: Option<usize>,
    /// The labels drawn last frame (node, area) and the circles (for the checks).
    drawn_labels: Vec<(usize, Bounds<Pixels>)>,
    drawn_circles: Vec<Bounds<Pixels>>,
    /// The lessons' outlines as last drawn, in window points (the checks).
    drawn_regions: Vec<((f32, f32), Vec<Piece>)>,
    /// The selected node's card is open: its label is the card's title, so it isn't drawn.
    pub card_open: bool,
    /// Labels shaped in earlier frames, by text, size (half points) and
    /// colour: gpui keeps last frame's shapes only, and a zoom back and
    /// forth shaped every label again at each size (a 481-node map's zoom
    /// frame took 15 ms in the development build, most of it CoreText;
    /// November 5, 2026).
    label_lines: std::cell::RefCell<HashMap<(SharedString, u32, [u32; 4]), ShapedLine>>,
}

impl EventEmitter<GraphEvent> for LessonGraph {}

impl LessonGraph {
    pub fn new() -> LessonGraph {
        LessonGraph {
            nodes: Vec::new(),
            edges: Vec::new(),
            lessons: Vec::new(),
            home: 0,
            current: None,
            selected: None,
            sim: None,
            positions: Vec::new(),
            camera: Camera { automatic: true, ..Camera::default() },
            label_lines: Default::default(),
            follow: Follow::Near,
            origin: Point::default(),
            size: (0., 0.),
            ticking: None,
            gesture: None,
            hovered: None,
            drawn_labels: Vec::new(),
            drawn_circles: Vec::new(),
            drawn_regions: Vec::new(),
            card_open: false,
        }
    }

    /// The map to draw: its nodes, edges and lessons, the lesson the pane is
    /// on and its current skill. The layout is rebuilt only when nodes or
    /// edges change; nodes already placed keep their places.
    #[allow(clippy::too_many_arguments)]
    pub fn set_data(
        &mut self,
        nodes: Vec<GraphNode>,
        edges: Vec<(usize, usize, EdgeKind)>,
        lessons: Vec<MapLesson>,
        home: usize,
        current: Option<String>,
        selected: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let same_shape = nodes.len() == self.nodes.len()
            && nodes
                .iter()
                .zip(&self.nodes)
                .all(|(a, b)| a.path == b.path && a.kind == b.kind && a.parent == b.parent && a.lesson == b.lesson)
            && edges == self.edges;
        let moved_home = home != self.home || lessons.len() != self.lessons.len();
        if same_shape && !moved_home {
            if nodes != self.nodes || selected != self.selected || current != self.current || lessons != self.lessons {
                self.nodes = nodes;
                self.selected = selected;
                self.current = current;
                self.lessons = lessons;
                cx.notify();
            }
            return;
        }
        let old: HashMap<&str, (f64, f64)> = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(i, _)| self.positions.len() >= i * 2 + 2)
            .map(|(i, n)| (n.path.as_str(), (f64::from(self.positions[i * 2]), f64::from(self.positions[i * 2 + 1]))))
            .collect();
        let links: Vec<(u32, u32)> = edges.iter().map(|&(a, b, _)| (a as u32, b as u32)).collect();
        let params: Vec<(f64, f64)> = edges
            .iter()
            .map(|e| match e.2 {
                EdgeKind::Requires => (REQUIRES_LINK.0.max(nodes[e.1].depth.abs_diff(nodes[e.0].depth) as f64 * COLUMN), REQUIRES_LINK.1),
                EdgeKind::Across => ACROSS_LINK,
                EdgeKind::Tests => TESTS_LINK,
            })
            .collect();
        let targets = targets(&nodes, &edges, lessons.len());
        let offsets = moon_offsets(&nodes);
        // New nodes start at their targets (a moon beside its skill), so a new map opens in order.
        let place = |i: usize| -> (f64, f64) {
            if let Some(&at) = old.get(nodes[i].path.as_str()) {
                return at;
            }
            match (nodes[i].parent, offsets[i]) {
                (Some(p), Some((dx, dy))) => {
                    let (px, py) = old.get(nodes[p].path.as_str()).copied().or(targets[p]).unwrap_or((0., 0.));
                    (px + dx, py + dy)
                }
                _ => targets[i].unwrap_or((0., 0.)),
            }
        };
        let starts: Vec<(f64, f64)> = (0..nodes.len()).map(place).collect();
        let degrees = vec![0u32; nodes.len()];
        let mut sim = Simulation::new(&degrees, links, |i| Some(starts[i]));
        sim.set_radii(
            nodes
                .iter()
                .map(|n| match (n.kind, n.parent) {
                    (NodeKind::Cards, Some(_)) => MOON_ROOM + 3.,
                    (_, Some(_)) => MOON_ROOM,
                    (NodeKind::Skill, _) => SKILL_ROOM,
                    _ => HUB_ROOM,
                })
                .collect(),
        );
        sim.set_charges(
            nodes
                .iter()
                .map(|n| match (n.kind, n.parent) {
                    (_, Some(_)) => 0.,
                    (NodeKind::Skill, _) => SKILL_CHARGE,
                    _ => HUB_CHARGE,
                })
                .collect(),
        );
        sim.set_link_params(params);
        sim.set_targets(targets.clone(), HOLD.0, HOLD.1);
        sim.set_target_strengths(nodes.iter().map(|n| if n.kind == NodeKind::Skill { HOLD } else { HUB_HOLD }).collect());
        sim.set_tethers(
            nodes.iter().zip(&offsets).map(|(n, o)| n.parent.zip(*o).map(|(p, (dx, dy))| (p as u32, dx, dy))).collect(),
            TETHER,
        );
        // A map that only gained or lost a node moves gently; a new one settles first.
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
        // The hovered node and a drag's node by path: indices change with the nodes
        // (a moon of cards opening adds its cards).
        let moved = |i: Option<usize>| i.and_then(|i| self.nodes.get(i)).and_then(|n| nodes.iter().position(|m| m.path == n.path));
        self.hovered = moved(self.hovered);
        if let Some(g) = &mut self.gesture {
            g.node = g.node.and_then(|i| self.nodes.get(i)).and_then(|n| nodes.iter().position(|m| m.path == n.path));
        }
        self.nodes = nodes;
        self.edges = edges;
        self.lessons = lessons;
        self.home = home;
        self.current = current;
        self.selected = selected;
        // Another lesson, or the whole map: the camera starts again near the current skill.
        if moved_home || kept == 0 {
            self.follow = Follow::Near;
            self.camera.automatic = true;
        }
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

    /// The current skill's node, else the first skill of the home lesson.
    fn current_node(&self) -> Option<usize> {
        self.current
            .as_ref()
            .and_then(|c| self.nodes.iter().position(|n| &n.path == c))
            .or_else(|| self.nodes.iter().position(|n| n.lesson == self.home && n.kind == NodeKind::Skill))
    }

    /// What the camera shows near the current skill: it, what it requires,
    /// what requires it, and their moons.
    fn near(&self) -> Vec<usize> {
        let Some(at) = self.current_node() else { return Vec::new() };
        let mut out = vec![at];
        for &(a, b, kind) in &self.edges {
            if kind != EdgeKind::Tests && (a == at || b == at) {
                out.push(if a == at { b } else { a });
            }
        }
        let skills = out.clone();
        out.extend((0..self.nodes.len()).filter(|&i| self.nodes[i].parent.is_some_and(|p| skills.contains(&p))));
        out
    }

    /// Follows the layout while the camera isn't moved by hand, except
    /// during a drag, when the node must stay under the pointer.
    fn fit_if_automatic(&mut self) {
        let dragging = self.gesture.as_ref().is_some_and(|g| g.node.is_some() && g.moved);
        if !self.camera.automatic || dragging || self.size.0 <= 0. || self.follow == Follow::Manual {
            return;
        }
        let shown: Vec<usize> = match self.follow {
            Follow::Near => self.near(),
            _ => Vec::new(),
        };
        let shown: Vec<usize> = if shown.is_empty() { (0..self.nodes.len()).collect() } else { shown };
        let points: Vec<f32> = shown
            .iter()
            .filter(|&&i| self.positions.len() >= i * 2 + 2)
            .flat_map(|&i| [self.positions[i * 2], self.positions[i * 2 + 1]])
            .collect();
        // Room at the sides for the outer nodes' labels, and below for the last row's.
        if let Some(mut camera) = Camera::fit(&points, (self.size.0 - FIT_MARGIN.0).max(120.), (self.size.1 - FIT_MARGIN.1).max(120.)) {
            if self.follow == Follow::Near {
                camera.scale = camera.scale.min(NEAR_SCALE);
            }
            // Lifted clear of the lesson's floating bar at the bottom.
            camera.y -= 36. / camera.scale;
            self.camera = camera;
        }
    }

    /// Fit: the whole map in the pane, following the layout again.
    pub fn fit(&mut self, cx: &mut Context<Self>) {
        self.follow = Follow::All;
        self.camera.automatic = true;
        self.fit_if_automatic();
        cx.emit(GraphEvent::Moved);
        cx.notify();
    }

    /// Back to the current skill, following it again.
    pub fn show_current(&mut self, cx: &mut Context<Self>) {
        self.follow = Follow::Near;
        self.camera.automatic = true;
        self.fit_if_automatic();
        cx.emit(GraphEvent::Moved);
        cx.notify();
    }

    /// Each node's centre in the window, those shown inside the stage: where
    /// a hint presses to select it, as a click does (Vim mode's `f`).
    pub fn node_points(&self) -> Vec<(Point<Pixels>, f32)> {
        (0..self.nodes.len())
            .filter(|&i| self.positions.len() >= (i + 1) * 2 && self.shown(i))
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
        self.follow = Follow::Manual;
        cx.emit(GraphEvent::Moved);
        cx.notify();
    }

    fn view(&self, i: usize) -> (f32, f32) {
        let (x, y) = (self.positions.get(i * 2).copied().unwrap_or(0.), self.positions.get(i * 2 + 1).copied().unwrap_or(0.));
        self.camera.to_view(x, y, self.size.0, self.size.1)
    }

    fn radius(&self, i: usize) -> f32 {
        // A card group keeps room for its count.
        let floor = if self.nodes[i].kind == NodeKind::Cards {
            6.5
        } else if self.nodes[i].parent.is_some() {
            2.5
        } else {
            4.
        };
        (self.nodes[i].kind.radius() * self.camera.scale).max(floor)
    }

    /// The node in focus: hovered, else selected.
    fn focus(&self) -> Option<usize> {
        self.hovered.or_else(|| self.selected.as_ref().and_then(|s| self.nodes.iter().position(|n| &n.path == s)))
    }

    /// What the focus lights: for a skill, everything it builds on and
    /// that builds on it, their hubs and its own moons; for a moon, its
    /// skill's; for a hub, the skills it tests. `None`: no focus.
    fn lit(&self) -> Option<Vec<bool>> {
        let focus = self.focus()?;
        let n = self.nodes.len();
        let mut lit = vec![false; n];
        lit[focus] = true;
        let skill = self.nodes[focus].parent.unwrap_or(focus);
        lit[skill] = true;
        if self.nodes[skill].kind == NodeKind::Skill {
            // Up and down the prerequisites.
            for down in [false, true] {
                let mut stack = vec![skill];
                let mut seen = vec![false; n];
                while let Some(at) = stack.pop() {
                    for &(a, b, kind) in &self.edges {
                        if kind == EdgeKind::Tests {
                            continue;
                        }
                        let next = if down && a == at {
                            b
                        } else if !down && b == at {
                            a
                        } else {
                            continue;
                        };
                        if !seen[next] {
                            seen[next] = true;
                            lit[next] = true;
                            stack.push(next);
                        }
                    }
                }
            }
            for &(a, b, kind) in &self.edges {
                if kind == EdgeKind::Tests && a == skill {
                    lit[b] = true;
                }
            }
            for (i, node) in self.nodes.iter().enumerate() {
                if node.parent == Some(skill) {
                    lit[i] = true;
                }
            }
        } else {
            for &(a, b, kind) in &self.edges {
                if kind == EdgeKind::Tests && b == focus {
                    lit[a] = true;
                }
            }
        }
        Some(lit)
    }

    /// Whether node `i` is drawn: moons only from [`FAR`] in, unless lit.
    fn shown(&self, i: usize) -> bool {
        self.nodes[i].parent.is_none()
            || self.camera.scale >= FAR
            || self.focus().is_some_and(|f| f == i || self.nodes[i].parent == Some(f) || self.nodes[f].parent == self.nodes[i].parent)
    }

    fn local(&self, position: Point<Pixels>) -> (f32, f32) {
        (f32::from(position.x - self.origin.x), f32::from(position.y - self.origin.y))
    }

    fn hit(&self, x: f32, y: f32) -> Option<usize> {
        (0..self.nodes.len())
            .filter(|&i| self.shown(i))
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
        self.gesture =
            Some(Gesture { start: event.position, node: self.hit(x, y), moved: false, camera: self.camera, clicks: event.click_count });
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
                self.follow = Follow::Manual;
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
        self.follow = Follow::Manual;
        cx.emit(GraphEvent::Moved);
        cx.notify();
    }

    /// Where a node is drawn, in the graph's own coordinates: its centre,
    /// its circle's radius, and the graph's size. What a card beside it is
    /// placed by.
    pub fn place_of(&self, path: &str) -> Option<(f32, f32, f32, (f32, f32))> {
        let i = self.nodes.iter().position(|n| n.path == path)?;
        if self.positions.len() < (i + 1) * 2 {
            return None;
        }
        let (x, y) = self.view(i);
        Some((x, y, self.radius(i), self.size))
    }

    /// The camera's scale (the pane opens card groups from 1.2).
    pub fn scale(&self) -> f32 {
        self.camera.scale
    }

    /// Verification runs: the camera's scale.
    pub fn scale_for_test(&self) -> f32 {
        self.camera.scale
    }

    /// Verification runs: the card groups drawn (path, title, count, a
    /// moon of a skill), and the single cards orbiting with them.
    pub fn groups_for_test(&self) -> Vec<(String, String, usize, bool)> {
        self.nodes.iter().filter_map(|n| Some((n.path.clone(), n.title.clone(), n.count?, n.parent.is_some()))).collect()
    }

    /// Verification runs: where a node is drawn, in the window.
    pub fn node_point_for_test(&self, path: &str) -> Option<Point<Pixels>> {
        let i = self.nodes.iter().position(|n| n.path == path)?;
        if self.positions.len() < (i + 1) * 2 {
            return None;
        }
        let (x, y) = self.view(i);
        Some(point(self.origin.x + px(x), self.origin.y + px(y)))
    }

    /// Verification runs: each moon's title, its skill's, and how far apart
    /// they are drawn (window points).
    pub fn moons_for_test(&self) -> Vec<(String, String, f32)> {
        (0..self.nodes.len())
            .filter_map(|i| {
                let p = self.nodes[i].parent?;
                let (a, b) = (self.view(i), self.view(p));
                Some((self.nodes[i].title.clone(), self.nodes[p].title.clone(), (a.0 - b.0).hypot(a.1 - b.1) / self.camera.scale))
            })
            .collect()
    }

    /// Verification runs: the lessons' outlines as last drawn.
    pub fn regions_for_test(&self) -> Vec<((f32, f32), Vec<Piece>)> {
        self.drawn_regions.clone()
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

    /// Verification runs: the edges, as node indices, and their kinds.
    pub fn edges_for_test(&self) -> Vec<(usize, usize, EdgeKind)> {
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
        let scale = self.camera.scale;
        let selected = self.selected.as_ref().and_then(|s| self.nodes.iter().position(|n| &n.path == s));
        let current = self.current.as_ref().and_then(|s| self.nodes.iter().position(|n| &n.path == s));
        let lit_set = self.lit();
        let lit = |i: usize| lit_set.as_ref().is_some_and(|l| l[i]);
        let dim = |i: usize| lit_set.as_ref().is_some_and(|l| !l[i]);
        let focused = |i: usize| Some(i) == self.hovered || Some(i) == selected;
        let shown: Vec<bool> = (0..self.nodes.len()).map(|i| self.shown(i)).collect();
        let at = |i: usize| {
            let (x, y) = self.view(i);
            point(bounds.origin.x + px(x), bounds.origin.y + px(y))
        };
        let font = Font { family: ui::FONT.into(), ..Font::default() };
        // Labels: their size on screen, a little smaller zoomed out, in
        // half points, so a zoom reuses shaped labels (`label_lines`; each
        // new size shapes every label again: 480 a frame on a language
        // course's map, November 5, 2026, about 12 ms in the development
        // build; quarter points made that every other zoom step).
        let label_size = |i: usize| {
            let base = if self.nodes[i].kind == NodeKind::Skill { LABEL_SIZE } else { SMALL_LABEL_SIZE };
            ((base * scale.powf(0.15)).clamp(base - 1.5, base + 1.) * 2.).round() / 2.
        };
        let wants_label = |i: usize| {
            shown[i]
                && (focused(i)
                    || lit(i) && scale >= FAR * 0.6
                    || match self.nodes[i].parent {
                        Some(_) => scale >= MOON_LABELS,
                        None => scale >= FAR,
                    })
        };
        let mut shaped = self.label_lines.borrow_mut();
        if shaped.len() > 20_000 {
            shaped.clear();
        }
        let labels: Vec<Option<(ShapedLine, Bounds<Pixels>)>> = (0..self.nodes.len())
            .map(|i| {
                if !wants_label(i) {
                    return None;
                }
                let node = &self.nodes[i];
                let title: SharedString = cut_label(&node.title).into();
                let color = if focused(i) {
                    c.foreground
                } else if node.parent.is_some() || node.kind != NodeKind::Skill {
                    c.muted_foreground
                } else {
                    c.foreground.opacity(0.88)
                };
                let color = if dim(i) { color.opacity(0.3) } else { color };
                let size_px = label_size(i);
                let key =
                    (title.clone(), (size_px * 4.) as u32, [color.h.to_bits(), color.s.to_bits(), color.l.to_bits(), color.a.to_bits()]);
                let line = shaped
                    .entry(key)
                    .or_insert_with(|| {
                        let run = TextRun {
                            len: title.len(),
                            font: font.clone(),
                            color,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        window.text_system().shape_line(title, px(size_px), &[run], None)
                    })
                    .clone();
                let width = line.width;
                let center = at(i);
                let area = Bounds::new(
                    point(center.x - width / 2. - px(3.), center.y + px(self.radius(i) + 4.)),
                    size(width + px(6.), px(size_px * 1.4)),
                );
                Some((line, area))
            })
            .collect();
        drop(shaped);
        // The hovered node's title in full, wrapped, when its label is cut.
        let hovered_label = self.hovered.filter(|&i| self.nodes[i].title.chars().count() > LABEL_CHARS).and_then(|i| {
            let (cut, area) = labels[i].as_ref()?;
            let node = &self.nodes[i];
            let size_px = cut.font_size;
            let run = TextRun {
                len: node.title.len(),
                font: font.clone(),
                color: c.foreground,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let wrap = (area.size.width - px(6.)).max(px(f32::from(size_px) * 14.));
            let lines = window.text_system().shape_text(node.title.clone().into(), size_px, &[run], Some(wrap), Some(6)).ok()?;
            let line = lines.into_iter().next()?;
            let line_height = px(f32::from(size_px) * 1.4);
            let rows = line.wrap_boundaries().len() + 1;
            let center = at(i);
            let area = Bounds::new(point(center.x - wrap / 2. - px(3.), area.origin.y), size(wrap + px(6.), line_height * rows as f32));
            Some((i, line, area, line_height))
        });
        // The lessons' regions, in the whole map: each lesson's shown nodes
        // inside one smooth outline (window points), captioned.
        let mut regions: Vec<((f32, f32), Vec<Piece>)> = Vec::new();
        let mut captions: Vec<(ShapedLine, Point<Pixels>, Pixels)> = Vec::new();
        if self.lessons.len() > 1 {
            for (l, lesson) in self.lessons.iter().enumerate() {
                let members: Vec<(f32, f32)> = (0..self.nodes.len())
                    .filter(|&i| self.nodes[i].lesson == l && shown[i])
                    .map(|i| {
                        let p = at(i);
                        (f32::from(p.x), f32::from(p.y))
                    })
                    .collect();
                let Some(shape) = outline(&members, (REGION_PAD * scale).max(14.)) else { continue };
                let (top, middle_x, middle_y) = {
                    let (ys, xs): (Vec<f32>, Vec<f32>) = members.iter().map(|p| (p.1, p.0)).unzip();
                    let top = ys.iter().cloned().fold(f32::INFINITY, f32::min) - (REGION_PAD * scale).max(14.);
                    (top, xs.iter().sum::<f32>() / xs.len() as f32, ys.iter().sum::<f32>() / ys.len() as f32)
                };
                let far = scale < FAR;
                let caption = format!("{} · {}/{}", lesson.title, lesson.done, lesson.total);
                let size_px = if far { 18. } else { 13. };
                let home = l == self.home;
                let run = TextRun {
                    len: caption.len(),
                    font: Font { weight: FontWeight::SEMIBOLD, ..font.clone() },
                    color: if home { c.foreground } else { c.muted_foreground },
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = window.text_system().shape_line(caption.into(), px(size_px), &[run], None);
                let width = line.width;
                let origin = if far {
                    point(px(middle_x) - width / 2., px(middle_y - size_px * 0.7))
                } else {
                    point(px(middle_x) - width / 2., px(top - size_px * 1.8))
                };
                captions.push((line, origin, px(size_px * 1.3)));
                regions.push(shape);
            }
        }
        let mut labels_out: Vec<(usize, Bounds<Pixels>)> = Vec::new();
        let mut circles_out: Vec<Bounds<Pixels>> = Vec::new();
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (start, pieces) in &regions {
                let build = |mut path: PathBuilder| {
                    path.move_to(point(px(start.0), px(start.1)));
                    for piece in pieces {
                        match *piece {
                            Piece::Line(to) => path.line_to(point(px(to.0), px(to.1))),
                            Piece::Cubic(c1, c2, to) => {
                                path.cubic_bezier_to(point(px(to.0), px(to.1)), point(px(c1.0), px(c1.1)), point(px(c2.0), px(c2.1)))
                            }
                        }
                    }
                    path.close();
                    path
                };
                if let Ok(path) = build(PathBuilder::fill()).build() {
                    window.paint_path(path, c.accent.opacity(0.035));
                }
                if let Ok(path) = build(PathBuilder::stroke(px(1.2)).dash_array(&[px(5.), px(5.)])).build() {
                    window.paint_path(path, c.accent.opacity(0.3));
                }
            }
            for (line, origin, height) in &captions {
                let _ = line.paint(*origin, *height, TextAlign::Left, None, window, cx);
            }
            // Lines, prerequisite to dependent: curves that leave and arrive
            // horizontally (straight when the two are nearly above each
            // other), with an arrowhead at the circle. A hub's only in focus.
            for &(a, b, kind) in &self.edges {
                if !shown[a] || !shown[b] {
                    continue;
                }
                let both = lit(a) && lit(b);
                if kind == EdgeKind::Tests && !(both && (self.focus() == Some(b) || self.focus() == Some(a))) {
                    continue;
                }
                let (pa, pb) = (at(a), at(b));
                let (ra, rb) = (self.radius(a) + 2., self.radius(b) + 3.);
                let dx = f32::from(pb.x - pa.x);
                let color = if lit_set.is_some() {
                    if both { c.foreground.opacity(0.6) } else { c.muted_foreground.opacity(0.06) }
                } else if scale < FAR {
                    c.muted_foreground.opacity(0.18)
                } else {
                    c.muted_foreground.opacity(0.32)
                };
                let width = px(if both { 1.6 } else { 1.1 });
                let head = (6. * scale.sqrt()).clamp(3.5, 8.);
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
                if kind != EdgeKind::Requires {
                    line = line.dash_array(&[px(4.), px(4.)]);
                }
                line.move_to(from);
                line.cubic_bezier_to(base, c1, c2);
                if let Ok(path) = line.build() {
                    window.paint_path(path, color);
                }
                let (bx, by) = (f32::from(base.x), f32::from(base.y));
                let mut arrow = PathBuilder::fill();
                arrow.add_polygon(
                    &[
                        tip,
                        point(px(bx - uy * head * 0.5), px(by + ux * head * 0.5)),
                        point(px(bx + uy * head * 0.5), px(by - ux * head * 0.5)),
                    ],
                    true,
                );
                if let Ok(path) = arrow.build() {
                    window.paint_path(path, color);
                }
            }
            // Circles, with their mastery rings: moons first, so a skill draws over its moons.
            let mut order: Vec<usize> = (0..self.nodes.len()).filter(|&i| shown[i]).collect();
            order.sort_by_key(|&i| (self.nodes[i].parent.is_none(), lit(i)));
            for i in order {
                let node = &self.nodes[i];
                let center = at(i);
                let r = self.radius(i);
                let kind = node.kind.color(&c);
                let faint = if dim(i) { 0.22 } else { 1. };
                let circle =
                    |radius: f32| Bounds::new(point(center.x - px(radius), center.y - px(radius)), size(px(radius * 2.), px(radius * 2.)));
                if focused(i) {
                    let ring = if Some(i) == selected { c.ring } else { c.muted_foreground.opacity(0.5) };
                    window.paint_quad(quad(circle(r + 5.), px(r + 5.), transparent_black(), px(2.), ring, BorderStyle::Solid));
                }
                if Some(i) == current && !focused(i) {
                    // The current skill: a dashed ring.
                    let ring = r + 5.;
                    let mut dashed = PathBuilder::stroke(px(1.5)).dash_array(&[px(3.), px(3.)]);
                    for s in 0..=48 {
                        let angle = std::f32::consts::TAU * s as f32 / 48.;
                        let p = point(center.x + px(ring * angle.cos()), center.y + px(ring * angle.sin()));
                        if s == 0 { dashed.move_to(p) } else { dashed.line_to(p) }
                    }
                    if let Ok(path) = dashed.build() {
                        window.paint_path(path, c.foreground.opacity(0.7 * faint));
                    }
                }
                // The disc: the pane's background under the kind's colour, deeper with mastery.
                window.paint_quad(fill(circle(r), c.background).corner_radii(px(r)));
                let depth = if node.mastered { 0.42 } else { 0.12 + 0.25 * node.mastery.clamp(0., 1.) };
                window.paint_quad(fill(circle(r), kind.opacity(depth * faint)).corner_radii(px(r)));
                // The ring's track, then the arc of mastery from the top, clockwise.
                let stroke = (r * 0.2).clamp(1.2, 3.5);
                let track = r - stroke / 2.;
                window.paint_quad(quad(circle(r), px(r), transparent_black(), px(stroke), kind.opacity(0.28 * faint), BorderStyle::Solid));
                if let Some(n) = node.count.filter(|_| r >= 6.) {
                    let text = if n >= 10_000 {
                        format!("{}k", n / 1000)
                    } else if n >= 1000 {
                        format!("{:.1}k", n as f32 / 1000.)
                    } else {
                        n.to_string()
                    };
                    let size_px = (r * 0.78).clamp(7., 13.);
                    let run = TextRun {
                        len: text.len(),
                        font: Font { weight: FontWeight::SEMIBOLD, ..font.clone() },
                        color: c.foreground.opacity(faint),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let line = window.text_system().shape_line(text.into(), px(size_px), &[run], None);
                    let origin = point(center.x - line.width / 2., center.y - px(size_px * 0.65));
                    let _ = line.paint(origin, px(size_px * 1.3), TextAlign::Left, None, window, cx);
                }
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
            // Labels under the circles: focused and lit ones first, then the
            // current skill, skills, hubs and moons; one that would cover a
            // label already drawn (or a focused circle) is left out.
            let rank = |i: usize| {
                (!focused(i), !lit(i), Some(i) != current, self.nodes[i].parent.is_some(), self.nodes[i].kind != NodeKind::Skill)
            };
            let mut order: Vec<usize> = (0..self.nodes.len()).filter(|&i| labels[i].is_some()).collect();
            order.sort_by_key(|&i| rank(i));
            let mut taken: Vec<Bounds<Pixels>> = hovered_label.iter().map(|(_, _, area, _)| *area).collect();
            let mut drawn_labels: Vec<(usize, Bounds<Pixels>)> = Vec::new();
            let circles: Vec<Bounds<Pixels>> = (0..self.nodes.len())
                .map(|i| {
                    let c = at(i);
                    let r = px(self.radius(i));
                    Bounds::new(point(c.x - r, c.y - r), size(r * 2., r * 2.))
                })
                .collect();
            // Focused circles stay visible: labels that would cover them give way.
            for i in (0..self.nodes.len()).filter(|&i| focused(i)) {
                let center = at(i);
                let r = px(self.radius(i) + 3.);
                taken.push(Bounds::new(point(center.x - r, center.y - r), size(r * 2., r * 2.)));
            }
            for i in order {
                if hovered_label.as_ref().is_some_and(|(h, ..)| *h == i) {
                    continue;
                }
                let Some((line, area)) = &labels[i] else { continue };
                if self.card_open && Some(i) == selected && Some(i) != self.hovered {
                    continue;
                }
                if !focused(i) && taken.iter().any(|t| t.intersects(area)) {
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
        self.drawn_labels = labels_out;
        self.drawn_circles = circles_out;
        self.drawn_regions = regions;
    }
}

impl Render for LessonGraph {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("learn-graph-stage")
            .size_full()
            .cursor(if self.hovered.is_some() { CursorStyle::PointingHand } else { CursorStyle::Arrow })
            .child(GraphElement { graph: cx.entity().downgrade() })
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

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) -> Self::PrepaintState {
        Some(window.insert_hitbox(bounds, HitboxBehavior::Normal))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        state: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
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
