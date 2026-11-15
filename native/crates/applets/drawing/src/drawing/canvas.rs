//! The drawing's canvas: the headless editor (`drawing::editor`), its input,
//! and the element that paints a frame (`editor.ts`'s `draw`).
//!
//! - **Its own view.** Camera moves and gestures redraw this view only; the
//!   floating chrome is the hosting `DrawingView`, told when what it shows
//!   changes ([`CanvasEvent::Ui`]).
//! - **Committed shapes are tiles** (`super::tiles`), rendered off the UI
//!   thread and drawn as images, so a frame's cost doesn't grow with the
//!   drawing. Shapes the current gesture creates or transforms (the editor's
//!   `live` set) leave the tiles and draw as one picture rendered here each
//!   time they change (a stroke being drawn repaints one shape per pointer
//!   move, however large the drawing, as the Electron overlay canvas does).
//! - **Selection, handles, guides, the brush, link badges, the laser and the
//!   grid** are drawn in window space each frame, at a constant screen size.
//! - **Text** edits in place (`super::field`): the field paints the shape's
//!   text with the caret's lines showing their source, the tiles paint the
//!   shape without it.
//! - **Input** goes to the editor in canvas points: pointer (with pen
//!   pressure from AppKit's tablet events), wheel, pinch, keys, and the
//!   clipboard (in-process during verification runs).

use super::field::{FieldKey, TextField, field_key};
use super::tiles::{Scene, TileLayer, paint_cache};
use crate::note_applet::NoteLocation;
use canvas_core::geom::{Point, Rect, expand, overlaps, union};
use canvas_core::raster::{Rgba, kurbo};
use drawing::editor::{Cursor, Editor, Handle, KeyInput, PointerInput, PointerKind, Request};
use drawing::field::field_geometry;
use drawing::geometry::{arrow_curve, local_bounds, visual_bounds};
use drawing::model::{DARK_PALETTE, GeoKind, Shape, ShapeKind};
use drawing::render::{SceneOptions, render_paint};
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// What the canvas tells the drawing view.
pub enum CanvasEvent {
    /// Something the chrome shows changed (tool, selection, style, zoom, pages…).
    Ui,
    /// The drawing changed by an edit (to be saved).
    Edited,
    /// A request the view handles (links, the context menu).
    Request(Request),
    /// A status line to show briefly (“Copied as PNG”).
    Status(String),
}

impl EventEmitter<CanvasEvent> for DrawingCanvas {}

/// Decoded image attachments, shared with the tile workers.
#[derive(Default)]
pub struct ImageStore {
    images: Mutex<HashMap<String, Option<Arc<canvas_core::raster::Pixmap>>>>,
}

impl ImageStore {
    pub fn get(&self, src: &str) -> Option<Arc<canvas_core::raster::Pixmap>> {
        self.images.lock().expect("images").get(src).cloned().flatten()
    }
}

/// The live shapes' picture: rendered for one set of shapes at one camera.
struct Overlay {
    key: (Vec<usize>, u64, u64, u64),
    image: Arc<RenderImage>,
    /// The page rectangle it covers.
    rect: Rect,
}

pub struct DrawingCanvas {
    pub editor: Editor,
    pub location: NoteLocation,
    focus: FocusHandle,
    tiles: TileLayer,
    images: Arc<ImageStore>,
    loading: HashSet<String>,
    /// The canvas's bounds last frame (window points).
    pub bounds: Bounds<Pixels>,
    scene_key: (u64, String, Vec<String>, Option<String>, usize),
    overlay: Option<Overlay>,
    field_overlay: Option<Overlay>,
    retired: Vec<Arc<RenderImage>>,
    pub field: Option<TextField>,
    /// When Space went down and the camera then, for Vim mode's tapped
    /// leader (a press of the pointer meanwhile makes it a pan).
    space_at: Option<(Instant, (f64, f64, f64))>,
    /// The pointer that pressed on the canvas, until released.
    pressed: Option<MouseButton>,
    ui_seen: u64,
    started: Instant,
    /// Frame times of paints, for measurements.
    pub paint_times: Vec<f32>,
    /// The shapes the editor last reported changed by the user.
    pub edited: bool,
    /// The window it last painted in, to free its pictures from the GPU atlas when released.
    window: Option<AnyWindowHandle>,
    /// The display's pixels per point, last frame.
    device: f32,
    _wake: Task<()>,
}

/// Milliseconds since the canvas opened, the editor's clock.
fn now(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

impl DrawingCanvas {
    pub fn new(location: NoteLocation, cx: &mut Context<Self>) -> Self {
        let images = Arc::new(ImageStore::default());
        let (send, mut receive) = futures::channel::mpsc::unbounded::<()>();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = send.unbounded_send(());
        });
        let task = cx.spawn(async move |this, cx| {
            use futures::StreamExt as _;
            while receive.next().await.is_some() {
                // Several finished tiles arrive as one redraw.
                while let Ok(()) = receive.try_recv() {}
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let source = images.clone();
        let tiles = TileLayer::new(Arc::new(move |src: &str| source.get(src)), wake);
        let mut editor = Editor::new();
        editor.load(Vec::new(), Vec::new());
        Self {
            editor,
            location,
            focus: cx.focus_handle(),
            tiles,
            images,
            loading: HashSet::new(),
            bounds: Bounds::default(),
            scene_key: (u64::MAX, String::new(), Vec::new(), None, 0),
            overlay: None,
            field_overlay: None,
            retired: Vec::new(),
            field: None,
            space_at: None,
            pressed: None,
            ui_seen: 0,
            started: Instant::now(),
            paint_times: Vec::new(),
            edited: false,
            window: None,
            device: 2.0,
            _wake: task,
        }
    }

    /// Whether every tile showing the view is current (for measurements).
    pub fn tiles_ready(&self) -> bool {
        self.tiles.current(self.editor.view(), self.editor.camera().z * self.device as f64)
    }

    /// The editor's clock: milliseconds since the canvas opened.
    pub fn clock(&self) -> f64 {
        now(self.started)
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// After every editor call: report changes, act on requests, redraw.
    pub fn after(&mut self, cx: &mut Context<Self>) {
        for change in self.editor.take_changes() {
            if change.source == canvas_core::history::Source::User {
                self.edited = true;
                cx.emit(CanvasEvent::Edited);
            }
        }
        for request in self.editor.take_requests() {
            match request {
                Request::EditingStarted(id) => self.open_field(&id),
                Request::EditingFinished => {
                    self.field = None;
                    self.field_overlay = None;
                }
                other => cx.emit(CanvasEvent::Request(other)),
            }
        }
        if let Some(field) = &self.field
            && self.editor.editing() != Some(field.id.as_str())
        {
            self.field = None;
        }
        if self.editor.ui_version() != self.ui_seen {
            self.ui_seen = self.editor.ui_version();
            cx.emit(CanvasEvent::Ui);
        }
        cx.notify();
    }

    fn open_field(&mut self, id: &str) {
        let Some(shape) = self.editor.store().get_arc(id).cloned() else { return };
        let Some(frame) = drawing::field::text_frame(&shape) else { return };
        // A double-click puts the caret where it landed; otherwise it goes to the end.
        let caret = self.editor.take_editing_point().and_then(|screen| {
            let page = self.editor.screen_to_page(screen);
            let local = drawing::geometry::to_local(&shape, page);
            field_geometry(&shape, &frame.text, (frame.text.len(), frame.text.len())).map(|g| g.offset_at(local))
        });
        let auto_pair = true;
        self.field = Some(TextField::new(id.to_owned(), &frame.text, caret, frame.plain, auto_pair));
    }

    /// Gives the editor the field's text after an edit.
    fn field_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(field) = &self.field {
            let (id, text) = (field.id.clone(), field.text().to_owned());
            self.editor.update_text(&id, &text);
        }
        self.after(cx);
    }

    // ── Images ───────────────────────────────────────────────────────

    /// Starts decoding attachments the page's image shapes name.
    fn load_images(&mut self, cx: &mut Context<Self>) {
        let wanted: Vec<String> = self
            .editor
            .page_shapes()
            .iter()
            .filter_map(|s| if let ShapeKind::Image { src, .. } = &s.kind { Some(src.clone()) } else { None })
            .filter(|src| !self.loading.contains(src))
            .collect();
        for src in wanted {
            self.loading.insert(src.clone());
            let (vault, store) = (self.location.vault.clone(), self.images.clone());
            let task = cx.background_executor().spawn(async move {
                let image = super::previews::load_image(&vault, &src);
                store.images.lock().expect("images").insert(src, image);
            });
            cx.spawn(async move |this, cx| {
                task.await;
                let _ = this.update(cx, |this, cx| {
                    this.tiles.invalidate();
                    this.overlay = None;
                    cx.notify();
                });
            })
            .detach();
        }
    }

    pub fn images(&self) -> Arc<ImageStore> {
        self.images.clone()
    }

    // ── Input ────────────────────────────────────────────────────────

    fn local(&self, position: gpui_kit::Point<Pixels>) -> (f64, f64) {
        (f64::from(position.x - self.bounds.origin.x), f64::from(position.y - self.bounds.origin.y))
    }

    fn input(&self, position: gpui_kit::Point<Pixels>, modifiers: &Modifiers, button: u8) -> PointerInput {
        let (x, y) = self.local(position);
        let (kind, pressure) = tablet_pressure().map_or((PointerKind::Mouse, 0.5), |p| (PointerKind::Pen, p));
        PointerInput {
            x,
            y,
            id: 1,
            kind,
            button,
            pressure,
            shift: modifiers.shift,
            alt: modifiers.alt,
            modifier: modifiers.platform || modifiers.control,
            time: now(self.started),
        }
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.space_at = None;
        let button = match event.button {
            MouseButton::Left => 0,
            MouseButton::Middle => 1,
            MouseButton::Right => 2,
            _ => return,
        };
        let input = self.input(event.position, &event.modifiers, button);
        // Presses in the text field place its caret.
        if button == 0
            && let Some(offset) = self.field_offset(Point { x: input.x, y: input.y })
        {
            let field = self.field.as_mut().expect("field");
            match event.click_count {
                2 => {
                    let text = field.text();
                    let start = text[..offset].rfind(|c: char| !c.is_alphanumeric()).map_or(0, |i| i + 1);
                    let end = text[offset..].find(|c: char| !c.is_alphanumeric()).map_or(text.len(), |i| offset + i);
                    field.set_selection(start, end);
                }
                3 => field.command(editor_core::EditorCommand::SelectLine).then_some(()).unwrap_or(()),
                _ => {
                    let anchor = if event.modifiers.shift { field.selection().0 } else { offset };
                    field.set_selection(anchor, offset);
                    field.anchor = Some(anchor);
                }
            }
            self.pressed = Some(MouseButton::Left);
            cx.notify();
            return;
        }
        if button == 2 {
            self.editor.open_menu(input);
        } else {
            self.pressed = Some(event.button);
            self.editor.pointer_down(input);
        }
        self.after(cx);
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let input = self.input(event.position, &event.modifiers, 0);
        if let Some(anchor) = self.field.as_ref().and_then(|f| f.anchor)
            && event.pressed_button == Some(MouseButton::Left)
        {
            if let Some(offset) = self.field_offset_unbounded(Point { x: input.x, y: input.y }) {
                self.field.as_mut().expect("field").set_selection(anchor, offset);
                cx.notify();
            }
            return;
        }
        self.editor.pointer_move(input);
        self.after(cx);
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let button = match event.button {
            MouseButton::Left => 0,
            MouseButton::Middle => 1,
            _ => return,
        };
        self.pressed = None;
        if let Some(field) = self.field.as_mut()
            && field.anchor.take().is_some()
        {
            return;
        }
        let input = self.input(event.position, &event.modifiers, button);
        self.editor.pointer_up(input);
        if event.click_count == 2 && button == 0 {
            self.editor.double_click(input.point());
        }
        self.after(cx);
    }

    fn scroll(&mut self, event: &ScrollWheelEvent, cx: &mut Context<Self>) {
        let (x, y) = self.local(event.position);
        let delta = event.delta.pixel_delta(px(16.));
        let zoom = event.modifiers.platform || event.modifiers.control;
        if zoom {
            self.tiles.scale_changing();
        }
        self.editor.wheel(-f64::from(delta.x), -f64::from(delta.y), Point { x, y }, zoom, event.modifiers.shift);
        self.after(cx);
    }

    fn pinch(&mut self, event: &PinchEvent, cx: &mut Context<Self>) {
        let (x, y) = self.local(event.position);
        self.tiles.scale_changing();
        let z = self.editor.camera().z * (1.0 + event.delta as f64);
        self.editor.zoom_at(z, Some(Point { x, y }));
        self.after(cx);
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.field.is_none() && event.keystroke.key == "space" && !event.is_held {
            let c = self.editor.camera();
            self.space_at = Some((Instant::now(), (c.x, c.y, c.z)));
        }
        if self.field.is_some() {
            if self.field_vim_key(event, cx) {
                cx.stop_propagation();
                return;
            }
            self.field_key(event, window, cx);
            return;
        }
        let keystroke = &event.keystroke;
        let m = &keystroke.modifiers;
        if m.platform && !m.shift && !m.alt {
            match keystroke.key.as_str() {
                "c" | "x" => {
                    if self.editor.selection().is_empty() {
                        return;
                    }
                    let text = self.editor.copy();
                    super::clipboard::write(&text, cx);
                    if keystroke.key == "x" {
                        self.editor.delete_selection();
                    }
                    cx.stop_propagation();
                    self.after(cx);
                    return;
                }
                "v" => {
                    cx.stop_propagation();
                    self.paste(window, cx);
                    return;
                }
                _ => {}
            }
        }
        if (keystroke.key == "?" || (keystroke.key == "/" && (m.shift || m.platform))) && !m.alt {
            cx.emit(CanvasEvent::Request(Request::MenuClosed));
            cx.stop_propagation();
            cx.emit(CanvasEvent::Status("shortcuts".into()));
            return;
        }
        if let Some(key) = key_input(keystroke)
            && self.editor.key_down(key)
        {
            cx.stop_propagation();
            self.after(cx);
        }
    }

    fn key_up(&mut self, event: &KeyUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "space" {
            self.editor.key_up(" ");
            self.after(cx);
            // Vim mode: a quick tap with no drag is the leader, as in every
            // pane; holding Space and dragging still pans.
            let c = self.editor.camera();
            let tap = self.space_at.take().is_some_and(|(at, camera)| at.elapsed() < crate::vim_layer::TAP && camera == (c.x, c.y, c.z));
            if tap && self.field.is_none() && crate::vim_mode::enabled(cx) {
                crate::vim_layer::leader(window, cx);
            }
        }
    }

    /// Pastes images as attachments, else copied shapes or text.
    pub fn paste(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.readonly() {
            return;
        }
        match super::clipboard::read(cx) {
            Some(super::clipboard::Content::Image { bytes, name }) => self.insert_image_bytes(vec![(name, bytes)], None, cx),
            Some(super::clipboard::Content::Text(text)) => {
                self.editor.paste(&text);
                self.after(cx);
            }
            None => {
                let text = self.editor.clipboard().to_owned();
                self.editor.paste(&text);
                self.after(cx);
            }
        }
    }

    /// Saves images as vault attachments beside the drawing and places them.
    pub fn insert_image_bytes(&mut self, files: Vec<(String, Vec<u8>)>, at: Option<Point>, cx: &mut Context<Self>) {
        let location = self.location.clone();
        let task = cx.background_executor().spawn(async move {
            let mut placed = Vec::new();
            for (name, bytes) in files {
                let size = image::load_from_memory(&bytes).map(|i| (i.width() as f64, i.height() as f64));
                let saved = crate::attachments::save_image(&location.vault, &location.note, &name, &bytes);
                match (size, saved) {
                    (Ok((w, h)), Ok(src)) => placed.push((src, w, h)),
                    (_, Err(error)) => return Err(error),
                    (Err(_), _) => return Err("Only PNG, JPEG, GIF and WebP images can be placed on a drawing.".to_string()),
                }
            }
            Ok(placed)
        });
        cx.spawn(async move |this, cx| {
            let placed = task.await;
            let _ = this.update(cx, |this, cx| match placed {
                Ok(placed) => {
                    this.editor.insert_images(placed, at);
                    this.after(cx);
                }
                Err(error) => cx.emit(CanvasEvent::Status(error)),
            });
        })
        .detach();
    }

    // ── The text field ───────────────────────────────────────────────

    fn editing_shape(&self) -> Option<Arc<Shape>> {
        let id = &self.field.as_ref()?.id;
        self.editor.store().get_arc(id).cloned()
    }

    /// The field's text offset under a canvas point, if the point is in its text box.
    fn field_offset(&self, point: Point) -> Option<usize> {
        let field = self.field.as_ref()?;
        let shape = self.editing_shape()?;
        let page = self.editor.screen_to_page(point);
        let local = drawing::geometry::to_local(&shape, page);
        let geometry = field_geometry(&shape, field.text(), field.range())?;
        let slack = 6.0 / self.editor.camera().z;
        let bounds = geometry
            .rows
            .iter()
            .fold(geometry.bounds, |b, row| union([b, Rect { x: row.left, y: row.top, w: 1.0, h: row.height }]).unwrap_or(b));
        expand(bounds, slack).contains_point(local).then(|| geometry.offset_at(local))
    }

    fn field_offset_unbounded(&self, point: Point) -> Option<usize> {
        let field = self.field.as_ref()?;
        let shape = self.editing_shape()?;
        let local = drawing::geometry::to_local(&shape, self.editor.screen_to_page(point));
        Some(field_geometry(&shape, field.text(), field.range())?.offset_at(local))
    }

    /// Vim mode in the field (`field::TextField::vim_key`): true when the
    /// engine took the key.
    fn field_vim_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let on = crate::vim_mode::enabled(cx);
        let Some(field) = self.field.as_mut() else { return false };
        field.sync_vim(on);
        let clipboard = || crate::vim_mode::read_clipboard(cx);
        match field.vim_key(&event.keystroke, &clipboard) {
            super::field::VimField::Own => false,
            super::field::VimField::Finish => {
                self.editor.finish_editing();
                self.after(cx);
                true
            }
            super::field::VimField::Taken { changed, clipboard } => {
                if let Some(text) = clipboard {
                    crate::vim_mode::write_clipboard(text, cx);
                }
                if changed {
                    self.field_changed(cx);
                } else {
                    cx.notify();
                }
                true
            }
        }
    }

    fn field_key(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.field.as_mut() else { return };
        let Some(action) = field_key(&event.keystroke, field.plain) else { return };
        cx.stop_propagation();
        match action {
            FieldKey::Finish => {
                self.editor.finish_editing();
                self.after(cx);
                return;
            }
            FieldKey::Copy | FieldKey::Cut => {
                let text = field.selected_text();
                if !text.is_empty() {
                    super::clipboard::write(&text, cx);
                }
                if matches!(action, FieldKey::Cut) && field.command(editor_core::EditorCommand::Backspace) {
                    self.field_changed(cx);
                }
                return;
            }
            FieldKey::Paste => {
                if let Some(super::clipboard::Content::Text(text)) = super::clipboard::read(cx)
                    && field.paste(&text)
                {
                    self.field_changed(cx);
                }
                return;
            }
            FieldKey::Command(command) => {
                // Up and Down follow wrapped rows.
                if let editor_core::EditorCommand::LineUp { extend } | editor_core::EditorCommand::LineDown { extend } = command
                    && let Some(shape) = self.editing_shape()
                {
                    let field = self.field.as_mut().expect("field");
                    let down = matches!(command, editor_core::EditorCommand::LineDown { .. });
                    let (anchor, head) = field.selection();
                    if let Some(next) = field_geometry(&shape, field.text(), field.range()).and_then(|g| g.vertical(head, down)) {
                        field.set_selection(if extend { anchor } else { next }, next);
                    } else {
                        let end = if down { field.text().len() } else { 0 };
                        field.set_selection(if extend { anchor } else { end }, end);
                    }
                    cx.notify();
                    return;
                }
                let field = self.field.as_mut().expect("field");
                if field.command(command) {
                    self.field_changed(cx);
                } else {
                    cx.notify();
                }
            }
        }
    }

    // ── Painting ─────────────────────────────────────────────────────

    /// Brings the tile scene up to date with the editor.
    fn sync_scene(&mut self) {
        let live: Vec<String> = {
            let mut live: Vec<String> = self.editor.live().into_iter().collect();
            live.sort();
            live
        };
        let editing = self.editor.editing().map(str::to_owned);
        let erasing = self.editor.erasing().len();
        let key = (self.editor.version(), self.editor.page().to_owned(), live.clone(), editing.clone(), erasing);
        if key == self.scene_key {
            return;
        }
        // Only live shapes changed: the tiles' scene is the same.
        let same_rest = key.1 == self.scene_key.1 && key.2 == self.scene_key.2 && key.3 == self.scene_key.3 && key.4 == self.scene_key.4;
        let page = self.editor.page_shapes();
        if same_rest && !live.is_empty() {
            let current = self.tiles.scene();
            let unchanged = current.shapes.len() + live.len() == page.len()
                && page.iter().filter(|s| !live.contains(&s.id)).zip(current.shapes.iter()).all(|(a, b)| Arc::ptr_eq(a, b));
            if unchanged {
                self.scene_key = key;
                return;
            }
        }
        self.scene_key = key;
        let shapes: Vec<Arc<Shape>> = page.iter().filter(|s| !live.contains(&s.id)).cloned().collect();
        // Free text being edited draws entirely in the field.
        let editing_text =
            editing.as_ref().is_some_and(|id| self.editor.store().get(id).is_some_and(|s| matches!(s.kind, ShapeKind::Text { .. })));
        let shapes = if editing_text { shapes.into_iter().filter(|s| Some(&s.id) != editing.as_ref()).collect() } else { shapes };
        self.tiles.set_scene(Scene::new(self.editor.version(), shapes, editing, self.editor.erasing().clone()));
    }

    /// Renders `shapes` (page units) covering `rect` at `scale` into an image.
    fn picture(
        shapes: &[Arc<Shape>],
        rect: Rect,
        scale: f64,
        images: &ImageStore,
        editing: Option<&str>,
        only_text: bool,
    ) -> Option<Arc<RenderImage>> {
        let (w, h) = ((rect.w * scale).ceil(), (rect.h * scale).ceil());
        if !(w >= 1.0 && h >= 1.0) || w > 8192.0 || h > 8192.0 {
            return None;
        }
        let mut raster = canvas_core::raster::Raster::new(w as u16, h as u16);
        let base = kurbo::Affine::scale(scale) * kurbo::Affine::translate((-rect.x, -rect.y));
        let lookup = |src: &str| images.get(src);
        if only_text {
            for shape in shapes {
                let paint = drawing::paint::paint_shape(shape, &DARK_PALETTE);
                let text = drawing::paint::Paint { ops: paint.ops.into_iter().filter(|op| op.is_text()).collect(), ..paint };
                render_paint(&mut raster, &text, base, &lookup, 1.0, false);
            }
        } else {
            let options = SceneOptions { skip: None, dim: None, editing };
            drawing::render::render_shapes(&mut raster, shapes, rect, base, &DARK_PALETTE, paint_cache(), &lookup, &options);
        }
        let pixmap = raster.finish();
        let buffer = image::RgbaImage::from_raw(pixmap.width() as u32, pixmap.height() as u32, canvas_core::raster::bgra(&pixmap))?;
        Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
    }

    fn page_to_window(&self, point: Point) -> gpui_kit::Point<Pixels> {
        let s = self.editor.page_to_screen(point);
        point_px(self.bounds.origin.x + px(s.x as f32), self.bounds.origin.y + px(s.y as f32))
    }

    fn rect_to_window(&self, rect: Rect) -> Bounds<Pixels> {
        let z = self.editor.camera().z;
        Bounds::new(self.page_to_window(Point { x: rect.x, y: rect.y }), size(px((rect.w * z) as f32), px((rect.h * z) as f32)))
    }

    fn paint_frame(&mut self, bounds: Bounds<Pixels>, hitbox: &Hitbox, window: &mut Window, cx: &mut Context<Self>) {
        let started = Instant::now();
        self.window = Some(window.window_handle());
        self.bounds = bounds;
        for image in self.retired.drain(..) {
            let _ = window.drop_image(image);
        }
        let (w, h) = (f64::from(bounds.size.width), f64::from(bounds.size.height));
        if w > 0.0 && h > 0.0 && (w, h) != self.editor.view_size() {
            self.editor.set_viewport(w, h);
            self.after(cx);
        }
        let (surface, accent) = {
            let colors = ::ui::colors(cx);
            (colors.document, colors.accent)
        };
        window.paint_quad(fill(bounds, surface));
        if self.editor.wants_edge_scroll() && self.editor.edge_scroll_step() {
            self.after(cx);
            window.request_animation_frame();
        }
        self.load_images(cx);
        self.sync_scene();
        let camera = self.editor.camera();
        let view = self.editor.view();
        let device = window.scale_factor();
        self.device = device;
        let selection = Rgba::parse(DARK_PALETTE.selection).unwrap_or(Rgba::WHITE);
        let select_color: Hsla = if accent.a > 0.0 { accent } else { rgba_hsla(selection) };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if self.editor.ui().grid {
                self.paint_grid(bounds, window);
            }
            if self.tiles.paint(bounds, view, camera.z, device, window) {
                window.request_animation_frame();
            }
            self.paint_live(view, device as f64, window);
            self.paint_field(view, device as f64, select_color, window);
            self.paint_selection(select_color, window);
            self.paint_laser(window);
        });
        let cursor = match self.editor.cursor() {
            Cursor::Default => CursorStyle::Arrow,
            Cursor::Pointer => CursorStyle::PointingHand,
            Cursor::Grab => CursorStyle::OpenHand,
            Cursor::Grabbing => CursorStyle::ClosedHand,
            Cursor::Move => CursorStyle::ClosedHand,
            Cursor::Crosshair => CursorStyle::Crosshair,
            Cursor::Text => CursorStyle::IBeam,
            Cursor::Alias => CursorStyle::DragLink,
            Cursor::ResizeEw => CursorStyle::ResizeLeftRight,
            Cursor::ResizeNs => CursorStyle::ResizeUpDown,
            Cursor::ResizeNwse => CursorStyle::ResizeUpLeftDownRight,
            Cursor::ResizeNesw => CursorStyle::ResizeUpRightDownLeft,
        };
        window.set_cursor_style(
            if self.field.is_some() && self.editor.cursor() == Cursor::Default { CursorStyle::IBeam } else { cursor },
            hitbox,
        );
        self.paint_times.push(started.elapsed().as_secs_f32() * 1000.0);
        if self.paint_times.len() > 4096 {
            self.paint_times.drain(..2048);
        }
    }

    /// The live shapes: one picture of the visible part of what they cover.
    fn paint_live(&mut self, view: Rect, device: f64, window: &mut Window) {
        let live = self.editor.live();
        if live.is_empty() {
            if let Some(old) = self.overlay.take() {
                self.retired.push(old.image);
            }
            return;
        }
        let camera = self.editor.camera();
        let scale = camera.z * device;
        // A translate moves every shape by one offset: draw them once as they started and move the picture.
        let (shapes, offset) = match self.editor.translation() {
            Some((initial, offset)) => (initial.to_vec(), offset),
            None => {
                let page = self.editor.page_shapes();
                (page.iter().filter(|s| live.contains(&s.id)).cloned().collect::<Vec<_>>(), (0.0, 0.0))
            }
        };
        // A translate's picture covers half a view more on each side, so moving it still fills the view.
        let translating = self.editor.translation().is_some();
        let reach =
            if translating { Rect { x: view.x - view.w / 2.0, y: view.y - view.h / 2.0, w: view.w * 2.0, h: view.h * 2.0 } } else { view };
        let Some(rect) = union(shapes.iter().map(|s| visual_bounds(s))).and_then(|r| intersect(expand(r, 2.0), reach)) else { return };
        let key = (
            shapes.iter().map(|s| Arc::as_ptr(s) as usize).collect::<Vec<_>>(),
            camera.z.to_bits(),
            (rect.x * 64.0) as u64,
            (rect.y * 64.0) as u64,
        );
        if self.overlay.as_ref().is_none_or(|o| o.key != key) {
            let erased = self.editor.erasing();
            let shapes: Vec<Arc<Shape>> = shapes.into_iter().filter(|s| !erased.contains(&s.id)).collect();
            if let Some(image) = Self::picture(&shapes, rect, scale, &self.images, self.editor.editing(), false) {
                let rect = Rect { x: rect.x, y: rect.y, w: (rect.w * scale).ceil() / scale, h: (rect.h * scale).ceil() / scale };
                if let Some(old) = self.overlay.replace(Overlay { key, image, rect }) {
                    self.retired.push(old.image);
                }
            }
        }
        if let Some(overlay) = &self.overlay {
            let target = self.rect_to_window(Rect { x: overlay.rect.x + offset.0, y: overlay.rect.y + offset.1, ..overlay.rect });
            let _ = window.paint_image(target, target, Corners::default(), overlay.image.clone(), 0, false);
        }
    }

    /// The text field: the shape's text with the caret's lines revealed, the selection and the caret.
    fn paint_field(&mut self, view: Rect, device: f64, selection: Hsla, window: &mut Window) {
        let (Some(field), Some(shape)) = (self.field.as_ref(), self.editing_shape()) else {
            if let Some(old) = self.field_overlay.take() {
                self.retired.push(old.image);
            }
            return;
        };
        let range = field.range();
        let Some(geometry) = field_geometry(&shape, field.text(), range) else { return };
        let camera = self.editor.camera();
        let page = |p: Point| drawing::geometry::to_page(&shape, p.x, p.y);
        // The field's text, as a picture of the shape's text ops with the caret's lines revealed.
        let bounds = local_bounds(&shape);
        let corners = [
            Point { x: geometry.bounds.x - 4.0, y: geometry.bounds.y - 4.0 },
            Point {
                x: geometry.bounds.x + geometry.bounds.w.max(bounds.w) + 40.0,
                y: geometry.bounds.y + geometry.bounds.h.max(bounds.h) + 400.0,
            },
        ];
        let area = union(corners.iter().map(|c| {
            let p = page(*c);
            Rect { x: p.x, y: p.y, w: 0.0, h: 0.0 }
        }))
        .and_then(|r| intersect(expand(r, shape.rotation.abs().max(0.0) * 400.0 + 8.0), view));
        let key =
            (vec![Arc::as_ptr(&shape) as usize, field.text().len(), range.0, range.1], camera.z.to_bits(), field.text().as_ptr() as u64, 0);
        if let Some(area) = area
            && self.field_overlay.as_ref().is_none_or(|o| o.key != key)
        {
            let mut text = (*shape).clone();
            set_text(&mut text, field.text());
            let scale = camera.z * device;
            let image =
                drawing::markdown::with_reveal(Some(range), || Self::picture(&[Arc::new(text)], area, scale, &self.images, None, true));
            if let Some(image) = image {
                let rect = Rect { x: area.x, y: area.y, w: (area.w * scale).ceil() / scale, h: (area.h * scale).ceil() / scale };
                if let Some(old) = self.field_overlay.replace(Overlay { key, image, rect }) {
                    self.retired.push(old.image);
                }
            }
        }
        // The selection under the text, then the text, then the caret.
        let mut tint = selection;
        tint.a = 0.3;
        for rect in geometry.selection_rects(range.0, range.1) {
            let quad = [
                Point { x: rect.x, y: rect.y },
                Point { x: rect.x + rect.w, y: rect.y },
                Point { x: rect.x + rect.w, y: rect.y + rect.h },
                Point { x: rect.x, y: rect.y + rect.h },
            ]
            .map(|p| self.page_to_window(page(p)));
            fill_polygon(window, &quad, tint);
        }
        if let Some(overlay) = &self.field_overlay {
            let target = self.rect_to_window(overlay.rect);
            let _ = window.paint_image(target, target, Corners::default(), overlay.image.clone(), 0, false);
        }
        // Vim's normal mode: a block over the grapheme, the caret colour at
        // 45% so the letter shows through (as in the note editor).
        if let Some((from, to)) = field.vim_block() {
            let mut block = selection;
            block.a = 0.45;
            let rects = geometry.selection_rects(from, to);
            if rects.is_empty() {
                let (top, height) = geometry.caret(from);
                let a = self.page_to_window(page(top));
                let b = self.page_to_window(page(Point { x: top.x, y: top.y + height }));
                stroke_polyline(window, &[a, b], 3.0, block);
            }
            for rect in rects {
                let quad = [
                    Point { x: rect.x, y: rect.y },
                    Point { x: rect.x + rect.w, y: rect.y },
                    Point { x: rect.x + rect.w, y: rect.y + rect.h },
                    Point { x: rect.x, y: rect.y + rect.h },
                ]
                .map(|p| self.page_to_window(page(p)));
                fill_polygon(window, &quad, block);
            }
        } else if range.0 == range.1 && (field.moved.elapsed().as_millis() / 530) % 2 == 0 {
            let (top, height) = geometry.caret(field.selection().1);
            let a = self.page_to_window(page(top));
            let b = self.page_to_window(page(Point { x: top.x, y: top.y + height }));
            stroke_polyline(window, &[a, b], 1.5, selection);
        }
        window.request_animation_frame();
    }

    fn paint_grid(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let camera = self.editor.camera();
        let mut step = drawing::snapping::GRID_SIZE;
        while step * camera.z < 12.0 {
            step *= 4.0;
        }
        let view = self.editor.view();
        let size = (camera.z * 1.4).clamp(1.0, 2.0) as f32;
        let color = hsla(0., 0., 1., 0.12);
        window.paint_layer(bounds, |window| {
            let mut gx = (view.x / step).floor() * step;
            while gx < view.x + view.w {
                let mut gy = (view.y / step).floor() * step;
                while gy < view.y + view.h {
                    let p = self.page_to_window(Point { x: gx, y: gy });
                    window.paint_quad(fill(
                        Bounds::new(point_px(p.x - px(size / 2.), p.y - px(size / 2.)), gpui_kit::size(px(size), px(size))),
                        color,
                    ));
                    gy += step;
                }
                gx += step;
            }
        });
    }

    fn paint_selection(&self, color: Hsla, window: &mut Window) {
        let camera = self.editor.camera();
        // Outlines of selected, hovered and hinted shapes (tldraw's indicators).
        for (id, alpha) in self.editor.indicators() {
            let Some(shape) = self.editor.store().get_arc(&id) else { continue };
            let mut tint = color;
            tint.a = alpha as f32;
            let outline = indicator(shape, camera.z);
            let points: Vec<_> = outline.0.iter().map(|p| self.page_to_window(*p)).collect();
            if outline.1 {
                let mut closed = points.clone();
                if let Some(first) = points.first() {
                    closed.push(*first);
                }
                stroke_polyline(window, &closed, 1.5, tint);
            } else {
                stroke_polyline(window, &points, 1.5, tint);
            }
        }
        // Groups show a dashed box around their members.
        for rect in self.editor.group_boxes() {
            let pad = 6.0 / camera.z;
            let r = expand(rect, pad);
            let corners = [
                Point { x: r.x, y: r.y },
                Point { x: r.x + r.w, y: r.y },
                Point { x: r.x + r.w, y: r.y + r.h },
                Point { x: r.x, y: r.y + r.h },
                Point { x: r.x, y: r.y },
            ]
            .map(|p| self.page_to_window(p));
            dashed_polyline(window, &corners, 1.5, color, 4.0, 3.0);
        }
        if let Some(frame) = self.editor.selection_frame() {
            let r = frame.rect;
            let local = [
                Point { x: r.x, y: r.y },
                Point { x: r.x + r.w, y: r.y },
                Point { x: r.x + r.w, y: r.y + r.h },
                Point { x: r.x, y: r.y + r.h },
                Point { x: r.x, y: r.y },
            ];
            let points: Vec<_> = local
                .iter()
                .map(|p| self.page_to_window(frame.origin.as_ref().map_or(*p, |o| drawing::geometry::to_page(o, p.x, p.y))))
                .collect();
            stroke_polyline(window, &points, 1.5, color);
        }
        if let Some(brush) = self.editor.brush() {
            let target = self.rect_to_window(brush);
            let mut tint = color;
            tint.a = 0.08;
            let mut border = color;
            border.a = 0.9;
            window.paint_quad(fill(target, tint).border_widths(px(1.)).border_color(border));
        }
        for guide in self.editor.guides() {
            let (a, b) = (self.page_to_window(Point { x: guide.x1, y: guide.y1 }), self.page_to_window(Point { x: guide.x2, y: guide.y2 }));
            stroke_polyline(window, &[a, b], 1.0, rgb(0xff5c8a).into());
        }
        // Handles at a constant screen size.
        if self.editor.handles_visible() {
            let rotation = self.editor.selection_frame().map_or(0.0, |f| f.rotation);
            for (handle, at) in self.editor.handles() {
                let center = point_px(self.bounds.origin.x + px(at.x as f32), self.bounds.origin.y + px(at.y as f32));
                match handle {
                    Handle::Insert(_) => {
                        let mut tint = color;
                        tint.a = 0.55;
                        fill_circle(window, center, 3.5, tint);
                    }
                    Handle::Rotate | Handle::Start | Handle::End | Handle::Point(_) | Handle::Bend => {
                        let r = if handle == Handle::Bend { 4.5 } else { 5.0 };
                        fill_circle(window, center, r, gpui_kit::white());
                        stroke_circle(window, center, r, 1.5, color);
                    }
                    Handle::Corner(_) => {
                        let (s, c) = (rotation.sin() as f32, rotation.cos() as f32);
                        let corner = |x: f32, y: f32| point_px(center.x + px(x * c - y * s), center.y + px(x * s + y * c));
                        let quad = [corner(-4., -4.), corner(4., -4.), corner(4., 4.), corner(-4., 4.)];
                        fill_polygon(window, &quad, gpui_kit::white());
                        let mut closed = quad.to_vec();
                        closed.push(quad[0]);
                        stroke_polyline(window, &closed, 1.5, color);
                    }
                }
            }
        }
        // Link badges: a small chain button beside each visible linked shape.
        for (_, at) in self.editor.link_badges() {
            let center = point_px(self.bounds.origin.x + px(at.x as f32), self.bounds.origin.y + px(at.y as f32));
            let badge = Bounds::new(point_px(center.x - px(10.), center.y - px(10.)), size(px(20.), px(20.)));
            window.paint_quad(
                fill(badge, hsla(232. / 360., 0.15, 0.19, 0.92)).corner_radii(px(5.)).border_widths(px(1.)).border_color(color),
            );
            let link = |x: f32, y: f32| Bounds::new(point_px(center.x + px(x), center.y + px(y)), size(px(6.), px(5.)));
            for b in [link(-6., -1.), link(0., -4.)] {
                window.paint_quad(outline(b, gpui_kit::white(), BorderStyle::Solid).corner_radii(px(2.5)).border_widths(px(1.6)));
            }
        }
    }

    fn paint_laser(&mut self, window: &mut Window) {
        let trail = self.editor.laser(now(self.started));
        if trail.is_empty() {
            return;
        }
        for pair in trail.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let life = b.1 as f32;
            stroke_polyline(window, &[self.page_to_window(a.0), self.page_to_window(b.0)], 2.0 + life * 5.0, hsla(0., 1., 0.625, life));
        }
        // Keep animating until the trail fades.
        window.request_animation_frame();
    }

    /// Frees the pictures from the GPU atlas once the view is let go of (unloading, closing).
    pub fn release_later(&mut self, cx: &mut Context<Self>) {
        let Some(handle) = self.window else { return };
        let canvas = cx.entity();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| canvas.update(cx, |canvas, _| canvas.release(window)));
        });
    }

    /// Lets go of the tiles' and overlays' pictures (the view is unloading).
    pub fn release(&mut self, window: &mut Window) {
        self.tiles.release(window);
        for image in self.retired.drain(..).chain(self.overlay.take().map(|o| o.image)).chain(self.field_overlay.take().map(|o| o.image)) {
            let _ = window.drop_image(image);
        }
    }
}

fn set_text(shape: &mut Shape, value: &str) {
    match &mut shape.kind {
        ShapeKind::Text { text, .. } | ShapeKind::Note { text, .. } => *text = value.to_owned(),
        ShapeKind::Geo { label, .. } | ShapeKind::Arrow { label, .. } => *label = value.to_owned(),
        ShapeKind::Frame { name, .. } => *name = value.to_owned(),
        _ => {}
    }
}

fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let (x1, y1) = ((a.x + a.w).min(b.x + b.w), (a.y + a.h).min(b.y + b.h));
    (x1 > x0 && y1 > y0 && overlaps(a, b)).then_some(Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 })
}

/// A shape's indicator outline in page space (`drawIndicator`) and whether it closes.
fn indicator(shape: &Shape, zoom: f64) -> (Vec<Point>, bool) {
    let to_page = |x: f64, y: f64| drawing::geometry::to_page(shape, x, y);
    match &shape.kind {
        ShapeKind::Geo { geo: GeoKind::Ellipse, w, h, .. } => (
            (0..64)
                .map(|i| {
                    let a = i as f64 / 64.0 * std::f64::consts::TAU;
                    to_page(w / 2.0 + a.cos() * w / 2.0, h / 2.0 + a.sin() * h / 2.0)
                })
                .collect(),
            true,
        ),
        ShapeKind::Arrow { dx, dy, bend, .. } => {
            let (points, _) = arrow_curve(*dx, *dy, *bend);
            (points.chunks(2).map(|p| to_page(p[0], p[1])).collect(), false)
        }
        ShapeKind::Line { points, .. } => (points.chunks(2).map(|p| to_page(p[0], p[1])).collect(), false),
        _ => {
            let b = local_bounds(shape);
            let pad = if matches!(shape.kind, ShapeKind::Draw { .. } | ShapeKind::Highlight { .. }) { 2.0 / zoom } else { 0.0 };
            let (x0, y0, x1, y1) = (b.x - pad, b.y - pad, b.x + b.w + pad, b.y + b.h + pad);
            (vec![to_page(x0, y0), to_page(x1, y0), to_page(x1, y1), to_page(x0, y1)], true)
        }
    }
}

fn point_px(x: Pixels, y: Pixels) -> gpui_kit::Point<Pixels> {
    gpui_kit::point(x, y)
}

fn rgba_hsla(color: Rgba) -> Hsla {
    gpui_kit::Rgba { r: color.r as f32 / 255., g: color.g as f32 / 255., b: color.b as f32 / 255., a: color.a as f32 / 255. }.into()
}

fn stroke_polyline(window: &mut Window, points: &[gpui_kit::Point<Pixels>], width: f32, color: Hsla) {
    if points.len() < 2 {
        return;
    }
    let mut builder = PathBuilder::stroke(px(width));
    builder.move_to(points[0]);
    for point in &points[1..] {
        builder.line_to(*point);
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn dashed_polyline(window: &mut Window, points: &[gpui_kit::Point<Pixels>], width: f32, color: Hsla, on: f32, off: f32) {
    if points.len() < 2 {
        return;
    }
    let mut builder = PathBuilder::stroke(px(width)).dash_array(&[px(on), px(off)]);
    builder.move_to(points[0]);
    for point in &points[1..] {
        builder.line_to(*point);
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn fill_polygon(window: &mut Window, points: &[gpui_kit::Point<Pixels>], color: Hsla) {
    let mut builder = PathBuilder::fill();
    builder.add_polygon(points, true);
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn circle_points(center: gpui_kit::Point<Pixels>, r: f32) -> Vec<gpui_kit::Point<Pixels>> {
    (0..=24)
        .map(|i| {
            let a = i as f32 / 24. * std::f32::consts::TAU;
            point_px(center.x + px(a.cos() * r), center.y + px(a.sin() * r))
        })
        .collect()
}

fn fill_circle(window: &mut Window, center: gpui_kit::Point<Pixels>, r: f32, color: Hsla) {
    fill_polygon(window, &circle_points(center, r), color);
}

fn stroke_circle(window: &mut Window, center: gpui_kit::Point<Pixels>, r: f32, width: f32, color: Hsla) {
    stroke_polyline(window, &circle_points(center, r), width, color);
}

/// The DOM's `event.key` (lowercased) and `event.code` for a gpui keystroke, as `keyDown` reads them.
pub fn key_input(keystroke: &Keystroke) -> Option<KeyInput> {
    let m = &keystroke.modifiers;
    let named = match keystroke.key.as_str() {
        "escape" => Some("escape"),
        "enter" => Some("enter"),
        "backspace" => Some("backspace"),
        "delete" => Some("delete"),
        "tab" => Some("tab"),
        "left" => Some("arrowleft"),
        "right" => Some("arrowright"),
        "up" => Some("arrowup"),
        "down" => Some("arrowdown"),
        "space" => Some(" "),
        _ => None,
    };
    let key = match named {
        Some(name) => name.to_owned(),
        // The character the key produces (⇧] is `}`), but letters by their key so ⌥ doesn't change them.
        None if keystroke.key.chars().all(|c| c.is_ascii_alphabetic()) => keystroke.key.to_lowercase(),
        None => keystroke.key_char.clone().filter(|c| !c.is_empty() && !m.alt).unwrap_or_else(|| keystroke.key.clone()).to_lowercase(),
    };
    let code = match keystroke.key.as_str() {
        k if k.len() == 1 && k.chars().all(|c| c.is_ascii_alphabetic()) => format!("Key{}", k.to_uppercase()),
        k if k.len() == 1 && k.chars().all(|c| c.is_ascii_digit()) => format!("Digit{k}"),
        k => k.to_owned(),
    };
    Some(KeyInput { key, code, modifier: m.platform || m.control, shift: m.shift, alt: m.alt })
}

/// The pressure of the current AppKit event when it comes from a pen (tablet), else `None`.
#[cfg(target_os = "macos")]
fn tablet_pressure() -> Option<f64> {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    // SAFETY: reading the current event's subtype and pressure on the main thread.
    unsafe {
        let app: *mut AnyObject = msg_send![objc2::class!(NSApplication), sharedApplication];
        let event: *mut AnyObject = msg_send![app, currentEvent];
        if event.is_null() {
            return None;
        }
        let kind: usize = msg_send![event, type];
        // Mouse events (1–7, 25–27) carry a subtype; 1 is NSEventSubtypeTabletPoint.
        if !matches!(kind, 1..=7 | 25..=27) {
            return None;
        }
        let subtype: i16 = msg_send![event, subtype];
        if subtype != 1 {
            return None;
        }
        let pressure: f32 = msg_send![event, pressure];
        Some(pressure.clamp(0.0, 1.0) as f64)
    }
}

#[cfg(not(target_os = "macos"))]
fn tablet_pressure() -> Option<f64> {
    None
}

impl Focusable for DrawingCanvas {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for DrawingCanvas {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("drawing-canvas")
            // `VimText` while a shape's text is edited: Vim mode's keys stay out.
            .key_context(if self.editor.editing().is_some() { "DrawingCanvas VimText" } else { "DrawingCanvas" })
            .track_focus(&self.focus)
            .size_full()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| this.key_down(event, window, cx)))
            .on_key_up(cx.listener(|this, event: &KeyUpEvent, window, cx| this.key_up(event, window, cx)))
            // Images dropped from Finder become attachments placed where they land.
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if this.editor.readonly() {
                    return;
                }
                let (x, y) = this.local(window.mouse_position());
                let at = this.editor.screen_to_page(Point { x, y });
                let files: Vec<(String, Vec<u8>)> = paths
                    .paths()
                    .iter()
                    .filter(|p| {
                        p.extension()
                            .is_some_and(|e| matches!(e.to_string_lossy().to_lowercase().as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp"))
                    })
                    .filter_map(|p| Some((p.file_name()?.to_string_lossy().into_owned(), std::fs::read(p).ok()?)))
                    .collect();
                if !files.is_empty() {
                    this.insert_image_bytes(files, Some(at), cx);
                }
            }))
            .child(CanvasElement { canvas: cx.entity().downgrade() })
    }
}

struct CanvasElement {
    canvas: WeakEntity<DrawingCanvas>,
}

impl IntoElement for CanvasElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for CanvasElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) -> Self::PrepaintState {
        Some(window.insert_hitbox(bounds, HitboxBehavior::Normal))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        state: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(hitbox) = state.take() else { return };
        let Some(canvas) = self.canvas.upgrade() else { return };
        canvas.update(cx, |canvas, cx| canvas.paint_frame(bounds, &hitbox, window, cx));
        let focus = canvas.read(cx).focus.clone();
        if canvas.read(cx).field.is_some() {
            window.handle_input(&focus, ElementInputHandler::new(bounds, canvas.clone()), cx);
        }
        window.on_mouse_event({
            let (canvas, hitbox) = (canvas.clone(), hitbox.clone());
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) {
                    canvas.update(cx, |canvas, cx| canvas.mouse_down(event, window, cx));
                    cx.stop_propagation();
                }
            }
        });
        window.on_mouse_event({
            let (canvas, hitbox) = (canvas.clone(), hitbox.clone());
            move |event: &MouseMoveEvent, phase, window, cx| {
                // A pressed pointer keeps the canvas until release (pointer capture).
                let pressed = canvas.read(cx).pressed.is_some();
                if (pressed && phase == DispatchPhase::Capture) || (!pressed && phase == DispatchPhase::Bubble && hitbox.is_hovered(window))
                {
                    canvas.update(cx, |canvas, cx| canvas.mouse_move(event, window, cx));
                }
            }
        });
        window.on_mouse_event({
            let canvas = canvas.clone();
            move |event: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && canvas.read(cx).pressed.is_some() {
                    canvas.update(cx, |canvas, cx| canvas.mouse_up(event, window, cx));
                }
            }
        });
        window.on_mouse_event({
            let (canvas, hitbox) = (canvas.clone(), hitbox.clone());
            move |event: &ScrollWheelEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) {
                    canvas.update(cx, |canvas, cx| canvas.scroll(event, cx));
                    cx.stop_propagation();
                }
            }
        });
        window.on_mouse_event({
            let (canvas, hitbox) = (canvas.clone(), hitbox.clone());
            move |event: &PinchEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && (hitbox.is_hovered(window) || hitbox.bounds.contains(&event.position)) {
                    canvas.update(cx, |canvas, cx| canvas.pinch(event, cx));
                    cx.stop_propagation();
                }
            }
        });
    }
}

impl EntityInputHandler for DrawingCanvas {
    fn text_for_range(
        &mut self,
        range: std::ops::Range<usize>,
        adjusted: &mut Option<std::ops::Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let field = self.field.as_ref()?;
        let (from, to) = (field.from_utf16(range.start), field.from_utf16(range.end));
        *adjusted = Some(field.to_utf16(from)..field.to_utf16(to));
        Some(field.text()[from..to].to_owned())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let field = self.field.as_ref()?;
        let (anchor, head) = field.selection();
        let (from, to) = (field.to_utf16(anchor.min(head)), field.to_utf16(anchor.max(head)));
        Some(UTF16Selection { range: from..to, reversed: head < anchor })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<std::ops::Range<usize>> {
        let field = self.field.as_ref()?;
        field.marked.as_ref().map(|m| field.to_utf16(m.start)..field.to_utf16(m.end))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        if let Some(field) = self.field.as_mut() {
            field.marked = None;
        }
    }

    fn replace_text_in_range(&mut self, range: Option<std::ops::Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.field.as_mut().filter(|f| f.takes_text()) else { return };
        let range = match (field.marked.take(), range) {
            (Some(marked), _) => marked,
            (None, Some(range)) => field.from_utf16(range.start)..field.from_utf16(range.end),
            (None, None) => {
                if field.insert(text) {
                    self.field_changed(cx);
                }
                return;
            }
        };
        if field.replace(range, text) {
            self.field_changed(cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        text: &str,
        selected: Option<std::ops::Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.field.as_mut().filter(|f| f.takes_text()) else { return };
        let range = match (field.marked.clone(), range) {
            (Some(marked), _) => marked,
            (None, Some(range)) => field.from_utf16(range.start)..field.from_utf16(range.end),
            (None, None) => field.range().0..field.range().1,
        };
        let phase = if field.marked.is_some() { editor_core::CompositionPhase::Update } else { editor_core::CompositionPhase::Start };
        let selected = selected.map(|s| {
            let units: Vec<usize> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
            let byte = |unit: usize| {
                let mut count = 0;
                for (i, c) in text.char_indices() {
                    if count >= unit {
                        return i;
                    }
                    count += c.len_utf16();
                }
                let _ = &units;
                text.len()
            };
            (byte(s.start), byte(s.end))
        });
        if field.compose(range, text, selected, phase) {
            self.field_changed(cx);
        }
    }

    fn bounds_for_range(
        &mut self,
        range: std::ops::Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let field = self.field.as_ref()?;
        let shape = self.editing_shape()?;
        let geometry = field_geometry(&shape, field.text(), field.range())?;
        let (top, height) = geometry.caret(field.from_utf16(range.start));
        let a = self.page_to_window(drawing::geometry::to_page(&shape, top.x, top.y));
        let z = self.editor.camera().z as f32;
        Some(Bounds::new(a, size(px(2.), px(height as f32 * z))))
    }

    fn character_index_for_point(&mut self, point: gpui_kit::Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let (x, y) = self.local(point);
        let offset = self.field_offset_unbounded(Point { x, y })?;
        Some(self.field.as_ref()?.to_utf16(offset))
    }
}

#[cfg(test)]
mod tests {
    use super::key_input;
    use gpui_kit::Keystroke;

    #[test]
    fn keys_read_as_the_dom_reads_them() {
        let key = |s: &str| key_input(&Keystroke::parse(s).unwrap()).unwrap();
        assert_eq!((key("v").key.as_str(), key("v").code.as_str()), ("v", "KeyV"));
        assert_eq!(key("shift-d").key, "d");
        assert!(key("shift-d").shift);
        assert_eq!(key("left").key, "arrowleft");
        assert_eq!(key("space").key, " ");
        assert_eq!(key("shift-1").code, "Digit1");
        assert!(key("cmd-z").modifier);
        assert_eq!(key("alt-a").code, "KeyA");
    }
}
