//! Embeds: `![[file.png|300]]`, `![alt|300x200](path)`, http(s) images,
//! `![[note#^id]]` and drawings, as pure logic.
//!
//! - [`embed_spec`], [`media_type`], [`resize_embed_source`]: `src/shared/media.ts`.
//! - [`resolve_embed_path`], [`same_note_block`]: `src/media/embed-target.ts`.
//! - [`load_plan`]: the checks `createMediaLoader`'s loader makes before reading
//!   (`src/media/preview.ts`).
//! - [`resolve_attachment`]: `readAttachment` in `electron/vault-media.ts`.
//! - [`image_box`]: the CSS sizing of `.media-embed img` (`src/styles.css`).
//! - [`block_content`]: `identifiedBlocks` and `blockContent` (`src/notes/block-ids.ts`).
//! - Drawings: `drawingForEmbed`, `displaySize`, `previewTier`, `previewKey`
//!   (`src/drawings/previews.ts`), `isDrawing` and `drawingSummary`
//!   (`src/drawings/format.ts`).

use markdown::{NodeKind, Tree};

/// Most attachments a preview reads (`readAttachment`'s limit).
pub const ATTACHMENT_LIMIT: u64 = 25 * 1024 * 1024;

/// What an embed shows (`EmbedSpec`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct EmbedSpec {
    pub target: String,
    pub label: String,
    /// `|300` or `|300x200`, clamped to 1…4096.
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// `![[…]]` rather than `![…](…)`: the target is not URL-decoded.
    pub wiki: bool,
    /// A `[[note#^id]]` block reference (`brain-block-ref:`).
    pub reference: bool,
}

/// `embedSpec(target, label, wiki)`: reads `|W` / `|WxH` from the label.
pub fn embed_spec(target: &str, label: &str, wiki: bool) -> EmbedSpec {
    let (target, reference) = match target.strip_prefix("brain-block-ref:") {
        Some(rest) => (rest, true),
        None => (target, false),
    };
    let name = target.rsplit('/').next().unwrap_or_default();
    let (label, width, height) = match size_label(label) {
        Some((alias, width, height)) => {
            let label = [alias, name].into_iter().find(|s| !s.is_empty()).unwrap_or("Image");
            (label.to_owned(), Some(width), height)
        }
        None => {
            let label = [label, name].into_iter().find(|s| !s.is_empty()).unwrap_or("Attachment");
            (label.to_owned(), None, None)
        }
    };
    EmbedSpec { target: target.to_owned(), label, width, height, wiki, reference }
}

/// `/^(?:(.*?)\|)?(\d+)(?:x(\d+))?$/`: the alias and the clamped size.
fn size_label(label: &str) -> Option<(&str, u32, Option<u32>)> {
    let (alias, size) = match label.rfind('|') {
        Some(bar) if !label[..bar].contains('\n') => (&label[..bar], &label[bar + 1..]),
        _ => ("", label),
    };
    let (width, height) = match size.split_once('x') {
        Some((w, h)) => (w, Some(h)),
        None => (size, None),
    };
    let number = |digits: &str| {
        (!digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit())).then(|| clamp_size(digits.parse::<f64>().unwrap_or(f64::MAX)))
    };
    let width = number(width)?;
    let height = match height {
        Some(h) => Some(number(h)?),
        None => None,
    };
    Some((alias, width, height))
}

/// `Math.max(1, Math.min(4096, n))` for whole numbers.
fn clamp_size(value: f64) -> u32 {
    value.clamp(1., 4096.) as u32
}

/// `Math.round`: halves round up.
fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

/// The size suffix `resizeEmbedSource` writes and replaces:
/// `/(?:^|\|)\d+(?:x\d+)?$/` removed from `label`.
fn without_size(label: &str) -> &str {
    let start = label.rfind('|').map(|bar| bar + 1).unwrap_or(0);
    let size = &label[start..];
    let (w, h) = size.split_once('x').map(|(w, h)| (w, Some(h))).unwrap_or((size, None));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    if digits(w) && h.is_none_or(digits) {
        &label[..start.saturating_sub(1)]
    } else {
        label
    }
}

/// `resizeEmbedSource`: rewrites the size in an embed's source:
/// `![[file|W]]`, `![[file|alias|W]]`, `![alt|W](url)`, with `WxH` when a
/// height is given. No width removes the size. `None` for other text.
pub fn resize_embed_source(source: &str, width: Option<f64>, height: Option<f64>) -> Option<String> {
    let size = match width.filter(|w| *w != 0. && !w.is_nan()) {
        Some(w) => {
            let w = clamp_size(js_round(w));
            match height.filter(|h| *h != 0. && !h.is_nan()) {
                Some(h) => format!("{w}x{}", clamp_size(js_round(h))),
                None => w.to_string(),
            }
        }
        None => String::new(),
    };
    let label = |current: &str| {
        [without_size(current), size.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("|")
    };
    if let Some(inner) = source
        .strip_prefix("![[")
        .and_then(|rest| rest.strip_suffix("]]"))
        .filter(|inner| !inner.is_empty() && !inner.contains([']', '\n']))
    {
        let (target, rest) = inner.split_once('|').unwrap_or((inner, ""));
        let next = label(rest);
        return Some(if next.is_empty() { format!("![[{target}]]") } else { format!("![[{target}|{next}]]") });
    }
    // `/^!\[((?:\\.|[^\\\]\n])*)\]((?:\(|\[)[^\n]*)$/`.
    let rest = source.strip_prefix("![")?;
    let bytes = rest.as_bytes();
    let mut at = 0;
    loop {
        match bytes.get(at)? {
            b'\\' if bytes.get(at + 1).is_some_and(|c| *c != b'\n') => {
                at += 1 + rest[at + 1..].chars().next()?.len_utf8();
            }
            b']' => break,
            b'\\' | b'\n' => return None,
            _ => at += 1,
        }
    }
    let tail = &rest[at + 1..];
    if !(tail.starts_with('(') || tail.starts_with('[')) || tail.contains('\n') {
        return None;
    }
    Some(format!("![{}]{tail}", label(&rest[..at])))
}

/// What an attachment is shown as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MediaKind {
    Image,
    Audio,
    Video,
    /// Sheet music (MusicXML), engraved (docs/sheet-music.md).
    Score,
}

/// `mediaTypes`: file extension to MIME type and kind.
pub const MEDIA_TYPES: &[(&str, &str, MediaKind)] = &[
    ("png", "image/png", MediaKind::Image),
    ("jpg", "image/jpeg", MediaKind::Image),
    ("jpeg", "image/jpeg", MediaKind::Image),
    ("gif", "image/gif", MediaKind::Image),
    ("webp", "image/webp", MediaKind::Image),
    ("svg", "image/svg+xml", MediaKind::Image),
    ("avif", "image/avif", MediaKind::Image),
    ("bmp", "image/bmp", MediaKind::Image),
    ("mp3", "audio/mpeg", MediaKind::Audio),
    ("wav", "audio/wav", MediaKind::Audio),
    ("ogg", "audio/ogg", MediaKind::Audio),
    ("m4a", "audio/mp4", MediaKind::Audio),
    ("flac", "audio/flac", MediaKind::Audio),
    ("mp4", "video/mp4", MediaKind::Video),
    ("webm", "video/webm", MediaKind::Video),
    ("mov", "video/quicktime", MediaKind::Video),
    ("musicxml", "application/vnd.recordare.musicxml+xml", MediaKind::Score),
    ("mxl", "application/vnd.recordare.musicxml", MediaKind::Score),
    // A score the note embeds live, in the score editor (docs/sheet-music.md).
    ("ly", "text/x-lilypond", MediaKind::Score),
];

/// `mediaType(target)`: by the text after the last `.`.
pub fn media_type(target: &str) -> Option<(&'static str, MediaKind)> {
    let extension = target.rsplit('.').next()?.to_lowercase();
    MEDIA_TYPES.iter().find(|(ext, _, _)| *ext == extension).map(|(_, mime, kind)| (*mime, *kind))
}

/// `decodeURIComponent`; `None` where it throws (`URIError`).
pub fn decode_uri_component(value: &str) -> Option<String> {
    if !value.contains('%') {
        return Some(value.to_owned());
    }
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let high = hex(*bytes.get(at + 1)?)?;
            let low = hex(*bytes.get(at + 2)?)?;
            out.push(high * 16 + low);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// `normalize` in embed-target.ts: resolves `.` and `..`, without letting a
/// path climb out of the vault (`None`).
fn normalize(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// `resolveEmbedPath(paths, note, target)`: the vault path an embed names,
/// matched like wiki links (the note's folder, its ancestors, then the whole
/// vault by name). Errors carry the Electron editor's messages.
pub fn resolve_embed_path<S: AsRef<str>>(paths: &[S], note: &str, target: &str) -> Result<String, String> {
    resolve_with(
        |path| paths.iter().any(|p| p.as_ref() == path),
        |file, suffix| paths.iter().map(AsRef::as_ref).filter(|p| *p == file || p.ends_with(suffix)).take(2).map(str::to_owned).collect(),
        note,
        target,
    )
}

/// The vault's paths, looked up by path and by file name, for resolving
/// many embeds against a large vault: [`resolve_embed_path`] scans every
/// path (300 embeds in a 30,000-note vault took about 20 ms; October 20,
/// 2026).
#[derive(Debug, Default)]
pub struct PathIndex {
    paths: std::collections::HashSet<String>,
    /// Paths by their last component, in the list's order.
    by_name: std::collections::HashMap<String, Vec<String>>,
}

impl PathIndex {
    pub fn new<S: AsRef<str>>(paths: &[S]) -> PathIndex {
        let mut index = PathIndex::default();
        for path in paths {
            let path = path.as_ref();
            index.paths.insert(path.to_owned());
            let name = path.rsplit('/').next().unwrap_or(path);
            index.by_name.entry(name.to_owned()).or_default().push(path.to_owned());
        }
        index
    }
}

/// [`resolve_embed_path`] over a [`PathIndex`], with the same answers.
pub fn resolve_embed_path_in(paths: &PathIndex, note: &str, target: &str) -> Result<String, String> {
    resolve_with(
        |path| paths.paths.contains(path),
        |file, suffix| {
            // A path equal to `file` or ending in `/file` ends in its last component.
            let name = file.rsplit('/').next().unwrap_or(file);
            paths.by_name.get(name).into_iter().flatten().filter(|p| *p == file || p.ends_with(suffix)).take(2).cloned().collect()
        },
        note,
        target,
    )
}

/// `resolveEmbedPath` with the vault's paths behind `has` (is this a path)
/// and `matching` (the first two paths equal to the file or ending in
/// `suffix`, in the list's order).
fn resolve_with(has: impl Fn(&str) -> bool, matching: impl Fn(&str, &str) -> Vec<String>, note: &str, target: &str) -> Result<String, String> {
    let file = decode_uri_component(target.split('#').next().unwrap_or_default())
        .ok_or_else(|| "URI malformed".to_owned())?;
    if file.is_empty() {
        return Ok(note.to_owned());
    }
    let folder: Vec<&str> = note.split('/').collect();
    let folder = &folder[..folder.len() - 1];
    let explicit = file.starts_with('/') || file.starts_with("./") || file.starts_with("../");
    let mut candidates = Vec::new();
    if file.starts_with('/') {
        candidates.push(normalize(&file));
    } else {
        for depth in (0..=folder.len()).rev() {
            let mut joined = folder[..depth].join("/");
            if !joined.is_empty() {
                joined.push('/');
            }
            joined.push_str(&file);
            candidates.push(normalize(&joined));
            if explicit {
                break;
            }
        }
    }
    for path in candidates.into_iter().flatten() {
        if !path.is_empty() && has(&path) {
            return Ok(path);
        }
    }
    if !explicit {
        let suffix = format!("/{file}");
        let mut matches = matching(&file, &suffix).into_iter();
        if let Some(first) = matches.next() {
            if matches.next().is_some() {
                return Err("Multiple files match. Use a full vault path.".into());
            }
            return Ok(first);
        }
    }
    Err("Embedded file not found.".into())
}

/// `sameNoteBlock(target, note)`: the block id when `target` names a block
/// in `note` itself (`#^id`, `Note#^id`, `./Note#^id`, `/Folder/Note#^id`).
pub fn same_note_block(target: &str, note: &str) -> Option<String> {
    let hash = target.find("#^")?;
    let file = decode_uri_component(&target[..hash])?;
    let file = strip_md(&file);
    let current = strip_md(note);
    let folder: Vec<&str> = current.split('/').collect();
    let relative = normalize(&format!("{}/{file}", folder[..folder.len() - 1].join("/")));
    let base = current.rsplit('/').next().unwrap_or(current);
    if !file.is_empty()
        && file != current
        && file != base
        && relative.as_deref() != Some(current)
        && file != format!("/{current}")
    {
        return None;
    }
    let id = &target[hash + 2..];
    (!id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')).then(|| id.to_owned())
}

/// `.replace(/\.md$/i, '')`.
fn strip_md(path: &str) -> &str {
    if path.len() >= 3 && path.is_char_boundary(path.len() - 3) && path[path.len() - 3..].eq_ignore_ascii_case(".md") {
        &path[..path.len() - 3]
    } else {
        path
    }
}

fn ends_with_ignore_case(text: &str, suffix: &str) -> bool {
    text.len() >= suffix.len()
        && text.is_char_boundary(text.len() - suffix.len())
        && text[text.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
}

/// `/^[a-z][a-z\d+.-]*:/i`.
fn has_scheme(target: &str) -> bool {
    let mut chars = target.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    for c in chars {
        if c == ':' {
            return true;
        }
        if !(c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')) {
            return false;
        }
    }
    false
}

/// `/\.pdf(?:#|$)/i`.
pub fn is_pdf(target: &str) -> bool {
    let lower = target.to_ascii_lowercase();
    lower.ends_with(".pdf") || lower.contains(".pdf#")
}

/// How an embed loads, after the loader's checks (`createMediaLoader`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadPlan {
    /// A block of this note, shown as its Markdown (`blockSource`).
    SameNoteBlock(String),
    /// A block of another note (`![[Note#^id]]`): the block runtime's.
    Block { target: String },
    /// An http(s) address: loaded as `kind`.
    Web { url: String, kind: MediaKind },
    /// A PDF region (`pdfEmbed`).
    Pdf,
    /// An attachment path for [`resolve_attachment`].
    Attachment(String),
    /// Fails with this message.
    Error(String),
}

/// The loader's checks, in its order: same-note blocks, other notes'
/// blocks (the Electron editor's block runtime), web addresses, other
/// schemes, PDFs, then the attachment path (decoded unless wiki).
pub fn load_plan(spec: &EmbedSpec, note: &str) -> LoadPlan {
    let target = spec.target.as_str();
    if let Some(id) = same_note_block(target, note) {
        return LoadPlan::SameNoteBlock(id);
    }
    if target.contains("#^") {
        return LoadPlan::Block { target: target.to_owned() };
    }
    let lower = target.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return match web_address(target) {
            Ok((url, path)) => LoadPlan::Web { url, kind: media_type(&path).map(|(_, k)| k).unwrap_or(MediaKind::Image) },
            Err(message) => LoadPlan::Error(message.into()),
        };
    }
    if has_scheme(target) || target.starts_with("//") {
        return LoadPlan::Error("Use a vault attachment or an http(s) image address.".into());
    }
    if is_pdf(target) {
        return LoadPlan::Pdf;
    }
    if spec.wiki {
        return LoadPlan::Attachment(target.to_owned());
    }
    let path = target.split(['?', '#']).next().unwrap_or_default();
    match decode_uri_component(path) {
        Some(path) => LoadPlan::Attachment(path),
        None => LoadPlan::Error("This attachment address is not valid.".into()),
    }
}

/// The parts of `new URL(target)` the loader uses: the address and its path.
/// Credentials are refused, as the loader refuses them.
fn web_address(target: &str) -> Result<(String, String), &'static str> {
    let invalid = "Failed to construct 'URL': Invalid URL";
    let scheme = target.find(':').ok_or(invalid)?;
    let rest = target[scheme + 1..].trim_start_matches(['/', '\\']);
    let authority_end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.contains('@') {
        return Err("Use a media URL without embedded credentials.");
    }
    if authority.is_empty() || authority.contains(char::is_whitespace) {
        return Err(invalid);
    }
    let after = &rest[authority_end..];
    let path = after.split(['?', '#']).next().unwrap_or_default();
    let path = if path.is_empty() { "/" } else { path };
    let url = format!("{}://{}{}", target[..scheme].to_ascii_lowercase(), authority.to_ascii_lowercase(), after.replace(' ', "%20"));
    let url = if after.is_empty() { format!("{url}/") } else { url };
    Ok((url, path.to_owned()))
}

/// Why an attachment can't be read (`VaultError` codes and messages).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachmentError {
    pub code: &'static str,
    pub message: &'static str,
}

fn attachment_error(message: &'static str, code: &'static str) -> AttachmentError {
    AttachmentError { code, message }
}

/// `path.posix.normalize`.
fn posix_normalize(path: &str) -> String {
    if path.is_empty() {
        return ".".into();
    }
    let absolute = path.starts_with('/');
    let trailing = path.ends_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|p| *p != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            part => parts.push(part),
        }
    }
    let mut out = parts.join("/");
    if out.is_empty() && !absolute {
        out = ".".into();
    }
    if trailing && !out.is_empty() && out != "." {
        out.push('/');
    }
    if absolute { format!("/{out}") } else { out }
}

/// No hidden part or `node_modules` (`visible` in vault-media.ts).
fn visible(relative: &str) -> bool {
    !relative.split('/').any(|part| part.starts_with('.') || part == "node_modules")
}

/// `readAttachment`'s resolution of `target` from `note`: the note's folder,
/// then the vault root, then (for a bare name) a unique file of that name
/// anywhere. `is_file` checks a vault path (refusing links); `named` lists
/// the vault paths of visible files called `name`. Returns the path and
/// MIME type and kind.
pub fn resolve_attachment(
    note: &str,
    target: &str,
    is_file: impl Fn(&str) -> bool,
    named: impl FnOnce(&str) -> Vec<String>,
) -> Result<(String, &'static str, MediaKind), AttachmentError> {
    if !ends_with_ignore_case(note, ".md") {
        return Err(attachment_error("Choose a Markdown note.", "PATH"));
    }
    if target.is_empty()
        || target.chars().any(|c| (c as u32) < 0x20 || c == '\\')
        || target.starts_with('/')
        || has_scheme(target)
    {
        return Err(attachment_error("Use an attachment path inside the vault.", "PATH"));
    }
    let Some((mime, kind)) = media_type(target) else {
        return Err(if ends_with_ignore_case(target, ".pdf") {
            attachment_error("PDF previews are not available yet.", "MEDIA")
        } else {
            attachment_error("This attachment type is not supported yet.", "MEDIA")
        });
    };
    let folder = match note.rfind('/') {
        Some(slash) => &note[..slash],
        None => ".",
    };
    let mut candidates = vec![posix_normalize(&format!("{folder}/{target}")), posix_normalize(target)];
    candidates.dedup();
    let mut resolved = candidates
        .into_iter()
        .filter(|c| visible(c) && c != ".." && !c.starts_with("../"))
        .find(|c| is_file(c));
    if resolved.is_none() && !target.contains('/') {
        let matches = named(target);
        if matches.len() > 1 {
            return Err(attachment_error("More than one attachment has this name. Use its full vault path.", "AMBIGUOUS"));
        }
        resolved = matches.into_iter().next();
    }
    match resolved {
        Some(path) => Ok((path, mime, kind)),
        None => Err(attachment_error("Attachment not found. Check its path in the embed.", "NOT_FOUND")),
    }
}

/// The attachment's size limit message (`readAttachment`).
pub const ATTACHMENT_TOO_LARGE: &str = "This preview supports attachments up to 25 MB.";
/// Shown when a file loads but can't be decoded (the `<img>` error event).
pub const MEDIA_UNREADABLE: &str = "Could not load this media. Check the file or format.";

/// An image's box and where its picture goes inside it, in CSS pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageBox {
    pub width: f32,
    pub height: f32,
    /// The picture's rectangle inside the box (`object-fit: contain`).
    pub content: (f32, f32, f32, f32),
}

/// The CSS sizing of `.media-embed img` (`max-width: 100%; max-height: 70vh;
/// height: auto; object-fit: contain`, with the embed's `|W` / `|WxH` as
/// `style.width` / `style.height`): CSS 2.1's constraint table when both
/// sizes are automatic, else the given size with the other one from the
/// aspect ratio, each clamped on its own.
pub fn image_box(natural: (f32, f32), width: Option<u32>, height: Option<u32>, max_width: f32, max_height: f32) -> ImageBox {
    image_box_px(natural, width.map(|w| w as f32), height.map(|h| h as f32), max_width, max_height)
}

/// [`image_box`] with fractional `style.width` / `style.height`, as resize
/// mode sets them while dragging.
pub fn image_box_px(natural: (f32, f32), width: Option<f32>, height: Option<f32>, max_width: f32, max_height: f32) -> ImageBox {
    let (w, h) = (natural.0.max(0.), natural.1.max(0.));
    let ratio = if w > 0. && h > 0. { Some(w / h) } else { None };
    let (bw, bh) = match (width, height) {
        (None, None) => {
            if w > max_width && h > max_height {
                if max_width / w <= max_height / h {
                    (max_width, max_width * h / w)
                } else {
                    (max_height * w / h, max_height)
                }
            } else if w > max_width {
                (max_width, max_width * h / w)
            } else if h > max_height {
                (max_height * w / h, max_height)
            } else {
                (w, h)
            }
        }
        (Some(width), None) => {
            let used = width.min(max_width);
            (used, ratio.map(|r| used / r).unwrap_or(h).min(max_height))
        }
        (None, Some(height)) => {
            let used = height.min(max_height);
            (ratio.map(|r| used * r).unwrap_or(w).min(max_width), used)
        }
        (Some(width), Some(height)) => (width.min(max_width), height.min(max_height)),
    };
    let content = match ratio {
        Some(_) => {
            let scale = (bw / w).min(bh / h);
            let (cw, ch) = (w * scale, h * scale);
            ((bw - cw) / 2., (bh - ch) / 2., cw, ch)
        }
        None => (0., 0., bw, bh),
    };
    ImageBox { width: bw, height: bh, content }
}

/// A block marked `^id` (`IdentifiedBlock`), by byte offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentifiedBlock {
    pub id: String,
    pub from: usize,
    pub to: usize,
    pub marker_from: usize,
    pub marker_to: usize,
}

/// `identifiedBlocks`: trailing `^id` runs on paragraphs, tasks and
/// headings. A standalone id names the structured block before it; an
/// inline one its paragraph or list item.
pub fn identified_blocks(content: &str, tree: &Tree) -> Vec<IdentifiedBlock> {
    use NodeKind::*;
    let mut blocks = Vec::new();
    if !content.contains('^') {
        return blocks;
    }
    let raw = tree.raw();
    let mut index = 0usize;
    while index < raw.len() {
        let node = tree.node(index as u32);
        let kind = node.kind();
        if matches!(kind, FencedCode | CodeBlock | HTMLBlock | InlineCode | Link | Image) {
            index = raw[index].end as usize;
            continue;
        }
        let heading = matches!(
            kind,
            ATXHeading1 | ATXHeading2 | ATXHeading3 | ATXHeading4 | ATXHeading5 | ATXHeading6 | SetextHeading1 | SetextHeading2
        );
        if matches!(kind, Paragraph | Task) || heading {
            let (from, to) = (node.from() as usize, node.to() as usize);
            let text = &content[from..to];
            if let Some(tail) = trailing_ids(text) {
                let alone = text[..tail].trim().is_empty();
                let sibling = node.prev_sibling();
                let target = match sibling {
                    Some(s)
                        if alone
                            && matches!(
                                s.kind(),
                                BulletList | OrderedList | Blockquote | Table | FencedCode | CodeBlock | SetextHeading1 | SetextHeading2
                            ) =>
                    {
                        s
                    }
                    _ => match node.parent() {
                        Some(p) if p.is(ListItem) => p,
                        _ => node,
                    },
                };
                let run = &text[tail..];
                let mut at = 0;
                while let Some(found) = run[at..].find('^') {
                    let start = at + found;
                    let len = run[start + 1..].bytes().take_while(|c| c.is_ascii_alphanumeric() || *c == b'-').count();
                    if len > 0 {
                        let marker_from = from + tail + start;
                        blocks.push(IdentifiedBlock {
                            id: run[start + 1..start + 1 + len].to_owned(),
                            from: target.from() as usize,
                            to: target.to() as usize,
                            marker_from,
                            marker_to: marker_from + 1 + len,
                        });
                    }
                    at = start + 1 + len;
                }
            }
        }
        index += 1;
    }
    blocks
}

/// Start of `/(?:^|[ \t\n])(?:\^[A-Za-z0-9-]+[ \t]*)+$/` in `text`.
fn trailing_ids(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut end = bytes.len();
    let mut start = None;
    loop {
        let mut i = end;
        while i > 0 && matches!(bytes[i - 1], b' ' | b'\t') {
            i -= 1;
        }
        let mut j = i;
        while j > 0 && (bytes[j - 1].is_ascii_alphanumeric() || bytes[j - 1] == b'-') {
            j -= 1;
        }
        if j == i || j == 0 || bytes[j - 1] != b'^' {
            break;
        }
        start = Some(j - 1);
        end = j - 1;
    }
    let start = start?;
    if start == 0 {
        Some(0)
    } else if matches!(bytes[start - 1], b' ' | b'\t' | b'\n') {
        Some(start - 1)
    } else {
        None
    }
}

/// `blockContent(content, id)`: the block's Markdown without its id marker,
/// when exactly one block has that id.
pub fn block_content(content: &str, id: &str, tree: &Tree) -> Option<String> {
    let blocks = identified_blocks(content, tree);
    let mut matches = blocks.iter().filter(|b| b.id == id);
    let block = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let source = &content[block.from..block.to];
    let start = block.marker_from - block.from;
    let text = if start < source.len() {
        let end = (block.marker_to - block.from).min(source.len());
        format!("{}{}", &source[..start], &source[end..])
    } else {
        source.to_owned()
    };
    Some(text.trim_end().to_owned())
}

// ----- Drawings ------------------------------------------------------------

/// The preview margin in page units (`previewPadding`).
pub const DRAWING_PADDING: f64 = 16.;
/// `rendererVersion` in src/drawings/previews.ts; part of every cache key.
pub const DRAWING_RENDERER_VERSION: u32 = 9;
const DRAWING_TIERS: [u32; 3] = [480, 960, 1920];

/// A drawing's size from its header (`DrawingSummary`), in page units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawingSummary {
    pub width: f64,
    pub height: f64,
    pub frames: Vec<(String, f64, f64)>,
}

/// `isDrawing`: `drawing: v1` on a line of the frontmatter (first 8 KB).
pub fn is_drawing(content: &str) -> bool {
    let head = &content[..floor_boundary(content, 8192)];
    frontmatter(head).is_some_and(|(body, _)| {
        head[body].split('\n').any(|line| {
            line.strip_prefix("drawing:").is_some_and(|value| value.trim_matches([' ', '\t']) == "v1")
        })
    })
}

fn floor_boundary(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// `/^---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)/`: the body's range and the
/// whole block's length.
fn frontmatter(content: &str) -> Option<(std::ops::Range<usize>, usize)> {
    let start = if content.starts_with("---\n") {
        4
    } else if content.starts_with("---\r\n") {
        5
    } else {
        return None;
    };
    let rest = &content[start..];
    let mut pos = 0;
    while let Some(newline) = rest[pos..].find('\n') {
        let at = pos + newline;
        let line = at + 1;
        if rest[line..].starts_with("---") {
            let tail = &rest[line + 3..];
            let close = if tail.starts_with("\r\n") {
                Some(2)
            } else if tail.starts_with('\n') {
                Some(1)
            } else if tail.is_empty() {
                Some(0)
            } else {
                None
            };
            if let Some(close) = close {
                let body_end = if rest[..at].ends_with('\r') { at - 1 } else { at };
                return Some((start..start + body_end, start + line + 3 + close));
            }
        }
        pos = line;
    }
    None
}

/// `drawingSummary`'s reading of the ```` ```drawing ```` header: `bounds`
/// and `frames`. `None` when the content isn't a drawing. Headerless data
/// (files written elsewhere) would need the shapes measured; those size as
/// empty here. Artboards embed through the same previews, sized from their
/// header (`artboardSummary`).
pub fn drawing_summary(content: &str) -> Option<DrawingSummary> {
    if !is_drawing(content) {
        return (crate::rename::applet_kind(content) == Some("artboard")).then(|| artboard_summary(content));
    }
    let body = &content[frontmatter(content).map(|(_, len)| len).unwrap_or(0)..];
    let Some(fence) = body.find("```drawing").filter(|at| *at == 0 || body.as_bytes()[at - 1] == b'\n') else {
        return Some(DrawingSummary::default());
    };
    let data = &body[fence..];
    let data = &data[data.find('\n').map(|n| n + 1).unwrap_or(data.len())..];
    let end = data.find("\"shapes\":[");
    let mut summary = DrawingSummary::default();
    if let Some(end) = end.filter(|end| *end > 0 && *end < 64_000) {
        let header = format!("{}\"shapes\":[]}}", &data[..end]);
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&header) {
            if let Some(bounds) = bounds_value(value.get("bounds")) {
                summary.width = round2(bounds[2]);
                summary.height = round2(bounds[3]);
            }
            if let Some(frames) = value.get("frames").and_then(|f| f.as_object()) {
                for (name, frame) in frames.iter().take(200) {
                    if let Some(bounds) = bounds_value(Some(frame)) {
                        summary.frames.push((name.clone(), bounds[2], bounds[3]));
                    }
                }
            }
        }
    }
    Some(summary)
}

/// `artboardSummary`: a board's size from the `bounds` of its ```` ```artboard ````
/// header line (boards have no frames).
fn artboard_summary(content: &str) -> DrawingSummary {
    let body = &content[frontmatter(content).map(|(_, len)| len).unwrap_or(0)..];
    let mut summary = DrawingSummary::default();
    let Some(fence) = body.match_indices("```artboard").map(|(at, _)| at).find(|at| *at == 0 || body.as_bytes()[at - 1] == b'\n') else {
        return summary;
    };
    let data = &body[fence..];
    let data = &data[data.find('\n').map(|n| n + 1).unwrap_or(data.len())..];
    if let Some(end) = data.find("\"items\":[").filter(|end| *end > 0 && *end < 64_000)
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(&format!("{}\"items\":[]}}", &data[..end]))
        && let Some(bounds) = bounds_value(value.get("bounds"))
    {
        summary.width = round2(bounds[2]);
        summary.height = round2(bounds[3]);
    }
    summary
}

/// `boundsValue`: four finite numbers with non-negative size.
fn bounds_value(value: Option<&serde_json::Value>) -> Option<[f64; 4]> {
    let list = value?.as_array()?;
    if list.len() != 4 {
        return None;
    }
    let mut out = [0.; 4];
    for (slot, item) in out.iter_mut().zip(list) {
        *slot = item.as_f64().filter(|v| v.is_finite())?;
    }
    (out[2] >= 0. && out[3] >= 0.).then_some(out)
}

/// `round` in src/drawings/model.ts: two decimals.
fn round2(value: f64) -> f64 {
    js_round(value * 100.) / 100.
}

/// What a drawing embed shows (`DrawingInfo`): the whole drawing, or one
/// frame when the embed names one that exists.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawingInfo {
    pub path: String,
    /// The file's SHA-256, hex (`referenceRevision`).
    pub revision: String,
    pub width: f64,
    pub height: f64,
    pub frame: Option<String>,
}

/// `drawingInfo`: the frame's size when it exists, else the drawing's.
pub fn drawing_info(path: &str, revision: &str, summary: &DrawingSummary, frame: Option<&str>) -> DrawingInfo {
    let found = frame.and_then(|name| summary.frames.iter().find(|(n, _, _)| n == name));
    match found {
        Some((name, width, height)) => DrawingInfo {
            path: path.into(),
            revision: revision.into(),
            width: *width,
            height: *height,
            frame: Some(name.clone()),
        },
        None => DrawingInfo { path: path.into(), revision: revision.into(), width: summary.width, height: summary.height, frame: None },
    }
}

/// The note a drawing embed names and its frame, as `drawingForEmbed` reads
/// it: `None` for web targets and block embeds. The path still has to be
/// a drawing.
pub fn drawing_target<S: AsRef<str>>(paths: &[S], note: &str, target: &str) -> Option<(String, Option<String>)> {
    drawing_target_with(|file| resolve_embed_path(paths, note, file), target)
}

/// [`drawing_target`] over a [`PathIndex`].
pub fn drawing_target_in(paths: &PathIndex, note: &str, target: &str) -> Option<(String, Option<String>)> {
    drawing_target_with(|file| resolve_embed_path_in(paths, note, file), target)
}

fn drawing_target_with(resolve: impl Fn(&str) -> Result<String, String>, target: &str) -> Option<(String, Option<String>)> {
    if has_scheme(target) || target.contains("#^") {
        return None;
    }
    let (file, fragment) = target.split_once('#').unwrap_or((target, ""));
    let file = decode_uri_component(file)?;
    let fragment = decode_uri_component(fragment)?.trim().to_owned();
    let file = if ends_with_ignore_case(&file, ".md") { file } else { format!("{file}.md") };
    let path = resolve(&file).ok()?;
    Some((path, (!fragment.is_empty()).then_some(fragment)))
}

/// `displaySize(info, width)`: page units 1:1 (with a margin for whole
/// drawings), or scaled to the embed's `|width`.
pub fn drawing_display_size(info: &DrawingInfo, width: Option<u32>) -> (f64, f64) {
    let pad = if info.frame.is_some() { 0. } else { DRAWING_PADDING };
    let (w, h) = (info.width + pad * 2., info.height + pad * 2.);
    let scale = width.map(|width| width as f64 / w).unwrap_or(1.);
    ((js_round(w * scale)).max(1.), (js_round(h * scale)).max(1.))
}

/// `previewTier(cssWidth)`: the smallest cached width covering the display
/// at up to 2x.
pub fn drawing_preview_tier(css_width: f64, device_pixel_ratio: f64) -> u32 {
    let need = css_width * device_pixel_ratio.min(2.);
    DRAWING_TIERS.into_iter().find(|tier| *tier as f64 >= need).unwrap_or(1920)
}

/// `previewKey(revision, tier, frame)`: the cached image's name.
pub fn drawing_preview_key(revision: &str, tier: u32, frame: Option<&str>) -> String {
    let frame = frame.map(|f| format!("-f{}", frame_hash(f))).unwrap_or_default();
    format!("{revision}-d{DRAWING_RENDERER_VERSION}-{tier}{frame}")
}

/// `frameHash`: FNV-1a over UTF-16 code units, base 36.
fn frame_hash(frame: &str) -> String {
    let mut hash: u32 = 2166136261;
    for unit in frame.encode_utf16() {
        hash = (hash ^ unit as u32).wrapping_mul(16777619);
    }
    let mut digits = Vec::new();
    loop {
        digits.push(std::char::from_digit(hash % 36, 36).expect("digit"));
        hash /= 36;
        if hash == 0 {
            break;
        }
    }
    digits.iter().rev().collect()
}

/// The cached preview's file under the preview directory
/// (`DrawingPreviewCache.file`): `<first two characters>/<key>.png`.
pub fn drawing_preview_file(key: &str) -> String {
    format!("{}/{key}.png", &key[..2.min(key.len())])
}

// ----- PDF regions (`src/pdf/embed.ts`, `pdfLocation` in `src/pdf/links.ts`) -----

/// The PDF embed's fragment: everything after the target's first `#`.
pub fn pdf_fragment(target: &str) -> &str {
    target.split_once('#').map(|(_, rest)| rest).unwrap_or("")
}

/// What a PDF embed draws: a page, the region on it (PDF user space), and
/// the CSS width to draw it at.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfRequest {
    pub page: u32,
    pub rect: Option<[f64; 4]>,
    pub width: f64,
}

/// `pdfEmbed`'s reading of the fragment: `page` (1 when absent or invalid),
/// `rect` (refused when present but invalid), and the width: the embed's
/// `|W`, else `width=`, else 640, clamped to 32…1600.
pub fn pdf_request(fragment: &str, requested_width: Option<u32>) -> Result<PdfRequest, &'static str> {
    let params = search_params(fragment.strip_prefix('#').unwrap_or(fragment));
    let get = |name: &str| params.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str());
    let page = get("page").map(js_number).unwrap_or(0.);
    let page = if page.fract() == 0. && page > 0. && page <= 9_007_199_254_740_991. { page as u32 } else { 1 };
    let rect = get("rect").and_then(|value| {
        let parts: Vec<&str> = value.split(',').collect();
        if parts.len() != 4 || parts.iter().any(|part| part.trim().is_empty()) {
            return None;
        }
        let r: Vec<f64> = parts.into_iter().map(js_number).collect();
        (r.iter().all(|v| v.is_finite()) && r[0] < r[2] && r[1] < r[3]).then(|| [r[0], r[1], r[2], r[3]])
    });
    if get("rect").is_some() && rect.is_none() {
        return Err("Invalid PDF region.");
    }
    let parameter = get("width").map(js_number).unwrap_or(0.);
    let width = requested_width
        .map(f64::from)
        .unwrap_or(if parameter > 0. { parameter } else { 640. })
        .clamp(32., 1600.);
    Ok(PdfRequest { page, rect, width })
}

/// `new URLSearchParams(text)`: `&`-separated pairs, `+` as a space,
/// percent-decoded (invalid escapes kept).
pub fn search_params(text: &str) -> Vec<(String, String)> {
    let decode = |part: &str| {
        let bytes = part.replace('+', " ").into_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut at = 0;
        while at < bytes.len() {
            let hex = |b: u8| (b as char).to_digit(16);
            if bytes[at] == b'%'
                && let (Some(Some(h)), Some(Some(l))) = (bytes.get(at + 1).map(|b| hex(*b)), bytes.get(at + 2).map(|b| hex(*b)))
            {
                out.push((h * 16 + l) as u8);
                at += 3;
            } else {
                out.push(bytes[at]);
                at += 1;
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    };
    text.split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(key), decode(value))
        })
        .collect()
}

/// `Number(text)` for the strings fragments carry: decimal, exponent and
/// hexadecimal forms and `Infinity`, trimmed; empty is 0, anything else NaN.
pub fn js_number(text: &str) -> f64 {
    let text = text.trim();
    if text.is_empty() {
        return 0.;
    }
    let (sign, rest) = match text.as_bytes()[0] {
        b'-' => (-1., &text[1..]),
        b'+' => (1., &text[1..]),
        _ => (1., text),
    };
    if rest == "Infinity" {
        return sign * f64::INFINITY;
    }
    let lower = text.to_ascii_lowercase();
    for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(digits) = lower.strip_prefix(prefix) {
            return u64::from_str_radix(digits, radix).map(|v| v as f64).unwrap_or(f64::NAN);
        }
    }
    let valid = {
        let (mantissa, exponent) = match rest.find(['e', 'E']) {
            Some(at) => (&rest[..at], Some(&rest[at + 1..])),
            None => (rest, None),
        };
        let digits = mantissa.bytes().filter(u8::is_ascii_digit).count();
        let mantissa_ok = digits > 0
            && mantissa.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            && mantissa.bytes().filter(|b| *b == b'.').count() <= 1;
        let exponent_ok = exponent.is_none_or(|e| {
            let e = e.strip_prefix(['+', '-']).unwrap_or(e);
            !e.is_empty() && e.bytes().all(|b| b.is_ascii_digit())
        });
        mantissa_ok && exponent_ok
    };
    if valid { rest.parse::<f64>().map(|v| sign * v).unwrap_or(f64::NAN) } else { f64::NAN }
}

/// pdf.js's `PageViewport` transform for a page's view box (`[x1, y1, x2,
/// y2]`, the crop box within the media box), its `/Rotate`, and a scale:
/// PDF user space to viewport pixels, origin top-left.
pub fn pdf_viewport(view: [f64; 4], rotate: i32, scale: f64) -> ([f64; 6], f64, f64) {
    let center_x = (view[2] + view[0]) / 2.;
    let center_y = (view[3] + view[1]) / 2.;
    let (a, b, c, d) = match rotate.rem_euclid(360) {
        180 => (-1., 0., 0., 1.),
        90 => (0., 1., 1., 0.),
        270 => (0., -1., -1., 0.),
        _ => (1., 0., 0., -1.),
    };
    let (offset_x, offset_y, width, height) = if a == 0. {
        ((center_y - view[1]).abs() * scale, (center_x - view[0]).abs() * scale, (view[3] - view[1]) * scale, (view[2] - view[0]) * scale)
    } else {
        ((center_x - view[0]).abs() * scale, (center_y - view[1]).abs() * scale, (view[2] - view[0]) * scale, (view[3] - view[1]) * scale)
    };
    let transform = [
        a * scale,
        b * scale,
        c * scale,
        d * scale,
        offset_x - a * scale * center_x - c * scale * center_y,
        offset_y - b * scale * center_x - d * scale * center_y,
    ];
    (transform, width, height)
}

/// How a PDF region is drawn (`pdfEmbed`): its rectangle in scale-1
/// viewport pixels, the drawing scale (the width at up to 2x, at most two
/// million pixels), the canvas size, and the CSS size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PdfCrop {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub scale: f64,
    pub canvas: (u32, u32),
    pub width: f64,
    pub height: f64,
}

pub fn pdf_crop(view: [f64; 4], rotate: i32, request: &PdfRequest, device_pixel_ratio: f64) -> Result<PdfCrop, &'static str> {
    let (base, width, height) = pdf_viewport(view, rotate, 1.);
    let point = |x: f64, y: f64| (x * base[0] + y * base[2] + base[4], x * base[1] + y * base[3] + base[5]);
    let raw = match request.rect {
        Some(r) => {
            let (a, b) = point(r[0], r[1]);
            let (c, d) = point(r[2], r[3]);
            [a, b, c, d]
        }
        None => [0., 0., width, height],
    };
    let x = raw[0].min(raw[2]).clamp(0., f64::MAX);
    let y = raw[1].min(raw[3]).clamp(0., f64::MAX);
    let w = width.min(raw[0].max(raw[2])) - x;
    let h = height.min(raw[1].max(raw[3])) - y;
    if w <= 0. || h <= 0. || w.is_nan() || h.is_nan() {
        return Err("PDF region is outside the page.");
    }
    let dpr = if device_pixel_ratio > 0. { device_pixel_ratio } else { 1. };
    let scale = (request.width / w * dpr.min(2.)).min((2_000_000. / (w * h)).sqrt());
    Ok(PdfCrop {
        x,
        y,
        w,
        h,
        scale,
        canvas: ((w * scale).ceil() as u32, (h * scale).ceil() as u32),
        width: request.width,
        height: request.width * h / w,
    })
}

/// `.pdf-region-embed img`'s `filter: invert(1) hue-rotate(180deg)
/// brightness(.88) contrast(.85)`, in sRGB, on BGRA pixels.
pub fn pdf_filter(bgra: &mut [u8]) {
    // hue-rotate(180deg): cos = -1, sin = 0.
    const HUE: [[f32; 3]; 3] = [[-0.574, 1.43, 0.144], [0.426, 0.43, 0.144], [0.426, 1.43, -0.856]];
    let mut table = [0u8; 256];
    let step = |v: f32| ((v * 0.88).clamp(0., 1.) - 0.5) * 0.85 + 0.5;
    for (i, out) in table.iter_mut().enumerate() {
        *out = (step(i as f32 / 255.).clamp(0., 1.) * 255. + 0.5) as u8;
    }
    for pixel in bgra.chunks_exact_mut(4) {
        let rgb = [1. - pixel[2] as f32 / 255., 1. - pixel[1] as f32 / 255., 1. - pixel[0] as f32 / 255.];
        let rotated = HUE.map(|row| (row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2]).clamp(0., 1.));
        let level = |v: f32| table[(v * 255. + 0.5) as usize];
        pixel[2] = level(rotated[0]);
        pixel[1] = level(rotated[1]);
        pixel[0] = level(rotated[2]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(target: &str, label: &str, width: Option<u32>, height: Option<u32>, wiki: bool) -> EmbedSpec {
        EmbedSpec { target: target.into(), label: label.into(), width, height, wiki, reference: false }
    }

    #[test]
    fn understands_obsidian_dimensions_without_changing_the_target() {
        // tests/media.test.ts
        assert_eq!(embed_spec("photo.png", "320x200", true), spec("photo.png", "photo.png", Some(320), Some(200), true));
        assert_eq!(embed_spec("photo.png", "A caption|320", true).label, "A caption");
        assert_eq!(embed_spec("photo.png", "A caption|320", true).width, Some(320));
    }

    #[test]
    fn spec_labels_and_limits() {
        assert_eq!(embed_spec("Assets/a.png", "", true).label, "a.png");
        assert_eq!(embed_spec("Assets/a.png", "Alt", false).label, "Alt");
        assert_eq!(embed_spec("dir/", "", true).label, "Attachment");
        assert_eq!(embed_spec("dir/", "300", true).label, "Image");
        assert_eq!(embed_spec("a.png", "0", true).width, Some(1));
        assert_eq!(embed_spec("a.png", "99999999999999999999", true).width, Some(4096));
        assert_eq!(embed_spec("a.png", "a|b|320x10", true), spec("a.png", "a|b", Some(320), Some(10), true));
        assert_eq!(embed_spec("a.png", "320x", true).width, None);
        assert_eq!(embed_spec("a.png", "320x", true).label, "320x");
        let reference = embed_spec("brain-block-ref:Note#^id", "Block reference", true);
        assert!(reference.reference);
        assert_eq!(reference.target, "Note#^id");
        assert_eq!(reference.label, "Block reference");
    }

    #[test]
    fn rewrites_only_the_size_of_an_embed() {
        // tests/media.test.ts
        let r = |s: &str, w: Option<f64>, h: Option<f64>| resize_embed_source(s, w, h);
        assert_eq!(r("![[photo.png]]", Some(320.), None).as_deref(), Some("![[photo.png|320]]"));
        assert_eq!(r("![[photo.png|640]]", Some(320.4), None).as_deref(), Some("![[photo.png|320]]"));
        assert_eq!(r("![[photo.png|640x400]]", Some(320.), Some(200.)).as_deref(), Some("![[photo.png|320x200]]"));
        assert_eq!(
            r("![[Drawing 2026-09-26 10.43.51#Frame 1]]", Some(480.), None).as_deref(),
            Some("![[Drawing 2026-09-26 10.43.51#Frame 1|480]]")
        );
        assert_eq!(r("![[photo.png|A caption]]", Some(320.), None).as_deref(), Some("![[photo.png|A caption|320]]"));
        assert_eq!(r("![[photo.png|A caption|640]]", None, None).as_deref(), Some("![[photo.png|A caption]]"));
        assert_eq!(r("![[photo.png|640]]", None, None).as_deref(), Some("![[photo.png]]"));
        assert_eq!(
            r("![Alt \\] text|640](Assets/photo (1).png)", Some(320.), None).as_deref(),
            Some("![Alt \\] text|320](Assets/photo (1).png)")
        );
        assert_eq!(r("![](https://example.com/a.png)", Some(200.), None).as_deref(), Some("![200](https://example.com/a.png)"));
        assert_eq!(r("![Ref][id]", Some(200.), None).as_deref(), Some("![Ref|200][id]"));
        assert_eq!(r("[[photo.png]]", Some(200.), None), None);
        // The size round-trips through the parser, alias included.
        let back = r("![[photo.png|A caption]]", Some(320.), None).unwrap();
        let inner = &back[3..back.len() - 2];
        let (target, label) = inner.split_once('|').unwrap();
        assert_eq!(embed_spec(target, label, true).label, "A caption");
        assert_eq!(embed_spec(target, label, true).width, Some(320));
        // Rounding and clamping as `Math.round` and the 1…4096 limit.
        assert_eq!(r("![[a.png]]", Some(10.5), Some(9999.)).as_deref(), Some("![[a.png|11x4096]]"));
        assert_eq!(r("![a\nb](x)", Some(10.), None), None);
    }

    #[test]
    fn resolves_relative_rooted_and_unique_paths() {
        // tests/markdown-compatibility.test.ts
        let paths = ["Papers/A.pdf", "Other/A.pdf", "Papers/B.pdf"];
        assert_eq!(resolve_embed_path(&paths, "Papers/Note.md", "A.pdf#page=2").unwrap(), "Papers/A.pdf");
        assert_eq!(resolve_embed_path(&paths, "Notes/Note.md", "/Other/A.pdf").unwrap(), "Other/A.pdf");
        assert_eq!(resolve_embed_path(&paths, "Note.md", "B.pdf").unwrap(), "Papers/B.pdf");
        assert!(resolve_embed_path(&paths, "Note.md", "A.pdf").unwrap_err().contains("Multiple"));
        assert_eq!(resolve_embed_path(&paths, "Papers/Sub/Note.md", "A.pdf").unwrap(), "Papers/A.pdf");
        assert!(resolve_embed_path(&paths, "Notes/Note.md", "./B.pdf").unwrap_err().contains("not found"));
        assert_eq!(resolve_embed_path(&paths, "Notes/Note.md", "#page=1").unwrap(), "Notes/Note.md");
        assert_eq!(resolve_embed_path(&paths, "Notes/Note.md", "../Papers/B.pdf").unwrap(), "Papers/B.pdf");
        assert!(resolve_embed_path(&paths, "Note.md", "../../B.pdf").is_err());
    }

    /// The indexed resolver answers as the scanning one.
    #[test]
    fn path_index_resolves_as_the_scan() {
        let paths = ["Papers/A.pdf", "Other/A.pdf", "Papers/B.pdf", "A.pdf.md", "Deep/Sub/C.md", "C.md", "Sub/C.md", "x/Draw.md", "Note.md"];
        let index = PathIndex::new(&paths);
        let notes = ["Note.md", "Papers/Note.md", "Papers/Sub/Note.md", "Deep/Sub/Note.md", "Notes/Note.md"];
        let targets = [
            "A.pdf", "A.pdf#page=2", "/Other/A.pdf", "B.pdf", "./B.pdf", "../Papers/B.pdf", "../../B.pdf", "#page=1", "C.md", "Sub/C.md", "Sub/C",
            "Draw", "Draw#frame", "x/Draw", "Missing.png", "A.pdf.md", "%E2%80%A6", "%ZZ", "Deep/Sub/C.md",
        ];
        for note in notes {
            for target in targets {
                assert_eq!(resolve_embed_path_in(&index, note, target), resolve_embed_path(&paths, note, target), "{note} {target}");
                assert_eq!(drawing_target_in(&index, note, target), drawing_target(&paths, note, target), "{note} {target}");
            }
        }
    }

    #[test]
    fn same_note_blocks() {
        // tests/markdown-compatibility.test.ts
        assert_eq!(same_note_block("%XX#^id", "Note.md"), None);
        assert_eq!(same_note_block("#^id", "Notes/Note.md").as_deref(), Some("id"));
        assert_eq!(same_note_block("Note#^id", "Notes/Note.md").as_deref(), Some("id"));
        assert_eq!(same_note_block("Other#^id", "Notes/Note.md"), None);
        assert_eq!(same_note_block("Note.md#^id", "Notes/Note.md").as_deref(), Some("id"));
        assert_eq!(same_note_block("/Notes/Note#^id", "Notes/Note.md").as_deref(), Some("id"));
        assert_eq!(same_note_block("./Note#^id", "Notes/Note.md").as_deref(), Some("id"));
        assert_eq!(same_note_block("#^bad id", "Notes/Note.md"), None);
    }

    #[test]
    fn media_types() {
        assert_eq!(media_type("Assets/photo (1).PNG"), Some(("image/png", MediaKind::Image)));
        assert_eq!(media_type("clip.mov"), Some(("video/quicktime", MediaKind::Video)));
        assert_eq!(media_type("song.flac"), Some(("audio/flac", MediaKind::Audio)));
        assert_eq!(media_type("Scores/Minuet.mxl"), Some(("application/vnd.recordare.musicxml", MediaKind::Score)));
        assert_eq!(media_type("note"), None);
        assert_eq!(media_type("image.png#x"), None);
    }

    #[test]
    fn load_plans() {
        let plan = |target: &str, wiki: bool| load_plan(&embed_spec(target, "", wiki), "Notes/Note.md");
        assert_eq!(plan("#^abc", true), LoadPlan::SameNoteBlock("abc".into()));
        assert_eq!(plan("Other#^abc", true), LoadPlan::Block { target: "Other#^abc".into() });
        assert_eq!(
            plan("https://example.com/a/b.png?x=1", false),
            LoadPlan::Web { url: "https://example.com/a/b.png?x=1".into(), kind: MediaKind::Image }
        );
        assert_eq!(
            plan("https://example.com/v.mp4", false),
            LoadPlan::Web { url: "https://example.com/v.mp4".into(), kind: MediaKind::Video }
        );
        assert_eq!(
            plan("https://user:pw@example.com/a.png", false),
            LoadPlan::Error("Use a media URL without embedded credentials.".into())
        );
        assert_eq!(plan("file:///tmp/a.png", false), LoadPlan::Error("Use a vault attachment or an http(s) image address.".into()));
        assert_eq!(plan("//host/a.png", false), LoadPlan::Error("Use a vault attachment or an http(s) image address.".into()));
        assert_eq!(plan("Paper.pdf#page=2", true), LoadPlan::Pdf);
        assert_eq!(plan("Assets/photo%201.png?v=2", false), LoadPlan::Attachment("Assets/photo 1.png".into()));
        assert_eq!(plan("photo%201.png", true), LoadPlan::Attachment("photo%201.png".into()));
        assert_eq!(plan("bad%E0.png", false), LoadPlan::Error("This attachment address is not valid.".into()));
    }

    #[test]
    fn attachments_resolve_like_the_vault_boundary() {
        // tests/media.test.ts: note-relative, vault-relative and unique bare names.
        let files = ["Notes/Note.md", "Assets/diagram.svg"];
        let is_file = |path: &str| files.contains(&path);
        let named = |name: &str| files.iter().filter(|f| f.ends_with(&format!("/{name}")) || **f == name).map(|f| f.to_string()).collect();
        for target in ["../Assets/diagram.svg", "Assets/diagram.svg", "diagram.svg"] {
            let (path, mime, _) = resolve_attachment("Notes/Note.md", target, is_file, named).unwrap();
            assert_eq!(path, "Assets/diagram.svg");
            assert_eq!(mime, "image/svg+xml");
        }
        let two = |_: &str| vec!["Assets/diagram.svg".to_owned(), "Other/diagram.svg".to_owned()];
        assert_eq!(resolve_attachment("Notes/Note.md", "diagram.svg", |_| false, two).unwrap_err().code, "AMBIGUOUS");
        assert_eq!(resolve_attachment("Notes/Note.md", "missing.png", is_file, named).unwrap_err().code, "NOT_FOUND");
        // Refuses hidden paths, escapes, protocols and unsupported content.
        for target in ["/tmp/file.png", "../../outside.png", ".private/image.png", "file:///tmp/image.png", "note.md", "page.html"] {
            let result = resolve_attachment("Notes/Note.md", target, |_| true, |_| Vec::new());
            assert!(result.is_err(), "{target}");
        }
        assert_eq!(
            resolve_attachment("Notes/Note.md", "Paper.pdf", is_file, named).unwrap_err().message,
            "PDF previews are not available yet."
        );
        assert_eq!(
            resolve_attachment("Notes/Note.md", "note", is_file, named).unwrap_err().message,
            "This attachment type is not supported yet."
        );
        assert_eq!(resolve_attachment("Note.txt", "a.png", is_file, named).unwrap_err().message, "Choose a Markdown note.");
    }

    #[test]
    fn posix_normalize_matches_node() {
        assert_eq!(posix_normalize("./a.png"), "a.png");
        assert_eq!(posix_normalize("Notes/../../a.png"), "../a.png");
        assert_eq!(posix_normalize("a//b/./c"), "a/b/c");
        assert_eq!(posix_normalize(""), ".");
        assert_eq!(posix_normalize("a/.."), ".");
    }

    #[test]
    fn image_boxes_follow_the_css() {
        let b = |n: (f32, f32), w, h| image_box(n, w, h, 700., 630.);
        // Natural size when it fits.
        assert_eq!(b((200., 100.), None, None), ImageBox { width: 200., height: 100., content: (0., 0., 200., 100.) });
        // Too wide: max-width, aspect kept.
        assert_eq!(b((1400., 700.), None, None).width, 700.);
        assert_eq!(b((1400., 700.), None, None).height, 350.);
        // Too tall: max-height, aspect kept.
        let tall = b((100., 1260.), None, None);
        assert_eq!((tall.width, tall.height), (50., 630.));
        // `|300`: width, height from the aspect ratio.
        let sized = b((200., 100.), Some(300), None);
        assert_eq!((sized.width, sized.height), (300., 150.));
        // `|300x300`: the box, with the picture contained and centred.
        let both = b((200., 100.), Some(300), Some(300));
        assert_eq!((both.width, both.height), (300., 300.));
        assert_eq!(both.content, (0., 75., 300., 150.));
        // A width over the column clamps to it; height follows the used width.
        let wide = b((200., 100.), Some(1000), None);
        assert_eq!((wide.width, wide.height), (700., 350.));
        // A width whose height overflows: height clamps alone (letterboxed).
        let clamped = b((100., 1000.), Some(100), None);
        assert_eq!((clamped.width, clamped.height), (100., 630.));
        assert_eq!(clamped.content.3, 630.);
    }

    #[test]
    fn block_content_drops_the_marker() {
        // tests/markdown-compatibility.test.ts
        let text = "Paragraph ^para\n\n- parent ^parent\n  - child ^child\n\n> Quoted\n\n^quote\n\n```\nignored ^code\n```\n\nEscaped \\^literal";
        let tree = markdown::parse(text);
        let ids: Vec<_> = identified_blocks(text, &tree).into_iter().map(|b| b.id).collect();
        assert_eq!(ids, ["para", "parent", "child", "quote"]);
        assert_eq!(block_content(text, "parent", &tree).as_deref(), Some("- parent \n  - child ^child"));
        assert_eq!(block_content(text, "quote", &tree).as_deref(), Some("> Quoted"));
        assert_eq!(block_content(text, "para", &tree).as_deref(), Some("Paragraph"));
        assert_eq!(block_content(text, "missing", &tree), None);
    }

    #[test]
    fn drawings() {
        let content = "---\ndrawing: v1\n---\n%%\n## Drawing text\nHello\n\n```drawing\n{\"version\":1,\"bounds\":[10,20,300.456,150],\"frames\":{\"Frame 1\":[0,0,200,100]},\"shapes\":[\n{\"id\":\"a\"}\n]}\n```\n%%\n";
        assert!(is_drawing(content));
        assert!(!is_drawing("# Note\n"));
        let summary = drawing_summary(content).unwrap();
        assert_eq!((summary.width, summary.height), (300.46, 150.));
        assert_eq!(summary.frames, vec![("Frame 1".to_owned(), 200., 100.)]);
        let info = drawing_info("Drawing.md", "abc", &summary, None);
        assert_eq!(drawing_display_size(&info, None), (332., 182.));
        assert_eq!(drawing_display_size(&info, Some(166)), (166., 91.));
        let frame = drawing_info("Drawing.md", "abc", &summary, Some("Frame 1"));
        assert_eq!(drawing_display_size(&frame, None), (200., 100.));
        assert_eq!(drawing_preview_tier(332., 2.), 960);
        assert_eq!(drawing_preview_tier(1000., 2.), 1920);
        assert_eq!(drawing_preview_tier(200., 1.), 480);
        assert_eq!(drawing_preview_key("abc", 960, None), "abc-d9-960");
        // FNV-1a of "Frame 1", as `frameHash` computes it.
        assert_eq!(drawing_preview_key("abc", 480, Some("Frame 1")), format!("abc-d9-480-f{}", frame_hash("Frame 1")));
        // Values from the TypeScript `frameHash`.
        assert_eq!(frame_hash(""), "ztntfp");
        assert_eq!(frame_hash("Frame 1"), "1wwbq8p");
        assert_eq!(frame_hash("日本"), "qmsg4k");
        assert_eq!(drawing_preview_file("abcdef"), "ab/abcdef.png");
        let paths = ["Drawings/Drawing 2026-09-26 10.43.51.md", "Notes/Note.md"];
        assert_eq!(
            drawing_target(&paths, "Notes/Note.md", "Drawing 2026-09-26 10.43.51#Frame 1"),
            Some(("Drawings/Drawing 2026-09-26 10.43.51.md".into(), Some("Frame 1".into())))
        );
        assert_eq!(drawing_target(&paths, "Notes/Note.md", "Note#^id"), None);
    }

    #[test]
    fn sizes_artboard_embeds_from_their_header() {
        let board = "---\nartboard: v1\n---\n%%\n## Artboard text\nImage: Sky\n\n```artboard\n{\"version\":1,\"bounds\":[-10,5,640.456,480],\"items\":[\n{\"id\":\"a\"}\n]}\n```\n%%\n";
        let summary = drawing_summary(board).unwrap();
        assert_eq!((summary.width, summary.height, summary.frames.len()), (640.46, 480., 0));
        let info = drawing_info("Artboards/Board.md", "abc", &summary, Some("Frame"));
        assert_eq!(info.frame, None);
        assert_eq!(drawing_display_size(&info, None), (672., 512.));
        // An empty board, a board without data, and an ordinary note.
        assert_eq!(drawing_summary("---\nartboard: v1\n---\n```artboard\n{\"version\":1,\"items\":[]}\n```\n").unwrap().width, 0.);
        assert_eq!(drawing_summary("---\nartboard: v1\n---\nText\n"), Some(DrawingSummary::default()));
        assert_eq!(drawing_summary("---\nlibrary: v1\n---\n"), None);
        assert_eq!(drawing_summary("# Note\n```artboard\n{\"bounds\":[0,0,1,1],\"items\":[]}\n```\n"), None);
    }

    #[test]
    fn reads_pdf_fragments_as_pdf_embed_does() {
        let request = |fragment: &str, width: Option<u32>| pdf_request(fragment, width);
        assert_eq!(pdf_fragment("paper.pdf#page=3&rect=1,2,3,4"), "page=3&rect=1,2,3,4");
        assert_eq!(request("page=3", None), Ok(PdfRequest { page: 3, rect: None, width: 640. }));
        assert_eq!(request("", None).unwrap().page, 1);
        assert_eq!(request("page=0", None).unwrap().page, 1);
        assert_eq!(request("page=2.5", None).unwrap().page, 1);
        assert_eq!(request("page=%32", None).unwrap().page, 2);
        assert_eq!(request("page=1&rect=1,2,3,4", None).unwrap().rect, Some([1., 2., 3., 4.]));
        assert_eq!(request("page=1&rect= 1, 2 ,3,4e0", None).unwrap().rect, Some([1., 2., 3., 4.]));
        assert_eq!(request("rect=1,2,3", None), Err("Invalid PDF region."));
        assert_eq!(request("rect=3,2,1,4", None), Err("Invalid PDF region."));
        assert_eq!(request("rect=1,,3,4", None), Err("Invalid PDF region."));
        assert_eq!(request("rect=a,2,3,4", None), Err("Invalid PDF region."));
        assert_eq!(request("width=240", None).unwrap().width, 240.);
        assert_eq!(request("width=10", None).unwrap().width, 32.);
        assert_eq!(request("width=-5", None).unwrap().width, 640.);
        assert_eq!(request("width=240", Some(300)).unwrap().width, 300.);
        assert_eq!(request("", Some(4000)).unwrap().width, 1600.);
        assert!(js_number("inf").is_nan());
        assert_eq!(js_number("0x10"), 16.);
        assert_eq!(js_number("-Infinity"), f64::NEG_INFINITY);
        assert!(js_number("1.2.3").is_nan());
    }

    #[test]
    fn crops_pdf_regions_as_pdf_js_viewports_do() {
        let letter = [0., 0., 612., 792.];
        assert_eq!(pdf_viewport(letter, 0, 1.), ([1., 0., 0., -1., 0., 792.], 612., 792.));
        assert_eq!(pdf_viewport(letter, 90, 1.), ([0., 1., 1., 0., 0., 0.], 792., 612.));
        assert_eq!(pdf_viewport(letter, 180, 2.), ([-2., 0., 0., 2., 1224., 0.], 1224., 1584.));
        assert_eq!(pdf_viewport(letter, -90, 1.).0, pdf_viewport(letter, 270, 1.).0);
        let region = PdfRequest { page: 1, rect: Some([60., 370., 500., 650.]), width: 300. };
        let crop = pdf_crop(letter, 0, &region, 2.).unwrap();
        assert_eq!((crop.x, crop.y, crop.w, crop.h), (60., 142., 440., 280.));
        assert_eq!(crop.canvas, (600, 382));
        assert!((crop.height - 190.909).abs() < 0.001);
        // A whole page at 640: two million pixels at most.
        let page = pdf_crop(letter, 0, &PdfRequest { page: 1, rect: None, width: 640. }, 2.).unwrap();
        assert_eq!(page.canvas, (1244, 1609));
        assert!((page.scale - (2_000_000f64 / (612. * 792.)).sqrt()).abs() < 1e-9);
        let outside = PdfRequest { page: 1, rect: Some([900., 900., 950., 950.]), width: 640. };
        assert_eq!(pdf_crop(letter, 0, &outside, 1.), Err("PDF region is outside the page."));
        // An offset crop box.
        let offset = pdf_crop([100., 100., 300., 400.], 0, &PdfRequest { page: 1, rect: Some([150., 150., 250., 350.]), width: 100. }, 1.).unwrap();
        assert_eq!((offset.x, offset.y, offset.w, offset.h), (50., 50., 100., 200.));
    }

    #[test]
    fn darkens_pdf_pixels_like_the_css_filter() {
        // White paper becomes #131313; black ink becomes a light grey.
        let mut pixels = [255, 255, 255, 255, 0, 0, 0, 255];
        pdf_filter(&mut pixels);
        assert_eq!(pixels, [19, 19, 19, 255, 210, 210, 210, 255]);
    }
}
