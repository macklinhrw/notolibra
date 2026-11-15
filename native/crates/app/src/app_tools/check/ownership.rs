//! The agent-tools check's tab ownership steps (`tab_control`): two chats
//! on the fake Codex and the user's web tab from the browser steps. An
//! acting tool in the user's tab is refused with the request_tab hint;
//! browse's tab is its chat's (kept in the pane's state) and refused to the
//! other; list_tabs names controllers; request_tab through the fake Codex's
//! `item/tool/call` shows the chat's card and the tab's strip, Allow grants
//! (the same handler the buttons call), Take back revokes, Deny and Stop
//! answer, and Take over makes a chat's tab the user's. Pictures:
//! `native-agent-tools-<tab-owned|tab-request|tab-granted>.png`.

use super::*;
use crate::app_tools::tab_control::{OWNER_KEY, TabControl};

const A: &str = "a9e17001-0000-4000-8000-0000000000a1";
const B: &str = "a9e17001-0000-4000-8000-0000000000b2";

fn line_of(listing: &str, tab: &str) -> String {
    listing.lines().find(|l| l.contains(&format!("[{tab}]"))).unwrap_or_default().to_owned()
}

fn view_of(d: &Driver, tab: &str, cx: &mut AsyncApp) -> Option<EntityId> {
    d.read(cx, |ws, cx| ws.web_tab(Some(tab), cx).ok().map(|t| t.pane.entity_id()))
}

fn codex_log_has_all(texts: &[&str]) -> bool {
    std::fs::read_to_string(scratch_dir().join("codex.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter(|l| l.contains("\"tool-result\""))
        .any(|l| texts.iter().all(|t| l.contains(t)))
}

fn codex_log_has(text: &str) -> bool {
    std::fs::read_to_string(scratch_dir().join("codex.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter(|l| l.contains("\"tool-result\""))
        .any(|l| l.contains(text))
}

/// Chat A asks for `tab` through the fake Codex; the request, once shown.
async fn ask(d: &Driver, hub: &Entity<crate::chat::ChatHub>, tab: &str, reason: &str, turn: &str, cx: &mut AsyncApp) -> Option<u64> {
    let text = format!("TOOL request_tab {}", json!({ "tab": tab, "reason": reason }));
    cx.update(|cx| {
        hub.update(cx, |hub, cx| {
            hub.command(
                Command::Send { thread: A.into(), client_id: format!("{A}-{turn}"), text, context: Vec::new(), workspace: None },
                cx,
            )
        })
    });
    d.until(15_000, cx, |cx| cx.update(|cx| !TabControl::requests_of(A, cx).is_empty())).await?;
    cx.update(|cx| TabControl::requests_of(A, cx).first().map(|r| r.id))
}

/// Chat A hands `tab` over through the fake Codex; the request, once shown.
async fn hand_over(d: &Driver, hub: &Entity<crate::chat::ChatHub>, tab: &str, task: &str, turn: &str, cx: &mut AsyncApp) -> Option<u64> {
    let text = format!("TOOL hand_over_tab {}", json!({ "tab": tab, "task": task }));
    cx.update(|cx| {
        hub.update(cx, |hub, cx| {
            hub.command(
                Command::Send { thread: A.into(), client_id: format!("{A}-{turn}"), text, context: Vec::new(), workspace: None },
                cx,
            )
        })
    });
    d.until(15_000, cx, |cx| cx.update(|cx| !TabControl::requests_of(A, cx).is_empty())).await?;
    cx.update(|cx| TabControl::requests_of(A, cx).first().map(|r| r.id))
}

/// Whether the note in tab `id` has the keyboard.
fn note_focused(d: &Driver, id: &str, cx: &mut AsyncApp) -> bool {
    let Some(view) = d.read(cx, |ws, _| ws.note_view(id)) else { return false };
    d.with_window(cx, |window, cx| view.read(cx).content_focus(cx).is_focused(window)).unwrap_or(false)
}

fn answer(id: u64, allow: bool, cx: &mut AsyncApp) {
    cx.update(|cx| TabControl::entity(cx).update(cx, |control, cx| control.answer(id, allow, cx)));
}

pub(super) async fn steps(d: &mut Driver, vault: &Path, cx: &mut AsyncApp) {
    let Some(hub) = cx.update(|cx| crate::chat::hub(vault, cx)) else {
        d.ok("ownership: the chat hub opens", false, "no hub");
        return;
    };
    for id in [A, B] {
        cx.update(|cx| {
            hub.update(cx, |hub, cx| {
                hub.command(
                    Command::Create {
                        id: id.into(),
                        settings: SettingsPatch { mode: Some(RuntimeMode::AutoAcceptEdits), ..Default::default() },
                    },
                    cx,
                )
            })
        });
    }
    // The user's tab: a web tab no chat opened, the tools page if it shows.
    let user = d.read(cx, |ws, cx| {
        let tabs: Vec<_> =
            ws.tab_infos(cx).into_iter().filter(|t| t.kind == "browser" && t.control.as_ref().is_some_and(|c| c.owner.is_none())).collect();
        tabs.iter().find(|t| t.shows.as_deref().is_some_and(|s| s.contains("tools.html"))).or(tabs.first()).map(|t| t.id.clone())
    });
    let Some(user) = user else {
        d.ok("ownership: the browser steps left a user's web tab", false, "none");
        return;
    };
    d.act(cx, |ws, window, cx| ws.open_chat(A, window, cx));
    d.frames(400, cx).await;

    // The agent's browsing leaves the keyboard where the user is typing.
    let note = d
        .act(cx, |ws, window, cx| {
            ws.open_note(&vault.join("Ideas/Garden.md"), None, crate::host::LinkOptions::default(), None, false, window, cx)
        })
        .flatten();
    d.frames(300, cx).await;
    if let Some(note) = note.clone() {
        d.act(cx, |ws, window, cx| ws.activate(&note, true, window, cx));
    }
    d.frames(150, cx).await;
    let typing_before = note.as_deref().is_some_and(|id| note_focused(d, id, cx));
    let active_before = d.read(cx, |ws, _| ws.active_pane());
    let quiet = call_drawn(d, vault, "browse", json!({ "url": page_url("done.html") }), Some(A), cx).await;
    d.frames(300, cx).await;
    let typing_after = note.as_deref().is_some_and(|id| note_focused(d, id, cx));
    let active_after = d.read(cx, |ws, _| ws.active_pane());
    d.ok(
        "browse opens its tab without taking the keyboard from the note being typed in",
        quiet.success && typing_before && typing_after,
        format!("{typing_before} → {typing_after}; {}", quiet.text.lines().next().unwrap_or_default()),
    );
    d.ok(
        "browse leaves the user's tab active (Macklin, November 1, 2026)",
        active_before.is_some() && active_before == active_after,
        format!("{active_before:?} → {active_after:?}"),
    );
    let quiet_tab = quiet.text.split("tab [").nth(1).and_then(|rest| rest.split(']').next()).map(str::to_owned);
    let (minimized, marked) = d.read(cx, |ws, cx| {
        let id = quiet_tab.as_deref().and_then(|tab| ws.find_tab(tab));
        let group = id.as_ref().and_then(|id| ws.minimized_group_of(id));
        let marked = group.as_ref().is_some_and(|g| ws.minimized_entries(cx).iter().any(|e| &e.id == g && e.agent.is_some()));
        (group.is_some(), marked)
    });
    d.ok(
        "browse's tab opens minimized, listed in Minimized tabs as an agent's",
        minimized && marked,
        format!("minimized {minimized}, marked {marked}"),
    );
    // Real clicks and keys in the agent's tab leave the keyboard with the note too.
    let tab_arg = quiet_tab.clone().unwrap_or_default();
    let _ = call_drawn(d, vault, "browse", json!({ "url": page_url("keys.html"), "tab": tab_arg }), Some(A), cx).await;
    let elements = call_drawn(d, vault, "page_elements", json!({ "tab": tab_arg }), Some(A), cx).await;
    let query = super::element_ref(&elements.text, "“Query”");
    let typed = call_drawn(
        d,
        vault,
        "type_on_page",
        json!({ "tab": tab_arg, "ref": query.unwrap_or(0), "text": "quiet keys", "submit": true }),
        Some(A),
        cx,
    )
    .await;
    let pressed = call_drawn(d, vault, "press_key", json!({ "tab": tab_arg, "key": "Escape" }), Some(A), cx).await;
    d.frames(200, cx).await;
    let still_typing = note.as_deref().is_some_and(|id| note_focused(d, id, cx));
    d.ok(
        "the agent's real typing, Enter and key presses in its tab leave the keyboard with the note",
        typed.success && pressed.success && still_typing,
        format!("{} / {} / {still_typing}", typed.text.lines().next().unwrap_or_default(), pressed.text.lines().next().unwrap_or_default()),
    );

    // Bot checks: one that clears by itself is waited out, one that stays goes to the user.
    let checked =
        call_drawn(d, vault, "browse", json!({ "url": page_url("check.html"), "tab": quiet_tab.clone().unwrap_or_default() }), Some(A), cx)
            .await;
    let stuck =
        call_drawn(d, vault, "browse", json!({ "url": page_url("stuck.html"), "tab": quiet_tab.clone().unwrap_or_default() }), Some(A), cx)
            .await;
    d.ok(
        "a bot check that clears by itself is waited out; one that stays is reported for hand_over_tab",
        checked.text.contains("cleared by itself")
            && checked.text.contains("The real article")
            && stuck.text.contains("didn't clear")
            && stuck.text.contains("hand_over_tab"),
        format!("{} ||| {}", checked.text.chars().take(400).collect::<String>(), stuck.text.chars().take(400).collect::<String>()),
    );

    // Handing the stuck tab to the user: the card and the strip say so, the tab comes on screen, the keyboard stays.
    if let Some(note) = note.clone() {
        d.act(cx, |ws, window, cx| ws.activate(&note, true, window, cx));
    }
    d.frames(150, cx).await;
    let handed = match quiet_tab.as_deref() {
        Some(tab) => hand_over(d, &hub, tab, "Complete the site's check", "hand1", cx).await,
        None => None,
    };
    d.frames(300, cx).await;
    let request = cx.update(|cx| TabControl::requests_of(A, cx)).first().cloned();
    let shown = quiet_tab.as_deref().is_some_and(|tab| d.read(cx, |ws, cx| ws.tab_infos(cx).iter().any(|t| t.id == tab && t.visible)));
    let kept = note.as_deref().is_some_and(|id| note_focused(d, id, cx));
    d.ok(
        "hand_over_tab asks the user to do the step (Done, Skip), brings the tab on screen and leaves the keyboard alone",
        handed.is_some()
            && request
                .as_ref()
                .is_some_and(|r| r.kind == crate::app_tools::tab_control::RequestKind::HandOver && r.reason == "Complete the site's check")
            && shown
            && kept,
        format!("{handed:?} {request:?} shown {shown} kept {kept}"),
    );
    d.shot("hand-over", None, cx).await;
    if let Some(id) = handed {
        answer(id, true, cx);
    }
    let done = d.until(15_000, cx, |_| codex_log_has("Done: the user says they finished")).await.is_some();
    let still_theirs = quiet_tab.as_deref().and_then(|tab| view_of(d, tab, cx)).map(|pane| cx.update(|cx| TabControl::of(pane, cx)));
    d.ok(
        "Done answers the agent and grants nothing new",
        done && still_theirs.as_ref().is_some_and(|c| c.owner.as_deref() == Some(A) && c.granted.is_none()),
        format!("{done} {still_theirs:?}"),
    );
    d.until(10_000, cx, |cx| cx.update(|cx| crate::chat::chat_busy(vault, A, cx) == Some(false))).await;

    // An agent's page it's done with closes by itself; one the user brought on screen stays.
    let spare = call_drawn(d, vault, "browse", json!({ "url": page_url("done.html") }), Some(A), cx).await;
    let spare = spare.text.split("tab [").nth(1).and_then(|rest| rest.split(']').next()).map(str::to_owned);
    d.until(10_000, cx, |cx| cx.update(|cx| crate::chat::chat_busy(vault, A, cx) != Some(true))).await;
    let open = |d: &Driver, tab: &Option<String>, cx: &mut AsyncApp| {
        tab.as_deref().is_some_and(|tab| d.read(cx, |ws, _| ws.find_tab(tab).is_some()))
    };
    let soon = d.act(cx, |ws, window, cx| ws.expire_agent_pages_for_test(std::time::Duration::ZERO, window, cx)).unwrap_or(0);
    let kept_soon = open(d, &spare, cx);
    let later = d
        .act(cx, |ws, window, cx| {
            ws.expire_agent_pages_for_test(crate::workspace::AGENT_PAGE_EXPIRY + std::time::Duration::from_secs(60), window, cx)
        })
        .unwrap_or(0);
    d.frames(60, cx).await;
    let (spare_open, shown_open) = (open(d, &spare, cx), open(d, &quiet_tab, cx));
    d.ok(
        "an agent's minimized page closes 5 minutes after its turn ends; one brought on screen stays",
        spare.is_some() && soon == 0 && kept_soon && later >= 1 && !spare_open && shown_open,
        format!(
            "spare {spare:?}: now {soon} closed (open {kept_soon}), later {later} closed (open {spare_open}); handed-over open {shown_open}"
        ),
    );
    if let Some(tab) = quiet_tab {
        d.act(cx, |ws, window, cx| ws.close(&tab, window, cx));
    }
    if let Some(note) = note {
        d.act(cx, |ws, window, cx| ws.close(&note, window, cx));
    }

    // The user's tab: read freely, act only after asking.
    let click = call_drawn(d, vault, "click_on_page", json!({ "tab": user, "ref": 1 }), Some(A), cx).await;
    let scroll = call_drawn(d, vault, "scroll_page", json!({ "tab": user }), Some(A), cx).await;
    let read = call_drawn(d, vault, "page_links", json!({ "tab": user }), Some(A), cx).await;
    d.ok(
        "an acting tool in the user's tab is refused with the request_tab hint, reading works",
        !click.success
            && click.text.contains("call request_tab")
            && click.text.contains("browse")
            && !scroll.success
            && scroll.text.contains("request_tab")
            && read.success,
        format!("{} / {} / {}", click.text, scroll.text, read.success),
    );

    // A tab browse opened is its chat's.
    let browsed = call_drawn(d, vault, "browse", json!({ "url": page_url("done.html") }), Some(A), cx).await;
    let own = browsed.text.split("tab [").nth(1).and_then(|rest| rest.split(']').next()).map(str::to_owned);
    let Some(own) = own else {
        d.ok("ownership: browse opens chat A's tab", false, &browsed.text);
        return;
    };
    d.frames(300, cx).await;
    let kept = d.read(cx, |ws, _| ws.pane(&own).and_then(|p| p.state.get(OWNER_KEY)).and_then(|v| v.as_str()).map(str::to_owned));
    let scrolled = call_drawn(d, vault, "scroll_page", json!({ "to": "bottom" }), Some(A), cx).await;
    let other = call_drawn(d, vault, "scroll_page", json!({ "tab": own }), Some(B), cx).await;
    d.ok(
        "browse's tab is its chat's (kept in the pane's state): acting tools default to it, another chat is refused",
        kept.as_deref() == Some(A)
            && scrolled.success
            && scrolled.text.contains(&format!("tab [{own}]"))
            && !other.success
            && other.text.contains("another chat")
            && !other.text.contains("request_tab"),
        format!("{kept:?} / {} / {}", scrolled.text, other.text),
    );
    // A tab the page opens from the chat's tab (a link to a new tab) is the chat's too.
    let _ = std::fs::write(
        scratch_dir().join("pages/opener.html"),
        r#"<!doctype html><title>Opener page</title><p><a href="done.html" target="_blank" style="font-size: 28px">Open the done page</a></p>"#,
    );
    let before: Vec<String> = d.read(cx, |ws, _| ws.ordered_panes());
    let _ = call_drawn(d, vault, "browse", json!({ "url": page_url("opener.html"), "tab": own }), Some(A), cx).await;
    let _ = call_drawn(d, vault, "page_elements", json!({ "tab": own }), Some(A), cx).await;
    let clicked = call_drawn(d, vault, "click_on_page", json!({ "tab": own, "ref": 1 }), Some(A), cx).await;
    let new_tab = |cx: &mut AsyncApp| {
        d.read(cx, |ws, cx| ws.tab_infos(cx).into_iter().find(|t| !before.contains(&t.id) && t.kind == "browser").map(|t| t.id))
    };
    d.until(10_000, cx, |cx| new_tab(cx).is_some()).await;
    let opened: Option<String> = new_tab(cx);
    d.frames(300, cx).await;
    let listing = call(vault, "list_tabs", json!({}), Some(A), cx).await.text;
    let inherited = opened.as_ref().is_some_and(|id| {
        line_of(&listing, id).contains("this chat's tab")
            && d.read(cx, |ws, _| ws.pane(id).and_then(|p| p.state.get(OWNER_KEY)).and_then(|v| v.as_str()).map(str::to_owned)).as_deref()
                == Some(A)
    });
    d.ok(
        "a tab the page opens from the chat's own tab (a link to a new tab) is the chat's too",
        clicked.success && inherited,
        format!("{} / {opened:?} / {}", clicked.text, opened.as_ref().map(|id| line_of(&listing, id)).unwrap_or_default()),
    );
    if let Some(opened) = opened {
        d.act(cx, |ws, window, cx| ws.close(&opened, window, cx));
    }
    let (mine, theirs) =
        (call(vault, "list_tabs", json!({}), Some(A), cx).await.text, call(vault, "list_tabs", json!({}), Some(B), cx).await.text);
    d.ok(
        "list_tabs names each web tab's controller",
        line_of(&mine, &own).contains("this chat's tab")
            && line_of(&theirs, &own).contains("'s tab")
            && line_of(&mine, &user).contains("the user's (request_tab"),
        format!("{} | {} | {}", line_of(&mine, &own), line_of(&theirs, &own), line_of(&mine, &user)),
    );
    let at_once = call(vault, "request_tab", json!({ "tab": own, "reason": "Read on" }), Some(A), cx).await;
    let not_theirs = call(vault, "request_tab", json!({ "tab": own, "reason": "Take it" }), Some(B), cx).await;
    d.ok(
        "request_tab grants a chat its own tab at once, and refuses another chat's",
        at_once.success && at_once.text.starts_with("Granted") && !not_theirs.success && not_theirs.text.contains("another chat"),
        format!("{} / {}", at_once.text, not_theirs.text),
    );
    d.shot("tab-owned", None, cx).await;

    // Asking for the user's tab: the card and the strip, then Allow.
    d.act(cx, |ws, window, cx| ws.activate(&user, false, window, cx));
    let asked = ask(d, &hub, &user, "Fill in the search form", "ask1", cx).await;
    d.frames(300, cx).await;
    let pane = view_of(d, &user, cx);
    let strip =
        pane.is_some_and(|pane| cx.update(|cx| TabControl::request_on(pane, cx)).is_some_and(|r| r.reason == "Fill in the search form"));
    let card = d.read(cx, |ws, cx| ws.shows_chat(A, cx));
    d.ok(
        "request_tab waits with a request on the chat's card and the tab's strip",
        asked.is_some() && strip && card,
        format!("{asked:?} strip {strip} card {card}"),
    );
    d.shot("tab-request", None, cx).await;
    let Some(asked) = asked else { return };
    answer(asked, true, cx);
    let granted = d.until(15_000, cx, |_| codex_log_has("Granted: the user let this chat act")).await.is_some();
    let acted = call_drawn(d, vault, "scroll_page", json!({ "tab": user, "to": "top" }), Some(A), cx).await;
    let control = pane.map(|pane| cx.update(|cx| TabControl::of(pane, cx))).unwrap_or_default();
    let listed = call(vault, "list_tabs", json!({}), Some(A), cx).await.text;
    d.ok(
        "Allow grants the user's tab: request_tab answers Granted, acting works, the strip and list_tabs say so",
        granted && acted.success && control.granted.as_deref() == Some(A) && line_of(&listed, &user).contains("granted to this chat"),
        format!("{granted} / {} / {control:?} / {}", acted.text, line_of(&listed, &user)),
    );
    d.until(10_000, cx, |cx| cx.update(|cx| crate::chat::chat_busy(vault, A, cx) == Some(false))).await;
    d.shot("tab-granted", None, cx).await;

    // Take back, Deny, Stop.
    if let Some(pane) = pane {
        cx.update(|cx| TabControl::entity(cx).update(cx, |control, cx| control.take_back(pane, cx)));
    }
    let after = call_drawn(d, vault, "click_on_page", json!({ "tab": user, "ref": 1 }), Some(A), cx).await;
    d.ok("Take back revokes the grant at once", !after.success && after.text.contains("request_tab"), &after.text);
    let denied = match ask(d, &hub, &user, "Read your inbox", "ask2", cx).await {
        Some(id) => {
            answer(id, false, cx);
            d.until(15_000, cx, |_| codex_log_has("Denied: the user declined")).await.is_some()
        }
        None => false,
    };
    let still = pane.map(|pane| cx.update(|cx| TabControl::of(pane, cx))).unwrap_or_default();
    d.ok("Deny answers Denied and grants nothing", denied && still.granted.is_none(), format!("{denied} {still:?}"));
    d.until(10_000, cx, |cx| cx.update(|cx| crate::chat::chat_busy(vault, A, cx) == Some(false))).await;
    let (asked, gone, told) = match ask(d, &hub, &user, "Check the page", "ask3", cx).await {
        Some(_) => {
            cx.update(|cx| hub.update(cx, |hub, cx| hub.command(Command::Interrupt { thread: A.into() }, cx)));
            let gone = cx.update(|cx| TabControl::requests_of(A, cx).is_empty());
            // The runtime cancels the provider's waiting requests on Stop, so
            // the call's own answer may never reach it.
            (
                true,
                gone,
                d.until(15_000, cx, |_| {
                    codex_log_has("stopped this turn") || codex_log_has_all(&["\"request_tab\"", "\"decision\":\"cancel\""])
                })
                .await
                .is_some(),
            )
        }
        None => (false, false, false),
    };
    let results: Vec<String> = std::fs::read_to_string(scratch_dir().join("codex.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter(|l| l.contains("\"tool-result\"") && l.contains("request_tab"))
        .map(|l| l.chars().take(300).collect())
        .collect();
    d.ok(
        "Stop withdraws the chat's request and its call is answered",
        asked && gone && told,
        format!("asked {asked} gone {gone} told {told}; {results:?}"),
    );
    d.until(10_000, cx, |cx| cx.update(|cx| crate::chat::chat_busy(vault, A, cx) == Some(false))).await;

    // Take over: the chat's tab becomes the user's.
    if let Some(pane) = view_of(d, &own, cx) {
        cx.update(|cx| TabControl::entity(cx).update(cx, |control, cx| control.take_over(pane, cx)));
    }
    d.frames(200, cx).await;
    let kept = d.read(cx, |ws, _| ws.pane(&own).is_some_and(|p| p.state.contains_key(OWNER_KEY)));
    let refused = call_drawn(d, vault, "scroll_page", json!({ "tab": own }), Some(A), cx).await;
    d.ok(
        "Take over makes a chat's tab the user's, in its state too",
        !kept && !refused.success && refused.text.contains("request_tab"),
        format!("{kept} / {}", refused.text),
    );
}
