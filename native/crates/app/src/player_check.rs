//! `NOTOLIBRA_PLAYER_TEST=twitch|youtube`: a live video player's own
//! controls, clicked through the app's real input path (AppKit events sent
//! to the hidden window, through gpui and the page's composition surface to
//! the engine), with the browser pane maximized, in the page's normal
//! layout, theatre mode and element fullscreen in the pane.
//!
//! In each layout: the settings cog opens its menu, visibly (on top where
//! it's drawn, not transparent), a second click closes it, rapid clicks
//! (AppKit's click counts 1, 2, 3) each toggle it, and the quality item
//! opens its submenu. Also the volume slider dragged, and the theatre and
//! fullscreen buttons on and off. An injected listener logs every pointer,
//! mouse and focus event the page sees (target and coordinates), so a
//! failure says whether a click reached the page, where, and what the
//! player did with it.
//!
//! Twitch's menu was invisible in theatre mode and fullscreen for
//! signed-out viewers until October 18, 2026 (`site_styles`, fixes.css):
//! the clicks arrived, the menu opened at opacity 0.
//!
//! Run it with `NOTOLIBRA_ENGINE_SWITCHES=mute-audio` (the volume step is
//! skipped, and fails, without it). `NOTOLIBRA_PLAYER_URL` picks the page
//! (default: Twitch's front page's featured channel, or a YouTube video).
//! Logs `player: PASS`/`FAIL` lines and a summary; pictures go beside the
//! `NOTOLIBRA_CAPTURE` path.

use crate::browser_pane::BrowserPane;
use crate::capture::mac;
use gpui_kit::*;
use std::path::Path;
use std::time::Duration;

struct Check {
    passed: Vec<String>,
    failed: Vec<String>,
}

impl Check {
    fn expect(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        if ok {
            log::info!("player: PASS {name}: {detail}");
            self.passed.push(name.to_owned());
        } else {
            log::error!("player: FAIL {name}: {detail}");
            self.failed.push(name.to_owned());
        }
    }
}

/// Logs the events the page receives, in the capture phase at the window,
/// and defines `__notolibraShown(selector)`: whether the first matching
/// element has a box, is opaque and visible through its ancestors, and is
/// what a click at its centre would hit, with the evidence.
const HELPERS: &str = r#"(() => {
  if (window.__notolibraEvents) return;
  window.__notolibraEvents = [];
  const describe = e => {
    if (!e || !e.tagName) return e === window ? 'window' : e === document ? 'document' : String(e);
    const target = e.getAttribute('data-a-target');
    const cls = typeof e.className === 'string' ? e.className.split(' ').filter(Boolean).slice(0, 2).join('.') : '';
    return e.tagName.toLowerCase() + (e.id ? '#' + e.id : '') + (target ? '[' + target + ']' : '') + (cls ? '.' + cls : '');
  };
  window.__notolibraDescribe = describe;
  for (const type of ['pointerdown', 'pointerup', 'mousedown', 'mouseup', 'click', 'dblclick', 'focus', 'blur', 'pointercancel']) {
    addEventListener(type, e => {
      __notolibraEvents.push(type + ' ' + describe(e.target) + (e.clientX !== undefined ? ' ' + Math.round(e.clientX) + ',' + Math.round(e.clientY) + ' detail ' + e.detail : '') + (e.isTrusted ? '' : ' untrusted'));
    }, true);
  }
  // Drags: moves with a button held, and what a range input made of them.
  addEventListener('pointermove', e => { if (e.buttons) __notolibraEvents.push('pointermove ' + describe(e.target) + ' ' + Math.round(e.clientX) + ',' + Math.round(e.clientY)); }, true);
  addEventListener('input', e => __notolibraEvents.push('input ' + describe(e.target) + ' ' + e.target.value), true);
  window.__notolibraShown = selector => {
    const m = [...document.querySelectorAll(selector)].find(e => e.getBoundingClientRect().width > 0) || document.querySelector(selector);
    if (!m) return 'false missing';
    const r = m.getBoundingClientRect();
    if (!(r.width > 0 && r.height > 0)) return 'false no-box';
    let opacity = 1, hidden = false;
    for (let e = m; e; e = e.parentElement) {
      const s = getComputedStyle(e);
      opacity *= parseFloat(s.opacity);
      if (s.display === 'none') hidden = true;
    }
    if (getComputedStyle(m).visibility !== 'visible') hidden = true;
    const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
    const top = !!hit && m.contains(hit);
    return (opacity > 0.5 && !hidden && top) + ' box ' + [r.left, r.top, r.width, r.height].map(Math.round).join(',') + ' opacity ' + opacity.toFixed(2) + ' hidden ' + hidden + ' on-top ' + top + (top ? '' : ' hit ' + describe(hit)) +
      ' fullscreen ' + (document.fullscreenElement ? describe(document.fullscreenElement) : 'none');
  };
})()"#;

fn report_script(body: &str) -> String {
    format!("(() => {{ const report = text => console.log('\\u0001notolibra-test ' + text); {body} }})()")
}

/// The frame the player is in, when it isn't the main frame (an embedded
/// player, filling the page from its top-left corner).
static PLAYER_FRAME: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Runs `body` (which calls `report(text)`) in the player's frame and
/// returns its reports.
async fn ask(browser: &Entity<BrowserPane>, body: &str, cx: &mut AsyncApp) -> Vec<String> {
    let state = cx.update(|cx| browser.read(cx).page_state());
    state.lock().unwrap().test_reports.clear();
    let frame = PLAYER_FRAME.lock().unwrap().clone();
    cx.update(|cx| match (&frame, browser.read(cx).page()) {
        (Some(frame), Some(page)) => page.run_script_in_frame(frame, &report_script(body)),
        _ => browser.read(cx).run_script(&report_script(body)),
    });
    for _ in 0..20 {
        cx.background_executor().timer(Duration::from_millis(50)).await;
        if !state.lock().unwrap().test_reports.is_empty() {
            break;
        }
    }
    cx.background_executor().timer(Duration::from_millis(50)).await;
    std::mem::take(&mut state.lock().unwrap().test_reports)
}

/// The first report starting with `prefix`, without it.
async fn ask_line(browser: &Entity<BrowserPane>, prefix: &str, body: &str, cx: &mut AsyncApp) -> String {
    ask(browser, body, cx).await.into_iter().find_map(|r| r.strip_prefix(prefix).map(str::to_owned)).unwrap_or_default()
}

fn js(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

/// The centre of the first visible element matching `selector`, in page CSS
/// pixels.
async fn locate(browser: &Entity<BrowserPane>, selector: &str, cx: &mut AsyncApp) -> Option<(f32, f32)> {
    let line = ask_line(
        browser,
        "at ",
        &format!(
            "const b = [...document.querySelectorAll({})].find(b => {{ const r = b.getBoundingClientRect(); return r.width > 0 && r.height > 0; }}); \
             if (!b) {{ report('at none'); return; }} const r = b.getBoundingClientRect(); const x = r.left + r.width / 2, y = r.top + r.height / 2; \
             report('at ' + x + ' ' + y + ' hit ' + __notolibraDescribe(document.elementFromPoint(x, y)));",
            js(selector)
        ),
        cx,
    )
    .await;
    log::info!("player: {selector}: {line}");
    let numbers: Vec<f32> = line.split(' ').take(2).filter_map(|n| n.parse().ok()).collect();
    match numbers[..] {
        [x, y] => Some((x, y)),
        _ => None,
    }
}

/// The events the page saw since the last call.
async fn events(browser: &Entity<BrowserPane>, cx: &mut AsyncApp) -> String {
    ask_line(browser, "events ", "report('events ' + (window.__notolibraEvents || ['no listener']).splice(0).join(' | '));", cx).await
}

/// `__notolibraShown(selector)`: (shown, evidence).
async fn shown(browser: &Entity<BrowserPane>, selector: &str, cx: &mut AsyncApp) -> (bool, String) {
    let line = ask_line(browser, "shown ", &format!("report('shown ' + __notolibraShown({}));", js(selector)), cx).await;
    (line.starts_with("true"), line)
}

/// Waits up to `ms` for `selector` to be shown (`want`) or not, as menus
/// fade; the last state, with its evidence.
async fn settle_shown(browser: &Entity<BrowserPane>, selector: &str, want: bool, ms: u64, cx: &mut AsyncApp) -> (bool, String) {
    let started = std::time::Instant::now();
    loop {
        let (open, detail) = shown(browser, selector, cx).await;
        if open == want || started.elapsed() > Duration::from_millis(ms) {
            return (open, detail);
        }
        cx.background_executor().timer(Duration::from_millis(80)).await;
    }
}

struct Site {
    name: &'static str,
    settings_button: &'static str,
    settings_menu: &'static str,
    /// The menu item that opens the quality submenu, and the menu showing it.
    quality_item: &'static str,
    quality_menu: &'static str,
    theatre_button: &'static str,
    /// Script reporting `theatre true|false`.
    theatre_state: &'static str,
    fullscreen_button: &'static str,
    mute_button: &'static str,
    /// The volume slider's track (shown while the mute button is hovered),
    /// and a script reporting `volume <0..1>`.
    volume_track: &'static str,
    volume_state: &'static str,
}

const TWITCH: Site = Site {
    name: "Twitch",
    settings_button: "button[data-a-target=player-settings-button]",
    settings_menu: "[data-a-target=player-settings-menu]",
    quality_item: "[data-a-target=player-settings-menu-item-quality]",
    quality_menu: "[data-a-target=player-settings-menu]:has(input[type=radio])",
    theatre_button: "button[data-a-target=player-theatre-mode-button], button[aria-label^='Theatre Mode']",
    theatre_state: "report('theatre ' + !!document.querySelector('.channel-root__scroll-area--theatre-mode'));",
    fullscreen_button: "button[data-a-target=player-fullscreen-button]",
    mute_button: "button[data-a-target=player-mute-unmute-button]",
    volume_track: "input[data-a-target=player-volume-slider]",
    volume_state: "const v = document.querySelector('input[data-a-target=player-volume-slider]'); report('volume ' + (v ? v.value : -1));",
};

/// The watch page's player (`ytp-*`), or the embedded player's newer
/// interface, which shows its menus in a bottom sheet and has no volume
/// slider or theatre mode (stock Chrome gets the same).
const YOUTUBE: Site = Site {
    name: "YouTube",
    settings_button: "button.ytp-settings-button, button[aria-label='Playback Settings']",
    settings_menu: ".ytp-settings-menu, bottom-sheet-container [role=menu]",
    // Quality is the watch page panel's last item, the sheet's first.
    quality_item: ".ytp-settings-menu .ytp-panel-menu > .ytp-menuitem:last-child, bottom-sheet-container [role=menu] yt-list-item-view-model",
    quality_menu: ".ytp-settings-menu:has(.ytp-quality-menu .ytp-menuitem), bottom-sheet-container yt-list-item-view-model[role=presentation]",
    theatre_button: "button.ytp-size-button",
    theatre_state: "report('theatre ' + !!document.querySelector('ytd-watch-flexy[theater]'));",
    fullscreen_button: "button.ytp-fullscreen-button, button[aria-label='Enter full screen'], button[aria-label='Exit full screen']",
    mute_button: "button.ytp-mute-button",
    volume_track: ".ytp-volume-slider",
    volume_state: "const p = document.getElementById('movie_player'); report('volume ' + (p && p.getVolume ? p.getVolume() / 100 : -1));",
};

pub async fn run(browser: Entity<BrowserPane>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let mode = std::env::var("NOTOLIBRA_PLAYER_TEST").unwrap_or_default();
    let site = if mode == "youtube" { &YOUTUBE } else { &TWITCH };
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    let mut check = Check { passed: Vec::new(), failed: Vec::new() };
    let Some(ns) = mac::ns_window_of(window, cx) else { return };
    let ns = ns as usize;
    mac::set_content_size(ns as *mut _, 1400., 900.);
    let state = cx.update(|cx| browser.read(cx).page_state());
    // YouTube: by default its embedded player in a local page (an
    // iframe filling it, so clicks cross into another process's frame).
    // The watch page (`NOTOLIBRA_PLAYER_URL`) adds theatre mode, but Google
    // answers it with an "unusual traffic" page after many runs.
    let embed_port = (mode == "youtube").then(serve_embed).flatten();
    let url = std::env::var("NOTOLIBRA_PLAYER_URL").ok().unwrap_or_else(|| match (mode.as_str(), embed_port) {
        ("youtube", Some(port)) => format!("http://127.0.0.1:{port}/"),
        ("youtube", None) => "https://www.youtube.com/watch?v=aqz-KE-bpKQ".into(),
        _ => "https://www.twitch.tv/".into(),
    });
    *PLAYER_FRAME.lock().unwrap() = None;
    cx.update(|cx| browser.read(cx).navigate(&url));
    timer(9000).await;
    if url == "https://www.twitch.tv/" {
        // The front page's featured channel, whose own page has the full player.
        let channel = ask_line(
            &browser,
            "channel ",
            "const skip = /^(directory|search|p|downloads|jobs|turbo|settings|subscriptions|inventory|wallet|drops|prime)$/; \
             const a = [...document.querySelectorAll('a[href]')].map(a => a.href).find(h => { const m = h.match(/^https:\\/\\/www\\.twitch\\.tv\\/([a-z0-9_]+)$/i); return m && !skip.test(m[1]); }); \
             report('channel ' + a); if (a) location.href = a;",
            cx,
        )
        .await;
        log::info!("player: channel {channel}");
        timer(10000).await;
    }
    if embed_port.is_some() {
        let frames = cx.update(|cx| browser.read(cx).page().map(|page| page.frames())).unwrap_or_default();
        let frame = frames.iter().find(|frame| frame.url.contains("/embed/"));
        log::info!("player: frames {:?}", frames.iter().map(|frame| &frame.url).collect::<Vec<_>>());
        *PLAYER_FRAME.lock().unwrap() = frame.map(|frame| frame.id.clone());
    }
    log::info!("player: page {}", state.lock().unwrap().url);

    // The browser pane fills the window, as when its group is maximized
    // (Macklin's layout). A click in the pane's toolbar (its address field)
    // makes its group the active one, which the action maximizes.
    for _ in 0..3 {
        let Some(bounds) = cx.update(|cx| browser.read(cx).page_bounds_for_test()) else { break };
        if f32::from(bounds.size.width) > 1000. {
            break;
        }
        let (x, y) = (f64::from(f32::from(bounds.origin.x + bounds.size.width / 2.)), f64::from(f32::from(bounds.origin.y)) - 18.);
        mac::send_mouse(ns as *mut _, mac::MouseKind::Down, x, y);
        mac::send_mouse(ns as *mut _, mac::MouseKind::Up, x, y);
        timer(300).await;
        let _ = window.update(cx, |_, window, cx| window.dispatch_action(Box::new(crate::workspace::ToggleMaximize), cx));
        for _ in 0..10 {
            mac::draw_frame(ns as *mut _);
            timer(100).await;
        }
    }
    log::info!("player: page bounds {:?}", cx.update(|cx| browser.read(cx).page_bounds_for_test()));

    // Play, muted; past a mature-content gate or a consent banner (by
    // script: they aren't what's checked).
    let mut playing = String::new();
    for _ in 0..12 {
        playing = ask_line(
            &browser,
            "video ",
            "document.querySelector('[data-a-target=player-overlay-mature-accept], [data-a-target=content-classification-gate-overlay-start-watching-button]')?.click(); \
             [...document.querySelectorAll('[data-a-target^=consent-banner-accept], button')].find(b => /^(Proceed|Accept)$/.test(b.textContent.trim()) || /^consent-banner-accept/.test(b.getAttribute('data-a-target') || ''))?.click(); \
             const v = [...document.querySelectorAll('video')].sort((a, b) => b.clientWidth - a.clientWidth)[0]; \
             if (!v) { report('video none'); return; } v.muted = true; if (v.paused) v.play().catch(() => {}); \
             report('video ' + v.currentTime.toFixed(1) + ' ' + v.videoWidth + 'x' + v.videoHeight);",
            cx,
        )
        .await;
        if playing.split(' ').next().and_then(|t| t.parse::<f32>().ok()).is_some_and(|t| t > 0.) {
            break;
        }
        timer(1500).await;
    }
    log::info!("player: video {playing}");
    // A consent banner that came late shrinks the page (and Twitch then
    // drops its theatre button).
    let consent = ask_line(&browser, "consent ", "const b = [...document.querySelectorAll('[data-a-target^=consent-banner-accept], button')].find(b => /^(Proceed|Accept)$/.test(b.textContent.trim()) || /^consent-banner-accept/.test(b.getAttribute('data-a-target') || '')); if (b) b.click(); report('consent ' + !!b);", cx).await;
    log::info!("player: consent banner {consent}");
    timer(1500).await;
    ask(&browser, &format!("{HELPERS}; report('helpers');"), cx).await;
    let controls = ask_line(&browser, "controls ", "report('controls ' + [...document.querySelectorAll('button')].map(b => (b.getAttribute('data-a-target') || b.getAttribute('aria-label') || b.className.split(' ')[0]) + '@' + [b.getBoundingClientRect().left, b.getBoundingClientRect().top, b.getBoundingClientRect().width].map(Math.round)).slice(0, 60).join(' | '));", cx).await;
    // The buttons present, for when a step can't find its own.
    log::info!("player: controls {controls}");
    if site.name == "Twitch" {
        let footer =
            ask_line(&browser, "footer ", "report('footer ' + !!document.getElementById('twilight-sticky-footer-root'));", cx).await;
        log::info!("player: signed-out footer present: {footer}");
    }

    let page_origin = |cx: &mut AsyncApp| {
        cx.update(|cx| browser.read(cx).page_bounds_for_test())
            .map(|b| (f64::from(f32::from(b.origin.x)), f64::from(f32::from(b.origin.y))))
    };
    let shot = |name: &str| {
        mac::draw_frame(ns as *mut _);
        let file = path.with_file_name(format!(
            "{}-{}-{name}.png",
            path.file_stem().unwrap_or_default().to_string_lossy(),
            site.name.to_lowercase()
        ));
        let _ = mac::save_window_png(ns as *mut _, &file);
    };
    // Hovers the player (its controls show), then the target, and clicks
    // with AppKit's click count.
    let click = |x: f32, y: f32, count: isize, cx: &mut AsyncApp| {
        let origin = page_origin(cx).unwrap_or_default();
        let (wx, wy) = (origin.0 + x as f64, origin.1 + y as f64);
        mac::send_mouse(ns as *mut _, mac::MouseKind::Moved, wx - 3., wy - 3.);
        mac::send_mouse(ns as *mut _, mac::MouseKind::Moved, wx, wy);
        mac::send_mouse_clicks(ns as *mut _, mac::MouseKind::Down, wx, wy, 0, count);
        mac::send_mouse_clicks(ns as *mut _, mac::MouseKind::Up, wx, wy, 0, count);
    };
    // YouTube's embedded player has no theatre mode.
    let embedded = PLAYER_FRAME.lock().unwrap().is_some();
    let layouts: &[&str] = if embedded { &["normal", "fullscreen"] } else { &["normal", "theatre", "fullscreen"] };
    for &layout in layouts {
        wake(&browser, ns, cx).await;
        timer(400).await;
        let Some((x, y)) = locate(&browser, site.settings_button, cx).await else {
            check.expect(&format!("{layout}: the settings button"), false, "not found");
            continue;
        };
        events(&browser, cx).await;
        click(x, y, 1, cx);
        let (open, detail) = settle_shown(&browser, site.settings_menu, true, 1500, cx).await;
        let seen = events(&browser, cx).await;
        shot(&format!("{layout}-menu"));
        check.expect(&format!("{layout}: a click on the settings cog opens its menu, visibly"), open, format!("{detail}; events {seen}"));
        click(x, y, 1, cx);
        let (open, detail) = settle_shown(&browser, site.settings_menu, false, 1500, cx).await;
        let seen = events(&browser, cx).await;
        check.expect(&format!("{layout}: a second click closes it"), !open, format!("{detail}; events {seen}"));
        // Rapid clicks, as AppKit counts them (1, 2, 3): each toggles.
        let mut toggles = Vec::new();
        for count in 1..=3 {
            click(x, y, count, cx);
            toggles.push(settle_shown(&browser, site.settings_menu, count % 2 == 1, 800, cx).await.0);
        }
        let seen = events(&browser, cx).await;
        check.expect(
            &format!("{layout}: rapid clicks (click counts 1, 2, 3) each toggle the menu"),
            toggles == [true, false, true],
            format!("{toggles:?}; events {seen}"),
        );
        if !shown(&browser, site.settings_menu, cx).await.0 {
            click(x, y, 1, cx);
            timer(600).await;
        }
        match locate(&browser, site.quality_item, cx).await {
            Some((qx, qy)) => {
                click(qx, qy, 1, cx);
                let (open, detail) = settle_shown(&browser, site.quality_menu, true, 1500, cx).await;
                let seen = events(&browser, cx).await;
                shot(&format!("{layout}-quality"));
                check.expect(&format!("{layout}: the quality item opens its submenu, visibly"), open, format!("{detail}; events {seen}"));
            }
            None => check.expect(&format!("{layout}: the quality item"), false, "not found"),
        }
        // Closed again by the cog (a submenu's own back button aside).
        wake(&browser, ns, cx).await;
        timer(300).await;
        if let Some((x, y)) = locate(&browser, site.settings_button, cx).await {
            if shown(&browser, site.settings_menu, cx).await.0 {
                click(x, y, 1, cx);
                timer(500).await;
            }
        }
        events(&browser, cx).await;

        if layout == "normal" && !embedded {
            volume(&browser, site, ns, &mut check, cx).await;
        }
        // Into the next layout with the player's own button.
        let (button, name) = match layout {
            "normal" if embedded => (site.fullscreen_button, "fullscreen"),
            "normal" => (site.theatre_button, "theatre"),
            "theatre" => (site.fullscreen_button, "fullscreen"),
            _ => (site.fullscreen_button, "leaving fullscreen"),
        };
        wake(&browser, ns, cx).await;
        timer(300).await;
        let Some((bx, by)) = locate(&browser, button, cx).await else {
            check.expect(&format!("{name}: its button"), false, "not found");
            continue;
        };
        click(bx, by, 1, cx);
        // The scrollbar column and fullscreen settle (the page resizes once).
        for _ in 0..25 {
            mac::draw_frame(ns as *mut _);
            timer(100).await;
        }
        let fullscreen = state.lock().unwrap().scroll.is_some_and(|m| m.fullscreen);
        let theatre = ask_line(&browser, "theatre ", site.theatre_state, cx).await == "true";
        let seen = events(&browser, cx).await;
        let ok = match name {
            "theatre" => theatre && !fullscreen,
            "fullscreen" => fullscreen && theatre == (layout == "theatre"),
            _ => !fullscreen,
        };
        check.expect(&format!("the {name} button works"), ok, format!("theatre {theatre}, fullscreen {fullscreen}; events {seen}"));
    }
    shot("end");
    log::info!("player: {} passed, {} failed {:?}", check.passed.len(), check.failed.len(), check.failed);
}

/// Serves a page whose only content is YouTube's embedded player, filling
/// it (an embed loaded as the top-level page refuses to play: error 153).
fn serve_embed() -> Option<u16> {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
    let port = listener.local_addr().ok()?.port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let body = "<!doctype html><title>embedded player</title><style>html,body{margin:0;height:100%;overflow:hidden;background:#000}iframe{position:fixed;inset:0;width:100%;height:100%;border:0}</style>\
                <iframe src=\"https://www.youtube-nocookie.com/embed/aqz-KE-bpKQ?autoplay=1&mute=1\" allow=\"autoplay; fullscreen\" allowfullscreen></iframe>";
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body.as_bytes());
        }
    });
    Some(port)
}

/// The volume once it has reached `wanted`, or after 2 s: where the
/// player's controls lie over its extensions' cross-site frame, the engine
/// asks the page's renderer what is under the pointer, so on a busy page a
/// drag can land a few hundred milliseconds late (as in Chrome).
async fn settle_volume(browser: &Entity<BrowserPane>, site: &Site, wanted: std::ops::Range<f64>, cx: &mut AsyncApp) -> String {
    let mut value = String::new();
    for _ in 0..20 {
        cx.background_executor().timer(Duration::from_millis(100)).await;
        value = ask_line(browser, "volume ", site.volume_state, cx).await;
        if value.parse::<f64>().is_ok_and(|v| wanted.contains(&v)) {
            break;
        }
    }
    value
}

/// Moves the pointer over the player so its controls show.
async fn wake(browser: &Entity<BrowserPane>, ns: usize, cx: &mut AsyncApp) {
    let origin = cx
        .update(|cx| browser.read(cx).page_bounds_for_test())
        .map(|b| (f64::from(f32::from(b.origin.x)), f64::from(f32::from(b.origin.y))));
    if let (Some((x, y)), Some(origin)) = (locate(browser, "video", cx).await, origin) {
        mac::send_mouse(ns as *mut _, mac::MouseKind::Moved, origin.0 + x as f64, origin.1 + y as f64);
        mac::send_mouse(ns as *mut _, mac::MouseKind::Moved, origin.0 + x as f64 + 12., origin.1 + y as f64 + 12.);
    }
}

/// Drags the volume slider (shown while the mute button is hovered) to its
/// left end, then three quarters along: the volume follows.
async fn volume(browser: &Entity<BrowserPane>, site: &Site, ns: usize, check: &mut Check, cx: &mut AsyncApp) {
    let muted = std::env::var("NOTOLIBRA_ENGINE_SWITCHES").is_ok_and(|switches| switches.split(',').any(|s| s == "mute-audio"));
    if !muted {
        check.expect("the volume slider drags", false, "skipped: run with NOTOLIBRA_ENGINE_SWITCHES=mute-audio so it stays silent");
        return;
    }
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    let Some(origin) = cx
        .update(|cx| browser.read(cx).page_bounds_for_test())
        .map(|b| (f64::from(f32::from(b.origin.x)), f64::from(f32::from(b.origin.y))))
    else {
        return;
    };
    let Some((mx, my)) = locate(browser, site.mute_button, cx).await else {
        check.expect("the volume slider drags", false, "no mute button");
        return;
    };
    mac::send_mouse(ns as *mut _, mac::MouseKind::Moved, origin.0 + mx as f64, origin.1 + my as f64);
    // The slider slides open: measure it once its width holds.
    let mut track = String::new();
    for _ in 0..10 {
        timer(250).await;
        let now = ask_line(
            browser,
            "track ",
            &format!(
                "const t = [...document.querySelectorAll({})].find(t => t.getBoundingClientRect().width > 0); const r = t && t.getBoundingClientRect(); \
                 report('track ' + (r ? [r.left, r.top, r.width, r.height].join(' ') : 'none'));",
                js(site.volume_track)
            ),
            cx,
        )
        .await;
        if now == track && now != "none" {
            break;
        }
        track = now;
    }
    let n: Vec<f64> = track.split(' ').filter_map(|n| n.parse().ok()).collect();
    let [left, top, width, height] = n[..] else {
        check.expect("the volume slider drags", false, format!("no slider shown ({track})"));
        return;
    };
    let y = origin.1 + top + height / 2.;
    let at = |fraction: f64| origin.0 + left + width * fraction;
    // A drag paced as a mouse reports it (every 16 ms): over a page with
    // cross-site frames the engine may ask the renderer what's under the
    // pointer, and drops moves that queue behind the question, as Chrome does.
    let drag = |from: f64, to: f64| {
        let timer = &timer;
        async move {
            mac::send_mouse(ns as *mut _, mac::MouseKind::Moved, at(from), y);
            mac::send_mouse(ns as *mut _, mac::MouseKind::Down, at(from), y);
            for step in 1..=8 {
                timer(16).await;
                mac::send_mouse(ns as *mut _, mac::MouseKind::Dragged, at(from + (to - from) * step as f64 / 8.), y);
            }
            timer(16).await;
            mac::send_mouse(ns as *mut _, mac::MouseKind::Up, at(to), y);
        }
    };
    let before = ask_line(browser, "volume ", site.volume_state, cx).await;
    drag(0.5, -0.1).await;
    let low = settle_volume(browser, site, 0. ..0.1, cx).await;
    drag(0.05, 0.75).await;
    let high = settle_volume(browser, site, 0.5..0.95, cx).await;
    let (low_v, high_v) = (low.parse::<f64>().unwrap_or(-1.), high.parse::<f64>().unwrap_or(-1.));
    let seen = events(browser, cx).await;
    check.expect(
        "the volume slider drags",
        (0. ..0.1).contains(&low_v) && (0.5..0.95).contains(&high_v),
        format!(
            "track {track}; volume {before} → {low} (dragged to the left end) → {high} (to three quarters); events {}",
            seen.chars().take(1500).collect::<String>()
        ),
    );
}
