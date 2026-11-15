//! Drawing and artboard embed previews for notes (`src/drawings/previews.ts`): a cache hit
//! reads one small PNG; a miss renders on the preview threads
//! (`drawing::preview::Previews`) while the note's frames go on, and the embed
//! shows the picture when it lands. Pictures live in the app's support folder
//! (`drawing-previews/`, the Electron app's layout and key grammar with the
//! native renderer's number), so a verification run's profile keeps its own.
//!
//! Notes reach these through `app_core::drawing_previews` ([`register`], at
//! startup), so the editor doesn't depend on the `drawing` crate; boards
//! render through the Artboard applet's renderer ([`set_other`]).

use canvas_core::raster::Pixmap;
use drawing::preview::{Previews, Slot};
use drawing::preview_cache::PreviewCache;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// Renders a note that isn't a drawing (a board, `applet_artboard`'s
/// `preview::render`): `None` when it isn't its kind.
pub type Other = fn(&Path, &str, u32) -> Option<Result<Pixmap, String>>;

static OTHER: OnceLock<Other> = OnceLock::new();

/// The Artboard applet's board renderer (its `init`).
pub fn set_other(render: Other) {
    let _ = OTHER.set(render);
}

/// The app's preview renderer and cache.
pub fn service() -> &'static Previews {
    static SERVICE: OnceLock<Previews> = OnceLock::new();
    SERVICE.get_or_init(|| {
        let dir = crate::vaults::support_dir()
            .map(|dir| dir.join("drawing-previews"))
            .unwrap_or_else(|| std::env::temp_dir().join("notolibra-drawing-previews"));
        // Artboards embed through the same previews (`preview.worker.ts`).
        Previews::new(PreviewCache::new(dir), |drawing, src| load_image(&vault_of(drawing, src)?, src))
            .with_other(|path, content, tier| OTHER.get().and_then(|render| render(path, content, tier)))
    })
}

/// The previews as notes ask for them (`app_core::drawing_previews`).
struct Embeds;

impl app_core::drawing_previews::EmbedPreviews for Embeds {
    fn revision(&self, content: &str) -> String {
        drawing::preview::revision(content)
    }

    fn file(&self, revision: &str, tier: u32, frame: Option<&str>) -> Option<PathBuf> {
        service().cache().file(&drawing::preview_cache::key(revision, drawing::preview_cache::RENDERER, tier, frame))
    }

    fn request(&self, path: PathBuf, tier: u32, frame: Option<String>, done: Box<dyn FnOnce(Result<PathBuf, String>) + Send>) {
        service().request(Slot { path, tier, frame }, done);
    }
}

/// Gives notes these previews (the applet's `init`).
pub fn register() {
    app_core::drawing_previews::register(&Embeds);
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

pub use app_core::drawing_previews::{electron_cache_allowed, render};
