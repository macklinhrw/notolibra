//! Copy image and Save image… on a picture shown large (T3 Code
//! `b0aa468aa`, `ExpandedImageDialog.tsx`): the lightbox's buttons (and
//! ⌘C, ⌘S in it) for pictures sent, waiting in the composer, or in a
//! reply. Copy goes through the app's clipboard; Save asks where with
//! the save panel, in Downloads by default.

use super::*;

/// A picture's bytes: its file, or the image held in memory.
pub fn picture_bytes(item: &::ui::LightboxItem) -> Option<(Vec<u8>, ImageFormat)> {
    let bytes = match &item.source {
        ImageSource::Resource(Resource::Path(path)) => std::fs::read(path).ok()?,
        ImageSource::Image(image) => image.bytes().to_vec(),
        _ => return None,
    };
    let (_, _, format) = super::context::image_type(&bytes)?;
    Some((bytes, format))
}

/// Copy image: the picture on the clipboard.
pub fn copy_picture(item: &::ui::LightboxItem, cx: &mut App) -> bool {
    let Some((bytes, format)) = picture_bytes(item) else { return false };
    crate::app_clipboard::write(ClipboardItem::new_image(&Image::from_bytes(format, bytes)), cx);
    true
}

/// Writes the picture to `path`.
pub fn save_picture_to(item: &::ui::LightboxItem, path: &std::path::Path) -> Result<(), String> {
    let (bytes, _) = picture_bytes(item).ok_or("The picture couldn’t be read.")?;
    std::fs::write(path, bytes).map_err(|e| format!("The picture couldn’t be saved: {e}"))
}

/// The lightbox's actions for the chat's pictures.
pub fn picture_actions() -> ::ui::LightboxActions {
    ::ui::LightboxActions {
        copy: Some(Rc::new(|item, _, cx| {
            copy_picture(item, cx);
        })),
        save: Some(Rc::new(|item, _, cx| {
            let downloads = dirs_downloads();
            let name = item.name.to_string();
            let paths = cx.prompt_for_new_path(&downloads, Some(&name));
            let item = item.clone();
            cx.spawn(async move |_| {
                if let Ok(Ok(Some(path))) = paths.await
                    && let Err(error) = save_picture_to(&item, &path)
                {
                    log::warn!("chat: {error}");
                }
            })
            .detach();
        })),
    }
}

fn dirs_downloads() -> PathBuf {
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads")).unwrap_or_else(std::env::temp_dir)
}
