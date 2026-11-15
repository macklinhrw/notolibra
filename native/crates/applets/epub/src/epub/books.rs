//! The Books library pane (`BooksPane.tsx`, `BookCard.tsx`, `library.ts`):
//! every EPUB in the vault as a cover-led shelf, beside the folders they
//! are filed in (October 22, 2026: design A, "Folder rail", of the library
//! mockups; Macklin asked to move through the books' folders more easily).
//!
//! - **Sidebar:** Home, Continue reading and Recently added, then the
//!   folders as a tree ([`shelf`]: from the library root, wrapper
//!   folders and chains folded, sort prefixes hidden, series found), each
//!   with its book count and a dot when a book inside is being read.
//!   Clicking a folder opens it; clicking the open one folds or unfolds it.
//!   "Go to folder" filters every folder by name: ↑ ↓ choose, ↵ opens, Esc
//!   clears. At 640 px and narrower the sidebar is hidden, and its button
//!   shows it over the shelf.
//! - **Home:** Continue reading (three), the top folders as cover stacks,
//!   books outside any folder, and Recently added (eight, by file date).
//! - **A folder:** its trail, its folders as cover stacks, then its books
//!   (a series in volume order, numbered). "Show books in subfolders" lists
//!   every book inside instead, folder by folder.
//! - **Order and layout:** Recent (last read), Title or Added (file date);
//!   a grid of covers or a list.
//! - **Search:** titles, authors and paths within the folder shown, with
//!   "Search all books" to widen it; elsewhere, every book.
//!
//! The view, the unfolded folders, order, layout, the subfolders switch and
//! the sidebar are pane state (`booksView`, `booksOpen`, `booksOrder`,
//! `booksLayout`, `booksNested`, `booksRail`). The body shows 50 books a
//! page.
//!
//! Covers and metadata load two books at a time for what is shown, and are
//! cached (at most 100) by vault, path and modification time; archives are
//! released after reading, and only a 320 px thumbnail is kept. A missing,
//! corrupt or unsupported cover gets the book-shaped fallback.

use super::colors::{hsla, oklch};
use super::notes::vault_books;
use super::store;
use epub::position::SavedPosition;
use gpui_kit::{prelude::FluentBuilder as _, *};
use serde_json::{Map, Value};
use shelf::{Shelf, natural};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use ui::StyledExt as _;

pub use app_core::shelf;

const PAGE_SIZE: usize = 50;
const HOME_READING: usize = 3;
const HOME_RECENT: usize = 8;
const RAIL_WIDTH: f32 = 240.;
pub(super) const NARROW: f32 = 640.;

pub enum BooksPaneEvent {
    /// Open a book (`openNote(path, { ...linkOptions(event), keep: true })`).
    Open {
        path: String,
        options: crate::host::LinkOptions,
    },
    Patch(Map<String, Value>),
}

impl EventEmitter<BooksPaneEvent> for BooksPane {}

#[derive(Clone, Default)]
pub struct BookDetails {
    pub title: String,
    pub author: String,
    pub cover: Option<Arc<RenderImage>>,
}

static DETAILS: Mutex<Option<HashMap<(PathBuf, String, SystemTime), BookDetails>>> = Mutex::new(None);

/// `bookDetails`: title, author and a thumbnail of the cover.
pub fn book_details(root: &std::path::Path, path: &str) -> BookDetails {
    let mut details = BookDetails::default();
    let Ok(archive) = epub::archive::Archive::open_file(&root.join(path)) else { return details };
    let Ok(package) = epub::package::Package::parse(&mut |name: &str| archive.read(name)) else { return details };
    details.title = package.title.trim().to_owned();
    details.author = package.author.clone();
    if let Some((href, media_type)) = &package.cover
        && matches!(media_type.as_str(), "image/png" | "image/jpeg" | "image/webp" | "image/gif")
        && let Ok(Some(bytes)) = archive.read(href)
        && bytes.len() <= 8 * 1024 * 1024
        && let Ok(image) = image::load_from_memory(&bytes)
    {
        let width = 320u32;
        let height = ((image.height() as f32 * width as f32 / image.width().max(1) as f32).round() as u32).clamp(1, 640);
        let mut thumbnail = image::imageops::resize(&image.to_rgba8(), width, height, image::imageops::FilterType::Triangle);
        for pixel in thumbnail.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        details.cover = Some(Arc::new(RenderImage::new(vec![image::Frame::new(thumbnail)])));
    }
    details
}

struct Book {
    path: String,
    modified: SystemTime,
    /// The filename's title and author (`bookName`).
    name: epub::names::BookName,
}

/// What the library shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum View {
    Home,
    Reading,
    Added,
    /// A folder, by its path ([`shelf::Folder::path`]).
    Folder(String),
}

impl View {
    /// `booksView`: `""`, `":reading"`, `":added"` or `"/<folder path>"`.
    pub fn key(&self) -> String {
        match self {
            View::Home => String::new(),
            View::Reading => ":reading".into(),
            View::Added => ":added".into(),
            View::Folder(path) => format!("/{path}"),
        }
    }

    pub fn parse(key: &str) -> View {
        match key {
            ":reading" => View::Reading,
            ":added" => View::Added,
            key => key.strip_prefix('/').map_or(View::Home, |path| View::Folder(path.to_owned())),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Order {
    Recent,
    Title,
    Added,
}

/// Books under one heading in the body.
struct Section {
    title: Option<String>,
    books: Vec<usize>,
    /// Numbered covers.
    series: bool,
}

/// What the body shows for the view (and search).
#[derive(Default)]
struct Body {
    reading: Vec<usize>,
    stacks: Vec<usize>,
    sections: Vec<Section>,
    /// Searching: the number of matches.
    results: Option<usize>,
}

#[derive(Clone, Copy)]
enum CoverSize {
    Card,
    Small,
    Tiny,
}

pub struct BooksPane {
    vault: PathBuf,
    books: Vec<Book>,
    pub(super) shelf: Shelf,
    positions: HashMap<String, SavedPosition>,
    /// The position store's revision when the positions were read.
    positions_seen: u64,
    details: HashMap<String, BookDetails>,
    loading: Vec<String>,
    /// Metadata reads in flight (at most two), by book.
    reads: HashMap<String, Task<()>>,
    pub(super) search: Entity<ui::TextInput>,
    pub(super) query: String,
    /// Search every book rather than the folder shown.
    search_all: bool,
    pub(super) goto: Entity<ui::TextInput>,
    goto_query: String,
    goto_selected: usize,
    pub(super) view: View,
    /// Unfolded folders in the sidebar, by path.
    pub(super) open: BTreeSet<String>,
    pub(super) order: Order,
    pub(super) list: bool,
    pub(super) nested: bool,
    /// The sidebar, when the pane is wide enough.
    pub(super) rail: bool,
    /// The sidebar shown over a narrow pane.
    pub(super) rail_over: bool,
    pub(super) page: usize,
    pub(super) width: Rc<Cell<Pixels>>,
    /// The sidebar's folder rows, by path, as last drawn (checks click them).
    row_bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// The keyboard: cursor, sidebar, hints (`books_keys`).
    pub(super) keys: super::books_keys::BooksKeys,
    _subscriptions: Vec<Subscription>,
}

impl BooksPane {
    pub fn new(vault: PathBuf, state: &Map<String, Value>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let weak = cx.entity().downgrade();
        let search = cx.new(|cx| {
            let changed = weak.clone();
            let mut input = ui::TextInput::new("Search books", "", window, cx, move |text, _, cx| {
                let _ = changed.update(cx, |this, cx| {
                    this.query = text;
                    if this.query.trim().is_empty() {
                        this.search_all = false;
                    }
                    this.page = 0;
                    this.load_visible(cx);
                    cx.notify();
                });
            });
            let keys = weak.clone();
            // Esc clears; ↵ or ↓ takes the keys to the results.
            input.on_key(move |key, window, cx| {
                keys.update(cx, |this, cx| match key {
                    ui::InputKey::Escape => {
                        this.clear_search(window, cx);
                        this.focus_shelf(None, window, cx);
                        true
                    }
                    ui::InputKey::Enter { .. } | ui::InputKey::Down => {
                        this.focus_shelf(Some(super::books_keys::Aim::PageStart), window, cx);
                        true
                    }
                    _ => false,
                })
                .unwrap_or(false)
            });
            input
        });
        let goto = cx.new(|cx| {
            let changed = weak.clone();
            let mut input = ui::TextInput::new("Go to folder…", "", window, cx, move |text, _, cx| {
                let _ = changed.update(cx, |this, cx| {
                    this.goto_query = text;
                    this.goto_selected = 0;
                    cx.notify();
                });
            });
            let keys = weak.clone();
            input.on_key(move |key, window, cx| keys.update(cx, |this, cx| this.goto_key(key, window, cx)).unwrap_or(false));
            input
        });
        let text = |key: &str| state.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
        let mut pane = BooksPane {
            vault,
            books: Vec::new(),
            shelf: Shelf::build(&[]),
            positions: HashMap::new(),
            positions_seen: store::positions_revision(),
            details: HashMap::new(),
            loading: Vec::new(),
            reads: HashMap::new(),
            search,
            query: String::new(),
            search_all: false,
            goto,
            goto_query: String::new(),
            goto_selected: 0,
            view: View::parse(&text("booksView")),
            open: state
                .get("booksOpen")
                .and_then(Value::as_array)
                .map(|paths| paths.iter().filter_map(|p| p.as_str().map(str::to_owned)).collect())
                .unwrap_or_default(),
            order: match text("booksOrder").as_str() {
                "title" => Order::Title,
                "added" => Order::Added,
                _ => Order::Recent,
            },
            list: text("booksLayout") == "list",
            nested: state.get("booksNested").and_then(Value::as_bool).unwrap_or(false),
            rail: state.get("booksRail").and_then(Value::as_bool).unwrap_or(true),
            rail_over: false,
            page: 0,
            width: Rc::new(Cell::new(px(800.))),
            row_bounds: Rc::new(RefCell::new(HashMap::new())),
            keys: super::books_keys::BooksKeys::new(cx),
            _subscriptions: Vec::new(),
        };
        pane.register_vim(cx);
        pane.refresh(cx);
        // Books come and go with the vault (the index's events); positions
        // change as books are read (looked at when the library draws).
        // Until October 18, 2026 both were looked at every 3 s.
        let service = crate::index::IndexService::of(&pane.vault, cx);
        let books = cx.subscribe(&service, |this, _, change: &std::sync::Arc<vault_index::Change>, cx| {
            if change.initial || change.entries.iter().any(|p| vault_index::catalog::has_extension(p, "epub")) {
                this.refresh(cx);
            }
        });
        pane._subscriptions.push(books);
        pane
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let root = self.vault.clone();
        let task = cx.background_executor().spawn(async move { vault_books(&root) });
        cx.spawn(async move |this, cx| {
            let books = task.await;
            let _ = this.update(cx, |this, cx| {
                this.positions_seen = store::positions_revision();
                let positions: HashMap<String, SavedPosition> =
                    books.iter().filter_map(|(path, _)| store::position(&this.vault, path).map(|p| (path.clone(), p))).collect();
                let same =
                    books.len() == this.books.len() && books.iter().zip(&this.books).all(|((p, m), b)| *p == b.path && *m == b.modified);
                if same && positions == this.positions {
                    return;
                }
                if !same {
                    let paths: Vec<String> = books.iter().map(|(path, _)| path.clone()).collect();
                    this.shelf = Shelf::build(&paths);
                    this.books =
                        books.into_iter().map(|(path, modified)| Book { name: epub::names::book_name(&path), path, modified }).collect();
                    if let View::Folder(path) = &this.view
                        && this.shelf.find(path).is_none_or(|f| f == 0)
                    {
                        this.view = View::Home;
                    }
                }
                this.positions = positions;
                this.load_visible(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn title(&self, book: usize) -> String {
        let b = &self.books[book];
        self.details.get(&b.path).map(|d| d.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| b.name.title.clone())
    }

    fn author(&self, book: usize) -> String {
        let b = &self.books[book];
        self.details.get(&b.path).map(|d| d.author.clone()).filter(|a| !a.is_empty()).unwrap_or_else(|| b.name.author.clone())
    }

    fn position(&self, book: usize) -> Option<&SavedPosition> {
        self.positions.get(&self.books[book].path)
    }

    fn in_progress(&self, book: usize) -> bool {
        self.position(book).is_some_and(|p| p.fraction > 0. && p.fraction < 0.99)
    }

    /// Books in the chosen order; a series by volume.
    fn sorted(&self, mut books: Vec<usize>, series: bool) -> Vec<usize> {
        if series {
            books.sort_by_key(|&b| self.shelf.volume[b]);
            return books;
        }
        let by_title = |a: &usize, b: &usize| natural(&self.books[*a].name.title, &self.books[*b].name.title);
        let updated = |b: usize| self.position(b).map_or(-1., |p| p.updated);
        match self.order {
            Order::Title => books.sort_by(by_title),
            Order::Recent => books.sort_by(|a, b| updated(*b).total_cmp(&updated(*a)).then_with(|| by_title(a, b))),
            Order::Added => books.sort_by(|a, b| self.books[*b].modified.cmp(&self.books[*a].modified).then_with(|| by_title(a, b))),
        }
        books
    }

    /// Books being read, most recent first.
    fn reading(&self) -> Vec<usize> {
        let mut list: Vec<usize> = (0..self.books.len()).filter(|&b| self.in_progress(b)).collect();
        list.sort_by(|&a, &b| self.position(b).map_or(0., |p| p.updated).total_cmp(&self.position(a).map_or(0., |p| p.updated)));
        list
    }

    fn by_date(&self) -> Vec<usize> {
        let mut books: Vec<usize> = (0..self.books.len()).collect();
        books.sort_by(|a, b| {
            self.books[*b]
                .modified
                .cmp(&self.books[*a].modified)
                .then_with(|| natural(&self.books[*a].name.title, &self.books[*b].name.title))
        });
        books
    }

    pub(super) fn folder(&self) -> Option<usize> {
        match &self.view {
            View::Folder(path) => self.shelf.find(path),
            _ => None,
        }
    }

    fn matches(&self, book: usize, terms: &[String]) -> bool {
        let b = &self.books[book];
        let details = self.details.get(&b.path);
        let text = format!(
            "{} {} {} {} {}",
            b.path,
            b.name.title,
            b.name.author,
            details.map_or("", |d| d.title.as_str()),
            details.map_or("", |d| d.author.as_str())
        )
        .to_lowercase();
        terms.iter().all(|term| text.contains(term))
    }

    /// The body for the view, or the search's matches.
    fn body(&self) -> Body {
        let terms: Vec<String> = self.query.to_lowercase().split_whitespace().map(str::to_owned).collect();
        if !terms.is_empty() {
            let scope: Vec<usize> = match (self.search_all, self.folder()) {
                (false, Some(folder)) => self.shelf.books_under(folder),
                _ => (0..self.books.len()).collect(),
            };
            let hits = self.sorted(scope.into_iter().filter(|&b| self.matches(b, &terms)).collect(), false);
            return Body {
                results: Some(hits.len()),
                sections: vec![Section { title: None, books: hits, series: false }],
                ..Body::default()
            };
        }
        match &self.view {
            View::Reading => Body { reading: self.reading(), ..Body::default() },
            View::Added => Body { sections: vec![Section { title: None, books: self.by_date(), series: false }], ..Body::default() },
            View::Home => {
                let root = &self.shelf.folders[0];
                let reading: Vec<usize> = self.reading().into_iter().take(HOME_READING).collect();
                let mut sections = Vec::new();
                if !root.books.is_empty() {
                    let title = if !root.children.is_empty() {
                        Some("Not in a folder".to_owned())
                    } else {
                        (!reading.is_empty()).then(|| "All books".to_owned())
                    };
                    sections.push(Section { title, books: self.sorted(root.books.clone(), root.series), series: root.series });
                }
                if !root.children.is_empty() {
                    sections.push(Section {
                        title: Some("Recently added".into()),
                        books: self.by_date().into_iter().take(HOME_RECENT).collect(),
                        series: false,
                    });
                }
                Body { reading, stacks: root.children.clone(), sections, results: None }
            }
            View::Folder(_) => {
                let f = self.folder().unwrap_or(0);
                let folder = &self.shelf.folders[f];
                if self.nested && !folder.children.is_empty() {
                    let depth = folder.depth;
                    let sections = self
                        .shelf
                        .folders_under(f)
                        .into_iter()
                        .filter(|&g| !self.shelf.folders[g].books.is_empty())
                        .map(|g| {
                            let inner = &self.shelf.folders[g];
                            // The folder's own books, then each folder inside by its path from here.
                            let title = if g == f {
                                inner.name.clone()
                            } else {
                                self.shelf
                                    .trail(g)
                                    .iter()
                                    .skip(depth + 1)
                                    .map(|&t| self.shelf.folders[t].name.clone())
                                    .collect::<Vec<_>>()
                                    .join(" › ")
                            };
                            Section { title: Some(title), books: self.sorted(inner.books.clone(), inner.series), series: inner.series }
                        })
                        .collect();
                    Body { sections, ..Body::default() }
                } else {
                    let sections = if folder.books.is_empty() {
                        Vec::new()
                    } else {
                        vec![Section {
                            title: (!folder.children.is_empty()).then(|| format!("Books in {}", folder.name)),
                            books: self.sorted(folder.books.clone(), folder.series),
                            series: folder.series,
                        }]
                    };
                    Body { stacks: folder.children.clone(), sections, ..Body::default() }
                }
            }
        }
    }

    /// The body's sections cut to the page shown, and the page count.
    fn paged(&self, sections: Vec<Section>) -> (Vec<Section>, usize, usize) {
        let total: usize = sections.iter().map(|s| s.books.len()).sum();
        let pages = total.div_ceil(PAGE_SIZE).max(1);
        let page = self.page.min(pages - 1);
        let (start, end) = (page * PAGE_SIZE, (page + 1) * PAGE_SIZE);
        let mut at = 0;
        let mut out = Vec::new();
        for section in sections {
            let len = section.books.len();
            let (from, to) = (start.max(at), end.min(at + len));
            if from < to {
                out.push(Section { books: section.books[from - at..to - at].to_vec(), ..section });
            }
            at += len;
        }
        (out, page, pages)
    }

    /// The books a folder's stack shows.
    fn stack_books(&self, folder: usize) -> Vec<usize> {
        let f = &self.shelf.folders[folder];
        let books = if f.series { self.sorted(f.books.clone(), true) } else { self.shelf.books_under(folder) };
        books.into_iter().take(3).collect()
    }

    /// Loads covers and metadata for what is shown, two at a time.
    fn load_visible(&mut self, cx: &mut Context<Self>) {
        let body = self.body();
        let mut wanted: Vec<usize> = body.reading.clone();
        for &stack in &body.stacks {
            wanted.extend(self.stack_books(stack));
        }
        let (sections, _, _) = self.paged(body.sections);
        wanted.extend(sections.iter().flat_map(|s| s.books.iter().copied()));
        for book in wanted {
            let (path, modified) = (self.books[book].path.clone(), self.books[book].modified);
            if self.details.contains_key(&path) || self.loading.contains(&path) || self.reads.contains_key(&path) {
                continue;
            }
            let key = (self.vault.clone(), path.clone(), modified);
            if let Some(cached) = DETAILS.lock().unwrap().as_ref().and_then(|cache| cache.get(&key).cloned()) {
                self.details.insert(path, cached);
                continue;
            }
            self.loading.push(path);
        }
        self.pump(cx);
    }

    fn pump(&mut self, cx: &mut Context<Self>) {
        if self.reads.len() >= 2 {
            return;
        }
        let Some(path) = self.loading.first().cloned() else { return };
        self.loading.remove(0);
        let root = self.vault.clone();
        let modified = self.books.iter().find(|b| b.path == path).map_or(SystemTime::UNIX_EPOCH, |b| b.modified);
        let work = cx.background_executor().spawn({
            let (root, path) = (root.clone(), path.clone());
            async move { book_details(&root, &path) }
        });
        let key = path.clone();
        let task = cx.spawn(async move |this, cx| {
            let details = work.await;
            let _ = this.update(cx, |this, cx| {
                {
                    let mut cache = DETAILS.lock().unwrap();
                    let cache = cache.get_or_insert_with(HashMap::new);
                    if cache.len() >= 100
                        && let Some(key) = cache.keys().next().cloned()
                    {
                        cache.remove(&key);
                    }
                    cache.insert((root, path.clone(), modified), details.clone());
                }
                this.reads.remove(&path);
                this.details.insert(path, details);
                this.pump(cx);
                cx.notify();
            });
        });
        self.reads.insert(key, task);
        if self.reads.len() < 2 {
            self.pump(cx);
        }
    }

    /// Saves the pane's state.
    pub(super) fn save(&self, cx: &mut Context<Self>) {
        let mut patch = Map::new();
        patch.insert("booksView".into(), Value::String(self.view.key()));
        patch.insert("booksOpen".into(), Value::Array(self.open.iter().cloned().map(Value::String).collect()));
        patch.insert(
            "booksOrder".into(),
            Value::String(
                match self.order {
                    Order::Recent => "recent",
                    Order::Title => "title",
                    Order::Added => "added",
                }
                .into(),
            ),
        );
        patch.insert("booksLayout".into(), Value::String(if self.list { "list" } else { "grid" }.into()));
        patch.insert("booksNested".into(), Value::Bool(self.nested));
        patch.insert("booksRail".into(), Value::Bool(self.rail));
        cx.emit(BooksPaneEvent::Patch(patch));
    }

    /// Shows a view; a folder unfolds down to itself in the sidebar.
    pub fn go(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        let view = match view {
            View::Folder(path) if self.shelf.find(&path).is_none_or(|f| f == 0) => View::Home,
            view => view,
        };
        if let View::Folder(path) = &view
            && let Some(folder) = self.shelf.find(path)
        {
            for f in self.shelf.trail(folder).into_iter().skip(1) {
                if !self.shelf.folders[f].children.is_empty() {
                    self.open.insert(self.shelf.folders[f].path.clone());
                }
            }
        }
        self.view = view;
        self.page = 0;
        self.rail_over = false;
        self.keys.cursor = None;
        if !self.query.is_empty() {
            self.clear_search(window, cx);
        }
        self.save(cx);
        self.load_visible(cx);
        cx.notify();
    }

    /// A sidebar folder clicked: open it, or fold and unfold it when open.
    fn choose_folder(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let has_children = self.shelf.find(&path).is_some_and(|f| !self.shelf.folders[f].children.is_empty());
        if self.view == View::Folder(path.clone()) && self.query.is_empty() && has_children {
            if !self.open.remove(&path) {
                self.open.insert(path);
            }
            self.save(cx);
            cx.notify();
        } else {
            self.go(View::Folder(path), window, cx);
        }
    }

    pub(super) fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.query.clear();
        self.search_all = false;
        self.page = 0;
        self.search.update(cx, |input, cx| input.set_text("", window, cx));
        self.load_visible(cx);
        cx.notify();
    }

    /// Folders matching "Go to folder": names starting with the text, then
    /// containing it, then paths containing every word.
    fn goto_hits(&self) -> Vec<usize> {
        let needle = self.goto_query.trim().to_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        let terms: Vec<&str> = needle.split_whitespace().collect();
        let mut hits: Vec<(u8, usize)> = (1..self.shelf.folders.len())
            .filter_map(|f| {
                let folder = &self.shelf.folders[f];
                let name = folder.name.to_lowercase();
                let full = format!("{} {}", self.shelf.location(f), folder.path).to_lowercase();
                let score = if name.starts_with(&needle) {
                    0
                } else if name.contains(&needle) {
                    1
                } else if terms.iter().all(|t| full.contains(t)) {
                    2
                } else {
                    return None;
                };
                Some((score, f))
            })
            .collect();
        hits.sort();
        hits.into_iter().map(|(_, f)| f).take(50).collect()
    }

    fn goto_key(&mut self, key: ui::InputKey, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let hits = self.goto_hits();
        match key {
            ui::InputKey::Down if !hits.is_empty() => self.goto_selected = (self.goto_selected + 1).min(hits.len() - 1),
            ui::InputKey::Up if !hits.is_empty() => self.goto_selected = self.goto_selected.saturating_sub(1),
            ui::InputKey::Enter { .. } => {
                let Some(&folder) = hits.get(self.goto_selected) else { return true };
                let path = self.shelf.folders[folder].path.clone();
                self.clear_goto(window, cx);
                self.go(View::Folder(path), window, cx);
                self.focus_shelf(Some(super::books_keys::Aim::First), window, cx);
            }
            ui::InputKey::Escape if !self.goto_query.is_empty() => self.clear_goto(window, cx),
            ui::InputKey::Escape => {
                self.rail_over = false;
                self.focus_shelf(None, window, cx);
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    fn clear_goto(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.goto_query.clear();
        self.goto_selected = 0;
        self.goto.update(cx, |input, cx| input.set_text("", window, cx));
    }

    pub(super) fn set_order(&mut self, order: Order, cx: &mut Context<Self>) {
        self.order = order;
        self.page = 0;
        self.save(cx);
        self.load_visible(cx);
        cx.notify();
    }

    /// The sidebar's button.
    pub fn toggle_rail(&mut self, cx: &mut Context<Self>) {
        if f32::from(self.width.get()) <= NARROW {
            self.rail_over = !self.rail_over;
        } else {
            self.rail = !self.rail;
            self.save(cx);
        }
        cx.notify();
    }

    pub(super) fn turn_page(&mut self, delta: isize, cx: &mut Context<Self>) {
        self.page = (self.page as isize + delta).max(0) as usize;
        self.load_visible(cx);
        cx.notify();
    }

    /// Book cards shown, for tests: (path, title shown, status label).
    pub fn cards(&self) -> Vec<(String, String, String)> {
        let (sections, _, _) = self.paged(self.body().sections);
        sections
            .iter()
            .flat_map(|s| s.books.iter())
            .map(|&b| (self.books[b].path.clone(), self.title(b), status_label(self.position(b))))
            .collect()
    }

    /// Home's Continue reading, for tests.
    pub fn continue_reading(&self) -> Vec<String> {
        self.reading().into_iter().take(HOME_READING).map(|b| self.books[b].path.clone()).collect()
    }

    /// Every folder below the root, depth first, for tests: (path, name,
    /// books inside, series).
    pub fn folders(&self) -> Vec<(String, String, usize, bool)> {
        self.shelf
            .folders_under(0)
            .into_iter()
            .skip(1)
            .map(|f| &self.shelf.folders[f])
            .map(|f| (f.path.clone(), f.name.clone(), f.total, f.series))
            .collect()
    }

    /// The sidebar's folder rows, as shown, for tests.
    pub fn tree_rows(&self) -> Vec<String> {
        let mut rows = Vec::new();
        self.visit_tree(0, &mut |f| rows.push(self.shelf.folders[f].path.clone()));
        rows
    }

    /// The folders shown as stacks, for tests.
    pub fn stacks(&self) -> Vec<String> {
        self.body().stacks.iter().map(|&f| self.shelf.folders[f].path.clone()).collect()
    }

    /// The body's section titles and their books, for tests.
    pub fn sections(&self) -> Vec<(String, Vec<String>)> {
        self.body()
            .sections
            .iter()
            .map(|s| (s.title.clone().unwrap_or_default(), s.books.iter().map(|&b| self.books[b].path.clone()).collect()))
            .collect()
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    /// Whether the sidebar is shown over a narrow pane, for tests.
    pub fn rail_over(&self) -> bool {
        self.rail_over
    }

    /// Whether the last frame drew the sidebar's folders, for tests.
    pub fn rail_drawn(&self) -> bool {
        !self.row_bounds.borrow().is_empty()
    }

    /// Where a sidebar folder row was drawn, for tests.
    pub fn row_bounds(&self, path: &str) -> Option<Bounds<Pixels>> {
        self.row_bounds.borrow().get(path).copied()
    }

    pub fn set_nested(&mut self, nested: bool, cx: &mut Context<Self>) {
        self.nested = nested;
        self.page = 0;
        self.save(cx);
        self.load_visible(cx);
        cx.notify();
    }

    pub fn type_search(&mut self, text: &str, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.set_text(text, window, cx));
        self.query = text.to_owned();
        self.search_all = all;
        self.load_visible(cx);
        cx.notify();
    }

    /// Types into "Go to folder" and presses keys, for tests; returns the
    /// matching folders' paths.
    pub fn type_goto(&mut self, text: &str, keys: &[ui::InputKey], window: &mut Window, cx: &mut Context<Self>) -> Vec<String> {
        self.goto.update(cx, |input, cx| input.set_text(text, window, cx));
        self.goto_query = text.to_owned();
        self.goto_selected = 0;
        let hits = self.goto_hits().iter().map(|&f| self.shelf.folders[f].path.clone()).collect();
        for key in keys {
            self.goto_key(*key, window, cx);
        }
        hits
    }

    /// Folders shown in the sidebar's tree, depth first.
    pub(super) fn visit_tree(&self, folder: usize, visit: &mut impl FnMut(usize)) {
        for &child in &self.shelf.folders[folder].children {
            visit(child);
            if self.open.contains(&self.shelf.folders[child].path) {
                self.visit_tree(child, visit);
            }
        }
    }
}

fn percent(position: Option<&SavedPosition>) -> i64 {
    position.map_or(0, |p| (p.fraction * 100.).round() as i64)
}

fn status_label(position: Option<&SavedPosition>) -> String {
    match position {
        None => "New".into(),
        Some(_) if percent(position) >= 99 => "Finished".into(),
        Some(_) => format!("{}%", percent(position)),
    }
}

/// `colorOf`: a stable fallback colour per path (`.book-color-0`…`4` in
/// epub.css, as OKLCH).
fn cover_color(path: &str) -> note_model::palette::Color {
    let hash = path.encode_utf16().fold(0u32, |hash, unit| hash.wrapping_mul(31).wrapping_add(unit as u32));
    match hash % 5 {
        0 => oklch(0.4025, 0.114, 18.95),
        1 => oklch(0.4554, 0.0839, 241.12),
        2 => oklch(0.4598, 0.0628, 161.77),
        3 => oklch(0.4664, 0.076, 67.45),
        _ => oklch(0.4564, 0.0582, 287.67),
    }
}

impl BooksPane {
    /// A cover, or the book-shaped fallback, filling its box.
    fn cover(&self, book: usize, size: CoverSize) -> AnyElement {
        let path = &self.books[book].path;
        if let Some(image) = self.details.get(path).and_then(|d| d.cover.clone()) {
            return div()
                .size_full()
                .flex()
                .items_end()
                .justify_center()
                .child(img(ImageSource::Render(image)).max_w_full().max_h_full().rounded(px(3.)).shadow_md())
                .into_any_element();
        }
        let color = cover_color(path);
        let dark = super::colors::mix_oklab(color, 0.45, note_model::palette::Color { r: 0., g: 0., b: 0., a: 1. });
        let fallback = div()
            .size_full()
            .rounded(px(3.))
            .shadow_md()
            .bg(linear_gradient(155., linear_color_stop(hsla(color), 0.), linear_color_stop(hsla(dark), 1.)))
            .overflow_hidden();
        let (title, author) = (self.title(book), self.author(book));
        match size {
            CoverSize::Tiny => fallback.into_any_element(),
            CoverSize::Small => fallback
                .flex()
                .flex_col()
                .pt(px(8.))
                .px(px(7.))
                .text_color(gpui_kit::white())
                .child(
                    div()
                        .font_family("Georgia")
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(10.))
                        .line_height(relative(1.25))
                        .line_clamp(4)
                        .child(title),
                )
                .into_any_element(),
            CoverSize::Card => fallback
                .flex()
                .flex_col()
                .justify_between()
                .gap(px(16.))
                .pt(px(22.))
                .pb(px(20.))
                .pl(px(22.))
                .pr(px(16.))
                .text_color(gpui_kit::white())
                .child(
                    div()
                        .font_family("Georgia")
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(18.))
                        .line_height(relative(1.25))
                        .line_clamp(6)
                        .child(title),
                )
                .when(!author.is_empty(), |this| {
                    this.child(div().text_size(px(12.5)).line_height(relative(1.4)).opacity(0.88).line_clamp(3).child(author))
                })
                .into_any_element(),
        }
    }

    fn meter(&self, fraction: f32) -> ui::Progress {
        ui::Progress::new(fraction.max(0.03)).height(px(3.))
    }

    fn rail(&self, reading: &HashSet<usize>, overlay: bool, cursor: Option<usize>, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = *ui::colors(cx);
        let mut rows: Vec<AnyElement> = Vec::new();
        let library = |id: &'static str,
                       label: &'static str,
                       icon: &'static str,
                       count: Option<usize>,
                       view: View,
                       row: usize,
                       cx: &mut Context<Self>| {
            let selected = self.view == view && self.query.is_empty();
            let item = ui::ListItem::new(id, label)
                .icon(icon)
                .selected(selected)
                .when(cursor == Some(row), |item| item.force_state(Some(ui::Interaction::FocusVisible)))
                .when_some(count, |item, n| item.trailing(n.to_string()))
                .on_click(cx.listener(move |this, _, window, cx| this.go(view.clone(), window, cx)));
            self.cursor_mark(item, cursor == Some(row), true)
        };
        if !self.goto_query.trim().is_empty() {
            let hits = self.goto_hits();
            if hits.is_empty() {
                rows.push(
                    div()
                        .px_3()
                        .py_2()
                        .text_style(ui::Type::Small)
                        .text_color(c.muted_foreground)
                        .child("No folders match")
                        .into_any_element(),
                );
            }
            for (index, &f) in hits.iter().enumerate() {
                let folder = &self.shelf.folders[f];
                let parent = folder.parent.map(|p| self.shelf.location(p)).unwrap_or_default();
                let path = folder.path.clone();
                rows.push(
                    ui::ListItem::new(("books-goto", index), folder.name.clone())
                        .icon(if folder.series { "library" } else { "folder" })
                        .when(!parent.is_empty(), |item| item.detail(parent))
                        .trailing(folder.total.to_string())
                        .force_state((index == self.goto_selected).then_some(ui::Interaction::Hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.clear_goto(window, cx);
                            this.go(View::Folder(path.clone()), window, cx);
                        }))
                        .into_any_element(),
                );
            }
        } else {
            rows.push(ui::SectionHeader::new("Library").overline().px_2().pt_2().pb_1().into_any_element());
            rows.push(library("books-home", "Home", "house", Some(self.books.len()), View::Home, 0, cx));
            rows.push(library("books-reading", "Continue reading", "book-open", Some(reading.len()), View::Reading, 1, cx));
            rows.push(library("books-added", "Recently added", "clock", None, View::Added, 2, cx));
            if !self.shelf.folders[0].children.is_empty() {
                let root = &self.shelf.folders[0].path;
                let label = if root.is_empty() { "vault".to_owned() } else { format!("{root}/") };
                rows.push(
                    ui::SectionHeader::new("Folders")
                        .overline()
                        .action(div().text_style(ui::Type::Caption).text_color(c.muted_foreground).child(label))
                        .px_2()
                        .pt_4()
                        .pb_1()
                        .into_any_element(),
                );
                let mut folders = Vec::new();
                self.visit_tree(0, &mut |f| folders.push(f));
                for (i, f) in folders.into_iter().enumerate() {
                    rows.push(self.tree_row(f, reading, cursor == Some(3 + i), cx));
                }
            }
        }
        div()
            .id("books-rail")
            .w(px(RAIL_WIDTH))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(c.surface_sunken)
            .border_r_1()
            .border_color(c.border)
            .when(overlay, |this| this.absolute().top_0().left_0().bottom_0().shadow_lg())
            .child(div().p_2().child(ui::TextField::input(&self.goto).leading_icon("search").cleanable()))
            .child(
                div()
                    .id("books-tree")
                    .track_scroll(&self.keys.rail_scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_1p5()
                    .pb_3()
                    .flex()
                    .flex_col()
                    .children(rows),
            )
    }

    fn tree_row(&self, f: usize, reading: &HashSet<usize>, ringed: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = *ui::colors(cx);
        let folder = &self.shelf.folders[f];
        let open = self.open.contains(&folder.path);
        let has_children = !folder.children.is_empty();
        let being_read = self.shelf.books_under(f).iter().any(|b| reading.contains(b));
        let icon = if folder.series {
            "library"
        } else if open && has_children {
            "folder-open"
        } else {
            "folder"
        };
        let path = folder.path.clone();
        let bounds = self.row_bounds.clone();
        let key = folder.path.clone();
        div()
            .relative()
            .child(canvas(move |b, _, _| bounds.borrow_mut().insert(key, b), |_, _, _, _| {}).absolute().size_full())
            .child(
                ui::ListItem::new(("books-tree-row", f), folder.name.clone())
                    .tree(has_children.then_some(open))
                    .indent(folder.depth.saturating_sub(1))
                    .icon(icon)
                    .selected(self.view == View::Folder(folder.path.clone()) && self.query.is_empty())
                    .when(ringed, |item| item.force_state(Some(ui::Interaction::FocusVisible)))
                    .when(being_read, |item| item.trailing(div().size(px(6.)).rounded_full().bg(c.accent)))
                    .trailing(folder.total.to_string())
                    .on_click(cx.listener(move |this, _, window, cx| this.choose_folder(path.clone(), window, cx))),
            )
            .when(ringed, |this| this.child(self.keys.reveal.marker(&self.keys.rail_scroll)))
            .into_any_element()
    }

    fn header(&self, body: &Body, narrow: bool, rail_button: bool, cx: &mut Context<Self>) -> Div {
        let c = *ui::colors(cx);
        let folder = self.folder();
        let reading = self.reading().len();
        let (title, meta) = match (&self.view, folder) {
            (View::Folder(_), Some(f)) => {
                let folder = &self.shelf.folders[f];
                let mut meta = format!("{} {}", folder.total, if folder.total == 1 { "book" } else { "books" });
                if !folder.children.is_empty() {
                    meta.push_str(&format!(
                        " · {} {}",
                        folder.children.len(),
                        if folder.children.len() == 1 { "folder" } else { "folders" }
                    ));
                }
                if folder.series {
                    meta.push_str(" · series");
                }
                (folder.name.clone(), meta)
            }
            (View::Reading, _) => ("Continue reading".to_owned(), format!("{reading} {}", if reading == 1 { "book" } else { "books" })),
            (View::Added, _) => ("Recently added".to_owned(), format!("{} books, newest first", self.books.len())),
            _ => ("Books".to_owned(), self.books.len().to_string()),
        };
        let crumbs = folder.map(|f| {
            let trail = self.shelf.trail(f);
            let last = trail.len() - 1;
            div().flex().flex_wrap().items_center().gap(px(2.)).ml(px(-6.)).children(trail.into_iter().enumerate().map(|(i, t)| {
                let name = if i == 0 { "Books".to_owned() } else { self.shelf.folders[t].name.clone() };
                if i == last {
                    return div().px(px(6.)).text_style(ui::Type::Small).text_color(c.foreground).child(name).into_any_element();
                }
                let view = if i == 0 { View::Home } else { View::Folder(self.shelf.folders[t].path.clone()) };
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        ui::Button::new(("books-crumb", i))
                            .label(name)
                            .ghost()
                            .xsmall()
                            .text_color(c.muted_foreground)
                            .on_click(cx.listener(move |this, _, window, cx| this.go(view.clone(), window, cx))),
                    )
                    .child(div().text_style(ui::Type::Caption).text_color(c.muted_foreground).child("›"))
                    .into_any_element()
            }))
        });
        let controls = !matches!(self.view, View::Reading) && body.results.is_none();
        let nested = folder.is_some_and(|f| !self.shelf.folders[f].children.is_empty());
        let order = match self.order {
            Order::Recent => 0,
            Order::Title => 1,
            Order::Added => 2,
        };
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .pt(px(if narrow { 16. } else { 20. }))
            .px(px(if narrow { 20. } else { 28. }))
            .pb(px(14.))
            .border_b_1()
            .border_color(c.border)
            .children(crumbs)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(12.))
                    .gap_y(px(10.))
                    .when(rail_button, |this| {
                        this.child(
                            ui::Button::new("books-rail-toggle")
                                .icon("panel-left")
                                .quiet()
                                .small()
                                .tooltip(if self.rail && !narrow { "Hide folders" } else { "Show folders" })
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_rail(cx))),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(10.))
                            .min_w_0()
                            .child(
                                div()
                                    .text_style(ui::Type::Heading)
                                    .text_color(c.foreground)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(title),
                            )
                            .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).whitespace_nowrap().child(meta)),
                    )
                    .child(div().flex_1())
                    .child(
                        ui::TextField::input(&self.search)
                            .leading_icon("search")
                            .cleanable()
                            .w(px(240.))
                            .when(narrow, |this| this.w_full()),
                    ),
            )
            .when(controls, |this| {
                this.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(12.))
                        .child(ui::Segmented::new("books-order").segments(["Recent", "Title", "Added"]).selected(order).small().on_change(
                            cx.listener(|this, index: &usize, _, cx| {
                                let order = match index {
                                    1 => Order::Title,
                                    2 => Order::Added,
                                    _ => Order::Recent,
                                };
                                this.set_order(order, cx);
                            }),
                        ))
                        .child(
                            ui::Segmented::new("books-layout")
                                .segment(ui::Segment::icon_only("layout-grid", "Grid"))
                                .segment(ui::Segment::icon_only("list", "List"))
                                .selected(usize::from(self.list))
                                .small()
                                .on_change(cx.listener(|this, index: &usize, _, cx| {
                                    this.list = *index == 1;
                                    this.save(cx);
                                    cx.notify();
                                })),
                        )
                        .when(nested, |this| {
                            this.child(
                                ui::Switch::new("books-nested")
                                    .label("Show books in subfolders")
                                    .checked(self.nested)
                                    .on_change(cx.listener(|this, on: &bool, _, cx| this.set_nested(*on, cx))),
                            )
                        }),
                )
            })
    }

    fn stack(&self, f: usize, width: f32, reading: &HashSet<usize>, ringed: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = *ui::colors(cx);
        let folder = &self.shelf.folders[f];
        let books = self.stack_books(f);
        let count = books.len();
        let being_read = self.shelf.books_under(f).iter().filter(|b| reading.contains(b)).count();
        let mut detail = format!("{} {}", folder.total, if folder.total == 1 { "book" } else { "books" });
        if !folder.children.is_empty() {
            detail.push_str(&format!(" · {} {}", folder.children.len(), if folder.children.len() == 1 { "folder" } else { "folders" }));
        }
        let path = folder.path.clone();
        div()
            .id(("books-stack", f))
            .w(px(width))
            .flex()
            .items_center()
            .gap(px(14.))
            .p(px(12.))
            .rounded(px(10.))
            .bg(c.surface_sunken)
            .border_1()
            .border_color(c.border)
            .hover(|s| s.bg(c.list_hover))
            .cursor_pointer()
            .child(div().relative().w(px(70.)).h(px(64.)).flex_none().children(books.iter().rev().enumerate().map(|(i, &b)| {
                let depth = count - 1 - i;
                div()
                    .absolute()
                    .bottom_0()
                    .left(px(depth as f32 * 14.))
                    .w(px(42.))
                    .h(px(63. - depth as f32 * 5.))
                    .opacity(1. - depth as f32 * 0.22)
                    .child(self.cover(b, CoverSize::Tiny))
            })))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .min_w_0()
                    .when(folder.series, |this| this.child(div().flex().child(ui::Badge::new("Series").outline())))
                    .child(div().text_style(ui::Type::BodyStrong).text_color(c.foreground).line_clamp(2).child(folder.name.clone()))
                    .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(detail))
                    .when(being_read > 0, |this| {
                        this.child(div().text_style(ui::Type::Small).text_color(c.accent).child(format!("{being_read} being read")))
                    }),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.go(View::Folder(path.clone()), window, cx)))
            .when(ringed, |this| {
                this.relative()
                    .child(ui::focus::inset_ring(px(10.), c.ring, c.surface))
                    .child(self.keys.reveal.marker(&self.keys.list_scroll))
            })
            .into_any_element()
    }

    fn continue_card(&self, book: usize, width: f32, ringed: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = *ui::colors(cx);
        let path = self.books[book].path.clone();
        let position = self.position(book).cloned();
        let p = percent(position.as_ref());
        let author = self.author(book);
        div()
            .id(SharedString::from(format!("continue-{path}")))
            .w(px(width))
            .flex()
            .items_end()
            .gap(px(14.))
            .p(px(14.))
            .pr(px(16.))
            .rounded(px(10.))
            .bg(c.surface_sunken)
            .border_1()
            .border_color(c.border)
            .hover(|s| s.bg(c.list_hover))
            .cursor_pointer()
            .child(div().w(px(64.)).h(px(96.)).flex_none().child(self.cover(book, CoverSize::Small)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .pb(px(2.))
                    .child(div().text_style(ui::Type::BodyStrong).text_color(c.foreground).line_clamp(2).child(self.title(book)))
                    .when(!author.is_empty(), |this| {
                        this.child(
                            div()
                                .text_style(ui::Type::Small)
                                .text_color(c.muted_foreground)
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(author),
                        )
                    })
                    .when_some(position.as_ref().map(|p| p.chapter.clone()).filter(|c| !c.is_empty()), |this, chapter| {
                        this.child(
                            div()
                                .text_style(ui::Type::Small)
                                .italic()
                                .text_color(c.muted_foreground)
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(chapter),
                        )
                    })
                    .child(
                        div()
                            .mt(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_style(ui::Type::Caption)
                            .text_color(c.muted_foreground)
                            .child(div().flex_1().max_w(px(160.)).child(self.meter(p as f32 / 100.)))
                            .child(format!("{p}%")),
                    ),
            )
            .on_click(open_listener(path, cx))
            .when(ringed, |this| {
                this.relative()
                    .child(ui::focus::inset_ring(px(10.), c.ring, c.surface))
                    .child(self.keys.reveal.marker(&self.keys.list_scroll))
            })
            .into_any_element()
    }

    fn card(&self, book: usize, width: f32, series: bool, ringed: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = *ui::colors(cx);
        let path = self.books[book].path.clone();
        let (title, author) = (self.title(book), self.author(book));
        let position = self.position(book).cloned();
        let p = percent(position.as_ref());
        let number = series.then(|| self.shelf.volume[book]).flatten();
        let tip = format!("{title}{}\n{path}", if author.is_empty() { String::new() } else { format!("\n{author}") });
        div()
            .w(px(width))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .id(SharedString::from(format!("book-{path}")))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .cursor_pointer()
                    .tooltip(move |window, cx| ui::Tip::new(tip.clone()).build(window, cx))
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(px(width * 1.5))
                            .child(self.cover(book, CoverSize::Card))
                            .when(ringed, |this| this.child(ui::focus::ring(px(3.), c.ring)))
                            .when_some(number, |this, n| {
                                this.child(
                                    div()
                                        .absolute()
                                        .top(px(6.))
                                        .left(px(6.))
                                        .child(ui::Badge::count(n.to_string()).tone(ui::Tone::Neutral).solid()),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(div().text_style(ui::Type::Body).text_color(c.foreground).line_clamp(2).child(title))
                            .when(!author.is_empty(), |this| {
                                this.child(
                                    div()
                                        .text_style(ui::Type::Small)
                                        .text_color(c.muted_foreground)
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .child(author),
                                )
                            }),
                    )
                    .on_click(open_listener(path, cx)),
            )
            .map(|this| match position {
                Some(_) if p >= 99 => this.child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child("Finished")),
                Some(_) if p > 0 => this.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_style(ui::Type::Small)
                        .text_color(c.muted_foreground)
                        .child(div().w(px(44.)).child(self.meter(p as f32 / 100.)))
                        .child(format!("{p}%")),
                ),
                _ => this,
            })
            .when(ringed, |this| this.relative().child(self.keys.reveal.marker(&self.keys.list_scroll)))
            .into_any_element()
    }

    fn row(&self, book: usize, located: bool, series: bool, ringed: bool, cx: &mut Context<Self>) -> AnyElement {
        let path = self.books[book].path.clone();
        let author = self.author(book);
        let position = self.position(book);
        let status = match status_label(position).as_str() {
            "New" => String::new(),
            label => label.to_owned(),
        };
        let place = if located {
            Some(self.shelf.location(self.shelf.folder_of[book])).filter(|l| !l.is_empty())
        } else {
            series.then(|| self.shelf.volume[book].map(|n| format!("Volume {n}"))).flatten()
        };
        let item = ui::ListItem::new(SharedString::from(format!("book-row-{path}")), self.title(book))
            .when(ringed, |item| item.force_state(Some(ui::Interaction::FocusVisible)))
            .prefix(div().w(px(20.)).h(px(30.)).flex_none().child(self.cover(book, CoverSize::Tiny)))
            .when(!author.is_empty(), |item| item.detail(author))
            .when_some(place, |item, place| item.trailing(place))
            .when(!status.is_empty(), |item| item.trailing(status))
            .large()
            .on_click(open_listener(path, cx));
        self.cursor_mark(item, ringed, false)
    }

    /// A row with the reveal marker when the cursor is on it (`rail`: the
    /// sidebar's scroll, else the shelf's).
    fn cursor_mark(&self, row: impl IntoElement, ringed: bool, rail: bool) -> AnyElement {
        if !ringed {
            return row.into_any_element();
        }
        let scroll = if rail { &self.keys.rail_scroll } else { &self.keys.list_scroll };
        div().relative().child(row).child(self.keys.reveal.marker(scroll)).into_any_element()
    }
}

impl Render for BooksPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.positions_seen != store::positions_revision() {
            self.positions_seen = store::positions_revision();
            self.refresh(cx);
        }
        let c = *ui::colors(cx);
        self.row_bounds.borrow_mut().clear();
        let width = f32::from(self.width.get());
        let narrow = width <= NARROW;
        let rail_shown = self.rail && !narrow;
        let main = width - if rail_shown { RAIL_WIDTH } else { 0. };
        let pad = if narrow { 20. } else { 28. };
        let reading: HashSet<usize> = (0..self.books.len()).filter(|&b| self.in_progress(b)).collect();
        let body = self.body();
        let header = self.header(&body, narrow, narrow || !self.rail || rail_shown, cx);
        let Body { reading: continuing, stacks, sections, results } = body;
        let total: usize = sections.iter().map(|s| s.books.len()).sum();
        let (sections, page, pages) = self.paged(sections);
        self.keys.pages = pages;

        // The keyboard's stops, in reading order, then the cursor among them.
        let list = self.list || results.is_some();
        let mut slots: Vec<super::books_keys::Slot> = Vec::new();
        let mut block = |items: Vec<super::books_keys::Item>, columns: usize, section: bool| {
            let (start, len) = (slots.len(), items.len());
            slots.extend(items.into_iter().map(|item| super::books_keys::Slot { item, start, len, columns, section }));
        };

        // The shelf: `repeat(auto-fill, minmax(min(150px, 100%), 1fr))`.
        let gap_x = if narrow { 18. } else { 28. };
        let min = if narrow { 120. } else { 150. };
        let inner = (main - 2. * pad).max(min);
        let columns = (((inner + gap_x) / (min + gap_x)).floor() as usize).max(1);
        let card_width = ((inner - gap_x * (columns - 1) as f32) / columns as f32).min(200.);
        let continue_width = ((inner - 28.) / 3.).max(250.).min(inner);
        // Folder tiles: `repeat(auto-fill, minmax(250px, 1fr))`, 12 px apart.
        let stack_columns = (((inner + 12.) / (250. + 12.)).floor() as usize).max(1);
        let stack_width = ((inner - 12. * (stack_columns - 1) as f32) / stack_columns as f32).min(360.);
        let continue_columns = (((inner + 14.) / (continue_width + 14.)).floor() as usize).max(1);
        {
            use super::books_keys::Item;
            if !continuing.is_empty() {
                block(continuing.iter().map(|&b| Item::Book(self.books[b].path.clone())).collect(), continue_columns, false);
            }
            if !stacks.is_empty() && page == 0 {
                block(stacks.iter().map(|&f| Item::Folder(self.shelf.folders[f].path.clone())).collect(), stack_columns, false);
            }
            for section in &sections {
                block(
                    section.books.iter().map(|&b| Item::Book(self.books[b].path.clone())).collect(),
                    if list { 1 } else { columns },
                    true,
                );
            }
        }
        self.settle_cursor(slots);
        let cursor = self.cursor_at(window);
        let rail_cursor = self.rail_cursor_at(window);
        let mut at = 0usize;
        let mut next_ringed = || {
            let ringed = cursor == Some(at);
            at += 1;
            ringed
        };

        let mut content: Vec<AnyElement> = Vec::new();
        if let Some(count) = results {
            let scoped = !self.search_all && self.folder().is_some();
            let place = if scoped {
                self.folder().map(|f| format!(" in {}", self.shelf.folders[f].name)).unwrap_or_default()
            } else {
                " in all books".to_owned()
            };
            content.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_style(ui::Type::BodyStrong)
                            .text_color(c.foreground)
                            .child(format!("{count} {}{place}", if count == 1 { "result" } else { "results" })),
                    )
                    .when(scoped, |this| {
                        this.child(ui::Button::new("books-search-all").label("Search all books").link().on_click(cx.listener(
                            |this, _, _, cx| {
                                this.search_all = true;
                                this.page = 0;
                                this.load_visible(cx);
                                cx.notify();
                            },
                        )))
                    })
                    .into_any_element(),
            );
        }
        if !continuing.is_empty() {
            let cards: Vec<AnyElement> = continuing.iter().map(|&b| self.continue_card(b, continue_width, next_ringed(), cx)).collect();
            content.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .when(self.view == View::Home, |this| this.child(ui::SectionHeader::new("Continue reading")))
                    .child(div().flex().flex_wrap().gap(px(14.)).children(cards))
                    .into_any_element(),
            );
        }
        if !stacks.is_empty() && page == 0 {
            let tiles: Vec<AnyElement> = stacks.iter().map(|&f| self.stack(f, stack_width, &reading, next_ringed(), cx)).collect();
            content.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(ui::SectionHeader::new("Folders"))
                    .child(div().flex().flex_wrap().gap(px(12.)).children(tiles))
                    .into_any_element(),
            );
        }
        for section in &sections {
            let items: Vec<AnyElement> = if list {
                section.books.iter().map(|&b| self.row(b, results.is_some() || self.nested, section.series, next_ringed(), cx)).collect()
            } else {
                section.books.iter().map(|&b| self.card(b, card_width, section.series, next_ringed(), cx)).collect()
            };
            let books = if list {
                div().flex().flex_col().gap(px(2.)).children(items)
            } else {
                div().flex().flex_wrap().gap_x(px(gap_x)).gap_y(px(if narrow { 28. } else { 36. })).children(items)
            };
            content.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .when_some(section.title.clone(), |this, title| this.child(ui::SectionHeader::new(title)))
                    .child(books)
                    .into_any_element(),
            );
        }
        let nothing = continuing.is_empty() && stacks.is_empty() && sections.is_empty();
        if nothing {
            let (title, description) = if results.is_some() {
                ("No matching books", "Try another title, author or folder.")
            } else if self.books.is_empty() {
                ("Your library starts here", "Add an EPUB file anywhere in your vault. Open it here or from Files to start reading.")
            } else if self.view == View::Reading {
                ("Nothing in progress", "Books you have started and not finished show here.")
            } else {
                ("No books here", "This folder has no books.")
            };
            content.push(
                div()
                    .min_h(px(250.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ui::EmptyState::new(title).icon("book-open").description(description))
                    .into_any_element(),
            );
        }

        let width_cell = self.width.clone();
        // Beside the shelf when there's room; over it, on request, when not.
        let rail = (rail_shown || (narrow && self.rail_over)).then(|| self.rail(&reading, narrow, rail_cursor, cx));
        let (beside, over) = if narrow { (None, rail) } else { (rail, None) };
        let bounds_cell = self.keys.bounds.clone();
        Self::key_listeners(div().id("books-pane"), cx)
            .key_context("BooksPane")
            .track_focus(&self.keys.focus)
            // A click on the shelf gives it the keys (fields and controls take their own).
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if !this.keys.focus.contains_focused(window, cx) {
                        window.focus(&this.keys.focus, cx);
                    }
                }),
            )
            .relative()
            .size_full()
            .flex()
            .bg(c.surface)
            .text_color(c.foreground)
            .child(
                canvas(
                    move |bounds, _, _| {
                        width_cell.set(bounds.size.width);
                        bounds_cell.set(bounds);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .children(beside)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(
                        div()
                            .id("books-list")
                            .track_scroll(&self.keys.list_scroll)
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .pt(px(22.))
                            .px(px(pad))
                            .pb(px(40.))
                            .flex()
                            .flex_col()
                            .gap(px(32.))
                            .children(content),
                    )
                    .when(pages > 1, |this| {
                        this.child(
                            div()
                                .flex()
                                .justify_between()
                                .items_center()
                                .py(px(10.))
                                .px(px(pad))
                                .border_t_1()
                                .border_color(c.border)
                                .text_style(ui::Type::Small)
                                .text_color(c.muted_foreground)
                                .child(format!("{total} {}", if total == 1 { "book" } else { "books" }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(10.))
                                        .child(
                                            ui::Button::new("books-previous")
                                                .icon("chevron-left")
                                                .quiet()
                                                .disabled(page == 0)
                                                .on_click(cx.listener(|this, _, _, cx| this.turn_page(-1, cx))),
                                        )
                                        .child(format!("{} / {pages}", page + 1))
                                        .child(
                                            ui::Button::new("books-next")
                                                .icon("chevron-right")
                                                .quiet()
                                                .disabled(page + 1 >= pages)
                                                .on_click(cx.listener(|this, _, _, cx| this.turn_page(1, cx))),
                                        ),
                                ),
                        )
                    }),
            )
            .children(over)
            .children(self.render_hints(cx))
    }
}

/// Opens a book on click, keeping its tab (`openNote(path, { ...linkOptions(event), keep: true })`).
fn open_listener(path: String, cx: &mut Context<BooksPane>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |_, event: &ClickEvent, _, cx| {
        let options = crate::host::LinkOptions { keep: true, ..crate::host::LinkOptions::from_modifiers(event.modifiers()) };
        cx.emit(BooksPaneEvent::Open { path: path.clone(), options });
    })
}
