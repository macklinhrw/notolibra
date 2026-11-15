//! Derived, disposable embed previews: PNGs named by the drawing's content
//! revision, the renderer version and the size tier, so a hit never needs the
//! vault and an edit simply produces a new name. A port of the Electron app's
//! `DrawingPreviewCache` (`electron/drawing-previews.ts`) with the same file
//! layout (`<key[..2]>/<key>.png`), key grammar, size limits and pruning.
//!
//! The native app keeps its own directory and renderer number
//! ([`RENDERER`]): its pictures come from a different rasterizer, so they
//! never mix with the Electron app's. It may still read the Electron app's
//! directory for that app's renderer (`note_model::embeds`), since a picture
//! of the same revision shows the same drawing.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

/// The native renderer's number in preview keys (`-d<renderer>-`). The Electron app's are 1–99.
pub const RENDERER: u32 = 101;
/// Embed tiers in device pixels, as the Electron app's.
pub const TIERS: [u32; 3] = [480, 960, 1920];
/// Preview margin in page units around a whole drawing (frames crop to their edges).
pub const PADDING: f64 = 16.0;
/// A preview's pixel budget.
pub const MAX_PIXELS: f64 = 4_000_000.0;
const MAX_BYTES: usize = 24 * 1024 * 1024;
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

/// `^([a-f0-9]{64})-d\d{1,3}-\d{2,5}(?:-f[a-z0-9]{1,16})?$`
pub fn valid_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    if bytes.len() < 64 + 6 || !bytes[..64].iter().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b)) {
        return false;
    }
    let mut parts = key[64..].split('-').skip(1);
    let digits = |s: &str, min: usize, max: usize| (min..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    let Some(renderer) = parts.next().and_then(|p| p.strip_prefix('d')) else { return false };
    let Some(tier) = parts.next() else { return false };
    if !key[64..].starts_with('-') || !digits(renderer, 1, 3) || !digits(tier, 2, 5) {
        return false;
    }
    match (parts.next(), parts.next()) {
        (None, _) => true,
        (Some(frame), None) => frame
            .strip_prefix('f')
            .is_some_and(|f| (1..=16).contains(&f.len()) && f.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())),
        _ => false,
    }
}

/// The key of a revision's preview at `tier`, optionally of one frame: `previewKey`.
pub fn key(revision: &str, renderer: u32, tier: u32, frame: Option<&str>) -> String {
    match frame {
        Some(frame) => format!("{revision}-d{renderer}-{tier}-f{}", frame_hash(frame)),
        None => format!("{revision}-d{renderer}-{tier}"),
    }
}

/// `frameHash`: FNV-1a over UTF-16 units, in base 36.
pub fn frame_hash(frame: &str) -> String {
    let mut hash: u32 = 2_166_136_261;
    for unit in frame.encode_utf16() {
        hash = (hash ^ unit as u32).wrapping_mul(16_777_619);
    }
    let mut digits = Vec::new();
    let mut value = hash;
    loop {
        digits.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(value % 36) as usize]);
        value /= 36;
        if value == 0 {
            break;
        }
    }
    digits.reverse();
    String::from_utf8(digits).expect("ascii")
}

/// The smallest tier at least `css_width × min(2, scale)` device pixels wide, else the largest.
pub fn tier(css_width: f64, scale: f64) -> u32 {
    // `window.devicePixelRatio || 1`, at most 2.
    let need = css_width * if scale > 0.0 { scale.min(2.0) } else { 1.0 };
    TIERS.into_iter().find(|tier| *tier as f64 >= need).unwrap_or(TIERS[2])
}

pub struct PreviewCache {
    dir: PathBuf,
    limit: u64,
    total: Mutex<Option<u64>>,
}

impl PreviewCache {
    /// A cache in `dir`, bounded at 384 MB as the Electron app's.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self::with_limit(dir, 384 * 1024 * 1024)
    }
    pub fn with_limit(dir: impl Into<PathBuf>, limit: u64) -> Self {
        Self { dir: dir.into(), limit, total: Mutex::new(None) }
    }
    pub fn dir(&self) -> &Path {
        &self.dir
    }
    /// Where a key's picture lives; `None` for an invalid key.
    pub fn file(&self, key: &str) -> Option<PathBuf> {
        valid_key(key).then(|| self.dir.join(&key[..2]).join(format!("{key}.png")))
    }
    pub fn read(&self, key: &str) -> Option<Vec<u8>> {
        std::fs::read(self.file(key)?).ok()
    }
    /// Stores a PNG under `key` (written beside it, then renamed into place), then keeps the cache under its limit.
    pub fn store(&self, key: &str, png: &[u8]) -> Result<PathBuf, String> {
        let file = self.file(key).ok_or("Invalid drawing preview key.")?;
        if png.len() < PNG.len() || png.len() > MAX_BYTES || &png[..PNG.len()] != PNG {
            return Err("Drawing previews must be PNG images under 24 MB.".into());
        }
        let folder = file.parent().expect("folder");
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        let temporary = folder.join(format!("{key}.png.{}.{}.tmp", std::process::id(), unique()));
        let written = std::fs::write(&temporary, png).and_then(|_| std::fs::rename(&temporary, &file));
        let _ = std::fs::remove_file(&temporary);
        written.map_err(|e| e.to_string())?;
        let over = {
            let mut total = self.total.lock().expect("total");
            if let Some(total) = total.as_mut() {
                *total += png.len() as u64;
            }
            total.is_none_or(|total| total > self.limit)
        };
        if over {
            self.prune();
        }
        Ok(file)
    }
    /// Discards the oldest pictures until the cache is at 80% of its limit, once it is over.
    pub fn prune(&self) {
        let mut entries: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
        for folder in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            for entry in std::fs::read_dir(folder.path()).into_iter().flatten().flatten() {
                if let Ok(meta) = entry.metadata()
                    && meta.is_file()
                {
                    entries.push((entry.path(), meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
                }
            }
        }
        let mut total: u64 = entries.iter().map(|e| e.1).sum();
        if total > self.limit {
            entries.sort_by_key(|e| e.2);
            for (path, size, _) in entries {
                if total <= self.limit * 4 / 5 {
                    break;
                }
                if std::fs::remove_file(&path).is_ok() {
                    total -= size;
                }
            }
        }
        *self.total.lock().expect("total") = Some(total);
    }
}

fn unique() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REV: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn keys_match_the_electron_grammar() {
        assert!(valid_key(&key(REV, 9, 960, None)));
        assert!(valid_key(&key(REV, RENDERER, 1920, Some("Frame 1"))));
        assert_eq!(key(REV, 9, 480, Some("Frame 1")), format!("{REV}-d9-480-f{}", frame_hash("Frame 1")));
        for bad in [
            String::from("../x"),
            format!("{REV}-d9"),
            format!("{REV}-d1000-480"),
            format!("{REV}-d9-480-fA"),
            format!("{REV}-d9-480-f1-x"),
            REV.to_uppercase() + "-d9-480",
        ] {
            assert!(!valid_key(&bad), "{bad}");
        }
        assert_eq!(tier(300.0, 2.0), 960);
        assert_eq!(tier(200.0, 2.0), 480);
        assert_eq!(tier(1600.0, 2.0), 1920);
    }

    #[test]
    fn frame_hashes_match_the_typescript() {
        // `(hash >>> 0).toString(36)` of FNV-1a over UTF-16 units, computed in node.
        assert_eq!(frame_hash(""), "ztntfp");
        assert_eq!(frame_hash("a"), "1r9wi7g");
        assert_eq!(frame_hash("Frame 1"), "1wwbq8p");
        assert_eq!(frame_hash("日本"), "qmsg4k");
    }

    #[test]
    fn stores_only_valid_pngs_and_prunes_oldest_first() {
        let dir = std::env::temp_dir().join(format!("drawing-preview-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = PreviewCache::with_limit(&dir, 100);
        assert!(cache.store(&key(REV, RENDERER, 480, None), b"not a png").is_err());
        assert!(cache.store("bad", PNG).is_err());
        let mut png = PNG.to_vec();
        png.extend([0u8; 52]);
        let first = key(REV, RENDERER, 480, None);
        cache.store(&first, &png).unwrap();
        assert_eq!(cache.read(&first).unwrap(), png);
        std::thread::sleep(std::time::Duration::from_millis(20));
        let second = key(REV, RENDERER, 960, None);
        cache.store(&second, &png).unwrap();
        // 120 bytes is over the 100-byte limit: the older picture goes.
        assert!(cache.read(&first).is_none() && cache.read(&second).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
