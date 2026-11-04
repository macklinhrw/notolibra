//! Inline `<svg>` in a chat visual (docs/learn-explainer-format.md →
//! Inline SVG), mimicking SVG 1.1's static shapes: agents draw a static
//! diagram as hand-written SVG by reflex, and the format's shapes already
//! mirror SVG's, so each `<svg>` becomes a figure program drawing the same
//! shapes through `f`, in the theme. Colours written for a light page map
//! to their place in the theme: black text to ink, grey lines to the
//! palette's greys, pale fills to the hues' soft tints.
//!
//! Drawn: `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`,
//! `path`, `text` (its `tspan`s joined), `g` (`translate`, `scale`,
//! `rotate`, `opacity`), presentation attributes and `style`, inherited
//! from `g` as SVG inherits them, and `marker-end` on a line or polyline
//! as an arrow. Anything else (`defs`, gradients, filters, `image`, `use`,
//! `foreignObject`, …) is skipped and named in the notes.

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
    for child in svg.children.borrow().iter() {
        shape(child, &style, &mut body, notes);
    }
    let needs_group = dx != 0. || dy != 0. || (scale - 1.).abs() > 1e-6;
    let body = if needs_group { format!("f.group({{ scale: {scale}, translate: [{}, {}] }}, () => {{\n{body}}});\n", dx * scale, dy * scale) } else { body };
    format!("<script>\nfigure({{ width: {}, height: {} }}, f => {{\n{body}}});\n</script>", width.round(), height.round())
}

/// SVG's inherited presentation attributes, as written.
#[derive(Clone, Default)]
struct Style(BTreeMap<String, String>);

const INHERITED: &[&str] = &["fill", "stroke", "stroke-width", "stroke-dasharray", "stroke-linecap", "stroke-linejoin", "fill-opacity", "stroke-opacity", "font-size", "font-weight", "font-style", "font-family", "text-anchor"];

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
                    if INHERITED.contains(&k.as_str()) || k == "opacity" {
                        s.0.insert(k, v.trim().into());
                    }
                }
            }
        }
        s
    }

    /// The `f` style object for a shape of `role`.
    fn object(&self, role: Role, a: &BTreeMap<String, String>) -> String {
        let mut parts = Vec::new();
        let fill = self.0.get("fill").map(String::as_str).unwrap_or(if role == Role::Line { "none" } else { "black" });
        let stroke = self.0.get("stroke").map(String::as_str).unwrap_or("none");
        let as_text = role == Role::Text;
        parts.push(format!("fill: {}", js(&colour(fill, if as_text { Use::Text } else { Use::Fill }))));
        if role != Role::Text || stroke != "none" {
            parts.push(format!("stroke: {}", js(&colour(stroke, Use::Stroke))));
        }
        let numbers = ["stroke-width", "fill-opacity", "stroke-opacity", "font-size"];
        for key in numbers {
            if let Some(v) = self.0.get(key).and_then(|v| v.trim_end_matches("px").parse::<f64>().ok()) {
                parts.push(format!("'{key}': {v}"));
            }
        }
        for key in ["stroke-dasharray", "stroke-linecap", "stroke-linejoin", "font-weight", "font-style", "text-anchor"] {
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
            let font = if family.contains("mono") || family.contains("courier") || family.contains("menlo") { "mono" } else if family.contains("serif") && !family.contains("sans") { "serif" } else { "sans" };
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

fn shape(node: &Handle, inherited: &Style, out: &mut String, notes: &mut Vec<String>) {
    let Some(name) = tag(node) else { return };
    let a = attrs(node);
    let style = inherited.with(&a);
    let n = |k: &str| num(a.get(k)).unwrap_or(0.);
    let arrow = a.get("marker-end").is_some() || style.0.get("marker-end").is_some();
    match name.as_str() {
        "rect" => out.push_str(&format!("f.rect({}, {}, {}, {}, {});\n", n("x"), n("y"), n("width"), n("height"), style.object(Role::Box, &a))),
        "circle" => out.push_str(&format!("f.circle({}, {}, {}, {});\n", n("cx"), n("cy"), n("r"), style.object(Role::Shape, &a))),
        "ellipse" => out.push_str(&format!("f.ellipse({}, {}, {}, {}, {});\n", n("cx"), n("cy"), n("rx"), n("ry"), style.object(Role::Shape, &a))),
        "line" => {
            let call = if arrow { "f.arrow" } else { "f.line" };
            out.push_str(&format!("{call}({}, {}, {}, {}, {});\n", n("x1"), n("y1"), n("x2"), n("y2"), style.object(Role::Line, &a)));
        }
        "polyline" | "polygon" => {
            let values: Vec<f64> = a.get("points").map(|p| p.split([' ', ',', '\n', '\t']).filter_map(|v| v.trim().parse().ok()).collect()).unwrap_or_default();
            let points: Vec<String> = values.chunks(2).filter(|c| c.len() == 2).map(|c| format!("[{}, {}]", c[0], c[1])).collect();
            let (call, role) = match (name.as_str(), arrow) {
                ("polyline", true) => ("f.polyArrow", Role::Line),
                ("polyline", false) => ("f.polyline", Role::Line),
                _ => ("f.polygon", Role::Shape),
            };
            out.push_str(&format!("{call}([{}], {});\n", points.join(", "), style.object(role, &a)));
        }
        "path" => {
            if arrow {
                notes.push("<path marker-end>: drawn without its arrowhead (use <line> or <polyline> with marker-end for an arrow)".into());
            }
            let role = if style.0.get("fill").is_some_and(|f| f != "none") { Role::Shape } else { Role::Line };
            out.push_str(&format!("f.path({}, {});\n", js(a.get("d").map(String::as_str).unwrap_or("")), style.object(role, &a)));
        }
        "text" => {
            let content = text_of(node).split_whitespace().collect::<Vec<_>>().join(" ");
            out.push_str(&format!("f.text({}, {}, {}, {});\n", n("x"), n("y"), js(&content), style.object(Role::Text, &a)));
        }
        "g" | "a" => {
            let mut t = Vec::new();
            for part in a.get("transform").map(String::as_str).unwrap_or("").split(')') {
                let Some((f, args)) = part.split_once('(') else { continue };
                let args: Vec<f64> = args.split([' ', ',']).filter_map(|v| v.trim().parse().ok()).collect();
                match (f.trim(), args.as_slice()) {
                    ("translate", [x]) => t.push(format!("translate: [{x}, 0]")),
                    ("translate", [x, y, ..]) => t.push(format!("translate: [{x}, {y}]")),
                    ("scale", [s, ..]) => t.push(format!("scale: {s}")),
                    ("rotate", [r, ..]) => t.push(format!("rotate: {r}")),
                    (other, _) => notes.push(format!("transform {other}(…): not drawn (translate, scale and rotate are)")),
                }
            }
            if let Some(o) = a.get("opacity").and_then(|v| v.parse::<f64>().ok()) {
                t.push(format!("opacity: {o}"));
            }
            let mut inner = String::new();
            for child in node.children.borrow().iter() {
                shape(child, &style, &mut inner, notes);
            }
            out.push_str(&format!("f.group({{ {} }}, () => {{\n{inner}}});\n", t.join(", ")));
        }
        "title" | "desc" | "metadata" => {}
        "style" => notes.push("<style> in an svg: not applied (use attributes or style=\"…\" on each shape)".into()),
        other => notes.push(format!("<{other}> in an svg: not drawn (shapes, text and g are)")),
    }
}

/// A colour as SVG takes it, as the palette's name for its role in the
/// theme (a page drawn for a white background, made to fit the theme's).
fn colour(value: &str, role: Use) -> String {
    const PALETTE: &[&str] = &["ink", "muted", "faint", "edge", "line", "bg", "card", "raised", "blue", "green", "red", "cyan", "pink", "violet", "blue-soft", "green-soft", "red-soft", "cyan-soft", "pink-soft", "violet-soft", "none"];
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
            Use::Text => if light < 0.45 || light > 0.85 { "ink" } else { "muted" },
            Use::Stroke => if light < 0.35 { "muted" } else if light < 0.7 { "faint" } else { "edge" },
            Use::Fill => if light > 0.9 { "raised" } else if light > 0.7 { "card" } else if light < 0.3 { "ink" } else { "faint" },
        }
        .into();
    }
    let h = {
        let d = max - min;
        let h = if max == r { ((g - b) / d).rem_euclid(6.) } else if max == g { (b - r) / d + 2. } else { (r - g) / d + 4. };
        h * 60.
    };
    let hues = [("red", 5.), ("green", 130.), ("cyan", 185.), ("blue", 220.), ("violet", 270.), ("pink", 325.)];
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
        ("black", "#000000"), ("white", "#ffffff"), ("gray", "#808080"), ("grey", "#808080"), ("silver", "#c0c0c0"), ("lightgray", "#d3d3d3"), ("lightgrey", "#d3d3d3"), ("darkgray", "#a9a9a9"),
        ("red", "#ff0000"), ("orange", "#ffa500"), ("yellow", "#ffff00"), ("gold", "#ffd700"), ("green", "#008000"), ("lime", "#00ff00"), ("teal", "#008080"), ("navy", "#000080"),
        ("blue", "#0000ff"), ("purple", "#800080"), ("magenta", "#ff00ff"), ("pink", "#ffc0cb"), ("brown", "#a52a2a"), ("steelblue", "#4682b4"), ("tomato", "#ff6347"), ("currentcolor", "#000000"),
    ];
    let v = named.iter().find(|(n, _)| *n == v).map_or(v, |(_, hex)| *hex);
    if let Some(hex) = v.strip_prefix('#') {
        let full: String = if hex.len() == 3 || hex.len() == 4 { hex[..3].chars().flat_map(|c| [c, c]).collect() } else { hex.chars().take(6).collect() };
        let p = |i: usize| u8::from_str_radix(full.get(i..i + 2)?, 16).ok().map(|b| b as f64 / 255.);
        return Some((p(0)?, p(2)?, p(4)?));
    }
    let inner = v.strip_prefix("rgba(").or_else(|| v.strip_prefix("rgb("))?.trim_end_matches(')');
    let parts: Vec<f64> = inner.split([',', ' ', '/']).filter(|s| !s.is_empty()).take(3).filter_map(|s| s.trim_end_matches('%').parse::<f64>().ok().map(|n| if s.ends_with('%') { n / 100. } else { n / 255. })).collect();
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
        assert!(notes.iter().any(|n| n.contains("<defs>")), "{notes:?}");
        // The program is in the format.
        let page = super::super::visual::page(&html, "T");
        assert!(super::super::check(&page).is_empty(), "{:?}", super::super::check(&page));
    }

    #[test]
    fn an_svg_inside_a_figure_keeps_its_caption() {
        let (html, _) = translate("<figure><svg width=\"100\" height=\"50\"><circle cx=\"5\" cy=\"5\" r=\"3\" fill=\"black\"/></svg><figcaption>Dot.</figcaption></figure>");
        assert!(html.starts_with("<figure><script>") && html.contains("f.circle(5, 5, 3, { fill: \"ink\"") && html.ends_with("<figcaption>Dot.</figcaption></figure>"), "{html}");
    }

    #[test]
    fn a_shifted_viewbox_moves_the_drawing() {
        let (html, _) = translate("<svg viewBox=\"-10 -10 100 50\" width=\"200\"><rect x=\"0\" y=\"0\" width=\"10\" height=\"10\"/></svg>");
        assert!(html.contains("figure({ width: 200, height: 100 }") && html.contains("f.group({ scale: 2, translate: [20, 20] }"), "{html}");
    }
}
