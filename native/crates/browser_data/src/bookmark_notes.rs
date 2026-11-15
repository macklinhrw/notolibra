//! Web bookmarks as notes: the vault is where bookmarks live.
//!
//! - **A bookmark is a note** with a web address in its `url` property:
//!
//!   ```markdown
//!   ---
//!   url: "https://www.rust-lang.org/"
//!   date: "2026-10-18"
//!   tags:
//!     - lang
//!   ---
//!   ```
//!
//!   The page's title is the file name; the body is the user's (empty when
//!   the star makes it). Notes the app makes go in the bookmarks folder
//!   (`webBookmarksFolder` in the vault's settings, `Web bookmarks` by
//!   default), with vault folders for bookmark folders.
//! - **Any note counts, wherever it is.** A note with a web `url` property,
//!   or a web `source` property (the Feeds applet's saved articles, Obsidian
//!   Web Clipper's notes), stars its page: a note written about a page is a
//!   bookmark of it. `source` counts only when it is an `http(s)` address,
//!   since vaults also use it for things like `source: "[[Book]]"`.
//! - **[`BookmarkIndex`]** is derived from the vault and never stored: for
//!   each note with an address, the address, title, tags and date, with a
//!   lookup by normalized address (`url::normalize`). It is fed note
//!   changes (paths added, changed, removed) by whatever watches the vault,
//!   and reads only those notes' first 64 KB (frontmatter comes first).
//!   Renames, moves and deletions, in the app or in Finder, arrive that way;
//!   the app's own writes update it directly ([`BookmarkIndex::refresh_paths`]).
//! - **Writing** ([`write_note`]): a collision-safe file name from the
//!   title, created with `create_new` so nothing is ever overwritten.

use crate::url::{is_web, normalize};
use note_model::frontmatter::{PropertyValue, add_property, inspect_frontmatter, json_string, update_property};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// The folder bookmarks go in when the vault's settings don't name one.
pub const DEFAULT_FOLDER: &str = "Web bookmarks";

/// The vault settings key for the folder.
pub const FOLDER_SETTING: &str = "webBookmarksFolder";

/// How much of a note is read for its properties.
const READ_LIMIT: u64 = 64 * 1024;

/// The vault's bookmarks folder (vault-relative, no surrounding slashes):
/// the settings note's `webBookmarksFolder`, else [`DEFAULT_FOLDER`].
pub fn bookmarks_folder(root: &Path) -> String {
    let text = std::fs::read_to_string(root.join(".second-brain/settings.md")).unwrap_or_default();
    let header = inspect_frontmatter(&text);
    match header.properties().iter().find(|p| p.name == FOLDER_SETTING).map(|p| &p.value) {
        Some(PropertyValue::Text(folder)) if !folder.trim().trim_matches('/').is_empty() => folder.trim().trim_matches('/').to_owned(),
        _ => DEFAULT_FOLDER.to_owned(),
    }
}

/// One bookmark note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookmarkNote {
    /// Vault-relative, with `/`.
    pub path: String,
    /// The file name without `.md`.
    pub title: String,
    pub url: String,
    pub tags: Vec<String>,
    /// The note's `date` property (`YYYY-MM-DD…`), if any.
    pub date: Option<String>,
}

impl BookmarkNote {
    /// The folder holding it (vault-relative; `""` is the root).
    pub fn folder(&self) -> &str {
        self.path.rsplit_once('/').map_or("", |(folder, _)| folder)
    }

    /// When it was bookmarked, from `date` (ms since the epoch, local
    /// midnight read as UTC; 0 if none).
    pub fn added_ms(&self) -> i64 {
        let Some(date) = &self.date else { return 0 };
        let day = date.get(..10).unwrap_or(date);
        let mut parts = day.split('-').map(|p| p.parse::<i64>().ok());
        let (Some(Some(y)), Some(Some(m)), Some(Some(d))) = (parts.next(), parts.next(), parts.next()) else { return 0 };
        // Days from the civil date (Howard Hinnant's algorithm).
        let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * m + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        (era * 146_097 + doe - 719_468) * 86_400_000
    }
}

/// Reads a note's bookmark properties from its text.
pub fn parse_note(path: &str, text: &str) -> Option<BookmarkNote> {
    let header = inspect_frontmatter(text);
    let properties = header.properties();
    let text_of = |name: &str| {
        properties.iter().find(|p| p.name.eq_ignore_ascii_case(name)).and_then(|p| match &p.value {
            PropertyValue::Text(text) => Some(text.trim().to_owned()),
            PropertyValue::List(items) => items.first().map(|t| t.trim().to_owned()),
            _ => None,
        })
    };
    let url = text_of("url").filter(|u| is_web(u)).or_else(|| text_of("source").filter(|u| is_web(u)))?;
    let tags = match properties.iter().find(|p| p.name == "tags").map(|p| &p.value) {
        Some(PropertyValue::List(items)) => {
            items.iter().map(|t| t.trim().trim_start_matches('#').to_owned()).filter(|t| !t.is_empty()).collect()
        }
        Some(PropertyValue::Text(text)) => {
            text.split([',', ' ']).map(|t| t.trim().trim_start_matches('#').to_owned()).filter(|t| !t.is_empty()).collect()
        }
        _ => Vec::new(),
    };
    let file = path.rsplit('/').next().unwrap_or(path);
    let title = file.strip_suffix(".md").or_else(|| file.strip_suffix(".MD")).unwrap_or(file).to_owned();
    Some(BookmarkNote { path: path.to_owned(), title, url, tags, date: text_of("date") })
}

/// A file name for a page title: filename punctuation and the characters
/// that break `[[links]]` (`# ^ [ ] |`) removed, spaces collapsed, no
/// leading dot, at most 100 characters (cut at a word). Empty titles take
/// the page's host.
pub fn file_title(title: &str, url: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '#' | '^' | '[' | ']') || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let mut name = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    name = name.trim_start_matches('.').trim().to_owned();
    if name.chars().count() > 100 {
        let cut: String = name.chars().take(100).collect();
        name = match cut.rfind(' ') {
            Some(space) if space > 40 => cut[..space].to_owned(),
            _ => cut,
        };
        name = name.trim_end_matches([' ', '.', ',', '-', '–', '—']).to_owned();
    }
    if name.is_empty() {
        name = crate::url::host(url).trim_start_matches("www.").to_owned();
    }
    if name.is_empty() { "Bookmark".into() } else { name }
}

/// A folder name for a bookmark folder's title (as [`file_title`]).
pub fn folder_name(title: &str) -> String {
    let name = file_title(title, "");
    if name == "Bookmark" && title.trim().is_empty() { "Folder".into() } else { name }
}

/// What a new bookmark note holds.
#[derive(Clone, Debug, Default)]
pub struct NewNote<'a> {
    pub title: &'a str,
    pub url: &'a str,
    pub tags: &'a [String],
    /// `YYYY-MM-DD`.
    pub date: &'a str,
    /// The new-note `related` link to that day's daily note (`[[2026-10-18]]`),
    /// for notes made by hand; imports leave it out.
    pub related: Option<&'a str>,
}

/// The tag every bookmark note the app makes starts with, first in `tags`
/// (as unique notes carry `unique-note`). Kebab-case like it, and not
/// `bookmark`, which a book's bookmarks note could mean.
pub const TAG: &str = "web-bookmark";

/// `tags` with [`TAG`] first (once).
pub fn tagged(tags: &[String]) -> Vec<String> {
    std::iter::once(TAG.to_owned()).chain(tags.iter().filter(|t| t.as_str() != TAG).cloned()).collect()
}

/// A note's text with [`TAG`] added to its `tags` (first), or `None` when
/// it has it already. Every other byte is kept.
pub fn add_tag(text: &str) -> Option<Result<String, String>> {
    let note = parse_note("", text)?;
    if note.tags.iter().any(|t| t == TAG) {
        return None;
    }
    Some(set_tags(text, &tagged(&note.tags)))
}

/// The note's text.
pub fn note_text(note: &NewNote<'_>) -> String {
    let mut out = String::from("---\n");
    out.push_str(&format!("url: {}\n", json_string(note.url)));
    out.push_str(&format!("date: {}\n", json_string(note.date)));
    out.push_str("tags:\n");
    for tag in tagged(note.tags) {
        out.push_str(&format!("  - {}\n", json_string(&tag)));
    }
    if let Some(related) = note.related {
        out.push_str("aliases: []\nrelated:\n");
        out.push_str(&format!("  - {}\n", json_string(related)));
    }
    out.push_str("---\n");
    out
}

/// Writes a new bookmark note in `folder` (vault-relative, created if
/// missing), named after the title: `Title.md`, else `Title 2.md`, … Never
/// overwrites. Returns its vault-relative path.
pub fn write_note(root: &Path, folder: &str, note: &NewNote<'_>) -> std::io::Result<String> {
    use std::io::Write as _;
    let folder = folder.trim_matches('/');
    let dir = if folder.is_empty() { root.to_owned() } else { root.join(folder) };
    std::fs::create_dir_all(&dir)?;
    let base = file_title(note.title, note.url);
    let text = note_text(note);
    for n in 1..10_000 {
        let name = if n == 1 { format!("{base}.md") } else { format!("{base} {n}.md") };
        match std::fs::OpenOptions::new().write(true).create_new(true).open(dir.join(&name)) {
            Ok(mut file) => {
                file.write_all(text.as_bytes())?;
                return Ok(if folder.is_empty() { name } else { format!("{folder}/{name}") });
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::other("too many notes with this title"))
}

/// Replaces (or adds) a note's `tags`, keeping every other byte.
pub fn set_tags(text: &str, tags: &[String]) -> Result<String, String> {
    let value = PropertyValue::List(tags.to_vec());
    let has = inspect_frontmatter(text).properties().iter().any(|p| p.name == "tags");
    let result = if has { update_property(text, "tags", &value) } else { add_property(text, "tags", &value) };
    result.map_err(str::to_owned)
}

#[derive(Default)]
struct State {
    /// Bookmark notes by path.
    notes: HashMap<String, BookmarkNote>,
    /// Normalized address → paths.
    by_url: HashMap<String, BTreeSet<String>>,
    /// Notes the app wrote or moved itself that the feeder hasn't reported
    /// yet: if one goes before it does (moved again, deleted), the feeder
    /// never knew it to report it gone, so [`BookmarkIndex::check_unreported`]
    /// looks.
    unreported: BTreeSet<String>,
    ready: bool,
}

impl State {
    fn remove(&mut self, path: &str) -> bool {
        let Some(bookmark) = self.notes.remove(path) else { return false };
        let key = normalize(&bookmark.url);
        if let Some(paths) = self.by_url.get_mut(&key) {
            paths.remove(path);
            if paths.is_empty() {
                self.by_url.remove(&key);
            }
        }
        true
    }

    /// Sets a path's bookmark (None: not a bookmark); whether it changed.
    fn set(&mut self, path: &str, bookmark: Option<BookmarkNote>) -> bool {
        if self.notes.get(path) == bookmark.as_ref() {
            return false;
        }
        self.remove(path);
        if let Some(bookmark) = bookmark {
            self.by_url.entry(normalize(&bookmark.url)).or_default().insert(path.to_owned());
            self.notes.insert(path.to_owned(), bookmark);
        }
        true
    }
}

/// The vault's bookmark notes (module docs). Shared between threads.
///
/// It never walks the vault. Whoever watches the vault (today the app's
/// shared reference index, which already stats every note on its walk)
/// tells it which notes changed or went with [`BookmarkIndex::notes_changed`],
/// and it reads just those notes' heads. The app's own writes (the star,
/// an import) call it directly, so they show at once.
pub struct BookmarkIndex {
    root: PathBuf,
    state: Mutex<State>,
    revision: AtomicU64,
}

fn read_head(path: &Path) -> Option<String> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.by_ref().take(READ_LIMIT).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

impl BookmarkIndex {
    pub fn new(root: impl Into<PathBuf>) -> BookmarkIndex {
        BookmarkIndex { root: root.into(), state: Mutex::new(State::default()), revision: AtomicU64::new(0) }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Whether the vault's notes have all been seen once ([`Self::set_ready`]).
    pub fn ready(&self) -> bool {
        self.state.lock().unwrap().ready
    }

    /// The feeder has reported every note once.
    pub fn set_ready(&self) {
        let first = !std::mem::replace(&mut self.state.lock().unwrap().ready, true);
        if first {
            self.revision.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Counts changes to the bookmarks seen.
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }

    /// The feeder's report: notes (vault-relative paths) that were added or
    /// changed, and notes that went (deleted, or moved away: a move is the
    /// old path gone and the new one added). Each changed note's first
    /// 64 KB is read; non-Markdown paths are ignored. Returns whether any
    /// bookmark changed.
    pub fn notes_changed(&self, changed: &[String], removed: &[String]) -> bool {
        {
            let mut state = self.state.lock().unwrap();
            for path in changed.iter().chain(removed) {
                state.unreported.remove(path);
            }
        }
        let any = self.apply(changed, removed);
        self.check_unreported() || any
    }

    /// [`Self::notes_changed`] with each changed note's bookmark already
    /// read (the vault index keeps every note's frontmatter, which
    /// [`parse_note`] reads), so nothing is read from disk.
    pub fn notes_parsed(&self, changed: &[(String, Option<BookmarkNote>)], removed: &[String]) -> bool {
        let mut any = false;
        {
            let mut state = self.state.lock().unwrap();
            for (path, bookmark) in changed {
                state.unreported.remove(path);
                any |= state.set(path, bookmark.clone());
            }
            for path in removed {
                state.unreported.remove(path);
                any |= state.remove(path);
            }
        }
        if any {
            self.revision.fetch_add(1, Ordering::Relaxed);
        }
        self.check_unreported() || any
    }

    /// Drops notes the app wrote itself that are gone without the feeder
    /// having seen them (a few stats; the app's feed calls it each round).
    /// Returns whether any bookmark changed.
    pub fn check_unreported(&self) -> bool {
        let unreported: Vec<String> = self.state.lock().unwrap().unreported.iter().cloned().collect();
        let gone: Vec<String> = unreported.into_iter().filter(|path| !self.root.join(path).is_file()).collect();
        if gone.is_empty() {
            return false;
        }
        {
            let mut state = self.state.lock().unwrap();
            for path in &gone {
                state.unreported.remove(path);
            }
        }
        self.apply(&[], &gone)
    }

    fn apply(&self, changed: &[String], removed: &[String]) -> bool {
        let mut any = false;
        for path in changed {
            if !path.to_lowercase().ends_with(".md") {
                continue;
            }
            let bookmark = read_head(&self.root.join(path)).and_then(|text| parse_note(path, &text));
            any |= self.state.lock().unwrap().set(path, bookmark);
        }
        for path in removed {
            any |= self.state.lock().unwrap().remove(path);
        }
        if any {
            self.revision.fetch_add(1, Ordering::Relaxed);
        }
        any
    }

    /// Reads `paths` again now, as they are on disk (notes the app just
    /// wrote, moved or removed: a missing file counts as removed).
    pub fn refresh_paths(&self, paths: &[String]) -> bool {
        let (present, gone): (Vec<String>, Vec<String>) = paths.iter().cloned().partition(|path| self.root.join(path).is_file());
        {
            let mut state = self.state.lock().unwrap();
            for path in &present {
                state.unreported.insert(path.clone());
            }
            for path in &gone {
                state.unreported.remove(path);
            }
        }
        self.apply(&present, &gone)
    }

    /// The notes bookmarking `url`, by path.
    pub fn notes_for(&self, url: &str) -> Vec<BookmarkNote> {
        let state = self.state.lock().unwrap();
        state.by_url.get(&normalize(url)).into_iter().flatten().filter_map(|path| state.notes.get(path).cloned()).collect()
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        self.state.lock().unwrap().by_url.contains_key(&normalize(url))
    }

    /// Every bookmark note, by path.
    pub fn all(&self) -> Vec<BookmarkNote> {
        let state = self.state.lock().unwrap();
        let sorted: BTreeMap<&String, &BookmarkNote> = state.notes.iter().collect();
        sorted.into_values().cloned().collect()
    }
}

/// Where bookmark notes are written: the vault, its bookmarks folder, and
/// the index to keep up to date.
#[derive(Clone)]
pub struct NoteTarget {
    pub root: PathBuf,
    /// Vault-relative ([`bookmarks_folder`]).
    pub folder: String,
    pub index: std::sync::Arc<BookmarkIndex>,
}

impl NoteTarget {
    /// The vault at `root` with its configured folder, and `index`.
    pub fn new(root: &Path, index: std::sync::Arc<BookmarkIndex>) -> NoteTarget {
        NoteTarget { root: root.to_owned(), folder: bookmarks_folder(root), index }
    }
}

/// `YYYY-MM-DD` (UTC) for milliseconds since the epoch.
pub fn date_of(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    // Civil date from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// What writing a bookmark tree into the vault did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TreeWritten {
    /// Notes written.
    pub added: u64,
    /// Bookmarks whose page already has a note (imported before, wherever
    /// it is now, or bookmarked here): left alone.
    pub existing: u64,
    /// Imported before and deleted here since: not brought back.
    pub deleted_here: u64,
    /// Addresses that aren't web pages (bookmarklets, `place:` searches).
    pub left_out: u64,
    /// Every page the tree bookmarks (for icons).
    pub pages: Vec<String>,
}

/// Writes a bookmark tree (an import, or the retired store's tree) into the
/// vault as notes.
///
/// - **Folders:** the toolbar's and Other bookmarks' entries go straight
///   into the bookmarks folder (where the star puts bookmarks too); the
///   bookmarks menu and mobile bookmarks into `Bookmarks menu` and
///   `Mobile bookmarks` inside it; each bookmark folder is a vault folder.
///   Separators are dropped; order follows the vault's sort.
/// - **One note per page:** a page that already has a note anywhere in the
///   vault gets no second one, so duplicates in the source collapse too.
/// - **Re-importing** (`source` is the provenance key): a bookmark imported
///   before is recognised by the address it became, wherever its note has
///   moved; if no note has that address any more, it was deleted here and
///   stays deleted.
/// - `progress(done)` is called every 100 bookmarks and returns false to
///   cancel (what's written stays; a re-import finishes the rest).
pub fn write_tree(
    store: &crate::Store,
    target: &NoteTarget,
    source: Option<&str>,
    tree: &crate::import::firefox::places::SourceBookmarks,
    progress: &dyn Fn(u64) -> bool,
) -> Result<TreeWritten, String> {
    use crate::import::firefox::places::SourceBookmark;
    struct Walk<'a> {
        store: &'a crate::Store,
        target: &'a NoteTarget,
        source: Option<&'a str>,
        tags: &'a HashMap<String, Vec<String>>,
        progress: &'a dyn Fn(u64) -> bool,
        done: u64,
        out: TreeWritten,
    }
    impl Walk<'_> {
        fn items(&mut self, folder: &str, items: &[SourceBookmark]) -> Result<bool, String> {
            for item in items {
                match item.kind {
                    2 => {
                        let sub = format!("{folder}/{}", folder_name(&item.title));
                        if !self.items(sub.trim_start_matches('/'), &item.children)? {
                            return Ok(false);
                        }
                    }
                    1 => {
                        if !self.bookmark(folder, item)? {
                            return Ok(false);
                        }
                    }
                    _ => {}
                }
            }
            Ok(true)
        }

        fn bookmark(&mut self, folder: &str, item: &SourceBookmark) -> Result<bool, String> {
            let Some(url) = item.url.as_deref().filter(|u| is_web(u)) else {
                self.out.left_out += 1;
                return Ok(true);
            };
            self.out.pages.push(url.to_owned());
            let mapped = match self.source {
                Some(source) => self.store.imported_bookmark(source, &item.guid).map_err(|e| e.to_string())?,
                None => None,
            };
            let here = self.target.index.is_bookmarked(url);
            if mapped.as_deref().is_some_and(|m| normalize(m) == normalize(url)) {
                if here { self.out.existing += 1 } else { self.out.deleted_here += 1 }
            } else if here {
                self.out.existing += 1;
            } else {
                let tags = self.tags.get(url).cloned().unwrap_or_default();
                let date = date_of(if item.added_ms > 0 { item.added_ms } else { crate::store::now_ms() });
                let path =
                    write_note(&self.target.root, folder, &NewNote { title: &item.title, url, tags: &tags, date: &date, related: None })
                        .map_err(|e| e.to_string())?;
                self.target.index.refresh_paths(&[path]);
                self.out.added += 1;
            }
            if let Some(source) = self.source
                && mapped.as_deref() != Some(url)
            {
                self.store.record_imported_bookmark(source, &item.guid, url).map_err(|e| e.to_string())?;
            }
            self.done += 1;
            if self.done % 100 == 0 && !(self.progress)(self.done) {
                return Ok(false);
            }
            Ok(true)
        }
    }
    let mut walk = Walk { store, target, source, tags: &tree.tags, progress, done: 0, out: TreeWritten::default() };
    for (root, items) in &tree.roots {
        let folder = match *root {
            "menu________" => format!("{}/Bookmarks menu", target.folder),
            "mobile______" => format!("{}/Mobile bookmarks", target.folder),
            _ => target.folder.clone(),
        };
        if !walk.items(folder.trim_start_matches('/'), items)? {
            break;
        }
    }
    (walk.progress)(walk.done);
    // The store's derived copy follows at once, for suggestions.
    let refs: Vec<crate::bookmarks::BookmarkRef> = target.index.all().iter().map(Into::into).collect();
    store.sync_bookmarks(&refs).map_err(|e| e.to_string())?;
    Ok(walk.out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, path: &str, text: &str) {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }

    #[test]
    fn reads_url_and_web_source_properties() {
        let note = parse_note(
            "Web bookmarks/Rust.md",
            "---\nurl: \"https://www.rust-lang.org/\"\ndate: \"2026-10-18\"\ntags:\n  - lang\n  - \"#systems\"\n---\nNotes.\n",
        )
        .unwrap();
        assert_eq!((note.title.as_str(), note.url.as_str(), note.folder()), ("Rust", "https://www.rust-lang.org/", "Web bookmarks"));
        assert_eq!(note.tags, ["lang", "systems"]);
        assert_eq!(note.added_ms(), 1_792_281_600_000);
        assert!(parse_note("a.md", "---\nsource: \"https://feed.example/post\"\n---\n").is_some(), "a saved article");
        assert!(parse_note("a.md", "---\nsource: \"[[Book]]\"\n---\n").is_none(), "a source that isn't a page");
        assert!(parse_note("a.md", "---\nurl: \"file:///x\"\n---\n").is_none());
        assert!(parse_note("a.md", "url: https://a.com\n").is_none(), "only properties count");
        assert!(parse_note("a.md", "---\nURL: https://a.com\n---\n").is_some());
    }

    #[test]
    fn file_titles_are_safe_and_short() {
        assert_eq!(file_title("Rust: A [language] #1 | home?", "https://rust-lang.org"), "Rust A language 1 home");
        assert_eq!(file_title("  ...hidden  ", "https://a.com"), "hidden");
        assert_eq!(file_title("", "https://www.example.com/x"), "example.com");
        let long = "word ".repeat(40);
        let name = file_title(&long, "");
        assert!(name.chars().count() <= 100 && !name.ends_with(' '));
    }

    #[test]
    fn writes_notes_without_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let note = NewNote {
            title: "Rust",
            url: "https://www.rust-lang.org/",
            tags: &["lang".into()],
            date: "2026-10-18",
            related: Some("[[2026-10-18]]"),
        };
        let first = write_note(dir.path(), "Web bookmarks/Reading", &note).unwrap();
        let second = write_note(dir.path(), "Web bookmarks/Reading", &note).unwrap();
        assert_eq!((first.as_str(), second.as_str()), ("Web bookmarks/Reading/Rust.md", "Web bookmarks/Reading/Rust 2.md"));
        let text = std::fs::read_to_string(dir.path().join(&first)).unwrap();
        assert_eq!(
            text,
            "---\nurl: \"https://www.rust-lang.org/\"\ndate: \"2026-10-18\"\ntags:\n  - \"web-bookmark\"\n  - \"lang\"\naliases: []\nrelated:\n  - \"[[2026-10-18]]\"\n---\n"
        );
        let parsed = parse_note(&first, &text).unwrap();
        assert_eq!(parsed.tags, ["web-bookmark", "lang"]);
        // Already tagged: nothing to add.
        assert!(add_tag(&text).is_none());
        // Tags edited in place, every other byte kept.
        let edited = set_tags(&text, &["a".into(), "b".into()]).unwrap();
        assert_eq!(parse_note(&first, &edited).unwrap().tags, ["a", "b"]);
        assert!(edited.contains("related:"));
    }

    #[test]
    fn adds_the_bookmark_tag_to_older_notes() {
        // No tags property, an empty list, and other tags (kept, after it).
        let bare = "---\nurl: \"https://a.example/\"\ndate: \"2026-10-18\"\n---\nMy notes.\n";
        let added = add_tag(bare).unwrap().unwrap();
        assert_eq!(parse_note("a.md", &added).unwrap().tags, ["web-bookmark"]);
        assert!(added.ends_with("---\nMy notes.\n"));
        let empty = "---\nurl: \"https://a.example/\"\ntags: []\n---\n";
        assert_eq!(parse_note("a.md", &add_tag(empty).unwrap().unwrap()).unwrap().tags, ["web-bookmark"]);
        let other = "---\nurl: \"https://a.example/\"\ntags:\n  - lang\n---\n";
        let added = add_tag(other).unwrap().unwrap();
        assert_eq!(parse_note("a.md", &added).unwrap().tags, ["web-bookmark", "lang"]);
        assert!(add_tag(&added).is_none());
        // Not a bookmark note.
        assert!(add_tag("---\ntitle: x\n---\n").is_none());
    }

    #[test]
    fn follows_the_notes_it_is_told_about() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "Web bookmarks/Rust.md", "---\nurl: https://www.rust-lang.org\n---\n");
        write(root, "Notes/About std.md", "---\nurl: \"https://doc.rust-lang.org/std/\"\n---\nWhat I think of it.\n");
        write(root, "Notes/Plain.md", "# Plain\n");
        let index = BookmarkIndex::new(root);
        let paths: Vec<String> =
            ["Web bookmarks/Rust.md", "Notes/About std.md", "Notes/Plain.md", "Notes/picture.png"].iter().map(|s| s.to_string()).collect();
        assert!(index.notes_changed(&paths, &[]));
        index.set_ready();
        assert!(index.ready());
        // Matching ignores the spelling: trailing slash, case, default port.
        assert!(index.is_bookmarked("HTTPS://www.rust-lang.org:443/"));
        assert_eq!(index.notes_for("https://doc.rust-lang.org/std/")[0].title, "About std");
        assert_eq!(index.all().len(), 2);
        // Told again about unchanged notes: nothing changes.
        let revision = index.revision();
        assert!(!index.notes_changed(&paths, &[]));
        assert_eq!(index.revision(), revision);
        // A rename (Finder, the explorer) is the old path gone and the new one added.
        std::fs::rename(root.join("Web bookmarks/Rust.md"), root.join("Web bookmarks/Rust language.md")).unwrap();
        assert!(index.notes_changed(&["Web bookmarks/Rust language.md".into()], &["Web bookmarks/Rust.md".into()]));
        assert_eq!(index.notes_for("https://www.rust-lang.org/")[0].title, "Rust language");
        // A deletion un-stars; so does an edit that removes the property.
        std::fs::remove_file(root.join("Notes/About std.md")).unwrap();
        assert!(index.refresh_paths(&["Notes/About std.md".into()]));
        assert!(!index.is_bookmarked("https://doc.rust-lang.org/std/"));
        write(root, "Web bookmarks/Rust language.md", "# no longer a bookmark\n");
        index.refresh_paths(&["Web bookmarks/Rust language.md".into()]);
        assert!(index.all().is_empty());
        assert!(index.revision() > revision);
    }

    #[test]
    fn notes_written_here_and_gone_unseen_are_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let index = BookmarkIndex::new(root);
        write(root, "Web bookmarks/A.md", "---\nurl: https://a.example\n---\n");
        index.refresh_paths(&["Web bookmarks/A.md".into()]);
        // Renamed outside the app before the feeder ever saw it: the
        // feeder reports only the new name.
        std::fs::rename(root.join("Web bookmarks/A.md"), root.join("Web bookmarks/B.md")).unwrap();
        index.notes_changed(&["Web bookmarks/B.md".into()], &[]);
        let paths: Vec<String> = index.notes_for("https://a.example/").into_iter().map(|n| n.path).collect();
        assert_eq!(paths, ["Web bookmarks/B.md"]);
        // Written here, deleted, nothing reported: the next look drops it.
        write(root, "C.md", "---\nurl: https://c.example\n---\n");
        index.refresh_paths(&["C.md".into()]);
        std::fs::remove_file(root.join("C.md")).unwrap();
        assert!(index.check_unreported());
        assert!(!index.is_bookmarked("https://c.example/"));
    }

    #[test]
    fn dates() {
        assert_eq!(date_of(1_792_281_600_000), "2026-10-18");
        assert_eq!(date_of(0), "1970-01-01");
        assert_eq!(date_of(951_782_400_000), "2000-02-29");
    }

    #[test]
    fn the_folder_setting() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(bookmarks_folder(dir.path()), DEFAULT_FOLDER);
        write(dir.path(), ".second-brain/settings.md", "---\nwebBookmarksFolder: /Reading/Web/\n---\n");
        assert_eq!(bookmarks_folder(dir.path()), "Reading/Web");
    }
}
