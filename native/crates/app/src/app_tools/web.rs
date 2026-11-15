//! The app's browser: the pages the user visited (its history store) and
//! bookmarked (bookmark notes, `browser_data::bookmark_notes`). A web page
//! open in a tab is read with `read_tab` (`workspace`).

use super::{Args, Call, Category, Effect, Tool, ToolResult, background, integer, string};
use gpui_kit::*;
use serde_json::json;

fn date_of(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

fn browser_history(call: Call, cx: &mut App) -> Task<ToolResult> {
    let store = crate::browsing::store();
    let args = call.args;
    background(cx, move || {
        let limit = args.int("limit", 1)?.unwrap_or(30).min(300) as usize;
        let days = args.int("days", 1)?;
        let now = chrono::Local::now().timestamp_millis();
        let query = browser_data::history::HistoryQuery {
            text: args.text("query").unwrap_or_default(),
            from: days.map(|d| now - d * 86_400_000),
            to: None,
            after: None,
            limit,
        };
        let entries = store.history(&query).map_err(|e| format!("The history couldn't be read: {e}"))?;
        if entries.is_empty() {
            return Ok("No visited pages match.".into());
        }
        let mut out = vec![format!("{} page{}, most recent first:", entries.len(), if entries.len() == 1 { "" } else { "s" })];
        for entry in entries {
            let title = if entry.title.is_empty() { entry.host.clone() } else { entry.title.clone() };
            let last = entry.last_visit.map(date_of).unwrap_or_default();
            out.push(format!(
                "- {title} — {} (last visit {last}, {} visit{}{})",
                entry.url,
                entry.visit_count,
                if entry.visit_count == 1 { "" } else { "s" },
                if entry.bookmarked { ", bookmarked" } else { "" }
            ));
        }
        Ok(out.join("\n"))
    })
}

fn browser_bookmarks(call: Call, cx: &mut App) -> Task<ToolResult> {
    let Some(index) = crate::browsing::notes::index() else {
        return super::ready(Err("Bookmarks aren't loaded yet; try again in a moment.".into()));
    };
    let args = call.args;
    background(cx, move || {
        let limit = args.int("limit", 1)?.unwrap_or(50).min(500) as usize;
        let words: Vec<String> = args.text("query").unwrap_or_default().to_lowercase().split_whitespace().map(str::to_owned).collect();
        let tag = args.text("tag").map(|t| t.trim_start_matches('#').to_lowercase());
        let mut notes: Vec<_> = index
            .all()
            .into_iter()
            .filter(|n| {
                let hay = format!("{} {} {}", n.title, n.url, n.tags.join(" ")).to_lowercase();
                words.iter().all(|w| hay.contains(w)) && tag.as_ref().is_none_or(|t| n.tags.iter().any(|x| x.to_lowercase() == *t))
            })
            .collect();
        notes.sort_by(|a, b| b.added_ms().cmp(&a.added_ms()));
        if notes.is_empty() {
            return Ok("No bookmarks match.".into());
        }
        let mut out = vec![format!(
            "{} bookmark{}, newest first{}:",
            notes.len(),
            if notes.len() == 1 { "" } else { "s" },
            if notes.len() > limit { format!(" (first {limit})") } else { String::new() }
        )];
        for note in notes.into_iter().take(limit) {
            let tags = if note.tags.is_empty() {
                String::new()
            } else {
                format!(" {}", note.tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" "))
            };
            out.push(format!("- {} — {} (note [[{}]]{tags})", note.title, note.url, note.path.strip_suffix(".md").unwrap_or(&note.path)));
        }
        Ok(out.join("\n"))
    })
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "browser_history",
            category: Category::Web,
            effect: Effect::Reads,
            description: "Search the pages the user visited in the app's browser, most recent first: title, address, last visit and visit count. `query` words must each appear in the title or address; `days` limits to the last N days.",
            schema: || {
                (
                    json!({ "query": string("Words in the title or address."), "days": integer("Only the last N days.", 1), "limit": integer("At most this many (default 30).", 1) }),
                    &[],
                )
            },
            title: |args: &Args, running| match args.text("query") {
                Some(q) => format!("{} the browser history for “{q}”", if running { "Searching" } else { "Searched" }),
                None => (if running { "Reading the browser history" } else { "Read the browser history" }).into(),
            },
            run: browser_history,
        },
        Tool {
            name: "browser_bookmarks",
            category: Category::Web,
            effect: Effect::Reads,
            description: "The user's web bookmarks (notes with a web address in their properties), newest first, filtered by `query` words in the title, address or tags, or by `tag`. Each comes with its note, which may hold the user's own notes on the page.",
            schema: || {
                (
                    json!({ "query": string("Words in the title, address or tags."), "tag": string("Only bookmarks with this tag."), "limit": integer("At most this many (default 50).", 1) }),
                    &[],
                )
            },
            title: |_, running| (if running { "Looking through bookmarks" } else { "Looked through bookmarks" }).into(),
            run: browser_bookmarks,
        },
    ]
}
