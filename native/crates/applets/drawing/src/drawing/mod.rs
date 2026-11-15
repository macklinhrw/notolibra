//! The Drawing applet (docs/drawings.md): drawing notes on an infinite canvas,
//! and their previews in notes. The model, format, paint and editor are the
//! UI-free `drawing` crate over `canvas_core`; this module is the gpui side.
//!
//! - [`DrawingView`] (`DrawingView.tsx`) hosts a drawing note in its note pane
//!   (`crate::note_applet`): it reads the note into the editor, serializes
//!   300 ms after edits settle (at most every 2 s, never mid-gesture) and hands
//!   the Markdown to the pane, which saves it as it saves typing, so autosave,
//!   shared drafts, merging disk changes and close protection behave as for notes. Its
//!   floating chrome (toolbar, style panel, menus) is `chrome`.
//! - [`canvas::DrawingCanvas`] draws and edits the canvas.
//! - [`previews`] renders embed previews in notes, off the UI thread.

pub mod canvas;
mod chrome;
pub mod clipboard;
pub mod field;
pub mod previews;
mod tiles;

use crate::note_applet::{NoteApplet, NoteAppletEvent, NoteLocation};
use canvas::{CanvasEvent, DrawingCanvas};
use drawing::format::{Kept, RecordCache, parse_drawing, serialize_drawing_cached};
use drawing::model::PageRecord;
use gpui_kit::*;
use std::time::{Duration, Instant};

const COMMIT_DELAY: Duration = Duration::from_millis(300);
const COMMIT_MAX_WAIT: Duration = Duration::from_millis(2000);

/// What `parse_drawing` keeps of the note besides shapes: frontmatter, notes and records this version can't draw.
struct KeptOwned {
    frontmatter: String,
    notes: String,
    unknown: Vec<canvas_core::json::Value>,
}

pub struct DrawingView {
    pub canvas: Entity<DrawingCanvas>,
    location: NoteLocation,
    kept: Option<KeptOwned>,
    /// The note as last written by this view or given to it.
    written: Option<String>,
    dirty: bool,
    first_edit: Option<Instant>,
    commit_task: Option<Task<()>>,
    records: RecordCache,
    /// Why the note couldn't be read.
    error: Option<String>,
    editable: bool,
    pub shortcuts: bool,
    pub linking: Option<Entity<gpui_kit::component::input::InputState>>,
    pub renaming: Option<(String, Entity<gpui_kit::component::input::InputState>)>,
    pub status: Option<(String, Instant)>,
    /// Edits since the last warm preview.
    edited: bool,
    _canvas: Subscription,
}

impl EventEmitter<NoteAppletEvent> for DrawingView {}

impl DrawingView {
    pub fn new(location: NoteLocation, cx: &mut Context<Self>) -> Self {
        let canvas = cx.new(|cx| DrawingCanvas::new(location.clone(), cx));
        let subscription = cx.subscribe(&canvas, |this, _, event: &CanvasEvent, cx| this.canvas_event(event, cx));
        cx.observe_global::<crate::appearance::Appearance>(|_, cx| cx.notify()).detach();
        Self {
            canvas,
            location,
            kept: None,
            written: None,
            dirty: false,
            first_edit: None,
            commit_task: None,
            records: RecordCache::default(),
            error: None,
            editable: true,
            shortcuts: false,
            linking: None,
            renaming: None,
            status: None,
            edited: false,
            _canvas: subscription,
        }
    }

    fn canvas_event(&mut self, event: &CanvasEvent, cx: &mut Context<Self>) {
        match event {
            CanvasEvent::Ui => cx.notify(),
            CanvasEvent::Edited => {
                self.dirty = true;
                self.edited = true;
                self.schedule(cx);
            }
            CanvasEvent::Request(drawing::editor::Request::Follow { target, keep, background, side }) => {
                let options = crate::host::LinkOptions { keep: *keep, background: *background, side: *side };
                cx.emit(NoteAppletEvent::Follow { target: target.clone(), options });
            }
            CanvasEvent::Request(_) => cx.notify(),
            CanvasEvent::Status(status) if status == "shortcuts" => {
                self.shortcuts = true;
                cx.notify();
            }
            CanvasEvent::Status(status) => self.show_status(status.clone(), cx),
        }
    }

    pub fn show_status(&mut self, status: String, cx: &mut Context<Self>) {
        self.status = Some((status, Instant::now()));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(2300)).await;
            let _ = this.update(cx, |this, cx| {
                if this.status.as_ref().is_some_and(|(_, at)| at.elapsed() >= Duration::from_millis(2200)) {
                    this.status = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Serializes once edits settle: 300 ms after the last, at most 2 s after the first, never mid-gesture.
    fn schedule(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let first = *self.first_edit.get_or_insert(now);
        let delay = COMMIT_DELAY.min((first + COMMIT_MAX_WAIT).saturating_duration_since(now));
        self.commit_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            loop {
                let busy = this.update(cx, |this, cx| this.canvas.read(cx).editor.interacting()).unwrap_or(false);
                if !busy {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(120)).await;
            }
            let _ = this.update(cx, |this, cx| {
                if let Some(text) = this.commit_now(cx) {
                    cx.emit(NoteAppletEvent::Changed(text));
                }
            });
        }));
    }

    /// The note with the canvas's edits, if there are any.
    fn commit_now(&mut self, cx: &mut Context<Self>) -> Option<String> {
        self.commit_task = None;
        self.first_edit = None;
        if !self.dirty {
            return None;
        }
        let kept = self.kept.as_ref()?;
        self.dirty = false;
        let editor = &self.canvas.read(cx).editor;
        let store = editor.store();
        let shapes = store.shapes();
        let pages: Vec<PageRecord> = store.pages().to_vec();
        let extras = drawing::preview::save_extras(shapes, &pages);
        let text = serialize_drawing_cached(
            Kept { frontmatter: &kept.frontmatter, notes: &kept.notes, unknown: &kept.unknown },
            shapes,
            &pages,
            &extras,
            &mut self.records,
        );
        self.written = Some(text.clone());
        Some(text)
    }

    /// After edits, the embed preview most likely needed renders in the background.
    fn warm(&mut self) {
        if !std::mem::take(&mut self.edited) {
            return;
        }
        let path = self.location.absolute();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(2500));
            let Ok(content) = std::fs::read_to_string(&path) else { return };
            if let Some(summary) = note_model::embeds::drawing_summary(&content) {
                let width = (summary.width + drawing::preview_cache::PADDING * 2.0).min(720.0);
                let tier = drawing::preview_cache::tier(width, 2.0);
                previews::service().request(drawing::preview::Slot { path, tier, frame: None }, Box::new(|_| {}));
            }
        });
    }

    /// Exports the selection (with frame contents), or the page, as Electron's export menu does.
    pub fn export(&mut self, kind: Export, cx: &mut Context<Self>) {
        let canvas = self.canvas.read(cx);
        let shapes = canvas.editor.export_shapes();
        let images = canvas.images();
        let vault = self.location.vault.clone();
        let name = self.location.title();
        let task = cx.background_executor().spawn(async move {
            let lookup = |src: &str| images.get(src);
            match kind {
                Export::CopyPng | Export::SavePng => {
                    drawing::preview::export_png(&shapes, 2.0, true, tiles::paint_cache(), &lookup).map(ExportData::Png)
                }
                Export::CopySvg | Export::SaveSvg => {
                    let data_url = |src: &str| {
                        use base64::Engine as _;
                        let bytes = std::fs::read(vault.join(src)).ok()?;
                        let mime = match src.rsplit('.').next()?.to_lowercase().as_str() {
                            "png" => "image/png",
                            "jpg" | "jpeg" => "image/jpeg",
                            "gif" => "image/gif",
                            "webp" => "image/webp",
                            _ => return None,
                        };
                        Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
                    };
                    drawing::preview::export_svg(&shapes, true, tiles::paint_cache(), &data_url).map(ExportData::Svg)
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let Some(data) = task.await else {
                let _ = this.update(cx, |this, cx| this.show_status("Nothing to export".into(), cx));
                return;
            };
            let _ = this.update(cx, |this, cx| match (kind, data) {
                (Export::CopyPng, ExportData::Png(bytes)) => {
                    clipboard::write_png(bytes, cx);
                    this.show_status("Copied as PNG".into(), cx);
                }
                (Export::CopySvg, ExportData::Svg(svg)) => {
                    clipboard::write(&svg, cx);
                    this.show_status("Copied as SVG".into(), cx);
                }
                (_, data) => this.save_export(&name, data, cx),
            });
        })
        .detach();
    }

    /// Asks where to save an export (verification runs write to `NOTOLIBRA_DRAWING_EXPORT_DIR` without asking).
    fn save_export(&mut self, name: &str, data: ExportData, cx: &mut Context<Self>) {
        let (extension, bytes) = match data {
            ExportData::Png(bytes) => ("png", bytes),
            ExportData::Svg(svg) => ("svg", svg.into_bytes()),
        };
        let file = format!("{name}.{extension}");
        if let Some(dir) = std::env::var_os("NOTOLIBRA_DRAWING_EXPORT_DIR") {
            let path = std::path::PathBuf::from(dir).join(&file);
            let message = match std::fs::write(&path, &bytes) {
                Ok(()) => format!("Exported {}", extension.to_uppercase()),
                Err(error) => format!("Export failed: {error}"),
            };
            self.show_status(message, cx);
            return;
        }
        let directory = dirs_home().join("Downloads");
        let receiver = cx.prompt_for_new_path(&directory, Some(&file));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = receiver.await else { return };
            let message = match std::fs::write(&path, &bytes) {
                Ok(()) => format!("Exported {}", extension.to_uppercase()),
                Err(error) => format!("Export failed: {error}"),
            };
            let _ = this.update(cx, |this, cx| this.show_status(message, cx));
        })
        .detach();
    }

    /// Insert image…: an open panel (verification runs name the files in `NOTOLIBRA_TEST_FILE_CHOOSER`).
    pub fn insert_image(&mut self, cx: &mut Context<Self>) {
        let canvas = self.canvas.clone();
        if let Some(paths) = std::env::var_os("NOTOLIBRA_TEST_FILE_CHOOSER") {
            let files: Vec<(String, Vec<u8>)> = std::env::split_paths(&paths)
                .filter_map(|p| Some((p.file_name()?.to_string_lossy().into_owned(), std::fs::read(&p).ok()?)))
                .collect();
            canvas.update(cx, |canvas, cx| canvas.insert_image_bytes(files, None, cx));
            return;
        }
        let receiver =
            cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Insert".into()) });
        cx.spawn(async move |_, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else { return };
            let files: Vec<(String, Vec<u8>)> =
                paths.iter().filter_map(|p| Some((p.file_name()?.to_string_lossy().into_owned(), std::fs::read(p).ok()?))).collect();
            let _ = canvas.update(cx, |canvas, cx| canvas.insert_image_bytes(files, None, cx));
        })
        .detach();
    }

    /// Shows the link field (`Note`, `[[Note]]` or a URL), filled with the current link.
    pub fn edit_link(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            gpui_kit::component::input::InputState::new(window, cx).placeholder("Note name, [[Note]] or https://…").default_value(value)
        });
        input.update(cx, |state, cx| state.focus(window, cx));
        self.linking = Some(input);
        cx.notify();
    }

    /// Renames a page in place in the top bar; Enter saves, Escape cancels.
    pub fn rename_page(&mut self, id: String, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| gpui_kit::component::input::InputState::new(window, cx).default_value(name));
        input.update(cx, |state, cx| state.focus(window, cx));
        cx.subscribe_in(&input, window, move |this, input, event: &gpui_kit::component::input::InputEvent, window, cx| match event {
            gpui_kit::component::input::InputEvent::PressEnter { .. } | gpui_kit::component::input::InputEvent::Blur => {
                let value = input.read(cx).value().to_string();
                let id = id.clone();
                if this.renaming.take().is_some() {
                    this.canvas.update(cx, |canvas, cx| {
                        canvas.editor.rename_page(&id, &value);
                        canvas.after(cx);
                    });
                    let focus = this.canvas.read(cx).focus_handle().clone();
                    window.focus(&focus, cx);
                }
                cx.notify();
            }
            _ => {}
        })
        .detach();
        self.renaming = Some((String::new(), input));
        cx.notify();
    }
}

fn dirs_home() -> std::path::PathBuf {
    std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default()
}

/// Copy and export choices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Export {
    CopyPng,
    CopySvg,
    SavePng,
    SaveSvg,
}

enum ExportData {
    Png(Vec<u8>),
    Svg(String),
}

/// Registers the drawing fonts with gpui, for chrome that names them (the
/// style panel's font choices), and what `app_core` asks of drawings: their
/// record format and new note (`crate::note_applet`), their tool letters
/// ([`register_keys`]) and embed previews ([`previews::register`]).
pub fn init(cx: &mut App) {
    crate::note_applet::register_record_format("drawing", &drawing::merge::DrawingFormat);
    crate::note_applet::register_template("drawing", drawing::format::empty_drawing);
    register_keys();
    previews::register();
    let fonts: Vec<std::borrow::Cow<'static, [u8]>> = canvas_core::text::bundled_fonts().map(std::borrow::Cow::Borrowed).collect();
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        log::warn!("drawing: fonts not loaded: {error:#}");
    }
}

/// The tool letters, listed in the keymap (`app_core::keymap::display`).
pub fn register_keys() {
    use app_core::keymap::display;
    display::add("drawing", display::tools(drawing::editor::TOOL_KEYS.iter().map(|(key, _, title)| (*key, *title))));
}

impl NoteApplet for DrawingView {
    fn load(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.written.as_deref() == Some(text) {
            return;
        }
        match parse_drawing(text) {
            Ok(parsed) => {
                let initial = self.kept.is_none() && self.written.is_none();
                let empty = parsed.shapes.is_empty();
                self.kept = Some(KeptOwned {
                    frontmatter: parsed.frontmatter.clone(),
                    notes: parsed.notes.clone(),
                    unknown: parsed.unknown.clone(),
                });
                self.written = Some(text.to_owned());
                self.dirty = false;
                self.error = None;
                self.canvas.update(cx, |canvas, cx| {
                    canvas.editor.load(parsed.shapes, parsed.pages);
                    if initial && empty && !canvas.editor.readonly() {
                        canvas.editor.set_tool(drawing::editor::Tool::Draw, None);
                    }
                    // A load isn't an edit.
                    canvas.editor.take_changes();
                    canvas.after(cx);
                });
            }
            Err(error) => {
                self.kept = None;
                self.error = Some(error.to_string());
                self.canvas.update(cx, |canvas, _| canvas.editor.set_readonly(true));
            }
        }
        cx.notify();
    }

    fn commit(&mut self, cx: &mut Context<Self>) -> Option<String> {
        self.commit_now(cx)
    }

    fn pending(&self) -> bool {
        self.dirty
    }

    fn set_editable(&mut self, editable: bool, cx: &mut Context<Self>) {
        self.editable = editable;
        let readonly = !editable || self.error.is_some();
        self.canvas.update(cx, |canvas, cx| {
            canvas.editor.set_readonly(readonly);
            canvas.after(cx);
        });
        cx.notify();
    }

    fn set_path(&mut self, note: &str, cx: &mut Context<Self>) {
        self.location.note = note.to_owned();
        self.canvas.update(cx, |canvas, _| canvas.location.note = note.to_owned());
    }

    fn release(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.commit_now(cx) {
            cx.emit(NoteAppletEvent::Changed(text));
        }
        self.canvas.update(cx, |canvas, cx| canvas.release_later(cx));
        self.warm();
    }
}

impl Focusable for DrawingView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.canvas.read(cx).focus_handle().clone()
    }
}

impl Render for DrawingView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        chrome::render(self, window, cx)
    }
}
