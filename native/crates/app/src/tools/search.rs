//! Page and block search (`src/search/SearchView.tsx`, `search.css`): the
//! docked Search pane and the ⌘K palette's All notes view share it.
//!
//! - **Query and filters** (All, Pages, Blocks; Match case, Whole words,
//!   Exact phrase) under a collapsible Refine row with a badge. Docked, the
//!   query, filters and folder scope are the pane's state (`query`,
//!   `searchFilters`, `scope`), so they persist with the layout.
//! - **Searching** runs on a background thread against the shared vault
//!   index (`tools::index`), with unsaved drafts searched in place of their
//!   files. A response is shown only if it still answers the current query,
//!   scope, filters and limit; while a new query runs the list is empty and
//!   the summary says "Searching…", but a refresh of the same query (the
//!   index changed) keeps the rows and counts (0.2.61).
//! - **Results** are 88 px rows in a virtualized list: pages, then blocks,
//!   each with its title and excerpt highlighted (`highlightPattern`), a
//!   page's path cut at its start (`dir="rtl"`), and Page or Block. ↑↓ and
//!   Page Up/Down choose, Enter opens (⌘ in the background, ⇧ beside), a
//!   double-click keeps the tab. An empty query lists recent pages.
//! - **More and create:** Show more results adds 200 up to 5,000; Create
//!   page “…” appears when no page has that name.

use super::field::{Field, FieldKey};
use super::index::IndexService;
use super::{Pal, ToolEvent, UI_FONT, marked_runs, patch};
use crate::icons;
use crate::workspace::LinkOptions;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use note_model::search::{HitKind, ResultKind, SearchFilters, SearchHit, SearchResults, creatable_name, highlight_ranges};
use serde_json::Value;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

/// `rowHeight`.
pub const ROW_HEIGHT: f32 = 88.;
const FIRST_LIMIT: usize = 100;
const MAX_LIMIT: usize = 5000;

/// What the view asks the index, and what it answered.
#[derive(Clone, Debug, PartialEq)]
struct Request {
    query: String,
    scope: String,
    filters: SearchFilters,
    limit: usize,
}

struct Response {
    request: Request,
    results: SearchResults,
    has_page: bool,
}

/// Unsaved drafts to search instead of their files: (path, text).
pub type Drafts = Rc<dyn Fn(&App) -> Vec<(String, String)>>;

pub struct SearchView {
    root: PathBuf,
    service: Entity<IndexService>,
    field: Entity<Field>,
    query: String,
    filters: SearchFilters,
    scope: String,
    limit: usize,
    refining: bool,
    selected: usize,
    response: Option<Response>,
    running: bool,
    queued: bool,
    generation: u64,
    /// The palette's view: a Close button, and Escape closes.
    palette: bool,
    inbox: String,
    drafts: Option<Drafts>,
    pub focus_handle: FocusHandle,
    scroll: UniformListScrollHandle,
    hovered: Option<usize>,
    /// When the current query was typed, and when its results first drew.
    typed: Option<Instant>,
    pub first_results_ms: Option<f64>,
    _subscriptions: Vec<Subscription>,
}

impl SearchView {
    /// A view over `root`'s index, starting from saved pane state.
    pub fn new(root: PathBuf, state: &serde_json::Map<String, Value>, palette: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = state.get("query").and_then(Value::as_str).unwrap_or("").to_owned();
        let scope = state.get("scope").and_then(Value::as_str).unwrap_or("").to_owned();
        let filters = SearchFilters::from_json(state.get("searchFilters"));
        let service = IndexService::of(&root, cx);
        let weak = cx.entity().downgrade();
        let field = cx.new(|cx| {
            let changed = weak.clone();
            let mut field = Field::new("Search pages and blocks…", &query, 14., window, cx, move |text, _, cx| {
                let _ = changed.update(cx, |this, cx| this.set_query(text, cx));
            });
            let weak = weak.clone();
            field.on_key(move |key, window, cx| weak.update(cx, |this, cx| this.key(key, window, cx)).unwrap_or(false));
            field
        });
        let subscriptions = vec![
            cx.observe(&service, |this: &mut Self, service, cx| {
                let generation = service.read(cx).generation;
                if generation != this.generation {
                    this.generation = generation;
                    this.run(cx);
                }
            }),
            cx.observe_global::<crate::appearance::Appearance>(|this: &mut Self, cx| {
                this.inbox = inbox(&this.root);
                cx.notify();
            }),
            cx.observe_global::<super::prefs::Prefs>(|_, cx| cx.notify()),
        ];
        let mut this = SearchView {
            inbox: inbox(&root),
            root,
            service,
            field,
            query,
            filters,
            scope,
            limit: FIRST_LIMIT,
            refining: false,
            selected: 0,
            response: None,
            running: false,
            queued: false,
            generation: 0,
            palette,
            drafts: None,
            focus_handle: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            hovered: None,
            typed: None,
            first_results_ms: None,
            _subscriptions: subscriptions,
        };
        this.run(cx);
        this
    }

    /// Where unsaved drafts come from (the workspace's open notes).
    pub fn set_drafts(&mut self, drafts: Drafts) {
        self.drafts = Some(drafts);
    }

    pub fn focus_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        super::field::focus(&self.field, window, cx);
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn filters(&self) -> SearchFilters {
        self.filters
    }

    pub fn scope(&self) -> &str {
        &self.scope
    }

    /// Takes saved state (another view's patch, a reopened pane).
    pub fn apply_state(&mut self, state: &serde_json::Map<String, Value>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(scope) = state.get("scope").and_then(Value::as_str)
            && scope != self.scope
        {
            self.scope = scope.to_owned();
            self.reset(cx);
        }
        if let Some(query) = state.get("query").and_then(Value::as_str)
            && query != self.query
        {
            self.field.update(cx, |field, cx| field.set_text(query, window, cx));
            self.query = query.to_owned();
            self.reset(cx);
        }
        if state.contains_key("searchFilters") {
            let filters = SearchFilters::from_json(state.get("searchFilters"));
            if filters != self.filters {
                self.filters = filters;
                self.reset(cx);
            }
        }
    }

    /// Sets the query as typing does, for verification runs.
    pub fn type_query(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| field.set_text(text, window, cx));
        self.set_query(text.to_owned(), cx);
    }

    fn set_query(&mut self, text: String, cx: &mut Context<Self>) {
        if text == self.query {
            return;
        }
        self.query = text;
        self.typed = Some(Instant::now());
        self.first_results_ms = None;
        if !self.palette {
            cx.emit(ToolEvent::State(patch("query", Value::String(self.query.clone()))));
        }
        self.reset(cx);
    }

    pub fn set_filters(&mut self, filters: SearchFilters, cx: &mut Context<Self>) {
        if filters == self.filters {
            return;
        }
        self.filters = filters;
        if !self.palette {
            cx.emit(ToolEvent::State(patch("searchFilters", filters.to_json())));
        }
        self.reset(cx);
    }

    fn clear_scope(&mut self, cx: &mut Context<Self>) {
        self.scope.clear();
        cx.emit(ToolEvent::State(patch("scope", Value::String(String::new()))));
        self.reset(cx);
    }

    /// A new search: the first page, the first row, the top.
    fn reset(&mut self, cx: &mut Context<Self>) {
        self.selected = 0;
        self.limit = FIRST_LIMIT;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.run(cx);
        cx.notify();
    }

    fn request(&self) -> Request {
        Request { query: self.query.clone(), scope: self.scope.clone(), filters: self.filters, limit: self.limit }
    }

    /// Whether the response answers the current request.
    fn current(&self) -> Option<&Response> {
        self.response.as_ref().filter(|r| {
            let now = self.request();
            r.request.query == now.query && r.request.scope == now.scope && r.request.filters == now.filters
        })
    }

    /// Searches in the background; a request while one runs runs once after.
    fn run(&mut self, cx: &mut Context<Self>) {
        if self.query.trim().is_empty() {
            return;
        }
        if self.running {
            self.queued = true;
            return;
        }
        self.running = true;
        let request = self.request();
        let index = self.service.read(cx).index.clone();
        let source = self.drafts.clone();
        cx.spawn(async move |this, cx| {
            // Read after the current update: the drafts come from the
            // workspace, which may be the one updating now.
            let drafts = cx.update(|cx| source.map(|d| d(cx)).unwrap_or_default());
            let task = cx.background_executor().spawn({
                let request = request.clone();
                async move {
                    let started = Instant::now();
                    let results = index.search_with_drafts(&request.query, &request.scope, request.limit, request.filters, &drafts);
                    let has_page = index.has_page(request.query.trim());
                    (results, has_page, started.elapsed())
                }
            });
            let (results, has_page, elapsed) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.running = false;
                log::debug!("search: {:?} in {:.1} ms ({} pages, {} blocks)", request.query, elapsed.as_secs_f64() * 1000., results.page_count, results.block_count);
                this.response = Some(Response { request, results, has_page });
                if this.queued {
                    this.queued = false;
                    this.run(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The rows shown: matching pages and blocks, or recent pages.
    fn hits(&self, cx: &mut App) -> Vec<SearchHit> {
        if self.query.trim().is_empty() {
            if self.filters.kind == ResultKind::Blocks {
                return Vec::new();
            }
            return self.recent(cx);
        }
        match self.current() {
            Some(response) => response.results.pages.iter().chain(response.results.blocks.iter()).cloned().collect(),
            None => Vec::new(),
        }
    }

    /// `recent`: the explorer's recent files that are notes, else the first
    /// 20 notes, in the scope.
    fn recent(&self, cx: &mut App) -> Vec<SearchHit> {
        let titles = self.service.read(cx).index.titles();
        let recent = super::prefs::saved(&self.root, cx).recent;
        let in_scope = |path: &str| self.scope.is_empty() || path.starts_with(&format!("{}/", self.scope));
        let mut paths: Vec<String> = if recent.iter().any(|p| titles.contains_key(p)) {
            recent.into_iter().filter(|p| titles.contains_key(p)).collect()
        } else {
            let mut all: Vec<String> = titles.keys().cloned().collect();
            all.sort();
            all.truncate(20);
            all
        };
        paths.retain(|p| in_scope(p));
        paths.truncate(20);
        paths
            .into_iter()
            .map(|path| SearchHit { kind: HitKind::Page, title: titles.get(&path).cloned().unwrap_or_default(), path, text: String::new(), position: 0, score: 0 })
            .collect()
    }

    fn key(&mut self, key: FieldKey, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let count = self.hits(cx).len();
        let step = |this: &mut Self, delta: isize, cx: &mut Context<Self>| {
            if count == 0 {
                return;
            }
            let next = (this.selected.min(count - 1) as isize + delta).clamp(0, count as isize - 1) as usize;
            this.selected = next;
            this.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
            cx.notify();
        };
        match key {
            FieldKey::Down => step(self, 1, cx),
            FieldKey::Up => step(self, -1, cx),
            FieldKey::PageDown => step(self, 6, cx),
            FieldKey::PageUp => step(self, -6, cx),
            FieldKey::Enter { secondary, shift } => {
                let hits = self.hits(cx);
                if let Some(hit) = hits.get(self.selected.min(hits.len().saturating_sub(1))).cloned() {
                    let options = LinkOptions::from_modifiers(Modifiers { platform: secondary, shift, ..Default::default() });
                    self.open(&hit, options, cx);
                }
            }
            FieldKey::Escape => {
                if self.palette {
                    cx.emit(ToolEvent::Close);
                } else {
                    self.field.update(cx, |field, cx| field.set_text("", window, cx));
                    self.set_query(String::new(), cx);
                }
            }
        }
        true
    }

    fn open(&mut self, hit: &SearchHit, options: LinkOptions, cx: &mut Context<Self>) {
        match hit.kind {
            HitKind::Block => cx.emit(ToolEvent::OpenAt { path: hit.path.clone(), offset: hit.position, options }),
            HitKind::Page => cx.emit(ToolEvent::OpenNote { path: hit.path.clone(), options }),
        }
        // After the open: closing drops the palette's subscription, and an
        // event emitted after it would reach no one.
        if !options.background && self.palette {
            cx.emit(ToolEvent::Close);
        }
    }

    /// The first rows drawn for the current query: (path, kind, title), for
    /// verification runs.
    pub fn rows_for_test(&self, cx: &mut App) -> Vec<(String, &'static str, String)> {
        self.hits(cx).into_iter().map(|h| (h.path, if h.kind == HitKind::Page { "page" } else { "block" }, h.title)).collect()
    }

    pub fn counts_for_test(&self) -> Option<(usize, usize)> {
        self.current().map(|r| (r.results.page_count, r.results.block_count))
    }

    pub fn selected_for_test(&self) -> usize {
        self.selected
    }

    pub fn ready_for_test(&self) -> bool {
        self.current().is_some() && !self.running
    }

    pub fn can_create_for_test(&self) -> bool {
        self.can_create()
    }

    /// The create row's click, for verification runs.
    pub fn create_for_test(&mut self, cx: &mut Context<Self>) {
        if self.can_create() {
            cx.emit(ToolEvent::CreatePage(self.query.trim().to_owned()));
        }
    }

    pub fn toggle_refine_for_test(&mut self, cx: &mut Context<Self>) {
        self.refining = !self.refining;
        cx.notify();
    }
}

/// The configured inbox, for the create row's "In …".
fn inbox(root: &std::path::Path) -> String {
    vault_ops::creation::workspace_settings(root).map(|s| s.inbox).unwrap_or_else(|_| "01 Inbox".into())
}

/// A row's colours: hovered rows take the list hover, the selected row the
/// tool's active surface; both pass their text colour to the icon, label,
/// marks, excerpt and path.
struct RowColors {
    background: Option<Hsla>,
    border: Hsla,
    text: Hsla,
    secondary: Hsla,
    mark: Hsla,
    excerpt: Hsla,
}

fn row_colors(pal: &Pal, selected: bool, hovered: bool) -> RowColors {
    if hovered {
        let text = pal.list_hover_text;
        RowColors { background: Some(pal.list_hover), border: if selected { pal.control_border } else { gpui_kit::transparent_black() }, text, secondary: text, mark: text, excerpt: text }
    } else if selected {
        let text = pal.tool_active_text;
        RowColors { background: Some(pal.tool_active), border: pal.control_border, text, secondary: text, mark: text, excerpt: text }
    } else {
        RowColors { background: None, border: gpui_kit::transparent_black(), text: pal.text, secondary: pal.muted, mark: pal.tool_active_text, excerpt: pal.text }
    }
}

impl SearchView {
    fn render_row(&self, index: usize, hit: &SearchHit, pal: &Pal, cx: &mut Context<Self>) -> AnyElement {
        let selected = index == self.selected;
        let hovered = self.hovered == Some(index);
        let colors = row_colors(pal, selected, hovered);
        let font = |size_weight: FontWeight| Font { family: UI_FONT.into(), weight: size_weight, ..gpui_kit::font(UI_FONT) };
        let title_ranges = highlight_ranges(&hit.title, &self.query, self.filters);
        let title = StyledText::new(hit.title.clone()).with_runs(marked_runs(&hit.title, &title_ranges, font(FontWeight::MEDIUM), colors.text, colors.mark));
        let detail = match hit.kind {
            HitKind::Block => {
                let text = hit.text.replace('\n', " ");
                let ranges = highlight_ranges(&text, &self.query, self.filters);
                div()
                    .text_size(px(12.))
                    .line_height(px(19.))
                    .line_clamp(2)
                    .overflow_hidden()
                    .child(StyledText::new(text.clone()).with_runs(marked_runs(&text, &ranges, font(FontWeight::NORMAL), colors.excerpt, colors.mark)))
                    .into_any_element()
            }
            HitKind::Page => div()
                .text_size(px(11.))
                .text_color(colors.secondary)
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis_start()
                .child(hit.path.clone())
                .into_any_element(),
        };
        let open_hit = hit.clone();
        let keep_hit = hit.clone();
        div()
            .id(("search-hit", index))
            .h(px(ROW_HEIGHT))
            .w_full()
            .flex()
            .items_start()
            .gap(px(8.))
            .p(px(10.))
            .border_1()
            .border_color(colors.border)
            .rounded(px(5.))
            .overflow_hidden()
            .when_some(colors.background, |row, bg| row.bg(bg))
            .text_color(colors.text)
            .cursor_pointer()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                let next = if *hovered { Some(index) } else if this.hovered == Some(index) { None } else { this.hovered };
                if next != this.hovered {
                    this.hovered = next;
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                let middle = matches!(event, ClickEvent::Mouse(m) if m.down.button == MouseButton::Middle);
                let clicks = match event {
                    ClickEvent::Mouse(m) => m.down.click_count,
                    _ => 1,
                };
                this.selected = index;
                if clicks >= 2 {
                    this.open(&keep_hit, LinkOptions { keep: true, ..Default::default() }, cx);
                    return;
                }
                let mut options = LinkOptions::from_modifiers(event.modifiers());
                if middle {
                    options = LinkOptions { keep: true, background: !event.modifiers().shift, side: false };
                }
                this.open(&open_hit, options, cx);
                cx.notify();
            }))
            .child(div().mt(px(3.)).flex_none().child(icons::icon(if hit.kind == HitKind::Page { "file-text" } else { "hash" }, 15., colors.secondary)))
            .child(div().flex_1().min_w_0().flex().flex_col().child(div().text_size(px(13.)).line_height(px(20.)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(title)).child(detail))
            .child(div().flex_none().mt(px(3.)).text_size(px(10.)).text_color(colors.secondary).child(if hit.kind == HitKind::Page { "Page" } else { "Block" }))
            .into_any_element()
    }

    fn summary(&self) -> String {
        let response = self.current();
        if self.query.trim().is_empty() {
            return if self.filters.kind == ResultKind::Blocks { "Type to search blocks".into() } else { "Recent pages".into() };
        }
        let Some(response) = response else { return "Searching…".into() };
        let r = &response.results;
        match self.filters.kind {
            ResultKind::Blocks => format!("{} blocks", r.block_count),
            ResultKind::Pages => format!("{} pages", r.page_count),
            ResultKind::All => format!("{} pages · {} blocks", r.page_count, r.block_count),
        }
    }

    /// `canCreate`.
    fn can_create(&self) -> bool {
        let Some(response) = self.current() else { return false };
        self.filters.kind != ResultKind::Blocks
            && !response.has_page
            && creatable_name(&self.query)
            && !response.results.pages.iter().any(|hit| hit.score == 0)
    }

    fn render_filters(&self, pal: &Pal, cx: &mut Context<Self>) -> Div {
        let toggle = |id: &'static str, pressed: bool, wide: bool, content: AnyElement, cx: &mut Context<Self>, apply: fn(&mut SearchFilters)| {
            div()
                .id(id)
                .h(px(27.))
                .when(wide, |b| b.px(px(8.)))
                .when(!wide, |b| b.w(px(27.)).justify_center())
                .flex()
                .items_center()
                .rounded(px(4.))
                .border_1()
                .text_size(px(12.))
                .border_color(if pressed { pal.control_border } else { gpui_kit::transparent_black() })
                .when(pressed, |b| b.bg(pal.accent_soft).text_color(pal.text))
                .when(!pressed, |b| b.text_color(pal.muted).hover(|s| s.bg(pal.hover).text_color(pal.hover_text)))
                .cursor_pointer()
                .child(content)
                .on_click(cx.listener(move |this, _, window, cx| {
                    let mut filters = this.filters;
                    apply(&mut filters);
                    this.set_filters(filters, cx);
                    this.focus_input(window, cx);
                }))
        };
        let kind = self.filters.kind;
        let icon = |name: &str, pressed: bool| icons::icon(name, icons::DEFAULT, if pressed { pal.text } else { pal.muted }).into_any_element();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .px(px(12.))
            .py(px(7.))
            .border_b_1()
            .border_color(pal.border)
            .child(
                div()
                    .flex()
                    .gap(px(2.))
                    .child(toggle("search-kind-all", kind == ResultKind::All, true, "All".into_any_element(), cx, |f| f.kind = ResultKind::All))
                    .child(toggle("search-kind-pages", kind == ResultKind::Pages, true, "Pages".into_any_element(), cx, |f| f.kind = ResultKind::Pages))
                    .child(toggle("search-kind-blocks", kind == ResultKind::Blocks, true, "Blocks".into_any_element(), cx, |f| f.kind = ResultKind::Blocks)),
            )
            .child(
                div()
                    .flex()
                    .gap(px(2.))
                    .child(toggle("search-case", self.filters.case_sensitive, false, icon("case-sensitive", self.filters.case_sensitive), cx, |f| f.case_sensitive = !f.case_sensitive).tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new("Match case").build(w, cx)))
                    .child(toggle("search-word", self.filters.whole_word, false, icon("whole-word", self.filters.whole_word), cx, |f| f.whole_word = !f.whole_word).tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new("Match whole words (strict; no fuzzy page names)").build(w, cx)))
                    .child(toggle("search-phrase", self.filters.exact_phrase, false, icon("quote", self.filters.exact_phrase), cx, |f| f.exact_phrase = !f.exact_phrase).tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new("Match the exact phrase in order (strict; no fuzzy page names)").build(w, cx))),
            )
    }
}

impl Render for SearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = Pal::new(cx);
        let hits: Rc<Vec<SearchHit>> = Rc::new(self.hits(cx));
        if self.selected >= hits.len() && !hits.is_empty() {
            self.selected = hits.len() - 1;
        }
        if let (Some(typed), true) = (self.typed, self.current().is_some()) {
            self.first_results_ms = Some(typed.elapsed().as_secs_f64() * 1000.);
            self.typed = None;
        }
        let focused = self.field.read(cx).is_focused(window, cx);
        self.field.update(cx, |field, _| field.set_color(pal.text));
        let empty_query = self.query.is_empty();
        let clear = (!empty_query).then(|| {
            icons::button("search-clear", "x", icons::DEFAULT, 24., pal.muted).p(px(4.)).tooltip("Clear search").on_click(cx.listener(|this, _, window, cx| {
                this.field.update(cx, |field, cx| field.set_text("", window, cx));
                this.set_query(String::new(), cx);
                this.focus_input(window, cx);
            }))
        });
        let close = self.palette.then(|| {
            div()
                .id("search-close")
                .px(px(5.))
                .py(px(2.))
                .border_1()
                .border_color(pal.border)
                .rounded(px(6.))
                .text_size(px(11.))
                .text_color(pal.muted)
                .cursor_pointer()
                .hover(|s| s.bg(pal.hover).text_color(pal.hover_text))
                .child("Esc")
                .on_click(cx.listener(|_, _, _, cx| cx.emit(ToolEvent::Close)))
        });
        let input = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .p(px(12.))
            .border_b_1()
            .border_color(if focused { pal.note_link } else { pal.border })
            .child(icons::icon("search", 18., pal.muted))
            .child(div().flex_1().min_w_0().py(px(5.)).child(self.field.clone()))
            .children(clear)
            .children(close);
        let scope = (!self.scope.is_empty()).then(|| {
            div()
                .id("search-scope")
                .mt(px(6.))
                .mx(px(0.))
                .px(px(10.))
                .py(px(7.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(6.))
                .text_size(px(11.))
                .text_color(pal.muted)
                .cursor_pointer()
                .hover(|s| s.bg(pal.hover).text_color(pal.hover_text))
                .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new("Clear folder filter").build(w, cx))
                .child(self.scope.clone())
                .child(icons::icon("x", 12., pal.muted))
                .on_click(cx.listener(|this, _, _, cx| this.clear_scope(cx)))
        });
        let count = self.filters.count();
        let refine = div()
            .id("search-refine")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .px(px(5.))
            .py(px(3.))
            .rounded(px(6.))
            .text_size(px(11.))
            .text_color(pal.muted)
            .cursor_pointer()
            .hover(|s| s.bg(pal.hover).text_color(pal.hover_text))
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(if count > 0 { format!("{count} active search filters") } else { "Refine search".into() }).build(w, cx))
            .child(icons::icon("sliders-horizontal", 13., pal.muted))
            .child("Refine")
            .when(count > 0, |b| b.child(div().min_w(px(16.)).px(px(4.)).rounded(px(8.)).bg(pal.accent_soft).text_color(pal.note_link).flex().justify_center().child(count.to_string())))
            .child(icons::icon("chevron-down", 13., pal.muted).when(self.refining, |svg| svg.with_transformation(Transformation::rotate(radians(std::f32::consts::PI)))))
            .on_click(cx.listener(|this, _, _, cx| {
                this.refining = !this.refining;
                cx.notify();
            }));
        let status = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .pr(px(10.))
            .child(div().min_w_0().px(px(14.)).py(px(8.)).text_size(px(12.)).text_color(pal.muted).child(self.summary()))
            .child(refine);
        let entity = cx.entity();
        let list_hits = hits.clone();
        let list = uniform_list("search-results", hits.len(), move |range, _, cx| {
            let hits = list_hits.clone();
            entity.update(cx, |this, cx| {
                let pal = Pal::new(cx);
                range.map(|index| this.render_row(index, &hits[index], &pal, cx)).collect::<Vec<_>>()
            })
        })
        .track_scroll(&self.scroll)
        .size_full();
        let current = self.current().map(|r| (r.results.page_count > r.results.pages.len() || r.results.block_count > r.results.blocks.len(), r.results.pages.is_empty() && r.results.blocks.is_empty()));
        let empty = (!self.query.trim().is_empty() && !self.running && current.is_some_and(|(_, none)| none)).then(|| {
            let kinds = match self.filters.kind {
                ResultKind::All => "pages or blocks",
                ResultKind::Pages => "pages",
                ResultKind::Blocks => "blocks",
            };
            div().absolute().top_0().left(px(6.)).p(px(12.)).text_size(px(13.)).text_color(pal.muted).child(format!("No matching {kinds}."))
        });
        let more = current.filter(|(more, _)| *more).map(|_| {
            let at_max = self.limit >= MAX_LIMIT;
            div()
                .id("search-more")
                .p(px(8.))
                .flex()
                .justify_center()
                .text_color(pal.note_link)
                .when(at_max, |b| b.opacity(0.5))
                .when(!at_max, |b| b.cursor_pointer().hover(|s| s.bg(pal.hover)))
                .child(if at_max { "Refine your search to see more matches" } else { "Show more results" })
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.limit < MAX_LIMIT {
                        this.limit = (this.limit + 200).min(MAX_LIMIT);
                        this.run(cx);
                    }
                }))
        });
        let create = self.can_create().then(|| {
            let title = self.query.trim().to_owned();
            div()
                .id("search-create")
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(14.))
                .py(px(10.))
                .border_t_1()
                .border_color(pal.border)
                .cursor_pointer()
                .hover(|s| s.bg(pal.hover).text_color(pal.hover_text))
                .child(icons::icon("plus", icons::DEFAULT, pal.text))
                .child(div().min_w_0().flex().flex_col().child(format!("Create page “{title}”")).child(div().text_size(px(11.)).text_color(pal.muted).child(format!("In {}", self.inbox))))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(ToolEvent::CreatePage(title.clone()));
                    cx.emit(ToolEvent::Close);
                }))
        });
        let help = div().px(px(14.)).py(px(8.)).text_size(px(11.)).text_color(pal.muted).border_t_1().border_color(pal.border).child("↑↓ choose · Enter open · ⌘/Ctrl-click new tab");
        div()
            .id("note-search")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .min_w_0()
            .min_h_0()
            .bg(pal.sidebar)
            .text_color(pal.text)
            .font_family(UI_FONT)
            .text_size(px(13.))
            .line_height(relative(1.5))
            .child(input)
            .children(scope)
            .child(status)
            .when(self.refining, |d| d.child(self.render_filters(&pal, cx)))
            .child(div().relative().flex_1().min_h_0().px(px(6.)).child(list).children(empty))
            .children(more)
            .children(create)
            .child(help)
    }
}
