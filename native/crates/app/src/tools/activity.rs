//! Recent notes and References (`src/workspace/ActivityPane.tsx`,
//! `activity.css`): the `activity` pane kind sorts notes by modification or
//! creation date; `references` lists the most referenced notes and tags, or
//! the most recently referenced, filtered to Notes & tags, Notes or Tags.
//! Both have a name-or-folder filter and 25-row pages; mode, filter, query
//! and page are the pane's state. Queries run against the shared index
//! (`tools::index`) off the main thread; typing waits 100 ms.

use super::index::IndexService;
use super::{ToolEvent, count, date_time, patch};
use crate::host::LinkOptions;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use note_model::activity::{ActivityFilter, ActivityMode, ActivityQuery, ActivityResults, ActivityRow, PAGE_SIZE};
use serde_json::Value;
use std::path::PathBuf;
use std::time::Duration;
use ui::ScrollableElement as _;
use ui::StyledExt as _;

pub struct ActivityPane {
    references: bool,
    mode: ActivityMode,
    query: String,
    filter: ActivityFilter,
    page: f64,
    service: Entity<IndexService>,
    field: Entity<ui::TextInput>,
    result: Option<ActivityResults>,
    loading: bool,
    /// Bumped per request; a response for an older one is dropped.
    serial: u64,
    generation: u64,
    width: std::rc::Rc<std::cell::Cell<f32>>,
    scroll: ScrollHandle,
    pub focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl ActivityPane {
    pub fn new(
        root: PathBuf,
        references: bool,
        state: &serde_json::Map<String, Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mode = ActivityMode::for_pane(references, state.get("mode").and_then(Value::as_str));
        let query = state.get("query").and_then(Value::as_str).unwrap_or("").to_owned();
        let filter = if references { ActivityFilter::from_value(state.get("filter").and_then(Value::as_str)) } else { ActivityFilter::All };
        let page = state.get("page").and_then(Value::as_f64).unwrap_or(0.);
        let service = IndexService::of(&root, cx);
        let weak = cx.entity().downgrade();
        let field = cx.new(|cx| {
            ui::TextInput::sized("Filter by name or folder…", &query, 13., window, cx, move |text, _, cx| {
                let _ = weak.update(cx, |this, cx| this.set_query(text, cx));
            })
        });
        let subscriptions = vec![
            cx.observe(&service, |this: &mut Self, service, cx| {
                let generation = service.read(cx).generation;
                if generation != this.generation {
                    this.generation = generation;
                    this.load(Duration::ZERO, cx);
                }
            }),
            cx.observe_global::<crate::appearance::Appearance>(|_, cx| cx.notify()),
        ];
        let mut this = ActivityPane {
            references,
            mode,
            query,
            filter,
            page,
            service,
            field,
            result: None,
            loading: true,
            serial: 0,
            generation: 0,
            width: std::rc::Rc::new(std::cell::Cell::new(800.)),
            scroll: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        this.load(Duration::ZERO, cx);
        this
    }

    /// `change(state)`: the page goes back to the first, the list to its top.
    fn change(&mut self, mode: Option<ActivityMode>, filter: Option<ActivityFilter>, cx: &mut Context<Self>) {
        let mut state = patch("page", Value::from(0));
        if let Some(mode) = mode {
            self.mode = mode;
            state.insert("mode".into(), Value::String(mode.value().into()));
        }
        if let Some(filter) = filter {
            self.filter = filter;
            state.insert("filter".into(), Value::String(filter.value().into()));
        }
        self.page = 0.;
        cx.emit(ToolEvent::State(state));
        self.load(Duration::ZERO, cx);
    }

    fn set_query(&mut self, text: String, cx: &mut Context<Self>) {
        if text == self.query {
            return;
        }
        self.query = text;
        self.page = 0.;
        let mut state = patch("page", Value::from(0));
        state.insert("query".into(), Value::String(self.query.clone()));
        cx.emit(ToolEvent::State(state));
        let delay = if self.query.is_empty() { Duration::ZERO } else { Duration::from_millis(100) };
        self.load(delay, cx);
    }

    fn set_page(&mut self, page: usize, cx: &mut Context<Self>) {
        self.page = page as f64;
        cx.emit(ToolEvent::State(patch("page", Value::from(page))));
        self.load(Duration::ZERO, cx);
    }

    fn load(&mut self, delay: Duration, cx: &mut Context<Self>) {
        self.serial += 1;
        let serial = self.serial;
        self.loading = true;
        let index = self.service.read(cx).index.clone();
        let query = ActivityQuery { mode: self.mode, query: self.query.clone(), page: self.page, filter: self.filter };
        let ready = self.service.read(cx).ready();
        cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
                if this.update(cx, |this, _| this.serial != serial).unwrap_or(true) {
                    return;
                }
            }
            let result = cx.background_executor().spawn(async move { index.activity(&query) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.serial != serial {
                    return;
                }
                this.loading = false;
                // Before the first scan, the list stays "Loading…".
                if ready || !result.rows.is_empty() {
                    this.result = Some(result);
                    this.scroll.set_offset(point(px(0.), px(0.)));
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn open(&mut self, row: &ActivityRow, options: LinkOptions, cx: &mut Context<Self>) {
        if let Some(path) = &row.path {
            cx.emit(ToolEvent::OpenNote { path: path.clone(), options });
        } else if let (Some(from), Some(target)) = (&row.from, &row.target) {
            cx.emit(ToolEvent::OpenLink { from: from.clone(), target: target.clone(), options });
        }
    }

    pub fn result_for_test(&self) -> Option<&ActivityResults> {
        self.result.as_ref().filter(|_| !self.loading)
    }

    /// A row's click by its title, for verification runs.
    pub fn open_row_for_test(&mut self, title: &str, cx: &mut Context<Self>) {
        if let Some(row) = self.result.as_ref().and_then(|r| r.rows.iter().find(|row| row.title == title)).cloned() {
            self.open(&row, LinkOptions::default(), cx);
        }
    }

    pub fn state_for_test(&self) -> (ActivityMode, ActivityFilter, String) {
        (self.mode, self.filter, self.query.clone())
    }

    pub fn set_mode_for_test(&mut self, mode: ActivityMode, cx: &mut Context<Self>) {
        self.change(Some(mode), None, cx);
    }

    pub fn set_filter_for_test(&mut self, filter: ActivityFilter, cx: &mut Context<Self>) {
        self.change(None, Some(filter), cx);
    }

    pub fn set_page_for_test(&mut self, page: usize, cx: &mut Context<Self>) {
        self.set_page(page, cx);
    }

    pub fn type_query(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| field.set_text(text, window, cx));
        self.set_query(text.to_owned(), cx);
    }

    fn description(&self) -> &'static str {
        match self.mode {
            ActivityMode::Referenced => {
                "Newest references first. Older links use the referring note’s last edit; unknown dates appear last."
            }
            ActivityMode::Popular => "Links and tags count together. References from the note itself are excluded.",
            ActivityMode::Created => "Newest notes in your vault, by file creation date.",
            ActivityMode::Edited => "Latest changes across your vault, by file modification date.",
        }
    }

    fn render_row(&self, index: usize, row: &ActivityRow, narrow: bool, pal: &ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let value: SharedString = if self.mode == ActivityMode::Popular {
            format!("{} · {} {}", count(row.count), count(row.sources), if row.sources == 1 { "note" } else { "notes" }).into()
        } else {
            let date = if row.date > 0. { date_time(row.date) } else { "Date unknown".into() };
            if self.references {
                format!("{date} · {} {}", count(row.count), if row.count == 1 { "reference" } else { "references" }).into()
            } else {
                date.into()
            }
        };
        let open_row = row.clone();
        let subtitle = row.path.clone().unwrap_or_else(|| "Tag · no note yet".into());
        let _ = narrow;
        div()
            .border_b_1()
            .border_color(pal.border)
            .py(px(2.))
            .child(
                ui::ListItem::new(("activity-row", index), row.title.clone())
                    .icon(if row.tag { "hash" } else { "file-text" })
                    .description(subtitle)
                    .trailing(value)
                    .large()
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        this.open(&open_row, LinkOptions::from_modifiers(event.modifiers()), cx)
                    })),
            )
            .into_any_element()
    }
}

impl Render for ActivityPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = *ui::colors(cx);
        let narrow = self.width.get() <= 500.;
        let modes: Vec<(ActivityMode, &str)> = if self.references {
            vec![(ActivityMode::Popular, "Most referenced"), (ActivityMode::Referenced, "Recently referenced")]
        } else {
            vec![(ActivityMode::Edited, "Recently edited"), (ActivityMode::Created, "Recently created")]
        };
        let mode_values: Vec<ActivityMode> = modes.iter().map(|(mode, _)| *mode).collect();
        let tabs = ui::Tabs::new("activity-mode")
            .variant(ui::TabsVariant::Pill)
            .tabs(modes.iter().map(|(_, label)| *label))
            .selected(mode_values.iter().position(|m| *m == self.mode).unwrap_or(0))
            .on_change(cx.listener(move |this, index: &usize, _, cx| this.change(Some(mode_values[*index]), None, cx)));
        let filters = [ActivityFilter::All, ActivityFilter::Notes, ActivityFilter::Tags];
        let select = self.references.then(|| {
            ui::Select::new("activity-filter")
                .options(["Notes & tags", "Notes", "Tags"])
                .selected(filters.iter().position(|f| *f == self.filter))
                .w(px(150.))
                .on_change(cx.listener(move |this, index: &usize, _, cx| this.change(None, Some(filters[*index]), cx)))
        });
        let header = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .when(!narrow, |d| d.pt(px(28.)).px(px(28.)).pb(px(12.)))
            .when(narrow, |d| d.pt(px(20.)).px(px(16.)).pb(px(10.)))
            .child(
                ui::SectionHeader::new(if self.references { "References" } else { "Recent notes" }).page().description(self.description()),
            )
            .child(div().flex().items_center().flex_wrap().gap(px(8.)).justify_between().child(tabs).children(select))
            .child(ui::TextField::input(&self.field).leading_icon("search").large());
        let list: AnyElement = match &self.result {
            None => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p(px(32.))
                .child(ui::Spinner::new("activity-loading"))
                .into_any_element(),
            Some(result) if result.rows.is_empty() => {
                let filtered = !self.query.is_empty();
                ui::EmptyState::new(if filtered {
                    "No matches in this list"
                } else if self.references {
                    "No references yet"
                } else {
                    "No notes yet"
                })
                .icon(if filtered {
                    "search"
                } else if self.references {
                    "network"
                } else {
                    "file-text"
                })
                .description(if filtered {
                    "Try another name or folder."
                } else if self.references {
                    "Link a note with [[…]] or add a #tag to see it here."
                } else {
                    "Create a note to get started."
                })
                .py(px(32.))
                .into_any_element()
            }
            Some(result) => {
                let rows: Vec<AnyElement> =
                    result.rows.iter().enumerate().map(|(i, row)| self.render_row(i, row, narrow, &pal, cx)).collect();
                div().w_full().px(px(if narrow { 4. } else { 16. })).children(rows).into_any_element()
            }
        };
        let (status, page, pages) = match &self.result {
            Some(r) if r.total > 0 => {
                (format!("{}–{} of {}", r.page * PAGE_SIZE + 1, ((r.page + 1) * PAGE_SIZE).min(r.total), count(r.total)), r.page, r.pages)
            }
            Some(r) => ("0 results".to_owned(), r.page, r.pages),
            None => (String::new(), 0, 1),
        };
        let loading = self.loading || self.result.is_none();
        let footer = div().py(px(10.)).px(px(if narrow { 16. } else { 24. })).border_t_1().border_color(pal.border).child(
            ui::Pager::new("activity-pager")
                .page(page, if loading { page + 1 } else { pages })
                .label(format!("{status} · page {} of {}", page + 1, pages))
                .on_previous(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_page(page.saturating_sub(1), cx)))
                .on_next(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_page(page + 1, cx))),
        );
        let width = self.width.clone();
        div()
            .id("activity-pane")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(pal.document)
            .text_color(pal.foreground)
            .font_family(::ui::FONT)
            .text_style(ui::Type::Body)
            .child(canvas(move |bounds, _, _| width.set(f32::from(bounds.size.width)), |_, _, _, _| {}).absolute().size_full())
            .child(header)
            // The scrollbar on a frame that doesn't scroll, so it follows the list.
            .child(
                div()
                    .id("activity-list-frame")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("activity-list")
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(list),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
            .child(footer)
    }
}
