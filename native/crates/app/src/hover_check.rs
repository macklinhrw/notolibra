//! `NOTOLIBRA_HOVER_TEST=1`: how long a pointer move over the page takes to
//! show its hover effect, stage by stage, in a hidden window
//! (native/README.md, Browser engine).
//!
//! The local page has two large boxes (`cursor: pointer` and `cursor: text`)
//! and a strip of twenty small ones, each changing colour on `:hover`. Real
//! AppKit mouse-moved events go through the window (`sendEvent:`), so
//! gpui's dispatch and the composition's routing are what's measured.
//! - **At rest:** the pointer jumps between the two large boxes, 200 ms
//!   apart, so each move starts from an idle page.
//! - **Moving:** the pointer sweeps the strip every 8 ms, about 120 Hz, the
//!   way a mouse reports, four times; each entry into a box is timed.
//!
//! For every move: AppKit's dispatch; when the renderer handled the
//! `mousemove` and when its frame began (the page's own clock, against the
//! event's timestamp, which the engine takes as it sends); when the first
//! frame showing the new hover arrived (its pixels are read as it's shown,
//! `osr::perf`); when Core Animation committed it (a run-loop observer after
//! Core Animation's own); and for the large boxes when the engine reported
//! the new cursor and when the pane painted it. A ticker draws gpui frames
//! every 8 ms, as the display link would for a visible window. Logs
//! `hover:` lines with the median and 95th percentile of each stage.

use crate::browser_pane::BrowserPane;
use crate::capture::mac;
use crate::osr::perf;
use gpui_kit::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const BASE: &str = "#3366cc";
const LIT: &str = "#ffcc00";
/// The large boxes' centres, CSS px from the page's top-left.
const BOX_A: (f32, f32) = (120., 115.);
const BOX_B: (f32, f32) = (340., 115.);
/// The strip: `STRIP` boxes `STRIP_STEP` px apart from `STRIP_LEFT`, centred on `STRIP_Y`.
const STRIP: usize = 10;
const STRIP_LEFT: f32 = 20.;
const STRIP_STEP: f32 = 40.;
const STRIP_Y: f32 = 270.;

fn page() -> String {
    let html = format!(
        "<!doctype html><title>hover</title><style>html,body{{margin:0;background:#fff;height:100%;overflow:hidden}}\
         .b{{position:absolute;background:{BASE}}} .b:hover{{background:{LIT}}}\
         #a{{left:20px;top:40px;width:200px;height:150px;cursor:pointer}} #c{{left:240px;top:40px;width:200px;height:150px;cursor:text}}\
         .s{{top:230px;width:36px;height:80px}}</style><body><div class=b id=a></div><div class=b id=c></div>{strip}\
         <script>const ev=[];document.addEventListener('mousemove',e=>{{const r={{x:e.clientX,y:e.clientY,t:e.timeStamp,h:performance.now()}};ev.push(r);\
         requestAnimationFrame(f=>{{r.f=f;r.n=performance.now()}})}});\
         window.__hoverDump=()=>console.log('\\u0001notolibra-test hover '+JSON.stringify(ev.splice(0)))</script></body>",
        strip = (0..STRIP)
            .map(|i| format!("<div class='b s' style='left:{}px'></div>", STRIP_LEFT + STRIP_STEP * i as f32))
            .collect::<String>(),
    );
    format!("data:text/html,{}", html.replace('%', "%25").replace('#', "%23").replace(' ', "%20"))
}

fn lit(color: [u8; 3]) -> bool {
    color[0] > 200 && color[2] < 100
}

/// One move sent: where (CSS px from the page's left), when, and what
/// should show: the probe that lights (0 and 1 the large boxes, 2.. the
/// strip), the sweep's direction, and the cursor.
struct Sent {
    x: f32,
    y: f32,
    at: Instant,
    /// `at` on the engine's clock (`perf::ticks_us`).
    ticks: i64,
    dispatch: Duration,
    probe: usize,
    direction: i32,
    cursor: Option<CursorStyle>,
}

#[derive(serde::Deserialize)]
struct PageEvent {
    x: f32,
    y: f32,
    t: f64,
    h: f64,
    f: Option<f64>,
    n: Option<f64>,
}

fn summary(name: &str, mut values: Vec<f64>) {
    if values.is_empty() {
        log::info!("hover: {name}: none");
        return;
    }
    values.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let at = |q: f64| values[((values.len() - 1) as f64 * q).round() as usize];
    log::info!("hover: {name}: n {} p50 {:.2} p95 {:.2} max {:.2} ms", values.len(), at(0.5), at(0.95), values[values.len() - 1]);
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.
}

/// Records Core Animation's commits on the main run loop: an observer
/// ordered after Core Animation's own (2,000,000) notes the first pass
/// after each frame shown.
fn observe_commits() {
    use std::ffi::c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRunLoopGetMain() -> *mut c_void;
        fn CFRunLoopObserverCreate(
            allocator: *const c_void,
            activities: usize,
            repeats: u8,
            order: isize,
            callout: extern "C" fn(*mut c_void, usize, *mut c_void),
            context: *mut c_void,
        ) -> *mut c_void;
        fn CFRunLoopAddObserver(run_loop: *mut c_void, observer: *mut c_void, mode: *const c_void);
        static kCFRunLoopCommonModes: *const c_void;
    }
    extern "C" fn callout(_: *mut c_void, _: usize, _: *mut c_void) {
        if perf::AWAITING_COMMIT.swap(false, Ordering::Relaxed) {
            perf::COMMITS.lock().unwrap().push(Instant::now());
        }
    }
    static ADDED: AtomicBool = AtomicBool::new(false);
    if ADDED.swap(true, Ordering::Relaxed) {
        return;
    }
    const BEFORE_WAITING: usize = 1 << 5;
    const EXIT: usize = 1 << 7;
    // SAFETY: CoreFoundation calls on the main thread; the observer lives
    // for the rest of the process.
    unsafe {
        let observer = CFRunLoopObserverCreate(std::ptr::null(), BEFORE_WAITING | EXIT, 1, 2_000_001, callout, std::ptr::null_mut());
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, kCFRunLoopCommonModes);
    }
}

pub async fn run(browser: Entity<BrowserPane>, window: AnyWindowHandle, cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    let timer = |ms: u64| executor.timer(Duration::from_millis(ms));
    // `=hold`: leave `NOTOLIBRA_URL`'s page as it is for
    // `NOTOLIBRA_HOVER_HOLD` seconds, so CPU and memory can be sampled from
    // outside (idle pages, video).
    if std::env::var("NOTOLIBRA_HOVER_TEST").is_ok_and(|mode| mode == "hold") {
        let seconds = std::env::var("NOTOLIBRA_HOVER_HOLD").ok().and_then(|s| s.parse().ok()).unwrap_or(30);
        log::info!("hover: holding the page for {seconds} s");
        perf::PROBES.lock().unwrap().clear();
        perf::PROBED.lock().unwrap().clear();
        perf::HOVER.store(true, Ordering::Relaxed);
        for second in 1..=seconds {
            timer(1000).await;
            if second % 10 == 0 {
                log::info!("hover: {} frames in the first {second} s", perf::PROBED.lock().unwrap().len());
            }
        }
        perf::HOVER.store(false, Ordering::Relaxed);
        return;
    }
    crate::dark_mode::update(false, |settings| settings.enabled = false);
    let state = cx.update(|cx| browser.read(cx).page_state());
    state.lock().unwrap().painted = false;
    let url = page();
    cx.update(|cx| browser.read(cx).navigate(&url));
    for _ in 0..100 {
        timer(100).await;
        let state = state.lock().unwrap();
        if !state.loading && state.painted && state.title == "hover" {
            break;
        }
    }
    timer(1000).await;
    let Some(ns) = mac::ns_window_of(window, cx) else {
        log::error!("hover: no window");
        return;
    };
    let Some(bounds) = cx.update(|cx| browser.read(cx).page_bounds_for_test()) else {
        log::error!("hover: the page has no layout");
        return;
    };
    let (left, top) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    log::info!("hover: page {} x {} pt at ({left}, {top})", f32::from(bounds.size.width), f32::from(bounds.size.height));
    if f32::from(bounds.size.width) < STRIP_LEFT + STRIP_STEP * STRIP as f32 + 10. || f32::from(bounds.size.height) < STRIP_Y + 50. {
        log::error!("hover: the page is too small for the test layout");
        return;
    }
    let scale = window.update(cx, |_, window, _| window.scale_factor()).unwrap_or(2.);
    let device = |(x, y): (f32, f32)| ((x * scale) as usize, (y * scale) as usize);
    let mut probes = vec![device(BOX_A), device(BOX_B)];
    probes.extend((0..STRIP).map(|i| device((STRIP_LEFT + STRIP_STEP * i as f32 + 18., STRIP_Y))));
    *perf::PROBES.lock().unwrap() = probes;
    for samples in [&perf::PROBED] {
        samples.lock().unwrap().clear();
    }
    perf::CURSOR_REPORTED.lock().unwrap().clear();
    perf::CURSOR_PAINTED.lock().unwrap().clear();
    perf::CURSOR_APPLIED.lock().unwrap().clear();
    *perf::COLOR_SPACE.lock().unwrap() = None;
    perf::COMMITS.lock().unwrap().clear();
    observe_commits();
    perf::HOVER.store(true, Ordering::Relaxed);

    // gpui frames every 8 ms while measuring, as the display link would.
    let ticking = std::rc::Rc::new(std::cell::Cell::new(true));
    let ticker = ticking.clone();
    let tick_executor = executor.clone();
    let ticker_task = cx.spawn(async move |_| {
        let mut drawn = Vec::new();
        while ticker.get() {
            let started = Instant::now();
            mac::draw_frame(ns);
            drawn.push(ms(started.elapsed()));
            tick_executor.timer(Duration::from_millis(8)).await;
        }
        drawn
    });

    let send = |x: f32, y: f32| {
        let (at, ticks) = (Instant::now(), perf::ticks_us());
        mac::send_mouse(ns, mac::MouseKind::Moved, (left + x) as f64, (top + y) as f64);
        (at, ticks, at.elapsed())
    };
    let mut sent: Vec<Sent> = Vec::new();
    // Start outside every box.
    send(10., 10.);
    timer(300).await;
    let mut wrong_cursor = 0;
    let rest_moves: usize = std::env::var("NOTOLIBRA_HOVER_MOVES").ok().and_then(|n| n.parse().ok()).unwrap_or(40);
    for i in 0..rest_moves {
        let (target, probe, cursor) = if i % 2 == 0 { (BOX_A, 0, CursorStyle::PointingHand) } else { (BOX_B, 1, CursorStyle::IBeam) };
        // A distinct x each time, so the page's events match the moves sent.
        let x = target.0 + (i / 2) as f32;
        let (at, ticks, dispatch) = send(x, target.1);
        sent.push(Sent { x, y: target.1, at, ticks, dispatch, probe, direction: 0, cursor: Some(cursor) });
        timer(200).await;
        // What gpui resolves under the pointer is what it gives AppKit on
        // every frame and hit-test change, so it must be the page's cursor.
        let resolved = window.update(cx, |_, window, cx| window.cursor_style_for_test(cx)).ok();
        let page = state.lock().unwrap().cursor;
        if resolved != Some(cursor) {
            wrong_cursor += 1;
            if wrong_cursor <= 3 {
                log::error!("hover: over {cursor:?} the page reported {page:?} but gpui resolves {resolved:?}");
                let requests = window.update(cx, |_, window, _| window.cursor_requests_for_test()).unwrap_or_default();
                log::error!("hover: cursor requests under the pointer, topmost first: {requests:?}");
                let mouse = window.update(cx, |_, window, _| window.mouse_position()).ok();
                log::error!("hover: gpui's mouse position {mouse:?}, the move sent at ({}, {})", left + x, top + target.1);
            }
        }
    }
    log::info!("hover: gpui resolved the page's cursor on {} of {rest_moves} moves", rest_moves - wrong_cursor);
    let rest_count = sent.len();
    for pass in 0..4 {
        let forward = pass % 2 == 0;
        let span = STRIP_STEP * STRIP as f32;
        let mut previous = None;
        for step in 0..(span / 8.) as usize {
            // Whole CSS pixels, distinct in every pass, so the page's events match.
            let offset = step as f32 * 8. + 2. + pass as f32;
            let x = if forward { STRIP_LEFT + offset } else { STRIP_LEFT + span - offset };
            let index = ((x - STRIP_LEFT) / STRIP_STEP) as usize;
            let inside = x - STRIP_LEFT - index as f32 * STRIP_STEP <= 36.;
            let (at, ticks, dispatch) = send(x, STRIP_Y);
            // A sweep's first box is the one the pointer already rests in.
            let entered = previous.is_some_and(|previous| previous != index) || (previous.is_none() && pass == 0);
            if inside && entered {
                sent.push(Sent {
                    x,
                    y: STRIP_Y,
                    at,
                    ticks,
                    dispatch,
                    probe: 2 + index,
                    direction: if forward { 1 } else { -1 },
                    cursor: None,
                });
            } else {
                sent.push(Sent { x, y: STRIP_Y, at, ticks, dispatch, probe: usize::MAX, direction: 0, cursor: None });
            }
            if inside {
                previous = Some(index);
            }
            timer(8).await;
        }
        timer(300).await;
    }
    timer(300).await;
    ticking.set(false);
    let drawn = ticker_task.await;
    perf::HOVER.store(false, Ordering::Relaxed);
    let calls = (perf::CURSOR_CALLS.swap(0, Ordering::Relaxed), perf::DIRTY_POLLS.swap(0, Ordering::Relaxed));
    log::info!("hover: {} engine cursor reports, {} pane polls found the page changed", calls.0, calls.1);
    summary("gpui frame drawn by the ticker (main thread)", drawn);

    // The page's records.
    state.lock().unwrap().test_reports.clear();
    cx.update(|cx| browser.read(cx).run_script("window.__hoverDump()"));
    let mut events: Vec<PageEvent> = Vec::new();
    for _ in 0..50 {
        timer(100).await;
        let reports = std::mem::take(&mut state.lock().unwrap().test_reports);
        if let Some(json) = reports.iter().find_map(|r| r.strip_prefix("hover ")) {
            events = serde_json::from_str(json).unwrap_or_default();
            break;
        }
    }
    let frames = perf::PROBED.lock().unwrap().clone();
    let commits = perf::COMMITS.lock().unwrap().clone();
    let reported = perf::CURSOR_REPORTED.lock().unwrap().clone();
    let applied = perf::CURSOR_APPLIED.lock().unwrap().clone();
    let painted = perf::CURSOR_PAINTED.lock().unwrap().clone();
    log::info!(
        "hover: {} moves sent, {} reached the page, {} frames, {} commits; frame colour space {}",
        sent.len(),
        events.len(),
        frames.len(),
        commits.len(),
        perf::COLOR_SPACE.lock().unwrap().as_deref().unwrap_or("unknown")
    );

    if std::env::var_os("NOTOLIBRA_HOVER_DEBUG").is_some() {
        let start = sent.first().map_or_else(Instant::now, |s| s.at);
        let lit_list = |colors: &Vec<[u8; 3]>| (0..colors.len()).filter(|&i| lit(colors[i])).collect::<Vec<_>>();
        for move_ in &sent {
            let event = events.iter().find(|e| (e.x - move_.x).abs() < 0.5 && (e.y - move_.y).abs() < 0.5);
            log::info!(
                "hover: debug send {:.1} ms at ({}, {}) probe {} page {:?}",
                ms(move_.at - start),
                move_.x,
                move_.y,
                move_.probe,
                event.map(|e| e.h - e.t)
            );
        }
        for (at, _, colors) in &frames {
            log::info!("hover: debug frame {:.1} ms lit {:?} first {:?}", ms(*at - start), lit_list(colors), colors.first());
        }
        for (at, style) in &reported {
            log::info!("hover: debug cursor {:.1} ms {style:?}", ms(*at - start));
        }
    }
    let names = [
        "AppKit dispatch (send to return)",
        "renderer handled mousemove",
        "renderer frame began (rAF time)",
        "renderer rAF callback ran",
        "engine compositor produced the frame",
        "frame with the hover arrived in the app",
        "engine had it to the app showing it (each move)",
        "Core Animation committed it",
        "engine reported the cursor",
        "cursor set directly",
        "pane painted the cursor (gpui frame)",
    ];
    for (name, range) in [("at rest", 0..rest_count), ("moving", rest_count..sent.len())] {
        let mut stages: [Vec<f64>; 11] = Default::default();
        let mut missing = 0;
        for move_ in &sent[range.clone()] {
            if name == "at rest" || move_.probe != usize::MAX {
                stages[0].push(ms(move_.dispatch));
            }
            if move_.probe == usize::MAX {
                continue;
            }
            if let Some(event) = events.iter().find(|e| (e.x - move_.x).abs() < 0.5 && (e.y - move_.y).abs() < 0.5) {
                stages[1].push(event.h - event.t);
                if let (Some(f), Some(n)) = (event.f, event.n) {
                    stages[2].push(f - event.t);
                    stages[3].push(n - event.t);
                }
            }
            let shows = |colors: &Vec<[u8; 3]>| -> bool {
                if move_.direction == 0 {
                    lit(colors[move_.probe]) && !lit(colors[1 - move_.probe])
                } else {
                    let lit_index = (0..STRIP).find(|&i| lit(colors[2 + i]));
                    lit_index.is_some_and(|i| if move_.direction > 0 { i + 2 >= move_.probe } else { i + 2 <= move_.probe })
                }
            };
            match frames.iter().find(|(at, _, colors)| *at >= move_.at && shows(colors)) {
                Some((frame_at, produced, _)) => {
                    let arrived = ms(*frame_at - move_.at);
                    if *produced > 0 {
                        let produced = (*produced - move_.ticks) as f64 / 1000.;
                        stages[4].push(produced);
                        stages[6].push(arrived - produced);
                    }
                    stages[5].push(arrived);
                    if let Some(commit) = commits.iter().find(|c| **c >= *frame_at) {
                        stages[7].push(ms(*commit - move_.at));
                    }
                }
                None => missing += 1,
            }
            if let Some(cursor) = move_.cursor {
                for (samples, stage) in [(&reported, 8), (&applied, 9), (&painted, 10)] {
                    if let Some((at, _)) = samples.iter().find(|(at, style)| *at >= move_.at && *style == cursor) {
                        stages[stage].push(ms(*at - move_.at));
                    }
                }
            }
        }
        log::info!("hover: {name}: {} timed moves, {missing} never showed", stages[5].len() + missing);
        for (stage, values) in names.iter().zip(stages) {
            if !values.is_empty() {
                summary(&format!("{name}: {stage}"), values);
            }
        }
    }
}
