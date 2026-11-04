//! A figure frame's shapes drawn with gpui (docs/learn-explainer-native.md,
//! the frame contract): the display list the figure engine gives, in the
//! figure's own coordinates, scaled to the room it has. Colours are the
//! palette's names; styles are resolved by the engine (defaults included),
//! so this only draws.

use super::palette::Palette;
use super::svg_path::{self, Step};
use gpui_kit::*;
use serde_json::Value;

/// Where and how big a frame is drawn.
pub struct Canvas<'a> {
    /// The drawing's top left, in the window.
    pub origin: Point<Pixels>,
    /// Window pixels per figure unit.
    pub scale: f32,
    pub palette: &'a Palette,
    /// The fonts figure text is drawn in (and measured in, by the engine's host).
    pub fonts: &'a super::engine::Fonts,
}

/// A 2D affine transform: (x, y) → (a·x + c·y + e, b·x + d·y + f).
#[derive(Clone, Copy, Debug)]
struct Affine {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl Affine {
    const IDENTITY: Affine = Affine { a: 1., b: 0., c: 0., d: 1., e: 0., f: 0. };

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

    fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }

    /// The transform's scale along a length (rotation kept out).
    fn length(&self) -> f32 {
        (self.a * self.d - self.b * self.c).abs().sqrt()
    }

    fn rotates(&self) -> bool {
        self.b.abs() > 1e-4 || self.c.abs() > 1e-4
    }
}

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

/// A colour by palette name, or a CSS hex colour (outside the format, but drawn).
pub fn color_of(palette: &Palette, name: &str) -> Option<Hsla> {
    if let Some(found) = palette.color(name) {
        return found;
    }
    let hex = name.strip_prefix('#')?;
    let full = match hex.len() {
        3 => hex.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => hex.to_owned(),
        _ => return None,
    };
    u32::from_str_radix(&full, 16).ok().map(|n| rgb(n).into())
}

struct Painter<'a, 'w> {
    canvas: &'a Canvas<'a>,
    window: &'w mut Window,
}

/// Draws `shapes` (a frame's display list).
pub fn paint(shapes: &[Value], canvas: &Canvas, window: &mut Window, cx: &mut App) {
    let mut painter = Painter { canvas, window };
    for shape in shapes {
        painter.shape(shape, Affine::IDENTITY, 1., cx);
    }
}

impl Painter<'_, '_> {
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
        let spec = get(s, &["dash", "stroke-dasharray", "strokeDasharray"])?;
        let values: Vec<f32> = match spec {
            Value::String(text) => text.split([' ', ',']).filter_map(|n| n.trim().parse().ok()).collect(),
            Value::Array(items) => items.iter().filter_map(Value::as_f64).map(|n| n as f32).collect(),
            Value::Number(n) => vec![n.as_f64().unwrap_or(0.) as f32],
            _ => return None,
        };
        let k = self.canvas.scale * t.length();
        (!values.is_empty() && values.iter().any(|v| *v > 0.)).then(|| values.iter().map(|v| px(v * k)).collect())
    }

    /// Strokes and fills the outline the steps make.
    fn outline(&mut self, steps: &[Step], s: &Value, t: &Affine, opacity: f32, filled: bool) {
        let build = |mut builder: PathBuilder, painter: &Self| {
            for step in steps {
                match *step {
                    Step::Move(x, y) => builder.move_to(painter.screen(t, x, y)),
                    Step::Line(x, y) => builder.line_to(painter.screen(t, x, y)),
                    Step::Quad { cx, cy, x, y } => builder.curve_to(painter.screen(t, x, y), painter.screen(t, cx, cy)),
                    Step::Cubic { c1x, c1y, c2x, c2y, x, y } => builder.cubic_bezier_to(painter.screen(t, x, y), painter.screen(t, c1x, c1y), painter.screen(t, c2x, c2y)),
                    Step::Close => builder.close(),
                }
            }
            builder.build().ok()
        };
        if filled
            && let Some(fill) = self.fill(s, opacity)
            && let Some(path) = build(PathBuilder::fill(), self)
        {
            self.window.paint_path(path, fill);
        }
        if let Some((color, width)) = self.stroke(s, opacity) {
            let mut builder = PathBuilder::stroke(px(width * self.canvas.scale * t.length()));
            if let Some(dash) = self.dash(s, t) {
                builder = builder.dash_array(&dash);
            }
            if let Some(path) = build(builder, self) {
                self.window.paint_path(path, color);
            }
        }
    }

    fn shape(&mut self, shape: &Value, t: Affine, opacity: f32, cx: &mut App) {
        let s = shape.get("s").cloned().unwrap_or(Value::Null);
        let kind = shape.get("k").and_then(Value::as_str).unwrap_or("");
        match kind {
            "group" => {
                let mut local = Affine::IDENTITY;
                if let Some(tr) = shape.get("transform").filter(|v| !v.is_null()) {
                    if let Some([x, y]) = tr.get("translate").and_then(Value::as_array).map(|a| [a.first(), a.get(1)]) {
                        local = local.then(Affine { e: x.and_then(Value::as_f64).unwrap_or(0.) as f32, f: y.and_then(Value::as_f64).unwrap_or(0.) as f32, ..Affine::IDENTITY });
                    }
                    if let Some(k) = tr.get("scale").and_then(Value::as_f64) {
                        local = local.then(Affine { a: k as f32, d: k as f32, ..Affine::IDENTITY });
                    }
                    if let Some(deg) = tr.get("rotate").and_then(Value::as_f64) {
                        let (sin, cos) = (deg as f32).to_radians().sin_cos();
                        local = local.then(Affine { a: cos, b: sin, c: -sin, d: cos, e: 0., f: 0. });
                    }
                }
                let alpha = opacity * shape.get("opacity").and_then(Value::as_f64).map_or(1., |o| o as f32);
                for child in shape.get("children").and_then(Value::as_array).into_iter().flatten() {
                    self.shape(child, t.then(local), alpha, cx);
                }
            }
            "line" => {
                let steps = [Step::Move(coord(shape, "x1"), coord(shape, "y1")), Step::Line(coord(shape, "x2"), coord(shape, "y2"))];
                self.outline(&steps, &s, &t, opacity, false);
            }
            "polyline" | "polygon" => {
                let points: Vec<(f32, f32)> = shape.get("points").and_then(Value::as_array).into_iter().flatten().filter_map(|p| Some((p.get(0)?.as_f64()? as f32, p.get(1)?.as_f64()? as f32))).collect();
                let Some(first) = points.first() else { return };
                let mut steps = vec![Step::Move(first.0, first.1)];
                steps.extend(points[1..].iter().map(|p| Step::Line(p.0, p.1)));
                if kind == "polygon" {
                    steps.push(Step::Close);
                }
                self.outline(&steps, &s, &t, opacity, true);
            }
            "path" => {
                let steps = svg_path::parse(shape.get("d").and_then(Value::as_str).unwrap_or(""));
                self.outline(&steps, &s, &t, opacity, true);
            }
            "rect" => self.rect(shape, &s, &t, opacity),
            "circle" | "ellipse" => {
                let (cx_, cy_) = (coord(shape, "cx"), coord(shape, "cy"));
                let (rx, ry) = if kind == "circle" { (coord(shape, "r"), coord(shape, "r")) } else { (coord(shape, "rx"), coord(shape, "ry")) };
                if kind == "circle" && !t.rotates() && self.dash(&s, &t).is_none() {
                    let k = self.canvas.scale * t.length();
                    let center = self.screen(&t, cx_, cy_);
                    let r = rx * k;
                    let bounds = Bounds::new(point(center.x - px(r), center.y - px(r)), size(px(2. * r), px(2. * r)));
                    let (border, width) = self.stroke(&s, opacity).map_or((transparent_black(), 0.), |(c, w)| (c, w * k));
                    let background = self.fill(&s, opacity).unwrap_or(transparent_black());
                    // The stroke straddles the outline, as SVG's does.
                    let outer = Bounds::new(point(bounds.origin.x - px(width / 2.), bounds.origin.y - px(width / 2.)), size(bounds.size.width + px(width), bounds.size.height + px(width)));
                    self.window.paint_quad(quad(outer, px(r + width / 2.), background, px(width), border, BorderStyle::Solid));
                } else {
                    // An ellipse as four cubic quarters.
                    let k = 0.552_284_8;
                    let steps = [
                        Step::Move(cx_ + rx, cy_),
                        Step::Cubic { c1x: cx_ + rx, c1y: cy_ + k * ry, c2x: cx_ + k * rx, c2y: cy_ + ry, x: cx_, y: cy_ + ry },
                        Step::Cubic { c1x: cx_ - k * rx, c1y: cy_ + ry, c2x: cx_ - rx, c2y: cy_ + k * ry, x: cx_ - rx, y: cy_ },
                        Step::Cubic { c1x: cx_ - rx, c1y: cy_ - k * ry, c2x: cx_ - k * rx, c2y: cy_ - ry, x: cx_, y: cy_ - ry },
                        Step::Cubic { c1x: cx_ + k * rx, c1y: cy_ - ry, c2x: cx_ + rx, c2y: cy_ - k * ry, x: cx_ + rx, y: cy_ },
                        Step::Close,
                    ];
                    self.outline(&steps, &s, &t, opacity, true);
                }
            }
            "text" => self.text(shape, &s, &t, opacity, cx),
            "math" => self.math(shape, &s, &t, opacity),
            _ => {}
        }
    }

    fn rect(&mut self, shape: &Value, s: &Value, t: &Affine, opacity: f32) {
        let (x, y, w, h) = (coord(shape, "x"), coord(shape, "y"), coord(shape, "w").max(coord(shape, "width")), coord(shape, "h").max(coord(shape, "height")));
        let rx = number(s, &["rx"]).or_else(|| shape.get("rx").and_then(Value::as_f64).map(|n| n as f32)).unwrap_or(0.).min(w / 2.).min(h / 2.);
        if !t.rotates() && self.dash(s, t).is_none() {
            let k = self.canvas.scale * t.length();
            let origin = self.screen(t, x, y);
            let (border, width) = self.stroke(s, opacity).map_or((transparent_black(), 0.), |(c, w)| (c, w * k));
            let background = self.fill(s, opacity).unwrap_or(transparent_black());
            let outer = Bounds::new(point(origin.x - px(width / 2.), origin.y - px(width / 2.)), size(px(w * k + width), px(h * k + width)));
            self.window.paint_quad(quad(outer, px(rx * k + width / 2.), background, px(width), border, BorderStyle::Solid));
            return;
        }
        // Dashed or turned: an outline, its corners as quarter curves.
        let k = 0.552_284_8;
        let steps = if rx > 0. {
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
        } else {
            vec![Step::Move(x, y), Step::Line(x + w, y), Step::Line(x + w, y + h), Step::Line(x, y + h), Step::Close]
        };
        self.outline(&steps, s, t, opacity, true);
    }

    fn text(&mut self, shape: &Value, s: &Value, t: &Affine, opacity: f32, cx: &mut App) {
        let k = self.canvas.scale * t.length();
        let base_size = number(s, &["size", "font-size", "fontSize"]).unwrap_or(14.);
        let family = text(s, &["font", "font-family", "fontFamily"]).unwrap_or("mono");
        let base_weight = super::engine::css_weight(get(s, &["weight", "font-weight", "fontWeight"]));
        let base_italic = text(s, &["style", "font-style", "fontStyle"]) == Some("italic");
        let base_color = self.fill(s, opacity).unwrap_or(self.canvas.palette.ink.opacity(opacity));
        let spans: Vec<(String, Value)> = match shape.get("spans").and_then(Value::as_array) {
            Some(spans) => spans.iter().map(|span| (span.get("t").and_then(Value::as_str).unwrap_or("").to_owned(), span.clone())).collect(),
            None => vec![(shape.get("text").and_then(Value::as_str).unwrap_or("").to_owned(), Value::Null)],
        };
        let mut content = String::new();
        let mut runs = Vec::new();
        let mut size_px = base_size;
        for (i, (part, span)) in spans.iter().enumerate() {
            if part.is_empty() {
                continue;
            }
            let span_color = text(span, &["fill"]).and_then(|n| color_of(self.canvas.palette, n)).map(|c| c.opacity(c.a * opacity)).unwrap_or(base_color);
            let w = get(span, &["weight", "font-weight"]).map_or(base_weight, |v| super::engine::css_weight(Some(v)));
            let italic = text(span, &["style", "font-style"]).map_or(base_italic, |st| st == "italic");
            if i == 0 {
                size_px = number(span, &["size", "font-size"]).unwrap_or(base_size);
            }
            for (piece, enclosed) in super::engine::enclosed_runs(part) {
                let font = if enclosed { super::engine::enclosed_font(w) } else { self.canvas.fonts.font(family, w, italic) };
                runs.push(TextRun { len: piece.len(), font, color: span_color, background_color: None, underline: None, strikethrough: None });
            }
            content.push_str(part);
        }
        if content.is_empty() {
            return;
        }
        let _ = cx;
        let size = px(size_px * k);
        let line = self.window.text_system().shape_line(content.into(), size, &runs, None);
        let anchor = text(s, &["anchor", "text-anchor", "textAnchor"]).unwrap_or("start");
        let baseline = self.screen(t, coord(shape, "x"), coord(shape, "y"));
        let x = match anchor {
            "middle" => baseline.x - line.width / 2.,
            "end" => baseline.x - line.width,
            _ => baseline.x,
        };
        let ascent = line.ascent;
        let height = line.ascent + line.descent;
        let _ = line.paint(point(x, baseline.y - ascent), height, TextAlign::Left, None, self.window, cx);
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
}

/// Formulas at the size a browser shows them: KaTeX's own `.katex { font-size:
/// 1.21em }` (its stylesheet loads after the house style's 1.05em, so it wins),
/// where the app's math is 1.1em.
pub const MATH_SCALE: f32 = 1.21 / crate::editor::math::KATEX_EM;

// ---------- dragging: which handle a point is on ----------

/// The group's own transform (translate, then scale, then rotate, as SVG applies them).
fn group_transform(shape: &Value) -> Affine {
    let mut local = Affine::IDENTITY;
    if let Some(tr) = shape.get("transform").filter(|v| !v.is_null()) {
        if let Some([x, y]) = tr.get("translate").and_then(Value::as_array).map(|a| [a.first(), a.get(1)]) {
            local = local.then(Affine { e: x.and_then(Value::as_f64).unwrap_or(0.) as f32, f: y.and_then(Value::as_f64).unwrap_or(0.) as f32, ..Affine::IDENTITY });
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

impl Affine {
    fn invert(&self) -> Option<Affine> {
        let det = self.a * self.d - self.b * self.c;
        if det.abs() < 1e-9 {
            return None;
        }
        let (a, b, c, d) = (self.d / det, -self.b / det, -self.c / det, self.a / det);
        Some(Affine { a, b, c, d, e: -(a * self.e + c * self.f), f: -(b * self.e + d * self.f) })
    }
}

fn segment_distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx * dx + dy * dy;
    let t = if len > 0. { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len).clamp(0., 1.) } else { 0. };
    let (x, y) = (a.0 + t * dx - p.0, a.1 + t * dy - p.1);
    (x * x + y * y).sqrt()
}

/// Whether `p` (in the shape's own coordinates) is on the shape: inside it,
/// or on its stroke, within `slack` units.
fn hits(shape: &Value, p: (f32, f32), slack: f32) -> bool {
    let s = shape.get("s").cloned().unwrap_or(Value::Null);
    let stroke = number(&s, &["width", "stroke-width", "strokeWidth"]).unwrap_or(1.) / 2. + slack;
    let points = |steps: &[Step]| -> Vec<(f32, f32)> {
        steps
            .iter()
            .filter_map(|step| match *step {
                Step::Move(x, y) | Step::Line(x, y) | Step::Quad { x, y, .. } | Step::Cubic { x, y, .. } => Some((x, y)),
                Step::Close => None,
            })
            .collect()
    };
    let in_box = |pts: &[(f32, f32)]| {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(x, y) in pts {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        p.0 >= x0 - stroke && p.0 <= x1 + stroke && p.1 >= y0 - stroke && p.1 <= y1 + stroke
    };
    match shape.get("k").and_then(Value::as_str).unwrap_or("") {
        "group" => {
            let Some(inverse) = group_transform(shape).invert() else { return false };
            let q = inverse.apply(p.0, p.1);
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
            let (x, y, w, h) = (coord(shape, "x"), coord(shape, "y"), coord(shape, "w").max(coord(shape, "width")), coord(shape, "h").max(coord(shape, "height")));
            p.0 >= x - stroke && p.0 <= x + w + stroke && p.1 >= y - stroke && p.1 <= y + h + stroke
        }
        "line" => segment_distance(p, (coord(shape, "x1"), coord(shape, "y1")), (coord(shape, "x2"), coord(shape, "y2"))) <= stroke.max(4.),
        "polyline" | "polygon" => {
            let pts: Vec<(f32, f32)> = shape.get("points").and_then(Value::as_array).into_iter().flatten().filter_map(|p| Some((p.get(0)?.as_f64()? as f32, p.get(1)?.as_f64()? as f32))).collect();
            in_box(&pts)
        }
        "path" => in_box(&points(&svg_path::parse(shape.get("d").and_then(Value::as_str).unwrap_or("")))),
        "text" | "math" => {
            let size = number(&s, &["size", "font-size", "fontSize"]).unwrap_or(14.);
            let chars = shape.get("spans").and_then(Value::as_array).map_or_else(|| shape.get("tex").and_then(Value::as_str).map_or(0, |t| t.chars().count()), |spans| spans.iter().map(|sp| sp.get("t").and_then(Value::as_str).map_or(0, |t| t.chars().count())).sum());
            let w = chars as f32 * size * 0.6;
            let x = coord(shape, "x");
            let left = match text(&s, &["anchor", "text-anchor", "textAnchor"]).unwrap_or("start") {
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

/// The drag handle at `(x, y)` (the drawing's coordinates): the topmost
/// shape carrying `drag`, as the pointer would find it in the browser.
pub fn handle_at(shapes: &[Value], x: f32, y: f32, slack: f32) -> Option<Value> {
    fn find(shapes: &[Value], p: (f32, f32), slack: f32) -> Option<Value> {
        for shape in shapes.iter().rev() {
            if let Some(handle) = shape.get("drag").filter(|v| !v.is_null()) {
                if hits(shape, p, slack) {
                    return Some(handle.clone());
                }
                continue;
            }
            if shape.get("k").and_then(Value::as_str) == Some("group") {
                let Some(inverse) = group_transform(shape).invert() else { continue };
                let q = inverse.apply(p.0, p.1);
                if let Some(found) = find(shape.get("children").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default(), q, slack) {
                    return Some(found);
                }
            }
        }
        None
    }
    find(shapes, (x, y), slack)
}

/// Every drag handle's centre, in the drawing's coordinates (for checks).
pub fn handle_centres(shapes: &[Value]) -> Vec<(Value, f32, f32)> {
    fn walk(shapes: &[Value], t: Affine, out: &mut Vec<(Value, f32, f32)>) {
        for shape in shapes {
            let kind = shape.get("k").and_then(Value::as_str).unwrap_or("");
            if let Some(handle) = shape.get("drag").filter(|v| !v.is_null()) {
                let centre = match kind {
                    "circle" | "ellipse" => Some((coord(shape, "cx"), coord(shape, "cy"))),
                    "rect" => Some((coord(shape, "x") + coord(shape, "w") / 2., coord(shape, "y") + coord(shape, "h") / 2.)),
                    "line" => Some(((coord(shape, "x1") + coord(shape, "x2")) / 2., (coord(shape, "y1") + coord(shape, "y2")) / 2.)),
                    "text" | "math" => Some((coord(shape, "x"), coord(shape, "y") - 4.)),
                    _ => None,
                };
                if let Some((x, y)) = centre {
                    let (x, y) = t.apply(x, y);
                    out.push((handle.clone(), x, y));
                }
            }
            if kind == "group" {
                walk(shape.get("children").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default(), t.then(group_transform(shape)), out);
            }
        }
    }
    let mut out = Vec::new();
    walk(shapes, Affine::IDENTITY, &mut out);
    out
}
