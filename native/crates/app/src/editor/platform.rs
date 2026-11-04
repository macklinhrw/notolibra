//! The platform media services embeds need beyond gpui's decoders: PDF
//! pages (the Electron editor renders them with pdf.js, `src/pdf/embed.ts`),
//! AVIF images, and audio and video (`<audio>` and `<video>` players).
//!
//! macOS uses its system frameworks, so nothing is shipped or licensed:
//! CoreGraphics for PDF pages, ImageIO for AVIF, AVFoundation for playback
//! and poster frames (`platform_mac.rs`). Windows and Linux report these as
//! unavailable until their back ends land behind the same functions
//! (docs/native-editor.md, "Embeds").

/// A decoded picture: straight-alpha BGRA rows, as gpui's `RenderImage`
/// frames hold them.
pub struct Bitmap {
    pub bgra: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl Bitmap {
    /// A one-frame gpui image.
    pub fn into_image(self) -> Option<std::sync::Arc<gpui_kit::gpui::RenderImage>> {
        let buffer = image::RgbaImage::from_raw(self.width, self.height, self.bgra)?;
        Some(std::sync::Arc::new(gpui_kit::gpui::RenderImage::new(vec![image::Frame::new(buffer)])))
    }
}

/// What a media file is, read without playing it: its length and, for
/// video, the first frame (`preload="metadata"`'s poster).
pub struct MediaProbe {
    pub duration: f64,
    pub poster: Option<Bitmap>,
}

#[cfg(target_os = "macos")]
#[path = "platform_mac.rs"]
mod mac;

#[cfg(target_os = "macos")]
pub use mac::{Player, VideoFrame};

/// Renders a PDF page region: `crop` receives the page's view box and
/// rotation and returns the region to draw (`embeds::pdf_crop`). The page
/// is drawn on white, as pdf.js draws it.
#[cfg(target_os = "macos")]
pub fn render_pdf(
    bytes: &[u8],
    page: u32,
    crop: impl FnOnce([f64; 4], i32) -> Result<note_model::embeds::PdfCrop, String>,
) -> Result<Bitmap, String> {
    mac::render_pdf(bytes, page, crop)
}

/// Decodes images gpui's decoders don't read (AVIF).
#[cfg(target_os = "macos")]
pub fn decode_image(bytes: &[u8]) -> Option<Bitmap> {
    mac::decode_image(bytes)
}

/// Reads a media file's length and poster frame. `url` is a `file://` or
/// http(s) address.
#[cfg(target_os = "macos")]
pub fn probe_media(url: &str, video: bool) -> Result<MediaProbe, String> {
    mac::probe_media(url, video)
}

#[cfg(not(target_os = "macos"))]
pub fn render_pdf(
    _bytes: &[u8],
    _page: u32,
    _crop: impl FnOnce([f64; 4], i32) -> Result<note_model::embeds::PdfCrop, String>,
) -> Result<Bitmap, String> {
    Err("PDF previews are not available on this platform yet.".into())
}

#[cfg(not(target_os = "macos"))]
pub fn decode_image(_bytes: &[u8]) -> Option<Bitmap> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn probe_media(_url: &str, _video: bool) -> Result<MediaProbe, String> {
    Err("Audio and video playback is not available on this platform yet.".into())
}

/// No player on other platforms yet: embeds show their box and controls,
/// and playing does nothing.
#[cfg(not(target_os = "macos"))]
pub struct Player;

#[cfg(not(target_os = "macos"))]
pub enum VideoFrame {}

#[cfg(not(target_os = "macos"))]
impl Player {
    pub fn new(_url: &str, _video: bool) -> Option<Player> {
        None
    }
    pub fn play(&self) {}
    pub fn pause(&self) {}
    pub fn playing(&self) -> bool {
        false
    }
    pub fn time(&self) -> f64 {
        0.
    }
    pub fn seek(&self, _seconds: f64) {}
    pub fn set_muted(&self, _muted: bool) {}
    pub fn muted(&self) -> bool {
        false
    }
    pub fn set_output(&self, _output: crate::audio::Output) {}
    pub fn frame(&self) -> Option<VideoFrame> {
        None
    }
}

/// Paints a video frame (macOS: a `CVPixelBuffer` composited by gpui).
#[cfg(target_os = "macos")]
pub fn paint_frame(window: &mut gpui_kit::gpui::Window, bounds: gpui_kit::gpui::Bounds<gpui_kit::gpui::Pixels>, frame: VideoFrame) {
    window.paint_surface(bounds, frame.0);
}

#[cfg(not(target_os = "macos"))]
pub fn paint_frame(_window: &mut gpui_kit::gpui::Window, _bounds: gpui_kit::gpui::Bounds<gpui_kit::gpui::Pixels>, frame: VideoFrame) {
    match frame {}
}
