//! The clipboard as the Artboard and Library use it, behind a seam: hidden
//! verification runs set an in-process clipboard ([`use_test_clipboard`]),
//! so they never read or write the system's (native/README.md, Background
//! verification), and see what would have been copied.

use gpui_kit::*;
use std::sync::Mutex;

/// What was copied in a test run, and what a test run's paste reads.
static TEST: Mutex<Option<TestClipboard>> = Mutex::new(None);

#[derive(Default)]
struct TestClipboard {
    item: Option<ClipboardItem>,
    copied: Vec<ClipboardItem>,
}

/// Switches this process to an in-process clipboard (test runs only).
pub fn use_test_clipboard() {
    let mut test = TEST.lock().unwrap();
    if test.is_none() {
        *test = Some(TestClipboard::default());
    }
}

/// Whether the in-process clipboard is in use.
pub fn is_test() -> bool {
    TEST.lock().unwrap().is_some()
}

/// What a test's next paste reads.
pub fn set_test_item(item: ClipboardItem) {
    if let Some(test) = TEST.lock().unwrap().as_mut() {
        test.item = Some(item);
    }
}

/// Everything copied in this test run, oldest first.
pub fn test_copied() -> Vec<ClipboardItem> {
    TEST.lock().unwrap().as_ref().map(|t| t.copied.clone()).unwrap_or_default()
}

pub fn write(item: ClipboardItem, cx: &mut App) {
    if let Some(test) = TEST.lock().unwrap().as_mut() {
        test.item = Some(item.clone());
        test.copied.push(item);
        return;
    }
    cx.write_to_clipboard(item);
}

pub fn write_text(text: String, cx: &mut App) {
    write(ClipboardItem::new_string(text), cx);
}

pub fn read(cx: &mut App) -> Option<ClipboardItem> {
    if let Some(test) = TEST.lock().unwrap().as_ref() {
        return test.item.clone();
    }
    cx.read_from_clipboard()
}

/// The clipboard's text, without taking `&mut App` (Vim mode's puts).
pub fn read_text(cx: &App) -> Option<String> {
    if let Some(test) = TEST.lock().unwrap().as_ref() {
        return test.item.as_ref().and_then(|item| item.text());
    }
    cx.read_from_clipboard().and_then(|item| item.text())
}

/// A pasted item's parts: images (encoded bytes with a file name), files,
/// and text.
#[derive(Default, Debug)]
pub struct Pasted {
    pub images: Vec<(String, Vec<u8>)>,
    pub files: Vec<std::path::PathBuf>,
    pub text: String,
}

pub fn pasted(item: &ClipboardItem) -> Pasted {
    let mut pasted = Pasted::default();
    for entry in item.entries() {
        match entry {
            ClipboardEntry::String(text) => pasted.text.push_str(text.text()),
            ClipboardEntry::Image(image) => {
                let extension = match image.format {
                    ImageFormat::Png => "png",
                    ImageFormat::Jpeg => "jpg",
                    ImageFormat::Gif => "gif",
                    ImageFormat::Webp => "webp",
                    ImageFormat::Bmp => "bmp",
                    ImageFormat::Tiff => "tiff",
                    _ => "png",
                };
                pasted.images.push((format!("Pasted image.{extension}"), image.bytes.clone()));
            }
            ClipboardEntry::ExternalPaths(paths) => pasted.files.extend(paths.paths().iter().cloned()),
        }
    }
    pasted
}
