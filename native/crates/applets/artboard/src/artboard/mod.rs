//! The Artboard applet (docs/artboard.md): a PureRef-inspired reference
//! board kept as a Markdown note (`artboard: v1`), the native counterpart of
//! `src/artboard/ArtboardView.tsx`.
//!
//! - **Model** (`crates/artboard`, no gpui): the format byte for byte as
//!   Electron writes it, items, gestures, commands, the action registry and
//!   the camera, ported from `src/artboard/`.
//! - **The board** ([`canvas`]): the editor, its input and the frame painter,
//!   images from the shared mip cache (`crate::images`), notes and ink
//!   painted off the UI thread ([`rasters`]).
//! - **The chrome** ([`chrome`]): toolbars, the inspector, menus, the
//!   palette and shortcuts, the slideshow bar, readouts and the note field;
//!   a view of its own, so camera moves never rebuild it.
//! - **The note** ([`ArtboardView`]): hosted by the note pane
//!   (`crate::note_applet`); edits are written as Markdown to the shared
//!   draft 300 ms after they settle, at most every 2 s, never mid-gesture or
//!   mid-note (`commitDelay`, `commitMaxWait`), so autosave, merging disk changes and
//!   close protection work as for notes.
//! - **Files** ([`io`]): pasted, dropped and downloaded images saved as
//!   attachments; vault images linked where they are.

pub mod canvas;
pub mod chrome;
mod field;
pub use app_core::attachments as io;
pub mod preview;
pub mod rasters;

use crate::note_applet::{NoteApplet, NoteAppletEvent, NoteLocation};
use artboard::editor::{ArtboardEditor, NoteMeasure, Preferences, Request};
use artboard::{ParsedArtboard, RecordCache, parse_artboard, serialize_artboard};
use canvas::{BoardCanvas, BoardEvent};
use gpui_kit::*;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const COMMIT_DELAY: Duration = Duration::from_millis(300);
const COMMIT_MAX_WAIT: Duration = Duration::from_millis(2000);
/// While a gesture or a note is in progress, the commit looks again this soon.
const COMMIT_RETRY: Duration = Duration::from_millis(120);

/// Notes are measured as the drawings lay out text (`measureTextShape` with
/// the sans face at size `s`, 18 units), so a board's note sizes match
/// Electron's.
pub struct DrawingMeasure;

impl NoteMeasure for DrawingMeasure {
    fn measure(&self, text: &str, wrap: Option<f64>) -> (f64, f64) {
        let family = drawing::layout::family(drawing::model::DrawFont::Sans);
        drawing::layout::measure_text_shape(text, family, artboard::model::NOTE_FONT_SIZE, wrap)
    }
}

fn preferences_file() -> Option<PathBuf> {
    crate::vaults::support_dir().map(|dir| dir.join("artboard-preferences.json"))
}

/// Per-device preferences (`localStorage['notolibra-artboard-preferences']`).
pub fn load_preferences() -> Preferences {
    preferences_file()
        .and_then(|file| std::fs::read_to_string(file).ok())
        .and_then(|text| serde_json::from_str::<Preferences>(&text).ok())
        .map(Preferences::sanitized)
        .unwrap_or_default()
}

pub fn save_preferences(preferences: &Preferences) {
    if let (Some(file), Ok(text)) = (preferences_file(), serde_json::to_string(preferences)) {
        let _ = std::fs::write(file, text);
    }
}

pub struct ArtboardView {
    pub location: NoteLocation,
    pub board: Entity<BoardCanvas>,
    pub chrome: Entity<chrome::BoardChrome>,
    parsed: Option<ParsedArtboard>,
    cache: RecordCache,
    /// The note as last written by the board, or as last loaded.
    written: Option<String>,
    pub error: Option<String>,
    dirty: bool,
    first_dirty: Option<Instant>,
    commit_task: Option<Task<()>>,
    /// Edited since it opened: closing renders its embed preview ahead.
    edited: bool,
    _subscription: Subscription,
}

impl EventEmitter<NoteAppletEvent> for ArtboardView {}

impl ArtboardView {
    pub fn new(location: NoteLocation, cx: &mut Context<Self>) -> Self {
        let board = cx.new(|cx| BoardCanvas::new(location.clone(), cx));
        let chrome = cx.new(|cx| chrome::BoardChrome::new(board.clone(), cx));
        let subscription = cx.subscribe(&board, |this, _, event: &BoardEvent, cx| this.board_event(event, cx));
        ArtboardView {
            location,
            board,
            chrome,
            parsed: None,
            cache: RecordCache::default(),
            written: None,
            error: None,
            dirty: false,
            first_dirty: None,
            commit_task: None,
            edited: false,
            _subscription: subscription,
        }
    }

    fn board_event(&mut self, event: &BoardEvent, cx: &mut Context<Self>) {
        match event {
            BoardEvent::Ui => self.chrome.update(cx, |_, cx| cx.notify()),
            BoardEvent::Camera => self.chrome.update(cx, |chrome, cx| chrome.camera_changed(cx)),
            BoardEvent::Edited => self.schedule(cx),
            BoardEvent::Request(request) => self.request(request.clone(), cx),
            BoardEvent::Dropped { paths, at } => self.insert_files(paths.clone(), Some(*at), cx),
        }
    }

    pub fn editor<'a>(&self, cx: &'a App) -> &'a ArtboardEditor {
        &self.board.read(cx).editor
    }

    /// `schedule`: the commit runs 300 ms after edits settle, and at most 2 s
    /// after the first; never mid-gesture or mid-note.
    fn schedule(&mut self, cx: &mut Context<Self>) {
        self.dirty = true;
        self.edited = true;
        let now = Instant::now();
        let first = *self.first_dirty.get_or_insert(now);
        let delay = COMMIT_DELAY.min((first + COMMIT_MAX_WAIT).saturating_duration_since(now));
        self.commit_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            loop {
                let busy = this.update(cx, |this, cx| this.board.read(cx).editor.interacting()).unwrap_or(false);
                if !busy {
                    break;
                }
                cx.background_executor().timer(COMMIT_RETRY).await;
            }
            let _ = this.update(cx, |this, cx| {
                if let Some(text) = this.serialize(cx) {
                    cx.emit(NoteAppletEvent::Changed(text));
                }
            });
        }));
    }

    /// The note with the board's items, if there are unwritten edits.
    fn serialize(&mut self, cx: &mut Context<Self>) -> Option<String> {
        self.commit_task = None;
        self.first_dirty = None;
        if !self.dirty {
            return None;
        }
        let parsed = self.parsed.as_ref()?;
        self.dirty = false;
        let editor = &self.board.read(cx).editor;
        let all = editor.store.all();
        let bounds = artboard::board_bounds(&editor.store);
        let text = serialize_artboard(parsed, &all, bounds, &mut self.cache);
        self.written = Some(text.clone());
        Some(text)
    }

    /// What the editor asked of its host.
    fn request(&mut self, request: Request, cx: &mut Context<Self>) {
        match request {
            Request::CopyText(text) => crate::app_clipboard::write_text(text, cx),
            Request::Toast(message) => self.chrome.update(cx, |chrome, cx| chrome.toast(message, cx)),
            Request::Reveal(path) => cx.emit(NoteAppletEvent::Reveal(path)),
            Request::InsertImages => self.choose_images(cx),
            // The app palette's Artboard scope (docs/keymaps.md → Canvases):
            // the board's commands beside the app's, with their keys.
            Request::OpenPalette => self.open_app_palette(cx),
            Request::OpenShortcuts => self.chrome.update(cx, |chrome, cx| chrome.open_shortcuts(cx)),
            Request::ExportPng { copy } => self.export_png(copy, cx),
            Request::AlwaysOnTop => self.chrome.update(cx, |chrome, cx| chrome.float_window(None, cx)),
            Request::WindowOpacity(delta) => self.chrome.update(cx, |chrome, cx| chrome.float_window(Some(delta), cx)),
        }
    }

    /// ⇧⌘P and the toolbar's Command palette: the app palette, scoped to
    /// the board's commands; the board's own palette where there is no
    /// workspace (a board in another host).
    fn open_app_palette(&mut self, cx: &mut Context<Self>) {
        let Some(window) = cx.active_window().or_else(|| cx.windows().first().copied()) else {
            self.chrome.update(cx, |chrome, cx| chrome.open_palette(cx));
            return;
        };
        let chrome = self.chrome.downgrade();
        cx.defer(move |cx| {
            let opened = window
                .update(cx, |_, window, cx| {
                    let action = crate::board_commands::OpenBoardCommands;
                    let available = window.is_action_available(&action, cx);
                    if available {
                        window.dispatch_action(Box::new(action), cx);
                    }
                    available
                })
                .unwrap_or(false);
            if !opened {
                let _ = chrome.update(cx, |chrome, cx| chrome.open_palette(cx));
            }
        });
    }

    /// Insert images… (⌘I): the system's open panel, images only.
    pub fn choose_images(&mut self, cx: &mut Context<Self>) {
        if crate::app_clipboard::is_test() {
            // Hidden runs never show a panel.
            return;
        }
        let paths =
            cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Insert".into()) });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                let _ = this.update(cx, |this, cx| this.insert_files(paths, None, cx));
            }
        })
        .detach();
    }

    /// Files from Finder or a panel: vault images are linked where they are;
    /// others are copied in as attachments (`insertFiles`, `saveImage`).
    pub fn insert_files(&mut self, paths: Vec<PathBuf>, at: Option<artboard::geometry::Point>, cx: &mut Context<Self>) {
        let (root, board) = (self.location.vault.clone(), self.location.note.clone());
        let task = cx.background_executor().spawn(async move {
            let mut placed = Vec::new();
            let mut problems = Vec::new();
            let (mut images, mut others) = (0, 0);
            for path in paths {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if !artboard::editor::is_board_image(&name) {
                    others += 1;
                    continue;
                }
                images += 1;
                let relative = match path.strip_prefix(&root) {
                    Ok(inside) => Ok(inside.to_string_lossy().replace('\\', "/")),
                    Err(_) => {
                        std::fs::read(&path).map_err(|e| e.to_string()).and_then(|bytes| io::save_image(&root, &board, &name, &bytes))
                    }
                };
                match relative.and_then(|relative| {
                    image_cache::decode::probe(&root.join(&relative)).map(|info| (relative, info)).map_err(|e| e.to_string())
                }) {
                    Ok((relative, info)) => placed.push((relative, info.width as f64, info.height as f64)),
                    Err(error) => problems.push(format!("Could not add {name}: {error}")),
                }
            }
            if images == 0 && others > 0 {
                problems.push("Only PNG, JPEG, GIF and WebP images can go on an artboard.".into());
            }
            (placed, problems)
        });
        cx.spawn(async move |this, cx| {
            let (placed, problems) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.place(placed, at, cx);
                if let Some(problem) = problems.into_iter().next() {
                    this.chrome.update(cx, |chrome, cx| chrome.toast(problem, cx));
                }
            });
        })
        .detach();
    }

    /// Image bytes (pasted): saved as attachments, then placed.
    pub fn insert_bytes(&mut self, images: Vec<(String, Vec<u8>)>, at: Option<artboard::geometry::Point>, cx: &mut Context<Self>) {
        let (root, board) = (self.location.vault.clone(), self.location.note.clone());
        let task = cx.background_executor().spawn(async move {
            let mut placed = Vec::new();
            let mut problems = Vec::new();
            for (name, bytes) in images {
                match io::save_image(&root, &board, &name, &bytes).and_then(|relative| {
                    image_cache::decode::probe(&root.join(&relative)).map(|info| (relative, info)).map_err(|e| e.to_string())
                }) {
                    Ok((relative, info)) => placed.push((relative, info.width as f64, info.height as f64)),
                    Err(error) => problems.push(error),
                }
            }
            (placed, problems)
        });
        cx.spawn(async move |this, cx| {
            let (placed, problems) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.place(placed, at, cx);
                if let Some(problem) = problems.into_iter().next() {
                    this.chrome.update(cx, |chrome, cx| chrome.toast(problem, cx));
                }
            });
        })
        .detach();
    }

    /// Web addresses (pasted or dropped): downloaded as attachments, then placed.
    pub fn insert_urls(&mut self, urls: Vec<String>, at: Option<artboard::geometry::Point>, cx: &mut Context<Self>) {
        let (root, board) = (self.location.vault.clone(), self.location.note.clone());
        self.chrome.update(cx, |chrome, cx| chrome.toast("Downloading image…".into(), cx));
        let task = cx.background_executor().spawn(async move {
            let mut placed = Vec::new();
            let mut problems = Vec::new();
            for url in urls.into_iter().take(50) {
                let result = io::download_image(&url, 1).and_then(|(name, bytes)| io::save_image(&root, &board, &name, &bytes)).and_then(
                    |relative| image_cache::decode::probe(&root.join(&relative)).map(|info| (relative, info)).map_err(|e| e.to_string()),
                );
                match result {
                    Ok((relative, info)) => placed.push((relative, info.width as f64, info.height as f64)),
                    Err(error) => problems.push(error),
                }
            }
            (placed, problems)
        });
        cx.spawn(async move |this, cx| {
            let (placed, problems) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.place(placed, at, cx);
                let message = problems.into_iter().next().unwrap_or_default();
                this.chrome.update(cx, |chrome, cx| chrome.toast(message, cx));
            });
        })
        .detach();
    }

    fn place(&mut self, placed: Vec<(String, f64, f64)>, at: Option<artboard::geometry::Point>, cx: &mut Context<Self>) {
        if placed.is_empty() {
            return;
        }
        self.board.update(cx, |board, cx| {
            board.editor.place(&placed, at);
            board.changed(cx);
        });
    }

    /// ⌘V on the board (`paste`): images are saved and placed; copied board
    /// items paste under the pointer; addresses download; other text becomes
    /// a note.
    pub fn paste(&mut self, cx: &mut Context<Self>) {
        if self.board.read(cx).editor.readonly() {
            return;
        }
        let Some(item) = crate::app_clipboard::read(cx) else { return };
        let pasted = crate::app_clipboard::pasted(&item);
        let anchor = self.board.read(cx).editor.paste_anchor();
        let images: Vec<PathBuf> = pasted.files.into_iter().filter(|p| artboard::editor::is_board_image(&p.to_string_lossy())).collect();
        if !images.is_empty() {
            self.insert_files(images, Some(anchor), cx);
            return;
        }
        if !pasted.images.is_empty() {
            self.insert_bytes(pasted.images, Some(anchor), cx);
            return;
        }
        let outcome = self.board.update(cx, |board, cx| {
            let outcome = board.editor.paste_text(&pasted.text, "");
            board.changed(cx);
            outcome
        });
        if let artboard::editor::PasteOutcome::Download { urls, at } = outcome {
            self.insert_urls(urls, Some(at), cx);
        }
    }

    /// Copy or export the selection (or the whole board) as a PNG.
    fn export_png(&mut self, copy: bool, cx: &mut Context<Self>) {
        let plan = self.board.read(cx).editor.export_plan(true);
        let Some(plan) = plan else {
            self.chrome.update(cx, |chrome, cx| chrome.toast("Nothing to export".into(), cx));
            return;
        };
        let items: Vec<std::sync::Arc<artboard::model::Item>> =
            self.board.read(cx).editor.store.all().iter().filter(|item| plan.include.contains(&item.id)).cloned().collect();
        let vault = self.location.vault.clone();
        let background = canvas::rgba_from(::ui::colors(cx).document);
        let card = canvas::rgba_from(::ui::colors(cx).surface);
        let title = self.location.title();
        let task = cx.background_executor().spawn(async move { chrome::export::render(&items, &plan, &vault, background, card) });
        cx.spawn(async move |this, cx| {
            let png = task.await;
            let _ = this.update(cx, |this, cx| {
                let Some(png) = png else {
                    this.chrome.update(cx, |chrome, cx| chrome.toast("Export failed".into(), cx));
                    return;
                };
                if copy {
                    crate::app_clipboard::write(ClipboardItem::new_image(&gpui_kit::Image::from_bytes(ImageFormat::Png, png)), cx);
                    this.chrome.update(cx, |chrome, cx| chrome.toast("Copied as PNG".into(), cx));
                } else {
                    this.save_png(png, title, cx);
                }
            });
        })
        .detach();
    }

    fn save_png(&mut self, png: Vec<u8>, title: String, cx: &mut Context<Self>) {
        if crate::app_clipboard::is_test() {
            let path = std::env::temp_dir().join(format!("notolibra-artboard-export-{}.png", std::process::id()));
            let ok = std::fs::write(&path, &png).is_ok();
            self.chrome.update(cx, |chrome, cx| chrome.toast(if ok { "Exported PNG".into() } else { "Export failed".into() }, cx));
            return;
        }
        let directory = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join("Downloads");
        let target = cx.prompt_for_new_path(&directory, Some(&format!("{title}.png")));
        let chrome = self.chrome.clone();
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(path))) = target.await {
                let ok = std::fs::write(&path, &png).is_ok();
                let _ = chrome.update(cx, |chrome, cx| chrome.toast(if ok { "Exported PNG".into() } else { "Export failed".into() }, cx));
            }
        })
        .detach();
    }

    /// "Open Markdown source" from the error notice.
    pub fn show_source(&mut self, cx: &mut Context<Self>) {
        cx.emit(NoteAppletEvent::ShowSource);
    }
}

impl NoteApplet for ArtboardView {
    fn load(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.written.as_deref() == Some(text) {
            return;
        }
        match parse_artboard(text) {
            Ok(parsed) => {
                let items = parsed.items.clone();
                self.parsed = Some(parsed);
                self.written = Some(text.to_owned());
                self.dirty = false;
                self.error = None;
                self.board.update(cx, |board, cx| {
                    board.editor.load(items);
                    board.changed(cx);
                    cx.notify();
                });
            }
            Err(error) => {
                self.parsed = None;
                self.error = Some(error.0);
                self.board.update(cx, |board, _| board.editor.set_readonly(true));
            }
        }
        self.chrome.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    /// The note being edited stays open: its text is in the store already
    /// (the field updates it on every change), and saves happen while typing.
    fn commit(&mut self, cx: &mut Context<Self>) -> Option<String> {
        self.serialize(cx)
    }

    fn pending(&self) -> bool {
        self.dirty
    }

    fn set_editable(&mut self, editable: bool, cx: &mut Context<Self>) {
        let readonly = !editable || self.error.is_some();
        self.board.update(cx, |board, cx| {
            board.editor.set_readonly(readonly);
            board.changed(cx);
        });
    }

    fn set_path(&mut self, note: &str, _: &mut Context<Self>) {
        self.location.note = note.to_owned();
    }

    /// After edits, the embed preview most likely needed renders in the
    /// background (as a drawing's does), once the save has landed.
    fn release(&mut self, _: &mut Context<Self>) {
        if !std::mem::take(&mut self.edited) {
            return;
        }
        let path = self.location.absolute();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(2500));
            let Ok(content) = std::fs::read_to_string(&path) else { return };
            if let Some(summary) = note_model::embeds::drawing_summary(&content).filter(|s| s.width > 0.) {
                let width = (summary.width + drawing::preview_cache::PADDING * 2.0).min(720.0);
                let tier = drawing::preview_cache::tier(width, 2.0);
                crate::drawing::previews::service().request(drawing::preview::Slot { path, tier, frame: None }, Box::new(|_| {}));
            }
        });
    }
}

impl Focusable for ArtboardView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.board.read(cx).focus_handle().clone()
    }
}

impl Render for ArtboardView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = ::ui::colors(cx);
        if let Some(error) = self.error.clone() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(12.))
                .p(px(32.))
                .bg(colors.document)
                .text_color(colors.foreground)
                .child(div().child(format!("This artboard couldn’t be opened. {error}")))
                .child(
                    div()
                        .id("artboard-source")
                        .px(px(12.))
                        .py(px(7.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(colors.border)
                        .cursor_pointer()
                        .child("Open Markdown source")
                        .on_click(cx.listener(|this, _, _, cx| this.show_source(cx))),
                )
                .into_any_element();
        }
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .on_action(cx.listener(|this, _: &chrome::PasteImages, _, cx| this.paste(cx)))
            // A row of the app palette's Artboard scope.
            .on_action(cx.listener(|this, _: &crate::board_commands::RunBoardCommand, _, cx| {
                if let Some(id) = crate::board_commands::take_board_command() {
                    this.board.update(cx, |board, cx| {
                        board.editor.run_by_id(id);
                        board.changed(cx);
                    });
                }
            }))
            .child(AnyView::from(self.board.clone()).cached(StyleRefinement::default().size_full()))
            .child(div().absolute().inset_0().child(AnyView::from(self.chrome.clone()).cached(StyleRefinement::default().size_full())))
            .into_any_element()
    }
}
