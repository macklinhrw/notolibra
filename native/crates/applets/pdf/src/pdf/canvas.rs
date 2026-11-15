//! The reading area: pages, their tiles and previews, the overlays (note
//! highlights, search matches, a followed source, the selection, an area
//! being drawn) and the pointer. Its own cached view, so scrolling and new
//! tiles redraw only this, never the toolbar or the workspace.
//!
//! Each frame's prepaint asks the pane for a [`Frame`]: it fits the layout
//! to the bounds, picks the visible pages, asks for their text and links,
//! replaces the render queue if the view changed, and lists what to draw.
//! Painting only draws that list: quads and atlas images, no rasterizing.

use super::layout::Rect;
use super::render::{self, Job, PreviewKey, TILE, TileKey};
use super::text::{self, Family, Measure, TextPos};
use super::{Drag, PdfPane, Request, priority};
use gpui_kit::gpui::{ImageBlend, ImageQuad};
use gpui_kit::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Overlay colours the Electron app hard-codes (in CSS's own notation, so
/// they read as their sources do).
mod colors {
    use gpui_kit::{Hsla, Rgba};

    /// `rgb(r g b / a)`.
    fn rgb(r: u8, g: u8, b: u8, a: f32) -> Hsla {
        Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a }.into()
    }

    /// `.pdf-source-highlight`: `#f5c5424d`.
    pub fn source() -> Hsla {
        rgb(245, 197, 66, 77. / 255.)
    }
    /// PDF.js's `.textLayer .highlight` (`rgb(180 0 170 / 0.25)`) and
    /// `.highlight.selected` (`rgb(0 100 0 / 0.25)`); in dark mode pdf.css's
    /// `#bb86fc66` and `#75d49e80`.
    pub fn search(selected: bool, dark: bool) -> Hsla {
        match (selected, dark) {
            (false, false) => rgb(180, 0, 170, 0.25),
            (true, false) => rgb(0, 100, 0, 0.25),
            (false, true) => rgb(187, 134, 252, 102. / 255.),
            (true, true) => rgb(117, 212, 158, 128. / 255.),
        }
    }
    /// A palette colour at `4d` alpha (`${color}4d`), as `.pdf-note-highlight`
    /// paints it: multiplied on a light page, screened on a dark one.
    pub fn tint(hex: &str) -> Hsla {
        let [r, g, b] = super::super::links::rgb(hex).unwrap_or([255, 208, 0]);
        rgb(r, g, b, 77. / 255.)
    }
    /// The selection: the accent, multiplied at a quarter on a light page
    /// (PDF Expert multiplies by an opaque `(0.80, 0.87, 0.97)`, the blue
    /// accent a quarter of the way from white), screened at 40% on a dark
    /// one, so the text under it keeps its colour.
    pub fn selection(accent: Hsla, dark: bool) -> Hsla {
        accent.opacity(if dark { 0.4 } else { 0.25 })
    }
    pub fn solid(hex: &str) -> Hsla {
        let [r, g, b] = super::super::links::rgb(hex).unwrap_or([255, 208, 0]);
        rgb(r, g, b, 1.)
    }
}

/// The reading area's view.
pub struct PdfCanvas {
    pane: WeakEntity<PdfPane>,
}

impl PdfCanvas {
    pub fn new(pane: WeakEntity<PdfPane>) -> Self {
        PdfCanvas { pane }
    }
}

impl Render for PdfCanvas {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        PdfElement { pane: self.pane.clone() }
    }
}

/// What a frame draws, in window coordinates.
enum Draw {
    Quad(Bounds<Pixels>, Hsla),
    /// A highlighter: the colour blended into the page beneath (multiply on
    /// a light page, screen on a dark one), so the text keeps its colour.
    Tint(Bounds<Pixels>, Hsla, ImageBlend),
    Image {
        clip: Bounds<Pixels>,
        bounds: Bounds<Pixels>,
        image: Arc<RenderImage>,
    },
    Outline(Bounds<Pixels>, Hsla, f32),
}

pub struct Frame {
    draws: Vec<Draw>,
    cursor: CursorStyle,
    /// The scrollbar thumbs (vertical, horizontal), to drag.
    thumbs: (Option<Bounds<Pixels>>, Option<Bounds<Pixels>>),
    retired: Vec<Arc<RenderImage>>,
}

/// Font measurement through gpui's text system (CoreText): the browser's
/// fallback fonts, shaped as a line.
struct GpuiMeasure<'a> {
    window: &'a mut Window,
    cache: &'a mut HashMap<(Family, String), Vec<f64>>,
}

impl Measure for GpuiMeasure<'_> {
    fn edges(&mut self, family: Family, text: &str) -> Vec<f64> {
        if let Some(edges) = self.cache.get(&(family, text.to_owned())) {
            return edges.clone();
        }
        const SIZE: f32 = 100.;
        let run = TextRun {
            len: text.len(),
            font: font(family.font_name()),
            color: black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = self.window.text_system().layout_line(text, px(SIZE), &[run], None);
        let mut edges = Vec::with_capacity(text.len() + 1);
        for (byte, c) in text.char_indices() {
            let x = f64::from(f32::from(line.x_for_index(byte))) / SIZE as f64;
            edges.push(x);
            if c.len_utf16() == 2 {
                edges.push(x);
            }
        }
        edges.push(f64::from(f32::from(line.width)) / SIZE as f64);
        self.cache.insert((family, text.to_owned()), edges.clone());
        edges
    }

    fn metrics(&mut self, family: Family) -> (f64, f64) {
        let system = self.window.text_system();
        let id = system.resolve_font(&font(family.font_name()));
        let ascent = f64::from(f32::from(system.ascent(id, px(1.))));
        let descent = f64::from(f32::from(system.descent(id, px(1.)))).abs();
        (ascent, descent)
    }
}

thread_local! {
    static MEASURED: std::cell::RefCell<HashMap<(Family, String), Vec<f64>>> = Default::default();
}

impl PdfPane {
    /// The page's spans, measured on first use.
    pub(super) fn page_geometry(&mut self, page: usize, window: &mut Window) -> Option<std::rc::Rc<text::PageGeometry>> {
        if let Some(geometry) = self.geometry.get(&page) {
            return Some(geometry.clone());
        }
        let text = self.texts.get(&page)?.clone();
        let geometry = MEASURED.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() > 20_000 {
                cache.clear();
            }
            text::geometry(&text, &mut GpuiMeasure { window, cache: &mut cache })
        });
        let geometry = std::rc::Rc::new(geometry);
        self.geometry.insert(page, geometry.clone());
        Some(geometry)
    }

    /// The page's total rotation and its unrotated size in page units.
    fn page_frame(&self, page: usize) -> Option<(i32, f64, f64)> {
        let b = self.doc.as_ref()?.boxes.get(page)?;
        Some(((b.rotate + self.rotation as i32).rem_euclid(360), b.view[2] - b.view[0], b.view[3] - b.view[1]))
    }

    /// A page-unit rectangle to window coordinates.
    pub(super) fn unit_rect_to_window(&self, page: usize, r: [f64; 4]) -> Option<Bounds<Pixels>> {
        let (rotation, w, h) = self.page_frame(page)?;
        let rect = (*self.layout.pages.get(page)?)?;
        let d = text::rect_to_display(r, w, h, rotation);
        let s = self.css_scale();
        Some(self.content_to_window(rect.x + d[0] * s, rect.y + d[1] * s, d[2] * s, d[3] * s))
    }

    pub(super) fn content_to_window(&self, x: f64, y: f64, w: f64, h: f64) -> Bounds<Pixels> {
        Bounds::new(
            point(self.origin.x + px((x - self.scroll.0) as f32), self.origin.y + px((y - self.scroll.1) as f32)),
            size(px(w as f32), px(h as f32)),
        )
    }

    /// A window point as a page and its page-local CSS point.
    fn page_at(&self, at: Point<Pixels>) -> Option<(usize, f64, f64)> {
        let (x, y) = self.window_to_content(at);
        self.layout.pages.iter().enumerate().find_map(|(i, r)| r.filter(|r| r.contains(x, y)).map(|r| (i, x - r.x, y - r.y)))
    }

    fn window_to_content(&self, at: Point<Pixels>) -> (f64, f64) {
        (f64::from(f32::from(at.x - self.origin.x)) + self.scroll.0, f64::from(f32::from(at.y - self.origin.y)) + self.scroll.1)
    }

    /// The nearest page to a window point (drags past a page's edge).
    fn nearest_page(&self, at: Point<Pixels>) -> Option<(usize, f64, f64)> {
        let (x, y) = self.window_to_content(at);
        self.layout
            .pages
            .iter()
            .enumerate()
            .filter_map(|(i, r)| r.map(|r| (i, r)))
            .min_by(|a, b| {
                let d = |r: &Rect| (r.x - x).max(0.).max(x - r.right()).hypot((r.y - y).max(0.).max(y - r.bottom()));
                d(&a.1).total_cmp(&d(&b.1))
            })
            .map(|(i, r)| (i, (x - r.x).clamp(0., r.w), (y - r.y).clamp(0., r.h)))
    }

    /// Page-local CSS point to page units.
    fn local_to_units(&self, page: usize, x: f64, y: f64) -> Option<(f64, f64)> {
        let (rotation, w, h) = self.page_frame(page)?;
        let s = self.css_scale();
        Some(text::from_display(x / s, y / s, w, h, rotation))
    }

    /// The text position under (or nearest) a window point.
    pub(super) fn text_at(&mut self, at: Point<Pixels>, exact: bool, window: &mut Window) -> Option<TextPos> {
        let (page, x, y) = if exact { self.page_at(at)? } else { self.nearest_page(at)? };
        let (ux, uy) = self.local_to_units(page, x, y)?;
        let geometry = self.page_geometry(page, window)?;
        let (item, offset) = if exact { text::hit(&geometry, ux, uy)? } else { text::nearest(&geometry, ux, uy)? };
        Some(TextPos { page, item, offset })
    }

    /// The link under a window point.
    fn link_at(&self, at: Point<Pixels>) -> Option<super::model::Link> {
        let (page, x, y) = self.page_at(at)?;
        let links = self.links.get(&page)?;
        let b = self.doc.as_ref()?.boxes.get(page)?;
        let (t, _, _) = super::engine::viewport(b.view, b.rotate + self.rotation as i32, self.css_scale());
        let inverse = super::engine::invert(&t);
        let (px_, py_) = super::engine::apply(&inverse, x, y);
        links.iter().find(|link| px_ >= link.rect[0] && px_ <= link.rect[2] && py_ >= link.rect[1] && py_ <= link.rect[3]).cloned()
    }

    /// The note-backed highlight drawn last (on top) under a window point.
    fn highlight_at(&mut self, at: Point<Pixels>, window: &mut Window) -> Option<super::links::Location> {
        let (page, x, y) = self.page_at(at)?;
        let locations = self.highlights.get(&(page + 1)).cloned()?;
        locations.into_iter().rev().find(|location| {
            let mut rects = self.location_rects(page, location, window);
            if let Some(rect) = location.rect
                && let Some(b) = self.area_rect(page, rect)
            {
                rects.push(b);
            }
            rects.iter().any(|r| {
                let r = self.window_rect_to_local(page, *r);
                x >= r.0 && x <= r.0 + r.2 && y >= r.1 && y <= r.1 + r.3
            })
        })
    }

    /// Where the selection bar or a highlight's editor points: the first
    /// line of the passage (or the area), in window coordinates.
    fn overlay_target(&mut self, window: &mut Window) -> Option<Bounds<Pixels>> {
        if self.bar {
            if let Some(area) = self.area.clone()
                && let Some(rect) = area.rect
            {
                return self.area_rect(area.page as usize - 1, rect);
            }
            let passage = self.passages.first()?.clone();
            let location = super::links::Location { page: passage.page, selection: Some(passage.selection), ..Default::default() };
            return self.location_rects(passage.page as usize - 1, &location, window).into_iter().next();
        }
        let location = self.editor.clone()?;
        let page = location.page as usize - 1;
        let mut rects = self.location_rects(page, &location, window);
        if let Some(rect) = location.rect
            && let Some(b) = self.area_rect(page, rect)
        {
            rects.push(b);
        }
        rects.into_iter().next()
    }

    fn window_rect_to_local(&self, page: usize, b: Bounds<Pixels>) -> (f64, f64, f64, f64) {
        let rect = self.layout.pages.get(page).copied().flatten().unwrap_or_default();
        let (x, y) = self.window_to_content(b.origin);
        (x - rect.x, y - rect.y, f64::from(f32::from(b.size.width)), f64::from(f32::from(b.size.height)))
    }

    /// The window rectangles of a passage or area on a page.
    fn location_rects(&mut self, page: usize, location: &super::links::Location, window: &mut Window) -> Vec<Bounds<Pixels>> {
        let mut out = Vec::new();
        if let Some(selection) = location.selection
            && let Some(text) = self.texts.get(&page).cloned()
            && text::tuple_valid(&text.items, selection)
            && let Some(geometry) = self.page_geometry(page, window)
        {
            for r in text::paint_rects(&geometry, text::tuple_ranges(&text.items, selection)) {
                if let Some(bounds) = self.unit_rect_to_window(page, r) {
                    out.push(bounds);
                }
            }
        }
        out
    }

    /// How highlights blend into the page: multiplied on a light page,
    /// screened on a dark one (`mix-blend-mode` in the Electron app's
    /// pdf.css).
    fn highlight_blend(&self) -> ImageBlend {
        if self.prefs.dark { ImageBlend::Screen } else { ImageBlend::Multiply }
    }

    /// An area's window rectangle (PDF user space through the viewport).
    pub(super) fn area_rect(&self, page: usize, rect: [f64; 4]) -> Option<Bounds<Pixels>> {
        let b = self.doc.as_ref()?.boxes.get(page)?;
        let r = (*self.layout.pages.get(page)?)?;
        let (t, _, _) = super::engine::viewport(b.view, b.rotate + self.rotation as i32, self.css_scale());
        let (x1, y1) = super::engine::apply(&t, rect[0], rect[1]);
        let (x2, y2) = super::engine::apply(&t, rect[2], rect[3]);
        Some(self.content_to_window(r.x + x1.min(x2), r.y + y1.min(y2), (x2 - x1).abs(), (y2 - y1).abs()))
    }

    /// Prepaint: fits the view to `bounds`, asks for what's missing and
    /// lists what to draw.
    pub(super) fn frame(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> Frame {
        let started = Instant::now();
        self.last_frame = Some(started);
        // What the pane's own view shows (page balloon, history balloon),
        // to tell it after this frame if a jump here changed it.
        let shown = (self.page, self.nav_back.len(), self.nav_forward.len(), self.nav_shown);
        self.cache.clock += 1;
        self.origin = bounds.origin;
        self.dpr = window.scale_factor() as f64;
        let viewport = (f64::from(f32::from(bounds.size.width)), f64::from(f32::from(bounds.size.height)));
        let mut draws = Vec::new();
        let colors = *::ui::colors(cx);
        let mut frame = Frame { draws: Vec::new(), cursor: CursorStyle::Arrow, thumbs: (None, None), retired: self.cache.retire() };
        if !self.is_ready_for_layout() || viewport.0 < 1. || viewport.1 < 1. {
            return frame;
        }
        if viewport != self.viewport {
            self.viewport = viewport;
            self.layout_key = None;
        }
        let relaid = self.relayout();
        self.sample_scroll(started);
        if let Some(page) = self.pending_page.take() {
            self.go(page, cx);
        }
        if let Some(fragment) = self.pending_locate.take() {
            self.locate(&fragment, cx);
        }
        if relaid {
            self.plan_key = None;
        }
        let dark = self.prefs.dark;
        let rotation = self.rotation;
        let page_count = self.page_count();
        // Text and links of the visible pages, then their neighbours: from
        // the text index when it has them (a page decodes in well under a
        // millisecond), else from the model.
        let visible = super::layout::visible(&self.layout, self.viewport_rect());
        if let (Some(first), Some(last)) = (visible.first(), visible.last()) {
            let near: Vec<usize> = (first.index.saturating_sub(2)..(last.index + 3).min(page_count)).collect();
            let index = self.doc.as_ref().and_then(|doc| doc.index.clone());
            // While the index is coming, it brings these pages first (a
            // page every few milliseconds); asking the model as well would
            // only grow its heap.
            let index_pending = index.as_ref().is_some_and(|index| index.pending());
            for &page in &near {
                self.text_clock.insert(page, self.cache.clock);
                if self.texts.contains_key(&page) {
                    continue;
                }
                if let Some(text) = index.as_ref().and_then(|index| index.page(page)) {
                    self.texts.insert(page, Arc::new(text));
                    self.geometry.remove(&page);
                    continue;
                }
                if index_pending {
                    // Look again shortly.
                    if !self.text_wake {
                        self.text_wake = true;
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(Duration::from_millis(25)).await;
                            let _ = this.update(cx, |this, cx| {
                                this.text_wake = false;
                                this.canvas.update(cx, |_, cx| cx.notify());
                            });
                        })
                        .detach();
                    }
                    continue;
                }
                let urgent = visible.iter().any(|v| v.index == page);
                self.request(Request::Text(page), if urgent { priority::VISIBLE } else { priority::NEAR });
            }
            if let Some(index) = &index {
                // The visible pages, then their neighbours.
                let mut missing: Vec<usize> = near.iter().copied().filter(|page| !self.texts.contains_key(page)).collect();
                missing.sort_by_key(|page| !visible.iter().any(|v| v.index == *page));
                index.prioritize_pages(&missing);
            }
        }
        for v in &visible {
            self.request(Request::Links(v.index), priority::VISIBLE);
        }
        self.trim_texts();
        self.reveal_pending(window, cx);
        let viewport_rect = self.viewport_rect();
        let visible = super::layout::visible(&self.layout, viewport_rect);
        self.plan(&visible);
        // Pages.
        let paper = if dark { dark_paper() } else { white() };
        let css = self.css_scale();
        let render_key = render::scale_key(self.render_scale * super::layout::CSS_PER_POINT * self.dpr);
        let preview_width = (render::PREVIEW_WIDTH * self.dpr).round() as u32;
        for v in &visible {
            let page = v.index as u32;
            let r = v.rect;
            let page_bounds = self.content_to_window(r.x, r.y, r.w, r.h);
            draws.push(Draw::Quad(page_bounds, paper));
            let visible_local =
                viewport_rect.intersection(&r).map(|i| Rect { x: i.x - r.x, y: i.y - r.y, w: i.w, h: i.h }).unwrap_or_default();
            let clip = page_bounds;
            let drawn_before = draws.len();
            // The current zoom's tiles over earlier zooms', nearest first,
            // down to the first that covers the page's visible part (and
            // the preview under them when none does). Drawing every zoom
            // cached stacked hundreds of tiles and, as drawn tiles count as
            // used, kept the cache from ever dropping them.
            let mut scales = self.cache.scales(page, rotation, dark);
            scales.sort_by_key(|s| (*s as i64 - render_key as i64).abs());
            let mut layers = Vec::new();
            let mut covered = false;
            for scale in scales {
                // Current tiles map one device pixel to one; earlier zooms'
                // stretch by the ratio of the scales.
                let factor = if scale == render_key { self.scale / self.render_scale / self.dpr } else { css / (scale as f64 / 1000.) };
                let t = TILE as f64 * factor;
                // The page's last column and row, however the view rounds.
                let (cols, rows) = ((r.w / t - 1e-6).ceil() as i64, (r.h / t - 1e-6).ceil() as i64);
                let (c0, c1) = ((visible_local.x / t).floor().max(0.) as i64, ((visible_local.right() / t).ceil() as i64).min(cols));
                let (r0, r1) = ((visible_local.y / t).floor().max(0.) as i64, ((visible_local.bottom() / t).ceil() as i64).min(rows));
                let grid = (c0, c1, r0, r1);
                let complete = (r0..r1).all(|row| {
                    (c0..c1).all(|col| self.cache.has_tile(&TileKey { page, scale, rotation, dark, col: col as u16, row: row as u16 }))
                });
                layers.push((scale, factor, grid));
                if complete {
                    covered = true;
                    break;
                }
            }
            if !covered && let Some((image, _)) = self.cache.preview(&PreviewKey { page, rotation, dark, width: preview_width }) {
                draws.push(Draw::Image { clip, bounds: page_bounds, image });
            }
            for (scale, factor, (c0, c1, r0, r1)) in layers.into_iter().rev() {
                let t = TILE as f64 * factor;
                for row in r0..r1 {
                    for col in c0..c1 {
                        let key = TileKey { page, scale, rotation, dark, col: col as u16, row: row as u16 };
                        if let Some((image, (w, h))) = self.cache.tile(&key) {
                            let bounds =
                                self.content_to_window(r.x + col as f64 * t, r.y + row as f64 * t, w as f64 * factor, h as f64 * factor);
                            draws.push(Draw::Image { clip, bounds, image });
                        }
                    }
                }
            }
            if draws.len() == drawn_before && self.timing_enabled {
                self.blank_frames += 1;
            }
            if self.timing.first_page.is_none() && self.page_complete(v.index, render_key, &visible_local) {
                self.timing.first_page = Some(self.opened_at.elapsed());
                log::info!(
                    "pdf: first page of {} drawn {:.1} ms after opening began",
                    self.path,
                    self.opened_at.elapsed().as_secs_f64() * 1000.
                );
                let pane = cx.entity().downgrade();
                cx.defer(move |cx| {
                    let _ = pane.update(cx, |pane, cx| pane.start_model(cx));
                });
            }
        }
        if self.timing_enabled
            && !visible.iter().all(|v| {
                let local = viewport_rect
                    .intersection(&v.rect)
                    .map(|i| Rect { x: i.x - v.rect.x, y: i.y - v.rect.y, w: i.w, h: i.h })
                    .unwrap_or_default();
                self.page_complete(v.index, render_key, &local)
            })
        {
            self.stand_in_frames += 1;
        }
        // Zoom latency: when every visible page shows sharp tiles again.
        if let Some(started) = self.timing.zoom_started
            && visible.iter().all(|v| {
                let local = viewport_rect
                    .intersection(&v.rect)
                    .map(|i| Rect { x: i.x - v.rect.x, y: i.y - v.rect.y, w: i.w, h: i.h })
                    .unwrap_or_default();
                self.page_complete(v.index, render_key, &local)
            })
        {
            self.timing.zoom_latencies.push(started.elapsed().as_secs_f64() * 1000.);
            self.timing.zoom_started = None;
        }
        // Overlays: note highlights, search matches, the followed source,
        // the selection, the area.
        let visible_pages: Vec<usize> = visible.iter().map(|v| v.index).collect();
        let blend = self.highlight_blend();
        for &page in &visible_pages {
            // The page's highlights and the followed source, flattened so
            // words several notes highlight paint once (`text::layered`);
            // the source, last, shows over them.
            let mut spans: Vec<(usize, u32, u32, Hsla)> = Vec::new();
            let mut spans_of = |this: &Self, location: &super::links::Location, color: Hsla| {
                if let Some(selection) = location.selection
                    && let Some(text) = this.texts.get(&page)
                    && text::tuple_valid(&text.items, selection)
                {
                    spans.extend(text::tuple_ranges(&text.items, selection).into_iter().map(|(item, from, to)| (item, from, to, color)));
                }
            };
            if let Some(locations) = self.highlights.get(&(page + 1)).cloned() {
                for location in locations {
                    let color = location.color.clone().unwrap_or_else(|| super::links::DEFAULT_COLOR.into());
                    spans_of(self, &location, colors::tint(&color));
                    if let Some(rect) = location.rect
                        && let Some(b) = self.area_rect(page, rect)
                    {
                        draws.push(Draw::Outline(b, colors::solid(&color), 2.));
                    }
                }
            }
            if let Some(source) = self.source.clone()
                && source.page as usize == page + 1
            {
                spans_of(self, &source, source.color.as_deref().map(colors::tint).unwrap_or_else(colors::source));
            }
            if !spans.is_empty()
                && let Some(geometry) = self.page_geometry(page, window)
            {
                for (color, ranges) in text::layered(&spans) {
                    for r in text::paint_rects(&geometry, ranges) {
                        if let Some(b) = self.unit_rect_to_window(page, r) {
                            draws.push(Draw::Tint(b, color, blend));
                        }
                    }
                }
            }
            if let Some(matches) = self.search.matches.get(&page).cloned()
                && let Some(geometry) = self.page_geometry(page, window)
            {
                for (index, ranges) in matches.iter().enumerate() {
                    let selected = self.search.current == Some((page, index));
                    for r in text::paint_rects(&geometry, ranges.iter().copied()) {
                        if let Some(bounds) = self.unit_rect_to_window(page, r) {
                            draws.push(Draw::Quad(bounds, colors::search(selected, dark)));
                        }
                    }
                }
            }
        }
        if let Some(source) = self.source.clone() {
            let page = source.page as usize - 1;
            if visible_pages.contains(&page) {
                if let Some(rect) = source.rect
                    && let Some(b) = self.area_rect(page, rect)
                {
                    draws.push(Draw::Outline(b, colors::solid(source.color.as_deref().unwrap_or(super::links::DEFAULT_COLOR)), 2.));
                }
            }
        }
        if let Some((start, end)) = self.ordered() {
            // The system's accent (Chromium's `AccentColor`), blended as
            // the highlights are.
            let selection = colors::selection(system_accent().unwrap_or(colors.accent), dark);
            for page in start.page..=end.page {
                if !visible_pages.contains(&page) {
                    continue;
                }
                let Some(text) = self.texts.get(&page).cloned() else { continue };
                let Some(geometry) = self.page_geometry(page, window) else { continue };
                let at = |p: &TextPos| (p.page, p.item, p.offset);
                let ranges = text.items.iter().enumerate().filter_map(|(item, data)| {
                    let lo = if (page, item) == (start.page, start.item) {
                        start.offset
                    } else if (page, item, 0) > at(&start) {
                        0
                    } else {
                        return None;
                    };
                    let hi = if (page, item) == (end.page, end.item) {
                        end.offset
                    } else if (page, item, data.units) < at(&end) {
                        data.units
                    } else {
                        return None;
                    };
                    (hi > lo).then_some((item, lo, hi))
                });
                for r in text::paint_rects(&geometry, ranges) {
                    if let Some(bounds) = self.unit_rect_to_window(page, r) {
                        draws.push(Draw::Tint(bounds, selection, blend));
                    }
                }
            }
        }
        if let Some(area) = self.area.clone()
            && let Some(rect) = area.rect
            && let Some(b) = self.area_rect(area.page as usize - 1, rect)
            && self.source.as_ref().is_none_or(|s| s.rect != area.rect)
        {
            draws.push(Draw::Outline(b, colors::solid(super::links::DEFAULT_COLOR), 2.));
        }
        if let Some(Drag::Area { page, start, end }) = &self.drag
            && let Some(Some(r)) = self.layout.pages.get(*page)
        {
            let b = self.content_to_window(
                r.x + start.0.min(end.0),
                r.y + start.1.min(end.1),
                (end.0 - start.0).abs(),
                (end.1 - start.1).abs(),
            );
            draws.push(Draw::Outline(b, colors.accent, 2.));
        }
        // Scrollbars (the overlay scrollbar's thumb, in `--scrollbar`).
        let (max_x, max_y) = self.max_scroll();
        let thumb = colors.scrollbar;
        if max_y > 0. {
            let h = (viewport.1 * viewport.1 / self.layout.height).max(24.);
            let y = (viewport.1 - h) * self.scroll.1 / max_y;
            // In the 11 px gutter, as Chromium's thin scrollbar.
            let b = Bounds::new(
                point(bounds.origin.x + bounds.size.width - px(9.), bounds.origin.y + px(y as f32)),
                size(px(7.), px(h as f32)),
            );
            draws.push(Draw::Quad(b, thumb));
            frame.thumbs.0 = Some(Bounds::new(point(b.origin.x - px(3.), b.origin.y), size(px(13.), b.size.height)));
        }
        if max_x > 0. {
            let w = (viewport.0 * viewport.0 / self.layout.width).max(24.);
            let x = (viewport.0 - w) * self.scroll.0 / max_x;
            let b = Bounds::new(
                point(bounds.origin.x + px(x as f32), bounds.origin.y + bounds.size.height - px(10.)),
                size(px(w as f32), px(7.)),
            );
            draws.push(Draw::Quad(b, thumb));
            frame.thumbs.1 = Some(Bounds::new(point(b.origin.x, b.origin.y - px(3.)), size(b.size.width, px(13.))));
        }
        frame.cursor = if self.rect_mode {
            CursorStyle::Crosshair
        } else if self.hovered_link {
            CursorStyle::PointingHand
        } else {
            CursorStyle::IBeam
        };
        frame.draws = draws;
        frame.retired.extend(self.cache.retire());
        // The selection bar and the editor follow what they point at.
        // A notify made while the reading area draws is dropped, so the
        // pane is told once this frame is done.
        let anchor = if self.bar || self.editor.is_some() { self.overlay_target(window) } else { None };
        let moved = anchor != self.overlay_anchor;
        self.overlay_anchor = anchor;
        // A location shown, or a reveal scrolled, during this frame changed
        // the page or the history.
        if moved || shown != (self.page, self.nav_back.len(), self.nav_forward.len(), self.nav_shown) {
            let pane = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = pane.update(cx, |_, cx| cx.notify());
            });
        }
        if crate::host::perf::ENABLED.load(std::sync::atomic::Ordering::Relaxed) || self.timing_enabled {
            self.timing.frames.push((started, started.elapsed().as_secs_f64() * 1000.));
        }
        {
            let at = |y: f64| {
                let pages: Vec<(usize, Rect)> = self.layout.pages.iter().enumerate().filter_map(|(i, r)| r.map(|r| (i, r))).collect();
                pages
                    .iter()
                    .find(|(_, r)| y >= r.y && y < r.bottom())
                    .or_else(|| pages.iter().rev().find(|(_, r)| r.y <= y))
                    .map_or(0., |(i, r)| *i as f64 + (y - r.y) / r.h)
            };
            let (top, middle) = (at(self.scroll.1), at(self.scroll.1 + self.viewport.1 / 2.));
            if self.timing_enabled {
                self.timing.view_trace.push((self.scale, top, middle));
            }
            // The zoom trace: what this frame drew, and where.
            let images: Vec<[f32; 4]> = frame
                .draws
                .iter()
                .filter_map(|d| match d {
                    Draw::Image { bounds, .. } => Some([
                        f32::from(bounds.origin.x),
                        f32::from(bounds.origin.y),
                        f32::from(bounds.size.width),
                        f32::from(bounds.size.height),
                    ]),
                    _ => None,
                })
                .collect();
            let first = visible.first().map(|v| (v.index, [v.rect.x, v.rect.y, v.rect.w, v.rect.h]));
            self.trace.push(serde_json::json!({
                "kind": "frame", "scale": self.scale, "render_scale": self.render_scale, "zoom": self.zoom,
                "scroll": [self.scroll.0, self.scroll.1], "origin": [f32::from(self.origin.x), f32::from(self.origin.y)],
                "viewport": [self.viewport.0, self.viewport.1], "top": top, "middle": middle, "first_page": first,
                "render_key": render_key, "images": images.len(), "image_bounds": images.iter().take(24).collect::<Vec<_>>(),
            }));
        }
        frame
    }

    /// Keeps the text of at most 48 pages (the ones near the view last
    /// drawn, the selection's and the followed source's); the index or the
    /// model gives the rest back when they show again.
    fn trim_texts(&mut self) {
        const KEEP: usize = 48;
        if self.texts.len() <= KEEP {
            return;
        }
        let mut pinned: std::collections::HashSet<usize> = std::collections::HashSet::new();
        if let Some((start, end)) = self.ordered() {
            pinned.extend(start.page..=end.page);
        }
        if let Some(source) = &self.source {
            pinned.insert(source.page as usize - 1);
        }
        let mut order: Vec<(u64, usize)> =
            self.texts.keys().filter(|p| !pinned.contains(p)).map(|p| (self.text_clock.get(p).copied().unwrap_or(0), *p)).collect();
        order.sort_unstable();
        let excess = self.texts.len() - KEEP;
        for (_, page) in order.into_iter().take(excess) {
            self.texts.remove(&page);
            self.geometry.remove(&page);
            self.text_clock.remove(&page);
            self.requested.remove(&Request::Text(page));
        }
    }

    fn is_ready_for_layout(&self) -> bool {
        matches!(self.status, super::Status::Ready) && self.doc.is_some()
    }

    /// Whether a page's visible part shows sharp tiles at `scale`.
    fn page_complete(&self, page: usize, scale: u32, local: &Rect) -> bool {
        let t = TILE as f64 / self.dpr;
        let (c0, c1) = ((local.x / t).floor() as i64, (local.right() / t).ceil() as i64);
        let (r0, r1) = ((local.y / t).floor() as i64, (local.bottom() / t).ceil() as i64);
        (r0.max(0)..r1.max(0)).all(|row| {
            (c0.max(0)..c1.max(0)).all(|col| {
                self.cache.has_tile(&TileKey {
                    page: page as u32,
                    scale,
                    rotation: self.rotation,
                    dark: self.prefs.dark,
                    col: col as u16,
                    row: row as u16,
                })
            })
        })
    }

    /// Scrolls a followed source or the selected search match into view
    /// once its text is known (`applyLocation`'s reveal; the find
    /// controller's `scrollMatchIntoView`).
    fn reveal_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reveal
            && let Some(source) = self.source.clone()
        {
            let page = source.page as usize - 1;
            let mut rects = self.location_rects(page, &source, window);
            if let Some(rect) = source.rect
                && let Some(b) = self.area_rect(page, rect)
            {
                rects.push(b);
            }
            let ready = source.selection.is_none() || self.texts.contains_key(&page);
            if ready {
                self.reveal = false;
                if let Some(first) = rects.first() {
                    let top = f64::from(f32::from(first.origin.y - self.origin.y));
                    let bottom = top + f64::from(f32::from(first.size.height));
                    if top < 0. || bottom > self.viewport.1 {
                        self.scroll.1 += top - 40.;
                        self.clamp_scroll();
                        self.update_current_page(cx);
                    }
                }
            }
        }
        if self.search.reveal
            && let Some((page, index)) = self.search.current
        {
            if self.search.matches.get(&page).is_none() {
                return;
            }
            let Some(geometry) = self.page_geometry(page, window) else { return };
            let ranges = self.search.matches[&page].get(index).cloned().unwrap_or_default();
            self.search.reveal = false;
            if let Some(&(item, from, to)) = ranges.first()
                && let Some(Some(b)) = geometry.boxes.get(item)
                && let Some(bounds) = self.unit_rect_to_window(page, b.range_rect(from, to))
            {
                // `scrollMatchIntoView`: `scrollIntoView(element, { top: -50,
                // left: -400 }, true)`, whether or not it's already visible.
                let top = f64::from(f32::from(bounds.origin.y - self.origin.y));
                let left = f64::from(f32::from(bounds.origin.x - self.origin.x));
                self.scroll.1 += top - 50.;
                self.scroll.0 += left - 400.;
                self.clamp_scroll();
                self.update_current_page(cx);
            }
        }
    }

    /// Replaces the render queue when the view changed: sharp tiles in the
    /// viewport, previews of visible pages, tiles a third of a viewport
    /// beyond it, previews of nearby pages, then the sidebar's thumbnails.
    /// Tracks how fast the view scrolls, for the previews `plan` fetches
    /// ahead of a fling.
    fn sample_scroll(&mut self, now: Instant) {
        let y = self.scroll.1;
        if let Some((at, last)) = self.scroll_sample {
            let dt = now.duration_since(at).as_secs_f64();
            if dt > 0.1 || (y - last).abs() > self.viewport.1 * 2. {
                // A pause, or a jump (a link, a search match): no fling.
                self.scroll_speed = 0.;
            } else if dt > 0. {
                self.scroll_speed = self.scroll_speed * 0.6 + (y - last) / dt * 0.4;
            }
        }
        self.scroll_sample = Some((now, y));
    }

    fn plan(&mut self, visible: &[super::layout::Visible]) {
        let Some(doc) = &self.doc else { return };
        let scale = self.render_scale * super::layout::CSS_PER_POINT * self.dpr;
        let preview_width = (render::PREVIEW_WIDTH * self.dpr).round() as u32;
        let cache = &self.cache;
        let rotation_now = self.rotation;
        let dark_now = self.prefs.dark;
        self.thumbnail_wanted.retain(|&page| {
            !cache.has_preview(&PreviewKey { page: page as u32, rotation: rotation_now, dark: dark_now, width: preview_width })
        });
        let thumbnails: Vec<usize> = self.thumbnail_wanted.iter().copied().collect();
        let key = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            ((self.scroll.0 / 64.).round() as i64, (self.scroll.1 / 64.).round() as i64).hash(&mut hasher);
            (
                self.viewport.0.to_bits(),
                self.viewport.1.to_bits(),
                scale.to_bits(),
                self.rotation,
                self.prefs.dark,
                self.layout.height.to_bits(),
            )
                .hash(&mut hasher);
            thumbnails.hash(&mut hasher);
            hasher.finish()
        };
        if self.plan_key == Some(key) {
            return;
        }
        self.plan_key = Some(key);
        let (tiles_in_flight, previews_in_flight) = doc.render.in_flight();
        let (rotation, dark) = (self.rotation, self.prefs.dark);
        let mut urgent = Vec::new();
        let mut later = Vec::new();
        let viewport = self.viewport_rect();
        let margin =
            Rect { x: viewport.x - viewport.w / 3., y: viewport.y - viewport.h / 3., w: viewport.w * 5. / 3., h: viewport.h * 5. / 3. };
        let center = (viewport.x + viewport.w / 2., viewport.y + viewport.h / 2.);
        let mut previews = Vec::new();
        let mut near_pages: Vec<usize> = Vec::new();
        for (index, rect) in self.layout.pages.iter().enumerate() {
            let Some(rect) = rect else { continue };
            if rect.intersects(&margin) {
                near_pages.push(index);
            }
        }
        // What the plan wants kept: marked used, so the cache's LRU drops
        // pages left behind before the ones fetched ahead.
        let mut keep_tiles: Vec<TileKey> = Vec::new();
        let mut keep_previews: Vec<PreviewKey> = Vec::new();
        let tiles_for = |area: &Rect, rect: &Rect, index: usize, out: &mut Vec<Job>, keep: &mut Vec<TileKey>, cache: &render::Cache| {
            let Some(local) = area.intersection(rect).map(|i| Rect { x: i.x - rect.x, y: i.y - rect.y, w: i.w, h: i.h }) else { return };
            let page_box = &doc.boxes[index];
            let (pw, ph) = render::page_pixels(page_box, rotation, scale);
            let t = TILE as f64;
            let device = |v: f64| v * self.dpr;
            let c0 = (device(local.x) / t).floor().max(0.) as u32;
            let c1 = ((device(local.right()) / t).ceil() as u32).min(pw.div_ceil(TILE)).max(1) - 1;
            let r0 = (device(local.y) / t).floor().max(0.) as u32;
            let r1 = ((device(local.bottom()) / t).ceil() as u32).min(ph.div_ceil(TILE)).max(1) - 1;
            // The missing tiles' bounding band, drawn in one pass.
            let mut missing: Option<(u32, u32, u32, u32)> = None;
            for row in r0..=r1 {
                for col in c0..=c1 {
                    let key =
                        TileKey { page: index as u32, scale: render::scale_key(scale), rotation, dark, col: col as u16, row: row as u16 };
                    if cache.has_tile(&key) {
                        keep.push(key);
                        continue;
                    }
                    if tiles_in_flight.contains(&key) {
                        continue;
                    }
                    missing = Some(match missing {
                        None => (col, col, row, row),
                        Some((a, b, c, d)) => (a.min(col), b.max(col), c.min(row), d.max(row)),
                    });
                }
            }
            if let Some((a, b, c, d)) = missing {
                // Bands of at most 4 × 4 tiles, so a job is never long.
                let mut row = c;
                while row <= d {
                    let mut col = a;
                    while col <= b {
                        out.push(Job::Tiles {
                            page: index as u32,
                            b: *page_box,
                            scale,
                            rotation,
                            dark,
                            cols: (col as u16, (col + 3).min(b) as u16),
                            rows: (row as u16, (row + 3).min(d) as u16),
                        });
                        col += 4;
                    }
                    row += 4;
                }
            }
        };
        let mut sorted: Vec<&super::layout::Visible> = visible.iter().collect();
        sorted.sort_by(|a, b| {
            let d = |r: &Rect| ((r.y + r.h / 2.) - center.1).abs() + ((r.x + r.w / 2.) - center.0).abs();
            d(&a.rect).total_cmp(&d(&b.rect))
        });
        for v in &sorted {
            tiles_for(&viewport, &v.rect, v.index, &mut urgent, &mut keep_tiles, &self.cache);
        }
        for v in &sorted {
            let key = PreviewKey { page: v.index as u32, rotation, dark, width: preview_width };
            if !self.cache.has_preview(&key) && !previews_in_flight.contains(&key) {
                previews.push(Job::Preview(key, doc.boxes[v.index]));
            }
        }
        for &index in &near_pages {
            if let Some(Some(rect)) = self.layout.pages.get(index) {
                tiles_for(&margin, rect, index, &mut later, &mut keep_tiles, &self.cache);
            }
        }
        // Previews of the pages a fling reaches next: four either way, and
        // while scrolling fast, the pages of the next ~0.6 s of travel
        // (at most 16) nearest first, ahead of every sharp tile; the tiles
        // of a page that is gone a moment later can wait.
        let first = sorted.iter().map(|v| v.index).min().unwrap_or(0);
        let last = sorted.iter().map(|v| v.index).max().unwrap_or(0);
        let page_height = sorted.first().map_or(1000., |v| v.rect.h.max(100.));
        let fast = self.scroll_speed.abs() > viewport.h;
        let ahead = if fast { ((self.scroll_speed.abs() * 0.6 / page_height).ceil() as usize).clamp(4, 16) } else { 4 };
        let order: Vec<usize> = if self.scroll_speed < 0. && fast {
            (first.saturating_sub(ahead)..first).rev().chain(last + 1..(last + 5).min(doc.boxes.len())).collect()
        } else {
            (last + 1..(last + 1 + ahead).min(doc.boxes.len())).chain((first.saturating_sub(4)..first).rev()).collect()
        };
        let mut nearby = Vec::new();
        for index in order {
            let key = PreviewKey { page: index as u32, rotation, dark, width: preview_width };
            if self.cache.has_preview(&key) {
                keep_previews.push(key);
            } else if !previews_in_flight.contains(&key) && !previews.iter().any(|j| matches!(j, Job::Preview(k, _) if *k == key)) {
                nearby.push(Job::Preview(key, doc.boxes[index]));
            }
        }
        let mut sidebar = Vec::new();
        {
            for index in thumbnails {
                let key = PreviewKey { page: index as u32, rotation, dark, width: preview_width };
                if index < doc.boxes.len() && !self.cache.has_preview(&key) && !previews_in_flight.contains(&key) {
                    sidebar.push(Job::Preview(key, doc.boxes[index]));
                }
            }
        }
        // A visible page with nothing drawn gets its preview first.
        let bare: Vec<Job> = previews
            .iter()
            .filter(|job| matches!(job, Job::Preview(k, _) if self.cache.scales(k.page, rotation, dark).is_empty()))
            .cloned()
            .collect();
        let mut jobs = bare;
        if fast {
            jobs.extend(previews);
            jobs.extend(nearby);
            jobs.extend(urgent);
            jobs.extend(later);
        } else {
            jobs.extend(urgent);
            jobs.extend(previews);
            jobs.extend(later);
            jobs.extend(nearby);
        }
        jobs.extend(sidebar);
        doc.render.replace(jobs);
        self.cache.keep(&keep_tiles, &keep_previews);
    }

    // Input.

    pub(super) fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        thumbs: (Option<Bounds<Pixels>>, Option<Bounds<Pixels>>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus(window, cx);
        self.menu = None;
        self.bar = false;
        self.close_editor(cx);
        if let Some(b) = thumbs.0
            && b.contains(&event.position)
        {
            self.drag = Some(Drag::Thumb { vertical: true, pointer: f32::from(event.position.y), scroll: self.scroll.1 });
            return;
        }
        if let Some(b) = thumbs.1
            && b.contains(&event.position)
        {
            self.drag = Some(Drag::Thumb { vertical: false, pointer: f32::from(event.position.x), scroll: self.scroll.0 });
            return;
        }
        if self.rect_mode {
            if let Some((page, x, y)) = self.page_at(event.position) {
                self.drag = Some(Drag::Area { page, start: (x, y), end: (x, y) });
            }
            return;
        }
        if self.area.is_some() {
            self.clear_area(cx);
        }
        let clicks = event.click_count;
        let anchor = self.text_at(event.position, false, window);
        match (anchor, clicks) {
            (Some(at), 2) => {
                // A word (`dblclick` in a span).
                if let Some(text) = self.texts.get(&at.page).cloned() {
                    let item = &text.items[at.item];
                    let units: Vec<u16> = item.text.encode_utf16().collect();
                    let word =
                        |u: u16| char::from_u32(u as u32).is_some_and(|c| c.is_alphanumeric() || c == '\'' || c == '’') || u >= 0xd800;
                    let mut a = at.offset as usize;
                    let mut b = at.offset as usize;
                    while a > 0 && word(units[a - 1]) {
                        a -= 1;
                    }
                    while b < units.len() && word(units[b]) {
                        b += 1;
                    }
                    self.set_selection(Some((TextPos { offset: a as u32, ..at }, TextPos { offset: b as u32, ..at })), cx);
                }
                self.drag = Some(Drag::Text { anchor: at, moved: true, start: event.position, clicks });
            }
            (Some(at), n) if n >= 3 => {
                // The span's line: back to the previous line break, on to the next.
                if let Some(text) = self.texts.get(&at.page).cloned() {
                    let mut first = at.item;
                    while first > 0 && !text.items[first - 1].has_eol {
                        first -= 1;
                    }
                    let mut last = at.item;
                    while last + 1 < text.items.len() && !text.items[last].has_eol {
                        last += 1;
                    }
                    self.set_selection(
                        Some((
                            TextPos { page: at.page, item: first, offset: 0 },
                            TextPos { page: at.page, item: last, offset: text.items[last].units },
                        )),
                        cx,
                    );
                }
                self.drag = Some(Drag::Text { anchor: at, moved: true, start: event.position, clicks });
            }
            (Some(at), _) => {
                if event.modifiers.shift
                    && let Some((anchor, _)) = self.selection
                {
                    self.set_selection(Some((anchor, at)), cx);
                    self.drag = Some(Drag::Text { anchor, moved: true, start: event.position, clicks });
                } else {
                    self.set_selection(None, cx);
                    self.drag = Some(Drag::Text { anchor: at, moved: false, start: event.position, clicks });
                }
            }
            (None, _) => {
                self.set_selection(None, cx);
                self.drag = Some(Drag::Press { start: event.position });
            }
        }
    }

    pub(super) fn mouse_drag(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        match self.drag.clone() {
            Some(Drag::Thumb { vertical, pointer, scroll }) => {
                let (max_x, max_y) = self.max_scroll();
                if vertical {
                    let h = (self.viewport.1 * self.viewport.1 / self.layout.height).max(24.);
                    let track = (self.viewport.1 - h).max(1.);
                    self.scroll.1 = scroll + (f32::from(position.y) - pointer) as f64 * max_y / track;
                } else {
                    let w = (self.viewport.0 * self.viewport.0 / self.layout.width).max(24.);
                    let track = (self.viewport.0 - w).max(1.);
                    self.scroll.0 = scroll + (f32::from(position.x) - pointer) as f64 * max_x / track;
                }
                self.clamp_scroll();
                self.update_current_page(cx);
                self.canvas.update(cx, |_, cx| cx.notify());
            }
            Some(Drag::Area { page, start, .. }) => {
                if let Some(Some(r)) = self.layout.pages.get(page) {
                    let (x, y) = self.window_to_content(position);
                    let end = ((x - r.x).clamp(0., r.w), (y - r.y).clamp(0., r.h));
                    self.drag = Some(Drag::Area { page, start, end });
                    self.canvas.update(cx, |_, cx| cx.notify());
                }
            }
            Some(Drag::Text { anchor, moved, start, clicks }) => {
                let distance = f32::from(position.x - start.x).hypot(f32::from(position.y - start.y));
                if !moved && distance <= 3. {
                    return;
                }
                if let Some(focus) = self.text_at(position, false, window) {
                    self.set_selection(Some((anchor, focus)), cx);
                }
                self.drag = Some(Drag::Text { anchor, moved: true, start, clicks });
                // Dragging past the top or bottom scrolls.
                let y = f64::from(f32::from(position.y - self.origin.y));
                let edge = if y < 0. {
                    y
                } else if y > self.viewport.1 {
                    y - self.viewport.1
                } else {
                    0.
                };
                if edge != 0. {
                    self.scroll.1 += edge.clamp(-40., 40.);
                    self.clamp_scroll();
                    self.update_current_page(cx);
                    self.canvas.update(cx, |_, cx| cx.notify());
                }
            }
            _ => {}
        }
    }

    pub(super) fn mouse_up(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let drag = self.drag.take();
        match drag {
            Some(Drag::Area { page, start, end }) => {
                if (end.0 - start.0).abs() < 5. || (end.1 - start.1).abs() < 5. {
                    self.canvas.update(cx, |_, cx| cx.notify());
                    return;
                }
                let Some(b) = self.doc.as_ref().and_then(|d| d.boxes.get(page)).copied() else { return };
                let (t, _, _) = super::engine::viewport(b.view, b.rotate + self.rotation as i32, self.css_scale());
                let inverse = super::engine::invert(&t);
                let a = super::engine::apply(&inverse, start.0, start.1);
                let z = super::engine::apply(&inverse, end.0, end.1);
                let round = |v: f64| (v * 100.).round() / 100.;
                let rect = [round(a.0.min(z.0)), round(a.1.min(z.1)), round(a.0.max(z.0)), round(a.1.max(z.1))];
                let location = super::links::Location { page: page as u32 + 1, rect: Some(rect), ..Default::default() };
                self.area = Some(location);
                self.rect_mode = false;
                self.set_selection(None, cx);
                // The selection bar offers the area's colours and copy.
                self.bar = true;
                self.overlay_anchor = self.overlay_target(window);
                cx.notify();
                self.canvas.update(cx, |_, cx| cx.notify());
            }
            Some(Drag::Text { moved: true, .. }) => {
                // A finished selection: the selection bar over it.
                if !self.passages.is_empty() {
                    self.area = None;
                    self.bar = true;
                    // Placed now, so this release draws it (not the next event).
                    self.overlay_anchor = self.overlay_target(window);
                    cx.notify();
                    self.canvas.update(cx, |_, cx| cx.notify());
                }
            }
            Some(Drag::Text { moved: false, start, .. }) | Some(Drag::Press { start }) => {
                let moved = f32::from(position.x - start.x).hypot(f32::from(position.y - start.y)) > 4.;
                if moved {
                    return;
                }
                if let Some(link) = self.link_at(position) {
                    log::debug!("pdf: link {:?} {:?} {:?}", link.url, link.dest, link.action);
                    self.follow(&link, cx);
                    return;
                }
                // A highlight: its editor (the top one where several overlap).
                if let Some(location) = self.highlight_at(position, window) {
                    self.open_editor(location, cx);
                    self.overlay_anchor = self.overlay_target(window);
                }
            }
            _ => {}
        }
    }

    pub(super) fn mouse_hover(&mut self, position: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let over = position.is_some_and(|p| self.link_at(p).is_some());
        if over != self.hovered_link {
            self.hovered_link = over;
            self.canvas.update(cx, |_, cx| cx.notify());
        }
    }

    pub fn scroll_by(&mut self, dx: f64, dy: f64, cx: &mut Context<Self>) {
        let before = self.scroll;
        self.scroll.0 += dx;
        self.scroll.1 += dy;
        self.clamp_scroll();
        if self.scroll != before {
            self.update_current_page(cx);
            self.canvas.update(cx, |_, cx| cx.notify());
        }
    }

    pub(super) fn context_menu(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.menu = Some(position);
        cx.notify();
    }
}

/// A colour as a one-pixel opaque image, for [`Draw::Tint`] (blended
/// drawing is an image's; its alpha is the quad's opacity). A handful of
/// colours ever exist: the palette, the source highlight and the accent.
fn swatch(color: Hsla) -> Arc<RenderImage> {
    thread_local! {
        static SWATCHES: std::cell::RefCell<HashMap<[u8; 3], Arc<RenderImage>>> = Default::default();
    }
    let rgba = color.to_rgb();
    let key = [rgba.r, rgba.g, rgba.b].map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
    SWATCHES.with(|swatches| {
        swatches
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| {
                // BGRA, as the page tiles.
                let pixel = image::RgbaImage::from_raw(1, 1, vec![key[2], key[1], key[0], 255]).expect("one pixel");
                Arc::new(RenderImage::new(vec![image::Frame::new(pixel)]))
            })
            .clone()
    })
}

/// The system accent colour (`NSColor.controlAccentColor`), in sRGB.
#[cfg(target_os = "macos")]
fn system_accent() -> Option<Hsla> {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    // SAFETY: AppKit class methods on the main thread; nil is checked.
    unsafe {
        let color: *mut AnyObject = msg_send![class!(NSColor), controlAccentColor];
        let space: *mut AnyObject = msg_send![class!(NSColorSpace), sRGBColorSpace];
        if color.is_null() || space.is_null() {
            return None;
        }
        let srgb: *mut AnyObject = msg_send![color, colorUsingColorSpace: space];
        if srgb.is_null() {
            return None;
        }
        let (r, g, b): (f64, f64, f64) = (msg_send![srgb, redComponent], msg_send![srgb, greenComponent], msg_send![srgb, blueComponent]);
        Some(Rgba { r: r as f32, g: g as f32, b: b as f32, a: 1. }.into())
    }
}

#[cfg(not(target_os = "macos"))]
fn system_accent() -> Option<Hsla> {
    None
}

/// `filter: invert(1) hue-rotate(180deg) brightness(.88) contrast(.85)` of
/// white: the dark page's paper (pdf.css's `--page-bg-color: #131313`).
fn dark_paper() -> Hsla {
    let mut pixel = [255u8, 255, 255, 255];
    note_model::embeds::pdf_filter(&mut pixel);
    Rgba { r: pixel[2] as f32 / 255., g: pixel[1] as f32 / 255., b: pixel[0] as f32 / 255., a: 1. }.into()
}

struct PdfElement {
    pane: WeakEntity<PdfPane>,
}

impl IntoElement for PdfElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for PdfElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<(Frame, Hitbox)>;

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
        let pane = self.pane.upgrade()?;
        let frame = pane.update(cx, |pane, cx| pane.frame(bounds, window, cx));
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        Some((frame, hitbox))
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
        let Some((frame, hitbox)) = state.take() else { return };
        let Some(pane) = self.pane.upgrade() else { return };
        for image in frame.retired {
            let _ = window.drop_image(image);
        }
        let (focus, surface) = {
            let pane = pane.read(cx);
            (pane.focus_handle.clone(), ::ui::colors(cx).document)
        };
        window.set_cursor_style(frame.cursor, &hitbox);
        window.paint_quad(fill(bounds, surface));
        let scale = window.scale_factor();
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for draw in &frame.draws {
                match draw {
                    Draw::Quad(b, color) => window.paint_quad(fill(*b, *color)),
                    Draw::Tint(b, color, blend) => {
                        // On whole device pixels, unsmoothed: bands that
                        // meet share an edge exactly, with no seam.
                        let snap = |v: Pixels| px((f32::from(v) * scale).round() / scale);
                        let (x0, y0) = (snap(b.origin.x), snap(b.origin.y));
                        let (x1, y1) = (snap(b.origin.x + b.size.width), snap(b.origin.y + b.size.height));
                        if x1 > x0 && y1 > y0 {
                            let quad = ImageQuad {
                                origin: point(x0, y0),
                                u: point(x1 - x0, px(0.)),
                                v: point(px(0.), y1 - y0),
                                source: None,
                                opacity: color.a,
                                grayscale: false,
                                nearest: true,
                                edges: 0,
                            };
                            let _ = window.paint_image_quad_blended(quad, *blend, swatch(*color), 0);
                        }
                    }
                    Draw::Image { clip, bounds, image } => {
                        let _ = window.paint_image(*clip, *bounds, Corners::default(), image.clone(), 0, false);
                    }
                    Draw::Outline(b, color, width) => {
                        window.paint_quad(quad(*b, px(0.), transparent_black(), px(*width), *color, BorderStyle::Dashed));
                    }
                }
            }
        });
        let thumbs = frame.thumbs;
        window.on_mouse_event({
            let pane = pane.clone();
            let hitbox = hitbox.clone();
            let focus = focus.clone();
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                    return;
                }
                match event.button {
                    MouseButton::Left => {
                        pane.update(cx, |pane, cx| pane.mouse_down(event, thumbs, window, cx));
                        cx.stop_propagation();
                    }
                    MouseButton::Right => {
                        window.focus(&focus, cx);
                        pane.update(cx, |pane, cx| pane.context_menu(event.position, cx));
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }
        });
        window.on_mouse_event({
            let pane = pane.clone();
            let hitbox = hitbox.clone();
            move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && event.pressed_button == Some(MouseButton::Left) {
                    pane.update(cx, |pane, cx| {
                        if pane.drag.is_some() {
                            pane.mouse_drag(event.position, window, cx);
                        }
                    });
                }
                if phase == DispatchPhase::Bubble && event.pressed_button.is_none() {
                    let position = hitbox.is_hovered(window).then_some(event.position);
                    pane.update(cx, |pane, cx| pane.mouse_hover(position, cx));
                }
            }
        });
        window.on_mouse_event({
            let pane = pane.clone();
            move |event: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    pane.update(cx, |pane, cx| {
                        if pane.drag.is_some() {
                            pane.mouse_up(event.position, window, cx);
                        }
                    });
                }
            }
        });
        window.on_mouse_event({
            let pane = pane.clone();
            let hitbox = hitbox.clone();
            move |event: &ScrollWheelEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                    let delta = event.delta.pixel_delta(px(40.));
                    pane.update(cx, |pane, cx| {
                        pane.trace.push(serde_json::json!({ "kind": "scroll", "dx": f32::from(delta.x), "dy": f32::from(delta.y), "phase": format!("{:?}", event.touch_phase), "x": f32::from(event.position.x), "y": f32::from(event.position.y) }));
                        pane.scroll_by(-f64::from(f32::from(delta.x)), -f64::from(f32::from(delta.y)), cx)
                    });
                    cx.stop_propagation();
                }
            }
        });
        window.on_mouse_event({
            let pane = pane.clone();
            let hitbox = hitbox.clone();
            move |event: &PinchEvent, phase, window, cx| {
                // A pinch's position is the gesture's centre; the hit test can
                // lag a gesture that starts without the pointer moving.
                if phase == DispatchPhase::Bubble && (hitbox.is_hovered(window) || hitbox.bounds.contains(&event.position)) {
                    let ended = matches!(event.phase, TouchPhase::Ended);
                    pane.update(cx, |pane, cx| {
                        pane.trace.push(serde_json::json!({ "kind": "pinch", "delta": event.delta, "phase": format!("{:?}", event.phase), "x": f32::from(event.position.x), "y": f32::from(event.position.y) }));
                        pane.pinch(1. + event.delta as f64, event.position, ended, cx)
                    });
                    cx.stop_propagation();
                }
            }
        });
    }
}
