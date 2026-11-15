//! Where a pasted picture was marked: the browser's mark tool (the browser
//! applet's `annotate`) remembers the last area it copied, and a note's
//! paste (the editor's `paste_image`) asks whether the picture it got is
//! that one, to link it to its page.

use std::sync::Mutex;

/// The page the last copied mark came from: the picture's hash, its size,
/// the page's address and title.
pub struct MarkSource {
    pub hash: u64,
    pub size: (u32, u32),
    /// Its width on screen, in points (the picture is at the display's pixels).
    pub width: u32,
    pub url: String,
    pub title: String,
}

/// Where a pasted picture was marked: the page and its width on screen.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkOrigin {
    pub url: String,
    pub title: String,
    pub width: u32,
}

static LAST_COPIED: Mutex<Option<MarkSource>> = Mutex::new(None);

/// Remembers the area just copied.
pub fn remember(source: MarkSource) {
    *LAST_COPIED.lock().unwrap() = Some(source);
}

pub fn hash_of(bytes: &[u8]) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

/// A PNG's width and height, from its header.
pub fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if !bytes.starts_with(b"\x89PNG") || bytes.len() < 24 {
        return None;
    }
    Some((u32::from_be_bytes(bytes[16..20].try_into().ok()?), u32::from_be_bytes(bytes[20..24].try_into().ok()?)))
}

/// The page an image pasted from the clipboard was marked on, when it is
/// the last area copied: the same bytes, or a PNG of the same size (the
/// clipboard may hand the picture back re-encoded).
pub fn mark_source(bytes: &[u8]) -> Option<MarkOrigin> {
    let last = LAST_COPIED.lock().unwrap();
    let source = last.as_ref()?;
    (hash_of(bytes) == source.hash || png_size(bytes) == Some(source.size)).then(|| MarkOrigin {
        url: source.url.clone(),
        title: source.title.clone(),
        width: source.width,
    })
}
