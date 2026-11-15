//! Site styles: small built-in CSS fixes for known sites, injected the way
//! Dark Reader and element hiding are (with each frame's commit, before the
//! page's scripts and first paint; native/README.md, Browser engine).
//!
//! The first set themes video players' letterboxing
//! (`assets/site-styles/letterbox.css`): Twitch's and YouTube's players
//! fill a tall pane and show their 16:9 video between black bars, which
//! take the theme's note surface instead. Macklin, October 18, 2026: "we
//! should eliminate these bars, and if not possible, make it match theme bg
//! color". The bars are the sites' own player boxes, so only their colour
//! can change.
//!
//! - **Data:** each `/* @site host … */` line starts a site's CSS; a frame
//!   whose host is a listed site or a subdomain gets it, in every frame
//!   (embedded players included). `var(--notolibra-surface)` is the theme's
//!   note surface.
//! - **Setting:** Settings → Web pages → "Theme-coloured video
//!   letterboxing", app-wide, on by default, independent of dark mode and
//!   its per-site switch (`dark_reader::Settings::video_letterbox`).
//! - **Live:** theme changes and the setting reach open frames at once
//!   ([`apply_to_open_pages`]).
//!
//! The second set repairs sites' own bugs (`assets/site-styles/fixes.css`)
//! and is always on, whatever the setting: Twitch's settings menu stayed
//! invisible in theatre mode and fullscreen for signed-out viewers (Macklin,
//! October 18, 2026: "im clicking this settings cog over and over in twitch
//! and its not doing anything"; the file says why).

use std::sync::{LazyLock, Mutex};

/// The data files, in order, each with whether the letterboxing setting
/// switches it (fixes are always on).
const FILES: &[(&str, bool)] =
    &[(include_str!("../assets/site-styles/letterbox.css"), true), (include_str!("../assets/site-styles/fixes.css"), false)];

/// One site's rules: its hosts and its CSS.
struct SiteRules {
    hosts: Vec<String>,
    css: String,
    /// Behind the letterboxing setting.
    letterbox: bool,
}

/// `NOTOLIBRA_SITE_FIXES=off` leaves the fixes out, so a check can show the
/// bug they fix (`NOTOLIBRA_PLAYER_TEST`).
static RULES: LazyLock<Vec<SiteRules>> = LazyLock::new(|| {
    let fixes = std::env::var("NOTOLIBRA_SITE_FIXES").as_deref() != Ok("off");
    FILES.iter().filter(|(_, letterbox)| fixes || *letterbox).flat_map(|(text, letterbox)| parse(text, *letterbox)).collect()
});

/// Whether the styles apply, and the theme's surface colour (`#rrggbb`).
struct State {
    enabled: bool,
    surface: String,
}

static STATE: Mutex<State> = Mutex::new(State { enabled: true, surface: String::new() });

/// Splits a data file into its sites' rules.
fn parse(text: &str, letterbox: bool) -> Vec<SiteRules> {
    let mut sites: Vec<SiteRules> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("/* @site ") {
            let hosts = rest.trim_end_matches("*/").split_whitespace().map(|host| host.to_ascii_lowercase()).collect();
            sites.push(SiteRules { hosts, css: String::new(), letterbox });
        } else if let Some(site) = sites.last_mut() {
            site.css.push_str(line);
            site.css.push('\n');
        }
    }
    sites
}

/// The host of `url`, lowercased, for http(s) URLs.
fn host_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?.split(':').next()?;
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// The CSS for a frame at `url`, if any site's rules apply; the
/// letterboxing rules only with `letterbox`.
fn css_for(url: &str, letterbox: bool) -> Option<String> {
    let host = host_of(url)?;
    let css: String = RULES
        .iter()
        .filter(|site| letterbox || !site.letterbox)
        .filter(|site| site.hosts.iter().any(|site_host| host == *site_host || host.ends_with(&format!(".{site_host}"))))
        .map(|site| site.css.as_str())
        .collect();
    (!css.trim().is_empty()).then_some(css)
}

/// The script that installs (or, with `css` empty, removes) the frame's
/// style sheet: a `<style>` in the root element, ahead of the page's own,
/// added once the document has a root. Run again, it updates the sheet.
fn script(css: &str, surface: &str) -> String {
    let text = match (css.is_empty(), surface.is_empty()) {
        (true, _) => String::new(),
        // Before the theme's colour is known only the fixes apply.
        (false, true) => css.to_owned(),
        (false, false) => format!(":root {{ --notolibra-surface: {surface}; }}\n{css}"),
    };
    let text = serde_json::to_string(&text).unwrap_or_else(|_| "\"\"".into());
    format!(
        r#"(() => {{
  const text = {text};
  const apply = () => {{
    let style = document.getElementById('notolibra-site-styles');
    if (!text) {{ if (style) style.remove(); return; }}
    if (!style) {{
      style = document.createElement('style');
      style.id = 'notolibra-site-styles';
      // Dark Reader leaves sheets of this class alone; this one already
      // carries the theme's colour.
      style.className = 'darkreader';
      document.documentElement.appendChild(style);
    }}
    if (style.textContent !== text) style.textContent = text;
  }};
  if (document.documentElement) {{ apply(); return; }}
  new MutationObserver((_, observer) => {{
    if (document.documentElement) {{ observer.disconnect(); apply(); }}
  }}).observe(document, {{ childList: true }});
}})();"#
    )
}

/// Whether the letterboxing rules apply: the setting is on and the theme's
/// surface is known.
fn letterbox_on(state: &State) -> bool {
    state.enabled && !state.surface.is_empty()
}

/// The document-start script for a frame about to load, if a site's
/// rules apply (the letterboxing ones while the setting is on).
pub fn document_start_script(frame_url: &str) -> Option<String> {
    let state = STATE.lock().unwrap();
    let letterbox = letterbox_on(&state);
    let css = css_for(frame_url, letterbox)?;
    log::debug!("site styles: {frame_url} (letterboxing {letterbox})");
    Some(script(&css, &state.surface))
}

/// Picks up the theme's note surface (with `dark_mode::sync_colors`, at
/// startup and on every appearance change); open frames follow.
pub fn set_surface(surface: String) {
    {
        let mut state = STATE.lock().unwrap();
        if state.surface == surface {
            return;
        }
        state.surface = surface;
    }
    apply_to_open_pages();
}

/// The theme's note surface the styles use (`#rrggbb`).
pub fn surface() -> String {
    STATE.lock().unwrap().surface.clone()
}

/// Switches the styles on or off (the setting); open frames follow.
pub fn set_enabled(enabled: bool) {
    {
        let mut state = STATE.lock().unwrap();
        if state.enabled == enabled {
            return;
        }
        state.enabled = enabled;
    }
    apply_to_open_pages();
}

/// Updates every open frame a site's rules apply to.
fn apply_to_open_pages() {
    let (letterbox, surface) = {
        let state = STATE.lock().unwrap();
        (letterbox_on(&state), state.surface.clone())
    };
    for page in crate::browser_engine::open_pages() {
        for frame in page.frames() {
            if css_for(&frame.url, true).is_some() {
                let css = css_for(&frame.url, letterbox).unwrap_or_default();
                page.run_script_in_frame(&frame.id, &script(&css, &surface));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites_and_subdomains_match() {
        assert!(css_for("https://www.twitch.tv/somechannel", true).is_some_and(|css| css.contains(".video-player")));
        assert!(css_for("https://player.twitch.tv/?channel=x", true).is_some());
        assert!(css_for("https://www.youtube.com/watch?v=x", true).is_some_and(|css| css.contains("#movie_player")));
        assert!(css_for("https://www.youtube-nocookie.com/embed/x", true).is_some());
        assert!(css_for("https://nottwitch.tv/", true).is_none());
        assert!(css_for("https://example.com/twitch.tv", true).is_none());
        assert!(css_for("about:blank", true).is_none());
    }

    #[test]
    fn fixes_apply_without_the_letterboxing_setting() {
        let off = css_for("https://www.twitch.tv/somechannel", false).expect("Twitch's fixes");
        assert!(off.contains("#twilight-sticky-footer-root") && !off.contains(".video-player"));
        assert!(
            css_for("https://www.twitch.tv/somechannel", true)
                .is_some_and(|css| css.contains("#twilight-sticky-footer-root") && css.contains(".video-player"))
        );
        // YouTube has letterboxing rules only.
        assert!(css_for("https://www.youtube.com/watch?v=x", false).is_none());
    }

    #[test]
    fn every_letterbox_rule_uses_the_surface_and_only_backgrounds() {
        for site in RULES.iter().filter(|site| site.letterbox) {
            assert!(site.css.contains("var(--notolibra-surface)"), "{:?}", site.hosts);
            for block in site.css.split('{').skip(1) {
                let body = block.split('}').next().unwrap_or_default();
                for declaration in body.split(';').map(str::trim).filter(|d| !d.is_empty()) {
                    assert!(declaration.starts_with("background-color"), "{declaration}");
                }
            }
        }
    }

    #[test]
    fn the_script_sets_and_removes() {
        let on = script(".a { color: red }", "#0a0b11");
        assert!(on.contains("--notolibra-surface: #0a0b11"));
        let off = script("", "#0a0b11");
        assert!(off.contains("const text = \"\""));
    }
}
