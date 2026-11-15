//! Pages as pictures: Blitz paints a page into an anyrender scene (on the
//! book's thread), and vello_cpu rasters it on one of two long-lived
//! threads, each keeping its renderer (and so its glyph cache) between
//! pages. The result is BGRA with straight alpha, as gpui's `RenderImage`
//! wants it; the page colour is not in it (the reader paints that, with
//! highlights and selection beneath the text).

use anyrender::{ImageRenderer as _, PaintScene as _, Scene};
use anyrender_vello_cpu::VelloCpuImageRenderer;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

/// A rastered page: `width` × `height` device pixels, BGRA, straight alpha.
#[derive(Clone)]
pub struct PageImage {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl std::fmt::Debug for PageImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PageImage({}×{})", self.width, self.height)
    }
}

struct Job {
    scene: Scene,
    width: u32,
    height: u32,
    reply: Sender<PageImage>,
}

/// Two raster threads (a spread is at most two pages).
pub struct RasterPool {
    jobs: Vec<Sender<Job>>,
}

impl RasterPool {
    pub fn new(threads: usize) -> RasterPool {
        let jobs = (0..threads.max(1))
            .map(|index| {
                let (sender, receiver) = channel::<Job>();
                std::thread::Builder::new()
                    .name(format!("epub-raster-{index}"))
                    .spawn(move || raster_thread(receiver))
                    .expect("raster thread");
                sender
            })
            .collect();
        RasterPool { jobs }
    }

    /// Rasters scenes in parallel, in order.
    pub fn raster(&self, scenes: Vec<(Scene, u32, u32)>) -> Vec<PageImage> {
        let replies: Vec<_> = scenes
            .into_iter()
            .enumerate()
            .map(|(index, (scene, width, height))| {
                let (reply, receiver) = channel();
                let _ = self.jobs[index % self.jobs.len()].send(Job { scene, width, height, reply });
                (receiver, width, height)
            })
            .collect();
        replies
            .into_iter()
            .map(|(receiver, width, height)| {
                receiver.recv().unwrap_or(PageImage { width, height, bgra: vec![0; (width * height * 4) as usize] })
            })
            .collect()
    }
}

/// A shared pool, started on first use.
pub fn pool() -> Arc<RasterPool> {
    static POOL: Mutex<Option<Arc<RasterPool>>> = Mutex::new(None);
    POOL.lock().unwrap().get_or_insert_with(|| Arc::new(RasterPool::new(2))).clone()
}

fn raster_thread(jobs: Receiver<Job>) {
    let mut renderer: Option<(VelloCpuImageRenderer, u32, u32)> = None;
    while let Ok(job) = jobs.recv() {
        let (width, height) = (job.width.max(1), job.height.max(1));
        let renderer = match &mut renderer {
            Some((renderer, w, h)) if *w == width && *h == height => renderer,
            Some((renderer, w, h)) => {
                renderer.resize(width, height);
                *w = width;
                *h = height;
                renderer
            }
            None => &mut renderer.insert((VelloCpuImageRenderer::new(width, height), width, height)).0,
        };
        // The renderer keeps its commands until reset; without this every
        // page would also draw the pages before it.
        renderer.reset();
        let mut buffer = Vec::new();
        let scene = job.scene;
        renderer.render_to_vec(move |painter| painter.append_scene(scene, kurbo::Affine::IDENTITY), &mut buffer);
        to_straight_bgra(&mut buffer);
        let _ = job.reply.send(PageImage { width, height, bgra: buffer });
    }
}

/// Matched against the Electron reader on the fixture: the same line's mean
/// luminance came within 3% (vello's own `embolden` changed it by under 1%).
pub const GAMMA: f64 = 2.2;

/// Coverage curve for antialiased edges: Chromium on macOS draws text with
/// Core Text's font smoothing, which thickens stems; vello doesn't. Raising
/// partial coverage (`a^(1/γ)`) gives text the same weight (README, EPUB
/// reader: matched on the fixture's lines). `NOTOLIBRA_EPUB_GAMMA` overrides.
fn coverage_table() -> &'static [u8; 256] {
    static TABLE: std::sync::OnceLock<[u8; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let gamma: f64 = std::env::var("NOTOLIBRA_EPUB_GAMMA").ok().and_then(|v| v.parse().ok()).unwrap_or(GAMMA);
        let mut table = [0u8; 256];
        for (i, value) in table.iter_mut().enumerate() {
            *value = ((i as f64 / 255.).powf(1. / gamma) * 255.).round() as u8;
        }
        table
    })
}

/// Premultiplied RGBA → straight-alpha BGRA, in place.
pub fn to_straight_bgra(pixels: &mut [u8]) {
    let curve = coverage_table();
    for pixel in pixels.chunks_exact_mut(4) {
        let a = pixel[3];
        let (r, g, b) = if a == 0 || a == 255 {
            (pixel[0], pixel[1], pixel[2])
        } else {
            let un = |c: u8| ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
            (un(pixel[0]), un(pixel[1]), un(pixel[2]))
        };
        pixel[0] = b;
        pixel[1] = g;
        pixel[2] = r;
        pixel[3] = curve[a as usize];
    }
}

/// Composites a page over a solid colour (`[r, g, b]`), as gpui draws it:
/// for pictures in tests and captures. Returns RGBA.
pub fn over_color(page: &PageImage, color: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::with_capacity(page.bgra.len());
    for pixel in page.bgra.chunks_exact(4) {
        let a = pixel[3] as u32;
        let mix = |src: u8, dst: u8| ((src as u32 * a + dst as u32 * (255 - a) + 127) / 255) as u8;
        out.extend_from_slice(&[mix(pixel[2], color[0]), mix(pixel[1], color[1]), mix(pixel[0], color[2]), 255]);
    }
    out
}

/// A scene with a solid fill, for checks.
pub fn solid(width: u32, height: u32, color: peniko::Color) -> Scene {
    let mut scene = Scene::new();
    scene.fill(peniko::Fill::NonZero, kurbo::Affine::IDENTITY, color, None, &kurbo::Rect::new(0., 0., width as f64, height as f64));
    scene
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpremultiplies_into_bgra() {
        let mut pixels = vec![128, 0, 0, 128, 10, 20, 30, 255, 0, 0, 0, 0];
        to_straight_bgra(&mut pixels);
        // Partial coverage rises along the curve; full and none stay.
        assert_eq!(pixels[..3], [0, 0, 255]);
        assert!(pixels[3] > 128);
        assert_eq!(pixels[4..], [30, 20, 10, 255, 0, 0, 0, 0]);
    }

    #[test]
    fn rasters_in_parallel() {
        let pool = RasterPool::new(2);
        let images = pool.raster(vec![
            (solid(4, 4, peniko::Color::from_rgb8(255, 0, 0)), 4, 4),
            (solid(2, 2, peniko::Color::from_rgb8(0, 0, 255)), 2, 2),
        ]);
        assert_eq!(images[0].bgra[..4], [0, 0, 255, 255]);
        assert_eq!(images[1].bgra[..4], [255, 0, 0, 255]);
        assert_eq!((images[1].width, images[1].height), (2, 2));
    }

    #[test]
    fn each_raster_starts_blank() {
        let pool = RasterPool::new(1);
        let mut half = Scene::new();
        half.fill(
            peniko::Fill::NonZero,
            kurbo::Affine::IDENTITY,
            peniko::Color::from_rgb8(255, 0, 0),
            None,
            &kurbo::Rect::new(0., 0., 2., 4.),
        );
        let _ = pool.raster(vec![(solid(4, 4, peniko::Color::from_rgb8(0, 0, 255)), 4, 4)]);
        let images = pool.raster(vec![(half, 4, 4)]);
        // The right half is empty, not the earlier blue.
        assert_eq!(images[0].bgra[12..16], [0, 0, 0, 0]);
    }
}
