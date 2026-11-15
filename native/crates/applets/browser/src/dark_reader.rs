//! Dark mode for web pages with Dark Reader's own engine: the API build of
//! the `darkreader` npm package (MIT), vendored in `assets/darkreader` with
//! the extension's site fixes, detector hints and dark-site list.
//!
//! Each frame runs [`boot_script`] and then its configuration
//! ([`injection`]) as its JavaScript context is created, before the page's
//! own scripts, as uBlock Origin's scriptlets do: `dark_mode` builds them
//! from the current settings and the theme's colours ([`RendererState`])
//! and the engine sends them with the frame's commit
//! (`engine_notolibra`'s document-start scripts), so a new page always
//! starts with the current choices. Open pages are updated live through
//! [`update_script`].
//!
//! Like the extension (`src/background/extension.ts`, `isURLEnabled`), a
//! site the user switched on is themed; otherwise a built-in dark site or a
//! page whose dark theme is detected (`src/inject/detector.ts`, ported in
//! `CONTROLLER`) is left alone, and a site switched off is too.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// The vendored Dark Reader release (assets/darkreader/README.md).
pub const VERSION: &str = "4.9.133";

/// Prefix of the console messages a main frame sends with its state:
/// `on`, `off`, `detected` (its own dark theme was found) or `forced`.
pub const STATUS_MESSAGE: &str = "\u{1}notolibra-dark ";

/// Prefix of the console messages asking the browser process for a
/// cross-origin style sheet or image: `<frame id> <request id> <url>`.
pub const FETCH_MESSAGE: &str = "\u{1}notolibra-dark-fetch ";

const BUNDLE: &str = include_str!("../assets/darkreader/darkreader.js");
const FIXES_CONFIG: &str = include_str!("../assets/darkreader/dynamic-theme-fixes.config");
const HINTS_CONFIG: &str = include_str!("../assets/darkreader/detector-hints.config");
const DARK_SITES: &str = include_str!("../assets/darkreader/dark-sites.config");

/// Dark or light: Dark Reader's `mode` 1 or 0 ("dimmed").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Dark,
    Light,
}

/// Dark Reader's filters, with the extension's ranges and defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Brightness,
    Contrast,
    Sepia,
    Grayscale,
}

impl Filter {
    pub const ALL: [Filter; 4] = [Filter::Brightness, Filter::Contrast, Filter::Sepia, Filter::Grayscale];

    pub fn label(self) -> &'static str {
        match self {
            Filter::Brightness => "Brightness",
            Filter::Contrast => "Contrast",
            Filter::Sepia => "Sepia",
            Filter::Grayscale => "Grayscale",
        }
    }

    /// `(min, max, default)`, in percent.
    pub fn range(self) -> (u32, u32, u32) {
        match self {
            Filter::Brightness | Filter::Contrast => (50, 150, 100),
            Filter::Sepia | Filter::Grayscale => (0, 100, 0),
        }
    }
}

/// What the user chose, saved app-wide (`dark_mode`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub version: u32,
    /// "Dark mode for web pages".
    pub enabled: bool,
    pub mode: Mode,
    pub brightness: u32,
    pub contrast: u32,
    pub sepia: u32,
    pub grayscale: u32,
    /// Per-site choices by host: `true` themes the site even when it has a
    /// dark theme of its own (the extension's "enabled for" list), `false`
    /// leaves it alone ("disabled for").
    pub sites: BTreeMap<String, bool>,
    /// "Theme-coloured video letterboxing": known video players' letterbox
    /// bars in the theme's note surface (`site_styles`), independent of
    /// dark mode.
    pub video_letterbox: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            version: 1,
            enabled: true,
            mode: Mode::Dark,
            brightness: 100,
            contrast: 100,
            sepia: 0,
            grayscale: 0,
            sites: BTreeMap::new(),
            video_letterbox: true,
        }
    }
}

impl Settings {
    pub fn filter(&self, filter: Filter) -> u32 {
        match filter {
            Filter::Brightness => self.brightness,
            Filter::Contrast => self.contrast,
            Filter::Sepia => self.sepia,
            Filter::Grayscale => self.grayscale,
        }
    }

    pub fn set_filter(&mut self, filter: Filter, value: u32) {
        let (min, max, _) = filter.range();
        let value = value.clamp(min, max);
        match filter {
            Filter::Brightness => self.brightness = value,
            Filter::Contrast => self.contrast = value,
            Filter::Sepia => self.sepia = value,
            Filter::Grayscale => self.grayscale = value,
        }
    }

    /// Values out of range (a file edited by hand) brought back in.
    pub fn clamped(mut self) -> Settings {
        for filter in Filter::ALL {
            self.set_filter(filter, self.filter(filter));
        }
        self
    }

    /// The Reset button: the mode and filters back to their defaults; the
    /// switches and per-site choices stay.
    pub fn reset_theme(&mut self) {
        let defaults = Settings::default();
        self.mode = defaults.mode;
        for filter in Filter::ALL {
            self.set_filter(filter, defaults.filter(filter));
        }
    }

    /// The user's choice for `page_url`'s site, if any.
    pub fn site_choice(&self, page_url: &str) -> Option<bool> {
        self.sites.get(&crate::ad_block::site_of(page_url)?).copied()
    }

    /// Whether pages whose top-level URL is `page_url` are themed, before
    /// the page's own dark theme is looked for.
    pub fn applies(&self, page_url: &str) -> bool {
        self.enabled && self.site_choice(page_url).unwrap_or_else(|| !dark_listed(page_url))
    }
}

/// The dark scheme's colours, from the app's theme (`dark_mode`), as `#rrggbb`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Colors {
    pub background: String,
    pub text: String,
}

/// What a frame's scripts are built from: the settings and the theme's
/// colours.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RendererState {
    pub settings: Settings,
    pub colors: Option<Colors>,
}

/// A frame to configure.
pub struct Frame<'a> {
    pub url: &'a str,
    /// The page's top-level URL.
    pub top: &'a str,
    pub main: bool,
    /// The engine's frame id, so the browser process can answer its fetches.
    pub id: &'a str,
}

/// Whether Dark Reader runs in a frame showing `url`: web and file pages,
/// and blank or `srcdoc` frames inside one (the extension's
/// `match_about_blank`).
pub fn eligible(url: &str, main: bool) -> bool {
    let lower = url.get(..12).unwrap_or(url).to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("file://") {
        return true;
    }
    !main && (url == "about:blank" || url == "about:srcdoc")
}

/// Dark Reader and its controller. The same text in every frame, so V8 can
/// reuse its compilation; it installs once per document.
pub fn boot_script() -> &'static str {
    static BOOT: OnceLock<String> = OnceLock::new();
    BOOT.get_or_init(|| {
        let (bundle, patched) = patched_bundle();
        debug_assert!(patched, "Dark Reader's bundle changed: update patched_bundle");
        format!("(function () {{\n'use strict';\nconst KEY = Symbol.for('notolibra.darkReader');\nif (window[KEY]) return;\nconst DarkReader = {{}};\nconst define = (deps, factory) => factory(DarkReader);\ndefine.amd = true;\n(function (define, exports, module, chrome) {{\n{bundle}\n}})(define, undefined, undefined, {{}});\n{CONTROLLER}\n}})();\n")
    })
}

/// The bundle with its one write to the page's globals removed: it creates
/// `window.chrome` for its message shim, which the wrapper passes as a
/// local instead. Its UMD header takes the wrapper's `define`, so nothing
/// else lands on `window`. Returns whether the edit applied.
fn patched_bundle() -> (String, bool) {
    // The package's files have Windows line ends.
    let shim = ["    if (!window.chrome) {", "        window.chrome = {};", "    }", ""];
    let (crlf, lf) = (shim.join("\r\n"), shim.join("\n"));
    for shim in [crlf, lf] {
        if BUNDLE.matches(shim.as_str()).count() == 1 {
            return (BUNDLE.replacen(shim.as_str(), "", 1), true);
        }
    }
    (BUNDLE.to_owned(), false)
}

/// The configuration call for a frame whose context was just created, or
/// `None` when nothing applies (the frame isn't eligible, or the page isn't
/// themed). Runs after [`boot_script`].
pub fn injection(state: &RendererState, frame: &Frame) -> Option<String> {
    if !eligible(frame.url, frame.main) || !state.settings.applies(frame.top) {
        return None;
    }
    Some(apply_call(&config(state, frame, true)))
}

/// What to run in an open frame after the settings or colours changed
/// (`old` is `None` when only the colours did). A page that wasn't themed
/// and now is gets Dark Reader itself; one that was gets its new settings.
pub fn update_script(old: Option<&Settings>, state: &RendererState, frame: &Frame) -> Option<String> {
    if !eligible(frame.url, frame.main) {
        return None;
    }
    let now = state.settings.applies(frame.top);
    let was = old.map_or(now, |old| old.applies(frame.top));
    match (was, now) {
        (false, false) => None,
        (false, true) => Some(format!("{}\n{}", boot_script(), apply_call(&config(state, frame, true)))),
        _ => Some(apply_if_installed(&config(state, frame, false))),
    }
}

/// Tells a frame's Dark Reader that the page's top frame has a dark theme
/// of its own, as the extension leaves frames in such pages alone.
pub const TOP_DETECTED_SCRIPT: &str = "(c => c && c.topDetected())(window[Symbol.for('notolibra.darkReader')])";

/// Delivers a fetched resource (`None`: it couldn't be fetched).
pub fn fetched_script(request: &str, response: Option<(&str, &str)>) -> String {
    let (mime, data) = response.map_or((Value::Null, Value::Null), |(mime, data)| (json!(mime), json!(data)));
    format!("(c => c && c.fetched({}, {mime}, {data}))(window[Symbol.for('notolibra.darkReader')])", json!(request))
}

fn apply_call(config: &Value) -> String {
    format!("window[Symbol.for('notolibra.darkReader')].apply({config});")
}

fn apply_if_installed(config: &Value) -> String {
    format!("(c => c && c.apply({config}))(window[Symbol.for('notolibra.darkReader')]);")
}

/// A frame's configuration for the controller (`CONTROLLER`'s `apply`).
fn config(state: &RendererState, frame: &Frame, with_fixes: bool) -> Value {
    let settings = &state.settings;
    let choice = settings.site_choice(frame.top);
    let mut theme = json!({
        "mode": if settings.mode == Mode::Dark { 1 } else { 0 },
        "brightness": settings.brightness,
        "contrast": settings.contrast,
        "sepia": settings.sepia,
        "grayscale": settings.grayscale,
    });
    if let Some(colors) = &state.colors {
        theme["darkSchemeBackgroundColor"] = json!(colors.background);
        theme["darkSchemeTextColor"] = json!(colors.text);
    }
    let mut config = json!({
        "on": settings.applies(frame.top),
        "force": choice == Some(true),
        // Only the top frame looks for the page's own dark theme, and not
        // when the user chose for the site.
        "detect": frame.main && choice.is_none(),
        "main": frame.main,
        "frame": frame.id,
        "theme": theme,
    });
    if with_fixes {
        // Blank frames take their page's fixes.
        let fixes_url = if frame.url.starts_with("about:") { frame.top } else { frame.url };
        config["fixes"] = fixes_for(fixes_url);
        config["hint"] = if frame.main { detector_hint(frame.url) } else { Value::Null };
    }
    config
}

// ---- Site lists: Dark Reader's URL patterns (`src/utils/url.ts`) ----------

/// A URL as Dark Reader's `prepareURL` splits it.
struct PreparedUrl {
    protocol: String,
    host_parts: Vec<String>,
    port: String,
    path_parts: Vec<String>,
}

/// A pattern as `preparePattern` splits it.
#[derive(Debug, PartialEq)]
struct Pattern {
    host_parts: Vec<String>,
    path_parts: Vec<String>,
    /// `*` for any.
    port: String,
    protocol: String,
    exact_start: bool,
    exact_end: bool,
}

fn split_port(host: &str) -> (&str, Option<&str>) {
    // `[::1]:80`: the port follows the bracket.
    let search_from = if host.starts_with('[') { host.find(']').unwrap_or(0) } else { 0 };
    match host[search_from..].rfind(':') {
        Some(index) => (&host[..search_from + index], Some(&host[search_from + index + 1..])),
        None => (host, None),
    }
}

fn path_parts(path: &str) -> Vec<String> {
    let mut parts: Vec<String> = path.split('/').map(str::to_owned).collect();
    if parts.last().is_some_and(String::is_empty) {
        parts.pop();
    }
    parts
}

fn prepare_url(url: &str) -> Option<PreparedUrl> {
    let (scheme, rest) = url.split_once("://")?;
    let protocol = format!("{}:", scheme.to_ascii_lowercase());
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let (host, port) = split_port(authority);
    let default_port = match protocol.as_str() {
        "https:" => "443",
        "http:" => "80",
        _ => "",
    };
    let port = port.filter(|port| *port != default_port).unwrap_or("").to_owned();
    let path = rest[end..].split(['?', '#']).next().unwrap_or("");
    // `pathname.split('/').slice(1)`: the pathname always starts with `/`.
    let path = path.strip_prefix('/').unwrap_or(path);
    Some(PreparedUrl {
        protocol,
        host_parts: host.to_ascii_lowercase().split('.').rev().map(str::to_owned).collect(),
        port,
        path_parts: if path.is_empty() { Vec::new() } else { path_parts(path) },
    })
}

fn prepare_pattern(pattern: &str) -> Option<Pattern> {
    if pattern.is_empty() {
        return None;
    }
    let exact_start = pattern.starts_with('^');
    let exact_end = pattern.ends_with('$');
    let mut pattern = pattern.strip_prefix('^').unwrap_or(pattern);
    pattern = pattern.strip_suffix('$').unwrap_or(pattern);
    let mut protocol = String::new();
    if let Some(index) = pattern.find("://").filter(|index| *index > 0) {
        protocol = pattern[..=index].to_owned();
        pattern = &pattern[index + 3..];
    }
    let (host, path) = pattern.split_once('/').unwrap_or((pattern, ""));
    let (host_name, port) = split_port(host);
    Some(Pattern {
        host_parts: host_name.split('.').rev().map(str::to_owned).collect(),
        path_parts: path_parts(path),
        port: port.unwrap_or("*").to_owned(),
        protocol,
        exact_start,
        exact_end,
    })
}

/// `matchPreparedURLPattern`.
fn matches(u: &PreparedUrl, p: &Pattern) -> bool {
    if p.host_parts.len() > u.host_parts.len()
        || (p.exact_start && p.host_parts.len() != u.host_parts.len())
        || (p.exact_end && p.path_parts.len() != u.path_parts.len())
        || (p.port != "*" && p.port != u.port)
        || (!p.protocol.is_empty() && p.protocol != u.protocol)
    {
        return false;
    }
    if p.host_parts.iter().zip(&u.host_parts).any(|(p, u)| p != "*" && p != u) {
        return false;
    }
    // `example.com` matches `www.example.com` but no other subdomain.
    if p.host_parts.len() >= 2
        && p.host_parts.last().is_some_and(|last| last != "*")
        && (p.host_parts.len() < u.host_parts.len().saturating_sub(1)
            || (p.host_parts.len() + 1 == u.host_parts.len() && u.host_parts.last().is_some_and(|last| last != "www")))
    {
        return false;
    }
    if p.path_parts.len() > u.path_parts.len() {
        return false;
    }
    p.path_parts.iter().zip(&u.path_parts).all(|(p, u)| p == "*" || p == u)
}

/// A block of a sites config (`parseSitesFixesConfig`): its URL patterns
/// and its text, parsed when a page needs it.
struct Block {
    urls: Vec<&'static str>,
    patterns: Vec<Pattern>,
    text: &'static str,
}

/// `^[A-Z]+(\s[A-Z]+){0,2}$`.
fn is_command(line: &str) -> bool {
    let words: Vec<&str> = line.split([' ', '\t']).collect();
    (1..=3).contains(&words.len()) && words.iter().all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_uppercase()))
}

fn blocks(config: &'static str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut start = 0;
    let mut push = |text: &'static str| {
        let lines: Vec<&str> = text.lines().collect();
        let Some(first_command) = lines.iter().position(|line| is_command(line)) else { return };
        let urls: Vec<&'static str> = lines[..first_command].iter().map(|line| line.trim()).filter(|line| !line.is_empty()).collect();
        // Regular-expression patterns (`/…/`) aren't supported; the lists use none.
        let patterns =
            urls.iter().filter(|url| !(url.starts_with('/') && url.ends_with('/'))).filter_map(|url| prepare_pattern(url)).collect();
        blocks.push(Block { urls, patterns, text });
    };
    let mut offset = 0;
    for line in config.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.len() >= 2 && trimmed.bytes().all(|b| b == b'=') {
            push(&config[start..offset]);
            start = offset + line.len();
        }
        offset += line.len();
    }
    push(&config[start..]);
    blocks
}

/// A block's commands and their text.
fn commands(block: &Block) -> Vec<(&'static str, String)> {
    let lines: Vec<&'static str> = block.text.lines().collect();
    let starts: Vec<usize> = (0..lines.len()).filter(|&i| is_command(lines[i])).collect();
    starts
        .iter()
        .enumerate()
        .map(|(n, &i)| {
            let end = starts.get(n + 1).copied().unwrap_or(lines.len());
            (lines[i].trim(), lines[i + 1..end].join("\n"))
        })
        .collect()
}

fn array(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_owned).collect()
}

/// The blocks matching `url`, in the file's order.
fn matching<'a>(blocks: &'a [Block], url: &str) -> Vec<&'a Block> {
    let Some(url) = prepare_url(url) else { return Vec::new() };
    blocks.iter().filter(|block| block.patterns.iter().any(|pattern| matches(&url, pattern))).collect()
}

fn fix_blocks() -> &'static [Block] {
    static BLOCKS: OnceLock<Vec<Block>> = OnceLock::new();
    BLOCKS.get_or_init(|| blocks(FIXES_CONFIG))
}

/// The fix for `url`, as the extension builds it (`getDynamicThemeFixesFor`,
/// then `selectRelevantFix`): the generic `*` fix combined with the matching
/// site fix whose first pattern is longest.
pub fn fixes_for(url: &str) -> Value {
    let blocks = fix_blocks();
    let Some(common) = blocks.iter().find(|block| block.urls.first() == Some(&"*")) else { return Value::Null };
    let site =
        matching(blocks, url).into_iter().filter(|block| block.urls.first() != Some(&"*")).fold(None::<&Block>, |best, block| match best {
            Some(best) if best.urls[0].len() >= block.urls[0].len() => Some(best),
            _ => Some(block),
        });
    let mut fix = json!({ "invert": [], "css": "", "ignoreInlineStyle": [], "ignoreImageAnalysis": [], "ignoreCSSUrl": [] });
    let mut css = Vec::new();
    for block in std::iter::once(common).chain(site) {
        for (command, value) in commands(block) {
            let key = match command {
                "INVERT" => "invert",
                "IGNORE INLINE STYLE" => "ignoreInlineStyle",
                "IGNORE IMAGE ANALYSIS" => "ignoreImageAnalysis",
                "IGNORE CSS URL" => "ignoreCSSUrl",
                "CSS" => {
                    let value = value.trim();
                    if !value.is_empty() {
                        css.push(value.to_owned());
                    }
                    continue;
                }
                _ => continue,
            };
            if let Some(list) = fix[key].as_array_mut() {
                list.extend(array(&value).into_iter().map(Value::String));
            }
        }
    }
    fix["css"] = json!(css.join("\n"));
    fix
}

/// The first detector hint for `url` (`getDetectorHintsFor`), as
/// `{ target, match, noDarkTheme, systemTheme }`.
pub fn detector_hint(url: &str) -> Value {
    static BLOCKS: OnceLock<Vec<Block>> = OnceLock::new();
    let blocks = BLOCKS.get_or_init(|| blocks(HINTS_CONFIG));
    let Some(block) = matching(blocks, url).into_iter().next() else { return Value::Null };
    let mut hint = json!({ "target": "", "match": [], "noDarkTheme": false, "systemTheme": false });
    for (command, value) in commands(block) {
        match command {
            "TARGET" => hint["target"] = json!(value.trim()),
            "MATCH" => hint["match"] = json!(array(&value)),
            "NO DARK THEME" => hint["noDarkTheme"] = json!(true),
            "SYSTEM THEME" => hint["systemTheme"] = json!(true),
            _ => {}
        }
    }
    hint
}

/// Whether `url` is one of the extension's built-in dark sites, left alone
/// unless the user switches them on.
pub fn dark_listed(url: &str) -> bool {
    static PATTERNS: OnceLock<Vec<Pattern>> = OnceLock::new();
    let patterns =
        PATTERNS.get_or_init(|| DARK_SITES.lines().map(str::trim).filter(|line| !line.is_empty()).filter_map(prepare_pattern).collect());
    let Some(url) = prepare_url(url) else { return false };
    patterns.iter().any(|pattern| matches(&url, pattern))
}

/// The controller each frame gets beside Dark Reader (inside
/// `boot_script`'s wrapper, where `DarkReader` and `KEY` are in scope): it
/// applies configurations, answers Dark Reader's cross-origin fetches
/// through the browser process (`FETCH_MESSAGE`; the extension fetches
/// from its background page), and looks for the page's own dark theme
/// with the extension's detector (`src/inject/detector.ts`).
const CONTROLLER: &str = r#"
const log = console.log.bind(console);
// Dark Reader's proxy hides its own sheets from `document.styleSheets` in
// the page's world, where this runs (the extension's detector runs in an
// isolated world): the detector reads the real list.
const styleSheetsGetter = Object.getOwnPropertyDescriptor(Document.prototype, 'styleSheets').get;
const allStyleSheets = () => Array.from(styleSheetsGetter.call(document));
let config = null, fixes = null, hint = null, frameId = '';
let detected = false, detecting = false, topDark = false, waiting = false;
let stopDetector = () => {};

const report = (state) => { if (config && config.main) log('\u0001notolibra-dark ' + state); };
const enable = () => {
  const go = () => {
    waiting = false;
    if (config && config.on && (config.force || !(detected || topDark))) DarkReader.enable(config.theme, fixes);
  };
  if (document.documentElement) return go();
  if (waiting) return;
  waiting = true;
  // At context creation the document is still empty.
  new MutationObserver((_, observer) => {
    if (document.documentElement) { observer.disconnect(); go(); }
  }).observe(document, { childList: true });
};
const disable = () => { if (DarkReader.isEnabled()) DarkReader.disable(); };

const pending = new Map();
let nextRequest = 0;
DarkReader.setFetchMethod((url) => new Promise((resolve, reject) => {
  const id = (++nextRequest) + '-' + Math.random().toString(36).slice(2);
  pending.set(id, { resolve, reject });
  log('\u0001notolibra-dark-fetch ' + frameId + ' ' + id + ' ' + url);
  setTimeout(() => {
    const request = pending.get(id);
    if (request) { pending.delete(id); request.reject(new Error('Timed out loading ' + url)); }
  }, 20000);
}));

// The extension's detector, unchanged in behaviour.
const parseColor = (text) => {
  const m = /^rgba?\(([^)]+)\)$/.exec((text || '').trim());
  if (!m) return null;
  const parts = m[1].split(/[\s,\/]+/).filter(Boolean).map(Number);
  if (parts.length < 3 || parts.some(Number.isNaN)) return null;
  return { r: parts[0], g: parts[1], b: parts[2], a: parts.length > 3 ? parts[3] : 1 };
};
const lightness = (c) => (0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b) / 255;
const ownBackground = () => {
  const hex = /^#([0-9a-f]{6})$/i.exec((config && config.theme.darkSchemeBackgroundColor) || '#181a1b');
  const v = parseInt(hex ? hex[1] : '181a1b', 16);
  return [v >> 16, (v >> 8) & 255, v & 255];
};
const hasBuiltInDarkTheme = () => {
  const rootStyle = getComputedStyle(document.documentElement);
  if (rootStyle.filter.includes('invert(1)') || rootStyle.colorScheme === 'dark') return true;
  const CELL_SIZE = 256, MAX_ROW_COUNT = 4;
  const winWidth = innerWidth, winHeight = innerHeight;
  const stepX = Math.floor(winWidth / Math.min(MAX_ROW_COUNT, Math.ceil(winWidth / CELL_SIZE)));
  const stepY = Math.floor(winHeight / Math.min(MAX_ROW_COUNT, Math.ceil(winHeight / CELL_SIZE)));
  const own = ownBackground();
  const seen = new Set();
  for (let y = Math.floor(stepY / 2); y < winHeight; y += stepY) {
    for (let x = Math.floor(stepX / 2); x < winWidth; x += stepX) {
      const element = document.elementFromPoint(x, y);
      if (!element || seen.has(element) || element.tagName.toLowerCase() === 'img') continue;
      seen.add(element);
      const style = element === document.documentElement ? rootStyle : getComputedStyle(element);
      const bg = parseColor(style.backgroundColor);
      if (!bg) return false;
      // Dark Reader's own background still showing: not the page's.
      if ((bg.r === 24 && bg.g === 26 && bg.b === 27) || (bg.r === own[0] && bg.g === own[1] && bg.b === own[2])) return false;
      if (bg.a === 1) {
        if (lightness(bg) > 0.6) return false;
      } else {
        const text = parseColor(style.color);
        if (!text || lightness(text) < 0.4) return false;
      }
    }
  }
  const rootColor = parseColor(rootStyle.backgroundColor);
  if (!rootColor) return false;
  const bodyColor = document.body ? parseColor(getComputedStyle(document.body).backgroundColor) : { r: 0, g: 0, b: 0, a: 0 };
  if (!bodyColor) return false;
  if (rootColor.a === 0 && bodyColor.a === 0) {
    const rootText = parseColor(rootStyle.color);
    if (rootText) return lightness(rootText) > 0.5;
  }
  const rootLightness = (1 - rootColor.a) + rootColor.a * lightness(rootColor);
  return (1 - bodyColor.a) * rootLightness + bodyColor.a * lightness(bodyColor) < 0.5;
};
const runCheck = (callback) => {
  const meta = document.querySelector('meta[name="color-scheme"]');
  if (meta) {
    const content = meta.content.toLowerCase();
    if (content === 'dark' || content === 'only dark') return callback(true);
    if (content === 'light' || content === 'only light') return callback(false);
  }
  if (document.documentElement.classList.contains('dark') || (document.body && document.body.classList.contains('dark')) ||
      (document.documentElement.dataset.theme || '').toLowerCase() === 'dark') return callback(true);
  const sheets = allStyleSheets().filter((s) => s.ownerNode && s.ownerNode.classList && s.ownerNode.classList.contains('darkreader'))
    .concat(Array.isArray(document.adoptedStyleSheets) ? document.adoptedStyleSheets.filter((s) => {
      try { return s.cssRules[0] && (s.cssRules[0].selectorText || '').startsWith('#__darkreader'); } catch (e) { return false; }
    }) : []);
  sheets.forEach((s) => { s.disabled = true; });
  const dark = hasBuiltInDarkTheme();
  sheets.forEach((s) => { s.disabled = false; });
  callback(dark);
};
const hasSomeStyle = () => {
  if (document.querySelector('meta[name="color-scheme"]')) return true;
  if (document.documentElement.style.backgroundColor || (document.body && document.body.style.backgroundColor)) return true;
  for (const s of allStyleSheets()) {
    if (s && s.ownerNode && !(s.ownerNode.classList && s.ownerNode.classList.contains('darkreader'))) return true;
  }
  return false;
};
const canCheckForStyle = () => {
  const body = document.body;
  if (!(body && body.scrollHeight >= 32 && body.clientHeight >= 32 && body.childElementCount > 0 && hasSomeStyle())) return false;
  for (const child of body.children) {
    if (child.tagName !== 'SCRIPT' && child.tagName !== 'STYLE' && child.tagName !== 'LINK') return true;
  }
  return false;
};
const detectUsingHint = (h, success) => {
  const selector = (h.match || []).join(', ');
  let matchObserver = null, targetObserver = null;
  const check = (target) => {
    if (selector && target.matches && target.matches(selector)) { stopDetector(); success(); return true; }
    return false;
  };
  const watch = (target) => {
    if (check(target)) return;
    matchObserver = new MutationObserver(() => check(target));
    matchObserver.observe(target, { attributes: true });
  };
  stopDetector = () => { matchObserver && matchObserver.disconnect(); targetObserver && targetObserver.disconnect(); };
  const target = document.querySelector(h.target);
  if (target) return watch(target);
  targetObserver = new MutationObserver((mutations) => {
    for (const mutation of mutations) {
      if (!(mutation.target instanceof Element)) continue;
      const found = mutation.target.querySelector(h.target);
      if (found) { targetObserver.disconnect(); watch(found); break; }
    }
  });
  targetObserver.observe(document.documentElement, { childList: true, subtree: true });
};
const runDetector = (callback) => {
  if (hint) {
    if (hint.noDarkTheme) return callback(false);
    if (hint.systemTheme && matchMedia('(prefers-color-scheme: dark)').matches) return callback(true);
    return detectUsingHint(hint, () => callback(true));
  }
  if (canCheckForStyle()) return runCheck(callback);
  const observer = new MutationObserver(() => {
    if (canCheckForStyle()) { stop(); runCheck(callback); }
  });
  observer.observe(document.documentElement, { childList: true });
  const onState = () => { if (document.readyState === 'complete') { stop(); runCheck(callback); } };
  const stop = () => { observer.disconnect(); document.removeEventListener('readystatechange', onState); };
  stopDetector = stop;
  if (document.readyState !== 'complete') document.addEventListener('readystatechange', onState);
};
const startDetector = () => {
  if (detecting) return;
  detecting = true;
  const run = () => runDetector((dark) => {
    if (!dark) return;
    detected = true;
    if (config && !config.force) { disable(); report('detected'); }
  });
  if (document.documentElement) return run();
  new MutationObserver((_, observer) => {
    if (document.documentElement) { observer.disconnect(); run(); }
  }).observe(document, { childList: true });
};

const controller = {
  apply(cfg) {
    if ('fixes' in cfg) fixes = cfg.fixes;
    if ('hint' in cfg) hint = cfg.hint;
    if (cfg.frame) frameId = cfg.frame;
    config = cfg;
    if (!cfg.on) { disable(); report('off'); return; }
    if (!cfg.force && (detected || topDark)) { disable(); report('detected'); return; }
    enable();
    if (cfg.detect && !cfg.force) startDetector();
    report(cfg.force ? 'forced' : 'on');
  },
  topDetected() {
    topDark = true;
    if (!(config && config.force)) disable();
  },
  fetched(id, mime, data) {
    const request = pending.get(id);
    if (!request) return;
    pending.delete(id);
    if (data === null) return request.reject(new Error('Cannot load the resource'));
    const binary = atob(data);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
    request.resolve(new Response(new Blob([bytes], { type: mime }), { headers: { 'Content-Type': mime } }));
  },
  /** For verification runs: whether Dark Reader is on in this frame. */
  isEnabled: () => DarkReader.isEnabled(),
};
Object.defineProperty(window, KEY, { value: controller });
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn frame<'a>(url: &'a str, top: &'a str, main: bool) -> Frame<'a> {
        Frame { url, top, main, id: "1" }
    }

    #[test]
    fn the_bundle_is_wrapped_as_expected() {
        let (bundle, patched) = patched_bundle();
        assert!(patched, "the bundle's window.chrome shim moved");
        assert_eq!(BUNDLE.lines().nth(1), Some(format!(" * Dark Reader v{VERSION}").as_str()), "update VERSION");
        assert!(!bundle.contains("window.chrome"));
        // The UMD header takes `define` (the wrapper's), so nothing lands on `window`.
        assert!(bundle.contains("typeof define === \"function\" && define.amd"));
        assert!(boot_script().contains("Object.defineProperty(window, KEY"));
    }

    #[test]
    fn url_patterns_match_as_dark_reader_does() {
        let check = |url: &str, pattern: &str| matches(&prepare_url(url).unwrap(), &prepare_pattern(pattern).unwrap());
        assert!(check("https://www.example.com/a/b", "example.com"));
        assert!(check("https://example.com/", "example.com"));
        assert!(!check("https://docs.example.com/", "example.com"));
        assert!(check("https://docs.example.com/", "*.example.com"));
        assert!(check("https://example.com/a/b", "example.com/a"));
        assert!(!check("https://example.com/c", "example.com/a"));
        assert!(!check("https://example.com/a/b", "example.com/a$"));
        assert!(check("https://anything.org/", "*"));
        assert!(check("http://localhost:8080/", "localhost:8080"));
        assert!(!check("http://localhost:8081/", "localhost:8080"));
        assert!(check("https://www.twitch.tv/directory", "twitch.tv"));
    }

    #[test]
    fn fixes_combine_the_generic_and_the_most_specific_site_fix() {
        let generic = fixes_for("https://unknown-site.invalid/");
        assert!(!generic["invert"].as_array().unwrap().is_empty());
        assert!(generic["css"].as_str().unwrap().contains("::placeholder"));
        let twitch = fixes_for("https://www.twitch.tv/");
        assert!(twitch["css"].as_str().unwrap().len() > generic["css"].as_str().unwrap().len());
        assert_eq!(fix_blocks().first().unwrap().urls, vec!["*"]);
        assert!(fix_blocks().len() > 2000);
    }

    #[test]
    fn detector_hints_and_dark_sites() {
        let hint = detector_hint("https://www.twitch.tv/");
        assert_eq!(hint["target"], "body");
        assert_eq!(hint["match"][0], ".dark-theme");
        assert_eq!(detector_hint("https://arxiv.org/")["noDarkTheme"], true);
        assert!(detector_hint("https://unknown-site.invalid/").is_null());
        assert!(dark_listed("https://0bin.net/"));
        assert!(dark_listed("https://www.curseforge.com/minecraft"));
        assert!(!dark_listed("https://en.wikipedia.org/wiki/Zettelkasten"));
    }

    #[test]
    fn site_choices_and_detection() {
        let mut settings = Settings::default();
        let page = "https://www.example.com/page";
        assert!(settings.applies(page));
        assert!(!settings.applies("https://0bin.net/"), "built-in dark sites are left alone");
        settings.sites.insert("0bin.net".into(), true);
        assert!(settings.applies("https://0bin.net/"));
        settings.sites.insert("www.example.com".into(), false);
        assert!(!settings.applies(page));
        settings.enabled = false;
        assert!(!settings.applies("https://0bin.net/"));
        let state =
            RendererState { settings: Settings::default(), colors: Some(Colors { background: "#0a0b11".into(), text: "#dadada".into() }) };
        let script = injection(&state, &frame(page, page, true)).unwrap();
        assert!(script.contains("\"darkSchemeBackgroundColor\":\"#0a0b11\""));
        assert!(script.contains("\"detect\":true"));
        let inner = injection(&state, &frame("https://ads.invalid/x", page, false)).unwrap();
        assert!(inner.contains("\"detect\":false") && inner.contains("\"hint\":null"));
        assert!(injection(&state, &frame("data:text/html,x", "data:text/html,x", true)).is_none());
        assert!(injection(&state, &frame("about:blank", "about:blank", true)).is_none());
        assert!(injection(&state, &frame("about:blank", page, false)).is_some());
    }

    #[test]
    fn live_updates_install_dark_reader_only_where_needed() {
        let page = "https://www.example.com/";
        let on = RendererState::default();
        let mut off_settings = Settings::default();
        off_settings.sites.insert("www.example.com".into(), false);
        let off = RendererState { settings: off_settings.clone(), ..Default::default() };
        let f = frame(page, page, true);
        // Switched on: Dark Reader itself goes in.
        let script = update_script(Some(&off_settings), &on, &f).unwrap();
        assert!(script.contains("define.amd = true") && script.contains("\"fixes\""));
        // Switched off, or a filter changed: just the settings.
        let script = update_script(Some(&Settings::default()), &off, &f).unwrap();
        assert!(!script.contains("define.amd") && script.contains("\"on\":false"));
        let script = update_script(None, &on, &f).unwrap();
        assert!(!script.contains("define.amd") && !script.contains("\"fixes\""));
        // Off before and after: nothing to do.
        assert!(update_script(Some(&off_settings), &off, &f).is_none());
    }

    #[test]
    fn settings_files_round_trip_and_clamp() {
        let text = r#"{"version":1,"enabled":false,"mode":"light","brightness":400,"sites":{"a.com":false}}"#;
        let settings: Settings = serde_json::from_str::<Settings>(text).unwrap().clamped();
        assert!(!settings.enabled);
        assert_eq!(settings.mode, Mode::Light);
        assert_eq!(settings.brightness, 150);
        assert_eq!(settings.contrast, 100);
        assert_eq!(settings.sites.get("a.com"), Some(&false));
        let again: Settings = serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert_eq!(again, settings);
    }
}
