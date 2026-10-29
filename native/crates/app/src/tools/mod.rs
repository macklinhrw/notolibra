//! The navigation tool panes: Search (docked and the ⌘K palette with Open
//! tabs), Bookmarks, Recent files, Recent notes and References (Activity),
//! Outline and Calendar, as the Electron app's registry has them
//! (`src/workspace/registry.tsx`, `launcher-applets.ts`).
//!
//! Each tool is its own view, so its frames never rebuild the workspace or a
//! note (see README, "Scrolling hitches"); lists are virtualized. The
//! workspace hosts them through `workspace/tools_host.rs`: it mounts a view
//! per pane kind, saves the state each view reports in the pane's
//! descriptor (the Electron keys, so layouts restore in either app), and
//! carries out what a view asks (open a note, jump to a heading, create a
//! daily note).
//!
//! | Module | Electron source |
//! | --- | --- |
//! | [`index`] | `KnowledgeIndex`'s search and activity, the vault catalog |
//! | [`prefs`], [`leveldb`] | `src/explorer/preferences.tsx` (`localStorage['explorer:<root>']`) |
//! | [`search`] | `src/search/SearchView.tsx`, `SearchPane.tsx`, `search.css` |
//! | [`palette`] | `SearchDialog.tsx`, `OpenTabsView.tsx`, `src/workspace/open-tabs.ts` |
//! | [`saved`] | `FileExplorer`'s Bookmarks and Recent files tabs |
//! | [`activity`] | `src/workspace/ActivityPane.tsx`, `activity.css` |
//! | [`outline`] | `src/workspace/OutlinePane.tsx`, `OutlineDepth.tsx`, `panes.css` |
//! | [`calendar`] | `src/calendar/CalendarPane.tsx`, `calendar.css` |

pub mod activity;
pub mod calendar;
pub mod index;
pub mod lens;
pub mod lens_chrome;
pub mod lens_model;
pub mod leveldb;
pub mod open_tabs;
pub mod outline;
pub mod palette;
pub mod prefs;
pub mod saved;
pub mod search;

#[cfg(target_os = "macos")]
pub mod check;

use crate::workspace::LinkOptions;
use gpui_kit::*;
use serde_json::{Map, Value};

/// Key bindings and the palette's window layer.
pub fn init(cx: &mut App) {
    palette::register(cx);
    outline::init(cx);
    calendar::init(cx);
}



/// What a tool pane asks of its host.
#[derive(Clone, Debug)]
pub enum ToolEvent {
    /// Saves keys of the pane's state (`panes.patch(id, state)`).
    State(Map<String, Value>),
    /// `openNote(path, options, origin)`: a vault-relative path.
    OpenNote { path: String, options: LinkOptions },
    /// `openMention`: a note at a byte offset of its file.
    OpenAt { path: String, offset: usize, options: LinkOptions },
    /// `openLink(from, target)`: a tag page, created if missing, then opened.
    OpenLink { from: String, target: String, options: LinkOptions },
    /// `jumpToPosition(pane, position, focus)`: an editor position (the
    /// note's text after its header) in a note pane.
    Jump { pane: String, position: usize, focus: bool },
    /// Opens or creates the daily note for a day (`openDailyNote`).
    OpenDaily { day: String, options: LinkOptions, path: Option<String> },
    /// `createConfigured({ kind, day })`: a periodic note.
    Periodic { kind: note_model::creation::PeriodKind, day: String },
    /// `workspace.create(title)`: a page in the inbox, opened kept.
    CreatePage(String),
    /// Activates an open tab (`activateTab`): pane `pane` of workspace
    /// `workspace` (pane ids can repeat across workspaces), switching to
    /// that workspace first when it isn't shown.
    ActivateTab { workspace: String, pane: String },
    /// Opens a web address in a new tab (the palette's Web results).
    OpenUrl(String),
    /// Launches an applet by its id (`launcher::applets`).
    Launch(&'static str),
    /// The palette closed.
    Close,
}

impl EventEmitter<ToolEvent> for search::SearchView {}
impl EventEmitter<ToolEvent> for saved::SavedPane {}
impl EventEmitter<ToolEvent> for activity::ActivityPane {}
impl EventEmitter<ToolEvent> for outline::OutlinePane {}
impl EventEmitter<ToolEvent> for calendar::CalendarPane {}
impl EventEmitter<ToolEvent> for palette::SearchPalette {}
impl EventEmitter<ToolEvent> for lens::LensSearch {}
impl EventEmitter<ToolEvent> for open_tabs::OpenTabsView {}

/// A mounted tool pane.
#[derive(Clone)]
pub enum ToolView {
    Search(Entity<search::SearchView>),
    Saved(Entity<saved::SavedPane>),
    Activity(Entity<activity::ActivityPane>),
    Outline(Entity<outline::OutlinePane>),
    Calendar(Entity<calendar::CalendarPane>),
    /// The Vault graph (`crate::graph`).
    Graph(Entity<crate::graph::GraphPane>),
    /// The browser's History and Web bookmarks (`crate::browsing`).
    History(Entity<crate::browsing::history_view::HistoryView>),
    WebBookmarks(Entity<crate::browsing::bookmarks_view::BookmarksView>),
    BookmarksBrowser(Entity<crate::browsing::bookmarks_browser::BookmarksBrowser>),
}

impl ToolView {
    pub fn view(&self) -> AnyView {
        match self {
            ToolView::Search(v) => v.clone().into(),
            ToolView::Saved(v) => v.clone().into(),
            ToolView::Activity(v) => v.clone().into(),
            ToolView::Outline(v) => v.clone().into(),
            ToolView::Calendar(v) => v.clone().into(),
            ToolView::Graph(v) => v.clone().into(),
            ToolView::History(v) => v.clone().into(),
            ToolView::WebBookmarks(v) => v.clone().into(),
            ToolView::BookmarksBrowser(v) => v.clone().into(),
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        match self {
            ToolView::Search(v) => v.update(cx, |v, cx| v.focus_input(window, cx)),
            ToolView::Saved(v) => window.focus(&v.read(cx).focus_handle.clone(), cx),
            ToolView::Activity(v) => window.focus(&v.read(cx).focus_handle.clone(), cx),
            ToolView::Outline(v) => v.update(cx, |v, cx| v.focus_tree(window, cx)),
            ToolView::Calendar(v) => v.update(cx, |v, cx| v.focus_grid(window, cx)),
            ToolView::Graph(v) => v.update(cx, |v, cx| v.focus_stage(window, cx)),
            ToolView::History(v) => v.update(cx, |v, cx| v.focus_field(window, cx)),
            ToolView::WebBookmarks(v) => v.update(cx, |v, cx| v.focus_field(window, cx)),
            ToolView::BookmarksBrowser(v) => window.focus(&v.read(cx).focus_handle.clone(), cx),
        }
    }
}

/// The kinds hosted here and their tab icons (`paneDefinition`).
pub const KINDS: &[(&str, &str)] = &[
    ("search", "search"),
    ("bookmarks", "bookmark"),
    ("recent", "rotate-ccw-clock"),
    ("activity", "clock-3"),
    ("references", "network"),
    ("outline", "list-tree"),
    ("calendar", "calendar-days"),
    ("graph", "waypoints"),
    ("history", "clock-fading"),
    ("web-bookmarks", "bookmark"),
    ("bookmarks-browser", "book-marked"),
];

pub fn is_tool(kind: &str) -> bool {
    KINDS.iter().any(|(k, _)| *k == kind)
}

pub fn icon(kind: &str) -> Option<&'static str> {
    KINDS.iter().find(|(k, _)| *k == kind).map(|(_, icon)| *icon)
}

/// One key of pane state.
pub fn patch(key: &str, value: Value) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert(key.to_owned(), value);
    map
}

/// A focus ring: `outline: 2px solid var(--accent)` offset by `offset` px
/// (negative insets it), around a box with `radius`.
pub fn ring(color: Hsla, offset: f32, radius: f32) -> Div {
    div().absolute().top(px(-offset - 2.)).left(px(-offset - 2.)).right(px(-offset - 2.)).bottom(px(-offset - 2.)).border_2().border_color(color).rounded(px(radius + offset + 2.))
}

/// Text runs for `text` with `ranges` (byte ranges) drawn in `mark`, at
/// `weight` (`<mark>`).
pub fn marked_runs(text: &str, ranges: &[(usize, usize)], font: Font, color: Hsla, mark: Hsla) -> Vec<TextRun> {
    let mut runs = Vec::new();
    let mut at = 0;
    let push = |runs: &mut Vec<TextRun>, len: usize, font: Font, color: Hsla| {
        if len > 0 {
            runs.push(TextRun { len, font, color, background_color: None, underline: None, strikethrough: None });
        }
    };
    for &(from, to) in ranges {
        if from < at || to > text.len() {
            continue;
        }
        push(&mut runs, from - at, font.clone(), color);
        push(&mut runs, to - from, Font { weight: FontWeight::SEMIBOLD, ..font.clone() }, mark);
        at = to;
    }
    push(&mut runs, text.len() - at, font, color);
    runs
}

/// `Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric', year:
/// 'numeric', hour: 'numeric', minute: '2-digit' })` in local time:
/// "Oct 18, 2026, 6:15 AM".
pub fn date_time(ms: f64) -> String {
    use chrono::{Datelike as _, TimeZone as _, Timelike as _};
    let Some(local) = chrono::Local.timestamp_millis_opt(ms as i64).single() else { return String::new() };
    let month = &note_model::calendar::MONTH_NAMES[local.month0() as usize][..3];
    let (hour, minute) = (local.hour() as i64, local.minute() as i64);
    format!("{month} {}, {}, {}", local.day(), local.year(), note_model::calendar::clock(hour, minute, None))
}

/// `toLocaleString()` for counts: thousands separated by commas.
pub fn count(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would replace the standard one.
    use super::{count, icon, is_tool};

    #[test]
    fn formats_counts_and_kinds() {
        assert_eq!(count(0), "0");
        assert_eq!(count(1234567), "1,234,567");
        assert_eq!(icon("references"), Some("network"));
        assert!(is_tool("calendar") && !is_tool("files"));
    }
}
