//! No white (or other non-theme) frames across navigations, checked
//! off-screen (`NOTOLIBRA_FLASH_TEST=1` with `NOTOLIBRA_CAPTURE`;
//! native/README.md, Browser engine → Page reveal and background).
//!
//! Local pages from a server of the run's own, on three sites
//! (`flash-a.localhost`, `flash-b.localhost`, `flash-c.localhost`, so
//! navigations between them swap renderer processes): a page with no
//! background of its own (white by design), a light page, a dark page, a
//! page whose render-blocking style sheet arrives 2.5 s late, a page whose
//! body arrives 2.5 s after its head, one its script builds 2.5 s after it
//! loads, one that animates a spinner until its body arrives 2.5 s late, a
//! redirect chain across the three
//! sites, a refused connection (an error page), back, forward, reload, a
//! killed renderer and its reload, `about:blank`, and a PDF (shown in the
//! pane's PDF view, over the hidden page) and back from it. Each page draws a
//! two-colour marker at its top-left, so a frame says which page it shows.
//!
//! Navigations go through the app's own paths (the address bar's Enter, a
//! link the page clicks, the toolbar's back, forward and reload). Every
//! frame the engine delivers and every frame the pane shows from the
//! navigation's start until the page has settled is sampled as it arrives
//! (`osr::flash`), with the page surface's visibility, and replayed:
//! - a frame fails when at least a fifth of it is near white, unless it
//!   shows a page (by its marker) whose settled frame is itself that white
//!   (a page that is white by its own design, with dark mode off for it);
//! - a uniform (blank) frame fails unless it's the theme's note surface;
//! - while the surface is hidden, the pane shows the theme's surface.
//!
//! Passes: dark mode on, off, and off for the three sites, each in two
//! themes (Second Brain, Tokyo Night; the theme change needs the run's
//! scratch vault, which capture runs have). `NOTOLIBRA_FLASH_TEST=quick`
//! runs dark mode on in the first theme only; `NOTOLIBRA_FLASH_MODES=
//! on,off,site-off` and `NOTOLIBRA_FLASH_THEMES=second-brain,tokyo-night`
//! pick. `NOTOLIBRA_FLASH_LIVE=1` adds a search typed into the address bar
//! (the default search engine, live) to the first pass. Logs `flash: PASS`
//! / `FAIL` lines, the white frames delivered and shown, and a summary.

use crate::browser_pane::BrowserPane;
use crate::osr::flash::{self, Event, Sample};
use gpui_kit::*;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// How long a late resource keeps the page waiting.
const LATE: Duration = Duration::from_millis(2500);

/// A page's marker colours (the two squares `flash::MARKER` reads).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Marker(&'static str, [u8; 3], [u8; 3]);

const PLAIN: Marker = Marker("plain", [0xe0, 0x1e, 0x1e], [0x1e, 0xc8, 0x3c]);
const LIGHT: Marker = Marker("light", [0x1e, 0xc8, 0x3c], [0x28, 0x46, 0xe6]);
const DARK: Marker = Marker("dark", [0x28, 0x46, 0xe6], [0xf0, 0xc8, 0x14]);
const SLOW_CSS: Marker = Marker("slow-css", [0xf0, 0xc8, 0x14], [0xc8, 0x28, 0xc8]);
const SLOW_HTML: Marker = Marker("slow-html", [0xc8, 0x28, 0xc8], [0x14, 0xc8, 0xd2]);
const LATE_SCRIPT: Marker = Marker("late-script", [0x14, 0xc8, 0xd2], [0xe0, 0x1e, 0x1e]);
const SPINNER: Marker = Marker("spinner", [0xe0, 0x1e, 0x1e], [0x28, 0x46, 0xe6]);
const MARKERS: [Marker; 7] = [PLAIN, LIGHT, DARK, SLOW_CSS, SLOW_HTML, LATE_SCRIPT, SPINNER];

impl Marker {
    fn shown_in(&self, sample: &Sample) -> bool {
        let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(x, y)| (*x as i32 - y as i32).abs() <= 40);
        near(sample.marker[0], self.1) && near(sample.marker[1], self.2)
    }
}

fn marker_of(sample: &Sample) -> Option<Marker> {
    MARKERS.into_iter().find(|marker| marker.shown_in(sample))
}

fn hex(color: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2])
}

fn page(marker: Marker, head: &str, body_extra: &str) -> String {
    let [a, b] = [hex(marker.1), hex(marker.2)];
    let name = marker.0;
    let text = "Notolibra's browser pane must never show a white frame between pages, whatever the page, the site or the theme. \
        This paragraph is ordinary text, so the page has contentful paint and some height. ";
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><title>{name}</title>{head}</head><body>
<canvas id="marker" width="64" height="24" style="position:fixed;left:8px;top:8px;width:64px;height:24px;z-index:9"></canvas>
<script>{{const c=document.getElementById('marker').getContext('2d');c.fillStyle='{a}';c.fillRect(0,0,32,24);c.fillStyle='{b}';c.fillRect(32,0,32,24);}}</script>
<main style="padding:56px 24px 24px;font:16px -apple-system,sans-serif"><h1>The {name} page</h1>{body_extra}
<p>{text}{text}</p><p>{text}</p><p>{text}{text}{text}</p></main></body></html>"#
    )
}

/// The test server's port (started on first use).
fn port() -> u16 {
    static PORT: OnceLock<u16> = OnceLock::new();
    *PORT.get_or_init(serve)
}

/// The run's first page.
pub fn first_page() -> String {
    url("a", "/plain")
}

fn url(site: &str, path: &str) -> String {
    format!("http://flash-{site}.localhost:{}{path}", port())
}

fn serve() -> u16 {
    let Ok(listener) = std::net::TcpListener::bind("127.0.0.1:0") else {
        log::error!("flash: cannot start the test page server");
        return 0;
    };
    let port = listener.local_addr().map(|addr| addr.port()).unwrap_or(0);
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        // A thread per connection: Chromium opens connections ahead of its
        // requests, and an idle or late one mustn't hold up the rest.
        for mut stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut request = [0u8; 4096];
                let n = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..n]);
                let target = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let path = target.split('?').next().unwrap_or("/");
                let respond = |stream: &mut std::net::TcpStream, status: &str, kind: &str, extra: &str, body: &str| {
                    let head = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(body.as_bytes());
                };
                match path {
                    "/plain" => respond(&mut stream, "200 OK", "text/html", "", &page(PLAIN, "", "")),
                    "/light" => respond(
                        &mut stream,
                        "200 OK",
                        "text/html",
                        "",
                        &page(LIGHT, "<style>html{background:#efe7d8;color:#2a2a2a}</style>", ""),
                    ),
                    "/dark" => respond(
                        &mut stream,
                        "200 OK",
                        "text/html",
                        "",
                        &page(
                            DARK,
                            "<meta name=\"color-scheme\" content=\"dark\"><style>html{background:#16181d;color:#dddddd}</style>",
                            "",
                        ),
                    ),
                    "/slow-css" => {
                        respond(&mut stream, "200 OK", "text/html", "", &page(SLOW_CSS, "<link rel=\"stylesheet\" href=\"/slow.css\">", ""))
                    }
                    "/slow.css" => {
                        std::thread::sleep(LATE);
                        respond(&mut stream, "200 OK", "text/css", "", "html{background:#efe7d8;color:#2a2a2a}");
                    }
                    // A spinner (a box, not contentful) at once, animating,
                    // and the page 2.5 s later: the compositor keeps drawing
                    // while the page is held.
                    "/spinner" => {
                        let body = page(
                            SPINNER,
                            "<style>@keyframes spin { to { transform: rotate(360deg) } } #spin { position: fixed; left: 50%; top: 40%; width: 24px; height: 24px; background: #8a8a8a; animation: spin .6s linear infinite }</style>",
                            "",
                        );
                        let split = body.find("<canvas").unwrap_or(0);
                        let first = format!("{}<div id=\"spin\"></div>", &body[..split]);
                        let rest = &body[split..];
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            first.len() + rest.len()
                        );
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(first.as_bytes());
                        let _ = stream.flush();
                        std::thread::sleep(LATE);
                        let _ = stream.write_all(rest.as_bytes());
                    }
                    "/slow-html" => {
                        // The head at once, the body late: the page commits
                        // with nothing to paint.
                        let body = page(SLOW_HTML, "", "");
                        let split = body.find("</head>").unwrap_or(0);
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&body.as_bytes()[..split]);
                        let _ = stream.flush();
                        std::thread::sleep(LATE);
                        let _ = stream.write_all(&body.as_bytes()[split..]);
                    }
                    // Loads at once, but paints nothing until a script
                    // adds the page (marker included) 2.5 s later, as a page
                    // built by its scripts does.
                    "/late-script" => {
                        let full = page(LATE_SCRIPT, "", "");
                        let start = full.find("<body>").map(|i| i + 6).unwrap_or(0);
                        let end = full.rfind("</body>").unwrap_or(full.len());
                        // `</script>` inside the string would end the script.
                        let content = serde_json::to_string(&full[start..end]).unwrap_or_default().replace("</", "<\\/");
                        let html = format!(
                            "<!doctype html><html><head><meta charset=\"utf-8\"><title>late-script</title></head><body><script>setTimeout(() => {{ document.body.innerHTML = {content}; for (const s of document.body.querySelectorAll('script')) {{ const n = document.createElement('script'); n.textContent = s.textContent; s.replaceWith(n); }} }}, {});</script></body></html>",
                            LATE.as_millis()
                        );
                        respond(&mut stream, "200 OK", "text/html", "", &html);
                    }
                    // A PDF: the pane shows it in its PDF view (the
                    // engine commits an empty document of its own).
                    "/doc.pdf" => {
                        let body = crate::web_pdf_check::make_pdf(&["flash check PDF"]);
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/pdf\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&body);
                    }
                    // Three sites in a row.
                    "/redirect-1" => respond(
                        &mut stream,
                        "302 Found",
                        "text/plain",
                        &format!("Location: http://flash-b.localhost:{port}/redirect-2\r\n"),
                        "",
                    ),
                    "/redirect-2" => {
                        respond(&mut stream, "302 Found", "text/plain", &format!("Location: http://flash-c.localhost:{port}/light\r\n"), "")
                    }
                    _ => respond(&mut stream, "404 Not Found", "text/plain", "", "not found"),
                }
            });
        }
    });
    port
}

/// A port nothing listens on: its pages are connection errors.
fn closed_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").and_then(|listener| listener.local_addr()).map(|addr| addr.port()).unwrap_or(9)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    On,
    Off,
    SiteOff,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::On => "on",
            Mode::Off => "off",
            Mode::SiteOff => "site-off",
        }
    }

    fn apply(self) {
        crate::dark_mode::update(true, |settings| {
            settings.enabled = self != Mode::Off;
            settings.sites.clear();
        });
        if self == Mode::SiteOff {
            for site in ["a", "b", "c"] {
                crate::dark_mode::set_site(&url(site, "/"), false, false);
            }
        }
    }
}

/// How a step navigates.
enum Go {
    Typed(String),
    Link(String),
    Back,
    Forward,
    Reload,
}

/// What a step should end on: a page by its marker, or none (error pages,
/// `about:blank`, a killed renderer), and a URL fragment to wait for.
struct Target {
    marker: Option<Marker>,
    url: String,
    /// Wait this long instead of for a load (a killed renderer).
    settle: Option<Duration>,
}

struct Totals {
    passed: Vec<String>,
    failed: Vec<String>,
    white_delivered: usize,
    white_shown: usize,
    frames_delivered: usize,
}

/// The previous step's settled page: its marker, and whether it was white
/// by its own design.
#[derive(Clone, Copy)]
struct Settled {
    marker: Option<Marker>,
    white: bool,
}

pub async fn run(browser: Entity<BrowserPane>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    flash::ENABLED.store(true, std::sync::atomic::Ordering::Relaxed);
    let spec = std::env::var("NOTOLIBRA_FLASH_TEST").unwrap_or_default();
    let quick = spec == "quick";
    let modes: Vec<Mode> = match std::env::var("NOTOLIBRA_FLASH_MODES") {
        Ok(list) => list
            .split(',')
            .filter_map(|m| match m.trim() {
                "on" => Some(Mode::On),
                "off" => Some(Mode::Off),
                "site-off" => Some(Mode::SiteOff),
                _ => None,
            })
            .collect(),
        Err(_) if quick => vec![Mode::On],
        Err(_) => vec![Mode::On, Mode::Off, Mode::SiteOff],
    };
    use note_model::palette::ThemeId;
    let themes: Vec<ThemeId> = match std::env::var("NOTOLIBRA_FLASH_THEMES") {
        Ok(list) => list.split(',').filter_map(|t| ThemeId::ALL.into_iter().find(|id| id.id() == t.trim())).collect(),
        Err(_) if quick => vec![ThemeId::SecondBrain],
        Err(_) => vec![ThemeId::SecondBrain, ThemeId::TokyoNight],
    };
    let live = std::env::var_os("NOTOLIBRA_FLASH_LIVE").is_some();
    let mut totals = Totals { passed: Vec::new(), failed: Vec::new(), white_delivered: 0, white_shown: 0, frames_delivered: 0 };
    let theme_before = cx.update(|cx| crate::appearance::settings(cx).theme);
    let mut first_pass = true;
    for theme in &themes {
        if cx.update(|cx| crate::appearance::settings(cx).theme) != *theme {
            if let Err(error) = cx.update(|cx| crate::appearance::choose_theme(*theme, cx)) {
                log::error!("flash: cannot choose the theme {}: {error}", theme.id());
                continue;
            }
            cx.background_executor().timer(Duration::from_millis(800)).await;
        }
        let surface = cx.update(|cx| crate::dark_mode::theme_colors(crate::appearance::colors(cx)).background);
        let surface = parse_hex(&surface);
        for mode in &modes {
            mode.apply();
            let pass = format!("{}/{}", theme.id(), mode.name());
            log::info!("flash: pass {pass}, theme surface {}", hex(surface));
            run_pass(&browser, window, path, &pass, surface, first_pass && live, &mut totals, cx).await;
            first_pass = false;
        }
    }
    // A theme change reaches an open about:blank at once.
    if themes.len() > 1 {
        let blank = Target { marker: None, url: "about:blank".into(), settle: None };
        step(&browser, window, &Go::Typed("about:blank".into()), &blank, cx).await;
        let other =
            themes.iter().copied().find(|t| *t != cx.update(|cx| crate::appearance::settings(cx).theme)).unwrap_or(ThemeId::TokyoNight);
        let _ = cx.update(|cx| crate::appearance::choose_theme(other, cx));
        let surface = parse_hex(&cx.update(|cx| crate::dark_mode::theme_colors(crate::appearance::colors(cx)).background));
        // No navigation: the open document re-colours itself.
        #[cfg(target_os = "macos")]
        let ns = crate::capture::mac::ns_window_of(window, cx).map(|p| p as usize);
        for _ in 0..40 {
            cx.background_executor().timer(Duration::from_millis(30)).await;
            #[cfg(target_os = "macos")]
            if let Some(ns) = ns {
                crate::capture::mac::draw_frame(ns as *mut _);
            }
        }
        let shown = cx.update(|cx| browser.read(cx).frame_pixels_for_test());
        let middle = shown.map(|(pixels, width, height)| {
            let i = (height / 2 * width + width / 2) * 4;
            [pixels[i + 2], pixels[i + 1], pixels[i]]
        });
        let label = format!("{} about:blank follows a theme change", other.id());
        let ok = middle.is_some_and(|c| c.iter().zip(surface).all(|(a, b)| (*a as i32 - b as i32).abs() <= 3));
        if ok {
            log::info!("flash: PASS {label}: {:?} on {}", middle.map(hex), hex(surface));
            totals.passed.push(label);
        } else {
            log::error!("flash: FAIL {label}: {:?} on {}", middle.map(hex), hex(surface));
            totals.failed.push(label);
        }
    }
    Mode::On.apply();
    let _ = cx.update(|cx| crate::appearance::choose_theme(theme_before, cx));
    flash::ENABLED.store(false, std::sync::atomic::Ordering::Relaxed);
    log::info!(
        "flash: {} passed, {} failed{}; frames delivered {}, white or blank delivered {}, white or blank shown {}",
        totals.passed.len(),
        totals.failed.len(),
        if totals.failed.is_empty() { String::new() } else { format!(" ({})", totals.failed.join(", ")) },
        totals.frames_delivered,
        totals.white_delivered,
        totals.white_shown
    );
}

fn parse_hex(text: &str) -> [u8; 3] {
    let v = u32::from_str_radix(text.trim_start_matches('#'), 16).unwrap_or(0);
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

#[allow(clippy::too_many_arguments)]
async fn run_pass(
    browser: &Entity<BrowserPane>,
    window: AnyWindowHandle,
    path: &Path,
    pass: &str,
    surface: [u8; 3],
    live: bool,
    totals: &mut Totals,
    cx: &mut AsyncApp,
) {
    let error_url = format!("http://flash-a.localhost:{}/", closed_port());
    // Settle on the plain page first (not judged).
    let start = Target { marker: Some(PLAIN), url: url("a", "/plain"), settle: None };
    let mut settled = Settled { marker: None, white: false };
    if let Some(sample) = step(browser, window, &Go::Typed(start.url.clone()), &start, cx).await.2 {
        settled = Settled { marker: marker_of(&sample), white: sample.white >= WHITE };
    }
    let mut steps: Vec<(&str, Go, Target)> = vec![
        ("typed, same origin", Go::Typed(url("a", "/light")), Target { marker: Some(LIGHT), url: url("a", "/light"), settle: None }),
        ("typed, cross-site", Go::Typed(url("b", "/dark")), Target { marker: Some(DARK), url: url("b", "/dark"), settle: None }),
        ("link, same site", Go::Link(url("b", "/plain")), Target { marker: Some(PLAIN), url: url("b", "/plain"), settle: None }),
        (
            "typed, late style sheet, cross-site",
            Go::Typed(url("c", "/slow-css")),
            Target { marker: Some(SLOW_CSS), url: url("c", "/slow-css"), settle: None },
        ),
        (
            "link, late body, cross-site",
            Go::Link(url("a", "/slow-html")),
            Target { marker: Some(SLOW_HTML), url: url("a", "/slow-html"), settle: None },
        ),
        (
            "link, page built late by its script, same site",
            Go::Link(url("a", "/late-script")),
            Target { marker: Some(LATE_SCRIPT), url: url("a", "/late-script"), settle: None },
        ),
        (
            "typed, spinner while the page arrives, cross-site",
            Go::Typed(url("b", "/spinner")),
            Target { marker: Some(SPINNER), url: url("b", "/spinner"), settle: None },
        ),
        (
            "typed, redirects across three sites",
            Go::Typed(url("a", "/redirect-1")),
            Target { marker: Some(LIGHT), url: url("c", "/light"), settle: None },
        ),
        ("typed, error page", Go::Typed(error_url.clone()), Target { marker: None, url: error_url.clone(), settle: None }),
        ("back", Go::Back, Target { marker: Some(LIGHT), url: url("c", "/light"), settle: None }),
        ("forward, error page", Go::Forward, Target { marker: None, url: error_url.clone(), settle: None }),
        ("back again", Go::Back, Target { marker: Some(LIGHT), url: url("c", "/light"), settle: None }),
        ("reload", Go::Reload, Target { marker: Some(LIGHT), url: url("c", "/light"), settle: None }),
        (
            "renderer killed",
            Go::Typed("chrome://kill".into()),
            Target { marker: None, url: String::new(), settle: Some(Duration::from_millis(2500)) },
        ),
        ("reload after the kill", Go::Reload, Target { marker: Some(LIGHT), url: url("c", "/light"), settle: None }),
        ("typed, about:blank", Go::Typed("about:blank".into()), Target { marker: None, url: "about:blank".into(), settle: None }),
        ("typed, from about:blank", Go::Typed(url("b", "/plain")), Target { marker: Some(PLAIN), url: url("b", "/plain"), settle: None }),
        (
            "typed, a PDF (shown in the PDF view)",
            Go::Typed(url("c", "/doc.pdf")),
            Target { marker: None, url: url("c", "/doc.pdf"), settle: Some(Duration::from_millis(2500)) },
        ),
        ("back from the PDF", Go::Back, Target { marker: Some(PLAIN), url: url("b", "/plain"), settle: None }),
    ];
    if live {
        steps.push((
            "typed search, live",
            Go::Typed("notolibra flash check".into()),
            Target { marker: None, url: "duckduckgo.com".into(), settle: None },
        ));
    }
    for (name, go, target) in steps {
        let (events, visible_at_start, stable) = step(browser, window, &go, &target, cx).await;
        if target.marker.is_none() && target.settle.is_none() {
            save_frame(browser, path, &format!("flash-{}-{}", pass.replace('/', "-"), name.replace([' ', ',', ':'], "-")), cx);
        }
        let mut verdict = judge(&events, visible_at_start, settled, &target, stable.as_ref(), surface);
        // The PDF shows in the pane's PDF view, over its hidden page.
        if name.starts_with("typed, a PDF")
            && !cx.update(|cx| browser.read(cx).web_pdf_for_test().is_some() && browser.read(cx).covered_for_test())
        {
            verdict.problems.push("the PDF view isn't shown".into());
        }
        totals.frames_delivered += verdict.delivered;
        totals.white_delivered += verdict.bad_delivered.len();
        totals.white_shown += verdict.bad_shown.len();
        let label = format!("{pass} {name}");
        let detail = format!(
            "{} delivered ({} white or blank), {} shown ({} white or blank){}; settled {}",
            verdict.delivered,
            verdict.bad_delivered.len(),
            verdict.shown,
            verdict.bad_shown.len(),
            verdict.problems.iter().map(|p| format!("; {p}")).collect::<String>(),
            stable.as_ref().map(describe).unwrap_or_else(|| "on nothing".into())
        );
        if verdict.bad_delivered.is_empty() && verdict.bad_shown.is_empty() && verdict.problems.is_empty() {
            log::info!("flash: PASS {label}: {detail}");
            totals.passed.push(label);
        } else {
            log::error!("flash: FAIL {label}: {detail}");
            for line in verdict.bad_shown.iter().take(4) {
                log::error!("flash:   shown {line}");
            }
            for line in verdict.bad_delivered.iter().take(4) {
                log::error!("flash:   delivered {line}");
            }
            log::info!("flash:   timeline {}", verdict.timeline);
            totals.failed.push(label);
        }
        settled = Settled { marker: stable.as_ref().and_then(marker_of), white: stable.as_ref().is_some_and(|s| s.white >= WHITE) };
    }
}

/// Saves the frame the pane shows as `<name>.png` beside the capture path
/// (pages with no marker: the error page, about:blank, a live search).
fn save_frame(browser: &Entity<BrowserPane>, path: &Path, name: &str, cx: &mut AsyncApp) {
    let Some((mut pixels, width, height)) = cx.update(|cx| browser.read(cx).frame_pixels_for_test()) else { return };
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let file = path.with_file_name(format!("{name}.png"));
    match image::RgbaImage::from_raw(width as u32, height as u32, pixels).map(|image| image.save(&file)) {
        Some(Ok(())) => log::info!("flash: saved {}", file.display()),
        _ => log::error!("flash: cannot save {}", file.display()),
    }
}

/// A fifth of the frame near white is a white region.
const WHITE: f32 = 0.2;

fn describe(sample: &Sample) -> String {
    format!(
        "{}% white, {} {:.0}%{}{}",
        (sample.white * 100.).round(),
        hex(sample.mode),
        sample.mode_share * 100.,
        marker_of(sample).map(|m| format!(", the {} page", m.0)).unwrap_or_default(),
        if sample.clear > 0.1 { format!(", {:.0}% clear", sample.clear * 100.) } else { String::new() }
    )
}

/// Navigates and waits for the page to settle. Returns the events from the
/// navigation's start, whether the page surface showed at the start, and
/// the frame shown at the end.
async fn step(
    browser: &Entity<BrowserPane>,
    window: AnyWindowHandle,
    go: &Go,
    target: &Target,
    cx: &mut AsyncApp,
) -> (Vec<(Duration, Event)>, bool, Option<Sample>) {
    let executor = cx.background_executor().clone();
    let page = cx.update(|cx| browser.read(cx).page_state());
    let visible_at_start = cx.update(|cx| browser.read(cx).reveal_state_for_test().1);
    flash::EVENTS.lock().unwrap().clear();
    let started = Instant::now();
    match go {
        Go::Typed(text) => {
            let text = text.clone();
            let browser = browser.clone();
            let _ = window.update(cx, move |_, window, cx| {
                let address = browser.read(cx).address.clone();
                address.update(cx, |input, cx| {
                    input.set_value(text, window, cx);
                    input.focus(window, cx);
                });
                window.dispatch_action(Box::new(gpui_kit::component::input::Enter { secondary: false, shift: false }), cx);
            });
        }
        Go::Link(to) => {
            let script = format!(
                "(() => {{ const a = document.createElement('a'); a.href = {}; a.textContent = 'next'; document.body.appendChild(a); a.click(); }})()",
                serde_json::to_string(to).unwrap_or_default()
            );
            cx.update(|cx| browser.read(cx).run_script(&script));
        }
        Go::Back | Go::Forward | Go::Reload => {
            if let Some(handle) = cx.update(|cx| browser.read(cx).page()) {
                match go {
                    Go::Back => handle.go_back(),
                    Go::Forward => handle.go_forward(),
                    _ => handle.reload(),
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    let ns = crate::capture::mac::ns_window_of(window, cx).map(|p| p as usize);
    let mut loaded_at: Option<Instant> = None;
    let mut seen_loading = false;
    let mut states = Vec::new();
    let mut last_state = (false, String::new(), false);
    while started.elapsed() < Duration::from_secs(20) {
        executor.timer(Duration::from_millis(16)).await;
        // gpui draws no frames by itself while the window is off-screen.
        #[cfg(target_os = "macos")]
        if let Some(ns) = ns {
            crate::capture::mac::draw_frame(ns as *mut _);
        }
        let (loading, current, painted) = {
            let state = page.lock().unwrap();
            (state.loading, state.url.clone(), state.painted)
        };
        if (loading, current.clone(), painted) != last_state {
            states.push(format!(
                "+{} {}{}{}",
                started.elapsed().as_millis(),
                if loading { "loading " } else { "idle " },
                current,
                if painted { " painted" } else { "" }
            ));
            last_state = (loading, current.clone(), painted);
        }
        seen_loading |= loading;
        if let Some(settle) = target.settle {
            if started.elapsed() >= settle {
                break;
            }
            continue;
        }
        // A page with a marker has settled once a frame showing it arrived.
        let marked = target.marker.is_none_or(|marker| {
            flash::EVENTS.lock().unwrap().iter().rev().find_map(|event| match event {
                Event::Shown(_, sample) => Some(marker.shown_in(sample)),
                _ => None,
            }) == Some(true)
        });
        let arrived =
            marked && current.contains(&target.url) && !loading && (seen_loading || started.elapsed() > Duration::from_millis(1500));
        match (arrived, loaded_at) {
            (true, None) => loaded_at = Some(Instant::now()),
            (false, Some(_)) => loaded_at = None,
            (true, Some(at)) if at.elapsed() >= Duration::from_millis(1500) => break,
            _ => {}
        }
    }
    log::debug!("flash: page states {}", states.join(", "));
    let events: Vec<(Duration, Event)> = flash::EVENTS
        .lock()
        .unwrap()
        .drain(..)
        .map(|event| {
            let at = match &event {
                Event::Delivered(at, _) | Event::Shown(at, _) | Event::Visible(at, _) | Event::Note(at, _) => *at,
            };
            (at.saturating_duration_since(started), event)
        })
        .collect();
    let stable = events.iter().rev().find_map(|(_, event)| match event {
        Event::Shown(_, sample) => Some(sample.clone()),
        _ => None,
    });
    // Nothing new shown: the frame on screen is the one from before.
    let stable = stable.or_else(|| LAST_SHOWN.lock().unwrap().clone());
    if let Some(sample) = &stable {
        *LAST_SHOWN.lock().unwrap() = Some(sample.clone());
    }
    (events, visible_at_start, stable)
}

/// The frame shown at the end of the last step.
static LAST_SHOWN: std::sync::Mutex<Option<Sample>> = std::sync::Mutex::new(None);

struct Verdict {
    delivered: usize,
    shown: usize,
    bad_delivered: Vec<String>,
    bad_shown: Vec<String>,
    problems: Vec<String>,
    timeline: String,
}

fn judge(
    events: &[(Duration, Event)],
    visible_at_start: bool,
    before: Settled,
    target: &Target,
    stable: Option<&Sample>,
    surface: [u8; 3],
) -> Verdict {
    // Pages allowed to be white: those whose settled frame is white (by
    // their own design, with dark mode off for them).
    let target_white = stable.is_some_and(|s| s.white >= WHITE && target.marker.is_some_and(|m| m.shown_in(s)));
    let mut allowed: Vec<Marker> = Vec::new();
    if before.white
        && let Some(marker) = before.marker
    {
        allowed.push(marker);
    }
    if target_white && let Some(marker) = target.marker {
        allowed.push(marker);
    }
    let near = |a: [u8; 3], b: [u8; 3], tolerance: i32| a.iter().zip(b).all(|(x, y)| (*x as i32 - y as i32).abs() <= tolerance);
    let bad = |sample: &Sample| -> Option<String> {
        let marker = marker_of(sample);
        if sample.white >= WHITE && !marker.is_some_and(|m| allowed.contains(&m)) {
            return Some(format!("white: {}", describe(sample)));
        }
        if sample.mode_share >= 0.97 && sample.clear < 0.5 && marker.is_none() && !near(sample.mode, surface, 12) {
            return Some(format!("blank, not the theme's surface {}: {}", hex(surface), describe(sample)));
        }
        None
    };
    let mut verdict =
        Verdict { delivered: 0, shown: 0, bad_delivered: Vec::new(), bad_shown: Vec::new(), problems: Vec::new(), timeline: String::new() };
    let mut visible = visible_at_start;
    let mut timeline = Vec::new();
    for (at, event) in events {
        match event {
            Event::Delivered(_, sample) => {
                verdict.delivered += 1;
                if let Some(problem) = bad(sample) {
                    verdict.bad_delivered.push(format!("+{} ms frame {}: {problem}", at.as_millis(), sample.id));
                }
            }
            Event::Shown(_, sample) => {
                verdict.shown += 1;
                if visible && let Some(problem) = bad(sample) {
                    verdict.bad_shown.push(format!("+{} ms frame {}: {problem}", at.as_millis(), sample.id));
                }
                if timeline.len() < 60 {
                    timeline.push(format!("+{} {}{}", at.as_millis(), if visible { "" } else { "(hidden) " }, describe(sample)));
                }
            }
            Event::Note(_, text) => timeline.push(format!("+{} {text}", at.as_millis())),
            Event::Visible(_, now) => {
                if *now != visible {
                    timeline.push(format!("+{} {}", at.as_millis(), if *now { "surface shown" } else { "surface hidden" }));
                    // Shown again: what it shows now counts.
                    if *now
                        && let Some(sample) = events
                            .iter()
                            .take_while(|(t, _)| t <= at)
                            .filter_map(|(_, e)| if let Event::Shown(_, s) = e { Some(s) } else { None })
                            .last()
                        && let Some(problem) = bad(sample)
                    {
                        verdict.bad_shown.push(format!("+{} ms surface shown on frame {}: {problem}", at.as_millis(), sample.id));
                    }
                }
                visible = *now;
            }
        }
    }
    verdict.timeline = timeline.join(" | ");
    match (stable, target.marker) {
        (None, _) => verdict.problems.push("nothing shown".into()),
        (Some(sample), Some(marker)) if !marker.shown_in(sample) => verdict.problems.push(format!("settled without the {} page", marker.0)),
        (Some(sample), None) if visible && target.settle.is_none() && sample.white >= WHITE => {
            verdict.problems.push("settled on white".into())
        }
        _ => {}
    }
    // A new document always draws new frames.
    if verdict.shown == 0 && target.settle.is_none() {
        verdict.problems.push("no new frame shown".into());
    }
    if !visible && target.marker.is_some() {
        verdict.problems.push("the page surface stayed hidden".into());
    }
    verdict
}
