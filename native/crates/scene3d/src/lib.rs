//! A software rasterizer for the explainer format's 3D scenes: the `scene3d`
//! shape of a figure's frame (docs/learn-visuals.md → 3D), drawn to pixels
//! with a depth buffer and per-pixel lighting. No gpui and no GPU, so a scene
//! looks the same in the app, in an agent's preview and on every machine; the
//! browser runtime's `scene3d-raster.js` is the same algorithm.
//!
//! ```no_run
//! use scene3d::{Geometry, Quality, Renderer, Scene};
//! # fn frame_shape() -> &'static str { "{}" }
//! # fn fetch(_: &str) -> Option<Geometry> { None }
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let scene: Scene = serde_json::from_str(frame_shape())?;
//! let mut renderer = Renderer::new();          // keep it: it holds the prepared geometry
//! for id in renderer.missing(&scene) {         // buffers this renderer hasn't seen
//!     if let Some(geometry) = fetch(&id) { renderer.insert(&id, &geometry); }
//! }
//! let image = renderer.render(&scene, 1280, 800, Quality::Rest);
//! let sprite = image.to_bgra_premultiplied();  // what gpui's sprites take
//! # Ok(()) }
//! ```
//!
//! **What is drawn.** Objects of a buffer the renderer doesn't hold are
//! skipped (never an error). Opaque objects go first, by `order`, meshes
//! before lines and points, near to far, writing depth; then those with
//! `opacity` under 1, by `order`, far to near (and each mesh's triangles far
//! to near), blended without writing depth. The depth test is `<=`, as
//! Three.js's. Lines and points are drawn slightly towards the camera so they
//! don't fight a surface they lie on.
//!
//! **Light.** Lit meshes: `albedo × (ambient + Σ light × max(N·L, 0))` plus a
//! small fixed highlight, per sample, in linear light; colours are encoded to
//! sRGB at the end. `lit: false` is the colour as written.
//!
//! **Pixels.** [`Image`] is RGBA, 8 bits a channel, sRGB, with straight (not
//! premultiplied) alpha, rows top to bottom: the layout of a canvas's
//! `ImageData`. Where nothing was drawn and the scene has no `background`,
//! pixels are transparent black.
//!
//! **Coincident surfaces.** Where two objects' surfaces lie in one another
//! (their depths within a few steps of the depth buffer's precision), the
//! object later in the scene is drawn, in every sample and from every angle:
//! no z-fighting, and no flicker as a camera turns.
//!
//! **Threads.** Rendering uses the current rayon pool (the global one unless
//! called inside `ThreadPool::install`). The bytes are the same on any number
//! of threads.

// `!(v > 0.0)` is how this crate says "not positive, or not a number": malformed input must never
// reach a pixel, and the browser's rasterizer writes the same tests.
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::chunks_exact_to_as_chunks)]

mod color;
mod geometry;
mod raster;
mod scene;
pub mod shapes;

pub use color::{linear_to_srgb, srgb_to_linear};
pub use scene::{Geometry, IDENTITY, Kind, Light, Object, Scene, Side, parse_hex};

use geometry::Prepared;
use std::collections::HashMap;
use std::sync::Arc;

/// A point of the world whose view is asked of a picture ([`Renderer::render_probed`]): a label's.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Probe {
    pub point: [f64; 3],
    /// Objects (by their place in the scene's `objects`) whose surfaces don't hide it: those the point is
    /// inside, so a label at a mesh's middle is seen through the mesh itself and hidden only by another.
    pub inside: Vec<u32>,
}

impl From<[f64; 3]> for Probe {
    fn from(point: [f64; 3]) -> Self {
        Probe { point, inside: Vec::new() }
    }
}

/// How finely a frame is sampled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Quality {
    /// 2 × 2 samples a pixel: a still picture.
    #[default]
    Rest,
    /// One sample a pixel: while a drag or an animation runs.
    Interactive,
}

/// A rendered picture: `width * height * 4` bytes of sRGB RGBA with straight
/// alpha, rows top to bottom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl Image {
    /// The pixels as BGRA with premultiplied alpha (gpui's sprites).
    pub fn to_bgra_premultiplied(&self) -> Vec<u8> {
        let mut out = self.data.clone();
        rgba_to_bgra_premultiplied(&mut out);
        out
    }

    /// The pixels as BGRA with straight alpha, without a copy: what gpui's
    /// images are made from (the app's figure sprites).
    pub fn into_bgra(mut self) -> Vec<u8> {
        for px in self.data.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        self.data
    }

    /// As [`Image::to_bgra_premultiplied`], without a copy.
    pub fn into_bgra_premultiplied(mut self) -> Vec<u8> {
        rgba_to_bgra_premultiplied(&mut self.data);
        self.data
    }
}

/// RGBA with straight alpha to BGRA with premultiplied alpha, in place.
pub fn rgba_to_bgra_premultiplied(data: &mut [u8]) {
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u32;
        let m = |v: u8| ((v as u32 * a + 127) / 255) as u8;
        let (r, g, b) = (m(px[0]), m(px[1]), m(px[2]));
        px[0] = b;
        px[1] = g;
        px[2] = r;
    }
}

/// A rasterizer and the geometry it has prepared, by buffer id.
///
/// Buffer ids are never reused by the engine, so a prepared buffer stays
/// right for as long as it is kept; [`Renderer::retain`] drops those a host
/// no longer draws.
///
/// A clone shares the prepared geometry (it copies the ids, not the
/// triangles): a host renders off its UI thread with a clone, and keeps
/// inserting into its own.
#[derive(Default, Clone)]
pub struct Renderer {
    cache: HashMap<String, Arc<Prepared>>,
}

impl Renderer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the buffer `id` is prepared.
    pub fn contains(&self, id: &str) -> bool {
        self.cache.contains_key(id)
    }

    /// The buffer ids of `scene` that aren't prepared yet, each once, in the scene's order.
    pub fn missing(&self, scene: &Scene) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for o in &scene.objects {
            if !self.cache.contains_key(&o.geometry) && !out.contains(&o.geometry) {
                out.push(o.geometry.clone());
            }
        }
        out
    }

    /// Prepares the buffer `id` (replacing one of that id). The rest of the
    /// preparation (normals when the buffer has none, a wireframe's edges)
    /// happens the first time a frame needs it, then is kept.
    pub fn insert(&mut self, id: &str, geometry: &Geometry) {
        self.cache.insert(id.to_string(), Arc::new(Prepared::new(geometry)));
    }

    pub fn remove(&mut self, id: &str) {
        self.cache.remove(id);
    }

    /// Keeps only the buffers `keep` says to.
    pub fn retain(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.cache.retain(|id, _| keep(id));
    }

    /// The number of prepared buffers.
    pub fn len(&self) -> usize {
        self.cache.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cache.is_empty()
    }

    /// Draws `scene` at `width` × `height` pixels with the buffers prepared so far.
    pub fn render(&self, scene: &Scene, width: u32, height: u32, quality: Quality) -> Image {
        self.render_probed(scene, width, height, quality, &[]).0
    }

    /// [`Renderer::render`], and how much of each of `probes` (points of the
    /// world, as a label's) can be seen in that picture: 1 with nothing in
    /// front of it, 0 behind an opaque surface, between where a surface's
    /// edge crosses it (the share of five taps, the point and a pixel and a
    /// half round it, that no surface covers). Read from the picture's own
    /// depth buffer, a little towards the camera, so a point on a surface
    /// counts as seen. Objects that don't write depth (those with `opacity`
    /// under 1) hide nothing, nor does an object a probe says it is `inside`
    /// (where that object's surface is the nearest). A point off the picture
    /// or behind the camera is 1.
    pub fn render_probed(&self, scene: &Scene, width: u32, height: u32, quality: Quality, probes: &[Probe]) -> (Image, Vec<f32>) {
        let ss = match quality {
            Quality::Rest => 2,
            Quality::Interactive => 1,
        };
        let (data, seen) = raster::render(scene, &self.cache, width as usize, height as usize, ss, probes);
        (Image { width, height, data }, seen)
    }

    /// The part of the viewport the scene's objects cover: the box round
    /// every object's bounding box as the camera sees it, as fractions of the
    /// viewport `[left, top, right, bottom]`, cut to it. `None` when nothing
    /// is drawn inside it. An object that reaches behind the camera counts
    /// as the whole viewport.
    pub fn coverage(&self, scene: &Scene) -> Option<[f64; 4]> {
        let vp = raster::view_projection(scene);
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for o in &scene.objects {
            let Some((a, b)) = self.cache.get(&o.geometry).and_then(|prep| prep.bounds) else { continue };
            if o.kind == Kind::Unknown || !(o.opacity > 0.0) || !o.matrix.iter().all(|v| v.is_finite()) {
                continue;
            }
            let m = &o.matrix;
            for corner in 0..8 {
                let p = [
                    if corner & 1 == 0 { a[0] } else { b[0] },
                    if corner & 2 == 0 { a[1] } else { b[1] },
                    if corner & 4 == 0 { a[2] } else { b[2] },
                ];
                let w = [
                    m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
                    m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
                    m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
                ];
                let c: Vec<f64> = (0..4).map(|r| vp[r] * w[0] + vp[4 + r] * w[1] + vp[8 + r] * w[2] + vp[12 + r]).collect();
                if !c.iter().all(|v| v.is_finite()) {
                    continue;
                }
                if !(c[3] > 1e-9) {
                    return Some([0.0, 0.0, 1.0, 1.0]);
                }
                let (x, y) = (c[0] / c[3] * 0.5 + 0.5, 0.5 - c[1] / c[3] * 0.5);
                lo = [lo[0].min(x), lo[1].min(y)];
                hi = [hi[0].max(x), hi[1].max(y)];
            }
        }
        let cut = [lo[0].max(0.0), lo[1].max(0.0), hi[0].min(1.0), hi[1].min(1.0)];
        (cut[0] < cut[2] && cut[1] < cut[3]).then_some(cut)
    }

    /// Fetches the buffers `scene` names that aren't prepared (`fetch(id)`;
    /// `None`: there is no such buffer, and its objects are skipped), then draws.
    pub fn render_with(
        &mut self,
        scene: &Scene,
        mut fetch: impl FnMut(&str) -> Option<Geometry>,
        width: u32,
        height: u32,
        quality: Quality,
    ) -> Image {
        for id in self.missing(scene) {
            if let Some(g) = fetch(&id) {
                self.insert(&id, &g);
            }
        }
        self.render(scene, width, height, quality)
    }
}

/// One picture, keeping nothing: `Renderer::new().render_with(…)`.
pub fn render(scene: &Scene, fetch: impl FnMut(&str) -> Option<Geometry>, width: u32, height: u32, quality: Quality) -> Image {
    Renderer::new().render_with(scene, fetch, width, height, quality)
}
