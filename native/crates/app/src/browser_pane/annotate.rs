//! Mark an area of a page (Macklin, October 22, 2026, adopting T3 Code's
//! preview annotations, upstream e54e71d, then: "this shouldn't just be a
//! chat feature, should be able to mark -> clipboard -> note"):
//!
//! - **Start:** the toolbar's mark button, or ⋯ → Mark area. The page
//!   freezes as last drawn (`freeze`), so the native surface doesn't cover
//!   the overlay, and the frame is kept at full resolution.
//! - **Mark:** drag a box over the frozen page; a click without a drag
//!   marks the whole visible page. Dragging again replaces the box.
//! - **Choose where it goes**, from the bar under the box (one button, the
//!   destination chosen after marking, as macOS's screenshot tools do):
//!   - **Add to chat** (↵): the box, cut from the frame as a PNG, goes to
//!     the current chat's composer as an image, beside a web page chip that
//!     carries the box in the page's CSS pixels (`BrowserPaneEvent::MarkedArea`,
//!     `PaneWorkspace::add_marked_area_to_chat`).
//!   - **Copy** (⌘C): the picture goes on the clipboard as a PNG, for any
//!     app. The page it came from is remembered ([`mark_source`]), so
//!     pasting it into a note embeds it with a link to the page
//!     (`editor::view`, pasting images). On a video (YouTube, Vimeo, a
//!     Twitch video; Macklin, October 23, 2026: "when taking links from
//!     youtube, etc, it adds the timestamp of the video when available")
//!     the link starts at the moment marked ([`at_time`]), and its title
//!     ends with the time ("… (30:34)", [`clock`]; Macklin, the same day:
//!     "also add the time in the link title somehow, formatted nicely").
//!     The video's time is read when marking begins, as the frozen frame
//!     shows it.
//!   - **Cancel** (Esc, or the mark button again).
//!
//! **Over a PDF** (the pane shows it in the app's PDF view, `covers`) the
//! button starts the PDF view's Select an area instead (Macklin, October
//! 31, 2026: "the area select is not working on this page"): the box is
//! drawn on a page, its picture rendered from the PDF, and its bar offers
//! the same Add to chat and Copy ([`BrowserPane::finish_pdf_mark`]). The
//! link goes to the page (`#page=N`), the chip knows the page, the box in
//! PDF points and the text inside it.

use super::{BrowserPane, BrowserPaneEvent};
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Mutex;

/// Less than this in either direction is a click, not a box.
const MIN_DRAG: f32 = 6.;

/// A mark under way.
pub struct Annotation {
    /// The page as drawn when marking began: BGRA rows, its size in pixels
    /// and the display's pixels per point.
    frame: (Vec<u8>, usize, usize, f32),
    start: Option<Point<Pixels>>,
    current: Option<Point<Pixels>>,
    /// The overlay's bounds, where the frame's top-left pixel sits.
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    focus: FocusHandle,
    /// The box is drawn and the bar asks where it goes.
    chosen: bool,
    /// The page's video's time in seconds when marking began, once the
    /// page answers (only asked on pages whose links take a start time).
    playhead: Rc<Cell<Option<f64>>>,
}

/// The time of the page's main video (the largest that has played), in
/// seconds; null when there is none.
const PLAYHEAD_SCRIPT: &str = "(() => { let best = null, area = 0; for (const v of document.querySelectorAll('video')) { const a = v.clientWidth * v.clientHeight; if (v.duration > 0 && v.currentTime > 0 && a > area) { best = v; area = a; } } return best ? best.currentTime : null; })()";

/// Where a marked area goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkTarget {
    Chat,
    Copy,
}

/// The page the last copied mark came from: the picture's hash, its size,
/// the page's address and title.
struct MarkSource {
    hash: u64,
    size: (u32, u32),
    /// Its width on screen, in points (the picture is at the display's pixels).
    width: u32,
    url: String,
    title: String,
}

/// Where a pasted picture was marked: the page and its width on screen.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkOrigin {
    pub url: String,
    pub title: String,
    pub width: u32,
}

static LAST_COPIED: Mutex<Option<MarkSource>> = Mutex::new(None);

fn hash_of(bytes: &[u8]) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

/// A PNG's width and height, from its header.
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if !bytes.starts_with(b"\x89PNG") || bytes.len() < 24 {
        return None;
    }
    Some((u32::from_be_bytes(bytes[16..20].try_into().ok()?), u32::from_be_bytes(bytes[20..24].try_into().ok()?)))
}

/// The page an image pasted from the clipboard was marked on, when it is
/// the last area copied: the same bytes, or a PNG of the same size (the
/// clipboard may hand the picture back re-encoded).
pub fn mark_source(bytes: &[u8]) -> Option<MarkOrigin> {
    let last = LAST_COPIED.lock().unwrap();
    let source = last.as_ref()?;
    (hash_of(bytes) == source.hash || png_size(bytes) == Some(source.size)).then(|| MarkOrigin { url: source.url.clone(), title: source.title.clone(), width: source.width })
}

/// A marked area: its picture and where it is on the page.
#[derive(Clone, Debug)]
pub struct MarkedArea {
    pub png: Vec<u8>,
    /// x, y, width, height in the page's CSS pixels, from the visible
    /// page's top-left (zero for a PDF's area).
    pub region: [f32; 4],
    /// Marked on a PDF the page opened: where.
    pub pdf: Option<PdfMark>,
}

/// An area marked on a web PDF: its page (1-based) and label, the box in
/// PDF points and the text inside it.
#[derive(Clone, Debug)]
pub struct PdfMark {
    pub page: u32,
    pub label: Option<String>,
    pub rect: [f64; 4],
    pub text: String,
}

impl BrowserPane {
    /// Whether an area is being marked (on a PDF: its view waits for a box).
    pub fn annotating(&self) -> bool {
        self.annotation.is_some() || (self.web_pdf.is_some() && self.pdf_marking)
    }

    /// Starts marking an area (or cancels the mark under way).
    pub fn toggle_annotation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.annotation.is_some() {
            return self.cancel_annotation(cx);
        }
        if let Some(shown) = &self.web_pdf {
            // The PDF view marks its own pages (its pictures come from the PDF).
            let view = shown.view.clone();
            view.update(cx, |pdf, cx| {
                pdf.focus(window, cx);
                pdf.toggle_rect_mode(cx);
            });
            return;
        }
        if self.covered {
            // A PDF still downloading, or the crashed page: no page to mark.
            cx.emit(BrowserPaneEvent::Status("There’s nothing to mark here yet.".into()));
            return;
        }
        let Some(frame) = self.frame_pixels().filter(|_| self.has_loaded_page()) else {
            cx.emit(BrowserPaneEvent::Status("The page hasn’t drawn yet.".into()));
            return;
        };
        self.freeze(true, cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let playhead = Rc::new(Cell::new(None));
        let url = self.page.lock().unwrap().url.clone();
        if at_time(&url, Some(1.)) != url {
            let answer = self.evaluate(PLAYHEAD_SCRIPT, std::time::Duration::from_secs(2), cx);
            let cell = playhead.clone();
            cx.spawn(async move |_, _: &mut AsyncApp| cell.set(answer.await.ok().and_then(|json| serde_json::from_str::<Option<f64>>(&json).ok().flatten())))
                .detach();
        }
        self.annotation = Some(Annotation { frame, start: None, current: None, bounds: Default::default(), focus, chosen: false, playhead });
        cx.notify();
    }

    pub fn cancel_annotation(&mut self, cx: &mut Context<Self>) {
        if self.annotation.take().is_some() {
            self.freeze(false, cx);
            cx.notify();
        }
    }

    /// The box marked, relative to the overlay; the whole overlay for a click.
    fn marked_box(annotation: &Annotation, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        match (annotation.start, annotation.current) {
            (Some(a), Some(b)) if f32::from((a.x - b.x).abs()) >= MIN_DRAG && f32::from((a.y - b.y).abs()) >= MIN_DRAG => {
                let corner = |p: Point<Pixels>| point((p.x - bounds.origin.x).clamp(px(0.), bounds.size.width), (p.y - bounds.origin.y).clamp(px(0.), bounds.size.height));
                let (a, b) = (corner(a), corner(b));
                Bounds::from_corners(point(a.x.min(b.x), a.y.min(b.y)), point(a.x.max(b.x), a.y.max(b.y)))
            }
            _ => Bounds { origin: point(px(0.), px(0.)), size: bounds.size },
        }
    }

    /// Whether a box is marked and waits for Add to chat or Copy (for the checks).
    pub fn mark_chosen(&self) -> bool {
        self.annotation.as_ref().is_some_and(|a| a.chosen)
    }

    /// The page as it shows now, whole, to the chat: what Mark area and a
    /// click give, from one key (Macklin, November 3, 2026: "just add an
    /// image of the web browser to the chat with the capture tool (no need to
    /// use mouse)").
    pub fn capture_page_to_chat(&mut self, cx: &mut Context<Self>) {
        if self.web_pdf.is_some() {
            cx.emit(BrowserPaneEvent::Status("For a PDF, mark an area of its page (Space e m).".into()));
            return;
        }
        let Some((bgra, width, height, scale)) = self.frame_pixels().filter(|_| self.has_loaded_page() && !self.covered) else {
            cx.emit(BrowserPaneEvent::Status("The page hasn’t drawn yet.".into()));
            return;
        };
        let zoom = self.page().map(|page| page.zoom()).unwrap_or(1.).max(0.01) as f32;
        let (css_w, css_h) = (width as f32 / scale / zoom, height as f32 / scale / zoom);
        let (url, title) = {
            let state = self.page.lock().unwrap();
            (state.url.clone(), state.title.clone())
        };
        let task = cx.background_spawn(async move { crop_png(&bgra, width, 0, 0, width, height) });
        let on_screen = (width as f32 / scale).round() as u32;
        Self::deliver_mark(task, MarkTarget::Chat, MarkSource { hash: 0, size: (0, 0), width: on_screen, url, title }, [0., 0., css_w, css_h], None, cx);
    }

    /// Cuts the box from the frame and sends it to the chat or the clipboard.
    pub fn finish_annotation(&mut self, target: MarkTarget, cx: &mut Context<Self>) {
        let Some(annotation) = self.annotation.take() else { return };
        self.freeze(false, cx);
        cx.notify();
        let Some(bounds) = annotation.bounds.get() else { return };
        let marked = Self::marked_box(&annotation, bounds);
        let (bgra, width, height, scale) = annotation.frame;
        let pixel = |points: Pixels, limit: usize| ((f32::from(points) * scale).round().max(0.) as usize).min(limit);
        let (x0, y0) = (pixel(marked.origin.x, width), pixel(marked.origin.y, height));
        let (x1, y1) = (pixel(marked.origin.x + marked.size.width, width), pixel(marked.origin.y + marked.size.height, height));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let zoom = self.page().map(|page| page.zoom()).unwrap_or(1.).max(0.01) as f32;
        let region = [f32::from(marked.origin.x) / zoom, f32::from(marked.origin.y) / zoom, f32::from(marked.size.width) / zoom, f32::from(marked.size.height) / zoom];
        let on_screen = f32::from(marked.size.width).round() as u32;
        let (url, title) = {
            let state = self.page.lock().unwrap();
            let url = at_time(&state.url, annotation.playhead.get());
            match annotation.playhead.get().filter(|_| url != state.url) {
                Some(seconds) => (url, format!("{} ({})", state.title.trim(), clock(seconds as u64))),
                None => (url, state.title.clone()),
            }
        };
        let task = cx.background_spawn(async move { crop_png(&bgra, width, x0, y0, x1, y1) });
        Self::deliver_mark(task, target, MarkSource { hash: 0, size: (0, 0), width: on_screen, url, title }, region, None, cx);
    }

    /// The area marked on the PDF view, to the chat or the clipboard, as
    /// a page's marks go. The area is cleared once taken.
    pub(super) fn finish_pdf_mark(&mut self, target: MarkTarget, cx: &mut Context<Self>) {
        let Some(view) = self.web_pdf.as_ref().map(|shown| shown.view.clone()) else { return };
        let (mark, picture) = {
            let pdf = view.read(cx);
            let Some((page, rect)) = pdf.marked_area() else { return };
            let mark = PdfMark { page, label: pdf.label(page), rect, text: pdf.marked_area_text() };
            (mark, pdf.marked_area_picture(cx))
        };
        view.update(cx, |pdf, cx| pdf.clear_marked_area(cx));
        let Some(picture) = picture else {
            cx.emit(BrowserPaneEvent::Status("The marked area couldn’t be pictured.".into()));
            return;
        };
        let (url, title) = {
            let state = self.page.lock().unwrap();
            let base = state.url.split('#').next().unwrap_or_default();
            let page = mark.label.clone().unwrap_or_else(|| mark.page.to_string());
            (format!("{base}#page={}", mark.page), format!("{}, page {page}", state.title.trim()))
        };
        // Its picture is drawn at 2 pixels a point: shown at its size in points.
        let width = (mark.rect[2] - mark.rect[0]).abs().round() as u32;
        Self::deliver_mark(picture, target, MarkSource { hash: 0, size: (0, 0), width, url, title }, [0.; 4], Some(mark), cx);
    }

    /// Sends a marked area's picture, once made, to the chat or the
    /// clipboard (remembering its page, `source`, for a note's paste).
    fn deliver_mark(png: Task<Option<Vec<u8>>>, target: MarkTarget, source: MarkSource, region: [f32; 4], pdf: Option<PdfMark>, cx: &mut Context<Self>) {
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_, cx: &mut AsyncApp| {
            let png = png.await;
            let _ = entity.update(cx, |_, cx| match (png, target) {
                (Some(png), MarkTarget::Chat) => cx.emit(BrowserPaneEvent::MarkedArea(MarkedArea { png, region, pdf })),
                (Some(png), MarkTarget::Copy) => {
                    *LAST_COPIED.lock().unwrap() = Some(MarkSource { hash: hash_of(&png), size: png_size(&png).unwrap_or_default(), ..source });
                    crate::app_clipboard::write(ClipboardItem { entries: vec![ClipboardEntry::Image(Image::from_bytes(ImageFormat::Png, png))] }, cx);
                    cx.emit(BrowserPaneEvent::Status("Copied the marked area. Paste it into a note to keep it with a link to the page.".into()));
                }
                (None, _) => cx.emit(BrowserPaneEvent::Status("The marked area couldn’t be pictured.".into())),
            });
        })
        .detach();
    }

    /// The overlay over the frozen page while marking.
    pub(super) fn render_annotation(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let annotation = self.annotation.as_ref()?;
        let colors = ::ui::colors(cx).clone();
        let bounds_cell = annotation.bounds.clone();
        let dragged = annotation.bounds.get().filter(|_| annotation.start.is_some()).map(|bounds| Self::marked_box(annotation, bounds)).filter(|b| annotation.chosen || (f32::from(b.size.width) >= MIN_DRAG && f32::from(b.size.height) >= MIN_DRAG));
        let bar = annotation.bounds.get().filter(|_| annotation.chosen).zip(dragged).map(|(bounds, marked)| self.render_mark_bar(bounds, marked, cx));
        let shade = gpui_kit::black().opacity(0.38);
        let mut overlay = div()
            .id("annotate-overlay")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .track_focus(&annotation.focus)
            .cursor(CursorStyle::Crosshair)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let keystroke = &event.keystroke;
                let chosen = this.mark_chosen();
                if keystroke.key == "escape" {
                    this.cancel_annotation(cx);
                } else if chosen && keystroke.key == "enter" {
                    this.finish_annotation(MarkTarget::Chat, cx);
                } else if chosen && keystroke.key == "c" && keystroke.modifiers.platform {
                    this.finish_annotation(MarkTarget::Copy, cx);
                } else {
                    return;
                }
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, window, cx| {
                if let Some(annotation) = this.annotation.as_mut() {
                    // The pane's own press handling would take the keys (↵, ⌘C, Esc).
                    window.focus(&annotation.focus, cx);
                    annotation.start = Some(event.position);
                    annotation.current = Some(event.position);
                    annotation.chosen = false;
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if let Some(annotation) = this.annotation.as_mut().filter(|a| a.start.is_some() && event.pressed_button == Some(MouseButton::Left)) {
                    annotation.current = Some(event.position);
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, event: &MouseUpEvent, window, cx| {
                if let Some(annotation) = this.annotation.as_mut().filter(|a| a.start.is_some() && !a.chosen) {
                    window.focus(&annotation.focus, cx);
                    annotation.current = Some(event.position);
                    annotation.chosen = true;
                    cx.notify();
                }
            }))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, event: &MouseUpEvent, _, cx| {
                if let Some(annotation) = this.annotation.as_mut().filter(|a| a.start.is_some() && !a.chosen) {
                    annotation.current = Some(event.position);
                    annotation.chosen = true;
                    cx.notify();
                }
            }))
            .child(canvas(move |bounds, _, _| bounds_cell.set(Some(bounds)), |_, _, _, _| {}).absolute().top_0().left_0().size_full());
        overlay = match dragged {
            // The page dims around the box, which keeps the page's own colours.
            Some(marked) => {
                let (x, y, w, h) = (marked.origin.x, marked.origin.y, marked.size.width, marked.size.height);
                overlay
                    .child(div().absolute().left_0().top_0().w_full().h(y).bg(shade))
                    .child(div().absolute().left_0().top(y + h).w_full().bottom_0().bg(shade))
                    .child(div().absolute().left_0().top(y).w(x).h(h).bg(shade))
                    .child(div().absolute().left(x + w).top(y).right_0().h(h).bg(shade))
                    .child(div().absolute().left(x - px(1.)).top(y - px(1.)).w(w + px(2.)).h(h + px(2.)).border_2().border_color(colors.accent).rounded(px(3.)))
            }
            None => overlay.child(div().absolute().top_0().left_0().size_full().bg(shade)),
        };
        let hint = div()
            .absolute()
            .top(px(12.))
            .left_0()
            .w_full()
            .flex()
            .justify_center()
            .child(
                div()
                    .px(px(12.))
                    .py(px(6.))
                    .rounded(px(999.))
                    .bg(colors.surface)
                    .border_1()
                    .border_color(colors.border)
                    .shadow_md()
                    .text_size(px(12.))
                    .text_color(colors.foreground)
                    .child(if annotation.chosen { "Add to chat or copy it · drag again to change the area · Esc to cancel" } else { "Drag to mark an area · click for the whole page · Esc to cancel" }),
            );
        Some(overlay.child(hint).children(bar).into_any_element())
    }

    /// The bar under the box (above it when there's no room below).
    fn render_mark_bar(&self, bounds: Bounds<Pixels>, marked: Bounds<Pixels>, cx: &mut Context<Self>) -> AnyElement {
        let colors = ::ui::colors(cx).clone();
        const HEIGHT: f32 = 36.;
        const WIDTH: f32 = 228.;
        let below = marked.origin.y + marked.size.height + px(8.);
        let top = if f32::from(below) + HEIGHT <= f32::from(bounds.size.height) { below } else { (marked.origin.y - px(HEIGHT + 8.)).max(px(8.)) };
        let left = (marked.origin.x + marked.size.width - px(WIDTH)).max(px(8.)).min(bounds.size.width - px(WIDTH + 8.)).max(px(0.));
        div()
            .id("mark-bar")
            .absolute()
            .top(top)
            .left(left)
            .flex()
            .items_center()
            .gap(px(4.))
            .p(px(4.))
            .rounded(px(8.))
            .bg(colors.surface)
            .border_1()
            .border_color(colors.border)
            .shadow_md()
            .cursor(CursorStyle::Arrow)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                ::ui::Button::new("mark-to-chat")
                    .leading(::ui::Icon::new("message-square-plus"))
                    .label("Add to chat")
                    .small()
                    .tooltip_with(::ui::Tip::new("The picture and the page, in the chat").shortcut("↵"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.finish_annotation(MarkTarget::Chat, cx))),
            )
            .child(
                ::ui::Button::new("mark-copy")
                    .leading(::ui::Icon::new("copy"))
                    .label("Copy")
                    .quiet()
                    .small()
                    .tooltip_with(::ui::Tip::new("The picture; pasted into a note, it keeps a link to the page").shortcut("⌘C"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.finish_annotation(MarkTarget::Copy, cx))),
            )
            .child(
                ::ui::Button::new("mark-cancel")
                    .icon("x")
                    .quiet()
                    .small()
                    .tooltip_with(::ui::Tip::new("Cancel").shortcut("Esc"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_annotation(cx))),
            )
            .into_any_element()
    }
}

/// The address of a video page starting `seconds` in, on the sites whose
/// links take a start time (any time already in it replaced); other
/// addresses, and no time or under a second, unchanged.
pub fn at_time(address: &str, seconds: Option<f64>) -> String {
    let Some(seconds) = seconds.filter(|s| s.is_finite() && *s >= 1.).map(|s| s as u64) else { return address.to_owned() };
    let Ok(mut url) = url::Url::parse(address) else { return address.to_owned() };
    let host = url.host_str().unwrap_or_default().trim_start_matches("www.").trim_start_matches("m.").to_owned();
    let path = url.path().to_owned();
    let first = path.trim_start_matches('/').split('/').next().unwrap_or_default();
    let set_query = |url: &mut url::Url, value: String| {
        let kept: Vec<(String, String)> = url.query_pairs().filter(|(key, _)| key != "t").map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
        url.query_pairs_mut().clear().extend_pairs(kept).append_pair("t", &value);
    };
    match host.as_str() {
        "youtube.com" if path == "/watch" || path.starts_with("/live/") => set_query(&mut url, format!("{seconds}s")),
        "youtu.be" if !first.is_empty() => set_query(&mut url, format!("{seconds}s")),
        "twitch.tv" if path.starts_with("/videos/") => set_query(&mut url, format!("{}h{}m{}s", seconds / 3600, seconds / 60 % 60, seconds % 60)),
        "vimeo.com" if !first.is_empty() && first.bytes().all(|b| b.is_ascii_digit()) => url.set_fragment(Some(&format!("t={seconds}s"))),
        _ => return address.to_owned(),
    }
    url.to_string()
}

/// A video time as a player shows it: `m:ss`, or `h:mm:ss` from an hour.
pub fn clock(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// The box `x0..x1` × `y0..y1` of BGRA rows `width` pixels wide, as a PNG.
fn crop_png(bgra: &[u8], width: usize, x0: usize, y0: usize, x1: usize, y1: usize) -> Option<Vec<u8>> {
    let (w, h) = (x1 - x0, y1 - y0);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for row in y0..y1 {
        let start = (row * width + x0) * 4;
        let line = bgra.get(start..start + w * 4)?;
        for px in line.chunks_exact(4) {
            rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
        }
    }
    let image = image::RgbaImage::from_raw(w as u32, h as u32, rgba)?;
    let mut png = Vec::new();
    image.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    Some(png)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn crops_bgra_into_an_rgba_png() {
        // 3 × 2 pixels: blue, green, red / white, black, grey (BGRA).
        let bgra = [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255, 128, 128, 128, 255];
        let png = crop_png(&bgra, 3, 1, 0, 3, 2).unwrap();
        let image = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!((image.width(), image.height()), (2, 2));
        assert_eq!(image.get_pixel(0, 0).0, [0, 255, 0, 255]);
        assert_eq!(image.get_pixel(1, 0).0, [255, 0, 0, 255]);
        assert_eq!(image.get_pixel(1, 1).0, [128, 128, 128, 255]);
        assert!(crop_png(&bgra, 3, 0, 0, 3, 3).is_none());
    }

    #[test]
    fn video_links_start_at_the_marked_moment() {
        let lecture = "https://www.youtube.com/watch?v=JuoVZkPBiKk&list=PLoROMvodv4rMqXOcazWaTUHhq-yembLCV";
        assert_eq!(at_time(lecture, Some(1834.6)), format!("{lecture}&t=1834s"));
        assert_eq!(at_time("https://www.youtube.com/watch?v=abc&t=10s&list=x", Some(75.)), "https://www.youtube.com/watch?v=abc&list=x&t=75s");
        assert_eq!(at_time("https://youtu.be/abc", Some(75.)), "https://youtu.be/abc?t=75s");
        assert_eq!(at_time("https://www.twitch.tv/videos/123", Some(3725.)), "https://www.twitch.tv/videos/123?t=1h2m5s");
        assert_eq!(at_time("https://vimeo.com/76979871", Some(90.)), "https://vimeo.com/76979871#t=90s");
        assert_eq!(at_time(lecture, None), lecture);
        assert_eq!(at_time(lecture, Some(0.4)), lecture);
        assert_eq!(at_time("https://www.youtube.com/@stanfordonline", Some(90.)), "https://www.youtube.com/@stanfordonline");
        assert_eq!(at_time("https://example.com/watch?v=abc", Some(90.)), "https://example.com/watch?v=abc");
        assert_eq!(at_time("https://vimeo.com/channels/staffpicks", Some(90.)), "https://vimeo.com/channels/staffpicks");
        assert_eq!((clock(5), clock(1834), clock(3725)), ("0:05".into(), "30:34".into(), "1:02:05".into()));
    }
}
