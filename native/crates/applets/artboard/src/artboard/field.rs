//! The note text field (`NoteEditor` in `ArtboardView.tsx`): laid over the
//! note while it edits and following the camera, the note's rotation, scale
//! and mirroring, as Electron's textarea does with its CSS transform.
//!
//! gpui can't turn an element, so the field is the Drawing applet's
//! (`crate::drawing::field`): the note editor's document model and commands
//! over the note's Markdown, IME through gpui's input handler, and the text
//! painted by the canvas's own renderer as a picture drawn with the note's
//! transform, with the caret's lines showing their source
//! (`drawing::field`). The caret and selection are mapped through the same
//! transform, so they turn and mirror with the text. Escape or ⌘Enter
//! finishes; so does a press outside the note.

use super::canvas::{BoardCanvas, View, polygon};
use super::rasters::note_shape;
use crate::drawing::field::{FieldKey, TextField, field_key};
use artboard::geometry::{Point as BoardPoint, apply, invert, item_matrix, local_box};
use artboard::model::Item;
use canvas_core::geom::Point;
use canvas_core::raster::kurbo::Affine as KAffine;
use drawing::field::{FieldGeometry, field_geometry};
use drawing::model::{Shape, ShapeKind};
use gpui_kit::*;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// The largest side of the field's picture, in pixels.
const MAX_SIDE: f64 = 4096.;
/// `placeholder` of the textarea.
const PLACEHOLDER: &str = "Write a note (Markdown)";

pub struct NoteField {
    pub id: String,
    pub text: TextField,
    /// The text as a picture: its key, the image and the item-unit box it covers.
    picture: Option<(u64, Arc<RenderImage>, [f64; 4])>,
}

impl BoardCanvas {
    /// Keeps the field in step with the note the editor is editing.
    pub(super) fn sync_field(&mut self) {
        let editing = self.editor.editing().map(str::to_owned);
        match (&self.field, editing) {
            (Some(field), Some(id)) if field.id == id => {}
            (_, Some(id)) => {
                self.close_field();
                let text = self.editor.store.get(&id).and_then(|i| i.note().map(|n| n.text.clone())).unwrap_or_default();
                // The caret starts at the end (`setSelectionRange(length, length)`).
                self.field = Some(NoteField { text: TextField::new(id.clone(), &text, None, false, true), id, picture: None });
            }
            (Some(_), None) => self.close_field(),
            (None, None) => {}
        }
    }

    fn close_field(&mut self) {
        if let Some(field) = self.field.take()
            && let Some((_, image, _)) = field.picture
        {
            self.retired.push(image);
        }
    }

    /// The note being edited, and the drawings' text shape its text lays out as.
    fn field_note(&self) -> Option<(Arc<Item>, Shape)> {
        let field = self.field.as_ref()?;
        let item = self.editor.store.get(&field.id)?;
        let mut shape = note_shape(&item, item.note()?);
        if let ShapeKind::Text { text, .. } = &mut shape.kind {
            *text = field.text.text().to_owned();
        }
        Some((item, shape))
    }

    /// A window point in the text shape's frame.
    fn field_local(&self, item: &Item, shape: &Shape, position: gpui_kit::Point<Pixels>) -> (BoardPoint, Point) {
        let at = position - self.bounds.origin;
        let world = self.editor.to_world(BoardPoint { x: f64::from(at.x), y: f64::from(at.y) });
        let local = apply(&invert(&item_matrix(item)), world);
        (local, Point { x: local.x - shape.x, y: local.y - shape.y })
    }

    fn field_geometry(&self) -> Option<(Arc<Item>, Shape, FieldGeometry)> {
        let (item, shape) = self.field_note()?;
        let field = &self.field.as_ref()?.text;
        let geometry = field_geometry(&shape, field.text(), field.range())?;
        Some((item, shape, geometry))
    }

    /// The text offset under a window point; with `inside`, only over the note's card.
    pub(super) fn field_offset(&self, position: gpui_kit::Point<Pixels>, inside: bool) -> Option<usize> {
        let (item, shape, geometry) = self.field_geometry()?;
        let (local, point) = self.field_local(&item, &shape, position);
        let card = local_box(&item);
        let slack = 4. / (self.editor.camera.z * item.scale).max(1e-6);
        let over = local.x >= card.x - slack
            && local.x <= card.x + card.w + slack
            && local.y >= card.y - slack
            && local.y <= card.y + card.h + slack;
        (over || !inside).then(|| geometry.offset_at(point))
    }

    /// A press on the field: places the caret, or selects a word (double) or line (triple).
    pub(super) fn field_press(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) -> bool {
        if event.button != MouseButton::Left {
            return false;
        }
        let Some(offset) = self.field_offset(event.position, true) else { return false };
        let field = &mut self.field.as_mut().expect("field").text;
        match event.click_count {
            2 => {
                let text = field.text();
                let start = text[..offset]
                    .rfind(|c: char| !c.is_alphanumeric())
                    .map_or(0, |i| i + text[i..].chars().next().map_or(1, char::len_utf8));
                let end = text[offset..].find(|c: char| !c.is_alphanumeric()).map_or(text.len(), |i| offset + i);
                field.set_selection(start, end);
            }
            3 => {
                field.command(editor_core::EditorCommand::SelectLine);
            }
            _ => {
                let anchor = if event.modifiers.shift { field.selection().0 } else { offset };
                field.set_selection(anchor, offset);
                field.anchor = Some(anchor);
            }
        }
        cx.notify();
        true
    }

    /// A drag selecting text in the field.
    pub(super) fn field_drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) -> bool {
        let Some(anchor) = self.field.as_ref().and_then(|f| f.text.anchor) else { return false };
        if event.pressed_button != Some(MouseButton::Left) {
            self.field.as_mut().expect("field").text.anchor = None;
            return false;
        }
        if let Some(offset) = self.field_offset(event.position, false) {
            self.field.as_mut().expect("field").text.set_selection(anchor, offset);
            cx.notify();
        }
        true
    }

    pub(super) fn field_release(&mut self) -> bool {
        self.field.as_mut().is_some_and(|f| f.text.anchor.take().is_some())
    }

    /// Gives the editor the field's text after an edit (the note lays out again).
    fn field_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(field) = &self.field {
            let (id, text) = (field.id.clone(), field.text.text().to_owned());
            self.editor.update_note_text(&id, &text);
        }
        self.changed(cx);
        cx.notify();
    }

    fn finish_field(&mut self, cx: &mut Context<Self>) {
        self.editor.finish_editing();
        self.changed(cx);
        cx.notify();
    }

    /// A key while the field edits; true when the field took it. In Vim
    /// mode the engine has it first (`drawing::field::TextField::vim_key`).
    pub(super) fn field_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let on = crate::vim_mode::enabled(cx);
        let Some(field) = self.field.as_mut() else { return false };
        field.text.sync_vim(on);
        let clipboard = || crate::vim_mode::read_clipboard(cx);
        match field.text.vim_key(&event.keystroke, &clipboard) {
            crate::drawing::field::VimField::Own => {}
            crate::drawing::field::VimField::Finish => {
                self.finish_field(cx);
                return true;
            }
            crate::drawing::field::VimField::Taken { changed, clipboard } => {
                if let Some(text) = clipboard {
                    crate::vim_mode::write_clipboard(text, cx);
                }
                if changed {
                    self.field_changed(cx);
                } else {
                    cx.notify();
                }
                return true;
            }
        }
        let Some(field) = self.field.as_mut() else { return false };
        let Some(action) = field_key(&event.keystroke, false) else { return false };
        match action {
            FieldKey::Finish => self.finish_field(cx),
            FieldKey::Copy | FieldKey::Cut => {
                let text = field.text.selected_text();
                if !text.is_empty() {
                    crate::app_clipboard::write_text(text, cx);
                }
                if matches!(action, FieldKey::Cut) && field.text.command(editor_core::EditorCommand::Backspace) {
                    self.field_changed(cx);
                }
            }
            FieldKey::Paste => {
                if let Some(text) = crate::app_clipboard::read(cx).and_then(|item| item.text())
                    && self.field.as_mut().expect("field").text.paste(&text)
                {
                    self.field_changed(cx);
                }
            }
            FieldKey::Command(command) => {
                // Up and Down follow wrapped rows.
                if let editor_core::EditorCommand::LineUp { extend } | editor_core::EditorCommand::LineDown { extend } = command
                    && let Some((_, _, geometry)) = self.field_geometry()
                {
                    let field = &mut self.field.as_mut().expect("field").text;
                    let down = matches!(command, editor_core::EditorCommand::LineDown { .. });
                    let (anchor, head) = field.selection();
                    let next = geometry.vertical(head, down).unwrap_or(if down { field.text().len() } else { 0 });
                    field.set_selection(if extend { anchor } else { next }, next);
                    cx.notify();
                    return true;
                }
                if self.field.as_mut().expect("field").text.command(command) {
                    self.field_changed(cx);
                } else {
                    cx.notify();
                }
            }
        }
        true
    }

    /// The caret at `offset` in window points: its top and bottom, turned with the note.
    pub fn caret_line(&self, offset: usize) -> Option<(gpui_kit::Point<Pixels>, gpui_kit::Point<Pixels>)> {
        let (item, shape, geometry) = self.field_geometry()?;
        let (top, height) = geometry.caret(offset);
        let m = item_matrix(&item);
        let screen = |p: Point| {
            let s = self.editor.to_screen(apply(&m, BoardPoint { x: shape.x + p.x, y: shape.y + p.y }));
            self.bounds.origin + point(px(s.x as f32), px(s.y as f32))
        };
        Some((screen(top), screen(Point { x: top.x, y: top.y + height })))
    }

    /// The caret's window bounds, for input methods.
    fn caret_bounds(&self, offset: usize) -> Option<Bounds<Pixels>> {
        let (a, b) = self.caret_line(offset)?;
        Some(Bounds::from_corners(point(a.x.min(b.x), a.y.min(b.y)), point(a.x.max(b.x) + px(2.), a.y.max(b.y))))
    }
}

/// Paints the field over its note's card: the selection, the text, then the caret.
pub(super) fn paint_field(board: &mut BoardCanvas, view: &View, dpr: f64, accent: Hsla, window: &mut Window) {
    for image in board.retired.drain(..) {
        let _ = window.drop_image(image);
    }
    let Some((item, mut shape, geometry)) = board.field_geometry() else { return };
    let mut retired = Vec::new();
    let Some(field) = board.field.as_mut() else { return };
    let range = field.text.range();
    let m = item_matrix(&item);
    let origin = (shape.x, shape.y);
    let to_window = |p: Point| view.screen(apply(&m, BoardPoint { x: origin.0 + p.x, y: origin.1 + p.y }));
    let mut tint = accent;
    tint.a = 0.3;
    for rect in geometry.selection_rects(range.0, range.1) {
        let quad = [
            Point { x: rect.x, y: rect.y },
            Point { x: rect.x + rect.w, y: rect.y },
            Point { x: rect.x + rect.w, y: rect.y + rect.h },
            Point { x: rect.x, y: rect.y + rect.h },
        ]
        .map(to_window);
        if let Some(path) = polygon(&quad, None, None) {
            window.paint_path(path, tint);
        }
    }
    // The text, or the placeholder, as a picture in the item's units.
    let empty = field.text.text().is_empty();
    if empty && let ShapeKind::Text { text, .. } = &mut shape.kind {
        *text = PLACEHOLDER.into();
    }
    let card = local_box(&item);
    // Room for revealed Markdown marks past the laid-out width.
    let area = [card.x - 8., card.y - 8., card.w + 16. + (card.w * 0.25).max(40.), card.h + 16. + 40.];
    let scale = (item.scale * view.camera.2 * dpr).min(MAX_SIDE / area[2].max(area[3]).max(1.)).max(1e-3);
    let key = {
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        field.text.text().hash(&mut hash);
        range.hash(&mut hash);
        scale.to_bits().hash(&mut hash);
        area.map(f64::to_bits).hash(&mut hash);
        hash.finish()
    };
    if field.picture.as_ref().is_none_or(|(k, _, _)| *k != key) {
        let (w, h) = ((area[2] * scale).ceil().clamp(1., MAX_SIDE), (area[3] * scale).ceil().clamp(1., MAX_SIDE));
        let mut raster = canvas_core::raster::Raster::new(w as u16, h as u16);
        let base = KAffine::scale(scale) * KAffine::translate((-area[0], -area[1]));
        let reveal = (!empty).then_some(range);
        drawing::markdown::with_reveal(reveal, || {
            let paint = drawing::paint::paint_shape(&shape, &drawing::model::DARK_PALETTE);
            let text = drawing::paint::Paint { ops: paint.ops.into_iter().filter(|op| op.is_text()).collect(), ..paint };
            let none = |_: &str| None;
            drawing::render::render_paint(&mut raster, &text, base, &none, if empty { 0.45 } else { 1. }, false);
        });
        let pixmap = raster.finish();
        if let Some(buffer) = image::RgbaImage::from_raw(pixmap.width() as u32, pixmap.height() as u32, canvas_core::raster::bgra(&pixmap))
        {
            let image = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
            let covered = [area[0], area[1], w / scale, h / scale];
            if let Some((_, old, _)) = field.picture.replace((key, image, covered)) {
                retired.push(old);
            }
        }
    }
    if let Some((_, image, covered)) = &field.picture {
        let to = view.item_affine(&item, (covered[0], covered[1]));
        let origin = to.apply(0., 0.);
        let (u, v) = (to.linear(covered[2], 0.), to.linear(0., covered[3]));
        let quad = ImageQuad {
            origin: crate::images::pt(origin.0, origin.1),
            u: crate::images::pt(u.0, u.1),
            v: crate::images::pt(v.0, v.1),
            source: None,
            opacity: 1.,
            grayscale: false,
            nearest: false,
            edges: ImageQuad::ALL_EDGES,
        };
        let _ = window.paint_image_quad(quad, image.clone(), 0);
    }
    // Vim's normal mode: a block over the grapheme (the accent at 45%).
    if let Some((from, to)) = field.text.vim_block() {
        let mut block = accent;
        block.a = 0.45;
        let rects = geometry.selection_rects(from, to);
        if rects.is_empty() {
            let (top, height) = geometry.caret(from);
            let (a, b) = (to_window(top), to_window(Point { x: top.x, y: top.y + height }));
            let width = (3. * item.scale * view.camera.2).clamp(2., 6.) as f32;
            if let Some(path) = polygon(&[a, b], Some(width), None) {
                window.paint_path(path, block);
            }
        }
        for rect in rects {
            let quad = [
                Point { x: rect.x, y: rect.y },
                Point { x: rect.x + rect.w, y: rect.y },
                Point { x: rect.x + rect.w, y: rect.y + rect.h },
                Point { x: rect.x, y: rect.y + rect.h },
            ]
            .map(to_window);
            if let Some(path) = polygon(&quad, None, None) {
                window.paint_path(path, block);
            }
        }
    } else if range.0 == range.1 && (field.text.moved.elapsed().as_millis() / 530) % 2 == 0 {
        // The caret blinks as the textarea's does.
        let (top, height) = geometry.caret(field.text.selection().1);
        let (a, b) = (to_window(top), to_window(Point { x: top.x, y: top.y + height }));
        let width = (1.5 * item.scale * view.camera.2).clamp(1., 3.) as f32;
        if let Some(path) = polygon(&[a, b], Some(width), None) {
            window.paint_path(path, accent);
        }
    }
    board.retired.extend(retired);
    window.request_animation_frame();
}

impl EntityInputHandler for BoardCanvas {
    fn text_for_range(
        &mut self,
        range: std::ops::Range<usize>,
        adjusted: &mut Option<std::ops::Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let field = &self.field.as_ref()?.text;
        let (from, to) = (field.from_utf16(range.start), field.from_utf16(range.end));
        *adjusted = Some(field.to_utf16(from)..field.to_utf16(to));
        Some(field.text()[from..to].to_owned())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let field = &self.field.as_ref()?.text;
        let (anchor, head) = field.selection();
        Some(UTF16Selection { range: field.to_utf16(anchor.min(head))..field.to_utf16(anchor.max(head)), reversed: head < anchor })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<std::ops::Range<usize>> {
        let field = &self.field.as_ref()?.text;
        field.marked.as_ref().map(|m| field.to_utf16(m.start)..field.to_utf16(m.end))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        if let Some(field) = self.field.as_mut() {
            field.text.marked = None;
        }
    }

    fn replace_text_in_range(&mut self, range: Option<std::ops::Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.field.as_mut().map(|f| &mut f.text).filter(|f| f.takes_text()) else { return };
        let changed = match (field.marked.take(), range) {
            (Some(marked), _) => field.replace(marked, text),
            (None, Some(range)) => {
                let range = field.from_utf16(range.start)..field.from_utf16(range.end);
                field.replace(range, text)
            }
            (None, None) => field.insert(text),
        };
        if changed {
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
        let Some(field) = self.field.as_mut().map(|f| &mut f.text).filter(|f| f.takes_text()) else { return };
        let range = match (field.marked.clone(), range) {
            (Some(marked), _) => marked,
            (None, Some(range)) => field.from_utf16(range.start)..field.from_utf16(range.end),
            (None, None) => field.range().0..field.range().1,
        };
        let phase = if field.marked.is_some() { editor_core::CompositionPhase::Update } else { editor_core::CompositionPhase::Start };
        // UTF-16 offsets within the marked text, to bytes.
        let byte = |unit: usize| {
            let mut count = 0;
            for (i, c) in text.char_indices() {
                if count >= unit {
                    return i;
                }
                count += c.len_utf16();
            }
            text.len()
        };
        let selected = selected.map(|s| (byte(s.start), byte(s.end)));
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
        let offset = self.field.as_ref()?.text.from_utf16(range.start);
        self.caret_bounds(offset)
    }

    fn character_index_for_point(&mut self, position: gpui_kit::Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let offset = self.field_offset(position, false)?;
        Some(self.field.as_ref()?.text.to_utf16(offset))
    }
}
