//! Layout advice on a figure's frame, as the app lays it out
//! (docs/learn-visuals.md → For the agent; `html_preview`, `view_explainer`
//! and `explainer_figure` put it in their reports). Text is measured as the
//! painter draws it (the fonts' own advances, formulas and labels laid
//! out), so what is reported is what the learner would see:
//!
//! - text past the drawing's edge, text over other text, text wider or
//!   taller than the box it sits in;
//! - a shape wholly outside the drawing;
//! - text under 10 pt at the size the drawing is shown;
//! - a text or a solid shape too close in colour to what is behind it;
//! - a drawing that is mostly empty; a 3D scene whose objects fill little of
//!   its viewport;
//! - rounded boxes that touch (cells that read as a blob), and a grid of
//!   boxes with text placed by hand where a kit draws one.
//!
//! A label that belongs to a 3D scene (a group with a `probe`) counts as it
//! is painted: one hidden behind the scene's geometry is not there.
//!
//! Each line names the shape by its text or kind and its place, and says
//! the fix. They are advice: nothing here stops a visual from being shown.
//! False alarms cost an agent a round trip, so each check keeps to what it
//! can be sure of (a turned text is skipped for overlaps, a text over a
//! gradient or a picture for contrast, a colour a scale computed for
//! shapes).

use gpui_kit::*;
use serde_json::Value;

use super::engine::Frame;
use super::paint::{self, Affine};
use super::palette::Palette;

/// A text's size in its own units: its width, and how far it reaches above and below its `y`.
#[derive(Clone, Copy, Debug)]
pub struct Extent {
    pub width: f32,
    pub above: f32,
    pub below: f32,
}

type Rect = (f32, f32, f32, f32);

fn area(r: Rect) -> f32 {
    (r.2 - r.0).max(0.) * (r.3 - r.1).max(0.)
}

fn meet(a: Rect, b: Rect) -> Rect {
    (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3))
}

fn join(a: Rect, b: Rect) -> Rect {
    (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
}

fn empty(r: Rect) -> bool {
    r.2 <= r.0 || r.3 <= r.1
}

/// One drawn thing, in the drawing's coordinates.
struct Piece<'v> {
    shape: &'v Value,
    kind: &'v str,
    /// Its whole box.
    b: Rect,
    /// A text's box from its capitals' tops to its baseline: two lines set close don't touch by it.
    tight: Rect,
    /// Under a transform that turns or shears.
    turned: bool,
    /// The clips above it, met.
    clip: Option<Rect>,
    opacity: f32,
    /// A text's size, in the drawing's units.
    size: f32,
    /// A text's words (empty for a shape).
    words: String,
    text: bool,
    /// Where the page put it, in the drawing: a text's point, else its box's corner.
    at: (f32, f32),
    /// It puts colour on the drawing: text, a picture, a scene, a fill or a stroke.
    painted: bool,
    /// It has a fill that shows.
    filled: bool,
    /// A rect as the page gave it, without its stroke: its box and its corners' radius as drawn.
    raw: Option<(Rect, f32)>,
    /// A kit, a chart or a scene's label drew it (`by`), not the page's own hand.
    kit: bool,
}

/// What the page's 3D scenes say of a frame's shapes (`scene::Scenes`).
pub struct Depth<'a> {
    /// How opaque a group with a `probe` is painted (1 seen, its `hidden` opacity behind geometry).
    pub opacity: &'a dyn Fn(&Value) -> f32,
    /// The part of its viewport a scene's objects cover, as fractions `[left, top, right, bottom]`; `None`: nothing inside it.
    pub coverage: &'a dyn Fn(&Value) -> Option<[f64; 4]>,
    /// Whether scenes' pictures are known at all (false: nothing is said of coverage).
    pub known: bool,
    /// A picture the preview turned the scene for: how full it is, the page's framing, is judged as the scene opens
    /// (a camera kept at its distance shows a long thing smaller end on), so only an empty view is said of it.
    pub turned: bool,
}

fn style_number(s: &Value, keys: &[&str]) -> Option<f32> {
    keys.iter().find_map(|k| s.get(*k)).and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())).map(|n| n as f32)
}

fn style_text<'v>(s: &'v Value, keys: &[&str]) -> Option<&'v str> {
    keys.iter().find_map(|k| s.get(*k)).and_then(Value::as_str)
}

fn plain(html: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in html.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            c if !tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn words_of(shape: &Value, kind: &str) -> String {
    match kind {
        "text" => match shape.get("spans").and_then(Value::as_array) {
            Some(spans) => spans.iter().filter_map(|s| s.get("t").and_then(Value::as_str)).collect(),
            None => shape.get("text").and_then(Value::as_str).unwrap_or("").to_owned(),
        },
        "math" => shape.get("tex").and_then(Value::as_str).unwrap_or("").to_owned(),
        _ => plain(shape.get("html").and_then(Value::as_str).unwrap_or("")),
    }
}

fn corners(r: Rect, t: &Affine) -> Rect {
    let points = [t.apply(r.0, r.1), t.apply(r.2, r.1), t.apply(r.2, r.3), t.apply(r.0, r.3)];
    points.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |acc, p| (acc.0.min(p.0), acc.1.min(p.1), acc.2.max(p.0), acc.3.max(p.1)))
}

fn collect<'v>(
    shapes: &'v [Value],
    t: Affine,
    opacity: f32,
    clip: Option<Rect>,
    depth: &Depth,
    measure: &mut dyn FnMut(&Value) -> Option<Extent>,
    out: &mut Vec<Piece<'v>>,
) {
    static NULL: Value = Value::Null;
    for shape in shapes {
        let kind = shape.get("k").and_then(Value::as_str).unwrap_or("");
        let s = shape.get("s").unwrap_or(&NULL);
        let own = opacity * style_number(s, &["opacity"]).unwrap_or(1.);
        match kind {
            "group" => {
                let inner = paint::compose(t, paint::group_transform(shape));
                let mut alpha = opacity * shape.get("opacity").and_then(Value::as_f64).map_or(1., |o| o as f32);
                if shape.get("probe").is_some_and(Value::is_object) {
                    alpha *= (depth.opacity)(shape);
                }
                let inner_clip = match shape.get("clip").filter(|c| c.is_object()).and_then(|c| paint::clip_bounds(c, &inner)) {
                    Some(c) => Some(clip.map_or(c, |outer| meet(outer, c))),
                    None => clip,
                };
                let children = shape.get("children").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
                collect(children, inner, alpha, inner_clip, depth, measure, out);
            }
            "text" | "math" | "label" => {
                let Some(extent) = measure(shape) else { continue };
                let (x, y) = (
                    shape.get("x").and_then(Value::as_f64).unwrap_or(0.) as f32,
                    shape.get("y").and_then(Value::as_f64).unwrap_or(0.) as f32,
                );
                let size = if kind == "label" {
                    style_number(shape, &["size"]).unwrap_or(14.)
                } else {
                    style_number(s, &["size", "font-size", "fontSize"]).unwrap_or(if kind == "math" { 16. } else { 14. })
                };
                let (left, top) = if kind == "label" {
                    let anchor = shape.get("anchor").and_then(Value::as_array);
                    let at = |i: usize| anchor.and_then(|a| a.get(i)).and_then(Value::as_f64).unwrap_or(0.) as f32;
                    (x - at(0) * extent.width, y - at(1) * (extent.above + extent.below))
                } else {
                    let left = match style_text(s, &["anchor", "text-anchor", "textAnchor"]).unwrap_or("start") {
                        "middle" => x - extent.width / 2.,
                        "end" => x - extent.width,
                        _ => x,
                    };
                    (left, y - extent.above)
                };
                let whole = (left, top, left + extent.width, top + extent.above + extent.below);
                // Capitals and digits stand about 0.72 of the size above the baseline.
                let tight = if kind == "text" {
                    (left, y - size * 0.72, left + extent.width, y + size * 0.04)
                } else {
                    (whole.0, whole.1 + 2., whole.2, whole.3 - 2.)
                };
                let words = words_of(shape, kind);
                if words.trim().is_empty() {
                    continue;
                }
                out.push(Piece {
                    shape,
                    kind,
                    b: corners(whole, &t),
                    tight: corners(tight, &t),
                    turned: t.rotates(),
                    clip,
                    opacity: own,
                    size: size * t.length(),
                    words,
                    text: true,
                    at: t.apply(x, y),
                    painted: true,
                    filled: false,
                    raw: None,
                    kit: false,
                });
            }
            "" => {}
            _ => {
                let Some(b) = paint::shape_bounds(shape, &t) else { continue };
                let raw = (kind == "rect" && !t.rotates()).then(|| {
                    let rx = style_number(s, &["rx"]).or_else(|| shape.get("rx").and_then(Value::as_f64).map(|n| n as f32)).unwrap_or(0.)
                        * t.length();
                    (b, rx.min((b.2 - b.0) / 2.).min((b.3 - b.1) / 2.).max(0.))
                });
                // Half the stroke each way, a point at the least: a level line has no height of its own.
                let half = if matches!(kind, "image" | "scene3d") {
                    0.
                } else {
                    (style_number(s, &["width", "stroke-width", "strokeWidth"]).unwrap_or(1.) * t.length() / 2.).max(0.5)
                };
                let b = (b.0 - half, b.1 - half, b.2 + half, b.3 + half);
                let shows = |key: &str| {
                    s.get(key).is_some_and(|v| v.is_object() || v.as_str().is_some_and(|name| name != "none" && name != "transparent"))
                };
                let filled = shows("fill") && style_number(s, &["fillOpacity", "fill-opacity"]).unwrap_or(1.) > 0.02;
                let painted = matches!(kind, "image" | "scene3d")
                    || filled
                    || (shows("stroke")
                        && style_number(s, &["width", "stroke-width", "strokeWidth"]).unwrap_or(1.) > 0.
                        && style_number(s, &["strokeOpacity", "stroke-opacity"]).unwrap_or(1.) > 0.02);
                let n = |key: &str| shape.get(key).and_then(Value::as_f64).unwrap_or(0.) as f32;
                let at = if kind == "line" { t.apply(n("x1"), n("y1")) } else { (b.0 + half, b.1 + half) };
                out.push(Piece {
                    shape,
                    kind,
                    b,
                    tight: b,
                    turned: t.rotates(),
                    clip,
                    opacity: own,
                    size: 0.,
                    words: String::new(),
                    text: false,
                    at,
                    painted,
                    filled,
                    raw,
                    kit: shape.get("by").is_some_and(Value::is_string),
                });
            }
        }
    }
}

fn short(text: &str) -> String {
    if text.chars().count() <= 28 { text.to_owned() } else { format!("{}…", text.chars().take(27).collect::<String>()) }
}

/// A piece by its words or kind and where the page put it: a text's own point, a circle's centre, a box's corner.
fn name(p: &Piece) -> String {
    let (w, h) = (p.b.2 - p.b.0, p.b.3 - p.b.1);
    if p.text {
        format!(
            "{} “{}” at ({:.0}, {:.0})",
            if p.kind == "math" {
                "the formula"
            } else if p.kind == "label" {
                "the label"
            } else {
                "the text"
            },
            short(&p.words),
            p.at.0,
            p.at.1
        )
    } else if matches!(p.kind, "circle" | "ellipse") {
        format!("the {} centred at ({:.0}, {:.0}), {w:.0} across", p.kind, (p.b.0 + p.b.2) / 2., (p.b.1 + p.b.3) / 2.)
    } else if p.kind == "line" {
        format!("the line from ({:.0}, {:.0})", p.at.0, p.at.1)
    } else {
        format!("the {} at ({:.0}, {:.0}), {w:.0} × {h:.0}", if p.kind == "scene3d" { "3D scene" } else { p.kind }, p.b.0 + 0., p.b.1 + 0.)
    }
}

// ---------- colour ----------

#[derive(Clone, Copy, Debug)]
struct Rgb(f32, f32, f32);

fn channels(color: Hsla) -> (Rgb, f32) {
    let c = Rgba::from(color);
    (Rgb(c.r, c.g, c.b), c.a)
}

fn over(top: Rgb, alpha: f32, under: Rgb) -> Rgb {
    let a = alpha.clamp(0., 1.);
    Rgb(top.0 * a + under.0 * (1. - a), top.1 * a + under.1 * (1. - a), top.2 * a + under.2 * (1. - a))
}

fn luminance(c: Rgb) -> f32 {
    let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * lin(c.0) + 0.7152 * lin(c.1) + 0.0722 * lin(c.2)
}

/// WCAG's contrast ratio, 1 to 21.
fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// How far apart two colours look, in OKLab (0 the same; black to white is 1): two hues of one lightness are far apart
/// here though their contrast ratio is 1.
fn distance(a: Rgb, b: Rgb) -> f32 {
    fn lab(c: Rgb) -> (f32, f32, f32) {
        let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        let (r, g, b) = (lin(c.0), lin(c.1), lin(c.2));
        let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        (
            0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
            1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
            0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
        )
    }
    let (p, q) = (lab(a), lab(b));
    ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2) + (p.2 - q.2).powi(2)).sqrt()
}

/// A style's paint by key: its colour and opacity, `None` for none, a gradient or a hatch.
fn paint_of(s: &Value, key: &str, alpha_keys: &[&str], palette: &Palette) -> Option<(Rgb, f32, bool)> {
    let name = s.get(key).and_then(Value::as_str)?;
    let color = paint::color_of(palette, name)?;
    let (rgb, a) = channels(color);
    Some((rgb, a * style_number(s, alpha_keys).unwrap_or(1.), name.starts_with('#')))
}

/// What is behind the point `p` under the piece at `n`: the pieces drawn
/// before it there, composited onto the card. `None` when a picture, a
/// scene, a gradient or an outline that isn't a box is among them.
fn behind(pieces: &[Piece], n: usize, p: (f32, f32), card: Rgb, palette: &Palette) -> Option<(Rgb, Option<usize>)> {
    static NULL: Value = Value::Null;
    let mut layers: Vec<(Rgb, f32)> = Vec::new();
    let mut nearest = None;
    for (i, piece) in pieces[..n].iter().enumerate().rev() {
        if piece.text || !piece.painted || piece.opacity < 0.02 {
            continue;
        }
        let inside = p.0 >= piece.b.0 && p.0 <= piece.b.2 && p.1 >= piece.b.1 && p.1 <= piece.b.3;
        if !inside || piece.clip.is_some_and(|c| p.0 < c.0 || p.0 > c.2 || p.1 < c.1 || p.1 > c.3) {
            continue;
        }
        let s = piece.shape.get("s").unwrap_or(&NULL);
        match piece.kind {
            "image" | "scene3d" => return None,
            "rect" | "circle" | "ellipse" => {
                if s.get("fill").is_some_and(Value::is_object) {
                    return None;
                }
                if matches!(piece.kind, "circle" | "ellipse") {
                    let (cx, cy) = ((piece.b.0 + piece.b.2) / 2., (piece.b.1 + piece.b.3) / 2.);
                    let (rx, ry) = (((piece.b.2 - piece.b.0) / 2.).max(0.01), ((piece.b.3 - piece.b.1) / 2.).max(0.01));
                    if ((p.0 - cx) / rx).powi(2) + ((p.1 - cy) / ry).powi(2) > 1. {
                        continue;
                    }
                }
                let Some((rgb, a, _)) = paint_of(s, "fill", &["fillOpacity", "fill-opacity"], palette) else { continue };
                let a = a * piece.opacity;
                if a < 0.02 {
                    continue;
                }
                nearest.get_or_insert(i);
                layers.push((rgb, a));
                if a >= 0.97 {
                    break;
                }
            }
            // A filled outline that isn't a box: whether the point is in it isn't known here.
            "polygon" | "path" | "polyline" => {
                let filled = s.get("fill").is_some_and(|f| f.is_object() || f.as_str().is_some_and(|n| n != "none"));
                if filled {
                    return None;
                }
            }
            _ => {}
        }
    }
    let mut color = card;
    for (rgb, a) in layers.iter().rev() {
        color = over(*rgb, *a, color);
    }
    Some((color, nearest))
}

/// The layout advice for `frame`, drawn at `scale` window points per unit
/// of its drawing, on a card of the palette. `measure` gives a text's,
/// formula's or label's size in its own units. `still`: nothing in the
/// figure answers the learner or moves, so what is drawn now is all there
/// is (a figure that moves fills its drawing over time). `depth` is what
/// the page's 3D scenes say of the frame's labels and viewports.
pub fn lints(
    frame: &Frame,
    scale: f32,
    still: bool,
    palette: &Palette,
    depth: &Depth,
    measure: &mut dyn FnMut(&Value) -> Option<Extent>,
) -> Vec<String> {
    static NULL: Value = Value::Null;
    if !frame.drawing || frame.width <= 0. || frame.height <= 0. || frame.error.is_some() {
        return Vec::new();
    }
    let (w, h) = (frame.width, frame.height);
    let drawing: Rect = (0., 0., w, h);
    let mut pieces = Vec::new();
    collect(&frame.shapes, Affine::IDENTITY, 1., None, depth, measure, &mut pieces);
    if pieces.len() > 6000 {
        return Vec::new();
    }
    let seen = |p: &Piece| p.painted && p.opacity > 0.08;
    let mut out: Vec<String> = Vec::new();

    // ----- text past the drawing's edge; shapes wholly outside it
    for p in pieces.iter().filter(|p| seen(p)) {
        let visible = match p.clip {
            Some(c) => meet(p.b, c),
            None => p.b,
        };
        if empty(visible) && p.clip.is_some() {
            continue;
        }
        if empty(meet(visible, (-0.5, -0.5, w + 0.5, h + 0.5))) {
            out.push(format!(
                "{} is wholly outside the drawing ({w:.0} × {h:.0}), so nothing of it shows: move it inside, or make the figure larger.",
                name(p)
            ));
            continue;
        }
        if p.text && p.clip.is_none() {
            let past = [("left", -p.b.0), ("top", -p.b.1), ("right", p.b.2 - w), ("bottom", p.b.3 - h)];
            let worst = past.iter().filter(|(_, by)| *by > 2.).max_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((side, by)) = worst {
                let fix = match *side {
                    "right" => "move it left, anchor it 'end', shorten it or make the figure wider",
                    "left" => "move it right, anchor it 'start' or shorten it",
                    "top" => "move it down (a text's y is its baseline)",
                    _ => "move it up or make the figure taller",
                };
                out.push(format!("{} runs {by:.0} past the drawing's {side} edge (the drawing is {w:.0} × {h:.0}): {fix}.", name(p)));
            }
        }
    }

    // ----- text in a turned group: the app keeps text level
    let turned: Vec<&Piece> = pieces.iter().filter(|p| p.text && p.turned && seen(p)).collect();
    if let Some(first) = turned.first() {
        out.push(format!(
            "{} in a group that is turned, sheared or stretched: the app draws text level and unstretched at its place in the group, so it won't look as written. Draw the text outside that group, at the point you want it.",
            if turned.len() == 1 { format!("{} is", name(first)) } else { format!("{} texts ({}, …) are", turned.len(), name(first)) }
        ));
    }

    // ----- text over text
    let texts: Vec<usize> = pieces.iter().enumerate().filter(|(_, p)| p.text && !p.turned && p.opacity > 0.3).map(|(i, _)| i).collect();
    if texts.len() <= 3000 {
        let mut reported = 0;
        'pairs: for (k, &i) in texts.iter().enumerate() {
            for &j in &texts[k + 1..] {
                let (a, b) = (&pieces[i], &pieces[j]);
                let both = meet(a.tight, b.tight);
                let (ix, iy) = (both.2 - both.0, both.3 - both.1);
                if ix <= 1.5 || iy <= 1.5 || ix * iy < 0.12 * area(a.tight).min(area(b.tight)) {
                    continue;
                }
                // Clipped apart, or the same words drawn twice in one place.
                if a.clip.zip(b.clip).is_some_and(|(ca, cb)| empty(meet(meet(a.tight, ca), meet(b.tight, cb))))
                    || (a.words == b.words && (a.b.0 - b.b.0).abs() < 1. && (a.b.1 - b.b.1).abs() < 1.)
                {
                    continue;
                }
                reported += 1;
                if reported <= 4 {
                    out.push(format!(
                        "{} overlaps {} by {ix:.0} × {iy:.0}: move one of them, or shorten it.",
                        name(a),
                        name(b).replacen("the ", "", 1)
                    ));
                } else {
                    out.push("more texts overlap the same way.".into());
                    break 'pairs;
                }
            }
        }
    }

    // ----- text wider or taller than the box it sits in
    let mut overflowing = 0;
    for (n, p) in pieces.iter().enumerate().filter(|(_, p)| p.text && !p.turned && seen(p)) {
        let centre = ((p.b.0 + p.b.2) / 2., (p.tight.1 + p.tight.3) / 2.);
        let holder = pieces[..n]
            .iter()
            .filter(|c| !c.text && !c.turned && seen(c) && (c.kind == "rect" || (matches!(c.kind, "circle" | "ellipse") && c.filled)))
            .filter(|c| centre.0 >= c.b.0 && centre.0 <= c.b.2 && centre.1 >= c.b.1 && centre.1 <= c.b.3)
            .filter(|c| area(c.b) <= 0.6 * w * h && (c.b.3 - c.b.1) >= 0.8 * p.size && c.clip == p.clip)
            .min_by(|a, b| area(a.b).total_cmp(&area(b.b)));
        let Some(holder) = holder else { continue };
        let s = p.shape.get("s").unwrap_or(&NULL);
        let anchor = if p.kind == "label" { "label" } else { style_text(s, &["anchor", "text-anchor", "textAnchor"]).unwrap_or("start") };
        let (hx, hw) = ((holder.b.0 + holder.b.2) / 2., holder.b.2 - holder.b.0);
        let sits = match anchor {
            "middle" => (centre.0 - hx).abs() <= (0.06 * hw).max(2.),
            "end" => p.b.2 <= holder.b.2 + 0.5,
            _ => p.b.0 >= holder.b.0 - 0.5,
        };
        if !sits {
            continue;
        }
        let wide = (p.b.2 - holder.b.2).max(holder.b.0 - p.b.0);
        let tall = (p.tight.3 - holder.b.3).max(holder.b.1 - p.tight.1);
        if wide > 1.5 || tall > 2. {
            overflowing += 1;
            if overflowing <= 4 {
                let (by, way, fix) = if wide > 1.5 {
                    (wide, "wider", "widen the box, shorten the text or lower its font-size")
                } else {
                    (tall, "taller", "make the box taller or move the text's baseline")
                };
                out.push(format!("{} is {by:.0} {way} than {} it sits in: {fix}.", name(p), name(holder)));
            }
        }
    }
    if overflowing > 4 {
        out.push(format!("{} more texts overflow their boxes the same way.", overflowing - 4));
    }

    // ----- text under 10 pt as shown
    let mut small: Vec<(f32, &Piece)> =
        pieces.iter().filter(|p| p.text && seen(p)).map(|p| (p.size * scale, p)).filter(|(shown, _)| *shown < 9.95).collect();
    small.sort_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((least, first)) = small.first() {
        let which: Vec<String> = small.iter().take(3).map(|(_, p)| format!("“{}”", short(&p.words))).collect();
        let fix = if scale < 0.97 {
            format!(
                "the drawing is {w:.0} wide and shown at {:.0}% of its size: make it at most {:.0} wide, or raise the font-size to {:.0} or more",
                scale * 100.,
                (w * scale).floor(),
                (10. / scale).ceil()
            )
        } else {
            "raise its font-size to 11 or more".to_owned()
        };
        out.push(format!(
            "{} is {least:.1} pt as shown{}; under 10 pt is hard to read: {fix}.",
            if small.len() == 1 {
                name(first)
            } else {
                format!("{} texts ({}{})", small.len(), which.join(", "), if small.len() > 3 { ", …" } else { "" })
            },
            if small.len() == 1 { String::new() } else { " at the smallest".to_owned() }
        ));
    }

    // ----- a colour too close to what is behind it
    let (card, _) = channels(palette.card);
    let dark = luminance(card) < 0.18;
    let scale_colours = {
        let mut fills: Vec<&str> = pieces
            .iter()
            .filter(|p| !p.text)
            .filter_map(|p| p.shape.get("s").and_then(|s| s.get("fill")).and_then(Value::as_str))
            .filter(|f| f.starts_with('#'))
            .collect();
        fills.sort_unstable();
        fills.dedup();
        fills.len() >= 4
    };
    let mut faint = 0;
    for (n, p) in pieces.iter().enumerate().filter(|(_, p)| p.painted && !p.turned && p.opacity > 0.3) {
        let s = p.shape.get("s").unwrap_or(&NULL);
        if p.text {
            if p.kind == "math" {
                continue;
            }
            let point = ((p.b.0 + p.b.2) / 2., (p.tight.1 + p.tight.3) / 2.);
            let Some((under, holder)) = behind(&pieces, n, point, card, palette) else { continue };
            // Each span's own colour, else the text's (ink).
            let base = if p.kind == "label" { p.shape.get("fill").and_then(Value::as_str) } else { s.get("fill").and_then(Value::as_str) }
                .unwrap_or("ink");
            let mut colours: Vec<&str> = p
                .shape
                .get("spans")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|sp| sp.get("t").and_then(Value::as_str).is_some_and(|t| !t.trim().is_empty()))
                .map(|sp| sp.get("fill").and_then(Value::as_str).unwrap_or(base))
                .collect();
            if colours.is_empty() {
                colours.push(base);
            }
            let worst = colours
                .iter()
                .filter_map(|name| paint::color_of(palette, name).map(|c| (name, channels(c))))
                .map(|(name, (rgb, a))| (name, contrast(over(rgb, a * p.opacity, under), under)))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((colour, ratio)) = worst.filter(|(_, ratio)| *ratio < 3.) {
                faint += 1;
                if faint <= 4 {
                    let on = holder.map_or("the figure's card".to_owned(), |i| name(&pieces[i]));
                    out.push(format!(
                        "{} ({colour}{}) on {on} has a contrast of {ratio:.1}:1; under 3:1 text is hard to read: use {}.",
                        name(p),
                        if p.opacity < 0.97 { " at its opacity" } else { "" },
                        if holder.is_some() {
                            "'ink' or 'bg', whichever is further from the fill, or put the text beside the shape"
                        } else {
                            "'ink' or 'muted', or a hue's plain name"
                        }
                    ));
                }
            }
        } else if matches!(p.kind, "rect" | "circle" | "ellipse" | "polygon" | "path" | "line" | "polyline") {
            let fill = paint_of(s, "fill", &["fillOpacity", "fill-opacity"], palette).filter(|(_, a, _)| a * p.opacity >= 0.95);
            let stroke = paint_of(s, "stroke", &["strokeOpacity", "stroke-opacity"], palette)
                .filter(|(_, a, _)| a * p.opacity >= 0.95 && style_number(s, &["width", "stroke-width", "strokeWidth"]).unwrap_or(1.) > 0.);
            // The theme's own quiet colours are meant to sit close to the card.
            let quiet = |key: &str| {
                s.get(key).and_then(Value::as_str).is_some_and(|name| {
                    matches!(name, "raised" | "card" | "bg" | "line" | "edge" | "faint" | "muted") || name.ends_with("-soft")
                })
            };
            // A fill, or a straight line's stroke (its middle is on it; a curve's box's middle needn't be).
            let (mark, key) = match (fill, stroke) {
                (Some(f), _) if !quiet("fill") && !matches!(p.kind, "line" | "polyline") => (f, "fill"),
                (None, Some(st)) if !quiet("stroke") && p.kind == "line" => (st, "stroke"),
                _ => continue,
            };
            // A colour the engine computed: one of a scale's many, or a grey made from the theme's own (a legend's ground).
            let grey = (mark.0.0.max(mark.0.1).max(mark.0.2) - mark.0.0.min(mark.0.1).min(mark.0.2)) < 0.06;
            if mark.2 && (scale_colours || grey) {
                continue;
            }
            let point = ((p.b.0 + p.b.2) / 2., (p.b.1 + p.b.3) / 2.);
            let Some((under, holder)) = behind(&pieces, n, point, card, palette) else { continue };
            // A mark on a ground, not a mark on its neighbour (points of one series lie over each other).
            if holder.is_some_and(|i| area(pieces[i].b) < 3. * area(p.b)) {
                continue;
            }
            let ratio = contrast(mark.0, under);
            // An outline that stands out carries a fill that doesn't.
            let outlined = key == "fill" && stroke.is_some_and(|st| contrast(st.0, under) >= 1.5);
            if ratio < 1.5 && distance(mark.0, under) < 0.12 && !outlined {
                faint += 1;
                if faint <= 4 {
                    let on = holder.map_or("the figure's card".to_owned(), |i| name(&pieces[i]));
                    out.push(format!("{}'s {key} ({}) on {on} has a contrast of {ratio:.1}:1; under 1.5:1 it can't be made out: use a {} shade, or give it an outline.", name(p), s.get(key).and_then(Value::as_str).unwrap_or(""), if dark { "lighter" } else { "darker" }));
                }
            }
        }
    }
    if faint > 4 {
        out.push(format!("{} more colours are as close to what is behind them.", faint - 4));
    }

    // ----- mostly empty: a still drawing with room a smaller figure would take back. A drawing narrower than
    // its column is centred in its card, so a smaller width changes nothing unless the drawing is shown scaled down.
    let content =
        pieces.iter().filter(|p| seen(p)).map(|p| meet(p.clip.map_or(p.b, |c| meet(p.b, c)), drawing)).filter(|b| !empty(*b)).reduce(join);
    if let Some(content) = content.filter(|_| still) {
        let share = area(content) / (w * h);
        if share < 0.35 && w * h > 40_000. {
            let (cw, ch) = (content.2 - content.0, content.3 - content.1);
            let (fit_w, fit_h) = (((cw + 32.) / 10.).ceil() * 10., ((ch + 32.) / 10.).ceil() * 10.);
            let mut to = Vec::new();
            if fit_h < 0.75 * h {
                to.push(format!("height: {fit_h:.0}"));
            }
            if fit_w < 0.7 * w && scale < 0.97 {
                to.push(format!("width: {fit_w:.0}"));
            }
            if !to.is_empty() {
                out.push(format!(
                    "the drawing is mostly empty: what is drawn sits in ({:.0}, {:.0})–({:.0}, {:.0}), {:.0}% of its {w:.0} × {h:.0}. Set {} and move the shapes to fit, or draw larger.",
                    content.0,
                    content.1,
                    content.2,
                    content.3,
                    share * 100.,
                    to.join(" and ")
                ));
            }
        }
    }
    // ----- a 3D scene whose objects fill little of its viewport: small in an empty drawing
    if depth.known {
        for p in pieces.iter().filter(|p| p.kind == "scene3d" && seen(p)) {
            let (vw, vh) = (p.b.2 - p.b.0, p.b.3 - p.b.1);
            if vw * vh < 20_000. {
                continue;
            }
            let Some(objects) = p.shape.get("objects").and_then(Value::as_array).filter(|o| !o.is_empty()) else { continue };
            let fix = "Frame it: f.fit(camera, scene) once it is built, or f.three({ fit: true }) to keep it framed as it changes; or draw it in a smaller viewport (f.render(scene, camera, { x, y, width, height }), a smaller figure).";
            match (depth.coverage)(p.shape) {
                Some([l, t, r, b]) => {
                    // Small both ways: a scene framed on a tall or a wide thing fills one way and is fine.
                    let share = ((r - l) * (b - t)) as f32;
                    if !depth.turned && share < 0.25 && r - l < 0.5 && b - t < 0.5 {
                        out.push(format!(
                            "{} is mostly empty: its {} in {:.0} × {:.0} of it, {} of the viewport. {fix}",
                            name(p),
                            if objects.len() == 1 { "1 object sits".to_owned() } else { format!("{} objects sit", objects.len()) },
                            (r - l) as f32 * vw,
                            (b - t) as f32 * vh,
                            if share < 0.01 { "under 1%".to_owned() } else { format!("{:.0}%", share * 100.) }
                        ));
                    }
                }
                None => out.push(format!(
                    "{} shows nothing: none of its {} object{} is inside the viewport. {fix}",
                    name(p),
                    objects.len(),
                    if objects.len() == 1 { "" } else { "s" }
                )),
            }
        }
    }

    // ----- rounded boxes that touch; a grid of boxes with text placed by hand
    // (Boxes the page placed itself: what a kit, a chart or a scene's label drew is its own affair.)
    let boxes: Vec<(usize, Rect, f32)> = pieces
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.kit && seen(p) && p.clip.is_none())
        .filter_map(|(i, p)| p.raw.map(|(b, rx)| (i, b, rx)))
        .filter(|(_, b, _)| b.2 - b.0 >= 8. && b.3 - b.1 >= 8.)
        .collect();
    let mut blob = false;
    if boxes.len() >= 3 && boxes.len() <= 1500 {
        // Two boxes side by side or one over the other: their facing edges within a hair (apart, or over each other), along most of the shorter one.
        let meets = |a: Rect, b: Rect| -> bool {
            let along = |a0: f32, a1: f32, b0: f32, b1: f32| (a1.min(b1) - a0.max(b0)) >= 0.6 * (a1 - a0).min(b1 - b0);
            let hair = |edge: f32, other: f32| (edge - other).abs() <= 2.5;
            (along(a.1, a.3, b.1, b.3) && (hair(a.2, b.0) || hair(b.2, a.0)))
                || (along(a.0, a.2, b.0, b.2) && (hair(a.3, b.1) || hair(b.3, a.1)))
        };
        let mut touching: Vec<usize> = Vec::new();
        let mut first = None;
        for (k, (i, a, ra)) in boxes.iter().enumerate() {
            for (j, b, rb) in &boxes[k + 1..] {
                if (*ra >= 3. || *rb >= 3.) && meets(*a, *b) {
                    first.get_or_insert((*i, *j));
                    for n in [*i, *j] {
                        if !touching.contains(&n) {
                            touching.push(n);
                        }
                    }
                }
            }
        }
        if let Some((i, j)) = first.filter(|_| touching.len() >= 3) {
            blob = true;
            out.push(format!(
                "{} rounded boxes touch a neighbour ({} and {}, …): corners that are rounded where boxes meet leave notches and doubled borders, so the cells read as one blob. Give boxes that touch rx: 0 (one line between them) or leave a gap between them; f.tensor, f.matrix, f.cells and f.table draw such grids (visual_format topic \"kits\").",
                touching.len(),
                name(&pieces[i]),
                name(&pieces[j]).replacen("the ", "", 1)
            ));
        }
    }
    if !blob && boxes.len() >= 6 && boxes.len() <= 1500 {
        // Boxes of one size, each with a text in it, standing in rows.
        let holds_text = |b: Rect| {
            pieces.iter().any(|t| {
                t.text && seen(t) && {
                    let c = ((t.b.0 + t.b.2) / 2., (t.tight.1 + t.tight.3) / 2.);
                    c.0 >= b.0 && c.0 <= b.2 && c.1 >= b.1 && c.1 <= b.3
                }
            })
        };
        let mut sizes: Vec<((i32, i32), Vec<Rect>)> = Vec::new();
        for (_, b, _) in &boxes {
            let size = ((b.2 - b.0).round() as i32, (b.3 - b.1).round() as i32);
            match sizes.iter_mut().find(|(s, _)| *s == size) {
                Some((_, list)) => list.push(*b),
                None => sizes.push((size, vec![*b])),
            }
        }
        for (size, list) in sizes.iter().filter(|(_, list)| list.len() >= 6) {
            let cells: Vec<Rect> = list.iter().copied().filter(|b| holds_text(*b)).collect();
            if cells.len() < 6 {
                continue;
            }
            let lines = |at: fn(&Rect) -> f32| -> Vec<usize> {
                let mut counts: Vec<(i32, usize)> = Vec::new();
                for b in &cells {
                    let key = at(b).round() as i32;
                    match counts.iter_mut().find(|(k, _)| (*k - key).abs() <= 1) {
                        Some((_, n)) => *n += 1,
                        None => counts.push((key, 1)),
                    }
                }
                counts.into_iter().map(|(_, n)| n).collect()
            };
            let (rows, columns) = (lines(|b| b.1), lines(|b| b.0));
            let grid = rows.iter().filter(|n| **n >= 2).count() >= 2 && columns.iter().filter(|n| **n >= 2).count() >= 2;
            let run = rows.iter().any(|n| *n >= 6) || columns.iter().any(|n| *n >= 6);
            if grid || run {
                out.push(format!(
                    "{} boxes of one size ({} × {}), each with its text, are placed by hand in {}: a kit draws that in one call, with shared lines, values that fit and its axes labelled: f.tensor (an array and its axes), f.matrix, f.cells or f.table (visual_format topic \"kits\").",
                    cells.len(),
                    size.0,
                    size.1,
                    if grid { "a grid" } else { "a row" }
                ));
                break;
            }
        }
    }
    if out.len() > 10 {
        let more = out.len() - 9;
        out.truncate(9);
        out.push(format!("{more} more."));
    }
    out
}
