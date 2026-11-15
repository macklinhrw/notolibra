//! Thumbnails on disk, as `LibraryThumbnails` (`electron/library-files.ts`)
//! keeps them: pictures decoded here, other files previewed by the system
//! ([`crate::system`], QuickLook); derived and disposable, named by the
//! file's vault path, size, modification time and tier, in four tiers (128,
//! 256, 512 and 1024 px on the longer side), JPEG unless the format may be transparent (PNG then),
//! under a byte cap (768 MB) pruned oldest first to 80 %.
//!
//! The folder is the app's own (`<support>/library-thumbnails`), never the
//! vault, and isn't shared with the Electron app's (its keys print the
//! modification time as JavaScript does).

use crate::bitmap::Bitmap;
use crate::decode::{self, DecodeError, Size};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

/// The tiers a thumbnail is stored at.
pub const TIERS: [u32; 4] = [128, 256, 512, 1024];
/// Electron's cap.
pub const DEFAULT_LIMIT: u64 = 768 * 1024 * 1024;

/// The tier for a size wanted: the smallest at least as large, else the largest.
pub fn tier(size: u32) -> u32 {
    TIERS.iter().copied().find(|tier| *tier >= size).unwrap_or(1024)
}

/// Picture formats the decoders read; anything else goes straight to the
/// system's preview, so a large video is never read into memory.
pub fn decodes(relative: &str) -> bool {
    let lower = relative.to_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".tif", ".tiff", ".heic", ".heif", ".avif", ".ico", ".icns", ".jxl"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

/// Formats that may be transparent keep PNG thumbnails.
pub fn keeps_alpha(relative: &str) -> bool {
    let lower = relative.to_lowercase();
    [".png", ".gif", ".webp", ".avif", ".svg", ".ico", ".bmp", ".tif", ".tiff"].iter().any(|ext| lower.ends_with(ext))
}

pub struct ThumbnailCache {
    directory: PathBuf,
    limit: u64,
    /// Bytes on disk, measured once and then kept up to date.
    total: Mutex<Option<u64>>,
}

impl ThumbnailCache {
    pub fn new(directory: PathBuf, limit: u64) -> Self {
        Self { directory, limit, total: Mutex::new(None) }
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// The cache file for `relative` (a vault path) of `absolute` at `tier`.
    fn file(&self, absolute: &Path, relative: &str, tier: u32) -> Option<PathBuf> {
        let stat = std::fs::metadata(absolute).ok().filter(|m| m.is_file())?;
        let modified = stat.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos();
        let mut hash = Sha256::new();
        hash.update(format!("{relative}\n{}\n{modified}\n{tier}", stat.len()));
        let key: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        let extension = if keeps_alpha(relative) { "png" } else { "jpg" };
        Some(self.directory.join(&key[..2]).join(format!("{key}.{extension}")))
    }

    /// The thumbnail of `absolute` at most `size` px on its longer side
    /// (rounded up to a tier): read from disk, else made from the file and
    /// stored. Runs on the calling thread; call it off the UI thread.
    pub fn thumbnail(&self, absolute: &Path, relative: &str, size: u32) -> Result<Bitmap, DecodeError> {
        let tier = tier(size);
        let Some(file) = self.file(absolute, relative, tier) else {
            return Err(DecodeError::Missing(format!("{relative} is missing")));
        };
        if let Ok(bytes) = std::fs::read(&file)
            && let Ok(bitmap) = decode::decode_bytes(&bytes, Size::Natural)
        {
            return Ok(bitmap);
        }
        // Pictures decode here; other files (and pictures nothing here reads)
        // get the system's preview, as `createThumbnailFromPath` gives Electron.
        let bitmap = if decodes(relative) {
            decode::decode(absolute, Size::Fit(tier)).or_else(|error| crate::system::thumbnail(absolute, tier).ok_or(error))?
        } else {
            crate::system::thumbnail(absolute, tier).ok_or_else(|| DecodeError::Unsupported(format!("{relative} has no preview")))?
        };
        let bytes = if keeps_alpha(relative) { decode::encode_png(&bitmap) } else { decode::encode_jpeg(&bitmap, 0.84) };
        if let Ok(bytes) = bytes {
            self.store(&file, &bytes);
        }
        Ok(bitmap)
    }

    /// Writes a thumbnail atomically (a temporary file renamed into place),
    /// then prunes if the cap is passed.
    fn store(&self, file: &Path, bytes: &[u8]) {
        let Some(parent) = file.parent() else { return };
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
        let temporary = file.with_extension(format!("{}.tmp", std::process::id()));
        if std::fs::write(&temporary, bytes).is_err() || std::fs::rename(&temporary, file).is_err() {
            let _ = std::fs::remove_file(&temporary);
            return;
        }
        let over = {
            let mut total = self.total.lock().unwrap();
            let value = total.get_or_insert_with(|| self.measure()).saturating_add(bytes.len() as u64);
            *total = Some(value);
            value > self.limit
        };
        if over {
            self.prune();
        }
    }

    fn entries(&self) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
        let mut entries = Vec::new();
        for folder in std::fs::read_dir(&self.directory).into_iter().flatten().flatten() {
            for file in std::fs::read_dir(folder.path()).into_iter().flatten().flatten() {
                if let Ok(meta) = file.metadata()
                    && meta.is_file()
                {
                    entries.push((file.path(), meta.len(), meta.modified().unwrap_or(UNIX_EPOCH)));
                }
            }
        }
        entries
    }

    fn measure(&self) -> u64 {
        self.entries().iter().map(|e| e.1).sum()
    }

    /// Oldest first, down to 80 % of the cap.
    pub fn prune(&self) {
        let mut entries = self.entries();
        entries.sort_by_key(|e| e.2);
        let mut total: u64 = entries.iter().map(|e| e.1).sum();
        for (path, size, _) in entries {
            if total <= self.limit / 5 * 4 {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= size;
            }
        }
        *self.total.lock().unwrap() = Some(total);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers_round_up() {
        assert_eq!(tier(100), 128);
        assert_eq!(tier(128), 128);
        assert_eq!(tier(300), 512);
        assert_eq!(tier(5000), 1024);
        assert!(keeps_alpha("Library/a.PNG"));
        assert!(!keeps_alpha("Library/a.jpg"));
    }

    #[test]
    fn makes_stores_and_reuses_thumbnails() {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("vault");
        std::fs::create_dir_all(vault.join("Library")).unwrap();
        let rgba: Vec<u8> = (0..900 * 300).flat_map(|i| [(i % 256) as u8, 40, 200, 255]).collect();
        let png = decode::encode_png(&Bitmap::from_rgba(900, 300, rgba)).unwrap();
        let image = vault.join("Library/wide.png");
        std::fs::write(&image, png).unwrap();
        let cache = ThumbnailCache::new(dir.path().join("thumbs"), DEFAULT_LIMIT);
        let thumb = cache.thumbnail(&image, "Library/wide.png", 200).unwrap();
        assert_eq!((thumb.width, thumb.height), (256, 85));
        let stored = cache.file(&image, "Library/wide.png", 256).unwrap();
        assert!(stored.is_file() && stored.extension().unwrap() == "png");
        // A second call reads the stored file.
        let again = cache.thumbnail(&image, "Library/wide.png", 256).unwrap();
        assert_eq!((again.width, again.height), (256, 85));
        // A changed file gets a new key.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&image, decode::encode_png(&Bitmap::from_rgba(10, 10, vec![255; 400])).unwrap()).unwrap();
        assert_ne!(cache.file(&image, "Library/wide.png", 256).unwrap(), stored);
        assert!(cache.thumbnail(&vault.join("Library/gone.jpg"), "Library/gone.jpg", 128).is_err());
    }

    #[test]
    fn prunes_oldest_past_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let cache = ThumbnailCache::new(dir.path().to_owned(), 10_000);
        for i in 0..6 {
            cache.store(&dir.path().join("ab").join(format!("{i}.jpg")), &vec![0u8; 3000]);
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        let left = cache.entries();
        assert!(left.iter().map(|e| e.1).sum::<u64>() <= 10_000, "{}", left.len());
        assert!(left.iter().any(|e| e.0.ends_with("5.jpg")));
        assert!(!left.iter().any(|e| e.0.ends_with("0.jpg")));
    }
}
