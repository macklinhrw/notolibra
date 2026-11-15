//! The browser pane's engine, behind one small interface: NotolibraEngine,
//! our own Chromium build (docs/research/browser-engine/plan.md), loaded
//! from `NotolibraEngine.framework` (`engine_notolibra`, `engine_sys`). It
//! replaced CEF on October 18, 2026.
//!
//! The pane (`browser_pane`) and the browser features (`ad_block`,
//! `dark_mode`) talk to a page only through [`Page`] and [`PageState`], so a
//! fake engine (or another platform's) can stand in. The engine's handlers
//! record what the page did in its [`PageState`] (shared with the pane,
//! which polls it) and never touch gpui state.

use std::path::Path;
use std::sync::{Arc, Mutex};

/// How often a browser pane checks whether the engine's handlers changed its page.
pub const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(4);

/// Options that affect the engine's command line.
#[derive(Clone, Copy, Default)]
pub struct HostOptions {
    /// A verification run: hidden, rendering while hidden, a mock keychain.
    pub background: bool,
}

/// Starts the engine in the app's process, on gpui's main thread once the
/// application object exists, with its profile in `engine_root`. Registers
/// its shutdown at quit.
pub fn initialize(options: HostOptions, engine_root: &Path, cx: &mut gpui_kit::App) -> anyhow::Result<()> {
    crate::engine_notolibra::initialize(options, engine_root, cx).inspect_err(|error| {
        let _ = UNAVAILABLE.set(format!("{error:#}"));
    })
}

/// Why the engine didn't start (no NotolibraEngine.framework, or one that
/// failed to load), once [`initialize`] has failed. The app runs without
/// it; browser panes show this instead of a page.
static UNAVAILABLE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Why browser panes can't show pages: `Some` when the engine didn't start.
pub fn unavailable() -> Option<&'static str> {
    UNAVAILABLE.get().map(String::as_str)
}

/// Whether pages can be created yet.
pub fn context_ready() -> bool {
    crate::engine_notolibra::context_ready()
}

/// Creates an off-screen page showing `url`, whose frames go to `sink` and
/// whose state goes to `page`. `window_view` is gpui's `NSView` for the
/// window on macOS.
/// The theme's note surface, as the engine shows it wherever a page has
/// nothing to show yet: its views' background, `about:blank` and error
/// pages (native/README.md, Browser engine → Page reveal and background).
/// The pane's own fill beneath the page is the same colour.
static SURFACE: Mutex<Option<[u8; 3]>> = Mutex::new(None);

/// The surface colour new pages get (`None` before the theme is known).
pub fn surface_color() -> Option<[u8; 3]> {
    *SURFACE.lock().unwrap()
}

/// Sets the surface colour, for open pages too (theme changes).
pub fn set_surface_color(rgb: [u8; 3]) {
    {
        let mut surface = SURFACE.lock().unwrap();
        if *surface == Some(rgb) {
            return;
        }
        *surface = Some(rgb);
    }
    for page in open_pages() {
        page.set_surface_color(rgb);
    }
}

pub fn create_page(
    window_view: *mut std::ffi::c_void,
    url: &str,
    page: SharedPage,
    sink: crate::osr::SharedSink,
) -> Option<PageHandle> {
    let handle = crate::engine_notolibra::create_page(window_view, url, page.clone(), sink)?;
    PAGES.lock().unwrap().push(Arc::downgrade(&page));
    let mut state = page.lock().unwrap();
    state.page = Some(handle.clone());
    state.url = url.to_string();
    state.dirty = true;
    Some(handle)
}

/// [`create_page`] for a tab the engine already opened (`OpenedTab::tab`).
pub fn adopt_page(tab: usize, url: &str, page: SharedPage, sink: crate::osr::SharedSink) -> Option<PageHandle> {
    let handle = crate::engine_notolibra::adopt_page(tab, page.clone(), sink)?;
    // The engine made it without the app's surface colour.
    if let Some(rgb) = surface_color() {
        handle.set_surface_color(rgb);
    }
    PAGES.lock().unwrap().push(Arc::downgrade(&page));
    let mut state = page.lock().unwrap();
    state.page = Some(handle.clone());
    state.url = url.to_string();
    state.dirty = true;
    Some(handle)
}

/// A page the engine or the context menu opened in a new tab: the
/// workspace opens it beside its opener.
#[derive(Clone, Debug)]
pub struct OpenedTab {
    pub url: String,
    /// The engine's own tab for it (`window.open`, `target=_blank`), already
    /// adopted (so `window.opener` works); `None` loads `url` afresh.
    pub tab: Option<usize>,
    /// Opens behind the opener (⌘-click, Open Link in New Tab).
    pub background: bool,
}

/// A frame of a page: its engine identifier, URL and whether it's the
/// main frame.
#[derive(Clone, Debug)]
pub struct FrameInfo {
    pub id: String,
    pub url: String,
    pub main: bool,
}

/// A mouse event over the page, in page coordinates (points).
#[derive(Clone, Copy, Debug)]
pub struct MouseInput {
    pub kind: MouseKind,
    pub x: f32,
    pub y: f32,
    pub button: gpui_kit::MouseButton,
    /// The button held during a move, if any.
    pub pressed: Option<gpui_kit::MouseButton>,
    pub click_count: usize,
    pub modifiers: gpui_kit::Modifiers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseKind {
    Move,
    Leave,
    Down,
    Up,
}

/// A wheel or trackpad scroll over the page.
#[derive(Clone, Copy, Debug)]
pub struct WheelInput {
    pub x: f32,
    pub y: f32,
    /// Deltas in points (gpui's sign: positive scrolls toward the start).
    pub delta_x: f32,
    pub delta_y: f32,
    /// Pixel-precise (trackpad) rather than a notched wheel.
    pub precise: bool,
    /// AppKit's (and blink's) phase values: began 1, changed 4, ended 8; 0 none.
    pub phase: i32,
    pub momentum_phase: i32,
    pub modifiers: gpui_kit::Modifiers,
}

/// A trackpad pinch over the page, as Chrome sends it: begin, updates by a
/// scale factor, end.
#[derive(Clone, Copy, Debug)]
pub struct PinchInput {
    pub x: f32,
    pub y: f32,
    pub phase: PinchPhase,
    /// For an update: the factor to scale by (1.1 is 10% larger).
    pub scale: f32,
    pub modifiers: gpui_kit::Modifiers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinchPhase {
    Begin,
    Update,
    End,
}

/// A key event for the page, as AppKit describes it.
#[derive(Clone, Debug)]
pub struct KeyInput {
    pub kind: KeyKind,
    /// `NSEventModifierFlags`.
    pub flags: usize,
    pub key_code: u16,
    /// The first UTF-16 unit of the characters, and of the characters
    /// ignoring modifiers (0 for none).
    pub character: u16,
    pub unmodified: u16,
    /// The whole characters and characters ignoring modifiers.
    pub text: String,
    pub unmodified_text: String,
    /// The app sends this key's text itself (`Page::send_text`, or an input
    /// method's commit), so the key press inserts nothing.
    pub no_char: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyKind {
    Down,
    Up,
    /// A modifier went down or up.
    FlagsChanged,
}

pub mod key_flags {
    pub const SHIFT: usize = 1 << 17;
    pub const CONTROL: usize = 1 << 18;
    pub const OPTION: usize = 1 << 19;
    pub const COMMAND: usize = 1 << 20;
}

/// The page's standard edit commands (⌘C, ⌘V…).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditCommand {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// One page, as the pane and the browser features use it. Calls that may
/// come from other threads say so; the rest run on the main thread.
pub trait Page: Send + Sync {
    fn load_url(&self, url: &str);
    fn go_back(&self);
    fn go_forward(&self);
    fn reload(&self);
    /// Reloads bypassing the cache (⇧⌘R, Vim's `R`).
    fn hard_reload(&self) {
        self.reload();
    }
    /// Stops loading (⌘., Vim's ⌃C).
    fn stop(&self) {}
    /// Runs `script` in the main frame's page world. Any thread.
    fn run_script(&self, script: &str);
    /// Runs `script` in the page world of the frame `id` (`FrameInfo::id`)
    /// names. Any thread.
    fn run_script_in_frame(&self, id: &str, script: &str);
    /// The page's frames, main frame first.
    fn frames(&self) -> Vec<FrameInfo>;
    /// The page's size or scale in its sink changed.
    fn resized(&self);
    /// The display's scale changed.
    fn screen_info_changed(&self);
    fn set_focus(&self, focused: bool);
    fn send_mouse(&self, event: &MouseInput);
    fn send_wheel(&self, event: &WheelInput);
    /// A trackpad pinch: the page zooms as in Chrome.
    fn send_pinch(&self, _event: &PinchInput) {}
    fn send_key(&self, event: &KeyInput);
    fn edit(&self, command: EditCommand);
    /// Closes the page for good.
    fn close(&self);
    /// Whether the page still exists in the engine.
    fn is_valid(&self) -> bool;

    /// Whether the app's input method handling should drive this page
    /// (`ime_*`).
    fn supports_ime(&self) -> bool {
        false
    }
    /// Typed text, as the key presses' characters (keypress and input events).
    fn send_text(&self, _text: &str) {}
    /// Marked text from the input method, with its selection (UTF-16
    /// offsets) and the range it replaces (None: the current composition or
    /// selection).
    fn ime_set_composition(&self, _text: &str, _selection: std::ops::Range<usize>, _replace: Option<std::ops::Range<usize>>) {}
    fn ime_commit(&self, _text: &str, _replace: Option<std::ops::Range<usize>>) {}
    fn ime_finish(&self) {}
    fn ime_cancel(&self) {}
    /// The caret's rectangle in the page (points), for the input method's
    /// candidate window.
    fn ime_caret_rect(&self) -> Option<(f32, f32, f32, f32)> {
        None
    }
    /// The page's zoom factor (1.0 = 100%).
    fn zoom(&self) -> f64 {
        1.0
    }
    fn set_zoom(&self, _factor: f64) {}
    /// The app's surface colour (`surface_color`) changed.
    fn set_surface_color(&self, _rgb: [u8; 3]) {}
    /// Finds `text` in the page (`next`: the following match); results
    /// arrive in `PageState::find`.
    fn find(&self, _text: &str, _forward: bool, _next: bool) {}
    fn stop_finding(&self) {}
    /// Runs `script` in the main frame's isolated app world (the page's
    /// DOM, none of its scripts or their globals) and gives its result, as
    /// JSON, to `done` on the main thread. Main thread.
    fn evaluate(&self, _script: &str, done: EvalDone) {
        done(Err("This page can't run the app's scripts.".into()));
    }
    /// [`Page::evaluate`] in the frame `id` (`FrameInfo::id`) names, its own
    /// isolated app world: child frames too, cross-origin ones included. A
    /// script's promise isn't awaited (its completion value is the result).
    /// Main thread.
    fn evaluate_in_frame(&self, _id: &str, _script: &str, done: EvalDone) {
        done(Err("This page can't run the app's scripts in its frames.".into()));
    }
    /// Mutes or unmutes everything the page plays, where the page can't
    /// undo it (the engine's tab mute). Returns false when the engine can't.
    fn set_audio_muted(&self, _muted: bool) -> bool {
        false
    }
    /// Whether the page makes sound now, whatever plays it; `None` when
    /// the engine can't say.
    fn audible(&self) -> Option<bool> {
        None
    }
    /// Pauses or resumes the page's media session. Returns false when the engine can't.
    fn media_control(&self, _pause: bool) -> bool {
        false
    }
}

/// What `Page::evaluate` hands back: the script's result as JSON, or why
/// there is none.
pub type EvalDone = Box<dyn FnOnce(Result<String, String>) + Send>;

/// An entry of a menu the page asked for (`<select>` lists and context menus).
#[derive(Clone, Debug)]
pub struct MenuEntry {
    /// The answer for this entry (a `<select>`'s index, a context menu's command).
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    pub checked: bool,
    pub kind: MenuEntryKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuEntryKind {
    Command,
    /// A `<select>`'s `<optgroup>` heading.
    Group,
    Separator,
}

/// Interface the page asks the app to draw (plan.md §2.6), besides
/// JavaScript dialogs. Each is answered exactly once; dropping it unanswered
/// declines it.
pub enum PageRequestKind {
    /// A `<select>`'s list, below `anchor` (x, y, width, height in page points).
    Select { anchor: (f32, f32, f32, f32), entries: Vec<MenuEntry>, selected: i32, answer: Answer<Option<i32>> },
    /// The page's context menu at a point. `link` and `media` are what was
    /// under the pointer; commands the engine doesn't carry out (opening in
    /// a new tab) are the app's.
    ContextMenu { at: (f32, f32), entries: Vec<MenuEntry>, link: String, media: String, answer: Answer<Option<i32>> },
    /// Camera, microphone, notifications and the like, for `origin`.
    Permission { origin: String, what: String, answer: Answer<(bool, bool)> },
    /// HTTP sign-in for `origin`'s `realm`: a user name and password.
    Auth { origin: String, realm: String, answer: Answer<Option<(String, String)>> },
    /// A certificate error on the page `url`; `can_proceed` is false under HSTS.
    Certificate { url: String, error: String, can_proceed: bool, answer: Answer<bool> },
    /// Files for an `<input type=file>` (or a folder, or where to save).
    FileChooser { mode: FileMode, accept: String, default_name: String, answer: Answer<Vec<std::path::PathBuf>> },
    /// A download: where to save `file_name`, or None to refuse it.
    Download { file_name: String, url: String, total: Option<u64>, answer: Answer<Option<std::path::PathBuf>> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileMode {
    Open,
    OpenMultiple,
    Folder,
    Save,
}

/// A request's one-time answer.
pub struct Answer<T>(Option<Box<dyn FnOnce(Option<T>) + Send>>);

impl<T> Answer<T> {
    pub fn new(f: impl FnOnce(Option<T>) + Send + 'static) -> Self {
        Answer(Some(Box::new(f)))
    }

    /// Answers (None: declined). Later calls do nothing.
    pub fn send(&mut self, value: Option<T>) {
        if let Some(f) = self.0.take() {
            f(value);
        }
    }
}

impl<T> Drop for Answer<T> {
    fn drop(&mut self) {
        if let Some(f) = self.0.take() {
            f(None);
        }
    }
}

pub struct PageRequest {
    /// The engine's request id, for withdrawing it.
    pub id: u64,
    pub kind: PageRequestKind,
}

/// A download the user accepted, as the engine reports it.
#[derive(Clone, Debug, PartialEq)]
pub struct DownloadStatus {
    pub id: u64,
    pub path: std::path::PathBuf,
    pub received: u64,
    pub total: Option<u64>,
    pub state: DownloadState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadState {
    InProgress,
    Complete,
    Cancelled,
    Interrupted,
}

pub type PageHandle = Arc<dyn Page>;

/// A JavaScript dialog waiting for the user, drawn by gpui.
pub struct PendingDialog {
    pub kind: DialogKind,
    pub message: String,
    pub default_text: String,
    pub origin: String,
    /// The engine's request, for withdrawing a dialog it cancelled.
    pub request: Option<u64>,
    answer: Box<dyn FnOnce(bool, Option<&str>) + Send>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogKind {
    Alert,
    Confirm,
    Prompt,
}

impl PendingDialog {
    pub fn new(
        kind: DialogKind,
        message: String,
        default_text: String,
        origin: String,
        request: Option<u64>,
        answer: impl FnOnce(bool, Option<&str>) + Send + 'static,
    ) -> Self {
        PendingDialog { kind, message, default_text, origin, request, answer: Box::new(answer) }
    }

    pub fn answer(self, accepted: bool, text: Option<&str>) {
        (self.answer)(accepted, text);
    }
}

/// What a browser pane shows about its page, updated by the engine's handlers.
#[derive(Default)]
pub struct PageState {
    pub page: Option<PageHandle>,
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub dialogs: Vec<PendingDialog>,
    /// The page's vertical scroll position, reported by `SCROLL_SCRIPT`.
    pub scroll: Option<ScrollMetrics>,
    /// The document's own background colour (the root's, else the body's;
    /// white when neither sets one), reported by `SCROLL_SCRIPT`: what the
    /// pane shows where a resized page hasn't drawn yet.
    pub page_background: Option<[u8; 3]>,
    /// The cursor Chromium wants over the page.
    pub cursor: Option<gpui_kit::CursorStyle>,
    /// The page's native surface's cursor, which GPUI shows while the
    /// pointer is over the page (`WindowComposition::cursor_cell`): set with
    /// [`PageState::cursor`] whenever Chromium reports one.
    pub cursor_cell: Option<std::sync::Arc<std::sync::Mutex<Option<gpui_kit::CursorStyle>>>>,
    /// Requests the ad blocker cancelled since the page started loading.
    pub blocked: u32,
    /// What dark mode for web pages did on the page (`dark_mode`).
    pub dark: crate::dark_mode::PageStatus,
    /// What explainers asked of the app (`EXPLAINER_MESSAGE`): JSON with
    /// `page` and `link` (a wiki link's target) or `quiz` (a skill).
    pub explainer_requests: Vec<String>,
    /// What verification runs' probes reported (`TEST_MESSAGE`).
    pub test_reports: Vec<String>,
    /// The page has painted content (its first contentful paint, or it
    /// finished loading): until then the pane shows the theme's surface,
    /// not Chromium's white empty page.
    pub painted: bool,
    /// Since the main frame committed a new document whose first paint the
    /// engine hasn't reported yet: blank white frames meanwhile are held
    /// back (`engine_notolibra::on_frame`).
    pub awaiting_paint: Option<std::time::Instant>,
    /// Set by handlers; the pane clears it after redrawing.
    pub dirty: bool,
    /// Mouse buttons pressed on the page and not yet released, as the
    /// window's composition sees them (it keeps the pointer on the page until
    /// they're released).
    pub pointer_down: Vec<gpui_kit::MouseButton>,
    /// The pointer is over the page (its last pointer event was a move, not
    /// a leave): the engine's cursor changes then apply at once.
    pub pointer_inside: bool,
    /// Where the real pointer last moved over the page, in page coordinates
    /// (a hint's click puts the page's pointer back there after).
    pub pointer_at: Option<(f32, f32)>,
    /// A trackpad pinch the page has been told began and not yet ended.
    pub pinching: bool,
    /// Interface the page asked for, oldest first (`PageRequestKind`).
    pub requests: Vec<PageRequest>,
    /// Requests the engine withdrew while the pane may be showing them.
    pub withdrawn: Vec<u64>,
    /// Pages to open in new tabs, oldest first.
    pub opened: Vec<OpenedTab>,
    /// The focused element takes text (input methods apply).
    pub text_input: bool,
    /// The focused element takes typed keys: a text field, password fields
    /// included, or editable content. Vim mode's insert is decided by it
    /// (docs/keymaps.md → Web pages in Vim mode).
    pub editable: bool,
    /// The tooltip under the pointer.
    pub tooltip: Option<String>,
    /// The page's icon (PNG).
    pub favicon: Option<std::sync::Arc<Vec<u8>>>,
    /// Downloads started from this page.
    pub downloads: Vec<DownloadStatus>,
    /// Find in page: the active match (from 1) and the number of matches.
    pub find: Option<(i32, i32)>,
    /// The icon's own address, when the engine gave one.
    pub favicon_url: String,
    /// The main frame's navigations since the pane last looked, oldest
    /// first, for history (`browsing::recorder`); at most `MAX_NAVIGATIONS`.
    pub navigations: Vec<browser_data::tracker::NavigationEvent>,
    /// The main frame's renderer went away (crashed, killed, out of
    /// memory) and no document has painted since: the pane shows its
    /// crashed page over the page's last frame, until a reload or another
    /// navigation paints.
    pub crashed: Option<RendererGone>,
    /// The PDF the main frame shows: the engine committed its own document
    /// at the PDF's address and saved the PDF (`WebPdf`); the pane shows it
    /// in its PDF view (native/README.md, Browser engine → PDFs).
    pub pdf: Option<WebPdf>,
    /// PDFs the engine is saving or saved for this page, newest last, for
    /// the one whose document commits.
    pub pdf_files: Vec<WebPdf>,
    /// The PDF whose document is committing (the engine reports it just
    /// before the commit's load event).
    pub pdf_committing: Option<u64>,
    /// Another document committed while a PDF showed: the PDF view stays
    /// until that document paints, so the page never shows the PDF's empty
    /// document or a blank frame meanwhile.
    pub pdf_leaving: Option<std::time::Instant>,
    /// The page's media, as `AUDIO_SCRIPT` reports it (the ribbon's Audio panel).
    pub audio: PageAudio,
}

/// What a page's `<audio>` and `<video>` elements are doing, frame by frame
/// (`AUDIO_SCRIPT`), and what the Audio panel did to the page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageAudio {
    /// Frame id → (playing, playing with sound, paused by the app).
    pub frames: std::collections::HashMap<String, (u32, u32, u32)>,
    /// Frame id → players on it, playing or paused (`AUDIO_SCRIPT`): the
    /// Audio panel lists a page with one, and Vim mode gives it Space.
    pub players: std::collections::HashMap<String, u32>,
    /// Muted by its pane or on its own (`crate::audio`), so the Audio
    /// panel keeps listing it to unmute.
    pub muted: bool,
    /// Silent: the master, its pane or the page muted (`crate::audio`).
    /// The engine mutes the whole tab; an engine without that mutes media
    /// elements, and frames that commit later start muted too.
    pub silenced: bool,
    /// Master volume × pane volume (`crate::audio`), `None` for full:
    /// `AUDIO_SCRIPT` scales media elements and Web Audio by it.
    pub gain: Option<f32>,
    /// Paused from the Audio panel (until Play, or another page commits).
    pub paused: bool,
    /// When the engine last heard the page: it stays listed a while after,
    /// so quiet moments and a loop's restart don't drop its row.
    pub heard: Option<std::time::Instant>,
}

/// How long a page stays listed after its last sound.
const HEARD_FOR: std::time::Duration = std::time::Duration::from_secs(3);

impl PageAudio {
    /// The volume factor its scripts apply (1 unless the model set one).
    pub fn gain(&self) -> f32 {
        self.gain.unwrap_or(1.)
    }

    fn total(&self, pick: impl Fn(&(u32, u32, u32)) -> u32) -> u32 {
        self.frames.values().map(pick).sum()
    }

    pub fn playing(&self) -> bool {
        self.total(|f| f.0) > 0
    }

    pub fn audible(&self) -> bool {
        self.total(|f| f.1) > 0
    }

    /// Whether the page has a player, playing or paused.
    pub fn has_player(&self) -> bool {
        self.players.values().any(|n| *n > 0)
    }

    /// Whether the Audio panel shows the page: everything `listed`, and a
    /// page with a paused player too, so Play can resume it. (Only `listed`
    /// keeps a tab from unloading.)
    pub fn shown(&self, audible: Option<bool>) -> bool {
        self.listed(audible) || self.has_player()
    }

    /// Media the app paused, which Play resumes.
    pub fn held(&self) -> bool {
        self.total(|f| f.2) > 0
    }

    /// Whether the Audio panel lists the page: sound playing (`audible`,
    /// the engine's word when it has one), or the panel muted or paused it.
    /// Silent autoplaying previews aren't listed.
    pub fn listed(&self, audible: Option<bool>) -> bool {
        match audible {
            Some(_) => self.sounding(audible) || self.muted || self.paused,
            None => self.audible() || self.held() || (self.muted && self.playing()),
        }
    }

    /// Whether the page is playing sound: the engine heard it (or did in
    /// the last few seconds), or its media elements play with sound.
    pub fn sounding(&self, audible: Option<bool>) -> bool {
        audible == Some(true) || self.audible() || self.heard.is_some_and(|at| at.elapsed() < HEARD_FOR)
    }

    /// Notes what the engine hears now (`sounding`).
    pub fn hear(&mut self, audible: Option<bool>) {
        if audible == Some(true) {
            self.heard = Some(std::time::Instant::now());
        }
    }
}

/// Why a page's renderer went away (`PageState::crashed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RendererGone {
    Crashed,
    Killed,
    OutOfMemory,
    Other,
}

/// A PDF a page's main frame opened, saved by the engine into the app's
/// PDF cache (`web_pdf_dir`), never the vault or the downloads folder.
#[derive(Clone, Debug, PartialEq)]
pub struct WebPdf {
    pub id: u64,
    /// Its address, after redirects.
    pub url: String,
    /// The file it is saved to, in a folder of its own.
    pub path: std::path::PathBuf,
    /// Its name (Content-Disposition's, else the address's), ending in .pdf.
    pub file_name: String,
    pub received: u64,
    pub total: Option<u64>,
    pub state: DownloadState,
}

/// One download in the app-wide list the toolbar's downloads button shows.
#[derive(Clone, Debug, PartialEq)]
pub struct DownloadEntry {
    /// The engine's id, or (copies the app made, such as a PDF's Download)
    /// one of the app's own above `APP_DOWNLOAD_IDS`.
    pub id: u64,
    pub file_name: String,
    pub url: String,
    pub path: std::path::PathBuf,
    pub received: u64,
    pub total: Option<u64>,
    pub state: DownloadState,
}

/// Ids of downloads the app made itself start here, clear of the engine's.
pub const APP_DOWNLOAD_IDS: u64 = 1 << 48;

/// The session's downloads, oldest first, and a revision that changes with
/// every update (panes redraw their downloads button when it moves).
static DOWNLOADS: Mutex<Vec<DownloadEntry>> = Mutex::new(Vec::new());
static DOWNLOADS_REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The session's downloads, oldest first.
pub fn downloads() -> Vec<DownloadEntry> {
    DOWNLOADS.lock().unwrap().clone()
}

pub fn downloads_revision() -> u64 {
    DOWNLOADS_REVISION.load(std::sync::atomic::Ordering::Acquire)
}

/// Adds a download, or updates the one with its id. A download that just
/// finished gets macOS's quarantine mark, as a browser's downloads do
/// (`file_actions::quarantine_download`).
pub fn record_download(entry: DownloadEntry) {
    let mut downloads = DOWNLOADS.lock().unwrap();
    let previous = downloads.iter().position(|download| download.id == entry.id);
    let was_complete = previous.is_some_and(|index| downloads[index].state == DownloadState::Complete);
    if entry.state == DownloadState::Complete && !was_complete {
        crate::file_actions::quarantine_download(&entry.path, &entry.url);
    }
    match previous {
        Some(index) => downloads[index] = entry,
        None => downloads.push(entry),
    }
    DOWNLOADS_REVISION.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
}

/// Forgets finished downloads (the list's Clear); their files stay.
pub fn clear_finished_downloads() {
    DOWNLOADS.lock().unwrap().retain(|download| download.state == DownloadState::InProgress);
    DOWNLOADS_REVISION.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
}

/// Stops a download the engine is saving.
pub fn cancel_download(id: u64) {
    crate::engine_notolibra::cancel_download(id);
}

/// Navigation events a page keeps for its pane before dropping the oldest.
pub const MAX_NAVIGATIONS: usize = 256;

/// Records a main-frame navigation event for the pane's history (`navigations`).
pub fn push_navigation(state: &mut PageState, event: browser_data::tracker::NavigationEvent) {
    if state.navigations.len() >= MAX_NAVIGATIONS {
        state.navigations.remove(0);
    }
    state.navigations.push(event);
}

pub type SharedPage = Arc<Mutex<PageState>>;

/// Every page created, while its pane keeps it.
static PAGES: Mutex<Vec<std::sync::Weak<Mutex<PageState>>>> = Mutex::new(Vec::new());

/// The open pages, for changes that apply to every page (dark mode for web
/// pages).
pub fn open_pages() -> Vec<PageHandle> {
    let pages: Vec<SharedPage> = {
        let mut pages = PAGES.lock().unwrap();
        pages.retain(|page| page.strong_count() > 0);
        pages.iter().filter_map(|page| page.upgrade()).collect()
    };
    pages
        .iter()
        .filter_map(|page| page.lock().unwrap().page.clone())
        .filter(|page| page.is_valid())
        .collect()
}

/// The icon an open page on `host` shows (PNG) and the icon's address, if
/// one does: the chat's work log draws it for calls on that site.
pub fn live_icon(host: &str) -> Option<(String, Arc<Vec<u8>>)> {
    let pages: Vec<SharedPage> = PAGES.lock().unwrap().iter().filter_map(|page| page.upgrade()).collect();
    pages.iter().find_map(|page| {
        let state = page.lock().unwrap();
        let icon = state.favicon.clone()?;
        (browser_data::url::host(&state.url) == host).then(|| (state.favicon_url.clone(), icon))
    })
}

/// The page's root scroller, in CSS pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollMetrics {
    pub top: f64,
    pub viewport: f64,
    pub document: f64,
    /// An element of the page is fullscreen (a video's fullscreen button).
    pub fullscreen: bool,
}

impl ScrollMetrics {
    /// Whether the root scroller has anything to scroll.
    pub fn scrolls(&self) -> bool {
        self.document > self.viewport + 1.
    }
}

/// Records a handler's change and marks the page for the pane's next poll.
pub fn update(page: &SharedPage, f: impl FnOnce(&mut PageState)) {
    let mut state = page.lock().unwrap();
    f(&mut state);
    state.dirty = true;
}

/// Prefix of the console messages `SCROLL_SCRIPT` sends with scroll positions.
const SCROLL_MESSAGE: &str = "\u{1}notolibra-scroll ";

/// Prefix of the console messages verification runs' probes send.
pub const TEST_MESSAGE: &str = "\u{1}notolibra-test ";

/// An explainer's request of the app (a wiki link or quiz link clicked),
/// from the explainer format's runtime (`learn::explainer`, `askApp`).
const EXPLAINER_MESSAGE: &str = "\u{1}notolibra-explainer ";

/// Tells pages from the disk (explainers) that they're in the app, so their
/// wiki and quiz links ask the app (`EXPLAINER_MESSAGE`) instead of leaving.
const APP_FLAG_SCRIPT: &str = "window.__notolibraApp = true;";

/// The console message `PAINT_SCRIPT` sends at the page's first contentful paint.
const PAINT_MESSAGE: &str = "\u{1}notolibra-painted";

/// Reports the document's first contentful paint (`PAINT_MESSAGE`), so the
/// pane can show the page once it has content. Runs at load start; the
/// observer's buffered entries catch a paint that came first.
const PAINT_SCRIPT: &str = r#"(() => {
  if (window.__notolibraPaint) return;
  window.__notolibraPaint = true;
  const send = () => console.log('\u0001notolibra-painted');
  try {
    const observer = new PerformanceObserver(list => {
      if (list.getEntries().some(entry => entry.name === 'first-contentful-paint')) {
        observer.disconnect();
        send();
      }
    });
    observer.observe({ type: 'paint', buffered: true });
  } catch (error) {
    send();
  }
})()"#;

/// Hides the page's own scrollbars (gpui draws the pane's scrollbar beside
/// the page) and reports the root scroller's position on every change.
/// Runs on load start and end; it installs itself once per document. At load
/// start the new document can still be empty, so it waits for the root
/// element before marking itself installed; otherwise the run at load end
/// would be skipped and the page's scrollbar would show.
pub const SCROLL_SCRIPT: &str = r#"(() => {
  if (window.__notolibraScroll) return;
  const install = () => {
    window.__notolibraScroll = 'installed';
    const style = document.createElement('style');
    style.textContent = 'html { scrollbar-width: none } html::-webkit-scrollbar { display: none; width: 0; height: 0 }';
    (document.head || document.documentElement).appendChild(style);
    let pending = false;
    // The document's own background: the root's, else the body's, else the
    // canvas's white.
    const background = () => {
      for (const element of [document.documentElement, document.body]) {
        if (!element) continue;
        const parts = (getComputedStyle(element).backgroundColor.match(/[\d.]+/g) || []).map(Number);
        if (parts.length >= 3 && (parts.length < 4 || parts[3] > 0.5)) return parts.slice(0, 3).map(Math.round).join(',');
      }
      return '255,255,255';
    };
    let last = '';
    const send = () => {
      pending = false;
      const root = document.scrollingElement || document.documentElement;
      const message = root.scrollTop + ' ' + window.innerHeight + ' ' + root.scrollHeight + ' ' + (document.fullscreenElement ? 1 : 0) + ' ' + background();
      if (message !== last) { last = message; console.log('\u0001notolibra-scroll ' + message); }
    };
    const schedule = () => { if (!pending) { pending = true; requestAnimationFrame(send); } };
    addEventListener('scroll', schedule, { passive: true });
    addEventListener('resize', schedule);
    addEventListener('load', schedule);
    document.addEventListener('fullscreenchange', schedule);
    new ResizeObserver(schedule).observe(document.documentElement);
    // Themes and Dark Reader change the background without a resize.
    setInterval(() => { if (!document.hidden) schedule(); }, 1000);
    schedule();
  };
  if (document.documentElement) { install(); return; }
  window.__notolibraScroll = 'waiting';
  new MutationObserver((_, observer) => {
    if (document.documentElement) { observer.disconnect(); install(); }
  }).observe(document, { childList: true });
})();"#;

/// `window.chrome` as Chrome has it on every page: `chrome.app`,
/// `chrome.csi()` and `chrome.loadTimes()` (Chrome's renderer adds them;
/// a content embedder has none). Google's sign-in refuses a browser
/// without it ("Couldn't sign you in: this browser or app may not be
/// secure", `/signin/rejected`) from the email step on: checked October 19,
/// 2026 with a made-up address, rejected without, "Couldn't find this
/// account" with (`NOTOLIBRA_ENGINE_UI_TEST=google`). The timings come
/// from the page's own Navigation Timing. Runs first in every frame
/// (`engine_notolibra::document_start`).
pub const CHROME_OBJECT_SCRIPT: &str = r#"(() => {
  if (window.chrome) return;
  const entry = () => performance.getEntriesByType('navigation')[0] || {};
  const seconds = ms => ms ? (performance.timeOrigin + ms) / 1000 : 0;
  const paint = () => (performance.getEntriesByType('paint').find(p => p.name === 'first-paint') || {}).startTime || 0;
  const protocol = () => entry().nextHopProtocol || '';
  const app = {
    isInstalled: false,
    InstallState: { DISABLED: 'disabled', INSTALLED: 'installed', NOT_INSTALLED: 'not_installed' },
    RunningState: { CANNOT_RUN: 'cannot_run', READY_TO_RUN: 'ready_to_run', RUNNING: 'running' },
    getDetails() { return null; },
    getIsInstalled() { return false; },
    installState(callback) { if (typeof callback === 'function') setTimeout(() => callback('not_installed'), 0); },
    runningState() { return 'cannot_run'; },
  };
  const csi = () => {
    const e = entry();
    return {
      startE: Math.round(performance.timeOrigin),
      onloadT: e.loadEventEnd ? Math.round(performance.timeOrigin + e.loadEventEnd) : 0,
      pageT: performance.now(),
      tran: e.type === 'reload' ? 16 : e.type === 'back_forward' ? 6 : 15,
    };
  };
  const loadTimes = () => {
    const e = entry();
    const spdy = /^(h2|h3)/.test(protocol());
    return {
      requestTime: seconds(e.startTime || 0.001),
      startLoadTime: seconds(e.startTime || 0.001),
      commitLoadTime: seconds(e.responseStart),
      finishDocumentLoadTime: seconds(e.domContentLoadedEventEnd),
      finishLoadTime: seconds(e.loadEventEnd),
      firstPaintTime: seconds(paint()),
      firstPaintAfterLoadTime: 0,
      navigationType: e.type === 'reload' ? 'Reload' : e.type === 'back_forward' ? 'BackForward' : 'Other',
      wasFetchedViaSpdy: spdy,
      wasNpnNegotiated: spdy,
      npnNegotiatedProtocol: spdy ? protocol() : 'unknown',
      wasAlternateProtocolAvailable: false,
      connectionInfo: protocol() || 'http/1.1',
    };
  };
  Object.defineProperty(window, 'chrome', { value: { app, csi, loadTimes }, writable: true, enumerable: true, configurable: true });
})();"#;

/// PDFs embedded with `<embed>` or `<object>`: the engine has no PDF
/// plugin, so Blink leaves an empty box (and makes no request). Each one
/// whose type is a PDF's (or, untyped, whose address ends in `.pdf`) becomes
/// an `<iframe>` of the same address, size and style, which the engine
/// answers with its card ("Open PDF", `ne_pdf_event`). An `<object>` with
/// fallback content keeps it, as its page meant. Runs in every http(s)
/// frame at document start (`engine_notolibra::document_start`).
pub const PDF_EMBED_SCRIPT: &str = r#"(() => {
  if (window.__notolibraPdfEmbeds) return;
  window.__notolibraPdfEmbeds = true;
  const isPdf = (type, src) => type ? /^(application|text)\/pdf\b/i.test(type) : /\.pdf(?:[?#]|$)/i.test(src);
  const swap = element => {
    if (element.__notolibraPdf) return;
    const src = element.getAttribute(element.nodeName === 'OBJECT' ? 'data' : 'src');
    if (!src || !isPdf((element.getAttribute('type') || '').trim(), src)) return;
    let url;
    try { url = new URL(src, document.baseURI); } catch (error) { return; }
    if (!/^https?:$/.test(url.protocol)) return;
    if (element.nodeName === 'OBJECT' && [...element.childNodes].some(node => (node.nodeType === 1 && node.nodeName !== 'PARAM') || (node.nodeType === 3 && node.textContent.trim()))) return;
    element.__notolibraPdf = true;
    const frame = document.createElement('iframe');
    for (const name of ['id', 'class', 'style', 'width', 'height', 'title', 'name']) {
      const value = element.getAttribute(name);
      if (value !== null) frame.setAttribute(name, value);
    }
    if (!frame.style.border) frame.style.border = '0';
    frame.src = url.href;
    element.replaceWith(frame);
  };
  const scan = root => {
    if (root.nodeName === 'EMBED' || root.nodeName === 'OBJECT') swap(root);
    if (root.querySelectorAll) for (const element of root.querySelectorAll('embed, object')) swap(element);
  };
  new MutationObserver(records => {
    for (const record of records) for (const node of record.addedNodes) if (node.nodeType === 1) scan(node);
  }).observe(document, { childList: true, subtree: true });
  if (document.documentElement) scan(document);
})();"#;

/// Prefix of the console messages `AUDIO_SCRIPT` sends: how many media
/// elements play, how many of those with sound, how many the app paused,
/// and how many players the frame has, playing or not.
const AUDIO_MESSAGE: &str = "\u{1}notolibra-audio ";

/// Watches the frame's `<audio>` and `<video>` elements (also ones never
/// added to the document, through `play()`) and reports what they do
/// (`AUDIO_MESSAGE`) when it changes, for the ribbon's Audio panel. Its
/// `mute`, `pause` and `resume` are what the panel's buttons call
/// ([`audio_script`]): unmuting and resuming touch only what the app muted
/// or paused, so a page's own muted previews stay muted. Runs in every
/// frame at document start (`engine_notolibra::document_start`), with the
/// page's volume factor ([`audio_script_with`]).
///
/// Volume (`crate::audio`, docs/audio.md): `gain(g)` scales what the frame
/// plays by master volume × pane volume.
/// - A media element plays at the volume the page set × `g`, and the page
///   reads back what it set: `volume` is wrapped on the prototype, so the
///   page's own volume control still works and composes.
/// - Web Audio: every `AudioContext`'s `destination` (the getter, patched
///   before any page script runs) is a `GainNode` in front of the real
///   destination, so new graphs connect through it. An element fed into a
///   graph (`createMediaElementSource`) plays at the page's volume there,
///   the graph's gain scaling it once.
/// - `levels()` reports what the page sees and what plays, for checks.
pub const AUDIO_SCRIPT: &str = r#"(() => {
  if (window.__notolibraAudio) return;
  const media = new Set();
  const events = ['play', 'playing', 'pause', 'ended', 'volumechange', 'emptied', 'loadedmetadata'];
  let muted = false, last = '', lastPaused = null;
  let gain = 1;
  // A player: on the page, and played once, a video big enough to be one,
  // or shown with its own controls (not a hidden or thumbnail-sized element).
  const player = m => m.isConnected && (m.__notolibraStarted
    || (m instanceof HTMLVideoElement && m.offsetWidth >= 200 && m.offsetHeight >= 120)
    || (m.controls && m.offsetWidth >= 100));
  const send = text => console.log('\u0001notolibra-audio ' + text);
  // The volume the page set, and what the element plays at.
  const volume = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, 'volume');
  const own = new WeakMap();
  const routed = new WeakSet();
  const pageVolume = m => own.has(m) ? own.get(m) : volume.get.call(m);
  const scale = m => {
    const v = pageVolume(m);
    own.set(m, v);
    const want = routed.has(m) ? v : v * gain;
    if (volume.get.call(m) !== want) volume.set.call(m, want);
  };
  Object.defineProperty(HTMLMediaElement.prototype, 'volume', {
    configurable: true, enumerable: volume.enumerable,
    get() { return pageVolume(this); },
    set(v) {
      const n = +v;
      // Out of range: the engine's own setter throws as it would.
      if (!(n >= 0 && n <= 1)) return volume.set.call(this, v);
      own.set(this, n);
      seen(this);
      scale(this);
    },
  });
  const report = () => {
    let playing = 0, audible = 0, held = 0, players = 0;
    for (const m of media) {
      if (!m.paused && !m.ended) { playing++; if (!m.muted && m.volume > 0) audible++; }
      else if (m.__notolibraHeld) held++;
      else if (!m.isConnected) { media.delete(m); continue; }
      if (player(m)) players++;
    }
    const text = playing + ' ' + audible + ' ' + held + ' ' + players;
    if (text !== last) { last = text; send(text); }
  };
  const silence = m => { if (muted && !m.muted) { m.__notolibraMuted = true; m.muted = true; } };
  const changed = event => {
    const m = event.target;
    if (!(m instanceof HTMLMediaElement)) return;
    seen(m);
    if (event.type === 'play') { m.__notolibraHeld = false; m.__notolibraStarted = true; silence(m); }
    if (event.type === 'pause' && !m.ended) lastPaused = m;
    report();
  };
  const seen = m => {
    if (media.has(m)) return;
    media.add(m);
    scale(m);
    for (const type of events) m.addEventListener(type, changed, true);
  };
  for (const type of events) window.addEventListener(type, changed, true);
  const play = HTMLMediaElement.prototype.play;
  HTMLMediaElement.prototype.play = function () { seen(this); silence(this); return play.apply(this, arguments); };
  // Web Audio: each context's destination is a gain in front of the real one.
  const graphs = [];
  const Base = window.BaseAudioContext || window.AudioContext;
  const destination = Base && Object.getOwnPropertyDescriptor(Base.prototype, 'destination');
  if (destination && destination.get) {
    const createGain = Base.prototype.createGain, connect = AudioNode.prototype.connect;
    const outs = new WeakMap();
    Object.defineProperty(Base.prototype, 'destination', {
      configurable: true, enumerable: destination.enumerable,
      get() {
        const real = destination.get.call(this);
        if (window.OfflineAudioContext && this instanceof OfflineAudioContext) return real;
        let node = outs.get(this);
        if (!node) {
          node = createGain.call(this);
          node.gain.value = muted ? 0 : gain;
          connect.call(node, real);
          // What pages read of a destination.
          Object.defineProperty(node, 'maxChannelCount', { get: () => real.maxChannelCount });
          outs.set(this, node);
          graphs.push(new WeakRef(node));
        }
        return node;
      },
    });
    const source = window.AudioContext && AudioContext.prototype.createMediaElementSource;
    if (source) AudioContext.prototype.createMediaElementSource = function (m) {
      const node = source.apply(this, arguments);
      if (m instanceof HTMLMediaElement) { routed.add(m); seen(m); scale(m); }
      return node;
    };
  }
  const regain = () => {
    for (const m of media) scale(m);
    for (let i = graphs.length - 1; i >= 0; i--) {
      const node = graphs[i].deref();
      if (node) node.gain.value = muted ? 0 : gain; else graphs.splice(i, 1);
    }
  };
  window.addEventListener('pagehide', () => { last = ''; send('0 0 0 0'); }, true);
  Object.defineProperty(window, '__notolibraAudio', { value: {
    mute(on) {
      muted = on;
      for (const m of media) {
        if (on) silence(m);
        else if (m.__notolibraMuted) { m.__notolibraMuted = false; m.muted = false; }
      }
      regain();
      report();
    },
    // Master volume × pane volume (`crate::audio`).
    gain(g) { gain = Math.max(0, Math.min(1, +g || 0)); regain(); report(); },
    // For checks: the gain, each element's [the page's volume, what it plays at], each graph's gain.
    levels() {
      return { gain, media: [...media].map(m => [pageVolume(m), volume.get.call(m)]), graphs: graphs.map(r => r.deref()).filter(Boolean).map(n => n.gain.value) };
    },
    pause() { for (const m of media) if (!m.paused && !m.ended) { m.__notolibraHeld = true; m.pause(); } report(); },
    // What the app paused; else what the page or its listener paused last
    // (the Audio panel lists paused players, and its Play resumes them).
    resume() {
      let any = false;
      for (const m of media) if (m.__notolibraHeld) { any = true; m.__notolibraHeld = false; m.play().catch(() => {}); }
      if (!any) {
        const target = lastPaused && lastPaused.isConnected && lastPaused.paused ? lastPaused : [...media].find(m => player(m) && m.paused);
        if (target) target.play().catch(() => {});
      }
      report();
    },
    // `<` `>` in Vim mode: the playing medium, else the last paused, else
    // the first player.
    seek(seconds) {
      const all = [...media].filter(m => m.isConnected);
      const target = all.find(m => !m.paused && !m.ended) || (lastPaused && lastPaused.isConnected ? lastPaused : null) || all.find(player);
      if (target && isFinite(target.duration)) target.currentTime = Math.max(0, Math.min(target.duration, target.currentTime + seconds));
      else if (target) target.currentTime = Math.max(0, target.currentTime + seconds);
    },
  } });
})();"#;

/// [`AUDIO_SCRIPT`] starting at volume factor `gain` (a frame of a page
/// whose pane or the master is turned down plays quieter from its start).
pub fn audio_script_with(gain: f32) -> String {
    if (gain - 1.).abs() < f32::EPSILON {
        return AUDIO_SCRIPT.to_owned();
    }
    AUDIO_SCRIPT.replacen("let gain = 1;", &format!("let gain = {};", gain.clamp(0., 1.)), 1)
}

/// The script that runs one of `AUDIO_SCRIPT`'s controls in a frame.
pub fn audio_script(control: crate::audio::Control) -> &'static str {
    use crate::audio::Control;
    match control {
        Control::Play => "window.__notolibraAudio && window.__notolibraAudio.resume()",
        Control::Pause => "window.__notolibraAudio && window.__notolibraAudio.pause()",
        Control::Mute(true) => "window.__notolibraAudio && window.__notolibraAudio.mute(true)",
        Control::Mute(false) => "window.__notolibraAudio && window.__notolibraAudio.mute(false)",
    }
}

/// Play and Pause from the Audio panel and `m`: the page's media session
/// and its media elements (`AUDIO_SCRIPT`). Muting is the model's
/// ([`apply_audio`]); a source mute here does nothing.
pub fn control_audio(page: &SharedPage, control: crate::audio::Control) {
    use crate::audio::Control;
    let handle = {
        let mut state = page.lock().unwrap();
        match control {
            Control::Mute(_) => return,
            Control::Pause => {
                state.audio.paused = true;
                state.audio.heard = None;
            }
            Control::Play => state.audio.paused = false,
        }
        state.dirty = true;
        state.page.clone()
    };
    let Some(handle) = handle.filter(|h| h.is_valid()) else { return };
    handle.media_control(control == Control::Pause);
    let script = audio_script(control);
    for frame in handle.frames() {
        handle.run_script_in_frame(&frame.id, script);
    }
}

/// What the audio model asks of the page (`crate::audio::Mix`): `gain` is
/// master volume × pane volume; `silenced` mutes the tab (the engine's tab
/// mute, which nothing the page does can undo; an engine without it mutes
/// the media elements, in every frame and in frames that commit later);
/// `muted` is whether its pane or the page itself is muted (it stays
/// listed in the Audio panel).
pub fn apply_audio(page: &SharedPage, gain: f32, silenced: bool, muted: bool) {
    let (handle, gain_changed, mute_changed) = {
        let mut state = page.lock().unwrap();
        let gain = (gain < 1.).then_some(gain.clamp(0., 1.));
        let gain_changed = state.audio.gain != gain;
        let mute_changed = state.audio.silenced != silenced;
        state.audio.gain = gain;
        state.audio.silenced = silenced;
        state.audio.muted = muted;
        state.dirty = true;
        (state.page.clone(), gain_changed, mute_changed)
    };
    let Some(handle) = handle.filter(|h| h.is_valid()) else { return };
    let mut scripts = Vec::new();
    if mute_changed && !handle.set_audio_muted(silenced) {
        scripts.push(audio_script(crate::audio::Control::Mute(silenced)).to_owned());
    }
    if gain_changed {
        scripts.push(format!("window.__notolibraAudio && window.__notolibraAudio.gain({})", gain.clamp(0., 1.)));
    }
    for script in &scripts {
        for frame in handle.frames() {
            handle.run_script_in_frame(&frame.id, script);
        }
    }
}

/// A frame committed a new document: its media start over (the main
/// frame's commit ends its children too), muted if the page is.
pub fn frame_committed(page: &SharedPage, handle: &PageHandle, frame: &str, main: bool) {
    let muted = {
        let mut state = page.lock().unwrap();
        if main {
            state.audio.frames.clear();
            state.audio.players.clear();
            state.audio.paused = false;
        } else {
            state.audio.frames.remove(frame);
            state.audio.players.remove(frame);
        }
        state.dirty = true;
        state.audio.silenced
    };
    // The engine's tab mute lasts across navigations by itself; a page
    // made again (unloaded, crashed) gets it once more with its first commit.
    if muted && (handle.audible().is_none() || (main && !handle.set_audio_muted(true))) {
        handle.run_script_in_frame(frame, audio_script(crate::audio::Control::Mute(true)));
    }
}

/// A frame started loading a new document: the ad blocker's element hiding,
/// and in the main frame the scrollbar's and the reveal's scripts.
pub fn load_started(handle: &PageHandle, frame: &str, frame_url: &str, top_url: &str, main: bool) {
    hide_elements(handle, frame, frame_url, top_url, main);
    if main {
        handle.run_script_in_frame(frame, SCROLL_SCRIPT);
        handle.run_script_in_frame(frame, PAINT_SCRIPT);
        if top_url.starts_with("file://") {
            handle.run_script_in_frame(frame, APP_FLAG_SCRIPT);
        }
    }
}

/// A frame finished loading: again, in case the ad blocker wasn't ready at
/// the start.
pub fn load_finished(handle: &PageHandle, frame: &str, frame_url: &str, top_url: &str, main: bool) {
    hide_elements(handle, frame, frame_url, top_url, main);
    if main {
        handle.run_script_in_frame(frame, SCROLL_SCRIPT);
    }
}

/// Adds the ad blocker's element hiding to a frame unless the page's site
/// is switched off. Safe to repeat: the script installs itself once per
/// document.
fn hide_elements(handle: &PageHandle, frame: &str, frame_url: &str, top_url: &str, main: bool) {
    if !crate::ad_block::enabled_for(top_url) {
        return;
    }
    if let Some(script) = crate::ad_block::cosmetic_script(frame_url, main) {
        handle.run_script_in_frame(frame, &script);
    }
}

/// Handles the console messages the app's own scripts send (scroll
/// positions, paints, the ad blocker's and dark mode's reports, test
/// probes). Returns whether `message` was one of them.
/// `source_frame` is the frame that logged it, when the engine says
/// (always, on NotolibraEngine); Dark Reader's fetches are answered there.
pub fn console_message(page: &SharedPage, handle: &PageHandle, message: &str, source_frame: Option<&str>) -> bool {
    // `NOTOLIBRA_PAGE_CONSOLE=<text>`: pages' console messages holding
    // `<text>` go to the app's log (to watch a page script, such as Twitch's
    // `[AD DEBUG]` lines from `vaft`).
    static WATCH: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    if let Some(watch) = WATCH.get_or_init(|| std::env::var("NOTOLIBRA_PAGE_CONSOLE").ok().filter(|w| !w.is_empty()))
        && message.contains(watch.as_str())
    {
        log::info!("page console: {}", message.chars().take(300).collect::<String>());
    }
    if let Some(report) = message.strip_prefix(crate::ad_block::COSMETIC_MESSAGE) {
        // Classes and ids new to the main frame: hide those generic rules match.
        let mut lines = report.split('\n');
        let url = lines.next().unwrap_or_default();
        let words = |line: Option<&str>| -> Vec<String> {
            line.unwrap_or_default().split_whitespace().map(str::to_owned).collect()
        };
        let (classes, ids) = (words(lines.next()), words(lines.next()));
        if let Some(css) = crate::ad_block::generic_css(url, &classes, &ids) {
            let script = format!(
                "window.__notolibraHide && window.__notolibraHide({})",
                crate::ad_block::js_string(&css)
            );
            handle.run_script(&script);
        }
        return true;
    }
    if let Some(counts) = message.strip_prefix(AUDIO_MESSAGE) {
        let numbers: Vec<u32> = counts.split(' ').filter_map(|n| n.parse().ok()).collect();
        // Three numbers from an older script, four with the players.
        if let (Some(&[playing, audible, held]), Some(frame)) = (numbers.get(..3).and_then(|n| <&[u32; 3]>::try_from(n).ok()), source_frame) {
            let players = numbers.get(3).copied().unwrap_or(0);
            let frame = frame.to_owned();
            update(page, |state| {
                if playing + held == 0 {
                    state.audio.frames.remove(&frame);
                } else {
                    state.audio.frames.insert(frame.clone(), (playing, audible, held));
                }
                if players == 0 {
                    state.audio.players.remove(&frame);
                } else {
                    state.audio.players.insert(frame, players);
                }
            });
        }
        return true;
    }
    if message == PAINT_MESSAGE {
        update(page, |state| state.painted = true);
        return true;
    }
    if let Some(request) = message.strip_prefix(EXPLAINER_MESSAGE) {
        // Only pages from the disk speak for the vault.
        let request = request.to_owned();
        update(page, |state| {
            if state.url.starts_with("file://") {
                state.explainer_requests.push(request);
                state.dirty = true;
            }
        });
        return true;
    }
    if let Some(report) = message.strip_prefix(TEST_MESSAGE) {
        let report = report.to_owned();
        update(page, |state| state.test_reports.push(report));
        return true;
    }
    if let Some(request) = message.strip_prefix(crate::dark_reader::FETCH_MESSAGE) {
        crate::dark_mode::request_fetch(handle.clone(), request, source_frame);
        return true;
    }
    if let Some(status) = message.strip_prefix(crate::dark_reader::STATUS_MESSAGE) {
        if let Some(status) = crate::dark_mode::PageStatus::parse(status) {
            log::info!("dark mode: page {status:?}");
            update(page, |state| state.dark = status);
            if status == crate::dark_mode::PageStatus::Detected {
                crate::dark_mode::top_detected(handle);
            }
        }
        return true;
    }
    let Some(numbers) = message.strip_prefix(SCROLL_MESSAGE) else { return false };
    let mut fields = numbers.split(' ');
    let mut number = || fields.next().and_then(|value| value.parse::<f64>().ok());
    if let (Some(top), Some(viewport), Some(document)) = (number(), number(), number()) {
        let fullscreen = number() == Some(1.);
        let background = fields.next().and_then(|rgb| {
            let parts: Vec<u8> = rgb.split(',').filter_map(|part| part.parse().ok()).collect();
            (parts.len() == 3).then(|| [parts[0], parts[1], parts[2]])
        });
        update(page, |state| {
            state.scroll = Some(ScrollMetrics { top, viewport, document, fullscreen });
            if background.is_some() {
                state.page_background = background;
            }
        });
    }
    // Keep these messages out of the console.
    true
}
