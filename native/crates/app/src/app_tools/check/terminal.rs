//! The agent-tools check's terminal steps (`app_tools::terminal`): the
//! guide and the acting tools' descriptions keep visible terminals to the
//! user's requests; `open_terminal` (with `because`) opens the chat's
//! terminal and runs a command without taking the keyboard from a note;
//! `run_in_terminal` returns an `echo`'s output, finished; a command that
//! outlasts the wait is reported running and `wait_for_terminal` sees it
//! finish; `send_terminal_keys` ctrl-c interrupts `sleep 100`;
//! `read_terminal`'s `from` reads only new lines; the user's terminal is
//! refused with the request_tab hint, `request_tab` (through the fake
//! Codex) and Allow grant it, `close_terminal` still refuses it, Take back
//! revokes; Ask first refuses `run_in_terminal` and `open_terminal`'s
//! command; `close_terminal` closes the chat's own. Pictures:
//! `native-agent-tools-window-terminal-<owned|request|granted>.png`.

use super::*;
use crate::app_tools::tab_control::{OWNER_KEY, TabControl};

/// An Edit vault chat and an Ask first one.
const T: &str = "a9e17001-0000-4000-8000-0000000000c3";
const ASK: &str = "a9e17001-0000-4000-8000-0000000000d4";

fn line_of(listing: &str, tab: &str) -> String {
    listing.lines().find(|l| l.contains(&format!("[{tab}]"))).unwrap_or_default().to_owned()
}

/// The next line's number an answer gives (“read_terminal with `from` N”).
fn next_line(answer: &str) -> Option<u64> {
    answer.split("with `from` ").nth(1)?.split(' ').next()?.parse().ok()
}

fn note_focused(d: &Driver, id: &str, cx: &mut AsyncApp) -> bool {
    let Some(view) = d.read(cx, |ws, _| ws.note_view(id)) else { return false };
    d.with_window(cx, |window, cx| view.read(cx).content_focus(cx).is_focused(window)).unwrap_or(false)
}

fn codex_log_has(text: &str) -> bool {
    std::fs::read_to_string(scratch_dir().join("codex.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter(|l| l.contains("\"tool-result\""))
        .any(|l| l.contains(text))
}

fn view_of(d: &Driver, tab: &str, cx: &mut AsyncApp) -> Option<EntityId> {
    d.read(cx, |ws, _| ws.terminal(tab).map(|t| t.entity_id()))
}

pub(super) async fn steps(d: &mut Driver, vault: &Path, cx: &mut AsyncApp) {
    // Visible terminals only at the user's request, in the guide and the descriptions.
    let guide = super::super::guide(crate::chat::Space::Chat);
    let described = ["open_terminal", "run_in_terminal", "send_terminal_keys", "close_terminal"]
        .iter()
        .all(|name| super::super::find(name).is_some_and(|t| t.description.contains("Only when the user asks")));
    d.ok(
        "the guide and the acting terminal tools keep visible terminals to the user's requests (own shell otherwise)",
        guide.contains("Run commands in your own shell")
            && guide.contains("only when the user asks")
            && guide.contains("never open a visible terminal on your own initiative")
            && described,
        "missing the rule",
    );
    let Some(hub) = cx.update(|cx| crate::chat::hub(vault, cx)) else {
        d.ok("terminal: the chat hub opens", false, "no hub");
        return;
    };
    for (id, mode) in [(T, RuntimeMode::AutoAcceptEdits), (ASK, RuntimeMode::ApprovalRequired)] {
        cx.update(|cx| {
            hub.update(cx, |hub, cx| {
                hub.command(Command::Create { id: id.into(), settings: SettingsPatch { mode: Some(mode), ..Default::default() } }, cx)
            })
        });
    }
    d.act(cx, |ws, window, cx| ws.open_chat(T, window, cx));
    d.frames(300, cx).await;

    // open_terminal with a command, the keyboard left in the note being typed in.
    let note = d
        .act(cx, |ws, window, cx| {
            ws.open_note(&vault.join("Ideas/Seeds.md"), None, crate::host::LinkOptions::default(), None, false, window, cx)
        })
        .flatten();
    d.frames(300, cx).await;
    if let Some(note) = note.clone() {
        d.act(cx, |ws, window, cx| ws.activate(&note, true, window, cx));
    }
    d.frames(150, cx).await;
    let typing_before = note.as_deref().is_some_and(|id| note_focused(d, id, cx));
    let unasked = call(vault, "open_terminal", json!({}), Some(T), cx).await;
    let opened = call_drawn(
        d,
        vault,
        "open_terminal",
        json!({ "because": "start it in a terminal I can see", "command": "echo hello-$((40+2))", "title": "Agent shell" }),
        Some(T),
        cx,
    )
    .await;
    d.frames(300, cx).await;
    let typing_after = note.as_deref().is_some_and(|id| note_focused(d, id, cx));
    let own = opened.text.split("terminal [").nth(1).and_then(|rest| rest.split(']').next()).map(str::to_owned);
    d.ok(
        "open_terminal needs `because`; with it, opens the chat's terminal and runs its command without taking the keyboard from the note",
        !unasked.success
            && unasked.text.contains("because")
            && opened.success
            && opened.text.contains("hello-42")
            && opened.text.contains("Finished")
            && typing_before
            && typing_after,
        format!("{} ||| {} ||| typing {typing_before} → {typing_after}", unasked.text, opened.text),
    );
    let Some(own) = own else { return };
    let state = d.read(cx, |ws, _| {
        ws.pane(&own).map(|p| {
            (
                p.state.get(OWNER_KEY).and_then(|v| v.as_str()).map(str::to_owned),
                p.state.get(crate::app_tools::terminal::BECAUSE_KEY).and_then(|v| v.as_str()).map(str::to_owned),
            )
        })
    });
    let listing = call(vault, "list_tabs", json!({}), Some(T), cx).await.text;
    d.ok(
        "the terminal is the chat's (kept in its state with `because`), and list_tabs says so",
        state
            .as_ref()
            .is_some_and(|(owner, because)| owner.as_deref() == Some(T) && because.as_deref() == Some("start it in a terminal I can see"))
            && line_of(&listing, &own).contains("this chat's tab")
            && line_of(&listing, &own).contains("at its prompt"),
        format!("{state:?} / {}", line_of(&listing, &own)),
    );
    d.shot("terminal-owned", None, cx).await;

    // A command's output, finished.
    let ran = call_drawn(d, vault, "run_in_terminal", json!({ "command": "echo one-$((1+1))" }), Some(T), cx).await;
    d.ok(
        "run_in_terminal returns an echo's output and that it finished",
        ran.success && ran.text.contains("one-2") && ran.text.contains("Finished") && ran.text.contains("untrusted"),
        &ran.text,
    );

    // A command that outlasts the wait, then waiting for it.
    let long =
        call_drawn(d, vault, "run_in_terminal", json!({ "command": "sleep 3; echo done-sleeping", "timeout_s": 1 }), Some(T), cx).await;
    let waited = call_drawn(d, vault, "wait_for_terminal", json!({ "tab": own }), Some(T), cx).await;
    d.ok(
        "a command that outlasts the wait is reported running, and wait_for_terminal sees it finish",
        long.success
            && long.text.contains("`sleep` is still running")
            && waited.success
            && waited.text.contains("Finished")
            && waited.text.contains("done-sleeping"),
        format!("{} ||| {}", long.text, waited.text),
    );
    let text = call_drawn(
        d,
        vault,
        "run_in_terminal",
        json!({ "command": "sleep 1; echo server-ready; sleep 20", "wait_for": "SERVER-READY" }),
        Some(T),
        cx,
    )
    .await;
    d.ok(
        "run_in_terminal's wait_for returns once the text appears, the command left running",
        text.success && text.text.contains("The text appeared") && text.text.contains("still running"),
        &text.text,
    );

    // ctrl-c.
    let busy = call_drawn(d, vault, "run_in_terminal", json!({ "command": "echo again" }), Some(T), cx).await;
    let stopped = call_drawn(d, vault, "send_terminal_keys", json!({ "keys": ["ctrl-c"] }), Some(T), cx).await;
    let sleeper = call_drawn(d, vault, "run_in_terminal", json!({ "command": "sleep 100", "timeout_s": 1 }), Some(T), cx).await;
    let interrupted = call_drawn(d, vault, "send_terminal_keys", json!({ "tab": own, "keys": ["ctrl-c"] }), Some(T), cx).await;
    d.ok(
        "a command typed while one runs is refused; send_terminal_keys ctrl-c interrupts sleep 100 (back at its prompt)",
        !busy.success
            && busy.text.contains("send_terminal_keys")
            && stopped.success
            && sleeper.text.contains("still running")
            && interrupted.success
            && interrupted.text.contains("at its prompt"),
        format!("{} ||| {} ||| {} ||| {}", busy.text, stopped.text, sleeper.text, interrupted.text),
    );

    // read_terminal from a line reads only what came after it.
    let first = call(vault, "read_terminal", json!({ "tab": own }), Some(T), cx).await;
    let from = next_line(&first.text);
    let _ = call_drawn(d, vault, "run_in_terminal", json!({ "command": "echo after-the-marker" }), Some(T), cx).await;
    let next = call(vault, "read_terminal", json!({ "tab": own, "from": from.unwrap_or(1) }), Some(T), cx).await;
    d.ok(
        "read_terminal says what runs and gives line numbers; `from` reads only the new lines",
        first.success
            && first.text.contains("at its prompt")
            && first.text.contains("hello-42")
            && from.is_some()
            && next.success
            && next.text.contains("after-the-marker")
            && !next.text.contains("hello-42"),
        format!("{} ||| {}", first.text, next.text),
    );

    // The user's terminal: refused, asked for, granted, taken back.
    let user = d.act(cx, |ws, window, cx| ws.new_terminal(Some(&own), window, cx));
    d.frames(500, cx).await;
    let Some(user) = user else { return };
    d.until(8_000, cx, |cx| {
        d.read(cx, |ws, cx| ws.terminal(&user).and_then(|t| t.read(cx).terminal().map(|t| t.received() > 0)).unwrap_or(false))
    })
    .await;
    if let Some(note) = note.clone() {
        d.act(cx, |ws, window, cx| ws.activate(&note, true, window, cx));
    }
    let refused = call_drawn(d, vault, "run_in_terminal", json!({ "tab": user, "command": "echo nope" }), Some(T), cx).await;
    let read = call(vault, "read_terminal", json!({ "tab": user }), Some(T), cx).await;
    let listing = call(vault, "list_tabs", json!({}), Some(T), cx).await.text;
    d.ok(
        "run_in_terminal in the user's terminal is refused with the request_tab hint; reading works; list_tabs names it the user's",
        !refused.success
            && refused.text.contains("request_tab")
            && refused.text.contains("open_terminal")
            && read.success
            && line_of(&listing, &user).contains("the user's (request_tab"),
        format!("{} / {} / {}", refused.text, read.success, line_of(&listing, &user)),
    );
    let text = format!("TOOL request_tab {}", json!({ "tab": user, "reason": "Run the tests here" }));
    cx.update(|cx| {
        hub.update(cx, |hub, cx| {
            hub.command(Command::Send { thread: T.into(), client_id: format!("{T}-t1"), text, context: Vec::new(), workspace: None }, cx)
        })
    });
    d.until(15_000, cx, |cx| cx.update(|cx| !TabControl::requests_of(T, cx).is_empty())).await;
    let request = cx.update(|cx| TabControl::requests_of(T, cx)).first().cloned();
    d.act(cx, |ws, window, cx| ws.show_tab_quietly(&user, window, cx));
    d.frames(300, cx).await;
    let pane = view_of(d, &user, cx);
    let strip = pane.is_some_and(|pane| {
        cx.update(|cx| TabControl::request_on(pane, cx)).is_some_and(|r| r.terminal && r.reason == "Run the tests here")
    });
    d.ok(
        "request_tab for the user's terminal waits with the chat's card and the terminal's strip",
        request.as_ref().is_some_and(|r| r.terminal) && strip,
        format!("{request:?} strip {strip}"),
    );
    d.shot("terminal-request", None, cx).await;
    if let Some(request) = request {
        cx.update(|cx| TabControl::entity(cx).update(cx, |control, cx| control.answer(request.id, true, cx)));
    }
    let granted = d.until(15_000, cx, |_| codex_log_has("Granted: the user let this chat act in terminal")).await.is_some();
    d.until(10_000, cx, |cx| cx.update(|cx| crate::chat::chat_busy(vault, T, cx) == Some(false))).await;
    let acted = call_drawn(d, vault, "run_in_terminal", json!({ "tab": user, "command": "echo granted-run" }), Some(T), cx).await;
    let close_users = call(vault, "close_terminal", json!({ "tab": user }), Some(T), cx).await;
    d.ok(
        "Allow grants the user's terminal: run_in_terminal works there; close_terminal still refuses it",
        granted && acted.success && acted.text.contains("granted-run") && !close_users.success && close_users.text.contains("the user's"),
        format!("{granted} / {} / {}", acted.text, close_users.text),
    );
    d.frames(200, cx).await;
    d.shot("terminal-granted", None, cx).await;
    if let Some(pane) = pane {
        cx.update(|cx| TabControl::entity(cx).update(cx, |control, cx| control.take_back(pane, cx)));
    }
    let after = call_drawn(d, vault, "send_terminal_keys", json!({ "tab": user, "keys": ["ctrl-c"] }), Some(T), cx).await;
    d.ok("Take back revokes the terminal's grant at once", !after.success && after.text.contains("request_tab"), &after.text);

    // Ask first.
    let ask_run = call(vault, "run_in_terminal", json!({ "tab": own, "command": "echo hi" }), Some(ASK), cx).await;
    let ask_open = call(vault, "open_terminal", json!({ "because": "the user asked", "command": "echo hi" }), Some(ASK), cx).await;
    d.ok(
        "a chat in Ask first is refused run_in_terminal and open_terminal's command",
        !ask_run.success && ask_run.text.contains("Ask first") && !ask_open.success && ask_open.text.contains("Ask first"),
        format!("{} / {}", ask_run.text, ask_open.text),
    );

    // Closing the chat's own terminal; the user's stays.
    let closed = call_drawn(d, vault, "close_terminal", json!({ "tab": own }), Some(T), cx).await;
    d.frames(200, cx).await;
    let gone = d.read(cx, |ws, _| ws.pane(&own).is_none() && ws.pane(&user).is_some());
    d.ok("close_terminal closes the chat's own terminal", closed.success && gone, &closed.text);
    d.act(cx, |ws, window, cx| ws.close(&user, window, cx));
    if let Some(note) = note {
        d.act(cx, |ws, window, cx| ws.close(&note, window, cx));
    }
}
