//! The Books library's folders (October 22, 2026): the vault's EPUBs as a
//! tree of the folders they sit in, as people file books rather than as
//! the disk has them.
//!
//! - **Library root:** the deepest folder holding every book (`books/` when
//!   they all live there), so the tree starts at the folders that matter.
//! - **Wrapper folders:** a folder holding just one book, named like that
//!   book (`The Dark Forest (5312)/The Dark Forest - Cixin Liu.epub`, as
//!   Calibre and downloads make them), belongs to its parent: the book
//!   shows there instead.
//! - **Chains:** a folder holding no books of its own and a single folder
//!   (`Hyperion Cantos/Simmons, Dan/`) is shown as one, under the outer name.
//! - **Sort prefixes:** `0A-Current`, `1-Potential`, `9-Dropped` keep their
//!   order, but show as Current, Potential and Dropped; bracketed notes
//!   (`[COMPLETE COLLECTION]`) are left out of names.
//! - **Series:** a folder of two or more books, each with its own volume
//!   number in its filename (`1 - Dune`, `[Foundation 01]`,
//!   `Legend of the Galactic Heroes 03 - Endurance`, `Book 2`), lists them
//!   in that order.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

#[derive(Clone, Debug, PartialEq)]
pub struct Folder {
    /// The vault-relative path that names the folder (the outer one of a
    /// chain).
    pub path: String,
    /// The name shown.
    pub name: String,
    /// The folder's own name on disk, with a chain's inner folders
    /// (`Hyperion Cantos/Simmons, Dan`).
    pub disk: String,
    pub parent: Option<usize>,
    /// Folders inside, in name order (sort prefixes first).
    pub children: Vec<usize>,
    /// Books directly here (wrapper folders' books included), as indices
    /// into the paths the shelf was built from.
    pub books: Vec<usize>,
    /// Books here and in every folder inside.
    pub total: usize,
    pub depth: usize,
    /// Every book here has its own volume number: list them in that order.
    pub series: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shelf {
    /// `folders[0]` is the library root.
    pub folders: Vec<Folder>,
    /// Each book's folder.
    pub folder_of: Vec<usize>,
    /// Each book's volume number from its filename.
    pub volume: Vec<Option<u32>>,
}

/// The folder path of a vault-relative file path (`""` at the vault root).
fn parent_dir(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

fn last_segment(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn file_stem(path: &str) -> &str {
    let file = last_segment(path);
    file.rfind('.').map_or(file, |i| &file[..i])
}

/// Letters and digits only, lowercased, without a leading "the".
fn squash(text: &str) -> String {
    let lower = text.to_lowercase();
    let lower = lower.strip_prefix("the ").unwrap_or(&lower);
    lower.replace(", the", "").chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Whether a one-book folder is named like its book, so is only a wrapper.
fn wraps(folder: &str, file: &str) -> bool {
    static NUMBER: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\s*\(\d+\)\s*$").unwrap());
    let name = squash(&NUMBER.replace(folder, ""));
    name.chars().count() >= 3 && squash(file_stem(file)).contains(&name)
}

/// The name shown for a folder: no sort prefix (`0A-`, `1-`, `02_`) before
/// a word, no bracketed notes.
pub fn shown_name(segment: &str) -> String {
    static PREFIX: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^\d{1,3}[A-Za-z]?\s*[-_.]\s*(\p{L})").unwrap());
    static BRACKETS: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\s*\[[^\]]*\]").unwrap());
    let unprefixed = PREFIX.replace(segment, "$1");
    let name = BRACKETS.replace_all(&unprefixed, "");
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() { segment.to_owned() } else { name }
}

/// A book's volume number in a series, from its filename.
pub fn volume(path: &str) -> Option<u32> {
    static PATTERNS: LazyLock<Vec<regex::Regex>> = LazyLock::new(|| {
        [
            // "1 - Dune", "01. Dawn"
            r"^(\d{1,3})\s*[-.]\s",
            // "[Foundation 01]", "[04]"
            r"\[[^\]]*?\b(\d{1,3})\]",
            // "Heroes 01 - Dawn", "Rings - 02 - The Two Towers"
            r"\s(\d{1,3})\s+-\s",
            // "Book 2", "Vol. 3", "Volume 4", "#5"
            r"(?i)(?:\bbook|\bvol\.?|\bvolume|#)\s*(\d{1,3})\b",
        ]
        .iter()
        .map(|p| regex::Regex::new(p).unwrap())
        .collect()
    });
    let stem = file_stem(path);
    PATTERNS.iter().find_map(|p| p.captures(stem).and_then(|c| c[1].parse().ok()))
}

/// Case-insensitive, numbers by value (`localeCompare(…, { numeric: true })`,
/// near enough).
pub fn natural(a: &str, b: &str) -> Ordering {
    let key = |s: &str| {
        let mut parts: Vec<(u8, String, u64)> = Vec::new();
        let mut digits = String::new();
        let mut text = String::new();
        for c in s.to_lowercase().chars() {
            if c.is_ascii_digit() {
                if !text.is_empty() {
                    parts.push((1, std::mem::take(&mut text), 0));
                }
                digits.push(c);
            } else {
                if !digits.is_empty() {
                    parts.push((0, String::new(), digits.parse().unwrap_or(0)));
                    digits.clear();
                }
                text.push(c);
            }
        }
        if !digits.is_empty() {
            parts.push((0, String::new(), digits.parse().unwrap_or(0)));
        }
        if !text.is_empty() {
            parts.push((1, text, 0));
        }
        parts
    };
    key(a).cmp(&key(b))
}

impl Shelf {
    /// The shelf for vault-relative EPUB paths.
    pub fn build(paths: &[String]) -> Shelf {
        // Books under each folder, to find one-book folders.
        let mut under: HashMap<&str, usize> = HashMap::new();
        for path in paths {
            let mut dir = parent_dir(path);
            while !dir.is_empty() {
                *under.entry(dir).or_default() += 1;
                dir = parent_dir(dir);
            }
        }
        let dirs: Vec<String> = paths
            .iter()
            .map(|path| {
                let mut dir = parent_dir(path);
                while !dir.is_empty() && under.get(dir) == Some(&1) && wraps(last_segment(dir), path) {
                    dir = parent_dir(dir);
                }
                dir.to_owned()
            })
            .collect();
        // The library root: the deepest folder holding every book.
        let mut root: Option<Vec<&str>> = None;
        for dir in &dirs {
            let segments: Vec<&str> = if dir.is_empty() { Vec::new() } else { dir.split('/').collect() };
            root = Some(match root {
                None => segments,
                Some(common) => common.iter().zip(&segments).take_while(|(a, b)| a == b).map(|(a, _)| *a).collect(),
            });
        }
        let root = root.unwrap_or_default().join("/");

        // The tree, by path.
        struct Node {
            disk: String,
            children: BTreeMap<String, String>,
            books: Vec<usize>,
        }
        let mut nodes: HashMap<String, Node> = HashMap::new();
        nodes.insert(root.clone(), Node { disk: last_segment(&root).to_owned(), children: BTreeMap::new(), books: Vec::new() });
        for (index, dir) in dirs.iter().enumerate() {
            let relative = dir.strip_prefix(&root).unwrap_or(dir).trim_start_matches('/');
            let mut path = root.clone();
            for segment in relative.split('/').filter(|s| !s.is_empty()) {
                let child = if path.is_empty() { segment.to_owned() } else { format!("{path}/{segment}") };
                nodes.get_mut(&path).unwrap().children.insert(segment.to_owned(), child.clone());
                nodes.entry(child.clone()).or_insert_with(|| Node {
                    disk: segment.to_owned(),
                    children: BTreeMap::new(),
                    books: Vec::new(),
                });
                path = child;
            }
            nodes.get_mut(&path).unwrap().books.push(index);
        }

        let volumes: Vec<Option<u32>> = paths.iter().map(|p| volume(p)).collect();
        let mut shelf = Shelf { folders: Vec::new(), folder_of: vec![0; paths.len()], volume: volumes };
        fn add(shelf: &mut Shelf, nodes: &mut HashMap<String, Node>, path: &str, parent: Option<usize>, depth: usize) -> usize {
            let mut node = nodes.remove(path).unwrap();
            let mut disk = node.disk.clone();
            // A chain shows as its outer folder (never the root's).
            while parent.is_some() && node.books.is_empty() && node.children.len() == 1 {
                let inner = nodes.remove(node.children.values().next().unwrap()).unwrap();
                disk = format!("{disk}/{}", inner.disk);
                node = Node { disk: node.disk, children: inner.children, books: inner.books };
            }
            let index = shelf.folders.len();
            shelf.folders.push(Folder {
                path: path.to_owned(),
                name: shown_name(&node.disk),
                disk,
                parent,
                children: Vec::new(),
                books: node.books.clone(),
                total: 0,
                depth,
                series: false,
            });
            for &book in &node.books {
                shelf.folder_of[book] = index;
            }
            let mut children: Vec<(String, String)> = node.children.into_iter().collect();
            children.sort_by(|a, b| natural(&a.0, &b.0));
            let children: Vec<usize> = children.iter().map(|(_, child)| add(shelf, nodes, child, Some(index), depth + 1)).collect();
            let total = node.books.len() + children.iter().map(|&c| shelf.folders[c].total).sum::<usize>();
            let numbers: Vec<Option<u32>> = node.books.iter().map(|&b| shelf.volume[b]).collect();
            let mut distinct: Vec<u32> = numbers.iter().flatten().copied().collect();
            distinct.sort_unstable();
            distinct.dedup();
            let folder = &mut shelf.folders[index];
            folder.children = children;
            folder.total = total;
            folder.series = node.books.len() >= 2 && folder.children.is_empty() && distinct.len() == node.books.len();
            index
        }
        add(&mut shelf, &mut nodes, &root, None, 0);
        shelf
    }

    /// The folder named by a path (a chain's outer path).
    pub fn find(&self, path: &str) -> Option<usize> {
        self.folders.iter().position(|f| f.path == path)
    }

    /// Books here and in every folder inside, folder by folder.
    pub fn books_under(&self, folder: usize) -> Vec<usize> {
        let mut books = self.folders[folder].books.clone();
        for &child in &self.folders[folder].children {
            books.extend(self.books_under(child));
        }
        books
    }

    /// The folder and every folder inside it, depth first.
    pub fn folders_under(&self, folder: usize) -> Vec<usize> {
        let mut out = vec![folder];
        for &child in &self.folders[folder].children {
            out.extend(self.folders_under(child));
        }
        out
    }

    /// The root, then each folder down to this one.
    pub fn trail(&self, folder: usize) -> Vec<usize> {
        let mut trail = vec![folder];
        let mut at = folder;
        while let Some(parent) = self.folders[at].parent {
            trail.push(parent);
            at = parent;
        }
        trail.reverse();
        trail
    }

    /// A folder's names from the library root down (without the root).
    pub fn location(&self, folder: usize) -> String {
        self.trail(folder).iter().skip(1).map(|&f| self.folders[f].name.as_str()).collect::<Vec<_>>().join(" › ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> Vec<String> {
        [
            "books/Fiction/0A-Current/Cat's Cradle _ A Novel -- Vonnegut, Kurt -- 1998 -- Dell -- 9780307567277 -- 8e6260c9 -- Anna’s Archive.epub",
            "books/Fiction/0A-Current/Hyperion Cantos/Simmons, Dan/Endymion/Endymion - Dan Simmons.epub",
            "books/Fiction/0A-Current/Hyperion Cantos/Simmons, Dan/Fall of Hyperion, The/Fall of Hyperion, The - Dan Simmons.epub",
            "books/Fiction/0A-Current/Hyperion Cantos/Simmons, Dan/Hyperion/Hyperion - Dan Simmons.epub",
            "books/Fiction/0A-Current/Legend of the Galactic Heroes/Legend of the Galactic Heroes 02 - Ambition.epub",
            "books/Fiction/0A-Current/Legend of the Galactic Heroes/Legend of the Galactic Heroes 01 - Dawn.epub",
            "books/Fiction/Cixin Liu/Death's End (5310)/Death's End - Cixin Liu.epub",
            "books/Fiction/Cixin Liu/The Dark Forest (5312)/The Dark Forest - Cixin Liu.epub",
            "books/Fiction/Isaac Asimov - Foundation Series/Isaac Asimov - [Foundation 02] - Foundation and Empire (v5.0) (epub).epub",
            "books/Fiction/Isaac Asimov - Foundation Series/Isaac Asimov - [Foundation 01] - Foundation (v5.0) (epub).epub",
            "books/Fiction/Original Dune series/2 - Dune Messiah - Frank Herbert (1969).epub",
            "books/Fiction/Original Dune series/1 - Dune - Frank Herbert (1965).epub",
            "books/Fiction/The Lord of the Rings + The Hobbit Books [COMPLETE COLLECTION]/Hobbit, The - J. R. R. Tolkien.epub",
            "books/Fiction/The Lord of the Rings + The Hobbit Books [COMPLETE COLLECTION]/Lord of the Rings - 01 - The Fellowship of the Ring - J. R. R. Tolkien.epub",
            "books/Fiction/Unorganized/The Count of Monte Cristo.epub",
            "books/Philosophy/0A-Core/Meditations -- Marcus Aurelius -- 2002 -- Modern Library -- 617385239f -- Anna’s Archive.epub",
            "books/Philosophy/Walden Or Life In The Woods -- Thoreau Henry David -- 9781434001245 -- Anna’s Archive.epub",
            "books/Webnovels/0-Current/A Record of a Mortal’s Journey to Immortality c1-2248.epub",
            "books/Webnovels/1-Potential/48_hours_a_day_chapters_0001-1448.epub",
            "books/Webnovels/1-Potential/shadow_slave_chapters_0001-2872.epub",
            "books/Webnovels/9-Dropped/deity_investigation_report.epub",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    fn named(shelf: &Shelf, path: &str) -> Folder {
        shelf.folders[shelf
            .find(path)
            .unwrap_or_else(|| panic!("no folder {path}: {:?}", shelf.folders.iter().map(|f| &f.path).collect::<Vec<_>>()))]
        .clone()
    }

    #[test]
    fn the_root_is_the_folder_holding_every_book() {
        let shelf = Shelf::build(&library());
        assert_eq!(shelf.folders[0].path, "books");
        assert_eq!(shelf.folders[0].total, 21);
        let top: Vec<&str> = shelf.folders[0].children.iter().map(|&c| shelf.folders[c].name.as_str()).collect();
        assert_eq!(top, ["Fiction", "Philosophy", "Webnovels"]);
    }

    #[test]
    fn sort_prefixes_order_folders_but_are_not_shown() {
        let shelf = Shelf::build(&library());
        let webnovels = named(&shelf, "books/Webnovels");
        let names: Vec<(&str, &str)> =
            webnovels.children.iter().map(|&c| (shelf.folders[c].name.as_str(), shelf.folders[c].disk.as_str())).collect();
        assert_eq!(names, [("Current", "0-Current"), ("Potential", "1-Potential"), ("Dropped", "9-Dropped")]);
        assert_eq!(shown_name("0A-Current"), "Current");
        assert_eq!(
            shown_name("The Lord of the Rings + The Hobbit Books [COMPLETE COLLECTION]"),
            "The Lord of the Rings + The Hobbit Books"
        );
        assert_eq!(shown_name("1984"), "1984");
        assert_eq!(shown_name("MIT 21H.151 Intro Chinese History"), "MIT 21H.151 Intro Chinese History");
    }

    #[test]
    fn a_one_book_folder_named_like_its_book_is_a_wrapper() {
        let shelf = Shelf::build(&library());
        let cixin = named(&shelf, "books/Fiction/Cixin Liu");
        assert_eq!((cixin.books.len(), cixin.children.len()), (2, 0));
        // A one-book folder with its own name stays.
        assert_eq!(named(&shelf, "books/Webnovels/0-Current").books.len(), 1);
        assert_eq!(named(&shelf, "books/Fiction/Unorganized").books.len(), 1);
    }

    #[test]
    fn a_folder_holding_one_folder_shows_as_one() {
        let shelf = Shelf::build(&library());
        let hyperion = named(&shelf, "books/Fiction/0A-Current/Hyperion Cantos");
        assert_eq!(hyperion.name, "Hyperion Cantos");
        assert_eq!(hyperion.disk, "Hyperion Cantos/Simmons, Dan");
        assert_eq!((hyperion.books.len(), hyperion.children.len()), (3, 0));
        assert!(shelf.find("books/Fiction/0A-Current/Hyperion Cantos/Simmons, Dan").is_none());
    }

    #[test]
    fn numbered_folders_are_series() {
        let shelf = Shelf::build(&library());
        for path in [
            "books/Fiction/Original Dune series",
            "books/Fiction/Isaac Asimov - Foundation Series",
            "books/Fiction/0A-Current/Legend of the Galactic Heroes",
        ] {
            assert!(named(&shelf, path).series, "{path}");
        }
        // The Hobbit has no number; chapter ranges aren't volumes.
        assert!(!named(&shelf, "books/Fiction/The Lord of the Rings + The Hobbit Books [COMPLETE COLLECTION]").series);
        assert!(!named(&shelf, "books/Webnovels/1-Potential").series);
        assert_eq!(volume("Lord of the Rings - 02 - The Two Towers - J. R. R. Tolkien.epub"), Some(2));
        assert_eq!(volume("Isaac Asimov - [Foundation 07] - Forward the Foundation (retail) (epub).epub"), Some(7));
        assert_eq!(volume("Legend of the Galactic Heroes 10 - Sunset.epub"), Some(10));
        assert_eq!(volume("A Song of Ice and Fire, Book 3.epub"), Some(3));
        assert_eq!(volume("shadow_slave_chapters_0001-2872.epub"), None);
    }

    #[test]
    fn totals_count_every_book_inside() {
        let shelf = Shelf::build(&library());
        let fiction = shelf.find("books/Fiction").unwrap();
        assert_eq!(shelf.folders[fiction].total, 15);
        assert_eq!(shelf.books_under(fiction).len(), 15);
        let current = shelf.find("books/Fiction/0A-Current").unwrap();
        assert_eq!(shelf.location(current), "Fiction › Current");
        assert_eq!(shelf.trail(current).len(), 3);
    }

    #[test]
    fn books_at_the_vault_root_and_a_flat_folder() {
        let shelf = Shelf::build(&["a.epub".to_owned(), "Books/b.epub".to_owned()]);
        assert_eq!(shelf.folders[0].path, "");
        assert_eq!(shelf.folders[0].books, [0]);
        assert_eq!(shelf.folders[shelf.folders[0].children[0]].books, [1]);
        let flat = Shelf::build(&["Books/Attention.epub".to_owned(), "Books/Broken.epub".to_owned()]);
        assert_eq!((flat.folders.len(), flat.folders[0].path.as_str(), flat.folders[0].books.len()), (1, "Books", 2));
        assert_eq!(Shelf::build(&[]).folders.len(), 1);
    }
}
