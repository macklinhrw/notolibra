//! Recent notes and References (`src/workspace/ActivityPane.tsx`,
//! `activity.css`): the `activity` pane kind sorts notes by modification or
//! creation date; `references` lists the most referenced notes and tags, or
//! the most recently referenced, filtered to Notes & tags, Notes or Tags.
//! Both have a name-or-folder filter and 25-row pages; mode, filter, query
//! and page are the pane's state. Queries run against the shared index
//! (`tools::index`) off the main thread; typing waits 100 ms.

use super::field::Field;
use super::index::IndexService;
use super::{Pal, ToolEvent, UI_FONT, count, date_time, patch};
use crate::icons;
use crate::workspace::LinkOptions;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use note_model::activity::{ActivityFilter, ActivityMode, ActivityQuery, ActivityResults, ActivityRow, PAGE_SIZE};
use serde_json::Value;
use std::path::PathBuf;
use std::time::Duration;

pub struct ActivityPane {
    references: bool,
    mode: ActivityMode,
    query: String,
    filter: ActivityFilter,
    page: f64,
    service: Entity<IndexService>,
    field: Entity<Field>,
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
    pub fn new(root: PathBuf, references: bool, state: &serde_json::Map<String, Value>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mode = ActivityMode::for_pane(references, state.get("mode").and_then(Value::as_str));
        let query = state.get("query").and_then(Value::as_str).unwrap_or("").to_owned();
        let filter = if references { ActivityFilter::from_value(state.get("filter").and_then(Value::as_str)) } else { ActivityFilter::All };
        let page = state.get("page").and_then(Value::as_f64).unwrap_or(0.);
        let service = IndexService::of(&root, cx);
        let weak = cx.entity().downgrade();
        let field = cx.new(|cx| {
            Field::new("Filter by name or folder…", &query, 13., window, cx, move |text, _, cx| {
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
            ActivityMode::Referenced => "Newest references first. Older links use the referring note’s last edit; unknown dates appear last.",
            ActivityMode::Popular => "Links and tags count together. References from the note itself are excluded.",
            ActivityMode::Created => "Newest notes in your vault, by file creation date.",
            ActivityMode::Edited => "Latest changes across your vault, by file modification date.",
        }
    }

    fn render_row(&self, index: usize, row: &ActivityRow, narrow: bool, pal: &Pal, cx: &mut Context<Self>) -> AnyElement {
        let (hover, hover_text) = (pal.list_hover, pal.list_hover_text);
        let group: SharedString = format!("activity-row-{index}").into();
        let secondary = |d: Div| d.text_size(px(11.)).text_color(pal.muted).group_hover(group.clone(), move |s| s.text_color(hover_text));
        let value = if self.mode == ActivityMode::Popular {
            div()
                .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(count(row.count)))
                .child(secondary(div()).when(!narrow, |d| d.mt(px(4.))).child(format!("{} {}", count(row.sources), if row.sources == 1 { "note" } else { "notes" })))
        } else {
            let date = if row.date > 0. { date_time(row.date) } else { "Date unknown".into() };
            div().child(div().child(date)).when(self.references, |d| {
                d.child(secondary(div()).when(!narrow, |d| d.mt(px(4.))).child(format!("{} {}", count(row.count), if row.count == 1 { "reference" } else { "references" })))
            })
        };
        let value = value.flex_none().text_size(px(12.)).when(!narrow, |d| d.text_right()).when(narrow, |d| d.ml(px(25.)).flex().items_baseline().gap(px(8.)));
        let open_row = row.clone();
        let subtitle = row.path.clone().unwrap_or_else(|| "Tag · no note yet".into());
        div()
            .border_b_1()
            .border_color(pal.border)
            .child(
                div()
                    .id(("activity-row", index))
                    .group(group.clone())
                    .w_full()
                    .flex()
                    .items_center()
                    .when(narrow, |d| d.flex_wrap().gap(px(8.)))
                    .when(!narrow, |d| d.gap(px(12.)))
                    .px(px(12.))
                    .py(px(13.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover).text_color(hover_text))
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        if let ClickEvent::Mouse(mouse) = event
                            && mouse.down.button == MouseButton::Right
                        {
                            return;
                        }
                        this.open(&open_row, LinkOptions::from_modifiers(event.modifiers()), cx);
                    }))
                    .child(icons::icon(if row.tag { "hash" } else { "file-text" }, 17., pal.muted).group_hover(group.clone(), move |s| s.text_color(hover_text)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(narrow, |d| d.flex_basis(relative(0.9)))
                            .child(div().font_weight(FontWeight::MEDIUM).whitespace_nowrap().overflow_hidden().text_ellipsis().child(row.title.clone()))
                            .child(secondary(div()).mt(px(4.)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(subtitle)),
                    )
                    .child(value),
            )
            .into_any_element()
    }
}

impl Render for ActivityPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = Pal::new(cx);
        let narrow = self.width.get() <= 500.;
        let focused = self.field.read(cx).is_focused(window, cx);
        self.field.update(cx, |field, _| field.set_color(pal.text));
        let modes: &[(ActivityMode, &str)] = if self.references {
            &[(ActivityMode::Popular, "Most referenced"), (ActivityMode::Referenced, "Recently referenced")]
        } else {
            &[(ActivityMode::Edited, "Recently edited"), (ActivityMode::Created, "Recently created")]
        };
        let mode_buttons: Vec<AnyElement> = modes
            .iter()
            .map(|&(mode, label)| {
                let pressed = self.mode == mode;
                div()
                    .id(SharedString::from(format!("activity-mode-{}", mode.value())))
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(pressed, |b| b.bg(pal.tool_active).text_color(pal.tool_active_text))
                    .when(!pressed, |b| b.text_color(pal.muted).hover(|s| s.bg(pal.list_hover).text_color(pal.list_hover_text)))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.change(Some(mode), None, cx)))
                    .into_any_element()
            })
            .collect();
        let select = self.references.then(|| {
            let label = match self.filter {
                ActivityFilter::All => "Notes & tags",
                ActivityFilter::Notes => "Notes",
                ActivityFilter::Tags => "Tags",
            };
            let entity = cx.entity().downgrade();
            div()
                .when(!narrow, |d| d.ml_auto())
                .child(
                    gpui_kit::component::button::Button::new("activity-filter")
                        .child(div().flex().items_center().gap(px(6.)).child(label).child(icons::icon("chevron-down", icons::NAV, pal.muted)))
                        .bg(pal.pane)
                        .text_color(pal.text)
                        .border_1()
                        .border_color(pal.border)
                        .rounded(px(6.))
                        .px(px(10.))
                        .py(px(7.))
                        .text_size(px(13.))
                        .dropdown_menu(move |menu, _, _| {
                            let item = |label: &'static str, filter: ActivityFilter| {
                                let entity = entity.clone();
                                PopupMenuItem::new(label).on_click(move |_, _, cx| {
                                    let _ = entity.update(cx, |this, cx| this.change(None, Some(filter), cx));
                                })
                            };
                            menu.item(item("Notes & tags", ActivityFilter::All)).item(item("Notes", ActivityFilter::Notes)).item(item("Tags", ActivityFilter::Tags))
                        }),
                )
        });
        let header = div()
            .when(!narrow, |d| d.pt(px(28.)).px(px(28.)).pb(px(12.)))
            .when(narrow, |d| d.pt(px(20.)).px(px(16.)).pb(px(10.)))
            .child(div().mb(px(20.)).text_size(px(24.)).line_height(px(36.)).font_weight(FontWeight::SEMIBOLD).child(if self.references { "References" } else { "Recent notes" }))
            .child(div().flex().items_center().flex_wrap().gap(px(if narrow { 8. } else { 12. })).mb(px(16.)).child(div().flex().flex_wrap().gap(px(4.)).children(mode_buttons)).children(select))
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
                    .when(focused, |d| d.child(super::ring(pal.accent, 2., 6.))),
            )
            .child(div().mt(px(12.)).text_size(px(12.)).line_height(px(18.)).text_color(pal.muted).child(self.description()));
        let value_label = match self.mode {
            ActivityMode::Popular => "References",
            ActivityMode::Referenced => "Last added",
            ActivityMode::Created => "Created",
            ActivityMode::Edited => "Edited",
        };
        let columns = div()
            .flex()
            .justify_between()
            .py(px(10.))
            .px(px(if narrow { 16. } else { 28. }))
            .border_b_1()
            .border_color(pal.border)
            .text_size(px(12.))
            .text_color(pal.muted)
            .child(if self.references { "Note or tag" } else { "Note" })
            .child(value_label);
        let list: AnyElement = match &self.result {
            None => div().m_auto().p(px(32.)).text_color(pal.muted).child("Loading…").into_any_element(),
            Some(result) if result.rows.is_empty() => {
                let filtered = !self.query.is_empty();
                div()
                    .m_auto()
                    .px(px(24.))
                    .py(px(32.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .text_color(pal.muted)
                    .child(div().mb(px(8.)).text_color(pal.text).child(if filtered { "No matches in this list." } else if self.references { "No references yet." } else { "No notes yet." }))
                    .child(div().text_size(px(11.)).child(if filtered { "Try another name or folder." } else if self.references { "Link a note with [[…]] or add a #tag to see it here." } else { "Create a note to get started." }))
                    .into_any_element()
            }
            Some(result) => {
                let rows: Vec<AnyElement> = result.rows.iter().enumerate().map(|(i, row)| self.render_row(i, row, narrow, &pal, cx)).collect();
                div().w_full().px(px(if narrow { 4. } else { 16. })).children(rows).into_any_element()
            }
        };
        let (status, page, pages) = match &self.result {
            Some(r) if r.total > 0 => (format!("{}–{} of {}", r.page * PAGE_SIZE + 1, ((r.page + 1) * PAGE_SIZE).min(r.total), count(r.total)), r.page, r.pages),
            Some(r) => ("0 results".to_owned(), r.page, r.pages),
            None => (String::new(), 0, 1),
        };
        let loading = self.loading || self.result.is_none();
        let nav_button = |id: &'static str, icon: &'static str, label: &'static str, enabled: bool, target: usize, cx: &mut Context<Self>| {
            // `button:disabled { opacity: .5 }`.
            icons::button(id, icon, icons::DEFAULT, icons::boxes::ICON_BUTTON, pal.muted).tooltip(label).disabled(!enabled).when(!enabled, |b| b.opacity(0.5)).on_click(cx.listener(move |this, _, _, cx| this.set_page(target, cx)))
        };
        use gpui_kit::component::Disableable as _;
        let footer = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .py(px(10.))
            .px(px(if narrow { 16. } else { 24. }))
            .border_t_1()
            .border_color(pal.border)
            .text_size(px(12.))
            .text_color(pal.muted)
            .child(status)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(nav_button("activity-previous", "chevron-left", "Previous page", !loading && page > 0, page.saturating_sub(1), cx))
                    .child(format!("Page {} of {}", page + 1, pages))
                    .child(nav_button("activity-next", "chevron-right", "Next page", !loading && page + 1 < pages, page + 1, cx)),
            );
        let width = self.width.clone();
        div()
            .id("activity-pane")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(pal.note_surface)
            .text_color(pal.text)
            .font_family(UI_FONT)
            .text_size(px(13.))
            .line_height(relative(1.5))
            .child(canvas(move |bounds, _, _| width.set(f32::from(bounds.size.width)), |_, _, _, _| {}).absolute().size_full())
            .child(header)
            .child(columns)
            // `scrollbar-gutter: stable`: 15 px kept for the scrollbar.
            .child(div().id("activity-list").flex_1().min_h_0().flex().flex_col().overflow_y_scroll().track_scroll(&self.scroll).pr(px(15.)).child(list))
            .child(footer)
    }
}
