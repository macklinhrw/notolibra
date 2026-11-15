//! `NOTOLIBRA_WINDOW_TEST=1`: the window's own controls, over the browser
//! page and over gpui content, in a hidden window (native/README.md, Pane
//! workspace → Window controls).
//!
//! - **Main thread:** from launch, a probe thread asks the main queue for a
//!   turn every 20 ms. A turn that waits 50 ms or more is a stall: clicks
//!   and drags on the window wait as long. The run logs them with their
//!   time since launch (`NOTOLIBRA_STALL_LOG=1` logs them in any run).
//! - **Resize:** AppKit resizes a window from a band inside its frame
//!   along the edges and corners (on macOS 26 about 2 pt at the top, 3 to
//!   4 pt at the other edges and 10 pt at the corners). At each corner and
//!   edge, the frame view's hit test must claim the point, and a press
//!   there, with a drag posted after it, must start AppKit's live resize
//!   and never reach the page. Checked as soon as the window opens and again once
//!   the page has loaded.
//! - **Double-clicks:** on a corner's resize band (over the page and over
//!   gpui) AppKit extends the window to the screen's edges; `performZoom:`
//!   and a double-click on the titlebar's empty space zoom it. AppKit puts
//!   a zoomed window on a screen, so the window is transparent, shadowless
//!   and click-through for these steps, then goes back off-screen.
//!
//! `NOTOLIBRA_WINDOW_TEST=session` instead writes a saved layout like the
//! one in Macklin's report (six notes and a Twitch tab, active) for
//! `NOTOLIBRA_VAULT` into `NOTOLIBRA_LAYOUT_DIR` and quits; the next run
//! with the same two restores it at launch.
//!
//! Real AppKit events go through the window (`sendEvent:`), never the
//! window server, so the pointer is never moved. Logs `window: PASS`/`FAIL`
//! lines and a summary.

use crate::browser_pane::BrowserPane;
use crate::capture::mac;
use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use objc2::{msg_send, runtime::AnyObject};
use objc2_foundation::{NSPoint, NSRect};
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// When the process started, for the stall log.
static LAUNCH: OnceLock<Instant> = OnceLock::new();
/// Main-thread stalls: seconds since launch when the probe was sent, and
/// how long it waited, in milliseconds.
static STALLS: Mutex<Vec<(f64, f64)>> = Mutex::new(Vec::new());

/// Starts the main-thread probe, for `NOTOLIBRA_WINDOW_TEST` and
/// `NOTOLIBRA_STALL_LOG`. Call it first thing in `main`.
pub fn watch_main_thread() {
    let log_all = std::env::var_os("NOTOLIBRA_STALL_LOG").is_some();
    if !log_all && std::env::var_os("NOTOLIBRA_WINDOW_TEST").is_none() {
        return;
    }
    let launch = *LAUNCH.get_or_init(Instant::now);
    unsafe extern "C" {
        static _dispatch_main_q: std::ffi::c_void;
        fn dispatch_async_f(
            queue: *const std::ffi::c_void,
            context: *mut std::ffi::c_void,
            work: unsafe extern "C" fn(*mut std::ffi::c_void),
        );
    }
    unsafe extern "C" fn answer(context: *mut std::ffi::c_void) {
        // SAFETY: the sender boxed below, consumed once.
        let sender = unsafe { Box::from_raw(context as *mut std::sync::mpsc::Sender<Instant>) };
        let _ = sender.send(Instant::now());
    }
    std::thread::Builder::new()
        .name("main-thread-probe".into())
        .spawn(move || {
            loop {
                let (sender, receiver) = std::sync::mpsc::channel::<Instant>();
                let sent = Instant::now();
                let context = Box::into_raw(Box::new(sender)) as *mut std::ffi::c_void;
                // SAFETY: the main queue outlives the process; `answer` frees the context.
                unsafe { dispatch_async_f(&raw const _dispatch_main_q, context, answer) };
                let Ok(answered) = receiver.recv() else { return };
                let waited = answered.duration_since(sent);
                if waited >= Duration::from_millis(50) {
                    let at = sent.duration_since(launch).as_secs_f64();
                    let ms = waited.as_secs_f64() * 1000.;
                    STALLS.lock().unwrap().push((at, ms));
                    if log_all {
                        log::warn!("main thread: stalled {ms:.0} ms at {at:.2} s after launch");
                    }
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        })
        .expect("start the main-thread probe");
}

fn since_launch() -> f64 {
    LAUNCH.get().map_or(0., |launch| launch.elapsed().as_secs_f64())
}

struct Check {
    passed: usize,
    failed: Vec<String>,
}

impl Check {
    fn expect(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        if ok {
            log::info!("window: PASS {name}: {detail}");
            self.passed += 1;
        } else {
            log::error!("window: FAIL {name}: {detail}");
            self.failed.push(name.to_owned());
        }
    }
}

/// `NOTOLIBRA_WINDOW_TEST=session`: the saved layout Macklin's report had at
/// launch, for `vault`, in `dir` (`workspace::store`'s file name).
pub fn write_session(vault: &std::path::Path, dir: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    use sha2::Digest as _;
    let vault = vault.canonicalize()?;
    let hash = sha2::Sha256::digest(vault.to_string_lossy().as_bytes());
    let name: String = hash.iter().take(12).map(|b| format!("{b:02x}")).collect();
    let mut notes: Vec<String> = std::fs::read_dir(&vault)?
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.ends_with(".md"))
        .collect();
    notes.sort();
    notes.truncate(6);
    let mut panels = serde_json::Map::new();
    let mut views = Vec::new();
    for (i, note) in notes.iter().enumerate() {
        let id = format!("note-{i}");
        let pane = pane_layout::layout::PaneDescriptor::note(note, true).to_value();
        panels.insert(id.clone(), serde_json::json!({ "id": id, "contentComponent": "pane", "params": { "pane": pane } }));
        views.push(id);
    }
    let pane = pane_layout::layout::PaneDescriptor::browser("https://www.twitch.tv/").to_value();
    panels.insert("page".into(), serde_json::json!({ "id": "page", "contentComponent": "pane", "params": { "pane": pane } }));
    views.push("page".into());
    let layout = serde_json::json!({
        "version": 1,
        "vault": vault.to_string_lossy(),
        "layout": {
            "panels": panels,
            "grid": { "root": { "type": "branch", "data": [{ "type": "leaf", "data": { "id": "group", "views": views, "activeView": "page" }, "size": 1400 }] }, "width": 1400, "height": 860, "orientation": "HORIZONTAL" },
            "activeGroup": "group"
        },
        "paneToggleTargets": {}
    });
    std::fs::create_dir_all(dir)?;
    let file = dir.join(format!("{name}.json"));
    std::fs::write(&file, serde_json::to_string_pretty(&layout).unwrap_or_default())?;
    Ok(file)
}

/// The window's frame (AppKit coordinates).
pub(crate) fn frame(ns: *mut AnyObject) -> NSRect {
    // SAFETY: a live NSWindow, on the main thread.
    unsafe { msg_send![ns, frame] }
}

pub(crate) fn set_frame(ns: *mut AnyObject, frame: NSRect) {
    // SAFETY: as above.
    unsafe {
        let _: () = msg_send![ns, setFrame: frame, display: true];
    }
}

/// What the window's frame view (AppKit's own hit test, the one that
/// starts resizes) finds at `x`, `y` (top-left window coordinates): the
/// frame itself, the content view or something in it, or another view.
pub(crate) fn frame_hit(ns: *mut AnyObject, x: f64, y: f64) -> String {
    // SAFETY: AppKit calls on the main thread with a live window.
    unsafe {
        let content: *mut AnyObject = msg_send![ns, contentView];
        let frame_view: *mut AnyObject = msg_send![content, superview];
        let bounds: NSRect = msg_send![frame_view, bounds];
        let point = NSPoint::new(x, bounds.size.height - y);
        let hit: *mut AnyObject = msg_send![frame_view, hitTest: point];
        if hit.is_null() {
            return "nothing".into();
        }
        if hit == frame_view {
            return "frame".into();
        }
        let inside: bool = msg_send![hit, isDescendantOf: content];
        if inside {
            return "content".into();
        }
        let name: *mut AnyObject = msg_send![hit, className];
        let text: *const std::ffi::c_char = msg_send![name, UTF8String];
        format!("titlebar ({})", std::ffi::CStr::from_ptr(text).to_string_lossy())
    }
}

/// Whether the content view's hit test at `x`, `y` (top-left window
/// coordinates) finds a native view (the page's surface) rather than gpui's.
pub(crate) fn over_native_view(ns: *mut AnyObject, x: f64, y: f64) -> bool {
    // SAFETY: AppKit calls on the main thread with a live window.
    unsafe {
        let content: *mut AnyObject = msg_send![ns, contentView];
        let bounds: NSRect = msg_send![content, bounds];
        let hit: *mut AnyObject = msg_send![content, hitTest: NSPoint::new(x, bounds.size.height - y)];
        if hit.is_null() {
            return false;
        }
        let name: *mut AnyObject = msg_send![hit, className];
        let text: *const std::ffi::c_char = msg_send![name, UTF8String];
        !matches!(std::ffi::CStr::from_ptr(text).to_str(), Ok("GPUIView" | "GPUIOverlayView"))
    }
}

/// Posts a left-button event with `clicks` to the application's queue,
/// at top-left window coordinates.
pub(crate) fn post_mouse(ns: *mut AnyObject, kind: usize, x: f64, y: f64, clicks: isize) {
    // SAFETY: AppKit calls on the main thread with a live window.
    unsafe {
        let content: *mut AnyObject = msg_send![ns, contentView];
        let bounds: NSRect = msg_send![content, bounds];
        let number: isize = msg_send![ns, windowNumber];
        let event: *mut AnyObject = msg_send![
            objc2::class!(NSEvent),
            mouseEventWithType: kind,
            location: NSPoint::new(x, bounds.size.height - y),
            modifierFlags: 0usize,
            timestamp: 0f64,
            windowNumber: number,
            context: std::ptr::null::<AnyObject>(),
            eventNumber: 0isize,
            clickCount: clicks,
            pressure: 1f32
        ];
        if !event.is_null() {
            let app: *mut AnyObject = msg_send![objc2::class!(NSApplication), sharedApplication];
            let _: () = msg_send![app, postEvent: event, atStart: false];
        }
    }
}

/// Takes the mouse events waiting in the application's queue, returning
/// their types.
pub(crate) fn drain_mouse_events() -> Vec<usize> {
    let mut types = Vec::new();
    // SAFETY: AppKit calls on the main thread.
    unsafe {
        let app: *mut AnyObject = msg_send![objc2::class!(NSApplication), sharedApplication];
        let mode = objc2_foundation::NSString::from_str("kCFRunLoopDefaultMode");
        // Left button down, up, dragged and mouse moved.
        let mask: u64 = (1 << 1) | (1 << 2) | (1 << 6) | (1 << 5);
        loop {
            let event: *mut AnyObject =
                msg_send![app, nextEventMatchingMask: mask, untilDate: std::ptr::null::<AnyObject>(), inMode: &*mode, dequeue: true];
            if event.is_null() || types.len() > 20 {
                break;
            }
            let kind: usize = msg_send![event, type];
            types.push(kind);
        }
    }
    types
}

pub(crate) const DRAGGED: usize = 6;
pub(crate) const UP: usize = 2;

/// Makes the window transparent, shadowless and click-through while AppKit
/// moves it on screen (zooming, filling to an edge), so it stays out of
/// sight; it goes back off-screen after. Cloaked, it moves onto the main
/// screen (40 pt in from its visible frame's bottom-left), so AppKit zooms
/// and fills against a screen: the hidden window is wholly off-screen since
/// October 19, 2026 (`capture::mac::move_offscreen`), and a fill computed
/// from there asked Metal for a 16552-pixel-high texture and aborted.
fn cloak(ns: *mut AnyObject, on: bool) {
    // SAFETY: as above.
    unsafe {
        let _: () = msg_send![ns, setAlphaValue: if on { 0f64 } else { 1f64 }];
        let _: () = msg_send![ns, setHasShadow: !on];
        let _: () = msg_send![ns, setIgnoresMouseEvents: on];
        let screen: *mut AnyObject = msg_send![objc2::class!(NSScreen), mainScreen];
        if on && !screen.is_null() {
            let visible: NSRect = msg_send![screen, visibleFrame];
            let _: () = msg_send![ns, setFrameOrigin: objc2_foundation::NSPoint::new(visible.origin.x + 40., visible.origin.y + 40.)];
        }
    }
}

/// The page under test: the browser pane whose page is laid out.
fn page(workspace: &Entity<PaneWorkspace>, cx: &mut AsyncApp) -> Option<(Entity<BrowserPane>, Bounds<Pixels>)> {
    cx.update(|cx| {
        let browser = workspace.read(cx).first_browser()?;
        let bounds = browser.read(cx).page_bounds_for_test()?;
        Some((browser, bounds))
    })
}

/// Records presses that reach the page (`window.__presses`), shown in its
/// title.
const PRESS_SCRIPT: &str = "window.__presses=0;addEventListener('mousedown',e=>{window.__presses++;document.title='pressed:'+Math.round(e.clientX)+','+Math.round(e.clientY)},true)";

/// Live resizes AppKit began on the window (`count_live_resizes`).
pub(crate) static LIVE_RESIZES: AtomicUsize = AtomicUsize::new(0);

/// Counts the window's `NSWindowWillStartLiveResizeNotification`s in
/// `LIVE_RESIZES` (once per run).
pub(crate) fn count_live_resizes(ns: *mut AnyObject) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    type Callback = unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_void, *const c_void, *const c_void);
    unsafe extern "C" {
        fn CFNotificationCenterGetLocalCenter() -> *mut c_void;
        fn CFNotificationCenterAddObserver(
            center: *mut c_void,
            observer: *const c_void,
            callback: Callback,
            name: *const c_void,
            object: *const c_void,
            behavior: isize,
        );
    }
    unsafe extern "C" fn began(_: *mut c_void, _: *mut c_void, _: *const c_void, _: *const c_void, _: *const c_void) {
        LIVE_RESIZES.fetch_add(1, Ordering::Relaxed);
    }
    ONCE.call_once(|| {
        let name = objc2_foundation::NSString::from_str("NSWindowWillStartLiveResizeNotification");
        // SAFETY: the local center delivers NSNotificationCenter's
        // notifications; the name is retained by the center, and the
        // window outlives the run. 4: deliver immediately.
        unsafe {
            CFNotificationCenterAddObserver(
                CFNotificationCenterGetLocalCenter(),
                &LIVE_RESIZES as *const AtomicUsize as *const c_void,
                began,
                objc2::rc::Retained::as_ptr(&name) as *const c_void,
                ns as *const c_void,
                4,
            );
        }
    });
}

/// Presses at each corner and edge with a drag posted after, and checks
/// that AppKit resized the window from there.
async fn resize_from_edges(stage: &str, workspace: &Entity<PaneWorkspace>, window: AnyWindowHandle, check: &mut Check, cx: &mut AsyncApp) {
    let Some(ns) = mac::ns_window_of(window, cx) else {
        check.expect(&format!("{stage}: window"), false, "no NSWindow");
        return;
    };
    count_live_resizes(ns);
    let page = page(workspace, cx);
    let state = page.as_ref().map(|(browser, _)| cx.update(|cx| browser.read(cx).page_state()));
    if let Some((browser, _)) = &page {
        cx.update(|cx| browser.read(cx).run_script(PRESS_SCRIPT));
        cx.background_executor().timer(Duration::from_millis(200)).await;
    }
    // Nothing of the run may show on screen meanwhile (`capture::screen_guard`).
    let watch = crate::capture::screen_guard::watch();
    let start = frame(ns);
    let (w, h) = (start.size.width, start.size.height);
    // Top-left window coordinates of each probe, and the drag (outward).
    let probes: [(&str, f64, f64, f64, f64); 8] = [
        ("bottom-right corner", w - 3., h - 3., 12., 12.),
        ("right edge", w - 1.5, h / 2., 12., 0.),
        ("bottom edge", w * 0.6, h - 1.5, 0., 12.),
        ("top-right corner", w - 3., 3., 12., -12.),
        ("bottom-left corner", 3., h - 3., -12., 12.),
        ("left edge", 1.5, h / 2., -12., 0.),
        ("top-left corner", 3., 3., -12., -12.),
        ("top edge", w * 0.6, 1., 0., -12.),
    ];
    for (name, x, y, dx, dy) in probes {
        let place = if over_native_view(ns, x, y) { "over the page" } else { "over gpui" };
        let hit = frame_hit(ns, x, y);
        let presses_before = state.as_ref().map(|s| s.lock().unwrap().title.to_string());
        let before = frame(ns);
        let resizes = LIVE_RESIZES.load(Ordering::Relaxed);
        // AppKit's resize loop takes the drag and release from the queue.
        post_mouse(ns, DRAGGED, x + dx, y + dy, 1);
        post_mouse(ns, UP, x + dx, y + dy, 1);
        let started = Instant::now();
        mac::send_mouse(ns, mac::MouseKind::Down, x, y);
        let held = started.elapsed();
        let after = frame(ns);
        // Whatever the press left of the drag and release (a press AppKit
        // didn't track leaves both), so the next probe starts clean.
        let left = drain_mouse_events();
        cx.background_executor().timer(Duration::from_millis(150)).await;
        // AppKit took the press when it began a live resize. (How far the
        // window then grows varies: AppKit's loop also reads the pointer's
        // real position, which the hidden run leaves alone.)
        let resized = LIVE_RESIZES.load(Ordering::Relaxed) > resizes;
        let presses_after = state.as_ref().map(|s| s.lock().unwrap().title.to_string());
        let reached_page = presses_after != presses_before && presses_after.as_deref().is_some_and(|t| t.starts_with("pressed:"));
        check.expect(
            &format!("{stage}: {name} ({place}) resizes the window"),
            hit == "frame" && resized && !reached_page,
            format!(
                "frame view hit: {hit}; live resize {resized}; size {:.0}x{:.0} -> {:.0}x{:.0}; page title {:?}; press handled in {:.0} ms; left in the queue {left:?}",
                before.size.width,
                before.size.height,
                after.size.width,
                after.size.height,
                presses_after.unwrap_or_default(),
                held.as_secs_f64() * 1000.
            ),
        );
        set_frame(ns, before);
        mac::draw_frame(ns);
        cx.background_executor().timer(Duration::from_millis(100)).await;
    }
    set_frame(ns, start);
    let shown = watch.finish(Duration::from_millis(300), cx).await;
    check.expect(
        &format!("{stage}: nothing on screen while resizing from the edges"),
        shown.is_ok(),
        shown.err().unwrap_or_else(|| "nothing".into()),
    );
}

/// A double-click in the resize band of a corner: AppKit extends the
/// window to the screen's edges there. The window is transparent and
/// click-through meanwhile, and goes back off-screen after.
async fn double_click_corners(window: AnyWindowHandle, check: &mut Check, cx: &mut AsyncApp) {
    let Some(ns) = mac::ns_window_of(window, cx) else { return };
    let start = frame(ns);
    let (w, h) = (start.size.width, start.size.height);
    for (name, x, y) in [("bottom-right corner", w - 3., h - 3.), ("top-right corner", w - 3., 3.)] {
        let place = if over_native_view(ns, x, y) { "over the page" } else { "over gpui" };
        cloak(ns, true);
        let before = frame(ns);
        for clicks in [1, 2] {
            // The release AppKit's tracking waits for.
            post_mouse(ns, UP, x, y, clicks);
            mac::send_mouse_clicks(ns, mac::MouseKind::Down, x, y, 0, clicks);
        }
        cx.background_executor().timer(Duration::from_millis(600)).await;
        let after = frame(ns);
        check.expect(
            &format!("a double-click on the {name} ({place}) extends the window"),
            after.size.width > before.size.width + 5. || after.size.height > before.size.height + 5.,
            format!("{:.0}x{:.0} -> {:.0}x{:.0}", before.size.width, before.size.height, after.size.width, after.size.height),
        );
        set_frame(ns, start);
        mac::move_offscreen(ns);
        cloak(ns, false);
        cx.background_executor().timer(Duration::from_millis(200)).await;
    }
}

/// Zooming: the zoom button is AppKit's and reachable, `performZoom:`
/// zooms, and a double-click on the titlebar's empty space does what the
/// user's `AppleActionOnDoubleClick` says (zoom or fill when unset). AppKit
/// keeps a zoomed window on a screen, so the window is cloaked meanwhile.
async fn zoom(window: AnyWindowHandle, check: &mut Check, cx: &mut AsyncApp) {
    let Some(ns) = mac::ns_window_of(window, cx) else { return };
    // SAFETY: AppKit calls on the main thread with a live window.
    let (button, zoomable) = unsafe {
        let button: *mut AnyObject = msg_send![ns, standardWindowButton: 2usize];
        let zoomable: bool = msg_send![ns, isZoomable];
        (button, zoomable)
    };
    let (enabled, center) = if button.is_null() {
        (false, None)
    } else {
        // SAFETY: as above.
        unsafe {
            let enabled: bool = msg_send![button, isEnabled];
            let bounds: NSRect = msg_send![button, bounds];
            let in_window: NSRect = msg_send![button, convertRect: bounds, toView: std::ptr::null::<AnyObject>()];
            let content: *mut AnyObject = msg_send![ns, contentView];
            let content_bounds: NSRect = msg_send![content, bounds];
            let height = content_bounds.size.height;
            (enabled, Some((in_window.origin.x + in_window.size.width / 2., height - (in_window.origin.y + in_window.size.height / 2.))))
        }
    };
    let hit = center.map(|(x, y)| frame_hit(ns, x, y)).unwrap_or_default();
    check.expect(
        "the zoom button is enabled and AppKit's hit test finds it",
        zoomable && enabled && hit.starts_with("titlebar"),
        format!("zoomable {zoomable}, enabled {enabled}, hit {hit} at {center:?}"),
    );

    let start = frame(ns);
    let zoomed = |after: NSRect| (after.size.width - start.size.width).abs() > 5. || (after.size.height - start.size.height).abs() > 5.;
    cloak(ns, true);
    // SAFETY: as above.
    unsafe {
        let _: () = msg_send![ns, performZoom: std::ptr::null::<AnyObject>()];
    }
    cx.background_executor().timer(Duration::from_millis(600)).await;
    let after = frame(ns);
    check.expect(
        "performZoom: zooms the window",
        zoomed(after),
        format!("{:.0}x{:.0} -> {:.0}x{:.0}", start.size.width, start.size.height, after.size.width, after.size.height),
    );
    set_frame(ns, start);
    // Back on the screen, still cloaked, for the next zoom.
    cloak(ns, true);
    cx.background_executor().timer(Duration::from_millis(200)).await;

    // A double-click on the ribbon's part of the titlebar, below the window
    // buttons (`workspace::render::titlebar_press`). Minimizing would
    // animate into the Dock, so that setting isn't tried.
    let action = double_click_action();
    let void = Some((crate::workspace::RIBBON / 2., crate::workspace::HEADER_HEIGHT - 8.))
        .filter(|(x, y)| frame_hit(ns, *x as f64, *y as f64) == "content");
    match (void, action.as_deref()) {
        (Some((x, y)), action) if action != Some("Minimize") => {
            // The first press would start a window-server move; the pane
            // check's counter takes it instead (`workspace::perf::DRIVEN`).
            crate::host::perf::DRIVEN.store(true, std::sync::atomic::Ordering::Relaxed);
            mac::send_mouse_clicks(ns, mac::MouseKind::Down, x as f64, y as f64, 0, 1);
            mac::send_mouse_clicks(ns, mac::MouseKind::Up, x as f64, y as f64, 0, 1);
            crate::host::perf::DRIVEN.store(false, std::sync::atomic::Ordering::Relaxed);
            mac::send_mouse_clicks(ns, mac::MouseKind::Down, x as f64, y as f64, 0, 2);
            mac::send_mouse_clicks(ns, mac::MouseKind::Up, x as f64, y as f64, 0, 2);
            cx.background_executor().timer(Duration::from_millis(800)).await;
            let after = frame(ns);
            let expected = action != Some("None");
            check.expect(
                "a double-click on the titlebar's empty space follows the system setting",
                zoomed(after) == expected,
                format!(
                    "setting {action:?}; at {x:.0},{y:.0}; {:.0}x{:.0} -> {:.0}x{:.0}",
                    start.size.width, start.size.height, after.size.width, after.size.height
                ),
            );
            set_frame(ns, start);
        }
        _ => log::info!("window: titlebar double-click not run (setting {action:?}, empty space {void:?})"),
    }
    mac::move_offscreen(ns);
    cloak(ns, false);
}

/// The user's titlebar double-click action, read as gpui reads it.
fn double_click_action() -> Option<String> {
    // SAFETY: Foundation calls on the main thread.
    unsafe {
        let defaults: *mut AnyObject = msg_send![objc2::class!(NSUserDefaults), standardUserDefaults];
        let domain = objc2_foundation::NSString::from_str("NSGlobalDomain");
        let dict: *mut AnyObject = msg_send![defaults, persistentDomainForName: &*domain];
        if dict.is_null() {
            return None;
        }
        let key = objc2_foundation::NSString::from_str("AppleActionOnDoubleClick");
        let value: *mut AnyObject = msg_send![dict, objectForKey: &*key];
        if value.is_null() {
            return None;
        }
        let text: *const std::ffi::c_char = msg_send![value, UTF8String];
        Some(std::ffi::CStr::from_ptr(text).to_string_lossy().into_owned())
    }
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, cx: &mut AsyncApp) {
    let mut check = Check { passed: 0, failed: Vec::new() };
    log::info!("window: check started {:.2} s after launch", since_launch());
    // At once: the page may not be loaded, or even laid out.
    resize_from_edges("at launch", &workspace, window, &mut check, cx).await;
    // Once the page has loaded and shows.
    for _ in 0..200 {
        if let Some((browser, _)) = page(&workspace, cx)
            && cx.update(|cx| {
                let (painted, revealed, framed) = browser.read(cx).reveal_state_for_test();
                painted && revealed && framed
            })
        {
            break;
        }
        if let Some(ns) = mac::ns_window_of(window, cx) {
            mac::draw_frame(ns);
        }
        cx.background_executor().timer(Duration::from_millis(100)).await;
    }
    log::info!("window: page shown {:.2} s after launch", since_launch());
    cx.background_executor().timer(Duration::from_millis(3000)).await;
    resize_from_edges("page shown", &workspace, window, &mut check, cx).await;
    // Zooming and filling animate inside AppKit's own loop, which the
    // probe sees as stalls; only those before them count.
    let animations = since_launch();
    double_click_corners(window, &mut check, cx).await;
    zoom(window, &mut check, cx).await;

    let stalls: Vec<(f64, f64)> = STALLS.lock().unwrap().iter().copied().filter(|(at, _)| *at < animations).collect();
    let longest = stalls.iter().map(|(_, ms)| *ms).fold(0., f64::max);
    let total: f64 = stalls.iter().map(|(_, ms)| *ms).sum();
    let listed: Vec<String> = stalls.iter().map(|(at, ms)| format!("{at:.2}s {ms:.0}ms")).collect();
    log::info!(
        "window: main-thread stalls of 50 ms or more in the first {animations:.1} s: {} (longest {longest:.0} ms, {total:.0} ms in all): {}",
        stalls.len(),
        listed.join(", ")
    );
    log::info!("window: {} passed, {} failed {:?}", check.passed, check.failed.len(), check.failed);
}
