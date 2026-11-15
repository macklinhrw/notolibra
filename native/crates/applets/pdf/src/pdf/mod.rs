//! The PDF pane: a vault PDF read as the Electron app's PDF viewer reads it
//! (`src/pdf/PdfPane.tsx`, docs/pdf.md), drawn natively.
//!
//! - **Drawing** (`engine`, `render`): CoreGraphics rasterizes pages on
//!   background threads into 512 px tiles at the zoom × the display's scale,
//!   only near the viewport, with stretched previews and earlier zooms'
//!   tiles standing in until the sharp ones arrive.
//! - **The document model** (`model`): the Electron app's own PDF.js core in
//!   QuickJS, for text items, page labels, the outline and links, so
//!   source links (`#page=N&selection=a,b,c,d`) mean the same in both apps.
//! - **The text layer** (`text`): PDF.js's span geometry, for selection,
//!   copying, search highlights and note-backed highlights.
//! - **Annotations** (`annotations`): references in the vault's notes, as
//!   the Electron app keeps them; "Annotate in note" creates a note.
//! - **The view** (`canvas`, `toolbar`, `sidebar`): the toolbar, the reading
//!   area and the sidebar (thumbnails, outline, linked annotations).
//!
//! Page, zoom, rotation, layout and the toolbar's preferences live in the
//! pane's descriptor state with the Electron app's keys (`page`, `zoom`,
//! `rotation`, `scrollMode`, `spreadMode`, `pdfDarkMode`, `pdfSidebar`, …),
//! so a layout saved by either app restores in the other.

pub mod annotations;
mod assets;
pub mod bytes;
mod canvas;
pub mod engine;
#[cfg(target_os = "macos")]
mod engine_mac;
pub mod fixture;
mod highlighting;
pub mod highlights_note;
mod js;
pub mod layout;
pub mod links;
pub mod model;
mod overlays;
pub mod render;
mod sidebar;
pub mod text;
pub mod textindex;
mod toolbar;
mod trace;
mod vim;

use ::ui::{InputEvent, InputState};
use engine::PageBox;
use futures::StreamExt as _;
use gpui_kit::*;
use layout::{CSS_PER_POINT, PageLayout, Rect, ScrollMode, SpreadMode};
use links::{Annotation, Location, Passage};
use model::{DocumentModel, Link, ModelEvent, OutlineItem, PageText, Request, priority};
use render::{Cache, RenderEvent, RenderService};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use text::{PageGeometry, TextPos};

pub use canvas::PdfCanvas;
pub use sidebar::PdfSidebar;

actions!(
    pdf_pane,
    [
        Find,
        CloseFind,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        ActualSize,
        NextPage,
        PreviousPage,
        Copy,
        SelectAll,
        LineUp,
        LineDown,
        ScreenUp,
        ScreenDown,
        Top,
        Bottom,
        Cancel,
        SaveTrace,
        // Vim mode's (docs/keymaps.md → Readers).
        ScrollLeft,
        ScrollRight,
        ToggleDark,
        ToggleDualPage,
        ToggleSidebar,
        FitWidth,
        FitPage,
        HighlightSelection,
        Rotate
    ]
);

const CONTEXT: &str = "PdfPane";
/// `scrollbar-width: thin`'s width in Chromium on macOS.
const SCROLLBAR: f64 = 11.;

/// What the pane asks of the workspace.
pub enum PdfPaneEvent {
    /// Merge these keys into the pane descriptor's state (`panes.patch`).
    State(Map<String, Value>),
    /// A web link from the PDF (`panes.follow`).
    OpenUrl(String),
    /// A source note at a byte offset, kept (`openMention`).
    OpenNote { path: PathBuf, offset: usize },
    /// Back or forward in the group's history.
    Navigate(i32),
    /// A web PDF's Download: a copy in the downloads folder.
    Download,
    /// A web PDF's Save to vault: a copy in the vault's attachment folder.
    SaveToVault,
    /// A web PDF's marked area, to the chat (`true`) or the clipboard: the
    /// browser pane takes it (`browser_pane::annotate`), as its own marks.
    MarkedArea { chat: bool },
    /// Vim mode: visual mode began or ended (the pane header's badge).
    VimMode,
}

impl EventEmitter<PdfPaneEvent> for PdfPane {}

/// Copies go to the clipboard (`app_clipboard`, which other verification
/// runs replace), or to this log in the PDF's own (`check`), which never
/// touch the clipboard.
pub static COPY_LOG: Mutex<Option<Vec<String>>> = Mutex::new(None);

fn copy_text(text: String, cx: &mut App) {
    if let Some(log) = COPY_LOG.lock().unwrap().as_mut() {
        log::info!("pdf: copied {text:?}");
        log.push(text);
        return;
    }
    crate::app_clipboard::write_text(text, cx);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SidebarMode {
    #[default]
    Thumbnails,
    Outline,
    Annotations,
}

impl SidebarMode {
    fn key(self) -> &'static str {
        match self {
            SidebarMode::Thumbnails => "thumbnails",
            SidebarMode::Outline => "outline",
            SidebarMode::Annotations => "annotations",
        }
    }
}

/// The toolbar's per-pane preferences (`pdf*` state keys).
#[derive(Clone, Debug)]
pub struct Prefs {
    pub dark: bool,
    pub sidebar: bool,
    pub sidebar_mode: SidebarMode,
    pub sidebar_width: f64,
    /// The last highlight colour, a palette name (`pdfColor`), offered
    /// first on the selection bar.
    pub color: String,
}

/// What opening is doing.
pub enum Status {
    Opening,
    Failed(String),
    Ready,
}

/// An open document: the bytes, the pages' boxes, its render threads and
/// its model thread.
struct Doc {
    /// Every page's box; until `boxes_exact`, later pages repeat the first's.
    boxes: Arc<Vec<PageBox>>,
    boxes_exact: bool,
    bytes: Arc<bytes::PdfBytes>,
    render: RenderService,
    /// Started once the first page is drawn.
    model: Option<DocumentModel>,
    index: Option<textindex::TextIndex>,
    stamp: Option<(std::time::SystemTime, u64)>,
}

/// A pointer gesture over the pages.
#[derive(Clone, Debug)]
enum Drag {
    /// Selecting text from `anchor`.
    Text { anchor: TextPos, moved: bool, start: Point<Pixels>, clicks: usize },
    /// Drawing an area on `page` from a page-local CSS point.
    Area { page: usize, start: (f64, f64), end: (f64, f64) },
    /// Dragging the scrollbar's thumb: pointer and scroll at the start.
    Thumb { vertical: bool, pointer: f32, scroll: f64 },
    /// A press that hasn't moved, on a link or a highlight.
    Press { start: Point<Pixels> },
}

/// `PDFFindController`'s state, as far as the pane uses it.
#[derive(Default)]
struct Search {
    open: bool,
    query: String,
    folded: String,
    /// Per page: each match's item ranges.
    matches: HashMap<usize, Vec<Vec<(usize, u32, u32)>>>,
    searched: HashSet<usize>,
    /// The selected match: page and index on it.
    current: Option<(usize, usize)>,
    /// Scroll the selected match into view once it is known.
    reveal: bool,
    /// The running search worker's generation (a new query cancels it).
    generation: Arc<std::sync::atomic::AtomicU64>,
    /// When the query started; its first hit and its end, in ms.
    started: Option<Instant>,
    pub first_hit_ms: Option<f64>,
    pub done_ms: Option<f64>,
}

impl Search {
    fn total(&self) -> usize {
        self.matches.values().map(Vec::len).sum()
    }

    /// The selected match's 1-based number in document order.
    fn number(&self) -> usize {
        let Some((page, index)) = self.current else { return 0 };
        self.matches.iter().filter(|(p, _)| **p < page).map(|(_, m)| m.len()).sum::<usize>() + index + 1
    }
}

/// Measurements for the README and the off-screen check.
#[derive(Default, Clone, Debug)]
pub struct Timing {
    pub opened: Option<Duration>,
    pub first_page: Option<Duration>,
    pub model_ready: Option<Duration>,
    /// When a zoom was asked for, and when its visible tiles were all drawn.
    pub zoom_started: Option<Instant>,
    pub zoom_latencies: Vec<f64>,
    /// The text index: how long it took, and whether from the cache.
    pub index: Option<(Duration, bool)>,
    pub frames: Vec<(Instant, f64)>,
    /// Per drawn frame (the check only): the scale, and where the view's
    /// top-left and centre are in the document, as page index plus the
    /// fraction down that page.
    pub view_trace: Vec<(f64, f64, f64)>,
}

pub struct PdfPane {
    /// Vim mode's hints and visual selection (`vim`).
    vim: vim::PdfVim,
    vault: PathBuf,
    /// Vault-relative, `/`-separated.
    path: String,
    file: PathBuf,
    focus_handle: FocusHandle,
    canvas: Entity<PdfCanvas>,
    sidebar_view: Entity<PdfSidebar>,
    page_input: Entity<InputState>,
    zoom_input: Entity<InputState>,
    search_input: Entity<InputState>,
    status: Status,
    doc: Option<Doc>,
    generation: u64,
    opened_at: Instant,
    // The view (`PdfViewState`).
    page: usize,
    zoom: String,
    scale: f64,
    rotation: u16,
    scroll_mode: ScrollMode,
    spread_mode: SpreadMode,
    prefs: Prefs,
    // The reading area.
    scroll: (f64, f64),
    /// The scroll keys' motion (`app_core::key_scroll`); jumps stop it.
    key_scroll: app_core::key_scroll::KeyScroll,
    viewport: (f64, f64),
    /// The reading area's window position.
    origin: Point<Pixels>,
    dpr: f64,
    layout: PageLayout,
    layout_key: Option<(u64, u16, ScrollMode, SpreadMode, u64, usize)>,
    /// The scale tiles are drawn at: the zoom's, once a pinch pauses.
    render_scale: f64,
    settle: Option<Task<()>>,
    plan_key: Option<u64>,
    cache: Cache,
    texts: HashMap<usize, Arc<PageText>>,
    /// When each kept page's text was last near the view (`trim_texts`).
    text_clock: HashMap<usize, u64>,
    geometry: HashMap<usize, Rc<PageGeometry>>,
    /// Requests sent to the model, with the most urgent priority asked.
    requested: HashMap<Request, u8>,
    links: HashMap<usize, Arc<Vec<Link>>>,
    outline: Option<Result<Arc<Vec<OutlineItem>>, String>>,
    /// Outline entries collapsed by the reader (paths of indices).
    collapsed: HashSet<Vec<usize>>,
    labels: Option<Vec<String>>,
    selection: Option<(TextPos, TextPos)>,
    passages: Vec<Passage>,
    drag: Option<Drag>,
    search: Search,
    annotations: Arc<Vec<Annotation>>,
    /// Per page: note-backed locations, one per visual location.
    highlights: HashMap<usize, Vec<Location>>,
    /// A followed source link's location, highlighted until cleared.
    source: Option<Location>,
    reveal: bool,
    /// The serial of the last `location` request applied.
    location_serial: Option<f64>,
    area: Option<Location>,
    rect_mode: bool,
    feedback: Option<(SharedString, Instant)>,
    /// The PDF's highlights note (`highlights_note`), as the vault's notes
    /// name it, and one this pane created before the index has it.
    highlights_note: Option<String>,
    created_note: Option<String>,
    /// Edits of the highlights note, applied one at a time off the UI thread.
    note_edits: std::collections::VecDeque<highlighting::NoteEdit>,
    editing_note: bool,
    /// The selection bar shows over a finished selection or area.
    bar: bool,
    /// The highlight whose editor is open (clicked on the page).
    editor: Option<Location>,
    /// Where the bar or editor points, in window coordinates, as the last
    /// frame drew it.
    overlay_anchor: Option<Bounds<Pixels>>,
    /// What the last render drew floating: `"bar"`, `"editor"` or nothing
    /// (the check asks).
    floating_drawn: Option<&'static str>,
    /// The last seconds of pinches, scrolls and frames (`trace`).
    trace: trace::Trace,
    /// The trace's save after the last pinch (a new pinch postpones it).
    trace_save: Option<Task<()>>,
    /// The page the last render's page balloon showed, and whether it drew
    /// the history balloon (the check asks).
    balloons_drawn: (usize, bool),
    /// The page balloon is a field (typing a page to go to).
    page_entry: bool,
    /// When the zoom last changed: its balloon shows for a moment.
    zoom_shown: Option<Instant>,
    /// The pane's navigation history, as PDF Expert's
    /// `NavigationHistoryBalloonTip` offers it: where each jump (a link in
    /// the PDF or from a note, the outline, a thumbnail, a typed page) left
    /// from, and where going back left from.
    nav_back: Vec<highlighting::Spot>,
    nav_forward: Vec<highlighting::Spot>,
    /// The Back/Forward balloon shows (from a jump until dismissed).
    nav_shown: bool,
    history: (bool, bool),
    /// When the reading area last drew: a hidden tab stops polling.
    last_frame: Option<Instant>,
    /// The vertical scroll at the last frame, and its smoothed speed in
    /// CSS pixels a second (positive going down the document).
    scroll_sample: Option<(Instant, f64)>,
    scroll_speed: f64,
    /// A frame is due to pick up text the index is bringing.
    text_wake: bool,
    pending_state: Option<Task<()>>,
    menu: Option<Point<Pixels>>,
    pub timing: Timing,
    hovered_link: bool,
    /// Set by the first layout: the saved page to scroll to.
    pending_page: Option<usize>,
    /// A `location` fragment to show once laid out.
    pending_locate: Option<String>,
    /// The page or zoom field should show the view's value again.
    pending_page_input: bool,
    pending_zoom_input: bool,
    /// Thumbnails the sidebar shows without a preview yet.
    thumbnail_wanted: std::collections::BTreeSet<usize>,
    /// The sidebar's width while its edge is dragged.
    pub sidebar_live: Option<f64>,
    /// Whether the vertical scrollbar takes its 11 px.
    gutter: bool,
    /// Whether the sidebar overlays the reader (a pane under 560 px).
    pub sidebar_overlaid: bool,
    /// Record frame times (the off-screen check).
    pub timing_enabled: bool,
    /// The pane's window bounds, as last laid out.
    pub bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    /// The last web link followed (the check reads it).
    pub last_url: Option<String>,
    /// A PDF from the web, shown by a browser pane (`new_web`): its
    /// address. The browser's toolbar is its header; it has no vault, so
    /// no annotations, source links or captures, but Download and Save to
    /// vault.
    web: Option<String>,
    /// Frames that drew a visible page with no bitmap at all (blank paper).
    pub blank_frames: usize,
    /// Frames where part of a visible page showed a preview or an earlier
    /// zoom's tiles instead of sharp ones.
    pub stand_in_frames: usize,
    _tasks: Vec<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl PdfPane {
    /// A pane for `path` (vault-relative) with its descriptor's `state`.
    pub fn new(vault: PathBuf, path: String, state: &Map<String, Value>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(vault, path, state, None, window, cx)
    }

    /// A pane for a PDF a web page opened, saved at `file` (the engine's PDF
    /// cache) from `url`; a fragment of the address (`#page=3`) is shown.
    pub fn new_web(file: &Path, url: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let folder = file.parent().map(Path::to_path_buf).unwrap_or_default();
        let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let mut state = Map::new();
        if let Some((_, fragment)) = url.split_once('#').filter(|(_, fragment)| !fragment.is_empty()) {
            let mut location = Map::new();
            location.insert("fragment".into(), Value::String(fragment.to_owned()));
            location.insert("serial".into(), Value::from(1.));
            state.insert("location".into(), Value::Object(location));
        }
        Self::build(folder, name, &state, Some(url.to_owned()), window, cx)
    }

    /// The address of a PDF from the web (`new_web`).
    pub fn web_url(&self) -> Option<&str> {
        self.web.as_deref()
    }

    fn build(
        vault: PathBuf,
        path: String,
        state: &Map<String, Value>,
        web: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let file = vault.join(&path);
        let get = |key: &str| state.get(key);
        let number = |key: &str, allowed: &[i64]| get(key).and_then(Value::as_i64).filter(|v| allowed.contains(v));
        let page = get("page").and_then(Value::as_f64).filter(|v| v.is_finite()).map_or(1, |v| v.max(1.) as usize);
        let prefs = Prefs {
            dark: get("pdfDarkMode") != Some(&Value::Bool(false)),
            sidebar: get("pdfSidebar") == Some(&Value::Bool(true)),
            sidebar_mode: match get("pdfSidebarMode").and_then(Value::as_str) {
                Some("outline") => SidebarMode::Outline,
                Some("annotations") => SidebarMode::Annotations,
                _ => SidebarMode::Thumbnails,
            },
            sidebar_width: get("pdfSidebarWidth").and_then(Value::as_f64).filter(|v| v.is_finite()).map_or(300., |v| v.clamp(220., 600.)),
            color: get("pdfColor")
                .and_then(Value::as_str)
                .filter(|c| links::COLORS.iter().any(|(name, _)| name == c))
                .unwrap_or(links::COLORS[0].0)
                .to_owned(),
        };
        let page_input = cx.new(|cx| InputState::new(window, cx).default_value(page.to_string()));
        let zoom_input = cx.new(|cx| InputState::new(window, cx).default_value("100"));
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Find in PDF…"));
        let pane = cx.entity().downgrade();
        let canvas = cx.new(|_| PdfCanvas::new(pane.clone()));
        let sidebar_view = cx.new(|cx| PdfSidebar::new(pane.clone(), window, cx));
        let mut subscriptions = Vec::new();
        // The page balloon's field: Enter goes there; leaving it closes it.
        subscriptions.push(cx.subscribe_in(&page_input, window, |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                let value = input.read(cx).value().to_string();
                this.page_entry = false;
                this.go_to_input(&value, window, cx);
                this.focus(window, cx);
            }
            InputEvent::Blur => {
                this.page_entry = false;
                this.pending_page_input = true;
                cx.notify();
            }
            _ => {}
        }));
        subscriptions.push(cx.subscribe_in(&zoom_input, window, |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                let value = input.read(cx).value().to_string();
                this.apply_zoom_input(&value, window, cx);
                this.focus(window, cx);
            }
            InputEvent::Blur => {
                let value = input.read(cx).value().to_string();
                this.apply_zoom_input(&value, window, cx);
            }
            _ => {}
        }));
        subscriptions.push(cx.subscribe_in(&search_input, window, |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                let value = input.read(cx).value().to_string();
                this.find(value, cx);
            }
            InputEvent::PressEnter { shift, .. } => this.find_again(*shift || window.modifiers().shift, cx),
            _ => {}
        }));
        // A view change waiting for its 250 ms save is saved at quit.
        subscriptions.push(cx.on_app_quit(|this, cx| {
            if this.pending_state.is_some() {
                this.persist(cx);
            }
            async {}
        }));
        cx.observe_global::<crate::appearance::Appearance>(|this, cx| {
            this.canvas.update(cx, |_, cx| cx.notify());
            this.sidebar_view.update(cx, |_, cx| cx.notify());
            cx.notify();
        })
        .detach();
        let mut pane = PdfPane {
            vim: vim::PdfVim::default(),
            vault,
            path,
            file,
            focus_handle: cx.focus_handle(),
            canvas,
            sidebar_view,
            page_input,
            zoom_input,
            search_input,
            status: Status::Opening,
            doc: None,
            generation: 0,
            opened_at: Instant::now(),
            page,
            zoom: links::valid_zoom(get("zoom")),
            scale: 1.,
            rotation: number("rotation", &[0, 90, 180, 270]).unwrap_or(0) as u16,
            scroll_mode: ScrollMode::from_index(number("scrollMode", &[0, 1, 2, 3]).unwrap_or(0)),
            spread_mode: SpreadMode::from_index(number("spreadMode", &[0, 1, 2]).unwrap_or(0)),
            prefs,
            scroll: (0., 0.),
            key_scroll: Default::default(),
            viewport: (0., 0.),
            origin: point(px(0.), px(0.)),
            dpr: window.scale_factor() as f64,
            layout: PageLayout::default(),
            layout_key: None,
            render_scale: 0.,
            settle: None,
            plan_key: None,
            cache: Cache::default(),
            texts: HashMap::new(),
            text_clock: HashMap::new(),
            geometry: HashMap::new(),
            requested: HashMap::new(),
            links: HashMap::new(),
            outline: None,
            collapsed: HashSet::new(),
            labels: None,
            selection: None,
            passages: Vec::new(),
            drag: None,
            search: Search::default(),
            annotations: Arc::new(Vec::new()),
            highlights: HashMap::new(),
            source: None,
            reveal: false,
            location_serial: None,
            area: None,
            rect_mode: false,
            feedback: None,
            highlights_note: None,
            created_note: None,
            note_edits: Default::default(),
            editing_note: false,
            bar: false,
            editor: None,
            overlay_anchor: None,
            floating_drawn: None,
            trace: Default::default(),
            trace_save: None,
            balloons_drawn: (0, false),
            page_entry: false,
            zoom_shown: None,
            nav_back: Vec::new(),
            nav_forward: Vec::new(),
            nav_shown: false,
            history: (false, false),
            last_frame: None,
            scroll_sample: None,
            scroll_speed: 0.,
            text_wake: false,
            pending_state: None,
            menu: None,
            timing: Timing::default(),
            hovered_link: false,
            pending_page: None,
            pending_locate: None,
            pending_page_input: false,
            pending_zoom_input: true,
            thumbnail_wanted: Default::default(),
            sidebar_live: None,
            sidebar_overlaid: false,
            gutter: true,
            timing_enabled: false,
            last_url: None,
            web,
            bounds: Default::default(),
            blank_frames: 0,
            stand_in_frames: 0,
            _tasks: Vec::new(),
            _subscriptions: subscriptions,
        };
        if let Some(location) = get("location") {
            pane.take_location(location);
        }
        pane.open(cx);
        pane.register_vim(cx);
        // A web PDF isn't in a vault: nothing to follow.
        if pane.web.is_none() {
            pane.start_polling(cx);
        }
        pane
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle, cx);
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub fn is_ready(&self) -> bool {
        matches!(self.status, Status::Ready) && !self.layout.pages.is_empty()
    }

    pub fn page_count(&self) -> usize {
        self.doc.as_ref().map_or(0, |doc| doc.boxes.len())
    }

    /// The current page, 1-based.
    pub fn page(&self) -> usize {
        self.page
    }

    pub fn zoom_value(&self) -> &str {
        &self.zoom
    }

    pub fn scale(&self) -> f64 {
        self.scale
    }

    pub fn set_history(&mut self, back: bool, forward: bool, cx: &mut Context<Self>) {
        if self.history != (back, forward) {
            self.history = (back, forward);
            cx.notify();
        }
    }

    // Opening.

    /// Reads the file and opens it off the UI thread: the rasterizer and
    /// the pages' boxes first (the first pages draw from these), then the
    /// render threads and the model thread.
    fn open(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.status = Status::Opening;
        self.opened_at = Instant::now();
        let (vault, path, page) = (self.vault.clone(), self.path.clone(), self.page);
        let task = cx.background_executor().spawn(async move { load(&vault, &path, page) });
        cx.spawn(async move |this, cx| {
            let loaded = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                match loaded {
                    Ok(loaded) => this.opened(loaded, cx),
                    Err(message) => {
                        log::warn!("pdf: cannot open {}: {message}", this.path);
                        this.status = Status::Failed(message);
                        this.doc = None;
                        cx.notify();
                        this.canvas.update(cx, |_, cx| cx.notify());
                    }
                }
            });
        })
        .detach();
    }

    fn opened(&mut self, loaded: Loaded, cx: &mut Context<Self>) {
        let threads = std::thread::available_parallelism().map_or(2, |n| (n.get() / 3).clamp(2, 4));
        let (render_tx, mut render_rx) = futures::channel::mpsc::unbounded();
        let render = RenderService::start(loaded.document.clone(), threads, render_tx);
        let generation = self.generation;
        let exact = loaded.boxes_exact;
        self.doc = Some(Doc {
            boxes: loaded.boxes,
            boxes_exact: exact,
            bytes: loaded.bytes,
            render,
            model: None,
            index: None,
            stamp: loaded.stamp,
        });
        if !exact {
            // The remaining pages' boxes, off the UI thread; until they
            // arrive the pages repeat the first's size, as PDF.js's do.
            // Measured on a document of their own, dropped after:
            // CoreGraphics keeps every page it has opened (+126 MB for the
            // manual's 4,061), and the rasterizer only needs the pages it
            // draws.
            let (document, bytes) = (loaded.document, self.doc.as_ref().map(|doc| doc.bytes.clone()));
            let task = cx.background_executor().spawn(async move {
                let measure = bytes.and_then(|bytes| engine::open(bytes).ok()).unwrap_or(document);
                (0..measure.page_count()).map(|index| measure.page_box(index)).collect::<Vec<PageBox>>()
            });
            cx.spawn(async move |this, cx| {
                let boxes = task.await;
                let _ = this.update(cx, |this, cx| {
                    if this.generation == generation {
                        this.boxes_arrived(boxes, cx);
                    }
                });
            })
            .detach();
        }
        self.timing.opened = Some(self.opened_at.elapsed());
        log::info!("pdf: opened {} ({} pages) in {:.1} ms", self.path, self.page_count(), self.opened_at.elapsed().as_secs_f64() * 1000.);
        self.status = Status::Ready;
        self.page = self.page.clamp(1, self.page_count().max(1));
        self.cache.clear();
        self.texts.clear();
        self.geometry.clear();
        self.requested.clear();
        self.links.clear();
        self.outline = None;
        self.labels = None;
        self.layout_key = None;
        self.plan_key = None;
        self.render_scale = 0.;
        // The first layout scrolls to the saved page.
        self.pending_page = Some(self.page);
        cx.spawn(async move |this, cx| {
            while let Some(event) = render_rx.next().await {
                let alive = this.update(cx, |this, cx| {
                    if this.generation == generation {
                        this.rendered(event, cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        self.refresh_annotations(cx);
        cx.notify();
        self.canvas.update(cx, |_, cx| cx.notify());
        self.sidebar_view.update(cx, |_, cx| cx.notify());
    }

    /// The model and the text index, once the first page is drawn: they
    /// would otherwise compete with it for the CPU and memory bandwidth.
    fn start_model(&mut self, cx: &mut Context<Self>) {
        let generation = self.generation;
        let current = self.page.saturating_sub(1);
        let Some(doc) = self.doc.as_mut() else { return };
        if doc.model.is_some() {
            return;
        }
        let (model_tx, mut model_rx) = futures::channel::mpsc::unbounded();
        doc.model = Some(DocumentModel::open(doc.bytes.clone(), model_tx));
        let (index_tx, mut index_rx) = futures::channel::mpsc::unbounded();
        doc.index = Some(textindex::TextIndex::start(doc.bytes.clone(), doc.boxes.len(), current, index_tx));
        cx.spawn(async move |this, cx| {
            while let Some(event) = model_rx.next().await {
                let alive = this.update(cx, |this, cx| {
                    if this.generation == generation {
                        this.modelled(event, cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while let Some(textindex::IndexEvent::Complete { cached, elapsed }) = index_rx.next().await {
                let _ = this.update(cx, |this, _| {
                    if this.generation == generation {
                        this.timing.index = Some((elapsed, cached));
                    }
                });
            }
        })
        .detach();
    }

    /// Every page's box, read after the first page drew: pages whose size
    /// differs from the first's lay out again, keeping the view's place.
    fn boxes_arrived(&mut self, boxes: Vec<PageBox>, cx: &mut Context<Self>) {
        let Some(doc) = self.doc.as_ref() else { return };
        let changed: Vec<usize> = boxes.iter().zip(doc.boxes.iter()).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| i).collect();
        let anchor = self.location_point();
        let doc = self.doc.as_mut().unwrap();
        doc.boxes = Arc::new(boxes);
        doc.boxes_exact = true;
        if changed.is_empty() {
            return;
        }
        for page in &changed {
            self.cache.drop_page(*page as u32);
        }
        self.layout_key = None;
        self.relayout();
        if let Some((index, x, y)) = anchor {
            self.scroll_to_point(index, x, y, true);
        }
        self.plan_key = None;
        self.canvas.update(cx, |_, cx| cx.notify());
        self.sidebar_view.update(cx, |_, cx| cx.notify());
    }

    /// Try again after a failure, or reload a changed file, keeping the view.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.doc = None;
        // The text model (find, link hints, visual mode) starts once the new
        // document's first page is drawn (`start_model`, from the canvas),
        // which waits for this to be unset: until November 3, 2026 a reload
        // kept the first opening's time, so the reloaded PDF never got one.
        self.timing.first_page = None;
        self.retire_all();
        self.open(cx);
        cx.notify();
        self.canvas.update(cx, |_, cx| cx.notify());
    }

    /// Whether the document has its text model (find, hints, visual mode),
    /// for verification runs.
    pub fn has_text_model_for_test(&self) -> bool {
        self.doc.as_ref().is_some_and(|doc| doc.model.is_some())
    }

    fn retire_all(&mut self) {
        self.cache.clear();
    }

    /// Follows the vault index: a modified PDF reloads, and changed notes
    /// bring the annotations up to date. (Until October 18, 2026 the pane
    /// looked at its file and every note every 1.5 s while it showed.)
    fn start_polling(&mut self, cx: &mut Context<Self>) {
        let service = crate::index::IndexService::of(&self.vault, cx);
        let subscription = cx.subscribe(&service, |this, _, change: &std::sync::Arc<vault_index::Change>, cx| {
            if change.entries.iter().any(|p| *p == this.path) {
                let stamp = this.doc.as_ref().and_then(|doc| doc.stamp);
                let now = std::fs::metadata(&this.file).ok().map(|m| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len()));
                if stamp.is_some() && now.is_some() && now != stamp {
                    log::info!("pdf: {} changed on disk; reloading", this.path);
                    this.reload(cx);
                }
            }
            if change.initial || change.resolver || !change.changed.is_empty() || !change.removed.is_empty() {
                this.refresh_annotations(cx);
            }
        });
        self._subscriptions.push(subscription);
    }

    /// Re-reads the vault's references to this PDF off the UI thread.
    fn refresh_annotations(&mut self, cx: &mut Context<Self>) {
        if self.web.is_some() {
            return;
        }
        let (vault, path) = (self.vault.clone(), self.path.clone());
        let task = cx.background_executor().spawn(async move { annotations::scan(&vault, &path) });
        cx.spawn(async move |this, cx| {
            let (found, note) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.set_highlights_note(note, cx);
                this.set_annotations(found, cx)
            });
        })
        .detach();
    }

    fn set_annotations(&mut self, found: Vec<Annotation>, cx: &mut Context<Self>) {
        if *self.annotations == found {
            return;
        }
        // An editor whose highlight went (removed here or elsewhere) closes.
        if let Some(editing) = &self.editor
            && !found.iter().any(|a| links::location_key(&a.location) == links::location_key(editing))
        {
            self.editor = None;
            cx.notify();
        }
        let mut pages: HashMap<usize, Vec<Location>> = HashMap::new();
        for item in &found {
            let location = &item.location;
            if location.selection.is_none() && location.rect.is_none() {
                continue;
            }
            let list = pages.entry(location.page as usize).or_default();
            if !list.iter().any(|l| l.selection == location.selection && l.rect == location.rect && l.color == location.color) {
                list.push(location.clone());
            }
        }
        self.highlights = pages;
        self.annotations = Arc::new(found);
        self.canvas.update(cx, |_, cx| cx.notify());
        self.sidebar_view.update(cx, |_, cx| cx.notify());
    }

    // Results from the threads.

    fn rendered(&mut self, event: RenderEvent, cx: &mut Context<Self>) {
        if let Some(doc) = &self.doc {
            doc.render.delivered(&event);
        }
        match event {
            RenderEvent::Tiles(tiles) => {
                for (key, rendered) in tiles {
                    self.cache.insert_tile(key, rendered);
                }
                self.canvas.update(cx, |_, cx| cx.notify());
            }
            RenderEvent::Preview(key, rendered) => {
                self.cache.insert_preview(key, rendered);
                self.canvas.update(cx, |_, cx| cx.notify());
                if self.prefs.sidebar && self.prefs.sidebar_mode == SidebarMode::Thumbnails {
                    self.sidebar_view.update(cx, |_, cx| cx.notify());
                }
            }
            RenderEvent::Failed(page, error) => log::warn!("pdf: page {} of {} failed to draw: {error}", page + 1, self.path),
        }
        self.cache.trim(render::tile_budget(self.viewport, self.dpr), render::PREVIEW_BUDGET);
    }

    fn modelled(&mut self, event: ModelEvent, cx: &mut Context<Self>) {
        match event {
            ModelEvent::Opened(Ok(info)) => {
                self.timing.model_ready = Some(self.opened_at.elapsed());
                self.labels = info.labels;
                if info.pages != self.page_count() {
                    log::warn!("pdf: PDF.js counts {} pages, the rasterizer {}", info.pages, self.page_count());
                }
                self.plan_key = None;
                cx.notify();
            }
            ModelEvent::Opened(Err(error)) => {
                // Pages still draw; text, links and the outline are missing.
                log::warn!("pdf: the text model of {} didn't open: {error}", self.path);
            }
            ModelEvent::Text(page, Ok(text)) => {
                self.texts.insert(page, text);
                self.geometry.remove(&page);
                self.vim_text_arrived(cx);
                if self.search.open && !self.search.folded.is_empty() && !self.search.searched.contains(&page) {
                    self.search_page(page);
                }
                if self.prefs.sidebar && self.prefs.sidebar_mode == SidebarMode::Annotations {
                    self.sidebar_view.update(cx, |_, cx| cx.notify());
                }
                self.canvas.update(cx, |_, cx| cx.notify());
                cx.notify();
            }
            ModelEvent::Text(page, Err(error)) => {
                log::warn!("pdf: text of page {} failed: {error}", page + 1);
                self.search.searched.insert(page);
                self.texts
                    .insert(page, Arc::new(PageText { view: [0., 0., 0., 0.], rotate: 0, items: Vec::new(), styles: HashMap::new() }));
            }
            ModelEvent::Outline(outline) => {
                self.outline = Some(outline);
                self.sidebar_view.update(cx, |_, cx| cx.notify());
            }
            ModelEvent::Links(page, links) => {
                self.links.insert(page, links);
            }
        }
    }

    /// Asks the model once; a more urgent ask of a pending request raises
    /// its priority.
    fn request(&mut self, request: Request, priority: u8) {
        let Some(doc) = &self.doc else { return };
        let Some(model) = doc.model.as_ref() else { return };
        let done = match request {
            Request::Text(page) => self.texts.contains_key(&page),
            Request::Links(page) => self.links.contains_key(&page),
            Request::Outline => self.outline.is_some(),
        };
        if done {
            return;
        }
        match self.requested.get(&request) {
            Some(&asked) if asked <= priority => {}
            _ => {
                self.requested.insert(request, priority);
                model.request(request, priority);
            }
        }
    }

    // View state.

    /// The pages' sizes in points, rotated as drawn.
    fn page_sizes(&self) -> Vec<(f64, f64)> {
        self.doc.as_ref().map_or_else(Vec::new, |doc| doc.boxes.iter().map(|b| b.size(self.rotation as i32)).collect())
    }

    /// CSS pixels per PDF point.
    pub fn css_scale(&self) -> f64 {
        self.scale * CSS_PER_POINT
    }

    /// Lays the pages out again when the zoom, rotation, modes or width
    /// changed; `true` if anything moved.
    fn relayout(&mut self) -> bool {
        let Some(doc) = &self.doc else { return false };
        let reference = doc.boxes.get(self.page.saturating_sub(1)).map_or((612., 792.), |b| b.size(self.rotation as i32));
        let current = if self.scroll_mode == ScrollMode::Page { self.page.saturating_sub(1) } else { 0 };
        // `scrollbar-width: thin` takes 11 px from the container while the
        // pages overflow it (the Electron app's `.pdf-scroll`). A layout
        // that overflows only without the gutter keeps it, as Chromium does.
        let attempt = |this: &Self, gutter: bool| {
            let container = this.viewport.0 - if gutter { SCROLLBAR } else { 0. };
            // Preset zooms follow the viewport.
            let scale = match this.zoom.parse::<f64>() {
                Ok(v) if v > 0. => v,
                _ => layout::preset_scale(&this.zoom, reference, (container, this.viewport.1), this.scroll_mode, this.spread_mode)
                    .unwrap_or(this.scale),
            };
            (scale, container)
        };
        let (mut scale, mut container) = attempt(self, self.gutter);
        let key = (scale.to_bits(), self.rotation, self.scroll_mode, self.spread_mode, container.to_bits(), current);
        if self.layout_key == Some(key) {
            return false;
        }
        let lay = |this: &Self, scale: f64, container: f64| {
            let css = scale * CSS_PER_POINT;
            let sizes: Vec<(f64, f64)> = this.page_sizes().into_iter().map(|(w, h)| (w * css, h * css)).collect();
            layout::layout(&sizes, this.scroll_mode, this.spread_mode, container, current)
        };
        let mut laid = lay(self, scale, container);
        if (laid.height > self.viewport.1) != self.gutter {
            let other = !self.gutter;
            let (s2, c2) = attempt(self, other);
            let l2 = lay(self, s2, c2);
            if (l2.height > self.viewport.1) == other {
                self.gutter = other;
                (scale, container, laid) = (s2, c2, l2);
            } else if !self.gutter {
                self.gutter = true;
                (scale, container, laid) = (s2, c2, l2);
            }
        }
        let key = (scale.to_bits(), self.rotation, self.scroll_mode, self.spread_mode, container.to_bits(), current);
        if self.layout_key.is_none_or(|old| old.0 != key.0) {
            self.pending_zoom_input = true;
        }
        self.layout_key = Some(key);
        self.scale = scale;
        self.layout = laid;
        // Tiles follow the scale at once, except during a pinch, when the
        // last sharp ones stretch until it pauses (`pinch`).
        if self.settle.is_none() {
            if self.render_scale != self.scale && self.render_scale != 0. {
                self.timing.zoom_started = Some(Instant::now());
            }
            self.render_scale = self.scale;
        }
        self.clamp_scroll();
        true
    }

    fn max_scroll(&self) -> (f64, f64) {
        let width = self.viewport.0 - if self.gutter { SCROLLBAR } else { 0. };
        ((self.layout.width - width).max(0.), (self.layout.height - self.viewport.1).max(0.))
    }

    fn clamp_scroll(&mut self) {
        let (mx, my) = self.max_scroll();
        self.scroll = (self.scroll.0.clamp(0., mx), self.scroll.1.clamp(0., my));
    }

    fn viewport_rect(&self) -> Rect {
        Rect { x: self.scroll.0, y: self.scroll.1, w: self.viewport.0, h: self.viewport.1 }
    }

    /// Recomputes the current page after a scroll; tells the toolbar.
    fn update_current_page(&mut self, cx: &mut Context<Self>) {
        let visible = layout::visible(&self.layout, self.viewport_rect());
        let simple = self.spread_mode == SpreadMode::None && matches!(self.scroll_mode, ScrollMode::Vertical | ScrollMode::Page);
        if let Some(index) = layout::current_page(&visible, self.page.saturating_sub(1), simple)
            && index + 1 != self.page
        {
            self.page = index + 1;
            self.page_changed(cx);
        }
    }

    fn page_changed(&mut self, cx: &mut Context<Self>) {
        // Electron: an area selection ends when its page is left.
        if self.area.as_ref().is_some_and(|area| area.page as usize != self.page) {
            self.clear_area(cx);
        }
        self.state_changed(cx);
        self.pending_page_input = true;
        cx.notify();
        self.sidebar_view.update(cx, |_, cx| cx.notify());
    }

    /// Saves the view state 250 ms after the last change, as Electron does.
    fn state_changed(&mut self, cx: &mut Context<Self>) {
        self.pending_state = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let _ = this.update(cx, |this, cx| this.persist(cx));
        }));
    }

    /// Emits the view state (`changed(state)`): page, zoom, scale, rotation
    /// and modes.
    pub fn persist(&mut self, cx: &mut Context<Self>) {
        self.pending_state = None;
        let mut state = Map::new();
        state.insert("page".into(), Value::from(self.page as u64));
        state.insert("zoom".into(), Value::from(self.zoom.clone()));
        if let Some(scale) = serde_json::Number::from_f64(self.scale) {
            state.insert("scale".into(), Value::Number(scale));
        }
        state.insert("rotation".into(), Value::from(self.rotation as u64));
        state.insert("scrollMode".into(), Value::from(self.scroll_mode as u64));
        state.insert("spreadMode".into(), Value::from(self.spread_mode as u64));
        cx.emit(PdfPaneEvent::State(state));
    }

    /// Saves one preference (`panes.patch(id, { pdfX: value })`).
    fn patch(&mut self, key: &str, value: Value, cx: &mut Context<Self>) {
        let mut state = Map::new();
        state.insert(key.into(), value);
        cx.emit(PdfPaneEvent::State(state));
    }

    /// Scrolls page `number` (1-based) to the top (`go`, `scrollPageIntoView`).
    pub fn go(&mut self, number: usize, cx: &mut Context<Self>) {
        self.key_scroll.stop();
        let count = self.page_count();
        if count == 0 {
            return;
        }
        let number = number.clamp(1, count);
        if self.scroll_mode == ScrollMode::Page {
            self.page = number;
            self.relayout();
        }
        if let Some(Some(rect)) = self.layout.pages.get(number - 1) {
            self.scroll.1 = rect.y;
            if self.scroll_mode == ScrollMode::Horizontal || rect.x < self.scroll.0 || rect.right() > self.scroll.0 + self.viewport.0 {
                self.scroll.0 = rect.x;
            }
        }
        self.clamp_scroll();
        if self.page != number {
            self.page = number;
            self.page_changed(cx);
        } else {
            self.pending_page_input = true;
            cx.notify();
        }
        self.canvas.update(cx, |_, cx| cx.notify());
    }

    fn go_to_input(&mut self, value: &str, _window: &mut Window, cx: &mut Context<Self>) {
        // `Number(pageInput)`; a label also names its page.
        let value = value.trim();
        let number = value
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| v.round().max(1.) as usize)
            .or_else(|| self.labels.as_ref().and_then(|labels| labels.iter().position(|l| l == value).map(|i| i + 1)));
        match number {
            Some(number) => self.jump_to_page(number, cx),
            None => {
                self.pending_page_input = true;
                cx.notify();
            }
        }
    }

    /// `_location`: the viewport's top-left as a point on the first visible
    /// page, in PDF coordinates rounded as PDF.js rounds them.
    fn location_point(&self) -> Option<(usize, f64, f64)> {
        let visible = layout::visible(&self.layout, self.viewport_rect());
        let first = visible.first()?;
        let doc = self.doc.as_ref()?;
        let b = doc.boxes.get(first.index)?;
        let (t, _, _) = engine::viewport(b.view, b.rotate + self.rotation as i32, self.css_scale());
        let inverse = engine::invert(&t);
        let (x, y) = engine::apply(&inverse, self.scroll.0 - first.rect.x, self.scroll.1 - first.rect.y);
        Some((first.index, x.round(), y.round()))
    }

    /// Scrolls so PDF point `(x, y)` of page `index` is at the viewport's
    /// top-left (`scrollPageIntoView` with an XYZ destination).
    fn scroll_to_point(&mut self, index: usize, x: f64, y: f64, allow_negative: bool) {
        self.key_scroll.stop();
        let Some(doc) = &self.doc else { return };
        let Some(b) = doc.boxes.get(index) else { return };
        let Some(Some(rect)) = self.layout.pages.get(index) else { return };
        let (t, _, _) = engine::viewport(b.view, b.rotate + self.rotation as i32, self.css_scale());
        let (left, top) = engine::apply(&t, x, y);
        let (left, top) = if allow_negative { (left, top) } else { (left.max(0.), top.max(0.)) };
        self.scroll = (rect.x + left, rect.y + top);
        self.clamp_scroll();
    }

    /// `currentScaleValue = value`: a preset or a scale, keeping the
    /// viewport's top-left point (`#setScaleUpdatePages`).
    pub fn set_zoom(&mut self, value: &str, cx: &mut Context<Self>) {
        self.key_scroll.stop();
        let anchor = self.location_point();
        self.zoom = value.to_owned();
        self.layout_key = None;
        let before = self.scale;
        self.relayout();
        if (self.scale - before).abs() > 1e-12
            && let Some((index, x, y)) = anchor
        {
            self.scroll_to_point(index, x, y, true);
            self.layout_key = None;
            self.relayout();
        }
        self.zoom_settled(cx);
        self.show_zoom(cx);
    }

    /// A zoom applied: tiles at the new scale are asked for at once.
    fn zoom_settled(&mut self, cx: &mut Context<Self>) {
        self.settle = None;
        if (self.render_scale - self.scale).abs() > 1e-9 {
            self.render_scale = self.scale;
            self.timing.zoom_started = Some(Instant::now());
            self.layout_key = None;
        }
        self.plan_key = None;
        self.pending_zoom_input = true;
        self.update_current_page(cx);
        self.state_changed(cx);
        cx.notify();
        self.canvas.update(cx, |_, cx| cx.notify());
    }

    /// `stepZoom`: ×1.1 or ÷1.1, rounded to a percent, within 10–500%.
    pub fn step_zoom(&mut self, direction: i32, cx: &mut Context<Self>) {
        let factor = if direction > 0 { 1.1 } else { 1. / 1.1 };
        let scale = ((self.scale * factor * 100.).round() / 100.).clamp(layout::MIN_SCALE, layout::MAX_SCALE);
        self.set_zoom(&note_model::frontmatter::js_number(scale), cx);
    }

    /// Zooms by `factor` around a window point (pinch), drawing the stale
    /// tiles stretched until the pinch pauses.
    pub fn pinch(&mut self, factor: f64, at: Point<Pixels>, ended: bool, cx: &mut Context<Self>) {
        if !self.is_ready() {
            return;
        }
        let scale = (self.scale * factor).clamp(layout::MIN_SCALE, layout::MAX_SCALE);
        let (px_, py_) = (f64::from(f32::from(at.x - self.origin.x)), f64::from(f32::from(at.y - self.origin.y)));
        // The content point under the pointer stays under it.
        let ratio = scale / self.scale;
        let (cx_, cy_) = (self.scroll.0 + px_, self.scroll.1 + py_);
        self.zoom = note_model::frontmatter::js_number((scale * 1000.).round() / 1000.);
        self.layout_key = None;
        let before = self.layout.clone();
        let sharp = self.render_scale;
        self.relayout();
        if !ended {
            self.render_scale = sharp;
        }
        // Map the content point through its page, or the nearest page when
        // it's beside or between pages (a whole-document ratio drifted by up
        // to a fiftieth of a page there, as the borders and gaps don't scale).
        let mut target = (cx_ * ratio, cy_ * ratio);
        let distance = |r: &Rect| (r.x - cx_).max(0.).max(cx_ - r.right()).hypot((r.y - cy_).max(0.).max(cy_ - r.bottom()));
        let nearest = before
            .pages
            .iter()
            .enumerate()
            .filter_map(|(index, rect)| Some((index, (*rect)?, self.layout.pages.get(index).copied().flatten()?)))
            .min_by(|a, b| distance(&a.1).total_cmp(&distance(&b.1)));
        if let Some((_, old, new)) = nearest {
            target = (new.x + (cx_ - old.x) * new.w / old.w, new.y + (cy_ - old.y) * new.h / old.h);
        }
        self.scroll = (target.0 - px_, target.1 - py_);
        self.clamp_scroll();
        self.update_current_page(cx);
        self.pending_zoom_input = true;
        self.show_zoom(cx);
        cx.notify();
        self.canvas.update(cx, |_, cx| cx.notify());
        // The trace, 1.5 s after the gesture's last event (with the frames
        // after it), however the gesture ended.
        self.trace_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1500)).await;
            let _ = this.update(cx, |this, cx| this.save_trace(false, cx));
        }));
        if ended {
            self.zoom_settled(cx);
        } else {
            self.settle = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(150)).await;
                let _ = this.update(cx, |this, cx| this.zoom_settled(cx));
            }));
        }
    }

    fn apply_zoom_input(&mut self, value: &str, _window: &mut Window, cx: &mut Context<Self>) {
        let percent = value.trim().trim_end_matches('%').parse::<f64>().unwrap_or(f64::NAN);
        if percent.is_finite() && (10. ..=500.).contains(&percent) {
            self.set_zoom(&note_model::frontmatter::js_number(percent / 100.), cx);
        } else {
            self.pending_zoom_input = true;
            cx.notify();
        }
    }

    /// `rotate`: 90° clockwise, keeping the current page.
    pub fn rotate(&mut self, cx: &mut Context<Self>) {
        let page = self.page;
        self.rotation = (self.rotation + 90) % 360;
        self.layout_key = None;
        self.relayout();
        self.plan_key = None;
        self.go(page, cx);
        self.state_changed(cx);
    }

    /// `layout(scroll, spread)`.
    pub fn set_modes(&mut self, scroll: ScrollMode, spread: SpreadMode, cx: &mut Context<Self>) {
        let page = self.page;
        self.scroll_mode = scroll;
        self.spread_mode = spread;
        self.layout_key = None;
        self.relayout();
        self.plan_key = None;
        self.go(page, cx);
        self.state_changed(cx);
    }

    pub fn set_dark(&mut self, dark: bool, cx: &mut Context<Self>) {
        self.prefs.dark = dark;
        self.plan_key = None;
        self.patch("pdfDarkMode", Value::Bool(dark), cx);
        cx.notify();
        self.canvas.update(cx, |_, cx| cx.notify());
        self.sidebar_view.update(cx, |_, cx| cx.notify());
    }

    pub fn toggle_sidebar(&mut self, open: bool, cx: &mut Context<Self>) {
        self.prefs.sidebar = open;
        self.patch("pdfSidebar", Value::Bool(open), cx);
        cx.notify();
        self.sidebar_view.update(cx, |_, cx| cx.notify());
    }

    pub fn set_sidebar_mode(&mut self, mode: SidebarMode, cx: &mut Context<Self>) {
        self.prefs.sidebar_mode = mode;
        self.patch("pdfSidebarMode", Value::from(mode.key()), cx);
        if mode == SidebarMode::Outline && self.outline.is_none() {
            self.request(Request::Outline, priority::SIDEBAR);
        }
        self.sidebar_view.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    pub fn set_sidebar_width(&mut self, width: f64, cx: &mut Context<Self>) {
        self.prefs.sidebar_width = width.round();
        self.patch("pdfSidebarWidth", Value::from(self.prefs.sidebar_width), cx);
        cx.notify();
        self.sidebar_view.update(cx, |_, cx| cx.notify());
    }

    /// Remembers the last highlight colour (`pdfColor`).
    pub fn remember_color(&mut self, color: &str, cx: &mut Context<Self>) {
        if self.prefs.color != color {
            self.prefs.color = color.to_owned();
            self.patch("pdfColor", Value::from(color), cx);
        }
    }

    // Locations (`locate`, `clearLocation`).

    /// A `location` request from the workspace (`{ fragment, serial }`).
    pub fn take_location(&mut self, value: &Value) {
        let Some(fragment) = value.get("fragment").and_then(Value::as_str) else { return };
        let serial = value.get("serial").and_then(Value::as_f64);
        if serial.is_some() && serial == self.location_serial {
            return;
        }
        self.location_serial = serial;
        self.pending_locate = Some(fragment.to_owned());
    }

    /// A `location` for an open pane: shown at its next frame (once, by its
    /// serial).
    pub fn show_location(&mut self, value: &Value, cx: &mut Context<Self>) {
        self.take_location(value);
        cx.notify();
        self.canvas.update(cx, |_, cx| cx.notify());
    }

    /// Shows a fragment: its page, its passage or area highlighted and
    /// scrolled into view once its text is known.
    pub fn locate(&mut self, fragment: &str, cx: &mut Context<Self>) {
        let mut location = links::location(fragment);
        location.page = location.page.min(self.page_count().max(1) as u32);
        let from = self.here();
        self.go(location.page as usize, cx);
        self.record_jump(from, cx);
        self.source = Some(location.clone());
        self.reveal = true;
        self.request(Request::Text(location.page as usize - 1), priority::VISIBLE);
        self.canvas.update(cx, |_, cx| cx.notify());
    }

    // Selection and copying.

    fn set_selection(&mut self, selection: Option<(TextPos, TextPos)>, cx: &mut Context<Self>) {
        self.selection = selection;
        if selection.is_none() && self.area.is_none() {
            self.bar = false;
        }
        self.passages = self.selected_passages();
        self.canvas.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    /// The selection, start before end.
    fn ordered(&self) -> Option<(TextPos, TextPos)> {
        let (a, b) = self.selection?;
        Some(if a <= b { (a, b) } else { (b, a) })
    }

    /// `selectedPassages`.
    fn selected_passages(&self) -> Vec<Passage> {
        let Some((start, end)) = self.ordered() else { return Vec::new() };
        let texts = &self.texts;
        text::passages(start, end, &|page| texts.get(&page).cloned())
    }

    /// The selection as plain text (what ⌘C copies): passages joined.
    pub fn selected_text(&self) -> String {
        self.passages.iter().map(|p| p.text.clone()).collect::<Vec<_>>().join("\n")
    }

    pub fn passages(&self) -> &[Passage] {
        &self.passages
    }

    /// A page's label (`pageLabels`), when the PDF has them.
    pub fn label(&self, page: u32) -> Option<String> {
        self.labels.as_ref().and_then(|labels| labels.get(page as usize - 1)).cloned()
    }

    /// Every page's label, when the PDF has them (the chat's reader tools).
    pub fn labels(&self) -> Option<&[String]> {
        self.labels.as_deref()
    }

    /// The outline, once the model has read it (the sidebar asks for it).
    pub fn outline(&self) -> Option<Arc<Vec<OutlineItem>>> {
        match &self.outline {
            Some(Ok(items)) => Some(items.clone()),
            _ => None,
        }
    }

    /// The text index, once started; a clone keeps it open.
    pub fn text_index(&self) -> Option<textindex::TextIndex> {
        self.doc.as_ref()?.index.clone()
    }

    pub fn rotation(&self) -> u16 {
        self.rotation
    }

    /// Copies the selected text alone (the selection bar's Copy).
    pub fn copy_selection(&mut self, cx: &mut Context<Self>) {
        let text = self.selected_text();
        if !text.is_empty() {
            copy_text(text, cx);
            self.show_feedback("Copied", cx);
        }
    }

    /// `capture`: the selection, area or page as a quote with its source
    /// link, in the default copy format (same line, `p.N`).
    pub fn capture(&mut self, passages: &[Passage], cx: &mut Context<Self>) {
        let locations: Vec<(Location, String)> = if passages.is_empty() {
            let base = self.area.clone().unwrap_or(Location { page: self.page as u32, ..Default::default() });
            vec![(base, String::new())]
        } else {
            passages
                .iter()
                .map(|p| (Location { page: p.page, selection: Some(p.selection), rect: None, color: None }, p.text.clone()))
                .collect()
        };
        let text = locations
            .into_iter()
            .map(|(location, text)| {
                let label = self.label(location.page);
                links::quote_line(&self.path, &location, &highlights_note::one_line(&text), label.as_deref())
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        copy_text(text, cx);
        self.show_feedback("Selection and source copied", cx);
    }

    /// `copy(quote)`: Copy quote, or Copy link (to the area, selection or page).
    pub fn copy_link(&mut self, quote: bool, cx: &mut Context<Self>) {
        let color: Option<String> = None;
        let text = if quote {
            links::quote(&self.path, &self.passages)
        } else if let Some(area) = &self.area {
            links::source_link(&self.path, area.page, None, color.as_deref(), area.rect, None)
        } else if !self.passages.is_empty() {
            self.passages
                .iter()
                .map(|p| links::source_link(&self.path, p.page, Some(p.selection), color.as_deref(), None, None))
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            links::source_link(&self.path, self.page as u32, None, color.as_deref(), None, None)
        };
        copy_text(text, cx);
        self.show_feedback(if quote { "Quote and source link copied" } else { "Source link copied" }, cx);
        self.menu = None;
    }

    /// The area marked with Select an area, while it's shown: its page
    /// (1-based) and rectangle in PDF points.
    pub fn marked_area(&self) -> Option<(u32, [f64; 4])> {
        self.area.as_ref().and_then(|area| Some((area.page, area.rect?)))
    }

    /// The text inside the marked area, from the text index: the items
    /// whose middle is in it, in reading order. Empty until the page is
    /// indexed, or for a figure.
    pub fn marked_area_text(&self) -> String {
        let Some((page, rect)) = self.marked_area() else { return String::new() };
        let Some(text) = self.text_index().and_then(|index| index.page(page as usize - 1)) else { return String::new() };
        text_in_rect(&text, rect)
    }

    /// The marked area drawn as a PNG at 2 pixels a point (capped at 2400
    /// pixels a side), on white, off the UI thread; for chat.
    pub fn marked_area_picture(&self, cx: &App) -> Option<Task<Option<Vec<u8>>>> {
        let (page, rect) = self.marked_area()?;
        let doc = self.doc.as_ref()?;
        let page_box = *doc.boxes.get(page as usize - 1)?;
        let bytes = doc.bytes.clone();
        let rotation = self.rotation as i32;
        Some(cx.background_spawn(async move {
            let (w, h) = ((rect[2] - rect[0]).abs(), (rect[3] - rect[1]).abs());
            let scale = 2f64.min(2400. / w.max(h).max(1.));
            let (t, _, _) = engine::viewport(page_box.view, page_box.rotate + rotation, scale);
            let (x1, y1) = engine::apply(&t, rect[0], rect[1]);
            let (x2, y2) = engine::apply(&t, rect[2], rect[3]);
            let (left, top) = (x1.min(x2).floor(), y1.min(y2).floor());
            let (width, height) = (((x1.max(x2)).ceil() - left) as u32, ((y1.max(y2)).ceil() - top) as u32);
            if width == 0 || height == 0 {
                return None;
            }
            let document = engine::open(bytes).ok()?;
            let mut pixels = vec![0u8; width as usize * height as usize * 4];
            document.render(page as usize - 1, engine::translate(t, -left, -top), width, height, &mut pixels).ok()?;
            // Drawn on white, so every pixel is opaque: premultiplied is straight.
            image_cache::decode::encode_png(&image_cache::Bitmap { width, height, bgra: pixels }).ok()
        }))
    }

    pub fn link_label(&self) -> &'static str {
        if self.area.is_some() {
            "Copy link to area"
        } else if !self.passages.is_empty() {
            "Copy link to selection"
        } else {
            "Copy link to page"
        }
    }

    pub fn show_feedback(&mut self, message: &str, cx: &mut Context<Self>) {
        self.feedback = Some((message.to_owned().into(), Instant::now()));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(2500)).await;
            let _ = this.update(cx, |this, cx| {
                if this.feedback.as_ref().is_some_and(|(_, at)| at.elapsed() >= Duration::from_millis(2400)) {
                    this.feedback = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // Areas (`beginRectangle`).

    /// Whether Select an area waits for a box to be dragged.
    pub fn marking_area(&self) -> bool {
        self.rect_mode
    }

    /// Drops the marked area (once it went to the chat or the clipboard).
    pub fn clear_marked_area(&mut self, cx: &mut Context<Self>) {
        self.bar = false;
        self.clear_area(cx);
    }

    pub fn toggle_rect_mode(&mut self, cx: &mut Context<Self>) {
        self.rect_mode = !self.rect_mode;
        self.set_selection(None, cx);
        cx.notify();
        self.canvas.update(cx, |_, cx| cx.notify());
    }

    fn clear_area(&mut self, cx: &mut Context<Self>) {
        self.area = None;
        self.rect_mode = false;
        self.source = None;
        if let Some(Drag::Area { .. }) = self.drag {
            self.drag = None;
        }
        cx.notify();
        self.canvas.update(cx, |_, cx| cx.notify());
    }

    // Search.

    pub fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.open = true;
        self.search_input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    pub fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.open = false;
        self.search_input.update(cx, |input, cx| input.set_value("", window, cx));
        self.find(String::new(), cx);
        self.focus(window, cx);
        cx.notify();
    }

    /// A new query: every page's text is asked for, the visible pages
    /// first, and matched as it arrives (`find`).
    pub fn find(&mut self, query: String, cx: &mut Context<Self>) {
        if query == self.search.query {
            return;
        }
        let folded = text::search_query(&query);
        self.search.query = query;
        self.search.folded = folded;
        self.search.matches.clear();
        self.search.searched.clear();
        self.search.current = None;
        self.search.reveal = true;
        if let Some(model) = self.doc.as_ref().and_then(|doc| doc.model.as_ref()) {
            model.cancel(priority::SEARCH);
        }
        self.requested.retain(|_, asked| *asked != priority::SEARCH);
        let generation = self.search.generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        self.search.started = Some(Instant::now());
        self.search.first_hit_ms = None;
        self.search.done_ms = None;
        let index = self.doc.as_ref().and_then(|doc| doc.index.clone());
        if let Some(index) = index.filter(|_| !self.search.folded.is_empty()) {
            self.search_index(index, generation, cx);
        } else if !self.search.folded.is_empty() {
            let count = self.page_count();
            let current = self.page.saturating_sub(1);
            for offset in 0..count {
                let page = (current + offset) % count;
                if self.texts.contains_key(&page) {
                    self.search_page(page);
                } else {
                    self.request(Request::Text(page), priority::SEARCH);
                }
            }
        }
        cx.notify();
        self.canvas.update(cx, |_, cx| cx.notify());
    }

    /// Searches the text index on a thread of its own, from the current
    /// page on, sending each page's matches back as they're found (the
    /// first at once, then batches at most 50 ms apart).
    fn search_index(&mut self, index: textindex::TextIndex, generation: u64, cx: &mut Context<Self>) {
        use std::sync::atomic::Ordering;
        let count = self.page_count();
        let current = self.page.saturating_sub(1);
        index.prioritize(current);
        let reader = index.reader();
        let query = self.search.folded.clone();
        let live = self.search.generation.clone();
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<Vec<(usize, Vec<Vec<(usize, u32, u32)>>)>>();
        let _ = std::thread::Builder::new().name("pdf-search".into()).spawn(move || {
            let cancelled = || live.load(Ordering::SeqCst) != generation;
            let mut batch = Vec::new();
            let mut flushed = Instant::now();
            let mut found_any = false;
            for offset in 0..count {
                let page = (current + offset) % count;
                if cancelled() {
                    return;
                }
                let waited = Instant::now();
                let ready = reader.wait(page, &cancelled);
                if waited.elapsed() > Duration::from_millis(100) {
                    log::debug!("pdf: search: waited {:.0} ms for page {}", waited.elapsed().as_secs_f64() * 1000., page + 1);
                }
                let found = if ready {
                    reader.page(page).map(|text| text::find(&text::search_text(&text.items), &query)).unwrap_or_default()
                } else {
                    Vec::new()
                };
                let hit = !found.is_empty();
                if hit && !found_any {
                    log::debug!("pdf: search: first hit on page {} after {offset} pages", page + 1);
                }
                batch.push((page, found));
                if (hit && !found_any) || flushed.elapsed() > Duration::from_millis(50) {
                    found_any |= hit;
                    flushed = Instant::now();
                    if tx.unbounded_send(std::mem::take(&mut batch)).is_err() {
                        return;
                    }
                }
            }
            let _ = tx.unbounded_send(batch);
        });
        cx.spawn(async move |this, cx| {
            while let Some(batch) = rx.next().await {
                let alive = this.update(cx, |this, cx| {
                    if this.search.generation.load(Ordering::SeqCst) == generation {
                        this.search_results(batch, count, cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn search_results(&mut self, batch: Vec<(usize, Vec<Vec<(usize, u32, u32)>>)>, count: usize, cx: &mut Context<Self>) {
        let elapsed = || self.search.started.map(|at| at.elapsed().as_secs_f64() * 1000.);
        for (page, found) in batch {
            self.search.searched.insert(page);
            if found.is_empty() {
                continue;
            }
            if self.search.first_hit_ms.is_none() {
                self.search.first_hit_ms = elapsed();
            }
            // Pages arrive in order from the current one: the first match
            // is the one to select.
            if self.search.current.is_none() {
                self.search.current = Some((page, 0));
                self.search.reveal = true;
            }
            self.search.matches.insert(page, found);
        }
        if self.search.searched.len() >= count && self.search.done_ms.is_none() {
            self.search.done_ms = elapsed();
        }
        cx.notify();
        self.canvas.update(cx, |_, cx| cx.notify());
    }

    fn search_page(&mut self, page: usize) {
        let Some(text) = self.texts.get(&page) else { return };
        let found = text::find(&text::search_text(&text.items), &self.search.folded);
        self.search.searched.insert(page);
        if !found.is_empty() {
            self.search.matches.insert(page, found);
        }
        // The first match from the current page on is selected.
        if self.search.current.is_none() {
            let count = self.page_count();
            let start = self.page.saturating_sub(1);
            for offset in 0..count {
                let p = (start + offset) % count;
                if !self.search.searched.contains(&p) {
                    break;
                }
                if self.search.matches.get(&p).is_some_and(|m| !m.is_empty()) {
                    self.search.current = Some((p, 0));
                    break;
                }
            }
        }
    }

    /// Enter and Shift-Enter, the arrows: the next or previous match.
    pub fn find_again(&mut self, previous: bool, cx: &mut Context<Self>) {
        let mut pages: Vec<usize> = self.search.matches.keys().copied().collect();
        pages.sort_unstable();
        if pages.is_empty() {
            return;
        }
        let next = match self.search.current {
            None => Some((pages[0], 0)),
            Some((page, index)) => {
                let count = self.search.matches[&page].len();
                if previous {
                    if index > 0 {
                        Some((page, index - 1))
                    } else {
                        let at = pages.iter().position(|p| *p == page).unwrap_or(0);
                        let p = pages[(at + pages.len() - 1) % pages.len()];
                        Some((p, self.search.matches[&p].len() - 1))
                    }
                } else if index + 1 < count {
                    Some((page, index + 1))
                } else {
                    let at = pages.iter().position(|p| *p == page).unwrap_or(0);
                    Some((pages[(at + 1) % pages.len()], 0))
                }
            }
        };
        self.search.current = next;
        self.search.reveal = true;
        cx.notify();
        self.canvas.update(cx, |_, cx| cx.notify());
    }

    // Links and destinations.

    /// `linkService.goToDestination`, then `scrollPageIntoView`.
    pub fn go_to_destination(&mut self, dest: &model::Destination, cx: &mut Context<Self>) {
        let from = self.here();
        self.show_destination(dest, cx);
        self.record_jump(from, cx);
    }

    fn show_destination(&mut self, dest: &model::Destination, cx: &mut Context<Self>) {
        let index = dest.page as usize - 1;
        if index >= self.page_count() {
            return;
        }
        let args = &dest.args;
        let arg = |i: usize| args.get(i).copied().flatten();
        let (page_w, page_h) = self.doc.as_ref().and_then(|d| d.boxes.get(index)).map_or((612., 792.), |b| {
            let rotated = (b.rotate + self.rotation as i32).rem_euclid(180) == 90;
            let (w, h) = (b.view[2] - b.view[0], b.view[3] - b.view[1]);
            if rotated { (h, w) } else { (w, h) }
        });
        let (mut x, mut y, mut zoom): (f64, f64, Option<String>) = (0., 0., None);
        match dest.kind.as_deref() {
            Some("XYZ") => {
                x = arg(0).unwrap_or(0.);
                y = arg(1).unwrap_or(page_h);
                zoom = arg(2).filter(|z| *z > 0.).map(note_model::frontmatter::js_number);
            }
            Some("Fit" | "FitB") => zoom = Some("page-fit".into()),
            Some("FitH" | "FitBH") => {
                y = arg(0).filter(|v| *v >= 0.).unwrap_or(page_h);
                zoom = Some("page-width".into());
            }
            Some("FitV" | "FitBV") => {
                x = arg(0).unwrap_or(0.);
                zoom = Some("page-height".into());
            }
            Some("FitR") => {
                x = arg(0).unwrap_or(0.);
                y = arg(1).unwrap_or(0.);
                let (w, h) = (arg(2).unwrap_or(x) - x, arg(3).unwrap_or(y) - y);
                let scale = ((self.viewport.0 - 40.) / w / CSS_PER_POINT).abs().min(((self.viewport.1 - 5.) / h / CSS_PER_POINT).abs());
                if scale.is_finite() && scale > 0. {
                    zoom = Some(note_model::frontmatter::js_number(scale));
                }
                y += h;
            }
            _ => {}
        }
        let _ = page_w;
        if let Some(zoom) = &zoom
            && zoom != &self.zoom
        {
            self.zoom = zoom.clone();
            self.layout_key = None;
            self.relayout();
            self.zoom_settled(cx);
        }
        if zoom.as_deref() == Some("page-fit") && arg(2).is_none() {
            self.go(dest.page as usize, cx);
            return;
        }
        if self.scroll_mode == ScrollMode::Page {
            self.page = dest.page as usize;
            self.layout_key = None;
            self.relayout();
        }
        self.scroll_to_point(index, x, y, false);
        self.update_current_page(cx);
        self.canvas.update(cx, |_, cx| cx.notify());
    }

    /// A clicked link annotation.
    fn follow(&mut self, link: &Link, cx: &mut Context<Self>) {
        if let Some(url) = &link.url {
            if url.starts_with("http:") || url.starts_with("https:") || url.starts_with("mailto:") {
                self.last_url = Some(url.clone());
                cx.emit(PdfPaneEvent::OpenUrl(url.clone()));
            }
        } else if let Some(dest) = &link.dest {
            let dest = dest.clone();
            self.go_to_destination(&dest, cx);
        } else if let Some(action) = &link.action {
            match action.as_str() {
                "NextPage" => self.go(self.page + 1, cx),
                "PrevPage" => self.go(self.page.saturating_sub(1), cx),
                "FirstPage" => self.go(1, cx),
                "LastPage" => self.go(self.page_count(), cx),
                "GoBack" => cx.emit(PdfPaneEvent::Navigate(-1)),
                "GoForward" => cx.emit(PdfPaneEvent::Navigate(1)),
                _ => {}
            }
        }
    }

    // Measurements for the off-screen check.

    pub fn cache_bytes(&self) -> (usize, usize) {
        self.cache.bytes()
    }

    pub fn render_idle(&self) -> bool {
        self.doc.as_ref().is_none_or(|doc| doc.render.idle())
    }

    pub fn take_render_times(&self) -> Vec<f64> {
        self.doc.as_ref().map_or_else(Vec::new, |doc| doc.render.take_times())
    }

    pub fn canvas(&self) -> &Entity<PdfCanvas> {
        &self.canvas
    }

    // Queries for the off-screen check (`check`).

    pub fn has_text(&self, page: usize) -> bool {
        self.texts.get(&page).is_some_and(|t| !t.items.is_empty())
    }

    pub fn links_for_test(&self, page: usize) -> Vec<(Option<String>, [f64; 4])> {
        self.links.get(&page).map(|l| l.iter().map(|l| (l.url.clone(), l.rect)).collect()).unwrap_or_default()
    }

    pub fn has_links(&self, page: usize) -> bool {
        self.links.contains_key(&page)
    }

    pub fn failure(&self) -> Option<String> {
        match &self.status {
            Status::Failed(message) => Some(message.clone()),
            _ => None,
        }
    }

    /// The reading area's centre, in window coordinates.
    pub fn reading_center(&self) -> Point<Pixels> {
        point(self.origin.x + px((self.viewport.0 / 2.) as f32), self.origin.y + px((self.viewport.1 / 2.) as f32))
    }

    /// The text index's pages done and pages, and how it finished.
    pub fn index_state(&self) -> Option<((usize, usize), Option<(Duration, bool)>)> {
        Some((self.doc.as_ref()?.index.as_ref()?.progress(), self.timing.index))
    }

    /// The search's first hit and end, in ms after the query.
    pub fn search_times(&self) -> (Option<f64>, Option<f64>) {
        (self.search.first_hit_ms, self.search.done_ms)
    }

    pub fn search_open(&self) -> bool {
        self.search.open
    }

    /// The selected match's number and the total (`n / m`).
    pub fn search_counts(&self) -> (usize, usize) {
        (self.search.number(), self.search.total())
    }

    pub fn outline_titles(&self) -> Vec<String> {
        match &self.outline {
            Some(Ok(items)) => items.iter().map(|i| i.title.clone()).collect(),
            _ => Vec::new(),
        }
    }

    pub fn follow_outline_for_test(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(Ok(items)) = &self.outline
            && let Some(dest) = items.get(index).and_then(|i| i.dest.clone())
        {
            self.go_to_destination(&dest, cx);
        }
    }

    pub fn select_for_test(&mut self, page: usize, item: usize, from: u32, to: u32, cx: &mut Context<Self>) {
        self.set_selection(Some((TextPos { page, item, offset: from }, TextPos { page, item, offset: to })), cx);
    }

    /// The note-backed locations painted on page `page` (1-based).
    pub fn highlight_locations(&self, page: usize) -> Vec<Location> {
        self.highlights.get(&page).cloned().unwrap_or_default()
    }

    pub fn thumbnails_ready(&self, count: usize) -> bool {
        let width = (render::PREVIEW_WIDTH * self.dpr).round() as u32;
        (0..count.min(self.page_count())).all(|page| {
            self.cache.has_preview(&render::PreviewKey { page: page as u32, rotation: self.rotation, dark: self.prefs.dark, width })
        })
    }

    pub fn set_search_for_test(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search_input.update(cx, |input, cx| input.set_value(query.to_owned(), window, cx));
        self.find(query.to_owned(), cx);
    }

    pub fn clear_selection_for_test(&mut self, cx: &mut Context<Self>) {
        self.set_selection(None, cx);
    }

    pub fn rotation_for_test(&self) -> u16 {
        self.rotation
    }

    pub fn viewport_for_test(&self) -> (f64, f64) {
        self.viewport
    }

    pub fn scroll_for_test(&self) -> (f64, f64) {
        self.scroll
    }

    pub fn page_rects_for_test(&self) -> Vec<layout::Rect> {
        self.layout.pages.iter().flatten().copied().collect()
    }

    pub fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    /// Whether the selection bar is up (and pointing at something).
    pub fn selection_bar_open(&self) -> bool {
        self.bar && self.overlay_anchor.is_some()
    }

    /// The page balloon's page and whether the history balloon showed, as
    /// the pane last drew them.
    pub fn balloons_drawn(&self) -> (usize, bool) {
        self.balloons_drawn
    }

    /// What the last render of the pane drew over the page.
    pub fn floating_drawn(&self) -> Option<&'static str> {
        self.floating_drawn
    }

    /// The highlight whose editor is open.
    pub fn editor_location(&self) -> Option<Location> {
        self.editor.clone().filter(|_| self.overlay_anchor.is_some())
    }

    /// The page balloon's field is open.
    /// Whether the sidebar shows the outline (⇥ in Vim mode).
    pub fn outline_shown_for_test(&self) -> bool {
        self.prefs.sidebar && self.prefs.sidebar_mode == SidebarMode::Outline
    }

    pub fn page_entry_open(&self) -> bool {
        self.page_entry
    }

    /// The zoom balloon is showing.
    pub fn zoom_balloon(&self) -> bool {
        self.zoom_shown.is_some()
    }

    /// The zoom trace as it would be saved (`trace`).
    pub fn trace_text(&self) -> String {
        self.trace.lines()
    }

    /// The page the Back balloon returns to.
    pub fn back_page(&self) -> Option<usize> {
        self.nav_back.last().map(|spot| spot.page)
    }

    /// The middle of the sidebar's resize edge, in window coordinates.
    pub fn sidebar_edge(&self) -> Point<Pixels> {
        let bounds = self.bounds.get();
        point(self.origin.x - px(1.), bounds.origin.y + bounds.size.height / 2.)
    }

    pub fn sidebar_width(&self) -> f64 {
        self.prefs.sidebar_width
    }

    /// For the columns check, on page `page` (0-based): the right-most
    /// block of at least six lines; the window point of its first line's
    /// start; a point in the margin just right of it, level with the gap
    /// between its second and third lines; its items; and the tuple of its
    /// fourth to sixth lines, to highlight.
    pub fn column_probe_for_test(
        &mut self,
        page: usize,
        window: &mut Window,
    ) -> Option<(Point<Pixels>, Point<Pixels>, Vec<usize>, links::Selection)> {
        let geometry = self.page_geometry(page, window)?;
        let text = self.texts.get(&page)?.clone();
        let block = geometry.blocks.iter().filter(|b| b.lines.len() >= 6).max_by(|a, b| a.rect[0].total_cmp(&b.rect[0]))?;
        let lines = &geometry.lines[block.lines.clone()];
        let first = *lines[0].items.first()?;
        let start = self.text_point_for_test(page, first, 0, window)?;
        let (a, b) = (lines[1].rect, lines[2].rect);
        let gap = [block.rect[0] + block.rect[2] + 4., (a[1] + a[3] + b[1]) / 2., 0.01, 0.01];
        let to = self.unit_rect_to_window(page, gap)?.origin;
        let items = lines.iter().flat_map(|l| l.items.iter().copied()).collect();
        let (from, last) = (*lines[3].items.first()?, *lines[5].items.last()?);
        Some((start, to, items, [from as u32, 0, last as u32, text.items[last].units]))
    }

    /// The window point of a text offset (the start of its glyph, at the
    /// middle of the line).
    /// A window point `dx`, `dy` CSS pixels into a page's top-left, for checks.
    pub fn page_point_for_test(&self, page: usize, dx: f64, dy: f64) -> Option<Point<Pixels>> {
        let rect = (*self.layout.pages.get(page)?)?;
        Some(self.content_to_window(rect.x + dx, rect.y + dy, 0., 0.).origin)
    }

    pub fn text_point_for_test(&mut self, page: usize, item: usize, offset: u32, window: &mut Window) -> Option<Point<Pixels>> {
        let geometry = self.page_geometry(page, window)?;
        let b = geometry.boxes.get(item)?.as_ref()?;
        let r = b.range_rect(offset, offset);
        let bounds = self.unit_rect_to_window(page, [r[0], r[1], 0.01, r[3]])?;
        Some(point(bounds.origin.x, bounds.origin.y + bounds.size.height / 2.))
    }
}

/// What the opener reads off the UI thread.
struct Loaded {
    bytes: Arc<bytes::PdfBytes>,
    document: Arc<dyn engine::Document>,
    boxes: Arc<Vec<PageBox>>,
    boxes_exact: bool,
    stamp: Option<(std::time::SystemTime, u64)>,
}

/// `readPdf`'s checks (a visible `.pdf` inside the vault, no links, a
/// regular file within the size limit), then the rasterizer and every
/// page's box.
fn load(vault: &Path, relative: &str, first_page: usize) -> Result<Loaded, String> {
    if !relative.to_ascii_lowercase().ends_with(".pdf") || relative.split('/').any(|part| part.starts_with('.') || part == "node_modules") {
        return Err("Choose a PDF inside this vault.".into());
    }
    let mut path = vault.to_path_buf();
    for part in relative.split('/') {
        if part.is_empty() || part == ".." {
            return Err("Choose a PDF inside this vault.".into());
        }
        path.push(part);
        if std::fs::symlink_metadata(&path).map_err(|_| "This PDF could not be found.".to_owned())?.file_type().is_symlink() {
            return Err("Choose a PDF inside this vault.".into());
        }
    }
    let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
    // Electron's viewer reads up to 128 MB into memory; this one draws from
    // the bytes in place, so it takes larger files (the PDF.js model still
    // keeps a copy).
    if !meta.is_file() || meta.len() > 1024 * 1024 * 1024 {
        return Err("The PDF viewer supports files up to 1 GB.".into());
    }
    let started = Instant::now();
    let bytes = Arc::new(bytes::PdfBytes::load(&path).map_err(|e| e.to_string())?);
    let read = started.elapsed();
    let document = engine::open(bytes.clone()).map_err(|error| match error {
        engine::OpenError::Password => "This PDF is password protected. Open an unlocked copy to read it here.".to_owned(),
        engine::OpenError::Invalid(message) => message,
    })?;
    let parsed = started.elapsed();
    // The boxes up to the page to show (its place depends on them); the
    // rest follow off the UI thread (`opened`).
    let count = document.page_count();
    let known = (first_page + 2).min(count).max(1);
    let mut boxes: Vec<PageBox> = (0..known).map(|index| document.page_box(index)).collect();
    let fill = boxes[0];
    boxes.resize(count, fill);
    let boxes_exact = known == count;
    let boxes = Arc::new(boxes);
    log::info!(
        "pdf: load: {} {:.1} ms, open {:.1} ms, {known} page boxes {:.1} ms",
        if bytes.is_mapped() { "mapped" } else { "read" },
        read.as_secs_f64() * 1000.,
        (parsed - read).as_secs_f64() * 1000.,
        (started.elapsed() - parsed).as_secs_f64() * 1000.
    );
    let stamp = Some((meta.modified().unwrap_or(std::time::UNIX_EPOCH), meta.len()));
    Ok(Loaded { bytes, document, boxes, boxes_exact, stamp })
}

/// The text of `page` inside `rect` (PDF points): items whose middle is in
/// it, a line break after each line's end.
fn text_in_rect(page: &PageText, rect: [f64; 4]) -> String {
    let (x0, x1) = (rect[0].min(rect[2]), rect[0].max(rect[2]));
    let (y0, y1) = (rect[1].min(rect[3]), rect[1].max(rect[3]));
    let mut out = String::new();
    for item in &page.items {
        let (x, y) = (item.transform[4] + item.width / 2., item.transform[5] + item.height / 2.);
        if x < x0 || x > x1 || y < y0 || y > y1 {
            continue;
        }
        out.push_str(&item.text);
        if item.has_eol {
            out.push('\n');
        }
    }
    out.trim().to_owned()
}
