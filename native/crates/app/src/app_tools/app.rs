//! Showing the user something: `open_in_app` opens a note (at a heading
//! or block), a PDF page, a book location or a web address in a tab beside
//! the chat, as a click on the link would.

use super::{Args, Call, Category, Effect, Tool, ToolResult, string};
use gpui_kit::*;
use serde_json::json;

/// Opens `target` (a vault path, wiki link or web address) beside the chat.
pub fn show(call: &Call, target: &str, cx: &mut App) -> bool {
    let Some((workspace, window)) = crate::workspace::for_chat(call.chat.as_deref(), cx) else { return false };
    let (target, chat) = (target.to_owned(), call.chat.clone());
    window.update(cx, |_, window, cx| workspace.update(cx, |ws, cx| ws.show_for_chat(&target, chat.as_deref(), window, cx))).is_ok()
}

fn open_in_app(call: Call, cx: &mut App) -> Task<ToolResult> {
    let Some(target) = call.args.text("target") else {
        return super::ready(Err("Give `target`: a note, a [[wiki link]] (with #heading, #^block or #page=N) or a web address.".into()));
    };
    let web = target.starts_with("http://") || target.starts_with("https://");
    let raw = target.trim().trim_start_matches("[[").trim_end_matches("]]").split('|').next().unwrap_or("").to_owned();
    if web {
        return super::ready(if show(&call, &target, cx) {
            Ok(format!("Opened {target} in a tab."))
        } else {
            Err("No window is open.".into())
        });
    }
    // Resolved first, off the UI thread, so a missing note is reported, not created.
    let vault = call.vault.clone();
    let lookup = raw.clone();
    let resolved = cx.background_spawn(async move { crate::index::of(&vault).link("", &lookup).map_err(|e| e.message) });
    cx.spawn(async move |cx: &mut AsyncApp| match resolved.await {
        Ok(destination) => {
            let shown = cx.update(|cx| show(&call, &raw, cx));
            let what = destination.vault_path().map(str::to_owned).unwrap_or_else(|| raw.clone());
            if shown { ToolResult::ok(format!("Opened {what} beside the chat.")) } else { ToolResult::failed("No window is open.") }
        }
        Err(message) => ToolResult::failed(format!("{raw} doesn't resolve ({message}); nothing was opened.")),
    })
}

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "open_in_app",
        category: Category::App,
        effect: Effect::Shows,
        description: "Show the user something in the app, in a tab beside the chat: a note (at a heading with [[Note#Heading]] or a block with [[Note#^id]]), a PDF page ([[Paper.pdf#page=12]]), a book or a web address. Use it when showing is clearer than quoting; it doesn't change the vault.",
        schema: || {
            (
                json!({ "target": string("A vault path, [[wiki link]] (with an optional #heading, #^block or #page=N) or http(s) address.") }),
                &["target"],
            )
        },
        title: |args: &Args, running| {
            format!("{} {}", if running { "Opening" } else { "Opened" }, super::args::short_note(&args.show("target")))
        },
        run: open_in_app,
    }]
}
