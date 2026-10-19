//! The History pane (⇧⌘H, Applets → History, History → Show All History):
//! pages by when they were last visited, under day headings, as Firefox's
//! Library lists them, in the Recent notes pane's layout (`tools::activity`).
//!
//! - A search field filters by words in the address or title (100 ms after
//!   typing stops); the query is the pane's state.
//! - Rows show the page's icon, title, address and time. A click opens the
//!   page in the recent browser pane, ⌘-click in a new tab; the context
//!   menu also deletes the page or forgets its whole site.
//! - Clear history… (and History → Clear Recent History…) removes the last
//!   hour, today or everything.
//! - Pages load 300 at a time as the list scrolls; queries run off the UI
//!   thread, and the list refreshes when the store changes (a visit, an
//!   import).

use super::ui::{self, Pal};
use super::{BrowsingEvent, day_label, time_of_day};
use crate::icons;
use crate::tools::field::Field;
use crate::tools::{ToolEvent, UI_FONT, count, patch};
use browser_data::{HistoryEntry, HistoryQuery, Transition};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Map, Value};
use std::time::Duration;

const PAGE: usize = 300;
const ROW_HEIGHT: f32 = 46.;

impl EventEmitter<BrowsingEvent> for HistoryView {}
impl EventEmitter<ToolEvent> for HistoryView {}

#[derive(Clone, Debug, PartialEq)]
enum Row {
    Day(String),
    Entry(usize),
}

pub struct HistoryView {
    field: Entity<Field>,
    query: String,
    entries: Vec<HistoryEntry>,
    rows: Vec<Row>,
    /// More pages after the last loaded.
    more: bool,
    loading: bool,
    /// Bumped per request; an answer for an older one is dropped.
    serial: u64,
    /// The store's revision the list reflects.
    revision: u64,
    total: i64,
    scroll: UniformListScrollHandle,
    pub focus_handle: FocusHandle,
    _poll: Task<()>,
}

impl HistoryView {
    pub fn new(state: &Map<String, Value>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = state.get("query").and_then(Value::as_str).unwrap_or("").to_owned();
        let weak = cx.entity().downgrade();
        let field = cx.new(|cx| {
            Field::new("Search history", &query, 13., window, cx, move |text, _, cx| {
                let _ = weak.update(cx, |this, cx| this.set_query(text, cx));
            })
        });
        // Follow the store: visits as pages load, deletions, imports.
        let poll = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(700)).await;
                let Ok(()) = this.update(cx, |this, cx| {
                    if super::store().revision() != this.revision && !this.loading {
                        this.load(true, cx);
                    }
                }) else {
                    break;
                };
            }
        });
        let mut this = HistoryView {
            field,
            query,
            entries: Vec::new(),
            rows: Vec::new(),
            more: false,
            loading: false,
            serial: 0,
            revision: 0,
            total: 0,
            scroll: UniformListScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            _poll: poll,
        };
        this.load(true, cx);
        this
    }

    pub fn focus_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::tools::field::focus(&self.field, window, cx);
    }

    fn set_query(&mut self, text: String, cx: &mut Context<Self>) {
        if text == self.query {
            return;
        }
        self.query = text.clone();
        cx.emit(ToolEvent::State(patch("query", Value::String(text))));
        self.serial += 1;
        let serial = self.serial;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(100)).await;
            let _ = this.update(cx, |this, cx| {
                if this.serial == serial {
                    this.load(true, cx);
                }
            });
        })
        .detach();
    }

    /// Loads the first page again (`reset`, keeping as many rows as are
    /// shown), or the next page.
    fn load(&mut self, reset: bool, cx: &mut Context<Self>) {
        self.serial += 1;
        let serial = self.serial;
        self.loading = true;
        let store = super::store();
        let revision = store.revision();
        let query = HistoryQuery {
            text: self.query.clone(),
            after: if reset { None } else { self.entries.last().and_then(|e| Some((e.last_visit?, e.id))) },
            limit: if reset { self.entries.len().max(PAGE) } else { PAGE },
            ..Default::default()
        };
        let limit = query.limit;
        let task = cx.background_executor().spawn(async move { (store.history(&query).unwrap_or_default(), store.history_count().unwrap_or(0)) });
        cx.spawn(async move |this, cx| {
            let (page, total) = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.serial != serial {
                    return;
                }
                this.loading = false;
                this.revision = revision;
                this.total = total;
                this.more = page.len() >= limit;
                if reset {
                    this.entries = page;
                } else {
                    this.entries.extend(page);
                }
                this.group();
                cx.notify();
            });
        })
        .detach();
    }

    /// Day headings between the entries.
    fn group(&mut self) {
        let now = chrono::Local::now();
        let mut rows = Vec::with_capacity(self.entries.len() + 16);
        let mut last_day = String::new();
        for (index, entry) in self.entries.iter().enumerate() {
            let day = entry.last_visit.map(|t| day_label(t, now)).unwrap_or_default();
            if day != last_day {
                rows.push(Row::Day(day.clone()));
                last_day = day;
            }
            rows.push(Row::Entry(index));
        }
        self.rows = rows;
    }

    fn open(&mut self, index: usize, new_tab: bool, cx: &mut Context<Self>) {
        if let Some(entry) = self.entries.get(index) {
            cx.emit(BrowsingEvent::Open { url: entry.url.clone(), transition: Transition::Link, new_tab });
        }
    }

    /// The listed addresses, for verification runs.
    pub fn urls_for_test(&self) -> Vec<String> {
        self.entries.iter().map(|e| e.url.clone()).collect()
    }

    /// Whether a query is running, for verification runs.
    pub fn loading_for_test(&self) -> bool {
        self.loading || super::store().revision() != self.revision
    }

    /// Searches, for verification runs.
    pub fn search_for_test(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Setting the field's text isn't an edit, so it reports no change.
        self.field.update(cx, |field, cx| field.set_text(text, window, cx));
        self.set_query(text.to_owned(), cx);
    }

    /// A row's click, for verification runs.
    pub fn open_for_test(&mut self, url: &str, cx: &mut Context<Self>) {
        if let Some(index) = self.entries.iter().position(|e| e.url == url) {
            self.open(index, false, cx);
        }
    }

    fn render_row(&self, index: usize, pal: &Pal, cx: &mut Context<Self>) -> AnyElement {
        match &self.rows[index] {
            Row::Day(day) => div()
                .h(px(ROW_HEIGHT))
                .flex()
                .items_end()
                .px(px(12.))
                .pb(px(8.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.muted)
                .child(day.clone())
                .into_any_element(),
            Row::Entry(entry_index) => {
                let entry = &self.entries[*entry_index];
                let entry_index = *entry_index;
                let (hover, hover_text) = (pal.list_hover, pal.list_hover_text);
                let group: SharedString = format!("history-row-{index}").into();
                let icon: AnyElement = match entry.icon.and_then(super::icon_image) {
                    Some(image) => img(image).size(px(16.)).flex_none().into_any_element(),
                    None => icons::icon(if entry.bookmarked { "bookmark" } else { "globe" }, 16., pal.muted).group_hover(group.clone(), move |s| s.text_color(hover_text)).into_any_element(),
                };
                let title = if entry.title.is_empty() { entry.url.clone() } else { entry.title.clone() };
                let (url, host) = (entry.url.clone(), entry.host.clone());
                let entity = cx.entity().downgrade();
                div()
                    .id(("history-row", index))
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
                            .child(div().font_weight(FontWeight::MEDIUM).whitespace_nowrap().overflow_hidden().text_ellipsis().child(title))
                            .child(
                                div()
                                    .mt(px(2.))
                                    .text_size(px(11.))
                                    .text_color(pal.muted)
                                    .group_hover(group.clone(), move |s| s.text_color(hover_text))
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(browser_data::url::strip_prefix(&entry.url).to_owned()),
                            ),
                    )
                    .child(div().flex_none().text_size(px(12.)).text_color(pal.muted).group_hover(group, move |s| s.text_color(hover_text)).child(entry.last_visit.map(time_of_day).unwrap_or_default()))
                    .context_menu(move |menu, _, _| {
                        let (open, new_tab) = (entity.clone(), entity.clone());
                        let (delete_url, forget_host) = (url.clone(), host.clone());
                        let menu = menu
                            .item(PopupMenuItem::new("Open").icon(icons::menu_icon("globe")).on_click(move |_, _, cx| {
                                let _ = open.update(cx, |this, cx| this.open(entry_index, false, cx));
                            }))
                            .item(PopupMenuItem::new("Open in new tab").icon(icons::menu_icon("plus")).on_click(move |_, _, cx| {
                                let _ = new_tab.update(cx, |this, cx| this.open(entry_index, true, cx));
                            }))
                            .separator()
                            .item(PopupMenuItem::new("Delete page").icon(icons::menu_icon("trash")).on_click(move |_, _, _| {
                                let url = delete_url.clone();
                                super::submit(move |store| {
                                    let _ = store.delete_place(&url);
                                });
                            }));
                        if forget_host.is_empty() {
                            menu
                        } else {
                            menu.item(PopupMenuItem::new(format!("Forget about {forget_host}")).icon(icons::menu_icon("eraser")).on_click(move |_, _, _| {
                                let host = forget_host.clone();
                                super::submit(move |store| {
                                    let _ = store.delete_host(&host);
                                });
                            }))
                        }
                    })
                    .into_any_element()
            }
        }
    }
}

impl Render for HistoryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = Pal::new(cx);
        let focused = self.field.read(cx).is_focused(window, cx);
        self.field.update(cx, |field, _| field.set_color(pal.text));
        let header = div()
            .pt(px(28.))
            .px(px(28.))
            .pb(px(12.))
            .child(
                div()
                    .mb(px(16.))
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .items_center()
                    .justify_between()
                    .child(div().text_size(px(24.)).line_height(px(36.)).font_weight(FontWeight::SEMIBOLD).child("Web History"))
                    .child(ui::outlined("history-clear", "Clear history…", cx).on_click(|_, window, cx| open_clear_dialog(window, cx))),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .border_1()
                    .border_color(pal.border)
                    .rounded(px(6.))
                    .text_color(pal.muted)
                    .child(icons::icon("search", 15., pal.muted))
                    .child(div().flex_1().min_w_0().py(px(9.)).child(self.field.clone()))
                    .when(focused, |d| d.child(crate::tools::ring(pal.accent, 2., 6.))),
            )
            .child(div().mt(px(12.)).text_size(px(12.)).line_height(px(18.)).text_color(pal.muted).child(if self.query.is_empty() {
                format!("{} pages you visited in the browser, newest first.", count(self.total.max(0) as usize))
            } else {
                format!("{} matching pages.", if self.more { format!("{}+", count(self.entries.len())) } else { count(self.entries.len()) })
            }));
        let list: AnyElement = if self.rows.is_empty() {
            let searching = !self.query.is_empty();
            div()
                .m_auto()
                .px(px(24.))
                .py(px(32.))
                .flex()
                .flex_col()
                .items_center()
                .text_color(pal.muted)
                .child(div().mb(px(8.)).text_color(pal.text).child(if self.loading && self.entries.is_empty() {
                    "Loading…"
                } else if searching {
                    "No pages match."
                } else {
                    "No history yet."
                }))
                .when(!self.loading, |d| {
                    d.child(div().text_size(px(11.)).child(if searching { "Try other words from the page’s title or address." } else { "Pages you visit in the browser appear here. Import from another browser in Settings → Web pages." }))
                })
                .into_any_element()
        } else {
            let entity = cx.entity();
            let count = self.rows.len();
            uniform_list("history-rows", count, move |range, _, cx| {
                entity.update(cx, |this, cx| {
                    // The next page as the end comes into view.
                    if this.more && !this.loading && range.end + 40 >= this.rows.len() {
                        this.load(false, cx);
                    }
                    let pal = Pal::new(cx);
                    range.map(|index| this.render_row(index, &pal, cx)).collect::<Vec<_>>()
                })
            })
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element()
        };
        div()
            .id("history-pane")
            .track_focus(&self.focus_handle)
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
    }
}

/// History → Clear Recent History…: the last hour, today or everything.
pub fn open_clear_dialog(window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| ClearDialog { range: ClearRange::Hour, focus_handle: cx.focus_handle() });
    let c = crate::appearance::colors(cx);
    let (pane, border, text) = (c[note_model::palette::Var::Pane], c[note_model::palette::Var::ControlBorder], c[note_model::palette::Var::Text]);
    window.open_dialog(cx, move |surface, _, _| surface.w(px(420.)).p(px(24.)).bg(pane).border_1().border_color(border).rounded(px(12.)).text_color(text).close_button(false).child(view.clone()));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClearRange {
    Hour,
    Today,
    Everything,
}

struct ClearDialog {
    range: ClearRange,
    focus_handle: FocusHandle,
}

impl Render for ClearDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = Pal::new(cx);
        let choices = [(ClearRange::Hour, "The last hour"), (ClearRange::Today, "Today"), (ClearRange::Everything, "Everything")];
        let rows: Vec<AnyElement> = choices
            .iter()
            .map(|&(range, label)| {
                ui::checkbox(SharedString::from(format!("clear-{label}")), label, None, self.range == range, true, &pal)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.range = range;
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        div()
            .track_focus(&self.focus_handle)
            .flex()
            .flex_col()
            .font_family(UI_FONT)
            .text_size(px(13.))
            .child(ui::heading("Clear history"))
            .child(div().text_size(px(12.)).text_color(pal.muted).mb(px(10.)).child("Removes visits from History and from the address bar’s suggestions. Bookmarks stay."))
            .children(rows)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .mt(px(20.))
                    .child(ui::button("clear-cancel", "Cancel", true, cx).on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(ui::primary("clear-confirm", "Clear history", true, cx).on_click(cx.listener(|this, _, window, cx| {
                        let range = this.range;
                        super::submit(move |store| {
                            let now = browser_data::store::now_ms();
                            let result = match range {
                                ClearRange::Hour => store.delete_visits_between(now - 3_600_000, i64::MAX),
                                ClearRange::Today => {
                                    let midnight = chrono::Local::now().date_naive().and_hms_opt(0, 0, 0).and_then(|t| t.and_local_timezone(chrono::Local).single()).map(|t| t.timestamp_millis()).unwrap_or(now);
                                    store.delete_visits_between(midnight, i64::MAX)
                                }
                                ClearRange::Everything => store.clear_history(),
                            };
                            match result {
                                Ok(n) => log::info!("history: cleared {n} visits"),
                                Err(error) => log::warn!("history: clearing: {error}"),
                            }
                        });
                        window.close_dialog(cx);
                    }))),
            )
    }
}
