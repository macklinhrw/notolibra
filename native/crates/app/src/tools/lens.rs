//! The ⌘K palette's search (the Lens design; docs/search.md, docs/design/
//! launcher): one query across notes, blocks, drawings, web history and
//! bookmarks, and applets, with a preview of the selection.
//!
//! - **Responsive first.** Typing only sets the query; the search runs on
//!   the background executor against the shared index (unsaved drafts in
//!   place of their files) and the browsing store, one at a time, the
//!   latest query queued. Previews read the index, the drawing preview
//!   cache and the store off the UI thread too; nothing here reads a file
//!   on the UI thread. The rows shown stay until the next answer arrives.
//! - **Kinds** (`lens_model`): All, Pages, Blocks, Drawings, Web, Applets;
//!   Tab and ⇧Tab cycle them. All groups and caps the rows; a capped group
//!   ends with Show all.
//! - **Keys:** ↑↓ and Page Up/Down choose, Enter opens (⌘ in the
//!   background, ⇧ beside), ⌘1–⌘9 open the first nine rows, Escape closes.
//! - **Layout** (the Minimal direction, October 22, 2026): one column, the
//!   query field after a magnifier, and at the right Refine and the Tabs
//!   toggle (⇧⌘K; or type "!t ").
//! - **Tap ⌥** to show the selection's whole preview over the palette, and
//!   again (or Escape) to close it. While it shows only the preview takes
//!   input: keys scroll it, and the search, list and field wait.
//! - **Refine** widens the panel (easing over 180 ms) and opens a section
//!   at the right: the kind, then Match case, Whole words and Exact phrase.
//!   Clicked again it closes, the filters still applying, and what's on
//!   shows as a chip before it whose ✕ clears them.
//!   No preview ([`PREVIEW`]), Today or Top hit.
//! - Each time it opens the search starts empty: no query, All, no
//!   filters (only Open tabs' scope is kept, `PaletteMemory`).
//! - **Nothing typed:** recent notes and the applets used last.

use super::ToolEvent;
use super::index::IndexService;
use super::lens_chrome::{self as chrome, Look, RowSpec};
use super::lens_model::{self as model, Found, Item, Kind, Line, Tint, WebHit, hue};
use super::search::Drafts;
use crate::host::LinkOptions;
use crate::launcher::applets::{self, Applet};
use crate::message_markdown::{MarkdownElement, MessageDoc, live_metrics};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use note_model::search::{HitKind, SearchFilters, SearchHit, creatable_name, highlight_ranges};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use ui::StyledExt as _;

/// Rows of each kind the index returns.
const LIMIT: usize = 100;
/// Web pages asked of the store.
const WEB_LIMIT: usize = 12;
/// Previews kept for the session (each is small: text and one picture).
const PREVIEWS_KEPT: usize = 64;
/// Whether the palette shows the selection's preview. Off since October 22,
/// 2026 (Macklin: one column, "remove the leftmost column and the preview
/// column"); the code stays so it can come back.
pub(super) const PREVIEW: bool = false;
/// Typed at the start of the query, switches to Open tabs with the rest.
const TABS_PREFIX: &str = "!t ";

/// What the view asks the search, and what it answered.
#[derive(Clone, Debug, PartialEq)]
struct Request {
    query: String,
    filters: SearchFilters,
}

struct Response {
    request: Request,
    found: Found,
    has_page: bool,
    elapsed_ms: f64,
}

/// What a preview shows, by what it previews.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    Today,
    Note {
        path: String,
        position: Option<usize>,
    },
    Drawing(String),
    Web(String),
    Applet(&'static str),
    /// A chat or message (its link): drawn from the row, nothing to load.
    Chat(String),
    ShowAll(Kind),
}

/// A preview's data, read off the UI thread.
#[derive(Clone)]
enum Preview {
    Note(NotePreview),
    Drawing(DrawingPreview),
    Web(WebPreview),
    Today(TodayPreview),
}

#[derive(Clone, Default)]
pub(super) struct NotePreview {
    pub(super) tags: Vec<String>,
    pub(super) modified: Option<f64>,
    pub(super) backlinks: usize,
    /// The note's Markdown after its frontmatter (its unsaved draft when
    /// there is one), at most [`PREVIEW_BYTES`] of it.
    pub(super) text: String,
    /// The hit's block in `text`, for a block result.
    pub(super) hit: Option<(u32, u32)>,
    /// Text left out before and after a very long note's shown stretch.
    pub(super) cut: (bool, bool),
    pub(super) missing: bool,
}

/// Notes drawn as live preview with nothing focused, read-only (Macklin,
/// October 22, 2026: "do live preview render, but with no editing"): the
/// editor's own parse and decorations through the chat's renderer, in the
/// note theme's colours. Each preview's document is parsed once, on first
/// draw, and kept while the palette is open.
#[derive(Default)]
pub(super) struct NoteDocs {
    docs: std::cell::RefCell<HashMap<String, std::rc::Rc<std::cell::RefCell<MessageDoc>>>>,
    theme: std::cell::RefCell<Option<std::rc::Rc<crate::editor::theme::Theme>>>,
}

impl NoteDocs {
    /// The note theme, made once per palette and again when the appearance changes.
    pub(super) fn theme(&self, cx: &App) -> std::rc::Rc<crate::editor::theme::Theme> {
        self.theme.borrow_mut().get_or_insert_with(|| std::rc::Rc::new(crate::editor::theme::Theme::current(cx))).clone()
    }

    /// The document for the preview `key`, parsed on first use; `select`
    /// lights a range (the hit) as the selection.
    pub(super) fn doc(&self, key: &str, note: &NotePreview, select: Option<(u32, u32)>) -> std::rc::Rc<std::cell::RefCell<MessageDoc>> {
        let mut docs = self.docs.borrow_mut();
        if docs.len() > 32 && !docs.contains_key(key) {
            docs.clear();
        }
        docs.entry(key.to_owned())
            .or_insert_with(|| {
                let mut doc = MessageDoc::live_preview(&note.text);
                doc.set_selection(select);
                std::rc::Rc::new(std::cell::RefCell::new(doc))
            })
            .clone()
    }

    pub(super) fn get(&self, key: &str) -> Option<std::rc::Rc<std::cell::RefCell<MessageDoc>>> {
        self.docs.borrow().get(key).cloned()
    }

    /// The note's Markdown as an element `width` wide.
    pub(super) fn element(&self, key: &str, note: &NotePreview, select: Option<(u32, u32)>, width: f32, cx: &App) -> MarkdownElement {
        MarkdownElement::new(self.doc(key, note, select), self.theme(cx), live_metrics(), px(width.max(120.)))
    }
}

/// The key of a note preview's document.
pub(super) fn doc_key(path: &str, position: Option<usize>) -> String {
    format!("{path}#{}", position.map_or(-1, |p| p as i64))
}

#[derive(Clone, Default)]
struct DrawingPreview {
    image: Option<Arc<Image>>,
    size: Option<(f64, f64)>,
    modified: Option<f64>,
}

#[derive(Clone, Default)]
struct WebPreview {
    visits: i64,
    last_visit: Option<i64>,
}

#[derive(Clone, Default)]
struct TodayPreview {
    exists: bool,
    words: usize,
    tasks: Vec<(String, bool)>,
}

/// The Pomodoro as the Today tile shows it, read when drawn (its state is
/// already in memory).
struct Pomodoro {
    clock: String,
    progress: f32,
    status: String,
}

pub struct LensSearch {
    root: PathBuf,
    service: Entity<IndexService>,
    field: Entity<ui::TextInput>,
    query: String,
    filters: SearchFilters,
    kind: Kind,
    drafts: Option<Drafts>,
    response: Option<Response>,
    /// Notes by meaning for a query, which come on their own, after the
    /// other results: a busy model never holds those up.
    meaning: Option<(String, Vec<SearchHit>)>,
    /// The index changed since the response: search again, keeping the rows.
    stale: bool,
    running: bool,
    queued: bool,
    generation: u64,
    lines: Vec<Line>,
    /// The selected line (always a row while there are rows).
    selected: usize,
    glide: chrome::Glide,
    previews: HashMap<Key, Preview>,
    loading: std::collections::HashSet<Key>,
    /// The preview pane: what it shows and showed, cross-fading. A block
    /// result waits unseen until scrolled to its hit.
    pane: chrome::Crossfade<(Key, Item)>,
    docs: NoteDocs,
    /// The preview's text width, set as the panel draws.
    preview_width: std::cell::Cell<f32>,
    recent: Vec<Item>,
    recent_applets: Vec<&'static str>,
    pub focus_handle: FocusHandle,
    typed: Option<Instant>,
    pub first_results_ms: Option<f64>,
    /// "!t " typed: to Open tabs with the rest as its query (set by the
    /// palette, which holds both modes).
    pub on_tabs: Option<std::rc::Rc<dyn Fn(String, &mut Window, &mut App)>>,
    /// The Refine section: open or not, and its width easing (0 to 1).
    refine_open: bool,
    refine: chrome::Tween,
    /// ⌥ tapped: the selection's whole preview shows over the palette, and
    /// holds the focus (`peek_focus`) so only it takes input.
    peek: bool,
    peek_focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl LensSearch {
    /// The palette's search over `root`'s index, starting from the session's
    /// memory (`query`, `searchFilters`, `kind`).
    pub fn new(root: PathBuf, state: &serde_json::Map<String, Value>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = state.get("query").and_then(Value::as_str).unwrap_or("").to_owned();
        let filters = SearchFilters::from_json(state.get("searchFilters"));
        let kind = Kind::from_id(state.get("kind").and_then(Value::as_str).unwrap_or("all"));
        let service = IndexService::of(&root, cx);
        let weak = cx.entity().downgrade();
        let field = cx.new(|cx| {
            let changed = weak.clone();
            let mut field =
                ui::TextInput::sized("Search notes, drawings, the web, applets…", &query, 17., window, cx, move |text, window, cx| {
                    let _ = changed.update(cx, |this, cx| this.typed(text, window, cx));
                });
            let keys = weak.clone();
            field.on_key(move |key, window, cx| keys.update(cx, |this, cx| this.key(key, window, cx)).unwrap_or(false));
            field
        });
        let subscriptions = vec![
            cx.observe(&service, |this: &mut Self, service, cx| {
                let generation = service.read(cx).generation;
                if generation != this.generation {
                    this.generation = generation;
                    this.previews.retain(|key, _| matches!(key, Key::Web(_)));
                    this.docs = NoteDocs::default();
                    this.load_recent(cx);
                    this.stale = true;
                    this.run(cx);
                }
            }),
            cx.observe_global::<crate::appearance::Appearance>(|this: &mut Self, cx| {
                // Previews take the note theme: draw them in the new one.
                this.docs = NoteDocs::default();
                cx.notify();
            }),
        ];
        let mut this = LensSearch {
            root,
            service,
            field,
            query,
            filters,
            kind,
            drafts: None,
            response: None,
            meaning: None,
            stale: false,
            running: false,
            queued: false,
            generation: 0,
            lines: Vec::new(),
            selected: 0,
            glide: chrome::Glide::default(),
            previews: HashMap::new(),
            loading: Default::default(),
            pane: chrome::Crossfade::default(),
            docs: NoteDocs::default(),
            preview_width: std::cell::Cell::new(400.),
            recent: Vec::new(),
            recent_applets: Vec::new(),
            focus_handle: cx.focus_handle(),
            typed: None,
            first_results_ms: None,
            on_tabs: None,
            refine_open: false,
            refine: chrome::Tween::at(0.),
            peek: false,
            peek_focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        this.recent_applets = this.applets_used(cx);
        this.load_recent(cx);
        this.run(cx);
        this.arrange(true, cx);
        this
    }

    pub fn set_drafts(&mut self, drafts: Drafts, cx: &mut Context<Self>) {
        self.drafts = Some(drafts);
        self.run(cx);
    }

    pub fn focus_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        ui::focus_input(&self.field, window, cx);
    }

    pub fn field(&self) -> Entity<ui::TextInput> {
        self.field.clone()
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn filters(&self) -> SearchFilters {
        self.filters
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// What's typed: "!t " at the start switches to Open tabs with the rest
    /// as its query (after this update: the field is mid-change).
    fn typed(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rest) = text.strip_prefix(TABS_PREFIX).map(str::to_owned) else {
            self.set_query(text, cx);
            return;
        };
        // The search is left empty (its field too, once this change is done),
        // so the palette doesn't remember "!t".
        self.set_query(String::new(), cx);
        let field = self.field.clone();
        let on_tabs = self.on_tabs.clone();
        window.defer(cx, move |window, cx| {
            field.update(cx, |field, cx| field.set_text("", window, cx));
            match on_tabs {
                Some(on_tabs) => on_tabs(rest, window, cx),
                None => window.dispatch_action(Box::new(super::palette::SearchTabs), cx),
            }
        });
    }

    fn set_query(&mut self, text: String, cx: &mut Context<Self>) {
        if text == self.query {
            return;
        }
        self.query = text;
        self.typed = Some(Instant::now());
        self.first_results_ms = None;
        self.run(cx);
        self.arrange(true, cx);
    }

    pub fn set_kind(&mut self, kind: Kind, cx: &mut Context<Self>) {
        if kind == self.kind {
            return;
        }
        self.kind = kind;
        self.run(cx);
        self.arrange(true, cx);
    }

    /// Tab and ⇧Tab: the next or previous kind.
    pub fn cycle_kind(&mut self, step: isize, cx: &mut Context<Self>) {
        self.set_kind(self.kind.cycled(step), cx);
    }

    pub fn set_filters(&mut self, filters: SearchFilters, cx: &mut Context<Self>) {
        if filters == self.filters {
            return;
        }
        self.filters = filters;
        self.run(cx);
        self.arrange(true, cx);
    }

    fn request(&self) -> Request {
        let mut filters = self.filters;
        filters.kind = self.kind.result_kind();
        Request { query: self.query.trim().to_owned(), filters }
    }

    /// Whether `response` answers what's asked now: the same query and
    /// matching rules, and the kinds asked for (a search of both answers
    /// one of either).
    fn answers(response: &Response, now: &Request) -> bool {
        let (a, b) = (response.request.filters, now.filters);
        response.request.query == now.query
            && a.case_sensitive == b.case_sensitive
            && a.whole_word == b.whole_word
            && a.exact_phrase == b.exact_phrase
            && (a.kind == note_model::search::ResultKind::All || a.kind == b.kind)
    }

    fn current(&self) -> Option<&Response> {
        let now = self.request();
        self.response.as_ref().filter(|r| !self.stale && Self::answers(r, &now))
    }

    /// Searches in the background; asked again while one runs, it runs once
    /// more after.
    fn run(&mut self, cx: &mut Context<Self>) {
        let request = self.request();
        if request.query.is_empty() || self.current().is_some() {
            return;
        }
        if self.running {
            self.queued = true;
            return;
        }
        self.running = true;
        let index = self.service.read(cx).index.clone();
        let source = self.drafts.clone();
        let wants_web = matches!(self.kind, Kind::All | Kind::Web);
        // Chats: their titles and messages, on the chat index's thread.
        let chats = if matches!(self.kind, Kind::All | Kind::Chats) { crate::chat::search::index(&self.root, cx) } else { None };
        let used: Vec<String> = crate::launcher::recent::ids(cx).to_vec();
        self.run_meaning(&request, cx);
        cx.spawn(async move |this, cx| {
            // After the current update: the drafts come from the workspace.
            let drafts = cx.update(|cx| source.map(|d| d(cx)).unwrap_or_default());
            let task = cx.background_executor().spawn({
                let request = request.clone();
                async move {
                    let started = Instant::now();
                    let results = index.search_with_drafts(&request.query, "", LIMIT, request.filters, &drafts);
                    let has_page = index.has_page(&request.query);
                    let mut found = Found {
                        page_count: results.page_count,
                        block_count: results.block_count,
                        blocks: results.blocks,
                        ..Default::default()
                    };
                    for hit in results.pages {
                        if index.note(&hit.path).is_some_and(|record| record.drawing.is_some()) {
                            found.drawings.push(hit);
                        } else {
                            found.pages.push(hit);
                        }
                    }
                    if let Some(index) = chats {
                        found.chats = chat_hits(&index, &request.query);
                    }
                    if wants_web {
                        let words = request.query.clone();
                        found.web = crate::browsing::store()
                            .suggest(&words, WEB_LIMIT)
                            .unwrap_or_default()
                            .into_iter()
                            .map(|s| WebHit {
                                title: if s.title.trim().is_empty() { s.url.clone() } else { s.title },
                                url: s.url,
                                bookmarked: s.bookmarked,
                            })
                            .collect();
                    }
                    (found, has_page, started.elapsed())
                }
            });
            let (mut found, has_page, elapsed) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.running = false;
                found.applets = applets::find(&request.query, applets::Category::All, &used).into_iter().map(|a| a.id).collect();
                log::debug!(
                    "lens: {:?} in {:.1} ms ({} pages, {} drawings, {} blocks, {} web)",
                    request.query,
                    elapsed.as_secs_f64() * 1000.,
                    found.pages.len(),
                    found.drawings.len(),
                    found.block_count,
                    found.web.len()
                );
                // A refresh of the same search keeps the selection.
                let reset = this.response.as_ref().is_none_or(|r| r.request != request);
                this.stale = false;
                this.response = Some(Response { request, found, has_page, elapsed_ms: elapsed.as_secs_f64() * 1000. });
                if this.queued {
                    this.queued = false;
                    this.run(cx);
                }
                this.arrange(reset, cx);
            });
        })
        .detach();
    }

    /// Notes by meaning for `request`, when search by meaning runs and the
    /// query isn't a literal one; they join the rows when they come.
    fn run_meaning(&mut self, request: &Request, cx: &mut Context<Self>) {
        let literal = request.filters.case_sensitive || request.filters.whole_word || request.filters.exact_phrase;
        if literal || !matches!(self.kind, Kind::All | Kind::Meaning) || self.meaning.as_ref().is_some_and(|(q, _)| *q == request.query) {
            return;
        }
        let Some(embeddings) = crate::embeddings::get(&self.root) else { return };
        let index = self.service.read(cx).index.clone();
        let (root, query) = (self.root.clone(), request.query.clone());
        cx.spawn(async move |this, cx| {
            let hits = cx.background_executor().spawn({
                let query = query.clone();
                async move { meaning_hits(&embeddings, &index, &root, &query, "", 30) }
            });
            let hits = hits.await;
            let _ = this.update(cx, |this, cx| {
                // Only for the query still shown.
                if this.query.trim() == query.trim() {
                    this.meaning = Some((query, hits));
                    this.arrange(false, cx);
                }
            });
        })
        .detach();
    }

    /// The applets used last, else Tasks, Drawing and Chat.
    fn applets_used(&self, cx: &App) -> Vec<&'static str> {
        let mut ids: Vec<&'static str> =
            crate::launcher::recent::ids(cx).iter().filter_map(|id| applets::APPLETS.iter().find(|a| a.id == id).map(|a| a.id)).collect();
        for fallback in ["tasks", "drawing", "chat", "pomodoro", "graph"] {
            if !ids.contains(&fallback) {
                ids.push(fallback);
            }
        }
        ids
    }

    /// Recent notes (the explorer's Recent files that are notes), told apart
    /// from drawings off the UI thread.
    fn load_recent(&mut self, cx: &mut Context<Self>) {
        let titles = self.service.read(cx).index.titles();
        let mut paths: Vec<String> = super::prefs::saved(&self.root, cx).recent.into_iter().filter(|p| titles.contains_key(p)).collect();
        paths.truncate(6);
        let index = self.service.read(cx).index.clone();
        let task = cx.background_executor().spawn(async move {
            paths
                .into_iter()
                .map(|path| {
                    let record = index.note(&path);
                    let drawing = record.as_ref().is_some_and(|r| r.drawing.is_some());
                    let modified = record.as_ref().map(|r| r.modified_ms()).unwrap_or(0.);
                    let title = vault_index::catalog::title_of(&path);
                    let hit = SearchHit { kind: HitKind::Page, path, title, text: String::new(), position: modified as usize, score: 0 };
                    if drawing { Item::Drawing(hit) } else { Item::Page(hit) }
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let recent = task.await;
            let _ = this.update(cx, |this, cx| {
                this.recent = recent;
                if this.query.trim().is_empty() {
                    this.arrange(false, cx);
                }
            });
        })
        .detach();
    }

    /// Lays the lines out again. `reset` selects the first row.
    fn arrange(&mut self, reset: bool, cx: &mut Context<Self>) {
        let previous = self.lines.get(self.selected).and_then(Line::item).cloned();
        self.lines = if self.query.trim().is_empty() {
            model::arrange_empty(self.recent.clone(), self.recent_applets.clone(), self.kind)
        } else {
            match self.current() {
                Some(response) => match &self.meaning {
                    Some((query, hits)) if *query == response.request.query => {
                        let mut found = response.found.clone();
                        found.meaning = hits.clone();
                        model::arrange(&found, self.kind)
                    }
                    _ => model::arrange(&response.found, self.kind),
                },
                // Until the answer comes the rows shown stay, unless the kind
                // changed what they hold.
                None => self
                    .lines
                    .iter()
                    .filter(|l| l.item().is_none_or(|i| self.kind == Kind::All || i.kind() == self.kind))
                    .cloned()
                    .collect(),
            }
        };
        if let (Some(typed), true) = (self.typed, self.current().is_some()) {
            self.first_results_ms = Some(typed.elapsed().as_secs_f64() * 1000.);
            self.typed = None;
        }
        let rows = model::rows(&self.lines);
        let keep = (!reset).then(|| previous.and_then(|p| rows.iter().copied().find(|&i| self.lines[i].item() == Some(&p)))).flatten();
        self.selected = keep.or_else(|| rows.first().copied()).unwrap_or(0);
        self.place_glide(true);
        self.show_preview(cx);
        if reset {
            self.glide.to_top();
        }
        cx.notify();
    }

    fn selected_item(&self) -> Option<&Item> {
        self.lines.get(self.selected).and_then(Line::item)
    }

    fn place_glide(&mut self, jump: bool) {
        let (tops, _) = model::offsets(&self.lines);
        let Some(line) = self.lines.get(self.selected) else { return };
        let height = if matches!(line, Line::Row { top: true, .. }) { line.height() - 4. } else { line.height() };
        self.glide.place(tops[self.selected], height, jump);
    }

    /// Selects line `index` (a row), gliding the highlight there.
    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if index == self.selected || self.lines.get(index).and_then(Line::item).is_none() {
            return;
        }
        self.selected = index;
        self.place_glide(false);
        self.show_preview(cx);
        cx.notify();
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let rows = model::rows(&self.lines);
        if rows.is_empty() {
            return;
        }
        let at = rows.iter().position(|&i| i == self.selected).unwrap_or(0) as isize;
        let next = rows[(at + delta).clamp(0, rows.len() as isize - 1) as usize];
        self.select(next, cx);
    }

    fn key(&mut self, key: ui::InputKey, _: &mut Window, cx: &mut Context<Self>) -> bool {
        match key {
            // The caret keeps ← and →.
            ui::InputKey::Left | ui::InputKey::Right => return false,
            ui::InputKey::Down => self.step(1, cx),
            ui::InputKey::Up => self.step(-1, cx),
            ui::InputKey::PageDown => self.step(6, cx),
            ui::InputKey::PageUp => self.step(-6, cx),
            ui::InputKey::Enter { secondary, shift } => {
                let options = LinkOptions::from_modifiers(Modifiers { platform: secondary, shift, ..Default::default() });
                self.open_selected(options, cx);
            }
            ui::InputKey::Escape => cx.emit(ToolEvent::Close),
        }
        true
    }

    /// ⌘1–⌘9: the `n`th row (from 0).
    pub fn open_nth(&mut self, n: usize, cx: &mut Context<Self>) {
        if let Some(&line) = model::rows(&self.lines).get(n) {
            self.selected = line;
            self.place_glide(true);
            self.open_selected(LinkOptions::default(), cx);
        }
    }

    fn open_selected(&mut self, options: LinkOptions, cx: &mut Context<Self>) {
        match self.selected_item().cloned() {
            Some(item) => self.open(&item, options, cx),
            None if self.can_create() => {
                cx.emit(ToolEvent::CreatePage(self.query.trim().to_owned()));
                cx.emit(ToolEvent::Close);
            }
            None => {}
        }
    }

    fn open(&mut self, item: &Item, options: LinkOptions, cx: &mut Context<Self>) {
        match item {
            Item::Page(hit) | Item::Drawing(hit) => cx.emit(ToolEvent::OpenNote { path: hit.path.clone(), options }),
            Item::Block(hit) | Item::Meaning(hit) => cx.emit(ToolEvent::OpenAt { path: hit.path.clone(), offset: hit.position, options }),
            Item::Web(web) => cx.emit(ToolEvent::OpenUrl(web.url.clone())),
            Item::Applet(id) => cx.emit(ToolEvent::Launch(id)),
            // A chat opens as its link does, at the message, the words marked.
            Item::Chat(hit) => cx.emit(ToolEvent::OpenUrl(hit.href.clone())),
            Item::Today => {
                let (day, path) = self.today_path(cx);
                let exists = matches!(self.previews.get(&Key::Today), Some(Preview::Today(t)) if t.exists);
                cx.emit(ToolEvent::OpenDaily { day, options, path: exists.then_some(path) });
            }
            Item::ShowAll(kind, _) => {
                self.set_kind(*kind, cx);
                return;
            }
        }
        // After the open: closing drops the palette's subscription.
        if !options.background {
            cx.emit(ToolEvent::Close);
        }
    }

    /// `canCreate`: no page has the typed name.
    fn can_create(&self) -> bool {
        let Some(response) = self.current() else { return false };
        !response.has_page
            && creatable_name(&self.query)
            && !response.found.pages.iter().chain(response.found.drawings.iter()).any(|hit| hit.score == 0)
    }

    fn today_path(&self, cx: &App) -> (String, String) {
        let today = chrono::Local::now().date_naive();
        let rule = crate::launcher::creation_settings(cx).periodic_notes;
        (today.format("%Y-%m-%d").to_string(), note_model::creation::model::dated_path(rule.daily(), today))
    }

    // Previews.

    fn key_of(item: &Item) -> Key {
        match item {
            Item::Today => Key::Today,
            Item::Page(hit) => Key::Note { path: hit.path.clone(), position: None },
            Item::Block(hit) | Item::Meaning(hit) => Key::Note { path: hit.path.clone(), position: Some(hit.position) },
            Item::Drawing(hit) => Key::Drawing(hit.path.clone()),
            Item::Web(web) => Key::Web(web.url.clone()),
            Item::Applet(id) => Key::Applet(id),
            Item::Chat(hit) => Key::Chat(hit.href.clone()),
            Item::ShowAll(kind, _) => Key::ShowAll(*kind),
        }
    }

    /// The selection's preview: cross-fades from the last one, and loads
    /// what it needs in the background.
    fn show_preview(&mut self, cx: &mut Context<Self>) {
        if !PREVIEW && !self.peek {
            return;
        }
        let next = self.selected_item().cloned().map(|item| (Self::key_of(&item), item));
        if let Some((key, _)) = &next {
            self.load_preview(key.clone(), cx);
        }
        self.pane.want(next, |a, b| a.0 == b.0);
        self.swap_preview();
    }

    /// Shows the next preview once its data is there (`Crossfade::step`); a
    /// block result with a hit waits unseen to be scrolled to it.
    fn swap_preview(&mut self) {
        let previews = &self.previews;
        self.pane.step(
            |(key, _)| matches!(key, Key::Applet(_) | Key::Chat(_) | Key::ShowAll(_)) || previews.contains_key(key),
            |(key, item)| {
                matches!(item, Item::Block(_) | Item::Meaning(_))
                    && matches!(previews.get(key), Some(Preview::Note(note)) if note.hit.is_some())
            },
        );
    }

    fn load_preview(&mut self, key: Key, cx: &mut Context<Self>) {
        if self.previews.contains_key(&key) || self.loading.contains(&key) || matches!(key, Key::Applet(_) | Key::Chat(_) | Key::ShowAll(_))
        {
            return;
        }
        if self.previews.len() > PREVIEWS_KEPT {
            self.previews.clear();
        }
        self.loading.insert(key.clone());
        let index = self.service.read(cx).index.clone();
        let today = self.today_path(cx).1;
        let loaded = key.clone();
        let draft = match &key {
            Key::Note { path, .. } => {
                self.drafts.as_ref().and_then(|drafts| drafts(cx).into_iter().find(|(p, _)| p == path).map(|(_, text)| text))
            }
            _ => None,
        };
        let root = self.root.clone();
        let background = cx.background_executor().spawn(async move {
            match &loaded {
                Key::Note { path, position } => Some(Preview::Note(note_preview(&index, &root, path, *position, draft))),
                Key::Drawing(path) => Some(Preview::Drawing(DrawingPreview {
                    size: index.note(path).and_then(|r| r.drawing.as_ref().map(|d| (d.width, d.height))),
                    modified: index.note(path).map(|r| r.modified_ms()),
                    image: None,
                })),
                Key::Web(url) => {
                    let place = crate::browsing::store().place(url).ok().flatten();
                    Some(Preview::Web(WebPreview {
                        visits: place.as_ref().map_or(0, |p| p.visit_count),
                        last_visit: place.and_then(|p| p.last_visit),
                    }))
                }
                Key::Today => Some(Preview::Today(today_preview(&index, &today))),
                Key::Applet(_) | Key::Chat(_) | Key::ShowAll(_) => None,
            }
        });
        let vault = self.root.clone();
        cx.spawn(async move |this, cx| {
            let mut preview = background.await;
            // A drawing's picture: the cached preview, rendered into the cache
            // on the preview threads if missing. Never drawn live here.
            if let (Key::Drawing(path), Some(Preview::Drawing(drawing))) = (&key, preview.as_mut()) {
                drawing.image = drawing_image(&vault, path, cx).await;
            }
            let _ = this.update(cx, |this, cx| {
                this.loading.remove(&key);
                if let Some(preview) = preview {
                    this.previews.insert(key, preview);
                }
                cx.notify();
            });
        })
        .detach();
    }

    // Verification.

    /// The rows: (kind, path or id, title), for verification runs.
    pub fn rows_for_test(&self) -> Vec<(&'static str, String, String)> {
        self.lines
            .iter()
            .filter_map(Line::item)
            .map(|item| match item {
                Item::Today => ("today", String::new(), "Today".into()),
                Item::Page(h) => ("page", h.path.clone(), h.title.clone()),
                Item::Drawing(h) => ("drawing", h.path.clone(), h.title.clone()),
                Item::Block(h) => ("block", h.path.clone(), h.title.clone()),
                Item::Meaning(h) => ("meaning", h.path.clone(), h.title.clone()),
                Item::Web(w) => ("web", w.url.clone(), w.title.clone()),
                Item::Applet(id) => ("applet", (*id).to_owned(), applet(id).map(|a| a.name.to_owned()).unwrap_or_default()),
                Item::Chat(c) => ("chat", c.href.clone(), c.title.clone()),
                Item::ShowAll(kind, n) => ("show-all", kind.id().to_owned(), format!("{n}")),
            })
            .collect()
    }

    pub fn ready_for_test(&self) -> bool {
        self.query.trim().is_empty() || (self.current().is_some() && !self.running)
    }

    /// The selected row's place among the rows, and whether its preview has
    /// loaded.
    pub fn selection_for_test(&self) -> (usize, bool) {
        let rows = model::rows(&self.lines);
        let place = rows.iter().position(|&i| i == self.selected).unwrap_or(0);
        let loaded = self
            .pane
            .shown()
            .is_some_and(|(k, _)| self.previews.contains_key(k) || matches!(k, Key::Applet(_) | Key::Chat(_) | Key::ShowAll(_)));
        (place, loaded)
    }
}

fn applet(id: &str) -> Option<&'static Applet> {
    applets::APPLETS.iter().find(|a| a.id == id)
}

/// "edited 2 h ago", "yesterday", "Oct 18".
/// The palette's chats: the index's best, waiting briefly while it reads the store.
/// The first `limit` notes near `query` in meaning (`crate::embeddings`)
/// in `folder` (empty: the vault), as rows: the note's title, its nearest
/// passage on one line, and where it starts. The Search applet shows them
/// too.
pub(crate) fn meaning_hits(
    embeddings: &vault_embed::VaultEmbeddings,
    index: &crate::index::Index,
    root: &std::path::Path,
    query: &str,
    folder: &str,
    limit: usize,
) -> Vec<SearchHit> {
    let hits = match embeddings.search(query, folder, limit) {
        Ok(hits) => hits,
        Err(error) => {
            log::warn!("lens: search by meaning: {error}");
            return Vec::new();
        }
    };
    hits.into_iter()
        .map(|hit| {
            let title =
                index.note(&hit.path).map(|record| record.title.clone()).unwrap_or_else(|| vault_index::catalog::title_of(&hit.path));
            let passage = std::fs::read_to_string(root.join(&hit.path))
                .ok()
                .and_then(|text| text.get(hit.start..hit.end).map(|p| p.split_whitespace().collect::<Vec<_>>().join(" ")))
                .unwrap_or_default();
            SearchHit {
                kind: HitKind::Block,
                path: hit.path,
                title,
                text: passage.chars().take(200).collect(),
                position: hit.start,
                score: 0,
            }
        })
        .collect()
}

fn chat_hits(index: &chat_store::search::SearchIndex, query: &str) -> Vec<model::ChatHit> {
    let started = Instant::now();
    let mut results = None;
    while let Some(found) = index.search_blocking(query, 20, std::time::Duration::from_secs(2)) {
        let done = !found.indexing || started.elapsed() > std::time::Duration::from_millis(1500);
        results = Some(found);
        if done {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    results
        .map(|r| r.hits)
        .unwrap_or_default()
        .into_iter()
        .map(|hit| {
            let href = match &hit.message {
                Some(message) => chat_model::links::message_href(&hit.thread, message, Some(query)),
                None => chat_model::links::chat_href(&hit.thread),
            };
            model::ChatHit { thread: hit.thread, title: hit.title, message: hit.message, snippet: hit.snippet, at: hit.at, href }
        })
        .collect()
}

pub(super) fn ago(ms: f64) -> String {
    let now = chrono::Local::now().timestamp_millis() as f64;
    let minutes = ((now - ms) / 60_000.).max(0.);
    if minutes < 1. {
        "just now".into()
    } else if minutes < 60. {
        format!("{} min ago", minutes as i64)
    } else if minutes < 24. * 60. {
        format!("{} h ago", (minutes / 60.) as i64)
    } else if minutes < 48. * 60. {
        "yesterday".into()
    } else {
        use chrono::TimeZone as _;
        chrono::Local.timestamp_millis_opt(ms as i64).single().map(|d| d.format("%b %-d").to_string()).unwrap_or_default()
    }
}

/// A path's folders, for a crumb: `Music/Piano/Voicings.md` → Music, Piano.
pub(super) fn folders(path: &str) -> Vec<String> {
    let mut parts: Vec<String> = path.split('/').map(str::to_owned).collect();
    parts.pop();
    parts
}

/// A block's text as a task: (text, done) when it starts `[ ]` or `[x]`.
fn task(text: &str) -> Option<(String, bool)> {
    let text = text.trim_start();
    let text = text.strip_prefix("- ").or_else(|| text.strip_prefix("* ")).unwrap_or(text);
    let (done, rest) = if let Some(rest) = text.strip_prefix("[ ] ") {
        (false, rest)
    } else if let Some(rest) = text.strip_prefix("[x] ").or_else(|| text.strip_prefix("[X] ")) {
        (true, rest)
    } else {
        return None;
    };
    Some((rest.lines().next().unwrap_or("").trim().to_owned(), done))
}

/// The most Markdown a preview parses; a longer note shows this much around
/// the hit (or its start), so a huge note can't stall the palette.
const PREVIEW_BYTES: usize = 120_000;

/// The byte range of `body` a preview shows: all of it, or for a note longer
/// than `limit` that much around `near` (else from its start), cut at line
/// starts and always on character boundaries.
fn stretch(body: &str, near: Option<usize>, limit: usize) -> (usize, usize) {
    if body.len() <= limit {
        return (0, body.len());
    }
    let floor = |mut at: usize| {
        at = at.min(body.len());
        while !body.is_char_boundary(at) {
            at -= 1;
        }
        at
    };
    let from = floor(near.map_or(0, |at| at.saturating_sub(limit / 4)));
    let from = body[..from].rfind('\n').map_or(0, |at| at + 1);
    let end = floor(from + limit);
    let to = body[..end].rfind('\n').filter(|at| *at > from).unwrap_or(end);
    (from, to)
}

/// A note's preview, read off the UI thread: its tags and backlinks from the
/// index, and its Markdown from `draft` (unsaved edits) or the file.
pub(super) fn note_preview(
    index: &vault_index::VaultIndex,
    root: &std::path::Path,
    path: &str,
    position: Option<usize>,
    draft: Option<String>,
) -> NotePreview {
    let Some(record) = index.note(path) else { return NotePreview { missing: true, ..Default::default() } };
    let Some(full) = draft.or_else(|| std::fs::read_to_string(root.join(path)).ok()) else {
        return NotePreview { missing: true, ..Default::default() };
    };
    // The body: after the frontmatter, and the blank lines after it.
    let header = if full.starts_with(&record.header) { record.header.len() } else { 0 };
    let after = &full[header..];
    let lead = after.len() - after.trim_start_matches(['\n', '\r']).len();
    let body = &after[lead..];
    // Block offsets are into the text after the frontmatter.
    let blocks = &record.blocks.blocks;
    let offset = record.header.len();
    let hit = position
        .and_then(|p| {
            blocks
                .iter()
                .find(|b| p >= b.from + offset && p < (b.to + offset).max(b.from + offset + 1))
                .or_else(|| blocks.iter().rev().find(|b| b.from + offset <= p))
        })
        .map(|b| (b.from.saturating_sub(lead), b.to.saturating_sub(lead)));
    let (from, to) = stretch(body, hit.map(|(start, _)| start), PREVIEW_BYTES);
    let text = body[from..to].to_owned();
    // The index's offsets may be from an older version of the file: keep the
    // hit only where it still falls on characters in the shown stretch.
    let hit = hit
        .filter(|(start, end)| *start >= from && *end <= to && start < end && body.is_char_boundary(*start) && body.is_char_boundary(*end))
        .map(|(start, end)| ((start - from) as u32, (end - from) as u32));
    let (groups, _) = index.linked(path);
    NotePreview {
        tags: record.tags.iter().take(4).map(|t| format!("#{}", t.trim_start_matches('#'))).collect(),
        modified: Some(record.modified_ms()),
        backlinks: groups.len(),
        text,
        hit,
        cut: (from > 0, to < body.len()),
        missing: false,
    }
}

/// Today's daily note: whether it exists, its words and its tasks.
fn today_preview(index: &vault_index::VaultIndex, path: &str) -> TodayPreview {
    let Some(record) = index.note(path) else { return TodayPreview::default() };
    let words = record.blocks.blocks.iter().map(|b| b.text.split_whitespace().count()).sum();
    let tasks = record.blocks.blocks.iter().filter_map(|b| task(&b.text)).take(5).collect();
    TodayPreview { exists: true, words, tasks }
}

/// A drawing's cached preview picture (rendered into the cache on the
/// preview threads when missing), read off the UI thread.
async fn drawing_image(vault: &std::path::Path, path: &str, cx: &mut AsyncApp) -> Option<Arc<Image>> {
    let record = crate::index::of(vault).note(path)?;
    let meta = record.drawing.clone()?;
    let tier = note_model::embeds::drawing_preview_tier(560., 2.);
    let key = drawing::preview_cache::key(&meta.revision, drawing::preview_cache::RENDERER, tier, None);
    let cached = crate::drawing::previews::service().cache().file(&key).filter(|file| file.is_file());
    let file = match cached {
        Some(file) => file,
        None => crate::drawing::previews::render(vault.join(path), tier, None).await.ok()?,
    };
    let bytes = cx.background_executor().spawn(async move { std::fs::read(file).ok() }).await?;
    Some(Arc::new(Image::from_bytes(ImageFormat::Png, bytes)))
}

// Drawing.

impl LensSearch {
    /// A result's row (`chrome::row`): its kind's glyph on a tile of the
    /// kind's hue (a page's favicon from history), the title, then where it
    /// is a step dimmer: a note's folders, a block's note, a page's site and
    /// path. Matches are marked in both lines.
    fn item_spec(&self, item: &Item) -> RowSpec {
        let ranges = |text: &str| highlight_ranges(text, &self.query, self.filters);
        let spec = |icon: &'static str, tint: Option<Tint>, title: String, place: chrome::Place| {
            let mut spec = RowSpec::new(icon, tint, title);
            spec.ranges = ranges(&spec.title);
            spec.place_ranges = ranges(&chrome::place_text(&place));
            spec.place = place;
            spec
        };
        let quiet = |text: String| vec![(text, chrome::Ink::Rest)];
        match item {
            Item::Today => {
                let date = chrono::Local::now().format("%A, %-d %B").to_string();
                let tasks = match self.previews.get(&Key::Today) {
                    Some(Preview::Today(t)) if t.exists => format!("{} tasks", t.tasks.iter().filter(|(_, done)| !done).count()),
                    _ => String::new(),
                };
                let mut spec = spec("sun", Some(hue::TODAY), "Today".into(), chrome::with_tail(vec![(date, chrome::Ink::Lead)], tasks));
                spec.ranges.clear();
                spec.place_ranges.clear();
                spec
            }
            Item::Page(hit) | Item::Drawing(hit) => {
                let drawing = matches!(item, Item::Drawing(_));
                let when = (self.query.trim().is_empty() && hit.position > 0)
                    .then(|| format!("edited {}", ago(hit.position as f64)))
                    .unwrap_or_default();
                let place = chrome::with_tail(chrome::folder_place(&hit.path), when);
                spec(
                    if drawing { "pen-line" } else { "file-text" },
                    Some(if drawing { hue::DRAWING } else { hue::PAGE }),
                    hit.title.clone(),
                    place,
                )
            }
            Item::Block(hit) => {
                let text = hit.text.replace('\n', " ");
                let mut place = vec![(hit.title.clone(), chrome::Ink::Lead)];
                let folders = folders(&hit.path);
                if !folders.is_empty() {
                    place.push(("  in  ".to_owned(), chrome::Ink::Mark));
                    place.push((folders.join(" › "), chrome::Ink::Rest));
                }
                let mut spec = spec("text-align-start", Some(hue::PAGE), text, place);
                spec.weight = FontWeight::NORMAL;
                // The block's text holds the match; its note's name, marked
                // too, would compete with it.
                spec.place_ranges.clear();
                spec
            }
            Item::Meaning(hit) => {
                // The note, then its nearest passage: what made it near.
                let mut spec = spec("file-text", Some(hue::PAGE), hit.title.clone(), quiet(hit.text.clone()));
                spec.place_ranges.clear();
                spec
            }
            Item::Web(web) => {
                let place = chrome::web_place(&web.url);
                let mut spec = spec(if web.bookmarked { "bookmark" } else { "globe" }, Some(hue::WEB), web.title.clone(), place);
                spec.image = crate::browsing::stored_page_icon(&web.url);
                if web.bookmarked {
                    spec.quiet.push("Bookmark");
                }
                spec
            }
            Item::Applet(id) => {
                let applet = applet(id);
                spec(
                    applet.map_or("layout-grid", |a| a.icon),
                    Some(hue::APPLET),
                    applet.map_or("", |a| a.name).to_owned(),
                    quiet(applet.map_or("", |a| a.description).to_owned()),
                )
            }
            Item::Chat(c) => {
                let place = if c.snippet.is_empty() { quiet(format!("Chat · {}", ago(c.at as f64))) } else { quiet(c.snippet.clone()) };
                spec("message-square", Some(hue::CHAT), c.title.clone(), place)
            }
            Item::ShowAll(kind, n) => {
                let mut spec = spec(
                    "chevrons-down",
                    None,
                    format!("Show all {} {}", ui_count(*n), kind.noun()),
                    vec![(format!("Tab to {}", kind.label()), chrome::Ink::Mark)],
                );
                spec.ranges.clear();
                spec.place_ranges.clear();
                spec.weight = FontWeight::NORMAL;
                spec
            }
        }
    }

    fn render_list(&self, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let rows = model::rows(&self.lines);
        let (_, total) = model::offsets(&self.lines);
        let mut children: Vec<AnyElement> = Vec::with_capacity(self.lines.len() + 1);
        if self.selected_item().is_some() {
            children.push(chrome::glide(look, &self.glide).into_any_element());
        }
        // ⌘1–⌘9 for the first nine rows, shown on each.
        let shortcut = |index: usize| rows.iter().position(|&i| i == index).filter(|p| *p < 9).map(|p| format!("⌘{}", p + 1));
        for (index, line) in self.lines.iter().enumerate() {
            match line {
                Line::Header { label, count } => {
                    children.push(chrome::divider_header(look, label, count.map(ui_count), line.height()).into_any_element())
                }
                Line::Row { item, top } => {
                    let mut spec = self.item_spec(item);
                    let selected = index == self.selected;
                    if *top {
                        spec.chips = self.top_chips(item, cx);
                    }
                    let open = item.clone();
                    let row = chrome::row(look, ("lens-row", index), spec, selected, shortcut(index), line.height())
                        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                            if *hovered {
                                this.select(index, cx);
                            }
                        }))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                            this.select(index, cx);
                            this.open(&open, LinkOptions::from_modifiers(event.modifiers()), cx);
                        }));
                    children.push(row.into_any_element());
                }
            }
        }
        if self.lines.is_empty() {
            children.push(self.render_empty(look).into_any_element());
        }
        div()
            .id("lens-list")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.glide.scroll)
            .pt(px(6.))
            .pb(px(12.))
            .px(px(8.))
            .child(div().relative().w_full().min_h(px(total)).children(children))
            .into_any_element()
    }

    fn top_chips(&self, item: &Item, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let chip = |id: &'static str, label: &'static str, options: LinkOptions, item: Item, cx: &mut Context<Self>| {
            ui::Chip::new(id, label).xsmall().on_click(cx.listener(move |this, _, _, cx| this.open(&item, options, cx))).into_any_element()
        };
        let background = LinkOptions { keep: true, background: true, side: false };
        let beside = LinkOptions { keep: false, background: false, side: true };
        vec![
            chip("lens-top-open", "↵ Open", LinkOptions::default(), item.clone(), cx),
            chip("lens-top-bg", "⌘↵ Background", background, item.clone(), cx),
            chip("lens-top-side", "⇧↵ Beside", beside, item.clone(), cx),
        ]
    }

    fn render_empty(&self, look: &Look) -> Div {
        let text = if self.query.trim().is_empty() {
            match self.kind {
                Kind::Blocks => "Type to search blocks.".to_owned(),
                Kind::Meaning => "Type a few words or a question.".to_owned(),
                _ => "Nothing recent yet.".to_owned(),
            }
        } else if self.current().is_none() {
            "Searching…".to_owned()
        } else if self.kind == Kind::Meaning && crate::embeddings::get(&self.root).is_none() {
            "Search by meaning is off. Turn it on in Settings → Search.".to_owned()
        } else if self.can_create() {
            format!("No matches. ↵ creates “{}” in your inbox.", self.query.trim())
        } else {
            format!(
                "No {} match. Try fewer words, or turn off strict matching in the scope menu.",
                if self.kind == Kind::All { "results".to_owned() } else { self.kind.noun().to_owned() }
            )
        };
        div().px(px(14.)).py(px(30.)).text_color(look.faint).child(text)
    }

    fn render_preview(&self, look: &Look, key: &Key, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let data = self.previews.get(key);
        let body: AnyElement = match item {
            Item::Today => self.render_today(look, data, cx),
            Item::Page(hit) | Item::Block(hit) | Item::Meaning(hit) => {
                let note = match data {
                    Some(Preview::Note(note)) => Some(note),
                    _ => None,
                };
                let mut crumbs = folders(&hit.path);
                crumbs.push(hit.title.clone());
                let mut chips: Vec<String> = Vec::new();
                if let Some(note) = note {
                    if note.backlinks > 0 {
                        chips.push(format!("{} backlink{}", note.backlinks, if note.backlinks == 1 { "" } else { "s" }));
                    }
                    if let Some(m) = note.modified {
                        chips.push(format!("edited {}", ago(m)));
                    }
                    chips.extend(note.tags.iter().cloned());
                }
                if matches!(item, Item::Block(_)) {
                    chips.insert(0, "block".into());
                }
                let position = match item {
                    Item::Block(hit) | Item::Meaning(hit) => Some(hit.position),
                    _ => None,
                };
                let body = note.filter(|n| !n.missing).map(|note| {
                    // A block result: its first match lit as the selection, else the whole block.
                    let select = note.hit.map(|(start, end)| {
                        let block = note.text.get(start as usize..end as usize).unwrap_or("");
                        highlight_ranges(block, &self.query, self.filters)
                            .first()
                            .map_or((start, end), |(a, b)| (start + *a as u32, start + *b as u32))
                    });
                    div().mt(px(10.)).child(self.docs.element(&doc_key(&hit.path, position), note, select, self.preview_width.get(), cx))
                });
                let cut = |shown: bool, place: &str| {
                    shown.then(|| {
                        div()
                            .my(px(6.))
                            .text_style(ui::Type::Small)
                            .text_color(look.faint)
                            .child(format!("More of the note {place} · ↵ opens it"))
                    })
                };
                let (above, below) = note.map_or((false, false), |n| n.cut);
                let missing = note
                    .is_some_and(|n| n.missing)
                    .then(|| div().mt(px(10.)).text_color(look.faint).child("This note isn't in the index yet."));
                div()
                    .child(chrome::crumb(look, &crumbs))
                    .child(
                        chrome::sheet(look)
                            .child(chrome::title(look, hit.title.clone()))
                            .child(chrome::meta_chips(look, &chips))
                            .children(cut(above, "above"))
                            .children(body)
                            .children(cut(below, "below"))
                            .children(missing),
                    )
                    .into_any_element()
            }
            Item::Drawing(hit) => {
                let drawing = match data {
                    Some(Preview::Drawing(d)) => Some(d),
                    _ => None,
                };
                let mut crumbs = folders(&hit.path);
                crumbs.push(hit.title.clone());
                let mut chips = vec!["drawing".to_owned()];
                if let Some((w, h)) = drawing.and_then(|d| d.size) {
                    chips.push(format!("{} × {}", w.round() as i64, h.round() as i64));
                }
                if let Some(m) = drawing.and_then(|d| d.modified) {
                    chips.push(format!("edited {}", ago(m)));
                }
                let picture: AnyElement = match drawing.and_then(|d| d.image.clone()) {
                    Some(image) => img(image).w_full().h_full().object_fit(ObjectFit::Contain).into_any_element(),
                    None => div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(look.faint)
                        .child(if drawing.is_some() { "Preparing the preview…" } else { "" })
                        .into_any_element(),
                };
                div()
                    .child(chrome::crumb(look, &crumbs))
                    .child(chrome::title(look, hit.title.clone()))
                    .child(chrome::meta_chips(look, &chips))
                    .child(
                        div()
                            .mt(px(10.))
                            .h(px(280.))
                            .rounded(px(12.))
                            .overflow_hidden()
                            .bg(look.sheet)
                            .shadow(ui::tint::sheet_shadow(&look.c))
                            .child(picture),
                    )
                    .child(
                        div()
                            .mt(px(10.))
                            .text_size(px(12.))
                            .text_color(look.faint)
                            .child("The cached preview image; open the drawing to edit it."),
                    )
                    .into_any_element()
            }
            Item::Web(web) => {
                let page = match data {
                    Some(Preview::Web(w)) => Some(w),
                    _ => None,
                };
                let mut chips = Vec::new();
                if web.bookmarked {
                    chips.push("bookmark".to_owned());
                }
                if let Some(page) = page {
                    if page.visits > 0 {
                        chips.push(format!("visited {}×", page.visits));
                    }
                    if let Some(at) = page.last_visit {
                        chips.push(format!("last {}", ago(at as f64)));
                    }
                }
                div()
                    .child(chrome::crumb(look, &["Web".to_owned(), if web.bookmarked { "Bookmarks".into() } else { "History".into() }]))
                    .child(
                        chrome::sheet(look).child(chrome::title(look, web.title.clone())).child(chrome::meta_chips(look, &chips)).child(
                            div()
                                .mt(px(10.))
                                .font_family(ui::MONO)
                                .text_size(px(12.))
                                .text_color(look.hue(hue::WEB))
                                .line_clamp(3)
                                .child(web.url.clone()),
                        ),
                    )
                    .child(div().mt(px(10.)).text_size(px(12.)).text_color(look.faint).child("Opens in a new tab."))
                    .into_any_element()
            }
            Item::Chat(c) => div()
                .child(chrome::crumb(
                    look,
                    &["Chats".to_owned(), if c.message.is_some() { "Message".to_owned() } else { "Title".to_owned() }],
                ))
                .child(
                    chrome::sheet(look)
                        .child(chrome::title(look, c.title.clone()))
                        .when(!c.snippet.is_empty(), |d| d.child(div().mt(px(6.)).text_color(look.dim).child(c.snippet.clone()))),
                )
                .child(div().mt(px(10.)).text_size(px(12.)).text_color(look.faint).child(if c.message.is_some() {
                    "Opens the chat at this message, the words marked."
                } else {
                    "Opens the chat."
                }))
                .into_any_element(),
            Item::Applet(id) => {
                let applet = applet(id);
                div()
                    .child(chrome::crumb(look, &["Applets".to_owned(), applet.map_or("", |a| a.category.label()).to_owned()]))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .mt(px(6.))
                            .mb(px(18.))
                            .child(
                                ui::IconTile::new(applet.map_or("layout-grid", |a| a.icon))
                                    .color(look.hue(hue::APPLET))
                                    .edged()
                                    .box_size(px(72.))
                                    .glyph(px(34.))
                                    .rounded(px(20.)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(chrome::title(look, applet.map_or("", |a| a.name).to_owned()).mb_0())
                                    .child(div().text_color(look.dim).child(applet.map_or("", |a| a.description).to_owned())),
                            ),
                    )
                    .into_any_element()
            }
            Item::ShowAll(kind, n) => div()
                .child(chrome::crumb(look, &["Results".to_owned(), kind.label().to_owned()]))
                .child(chrome::title(look, format!("{} {}", ui_count(*n), kind.noun())))
                .child(div().text_color(look.dim).child(format!("All shows the first {}. ↵ or Tab shows them all.", kind.cap())))
                .into_any_element(),
        };
        body
    }

    fn render_today(&self, look: &Look, data: Option<&Preview>, cx: &mut Context<Self>) -> AnyElement {
        let today = match data {
            Some(Preview::Today(t)) => Some(t),
            _ => None,
        };
        let now = chrono::Local::now();
        let hour = chrono::Timelike::hour(&now);
        let greeting = if hour < 12 {
            "Good morning"
        } else if hour < 18 {
            "Good afternoon"
        } else {
            "Good evening"
        };
        let tile = |dh: Tint| {
            let ink = look.hue(dh);
            div()
                .rounded(px(12.))
                .px(px(12.))
                .py(px(10.))
                .bg(linear_gradient(
                    150.,
                    linear_color_stop(ink.opacity(look.a(0.13, 0.2)), 0.),
                    linear_color_stop(ink.opacity(look.a(0.03, 0.05)), 1.),
                ))
                .border_1()
                .border_color(ink.opacity(look.a(0.22, 0.28)))
        };
        let tile_head = |title: &str, keys: &str| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(look.fg).child(title.to_owned()))
                .child(ui::Kbd::new(keys.to_owned()))
        };
        let (_, path) = self.today_path(cx);
        let daily = {
            let sub = match today {
                Some(t) if t.exists => {
                    format!("{} · {} word{}", path.trim_end_matches(".md"), ui_count(t.words), if t.words == 1 { "" } else { "s" })
                }
                Some(_) => format!("{} · not created yet: ↵ creates it", path.trim_end_matches(".md")),
                None => path.trim_end_matches(".md").to_owned(),
            };
            let tasks = today.map(|t| t.tasks.clone()).unwrap_or_default();
            let mint = look.hue(hue::TODAY);
            tile(hue::TODAY)
                .child(tile_head("Daily note", "↵"))
                .child(div().text_size(px(12.)).text_color(look.dim).child(sub))
                .when(!tasks.is_empty(), |d| {
                    d.child(div().mt(px(9.)).flex().flex_col().gap(px(5.)).children(tasks.into_iter().enumerate().map(
                        |(i, (text, done))| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(9.))
                                .when(done, |d| d.text_color(look.faint).line_through())
                                .child(ui::Checkbox::new(("lens-today-task", i)).checked(done).color(mint).box_size(px(13.)))
                                .child(div().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(text))
                        },
                    )))
                })
                .when(today.is_some_and(|t| t.exists && t.tasks.is_empty()), |d| {
                    d.child(div().mt(px(8.)).text_size(px(12.)).text_color(look.faint).child("No tasks in today's note."))
                })
        };
        let pomodoro = self.pomodoro(cx).map(|p| {
            let amber = look.hue(hue::DRAWING);
            tile(hue::DRAWING).flex_1().child(tile_head("Pomodoro", "")).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .mt(px(8.))
                    .child(ui::ProgressRing::new(p.progress, 50.).stroke(5.).color(amber).track(amber.opacity(0.2)))
                    .child(
                        div()
                            .child(
                                div()
                                    .text_size(px(28.))
                                    .line_height(px(30.))
                                    .font_weight(FontWeight::LIGHT)
                                    .tabular_nums()
                                    .text_color(look.fg)
                                    .child(p.clock),
                            )
                            .child(div().text_size(px(12.)).text_color(look.dim).child(p.status)),
                    ),
            )
        });
        div()
            .child(chrome::crumb(look, &[now.format("%A, %-d %B").to_string()]))
            .child(chrome::title(look, greeting))
            .child(
                div().flex().flex_col().gap(px(10.)).mt(px(6.)).child(daily).children(pomodoro.map(|p| div().flex().gap(px(10.)).child(p))),
            )
            .into_any_element()
    }

    /// The Pomodoro's state, when Organize has it in memory.
    fn pomodoro(&self, cx: &App) -> Option<Pomodoro> {
        let organize = crate::organize::service::Organize::current(cx)?;
        let organize = organize.read(cx);
        let settings = organize.pomodoro_settings();
        let state = &organize.pomodoro;
        let now = chrono::Local::now().timestamp_millis();
        let remaining = organize::pomodoro::remaining_of(state, &settings, now);
        let status = match state.status {
            organize::pomodoro::Status::Running => format!("{} · round {}", state.phase.name(), state.round + 1),
            organize::pomodoro::Status::Paused => format!("{} · paused", state.phase.name()),
            organize::pomodoro::Status::Idle => "Not running".to_owned(),
        };
        Some(Pomodoro {
            clock: organize::pomodoro::clock(remaining),
            progress: organize::pomodoro::progress_of(state, &settings, now) as f32,
            status,
        })
    }

    /// The preview over the palette on or off (`render_peek`); while on it
    /// holds the focus.
    pub fn set_peek(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if on == self.peek {
            return;
        }
        self.peek = on;
        if on {
            self.show_preview(cx);
            // Only the preview takes input while it is held.
            window.focus(&self.peek_focus, cx);
        } else {
            self.focus_input(window, cx);
        }
        cx.notify();
    }

    pub fn peeking(&self) -> bool {
        self.peek
    }

    /// The preview pane with its text laid out `text_width` wide: the shown
    /// preview (a block result scrolled to its hit once laid out).
    fn preview_pane(&mut self, look: &Look, text_width: f32, cx: &mut Context<Self>) -> AnyElement {
        self.preview_width.set(text_width);
        if self.pane.held() {
            let painted = match self.pane.shown() {
                Some((Key::Note { path, position }, _)) => self.docs.get(&doc_key(path, *position)).and_then(|doc| {
                    let doc = doc.borrow();
                    doc.selection().and_then(|(start, _)| doc.point_for(start))
                }),
                _ => None,
            };
            if let Some(at) = painted {
                let scroll = &self.pane.scroll;
                let top = at.y - scroll.bounds().top() - scroll.offset().y;
                scroll.set_offset(point(px(0.), -(top - px(60.)).max(px(0.))));
                self.pane.release();
            }
        }
        let opacities = self.pane.opacities();
        let shown = self.pane.shown().cloned().map(|(key, item)| self.render_preview(look, &key, &item, cx));
        let fading = self.pane.fading().cloned().filter(|_| opacities.1 > 0.).map(|(key, item)| self.render_preview(look, &key, &item, cx));
        chrome::preview_layers("lens-preview", look, &self.pane.scroll, self.pane.fading_scroll(), opacities, shown, fading)
            .into_any_element()
    }

    /// Whether the held preview is still settling (its data loading, a
    /// block scrolling to its hit): the palette draws again next frame.
    pub fn peek_busy(&self) -> bool {
        self.peek && self.pane.busy()
    }

    /// The preview while toggled on, `width` × `height`, for the palette to
    /// draw over itself; nothing when off or nothing is selected.
    pub fn render_peek(&mut self, width: f32, height: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.peek || self.selected_item().is_none() {
            return None;
        }
        // The palette draws this before this view draws: take the preview
        // that is ready now.
        self.swap_preview();
        let look = Look::of(ui::colors(cx));
        let pane = self.preview_pane(&look, width - 36. - 32., cx);
        let page = height - 120.;
        let sheet = chrome::peek_sheet(&look, &self.peek_focus, width, height, pane).on_key_down(cx.listener(
            move |this, event: &KeyDownEvent, window, cx| {
                cx.stop_propagation();
                if event.keystroke.key == "escape" {
                    this.set_peek(false, window, cx);
                    return;
                }
                chrome::peek_key(&this.pane.scroll, &event.keystroke.key, page);
                cx.notify();
            },
        ));
        Some(sheet.into_any_element())
    }

    /// The active refinements' names: the kind when it isn't All, then the
    /// matching rules that are on.
    fn refinements(&self) -> Vec<&'static str> {
        let mut on = Vec::new();
        if self.kind != Kind::All {
            on.push(self.kind.label());
        }
        for (label, set) in [
            ("Match case", self.filters.case_sensitive),
            ("Whole words", self.filters.whole_word),
            ("Exact phrase", self.filters.exact_phrase),
        ] {
            if set {
                on.push(label);
            }
        }
        on
    }

    /// Opens or closes the Refine section (the filters stay either way).
    pub fn toggle_refine(&mut self, cx: &mut Context<Self>) {
        self.refine_open = !self.refine_open;
        self.refine.go(if self.refine_open { 1. } else { 0. }, chrome::REFINE_SLIDE);
        cx.notify();
    }

    /// The section's width now (0 closed), easing as it opens and closes.
    pub fn refine_width(&self) -> f32 {
        chrome::REFINE_WIDTH * self.refine.value()
    }

    pub fn refine_moving(&self) -> bool {
        self.refine.moving()
    }

    /// Clears the kind and the matching rules.
    pub fn clear_refinements(&mut self, cx: &mut Context<Self>) {
        let mut filters = self.filters;
        filters.case_sensitive = false;
        filters.whole_word = false;
        filters.exact_phrase = false;
        self.set_filters(filters, cx);
        self.set_kind(Kind::All, cx);
        cx.notify();
    }

    /// The Refine section: the kinds (with counts), then the matching
    /// rules, then Clear filters when something is on. It is drawn at its
    /// full width inside a clip that widens as it opens, so it never reflows.
    fn render_refine(&self, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let found = self.counts().filter(|_| !self.query.trim().is_empty());
        let heading = |label: &'static str| {
            div()
                .px(px(10.))
                .pt(px(12.))
                .pb(px(4.))
                .text_style(ui::Type::Caption)
                .font_weight(FontWeight::MEDIUM)
                .text_color(look.faint)
                .child(label)
        };
        let kinds = Kind::ALL.iter().map(|&kind| {
            let on = kind == self.kind;
            div()
                .id(("refine-kind", kind as usize))
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(28.))
                .px(px(10.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_color(if on { look.fg } else { look.dim })
                .when(on, |d| d.bg(look.c.floating_selected()))
                .when(!on, |d| d.hover(|d| d.bg(look.mini)))
                .child(div().w(px(14.)).flex_none().children(on.then(|| ui::Icon::new("check").size_px(px(13.)).color(look.fg))))
                .child(div().flex_1().child(kind.label()))
                .children(
                    found.map(|f| div().font_family(ui::MONO).text_size(px(10.5)).text_color(look.faint).child(ui_count(f.count(kind)))),
                )
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_kind(kind, cx);
                    this.focus_input(window, cx);
                }))
                .into_any_element()
        });
        let filters = self.filters;
        let rules: [(&'static str, &'static str, bool, fn(&mut SearchFilters)); 3] = [
            ("refine-case", "Match case", filters.case_sensitive, |f| f.case_sensitive = !f.case_sensitive),
            ("refine-word", "Whole words", filters.whole_word, |f| f.whole_word = !f.whole_word),
            ("refine-phrase", "Exact phrase", filters.exact_phrase, |f| f.exact_phrase = !f.exact_phrase),
        ];
        let rules = rules.into_iter().map(|(id, label, on, flip)| {
            div()
                .px(px(10.))
                .py(px(4.))
                .child(ui::Switch::new(id).label(label).trailing().checked(on).on_change(cx.listener(move |this, _: &bool, window, cx| {
                    let mut f = this.filters;
                    flip(&mut f);
                    this.set_filters(f, cx);
                    this.focus_input(window, cx);
                })))
                .into_any_element()
        });
        let active = !self.refinements().is_empty();
        div()
            .w(px(chrome::REFINE_WIDTH))
            .h_full()
            .flex()
            .flex_col()
            .px(px(8.))
            .pb(px(10.))
            .text_style(ui::Type::Body)
            .child(heading("Kind"))
            .children(kinds)
            .child(heading("Matching"))
            .children(rules)
            .child(div().flex_1())
            .when(active, |d| {
                d.child(
                    div()
                        .id("refine-clear")
                        .mx(px(10.))
                        .text_style(ui::Type::Small)
                        .text_color(look.dim)
                        .cursor_pointer()
                        .hover(|d| d.text_color(look.fg))
                        .child("Clear filters")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.clear_refinements(cx);
                            this.focus_input(window, cx);
                        })),
                )
            })
            .into_any_element()
    }

    /// Kinds' counts for the bar (with a query).
    fn counts(&self) -> Option<&Found> {
        self.current().map(|r| &r.found)
    }
}

/// `count` with thousands separators.
fn ui_count(n: usize) -> String {
    super::count(n)
}

impl Render for LensSearch {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let look = Look::of(&c);
        self.glide.tick();
        if PREVIEW || self.peek {
            self.swap_preview();
        }
        if self.glide.moving() || self.refine.moving() || ((PREVIEW || self.peek) && self.pane.busy()) {
            window.request_animation_frame();
        }
        let typed = !self.query.trim().is_empty();
        // With Refine closed, what's on shows as a chip that clears it.
        let on = self.refinements();
        let clear = (!on.is_empty() && !self.refine_open).then(|| {
            let label = if on.len() == 1 { on[0].to_owned() } else { format!("{} +{}", on[0], on.len() - 1) };
            chrome::clear_chip(
                &look,
                label,
                cx.listener(|this, _, window, cx| {
                    this.clear_refinements(cx);
                    this.focus_input(window, cx);
                }),
            )
        });
        let refine = chrome::refine_button(
            &look,
            self.refine_open,
            cx.listener(|this, _, window, cx| {
                this.toggle_refine(cx);
                this.focus_input(window, cx);
            }),
        );
        let toggle = chrome::tabs_toggle(&look, false, |_, window, cx| window.dispatch_action(Box::new(super::palette::SearchTabs), cx));
        let trailing = div().flex().flex_none().items_center().gap(px(4.)).children(clear).child(refine).child(toggle);
        // The preview (off: `PREVIEW`), beside the list when on.
        let preview = PREVIEW.then(|| self.preview_pane(&look, chrome::PANEL_WIDTH * 0.55 - 36., cx));
        let refine_width = self.refine_width();
        let refine_section = (refine_width > 0.5).then(|| {
            div()
                .flex_none()
                .w(px(refine_width))
                .h_full()
                .overflow_hidden()
                .border_l_1()
                .border_color(look.line)
                .opacity(self.refine.value().clamp(0., 1.))
                .child(self.render_refine(&look, cx))
        });
        let count = if !typed {
            String::new()
        } else {
            match self.current() {
                Some(r) => {
                    // Notes by meaning join the response later (`run_meaning`).
                    let meaning = match (&self.meaning, self.kind) {
                        (Some((query, hits)), Kind::All | Kind::Meaning) if *query == r.request.query => hits.len(),
                        _ => 0,
                    };
                    format!("{} results · {:.0} ms", ui_count(r.found.count(self.kind) + meaning), r.elapsed_ms.max(1.))
                }
                None => "searching…".to_owned(),
            }
        };
        let open = match self.selected_item() {
            Some(Item::Block(_) | Item::Meaning(_)) => "jump",
            Some(Item::Web(_)) => "open in a tab",
            Some(Item::Applet(_)) => "launch",
            Some(Item::Chat(_)) => "open chat",
            Some(Item::ShowAll(..)) => "show all",
            None if self.can_create() => "create page",
            _ => "open",
        };
        let footer = chrome::footer(&look, &[("↩", open), ("⇧↩", "beside"), ("⌘↩", "background"), ("⇥", "kinds"), ("⌥", "preview")])
            .child(div().flex_1())
            .child(div().font_family(ui::MONO).text_size(px(10.5)).child(count));
        div()
            .id("lens-search")
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .text_color(look.fg)
            .font_family(ui::FONT)
            .text_style(ui::Type::Body)
            .child(chrome::header(&look, None, &self.field, trailing))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(div().relative().flex_1().min_w_0().h_full().child(self.render_list(&look, cx)))
                    .children(preview)
                    .children(refine_section),
            )
            .child(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::{folders, task};

    #[test]
    fn tasks_are_read_from_block_text() {
        assert_eq!(task("[ ] Read the blocker list"), Some(("Read the blocker list".into(), false)));
        assert_eq!(task("- [x] Finish the draft"), Some(("Finish the draft".into(), true)));
        assert_eq!(task("Plain paragraph"), None);
    }

    #[test]
    fn long_notes_are_cut_on_character_boundaries() {
        // Multi-byte quotes everywhere, so a byte limit lands inside one.
        let body = "“quoted” line\n".repeat(400);
        for limit in [1000, 1001, 1002, 1003] {
            for near in [None, Some(0), Some(2000), Some(body.len() - 1)] {
                let (from, to) = super::stretch(&body, near, limit);
                assert!(
                    from < to && to <= body.len() && body.is_char_boundary(from) && body.is_char_boundary(to),
                    "{limit} {near:?}: {from}..{to}"
                );
            }
        }
        assert_eq!(super::stretch("short", Some(3), 100), (0, 5));
    }

    #[test]
    fn crumbs_are_the_folders() {
        assert_eq!(folders("Music/Piano/Voicings.md"), ["Music", "Piano"]);
        assert!(folders("Top.md").is_empty());
    }
}
