//! The History pane (⇧⌘H, Applets → History, History → Show All History):
//! pages by when they were last visited, under day headings, as Firefox's
//! Library lists them, in the Recent notes pane's layout (`tools::activity`).
//!
//! - A search field filters by words in the address or title (100 ms after
//!   typing stops); the query is the pane's state.
//! - Rows show the page's icon, title, address and time. A click opens the
//!   page in a new tab; the context menu also deletes the page or forgets its whole site.
//! - Clear history… (and History → Clear Recent History…) removes the last
//!   hour, today or everything.
//! - Pages load 300 at a time as the list scrolls; queries run off the UI
//!   thread, and the list refreshes when the store changes (a visit, an
//!   import).

use super::{BrowsingEvent, day_label, time_of_day};
use crate::tool_panes::{ToolEvent, count, patch};
use ::ui::menu::{ContextMenuExt as _, PopupMenuItem};
use browser_data::{HistoryEntry, HistoryQuery, Transition};
use gpui_kit::*;
use serde_json::{Map, Value};
use std::time::Duration;
use ui::StyledExt as _;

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
    field: Entity<::ui::TextInput>,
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
            ::ui::TextInput::sized("Search history", &query, 13., window, cx, move |text, _, cx| {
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
        ::ui::focus_input(&self.field, window, cx);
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
        let task =
            cx.background_executor().spawn(async move { (store.history(&query).unwrap_or_default(), store.history_count().unwrap_or(0)) });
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

    fn open(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(entry) = self.entries.get(index) {
            cx.emit(BrowsingEvent::Open { url: entry.url.clone(), transition: Transition::Link });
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
            self.open(index, cx);
        }
    }

    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        match &self.rows[index] {
            Row::Day(day) => div()
                .h(px(ROW_HEIGHT))
                .flex()
                .items_end()
                .pb(px(6.))
                .child(::ui::SectionHeader::new(day.clone()).overline().px(px(10.)))
                .into_any_element(),
            Row::Entry(entry_index) => {
                let entry = &self.entries[*entry_index];
                let entry_index = *entry_index;
                let icon: AnyElement = match entry.icon.and_then(super::icon_image) {
                    Some(image) => img(image).size(px(16.)).flex_none().into_any_element(),
                    None => ::ui::Icon::new(if entry.bookmarked { "bookmark" } else { "globe" }).into_any_element(),
                };
                let title = if entry.title.is_empty() { entry.url.clone() } else { entry.title.clone() };
                let (url, host) = (entry.url.clone(), entry.host.clone());
                let entity = cx.entity().downgrade();
                div()
                    .id(("history-row", index))
                    .h(px(ROW_HEIGHT))
                    .w_full()
                    .flex()
                    .items_center()
                    .child(
                        ::ui::ListItem::new(("history-item", index), title)
                            .prefix(icon)
                            .description(browser_data::url::strip_prefix(&entry.url).to_owned())
                            .trailing(entry.last_visit.map(time_of_day).unwrap_or_default())
                            .with_size(::ui::Size::Lg)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open(entry_index, cx))),
                    )
                    .context_menu(move |menu, _, _| {
                        let open = entity.clone();
                        let (delete_url, forget_host) = (url.clone(), host.clone());
                        let menu = menu
                            .item(PopupMenuItem::new("Open").icon(::ui::menu::icon("globe")).on_click(move |_, _, cx| {
                                let _ = open.update(cx, |this, cx| this.open(entry_index, cx));
                            }))
                            .separator()
                            .item(PopupMenuItem::new("Delete page").icon(::ui::menu::icon("trash")).on_click(move |_, _, _| {
                                let url = delete_url.clone();
                                super::submit(move |store| {
                                    let _ = store.delete_place(&url);
                                });
                            }));
                        if forget_host.is_empty() {
                            menu
                        } else {
                            menu.item(PopupMenuItem::new(format!("Forget about {forget_host}")).icon(::ui::menu::icon("eraser")).on_click(
                                move |_, _, _| {
                                    let host = forget_host.clone();
                                    super::submit(move |store| {
                                        let _ = store.delete_host(&host);
                                    });
                                },
                            ))
                        }
                    })
                    .into_any_element()
            }
        }
    }
}

impl Render for HistoryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *::ui::colors(cx);
        let summary = if self.query.is_empty() {
            format!("{} pages you visited in the browser, newest first.", count(self.total.max(0) as usize))
        } else {
            format!("{} matching pages.", if self.more { format!("{}+", count(self.entries.len())) } else { count(self.entries.len()) })
        };
        let header = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .pt(px(28.))
            .px(px(28.))
            .pb(px(12.))
            .child(
                ::ui::SectionHeader::new("Web History").page().description(summary).action(
                    ::ui::Button::new("history-clear")
                        .label("Clear history…")
                        .icon("eraser")
                        .outline()
                        .small()
                        .on_click(|_, window, cx| open_clear_dialog(window, cx)),
                ),
            )
            .child(::ui::TextField::input(&self.field).leading_icon("search").large());
        let list: AnyElement = if self.rows.is_empty() {
            let searching = !self.query.is_empty();
            if self.loading && self.entries.is_empty() {
                div().size_full().flex().items_center().justify_center().child(::ui::Spinner::new("history-loading")).into_any_element()
            } else {
                ::ui::EmptyState::new(if searching { "No pages match" } else { "No history yet" })
                    .icon(if searching { "search" } else { "clock-fading" })
                    .description(if searching {
                        "Try other words from the page’s title or address."
                    } else {
                        "Pages you visit in the browser appear here. Import from another browser in Settings → Web pages."
                    })
                    .size_full()
                    .into_any_element()
            }
        } else {
            let entity = cx.entity();
            let count = self.rows.len();
            uniform_list("history-rows", count, move |range, _, cx| {
                entity.update(cx, |this, cx| {
                    // The next page as the end comes into view.
                    if this.more && !this.loading && range.end + 40 >= this.rows.len() {
                        this.load(false, cx);
                    }
                    range.map(|index| this.render_row(index, cx)).collect::<Vec<_>>()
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
            .bg(c.document)
            .text_color(c.foreground)
            .font_family(::ui::FONT)
            .text_style(::ui::Type::Body)
            .child(header)
            .child(div().flex_1().min_h_0().px(px(16.)).pr(px(15.)).child(list))
    }
}

/// History → Clear Recent History…: the last hour, today or everything.
pub fn open_clear_dialog(window: &mut Window, cx: &mut App) {
    let range = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let ranges = [ClearRange::Hour, ClearRange::Today, ClearRange::Everything];
    ::ui::open_dialog(window, cx, move |_, _| {
        let (chosen, confirm) = (range.clone(), range.clone());
        ::ui::Dialog::new("clear-history")
            .title("Clear history")
            .description("Removes visits from History and from the address bar’s suggestions. Bookmarks stay.")
            .width(px(420.))
            .child(
                ::ui::RadioGroup::new("clear-range")
                    .options(["The last hour", "Today", "Everything"])
                    .selected(Some(chosen.get()))
                    .on_change(move |index, window, _| {
                        chosen.set(*index);
                        window.refresh();
                    }),
            )
            .action(::ui::Button::new("clear-cancel").label("Cancel").ghost().on_click(|_, window, cx| ::ui::close_dialog(window, cx)))
            .action(::ui::Button::new("clear-confirm").label("Clear history").danger().on_click(move |_, window, cx| {
                clear(ranges[confirm.get()]);
                ::ui::close_dialog(window, cx);
            }))
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClearRange {
    Hour,
    Today,
    Everything,
}

fn clear(range: ClearRange) {
    super::submit(move |store| {
        let now = browser_data::store::now_ms();
        let result = match range {
            ClearRange::Hour => store.delete_visits_between(now - 3_600_000, i64::MAX),
            ClearRange::Today => {
                let midnight = chrono::Local::now()
                    .date_naive()
                    .and_hms_opt(0, 0, 0)
                    .and_then(|t| t.and_local_timezone(chrono::Local).single())
                    .map(|t| t.timestamp_millis())
                    .unwrap_or(now);
                store.delete_visits_between(midnight, i64::MAX)
            }
            ClearRange::Everything => store.clear_history(),
        };
        match result {
            Ok(n) => log::info!("history: cleared {n} visits"),
            Err(error) => log::warn!("history: clearing: {error}"),
        }
    });
}
