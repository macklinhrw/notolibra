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
pub mod field;
pub mod index;
pub mod leveldb;
pub mod outline;
pub mod palette;
pub mod prefs;
pub mod saved;
pub mod search;

#[cfg(target_os = "macos")]
pub mod check;

use crate::appearance::colors;
use crate::workspace::LinkOptions;
use gpui_kit::*;
use note_model::palette::Var;
use serde_json::{Map, Value};

/// Key bindings and the palette's window layer.
pub fn init(cx: &mut App) {
    palette::register(cx);
    outline::init(cx);
    calendar::init(cx);
}

/// The UI font (`-apple-system` in `:root`).
pub const UI_FONT: &str = ".SystemUIFont";

/// The theme roles the tool panes draw with, named after the CSS variables.
#[derive(Clone, Copy)]
pub struct Pal {
    pub window: Hsla,
    pub sidebar: Hsla,
    pub pane: Hsla,
    pub note_surface: Hsla,
    pub hover: Hsla,
    pub hover_text: Hsla,
    pub border: Hsla,
    pub control_border: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub note_link: Hsla,
    pub warning: Hsla,
    pub list_hover: Hsla,
    pub list_hover_text: Hsla,
    pub tool_active: Hsla,
    pub tool_active_text: Hsla,
    pub tool_hover: Hsla,
    pub tool_hover_text: Hsla,
    pub quiet_hover: Hsla,
}

impl Pal {
    pub fn new(cx: &App) -> Pal {
        let c = colors(cx);
        Pal {
            window: c[Var::Window],
            sidebar: c[Var::Sidebar],
            pane: c[Var::Pane],
            note_surface: c[Var::NoteSurface],
            hover: c[Var::Hover],
            hover_text: c[Var::HoverText],
            border: c[Var::Border],
            control_border: c[Var::ControlBorder],
            text: c[Var::Text],
            muted: c[Var::Muted],
            accent: c[Var::Accent],
            accent_soft: c[Var::AccentSoft],
            note_link: c[Var::NoteLink],
            warning: c[Var::Warning],
            list_hover: c[Var::ListHover],
            list_hover_text: c[Var::ListHoverText],
            tool_active: c[Var::ToolActiveSurface],
            tool_active_text: c[Var::ToolActiveText],
            tool_hover: c[Var::ToolHover],
            tool_hover_text: c[Var::ToolHoverText],
            quiet_hover: c[Var::QuietHover],
        }
    }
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
    /// Activates an open tab (`activateTab`).
    ActivateTab(String),
    /// The palette closed.
    Close,
}

impl EventEmitter<ToolEvent> for search::SearchView {}
impl EventEmitter<ToolEvent> for saved::SavedPane {}
impl EventEmitter<ToolEvent> for activity::ActivityPane {}
impl EventEmitter<ToolEvent> for outline::OutlinePane {}
impl EventEmitter<ToolEvent> for calendar::CalendarPane {}
impl EventEmitter<ToolEvent> for palette::SearchPalette {}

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
