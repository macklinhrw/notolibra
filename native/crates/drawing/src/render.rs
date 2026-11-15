//! Rasterizes paint operations (`src/drawings/render.ts`, the canvas
//! renderer): canvas tiles, embed previews and PNG export all draw through
//! [`render_shapes`] into a [`Raster`]. Frames clip their contents, which
//! paint right after them, so frames act as containers without nested
//! coordinate systems. Opacity applies per operation (the canvas's
//! `globalAlpha`), as in the Electron app.

use crate::geometry::{geometry_bounds, visual_bounds};
use crate::model::{Palette, Shape, ShapeKind};
use crate::paint::{Paint, PaintOp, PathOp, paint_shape};
use canvas_core::geom::{Rect, overlaps};
use canvas_core::raster::kurbo::{Affine, BezPath, Rect as KRect};
use canvas_core::raster::{Pixmap, Raster, Rgba, StrokeStyle};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, Weak};

/// A decoded attachment for an image shape, or `None` while it loads (a placeholder shows).
pub type Images<'a> = &'a (dyn Fn(&str) -> Option<Arc<Pixmap>> + Sync);

/// Paint for immutable shapes, shared by every thread that renders them: computing paint
/// (ink outlines, text layout) costs far more than drawing it, and a shape's paint is the
/// same at every zoom. Keyed by the shape's allocation, with a weak reference so a freed
/// shape's address is never mistaken for another's.
#[derive(Default)]
pub struct PaintCache {
    entries: Mutex<HashMap<usize, (Weak<Shape>, Arc<Paint>)>>,
}

impl PaintCache {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn get(&self, shape: &Arc<Shape>, palette: &'static Palette) -> Arc<Paint> {
        let key = Arc::as_ptr(shape) as usize;
        if let Some((weak, paint)) = self.entries.lock().expect("paint cache").get(&key)
            && weak.upgrade().is_some_and(|live| Arc::ptr_eq(&live, shape))
        {
            return paint.clone();
        }
        let paint = Arc::new(paint_shape(shape, palette));
        let mut entries = self.entries.lock().expect("paint cache");
        if entries.len() > 4096 && entries.len().is_power_of_two() {
            entries.retain(|_, (weak, _)| weak.strong_count() > 0);
        }
        entries.insert(key, (Arc::downgrade(shape), paint.clone()));
        paint
    }
    /// Forgets everything (fonts or palette changed).
    pub fn clear(&self) {
        self.entries.lock().expect("paint cache").clear();
    }
}

fn hatch(raster: &mut Raster, clip: &BezPath, color: Rgba, [x, y, w, h]: [f64; 4]) {
    raster.push_clip(clip);
    let mut lines = BezPath::new();
    let mut offset = -h;
    while offset < w {
        lines.move_to((x + offset, y + h));
        lines.line_to((x + offset + h, y));
        offset += 9.0;
    }
    raster.stroke(&lines, color, &StrokeStyle { width: 1.6, dash: None });
    raster.pop();
}

/// Draws one shape's paint under `base` (page → pixels), at `alpha` (0.3 dims erased shapes).
/// `without_text` leaves out the text and its decorations, which the text field draws while editing.
pub fn render_paint(raster: &mut Raster, paint: &Paint, base: Affine, images: Images, alpha: f64, without_text: bool) {
    raster.set_transform(base * paint.transform());
    let opacity = paint.opacity * alpha;
    let tint = |color: Rgba, alpha: f64| color.with_alpha((opacity * alpha) as f32);
    for op in &paint.ops {
        if without_text && op.is_text() {
            continue;
        }
        match op {
            PaintOp::Path(PathOp { path, fill, stroke, width, dash, alpha, hatch: pattern, .. }) => {
                if let Some(fill) = fill {
                    raster.fill(path, tint(*fill, *alpha));
                    if let Some(pattern) = pattern {
                        hatch(raster, path, tint(pattern.color, 0.9), pattern.bounds);
                    }
                }
                if let Some(stroke) = stroke {
                    raster.stroke(path, tint(*stroke, *alpha), &StrokeStyle { width: *width, dash: dash.clone() });
                }
            }
            PaintOp::Text { runs, .. } => {
                for run in runs {
                    let shaped = canvas_core::text::shape(run.font.face, run.font.size, &run.text);
                    raster.text(&shaped, run.x, run.y, tint(run.color, run.alpha));
                }
            }
            PaintOp::Image { src, x, y, w, h } => {
                let rect = KRect::new(*x, *y, x + w, y + h);
                match images(src) {
                    Some(image) => raster.image(&image, rect, opacity as f32),
                    None => {
                        let placeholder = canvas_core::raster::rect_path(rect);
                        raster.fill(&placeholder, Rgba { r: 128, g: 128, b: 140, a: 31 }.with_alpha(opacity as f32));
                        raster.stroke(
                            &placeholder,
                            Rgba { r: 128, g: 128, b: 140, a: 128 }.with_alpha(opacity as f32),
                            &StrokeStyle { width: 1.0, dash: Some(vec![6.0, 4.0]) },
                        );
                    }
                }
            }
        }
    }
}

/// Which shapes to leave out, dim or draw without text.
#[derive(Default)]
pub struct SceneOptions<'a> {
    pub skip: Option<&'a HashSet<String>>,
    pub dim: Option<&'a HashSet<String>>,
    pub editing: Option<&'a str>,
}

/// Paints shapes (all of a page, in z-order) that meet `view`. A frame's children paint right
/// after it, clipped to it.
pub fn render_shapes(
    raster: &mut Raster,
    shapes: &[Arc<Shape>],
    view: Rect,
    base: Affine,
    palette: &'static Palette,
    cache: &PaintCache,
    images: Images,
    options: &SceneOptions,
) {
    let frames: HashMap<&str, &Arc<Shape>> =
        shapes.iter().filter(|s| matches!(s.kind, ShapeKind::Frame { .. })).map(|s| (s.id.as_str(), s)).collect();
    let mut children: HashMap<&str, Vec<&Arc<Shape>>> = HashMap::new();
    for shape in shapes {
        if let Some(frame) = shape.frame.as_deref()
            && frames.contains_key(frame)
        {
            children.entry(frame).or_default().push(shape);
        }
    }
    let draw = |raster: &mut Raster, shape: &Arc<Shape>| {
        if options.skip.is_some_and(|skip| skip.contains(&shape.id)) || !overlaps(visual_bounds(shape), view) {
            return;
        }
        let paint = cache.get(shape, palette);
        let dim = options.dim.is_some_and(|dim| dim.contains(&shape.id));
        render_paint(raster, &paint, base, images, if dim { 0.3 } else { 1.0 }, options.editing == Some(shape.id.as_str()));
    };
    for shape in shapes {
        if shape.frame.as_deref().is_some_and(|frame| frames.contains_key(frame)) {
            continue;
        }
        draw(raster, shape);
        let ShapeKind::Frame { w, h, .. } = shape.kind else { continue };
        let Some(inside) = children.get(shape.id.as_str()) else { continue };
        if !overlaps(geometry_bounds(shape), view) {
            continue;
        }
        raster.set_transform(base * Affine::translate((shape.x, shape.y)) * Affine::rotate(shape.rotation));
        raster.push_clip(&canvas_core::raster::rect_path(KRect::new(0.0, 0.0, w, h)));
        for child in inside {
            draw(raster, child);
        }
        raster.pop();
    }
}

/// Renders `view` (page units) into a `width` × `height` pixmap at `scale` pixels per unit.
#[allow(clippy::too_many_arguments)]
pub fn render_view(
    shapes: &[Arc<Shape>],
    view: Rect,
    scale: f64,
    width: u16,
    height: u16,
    background: Option<Rgba>,
    palette: &'static Palette,
    cache: &PaintCache,
    images: Images,
    options: &SceneOptions,
) -> Pixmap {
    let mut raster = Raster::new(width, height);
    if let Some(background) = background {
        raster.clear(background);
    }
    let base = Affine::scale(scale) * Affine::translate((-view.x, -view.y));
    render_shapes(&mut raster, shapes, view, base, palette, cache, images, options);
    raster.finish()
}
