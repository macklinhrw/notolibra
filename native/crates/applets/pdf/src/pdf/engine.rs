//! The rasterizer behind the PDF pane: a narrow trait the platforms
//! implement. macOS uses CoreGraphics' PDF renderer (`engine_mac.rs`), as
//! the editor's PDF embeds do and as PDF Expert does for page content
//! (docs/research/teardowns/pdf-expert/README.md); Windows and Linux can
//! plug in pdfium (BSD-3-Clause/Apache-2.0) behind the same trait.
//!
//! Only drawing lives here. Text, outline, labels and links come from the
//! PDF.js model (`super::model`), so they agree with the Electron app on
//! every platform.

use std::sync::Arc;

/// A page's box as PDF.js's `view` (the crop box within the media box, in
/// PDF user space) and its `/Rotate`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageBox {
    pub view: [f64; 4],
    pub rotate: i32,
}

impl PageBox {
    /// The page's size in PDF points with `extra` rotation applied
    /// (`pagesRotation`), as drawn.
    pub fn size(&self, extra: i32) -> (f64, f64) {
        let (w, h) = (self.view[2] - self.view[0], self.view[3] - self.view[1]);
        if (self.rotate + extra).rem_euclid(180) == 90 { (h, w) } else { (w, h) }
    }
}

/// Why a document didn't open.
#[derive(Clone, Debug, PartialEq)]
pub enum OpenError {
    /// Encrypted with a password (`PasswordException` in PDF.js).
    Password,
    Invalid(String),
}

/// An open document, shared by the render threads (an engine whose pages
/// can't be drawn concurrently serializes inside `render`).
pub trait Document: Send + Sync {
    fn page_count(&self) -> usize;
    fn page_box(&self, index: usize) -> PageBox;
    /// Draws page `index` on white into `pixels`: premultiplied BGRA,
    /// `width` × `height`, rows top first. `transform` maps PDF user space to
    /// the bitmap's pixels, y down (`viewport.transform`, moved to the
    /// bitmap's origin).
    fn render(&self, index: usize, transform: [f64; 6], width: u32, height: u32, pixels: &mut [u8]) -> Result<(), String>;
}

/// Opens `bytes` with the platform's rasterizer.
#[cfg(target_os = "macos")]
pub fn open(bytes: Arc<super::bytes::PdfBytes>) -> Result<Arc<dyn Document>, OpenError> {
    super::engine_mac::CgDocument::open(bytes).map(|document| Arc::new(document) as Arc<dyn Document>)
}

#[cfg(not(target_os = "macos"))]
pub fn open(_bytes: Arc<super::bytes::PdfBytes>) -> Result<Arc<dyn Document>, OpenError> {
    Err(OpenError::Invalid("PDF pages can't be drawn on this platform yet.".into()))
}

/// `PageViewport.transform` for `view` at `scale` (device pixels per PDF
/// point) and `rotate`, y down: `note_model::embeds::pdf_viewport`.
pub fn viewport(view: [f64; 4], rotate: i32, scale: f64) -> ([f64; 6], f64, f64) {
    note_model::embeds::pdf_viewport(view, rotate, scale)
}

/// `t` then a move by `(dx, dy)`.
pub fn translate(t: [f64; 6], dx: f64, dy: f64) -> [f64; 6] {
    [t[0], t[1], t[2], t[3], t[4] + dx, t[5] + dy]
}

/// A point through an affine transform.
pub fn apply(t: &[f64; 6], x: f64, y: f64) -> (f64, f64) {
    (t[0] * x + t[2] * y + t[4], t[1] * x + t[3] * y + t[5])
}

/// The inverse of an affine transform (identity if singular).
pub fn invert(t: &[f64; 6]) -> [f64; 6] {
    let det = t[0] * t[3] - t[1] * t[2];
    if det.abs() < 1e-12 {
        return [1., 0., 0., 1., 0., 0.];
    }
    let (a, b, c, d) = (t[3] / det, -t[1] / det, -t[2] / det, t[0] / det);
    [a, b, c, d, -(a * t[4] + c * t[5]), -(b * t[4] + d * t[5])]
}

/// `Util.transform(m1, m2)`: `m2` applied first, then `m1`.
pub fn multiply(m1: &[f64; 6], m2: &[f64; 6]) -> [f64; 6] {
    [
        m1[0] * m2[0] + m1[2] * m2[1],
        m1[1] * m2[0] + m1[3] * m2[1],
        m1[0] * m2[2] + m1[2] * m2[3],
        m1[1] * m2[2] + m1[3] * m2[3],
        m1[0] * m2[4] + m1[2] * m2[5] + m1[4],
        m1[1] * m2[4] + m1[3] * m2[5] + m1[5],
    ]
}
