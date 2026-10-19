//! Drawing and artboard embed previews for notes (`src/drawings/previews.ts`): a cache hit
//! reads one small PNG; a miss renders on the preview threads
//! (`drawing::preview::Previews`) while the note's frames go on, and the embed
//! shows the picture when it lands. Pictures live in the app's support folder
//! (`drawing-previews/`, the Electron app's layout and key grammar with the
//! native renderer's number), so a verification run's profile keeps its own.

use drawing::preview::{Previews, Slot};
use drawing::preview_cache::PreviewCache;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// The app's preview renderer and cache.
pub fn service() -> &'static Previews {
    static SERVICE: OnceLock<Previews> = OnceLock::new();
    SERVICE.get_or_init(|| {
        let dir = crate::vaults::support_dir().map(|dir| dir.join("drawing-previews")).unwrap_or_else(|| std::env::temp_dir().join("notolibra-drawing-previews"));
        // Artboards embed through the same previews (`preview.worker.ts`).
        Previews::new(PreviewCache::new(dir), |drawing, src| load_image(&vault_of(drawing, src)?, src)).with_other(crate::artboard::preview::render)
    })
}

/// The vault holding `drawing` for an attachment path `src`: attachments are vault paths, so
/// the vault is the ancestor where `src` exists.
fn vault_of(drawing: &Path, src: &str) -> Option<PathBuf> {
    drawing.ancestors().skip(1).find(|dir| dir.join(src).is_file()).map(Path::to_owned)
}

/// An image attachment decoded for the renderers (PNG, JPEG, GIF, WebP), at most 25 MB.
pub fn load_image(vault: &Path, src: &str) -> Option<Arc<canvas_core::raster::Pixmap>> {
    if src.split('/').any(|part| part.is_empty() || part.starts_with('.')) {
        return None;
    }
    let file = vault.join(src);
    if std::fs::metadata(&file).ok()?.len() > 25 * 1024 * 1024 {
        return None;
    }
    let image = image::load_from_memory(&std::fs::read(file).ok()?).ok()?.to_rgba8();
    let (w, h) = (u16::try_from(image.width()).ok()?, u16::try_from(image.height()).ok()?);
    canvas_core::raster::pixmap_from_rgba(image.into_raw(), w, h).map(Arc::new)
}

/// Renders (or finds) the preview of the drawing at `path` for `tier` and `frame`; resolves
/// with the stored PNG's path. Runs off the UI thread; awaiting it blocks nothing.
pub async fn render(path: PathBuf, tier: u32, frame: Option<String>) -> Result<PathBuf, String> {
    let (send, receive) = futures::channel::oneshot::channel();
    service().request(Slot { path, tier, frame }, Box::new(move |result| {
        let _ = send.send(result);
    }));
    receive.await.unwrap_or_else(|_| Err("The preview renderer stopped.".into()))
}

/// Whether embeds may show the Electron app's cached pictures: in verification runs only from
/// a folder they name (`NOTOLIBRA_DRAWING_PREVIEWS`), never the real app data.
pub fn electron_cache_allowed() -> bool {
    std::env::var_os("NOTOLIBRA_DRAWING_PREVIEWS").is_some() || (std::env::var_os("NOTOLIBRA_CAPTURE").is_none() && std::env::var_os("NOTOLIBRA_BACKGROUND").is_none())
}
