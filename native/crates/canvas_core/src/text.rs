//! Fonts, shaping and measurement shared by every canvas renderer: the live
//! canvas's tiles, embed previews, PNG export and the text field all lay text
//! out with these functions, so it never moves between them.
//!
//! Text is shaped by parley (HarfRust) over a fontique collection: the bundled
//! faces the Electron app's drawings use (Shantell Sans, Inter), registered
//! under private family names so an installed copy of another version never
//! substitutes, then the system's fonts for the other families and for
//! fallback (CJK, emoji). Widths follow the canvas's `measureText`: the advance
//! of the shaped string, kerning included.
//!
//! Contexts are per thread (parley's contexts aren't `Sync`); the collection is
//! shared, so faces are registered once. Measurements and shaped runs are cached
//! per thread, bounded.

use parley::fontique::{Blob, Collection, CollectionOptions, FontInfoOverride, SourceCache};
use parley::{
    FontContext, FontFamily, FontFamilyName, FontStyle, FontWeight, GenericFamily, Layout, LayoutContext, PositionedLayoutItem,
    StyleProperty,
};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

pub use parley::FontData;

/// The four font choices of a drawing (`DrawFont`): hand-drawn, sans serif, serif, monospace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    Draw,
    Sans,
    Serif,
    Mono,
}

/// A face as CSS asks for one: family, weight (500 regular text, 700 bold) and slope.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Face {
    pub family: Family,
    pub weight: u16,
    pub italic: bool,
}

impl Face {
    pub const fn new(family: Family, weight: u16, italic: bool) -> Self {
        Self { family, weight, italic }
    }
}

/// Where the baseline sits in a line box, as CSS places it (`fontBoundingBoxAscent`/`Descent`),
/// and the x-height that centres list markers and strikethroughs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontMetrics {
    pub ascent: f64,
    pub descent: f64,
    pub x_height: f64,
}

/// One glyph, positioned from the run's start on its baseline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub id: u32,
    pub x: f32,
    pub y: f32,
}

/// Glyphs in one font (fallback can split a string across fonts).
#[derive(Clone, Debug)]
pub struct GlyphRun {
    pub font: FontData,
    pub size: f32,
    /// Variable-font coordinates the shaper chose (weight axes), in F2Dot14.
    pub coords: Vec<i16>,
    /// Synthetic slant in degrees when the family has no italic face.
    pub skew: Option<f32>,
    /// Synthetic emboldening when the family has no bold face.
    pub embolden: bool,
    pub glyphs: Vec<Glyph>,
}

/// A shaped string: its advance and glyph runs, positioned from x = 0 on the baseline.
#[derive(Clone, Debug, Default)]
pub struct Shaped {
    pub width: f64,
    pub runs: Vec<GlyphRun>,
}

// ── Faces ─────────────────────────────────────────────────────────────

const SHANTELL: &str = "Notolibra Shantell Sans";
const INTER: &str = "Notolibra Inter";

static BUNDLED: &[(&str, &[u8])] = &[
    (SHANTELL, include_bytes!("../fonts/ShantellSans-Medium.ttf")),
    (SHANTELL, include_bytes!("../fonts/ShantellSans-MediumItalic.ttf")),
    (SHANTELL, include_bytes!("../fonts/ShantellSans-Bold.ttf")),
    (SHANTELL, include_bytes!("../fonts/ShantellSans-BoldItalic.ttf")),
    (INTER, include_bytes!("../../app/assets/fonts/Inter-Medium.ttf")),
    (INTER, include_bytes!("../fonts/Inter-MediumItalic.ttf")),
    (INTER, include_bytes!("../../app/assets/fonts/Inter-SemiBold.ttf")),
    (INTER, include_bytes!("../../app/assets/fonts/Inter-SemiBoldItalic.ttf")),
];

/// System faces CoreText hides from enumeration (dot-prefixed system families, Terminal's
/// SF Mono), registered by file so the serif and monospace stacks resolve as in Chromium.
const SYSTEM_FILES: &[(&str, &str)] = &[
    ("New York", "/System/Library/Fonts/NewYork.ttf"),
    ("New York", "/System/Library/Fonts/NewYorkItalic.ttf"),
    ("SF Mono", "/System/Applications/Utilities/Terminal.app/Contents/Resources/Fonts/SF-Mono-Medium.otf"),
    ("SF Mono", "/System/Applications/Utilities/Terminal.app/Contents/Resources/Fonts/SF-Mono-MediumItalic.otf"),
    ("SF Mono", "/System/Applications/Utilities/Terminal.app/Contents/Resources/Fonts/SF-Mono-Bold.otf"),
    ("SF Mono", "/System/Applications/Utilities/Terminal.app/Contents/Resources/Fonts/SF-Mono-BoldItalic.otf"),
];

/// The CSS stacks of the Electron app's `fontFamilies`.
fn stack(family: Family) -> FontFamily<'static> {
    use FontFamilyName::{Generic, Named};
    let names: &'static [FontFamilyName<'static>] = match family {
        Family::Draw => &[Named(Cow::Borrowed(SHANTELL)), Named(Cow::Borrowed("Comic Sans MS")), Generic(GenericFamily::Cursive)],
        Family::Sans => &[Named(Cow::Borrowed(INTER)), Generic(GenericFamily::SystemUi), Generic(GenericFamily::SansSerif)],
        Family::Serif => &[
            Named(Cow::Borrowed("New York")),
            Named(Cow::Borrowed("Georgia")),
            Named(Cow::Borrowed("Times New Roman")),
            Generic(GenericFamily::Serif),
        ],
        Family::Mono => &[
            Named(Cow::Borrowed("SF Mono")),
            Named(Cow::Borrowed("Menlo")),
            Named(Cow::Borrowed("Consolas")),
            Generic(GenericFamily::Monospace),
        ],
    };
    FontFamily::List(Cow::Borrowed(names))
}

/// The shared collection with the bundled faces registered.
fn template() -> &'static FontContext {
    static TEMPLATE: OnceLock<FontContext> = OnceLock::new();
    TEMPLATE.get_or_init(|| {
        let mut collection = Collection::new(CollectionOptions { shared: true, system_fonts: true });
        for (name, bytes) in BUNDLED {
            let blob: Blob<u8> = Blob::new(Arc::new(*bytes));
            collection.register_fonts(blob, Some(FontInfoOverride { family_name: Some(name), ..Default::default() }));
        }
        for (name, path) in SYSTEM_FILES {
            if let Ok(bytes) = std::fs::read(path) {
                collection.register_fonts(Blob::from(bytes), Some(FontInfoOverride { family_name: Some(name), ..Default::default() }));
            }
        }
        FontContext { collection, source_cache: SourceCache::new_shared() }
    })
}

/// The bundled faces' bytes, for toolkits that draw the same faces themselves (gpui's text
/// system for chrome that should match canvas text).
pub fn bundled_fonts() -> impl Iterator<Item = &'static [u8]> {
    BUNDLED.iter().map(|(_, bytes)| *bytes)
}

// ── Per-thread shaping ────────────────────────────────────────────────

type Key = (Face, u32, String);
const CACHE_LIMIT: usize = 20_000;

struct Context {
    fonts: FontContext,
    layouts: LayoutContext<()>,
    widths: HashMap<Key, f64>,
    shaped: HashMap<Key, Arc<Shaped>>,
    metrics: HashMap<(Face, u32), FontMetrics>,
}

thread_local! {
    static CONTEXT: RefCell<Context> = RefCell::new(Context {
        fonts: template().clone(),
        layouts: LayoutContext::new(),
        widths: HashMap::new(),
        shaped: HashMap::new(),
        metrics: HashMap::new(),
    });
}

fn layout(context: &mut Context, face: Face, size: f32, text: &str) -> Layout<()> {
    let mut builder = context.layouts.ranged_builder(&mut context.fonts, text, 1.0, false);
    builder.push_default(StyleProperty::FontFamily(stack(face.family)));
    builder.push_default(StyleProperty::FontSize(size));
    builder.push_default(StyleProperty::FontWeight(FontWeight::new(face.weight as f32)));
    builder.push_default(StyleProperty::FontStyle(if face.italic { FontStyle::Italic } else { FontStyle::Normal }));
    let mut layout = builder.build(text);
    layout.break_all_lines(None);
    layout
}

fn bounded<K, V>(map: &mut HashMap<K, V>) {
    if map.len() > CACHE_LIMIT {
        map.clear();
    }
}

/// The advance of `text` in `face` at `size` px: the canvas's `measureText(text).width`.
pub fn measure(face: Face, size: f64, text: &str) -> f64 {
    if text.is_empty() {
        return 0.0;
    }
    CONTEXT.with_borrow_mut(|context| {
        let key = (face, (size as f32).to_bits(), text.to_owned());
        if let Some(width) = context.widths.get(&key) {
            return *width;
        }
        let width = layout(context, face, size as f32, text).full_width() as f64;
        bounded(&mut context.widths);
        context.widths.insert(key, width);
        width
    })
}

/// Ascent, descent and x-height of the face's primary font at `size` px.
pub fn metrics(face: Face, size: f64) -> FontMetrics {
    CONTEXT.with_borrow_mut(|context| {
        let key = (face, (size as f32).to_bits());
        if let Some(metrics) = context.metrics.get(&key) {
            return *metrics;
        }
        let layout = layout(context, face, size as f32, "Hx");
        let mut found = None;
        'lines: for line in layout.lines() {
            for item in line.items() {
                if let PositionedLayoutItem::GlyphRun(run) = item {
                    let m = run.run().font_metrics();
                    found = Some(FontMetrics {
                        ascent: m.ascent as f64,
                        descent: m.descent as f64,
                        x_height: m.x_height.map_or(size * 0.5, |x| x as f64),
                    });
                    break 'lines;
                }
            }
        }
        let metrics = found.unwrap_or(FontMetrics { ascent: size * 0.8, descent: size * 0.2, x_height: size * 0.5 });
        context.metrics.insert(key, metrics);
        metrics
    })
}

/// `text` shaped as one run (the canvas's `fillText`), glyphs positioned from x = 0 on the baseline.
pub fn shape(face: Face, size: f64, text: &str) -> Arc<Shaped> {
    if text.is_empty() {
        return Arc::new(Shaped::default());
    }
    CONTEXT.with_borrow_mut(|context| {
        let key = (face, (size as f32).to_bits(), text.to_owned());
        if let Some(shaped) = context.shaped.get(&key) {
            return shaped.clone();
        }
        let layout = layout(context, face, size as f32, text);
        let mut runs = Vec::new();
        for line in layout.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyph_run) = item else { continue };
                let run = glyph_run.run();
                let baseline = glyph_run.baseline();
                let synthesis = run.synthesis();
                runs.push(GlyphRun {
                    font: run.font().clone(),
                    size: run.font_size(),
                    coords: run.normalized_coords().iter().map(|c| c.to_bits()).collect(),
                    skew: synthesis.skew(),
                    embolden: synthesis.embolden(),
                    glyphs: glyph_run.positioned_glyphs().map(|g| Glyph { id: g.id, x: g.x, y: g.y - baseline }).collect(),
                });
            }
        }
        let shaped = Arc::new(Shaped { width: layout.full_width() as f64, runs });
        bounded(&mut context.shaped);
        context.shaped.insert(key, shaped.clone());
        shaped
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_faces_shape_and_measure() {
        let draw = Face::new(Family::Draw, 500, false);
        let width = measure(draw, 24.0, "Hello");
        assert!(width > 40.0 && width < 90.0, "{width}");
        assert_eq!(measure(draw, 24.0, ""), 0.0);
        // Twice the size, twice the width (no hinting).
        assert!((measure(draw, 48.0, "Hello") - width * 2.0).abs() < 0.05);
        let bold = measure(Face::new(Family::Draw, 700, false), 24.0, "Hello");
        assert!(bold > width, "{bold} vs {width}");
        let shaped = shape(draw, 24.0, "Hello world");
        assert_eq!(shaped.runs.len(), 1);
        assert_eq!(shaped.runs[0].glyphs.len(), 11);
        assert!((shaped.width - measure(draw, 24.0, "Hello world")).abs() < 1e-6);
        let metrics = metrics(draw, 24.0);
        assert!(metrics.ascent > 15.0 && metrics.descent > 3.0 && metrics.x_height > 8.0, "{metrics:?}");
        // Spaces measure, as canvas text does.
        assert!(measure(draw, 24.0, " ") > 3.0);
    }

    #[test]
    fn every_family_resolves_and_falls_back() {
        for family in [Family::Draw, Family::Sans, Family::Serif, Family::Mono] {
            for (weight, italic) in [(500, false), (700, false), (500, true), (700, true)] {
                let face = Face::new(family, weight, italic);
                assert!(measure(face, 16.0, "Ag") > 5.0, "{face:?}");
            }
        }
        // Characters the bundled faces lack come from system fonts.
        let shaped = shape(Face::new(Family::Draw, 500, false), 20.0, "日本 ok");
        assert!(shaped.runs.len() >= 2 && shaped.width > 30.0, "{:?}", shaped.width);
    }

    #[test]
    fn threads_share_registered_faces() {
        let here = measure(Face::new(Family::Sans, 500, false), 18.0, "Thread");
        let there = std::thread::spawn(|| measure(Face::new(Family::Sans, 500, false), 18.0, "Thread")).join().unwrap();
        assert_eq!(here, there);
    }
}
