//! A live blur of what is behind a translucent pane (`crate::look`).
//!
//! Core Animation's backdrop layer (`CABackdropLayer`, what AppKit's
//! visual-effect views are made of; private, so looked up at run time and
//! skipped when missing) samples what lies beneath it as the window server
//! composites, and filters it: a Gaussian blur (`gaussianBlur`, at a quarter
//! scale, as AppKit's materials do), then the colour corrections Linux
//! compositors add after their dual Kawase blur, saturation (`colorSaturate`,
//! Hyprland's vibrancy), brightness and contrast. A grain layer above it
//! takes the banding out of smooth gradients, as their noise pass does.
//!
//! `behind_window` blurs what is behind the window (the desktop and other
//! apps' windows); otherwise what is under it in the window (the tiled
//! panes and their live pages, under a floating pane). Each lives in a
//! composition native surface's view, ordered among the panes' surfaces by
//! `workspace::pane_layers`, and takes no input.

use crate::look::Look;
use objc2::encode::{Encoding, RefEncode};
use objc2::msg_send;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use std::ffi::c_void;

/// `CGColorRef` and `CGImageRef`, by their Objective-C encodings.
#[repr(C)]
struct CGColor([u8; 0]);
unsafe impl RefEncode for CGColor {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGColor", &[]));
}
#[repr(C)]
struct CGPath([u8; 0]);
unsafe impl RefEncode for CGPath {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGPath", &[]));
}
#[repr(C)]
struct CGImage([u8; 0]);
unsafe impl RefEncode for CGImage {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGImage", &[]));
}

pub struct Backdrop {
    backdrop: *mut AnyObject,
    noise: *mut AnyObject,
    container: *mut AnyObject,
    applied: Option<(u64, f64)>,
    /// The holes last cut, in window points.
    holes: Vec<(f64, f64, f64, f64)>,
}

fn number(value: f64) -> *mut AnyObject {
    unsafe { msg_send![objc2::class!(NSNumber), numberWithDouble: value] }
}

fn string(text: &str) -> objc2::rc::Retained<NSString> {
    NSString::from_str(text)
}

/// A Core Animation filter of `kind` with `values`, or `None` without
/// `CAFilter`.
fn filter(kind: &str, values: &[(&str, *mut AnyObject)]) -> Option<*mut AnyObject> {
    let class = AnyClass::get(c"CAFilter")?;
    unsafe {
        let filter: *mut AnyObject = msg_send![class, filterWithType: &*string(kind)];
        if filter.is_null() {
            return None;
        }
        for (key, value) in values {
            let _: () = msg_send![filter, setValue: *value, forKey: &*string(key)];
        }
        Some(filter)
    }
}

impl Backdrop {
    /// A backdrop filling `container`, a layer-backed `NSView` (a native
    /// surface's view, as a `usize`). `None` where Core Animation lacks it.
    pub fn new(container: usize, behind_window: bool) -> Option<Backdrop> {
        let class = AnyClass::get(c"CABackdropLayer")?;
        let container = container as *mut AnyObject;
        unsafe {
            let host: *mut AnyObject = msg_send![container, layer];
            if host.is_null() {
                return None;
            }
            let backdrop: *mut AnyObject = msg_send![class, new];
            let _: () = msg_send![backdrop, setWindowServerAware: behind_window];
            // A quarter-size sample, blurred and drawn back up: cheap at
            // any strength, and smoother (the downsample half of Kawase).
            let _: () = msg_send![backdrop, setScale: 0.25f64];
            let _: () = msg_send![host, addSublayer: backdrop];
            let noise: *mut AnyObject = msg_send![objc2::class!(CALayer), new];
            if let Some(pattern) = noise_pattern() {
                let _: () = msg_send![noise, setBackgroundColor: pattern];
            }
            let _: () = msg_send![host, addSublayer: noise];
            Some(Backdrop { backdrop, noise, container, applied: None, holes: Vec::new() })
        }
    }

    /// Lays the layers out at the container's size and applies `look` when
    /// it changed (its `generation`) or the corners did.
    pub fn update(&mut self, look: &Look, generation: u64, corner: f64) {
        unsafe {
            let bounds: NSRect = msg_send![self.container, bounds];
            let frame = NSRect::new(NSPoint::new(0., 0.), bounds.size);
            let _: () = msg_send![objc2::class!(CATransaction), begin];
            let _: () = msg_send![objc2::class!(CATransaction), setDisableActions: true];
            let _: () = msg_send![self.backdrop, setFrame: frame];
            let _: () = msg_send![self.noise, setFrame: frame];
            let host: *mut AnyObject = msg_send![self.container, layer];
            if self.applied != Some((generation, corner)) {
                let _: () = msg_send![host, setCornerRadius: corner];
                let _: () = msg_send![host, setMasksToBounds: true];
                let mut filters = Vec::new();
                if look.strength > 0. {
                    filters.extend(filter(
                        "gaussianBlur",
                        &[("inputRadius", number(look.strength as f64)), ("inputNormalizeEdges", number(1.))],
                    ));
                }
                filters.extend(filter("colorSaturate", &[("inputAmount", number(look.vibrancy as f64))]));
                filters.extend(filter("colorBrightness", &[("inputAmount", number(look.brightness as f64))]));
                filters.extend(filter("colorContrast", &[("inputAmount", number(look.contrast as f64))]));
                let array: *mut AnyObject = msg_send![objc2::class!(NSArray), arrayWithObjects: filters.as_ptr(), count: filters.len()];
                let _: () = msg_send![self.backdrop, setFilters: array];
                let _: () = msg_send![self.noise, setOpacity: look.noise];
                self.applied = Some((generation, corner));
            }
            let _: () = msg_send![objc2::class!(CATransaction), commit];
        }
    }
}

impl Backdrop {
    /// Leaves `holes` (rectangles in window points, top-left origin)
    /// unblurred: panes whose blur is off show what is behind them as it is.
    pub fn set_holes(&mut self, holes: &[(f64, f64, f64, f64)]) {
        if self.holes == holes {
            return;
        }
        self.holes = holes.to_vec();
        unsafe {
            let host: *mut AnyObject = msg_send![self.container, layer];
            if host.is_null() {
                return;
            }
            if holes.is_empty() {
                let _: () = msg_send![host, setMask: std::ptr::null_mut::<AnyObject>()];
                return;
            }
            // Window points to the container's own coordinates, through the
            // window's content view, whichever way each is flipped.
            let window: *mut AnyObject = msg_send![self.container, window];
            if window.is_null() {
                return;
            }
            let content: *mut AnyObject = msg_send![window, contentView];
            let content_bounds: NSRect = msg_send![content, bounds];
            let flipped: bool = msg_send![content, isFlipped];
            let bounds: NSRect = msg_send![self.container, bounds];
            let path = CGPathCreateMutable();
            CGPathAddRect(path, std::ptr::null(), bounds);
            for (x, y, w, h) in holes {
                let y = if flipped { *y } else { content_bounds.size.height - y - h };
                let in_content = NSRect::new(NSPoint::new(*x, y), NSSize::new(*w, *h));
                let local: NSRect = msg_send![self.container, convertRect: in_content, fromView: content];
                CGPathAddRect(path, std::ptr::null(), local);
            }
            let mask: *mut AnyObject = msg_send![objc2::class!(CAShapeLayer), new];
            let _: () = msg_send![mask, setFrame: bounds];
            let _: () = msg_send![mask, setPath: path];
            let _: () = msg_send![mask, setFillRule: &*string("even-odd")];
            let _: () = msg_send![host, setMask: mask];
            let _: () = msg_send![mask, release];
            CGPathRelease(path);
        }
    }
}

impl Backdrop {
    /// For checks: how many holes are cut.
    pub fn holes_for_check(&self) -> usize {
        self.holes.len()
    }
}

impl Drop for Backdrop {
    fn drop(&mut self) {
        unsafe {
            let _: () = msg_send![self.backdrop, removeFromSuperlayer];
            let _: () = msg_send![self.noise, removeFromSuperlayer];
            let _: () = msg_send![self.backdrop, release];
            let _: () = msg_send![self.noise, release];
        }
    }
}

// CoreGraphics, for the grain tile.
#[allow(non_snake_case)]
unsafe extern "C" {
    fn CGColorSpaceCreateDeviceGray() -> *mut c_void;
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits: usize,
        row: usize,
        space: *mut c_void,
        info: u32,
    ) -> *mut c_void;
    fn CGBitmapContextCreateImage(context: *mut c_void) -> *mut CGImage;
    fn CGContextRelease(context: *mut c_void);
    fn CGColorSpaceRelease(space: *mut c_void);
    fn CGImageRelease(image: *mut CGImage);
    fn CGColorRetain(color: *mut CGColor) -> *mut CGColor;
    fn CGPathCreateMutable() -> *mut CGPath;
    fn CGPathAddRect(path: *mut CGPath, transform: *const c_void, rect: NSRect);
    fn CGPathRelease(path: *mut CGPath);
}

/// A 128-point tile of grey grain as a pattern colour (`CGColor`), made
/// once; its strength is the noise layer's opacity.
fn noise_pattern() -> Option<*mut CGColor> {
    thread_local! {
        static PATTERN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }
    if let Some(pattern) = PATTERN.with(|p| (p.get() != 0).then(|| p.get())) {
        return Some(pattern as *mut CGColor);
    }
    const SIDE: usize = 256;
    // A fixed linear congruential sequence: the same grain every launch.
    let mut state: u32 = 0x9e37_79b9;
    let mut pixels: Vec<u8> = (0..SIDE * SIDE)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        })
        .collect();
    unsafe {
        let space = CGColorSpaceCreateDeviceGray();
        let context = CGBitmapContextCreate(pixels.as_mut_ptr().cast(), SIDE, SIDE, 8, SIDE, space, 0);
        CGColorSpaceRelease(space);
        if context.is_null() {
            return None;
        }
        let image = CGBitmapContextCreateImage(context);
        CGContextRelease(context);
        if image.is_null() {
            return None;
        }
        // At 2× the tile covers 128 points.
        let size = NSSize::new(SIDE as f64 / 2., SIDE as f64 / 2.);
        let ns_image: *mut AnyObject = msg_send![objc2::class!(NSImage), alloc];
        let ns_image: *mut AnyObject = msg_send![ns_image, initWithCGImage: image, size: size];
        CGImageRelease(image);
        let color: *mut AnyObject = msg_send![objc2::class!(NSColor), colorWithPatternImage: ns_image];
        let cg: *mut CGColor = msg_send![color, CGColor];
        if cg.is_null() {
            return None;
        }
        // Kept for the app's life. `CGColor` hands back an autoreleased
        // colour: kept unretained, it was freed with the pool, and the next
        // blur made (blur turned off, then on) crashed setting it (October
        // 25, 2026).
        let cg = CGColorRetain(cg);
        PATTERN.with(|p| p.set(cg as usize));
        Some(cg)
    }
}
