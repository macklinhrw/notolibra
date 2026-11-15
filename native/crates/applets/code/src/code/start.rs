//! The Code applet's home page (November 2026 redesign, after the Books
//! library's "Folder rail", `crate::epub::books`): the vault's code as
//! folders, with what was worked on last up front.
//!
//! - **Sidebar:** Go to folder, Home, Recent, the Code folder (when it
//!   isn't a top folder already), then the
//!   folders holding code as a tree (the Books library's [`Shelf`]: from the
//!   deepest folder holding every file, chains folded, sort prefixes
//!   hidden), each with its file count. Clicking a folder opens it; clicking
//!   the open one folds or unfolds it. Settings at the bottom. At 800 px and
//!   narrower (under 560 px left for the page) the sidebar folds away by
//!   itself, and its button shows it over the page.
//! - **Home:** a new file in the Code folder, Recent (eight), the top
//!   folders as tiles, and files outside any folder.
//! - **Recent:** every file, last opened in Code or edited first.
//! - **A folder:** its trail, its folders as tiles, then its files, by name
//!   or last edit. New file creates there.
//! - **Search:** names and paths, within the folder shown, else everywhere.
//! - **Noise:** JSON files and build output (`node_modules`, `target`,
//!   `build`, `dist`, `__pycache__` and the like) are hidden unless "Show
//!   data and build files" is on (remembered in the support folder).
//!
//! Recently opened files are kept per vault in the support folder
//! (`code-recent.json`, fifty at most).

use super::CodePaneEvent;
use crate::shelf::{Shelf, natural};
use ::ui::prelude::*;
use ::ui::{InputEvent, InputState};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

impl EventEmitter<CodePaneEvent> for CodeStart {}

const RAIL_WIDTH: f32 = 240.;
const NARROW: f32 = 800.;
const HOME_RECENT: usize = 8;
/// Recent folders in the sidebar.
const RECENT_FOLDERS: usize = 5;
const LIST_LIMIT: usize = 300;
/// Folders whose files are generated or installed, not written.
const BUILD_FOLDERS: &[&str] =
    &["node_modules", "target", "build", "_build", "dist", "out", "__pycache__", "venv", ".venv", "site-packages", "vendor", "coverage"];

/// What the home page shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum View {
    Home,
    Recent,
    /// A folder, by its path ([`crate::shelf::Folder::path`]).
    Folder(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Order {
    Name,
    Edited,
}

struct CodeFile {
    path: String,
    /// Last change on disk, in ms.
    modified: i64,
}

pub struct CodeStart {
    vault: PathBuf,
    name: Entity<InputState>,
    /// The extension for a name typed without one (`None`: no extension).
    language: Option<&'static str>,
    error: Option<String>,
    /// Every code file in the vault (noise included), by path.
    files: Vec<String>,
    all: Vec<CodeFile>,
    /// The files shown (noise left out unless `show_all`), indices into `all`.
    shown: Vec<usize>,
    shelf: Shelf,
    /// When each file was last opened in Code, in ms.
    opened: HashMap<String, i64>,
    /// When each folder was last shown here, in ms.
    visited: HashMap<String, i64>,
    /// A file whose folder to show once the files are listed (the Code
    /// home button of a file's tab).
    reveal: Option<String>,
    show_all: bool,
    view: View,
    order: Order,
    /// The new-file form, in a folder (always on Home).
    creating: bool,
    search: Entity<::ui::TextInput>,
    query: String,
    goto: Entity<::ui::TextInput>,
    goto_query: String,
    goto_selected: usize,
    /// Unfolded folders in the sidebar, by path.
    open: BTreeSet<String>,
    rail: bool,
    rail_over: bool,
    width: Rc<Cell<Pixels>>,
    _subscriptions: Vec<Subscription>,
}

// Remembered between runs, in the support folder.

fn support_file(name: &str) -> Option<PathBuf> {
    crate::vaults::support_dir().map(|d| d.join(name))
}

fn write_support(name: &str, text: &str) {
    if let Some(dir) = crate::vaults::support_dir() {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join(name), text);
    }
}

/// The language last used for a new file (`code:new-language`; `none`
/// for no extension).
fn remembered_language() -> Option<&'static str> {
    let saved = support_file("code-new-language").and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    if saved.trim() == "none" {
        return None;
    }
    Some(code_model::CODE_LANGUAGES.iter().find(|l| l.id == saved.trim()).map_or("python", |l| l.id))
}

/// A typed name split at its extension: the name without it and the
/// extension (lowercased, `""` when there is none).
fn split_extension(name: &str) -> (&str, String) {
    let name = name.trim().trim_end_matches('/');
    let extension = code_model::extension_of(name);
    if extension.is_empty() { (name, extension) } else { (&name[..name.len() - extension.len() - 1], extension) }
}

/// What the New file menu's choices do.
#[derive(Clone, Copy)]
enum Kind {
    /// The extension typed in the name, which no language claims.
    Typed,
    Language(&'static str),
    NoExtension,
}

fn show_all_saved() -> bool {
    support_file("code-home-all").and_then(|f| std::fs::read_to_string(f).ok()).is_some_and(|t| t.trim() == "1")
}

fn read_recent() -> serde_json::Map<String, serde_json::Value> {
    support_file("code-recent.json")
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// When each file in `vault` was last opened in Code.
pub(super) fn opened_files(vault: &Path) -> HashMap<String, i64> {
    let all = read_recent();
    let Some(list) = all.get(&vault.to_string_lossy().into_owned()).and_then(|v| v.as_array()) else { return HashMap::new() };
    list.iter().filter_map(|entry| Some((entry.get("path")?.as_str()?.to_owned(), entry.get("at")?.as_i64()?))).collect()
}

/// Notes a file opened in a Code pane, for Recent.
pub fn record_open(vault: &Path, path: &str) {
    if super::service::TEST_LOG.lock().unwrap().is_some() {
        return;
    }
    let mut all = read_recent();
    let key = vault.to_string_lossy().into_owned();
    let mut list: Vec<(String, i64)> = all
        .get(&key)
        .and_then(|v| v.as_array())
        .map(|list| list.iter().filter_map(|e| Some((e.get("path")?.as_str()?.to_owned(), e.get("at")?.as_i64()?))).collect())
        .unwrap_or_default();
    list.retain(|(p, _)| p != path);
    list.insert(0, (path.to_owned(), now_ms()));
    list.truncate(50);
    all.insert(key, serde_json::Value::Array(list.into_iter().map(|(path, at)| serde_json::json!({ "path": path, "at": at })).collect()));
    write_support("code-recent.json", &serde_json::Value::Object(all).to_string());
}

/// A bookmarked folder (by its sidebar path, [`crate::shelf::Folder::path`])
/// or file (vault-relative).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bookmark {
    pub path: String,
    pub folder: bool,
}

/// Every vault's bookmarks (`code-bookmarks.json`), read once: the status
/// bar asks on every redraw.
static BOOKMARKS: std::sync::Mutex<Option<serde_json::Map<String, serde_json::Value>>> = std::sync::Mutex::new(None);

fn with_bookmarks<T>(f: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>) -> T) -> T {
    let mut cache = BOOKMARKS.lock().unwrap();
    let all = cache.get_or_insert_with(|| {
        support_file("code-bookmarks.json")
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    });
    f(all)
}

/// The vault's bookmarks, in the order they were added.
pub fn bookmarks(vault: &Path) -> Vec<Bookmark> {
    with_bookmarks(|all| {
        let Some(list) = all.get(&vault.to_string_lossy().into_owned()).and_then(|v| v.as_array()) else { return Vec::new() };
        list.iter()
            .filter_map(|entry| Some(Bookmark { path: entry.get("path")?.as_str()?.to_owned(), folder: entry.get("folder")?.as_bool()? }))
            .collect()
    })
}

pub fn is_bookmarked(vault: &Path, path: &str, folder: bool) -> bool {
    bookmarks(vault).iter().any(|b| b.path == path && b.folder == folder)
}

/// Adds the bookmark, or removes it when it is set.
pub fn toggle_bookmark(vault: &Path, path: &str, folder: bool) {
    let mut list = bookmarks(vault);
    match list.iter().position(|b| b.path == path && b.folder == folder) {
        Some(at) => {
            list.remove(at);
        }
        None => list.push(Bookmark { path: path.to_owned(), folder }),
    }
    let text = with_bookmarks(|all| {
        all.insert(
            vault.to_string_lossy().into_owned(),
            serde_json::Value::Array(list.into_iter().map(|b| serde_json::json!({ "path": b.path, "folder": b.folder })).collect()),
        );
        serde_json::Value::Object(all.clone()).to_string()
    });
    // Checks keep their bookmarks in memory.
    if super::service::TEST_LOG.lock().unwrap().is_none() {
        write_support("code-bookmarks.json", &text);
    }
}

/// When each folder in `vault` was last shown on the home page
/// (`code-recent-folders.json`).
fn visited_folders(vault: &Path) -> HashMap<String, i64> {
    let all: serde_json::Map<String, serde_json::Value> = support_file("code-recent-folders.json")
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let Some(list) = all.get(&vault.to_string_lossy().into_owned()).and_then(|v| v.as_array()) else { return HashMap::new() };
    list.iter().filter_map(|entry| Some((entry.get("path")?.as_str()?.to_owned(), entry.get("at")?.as_i64()?))).collect()
}

fn record_visit(vault: &Path, path: &str, at: i64) {
    if super::service::TEST_LOG.lock().unwrap().is_some() {
        return;
    }
    let mut all: serde_json::Map<String, serde_json::Value> = support_file("code-recent-folders.json")
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let mut list: Vec<(String, i64)> = visited_folders(vault).into_iter().filter(|(p, _)| p != path).collect();
    list.push((path.to_owned(), at));
    list.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    list.truncate(20);
    all.insert(
        vault.to_string_lossy().into_owned(),
        serde_json::Value::Array(list.into_iter().map(|(path, at)| serde_json::json!({ "path": path, "at": at })).collect()),
    );
    write_support("code-recent-folders.json", &serde_json::Value::Object(all).to_string());
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// JSON, and anything inside build output.
fn is_noise(path: &str) -> bool {
    code_model::language_of(path).is_some_and(|l| l.id == "json")
        || path.split('/').rev().skip(1).any(|segment| BUILD_FOLDERS.contains(&segment))
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn plural(count: usize, word: &str) -> String {
    format!("{count} {word}{}", if count == 1 { "" } else { "s" })
}

impl CodeStart {
    pub fn new(vault: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> CodeStart {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("two_sum, Cargo.toml or Interview Prep/two_sum"));
        let mut subscriptions = vec![cx.subscribe_in(&name, window, |this, _, event: &InputEvent, _, cx| match event {
            InputEvent::PressEnter { .. } => this.create(cx),
            InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
        })];
        let weak = cx.entity().downgrade();
        let search = cx.new(|cx| {
            let changed = weak.clone();
            let mut input = ::ui::TextInput::new("Search code", "", window, cx, move |text, _, cx| {
                let _ = changed.update(cx, |this, cx| {
                    this.query = text;
                    cx.notify();
                });
            });
            let keys = weak.clone();
            input.on_key(move |key, window, cx| {
                key == ::ui::InputKey::Escape && keys.update(cx, |this, cx| this.clear_search(window, cx)).is_ok()
            });
            input
        });
        let goto = cx.new(|cx| {
            let changed = weak.clone();
            let mut input = ::ui::TextInput::new("Go to folder…", "", window, cx, move |text, _, cx| {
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
        // Files come and go with the vault (the index's events).
        let service = crate::index::IndexService::of(&vault, cx);
        subscriptions.push(cx.subscribe(&service, |this, _, change: &std::sync::Arc<vault_index::Change>, cx| {
            if change.initial || change.entries.iter().any(|p| code_model::is_code_path(p) || this.opened.contains_key(p)) {
                this.refresh(cx);
            }
        }));
        let opened = opened_files(&vault);
        let visited = visited_folders(&vault);
        let mut this = CodeStart {
            vault,
            name,
            language: remembered_language(),
            error: None,
            files: Vec::new(),
            all: Vec::new(),
            shown: Vec::new(),
            shelf: Shelf::build(&[]),
            opened,
            visited,
            reveal: None,
            show_all: show_all_saved(),
            view: View::Home,
            order: Order::Name,
            creating: false,
            search,
            query: String::new(),
            goto,
            goto_query: String::new(),
            goto_selected: 0,
            open: BTreeSet::new(),
            rail: true,
            rail_over: false,
            width: Rc::new(Cell::new(px(900.))),
            _subscriptions: subscriptions,
        };
        this.refresh(cx);
        this
    }

    /// Lists the vault's code files on a background thread.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let vault = self.vault.clone();
        let task = cx.background_spawn(async move { super::code_entries(&vault) });
        cx.spawn(async move |this, cx| {
            let entries = task.await;
            let _ = this.update(cx, |this, cx| {
                this.files = entries.iter().map(|(path, _)| path.clone()).collect();
                this.all = entries.into_iter().map(|(path, modified)| CodeFile { path, modified }).collect();
                this.opened = opened_files(&this.vault);
                this.rebuild();
                if let Some(path) = this.reveal.take() {
                    this.show_folder_of(&path);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The shown files and their folders, after the files or the noise
    /// switch change.
    fn rebuild(&mut self) {
        self.shown = (0..self.all.len()).filter(|&i| self.show_all || !is_noise(&self.all[i].path)).collect();
        let paths: Vec<String> = self.shown.iter().map(|&i| self.all[i].path.clone()).collect();
        self.shelf = Shelf::build(&paths);
        if let View::Folder(path) = &self.view
            && self.shelf.find(path).is_none_or(|f| f == 0)
        {
            self.view = View::Home;
        }
    }

    /// Shows the folder holding `path` (a vault file), now if the files are
    /// listed, else once they are.
    pub fn reveal(&mut self, path: String, cx: &mut Context<Self>) {
        if self.all.is_empty() {
            self.reveal = Some(path);
        } else {
            self.show_folder_of(&path);
            cx.notify();
        }
    }

    fn show_folder_of(&mut self, path: &str) {
        let Some(at) = self.shown.iter().position(|&f| self.all[f].path == path) else { return };
        let folder = self.shelf.folder_of[at];
        if folder != 0 {
            self.view = View::Folder(self.shelf.folders[folder].path.clone());
            self.unfold_to(folder);
        }
    }

    /// Unfolds the sidebar down to a folder.
    fn unfold_to(&mut self, folder: usize) {
        for f in self.shelf.trail(folder).into_iter().skip(1) {
            if !self.shelf.folders[f].children.is_empty() {
                self.open.insert(self.shelf.folders[f].path.clone());
            }
        }
    }

    /// Recently used folders, newest first: shown here or holding a file
    /// last opened in Code.
    fn recent_folders(&self) -> Vec<usize> {
        let mut at: HashMap<usize, i64> = HashMap::new();
        for (i, &f) in self.shown.iter().enumerate() {
            if let Some(&when) = self.opened.get(&self.all[f].path) {
                let folder = self.shelf.folder_of[i];
                let entry = at.entry(folder).or_default();
                *entry = (*entry).max(when);
            }
        }
        for (path, &when) in &self.visited {
            if let Some(folder) = self.shelf.find(path) {
                let entry = at.entry(folder).or_default();
                *entry = (*entry).max(when);
            }
        }
        at.remove(&0);
        let mut folders: Vec<(usize, i64)> = at.into_iter().collect();
        folders.sort_by_key(|&(f, when)| (std::cmp::Reverse(when), f));
        folders.into_iter().take(RECENT_FOLDERS).map(|(f, _)| f).collect()
    }

    fn toggle_bookmark(&mut self, path: &str, folder: bool, cx: &mut Context<Self>) {
        toggle_bookmark(&self.vault, path, folder);
        cx.notify();
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name.read(cx).focus_handle(cx)
    }

    /// `codeFolder || defaultCodeFolder`, without its slashes.
    fn code_folder(cx: &App) -> String {
        let folder = &crate::appearance::settings(cx).code_folder;
        if folder.is_empty() { code_model::DEFAULT_CODE_FOLDER.to_owned() } else { folder.trim_matches('/').to_owned() }
    }

    fn folder(&self) -> Option<usize> {
        match &self.view {
            View::Folder(path) => self.shelf.find(path),
            _ => None,
        }
    }

    /// The folder on disk a shelf folder's files are in (a chain's inner one).
    fn disk_path(&self, f: usize) -> String {
        let folder = &self.shelf.folders[f];
        match folder.parent {
            Some(_) => {
                let parent = folder.path.rsplit_once('/').map_or("", |(p, _)| p);
                if parent.is_empty() { folder.disk.clone() } else { format!("{parent}/{}", folder.disk) }
            }
            None => folder.path.clone(),
        }
    }

    /// Where New file puts the file: the folder shown, else the Code folder.
    fn target(&self, cx: &App) -> String {
        self.folder().map(|f| self.disk_path(f)).filter(|p| !p.is_empty()).unwrap_or_else(|| Self::code_folder(cx))
    }

    /// `create`: the file from its template in the target folder, opened at
    /// the template's cursor.
    pub fn create(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().to_string();
        if name.trim().is_empty() {
            return;
        }
        let folder = self.target(cx);
        // An empty target is the vault root ("" would mean the default Code folder).
        let folder = if folder.is_empty() { "/".to_owned() } else { folder };
        match code_model::create_code_file(&self.vault, &name, self.language, &folder) {
            Ok(created) => {
                self.error = None;
                write_support("code-new-language", self.language.unwrap_or("none"));
                // Files of any type are Code's once opened there (Recent, folders).
                record_open(&self.vault, &created.path);
                self.opened.insert(created.path.clone(), now_ms());
                self.refresh(cx);
                cx.emit(CodePaneEvent::OpenFile { path: created.path, location: Some((created.line, created.character)) });
            }
            Err(error) => self.error = Some(error.message),
        }
        cx.notify();
    }

    fn go(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        let view = match view {
            View::Folder(path) if self.shelf.find(&path).is_none_or(|f| f == 0) => View::Home,
            view => view,
        };
        if let View::Folder(path) = &view
            && let Some(folder) = self.shelf.find(path)
        {
            self.unfold_to(folder);
            let now = now_ms();
            self.visited.insert(path.clone(), now);
            record_visit(&self.vault, path, now);
        }
        if self.view != view {
            self.creating = false;
            self.error = None;
        }
        self.view = view;
        self.rail_over = false;
        if !self.query.is_empty() {
            self.clear_search(window, cx);
        }
        cx.notify();
    }

    /// A sidebar folder clicked: open it, or fold and unfold it when open.
    fn choose_folder(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let has_children = self.shelf.find(&path).is_some_and(|f| !self.shelf.folders[f].children.is_empty());
        if self.view == View::Folder(path.clone()) && self.query.is_empty() && has_children {
            if !self.open.remove(&path) {
                self.open.insert(path);
            }
            cx.notify();
        } else {
            self.go(View::Folder(path), window, cx);
        }
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.query.clear();
        self.search.update(cx, |input, cx| input.set_text("", window, cx));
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

    fn goto_key(&mut self, key: ::ui::InputKey, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let hits = self.goto_hits();
        match key {
            ::ui::InputKey::Down if !hits.is_empty() => self.goto_selected = (self.goto_selected + 1).min(hits.len() - 1),
            ::ui::InputKey::Up if !hits.is_empty() => self.goto_selected = self.goto_selected.saturating_sub(1),
            ::ui::InputKey::Enter { .. } => {
                let Some(&folder) = hits.get(self.goto_selected) else { return true };
                let path = self.shelf.folders[folder].path.clone();
                self.clear_goto(window, cx);
                self.go(View::Folder(path), window, cx);
            }
            ::ui::InputKey::Escape if !self.goto_query.is_empty() => self.clear_goto(window, cx),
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

    fn set_show_all(&mut self, on: bool, cx: &mut Context<Self>) {
        self.show_all = on;
        write_support("code-home-all", if on { "1" } else { "0" });
        self.rebuild();
        cx.notify();
    }

    fn toggle_rail(&mut self, cx: &mut Context<Self>) {
        if f32::from(self.width.get()) <= NARROW {
            self.rail_over = !self.rail_over;
        } else {
            self.rail = !self.rail;
        }
        cx.notify();
    }

    // What the files say.

    fn path(&self, file: usize) -> &str {
        &self.all[file].path
    }

    /// Last opened in Code or edited, whichever is later.
    fn touched(&self, file: usize) -> i64 {
        let entry = &self.all[file];
        self.opened.get(&entry.path).copied().unwrap_or(0).max(entry.modified)
    }

    /// Shown files, most recently touched first.
    fn recent(&self) -> Vec<usize> {
        let mut files = self.shown.clone();
        files.sort_by_key(|&f| std::cmp::Reverse(self.touched(f)));
        files
    }

    /// Indices into `all` of a shelf folder's own files, or every file under it.
    fn files_in(&self, folder: usize, nested: bool) -> Vec<usize> {
        let books = if nested { self.shelf.books_under(folder) } else { self.shelf.folders[folder].books.clone() };
        books.into_iter().map(|b| self.shown[b]).collect()
    }

    fn sorted(&self, mut files: Vec<usize>) -> Vec<usize> {
        match self.order {
            Order::Name => files.sort_by(|&a, &b| natural(file_name(self.path(a)), file_name(self.path(b)))),
            Order::Edited => files.sort_by_key(|&f| std::cmp::Reverse(self.touched(f))),
        }
        files
    }

    /// Search hits within the folder shown (or everywhere), newest first.
    fn search_hits(&self) -> Vec<usize> {
        let terms: Vec<String> = self.query.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let scope = match self.folder() {
            Some(f) => self.files_in(f, true),
            None => self.shown.clone(),
        };
        let mut hits: Vec<(u8, usize)> = scope
            .into_iter()
            .filter_map(|f| {
                let path = self.path(f).to_lowercase();
                let name = file_name(&path);
                if !terms.iter().all(|t| path.contains(t.as_str())) {
                    return None;
                }
                Some((if terms.iter().all(|t| name.contains(t.as_str())) { 0 } else { 1 }, f))
            })
            .collect();
        hits.sort_by_key(|&(score, f)| (score, std::cmp::Reverse(self.touched(f))));
        hits.into_iter().map(|(_, f)| f).take(LIST_LIMIT).collect()
    }

    /// The most common languages under a folder, at most two.
    fn languages_under(&self, folder: usize) -> String {
        let mut counts: HashMap<&'static str, usize> = HashMap::new();
        for f in self.files_in(folder, true) {
            let path = self.path(f);
            let name = if code_model::is_notebook_path(path) { Some("Notebook") } else { code_model::language_of(path).map(|l| l.name) };
            if let Some(name) = name {
                *counts.entry(name).or_default() += 1;
            }
        }
        let mut counts: Vec<_> = counts.into_iter().collect();
        counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        counts.into_iter().take(2).map(|(name, _)| name).collect::<Vec<_>>().join(" · ")
    }

    pub fn set_for_test(&mut self, name: &str, language: Option<&'static str>, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |state, cx| state.set_value(name.to_owned(), window, cx));
        self.language = language;
    }

    /// Every code file found, noise included.
    pub fn files_for_test(&self) -> &[String] {
        &self.files
    }

    /// The files the page shows (noise hidden unless asked for).
    pub fn shown_for_test(&self) -> Vec<String> {
        self.shown.iter().map(|&f| self.all[f].path.clone()).collect()
    }

    /// The view shown: `home`, `recent` or the folder's path.
    pub fn view_for_test(&self) -> String {
        match &self.view {
            View::Home => "home".into(),
            View::Recent => "recent".into(),
            View::Folder(path) => path.clone(),
        }
    }

    /// The sidebar's Recent folders, by path.
    pub fn recent_folders_for_test(&self) -> Vec<String> {
        self.recent_folders().into_iter().map(|f| self.shelf.folders[f].path.clone()).collect()
    }

    /// Shows the sidebar over a narrow page, as its button does.
    pub fn show_rail_for_test(&mut self, cx: &mut Context<Self>) {
        self.rail = true;
        self.rail_over = true;
        cx.notify();
    }

    /// Goes to a folder, as a click in the sidebar does.
    pub fn go_for_test(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.go(View::Folder(path.to_owned()), window, cx);
    }

    pub fn error_for_test(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

// Drawing.

impl CodeStart {
    fn rail(&self, overlay: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = *::ui::colors(cx);
        let mut rows: Vec<AnyElement> = Vec::new();
        let searching = !self.query.trim().is_empty();
        if !self.goto_query.trim().is_empty() {
            let hits = self.goto_hits();
            if hits.is_empty() {
                rows.push(
                    div().px_3().py_2().text_style(Type::Small).text_color(c.muted_foreground).child("No folders match").into_any_element(),
                );
            }
            for (index, &f) in hits.iter().enumerate() {
                let folder = &self.shelf.folders[f];
                let parent = folder.parent.map(|p| self.shelf.location(p)).unwrap_or_default();
                let path = folder.path.clone();
                rows.push(
                    ListItem::new(("code-goto", index), folder.name.clone())
                        .icon("folder")
                        .when(!parent.is_empty(), |item| item.detail(parent))
                        .trailing(folder.total.to_string())
                        .force_state((index == self.goto_selected).then_some(::ui::Interaction::Hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.clear_goto(window, cx);
                            this.go(View::Folder(path.clone()), window, cx);
                        }))
                        .into_any_element(),
                );
            }
        } else {
            let place = |id: &'static str, label: String, icon: &'static str, count: Option<usize>, view: View, cx: &mut Context<Self>| {
                ListItem::new(id, label)
                    .icon(icon)
                    .selected(self.view == view && !searching)
                    .when_some(count, |item, n| item.trailing(n.to_string()))
                    .on_click(cx.listener(move |this, _, window, cx| this.go(view.clone(), window, cx)))
                    .into_any_element()
            };
            rows.push(SectionHeader::new("Code").overline().px_2().pt_2().pb_1().into_any_element());
            rows.push(place("code-home", "Home".into(), "house", Some(self.shown.len()), View::Home, cx));
            rows.push(place("code-recent", "Recent".into(), "clock", None, View::Recent, cx));
            let code_folder = Self::code_folder(cx);
            // A shortcut to the Code folder when the tree doesn't show it at the top.
            if let Some(f) = self.shelf.find(&code_folder).filter(|&f| self.shelf.folders[f].depth > 1) {
                let total = self.shelf.folders[f].total;
                rows.push(place(
                    "code-folder",
                    self.shelf.folders[f].name.clone(),
                    "folder-code",
                    Some(total),
                    View::Folder(code_folder),
                    cx,
                ));
            }
            if !self.shelf.folders.is_empty() {
                rows.push(SectionHeader::new("Bookmarks").overline().px_2().pt_4().pb_1().into_any_element());
                let marks = self.bookmark_rows(cx);
                if marks.is_empty() {
                    rows.push(
                        div()
                            .px_2()
                            .pb_1()
                            .text_style(Type::Caption)
                            .text_color(c.muted_foreground)
                            .child("Hover a folder or file and click its bookmark to keep it here.")
                            .into_any_element(),
                    );
                }
                rows.extend(marks);
                let recent = self.recent_folders();
                if !recent.is_empty() {
                    rows.push(SectionHeader::new("Recent folders").overline().px_2().pt_4().pb_1().into_any_element());
                    for f in recent {
                        rows.push(self.folder_row("code-recent-folder", f, "folder-clock", cx));
                    }
                }
            }
            if !self.shelf.folders.is_empty() && !self.shelf.folders[0].children.is_empty() {
                let root = &self.shelf.folders[0].path;
                let label = if root.is_empty() { "vault".to_owned() } else { format!("{root}/") };
                rows.push(
                    SectionHeader::new("Folders")
                        .overline()
                        .action(
                            div()
                                .text_style(Type::Caption)
                                .text_color(c.muted_foreground)
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .max_w(px(140.))
                                .child(label),
                        )
                        .px_2()
                        .pt_4()
                        .pb_1()
                        .into_any_element(),
                );
                let mut folders = Vec::new();
                self.visit_tree(0, &mut |f| folders.push(f));
                for f in folders {
                    rows.push(self.tree_row(f, cx));
                }
            }
        }
        div()
            .id("code-rail")
            .w(px(RAIL_WIDTH))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(c.surface_sunken)
            .border_r_1()
            .border_color(c.border)
            .when(overlay, |this| this.absolute().top_0().left_0().bottom_0().shadow_lg())
            .child(div().p_2().child(TextField::input(&self.goto).leading_icon("search").cleanable()))
            .child(div().id("code-tree").flex_1().min_h_0().overflow_y_scroll().px_1p5().pb_3().flex().flex_col().children(rows))
            .child(
                div().p_1p5().border_t_1().border_color(c.border).child(
                    ListItem::new("code-settings", "Code settings")
                        .icon("settings-2")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(CodePaneEvent::OpenSettings))),
                ),
            )
    }

    /// The sidebar's bookmarks that still exist: folders, then files.
    fn bookmark_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let marks = bookmarks(&self.vault);
        let mut rows = Vec::new();
        for mark in marks.iter().filter(|m| m.folder) {
            if let Some(f) = self.shelf.find(&mark.path).filter(|&f| f != 0) {
                rows.push(self.folder_row("code-bookmark-folder", f, "folder", cx));
            }
        }
        for mark in marks.iter().filter(|m| !m.folder && self.files.contains(&m.path)) {
            let path = mark.path.clone();
            let folder = path.rsplit_once('/').map(|(p, _)| p.to_owned()).unwrap_or_default();
            let open = path.clone();
            rows.push(
                ListItem::new(SharedString::from(format!("code-bookmark-file-{path}")), file_name(&path).to_owned())
                    .icon(if code_model::is_notebook_path(&path) { "notebook" } else { "file-code" })
                    .when(!folder.is_empty(), |item| item.detail(folder))
                    .hover_action(self.bookmark_button(SharedString::from(format!("code-unmark-file-{path}")), &path, false, cx))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(CodePaneEvent::OpenFile { path: open.clone(), location: None })))
                    .into_any_element(),
            );
        }
        rows
    }

    /// A folder outside the tree (a bookmark, a recent one): its name, where
    /// it is, its file count.
    fn folder_row(&self, id: &'static str, f: usize, icon: &str, cx: &mut Context<Self>) -> AnyElement {
        let folder = &self.shelf.folders[f];
        let parent = folder.parent.filter(|&p| p != 0).map(|p| self.shelf.location(p)).unwrap_or_default();
        let path = folder.path.clone();
        ListItem::new((id, f), folder.name.clone())
            .icon(icon)
            .when(!parent.is_empty(), |item| item.detail(parent))
            .selected(self.view == View::Folder(path.clone()) && self.query.trim().is_empty())
            .trailing(folder.total.to_string())
            .hover_action(self.bookmark_button(SharedString::from(format!("{id}-mark-{f}")), &path, true, cx))
            .on_click(cx.listener(move |this, _, window, cx| this.go(View::Folder(path.clone()), window, cx)))
            .into_any_element()
    }

    /// Bookmark or Remove bookmark, for a folder or file.
    fn bookmark_button(&self, id: impl Into<ElementId>, path: &str, folder: bool, cx: &mut Context<Self>) -> Button {
        let set = is_bookmarked(&self.vault, path, folder);
        let path = path.to_owned();
        Button::new(id)
            .when(set, |b| b.leading(Icon::filled("bookmark")))
            .when(!set, |b| b.icon("bookmark"))
            .quiet()
            .xsmall()
            .tooltip(if set { "Remove bookmark" } else { "Bookmark" })
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.toggle_bookmark(&path, folder, cx);
            }))
    }

    /// The folders open in the sidebar, depth first.
    fn visit_tree(&self, folder: usize, visit: &mut impl FnMut(usize)) {
        for &child in &self.shelf.folders[folder].children {
            visit(child);
            if self.open.contains(&self.shelf.folders[child].path) {
                self.visit_tree(child, visit);
            }
        }
    }

    fn tree_row(&self, f: usize, cx: &mut Context<Self>) -> AnyElement {
        let folder = &self.shelf.folders[f];
        let open = self.open.contains(&folder.path);
        let has_children = !folder.children.is_empty();
        let path = folder.path.clone();
        ListItem::new(("code-tree-row", f), folder.name.clone())
            .tree(has_children.then_some(open))
            .indent(folder.depth.saturating_sub(1))
            .icon(if open && has_children { "folder-open" } else { "folder" })
            .selected(self.view == View::Folder(folder.path.clone()) && self.query.trim().is_empty())
            .trailing(folder.total.to_string())
            .hover_action(self.bookmark_button(("code-tree-mark", f), &path, true, cx))
            .on_click(cx.listener(move |this, _, window, cx| this.choose_folder(path.clone(), window, cx)))
            .into_any_element()
    }

    fn header(&self, narrow: bool, rail_button: bool, cx: &mut Context<Self>) -> Div {
        let c = *::ui::colors(cx);
        let folder = self.folder();
        let (title, meta) = match (&self.view, folder) {
            (View::Folder(_), Some(f)) => {
                let folder = &self.shelf.folders[f];
                let mut meta = plural(folder.total, "file");
                if !folder.children.is_empty() {
                    meta.push_str(&format!(" · {}", plural(folder.children.len(), "folder")));
                }
                (folder.name.clone(), meta)
            }
            (View::Recent, _) => ("Recent".to_owned(), "Opened or edited, newest first".to_owned()),
            _ => ("Code".to_owned(), plural(self.shown.len(), "file")),
        };
        let crumbs = folder.map(|f| {
            let trail = self.shelf.trail(f);
            let last = trail.len() - 1;
            div().flex().flex_wrap().items_center().gap(px(2.)).ml(px(-6.)).children(trail.into_iter().enumerate().map(|(i, t)| {
                let name = if i == 0 { "Code".to_owned() } else { self.shelf.folders[t].name.clone() };
                if i == last {
                    return div().px(px(6.)).text_style(Type::Small).text_color(c.foreground).child(name).into_any_element();
                }
                let view = if i == 0 { View::Home } else { View::Folder(self.shelf.folders[t].path.clone()) };
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        Button::new(("code-crumb", i))
                            .label(name)
                            .ghost()
                            .xsmall()
                            .text_color(c.muted_foreground)
                            .on_click(cx.listener(move |this, _, window, cx| this.go(view.clone(), window, cx))),
                    )
                    .child(div().text_style(Type::Caption).text_color(c.muted_foreground).child("›"))
                    .into_any_element()
            }))
        });
        let in_folder = folder.is_some();
        let order = match self.order {
            Order::Name => 0,
            Order::Edited => 1,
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
                            Button::new("code-rail-toggle")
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
                                    .text_style(Type::Heading)
                                    .text_color(c.foreground)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(title),
                            )
                            .child(div().text_style(Type::Small).text_color(c.muted_foreground).whitespace_nowrap().child(meta)),
                    )
                    .when_some(folder.map(|f| self.shelf.folders[f].path.clone()), |this, path| {
                        this.child(self.bookmark_button("code-folder-mark", &path, true, cx))
                    })
                    .child(div().flex_1())
                    .child(TextField::input(&self.search).leading_icon("search").cleanable().w(px(220.)).when(narrow, |this| this.w_full()))
                    .when(self.view != View::Home, |this| {
                        this.child(
                            Button::new("code-new")
                                .label("New file")
                                .icon("file-plus-corner")
                                .outline()
                                .small()
                                .selected(self.creating)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.creating = !this.creating;
                                    this.error = None;
                                    if this.creating {
                                        let handle = this.name.read(cx).focus_handle(cx);
                                        window.focus(&handle, cx);
                                    }
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.))
                    .when(in_folder, |this| {
                        this.child(Segmented::new("code-order").segments(["Name", "Edited"]).selected(order).small().on_change(
                            cx.listener(|this, index: &usize, _, cx| {
                                this.order = if *index == 1 { Order::Edited } else { Order::Name };
                                cx.notify();
                            }),
                        ))
                    })
                    .child(
                        Switch::new("code-show-all")
                            .label("Show data and build files")
                            .checked(self.show_all)
                            .on_change(cx.listener(|this, on: &bool, _, cx| this.set_show_all(*on, cx))),
                    ),
            )
    }

    /// New file: a name (subfolders and any extension allowed), a type,
    /// Create. The name's own extension decides the type; the menu shows it,
    /// and choosing another type rewrites the extension. A name without one
    /// gets the menu's type, or none ("Makefile").
    fn create_card(&self, home: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = *::ui::colors(cx);
        let typed = self.name.read(cx).value().to_string();
        let empty = typed.trim().is_empty();
        let target = self.target(cx);
        let (_, extension) = split_extension(&typed);
        let detected =
            (!extension.is_empty()).then(|| code_model::CODE_LANGUAGES.iter().find(|l| l.extensions.contains(&extension.as_str())));
        let mut labels: Vec<String> = Vec::new();
        let mut kinds: Vec<Kind> = Vec::new();
        if let Some(None) = detected {
            labels.push(format!(".{extension} file"));
            kinds.push(Kind::Typed);
        }
        for language in &code_model::CODE_LANGUAGES {
            labels.push(format!("{} (.{})", language.name, language.extensions[0]));
            kinds.push(Kind::Language(language.id));
        }
        labels.push("No extension".into());
        kinds.push(Kind::NoExtension);
        let chosen = match detected {
            Some(Some(language)) => Some(language.id),
            Some(None) => None,
            None => self.language,
        };
        let selected = match (detected, chosen) {
            (Some(None), _) => Some(0),
            (_, Some(id)) => kinds.iter().position(|k| matches!(k, Kind::Language(l) if *l == id)),
            (_, None) => Some(kinds.len() - 1),
        };
        let select = Select::new("code-new-language").options(labels).selected(selected).w(px(170.)).on_change(cx.listener(
            move |this, index: &usize, window, cx| {
                let typed = this.name.read(cx).value().to_string();
                let (stem, extension) = split_extension(&typed);
                let renamed = match kinds[*index] {
                    Kind::Typed => None,
                    Kind::Language(id) => {
                        this.language = Some(id);
                        let language = code_model::language(id);
                        (!extension.is_empty() && !language.extensions.contains(&extension.as_str()))
                            .then(|| format!("{stem}.{}", language.extensions[0]))
                    }
                    Kind::NoExtension => {
                        this.language = None;
                        (!extension.is_empty()).then(|| stem.to_owned())
                    }
                };
                if let Some(renamed) = renamed {
                    this.name.update(cx, |state, cx| state.set_value(renamed, window, cx));
                }
                this.error = None;
                cx.notify();
            },
        ));
        let folder = target.trim_matches('/');
        let file = code_model::new_file_name(&typed, self.language);
        let creates = if folder.is_empty() { file } else { format!("{folder}/{file}") };
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(16.))
            .rounded(px(10.))
            .bg(c.surface_sunken)
            .border_1()
            .border_color(c.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(Icon::new("file-plus-corner").size(IconSize::Sm).color(c.muted_foreground))
                    .child(div().text_style(Type::BodyStrong).text_color(c.foreground).child("New file"))
                    .child(
                        div()
                            .text_style(Type::Small)
                            .text_color(c.muted_foreground)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(format!("in {target}/")),
                    )
                    .child(div().flex_1())
                    .when(home, |this| {
                        this.child(
                            Button::new("code-folder-setting")
                                .label("Change folder")
                                .link()
                                .small()
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(CodePaneEvent::OpenSettings))),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .items_center()
                    .child(div().flex_1().min_w_0().child(TextField::new(&self.name)))
                    .child(select)
                    .child(
                        Button::new("code-create")
                            .label("Create")
                            .primary()
                            .disabled(empty)
                            .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
                    ),
            )
            .when(!empty && self.error.is_none(), |this| {
                this.child(
                    div()
                        .text_style(Type::Caption)
                        .text_color(c.muted_foreground)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(format!("Creates {creates}")),
                )
            })
            .when_some(self.error.clone(), |this, error| this.child(Callout::new(error).tone(Tone::Warning)))
            .into_any_element()
    }

    fn tile(&self, f: usize, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let c = *::ui::colors(cx);
        let folder = &self.shelf.folders[f];
        let mut detail = plural(folder.total, "file");
        if !folder.children.is_empty() {
            detail.push_str(&format!(" · {}", plural(folder.children.len(), "folder")));
        }
        let languages = self.languages_under(f);
        let latest = self.files_in(f, true).into_iter().map(|file| self.touched(file)).max().unwrap_or(0);
        let path = folder.path.clone();
        let hover = c.list_hover;
        div()
            .id(("code-tile", f))
            .w(px(width))
            .flex()
            .items_center()
            .gap(px(12.))
            .p(px(12.))
            .rounded(px(10.))
            .bg(c.surface_sunken)
            .border_1()
            .border_color(c.border)
            .hover(move |s| s.bg(hover))
            .cursor_pointer()
            .child(
                div()
                    .size(px(36.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .bg(c.surface)
                    .border_1()
                    .border_color(c.border)
                    .child(Icon::new("folder").color(c.muted_foreground)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .min_w_0()
                    .child(
                        div()
                            .text_style(Type::BodyStrong)
                            .text_color(c.foreground)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(folder.name.clone()),
                    )
                    .child(
                        div()
                            .text_style(Type::Small)
                            .text_color(c.muted_foreground)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(detail),
                    )
                    .child(
                        div()
                            .text_style(Type::Caption)
                            .text_color(c.muted_foreground)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(
                                [languages, if latest > 0 { crate::clock::ago(latest, now_ms()) } else { String::new() }]
                                    .into_iter()
                                    .filter(|s| !s.is_empty())
                                    .collect::<Vec<_>>()
                                    .join(" · "),
                            ),
                    ),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.go(View::Folder(path.clone()), window, cx)))
            .into_any_element()
    }

    /// A file: its name, where it is (`located`), its language and when it
    /// was last touched.
    fn row(&self, file: usize, located: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = *::ui::colors(cx);
        let path = self.path(file).to_owned();
        let name = file_name(&path).to_owned();
        let folder = path.rsplit_once('/').map(|(p, _)| p.to_owned()).unwrap_or_default();
        let notebook = code_model::is_notebook_path(&path);
        let language: SharedString = if notebook {
            "Notebook".into()
        } else {
            code_model::language_of(&path).map_or_else(|| code_model::extension_of(&path).to_uppercase().into(), |l| l.name.into())
        };
        let touched = self.touched(file);
        let when = if touched > 0 { crate::clock::ago(touched, now_ms()) } else { String::new() };
        let mono = SharedString::from(crate::code::MONO);
        ListItem::new(SharedString::from(format!("code-file-{path}")), name)
            .icon(if notebook {
                "notebook"
            } else if language == "JSON" {
                "file-braces"
            } else {
                "file-code"
            })
            .when(located && !folder.is_empty(), |item| item.detail(folder))
            .trailing(div().w(px(76.)).text_style(Type::Caption).text_color(c.muted_foreground).child(language))
            .trailing(div().w(px(64.)).text_style(Type::Caption).text_color(c.muted_foreground).flex().justify_end().child(when))
            .font_family(mono)
            .hover_action(self.bookmark_button(SharedString::from(format!("code-file-mark-{path}")), &path, false, cx))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(CodePaneEvent::OpenFile { path: path.clone(), location: None })))
            .into_any_element()
    }

    fn section(title: Option<String>, action: Option<AnyElement>, body: impl IntoElement) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .when_some(title, |this, title| {
                let header = SectionHeader::new(title);
                this.child(match action {
                    Some(action) => header.action(action),
                    None => header,
                })
            })
            .child(body)
            .into_any_element()
    }

    fn list(rows: Vec<AnyElement>) -> Div {
        div().flex().flex_col().gap(px(1.)).children(rows)
    }
}

impl Render for CodeStart {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *::ui::colors(cx);
        let width = f32::from(self.width.get());
        let narrow = width <= NARROW;
        let rail_shown = self.rail && !narrow;
        let main = width - if rail_shown { RAIL_WIDTH } else { 0. };
        let pad = if narrow { 20. } else { 28. };
        let header = self.header(narrow, narrow || !self.rail || rail_shown, cx);
        // Folder tiles: `repeat(auto-fill, minmax(230px, 1fr))`, 12 px apart.
        let inner = (main - 2. * pad).max(200.);
        let columns = (((inner + 12.) / (230. + 12.)).floor() as usize).max(1);
        let tile_width = ((inner - 12. * (columns - 1) as f32) / columns as f32).min(340.);
        let tiles = |this: &Self, folders: &[usize], cx: &mut Context<Self>| {
            div().flex().flex_wrap().gap(px(12.)).children(folders.iter().map(|&f| this.tile(f, tile_width, cx)).collect::<Vec<_>>())
        };

        let mut content: Vec<AnyElement> = Vec::new();
        let loaded = !self.shelf.folders.is_empty();
        if !self.query.trim().is_empty() {
            let hits = self.search_hits();
            let place = self.folder().map(|f| format!(" in {}", self.shelf.folders[f].name)).unwrap_or_default();
            let rows: Vec<AnyElement> = hits.iter().map(|&f| self.row(f, true, cx)).collect();
            if rows.is_empty() {
                content.push(
                    div()
                        .min_h(px(220.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(EmptyState::new("No matching files").icon("file-code").description("Try another name or folder."))
                        .into_any_element(),
                );
            } else {
                content.push(Self::section(Some(format!("{}{place}", plural(hits.len(), "result"))), None, Self::list(rows)));
            }
        } else {
            match self.view.clone() {
                View::Home => {
                    content.push(self.create_card(true, cx));
                    let recent: Vec<usize> = self.recent().into_iter().take(HOME_RECENT).collect();
                    if !recent.is_empty() {
                        let rows = recent.iter().map(|&f| self.row(f, true, cx)).collect();
                        let all = Button::new("code-recent-all")
                            .label("Show all")
                            .link()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.go(View::Recent, window, cx)))
                            .into_any_element();
                        content.push(Self::section(Some("Recent".into()), Some(all), Self::list(rows)));
                    }
                    if loaded {
                        let top = self.shelf.folders[0].children.clone();
                        if !top.is_empty() {
                            content.push(Self::section(Some("Folders".into()), None, tiles(self, &top, cx)));
                        }
                        let loose = self.sorted(self.files_in(0, false));
                        if !loose.is_empty() {
                            let rows = loose.iter().take(LIST_LIMIT).map(|&f| self.row(f, false, cx)).collect();
                            let root = &self.shelf.folders[0].path;
                            content.push(Self::section(
                                Some(if root.is_empty() { "Not in a folder".into() } else { format!("In {root}") }),
                                None,
                                Self::list(rows),
                            ));
                        }
                    }
                    if loaded && self.shown.is_empty() {
                        let hidden = self.all.len();
                        let description = if hidden > 0 {
                            format!("{} hidden as data or build files.", plural(hidden, "file"))
                        } else {
                            "Create one above, or add code files anywhere in your vault.".into()
                        };
                        content.push(
                            div()
                                .min_h(px(200.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(EmptyState::new("No code yet").icon("code-xml").description(description))
                                .into_any_element(),
                        );
                    }
                }
                View::Recent => {
                    let rows: Vec<AnyElement> = self.recent().into_iter().take(LIST_LIMIT).map(|f| self.row(f, true, cx)).collect();
                    if rows.is_empty() {
                        content.push(
                            div()
                                .min_h(px(220.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(EmptyState::new("Nothing yet").icon("clock").description("Files you open or edit show here."))
                                .into_any_element(),
                        );
                    } else {
                        content.push(Self::list(rows).into_any_element());
                    }
                }
                View::Folder(_) => {
                    if self.creating {
                        content.push(self.create_card(false, cx));
                    }
                    if let Some(f) = self.folder() {
                        let children = self.shelf.folders[f].children.clone();
                        if !children.is_empty() {
                            content.push(Self::section(Some("Folders".into()), None, tiles(self, &children, cx)));
                        }
                        let files = self.sorted(self.files_in(f, false));
                        if !files.is_empty() {
                            let rows = files.iter().take(LIST_LIMIT).map(|&file| self.row(file, false, cx)).collect();
                            content.push(Self::section((!children.is_empty()).then(|| "Files".into()), None, Self::list(rows)));
                        }
                    }
                }
            }
        }

        let width_cell = self.width.clone();
        let entity = cx.entity().downgrade();
        // Beside the page when there's room; over it, on request, when not.
        let rail = (rail_shown || (narrow && self.rail_over)).then(|| self.rail(narrow, cx));
        let (beside, over) = if narrow { (None, rail) } else { (rail, None) };
        div()
            .id("code-start")
            .relative()
            .size_full()
            .flex()
            .bg(c.surface)
            .text_color(c.foreground)
            .child(
                canvas(
                    move |bounds, _, cx| {
                        // The rail and the tile columns follow the width, so
                        // lay out again as soon as the pane is resized.
                        if bounds.size.width != width_cell.get() {
                            width_cell.set(bounds.size.width);
                            let entity = entity.clone();
                            cx.defer(move |cx| {
                                let _ = entity.update(cx, |_, cx| cx.notify());
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .children(beside)
            .child(
                div().flex_1().min_w_0().h_full().flex().flex_col().child(header).child(
                    div()
                        .id("code-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .pt(px(22.))
                        .px(px(pad))
                        .pb(px(40.))
                        .child(div().w_full().max_w(px(1100.)).flex().flex_col().gap(px(28.)).children(content)),
                ),
            )
            .children(over)
    }
}
