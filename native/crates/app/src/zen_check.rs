//! `NOTOLIBRA_ZEN_TEST=1`: Zen mode (`workspace::zen`) in a hidden window,
//! on the default layout (Files, a note, a page) with a long local page.
//!
//! Three rounds, each in and out by a different way: ⌃⌘Z in and the
//! corner's button out; the page's ⋯ menu (Zen mode, chosen with the
//! keyboard) in and ⌃⌘Z out; with the page's group maximized, View → Zen
//! Mode in and out (the menu item's own action, as AppKit performs it).
//!
//! - **In:** the motion settles, the window's three buttons are hidden, and
//!   the page lays out at the whole window: its bounds are the window's, and
//!   the window's pixels at its corners and edges, where the ribbon, the tab
//!   strip, the toolbar and the scrollbar column were, are the page's own
//!   background. While it grows, the pane's area shows the page's
//!   background, never a blank or white frame.
//! - **The corner:** the pointer near the top-right corner fades in the exit
//!   button; a press beside it in the corner, and one where the titlebar
//!   was, reach the page; leaving the corner fades it out.
//! - **Element fullscreen:** a page element goes fullscreen inside Zen mode,
//!   and Escape leaves it, not Zen mode.
//! - **The window:** AppKit's resize band claims every corner and edge and
//!   starts a live resize, never reaching the page; resizing the window keeps
//!   the page filling it.
//! - **Tabs:** ⌘T's new tab shows full-window, ⌃Tab brings the page back
//!   (not reloaded), F6 shows the note's group, ⌘W on a tab shows the one
//!   taking over.
//! - **Out:** everything is as it was: the window's buttons (hidden state and
//!   alpha), the arrangement, the page's bounds and toolbar, its scrollbar
//!   column, and the pixels of the ribbon and the tab strip.
//!
//! Real AppKit events go to the window (`sendEvent:`), never through the
//! window server; ⌃Tab and F6 go through gpui's dispatch (AppKit keeps a
//! synthetic ⌃Tab for an off-screen window's key view loop). Logs `zen:
//! PASS`/`FAIL` lines and a summary; pictures go beside `NOTOLIBRA_CAPTURE`.

use crate::browser_pane::BrowserPane;
use crate::capture::mac;
use crate::edges_check::window_pixels;
use crate::window_check::{
    DRAGGED, LIVE_RESIZES, UP, count_live_resizes, drain_mouse_events, frame, frame_hit, over_native_view, post_mouse, set_frame,
};
use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use objc2::{msg_send, runtime::AnyObject};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

struct Check {
    passed: usize,
    failed: Vec<String>,
}

impl Check {
    fn expect(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        if ok {
            log::info!("zen: PASS {name}: {detail}");
            self.passed += 1;
        } else {
            log::error!("zen: FAIL {name}: {detail}");
            self.failed.push(name.to_owned());
        }
    }
}

/// The local page's background.
const PAGE_BG: [u8; 3] = [0xf4, 0xec, 0xd8];
const CONTROL: usize = 1 << 18;

/// A long page (it scrolls, so it has a scrollbar column outside Zen mode)
/// that shows each press's position as its title, with a button that puts
/// the document in fullscreen.
fn page_url() -> String {
    let html = "<!doctype html><title>zen</title><style>html,body{margin:0;background:#f4ecd8;color:#222;font:16px sans-serif}\
        body{min-height:5000px} #fs{position:absolute;left:200px;top:160px;width:160px;height:40px}</style>\
        <body><script>document.addEventListener('mousedown',e=>document.title='down:'+Math.round(e.clientX)+','+Math.round(e.clientY),true)</script>\
        <p style='margin:100px 0 0 200px'>zen</p>\
        <button id=fs onclick=\"document.documentElement.requestFullscreen().then(()=>document.title='fullscreen').catch(e=>document.title='fullscreen failed: '+e.message)\">fullscreen</button></body>";
    format!("data:text/html,{}", html.replace('#', "%23").replace(' ', "%20"))
}

fn close(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (*x as i32 - y as i32).abs() <= 6)
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// The window's pixels at points (top-left window coordinates).
fn pixels_at(ns: *mut AnyObject, viewport: Size<Pixels>, points: &[(f32, f32)]) -> Option<Vec<[u8; 3]>> {
    let (pixels, width, height) = window_pixels(ns)?;
    let scale = width as f32 / f32::from(viewport.width);
    Some(
        points
            .iter()
            .map(|(x, y)| {
                let (px_x, px_y) = (((x * scale) as usize).min(width - 1), ((y * scale) as usize).min(height - 1));
                let i = (px_y * width + px_x) * 4;
                [pixels[i], pixels[i + 1], pixels[i + 2]]
            })
            .collect(),
    )
}

/// The window's buttons: hidden state, alpha and place.
fn buttons(ns: *mut AnyObject) -> Vec<(bool, f64, (f64, f64))> {
    (0usize..3)
        .map(|kind| {
            // SAFETY: a live NSWindow on the main thread.
            unsafe {
                let button: *mut AnyObject = msg_send![ns, standardWindowButton: kind];
                if button.is_null() {
                    return (true, -1., (0., 0.));
                }
                let hidden: bool = msg_send![button, isHidden];
                let alpha: f64 = msg_send![button, alphaValue];
                let frame: objc2_foundation::NSRect = msg_send![button, frame];
                (hidden, alpha, (frame.origin.x, frame.origin.y))
            }
        })
        .collect()
}

/// Performs a main-menu item as AppKit does when it's chosen; returns its
/// key equivalent, or `None` without such an item.
fn perform_menu(menu: &str, item: &str) -> Option<String> {
    // SAFETY: AppKit calls on the main thread.
    unsafe {
        let app: *mut AnyObject = msg_send![objc2::class!(NSApplication), sharedApplication];
        let main: *mut AnyObject = msg_send![app, mainMenu];
        if main.is_null() {
            return None;
        }
        let title = objc2_foundation::NSString::from_str(menu);
        let index: isize = msg_send![main, indexOfItemWithTitle: &*title];
        if index < 0 {
            return None;
        }
        let entry: *mut AnyObject = msg_send![main, itemAtIndex: index];
        let submenu: *mut AnyObject = msg_send![entry, submenu];
        if submenu.is_null() {
            return None;
        }
        let label = objc2_foundation::NSString::from_str(item);
        let at: isize = msg_send![submenu, indexOfItemWithTitle: &*label];
        if at < 0 {
            return None;
        }
        let found: *mut AnyObject = msg_send![submenu, itemAtIndex: at];
        let key: *mut AnyObject = msg_send![found, keyEquivalent];
        let mask: usize = msg_send![found, keyEquivalentModifierMask];
        let text: *const std::ffi::c_char = msg_send![key, UTF8String];
        let key = if text.is_null() { String::new() } else { std::ffi::CStr::from_ptr(text).to_string_lossy().into_owned() };
        let _: () = msg_send![submenu, performActionForItemAtIndex: at];
        Some(format!("{key:?} with modifiers {mask:#x}"))
    }
}

struct Run<'a> {
    workspace: Entity<PaneWorkspace>,
    browser: Entity<BrowserPane>,
    window: AnyWindowHandle,
    ns: *mut AnyObject,
    path: &'a Path,
}

impl Run<'_> {
    async fn wait(&self, ms: u64, cx: &mut AsyncApp) {
        cx.background_executor().timer(Duration::from_millis(ms)).await;
    }

    /// Draws frames for `ms`, as the display link would.
    async fn frames(&self, ms: u64, cx: &mut AsyncApp) {
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(ms) {
            mac::draw_frame(self.ns);
            self.wait(8, cx).await;
        }
    }

    fn viewport(&self, cx: &mut AsyncApp) -> Size<Pixels> {
        self.window.update(cx, |_, window, _| window.viewport_size()).unwrap_or_default()
    }

    fn zen(&self, cx: &mut AsyncApp) -> (bool, f32, bool, Option<String>, f32) {
        cx.update(|cx| self.workspace.read(cx).zen_for_check())
    }

    fn title(&self, cx: &mut AsyncApp) -> String {
        cx.update(|cx| self.browser.read(cx).page_state().lock().unwrap().title.clone())
    }

    fn script(&self, script: &str, cx: &mut AsyncApp) {
        cx.update(|cx| self.browser.read(cx).run_script(script));
    }

    fn picture(&self, name: &str) {
        mac::draw_frame(self.ns);
        let file = self.path.with_file_name(format!("{}-{name}.png", self.path.file_stem().unwrap_or_default().to_string_lossy()));
        match mac::save_window_png(self.ns, &file) {
            Ok(()) => log::info!("zen: saved {}", file.display()),
            Err(error) => log::error!("zen: cannot save {}: {error:#}", file.display()),
        }
    }

    /// Moves the pointer through gpui's dispatch: AppKit doesn't deliver a
    /// synthetic move over gpui content to a window that isn't key, so a
    /// hover there would never clear.
    fn hover(&self, x: f32, y: f32, cx: &mut AsyncApp) {
        let event = PlatformInput::MouseMove(MouseMoveEvent {
            position: point(px(x), px(y)),
            pressed_button: None,
            modifiers: Modifiers::default(),
        });
        let _ = self.window.update(cx, |_, window, cx| {
            window.dispatch_event(event, cx);
        });
    }

    fn click(&self, x: f32, y: f32) {
        let (x, y) = (x as f64, y as f64);
        mac::send_mouse(self.ns, mac::MouseKind::Moved, x, y);
        mac::send_mouse(self.ns, mac::MouseKind::Down, x, y);
        mac::send_mouse(self.ns, mac::MouseKind::Up, x, y);
    }

    /// Draws frames until Zen mode's motion settles; returns the frames and
    /// time it took, and whether every frame's pane showed the page's
    /// background in its lower half (no blank or white frame).
    async fn settle(&self, check_frames: bool, cx: &mut AsyncApp) -> (usize, f64, Result<(), String>) {
        let started = Instant::now();
        let mut frames = 0;
        let mut seen = Ok(());
        let viewport = self.viewport(cx);
        loop {
            mac::draw_frame(self.ns);
            frames += 1;
            let (_, _, settled, _, _) = self.zen(cx);
            if check_frames
                && seen.is_ok()
                && let Some(rect) = cx.update(|cx| self.workspace.read(cx).zen_rect_for_check())
            {
                // The window server shows a frame a moment after it's drawn.
                self.wait(30, cx).await;
                let (l, t, w, h) =
                    (f32::from(rect.origin.x), f32::from(rect.origin.y), f32::from(rect.size.width), f32::from(rect.size.height));
                let points = [(l + w / 2., t + h * 0.75), (l + 8., t + h - 8.), (l + w - 8., t + h - 8.)];
                if let Some(colors) = pixels_at(self.ns, viewport, &points)
                    && let Some((at, color)) = points.iter().zip(&colors).find(|(_, c)| !close(**c, PAGE_BG))
                {
                    seen = Err(format!("frame {frames}: {} at {at:?} in {rect:?}", hex(*color)));
                }
            }
            if settled || started.elapsed() > Duration::from_secs(2) {
                break;
            }
            self.wait(8, cx).await;
        }
        (frames, started.elapsed().as_secs_f64() * 1000., seen)
    }

    /// Out of Zen mode, if a failed step left it on, so the next round
    /// starts as the first did.
    async fn reset(&self, cx: &mut AsyncApp) {
        if self.zen(cx).0 {
            log::warn!("zen: still in Zen mode; leaving it for the next round");
            cx.update(|cx| self.workspace.update(cx, |workspace, cx| workspace.set_zen_mode(false, cx)));
            let _ = self.settle(false, cx).await;
            self.frames(1500, cx).await;
        }
    }

    /// Waits for the page to show a frame at its laid-out size.
    async fn page_caught_up(&self, cx: &mut AsyncApp) -> Option<Bounds<Pixels>> {
        for _ in 0..100 {
            mac::draw_frame(self.ns);
            let (bounds, frame) = cx.update(|cx| {
                let browser = self.browser.read(cx);
                (browser.page_bounds_for_test(), browser.frame_pixels_for_test().map(|(_, w, h)| (w, h)))
            });
            let scale = self.window.update(cx, |_, window, _| window.scale_factor()).unwrap_or(2.);
            if let (Some(bounds), Some((w, h))) = (bounds, frame)
                && (w as f32 - f32::from(bounds.size.width) * scale).abs() <= 2.
                && (h as f32 - f32::from(bounds.size.height) * scale).abs() <= 2.
            {
                self.frames(100, cx).await;
                return Some(bounds);
            }
            self.wait(20, cx).await;
        }
        cx.update(|cx| self.browser.read(cx).page_bounds_for_test())
    }

    /// In Zen mode and settled: the window's buttons hidden, the page
    /// filling the window, its pixels at the edges the page's own.
    async fn check_in(&self, round: &str, check: &mut Check, cx: &mut AsyncApp) {
        let (on, _, settled, shown, _) = self.zen(cx);
        check.expect(&format!("{round}: Zen mode on and settled"), on && settled, format!("showing {shown:?}"));
        let hidden = buttons(self.ns);
        check.expect(&format!("{round}: the window's buttons are hidden"), hidden.iter().all(|(h, _, _)| *h), format!("{hidden:?}"));
        let viewport = self.viewport(cx);
        let bounds = self.page_caught_up(cx).await;
        let full = Bounds::new(point(px(0.), px(0.)), viewport);
        check.expect(
            &format!("{round}: the page's bounds are the window's"),
            bounds == Some(full),
            format!("{bounds:?}, window {viewport:?}"),
        );
        let (zen, chrome) = cx.update(|cx| self.browser.read(cx).zen_for_test());
        let column = cx.update(|cx| self.browser.read(cx).scrollbar_column_for_test());
        check.expect(
            &format!("{round}: no toolbar or scrollbar column"),
            zen && chrome == 0. && !column,
            format!("zen {zen}, toolbar {chrome}, column {column}"),
        );
        let (w, h) = (f32::from(viewport.width), f32::from(viewport.height));
        let points = [
            // The window's rounded corners are transparent: 8 pt in.
            ("top-left corner (the window's buttons)", 8., 8.),
            ("top-right corner", w - 8., 8.),
            ("bottom-left corner", 8., h - 8.),
            ("bottom-right corner", w - 8., h - 8.),
            ("ribbon", 22., h / 2.),
            ("tab strip", w / 2., 20.),
            ("toolbar", w / 2., 58.),
            ("scrollbar column", w - 5., h / 2.),
            ("left edge", 1., h * 0.8),
            ("bottom edge", w * 0.6, h - 1.),
        ];
        let colors = pixels_at(self.ns, viewport, &points.iter().map(|(_, x, y)| (*x, *y)).collect::<Vec<_>>()).unwrap_or_default();
        let wrong: Vec<String> = points
            .iter()
            .zip(&colors)
            .filter(|(_, c)| !close(**c, PAGE_BG))
            .map(|((name, _, _), c)| format!("{name} {}", hex(*c)))
            .collect();
        check.expect(
            &format!("{round}: the window's edges and old chrome show the page"),
            colors.len() == points.len() && wrong.is_empty(),
            format!("{} points; wrong: {wrong:?}", colors.len()),
        );
    }
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let mut check = Check { passed: 0, failed: Vec::new() };
    crate::dark_mode::update(false, |settings| settings.enabled = false);
    let Some(ns) = mac::ns_window_of(window, cx) else {
        log::error!("zen: no window");
        return;
    };
    let Some(browser) = cx.update(|cx| workspace.read(cx).first_browser()) else {
        log::error!("zen: no browser pane");
        return;
    };
    let run = Run { workspace: workspace.clone(), browser: browser.clone(), window, ns, path };
    let state = cx.update(|cx| browser.read(cx).page_state());
    // The page exists once the pane has been laid out.
    for _ in 0..150 {
        mac::draw_frame(ns);
        run.wait(100, cx).await;
        if cx.update(|cx| browser.read(cx).page().is_some()) && !state.lock().unwrap().loading {
            break;
        }
    }
    let url = page_url();
    for _ in 0..150 {
        if !state.lock().unwrap().url.starts_with("data:") {
            state.lock().unwrap().painted = false;
            cx.update(|cx| browser.read(cx).navigate(&url));
        }
        mac::draw_frame(ns);
        run.wait(100, cx).await;
        let state = state.lock().unwrap();
        if !state.loading && state.painted && state.title == "zen" {
            break;
        }
    }
    // The scrollbar column settles (`settle_scrollbar_column`).
    run.frames(1600, cx).await;
    run.script("window.__zen = 'kept'", cx);
    // The page's group active, and the page focused, as after a click on it.
    let page = cx.update(|cx| browser.read(cx).page_bounds_for_test()).unwrap_or_default();
    run.click(f32::from(page.origin.x) + 400., f32::from(page.origin.y) + 400.);
    run.frames(300, cx).await;
    let active = cx.update(|cx| workspace.read(cx).active_pane().and_then(|id| workspace.read(cx).pane(&id).map(|p| p.kind.clone())));
    check.expect("a press on the page makes its group active", active.as_deref() == Some("browser"), format!("{active:?}"));
    // The page's title (its tab's label) and the pointer as they will be
    // when the chrome is compared after.
    run.script("document.title = 'zen'", cx);
    let viewport = run.viewport(cx);
    run.hover(f32::from(viewport.width) / 2., f32::from(viewport.height) / 2., cx);
    run.frames(500, cx).await;
    let before_buttons = buttons(ns);
    let before_bounds = cx.update(|cx| browser.read(cx).page_bounds_for_test());
    let before_arrangement = cx.update(|cx| workspace.read(cx).arrangement_for_check());
    let before_column = cx.update(|cx| browser.read(cx).scrollbar_column_for_test());
    let viewport = run.viewport(cx);
    let (w, h) = (f32::from(viewport.width), f32::from(viewport.height));
    // The ribbon and the tab strip: every 4 pt of the ribbon's column and
    // of the top row (the page's area aside).
    let chrome_points: Vec<(f32, f32)> =
        (0..(h as usize / 4)).map(|i| (20., i as f32 * 4. + 2.)).chain((0..(w as usize / 4)).map(|i| (i as f32 * 4. + 2., 12.))).collect();
    let before_chrome = pixels_at(ns, viewport, &chrome_points).unwrap_or_default();
    log::info!("zen: before: buttons {before_buttons:?}, page {before_bounds:?}, column {before_column}, {before_arrangement}");
    check.expect("before: the page has its scrollbar column", before_column, "");
    run.picture("before");

    // Round 1: ⌃⌘Z in.
    mac::post_key_with(ns, 6, "z", CONTROL | mac::CMD);
    let (frames, ms, seen) = run.settle(true, cx).await;
    log::info!("zen: ⌃⌘Z: settled in {frames} frames, {ms:.0} ms");
    check.expect(
        "⌃⌘Z: while it grows, the pane shows the page's background",
        seen.is_ok(),
        seen.err().unwrap_or_else(|| format!("{frames} frames")),
    );
    run.check_in("⌃⌘Z", &mut check, cx).await;
    let kept = cx.update(|cx| browser.read(cx).page_state().lock().unwrap().url.clone());
    run.picture("in");

    // The corner.
    run.click(w / 2., h / 2.);
    run.frames(300, cx).await;
    mac::send_mouse(ns, mac::MouseKind::Moved, (w - 30.) as f64, 30.);
    run.frames(500, cx).await;
    let (_, _, _, _, opacity) = run.zen(cx);
    let viewport = run.viewport(cx);
    let button_center = (w - 26., 26.);
    let under = pixels_at(ns, viewport, &[button_center]).unwrap_or_default();
    check.expect(
        "the corner reveals the exit button",
        opacity >= 0.99 && under.first().is_some_and(|c| !close(*c, PAGE_BG)),
        format!(
            "opacity {opacity:.2}, pixel {:?}, over a native view {}",
            under.first().map(|c| hex(*c)),
            over_native_view(ns, button_center.0 as f64, button_center.1 as f64)
        ),
    );
    run.picture("corner");
    // A press in the corner beside the button, and where the titlebar was.
    for (name, x, y) in [
        ("beside the exit button", w - 60., 20.),
        ("where the titlebar was", w / 2., 8.),
        ("where the window's buttons were", 20f32, 12f32),
    ] {
        run.script("document.title = 'idle'", cx);
        run.frames(100, cx).await;
        mac::send_mouse(ns, mac::MouseKind::Down, x as f64, y as f64);
        mac::send_mouse(ns, mac::MouseKind::Up, x as f64, y as f64);
        run.frames(300, cx).await;
        let title = run.title(cx);
        check.expect(&format!("a press {name} reaches the page"), title == format!("down:{},{}", x.round(), y.round()), &title);
    }
    mac::send_mouse(ns, mac::MouseKind::Moved, (w / 2.) as f64, (h / 2.) as f64);
    run.frames(500, cx).await;
    let (_, _, _, _, opacity) = run.zen(cx);
    check.expect("leaving the corner fades the button out", opacity == 0., format!("opacity {opacity:.2}"));
    // The pointer moving over the page outside the corner builds nothing
    // of the workspace (its listener only watches).
    {
        use crate::host::perf::{ENABLED, RENDERS};
        RENDERS.lock().unwrap().clear();
        ENABLED.store(true, Ordering::Relaxed);
        for step in 0..20 {
            mac::send_mouse(ns, mac::MouseKind::Moved, (w / 3. + step as f32 * 20.) as f64, (h / 2.) as f64);
            mac::draw_frame(ns);
            run.wait(8, cx).await;
        }
        ENABLED.store(false, Ordering::Relaxed);
        let renders = RENDERS.lock().unwrap().len();
        check.expect(
            "moving over the page in Zen mode builds no workspace",
            renders == 0,
            format!("{renders} workspace renders in 20 moves"),
        );
    }

    // Element fullscreen inside Zen mode; Escape leaves it, not Zen mode.
    run.click(280., 180.);
    let mut fullscreen = false;
    for _ in 0..60 {
        run.frames(50, cx).await;
        fullscreen = state.lock().unwrap().scroll.is_some_and(|m| m.fullscreen);
        if fullscreen {
            break;
        }
    }
    let (on, ..) = run.zen(cx);
    check.expect("an element goes fullscreen inside Zen mode", fullscreen && on, format!("title {}", run.title(cx)));
    run.picture("element-fullscreen");
    mac::post_key_with(ns, 53, "\u{1b}", 0);
    let mut left = false;
    for _ in 0..60 {
        run.frames(50, cx).await;
        left = state.lock().unwrap().scroll.is_some_and(|m| !m.fullscreen);
        if left {
            break;
        }
    }
    let (on, ..) = run.zen(cx);
    check.expect("Escape leaves element fullscreen and Zen mode stays", left && on, format!("left fullscreen {left}, Zen mode {on}"));

    // AppKit's resize band, at each corner and edge.
    count_live_resizes(ns);
    let start = frame(ns);
    let (fw, fh) = (start.size.width, start.size.height);
    let probes: [(&str, f64, f64, f64, f64); 8] = [
        ("bottom-right corner", fw - 3., fh - 3., 12., 12.),
        ("right edge", fw - 1.5, fh / 2., 12., 0.),
        ("bottom edge", fw * 0.6, fh - 1.5, 0., 12.),
        ("top-right corner", fw - 3., 3., 12., -12.),
        ("bottom-left corner", 3., fh - 3., -12., 12.),
        ("left edge", 1.5, fh / 2., -12., 0.),
        ("top-left corner", 3., 3., -12., -12.),
        ("top edge", fw * 0.6, 1., 0., -12.),
    ];
    for (name, x, y, dx, dy) in probes {
        run.script("document.title = 'idle'", cx);
        run.frames(60, cx).await;
        let hit = frame_hit(ns, x, y);
        let resizes = LIVE_RESIZES.load(Ordering::Relaxed);
        let before = frame(ns);
        post_mouse(ns, DRAGGED, x + dx, y + dy, 1);
        post_mouse(ns, UP, x + dx, y + dy, 1);
        mac::send_mouse(ns, mac::MouseKind::Down, x, y);
        let _ = drain_mouse_events();
        run.wait(150, cx).await;
        let resized = LIVE_RESIZES.load(Ordering::Relaxed) > resizes;
        let title = run.title(cx);
        check.expect(
            &format!("the {name} resizes the window"),
            hit == "frame" && resized && !title.starts_with("down:"),
            format!("frame view hit {hit}; live resize {resized}; page title {title}"),
        );
        set_frame(ns, before);
        run.frames(80, cx).await;
    }
    set_frame(ns, start);
    // A resized window: the page still fills it, the buttons stay hidden.
    mac::set_content_size(ns, (w + 120.) as f64, (h + 60.) as f64);
    run.frames(200, cx).await;
    let grown = run.viewport(cx);
    let bounds = run.page_caught_up(cx).await;
    check.expect(
        "a resized window: the page fills it, the buttons stay hidden",
        bounds == Some(Bounds::new(point(px(0.), px(0.)), grown)) && buttons(ns).iter().all(|(h, _, _)| *h),
        format!("{bounds:?}, window {grown:?}"),
    );
    mac::set_content_size(ns, w as f64, h as f64);
    run.frames(200, cx).await;
    let _ = run.page_caught_up(cx).await;

    // Tabs: a new tab shows full-window, ⌃Tab brings the page back.
    let page_id = run.zen(cx).3;
    // A launcher tab (⌘T opens the launcher popup, which adds no tab).
    let _ = window.update(cx, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.open_launcher_tab(None, window, cx);
        })
    });
    run.frames(400, cx).await;
    let (on, _, settled, shown, _) = run.zen(cx);
    let kind = |id: &Option<String>, cx: &mut AsyncApp| {
        id.as_ref().and_then(|id| cx.update(|cx| workspace.read(cx).pane(id).map(|p| p.kind.clone())))
    };
    let launcher = shown.clone();
    check.expect(
        "a new launcher tab shows in Zen mode",
        on && settled && kind(&shown, cx).as_deref() == Some("launcher"),
        format!("{:?}", kind(&shown, cx)),
    );
    run.picture("new-tab");
    let _ = window.update(cx, |_, window, cx| window.dispatch_keystroke(Keystroke::parse("ctrl-tab").unwrap(), cx));
    run.frames(300, cx).await;
    let bounds = run.page_caught_up(cx).await;
    run.script("document.title = 'marker:' + window.__zen", cx);
    run.frames(300, cx).await;
    let (on, _, _, shown, _) = run.zen(cx);
    check.expect(
        "⌃Tab brings the page back full-window, not reloaded",
        on && shown == page_id && bounds == Some(Bounds::new(point(px(0.), px(0.)), viewport)) && run.title(cx) == "marker:kept",
        format!("showing {shown:?}, bounds {bounds:?}, title {}", run.title(cx)),
    );
    let _ = window.update(cx, |_, window, cx| window.dispatch_keystroke(Keystroke::parse("f6").unwrap(), cx));
    run.frames(300, cx).await;
    let (on, _, _, shown, _) = run.zen(cx);
    let rect = cx.update(|cx| workspace.read(cx).zen_rect_for_check());
    check.expect(
        "F6 shows the next group's pane full-window",
        on && shown != page_id && rect == Some(Bounds::new(point(px(0.), px(0.)), viewport)),
        format!("{:?} in {rect:?}", kind(&shown, cx)),
    );
    run.picture("note");
    let _ = window.update(cx, |_, window, cx| window.dispatch_keystroke(Keystroke::parse("shift-f6").unwrap(), cx));
    run.frames(300, cx).await;
    // The new tab again, closed: the page takes over.
    let _ = window.update(cx, |_, window, cx| window.dispatch_keystroke(Keystroke::parse("ctrl-tab").unwrap(), cx));
    run.frames(300, cx).await;
    let showing_launcher = run.zen(cx).3 == launcher;
    mac::post_key_with(ns, 13, "w", mac::CMD);
    run.frames(400, cx).await;
    let bounds = run.page_caught_up(cx).await;
    let (on, _, _, shown, _) = run.zen(cx);
    check.expect(
        "⌘W on a tab in Zen mode shows the one taking over",
        showing_launcher && on && shown == page_id && bounds == Some(Bounds::new(point(px(0.), px(0.)), viewport)),
        format!("launcher shown first {showing_launcher}; then {shown:?}, bounds {bounds:?}"),
    );

    // Out by the corner's button.
    mac::send_mouse(ns, mac::MouseKind::Moved, button_center.0 as f64, button_center.1 as f64);
    run.frames(500, cx).await;
    run.script("document.title = 'idle'", cx);
    run.frames(100, cx).await;
    log::info!(
        "zen: exit button: over a native view {}, opacity {:.2}",
        over_native_view(ns, button_center.0 as f64, button_center.1 as f64),
        run.zen(cx).4
    );
    mac::send_mouse(ns, mac::MouseKind::Down, button_center.0 as f64, button_center.1 as f64);
    run.frames(30, cx).await;
    mac::send_mouse(ns, mac::MouseKind::Up, button_center.0 as f64, button_center.1 as f64);
    log::info!("zen: exit button clicked; the page's title {}", run.title(cx));
    let (frames, ms, _) = run.settle(false, cx).await;
    let (on, ..) = run.zen(cx);
    check.expect("a click on the exit button leaves Zen mode", !on, format!("settled in {frames} frames, {ms:.0} ms"));
    let restored = |run: &Run, check: &mut Check, round: &str, cx: &mut AsyncApp| {
        let after = buttons(run.ns);
        check.expect(&format!("{round}: the window's buttons are as they were"), after == before_buttons, format!("{after:?}"));
        let arrangement = cx.update(|cx| run.workspace.read(cx).arrangement_for_check());
        check.expect(&format!("{round}: the arrangement is as it was"), arrangement == before_arrangement, &arrangement);
    };
    restored(&run, &mut check, "out by the button", cx);
    run.hover(w / 2., h / 2., cx);
    // The page's title as it was, for its tab.
    run.script("document.title = 'zen'", cx);
    run.frames(1500, cx).await;
    let bounds = run.page_caught_up(cx).await;
    let (zen, chrome) = cx.update(|cx| browser.read(cx).zen_for_test());
    let column = cx.update(|cx| browser.read(cx).scrollbar_column_for_test());
    check.expect(
        "out by the button: the page's bounds, toolbar and column are as they were",
        bounds == before_bounds && !zen && chrome == 1. && column == before_column,
        format!("{bounds:?}, zen {zen}, toolbar {chrome}, column {column}"),
    );
    let after_chrome = pixels_at(ns, viewport, &chrome_points).unwrap_or_default();
    let changed: Vec<String> = chrome_points
        .iter()
        .zip(before_chrome.iter().zip(&after_chrome))
        .filter(|(_, (a, b))| !close(**a, **b))
        .take(6)
        .map(|(p, (a, b))| format!("{p:?} {} -> {}", hex(*a), hex(*b)))
        .collect();
    check.expect(
        "out by the button: the ribbon and tab strip look as they did",
        !after_chrome.is_empty() && changed.is_empty(),
        format!("{} points; changed {changed:?}", chrome_points.len()),
    );
    let url = state.lock().unwrap().url.clone();
    check.expect("the page stayed loaded throughout", url == kept, &url);
    run.picture("out");

    // Round 2: the page's ⋯ menu in (Reload, then Zen mode), ⌃⌘Z out.
    run.reset(cx).await;
    match cx.update(|cx| browser.read(cx).more_button_for_test()) {
        Some(more) => {
            let center = more.center();
            run.click(f32::from(center.x), f32::from(center.y));
            run.frames(300, cx).await;
            run.picture("more-menu");
            for (code, text) in [(125u16, "\u{f701}"), (125, "\u{f701}"), (36, "\r")] {
                mac::post_key_with(ns, code, text, 0);
                run.frames(60, cx).await;
            }
            let (frames, ms, seen) = run.settle(true, cx).await;
            log::info!("zen: ⋯ menu: settled in {frames} frames, {ms:.0} ms");
            check.expect("⋯ menu: while it grows, the pane shows the page's background", seen.is_ok(), seen.err().unwrap_or_default());
            run.check_in("⋯ menu", &mut check, cx).await;
        }
        None => check.expect("⋯ menu: its button", false, "not laid out"),
    }
    mac::post_key_with(ns, 6, "z", CONTROL | mac::CMD);
    let _ = run.settle(false, cx).await;
    let (on, ..) = run.zen(cx);
    check.expect("⌃⌘Z leaves Zen mode", !on, "");
    restored(&run, &mut check, "out by ⌃⌘Z", cx);

    // Round 3: the page's group maximized; View → Zen Mode in and out.
    run.reset(cx).await;
    let _ = window.update(cx, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            if let Some(group) = workspace.active_group() {
                workspace.toggle_maximize(&group, window, cx);
            }
        })
    });
    run.frames(600, cx).await;
    let maximized_bounds = run.page_caught_up(cx).await;
    let maximized = cx.update(|cx| workspace.read(cx).arrangement_for_check());
    let item = perform_menu("View", "Zen Mode");
    run.frames(60, cx).await;
    let (frames, ms, seen) = run.settle(true, cx).await;
    log::info!("zen: View menu ({item:?}): settled in {frames} frames, {ms:.0} ms");
    check.expect(
        "View → Zen Mode: the menu item exists, with ⌃⌘Z",
        item.as_deref().is_some_and(|i| i.starts_with("\"z\"")),
        format!("{item:?}"),
    );
    check.expect(
        "View → Zen Mode from a maximized group: it grows with the page's background",
        seen.is_ok(),
        seen.err().unwrap_or_default(),
    );
    run.check_in("View menu", &mut check, cx).await;
    let _ = perform_menu("View", "Zen Mode");
    run.frames(60, cx).await;
    let _ = run.settle(false, cx).await;
    let bounds = run.page_caught_up(cx).await;
    let after = cx.update(|cx| workspace.read(cx).arrangement_for_check());
    let (on, ..) = run.zen(cx);
    check.expect(
        "View → Zen Mode again leaves it, the group still maximized",
        !on && after == maximized && bounds == maximized_bounds,
        format!("{after}; page {bounds:?} (was {maximized_bounds:?})"),
    );

    crate::dark_mode::update(false, |settings| settings.enabled = true);
    log::info!("zen: {} passed, {} failed {:?}", check.passed, check.failed.len(), check.failed);
}
