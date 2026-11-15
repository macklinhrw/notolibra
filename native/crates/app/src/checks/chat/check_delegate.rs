//! Chats agents start (`NOTOLIBRA_CHAT_TEST=delegate`; docs/native-chat.md,
//! October 28, 2026), with the fake Codex calling the tools from its prompts
//! (`TOOL start_chat {…}`) and the rest called through the app tools' host
//! as a chat's session calls them:
//!
//! - start_chat in the background: a listed chat linked to its parent, with
//!   its prompt and the parent's preface, a record in the parent's details
//!   card; its end wakes the parent with its reply (a turn of the parent);
//! - permissions never above the caller's; a chat two levels down can't
//!   start more; read_chat, search_chats, wait_for_chat (status and a wait
//!   that times out, then wakes), send_to_chat to a started chat (no ask)
//!   and to another chat (the user's Allow / Deny card); stop_chat;
//! - an approval in a started chat shows as Needs your approval on the
//!   parent's record and ends a wait.
//!
//! Pictures: `native-chat-delegate-<details|ask|list|child>.png`.

use crate::app_tools::{Args, Call, ToolResult};
use crate::checks::chat::check::*;
#[allow(unused_imports)]
use chat_model::Role;
use chat_model::delegation;
#[allow(unused_imports)]
use gpui_kit::*;

async fn tool(r: &Run, chat: Option<&str>, name: &str, args: serde_json::Value, cx: &mut AsyncApp) -> ToolResult {
    let call = Call { name: name.into(), args: Args::from_value(&args), vault: r.vault.clone(), chat: chat.map(str::to_owned) };
    let task = cx.update(|cx| crate::app_tools::host::run(call, cx));
    task.await
}

fn id_in(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.strip_prefix("chat: ")).map(str::to_owned)
}

fn state<R>(pane: &Entity<ChatPane>, id: &str, cx: &mut AsyncApp, f: impl FnOnce(&chat_model::ThreadState) -> R) -> Option<R> {
    cx.update(|cx| pane.read(cx).hub().read(cx).service.engine().thread(id).map(f))
}

fn agent(pane: &Entity<ChatPane>, parent: &str, child: &str, cx: &mut AsyncApp) -> Option<Subagent> {
    state(pane, parent, cx, |t| t.record.meta.subagents.iter().find(|a| a.child.as_deref() == Some(child)).cloned()).flatten()
}

fn summary(pane: &Entity<ChatPane>, id: &str, cx: &mut AsyncApp) -> Option<ThreadSummary> {
    cx.update(|cx| pane.read(cx).hub().read(cx).service.summaries().into_iter().find(|s| s.id == id))
}

pub async fn delegate_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let pane2 = pane.clone();
    r.d.with_window(cx, |window, cx| pane2.update(cx, |pane, cx| pane.new_chat(window, cx)));
    r.d.frames(150, cx).await;

    // ---- the fake agent starts a chat in the background ----
    r.send(pane, r#"Research this for me. TOOL start_chat {"prompt":"Hello child, find the beds","title":"Bed research"}"#, cx).await;
    let replied = r.idle_with(pane, 1, 8000, cx).await;
    let Some(parent) = r.record(pane, cx) else {
        r.d.ok("the parent chat is sent", false, "no chat");
        return;
    };
    let parent_id = parent.meta.id.clone();
    let started = replied;
    let child = parent.meta.subagents.iter().find(|a| a.is_chat()).and_then(|a| a.child.clone()).unwrap_or_default();
    let listed = summary(pane, &child, cx);
    r.d.ok(
        "start_chat from the agent makes a listed chat linked to its parent, with the parent's record",
        started
            && !child.is_empty()
            && listed.as_ref().is_some_and(|s| {
                s.title == "Bed research"
                    && s.parent.is_none()
                    && s.origin.as_ref().and_then(|o| o.parent.as_deref()) == Some(parent_id.as_str())
            }),
        format!("{child} {listed:?}"),
    );
    let first = state(pane, &child, cx, |t| t.record.messages.first().map(|m| m.text.clone())).flatten().unwrap_or_default();
    r.d.ok(
        "the started chat gets the prompt after the parent's preface",
        first.starts_with("(Started by the chat") && first.ends_with("Hello child, find the beds"),
        &first,
    );
    let linked = agent(pane, &parent_id, &child, cx).is_some_and(|a| a.tool_use.is_some() && a.background);
    r.d.ok(
        "its record sits on the start_chat call in the parent's work log",
        linked,
        format!("{:?}", agent(pane, &parent_id, &child, cx).map(|a| a.tool_use)),
    );
    // Its end wakes the parent: a notice and a reply to it.
    let woke =
        r.d.until(10_000, cx, |cx| {
            state(pane, &parent_id, cx, |t| {
                let at = t.record.messages.iter().position(|m| m.id.starts_with(&format!("wake:{child}:")));
                at.is_some_and(|at| t.record.messages[at..].iter().any(|m| m.role == Role::Assistant)) && !t.record.meta.status.busy()
            })
            .unwrap_or(false)
        })
        .await
        .is_some();
    let wake = state(pane, &parent_id, cx, |t| t.record.messages.iter().find(|m| m.id.starts_with("wake:")).map(|m| m.text.clone()))
        .flatten()
        .unwrap_or_default();
    let done = agent(pane, &parent_id, &child, cx).map(|a| (a.status, a.result.clone()));
    r.d.ok(
        "its end wakes the idle parent with its final reply, once, and its record says Done",
        woke && wake.contains("“Bed research”")
            && wake.contains("[completed]:\n")
            && wake.contains("Received")
            && done.as_ref().is_some_and(|(s, res)| *s == SubagentStatus::Completed && res.is_some()),
        format!("{wake:?} {done:?}"),
    );
    let once = state(pane, &parent_id, cx, |t| t.record.messages.iter().filter(|m| m.id.starts_with("wake:")).count()).unwrap_or(0);
    r.d.ok("one wake for one end", once == 1, once);
    // The details card shows the chat among the parent's agents.
    pane.update(cx, |pane, cx| {
        if !pane.details_open() {
            pane.toggle_details(cx);
        }
    });
    r.d.frames(300, cx).await;
    r.d.shot("delegate-details-done", r.bounds(pane, cx), cx).await;

    // ---- permissions, depth, reading, searching, waiting ----
    let mode = state(pane, &parent_id, cx, |t| t.record.meta.settings.mode).unwrap_or_default();
    let above = tool(r, Some(&parent_id), "start_chat", json!({ "prompt": "x", "permissions": "full-access" }), cx).await;
    r.d.ok(
        "permissions above the caller's are refused",
        mode != RuntimeMode::FullAccess && !above.success && above.text.contains("broader than this chat's"),
        format!("{mode:?} {}", above.text),
    );
    let child_mode = state(pane, &child, cx, |t| t.record.meta.settings.mode);
    r.d.ok(
        "a started chat's permissions are no broader than its parent's",
        child_mode.is_some_and(|m| RuntimeMode::ALL.iter().position(|x| *x == m) <= RuntimeMode::ALL.iter().position(|x| *x == mode)),
        format!("{child_mode:?} ≤ {mode:?}"),
    );
    let grand = tool(r, Some(&child), "start_chat", json!({ "prompt": "Hello grandchild" }), cx).await;
    let grand_id = id_in(&grand.text).unwrap_or_default();
    let deeper = tool(r, Some(&grand_id), "start_chat", json!({ "prompt": "Hello great-grandchild" }), cx).await;
    r.d.ok(
        "a started chat may start one more level, and no further",
        grand.success && !grand_id.is_empty() && !deeper.success && deeper.text.contains("can't start more"),
        format!("{} / {}", grand.text.lines().next().unwrap_or(""), deeper.text),
    );
    let read = tool(r, Some(&parent_id), "read_chat", json!({ "chat": child, "limit": 5 }), cx).await;
    r.d.ok(
        "read_chat gives its status, origin and messages, bounded",
        read.success
            && read.text.contains("status: completed")
            && read.text.contains("started by the chat")
            && read.text.contains("[1] You")
            && read.text.contains("[2] Codex"),
        read.text.chars().take(400).collect::<String>(),
    );
    // The index sees the started chat (it gets changes within half a second).
    r.d.frames(700, cx).await;
    let found = tool(r, Some(&parent_id), "search_chats", json!({ "query": "find the beds" }), cx).await;
    r.d.ok(
        "search_chats finds it by its messages, through the list's index",
        found.success && found.text.contains(&format!("chat {child}")),
        found.text.chars().take(300).collect::<String>(),
    );
    let status = tool(r, Some(&parent_id), "wait_for_chat", json!({ "chat": child, "timeout_ms": 0 }), cx).await;
    r.d.ok(
        "wait_for_chat with no wait gives its status and final reply",
        status.success && status.text.contains("status: completed") && status.text.contains("final reply:"),
        status.text.lines().take(5).collect::<Vec<_>>().join(" | "),
    );

    // ---- a waited chat that times out, then wakes ----
    // PAUSE: the fake waits 1.5 s (the parent's own turn too, which then ends).
    r.send(pane, r#"TOOL start_chat {"prompt":"PAUSE then answer","title":"Slow one","background":false,"timeout_ms":400}"#, cx).await;
    let find_slow = |cx: &mut AsyncApp| {
        state(pane, &parent_id, cx, |t| t.record.meta.subagents.iter().find(|a| a.title == "Slow one").and_then(|a| a.child.clone()))
            .flatten()
    };
    r.d.until(8000, cx, |cx| find_slow(cx).is_some()).await;
    let slow_id = find_slow(cx).unwrap_or_default();
    let upgraded =
        r.d.until(4000, cx, |cx| state(pane, &slow_id, cx, |t| t.record.meta.delegated_from().is_some_and(|d| d.wake)).unwrap_or(false))
            .await
            .is_some();
    let woke =
        r.d.until(10_000, cx, |cx| {
            state(pane, &parent_id, cx, |t| t.record.messages.iter().any(|m| m.id.starts_with(&format!("wake:{slow_id}:"))))
                .unwrap_or(false)
        })
        .await
        .is_some();
    let log = std::fs::read_to_string(&r.log).unwrap_or_default();
    let timed_out = log.lines().any(|l| l.contains("tool-result") && l.contains("start_chat") && l.contains("Still working after"));
    r.d.ok(
        "a wait that times out leaves the chat running, and its later end wakes the parent",
        timed_out && upgraded && woke,
        format!("timed out {timed_out}, upgraded {upgraded}, woke {woke}"),
    );
    r.d.until(10_000, cx, |cx| state(pane, &parent_id, cx, |t| !t.record.meta.status.busy()).unwrap_or(false)).await;
    // stop_chat: the chat stops, its record says Stopped, nobody is woken.
    let slow = tool(r, Some(&parent_id), "start_chat", json!({ "prompt": "SLOW and thorough", "title": "Runs long" }), cx).await;
    let slow_id = id_in(&slow.text).unwrap_or_default();
    r.d.until(5000, cx, |cx| state(pane, &slow_id, cx, |t| t.record.messages.iter().any(|m| m.role == Role::Assistant)).unwrap_or(false))
        .await;
    // The details card while it works: the running chat in Lineage, its time, its provider's mark.
    r.d.frames(400, cx).await;
    r.d.shot("delegate-details", r.bounds(pane, cx), cx).await;
    let stopped = tool(r, Some(&parent_id), "stop_chat", json!({ "chat": slow_id }), cx).await;
    let quiet = r.d.until(5000, cx, |cx| state(pane, &slow_id, cx, |t| !t.record.meta.status.busy()).unwrap_or(false)).await.is_some();
    r.d.frames(500, cx).await;
    let record = agent(pane, &parent_id, &slow_id, cx).map(|a| a.status);
    let woken =
        state(pane, &parent_id, cx, |t| t.record.messages.iter().any(|m| m.id.starts_with(&format!("wake:{slow_id}")))).unwrap_or(true);
    r.d.ok(
        "stop_chat stops a chat it started, and its end wakes nobody",
        stopped.success && quiet && record == Some(SubagentStatus::Stopped) && !woken,
        format!("{} {record:?} woken {woken}", stopped.text),
    );

    // ---- an approval in a started chat ----
    let asking = tool(
        r,
        Some(&parent_id),
        "start_chat",
        json!({ "prompt": "RUN COMMAND please", "title": "Needs a yes", "background": false, "timeout_ms": 8000 }),
        cx,
    )
    .await;
    let asking_id = id_in(&asking.text)
        .or_else(|| {
            state(pane, &parent_id, cx, |t| t.record.meta.subagents.iter().find(|a| a.title == "Needs a yes").and_then(|a| a.child.clone()))
                .flatten()
        })
        .unwrap_or_default();
    let waiting = agent(pane, &parent_id, &asking_id, cx).map(|a| (a.status, a.progress));
    let flagged = summary(pane, &asking_id, cx).is_some_and(|s| s.waiting);
    r.d.ok(
        "an approval in a started chat ends the wait, shows on the parent's record and in the list's Approval",
        asking.success
            && asking.text.contains("waiting for the user's approval")
            && waiting == Some((SubagentStatus::Waiting, Some("Needs your approval".into())))
            && flagged,
        format!("{} {waiting:?} {flagged}", asking.text.lines().last().unwrap_or("")),
    );
    pane.update(cx, |pane, cx| pane.open_related(&asking_id, cx));
    r.d.frames(300, cx).await;
    r.d.shot("delegate-child", r.bounds(pane, cx), cx).await;
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    hub.update(cx, |hub, cx| hub.command(Command::Interrupt { thread: asking_id.clone() }, cx));

    // ---- send_to_chat: free for its own chats, the user's Allow for others ----
    pane.update(cx, |pane, cx| pane.open_related(&parent_id, cx));
    r.d.frames(200, cx).await;
    let sent = tool(r, Some(&parent_id), "send_to_chat", json!({ "chat": child, "message": "One more thing" }), cx).await;
    let followed =
        r.d.until(8000, cx, |cx| {
            state(pane, &child, cx, |t| t.record.messages.iter().any(|m| m.text == "One more thing") && !t.record.meta.status.busy())
                .unwrap_or(false)
        })
        .await
        .is_some();
    r.d.ok("send_to_chat reaches a chat it started at once", sent.success && sent.text.contains("started a reply") && followed, &sent.text);
    // Another chat (the stored "Rich reply", Ask first like the parent): the parent's pane shows the ask.
    let other = "41c40000-0000-4000-8000-000000000001".to_owned();
    let call = Call {
        name: "send_to_chat".into(),
        args: Args::from_value(&json!({ "chat": other, "message": "Hello from another chat" })),
        vault: r.vault.clone(),
        chat: Some(parent_id.clone()),
    };
    let pending = cx.update(|cx| crate::app_tools::host::run(call, cx));
    crate::chat::pane::probe::forget_probes();
    r.d.frames(300, cx).await;
    let asked = cx.update(|cx| crate::app_tools::chats::ChatAsks::of(&parent_id, cx)).is_some();
    r.d.shot("delegate-ask", r.bounds(pane, cx), cx).await;
    let allow = crate::chat::pane::probe::probed("chat-ask-allow");
    if let Some(at) = allow {
        crate::checks::chat::check::keys::click(r, at.center(), cx).await;
    }
    let answered = pending.await;
    let delivered =
        r.d.until(8000, cx, |cx| {
            state(pane, &other, cx, |t| t.record.messages.iter().any(|m| m.text == "Hello from another chat")).unwrap_or(false)
        })
        .await
        .is_some();
    r.d.ok(
        "send_to_chat to a chat it didn't start asks the user first; Allow sends it",
        asked && allow.is_some() && answered.success && delivered,
        &answered.text,
    );
    // The grandchild is the child's, not the parent's: asked again, denied.
    let call = Call {
        name: "send_to_chat".into(),
        args: Args::from_value(&json!({ "chat": grand_id, "message": "Not allowed" })),
        vault: r.vault.clone(),
        chat: Some(parent_id.clone()),
    };
    let pending = cx.update(|cx| crate::app_tools::host::run(call, cx));
    crate::chat::pane::probe::forget_probes();
    r.d.frames(300, cx).await;
    if let Some(at) = crate::chat::pane::probe::probed("chat-ask-deny") {
        crate::checks::chat::check::keys::click(r, at.center(), cx).await;
    }
    let denied = pending.await;
    r.d.ok("Deny refuses it, and the agent is told", !denied.success && denied.text.contains("declined"), &denied.text);

    // ---- the list marks the started chat ----
    if !cx.update(|cx| pane.read(cx).chat_list_shown()) {
        pane.update(cx, |pane, cx| pane.toggle_chat_list(cx));
    }
    r.d.frames(400, cx).await;
    r.d.shot("delegate-list", r.bounds(pane, cx), cx).await;
    let marked = summary(pane, &child, cx).and_then(|s| s.origin).and_then(|o| o.parent) == Some(parent_id.clone());
    r.d.ok("the list's summary of a started chat names its parent", marked, "");
    let _ = delegation::MAX_DEPTH;
}
