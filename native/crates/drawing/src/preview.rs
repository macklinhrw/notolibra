//! Embed previews and image export, off the UI thread (`preview.worker.ts`,
//! `previews.ts`, and the editor's `exportPng`/`exportSvg`).
//!
//! A preview is a PNG of a drawing's first page (or one named frame, cropped
//! to its edges), rendered with the canvas's own renderer and fonts at the
//! embed's size tier, and stored in the [`PreviewCache`] under the file's
//! SHA-256: a note never mounts an editor, and a cache hit reads no drawing.
//! [`Previews`] runs renders on two threads, newest request first; requests
//! for one drawing, tier and frame join the waiting render, and jobs read the
//! file when they start, so a drawing being edited has at most one render
//! running and one waiting. Notes the drawing renderer doesn't read (boards)
//! render through a host-supplied renderer on the same threads and cache
//! ([`Previews::with_other`]).

use crate::format::parse_drawing;
use crate::geometry::{fit_shape, geometry_bounds, visual_bounds};
use crate::model::{DARK_PALETTE, Shape, ShapeKind};
use crate::preview_cache::{MAX_PIXELS, PADDING, PreviewCache, RENDERER, key};
use crate::render::{Images, PaintCache, SceneOptions, render_view};
use crate::svg::{SvgOptions, render_svg};
use canvas_core::geom::{Rect, expand, union};
use canvas_core::raster::{Pixmap, encode_png};
use canvas_core::tiles::{Workers, job_key};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// The drawing file's revision: the hex SHA-256 of its text, as the vault scan reports it.
pub fn revision(content: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(content.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// The shapes an embed shows, laid out for these fonts, and the box it crops to.
pub fn embed_scene(content: &str, frame: Option<&str>) -> Result<(Vec<Arc<Shape>>, Rect), String> {
    let parsed = parse_drawing(content).map_err(|error| error.to_string())?;
    // Text lays out for these fonts, as the editor does when it opens the drawing.
    let shapes: Vec<Shape> = parsed.shapes.iter().map(|shape| fit_shape(shape).unwrap_or_else(|| shape.clone())).collect();
    let first = parsed.pages.first().map(|page| page.id.clone());
    let target = frame.and_then(|name| shapes.iter().find(|s| matches!(&s.kind, ShapeKind::Frame { name: n, .. } if n == name)).cloned());
    let visible: Vec<Arc<Shape>> = match &target {
        Some(target) => shapes.into_iter().filter(|s| s.id == target.id || s.frame.as_deref() == Some(&target.id)).map(Arc::new).collect(),
        None => shapes.into_iter().filter(|s| s.page.clone().or_else(|| first.clone()) == first).map(Arc::new).collect(),
    };
    let bounds = match &target {
        Some(target) => Some(geometry_bounds(target)),
        None => union(visible.iter().map(|s| visual_bounds(s))).map(|b| expand(b, PADDING)),
    };
    Ok((visible, bounds.unwrap_or(Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 })))
}

/// Renders an embed preview at `tier` device pixels wide (bounded at four megapixels).
pub fn render_preview(content: &str, tier: u32, frame: Option<&str>, cache: &PaintCache, images: Images) -> Result<Pixmap, String> {
    let (shapes, bounds) = embed_scene(content, frame)?;
    let scale = (tier as f64 / bounds.w).min((MAX_PIXELS / (bounds.w * bounds.h)).sqrt());
    let (width, height) = ((bounds.w * scale).ceil().clamp(1.0, 16_000.0) as u16, (bounds.h * scale).ceil().clamp(1.0, 16_000.0) as u16);
    Ok(render_view(&shapes, bounds, scale, width, height, None, &DARK_PALETTE, cache, images, &SceneOptions::default()))
}

/// `exportPng`: the shapes on the page background, a 16-unit margin, `scale`× (bounded at 16 megapixels).
pub fn export_png(shapes: &[Arc<Shape>], scale: f64, background: bool, cache: &PaintCache, images: Images) -> Option<Vec<u8>> {
    let bounds = expand(union(shapes.iter().map(|s| visual_bounds(s)))?, 16.0);
    let ratio = scale.min((16_000_000.0 / (bounds.w * bounds.h)).sqrt());
    let (width, height) = ((bounds.w * ratio).ceil().clamp(1.0, 32_000.0) as u16, (bounds.h * ratio).ceil().clamp(1.0, 32_000.0) as u16);
    let background = background.then(|| crate::paint::css(DARK_PALETTE.background));
    Some(encode_png(&render_view(shapes, bounds, ratio, width, height, background, &DARK_PALETTE, cache, images, &SceneOptions::default())))
}

/// `exportSvg`: the same box, with images as data URLs from `image`.
pub fn export_svg(shapes: &[Arc<Shape>], background: bool, cache: &PaintCache, image: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let bounds = expand(union(shapes.iter().map(|s| visual_bounds(s)))?, 16.0);
    let background = background.then(|| crate::paint::css(DARK_PALETTE.background));
    Some(render_svg(shapes, &DARK_PALETTE, cache, bounds, &SvgOptions { background, scale: 1.0, image }))
}

/// What a finished render gives its waiters: the stored file, or why it failed.
pub type Done = Box<dyn FnOnce(Result<PathBuf, String>) + Send>;

/// One drawing, size tier and frame.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Slot {
    pub path: PathBuf,
    pub tier: u32,
    pub frame: Option<String>,
}

/// The preview renderer: two worker threads, the cache, and the waiting requests per slot.
pub struct Previews {
    cache: Arc<PreviewCache>,
    paint: Arc<PaintCache>,
    workers: Workers,
    waiting: Arc<Mutex<HashMap<Slot, Vec<Done>>>>,
    images: Arc<dyn Fn(&std::path::Path, &str) -> Option<Arc<Pixmap>> + Send + Sync>,
    other: Option<Arc<Other>>,
}

/// Renders a note that isn't a drawing (an artboard) at a tier, from its path and text; `None`
/// for notes it doesn't draw.
pub type Other = dyn Fn(&std::path::Path, &str, u32) -> Option<Result<Pixmap, String>> + Send + Sync;

impl Previews {
    /// `images` loads an image shape's attachment for the drawing at the given path.
    pub fn new(cache: PreviewCache, images: impl Fn(&std::path::Path, &str) -> Option<Arc<Pixmap>> + Send + Sync + 'static) -> Self {
        let threads = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 2));
        Self {
            cache: Arc::new(cache),
            paint: Arc::new(PaintCache::new()),
            workers: Workers::new("drawing-preview", threads),
            waiting: Arc::default(),
            images: Arc::new(images),
            other: None,
        }
    }

    /// Also renders the notes `other` draws (artboards embed through the same previews:
    /// `preview.worker.ts`), on the same threads, cache and keys.
    pub fn with_other(
        mut self,
        other: impl Fn(&std::path::Path, &str, u32) -> Option<Result<Pixmap, String>> + Send + Sync + 'static,
    ) -> Self {
        self.other = Some(Arc::new(other));
        self
    }

    pub fn cache(&self) -> &PreviewCache {
        &self.cache
    }

    /// Renders and stores a preview of the drawing file at `slot.path` as it is when the job
    /// starts; `done` gets the stored file. A request for a slot that is already waiting joins it.
    pub fn request(&self, slot: Slot, done: Done) {
        let fresh = {
            let mut waiting = self.waiting.lock().expect("waiting");
            let list = waiting.entry(slot.clone()).or_default();
            list.push(done);
            list.len() == 1
        };
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&slot, &mut hasher);
        let job = std::hash::Hasher::finish(&hasher);
        let (cache, paint, waiting, images, other) =
            (self.cache.clone(), self.paint.clone(), self.waiting.clone(), self.images.clone(), self.other.clone());
        let run = move || {
            // Waiters that joined before the job started get this render; later ones queue another.
            let waiters = waiting.lock().expect("waiting").remove(&slot).unwrap_or_default();
            if waiters.is_empty() {
                return;
            }
            let result = (|| {
                let content = std::fs::read_to_string(&slot.path).map_err(|_| "The drawing could not be read.".to_string())?;
                let revision = revision(&content);
                let key = key(&revision, RENDERER, slot.tier, slot.frame.as_deref());
                if let Some(file) = cache.file(&key).filter(|file| file.is_file()) {
                    return Ok(file);
                }
                let pixmap = match other.as_ref().and_then(|other| other(&slot.path, &content, slot.tier)) {
                    Some(rendered) => rendered?,
                    None => {
                        let lookup = |src: &str| images(&slot.path, src);
                        render_preview(&content, slot.tier, slot.frame.as_deref(), &paint, &lookup)?
                    }
                };
                cache.store(&key, &encode_png(&pixmap))
            })();
            for done in waiters {
                done(result.clone());
            }
        };
        // Newest first; a slot already queued moves to the front.
        let _ = fresh;
        self.workers.push(job_key(&[job]), run);
    }
}

/// What a save writes in the header besides shapes (`DrawingView`'s `commit`): the first page's
/// extent and each frame's box by name. `frames[name] = box` runs over the shapes in reverse, so
/// a repeated name keeps its first place and the earliest frame's box, as a JavaScript object does.
pub fn save_extras(shapes: &[Arc<Shape>], pages: &[crate::model::PageRecord]) -> crate::format::SerializeExtras {
    let first = pages.first().map(|p| p.id.clone());
    let extent = union(shapes.iter().filter(|s| s.page.clone().or_else(|| first.clone()) == first).map(|s| visual_bounds(s)));
    let mut frames: Vec<(String, crate::format::Bounds)> = Vec::new();
    for shape in shapes.iter().rev() {
        if let ShapeKind::Frame { name, .. } = &shape.kind {
            let name = if name.is_empty() { "Frame".to_owned() } else { name.clone() };
            let b = geometry_bounds(shape);
            match frames.iter_mut().find(|(n, _)| *n == name) {
                Some(entry) => entry.1 = [b.x, b.y, b.w, b.h],
                None => frames.push((name, [b.x, b.y, b.w, b.h])),
            }
        }
    }
    crate::format::SerializeExtras { bounds: extent.map(|b| [b.x, b.y, b.w, b.h]), frames }
}

/// A whole drawing note for `shapes` and `pages` with nothing else kept (new drawings, tests).
pub fn new_document(shapes: &[Arc<Shape>], pages: &[crate::model::PageRecord]) -> String {
    let kept = crate::format::Kept { frontmatter: "", notes: "", unknown: &[] };
    let mut cache = crate::format::RecordCache::default();
    crate::format::serialize_drawing_cached(kept, shapes, pages, &save_extras(shapes, pages), &mut cache)
}
