//! `NOTOLIBRA_EDGES_TEST=1`: the page fills its pane edge to edge, in a
//! hidden window (native/README.md, Browser engine).
//!
//! - **Short page:** no scrollbar column; the window's pixels in the
//!   pane's first and last columns are the page's own background.
//! - **Long page:** the column shows; the page's edges are still its own.
//! - **Divider:** a press 1 pt inside the page's left edge drags the pane
//!   divider (the surface's input inset), and one 20 pt inside reaches the
//!   page.
//! - **Fullscreen:** an element of the page going fullscreen takes the
//!   column away.
//! - **Twitch:** with its live video, the window's edge columns match the
//!   page's own frame there, never a stray video colour.
//!
//! Real AppKit events go through the window, so input routing is what's
//! checked. Dark mode for web pages is switched off for the run, so the
//! local pages keep their own colours. Logs `edges: PASS`/`FAIL` lines and
//! a summary; pictures go beside the `NOTOLIBRA_CAPTURE` path.

use crate::browser_pane::BrowserPane;
use crate::capture::mac;
use gpui_kit::*;
use std::path::Path;
use std::time::Duration;

struct Check {
    passed: usize,
    failed: Vec<String>,
}

impl Check {
    fn expect(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        if ok {
            log::info!("edges: PASS {name}: {detail}");
            self.passed += 1;
        } else {
            log::error!("edges: FAIL {name}: {detail}");
            self.failed.push(name.to_owned());
        }
    }
}

/// The page colour of the local pages.
const PAGE_BG: [u8; 3] = [0xf4, 0xec, 0xd8];

fn local_page(long: bool) -> String {
    let height = if long { "5000px" } else { "auto" };
    let html = format!(
        "<!doctype html><title>edges</title><style>html,body{{margin:0;background:#f4ecd8;color:#222;font:16px sans-serif}}\
         body{{min-height:{height}}} #fs{{position:absolute;left:200px;top:120px;width:160px;height:40px}}</style>\
         <body><script>document.addEventListener('mousedown',e=>document.title='down:'+e.clientX)</script><p style='margin:60px 0 0 200px'>edge to edge</p>\
         <button id=fs onclick=\"document.documentElement.requestFullscreen().then(()=>document.title='fullscreen').catch(e=>document.title='fullscreen failed: '+e.message)\">fullscreen</button></body>"
    );
    format!("data:text/html,{}", html.replace('#', "%23").replace(' ', "%20"))
}

/// The window's pixels from the window server, as RGBA rows, with their
/// size in pixels.
pub fn window_pixels(ns_window: *mut objc2::runtime::AnyObject) -> Option<(Vec<u8>, usize, usize)> {
    use std::ffi::c_void;
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGWindowListCreateImage(rect: CGRect, option: u32, window: u32, image_option: u32) -> *mut c_void;
        fn CGImageGetWidth(image: *mut c_void) -> usize;
        fn CGImageGetHeight(image: *mut c_void) -> usize;
        fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
        fn CGBitmapContextCreate(
            data: *mut c_void,
            width: usize,
            height: usize,
            bits: usize,
            row: usize,
            space: *mut c_void,
            info: u32,
        ) -> *mut c_void;
        fn CGContextDrawImage(context: *mut c_void, rect: CGRect, image: *mut c_void);
        fn CGContextRelease(context: *mut c_void);
        fn CGColorSpaceRelease(space: *mut c_void);
        fn CGImageRelease(image: *mut c_void);
    }
    const INCLUDING_WINDOW: u32 = 1 << 3;
    const BOUNDS_IGNORE_FRAMING: u32 = 1 << 0;
    const PREMULTIPLIED_LAST: u32 = 1; // kCGImageAlphaPremultipliedLast, RGBA
    // SAFETY: CoreGraphics calls with objects released below; the buffer
    // outlives the context drawing into it.
    unsafe {
        let number: isize = objc2::msg_send![ns_window, windowNumber];
        let null = CGRect { x: f64::INFINITY, y: f64::INFINITY, w: 0., h: 0. };
        let image = CGWindowListCreateImage(null, INCLUDING_WINDOW, number as u32, BOUNDS_IGNORE_FRAMING);
        if image.is_null() {
            return None;
        }
        let (width, height) = (CGImageGetWidth(image), CGImageGetHeight(image));
        let mut pixels = vec![0u8; width * height * 4];
        let space = CGColorSpaceCreateDeviceRGB();
        let context = CGBitmapContextCreate(pixels.as_mut_ptr().cast(), width, height, 8, width * 4, space, PREMULTIPLIED_LAST);
        if !context.is_null() {
            CGContextDrawImage(context, CGRect { x: 0., y: 0., w: width as f64, h: height as f64 }, image);
            CGContextRelease(context);
        }
        CGColorSpaceRelease(space);
        CGImageRelease(image);
        (!context.is_null()).then_some((pixels, width, height))
    }
}

fn close(a: [u8; 3], b: [u8; 3], tolerance: i32) -> bool {
    a.iter().zip(b).all(|(x, y)| (*x as i32 - y as i32).abs() <= tolerance)
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// One sample of the page's edges: for each row, the window's pixel 1 pt
/// inside the page's left and right edges, and the page frame's own pixel
/// at the same place (BGRA frame, top-left at the page's origin).
struct EdgeSample {
    rows: Vec<(f32, [u8; 3], [u8; 3], Option<[u8; 3]>, Option<[u8; 3]>)>,
}

async fn sample_edges(browser: &Entity<BrowserPane>, window: AnyWindowHandle, cx: &mut AsyncApp) -> Option<EdgeSample> {
    let ns = mac::ns_window_of(window, cx)?;
    for _ in 0..3 {
        mac::draw_frame(ns);
        cx.background_executor().timer(Duration::from_millis(60)).await;
    }
    let bounds = cx.update(|cx| browser.read(cx).page_bounds_for_test())?;
    let viewport = window.update(cx, |_, window, _| window.viewport_size()).ok()?;
    let frame = cx.update(|cx| browser.read(cx).frame_pixels_for_test());
    let (pixels, width, height) = window_pixels(ns)?;
    let scale = width as f32 / f32::from(viewport.width);
    let at = |x: f32, y: f32| -> [u8; 3] {
        let (px_x, px_y) = (((x * scale) as usize).min(width - 1), ((y * scale) as usize).min(height - 1));
        let i = (px_y * width + px_x) * 4;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    let frame_at = |x: f32, y: f32| -> Option<[u8; 3]> {
        let (data, fw, fh) = frame.as_ref()?;
        let (fx, fy) = ((x * scale) as usize, (y * scale) as usize);
        if fx >= *fw || fy >= *fh {
            return None;
        }
        let i = (fy * fw + fx) * 4;
        Some([data[i + 2], data[i + 1], data[i]])
    };
    let left = f32::from(bounds.origin.x);
    let right = f32::from(bounds.origin.x + bounds.size.width);
    let top = f32::from(bounds.origin.y);
    let page_height = f32::from(bounds.size.height);
    let mut rows = Vec::new();
    let mut y = 40.;
    while y < page_height - 20. {
        let page_width = right - left;
        rows.push((y, at(left + 1., top + y), at(right - 1., top + y), frame_at(1., y), frame_at(page_width - 1., y)));
        y += 60.;
    }
    Some(EdgeSample { rows })
}

async fn load(browser: &Entity<BrowserPane>, url: &str, cx: &mut AsyncApp) {
    let state = cx.update(|cx| browser.read(cx).page_state());
    state.lock().unwrap().painted = false;
    cx.update(|cx| browser.read(cx).navigate(url));
    for _ in 0..100 {
        cx.background_executor().timer(Duration::from_millis(100)).await;
        let state = state.lock().unwrap();
        if !state.loading && state.painted && state.url.starts_with(&url[..url.len().min(20)]) {
            break;
        }
    }
    // The scrollbar column settles (`settle_scrollbar_column`).
    cx.background_executor().timer(Duration::from_millis(1600)).await;
}

fn save(window: AnyWindowHandle, path: &Path, name: &str, cx: &mut AsyncApp) {
    if let Some(ns) = mac::ns_window_of(window, cx) {
        mac::draw_frame(ns);
        let file = path.with_file_name(format!("{}-{name}.png", path.file_stem().unwrap_or_default().to_string_lossy()));
        let _ = mac::save_window_png(ns, &file);
    }
}

/// Every row's edge pixels against `expected`, or against the frame's own
/// pixels when `expected` is `None`.
fn edges_match(sample: &EdgeSample, expected: Option<[u8; 3]>) -> (bool, String) {
    let mut ok = !sample.rows.is_empty();
    let mut detail = Vec::new();
    for (y, left, right, frame_left, frame_right) in &sample.rows {
        let (want_left, want_right) = match expected {
            Some(color) => (Some(color), Some(color)),
            None => (*frame_left, *frame_right),
        };
        let good = want_left.is_some_and(|w| close(*left, w, 6)) && want_right.is_some_and(|w| close(*right, w, 6));
        ok &= good;
        if !good || detail.len() < 3 {
            detail.push(format!(
                "y {y}: left {} (page {}) right {} (page {})",
                hex(*left),
                want_left.map_or("-".into(), hex),
                hex(*right),
                want_right.map_or("-".into(), hex)
            ));
        }
    }
    (ok, format!("{} rows; {}", sample.rows.len(), detail.join("; ")))
}

pub async fn run(browser: Entity<BrowserPane>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let mut check = Check { passed: 0, failed: Vec::new() };
    crate::dark_mode::update(false, |settings| settings.enabled = false);
    let state = cx.update(|cx| browser.read(cx).page_state());
    let column = |cx: &mut AsyncApp| cx.update(|cx| browser.read(cx).scrollbar_column_for_test());

    let mode = std::env::var("NOTOLIBRA_EDGES_TEST").unwrap_or_default();
    // 1. A short page: no column, the page's colour at both edges.
    load(&browser, &local_page(false), cx).await;
    if mode == "press" {
        let ns = mac::ns_window_of(window, cx).unwrap();
        let start = cx.update(|cx| browser.read(cx).divider_x()).unwrap() as f64;
        let y = cx.update(|cx| browser.read(cx).page_bounds_for_test()).map_or(500., |b| f32::from(b.origin.y) + 300.) as f64;
        for (name, dx) in [("before", 20.), ("again", 30.)] {
            mac::send_mouse(ns, mac::MouseKind::Down, start + dx, y);
            cx.background_executor().timer(Duration::from_millis(60)).await;
            mac::send_mouse(ns, mac::MouseKind::Up, start + dx, y);
            cx.background_executor().timer(Duration::from_millis(400)).await;
            log::info!("edges: press {name}: title {}", state.lock().unwrap().title);
        }
        return;
    }
    if mode == "twitch" {
        twitch(&browser, window, path, &mut check, cx).await;
        log::info!("edges: {} passed, {} failed {:?}", check.passed, check.failed.len(), check.failed);
        return;
    }
    check.expect("short page: no scrollbar column", !column(cx), format!("metrics {:?}", state.lock().unwrap().scroll));
    match sample_edges(&browser, window, cx).await {
        Some(sample) => {
            let (ok, detail) = edges_match(&sample, Some(PAGE_BG));
            check.expect("short page: edges are the page", ok, detail);
        }
        None => check.expect("short page: edges are the page", false, "no picture"),
    }
    let reported = state.lock().unwrap().page_background;
    check.expect("page background reported by the page", reported == Some(PAGE_BG), format!("{reported:?}"));
    save(window, path, "short", cx);

    // 2. Divider: a press 1 pt inside the page's left edge drags the
    // divider; one 20 pt inside goes to the page. Nothing of the run may
    // show on screen meanwhile (`capture::screen_guard`).
    let watch = crate::capture::screen_guard::watch();
    let ns = mac::ns_window_of(window, cx).map(|p| p as usize);
    if let (Some(ns), Some(start)) = (ns, cx.update(|cx| browser.read(cx).divider_x())) {
        let ns = ns as *mut objc2::runtime::AnyObject;
        let y = cx.update(|cx| browser.read(cx).page_bounds_for_test()).map_or(500., |b| f32::from(b.origin.y) + 300.) as f64;
        let x = start as f64 + 1.;
        mac::send_mouse(ns, mac::MouseKind::Down, x, y);
        for step in 1..=10 {
            cx.background_executor().timer(Duration::from_millis(16)).await;
            mac::send_mouse(ns, mac::MouseKind::Dragged, x + step as f64 * 10., y);
            mac::draw_frame(ns);
        }
        mac::send_mouse(ns, mac::MouseKind::Up, x + 100., y);
        cx.background_executor().timer(Duration::from_millis(300)).await;
        mac::draw_frame(ns);
        let moved = cx.update(|cx| browser.read(cx).divider_x());
        check.expect(
            "a press inside the page's left edge drags the divider",
            moved.is_some_and(|m| (m - start - 100.).abs() <= 4.),
            format!("divider {start} -> {moved:?}"),
        );
        let title_before = state.lock().unwrap().title.clone();
        check.expect("that press didn't reach the page", !title_before.starts_with("down:"), &title_before);
        // Back, then a press further in.
        let back = moved.unwrap_or(start) as f64 + 1.;
        mac::send_mouse(ns, mac::MouseKind::Down, back, y);
        for step in 1..=10 {
            cx.background_executor().timer(Duration::from_millis(16)).await;
            mac::send_mouse(ns, mac::MouseKind::Dragged, back - step as f64 * 10., y);
            mac::draw_frame(ns);
        }
        mac::send_mouse(ns, mac::MouseKind::Up, back - 100., y);
        cx.background_executor().timer(Duration::from_millis(1200)).await;
        let start = cx.update(|cx| browser.read(cx).divider_x()).unwrap_or(start);
        mac::send_mouse(ns, mac::MouseKind::Down, start as f64 + 20., y);
        cx.background_executor().timer(Duration::from_millis(60)).await;
        mac::send_mouse(ns, mac::MouseKind::Up, start as f64 + 20., y);
        cx.background_executor().timer(Duration::from_millis(400)).await;
        let title = state.lock().unwrap().title.clone();
        check.expect("a press 20 pt inside reaches the page", title == "down:20", &title);
    } else {
        check.expect("divider", false, "no window or divider");
    }
    let shown = watch.finish(Duration::from_millis(300), cx).await;
    check.expect("nothing on screen while the divider drags", shown.is_ok(), shown.err().unwrap_or_else(|| "nothing".into()));

    // 3. A long page: the column shows, the edges are still the page's.
    load(&browser, &local_page(true), cx).await;
    check.expect("long page: scrollbar column", column(cx), format!("metrics {:?}", state.lock().unwrap().scroll));
    match sample_edges(&browser, window, cx).await {
        Some(sample) => {
            let (ok, detail) = edges_match(&sample, Some(PAGE_BG));
            check.expect("long page: edges are the page", ok, detail);
        }
        None => check.expect("long page: edges are the page", false, "no picture"),
    }
    save(window, path, "long", cx);

    // 4. Fullscreen: the column goes at once.
    if let Some(ns) = mac::ns_window_of(window, cx)
        && let Some(bounds) = cx.update(|cx| browser.read(cx).page_bounds_for_test())
    {
        let (x, y) = (f64::from(f32::from(bounds.origin.x)) + 280., f64::from(f32::from(bounds.origin.y)) + 140.);
        mac::send_mouse(ns, mac::MouseKind::Down, x, y);
        cx.background_executor().timer(Duration::from_millis(60)).await;
        mac::send_mouse(ns, mac::MouseKind::Up, x, y);
        cx.background_executor().timer(Duration::from_millis(800)).await;
        let metrics = state.lock().unwrap().scroll;
        let title = state.lock().unwrap().title.clone();
        check.expect(
            "fullscreen element: no scrollbar column",
            metrics.is_some_and(|m| m.fullscreen) && !column(cx),
            format!("title {title}; metrics {metrics:?}"),
        );
        save(window, path, "fullscreen", cx);
        cx.update(|cx| browser.read(cx).run_script("document.exitFullscreen && document.exitFullscreen().catch(() => {})"));
        cx.background_executor().timer(Duration::from_millis(1500)).await;
        check.expect("after fullscreen: the column again", column(cx), format!("metrics {:?}", state.lock().unwrap().scroll));
    }

    twitch(&browser, window, path, &mut check, cx).await;
    crate::dark_mode::update(false, |settings| settings.enabled = true);
    log::info!("edges: {} passed, {} failed {:?}", check.passed, check.failed.len(), check.failed);
}

/// 5. Twitch: the edges are the page's own pixels, whatever the video shows.
async fn twitch(browser: &Entity<BrowserPane>, window: AnyWindowHandle, path: &Path, check: &mut Check, cx: &mut AsyncApp) {
    let state = cx.update(|cx| browser.read(cx).page_state());
    let column = |cx: &mut AsyncApp| cx.update(|cx| browser.read(cx).scrollbar_column_for_test());
    log::info!("edges: loading Twitch");
    load(browser, "https://www.twitch.tv/", cx).await;
    log::info!("edges: Twitch loaded");
    cx.background_executor().timer(Duration::from_millis(6000)).await;
    let metrics = state.lock().unwrap().scroll;
    let shown = column(cx);
    check.expect(
        "Twitch: no scrollbar column unless its root scrolls",
        shown == metrics.is_some_and(|m| m.scrolls()),
        format!("column {shown}; metrics {metrics:?}"),
    );
    for round in 0..3 {
        match sample_edges(browser, window, cx).await {
            Some(sample) => {
                let (ok, detail) = edges_match(&sample, None);
                check.expect(&format!("Twitch {round}: edges are the page's own pixels"), ok, detail);
            }
            None => check.expect("Twitch: edges", false, "no picture"),
        }
        cx.background_executor().timer(Duration::from_millis(1500)).await;
    }
    save(window, path, "twitch", cx);
}
