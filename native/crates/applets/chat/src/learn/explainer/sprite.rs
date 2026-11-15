//! Sprites for what gpui can't paint (docs/learn-explainer-native.md → The
//! app's sprite path): a shape filled or stroked with a gradient or a hatch,
//! a shape with the depth shadow, the non-text shapes of a clipped group,
//! and pictures. Each is rasterized with tiny-skia at the display's scale
//! into a picture painted in the display list's order.
//!
//! A sprite is kept by its content (what is drawn, the transform it's drawn
//! through, the palette), for the open page: the same shape drawn again
//! takes its picture from the cache, and one no longer drawn is let go.
//! Small sprites are made where they're painted; a large one, or a picture
//! read from the vault, is made off the UI thread and painted once ready.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::RenderImage;
use serde_json::Value;
use tiny_skia as sk;

use super::svg_path::Step;

/// A colour as bytes, not premultiplied.
pub type Rgba8 = [u8; 4];

/// What a shape is filled or stroked with.
#[derive(Clone, Debug)]
pub enum Fill {
    Solid(Rgba8),
    /// `boxed`: coordinates are fractions of the shape's box (SVG's `objectBoundingBox`).
    Linear {
        from: (f32, f32),
        to: (f32, f32),
        boxed: bool,
        stops: Vec<(f32, Rgba8)>,
    },
    Radial {
        centre: (f32, f32),
        radius: f32,
        boxed: bool,
        stops: Vec<(f32, Rgba8)>,
    },
    /// Parallel lines `gap` apart, `angle` degrees anticlockwise from the horizontal.
    Hatch {
        angle: f32,
        gap: f32,
        color: Rgba8,
        width: f32,
    },
}

#[derive(Clone, Debug)]
pub struct Stroke {
    pub paint: Fill,
    pub width: f32,
    pub dash: Vec<f32>,
    pub offset: f32,
    pub round_cap: bool,
    pub square_cap: bool,
    pub round_join: bool,
}

/// Where a picture's pixels come from.
#[derive(Clone, Debug)]
pub enum Source {
    /// A frame's `pixels`: RGBA, base64.
    Pixels { width: u32, height: u32, base64: String },
    /// A picture in the vault.
    File(PathBuf),
    /// A `data:` URL (an inline svg's picture).
    DataUrl(String),
}

#[derive(Clone, Debug)]
pub enum Geometry {
    Path(Vec<Step>),
    Image { x: f32, y: f32, w: f32, h: f32, source: Source, smooth: bool },
}

/// One thing drawn into a sprite, in its own coordinates.
#[derive(Clone, Debug)]
pub struct Item {
    pub geometry: Geometry,
    /// Its coordinates to the display's pixels (from the drawing's top left): SVG's matrix.
    pub ts: [f32; 6],
    pub fill: Option<Fill>,
    pub stroke: Option<Stroke>,
    pub opacity: f32,
    pub shadow: bool,
}

/// A clip's outline and the transform it's given in.
#[derive(Clone, Debug)]
pub struct Clip {
    pub steps: Vec<Step>,
    pub ts: [f32; 6],
}

/// A sprite to make.
#[derive(Clone, Debug)]
pub struct Job {
    pub items: Vec<Item>,
    pub clips: Vec<Clip>,
    /// The sprite's top left, in the display's pixels from the drawing's top left.
    pub origin: (i32, i32),
    pub size: (u32, u32),
    /// The display's pixels per figure unit (the shadow's reach).
    pub scale: f32,
}

/// A sprite made: BGRA, not premultiplied, as gpui's images are.
pub struct Raster {
    pub bgra: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// How far the depth shadow reaches past its shape, in figure units (its
/// fall plus its blur): what a sprite's bounds allow for.
pub const SHADOW_REACH: f32 = 12.;
const SHADOW_FALL: f32 = 3.;
const SHADOW_SIGMA: f32 = 2.5;
const SHADOW_ALPHA: f32 = 0.5;

impl Job {
    /// Worth a background thread: a picture to read or decode, or many pixels.
    pub fn heavy(&self) -> bool {
        let pixels = self.size.0 as u64 * self.size.1 as u64;
        pixels > 600_000
            || self.items.iter().any(|item| match &item.geometry {
                Geometry::Image { source: Source::File(_) | Source::DataUrl(_), .. } => true,
                Geometry::Image { source: Source::Pixels { base64, .. }, .. } => base64.len() > 400_000,
                Geometry::Path(_) => false,
            })
    }
}

fn transform(ts: &[f32; 6]) -> sk::Transform {
    sk::Transform::from_row(ts[0], ts[1], ts[2], ts[3], ts[4], ts[5])
}

fn path_of(steps: &[Step]) -> Option<sk::Path> {
    let mut b = sk::PathBuilder::new();
    for step in steps {
        match *step {
            Step::Move(x, y) => b.move_to(x, y),
            Step::Line(x, y) => b.line_to(x, y),
            Step::Quad { cx, cy, x, y } => b.quad_to(cx, cy, x, y),
            Step::Cubic { c1x, c1y, c2x, c2y, x, y } => b.cubic_to(c1x, c1y, c2x, c2y, x, y),
            Step::Close => b.close(),
        }
    }
    b.finish()
}

fn color(c: Rgba8, opacity: f32) -> sk::Color {
    sk::Color::from_rgba8(c[0], c[1], c[2], (c[3] as f32 * opacity.clamp(0., 1.)).round() as u8)
}

/// The paint for a solid colour or a gradient over `bounds` (the shape's box, in its own coordinates).
fn shader(fill: &Fill, bounds: sk::Rect, opacity: f32) -> Option<sk::Paint<'static>> {
    let mut paint = sk::Paint { anti_alias: true, ..sk::Paint::default() };
    let stops = |stops: &[(f32, Rgba8)]| stops.iter().map(|(at, c)| sk::GradientStop::new(*at, color(*c, opacity))).collect::<Vec<_>>();
    // A gradient in fractions of the box: the unit square mapped onto it.
    let unit = |boxed: bool| {
        if boxed {
            sk::Transform::from_row(bounds.width().max(1e-3), 0., 0., bounds.height().max(1e-3), bounds.x(), bounds.y())
        } else {
            sk::Transform::identity()
        }
    };
    match fill {
        Fill::Solid(c) => paint.shader = sk::Shader::SolidColor(color(*c, opacity)),
        Fill::Linear { from, to, boxed, stops: list } => {
            paint.shader = sk::LinearGradient::new(
                sk::Point::from_xy(from.0, from.1),
                sk::Point::from_xy(to.0, to.1),
                stops(list),
                sk::SpreadMode::Pad,
                unit(*boxed),
            )
            .or_else(|| list.last().map(|(_, c)| sk::Shader::SolidColor(color(*c, opacity))))?;
        }
        Fill::Radial { centre, radius, boxed, stops: list } => {
            let at = sk::Point::from_xy(centre.0, centre.1);
            paint.shader = sk::RadialGradient::new(at, at, *radius, stops(list), sk::SpreadMode::Pad, unit(*boxed))
                .or_else(|| list.last().map(|(_, c)| sk::Shader::SolidColor(color(*c, opacity))))?;
        }
        Fill::Hatch { .. } => return None,
    }
    Some(paint)
}

/// A hatch's lines across `bounds`, in the shape's coordinates: `p · n = (j + ½) · gap`.
fn hatch_lines(angle: f32, gap: f32, bounds: sk::Rect) -> Option<sk::Path> {
    let (sin, cos) = angle.to_radians().sin_cos();
    let (d, n) = ((cos, -sin), (sin, cos));
    let gap = gap.max(0.5);
    let corners = [
        (bounds.left(), bounds.top()),
        (bounds.right(), bounds.top()),
        (bounds.right(), bounds.bottom()),
        (bounds.left(), bounds.bottom()),
    ];
    let along = corners.iter().map(|c| c.0 * d.0 + c.1 * d.1);
    let across = corners.iter().map(|c| c.0 * n.0 + c.1 * n.1);
    let (a0, a1) = (along.clone().fold(f32::MAX, f32::min), along.fold(f32::MIN, f32::max));
    let (c0, c1) = (across.clone().fold(f32::MAX, f32::min), across.fold(f32::MIN, f32::max));
    let (first, last) = ((c0 / gap - 0.5).floor() as i64, (c1 / gap - 0.5).ceil() as i64);
    if last - first > 20_000 {
        return None;
    }
    let mut b = sk::PathBuilder::new();
    for j in first..=last {
        let at = (j as f32 + 0.5) * gap;
        b.move_to(n.0 * at + d.0 * a0, n.1 * at + d.1 * a0);
        b.line_to(n.0 * at + d.0 * a1, n.1 * at + d.1 * a1);
    }
    b.finish()
}

/// Fills `outline` with `fill` through `ts`, inside `mask`.
fn fill_outline(
    pixmap: &mut sk::Pixmap,
    outline: &sk::Path,
    fill: &Fill,
    bounds: sk::Rect,
    ts: sk::Transform,
    mask: Option<&sk::Mask>,
    opacity: f32,
) {
    if let Fill::Hatch { angle, gap, color: c, width } = fill {
        // The lines, kept to the outline: a mask of it, within the clip.
        let Some(lines) = hatch_lines(*angle, *gap, outline.bounds()) else { return };
        let Some(mut inside) = sk::Mask::new(pixmap.width(), pixmap.height()) else { return };
        inside.fill_path(outline, sk::FillRule::Winding, true, ts);
        if let Some(mask) = mask {
            for (a, b) in inside.data_mut().iter_mut().zip(mask.data()) {
                *a = ((*a as u16 * *b as u16) / 255) as u8;
            }
        }
        let mut paint = sk::Paint { anti_alias: true, ..sk::Paint::default() };
        paint.shader = sk::Shader::SolidColor(color(*c, opacity));
        pixmap.stroke_path(&lines, &paint, &sk::Stroke { width: *width, ..sk::Stroke::default() }, ts, Some(&inside));
        return;
    }
    if let Some(paint) = shader(fill, bounds, opacity) {
        pixmap.fill_path(outline, &paint, sk::FillRule::Winding, ts, mask);
    }
}

/// Three box blurs of a coverage plane: near enough a Gaussian of `sigma`.
fn blur(alpha: &mut [u8], width: usize, height: usize, sigma: f32) {
    let size = ((sigma * 1.88 + 0.5).floor() as usize).max(1);
    if size <= 1 || width == 0 || height == 0 {
        return;
    }
    let (lead, lag) = (size / 2, size - size / 2 - 1);
    let mut line = vec![0u8; width.max(height)];
    let pass = |values: &mut [u8], line: &mut [u8], n: usize, stride: usize, start: usize| {
        let mut sum = 0u32;
        for i in 0..n.min(lead + 1) {
            sum += values[start + i * stride] as u32;
        }
        for i in 0..n {
            line[i] = (sum / size as u32) as u8;
            if i + lead + 1 < n {
                sum += values[start + (i + lead + 1) * stride] as u32;
            }
            if i >= lag {
                sum -= values[start + (i - lag) * stride] as u32;
            }
        }
        for i in 0..n {
            values[start + i * stride] = line[i];
        }
    };
    for _ in 0..3 {
        for y in 0..height {
            pass(alpha, &mut line, width, 1, y * width);
        }
        for x in 0..width {
            pass(alpha, &mut line, height, width, x);
        }
    }
}

/// The dark depth shadow under `outline`: its shape, fallen and softened. Never coloured.
fn shadow(pixmap: &mut sk::Pixmap, outline: &sk::Path, ts: sk::Transform, mask: Option<&sk::Mask>, opacity: f32, scale: f32) {
    let (w, h) = (pixmap.width(), pixmap.height());
    let Some(mut cover) = sk::Mask::new(w, h) else { return };
    cover.fill_path(outline, sk::FillRule::Winding, true, ts.post_translate(0., SHADOW_FALL * scale));
    blur(cover.data_mut(), w as usize, h as usize, SHADOW_SIGMA * scale);
    let Some(mut layer) = sk::Pixmap::new(w, h) else { return };
    for (pixel, a) in layer.data_mut().chunks_exact_mut(4).zip(cover.data()) {
        pixel[3] = *a;
    }
    let paint = sk::PixmapPaint { opacity: SHADOW_ALPHA * opacity.clamp(0., 1.), ..sk::PixmapPaint::default() };
    pixmap.draw_pixmap(0, 0, layer.as_ref(), &paint, sk::Transform::identity(), mask);
}

/// A picture's pixels, premultiplied, as tiny-skia draws them.
fn decode(source: &Source) -> Option<sk::Pixmap> {
    use base64::Engine as _;
    let (width, height, mut rgba) = match source {
        Source::Pixels { width, height, base64 } => (*width, *height, base64::engine::general_purpose::STANDARD.decode(base64).ok()?),
        Source::File(path) => {
            let picture = image::load_from_memory(&std::fs::read(path).ok()?).ok()?.to_rgba8();
            (picture.width(), picture.height(), picture.into_raw())
        }
        Source::DataUrl(url) => {
            let (head, data) = url.split_once(',')?;
            let bytes =
                if head.ends_with(";base64") { base64::engine::general_purpose::STANDARD.decode(data.trim()).ok()? } else { return None };
            let picture = image::load_from_memory(&bytes).ok()?.to_rgba8();
            (picture.width(), picture.height(), picture.into_raw())
        }
    };
    if width == 0 || height == 0 || rgba.len() != width as usize * height as usize * 4 {
        return None;
    }
    for pixel in rgba.chunks_exact_mut(4) {
        let a = pixel[3] as u16;
        for c in &mut pixel[..3] {
            *c = ((*c as u16 * a + 127) / 255) as u8;
        }
    }
    sk::Pixmap::from_vec(rgba, sk::IntSize::from_wh(width, height)?)
}

/// Makes the sprite. `None`: nothing to show (a picture that can't be read, no room).
pub fn rasterize(job: &Job) -> Option<Raster> {
    let (w, h) = job.size;
    let mut pixmap = sk::Pixmap::new(w, h)?;
    let shift = sk::Transform::from_translate(-(job.origin.0 as f32), -(job.origin.1 as f32));
    // The clips, one inside the other.
    let mut mask: Option<sk::Mask> = None;
    for clip in &job.clips {
        let outline = path_of(&clip.steps)?;
        let ts = transform(&clip.ts).post_concat(shift);
        match mask.as_mut() {
            Some(mask) => mask.intersect_path(&outline, sk::FillRule::Winding, true, ts),
            None => {
                let mut first = sk::Mask::new(w, h)?;
                first.fill_path(&outline, sk::FillRule::Winding, true, ts);
                mask = Some(first);
            }
        }
    }
    let mask = mask.as_ref();
    let mut drew = false;
    for item in &job.items {
        let ts = transform(&item.ts).post_concat(shift);
        match &item.geometry {
            Geometry::Path(steps) => {
                let Some(outline) = path_of(steps) else { continue };
                let bounds = outline.bounds();
                let stroke = item.stroke.as_ref().map(|s| {
                    let dash = if s.dash.iter().any(|d| *d > 0.) && s.dash.len() >= 2 {
                        sk::StrokeDash::new(s.dash.clone(), s.offset)
                    } else {
                        None
                    };
                    let line = sk::Stroke {
                        width: s.width,
                        line_cap: if s.round_cap {
                            sk::LineCap::Round
                        } else if s.square_cap {
                            sk::LineCap::Square
                        } else {
                            sk::LineCap::Butt
                        },
                        line_join: if s.round_join { sk::LineJoin::Round } else { sk::LineJoin::Miter },
                        dash,
                        ..sk::Stroke::default()
                    };
                    (s, line)
                });
                if item.shadow {
                    // Of what is filled; of the line itself when nothing is.
                    let cast = if item.fill.is_some() {
                        Some(outline.clone())
                    } else {
                        stroke.as_ref().and_then(|(_, line)| outline.stroke(line, job.scale.max(1.)))
                    };
                    if let Some(cast) = cast {
                        shadow(&mut pixmap, &cast, ts, mask, item.opacity, job.scale);
                    }
                }
                if let Some(fill) = &item.fill {
                    fill_outline(&mut pixmap, &outline, fill, bounds, ts, mask, item.opacity);
                }
                if let Some((s, line)) = &stroke {
                    match &s.paint {
                        Fill::Hatch { .. } => {
                            if let Some(wide) = outline.stroke(line, job.scale.max(1.)) {
                                fill_outline(&mut pixmap, &wide, &s.paint, bounds, ts, mask, item.opacity);
                            }
                        }
                        paint => {
                            if let Some(paint) = shader(paint, bounds, item.opacity) {
                                pixmap.stroke_path(&outline, &paint, line, ts, mask);
                            }
                        }
                    }
                }
                drew = true;
            }
            Geometry::Image { x, y, w: iw, h: ih, source, smooth } => {
                let Some(picture) = decode(source) else { continue };
                let Some(rect) = sk::Rect::from_xywh(*x, *y, *iw, *ih) else { continue };
                let place = sk::Transform::from_row(iw / picture.width() as f32, 0., 0., ih / picture.height() as f32, *x, *y);
                let quality = if *smooth { sk::FilterQuality::Bilinear } else { sk::FilterQuality::Nearest };
                let mut paint = sk::Paint { anti_alias: true, ..sk::Paint::default() };
                paint.shader = sk::Pattern::new(picture.as_ref(), sk::SpreadMode::Pad, quality, item.opacity.clamp(0., 1.), place);
                pixmap.fill_rect(rect, &paint, ts, mask);
                drew = true;
            }
        }
    }
    if !drew {
        return None;
    }
    // Premultiplied RGBA to gpui's BGRA.
    let mut bgra = pixmap.take();
    for pixel in bgra.chunks_exact_mut(4) {
        let a = pixel[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut pixel[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
        pixel.swap(0, 2);
    }
    Some(Raster { bgra, width: w, height: h })
}

/// Feeds a JSON value to a hasher without making its text.
pub fn hash_value(value: &Value, hasher: &mut impl Hasher) {
    match value {
        Value::Null => 0u8.hash(hasher),
        Value::Bool(b) => (1u8, b).hash(hasher),
        Value::Number(n) => (2u8, n.as_f64().unwrap_or(0.).to_bits()).hash(hasher),
        Value::String(s) => (3u8, s).hash(hasher),
        Value::Array(items) => {
            (4u8, items.len()).hash(hasher);
            for item in items {
                hash_value(item, hasher);
            }
        }
        Value::Object(map) => {
            (5u8, map.len()).hash(hasher);
            for (k, v) in map {
                k.hash(hasher);
                hash_value(v, hasher);
            }
        }
    }
}

/// A sprite ready to paint.
#[derive(Clone)]
pub struct Sprite {
    pub image: Arc<RenderImage>,
    /// Its top left, in the display's pixels from the drawing's top left.
    pub origin: (i32, i32),
    pub size: (u32, u32),
    used: u64,
}

/// How many page renders a sprite is kept after it was last painted (a
/// figure scrolled out of view and back keeps its pictures for a moment).
const KEEP_RENDERS: u64 = 240;
/// The most the open page's sprites hold, in bytes; past it, the least recently painted go first.
const BUDGET: usize = 96 << 20;

/// The open page's sprites, by content.
#[derive(Default)]
pub struct Sprites {
    ready: HashMap<u64, Sprite>,
    pending: HashSet<u64>,
    /// Nothing to show for these (a picture that can't be read).
    empty: HashSet<u64>,
    render: u64,
    bytes: usize,
    retired: Vec<Arc<RenderImage>>,
    /// Shapes' content hashes, by the frame they belong to (a frame's shapes don't change): the frame, and each shape's address.
    hashes: HashMap<usize, (Rc<Vec<Value>>, HashMap<usize, u64>)>,
    /// Sprites made since the page opened (verification runs).
    pub made: usize,
}

/// A sprite's place in the cache.
pub enum Slot {
    Ready(Sprite),
    /// Being made, or nothing to show.
    Wait,
    Missing,
}

impl Sprites {
    /// A page render begins: sprites not painted lately are let go. The pictures to drop from the window's atlas.
    pub fn begin(&mut self) -> Vec<Arc<RenderImage>> {
        self.render += 1;
        let render = self.render;
        let mut old: Vec<(u64, u64)> =
            self.ready.iter().map(|(key, s)| (*key, s.used)).filter(|(_, used)| used + KEEP_RENDERS < render).collect();
        if self.bytes > BUDGET {
            let mut by_age: Vec<(u64, u64)> =
                self.ready.iter().map(|(key, s)| (*key, s.used)).filter(|(_, used)| *used + 1 < render).collect();
            by_age.sort_by_key(|(_, used)| *used);
            let mut bytes = self.bytes;
            for (key, used) in by_age {
                if bytes <= BUDGET {
                    break;
                }
                bytes -= self.ready.get(&key).map_or(0, |s| s.size.0 as usize * s.size.1 as usize * 4);
                old.push((key, used));
            }
        }
        for (key, _) in old {
            if let Some(sprite) = self.ready.remove(&key) {
                self.bytes = self.bytes.saturating_sub(sprite.size.0 as usize * sprite.size.1 as usize * 4);
                self.retired.push(sprite.image);
            }
        }
        // Frames no longer shown take their shapes' hashes with them.
        self.hashes.retain(|_, (frame, _)| Rc::strong_count(frame) > 1);
        if self.empty.len() > 2000 {
            self.empty.clear();
        }
        std::mem::take(&mut self.retired)
    }

    pub fn slot(&mut self, key: u64) -> Slot {
        if let Some(sprite) = self.ready.get_mut(&key) {
            sprite.used = self.render;
            return Slot::Ready(sprite.clone());
        }
        if self.pending.contains(&key) || self.empty.contains(&key) { Slot::Wait } else { Slot::Missing }
    }

    pub fn start(&mut self, key: u64) {
        self.pending.insert(key);
    }

    /// The sprite for `key`, made (or found to be nothing).
    pub fn finish(&mut self, key: u64, job_origin: (i32, i32), raster: Option<Raster>) -> Option<Sprite> {
        self.pending.remove(&key);
        let made = raster.and_then(|r| {
            let size = (r.width, r.height);
            let buffer = image::RgbaImage::from_raw(r.width, r.height, r.bgra)?;
            Some(Sprite { image: Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])), origin: job_origin, size, used: self.render })
        });
        match made {
            Some(sprite) => {
                self.bytes += sprite.size.0 as usize * sprite.size.1 as usize * 4;
                self.made += 1;
                if let Some(old) = self.ready.insert(key, sprite.clone()) {
                    self.bytes = self.bytes.saturating_sub(old.size.0 as usize * old.size.1 as usize * 4);
                    self.retired.push(old.image);
                }
                Some(sprite)
            }
            None => {
                self.empty.insert(key);
                None
            }
        }
    }

    /// A shape's content hash, worked out once per frame (`frame`'s shapes are immutable while it's shown).
    pub fn content(&mut self, frame: &Rc<Vec<Value>>, shape: &Value) -> u64 {
        let entry = self.hashes.entry(Rc::as_ptr(frame) as usize).or_insert_with(|| (frame.clone(), HashMap::new()));
        *entry.1.entry(shape as *const Value as usize).or_insert_with(|| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            hash_value(shape, &mut hasher);
            hasher.finish()
        })
    }

    /// Sprites ready, and being made (verification runs).
    pub fn counts(&self) -> (usize, usize) {
        (self.ready.len(), self.pending.len())
    }
}

/// The rasterizer's own checks, as (what, held): run by the unit test here
/// and by the Learn check (applets' tests aren't built alone).
pub fn raster_checks() -> Vec<(&'static str, bool)> {
    fn rect(x: f32, y: f32, w: f32, h: f32) -> Vec<Step> {
        vec![Step::Move(x, y), Step::Line(x + w, y), Step::Line(x + w, y + h), Step::Line(x, y + h), Step::Close]
    }
    fn pixel(r: &Raster, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * r.width + x) * 4) as usize;
        [r.bgra[i + 2], r.bgra[i + 1], r.bgra[i], r.bgra[i + 3]]
    }
    const ID: [f32; 6] = [1., 0., 0., 1., 0., 0.];
    let plain =
        |geometry: Geometry, fill: Option<Fill>, opacity: f32, shadow: bool| Item { geometry, ts: ID, fill, stroke: None, opacity, shadow };
    let job = |items: Vec<Item>, clips: Vec<Clip>, size: (u32, u32)| Job { items, clips, origin: (0, 0), size, scale: 1. };
    let mut out = Vec::new();

    let across = Fill::Linear { from: (0., 0.), to: (1., 0.), boxed: true, stops: vec![(0., [255, 0, 0, 255]), (1., [0, 0, 255, 255])] };
    match rasterize(&job(vec![plain(Geometry::Path(rect(10., 10., 80., 20.)), Some(across), 1., false)], vec![], (100, 40))) {
        Some(r) => {
            let (left, right) = (pixel(&r, 12, 20), pixel(&r, 88, 20));
            out.push((
                "a gradient runs across its shape's box",
                left[0] > 230 && left[2] < 30 && left[3] == 255 && right[2] > 230 && right[0] < 30,
            ));
            out.push(("outside the shape is clear", pixel(&r, 2, 2)[3] == 0));
        }
        None => out.push(("a gradient-filled shape is drawn", false)),
    }

    let diamond = vec![Step::Move(60., 20.), Step::Line(20., 60.), Step::Line(-20., 20.), Step::Line(20., -20.), Step::Close];
    let clipped = job(
        vec![plain(Geometry::Path(rect(0., 0., 40., 40.)), Some(Fill::Solid([0, 255, 0, 255])), 0.5, false)],
        vec![Clip { steps: diamond, ts: ID }, Clip { steps: rect(0., 0., 20., 40.), ts: ID }],
        (40, 40),
    );
    match rasterize(&clipped) {
        Some(r) => out.push((
            "clips keep shapes inside them, one inside the other",
            pixel(&r, 10, 20) == [0, 255, 0, 128] && pixel(&r, 30, 20)[3] == 0,
        )),
        None => out.push(("a clipped shape is drawn", false)),
    }

    let lines = Fill::Hatch { angle: 0., gap: 10., color: [255, 255, 255, 255], width: 2. };
    match rasterize(&job(vec![plain(Geometry::Path(rect(0., 0., 40., 40.)), Some(lines), 1., false)], vec![], (40, 40))) {
        // Lines along y = 5, 15, 25, 35; clear between them.
        Some(r) => out.push((
            "a hatch draws its lines a gap apart",
            pixel(&r, 20, 5)[3] > 200 && pixel(&r, 20, 15)[3] > 200 && pixel(&r, 20, 10)[3] == 0,
        )),
        None => out.push(("a hatched shape is drawn", false)),
    }

    use base64::Engine as _;
    let data = base64::engine::general_purpose::STANDARD.encode([255u8, 0, 0, 255, 0, 0, 255, 255]);
    let picture =
        Geometry::Image { x: 0., y: 0., w: 40., h: 20., source: Source::Pixels { width: 2, height: 1, base64: data }, smooth: false };
    match rasterize(&job(vec![plain(picture, None, 1., false)], vec![], (40, 20))) {
        Some(r) => {
            out.push(("a picture's pixels stay sharp", pixel(&r, 19, 10) == [255, 0, 0, 255] && pixel(&r, 20, 10) == [0, 0, 255, 255]))
        }
        None => out.push(("a picture is drawn", false)),
    }

    match rasterize(&job(
        vec![plain(Geometry::Path(rect(10., 10., 20., 10.)), Some(Fill::Solid([200, 200, 200, 255])), 1., true)],
        vec![],
        (40, 40),
    )) {
        Some(r) => {
            let under = pixel(&r, 20, 22);
            out.push((
                "a shadow falls dark below its shape, never coloured",
                under[3] > 20 && under[..3] == [0, 0, 0] && pixel(&r, 20, 15) == [200, 200, 200, 255] && pixel(&r, 20, 4)[3] == 0,
            ));
        }
        None => out.push(("a shape with a shadow is drawn", false)),
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_rasterizer_draws_what_gpui_cant() {
        for (what, held) in super::raster_checks() {
            assert!(held, "{what}");
        }
    }
}
