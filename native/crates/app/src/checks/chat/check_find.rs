//! Find in chat's hidden check (`NOTOLIBRA_CHAT_TEST=find`), through real
//! key events: ⌘F, typing, Enter, ⇧Enter, ⌘G, ⇧⌘G and Esc. A chat whose
//! matches sit in an open reply, a folded turn's interim reply, a step's
//! output deep in its scrolling box, a step under "N earlier steps", a
//! collapsed step's command, a step's title, a reasoning step and a link's
//! label (its hidden address doesn't count); then a reply streaming in while
//! the bar is open, and typing in the 1,000-turn chat (frame times).

use crate::chat::find::Field;
use crate::checks::chat::check::*;
use crate::checks::code::check::CMD;
#[allow(unused_imports)]
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;

pub const FIND_CHAT: &str = "f1d00000-0000-4000-8000-000000000001";

/// Turn 1 holds seven matches, the filler none, the last turn two: nine.
pub fn find_thread(vault: &str) -> ThreadRecord {
    let base = 1_760_700_000_000i64;
    let message = |id: &str, role: Role, text: &str, at: i64, turn: &str| {
        Arc::new(ChatMessage {
            id: id.into(),
            role,
            text: text.into(),
            created_at: at,
            turn_id: Some(turn.into()),
            streaming: None,
            steer: None,
            context: None,
            workspace: None,
            images: None,
            files: None,
        })
    };
    let activity = |value: serde_json::Value| Arc::new(serde_json::from_value::<ChatActivity>(value).unwrap());
    let turn = |id: &str, at: i64| ChatTurn {
        id: id.into(),
        started_at: at,
        completed_at: Some(at + 8000),
        state: TurnState::Completed,
        error: None,
        kind: None,
        anchor: None,
    };
    let mut messages = vec![
        message("fu-0", Role::User, "Plant the **garden** beds for summer.", base, "ft-0"),
        message("assistant:fi-0", Role::Assistant, "Looking for marigold seeds first.", base + 500, "ft-0"),
    ];
    let output = (0..60)
        .map(|n| if n == 45 { "line 45: three marigold packets\n".to_owned() } else { format!("line {n}: seed tray\n") })
        .collect::<String>();
    let mut activities = vec![activity(
        json!({ "id": "fa-0", "turnId": "ft-0", "kind": "command", "status": "completed", "title": "Ran command", "detail": "/bin/zsh -lc 'cat seeds.txt'", "output": output, "exitCode": 0, "createdAt": base + 1000, "updatedAt": base + 1050 }),
    )];
    for k in 1..4 {
        activities.push(activity(json!({ "id": format!("fa-{k}"), "turnId": "ft-0", "kind": "command", "status": "completed", "title": "Ran command", "detail": format!("/bin/zsh -lc 'ls bed{k}'"), "output": "soil", "exitCode": 0, "createdAt": base + 1000 + k * 100, "updatedAt": base + 1050 + k * 100 })));
    }
    activities.push(activity(json!({ "id": "fa-4", "turnId": "ft-0", "kind": "command", "status": "completed", "title": "Ran command", "detail": "/bin/zsh -lc 'grep -rn Marigold notes'", "output": "nothing", "exitCode": 0, "createdAt": base + 1400, "updatedAt": base + 1450 })));
    activities.push(activity(json!({ "id": "fa-5", "turnId": "ft-0", "kind": "tool", "status": "completed", "title": "Searched for marigold", "createdAt": base + 1500, "updatedAt": base + 1550 })));
    activities
        .push(activity(json!({ "id": "fr-0", "turnId": "ft-0", "kind": "reasoning", "status": "completed", "title": "Thinking", "detail": "Marigolds keep pests away from the beans.", "createdAt": base + 1600, "updatedAt": base + 1650 })));
    messages.push(message(
        "assistant:fa-0",
        Role::Assistant,
        "**Marigold** and basil grow together; plant [marigolds](https://example.invalid/marigold-guide) at the edges.",
        base + 5000,
        "ft-0",
    ));
    let mut turns = vec![turn("ft-0", base)];
    for n in 1..=30i64 {
        let at = base + n * 60_000;
        let t = format!("ft-{n}");
        messages.push(message(&format!("fu-{n}"), Role::User, &format!("Question {n} about the vegetable patch?"), at, &t));
        activities.push(activity(
            json!({ "id": format!("fs-{n}"), "turnId": t, "kind": "command", "status": "completed", "title": "Ran command", "detail": "/bin/zsh -lc 'ls'", "output": "beans", "exitCode": 0, "createdAt": at + 1000, "updatedAt": at + 1100 }),
        ));
        messages.push(message(
            &format!("assistant:fb-{n}"),
            Role::Assistant,
            &format!("Answer {n}: tomatoes and beans, staked and watered.\n\nA second paragraph so the answer takes a few lines."),
            at + 4000,
            &t,
        ));
        turns.push(turn(&t, at));
    }
    let at = base + 31 * 60_000;
    messages.push(message("fu-31", Role::User, "And the MARIGOLD again?", at, "ft-31"));
    messages.push(message("assistant:fb-31", Role::Assistant, "Yes, marigold.", at + 2000, "ft-31"));
    turns.push(turn("ft-31", at));
    let meta: ThreadMeta =
        serde_json::from_value(json!({ "id": FIND_CHAT, "vault": vault, "title": "Marigolds", "createdAt": base, "updatedAt": at + 3000,
        "settings": { "mode": "approval-required", "provider": "codex" }, "status": "idle", "linksMigrated": true }))
        .unwrap();
    ThreadRecord { meta, messages, activities, turns }
}

const F: u16 = 3;
const G: u16 = 5;
const RETURN: u16 = 36;
const ESCAPE: u16 = 53;

/// Waits for the search to settle; the bar's count.
async fn settled(r: &Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> String {
    r.d.until(4000, cx, |cx| cx.update(|cx| !pane.read(cx).find_state_for_test().3 && pane.read(cx).find_count_for_test(cx) != "…")).await;
    r.d.frames(150, cx).await;
    cx.update(|cx| pane.read(cx).find_count_for_test(cx))
}

fn current(pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> Option<(String, Field, std::ops::Range<u32>, Option<Bounds<Pixels>>)> {
    cx.update(|cx| pane.read(cx).find_current_for_test())
}

/// The current match is drawn inside the timeline, below the bar.
fn in_view(pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> (bool, String) {
    let timeline = cx.update(|cx| pane.read(cx).timeline_bounds_for_test());
    match current(pane, cx) {
        Some((key, field, range, Some(at))) => (
            at.top() >= timeline.top() && at.bottom() <= timeline.bottom(),
            format!("{key} {field:?} {range:?} at {:?} in {:?}", at.origin, timeline),
        ),
        other => (false, format!("{other:?}")),
    }
}

pub async fn find_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    pane.update(cx, |pane, cx| pane.open_thread(Some(FIND_CHAT.to_owned()), cx));
    let loaded = r.d.until(3000, cx, |cx| r.record(pane, cx).is_some()).await.is_some();
    r.d.frames(300, cx).await;
    let rows = cx.update(|cx| pane.read(cx).row_kinds());
    r.d.ok(
        "the find chat opens at its end, its first turn folded",
        loaded && rows.get(1).is_some_and(|k| k.starts_with("fold:")) && cx.update(|cx| pane.read(cx).at_end()),
        format!("{:?}", rows.iter().take(4).collect::<Vec<_>>()),
    );

    // ⌘F from the composer opens the bar, focused.
    r.focus(pane, cx);
    r.d.key(F, "f", CMD);
    r.d.frames(150, cx).await;
    let focused =
        r.d.with_window(cx, |window, cx| pane.read(cx).find_bar_for_test().is_some_and(|bar| bar.read(cx).is_focused(window, cx)))
            .unwrap_or(false);
    r.d.ok("⌘F in the composer opens the find bar, focused", focused, "no focused bar");
    // Narrow panes: the bar fits inside the chat.
    let pane_bounds = r.bounds(pane, cx).unwrap_or_default();
    let bar = cx.update(|cx| pane.read(cx).find_bar_for_test().map(|b| b.read(cx).bounds.get())).unwrap_or_default();
    r.d.ok(
        "the bar fits the pane (at most 380 px, 12 px from its right edge)",
        bar.size.width > px(150.) && bar.left() >= pane_bounds.left() && bar.right() <= pane_bounds.right() - px(11.),
        format!("bar {bar:?} in pane {pane_bounds:?}"),
    );

    // Typing searches everything, folded or not: nine matches, the first from the view (the last turn).
    r.d.type_text("Marigold");
    let count = settled(r, pane, cx).await;
    let (index, kept, total, _) = cx.update(|cx| pane.read(cx).find_state_for_test());
    let first = current(pane, cx).map(|c| c.0).unwrap_or_default();
    r.d.ok(
        "typing finds every match, case-insensitively, including folded work: 8 of 9 (the first from the view)",
        count == "8 of 9" && total == 9 && kept == 9 && index == Some(7) && first == "m:fu-31",
        format!("{count} {index:?} {kept}/{total} {first}"),
    );
    r.d.ok(
        "typing doesn't take focus from the bar",
        r.d.with_window(cx, |window, cx| pane.read(cx).find_bar_for_test().is_some_and(|b| b.read(cx).is_focused(window, cx)))
            .unwrap_or(false),
        "focus moved",
    );

    // Enter: the last match, then wrapping into the folded first turn.
    r.d.key(RETURN, "\r", 0);
    let count = settled(r, pane, cx).await;
    r.d.ok("Enter goes to the next match", count == "9 of 9" && current(pane, cx).is_some_and(|c| c.0 == "m:assistant:fb-31"), count);
    r.d.key(RETURN, "\r", 0);
    let count = settled(r, pane, cx).await;
    let rows = cx.update(|cx| pane.read(cx).row_kinds());
    let (shown, detail) = in_view(pane, cx);
    r.d.ok(
        "Enter wraps to the first, in a folded turn: the fold opens and the match is scrolled into view",
        count == "1 of 9"
            && rows.get(1).is_some_and(|k| k.ends_with("(open)"))
            && current(pane, cx).is_some_and(|c| c.0 == "m:assistant:fi-0")
            && shown,
        format!("{count} {:?} {detail}", rows.iter().take(3).collect::<Vec<_>>()),
    );
    r.d.shot("find-interim", r.bounds(pane, cx), cx).await;

    // A step under "3 earlier steps", its output scrolled within its box.
    r.d.key(RETURN, "\r", 0);
    let count = settled(r, pane, cx).await;
    let (steps, groups) = cx.update(|cx| pane.read(cx).opened_steps_for_test());
    let (shown, detail) = in_view(pane, cx);
    r.d.ok(
        "the next match, in an earlier step's long output: the group and the step open, the output scrolls to it",
        count == "2 of 9"
            && current(pane, cx).is_some_and(|c| c.0 == "s:fa-0" && c.1 == Field::Output)
            && steps.contains(&"fa-0".to_owned())
            && groups.contains(&"fa-0".to_owned())
            && shown,
        format!("{count} steps {steps:?} groups {groups:?} {detail}"),
    );
    r.d.shot("find-output", r.bounds(pane, cx), cx).await;
    r.d.key(RETURN, "\r", 0);
    let count = settled(r, pane, cx).await;
    let (steps, _) = cx.update(|cx| pane.read(cx).opened_steps_for_test());
    r.d.ok(
        "a collapsed step's command: the step opens",
        count == "3 of 9"
            && current(pane, cx).is_some_and(|c| c.0 == "s:fa-4" && c.1 == Field::Command)
            && steps.contains(&"fa-4".to_owned())
            && in_view(pane, cx).0,
        format!("{count} {steps:?} {}", in_view(pane, cx).1),
    );
    // ⌘G and ⇧⌘G, then ⇧Enter.
    r.d.key(G, "g", CMD);
    let count = settled(r, pane, cx).await;
    let (steps, _) = cx.update(|cx| pane.read(cx).opened_steps_for_test());
    r.d.ok(
        "⌘G: a step's title (the step stays closed)",
        count == "4 of 9"
            && current(pane, cx).is_some_and(|c| c.0 == "s:fa-5" && c.1 == Field::Title)
            && !steps.contains(&"fa-5".to_owned())
            && in_view(pane, cx).0,
        format!("{count} {}", in_view(pane, cx).1),
    );
    r.d.key(G, "g", CMD);
    let count = settled(r, pane, cx).await;
    r.d.ok(
        "then reasoning text",
        count == "5 of 9" && current(pane, cx).is_some_and(|c| c.0 == "s:fr-0" && c.1 == Field::Detail) && in_view(pane, cx).0,
        format!("{count} {}", in_view(pane, cx).1),
    );
    r.d.key(G, "g", CMD | SHIFT);
    let count = settled(r, pane, cx).await;
    r.d.ok("⇧⌘G goes back", count == "4 of 9", count);
    r.d.key(RETURN, "\r", SHIFT);
    let count = settled(r, pane, cx).await;
    r.d.ok("⇧Enter goes back", count == "3 of 9" && current(pane, cx).is_some_and(|c| c.0 == "s:fa-4"), count);
    for _ in 0..3 {
        r.d.key(RETURN, "\r", 0);
        settled(r, pane, cx).await;
    }
    let count = cx.update(|cx| pane.read(cx).find_count_for_test(cx));
    let reply = current(pane, cx);
    r.d.ok(
        "the answer's bold word, as drawn (no asterisks), in view",
        count == "6 of 9" && reply.as_ref().is_some_and(|c| c.0 == "m:assistant:fa-0" && c.2 == (2..10)) && in_view(pane, cx).0,
        format!("{count} {reply:?}"),
    );
    r.d.key(RETURN, "\r", 0);
    let count = settled(r, pane, cx).await;
    // The link's label is found; its address (also "marigold") isn't a match.
    let link = current(pane, cx);
    r.d.ok(
        "a link's label is a match covering the link; its hidden address isn't",
        count == "7 of 9" && link.as_ref().is_some_and(|c| c.0 == "m:assistant:fa-0" && c.2 == (44..95)),
        format!("{count} {link:?}"),
    );
    r.d.shot("find", r.bounds(pane, cx), cx).await;

    // A reply streams in while the bar is open: the count follows, the
    // current match and the view stay.
    let top = cx.update(|cx| pane.read(cx).list_state().logical_scroll_top());
    let before = current(pane, cx).map(|c| (c.0, c.2));
    pane.update(cx, |pane, cx| {
        let command = Command::Send {
            thread: FIND_CHAT.to_owned(),
            client_id: "find-check".into(),
            text: "REPLY WITH marigold one, then marigold two.".into(),
            context: Vec::new(),
            workspace: None,
        };
        pane.hub().update(cx, |hub, cx| hub.command(command, cx));
    });
    let mut counts = Vec::new();
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(8) {
        r.d.draw();
        r.d.wait(30, cx).await;
        let count = cx.update(|cx| pane.read(cx).find_count_for_test(cx));
        if counts.last() != Some(&count) {
            counts.push(count.clone());
        }
        if count == "7 of 15" && r.record(pane, cx).is_some_and(|rec| !rec.meta.status.busy()) {
            break;
        }
    }
    r.d.frames(500, cx).await;
    let count = cx.update(|cx| pane.read(cx).find_count_for_test(cx));
    let after = current(pane, cx).map(|c| (c.0, c.2));
    let top_after = cx.update(|cx| pane.read(cx).list_state().logical_scroll_top());
    r.d.ok(
        "a reply streaming in: the count follows (15: the fake echoes the prompt), the current match and the view stay",
        count == "7 of 15"
            && before == after
            && top.item_ix == top_after.item_ix
            && (top.offset_in_item - top_after.offset_in_item).abs() < px(1.),
        format!("{count} counts {counts:?} {before:?} → {after:?} top {top:?} → {top_after:?}"),
    );

    // ⌘F again selects the query; typing replaces it.
    r.d.key(F, "f", CMD);
    r.d.type_text("basil");
    let count = settled(r, pane, cx).await;
    r.d.ok(
        "⌘F again selects the query: typing replaces it",
        count == "1 of 1" && current(pane, cx).is_some_and(|c| c.0 == "m:assistant:fa-0"),
        count,
    );
    r.d.type_text("zz");
    let count = settled(r, pane, cx).await;
    r.d.ok("no match says so", count == "No results" && current(pane, cx).is_none(), count);

    // Esc closes, clears the marks, focuses the composer.
    r.d.key(F, "f", CMD);
    r.d.type_text("marigold");
    settled(r, pane, cx).await;
    r.d.key(ESCAPE, "\u{1b}", 0);
    r.d.frames(150, cx).await;
    let closed = cx.update(|cx| pane.read(cx).find_bar_for_test().is_none() && pane.read(cx).find_current_for_test().is_none());
    let composer = r.d.with_window(cx, |window, cx| pane.read(cx).composer.focus_handle(cx).is_focused(window)).unwrap_or(false);
    r.d.ok(
        "Esc closes the bar, clears the marks and focuses the composer",
        closed && composer,
        format!("closed {closed} composer {composer}"),
    );
    r.d.shot("find-closed", r.bounds(pane, cx), cx).await;

    big_steps(r, pane, cx).await;
}

/// Typing into the bar over the 1,000-turn chat (18 MB): frames stay short
/// while the index is built and searched off the UI thread.
async fn big_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    use crate::chat::perf;
    let big = "b16a0000-0000-4000-8000-000000001000".to_owned();
    let open = big.clone();
    pane.update(cx, |pane, cx| pane.open_thread(Some(open), cx));
    let loaded = r.d.until(10_000, cx, |cx| cx.update(|cx| pane.read(cx).row_count() > 0)).await.is_some();
    r.d.frames(400, cx).await;
    r.focus(pane, cx);
    r.d.key(F, "f", CMD);
    r.d.frames(100, cx).await;
    // Each key, then frames until its search lands; every frame timed.
    let (mut works, mut draws) = (Vec::new(), Vec::new());
    let mut waits = Vec::new();
    let frame = |r: &Run, works: &mut Vec<f64>, draws: &mut Vec<f64>| {
        perf::take();
        let started = Instant::now();
        r.d.draw();
        draws.push(started.elapsed().as_secs_f64() * 1000.);
        works.push(perf::take().0);
    };
    for ch in "garden".chars() {
        let (code, _) = crate::checks::code::check::key_code(ch).unwrap_or((0, false));
        perf::take();
        let started = Instant::now();
        r.d.key(code, &ch.to_string(), 0);
        draws.push(started.elapsed().as_secs_f64() * 1000.);
        works.push(perf::take().0);
        let typed = Instant::now();
        while typed.elapsed() < Duration::from_secs(5) {
            r.d.wait(8, cx).await;
            frame(r, &mut works, &mut draws);
            if !cx.update(|cx| pane.read(cx).find_state_for_test().3) {
                break;
            }
        }
        waits.push(typed.elapsed().as_secs_f64() * 1000.);
    }
    for _ in 0..10 {
        r.d.wait(16, cx).await;
        frame(r, &mut works, &mut draws);
    }
    let count = cx.update(|cx| pane.read(cx).find_count_for_test(cx));
    let timings = pane.update(cx, |pane, _| pane.find_timings_for_test());
    let index_ms = timings.iter().map(|t| t.0).fold(0., f64::max);
    let search_ms: Vec<f64> = timings.iter().map(|t| t.1).collect();
    log::info!(
        "chat: find perf: typed \"garden\" over 1,000 turns: {count}; frames: chat work {} ; whole draw {} ; key to results {} ; index built in {index_ms:.1} ms (background), searches {}",
        stats(&works),
        stats(&draws),
        stats(&waits),
        stats(&search_ms)
    );
    let worst = works.iter().copied().fold(0., f64::max);
    r.d.ok(
        "typing in the 1,000-turn chat: results arrive, no frame's chat work over 8 ms",
        loaded && count.ends_with(" of 5000") && worst < 8.,
        format!("{count}; chat work {}; draw {}", stats(&works), stats(&draws)),
    );
    // Enter until the next match is in a folded reply (each turn: the
    // question, the folded first reply, the answer): opening the fold and
    // deriving the rows of the 1,000-turn chat within one frame.
    for _ in 0..5 {
        let next = cx.update(|cx| {
            let pane = pane.read(cx);
            let (current, kept, _, _) = pane.find_state_for_test();
            current.map(|c| (c + 1) % kept.max(1))
        });
        if next.is_some_and(|n| n % 5 == 1) {
            break;
        }
        r.d.key(RETURN, "\r", 0);
        r.d.frames(100, cx).await;
    }
    let folds_before = cx.update(|cx| pane.read(cx).row_kinds().iter().filter(|k| k.ends_with("(open)")).count());
    perf::take();
    let started = Instant::now();
    r.d.key(RETURN, "\r", 0);
    let step = started.elapsed().as_secs_f64() * 1000.;
    let step_work = perf::take().0;
    r.d.frames(200, cx).await;
    let folds_after = cx.update(|cx| pane.read(cx).row_kinds().iter().filter(|k| k.ends_with("(open)")).count());
    let reached = current(pane, cx).map(|c| c.0).unwrap_or_default();
    log::info!(
        "chat: find perf: Enter into a folded reply of the 1,000-turn chat ({reached}): {step_work:.2} ms chat work, {step:.2} ms whole frame"
    );
    // The same with find closed: a fold opened as a click opens it, for comparison.
    let fold = cx.update(|cx| pane.read(cx).turn_of_fold(3)).unwrap_or_default();
    perf::take();
    let started = Instant::now();
    pane.update(cx, |pane, cx| pane.toggle_fold(&fold, cx));
    r.d.draw();
    let toggle = started.elapsed().as_secs_f64() * 1000.;
    let toggle_work = perf::take().0;
    r.d.frames(100, cx).await;
    pane.update(cx, |pane, cx| pane.toggle_fold(&fold, cx));
    r.d.frames(100, cx).await;
    log::info!(
        "chat: find perf: baseline, a fold opened by a click in the same chat: {toggle_work:.2} ms chat work, {toggle:.2} ms whole frame"
    );
    r.d.ok(
        "Enter in the 1,000-turn chat opens the fold holding the next match and shows it",
        folds_after == folds_before + 1 && reached.starts_with("m:assistant:a-") && in_view(pane, cx).0,
        format!("folds {folds_before} → {folds_after} {reached} {}", in_view(pane, cx).1),
    );
    r.d.key(ESCAPE, "\u{1b}", 0);
    r.d.frames(100, cx).await;
}
