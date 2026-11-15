//! A figure frame's shapes drawn with gpui (docs/learn-explainer-native.md,
//! the frame contract): the display list the figure engine gives, in the
//! figure's own coordinates, scaled to the room it has. Colours are the
//! palette's names or colours the engine computed (`#rrggbb[aa]`); styles
//! are resolved by the engine (defaults included), so this only draws.
//!
//! gpui paints solid paths, quads and text. What it can't (a gradient or a
//! hatch, the depth shadow, a clip, a picture) is rasterized into a sprite
//! (`sprite`) and painted in the list's order; everything else keeps the
//! GPU path.

use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::rc::Rc;

use super::palette::Palette;
use super::sprite::{self, Clip, Fill, Geometry, Item, Job, Slot, Source, Sprites, Stroke};
use super::svg_path::{self, Step};
use gpui_kit::*;
use serde_json::Value;

/// Where a drawing's sprites are kept and who is told when one is ready.
pub struct SpriteHost {
    pub cache: Rc<RefCell<Sprites>>,
    pub entity: WeakEntity<crate::learn::pane::LearnPane>,
    /// The explainer's folder in the vault: where a picture's path starts.
    pub folder: Option<PathBuf>,
    /// The page's 3D scenes (`scene`), and the figure's place among the page's programs.
    pub scenes: Rc<RefCell<super::scene::Scenes>>,
    pub place: usize,
}

/// Where and how big a frame is drawn.
pub struct Canvas<'a> {
    /// The drawing's top left, in the window.
    pub origin: Point<Pixels>,
    /// Window pixels per figure unit.
    pub scale: f32,
    /// The drawing's size, in figure units.
    pub size: (f32, f32),
    pub palette: &'a Palette,
    /// The fonts figure text is drawn in (and measured in, by the engine's host).
    pub fonts: &'a super::engine::Fonts,
    pub sprites: Option<&'a SpriteHost>,
    /// The frame the shapes belong to (their content is hashed once per frame).
    pub frame: Option<&'a Rc<Vec<Value>>>,
}

/// A 2D affine transform: (x, y) → (a·x + c·y + e, b·x + d·y + f).
#[derive(Clone, Copy, Debug)]
pub struct Affine {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl Affine {
    pub const IDENTITY: Affine = Affine { a: 1., b: 0., c: 0., d: 1., e: 0., f: 0. };

    fn then(self, o: Affine) -> Affine {
        // self applied after o: self ∘ o.
        Affine {
            a: self.a * o.a + self.c * o.b,
            b: self.b * o.a + self.d * o.b,
            c: self.a * o.c + self.c * o.d,
            d: self.b * o.c + self.d * o.d,
            e: self.a * o.e + self.c * o.f + self.e,
            f: self.b * o.e + self.d * o.f + self.f,
        }
    }

    pub fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }

    /// The transform's scale along a length (rotation kept out).
    pub fn length(&self) -> f32 {
        (self.a * self.d - self.b * self.c).abs().sqrt()
    }

    /// Turns or shears: a box doesn't stay a box, nor a circle a circle.
    pub fn rotates(&self) -> bool {
        self.b.abs() > 1e-4 || self.c.abs() > 1e-4 || (self.a - self.d).abs() > 1e-4 * self.a.abs().max(1.)
    }

    fn invert(&self) -> Option<Affine> {
        let det = self.a * self.d - self.b * self.c;
        if det.abs() < 1e-9 {
            return None;
        }
        let (a, b, c, d) = (self.d / det, -self.b / det, -self.c / det, self.a / det);
        Some(Affine { a, b, c, d, e: -(a * self.e + c * self.f), f: -(b * self.e + d * self.f) })
    }

    /// (x, y, k) when the transform only moves and scales evenly; `None` when it turns, shears or stretches.
    pub fn move_and_scale(&self) -> Option<(f32, f32, f32)> {
        (!self.rotates() && self.a > 0.).then_some((self.e, self.f, self.a))
    }

    /// As SVG's `matrix(a b c d e f)`, every length times `k`.
    fn row(&self, k: f32) -> [f32; 6] {
        [self.a * k, self.b * k, self.c * k, self.d * k, self.e * k, self.f * k]
    }
}

/// `a` applied after `b`.
pub fn compose(a: Affine, b: Affine) -> Affine {
    a.then(b)
}

static NULL: Value = Value::Null;

fn get<'v>(s: &'v Value, keys: &[&str]) -> Option<&'v Value> {
    keys.iter().find_map(|k| s.get(*k).filter(|v| !v.is_null()))
}

fn number(s: &Value, keys: &[&str]) -> Option<f32> {
    get(s, keys).and_then(|v| v.as_f64().map(|n| n as f32).or_else(|| v.as_str().and_then(|t| t.trim().parse().ok())))
}

fn text<'v>(s: &'v Value, keys: &[&str]) -> Option<&'v str> {
    get(s, keys).and_then(Value::as_str)
}

fn coord(v: &Value, key: &str) -> f32 {
    v.get(key).and_then(Value::as_f64).unwrap_or(0.) as f32
}

fn at(list: &Value, i: usize) -> f32 {
    list.get(i).and_then(Value::as_f64).unwrap_or(0.) as f32
}

/// A colour by palette name, or one the engine computed (`#rrggbb`, `#rrggbbaa`).
pub fn color_of(palette: &Palette, name: &str) -> Option<Hsla> {
    if let Some(found) = palette.color(name) {
        return found;
    }
    let [r, g, b, a] = super::palette::parse_hex(name)?;
    Some(Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a: a as f32 / 255. }.into())
}

fn bytes(color: Hsla) -> sprite::Rgba8 {
    let c = Rgba::from(color);
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    [byte(c.r), byte(c.g), byte(c.b), byte(c.a)]
}

/// A group's own transform: its `matrix` (version 3's frames carried
/// translate, scale and rotate apart, applied in that order).
pub fn group_transform(shape: &Value) -> Affine {
    if let Some(m) = shape.get("matrix").and_then(Value::as_array).filter(|m| m.len() == 6) {
        let n = |i: usize| m[i].as_f64().unwrap_or(0.) as f32;
        return Affine { a: n(0), b: n(1), c: n(2), d: n(3), e: n(4), f: n(5) };
    }
    let mut local = Affine::IDENTITY;
    if let Some(tr) = shape.get("transform").filter(|v| !v.is_null()) {
        if let Some([x, y]) = tr.get("translate").and_then(Value::as_array).map(|a| [a.first(), a.get(1)]) {
            local = local.then(Affine {
                e: x.and_then(Value::as_f64).unwrap_or(0.) as f32,
                f: y.and_then(Value::as_f64).unwrap_or(0.) as f32,
                ..Affine::IDENTITY
            });
        }
        if let Some(k) = tr.get("scale").and_then(Value::as_f64) {
            local = local.then(Affine { a: k as f32, d: k as f32, ..Affine::IDENTITY });
        }
        if let Some(deg) = tr.get("rotate").and_then(Value::as_f64) {
            let (sin, cos) = (deg as f32).to_radians().sin_cos();
            local = local.then(Affine { a: cos, b: sin, c: -sin, d: cos, e: 0., f: 0. });
        }
    }
    local
}

/// A quarter circle as a cubic's control distance.
const KAPPA: f32 = 0.552_284_8;

fn ellipse_steps(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<Step> {
    let k = KAPPA;
    vec![
        Step::Move(cx + rx, cy),
        Step::Cubic { c1x: cx + rx, c1y: cy + k * ry, c2x: cx + k * rx, c2y: cy + ry, x: cx, y: cy + ry },
        Step::Cubic { c1x: cx - k * rx, c1y: cy + ry, c2x: cx - rx, c2y: cy + k * ry, x: cx - rx, y: cy },
        Step::Cubic { c1x: cx - rx, c1y: cy - k * ry, c2x: cx - k * rx, c2y: cy - ry, x: cx, y: cy - ry },
        Step::Cubic { c1x: cx + k * rx, c1y: cy - ry, c2x: cx + rx, c2y: cy - k * ry, x: cx + rx, y: cy },
        Step::Close,
    ]
}

fn rect_steps(x: f32, y: f32, w: f32, h: f32, rx: f32) -> Vec<Step> {
    let (k, rx) = (KAPPA, rx.min(w / 2.).min(h / 2.).max(0.));
    if rx <= 0. {
        return vec![Step::Move(x, y), Step::Line(x + w, y), Step::Line(x + w, y + h), Step::Line(x, y + h), Step::Close];
    }
    vec![
        Step::Move(x + rx, y),
        Step::Line(x + w - rx, y),
        Step::Cubic { c1x: x + w - rx + k * rx, c1y: y, c2x: x + w, c2y: y + rx - k * rx, x: x + w, y: y + rx },
        Step::Line(x + w, y + h - rx),
        Step::Cubic { c1x: x + w, c1y: y + h - rx + k * rx, c2x: x + w - rx + k * rx, c2y: y + h, x: x + w - rx, y: y + h },
        Step::Line(x + rx, y + h),
        Step::Cubic { c1x: x + rx - k * rx, c1y: y + h, c2x: x, c2y: y + h - rx + k * rx, x, y: y + h - rx },
        Step::Line(x, y + rx),
        Step::Cubic { c1x: x, c1y: y + rx - k * rx, c2x: x + rx - k * rx, c2y: y, x: x + rx, y },
        Step::Close,
    ]
}

fn rect_of(shape: &Value) -> (f32, f32, f32, f32) {
    (coord(shape, "x"), coord(shape, "y"), coord(shape, "w").max(coord(shape, "width")), coord(shape, "h").max(coord(shape, "height")))
}

fn points_of(shape: &Value) -> Vec<(f32, f32)> {
    shape
        .get("points")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| Some((p.get(0)?.as_f64()? as f32, p.get(1)?.as_f64()? as f32)))
        .collect()
}

/// A shape's outline in its own coordinates, and whether it can be filled.
fn outline_of(kind: &str, shape: &Value, s: &Value) -> Option<(Vec<Step>, bool)> {
    Some(match kind {
        "line" => (vec![Step::Move(coord(shape, "x1"), coord(shape, "y1")), Step::Line(coord(shape, "x2"), coord(shape, "y2"))], false),
        "polyline" | "polygon" => {
            let points = points_of(shape);
            let first = points.first()?;
            let mut steps = vec![Step::Move(first.0, first.1)];
            steps.extend(points[1..].iter().map(|p| Step::Line(p.0, p.1)));
            if kind == "polygon" {
                steps.push(Step::Close);
            }
            (steps, true)
        }
        "path" => (svg_path::parse(shape.get("d").and_then(Value::as_str).unwrap_or("")), true),
        "rect" => {
            let (x, y, w, h) = rect_of(shape);
            let rx = number(s, &["rx"]).or_else(|| shape.get("rx").and_then(Value::as_f64).map(|n| n as f32)).unwrap_or(0.);
            (rect_steps(x, y, w, h, rx), true)
        }
        "circle" => (ellipse_steps(coord(shape, "cx"), coord(shape, "cy"), coord(shape, "r"), coord(shape, "r")), true),
        "ellipse" => (
            ellipse_steps(coord(shape, "cx"), coord(shape, "cy"), number(s, &["rx"]).unwrap_or(coord(shape, "rx")), coord(shape, "ry")),
            true,
        ),
        _ => return None,
    })
}

/// A clip's outline (`{ rect }`, `{ circle }` or `{ path }`), in its group's coordinates.
fn clip_steps(clip: &Value) -> Option<Vec<Step>> {
    if let Some(r) = clip.get("rect").filter(|v| v.is_array()) {
        return Some(rect_steps(at(r, 0), at(r, 1), at(r, 2), at(r, 3), at(r, 4)));
    }
    if let Some(c) = clip.get("circle").filter(|v| v.is_array()) {
        return Some(ellipse_steps(at(c, 0), at(c, 1), at(c, 2), at(c, 2)));
    }
    clip.get("path").and_then(Value::as_str).map(svg_path::parse)
}

fn step_points(steps: &[Step]) -> impl Iterator<Item = (f32, f32)> + '_ {
    steps.iter().flat_map(|step| {
        let (a, b, c) = match *step {
            Step::Move(x, y) | Step::Line(x, y) => (Some((x, y)), None, None),
            Step::Quad { cx, cy, x, y } => (Some((cx, cy)), Some((x, y)), None),
            Step::Cubic { c1x, c1y, c2x, c2y, x, y } => (Some((c1x, c1y)), Some((c2x, c2y)), Some((x, y))),
            Step::Close => (None, None, None),
        };
        [a, b, c].into_iter().flatten()
    })
}

/// (left, top, right, bottom) around the points, once through `t`.
fn bounds_of(points: impl Iterator<Item = (f32, f32)>, t: &Affine) -> Option<(f32, f32, f32, f32)> {
    let mut out: Option<(f32, f32, f32, f32)> = None;
    for (x, y) in points {
        let (x, y) = t.apply(x, y);
        out = Some(match out {
            Some((l, tp, r, b)) => (l.min(x), tp.min(y), r.max(x), b.max(y)),
            None => (x, y, x, y),
        });
    }
    out
}

/// A shape's box in the drawing's coordinates, through `t`: its outline's
/// (a curve's control points included), a picture's or a scene's. `None`
/// for text and for a shape with no extent.
pub fn shape_bounds(shape: &Value, t: &Affine) -> Option<(f32, f32, f32, f32)> {
    let kind = shape.get("k").and_then(Value::as_str)?;
    let s = shape.get("s").unwrap_or(&NULL);
    match kind {
        "image" | "scene3d" => {
            let (x, y, w, h) = rect_of(shape);
            bounds_of([(x, y), (x + w, y), (x + w, y + h), (x, y + h)].into_iter(), t)
        }
        _ => {
            let (steps, _) = outline_of(kind, shape, s)?;
            bounds_of(step_points(&steps), t)
        }
    }
}

/// A clip's box in the drawing's coordinates, through its group's transform.
pub fn clip_bounds(clip: &Value, t: &Affine) -> Option<(f32, f32, f32, f32)> {
    bounds_of(step_points(&clip_steps(clip)?), t)
}

/// A dash pattern as numbers (`"6 4"`, `[6, 4]`, `6`).
fn dash_of(s: &Value) -> Option<Vec<f32>> {
    let values: Vec<f32> = match get(s, &["dash", "stroke-dasharray", "strokeDasharray"])? {
        Value::String(text) => text.split([' ', ',']).filter_map(|n| n.trim().parse().ok()).collect(),
        Value::Array(items) => items.iter().filter_map(Value::as_f64).map(|n| n as f32).collect(),
        Value::Number(n) => vec![n.as_f64().unwrap_or(0.) as f32],
        _ => return None,
    };
    (!values.is_empty() && values.iter().any(|v| *v > 0.)).then_some(values)
}

/// An outline cut into its dashes, the pattern starting `offset` along it
/// (SVG's `stroke-dashoffset`, which gpui's own dashes don't have): each
/// dash a move and its lines, curves taken as short lines.
fn dashed(steps: &[Step], pattern: &[f32], offset: f32) -> Vec<Step> {
    let pattern: Vec<f32> = if pattern.len() % 2 == 1 { pattern.iter().chain(pattern.iter()).copied().collect() } else { pattern.to_vec() };
    let total: f32 = pattern.iter().sum();
    if !(total > 0.) {
        return steps.to_vec();
    }
    // Each subpath as a polyline.
    let mut lines: Vec<Vec<(f32, f32)>> = Vec::new();
    let (mut pen, mut start) = ((0f32, 0f32), (0f32, 0f32));
    for step in steps {
        match *step {
            Step::Move(x, y) => {
                lines.push(vec![(x, y)]);
                (pen, start) = ((x, y), (x, y));
            }
            Step::Line(x, y) => {
                lines.last_mut().map(|l| l.push((x, y)));
                pen = (x, y);
            }
            Step::Quad { cx, cy, x, y } => {
                for i in 1..=16 {
                    let u = i as f32 / 16.;
                    let v = 1. - u;
                    lines
                        .last_mut()
                        .map(|l| l.push((v * v * pen.0 + 2. * v * u * cx + u * u * x, v * v * pen.1 + 2. * v * u * cy + u * u * y)));
                }
                pen = (x, y);
            }
            Step::Cubic { c1x, c1y, c2x, c2y, x, y } => {
                for i in 1..=20 {
                    let u = i as f32 / 20.;
                    let v = 1. - u;
                    let p = |a: f32, b: f32, c: f32, d: f32| v * v * v * a + 3. * v * v * u * b + 3. * v * u * u * c + u * u * u * d;
                    lines.last_mut().map(|l| l.push((p(pen.0, c1x, c2x, x), p(pen.1, c1y, c2y, y))));
                }
                pen = (x, y);
            }
            Step::Close => {
                lines.last_mut().map(|l| l.push(start));
                pen = start;
            }
        }
    }
    let mut out = Vec::new();
    for line in lines {
        // Where in the pattern the subpath starts.
        let mut phase = offset.rem_euclid(total);
        let mut index = 0;
        while phase >= pattern[index] {
            phase -= pattern[index];
            index = (index + 1) % pattern.len();
        }
        let mut left = pattern[index] - phase;
        let mut drawing = false;
        for pair in line.windows(2) {
            let (p, q) = (pair[0], pair[1]);
            let length = ((q.0 - p.0).powi(2) + (q.1 - p.1).powi(2)).sqrt();
            let mut done = 0.;
            while done < length {
                let take = left.min(length - done);
                let on = index % 2 == 0;
                let from = (p.0 + (q.0 - p.0) * done / length, p.1 + (q.1 - p.1) * done / length);
                done += take;
                let to = (p.0 + (q.0 - p.0) * done / length, p.1 + (q.1 - p.1) * done / length);
                if on && take > 0. {
                    if !drawing {
                        out.push(Step::Move(from.0, from.1));
                        drawing = true;
                    }
                    out.push(Step::Line(to.0, to.1));
                }
                left -= take;
                if left <= 1e-6 {
                    index = (index + 1) % pattern.len();
                    left = pattern[index];
                    drawing = false;
                }
            }
        }
    }
    out
}

struct Painter<'a, 'w> {
    canvas: &'a Canvas<'a>,
    window: &'w mut Window,
    /// The display's pixels per window pixel.
    device: f32,
    /// The palette's colours as one number (a sprite's key).
    palette_key: u64,
}

/// A clip in effect: its shape and the transform it's given in.
#[derive(Clone, Copy)]
struct ClipRef<'v> {
    clip: &'v Value,
    t: Affine,
}

/// Draws `shapes` (a frame's display list).
pub fn paint(shapes: &[Value], canvas: &Canvas, window: &mut Window, cx: &mut App) {
    let palette_key = {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        let p = canvas.palette;
        for c in [p.ink, p.muted, p.faint, p.edge, p.line, p.bg, p.card, p.raised] {
            (c.h.to_bits(), c.s.to_bits(), c.l.to_bits(), c.a.to_bits()).hash(&mut hasher);
        }
        hasher.finish()
    };
    let device = window.scale_factor();
    let mut painter = Painter { canvas, window, device, palette_key };
    for shape in shapes {
        painter.shape(shape, Affine::IDENTITY, 1., cx);
    }
}

/// Whether gpui can't paint the shape: a picture, a gradient or a hatch, the depth shadow.
fn needs_sprite(kind: &str, s: &Value) -> bool {
    kind == "image"
        || s.get("fill").is_some_and(Value::is_object)
        || s.get("stroke").is_some_and(Value::is_object)
        || s.get("shadow").and_then(Value::as_bool) == Some(true)
}

impl<'a> Painter<'a, '_> {
    fn screen(&self, t: &Affine, x: f32, y: f32) -> Point<Pixels> {
        let (x, y) = t.apply(x, y);
        point(self.canvas.origin.x + px(x * self.canvas.scale), self.canvas.origin.y + px(y * self.canvas.scale))
    }

    fn paint_style(&self, s: &Value, key: &[&str], alpha_keys: &[&str], opacity: f32) -> Option<Hsla> {
        let name = text(s, key)?;
        let base = color_of(self.canvas.palette, name)?;
        let a = number(s, alpha_keys).unwrap_or(1.) * number(s, &["opacity"]).unwrap_or(1.) * opacity;
        // `opacity` scales the colour's own alpha, so it's applied once.
        Some(base.opacity(a))
    }

    fn fill(&self, s: &Value, opacity: f32) -> Option<Hsla> {
        self.paint_style(s, &["fill"], &["fillOpacity", "fill-opacity"], opacity)
    }

    fn stroke(&self, s: &Value, opacity: f32) -> Option<(Hsla, f32)> {
        let color = self.paint_style(s, &["stroke"], &["strokeOpacity", "stroke-opacity"], opacity)?;
        let width = number(s, &["width", "stroke-width", "strokeWidth"]).unwrap_or(1.);
        (width > 0.).then_some((color, width))
    }

    fn dash(&self, s: &Value, t: &Affine) -> Option<Vec<Pixels>> {
        let k = self.canvas.scale * t.length();
        dash_of(s).map(|values| values.iter().map(|v| px(v * k)).collect())
    }

    /// Strokes and fills the outline the steps make.
    fn outline(&mut self, steps: &[Step], s: &Value, t: &Affine, opacity: f32, filled: bool) {
        let build = |mut builder: PathBuilder, steps: &[Step], painter: &Self| {
            for step in steps {
                match *step {
                    Step::Move(x, y) => builder.move_to(painter.screen(t, x, y)),
                    Step::Line(x, y) => builder.line_to(painter.screen(t, x, y)),
                    Step::Quad { cx, cy, x, y } => builder.curve_to(painter.screen(t, x, y), painter.screen(t, cx, cy)),
                    Step::Cubic { c1x, c1y, c2x, c2y, x, y } => {
                        builder.cubic_bezier_to(painter.screen(t, x, y), painter.screen(t, c1x, c1y), painter.screen(t, c2x, c2y))
                    }
                    Step::Close => builder.close(),
                }
            }
            builder.build().ok()
        };
        if filled
            && let Some(fill) = self.fill(s, opacity)
            && let Some(path) = build(PathBuilder::fill(), steps, self)
        {
            self.window.paint_path(path, fill);
        }
        if let Some((color, width)) = self.stroke(s, opacity) {
            let mut builder = PathBuilder::stroke(px(width * self.canvas.scale * t.length()));
            // A dash offset: the dashes cut here, in the figure's units (gpui's dashes start at the path's start).
            let offset = number(s, &["dashoffset", "stroke-dashoffset"]).unwrap_or(0.);
            let cut = if offset != 0. { dash_of(s).map(|pattern| dashed(steps, &pattern, offset)) } else { None };
            if cut.is_none()
                && let Some(dash) = self.dash(s, t)
            {
                builder = builder.dash_array(&dash);
            }
            if let Some(path) = build(builder, cut.as_deref().unwrap_or(steps), self) {
                self.window.paint_path(path, color);
            }
        }
    }

    fn shape(&mut self, shape: &Value, t: Affine, opacity: f32, cx: &mut App) {
        let kind = shape.get("k").and_then(Value::as_str).unwrap_or("");
        if kind == "group" {
            let inner = t.then(group_transform(shape));
            let mut alpha = opacity * shape.get("opacity").and_then(Value::as_f64).map_or(1., |o| o as f32);
            // A label that belongs to a 3D scene (`probe`): faded or hidden where the scene's geometry is in front of its point.
            if shape.get("probe").is_some_and(Value::is_object)
                && let (Some(host), Some(frame)) = (self.canvas.sprites, self.canvas.frame)
            {
                alpha *= host.scenes.borrow().label_opacity(host.place, frame, shape);
                if alpha <= 0.004 {
                    return;
                }
            }
            let children = shape.get("children").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
            match shape.get("clip").filter(|c| c.is_object()) {
                // Clipped: its shapes go through a sprite, its text through a mask.
                Some(clip) => {
                    let (mut clips, mut run) = (vec![ClipRef { clip, t: inner }], Vec::new());
                    self.clipped(children, inner, alpha, &mut clips, &mut run, cx);
                    self.flush(&mut run, &clips, cx);
                }
                None => {
                    for child in children {
                        self.shape(child, inner, alpha, cx);
                    }
                }
            }
            return;
        }
        let s = shape.get("s").unwrap_or(&NULL);
        if needs_sprite(kind, s) {
            self.sprite(&[(shape, t, opacity)], &[], cx);
            return;
        }
        self.leaf(kind, shape, s, &t, opacity, cx);
    }

    /// A shape gpui paints.
    fn leaf(&mut self, kind: &str, shape: &Value, s: &Value, t: &Affine, opacity: f32, cx: &mut App) {
        match kind {
            "line" | "polyline" | "polygon" | "path" => {
                if let Some((steps, filled)) = outline_of(kind, shape, s) {
                    self.outline(&steps, s, t, opacity, filled);
                }
            }
            "rect" => self.rect(shape, s, t, opacity),
            "circle" | "ellipse" => {
                let (cx_, cy_) = (coord(shape, "cx"), coord(shape, "cy"));
                if kind == "circle" && !t.rotates() && self.dash(s, t).is_none() {
                    let k = self.canvas.scale * t.length();
                    let center = self.screen(t, cx_, cy_);
                    let r = coord(shape, "r") * k;
                    let bounds = Bounds::new(point(center.x - px(r), center.y - px(r)), size(px(2. * r), px(2. * r)));
                    let (border, width) = self.stroke(s, opacity).map_or((transparent_black(), 0.), |(c, w)| (c, w * k));
                    let background = self.fill(s, opacity).unwrap_or(transparent_black());
                    // The stroke straddles the outline, as SVG's does.
                    let outer = Bounds::new(
                        point(bounds.origin.x - px(width / 2.), bounds.origin.y - px(width / 2.)),
                        size(bounds.size.width + px(width), bounds.size.height + px(width)),
                    );
                    self.window.paint_quad(quad(outer, px(r + width / 2.), background, px(width), border, BorderStyle::Solid));
                } else if let Some((steps, _)) = outline_of(kind, shape, s) {
                    // An ellipse as four cubic quarters.
                    self.outline(&steps, s, t, opacity, true);
                }
            }
            "text" => self.text(shape, s, t, opacity, cx),
            "math" => self.math(shape, s, t, opacity),
            "label" => self.label(shape, t, opacity, cx),
            "scene3d" => self.scene(shape, t, opacity),
            _ => {}
        }
    }

    /// A 3D scene: its picture (`scene`, made before the frame is painted), in its place.
    fn scene(&mut self, shape: &Value, t: &Affine, opacity: f32) {
        let (Some(host), Some(frame)) = (self.canvas.sprites, self.canvas.frame) else { return };
        let Some(image) = host.scenes.borrow().image(host.place, frame, shape) else { return };
        let rect = super::scene::rect_of(shape, t, opacity, self.canvas.scale * self.device);
        let at = |v: i32| px(v as f32 / self.device);
        let bounds = Bounds::new(
            point(self.canvas.origin.x + at(rect.x), self.canvas.origin.y + at(rect.y)),
            size(at(rect.w as i32), at(rect.h as i32)),
        );
        let _ = self.window.paint_image(bounds, bounds, Corners::default(), image, 0, false);
    }

    fn rect(&mut self, shape: &Value, s: &Value, t: &Affine, opacity: f32) {
        let (x, y, w, h) = rect_of(shape);
        let rx =
            number(s, &["rx"]).or_else(|| shape.get("rx").and_then(Value::as_f64).map(|n| n as f32)).unwrap_or(0.).min(w / 2.).min(h / 2.);
        if !t.rotates() && self.dash(s, t).is_none() {
            let k = self.canvas.scale * t.length();
            let origin = self.screen(t, x, y);
            let (border, width) = self.stroke(s, opacity).map_or((transparent_black(), 0.), |(c, w)| (c, w * k));
            let background = self.fill(s, opacity).unwrap_or(transparent_black());
            let outer =
                Bounds::new(point(origin.x - px(width / 2.), origin.y - px(width / 2.)), size(px(w * k + width), px(h * k + width)));
            self.window.paint_quad(quad(outer, px(rx * k + width / 2.), background, px(width), border, BorderStyle::Solid));
            return;
        }
        // Dashed, turned or sheared: an outline, its corners as quarter curves.
        self.outline(&rect_steps(x, y, w, h, rx), s, t, opacity, true);
    }

    fn text(&mut self, shape: &Value, s: &Value, t: &Affine, opacity: f32, cx: &mut App) {
        let k = self.canvas.scale * t.length();
        let base_size = number(s, &["size", "font-size", "fontSize"]).unwrap_or(14.);
        let family = text(s, &["font", "font-family", "fontFamily"]).unwrap_or("mono");
        let base_weight = super::engine::css_weight(get(s, &["weight", "font-weight", "fontWeight"]));
        let base_italic = text(s, &["style", "font-style", "fontStyle"]) == Some("italic");
        let base_color = self.fill(s, opacity).unwrap_or(self.canvas.palette.ink.opacity(opacity));
        let spans: Vec<(&str, &Value)> = match shape.get("spans").and_then(Value::as_array) {
            Some(spans) => spans.iter().map(|span| (span.get("t").and_then(Value::as_str).unwrap_or(""), span)).collect(),
            None => vec![(shape.get("text").and_then(Value::as_str).unwrap_or(""), &NULL)],
        };
        let mut content = String::new();
        let mut runs = Vec::new();
        let mut size_px = base_size;
        for (i, (part, span)) in spans.iter().enumerate() {
            if part.is_empty() {
                continue;
            }
            let span_color =
                text(span, &["fill"]).and_then(|n| color_of(self.canvas.palette, n)).map(|c| c.opacity(opacity)).unwrap_or(base_color);
            let w = get(span, &["weight", "font-weight"]).map_or(base_weight, |v| super::engine::css_weight(Some(v)));
            let italic = text(span, &["style", "font-style"]).map_or(base_italic, |st| st == "italic");
            if i == 0 {
                size_px = number(span, &["size", "font-size"]).unwrap_or(base_size);
            }
            for (piece, enclosed) in super::engine::enclosed_runs(part) {
                let font = if enclosed { super::engine::enclosed_font(w) } else { self.canvas.fonts.font(family, w, italic) };
                runs.push(TextRun {
                    len: piece.len(),
                    font,
                    color: span_color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                });
            }
            content.push_str(part);
        }
        if content.is_empty() {
            return;
        }
        let size = px(size_px * k);
        let anchor = text(s, &["anchor", "text-anchor", "textAnchor"]).unwrap_or("start");
        let baseline = self.screen(t, coord(shape, "x"), coord(shape, "y"));
        let start = |width: Pixels| match anchor {
            "middle" => baseline.x - width / 2.,
            "end" => baseline.x - width,
            _ => baseline.x,
        };
        let spacing = number(s, &["spacing", "letter-spacing", "letterSpacing"]).unwrap_or(0.);
        if spacing != 0. {
            // SVG's letter-spacing: each character shaped alone, the space added after each.
            let mut letters = Vec::new();
            let mut at = 0;
            for run in &runs {
                for ch in content[at..at + run.len].chars() {
                    let one = TextRun { len: ch.len_utf8(), ..run.clone() };
                    letters.push(self.window.text_system().shape_line(ch.to_string().into(), size, &[one], None));
                }
                at += run.len;
            }
            let gap = px(spacing * k);
            let width = letters.iter().fold(px(0.), |w, l| w + l.width + gap);
            let mut x = start(width);
            for letter in letters {
                let _ = letter.paint(
                    point(x, baseline.y - letter.ascent),
                    letter.ascent + letter.descent,
                    TextAlign::Left,
                    None,
                    self.window,
                    cx,
                );
                x += letter.width + gap;
            }
            return;
        }
        let line = self.window.text_system().shape_line(content.into(), size, &runs, None);
        let _ = line.paint(
            point(start(line.width), baseline.y - line.ascent),
            line.ascent + line.descent,
            TextAlign::Left,
            None,
            self.window,
            cx,
        );
    }

    fn math(&mut self, shape: &Value, s: &Value, t: &Affine, opacity: f32) {
        let k = self.canvas.scale * t.length();
        let tex = Palette::tex(shape.get("tex").and_then(Value::as_str).unwrap_or(""));
        let size = number(s, &["size", "font-size", "fontSize"]).unwrap_or(16.);
        let color = self.fill(s, opacity).unwrap_or(self.canvas.palette.ink.opacity(opacity));
        let layout = crate::editor::math::with_shared(|cache| cache.layout(&tex, false, px(size * k * MATH_SCALE), color, self.window));
        let at = self.screen(t, coord(shape, "x"), coord(shape, "y"));
        let x = match text(s, &["anchor", "text-anchor"]).unwrap_or("start") {
            "middle" => at.x - layout.width / 2.,
            "end" => at.x - layout.width,
            _ => at.x,
        };
        crate::editor::math::paint(&layout, point(x, at.y), self.window);
    }

    /// A rich label (`label`): laid out as the engine measured it, its box set on its point by its anchor.
    fn label(&mut self, shape: &Value, t: &Affine, opacity: f32, cx: &mut App) {
        let k = self.canvas.scale * t.length();
        let html = shape.get("html").and_then(Value::as_str).unwrap_or("");
        let size = number(shape, &["size"]).unwrap_or(14.);
        let width = number(shape, &["width"]);
        let laid = super::label::laid(html, width, size, self.canvas.fonts, cx.text_system());
        let anchor = shape.get("anchor").unwrap_or(&NULL);
        let (ax, ay) = (at(anchor, 0), at(anchor, 1));
        let point_at = self.screen(t, coord(shape, "x"), coord(shape, "y"));
        let origin = point(point_at.x - px(ax * laid.width * k), point_at.y - px(ay * laid.height * k));
        let color = text(shape, &["fill"]).and_then(|n| color_of(self.canvas.palette, n)).unwrap_or(self.canvas.palette.ink);
        super::label::paint(&laid, origin, k, ax, color.opacity(opacity), opacity, self.canvas.palette, self.canvas.fonts, self.window, cx);
    }

    // ---------- sprites ----------

    /// The children of a clipped group: runs of shapes go into sprites (in
    /// order, between the text), text is painted within the clips' box.
    fn clipped<'v>(
        &mut self,
        children: &'v [Value],
        t: Affine,
        opacity: f32,
        clips: &mut Vec<ClipRef<'v>>,
        run: &mut Vec<(&'v Value, Affine, f32)>,
        cx: &mut App,
    ) {
        for child in children {
            let kind = child.get("k").and_then(Value::as_str).unwrap_or("");
            match kind {
                "group" => {
                    let inner = t.then(group_transform(child));
                    let alpha = opacity * child.get("opacity").and_then(Value::as_f64).map_or(1., |o| o as f32);
                    let inside = child.get("children").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
                    match child.get("clip").filter(|c| c.is_object()) {
                        Some(clip) => {
                            self.flush(run, clips, cx);
                            clips.push(ClipRef { clip, t: inner });
                            self.clipped(inside, inner, alpha, clips, run, cx);
                            self.flush(run, clips, cx);
                            clips.pop();
                        }
                        None => self.clipped(inside, inner, alpha, clips, run, cx),
                    }
                }
                "text" | "math" | "label" | "scene3d" => {
                    self.flush(run, clips, cx);
                    let Some(mask) = self.clip_box(clips) else { continue };
                    let s = child.get("s").unwrap_or(&NULL);
                    // Within what's already masked (the drawing, the page's view).
                    let bounds = mask.intersect(&self.window.content_mask().bounds);
                    let (canvas, device, palette_key) = (self.canvas, self.device, self.palette_key);
                    self.window.with_content_mask(Some(ContentMask { bounds }), |window| {
                        Painter { canvas, window, device, palette_key }.leaf(kind, child, s, &t, opacity, cx)
                    });
                }
                _ => run.push((child, t, opacity)),
            }
        }
    }

    /// The box around every clip in effect, in the window.
    fn clip_box(&self, clips: &[ClipRef]) -> Option<Bounds<Pixels>> {
        let mut out: Option<Bounds<Pixels>> = None;
        for clip in clips {
            let steps = clip_steps(clip.clip)?;
            let (l, t, r, b) = bounds_of(step_points(&steps), &clip.t)?;
            let k = self.canvas.scale;
            let bounds = Bounds::new(
                point(self.canvas.origin.x + px(l * k), self.canvas.origin.y + px(t * k)),
                size(px((r - l) * k), px((b - t) * k)),
            );
            out = Some(out.map_or(bounds, |o| o.intersect(&bounds)));
        }
        out
    }

    fn flush<'v>(&mut self, run: &mut Vec<(&'v Value, Affine, f32)>, clips: &[ClipRef<'v>], cx: &mut App) {
        if !run.is_empty() {
            self.sprite(run, clips, cx);
            run.clear();
        }
    }

    /// A style's fill or stroke paint as the rasterizer takes it.
    fn raster_paint(&self, s: &Value, key: &str, alpha_keys: &[&str]) -> Option<Fill> {
        let own = number(s, alpha_keys).unwrap_or(1.) * number(s, &["opacity"]).unwrap_or(1.);
        let tint = |c: sprite::Rgba8| [c[0], c[1], c[2], (c[3] as f32 * own.clamp(0., 1.)).round() as u8];
        let hex = |v: Option<&Value>| v.and_then(Value::as_str).and_then(super::palette::parse_hex).map(tint);
        match s.get(key)? {
            Value::String(name) => color_of(self.canvas.palette, name).map(|c| Fill::Solid(tint(bytes(c)))),
            Value::Object(_) => {
                let p = s.get(key)?;
                let n = |k: &str| coord(p, k);
                let stops = || {
                    p.get("stops")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|stop| Some((stop.get(0)?.as_f64()? as f32, hex(stop.get(1))?)))
                        .collect::<Vec<_>>()
                };
                let boxed = p.get("units").and_then(Value::as_str) != Some("user");
                match p.get("k").and_then(Value::as_str)? {
                    "linear" => Some(Fill::Linear { from: (n("x1"), n("y1")), to: (n("x2"), n("y2")), boxed, stops: stops() }),
                    "radial" => Some(Fill::Radial { centre: (n("cx"), n("cy")), radius: n("r"), boxed, stops: stops() }),
                    "hatch" => {
                        Some(Fill::Hatch { angle: n("angle"), gap: n("gap"), color: hex(p.get("stroke"))?, width: n("width").max(0.1) })
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// A shape as the rasterizer draws it, and how far past its outline it reaches (in its own units).
    fn item(&self, shape: &Value, t: &Affine, opacity: f32, k: f32) -> Option<(Item, f32)> {
        let kind = shape.get("k").and_then(Value::as_str).unwrap_or("");
        let s = shape.get("s").unwrap_or(&NULL);
        let ts = t.row(k);
        if kind == "image" {
            let (x, y, w, h) = rect_of(shape);
            let source = match (shape.get("pixels").filter(|p| p.is_object()), shape.get("src").and_then(Value::as_str)) {
                (Some(pixels), _) => Source::Pixels {
                    width: pixels.get("width")?.as_u64()? as u32,
                    height: pixels.get("height")?.as_u64()? as u32,
                    base64: pixels.get("rgba")?.as_str()?.to_owned(),
                },
                (None, Some(src)) if src.starts_with("data:") => Source::DataUrl(src.to_owned()),
                (None, Some(src)) => {
                    let path = src.split(['?', '#']).next().unwrap_or("");
                    Source::File(if path.starts_with('/') { PathBuf::from(path) } else { self.canvas.sprites?.folder.as_ref()?.join(path) })
                }
                _ => return None,
            };
            let smooth = shape.get("smooth").and_then(Value::as_bool).unwrap_or(true);
            return Some((
                Item {
                    geometry: Geometry::Image { x, y, w, h, source, smooth },
                    ts,
                    fill: None,
                    stroke: None,
                    opacity: opacity * number(s, &["opacity"]).unwrap_or(1.),
                    shadow: false,
                },
                0.,
            ));
        }
        let (steps, filled) = outline_of(kind, shape, s)?;
        let fill = if filled { self.raster_paint(s, "fill", &["fillOpacity", "fill-opacity"]) } else { None };
        let width = number(s, &["width", "stroke-width", "strokeWidth"]).unwrap_or(1.);
        let stroke = self.raster_paint(s, "stroke", &["strokeOpacity", "stroke-opacity"]).filter(|_| width > 0.).map(|paint| Stroke {
            paint,
            width,
            dash: dash_of(s).unwrap_or_default(),
            offset: number(s, &["dashoffset", "stroke-dashoffset"]).unwrap_or(0.),
            round_cap: text(s, &["linecap", "stroke-linecap"]) == Some("round"),
            square_cap: text(s, &["linecap", "stroke-linecap"]) == Some("square"),
            round_join: text(s, &["linejoin", "stroke-linejoin"]) == Some("round"),
        });
        let shadow = s.get("shadow").and_then(Value::as_bool) == Some(true);
        let reach = if stroke.is_some() { width } else { 0. } + if shadow { sprite::SHADOW_REACH / t.length().max(1e-3) } else { 0. };
        Some((Item { geometry: Geometry::Path(steps), ts, fill, stroke, opacity, shadow }, reach))
    }

    /// Paints `shapes` (inside `clips`) from their sprite: taken from the page's
    /// sprites by content, made now if small, else off the UI thread and painted when ready.
    fn sprite(&mut self, shapes: &[(&Value, Affine, f32)], clips: &[ClipRef], cx: &mut App) {
        let Some(host) = self.canvas.sprites else { return };
        // The display's pixels per figure unit.
        let k = self.canvas.scale * self.device;
        let key = {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            (k.to_bits(), self.palette_key).hash(&mut hasher);
            let mut cache = host.cache.borrow_mut();
            for (shape, t, opacity) in shapes {
                match self.canvas.frame {
                    Some(frame) => cache.content(frame, shape).hash(&mut hasher),
                    None => sprite::hash_value(shape, &mut hasher),
                }
                (t.row(1.).map(f32::to_bits), opacity.to_bits()).hash(&mut hasher);
            }
            for clip in clips {
                sprite::hash_value(clip.clip, &mut hasher);
                clip.t.row(1.).map(f32::to_bits).hash(&mut hasher);
            }
            hasher.finish()
        };
        let slot = host.cache.borrow_mut().slot(key);
        let ready = match slot {
            Slot::Ready(sprite) => Some(sprite),
            Slot::Wait => None,
            Slot::Missing => {
                let Some(job) = self.job(shapes, clips, k) else {
                    host.cache.borrow_mut().finish(key, (0, 0), None);
                    return;
                };
                if !job.heavy() {
                    let raster = sprite::rasterize(&job);
                    host.cache.borrow_mut().finish(key, job.origin, raster)
                } else {
                    host.cache.borrow_mut().start(key);
                    let (cache, entity, origin) = (host.cache.clone(), host.entity.clone(), job.origin);
                    let made = cx.background_executor().spawn(async move { sprite::rasterize(&job) });
                    cx.spawn(async move |cx| {
                        let raster = made.await;
                        cache.borrow_mut().finish(key, origin, raster);
                        // Painted on the page's next draw.
                        let _ = entity.update(cx, |_, cx| cx.notify());
                    })
                    .detach();
                    None
                }
            }
        };
        let Some(sprite) = ready else { return };
        let at = |v: i32| px(v as f32 / self.device);
        let bounds = Bounds::new(
            point(self.canvas.origin.x + at(sprite.origin.0), self.canvas.origin.y + at(sprite.origin.1)),
            size(at(sprite.size.0 as i32), at(sprite.size.1 as i32)),
        );
        let _ = self.window.paint_image(bounds, bounds, Corners::default(), sprite.image, 0, false);
    }

    /// What to rasterize for `shapes`: each as an item, and the pixels they cover (within the drawing).
    fn job(&self, shapes: &[(&Value, Affine, f32)], clips: &[ClipRef], k: f32) -> Option<Job> {
        let mut items = Vec::new();
        let mut cover: Option<(f32, f32, f32, f32)> = None;
        for (shape, t, opacity) in shapes {
            let Some((item, reach)) = self.item(shape, t, *opacity, k) else { continue };
            let device = Affine { a: item.ts[0], b: item.ts[1], c: item.ts[2], d: item.ts[3], e: item.ts[4], f: item.ts[5] };
            let outline = match &item.geometry {
                Geometry::Path(steps) => bounds_of(step_points(steps), &device),
                Geometry::Image { x, y, w, h, .. } => bounds_of([(*x, *y), (x + w, *y), (x + w, y + h), (*x, y + h)].into_iter(), &device),
            };
            let Some((l, tp, r, b)) = outline else { continue };
            let pad = reach * device.length() + 2.;
            cover = Some(match cover {
                Some((cl, ct, cr, cb)) => (cl.min(l - pad), ct.min(tp - pad), cr.max(r + pad), cb.max(b + pad)),
                None => (l - pad, tp - pad, r + pad, b + pad),
            });
            items.push(item);
        }
        let (mut l, mut tp, mut r, mut b) = cover?;
        // Within the clips, and the drawing itself.
        for clip in clips {
            let steps = clip_steps(clip.clip)?;
            let device = Affine { a: clip.t.a * k, b: clip.t.b * k, c: clip.t.c * k, d: clip.t.d * k, e: clip.t.e * k, f: clip.t.f * k };
            let (cl, ct, cr, cb) = bounds_of(step_points(&steps), &device)?;
            (l, tp, r, b) = (l.max(cl - 1.), tp.max(ct - 1.), r.min(cr + 1.), b.min(cb + 1.));
        }
        (l, tp, r, b) = (l.max(0.), tp.max(0.), r.min(self.canvas.size.0 * k), b.min(self.canvas.size.1 * k));
        let origin = (l.floor() as i32, tp.floor() as i32);
        let size = ((r.ceil() as i32 - origin.0).max(0) as u32, (b.ceil() as i32 - origin.1).max(0) as u32);
        if items.is_empty() || size.0 == 0 || size.1 == 0 || size.0 as u64 * size.1 as u64 > 24_000_000 {
            return None;
        }
        let clips = clips.iter().filter_map(|c| Some(Clip { steps: clip_steps(c.clip)?, ts: c.t.row(k) })).collect();
        Some(Job { items, clips, origin, size, scale: k })
    }
}

/// Formulas at the size a browser shows them: KaTeX's own `.katex { font-size:
/// 1.21em }` (its stylesheet loads after the house style's 1.05em, so it wins),
/// where the app's math is 1.1em.
pub const MATH_SCALE: f32 = 1.21 / crate::editor::math::KATEX_EM;

// ---------- the pointer: which shapes a point is on ----------

fn segment_distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx * dx + dy * dy;
    let t = if len > 0. { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len).clamp(0., 1.) } else { 0. };
    let (x, y) = (a.0 + t * dx - p.0, a.1 + t * dy - p.1);
    (x * x + y * y).sqrt()
}

/// Whether `p` (in the clip's group's coordinates) is inside the clip.
fn inside_clip(clip: &Value, p: (f32, f32)) -> bool {
    if let Some(r) = clip.get("rect").filter(|v| v.is_array()) {
        return p.0 >= at(r, 0) && p.0 <= at(r, 0) + at(r, 2) && p.1 >= at(r, 1) && p.1 <= at(r, 1) + at(r, 3);
    }
    if let Some(c) = clip.get("circle").filter(|v| v.is_array()) {
        let (dx, dy) = (p.0 - at(c, 0), p.1 - at(c, 1));
        return dx * dx + dy * dy <= at(c, 2) * at(c, 2);
    }
    // A path: its box.
    match clip.get("path").and_then(Value::as_str).map(svg_path::parse).and_then(|steps| bounds_of(step_points(&steps), &Affine::IDENTITY))
    {
        Some((l, t, r, b)) => p.0 >= l && p.0 <= r && p.1 >= t && p.1 <= b,
        None => true,
    }
}

/// Whether `p` (in the shape's own coordinates) is on the shape: inside it,
/// or on its stroke, within `slack` units.
fn hits(shape: &Value, p: (f32, f32), slack: f32) -> bool {
    let s = shape.get("s").unwrap_or(&NULL);
    let stroke = number(s, &["width", "stroke-width", "strokeWidth"]).unwrap_or(1.) / 2. + slack;
    let in_box = |pts: &mut dyn Iterator<Item = (f32, f32)>| match bounds_of(pts, &Affine::IDENTITY) {
        Some((x0, y0, x1, y1)) => p.0 >= x0 - stroke && p.0 <= x1 + stroke && p.1 >= y0 - stroke && p.1 <= y1 + stroke,
        None => false,
    };
    match shape.get("k").and_then(Value::as_str).unwrap_or("") {
        "group" => {
            let Some(inverse) = group_transform(shape).invert() else { return false };
            let q = inverse.apply(p.0, p.1);
            if shape.get("clip").filter(|c| c.is_object()).is_some_and(|clip| !inside_clip(clip, q)) {
                return false;
            }
            shape.get("children").and_then(Value::as_array).into_iter().flatten().any(|child| hits(child, q, slack))
        }
        "circle" => {
            let (dx, dy) = (p.0 - coord(shape, "cx"), p.1 - coord(shape, "cy"));
            (dx * dx + dy * dy).sqrt() <= coord(shape, "r") + stroke
        }
        "ellipse" => {
            let (rx, ry) = ((coord(shape, "rx") + stroke).max(0.01), (coord(shape, "ry") + stroke).max(0.01));
            let (dx, dy) = ((p.0 - coord(shape, "cx")) / rx, (p.1 - coord(shape, "cy")) / ry);
            dx * dx + dy * dy <= 1.
        }
        "rect" => {
            let (x, y, w, h) = rect_of(shape);
            p.0 >= x - stroke && p.0 <= x + w + stroke && p.1 >= y - stroke && p.1 <= y + h + stroke
        }
        // A scene answers over its whole viewport, and not past it (no slack: a handle beside it keeps its edge).
        "scene3d" => {
            let (x, y, w, h) = rect_of(shape);
            p.0 >= x && p.0 <= x + w && p.1 >= y && p.1 <= y + h
        }
        "image" => {
            let (x, y, w, h) = rect_of(shape);
            p.0 >= x - slack && p.0 <= x + w + slack && p.1 >= y - slack && p.1 <= y + h + slack
        }
        "label" => {
            let (x, y, w, h) = label_box(shape);
            p.0 >= x - slack && p.0 <= x + w + slack && p.1 >= y - slack && p.1 <= y + h + slack
        }
        "line" => segment_distance(p, (coord(shape, "x1"), coord(shape, "y1")), (coord(shape, "x2"), coord(shape, "y2"))) <= stroke.max(4.),
        "polyline" | "polygon" => in_box(&mut points_of(shape).into_iter()),
        "path" => in_box(&mut step_points(&svg_path::parse(shape.get("d").and_then(Value::as_str).unwrap_or("")))),
        "text" | "math" => {
            let size = number(s, &["size", "font-size", "fontSize"]).unwrap_or(14.);
            let chars = shape.get("spans").and_then(Value::as_array).map_or_else(
                || shape.get("tex").and_then(Value::as_str).map_or(0, |t| t.chars().count()),
                |spans| spans.iter().map(|sp| sp.get("t").and_then(Value::as_str).map_or(0, |t| t.chars().count())).sum(),
            );
            let w = chars as f32 * size * 0.6;
            let x = coord(shape, "x");
            let left = match text(s, &["anchor", "text-anchor", "textAnchor"]).unwrap_or("start") {
                "middle" => x - w / 2.,
                "end" => x - w,
                _ => x,
            };
            let y = coord(shape, "y");
            p.0 >= left - slack && p.0 <= left + w + slack && p.1 >= y - size - slack && p.1 <= y + size * 0.3 + slack
        }
        _ => false,
    }
}

/// A label's box (x, y, width, height): as it was laid out, else a guess from its text.
fn label_box(shape: &Value) -> (f32, f32, f32, f32) {
    let html = shape.get("html").and_then(Value::as_str).unwrap_or("");
    let (size, width) = (number(shape, &["size"]).unwrap_or(14.), number(shape, &["width"]));
    let (w, h) =
        super::label::kept_size(html, width, size).unwrap_or((width.unwrap_or(html.chars().count() as f32 * size * 0.5), size * 1.4));
    let anchor = shape.get("anchor").unwrap_or(&NULL);
    (coord(shape, "x") - at(anchor, 0) * w, coord(shape, "y") - at(anchor, 1) * h, w, h)
}

/// What the shapes under a point answer to: for each kind of handler, the
/// topmost shape that has one (its handler's id), and the topmost tooltip.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Targets {
    pub drag: Option<Value>,
    pub click: Option<Value>,
    pub hover: Option<Value>,
    pub wheel: Option<Value>,
    /// The wheel's shape takes only a pinch or a ⌘-wheel (`wheelMode: 'pinch'`): a plain wheel scrolls the page.
    pub wheel_pinch: bool,
    pub title: Option<String>,
}

const HANDLERS: [&str; 4] = ["drag", "click", "hover", "wheel"];

fn answers(shape: &Value) -> bool {
    HANDLERS.iter().any(|k| shape.get(*k).is_some_and(|v| !v.is_null())) || shape.get("title").is_some_and(Value::is_string)
}

/// The shapes at `(x, y)` (the drawing's coordinates), through groups'
/// transforms and clips, as the pointer would find them in the browser.
pub fn targets_at(shapes: &[Value], x: f32, y: f32, slack: f32) -> Targets {
    fn find(shapes: &[Value], p: (f32, f32), slack: f32, out: &mut Targets) {
        for shape in shapes.iter().rev() {
            if answers(shape) {
                if hits(shape, p, slack) {
                    let id = |k: &str| shape.get(k).filter(|v| !v.is_null()).cloned();
                    out.drag = out.drag.take().or_else(|| id("drag"));
                    out.click = out.click.take().or_else(|| id("click"));
                    out.hover = out.hover.take().or_else(|| id("hover"));
                    if out.wheel.is_none()
                        && let Some(wheel) = id("wheel")
                    {
                        out.wheel = Some(wheel);
                        out.wheel_pinch = shape.get("wheelMode").and_then(Value::as_str) == Some("pinch");
                    }
                    out.title = out.title.take().or_else(|| shape.get("title").and_then(Value::as_str).map(str::to_owned));
                }
                continue;
            }
            if shape.get("k").and_then(Value::as_str) == Some("group") {
                let Some(inverse) = group_transform(shape).invert() else { continue };
                let q = inverse.apply(p.0, p.1);
                if shape.get("clip").filter(|c| c.is_object()).is_some_and(|clip| !inside_clip(clip, q)) {
                    continue;
                }
                find(shape.get("children").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default(), q, slack, out);
            }
        }
    }
    let mut out = Targets::default();
    find(shapes, (x, y), slack, &mut out);
    out
}

/// The drag handle at `(x, y)`: the topmost shape carrying `drag`.
pub fn handle_at(shapes: &[Value], x: f32, y: f32, slack: f32) -> Option<Value> {
    targets_at(shapes, x, y, slack).drag
}

/// Which kinds of handler a frame's shapes carry at all (what a drawing listens for).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Kinds {
    pub drag: bool,
    pub click: bool,
    pub hover: bool,
    pub wheel: bool,
    pub title: bool,
    /// A 3D scene is among them (`scene`).
    pub scene: bool,
}

impl Kinds {
    pub fn any(&self) -> bool {
        self.drag || self.click || self.hover || self.wheel || self.title
    }
}

pub fn kinds(shapes: &[Value]) -> Kinds {
    fn walk(shapes: &[Value], out: &mut Kinds) {
        for shape in shapes {
            let has = |k: &str| shape.get(k).is_some_and(|v| !v.is_null());
            out.drag |= has("drag");
            out.click |= has("click");
            out.hover |= has("hover");
            out.wheel |= has("wheel");
            out.title |= has("title");
            out.scene |= shape.get("k").and_then(Value::as_str) == Some("scene3d");
            if let Some(children) = shape.get("children").and_then(Value::as_array) {
                walk(children, out);
            }
        }
    }
    let mut out = Kinds::default();
    walk(shapes, &mut out);
    out
}

/// Every shape carrying `key` (a handler's kind, or `title`): its value and
/// its centre in the drawing's coordinates, in paint order (for checks and agents).
pub fn target_centres(shapes: &[Value], key: &str) -> Vec<(Value, f32, f32)> {
    fn walk(shapes: &[Value], key: &str, t: Affine, out: &mut Vec<(Value, f32, f32)>) {
        for shape in shapes {
            let kind = shape.get("k").and_then(Value::as_str).unwrap_or("");
            if let Some(value) = shape.get(key).filter(|v| !v.is_null()) {
                let centre = match kind {
                    "circle" | "ellipse" => Some((coord(shape, "cx"), coord(shape, "cy"))),
                    "rect" | "image" | "scene3d" => {
                        Some((coord(shape, "x") + coord(shape, "w") / 2., coord(shape, "y") + coord(shape, "h") / 2.))
                    }
                    "line" => Some(((coord(shape, "x1") + coord(shape, "x2")) / 2., (coord(shape, "y1") + coord(shape, "y2")) / 2.)),
                    "text" | "math" => Some((coord(shape, "x"), coord(shape, "y") - 4.)),
                    "label" => {
                        let (x, y, w, h) = label_box(shape);
                        Some((x + w / 2., y + h / 2.))
                    }
                    "polyline" | "polygon" => {
                        bounds_of(points_of(shape).into_iter(), &Affine::IDENTITY).map(|(l, t, r, b)| ((l + r) / 2., (t + b) / 2.))
                    }
                    _ => None,
                };
                if let Some((x, y)) = centre {
                    let (x, y) = t.apply(x, y);
                    out.push((value.clone(), x, y));
                }
            }
            if kind == "group" {
                walk(
                    shape.get("children").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default(),
                    key,
                    t.then(group_transform(shape)),
                    out,
                );
            }
        }
    }
    let mut out = Vec::new();
    walk(shapes, key, Affine::IDENTITY, &mut out);
    out
}

/// Every drag handle's centre, in the drawing's coordinates (for checks).
pub fn handle_centres(shapes: &[Value]) -> Vec<(Value, f32, f32)> {
    target_centres(shapes, "drag")
}
