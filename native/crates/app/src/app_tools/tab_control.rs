//! The tab-control tools (`request_tab`, `hand_over_tab`…); the model,
//! who may act in which tab, is the Chat applet's (`crate::chat::tab_control`).

use super::{Call, Category, Effect, Tool, ToolResult, string};
use crate::browser_pane::BrowserPane;
pub use crate::chat::tab_control::*;
use gpui_kit::*;
use serde_json::json;
use std::time::Instant;

/// The tab a request is about: a web tab, or a terminal when `tab` names one.
struct Target {
    id: String,
    pane: AnyWeakEntity,
    terminal: bool,
    title: String,
    site: String,
    /// The tab in the answers: tab [id] “title” (address), or terminal [id] “title” (in folder).
    named: String,
}

fn target(call: &Call, cx: &App) -> Result<Target, String> {
    let (workspace, _) = crate::workspace::for_chat(call.chat.as_deref(), cx).ok_or("No window is open.")?;
    let workspace = workspace.read(cx);
    let tab = call.args.text("tab");
    if let Some(name) = tab.as_deref().filter(|tab| workspace.is_terminal_tab(tab))
        && let Ok(terminal) = workspace.terminal_tab(Some(name), cx)
    {
        let cwd = terminal.pane.read(cx).terminal().and_then(|t| t.cwd());
        let folder = cwd.as_deref().map(super::terminal::folder_name).unwrap_or_else(|| "terminal".into());
        // The cards name its folder by its last part.
        let site = cwd
            .as_deref()
            .and_then(|cwd| cwd.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| folder.clone());
        let named = format!("terminal [{}] “{}” (in {folder})", terminal.id, terminal.title);
        return Ok(Target { id: terminal.id, pane: terminal.pane.downgrade().into(), terminal: true, title: terminal.title, site, named });
    }
    let tab = workspace.web_tab(tab.as_deref(), cx)?;
    let (title, url) = {
        let pane = tab.pane.read(cx);
        (pane.title.to_string(), pane.page.lock().unwrap().url.clone())
    };
    let title = if title.is_empty() { "(untitled)".to_owned() } else { title };
    let named = format!("tab [{}] “{title}” ({url})", tab.id);
    Ok(Target { id: tab.id, pane: tab.pane.downgrade().into(), terminal: false, title, site: site(&url), named })
}

fn request_tab(call: Call, cx: &mut App) -> Task<ToolResult> {
    let Some(reason) = call.args.text("reason").map(|r| r.trim().to_owned()).filter(|r| !r.is_empty()) else {
        return super::ready(Err("Give `reason`: one short line the user sees beside Allow and Deny (what you'll do in the tab).".into()));
    };
    let tab = match target(&call, cx) {
        Ok(tab) => tab,
        Err(error) => return super::ready(Err(error)),
    };
    let named = tab.named.clone();
    let Some(chat) = call.chat.clone() else {
        return super::ready(Ok(format!("Granted: the developer screen may act in any tab, {named} included.")));
    };
    let (works, own) = if tab.terminal {
        ("run_in_terminal, send_terminal_keys and close_terminal work in it", "open_terminal opens a terminal of your own")
    } else {
        ("click_on_page, type_on_page, scroll_page and navigate_tab work in it", "browse opens a tab of your own")
    };
    let control = TabControl::of(tab.pane.entity_id(), cx);
    if control.lets(&chat) {
        let whose = if control.owner.is_some() { "is this chat's own tab" } else { "is granted to this chat already" };
        return super::ready(Ok(format!("Granted: {named} {whose}; {works}.")));
    }
    if let Some(owner) = &control.owner {
        let other = chat_title(Some(&call.vault), owner, cx);
        return super::ready(Err(format!("{named} belongs to another chat (“{other}”); don't act in it. {}.", capitalized(own))));
    }
    let control_entity = TabControl::entity(cx);
    let request = TabRequest {
        id: 0,
        kind: RequestKind::Use,
        chat: chat.clone(),
        chat_title: chat_title(Some(&call.vault), &chat, cx),
        pane: tab.pane.clone(),
        terminal: tab.terminal,
        title: tab.title.clone(),
        site: tab.site.clone(),
        reason,
        answer: None,
    };
    let (id, mut answer) = control_entity.update(cx, |control, cx| control.ask(request, cx));
    let pane = tab.pane;
    let vault = call.vault.clone();
    let instead = if tab.terminal {
        "read it with read_terminal, open your own with open_terminal"
    } else {
        "read it, open your own tab with browse"
    };
    cx.spawn(async move |cx: &mut AsyncApp| {
        let started = Instant::now();
        loop {
            match answer.try_recv() {
                Ok(Some(Answer::Allowed)) => return ToolResult::ok(format!("Granted: the user let this chat act in {named}; {works}. Do only what you said; they can take the tab back at any time.")),
                Ok(Some(Answer::Denied)) => return ToolResult::ok(format!("Denied: the user declined to let this chat act in {named}. Don't act in it; {instead}, or ask the user in your reply.")),
                Ok(Some(Answer::Replaced)) | Err(_) => return ToolResult::failed(format!("The request for {named} was replaced by a newer one from this chat.")),
                Ok(Some(Answer::Stopped)) => return ToolResult::failed("The user stopped this turn before answering; don't act in the tab.".to_owned()),
                Ok(None) => {}
            }
            let (open, busy) = cx.update(|cx| (pane.upgrade().is_some(), crate::chat::chat_busy(&vault, &chat, cx)));
            let ended = if !open {
                Some(format!("{named} was closed before the user answered."))
            } else if busy == Some(false) {
                Some("The turn ended before the user answered.".into())
            } else if started.elapsed() > WAIT_LIMIT {
                Some(format!("The user didn't answer within {} minutes; ask them in your reply instead.", WAIT_LIMIT.as_secs() / 60))
            } else {
                None
            };
            if let Some(ended) = ended {
                cx.update(|cx| control_entity.update(cx, |control, cx| control.withdraw(id, cx)));
                return ToolResult::failed(ended);
            }
            cx.background_executor().timer(POLL).await;
        }
    })
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

fn hand_over_tab(call: Call, cx: &mut App) -> Task<ToolResult> {
    let Some(task) = call.args.text("task").map(|r| r.trim().to_owned()).filter(|r| !r.is_empty()) else {
        return super::ready(
            Err("Give `task`: one short line telling the user what to do in the tab (\"Sign in to example.com\").".into()),
        );
    };
    let tab = match target(&call, cx) {
        Ok(tab) => tab,
        Err(error) => return super::ready(Err(error)),
    };
    let named = tab.named.clone();
    let Some(chat) = call.chat.clone() else {
        return super::ready(Err(format!("The developer screen has no user to hand {named} to.")));
    };
    // The tab comes on screen for the user; the keyboard stays where they are.
    if let Some((workspace, window)) = crate::workspace::for_chat(call.chat.as_deref(), cx) {
        let _ = window.update(cx, |_, window, cx| workspace.update(cx, |workspace, cx| workspace.show_tab_quietly(&tab.id, window, cx)));
    }
    let control_entity = TabControl::entity(cx);
    let request = TabRequest {
        id: 0,
        kind: RequestKind::HandOver,
        chat: chat.clone(),
        chat_title: chat_title(Some(&call.vault), &chat, cx),
        pane: tab.pane.clone(),
        terminal: tab.terminal,
        title: tab.title.clone(),
        site: tab.site.clone(),
        reason: task.clone(),
        answer: None,
    };
    let (id, mut answer) = control_entity.update(cx, |control, cx| control.ask(request, cx));
    let pane = tab.pane;
    let terminal = tab.terminal;
    let vault = call.vault.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let started = Instant::now();
        loop {
            match answer.try_recv() {
                Ok(Some(Answer::Allowed)) => {
                    if terminal {
                        return ToolResult::ok(format!("Done: the user says they finished “{task}” in {named}. Read it again with read_terminal before going on."));
                    }
                    let now = cx.update(|cx| pane.upgrade().and_then(|pane| pane.downcast::<BrowserPane>().ok()).map(|pane| {
                        let pane = pane.read(cx);
                        let state = pane.page.lock().unwrap();
                        format!("“{}” ({})", state.title, state.url)
                    }));
                    let now = now.map(|now| format!(" The tab now shows {now}.")).unwrap_or_default();
                    return ToolResult::ok(format!("Done: the user says they finished “{task}” in {named}.{now} Read the page again before going on."));
                }
                Ok(Some(Answer::Denied)) => return ToolResult::ok(format!("Skipped: the user didn't do “{task}” in {named}. Don't try to do it yourself; carry on without it or tell them what's blocked.")),
                Ok(Some(Answer::Replaced)) | Err(_) => return ToolResult::failed(format!("The hand-over of {named} was replaced by a newer request from this chat.")),
                Ok(Some(Answer::Stopped)) => return ToolResult::failed("The user stopped this turn before finishing.".to_owned()),
                Ok(None) => {}
            }
            let (open, busy) = cx.update(|cx| (pane.upgrade().is_some(), crate::chat::chat_busy(&vault, &chat, cx)));
            let ended = if !open {
                Some(format!("{named} was closed before the user finished."))
            } else if busy == Some(false) {
                Some("The turn ended before the user finished.".into())
            } else if started.elapsed() > WAIT_LIMIT {
                Some(format!("The user didn't finish within {} minutes; ask them in your reply instead.", WAIT_LIMIT.as_secs() / 60))
            } else {
                None
            };
            if let Some(ended) = ended {
                cx.update(|cx| control_entity.update(cx, |control, cx| control.withdraw(id, cx)));
                return ToolResult::failed(ended);
            }
            cx.background_executor().timer(POLL).await;
        }
    })
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "hand_over_tab",
            category: Category::Web,
            effect: Effect::Shows,
            description: "Hand a web tab or a terminal to the user for a step that is theirs to do: a CAPTCHA or bot check that didn't clear, signing in, a two-factor code, a password or passphrase prompt in a terminal (sudo, ssh, gh auth), or anything that pays, sends money or agrees to terms. `task` (one short line) is shown with Done and Skip, in the chat and on the tab, which comes on screen; the call waits while your turn runs and returns Done (read the page or terminal again, it has changed) or Skipped. Never try to solve these steps yourself or ask for passwords or codes in the chat.",
            schema: || {
                (
                    json!({
                        "tab": string("The web tab or terminal: its id from list_tabs, or the address a web tab shows. Default: the focused web tab, else the one viewed last."),
                        "task": string("One short line: what the user should do in the tab (\"Sign in to example.com\", \"Complete the site's check\")."),
                    }),
                    &["task"],
                )
            },
            title: |_, now| (if now { "Waiting for you in a tab" } else { "Handed a tab to you" }).to_owned(),
            run: hand_over_tab,
        },
        Tool {
            name: "request_tab",
            category: Category::Web,
            effect: Effect::Shows,
            description: "Ask the user to let this chat act in one of their web tabs or terminals: click_on_page, type_on_page, scroll_page and navigate_tab work only in web tabs this chat opened with browse or was granted, and run_in_terminal, send_terminal_keys and close_terminal only in terminals it opened with open_terminal or was granted. Reading tools work on every tab without asking. `reason` (one short line, what you'll do) is shown to the user with Allow and Deny, in the chat and on the tab; the call waits for their answer while your turn runs and returns Granted or Denied. A grant lasts until the user takes the tab back. Never ask for another chat's tab, and ask for a terminal only when the user wants you to use it.",
            schema: || {
                (
                    json!({
                        "tab": string("The web tab or terminal: its id from list_tabs, or the address a web tab shows. Default: the focused web tab, else the one viewed last."),
                        "reason": string("One short line the user sees: what you will do in the tab (\"Fill in the shipping form\")."),
                    }),
                    &["reason"],
                )
            },
            title: |_, now| (if now { "Asking to use a tab" } else { "Asked to use a tab" }).to_owned(),
            run: request_tab,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn name(chat: &str) -> String {
        format!("Chat {chat}")
    }

    #[test]
    fn chats_act_only_in_their_tabs() {
        let user = Control::default();
        let own = Control { owner: Some("a".into()), granted: None };
        let granted = Control { owner: None, granted: Some("a".into()) };
        assert!(!user.lets("a") && own.lets("a") && !own.lets("b") && granted.lets("a") && !granted.lets("b"));
        let refused = refusal(&user, "a", "t1", "Mail", name).unwrap();
        assert!(refused.contains("request_tab") && refused.contains("browse"), "{refused}");
        let other = refusal(&own, "b", "t1", "Mail", name).unwrap();
        assert!(other.contains("another chat") && other.contains("Chat a") && !other.contains("request_tab"), "{other}");
        assert!(refusal(&own, "a", "t1", "Mail", name).is_none() && refusal(&granted, "a", "t1", "Mail", name).is_none());
    }

    #[test]
    fn list_tabs_names_the_controller() {
        let own = Control { owner: Some("a".into()), granted: None };
        let granted = Control { owner: None, granted: Some("a".into()) };
        assert_eq!(own.describe(Some("a"), name), "this chat's tab (you may act in it)");
        assert_eq!(own.describe(Some("b"), name), "chat “Chat a”'s tab");
        assert!(granted.describe(Some("a"), name).contains("granted to this chat"));
        assert!(granted.describe(Some("b"), name).contains("granted to chat “Chat a”"));
        assert!(Control::default().describe(Some("a"), name).contains("request_tab"));
        assert_eq!(Control::default().describe(None, name), "the user's");
    }
}
