//! The vault's file catalog: every visible file and folder, with a stat
//! stamp each, as `scanVault` lists them (`electron/vault-files.ts`).
//!
//! - **Visible:** no path component starts with `.` or is `node_modules`
//!   (`hidden`), and symbolic links are skipped, never followed (the walk's
//!   `entry.isSymbolicLink()`; `safePath` refuses them too).
//! - **Notes** are files ending in `.md`, in any case, of at most 5 MB
//!   (`readNote`'s `LIMIT`); larger ones stay in the catalog as files, as
//!   they stay in Electron's `linkPaths`.
//! - **Stamps** are Electron's `dev:ino:size:mtime:ctime:birthtime`, in
//!   nanoseconds where the system has them. `ctime` changes with every
//!   write and rename, so a stamp that matches means unchanged bytes.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::UNIX_EPOCH;

/// `readNote`'s limit: larger notes aren't read.
pub const NOTE_LIMIT: u64 = 5 * 1024 * 1024;

/// A file's identity and version, from `lstat`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Stamp {
    pub size: u64,
    /// Nanoseconds since the epoch.
    pub modified: i64,
    pub changed: i64,
    pub created: i64,
    pub inode: u64,
    pub device: u64,
}

impl Stamp {
    pub fn of(meta: &std::fs::Metadata) -> Stamp {
        let nanos = |time: std::io::Result<std::time::SystemTime>| {
            time.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as i64)
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            Stamp {
                size: meta.len(),
                modified: meta.mtime() * 1_000_000_000 + meta.mtime_nsec(),
                changed: meta.ctime() * 1_000_000_000 + meta.ctime_nsec(),
                created: nanos(meta.created()),
                inode: meta.ino(),
                device: meta.dev(),
            }
        }
        #[cfg(not(unix))]
        {
            Stamp {
                size: meta.len(),
                modified: nanos(meta.modified()),
                changed: nanos(meta.modified()),
                created: nanos(meta.created()),
                inode: 0,
                device: 0,
            }
        }
    }

    /// `mtimeMs`.
    pub fn modified_ms(&self) -> f64 {
        self.modified as f64 / 1e6
    }

    /// `birthtimeMs`.
    pub fn created_ms(&self) -> f64 {
        self.created as f64 / 1e6
    }
}

/// One visible file or folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    /// Vault-relative, `/`-separated.
    pub path: String,
    pub folder: bool,
    pub stamp: Stamp,
}

impl FileEntry {
    /// A Markdown note the index reads (`readNote` accepts it).
    pub fn is_note(&self) -> bool {
        !self.folder && is_markdown(&self.path) && self.stamp.size <= NOTE_LIMIT
    }

    pub fn name(&self) -> &str {
        base_name(&self.path)
    }
}

/// `hidden(name)`: dot names and `node_modules`.
pub fn hidden(name: &str) -> bool {
    name.starts_with('.') || name == "node_modules"
}

/// A vault-relative path with no hidden component (`visibleLinkPath`).
pub fn visible(relative: &str) -> bool {
    !relative.is_empty() && !relative.split('/').any(|part| part.is_empty() || hidden(part))
}

/// `/\.md$/i`.
pub fn is_markdown(path: &str) -> bool {
    path.len() >= 3 && path.is_char_boundary(path.len() - 3) && path[path.len() - 3..].eq_ignore_ascii_case(".md")
}

/// Whether `path` ends with `.ext` (`ext` lowercase, without the dot), in any case.
pub fn has_extension(path: &str, ext: &str) -> bool {
    let n = ext.len() + 1;
    path.len() > n
        && path.is_char_boundary(path.len() - n)
        && path.as_bytes()[path.len() - n] == b'.'
        && path[path.len() - ext.len()..].eq_ignore_ascii_case(ext)
}

pub fn base_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `path.basename(relative, path.extname(relative))`: a note's title.
pub fn title_of(path: &str) -> String {
    let name = base_name(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[..dot].to_owned(),
        _ => name.to_owned(),
    }
}

pub fn parent_of(path: &str) -> &str {
    path.rfind('/').map_or("", |slash| &path[..slash])
}

/// The catalog: entries by path, in path order. Entries are shared, so a
/// copy (the index changes a copy while views read the last) costs a
/// pointer per entry, not two strings.
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    entries: BTreeMap<Arc<str>, Arc<FileEntry>>,
    /// File names to their paths, built when first asked for.
    names: OnceLock<Arc<HashMap<String, Vec<String>>>>,
    /// What changed since [`Catalog::record`], when recording.
    edits: Option<HashMap<Arc<str>, (Option<Arc<FileEntry>>, Option<Arc<FileEntry>>)>>,
}

/// One entry's change while recording: what it was and what it is.
pub type Edit = (Option<Arc<FileEntry>>, Option<Arc<FileEntry>>);

impl Catalog {
    pub fn new(entries: impl IntoIterator<Item = FileEntry>) -> Catalog {
        Catalog {
            entries: entries.into_iter().map(|e| (Arc::from(e.path.as_str()), Arc::new(e))).collect(),
            names: OnceLock::new(),
            edits: None,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, path: &str) -> Option<&FileEntry> {
        self.entries.get(path).map(|e| &**e)
    }

    pub fn contains(&self, path: &str) -> bool {
        self.entries.contains_key(path)
    }

    pub fn is_file(&self, path: &str) -> bool {
        self.get(path).is_some_and(|e| !e.folder)
    }

    pub fn is_folder(&self, path: &str) -> bool {
        self.get(path).is_some_and(|e| e.folder)
    }

    pub fn is_note(&self, path: &str) -> bool {
        self.get(path).is_some_and(FileEntry::is_note)
    }

    /// Every entry, in path order.
    pub fn entries(&self) -> impl Iterator<Item = &FileEntry> {
        self.entries.values().map(|e| &**e)
    }

    pub fn files(&self) -> impl Iterator<Item = &FileEntry> {
        self.entries().filter(|e| !e.folder)
    }

    pub fn folders(&self) -> impl Iterator<Item = &FileEntry> {
        self.entries().filter(|e| e.folder)
    }

    pub fn notes(&self) -> impl Iterator<Item = &FileEntry> {
        self.entries().filter(|e| e.is_note())
    }

    /// Files ending in `.ext` (lowercase, without the dot), in path order.
    pub fn with_extension<'a>(&'a self, ext: &'a str) -> impl Iterator<Item = &'a FileEntry> + 'a {
        self.files().filter(move |e| has_extension(&e.path, ext))
    }

    /// Entries at or below `folder` (`""`: all).
    pub fn below<'a>(&'a self, folder: &'a str) -> impl Iterator<Item = &'a FileEntry> + 'a {
        let prefix = if folder.is_empty() { String::new() } else { format!("{folder}/") };
        self.entries
            .range::<str, _>((std::ops::Bound::Included(prefix.as_str()), std::ops::Bound::Unbounded))
            .take_while(move |(path, _)| path.starts_with(&prefix))
            .map(|(_, e)| &**e)
    }

    /// Visible files called exactly `name`, anywhere (attachments and
    /// bare file-name links).
    pub fn named(&self, name: &str) -> &[String] {
        let names = self.names.get_or_init(|| {
            let mut names: HashMap<String, Vec<String>> = HashMap::new();
            for entry in self.files() {
                names.entry(entry.name().to_owned()).or_default().push(entry.path.clone());
            }
            Arc::new(names)
        });
        names.get(name).map_or(&[], Vec::as_slice)
    }

    /// Paths of every file and folder (`linkPaths`) and of the folders.
    pub fn link_paths(&self) -> (Vec<String>, Vec<String>) {
        let mut files = Vec::with_capacity(self.entries.len());
        let mut folders = Vec::new();
        for entry in self.entries() {
            files.push(entry.path.clone());
            if entry.folder {
                folders.push(entry.path.clone());
            }
        }
        (files, folders)
    }

    /// Starts recording what changes ([`Catalog::take_edits`]).
    pub fn record(&mut self) {
        self.edits = Some(HashMap::new());
    }

    /// What changed since [`Catalog::record`], by path, and stops recording.
    pub fn take_edits(&mut self) -> Option<HashMap<Arc<str>, Edit>> {
        self.edits.take()
    }

    fn note_edit(&mut self, key: &Arc<str>, old: Option<Arc<FileEntry>>, new: Option<Arc<FileEntry>>) {
        if let Some(edits) = &mut self.edits {
            edits.entry(key.clone()).and_modify(|edit| edit.1 = new.clone()).or_insert((old, new));
        }
    }

    /// Adds or replaces an entry; whether the catalog's structure (its
    /// paths and kinds) changed.
    pub fn insert(&mut self, entry: FileEntry) -> bool {
        let structural = self.get(&entry.path).is_none_or(|old| old.folder != entry.folder);
        if structural {
            self.names = OnceLock::new();
        }
        let key: Arc<str> = Arc::from(entry.path.as_str());
        let entry = Arc::new(entry);
        let old = self.entries.insert(key.clone(), entry.clone());
        self.note_edit(&key, old, Some(entry));
        structural
    }

    /// Removes `path` and everything below it; the removed entries.
    pub fn remove_tree(&mut self, path: &str) -> Vec<FileEntry> {
        let prefix = format!("{path}/");
        let mut keys: Vec<Arc<str>> = self.entries.get_key_value(path).map(|(k, _)| k.clone()).into_iter().collect();
        keys.extend(
            self.entries
                .range::<str, _>((std::ops::Bound::Included(prefix.as_str()), std::ops::Bound::Unbounded))
                .take_while(|(p, _)| p.starts_with(&prefix))
                .map(|(p, _)| p.clone()),
        );
        let mut removed = Vec::new();
        for key in keys {
            if let Some(entry) = self.entries.remove(&key) {
                self.note_edit(&key, Some(entry.clone()), None);
                removed.push((*entry).clone());
            }
        }
        if !removed.is_empty() {
            self.names = OnceLock::new();
        }
        removed
    }
}

/// Every visible entry below `root` (vault-relative paths), or below its
/// folder `under`, which is included. Unreadable folders are skipped.
pub fn walk(root: &Path, under: &str) -> Vec<FileEntry> {
    let mut out = Vec::new();
    if !under.is_empty() {
        match stat(root, under) {
            Some(entry) if entry.folder => out.push(entry),
            Some(entry) => return vec![entry],
            None => return out,
        }
    }
    let mut stack = vec![under.to_owned()];
    while let Some(dir) = stack.pop() {
        let Ok(items) = std::fs::read_dir(if dir.is_empty() { root.to_path_buf() } else { root.join(&dir) }) else { continue };
        for item in items.flatten() {
            let Some(name) = item.file_name().to_str().map(str::to_owned) else { continue };
            if hidden(&name) {
                continue;
            }
            let Ok(kind) = item.file_type() else { continue };
            if kind.is_symlink() || !(kind.is_dir() || kind.is_file()) {
                continue;
            }
            // `DirEntry::metadata` doesn't follow links.
            let Ok(meta) = item.metadata() else { continue };
            let path = if dir.is_empty() { name } else { format!("{dir}/{name}") };
            if kind.is_dir() {
                stack.push(path.clone());
            }
            out.push(FileEntry { path, folder: kind.is_dir(), stamp: Stamp::of(&meta) });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// One path as the catalog would hold it: `None` when it's missing,
/// hidden, a symbolic link (or below one), or neither a file nor a folder.
pub fn stat(root: &Path, relative: &str) -> Option<FileEntry> {
    if !visible(relative) || relative.contains('\\') {
        return None;
    }
    let mut current = root.to_path_buf();
    let mut meta = None;
    for part in relative.split('/') {
        if part == "." || part == ".." {
            return None;
        }
        current.push(part);
        let m = std::fs::symlink_metadata(&current).ok()?;
        if m.file_type().is_symlink() {
            return None;
        }
        meta = Some(m);
    }
    let meta = meta?;
    if !(meta.is_dir() || meta.is_file()) {
        return None;
    }
    Some(FileEntry { path: relative.to_owned(), folder: meta.is_dir(), stamp: Stamp::of(&meta) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_visible_entries_without_following_links() {
        let root = std::env::temp_dir().join(format!("vault-index-walk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("A/node_modules/x")).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("B")).unwrap();
        std::fs::write(root.join("A/Note.MD"), "x").unwrap();
        std::fs::write(root.join("A/node_modules/x/Skip.md"), "x").unwrap();
        std::fs::write(root.join(".git/Skip.md"), "x").unwrap();
        std::fs::write(root.join("A/.DS_Store"), "x").unwrap();
        std::fs::write(root.join("B/Book.pdf"), "x").unwrap();
        std::os::unix::fs::symlink(root.join("A"), root.join("Link")).unwrap();
        std::os::unix::fs::symlink(root.join("A/Note.MD"), root.join("B/Linked.md")).unwrap();
        let catalog = Catalog::new(walk(&root, ""));
        let paths: Vec<(&str, bool)> = catalog.entries().map(|e| (e.path.as_str(), e.folder)).collect();
        assert_eq!(paths, [("A", true), ("A/Note.MD", false), ("B", true), ("B/Book.pdf", false)]);
        assert!(catalog.is_note("A/Note.MD"), "`.md` in any case");
        assert_eq!(catalog.named("Book.pdf"), ["B/Book.pdf"]);
        assert_eq!(catalog.with_extension("pdf").count(), 1);
        assert_eq!(stat(&root, "Link/Note.MD"), None, "below a link");
        assert_eq!(stat(&root, "A/node_modules/x/Skip.md"), None, "hidden");
        assert!(stat(&root, "A/Note.MD").is_some());
        assert_eq!(walk(&root, "A").len(), 2);
        let mut catalog = catalog;
        assert_eq!(catalog.remove_tree("A").len(), 2);
        assert!(catalog.named("Note.MD").is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn stamps_change_with_every_write() {
        let root = std::env::temp_dir().join(format!("vault-index-stamp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.md"), "one").unwrap();
        let first = stat(&root, "a.md").unwrap().stamp;
        // Same length, same second: the nanosecond ctime still moves.
        std::fs::write(root.join("a.md"), "two").unwrap();
        let second = stat(&root, "a.md").unwrap().stamp;
        assert_ne!(first, second);
        assert_eq!(first.size, second.size);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn extensions_and_titles() {
        assert!(has_extension("a/B.PDF", "pdf") && !has_extension("pdf", "pdf") && !has_extension("a.xpdf", "pdf"));
        assert!(is_markdown("x.Md") && !is_markdown("md"));
        assert_eq!(title_of("a/b.c.md"), "b.c");
        assert!(!visible("a/.b/c") && !visible("") && visible("a/b"));
    }
}
