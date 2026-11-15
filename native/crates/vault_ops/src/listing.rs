//! The explorer's view of a vault: `entriesOf`, `sortedEntries` and
//! `visibleEntries` (`src/explorer/model.ts`) over a directory walk that
//! follows `scanVault`'s visibility rules (`electron/vault-files.ts`).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::UNIX_EPOCH;

use crate::paths::{base_name, hidden, is_markdown, parent_of};

/// One file or folder of the tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Vault-relative, `/`-separated.
    pub path: String,
    /// The sort name: a note's title (its basename without the extension,
    /// as `note.title`), any other file's or folder's basename.
    pub name: String,
    pub folder: bool,
    /// Milliseconds since the epoch (`mtimeMs`, `birthtimeMs`).
    pub modified: f64,
    pub created: f64,
}

impl Entry {
    pub fn parent(&self) -> &str {
        parent_of(&self.path)
    }

    /// Nesting level, from 1 at the vault root (`depth`).
    pub fn depth(&self) -> usize {
        self.path.split('/').count()
    }

    /// The real file name, extension included.
    pub fn file_name(&self) -> &str {
        base_name(&self.path)
    }
}

/// `SortOrder` with `sortOptions`' labels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SortOrder {
    #[default]
    NameAsc,
    NameDesc,
    ModifiedDesc,
    ModifiedAsc,
    CreatedDesc,
    CreatedAsc,
}

impl SortOrder {
    pub const ALL: [SortOrder; 6] = [
        SortOrder::NameAsc,
        SortOrder::NameDesc,
        SortOrder::ModifiedDesc,
        SortOrder::ModifiedAsc,
        SortOrder::CreatedDesc,
        SortOrder::CreatedAsc,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SortOrder::NameAsc => "File name (A to Z)",
            SortOrder::NameDesc => "File name (Z to A)",
            SortOrder::ModifiedDesc => "Modified time (new to old)",
            SortOrder::ModifiedAsc => "Modified time (old to new)",
            SortOrder::CreatedDesc => "Created time (new to old)",
            SortOrder::CreatedAsc => "Created time (old to new)",
        }
    }

    /// The stored value (`'name-asc'` …).
    pub fn key(self) -> &'static str {
        match self {
            SortOrder::NameAsc => "name-asc",
            SortOrder::NameDesc => "name-desc",
            SortOrder::ModifiedDesc => "modified-desc",
            SortOrder::ModifiedAsc => "modified-asc",
            SortOrder::CreatedDesc => "created-desc",
            SortOrder::CreatedAsc => "created-asc",
        }
    }

    pub fn from_key(key: &str) -> Option<SortOrder> {
        SortOrder::ALL.into_iter().find(|order| order.key() == key)
    }
}

/// Every visible file and folder below `root`. Hidden names
/// (`.x`, `node_modules`) and symbolic links are skipped, as `scanVault`
/// skips them; every other file shows, as `entriesOf` lists notes, PDFs and
/// `linkPaths`.
///
/// Unlike `entriesOf`, files other than notes and PDFs keep their real
/// times (the Electron list gives them 0), so time sorts place them too.
pub fn scan(root: &Path) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut stack = vec![String::new()];
    while let Some(dir) = stack.pop() {
        let Ok(items) = std::fs::read_dir(if dir.is_empty() { root.to_path_buf() } else { root.join(&dir) }) else { continue };
        for item in items.flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            if hidden(&name) {
                continue;
            }
            let Ok(kind) = item.file_type() else { continue };
            if kind.is_symlink() {
                continue;
            }
            let path = if dir.is_empty() { name.clone() } else { format!("{dir}/{name}") };
            let meta = item.metadata().ok();
            let millis = |time: Option<std::time::SystemTime>| {
                time.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0., |d| d.as_secs_f64() * 1000.)
            };
            let modified = millis(meta.as_ref().and_then(|m| m.modified().ok()));
            let created = millis(meta.as_ref().and_then(|m| m.created().ok()));
            if kind.is_dir() {
                stack.push(path.clone());
                entries.push(Entry { path, name, folder: true, modified, created });
            } else if kind.is_file() {
                let title = if is_markdown(&name) { name[..name.len() - 3].to_owned() } else { name };
                entries.push(Entry { path, name: title, folder: false, modified, created });
            }
        }
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    entries
}

/// `sortedEntries(entries, order)`: folders first, by name (descending only
/// for `name-desc`); files by the order, ties by name.
pub fn sort_entries(entries: &mut [&Entry], order: SortOrder) {
    use std::cmp::Ordering;
    entries.sort_by(|a, b| {
        if a.folder != b.folder {
            return if a.folder { Ordering::Less } else { Ordering::Greater };
        }
        let names = note_model::compare_names(&a.name, &b.name);
        if a.folder {
            return if order == SortOrder::NameDesc { names.reverse() } else { names };
        }
        let time = |e: &Entry| match order {
            SortOrder::ModifiedAsc | SortOrder::ModifiedDesc => e.modified,
            _ => e.created,
        };
        match order {
            SortOrder::NameAsc => names,
            SortOrder::NameDesc => names.reverse(),
            SortOrder::ModifiedAsc | SortOrder::CreatedAsc => time(a).total_cmp(&time(b)).then(names),
            SortOrder::ModifiedDesc | SortOrder::CreatedDesc => time(b).total_cmp(&time(a)).then(names),
        }
    });
}

/// The tree's children, sorted once per listing or order change; the
/// visible rows are a walk over it (`visibleEntries`).
#[derive(Clone, Debug, Default)]
pub struct Tree {
    pub entries: Vec<Entry>,
    /// Indices into `entries` by parent path (`""` for the root), sorted.
    children: HashMap<String, Vec<usize>>,
    by_path: HashMap<String, usize>,
}

impl Tree {
    pub fn new(entries: Vec<Entry>, order: SortOrder) -> Tree {
        let by_path = entries.iter().enumerate().map(|(i, e)| (e.path.clone(), i)).collect();
        let mut grouped: HashMap<String, Vec<&Entry>> = HashMap::new();
        for entry in &entries {
            grouped.entry(entry.parent().to_owned()).or_default().push(entry);
        }
        let index: HashMap<&str, usize> = entries.iter().enumerate().map(|(i, e)| (e.path.as_str(), i)).collect();
        let mut children = HashMap::new();
        for (parent, mut items) in grouped {
            sort_entries(&mut items, order);
            children.insert(parent, items.iter().map(|e| index[e.path.as_str()]).collect());
        }
        Tree { entries, children, by_path }
    }

    pub fn get(&self, path: &str) -> Option<&Entry> {
        self.by_path.get(path).map(|&i| &self.entries[i])
    }

    pub fn is_folder(&self, path: &str) -> bool {
        self.get(path).is_some_and(|e| e.folder)
    }

    pub fn folders(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| e.folder)
    }

    /// `visibleEntries`: depth-first through expanded folders. With
    /// `filter`, only matching paths and their ancestors, all expanded (the
    /// Filter files field).
    pub fn visible(&self, expanded: &HashSet<String>, filter: Option<&str>) -> Vec<usize> {
        let keep: Option<HashSet<&str>> = filter.map(|query| {
            let query = query.to_lowercase();
            let mut keep = HashSet::new();
            for entry in &self.entries {
                if entry.path.to_lowercase().contains(&query) {
                    keep.insert(entry.path.as_str());
                    let mut at = entry.path.as_str();
                    while let Some(slash) = at.rfind('/') {
                        at = &at[..slash];
                        keep.insert(at);
                    }
                }
            }
            keep
        });
        let mut rows = Vec::new();
        let mut stack: Vec<&[usize]> = vec![self.children.get("").map_or(&[][..], |c| c.as_slice())];
        let mut cursor: Vec<usize> = vec![0];
        while let Some(level) = stack.last() {
            let i = *cursor.last().unwrap();
            if i >= level.len() {
                stack.pop();
                cursor.pop();
                continue;
            }
            *cursor.last_mut().unwrap() += 1;
            let index = level[i];
            let entry = &self.entries[index];
            if keep.as_ref().is_some_and(|keep| !keep.contains(entry.path.as_str())) {
                continue;
            }
            rows.push(index);
            let open = if keep.is_some() { entry.folder } else { entry.folder && expanded.contains(&entry.path) };
            if open && let Some(children) = self.children.get(&entry.path) {
                stack.push(children);
                cursor.push(0);
            }
        }
        rows
    }
}

/// A cheap fingerprint of a listing, to notice external changes. Times
/// count only for the time sorts: a save changes nothing a name-sorted tree
/// shows (`NoteTree`'s `pathKey`).
pub fn signature(entries: &[Entry], times: bool) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for entry in entries {
        entry.path.hash(&mut hasher);
        entry.folder.hash(&mut hasher);
        if times {
            entry.modified.to_bits().hash(&mut hasher);
            entry.created.to_bits().hash(&mut hasher);
        }
    }
    hasher.finish()
}

impl SortOrder {
    /// Whether the order reads modification or creation times.
    pub fn uses_times(self) -> bool {
        !matches!(self, SortOrder::NameAsc | SortOrder::NameDesc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, folder: bool, modified: f64) -> Entry {
        let name = base_name(path);
        let name = if !folder && is_markdown(name) { name[..name.len() - 3].to_owned() } else { name.to_owned() };
        Entry { path: path.into(), name, folder, modified, created: modified }
    }

    fn paths(tree: &Tree, rows: &[usize]) -> Vec<String> {
        rows.iter().map(|&i| tree.entries[i].path.clone()).collect()
    }

    fn fixture() -> Vec<Entry> {
        vec![
            entry("Welcome.md", false, 5.),
            entry("Note 2.md", false, 3.),
            entry("Note 10.md", false, 4.),
            entry("Archive", true, 0.),
            entry("Archive/Inside.md", false, 1.),
            entry("Projects", true, 0.),
            entry("Projects/Alpha", true, 0.),
            entry("Projects/Alpha/Plan.md", false, 2.),
            entry("script.py", false, 9.),
        ]
    }

    #[test]
    fn folders_first_natural_names() {
        let tree = Tree::new(fixture(), SortOrder::NameAsc);
        let rows = tree.visible(&HashSet::new(), None);
        assert_eq!(paths(&tree, &rows), ["Archive", "Projects", "Note 2.md", "Note 10.md", "script.py", "Welcome.md"]);
        // `test-explorer.mjs`: Z to A keeps folders first, reversed.
        let tree = Tree::new(fixture(), SortOrder::NameDesc);
        let rows = tree.visible(&HashSet::new(), None);
        assert_eq!(paths(&tree, &rows), ["Projects", "Archive", "Welcome.md", "script.py", "Note 10.md", "Note 2.md"]);
    }

    #[test]
    fn time_sorts_keep_folders_by_name() {
        let tree = Tree::new(fixture(), SortOrder::ModifiedDesc);
        let rows = tree.visible(&HashSet::new(), None);
        assert_eq!(paths(&tree, &rows), ["Archive", "Projects", "script.py", "Welcome.md", "Note 10.md", "Note 2.md"]);
    }

    #[test]
    fn expansion_and_filter() {
        let tree = Tree::new(fixture(), SortOrder::NameAsc);
        let expanded: HashSet<String> = ["Projects".to_owned(), "Projects/Alpha".to_owned()].into();
        let rows = tree.visible(&expanded, None);
        assert_eq!(&paths(&tree, &rows)[..4], ["Archive", "Projects", "Projects/Alpha", "Projects/Alpha/Plan.md"]);
        // Collapsed ancestors hide expanded descendants.
        let expanded: HashSet<String> = ["Projects/Alpha".to_owned()].into();
        assert!(!paths(&tree, &tree.visible(&expanded, None)).contains(&"Projects/Alpha/Plan.md".to_owned()));
        // A filter shows matches with their ancestors, expanded.
        let rows = tree.visible(&HashSet::new(), Some("plan"));
        assert_eq!(paths(&tree, &rows), ["Projects", "Projects/Alpha", "Projects/Alpha/Plan.md"]);
    }

    #[test]
    fn scan_skips_hidden_and_links() {
        let root = std::env::temp_dir().join(format!("vault-ops-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("A/node_modules")).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join("A/Note.md"), "x").unwrap();
        std::fs::write(root.join("A/.DS_Store"), "x").unwrap();
        std::fs::write(root.join("Book.pdf"), "x").unwrap();
        std::os::unix::fs::symlink(root.join("A"), root.join("Link")).unwrap();
        let entries = scan(&root);
        let listed: Vec<(&str, &str, bool)> = entries.iter().map(|e| (e.path.as_str(), e.name.as_str(), e.folder)).collect();
        assert_eq!(listed, [("A", "A", true), ("A/Note.md", "Note", false), ("Book.pdf", "Book.pdf", false)]);
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod timing {
    #[test]
    #[ignore]
    fn sort_ten_thousand() {
        let entries: Vec<super::Entry> = (0..10_000)
            .map(|i| super::Entry {
                path: format!("Folder {}/Note {i}.md", i % 40),
                name: format!("Note {i}"),
                folder: false,
                modified: i as f64,
                created: 0.,
            })
            .chain((0..40).map(|i| super::Entry {
                path: format!("Folder {i}"),
                name: format!("Folder {i}"),
                folder: true,
                modified: 0.,
                created: 0.,
            }))
            .collect();
        let started = std::time::Instant::now();
        let tree = super::Tree::new(entries, super::SortOrder::NameAsc);
        eprintln!("Tree::new over {} entries: {:?}", tree.entries.len(), started.elapsed());
    }
}
