//! The Feeds applet (`src/feeds/`, docs/feeds.md): RSS, Atom, RDF and
//! JSON feeds, podcasts and followed pages, read in the app. The model and
//! the feed service are the `feeds` crate; this is the applet and its link
//! to the vault:
//!
//! - [`store`]: the open vault's [`Feeds`]: the service and the
//!   Subscriptions note, which is the authority, kept in step app-wide.
//! - [`pane`]: the `feeds` pane kind: the sidebar of feeds and folders, the
//!   article list, the reader, keys, notices with Undo.
//! - [`discover`]: Discover: the built-in collection, search, a site's
//!   feeds, previews, Follow, OPML import.
//! - [`reader`]: the reader's header (source, title, the episode's player);
//!   the article itself shows in the note editor's Reading view.
//! - [`images`]: thumbnails, icons and artwork from the web.
//! - [`check`]: the hidden end-to-end check (`NOTOLIBRA_FEEDS_TEST=1`).
//!
//! Web links open in the app's browser (mail links in the system's mail
//! app); they never go through note links, so they work before the Feeds
//! folder exists (docs/feeds.md, "Links before the first feed").

pub mod check;
pub mod discover;
pub mod images;
pub mod pane;
pub mod reader;
pub mod store;

pub use pane::FeedsPane;
pub use store::Feeds;

use std::path::PathBuf;
use std::sync::Mutex;

/// What the applet asks of the workspace.
#[derive(Clone, Debug)]
pub enum FeedsEvent {
    /// Saves keys of the pane's state (`panes.patch(id, state)`).
    State(serde_json::Map<String, serde_json::Value>),
    /// Opens a web address (`openExternal`).
    OpenUrl(String),
    /// Opens a vault note, kept (`openNote(path, { keep: true })`).
    OpenNote(String),
}

/// Links the check records instead of opening (`shell.openExternal` stubbed
/// in Electron's test).
pub static LINK_LOG: Mutex<Option<Vec<String>>> = Mutex::new(None);
/// The OPML file a check chooses in place of the open panel.
pub static TEST_OPML: Mutex<Option<PathBuf>> = Mutex::new(None);

/// `host(url)`: the hostname without `www.`.
pub fn host(url: Option<&str>) -> String {
    url.and_then(|u| url::Url::parse(u).ok()).and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_owned())).unwrap_or_default()
}

/// `ago(time, now)`: `now`, `5m ago`, `3h ago`, `yesterday`, `3d ago`, then `Sep 28`.
pub fn ago(time: i64, now: i64) -> String {
    let minutes = ((now - time) as f64 / 60_000.).round() as i64;
    if minutes < 1 {
        "now".into()
    } else if minutes < 60 {
        format!("{minutes}m ago")
    } else if minutes < 24 * 60 {
        let hours = (minutes as f64 / 60.).round() as i64;
        format!("{hours}h ago")
    } else if minutes < 7 * 24 * 60 {
        let days = (minutes as f64 / 1440.).round() as i64;
        if days == 1 { "yesterday".into() } else { format!("{days}d ago") }
    } else {
        short_day(time)
    }
}

fn local(time: i64) -> chrono::DateTime<chrono::Local> {
    use chrono::TimeZone as _;
    chrono::Local.timestamp_millis_opt(time).single().unwrap_or_else(chrono::Local::now)
}

/// `Sep 28`.
pub fn short_day(time: i64) -> String {
    let t = local(time);
    format!("{} {}", t.format("%b"), t.format("%-d"))
}

/// `Oct 2023`.
pub fn month_year(time: i64) -> String {
    local(time).format("%b %Y").to_string()
}

/// `September 26, 2026 at 10:00 AM` (`dateStyle: 'long', timeStyle: 'short'`).
pub fn long_time(time: i64) -> String {
    let t = local(time);
    use chrono::Timelike as _;
    let hour = if t.hour() % 12 == 0 { 12 } else { t.hour() % 12 };
    format!("{} at {}:{:02} {}", t.format("%B %-d, %Y"), hour, t.minute(), if t.hour() < 12 { "AM" } else { "PM" })
}

/// `Intl.NumberFormat(undefined, { notation: 'compact', maximumFractionDigits: 1 })`.
pub fn compact(value: f64) -> String {
    let (scaled, suffix) = if value >= 1e9 {
        (value / 1e9, "B")
    } else if value >= 1e6 {
        (value / 1e6, "M")
    } else if value >= 1e3 {
        (value / 1e3, "K")
    } else {
        return format!("{}", value.round() as i64);
    };
    let rounded = (scaled * 10.).round() / 10.;
    if rounded.fract() == 0. { format!("{}{suffix}", rounded as i64) } else { format!("{rounded:.1}{suffix}") }
}

/// `updatedLabel`: `Updated today`, `Updated yesterday`, `Updated 5 days ago`, `Updated Oct 2023`.
pub fn updated_label(time: i64, now: i64) -> String {
    let days = ((now - time) as f64 / 86_400_000.).round() as i64;
    if days < 1 {
        "Updated today".into()
    } else if days == 1 {
        "Updated yesterday".into()
    } else if days < 30 {
        format!("Updated {days} days ago")
    } else {
        format!("Updated {}", month_year(time))
    }
}

/// Opens a link as `link:external` does: http and https in the app's
/// browser, mail links in the mail app; anything else is ignored.
pub fn is_external(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_as_the_electron_applet_does() {
        let now = 1_790_000_000_000;
        assert_eq!(ago(now - 20_000, now), "now");
        assert_eq!(ago(now - 5 * 60_000, now), "5m ago");
        assert_eq!(ago(now - 3 * 3_600_000, now), "3h ago");
        assert_eq!(ago(now - 26 * 3_600_000, now), "yesterday");
        assert_eq!(ago(now - 3 * 86_400_000, now), "3d ago");
        assert_eq!([999., 1000., 1234., 49930., 50000., 1_250_000., 2e9].map(compact), ["999", "1K", "1.2K", "49.9K", "50K", "1.3M", "2B"]);
        assert_eq!(host(Some("https://www.example.com/x")), "example.com");
        assert_eq!(updated_label(now - 3_600_000, now), "Updated today");
        assert_eq!(updated_label(now - 5 * 86_400_000, now), "Updated 5 days ago");
        assert!(is_external("mailto:me@example.com") && !is_external("javascript:alert(1)") && !is_external("file:///etc/hosts"));
    }
}
