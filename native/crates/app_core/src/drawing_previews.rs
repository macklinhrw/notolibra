//! Drawing and artboard embed previews for notes (`src/drawings/previews.ts`),
//! as the note editor asks for them: a drawing's revision, the stored
//! picture of a revision at a size tier, and a render on the preview
//! threads. The Drawing applet renders them (`applet_drawing`'s
//! `drawing::previews`, which [`register`]s at startup), so `app_core` and
//! the editor don't depend on the `drawing` and `artboard` crates.

use std::path::PathBuf;
use std::sync::OnceLock;

/// What notes ask of the preview renderer.
pub trait EmbedPreviews: Send + Sync + 'static {
    /// The drawing's revision (`drawing::preview::revision`), which keys its pictures.
    fn revision(&self, content: &str) -> String;
    /// Where the picture of `revision` at `tier` (of one `frame`) is kept.
    fn file(&self, revision: &str, tier: u32, frame: Option<&str>) -> Option<PathBuf>;
    /// Renders (or finds) the picture of the drawing at `path`; `done` gets
    /// the stored PNG's path, from the preview threads.
    fn request(&self, path: PathBuf, tier: u32, frame: Option<String>, done: Box<dyn FnOnce(Result<PathBuf, String>) + Send>);
}

static PREVIEWS: OnceLock<&'static dyn EmbedPreviews> = OnceLock::new();

/// The Drawing applet's renderer (its `init`).
pub fn register(previews: &'static dyn EmbedPreviews) {
    let _ = PREVIEWS.set(previews);
}

/// The renderer, once the Drawing applet registered it.
pub fn get() -> Option<&'static dyn EmbedPreviews> {
    PREVIEWS.get().copied()
}

/// Renders (or finds) the preview of the drawing at `path` for `tier` and `frame`; resolves
/// with the stored PNG's path. Runs off the UI thread; awaiting it blocks nothing.
pub async fn render(path: PathBuf, tier: u32, frame: Option<String>) -> Result<PathBuf, String> {
    let Some(previews) = get() else { return Err("No preview renderer: the Drawing applet isn't running.".into()) };
    let (send, receive) = futures::channel::oneshot::channel();
    previews.request(
        path,
        tier,
        frame,
        Box::new(move |result| {
            let _ = send.send(result);
        }),
    );
    receive.await.unwrap_or_else(|_| Err("The preview renderer stopped.".into()))
}

/// Whether embeds may show the Electron app's cached pictures: in verification runs only from
/// a folder they name (`NOTOLIBRA_DRAWING_PREVIEWS`), never the real app data.
pub fn electron_cache_allowed() -> bool {
    std::env::var_os("NOTOLIBRA_DRAWING_PREVIEWS").is_some()
        || (std::env::var_os("NOTOLIBRA_CAPTURE").is_none() && std::env::var_os("NOTOLIBRA_BACKGROUND").is_none())
}
