//! Math in drawing text. TeX is typeset by the native KaTeX port (`math`
//! crate) and flattened into outlines in one coordinate space, 1000 units to
//! the em, y down, origin on the baseline at the formula's left edge, so the
//! canvas, embed previews and SVG export draw identical math as ordinary
//! paths. Sizes are in ems of the math, which is [`MATH_SCALE`] times the text
//! size, as notes set KaTeX at 1.1em.
//!
//! The Electron app typesets drawing math with MathJax and its TeX font
//! (`src/drawings/mathjax.ts`); KaTeX's fonts are the same Computer Modern
//! design, so formulas look alike, with small metric differences.

use canvas_core::raster::kurbo::{BezPath, Rect, Shape as _};
use canvas_core::text::{self, Face, Family};
use math::layout::{LayoutOptions, PathCmd};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

pub const MATH_SCALE: f64 = 1.1;
/// Space above and below display math, in ems of the text.
pub const DISPLAY_PAD: f64 = 0.5;
/// Invalid formulas show their source in the note editor's error color.
pub const MATH_ERROR_COLOR: &str = "#e5ad70";
const UNITS: f64 = 1000.0;

/// A filled (or stroked, for KaTeX's SVG lines) outline in math units; `color` is TeX's `\color`, else the text color.
#[derive(Clone, Debug)]
pub struct MathPart {
    pub path: BezPath,
    pub color: Option<String>,
    pub stroke: Option<f64>,
}

/// Characters the TeX fonts lack, drawn as text in a system serif: position and size in math units.
#[derive(Clone, Debug)]
pub struct MathText {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub face: Face,
    pub color: Option<String>,
}

/// A typeset formula: `width`, `height` (above the baseline) and `depth` in ems.
#[derive(Clone, Debug)]
pub struct MathLayout {
    pub width: f64,
    pub height: f64,
    pub depth: f64,
    pub parts: Vec<MathPart>,
    pub texts: Vec<MathText>,
}

pub type MathResult = Result<Arc<MathLayout>, String>;

thread_local! {
    static CACHE: RefCell<HashMap<(bool, String), MathResult>> = RefCell::new(HashMap::new());
}

fn fallback_face(face: math::fonts::Face) -> Face {
    let name = face.name();
    Face::new(Family::Serif, if name.contains("Bold") { 700 } else { 500 }, name.contains("Italic"))
}

/// Typesets a formula, or the reason it can't be. Results, errors included, are cached.
pub fn typeset(source: &str, display: bool) -> MathResult {
    let key = (display, source.to_owned());
    if let Some(hit) = CACHE.with_borrow(|cache| cache.get(&key).cloned()) {
        return hit;
    }
    let measure = |text: &str, face: math::fonts::Face, size: f64| text::measure(fallback_face(face), size, text);
    let result = match math::typeset(source, display, &LayoutOptions::new(UNITS), Some(&measure)) {
        math::Typeset::Math(layout) => Ok(Arc::new(flatten(&layout))),
        math::Typeset::ParseError(error) => Err(error.to_string()),
        math::Typeset::Unrenderable { too_large: true } => Err("Formula is too large to render".into()),
        math::Typeset::Unrenderable { too_large: false } => Err("Unable to render this formula".into()),
    };
    CACHE.with_borrow_mut(|cache| {
        if cache.len() > 512 {
            cache.clear();
        }
        cache.insert(key, result.clone());
    });
    result
}

fn push(path: &mut BezPath, commands: &[PathCmd], at: impl Fn(f64, f64) -> (f64, f64)) {
    for command in commands {
        match *command {
            PathCmd::MoveTo(x, y) => path.move_to(at(x, y)),
            PathCmd::LineTo(x, y) => path.line_to(at(x, y)),
            PathCmd::QuadTo(cx, cy, x, y) => path.quad_to(at(cx, cy), at(x, y)),
            PathCmd::CubicTo(ax, ay, bx, by, x, y) => path.curve_to(at(ax, ay), at(bx, by), at(x, y)),
            PathCmd::Close => path.close_path(),
        }
    }
}

fn flatten(layout: &math::layout::MathLayout) -> MathLayout {
    let mut parts = Vec::new();
    let mut texts = Vec::new();
    let rect = |x: f64, y: f64, w: f64, h: f64| Rect::new(x, y, x + w, y + h).to_path(0.1);
    for background in &layout.backgrounds {
        parts.push(MathPart {
            path: rect(background.x, background.y, background.width, background.height),
            color: background.color.as_deref().map(str::to_owned),
            stroke: None,
        });
    }
    // One path per colour run of glyphs keeps the part count small.
    for glyph in &layout.glyphs {
        let Some(metrics) = glyph.face.metrics() else { continue };
        let mut path = BezPath::new();
        let mut pen = glyph.x;
        let mut missing = String::new();
        let mut missing_x = pen;
        for (ch, advance) in glyph.text.chars().zip(&glyph.advances) {
            match metrics.outline(ch) {
                Some(outline) => {
                    if !missing.is_empty() {
                        texts.push(MathText {
                            text: std::mem::take(&mut missing),
                            x: missing_x,
                            y: glyph.y,
                            size: glyph.size,
                            face: fallback_face(glyph.face),
                            color: glyph.color.as_deref().map(str::to_owned),
                        });
                    }
                    let (s, x0, y0) = (glyph.size, pen, glyph.y);
                    push(&mut path, &outline, |x, y| (x0 + x * s, y0 - y * s));
                }
                None => {
                    if missing.is_empty() {
                        missing_x = pen;
                    }
                    missing.push(ch);
                }
            }
            pen += advance;
        }
        if !missing.is_empty() {
            texts.push(MathText {
                text: missing,
                x: missing_x,
                y: glyph.y,
                size: glyph.size,
                face: fallback_face(glyph.face),
                color: glyph.color.as_deref().map(str::to_owned),
            });
        }
        if !path.elements().is_empty() {
            parts.push(MathPart { path, color: glyph.color.as_deref().map(str::to_owned), stroke: None });
        }
    }
    for rule in &layout.rules {
        parts.push(MathPart {
            path: rect(rule.x, rule.y, rule.width, rule.height),
            color: rule.color.as_deref().map(str::to_owned),
            stroke: None,
        });
    }
    for item in &layout.paths {
        let mut path = BezPath::new();
        push(&mut path, &item.commands, |x, y| (x, y));
        parts.push(MathPart { path, color: item.color.as_deref().map(str::to_owned), stroke: item.stroke });
    }
    MathLayout { width: layout.width / UNITS, height: layout.height / UNITS, depth: layout.depth / UNITS, parts, texts }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typesets_formulas_into_outlines() {
        let inline = typeset("x^2 + \\frac{a}{b}", false).unwrap();
        assert!(inline.width > 1.0 && inline.height > 0.5 && inline.depth > 0.2, "{} {} {}", inline.width, inline.height, inline.depth);
        assert!(inline.parts.len() >= 2);
        let bounds = inline.parts.iter().map(|p| p.path.bounding_box()).reduce(|a, b| a.union(b)).unwrap();
        assert!(bounds.x0 >= -1.0 && bounds.x1 <= inline.width * UNITS + 1.0, "{bounds:?}");
        assert!(typeset("\\color{red}{x}", false).unwrap().parts.iter().any(|p| p.color.as_deref() == Some("red")));
        assert!(typeset("\\ce{H2O}", false).is_ok());
        assert!(typeset("\\frac{", false).is_err());
        let display = typeset("\\sum_{i=1}^n i", true).unwrap();
        assert!(display.height > inline.height * 0.9);
    }
}
