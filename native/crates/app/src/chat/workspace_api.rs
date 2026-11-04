//! What the Chat applet (and Learn, which embeds it) asks of the workspace
//! hosting its panes: `@`'s sources, a book's place, a web page's text,
//! records for ⌘L, and the workspace's state to share. The app implements
//! [`ChatWorkspace`] (`crate::workspace::WorkspaceHandle`) and hands it to
//! the panes it makes.

use chat_model::ContextRecord;
use gpui_kit::*;
use std::rc::Rc;

/// A web page open in a browser tab, for `@`.
#[derive(Clone, Debug, PartialEq)]
pub struct WebPageSource {
    /// The browser pane's id.
    pub tab: String,
    pub title: String,
    pub url: String,
    /// It is its group's active tab, in a group on screen.
    pub visible: bool,
}

/// What `@` offers besides the vault's files.
#[derive(Clone, Debug, Default)]
pub struct MentionSources {
    /// Web pages open in browser tabs, those on screen first.
    pub pages: Vec<WebPageSource>,
    /// Open terminals: (terminal id, title).
    pub terminals: Vec<(String, String)>,
    /// Vault-relative paths of files open in tabs, most recently viewed first.
    pub open: Vec<String>,
    /// The tab the user is on: of the tabs `@` lists, one on screen, the
    /// one viewed last (Macklin, October 22, 2026: "the current tab i have
    /// open/focused should go to top").
    pub current: Option<CurrentTab>,
    /// Where each open book's reader is: (path, "chapter · page · %").
    pub places: Vec<(String, String)>,
}

/// The tab `@` lists first ([`MentionSources::current`]).
#[derive(Clone, Debug, PartialEq)]
pub enum CurrentTab {
    /// A browser pane's id.
    Page(String),
    /// A terminal's id.
    Terminal(String),
    /// A file's vault path.
    File(String),
}

/// The workspace as chat panes see it.
pub trait ChatWorkspace {
    /// The host's general interface (`crate::host`).
    fn host(&self) -> crate::host::Host;
    /// Open web pages, terminals and files, for the composer's `@` menu.
    fn mention_sources(&self, cx: &App) -> MentionSources;
    /// An open book's reader: its title and the spread on screen.
    fn book_place(&self, path: &str, cx: &App) -> Option<(String, epub_engine::book::SpreadInfo)>;
    /// The page in browser tab `tab` (at `url`) as Markdown.
    fn read_web_page(&self, tab: &str, url: &str, cx: &App) -> Task<Result<crate::web_views::PageText, String>>;
    /// Fills in what ⌘L's records captured (a selection, a terminal's text…).
    fn capture_chat_records(&self, records: Vec<ContextRecord>, cx: &App) -> Vec<ContextRecord>;
    /// The workspace's tabs, for a chat that shares them.
    fn chat_workspace_state(&self, cx: &App) -> String;
}

pub type Workspace = Rc<dyn ChatWorkspace>;

/// Where a book chip's place is read from the book, off the UI thread
/// (`app_tools::readers::book_place`, registered at startup): the chapter
/// number, the chapter count, the offset in the chapter and the page's text.
pub type BookReader = fn(&std::path::Path, &str, &str, &str, &str) -> Option<(usize, usize, usize, String)>;

static BOOK_READER: std::sync::OnceLock<BookReader> = std::sync::OnceLock::new();

pub fn set_book_reader(reader: BookReader) {
    let _ = BOOK_READER.set(reader);
}

pub fn read_book_place(vault: &std::path::Path, path: &str, cfi: &str, start: &str, end: &str) -> Option<(usize, usize, usize, String)> {
    BOOK_READER.get().and_then(|read| read(vault, path, cfi, start, end))
}
