//! The graph's canvas (`GraphCanvas` in `src/graph/canvas.ts`): camera,
//! pointer and keys, hover, and painting. Its own view, so a frame of the
//! moving layout, a pan or a drag redraws only this, never the pane's header
//! and list or the workspace.
//!
//! - **Painting** is batched. At rest, the edges are one picture drawn off
//!   the main thread (`raster`), moved by pans; while anything moves they
//!   are one path of thin quads in `--muted` mixed with the background at
//!   0.3, as the canvas strokes one path (overlaps don't darken). The
//!   hovered node's links are a second path; nodes are rounded quads
//!   (squares for tags) sharing one layer. Off-screen nodes and edges are
//!   skipped.
//! - **Labels:** shaped once per node and kept until the graph or theme
//!   changes. Level of detail as the canvas: hovered and connected nodes
//!   always, others when there are fewer than 60 nodes or the zoom passes
//!   0.85; the 180 most important on screen, then collision-limited.
//! - **Camera:** wheel, pinch, +/− and the buttons zoom about a point;
//!   dragging the background and arrows pan; `0` and Fit frame the graph.
//!   An automatic (fitted) camera follows resizing and the settling layout
//!   until a manual pan or zoom. Saved 150 ms after it last changes.
//! - **Gestures:** a press on a node that moves 4 px drags it (pinned in the
//!   layout until release); otherwise a click opens it (⌘/Ctrl in the
//!   background), Shift-click or a tag explores its neighbourhood. Escape
//!   cancels a gesture and puts the camera back.

use super::layout::Layout;
use gpui_kit::*;
use note_model::graph::{Camera, GraphData, node_radius};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What the stage asks of its pane.
#[derive(Clone, Debug)]
pub enum StageEvent {
    /// Open a node's note; `background` for ⌘/Ctrl-click.
    Open { node: usize, background: bool },
    /// Explore a node's neighbourhood.
    Focus(usize),
    /// The camera to save in the pane's state.
    Camera(Camera),
}

impl EventEmitter<StageEvent> for GraphStage {}

struct Gesture {
    start: Point<Pixels>,
    camera: Camera,
    node: Option<usize>,
    moved: bool,
    shift: bool,
    background: bool,
}

/// Colours of the graph (`palette()` in canvas.ts), with the edge colours
/// pre-mixed over the background.
#[derive(Clone, Copy)]
struct Colors {
    background: Hsla,
    text: Hsla,
    node: Hsla,
    tag: Hsla,
    accent: Hsla,
    /// `--muted` at 0.3 over the background; 0.12 while a node is hovered.
    edge: Hsla,
    edge_dim: Hsla,
    /// `--accent` at 0.9 over the background.
    edge_lit: Hsla,
}

impl Colors {
    fn new(cx: &App) -> Colors {
        let c = ::ui::colors(cx);
        let background = c.document;
        let muted = c.muted_foreground;
        let accent = c.accent;
        Colors {
            background,
            text: c.foreground,
            node: muted,
            tag: c.success,
            accent,
            edge: background.blend(muted.opacity(0.3)),
            edge_dim: background.blend(muted.opacity(0.12)),
            edge_lit: background.blend(accent.opacity(0.9)),
        }
    }
}

/// Measurements for verification runs.
#[derive(Default, Clone)]
pub struct StageStats {
    pub paints: u64,
    /// The last paint's work, in ms.
    pub paint_ms: Vec<f32>,
    pub edges_drawn: usize,
    pub nodes_drawn: usize,
    pub labels_drawn: usize,
    /// The last paint drew the edges from the resting picture.
    pub cached: bool,
}

pub struct GraphStage {
    /// Vim mode's node hints (`f`): label and node, and the letters typed.
    hints: Option<(Vec<(String, usize)>, String)>,
    /// The pan keys' motion (`app_core::key_scroll`).
    key_scroll: app_core::key_scroll::KeyScroll,
    pub graph: Arc<GraphData>,
    neighbors: Vec<Vec<u32>>,
    /// Node indices by degree, most connected first (label candidates).
    by_degree: Vec<u32>,
    pub version: u64,
    pub layout: Layout,
    positions: Arc<Vec<f32>>,
    pub camera: Camera,
    /// Frame the graph at the next positions (a new filter, a first load).
    needs_fit: bool,
    pub size: Size<Pixels>,
    origin: Point<Pixels>,
    pub hover: Option<usize>,
    gesture: Option<Gesture>,
    /// A dragged node's position, drawn ahead of the layout's frames.
    dragged: Option<(usize, f32, f32)>,
    labels: HashMap<usize, (ShapedLine, f32)>,
    label_key: Option<(u64, Hsla, Hsla)>,
    colors: Colors,
    save: Option<Task<()>>,
    pub focus_handle: FocusHandle,
    pub stats: StageStats,
    /// Measure each paint (verification runs).
    pub measure: bool,
    /// The pane waits for this stage to be drawn (it does no catalog work
    /// while hidden): the next paint calls `on_seen`.
    seen_wanted: bool,
    /// Keeps the hover against the real pointer's moves (verification
    /// runs: the hidden window's real pointer is elsewhere).
    pub hold_hover: bool,
    on_seen: Option<std::rc::Rc<dyn Fn(&mut App)>>,
    /// The resting edge layer as a picture (`raster`), and what it's for.
    edge_cache: Option<EdgeCache>,
    /// What the last paint would cache, and a picture on its way.
    last_key: Option<CacheKey>,
    pending: Option<CacheKey>,
    cache_task: Option<Task<()>>,
    /// Pictures replaced, to free from the atlas at the next paint.
    retired: Vec<Arc<RenderImage>>,
    _theme: Subscription,
}

/// What an edge picture depends on: the graph and its resting positions,
/// the zoom, the view and the colour. A pan only moves it.
#[derive(Clone, Copy, PartialEq)]
struct CacheKey {
    version: u64,
    positions: usize,
    scale: f32,
    view: (u32, u32),
    factor: f32,
    color: Hsla,
}

struct EdgeCache {
    key: CacheKey,
    /// The camera it was drawn at, and its bounds then (view points).
    camera: Camera,
    bounds: (f32, f32, f32, f32),
    normal: Arc<RenderImage>,
    /// The same lines at the hovered opacity, made when first wanted.
    dim: Option<Arc<RenderImage>>,
    dim_pending: bool,
}

/// How far beyond the view an edge picture reaches, as a share of the view,
/// so a pan has room before the live path takes over.
const CACHE_MARGIN: f32 = 0.2;
/// The largest picture side, in device pixels.
const CACHE_MAX: f32 = 4096.;

const LABEL_SIZE: f32 = 12.;

impl GraphStage {
    pub fn new(camera: Option<Camera>, layout: Layout, cx: &mut Context<Self>) -> GraphStage {
        let automatic = camera.is_none_or(|c| c.automatic);
        // Vim mode: while node hints show, their letters come here first.
        let stage = cx.weak_entity();
        let focus_handle = cx.focus_handle();
        crate::vim_mode::register(&focus_handle, move |keystroke, _, cx| {
            stage.update(cx, |stage, cx| stage.hint_key(keystroke, cx)).unwrap_or(crate::vim_mode::EditorKey::Off)
        });
        GraphStage {
            hints: None,
            key_scroll: Default::default(),
            graph: Arc::new(GraphData::default()),
            neighbors: Vec::new(),
            by_degree: Vec::new(),
            version: 0,
            layout,
            positions: Arc::new(Vec::new()),
            camera: camera.unwrap_or_default(),
            needs_fit: automatic,
            size: Size::default(),
            origin: Point::default(),
            hover: None,
            gesture: None,
            dragged: None,
            labels: HashMap::new(),
            label_key: None,
            colors: Colors::new(cx),
            save: None,
            focus_handle,
            stats: StageStats::default(),
            measure: false,
            seen_wanted: false,
            hold_hover: false,
            on_seen: None,
            edge_cache: None,
            last_key: None,
            pending: None,
            cache_task: None,
            retired: Vec::new(),
            _theme: cx.observe_global::<crate::appearance::Appearance>(|this: &mut GraphStage, cx| {
                this.colors = Colors::new(cx);
                cx.notify();
            }),
        }
    }

    /// Calls `on_seen` at the next paint: only a stage on screen paints.
    pub fn when_seen(&mut self, on_seen: std::rc::Rc<dyn Fn(&mut App)>, cx: &mut Context<Self>) {
        self.on_seen = Some(on_seen);
        self.seen_wanted = true;
        cx.notify();
    }

    /// `setGraph(graph, fit)`: a new graph for the layout's `version`.
    pub fn set_graph(&mut self, graph: Arc<GraphData>, version: u64, fit: bool, cx: &mut Context<Self>) {
        self.cancel(cx);
        self.neighbors = graph.neighbors();
        let mut by_degree: Vec<u32> = (0..graph.nodes.len() as u32).collect();
        by_degree.sort_by_key(|&i| std::cmp::Reverse(graph.nodes[i as usize].degree));
        self.by_degree = by_degree;
        self.graph = graph;
        self.version = version;
        self.hover = None;
        self.labels.clear();
        self.needs_fit |= fit;
        cx.notify();
    }

    fn colors_changed(&self) -> bool {
        self.label_key.is_none_or(|(v, text, accent)| v != self.version || text != self.colors.text || accent != self.colors.accent)
    }

    /// The current positions, if they belong to the graph shown.
    fn current_positions(&mut self) -> bool {
        let frame = self.layout.frame();
        if frame.version == self.version && frame.positions.len() == self.graph.nodes.len() * 2 {
            self.positions = frame.positions;
        }
        self.positions.len() == self.graph.nodes.len() * 2 && !self.graph.nodes.is_empty()
    }

    fn point(&self, i: usize) -> (f32, f32) {
        let (x, y) = match self.dragged {
            Some((node, x, y)) if node == i => (x, y),
            _ => (self.positions[i * 2], self.positions[i * 2 + 1]),
        };
        let (w, h) = self.view_size();
        self.camera.to_view(x, y, w, h)
    }

    fn view_size(&self) -> (f32, f32) {
        (f32::from(self.size.width), f32::from(self.size.height))
    }

    /// `fit()`.
    pub fn fit(&mut self, save: bool, cx: &mut Context<Self>) {
        self.needs_fit = false;
        self.key_scroll.stop();
        let (w, h) = self.view_size();
        if let Some(camera) = Camera::fit(&self.positions, w, h) {
            if camera != self.camera {
                self.camera = camera;
                if save {
                    self.schedule_save(cx);
                }
            }
        } else {
            self.camera.automatic = true;
        }
        cx.notify();
    }

    /// `zoom(factor, cx, cy)`, about the view's centre without a point.
    pub fn zoom(&mut self, factor: f32, at: Option<(f32, f32)>, cx: &mut Context<Self>) {
        let (w, h) = self.view_size();
        let (px, py) = at.unwrap_or((w / 2., h / 2.));
        self.camera = self.camera.zoom(factor, px, py, w, h);
        self.schedule_save(cx);
        cx.notify();
    }

    fn pan(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        self.camera.x += dx / self.camera.scale;
        self.camera.y += dy / self.camera.scale;
        self.camera.automatic = false;
        self.schedule_save(cx);
        cx.notify();
    }

    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        self.save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(150)).await;
            let _ = this.update(cx, |this, cx| {
                let camera = this.camera;
                cx.emit(StageEvent::Camera(camera));
            });
        }));
    }

    /// The node under a view point (`hit`).
    fn hit(&self, x: f32, y: f32) -> Option<usize> {
        if self.positions.len() != self.graph.nodes.len() * 2 {
            return None;
        }
        let scale = self.camera.scale;
        let mut best = None;
        let mut distance = f32::INFINITY;
        for (i, node) in self.graph.nodes.iter().enumerate() {
            let (px, py) = self.point(i);
            let d = (px - x).hypot(py - y);
            if d < (node_radius(node.degree) * scale + 4.).max(9.) && d < distance {
                best = Some(i);
                distance = d;
            }
        }
        best
    }

    fn local(&self, position: Point<Pixels>) -> (f32, f32) {
        (f32::from(position.x - self.origin.x), f32::from(position.y - self.origin.y))
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        self.hints = None;
        let (x, y) = self.local(event.position);
        self.gesture = Some(Gesture {
            start: event.position,
            camera: self.camera,
            node: self.hit(x, y),
            moved: false,
            shift: event.modifiers.shift,
            background: event.modifiers.platform || event.modifiers.control,
        });
    }

    fn mouse_drag(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(gesture) = &mut self.gesture else { return };
        let dx = f32::from(position.x - gesture.start.x);
        let dy = f32::from(position.y - gesture.start.y);
        if !gesture.moved && dx.hypot(dy) < 4. {
            return;
        }
        gesture.moved = true;
        let (node, start) = (gesture.node, gesture.camera);
        match node {
            Some(node) => {
                let (lx, ly) = self.local(position);
                let (w, h) = self.view_size();
                let (x, y) = self.camera.to_world(lx, ly, w, h);
                self.camera.automatic = false;
                self.dragged = Some((node, x, y));
                self.layout.drag(self.version, node, Some((x, y)));
            }
            None => {
                self.camera = Camera { x: start.x + dx / start.scale, y: start.y + dy / start.scale, scale: start.scale, automatic: false };
            }
        }
        cx.notify();
    }

    fn mouse_up(&mut self, cx: &mut Context<Self>) {
        let Some(gesture) = self.gesture.take() else { return };
        if gesture.moved {
            if let Some(node) = gesture.node {
                self.release(node);
            }
            self.schedule_save(cx);
        } else if let Some(node) = gesture.node {
            let tag = self.graph.nodes.get(node).is_none_or(|n| n.path.is_none());
            if gesture.shift || tag {
                cx.emit(StageEvent::Focus(node));
            } else {
                cx.emit(StageEvent::Open { node, background: gesture.background });
            }
        }
        cx.notify();
    }

    /// A dragged node goes back to the layout where it was let go.
    fn release(&mut self, node: usize) {
        self.layout.drag(self.version, node, None);
        // Keep drawing it at the pointer until the layout's frame has it.
        self.dragged = None;
    }

    /// `cancel()`: Escape, a new graph.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(gesture) = self.gesture.take() {
            if let Some(node) = gesture.node
                && gesture.moved
            {
                self.release(node);
            }
            self.camera = gesture.camera;
        }
        self.hover = None;
        cx.notify();
    }

    fn mouse_move(&mut self, position: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        if self.gesture.is_some() || self.hold_hover {
            return;
        }
        let hover = position.and_then(|p| {
            let (x, y) = self.local(p);
            self.hit(x, y)
        });
        if hover != self.hover {
            self.hover = hover;
            cx.notify();
        }
    }

    /// The canvas's keys: Escape, +/=, −, 0 and the arrows.
    pub fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        if k.modifiers.platform || k.modifiers.control || k.modifiers.alt {
            return;
        }
        match k.key.as_str() {
            "escape" => self.cancel(cx),
            "0" => self.fit(true, cx),
            "+" | "=" => self.zoom(1.25, None, cx),
            "-" => self.zoom(0.8, None, cx),
            "left" => self.pan(40., 0., cx),
            "right" => self.pan(-40., 0., cx),
            "up" => self.pan(0., 40., cx),
            "down" => self.pan(0., -40., cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Draws a frame (`draw()`).
    fn paint(&mut self, bounds: Bounds<Pixels>, hitbox: &Hitbox, window: &mut Window, cx: &mut Context<Self>) {
        let started = Instant::now();
        self.layout.painted();
        if std::mem::take(&mut self.seen_wanted)
            && let Some(on_seen) = self.on_seen.clone()
        {
            cx.defer(move |cx| on_seen(cx));
        }
        let resized = bounds.size != self.size;
        self.size = bounds.size;
        self.origin = bounds.origin;
        let colors = self.colors;
        window.paint_quad(fill(bounds, colors.background));
        let frame = self.layout.frame();
        let ready = self.current_positions();
        // Keep drawing while the layout moves; a paused layout resumes on
        // this paint and needs the next one.
        if frame.running || frame.paused {
            window.request_animation_frame();
        }
        if !ready {
            return;
        }
        if self.needs_fit || (self.camera.automatic && (resized || frame.running)) {
            let save = self.needs_fit || !frame.running;
            self.fit(save, cx);
        } else if self.camera.automatic && self.save.is_none() {
            self.schedule_save(cx);
        }
        let (width, height) = self.view_size();
        let scale = self.camera.scale;
        let n = self.graph.nodes.len();
        let mut screen: Vec<(f32, f32)> = Vec::with_capacity(n);
        for i in 0..n {
            screen.push(self.point(i));
        }
        let ox = f32::from(bounds.origin.x);
        let oy = f32::from(bounds.origin.y);
        for image in self.retired.drain(..) {
            let _ = window.drop_image(image);
        }
        let picture = self.edge_picture(&frame, self.hover.is_some_and(|h| h < n), window.scale_factor(), bounds, cx);
        let hovered = self.hover.filter(|&h| h < n);
        let connected: Option<&[u32]> = hovered.map(|h| self.neighbors[h].as_slice());
        let mut lit = vec![false; if hovered.is_some() { n } else { 0 }];
        if let (Some(h), Some(near)) = (hovered, connected) {
            lit[h] = true;
            for &j in near {
                lit[j as usize] = true;
            }
        }
        let important = |i: usize| hovered.is_some() && lit[i];
        let mut edges_drawn = 0;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            // Edges: one path of thin quads, 0.8 px.
            let visible = |a: (f32, f32), b: (f32, f32)| {
                !((a.0 < 0. && b.0 < 0.) || (a.1 < 0. && b.1 < 0.) || (a.0 > width && b.0 > width) || (a.1 > height && b.1 > height))
            };
            match &picture {
                Some((image, image_bounds)) => {
                    let _ = window.paint_image(bounds, *image_bounds, Corners::default(), image.clone(), 0, false);
                    edges_drawn = self.graph.edges.len();
                }
                None => {
                    let mut lines = Lines::with_capacity(self.graph.edges.len());
                    for edge in &self.graph.edges {
                        let (a, b) = (screen[edge.source as usize], screen[edge.target as usize]);
                        if visible(a, b) && lines.push((a.0 + ox, a.1 + oy), (b.0 + ox, b.1 + oy), 0.8) {
                            edges_drawn += 1;
                        }
                    }
                    if let Some(path) = lines.into_path() {
                        window.paint_path(path, if hovered.is_some() { colors.edge_dim } else { colors.edge });
                    }
                }
            }
            if let (Some(h), Some(near)) = (hovered, connected) {
                let mut lines = Lines::with_capacity(near.len());
                let a = screen[h];
                for &j in near {
                    let b = screen[j as usize];
                    lines.push((a.0 + ox, a.1 + oy), (b.0 + ox, b.1 + oy), 1.3);
                }
                if let Some(path) = lines.into_path() {
                    window.paint_path(path, colors.edge_lit);
                }
            }
        });
        // Nodes.
        let mut nodes_drawn = 0;
        let mut candidates: Vec<usize> = Vec::new();
        let few = n < 60;
        let dense = scale > 0.85;
        // One layer: every node shares a draw order, so thousands of quads
        // skip the scene's bounds tree (they draw in insertion order).
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.paint_layer(bounds, |window| {
                for (i, node) in self.graph.nodes.iter().enumerate() {
                    let (sx, sy) = screen[i];
                    if sx < -20. || sy < -20. || sx > width + 20. || sy > height + 20. {
                        continue;
                    }
                    let lit = important(i);
                    let color = if lit {
                        colors.accent
                    } else if node.tag {
                        colors.tag
                    } else {
                        colors.node
                    };
                    let color = if hovered.is_some() && !lit { color.opacity(0.25) } else { color };
                    let r = (node_radius(node.degree) * scale).max(2.);
                    let rect = Bounds::new(point(px(sx + ox - r), px(sy + oy - r)), size(px(r * 2.), px(r * 2.)));
                    window.paint_quad(fill(rect, color).corner_radii(if node.tag { px(0.) } else { px(r) }));
                    nodes_drawn += 1;
                }
            })
        });
        // Label candidates: important nodes first, then by degree, on screen,
        // at most 180 (`labels.sort(...).slice(0, 180)`).
        let on_screen = |i: usize| {
            let (x, y) = screen[i];
            !(x < -20. || y < -20. || x > width + 20. || y > height + 20.)
        };
        if let (Some(h), Some(near)) = (hovered, connected) {
            let mut lit_nodes: Vec<usize> = std::iter::once(h).chain(near.iter().map(|&j| j as usize)).filter(|&i| on_screen(i)).collect();
            lit_nodes.sort_by_key(|&i| std::cmp::Reverse(self.graph.nodes[i].degree));
            candidates.extend(lit_nodes);
        }
        if few || dense {
            for &i in &self.by_degree {
                if candidates.len() >= 180 {
                    break;
                }
                let i = i as usize;
                if on_screen(i) && !important(i) {
                    candidates.push(i);
                }
            }
        }
        candidates.truncate(180);
        // Labels: shaped once per node, collision-limited.
        if self.colors_changed() {
            self.labels.clear();
            self.label_key = Some((self.version, colors.text, colors.accent));
        }
        let mut occupied: Vec<(f32, f32, f32)> = Vec::new();
        let mut labels_drawn = 0;
        let font = Font { family: "Inter".into(), ..Font::default() };
        // Labels never overlap one another, so they share a layer too.
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.paint_layer(bounds, |window| {
                for &i in &candidates {
                    let lit = important(i);
                    let shaped = self.labels.entry(i).or_insert_with(|| {
                        let title = &self.graph.nodes[i].title;
                        let text: String = if title.encode_utf16().count() > 48 {
                            format!("{}…", title.chars().take(45).collect::<String>())
                        } else {
                            title.clone()
                        };
                        let run = TextRun {
                            len: text.len(),
                            font: font.clone(),
                            color: colors.text,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window.text_system().shape_line(text.into(), px(LABEL_SIZE), &[run], None);
                        let w = f32::from(line.width) + 8.;
                        (line, w)
                    });
                    let w = shaped.1;
                    let r = (node_radius(self.graph.nodes[i].degree) * scale).max(2.);
                    let (sx, sy) = screen[i];
                    let lx = (sx).min(width - w / 2. - 4.).max(w / 2. + 4.);
                    let ly = (sy + r + 15.).min(height - 12.);
                    if occupied.iter().any(|&(x, y, ow)| (y - ly).abs() < 17. && (x - lx).abs() < (ow + w) / 2.) {
                        continue;
                    }
                    occupied.push((lx, ly, w));
                    window.paint_quad(fill(
                        Bounds::new(point(px(lx - w / 2. + ox), px(ly - 8. + oy)), size(px(w), px(16.))),
                        colors.background,
                    ));
                    let line = &shaped.0;
                    let text_color = if lit { colors.accent } else { colors.text };
                    let origin = point(px(lx - w / 2. + 4. + ox), px(ly - 8. + oy));
                    if text_color == colors.text {
                        let _ = line.paint(origin, px(16.), TextAlign::Left, None, window, cx);
                    } else {
                        // An accent label: shaped again in that colour (cached by gpui).
                        let run = TextRun {
                            len: line.text.len(),
                            font: font.clone(),
                            color: text_color,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let accent = window.text_system().shape_line(line.text.clone(), px(LABEL_SIZE), &[run], None);
                        let _ = accent.paint(origin, px(16.), TextAlign::Left, None, window, cx);
                    }
                    labels_drawn += 1;
                }
            })
        });
        let cursor = if self.gesture.as_ref().is_some_and(|g| g.moved) {
            CursorStyle::ClosedHand
        } else if self.hover.is_some() {
            CursorStyle::PointingHand
        } else {
            CursorStyle::OpenHand
        };
        window.set_cursor_style(cursor, hitbox);
        self.stats.paints += 1;
        self.stats.edges_drawn = edges_drawn;
        self.stats.nodes_drawn = nodes_drawn;
        self.stats.labels_drawn = labels_drawn;
        self.stats.cached = picture.is_some();
        if self.measure {
            self.stats.paint_ms.push(started.elapsed().as_secs_f32() * 1000.);
        }
    }

    /// The resting edge picture to draw this frame, with its bounds in the
    /// window, if one matches; otherwise asks for one once the layout rests.
    fn edge_picture(
        &mut self,
        frame: &super::layout::Frame,
        hovered: bool,
        factor: f32,
        bounds: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<(Arc<RenderImage>, Bounds<Pixels>)> {
        let (width, height) = self.view_size();
        let key = CacheKey {
            version: self.version,
            positions: Arc::as_ptr(&self.positions) as usize,
            scale: self.camera.scale,
            view: (width.round() as u32, height.round() as u32),
            factor,
            color: self.colors.node,
        };
        self.last_key = Some(key);
        let resting = !frame.running && self.dragged.is_none() && frame.version == self.version;
        let mut wanted = resting;
        let mut picture = None;
        if let Some(cache) = &mut self.edge_cache
            && cache.key == key
        {
            let dx = (self.camera.x - cache.camera.x) * key.scale;
            let dy = (self.camera.y - cache.camera.y) * key.scale;
            let (x, y, w, h) = cache.bounds;
            let (x, y) = (x + dx, y + dy);
            let covers = x <= 0.5 && y <= 0.5 && x + w >= width - 0.5 && y + h >= height - 0.5;
            if covers {
                wanted = false;
                let image = if hovered {
                    if cache.dim.is_none() && !cache.dim_pending {
                        cache.dim_pending = true;
                        let normal = cache.normal.clone();
                        let task = cx.spawn(async move |this, cx| {
                            let dim = cx.background_executor().spawn(async move { super::raster::scaled(&normal, 0.4) }).await;
                            let _ = this.update(cx, |this, cx| {
                                if let Some(cache) = &mut this.edge_cache
                                    && cache.key == key
                                {
                                    cache.dim = dim;
                                    cache.dim_pending = false;
                                    cx.notify();
                                }
                            });
                        });
                        task.detach();
                    }
                    cache.dim.clone()
                } else {
                    Some(cache.normal.clone())
                };
                let origin = bounds.origin;
                picture = image.map(|image| (image, Bounds::new(point(origin.x + px(x), origin.y + px(y)), size(px(w), px(h)))));
            }
        }
        if wanted && self.pending != Some(key) {
            self.request_picture(key, cx);
        }
        picture
    }

    /// Draws the edge picture for `key` off the main thread, 120 ms after
    /// the layout and camera come to rest at it.
    fn request_picture(&mut self, key: CacheKey, cx: &mut Context<Self>) {
        self.pending = Some(key);
        self.cache_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(120)).await;
            let Ok(Some(job)) = this.update(cx, |this, _| {
                if this.last_key != Some(key) {
                    this.pending = None;
                    return None;
                }
                let (width, height) = this.view_size();
                // A margin each side, within the largest picture.
                let mx = (width * CACHE_MARGIN).min(((CACHE_MAX / key.factor - width) / 2.).max(0.));
                let my = (height * CACHE_MARGIN).min(((CACHE_MAX / key.factor - height) / 2.).max(0.));
                let (w, h) = (width + 2. * mx, height + 2. * my);
                if w * key.factor > CACHE_MAX || h * key.factor > CACHE_MAX {
                    this.pending = None;
                    return None;
                }
                Some((this.graph.clone(), this.positions.clone(), this.camera, (width, height), (-mx, -my, w, h), this.colors.node))
            }) else {
                return;
            };
            let (graph, positions, camera, (width, height), (x, y, w, h), color) = job;
            let factor = key.factor;
            let image = cx
                .background_executor()
                .spawn(async move {
                    let mut segments = Vec::with_capacity(graph.edges.len());
                    let to_image = |i: usize| {
                        let (vx, vy) = camera.to_view(positions[i * 2], positions[i * 2 + 1], width, height);
                        ((vx - x) * factor, (vy - y) * factor)
                    };
                    let (iw, ih) = ((w * factor).ceil(), (h * factor).ceil());
                    for edge in &graph.edges {
                        let (a, b) = (to_image(edge.source as usize), to_image(edge.target as usize));
                        let outside = (a.0 < 0. && b.0 < 0.) || (a.1 < 0. && b.1 < 0.) || (a.0 > iw && b.0 > iw) || (a.1 > ih && b.1 > ih);
                        if !outside {
                            segments.push([a.0, a.1, b.0, b.1]);
                        }
                    }
                    let mut rgba = Rgba::from(color);
                    rgba.a = 1.;
                    // `--muted` at 0.3, as the canvas strokes edges.
                    super::raster::lines(&segments, iw as u32, ih as u32, 0.8 * factor, rgba, 0.3)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.pending == Some(key) {
                    this.pending = None;
                }
                let Some(normal) = image else { return };
                if this.last_key == Some(key) {
                    if let Some(old) = this.edge_cache.take() {
                        this.retired.push(old.normal);
                        this.retired.extend(old.dim);
                    }
                    this.edge_cache = Some(EdgeCache { key, camera, bounds: (x, y, w, h), normal, dim: None, dim_pending: false });
                    cx.notify();
                }
            });
        }));
    }

    /// A node's position on the view, for verification runs.
    pub fn node_on_view(&self, i: usize) -> Option<(f32, f32)> {
        (self.positions.len() == self.graph.nodes.len() * 2 && i < self.graph.nodes.len()).then(|| {
            let (x, y) = self.point(i);
            (x + f32::from(self.origin.x), y + f32::from(self.origin.y))
        })
    }

    /// A node's layout position, for verification runs.
    pub fn node_position(&self, i: usize) -> Option<(f32, f32)> {
        (self.positions.len() == self.graph.nodes.len() * 2 && i < self.graph.nodes.len())
            .then(|| (self.positions[i * 2], self.positions[i * 2 + 1]))
    }

    pub fn origin(&self) -> Point<Pixels> {
        self.origin
    }
}

/// Thin quads (two triangles each) gathered into one path. The vertices
/// are written directly, with the bounds kept as they go, rather than
/// through `Path::push_triangle`, which unions bounds per triangle: with
/// 26,000 edges on screen that was a fifth of the stage's paint.
struct Lines {
    vertices: Vec<PathVertex<Pixels>>,
    min: (f32, f32),
    max: (f32, f32),
}

impl Lines {
    fn with_capacity(lines: usize) -> Lines {
        Lines { vertices: Vec::with_capacity(lines * 6), min: (f32::INFINITY, f32::INFINITY), max: (f32::NEG_INFINITY, f32::NEG_INFINITY) }
    }

    /// A line from `a` to `b`, `width` px thick. Lines shorter than half a
    /// pixel are hidden under their nodes and skipped.
    fn push(&mut self, a: (f32, f32), b: (f32, f32), width: f32) -> bool {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = dx.hypot(dy);
        if length < 0.5 {
            return false;
        }
        let (nx, ny) = (-dy / length * width / 2., dx / length * width / 2.);
        let corners = [
            (a.0 + nx, a.1 + ny),
            (b.0 + nx, b.1 + ny),
            (b.0 - nx, b.1 - ny),
            (a.0 + nx, a.1 + ny),
            (b.0 - nx, b.1 - ny),
            (a.0 - nx, a.1 - ny),
        ];
        for (x, y) in corners {
            self.vertices.push(PathVertex {
                xy_position: point(px(x), px(y)),
                st_position: point(0., 1.),
                content_mask: ContentMask::default(),
            });
        }
        self.min = (self.min.0.min(a.0.min(b.0) - width), self.min.1.min(a.1.min(b.1) - width));
        self.max = (self.max.0.max(a.0.max(b.0) + width), self.max.1.max(a.1.max(b.1) + width));
        true
    }

    fn into_path(self) -> Option<Path<Pixels>> {
        if self.vertices.is_empty() {
            return None;
        }
        let mut path = Path::new(point(px(self.min.0), px(self.min.1)));
        path.bounds = Bounds::from_corners(point(px(self.min.0), px(self.min.1)), point(px(self.max.0), px(self.max.1)));
        path.vertices = self.vertices;
        Some(path)
    }
}

// Vim mode's `h` `j` `k` `l` pan and `f` hints a node (docs/keymaps.md →
// Lists and trees); `+` `=` `-` `0` stay the canvas's own keys in both modes.
actions!(graph_stage, [PanLeft, PanRight, PanUp, PanDown, NodeHints, ZoomIn, ZoomOut, Fit]);

/// At most this many nodes get hints: the most connected in view.
const MAX_NODE_HINTS: usize = 80;

impl GraphStage {
    /// `f`: labels on the most connected nodes in view.
    fn start_hints(&mut self, cx: &mut Context<Self>) {
        if !self.current_positions() {
            return;
        }
        let (w, h) = self.view_size();
        let shown: Vec<usize> = self
            .by_degree
            .iter()
            .map(|&i| i as usize)
            .filter(|&i| {
                let (x, y) = self.point(i);
                x >= 0. && y >= 0. && x <= w && y <= h
            })
            .take(MAX_NODE_HINTS)
            .collect();
        if shown.is_empty() {
            return;
        }
        let labels = crate::hints::hint_labels(shown.len());
        log::info!("graph vim: {} node hints", shown.len());
        self.hints = Some((labels.into_iter().zip(shown).collect(), String::new()));
        cx.notify();
    }

    /// A key while hints show: typing a label opens its node's note.
    fn hint_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> crate::vim_mode::EditorKey {
        let Some((items, typed)) = self.hints.as_mut() else { return crate::vim_mode::EditorKey::Off };
        let m = &keystroke.modifiers;
        if m.platform {
            return crate::vim_mode::EditorKey::Off;
        }
        let letter = keystroke.key.chars().next().filter(|c| keystroke.key.len() == 1 && c.is_ascii_alphabetic() && !m.control && !m.alt);
        match (keystroke.key.as_str(), letter) {
            ("backspace", _) => {
                typed.pop();
            }
            (_, Some(c)) => {
                typed.push(c.to_ascii_lowercase());
                let matching: Vec<usize> = items.iter().filter(|(l, _)| l.starts_with(typed.as_str())).map(|(_, n)| *n).collect();
                let exact = items.iter().find(|(l, _)| l == typed).map(|(_, n)| *n);
                match (matching.len(), exact) {
                    (0, _) => self.hints = None,
                    (1, Some(node)) => {
                        self.hints = None;
                        cx.emit(StageEvent::Open { node, background: false });
                    }
                    _ => {}
                }
            }
            _ => self.hints = None,
        }
        cx.notify();
        crate::vim_mode::EditorKey::Taken
    }

    /// The hints' labels, for verification runs.
    pub fn hints_for_test(&self) -> Option<Vec<String>> {
        self.hints.as_ref().map(|(items, _)| items.iter().map(|(l, _)| l.clone()).collect())
    }

    fn render_hints(&self, cx: &App) -> Option<AnyElement> {
        let (items, typed) = self.hints.as_ref()?;
        let c = ::ui::colors(cx);
        let n = typed.len();
        let labels = items.iter().filter(|(l, _)| l.starts_with(typed.as_str())).map(|(label, node)| {
            let (x, y) = self.point(*node);
            let tag = ::ui::floating_surface(c)
                .rounded(px(4.))
                .px(px(4.))
                .py(px(1.))
                .font_family(::ui::MONO)
                .text_size(px(11.))
                .line_height(px(14.))
                .flex()
                .child(div().text_color(c.muted_foreground).child(label[..n].to_uppercase()))
                .child(div().text_color(c.foreground).font_weight(FontWeight::SEMIBOLD).child(label[n..].to_uppercase()));
            div().absolute().left(px(x + 6.)).top(px(y - 18.)).child(::ui::floating(tag, px(4.)))
        });
        Some(div().absolute().top_0().left_0().size_full().overflow_hidden().children(labels).into_any_element())
    }
}

impl Render for GraphStage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("graph-stage")
            .key_context("GraphStage")
            .track_focus(&self.focus_handle)
            .size_full()
            // The view's way (+x right, +y down), smoothly: the content goes the other.
            .on_action(cx.listener(|this, _: &PanLeft, window, cx| app_core::key_scroll::scroll(this, point(px(-40.), px(0.)), window, cx)))
            .on_action(cx.listener(|this, _: &PanRight, window, cx| app_core::key_scroll::scroll(this, point(px(40.), px(0.)), window, cx)))
            .on_action(cx.listener(|this, _: &PanUp, window, cx| app_core::key_scroll::scroll(this, point(px(0.), px(-40.)), window, cx)))
            .on_action(cx.listener(|this, _: &PanDown, window, cx| app_core::key_scroll::scroll(this, point(px(0.), px(40.)), window, cx)))
            .on_action(cx.listener(|this, _: &NodeHints, _, cx| this.start_hints(cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom(1.25, None, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom(0.8, None, cx)))
            .on_action(cx.listener(|this, _: &Fit, _, cx| this.fit(true, cx)))
            .on_key_down(cx.listener(GraphStage::key))
            .relative()
            .child(StageElement { stage: cx.entity().downgrade() })
            .children(self.render_hints(cx))
    }
}

struct StageElement {
    stage: WeakEntity<GraphStage>,
}

impl IntoElement for StageElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for StageElement {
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
        let Some(stage) = self.stage.upgrade() else { return };
        stage.update(cx, |stage, cx| stage.paint(bounds, &hitbox, window, cx));
        window.on_mouse_event({
            let stage = stage.clone();
            let hitbox = hitbox.clone();
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && event.button == MouseButton::Left && hitbox.is_hovered(window) {
                    stage.update(cx, |stage, cx| stage.mouse_down(event, window, cx));
                    cx.stop_propagation();
                }
            }
        });
        window.on_mouse_event({
            let stage = stage.clone();
            let hitbox = hitbox.clone();
            move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && event.pressed_button == Some(MouseButton::Left) {
                    stage.update(cx, |stage, cx| stage.mouse_drag(event.position, cx));
                }
                if phase == DispatchPhase::Bubble && event.pressed_button.is_none() {
                    let position = hitbox.is_hovered(window).then_some(event.position);
                    stage.update(cx, |stage, cx| stage.mouse_move(position, cx));
                }
            }
        });
        window.on_mouse_event({
            let stage = stage.clone();
            move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    stage.update(cx, |stage, cx| stage.mouse_up(cx));
                }
            }
        });
        window.on_mouse_event({
            let stage = stage.clone();
            let hitbox = hitbox.clone();
            move |event: &ScrollWheelEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                    let delta = event.delta.pixel_delta(px(40.));
                    stage.update(cx, |stage, cx| {
                        let at = stage.local(event.position);
                        stage.zoom((f32::from(delta.y) * 0.0015).exp(), Some(at), cx);
                    });
                    cx.stop_propagation();
                }
            }
        });
        window.on_mouse_event({
            let stage = stage.clone();
            let hitbox = hitbox.clone();
            move |event: &PinchEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && (hitbox.is_hovered(window) || hitbox.bounds.contains(&event.position)) {
                    stage.update(cx, |stage, cx| {
                        let at = stage.local(event.position);
                        stage.zoom(1. + event.delta, Some(at), cx);
                    });
                    cx.stop_propagation();
                }
            }
        });
    }
}

impl app_core::key_scroll::KeyScrolled for GraphStage {
    fn key_scroll(&mut self) -> &mut app_core::key_scroll::KeyScroll {
        &mut self.key_scroll
    }

    fn scroll_view(&mut self, delta: Point<Pixels>, _: &mut Window, cx: &mut Context<Self>) -> Point<Pixels> {
        self.pan(-f32::from(delta.x), -f32::from(delta.y), cx);
        delta
    }
}
