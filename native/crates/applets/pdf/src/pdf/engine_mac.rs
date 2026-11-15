//! CoreGraphics' PDF renderer (`CGPDFDocument`, `CGContextDrawPDFPage`):
//! the macOS back end of `super::engine`. Plain C calls, no new crates.
//! The document reads the pane's bytes in place (`CGDataProviderCreateWithData`
//! over its `Arc`), and the render threads share it.

use super::engine::{Document, OpenError, PageBox};
use std::ffi::c_void;
use std::sync::Arc;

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

type ReleaseData = unsafe extern "C" fn(info: *mut c_void, data: *const c_void, size: usize);

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: CFRef);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGColorSpaceSRGB: CFRef;
    fn CGColorSpaceCreateWithName(name: CFRef) -> CFRef;
    fn CGDataProviderCreateWithData(info: *mut c_void, data: *const c_void, size: usize, release: Option<ReleaseData>) -> CFRef;
    fn CGPDFDocumentCreateWithProvider(provider: CFRef) -> CFRef;
    fn CGPDFDocumentIsEncrypted(document: CFRef) -> bool;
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
}

/// `kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little`: BGRA.
const BGRA: u32 = 2 | (2 << 12);
/// `kCGPDFCropBox`.
const CROP_BOX: i32 = 1;

struct Owned(CFRef);

// SAFETY: a CGPDFDocument is immutable once created, and CoreGraphics draws
// its pages from several threads at once (measured: four threads on one
// document draw 2.5 times as many pages per second as one, without errors;
// native/README.md, "PDF pane").
unsafe impl Send for Owned {}
unsafe impl Sync for Owned {}

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: a +1 reference from a Create call.
            unsafe { CFRelease(self.0) };
        }
    }
}

/// Drops the `Arc` the provider was given.
unsafe extern "C" fn release(info: *mut c_void, _data: *const c_void, _size: usize) {
    // SAFETY: `info` is the `Box<Arc<super::bytes::PdfBytes>>` leaked in `open`.
    drop(unsafe { Box::from_raw(info.cast::<Arc<super::bytes::PdfBytes>>()) });
}

pub struct CgDocument {
    document: Owned,
    pages: usize,
}

impl CgDocument {
    pub fn open(bytes: Arc<super::bytes::PdfBytes>) -> Result<CgDocument, OpenError> {
        let (data, size) = (bytes.as_ptr(), bytes.len());
        let info = Box::into_raw(Box::new(bytes));
        // SAFETY: the provider reads `size` bytes at `data`, kept alive by
        // `info` until `release`; objects are checked and released by `Owned`.
        unsafe {
            let provider = Owned(CGDataProviderCreateWithData(info.cast(), data.cast(), size, Some(release)));
            if provider.0.is_null() {
                drop(Box::from_raw(info));
                return Err(OpenError::Invalid("Invalid PDF structure.".into()));
            }
            let document = Owned(CGPDFDocumentCreateWithProvider(provider.0));
            if document.0.is_null() {
                return Err(OpenError::Invalid("Invalid PDF structure.".into()));
            }
            if CGPDFDocumentIsEncrypted(document.0) && !CGPDFDocumentIsUnlocked(document.0) {
                return Err(OpenError::Password);
            }
            let pages = CGPDFDocumentGetNumberOfPages(document.0);
            if pages == 0 {
                return Err(OpenError::Invalid("Invalid PDF structure.".into()));
            }
            Ok(CgDocument { document, pages })
        }
    }

    fn page(&self, index: usize) -> Option<CFRef> {
        if index >= self.pages {
            return None;
        }
        // SAFETY: a live document; pages are 1-based and owned by it.
        let page = unsafe { CGPDFDocumentGetPage(self.document.0, index + 1) };
        (!page.is_null()).then_some(page)
    }
}

impl Document for CgDocument {
    fn page_count(&self) -> usize {
        self.pages
    }

    fn page_box(&self, index: usize) -> PageBox {
        let Some(page) = self.page(index) else { return PageBox { view: [0., 0., 612., 792.], rotate: 0 } };
        // SAFETY: a live page.
        let (r, rotate) = unsafe { (CGPDFPageGetBoxRect(page, CROP_BOX), CGPDFPageGetRotationAngle(page)) };
        PageBox { view: [r.x, r.y, r.x + r.width, r.y + r.height], rotate: rotate.rem_euclid(360) }
    }

    fn render(&self, index: usize, t: [f64; 6], width: u32, height: u32, pixels: &mut [u8]) -> Result<(), String> {
        let page = self.page(index).ok_or("PDF page not found.")?;
        let (w, h) = (width as usize, height as usize);
        if w == 0 || h == 0 || pixels.len() < w * h * 4 {
            return Err("Cannot render PDF page.".into());
        }
        // SAFETY: `pixels` holds `w * h * 4` bytes and outlives the context;
        // every object is released by `Owned`.
        unsafe {
            let space = Owned(CGColorSpaceCreateWithName(kCGColorSpaceSRGB));
            let context = Owned(CGBitmapContextCreate(pixels.as_mut_ptr().cast(), w, h, 8, w * 4, space.0, BGRA));
            if context.0.is_null() {
                return Err("Cannot render PDF page.".into());
            }
            let ctx = context.0;
            CGContextSetRGBFillColor(ctx, 1., 1., 1., 1.);
            CGContextFillRect(ctx, CGRect { x: 0., y: 0., width: w as f64, height: h as f64 });
            // The bitmap's rows top first, as canvas pixels.
            CGContextTranslateCTM(ctx, 0., h as f64);
            CGContextScaleCTM(ctx, 1., -1.);
            CGContextConcatCTM(ctx, CGAffineTransform { a: t[0], b: t[1], c: t[2], d: t[3], tx: t[4], ty: t[5] });
            let r = CGPDFPageGetBoxRect(page, CROP_BOX);
            CGContextClipToRect(ctx, r);
            CGContextDrawPDFPage(ctx, page);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::engine::{self, Document as _};
    use std::sync::Arc;

    fn footprint_mb() -> f64 {
        // SAFETY: `proc_pid_rusage` fills a `rusage_info_v2` for this process.
        unsafe {
            let mut info: libc::rusage_info_v2 = std::mem::zeroed();
            libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V2, (&mut info as *mut libc::rusage_info_v2).cast());
            info.ri_phys_footprint as f64 / 1024. / 1024.
        }
    }

    /// What CoreGraphics keeps for a document: `NOTOLIBRA_PDFJS_PDF=<pdf>
    /// cargo test -p notolibra-native cg_memory -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn cg_memory() {
        let path = std::env::var("NOTOLIBRA_PDFJS_PDF").expect("NOTOLIBRA_PDFJS_PDF");
        let base = footprint_mb();
        let bytes = Arc::new(super::super::bytes::PdfBytes::load(std::path::Path::new(&path)).unwrap());
        // The pane's way: every box measured on a document of its own,
        // dropped after.
        let measure = engine::open(bytes.clone()).unwrap();
        let boxes: Vec<_> = (0..measure.page_count()).map(|i| measure.page_box(i)).collect();
        let measuring = footprint_mb();
        drop(measure);
        let measured = footprint_mb();
        let document = engine::open(bytes).unwrap();
        let opened = footprint_mb();
        let _: Vec<_> = (0..document.page_count()).map(|i| document.page_box(i)).collect();
        let boxed = footprint_mb();
        let mut pixels = vec![0u8; 280 * 400 * 4];
        let mut report = Vec::new();
        for (index, b) in boxes.iter().enumerate().take(400) {
            let scale = 280. / b.size(0).0;
            let (t, _, _) = engine::viewport(b.view, b.rotate, scale);
            let _ = document.render(index, t, 280, 400, &mut pixels);
            if [24, 99, 399].contains(&index) {
                report.push(format!("{} previews {:.0}", index + 1, footprint_mb() - base));
            }
        }
        drop(document);
        println!(
            "cg: boxes on their own document +{:.0} MB, after dropping it +{:.0}; a document opened +{:.0}, every box +{:.0}, {}, dropped +{:.0}",
            measuring - base,
            measured - base,
            opened - base,
            boxed - base,
            report.join(", "),
            footprint_mb() - base
        );
    }
}
