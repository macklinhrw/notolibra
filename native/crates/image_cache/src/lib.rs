//! Image infrastructure shared by every pane that shows pictures: the
//! Artboard and Library applets first, and the Drawing applet's images, PDF
//! pages and EPUB illustrations as they move onto it. No gpui: payloads are
//! made by the host on the decoding thread (gpui's `RenderImage` in the app),
//! so the cache never copies pixels on the UI thread.
//!
//! - [`decode`]: a file or bytes to straight-alpha BGRA pixels (gpui's
//!   texture format) at the size the view needs. On macOS through ImageIO,
//!   which decodes JPEGs at a fraction of their size (DCT scaling), applies
//!   EXIF orientation and converts to sRGB; elsewhere through `image`.
//! - [`mips`]: PureRef's mip levels (`src/artboard/images.ts`): level k shows
//!   the image at 0.4ᵏ, stored 1.5× larger.
//! - [`tiles`]: levels larger than a texture page are cut into 1024-texel
//!   tiles with a texel of gutter, so only visible tiles reach the GPU and
//!   bilinear sampling never shows a seam.
//! - [`cache`]: [`MipCache`], decoded levels by file under a byte budget,
//!   decoded by background threads newest request first; levels no longer
//!   wanted when their turn comes are dropped, and the least recently drawn
//!   are evicted first (never an image's smallest level, so nothing blanks).
//! - [`thumbs`]: thumbnails on disk by path, size and modification time in
//!   four tiers, under a byte cap (`electron/library-files.ts`).
//! - [`system`]: the system's previews of other files (QuickLook on macOS),
//!   for the thumbnails of PDFs, video, audio, fonts and documents.
//! - [`pool`]: the decoding threads, last in, first out, with stale-job
//!   dropping.

pub mod bitmap;
pub mod cache;
pub mod decode;
pub mod mips;
pub mod pool;
pub mod system;
pub mod thumbs;
pub mod tiles;

pub use bitmap::Bitmap;
pub use cache::{Lookup, MipCache, MipLevel, Payload, Status};
pub use decode::{DecodeError, Info, Size};
pub use tiles::Tile;
