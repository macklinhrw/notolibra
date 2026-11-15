//! The EPUB reader pane (`src/epub/EpubPane.tsx`) on the native layout
//! engine (`epub_engine`, Blitz): a book in a document tab, opened from
//! Files and links, with the Electron reader's paginated reflow, chapter
//! margins, tap zones, keys, floating chrome, contents/bookmarks/notes
//! drawer, reader settings, highlights with their menus, bookmarks, book
//! notes in the books folder, word-beginning emphasis, resize behaviour and
//! reading positions (EPUB CFIs, shared with the Electron app through the
//! book notes; see `store`).
//!
//! The book lives on its own thread (`epub_engine::Worker`), which lays
//! out, paginates and rasters spreads and renders the neighbours of the one
//! shown, so a page turn swaps in a finished picture. This view only places
//! pictures and paints highlights and the selection beneath them.
//!
//! - `view`: drawing and input; `panels`: settings, highlight menus and the
//!   drawer; `notes`: book notes; `store`: positions and preferences;
//!   `colors`: page colours; `read_aloud`: reading aloud; `books`: the
//!   Books library pane.

pub mod books;
pub mod books_keys;
pub mod clipboard_seam;
mod colors;
mod keys;
mod notes;
mod panel_keys;
mod panels;
pub mod read_aloud;
pub mod store;
pub mod view;
mod vim;

pub use books::{BooksPane, BooksPaneEvent};

use colors::ReaderColors;
use epub::annotations::{ReaderBookmark, ReaderHighlight};
use epub::highlights::HighlightColor;
use epub::preferences::ReaderPreferences;
use epub_engine::geometry::{Geometry, paginator_css};
use epub_engine::worker::{Opened, Selection};
use epub_engine::{Command, Event, Layout, Spread, Target, Worker};
use futures::StreamExt as _;
use gpui_kit::*;
use notes::{BookNotes, Which};
use serde_json::{Map, Value};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The Electron reader's settle time after the last size change
/// (`resize.ts`).
const SETTLE: Duration = Duration::from_millis(120);
/// `revealBand`: where the pointer reveals the chrome.
const REVEAL_VERTICAL: f32 = 76.;
const REVEAL_HORIZONTAL: f32 = 64.;

pub enum EpubPaneEvent {
    /// Pane state to save with the layout (`epubPosition`, `epubContents`,
    /// `epubSidebar`).
    Patch(Map<String, Value>),
    /// Open a note (at a byte offset), as `showInNote` does.
    OpenNote { path: String, offset: Option<usize> },
    /// An external link from the book (http, https, mailto).
    OpenUrl(String),
    /// The book's title is known.
    Title,
}

impl EventEmitter<EpubPaneEvent> for EpubPane {}

#[derive(Clone, Debug, PartialEq)]
enum Status {
    Loading,
    Ready,
    Failed(String),
}

/// A spread with its pictures as gpui images.
#[derive(Clone)]
pub struct Shown {
    pub spread: Spread,
    pub images: Vec<Option<Arc<RenderImage>>>,
    /// Each column's glyph runs (shared: frames clone `Shown`).
    pub text: Arc<Vec<Vec<epub_engine::text::TextRun>>>,
    pub geometry: Geometry,
    /// Its pictures and glyphs are in the window's atlas already (painted
    /// once, masked, while it waited as a neighbour), so showing it costs
    /// no uploads or glyph rasterization.
    pub warmed: std::rc::Rc<std::cell::Cell<bool>>,
}

/// Prepared spreads the reader keeps besides the one shown: those ahead and
/// behind, and the next chapter's start (`worker::State::wanted`).
const KEEP: usize = 6;

/// The reading position saved for a book (`readPosition`), for the chat's
/// reader tools when it isn't open.
pub fn saved_position(root: &std::path::Path, path: &str) -> Option<epub::position::SavedPosition> {
    store::position(root, path)
}

/// The open highlight editor.
#[derive(Clone, Debug, PartialEq)]
pub struct Editing {
    pub cfi: String,
    pub anchor: Bounds<Pixels>,
    pub focus: bool,
}

/// A press in the reading area, for taps and selection.
#[derive(Clone, Copy, Debug)]
struct Press {
    position: Point<Pixels>,
    at: Instant,
    moved: bool,
    selected: bool,
    column: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarTab {
    Contents,
    Bookmarks,
    Notes,
}

pub struct EpubPane {
    /// Find, zoom keys, history and Go to page (`vim`).
    vim: vim::EpubVim,
    /// The drawer's and settings' cursors and the hints (`panel_keys`).
    panel: panel_keys::PanelKeys,
    vault: PathBuf,
    /// The book, vault-relative.
    pub path: String,
    focus: FocusHandle,
    state: Map<String, Value>,
    worker: Option<Worker>,
    events: futures::channel::mpsc::UnboundedSender<Event>,
    status: Status,
    opened: Option<Opened>,
    shown: Option<Shown>,
    neighbors: Vec<Shown>,
    /// Pictures no longer shown, to take out of gpui's sprite atlas (which
    /// never evicts on its own) at the next paint.
    retired: Vec<Arc<RenderImage>>,
    /// A text face gpui couldn't match: ask for pictures only.
    face_failed: std::rc::Rc<std::cell::Cell<bool>>,
    pictures_only: bool,
    pub generation: u64,
    /// Each layout generation's geometry (spreads carry their generation).
    geometries: HashMap<u64, Geometry>,
    /// The settled layout, and the size and scale it was made for.
    geometry: Option<Geometry>,
    settled: Option<(Size<Pixels>, f32)>,
    measured: Option<(Size<Pixels>, f32)>,
    settle_task: Option<Task<()>>,
    prefs: ReaderPreferences,
    colors: ReaderColors,
    // Chrome.
    hover: bool,
    pub pinned: bool,
    pub settings_open: bool,
    pub more_open: bool,
    hide_task: Option<Task<()>>,
    chrome_since: Instant,
    chrome_shown: bool,
    // Highlights and bookmarks.
    selection: Option<Selection>,
    editing: Option<Editing>,
    /// The highlight last made or opened on this spread: a new layout (the
    /// pane resized, say, as its note opened beside it) keeps it in view
    /// rather than the spread's start. Any move of the reader's own clears it.
    keep_in_view: Option<String>,
    pub comment: Option<Entity<gpui_kit::component::input::TextareaState>>,
    comment_task: Option<Task<()>>,
    last_color: HighlightColor,
    notes: BookNotes,
    pending_highlights: HashMap<String, Option<HighlightColor>>,
    pending_bookmarks: HashMap<String, Option<ReaderBookmark>>,
    created: (Option<String>, Option<String>),
    edits: std::collections::VecDeque<notes::Edit>,
    editing_notes: bool,
    /// The book note's text, for comments.
    book_note_text: Option<(String, String)>,
    drawn: Vec<String>,
    notice: Option<(SharedString, Task<()>)>,
    /// Reading aloud, and the last request for sentences.
    reading: Option<read_aloud::Reading>,
    speech_requests: u64,
    /// What the engine said this book shows differently (for checks).
    pub warnings: Vec<String>,
    // Input.
    press: Option<Press>,
    tap_task: Option<Task<()>>,
    /// Turns sent to the worker (their neighbour wasn't ready) and the last
    /// one it has answered: while any is outstanding, later turns go to
    /// the worker too, in order, so N turns always end N spreads away.
    turns_sent: u64,
    turns_answered: u64,
    /// The spread the last frame showed (warming waits a frame after a turn).
    last_rendered: Option<epub_engine::book::Place>,
    /// An edge arrow pressed (forward or back), turning on its release.
    edge_press: Option<bool>,
    highlight_clicked: Option<Instant>,
    scrub: Option<f32>,
    scrub_sent: Option<Instant>,
    save_task: Option<Task<()>>,
    /// Bounds of the book area and the reading row, from the last paint.
    pub book_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    pub reading_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    pub scrub_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    // Measurements for the checks.
    pub opened_at: Instant,
    pub first_page_ms: Option<f64>,
    pub last_render_ms: f64,
    pub layouts: usize,
    _tasks: Vec<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EpubPane {
    /// A reader for `path` (vault-relative), with its saved pane state.
    pub fn new(vault: PathBuf, path: String, state: Map<String, Value>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let prefs = store::preferences(&vault, cx);
        let colors = ReaderColors::new(prefs.theme, crate::appearance::colors(cx).palette());
        let (sender, mut receiver) = futures::channel::mpsc::unbounded::<Event>();
        let events = cx.spawn(async move |this, cx| {
            while let Some(event) = receiver.next().await {
                // Pictures become gpui images off the UI thread.
                let event = match event {
                    Event::Current(spread) => Incoming::Current(convert(*spread, cx).await),
                    Event::Neighbor(spread) => Incoming::Neighbor(convert(*spread, cx).await),
                    other => Incoming::Other(other),
                };
                if this.update(cx, |this, cx| this.handle(event, cx)).is_err() {
                    break;
                }
            }
        });
        let preferences = cx.observe_global::<store::Preferences>(|this: &mut Self, cx| {
            let global = cx.global::<store::Preferences>();
            if global.root == this.vault && global.value != this.prefs {
                this.prefs = global.value;
                this.restyle(cx);
            }
        });
        let appearance = cx.observe_global::<crate::appearance::Appearance>(|this: &mut Self, cx| {
            let colors = ReaderColors::new(this.prefs.theme, crate::appearance::colors(cx).palette());
            if colors != this.colors {
                this.colors = colors;
                this.restyle(cx);
            }
        });
        // Closing the tab takes its pictures out of the window's atlas.
        let handle = window.window_handle();
        let release = cx.on_release(move |this: &mut Self, cx| {
            if this.reading.is_some() {
                tts::Speaker::shared().stop();
            }
            let mut images: Vec<Arc<RenderImage>> = this.retired.drain(..).collect();
            for shown in this.shown.take().into_iter().chain(this.neighbors.drain(..)) {
                images.extend(shown.images.into_iter().flatten());
            }
            let _ = handle.update(cx, |_, window, _| {
                for image in images {
                    let _ = window.drop_image(image);
                }
            });
        });
        let mut pane = EpubPane {
            vim: vim::EpubVim::default(),
            panel: panel_keys::PanelKeys::default(),
            vault,
            path,
            focus: cx.focus_handle(),
            state,
            worker: None,
            events: sender,
            status: Status::Loading,
            opened: None,
            shown: None,
            neighbors: Vec::new(),
            retired: Vec::new(),
            face_failed: Default::default(),
            pictures_only: false,
            generation: 1,
            geometries: HashMap::new(),
            geometry: None,
            settled: None,
            measured: None,
            settle_task: None,
            prefs,
            colors,
            hover: false,
            pinned: false,
            settings_open: false,
            more_open: false,
            hide_task: None,
            chrome_since: Instant::now(),
            chrome_shown: true,
            selection: None,
            editing: None,
            keep_in_view: None,
            comment: None,
            comment_task: None,
            last_color: HighlightColor::default(),
            notes: BookNotes::default(),
            pending_highlights: HashMap::new(),
            pending_bookmarks: HashMap::new(),
            created: (None, None),
            edits: Default::default(),
            editing_notes: false,
            book_note_text: None,
            drawn: Vec::new(),
            notice: None,
            reading: None,
            speech_requests: 0,
            warnings: Vec::new(),
            press: None,
            tap_task: None,
            turns_sent: 0,
            turns_answered: 0,
            last_rendered: None,
            edge_press: None,
            highlight_clicked: None,
            scrub: None,
            scrub_sent: None,
            save_task: None,
            book_bounds: Default::default(),
            reading_bounds: Default::default(),
            scrub_bounds: Default::default(),
            opened_at: Instant::now(),
            first_page_ms: None,
            last_render_ms: 0.,
            layouts: 0,
            _tasks: vec![events],
            _subscriptions: vec![preferences, appearance, release],
        };
        pane.rescan(cx);
        pane.watch_notes(cx);
        pane.register_vim(cx);
        pane
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// The selection bar's Add to chat: ⌘L from the reader (the workspace
    /// puts the selection in the current chat).
    pub fn add_selection_to_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        window.dispatch_action(Box::new(crate::host::AddToChat), cx);
    }

    /// The tab title: the book's, else its filename.
    pub fn title(&self) -> SharedString {
        match &self.opened {
            Some(opened) if !opened.title.trim().is_empty() => opened.title.clone().into(),
            _ => self.path.rsplit('/').next().unwrap_or(&self.path).trim_end_matches(".epub").to_owned().into(),
        }
    }

    /// The book's author, once opened (the chat's reader tools).
    pub fn author(&self) -> Option<&str> {
        self.opened.as_ref().map(|opened| opened.author.trim()).filter(|author| !author.is_empty())
    }

    pub fn is_ready(&self) -> bool {
        self.status == Status::Ready && self.shown.is_some()
    }

    pub fn error(&self) -> Option<&str> {
        match &self.status {
            Status::Failed(message) => Some(message),
            _ => None,
        }
    }

    pub fn current(&self) -> Option<&Spread> {
        self.shown.as_ref().map(|shown| &shown.spread)
    }

    pub fn shown(&self) -> Option<&Shown> {
        self.shown.as_ref()
    }

    pub fn selection(&self) -> Option<&Selection> {
        self.selection.as_ref()
    }

    fn fixed(&self) -> bool {
        self.opened.as_ref().is_some_and(|opened| opened.fixed)
    }

    /// The page's reading area changed size (from the canvas, each paint).
    pub fn measured(&mut self, size: Size<Pixels>, scale: f32, cx: &mut Context<Self>) {
        // A hidden (zero-size) pane keeps its layout.
        if size.width <= px(1.) || size.height <= px(1.) || self.measured == Some((size, scale)) {
            return;
        }
        self.measured = Some((size, scale));
        if self.worker.is_none() {
            self.start(cx);
            return;
        }
        // `stabilizeReaderSize`: one layout once resizing stops.
        self.settle_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = this.update(cx, |this, cx| this.settle(cx));
        }));
    }

    fn layout_for(&self, size: Size<Pixels>, scale: f32) -> (Layout, Geometry) {
        let width = f32::from(size.width);
        let columns = epub::preferences::spread_columns(width, &self.prefs);
        let geometry = Geometry::new(width, f32::from(size.height), self.prefs.width.pixels(), columns);
        let styles = epub::preferences::book_styles(&self.colors.css(), &self.prefs);
        let (before, after) = paginator_css(&geometry);
        let layout = Layout {
            column_width: geometry.column_width,
            column_height: geometry.container_height,
            scale,
            before_css: before,
            after_css: format!("{styles}\n{after}"),
            bionic: self.prefs.bionic.then_some(self.prefs.bionic_strength),
            dark: self.colors.dark,
            container: (geometry.width, geometry.height),
        };
        (layout, geometry)
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let Some((size, scale)) = self.measured else { return };
        let (layout, geometry) = self.layout_for(size, scale);
        self.geometry = Some(geometry);
        self.generation = 1;
        self.geometries = HashMap::from([(1, geometry)]);
        self.settled = Some((size, scale));
        self.status = Status::Loading;
        self.opened_at = Instant::now();
        let path = self.vault.join(&self.path);
        let sender = self.events.clone();
        let worker = Worker::spawn(
            move || epub_engine::open(&path),
            move |event| {
                let _ = sender.unbounded_send(event);
            },
        );
        let saved = self.state.get("epubPosition").and_then(Value::as_str).map(str::to_owned);
        let position = saved.or_else(|| store::position(&self.vault, &self.path).map(|p| p.cfi));
        worker.send(Command::Open { position, layout, columns: geometry.columns });
        self.worker = Some(worker);
        self.layouts += 1;
        cx.notify();
    }

    /// Commits the measured size as the layout.
    fn settle(&mut self, cx: &mut Context<Self>) {
        let Some((size, scale)) = self.measured else { return };
        if self.settled == Some((size, scale)) {
            return;
        }
        self.settled = Some((size, scale));
        self.relayout(cx);
    }

    /// Sends the current size, preferences and colours as a new layout.
    fn relayout(&mut self, cx: &mut Context<Self>) {
        let Some((size, scale)) = self.settled else { return };
        if self.worker.is_none() {
            return;
        }
        let (layout, geometry) = self.layout_for(size, scale);
        self.geometry = Some(geometry);
        self.generation += 1;
        self.geometries.insert(self.generation, geometry);
        self.geometries.retain(|&generation, _| generation + 4 > self.generation);
        self.layouts += 1;
        let old: Vec<Shown> = self.neighbors.drain(..).collect();
        old.into_iter().for_each(|shown| self.retire(shown));
        let Some(worker) = &self.worker else { return };
        worker.send(Command::SetLayout { layout, columns: geometry.columns, keep: self.keep_in_view.clone() });
        cx.notify();
    }

    /// Preferences or colours changed: the book's styles follow.
    fn restyle(&mut self, cx: &mut Context<Self>) {
        self.colors = ReaderColors::new(self.prefs.theme, crate::appearance::colors(cx).palette());
        self.relayout(cx);
    }

    /// Opens again after an error (Try again).
    pub fn retry(&mut self, cx: &mut Context<Self>) {
        self.worker = None;
        if let Some(shown) = self.shown.take() {
            self.retire(shown);
        }
        let old: Vec<Shown> = self.neighbors.drain(..).collect();
        old.into_iter().for_each(|shown| self.retire(shown));
        self.status = Status::Loading;
        self.start(cx);
    }

    fn handle(&mut self, event: Incoming, cx: &mut Context<Self>) {
        match event {
            Incoming::Current(mut shown) => {
                if shown.spread.generation < self.generation_floor() {
                    return;
                }
                let Some(geometry) = self.geometries.get(&shown.spread.generation).copied() else { return };
                shown.geometry = geometry;
                if self.first_page_ms.is_none() {
                    self.first_page_ms = Some(self.opened_at.elapsed().as_secs_f64() * 1e3);
                }
                self.last_render_ms = shown.spread.render_ms;
                self.turns_answered = self.turns_answered.max(shown.spread.turn);
                let changed = self.shown.as_ref().map(|s| s.spread.place) != Some(shown.spread.place);
                let before = self
                    .shown
                    .as_ref()
                    .map(|s| (s.spread.place, s.spread.next, s.spread.previous, s.spread.generation, s.spread.info.cfi.clone()));
                self.vim_moved(before, (shown.spread.place, shown.spread.generation));
                if let Some(old) = self.shown.take() {
                    old.warmed.set(true);
                    self.keep_neighbor(old);
                }
                self.status = Status::Ready;
                self.shown = Some(shown);
                if changed {
                    self.selection = None;
                    self.editing = None;
                }
                self.after_move(cx);
            }
            Incoming::Neighbor(mut shown) => {
                if shown.spread.generation >= self.generation_floor()
                    && let Some(geometry) = self.geometries.get(&shown.spread.generation).copied()
                {
                    shown.geometry = geometry;
                    self.keep_neighbor(shown);
                }
            }
            Incoming::Other(Event::Opened(opened)) => {
                self.opened = Some(opened);
                cx.emit(EpubPaneEvent::Title);
                // A link's destination waits for the book (`location`).
                self.go_to_location(cx);
            }
            Incoming::Other(Event::Failed(message)) => {
                self.status = Status::Failed(message);
                self.worker = None;
            }
            Incoming::Other(Event::Selection(selection)) => {
                if selection.is_some() {
                    self.editing = None;
                }
                self.selection = selection;
            }
            Incoming::Other(Event::Highlights { place, generation, highlights }) => {
                for shown in self.shown.iter_mut().chain(self.neighbors.iter_mut()) {
                    if shown.spread.place == place && shown.spread.generation == generation {
                        shown.spread.highlights = highlights.clone();
                    }
                }
            }
            Incoming::Other(Event::Warning(message)) => {
                self.warnings.push(message.clone());
                self.notify_notice_for(message, Duration::from_secs(8), cx);
            }
            Incoming::Other(Event::External(href)) => {
                let lower = href.to_ascii_lowercase();
                if lower.starts_with("http:") || lower.starts_with("https:") || lower.starts_with("mailto:") {
                    cx.emit(EpubPaneEvent::OpenUrl(href));
                }
            }
            Incoming::Other(Event::Speech { request, section, sentences, next }) => {
                self.speech_arrived(request, section, sentences, next, cx)
            }
            Incoming::Other(Event::Found { request, section, hits, done }) => self.found(request, section, hits, done, cx),
            Incoming::Other(Event::Current(_) | Event::Neighbor(_)) => {}
        }
        cx.notify();
    }

    /// Spreads from layouts older than the newest requested are stale; the
    /// worker numbers its layouts from 1 as this view does.
    fn generation_floor(&self) -> u64 {
        self.generation
    }

    fn keep_neighbor(&mut self, shown: Shown) {
        if let Some(index) = self.neighbors.iter().position(|n| n.spread.place == shown.spread.place) {
            let old = self.neighbors.remove(index);
            self.retire(old);
        }
        self.neighbors.push(shown);
        // The least recently received or shown go first (never the current
        // spread's own neighbours); the worker hears which, so it renders
        // them again if it wants them. It wants fewer than this holds, so
        // what it just sent is never what goes.
        let protected = self.shown.as_ref().map(|s| [s.spread.previous, s.spread.next]).unwrap_or_default();
        let mut dropped = Vec::new();
        while self.neighbors.len() > KEEP {
            let Some(index) = self.neighbors.iter().position(|n| !protected.contains(&Some(n.spread.place))) else { break };
            let old = self.neighbors.remove(index);
            dropped.push(old.spread.place);
            self.retire(old);
        }
        if !dropped.is_empty()
            && let Some(worker) = &self.worker
        {
            worker.send(Command::Dropped(dropped));
        }
    }

    fn retire(&mut self, shown: Shown) {
        self.retired.extend(shown.images.into_iter().flatten());
    }

    /// Takes retired pictures out of the atlas (from `render`).
    pub fn drop_retired(&mut self, window: &mut Window) {
        for image in self.retired.drain(..) {
            let _ = window.drop_image(image);
        }
    }

    /// After the spread changed: position saving (250 ms later, as
    /// `persist`), and highlights for the new spread.
    fn after_move(&mut self, cx: &mut Context<Self>) {
        let Some(spread) = self.current().cloned() else { return };
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let _ = this.update(cx, |this, cx| this.persist(cx));
        }));
        let _ = spread;
        self.sync_highlights();
    }

    fn persist(&mut self, cx: &mut Context<Self>) {
        let Some(spread) = self.current() else { return };
        let info = spread.info.clone();
        if info.cfi.is_empty() {
            return;
        }
        store::save_position(&self.vault, &self.path, &info.cfi, info.fraction, &info.chapter);
        if self.state.get("epubPosition").and_then(Value::as_str) != Some(info.cfi.as_str()) {
            self.state.insert("epubPosition".into(), Value::String(info.cfi.clone()));
            let mut patch = Map::new();
            patch.insert("epubPosition".into(), Value::String(info.cfi));
            cx.emit(EpubPaneEvent::Patch(patch));
        }
    }

    /// Follows the pane's `location` (a link into the book), once.
    fn go_to_location(&mut self, _cx: &mut Context<Self>) {
        let Some(location) = self.state.get("location").and_then(Value::as_object) else { return };
        let Some(fragment) = location.get("fragment").and_then(Value::as_str).filter(|f| !f.is_empty()) else { return };
        let destination = epub::highlights::reader_destination(fragment);
        self.keep_in_view = None;
        if let Some(worker) = &self.worker {
            worker.send(Command::GoTo(Target::parse(&destination)));
        }
    }

    /// A link into this book was followed again (`location.serial`).
    pub fn set_location(&mut self, fragment: &str, cx: &mut Context<Self>) {
        let mut location = Map::new();
        location.insert("fragment".into(), Value::String(fragment.to_owned()));
        self.state.insert("location".into(), Value::Object(location));
        if self.opened.is_some() {
            self.go_to_location(cx);
        }
    }

    // Navigation.

    /// The next or previous page: the neighbour when it's ready, at once.
    pub fn turn(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(shown) = &self.shown else { return };
        self.keep_in_view = None;
        if self.turns_sent > self.turns_answered {
            // The worker is turning already; this one goes after it.
            if let Some(worker) = &self.worker {
                self.turns_sent += 1;
                worker.send(Command::Turn(forward, self.turns_sent));
            }
            return;
        }
        let target = if forward { shown.spread.next } else { shown.spread.previous };
        let Some(target) = target else { return };
        if let Some(index) = self.neighbors.iter().position(|n| n.spread.place == target && n.spread.generation >= self.generation) {
            let next = self.neighbors.remove(index);
            let old = self.shown.replace(next);
            if let Some(old) = old {
                // It was on screen: its pictures and glyphs are in the atlas.
                old.warmed.set(true);
                self.keep_neighbor(old);
            }
            self.selection = None;
            self.editing = None;
            if let Some(worker) = &self.worker {
                worker.send(Command::Shown(target));
            }
            self.after_move(cx);
            cx.notify();
        } else if let Some(worker) = &self.worker {
            log::debug!(
                "epub: turn to {target:?} waits; holding {:?}",
                self.neighbors.iter().map(|n| (n.spread.place, n.spread.generation)).collect::<Vec<_>>()
            );
            self.turns_sent += 1;
            worker.send(Command::Turn(forward, self.turns_sent));
        }
    }

    pub fn chapter(&mut self, forward: bool, _cx: &mut Context<Self>) {
        self.keep_in_view = None;
        if let Some(worker) = &self.worker {
            worker.send(Command::Chapter(forward));
        }
    }

    pub fn go_to(&mut self, target: Target, _cx: &mut Context<Self>) {
        self.keep_in_view = None;
        if let Some(worker) = &self.worker {
            worker.send(Command::GoTo(target));
        }
    }

    // Chrome.

    pub fn chrome_visible(&self) -> bool {
        self.hover || self.pinned || self.settings_open || self.sidebar().is_some() || self.status != Status::Ready
    }

    pub fn sidebar(&self) -> Option<SidebarTab> {
        if self.state.get("epubContents") != Some(&Value::Bool(true)) {
            return None;
        }
        Some(match self.state.get("epubSidebar").and_then(Value::as_str) {
            Some("bookmarks") => SidebarTab::Bookmarks,
            Some("notes") => SidebarTab::Notes,
            _ => SidebarTab::Contents,
        })
    }

    pub fn set_sidebar(&mut self, tab: Option<SidebarTab>, cx: &mut Context<Self>) {
        let mut patch = Map::new();
        patch.insert("epubContents".into(), Value::Bool(tab.is_some()));
        if let Some(tab) = tab {
            let name = match tab {
                SidebarTab::Contents => "contents",
                SidebarTab::Bookmarks => "bookmarks",
                SidebarTab::Notes => "notes",
            };
            patch.insert("epubSidebar".into(), Value::String(name.into()));
            if tab == SidebarTab::Notes {
                self.load_book_note();
            }
        }
        if tab != self.sidebar() {
            self.panel.drawer = None;
        }
        for (key, value) in &patch {
            self.state.insert(key.clone(), value.clone());
        }
        cx.emit(EpubPaneEvent::Patch(patch));
        cx.notify();
    }

    /// Pointer movement over the pane (`point`): near an edge reveals the
    /// chrome; elsewhere it hides 900 ms later.
    pub fn pointer_moved(&mut self, position: Point<Pixels>, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        let (x, y) = (f32::from(position.x - bounds.left()), f32::from(position.y - bounds.top()));
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        if !bounds.contains(&position) {
            self.pointer_left(cx);
            return;
        }
        let near = y < REVEAL_VERTICAL || h - y < REVEAL_VERTICAL || x < REVEAL_HORIZONTAL || w - x < REVEAL_HORIZONTAL;
        if near {
            self.hide_task = None;
            if !self.hover {
                self.hover = true;
                cx.notify();
            }
        } else if self.hover && self.hide_task.is_none() {
            self.hide_later(Duration::from_millis(900), cx);
        }
    }

    /// The pointer left the pane: the chrome hides 400 ms later.
    pub fn pointer_left(&mut self, cx: &mut Context<Self>) {
        if self.hover && self.hide_task.is_none() {
            self.hide_later(Duration::from_millis(400), cx);
        }
    }

    pub fn hide_later(&mut self, after: Duration, cx: &mut Context<Self>) {
        self.hide_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            let _ = this.update(cx, |this, cx| {
                this.hover = false;
                this.hide_task = None;
                cx.notify();
            });
        }));
    }

    /// The chrome's opacity now (240 ms fades), and whether it's still fading.
    pub fn chrome_opacity(&mut self) -> (f32, bool) {
        let visible = self.chrome_visible();
        if visible != self.chrome_shown {
            self.chrome_shown = visible;
            self.chrome_since = Instant::now();
        }
        let reduce = crate::motion::reduce_motion();
        let t = if reduce { 1. } else { (self.chrome_since.elapsed().as_secs_f32() / 0.24).min(1.) };
        // `cubic-bezier(.25, 1, .5, 1)`, close enough: an ease-out.
        let eased = 1. - (1. - t).powi(3);
        let opacity = if visible { eased } else { 1. - eased };
        (opacity, t < 1.)
    }

    pub fn notify_notice(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.notify_notice_for(text, Duration::from_millis(3200), cx);
    }

    pub fn notify_notice_for(&mut self, text: impl Into<SharedString>, duration: Duration, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(duration).await;
            let _ = this.update(cx, |this, cx| {
                this.notice = None;
                cx.notify();
            });
        });
        self.notice = Some((text.into(), task));
        cx.notify();
    }

    // Preferences.

    pub fn change_preferences(&mut self, change: impl FnOnce(&mut ReaderPreferences), cx: &mut Context<Self>) {
        let mut next = self.prefs;
        change(&mut next);
        store::set_preferences(&self.vault, Some(next), cx);
    }

    pub fn reset_preferences(&mut self, cx: &mut Context<Self>) {
        store::set_preferences(&self.vault, None, cx);
    }

    // Highlights, bookmarks and notes.

    /// The highlights drawn: the book note's colour wins where several notes
    /// cite a passage; pending changes show until the note reflects them.
    pub fn drawn_colors(&self) -> HashMap<String, HighlightColor> {
        let mut colors: HashMap<String, (HighlightColor, bool)> = HashMap::new();
        for item in &self.notes.highlights {
            let from_book = Some(&item.note_path) == self.notes.book_note.as_ref();
            match colors.get(&item.cfi) {
                Some((_, true)) => {}
                Some(_) if !from_book => {}
                _ => {
                    colors.insert(item.cfi.clone(), (item.color, from_book));
                }
            }
        }
        for (cfi, color) in &self.pending_highlights {
            match color {
                Some(color) => {
                    colors.insert(cfi.clone(), (*color, true));
                }
                None => {
                    colors.remove(cfi);
                }
            }
        }
        colors.into_iter().map(|(cfi, (color, _))| (cfi, color)).collect()
    }

    fn sync_highlights(&mut self) {
        let mut list: Vec<String> = self.drawn_colors().into_keys().collect();
        list.sort();
        if list != self.drawn {
            self.drawn = list.clone();
            if let Some(worker) = &self.worker {
                worker.send(Command::Highlights(list));
            }
        }
    }

    /// This reader's bookmarks: the bookmarks note's, with pending changes,
    /// in book order.
    pub fn bookmarks(&self) -> Vec<ReaderBookmark> {
        let note = self.notes.bookmark_note.clone().or_else(|| self.created.1.clone());
        let mut list: Vec<ReaderBookmark> = self
            .notes
            .bookmarks
            .iter()
            .filter(|item| Some(&item.note_path) == note.as_ref() && !matches!(self.pending_bookmarks.get(&item.cfi), Some(None)))
            .cloned()
            .collect();
        for (cfi, item) in &self.pending_bookmarks {
            if let Some(item) = item
                && !list.iter().any(|known| &known.cfi == cfi)
            {
                list.push(item.clone());
            }
        }
        list.sort_by(|a, b| in_order(&a.cfi, &b.cfi));
        list
    }

    /// The bookmarks on the visible page.
    pub fn marked(&self) -> Vec<ReaderBookmark> {
        let Some(spread) = self.current() else { return Vec::new() };
        let (start, end) = (&spread.info.start, &spread.info.end);
        if start.is_empty() {
            return Vec::new();
        }
        self.bookmarks()
            .into_iter()
            .filter(|item| in_order(start, &item.cfi) != Ordering::Greater && in_order(&item.cfi, end) != Ordering::Greater)
            .collect()
    }

    /// The Notes tab: highlights in book order, the book note's copy first.
    pub fn listed_highlights(&self) -> Vec<ReaderHighlight> {
        let book = self.notes.book_note.clone().or_else(|| self.created.0.clone());
        let mut by_cfi: HashMap<String, ReaderHighlight> = HashMap::new();
        for item in &self.notes.highlights {
            if matches!(self.pending_highlights.get(&item.cfi), Some(None)) {
                continue;
            }
            if !by_cfi.contains_key(&item.cfi) || Some(&item.note_path) == book.as_ref() {
                by_cfi.insert(item.cfi.clone(), item.clone());
            }
        }
        let mut list: Vec<ReaderHighlight> = by_cfi.into_values().collect();
        list.sort_by(|a, b| in_order(&a.cfi, &b.cfi));
        list
    }

    /// Comments from the book note, by CFI.
    pub fn comments(&self) -> HashMap<String, String> {
        let Some((_, text)) = &self.book_note_text else { return HashMap::new() };
        epub::book_note::note_entries(text, &self.path)
            .into_iter()
            .filter(|entry| !entry.comment.is_empty())
            .map(|entry| (entry.cfi, entry.comment))
            .collect()
    }

    fn load_book_note(&mut self) {
        let Some(path) = self.notes.book_note.clone().or_else(|| self.created.0.clone()) else { return };
        if let Ok(text) = std::fs::read_to_string(self.vault.join(&path)) {
            self.book_note_text = Some((path, text.replace("\r\n", "\n")));
        }
    }

    fn rescan(&mut self, cx: &mut Context<Self>) {
        let (root, book) = (self.vault.clone(), self.path.clone());
        let task = cx.background_executor().spawn(async move { notes::scan(&root, &book) });
        cx.spawn(async move |this, cx| {
            let notes = task.await;
            let _ = this.update(cx, |this, cx| this.take_notes(notes, cx));
        })
        .detach();
    }

    fn take_notes(&mut self, notes: BookNotes, cx: &mut Context<Self>) {
        if notes == self.notes {
            return;
        }
        self.notes = notes;
        // Pending changes the notes now reflect are done.
        let book = self.notes.book_note.clone();
        let highlights = self.notes.highlights.clone();
        self.pending_highlights.retain(|cfi, color| {
            let recorded = highlights.iter().find(|item| &item.cfi == cfi && Some(&item.note_path) == book.as_ref());
            match color {
                Some(color) => recorded.is_none_or(|item| item.color != *color),
                None => recorded.is_some(),
            }
        });
        let marks = self.notes.bookmark_note.clone().or_else(|| self.created.1.clone());
        let bookmarks = self.notes.bookmarks.clone();
        self.pending_bookmarks.retain(|cfi, item| {
            bookmarks.iter().any(|entry| &entry.cfi == cfi && Some(&entry.note_path) == marks.as_ref()) != item.is_some()
        });
        if self.book_note_text.is_some() || self.editing.is_some() || self.sidebar() == Some(SidebarTab::Notes) {
            self.load_book_note();
        }
        self.sync_highlights();
        cx.notify();
    }

    /// Notes change outside the reader too (another app, by hand): the
    /// vault index's change events say when to look again (until October
    /// 18, 2026, every 3 s).
    fn watch_notes(&mut self, cx: &mut Context<Self>) {
        let generation = crate::vaults::generation();
        let service = crate::index::IndexService::of(&self.vault, cx);
        let subscription = cx.subscribe(&service, move |this, _, change: &std::sync::Arc<vault_index::Change>, cx| {
            if crate::vaults::generation() != generation || this.editing_notes {
                return;
            }
            if change.initial || change.resolver || !change.changed.is_empty() || !change.removed.is_empty() {
                this.rescan(cx);
            }
        });
        self._subscriptions.push(subscription);
    }

    /// Queues an edit of the book's highlights or bookmarks note
    /// (`editNote`); `failed` undoes its optimistic change.
    fn edit_note(&mut self, which: Which, change: impl FnOnce(&str) -> String + Send + 'static, cx: &mut Context<Self>) {
        let existing = match which {
            Which::Highlights => self.notes.book_note.clone().or_else(|| self.created.0.clone()),
            Which::Bookmarks => self.notes.bookmark_note.clone().or_else(|| self.created.1.clone()),
        };
        let sibling = match which {
            Which::Highlights => self.notes.bookmark_note.clone().or_else(|| self.created.1.clone()),
            Which::Bookmarks => self.notes.book_note.clone().or_else(|| self.created.0.clone()),
        };
        let (title, author) = self.opened.as_ref().map(|o| (o.title.clone(), o.author.clone())).unwrap_or_default();
        self.edits.push_back(notes::Edit { which, book: self.path.clone(), title, author, existing, sibling, change: Box::new(change) });
        self.run_edits(cx);
    }

    fn run_edits(&mut self, cx: &mut Context<Self>) {
        if self.editing_notes {
            return;
        }
        let Some(mut edit) = self.edits.pop_front() else { return };
        // A note created by an earlier edit in the queue.
        if edit.existing.is_none() {
            edit.existing = match edit.which {
                Which::Highlights => self.created.0.clone(),
                Which::Bookmarks => self.created.1.clone(),
            };
        }
        self.editing_notes = true;
        let which = edit.which;
        let root = self.vault.clone();
        let task = cx.background_executor().spawn(async move { notes::apply(&root, edit) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.editing_notes = false;
                match result {
                    Ok(Some(edited)) => {
                        if edited.created {
                            match which {
                                Which::Highlights => this.created.0 = Some(edited.path.clone()),
                                Which::Bookmarks => this.created.1 = Some(edited.path.clone()),
                            }
                            let name = edited.path.rsplit('/').next().unwrap_or(&edited.path).trim_end_matches(".md").to_owned();
                            this.notify_notice(format!("Saved to {name}"), cx);
                        }
                    }
                    Ok(None) => {}
                    Err(message) => {
                        this.pending_highlights.clear();
                        this.pending_bookmarks.clear();
                        this.notify_notice(message, cx);
                    }
                }
                this.rescan(cx);
                this.run_edits(cx);
            });
        })
        .detach();
    }

    /// Highlights the selection in `color` (`highlightSelection`); with
    /// `comment`, opens its editor with the note field focused.
    pub fn highlight_selection(&mut self, color: HighlightColor, comment: bool, anchor: Option<Bounds<Pixels>>, cx: &mut Context<Self>) {
        let Some(selection) = self.selection.take() else { return };
        self.last_color = color;
        if let Some(worker) = &self.worker {
            worker.send(Command::ClearSelection);
        }
        self.pending_highlights.insert(selection.cfi.clone(), Some(color));
        self.keep_in_view = Some(selection.cfi.clone());
        let (book, cfi, text, chapter) = (self.path.clone(), selection.cfi.clone(), selection.text.clone(), selection.chapter.clone());
        self.edit_note(
            Which::Highlights,
            move |markdown| {
                let highlight = epub::book_note::BookHighlight { cfi, color, text, chapter };
                epub::book_note::add_highlight(markdown, &book, &highlight, &epub::cfi::compare_str, "")
            },
            cx,
        );
        if comment && let Some(anchor) = anchor {
            self.open_editor(selection.cfi, anchor, true, cx);
        }
        self.sync_highlights();
        cx.notify();
    }

    pub fn open_editor(&mut self, cfi: String, anchor: Bounds<Pixels>, focus: bool, cx: &mut Context<Self>) {
        self.selection = None;
        self.load_book_note();
        self.comment = None;
        self.keep_in_view = Some(cfi.clone());
        self.editing = Some(Editing { cfi, anchor, focus });
        cx.notify();
    }

    pub fn close_editor(&mut self, cx: &mut Context<Self>) {
        self.flush_comment(cx);
        self.editing = None;
        self.comment = None;
        cx.notify();
    }

    /// The edited highlight's recorded colour and comment.
    pub fn edited(&self) -> Option<(HighlightColor, Option<String>, Option<ReaderHighlight>)> {
        let editing = self.editing.as_ref()?;
        let book = self.notes.book_note.clone().or_else(|| self.created.0.clone());
        let recorded = self
            .notes
            .highlights
            .iter()
            .find(|item| item.cfi == editing.cfi && Some(&item.note_path) == book.as_ref())
            .or_else(|| self.notes.highlights.iter().find(|item| item.cfi == editing.cfi))
            .cloned();
        let color =
            self.pending_highlights.get(&editing.cfi).copied().flatten().or(recorded.as_ref().map(|r| r.color)).unwrap_or(self.last_color);
        let entry = self.book_note_text.as_ref().and_then(|(_, text)| epub::book_note::find_entry(text, &self.path, &editing.cfi));
        let editable = entry.is_some() || matches!(self.pending_highlights.get(&editing.cfi), Some(Some(_)));
        let comment = editable.then(|| entry.map(|e| e.comment).unwrap_or_default());
        Some((color, comment, recorded))
    }

    pub fn recolor(&mut self, color: HighlightColor, cx: &mut Context<Self>) {
        let Some(editing) = &self.editing else { return };
        let cfi = editing.cfi.clone();
        self.last_color = color;
        self.pending_highlights.insert(cfi.clone(), Some(color));
        let book = self.path.clone();
        self.edit_note(Which::Highlights, move |markdown| epub::book_note::set_highlight_color(markdown, &book, &cfi, color), cx);
        self.sync_highlights();
        cx.notify();
    }

    pub fn remove_highlight(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.take() else { return };
        self.comment = None;
        self.pending_highlights.insert(editing.cfi.clone(), None);
        let book = self.path.clone();
        let cfi = editing.cfi;
        self.edit_note(Which::Highlights, move |markdown| epub::book_note::remove_highlight(markdown, &book, &cfi), cx);
        self.sync_highlights();
        cx.notify();
    }

    /// Saves the comment field (400 ms after typing stops, and on close).
    pub fn flush_comment(&mut self, cx: &mut Context<Self>) {
        self.comment_task = None;
        let (Some(editing), Some(field)) = (&self.editing, &self.comment) else { return };
        let text = field.read(cx).value().to_string();
        let current = self.edited().and_then(|(_, comment, _)| comment).unwrap_or_default();
        if text == current {
            return;
        }
        let (book, cfi) = (self.path.clone(), editing.cfi.clone());
        if let Some((path, note)) = &mut self.book_note_text {
            let _ = path;
            *note = epub::book_note::set_highlight_comment(note, &book, &cfi, &text);
        }
        self.edit_note(Which::Highlights, move |markdown| epub::book_note::set_highlight_comment(markdown, &book, &cfi, &text), cx);
    }

    pub fn comment_changed(&mut self, cx: &mut Context<Self>) {
        self.comment_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(400)).await;
            let _ = this.update(cx, |this, cx| this.flush_comment(cx));
        }));
    }

    /// Bookmarks the visible page, or removes the bookmarks on it.
    pub fn toggle_bookmark(&mut self, cx: &mut Context<Self>) {
        let marked = self.marked();
        if !marked.is_empty() {
            for item in marked {
                self.remove_bookmark(&item, cx);
            }
            return;
        }
        let Some(spread) = self.current() else { return };
        let info = spread.info.clone();
        if info.start.is_empty() {
            return;
        }
        let words: Vec<&str> = info.opening.split_whitespace().collect();
        let text = if words.len() > 12 { format!("{}…", words[..12].join(" ")) } else { words.join(" ") };
        let note = self.notes.bookmark_note.clone().or_else(|| self.created.1.clone()).unwrap_or_default();
        let item = ReaderBookmark { cfi: info.start.clone(), text, chapter: info.chapter.clone(), note_path: note, position: usize::MAX };
        self.pending_bookmarks.insert(item.cfi.clone(), Some(item));
        let (book, cfi, opening, chapter) = (self.path.clone(), info.start, info.opening, info.chapter);
        self.edit_note(
            Which::Bookmarks,
            move |markdown| {
                epub::book_note::add_bookmark(
                    markdown,
                    &book,
                    &epub::book_note::BookBookmark { cfi, text: opening, chapter },
                    &epub::cfi::compare_str,
                )
            },
            cx,
        );
        cx.notify();
    }

    pub fn remove_bookmark(&mut self, item: &ReaderBookmark, cx: &mut Context<Self>) {
        self.pending_bookmarks.insert(item.cfi.clone(), None);
        let (book, cfi) = (self.path.clone(), item.cfi.clone());
        self.edit_note(Which::Bookmarks, move |markdown| epub::book_note::remove_bookmark(markdown, &book, &cfi), cx);
        cx.notify();
    }

    /// The book note, if there is one yet.
    pub fn book_note(&self) -> Option<String> {
        self.notes.book_note.clone().or_else(|| self.created.0.clone())
    }

    pub fn bookmark_note(&self) -> Option<String> {
        self.notes.bookmark_note.clone().or_else(|| self.created.1.clone())
    }

    pub fn show_in_note(&mut self, path: String, offset: Option<usize>, cx: &mut Context<Self>) {
        cx.emit(EpubPaneEvent::OpenNote { path, offset });
    }

    /// Copies the selection as a quote with its link (`quoteWithLink`).
    pub fn copy_quote(&mut self, cx: &mut Context<Self>) {
        let Some(selection) = self.selection.take() else { return };
        if let Some(worker) = &self.worker {
            worker.send(Command::ClearSelection);
        }
        let location = epub::highlights::HighlightLocation { cfi: selection.cfi.clone(), color: self.last_color };
        let text = epub::highlights::quote_with_link(&self.path, &location, &selection.text, &selection.chapter);
        if clipboard_seam::clipboard_allowed() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        } else {
            clipboard_seam::record_clipboard(text);
        }
        self.notify_notice("Quote and link copied", cx);
    }
}

/// CFIs in book order (`compare`, unparseable ones equal).
pub fn in_order(a: &str, b: &str) -> Ordering {
    epub::cfi::compare_str(a, b)
}

/// An engine event with its pictures already turned into gpui images.
enum Incoming {
    Current(Shown),
    Neighbor(Shown),
    Other(Event),
}

async fn convert(spread: Spread, cx: &mut AsyncApp) -> Shown {
    let pages = spread.pages.clone();
    let images = cx
        .background_executor()
        .spawn(async move {
            pages
                .iter()
                .map(|page| {
                    let page = page.as_ref()?;
                    let buffer = image::RgbaImage::from_raw(page.width, page.height, page.bgra.clone())
                        .unwrap_or_else(|| image::RgbaImage::new(1, 1));
                    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
                })
                .collect::<Vec<_>>()
        })
        .await;
    let geometry = Geometry::new(1., 1., 1., 1);
    let text = Arc::new(spread.text.clone());
    Shown { spread: Spread { pages: Vec::new(), text: Vec::new(), ..spread }, images, text, geometry, warmed: Default::default() }
}

#[cfg(not(target_os = "macos"))]
mod check {
    pub fn clipboard_allowed() -> bool {
        true
    }
    pub fn record_clipboard(_: String) {}
}
