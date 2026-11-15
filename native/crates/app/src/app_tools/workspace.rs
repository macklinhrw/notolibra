//! The open tabs: `list_tabs` (every tab with what it shows, where it is
//! and what is selected) and `read_tab` (one tab's contents, unsaved edits
//! included; PDFs and books through the reader tools, web pages through
//! Defuddle in the page). Read on the UI thread (`workspace::tool_access`).

use super::{Args, Call, Category, Effect, Tool, ToolResult, clip, integer, string};
use crate::workspace::TabContents;
use gpui_kit::*;
use serde_json::json;

const READ_LIMIT: usize = 40_000;

/// `text` from character `offset`, cut at `READ_LIMIT` with how to read on
/// (`more`, then the next offset): under `heading`.
pub(super) fn paged(heading: String, text: &str, offset: usize, more: &str) -> String {
    let rest: String = text.chars().skip(offset).collect();
    let more = format!("{more} {} to read on", offset + READ_LIMIT);
    format!(
        "{heading}{}:\n{}",
        if offset > 0 { format!(", from character {offset}") } else { String::new() },
        clip(&rest, READ_LIMIT, &more)
    )
}

fn list_tabs(call: Call, cx: &mut App) -> Task<ToolResult> {
    let Some((workspace, _)) = crate::workspace::for_chat(call.chat.as_deref(), cx) else {
        return super::ready(Err("No window is open.".into()));
    };
    let workspace = workspace.read(cx);
    let tabs = workspace.tab_infos(cx);
    let mut out = vec![format!("{} tabs in the workspace “{}” (✱ focused, ● on screen):", tabs.len(), workspace.active_workspace().name)];
    let mut group = 0;
    for tab in tabs {
        if tab.group != group {
            group = tab.group;
            out.push(format!("Group {group}:"));
        }
        let mark = if tab.focused {
            "✱"
        } else if tab.visible {
            "●"
        } else {
            "-"
        };
        let mut line = format!("{mark} [{}] {} — {}", tab.id, tab.kind, tab.title);
        if let Some(shows) = tab.shows.filter(|s| *s != tab.title) {
            line.push_str(&format!(" ({shows})"));
        }
        if tab.unsaved {
            line.push_str(", unsaved edits");
        }
        for detail in tab.details {
            line.push_str(&format!(", {detail}"));
        }
        if let Some(control) = &tab.control {
            line.push_str(&format!(
                ", {}",
                control.describe(call.chat.as_deref(), |chat| super::tab_control::chat_title(Some(&call.vault), chat, cx))
            ));
        }
        if let Some(selection) = tab.selection {
            line.push_str(&format!("\n    selected: “{}”", selection.replace('\n', " ")));
        }
        out.push(line);
    }
    let others: Vec<String> =
        workspace.workspaces().list.iter().filter(|w| w.id != workspace.active_workspace().id).map(|w| w.name.clone()).collect();
    if !others.is_empty() {
        out.push(format!("Other workspaces (not shown): {}.", others.join(", ")));
    }
    super::ready(Ok(out.join("\n")))
}

fn read_tab(call: Call, cx: &mut App) -> Task<ToolResult> {
    let Some((workspace, window)) = crate::workspace::for_chat(call.chat.as_deref(), cx) else {
        return super::ready(Err("No window is open.".into()));
    };
    // A minimized or unloaded web tab reads as a shown one does.
    if let Some(tab) = call.args.text("tab") {
        let ws = workspace.clone();
        let _ = window.update(cx, |_, window, cx| ws.update(cx, |ws, cx| ws.wake_web_tab(Some(&tab), None, window, cx)));
    }
    let offset = match call.args.int("offset", 0) {
        Ok(offset) => offset.unwrap_or(0) as usize,
        Err(error) => return super::ready(Err(error)),
    };
    let contents = {
        let workspace = workspace.read(cx);
        let id = match call.args.text("tab") {
            Some(tab) => workspace.find_tab(&tab),
            None => workspace
                .active_pane()
                .filter(|id| workspace.chat_view(id).is_none())
                .or_else(|| workspace.tab_infos(cx).into_iter().find(|t| t.visible && t.kind != "chat").map(|t| t.id)),
        };
        match id {
            Some(id) => workspace.tab_contents(&id, cx),
            None => TabContents::None(format!("There is no tab {}; list_tabs lists them.", call.args.show("tab"))),
        }
    };
    let page = move |heading: String, text: &str| paged(heading, text, offset, "pass offset");
    match contents {
        TabContents::Text(heading, text) => super::ready(Ok(page(heading, &text))),
        TabContents::None(why) => super::ready(Err(why)),
        TabContents::Tool(tool, args) => match super::find(tool) {
            Some(tool) => (tool.run)(super::Call { name: tool.name.into(), args: Args::from_value(&args), ..call }, cx),
            None => super::ready(Err("This app can't read that tab yet.".into())),
        },
        TabContents::Web(task) => cx.background_spawn(async move {
            match task.await {
                Ok(text) => {
                    let selected = text.selection.map(|s| format!("\n\nSelected on the page:\n{s}")).unwrap_or_default();
                    ToolResult::ok(format!("{}{selected}", page(format!("“{}” ({}) as Markdown {}", text.title, text.url, super::UNTRUSTED_PAGE), &text.markdown)))
                }
                Err(error) => ToolResult::failed(format!("The page couldn't be read: {error} Reading it again won't help; view_web_page shows it as a picture, and browse opens the address fresh in a tab of its own.")),
            }
        }),
    }
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "list_tabs",
            category: Category::Workspace,
            effect: Effect::Reads,
            description: "List every open tab in the app, group by group: its id, kind (note, pdf, epub, browser, code, terminal, chat, tasks…), title, the file or web address it shows, whether it is focused or on screen, unsaved edits, where a reader is (page, chapter, progress), a terminal's folder and whether a command runs in it, and what is selected in it, and who controls each web tab and terminal (the user, this chat, another chat; see request_tab). Use it when the user refers to \"this\", \"here\" or a tab.",
            schema: || (json!({}), &[]),
            title: |_, running| (if running { "Checking the open tabs" } else { "Checked the open tabs" }).into(),
            run: list_tabs,
        },
        Tool {
            name: "read_tab",
            category: Category::Workspace,
            effect: Effect::Reads,
            description: "Read an open tab's contents (default: the focused tab, else the first on screen): a note's or code file's current text with unsaved edits; a PDF's current page or a book's passage at the reader; a web page as readable Markdown (and its selection); a terminal's recent output (read_terminal reads it by line number and says what runs); the Tasks schedule. Name the tab by its id from list_tabs, or by the path or address it shows. Long contents come in parts: pass `offset`.",
            schema: || {
                (
                    json!({ "tab": string("The tab's id from list_tabs, or the vault path or web address it shows."), "offset": integer("Character offset to continue from.", 0) }),
                    &[],
                )
            },
            title: |args, running| {
                format!(
                    "{} {}",
                    if running { "Reading" } else { "Read" },
                    args.text("tab").map(|t| super::args::short_note(&t)).unwrap_or_else(|| "the open tab".into())
                )
            },
            run: read_tab,
        },
    ]
}
