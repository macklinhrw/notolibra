//! Hidden runs must never show anything on the screen (native/README.md,
//! Background verification). Hidden isn't invisible for everything the OS
//! draws: on October 18, 2026 a selection drag in the pane check's page made
//! Chromium start a system drag (an `NSDraggingSession`), and the window
//! server drew its drag image, a thumbnail of the page, in the screen's
//! bottom-left corner over Macklin's windows.
//!
//! The guard asks the window server, never the screen: a background thread
//! polls `CGWindowListCopyWindowInfo` for windows on screen that belong to
//! this process, at any layer (drag images, menus, tooltips, panels), and
//! counts one as shown when its bounds overlap a display and it isn't fully
//! transparent. The test window itself is ordered in but off every display,
//! so it doesn't count. It reads only window numbers, owners, layers, alpha
//! and bounds: no pixels, no names, no pasteboard.
//!
//! - Every hidden run starts it (`capture::move_offscreen`); it polls every
//!   100 ms, every 8 ms for 1.5 s after any synthetic drag event
//!   (`capture::mac::send_mouse*`, `post_mouse`), and logs
//!   `screen: FAIL …` for each window that appears.
//! - Checks wrap drag-like steps in [`watch`] and assert its
//!   [`Watch::finish`], which keeps polling a moment after the step (a drag
//!   image appears when the renderer's drag-start message arrives, after the
//!   events that caused it).

use std::collections::HashSet;
use std::ffi::c_void;
use std::fmt;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, Once, OnceLock};
use std::time::{Duration, Instant};

use objc2::msg_send;
use objc2::rc::autoreleasepool;
use objc2::runtime::AnyObject;
use objc2_foundation::NSString;

/// A window of this process the window server lists as on screen.
#[derive(Clone, Debug)]
pub struct Shown {
    pub number: u32,
    pub layer: i64,
    pub alpha: f64,
    /// x, y, width, height in global display coordinates (top-left origin).
    pub bounds: [f64; 4],
    /// Since the guard started.
    pub at: Duration,
}

impl fmt::Display for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [x, y, w, h] = self.bounds;
        write!(f, "window {} (layer {}, alpha {:.2}) at {x:.0},{y:.0} {w:.0}x{h:.0}, {:.2} s in", self.number, self.layer, self.alpha, self.at.as_secs_f64())
    }
}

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
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> *const c_void;
    fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
    fn CGDisplayBounds(display: u32) -> CGRect;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: *const c_void);
}

/// kCGWindowListOptionOnScreenOnly.
const ON_SCREEN_ONLY: u32 = 1 << 0;

fn epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

/// The active displays' bounds.
pub fn displays() -> Vec<[f64; 4]> {
    let mut ids = [0u32; 16];
    let mut count = 0u32;
    // SAFETY: a buffer of 16 display ids and its length.
    if unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) } != 0 {
        return Vec::new();
    }
    ids[..count as usize]
        .iter()
        // SAFETY: an active display's id.
        .map(|&id| unsafe { CGDisplayBounds(id) })
        .map(|r| [r.x, r.y, r.w, r.h])
        .collect()
}

/// Every window of this process the window server lists as on screen
/// (ordered in), whether or not it overlaps a display.
pub fn own_windows() -> Vec<Shown> {
    let pid = std::process::id() as i64;
    let at = epoch().elapsed();
    autoreleasepool(|_| {
        // SAFETY: CoreGraphics returns an owned CFArray of CFDictionaries
        // (toll-free bridged to NSArray and NSDictionary), released below;
        // the messages are Foundation's, which any thread may send.
        unsafe {
            let list = CGWindowListCopyWindowInfo(ON_SCREEN_ONLY, 0);
            if list.is_null() {
                return Vec::new();
            }
            let array = list as *mut AnyObject;
            let key = |dict: *mut AnyObject, name: &str| -> *mut AnyObject {
                let name = NSString::from_str(name);
                msg_send![dict, objectForKey: &*name]
            };
            let number = |object: *mut AnyObject| -> f64 { if object.is_null() { 0. } else { msg_send![object, doubleValue] } };
            let count: usize = msg_send![array, count];
            let mut windows = Vec::new();
            for index in 0..count {
                let dict: *mut AnyObject = msg_send![array, objectAtIndex: index];
                if number(key(dict, "kCGWindowOwnerPID")) as i64 != pid {
                    continue;
                }
                let bounds = key(dict, "kCGWindowBounds");
                let bounds = if bounds.is_null() {
                    [0.; 4]
                } else {
                    ["X", "Y", "Width", "Height"].map(|name| number(key(bounds, name)))
                };
                let alpha = key(dict, "kCGWindowAlpha");
                windows.push(Shown {
                    number: number(key(dict, "kCGWindowNumber")) as u32,
                    layer: number(key(dict, "kCGWindowLayer")) as i64,
                    alpha: if alpha.is_null() { 1. } else { number(alpha) },
                    bounds,
                    at,
                });
            }
            CFRelease(list);
            windows
        }
    })
}

fn overlaps(a: [f64; 4], b: [f64; 4]) -> bool {
    a[2] > 0. && a[3] > 0. && a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

/// This process's windows someone at the computer could see now: listed
/// as on screen, overlapping a display, and not fully transparent (the
/// window check's zoom steps put the test window on a display at alpha 0).
pub fn shown_now() -> Vec<Shown> {
    let displays = displays();
    own_windows()
        .into_iter()
        .filter(|w| w.alpha > 0. && displays.iter().any(|d| overlaps(w.bounds, *d)))
        .collect()
}

/// Windows that showed since the guard started, in order.
static SEEN: Mutex<Vec<Shown>> = Mutex::new(Vec::new());
/// Open [`Watch`]es; the poller runs fast while there are any.
static WATCHES: AtomicUsize = AtomicUsize::new(0);
/// Milliseconds since `epoch` until which the poller runs fast.
static FAST_UNTIL: AtomicU64 = AtomicU64::new(0);

fn fast() -> bool {
    WATCHES.load(Ordering::Relaxed) > 0 || (epoch().elapsed().as_millis() as u64) < FAST_UNTIL.load(Ordering::Relaxed)
}

/// Starts the background poller (once per process).
pub fn start() {
    static START: Once = Once::new();
    START.call_once(|| {
        epoch();
        let displays = displays();
        let own = own_windows();
        log::info!(
            "screen: guard on; displays {:?}; this run's windows: {}",
            displays.iter().map(|d| format!("{:.0},{:.0} {:.0}x{:.0}", d[0], d[1], d[2], d[3])).collect::<Vec<_>>(),
            own.iter().map(|w| w.to_string()).collect::<Vec<_>>().join("; ")
        );
        let _ = std::thread::Builder::new().name("screen-guard".into()).spawn(|| {
            let mut current: HashSet<u32> = HashSet::new();
            loop {
                let shown = shown_now();
                for window in &shown {
                    if !current.contains(&window.number) {
                        log::error!("screen: FAIL a window of this hidden run is on screen: {window}");
                        SEEN.lock().unwrap().push(window.clone());
                    }
                }
                current = shown.iter().map(|w| w.number).collect();
                std::thread::sleep(Duration::from_millis(if fast() { 8 } else { 100 }));
            }
        });
    });
}

/// Polls fast for the next 1.5 s: called for every synthetic drag event.
pub fn arm() {
    start();
    let until = epoch().elapsed().as_millis() as u64 + 1500;
    FAST_UNTIL.fetch_max(until, Ordering::Relaxed);
}

/// A drag-like step under watch; see [`Watch::finish`].
pub struct Watch {
    from: usize,
}

/// Starts watching: windows that show from now on count against the step.
pub fn watch() -> Watch {
    start();
    WATCHES.fetch_add(1, Ordering::Relaxed);
    Watch { from: SEEN.lock().unwrap().len() }
}

impl Watch {
    /// Keeps polling fast for `linger`, then reports the windows that showed
    /// since [`watch`] (or still show): `Err` lists them. Await it after the
    /// step's last event; the timer is the background executor's, so the
    /// main thread keeps handling the engine's messages meanwhile.
    pub async fn finish(self, linger: Duration, cx: &gpui_kit::AsyncApp) -> Result<(), String> {
        cx.background_executor().timer(linger).await;
        let mut shown: Vec<Shown> = SEEN.lock().unwrap()[self.from..].to_vec();
        for window in shown_now() {
            if !shown.iter().any(|w| w.number == window.number) {
                shown.push(window);
            }
        }
        if shown.is_empty() {
            Ok(())
        } else {
            Err(shown.iter().map(|w| w.to_string()).collect::<Vec<_>>().join("; "))
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        WATCHES.fetch_sub(1, Ordering::Relaxed);
    }
}
