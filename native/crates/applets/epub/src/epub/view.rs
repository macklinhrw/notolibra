//! Drawing and input for the reader (`EpubPane.tsx`'s markup and
//! `epub.css`): the reading row (chapter margins either side of the pages),
//! the floating toolbar and footer, the loading and error states, and the
//! pages themselves: each column's picture, with highlights and the
//! selection painted beneath its text.
//!
//! Taps follow `tap-zones.ts`: a plain click in the outer thirds of the
//! reading row turns the page, the centre third toggles pinned chrome; a
//! click that moved, made or had a selection, came with modifiers, landed
//! on a link or a highlight does neither. In the outer thirds every click
//! turns a page at once, whatever its click count, so rapid clicks turn
//! as many pages (Electron waits 240 ms for a possible double click and
//! ignores repeated clicks); a double click there doesn't select a word
//! (dragging does, and a double click in the centre). The centre's chrome
//! toggle still waits 240 ms, leaving room for a double click.

use super::colors::hsla;
use super::{EpubPane, Press, Shown, SidebarTab, Status};
use epub::highlights::HighlightColor;
use epub_engine::Pointer;
use epub_engine::book::FixedPage;
use epub_engine::worker::Command;
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::time::{Duration, Instant};

/// `.epub-edge`: the chapter margins (32 px in panes up to 560 px wide).
fn edge_width(pane: Pixels) -> Pixels {
    if pane <= px(560.) { px(32.) } else { px(44.) }
}

/// Highlight opacity over the page (`--overlayer-highlight-opacity`).
fn highlight_opacity(dark: bool) -> f32 {
    if dark { 0.34 } else { 0.42 }
}

/// A CSS `#rrggbb` colour as gpui's.
pub fn css_color(text: &str) -> Hsla {
    let hex = u32::from_str_radix(text.trim_start_matches('#'), 16).unwrap_or(0);
    rgb(hex).into()
}

/// Where a column is drawn in the reading area: reflowable columns at the
/// paginator's positions, mirrored when the section reads right to left
/// (its first page on the right), and fixed-layout pages where their
/// spread places them.
pub fn column_frame(shown: &Shown, column: usize) -> FixedPage {
    if let Some(page) = shown.spread.fixed.get(column) {
        return *page;
    }
    let g = shown.geometry;
    let slot = if shown.spread.rtl { g.columns.saturating_sub(1).saturating_sub(column) } else { column };
    FixedPage { x: g.column_x(slot), y: g.container_y, width: g.column_width, height: g.container_height, scale: 1. }
}

impl EpubPane {
    /// The column under a window position: its index and the position
    /// within it (CSS pixels from its top-left). `clamp` picks the nearest
    /// column for drags that leave the text.
    pub fn column_at(&self, position: Point<Pixels>, clamp: bool) -> Option<(usize, f32, f32)> {
        let shown = self.shown.as_ref()?;
        let book = self.book_bounds.get();
        let x = f32::from(position.x - book.left());
        let y = f32::from(position.y - book.top());
        let mut best: Option<(f32, usize)> = None;
        for column in 0..shown.images.len().max(shown.text.len()) {
            let frame = column_frame(shown, column);
            let distance = if x < frame.x {
                frame.x - x
            } else if x > frame.x + frame.width {
                x - frame.x - frame.width
            } else {
                0.
            };
            if best.is_none_or(|(d, _)| distance < d) {
                best = Some((distance, column));
            }
        }
        let (distance, column) = best?;
        let frame = column_frame(shown, column);
        let inside = distance == 0. && y >= frame.y && y <= frame.y + frame.height;
        // Fixed-layout pages are scaled: back to the page's own pixels.
        (inside || clamp)
            .then(|| (column, (x - frame.x).clamp(0., frame.width) / frame.scale, (y - frame.y).clamp(0., frame.height) / frame.scale))
    }

    /// A highlight under a window position.
    fn highlight_at(&self, position: Point<Pixels>) -> Option<(String, Bounds<Pixels>)> {
        let shown = self.shown.as_ref()?;
        let (column, x, y) = self.column_at(position, false)?;
        let drawn = self.drawn_colors();
        for (cfi, rects) in &shown.spread.highlights {
            if !drawn.contains_key(cfi) {
                continue;
            }
            if rects.iter().any(|(c, r)| *c == column && x >= r.x && x <= r.x + r.width && y >= r.y && y <= r.y + r.height) {
                return Some((cfi.clone(), self.anchor_of(rects)?));
            }
        }
        None
    }

    /// A link under a window position.
    fn link_at(&self, position: Point<Pixels>) -> bool {
        let Some(shown) = self.shown.as_ref() else { return false };
        let Some((column, x, y)) = self.column_at(position, false) else { return false };
        shown.spread.links.iter().any(|(c, r, _)| *c == column && x >= r.x && x <= r.x + r.width && y >= r.y && y <= r.y + r.height)
    }

    /// The first line of a range, in window coordinates (`rangeRect`).
    pub fn anchor_of(&self, rects: &[(usize, epub_engine::chapter::Rect)]) -> Option<Bounds<Pixels>> {
        let shown = self.shown.as_ref()?;
        let book = self.book_bounds.get();
        let (column, rect) = rects.iter().find(|(_, r)| r.width > 0. || r.height > 0.)?;
        let frame = column_frame(shown, *column);
        let x = book.left() + px(frame.x + rect.x * frame.scale);
        let y = book.top() + px(frame.y + rect.y * frame.scale);
        Some(Bounds::new(point(x, y), size(px(rect.width * frame.scale), px(rect.height * frame.scale))))
    }

    /// Presses in the book close an open drawer or menu, which consumes
    /// them (`dismiss`).
    fn dismiss(&mut self, cx: &mut Context<Self>) -> bool {
        let mut consumed = false;
        if self.sidebar().is_some() {
            self.set_sidebar(None, cx);
            consumed = true;
        }
        if self.selection.is_some() || self.editing.is_some() {
            self.selection = None;
            self.close_editor(cx);
            if let Some(worker) = &self.worker {
                worker.send(Command::ClearSelection);
            }
            consumed = true;
        }
        if self.settings_open {
            self.settings_open = false;
            consumed = true;
        }
        consumed
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.tap_task = None;
        if event.click_count == 1 && self.dismiss(cx) {
            self.press = None;
            cx.notify();
            return;
        }
        let column = self.column_at(event.position, false);
        self.press = Some(Press {
            position: event.position,
            at: Instant::now(),
            moved: false,
            selected: self.selection.is_some(),
            column: column.map(|c| c.0),
        });
        // Repeated clicks in the turning zones are more turns, not word
        // selection.
        if event.click_count >= 2 && self.turn_zone(event.position).is_some() {
            return;
        }
        if let (Some((column, x, y)), Some(worker)) = (column.filter(|_| !self.fixed()), &self.worker) {
            let kind = if event.click_count >= 2 { Pointer::DoubleClick } else { Pointer::Down };
            worker.send(Command::Pointer { kind, column, x, y });
        }
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(press) = &mut self.press else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        if !press.moved && (event.position - press.position).magnitude() > 6. {
            press.moved = true;
        }
        if press.moved && press.column.is_some() {
            if let (Some((column, x, y)), Some(worker)) = (self.column_at(event.position, true), &self.worker) {
                worker.send(Command::Pointer { kind: Pointer::Drag, column, x, y });
            }
        }
        let _ = window;
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(press) = self.press.take() else { return };
        if let (Some((column, x, y)), Some(worker)) = (self.column_at(event.position, true), &self.worker) {
            if press.column.is_some() && event.click_count < 2 {
                worker.send(Command::Pointer { kind: Pointer::Up, column, x, y });
            }
        }
        // Any click in the turning zones turns, however many came before.
        let zone = self.turn_zone(event.position);
        if press.moved
            || (event.click_count > 1 && zone.is_none())
            || press.at.elapsed() > Duration::from_millis(450)
            || event.modifiers.modified()
        {
            return;
        }
        // A click on a drawn highlight opens its editor.
        if let Some((cfi, anchor)) = self.highlight_at(event.position) {
            self.highlight_clicked = Some(Instant::now());
            self.open_editor(cfi, anchor, false, cx);
            return;
        }
        if self.link_at(event.position) {
            if let (Some((column, x, y)), Some(worker)) = (self.column_at(event.position, false), &self.worker) {
                worker.send(Command::Click { column, x, y });
            }
            return;
        }
        if press.selected || self.selection.is_some() {
            return;
        }
        let area = self.reading_bounds.get();
        if area.size.width <= px(0.) || !area.contains(&event.position) {
            return;
        }
        let fraction = f32::from(event.position.x - area.left()) / f32::from(area.size.width);
        let middle = fraction > 1. / 3. && fraction < 2. / 3.;
        let _ = window;
        if let Some(forward) = zone {
            // At once: the next frame shows the page.
            self.turn(forward, cx);
            return;
        }
        self.tap_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(240)).await;
            let _ = this.update(cx, |this, cx| {
                this.tap_task = None;
                if this.selection.is_some() || this.highlight_clicked.is_some_and(|at| at.elapsed() < Duration::from_millis(500)) {
                    return;
                }
                if middle {
                    this.settings_open = false;
                    this.pinned = !this.pinned;
                    cx.notify();
                } else {
                    this.turn(fraction >= 2. / 3., cx);
                }
            });
        }));
    }

    /// The page-turning zone under a window position: the outer thirds of
    /// the reading row (`Some(true)` for the right one).
    fn turn_zone(&self, position: Point<Pixels>) -> Option<bool> {
        let area = self.reading_bounds.get();
        if area.size.width <= px(0.) || !area.contains(&position) {
            return None;
        }
        let fraction = f32::from(position.x - area.left()) / f32::from(area.size.width);
        if fraction <= 1. / 3. {
            Some(false)
        } else if fraction >= 2. / 3. {
            Some(true)
        } else {
            None
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        if keystroke.key == "escape" {
            if self.editing.is_some() {
                self.close_editor(cx);
            } else if self.settings_open {
                self.settings_open = false;
            } else if self.sidebar().is_some() {
                self.set_sidebar(None, cx);
            } else if self.pinned || self.hover {
                self.pinned = false;
                self.hover = false;
            }
            cx.notify();
            return;
        }
        // An open drawer or settings takes the arrows (`panel_keys`).
        if keystroke.modifiers.modified()
            || self.editing.as_ref().is_some_and(|e| e.focus)
            || self.settings_open
            || self.sidebar().is_some()
        {
            return;
        }
        match keystroke.key.as_str() {
            "right" | "pagedown" => {
                cx.stop_propagation();
                self.turn(true, cx);
            }
            "left" | "pageup" => {
                cx.stop_propagation();
                self.turn(false, cx);
            }
            _ => {}
        }
    }

    /// The progress bar under the pointer: `0..=1`.
    fn scrub_to(&mut self, position: Point<Pixels>, done: bool, cx: &mut Context<Self>) {
        let bounds = self.scrub_bounds.get();
        if bounds.size.width <= px(0.) {
            return;
        }
        let fraction = crate::reading::track_fraction(bounds, position.x);
        // `max="1000" step="1"`.
        let fraction = (fraction * 1000.).round() / 1000.;
        self.scrub = (!done).then_some(fraction);
        let due = self.scrub_sent.is_none_or(|at| at.elapsed() > Duration::from_millis(80));
        if done || due {
            self.scrub_sent = Some(Instant::now());
            self.go_to(epub_engine::Target::Fraction(fraction as f64), cx);
        }
        cx.notify();
    }
}

use crate::reading::duration;

// The reader's keys in Vim mode (docs/keymaps.md → Readers;
// docs/research/keymaps.md §5.9: zathura's J and K, `gg` `G`, `]]` `[[`
// chapters, and `Space m` for the bookmark and the sidebar).
actions!(epub_pane, [NextPage, PreviousPage, NextChapter, PreviousChapter, BookStart, BookEnd, ToggleBookmark, ShowContents, ShowNotes]);

impl EpubPane {
    fn vim_listeners(root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        root.on_action(cx.listener(|this, _: &NextPage, _, cx| this.turn(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousPage, _, cx| this.turn(false, cx)))
            .on_action(cx.listener(|this, _: &NextChapter, _, cx| this.chapter(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousChapter, _, cx| this.chapter(false, cx)))
            // Vim's *N*`gg` and *N*`G`: page N of the chapter.
            .on_action(cx.listener(|this, _: &BookStart, _, cx| match crate::vim_layer::take_count(cx) {
                Some(page) => this.go_to_page(page, cx),
                None => this.go_to(epub_engine::Target::Fraction(0.), cx),
            }))
            .on_action(cx.listener(|this, _: &BookEnd, _, cx| match crate::vim_layer::take_count(cx) {
                Some(page) => this.go_to_page(page, cx),
                None => this.go_to(epub_engine::Target::Fraction(1.), cx),
            }))
            .on_action(cx.listener(|this, _: &ToggleBookmark, _, cx| this.toggle_bookmark(cx)))
            // ⇥: the contents, or closes whichever tab of the drawer shows.
            .on_action(cx.listener(|this, _: &ShowContents, window, cx| match this.sidebar() {
                Some(_) => this.set_sidebar(None, cx),
                None => this.toggle_drawer(SidebarTab::Contents, window, cx),
            }))
            .on_action(cx.listener(|this, _: &ShowNotes, window, cx| this.toggle_drawer(SidebarTab::Notes, window, cx)))
    }
}

impl Render for EpubPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drop_retired(window);
        let c = self.colors;
        let (opacity, fading) = self.chrome_opacity();
        if fading {
            window.request_animation_frame();
        }
        let entity = cx.entity().downgrade();
        let pane = entity.clone();
        let pane_width = self.reading_bounds.get().size.width;
        let narrow = pane_width > px(0.) && pane_width <= px(420.);
        let edge = edge_width(if pane_width > px(0.) { pane_width } else { px(800.) });
        let ready = self.status == Status::Ready;
        let spread = self.current().cloned();
        // The edge arrows turn pages (Macklin's request, October 18, 2026;
        // Electron's go to the previous and next chapter).
        let (back, forward) = spread.as_ref().map_or((false, false), |s| (s.previous.is_some(), s.next.is_some()));

        // The pages.
        let shown = self.shown.clone();
        // Neighbours not yet painted: painted once, masked, so their
        // pictures and glyphs are in the atlas before they are shown.
        // Not in the frame that shows a new spread (that one must be quick),
        // and one at a time.
        let place = self.shown.as_ref().map(|s| s.spread.place);
        let just_turned = place != self.last_rendered;
        self.last_rendered = place;
        let unwarmed = self.neighbors.iter().filter(|n| !n.warmed.get()).count();
        let warm: Vec<Shown> =
            if just_turned { Vec::new() } else { self.neighbors.iter().filter(|n| !n.warmed.get()).take(1).cloned().collect() };
        if unwarmed > warm.len() {
            window.request_animation_frame();
        }
        let drawn = self.drawn_colors();
        let spoken = self.reading().and_then(|r| r.current.clone());
        let selection = self.selection.clone();
        let book_bounds = self.book_bounds.clone();
        let measured = self.measured;
        let face_failed = self.face_failed.clone();
        if self.face_failed.get() && !self.pictures_only {
            // A text face gpui resolves differently: pictures for everything.
            self.pictures_only = true;
            if let Some(worker) = &self.worker {
                worker.send(Command::PicturesOnly);
                // The worker starts a new layout generation for it; keep in step.
                self.generation += 1;
                if let Some(geometry) = self.geometry {
                    self.geometries.insert(self.generation, geometry);
                }
            }
        }
        let pages = canvas(
            move |bounds, window, cx| {
                book_bounds.set(bounds);
                let scale = window.scale_factor();
                if measured != Some((bounds.size, scale)) {
                    let entity = entity.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = entity.update(cx, |this, cx| this.measured(bounds.size, scale, cx));
                    });
                }
            },
            move |bounds, _, window, _| {
                let scale = window.scale_factor();
                let snap = |v: Pixels| px((f32::from(v) * scale).round() / scale);
                if !warm.is_empty() {
                    window.with_content_mask(Some(ContentMask { bounds: Bounds::new(bounds.origin, size(px(0.), px(0.))) }), |window| {
                        for neighbour in &warm {
                            neighbour.warmed.set(true);
                            for column in 0..neighbour.images.len().max(neighbour.text.len()) {
                                let frame = column_frame(neighbour, column);
                                let origin = point(snap(bounds.left() + px(frame.x)), snap(bounds.top() + px(frame.y)));
                                if let Some(Some(image)) = neighbour.images.get(column) {
                                    let size = image.size(0);
                                    let image_bounds = Bounds::new(
                                        origin,
                                        gpui_kit::size(px(size.width.0 as f32 / scale), px(size.height.0 as f32 / scale)),
                                    );
                                    let _ = window.paint_image(image_bounds, image_bounds, Corners::default(), image.clone(), 0, false);
                                }
                                for run in neighbour.text.get(column).into_iter().flatten() {
                                    let Some(font_id) = face_font(&run.face, window) else { continue };
                                    let [r, g, b, a] = run.color;
                                    let color: Hsla =
                                        Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a: a as f32 / 255. }.into();
                                    let size = px(run.size / scale);
                                    for &(id, x, y) in &run.glyphs {
                                        let _ = window.paint_glyph(
                                            point(origin.x + px(x / scale), origin.y + px(y / scale)),
                                            font_id,
                                            GlyphId(id),
                                            size,
                                            color,
                                        );
                                    }
                                }
                            }
                        }
                    });
                }
                let Some(shown) = shown else { return };
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    for (column, image) in shown.images.iter().enumerate() {
                        let frame = column_frame(&shown, column);
                        let origin = point(snap(bounds.left() + px(frame.x)), snap(bounds.top() + px(frame.y)));
                        let place = |r: &epub_engine::chapter::Rect| {
                            Bounds::new(point(origin.x + px(r.x), origin.y + px(r.y)), size(px(r.width), px(r.height)))
                        };
                        // The sentence being read aloud: a tint in the link
                        // colour, underlined, beneath highlights.
                        if let Some((_, rects)) =
                            spoken.as_ref().and_then(|spoken| shown.spread.highlights.iter().find(|(cfi, _)| cfi == spoken))
                        {
                            let mut tint = hsla(c.link);
                            tint.a = if c.dark { 0.22 } else { 0.13 };
                            let mut line = hsla(c.link);
                            line.a = 0.7;
                            for (_, rect) in rects.iter().filter(|(c, _)| *c == column) {
                                let bounds = place(rect);
                                window.paint_quad(gpui_kit::fill(bounds, tint));
                                let under = Bounds::new(point(bounds.left(), bounds.bottom() - px(1.5)), size(bounds.size.width, px(1.5)));
                                window.paint_quad(gpui_kit::fill(under, line));
                            }
                        }
                        // Fixed-layout books don't offer highlighting (Electron's neither).
                        for (cfi, rects) in shown.spread.highlights.iter().filter(|_| shown.spread.fixed.is_empty()) {
                            let Some(color) = drawn.get(cfi) else { continue };
                            let mut fill = css_color(color.fill());
                            fill.a = highlight_opacity(c.dark);
                            for (_, rect) in rects.iter().filter(|(c, _)| *c == column) {
                                window.paint_quad(gpui_kit::fill(place(rect), fill));
                            }
                        }
                        if let Some(selection) = &selection {
                            for (_, rect) in selection.rects.iter().filter(|(c, _)| *c == column) {
                                window.paint_quad(gpui_kit::fill(place(rect), hsla(c.selection)));
                            }
                        }
                        // The picture: everything but the text in system faces.
                        if let Some(image) = image {
                            let size = image.size(0);
                            let image_bounds =
                                Bounds::new(origin, gpui_kit::size(px(size.width.0 as f32 / scale), px(size.height.0 as f32 / scale)));
                            let _ = window.paint_image(image_bounds, image_bounds, Corners::default(), image.clone(), 0, false);
                        }
                        // The text, through gpui's own glyph atlas.
                        for run in shown.text.get(column).into_iter().flatten() {
                            let Some(font_id) = face_font(&run.face, window) else {
                                face_failed.set(true);
                                continue;
                            };
                            let [r, g, b, a] = run.color;
                            let color: Hsla =
                                Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a: a as f32 / 255. }.into();
                            let size = px(run.size / scale);
                            for &(id, x, y) in &run.glyphs {
                                let _ = window.paint_glyph(
                                    point(origin.x + px(x / scale), origin.y + px(y / scale)),
                                    font_id,
                                    GlyphId(id),
                                    size,
                                    color,
                                );
                            }
                        }
                    }
                });
            },
        )
        .size_full();

        let edge_button = |id: &'static str, icon: &'static str, enabled: bool, forward: bool| {
            div()
                .id(id)
                .w(edge)
                .h_full()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .text_color(hsla(c.muted))
                .when(enabled, |this| this.cursor_pointer())
                .occlude()
                .tooltip(move |window, cx| ::ui::Tip::new(if forward { "Next page" } else { "Previous page" }).build(window, cx))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.press = None;
                        this.edge_press = Some(forward);
                    }),
                )
                // Every click turns a page, however fast they come (as the
                // turning zones do), so on each release rather than on a
                // click, which needs its press here too.
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if enabled && this.edge_press.take() == Some(forward) {
                            this.turn(forward, cx);
                        }
                    }),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("{id}-mark")))
                        .w(px(26.))
                        .h(px(42.))
                        .rounded(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(if enabled { opacity } else { 0.2 * opacity })
                        .when(enabled, |this| this.hover(|s| s.bg(hsla(c.fill)).text_color(hsla(c.text))))
                        .child(::ui::Icon::new(icon).size_px(px(22.)).color(hsla(c.muted))),
                )
        };

        let reading = div()
            .id("epub-reading")
            .absolute()
            .inset_0()
            .flex()
            .flex_row()
            .child(edge_button("epub-edge-previous", "chevron-left", ready && back, false))
            .child(div().flex_1().h_full().min_w_0().relative().child(pages))
            .child(edge_button("epub-edge-next", "chevron-right", ready && forward, true))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up_out))
            .child(
                canvas(
                    {
                        let reading_bounds = self.reading_bounds.clone();
                        move |bounds, _, _| reading_bounds.set(bounds)
                    },
                    {
                        // The pointer, watched for the whole window: the toolbar's
                        // buttons (and their tooltips) take hover from the pane, so
                        // its own move and hover events stop while one is pointed at
                        // and the chrome would hide under the pointer.
                        move |bounds, _, window, _| {
                            let moved = pane.clone();
                            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                                if phase == DispatchPhase::Bubble {
                                    let _ = moved.update(cx, |this, cx| this.pointer_moved(event.position, bounds, cx));
                                }
                            });
                            let exited = pane.clone();
                            window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                                if phase == DispatchPhase::Bubble {
                                    let _ = exited.update(cx, |this, cx| this.pointer_left(cx));
                                }
                            });
                        }
                    },
                )
                .absolute()
                .size_full(),
            );

        // Toolbar.
        let title = self.title();
        let marked = !self.marked().is_empty();
        let book_note = self.book_note();
        let icon_button = |id: &'static str, icon: &'static str, label: &'static str| {
            // Over the page: a click here never reaches the turning zones.
            ::ui::Button::new(id).icon(icon).quiet().rounded_full().tooltip(label).occlude()
        };
        let capsule = || div().flex().gap(px(2.)).p(px(3.)).rounded_full().bg(hsla(c.fill));
        let sidebar = self.sidebar();
        let toolbar = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .flex()
            .items_center()
            .gap(px(if narrow { 6. } else { 12. }))
            .px(px(if narrow { 8. } else { 14. }))
            .py(px(12.))
            .opacity(opacity)
            .child(div().flex_1().flex().justify_start().when(sidebar.is_none(), |this| {
                this.child(capsule().child(icon_button("epub-contents", "list", "Contents and bookmarks").on_click(cx.listener(
                    |this, _, _, cx| {
                        let tab = match this.state.get("epubSidebar").and_then(serde_json::Value::as_str) {
                            Some("bookmarks") => SidebarTab::Bookmarks,
                            Some("notes") => SidebarTab::Notes,
                            _ => SidebarTab::Contents,
                        };
                        this.set_sidebar(Some(tab), cx);
                    },
                ))))
            }))
            .child(
                div()
                    .min_w_0()
                    .flex_shrink(1.)
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(hsla(c.muted))
                    .child(title),
            )
            .child(
                div().flex_1().flex().justify_end().child(
                    capsule()
                        .when(!self.fixed(), |this| {
                            let reading = self.reading().is_some();
                            this.child(
                                icon_button(
                                    "epub-read-aloud",
                                    "audio-lines",
                                    if reading { "Stop reading aloud" } else { "Read aloud from this page" },
                                )
                                .selected(reading)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.reading().is_some() {
                                        this.stop_reading(cx);
                                    } else if this.status == Status::Ready {
                                        this.read_aloud(None, cx);
                                    }
                                })),
                            )
                        })
                        .child({
                            let path = book_note.clone();
                            icon_button(
                                "epub-book-note",
                                "notebook-text",
                                if book_note.is_some() {
                                    "Open this book’s highlights note"
                                } else {
                                    "Highlight a passage to start this book’s note"
                                },
                            )
                            .disabled(book_note.is_none())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(path) = path.clone() {
                                    this.show_in_note(path, None, cx);
                                }
                            }))
                        })
                        .child(
                            ::ui::Button::new("epub-bookmark")
                                .leading(if marked { ::ui::Icon::filled("bookmark") } else { ::ui::Icon::new("bookmark") })
                                .quiet()
                                .rounded_full()
                                .selected(marked)
                                .occlude()
                                .tooltip(if marked { "Remove this page’s bookmark" } else { "Bookmark this page" })
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_bookmark(cx))),
                        )
                        .child(
                            ::ui::Button::new("epub-settings-toggle")
                                .quiet()
                                .rounded_full()
                                .selected(self.settings_open)
                                .occlude()
                                .items_end()
                                .pb(px(9.))
                                .gap(px(1.))
                                .tooltip("Reader settings")
                                .child(div().text_size(px(11.)).font_weight(FontWeight::MEDIUM).line_height(px(11.)).child("A"))
                                .child(div().text_size(px(16.)).font_weight(FontWeight::MEDIUM).line_height(px(16.)).child("A"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.status == Status::Ready {
                                        this.settings_open = !this.settings_open;
                                        this.more_open = false;
                                        cx.notify();
                                    }
                                })),
                        ),
                ),
            );

        // Footer.
        let fixed = self.fixed();
        let info = spread.as_ref().map(|s| s.info.clone()).unwrap_or_default();
        let fraction = self.scrub.map(|f| f as f64).unwrap_or(info.fraction);
        let percent = (info.fraction * 100.).round() as i64;
        let page_label = if fixed { format!("{percent}%") } else { format!("{} of {}", info.page, info.pages) };
        let scrub_bounds = self.scrub_bounds.clone();
        let footer = div()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(px(if narrow { 14. } else { 24. }))
            .pb(px(14.))
            .text_size(px(12.))
            .child(
                div()
                    .id("epub-scrubber")
                    .occlude()
                    .relative()
                    .w_full()
                    .h(px(14.))
                    .opacity(opacity)
                    .when(ready && !fixed, |this| this.cursor_pointer())
                    .child(
                        canvas(
                            move |bounds, _, _| scrub_bounds.set(bounds),
                            move |bounds, _, window, _| {
                                crate::reading::paint_track(bounds, fraction as f32, hsla(c.line), hsla(c.muted), window)
                            },
                        )
                        .size_full(),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            if this.status == Status::Ready && !this.fixed() {
                                this.scrub_to(event.position, false, cx);
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        if this.scrub.is_some() && event.pressed_button == Some(MouseButton::Left) {
                            this.scrub_to(event.position, false, cx);
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseUpEvent, _, cx| {
                            if this.scrub.is_some() {
                                this.scrub_to(event.position, true, cx);
                            }
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseUpEvent, _, cx| {
                            if this.scrub.is_some() {
                                this.scrub_to(event.position, true, cx);
                            }
                        }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(if narrow { 8. } else { 16. }))
                    .text_color(hsla(c.muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .opacity(opacity)
                            .when(narrow, |this| this.invisible())
                            .child(if info.chapter.is_empty() {
                                if ready { "Reading".to_owned() } else { String::new() }
                            } else {
                                info.chapter.clone()
                            }),
                    )
                    .child(match self.reading() {
                        Some(reading) => self.render_player(reading.paused, reading.loading, cx).into_any_element(),
                        None => div()
                            .flex_none()
                            .opacity(0.7 + 0.3 * opacity)
                            .child(if ready { page_label } else { String::new() })
                            .into_any_element(),
                    })
                    .child(div().flex_1().min_w_0().flex().justify_end().overflow_hidden().whitespace_nowrap().opacity(opacity).when(
                        ready,
                        |this| {
                            this.child(format!("{percent}%"))
                                .when(!fixed, |this| this.child(format!(" · {} left in chapter", duration(info.chapter_minutes))))
                        },
                    )),
            );

        // Loading and errors.
        let message = (!ready || self.error().is_some()).then(|| {
            let error = self.error().map(str::to_owned);
            div().absolute().inset_0().bg(hsla(c.bg)).flex().flex_col().items_center().justify_center().gap(px(12.)).p(px(24.)).child(
                match error {
                    Some(error) => ::ui::EmptyState::new("Unable to open this book")
                        .icon("book-open")
                        .description(error)
                        .action(
                            ::ui::Button::new("epub-retry")
                                .label("Try again")
                                .icon("rotate-cw")
                                .secondary()
                                .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                        )
                        .into_any_element(),
                    None => ::ui::EmptyState::new("Opening book…").icon("book-open").into_any_element(),
                },
            )
        });

        let notice = self.notice.as_ref().map(|(text, _)| {
            div()
                .absolute()
                .bottom(px(66.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(::ui::Toast::new(text.clone()).max_w(px(520.)))
        });

        let find = self.render_find(cx);
        let mut root = Self::panel_listeners(Self::find_listeners(Self::vim_listeners(div().id("epub-pane"), cx), cx), cx)
            .key_context(self.key_context())
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(hsla(c.bg))
            .text_color(hsla(c.text))
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .child(reading)
            .children(message)
            .child(toolbar)
            .child(footer)
            .children(notice)
            .children(find);
        if let Some(tab) = sidebar {
            root = root.child(self.render_sidebar(tab, window, cx));
        }
        if self.settings_open {
            root = root.child(self.render_settings(narrow, window, cx));
        }
        if let Some(menu) = self.render_menus(window, cx) {
            root = root.child(menu);
        }
        root = root.children(self.render_hints(cx));
        // The reader's controls take its page's colours (Sepia, Night).
        ::ui::themed(self.ui_colors(cx), root)
    }
}

impl EpubPane {
    fn mouse_up_out(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.press.as_ref().is_some_and(|press| press.moved) {
            self.mouse_up(event, window, cx);
        } else {
            self.press = None;
        }
    }
}

/// gpui's font for a system face the engine gave text in, confirmed to be
/// the same file (the probe characters' glyph ids match); `None` if not.
fn face_font(face: &epub_engine::text::Face, window: &Window) -> Option<FontId> {
    thread_local! {
        static FACES: std::cell::RefCell<std::collections::HashMap<(String, u32, bool), Option<FontId>>> = Default::default();
    }
    let key = (face.family.clone(), face.weight.round() as u32, face.italic);
    if let Some(found) = FACES.with(|faces| faces.borrow().get(&key).copied()) {
        return found;
    }
    let font = Font {
        family: face.family.clone().into(),
        weight: FontWeight(face.weight),
        style: if face.italic { FontStyle::Italic } else { FontStyle::Normal },
        ..gpui_kit::font(face.family.clone())
    };
    let id = window.text_system().resolve_font(&font);
    let text: String = face.probe.iter().map(|(c, _)| *c).collect();
    let run = TextRun { len: text.len(), font, color: gpui_kit::black(), background_color: None, underline: None, strikethrough: None };
    let line = window.text_system().shape_line(text.into(), px(16.), &[run], None);
    let shaped: Vec<(FontId, u32)> = line.runs.iter().flat_map(|r| r.glyphs.iter().map(move |g| (r.font_id, g.id.0))).collect();
    let same = shaped.len() == face.probe.len()
        && shaped.iter().zip(&face.probe).all(|((font_id, glyph), (_, expected))| *font_id == id && glyph == expected);
    if !same {
        log::warn!(
            "epub: {} {} {}: gpui's face differs ({shaped:?} vs {:?}); pages become pictures",
            face.family,
            face.weight,
            face.italic,
            face.probe
        );
    }
    let found = same.then_some(id);
    FACES.with(|faces| faces.borrow_mut().insert(key, found));
    found
}

pub fn swatch_color(color: HighlightColor) -> Hsla {
    css_color(color.fill())
}
