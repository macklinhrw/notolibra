//! The drawing's clipboard: the system pasteboard, except in verification
//! runs (`NOTOLIBRA_CAPTURE`, `NOTOLIBRA_BACKGROUND`), which never touch it and
//! use an in-process clipboard instead, readable by the checks.

use gpui_kit::{App, ClipboardEntry, ClipboardItem, Image, ImageFormat};
use std::sync::Mutex;

pub enum Content {
    Text(String),
    Image { bytes: Vec<u8>, name: String },
}

/// The in-process clipboard of a verification run: its text, or a PNG.
pub static TEST: Mutex<Option<(Option<String>, Option<Vec<u8>>)>> = Mutex::new(None);

fn hidden() -> bool {
    std::env::var_os("NOTOLIBRA_CAPTURE").is_some() || std::env::var_os("NOTOLIBRA_BACKGROUND").is_some()
}

pub fn write(text: &str, cx: &mut App) {
    if hidden() {
        *TEST.lock().expect("clipboard") = Some((Some(text.to_owned()), None));
    } else {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
    }
}

/// Puts a PNG on the clipboard (Copy as PNG).
pub fn write_png(bytes: Vec<u8>, cx: &mut App) {
    if hidden() {
        *TEST.lock().expect("clipboard") = Some((None, Some(bytes)));
    } else {
        cx.write_to_clipboard(ClipboardItem { entries: vec![ClipboardEntry::Image(Image::from_bytes(ImageFormat::Png, bytes))] });
    }
}

pub fn read(cx: &mut App) -> Option<Content> {
    if hidden() {
        return match TEST.lock().expect("clipboard").clone()? {
            (Some(text), _) => Some(Content::Text(text)),
            (None, Some(bytes)) => Some(Content::Image { bytes, name: "Pasted image.png".into() }),
            _ => None,
        };
    }
    let item = cx.read_from_clipboard()?;
    for entry in item.entries() {
        if let ClipboardEntry::Image(image) = entry {
            return Some(Content::Image { bytes: image.bytes().to_vec(), name: "Pasted image.png".into() });
        }
    }
    item.text().map(Content::Text)
}
