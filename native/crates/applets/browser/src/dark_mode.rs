//! Dark mode for web pages, the browser process's side: the user's
//! settings, the theme's colours, live updates to open pages, and Dark
//! Reader's cross-origin fetches. The engine and what runs in the page are
//! in `dark_reader` (native/README.md, Dark mode for web pages).
//!
//! - **Settings** are app-wide, not per vault (the browser isn't vault
//!   specific): `<support>/web-dark-mode.json` beside `vault.json`, where
//!   verification runs use their temporary profile or `NOTOLIBRA_SUPPORT_DIR`.
//! - **New frames** get Dark Reader and their configuration, built from the
//!   settings and the theme's colours, with their commit
//!   ([`document_start_script`]).
//! - **Open pages** get every change at once, frame by frame
//!   (`dark_reader::update_script`): Dark Reader re-themes in place.
//! - **Fetches:** Dark Reader reads cross-origin style sheets and images
//!   through the extension's background page. Here a frame asks with a
//!   console message (`dark_reader::FETCH_MESSAGE`) and the answer is run in
//!   that frame. Only public `https` resources without credentials are
//!   fetched, with Dark Reader's own limits (`shouldIgnoreCors`): no ports,
//!   IP addresses or local names, nothing resolving to a private address,
//!   and only style sheets and images.

use crate::browser_engine::PageHandle;
use crate::dark_reader::{self, Colors, RendererState, Settings};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// The settings file in the app's support folder.
pub const SETTINGS_FILE: &str = "web-dark-mode.json";

struct DarkMode {
    state: Mutex<RendererState>,
    settings_path: PathBuf,
}

static DARK: OnceLock<DarkMode> = OnceLock::new();

/// What a page's top frame reported (`dark_reader::STATUS_MESSAGE`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageStatus {
    /// Nothing yet (or Dark Reader doesn't run on the page).
    #[default]
    Unknown,
    On,
    Off,
    /// The page has a dark theme of its own, so it's left alone.
    Detected,
    /// Themed although the page has a dark theme of its own.
    Forced,
}

impl PageStatus {
    pub fn parse(text: &str) -> Option<PageStatus> {
        Some(match text {
            "on" => PageStatus::On,
            "off" => PageStatus::Off,
            "detected" => PageStatus::Detected,
            "forced" => PageStatus::Forced,
            _ => return None,
        })
    }
}

/// Loads the saved settings from `support_dir`. Once, before the engine
/// starts.
pub fn start(support_dir: &Path) {
    let settings_path = support_dir.join(SETTINGS_FILE);
    let settings = match std::fs::read_to_string(&settings_path) {
        Ok(text) => serde_json::from_str::<Settings>(&text).map(Settings::clamped).unwrap_or_else(|error| {
            log::warn!("dark mode: {}: {error}; using the defaults", settings_path.display());
            Settings::default()
        }),
        Err(_) => Settings::default(),
    };
    crate::site_styles::set_enabled(settings.video_letterbox);
    DARK.get_or_init(|| DarkMode { state: Mutex::new(RendererState { settings, colors: None }), settings_path });
}

pub fn settings() -> Settings {
    DARK.get().map(|dark| dark.state.lock().unwrap().settings.clone()).unwrap_or_default()
}

/// Changes the settings and applies them to open pages at once. `save`
/// also writes them (and the renderers' copy); a slider being dragged
/// applies without saving until it's let go.
pub fn update(save: bool, change: impl FnOnce(&mut Settings)) {
    let Some(dark) = DARK.get() else { return };
    let (old, state) = {
        let mut state = dark.state.lock().unwrap();
        let old = state.settings.clone();
        change(&mut state.settings);
        state.settings = state.settings.clone().clamped();
        (old, state.clone())
    };
    if old != state.settings {
        apply_to_open_pages(Some(&old), &state);
    }
    crate::site_styles::set_enabled(state.settings.video_letterbox);
    if save {
        let text = serde_json::to_string_pretty(&state.settings).unwrap_or_default();
        if let Err(error) = crate::ubo_resources::write_atomic(&dark.settings_path, text.as_bytes()) {
            log::warn!("dark mode: cannot save {}: {error:#}", dark.settings_path.display());
        }
    }
}

/// Switches dark mode for `page_url`'s site, as the extension's site
/// toggle does: off adds the site to the "disabled for" list; on removes
/// it, or, when the page has a dark theme of its own (`own_dark_theme`),
/// adds it to "enabled for".
pub fn set_site(page_url: &str, on: bool, own_dark_theme: bool) {
    let Some(host) = crate::ad_block::site_of(page_url) else { return };
    update(true, |settings| {
        if on && !own_dark_theme {
            settings.sites.remove(&host);
        } else {
            settings.sites.insert(host, on);
        }
    });
}

/// Whether the page at `page_url` has a dark theme of its own, as far as
/// is known: its top frame detected one, or it's a built-in dark site.
pub fn own_dark_theme(page_url: &str, status: PageStatus) -> bool {
    matches!(status, PageStatus::Detected | PageStatus::Forced) || dark_reader::dark_listed(page_url)
}

/// Whether Dark Reader themes the page at `page_url` now.
pub fn active(page_url: &str, status: PageStatus) -> bool {
    let settings = settings();
    if !settings.applies(page_url) {
        return false;
    }
    settings.site_choice(page_url) == Some(true) || status != PageStatus::Detected
}

/// The dark scheme's colours for the current theme: the note surface, and
/// the note text unless its contrast on that surface is below 7:1 (WCAG
/// AAA), when the interface text reads better (Solarized's note text is
/// 4.75:1, its interface text 5.61:1; the others' note text is 7.04:1 or
/// more). That text is then lifted, keeping its tint, to Dark Reader's own
/// 14.02:1: Dark Reader makes it the page's brightest text and scales the
/// rest below it, so at the theme's 7:1 every page read dim even at 100%
/// brightness.
pub fn theme_colors(colors: &crate::appearance::Colors) -> Colors {
    use note_model::palette::{Var, contrast};
    let palette = colors.palette();
    let hex = |color: note_model::palette::Color| format!("#{:06x}", color.to_rgba() >> 8);
    let surface = palette.or(Var::NoteSurface, Var::Window);
    let note = palette.or(Var::NoteText, Var::Text);
    let interface = palette.or(Var::Text, Var::NoteText);
    let text = if contrast(note, surface) >= 7. || contrast(note, surface) >= contrast(interface, surface) { note } else { interface };
    Colors { background: hex(surface), text: hex(lift(text, surface, DARK_READER_CONTRAST)) }
}

/// Dark Reader's default text on its default background, `#e8e6e3` on `#181a1b`.
const DARK_READER_CONTRAST: f32 = 14.02;

/// `text` mixed toward white (or black, on a light surface) just enough to
/// reach `target` on `surface`, or as far as it goes.
fn lift(text: note_model::palette::Color, surface: note_model::palette::Color, target: f32) -> note_model::palette::Color {
    use note_model::palette::{Color, contrast, mix};
    let extreme = if surface.luminance() < 0.18 { Color::WHITE } else { Color::rgb(0x000000) };
    if contrast(text, surface) >= target {
        return text;
    }
    if contrast(extreme, surface) <= target {
        return extreme;
    }
    // Contrast grows with the share of `extreme`: bisect for the least.
    let (mut low, mut high) = (0f32, 1f32);
    for _ in 0..20 {
        let share = (low + high) / 2.;
        if contrast(mix(extreme, share, text), surface) >= target { high = share } else { low = share }
    }
    mix(extreme, high, text)
}

/// Dark Reader for a frame about to load (the engine's document-start
/// scripts): its bundle and the frame's configuration, or `None` when the
/// page isn't themed.
pub fn document_start_script(frame_url: &str, top_url: &str, main: bool, frame_id: &str) -> Option<String> {
    let state = DARK.get()?.state.lock().unwrap().clone();
    let config = dark_reader::injection(&state, &dark_reader::Frame { url: frame_url, top: top_url, main, id: frame_id })?;
    Some(format!("{}\n{config}", dark_reader::boot_script()))
}

/// Picks up the current theme's colours: at startup and on every
/// appearance change. Open pages re-colour in place.
pub fn sync_colors(cx: &gpui_kit::App) {
    let colors = theme_colors(crate::appearance::colors(cx));
    // Site styles' letterboxing takes the same note surface, and so does
    // the engine wherever a page has nothing to show yet.
    crate::site_styles::set_surface(colors.background.clone());
    if let Ok(rgb) = u32::from_str_radix(colors.background.trim_start_matches('#'), 16) {
        crate::browser_engine::set_surface_color([(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8]);
    }
    let Some(dark) = DARK.get() else { return };
    let state = {
        let mut state = dark.state.lock().unwrap();
        if state.colors.as_ref() == Some(&colors) {
            return;
        }
        log::info!("dark mode: page colours {} on {}", colors.text, colors.background);
        state.colors = Some(colors);
        state.clone()
    };
    apply_to_open_pages(None, &state);
}

/// Runs each open frame's update (`dark_reader::update_script`).
fn apply_to_open_pages(old: Option<&Settings>, state: &RendererState) {
    for page in crate::browser_engine::open_pages() {
        for_each_frame(&page, |url, top, main, id| {
            if let Some(script) = dark_reader::update_script(old, state, &dark_reader::Frame { url, top, main, id }) {
                page.run_script_in_frame(id, &script);
            }
        });
    }
}

/// Calls `f(url, top url, is main, id)` for each frame of `page`.
fn for_each_frame(page: &PageHandle, mut f: impl FnMut(&str, &str, bool, &str)) {
    let frames = page.frames();
    let top = frames.iter().find(|frame| frame.main).map(|frame| frame.url.clone()).unwrap_or_default();
    for frame in &frames {
        f(&frame.url, &top, frame.main, &frame.id);
    }
}

/// The top frame of `page` found a dark theme of its own: its other
/// frames are left alone too.
pub fn top_detected(page: &PageHandle) {
    for frame in page.frames().iter().filter(|frame| !frame.main) {
        page.run_script_in_frame(&frame.id, dark_reader::TOP_DETECTED_SCRIPT);
    }
}

// ---- Fetches ---------------------------------------------------------------

struct FetchJob {
    page: PageHandle,
    frame: String,
    request: String,
    url: String,
}

/// Fetched resources by URL, as `(mime, base64)`, and the order they came
/// in, so the oldest go first once `CACHE_LIMIT` is reached.
#[derive(Default)]
struct Cache {
    entries: HashMap<String, (String, Arc<String>)>,
    order: VecDeque<String>,
    size: usize,
}

const CACHE_LIMIT: usize = 32 * 1024 * 1024;
const RESPONSE_LIMIT: u64 = 8 * 1024 * 1024;
const FETCH_THREADS: usize = 4;

static FETCHES: OnceLock<Mutex<std::sync::mpsc::Sender<FetchJob>>> = OnceLock::new();
static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();

/// Handles a frame's request (`dark_reader::FETCH_MESSAGE`'s text after
/// the prefix): fetched on a worker thread, answered in that frame (the
/// message's sender, `source_frame`, when the engine reports it).
pub fn request_fetch(page: PageHandle, request: &str, source_frame: Option<&str>) {
    let mut parts = request.splitn(3, ' ');
    let (Some(frame), Some(id), Some(url)) = (parts.next(), parts.next(), parts.next()) else { return };
    let frame = source_frame.unwrap_or(frame);
    let job = FetchJob { page, frame: frame.to_owned(), request: id.to_owned(), url: url.to_owned() };
    let sender = FETCHES.get_or_init(|| {
        let (sender, receiver) = std::sync::mpsc::channel::<FetchJob>();
        let receiver = Arc::new(Mutex::new(receiver));
        for n in 0..FETCH_THREADS {
            let receiver = receiver.clone();
            let _ = std::thread::Builder::new().name(format!("dark-fetch-{n}")).spawn(move || {
                loop {
                    let job = receiver.lock().unwrap().recv();
                    let Ok(job) = job else { break };
                    answer(job);
                }
            });
        }
        Mutex::new(sender)
    });
    let _ = sender.lock().unwrap().send(job);
}

fn answer(job: FetchJob) {
    let started = std::time::Instant::now();
    let result = cached_fetch(&job.url);
    match &result {
        Ok((mime, data)) => {
            log::debug!("dark mode: fetched {} ({mime}, {} KB) in {:?}", job.url, data.len() * 3 / 4 / 1024, started.elapsed())
        }
        Err(error) => log::info!("dark mode: cannot fetch {}: {error:#}", job.url),
    }
    let script = dark_reader::fetched_script(&job.request, result.as_ref().ok().map(|(mime, data)| (mime.as_str(), data.as_str())));
    // Pages take scripts from any thread.
    job.page.run_script_in_frame(&job.frame, &script);
}

fn cached_fetch(url: &str) -> anyhow::Result<(String, Arc<String>)> {
    let cache = CACHE.get_or_init(Default::default);
    if let Some(entry) = cache.lock().unwrap().entries.get(url) {
        return Ok(entry.clone());
    }
    let (mime, body) = fetch(url)?;
    use base64::Engine as _;
    let data = Arc::new(base64::engine::general_purpose::STANDARD.encode(body));
    let mut cache = cache.lock().unwrap();
    cache.size += data.len();
    cache.order.push_back(url.to_owned());
    cache.entries.insert(url.to_owned(), (mime.clone(), data.clone()));
    while cache.size > CACHE_LIMIT
        && let Some(oldest) = cache.order.pop_front()
    {
        if let Some((_, old)) = cache.entries.remove(&oldest) {
            cache.size -= old.len();
        }
    }
    Ok((mime, data))
}

/// Whether the browser process may fetch `url` for a page: Dark Reader's
/// own limits for cross-origin requests (`shouldIgnoreCors`), and nothing
/// that resolves to a loopback, private or link-local address.
fn allowed(url: &str) -> anyhow::Result<()> {
    let rest = url.strip_prefix("https://").ok_or_else(|| anyhow::anyhow!("not https"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    anyhow::ensure!(!authority.contains('@') && !authority.contains(':'), "credentials or a port");
    let host = authority.to_ascii_lowercase();
    anyhow::ensure!(!host.is_empty() && host.contains('.'), "not a public host name");
    anyhow::ensure!(host.parse::<std::net::IpAddr>().is_err() && !host.starts_with('['), "an IP address");
    const LOCAL: &[&str] = &["localhost", "127-0-0-1.org.uk", "127.0.0.1.nip.io", "127.0.0.1.sslip.io", "localtest.me"];
    const LOCAL_SUFFIXES: &[&str] = &[".localhost", ".local", ".test", ".internal", ".lan", ".home", ".corp", ".intranet"];
    anyhow::ensure!(!LOCAL.contains(&host.as_str()) && !LOCAL_SUFFIXES.iter().any(|suffix| host.ends_with(suffix)), "a local name");
    use std::net::ToSocketAddrs as _;
    let addresses: Vec<_> = (host.as_str(), 443).to_socket_addrs()?.collect();
    anyhow::ensure!(!addresses.is_empty(), "no address");
    for address in addresses {
        let ip = address.ip();
        let private = match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
                    || v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1])
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
                    || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback() || v4.is_private())
            }
        };
        anyhow::ensure!(!private, "resolves to a private address");
    }
    Ok(())
}

/// Fetches a style sheet or image, following up to three redirects, each
/// checked with [`allowed`].
fn fetch(url: &str) -> anyhow::Result<(String, Vec<u8>)> {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    let agent = AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(15)))
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .build()
            .into()
    });
    let mut url = url.to_owned();
    for _ in 0..4 {
        allowed(&url)?;
        let mut response = agent.get(&url).call()?;
        let status = response.status().as_u16();
        if (300..400).contains(&status) {
            let location = response
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| anyhow::anyhow!("redirect without a location"))?;
            url = if let Some(rest) = location.strip_prefix("//") {
                format!("https://{rest}")
            } else if location.starts_with('/') {
                let origin_end = url[8..].find('/').map_or(url.len(), |i| i + 8);
                format!("{}{location}", &url[..origin_end])
            } else {
                location.to_owned()
            };
            continue;
        }
        anyhow::ensure!((200..300).contains(&status), "HTTP {status}");
        let mime = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .map(|v| v.split(';').next().unwrap_or_default().trim().to_ascii_lowercase())
            .unwrap_or_default();
        anyhow::ensure!(mime == "text/css" || mime.starts_with("image/"), "not a style sheet or image ({mime})");
        let body = response.body_mut().with_config().limit(RESPONSE_LIMIT).read_to_vec()?;
        return Ok((mime, body));
    }
    anyhow::bail!("too many redirects")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_colours_follow_the_theme_and_read_well() {
        use note_model::palette::{Color, ThemeId, contrast};
        let parse = |hex: &str| Color::rgb(u32::from_str_radix(&hex[1..], 16).unwrap());
        for theme in ThemeId::ALL {
            let colors = theme_colors(&crate::appearance::Colors::new(theme));
            let ratio = contrast(parse(&colors.text), parse(&colors.background));
            // As bright as Dark Reader's own text (14.02:1), less 8-bit rounding.
            assert!(ratio >= 13.9, "{theme:?}: {} on {} is {ratio:.2}:1", colors.text, colors.background);
        }
        let second_brain = theme_colors(&crate::appearance::Colors::new(ThemeId::SecondBrain));
        assert_eq!(second_brain.background.as_str(), "#0a0b11");
        // Already brighter than Dark Reader's: kept as the theme has it.
        assert_eq!(second_brain.text.as_str(), "#dadada");
    }

    #[test]
    fn fetches_stay_on_the_public_web() {
        for url in [
            "http://example.com/a.css",
            "https://localhost/a.css",
            "https://127.0.0.1/a.css",
            "https://example.com:8443/a.css",
            "https://user@example.com/a.css",
            "https://printer.local/a.css",
            "https://[::1]/a.css",
        ] {
            assert!(allowed(url).is_err(), "{url}");
        }
    }
}
