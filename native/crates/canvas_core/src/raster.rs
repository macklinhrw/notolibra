//! CPU rendering for canvases: the live canvas's tiles, embed previews and PNG
//! export all paint through [`Raster`], a thin layer over vello_cpu with the
//! canvas 2D context's model (a current transform, filled and stroked paths
//! with round joins, text, images, clips and opacity groups).
//!
//! Pixels come out premultiplied (vello's [`Pixmap`]); [`bgra`] converts them
//! to the straight-alpha BGRA gpui's images take, and [`encode_png`] to PNG.

use crate::text::Shaped;
use std::sync::Arc;
use vello_cpu::kurbo::{Affine, BezPath, Cap, Join, Rect, Shape as _, Stroke};
use vello_cpu::peniko::{Extend, ImageQuality, ImageSampler};
use vello_cpu::{Image, ImageSource, PaintType, PixelMetadata, RenderContext, Resources};

pub use vello_cpu::Pixmap;
pub use vello_cpu::kurbo;

/// A straight-alpha colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const BLACK: Rgba = Rgba::rgb(0, 0, 0);
    pub const WHITE: Rgba = Rgba::rgb(255, 255, 255);
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }
    /// `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb(r, g, b)` and `rgba(r, g, b, a)`: the forms drawings use.
    pub fn parse(css: &str) -> Option<Rgba> {
        let css = css.trim();
        if let Some(hex) = css.strip_prefix('#') {
            let digit = |i: usize| u8::from_str_radix(hex.get(i..i + 1)?, 16).ok();
            let pair = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
            return match hex.len() {
                3 => Some(Rgba::rgb(digit(0)? * 17, digit(1)? * 17, digit(2)? * 17)),
                6 => Some(Rgba::rgb(pair(0)?, pair(2)?, pair(4)?)),
                8 => Some(Rgba { r: pair(0)?, g: pair(2)?, b: pair(4)?, a: pair(6)? }),
                _ => None,
            };
        }
        let inner = css.strip_prefix("rgba(").or_else(|| css.strip_prefix("rgb("))?.strip_suffix(')')?;
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() < 3 || parts.len() > 4 {
            return None;
        }
        let channel = |s: &str| s.parse::<f64>().ok().map(|v| v.clamp(0.0, 255.0).round() as u8);
        let alpha = parts.get(3).map_or(Some(1.0), |s| s.parse::<f64>().ok())?;
        Some(Rgba { r: channel(parts[0])?, g: channel(parts[1])?, b: channel(parts[2])?, a: (alpha.clamp(0.0, 1.0) * 255.0).round() as u8 })
    }
    /// The colour with its alpha multiplied by `alpha` (the canvas's `globalAlpha`).
    pub fn with_alpha(self, alpha: f32) -> Rgba {
        Rgba { a: (self.a as f32 * alpha.clamp(0.0, 1.0)).round() as u8, ..self }
    }
    fn paint(self) -> vello_cpu::color::AlphaColor<vello_cpu::color::Srgb> {
        vello_cpu::color::AlphaColor::from_rgba8(self.r, self.g, self.b, self.a)
    }
}

/// How a stroke is drawn. Canvases here always use round caps and joins, as the drawings' renderer sets them.
#[derive(Clone, Debug, PartialEq)]
pub struct StrokeStyle {
    pub width: f64,
    pub dash: Option<Vec<f64>>,
}

/// One render target with the canvas model's state.
pub struct Raster {
    context: RenderContext,
    resources: Resources,
    transform: Affine,
    width: u16,
    height: u16,
}

impl Raster {
    /// A transparent `width` × `height` target (each at least 1 pixel).
    pub fn new(width: u16, height: u16) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        Self { context: RenderContext::new(width, height), resources: Resources::new(), transform: Affine::IDENTITY, width, height }
    }
    pub fn width(&self) -> u16 {
        self.width
    }
    pub fn height(&self) -> u16 {
        self.height
    }
    /// The current transform from user space to pixels.
    pub fn transform(&self) -> Affine {
        self.transform
    }
    pub fn set_transform(&mut self, transform: Affine) {
        self.transform = transform;
        self.context.set_transform(transform);
    }
    /// Fills the whole target, under everything drawn after.
    pub fn clear(&mut self, color: Rgba) {
        let saved = self.transform;
        self.set_transform(Affine::IDENTITY);
        self.context.set_paint(color.paint());
        self.context.fill_rect(&Rect::new(0.0, 0.0, self.width as f64, self.height as f64));
        self.set_transform(saved);
    }
    /// Fills a path with the nonzero rule (opposite windings leave holes, as the inked bands need).
    pub fn fill(&mut self, path: &BezPath, color: Rgba) {
        if color.a == 0 {
            return;
        }
        self.context.set_fill_rule(vello_cpu::peniko::Fill::NonZero);
        self.context.set_paint(color.paint());
        self.context.fill_path(path);
    }
    pub fn fill_rect(&mut self, rect: Rect, color: Rgba) {
        if color.a == 0 {
            return;
        }
        self.context.set_paint(color.paint());
        self.context.fill_rect(&rect);
    }
    /// Strokes a path with round caps and joins; `dash` is the canvas's `setLineDash` pattern.
    pub fn stroke(&mut self, path: &BezPath, color: Rgba, style: &StrokeStyle) {
        if color.a == 0 || style.width <= 0.0 {
            return;
        }
        let mut stroke = Stroke::new(style.width).with_caps(Cap::Round).with_join(Join::Round);
        if let Some(dash) = style.dash.as_ref().filter(|dash| !dash.is_empty() && dash.iter().any(|d| *d > 0.0)) {
            stroke = stroke.with_dashes(0.0, dash.iter().copied());
        }
        self.context.set_stroke(stroke);
        self.context.set_paint(color.paint());
        self.context.stroke_path(path);
    }
    /// Draws shaped text with its baseline starting at (`x`, `y`) in user space.
    pub fn text(&mut self, shaped: &Shaped, x: f64, y: f64, color: Rgba) {
        if color.a == 0 {
            return;
        }
        let saved = self.transform;
        self.context.set_paint(color.paint());
        for run in &shaped.runs {
            self.context.set_transform(saved * Affine::translate((x, y)));
            let mut builder =
                self.context.glyph_run(&mut self.resources, &run.font).font_size(run.size).hint(false).normalized_coords(&run.coords);
            if let Some(degrees) = run.skew {
                builder = builder.glyph_transform(Affine::skew((degrees as f64).to_radians().tan(), 0.0));
            }
            let _ = builder.fill_glyphs(run.glyphs.iter().map(|g| vello_cpu::Glyph { id: g.id, x: g.x, y: g.y }));
        }
        self.context.set_transform(saved);
    }
    /// Draws `image` stretched over `rect` (user space), scaled smoothly.
    pub fn image(&mut self, image: &Arc<Pixmap>, rect: Rect, alpha: f32) {
        let (w, h) = (image.width() as f64, image.height() as f64);
        if w == 0.0 || h == 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }
        let paint = Image {
            image: ImageSource::Pixmap(image.clone()),
            sampler: ImageSampler { x_extend: Extend::Pad, y_extend: Extend::Pad, quality: ImageQuality::Medium, alpha },
        };
        self.context.set_paint(PaintType::Image(paint));
        self.context
            .set_paint_transform(Affine::translate((rect.x0, rect.y0)) * Affine::scale_non_uniform(rect.width() / w, rect.height() / h));
        self.context.fill_rect(&rect);
        self.context.reset_paint_transform();
    }
    /// Clips what follows to `path` (user space) until [`pop`](Self::pop).
    pub fn push_clip(&mut self, path: &BezPath) {
        self.context.push_clip_layer(path);
    }
    /// Draws what follows at `opacity` as one group until [`pop`](Self::pop).
    pub fn push_opacity(&mut self, opacity: f32) {
        self.context.push_opacity_layer(opacity);
    }
    pub fn pop(&mut self) {
        self.context.pop_layer();
    }
    /// Renders everything drawn into a premultiplied pixmap.
    pub fn finish(mut self) -> Pixmap {
        let mut pixmap = Pixmap::new(self.width, self.height);
        self.context.flush();
        self.context.render(&mut pixmap, &mut self.resources);
        pixmap
    }
}

/// A rectangle as a path, for clips.
pub fn rect_path(rect: Rect) -> BezPath {
    rect.to_path(0.1)
}

/// Straight-alpha BGRA bytes, as gpui's `RenderImage` takes them.
pub fn bgra(pixmap: &Pixmap) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixmap.data().len() * 4);
    for pixel in pixmap.data() {
        let a = pixel.a;
        let unpremultiply = |c: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8 };
        out.extend_from_slice(&[unpremultiply(pixel.b), unpremultiply(pixel.g), unpremultiply(pixel.r), a]);
    }
    out
}

/// Straight-alpha RGBA bytes.
pub fn rgba(pixmap: &Pixmap) -> Vec<u8> {
    let mut out = bgra(pixmap);
    for pixel in out.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    out
}

/// A PNG of the pixmap (straight alpha, 8-bit RGBA).
pub fn encode_png(pixmap: &Pixmap) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, pixmap.width() as u32, pixmap.height() as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().expect("PNG header");
        writer.write_image_data(&rgba(pixmap)).expect("PNG data");
    }
    bytes
}

/// A pixmap from straight-alpha RGBA bytes (decoded images).
pub fn pixmap_from_rgba(data: Vec<u8>, width: u16, height: u16) -> Option<Pixmap> {
    (data.len() == width as usize * height as usize * 4 && width > 0 && height > 0).then(|| {
        Pixmap::from_parts(
            data,
            width,
            height,
            PixelMetadata { alpha_type: vello_cpu::peniko::ImageAlphaType::Alpha, may_have_transparency: true },
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::{Face, Family, shape};

    #[test]
    fn parses_css_colors() {
        assert_eq!(Rgba::parse("#f1f1f4"), Some(Rgba::rgb(0xf1, 0xf1, 0xf4)));
        assert_eq!(Rgba::parse("#fff"), Some(Rgba::WHITE));
        assert_eq!(Rgba::parse("rgba(255,255,255,0.025)"), Some(Rgba { r: 255, g: 255, b: 255, a: 6 }));
        assert_eq!(Rgba::parse("rgba(128, 128, 140, 0.5)"), Some(Rgba { r: 128, g: 128, b: 140, a: 128 }));
        assert_eq!(Rgba::parse("nope"), None);
    }

    #[test]
    fn paints_paths_text_images_and_clips() {
        let mut raster = Raster::new(64, 32);
        raster.clear(Rgba::rgb(10, 11, 17));
        let mut path = BezPath::new();
        path.move_to((4.0, 4.0));
        path.line_to((20.0, 4.0));
        path.line_to((20.0, 20.0));
        path.close_path();
        raster.fill(&path, Rgba::rgb(255, 0, 0));
        raster.stroke(&path, Rgba::rgb(0, 255, 0), &StrokeStyle { width: 2.0, dash: Some(vec![4.0, 2.0]) });
        raster.text(&shape(Face::new(Family::Draw, 500, false), 14.0, "Hi"), 30.0, 20.0, Rgba::WHITE);
        let mut dot = Pixmap::new(2, 2);
        dot.data_mut().iter_mut().for_each(|p| *p = vello_cpu::color::PremulRgba8 { r: 0, g: 0, b: 255, a: 255 });
        raster.push_clip(&rect_path(Rect::new(50.0, 0.0, 56.0, 32.0)));
        raster.image(&Arc::new(dot), Rect::new(48.0, 24.0, 64.0, 32.0), 1.0);
        raster.pop();
        let pixmap = raster.finish();
        let at = |x: u16, y: u16| pixmap.sample(x, y);
        assert_eq!((at(17, 6).r, at(17, 6).g), (255, 0)); // filled inside
        assert_eq!(at(0, 0).r, 10); // background
        assert!(at(52, 28).b == 255 && at(60, 28).b < 255); // clipped image
        assert!((28..44).any(|x| (8..22).any(|y| at(x, y).r > 200))); // text drawn
        let png = encode_png(&pixmap);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(bgra(&pixmap)[..4], [17, 11, 10, 255]);
    }
}
