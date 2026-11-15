//! Inline `<svg>` in a chat visual (docs/learn-explainer-format.md →
//! Inline SVG), mimicking SVG 1.1's static shapes: agents draw a static
//! diagram as hand-written SVG by reflex, and the format's shapes already
//! mirror SVG's, so each `<svg>` becomes a figure program drawing the same
//! shapes through `f`, in the theme. Colours written for a light page map
//! to their place in the theme: black text to ink, grey lines to the
//! palette's greys, pale fills to the hues' soft tints.
//!
//! Drawn: `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`,
//! `path`, `text` (its `tspan`s joined), `image` (a vault path or a `data:`
//! URL), `use` of a shape with an id, `g`; `transform` in full (`translate`,
//! `scale`, `rotate`, `skewX`, `skewY`, `matrix`, on any element);
//! presentation attributes and `style`, inherited from `g` as SVG inherits
//! them; `linearGradient` and `radialGradient` as a `fill` or `stroke`;
//! `clip-path` naming a `clipPath` of one rect, circle or path; and
//! `marker-end` / `marker-start` as arrowheads. Anything else (filters,
//! patterns, masks, `foreignObject`, `<style>`, …) is skipped and named in
//! the notes.

use html5ever::tendril::TendrilSink as _;
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use std::collections::BTreeMap;

/// `html` with each `<svg>` replaced by a figure program (inside its
/// `<figure>`, or in a new one), and notes on what wasn't drawn.
pub fn translate(html: &str) -> (String, Vec<String>) {
    let lower = html.to_ascii_lowercase();
    let mut out = String::new();
    let mut notes = Vec::new();
    let mut at = 0;
    while let Some(found) = lower[at..].find("<svg") {
        let start = at + found;
        let Some(close) = lower[start..].find("</svg>") else { break };
        let end = start + close + "</svg>".len();
        let before = &lower[..start];
        let inside_figure = before.matches("<figure").count() > before.matches("</figure>").count();
        let program = program(&html[start..end], &mut notes);
        out.push_str(&html[at..start]);
        if inside_figure {
            out.push_str(&program);
        } else {
            out.push_str(&format!("<figure>{program}</figure>"));
        }
        at = end;
    }
    out.push_str(&html[at..]);
    notes.sort();
    notes.dedup();
    (out, notes)
}

fn tag(node: &Handle) -> Option<String> {
    match &node.data {
        NodeData::Element { name, .. } => Some(name.local.to_string()),
        _ => None,
    }
}

fn attrs(node: &Handle) -> BTreeMap<String, String> {
    match &node.data {
        NodeData::Element { attrs, .. } => attrs.borrow().iter().map(|a| (a.name.local.to_string(), a.value.to_string())).collect(),
        _ => BTreeMap::new(),
    }
}

fn find_svg(node: &Handle) -> Option<Handle> {
    if tag(node).as_deref() == Some("svg") {
        return Some(node.clone());
    }
    node.children.borrow().iter().find_map(find_svg)
}

fn num(text: Option<&String>) -> Option<f64> {
    let text = text?.trim().trim_end_matches("px");
    text.parse::<f64>().ok()
}

fn text_of(node: &Handle) -> String {
    let mut out = String::new();
    for child in node.children.borrow().iter() {
        match &child.data {
            NodeData::Text { contents } => out.push_str(&contents.borrow()),
            _ => out.push_str(&format!(" {}", text_of(child))),
        }
    }
    out
}

fn js(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            // A `</script>` in a string would end the program's element.
            '<' => out.push_str("\\u003c"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// One `<svg>` as `<script>figure(...)</script>`.
fn program(markup: &str, notes: &mut Vec<String>) -> String {
    let dom = html5ever::parse_document(RcDom::default(), Default::default()).one(markup);
    let Some(svg) = find_svg(&dom.document) else { return String::new() };
    let a = attrs(&svg);
    let view: Vec<f64> = a.get("viewBox").map(|v| v.split([' ', ',']).filter_map(|n| n.trim().parse().ok()).collect()).unwrap_or_default();
    let (w, h) = (num(a.get("width")), num(a.get("height")));
    // A viewBox drawn at another size scales, as SVG does (uniformly).
    let (width, height, scale, dx, dy) = match view.as_slice() {
        [x, y, vw, vh] if *vw > 0. && *vh > 0. => {
            let scale = match (w, h) {
                (Some(w), _) => w / vw,
                (None, Some(h)) => h / vh,
                (None, None) => 1.,
            };
            (w.unwrap_or(vw * scale), h.unwrap_or(vh * scale), scale, -x, -y)
        }
        _ => (w.unwrap_or(640.), h.unwrap_or(320.), 1., 0., 0.),
    };
    let mut body = String::new();
    let style = Style::default().with(&a);
    let mut defs = Defs::default();
    defs.collect(&svg);
    let paints = defs.paints(notes);
    for child in svg.children.borrow().iter() {
        shape(child, &style, &defs, &mut body, notes, 0);
    }
    let body = format!("{paints}{body}");
    let needs_group = dx != 0. || dy != 0. || (scale - 1.).abs() > 1e-6;
    let body = if needs_group {
        format!("f.group({{ scale: {scale}, translate: [{}, {}] }}, () => {{\n{body}}});\n", dx * scale, dy * scale)
    } else {
        body
    };
    format!("<script>\nfigure({{ width: {}, height: {} }}, f => {{\n{body}}});\n</script>", width.round(), height.round())
}

/// SVG's inherited presentation attributes, as written.
/// The second field: markers the call already draws (`f.arrow`'s head).
#[derive(Clone, Default)]
struct Style(BTreeMap<String, String>, Vec<&'static str>);

const INHERITED: &[&str] = &[
    "fill",
    "stroke",
    "stroke-width",
    "stroke-dasharray",
    "stroke-linecap",
    "stroke-linejoin",
    "fill-opacity",
    "stroke-opacity",
    "font-size",
    "font-weight",
    "font-style",
    "font-family",
    "text-anchor",
    "marker-start",
    "marker-end",
    "image-rendering",
    "dominant-baseline",
];

impl Style {
    /// This element's attributes and `style` over what it inherits.
    fn with(&self, a: &BTreeMap<String, String>) -> Style {
        let mut s = self.clone();
        for key in INHERITED {
            if let Some(v) = a.get(*key) {
                s.0.insert((*key).into(), v.clone());
            }
        }
        if let Some(css) = a.get("style") {
            for decl in css.split(';') {
                if let Some((k, v)) = decl.split_once(':') {
                    let k = k.trim().to_ascii_lowercase();
                    if INHERITED.contains(&k.as_str()) || k == "opacity" || k == "stroke-dashoffset" || k == "letter-spacing" {
                        s.0.insert(k, v.trim().into());
                    }
                }
            }
        }
        s
    }

    /// This element's `keys` (attributes, then `style`), for elements whose attributes aren't inherited ones (a gradient's stop).
    fn with_all(&self, a: &BTreeMap<String, String>, keys: &[&str]) -> Style {
        let mut s = self.clone();
        for key in keys {
            if let Some(v) = a.get(*key) {
                s.0.insert((*key).into(), v.clone());
            }
        }
        for decl in a.get("style").map(String::as_str).unwrap_or("").split(';') {
            if let Some((k, v)) = decl.split_once(':')
                && keys.contains(&k.trim())
            {
                s.0.insert(k.trim().into(), v.trim().into());
            }
        }
        s
    }

    /// This style for a call that draws `markers` itself.
    fn drawing(&self, markers: &[&'static str]) -> Style {
        Style(self.0.clone(), markers.to_vec())
    }

    /// The `f` style object for a shape of `role`.
    fn object(&self, role: Role, a: &BTreeMap<String, String>, defs: &Defs) -> String {
        let mut parts = Vec::new();
        let fill = self.0.get("fill").map(String::as_str).unwrap_or(if role == Role::Line { "none" } else { "black" });
        let stroke = self.0.get("stroke").map(String::as_str).unwrap_or("none");
        let as_text = role == Role::Text;
        // A gradient by its `url(#id)` is the paint made for it; a colour is the palette's name for its role.
        let paint = |value: &str, role: Use| match url_id(value) {
            Some(id) => defs
                .gradients
                .iter()
                .position(|(name, _)| *name == id)
                .map_or_else(|| js(if role == Use::Fill { "raised" } else { "ink" }), |i| format!("paint{i}")),
            None => js(&colour(value, role)),
        };
        parts.push(format!("fill: {}", paint(fill, if as_text { Use::Text } else { Use::Fill })));
        if role != Role::Text || stroke != "none" {
            parts.push(format!("stroke: {}", paint(stroke, Use::Stroke)));
        }
        let numbers = ["stroke-width", "fill-opacity", "stroke-opacity", "font-size"];
        for key in numbers {
            if let Some(v) = self.0.get(key).and_then(|v| v.trim_end_matches("px").parse::<f64>().ok()) {
                parts.push(format!("'{key}': {v}"));
            }
        }
        for key in ["stroke-dashoffset", "letter-spacing"] {
            if let Some(v) = a.get(key).or(self.0.get(key)).and_then(|v| v.trim_end_matches("px").parse::<f64>().ok()) {
                parts.push(format!("'{key}': {v}"));
            }
        }
        if role == Role::Line {
            // Arrowheads are the format's own: any marker is an arrow.
            for key in ["marker-start", "marker-end"] {
                if a.get(key).or(self.0.get(key)).is_some_and(|v| v != "none") && !self.1.contains(&key) {
                    parts.push(format!("'{key}': 'arrow'"));
                }
            }
        }
        if a.get("image-rendering").or(self.0.get("image-rendering")).is_some_and(|v| v == "pixelated" || v == "crisp-edges") {
            parts.push("'image-rendering': 'pixelated'".into());
        }
        for key in
            ["stroke-dasharray", "stroke-linecap", "stroke-linejoin", "font-weight", "font-style", "text-anchor", "dominant-baseline"]
        {
            if let Some(v) = self.0.get(key) {
                parts.push(format!("'{key}': {}", js(v)));
            }
        }
        if let Some(v) = a.get("opacity").or(self.0.get("opacity")).and_then(|v| v.parse::<f64>().ok()) {
            parts.push(format!("opacity: {v}"));
        }
        if let Some(rx) = num(a.get("rx")) {
            parts.push(format!("rx: {rx}"));
        } else if role == Role::Box {
            parts.push("rx: 0".into());
        }
        if as_text {
            let family = self.0.get("font-family").map(|f| f.to_ascii_lowercase()).unwrap_or_default();
            let font = if family.contains("mono") || family.contains("courier") || family.contains("menlo") {
                "mono"
            } else if family.contains("serif") && !family.contains("sans") {
                "serif"
            } else {
                "sans"
            };
            parts.push(format!("'font-family': '{font}'"));
        }
        format!("{{ {} }}", parts.join(", "))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Box,
    Shape,
    Line,
    Text,
}

#[derive(Clone, Copy, PartialEq)]
enum Use {
    Fill,
    Stroke,
    Text,
}

/// `url(#id)` (quoted or not): the id.
fn url_id(value: &str) -> Option<&str> {
    let inner = value.trim().strip_prefix("url(")?.trim_end_matches(')').trim().trim_matches(['"', '\'']);
    inner.strip_prefix('#')
}

/// A number or a percentage (`50%` is 0.5).
fn fraction(text: Option<&String>) -> Option<f64> {
    let text = text?.trim();
    match text.strip_suffix('%') {
        Some(percent) => percent.trim().parse::<f64>().ok().map(|n| n / 100.),
        None => text.parse().ok(),
    }
}

/// What an svg defines by id: gradients (in the order found: the program's
/// `paint0`, `paint1`, …), clip paths, and every other element with an id
/// (for `use`).
#[derive(Default)]
struct Defs {
    gradients: Vec<(String, Handle)>,
    clips: BTreeMap<String, Handle>,
    ids: BTreeMap<String, Handle>,
}

impl Defs {
    fn collect(&mut self, node: &Handle) {
        for child in node.children.borrow().iter() {
            let Some(name) = tag(child) else { continue };
            if let Some(id) = attrs(child).get("id").cloned() {
                match name.to_ascii_lowercase().as_str() {
                    "lineargradient" | "radialgradient" => self.gradients.push((id, child.clone())),
                    "clippath" => {
                        self.clips.insert(id, child.clone());
                    }
                    _ => {
                        self.ids.insert(id, child.clone());
                    }
                }
            }
            self.collect(child);
        }
    }

    /// `const paintN = f.linearGradient({…});` for each gradient.
    fn paints(&self, notes: &mut Vec<String>) -> String {
        let mut out = String::new();
        for (i, (_, node)) in self.gradients.iter().enumerate() {
            let a = attrs(node);
            let radial = tag(node).is_some_and(|t| t.eq_ignore_ascii_case("radialgradient"));
            let mut parts = Vec::new();
            let keys: &[&str] = if radial { &["cx", "cy", "r"] } else { &["x1", "y1", "x2", "y2"] };
            for key in keys {
                if let Some(v) = fraction(a.get(*key)) {
                    parts.push(format!("{key}: {v}"));
                }
            }
            if a.get("gradientunits").or(a.get("gradientUnits")).is_some_and(|u| u == "userSpaceOnUse") {
                parts.push("units: 'userSpaceOnUse'".into());
            }
            if a.contains_key("gradienttransform") || a.contains_key("gradientTransform") {
                notes.push("gradientTransform: not applied (give the gradient its own x1, y1, x2, y2)".into());
            }
            let mut stops = Vec::new();
            for stop in node.children.borrow().iter().filter(|c| tag(c).as_deref() == Some("stop")) {
                let style = Style::default().with_all(&attrs(stop), &["stop-color", "stop-opacity", "offset"]);
                let name = colour(style.0.get("stop-color").map(String::as_str).unwrap_or("black"), Use::Fill);
                let opacity = style.0.get("stop-opacity").and_then(|o| o.parse::<f64>().ok()).unwrap_or(1.);
                let name = if name == "none" {
                    "ink/0".to_owned()
                } else if opacity < 1. {
                    // A tint's own opacity folds into the stop's.
                    let (base, own) = name.strip_suffix("-soft").map_or((name.as_str(), 1.), |b| (b, 0.16));
                    format!("{base}/{}", (opacity * own * 100.).round())
                } else {
                    name
                };
                stops.push((fraction(style.0.get("offset")).unwrap_or(0.).clamp(0., 1.), name));
            }
            if stops.len() < 2 {
                // One colour, or none: SVG paints the last stop flat.
                let only = stops.first().map_or_else(|| "raised".to_owned(), |s| s.1.clone());
                stops = vec![(0., only.clone()), (1., only)];
            }
            let stops: Vec<String> = stops.iter().map(|(at, name)| format!("[{at}, {}]", js(name))).collect();
            parts.push(format!("stops: [{}]", stops.join(", ")));
            out.push_str(&format!(
                "const paint{i} = f.{}Gradient({{ {} }});\n",
                if radial { "radial" } else { "linear" },
                parts.join(", ")
            ));
        }
        out
    }

    /// The `clip` of `f.group` for a `clip-path`: the clip path's one shape.
    fn clip(&self, value: &str, notes: &mut Vec<String>) -> Option<String> {
        let node = self.clips.get(url_id(value)?)?;
        let a = attrs(node);
        if a.get("clippathunits").or(a.get("clipPathUnits")).is_some_and(|u| u == "objectBoundingBox") {
            notes.push("clipPathUnits=\"objectBoundingBox\": not drawn (give the clip its own coordinates)".into());
            return None;
        }
        let shapes: Vec<Handle> = node.children.borrow().iter().filter(|c| tag(c).is_some()).cloned().collect();
        if shapes.len() > 1 {
            notes.push("<clipPath> with several shapes: clipped to the first (a clip is one rect, circle or path)".into());
        }
        let first = shapes.first()?;
        let c = attrs(first);
        let n = |k: &str| num(c.get(k)).unwrap_or(0.);
        Some(match tag(first)?.as_str() {
            "rect" => format!("{{ rect: [{}, {}, {}, {}, {}] }}", n("x"), n("y"), n("width"), n("height"), n("rx")),
            "circle" => format!("{{ circle: [{}, {}, {}] }}", n("cx"), n("cy"), n("r")),
            "ellipse" => {
                let (cx, cy, rx, ry) = (n("cx"), n("cy"), n("rx"), n("ry"));
                format!(
                    "{{ path: {} }}",
                    js(&format!("M{},{}A{rx},{ry} 0 1 0 {},{}A{rx},{ry} 0 1 0 {},{}Z", cx - rx, cy, cx + rx, cy, cx - rx, cy))
                )
            }
            "polygon" => {
                let values: Vec<f64> = c
                    .get("points")
                    .map(|p| p.split([' ', ',', '\n', '\t']).filter_map(|v| v.trim().parse().ok()).collect())
                    .unwrap_or_default();
                let d: String = values
                    .chunks(2)
                    .filter(|p| p.len() == 2)
                    .enumerate()
                    .map(|(i, p)| format!("{}{},{}", if i == 0 { 'M' } else { 'L' }, p[0], p[1]))
                    .collect();
                format!("{{ path: {} }}", js(&format!("{d}Z")))
            }
            "path" => format!("{{ path: {} }}", js(c.get("d").map(String::as_str).unwrap_or(""))),
            other => {
                notes.push(format!("<clipPath> of <{other}>: not drawn (a clip is one rect, circle or path)"));
                return None;
            }
        })
    }
}

type Matrix = [f64; 6];

/// `m · n` (n applied first), as SVG's `matrix(a b c d e f)`.
fn multiply(m: Matrix, n: Matrix) -> Matrix {
    [
        m[0] * n[0] + m[2] * n[1],
        m[1] * n[0] + m[3] * n[1],
        m[0] * n[2] + m[2] * n[3],
        m[1] * n[2] + m[3] * n[3],
        m[0] * n[4] + m[2] * n[5] + m[4],
        m[1] * n[4] + m[3] * n[5] + m[5],
    ]
}

/// A `transform` attribute as `f.group`'s keys: its own names when the list
/// is one the group applies in the same order (translate, scale, rotate,
/// skewX, each once), else the whole list as one `matrix`.
fn transform(value: &str, notes: &mut Vec<String>) -> Vec<String> {
    let mut list: Vec<(String, Vec<f64>)> = Vec::new();
    for part in value.split(')') {
        let Some((f, args)) = part.split_once('(') else { continue };
        let name = f.trim().trim_start_matches(',').trim().to_owned();
        list.push((name, args.split([' ', ',']).filter_map(|v| v.trim().parse().ok()).collect()));
    }
    const ORDER: [&str; 4] = ["translate", "scale", "rotate", "skewX"];
    let places: Vec<Option<usize>> = list.iter().map(|(name, _)| ORDER.iter().position(|o| o == name)).collect();
    let in_order = places.iter().all(Option::is_some) && places.windows(2).all(|w| w[0] < w[1]);
    if in_order {
        return list
            .iter()
            .filter_map(|(name, args)| {
                Some(match (name.as_str(), args.as_slice()) {
                    ("translate", [x]) => format!("translate: [{x}, 0]"),
                    ("translate", [x, y, ..]) => format!("translate: [{x}, {y}]"),
                    ("scale", [s]) => format!("scale: {s}"),
                    ("scale", [x, y, ..]) => format!("scale: [{x}, {y}]"),
                    ("rotate", [r]) | ("rotate", [r, _]) => format!("rotate: {r}"),
                    ("rotate", [r, cx, cy, ..]) => format!("rotate: [{r}, {cx}, {cy}]"),
                    ("skewX", [k, ..]) => format!("skewX: {k}"),
                    _ => return None,
                })
            })
            .collect();
    }
    let mut m: Matrix = [1., 0., 0., 1., 0., 0.];
    for (name, args) in &list {
        let step: Matrix = match (name.as_str(), args.as_slice()) {
            ("translate", [x]) => [1., 0., 0., 1., *x, 0.],
            ("translate", [x, y, ..]) => [1., 0., 0., 1., *x, *y],
            ("scale", [s]) => [*s, 0., 0., *s, 0., 0.],
            ("scale", [x, y, ..]) => [*x, 0., 0., *y, 0., 0.],
            ("rotate", [r, rest @ ..]) => {
                let (sin, cos) = r.to_radians().sin_cos();
                let turn = [cos, sin, -sin, cos, 0., 0.];
                match rest {
                    [cx, cy, ..] => multiply(multiply([1., 0., 0., 1., *cx, *cy], turn), [1., 0., 0., 1., -cx, -cy]),
                    _ => turn,
                }
            }
            ("skewX", [k, ..]) => [1., 0., k.to_radians().tan(), 1., 0., 0.],
            ("skewY", [k, ..]) => [1., k.to_radians().tan(), 0., 1., 0., 0.],
            ("matrix", [a, b, c, d, e, f, ..]) => [*a, *b, *c, *d, *e, *f],
            (other, _) => {
                notes.push(format!("transform {other}(…): not drawn (translate, scale, rotate, skewX, skewY and matrix are)"));
                continue;
            }
        };
        m = multiply(m, step);
    }
    let r = |v: f64| (v * 1e6).round() / 1e6;
    vec![format!("matrix: [{}, {}, {}, {}, {}, {}]", r(m[0]), r(m[1]), r(m[2]), r(m[3]), r(m[4]), r(m[5]))]
}

/// How deep `use` may follow `use` (a reference to itself draws nothing more).
const USE_DEPTH: usize = 8;

fn shape(node: &Handle, inherited: &Style, defs: &Defs, out: &mut String, notes: &mut Vec<String>, depth: usize) {
    let Some(written) = tag(node) else { return };
    // SVG's own spelling (linearGradient, clipPath) or an HTML parser's.
    let name = written.to_ascii_lowercase();
    let a = attrs(node);
    let style = inherited.with(&a);
    let n = |k: &str| num(a.get(k)).unwrap_or(0.);
    let has_marker = |key: &str| a.get(key).or(style.0.get(key)).is_some_and(|v| v != "none");
    let arrow = has_marker("marker-end");
    let drawn = matches!(
        name.as_str(),
        "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "path" | "text" | "image" | "use" | "g" | "a" | "svg"
    );
    // A transform, a clip or (on a group) an opacity wraps what the element draws in a group.
    let group = matches!(name.as_str(), "g" | "a" | "svg" | "use");
    let mut keys = if drawn { a.get("transform").map(|t| transform(t, notes)).unwrap_or_default() } else { Vec::new() };
    if name == "use" && (a.contains_key("x") || a.contains_key("y")) {
        // SVG appends translate(x, y) to a use's transform.
        keys = match a.get("transform") {
            Some(t) => transform(&format!("{t} translate({}, {})", n("x"), n("y")), notes),
            None => vec![format!("translate: [{}, {}]", n("x"), n("y"))],
        };
    }
    if group && let Some(o) = a.get("opacity").and_then(|v| v.parse::<f64>().ok()) {
        keys.push(format!("opacity: {o}"));
    }
    if drawn && let Some(clip) = a.get("clip-path").and_then(|c| defs.clip(c, notes)) {
        keys.push(format!("clip: {clip}"));
    }
    let wrapped = group || !keys.is_empty();
    let mut inner = String::new();
    {
        let out = if wrapped { &mut inner } else { &mut *out };
        match name.as_str() {
            "rect" => out.push_str(&format!(
                "f.rect({}, {}, {}, {}, {});\n",
                n("x"),
                n("y"),
                n("width"),
                n("height"),
                style.object(Role::Box, &a, defs)
            )),
            "circle" => {
                out.push_str(&format!("f.circle({}, {}, {}, {});\n", n("cx"), n("cy"), n("r"), style.object(Role::Shape, &a, defs)))
            }
            "ellipse" => out.push_str(&format!(
                "f.ellipse({}, {}, {}, {}, {});\n",
                n("cx"),
                n("cy"),
                n("rx"),
                n("ry"),
                style.object(Role::Shape, &a, defs)
            )),
            "line" => {
                // An end marker is f.arrow's head (as before the format had markers).
                let call = if arrow { "f.arrow" } else { "f.line" };
                out.push_str(&format!(
                    "{call}({}, {}, {}, {}, {});\n",
                    n("x1"),
                    n("y1"),
                    n("x2"),
                    n("y2"),
                    style.drawing(if arrow { &["marker-end"] } else { &[] }).object(Role::Line, &a, defs)
                ));
            }
            "polyline" | "polygon" => {
                let values: Vec<f64> = a
                    .get("points")
                    .map(|p| p.split([' ', ',', '\n', '\t']).filter_map(|v| v.trim().parse().ok()).collect())
                    .unwrap_or_default();
                let points: Vec<String> = values.chunks(2).filter(|c| c.len() == 2).map(|c| format!("[{}, {}]", c[0], c[1])).collect();
                let (call, role) = match (name.as_str(), arrow) {
                    ("polyline", true) => ("f.polyArrow", Role::Line),
                    ("polyline", false) => ("f.polyline", Role::Line),
                    _ => ("f.polygon", Role::Shape),
                };
                let style = style.drawing(if call == "f.polyArrow" {
                    &["marker-end"]
                } else if role == Role::Shape {
                    &["marker-end", "marker-start"]
                } else {
                    &[]
                });
                out.push_str(&format!("{call}([{}], {});\n", points.join(", "), style.object(role, &a, defs)));
            }
            "path" => {
                let filled = style.0.get("fill").is_some_and(|f| f != "none");
                // A path with a marker is a line with arrowheads, whatever it would fill.
                let mut object = style.object(Role::Line, &a, defs);
                if filled && !arrow && !has_marker("marker-start") {
                    object = style.object(Role::Shape, &a, defs);
                }
                out.push_str(&format!("f.path({}, {});\n", js(a.get("d").map(String::as_str).unwrap_or("")), object));
            }
            "text" => {
                let content = text_of(node).split_whitespace().collect::<Vec<_>>().join(" ");
                out.push_str(&format!("f.text({}, {}, {}, {});\n", n("x"), n("y"), js(&content), style.object(Role::Text, &a, defs)));
            }
            "image" => {
                let src = a.get("href").or(a.get("xlink:href")).map(String::as_str).unwrap_or("");
                if src.starts_with("http:") || src.starts_with("https:") || src.starts_with("//") || src.is_empty() {
                    notes.push("<image> from the network: not drawn (a picture is a vault path or a data: URL)".into());
                } else {
                    let mut parts = Vec::new();
                    if let Some(o) = a.get("opacity").or(style.0.get("opacity")).and_then(|v| v.parse::<f64>().ok()) {
                        parts.push(format!("opacity: {o}"));
                    }
                    if a.get("image-rendering").or(style.0.get("image-rendering")).is_some_and(|v| v == "pixelated" || v == "crisp-edges") {
                        parts.push("'image-rendering': 'pixelated'".into());
                    }
                    out.push_str(&format!(
                        "f.image({}, {}, {}, {}, {}, {{ {} }});\n",
                        n("x"),
                        n("y"),
                        n("width"),
                        n("height"),
                        js(src),
                        parts.join(", ")
                    ));
                }
            }
            "use" => {
                let target = a.get("href").or(a.get("xlink:href")).and_then(|h| h.strip_prefix('#')).and_then(|id| defs.ids.get(id));
                match target {
                    // A symbol draws only where it's used: its content.
                    Some(target) if depth < USE_DEPTH && tag(target).as_deref() == Some("symbol") => {
                        for child in target.children.borrow().iter() {
                            shape(child, &style, defs, out, notes, depth + 1);
                        }
                    }
                    Some(target) if depth < USE_DEPTH => shape(target, &style, defs, out, notes, depth + 1),
                    Some(_) => {}
                    None => notes.push("<use> of an id the svg doesn't have: not drawn".into()),
                }
            }
            "g" | "a" | "svg" => {
                for child in node.children.borrow().iter() {
                    shape(child, &style, defs, out, notes, depth);
                }
            }
            // What `defs` holds is drawn where it's used (a gradient as a paint, a clip path on its group, a shape by `use`).
            "defs" | "symbol" | "lineargradient" | "radialgradient" | "clippath" | "marker" | "stop" | "title" | "desc" | "metadata" => {}
            "style" => notes.push("<style> in an svg: not applied (use attributes or style=\"…\" on each shape)".into()),
            "filter" => notes.push("<filter> in an svg: not drawn (the format has no blur or glow; shadow: true is its one shadow)".into()),
            _ => notes.push(format!("<{written}> in an svg: not drawn (shapes, text, image, use and g are)")),
        }
    }
    if a.contains_key("filter") || style.0.get("filter").is_some() {
        notes.push("filter=\"…\": not applied (the format has no blur or glow)".into());
    }
    if ["fill", "stroke"]
        .iter()
        .filter_map(|k| a.get(*k))
        .filter_map(|v| url_id(v))
        .any(|id| !defs.gradients.iter().any(|(name, _)| name == id))
    {
        notes.push("a fill or stroke naming a pattern or an id the svg doesn't have: drawn plain (gradients are drawn)".into());
    }
    if wrapped {
        out.push_str(&format!("f.group({{ {} }}, () => {{\n{inner}}});\n", keys.join(", ")));
    }
}

/// A colour as SVG takes it, as the palette's name for its role in the
/// theme (a page drawn for a white background, made to fit the theme's).
fn colour(value: &str, role: Use) -> String {
    const PALETTE: &[&str] = &[
        "ink",
        "muted",
        "faint",
        "edge",
        "line",
        "bg",
        "card",
        "raised",
        "blue",
        "green",
        "red",
        "cyan",
        "pink",
        "violet",
        "orange",
        "yellow",
        "blue-soft",
        "green-soft",
        "red-soft",
        "cyan-soft",
        "pink-soft",
        "violet-soft",
        "orange-soft",
        "yellow-soft",
        "none",
    ];
    let v = value.trim().to_ascii_lowercase();
    if PALETTE.contains(&v.as_str()) {
        return v;
    }
    if v == "transparent" {
        return "none".into();
    }
    let Some((r, g, b)) = rgb(&v) else { return if role == Use::Fill { "raised".into() } else { "ink".into() } };
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let light = (max + min) / 2.;
    let sat = if max == min { 0. } else { (max - min) / (1. - (2. * light - 1.).abs()).max(1e-6) };
    if sat < 0.15 || max - min < 0.08 {
        return match role {
            Use::Text => {
                if light < 0.45 || light > 0.85 {
                    "ink"
                } else {
                    "muted"
                }
            }
            Use::Stroke => {
                if light < 0.35 {
                    "muted"
                } else if light < 0.7 {
                    "faint"
                } else {
                    "edge"
                }
            }
            Use::Fill => {
                if light > 0.9 {
                    "raised"
                } else if light > 0.7 {
                    "card"
                } else if light < 0.3 {
                    "ink"
                } else {
                    "faint"
                }
            }
        }
        .into();
    }
    let h = {
        let d = max - min;
        let h = if max == r {
            ((g - b) / d).rem_euclid(6.)
        } else if max == g {
            (b - r) / d + 2.
        } else {
            (r - g) / d + 4.
        };
        h * 60.
    };
    let hues =
        [("red", 2.), ("orange", 30.), ("yellow", 52.), ("green", 130.), ("cyan", 185.), ("blue", 220.), ("violet", 270.), ("pink", 325.)];
    let hue = hues.iter().min_by(|x, y| {
        let d = |a: f64| (h - a).abs().min(360. - (h - a).abs());
        d(x.1).total_cmp(&d(y.1))
    });
    let hue = hue.map_or("blue", |h| h.0);
    if role == Use::Fill && light > 0.75 { format!("{hue}-soft") } else { hue.into() }
}

/// `#rgb`, `#rrggbb`, `rgb()`/`rgba()` and CSS's common names, as 0–1.
fn rgb(v: &str) -> Option<(f64, f64, f64)> {
    let named = [
        ("black", "#000000"),
        ("white", "#ffffff"),
        ("gray", "#808080"),
        ("grey", "#808080"),
        ("silver", "#c0c0c0"),
        ("lightgray", "#d3d3d3"),
        ("lightgrey", "#d3d3d3"),
        ("darkgray", "#a9a9a9"),
        ("red", "#ff0000"),
        ("orange", "#ffa500"),
        ("yellow", "#ffff00"),
        ("gold", "#ffd700"),
        ("green", "#008000"),
        ("lime", "#00ff00"),
        ("teal", "#008080"),
        ("navy", "#000080"),
        ("blue", "#0000ff"),
        ("purple", "#800080"),
        ("magenta", "#ff00ff"),
        ("pink", "#ffc0cb"),
        ("brown", "#a52a2a"),
        ("steelblue", "#4682b4"),
        ("tomato", "#ff6347"),
        ("currentcolor", "#000000"),
    ];
    let v = named.iter().find(|(n, _)| *n == v).map_or(v, |(_, hex)| *hex);
    if let Some(hex) = v.strip_prefix('#') {
        let full: String =
            if hex.len() == 3 || hex.len() == 4 { hex[..3].chars().flat_map(|c| [c, c]).collect() } else { hex.chars().take(6).collect() };
        let p = |i: usize| u8::from_str_radix(full.get(i..i + 2)?, 16).ok().map(|b| b as f64 / 255.);
        return Some((p(0)?, p(2)?, p(4)?));
    }
    let inner = v.strip_prefix("rgba(").or_else(|| v.strip_prefix("rgb("))?.trim_end_matches(')');
    let parts: Vec<f64> = inner
        .split([',', ' ', '/'])
        .filter(|s| !s.is_empty())
        .take(3)
        .filter_map(|s| s.trim_end_matches('%').parse::<f64>().ok().map(|n| if s.ends_with('%') { n / 100. } else { n / 255. }))
        .collect();
    (parts.len() == 3).then(|| (parts[0], parts[1], parts[2]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIAGRAM: &str = r##"<p>Before.</p><svg viewBox="0 0 400 120" width="400" height="120"><g fill="none" stroke="#333"><rect x="10" y="20" width="120" height="60" rx="8" fill="#dbeafe" stroke="#2563eb"/><line x1="130" y1="50" x2="260" y2="50" marker-end="url(#a)"/></g><text x="70" y="55" text-anchor="middle" font-family="Helvetica" fill="#111">input</text><defs><marker id="a"/></defs></svg>"##;

    #[test]
    fn an_svg_becomes_a_figure_program_in_the_theme() {
        let (html, notes) = translate(DIAGRAM);
        assert!(html.starts_with("<p>Before.</p><figure><script>\nfigure({ width: 400, height: 120 }"), "{html}");
        assert!(html.contains("f.rect(10, 20, 120, 60, { fill: \"blue-soft\", stroke: \"blue\""), "{html}");
        assert!(html.contains("f.arrow(130, 50, 260, 50, { fill: \"none\", stroke: \"muted\""), "{html}");
        assert!(html.contains("f.text(70, 55, \"input\", { fill: \"ink\""), "{html}");
        assert!(html.contains("'text-anchor': \"middle\"") && html.contains("'font-family': 'sans'"), "{html}");
        assert_eq!(notes, Vec::<String>::new(), "defs holding a marker is nothing to report");
        // The program is in the format.
        let page = super::super::visual::page(&html, "T");
        assert!(super::super::check(&page).is_empty(), "{:?}", super::super::check(&page));
    }

    #[test]
    fn an_svg_inside_a_figure_keeps_its_caption() {
        let (html, _) = translate(
            "<figure><svg width=\"100\" height=\"50\"><circle cx=\"5\" cy=\"5\" r=\"3\" fill=\"black\"/></svg><figcaption>Dot.</figcaption></figure>",
        );
        assert!(
            html.starts_with("<figure><script>")
                && html.contains("f.circle(5, 5, 3, { fill: \"ink\"")
                && html.ends_with("<figcaption>Dot.</figcaption></figure>"),
            "{html}"
        );
    }

    #[test]
    fn gradients_clips_use_images_and_transforms_are_drawn() {
        let svg = r##"<svg width="300" height="200" xmlns:xlink="http://www.w3.org/1999/xlink">
<defs>
  <linearGradient id="sky" x1="0%" y1="0%" x2="0%" y2="100%"><stop offset="0%" stop-color="#2563eb"/><stop offset="100%" style="stop-color:#7c3aed;stop-opacity:0.25"/></linearGradient>
  <radialGradient id="sun" cx="0.5" cy="0.5" r="0.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="yellow"/><stop offset="1" stop-color="orange"/></radialGradient>
  <clipPath id="round"><circle cx="50" cy="50" r="40"/></clipPath>
  <clipPath id="box"><rect x="0" y="0" width="20" height="10" rx="2"/></clipPath>
  <circle id="dot" r="4" fill="#dc2626"/>
  <symbol id="mark"><rect width="6" height="6"/></symbol>
  <filter id="blur"><feGaussianBlur stdDeviation="3"/></filter>
</defs>
<rect x="0" y="0" width="100" height="100" fill="url(#sky)" clip-path="url(#round)"/>
<circle cx="200" cy="60" r="30" fill="url('#sun')" stroke="url(#missing)"/>
<use href="#dot" x="10" y="20"/><use xlink:href="#mark" transform="scale(2)" x="5"/>
<g transform="matrix(1 0 0 1 30 40) skewX(10)" clip-path="url(#box)"><rect width="10" height="10" filter="url(#blur)"/></g>
<rect width="5" height="5" transform="rotate(30 10 10)"/>
<g transform="rotate(30) translate(5, 6)"><circle r="1"/></g>
<image href="data:image/png;base64,AAAA" x="1" y="2" width="30" height="40" image-rendering="pixelated"/>
<image xlink:href="Pictures/cat.png" width="8" height="8"/><image href="https://example.com/a.png" width="8" height="8"/>
<path d="M0,0 C10,0 20,10 30,10" stroke="#111" fill="none" marker-end="url(#a)" marker-start="url(#a)"/>
<line x1="0" y1="0" x2="9" y2="9" stroke="black" marker-start="url(#a)" stroke-dashoffset="3"/>
</svg>"##;
        let (html, notes) = translate(svg);
        let has = |s: &str| assert!(html.contains(s), "{s}\nin\n{html}");
        has("const paint0 = f.linearGradient({ x1: 0, y1: 0, x2: 0, y2: 1, stops: [[0, \"blue\"], [1, \"violet/25\"]] });");
        has(
            "const paint1 = f.radialGradient({ cx: 0.5, cy: 0.5, r: 0.5, units: 'userSpaceOnUse', stops: [[0, \"yellow\"], [1, \"orange\"]] });",
        );
        has("f.group({ clip: { circle: [50, 50, 40] } }, () => {\nf.rect(0, 0, 100, 100, { fill: paint0,");
        has("f.circle(200, 60, 30, { fill: paint1, stroke: \"ink\"");
        has("f.group({ translate: [10, 20] }, () => {\nf.circle(0, 0, 4, { fill: \"red\"");
        has("f.group({ matrix: [2, 0, 0, 2, 10, 0] }, () => {\nf.rect(0, 0, 6, 6,");
        has("f.group({ matrix: [1, 0, 0.176327, 1, 30, 40], clip: { rect: [0, 0, 20, 10, 2] } }, () => {");
        has("f.group({ rotate: [30, 10, 10] }, () => {\nf.rect(0, 0, 5, 5,");
        has("f.group({ matrix: [0.866025, 0.5, -0.5, 0.866025, 1.330127, 7.696152] }, () => {");
        has("f.image(1, 2, 30, 40, \"data:image/png;base64,AAAA\", { 'image-rendering': 'pixelated' });");
        has("f.image(0, 0, 8, 8, \"Pictures/cat.png\", {  });");
        has("f.path(\"M0,0 C10,0 20,10 30,10\", { fill: \"none\", stroke: \"muted\", 'marker-start': 'arrow', 'marker-end': 'arrow' });");
        has("f.line(0, 0, 9, 9, { fill: \"none\", stroke: \"muted\", 'stroke-dashoffset': 3, 'marker-start': 'arrow' });");
        assert_eq!(html.matches("f.circle(0, 0, 4").count(), 1, "a shape in defs draws only where it's used: {html}");
        assert_eq!(html.matches("f.rect(0, 0, 6, 6").count(), 1, "{html}");
        let noted = |s: &str| assert!(notes.iter().any(|n| n.contains(s)), "{s} in {notes:?}");
        noted("filter=\"…\": not applied");
        noted("<image> from the network");
        noted("a fill or stroke naming a pattern or an id the svg doesn't have");
        assert!(
            !notes.iter().any(|n| n.contains("<defs>")
                || n.contains("Gradient>")
                || n.contains("<use>")
                || n.contains("<clipPath>")
                || n.contains("<image> in")),
            "{notes:?}"
        );
        // The program is in the format.
        let page = super::super::visual::page(&html, "T");
        assert!(super::super::check(&page).is_empty(), "{:?}", super::super::check(&page));
    }

    #[test]
    fn a_shifted_viewbox_moves_the_drawing() {
        let (html, _) = translate("<svg viewBox=\"-10 -10 100 50\" width=\"200\"><rect x=\"0\" y=\"0\" width=\"10\" height=\"10\"/></svg>");
        assert!(
            html.contains("figure({ width: 200, height: 100 }") && html.contains("f.group({ scale: 2, translate: [20, 20] }"),
            "{html}"
        );
    }
}
