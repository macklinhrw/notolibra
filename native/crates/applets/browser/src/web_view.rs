//! A live web page drawn as part of a GPUI view (October 31, 2026; first
//! for notebooks' JavaScript outputs: Plotly, Bokeh, Altair): the browser
//! engine renders it off screen, each frame is copied into a picture GPUI
//! draws ([`crate::osr::FrameSink::capture`]), and the pointer over it goes
//! to the page. Drawn by GPUI, it scrolls, clips and stacks with the view
//! around it, as a native page surface (the browser pane's) can't.
//!
//! - The page is made at its first draw (it needs the window) and closed
//!   when the view goes.
//! - Its size follows the space it's given; [`WebView::content_height`]
//!   reports the document's height, so a host can size it to its content.
//! - Copying a frame costs a read of its pixels, so this suits pages that
//!   draw when something happens (charts), not video.

use crate::browser_engine::{self, MouseInput, MouseKind, PageState, SharedPage, WheelInput};
use crate::osr::{FrameSink, SharedSink};
use gpui_kit::*;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often the view looks for new frames and the document's height.
const POLL: Duration = Duration::from_millis(16);

pub struct WebView {
    url: String,
    page: SharedPage,
    sink: SharedSink,
    created: bool,
    /// The last frame drawn, and its count (`FrameSink::captured`).
    frame: Option<(Arc<RenderImage>, u64)>,
    /// Pictures replaced since the last paint, to free from GPUI's atlas.
    stale: Vec<Arc<RenderImage>>,
    /// Where the page was last laid out, and at what scale.
    geometry: Option<(Bounds<Pixels>, f32)>,
    /// The document's height in points, as last measured.
    height: Arc<Mutex<Option<f32>>>,
    measured_at: Option<Instant>,
    opened: Instant,
    focus_handle: FocusHandle,
    _poll: Task<()>,
}

impl WebView {
    /// A view of `url` (a `file:` page the host wrote, or a web address).
    pub fn new(url: String, cx: &mut Context<Self>) -> WebView {
        let mut frames = FrameSink::default();
        frames.capture = true;
        let sink: SharedSink = Arc::new(Mutex::new(frames));
        let poll = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                if this.update(cx, |this, cx| this.poll(cx)).is_err() {
                    break;
                }
            }
        });
        WebView {
            url,
            page: Arc::new(Mutex::new(PageState::default())),
            sink,
            created: false,
            frame: None,
            stale: Vec::new(),
            geometry: None,
            height: Arc::new(Mutex::new(None)),
            measured_at: None,
            opened: Instant::now(),
            focus_handle: cx.focus_handle(),
            _poll: poll,
        }
    }

    /// The document's height in points (its body's, which, unlike the
    /// document's scroll height, isn't stretched to the page's own height),
    /// once the page has laid out.
    pub fn content_height(&self) -> Option<f32> {
        *self.height.lock().unwrap()
    }

    /// Whether a frame has been drawn yet.
    pub fn has_frame(&self) -> bool {
        self.frame.is_some()
    }

    fn handle(&self) -> Option<browser_engine::PageHandle> {
        self.page.lock().unwrap().page.clone()
    }

    /// New frames become the picture; the document's height is measured
    /// often while it loads, then now and then.
    fn poll(&mut self, cx: &mut Context<Self>) {
        let captured = self.sink.lock().unwrap().captured.clone();
        if let Some((pixels, width, height, count)) = captured
            && self.frame.as_ref().is_none_or(|(_, shown)| *shown != count)
            && let Some(buffer) = image::ImageBuffer::from_raw(width as u32, height as u32, (*pixels).clone())
        {
            let image = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
            if let Some((old, _)) = self.frame.replace((image, count)) {
                self.stale.push(old);
            }
            cx.notify();
        }
        let early = self.opened.elapsed() < Duration::from_secs(10);
        let due = self.measured_at.is_none_or(|at| at.elapsed() >= if early { Duration::from_millis(250) } else { Duration::from_secs(2) });
        if due && let Some(page) = self.handle() {
            self.measured_at = Some(Instant::now());
            let height = self.height.clone();
            page.evaluate(
                "document.body ? Math.ceil(document.body.getBoundingClientRect().height + parseFloat(getComputedStyle(document.body).marginTop) + parseFloat(getComputedStyle(document.body).marginBottom)) : 0",
                Box::new(move |result| {
                    if let Ok(text) = result
                        && let Ok(value) = text.trim().parse::<f32>()
                        && value > 0.
                    {
                        *height.lock().unwrap() = Some(value);
                    }
                }),
            );
        }
        // A changed height reaches the host at its next draw.
        let dirty = std::mem::take(&mut self.page.lock().unwrap().dirty);
        if dirty {
            cx.notify();
        }
    }

    /// The page made (first draw) and told its size and place.
    fn layout(&mut self, bounds: Bounds<Pixels>, window: &mut Window) {
        let scale = window.scale_factor();
        if self.geometry == Some((bounds, scale)) {
            return;
        }
        let resized = self.geometry.is_none_or(|(old, old_scale)| old.size != bounds.size || old_scale != scale);
        let size = (f32::from(bounds.size.width).round().max(1.) as i32, f32::from(bounds.size.height).round().max(1.) as i32);
        self.sink.lock().unwrap().set_geometry(size, (f32::from(bounds.origin.x), f32::from(bounds.origin.y)), scale);
        self.geometry = Some((bounds, scale));
        if !self.created {
            if !browser_engine::context_ready() {
                self.geometry = None;
                return;
            }
            self.created = true;
            let parent = window_view(window);
            if browser_engine::create_page(parent, &self.url, self.page.clone(), self.sink.clone()).is_none() {
                log::error!("web view: the browser engine did not make a page for {}", self.url);
            }
        } else if resized && let Some(page) = self.handle() {
            page.resized();
        }
    }

    fn mouse(
        &self,
        kind: MouseKind,
        position: Point<Pixels>,
        button: MouseButton,
        pressed: Option<MouseButton>,
        clicks: usize,
        modifiers: Modifiers,
    ) {
        let (Some(page), Some((bounds, _))) = (self.handle(), self.geometry) else { return };
        page.send_mouse(&MouseInput {
            kind,
            x: f32::from(position.x - bounds.origin.x),
            y: f32::from(position.y - bounds.origin.y),
            button,
            pressed,
            click_count: clicks,
            modifiers,
        });
    }
}

impl Drop for WebView {
    fn drop(&mut self) {
        if let Some(page) = self.page.lock().unwrap().page.take() {
            page.close();
        }
    }
}

/// GPUI's `NSView` for the window: the parent the engine makes pages in.
fn window_view(window: &Window) -> *mut std::ffi::c_void {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return std::ptr::null_mut() };
    match handle.as_raw() {
        RawWindowHandle::AppKit(appkit) => appkit.ns_view.as_ptr(),
        _ => std::ptr::null_mut(),
    }
}

impl Focusable for WebView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for WebView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().id("web-view").track_focus(&self.focus_handle).size_full().child(WebViewElement { view: cx.entity() })
    }
}

struct WebViewElement {
    view: Entity<WebView>,
}

impl IntoElement for WebViewElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for WebViewElement {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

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
    ) -> Hitbox {
        self.view.update(cx, |view, _| view.layout(bounds, window));
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (frame, stale, cursor) = self.view.update(cx, |view, _| {
            (view.frame.as_ref().map(|(image, _)| image.clone()), std::mem::take(&mut view.stale), view.page.lock().unwrap().cursor)
        });
        for old in stale {
            let _ = window.drop_image(old);
        }
        if let Some(image) = frame {
            // The frame at its own size in points (a page catching up with a
            // resize is drawn as it is, not stretched).
            let scale = window.scale_factor();
            let size = image.size(0);
            let shown = Bounds::new(bounds.origin, gpui_kit::size(px(size.width.0 as f32 / scale), px(size.height.0 as f32 / scale)));
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                let _ = window.paint_image(shown, shown, Corners::default(), image, 0, false);
            });
        }
        if let Some(cursor) = cursor {
            window.set_cursor_style(cursor, hitbox);
        }
        let view = self.view.clone();
        let hit = hitbox.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && (hit.is_hovered(window) || event.pressed_button.is_some()) {
                view.read(cx).mouse(
                    MouseKind::Move,
                    event.position,
                    event.pressed_button.unwrap_or(MouseButton::Left),
                    event.pressed_button,
                    0,
                    event.modifiers,
                );
            }
        });
        let view = self.view.clone();
        let hit = hitbox.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && hit.is_hovered(window) {
                let handle = view.read(cx).focus_handle.clone();
                window.focus(&handle, cx);
                if let Some(page) = view.read(cx).handle() {
                    page.set_focus(true);
                }
                view.read(cx).mouse(MouseKind::Down, event.position, event.button, None, event.click_count, event.modifiers);
                cx.stop_propagation();
            }
        });
        let view = self.view.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble {
                view.read(cx).mouse(MouseKind::Up, event.position, event.button, None, event.click_count, event.modifiers);
            }
        });
        let view = self.view.clone();
        let hit = hitbox.clone();
        window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || !hit.is_hovered(window) {
                return;
            }
            // Only sideways scrolls and ⌘-scrolls (zooming a chart) go to the
            // page; up and down scrolls the notebook around it.
            let delta = event.delta.pixel_delta(px(20.));
            if delta.y.abs() > delta.x.abs() && !event.modifiers.platform {
                return;
            }
            let (Some(page), Some((bounds, _))) = (view.read(cx).handle(), view.read(cx).geometry) else { return };
            page.send_wheel(&WheelInput {
                x: f32::from(event.position.x - bounds.origin.x),
                y: f32::from(event.position.y - bounds.origin.y),
                delta_x: f32::from(delta.x),
                delta_y: f32::from(delta.y),
                precise: matches!(event.delta, ScrollDelta::Pixels(_)),
                phase: 0,
                momentum_phase: 0,
                modifiers: event.modifiers,
            });
            cx.stop_propagation();
        });
    }
}

/// The live pages other views embed (`crate::web_views`): registered at startup.
pub struct Page(pub Entity<WebView>);

impl crate::web_views::WebPage for Page {
    fn content_height(&self, cx: &App) -> Option<f32> {
        self.0.read(cx).content_height()
    }
    fn has_frame(&self, cx: &App) -> bool {
        self.0.read(cx).has_frame()
    }
    fn view(&self) -> AnyView {
        self.0.clone().into()
    }
}

/// The factory `crate::web_views` calls.
pub fn open_page(url: String, cx: &mut App) -> std::rc::Rc<dyn crate::web_views::WebPage> {
    std::rc::Rc::new(Page(cx.new(|cx| WebView::new(url, cx))))
}
