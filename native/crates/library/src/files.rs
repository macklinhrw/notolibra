//! Files for the Library applet (`electron/library-files.ts`): copying files
//! into a library's folder under free names, what a file is (size, type,
//! dimensions from its header), and the vault's path rules (`safePath`).
//! Thumbnails and streaming are the app's.

use crate::js;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// A refused file operation, with the Electron app's message and code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultError {
    pub message: String,
    pub code: &'static str,
}

impl VaultError {
    pub fn new(message: impl Into<String>, code: &'static str) -> Self {
        VaultError { message: message.into(), code }
    }
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for VaultError {}

impl From<std::io::Error> for VaultError {
    fn from(error: std::io::Error) -> Self {
        VaultError::new(error.to_string(), "IO")
    }
}

fn fail<T>(message: &str, code: &'static str) -> Result<T, VaultError> {
    Err(VaultError::new(message, code))
}

/// `visible(relative)`: a vault path with no empty, hidden or `..` part.
pub fn visible(relative: &str) -> bool {
    !relative.is_empty() && !relative.split('/').any(|part| part.is_empty() || part.starts_with('.') || part == "..")
}

/// `safePath(root, relative, allowMissing)`: the absolute path of a visible
/// path inside the vault, with no symbolic link on the way.
pub fn safe_path(root: &Path, relative: &str, allow_missing: bool) -> Result<PathBuf, VaultError> {
    if relative.is_empty()
        || relative.starts_with('/')
        || relative.contains('\\')
        || relative.split('/').any(|p| p.is_empty() || p == ".." || p == "." || p.starts_with('.'))
    {
        return fail("Choose a visible path inside this vault.", "PATH");
    }
    let mut current = root.to_path_buf();
    for part in relative.split('/') {
        current.push(part);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return fail("Linked files and folders are not supported in this version.", "PATH");
            }
            Ok(_) => {}
            Err(error) if allow_missing && error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(current)
}

// ── Image sizes from headers ─────────────────────────────────────────────

fn be16(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_be_bytes([*b.get(at)?, *b.get(at + 1)?])))
}
fn le16(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_le_bytes([*b.get(at)?, *b.get(at + 1)?])))
}
fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
fn le24(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(*b.get(at)?) | u32::from(*b.get(at + 1)?) << 8 | u32::from(*b.get(at + 2)?) << 16)
}

/// `imageDimensions` on the file's first 64 KB: PNG, JPEG (EXIF orientations
/// 5–8 swap the sides), GIF, WebP and BMP, without decoding pixels.
pub fn header_dimensions(b: &[u8]) -> Option<(f64, f64)> {
    if b.len() > 24 && be32(b, 0) == Some(0x8950_4e47) {
        return Some((f64::from(be32(b, 16)?), f64::from(be32(b, 20)?)));
    }
    if b.len() > 10 && b.starts_with(b"GIF") {
        return Some((f64::from(le16(b, 6)?), f64::from(le16(b, 8)?)));
    }
    if b.len() > 26 && b.starts_with(b"BM") {
        return Some((f64::from(le32(b, 18)? as i32), f64::from((le32(b, 22)? as i32).unsigned_abs())));
    }
    if b.len() > 30 && b.starts_with(b"RIFF") && &b[8..12] == b"WEBP" {
        return match &b[12..16] {
            b"VP8X" => Some((f64::from(1 + le24(b, 24)?), f64::from(1 + le24(b, 27)?))),
            b"VP8 " => Some((f64::from(le16(b, 26)? & 0x3fff), f64::from(le16(b, 28)? & 0x3fff))),
            b"VP8L" => {
                let bits = le32(b, 21)?;
                Some((f64::from((bits & 0x3fff) + 1), f64::from(((bits >> 14) & 0x3fff) + 1)))
            }
            _ => None,
        };
    }
    if b.len() > 4 && b[0] == 0xff && b[1] == 0xd8 {
        // Walk JPEG segments to a start-of-frame marker.
        let (mut at, mut orientation) = (2usize, 1u32);
        let mut size = None;
        while at + 9 < b.len() {
            if b[at] != 0xff {
                at += 1;
                continue;
            }
            let marker = b[at + 1];
            let length = be16(b, at + 2)? as usize;
            if marker == 0xe1 && &b[at + 4..at + 8] == b"Exif" {
                let end = (at + 2 + length).min(b.len());
                orientation = b.get(at + 10..end.max(at + 10)).and_then(exif_orientation).unwrap_or(1);
            }
            if (0xc0..=0xcf).contains(&marker) && marker != 0xc4 && marker != 0xc8 && marker != 0xcc {
                size = Some((f64::from(be16(b, at + 7)?), f64::from(be16(b, at + 5)?)));
                break;
            }
            at += 2 + length;
        }
        return size.map(|(w, h)| if orientation >= 5 { (h, w) } else { (w, h) });
    }
    None
}

fn exif_orientation(tiff: &[u8]) -> Option<u32> {
    if tiff.len() < 14 {
        return None;
    }
    let little = &tiff[0..2] == b"II";
    let u16_at = |at: usize| if little { le16(tiff, at) } else { be16(tiff, at) };
    let u32_at = |at: usize| if little { le32(tiff, at) } else { be32(tiff, at) };
    let ifd = u32_at(4)? as usize;
    if ifd + 2 > tiff.len() {
        return None;
    }
    for i in 0..u16_at(ifd)? as usize {
        let entry = ifd + 2 + i * 12;
        if entry + 12 > tiff.len() {
            return None;
        }
        if u16_at(entry)? == 0x0112 {
            return u16_at(entry + 8);
        }
    }
    None
}

/// `imageDimensions(absolute)`.
pub fn image_dimensions(absolute: &Path) -> Option<(f64, f64)> {
    let mut file = std::fs::File::open(absolute).ok()?;
    let mut head = Vec::with_capacity(65536);
    Read::by_ref(&mut file).take(65536).read_to_end(&mut head).ok()?;
    header_dimensions(&head)
}

// ── Adding files ─────────────────────────────────────────────────────────

/// A file added to (or found for) the library (`AddedFile`).
#[derive(Clone, Debug, PartialEq)]
pub struct AddedFile {
    pub path: String,
    pub name: String,
    pub ext: String,
    pub size: f64,
    pub w: Option<f64>,
    pub h: Option<f64>,
    pub modified: f64,
}

fn unsafe_char(c: char) -> bool {
    matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '#' | '^' | '[' | ']') || ('\u{0}'..='\u{1f}').contains(&c)
}

/// The stem `freeName` writes for a file name.
fn clean_stem(name: &str) -> String {
    let stem = js::basename(name, js::extname(name));
    let replaced: String = stem.chars().map(|c| if unsafe_char(c) { ' ' } else { c }).collect();
    let mut collapsed = String::new();
    for c in replaced.chars() {
        if js::is_space(c) {
            if !collapsed.ends_with(' ') {
                collapsed.push(' ');
            }
        } else {
            collapsed.push(c);
        }
    }
    let trimmed = js::trim(&collapsed).trim_matches('.');
    let stem = if trimmed.is_empty() { "Untitled" } else { trimmed };
    js::slice(stem, 120).to_owned()
}

/// `freeName(root, folder, name)`: a free vault path in `folder` for `name`,
/// keeping its extension (lowercased): `Name.png`, `Name 2.png`, …
pub fn free_name(root: &Path, folder: &str, name: &str) -> Result<String, VaultError> {
    let extension = js::slice(js::extname(name), 12).to_lowercase();
    let stem = clean_stem(name);
    for attempt in 0..1000 {
        let suffix = if attempt > 0 { format!(" {}", attempt + 1) } else { String::new() };
        let relative = format!("{folder}/{stem}{suffix}{extension}");
        match std::fs::symlink_metadata(safe_path(root, &relative, true)?) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(relative),
            Err(error) => return Err(error.into()),
            Ok(_) => {}
        }
    }
    fail("Could not find a free file name.", "LIBRARY")
}

fn millis(time: std::io::Result<std::time::SystemTime>) -> f64 {
    time.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0., |d| d.as_secs_f64() * 1000.)
}

/// `describe(root, relative)`: a vault file's name, type, size, dimensions
/// (PNG, JPEG, GIF, WebP and BMP) and modification time.
pub fn describe(root: &Path, relative: &str) -> Result<AddedFile, VaultError> {
    let absolute = safe_path(root, relative, false)?;
    let meta = std::fs::metadata(&absolute)?;
    let ext = js::extname(relative).get(1..).unwrap_or("").to_lowercase();
    let dimensions = matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp").then(|| image_dimensions(&absolute)).flatten();
    Ok(AddedFile {
        path: relative.to_owned(),
        name: js::basename(relative, js::extname(relative)).to_owned(),
        ext,
        size: meta.len() as f64,
        w: dimensions.map(|d| d.0),
        h: dimensions.map(|d| d.1),
        modified: js::round(millis(meta.modified())),
    })
}

/// `folderOf`: the library's folder, made if missing.
pub fn folder_of(root: &Path, folder: &str) -> Result<String, VaultError> {
    let clean = folder.trim_matches('/');
    if !visible(clean) {
        return fail("Choose a visible library folder.", "PATH");
    }
    std::fs::create_dir_all(safe_path(root, clean, true)?)?;
    Ok(clean.to_owned())
}

/// Writes `bytes` to a new file, never replacing one (`flag: 'wx'`).
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), VaultError> {
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    Ok(())
}

/// Copies a file to a new path, never replacing one (`COPYFILE_EXCL`).
pub fn copy_new(from: &Path, to: &Path) -> Result<(), VaultError> {
    let mut source = std::fs::File::open(from)?;
    let mut target = std::fs::OpenOptions::new().write(true).create_new(true).open(to)?;
    std::io::copy(&mut source, &mut target)?;
    Ok(())
}

/// `addFiles(root, folder, sources)`: copies files from disk (dropped from
/// Finder or chosen in a dialog) into the library's folder.
pub fn add_files(root: &Path, folder: &str, sources: &[PathBuf]) -> Result<Vec<AddedFile>, VaultError> {
    let target = folder_of(root, folder)?;
    let mut added = Vec::new();
    for source in sources.iter().take(5000) {
        if !source.is_absolute() || !std::fs::metadata(source).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let name = source.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let relative = free_name(root, &target, &name)?;
        copy_new(source, &safe_path(root, &relative, true)?)?;
        added.push(describe(root, &relative)?);
    }
    Ok(added)
}

/// `addBytes(root, folder, name, bytes)`: pasted bytes (an image without a
/// file) into the library's folder.
pub fn add_bytes(root: &Path, folder: &str, name: &str, bytes: &[u8]) -> Result<AddedFile, VaultError> {
    if bytes.len() > 200 * 1024 * 1024 {
        return fail("Pasted files up to 200 MB can be added.", "LIMIT");
    }
    let relative = free_name(root, &folder_of(root, folder)?, if name.is_empty() { "Pasted image.png" } else { name })?;
    write_new(&safe_path(root, &relative, true)?, bytes)?;
    describe(root, &relative)
}

/// `imageExtension(bytes)`: an extension for downloaded image bytes.
pub fn image_extension(bytes: &[u8]) -> &'static str {
    match bytes.first() {
        Some(0x89) => "png",
        Some(0xff) => "jpg",
        Some(0x47) => "gif",
        _ => "webp",
    }
}

/// The second half of `addUrl`: a downloaded image (named after its address)
/// into the library's folder. The download itself is the host's.
pub fn add_download(root: &Path, folder: &str, name: &str, bytes: &[u8]) -> Result<AddedFile, VaultError> {
    let name = if name.contains('.') { name.to_owned() } else { format!("{name}.{}", image_extension(bytes)) };
    let relative = free_name(root, &folder_of(root, folder)?, &name)?;
    write_new(&safe_path(root, &relative, true)?, bytes)?;
    describe(root, &relative)
}

/// `describeFiles(root, paths)`: vault files linked rather than copied.
pub fn describe_files(root: &Path, paths: &[String]) -> Vec<AddedFile> {
    paths.iter().take(5000).filter(|p| visible(p)).filter_map(|p| describe(root, p).ok()).collect()
}
