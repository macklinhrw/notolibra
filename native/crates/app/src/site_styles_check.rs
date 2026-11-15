//! `NOTOLIBRA_SITE_STYLES_TEST=twitch|youtube|probe`: video letterboxing in
//! the theme's colour (`site_styles`), in a hidden window whose browser pane
//! is taller than a 16:9 video at its width.
//!
//! For the site's player it finds the video's picture (the element's box
//! less its `object-fit: contain` bars) and samples the window's pixels in
//! the bars above and below it and in the picture, with the setting off
//! (the site's own colours) and on (the theme's note surface), and checks
//! the picture keeps changing (the video itself is untouched). `probe` logs
//! the player's ancestors with their computed backgrounds, for finding
//! selectors. Logs `site-styles: PASS`/`FAIL` lines and a summary.

use crate::browser_pane::BrowserPane;
use crate::capture::mac;
use gpui_kit::*;
use std::path::Path;
use std::time::Duration;

/// Reports the main video's geometry: the player box (the video element,
/// or the nearest ancestor taller than it), the picture within it, and the
/// ancestors' backgrounds.
const PROBE: &str = r#"(() => {
  const report = text => console.log('\u0001notolibra-test ' + text);
  const videos = [...document.querySelectorAll('video')].filter(v => v.getBoundingClientRect().width > 50);
  const v = videos.sort((a, b) => b.getBoundingClientRect().width * b.getBoundingClientRect().height - a.getBoundingClientRect().width * a.getBoundingClientRect().height)[0];
  if (!v) { report('video none'); return; }
  v.muted = true; if (v.paused) v.play().catch(() => {});
  if (!v.videoWidth || v.currentTime <= 0) { report('video waiting'); return; }
  const r = v.getBoundingClientRect();
  let pw = r.width, ph = r.height;
  if (v.videoWidth && v.videoHeight) {
    const scale = Math.min(r.width / v.videoWidth, r.height / v.videoHeight);
    pw = v.videoWidth * scale; ph = v.videoHeight * scale;
  }
  const px = r.left + (r.width - pw) / 2, py = r.top + (r.height - ph) / 2;
  // The player box: the video element, or the nearest ancestor taller than
  // it (YouTube sizes the element to the picture inside a larger player).
  let player = r;
  let depth = 0;
  for (let e = v.parentElement; e && e !== document.body && depth < 5; e = e.parentElement, depth++) {
    const b = e.getBoundingClientRect();
    if (b.height > innerHeight + 1) break;
    if (b.height > r.height + 20 && b.width >= r.width - 1) { player = b; break; }
    if (b.width > r.width + 20) break;
  }
  report('video ' + [player.left, player.top, player.width, player.height, px, py, pw, ph, v.videoWidth, v.videoHeight, v.currentTime].map(n => Math.round(n * 10) / 10).join(' '));
  const chain = [];
  for (let e = v; e && e !== document.documentElement; e = e.parentElement) {
    const b = e.getBoundingClientRect();
    chain.push(e.tagName.toLowerCase() + (e.id ? '#' + e.id : '') + [...e.classList].slice(0, 3).map(c => '.' + c).join('') +
      (e.getAttribute('data-a-target') ? '[data-a-target=' + e.getAttribute('data-a-target') + ']' : '') +
      ' ' + Math.round(b.width) + 'x' + Math.round(b.height) + ' ' + getComputedStyle(e).backgroundColor);
  }
  report('chain ' + chain.join(' < '));
  const sheet = document.getElementById('notolibra-site-styles');
  report('sheet ' + (sheet ? sheet.parentNode.nodeName + ' ' + sheet.textContent.length + ' ' + getComputedStyle(document.documentElement).getPropertyValue('--notolibra-surface') : 'missing'));
})()"#;

fn surface_rgb() -> [u8; 3] {
    let hex = crate::site_styles::surface();
    let n = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0);
    [(n >> 16) as u8, (n >> 8) as u8, n as u8]
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn close(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (*x as i32 - y as i32).abs() <= 6)
}

/// The video's geometry from the last probe report: the player box and the
/// picture, in page CSS pixels.
#[derive(Debug, Clone, Copy)]
struct Video {
    element: [f32; 4],
    picture: [f32; 4],
}

async fn probe(browser: &Entity<BrowserPane>, cx: &mut AsyncApp) -> Option<Video> {
    let state = cx.update(|cx| browser.read(cx).page_state());
    state.lock().unwrap().test_reports.clear();
    cx.update(|cx| browser.read(cx).run_script(PROBE));
    cx.background_executor().timer(Duration::from_millis(500)).await;
    let reports = std::mem::take(&mut state.lock().unwrap().test_reports);
    let mut video = None;
    for report in &reports {
        log::info!("site-styles: {}", report.chars().take(1500).collect::<String>());
        if let Some(numbers) = report.strip_prefix("video ") {
            let n: Vec<f32> = numbers.split(' ').filter_map(|x| x.parse().ok()).collect();
            if n.len() >= 8 {
                video = Some(Video { element: [n[0], n[1], n[2], n[3]], picture: [n[4], n[5], n[6], n[7]] });
            }
        }
    }
    video
}

/// The window's pixels at page CSS points.
async fn sample(browser: &Entity<BrowserPane>, window: AnyWindowHandle, points: &[(f32, f32)], cx: &mut AsyncApp) -> Option<Vec<[u8; 3]>> {
    let ns = mac::ns_window_of(window, cx)?;
    for _ in 0..3 {
        mac::draw_frame(ns);
        cx.background_executor().timer(Duration::from_millis(50)).await;
    }
    // The page's own frame (BGRA), at the window's scale: what the pane
    // shows there (the edges check compares the two), and available while
    // the display sleeps, when the window server's pictures are blank.
    let bounds = cx.update(|cx| browser.read(cx).page_bounds_for_test())?;
    let (pixels, width, height) = cx.update(|cx| browser.read(cx).frame_pixels_for_test())?;
    let scale = width as f32 / f32::from(bounds.size.width).max(1.);
    Some(
        points
            .iter()
            .map(|(x, y)| {
                let (fx, fy) = ((x * scale) as usize, (y * scale) as usize);
                let i = (fy.min(height - 1) * width + fx.min(width - 1)) * 4;
                [pixels[i + 2], pixels[i + 1], pixels[i]]
            })
            .collect(),
    )
}

/// Waits `ms`, drawing a frame every 50 ms: with the display asleep gpui
/// lays out only when asked.
async fn settle(window: AnyWindowHandle, ms: u64, cx: &mut AsyncApp) {
    let ns = mac::ns_window_of(window, cx).map(|p| p as usize);
    for _ in 0..ms / 50 {
        if let Some(ns) = ns {
            mac::draw_frame(ns as *mut _);
        }
        cx.background_executor().timer(Duration::from_millis(50)).await;
    }
}

pub async fn run(browser: Entity<BrowserPane>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let mode = std::env::var("NOTOLIBRA_SITE_STYLES_TEST").unwrap_or_default();
    let url = std::env::var("NOTOLIBRA_SITE_STYLES_URL").ok().unwrap_or_else(|| match mode.as_str() {
        "youtube" => "https://www.youtube.com/watch?v=aqz-KE-bpKQ".into(),
        _ => "https://www.twitch.tv/".into(),
    });
    // A tall pane: the window grows taller than a 16:9 video at the pane's width.
    if let Some(ns) = mac::ns_window_of(window, cx) {
        mac::set_content_size(ns, 1400., 1300.);
    }
    let state = cx.update(|cx| browser.read(cx).page_state());
    cx.update(|cx| browser.read(cx).navigate(&url));
    cx.background_executor().timer(Duration::from_millis(9000)).await;
    // Twitch's front page: open the featured channel, whose player fills the pane.
    if mode != "youtube" && url == "https://www.twitch.tv/" {
        cx.update(|cx| {
            browser.read(cx).run_script(
                "(() => { const skip = /^(directory|search|p|downloads|jobs|turbo|settings|subscriptions|inventory|wallet|drops|prime)$/; \
                 const a = [...document.querySelectorAll('a[href]')].map(a => a.href).find(h => { const m = h.match(/^https:\\/\\/www\\.twitch\\.tv\\/([a-z0-9_]+)$/i); return m && !skip.test(m[1]); }); \
                 console.log('\\u0001notolibra-test channel ' + a); if (a) location.href = a; })()",
            )
        });
        cx.background_executor().timer(Duration::from_millis(10000)).await;
    }
    {
        let mut state = state.lock().unwrap();
        let reports = std::mem::take(&mut state.test_reports);
        log::info!("site-styles: page {}; reports {reports:?}", state.url);
    }
    let letterboxed = |video: &Option<Video>| video.is_some_and(|v| v.picture[3] > 50. && v.element[3] - v.picture[3] > 20.);
    let mut video = probe(&browser, cx).await;
    for _ in 0..10 {
        if video.is_some() {
            break;
        }
        cx.background_executor().timer(Duration::from_millis(1500)).await;
        video = probe(&browser, cx).await;
    }
    // A player sized to its video has no bars: go fullscreen, which in this
    // tall pane fills it, with a real click on the player's own button.
    // Twitch's theatre mode fills the pane's height, without a gesture.
    if !letterboxed(&video) && mode == "twitch" {
        cx.update(|cx| browser.read(cx).run_script("document.querySelector('button[data-a-target=player-theatre-mode-button]')?.click()"));
        cx.background_executor().timer(Duration::from_millis(2000)).await;
        video = probe(&browser, cx).await;
    }
    if !letterboxed(&video) && mode != "probe" {
        let button = if mode == "youtube" { "button.ytp-fullscreen-button" } else { "button[data-a-target=player-fullscreen-button]" };
        for attempt in 0..3 {
            state.lock().unwrap().test_reports.clear();
            cx.update(|cx| {
                browser.read(cx).run_script(&format!(
                    "(() => {{ const b = document.querySelector('{button}'); const r = b ? b.getBoundingClientRect() : null; \
                     console.log('\\u0001notolibra-test button ' + (r ? [r.left + r.width / 2, r.top + r.height / 2].join(' ') : 'none')); }})()"
                ))
            });
            cx.background_executor().timer(Duration::from_millis(400)).await;
            let reports = std::mem::take(&mut state.lock().unwrap().test_reports);
            let at: Vec<f32> = reports
                .iter()
                .find_map(|r| r.strip_prefix("button "))
                .map(|r| r.split(' ').filter_map(|n| n.parse().ok()).collect())
                .unwrap_or_default();
            log::info!("site-styles: fullscreen button {at:?} (attempt {attempt})");
            if let (Some(ns), Some(bounds), &[x, y]) =
                (mac::ns_window_of(window, cx), cx.update(|cx| browser.read(cx).page_bounds_for_test()), at.as_slice())
            {
                let (wx, wy) = ((f32::from(bounds.origin.x) + x) as f64, (f32::from(bounds.origin.y) + y) as f64);
                // Hovering shows the player's controls first.
                mac::send_mouse(ns, mac::MouseKind::Moved, wx, wy - 40.);
                mac::send_mouse(ns, mac::MouseKind::Moved, wx, wy);
                cx.background_executor().timer(Duration::from_millis(400)).await;
                mac::send_mouse(ns, mac::MouseKind::Down, wx, wy);
                cx.background_executor().timer(Duration::from_millis(60)).await;
                mac::send_mouse(ns, mac::MouseKind::Up, wx, wy);
            }
            cx.background_executor().timer(Duration::from_millis(2000)).await;
            video = probe(&browser, cx).await;
            if letterboxed(&video) {
                break;
            }
            // The players' own shortcut, `f`, after a click on the page.
            if let (Some(ns), Some(bounds)) = (mac::ns_window_of(window, cx), cx.update(|cx| browser.read(cx).page_bounds_for_test())) {
                let (wx, wy) =
                    (f64::from(f32::from(bounds.origin.x)) + 20., f64::from(f32::from(bounds.origin.y + bounds.size.height)) - 20.);
                mac::send_mouse(ns, mac::MouseKind::Down, wx, wy);
                mac::send_mouse(ns, mac::MouseKind::Up, wx, wy);
                cx.background_executor().timer(Duration::from_millis(200)).await;
                mac::post_key_with(ns, 3, "f", 0);
            }
            cx.background_executor().timer(Duration::from_millis(2000)).await;
            video = probe(&browser, cx).await;
            if letterboxed(&video) {
                break;
            }
        }
        // The scrollbar's column goes with fullscreen and the page widens
        // once; measure after that (frames drawn meanwhile, as the display
        // may sleep).
        settle(window, 1500, cx).await;
        video = probe(&browser, cx).await;
        let fullscreen = state.lock().unwrap().scroll.is_some_and(|m| m.fullscreen);
        let column = cx.update(|cx| browser.read(cx).scrollbar_column_for_test());
        log::info!("site-styles: fullscreen {fullscreen}, scrollbar column {column}");
    }
    let shot = |name: &str, cx: &mut AsyncApp| {
        if let Some(ns) = mac::ns_window_of(window, cx) {
            mac::draw_frame(ns);
            let file = path.with_file_name(format!("{}-{name}.png", path.file_stem().unwrap_or_default().to_string_lossy()));
            let _ = mac::save_window_png(ns, &file);
        }
    };
    if mode == "probe" {
        shot("probe", cx);
        return;
    }
    let mut passed = 0;
    let mut failed = Vec::new();
    let mut expect = |name: &str, ok: bool, detail: String| {
        if ok {
            log::info!("site-styles: PASS {name}: {detail}");
            passed += 1;
        } else {
            log::error!("site-styles: FAIL {name}: {detail}");
            failed.push(name.to_owned());
        }
    };
    let Some(video) = video else {
        expect("a letterboxed video", false, "no video with bars above and below its picture".into());
        log::info!("site-styles: {passed} passed, {} failed {failed:?}", failed.len());
        return;
    };
    let [ex, ey, ew, eh] = video.element;
    let [px, py, pw, ph] = video.picture;
    let centre = ex + ew / 2.;
    // The bars: midway between the player's edges and the picture's.
    let bars = [(centre, (ey + py) / 2.), (centre, (py + ph + ey + eh) / 2.), (ex + 4., (ey + py) / 2.)];
    let picture = [(px + pw * 0.3, py + ph * 0.4), (px + pw * 0.6, py + ph * 0.6), (px + pw * 0.5, py + ph * 0.5)];
    let points: Vec<(f32, f32)> = bars.iter().chain(picture.iter()).copied().collect();
    if !letterboxed(&Some(video)) {
        expect("a letterboxed video", false, format!("element {:?}, picture {:?}", video.element, video.picture));
        log::info!("site-styles: {passed} passed, {} failed {failed:?}", failed.len());
        return;
    }
    expect("a letterboxed video", true, format!("element {:?}, picture {:?}", video.element, video.picture));
    let surface = surface_rgb();

    // Before: the setting off, the site's own bars.
    crate::dark_mode::update(false, |settings| settings.video_letterbox = false);
    settle(window, 600, cx).await;
    let before = sample(&browser, window, &points, cx).await.unwrap_or_default();
    shot("letterbox-off", cx);
    // After: on (live, without a reload).
    crate::dark_mode::update(false, |settings| settings.video_letterbox = true);
    settle(window, 600, cx).await;
    let after = sample(&browser, window, &points, cx).await.unwrap_or_default();
    shot("letterbox-on", cx);
    settle(window, 700, cx).await;
    let later = sample(&browser, window, &points, cx).await.unwrap_or_default();
    let list = |pixels: &[[u8; 3]]| pixels.iter().map(|p| hex(*p)).collect::<Vec<_>>().join(" ");
    log::info!(
        "site-styles: surface {}; bars and picture before {}; after {}; later {}",
        hex(surface),
        list(&before),
        list(&after),
        list(&later)
    );
    expect(
        "before: the bars are the site's own (not the surface)",
        before.len() == 6 && before[..3].iter().all(|p| !close(*p, surface)),
        list(&before[..before.len().min(3)]),
    );
    expect(
        "after: the bars are the theme's note surface",
        after.len() == 6 && after[..3].iter().all(|p| close(*p, surface)),
        format!("{} against {}", list(&after[..after.len().min(3)]), hex(surface)),
    );
    expect(
        "the picture isn't the surface and keeps changing",
        after.len() == 6 && later.len() == 6 && after[3..].iter().any(|p| !close(*p, surface)) && after[3..] != later[3..],
        format!("{} then {}", list(&after[3.min(after.len())..]), list(&later[3.min(later.len())..])),
    );
    // A theme change re-colours open frames live (what `dark_mode::sync_colors`
    // passes on); a stand-in colour, then the theme's again.
    crate::site_styles::set_surface("#336699".into());
    settle(window, 600, cx).await;
    let recoloured = sample(&browser, window, &points, cx).await.unwrap_or_default();
    crate::site_styles::set_surface(hex(surface));
    settle(window, 600, cx).await;
    expect(
        "a theme change re-colours the bars live",
        recoloured.len() == 6 && recoloured[..3].iter().all(|p| close(*p, [0x33, 0x66, 0x99])),
        list(&recoloured[..recoloured.len().min(3)]),
    );
    let video_after = probe(&browser, cx).await;
    expect(
        "the video keeps its geometry",
        video_after.is_some_and(|v| v.element == video.element && v.picture == video.picture),
        format!("{video_after:?}"),
    );
    log::info!("site-styles: {passed} passed, {} failed {failed:?}", failed.len());
}
