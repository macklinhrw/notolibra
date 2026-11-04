//! Off-screen rendering: Chromium draws each page frame into a shared GPU
//! texture, and the browser pane shows it.
//!
//! On macOS the texture is an `IOSurface` the engine holds for us until we
//! give it back (`ne_tab_release_frame`), so it is shown as it is, with no
//! copy, as the contents of a layer inside the pane's composition surface
//! ([`FrameSink::show_held_frame`]). The surface is the page compositor's
//! own buffer, which it draws into again once the page has drawn four newer
//! frames; the two newest stay held, so the one Core Animation may still
//! show stays alive, and anything kept longer is copied (`snapshot`).
//! The layer is sized to the frame (never stretched) and pinned top-left,
//! so while a resized page catches up the rest of the pane shows the page
//! background.

use std::sync::{Arc, Mutex};

/// Where page frames are shown, and the page geometry the engine is told.
#[derive(Default)]
pub struct FrameSink {
    /// The composition surface's `NSView`.
    pub surface_view: usize,
    /// Page size in logical pixels and its window-relative top-left.
    pub view_size: (i32, i32),
    pub view_origin: (f32, f32),
    pub scale: f32,
    #[cfg(target_os = "macos")]
    layers: Option<mac::Layers>,
    /// Size in device pixels of the frame on screen, for thumbnails and checks.
    pub shown_frame: Option<(usize, usize)>,
    /// The engine's frames still held, oldest first (frame ids).
    pub held: std::collections::VecDeque<u64>,
    /// A blank white frame held back before the page's first paint
    /// (`park`): its id, surface and content region.
    parked: Option<(u64, usize, (usize, usize, usize, usize))>,
    /// The newest frame of a page that isn't on screen yet (no layer: a
    /// chat's tab opened behind), held so `snapshot` can still copy it.
    unshown: Option<(u64, usize, (usize, usize, usize, usize))>,
    /// Captured pages (`crate::web_view`): each frame is copied here and
    /// given straight back, instead of shown in a layer, so a page can be
    /// drawn by GPUI like a picture (clipped and stacked with the rest).
    pub capture: bool,
    /// The last frame copied: BGRA rows, its size in pixels, and a count
    /// that goes up with each frame.
    pub captured: Option<(std::sync::Arc<Vec<u8>>, usize, usize, u64)>,
}

// SAFETY: the sink holds AppKit/Core Animation objects that are only touched
// on the main thread, where the engine's callbacks and GPUI both run.
unsafe impl Send for FrameSink {}

pub type SharedSink = Arc<Mutex<FrameSink>>;

/// Frame timing, recorded while `NOTOLIBRA_WHEEL_TEST` measures scrolling:
/// when each page frame arrived and how long showing it took.
pub mod perf {
    use std::sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    };
    use std::time::{Duration, Instant};

    pub static ENABLED: AtomicBool = AtomicBool::new(false);
    pub static FRAMES: Mutex<Vec<(Instant, Duration)>> = Mutex::new(Vec::new());

    pub fn record(samples: &Mutex<Vec<(Instant, Duration)>>, started: Instant) {
        if ENABLED.load(Ordering::Relaxed) {
            samples.lock().unwrap().push((started, started.elapsed()));
        }
    }

    /// Hover latency (`NOTOLIBRA_HOVER_TEST`, `hover_check`): while on, each
    /// frame shown has its pixels at `PROBES` read (device pixels from the
    /// frame's top-left) into `PROBED`, with when it was shown, and the
    /// cursor changes the engine reports and the pane paints are kept.
    pub static HOVER: AtomicBool = AtomicBool::new(false);
    pub static PROBES: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
    pub static PROBED: Mutex<Vec<(Instant, i64, Vec<[u8; 3]>)>> = Mutex::new(Vec::new());
    /// The frame being shown's `capture_time_us`: when the engine's
    /// compositor produced it (`ticks_us`'s clock).
    pub static PRODUCED: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    /// The first frame's IOSurface colour space, as Core Foundation
    /// describes it.
    pub static COLOR_SPACE: Mutex<Option<String>> = Mutex::new(None);

    /// Now on `base::TimeTicks`' clock: `mach_absolute_time` in microseconds.
    pub fn ticks_us() -> i64 {
        #[repr(C)]
        struct Timebase {
            numer: u32,
            denom: u32,
        }
        unsafe extern "C" {
            fn mach_absolute_time() -> u64;
            fn mach_timebase_info(info: *mut Timebase) -> i32;
        }
        let mut timebase = Timebase { numer: 0, denom: 0 };
        // SAFETY: plain queries.
        let ticks = unsafe {
            mach_timebase_info(&mut timebase);
            mach_absolute_time()
        };
        (ticks as u128 * timebase.numer as u128 / timebase.denom.max(1) as u128 / 1000) as i64
    }
    pub static CURSOR_REPORTED: Mutex<Vec<(Instant, gpui_kit::CursorStyle)>> = Mutex::new(Vec::new());
    pub static CURSOR_PAINTED: Mutex<Vec<(Instant, gpui_kit::CursorStyle)>> = Mutex::new(Vec::new());
    /// When the engine's cursor was set directly (`engine_notolibra::
    /// set_cursor_now`; hidden runs only record it).
    pub static CURSOR_APPLIED: Mutex<Vec<(Instant, gpui_kit::CursorStyle)>> = Mutex::new(Vec::new());
    /// Core Animation commits after a frame was shown (`hover_check`'s
    /// run-loop observer), and whether a shown frame awaits one.
    pub static COMMITS: Mutex<Vec<Instant>> = Mutex::new(Vec::new());
    pub static AWAITING_COMMIT: AtomicBool = AtomicBool::new(false);
    /// Engine cursor reports, and browser-pane polls that found the page
    /// changed (each re-renders the pane), while `HOVER` is on.
    pub static CURSOR_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    pub static DIRTY_POLLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    pub fn count(counter: &std::sync::atomic::AtomicUsize) {
        if HOVER.load(Ordering::Relaxed) {
            counter.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn cursor(samples: &Mutex<Vec<(Instant, gpui_kit::CursorStyle)>>, style: gpui_kit::CursorStyle) {
        if HOVER.load(Ordering::Relaxed) {
            let mut samples = samples.lock().unwrap();
            if samples.last().is_none_or(|(_, last)| *last != style) {
                samples.push((Instant::now(), style));
            }
        }
    }
}

/// Flash checks (`NOTOLIBRA_FLASH_TEST`, `flash_check`): while on, every
/// frame the engine delivers and every frame the pane shows is sampled as
/// it arrives (a grid of pixels read from its surface), and the page
/// surface's visibility changes are recorded, in order, so a check can
/// replay what the pane showed between a navigation's start and the new
/// page settling, frame by frame.
pub mod flash {
    use std::sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    };
    use std::time::Instant;

    pub static ENABLED: AtomicBool = AtomicBool::new(false);

    /// A frame's pixels, summarised.
    #[derive(Clone, Debug, Default)]
    pub struct Sample {
        /// The engine's frame id (0 for a copy the pane made).
        pub id: u64,
        /// Share of grid points that are near white (every channel ≥ 235).
        pub white: f32,
        /// Share of grid points that are (nearly) transparent.
        pub clear: f32,
        /// The most common grid colour and its share.
        pub mode: [u8; 3],
        pub mode_share: f32,
        /// The marker's two squares (`flash_check`'s pages draw a two-colour
        /// canvas at the top-left: which page is shown).
        pub marker: [[u8; 3]; 2],
        /// Frame size in pixels.
        pub size: (usize, usize),
    }

    #[derive(Clone, Debug)]
    pub enum Event {
        /// The engine delivered a frame to the pane's sink.
        Delivered(Instant, Sample),
        /// The pane's page layer now shows this frame.
        Shown(Instant, Sample),
        /// The page surface was shown (true) or hidden over the theme's
        /// surface (false).
        Visible(Instant, bool),
        /// Something happened to the page (a load event), for timelines.
        Note(Instant, String),
    }

    pub static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());

    pub fn on() -> bool {
        ENABLED.load(Ordering::Relaxed)
    }

    pub fn push(event: Event) {
        if on() {
            EVENTS.lock().unwrap().push(event);
        }
    }

    /// Grid columns and rows sampled over the frame.
    pub const GRID: (usize, usize) = (32, 20);
    /// The marker's squares' centres in points from the frame's top-left,
    /// and the area around them left out of the grid.
    pub const MARKER: [(f32, f32); 2] = [(24., 20.), (56., 20.)];
    pub const MARKER_AREA: (f32, f32) = (80., 40.);

    /// Summarises BGRA pixels: `pixel(x, y)` reads one (device pixels).
    pub fn summarise(width: usize, height: usize, scale: f32, id: u64, pixel: impl Fn(usize, usize) -> [u8; 4]) -> Sample {
        let mut sample = Sample { id, size: (width, height), ..Default::default() };
        if width == 0 || height == 0 {
            return sample;
        }
        let scale = if scale > 0. { scale } else { 2. };
        let (skip_x, skip_y) = ((MARKER_AREA.0 * scale) as usize, (MARKER_AREA.1 * scale) as usize);
        let mut counts: std::collections::HashMap<[u8; 3], usize> = Default::default();
        let (mut total, mut white, mut clear) = (0usize, 0usize, 0usize);
        for row in 0..GRID.1 {
            for column in 0..GRID.0 {
                let x = (column * 2 + 1) * width / (GRID.0 * 2);
                let y = (row * 2 + 1) * height / (GRID.1 * 2);
                if x < skip_x && y < skip_y {
                    continue;
                }
                let [b, g, r, a] = pixel(x, y);
                total += 1;
                if a < 16 {
                    clear += 1;
                    continue;
                }
                if r >= 235 && g >= 235 && b >= 235 {
                    white += 1;
                }
                // Colours within a few levels count as one.
                *counts.entry([r & !3, g & !3, b & !3]).or_default() += 1;
            }
        }
        let total = total.max(1) as f32;
        sample.white = white as f32 / total;
        sample.clear = clear as f32 / total;
        if let Some((color, count)) = counts.into_iter().max_by_key(|(_, count)| *count) {
            sample.mode = color;
            sample.mode_share = count as f32 / total;
        }
        for (slot, (x, y)) in MARKER.iter().enumerate() {
            let (x, y) = ((x * scale) as usize, (y * scale) as usize);
            if x < width && y < height {
                let [b, g, r, _] = pixel(x, y);
                sample.marker[slot] = [r, g, b];
            }
        }
        sample
    }
}

impl FrameSink {
    /// The page frame on screen, BGRA, every `step`th pixel (see
    /// `Layers::content_snapshot`).
    pub fn snapshot(&self, step: usize) -> Option<(Vec<u8>, usize, usize)> {
        #[cfg(target_os = "macos")]
        return match &self.layers {
            Some(layers) => layers.content_snapshot(step),
            None => self.unshown.and_then(|(_, surface, content)| mac::surface_snapshot(surface as *mut std::ffi::c_void, content, step)),
        };
        #[cfg(not(target_os = "macos"))]
        {
            let _ = step;
            None
        }
    }

    /// The colour in the middle of the right edge of the frame on screen
    /// (RGB), read when asked (logs and checks): reading a surface the GPU
    /// may still be drawing waits for it, so frames aren't read as they
    /// arrive.
    pub fn background(&self) -> Option<[u8; 3]> {
        #[cfg(target_os = "macos")]
        return self.layers.as_ref()?.edge_color_now();
        #[cfg(not(target_os = "macos"))]
        None
    }

    /// Updates the page geometry and the layer for a new pane size.
    pub fn set_geometry(&mut self, size: (i32, i32), origin: (f32, f32), scale: f32) {
        self.view_size = size;
        self.view_origin = origin;
        self.scale = scale;
        #[cfg(target_os = "macos")]
        {
            if self.layers.is_none() && self.surface_view != 0 {
                self.layers = mac::Layers::new(self.surface_view);
            }
            if let Some(layers) = &self.layers {
                layers.set_bounds(scale);
            }
        }
    }

    /// Shows a frame the engine holds for us, with no copy: `surface` is its
    /// `IOSurfaceRef`, `content` the part with content (x, y, width, height
    /// in pixels). Returns the frames to give back to the engine.
    pub fn show_held_frame(
        &mut self,
        frame_id: u64,
        surface: *mut std::ffi::c_void,
        content: (usize, usize, usize, usize),
    ) -> Vec<u64> {
        let started = std::time::Instant::now();
        #[cfg(target_os = "macos")]
        if self.capture {
            if let Some((pixels, width, height)) = mac::copy_surface(surface, content) {
                let count = self.captured.as_ref().map_or(0, |c| c.3) + 1;
                self.captured = Some((std::sync::Arc::new(pixels), width, height, count));
                self.shown_frame = Some((width, height));
            }
            return vec![frame_id];
        }
        #[cfg(target_os = "macos")]
        let sample = flash::on().then(|| mac::sample_surface(surface, content, self.scale, frame_id));
        #[cfg(target_os = "macos")]
        if let Some(sample) = &sample {
            flash::push(flash::Event::Delivered(started, sample.clone()));
        }
        #[cfg(target_os = "macos")]
        if let Some(layers) = &mut self.layers
            && let Some(size) = layers.show_external(surface, content, self.scale)
        {
            if let Some(sample) = sample {
                flash::push(flash::Event::Shown(started, sample));
            }
            self.shown_frame = Some(size);
            perf::record(&perf::FRAMES, started);
            self.held.push_back(frame_id);
            let mut release: Vec<u64> = self.unshown.take().map(|(id, ..)| id).into_iter().collect();
            while self.held.len() > 2 {
                release.extend(self.held.pop_front());
            }
            return release;
        }
        #[cfg(target_os = "macos")]
        if self.layers.is_none() {
            return self.unshown.replace((frame_id, surface as usize, content)).map(|(id, ..)| id).into_iter().collect();
        }
        let _ = (surface, content, started);
        vec![frame_id]
    }

    /// Whether a frame's `content` is blank white: a grid of points all
    /// near white, as an empty document on Chromium's white base draws.
    pub fn blank_white(surface: *mut std::ffi::c_void, content: (usize, usize, usize, usize)) -> bool {
        #[cfg(target_os = "macos")]
        return mac::blank_white(surface, content);
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (surface, content);
            false
        }
    }

    /// Holds a frame back instead of showing it, in place of any parked
    /// before. Returns the frames to give back.
    pub fn park(&mut self, frame_id: u64, surface: *mut std::ffi::c_void, content: (usize, usize, usize, usize)) -> Vec<u64> {
        self.parked.replace((frame_id, surface as usize, content)).map(|(id, ..)| id).into_iter().collect()
    }

    /// Gives up the parked frame (a newer one came). Returns it to give back.
    pub fn take_parked(&mut self) -> Vec<u64> {
        self.parked.take().map(|(id, ..)| id).into_iter().collect()
    }

    /// Shows the parked frame, if any. Returns the frames to give back.
    pub fn show_parked(&mut self) -> Vec<u64> {
        match self.parked.take() {
            Some((id, surface, content)) => self.show_held_frame(id, surface as *mut std::ffi::c_void, content),
            None => Vec::new(),
        }
    }

    /// Gives back every held frame (the page is going away).
    pub fn take_held(&mut self) -> Vec<u64> {
        self.parked = None;
        #[cfg(target_os = "macos")]
        if let Some(layers) = &mut self.layers {
            layers.forget_external();
        }
        let unshown = self.unshown.take().map(|(id, ..)| id);
        self.held.drain(..).chain(unshown).collect()
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::{msg_send, runtime::AnyObject};
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use std::ffi::c_void;

    type IOSurfaceRef = *mut c_void;

    #[link(name = "IOSurface", kind = "framework")]
    unsafe extern "C" {
        fn IOSurfaceGetWidth(surface: IOSurfaceRef) -> usize;
        fn IOSurfaceGetHeight(surface: IOSurfaceRef) -> usize;
        fn IOSurfaceGetBytesPerRow(surface: IOSurfaceRef) -> usize;
        fn IOSurfaceGetBaseAddress(surface: IOSurfaceRef) -> *mut u8;
        fn IOSurfaceLock(surface: IOSurfaceRef, options: u32, seed: *mut u32) -> i32;
        fn IOSurfaceUnlock(surface: IOSurfaceRef, options: u32, seed: *mut u32) -> i32;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(object: *const c_void);
        fn CFRetain(object: *const c_void) -> *const c_void;
    }
    const LOCK_READ_ONLY: u32 = 1;

    /// Frames are shown in a layer-backed `NSView` inside the composition
    /// surface's view; AppKit never redraws it, and its layer's contents are
    /// the engine's IOSurfaces. (Adding raw sublayers to the surface view,
    /// with explicit Core Animation transactions during GPUI's draw, stopped
    /// GPUI's own frames reaching the screen.)
    pub struct Layers {
        surface_view: *mut AnyObject,
        content: *mut AnyObject,
        content_size: (f64, f64),
        /// The engine's surface on screen (retained), and the content
        /// region shown (x, y, width, height in pixels).
        external: Option<(IOSurfaceRef, (usize, usize, usize, usize))>,
    }

    /// `NSViewLayerContentsRedrawNever`
    const REDRAW_NEVER: isize = 0;

    /// `FrameSink::blank_white`: an 8 × 6 grid of the content region, read
    /// with the surface locked.
    pub fn blank_white(surface: *mut c_void, content: (usize, usize, usize, usize)) -> bool {
        if surface.is_null() {
            return false;
        }
        // SAFETY: the engine holds the surface during the callback; it is
        // locked for reading while read, within its bounds.
        unsafe {
            let (surface_width, surface_height) = (IOSurfaceGetWidth(surface), IOSurfaceGetHeight(surface));
            let (x, y, width, height) = content;
            let (x, y, width, height) = if width > 0 && height > 0 && x + width <= surface_width && y + height <= surface_height {
                (x, y, width, height)
            } else {
                (0, 0, surface_width, surface_height)
            };
            if width == 0 || height == 0 {
                return false;
            }
            IOSurfaceLock(surface, LOCK_READ_ONLY, std::ptr::null_mut());
            let stride = IOSurfaceGetBytesPerRow(surface);
            let start = IOSurfaceGetBaseAddress(surface).add(y * stride + x * 4);
            let mut white = true;
            'grid: for row in 0..6 {
                for column in 0..8 {
                    let pixel = start.add((2 * row + 1) * height / 12 * stride + (2 * column + 1) * width / 16 * 4);
                    if *pixel < 235 || *pixel.add(1) < 235 || *pixel.add(2) < 235 {
                        white = false;
                        break 'grid;
                    }
                }
            }
            IOSurfaceUnlock(surface, LOCK_READ_ONLY, std::ptr::null_mut());
            white
        }
    }

    /// A frame's content region copied out as BGRA rows (captured pages),
    /// the surface locked for reading meanwhile.
    pub fn copy_surface(surface: *mut c_void, content: (usize, usize, usize, usize)) -> Option<(Vec<u8>, usize, usize)> {
        if surface.is_null() {
            return None;
        }
        // SAFETY: a held IOSurface, locked for reading while copied; rows
        // are read within its width and height.
        unsafe {
            let (surface_width, surface_height) = (IOSurfaceGetWidth(surface), IOSurfaceGetHeight(surface));
            let (left, top) = (content.0.min(surface_width), content.1.min(surface_height));
            let width = content.2.min(surface_width - left);
            let height = content.3.min(surface_height - top);
            if width == 0 || height == 0 {
                return None;
            }
            let mut out = vec![0u8; width * height * 4];
            IOSurfaceLock(surface, LOCK_READ_ONLY, std::ptr::null_mut());
            let stride = IOSurfaceGetBytesPerRow(surface);
            let base = IOSurfaceGetBaseAddress(surface);
            for y in 0..height {
                let row = base.add((top + y) * stride + left * 4);
                std::ptr::copy_nonoverlapping(row, out.as_mut_ptr().add(y * width * 4), width * 4);
            }
            IOSurfaceUnlock(surface, LOCK_READ_ONLY, std::ptr::null_mut());
            Some((out, width, height))
        }
    }

    /// A delivered frame's pixels, summarised (`super::flash`): its content
    /// region read on a grid, the surface locked for reading meanwhile.
    pub fn sample_surface(surface: *mut c_void, content: (usize, usize, usize, usize), scale: f32, id: u64) -> super::flash::Sample {
        if surface.is_null() {
            return super::flash::Sample { id, ..Default::default() };
        }
        // SAFETY: the engine holds the surface during the callback; it is
        // locked for reading while read, within its bounds.
        unsafe {
            let surface_width = IOSurfaceGetWidth(surface);
            let surface_height = IOSurfaceGetHeight(surface);
            let (x, y, width, height) = content;
            let (x, y, width, height) = if width > 0 && height > 0 && x + width <= surface_width && y + height <= surface_height {
                (x, y, width, height)
            } else {
                (0, 0, surface_width, surface_height)
            };
            IOSurfaceLock(surface, LOCK_READ_ONLY, std::ptr::null_mut());
            let stride = IOSurfaceGetBytesPerRow(surface);
            let start = IOSurfaceGetBaseAddress(surface).add(y * stride + x * 4);
            let sample = super::flash::summarise(width, height, scale, id, |px, py| {
                let pixel = start.add(py.min(height - 1) * stride + px.min(width - 1) * 4);
                [*pixel, *pixel.add(1), *pixel.add(2), *pixel.add(3)]
            });
            IOSurfaceUnlock(surface, LOCK_READ_ONLY, std::ptr::null_mut());
            sample
        }
    }

    impl Layers {
        pub fn new(surface_view: usize) -> Option<Self> {
            // SAFETY: AppKit objects created and used on the main thread.
            unsafe {
                let surface_view = surface_view as *mut AnyObject;
                let view: *mut AnyObject = msg_send![objc2::class!(NSView), alloc];
                let view: *mut AnyObject = msg_send![view, initWithFrame: NSRect::new(NSPoint::new(0., 0.), NSSize::new(0., 0.))];
                let _: () = msg_send![view, setWantsLayer: true];
                let _: () = msg_send![view, setLayerContentsRedrawPolicy: REDRAW_NEVER];
                let _: () = msg_send![surface_view, addSubview: view];
                // Leave the surface's own layer alone: an opaque background on
                // it kept GPUI's frames from reaching the screen.
                Some(Self { surface_view, content: view, content_size: (0., 0.), external: None })
            }
        }

        /// The surface view's height: it isn't flipped, so y origins count from its bottom.
        fn surface_height(&self) -> f64 {
            // SAFETY: AppKit call on the main thread.
            let bounds: NSRect = unsafe { msg_send![self.surface_view, bounds] };
            bounds.size.height
        }

        /// Places the page view with its top-left corner at the surface's.
        fn place(&self) {
            let (width, height) = self.content_size;
            let frame = NSRect::new(NSPoint::new(0., self.surface_height() - height), NSSize::new(width, height));
            // SAFETY: our own view, on the main thread.
            unsafe {
                let _: () = msg_send![self.content, setFrame: frame];
            }
        }

        pub fn set_bounds(&self, scale: f32) {
            // SAFETY: our own view's layer, on the main thread.
            unsafe {
                let layer: *mut AnyObject = msg_send![self.content, layer];
                let _: () = msg_send![layer, setContentsScale: scale as f64];
            }
            // The surface's height may have changed: keep it pinned top-left.
            self.place();
        }

        /// Shows the engine's surface itself (no copy): its `content` region
        /// (x, y, width, height in pixels) pinned top-left at its own size.
        /// Returns the frame size in device pixels.
        pub fn show_external(
            &mut self,
            surface: *mut c_void,
            content: (usize, usize, usize, usize),
            scale: f32,
        ) -> Option<(usize, usize)> {
            if surface.is_null() {
                return None;
            }
            let shown_at = std::time::Instant::now();
            // SAFETY: the engine holds the surface until we release it; we
            // retain it while it's on screen.
            let (width, height) = unsafe {
                let surface_width = IOSurfaceGetWidth(surface);
                let surface_height = IOSurfaceGetHeight(surface);
                let (x, y, width, height) = content;
                let (x, y, width, height) = if width > 0 && height > 0 && x + width <= surface_width && y + height <= surface_height {
                    (x, y, width, height)
                } else {
                    (0, 0, surface_width, surface_height)
                };
                if width == 0 || height == 0 {
                    return None;
                }
                if super::perf::HOVER.load(std::sync::atomic::Ordering::Relaxed) {
                    IOSurfaceLock(surface, LOCK_READ_ONLY, std::ptr::null_mut());
                    let stride = IOSurfaceGetBytesPerRow(surface);
                    let start = IOSurfaceGetBaseAddress(surface).add(y * stride + x * 4);
                    let colors = super::perf::PROBES
                        .lock()
                        .unwrap()
                        .iter()
                        .map(|&(px, py)| {
                            let pixel = start.add(py.min(height - 1) * stride + px.min(width - 1) * 4);
                            [*pixel.add(2), *pixel.add(1), *pixel]
                        })
                        .collect();
                    let produced = super::perf::PRODUCED.load(std::sync::atomic::Ordering::Relaxed);
                    super::perf::PROBED.lock().unwrap().push((shown_at, produced, colors));
                    let mut space = super::perf::COLOR_SPACE.lock().unwrap();
                    if space.is_none() {
                        *space = Some(Self::color_space(surface));
                    }
                    super::perf::AWAITING_COMMIT.store(true, std::sync::atomic::Ordering::Relaxed);
                    IOSurfaceUnlock(surface, LOCK_READ_ONLY, std::ptr::null_mut());
                }
                CFRetain(surface);
                if let Some((old, _)) = self.external.replace((surface, (x, y, width, height))) {
                    CFRelease(old);
                }
                let layer: *mut AnyObject = msg_send![self.content, layer];
                // Only the content region, as a unit rectangle of the surface.
                let rect = NSRect::new(
                    NSPoint::new(x as f64 / surface_width as f64, y as f64 / surface_height as f64),
                    NSSize::new(width as f64 / surface_width as f64, height as f64 / surface_height as f64),
                );
                let _: () = msg_send![layer, setContentsRect: rect];
                let _: () = msg_send![layer, setContents: surface as *mut AnyObject];
                (width, height)
            };
            // Sized to the frame, top-left: a page that hasn't caught up with
            // its pane leaves background, not a stretched image.
            self.content_size = (width as f64 / scale as f64, height as f64 / scale as f64);
            self.place();
            Some((width, height))
        }

        /// A surface's colour space attachment, described (checks only).
        fn color_space(surface: IOSurfaceRef) -> String {
            #[link(name = "IOSurface", kind = "framework")]
            unsafe extern "C" {
                static kIOSurfaceColorSpace: *const c_void;
                fn IOSurfaceCopyValue(surface: IOSurfaceRef, key: *const c_void) -> *const c_void;
            }
            #[link(name = "CoreFoundation", kind = "framework")]
            unsafe extern "C" {
                fn CFCopyDescription(object: *const c_void) -> *const c_void;
            }
            // SAFETY: Core Foundation objects released below; the description
            // is an NSString (toll-free bridged).
            unsafe {
                let value = IOSurfaceCopyValue(surface, kIOSurfaceColorSpace);
                if value.is_null() {
                    return "none".into();
                }
                let description = CFCopyDescription(value);
                let text: *const std::ffi::c_char = msg_send![description as *mut AnyObject, UTF8String];
                let text = std::ffi::CStr::from_ptr(text).to_string_lossy().chars().take(200).collect();
                CFRelease(description);
                CFRelease(value);
                text
            }
        }

        /// Stops referring to the engine's surface.
        pub fn forget_external(&mut self) {
            if let Some((old, _)) = self.external.take() {
                // SAFETY: retained in `show_external`; our own view's layer.
                unsafe {
                    CFRelease(old);
                    let layer: *mut AnyObject = msg_send![self.content, layer];
                    let _: () = msg_send![layer, setContents: std::ptr::null::<AnyObject>()];
                }
            }
        }

        /// The on-screen frame's `edge_color`.
        pub fn edge_color_now(&self) -> Option<[u8; 3]> {
            let (surface, (left, top, width, height)) = self.external?;
            // SAFETY: the held surface, locked for reading while read.
            unsafe {
                IOSurfaceLock(surface, LOCK_READ_ONLY, std::ptr::null_mut());
                let stride = IOSurfaceGetBytesPerRow(surface);
                let start = IOSurfaceGetBaseAddress(surface).add(top * stride + left * 4);
                let color = Self::edge_color(start, stride, width, height);
                IOSurfaceUnlock(surface, LOCK_READ_ONLY, std::ptr::null_mut());
                Some(color)
            }
        }

        /// The BGRA pixel in the middle of a frame's right edge, as RGB.
        ///
        /// # Safety
        /// `start` must address `height` rows of `stride` bytes, `width` pixels each.
        unsafe fn edge_color(start: *const u8, stride: usize, width: usize, height: usize) -> [u8; 3] {
            // SAFETY: within the frame, per the caller.
            unsafe {
                let pixel = start.add((height / 2) * stride + (width - 1) * 4);
                [*pixel.add(2), *pixel.add(1), *pixel]
            }
        }

        /// The page frame on screen as BGRA rows, every `step`th pixel in
        /// each direction (2 halves a 2x frame), with its size in pixels:
        /// what the pane workspace paints while a pane moves, so the page
        /// never resizes mid-motion (`crate::workspace`).
        pub fn content_snapshot(&self, step: usize) -> Option<(Vec<u8>, usize, usize)> {
            let (surface, content) = self.external?;
            surface_snapshot(surface, content, step)
        }
    }

    /// A held frame's `content` region as BGRA rows, every `step`th pixel
    /// in each direction, with its size in pixels.
    pub fn surface_snapshot(surface: IOSurfaceRef, (left, top, width, height): (usize, usize, usize, usize), step: usize) -> Option<(Vec<u8>, usize, usize)> {
        let step = step.max(1);
        let (out_width, out_height) = (width / step, height / step);
        if surface.is_null() || out_width == 0 || out_height == 0 {
            return None;
        }
        let mut out = vec![0u8; out_width * out_height * 4];
        // SAFETY: a held surface, locked for reading while copied.
        unsafe {
            IOSurfaceLock(surface, LOCK_READ_ONLY, std::ptr::null_mut());
            let stride = IOSurfaceGetBytesPerRow(surface);
            let base = IOSurfaceGetBaseAddress(surface).add(top * stride + left * 4);
            for y in 0..out_height {
                let row = base.add(y * step * stride);
                let target = &mut out[y * out_width * 4..(y + 1) * out_width * 4];
                if step == 1 {
                    std::ptr::copy_nonoverlapping(row, target.as_mut_ptr(), out_width * 4);
                } else {
                    for x in 0..out_width {
                        std::ptr::copy_nonoverlapping(row.add(x * step * 4), target.as_mut_ptr().add(x * 4), 4);
                    }
                }
            }
            IOSurfaceUnlock(surface, LOCK_READ_ONLY, std::ptr::null_mut());
        }
        Some((out, out_width, out_height))
    }
}
