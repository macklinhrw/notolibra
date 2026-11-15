//! Pictures on the GPU for every pane that shows them (Artboard, Library,
//! and later Drawing, PDF and EPUB), over the UI-free `image_cache` crate.
//!
//! - **One cache of decoded levels** ([`mips`]): `image_cache::MipCache`
//!   with gpui `RenderImage`s as its payloads, made on the decoding threads,
//!   so decoded pixels never cross the UI thread. Every pane shares it.
//! - **GPU residency** ([`GpuTextures`], a gpui global): which images have
//!   been uploaded to the window's sprite atlas, when each was last drawn,
//!   and by which panes. Uploads are budgeted per frame (a 4K level is about
//!   30 MB; a zoom that needs several draws a coarser level that is already
//!   up for a frame or two rather than stalling); images not drawn lately
//!   leave the atlas once it holds more than its budget, and an unloaded
//!   pane's images leave at once ([`GpuTextures::release_owner`]).
//! - **Painting** ([`paint_level`]): a level, or the part of it a crop
//!   keeps, onto any parallelogram through the vendored gpui's
//!   `Window::paint_image_quad` (rotation, mirroring, nearest-neighbour,
//!   antialiased outer edges; vendor/README.md), tile by tile.
//! - **Thumbnails** ([`thumbs`]): the Library's grid thumbnails from disk
//!   (`image_cache::thumbs`) through the same decoding threads.

pub mod thumbs;

use gpui_kit::gpui::{App, Bounds, Global, ImageId, ImageQuad, Pixels, Point, RenderImage, Window, point, px};
use image_cache::{MipCache, MipLevel, Payload};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// A tile's pixels as gpui holds them (straight BGRA, one frame).
#[derive(Clone)]
pub struct Texture(pub Arc<RenderImage>);

impl Texture {
    pub fn from_bitmap(bitmap: image_cache::Bitmap) -> Self {
        let (w, h) = (bitmap.width, bitmap.height);
        let buffer = image::RgbaImage::from_raw(w, h, bitmap.bgra).expect("bitmap size");
        Texture(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
    }

    pub fn bytes(&self) -> usize {
        let size = self.0.size(0);
        size.width.0 as usize * size.height.0 as usize * 4
    }
}

impl Payload for Texture {
    fn pixels(&self) -> Option<(&[u8], u32)> {
        Some((self.0.as_bytes(0)?, self.0.size(0).width.0 as u32))
    }
}

/// The app's cache of decoded levels.
pub fn mips() -> &'static MipCache<Texture> {
    static CACHE: OnceLock<MipCache<Texture>> = OnceLock::new();
    CACHE.get_or_init(|| MipCache::new(Texture::from_bitmap, image_cache::pool::default_threads(), image_cache::cache::DEFAULT_BUDGET))
}

/// Bytes the atlas may hold before images not drawn lately leave it.
const GPU_BUDGET: usize = 512 * 1024 * 1024;
/// Bytes uploaded per frame before a level waits for the next one.
const UPLOAD_PER_FRAME: usize = 24 * 1024 * 1024;
/// Images drawn this recently stay in the atlas whatever its size.
const RECENT: Duration = Duration::from_millis(500);

struct Resident {
    image: Arc<RenderImage>,
    bytes: usize,
    drawn: Instant,
    owners: Vec<u64>,
}

/// See the module comment.
#[derive(Default)]
pub struct GpuTextures {
    resident: HashMap<ImageId, Resident>,
    total: usize,
    /// Uploads in the current frame, which is any 4 ms window.
    frame_start: Option<Instant>,
    uploaded: usize,
    /// Images to leave the atlas at the next paint (it needs the window).
    pending: Vec<Arc<RenderImage>>,
    next_owner: u64,
    /// Bytes uploaded since launch, for measurements.
    pub uploaded_total: usize,
}

impl Global for GpuTextures {}

impl GpuTextures {
    pub fn global(cx: &mut App) -> &mut Self {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
        }
        cx.global_mut::<Self>()
    }

    /// An id for a pane drawing images, for [`Self::release_owner`].
    pub fn new_owner(cx: &mut App) -> u64 {
        let this = Self::global(cx);
        this.next_owner += 1;
        this.next_owner
    }

    /// Whether `texture` may be drawn this frame: already up, or within the
    /// frame's upload budget (the first upload of a frame always is).
    pub fn admit(&mut self, texture: &Texture, owner: u64) -> bool {
        let now = Instant::now();
        if self.frame_start.is_none_or(|start| now.duration_since(start) > Duration::from_millis(4)) {
            self.frame_start = Some(now);
            self.uploaded = 0;
        }
        if let Some(resident) = self.resident.get_mut(&texture.0.id) {
            resident.drawn = now;
            if !resident.owners.contains(&owner) {
                resident.owners.push(owner);
            }
            return true;
        }
        let bytes = texture.bytes();
        if self.uploaded > 0 && self.uploaded + bytes > UPLOAD_PER_FRAME {
            return false;
        }
        self.uploaded += bytes;
        self.uploaded_total += bytes;
        self.total += bytes;
        self.resident.insert(texture.0.id, Resident { image: texture.0.clone(), bytes, drawn: now, owners: vec![owner] });
        true
    }

    /// Whether `texture` is in the atlas now.
    pub fn is_resident(&self, texture: &Texture) -> bool {
        self.resident.contains_key(&texture.0.id)
    }

    /// The pane `owner` let go of its view: images only it drew leave.
    pub fn release_owner(&mut self, owner: u64) {
        let mut gone = Vec::new();
        for (id, resident) in &mut self.resident {
            resident.owners.retain(|o| *o != owner);
            if resident.owners.is_empty() {
                gone.push(*id);
            }
        }
        for id in gone {
            if let Some(resident) = self.resident.remove(&id) {
                self.total -= resident.bytes;
                self.pending.push(resident.image);
            }
        }
    }

    /// Frees what is due: the cache's evicted tiles, released panes'
    /// images, and past the budget the images drawn least recently.
    pub fn collect(&mut self, window: &mut Window) {
        for texture in mips().drain_retired().into_iter().chain(thumbs::drain_retired()) {
            if let Some(resident) = self.resident.remove(&texture.0.id) {
                self.total -= resident.bytes;
            }
            let _ = window.drop_image(texture.0);
        }
        for image in self.pending.drain(..) {
            let _ = window.drop_image(image);
        }
        if self.total > GPU_BUDGET {
            let now = Instant::now();
            let mut old: Vec<(Instant, ImageId)> =
                self.resident.iter().filter(|(_, r)| now.duration_since(r.drawn) > RECENT).map(|(id, r)| (r.drawn, *id)).collect();
            old.sort();
            for (_, id) in old {
                if self.total <= GPU_BUDGET / 4 * 3 {
                    break;
                }
                if let Some(resident) = self.resident.remove(&id) {
                    self.total -= resident.bytes;
                    let _ = window.drop_image(resident.image);
                }
            }
        }
    }

    pub fn resident_bytes(&self) -> usize {
        self.total
    }
}

/// An affine map from a picture's crop space (natural image pixels from the
/// crop's top-left) to window points: `p ↦ (a·x + c·y + e, b·x + d·y + f)`,
/// the canvas order `src/artboard/geometry.ts` uses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine(pub [f64; 6]);

impl Affine {
    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        let m = &self.0;
        (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
    }
    pub fn linear(&self, x: f64, y: f64) -> (f64, f64) {
        let m = &self.0;
        (m[0] * x + m[2] * y, m[1] * x + m[3] * y)
    }
}

/// How [`paint_level`] draws a picture.
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    /// The image's natural size (the level is a scaled copy).
    pub natural: (f64, f64),
    /// The visible region in natural pixels: x, y, w, h.
    pub crop: [f64; 4],
    /// Crop space to window points.
    pub to_window: Affine,
    pub opacity: f32,
    pub grayscale: bool,
    pub nearest: bool,
}

/// Paints `level` as `placement` says, clipped to `visible` (window
/// points) and the current content mask. Tiles not yet in the atlas wait
/// when the frame's upload budget is spent; returns `false` then, so the
/// caller draws a coarser level under it and asks for another frame.
pub fn paint_level(
    level: &MipLevel<Texture>,
    placement: &Placement,
    visible: Bounds<Pixels>,
    owner: u64,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let (nw, nh) = placement.natural;
    if nw <= 0. || nh <= 0. {
        return true;
    }
    let (sx, sy) = (level.width as f64 / nw, level.height as f64 / nh);
    let [cx0, cy0, cw, ch] = placement.crop;
    // The crop in level pixels.
    let (lx0, ly0, lx1, ly1) = (cx0 * sx, cy0 * sy, (cx0 + cw) * sx, (cy0 + ch) * sy);
    let (vx0, vy0) = (f64::from(visible.origin.x), f64::from(visible.origin.y));
    let (vx1, vy1) = (vx0 + f64::from(visible.size.width), vy0 + f64::from(visible.size.height));
    let mut complete = true;
    for tile in &level.tiles {
        let rx0 = (tile.x as f64).max(lx0);
        let ry0 = (tile.y as f64).max(ly0);
        let rx1 = ((tile.x + tile.w) as f64).min(lx1);
        let ry1 = ((tile.y + tile.h) as f64).min(ly1);
        if rx1 - rx0 <= 1e-6 || ry1 - ry0 <= 1e-6 {
            continue;
        }
        // The piece's corners in crop space, then on the window.
        let (ox, oy) = (rx0 / sx - cx0, ry0 / sy - cy0);
        let (pw, ph) = ((rx1 - rx0) / sx, (ry1 - ry0) / sy);
        let origin = placement.to_window.apply(ox, oy);
        let u = placement.to_window.linear(pw, 0.);
        let v = placement.to_window.linear(0., ph);
        let xs = [origin.0, origin.0 + u.0, origin.0 + v.0, origin.0 + u.0 + v.0];
        let ys = [origin.1, origin.1 + u.1, origin.1 + v.1, origin.1 + u.1 + v.1];
        if xs.iter().cloned().fold(f64::INFINITY, f64::min) > vx1
            || xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max) < vx0
            || ys.iter().cloned().fold(f64::INFINITY, f64::min) > vy1
            || ys.iter().cloned().fold(f64::NEG_INFINITY, f64::max) < vy0
        {
            continue;
        }
        if !GpuTextures::global(cx).admit(&tile.payload, owner) {
            complete = false;
            continue;
        }
        let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
        let edges = (near(rx0, lx0) as u8) | ((near(rx1, lx1) as u8) << 1) | ((near(ry0, ly0) as u8) << 2) | ((near(ry1, ly1) as u8) << 3);
        let source = Bounds {
            origin: point((rx0 - tile.x as f64 + tile.inset_x as f64) as f32, (ry0 - tile.y as f64 + tile.inset_y as f64) as f32),
            size: gpui_kit::gpui::size((rx1 - rx0) as f32, (ry1 - ry0) as f32),
        };
        let quad = ImageQuad {
            origin: point(px(origin.0 as f32), px(origin.1 as f32)),
            u: point(px(u.0 as f32), px(u.1 as f32)),
            v: point(px(v.0 as f32), px(v.1 as f32)),
            source: Some(source),
            opacity: placement.opacity,
            grayscale: placement.grayscale,
            nearest: placement.nearest,
            edges,
        };
        let _ = window.paint_image_quad(quad, tile.payload.0.clone(), 0);
    }
    complete
}

/// Whether every tile of `level` the placement shows is in the atlas, so
/// it can stand in under a sharper level still uploading.
pub fn level_resident(level: &MipLevel<Texture>, cx: &mut App) -> bool {
    let textures = GpuTextures::global(cx);
    level.tiles.iter().all(|t| textures.is_resident(&t.payload))
}

/// Memory in MB: the malloc heap in use and the process's physical
/// footprint (`workspace::check::tabs`' measure, for the image checks).
pub fn footprint_mb() -> (f64, f64) {
    #[repr(C)]
    #[derive(Default)]
    struct MallocStatistics {
        blocks_in_use: u32,
        size_in_use: usize,
        max_size_in_use: usize,
        size_allocated: usize,
    }
    unsafe extern "C" {
        fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
        fn malloc_zone_statistics(zone: *mut std::ffi::c_void, stats: *mut MallocStatistics);
    }
    // SAFETY: plain libc calls on this process.
    unsafe {
        malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
        let mut stats = MallocStatistics::default();
        malloc_zone_statistics(std::ptr::null_mut(), &mut stats);
        let mut info: libc::rusage_info_v4 = std::mem::zeroed();
        let result =
            libc::proc_pid_rusage(std::process::id() as i32, libc::RUSAGE_INFO_V4, &mut info as *mut _ as *mut libc::rusage_info_t);
        let footprint = if result == 0 { info.ri_phys_footprint as f64 / 1_048_576. } else { 0. };
        (stats.size_in_use as f64 / 1_048_576., footprint)
    }
}

/// A point from f64s.
pub fn pt(x: f64, y: f64) -> Point<Pixels> {
    point(px(x as f32), px(y as f32))
}
