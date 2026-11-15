//! A browser pane: a GPUI toolbar over a Chromium page rendered off screen
//! by NotolibraEngine, our own Chromium build (`browser_engine`).
//!
//! Chromium draws the page into textures (`osr.rs`), shown on a layer inside a
//! GPUI Fast composition surface: above the pane's GPUI content and below
//! GPUI's overlays, so menus, dialogs and popovers draw over the page. GPUI
//! forwards pointer events over the surface (`WindowComposition::on_input`)
//! and keyboard events while the page has focus.

use crate::browser_engine::{
    self, Answer, DialogKind, FileMode, MenuEntry, MenuEntryKind, MouseInput, MouseKind, OpenedTab, PageHandle, PageRequestKind, PageState,
    PinchInput, PinchPhase, SharedPage, WheelInput,
};
use crate::osr::SharedSink;
use gpui_kit::component::{
    ActiveTheme as _, WindowExt as _, h_flex,
    input::{InputEvent, InputState},
    menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
    popover::Popover,
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::sync::{Arc, Mutex};

mod annotate;
mod covers;
mod downloads;
mod vim;

pub use annotate::{MarkOrigin, MarkTarget, MarkedArea, mark_source};
pub use covers::save_to_vault;
pub use vim::{PageMode, hint_labels, passes_through, sites_changed, split_sites};

/// How long a new page may go without reporting content before it shows.
const REVEAL_AFTER: std::time::Duration = std::time::Duration::from_millis(1500);

/// What the pane tells the workspace. Scrolling and cursor changes redraw
/// only the pane; the workspace hears about the title.
pub enum BrowserPaneEvent {
    TitleChanged,
    /// A press on the page. GPUI's hit test stops at the page's native
    /// surface, so the workspace's own press handler never sees it; the
    /// pane's group becomes active from this.
    Pressed,
    /// The pointer came onto the page (no button held). GPUI's hit test
    /// stops at the page, so the group's own hover never sees it; Vim mode's
    /// focus follows mouse uses this.
    PointerEntered,
    /// A page to open in a new tab beside this one (`window.open`,
    /// `target=_blank`, ⌘-click, Open Link in New Tab).
    OpenTab(OpenedTab),
    /// The PDF view's Save to vault: copy `file` (the PDF cache's) into the
    /// vault as `name` (`covers`).
    SaveToVault {
        file: std::path::PathBuf,
        name: String,
    },
    /// Save page made the note at this vault path (`save_page`).
    PageSaved(String),
    /// Open the note at this vault path (a saved page's button).
    OpenNote(String),
    /// A message for the window's status line.
    Status(SharedString),
    /// An explainer's link clicked (`browser_engine::PageState::explainer_requests`):
    /// JSON with `page` and `link` or `quiz`.
    Explainer(String),
    /// An area marked for the chat (`annotate`).
    MarkedArea(MarkedArea),
    /// Vim mode: what keys do in the page changed (normal, insert,
    /// passthrough, hints), for the pane header's badge (`vim`).
    VimMode,
}

impl EventEmitter<BrowserPaneEvent> for BrowserPane {}

pub struct BrowserPane {
    focus_handle: FocusHandle,
    pub address: Entity<InputState>,
    pub page: SharedPage,
    initial_url: String,
    surface: Option<NativePage>,
    /// The entity naming the page's surface in the floating panes' stack,
    /// once it has one (`workspace::pane_layers`).
    stacked: Option<EntityId>,
    /// Where Chromium's frames are shown, and the page geometry the engine asks for.
    sink: SharedSink,
    /// GPUI focus for the page itself: keyboard input goes to Chromium while focused.
    pub page_focus: FocusHandle,
    /// Keys whose press went to the page, so their release goes too (and
    /// only theirs).
    pressed_keys: std::rc::Rc<std::cell::RefCell<std::collections::HashSet<String>>>,
    /// Whether the pointer was over the page at its last move
    /// ([`BrowserPaneEvent::PointerEntered`]).
    pointer_over: bool,
    /// Find in page (⌘F): its field while the bar is open.
    find: Option<Entity<::ui::TextInput>>,
    /// Whether the engine was last told the page has focus.
    page_focused: bool,
    /// The page geometry last applied: element bounds and visible clip.
    last_geometry: Option<(Bounds<Pixels>, Bounds<Pixels>)>,
    /// When the page surface was created, and whether it shows yet: a new
    /// page stays hidden over the theme's surface until it has painted
    /// content (`PageState::painted`) or `REVEAL_AFTER` passed, so its
    /// empty white first frames never show.
    created: Option<std::time::Instant>,
    revealed: bool,
    /// An active drag of the scrollbar thumb: pointer y and scroll top at its start.
    thumb_drag: Option<(Pixels, f64)>,
    /// Whether the scrollbar's column shows beside the page: only while the
    /// page scrolls and nothing in it is fullscreen. A change waits until it
    /// has held for a moment (`scrollbar_change`), so a page whose height
    /// hovers around the viewport's doesn't make the page flip widths.
    scrollbar_column: bool,
    scrollbar_change: Option<(bool, std::time::Instant)>,
    /// While the pane workspace moves or covers this pane (`freeze`): the
    /// page as last drawn and its size, painted in place of the live page;
    /// `Some(None)` before the page has drawn a frame (its background shows).
    frozen: Option<Option<(std::sync::Arc<RenderImage>, Size<Pixels>)>>,
    /// An area being marked for the chat, over the frozen page (`annotate`).
    annotation: Option<annotate::Annotation>,
    /// The toolbar's dark-mode popover and whether it's open.
    dark_panel: Entity<crate::dark_mode_popover::DarkModePanel>,
    dark_open: bool,
    /// Shown in the pane's tab.
    pub title: SharedString,
    /// The favicon the tab shows: the page's icon address, when it changes.
    tab_icon_url: String,
    /// A `<select>` list or context menu the page asked for, drawn by gpui.
    page_menu: Option<PageMenu>,
    /// A `<select>` menu a press outside closed, where it was and when: the
    /// page asks for it again when that press was on the select itself, and
    /// that request is declined, so a second click closes it (`ui::press`).
    select_closed: Option<(Point<Pixels>, std::time::Instant)>,
    /// The page request a gpui dialog shows (permission, sign-in, certificate).
    shown_request: Option<u64>,
    /// The JavaScript dialog a gpui dialog shows, until answered (by the
    /// user, or an agent's `answer_dialog`).
    shown_dialog: Option<ShownDialog>,
    /// The input method's marked text in the page (UTF-16 range), while composing.
    ime_marked: Option<std::ops::Range<usize>>,
    /// History: the page's visits (`browsing::recorder`).
    pub recorder: crate::browsing::recorder::PageRecorder,
    /// The address bar's suggestions (`browsing::address`).
    pub suggestions: crate::browsing::address::AddressSuggestions,
    /// The star's editor and whether its popover is open, and whether the
    /// page (by address) is bookmarked as of the store's revision
    /// (`browsing::star`).
    pub star_editor: Entity<crate::browsing::star::BookmarkEditor>,
    pub star_open: bool,
    pub bookmarked: Option<(String, bool)>,
    pub bookmark_revision: u64,
    /// Zen mode (`workspace::zen`): the page fills the window, with no
    /// toolbar or scrollbar column. `chrome` is how much of the toolbar
    /// shows (1 all, 0 none) while the workspace moves into or out of it,
    /// and `toolbar_height` its height when it all shows.
    zen: bool,
    /// Its pane is translucent (`crate::look`): nothing is painted under the
    /// live page, which fades with the pane, so the two don't add up.
    translucent: bool,
    chrome: f32,
    toolbar_height: Rc<std::cell::Cell<f32>>,
    /// The ⋯ button's bounds, for checks.
    more_bounds: Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    /// What covers the page (`covers`): a PDF it opened, shown in the PDF
    /// view, or the crashed page. While covered, the page surface is hidden.
    web_pdf: Option<covers::WebPdfView>,
    /// The PDF view waits for an area to be marked (Mark an area over a PDF).
    pdf_marking: bool,
    covered: bool,
    /// The crashed page's Reload was pressed; it stays until the page paints.
    crash_reloading: bool,
    /// The crashed page's Reload button's bounds, for checks.
    crash_reload_bounds: Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    /// The toolbar's downloads list (`downloads`), whether it's open, and
    /// the downloads revision last drawn.
    downloads_panel: Entity<downloads::DownloadsPanel>,
    downloads_open: bool,
    downloads_revision: u64,
    /// Save page (`save_page`): saving, or the note the address became.
    pub save_state: crate::save_page::SaveState,
    /// Vim mode in the page (`vim`): passthrough, hints, a field Esc left.
    vim: vim::VimPage,
}

/// A menu the page asked for, open over it.
struct PageMenu {
    id: u64,
    menu: Entity<PopupMenu>,
    /// Window coordinates of its top-left corner.
    position: Point<Pixels>,
    /// A `<select>`'s own box, in window coordinates (its trigger).
    select: Option<Bounds<Pixels>>,
    answer: Rc<RefCell<Answer<Option<i32>>>>,
    _dismissed: Subscription,
}

/// The composition surface hosting the page's frames, created on first layout.
struct NativePage {
    surface: WindowCompositionSurface,
    /// The surface's `NSView`, holding the layers frames are shown on.
    surface_view: usize,
}

impl BrowserPane {
    pub fn new(url: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let address = cx.new(|cx| InputState::new(window, cx).default_value(url.to_string()));
        cx.subscribe_in(&address, window, |this: &mut Self, input, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                if let Some(url) = this.suggestions.chosen().map(str::to_owned) {
                    this.open_suggestion(url, window, cx);
                    return;
                }
                this.suggestions.close();
                let text = input.read(cx).value().to_string();
                this.navigate_as(&normalize_url(&text), browser_data::Transition::Typed);
            }
            // Suggestions from history and bookmarks (`browsing::address`).
            InputEvent::Change => {
                let focused = input.read(cx).focus_handle(cx).is_focused(window);
                let text = input.read(cx).value().to_string();
                this.address_changed(text, focused, cx);
            }
            InputEvent::Blur => {
                this.suggestions.close();
                cx.notify();
            }
            _ => {}
        })
        .detach();
        let star_editor = cx.new(|cx| crate::browsing::star::BookmarkEditor::new(window, cx));
        cx.subscribe(&star_editor, |this: &mut Self, _, event: &crate::browsing::star::EditorEvent, cx| match event {
            crate::browsing::star::EditorEvent::Closed => {
                this.star_open = false;
                this.bookmark_revision = u64::MAX;
                cx.notify();
            }
        })
        .detach();

        // The engine's handlers run between gpui's frames; redraw when they changed the page.
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(browser_engine::POLL_INTERVAL).await;
                let Ok(()) = this.update_in(cx, |this, window, cx| this.poll(window, cx)) else {
                    break;
                };
            }
        })
        .detach();

        crate::audio::register(cx, Self::audio_sources, Self::control_audio, Self::apply_audio);
        let page = Arc::new(Mutex::new(PageState::default()));
        let dark_panel = cx.new(|_| crate::dark_mode_popover::DarkModePanel::new(page.clone()));
        let pane = Self {
            focus_handle: cx.focus_handle(),
            address,
            page,
            initial_url: url.to_string(),
            surface: None,
            stacked: None,
            translucent: false,
            sink: Default::default(),
            page_focus: cx.focus_handle(),
            find: None,
            page_focused: false,
            last_geometry: None,
            created: None,
            revealed: false,
            thumb_drag: None,
            scrollbar_column: false,
            scrollbar_change: None,
            frozen: None,
            annotation: None,
            dark_panel,
            dark_open: false,
            title: "New tab".into(),
            tab_icon_url: String::new(),
            page_menu: None,
            select_closed: None,
            shown_request: None,
            shown_dialog: None,
            ime_marked: None,
            recorder: Default::default(),
            suggestions: Default::default(),
            star_editor,
            star_open: false,
            save_state: Default::default(),
            bookmarked: None,
            bookmark_revision: 0,
            zen: false,
            chrome: 1.,
            toolbar_height: Default::default(),
            more_bounds: Default::default(),
            web_pdf: None,
            pdf_marking: false,
            covered: false,
            crash_reloading: false,
            crash_reload_bounds: Default::default(),
            downloads_panel: cx.new(|_| downloads::DownloadsPanel::new()),
            downloads_open: false,
            downloads_revision: browser_engine::downloads_revision(),
            vim: Default::default(),
            pointer_over: false,
            pressed_keys: Default::default(),
        };
        pane.register_vim(cx);
        pane
    }

    fn poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reclaim_key_view(window);
        self.settle_scrollbar_column(cx);
        // The star follows the store (a bookmark added elsewhere).
        self.refresh_bookmarked(cx);
        // The downloads button follows the app-wide list.
        let revision = browser_engine::downloads_revision();
        if revision != self.downloads_revision {
            self.downloads_revision = revision;
            if self.downloads_open {
                self.downloads_panel.update(cx, |_, cx| cx.notify());
            }
            cx.notify();
        }
        // A PDF view waiting for the next document's paint gives way after a while.
        if self.page.lock().unwrap().pdf_leaving.is_some() {
            self.sync_cover(window, cx);
        }
        // A page that hasn't reported content shows anyway after a while.
        if !self.revealed && self.created.is_some_and(|at| at.elapsed() >= REVEAL_AFTER) {
            let mut state = self.page.lock().unwrap();
            if !state.painted {
                state.painted = true;
                state.dirty = true;
            }
        }
        let requests = std::mem::take(&mut self.page.lock().unwrap().explainer_requests);
        for request in requests {
            cx.emit(BrowserPaneEvent::Explainer(request));
        }
        {
            let mut state = self.page.lock().unwrap();
            if !state.dirty {
                return;
            }
            state.dirty = false;
            crate::osr::perf::count(&crate::osr::perf::DIRTY_POLLS);
            let title = if state.title.is_empty() { state.url.clone() } else { state.title.clone() };
            // The tab's favicon follows the page's icon, as its title does.
            let icon_changed = state.favicon.is_some() && state.favicon_url != self.tab_icon_url;
            if icon_changed {
                self.tab_icon_url = state.favicon_url.clone();
            }
            if *self.title != *title || icon_changed {
                self.title = title.into();
                cx.emit(BrowserPaneEvent::TitleChanged);
            }
        }
        self.vim_poll(cx);
        self.sync_reveal();
        self.sync_cover(window, cx);
        self.show_next_dialog(window, cx);
        self.show_next_request(window, cx);
        let opened = std::mem::take(&mut self.page.lock().unwrap().opened);
        for tab in opened {
            cx.emit(BrowserPaneEvent::OpenTab(tab));
        }
        // History: the page's visits and icon, and the star's state.
        let (navigations, url, icon_url, icon) = {
            let mut state = self.page.lock().unwrap();
            (std::mem::take(&mut state.navigations), state.url.clone(), state.favicon_url.clone(), state.favicon.clone())
        };
        if !navigations.is_empty() {
            self.recorder.record(navigations);
        }
        self.recorder.icon(&url, &icon_url, icon.as_ref());
        if self.dark_open {
            self.dark_panel.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    /// Shows or hides the scrollbar's column once the page's scrollability
    /// has held: at once for fullscreen, after `SCROLLBAR_SHOW_AFTER` to
    /// show it and `SCROLLBAR_HIDE_AFTER` to hide it. The page then resizes
    /// once; where it hasn't drawn yet, the pane shows the page's own
    /// background.
    fn settle_scrollbar_column(&mut self, cx: &mut Context<Self>) {
        let Some(metrics) = self.page.lock().unwrap().scroll else { return };
        let want = metrics.scrolls() && !metrics.fullscreen && !self.zen;
        if want == self.scrollbar_column {
            self.scrollbar_change = None;
            return;
        }
        let wait = if metrics.fullscreen {
            std::time::Duration::ZERO
        } else if want {
            SCROLLBAR_SHOW_AFTER
        } else {
            SCROLLBAR_HIDE_AFTER
        };
        match self.scrollbar_change {
            Some((pending, since)) if pending == want => {
                if since.elapsed() >= wait {
                    self.scrollbar_column = want;
                    self.scrollbar_change = None;
                    if !want {
                        self.thumb_drag = None;
                    }
                    cx.notify();
                }
            }
            _ => {
                self.scrollbar_change = Some((want, std::time::Instant::now()));
                if wait.is_zero() {
                    self.settle_scrollbar_column(cx);
                }
            }
        }
    }

    /// Shows the page surface once the page has painted content. Called from
    /// `poll` too, so it doesn't wait for the window's next frame.
    fn sync_reveal(&mut self) {
        // And has a frame to show: until then the pane's fill (the theme's
        // surface) shows rather than an empty layer over the page's own
        // background.
        let painted = self.page.lock().unwrap().painted && self.sink.lock().unwrap().shown_frame.is_some();
        if painted == self.revealed {
            return;
        }
        self.revealed = painted;
        if painted && let Some(created) = self.created {
            // The first frame shown: verification runs check it's never white.
            let background = self.sink.lock().unwrap().background();
            log::info!(
                "page shown {:.0} ms after the pane's page was created, background {background:?}",
                created.elapsed().as_secs_f64() * 1000.
            );
        }
        if self.last_geometry.is_some()
            && let Some(native) = &self.surface
            && let Ok(platform) = native.surface.platform_surface()
        {
            let _ = platform.set_visible(painted);
            crate::osr::flash::push(crate::osr::flash::Event::Visible(std::time::Instant::now(), painted));
        }
    }

    /// Navigates, recording the visit as `transition` (typed in the
    /// address bar, a bookmark, a reload).
    pub fn navigate_as(&mut self, url: &str, transition: browser_data::Transition) {
        self.recorder.expect(transition);
        self.navigate(url);
    }

    pub fn navigate(&self, url: &str) {
        if let Some(page) = self.page() {
            page.load_url(url);
        }
    }

    /// The engine's page, once created.
    pub fn page(&self) -> Option<PageHandle> {
        self.page.lock().unwrap().page.clone()
    }

    fn go_back(&mut self, _: &ClickEvent, _: &mut Window, _: &mut Context<Self>) {
        if let Some(page) = self.page() {
            page.go_back();
        }
    }

    fn go_forward(&mut self, _: &ClickEvent, _: &mut Window, _: &mut Context<Self>) {
        if let Some(page) = self.page() {
            page.go_forward();
        }
    }

    /// Switches ad blocking for the current site and reloads so it applies.
    fn toggle_ad_block(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        let url = self.page.lock().unwrap().url.clone();
        crate::ad_block::set_enabled_for(&url, !crate::ad_block::enabled_for(&url));
        if let Some(page) = self.page() {
            page.reload();
        }
        cx.notify();
    }

    /// The toolbar's reload button: reloads, or stops a load in progress
    /// (it shows a spinner then).
    fn reload(&mut self, _: &ClickEvent, _: &mut Window, _: &mut Context<Self>) {
        let loading = self.page.lock().unwrap().loading;
        if let Some(page) = self.page() {
            if loading { page.stop() } else { page.reload() }
        }
    }

    /// Places the page in `bounds` (window coordinates), creating it on first
    /// use. `this` is the pane's entity, which names its page in the floating
    /// panes' stack (`workspace::pane_layers`).
    fn layout_page(&mut self, bounds: Bounds<Pixels>, clip: Bounds<Pixels>, this: EntityId, window: &mut Window) {
        // The page spans the whole pane; the pane divider's grab area over
        // its left edge keeps the pointer through the surface's input insets
        // (`create_native_page`). Snap to whole points: the surface, the size
        // Chromium renders and the frame's top-left placement must agree
        // exactly, or a half-point difference flips between frames and the
        // page jumps by a pixel.
        let left = bounds.origin.x.round();
        let top = bounds.origin.y.round();
        let right = (bounds.origin.x + bounds.size.width).round();
        let bottom = (bounds.origin.y + bounds.size.height).round();
        let bounds = Bounds::new(point(left, top), size((right - left).max(px(0.)), (bottom - top).max(px(0.))));
        let visible = bounds.intersect(&clip);
        if self.surface.is_none() {
            if visible.is_empty() || !browser_engine::context_ready() {
                return;
            }
            match create_native_page(window, self.page.clone(), self.sink.clone()) {
                Ok(page) => {
                    self.sink.lock().unwrap().surface_view = page.surface_view;
                    crate::page_layers::page_created(window, this, page.surface.id());
                    self.stacked = Some(this);
                    self.surface = Some(page);
                    self.created = Some(std::time::Instant::now());
                }
                Err(error) => {
                    log::error!("cannot create the page surface: {error:#}");
                    return;
                }
            }
        }
        self.sync_reveal();
        let Some(native) = &self.surface else { return };
        let Ok(platform) = native.surface.platform_surface() else {
            return;
        };
        if visible.is_empty() {
            let _ = platform.set_visible(false);
            self.last_geometry = None;
            return;
        }
        if self.last_geometry == Some((bounds, clip)) {
            return;
        }
        let scale = window.scale_factor();
        let page_size = (f32::from(bounds.size.width).round() as i32, f32::from(bounds.size.height).round() as i32);
        let _ = platform.set_bounds(bounds.to_device_pixels(scale));
        let _ = platform.set_visible(self.revealed);
        crate::osr::flash::push(crate::osr::flash::Event::Visible(std::time::Instant::now(), self.revealed));
        let scale_changed = {
            let mut sink = self.sink.lock().unwrap();
            let changed = sink.scale != 0. && sink.scale != scale;
            sink.set_geometry(page_size, (f32::from(bounds.origin.x), f32::from(bounds.origin.y)), scale);
            changed
        };
        match self.page() {
            None => {
                let parent = platform::window_view(window);
                if browser_engine::create_page(parent, &self.initial_url, self.page.clone(), self.sink.clone()).is_none() {
                    log::error!("the browser engine did not create a page");
                }
            }
            Some(page) => {
                if scale_changed {
                    page.screen_info_changed();
                }
                if self.last_geometry.is_none_or(|(old, _)| old.size != bounds.size) {
                    page.resized();
                }
            }
        }
        self.last_geometry = Some((bounds, clip));
    }

    /// Tells the engine whether the page has keyboard focus, when that changes.
    /// Keys must reach GPUI's view, which hands the page its keys
    /// (`forward_key`): Chromium's own view, inside this page's surface, can
    /// make itself the window's first responder (its `MakeFirstResponder`
    /// goes through the view bridge), after which every key went straight
    /// to the page, past the app and Vim mode, with the badge still saying
    /// NORMAL (Macklin, November 3, 2026). Give the window back to GPUI's
    /// view when that happens.
    fn reclaim_key_view(&self, window: &Window) {
        #[cfg(target_os = "macos")]
        {
            use objc2::{msg_send, runtime::AnyObject};
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let Some(surface_view) = self.surface.as_ref().map(|s| s.surface_view as *mut AnyObject) else { return };
            let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
            let RawWindowHandle::AppKit(appkit) = handle.as_raw() else { return };
            let gpui_view = appkit.ns_view.as_ptr() as *mut AnyObject;
            // SAFETY: AppKit calls on the main thread; the views live while
            // the window and this page's surface do.
            unsafe {
                let ns_window: *mut AnyObject = msg_send![gpui_view, window];
                if ns_window.is_null() {
                    return;
                }
                let first: *mut AnyObject = msg_send![ns_window, firstResponder];
                if first.is_null() || first == gpui_view {
                    return;
                }
                let is_view: bool = msg_send![first, isKindOfClass: objc2::class!(NSView)];
                if !is_view {
                    return;
                }
                let inside: bool = msg_send![first, isDescendantOf: surface_view];
                if inside {
                    log::info!("page: took back the window's first responder from the page's view");
                    let _: bool = msg_send![ns_window, makeFirstResponder: gpui_view];
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = window;
    }

    /// For checks: makes a view inside the page's surface that accepts it the
    /// window's first responder, as Chromium's view does by itself; and
    /// whether GPUI's view has it.
    pub fn steal_first_responder_for_test(&self, window: &Window) -> Option<bool> {
        #[cfg(target_os = "macos")]
        unsafe {
            use objc2::{msg_send, runtime::AnyObject};
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let surface_view = self.surface.as_ref()?.surface_view as *mut AnyObject;
            let RawWindowHandle::AppKit(appkit) = HasWindowHandle::window_handle(window).ok()?.as_raw() else { return None };
            let ns_window: *mut AnyObject = msg_send![appkit.ns_view.as_ptr() as *mut AnyObject, window];
            let mut stack = vec![surface_view];
            while let Some(view) = stack.pop() {
                let accepts: bool = msg_send![view, acceptsFirstResponder];
                if accepts {
                    let made: bool = msg_send![ns_window, makeFirstResponder: view];
                    return Some(made);
                }
                let subviews: *mut AnyObject = msg_send![view, subviews];
                let count: usize = msg_send![subviews, count];
                for i in 0..count {
                    let child: *mut AnyObject = msg_send![subviews, objectAtIndex: i];
                    stack.push(child);
                }
            }
            Some(false)
        }
        #[cfg(not(target_os = "macos"))]
        None
    }

    /// For checks: whether GPUI's view is the window's first responder.
    pub fn gpui_has_first_responder_for_test(window: &Window) -> bool {
        #[cfg(target_os = "macos")]
        unsafe {
            use objc2::{msg_send, runtime::AnyObject};
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let Ok(handle) = HasWindowHandle::window_handle(window) else { return false };
            let RawWindowHandle::AppKit(appkit) = handle.as_raw() else { return false };
            let view = appkit.ns_view.as_ptr() as *mut AnyObject;
            let ns_window: *mut AnyObject = msg_send![view, window];
            let first: *mut AnyObject = msg_send![ns_window, firstResponder];
            first == view
        }
        #[cfg(not(target_os = "macos"))]
        true
    }

    fn sync_focus(&mut self, focused: bool) {
        if focused == self.page_focused {
            return;
        }
        if let Some(page) = self.page() {
            log::debug!("page focus: {focused}");
            page.set_focus(focused);
            self.page_focused = focused;
        }
    }

    fn show_next_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Answered (by the user's buttons) or withdrawn by the engine: the
        // gpui dialog showing it goes.
        if let Some(shown) = &self.shown_dialog {
            let withdrawn = shown.info.request.is_some_and(|id| self.page.lock().unwrap().withdrawn.contains(&id));
            if shown.answer.borrow().is_none() || withdrawn {
                if withdrawn && shown.answer.borrow_mut().take().is_some() {
                    window.close_dialog(cx);
                }
                self.shown_dialog = None;
            }
        }
        let dialog = {
            let mut state = self.page.lock().unwrap();
            if state.dialogs.is_empty() {
                return;
            }
            if window.has_active_dialog(cx) {
                // Try again once the open dialog closes.
                state.dirty = true;
                return;
            }
            state.dialogs.remove(0)
        };
        log::info!("showing page dialog in GPUI: {}", dialog.message);
        let answer = Rc::new(RefCell::new(Some(dialog)));
        let kind = answer.borrow().as_ref().unwrap().kind;
        let (message, origin, default_text) = {
            let dialog = answer.borrow();
            let dialog = dialog.as_ref().unwrap();
            (dialog.message.clone(), dialog.origin.clone(), dialog.default_text.clone())
        };
        let request = answer.borrow().as_ref().and_then(|dialog| dialog.request);
        self.shown_dialog = Some(ShownDialog {
            info: DialogInfo { kind, message: message.clone(), default_text: default_text.clone(), origin: origin.clone(), request },
            answer: answer.clone(),
        });
        let input = (kind == DialogKind::Prompt).then(|| cx.new(|cx| InputState::new(window, cx).default_value(default_text)));
        let (ok_answer, cancel_answer, close_answer) = (answer.clone(), answer.clone(), answer.clone());
        let (ok_input, body_input) = (input.clone(), input.clone());
        let mut question = ::ui::Confirm::new("page-dialog", format!("{} says", host_of(&origin)))
            .description(message)
            .on_cancel(move |_, _| {
                if let Some(dialog) = cancel_answer.borrow_mut().take() {
                    dialog.answer(false, None);
                }
            })
            .on_close(move |_, _| {
                if let Some(dialog) = close_answer.borrow_mut().take() {
                    dialog.answer(false, None);
                }
            });
        if let Some(input) = body_input {
            question = question.body(move |_, _| ::ui::TextField::new(&input).into_any_element());
        }
        if kind == DialogKind::Alert {
            question = question.alert();
        }
        ::ui::confirm(window, cx, question, move |_, cx| {
            let text = ok_input.as_ref().map(|input| input.read(cx).value().to_string());
            if let Some(dialog) = ok_answer.borrow_mut().take() {
                dialog.answer(true, text.as_deref());
            }
        });
    }
}

use std::{cell::RefCell, rc::Rc};

/// A JavaScript dialog the page waits on (alert, confirm, prompt), as the
/// app tools describe it (`app_tools::browser`).
#[derive(Clone, Debug)]
pub struct DialogInfo {
    pub kind: DialogKind,
    pub message: String,
    pub default_text: String,
    pub origin: String,
    request: Option<u64>,
}

impl DialogInfo {
    /// For the app crate's tests (`app_tools::browser::dialogs`).
    #[doc(hidden)]
    pub fn for_test(kind: DialogKind, message: &str, default_text: &str, origin: &str) -> DialogInfo {
        DialogInfo { kind, message: message.into(), default_text: default_text.into(), origin: origin.into(), request: None }
    }
}

/// The dialog a gpui dialog shows, and its one answer (taken by whichever
/// answers first: the dialog's buttons or `answer_dialog`).
struct ShownDialog {
    info: DialogInfo,
    answer: Rc<RefCell<Option<browser_engine::PendingDialog>>>,
}

impl BrowserPane {
    /// The dialog the page waits on: the one shown, else the first queued.
    pub fn pending_dialog(&self) -> Option<DialogInfo> {
        if let Some(shown) = self.shown_dialog.as_ref().filter(|shown| shown.answer.borrow().is_some()) {
            return Some(shown.info.clone());
        }
        let state = self.page.lock().unwrap();
        state.dialogs.first().map(|dialog| DialogInfo {
            kind: dialog.kind,
            message: dialog.message.clone(),
            default_text: dialog.default_text.clone(),
            origin: dialog.origin.clone(),
            request: dialog.request,
        })
    }

    /// Answers the dialog the page waits on as its buttons would (`text`:
    /// a prompt's answer, else its default), closing the gpui dialog that
    /// shows it; the dialog answered, if there was one.
    pub fn answer_dialog(&mut self, accept: bool, text: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> Option<DialogInfo> {
        let answer = |dialog: browser_engine::PendingDialog| {
            let text = (dialog.kind == DialogKind::Prompt && accept)
                .then(|| text.map(str::to_owned).unwrap_or_else(|| dialog.default_text.clone()));
            dialog.answer(accept, text.as_deref());
        };
        if let Some(shown) = self.shown_dialog.take() {
            let dialog = shown.answer.borrow_mut().take();
            if let Some(dialog) = dialog {
                answer(dialog);
                window.close_dialog(cx);
                self.page.lock().unwrap().dirty = true;
                cx.notify();
                return Some(shown.info);
            }
        }
        let dialog = {
            let mut state = self.page.lock().unwrap();
            if state.dialogs.is_empty() {
                return None;
            }
            state.dirty = true;
            state.dialogs.remove(0)
        };
        let info = DialogInfo {
            kind: dialog.kind,
            message: dialog.message.clone(),
            default_text: dialog.default_text.clone(),
            origin: dialog.origin.clone(),
            request: dialog.request,
        };
        answer(dialog);
        cx.notify();
        Some(info)
    }
}

fn create_native_page(window: &mut Window, page: SharedPage, sink: SharedSink) -> anyhow::Result<NativePage> {
    let composition = window.enable_window_composition()?;
    let surface = composition.create_native_surface()?;
    let handle = surface.platform_surface()?.platform_handle()?;
    let surface_view = *handle.downcast::<usize>().map_err(|_| anyhow::anyhow!("native surface is not a platform view"))?;
    anyhow::ensure!(surface_view != 0, "native surface has no view");
    // The pane divider's grab area straddles the pane's left edge: there
    // the pointer stays with GPUI, though the page draws beneath it.
    composition.set_input_insets(surface.id(), [f32::from(DIVIDER_CLEARANCE), 0., 0., 0.])?;
    // The cursor over the page is the page's: GPUI's hit test stops at the
    // native surface, so no GPUI element behind it can set it.
    let cursor = composition.cursor_cell(surface.id())?;
    {
        let mut state = page.lock().unwrap();
        *cursor.lock().unwrap() = state.cursor;
        state.cursor_cell = Some(cursor);
    }
    // Pointer input over the page goes to Chromium; GPUI capture still runs first.
    composition.on_input(surface.id(), move |input| {
        forward_pointer(input, &page, &sink);
        DispatchEventResult { propagate: false, default_prevented: true }
    })?;
    Ok(NativePage { surface, surface_view })
}

/// Tells Chromium about releases it never got for presses on the page (see
/// the listeners in the page element's paint), so a text selection or drag
/// in the page ends. The window's composition ends its own capture the same
/// way (`release_stale_capture` in vendor/gpui-fast).
fn release_lost_presses(page: &SharedPage, sink: &SharedSink, position: Point<Pixels>) {
    let (buttons, handle) = {
        let mut page = page.lock().unwrap();
        (std::mem::take(&mut page.pointer_down), page.page.clone())
    };
    let Some(handle) = handle.filter(|_| !buttons.is_empty()) else { return };
    log::info!("page: releasing lost presses {buttons:?}");
    let origin = sink.lock().unwrap().view_origin;
    for button in buttons {
        handle.send_mouse(&MouseInput {
            kind: MouseKind::Up,
            x: f32::from(position.x) - origin.0,
            y: f32::from(position.y) - origin.1,
            button,
            pressed: None,
            click_count: 1,
            modifiers: Modifiers::default(),
        });
    }
}

/// Sends a GPUI pointer event over the page to Chromium, in page coordinates.
fn forward_pointer(input: &PlatformInput, page: &SharedPage, sink: &SharedSink) {
    let Some(handle) = page.lock().unwrap().page.clone() else {
        return;
    };
    let origin = sink.lock().unwrap().view_origin;
    let mouse = |kind, position: Point<Pixels>, button, pressed, click_count, modifiers: &Modifiers| MouseInput {
        kind,
        x: f32::from(position.x) - origin.0,
        y: f32::from(position.y) - origin.1,
        button,
        pressed,
        click_count,
        modifiers: *modifiers,
    };
    match input {
        PlatformInput::MouseMove(move_event) => {
            {
                let mut page = page.lock().unwrap();
                page.pointer_inside = true;
                page.pointer_at = Some((f32::from(move_event.position.x) - origin.0, f32::from(move_event.position.y) - origin.1));
            }
            handle.send_mouse(&mouse(
                MouseKind::Move,
                move_event.position,
                move_event.pressed_button.unwrap_or(MouseButton::Left),
                move_event.pressed_button,
                0,
                &move_event.modifiers,
            ));
        }
        PlatformInput::MouseExited(exit) => {
            page.lock().unwrap().pointer_inside = false;
            handle.send_mouse(&mouse(MouseKind::Leave, exit.position, MouseButton::Left, None, 0, &exit.modifiers));
        }
        PlatformInput::MouseDown(down) => {
            log::debug!("page mouse down at {:?}", down.position);
            {
                let mut page = page.lock().unwrap();
                if !page.pointer_down.contains(&down.button) {
                    page.pointer_down.push(down.button);
                }
            }
            handle.send_mouse(&mouse(MouseKind::Down, down.position, down.button, None, down.click_count, &down.modifiers));
        }
        PlatformInput::MouseUp(up) => {
            {
                // As the composition counts: one press ends with any release.
                let mut page = page.lock().unwrap();
                if page.pointer_down.len() <= 1 {
                    page.pointer_down.clear();
                } else {
                    page.pointer_down.retain(|button| *button != up.button);
                }
            }
            handle.send_mouse(&mouse(MouseKind::Up, up.position, up.button, None, up.click_count, &up.modifiers));
        }
        PlatformInput::ScrollWheel(wheel) => {
            let delta = wheel.delta.pixel_delta(px(20.));
            let precise = matches!(wheel.delta, ScrollDelta::Pixels(_));
            // AppKit's own phases while it delivers this scroll (they're
            // blink's values too); else from gpui's touch phase.
            #[cfg(target_os = "macos")]
            let phases = platform::current_scroll_phases();
            #[cfg(not(target_os = "macos"))]
            let phases = None;
            let (phase, momentum_phase) = phases.unwrap_or(match wheel.touch_phase {
                TouchPhase::Started => (1, 0),
                TouchPhase::Ended => (8, 0),
                _ => (if precise { 4 } else { 0 }, 0),
            });
            handle.send_wheel(&WheelInput {
                x: f32::from(wheel.position.x) - origin.0,
                y: f32::from(wheel.position.y) - origin.1,
                delta_x: f32::from(delta.x),
                delta_y: f32::from(delta.y),
                precise,
                phase,
                momentum_phase,
                modifiers: wheel.modifiers,
            });
        }
        PlatformInput::Pinch(pinch) => {
            // Begun at its first change (AppKit's may-begin and began both
            // arrive as Started), so every begin the page hears ends.
            let pinch_input = |phase, scale| PinchInput {
                x: f32::from(pinch.position.x) - origin.0,
                y: f32::from(pinch.position.y) - origin.1,
                phase,
                scale,
                modifiers: pinch.modifiers,
            };
            let mut page = page.lock().unwrap();
            match pinch.phase {
                TouchPhase::Moved if pinch.delta != 0. => {
                    if !std::mem::replace(&mut page.pinching, true) {
                        handle.send_pinch(&pinch_input(PinchPhase::Begin, 1.));
                    }
                    handle.send_pinch(&pinch_input(PinchPhase::Update, 1. + pinch.delta));
                }
                TouchPhase::Ended if std::mem::take(&mut page.pinching) => handle.send_pinch(&pinch_input(PinchPhase::End, 1.)),
                _ => {}
            }
        }
        _ => {}
    }
}

/// Width of the column beside the page where GPUI draws its scrollbar,
/// while the page scrolls.
const SCROLLBAR_WIDTH: Pixels = px(12.);

/// How long a page must have scrolled before its scrollbar's column shows,
/// and must have stopped scrolling before it goes (`settle_scrollbar_column`).
const SCROLLBAR_SHOW_AFTER: std::time::Duration = std::time::Duration::from_millis(150);
const SCROLLBAR_HIDE_AFTER: std::time::Duration = std::time::Duration::from_millis(1000);

/// Half the pane divider's grab area (the workspace's 4 pt sash, centred on
/// the pane's edge): the page's input inset at its left edge.
pub const DIVIDER_CLEARANCE: Pixels = px(2.);

pub fn normalize_url(text: &str) -> String {
    let text = text.trim();
    if text.contains("://") || text.starts_with("about:") || text.starts_with("data:") {
        text.to_string()
    } else if text.contains('.') && !text.contains(' ') {
        format!("https://{text}")
    } else {
        // The chosen search engine (Settings → Web pages; Google unless set).
        crate::browsing::settings::search_url(text)
    }
}

fn host_of(url: &str) -> String {
    url.split("://").nth(1).and_then(|rest| rest.split('/').next()).unwrap_or(url).to_string()
}

impl BrowserPane {
    /// Whether the page reported content, whether it shows, and whether a
    /// frame has arrived; for verification runs.
    pub fn reveal_state_for_test(&self) -> (bool, bool, bool) {
        (self.page.lock().unwrap().painted, self.revealed, self.sink.lock().unwrap().shown_frame.is_some())
    }

    /// The page's bounds in window coordinates, once laid out (for checks).
    pub fn page_bounds_for_test(&self) -> Option<Bounds<Pixels>> {
        self.last_geometry.map(|(bounds, _)| bounds)
    }

    /// The frame on screen, as BGRA rows at full resolution (for checks).
    pub fn frame_pixels_for_test(&self) -> Option<(Vec<u8>, usize, usize)> {
        self.sink.lock().unwrap().snapshot(1)
    }

    /// Whether the scrollbar's column shows beside the page (for checks).
    pub fn scrollbar_column_for_test(&self) -> bool {
        self.scrollbar_column
    }

    /// The page background as last drawn (sampled from its frame), for
    /// verification runs.
    pub fn page_background_for_test(&self) -> Option<[u8; 3]> {
        self.sink.lock().unwrap().background()
    }

    /// Opens or closes the dark-mode popover; for verification runs.
    pub fn set_dark_popover_for_test(&mut self, open: bool, cx: &mut Context<Self>) {
        self.dark_open = open;
        cx.notify();
    }

    /// The dark-mode popover's panel; for verification runs.
    pub fn dark_panel_for_test(&self) -> Entity<crate::dark_mode_popover::DarkModePanel> {
        self.dark_panel.clone()
    }

    /// The toolbar's ⋯ button, once laid out (window coordinates); for
    /// verification runs.
    pub fn more_button_for_test(&self) -> Option<Bounds<Pixels>> {
        self.more_bounds.get()
    }

    /// Whether the page is in Zen mode, and how much of its toolbar shows;
    /// for verification runs.
    pub fn zen_for_test(&self) -> (bool, f32) {
        (self.zen, self.chrome)
    }

    /// The page's own focus handle, which sends keys to Chromium; for
    /// verification runs.
    pub fn page_focus_for_test(&self) -> FocusHandle {
        self.page_focus.clone()
    }
}

impl Focusable for BrowserPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for BrowserPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Hints are the page's: they go when focus leaves it. (gpui's on_blur
        // never fires for the page's handle, which isn't in the element tree;
        // a focus change redraws the window, so this runs then.)
        self.drop_unfocused_hints(window);
        let (url, loading, can_back, can_forward, blocked, dark_status) = {
            let state = self.page.lock().unwrap();
            (state.url.clone(), state.loading, state.can_go_back, state.can_go_forward, state.blocked, state.dark)
        };
        let dark = crate::dark_mode::active(&url, dark_status);
        let dark_detected = !dark && crate::dark_mode::settings().enabled && crate::dark_mode::own_dark_theme(&url, dark_status);
        let blocking = crate::ad_block::enabled_for(&url);
        let scrollbar = (self.scrollbar_column && !self.zen).then(|| self.render_scrollbar(cx));
        // Keep the address bar in step with navigation unless the user is typing in it.
        if !self.address.read(cx).focus_handle(cx).is_focused(window) && self.address.read(cx).value().as_ref() != url && !url.is_empty() {
            self.address.update(cx, |input, cx| input.set_value(url.clone(), window, cx));
        }

        let entity = cx.entity();
        // The address field's bounds place its suggestions (`browsing::address`).
        let field_bounds = self.suggestions.field_bounds.clone();
        let starred = self.bookmarked.as_ref().is_some_and(|(shown, bookmarked)| *shown == url && *bookmarked);
        let accent = ::ui::colors(cx).accent;
        let muted = ::ui::colors(cx).muted_foreground;
        // Zen mode slides the toolbar up out of the pane, clipped (`chrome`),
        // and leaves it out once it has gone.
        let (chrome, toolbar_height) = (self.chrome, self.toolbar_height.clone());
        let hidden = toolbar_height.get() * (1. - chrome);
        let more_bounds = self.more_bounds.clone();
        // The session's downloads, once there are any (`downloads`).
        let downloads_button = {
            let downloads = browser_engine::downloads();
            (!downloads.is_empty()).then(|| {
                let attention = self.downloads_panel.read(cx).attention(&downloads);
                let percent = downloads::running_percent(&downloads);
                let panel = self.downloads_panel.clone();
                let pane = entity.clone();
                Popover::new("downloads")
                    .anchor(Anchor::TopRight)
                    .open(self.downloads_open)
                    .on_open_change(move |open, _, cx| {
                        pane.update(cx, |pane, cx| {
                            pane.downloads_open = *open;
                            if *open {
                                pane.downloads_panel.update(cx, |panel, _| panel.mark_seen());
                            }
                            cx.notify();
                        });
                    })
                    .trigger(
                        ::ui::Button::new("downloads-button")
                            .leading(::ui::Icon::new("download").when(attention, |icon| icon.color(accent)))
                            .quiet()
                            .small()
                            .when_some(percent, |button, percent| button.label(format!("{percent}%")))
                            .tooltip("Downloads"),
                    )
                    .content(move |_, _, _| panel.clone())
            })
        };
        // Bookmark the page (⌘D), or edit its bookmark (`browsing::star`),
        // at the end of the address field, as browsers place it.
        let star = {
            let editor = self.star_editor.clone();
            let pane = entity.clone();
            Popover::new("bookmark-star")
                .anchor(Anchor::TopRight)
                .open(self.star_open)
                .on_open_change(move |open, window, cx| {
                    pane.update(cx, |pane, cx| pane.star_open_changed(*open, window, cx));
                })
                .trigger(
                    ::ui::Button::new("bookmark-star-button")
                        .leading(if starred { ::ui::Icon::filled("star").color(accent) } else { ::ui::Icon::new("star") })
                        .quiet()
                        .xsmall()
                        .tooltip_with(crate::keymap::tip(
                            ::ui::Tip::new(if starred { "Edit this bookmark" } else { "Bookmark this page" }),
                            "browser::Bookmark",
                            cx,
                        )),
                )
                .content(move |_, _, _| editor.clone())
        };
        // Vim mode: a page field or passthrough takes typed keys (`vim`).
        // `PageField` in both modes while a field in the page has focus
        // (Chromium's text input state), so ⌘← ⌘→ stay the field's then.
        let field = self.page.lock().unwrap().editable;
        let root =
            v_flex().track_focus(&self.focus_handle).key_context(match (crate::vim_mode::enabled(cx) && self.vim_takes_text(), field) {
                (true, _) => "BrowserPane VimText PageField",
                (false, true) => "BrowserPane PageField",
                (false, false) => "BrowserPane",
            });
        self.vim_listeners(root, cx)
            .on_action(cx.listener(|this, _: &crate::browsing::BookmarkPage, window, cx| this.star(window, cx)))
            .on_action(cx.listener(|this, _: &PageTab, window, cx| this.page_tab(false, window, cx)))
            .on_action(cx.listener(|this, _: &PageBacktab, window, cx| this.page_tab(true, window, cx)))
            .on_action(cx.listener(|this, _: &SavePage, _, cx| this.save_page(cx)))
            .on_action(cx.listener(|this, _: &FocusAddressBar, window, cx| this.focus_address_bar(window, cx)))
            .on_action(cx.listener(|this, _: &Back, _, _| this.history(-1)))
            .on_action(cx.listener(|this, _: &Forward, _, _| this.history(1)))
            .on_action(cx.listener(|this, _: &Reload, _, _| this.reload_page()))
            .on_action(cx.listener(|this, _: &HardReload, _, _| {
                if let Some(page) = this.page() {
                    page.hard_reload();
                }
            }))
            .on_action(cx.listener(|this, _: &StopLoading, _, _| {
                if let Some(page) = this.page() {
                    page.stop();
                }
            }))
            .on_action(cx.listener(|this, _: &MarkArea, window, cx| this.toggle_annotation(window, cx)))
            .on_action(cx.listener(|this, _: &CapturePageToChat, _, cx| this.capture_page_to_chat(cx)))
            .on_action(cx.listener(|this, _: &FindInPage, window, cx| this.open_find(window, cx)))
            .on_action(cx.listener(|this, _: &FindNextInPage, _, cx| this.find_again(true, cx)))
            .on_action(cx.listener(|this, _: &FindPreviousInPage, _, cx| this.find_again(false, cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, _| this.zoom_page(Some(true))))
            .on_action(cx.listener(|this, _: &ZoomOut, _, _| this.zoom_page(Some(false))))
            .on_action(cx.listener(|this, _: &ResetZoom, _, _| this.zoom_page(None)))
            .size_full()
            .when(chrome > 0., |pane| {
                pane.child(
                    div().flex_none().overflow_hidden().when(chrome < 1., |clip| clip.h(px(toolbar_height.get() - hidden))).child(
                        h_flex()
                            .when(chrome < 1., |toolbar| toolbar.mt(px(-hidden)))
                            .gap_1()
                            .p_1()
                            .items_center()
                            .relative()
                            .border_b_1()
                            .border_color(::ui::colors(cx).border)
                            .when(loading, |toolbar| toolbar.child(loading_strip(accent)))
                            .when(chrome >= 1., |toolbar| {
                                toolbar.child(
                                    canvas(move |bounds, _, _| toolbar_height.set(f32::from(bounds.size.height)), |_, _, _, _| {})
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .size_full(),
                                )
                            })
                            .child(
                                // The note header's metrics (`.note-navigation`, `.editor-actions`):
                                // the Electron app has no browser pane to measure.
                                ::ui::Button::new("back")
                                    .icon("chevron-left")
                                    .quiet()
                                    .small()
                                    .disabled(!can_back)
                                    .tooltip_with(crate::keymap::tip(::ui::Tip::new("Back"), "browser::Back", cx))
                                    .on_click(cx.listener(Self::go_back)),
                            )
                            .child(
                                ::ui::Button::new("forward")
                                    .icon("chevron-right")
                                    .quiet()
                                    .small()
                                    .disabled(!can_forward)
                                    .tooltip_with(crate::keymap::tip(::ui::Tip::new("Forward"), "browser::Forward", cx))
                                    .on_click(cx.listener(Self::go_forward)),
                            )
                            .child(
                                // A spinner while the page loads; a click then stops it.
                                ::ui::Button::new("reload")
                                    .icon("rotate-cw")
                                    .busy(loading)
                                    .quiet()
                                    .small()
                                    .tooltip_with(if loading {
                                        crate::keymap::tip(::ui::Tip::new("Stop loading"), "browser::Stop", cx)
                                    } else {
                                        crate::keymap::tip(::ui::Tip::new("Reload"), "browser::Reload", cx)
                                    })
                                    .on_click(cx.listener(Self::reload)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .mx_1()
                                    .capture_action(cx.listener(|this, _: &gpui_kit::component::input::MoveDown, window, cx| {
                                        if this.move_suggestion(1, window, cx) {
                                            cx.stop_propagation();
                                        }
                                    }))
                                    .capture_action(cx.listener(|this, _: &gpui_kit::component::input::MoveUp, window, cx| {
                                        if this.move_suggestion(-1, window, cx) {
                                            cx.stop_propagation();
                                        }
                                    }))
                                    .capture_action(cx.listener(|this, _: &gpui_kit::component::input::Escape, window, cx| {
                                        if !this.dismiss_suggestions(window, cx) {
                                            this.leave_address_bar(window, cx);
                                        }
                                        cx.stop_propagation();
                                    }))
                                    .child(
                                        ::ui::TextField::new(&self.address)
                                            .small()
                                            .filled()
                                            .leading(
                                                ::ui::Icon::new(if url.starts_with("https://") { "lock" } else { "globe" })
                                                    .size(::ui::IconSize::Xs)
                                                    .color(muted),
                                            )
                                            .trailing(star),
                                    )
                                    .child(
                                        canvas(move |bounds, _, _| field_bounds.set(Some(bounds)), |_, _, _, _| {})
                                            .absolute()
                                            .top_0()
                                            .left_0()
                                            .size_full(),
                                    ),
                            )
                            .child({
                                // Mark an area of the page for the chat (`annotate`).
                                let marking = self.annotating();
                                ::ui::Button::new("annotate-page")
                                    .leading(::ui::Icon::new("square-dashed-mouse-pointer").when(marking, |icon| icon.color(accent)))
                                    .quiet()
                                    .small()
                                    .tooltip(if marking { "Cancel marking" } else { "Mark an area for the chat or a note" })
                                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.toggle_annotation(window, cx)))
                            })
                            .child({
                                // Save page (⌘⇧S): the page as a note (`save_page`).
                                let (icon, tip) = self.save_button_state(&url);
                                let saved = icon == "file-check";
                                ::ui::Button::new("save-page")
                                    .leading(::ui::Icon::new(icon).when(saved, |icon| icon.color(accent)))
                                    .quiet()
                                    .small()
                                    .tooltip_with(crate::keymap::tip(::ui::Tip::new(tip), "browser::SavePage", cx))
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.save_page(cx)))
                            })
                            .child(
                                ::ui::Button::new("ad-block")
                                    .icon(if blocking { "shield-check" } else { "shield-off" })
                                    .quiet()
                                    .small()
                                    .when(blocking && blocked > 0, |button| button.label(blocked.to_string()))
                                    .tooltip(if blocking {
                                        "Ads and trackers blocked on this page. Click to allow them on this site."
                                    } else {
                                        "Ad blocking is off for this site. Click to turn it on."
                                    })
                                    .on_click(cx.listener(Self::toggle_ad_block)),
                            )
                            .child({
                                // Dark mode for web pages (`dark_mode_popover`).
                                let panel = self.dark_panel.clone();
                                let pane = entity.clone();
                                Popover::new("dark-mode")
                                    .anchor(Anchor::TopRight)
                                    .open(self.dark_open)
                                    .on_open_change(move |open, _, cx| {
                                        pane.update(cx, |pane, cx| {
                                            pane.dark_open = *open;
                                            cx.notify();
                                        });
                                    })
                                    .trigger(
                                        ::ui::Button::new("dark-mode-button")
                                            .icon(if dark {
                                                "moon"
                                            } else if dark_detected {
                                                "sun-moon"
                                            } else {
                                                "sun"
                                            })
                                            .quiet()
                                            .small()
                                            .tooltip(if dark {
                                                "Dark mode is on for this page"
                                            } else if dark_detected {
                                                "This page has its own dark theme"
                                            } else {
                                                "Dark mode is off for this page"
                                            }),
                                    )
                                    .content(move |_, _, _| panel.clone())
                            })
                            .children(downloads_button)
                            .child(
                                div()
                                    .relative()
                                    .child(::ui::Button::new("more").icon("ellipsis").quiet().small().dropdown_menu_with_anchor(
                                        Anchor::TopRight,
                                        {
                                            let pane = entity.clone();
                                            // The page, Zen mode, then the browser's
                                            // history and bookmarks, as a browser's ⋯
                                            // holds them (the toolbar has the rest).
                                            move |menu, _, _| {
                                                let reload = pane.clone();
                                                menu.item(PopupMenuItem::new("Reload").icon(::ui::menu::icon("rotate-cw")).on_click(
                                                    move |_, _, cx| {
                                                        if let Some(page) = reload.read(cx).page() {
                                                            page.reload();
                                                        }
                                                    },
                                                ))
                                                .item(PopupMenuItem::new("Save page as note").icon(::ui::menu::icon("file-down")).on_click(
                                                    {
                                                        let pane = pane.clone();
                                                        move |_, _, cx| pane.update(cx, |pane, cx| pane.save_page(cx))
                                                    },
                                                ))
                                                .item(
                                                    PopupMenuItem::new("Mark area")
                                                        .icon(::ui::menu::icon("square-dashed-mouse-pointer"))
                                                        .on_click({
                                                            let pane = pane.clone();
                                                            move |_, window, cx| {
                                                                pane.update(cx, |pane, cx| pane.toggle_annotation(window, cx))
                                                            }
                                                        }),
                                                )
                                                .menu_with_icon(
                                                    "Zen mode",
                                                    ::ui::menu::icon("fullscreen"),
                                                    Box::new(crate::host::ToggleZenMode),
                                                )
                                                .separator()
                                                .menu_with_icon(
                                                    "History",
                                                    ::ui::menu::icon("clock-fading"),
                                                    Box::new(crate::browsing::ShowHistory),
                                                )
                                                .menu_with_icon(
                                                    "Web bookmarks",
                                                    ::ui::menu::icon("bookmark"),
                                                    Box::new(crate::browsing::ShowBookmarks),
                                                )
                                            }
                                        },
                                    ))
                                    .child(
                                        canvas(move |bounds, _, _| more_bounds.set(Some(bounds)), |_, _, _, _| {})
                                            .absolute()
                                            .top_0()
                                            .left_0()
                                            .size_full(),
                                    ),
                            ),
                    ),
                )
            })
            // Which chat may act in the tab, if any (`agent_control`).
            .children(crate::host::agent_strip(cx.entity_id(), None, false, cx))
            .children(self.render_find(cx))
            .child(match self.render_cover(cx) {
                // A PDF the page opened, or the crashed page, over the page.
                Some(cover) => h_flex().flex_1().size_full().child(div().flex_1().h_full().child(cover)),
                None => h_flex()
                    .flex_1()
                    .size_full()
                    .child(div().relative().flex_1().h_full().child(PageElement { pane: entity }).children(self.render_annotation(cx)))
                    .children(scrollbar),
            })
            .children(self.render_suggestions(cx))
            .children(self.render_hints(cx))
            .when_some(self.page_menu.as_ref(), |pane, menu| {
                // Over the page, as gpui's other menus are.
                pane.child(
                    deferred(anchored().position(menu.position).snap_to_window_with_margin(px(8.)).child(menu.menu.clone()))
                        .with_priority(1),
                )
            })
    }
}

/// A load in progress, along the toolbar's bottom edge: a short accent
/// segment sweeping across (the engine reports no progress fraction).
fn loading_strip(accent: Hsla) -> impl IntoElement {
    div().absolute().left_0().right_0().bottom(px(-1.)).h(px(2.)).overflow_hidden().child(
        div().absolute().top_0().h_full().w(relative(0.3)).rounded_full().bg(accent).with_animation(
            "page-loading",
            Animation::new(std::time::Duration::from_millis(1200)).repeat().with_easing(ease_in_out),
            |bar, t| bar.left(relative(-0.3 + 1.3 * t)),
        ),
    )
}

impl BrowserPane {
    /// The pane's scrollbar, drawn by GPUI in a strip reserved beside the page
    /// (the page's own scrollbars are hidden by `SCROLL_SCRIPT`). It moves with
    /// the pane on the same frame, so resizing doesn't make it jump.
    fn render_scrollbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let metrics = self.page.lock().unwrap().scroll;
        let track = self.last_geometry.map(|(bounds, _)| bounds.size.height).unwrap_or(px(0.));
        let thumb = metrics.and_then(|metrics| thumb_geometry(metrics, track));
        div()
            .id("page-scrollbar")
            .w(SCROLLBAR_WIDTH)
            .h_full()
            .relative()
            .bg(cx.theme().background)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    // Read the position now: the page may have scrolled since
                    // the strip was last drawn.
                    let Some(metrics) = this.page.lock().unwrap().scroll else {
                        return;
                    };
                    let Some((bounds, _)) = this.last_geometry else {
                        return;
                    };
                    let Some((top, height)) = thumb_geometry(metrics, bounds.size.height) else {
                        return;
                    };
                    let origin = bounds.origin.y;
                    let y = event.position.y - origin;
                    if y >= top && y <= top + height {
                        this.thumb_drag = Some((event.position.y, metrics.top));
                        cx.notify();
                    } else {
                        // Page up or down, like a native scrollbar's track.
                        let direction = if y < top { -1. } else { 1. };
                        this.run_script(&format!("window.scrollBy(0, {})", direction * metrics.viewport * 0.9));
                    }
                    cx.stop_propagation();
                }),
            )
            // While the thumb is dragged it follows the pointer anywhere in the
            // window until the button is released. The listeners are registered
            // every frame, so a drag needs no redraw before it starts following.
            .child({
                let pane = cx.entity();
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        let moved = pane.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture {
                                moved.update(cx, |this, cx| this.drag_thumb(event, cx));
                            }
                        });
                        let released = pane.clone();
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture {
                                released.update(cx, |this, cx| {
                                    if this.thumb_drag.take().is_some() {
                                        cx.notify();
                                    }
                                });
                            }
                        });
                    },
                )
                .absolute()
                .size_full()
            })
            .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _, _| {
                let delta = event.delta.pixel_delta(px(16.));
                this.run_script(&format!("window.scrollBy(0, {})", -f32::from(delta.y)));
            }))
            .when_some(thumb, |track, (top, height)| {
                track.child(
                    div()
                        .absolute()
                        .top(top)
                        .left(px(3.))
                        .w(SCROLLBAR_WIDTH - px(6.))
                        .h(height)
                        .rounded_full()
                        .bg(cx.theme().scrollbar_thumb),
                )
            })
    }

    /// Moves the page as the scrollbar thumb is dragged.
    fn drag_thumb(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some((start_y, start_top)) = self.thumb_drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.thumb_drag = None;
            cx.notify();
            return;
        }
        let Some(metrics) = self.page.lock().unwrap().scroll else {
            return;
        };
        let track = self.last_geometry.map(|(bounds, _)| bounds.size.height).unwrap_or(px(0.));
        let Some((_, height)) = thumb_geometry(metrics, track) else {
            return;
        };
        let travel = f64::from(f32::from(track - height)).max(1.);
        let range = (metrics.document - metrics.viewport).max(0.);
        let moved = f64::from(f32::from(event.position.y - start_y));
        let top = (start_top + moved * range / travel).clamp(0., range);
        self.set_scroll_top(top);
        cx.notify();
    }

    /// Scrolls the page, updating the thumb at once rather than after the page reports back.
    fn set_scroll_top(&mut self, top: f64) {
        if let Some(metrics) = self.page.lock().unwrap().scroll.as_mut() {
            metrics.top = top;
        }
        self.run_script(&format!("(document.scrollingElement || document.documentElement).scrollTop = {top}"));
    }
}

/// The thumb's top and height within a track of height `track`, if the page scrolls.
fn thumb_geometry(metrics: browser_engine::ScrollMetrics, track: Pixels) -> Option<(Pixels, Pixels)> {
    if metrics.document <= metrics.viewport + 1. || track <= px(0.) {
        return None;
    }
    let track_height = f64::from(f32::from(track));
    let height = (track_height * metrics.viewport / metrics.document).max(24.).min(track_height);
    let range = metrics.document - metrics.viewport;
    let top = (metrics.top / range).clamp(0., 1.) * (track_height - height);
    Some((px(top as f32), px(height as f32)))
}

impl BrowserPane {
    /// The x position of the pane divider to the page's left, in window
    /// coordinates, once the page has been laid out.
    pub fn divider_x(&self) -> Option<f32> {
        self.last_geometry.map(|(bounds, _)| f32::from(bounds.origin.x))
    }

    /// The page's last reported vertical scroll position.
    pub fn scroll_metrics(&self) -> Option<browser_engine::ScrollMetrics> {
        self.page.lock().unwrap().scroll
    }

    /// The scrollbar strip's x centre and the thumb's y centre, in window
    /// coordinates (for scripted checks).
    pub fn thumb_center(&self) -> Option<(f32, f32)> {
        let (bounds, _) = self.last_geometry?;
        let (top, height) = thumb_geometry(self.scroll_metrics()?, bounds.size.height)?;
        Some((f32::from(bounds.origin.x + bounds.size.width + SCROLLBAR_WIDTH / 2.), f32::from(bounds.origin.y + top + height / 2.)))
    }

    /// The page's top-left corner in window coordinates, once laid out.
    pub fn page_origin(&self) -> Option<(f32, f32)> {
        self.last_geometry.map(|(bounds, _)| (f32::from(bounds.origin.x), f32::from(bounds.origin.y)))
    }

    /// The page's shared state, for tests.
    pub fn page_state(&self) -> SharedPage {
        self.page.clone()
    }

    /// Whether a page has finished loading at least once.
    pub fn has_loaded_page(&self) -> bool {
        let state = self.page.lock().unwrap();
        state.page.is_some() && !state.loading && !state.title.is_empty()
    }

    pub fn run_script(&self, script: &str) {
        if let Some(page) = self.page() {
            page.run_script(script);
        }
    }

    /// Runs `script` in the main frame's isolated app world
    /// (`Page::evaluate`: the page's DOM, none of its scripts or globals)
    /// and gives its result as JSON, or why there is none: no page, an
    /// error in the script, or no answer within `timeout` (a renderer whose
    /// main thread is busy answers only when it frees up). The UI thread
    /// only sends it.
    pub fn evaluate(&self, script: &str, timeout: std::time::Duration, cx: &App) -> Task<Result<String, String>> {
        self.evaluate_in_frame(None, script, timeout, cx)
    }

    /// [`Self::evaluate`] in a frame of the page (`Page::frames`'s id;
    /// `None`: the main frame), in that frame's own isolated app world.
    pub fn evaluate_in_frame(
        &self,
        frame: Option<&str>,
        script: &str,
        timeout: std::time::Duration,
        cx: &App,
    ) -> Task<Result<String, String>> {
        let Some(page) = self.page() else { return Task::ready(Err("This tab has no page loaded.".into())) };
        let (send, receive) = futures::channel::oneshot::channel::<Result<String, String>>();
        let done: browser_engine::EvalDone = Box::new(move |result| drop(send.send(result)));
        match frame {
            Some(frame) => page.evaluate_in_frame(frame, script, done),
            None => page.evaluate(script, done),
        }
        let timer = cx.background_executor().timer(timeout);
        cx.background_spawn(async move {
            match futures::future::select(receive, timer).await {
                futures::future::Either::Left((answer, _)) => answer.unwrap_or_else(|_| Err("The page went away.".into())),
                futures::future::Either::Right(_) => {
                    Err(format!("The page didn’t answer within {} s: it is busy or has stopped responding.", timeout.as_secs()))
                }
            }
        })
    }

    /// The page as last drawn, BGRA rows at full resolution, and the
    /// display's scale (pixels per point); None before it has drawn.
    pub fn frame_pixels(&self) -> Option<(Vec<u8>, usize, usize, f32)> {
        let sink = self.sink.lock().unwrap();
        let scale = sink.scale.max(1.);
        sink.snapshot(1).map(|(bgra, width, height)| (bgra, width, height, scale))
    }

    /// Whether the page shows in the window now: laid out, and revealed
    /// once it painted.
    pub fn page_shown(&self) -> bool {
        self.revealed && self.last_geometry.is_some()
    }

    /// Whether the page takes real pointer and key input: it exists and has
    /// a size (it was shown, or started behind at its pane's size). The
    /// engine never hides the app's pages, so off-screen ones take it too.
    pub fn takes_real_input(&self) -> bool {
        let (width, height) = self.sink.lock().unwrap().view_size;
        self.page().is_some() && width > 0 && height > 0
    }
}

/// Lays out the native page under GPUI's layout and keeps input for it.
struct PageElement {
    pane: Entity<BrowserPane>,
}

impl IntoElement for PageElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for PageElement {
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
    ) -> (LayoutId, Self::RequestLayoutState) {
        let style = Style { size: Size::full(), flex_shrink: 1., ..Default::default() };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let clip = window.content_mask().bounds;
        // The page's focus handle belongs to this element, so key events reach
        // the listeners it registers while the page is focused.
        let page_focus = self.pane.read(cx).page_focus.clone();
        window.set_focus_handle(&page_focus, cx);
        // A frozen page keeps its size and its surface stays hidden.
        if self.pane.read(cx).frozen.is_none() {
            self.pane.update(cx, |pane, cx| pane.layout_page(bounds, clip, cx.entity_id(), window));
        }
        let visible = bounds.intersect(&clip);
        // The page covers this area; GPUI content below it must not take its input.
        (!visible.is_empty()).then(|| window.insert_hitbox(visible, HitboxBehavior::BlockMouse))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Until the engine has a page here, show a placeholder. Afterwards paint the
        // page's background beneath it (sampled from its last frame; white
        // before the first): while a resized page catches up, the area it
        // hasn't drawn yet shows this, as in Chromium.
        if self.pane.read(cx).page().is_none() {
            window.paint_quad(fill(bounds, cx.theme().muted));
        } else {
            // Before the page shows, the theme's surface.
            let pane = self.pane.read(cx);
            // The document's own background colour, as its script reports it,
            // never a frame pixel (a video at the page's edge would tint it).
            let background = pane.page.lock().unwrap().page_background.filter(|_| pane.revealed);
            let color = background
                .map_or(::ui::colors(cx).document, |[r, g, b]| gpui_kit::rgb((r as u32) << 16 | (g as u32) << 8 | b as u32).into());
            // A translucent pane's live page shows alone: a fill beneath it
            // would show through it twice.
            if !(pane.translucent && pane.revealed && pane.frozen.is_none()) {
                window.paint_quad(fill(bounds, color));
            }
            if let Some(Some((image, size))) = self.pane.read(cx).frozen.clone() {
                // Beyond the frozen frame, the theme's surface, never white;
                // growing into Zen mode, the page's own background, which it
                // fills once it lays out there.
                if !(pane.zen && background.is_some()) {
                    window.paint_quad(fill(bounds, ::ui::colors(cx).document));
                }
                // Pinned top-left at its own size, clipped to the page area.
                let _ = window.paint_image(bounds, Bounds::new(bounds.origin, size), Corners::default(), image, 0, false);
            }
        }
        let cursor = self.pane.read(cx).page.lock().unwrap().cursor;
        if let (Some(hitbox), Some(cursor)) = (hitbox.as_ref(), cursor) {
            window.set_cursor_style(cursor, hitbox);
            crate::osr::perf::cursor(&crate::osr::perf::CURSOR_PAINTED, cursor);
        }
        // A click on the page gives it keyboard focus; GPUI's own focus moves
        // elsewhere when other content is clicked.
        let page_focus = self.pane.read(cx).page_focus.clone();
        // A menu the page opened (a `<select>`'s list) takes gpui's focus for
        // its keys, but the page keeps its own, as with AppKit's menus;
        // losing it would make Chromium close the `<select>`.
        let focused = page_focus.is_focused(window) || self.pane.read(cx).page_menu.is_some();
        self.pane.update(cx, |pane, _| pane.sync_focus(focused));
        // The composition keeps the pointer on the page from a press until its
        // release. A release AppKit never delivered (Chromium starting a drag,
        // a menu taking the mouse, the window losing focus mid-press) would
        // leave every later click going to the page. A pointer moving with no
        // button held, or a button pressed again, means the release was lost:
        // tell Chromium (the composition drops its capture itself).
        let (stale, stale_sink) = (self.pane.read(cx).page.clone(), self.pane.read(cx).sink.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, _| {
            if phase == DispatchPhase::Capture && event.pressed_button.is_none() {
                release_lost_presses(&stale, &stale_sink, event.position);
            }
        });
        let (stale, stale_sink) = (self.pane.read(cx).page.clone(), self.pane.read(cx).sink.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, _, _| {
            if phase == DispatchPhase::Capture && stale.lock().unwrap().pointer_down.contains(&event.button) {
                release_lost_presses(&stale, &stale_sink, event.position);
            }
        });
        // Input methods: while a text field in the page has focus, gpui's
        // text input goes to the page (`EntityInputHandler` below).
        let ime = {
            let pane = self.pane.read(cx);
            pane.page().is_some_and(|page| page.supports_ime()) && pane.page.lock().unwrap().text_input
        };
        if ime {
            window.handle_input(&page_focus, ElementInputHandler::new(bounds, self.pane.clone()), cx);
        }
        let focus_on_click = page_focus.clone();
        let pressed = self.pane.downgrade();
        let this = self.pane.entity_id();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            // Not through a floating pane over the page (`workspace::pane_layers`).
            if phase == DispatchPhase::Capture && bounds.contains(&event.position) && !crate::page_layers::covers(this, event.position) {
                window.focus(&focus_on_click, cx);
                let _ = pressed.update(cx, |pane, cx| {
                    pane.vim_pressed(cx);
                    pane.page_pressed(event.position, cx);
                    cx.emit(BrowserPaneEvent::Pressed)
                });
            }
        });
        // The pointer coming onto the page (capture runs before the page
        // takes the move): only a change is told, nothing redraws.
        let entered = self.pane.downgrade();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase != DispatchPhase::Capture {
                return;
            }
            let over = bounds.contains(&event.position) && !crate::page_layers::covers(this, event.position);
            let _ = entered.update(cx, |pane, cx| {
                if pane.pointer_over != over {
                    pane.pointer_over = over;
                    if over && event.pressed_button.is_none() {
                        cx.emit(BrowserPaneEvent::PointerEntered);
                    }
                }
            });
        });
        // Keys go to Chromium while the page has focus. Registered every frame:
        // focusing the page by clicking doesn't repaint it.
        //
        // A release goes only after its press went: a key the app took (Vim
        // mode's Space leader, `f` hints, `j` scrolling) never reaches the
        // page, whose own release handlers would act on it (YouTube pauses
        // on Space's release; Macklin, November 3, 2026).
        let (pane, focus) = (self.pane.clone(), page_focus.clone());
        let pressed_keys = self.pane.read(cx).pressed_keys.clone();
        window.on_key_event(move |event: &KeyDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && focus.is_focused(window) {
                pressed_keys.borrow_mut().insert(event.keystroke.key.clone());
                pane.read(cx).forward_key(KeyPhase::Down, Some(&event.keystroke));
            }
        });
        let (pane, focus) = (self.pane.clone(), page_focus.clone());
        let pressed_keys = self.pane.read(cx).pressed_keys.clone();
        window.on_key_event(move |event: &KeyUpEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && focus.is_focused(window) && pressed_keys.borrow_mut().remove(&event.keystroke.key) {
                pane.read(cx).forward_key(KeyPhase::Up, Some(&event.keystroke));
            }
        });
        let (pane, focus) = (self.pane.clone(), page_focus);
        window.on_key_event(move |_: &ModifiersChangedEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && focus.is_focused(window) {
                pane.read(cx).forward_key(KeyPhase::Modifiers, None);
            }
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum KeyPhase {
    Down,
    Up,
    Modifiers,
}

actions!(
    browser_pane,
    [
        PageTab,
        PageBacktab,
        SavePage,
        FocusAddressBar,
        Back,
        Forward,
        Reload,
        HardReload,
        StopLoading,
        MarkArea,
        CapturePageToChat,
        FindInPage,
        FindNextInPage,
        FindPreviousInPage,
        ZoomIn,
        ZoomOut,
        ResetZoom
    ]
);

/// Chrome's zoom levels, which ⌘+ and ⌘− step through.
const ZOOM_LEVELS: [f64; 16] = [0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1., 1.1, 1.25, 1.5, 1.75, 2., 2.5, 3., 4.];

/// The level after `current` (`up`) or before it, from a factor a pinch may
/// have left between levels.
fn zoom_step(current: f64, up: bool) -> f64 {
    if up {
        ZOOM_LEVELS.iter().copied().find(|z| *z > current + 0.005).unwrap_or(ZOOM_LEVELS[ZOOM_LEVELS.len() - 1])
    } else {
        ZOOM_LEVELS.iter().rev().copied().find(|z| *z < current - 0.005).unwrap_or(ZOOM_LEVELS[0])
    }
}

/// The browser's own keys (docs/research/keymaps.md §5.5): the address
/// bar, history, reload, find in page and zoom.
impl BrowserPane {
    /// ⌘L: the address field, its text selected, as every browser does.
    fn focus_address_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.address.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        window.dispatch_action(Box::new(::ui::InputSelectAll), cx);
    }

    /// Back (`direction` < 0) or forward in the page's history.
    pub fn history(&mut self, direction: i32) {
        if let Some(page) = self.page() {
            if direction < 0 { page.go_back() } else { page.go_forward() }
        }
    }

    fn reload_page(&mut self) {
        if let Some(page) = self.page() {
            page.reload();
        }
    }

    fn zoom_page(&mut self, step: Option<bool>) {
        if let Some(page) = self.page() {
            page.set_zoom(match step {
                Some(up) => zoom_step(page.zoom(), up),
                None => 1.,
            });
        }
    }

    /// ⌘F: opens the find bar, or selects its text again.
    fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_none() {
            let pane = cx.entity().downgrade();
            let field = cx.new(|cx| {
                let changed = pane.clone();
                let mut field = ::ui::TextInput::new("Find in page", "", window, cx, move |text, _, cx| {
                    let _ = changed.update(cx, |pane, _| {
                        if let Some(page) = pane.page() {
                            if text.is_empty() { page.stop_finding() } else { page.find(&text, true, false) }
                        }
                    });
                });
                let keys = pane.clone();
                field.on_key(move |key, window, cx| {
                    keys.update(cx, |pane, cx| match key {
                        ::ui::InputKey::Enter { shift, .. } => {
                            pane.find_again(!shift, cx);
                            true
                        }
                        ::ui::InputKey::Escape => {
                            pane.close_find(window, cx);
                            true
                        }
                        _ => false,
                    })
                    .unwrap_or(false)
                });
                field
            });
            self.find = Some(field);
            cx.notify();
        }
        if let Some(field) = &self.find {
            ::ui::focus_input(field, window, cx);
            window.dispatch_action(Box::new(::ui::InputSelectAll), cx);
        }
    }

    /// ⌘G and ⇧⌘G (and ↵ ⇧↵ in the bar): the next or previous match.
    fn find_again(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(text) = self.find.as_ref().map(|f| f.read(cx).text(cx)) else { return };
        if let (Some(page), false) = (self.page(), text.is_empty()) {
            page.find(&text, forward, true);
        }
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.take().is_some() {
            if let Some(page) = self.page() {
                page.stop_finding();
            }
            window.focus(&self.page_focus, cx);
            cx.notify();
        }
    }

    /// The find bar, under the toolbar while it is open.
    fn render_find(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let field = self.find.clone()?;
        let c = ::ui::colors(cx);
        Some(
            h_flex()
                .flex_none()
                .gap_1()
                .p_1()
                .items_center()
                .border_b_1()
                .border_color(c.border)
                .child(div().flex_1().max_w(px(320.)).child(::ui::TextField::input(&field).small().leading_icon("search")))
                .child(
                    ::ui::Button::new("find-previous")
                        .icon("arrow-up")
                        .quiet()
                        .small()
                        .tooltip_with(crate::keymap::tip(::ui::Tip::new("Previous match"), "browser::FindPrevious", cx))
                        .on_click(cx.listener(|this, _, _, cx| this.find_again(false, cx))),
                )
                .child(
                    ::ui::Button::new("find-next")
                        .icon("arrow-down")
                        .quiet()
                        .small()
                        .tooltip_with(crate::keymap::tip(::ui::Tip::new("Next match"), "browser::FindNext", cx))
                        .on_click(cx.listener(|this, _, _, cx| this.find_again(true, cx))),
                )
                .child(
                    ::ui::Button::new("find-close")
                        .icon("x")
                        .quiet()
                        .small()
                        .tooltip_with(::ui::Tip::new("Close").shortcut("Esc"))
                        .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
                ),
        )
    }
}

impl BrowserPane {
    /// Tab to the focused page; elsewhere in the pane (its toolbar), the
    /// window's own Tab.
    fn page_tab(&mut self, shift: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.page_focus.is_focused(window) {
            cx.propagate();
            return;
        }
        if let Ok(keystroke) = Keystroke::parse(if shift { "shift-tab" } else { "tab" }) {
            self.forward_key(KeyPhase::Down, Some(&keystroke));
        }
    }

    /// Sends a key event to Chromium. Standard editing shortcuts go to the
    /// page's edit commands.
    fn forward_key(&self, phase: KeyPhase, keystroke: Option<&Keystroke>) {
        let Some(page) = self.page() else {
            return;
        };
        #[cfg(target_os = "macos")]
        {
            use browser_engine::{EditCommand, KeyKind, key_flags};
            let Some(mut input) = platform::key_input(phase, keystroke) else { return };
            // With an input method path to the page (`EntityInputHandler`),
            // printable text arrives through it: the key press inserts
            // nothing itself, and keys an input method is composing with
            // don't reach the page at all.
            let ime = page.supports_ime() && self.page.lock().unwrap().text_input;
            if ime && input.kind != KeyKind::FlagsChanged {
                if self.ime_marked.is_some() {
                    return;
                }
                let printable = input.character >= 0x20 && input.character != 0x7f && !(0xF700..=0xF8FF).contains(&input.character);
                input.no_char = printable && input.flags & (key_flags::COMMAND | key_flags::CONTROL) == 0;
            }
            if input.kind == KeyKind::Down && input.flags & key_flags::COMMAND != 0 {
                let shift = input.flags & key_flags::SHIFT != 0;
                let command = match char::from_u32(input.unmodified as u32).unwrap_or('\0') {
                    'c' => Some(EditCommand::Copy),
                    'x' => Some(EditCommand::Cut),
                    'v' => Some(EditCommand::Paste),
                    'a' => Some(EditCommand::SelectAll),
                    'z' if shift => Some(EditCommand::Redo),
                    'z' => Some(EditCommand::Undo),
                    _ => None,
                };
                if let Some(command) = command {
                    page.edit(command);
                    return;
                }
            }
            page.send_key(&input);
        }
    }

    /// Presses `keystroke` on the page as real key events, down then up
    /// (trusted, as a typed key is), whichever element has focus there;
    /// ⌘C, ⌘V and the like as the page's edit commands. For the app tools'
    /// `press_key`. Whether the key could be sent.
    pub fn press_keystroke(&self, keystroke: &Keystroke) -> bool {
        let Some(page) = self.page() else { return false };
        #[cfg(target_os = "macos")]
        {
            use browser_engine::{EditCommand, KeyKind, key_flags};
            let Some(down) = platform::keystroke_input(KeyPhase::Down, keystroke) else { return false };
            if down.flags & key_flags::COMMAND != 0 {
                let shift = down.flags & key_flags::SHIFT != 0;
                let command = match char::from_u32(down.unmodified as u32).unwrap_or('\0') {
                    'c' => Some(EditCommand::Copy),
                    'x' => Some(EditCommand::Cut),
                    'v' => Some(EditCommand::Paste),
                    'a' => Some(EditCommand::SelectAll),
                    'z' if shift => Some(EditCommand::Redo),
                    'z' => Some(EditCommand::Undo),
                    _ => None,
                };
                if let Some(command) = command {
                    page.edit(command);
                    return true;
                }
            }
            page.send_key(&down);
            page.send_key(&browser_engine::KeyInput { kind: KeyKind::Up, ..down });
            true
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (page, keystroke);
            false
        }
    }

    /// Types one character as the keyboard does: its key goes down
    /// (inserting nothing itself), the character arrives as typed text,
    /// the key comes up, as typing through the input method path sends it
    /// (`forward_key`). A character without a key (`keystroke` None, or
    /// one the layout lacks: é, emoji) arrives as typed text alone. For
    /// the app tools' typing (`app_tools/browser/human.rs`).
    pub fn type_character(&self, keystroke: Option<&Keystroke>, character: char) {
        let Some(page) = self.page() else { return };
        #[cfg(target_os = "macos")]
        {
            use browser_engine::KeyKind;
            if let Some(mut down) = keystroke.and_then(|k| platform::keystroke_input(KeyPhase::Down, k)) {
                down.no_char = true;
                page.send_key(&down);
                page.send_text(&character.to_string());
                page.send_key(&browser_engine::KeyInput { kind: KeyKind::Up, ..down });
                return;
            }
        }
        let _ = keystroke;
        page.send_text(&character.to_string());
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use crate::browser_engine::{KeyInput, KeyKind, key_flags};
    use objc2::{msg_send, runtime::AnyObject};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    /// GPUI's `NSView` for the window, the parent the engine uses for screen and menus.
    pub fn window_view(window: &gpui_kit::Window) -> *mut std::ffi::c_void {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return std::ptr::null_mut();
        };
        match handle.as_raw() {
            RawWindowHandle::AppKit(appkit) => appkit.ns_view.as_ptr(),
            _ => std::ptr::null_mut(),
        }
    }

    const NS_KEY_DOWN: usize = 10;
    const NS_KEY_UP: usize = 11;
    const NS_FLAGS_CHANGED: usize = 12;
    const NS_SCROLL_WHEEL: usize = 22;

    /// An `NSString`'s text, if any.
    unsafe fn string(text: *mut AnyObject) -> String {
        if text.is_null() {
            return String::new();
        }
        unsafe {
            let utf8: *const std::ffi::c_char = msg_send![text, UTF8String];
            if utf8.is_null() { String::new() } else { std::ffi::CStr::from_ptr(utf8).to_string_lossy().into_owned() }
        }
    }

    /// AppKit's current event, if it is a key event (the normal case: GPUI
    /// dispatches while AppKit delivers it).
    unsafe fn current_key_event() -> Option<KeyInput> {
        unsafe {
            let app: *mut AnyObject = msg_send![objc2::class!(NSApplication), sharedApplication];
            let event: *mut AnyObject = msg_send![app, currentEvent];
            if event.is_null() {
                return None;
            }
            let kind: usize = msg_send![event, type];
            let kind = match kind {
                NS_KEY_DOWN => KeyKind::Down,
                NS_KEY_UP => KeyKind::Up,
                NS_FLAGS_CHANGED => KeyKind::FlagsChanged,
                _ => return None,
            };
            let (text, unmodified_text) = if kind == KeyKind::FlagsChanged {
                (String::new(), String::new())
            } else {
                (string(msg_send![event, characters]), string(msg_send![event, charactersIgnoringModifiers]))
            };
            let first = |text: &str| text.encode_utf16().next().unwrap_or(0);
            Some(KeyInput {
                kind,
                flags: msg_send![event, modifierFlags],
                key_code: msg_send![event, keyCode],
                character: first(&text),
                unmodified: first(&unmodified_text),
                text,
                unmodified_text,
                no_char: false,
            })
        }
    }

    /// The same, built from GPUI's keystroke when AppKit's current event isn't
    /// the key (events sent straight to the window, as background tests do).
    pub fn keystroke_input(phase: super::KeyPhase, keystroke: &gpui_kit::Keystroke) -> Option<KeyInput> {
        let (key_code, special) = mac_key(&keystroke.key)?;
        let character = special.or_else(|| {
            keystroke
                .key_char
                .as_deref()
                .or(Some(keystroke.key.as_str()))
                .filter(|text| text.chars().count() == 1)
                .and_then(|text| text.encode_utf16().next())
        })?;
        let unmodified = special.unwrap_or_else(|| keystroke.key.encode_utf16().next().unwrap_or(0));
        let modifiers = &keystroke.modifiers;
        let mut flags = 0;
        if modifiers.shift {
            flags |= key_flags::SHIFT;
        }
        if modifiers.control {
            flags |= key_flags::CONTROL;
        }
        if modifiers.alt {
            flags |= key_flags::OPTION;
        }
        if modifiers.platform {
            flags |= key_flags::COMMAND;
        }
        let text_of = |unit: u16| String::from_utf16_lossy(&[unit]);
        Some(KeyInput {
            kind: if phase == super::KeyPhase::Up { KeyKind::Up } else { KeyKind::Down },
            flags,
            key_code,
            character,
            unmodified,
            text: text_of(character),
            unmodified_text: text_of(unmodified),
            no_char: false,
        })
    }

    /// macOS virtual key code (ANSI layout) for a GPUI key name, and the
    /// character AppKit gives special keys.
    fn mac_key(key: &str) -> Option<(u16, Option<u16>)> {
        let special = |code: u16, character: u16| Some((code, Some(character)));
        match key {
            "enter" => special(36, 13),
            "tab" => special(48, 9),
            "space" => special(49, 32),
            "backspace" => special(51, 127),
            "escape" => special(53, 27),
            "delete" => special(117, 0xF728),
            "home" => special(115, 0xF729),
            "end" => special(119, 0xF72B),
            "pageup" => special(116, 0xF72C),
            "pagedown" => special(121, 0xF72D),
            "left" => special(123, 0xF702),
            "right" => special(124, 0xF703),
            "down" => special(125, 0xF701),
            "up" => special(126, 0xF700),
            _ => {
                const LAYOUT: &[(char, u16)] = &[
                    ('a', 0),
                    ('s', 1),
                    ('d', 2),
                    ('f', 3),
                    ('h', 4),
                    ('g', 5),
                    ('z', 6),
                    ('x', 7),
                    ('c', 8),
                    ('v', 9),
                    ('b', 11),
                    ('q', 12),
                    ('w', 13),
                    ('e', 14),
                    ('r', 15),
                    ('y', 16),
                    ('t', 17),
                    ('1', 18),
                    ('2', 19),
                    ('3', 20),
                    ('4', 21),
                    ('6', 22),
                    ('5', 23),
                    ('=', 24),
                    ('9', 25),
                    ('7', 26),
                    ('-', 27),
                    ('8', 28),
                    ('0', 29),
                    (']', 30),
                    ('o', 31),
                    ('u', 32),
                    ('[', 33),
                    ('i', 34),
                    ('p', 35),
                    ('l', 37),
                    ('j', 38),
                    ('\'', 39),
                    ('k', 40),
                    (';', 41),
                    ('\\', 42),
                    (',', 43),
                    ('/', 44),
                    ('n', 45),
                    ('m', 46),
                    ('.', 47),
                    ('`', 50),
                ];
                let mut chars = key.chars();
                let (Some(first), None) = (chars.next(), chars.next()) else {
                    return None;
                };
                LAYOUT.iter().find(|(character, _)| *character == first.to_ascii_lowercase()).map(|(_, code)| (*code, None))
            }
        }
    }

    /// The key event to send to the page: AppKit's current event when it is
    /// the key being dispatched, else one built from gpui's keystroke.
    pub fn key_input(phase: super::KeyPhase, keystroke: Option<&gpui_kit::Keystroke>) -> Option<KeyInput> {
        // SAFETY: AppKit calls on the main thread.
        unsafe { current_key_event() }.or_else(|| keystroke.and_then(|keystroke| keystroke_input(phase, keystroke)))
    }

    /// AppKit's phase and momentum phase for the scroll it is delivering, if
    /// it is delivering one.
    pub fn current_scroll_phases() -> Option<(i32, i32)> {
        // SAFETY: AppKit calls on the main thread.
        unsafe {
            let app: *mut AnyObject = msg_send![objc2::class!(NSApplication), sharedApplication];
            let event: *mut AnyObject = msg_send![app, currentEvent];
            if event.is_null() {
                return None;
            }
            let kind: usize = msg_send![event, type];
            if kind != NS_SCROLL_WHEEL {
                return None;
            }
            let phase: usize = msg_send![event, phase];
            let momentum: usize = msg_send![event, momentumPhase];
            Some((phase as i32, momentum as i32))
        }
    }
}

impl BrowserPane {
    /// Hides the page's native surface while the pane isn't drawn (another
    /// tab shows, or a group is maximized over it); the next layout shows
    /// it again. For the pane workspace (`crate::workspace`).
    pub fn hide_page(&mut self) {
        if let Some(native) = &self.surface
            && let Ok(platform) = native.surface.platform_surface()
        {
            let _ = platform.set_visible(false);
        }
        self.last_geometry = None;
    }

    /// Freezes the page while the pane workspace moves its pane: the page
    /// as last drawn (at about one pixel per point) is painted in its place,
    /// pinned top-left over the page's background and clipped to the pane,
    /// and the live page neither resizes nor shows until `freeze(false)`,
    /// which lays it out once at the final size. Never blank.
    /// Whether its pane is translucent (see the field).
    pub fn set_translucent(&mut self, translucent: bool, cx: &mut Context<Self>) {
        if self.translucent != translucent {
            self.translucent = translucent;
            cx.notify();
        }
    }

    pub fn freeze(&mut self, frozen: bool, cx: &mut Context<Self>) {
        if frozen == self.frozen.is_some() {
            return;
        }
        if frozen {
            // A page with a surface but no frame yet is frozen all the same:
            // live, its surface would show over whatever covers the pane. A
            // page not yet created has nothing to hide; it's made once laid out.
            if self.surface.is_none() {
                return;
            }
            self.frozen = Some(self.snapshot());
            self.hide_page();
        } else {
            self.frozen = None;
            self.last_geometry = None;
            // The live page would cover a mark under way.
            self.annotation = None;
        }
        cx.notify();
    }

    /// The page as last drawn, at about one pixel per point, and its size
    /// in points.
    fn snapshot(&self) -> Option<(std::sync::Arc<RenderImage>, Size<Pixels>)> {
        let sink = self.sink.lock().unwrap();
        let step = if sink.scale >= 1.5 { 2 } else { 1 };
        let (bgra, width, height) = sink.snapshot(step)?;
        let scale = sink.scale.max(1.) / step as f32;
        drop(sink);
        let buffer = image::RgbaImage::from_raw(width as u32, height as u32, bgra)?;
        let image = std::sync::Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
        Some((image, size(px(width as f32 / scale), px(height as f32 / scale))))
    }

    /// Closes the page for good, when its tab closes: hides the surface and
    /// ends the browser.
    pub fn close_page(&mut self) {
        self.hide_page();
        if let Some(this) = self.stacked.take() {
            crate::page_layers::page_closed(this);
        }
        self.web_pdf = None;
        if let Some(page) = self.page() {
            page.close();
        }
        // Its media went with it: the Audio panel stops listing the tab.
        self.page.lock().unwrap().audio = Default::default();
    }

    /// Zen mode on or off for this page (`workspace::zen`): no scrollbar
    /// column while on. The column changes at once, so a page frozen for the
    /// workspace's motion lays out once, at its final width. Focus in the
    /// address field, which Zen mode hides, goes to the page.
    pub fn set_zen(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.zen == on {
            return;
        }
        self.zen = on;
        let want = !on && self.page.lock().unwrap().scroll.is_some_and(|metrics| metrics.scrolls() && !metrics.fullscreen);
        self.scrollbar_column = want;
        self.scrollbar_change = None;
        if !want {
            self.thumb_drag = None;
        }
        if on && self.address.read(cx).focus_handle(cx).is_focused(window) {
            self.suggestions.close();
            window.focus(&self.page_focus, cx);
        }
        cx.notify();
    }

    /// Shows the engine's own tab for a page opened from another
    /// (`OpenedTab::tab`) instead of making one, before the pane first paints.
    pub fn adopt(&mut self, tab: usize) {
        if self.page().is_none() && browser_engine::adopt_page(tab, &self.initial_url, self.page.clone(), self.sink.clone()).is_none() {
            log::error!("the browser engine did not adopt a new tab");
        }
    }

    /// Starts the page before the pane is first shown (a chat's tab opened
    /// behind the user's), sized as it would show in `size` (the pane's
    /// space, toolbar included), so it loads and can be read meanwhile.
    /// Showing the pane later puts it on screen at its real size.
    pub fn start_hidden(&mut self, size: Size<Pixels>, window: &mut Window) {
        if self.page().is_some() || !browser_engine::context_ready() {
            return;
        }
        let width = f32::from(size.width).round() as i32;
        let height = (f32::from(size.height) - self.toolbar_height.get()).round() as i32;
        self.sink.lock().unwrap().set_geometry((width.max(1), height.max(1)), (0., 0.), window.scale_factor());
        if browser_engine::create_page(platform::window_view(window), &self.initial_url, self.page.clone(), self.sink.clone()).is_none() {
            log::error!("the browser engine did not create a page");
        }
    }

    /// How much of the toolbar shows (1 all, 0 none), as the workspace
    /// moves into or out of Zen mode: it slides up out of the pane.
    pub fn set_chrome(&mut self, shown: f32, cx: &mut Context<Self>) {
        let shown = shown.clamp(0., 1.);
        if (self.chrome - shown).abs() > f32::EPSILON {
            self.chrome = shown;
            cx.notify();
        }
    }
}

impl BrowserPane {
    /// Shows the next interface the page asked for (`PageRequestKind`):
    /// menus over the page, dialogs, the file panel; downloads go straight
    /// to the downloads folder. Withdrawn requests close what shows them.
    fn show_next_request(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let withdrawn = std::mem::take(&mut self.page.lock().unwrap().withdrawn);
        if !withdrawn.is_empty() {
            if self.page_menu.as_ref().is_some_and(|menu| withdrawn.contains(&menu.id)) {
                self.page_menu = None;
            }
            if self.shown_request.is_some_and(|id| withdrawn.contains(&id)) {
                self.shown_request = None;
                window.close_dialog(cx);
            }
        }
        let request = {
            let mut state = self.page.lock().unwrap();
            if state.requests.is_empty() {
                return;
            }
            // Downloads never wait for anything.
            let busy = self.page_menu.is_some() || window.has_active_dialog(cx);
            let next = state.requests.iter().position(|request| !busy || matches!(request.kind, PageRequestKind::Download { .. }));
            match next {
                Some(index) => state.requests.remove(index),
                None => {
                    // Try again once the open menu or dialog closes.
                    state.dirty = true;
                    return;
                }
            }
        };
        let id = request.id;
        match request.kind {
            PageRequestKind::Select { anchor: (x, y, width, height), entries, selected, answer } => {
                let origin = self.page_origin().unwrap_or((0., 0.));
                let position = point(px(origin.0 + x), px(origin.1 + y + height));
                // Asked again by the press that just closed it: it stays closed.
                if let Some((at, when)) = self.select_closed.take()
                    && when.elapsed() < std::time::Duration::from_millis(600)
                    && (at.x - position.x).abs() < px(1.)
                    && (at.y - position.y).abs() < px(1.)
                {
                    log::info!("select menu: the press that closed it leaves it closed");
                    let mut answer = answer;
                    answer.send(None);
                    cx.notify();
                    return;
                }
                let select = Bounds::new(point(px(origin.0 + x), px(origin.1 + y)), size(px(width), px(height)));
                self.open_page_menu(id, entries, Some(selected), Some(width), position, Some(select), answer, window, cx);
            }
            PageRequestKind::ContextMenu { at: (x, y), entries, link, media, answer } => {
                let origin = self.page_origin().unwrap_or((0., 0.));
                let position = point(px(origin.0 + x), px(origin.1 + y));
                // Opening in a new tab: a tab behind this one, as in Chrome.
                let page = self.page.clone();
                let answer = Answer::new(move |choice: Option<Option<i32>>| {
                    let command = choice.flatten();
                    let url = match command {
                        Some(engine_sys::context::OPEN_LINK_IN_NEW_TAB) => Some(link),
                        Some(engine_sys::context::OPEN_IMAGE_IN_NEW_TAB) => Some(media),
                        _ => None,
                    };
                    let mut answer = answer;
                    answer.send(Some(command));
                    if let Some(url) = url.filter(|url| !url.is_empty()) {
                        log::info!("context menu: opening {url} in a new tab");
                        browser_engine::update(&page, |state| state.opened.push(OpenedTab { url, tab: None, background: true }));
                    }
                });
                self.open_page_menu(id, entries, None, None, position, None, answer, window, cx);
            }
            PageRequestKind::Permission { origin, what, answer } => {
                let host = host_of(&origin);
                let what = permission_label(&what);
                self.request_dialog(id, window, cx, answer, move |question, answer| {
                    let (allow, block) = (answer.clone(), answer);
                    let question = question
                        .title(format!("{host} wants to {what}"))
                        .confirm("Allow")
                        .cancel("Block")
                        .on_cancel(move |_, _| block.borrow_mut().send(Some((false, true))));
                    (question, Box::new(move |_: &mut Window, _: &mut App| allow.borrow_mut().send(Some((true, true)))))
                });
            }
            PageRequestKind::Auth { origin, realm, answer } => {
                let user = cx.new(|cx| InputState::new(window, cx).placeholder("User name"));
                let password = cx.new(|cx| InputState::new(window, cx).placeholder("Password").masked(true));
                let host = host_of(&origin);
                // Typing goes to the user name at once.
                let first = user.clone();
                window.defer(cx, move |window, cx| {
                    let focus = first.read(cx).focus_handle(cx);
                    window.focus(&focus, cx);
                });
                self.request_dialog(id, window, cx, answer, move |question, answer| {
                    let (user, password) = (user.clone(), password.clone());
                    let (fields_user, fields_password, realm) = (user.clone(), password.clone(), realm.clone());
                    let question = question.title(format!("Sign in to {host}")).confirm("Sign In").body(move |_, _| {
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .when(!realm.is_empty(), |body| body.child(format!("“{realm}”")))
                            .child(::ui::TextField::new(&fields_user).leading_icon("user"))
                            .child(::ui::TextField::new(&fields_password).leading_icon("key-round"))
                            .into_any_element()
                    });
                    (
                        question,
                        Box::new(move |_: &mut Window, cx: &mut App| {
                            let credentials = (user.read(cx).value().to_string(), password.read(cx).value().to_string());
                            answer.borrow_mut().send(Some(Some(credentials)));
                        }),
                    )
                });
            }
            PageRequestKind::Certificate { url, error, can_proceed, answer } => {
                let host = host_of(&url);
                self.request_dialog(id, window, cx, answer, move |question, answer| {
                    let proceed = answer.clone();
                    let question = question
                        .title("Your connection isn’t private")
                        .description(format!(
                            "{host}’s certificate isn’t trusted ({error}). Someone may be trying to read what you send it."
                        ))
                        .confirm("Back to safety");
                    let question = if can_proceed {
                        question.cancel(format!("Continue to {host}")).on_cancel(move |_, _| proceed.borrow_mut().send(Some(true)))
                    } else {
                        question.alert()
                    };
                    (question, Box::new(move |_: &mut Window, _: &mut App| answer.borrow_mut().send(Some(false))))
                });
            }
            PageRequestKind::FileChooser { mode, accept, default_name, answer } => {
                self.choose_files(mode, &accept, &default_name, answer, cx);
            }
            PageRequestKind::Download { file_name, url, total, mut answer } => {
                let path = claimed_download(&url, &file_name).unwrap_or_else(|| download_path(&file_name));
                log::info!("download: {url} ({total:?} bytes) to {}", path.display());
                answer.send(Some(Some(path)));
            }
        }
        cx.notify();
    }

    /// Opens a page menu: `<select>`'s items (with the selected one checked)
    /// or the context menu's commands.
    #[allow(clippy::too_many_arguments)]
    /// A press on the page. On the `<select>` whose menu is open, it closes
    /// the menu and the page's request to open it again is declined: the
    /// select toggles (`select_closed`; Macklin, October 27, 2026). The
    /// menu's own outside-press test reads the window's last pointer
    /// position, which over the page can still be inside the menu.
    fn page_pressed(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(menu) = &self.page_menu else { return };
        if !menu.select.is_some_and(|select| select.contains(&position)) {
            return;
        }
        self.select_closed = Some((menu.position, std::time::Instant::now()));
        // Declined as a dismissal is (its subscription).
        menu.menu.update(cx, |_, cx| cx.emit(DismissEvent));
    }

    fn open_page_menu(
        &mut self,
        id: u64,
        entries: Vec<MenuEntry>,
        selected: Option<i32>,
        min_width: Option<f32>,
        position: Point<Pixels>,
        select: Option<Bounds<Pixels>>,
        answer: Answer<Option<i32>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answer = Rc::new(RefCell::new(answer));
        let items = answer.clone();
        let menu = PopupMenu::build(window, cx, move |mut menu, _, _| {
            if let Some(width) = min_width {
                menu = menu.min_w(px(width.max(120.)));
            }
            menu = menu.max_h(px(480.)).scrollable(true);
            for entry in entries {
                menu = match entry.kind {
                    MenuEntryKind::Separator => menu.separator(),
                    MenuEntryKind::Group => menu.label(entry.label),
                    MenuEntryKind::Command => {
                        let choose = items.clone();
                        let value = entry.id;
                        menu.item(
                            PopupMenuItem::new(entry.label)
                                .checked(selected == Some(entry.id) || (selected.is_none() && entry.checked))
                                .disabled(!entry.enabled)
                                .on_click(move |_, _, _| choose.borrow_mut().send(Some(Some(value)))),
                        )
                    }
                };
            }
            menu
        });
        menu.focus_handle(cx).focus(window, cx);
        let declined = answer.clone();
        let is_select = select.is_some();
        let dismissed = cx.subscribe_in(&menu, window, move |this, menu, _: &DismissEvent, _, cx| {
            if is_select && menu.read(cx).closed_by_press().is_some() {
                this.select_closed = Some((position, std::time::Instant::now()));
            }
            // Closed without a choice (Escape, a click elsewhere): declined.
            declined.borrow_mut().send(None);
            this.page_menu = None;
            // The next request, if any, can show now.
            this.page.lock().unwrap().dirty = true;
            cx.notify();
        });
        self.page_menu = Some(PageMenu { id, menu, position, select, answer, _dismissed: dismissed });
    }

    /// Chooses `command` in the open page menu, as a click on its item
    /// would (for checks).
    pub fn choose_page_menu_for_test(&mut self, command: i32, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.page_menu.take() else { return false };
        menu.answer.borrow_mut().send(Some(Some(command)));
        self.page.lock().unwrap().dirty = true;
        cx.notify();
        true
    }

    /// Opens a gpui dialog for a page request. The dialog's own close (the
    /// × or Escape) declines it.
    fn request_dialog<T: 'static>(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
        answer: Answer<T>,
        build: impl FnOnce(::ui::Confirm, Rc<RefCell<Answer<T>>>) -> (::ui::Confirm, Box<dyn Fn(&mut Window, &mut App)>),
    ) {
        self.shown_request = Some(id);
        let answer = Rc::new(RefCell::new(answer));
        let pane = cx.entity().downgrade();
        let closed = answer.clone();
        let (question, on_confirm) = build(::ui::Confirm::new(format!("page-request-{id}"), ""), answer);
        let question = question.on_close(move |_, cx| {
            closed.borrow_mut().send(None);
            if let Some(pane) = pane.upgrade() {
                pane.update(cx, |pane, _| {
                    if pane.shown_request == Some(id) {
                        pane.shown_request = None;
                    }
                    pane.page.lock().unwrap().dirty = true;
                });
            }
        });
        ::ui::confirm(window, cx, question, move |window, cx| on_confirm(window, cx));
    }

    /// Files for the page: the system's open or save panel. Verification
    /// runs answer from `NOTOLIBRA_TEST_FILE_CHOOSER` (comma-separated
    /// paths) instead, as a panel would be a visible window.
    fn choose_files(&mut self, mode: FileMode, accept: &str, default_name: &str, mut answer: Answer<Vec<PathBuf>>, cx: &mut Context<Self>) {
        if let Ok(paths) = std::env::var("NOTOLIBRA_TEST_FILE_CHOOSER") {
            let paths: Vec<PathBuf> = paths.split(',').filter(|p| !p.is_empty()).map(PathBuf::from).collect();
            log::info!("file chooser ({mode:?}, accepts {accept:?}): answered with {paths:?}");
            answer.send(Some(paths));
            return;
        }
        let receiver = if mode == FileMode::Save {
            let directory = dirs_downloads();
            let name = (!default_name.is_empty()).then(|| default_name.to_owned());
            let receiver = cx.prompt_for_new_path(&directory, name.as_deref());
            cx.spawn(async move |_, _| {
                let path = receiver.await.ok().and_then(Result::ok).flatten();
                answer.send(Some(path.into_iter().collect()));
            })
        } else {
            let receiver = cx.prompt_for_paths(PathPromptOptions {
                files: mode != FileMode::Folder,
                directories: mode == FileMode::Folder,
                multiple: mode == FileMode::OpenMultiple,
                prompt: None,
            });
            cx.spawn(async move |_, _| {
                let paths = receiver.await.ok().and_then(Result::ok).flatten();
                answer.send(Some(paths.unwrap_or_default()));
            })
        };
        receiver.detach();
    }
}

use std::path::PathBuf;

/// What a permission request asks for, as the prompt's verb phrase.
fn permission_label(what: &str) -> String {
    let labels: Vec<&str> = what
        .split(',')
        .map(|name| match name.trim() {
            "Notifications" => "show notifications",
            "Geolocation" => "know your location",
            "AudioCapture" => "use your microphone",
            "VideoCapture" => "use your camera",
            "ClipboardReadWrite" | "ClipboardSanitizedWrite" => "use your clipboard",
            "MidiSysEx" | "Midi" => "use your MIDI devices",
            "DurableStorage" => "keep its data",
            "IdleDetection" => "know when you're active",
            "WindowManagement" => "manage windows on your displays",
            "LocalFonts" => "use your fonts",
            other => other,
        })
        .collect();
    labels.join(" and ")
}

/// The downloads folder: `NOTOLIBRA_DOWNLOAD_DIR`, else ~/Downloads.
fn dirs_downloads() -> PathBuf {
    std::env::var_os("NOTOLIBRA_DOWNLOAD_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Downloads"))
}

/// A download the app tools asked the engine for (`download_file`, when a
/// page can't fetch the file itself): the engine's next download of `url`
/// (or, when no claim names its address, as after a redirect, the only
/// claim made in the last 20 s) is saved in `folder` instead of the
/// downloads folder, and `saved` gets its path.
struct DownloadClaim {
    url: String,
    folder: PathBuf,
    made: std::time::Instant,
    saved: Arc<Mutex<Option<PathBuf>>>,
}

static CLAIMS: Mutex<Vec<DownloadClaim>> = Mutex::new(Vec::new());

/// How long a claim waits for its download.
const CLAIM_LIFE: std::time::Duration = std::time::Duration::from_secs(20);

/// Claims the next download of `url` for `folder`; the slot gets the
/// saved file's path when the engine starts saving it.
impl BrowserPane {
    /// The page, when it plays sound, the Audio panel paused or muted it,
    /// or it has a paused player (Macklin, November 3, 2026: "show *all*
    /// media open even when paused, so i could unpause it").
    fn audio_sources(&self, _: &App) -> Vec<crate::audio::Source> {
        let mut state = self.page.lock().unwrap();
        // A closed page plays nothing, whatever its last media counts said.
        let Some(page) = state.page.as_ref().filter(|h| h.is_valid()) else { return Vec::new() };
        let audible = page.audible();
        state.audio.hear(audible);
        if !state.audio.shown(audible) {
            return Vec::new();
        }
        let title = if state.title.is_empty() { state.url.clone() } else { state.title.clone() };
        let mut source = crate::audio::Source::new("page", crate::audio::Kind::Page, title, browser_data::url::host(&state.url));
        source.favicon = state.favicon.clone();
        source.playing = match audible {
            Some(_) => {
                (state.audio.sounding(audible) && !state.audio.paused)
                    || audible == Some(true)
                    || ((state.audio.muted || state.audio.silenced) && !state.audio.paused)
            }
            None => state.audio.playing(),
        };
        vec![source]
    }

    /// Whether the Audio panel lists the page (`audio_sources`): playing
    /// sound, or muted or paused from the panel. Such a tab doesn't unload.
    pub fn keeps_audio(&self) -> bool {
        let mut state = self.page.lock().unwrap();
        let Some(page) = state.page.as_ref().filter(|h| h.is_valid()) else { return false };
        let audible = page.audible();
        state.audio.hear(audible);
        state.audio.listed(audible)
    }

    fn control_audio(&mut self, _: &str, control: crate::audio::Control, cx: &mut Context<Self>) {
        browser_engine::control_audio(&self.page, control);
        cx.notify();
    }

    /// The volume and mutes the audio model works out for the page
    /// (`crate::audio`): its scripts scale the page's media and Web Audio,
    /// and a mute is the engine's tab mute.
    fn apply_audio(&mut self, mix: &crate::audio::Mix, cx: &mut Context<Self>) {
        let out = mix.output("page");
        browser_engine::apply_audio(&self.page, out.gain, out.muted, mix.muted("page"));
        cx.notify();
    }

    /// The page's media as the page sees them and as they play, and its
    /// Web Audio gains, for verification runs (`AUDIO_SCRIPT`'s `levels`):
    /// written to the page's title as `levels:<nonce>:{…}`.
    pub fn report_audio_levels(&self, nonce: u32) {
        self.run_script(&format!(
            "document.title = 'levels:{nonce}:' + JSON.stringify(window.__notolibraAudio ? window.__notolibraAudio.levels() : null)"
        ));
    }
}

pub fn claim_download(url: &str, folder: PathBuf) -> Arc<Mutex<Option<PathBuf>>> {
    let saved = Arc::new(Mutex::new(None));
    let mut claims = CLAIMS.lock().unwrap();
    claims.retain(|claim| claim.made.elapsed() < CLAIM_LIFE);
    claims.push(DownloadClaim { url: url.to_owned(), folder, made: std::time::Instant::now(), saved: saved.clone() });
    saved
}

/// Where a claimed download of `url` goes, taking its claim.
fn claimed_download(url: &str, file_name: &str) -> Option<PathBuf> {
    let mut claims = CLAIMS.lock().unwrap();
    claims.retain(|claim| claim.made.elapsed() < CLAIM_LIFE);
    let index = claims.iter().position(|claim| claim.url == url).or_else(|| (claims.len() == 1).then_some(0))?;
    let claim = claims.remove(index);
    let _ = std::fs::create_dir_all(&claim.folder);
    let name = std::path::Path::new(file_name)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "download".into());
    let path = claim.folder.join(name);
    *claim.saved.lock().unwrap() = Some(path.clone());
    Some(path)
}

/// Where a download is saved: its name in the downloads folder, numbered
/// ("name (1).ext") rather than replacing a file.
fn download_path(file_name: &str) -> PathBuf {
    let directory = dirs_downloads();
    let _ = std::fs::create_dir_all(&directory);
    let name = std::path::Path::new(file_name).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "download".into());
    let candidate = directory.join(&name);
    if !candidate.exists() {
        return candidate;
    }
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem.to_owned(), format!(".{extension}")),
        _ => (name.clone(), String::new()),
    };
    (1..).map(|n| directory.join(format!("{stem} ({n}){extension}"))).find(|path| !path.exists()).unwrap_or(candidate)
}

impl EntityInputHandler for BrowserPane {
    fn text_for_range(
        &mut self,
        _: std::ops::Range<usize>,
        _: &mut Option<std::ops::Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: 0..0, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<std::ops::Range<usize>> {
        self.ime_marked.clone()
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        if self.ime_marked.take().is_some()
            && let Some(page) = self.page()
        {
            page.ime_finish();
        }
    }

    /// Typed text (as key presses' characters), or an input method's commit.
    fn replace_text_in_range(&mut self, range: Option<std::ops::Range<usize>>, text: &str, _: &mut Window, _: &mut Context<Self>) {
        let Some(page) = self.page() else { return };
        if self.ime_marked.take().is_some() || range.is_some() {
            page.ime_commit(text, range);
        } else if !text.is_empty() {
            page.send_text(text);
        }
    }

    /// An input method's marked text, shown in the page's field.
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        text: &str,
        selected: Option<std::ops::Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        let Some(page) = self.page() else { return };
        let length = text.encode_utf16().count();
        if length == 0 {
            if self.ime_marked.take().is_some() {
                page.ime_cancel();
            }
            return;
        }
        let selection = selected.unwrap_or(length..length);
        page.ime_set_composition(text, selection, range);
        self.ime_marked = Some(0..length);
    }

    fn bounds_for_range(
        &mut self,
        _: std::ops::Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (x, y, width, height) = self.page()?.ime_caret_rect()?;
        let (left, top) = self.page_origin()?;
        Some(Bounds::new(point(px(left + x), px(top + y)), size(px(width.max(1.)), px(height.max(1.)))))
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        true
    }
}

impl BrowserPane {
    /// The page's pending request kinds and whether a page menu is open;
    /// for verification runs.
    pub fn requests_for_test(&self) -> (Vec<String>, bool) {
        let state = self.page.lock().unwrap();
        let kinds = state
            .requests
            .iter()
            .map(|request| {
                match &request.kind {
                    PageRequestKind::Select { .. } => "select",
                    PageRequestKind::ContextMenu { .. } => "context-menu",
                    PageRequestKind::Permission { .. } => "permission",
                    PageRequestKind::Auth { .. } => "auth",
                    PageRequestKind::Certificate { .. } => "certificate",
                    PageRequestKind::FileChooser { .. } => "file-chooser",
                    PageRequestKind::Download { .. } => "download",
                }
                .to_owned()
            })
            .collect();
        (kinds, self.page_menu.is_some())
    }

    /// The open page menu's entity; for verification runs.
    pub fn page_menu_for_test(&self) -> Option<Entity<PopupMenu>> {
        self.page_menu.as_ref().map(|menu| menu.menu.clone())
    }

    /// Whether a page request's dialog shows; for verification runs.
    pub fn request_dialog_shown_for_test(&self) -> bool {
        self.shown_request.is_some()
    }
}
