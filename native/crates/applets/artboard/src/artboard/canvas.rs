//! The board: the editor (`artboard::ArtboardEditor`), its input, and the
//! element that paints a frame (`src/artboard/render.ts`'s `renderScene`).
//!
//! - **Its own view.** Camera moves and gestures redraw this view only; the
//!   floating chrome (`super::chrome`) is a view of its own that hears about
//!   changes it shows (`BoardEvent::Ui`), as Electron re-renders only the
//!   zoom label while zooming.
//! - **Pictures on the GPU.** Images are drawn from the shared mip cache
//!   (`crate::images`) at the level the zoom needs, tile by tile, through
//!   the vendored gpui's `paint_image_quad`, so rotation, mirroring, crops,
//!   grayscale and pixel art cost the GPU nothing extra; notes and ink are
//!   painted to bitmaps off the UI thread (`super::rasters`) and drawn the
//!   same way. Selection borders, the transform box, guides and the rubber
//!   band are drawn in screen space at full opacity.
//! - **Input** goes to the editor in screen points: pointer, wheel, pinch,
//!   keys (with Space and the hold keys' releases), modifier changes, files
//!   dropped from Finder and cards dragged from the Library.

use super::rasters::{Painted, rasters};
use crate::images::{Affine, GpuTextures, Placement, Texture, level_resident, mips, paint_level};
use crate::note_applet::NoteLocation;
use artboard::actions::KeyInput;
use artboard::editor::{ArtboardEditor, Cursor, GridStyle, PointerInput, Request, WheelInput};
use artboard::geometry::{Point as BoardPoint, Rect as BoardRect, box_corners, corners, item_matrix, local_box, overlaps};
use artboard::model::{Item, Kind, image_path};
use canvas_core::raster::Rgba;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use image_cache::Lookup;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

/// What the board tells the artboard view.
pub enum BoardEvent {
    /// Something the chrome shows changed (selection, mode, tool…).
    Ui,
    /// The camera moved (the zoom label and the note field follow).
    Camera,
    /// The board's items changed by an edit (to be saved).
    Edited,
    /// A request the view handles (dialogs, the clipboard, files).
    Request(Request),
    /// Files dropped from Finder at a board point.
    Dropped { paths: Vec<PathBuf>, at: BoardPoint },
}

impl EventEmitter<BoardEvent> for BoardCanvas {}

pub struct BoardCanvas {
    pub editor: ArtboardEditor,
    /// When Space went down, for Vim mode's tapped leader.
    space_at: Option<std::time::Instant>,
    pub location: NoteLocation,
    focus: FocusHandle,
    /// This view's id among the panes drawing images (`GpuTextures`).
    owner: u64,
    seen: (u64, u64, u64, u64),
    /// Vault paths of image sources, as absolute paths (resolved once).
    paths: HashMap<String, PathBuf>,
    /// The canvas's bounds last frame (window points).
    pub bounds: Bounds<Pixels>,
    /// A drag from Finder is over the board.
    dropping: bool,
    listeners: (u64, u64),
    /// Frame timing for the perf check: when each frame was painted and how long it took.
    pub frames: Option<Vec<(std::time::Instant, std::time::Duration)>>,
    /// The text field of the note being edited (`super::field`).
    pub field: Option<super::field::NoteField>,
    /// The field's pictures replaced since the last frame, to leave the atlas.
    pub(super) retired: Vec<Arc<RenderImage>>,
    _wake: Task<()>,
}

impl BoardCanvas {
    pub fn new(location: NoteLocation, cx: &mut Context<Self>) -> Self {
        let mut editor = ArtboardEditor::new(Box::new(super::DrawingMeasure));
        editor.reduce_motion = crate::motion::reduce_motion();
        editor.set_preferences(super::load_preferences());
        let vault = location.vault.clone();
        editor.set_sampler(Box::new(move |path, x, y| mips().sample(&vault.join(path), x, y)));
        // Decoded levels and painted notes arrive on other threads: one wake-up
        // per batch redraws the board.
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        let (mip_tx, raster_tx) = (tx.clone(), tx);
        let listeners =
            (mips().subscribe(move || drop(mip_tx.unbounded_send(()))), rasters().subscribe(move || drop(raster_tx.unbounded_send(()))));
        let wake = cx.spawn(async move |this, cx| {
            use futures::StreamExt as _;
            while rx.next().await.is_some() {
                while rx.try_recv().is_ok() {}
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let owner = GpuTextures::new_owner(cx);
        cx.on_release(|this: &mut Self, cx| {
            mips().unsubscribe(this.listeners.0);
            rasters().unsubscribe(this.listeners.1);
            GpuTextures::global(cx).release_owner(this.owner);
        })
        .detach();
        BoardCanvas {
            editor,
            space_at: None,
            location,
            focus: cx.focus_handle(),
            owner,
            seen: (0, 0, 0, 0),
            paths: HashMap::new(),
            bounds: Bounds::default(),
            dropping: false,
            listeners,
            frames: None,
            field: None,
            retired: Vec::new(),
            _wake: wake,
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// After any input: redraw, tell the view, hand over requests.
    pub fn changed(&mut self, cx: &mut Context<Self>) {
        let editor = &mut self.editor;
        let versions = (editor.paint_version(), editor.camera_version(), editor.ui_version(), editor.store.user_version());
        if versions.0 != self.seen.0 || versions.1 != self.seen.1 {
            cx.notify();
        }
        if versions.2 != self.seen.2 {
            cx.emit(BoardEvent::Ui);
        } else if versions.1 != self.seen.1 {
            cx.emit(BoardEvent::Camera);
        }
        if versions.3 != self.seen.3 {
            cx.emit(BoardEvent::Edited);
        }
        self.seen = versions;
        self.sync_field();
        for request in self.editor.take_requests() {
            cx.emit(BoardEvent::Request(request));
        }
    }

    fn image_file(&mut self, src: &str) -> PathBuf {
        if let Some(path) = self.paths.get(src) {
            return path.clone();
        }
        let path = self.location.vault.join(image_path(src));
        self.paths.insert(src.to_owned(), path.clone());
        path
    }

    fn pointer(event_position: Point<Pixels>, modifiers: &Modifiers, button: u8, bounds: Bounds<Pixels>) -> PointerInput {
        PointerInput {
            x: f64::from(event_position.x - bounds.origin.x),
            y: f64::from(event_position.y - bounds.origin.y),
            id: 1,
            button,
            shift: modifiers.shift,
            alt: modifiers.alt,
            mod_: modifiers.platform,
        }
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        // Presses on the note being edited place its caret.
        if self.field_press(event, cx) {
            return;
        }
        let button = match event.button {
            MouseButton::Left => 0,
            MouseButton::Middle => 1,
            MouseButton::Right => 2,
            _ => return,
        };
        let input = Self::pointer(event.position, &event.modifiers, button, self.bounds);
        self.editor.pointer_down(input);
        self.changed(cx);
        if button == 2 {
            // The context menu draws inside this view, which must draw again.
            cx.notify();
        }
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.field_drag(event, cx) {
            return;
        }
        let button = match event.pressed_button {
            Some(MouseButton::Middle) => 1,
            _ => 0,
        };
        self.editor.pointer_move(Self::pointer(event.position, &event.modifiers, button, self.bounds));
        self.changed(cx);
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if self.field_release() {
            return;
        }
        let button = match event.button {
            MouseButton::Left => 0,
            MouseButton::Middle => 1,
            MouseButton::Right => 2,
            _ => return,
        };
        let input = Self::pointer(event.position, &event.modifiers, button, self.bounds);
        self.editor.pointer_up(input);
        // `dblclick`: after the second press's release.
        if event.button == MouseButton::Left && event.click_count == 2 {
            self.editor.double_click(BoardPoint { x: input.x, y: input.y });
        }
        self.changed(cx);
    }

    fn wheel(&mut self, event: &ScrollWheelEvent, cx: &mut Context<Self>) {
        let at = event.position - self.bounds.origin;
        let (dx, dy, lines) = match event.delta {
            ScrollDelta::Pixels(delta) => (-f64::from(delta.x), -f64::from(delta.y), false),
            ScrollDelta::Lines(delta) => (-delta.x as f64, -delta.y as f64, true),
        };
        self.editor.wheel(WheelInput {
            x: f64::from(at.x),
            y: f64::from(at.y),
            dx,
            dy,
            lines,
            ctrl: event.modifiers.control,
            meta: event.modifiers.platform,
            shift: event.modifiers.shift,
        });
        self.changed(cx);
    }

    fn pinch(&mut self, event: &PinchEvent, cx: &mut Context<Self>) {
        let at = event.position - self.bounds.origin;
        self.editor.pinch(event.delta as f64, BoardPoint { x: f64::from(at.x), y: f64::from(at.y) });
        self.changed(cx);
    }

    pub fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if event.keystroke.key == "space" && !event.is_held {
            self.space_at = Some(std::time::Instant::now());
        }
        let Some(input) = key_input(&event.keystroke, event.is_held) else { return false };
        let handled = self.editor.key_down(&input);
        self.changed(cx);
        handled
    }

    fn key_up(&mut self, event: &KeyUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Vim mode: a quick tap of Space with no drag is the leader, as in
        // every pane; holding it still pans (docs/keymaps.md → Canvases).
        let mut leader = false;
        if event.keystroke.key == "space" {
            let quick = self.space_at.take().is_some_and(|at| at.elapsed() < crate::vim_layer::TAP);
            if quick && crate::vim_mode::enabled(cx) && self.editor.editing().is_none() && self.editor.space_tapped() {
                self.editor.cancel_space_tap();
                leader = true;
            }
        }
        if let Some(input) = key_input(&event.keystroke, false) {
            self.editor.key_up(&input);
            self.changed(cx);
        }
        if leader {
            crate::vim_layer::leader(window, cx);
        }
    }

    fn modifiers_changed(&mut self, event: &ModifiersChangedEvent, cx: &mut Context<Self>) {
        let m = &event.modifiers;
        self.editor.set_modifiers(m.shift, m.alt, m.platform);
        self.changed(cx);
    }

    /// Files from Finder: images join the board where they were dropped.
    pub fn drop_paths(&mut self, paths: &ExternalPaths, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.dropping = false;
        let at = position - self.bounds.origin;
        let at = self.editor.to_world(BoardPoint { x: f64::from(at.x), y: f64::from(at.y) });
        cx.emit(BoardEvent::Dropped { paths: paths.paths().to_vec(), at });
        cx.notify();
    }
}

/// gpui's key to the DOM's `KeyboardEvent.code`, which the action registry
/// matches (`bindingOf`). Shifted symbols arrive as the symbol itself.
pub fn key_code(key: &str) -> Option<String> {
    let code = match key {
        "space" => "Space",
        "enter" => "Enter",
        "escape" => "Escape",
        "backspace" => "Backspace",
        "delete" => "Delete",
        "tab" => "Tab",
        "left" => "ArrowLeft",
        "right" => "ArrowRight",
        "up" => "ArrowUp",
        "down" => "ArrowDown",
        "home" => "Home",
        "end" => "End",
        "=" | "+" => "Equal",
        "-" | "_" => "Minus",
        "[" | "{" => "BracketLeft",
        "]" | "}" => "BracketRight",
        "/" | "?" => "Slash",
        "," | "<" => "Comma",
        "." | ">" => "Period",
        ";" | ":" => "Semicolon",
        "'" | "\"" => "Quote",
        "`" | "~" => "Backquote",
        "\\" | "|" => "Backslash",
        "!" => "Digit1",
        "@" => "Digit2",
        "#" => "Digit3",
        "$" => "Digit4",
        "%" => "Digit5",
        "^" => "Digit6",
        "&" => "Digit7",
        "*" => "Digit8",
        "(" => "Digit9",
        ")" => "Digit0",
        "shift" | "alt" | "control" | "platform" | "function" => return None,
        key if key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() => return Some(format!("Key{}", key.to_ascii_uppercase())),
        key if key.len() == 1 && key.as_bytes()[0].is_ascii_digit() => return Some(format!("Digit{key}")),
        _ => return None,
    };
    Some(code.to_owned())
}

pub fn key_input(keystroke: &Keystroke, repeat: bool) -> Option<KeyInput> {
    let code = key_code(&keystroke.key)?;
    let m = &keystroke.modifiers;
    // gpui folds Shift into shifted symbols ("!" arrives without it); the DOM
    // reports Shift with the code (`Shift+Digit1` is fit everything).
    let shifted = matches!(
        keystroke.key.as_str(),
        "!" | "@" | "#" | "$" | "%" | "^" | "&" | "*" | "(" | ")" | "_" | "+" | "{" | "}" | "|" | ":" | "\"" | "<" | ">" | "?" | "~"
    );
    Some(KeyInput { code, meta: m.platform, ctrl: m.control, shift: m.shift || shifted, alt: m.alt, repeat })
}

impl Focusable for BoardCanvas {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for BoardCanvas {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let menu_board = cx.entity();
        let dropping = self.dropping;
        let accent = ::ui::colors(cx).accent;
        use ::ui::menu::ContextMenuExt as _;
        div()
            .id("artboard-board")
            // `VimText` while a note's text is edited: Vim mode's keys stay out.
            .key_context(if self.editor.editing().is_some() { "Artboard VimText" } else { "Artboard" })
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                // While a note edits, its text field takes the keys.
                if this.editor.editing().is_some() {
                    if this.field_key(event, cx) {
                        cx.stop_propagation();
                    }
                    return;
                }
                let _ = window;
                if this.key_down(event, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_key_up(cx.listener(|this, event: &KeyUpEvent, window, cx| this.key_up(event, window, cx)))
            .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, _, cx| this.modifiers_changed(event, cx)))
            .on_drag_move(cx.listener(|this, _: &DragMoveEvent<ExternalPaths>, _, cx| {
                if !this.dropping {
                    this.dropping = true;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                let position = window.mouse_position();
                this.drop_paths(paths, position, cx);
            }))
            // Library cards: their images are linked where they are (`insertPaths`).
            .on_drag_move(cx.listener(|this, event: &DragMoveEvent<crate::library_drag::LibraryDrag>, _, cx| {
                let over = event.bounds.contains(&event.event.position);
                if over != this.dropping {
                    this.dropping = over;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(|this, drag: &crate::library_drag::LibraryDrag, window, cx| {
                let paths: Vec<PathBuf> = drag.paths().iter().map(|path| this.location.vault.join(path)).collect();
                let position = window.mouse_position();
                this.drop_paths(&ExternalPaths(paths.into()), position, cx);
            }))
            .child(BoardElement { board: this })
            .when(dropping, |this| this.child(div().absolute().inset_0().border_2().border_color(accent)))
            .context_menu(move |menu, window, cx| super::chrome::context_menu(menu, menu_board.clone(), window, cx))
    }
}

struct BoardElement {
    board: WeakEntity<BoardCanvas>,
}

impl IntoElement for BoardElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

/// The theme's colours a frame uses (`readTheme`).
struct Theme {
    background: Hsla,
    accent: Hsla,
    text: Hsla,
    muted: Hsla,
    card: Hsla,
    border: Hsla,
    guide: Hsla,
}

pub fn rgba_from(color: Hsla) -> Rgba {
    let c = color.to_rgb();
    Rgba { r: (c.r * 255.).round() as u8, g: (c.g * 255.).round() as u8, b: (c.b * 255.).round() as u8, a: (c.a * 255.).round() as u8 }
}

fn gray(color: Hsla, on: bool) -> Hsla {
    if on { Hsla { s: 0., ..color } } else { color }
}

fn css(value: &str) -> Hsla {
    let c = Rgba::parse(value).unwrap_or(Rgba::rgb(128, 128, 128));
    gpui_kit::Rgba { r: c.r as f32 / 255., g: c.g as f32 / 255., b: c.b as f32 / 255., a: c.a as f32 / 255. }.into()
}

impl Element for BoardElement {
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
        cx: &mut App,
    ) -> Self::PrepaintState {
        let board = self.board.upgrade()?;
        let scale = window.scale_factor() as f64;
        board.update(cx, |board, cx| {
            board.bounds = bounds;
            let (w, h) = (f64::from(bounds.size.width), f64::from(bounds.size.height));
            let (vw, vh, dpr) = board.editor.viewport();
            if (vw - w).abs() > 0.01 || (vh - h).abs() > 0.01 || (dpr - scale).abs() > 1e-6 {
                board.editor.set_viewport(w, h, scale);
            }
            // Camera moves (focus, fit, the slideshow) and the slideshow's timer.
            if board.editor.tick() {
                board.changed(cx);
            }
        });
        Some(window.insert_hitbox(bounds, HitboxBehavior::Normal))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(hitbox) = hitbox.take() else { return };
        let Some(board) = self.board.upgrade() else { return };
        let started = std::time::Instant::now();
        GpuTextures::global(cx).collect(window);
        for texture in rasters().drain_retired() {
            let _ = window.drop_image(texture.0);
        }
        let colors = ::ui::colors(cx);
        let theme = Theme {
            background: colors.document,
            accent: colors.accent,
            text: colors.foreground,
            muted: colors.muted_foreground,
            card: colors.surface,
            border: colors.border,
            guide: css("#ff4fa3"),
        };
        let more = board.update(cx, |board, cx| {
            let cursor = board.editor.cursor();
            window.set_cursor_style(cursor_style(cursor), &hitbox);
            window.paint_quad(fill(bounds, theme.background));
            let mut more = false;
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                more = paint_scene(board, bounds, &theme, window, cx);
            });
            more || board.editor.animating() || board.editor.slideshow().is_some_and(|s| s.playing)
        });
        mips().tick();
        rasters().tick();
        // The note field takes typing and input methods while a note edits.
        let focus = board.read(cx).field.as_ref().map(|_| board.read(cx).focus.clone());
        if let Some(focus) = focus {
            window.handle_input(&focus, ElementInputHandler::new(bounds, board.clone()), cx);
        }
        if more {
            window.request_animation_frame();
        }
        board.update(cx, |board, _| {
            if let Some(frames) = &mut board.frames {
                frames.push((started, started.elapsed()));
            }
        });
        // Pointer input: presses on the board; moves and releases anywhere
        // until the release (pointer capture), wheel and pinch over it.
        window.on_mouse_event({
            let board = board.clone();
            let hitbox = hitbox.clone();
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) {
                    board.update(cx, |board, cx| board.mouse_down(event, window, cx));
                    if event.button != MouseButton::Right {
                        cx.stop_propagation();
                    }
                }
            }
        });
        window.on_mouse_event({
            let board = board.clone();
            let hitbox = hitbox.clone();
            move |event: &MouseMoveEvent, phase, window, cx| {
                let pressed = event.pressed_button.is_some();
                if (pressed && phase == DispatchPhase::Capture) || (!pressed && phase == DispatchPhase::Bubble && hitbox.is_hovered(window))
                {
                    board.update(cx, |board, cx| board.mouse_move(event, cx));
                } else if !pressed && phase == DispatchPhase::Bubble {
                    board.update(cx, |board, cx| {
                        board.editor.pointer_left();
                        board.changed(cx);
                    });
                }
            }
        });
        window.on_mouse_event({
            let board = board.clone();
            move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    board.update(cx, |board, cx| board.mouse_up(event, cx));
                }
            }
        });
        window.on_mouse_event({
            let board = board.clone();
            let hitbox = hitbox.clone();
            move |event: &ScrollWheelEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                    board.update(cx, |board, cx| board.wheel(event, cx));
                    cx.stop_propagation();
                }
            }
        });
        window.on_mouse_event({
            let board = board.clone();
            let hitbox = hitbox.clone();
            move |event: &PinchEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && (hitbox.is_hovered(window) || hitbox.bounds.contains(&event.position)) {
                    board.update(cx, |board, cx| board.pinch(event, cx));
                    cx.stop_propagation();
                }
            }
        });
    }
}

fn cursor_style(cursor: Cursor) -> CursorStyle {
    match cursor {
        Cursor::Default => CursorStyle::Arrow,
        Cursor::Grab => CursorStyle::OpenHand,
        Cursor::Grabbing => CursorStyle::ClosedHand,
        Cursor::ZoomIn => CursorStyle::Crosshair,
        Cursor::Crosshair => CursorStyle::Crosshair,
        Cursor::Rotate => CursorStyle::DragCopy,
        Cursor::ResizeNs => CursorStyle::ResizeUpDown,
        Cursor::ResizeEw => CursorStyle::ResizeLeftRight,
        Cursor::ResizeNwse => CursorStyle::ResizeUpLeftDownRight,
        Cursor::ResizeNesw => CursorStyle::ResizeUpRightDownLeft,
    }
}

/// Board → window points.
#[derive(Clone, Copy)]
pub(super) struct View {
    pub(super) origin: (f64, f64),
    pub(super) camera: (f64, f64, f64),
}

impl View {
    pub(super) fn screen(&self, p: BoardPoint) -> Point<Pixels> {
        crate::images::pt(self.origin.0 + (p.x - self.camera.0) * self.camera.2, self.origin.1 + (p.y - self.camera.1) * self.camera.2)
    }
    /// The window map of an item's local point (`p` in its own box).
    pub(super) fn item_affine(&self, item: &Item, offset: (f64, f64)) -> Affine {
        let m = item_matrix(item);
        let z = self.camera.2;
        let (ox, oy) = (m[0] * offset.0 + m[2] * offset.1 + m[4], m[1] * offset.0 + m[3] * offset.1 + m[5]);
        Affine([m[0] * z, m[1] * z, m[2] * z, m[3] * z, self.origin.0 + (ox - self.camera.0) * z, self.origin.1 + (oy - self.camera.1) * z])
    }
}

pub(super) fn polygon(points: &[Point<Pixels>], width: Option<f32>, dash: Option<&[f32]>) -> Option<Path<Pixels>> {
    let mut builder = match width {
        Some(width) => {
            let builder = PathBuilder::stroke(px(width));
            match dash {
                Some(dash) => builder.dash_array(&dash.iter().map(|d| px(*d)).collect::<Vec<_>>()),
                None => builder,
            }
        }
        None => PathBuilder::fill(),
    };
    builder.add_polygon(points, true);
    builder.build().ok()
}

/// Paints the board, then the selection chrome; returns whether another
/// frame is needed (a level still uploading).
fn paint_scene(board: &mut BoardCanvas, bounds: Bounds<Pixels>, theme: &Theme, window: &mut Window, cx: &mut App) -> bool {
    let scene = board.editor.scene();
    let z = scene.camera.z;
    let view = View { origin: (f64::from(bounds.origin.x), f64::from(bounds.origin.y)), camera: (scene.camera.x, scene.camera.y, z) };
    let visible = BoardRect { x: scene.camera.x, y: scene.camera.y, w: scene.width / z, h: scene.height / z };
    let gray_all = scene.canvas_gray;
    paint_grid(&scene, bounds, theme, window);
    let store = scene.store;
    let mut painted_groups: HashSet<String> = HashSet::new();
    let mut more = false;
    let dpr = window.scale_factor() as f64;
    // Image work is done after the borrow of the scene ends: collect first.
    struct ImageDraw {
        item: Arc<Item>,
    }
    enum Draw {
        Group(Arc<Item>),
        Image(ImageDraw),
        Raster(Arc<Item>),
    }
    let mut draws: Vec<Draw> = Vec::new();
    fn group_draws(
        group: &Arc<Item>,
        store: &artboard::store::BoardStore,
        painted: &mut HashSet<String>,
        draws: &mut Vec<Draw>,
        depth: usize,
    ) {
        if painted.contains(&group.id) || depth > 32 {
            return;
        }
        if let Some(parent) = group.parent.as_ref().and_then(|p| store.get(p)).filter(|p| p.is_group()) {
            group_draws(&parent, store, painted, draws, depth + 1);
        }
        painted.insert(group.id.clone());
        draws.push(Draw::Group(group.clone()));
    }
    for item in store.all().iter() {
        if item.is_group() {
            if store.children(&item.id).is_empty() {
                group_draws(item, store, &mut painted_groups, &mut draws, 0);
            }
            continue;
        }
        if let Some(parent) = item.parent.as_ref().and_then(|p| store.get(p)).filter(|p| p.is_group()) {
            group_draws(&parent, store, &mut painted_groups, &mut draws, 0);
        }
        let world = artboard::geometry::world_box(item, store);
        if !overlaps(&world, &visible) {
            continue;
        }
        match item.kind {
            Kind::Image(_) => draws.push(Draw::Image(ImageDraw { item: item.clone() })),
            _ => draws.push(Draw::Raster(item.clone())),
        }
    }
    let editing = scene.editing.map(str::to_owned);
    let cropping = scene.cropping.map(str::to_owned);
    let drop_target = scene.drop_target.map(str::to_owned);
    let live = scene.live.cloned();
    drop(scene);
    for draw in draws {
        match draw {
            Draw::Group(group) => paint_group(
                &group,
                store_box(&board.editor, &group),
                &view,
                &visible,
                drop_target.as_deref() == Some(group.id.as_str()),
                theme,
                gray_all,
                window,
                cx,
            ),
            Draw::Image(ImageDraw { item }) => {
                more |= paint_image(
                    board,
                    &item,
                    &view,
                    bounds,
                    dpr,
                    cropping.as_deref() == Some(item.id.as_str()),
                    gray_all,
                    theme,
                    window,
                    cx,
                )
            }
            Draw::Raster(item) => {
                let edited = editing.as_deref() == Some(item.id.as_str());
                paint_raster(board, &item, &view, dpr, edited, gray_all, theme, window, cx);
                if edited {
                    super::field::paint_field(board, &view, dpr, theme.accent, window);
                }
            }
        }
    }
    if let Some(live) = live {
        paint_live_stroke(&live, &view, window);
    }
    paint_chrome(&board.editor, &view, theme, window, cx);
    more
}

fn store_box(editor: &ArtboardEditor, item: &Item) -> BoardRect {
    editor.r#box(item)
}

#[allow(clippy::too_many_arguments)]
fn paint_group(
    group: &Item,
    b: BoardRect,
    view: &View,
    visible: &BoardRect,
    drop: bool,
    theme: &Theme,
    gray_all: bool,
    window: &mut Window,
    cx: &mut App,
) {
    if !overlaps(&b, visible) {
        return;
    }
    let z = view.camera.2;
    let info = group.group().cloned().unwrap_or_default();
    let top_left = view.screen(BoardPoint { x: b.x, y: b.y });
    let rect = Bounds { origin: top_left, size: size(px((b.w * z) as f32), px((b.h * z) as f32)) };
    let radius = px(((8. / z).min(8.) * z) as f32);
    let fill_color =
        match info.color {
            Some(color) => css(drawing::model::DARK_PALETTE
                .note(drawing::model::DrawColor::parse(color.as_str()).unwrap_or(drawing::model::DrawColor::Grey)))
            .opacity(0.55 * group.opacity as f32),
            None => theme.card.opacity(0.6 * group.opacity as f32),
        };
    window.paint_quad(quad(rect, radius, gray(fill_color, gray_all), px(0.), transparent_black(), BorderStyle::Solid));
    if drop {
        window.paint_quad(quad(rect, radius, transparent_black(), px(2.), theme.accent, BorderStyle::Solid));
    }
    if let Some(name) = info.name.filter(|_| b.w * z > 60.) {
        let font = Font { family: "Inter".into(), weight: FontWeight::SEMIBOLD, ..Font::default() };
        let run = TextRun {
            len: name.len(),
            font,
            color: theme.text.opacity(0.85),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window.text_system().shape_line(name.into(), px(12.), &[run], None);
        let origin = point(top_left.x + px(8.), top_left.y + px(6.));
        window.with_content_mask(
            Some(ContentMask { bounds: Bounds { origin: rect.origin, size: size(rect.size.width - px(8.), rect.size.height) } }),
            |window| {
                let _ = line.paint(origin, px(14.), TextAlign::Left, None, window, cx);
            },
        );
    }
}

/// An image item: its sharp level (with a resident coarser one under it
/// while that uploads), or a placeholder while loading or missing.
#[allow(clippy::too_many_arguments)]
fn paint_image(
    board: &mut BoardCanvas,
    item: &Item,
    view: &View,
    bounds: Bounds<Pixels>,
    dpr: f64,
    cropping: bool,
    gray_all: bool,
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Kind::Image(image) = &item.kind else { return false };
    let path = board.image_file(&image.src);
    let z = view.camera.2;
    let lod = item.scale * z * dpr;
    let crop = artboard::model::crop_of(image);
    let to_window = view.item_affine(item, (-crop[2] / 2., -crop[3] / 2.));
    let corners_screen = || corners(item).map(|p| view.screen(p));
    match mips().get(&path, lod, image.pixel) {
        Lookup::Ready { level, exact, .. } => {
            let placement = Placement {
                natural: (image.w, image.h),
                crop,
                to_window,
                opacity: item.opacity as f32,
                grayscale: image.gray || gray_all,
                // Pixel art stays crisp when magnified (`imageSmoothingEnabled = !pixel || lod < 1`).
                nearest: image.pixel && lod >= 1.,
            };
            if cropping && image.crop.is_some() {
                // While cropping, the rest of the picture shows faintly around the frame.
                let whole = Placement {
                    crop: [0., 0., image.w, image.h],
                    to_window: view.item_affine(item, (-crop[0] - crop[2] / 2., -crop[1] - crop[3] / 2.)),
                    opacity: item.opacity as f32 * 0.28,
                    ..placement
                };
                paint_level(&level, &whole, bounds, board.owner, window, cx);
            }
            if !level_resident(&level, cx) {
                // Under a level still reaching the GPU, the sharpest one already there.
                let under = mips().ready_levels(&path).into_iter().find(|l| l.level != level.level && level_resident(l, cx));
                if let Some(under) = under {
                    paint_level(&under, &placement, bounds, board.owner, window, cx);
                }
            }
            let complete = paint_level(&level, &placement, bounds, board.owner, window, cx);
            !complete || !exact
        }
        status => {
            let missing = matches!(status, Lookup::Missing);
            let points = corners_screen();
            if let Some(path) = polygon(&points, None, None) {
                window.paint_path(path, css("rgba(128,128,140,0.12)"));
            }
            if missing {
                if let Some(path) = polygon(&points, Some(1.), Some(&[6., 4.])) {
                    window.paint_path(path, css("rgba(200,120,120,0.7)"));
                }
                let width_on_screen = crop[2] * item.scale * z;
                if width_on_screen > 120. {
                    let center = view.screen(BoardPoint { x: item.x, y: item.y });
                    let name = artboard::model::image_name(&image.src);
                    for (text, size_px, weight, dy) in
                        [("Missing image".to_owned(), 13., FontWeight::SEMIBOLD, -9.), (name, 11., FontWeight::NORMAL, 9.)]
                    {
                        let font = Font { family: "Inter".into(), weight, ..Font::default() };
                        let run = TextRun {
                            len: text.len(),
                            font,
                            color: theme.muted,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window.text_system().shape_line(text.into(), px(size_px), &[run], None);
                        let origin = point(center.x - line.width / 2., center.y + px(dy - size_px * 0.6));
                        let _ = line.paint(origin, px(size_px * 1.2), TextAlign::Left, None, window, cx);
                    }
                }
                false
            } else {
                true
            }
        }
    }
}

/// A note or a stroke, from its painted bitmap.
#[allow(clippy::too_many_arguments)]
fn paint_raster(
    board: &BoardCanvas,
    item: &Arc<Item>,
    view: &View,
    dpr: f64,
    editing: bool,
    gray_all: bool,
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
) {
    let local = local_box(item);
    let z = view.camera.2;
    if editing {
        // The card stays; the text field shows the text.
        if let Kind::Note(note) = &item.kind {
            let fill = match note.color {
                Some(color) => css(drawing::model::DARK_PALETTE
                    .note(drawing::model::DrawColor::parse(color.as_str()).unwrap_or(drawing::model::DrawColor::Grey))),
                None => theme.card,
            };
            let points = corners(item).map(|p| view.screen(p));
            if let Some(path) = polygon(&points, None, None) {
                window.paint_path(path, gray(fill.opacity(item.opacity as f32), gray_all));
            }
        }
        return;
    }
    let scale = item.scale * z * dpr;
    let card = rgba_from(theme.card);
    let Some(painted) = rasters().get(item, [local.x, local.y, local.w, local.h], scale, card) else { return };
    paint_painted(&painted, item, view, gray_all, board.owner, window, cx);
}

fn paint_painted(painted: &Painted, item: &Item, view: &View, gray_all: bool, owner: u64, window: &mut Window, cx: &mut App) {
    if !GpuTextures::global(cx).admit(&painted.texture, owner) {
        window.request_animation_frame();
        return;
    }
    let to_window = view.item_affine(item, (painted.local[0], painted.local[1]));
    let origin = to_window.apply(0., 0.);
    let u = to_window.linear(painted.local[2], 0.);
    let v = to_window.linear(0., painted.local[3]);
    let quad = ImageQuad {
        origin: crate::images::pt(origin.0, origin.1),
        u: crate::images::pt(u.0, u.1),
        v: crate::images::pt(v.0, v.1),
        source: None,
        opacity: item.opacity as f32,
        grayscale: gray_all,
        nearest: false,
        edges: ImageQuad::ALL_EDGES,
    };
    let _ = window.paint_image_quad(quad, painted.texture.0.clone(), 0);
}

/// The stroke being drawn: a polyline at the pen's on-screen width (the
/// finished stroke is painted with its perfect-freehand outline).
fn paint_live_stroke(live: &Item, view: &View, window: &mut Window) {
    let Kind::Stroke(stroke) = &live.kind else { return };
    let m = item_matrix(live);
    let mut builder = PathBuilder::stroke(px((stroke.size.stroke_width() * live.scale * view.camera.2) as f32));
    let mut first = true;
    for p in stroke.points.chunks_exact(3) {
        let world = artboard::geometry::apply(&m, BoardPoint { x: p[0], y: p[1] });
        let at = view.screen(world);
        if first {
            builder.move_to(at);
            first = false;
        } else {
            builder.line_to(at);
        }
    }
    if let Ok(path) = builder.build() {
        window.paint_path(
            path,
            css(drawing::model::DARK_PALETTE
                .ink(drawing::model::DrawColor::parse(stroke.color.as_str()).unwrap_or(drawing::model::DrawColor::Red))),
        );
    }
}

/// `drawGrid`: dots, or lines whose finer level fades in as it opens up.
fn paint_grid(scene: &artboard::editor::Scene, bounds: Bounds<Pixels>, theme: &Theme, window: &mut Window) {
    if scene.grid == GridStyle::None {
        return;
    }
    let z = scene.camera.z;
    let dots = scene.grid == GridStyle::Dots;
    let (fine, coarse, fade) = artboard::editor::grid_levels(z, dots);
    let (left, top) = (scene.camera.x, scene.camera.y);
    let (right, bottom) = (left + scene.width / z, top + scene.height / z);
    let (ox, oy) = (f64::from(bounds.origin.x), f64::from(bounds.origin.y));
    if dots {
        let color = theme.border.opacity(0.9);
        let size_px = 1.5;
        let mut x = (left / fine).ceil() * fine;
        while x <= right {
            let mut y = (top / fine).ceil() * fine;
            while y <= bottom {
                let sx = ((x - left) * z).round() - size_px / 2.;
                let sy = ((y - top) * z).round() - size_px / 2.;
                window.paint_quad(fill(
                    Bounds { origin: crate::images::pt(ox + sx, oy + sy), size: size(px(size_px as f32), px(size_px as f32)) },
                    color,
                ));
                y += fine;
            }
            x += fine;
        }
        return;
    }
    for (step, alpha) in [(fine, 0.45 * fade), (coarse, 0.7)] {
        if alpha < 0.04 {
            continue;
        }
        let color = theme.border.opacity(alpha as f32);
        let skip = |value: f64| step == fine && (value / coarse - (value / coarse).round()).abs() < 1e-6;
        let mut x = (left / step).ceil() * step;
        while x <= right {
            if !skip(x) {
                let sx = ((x - left) * z).round();
                window.paint_quad(fill(Bounds { origin: crate::images::pt(ox + sx, oy), size: size(px(1.), bounds.size.height) }, color));
            }
            x += step;
        }
        let mut y = (top / step).ceil() * step;
        while y <= bottom {
            if !skip(y) {
                let sy = ((y - top) * z).round();
                window.paint_quad(fill(Bounds { origin: crate::images::pt(ox, oy + sy), size: size(bounds.size.width, px(1.)) }, color));
            }
            y += step;
        }
    }
}

/// Corners then edge midpoints: nw, ne, se, sw, n, e, s, w (`frameHandles`).
fn frame_handles(points: &[Point<Pixels>; 4]) -> [Point<Pixels>; 8] {
    let mid = |a: Point<Pixels>, b: Point<Pixels>| point((a.x + b.x) / 2., (a.y + b.y) / 2.);
    [
        points[0],
        points[1],
        points[2],
        points[3],
        mid(points[0], points[1]),
        mid(points[1], points[2]),
        mid(points[2], points[3]),
        mid(points[3], points[0]),
    ]
}

/// `drawChrome`: hover and selection borders, the transform box, the crop
/// frame, the rubber band, the measure box, snap guides and the eraser.
fn paint_chrome(editor: &ArtboardEditor, view: &View, theme: &Theme, window: &mut Window, _cx: &mut App) {
    let scene = editor.scene();
    let store = scene.store;
    let outline = |item: &Item, width: f32, color: Hsla, window: &mut Window| {
        let points: [Point<Pixels>; 4] =
            if item.is_group() { box_corners(&editor.r#box(item)).map(|p| view.screen(p)) } else { corners(item).map(|p| view.screen(p)) };
        if let Some(path) = polygon(&points, Some(width), None) {
            window.paint_path(path, color);
        }
    };
    if let Some(hover) = scene.hover.filter(|id| !scene.selection.iter().any(|s| s == id))
        && let Some(item) = store.get(hover)
    {
        outline(&item, 1., theme.accent.opacity(0.6), window);
    }
    for id in &scene.highlighted {
        if !scene.selection.contains(id)
            && let Some(item) = store.get(id)
        {
            outline(&item, 1., theme.accent.opacity(0.45), window);
        }
    }
    for id in scene.selection {
        if let Some(item) = store.get(id) {
            outline(&item, 2., theme.accent, window);
        }
    }
    if let Some(frame) = scene.frame {
        let points = frame.corners.map(|p| view.screen(p));
        if let Some(path) = polygon(&points, Some(1.), None) {
            window.paint_path(path, theme.accent);
        }
        if frame.handles {
            for p in frame_handles(&points) {
                let disc = Bounds { origin: point(p.x - px(5.), p.y - px(5.)), size: size(px(10.), px(10.)) };
                window.paint_quad(quad(disc, px(5.), gpui_kit::white(), px(1.5), theme.accent, BorderStyle::Solid));
            }
        }
    }
    if let Some(id) = scene.cropping
        && let Some(item) = store.get(id)
        && item.image().is_some()
    {
        let points = corners(&item).map(|p| view.screen(p));
        if let Some(path) = polygon(&points, Some(1.5), Some(&[5., 4.])) {
            window.paint_path(path, gpui_kit::white());
        }
        for p in frame_handles(&points) {
            let square = Bounds { origin: point(p.x - px(4.), p.y - px(4.)), size: size(px(8.), px(8.)) };
            window.paint_quad(quad(square, px(0.), gpui_kit::white(), px(1.), theme.accent, BorderStyle::Solid));
        }
    }
    if let Some(band) = scene.band {
        let a = view.screen(BoardPoint { x: band.x, y: band.y });
        let r = Bounds { origin: a, size: size(px((band.w * view.camera.2) as f32), px((band.h * view.camera.2) as f32)) };
        window.paint_quad(fill(r, theme.accent.opacity(0.1)));
        window.paint_quad(quad(r, px(0.), transparent_black(), px(1.), theme.accent.opacity(0.8), BorderStyle::Solid));
    }
    if let Some(measure) = scene.measure {
        let points = box_corners(&measure).map(|p| view.screen(p));
        if let Some(path) = polygon(&points, Some(1.), Some(&[4., 3.])) {
            window.paint_path(path, gpui_kit::white().opacity(0.9));
        }
    }
    for guide in scene.guides {
        let (a, b) = if guide.vertical {
            (view.screen(BoardPoint { x: guide.at, y: guide.from }), view.screen(BoardPoint { x: guide.at, y: guide.to }))
        } else {
            (view.screen(BoardPoint { x: guide.from, y: guide.at }), view.screen(BoardPoint { x: guide.to, y: guide.at }))
        };
        let mut builder = PathBuilder::stroke(px(1.));
        builder.move_to(a);
        builder.line_to(b);
        if let Ok(path) = builder.build() {
            window.paint_path(path, theme.guide);
        }
    }
    if let Some((at, radius)) = scene.eraser {
        let p = view.screen(at);
        let r = px(radius as f32);
        let circle = Bounds { origin: point(p.x - r, p.y - r), size: size(r * 2., r * 2.) };
        window.paint_quad(quad(circle, r, transparent_black(), px(1.), theme.text.opacity(0.8), BorderStyle::Solid));
    }
}

/// Unused for now; kept so the texture type stays linked to boards.
#[allow(dead_code)]
fn texture_bytes(texture: &Texture) -> usize {
    texture.bytes()
}

#[cfg(test)]
mod tests {
    use super::key_input;
    use gpui_kit::Keystroke;

    #[test]
    fn shifted_symbols_carry_shift_as_the_dom_reports_it() {
        let key = |s: &str| key_input(&Keystroke::parse(s).unwrap(), false).unwrap();
        let bang = key("!");
        assert_eq!((bang.code.as_str(), bang.shift), ("Digit1", true));
        let help = key("?");
        assert_eq!((help.code.as_str(), help.shift), ("Slash", true));
        let one = key("1");
        assert_eq!((one.code.as_str(), one.shift), ("Digit1", false));
        assert!(key("cmd-=").meta && !key("cmd-=").shift);
    }
}
