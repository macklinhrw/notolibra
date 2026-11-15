//! SVG export from the same paint operations the canvas uses (`src/drawings/svg.ts`):
//! one group per shape with its transform and opacity, frames clipping their
//! contents through `clipPath`s, hatch fills as shared patterns, text as
//! `tspan`s naming the drawing fonts, and images as data URLs the caller supplies.

use crate::layout::Font;
use crate::model::{Palette, Shape, ShapeKind};
use crate::paint::{Paint, PaintOp, PathOp};
use crate::render::PaintCache;
use canvas_core::geom::Rect;
use canvas_core::json::number;
use canvas_core::raster::Rgba;
use canvas_core::raster::kurbo::{BezPath, PathEl};
use canvas_core::text::Family;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' | '<' | '>' | '"' | '\'' => {
                let _ = write!(out, "&#{};", c as u32);
            }
            _ => out.push(c),
        }
    }
    out
}

/// `Math.round(value * 100) / 100`, printed as JavaScript prints it.
fn n(value: f64) -> String {
    number(crate::model::round(value))
}

pub fn color(value: Rgba) -> String {
    if value.a == 255 {
        format!("#{:02x}{:02x}{:02x}", value.r, value.g, value.b)
    } else {
        format!("rgba({},{},{},{})", value.r, value.g, value.b, number(crate::model::round(value.a as f64 / 255.0 * 1000.0) / 1000.0))
    }
}

/// SVG path data, coordinates rounded to hundredths.
pub fn path_data(path: &BezPath) -> String {
    let mut d = String::new();
    let p = |d: &mut String, x: f64, y: f64| {
        let _ = write!(d, "{} {}", n(x), n(y));
    };
    for element in path.elements() {
        match *element {
            PathEl::MoveTo(a) => {
                d.push('M');
                p(&mut d, a.x, a.y);
            }
            PathEl::LineTo(a) => {
                d.push('L');
                p(&mut d, a.x, a.y);
            }
            PathEl::QuadTo(a, b) => {
                d.push('Q');
                p(&mut d, a.x, a.y);
                d.push(' ');
                p(&mut d, b.x, b.y);
            }
            PathEl::CurveTo(a, b, c) => {
                d.push('C');
                p(&mut d, a.x, a.y);
                d.push(' ');
                p(&mut d, b.x, b.y);
                d.push(' ');
                p(&mut d, c.x, c.y);
            }
            PathEl::ClosePath => d.push('Z'),
        }
    }
    d
}

/// The CSS font of a run (`cssFont`/`markdownFont`), naming the families as the Electron app does.
pub fn css_font(font: Font) -> String {
    let family = match font.face.family {
        Family::Draw => "'Shantell Sans', 'Comic Sans MS', cursive",
        Family::Sans => "Inter, system-ui, sans-serif",
        Family::Serif => "'New York', Georgia, 'Times New Roman', serif",
        Family::Mono => "'SF Mono', Menlo, Consolas, monospace",
    };
    format!("{}{} {}px {family}", if font.face.italic { "italic " } else { "" }, font.face.weight, number(font.size))
}

/// Options for [`render_svg`]: a background colour, an output scale, and image data URLs by `src`.
pub struct SvgOptions<'a> {
    pub background: Option<Rgba>,
    pub scale: f64,
    pub image: &'a dyn Fn(&str) -> Option<String>,
}

pub fn render_svg(shapes: &[Arc<Shape>], palette: &'static Palette, cache: &PaintCache, bounds: Rect, options: &SvgOptions) -> String {
    let (mut defs, mut body) = (Vec::<String>::new(), Vec::<String>::new());
    let mut hatches: HashMap<Rgba, String> = HashMap::new();
    let mut images: HashMap<String, Option<String>> = HashMap::new();
    for shape in shapes {
        if let ShapeKind::Image { src, .. } = &shape.kind {
            images.entry(src.clone()).or_insert_with(|| (options.image)(src));
        }
    }
    let mut op_svg = |op: &PaintOp, defs: &mut Vec<String>| -> String {
        match op {
            PaintOp::Path(PathOp { path, fill, stroke, width, dash, alpha, hatch, .. }) => {
                let d = path_data(path);
                let mut parts = String::new();
                let opacity = |kind: &str| if *alpha != 1.0 { format!(" {kind}-opacity=\"{}\"", n(*alpha)) } else { String::new() };
                if let Some(fill) = fill {
                    let _ = write!(parts, "<path d=\"{d}\" fill=\"{}\"{}/>", escape(&color(*fill)), opacity("fill"));
                }
                if let Some(hatch) = hatch {
                    let count = hatches.len();
                    let id = hatches.entry(hatch.color).or_insert_with(|| {
                        let id = format!("hatch{count}");
                        defs.push(format!("<pattern id=\"{id}\" width=\"9\" height=\"9\" patternUnits=\"userSpaceOnUse\" patternTransform=\"rotate(-45)\"><line x1=\"0\" y1=\"0\" x2=\"0\" y2=\"9\" stroke=\"{}\" stroke-width=\"1.6\"/></pattern>", escape(&color(hatch.color))));
                        id
                    });
                    let _ = write!(parts, "<path d=\"{d}\" fill=\"url(#{id})\"/>");
                }
                if let Some(stroke) = stroke {
                    let dash = dash
                        .as_ref()
                        .map(|dash| format!(" stroke-dasharray=\"{}\"", dash.iter().map(|v| n(*v)).collect::<Vec<_>>().join(" ")))
                        .unwrap_or_default();
                    let _ = write!(
                        parts,
                        "<path d=\"{d}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"{dash}{}/>",
                        escape(&color(*stroke)),
                        n(*width),
                        opacity("stroke")
                    );
                }
                parts
            }
            PaintOp::Text { runs, .. } => {
                if runs.is_empty() {
                    return String::new();
                }
                let mut out = String::from("<text style=\"white-space: pre\">");
                for run in runs {
                    let alpha = if run.alpha != 1.0 { format!(" fill-opacity=\"{}\"", n(run.alpha)) } else { String::new() };
                    let _ = write!(
                        out,
                        "<tspan x=\"{}\" y=\"{}\" style=\"font: {}\" fill=\"{}\"{alpha}>{}</tspan>",
                        n(run.x),
                        n(run.y),
                        escape(&css_font(run.font)),
                        escape(&color(run.color)),
                        escape(&run.text)
                    );
                }
                out.push_str("</text>");
                out
            }
            PaintOp::Image { src, x, y, w, h } => match images.get(src).cloned().flatten() {
                Some(href) => format!(
                    "<image href=\"{}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\"/>",
                    escape(&href),
                    n(*x),
                    n(*y),
                    n(*w),
                    n(*h)
                ),
                None => format!(
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"none\" stroke=\"#888\" stroke-dasharray=\"6 4\"/>",
                    n(*x),
                    n(*y),
                    n(*w),
                    n(*h)
                ),
            },
        }
    };
    let mut group = |paint: &Paint, defs: &mut Vec<String>| {
        let rotate = if paint.rotation != 0.0 { format!(" rotate({})", n(paint.rotation.to_degrees())) } else { String::new() };
        let opacity = if paint.opacity != 1.0 { format!(" opacity=\"{}\"", n(paint.opacity)) } else { String::new() };
        let ops: String = paint.ops.iter().map(|op| op_svg(op, defs)).collect();
        format!("<g transform=\"translate({} {}){rotate}\"{opacity}>{ops}</g>", n(paint.x), n(paint.y))
    };
    let frames: HashMap<&str, &Arc<Shape>> =
        shapes.iter().filter(|s| matches!(s.kind, ShapeKind::Frame { .. })).map(|s| (s.id.as_str(), s)).collect();
    for shape in shapes {
        if shape.frame.as_deref().is_some_and(|frame| frames.contains_key(frame)) {
            continue;
        }
        body.push(group(&cache.get(shape, palette), &mut defs));
        let ShapeKind::Frame { w, h, .. } = shape.kind else { continue };
        let inside: Vec<&Arc<Shape>> = shapes.iter().filter(|child| child.frame.as_deref() == Some(shape.id.as_str())).collect();
        if inside.is_empty() {
            continue;
        }
        let clip = format!("clip-{}", shape.id);
        let rotate = if shape.rotation != 0.0 { format!(" rotate({})", n(shape.rotation.to_degrees())) } else { String::new() };
        defs.push(format!(
            "<clipPath id=\"{clip}\"><rect width=\"{}\" height=\"{}\" transform=\"translate({} {}){rotate}\"/></clipPath>",
            n(w),
            n(h),
            n(shape.x),
            n(shape.y)
        ));
        let children: String = inside.iter().map(|child| group(&cache.get(child, palette), &mut defs)).collect();
        body.push(format!("<g clip-path=\"url(#{clip})\">{children}</g>"));
    }
    let (width, height) = (n(bounds.w * options.scale), n(bounds.h * options.scale));
    let viewbox = format!("{} {} {} {}", n(bounds.x), n(bounds.y), n(bounds.w), n(bounds.h));
    let defs = if defs.is_empty() { String::new() } else { format!("<defs>{}</defs>", defs.concat()) };
    let background = options
        .background
        .map(|background| {
            format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/>",
                n(bounds.x),
                n(bounds.y),
                n(bounds.w),
                n(bounds.h),
                escape(&color(background))
            )
        })
        .unwrap_or_default();
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"{viewbox}\">{defs}{background}{}</svg>",
        body.concat()
    )
}
