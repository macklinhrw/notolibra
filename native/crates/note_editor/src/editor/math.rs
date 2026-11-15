//! TeX math: layouts from the `math` crate (a port of KaTeX 0.18.7, laid out
//! as `katex.css` lays it out in Chromium), cached like the Electron app's
//! `MathRenderer` (`src/math/render.ts`) and painted with gpui.
//!
//! Sizes follow the note's CSS: `.note-math .katex { font-size: 1.1em }`
//! (`src/math/math.css`), so a formula's em is 1.1 × the surrounding text
//! size. Inline math sits on the text baseline; display math is a block
//! (`.note-math.math-display { padding: .5em 0 }` plus `.katex-display
//! { margin: .35em 0 }`) whose formula is centred.

// Parts of this API (display blocks, the plain `layout`) serve the editor
// integration in view.rs and layout.rs.
#![allow(dead_code)]

use gpui::{
    App, Bounds, ContentMask, FillOptions, Font, FontFallbacks, FontFeatures, FontId, FontStyle, FontWeight, GlyphId, Hsla, PathBuilder,
    PathStyle, Pixels, Point, Rgba, SharedString, TextRun, Window, fill, point, px, size,
};
use gpui_kit::gpui;
use math::fonts::Face;
use math::layout::{LayoutOptions, PathCmd};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Once};

/// `.note-math .katex { font-size: 1.1em }`.
pub const KATEX_EM: f32 = 1.1;
/// KaTeX's `errorColor` in `MathRenderer`.
pub const ERROR_COLOR: u32 = 0xe5ad70ff;
/// `--warning` in the default theme: `.math-error`'s colour (the cache's
/// [`ErrorStyle`] carries the current theme's).
pub const WARNING_COLOR: u32 = 0xe3b25bff;
/// `.note-math.math-display` padding plus `.katex-display` margin, in ems of
/// the surrounding text, above and below a display formula.
pub const DISPLAY_SPACING_EM: f32 = 0.5 + 0.35;

/// `MathRenderer`'s bounds: 512 entries and 2 million characters.
const MAX_ENTRIES: usize = 512;
const MAX_BYTES: usize = 2_000_000;

static FONTS: Once = Once::new();

/// Registers the KaTeX fonts with gpui's text system (once).
pub fn load_fonts(cx: &App) {
    register(&cx.text_system());
}

fn register(text_system: &gpui::TextSystem) {
    FONTS.call_once(|| {
        let fonts: Vec<Cow<'static, [u8]>> = Face::ALL.iter().map(|f| Cow::Borrowed(f.data())).collect();
        if let Err(error) = text_system.add_fonts(fonts) {
            log::warn!("cannot load the KaTeX fonts: {error:#}");
        }
    });
}

/// The gpui font for a KaTeX face.
fn font(face: Face) -> Font {
    Font {
        family: SharedString::from(face.family()),
        features: FontFeatures::default(),
        // `.katex { font: … KaTeX_Main, Times New Roman, serif }`; other
        // families fall back to Chromium's default serif, Times, as well.
        fallbacks: Some(FontFallbacks::from_fonts(vec!["Times New Roman".into(), "Times".into()])),
        weight: if face.bold() { FontWeight::BOLD } else { FontWeight::NORMAL },
        style: if face.italic() { FontStyle::Italic } else { FontStyle::Normal },
    }
}

#[derive(Clone, Debug)]
struct PaintGlyph {
    /// Baseline-left, relative to the formula's origin.
    origin: Point<Pixels>,
    font_id: FontId,
    glyph_id: GlyphId,
    size: Pixels,
    color: Hsla,
    emoji: bool,
}

#[derive(Clone, Debug)]
struct PaintPath {
    commands: Vec<PathCmd>,
    clip: Bounds<Pixels>,
    color: Hsla,
    stroke: Option<Pixels>,
}

/// A laid-out formula, ready to paint at a baseline-left origin.
#[derive(Clone, Debug, Default)]
pub struct MathLayout {
    pub width: Pixels,
    /// KaTeX's height and depth (its struts).
    pub height: Pixels,
    pub depth: Pixels,
    /// The formula's line box: what it adds to its line above and below the
    /// baseline (Chromium's, with the `.katex` strut). For errors, the font's.
    pub ascent: Pixels,
    pub descent: Pixels,
    pub display: bool,
    /// The source is shown instead (KaTeX's error rendering).
    pub error: bool,
    glyphs: Vec<PaintGlyph>,
    backgrounds: Vec<(Bounds<Pixels>, Hsla)>,
    /// (bounds, colour, dashed)
    rules: Vec<(Bounds<Pixels>, Hsla, bool)>,
    paths: Vec<PaintPath>,
    bytes: usize,
    /// What the layout was made from (the cache's key and the error
    /// style's generation), hashed: two layouts with the same key are the
    /// same drawing, whether or not the cache still holds the first.
    pub key: u64,
}

impl MathLayout {
    /// Display math: the block's height, with its CSS padding and margins.
    pub fn block_height(&self, text_size: Pixels) -> Pixels {
        self.ascent + self.descent + text_size * (2. * DISPLAY_SPACING_EM)
    }

    /// Display math: where to paint (baseline-left) for a block at
    /// `top_left` that is `width` wide. The formula is centred
    /// (`.katex-display { text-align: center }`), start-aligned if wider,
    /// and errors are start-aligned.
    pub fn block_origin(&self, top_left: Point<Pixels>, width: Pixels, text_size: Pixels) -> Point<Pixels> {
        let x = if self.error { px(0.) } else { ((width - self.width) / 2.).max(px(0.)) };
        point(top_left.x + x, top_left.y + text_size * DISPLAY_SPACING_EM + self.ascent)
    }
}

fn hsla(rgba: [u8; 4]) -> Hsla {
    Hsla::from(Rgba { r: rgba[0] as f32 / 255., g: rgba[1] as f32 / 255., b: rgba[2] as f32 / 255., a: rgba[3] as f32 / 255. })
}

fn css_color(color: Option<&str>, default: Hsla) -> Hsla {
    color.and_then(math::color::parse).map(hsla).unwrap_or(default)
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    source: String,
    display: bool,
    font_size: u32,
    color: [u32; 4],
    width: Option<u32>,
}

/// How sources that don't typeset show: KaTeX's parse errors in the note
/// font (`.katex-error` inherits it), the app's `.math-error` in
/// `--warning`.
#[derive(Clone, PartialEq)]
pub struct ErrorStyle {
    pub body_family: SharedString,
    pub warning: Hsla,
}

impl Default for ErrorStyle {
    fn default() -> Self {
        ErrorStyle { body_family: "Inter".into(), warning: Hsla::from(gpui::rgba(WARNING_COLOR)) }
    }
}

/// The formula cache: a bounded LRU like `MathRenderer`'s (512 entries,
/// 2 million characters of output), errors included.
#[derive(Default)]
pub struct MathCache {
    entries: HashMap<Key, (Arc<MathLayout>, u64)>,
    /// Bumped when the error style changes what layouts look like.
    generation: u64,
    tick: u64,
    bytes: usize,
    errors: ErrorStyle,
}

thread_local! {
    /// Formulas typeset outside a note's own lines: chat messages, and
    /// table cells and callouts in notes and chat (`blocks::typeset`).
    static SHARED: std::cell::RefCell<MathCache> = std::cell::RefCell::new(MathCache::new());
}

/// Runs `f` with the shared formula cache.
pub fn with_shared<R>(f: impl FnOnce(&mut MathCache) -> R) -> R {
    SHARED.with(|cache| f(&mut cache.borrow_mut()))
}

impl MathCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes the theme's error colour and the note font, forgetting
    /// layouts made with others.
    pub fn set_error_style(&mut self, errors: ErrorStyle) {
        if self.errors != errors {
            self.errors = errors;
            self.entries.clear();
            self.bytes = 0;
            self.generation += 1;
        }
    }

    /// Lays out `source` (the TeX between the delimiters) for text of
    /// `font_size`, in `color` where the formula doesn't set one.
    pub fn layout(&mut self, source: &str, display: bool, font_size: Pixels, color: Hsla, window: &mut Window) -> Arc<MathLayout> {
        self.layout_in(source, display, font_size, color, None, window)
    }

    /// [`Self::layout`] for display math in a block `width` wide, which places
    /// equation tags (`\tag`, numbered environments) at its right edge.
    pub fn layout_in(
        &mut self,
        source: &str,
        display: bool,
        font_size: Pixels,
        color: Hsla,
        width: Option<Pixels>,
        window: &mut Window,
    ) -> Arc<MathLayout> {
        let key = Key {
            source: source.to_owned(),
            display,
            font_size: f32::from(font_size).to_bits(),
            color: [color.h.to_bits(), color.s.to_bits(), color.l.to_bits(), color.a.to_bits()],
            width: width.filter(|_| display).map(|w| f32::from(w).to_bits()),
        };
        self.tick += 1;
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.1 = self.tick;
            return entry.0.clone();
        }
        let mut built = build(source, display, font_size, color, width, &self.errors, window);
        built.key = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            (&key, self.generation).hash(&mut hasher);
            hasher.finish()
        };
        let layout = Arc::new(built);
        let bytes = key.source.len() + layout.bytes;
        // `MathRenderer` skips caching outputs over 512,000 characters.
        if bytes < 512_000 {
            self.bytes += bytes;
            self.entries.insert(key, (layout.clone(), self.tick));
            while self.entries.len() > MAX_ENTRIES || self.bytes > MAX_BYTES {
                let Some(oldest) = self.entries.iter().min_by_key(|(_, (_, t))| *t).map(|(k, _)| k.clone()) else { break };
                if let Some((evicted, _)) = self.entries.remove(&oldest) {
                    self.bytes -= oldest.source.len() + evicted.bytes;
                }
            }
        }
        layout
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Shapes `text` in `font` and records its glyphs at the given per-character
/// pen positions (the math layout's, not the shaper's).
fn push_glyphs(out: &mut Vec<PaintGlyph>, text: &str, font: Font, size: Pixels, color: Hsla, x: &[f32], y: f32, window: &mut Window) {
    let run = TextRun { len: text.len(), font, color, background_color: None, underline: None, strikethrough: None };
    let shaped = window.text_system().shape_line(SharedString::from(text.to_owned()), size, &[run], None);
    // Byte offset of each character, for `ShapedGlyph::index`.
    let starts: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    for shaped_run in shaped.runs.iter() {
        for glyph in &shaped_run.glyphs {
            let ci = starts.partition_point(|&s| s <= glyph.index).saturating_sub(1);
            let gx = x.get(ci).copied().unwrap_or(0.);
            out.push(PaintGlyph {
                origin: point(px(gx), px(y) + glyph.position.y),
                font_id: shaped_run.font_id,
                glyph_id: glyph.id,
                size,
                color,
                emoji: glyph.is_emoji,
            });
        }
    }
}

/// gpui's macOS text system skips fonts without an "m" (AMS, Caligraphic,
/// Script, Size1–4), so those faces are drawn from their outlines.
fn gpui_loads(face: Face) -> bool {
    face.metrics().is_some_and(|m| m.covers('m'))
}

/// A glyph run as filled TrueType outlines.
fn push_outlines(out: &mut Vec<PaintPath>, g: &math::layout::Glyph, color: Hsla) {
    let Some(metrics) = g.face.metrics() else { return };
    let mut pen = g.x;
    let mut commands = Vec::new();
    for (ch, advance) in g.text.chars().zip(&g.advances) {
        if let Some(outline) = metrics.outline(ch) {
            let (s, x0, y0) = (g.size, pen, g.y);
            let at = |x: f64, y: f64| (x0 + x * s, y0 - y * s);
            for cmd in outline {
                commands.push(match cmd {
                    PathCmd::MoveTo(x, y) => {
                        let (x, y) = at(x, y);
                        PathCmd::MoveTo(x, y)
                    }
                    PathCmd::LineTo(x, y) => {
                        let (x, y) = at(x, y);
                        PathCmd::LineTo(x, y)
                    }
                    PathCmd::QuadTo(cx, cy, x, y) => {
                        let ((cx, cy), (x, y)) = (at(cx, cy), at(x, y));
                        PathCmd::QuadTo(cx, cy, x, y)
                    }
                    PathCmd::CubicTo(ax, ay, bx, by, x, y) => {
                        let ((ax, ay), (bx, by), (x, y)) = (at(ax, ay), at(bx, by), at(x, y));
                        PathCmd::CubicTo(ax, ay, bx, by, x, y)
                    }
                    PathCmd::Close => PathCmd::Close,
                });
            }
        }
        pen += advance;
    }
    if !commands.is_empty() {
        let huge = Bounds::new(point(px(-1e5), px(-1e5)), size(px(2e5), px(2e5)));
        out.push(PaintPath { commands, clip: huge, color, stroke: None });
    }
}

/// The source as text: KaTeX's `.katex-error` (body font, error colour) or
/// the app's `.math-error` (monospace, `--warning`).
fn error_layout(source: &str, mono: bool, font_size: Pixels, display: bool, errors: &ErrorStyle, window: &mut Window) -> MathLayout {
    let family: SharedString = if mono {
        let names = window.text_system().all_font_names();
        if names.iter().any(|n| n == "SF Mono") { "SF Mono".into() } else { "Menlo".into() }
    } else {
        errors.body_family.clone()
    };
    // KaTeX's `errorColor` is fixed (`src/math/render.ts`); `.math-error` is `--warning`.
    let color = if mono { errors.warning } else { Hsla::from(gpui::rgba(ERROR_COLOR)) };
    // One line: newlines in the source show as spaces.
    let text = source.replace(['\n', '\r'], " ");
    let f = gpui::font(family);
    let run = TextRun { len: text.len(), font: f.clone(), color, background_color: None, underline: None, strikethrough: None };
    let shaped = window.text_system().shape_line(SharedString::from(text.clone()), font_size, &[run], None);
    let mut glyphs = Vec::new();
    for shaped_run in shaped.runs.iter() {
        for glyph in &shaped_run.glyphs {
            glyphs.push(PaintGlyph {
                origin: glyph.position,
                font_id: shaped_run.font_id,
                glyph_id: glyph.id,
                size: font_size,
                color,
                emoji: glyph.is_emoji,
            });
        }
    }
    MathLayout {
        width: shaped.width,
        height: shaped.ascent,
        depth: shaped.descent,
        ascent: shaped.ascent,
        descent: shaped.descent,
        display,
        error: true,
        bytes: glyphs.len() * 48,
        glyphs,
        ..Default::default()
    }
}

fn build(
    source: &str,
    display: bool,
    font_size: Pixels,
    color: Hsla,
    width: Option<Pixels>,
    errors: &ErrorStyle,
    window: &mut Window,
) -> MathLayout {
    register(window.text_system());
    let em = f32::from(font_size) * KATEX_EM;
    let mut options = LayoutOptions::new(em as f64);
    options.device_pixel_ratio = window.scale_factor() as f64;
    if display {
        options.display_width = width.map(|w| f32::from(w) as f64);
    }
    // Characters outside the KaTeX fonts: measure them as gpui will draw
    // them, with the face's family and the system's fallback fonts.
    let text_system = window.text_system().clone();
    let measure = move |text: &str, face: Face, size: f64| -> f64 {
        let run = TextRun {
            len: text.len(),
            font: font(face),
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        f32::from(text_system.shape_line(SharedString::from(text.to_owned()), px(size as f32), &[run], None).width) as f64
    };
    let typeset = math::typeset(source, display, &options, Some(&measure));
    let l = match typeset {
        math::Typeset::Math(l) => l,
        math::Typeset::ParseError(_) => return error_layout(source, false, font_size, display, errors, window),
        math::Typeset::Unrenderable { .. } => return error_layout(source, true, font_size, display, errors, window),
    };
    let mut out = MathLayout {
        width: px(l.width as f32),
        height: px(l.height as f32),
        depth: px(l.depth as f32),
        ascent: px(l.line_ascent as f32),
        descent: px(l.line_descent as f32),
        display,
        ..Default::default()
    };
    for g in &l.glyphs {
        let c = css_color(g.color.as_deref(), color);
        if !gpui_loads(g.face) {
            push_outlines(&mut out.paths, g, c);
            continue;
        }
        let mut x = Vec::with_capacity(g.advances.len());
        let mut pen = g.x;
        for a in &g.advances {
            x.push(pen as f32);
            pen += a;
        }
        push_glyphs(&mut out.glyphs, &g.text, font(g.face), px(g.size as f32), c, &x, g.y as f32, window);
    }
    let rect = |x: f64, y: f64, w: f64, h: f64| Bounds::new(point(px(x as f32), px(y as f32)), size(px(w as f32), px(h as f32)));
    for r in &l.backgrounds {
        out.backgrounds.push((rect(r.x, r.y, r.width, r.height), css_color(r.color.as_deref(), color)));
    }
    for r in &l.rules {
        out.rules.push((rect(r.x, r.y, r.width, r.height), css_color(r.color.as_deref(), color), r.dashed));
    }
    for p in &l.paths {
        out.paths.push(PaintPath {
            commands: p.commands.clone(),
            clip: rect(p.clip.0, p.clip.1, p.clip.2, p.clip.3),
            color: css_color(p.color.as_deref(), color),
            stroke: p.stroke.map(|w| px(w as f32)),
        });
    }
    out.bytes = out.glyphs.len() * 48 + out.rules.len() * 32 + out.paths.iter().map(|p| p.commands.len() * 28 + 40).sum::<usize>();
    out
}

/// Chromium paints boxes snapped to device pixels.
fn snap(b: Bounds<Pixels>, scale: f32) -> Bounds<Pixels> {
    let s = |v: Pixels| px((f32::from(v) * scale).round() / scale);
    let (x0, y0) = (s(b.origin.x), s(b.origin.y));
    let (mut x1, mut y1) = (s(b.origin.x + b.size.width), s(b.origin.y + b.size.height));
    let one = px(1. / scale);
    if x1 - x0 < one && b.size.width > px(0.) {
        x1 = x0 + one;
    }
    if y1 - y0 < one && b.size.height > px(0.) {
        y1 = y0 + one;
    }
    Bounds::new(point(x0, y0), size(x1 - x0, y1 - y0))
}

/// Paints `layout` with its baseline-left at `origin`.
pub fn paint(layout: &MathLayout, origin: Point<Pixels>, window: &mut Window) {
    let scale = window.scale_factor();
    let offset = |b: Bounds<Pixels>| Bounds::new(b.origin + origin, b.size);
    for (bounds, color) in &layout.backgrounds {
        window.paint_quad(fill(snap(offset(*bounds), scale), *color));
    }
    for path in &layout.paths {
        let at = |x: f64, y: f64| point(origin.x + px(x as f32), origin.y + px(y as f32));
        let mut builder = match path.stroke {
            Some(width) => PathBuilder::stroke(width),
            // katex.css: `fill-rule: nonzero` (lyon's default is even-odd).
            None => PathBuilder::fill().with_style(PathStyle::Fill(FillOptions::non_zero().with_tolerance(0.02))),
        };
        for cmd in &path.commands {
            match *cmd {
                PathCmd::MoveTo(x, y) => builder.move_to(at(x, y)),
                PathCmd::LineTo(x, y) => builder.line_to(at(x, y)),
                PathCmd::QuadTo(cx, cy, x, y) => builder.curve_to(at(x, y), at(cx, cy)),
                PathCmd::CubicTo(ax, ay, bx, by, x, y) => builder.cubic_bezier_to(at(x, y), at(ax, ay), at(bx, by)),
                PathCmd::Close => builder.close(),
            }
        }
        if let Ok(built) = builder.build() {
            let clip = offset(path.clip);
            window.with_content_mask(Some(ContentMask { bounds: clip }), |window| window.paint_path(built, path.color));
        }
    }
    for (bounds, color, dashed) in &layout.rules {
        let b = snap(offset(*bounds), scale);
        if !*dashed {
            window.paint_quad(fill(b, *color));
            continue;
        }
        // Chromium's thin dashed borders: dashes and gaps three times the
        // border's thickness.
        let horizontal = b.size.width >= b.size.height;
        let (length, thickness) = if horizontal { (b.size.width, b.size.height) } else { (b.size.height, b.size.width) };
        let step = thickness * 3.;
        let mut at = px(0.);
        while at < length {
            let dash = step.min(length - at);
            let piece = if horizontal {
                Bounds::new(point(b.origin.x + at, b.origin.y), size(dash, thickness))
            } else {
                Bounds::new(point(b.origin.x, b.origin.y + at), size(thickness, dash))
            };
            window.paint_quad(fill(piece, *color));
            at += step * 2.;
        }
    }
    for g in &layout.glyphs {
        let at = g.origin + origin;
        let result = if g.emoji {
            window.paint_emoji(at, g.font_id, g.glyph_id, g.size)
        } else {
            window.paint_glyph(at, g.font_id, g.glyph_id, g.size, g.color)
        };
        if let Err(error) = result {
            log::debug!("math glyph: {error:#}");
        }
    }
}
