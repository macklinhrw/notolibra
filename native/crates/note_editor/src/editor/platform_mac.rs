//! The macOS back end of `super` (platform.rs): CoreGraphics draws PDF
//! pages, ImageIO decodes AVIF, AVFoundation plays audio and video and
//! reads poster frames. Plain C and Objective-C calls; no new crates.

use super::{Bitmap, MediaProbe};
use note_model::embeds::{PdfCrop, pdf_viewport};
use objc2::encode::{Encode, Encoding, RefEncode};
use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_core_foundation::CFRetained;
use objc2_core_video::CVPixelBuffer;
use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{NonNull, null, null_mut};

type CFRef = *const c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGAffineTransform {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    tx: f64,
    ty: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CMTime {
    value: i64,
    timescale: i32,
    flags: u32,
    epoch: i64,
}

// SAFETY: CMTime's layout and its Objective-C type encoding `{?=qiIq}`.
unsafe impl Encode for CMTime {
    const ENCODING: Encoding = Encoding::Struct("?", &[Encoding::LongLong, Encoding::Int, Encoding::UInt, Encoding::LongLong]);
}
unsafe impl RefEncode for CMTime {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: CFRef);
    fn CFDataCreate(allocator: CFRef, bytes: *const u8, length: isize) -> CFRef;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGColorSpaceSRGB: CFRef;
    fn CGColorSpaceCreateWithName(name: CFRef) -> CFRef;
    fn CGDataProviderCreateWithCFData(data: CFRef) -> CFRef;
    fn CGPDFDocumentCreateWithProvider(provider: CFRef) -> CFRef;
    fn CGPDFDocumentIsUnlocked(document: CFRef) -> bool;
    fn CGPDFDocumentGetNumberOfPages(document: CFRef) -> usize;
    fn CGPDFDocumentGetPage(document: CFRef, number: usize) -> CFRef;
    fn CGPDFPageGetBoxRect(page: CFRef, kind: i32) -> CGRect;
    fn CGPDFPageGetRotationAngle(page: CFRef) -> i32;
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: CFRef,
        info: u32,
    ) -> CFRef;
    fn CGContextSetRGBFillColor(context: CFRef, red: f64, green: f64, blue: f64, alpha: f64);
    fn CGContextFillRect(context: CFRef, rect: CGRect);
    fn CGContextTranslateCTM(context: CFRef, tx: f64, ty: f64);
    fn CGContextScaleCTM(context: CFRef, sx: f64, sy: f64);
    fn CGContextConcatCTM(context: CFRef, transform: CGAffineTransform);
    fn CGContextClipToRect(context: CFRef, rect: CGRect);
    fn CGContextDrawPDFPage(context: CFRef, page: CFRef);
    fn CGContextDrawImage(context: CFRef, rect: CGRect, image: CFRef);
    fn CGImageGetWidth(image: CFRef) -> usize;
    fn CGImageGetHeight(image: CFRef) -> usize;
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCreateWithData(data: CFRef, options: CFRef) -> CFRef;
    fn CGImageSourceCreateImageAtIndex(source: CFRef, index: usize, options: CFRef) -> CFRef;
}

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    static kCMTimeZero: CMTime;
    fn CMTimeGetSeconds(time: CMTime) -> f64;
    fn CMTimeMakeWithSeconds(seconds: f64, timescale: i32) -> CMTime;
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    static kCVPixelBufferPixelFormatTypeKey: CFRef;
    static kCVPixelBufferIOSurfacePropertiesKey: CFRef;
    static kCVPixelBufferMetalCompatibilityKey: CFRef;
}

#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {
    fn CACurrentMediaTime() -> f64;
}

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {}

/// Releases a Core Foundation object when dropped.
struct Owned(CFRef);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: a +1 reference from a Create call.
            unsafe { CFRelease(self.0) };
        }
    }
}

/// `kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little`: BGRA.
const BGRA: u32 = 2 | (2 << 12);

fn data(bytes: &[u8]) -> Owned {
    // SAFETY: copies `bytes`.
    Owned(unsafe { CFDataCreate(null(), bytes.as_ptr(), bytes.len() as isize) })
}

/// A premultiplied BGRA bitmap context over `pixels`, in sRGB.
fn context(pixels: &mut [u8], width: usize, height: usize) -> Option<(Owned, Owned)> {
    // SAFETY: `pixels` holds `width * height * 4` bytes and outlives the context.
    unsafe {
        let space = Owned(CGColorSpaceCreateWithName(kCGColorSpaceSRGB));
        let context = Owned(CGBitmapContextCreate(pixels.as_mut_ptr().cast(), width, height, 8, width * 4, space.0, BGRA));
        (!context.0.is_null()).then_some((context, space))
    }
}

pub fn render_pdf(bytes: &[u8], page: u32, crop: impl FnOnce([f64; 4], i32) -> Result<PdfCrop, String>) -> Result<Bitmap, String> {
    let data = data(bytes);
    // SAFETY: each object is checked before use and released by `Owned`;
    // pages belong to their document.
    unsafe {
        let provider = Owned(CGDataProviderCreateWithCFData(data.0));
        let document = Owned(CGPDFDocumentCreateWithProvider(provider.0));
        if document.0.is_null() {
            return Err("Invalid PDF structure.".into());
        }
        if !CGPDFDocumentIsUnlocked(document.0) {
            return Err("No password given".into());
        }
        if page == 0 || page as usize > CGPDFDocumentGetNumberOfPages(document.0) {
            return Err("PDF page not found.".into());
        }
        let handle = CGPDFDocumentGetPage(document.0, page as usize);
        if handle.is_null() {
            return Err("PDF page not found.".into());
        }
        // The crop box within the media box: pdf.js's `view`.
        let r = CGPDFPageGetBoxRect(handle, 1);
        let view = [r.x, r.y, r.x + r.width, r.y + r.height];
        let rotate = CGPDFPageGetRotationAngle(handle);
        let c = crop(view, rotate)?;
        let (width, height) = (c.canvas.0 as usize, c.canvas.1 as usize);
        if width == 0 || height == 0 {
            return Err("Cannot render PDF region.".into());
        }
        let mut pixels = vec![0u8; width * height * 4];
        let Some((context, _space)) = context(&mut pixels, width, height) else {
            return Err("Cannot render PDF region.".into());
        };
        let ctx = context.0;
        CGContextSetRGBFillColor(ctx, 1., 1., 1., 1.);
        CGContextFillRect(ctx, CGRect { x: 0., y: 0., width: width as f64, height: height as f64 });
        // Canvas pixels (y down) from the viewport moved to the region.
        CGContextTranslateCTM(ctx, 0., height as f64);
        CGContextScaleCTM(ctx, 1., -1.);
        CGContextTranslateCTM(ctx, -c.x * c.scale, -c.y * c.scale);
        let (t, _, _) = pdf_viewport(view, rotate, c.scale);
        CGContextConcatCTM(ctx, CGAffineTransform { a: t[0], b: t[1], c: t[2], d: t[3], tx: t[4], ty: t[5] });
        CGContextClipToRect(ctx, r);
        CGContextDrawPDFPage(ctx, handle);
        drop(context);
        Ok(Bitmap { bgra: pixels, width: width as u32, height: height as u32 })
    }
}

/// Draws a `CGImage` into straight-alpha BGRA.
fn bitmap(image: CFRef) -> Option<Bitmap> {
    // SAFETY: `image` is a live CGImage.
    let (width, height) = unsafe { (CGImageGetWidth(image), CGImageGetHeight(image)) };
    if width == 0 || height == 0 || width * height > 64 * 1024 * 1024 {
        return None;
    }
    let mut pixels = vec![0u8; width * height * 4];
    {
        let (context, _space) = context(&mut pixels, width, height)?;
        // SAFETY: a live context and image.
        unsafe { CGContextDrawImage(context.0, CGRect { x: 0., y: 0., width: width as f64, height: height as f64 }, image) };
    }
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = pixel[3] as u32;
        if alpha != 0 && alpha != 255 {
            for channel in &mut pixel[..3] {
                *channel = ((*channel as u32 * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    Some(Bitmap { bgra: pixels, width: width as u32, height: height as u32 })
}

pub fn decode_image(bytes: &[u8]) -> Option<Bitmap> {
    let data = data(bytes);
    // SAFETY: checked and released as above.
    unsafe {
        let source = Owned(CGImageSourceCreateWithData(data.0, null()));
        if source.0.is_null() {
            return None;
        }
        let image = Owned(CGImageSourceCreateImageAtIndex(source.0, 0, null()));
        if image.0.is_null() {
            return None;
        }
        bitmap(image.0)
    }
}

/// An `NSURL` for a `file://` path or an http(s) address.
fn url(address: &str) -> Option<Retained<AnyObject>> {
    let string = objc2_foundation::NSString::from_str(address.strip_prefix("file://").unwrap_or(address));
    // SAFETY: class methods taking an NSString.
    unsafe {
        if address.starts_with("file://") {
            msg_send![class!(NSURL), fileURLWithPath: &*string]
        } else {
            msg_send![class!(NSURL), URLWithString: &*string]
        }
    }
}

const UNREADABLE: &str = "Could not load this media. Check the file or format.";

pub fn probe_media(address: &str, video: bool) -> Result<MediaProbe, String> {
    autoreleasepool(|_| {
        let url = url(address).ok_or(UNREADABLE)?;
        // SAFETY: AVFoundation calls with live objects; null options.
        unsafe {
            let asset: Option<Retained<AnyObject>> = msg_send![class!(AVURLAsset), URLAssetWithURL: &*url, options: null::<AnyObject>()];
            let asset = asset.ok_or(UNREADABLE)?;
            let playable: bool = msg_send![&*asset, isPlayable];
            if !playable {
                return Err(UNREADABLE.to_owned());
            }
            let duration: CMTime = msg_send![&*asset, duration];
            let duration = CMTimeGetSeconds(duration);
            let poster = if video {
                let generator: Retained<AnyObject> = msg_send![class!(AVAssetImageGenerator), assetImageGeneratorWithAsset: &*asset];
                let _: () = msg_send![&*generator, setAppliesPreferredTrackTransform: true];
                let image: CFRef = msg_send![
                    &*generator,
                    copyCGImageAtTime: kCMTimeZero,
                    actualTime: null_mut::<CMTime>(),
                    error: null_mut::<*mut AnyObject>()
                ];
                if image.is_null() {
                    return Err(UNREADABLE.to_owned());
                }
                let image = Owned(image);
                bitmap(image.0)
            } else {
                None
            };
            Ok(MediaProbe { duration: if duration.is_finite() { duration } else { 0. }, poster })
        }
    })
}

/// A decoded video frame for `Window::paint_surface`.
#[derive(Clone)]
pub struct VideoFrame(pub CFRetained<CVPixelBuffer>);

/// An `AVPlayer` for one embed, with a video output when it shows video.
pub struct Player {
    player: Retained<AnyObject>,
    output: Option<Retained<AnyObject>>,
    last: RefCell<Option<VideoFrame>>,
    /// Its own mute (the embed's button, the episode's).
    muted: std::cell::Cell<bool>,
    /// What the audio model asks (`crate::audio`): played at its gain,
    /// silent when it or the own mute mutes.
    audio: std::cell::Cell<crate::audio::Output>,
}

impl Player {
    pub fn new(address: &str, video: bool) -> Option<Player> {
        let url = url(address)?;
        // SAFETY: AVFoundation constructors on the main thread.
        unsafe {
            let item: Option<Retained<AnyObject>> = msg_send![class!(AVPlayerItem), playerItemWithURL: &*url];
            let item = item?;
            let output = if video {
                // Full-range 4:2:0 in IOSurfaces: what gpui composites.
                let format: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithUnsignedInt: 0x3432_3066u32];
                let surface: Retained<AnyObject> = msg_send![class!(NSDictionary), dictionary];
                let metal: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithBool: true];
                let keys = [kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferMetalCompatibilityKey];
                let values: [*const AnyObject; 3] = [&*format, &*surface, &*metal];
                let attributes: Retained<AnyObject> = msg_send![
                    class!(NSDictionary),
                    dictionaryWithObjects: values.as_ptr(),
                    forKeys: keys.as_ptr().cast::<*const AnyObject>(),
                    count: 3usize
                ];
                let allocated: Allocated<AnyObject> = msg_send![class!(AVPlayerItemVideoOutput), alloc];
                let output: Retained<AnyObject> = msg_send![allocated, initWithPixelBufferAttributes: &*attributes];
                let _: () = msg_send![&*item, addOutput: &*output];
                Some(output)
            } else {
                None
            };
            let player: Retained<AnyObject> = msg_send![class!(AVPlayer), playerWithPlayerItem: &*item];
            Some(Player {
                player,
                output,
                last: RefCell::new(None),
                muted: std::cell::Cell::new(false),
                audio: std::cell::Cell::new(crate::audio::Output::FULL),
            })
        }
    }

    pub fn play(&self) {
        // SAFETY: a live AVPlayer.
        unsafe { msg_send![&*self.player, play] }
    }

    pub fn pause(&self) {
        // SAFETY: a live AVPlayer.
        unsafe { msg_send![&*self.player, pause] }
    }

    pub fn playing(&self) -> bool {
        // SAFETY: a live AVPlayer.
        let rate: f32 = unsafe { msg_send![&*self.player, rate] };
        rate != 0.
    }

    pub fn time(&self) -> f64 {
        // SAFETY: a live AVPlayer.
        let time = unsafe { CMTimeGetSeconds(msg_send![&*self.player, currentTime]) };
        if time.is_finite() { time.max(0.) } else { 0. }
    }

    pub fn seek(&self, seconds: f64) {
        // SAFETY: a live AVPlayer; exact seeking.
        unsafe {
            let to = CMTimeMakeWithSeconds(seconds.max(0.), 600);
            let _: () = msg_send![&*self.player, seekToTime: to, toleranceBefore: kCMTimeZero, toleranceAfter: kCMTimeZero];
        }
    }

    /// Its own mute.
    pub fn set_muted(&self, muted: bool) {
        self.muted.set(muted);
        self.apply();
    }

    pub fn muted(&self) -> bool {
        self.muted.get()
    }

    /// What the audio model asks of the player (`crate::audio`).
    pub fn set_output(&self, output: crate::audio::Output) {
        self.audio.set(output);
        self.apply();
    }

    /// What AVPlayer plays at: the model's gain, muted by it or the own mute.
    pub fn played_at(&self) -> (f32, bool) {
        let audio = self.audio.get();
        (audio.level().clamp(0., 1.), self.muted.get() || audio.muted)
    }

    fn apply(&self) {
        let (volume, muted) = self.played_at();
        // SAFETY: properties of a live AVPlayer.
        unsafe {
            let _: () = msg_send![&*self.player, setVolume: volume];
            let _: () = msg_send![&*self.player, setMuted: muted];
        }
    }

    /// The frame for now, or the last one shown when no newer one decoded.
    pub fn frame(&self) -> Option<VideoFrame> {
        let output = self.output.as_ref()?;
        // SAFETY: a live video output; the copied buffer is +1.
        unsafe {
            let time: CMTime = msg_send![&**output, itemTimeForHostTime: CACurrentMediaTime()];
            let fresh: bool = msg_send![&**output, hasNewPixelBufferForItemTime: time];
            if fresh {
                let buffer: *mut c_void = msg_send![&**output, copyPixelBufferForItemTime: time, itemTimeForDisplay: null_mut::<CMTime>()];
                if let Some(buffer) = NonNull::new(buffer.cast::<CVPixelBuffer>()) {
                    *self.last.borrow_mut() = Some(VideoFrame(CFRetained::from_raw(buffer)));
                }
            }
        }
        self.last.borrow().clone()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.pause();
    }
}
