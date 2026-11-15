//! The site a web tool call works on, for its work-log row's icon (the
//! site's favicon, `chat::pane::work_log`): the address it was given, else
//! the page of the tab it acted on (`acted_on`, recorded as it runs).
//! Read on the sessions' threads (`chat_runtime::tools::set_sites`).

use super::*;
use std::sync::Mutex;

/// The page the last web tool call worked on.
static LAST: Mutex<String> = Mutex::new(String::new());

/// A web tool call is working on the page at `url`.
pub(super) fn acted_on(url: &str) {
    if browser_data::url::is_web(url) {
        *LAST.lock().unwrap() = url.to_owned();
    }
}

/// The page whose site a call to `tool` with `args` works on, if it works
/// on one.
pub fn site_for(tool: &str, args: &Value) -> Option<String> {
    let found = super::super::find(tool)?;
    if found.category != Category::Web || matches!(tool, "browser_history" | "browser_bookmarks" | "web_downloads") {
        return None;
    }
    let args = Args::from_value(args);
    // download_file's `url` may be relative to its tab's page.
    let relative = tool == "download_file" && args.text("url").is_some_and(|u| !u.contains("://"));
    if let Some(url) =
        args.text("url").filter(|_| !relative).map(|u| crate::browser_pane::normalize_url(&u)).filter(|u| browser_data::url::is_web(u))
    {
        return Some(url);
    }
    if let Some(tab) = args.text("tab").filter(|t| browser_data::url::is_web(t)) {
        return Some(tab);
    }
    Some(LAST.lock().unwrap().clone()).filter(|url| !url.is_empty())
}
