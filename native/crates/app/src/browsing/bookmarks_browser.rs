//! The Bookmarks Browser applet (Applets → Bookmarks Browser): every
//! bookmark note (`browsing::notes`), newest first, a page at a time.
//! Macklin asked for it on October 20, 2026: "a new applet: Bookmarks
//! Browser -- and just simple default view of seeing paginated view of
//! bookmarks sorted by recency".
//!
//! - **Order:** the note's `date` (the day it was bookmarked; an import keeps
//!   the source's), newest first; within a day, the note file's creation
//!   time, newest first (so today's stars keep the order they were made);
//!   then the name. Notes without a date come last.
//! - **Pages** of [`PAGE`], under day headings as Web History has them. The
//!   page is the pane's state (`page`). Newer and Older at the foot, and
//!   ← → while the pane has focus.
//! - **Rows:** the page's icon, the note's name and address, and its folder.
//!   A click opens the page in the recent browser pane (⌘-click: a new tab),
//!   recorded as a bookmark visit; the context menu opens the page, a new
//!   tab, the note, or the bookmark editor.
//! - It reads the in-memory index and follows its revision, as Web
//!   bookmarks does; file times and icons are read off the UI thread.

use super::BrowsingEvent;
use super::ui::Pal;
use crate::icons;
use crate::tools::{ToolEvent, UI_FONT, count, patch};
use browser_data::Transition;
use browser_data::bookmark_notes::BookmarkNote;
use chrono::{Datelike as _, NaiveDate};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Map, Value};
use std::time::{Duration, SystemTime};

/// Bookmarks per page.
pub const PAGE: usize = 50;
const ROW_HEIGHT: f32 = 46.;

impl EventEmitter<BrowsingEvent> for BookmarksBrowser {}
impl EventEmitter<ToolEvent> for BookmarksBrowser {}

actions!(bookmarks_browser, [NewerPage, OlderPage]);

/// The keys, bound in the pane's own context.
pub fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("left", NewerPage, Some("BookmarksBrowser")), KeyBinding::new("right", OlderPage, Some("BookmarksBrowser"))]);
}

#[derive(Clone, Debug)]
struct Entry {
    note: BookmarkNote,
    icon: Option<i64>,
}

#[derive(Clone, Debug)]
enum Row {
    Day(String),
    Entry(usize),
}

pub struct BookmarksBrowser {
    /// Every bookmark, newest first.
    entries: Vec<Entry>,
    page: usize,
    rows: Vec<Row>,
    revision: u64,
    loaded: bool,
    scroll: UniformListScrollHandle,
    pub focus_handle: FocusHandle,
    _poll: Task<()>,
}

/// The day a note was bookmarked, from its `date` property.
fn day_of(note: &BookmarkNote) -> Option<NaiveDate> {
    let date = note.date.as_deref()?;
    NaiveDate::parse_from_str(date.get(..10).unwrap_or(date), "%Y-%m-%d").ok()
}

/// Newest first: the day, then the file's creation time, then the name;
/// notes without a day last.
fn sort(notes: &mut [(BookmarkNote, Option<SystemTime>)]) {
    notes.sort_by(|(a, a_made), (b, b_made)| {
        day_of(b)
            .cmp(&day_of(a))
            .then_with(|| b_made.cmp(a_made))
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
}

/// A day heading, as Web History words them (`browsing::day_label`).
fn day_label(day: Option<NaiveDate>, today: NaiveDate) -> String {
    let Some(day) = day else { return "No date".into() };
    let days = (today - day).num_days();
    match days {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        2..7 => day.format("%A").to_string(),
        _ if day.year_ce() == today.year_ce() => day.format("%A, %B %-d").to_string(),
        _ => day.format("%A, %B %-d, %Y").to_string(),
    }
}

/// How many pages `total` bookmarks fill (at least one).
fn pages(total: usize) -> usize {
    total.div_ceil(PAGE).max(1)
}

impl BookmarksBrowser {
    pub fn new(state: &Map<String, Value>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let page = state.get("page").and_then(Value::as_u64).unwrap_or(0) as usize;
        let poll = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                let Ok(()) = this.update(cx, |this, cx| {
                    if super::notes::index().is_some_and(|index| index.revision() != this.revision) {
                        this.load(cx);
                    }
                }) else {
                    break;
                };
            }
        });
        let mut this = BookmarksBrowser {
            entries: Vec::new(),
            page,
            rows: Vec::new(),
            revision: u64::MAX,
            loaded: false,
            scroll: UniformListScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            _poll: poll,
        };
        this.load(cx);
        this
    }

    /// Reads every bookmark from the index, in order (file times and icons
    /// off the UI thread).
    fn load(&mut self, cx: &mut Context<Self>) {
        let (Some(index), Some(root)) = (super::notes::index(), super::notes::root()) else { return };
        self.revision = index.revision();
        let all = index.all();
        let store = super::store();
        let task = cx.background_executor().spawn(async move {
            let mut notes: Vec<(BookmarkNote, Option<SystemTime>)> = all
                .into_iter()
                .map(|note| {
                    let made = std::fs::metadata(root.join(&note.path)).ok().and_then(|m| m.created().or_else(|_| m.modified()).ok());
                    (note, made)
                })
                .collect();
            sort(&mut notes);
            notes
                .into_iter()
                .map(|(note, _)| {
                    let icon = store.place(&note.url).ok().flatten().and_then(|p| p.icon);
                    Entry { note, icon }
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let entries = task.await;
            let _ = this.update(cx, |this, cx| {
                this.entries = entries;
                this.loaded = true;
                // A page past the end (bookmarks removed) shows the last.
                this.page = this.page.min(pages(this.entries.len()) - 1);
                this.group();
                cx.notify();
            });
        })
        .detach();
    }

    /// The page's rows: day headings between its bookmarks.
    fn group(&mut self) {
        let today = chrono::Local::now().date_naive();
        let start = self.page * PAGE;
        let end = (start + PAGE).min(self.entries.len());
        let mut rows = Vec::with_capacity(PAGE + 8);
        let mut last: Option<Option<NaiveDate>> = None;
        for index in start..end {
            let day = day_of(&self.entries[index].note);
            if last != Some(day) {
                rows.push(Row::Day(day_label(day, today)));
                last = Some(day);
            }
            rows.push(Row::Entry(index));
        }
        self.rows = rows;
    }

    fn show_page(&mut self, page: usize, cx: &mut Context<Self>) {
        let page = page.min(pages(self.entries.len()) - 1);
        if page == self.page {
            return;
        }
        self.page = page;
        cx.emit(ToolEvent::State(patch("page", Value::from(page))));
        self.group();
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn newer(&mut self, _: &NewerPage, _: &mut Window, cx: &mut Context<Self>) {
        self.show_page(self.page.saturating_sub(1), cx);
    }

    fn older(&mut self, _: &OlderPage, _: &mut Window, cx: &mut Context<Self>) {
        self.show_page(self.page + 1, cx);
    }

    fn open(&mut self, index: usize, new_tab: bool, cx: &mut Context<Self>) {
        if let Some(entry) = self.entries.get(index) {
            cx.emit(BrowsingEvent::Open { url: entry.note.url.clone(), transition: Transition::Bookmark, new_tab });
        }
    }

    /// The page shown (from 0), the number of pages, and the page's notes
    /// by name, for verification runs.
    pub fn page_for_test(&self) -> (usize, usize, Vec<String>) {
        let names = self.rows.iter().filter_map(|row| match row {
            Row::Entry(index) => Some(self.entries[*index].note.title.clone()),
            Row::Day(_) => None,
        });
        (self.page, pages(self.entries.len()), names.collect())
    }

    /// Whether the list lags the index, for verification runs.
    pub fn loading_for_test(&self) -> bool {
        !self.loaded || super::notes::index().is_some_and(|index| index.revision() != self.revision)
    }

    /// Older (`true`) or Newer, as the buttons do, for verification runs.
    pub fn turn_for_test(&mut self, older: bool, cx: &mut Context<Self>) {
        self.show_page(if older { self.page + 1 } else { self.page.saturating_sub(1) }, cx);
    }

    /// A bookmark's click, by name, for verification runs.
    pub fn open_for_test(&mut self, title: &str, cx: &mut Context<Self>) {
        if let Some(index) = self.entries.iter().position(|e| e.note.title == title) {
            self.open(index, false, cx);
        }
    }

    fn render_row(&self, index: usize, pal: &Pal, cx: &mut Context<Self>) -> AnyElement {
        let entry_index = match &self.rows[index] {
            Row::Day(day) => {
                return div()
                    .h(px(ROW_HEIGHT))
                    .flex()
                    .items_end()
                    .px(px(12.))
                    .pb(px(8.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.muted)
                    .child(day.clone())
                    .into_any_element();
            }
            Row::Entry(entry_index) => *entry_index,
        };
        let Entry { note, icon } = &self.entries[entry_index];
        let (hover, hover_text) = (pal.list_hover, pal.list_hover_text);
        let group: SharedString = format!("bookmarks-browser-row-{index}").into();
        let icon: AnyElement = match icon.and_then(super::icon_image) {
            Some(image) => img(image).size(px(16.)).flex_none().into_any_element(),
            None => icons::icon("bookmark", 16., pal.muted).group_hover(group.clone(), move |s| s.text_color(hover_text)).into_any_element(),
        };
        let folder = note.folder().rsplit('/').next().unwrap_or_default().to_owned();
        let menu_note = note.clone();
        let entity = cx.entity().downgrade();
        div()
            .id(("bookmarks-browser-row", index))
            .group(group.clone())
            .h(px(ROW_HEIGHT))
            .w_full()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(12.))
            .rounded(px(6.))
            .cursor_pointer()
            .hover(move |s| s.bg(hover).text_color(hover_text))
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if let ClickEvent::Mouse(mouse) = event
                    && mouse.down.button != MouseButton::Left
                {
                    return;
                }
                this.open(entry_index, event.modifiers().secondary(), cx);
            }))
            .child(icon)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::MEDIUM).whitespace_nowrap().overflow_hidden().text_ellipsis().child(note.title.clone()))
                    .child(
                        div()
                            .mt(px(2.))
                            .text_size(px(11.))
                            .text_color(pal.muted)
                            .group_hover(group.clone(), move |s| s.text_color(hover_text))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(browser_data::url::strip_prefix(&note.url).to_owned()),
                    ),
            )
            .when(!folder.is_empty(), |row| {
                row.child(
                    div()
                        .flex_none()
                        .max_w(px(180.))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_size(px(12.))
                        .text_color(pal.muted)
                        .group_hover(group, move |s| s.text_color(hover_text))
                        .child(folder),
                )
            })
            .context_menu(move |menu, _, _| {
                let (open, new_tab, open_note) = (entity.clone(), entity.clone(), entity.clone());
                let (n1, n2) = (menu_note.clone(), menu_note.clone());
                menu.item(PopupMenuItem::new("Open page").icon(icons::menu_icon("globe")).on_click(move |_, _, cx| {
                    let _ = open.update(cx, |this, cx| this.open(entry_index, false, cx));
                }))
                .item(PopupMenuItem::new("Open in new tab").icon(icons::menu_icon("plus")).on_click(move |_, _, cx| {
                    let _ = new_tab.update(cx, |this, cx| this.open(entry_index, true, cx));
                }))
                .item(PopupMenuItem::new("Open note").icon(icons::menu_icon("file-text")).on_click(move |_, _, cx| {
                    let _ = open_note.update(cx, |_, cx| cx.emit(BrowsingEvent::OpenNote(n1.path.clone())));
                }))
                .separator()
                .item(PopupMenuItem::new("Edit…").icon(icons::menu_icon("pencil")).on_click(move |_, window, cx| super::bookmarks_view::open_editor(n2.clone(), window, cx)))
            })
            .into_any_element()
    }

    /// Newer and Older, with where the page is.
    fn render_pager(&self, pal: &Pal, cx: &mut Context<Self>) -> AnyElement {
        let total = self.entries.len();
        let last = pages(total) - 1;
        let start = self.page * PAGE;
        let end = (start + PAGE).min(total);
        let button = |id: &'static str, label: &'static str, enabled: bool, cx: &mut Context<Self>| {
            let (hover, hover_text) = (pal.hover, pal.hover_text);
            div()
                .id(id)
                .px(px(10.))
                .py(px(4.))
                .rounded(px(6.))
                .border_1()
                .border_color(pal.control_border)
                .text_size(px(12.))
                .whitespace_nowrap()
                .when(!enabled, |b| b.opacity(0.4))
                .when(enabled, |b| b.cursor_pointer().hover(move |s| s.bg(hover).text_color(hover_text)))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| match (enabled, id) {
                    (true, "bookmarks-newer") => this.newer(&NewerPage, window, cx),
                    (true, _) => this.older(&OlderPage, window, cx),
                    _ => {}
                }))
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(28.))
            .py(px(12.))
            .border_t_1()
            .border_color(pal.border)
            .child(button("bookmarks-newer", "‹ Newer", self.page > 0, cx))
            .child(div().text_size(px(12.)).text_color(pal.muted).child(if total == 0 {
                String::new()
            } else {
                format!("{}–{} of {} · page {} of {}", count(start + 1), count(end), count(total), count(self.page + 1), count(last + 1))
            }))
            .child(button("bookmarks-older", "Older ›", self.page < last, cx))
            .into_any_element()
    }
}

impl Render for BookmarksBrowser {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = Pal::new(cx);
        let header = div()
            .pt(px(28.))
            .px(px(28.))
            .pb(px(12.))
            .child(div().text_size(px(24.)).line_height(px(36.)).font_weight(FontWeight::SEMIBOLD).child("Bookmarks Browser"))
            .child(div().mt(px(4.)).text_size(px(12.)).line_height(px(18.)).text_color(pal.muted).child("Your bookmarks, newest first."));
        let list: AnyElement = if self.entries.is_empty() {
            div()
                .m_auto()
                .px(px(24.))
                .py(px(32.))
                .flex()
                .flex_col()
                .items_center()
                .text_color(pal.muted)
                .when(self.loaded, |d| {
                    d.child(div().mb(px(8.)).text_color(pal.text).child("No bookmarks yet."))
                        .child(div().text_size(px(11.)).child("Star a page in the browser (⌘D), or import bookmarks in Settings → Web pages."))
                })
                .into_any_element()
        } else {
            let entity = cx.entity();
            uniform_list("bookmarks-browser-rows", self.rows.len(), move |range, _, cx| {
                entity.update(cx, |this, cx| {
                    let pal = Pal::new(cx);
                    range.map(|index| this.render_row(index, &pal, cx)).collect::<Vec<_>>()
                })
            })
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element()
        };
        div()
            .id("bookmarks-browser-pane")
            .key_context("BookmarksBrowser")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::newer))
            .on_action(cx.listener(Self::older))
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(pal.note_surface)
            .text_color(pal.text)
            .font_family(UI_FONT)
            .text_size(px(13.))
            .line_height(relative(1.4))
            .child(header)
            .child(div().flex_1().min_h_0().px(px(16.)).pr(px(15.)).child(list))
            .when(!self.entries.is_empty(), |pane| pane.child(self.render_pager(&pal, cx)))
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would replace the standard one.
    use super::{BookmarkNote, NaiveDate, PAGE, day_label, pages, sort};
    use std::time::{Duration, SystemTime};

    fn note(title: &str, date: Option<&str>) -> BookmarkNote {
        BookmarkNote { path: format!("Web bookmarks/{title}.md"), title: title.into(), url: format!("https://{title}.example/"), tags: Vec::new(), date: date.map(str::to_owned) }
    }

    #[test]
    fn newest_first_then_creation_time_then_name() {
        let at = |s: u64| Some(SystemTime::UNIX_EPOCH + Duration::from_secs(s));
        let mut notes = vec![
            (note("old", Some("2025-01-02")), at(9)),
            (note("undated", None), at(10)),
            (note("today early", Some("2026-10-20")), at(1)),
            (note("today late", Some("2026-10-20")), at(5)),
            (note("b same", Some("2026-10-19")), at(3)),
            (note("a same", Some("2026-10-19T08:00")), at(3)),
        ];
        sort(&mut notes);
        let titles: Vec<&str> = notes.iter().map(|(n, _)| n.title.as_str()).collect();
        assert_eq!(titles, ["today late", "today early", "a same", "b same", "old", "undated"]);
    }

    #[test]
    fn pages_and_headings() {
        assert_eq!((pages(0), pages(1), pages(PAGE), pages(PAGE + 1)), (1, 1, 1, 2));
        let today = NaiveDate::from_ymd_opt(2026, 10, 20).unwrap();
        let day = |d: u32, m: u32, y: i32| Some(NaiveDate::from_ymd_opt(y, m, d).unwrap());
        assert_eq!(day_label(day(20, 10, 2026), today), "Today");
        assert_eq!(day_label(day(19, 10, 2026), today), "Yesterday");
        assert_eq!(day_label(day(16, 10, 2026), today), "Friday");
        assert_eq!(day_label(day(4, 10, 2026), today), "Sunday, October 4");
        assert_eq!(day_label(day(4, 10, 2025), today), "Saturday, October 4, 2025");
        assert_eq!(day_label(None, today), "No date");
    }
}
