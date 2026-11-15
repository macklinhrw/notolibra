//! JavaScript dialogs for the agents: a page's alert, confirm or prompt
//! waits for an answer, and its scripts (the tools' too) are paused until
//! then. Every web tool's answer mentions a dialog that waits; tools that
//! act on the page refuse to while one does; `answer_dialog` accepts or
//! dismisses it as its buttons would, and the dialog the user sees closes.
//! (A page's “Leave site?” on unload isn't asked: the engine leaves.)

use super::*;
use crate::browser_engine::DialogKind;
use crate::browser_pane::DialogInfo;

/// The dialog, in words: confirm “Leave site?” (from example.com).
pub(super) fn describe(dialog: &DialogInfo) -> String {
    let kind = match dialog.kind {
        DialogKind::Alert => "an alert",
        DialogKind::Confirm => "a confirm",
        DialogKind::Prompt => "a prompt",
    };
    let message = clip_line(&dialog.message, 300);
    let from = browser_data::url::host(&dialog.origin);
    let from = if from.is_empty() { String::new() } else { format!(" from {from}") };
    let default = if dialog.kind == DialogKind::Prompt && !dialog.default_text.is_empty() {
        format!(" (its text: “{}”)", clip_line(&dialog.default_text, 100))
    } else {
        String::new()
    };
    format!("{kind} “{message}”{from}{default}")
}

fn clip_line(text: &str, limit: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > limit { format!("{}…", text.chars().take(limit - 1).collect::<String>()) } else { text }
}

/// Why a script can't run while `dialog` waits.
pub(super) fn paused(dialog: &DialogInfo) -> String {
    format!(
        "The page is paused by {}: it runs nothing (the app's reading included) until the dialog is answered. answer_dialog accepts or dismisses it.",
        describe(dialog)
    )
}

/// The web tabs of the chat's workspace with a dialog waiting: (tab id, dialog).
fn waiting(call: &Call, cx: &App) -> Vec<(String, DialogInfo)> {
    let Some((workspace, _)) = crate::workspace::for_chat(call.chat.as_deref(), cx) else { return Vec::new() };
    let workspace = workspace.read(cx);
    workspace
        .tab_infos(cx)
        .into_iter()
        .filter(|tab| tab.kind == "browser")
        .filter_map(|tab| {
            let pane = workspace.web_tab(Some(&tab.id), cx).ok()?.pane;
            let dialog = pane.read(cx).pending_dialog()?;
            Some((tab.id, dialog))
        })
        .collect()
}

/// The tools that act on a page, which refuse while a dialog waits there.
fn acts(tool: &str) -> bool {
    matches!(tool, "click_on_page" | "type_on_page" | "press_key" | "scroll_page")
}

/// Runs a web tool: refused when it would act on a page a dialog pauses;
/// its answer then mentions every dialog waiting in the workspace (unless it
/// is about one already). Also notes the site it worked on, for the work log.
/// A tool that acts on a tab waits its turn there: calls on one tab act one
/// at a time, in the order they came (`human::turn`); reading doesn't wait.
pub fn guarded(tool: &'static Tool, call: Call, cx: &mut App) -> Task<ToolResult> {
    if tool.category != Category::Web {
        return (tool.run)(call, cx);
    }
    if !super::human::takes_turns(tool.name, &call) {
        return checked(tool, call, cx);
    }
    let tab = if tool.name == "download_file" { web_tab(&call, cx) } else { acting_tab(&call, cx) };
    let Ok(tab) = tab else { return checked(tool, call, cx) };
    let mut turn = super::human::turn(&tab.id);
    cx.spawn(async move |cx: &mut AsyncApp| {
        turn.wait().await;
        let task = cx.update(|cx| checked(tool, call, cx));
        let result = task.await;
        drop(turn);
        result
    })
}

/// [`guarded`]'s checks and the run, once the call's turn has come.
fn checked(tool: &'static Tool, call: Call, cx: &mut App) -> Task<ToolResult> {
    if tool.name != "browse" || call.args.text("tab").is_some() {
        let tab = if acts(tool.name) { acting_tab(&call, cx) } else { web_tab(&call, cx) };
        if let Ok(tab) = tab {
            super::site::acted_on(&shown(&tab.pane, cx).url);
            if acts(tool.name)
                && let Some(dialog) = tab.pane.read(cx).pending_dialog()
            {
                return Task::ready(ToolResult::failed(format!(
                    "Tab [{}] is waiting on {}. Its page is paused until the dialog is answered: answer_dialog accepts or dismisses it (ask the user when the choice is theirs).",
                    tab.id,
                    describe(&dialog)
                )));
            }
        }
    }
    let task = (tool.run)(call.clone(), cx);
    cx.spawn(async move |cx: &mut AsyncApp| {
        let mut result = task.await;
        if result.text.contains("answer_dialog") {
            return result;
        }
        let notes: Vec<String> = cx
            .update(|cx| waiting(&call, cx))
            .into_iter()
            .map(|(id, dialog)| format!("A dialog is open in tab [{id}]: {} — answer_dialog accepts or dismisses it.", describe(&dialog)))
            .collect();
        if !notes.is_empty() {
            result.text = format!("{}\n\n{}", result.text, notes.join("\n"));
        }
        result
    })
}

pub(super) fn answer_dialog(call: Call, cx: &mut App) -> Task<ToolResult> {
    let tab = match acting_tab(&call, cx) {
        Ok(tab) => tab,
        Err(error) => return super::super::ready(Err(error)),
    };
    let Some(accept) = call.args.get("accept").and_then(Value::as_bool) else {
        return super::super::ready(Err("Give `accept`: true to accept (OK), false to dismiss (Cancel).".into()));
    };
    let text = call.args.get("text").and_then(Value::as_str).map(str::to_owned);
    let Some((_, window)) = crate::workspace::for_chat(call.chat.as_deref(), cx) else {
        return super::super::ready(Err("No window is open.".into()));
    };
    let before = shown(&tab.pane, cx);
    let tabs_before = web_tab_ids(&call, cx);
    let pane = tab.pane.clone();
    let answered = window
        .update(cx, |_, window, cx| pane.update(cx, |pane, cx| pane.answer_dialog(accept, text.as_deref(), window, cx)))
        .ok()
        .flatten();
    let Some(dialog) = answered else { return super::super::ready(Err(format!("No dialog is waiting in {}.", heading(&tab.id, &before)))) };
    cx.spawn(async move |cx: &mut AsyncApp| {
        let how = match (dialog.kind, accept) {
            (DialogKind::Alert, _) => "Closed".to_owned(),
            (DialogKind::Prompt, true) => format!("Answered “{}” to", text.unwrap_or_else(|| dialog.default_text.clone())),
            (_, true) => "Accepted".to_owned(),
            (_, false) => "Dismissed".to_owned(),
        };
        let after = aftermath(&call, &tab, &before, &tabs_before, cx).await;
        ToolResult::ok(format!("{how} {} in tab [{}]. {after}", describe(&dialog), tab.id))
    })
}

pub(super) fn tool() -> Tool {
    Tool {
        name: "answer_dialog",
        category: Category::Web,
        effect: Effect::Changes,
        description: "Answer the JavaScript dialog (alert, confirm or prompt) a web tab is waiting on, as its buttons would: `accept` true for OK, false for Cancel, with `text` as a prompt's answer. The page is paused until it is answered; other tools say when one is open. The dialog the user sees closes. Answer only as the user asked or clearly expects (a confirm may delete or send something).",
        schema: || {
            (
                json!({ "tab": tab_arg(), "accept": boolean("true: OK (accept); false: Cancel (dismiss)."), "text": string("A prompt's answer (default: its suggested text).") }),
                &["accept"],
            )
        },
        title: |args, now| {
            let accept = args.get("accept").and_then(Value::as_bool).unwrap_or(true);
            format!(
                "{} the page's dialog",
                match (now, accept) {
                    (true, true) => "Accepting",
                    (true, false) => "Dismissing",
                    (false, true) => "Accepted",
                    (false, false) => "Dismissed",
                }
            )
        },
        run: answer_dialog,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn dialogs_read_well() {
        let dialog =
            DialogInfo::for_test(DialogKind::Confirm, "Leave   site?\nChanges you made may not be saved.", "", "https://example.com");
        assert_eq!(describe(&dialog), "a confirm “Leave site? Changes you made may not be saved.” from example.com");
        assert!(acts("press_key") && !acts("page_elements"));
    }
}
