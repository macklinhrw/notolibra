//! `NOTOLIBRA_CURSOR_PROBE=1`: where in the window gpui would show a resize
//! cursor. After the workspace settles, the pointer is moved (through gpui's
//! own dispatch) across a grid of points, and the cursor the last frame
//! shows there is read (`Window::cursor_style_for_test`). Points whose
//! cursor isn't an arrow, a text beam or a hand are logged as runs per row
//! (`cursor-probe:` lines), so a resize area with nothing to resize stands
//! out. Diagnosis of "the cursor is frequently wrong" (October 30, 2026).

use gpui_kit::*;

const STEP: f32 = 6.;
/// Across, finer: a sash is a few pixels wide.
const STEP_X: f32 = 2.;

pub async fn run(window: AnyWindowHandle, cx: &mut AsyncApp) {
    let settle = std::env::var("NOTOLIBRA_CURSOR_PROBE_SETTLE").ok().and_then(|s| s.parse().ok()).unwrap_or(6000u64);
    cx.background_executor().timer(std::time::Duration::from_millis(settle)).await;
    // Record the cursors the engine reports (osr::perf).
    crate::osr::perf::HOVER.store(true, std::sync::atomic::Ordering::Relaxed);
    let size = window.update(cx, |_, window, _| window.viewport_size()).ok();
    let Some(size) = size else { return };
    let (w, h) = (f32::from(size.width), f32::from(size.height));
    log::info!("cursor-probe: window {w}×{h}");
    let mut odd: Vec<(f32, f32, CursorStyle)> = Vec::new();
    let mut seen: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let mut y = STEP / 2.;
    while y < h {
        let mut x = STEP_X / 2.;
        while x < w {
            let at = point(px(x), px(y));
            let style = window
                .update(cx, |_, window, cx| {
                    window.dispatch_event(
                        PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }),
                        cx,
                    );
                    window.cursor_style_for_test(cx)
                })
                .unwrap_or(CursorStyle::Arrow);
            *seen.entry(format!("{style:?}")).or_default() += 1;
            if !matches!(style, CursorStyle::Arrow | CursorStyle::IBeam | CursorStyle::PointingHand) {
                odd.push((x, y, style));
            }
            x += STEP_X;
        }
        y += STEP;
    }
    // Runs along each row, by style.
    let mut runs: Vec<(f32, f32, f32, CursorStyle)> = Vec::new();
    for &(x, y, style) in &odd {
        match runs.last_mut() {
            Some(last) if last.0 == y && last.3 == style && (x - last.2 - STEP_X).abs() < 0.1 => last.2 = x,
            _ => runs.push((y, x, x, style)),
        }
    }
    // Merge identical runs on consecutive rows into rectangles.
    let mut rects: Vec<(f32, f32, f32, f32, CursorStyle)> = Vec::new();
    for (y, x0, x1, style) in runs {
        if let Some(r) = rects.iter_mut().rev().find(|r| r.4 == style && r.0 == x0 && r.1 == x1 && (y - r.3 - STEP).abs() < 0.1) {
            r.3 = y;
        } else {
            rects.push((x0, x1, y, y, style));
        }
    }
    for (x0, x1, y0, y1, style) in &rects {
        log::info!("cursor-probe: {style:?} x {x0}..{x1} y {y0}..{y1}");
    }
    log::info!("cursor-probe: styles seen {seen:?}");
    // The pages' own cursors: the engine reports a page's cursor as the
    // pointer moves over it (asynchronously); the last report, a moment
    // after each move, is the page's cursor there.
    let page_step = 20.;
    let mut page_odd: Vec<(f32, f32, CursorStyle)> = Vec::new();
    let mut page_seen: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    // Real AppKit moves: a page takes the pointer through its native view.
    let ns = crate::capture::mac::ns_window_of(window, cx);
    let mut y = page_step / 2.;
    while y < h {
        let mut x = page_step / 2.;
        while x < w {
            if let Some(ns) = ns {
                crate::capture::mac::send_mouse(ns, crate::capture::mac::MouseKind::Moved, f64::from(x), f64::from(y));
            }
            cx.background_executor().timer(std::time::Duration::from_millis(25)).await;
            let reported = crate::osr::perf::CURSOR_REPORTED.lock().unwrap().last().map(|(_, s)| *s);
            if let Some(style) = reported {
                *page_seen.entry(format!("{style:?}")).or_default() += 1;
                if !matches!(style, CursorStyle::Arrow | CursorStyle::IBeam | CursorStyle::PointingHand) {
                    page_odd.push((x, y, style));
                }
            }
            x += page_step;
        }
        y += page_step;
    }
    log::info!("cursor-probe: page cursors seen {page_seen:?}");
    for (x, y, style) in &page_odd {
        log::info!("cursor-probe: page {style:?} at {x},{y}");
    }
    log::info!("cursor-probe: {} odd points in {} areas", odd.len(), rects.len());
}
