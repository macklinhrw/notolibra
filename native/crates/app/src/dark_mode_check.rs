//! Dark mode for web pages, checked off-screen (`NOTOLIBRA_DARK_TEST=1`
//! with `NOTOLIBRA_CAPTURE`; native/README.md, Dark mode for web pages).
//!
//! The run's first page is a light file page ([`first_page`]): the first
//! frame shown must already be dark. Then local pages served from
//! `dark-test.localhost` (light, with a cross-site frame from
//! `dark-frame.localhost` and a `srcdoc` frame) and an already-dark page
//! are loaded, and each frame's computed background and text colours are
//! read by a probe that reports through a console message
//! (`browser_engine::TEST_MESSAGE`), with dark mode on, switched off for the
//! site (live and after a reload), switched off globally, after a theme
//! change, a filter change and in light mode. Pictures of the popover go
//! beside the `NOTOLIBRA_CAPTURE` path. Logs `dark: PASS`/`FAIL` lines and
//! a summary.
//!
//! `NOTOLIBRA_DARK_TEST=perf` instead loads `NOTOLIBRA_URL` three times and
//! logs its navigation timing (first contentful paint, DOM content loaded,
//! load) and whether Dark Reader ran: compare runs with dark mode on and
//! off (a `NOTOLIBRA_SUPPORT_DIR` holding `{"enabled": false}` in
//! `web-dark-mode.json`).
//!
//! The theme change needs `NOTOLIBRA_VAULT` to be a scratch vault under the
//! temporary directory (it saves the vault's theme); without one it's skipped.

use crate::browser_engine::{PageHandle, SharedPage};
use crate::browser_pane::BrowserPane;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const LIGHT_PAGE: &str = r#"<!doctype html>
<html><head><title>light</title><style>
html, body { margin: 0; background: #ffffff; color: #111111; font: 16px -apple-system, sans-serif }
.box { background: #f2f2f2; padding: 20px }
p { margin: 12px 20px }
iframe { width: 320px; height: 120px; border: 1px solid #cccccc; margin: 12px 20px }
</style></head><body>
<div class="box"><h1>A light page</h1><p id="text">Ordinary dark text on white.</p></div>
<p>Dark mode for web pages should show this page dark from its very first frame, in the app's colours.</p>
__FRAMES__
<p>More text, so the page has some height.</p>
</body></html>"#;

const FRAMES: &str = r#"<iframe id="cross" src="http://dark-frame.localhost:__PORT__/inner"></iframe>
<iframe id="doc" srcdoc="<style>body { background: #ffffff; color: #000000 }</style><p id=text>A srcdoc frame</p>"></iframe>"#;

const INNER_PAGE: &str = r#"<!doctype html>
<title>inner</title><style>body { background: #fafafa; color: #222222; font: 14px sans-serif }</style>
<p id="text">Inside a cross-site frame</p>"#;

const DARK_PAGE: &str = r#"<!doctype html>
<html><head><title>dark</title><style>
html, body { margin: 0; background: #121212; color: #e0e0e0; font: 16px -apple-system, sans-serif }
p { margin: 12px 20px }
</style></head><body>
<h1>An already-dark page</h1><p id="text">Light text on its own dark theme.</p>
<p>Dark mode for web pages should leave it alone.</p>
</body></html>"#;

/// The probe each frame runs: its effective background (the body's, else
/// the root's), its text colour and whether Dark Reader is on in it.
const PROBE: &str = r#"(() => {
  const transparent = (c) => c === 'rgba(0, 0, 0, 0)' || c === 'transparent';
  let bg = document.body ? getComputedStyle(document.body).backgroundColor : 'rgba(0, 0, 0, 0)';
  if (transparent(bg)) bg = getComputedStyle(document.documentElement).backgroundColor;
  const text = document.getElementById('text') || document.querySelector('p') || document.body || document.documentElement;
  const c = window[Symbol.for('notolibra.darkReader')];
  const frame = window === top ? 'main' : (location.href.startsWith('about:') ? 'srcdoc' : 'cross');
  console.log('\u0001notolibra-test ' + JSON.stringify({ tag: __TAG__, frame, url: location.href, bg, text: getComputedStyle(text).color, on: !!(c && c.isEnabled()) }));
})()"#;

/// The run's first page: a light page from a file, written to a folder of
/// the run's own under the temporary directory.
pub fn first_page() -> String {
    let dir = std::env::temp_dir().join(format!("notolibra-dark-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("light.html");
    let _ = std::fs::write(&file, LIGHT_PAGE.replace("__FRAMES__", ""));
    format!("file://{}", file.display())
}

#[derive(Debug, Clone, serde::Deserialize)]
struct Report {
    tag: String,
    frame: String,
    bg: String,
    text: String,
    on: bool,
}

/// `rgb(r, g, b)` or `rgba(r, g, b, a)`.
fn rgb(text: &str) -> Option<[f32; 4]> {
    let inner = text.strip_prefix("rgba(").or_else(|| text.strip_prefix("rgb("))?.strip_suffix(')')?;
    let values: Vec<f32> = inner.split([',', ' ', '/']).filter(|v| !v.is_empty()).filter_map(|v| v.parse().ok()).collect();
    (values.len() >= 3).then(|| [values[0], values[1], values[2], values.get(3).copied().unwrap_or(1.)])
}

fn lightness(text: &str) -> f32 {
    rgb(text).map_or(-1., |[r, g, b, _]| (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.)
}

fn hex_rgb(hex: &str) -> String {
    let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0);
    format!("rgb({}, {}, {})", v >> 16, (v >> 8) & 255, v & 255)
}

struct Check {
    passed: Vec<String>,
    failed: Vec<String>,
}

impl Check {
    fn expect(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        if ok {
            log::info!("dark: PASS {name}: {detail}");
            self.passed.push(name.to_owned());
        } else {
            log::error!("dark: FAIL {name}: {detail}");
            self.failed.push(name.to_owned());
        }
    }
}

fn run_in_frames(page: &PageHandle, script: &str) {
    for frame in page.frames() {
        log::debug!("dark: probing frame {}: {}", frame.id, frame.url);
        page.run_script_in_frame(&frame.id, script);
    }
}

pub async fn run(browser: Entity<BrowserPane>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    if std::env::var("NOTOLIBRA_DARK_TEST").as_deref() == Ok("perf") {
        perf(browser, cx).await;
        return;
    }
    let mut check = Check { passed: Vec::new(), failed: Vec::new() };
    let page = cx.update(|cx| browser.read(cx).page_state());
    let colors = crate::dark_mode::theme_colors(&cx.update(|cx| crate::appearance::colors(cx).clone()));

    // 1. The first page: hidden until its first contentful paint, and dark
    // from the first frame shown.
    let started = Instant::now();
    let mut shown: Option<(Duration, Option<[u8; 3]>)> = None;
    let mut brightest_after = 0f32;
    // A hidden window draws no frames by itself (no display refresh reaches
    // it), and the page is created in the pane's first layout: ask for frames.
    #[cfg(target_os = "macos")]
    let ns = crate::capture::mac::ns_window_of(window, cx).map(|p| p as usize);
    let mut polls = 0u32;
    while started.elapsed() < Duration::from_secs(20) {
        timer(4).await;
        polls += 1;
        #[cfg(target_os = "macos")]
        if polls % 12 == 0
            && let Some(ns) = ns
        {
            crate::capture::mac::draw_frame(ns as *mut _);
        }
        let (_, revealed, _) = cx.update(|cx| browser.read(cx).reveal_state_for_test());
        let background = cx.update(|cx| browser.read(cx).page_background_for_test());
        // The first frame shown after the reveal (the reveal can come
        // just before its frame is drawn).
        if revealed && background.is_some() {
            match shown {
                None => shown = Some((started.elapsed(), background)),
                Some((at, _)) if started.elapsed() > at + Duration::from_millis(2000) => break,
                _ => {}
            }
            if let Some([r, g, b]) = background {
                brightest_after = brightest_after.max((0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32) / 255.);
            }
        }
    }
    match shown {
        Some((at, background)) => {
            let first = background.map(|[r, g, b]| (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32) / 255.).unwrap_or(-1.);
            check.expect("first frame dark", (0. ..0.2).contains(&first), format!("shown after {at:?} with background {background:?}"));
            check.expect(
                "no light frame after",
                brightest_after < 0.2,
                format!("brightest background in the next 2 s: {brightest_after:.2}"),
            );
        }
        None => check.expect("first page shown", false, "never shown"),
    }

    // A server for the http pages.
    let Ok(listener) = std::net::TcpListener::bind("127.0.0.1:0") else {
        log::error!("dark: cannot start the test page server");
        return;
    };
    let port = listener.local_addr().map(|addr| addr.port()).unwrap_or(0);
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        // A thread per connection: Chromium opens connections ahead of
        // its requests, and an idle one mustn't hold up the rest.
        for mut stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut request = [0u8; 4096];
                let n = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..n]);
                let target = request.split_whitespace().nth(1).unwrap_or("/");
                let body = match target {
                    "/inner" => INNER_PAGE.to_owned(),
                    "/dark" => DARK_PAGE.to_owned(),
                    _ => LIGHT_PAGE.replace("__FRAMES__", &FRAMES.replace("__PORT__", &port.to_string())),
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            });
        }
    });
    let light = format!("http://dark-test.localhost:{port}/light");
    let dark = format!("http://dark-test.localhost:{port}/dark");

    let probe = async |tag: &str, cx: &mut AsyncApp| -> Vec<Report> {
        let script = PROBE.replace("__TAG__", &serde_json::to_string(tag).unwrap());
        page.lock().unwrap().test_reports.clear();
        if let Some(handle) = cx.update(|cx| browser.read(cx).page()) {
            run_in_frames(&handle, &script);
        }
        executor.timer(Duration::from_millis(400)).await;
        let reports: Vec<Report> = page
            .lock()
            .unwrap()
            .test_reports
            .iter()
            .filter_map(|r| serde_json::from_str(r).ok())
            .filter(|r: &Report| r.tag == tag)
            .collect();
        for r in &reports {
            log::info!("dark: {tag} {} bg {} text {} dark reader {}", r.frame, r.bg, r.text, r.on);
        }
        reports
    };
    let navigate = async |url: &str, cx: &mut AsyncApp| -> f32 {
        // The brightest page background shown while it loads.
        cx.update(|cx| browser.read(cx).navigate(url));
        let mut brightest = 0f32;
        let started = Instant::now();
        let mut loaded_at = None;
        while started.elapsed() < Duration::from_secs(15) {
            executor.timer(Duration::from_millis(4)).await;
            if let Some([r, g, b]) = cx.update(|cx| browser.read(cx).page_background_for_test()) {
                brightest = brightest.max((0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32) / 255.);
            }
            let (loading, current) = {
                let state = page.lock().unwrap();
                (state.loading, state.url.clone())
            };
            if !loading && current == url && loaded_at.is_none() {
                loaded_at = Some(started.elapsed());
            }
            if loaded_at.is_some_and(|at| started.elapsed() > at + Duration::from_millis(1500)) {
                break;
            }
        }
        brightest
    };
    let frame = |reports: &[Report], name: &str| reports.iter().find(|r| r.frame == name).cloned();
    let is_dark =
        |r: &Option<Report>| r.as_ref().is_some_and(|r| (0. ..0.25).contains(&lightness(&r.bg)) && lightness(&r.text) > 0.5 && r.on);
    let is_light = |r: &Option<Report>| r.as_ref().is_some_and(|r| lightness(&r.bg) > 0.9 && lightness(&r.text) < 0.3 && !r.on);
    let all_dark = |reports: &[Report]| ["main", "cross", "srcdoc"].iter().all(|name| is_dark(&frame(reports, name)));
    let all_light = |reports: &[Report]| ["main", "cross", "srcdoc"].iter().all(|name| is_light(&frame(reports, name)));
    let summary = |reports: &[Report]| {
        reports
            .iter()
            .map(|r| format!("{} {} / {}{}", r.frame, r.bg, r.text, if r.on { " (dark reader)" } else { "" }))
            .collect::<Vec<_>>()
            .join("; ")
    };
    let theme_bg = hex_rgb(&colors.background);

    // 2. A light page with frames: dark in every frame, in the theme's colours.
    let brightest = navigate(&light, cx).await;
    let on = probe("on", cx).await;
    check.expect("light page dark in every frame", all_dark(&on), summary(&on));
    check.expect(
        "theme background",
        frame(&on, "main").is_some_and(|r| r.bg == theme_bg),
        format!("main {:?}, theme {theme_bg}", frame(&on, "main").map(|r| r.bg)),
    );
    check.expect("no light frame while loading", brightest < 0.25, format!("brightest background {brightest:.2}"));
    save_picture(window, path, "dark-page-on", cx);
    popover_picture(&browser, window, path, &format!("dark-popover-{}", theme_name(cx)), cx).await;

    // 3. An already-dark page: detected and left alone.
    navigate(&dark, cx).await;
    let own = probe("detected", cx).await;
    let status = page.lock().unwrap().dark;
    let main = frame(&own, "main");
    check.expect("dark page detected", status == crate::dark_mode::PageStatus::Detected, format!("status {status:?}"));
    check.expect("dark page left alone", main.as_ref().is_some_and(|r| r.bg == "rgb(18, 18, 18)" && !r.on), summary(&own));
    popover_picture(&browser, window, path, "dark-popover-detected", cx).await;

    // 4. Switched off for the site: live, then after a reload.
    navigate(&light, cx).await;
    crate::dark_mode::set_site(&light, false, false);
    timer(800).await;
    let off = probe("site-off", cx).await;
    check.expect("site off, live", all_light(&off), summary(&off));
    navigate(&light, cx).await;
    let off = probe("site-off-reload", cx).await;
    check.expect("site off, after reload", all_light(&off), summary(&off));
    // And on again, live: Dark Reader goes into the open frames.
    crate::dark_mode::set_site(&light, true, false);
    timer(800).await;
    let on_again = probe("site-on", cx).await;
    check.expect("site on, live", all_dark(&on_again), summary(&on_again));

    // 5. Switched off for every page, then on.
    crate::dark_mode::update(true, |settings| settings.enabled = false);
    timer(800).await;
    let off = probe("global-off", cx).await;
    check.expect("global off, live", all_light(&off), summary(&off));
    crate::dark_mode::update(true, |settings| settings.enabled = true);
    timer(800).await;
    let on_again = probe("global-on", cx).await;
    check.expect("global on, live", all_dark(&on_again), summary(&on_again));

    // 6. A theme change re-colours open pages.
    let vault =
        std::env::var_os("NOTOLIBRA_VAULT").map(PathBuf::from).filter(|v| v.starts_with(std::env::temp_dir()) || v.starts_with("/tmp"));
    if vault.is_some() {
        let before = cx.update(|cx| crate::appearance::settings(cx).theme);
        let _ = cx.update(|cx| crate::appearance::choose_theme(note_model::palette::ThemeId::Gruvbox, cx));
        timer(1000).await;
        let gruvbox = probe("theme", cx).await;
        let expected =
            hex_rgb(&crate::dark_mode::theme_colors(&crate::appearance::Colors::new(note_model::palette::ThemeId::Gruvbox)).background);
        check.expect(
            "theme change, live",
            frame(&gruvbox, "main").is_some_and(|r| r.bg == expected) && all_dark(&gruvbox),
            format!("expected {expected}; {}", summary(&gruvbox)),
        );
        save_picture(window, path, "dark-page-gruvbox", cx);
        popover_picture(&browser, window, path, "dark-popover-gruvbox", cx).await;
        let _ = cx.update(|cx| crate::appearance::choose_theme(before, cx));
        timer(800).await;
    } else {
        log::info!("dark: theme change skipped (set NOTOLIBRA_VAULT to a scratch vault under the temporary directory)");
    }

    // 7. Filters and light mode, live.
    let base = frame(&probe("base", cx).await, "main").map(|r| r.bg);
    crate::dark_mode::update(true, |settings| {
        settings.brightness = 70;
        settings.sepia = 40;
    });
    timer(800).await;
    let filtered = probe("filters", cx).await;
    // Brightness 70% and sepia dim the text too (to about 0.48 lightness),
    // so these frames are dark with text well above the background rather
    // than above `is_dark`'s 0.5.
    let dimmed_dark = |r: &Option<Report>| {
        r.as_ref().is_some_and(|r| (0. ..0.25).contains(&lightness(&r.bg)) && lightness(&r.text) > lightness(&r.bg) + 0.3 && r.on)
    };
    let all_dimmed = ["main", "cross", "srcdoc"].iter().all(|name| dimmed_dark(&frame(&filtered, name)));
    check.expect(
        "filters, live",
        frame(&filtered, "main").is_some_and(|r| Some(&r.bg) != base.as_ref()) && all_dimmed,
        format!("base {base:?}; {}", summary(&filtered)),
    );
    crate::dark_mode::update(true, |settings| settings.mode = crate::dark_reader::Mode::Light);
    timer(800).await;
    let dimmed = probe("light-mode", cx).await;
    let main = frame(&dimmed, "main");
    check.expect("light mode, live", main.as_ref().is_some_and(|r| (0.5..0.9).contains(&lightness(&r.bg)) && r.on), summary(&dimmed));
    crate::dark_mode::update(true, |settings| settings.reset_theme());
    timer(800).await;
    let reset = probe("reset", cx).await;
    check.expect("reset", frame(&reset, "main").is_some_and(|r| r.bg == theme_bg), summary(&reset));

    // 8. The popover's Brightness slider, dragged with pointer events: the
    // page follows while it's dragged, and the value saves when let go.
    cx.update(|cx| browser.update(cx, |pane, cx| pane.set_dark_popover_for_test(true, cx)));
    let frame_now = |cx: &mut AsyncApp| {
        #[cfg(target_os = "macos")]
        if let Some(ns_window) = crate::capture::mac::ns_window_of(window, cx) {
            crate::capture::mac::draw_frame(ns_window);
        }
    };
    for _ in 0..3 {
        frame_now(cx);
        timer(100).await;
    }
    let track = cx.update(|cx| browser.read(cx).dark_panel_for_test().read(cx).track_for_test(crate::dark_reader::Filter::Brightness));
    match track {
        Some(track) => {
            let at = |t: f32| point(track.left() + track.size.width * t, track.center().y);
            let send = |input: PlatformInput, cx: &mut AsyncApp| {
                let _ = window.update(cx, |_, window, cx| {
                    window.dispatch_event(input, cx);
                });
            };
            send(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: at(0.5),
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
            frame_now(cx);
            for step in 1..=5 {
                send(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: at(0.5 - 0.05 * step as f32),
                        pressed_button: Some(MouseButton::Left),
                        modifiers: Modifiers::default(),
                    }),
                    cx,
                );
                frame_now(cx);
                timer(16).await;
            }
            timer(600).await;
            let during = (crate::dark_mode::settings().brightness, frame(&probe("dragging", cx).await, "main").map(|r| r.bg));
            send(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position: at(0.25),
                    modifiers: Modifiers::default(),
                    click_count: 1,
                }),
                cx,
            );
            frame_now(cx);
            let saved = std::fs::read_to_string(
                crate::vaults::support_dir().map(|dir| dir.join(crate::dark_mode::SETTINGS_FILE)).unwrap_or_default(),
            )
            .unwrap_or_default();
            let value = crate::dark_mode::settings().brightness;
            check.expect(
                "popover slider",
                (70..=80).contains(&value) && during.1.as_ref() != Some(&theme_bg) && saved.contains(&format!("\"brightness\": {value}")),
                format!(
                    "brightness {value} (while dragged {} with background {:?}), saved: {}",
                    during.0,
                    during.1,
                    saved.contains(&format!("\"brightness\": {value}"))
                ),
            );
            save_picture(window, path, "dark-popover-dragged", cx);
        }
        None => check.expect("popover slider", false, "the popover's track wasn't drawn"),
    }
    cx.update(|cx| browser.update(cx, |pane, cx| pane.set_dark_popover_for_test(false, cx)));
    crate::dark_mode::update(true, |settings| settings.reset_theme());

    log::info!(
        "dark: {} passed, {} failed{}",
        check.passed.len(),
        check.failed.len(),
        if check.failed.is_empty() { String::new() } else { format!(" ({})", check.failed.join(", ")) }
    );
    let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("notolibra-dark-test-{}", std::process::id())));
}

fn theme_name(cx: &mut AsyncApp) -> &'static str {
    cx.update(|cx| crate::appearance::settings(cx).theme.id())
}

fn save_picture(window: AnyWindowHandle, path: &Path, name: &str, cx: &mut AsyncApp) {
    let file = path.with_file_name(format!("{name}.png"));
    #[cfg(target_os = "macos")]
    if let Some(ns_window) = crate::capture::mac::ns_window_of(window, cx) {
        crate::capture::mac::draw_frame(ns_window);
        match crate::capture::mac::save_window_png(ns_window, &file) {
            Ok(()) => log::info!("dark: saved {}", file.display()),
            Err(error) => log::error!("dark: cannot save {}: {error:#}", file.display()),
        }
    }
}

async fn popover_picture(browser: &Entity<BrowserPane>, window: AnyWindowHandle, path: &Path, name: &str, cx: &mut AsyncApp) {
    cx.update(|cx| browser.update(cx, |pane, cx| pane.set_dark_popover_for_test(true, cx)));
    for _ in 0..3 {
        #[cfg(target_os = "macos")]
        if let Some(ns_window) = crate::capture::mac::ns_window_of(window, cx) {
            crate::capture::mac::draw_frame(ns_window);
        }
        cx.background_executor().timer(Duration::from_millis(150)).await;
    }
    save_picture(window, path, name, cx);
    cx.update(|cx| browser.update(cx, |pane, cx| pane.set_dark_popover_for_test(false, cx)));
    cx.background_executor().timer(Duration::from_millis(150)).await;
}

/// Navigation timing of `NOTOLIBRA_URL`, three loads.
async fn perf(browser: Entity<BrowserPane>, cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    let page: SharedPage = cx.update(|cx| browser.read(cx).page_state());
    let url = std::env::var("NOTOLIBRA_URL").unwrap_or_default();
    const TIMING: &str = r#"(() => {
  const n = performance.getEntriesByType('navigation')[0] || {};
  const fcp = performance.getEntriesByName('first-contentful-paint')[0];
  const c = window[Symbol.for('notolibra.darkReader')];
  console.log('\u0001notolibra-test ' + JSON.stringify({ fcp: fcp ? Math.round(fcp.startTime) : null, dcl: Math.round(n.domContentLoadedEventEnd || 0), load: Math.round(n.loadEventEnd || 0), darkReader: !!(c && c.isEnabled()), styles: document.querySelectorAll('style.darkreader').length, elements: document.getElementsByTagName('*').length }));
})()"#;
    for run in 0..3 {
        if run > 0 {
            cx.update(|cx| browser.read(cx).navigate(&url));
        }
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(30) {
            executor.timer(Duration::from_millis(100)).await;
            let state = page.lock().unwrap();
            if !state.loading && state.painted && started.elapsed() > Duration::from_millis(500) {
                break;
            }
        }
        executor.timer(Duration::from_millis(2500)).await;
        page.lock().unwrap().test_reports.clear();
        cx.update(|cx| browser.read(cx).run_script(TIMING));
        executor.timer(Duration::from_millis(300)).await;
        let report = page.lock().unwrap().test_reports.first().cloned().unwrap_or_default();
        log::info!("dark perf: load {} of {url}: {report}", run + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::{hex_rgb, lightness, rgb};

    #[test]
    fn colours_parse() {
        assert_eq!(rgb("rgb(10, 11, 17)"), Some([10., 11., 17., 1.]));
        assert_eq!(rgb("rgba(0, 0, 0, 0)"), Some([0., 0., 0., 0.]));
        assert!(lightness("rgb(255, 255, 255)") > 0.99);
        assert_eq!(hex_rgb("#0a0b11"), "rgb(10, 11, 17)");
    }
}
