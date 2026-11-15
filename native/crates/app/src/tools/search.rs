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
//!   scope, filters and limit. While a new query runs the summary says
//!   "Searching…" and the rows last shown stay (of the kind asked for), so
//!   typing never flashes an empty list; a refresh of the same query (the
//!   index changed) keeps the rows and counts (0.2.61).
//! - **Results** are 88 px rows in a virtualized list: pages, then blocks,
//!   each with its title and excerpt highlighted (`highlightPattern`), a
//!   page's path cut at its start (`dir="rtl"`), and Page or Block. ↑↓ and
//!   Page Up/Down choose, Enter opens (⌘ in the background, ⇧ beside), a
//!   double-click keeps the tab. An empty query lists recent pages.
//! - **More and create:** Show more results adds 200 up to 5,000; Create
//!   page “…” appears when no page has that name.
//! - **Close in meaning:** with search by meaning on (Settings → Search;
//!   `crate::embeddings`), All lists up to [`MEANING_ROWS`] notes nearest
//!   the query in meaning between the pages and the blocks, each with its
//!   nearest passage and a Meaning badge, unless a strict filter is on.
//!   They come off the UI thread after the word results, as the palette's.

use super::index::IndexService;
use super::{ToolEvent, marked_runs, patch};
use crate::host::LinkOptions;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use note_model::search::{HitKind, ResultKind, SearchFilters, SearchHit, SearchResults, creatable_name, highlight_ranges};
use serde_json::Value;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;
use ui::StyledExt as _;

/// `rowHeight`.
pub const ROW_HEIGHT: f32 = 88.;
const FIRST_LIMIT: usize = 100;
/// Notes close in meaning listed under All.
pub const MEANING_ROWS: usize = 6;
/// The score that marks a row as close in meaning (word hits score 0–5).
const MEANING: u8 = u8::MAX;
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
pub use crate::tool_panes::Drafts;

pub struct SearchView {
    root: PathBuf,
    service: Entity<IndexService>,
    field: Entity<ui::TextInput>,
    query: String,
    filters: SearchFilters,
    scope: String,
    limit: usize,
    refining: bool,
    selected: usize,
    response: Option<Response>,
    /// Notes close in meaning, for a query and scope.
    meaning: Option<(String, String, Vec<SearchHit>)>,
    running: bool,
    queued: bool,
    generation: u64,
    /// The rows last drawn for a settled search (or recent pages), kept on
    /// screen while the next query runs.
    shown: Rc<Vec<SearchHit>>,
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
            let mut field = ui::TextInput::sized("Search pages and blocks…", &query, 14., window, cx, move |text, _, cx| {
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
            meaning: None,
            filters,
            scope,
            limit: FIRST_LIMIT,
            refining: false,
            selected: 0,
            response: None,
            running: false,
            queued: false,
            generation: 0,
            shown: Rc::default(),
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
        ui::focus_input(&self.field, window, cx);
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
        self.run_meaning(&request, cx);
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
                log::debug!(
                    "search: {:?} in {:.1} ms ({} pages, {} blocks)",
                    request.query,
                    elapsed.as_secs_f64() * 1000.,
                    results.page_count,
                    results.block_count
                );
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

    /// Notes close in meaning for `request` under All, when search by
    /// meaning runs and no strict filter is on; they join the rows when
    /// they come, if the query and scope are still the ones shown.
    fn run_meaning(&mut self, request: &Request, cx: &mut Context<Self>) {
        let strict = request.filters.case_sensitive || request.filters.whole_word || request.filters.exact_phrase;
        if strict
            || request.filters.kind != ResultKind::All
            || self.meaning.as_ref().is_some_and(|(q, scope, _)| *q == request.query && *scope == request.scope)
        {
            return;
        }
        let Some(embeddings) = crate::embeddings::get(&self.root) else { return };
        let index = self.service.read(cx).index.clone();
        let (root, query, scope) = (self.root.clone(), request.query.clone(), request.scope.clone());
        let task = cx.background_executor().spawn({
            let (query, scope) = (query.clone(), scope.clone());
            // A few more than shown: pages already listed are left out.
            async move { super::lens::meaning_hits(&embeddings, &index, &root, &query, &scope, MEANING_ROWS * 2) }
        });
        cx.spawn(async move |this, cx| {
            let mut hits = task.await;
            for hit in &mut hits {
                hit.score = MEANING;
            }
            let _ = this.update(cx, |this, cx| {
                if this.query == query && this.scope == scope {
                    this.meaning = Some((query, scope, hits));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The notes close in meaning shown for the current query: those not
    /// already listed as pages, at most [`MEANING_ROWS`].
    fn meaning_rows(&self) -> Vec<SearchHit> {
        let strict = self.filters.case_sensitive || self.filters.whole_word || self.filters.exact_phrase;
        let Some((_, _, hits)) = self
            .meaning
            .as_ref()
            .filter(|(q, scope, _)| *q == self.query && *scope == self.scope && self.filters.kind == ResultKind::All && !strict)
        else {
            return Vec::new();
        };
        let pages: Vec<&str> = self.current().map(|r| r.results.pages.iter().map(|p| p.path.as_str()).collect()).unwrap_or_default();
        hits.iter().filter(|hit| !pages.contains(&hit.path.as_str())).take(MEANING_ROWS).cloned().collect()
    }

    /// The rows shown: matching pages, notes close in meaning and blocks,
    /// or recent pages. While a new query runs, the rows last shown (of the
    /// kind asked for) stay until its answer comes.
    fn hits(&self, cx: &mut App) -> Vec<SearchHit> {
        if self.query.trim().is_empty() {
            if self.filters.kind == ResultKind::Blocks {
                return Vec::new();
            }
            return self.recent(cx);
        }
        match self.current() {
            Some(response) => {
                response.results.pages.iter().cloned().chain(self.meaning_rows()).chain(response.results.blocks.iter().cloned()).collect()
            }
            None => self
                .shown
                .iter()
                .filter(|hit| match self.filters.kind {
                    ResultKind::All => true,
                    ResultKind::Pages => hit.kind == HitKind::Page,
                    ResultKind::Blocks => hit.kind != HitKind::Page,
                })
                .cloned()
                .collect(),
        }
    }

    /// Whether a typed query is still waiting for its answer.
    fn pending(&self) -> bool {
        !self.query.trim().is_empty() && self.current().is_none()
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
            .map(|path| SearchHit {
                kind: HitKind::Page,
                title: titles.get(&path).cloned().unwrap_or_default(),
                path,
                text: String::new(),
                position: 0,
                score: 0,
            })
            .collect()
    }

    fn key(&mut self, key: ui::InputKey, window: &mut Window, cx: &mut Context<Self>) -> bool {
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
            // The caret keeps ← and →.
            ui::InputKey::Left | ui::InputKey::Right => return false,
            ui::InputKey::Down => step(self, 1, cx),
            ui::InputKey::Up => step(self, -1, cx),
            ui::InputKey::PageDown => step(self, 6, cx),
            ui::InputKey::PageUp => step(self, -6, cx),
            ui::InputKey::Enter { secondary, shift } => {
                let hits = self.hits(cx);
                if let Some(hit) = hits.get(self.selected.min(hits.len().saturating_sub(1))).cloned() {
                    let options = LinkOptions::from_modifiers(Modifiers { platform: secondary, shift, ..Default::default() });
                    self.open(&hit, options, cx);
                }
            }
            ui::InputKey::Escape => {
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
        self.hits(cx)
            .into_iter()
            .map(|h| {
                (
                    h.path,
                    if h.score == MEANING {
                        "meaning"
                    } else if h.kind == HitKind::Page {
                        "page"
                    } else {
                        "block"
                    },
                    h.title,
                )
            })
            .collect()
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

fn row_colors(pal: &ui::Colors, selected: bool, hovered: bool) -> RowColors {
    if hovered {
        let text = pal.list_hover_foreground;
        RowColors {
            background: Some(pal.list_hover),
            border: if selected { pal.input } else { gpui_kit::transparent_black() },
            text,
            secondary: text,
            mark: text,
            excerpt: text,
        }
    } else if selected {
        let text = pal.selected_foreground;
        RowColors { background: Some(pal.selected), border: pal.input, text, secondary: text, mark: text, excerpt: text }
    } else {
        RowColors {
            background: None,
            border: gpui_kit::transparent_black(),
            text: pal.foreground,
            secondary: pal.muted_foreground,
            mark: pal.selected_foreground,
            excerpt: pal.foreground,
        }
    }
}

impl SearchView {
    fn render_row(&self, index: usize, hit: &SearchHit, pal: &ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let selected = index == self.selected;
        let hovered = self.hovered == Some(index);
        let colors = row_colors(pal, selected, hovered);
        let meaning = hit.score == MEANING;
        let font = |size_weight: FontWeight| Font { family: ::ui::FONT.into(), weight: size_weight, ..gpui_kit::font(::ui::FONT) };
        let title_ranges = highlight_ranges(&hit.title, &self.query, self.filters);
        let title = StyledText::new(hit.title.clone()).with_runs(marked_runs(
            &hit.title,
            &title_ranges,
            font(FontWeight::MEDIUM),
            colors.text,
            colors.mark,
        ));
        let detail = match hit.kind {
            HitKind::Block => {
                let text = hit.text.replace('\n', " ");
                let ranges = highlight_ranges(&text, &self.query, self.filters);
                div()
                    .text_style(ui::Type::Small)
                    .line_clamp(2)
                    .overflow_hidden()
                    .child(StyledText::new(text.clone()).with_runs(marked_runs(
                        &text,
                        &ranges,
                        font(FontWeight::NORMAL),
                        colors.excerpt,
                        colors.mark,
                    )))
                    .into_any_element()
            }
            HitKind::Page => div()
                .text_style(ui::Type::Caption)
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
            .rounded(ui::radius::MD)
            .overflow_hidden()
            .when_some(colors.background, |row, bg| row.bg(bg))
            .text_color(colors.text)
            .cursor_pointer()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                let next = if *hovered {
                    Some(index)
                } else if this.hovered == Some(index) {
                    None
                } else {
                    this.hovered
                };
                if next != this.hovered {
                    this.hovered = next;
                    cx.notify_visual();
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
            .child(
                div().mt(px(2.)).flex_none().child(
                    ui::Icon::new(if meaning {
                        "sparkles"
                    } else if hit.kind == HitKind::Page {
                        "file-text"
                    } else {
                        "hash"
                    })
                    .color(colors.secondary),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_style(ui::Type::Body).whitespace_nowrap().overflow_hidden().text_ellipsis().child(title))
                    .child(detail),
            )
            .child(
                ui::Badge::new(if meaning {
                    "Meaning"
                } else if hit.kind == HitKind::Page {
                    "Page"
                } else {
                    "Block"
                })
                .mt(px(1.)),
            )
            .into_any_element()
    }

    fn summary(&self) -> String {
        let response = self.current();
        if self.query.trim().is_empty() {
            return if self.filters.kind == ResultKind::Blocks { "Type to search blocks".into() } else { "Recent pages".into() };
        }
        let Some(response) = response else { return "Searching…".into() };
        let r = &response.results;
        let meaning = self.meaning_rows().len();
        match self.filters.kind {
            ResultKind::Blocks => format!("{} blocks", r.block_count),
            ResultKind::Pages => format!("{} pages", r.page_count),
            ResultKind::All if meaning > 0 => format!("{} pages · {meaning} close in meaning · {} blocks", r.page_count, r.block_count),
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

    fn render_filters(&self, pal: &ui::Colors, cx: &mut Context<Self>) -> Div {
        let kinds = [ResultKind::All, ResultKind::Pages, ResultKind::Blocks];
        let kind = self.filters.kind;
        let toggle = |id: &'static str,
                      icon: &'static str,
                      tip: &'static str,
                      pressed: bool,
                      apply: fn(&mut SearchFilters),
                      cx: &mut Context<Self>| {
            ui::Button::new(id).icon(icon).quiet().small().selected(pressed).tooltip(tip).on_click(cx.listener(
                move |this, _, window, cx| {
                    let mut filters = this.filters;
                    apply(&mut filters);
                    this.set_filters(filters, cx);
                    this.focus_input(window, cx);
                },
            ))
        };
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
                ui::Segmented::new("search-kind")
                    .segments(["All", "Pages", "Blocks"])
                    .small()
                    .selected(kinds.iter().position(|k| *k == kind).unwrap_or(0))
                    .on_change(cx.listener(move |this, index: &usize, window, cx| {
                        let mut filters = this.filters;
                        filters.kind = kinds[*index];
                        this.set_filters(filters, cx);
                        this.focus_input(window, cx);
                    })),
            )
            .child(
                div()
                    .flex()
                    .gap(px(2.))
                    .child(toggle(
                        "search-case",
                        "case-sensitive",
                        "Match case",
                        self.filters.case_sensitive,
                        |f| f.case_sensitive = !f.case_sensitive,
                        cx,
                    ))
                    .child(toggle(
                        "search-word",
                        "whole-word",
                        "Match whole words (strict; no fuzzy page names)",
                        self.filters.whole_word,
                        |f| f.whole_word = !f.whole_word,
                        cx,
                    ))
                    .child(toggle(
                        "search-phrase",
                        "quote",
                        "Match the exact phrase in order (strict; no fuzzy page names)",
                        self.filters.exact_phrase,
                        |f| f.exact_phrase = !f.exact_phrase,
                        cx,
                    )),
            )
    }
}

impl Render for SearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = *ui::colors(cx);
        let hits: Rc<Vec<SearchHit>> = Rc::new(self.hits(cx));
        if !self.pending() {
            self.shown = hits.clone();
        }
        if self.selected >= hits.len() && !hits.is_empty() {
            self.selected = hits.len() - 1;
        }
        if let (Some(typed), true) = (self.typed, self.current().is_some()) {
            self.first_results_ms = Some(typed.elapsed().as_secs_f64() * 1000.);
            self.typed = None;
        }
        let _ = window;
        let input = ui::CommandInput::new("search", &self.field)
            .on_clear(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.field.update(cx, |field, cx| field.set_text("", window, cx));
                this.set_query(String::new(), cx);
                this.focus_input(window, cx);
            }))
            .when(self.palette, |input| input.on_close(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(ToolEvent::Close))));
        let scope = (!self.scope.is_empty()).then(|| {
            div().px(px(12.)).pt(px(8.)).child(
                ui::Chip::new("search-scope", self.scope.clone())
                    .icon("folder")
                    .on_remove(cx.listener(|this, _, _, cx| this.clear_scope(cx))),
            )
        });
        let count = self.filters.count();
        let refine = ui::Button::new("search-refine")
            .label("Refine")
            .icon("sliders-horizontal")
            .quiet()
            .xsmall()
            .selected(self.refining)
            .tooltip(if count > 0 { format!("{count} active search filters") } else { "Refine search".into() })
            .when(count > 0, |b| b.child(ui::Badge::count(count.to_string()).tone(ui::Tone::Accent)))
            .trailing_icon(if self.refining { "chevron-up" } else { "chevron-down" })
            .on_click(cx.listener(|this, _, _, cx| {
                this.refining = !this.refining;
                cx.notify();
            }));
        let status = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .px(px(14.))
            .py(px(6.))
            .child(div().min_w_0().text_style(ui::Type::Small).text_color(pal.muted_foreground).child(self.summary()))
            .child(refine);
        let entity = cx.entity();
        let list_hits = hits.clone();
        let list = uniform_list("search-results", hits.len(), move |range, _, cx| {
            let hits = list_hits.clone();
            entity.update(cx, |this, cx| {
                let pal = *ui::colors(cx);
                range.map(|index| this.render_row(index, &hits[index], &pal, cx)).collect::<Vec<_>>()
            })
        })
        .track_scroll(&self.scroll)
        .size_full();
        let current = self
            .current()
            .map(|r| (r.results.page_count > r.results.pages.len() || r.results.block_count > r.results.blocks.len(), hits.is_empty()));
        let empty = (!self.query.trim().is_empty() && !self.running && current.is_some_and(|(_, none)| none)).then(|| {
            let kinds = match self.filters.kind {
                ResultKind::All => "pages or blocks",
                ResultKind::Pages => "pages",
                ResultKind::Blocks => "blocks",
            };
            div().absolute().inset_0().child(
                ui::EmptyState::new(format!("No matching {kinds}"))
                    .icon("search")
                    .description("Try fewer words, or turn off strict matching under Refine.")
                    .size_full(),
            )
        });
        let more = current.filter(|(more, _)| *more).map(|_| {
            let at_max = self.limit >= MAX_LIMIT;
            div().flex().justify_center().py(px(6.)).child(
                ui::Button::new("search-more")
                    .label(if at_max { "Refine your search to see more matches" } else { "Show more results" })
                    .link()
                    .disabled(at_max)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.limit < MAX_LIMIT {
                            this.limit = (this.limit + 200).min(MAX_LIMIT);
                            this.run(cx);
                        }
                    })),
            )
        });
        let create = self.can_create().then(|| {
            let title = self.query.trim().to_owned();
            div().px(px(6.)).py(px(4.)).border_t_1().border_color(pal.border).child(
                ui::ListItem::new("search-create", format!("Create page “{title}”"))
                    .icon("file-plus")
                    .description(format!("In {}", self.inbox))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(ToolEvent::CreatePage(title.clone()));
                        cx.emit(ToolEvent::Close);
                    })),
            )
        });
        let help = ui::kbd::key_hints(&[("↑ ↓", "choose"), ("↵", "open"), ("⌘ click", "new tab")], cx);
        div()
            .id("note-search")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .min_w_0()
            .min_h_0()
            .bg(pal.surface_sunken)
            .text_color(pal.foreground)
            .font_family(::ui::FONT)
            .text_style(ui::Type::Body)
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
