//! Built-in ad blocking with Brave's `adblock-rust` engine (decision in
//! `docs/cross-platform-core.md`, "Ad blocking: built in, on by default").
//!
//! Filter lists are downloaded at runtime, not bundled, and cached for as
//! long as each list's `Expires:` header says (at most `LIST_MAX_AGE`),
//! refreshed while the app runs. The engine is built on a background thread; until it is
//! ready, pages load unfiltered. Requests are checked on the browser
//! engine's IO thread (`engine_notolibra`'s request filter); element hiding
//! runs in the page through `COSMETIC_SCRIPT`. uBlock Origin's redirect files
//! replace matched requests where its rules ask for them, and its
//! scriptlets go into each frame as it loads, before the page's own scripts
//! ([`scriptlet_script`]), with TwitchAdSolutions' `vaft` for Twitch's stream
//! ads ([`TWITCH_RULES`]).

use adblock::{Engine, FilterSet, lists::ParseOptions, request::Request};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};

/// The lists uBlock Origin enables by default, plus EasyList and EasyPrivacy.
/// uBlock Origin's lists are GPL-3.0, so they are fetched, never shipped.
const LISTS: &[(&str, &str)] = &[
    ("easylist", "https://easylist.to/easylist/easylist.txt"),
    ("easyprivacy", "https://easylist.to/easylist/easyprivacy.txt"),
    ("ublock-filters", "https://ublockorigin.github.io/uAssets/filters/filters.min.txt"),
    ("ublock-badware", "https://ublockorigin.github.io/uAssets/filters/badware.min.txt"),
    ("ublock-privacy", "https://ublockorigin.github.io/uAssets/filters/privacy.min.txt"),
    ("ublock-quick-fixes", "https://ublockorigin.github.io/uAssets/filters/quick-fixes.min.txt"),
    ("ublock-unbreak", "https://ublockorigin.github.io/uAssets/filters/unbreak.min.txt"),
];

/// Twitch's stream ads: TwitchAdSolutions' `vaft` (Helli24's fork of ryanbr's,
/// MIT, pinned in `assets/twitch-ad-solutions`; Macklin, October 22, 2026;
/// updated to v68.12.1 November 22, 2026), run as uBlock Origin users run it:
/// the scriptlet `twitch-videoad.js` and this rule. It goes into twitch.tv's
/// frames before the page's scripts, so it can wrap the player's worker and
/// `fetch`; the site's ad-block switch turns it off with the rest.
const TWITCH_RULES: &str = "twitch.tv##+js(twitch-videoad)";
const VAFT: &str = include_str!("../assets/twitch-ad-solutions/vaft-ublock-origin.js");

/// `vaft` as a scriptlet resource. The file is in uBlock Origin's resource
/// format: a `<name> <mime>` line, then the script.
fn twitch_resource() -> adblock::resources::Resource {
    use adblock::resources::{MimeType, Resource, ResourceType};
    use base64::Engine as _;
    let body = VAFT.split_once('\n').map_or(VAFT, |(_, body)| body);
    Resource {
        content: base64::engine::general_purpose::STANDARD.encode(body),
        name: "twitch-videoad.js".into(),
        aliases: Vec::new(),
        kind: ResourceType::Mime(MimeType::ApplicationJavascript),
        dependencies: Vec::new(),
        permission: Default::default(),
    }
}

/// A scriptlet engine holding only the built-in rules (`vaft`), installed
/// synchronously in [`start`] so restored Twitch tabs never miss document-start
/// injection while filter lists or uBlock Origin's resources are loading or
/// downloading on the background thread.
fn builtin_scriptlet_engine() -> Engine {
    scriptlet_engine(&[("notolibra-twitch", TWITCH_RULES.to_owned())], |_| ParseOptions::default(), &[twitch_resource()]).1
}

/// uBlock Origin's lists say "Expires: 4–5 days".
pub const LIST_MAX_AGE: Duration = Duration::from_secs(4 * 24 * 60 * 60);

struct AdBlock {
    engine: RwLock<Option<Arc<Engine>>>,
    /// The scriptlet rules with uBlock Origin's scriptlets, for the frames'
    /// document-start scripts.
    scriptlets: RwLock<Option<Arc<Engine>>>,
    /// Hosts the user switched blocking off for, saved in `allowed_path`.
    allowed: Mutex<HashSet<String>>,
    allowed_path: PathBuf,
}

static AD_BLOCK: OnceLock<AdBlock> = OnceLock::new();

/// Loads the site exceptions saved in `settings_dir` (the app's support
/// folder) and starts building the engine from cached or freshly
/// downloaded lists in `dir`. `test_rules` are extra rules for
/// verification runs.
pub fn start(dir: PathBuf, settings_dir: &std::path::Path, test_rules: Option<String>) {
    let _ = std::fs::create_dir_all(settings_dir);
    let allowed_path = settings_dir.join("ad-block-allowed-sites.txt");
    // Until October 18, 2026 the exceptions lived in CEF's profile folder:
    // copied once (the old folder is left as it was).
    let old = settings_dir.join("cef").join("ad-block-allowed-sites.txt");
    if !allowed_path.exists() && old.exists() {
        match std::fs::copy(&old, &allowed_path) {
            Ok(_) => log::info!("ad blocking: site exceptions copied from {}", old.display()),
            Err(error) => log::warn!("ad blocking: cannot copy {}: {error}", old.display()),
        }
    }
    let allowed = std::fs::read_to_string(&allowed_path)
        .map(|text| text.lines().map(str::to_owned).filter(|l| !l.is_empty()).collect())
        .unwrap_or_default();
    let state = AD_BLOCK.get_or_init(|| AdBlock {
        engine: RwLock::new(None),
        scriptlets: RwLock::new(Some(Arc::new(builtin_scriptlet_engine()))),
        allowed: Mutex::new(allowed),
        allowed_path,
    });
    std::thread::Builder::new()
        .name("ad-block".into())
        .spawn(move || {
            // Rebuilt whenever a list is due, so a running app picks up
            // uBlock Origin's quick fixes (YouTube's among them) within hours.
            let mut first = true;
            loop {
                build_engines(state, &dir, test_rules.as_deref(), first);
                first = false;
                std::thread::sleep(next_refresh(&dir));
            }
        })
        .expect("cannot start the ad-block thread");
}

/// Builds the blocking and scriptlet engines from the lists (downloading
/// those that are due) and swaps them in. On the `first` build, blocking
/// starts before uBlock Origin's resources are in.
fn build_engines(state: &AdBlock, dir: &std::path::Path, test_rules: Option<&str>, first: bool) {
    let started = std::time::Instant::now();
    let mut lists: Vec<(&str, String)> = LISTS
        .iter()
        .filter_map(|(name, url)| match list_text(dir, name, url) {
            Ok(text) => Some((*name, preprocess(&text))),
            Err(error) => {
                log::warn!("filter list {name} unavailable: {error:#}");
                None
            }
        })
        .collect();
    let fetched = lists.len();
    lists.push(("notolibra-twitch", TWITCH_RULES.to_owned()));
    if let Some(rules) = test_rules {
        lists.push(("ublock-test", rules.to_owned()));
    }
    // uBlock Origin's own lists may use its trusted scriptlets.
    let options = |name: &str| ParseOptions {
        permissions: if name.starts_with("ublock-") { crate::ubo_resources::TRUSTED } else { Default::default() },
        ..Default::default()
    };
    let build = || {
        let mut set = FilterSet::new(false);
        for (name, text) in &lists {
            set.add_filter_list(text.clone(), options(name));
        }
        Engine::new_with_filter_set(set)
    };
    // Block straight away; uBlock Origin's resources can take a while
    // the first time (about 85 downloads) and are added after.
    if first {
        *state.engine.write().unwrap() = Some(Arc::new(build()));
        log::info!("ad blocking ready: {fetched} of {} lists in {:?}", LISTS.len(), started.elapsed());
    }
    // Without uBlock Origin's resources, Twitch's scriptlet still runs.
    let (tag, mut resources) = match crate::ubo_resources::load(dir) {
        Ok(ubo) => {
            let mut engine = build();
            engine.use_resources(ubo.redirects.iter().cloned());
            *state.engine.write().unwrap() = Some(Arc::new(engine));
            (ubo.tag, ubo.scriptlets)
        }
        Err(error) => {
            log::warn!("uBlock Origin resources unavailable: {error:#}");
            if !first {
                *state.engine.write().unwrap() = Some(Arc::new(build()));
            }
            ("unavailable".to_owned(), Vec::new())
        }
    };
    resources.push(twitch_resource());
    let (rules, scriptlets) = scriptlet_engine(&lists, options, &resources);
    *state.scriptlets.write().unwrap() = Some(Arc::new(scriptlets));
    log::info!("scriptlets ready: {rules} rules, uBlock Origin {tag}, in {:?}", started.elapsed());
    SCRIPTLETS_READY.store(true, Ordering::Release);
}

/// How long a list stays fresh: its own `! Expires:` header (uBlock Origin's
/// quick fixes say 12 hours), at least an hour and at most `LIST_MAX_AGE`.
fn list_expiry(text: &str) -> Duration {
    let header = text.lines().take(40).find_map(|line| {
        let value = line.strip_prefix('!')?.trim().strip_prefix("Expires:")?.trim();
        let mut words = value.split_whitespace();
        let count: u64 = words.next()?.parse().ok()?;
        let unit = match words.next()? {
            u if u.starts_with("hour") => 60 * 60,
            u if u.starts_with("day") => 24 * 60 * 60,
            _ => return None,
        };
        Some(Duration::from_secs(count * unit))
    });
    header.map_or(LIST_MAX_AGE, |d| d.clamp(Duration::from_secs(60 * 60), LIST_MAX_AGE))
}

/// The time until the soonest cached list is due, at least an hour.
fn next_refresh(dir: &std::path::Path) -> Duration {
    let hour = Duration::from_secs(60 * 60);
    LISTS
        .iter()
        .filter_map(|(name, _)| {
            let path = dir.join(format!("{name}.txt"));
            let age = std::fs::metadata(&path).and_then(|m| m.modified()).ok()?.elapsed().ok()?;
            let text = std::fs::read_to_string(&path).ok()?;
            Some(list_expiry(&text).saturating_sub(age))
        })
        .min()
        .unwrap_or(hour)
        .max(hour)
}

/// An engine holding only the scriptlet rules (`##+js(...)` and their
/// `#@#+js` exceptions) with uBlock Origin's scriptlets, for the frames'
/// document-start scripts. Returns the number of rules and the engine.
fn scriptlet_engine(
    lists: &[(&str, String)],
    options: impl Fn(&str) -> ParseOptions,
    resources: &[adblock::resources::Resource],
) -> (usize, Engine) {
    let mut set = FilterSet::new(false);
    let mut rules = 0;
    for (name, text) in lists {
        let lines: Vec<&str> = text.lines().filter(|line| line.contains("+js(")).collect();
        rules += lines.len();
        set.add_filter_list(lines.join("\n"), options(name));
    }
    let mut engine = Engine::new_with_filter_set(set);
    engine.use_resources(resources.iter().cloned());
    (rules, engine)
}

/// uBlock Origin's scriptlets for a frame showing `frame_url` in a page whose
/// top-level URL is `top_url`, or `None` when nothing applies: run in the
/// frame before any of the page's own scripts. Many rules (YouTube's among
/// them) only work from that point.
pub fn scriptlet_script(frame_url: &str, top_url: &str) -> Option<String> {
    if !(frame_url.starts_with("https://") || frame_url.starts_with("http://")) || !enabled_for(top_url) {
        return None;
    }
    let engine = AD_BLOCK.get()?.scriptlets.read().unwrap().clone()?;
    let script = engine.url_cosmetic_resources(frame_url).injected_script;
    // The private namespace uBlock Origin's injector wraps scriptlets in
    // (`scriptlet-filtering-core.js`): they share `scriptletGlobals`, and
    // fail without it. adblock-rust already wraps each call in try/catch.
    (!script.trim().is_empty()).then(|| format!("(function() {{\nconst scriptletGlobals = {{}};\n{script}\n}})();"))
}

/// A list as uBlock Origin on Chromium reads it: `!#if` blocks kept or
/// dropped by its environment, `!#else` and nesting included. adblock-rust
/// takes the directives for comments and would keep every branch: until
/// October 31, 2026 a Firefox-only YouTube rule (`!#if env_firefox`,
/// `json-prune` of every parsed object) ran here too, and YouTube answered
/// with its "Ad blockers violate YouTube's Terms of Service" wall.
/// `!#include` is left out: the default lists only include under `env_mobile`.
fn preprocess(text: &str) -> String {
    if !text.contains("!#if") {
        return text.to_owned();
    }
    // Each open `!#if`: whether its current branch is kept.
    let mut stack: Vec<bool> = Vec::new();
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let directive = line.trim_end();
        if let Some(expr) = directive.strip_prefix("!#if ") {
            let outer = stack.last().copied().unwrap_or(true);
            stack.push(outer && evaluate(expr));
            continue;
        }
        if directive == "!#else" {
            let outer = stack.len() < 2 || stack[stack.len() - 2];
            if let Some(kept) = stack.last_mut() {
                *kept = outer && !*kept;
            }
            continue;
        }
        if directive == "!#endif" {
            stack.pop();
            continue;
        }
        if stack.last().copied().unwrap_or(true) {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// A `!#if` expression (`!`, `&&`, `||`, parentheses) in uBlock Origin's
/// environment on Chromium. Unknown tokens are false, as in uBlock Origin.
fn evaluate(expr: &str) -> bool {
    fn token(name: &str) -> bool {
        matches!(name, "ext_ublock" | "env_chromium" | "cap_user_stylesheet")
    }
    let spaced = expr.replace('(', " ( ").replace(')', " ) ").replace('!', " ! ").replace("&&", " && ").replace("||", " || ");
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    fn or(tokens: &[&str], at: &mut usize) -> bool {
        let mut value = and(tokens, at);
        while tokens.get(*at) == Some(&"||") {
            *at += 1;
            value |= and(tokens, at);
        }
        value
    }
    fn and(tokens: &[&str], at: &mut usize) -> bool {
        let mut value = unary(tokens, at);
        while tokens.get(*at) == Some(&"&&") {
            *at += 1;
            value &= unary(tokens, at);
        }
        value
    }
    fn unary(tokens: &[&str], at: &mut usize) -> bool {
        match tokens.get(*at) {
            Some(&"!") => {
                *at += 1;
                !unary(tokens, at)
            }
            Some(&"(") => {
                *at += 1;
                let value = or(tokens, at);
                if tokens.get(*at) == Some(&")") {
                    *at += 1;
                }
                value
            }
            Some(name) => {
                *at += 1;
                token(name)
            }
            None => false,
        }
    }
    or(&tokens, &mut 0)
}

/// A list's text: the cached copy while it is fresh, otherwise downloaded.
/// A stale copy is still used when the download fails.
fn list_text(dir: &std::path::Path, name: &str, url: &str) -> anyhow::Result<String> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{name}.txt"));
    let age =
        std::fs::metadata(&path).and_then(|meta| meta.modified()).ok().and_then(|modified| SystemTime::now().duration_since(modified).ok());
    if let Some(age) = age {
        let cached = std::fs::read_to_string(&path)?;
        if age < list_expiry(&cached) {
            return Ok(cached);
        }
    }
    let download = || -> anyhow::Result<String> {
        let text = ureq::get(url).call()?.body_mut().with_config().limit(16 * 1024 * 1024).read_to_string()?;
        Ok(text)
    };
    match download() {
        Ok(text) => {
            let partial = path.with_extension("part");
            std::fs::write(&partial, &text)?;
            std::fs::rename(&partial, &path)?;
            log::info!("downloaded filter list {name} ({} KB)", text.len() / 1024);
            Ok(text)
        }
        Err(error) if path.exists() => {
            log::warn!("filter list {name}: {error:#}; using the cached copy");
            Ok(std::fs::read_to_string(&path)?)
        }
        Err(error) => Err(error),
    }
}

static SCRIPTLETS_READY: AtomicBool = AtomicBool::new(false);

/// Whether uBlock Origin's resources are in and the scriptlet engine saved,
/// or that failed: blocking is then as complete as it will get.
pub fn scriptlets_ready() -> bool {
    SCRIPTLETS_READY.load(Ordering::Acquire)
}

fn engine() -> Option<Arc<Engine>> {
    AD_BLOCK.get()?.engine.read().unwrap().clone()
}

/// The host blocking is switched by: the top-level page's.
pub fn site_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let host = host.split(':').next()?.to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

/// Whether blocking applies on pages whose top-level URL is `page_url`.
pub fn enabled_for(page_url: &str) -> bool {
    let Some(state) = AD_BLOCK.get() else {
        return false;
    };
    match site_of(page_url) {
        Some(host) => !state.allowed.lock().unwrap().contains(&host),
        None => false,
    }
}

/// Switches blocking on or off for `page_url`'s site and saves the choice.
pub fn set_enabled_for(page_url: &str, enabled: bool) {
    let (Some(state), Some(host)) = (AD_BLOCK.get(), site_of(page_url)) else {
        return;
    };
    let mut allowed = state.allowed.lock().unwrap();
    if enabled {
        allowed.remove(&host);
    } else {
        allowed.insert(host);
    }
    let mut hosts: Vec<_> = allowed.iter().cloned().collect();
    hosts.sort();
    if let Err(error) = std::fs::write(&state.allowed_path, hosts.join("\n")) {
        log::warn!("cannot save ad-block site exceptions: {error}");
    }
}

/// What to do with a request.
pub enum Decision {
    Allow,
    Block,
    /// Serve this body instead (one of uBlock Origin's stand-in files, such
    /// as an empty script), so pages expecting the file keep working.
    Redirect {
        mime: String,
        body: Vec<u8>,
    },
}

/// Decides a request. `request_type` is one of adblock-rust's names
/// (`script`, `image`, `xhr`, …); `source_url` is the document or origin that
/// made the request.
pub fn decide(url: &str, source_url: &str, request_type: &str, method: &str) -> Decision {
    let Some(engine) = engine() else {
        return Decision::Allow;
    };
    let Ok(request) = Request::new(url, source_url, request_type, method) else {
        return Decision::Allow;
    };
    let result = engine.check_network_request(&request);
    if !result.should_block() {
        return Decision::Allow;
    }
    result.redirect.as_deref().and_then(decode_data_url).map_or(Decision::Block, |(mime, body)| Decision::Redirect { mime, body })
}

/// adblock-rust gives redirects as `data:<mime>;base64,<body>` URLs.
fn decode_data_url(url: &str) -> Option<(String, Vec<u8>)> {
    use base64::Engine as _;
    let (head, body) = url.strip_prefix("data:")?.split_once(',')?;
    let mime = head.strip_suffix(";base64")?;
    let body = base64::engine::general_purpose::STANDARD.decode(body).ok()?;
    Some((mime.to_owned(), body))
}

/// Script that hides elements on the page at `url`: its site-specific
/// selectors now, and generic class and id rules as elements appear (the page
/// reports new classes and ids through `COSMETIC_MESSAGE` console messages).
/// `None` when nothing applies or the engine isn't ready.
/// Generic rules are only offered to main frames, whose reports come back
/// through the browser's main frame.
pub fn cosmetic_script(url: &str, main_frame: bool) -> Option<String> {
    let engine = engine()?;
    let resources = engine.url_cosmetic_resources(url);
    let generic = main_frame && !resources.generichide;
    let css = hide_css(resources.hide_selectors.iter());
    let script = COSMETIC_SCRIPT.replace("__CSS__", &js_string(&css)).replace("__GENERIC__", if generic { "true" } else { "false" });
    // Scriptlets (`resources.injected_script`) go in separately, before the
    // page's own scripts ([`scriptlet_script`]).
    Some(script)
}

/// CSS hiding the generic class and id rules that match `classes` and `ids`
/// on the page at `url`, for elements the page reported.
pub fn generic_css(url: &str, classes: &[String], ids: &[String]) -> Option<String> {
    let engine = engine()?;
    let exceptions = engine.url_cosmetic_resources(url).exceptions;
    let selectors = engine.hidden_class_id_selectors(classes, ids, &exceptions);
    (!selectors.is_empty()).then(|| hide_css(selectors.iter()))
}

fn hide_css<'a>(selectors: impl Iterator<Item = &'a String>) -> String {
    // One rule per selector: an invalid selector then drops only its own rule.
    selectors.map(|selector| format!("{selector}{{display:none!important}}\n")).collect()
}

/// A JavaScript string literal.
pub fn js_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            '<' => out.push_str("\\x3c"),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// Prefix of the console messages listing classes and ids new to the page,
/// as `<url>\n<classes, space separated>\n<ids, space separated>`.
pub const COSMETIC_MESSAGE: &str = "\u{1}notolibra-cosmetic ";

/// Adds the hiding style sheet, and, unless the page is exempt from generic
/// rules, reports classes and ids as elements appear so `generic_css` can
/// add matching rules through `window.__notolibraHide`.
const COSMETIC_SCRIPT: &str = r#"(() => {
  if (window.__notolibraHide) return;
  const style = document.createElement('style');
  style.textContent = __CSS__;
  // At load start the new document can still be empty: wait for its root.
  const whenRoot = (then) => {
    if (document.documentElement) return then();
    new MutationObserver((_, observer) => {
      if (document.documentElement) { observer.disconnect(); then(); }
    }).observe(document, { childList: true });
  };
  whenRoot(() => (document.head || document.documentElement).appendChild(style));
  window.__notolibraHide = (css) => { style.textContent += css; };
  if (!__GENERIC__) return;
  const seen = new Set();
  let classes = [], ids = [], pending = false;
  const send = () => {
    pending = false;
    if (!classes.length && !ids.length) return;
    console.log('\u0001notolibra-cosmetic ' + location.href + '\n' + classes.join(' ') + '\n' + ids.join(' '));
    classes = []; ids = [];
  };
  const note = (el) => {
    if (el.id && !seen.has('#' + el.id)) { seen.add('#' + el.id); ids.push(el.id); }
    for (const name of el.classList || []) {
      if (!seen.has('.' + name)) { seen.add('.' + name); classes.push(name); }
    }
  };
  const queue = () => { if (!pending) { pending = true; setTimeout(send, 0); } };
  const scan = (root) => {
    if (root.nodeType !== 1) return;
    note(root);
    for (const el of root.querySelectorAll('[id],[class]')) note(el);
    queue();
  };
  const start = () => {
    scan(document.documentElement);
    new MutationObserver((records) => {
      for (const record of records) {
        if (record.type === 'attributes') { note(record.target); queue(); }
        else for (const node of record.addedNodes) scan(node);
      }
    }).observe(document.documentElement, { childList: true, subtree: true, attributes: true, attributeFilter: ['class', 'id'] });
  };
  whenRoot(start);
})();"#;

#[cfg(test)]
mod tests {
    use super::*;

    /// `!#if` blocks follow uBlock Origin on Chromium: Firefox-only and
    /// HTML-filtering branches go, their `!#else` stays, nesting holds.
    #[test]
    fn preprocessor_follows_chromium() {
        let list = "a\n!#if env_firefox\nfirefox\n!#endif\n!#if !env_mv3\n!#if !cap_html_filtering\nscriptlet\n!#else\nhtml\n!#endif\n!#endif\n!#if env_firefox\n!#if !env_mv3\nnested\n!#else\nnested-else\n!#endif\n!#else\nchromium\n!#endif\n!#if (env_chromium || env_safari) && !env_mobile\nexpr\n!#endif\n!#if unknown_token\nunknown\n!#endif\nz";
        assert_eq!(preprocess(list), "a\nscriptlet\nchromium\nexpr\nz\n");
    }

    /// Each list stays fresh for as long as its `Expires:` header says.
    #[test]
    fn lists_expire_on_their_own_schedule() {
        let hours = |h: u64| Duration::from_secs(h * 60 * 60);
        assert_eq!(list_expiry("! Title: uBO quick fixes\n! Expires: 12 hours\n"), hours(12));
        assert_eq!(list_expiry("! Expires: 5 days\n"), LIST_MAX_AGE);
        assert_eq!(list_expiry("! Expires: 1 days (update frequency)\n"), hours(24));
        assert_eq!(list_expiry("[Adblock Plus 2.0]\n"), LIST_MAX_AGE);
    }

    /// `twitch.tv##+js(twitch-videoad)` puts `vaft` into twitch.tv's frames,
    /// and nowhere else — immediately from `builtin_scriptlet_engine()` before
    /// any network filter lists or uBlock Origin resources are loaded.
    #[test]
    fn twitch_gets_vaft() {
        let engine = builtin_scriptlet_engine();
        for url in ["https://www.twitch.tv/somechannel", "https://player.twitch.tv/?channel=x"] {
            let script = engine.url_cosmetic_resources(url).injected_script;
            assert!(
                script.contains("/(^|\\.)twitch\\.tv$/.test(document.location.hostname)"),
                "{url}: {}",
                &script[..script.len().min(200)]
            );
            assert!(script.contains("scheduleMonitorTick"), "vaft v68.12.1 single-timer buffer monitor");
            assert!(script.contains("AlignBackupSequence"), "vaft v68.8.0+ backup sequence alignment");
            assert!(!script.contains("twitch-videoad.js text/javascript"), "the resource line is not part of the script");
        }
        assert!(engine.url_cosmetic_resources("https://example.com/").injected_script.trim().is_empty());
    }
}
