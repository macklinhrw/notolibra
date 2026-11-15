//! Following a link: `resolveLink` (`electron/vault-links.ts`) over the
//! catalog instead of the disk, and `createReferencedPage`'s naming
//! (`electron/page-links.ts`).
//!
//! The order is Electron's: a wiki link goes to the page resolver first
//! (`pageResolver`: current folder then its parents, a unique path suffix,
//! case-insensitive names, aliases; an ambiguous name is an error); then the
//! link's path candidates are tried as notes, PDFs and books, code files and
//! other files; then a unique note path ending in the link; then, for a
//! bare file name, the one file of that name. Every lookup is in the
//! catalog, so following a link reads nothing but the catalog (`file:` URLs
//! outside the vault are checked on disk, as only the disk knows them).

use crate::catalog::{Catalog, has_extension, is_markdown, visible};
use note_model::rename::{PageResolver, decode_uri_component, link_path_candidates, normalize_link_path};
use std::path::{Path, PathBuf};

/// Where a link goes (`LinkDestination`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    Note {
        path: String,
        fragment: String,
    },
    Pdf {
        path: String,
        fragment: String,
    },
    Epub {
        path: String,
        fragment: String,
    },
    Code {
        path: String,
        fragment: String,
    },
    /// Another document, opened by the system (`nativeFile`).
    File {
        path: PathBuf,
        url: String,
    },
    External {
        url: String,
    },
}

impl Destination {
    /// The vault path of a note, PDF, book or code file.
    pub fn vault_path(&self) -> Option<&str> {
        match self {
            Destination::Note { path, .. }
            | Destination::Pdf { path, .. }
            | Destination::Epub { path, .. }
            | Destination::Code { path, .. } => Some(path),
            _ => None,
        }
    }
}

/// A link that can't be followed (`VaultError`'s code and message).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkError {
    /// `LINK`, `AMBIGUOUS`, `NOT_FOUND` or `PATH`.
    pub code: &'static str,
    pub message: String,
}

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

fn fail<T>(message: impl Into<String>, code: &'static str) -> Result<T, LinkError> {
    Err(LinkError { code, message: message.into() })
}

const INVALID: &str = "This link has an invalid address.";

/// `externalProtocols` (`src/shared/links.ts`): only these leave the app.
/// `brain-chat:` and `brain-chat-message:` are the app's own links to chats
/// and their messages (`chat_model::links`); the workspace opens them.
pub const EXTERNAL_PROTOCOLS: [&str; 9] =
    ["http:", "https:", "mailto:", "tel:", "obsidian:", "zotero:", "anki:", "brain-chat:", "brain-chat-message:"];

/// How the app opens a file that is not a note, PDF, book or code file:
/// web pages and pictures in a tab of the app's browser; sound, video and
/// office documents in the system's app for them (Macklin, October 25,
/// 2026: "sound files should not open in the applet browser, but in the
/// system default"). Notes' links, chat and Files all open files this way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileOpener {
    Browser,
    System,
}

/// Files a browser tab shows.
const BROWSER_FILES: [&str; 12] = ["html", "htm", "txt", "png", "jpg", "jpeg", "gif", "webp", "avif", "svg", "bmp", "ico"];

/// Documents the system's app opens: never programs, scripts or archives.
/// Video is here too: the app's browser has no H.264 or AAC.
const SYSTEM_FILES: [&str; 35] = [
    "mp3", "m4a", "wav", "ogg", "oga", "opus", "flac", "aac", "aif", "aiff", "caf", "mid", "midi", "mp4", "m4v", "mov", "webm", "mkv",
    "avi", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "pages", "numbers", "key", "csv", "heic", "tiff",
];

/// How a file other than a note, PDF, book or code file opens, by its
/// name's extension; `None` for programs and unknown types.
pub fn file_opener(name: &str) -> Option<FileOpener> {
    let name = name.rsplit('/').next().unwrap_or(name).to_ascii_lowercase();
    let (_, ext) = name.rsplit_once('.')?;
    if BROWSER_FILES.contains(&ext) {
        Some(FileOpener::Browser)
    } else if SYSTEM_FILES.contains(&ext) {
        Some(FileOpener::System)
    } else {
        None
    }
}

/// `nativeFile`'s documents: a note link opens these, never programs.
fn is_openable(name: &str) -> bool {
    has_extension(name, "md") || has_extension(name, "pdf") || has_extension(name, "epub") || file_opener(name).is_some()
}

/// `/^([a-z][a-z\d+.-]*:)/i`, lowercased.
fn protocol(text: &str) -> Option<String> {
    let b = text.as_bytes();
    if !b.first().is_some_and(u8::is_ascii_alphabetic) {
        return None;
    }
    for (i, &c) in b.iter().enumerate().skip(1) {
        if c == b':' {
            return Some(text[..=i].to_ascii_lowercase());
        }
        if !(c.is_ascii_alphanumeric() || matches!(c, b'+' | b'.' | b'-')) {
            return None;
        }
    }
    None
}

/// `.replace(/^<|>$/g, '').replace(/\\([\\()[\] ])/g, '$1')`.
fn destination_text(raw: &str) -> String {
    let t = raw.strip_prefix('<').unwrap_or(raw);
    let t = t.strip_suffix('>').unwrap_or(t);
    let mut out = String::with_capacity(t.len());
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(&next) = chars.peek()
            && matches!(next, '\\' | '(' | ')' | '[' | ']' | ' ')
        {
            out.push(next);
            chars.next();
            continue;
        }
        out.push(c);
    }
    out
}

/// `documentKind(file)` with its fragment.
fn document(path: &str, fragment: String) -> Destination {
    let path = path.to_owned();
    if has_extension(&path, "epub") {
        Destination::Epub { path, fragment }
    } else if has_extension(&path, "pdf") {
        Destination::Pdf { path, fragment }
    } else {
        Destination::Note { path, fragment }
    }
}

/// A file an applet opens by link as code is: code files, and scores
/// (`.ly`, the Score applet; docs/sheet-music.md).
fn opens_in_app(path: &str) -> bool {
    code_languages::is_code_path(path) || has_extension(path, "ly")
}

fn is_document(path: &str) -> bool {
    has_extension(path, "pdf") || has_extension(path, "epub")
}

/// A file URL for an absolute path, percent-encoded as `pathToFileURL` does.
pub fn file_url(path: &Path, hash: &str, search: &str) -> String {
    let mut out = String::from("file://");
    for byte in path.to_string_lossy().bytes() {
        let encode = byte <= 0x20 || byte >= 0x7F || matches!(byte, b'"' | b'#' | b'<' | b'>' | b'?' | b'`' | b'{' | b'}' | b'%' | b'\\');
        if encode {
            out.push_str(&format!("%{byte:02X}"));
        } else {
            out.push(byte as char);
        }
    }
    out.push_str(search);
    out.push_str(hash);
    out
}

/// `nativeFile(filename, hash, search)`.
fn native_file(path: &Path, folder: bool, hash: &str, search: &str) -> Result<Destination, LinkError> {
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let refused = if folder { name.ends_with(".app") || name.ends_with(".bundle") } else { !is_openable(&name) };
    if refused {
        return fail("This file type cannot be opened from a note.", "LINK");
    }
    Ok(Destination::File { path: path.to_owned(), url: file_url(path, hash, search) })
}

/// `resolveLink(root, from, raw, pages)` over `catalog`. `pages` resolves
/// pages as `pageResolver` does; `from` is the linking note.
pub fn resolve_link(root: &Path, catalog: &Catalog, pages: &PageResolver, from: &str, raw: &str) -> Result<Destination, LinkError> {
    if raw.is_empty() || raw.chars().any(|c| c < '\u{20}') {
        return fail(INVALID, "LINK");
    }
    let wiki = raw.starts_with("brain-note:");
    let mut target = if wiki {
        match decode_uri_component(&raw[11..]) {
            Some(target) => target,
            None => return fail(INVALID, "LINK"),
        }
    } else {
        destination_text(raw)
    };
    if wiki {
        match pages.resolve_state(from, raw) {
            Some(None) => return fail("More than one note matches this page. Use its full vault path.", "AMBIGUOUS"),
            Some(Some(path)) if catalog.is_note(&path) => {
                let fragment = target.find('#').map_or(String::new(), |hash| target[hash + 1..].to_owned());
                return Ok(Destination::Note { path, fragment });
            }
            _ => {}
        }
    }
    let scheme = protocol(&target);
    if let Some(scheme) = scheme.as_deref()
        && scheme != "file:"
    {
        if !EXTERNAL_PROTOCOLS.contains(&scheme) {
            return fail("This link type is not supported.", "LINK");
        }
        // `new URL(target).href`: the scheme lowercased.
        return Ok(Destination::External { url: format!("{scheme}{}", &target[scheme.len()..]) });
    }
    if scheme.is_some() {
        return file_link(root, catalog, &target);
    }
    let mut fragment = String::new();
    if let Some(hash) = target.find('#') {
        fragment = target[hash + 1..].to_owned();
        target.truncate(hash);
    }
    match decode_uri_component(&target) {
        Some(decoded) => {
            target = decoded;
            if !wiki {
                match decode_uri_component(&fragment) {
                    Some(decoded) => fragment = decoded,
                    None => return fail(INVALID, "LINK"),
                }
            }
        }
        None if !wiki => return fail(INVALID, "LINK"),
        None => {}
    }
    if target.is_empty() {
        return Ok(document(from, fragment));
    }
    if target.contains('\\') {
        return fail("Use forward slashes in vault links.", "LINK");
    }
    let (candidates, rooted, explicit) = link_path_candidates(from, &target, wiki);
    let hash = if fragment.is_empty() { String::new() } else { format!("#{fragment}") };
    for candidate in &candidates {
        for note in [candidate.clone(), format!("{candidate}.md")] {
            if catalog.is_note(&note) {
                return Ok(Destination::Note { path: note, fragment });
            }
        }
        let Some(entry) = catalog.get(candidate) else { continue };
        if is_document(candidate) && !entry.folder {
            return Ok(document(candidate, fragment));
        }
        if opens_in_app(candidate) && visible(candidate) && !entry.folder {
            return Ok(Destination::Code { path: candidate.clone(), fragment });
        }
        if !entry.folder || !wiki || explicit {
            return native_file(&root.join(candidate), entry.folder, &hash, "");
        }
    }
    if explicit {
        return fail(format!("No file found for “{target}”."), "NOT_FOUND");
    }
    // Shortest unique wiki paths and bare filenames can resolve anywhere in a vault.
    let suffix = format!("/{rooted}");
    let suffix_md = format!("/{rooted}.md");
    let rooted_md = format!("{rooted}.md");
    let matches: Vec<&str> = catalog
        .notes()
        .map(|e| e.path.as_str())
        .filter(|file| file.ends_with(&suffix) || file.ends_with(&suffix_md) || *file == rooted || *file == rooted_md)
        .collect();
    match matches.as_slice() {
        [one] => return Ok(Destination::Note { path: (*one).to_owned(), fragment }),
        [_, _, ..] => return fail("More than one note matches this link. Use its full vault path.", "AMBIGUOUS"),
        [] => {}
    }
    if !target.contains('/') {
        let attachments = catalog.named(&target);
        if attachments.len() > 1 {
            return fail("More than one file matches this link. Use its full vault path.", "AMBIGUOUS");
        }
        if let Some(found) = attachments.first() {
            if is_document(found) {
                return Ok(document(found, fragment));
            }
            if opens_in_app(found) {
                return Ok(Destination::Code { path: found.clone(), fragment });
            }
            return native_file(&root.join(found), false, &hash, "");
        }
    }
    fail(format!("No file found for “{target}”."), "NOT_FOUND")
}

/// A `file:` URL: inside the vault, a note, code file or document by its
/// vault path; anything else opens with the system.
fn file_link(root: &Path, catalog: &Catalog, target: &str) -> Result<Destination, LinkError> {
    const INVALID_FILE: &str = "Use a valid local file URL.";
    let rest = &target[5..];
    let (rest, hash) = match rest.find('#') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, ""),
    };
    let (rest, search) = match rest.find('?') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, ""),
    };
    let path = match rest.strip_prefix("//") {
        Some(after) => {
            let end = after.find('/').unwrap_or(after.len());
            let host = &after[..end];
            if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
                return fail(INVALID_FILE, "LINK");
            }
            &after[end..]
        }
        None => rest,
    };
    let Some(filename) = decode_uri_component(path).filter(|p| p.starts_with('/')) else { return fail(INVALID_FILE, "LINK") };
    let Ok(canonical) = std::fs::canonicalize(&filename) else {
        return fail("This file is unavailable. Check its location or connect its drive.", "NOT_FOUND");
    };
    let fragment = decode_uri_component(hash.trim_start_matches('#')).unwrap_or_default();
    let root = crate::canonical(root);
    if let Ok(relative) = canonical.strip_prefix(&root) {
        let relative = relative.to_string_lossy().replace('\\', "/");
        if is_markdown(&relative) {
            return Ok(Destination::Note { path: normalize_link_path(&relative), fragment });
        }
        if visible(&relative) && catalog.is_file(&relative) {
            if opens_in_app(&relative) {
                return Ok(Destination::Code { path: relative, fragment });
            }
            if is_document(&relative) {
                return Ok(document(&relative, fragment));
            }
        }
    }
    let folder = canonical.is_dir();
    native_file(&canonical, folder, hash, search)
}

/// `createReferencedPage(raw)`'s file name and text: only an opened,
/// unresolved wiki or tag reference becomes a page, in the inbox; a name
/// that can't be a file name keeps its spelling as an alias. `None` for
/// paths, attachments and malformed names. (The caller writes it, adding
/// `- <hash>` when the name is taken.)
pub fn referenced_page(raw: &str) -> Option<ReferencedPage> {
    let encoded = raw.strip_prefix("brain-note:")?;
    let decoded = decode_uri_component(encoded)?;
    let mut target = decoded.split('#').next().unwrap_or_default().to_owned();
    if let Some(again) = decode_uri_component(&target) {
        target = again;
    }
    let lower = target.to_lowercase();
    const ATTACHMENTS: [&str; 21] = [
        ".pdf", ".png", ".jpg", ".jpeg", ".gif", ".svg", ".webp", ".mp3", ".mp4", ".wav", ".mov", ".html", ".htm", ".txt", ".epub", ".doc",
        ".docx", ".xls", ".xlsx", ".ppt", ".pptx",
    ];
    if target.starts_with('/')
        || target.starts_with("./")
        || target.starts_with("../")
        || ATTACHMENTS.iter().any(|ext| lower.ends_with(ext))
    {
        return None;
    }
    let stem = if is_markdown(&target) { &target[..target.len() - 3] } else { &target };
    let name = note_model::tags::page_name(stem)?;
    let replaced: String =
        name.chars().map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '\u{0}' } else { c }).collect();
    let replaced = replaced.replace('\u{0}', " - ");
    let collapsed = replaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim_start_matches('.').trim_end_matches(['.', ' ']);
    let mut filename: String = trimmed.chars().take(90).collect::<String>().trim().to_owned();
    if filename.is_empty() {
        filename = "Page".into();
    }
    Some(ReferencedPage { filename, name })
}

/// [`referenced_page`]'s result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReferencedPage {
    /// Without `.md`.
    pub filename: String,
    /// The page's name, its heading.
    pub name: String,
}

impl ReferencedPage {
    /// The note's text (before the new-note properties are added).
    pub fn content(&self, filename: &str) -> String {
        let alias = if filename != self.name { format!("---\naliases: {}\n---\n", serde_json::json!([self.name])) } else { String::new() };
        format!("{alias}# {}\n\n", self.name)
    }

    /// The name used when the first is taken: `- ` and the name's hash.
    pub fn fallback(&self) -> String {
        use sha2::Digest as _;
        let digest = sha2::Sha256::digest(self.name.as_bytes());
        let hex: String = digest[..4].iter().map(|b| format!("{b:02x}")).collect();
        format!("{} - {hex}", self.filename)
    }
}
