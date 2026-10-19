//! The system's own previews of files no decoder here reads (PDFs, video,
//! audio, fonts, documents, 3D models…), as the Electron app's
//! `nativeImage.createThumbnailFromPath` gets them: on macOS QuickLook's
//! `QLThumbnailGenerator`, asked for its best representation of any kind (a
//! thumbnail, else the file's icon), at most `size` pixels on the longer
//! side. Blocks the calling thread until QuickLook answers (at most 15 s);
//! call it off the UI thread. Elsewhere there is none.

use crate::bitmap::Bitmap;
use std::path::Path;

/// The system thumbnail of the file at `path`, at most `size` pixels on its longer side.
pub fn thumbnail(path: &Path, size: u32) -> Option<Bitmap> {
    // QuickLook answers a missing file with a generic icon.
    if !path.is_file() {
        return None;
    }
    #[cfg(target_os = "macos")]
    return quicklook::thumbnail(path, size);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (path, size);
        None
    }
}

#[cfg(target_os = "macos")]
mod quicklook {
    use super::*;
    use block2::RcBlock;
    use core_graphics::image::CGImage;
    use foreign_types::ForeignType as _;
    use objc2::encode::{Encode, Encoding, RefEncode};
    use objc2::rc::{Allocated, Retained, autoreleasepool};
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    use std::ffi::c_void;
    use std::time::Duration;

    #[link(name = "QuickLookThumbnailing", kind = "framework")]
    unsafe extern "C" {}

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGImageRetain(image: *mut c_void) -> *mut c_void;
        fn CGImageGetWidth(image: *mut c_void) -> usize;
        fn CGImageGetHeight(image: *mut c_void) -> usize;
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGSize {
        width: f64,
        height: f64,
    }

    // SAFETY: the layout and encoding of CoreGraphics' `CGSize` on 64-bit platforms.
    unsafe impl Encode for CGSize {
        const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
    }

    /// A `CGImageRef`, so message sends check the right encoding.
    #[repr(transparent)]
    #[derive(Clone, Copy)]
    struct CGImageRef(*mut c_void);

    // SAFETY: a pointer to the opaque `CGImage` struct, as Objective-C encodes it.
    unsafe impl Encode for CGImageRef {
        const ENCODING: Encoding = Encoding::Pointer(&Encoding::Struct("CGImage", &[]));
    }
    // SAFETY: as above.
    unsafe impl RefEncode for CGImageRef {
        const ENCODING_REF: Encoding = Encoding::Pointer(&<Self as Encode>::ENCODING);
    }

    /// `QLThumbnailGenerationRequestRepresentationTypeAll`.
    const ALL: usize = usize::MAX;

    pub fn thumbnail(path: &Path, size: u32) -> Option<Bitmap> {
        let path = path.to_str()?;
        let (send, receive) = std::sync::mpsc::channel::<usize>();
        autoreleasepool(|_| {
            // SAFETY: documented QuickLookThumbnailing and Foundation messages with
            // their declared argument types; the request and URL are retained here
            // until the call returns, and the generator keeps the block.
            unsafe {
                let path = NSString::from_str(path);
                let url: Option<Retained<AnyObject>> = msg_send![class!(NSURL), fileURLWithPath: &*path];
                let url = url?;
                let side = size.max(1) as f64;
                let request: Allocated<AnyObject> = msg_send![class!(QLThumbnailGenerationRequest), alloc];
                let request: Option<Retained<AnyObject>> = msg_send![request, initWithFileAtURL: &*url, size: CGSize { width: side, height: side }, scale: 1.0f64, representationTypes: ALL];
                let request = request?;
                let generator: Option<Retained<AnyObject>> = msg_send![class!(QLThumbnailGenerator), sharedGenerator];
                let generator = generator?;
                let done = RcBlock::new(move |representation: *mut AnyObject, _error: *mut AnyObject| {
                    let mut image = std::ptr::null_mut();
                    if !representation.is_null() {
                        let cg: CGImageRef = msg_send![representation, CGImage];
                        if !cg.0.is_null() {
                            image = CGImageRetain(cg.0);
                        }
                    }
                    let _ = send.send(image as usize);
                });
                let _: () = msg_send![&*generator, generateBestRepresentationForRequest: &*request, completionHandler: &*done];
                Some(())
            }
        })?;
        let raw = receive.recv_timeout(Duration::from_secs(15)).ok().filter(|raw| *raw != 0)? as *mut c_void;
        // SAFETY: retained in the handler; `CGImage` takes over that reference.
        let (width, height) = unsafe { (CGImageGetWidth(raw), CGImageGetHeight(raw)) };
        let image = unsafe { CGImage::from_ptr(raw.cast()) };
        if width == 0 || height == 0 {
            return None;
        }
        // Never larger than asked, keeping the aspect ratio.
        let fit = (size as f64 / width.max(height) as f64).min(1.);
        let (w, h) = (((width as f64 * fit).round() as u32).max(1), ((height as f64 * fit).round() as u32).max(1));
        Some(crate::decode::draw_cg_image(&image, w, h))
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// A one-page PDF with a filled square, its cross-reference offsets computed.
    pub fn tiny_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 4 0 R >>".to_owned(),
            {
                let stream = "0.2 0.4 0.8 rg 20 20 160 260 re f";
                format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len())
            },
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, object) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for offset in offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
        out
    }

    #[test]
    fn previews_files_no_decoder_reads() {
        let dir = tempfile::tempdir().unwrap();
        let pdf = dir.path().join("page.pdf");
        std::fs::write(&pdf, tiny_pdf()).unwrap();
        let thumb = thumbnail(&pdf, 256).expect("a PDF thumbnail");
        assert!(thumb.width.max(thumb.height) <= 256 && thumb.height > thumb.width, "{}×{}", thumb.width, thumb.height);
        // The page's blue square shows.
        let blue = thumb.bgra.chunks_exact(4).filter(|p| p[0] > 150 && p[2] < 90).count();
        assert!(blue > 100, "{blue} blue pixels");
        // A file of no known kind still gets its icon; a missing one gets nothing.
        let other = dir.path().join("notes.xyz123");
        std::fs::write(&other, b"plain").unwrap();
        assert!(thumbnail(&other, 128).is_some());
        assert!(thumbnail(&dir.path().join("gone.pdf"), 128).is_none());
    }
}
