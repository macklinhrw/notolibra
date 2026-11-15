//! Proposed task changes in chat (`NOTOLIBRA_CHAT_TEST=proposals`;
//! docs/tasks.md → Redesign D), with the fake Codex calling the real Tasks
//! tools (`TOOL name {json}`): the schedule changes are proposed, nothing in
//! the notes or the ledger changes, and the turn shows one Proposed changes
//! card after its steps; a row left out and Apply apply the rest as one
//! step; the card then says what became of it; and the next message tells
//! the agent in its `<workspace_state>`. Pictures:
//! `native-chat-proposal*.png`.

use crate::checks::chat::check::*;
#[allow(unused_imports)]
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;

fn tool_json(name: &str, args: serde_json::Value) -> String {
    format!("TOOL {name} {args}")
}

pub async fn proposal_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    r.d.act(cx, |ws, window, cx| ws.maximize_active(true, window, cx));
    r.d.frames(400, cx).await;
    let today = crate::organize::clock::today();
    let routines = format!(
        "- [ ] Interview prep 2 #interview ⏰ 15:20 ⏱ 1h 🔁 every day 📅 {today} 🆔 rtiv2\n- [ ] Interview prep 3 #interview ⏰ 16:20 ⏱ 1h 🔁 every day 📅 {today} 🆔 rtiv3\n- [ ] Work block 5 #work ⏰ 21:00 ⏱ 1h 🔁 every day 📅 {today} 🆔 rtwk5\n"
    );
    let _ = std::fs::create_dir_all(r.vault.join("Tasks"));
    let _ = std::fs::write(r.vault.join("Tasks/Weekdays.md"), &routines);
    let organize = cx.update(crate::organize::service::Organize::get);
    let indexed = r.d.until(8000, cx, |cx| cx.update(|cx| organize.read(cx).index.by_id.contains_key("rtwk5"))).await.is_some();
    r.d.ok("the routines are read", indexed, "not indexed");
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    let chat = "c4a1e5a1-0000-4000-8000-0000000000p1".replace('p', "a");
    cx.update(|cx| {
        hub.update(cx, |hub, cx| {
            hub.command(
                Command::Create { id: chat.clone(), settings: SettingsPatch { provider: Some(ProviderId::Codex), ..Default::default() } },
                cx,
            )
        })
    });
    pane.update(cx, |pane, cx| pane.open_thread(Some(chat.clone()), cx));
    let prompt = [
        tool_json("task_move_occurrence", json!({ "id": "rtiv2", "date": today, "time": "15:20", "duration": 90, "rule": "Sleep anchor" })),
        tool_json("task_move_occurrence", json!({ "id": "rtiv3", "date": today, "time": "16:50", "duration": 30 })),
        tool_json("task_add", json!({ "title": "Interview prep 3 (rest)", "date": today, "time": "21:00", "duration": 30, "project": "Interview prep" })),
        tool_json("task_move_occurrence", json!({ "id": "rtwk5", "date": today, "time": "21:30", "duration": 30 })),
        "REPLY WITH I've proposed four changes: this block runs to 4:50, the rest of prep moves into tonight, and wind-down stays at 10:00. Nothing has changed yet.".to_owned(),
    ]
    .join(" ");
    cx.update(|cx| {
        hub.update(cx, |hub, cx| {
            hub.command(
                Command::Send { thread: chat.clone(), client_id: format!("{chat}-u1"), text: prompt, context: Vec::new(), workspace: None },
                cx,
            )
        })
    });
    let idle =
        r.d.until(40_000, cx, |cx| {
            r.record(pane, cx).is_some_and(|t| {
                !t.meta.status.busy()
                    && t.activities.len() >= 4
                    && t.messages.iter().any(|m| m.role == Role::Assistant && m.text.contains("Nothing has changed"))
            })
        })
        .await
        .is_some();
    let record = r.record(pane, cx);
    let outputs: Vec<String> =
        record.as_ref().map(|t| t.activities.iter().map(|a| a.output.clone().unwrap_or_default()).collect()).unwrap_or_default();
    let ids: Vec<Option<&str>> = outputs.iter().map(|o| chat_model::proposals::proposal_id(o)).collect();
    r.d.ok(
        "the four schedule changes are proposed into one proposal",
        idle && outputs.len() >= 4
            && outputs.iter().all(|o| o.starts_with("Proposed, not applied"))
            && ids.iter().all(|id| id.is_some() && *id == ids[0]),
        format!("{outputs:?}"),
    );
    let unchanged = cx.update(|cx| {
        organize.update(cx, |o, _| {
            ["rtiv2", "rtiv3", "rtwk5"].iter().all(|id| organize::ledger::Ledger::exception(o.ledger().as_ref(), id, &today).is_none())
        })
    });
    r.d.ok(
        "nothing changes until the user applies it",
        unchanged
            && std::fs::read_to_string(r.vault.join("Tasks/Weekdays.md")).unwrap_or_default() == routines
            && !r.vault.join("Tasks/Interview prep.md").exists(),
        "changed",
    );
    r.d.frames(600, cx).await;
    let kinds = cx.update(|cx| pane.read(cx).row_kinds());
    let id = ids.first().copied().flatten().unwrap_or_default().to_owned();
    let card = kinds.iter().filter(|k| **k == format!("proposal:{id}")).count();
    let reply = kinds.iter().rposition(|k| k == "assistant");
    let at = kinds.iter().position(|k| *k == format!("proposal:{id}"));
    r.d.ok("the turn shows one Proposed changes card, above the reply", card == 1 && at.is_some() && at < reply, format!("{kinds:?}"));
    let cards = cx.update(|cx| pane.read(cx).proposal_cards_for_test(cx));
    r.d.ok(
        "the card has the numbered rows, all checked",
        cards.first().is_some_and(|(_, outcome, rows)| {
            outcome.is_none()
                && rows.iter().map(|(n, t, on)| (*n, t.as_str(), *on)).collect::<Vec<_>>()
                    == [
                        (1, "Interview prep 2", true),
                        (2, "Interview prep 3", true),
                        (3, "Interview prep 3 (rest)", true),
                        (4, "Work block 5", true),
                    ]
        }),
        format!("{cards:?}"),
    );
    pane.update(cx, |pane, cx| pane.scroll_to_end(cx));
    r.d.frames(300, cx).await;
    r.d.shot("proposal", r.bounds(pane, cx), cx).await;
    // A row left out, then Apply: one undo step for the rest.
    cx.update(|cx| organize.update(cx, |o, cx| o.set_proposal_row(3, false, cx)));
    r.d.frames(300, cx).await;
    r.d.shot("proposal-left-out", r.bounds(pane, cx), cx).await;
    let outcome = cx.update(|cx| organize.update(cx, |o, cx| o.apply_proposal(cx)));
    r.d.frames(400, cx).await;
    let moved = cx.update(|cx| {
        organize.update(cx, |o, _| {
            let ledger = o.ledger();
            (
                organize::ledger::Ledger::exception(ledger.as_ref(), "rtiv2", &today).and_then(|e| e.duration),
                organize::ledger::Ledger::exception(ledger.as_ref(), "rtwk5", &today).and_then(|e| e.time),
            )
        })
    });
    r.d.ok(
        "Apply applies the checked rows and leaves the rest out",
        matches!(outcome, Some(organize::proposal::Outcome::Partly { applied: 3, .. }))
            && moved == (Some(90), Some("21:30".into()))
            && !r.vault.join("Tasks/Interview prep.md").exists(),
        format!("{outcome:?} {moved:?}"),
    );
    let cards = cx.update(|cx| pane.read(cx).proposal_cards_for_test(cx));
    r.d.ok(
        "the card says what became of it",
        cards.first().is_some_and(|(_, outcome, _)| outcome.as_deref() == Some("Applied 3, left out 1")),
        format!("{cards:?}"),
    );
    r.d.shot("proposal-applied", r.bounds(pane, cx), cx).await;
    let undo = cx.update(|cx| organize.update(cx, |o, cx| o.undo(organize::history::Direction::Undo, cx)));
    let undone = cx.update(|cx| {
        organize.update(cx, |o, _| {
            ["rtiv2", "rtiv3", "rtwk5"].iter().all(|id| organize::ledger::Ledger::exception(o.ledger().as_ref(), id, &today).is_none())
        })
    });
    r.d.ok("one undo takes the applied proposal back", undone && undo.starts_with("Undid the chat’s 3 proposed changes"), &undo);
    // The agent hears it with the next message.
    pane.update(cx, |pane, cx| pane.set_composer_text_for_test("REPLY WITH Noted.".into(), cx));
    r.d.with_window(cx, |window, cx| pane.update(cx, |pane, cx| pane.send(window, cx)));
    let heard =
        r.d.until(20_000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.messages.iter().filter(|m| m.role == Role::User).count() >= 2))
            .await
            .is_some();
    let workspace = r
        .record(pane, cx)
        .and_then(|t| t.messages.iter().filter(|m| m.role == Role::User).nth(1).and_then(|m| m.workspace.clone()))
        .unwrap_or_default();
    r.d.ok(
        "the next message tells the agent what the user did",
        heard
            && workspace.contains("tasks proposal: The user applied 3 of your proposed task changes")
            && workspace.contains("#3 Interview prep 3 (rest)"),
        &workspace,
    );
}
