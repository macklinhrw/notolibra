//! Decoding files and bytes to [`Bitmap`]s at the size a view needs.
//!
//! On macOS ImageIO does the work (`imageio`): it reads only what a smaller
//! size needs (a JPEG decodes at ½, ¼ or ⅛ through DCT scaling, so a 24 MP
//! photo's 384 px level takes a few milliseconds), applies EXIF orientation,
//! and converts any embedded profile to sRGB. It reads PNG, JPEG, GIF (first
//! frame), WebP, HEIC, AVIF, TIFF and BMP. Elsewhere, and for formats ImageIO
//! refuses, the `image` crate decodes PNG, JPEG, GIF, WebP and BMP.
//!
//! Sizes are oriented: a portrait photo stored landscape with EXIF
//! orientation 6 reports its portrait size, as the browser shows it.

use crate::bitmap::Bitmap;
use std::path::Path;

/// An image's oriented size, read from its header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub width: u32,
    pub height: u32,
}

/// The size to decode at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// The image's own size.
    Natural,
    /// At most this many pixels on the longer side, keeping the aspect ratio
    /// (never larger than natural).
    Fit(u32),
    /// Exactly this size, stretched if the aspect differs (as
    /// `createImageBitmap` with `resizeWidth` and `resizeHeight` does).
    Exact(u32, u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// The file can't be read.
    Missing(String),
    /// The bytes aren't an image this build reads.
    Unsupported(String),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecodeError::Missing(message) | DecodeError::Unsupported(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for DecodeError {}

/// Images larger than this many pixels are refused (a 1-gigapixel image
/// would need 4 GB decoded).
pub const MAX_PIXELS: u64 = 400_000_000;

/// The oriented size of the image at `path`.
pub fn probe(path: &Path) -> Result<Info, DecodeError> {
    #[cfg(target_os = "macos")]
    if let Some(info) = imageio::probe_path(path) {
        return Ok(info);
    }
    let bytes = std::fs::read(path).map_err(|e| DecodeError::Missing(format!("{}: {e}", path.display())))?;
    fallback::probe(&bytes)
}

/// The oriented size of an encoded image.
pub fn probe_bytes(bytes: &[u8]) -> Result<Info, DecodeError> {
    #[cfg(target_os = "macos")]
    if let Some(info) = imageio::probe_bytes(bytes) {
        return Ok(info);
    }
    fallback::probe(bytes)
}

/// Draws a CoreGraphics image at `width × height` (the system thumbnails).
#[cfg(target_os = "macos")]
pub(crate) fn draw_cg_image(image: &core_graphics::image::CGImage, width: u32, height: u32) -> Bitmap {
    imageio::draw(image, width, height)
}

/// Decodes the image at `path`.
pub fn decode(path: &Path, size: Size) -> Result<Bitmap, DecodeError> {
    if !path.is_file() {
        return Err(DecodeError::Missing(format!("{} is missing", path.display())));
    }
    #[cfg(target_os = "macos")]
    if let Some(bitmap) = imageio::decode_path(path, size) {
        return Ok(bitmap);
    }
    let bytes = std::fs::read(path).map_err(|e| DecodeError::Missing(format!("{}: {e}", path.display())))?;
    fallback::decode(&bytes, size)
}

/// Decodes an encoded image.
pub fn decode_bytes(bytes: &[u8], size: Size) -> Result<Bitmap, DecodeError> {
    #[cfg(target_os = "macos")]
    if let Some(bitmap) = imageio::decode_bytes(bytes, size) {
        return Ok(bitmap);
    }
    fallback::decode(bytes, size)
}

/// PNG bytes for a bitmap (alpha kept).
pub fn encode_png(bitmap: &Bitmap) -> Result<Vec<u8>, DecodeError> {
    #[cfg(target_os = "macos")]
    if let Some(bytes) = imageio::encode(bitmap, "public.png", None) {
        return Ok(bytes);
    }
    fallback::encode_png(bitmap)
}

/// JPEG bytes for a bitmap at `quality` (0–1); alpha is dropped over black.
pub fn encode_jpeg(bitmap: &Bitmap, quality: f64) -> Result<Vec<u8>, DecodeError> {
    #[cfg(target_os = "macos")]
    if let Some(bytes) = imageio::encode(bitmap, "public.jpeg", Some(quality)) {
        return Ok(bytes);
    }
    fallback::encode_jpeg(bitmap, quality)
}

/// The decoded size `Size` gives an image of `info`'s size.
pub fn target_size(info: Info, size: Size) -> (u32, u32) {
    match size {
        Size::Natural => (info.width, info.height),
        Size::Exact(w, h) => (w.max(1), h.max(1)),
        Size::Fit(side) => {
            let longest = info.width.max(info.height).max(1);
            if side >= longest {
                (info.width, info.height)
            } else {
                let scale = side as f64 / longest as f64;
                (((info.width as f64 * scale).round() as u32).max(1), ((info.height as f64 * scale).round() as u32).max(1))
            }
        }
    }
}

mod fallback {
    use super::*;
    use image::{DynamicImage, ImageDecoder, ImageReader, imageops::FilterType};
    use std::io::Cursor;

    fn reader(bytes: &[u8]) -> Result<ImageReader<Cursor<&[u8]>>, DecodeError> {
        ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| DecodeError::Unsupported(e.to_string()))
    }

    pub fn probe(bytes: &[u8]) -> Result<Info, DecodeError> {
        let mut decoder = reader(bytes)?.into_decoder().map_err(|e| DecodeError::Unsupported(e.to_string()))?;
        let (w, h) = decoder.dimensions();
        let swap = decoder.orientation().is_ok_and(|o| {
            matches!(
                o,
                image::metadata::Orientation::Rotate90
                    | image::metadata::Orientation::Rotate270
                    | image::metadata::Orientation::Rotate90FlipH
                    | image::metadata::Orientation::Rotate270FlipH
            )
        });
        Ok(if swap { Info { width: h, height: w } } else { Info { width: w, height: h } })
    }

    pub fn decode(bytes: &[u8], size: Size) -> Result<Bitmap, DecodeError> {
        let mut decoder = reader(bytes)?.into_decoder().map_err(|e| DecodeError::Unsupported(e.to_string()))?;
        let (w, h) = decoder.dimensions();
        if w as u64 * h as u64 > MAX_PIXELS {
            return Err(DecodeError::Unsupported("The image is too large.".into()));
        }
        let orientation = decoder.orientation().ok();
        let mut image = DynamicImage::from_decoder(decoder).map_err(|e| DecodeError::Unsupported(e.to_string()))?;
        if let Some(orientation) = orientation {
            image.apply_orientation(orientation);
        }
        let info = Info { width: image.width(), height: image.height() };
        let (tw, th) = target_size(info, size);
        let image = if (tw, th) == (info.width, info.height) { image } else { image.resize_exact(tw, th, FilterType::Triangle) };
        let rgba = image.into_rgba8();
        Ok(Bitmap::from_rgba(rgba.width(), rgba.height(), rgba.into_raw()))
    }

    pub fn encode_png(bitmap: &Bitmap) -> Result<Vec<u8>, DecodeError> {
        let mut out = Vec::new();
        image::RgbaImage::from_raw(bitmap.width, bitmap.height, bitmap.to_rgba())
            .ok_or_else(|| DecodeError::Unsupported("bad bitmap".into()))?
            .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
            .map_err(|e| DecodeError::Unsupported(e.to_string()))?;
        Ok(out)
    }

    pub fn encode_jpeg(bitmap: &Bitmap, quality: f64) -> Result<Vec<u8>, DecodeError> {
        let rgba = bitmap.to_rgba();
        let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        let mut out = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, (quality * 100.).round().clamp(1., 100.) as u8);
        encoder
            .encode(&rgb, bitmap.width, bitmap.height, image::ExtendedColorType::Rgb8)
            .map_err(|e| DecodeError::Unsupported(e.to_string()))?;
        Ok(out)
    }
}

#[cfg(target_os = "macos")]
mod imageio {
    //! ImageIO through its C API. Every object created here is released
    //! before returning (`CFType` wrappers own them).
    use super::*;
    use crate::bitmap::unpremultiply;
    use core_foundation::base::{CFType, CFTypeRef, TCFType};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::data::{CFData, CFDataRef};
    use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
    use core_foundation::number::CFNumber;
    use core_foundation::string::{CFString, CFStringRef};
    use core_foundation::url::{CFURL, CFURLRef};
    use core_graphics::color_space::{CGColorSpace, kCGColorSpaceSRGB};
    use core_graphics::context::{CGContext, CGInterpolationQuality};
    use core_graphics::geometry::{CGPoint, CGRect, CGSize};
    use core_graphics::image::CGImage;
    use foreign_types::ForeignType;
    use std::ffi::c_void;

    type CGImageSourceRef = *const c_void;
    type CGImageDestinationRef = *const c_void;
    type CFMutableDataRef = *mut c_void;

    #[link(name = "ImageIO", kind = "framework")]
    unsafe extern "C" {
        fn CGImageSourceCreateWithURL(url: CFURLRef, options: CFDictionaryRef) -> CGImageSourceRef;
        fn CGImageSourceCreateWithData(data: CFDataRef, options: CFDictionaryRef) -> CGImageSourceRef;
        fn CGImageSourceGetCount(source: CGImageSourceRef) -> usize;
        fn CGImageSourceCopyPropertiesAtIndex(source: CGImageSourceRef, index: usize, options: CFDictionaryRef) -> CFDictionaryRef;
        fn CGImageSourceCreateThumbnailAtIndex(
            source: CGImageSourceRef,
            index: usize,
            options: CFDictionaryRef,
        ) -> *mut core_graphics::sys::CGImage;
        fn CGImageDestinationCreateWithData(
            data: CFMutableDataRef,
            kind: CFStringRef,
            count: usize,
            options: CFDictionaryRef,
        ) -> CGImageDestinationRef;
        fn CGImageDestinationAddImage(
            destination: CGImageDestinationRef,
            image: *mut core_graphics::sys::CGImage,
            properties: CFDictionaryRef,
        );
        fn CGImageDestinationFinalize(destination: CGImageDestinationRef) -> bool;
        static kCGImagePropertyPixelWidth: CFStringRef;
        static kCGImagePropertyPixelHeight: CFStringRef;
        static kCGImagePropertyOrientation: CFStringRef;
        static kCGImageSourceCreateThumbnailFromImageAlways: CFStringRef;
        static kCGImageSourceThumbnailMaxPixelSize: CFStringRef;
        static kCGImageSourceCreateThumbnailWithTransform: CFStringRef;
        static kCGImageSourceShouldCacheImmediately: CFStringRef;
        static kCGImageSourceShouldCache: CFStringRef;
        static kCGImageDestinationLossyCompressionQuality: CFStringRef;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(object: CFTypeRef);
        fn CFDataCreateMutable(allocator: *const c_void, capacity: isize) -> CFMutableDataRef;
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGImageGetAlphaInfo(image: *mut core_graphics::sys::CGImage) -> u32;
    }

    /// Owns a CoreFoundation object created here.
    struct Owned(CFTypeRef);
    impl Drop for Owned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: created by a `Create`/`Copy` function, released once.
                unsafe { CFRelease(self.0) };
            }
        }
    }

    fn key(name: CFStringRef) -> CFString {
        // SAFETY: ImageIO's constant keys live for the process.
        unsafe { CFString::wrap_under_get_rule(name) }
    }

    fn options(entries: &[(CFStringRef, CFType)]) -> CFDictionary<CFString, CFType> {
        let pairs: Vec<(CFString, CFType)> = entries.iter().map(|(k, v)| (key(*k), v.clone())).collect();
        CFDictionary::from_CFType_pairs(&pairs)
    }

    fn source_for_path(path: &Path) -> Option<Owned> {
        let url = CFURL::from_path(path, false)?;
        let no_cache = options(&[(unsafe { kCGImageSourceShouldCache }, CFBoolean::false_value().as_CFType())]);
        // SAFETY: valid URL and dictionary for the call's duration.
        let source = unsafe { CGImageSourceCreateWithURL(url.as_concrete_TypeRef(), no_cache.as_concrete_TypeRef()) };
        (!source.is_null()).then(|| Owned(source))
    }

    fn source_for_bytes(bytes: &[u8]) -> Option<(Owned, CFData)> {
        let data = CFData::from_buffer(bytes);
        let no_cache = options(&[(unsafe { kCGImageSourceShouldCache }, CFBoolean::false_value().as_CFType())]);
        // SAFETY: as above; the data outlives the source (returned with it).
        let source = unsafe { CGImageSourceCreateWithData(data.as_concrete_TypeRef(), no_cache.as_concrete_TypeRef()) };
        (!source.is_null()).then(|| (Owned(source), data))
    }

    fn number(dictionary: &CFDictionary, name: CFStringRef) -> Option<i64> {
        let value = dictionary.find(name as *const c_void)?;
        // SAFETY: ImageIO stores these properties as CFNumbers.
        let number: CFNumber = unsafe { CFNumber::wrap_under_get_rule(*value as *const _) };
        number.to_i64()
    }

    fn probe_source(source: &Owned) -> Option<Info> {
        // SAFETY: a live source.
        if unsafe { CGImageSourceGetCount(source.0) } == 0 {
            return None;
        }
        let properties = unsafe { CGImageSourceCopyPropertiesAtIndex(source.0, 0, std::ptr::null()) };
        if properties.is_null() {
            return None;
        }
        // SAFETY: a Copy function's result, owned by the wrapper.
        let properties: CFDictionary = unsafe { CFDictionary::wrap_under_create_rule(properties) };
        let width = number(&properties, unsafe { kCGImagePropertyPixelWidth })?;
        let height = number(&properties, unsafe { kCGImagePropertyPixelHeight })?;
        let orientation = number(&properties, unsafe { kCGImagePropertyOrientation }).unwrap_or(1);
        let (width, height) = (width.max(0) as u32, height.max(0) as u32);
        Some(if orientation >= 5 { Info { width: height, height: width } } else { Info { width, height } })
    }

    pub fn probe_path(path: &Path) -> Option<Info> {
        probe_source(&source_for_path(path)?)
    }

    pub fn probe_bytes(bytes: &[u8]) -> Option<Info> {
        let (source, _data) = source_for_bytes(bytes)?;
        probe_source(&source)
    }

    fn decode_source(source: &Owned, size: Size) -> Option<Bitmap> {
        let info = probe_source(source)?;
        if info.width == 0 || info.height == 0 || info.width as u64 * info.height as u64 > MAX_PIXELS {
            return None;
        }
        let (tw, th) = target_size(info, size);
        // Decode at the smallest size covering both sides wanted (ImageIO keeps
        // the aspect ratio and never enlarges), oriented, then draw at
        // exactly the size asked.
        let cover = (tw as f64 / info.width as f64).max(th as f64 / info.height as f64);
        let side = ((info.width.max(info.height) as f64 * cover).ceil() as u32).max(1);
        let thumbnail = options(&[
            (unsafe { kCGImageSourceCreateThumbnailFromImageAlways }, CFBoolean::true_value().as_CFType()),
            (unsafe { kCGImageSourceCreateThumbnailWithTransform }, CFBoolean::true_value().as_CFType()),
            (unsafe { kCGImageSourceShouldCacheImmediately }, CFBoolean::true_value().as_CFType()),
            (unsafe { kCGImageSourceThumbnailMaxPixelSize }, CFNumber::from(side as i64).as_CFType()),
        ]);
        // SAFETY: a live source and dictionary; the image is owned by `CGImage`.
        let raw = unsafe { CGImageSourceCreateThumbnailAtIndex(source.0, 0, thumbnail.as_concrete_TypeRef()) };
        if raw.is_null() {
            return None;
        }
        let image = unsafe { CGImage::from_ptr(raw) };
        Some(draw(&image, tw, th))
    }

    /// Draws `image` into a `width × height` sRGB BGRA context.
    pub(super) fn draw(image: &CGImage, width: u32, height: u32) -> Bitmap {
        // kCGImageAlphaNone, NoneSkipLast, NoneSkipFirst: opaque.
        let alpha = unsafe { CGImageGetAlphaInfo(image.as_ptr()) };
        let opaque = matches!(alpha, 0 | 5 | 6);
        let space = CGColorSpace::create_with_name(unsafe { kCGColorSpaceSRGB }).unwrap_or_else(CGColorSpace::create_device_rgb);
        // kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little: BGRA.
        let info = if opaque { 6 } else { 2 } | (2 << 12);
        let mut context = CGContext::create_bitmap_context(None, width as usize, height as usize, 8, width as usize * 4, &space, info);
        context.set_interpolation_quality(CGInterpolationQuality::CGInterpolationQualityHigh);
        let rect = CGRect::new(&CGPoint::new(0., 0.), &CGSize::new(width as f64, height as f64));
        context.draw_image(rect, image);
        let stride = context.bytes_per_row();
        let data = context.data();
        let mut bgra = if stride == width as usize * 4 {
            data.to_vec()
        } else {
            let mut out = Vec::with_capacity(width as usize * height as usize * 4);
            for row in 0..height as usize {
                out.extend_from_slice(&data[row * stride..row * stride + width as usize * 4]);
            }
            out
        };
        if opaque {
            for p in bgra.chunks_exact_mut(4) {
                p[3] = 255;
            }
        } else {
            unpremultiply(&mut bgra);
        }
        Bitmap { width, height, bgra }
    }

    pub fn decode_path(path: &Path, size: Size) -> Option<Bitmap> {
        decode_source(&source_for_path(path)?, size)
    }

    pub fn decode_bytes(bytes: &[u8], size: Size) -> Option<Bitmap> {
        let (source, _data) = source_for_bytes(bytes)?;
        decode_source(&source, size)
    }

    pub fn encode(bitmap: &Bitmap, kind: &str, quality: Option<f64>) -> Option<Vec<u8>> {
        let mut pixels = bitmap.bgra.clone();
        crate::bitmap::premultiply(&mut pixels);
        let space = CGColorSpace::create_with_name(unsafe { kCGColorSpaceSRGB }).unwrap_or_else(CGColorSpace::create_device_rgb);
        let provider = core_graphics::data_provider::CGDataProvider::from_buffer(std::sync::Arc::new(pixels));
        let image = CGImage::new(
            bitmap.width as usize,
            bitmap.height as usize,
            8,
            32,
            bitmap.width as usize * 4,
            &space,
            2 | (2 << 12),
            &provider,
            false,
            0,
        );
        // SAFETY: a new mutable data object, owned by `Owned`.
        let data = unsafe { CFDataCreateMutable(std::ptr::null(), 0) };
        if data.is_null() {
            return None;
        }
        let data = Owned(data as CFTypeRef);
        let kind = CFString::new(kind);
        let destination =
            unsafe { CGImageDestinationCreateWithData(data.0 as CFMutableDataRef, kind.as_concrete_TypeRef(), 1, std::ptr::null()) };
        if destination.is_null() {
            return None;
        }
        let destination = Owned(destination);
        let properties =
            quality.map(|q| options(&[(unsafe { kCGImageDestinationLossyCompressionQuality }, CFNumber::from(q).as_CFType())]));
        unsafe {
            CGImageDestinationAddImage(
                destination.0,
                image.as_ptr(),
                properties.as_ref().map_or(std::ptr::null(), |p| p.as_concrete_TypeRef()),
            );
            if !CGImageDestinationFinalize(destination.0) {
                return None;
            }
            let data: CFData = CFData::wrap_under_get_rule(data.0 as CFDataRef);
            Some(data.bytes().to_vec())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A procedural RGBA test image: a gradient with a transparent corner.
    pub(crate) fn gradient(width: u32, height: u32) -> Vec<u8> {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                let alpha = if x < width / 4 && y < height / 4 { 0 } else { 255 };
                rgba.extend_from_slice(&[(x * 255 / width.max(1)) as u8, (y * 255 / height.max(1)) as u8, 128, alpha]);
            }
        }
        rgba
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        fallback::encode_png(&Bitmap::from_rgba(width, height, gradient(width, height))).unwrap()
    }

    #[test]
    fn probes_and_decodes_at_sizes() {
        let bytes = png(400, 200);
        assert_eq!(probe_bytes(&bytes).unwrap(), Info { width: 400, height: 200 });
        let full = decode_bytes(&bytes, Size::Natural).unwrap();
        assert_eq!((full.width, full.height), (400, 200));
        // The transparent corner stays transparent; the rest is opaque.
        assert_eq!(full.rgba_at(10, 10).unwrap()[3], 0);
        let pixel = full.rgba_at(399, 199).unwrap();
        assert_eq!(pixel[3], 255);
        assert!(pixel[0] > 240 && pixel[1] > 240 && (pixel[2] as i32 - 128).abs() <= 2, "{pixel:?}");
        let fit = decode_bytes(&bytes, Size::Fit(100)).unwrap();
        assert_eq!((fit.width, fit.height), (100, 50));
        let exact = decode_bytes(&bytes, Size::Exact(96, 96)).unwrap();
        assert_eq!((exact.width, exact.height), (96, 96));
        // Fit never enlarges.
        let small = decode_bytes(&bytes, Size::Fit(4000)).unwrap();
        assert_eq!((small.width, small.height), (400, 200));
    }

    #[test]
    fn decodes_files_and_reports_missing_ones() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        std::fs::write(&path, png(64, 32)).unwrap();
        assert_eq!(probe(&path).unwrap(), Info { width: 64, height: 32 });
        assert_eq!(decode(&path, Size::Fit(16)).map(|b| (b.width, b.height)).unwrap(), (16, 8));
        assert!(matches!(decode(&dir.path().join("gone.png"), Size::Natural), Err(DecodeError::Missing(_))));
        std::fs::write(dir.path().join("bad.png"), b"not an image").unwrap();
        assert!(decode(&dir.path().join("bad.png"), Size::Natural).is_err());
    }

    #[test]
    fn encodes_png_and_jpeg() {
        let bitmap = Bitmap::from_rgba(50, 40, gradient(50, 40));
        let png = encode_png(&bitmap).unwrap();
        assert_eq!(&png[..4], &[0x89, b'P', b'N', b'G']);
        let back = decode_bytes(&png, Size::Natural).unwrap();
        assert_eq!(back.rgba_at(5, 5).unwrap()[3], 0);
        assert_eq!(back.rgba_at(30, 30), bitmap.rgba_at(30, 30));
        let jpeg = encode_jpeg(&bitmap, 0.84).unwrap();
        assert_eq!(&jpeg[..2], &[0xff, 0xd8]);
        assert_eq!(probe_bytes(&jpeg).unwrap(), Info { width: 50, height: 40 });
    }

    #[test]
    fn fit_sizes_round_like_the_browser() {
        let info = Info { width: 1000, height: 333 };
        assert_eq!(target_size(info, Size::Fit(256)), (256, 85));
        assert_eq!(target_size(info, Size::Natural), (1000, 333));
        assert_eq!(target_size(info, Size::Exact(0, 7)), (1, 7));
    }
}
